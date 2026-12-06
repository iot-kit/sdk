//! Local WebSocket console backed by the C virtual-device runtime.
//!
//! Pre-provisioned environment:
//! - `IOT_TEST_BROKER_URL`: `mqtt://host:port` or `mqtts://host:port`
//! - `IOT_TEST_DEVICE_A_PASSWORD`: password for `device:A`
//! - `IOT_TEST_CAMERA_A_PASSWORD`: password for `device:camera-A`
//!
//! Device-registration environment (instead of the pre-provisioned values):
//! - `IOT_PANEL_CLOUD_URL`: HTTPS or loopback HTTP maker-cloud endpoint
//! - `IOT_PANEL_IDENTITY_PATH`: absolute path for the private device identity
//!
//! Optional environment:
//! - `IOT_TEST_DEVICE_A_USERNAME`, default `device:A`
//! - `IOT_TEST_CAMERA_A_USERNAME`, default `device:camera-A`
//! - `IOT_PANEL_DEVICE_NAME`, default `Cavo Virtual Device A`
//! - `IOT_PANEL_ADDRESS`, default `127.0.0.1:8787`
//! - `IOT_PANEL_TIME_SCALE`, default `20`

#[cfg(test)]
#[path = "support/mqtt_broker/mod.rs"]
mod mqtt_broker;
#[path = "support/panel/mod.rs"]
mod panel;

use std::error::Error;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use iot_common::{MqttConfig, MqttTransport, Transport};
use panel::c_runtime::CRuntime;
use panel::claim_qr;
use panel::engine::MqttActivation;
use panel::model::{ClaimDisplay, PanelHub, PanelSnapshot};
use panel::onboarding::{DeviceSession, OnboardedDevice, RuntimeOnboarding};
use panel::settings::{
    preprovisioned_camera_id, preprovisioned_device_id, BrokerEndpoint, PanelMode, PanelSettings,
};
use serde_json::{json, Value};

fn main() {
    if let Err(error) = run() {
        eprintln!("iot-panel: {error}");
        let mut source = error.source();
        while let Some(cause) = source {
            eprintln!("  caused by: {cause}");
            source = cause.source();
        }
        std::process::exit(1);
    }
}

fn run() -> Result<(), Box<dyn Error>> {
    let PanelSettings {
        mode,
        device_name,
        panel_address,
        time_scale,
    } = PanelSettings::from_env()?;
    let runtime_id = unique_runtime_id();
    let mut onboarding = None::<Arc<Mutex<RuntimeOnboarding>>>;
    let mut active_onboarding = None::<OnboardedDevice>;
    let mut startup_error = None::<String>;
    let (device_id, camera_id, broker, main_transport, camera_transport, onboarding_mode) =
        match mode {
            PanelMode::Preprovisioned {
                broker,
                device_username,
                device_password,
                camera_username,
                camera_password,
            } => {
                let device_id = preprovisioned_device_id().to_string();
                let camera_id = preprovisioned_camera_id().to_string();
                let broker_display = broker.display_url();
                let mut main = MqttTransport::new(
                    MqttConfig::device(&device_id, broker.host.clone(), broker.port)
                        .with_credentials(device_username, device_password)
                        .with_tls(broker.tls),
                );
                main.connect()?;
                let mut camera = MqttTransport::new(
                    MqttConfig::device(&camera_id, broker.host.clone(), broker.port)
                        .with_credentials(camera_username, camera_password)
                        .with_tls(broker.tls),
                );
                camera.connect()?;
                (
                    device_id,
                    camera_id,
                    broker_display,
                    Some(main),
                    Some(camera),
                    false,
                )
            }
            PanelMode::Onboarding {
                cloud_url,
                identity_path,
            } => {
                let mut manager = RuntimeOnboarding::new(
                    cloud_url,
                    identity_path,
                    &device_name,
                    runtime_id.clone(),
                )?;
                let device_id = manager.device_id().to_string();
                let camera_id = format!("camera-{device_id}");
                let (broker_display, transport) = match manager.resume() {
                    Ok(Some(device)) => match connected_onboarding_transport(&device) {
                        Ok(transport) => {
                            let broker = device.broker.endpoint.clone();
                            active_onboarding = Some(device);
                            (broker, Some(transport))
                        }
                        Err(error) => {
                            startup_error = Some(error);
                            (String::new(), None)
                        }
                    },
                    Ok(None) => (String::new(), None),
                    Err(error) => {
                        startup_error = Some(error.to_string());
                        (String::new(), None)
                    }
                };
                onboarding = Some(Arc::new(Mutex::new(manager)));
                (device_id, camera_id, broker_display, transport, None, true)
            }
        };
    let device_name = onboarding
        .as_ref()
        .map(|manager| lock(manager).device_name().to_string())
        .unwrap_or(device_name);
    let mqtt_connected = Arc::new(AtomicBool::new(main_transport.is_some()));
    let mut runtime = CRuntime::new(&device_id, &runtime_id, time_scale)?;
    let initial_state = runtime.snapshot()?;
    let snapshot = if onboarding_mode {
        PanelSnapshot::onboarding(device_id.clone(), device_name, initial_state)
    } else {
        PanelSnapshot::connecting(
            broker.clone(),
            device_id.clone(),
            device_name,
            initial_state,
        )
    };
    let hub = Arc::new(PanelHub::new(snapshot));
    if onboarding_mode {
        if let Some(device) = active_onboarding.as_ref() {
            update_onboarding_snapshot(&hub, device);
            hub.set_connected();
            hub.log(format!(
                "registered device MQTT session connected to {broker}"
            ));
        }
        if let Some(error) = startup_error {
            hub.presence_error(None, error);
        }
    } else {
        hub.set_connected();
        hub.log(format!(
            "device and camera MQTT sessions connected to {broker}"
        ));
    }

    let listener = panel::http::bind(panel_address)?;
    let panel_address = listener.local_addr()?;
    panel::diagnostics::Record {
        event: "runtime_started",
        state: Some(if onboarding_mode {
            "onboarding"
        } else {
            "preprovisioned"
        }),
        ..Default::default()
    }
    .emit();
    let (commands, command_receiver) = panel::engine::channel();
    let (activation_sender, activation_receiver) = panel::engine::activation_channel();
    let presence_generation = Arc::new(AtomicU64::new(0));
    if let (Some(manager), Some(device)) = (onboarding.as_ref(), active_onboarding) {
        start_presence_worker(
            Arc::clone(manager),
            device.session,
            Arc::clone(&hub),
            Arc::clone(&presence_generation),
            Arc::clone(&mqtt_connected),
        );
    }
    let registration = onboarding.map(|manager| {
        registration_handler(
            manager,
            activation_sender.clone(),
            Arc::clone(&hub),
            Arc::clone(&presence_generation),
            Arc::clone(&mqtt_connected),
        )
    });
    let http_hub = Arc::clone(&hub);
    let http_thread = thread::Builder::new()
        .name("iot-panel-http-listener".to_string())
        .spawn(move || panel::http::serve(listener, commands, http_hub, registration))?;
    println!("iot-panel listening on http://{panel_address}/");
    println!("runtime_id: {runtime_id}");
    if !broker.is_empty() {
        println!("broker: {broker}");
    }
    panel::engine::run(
        main_transport,
        camera_transport,
        runtime,
        device_id,
        camera_id,
        hub,
        command_receiver,
        activation_receiver,
        mqtt_connected,
    );
    match http_thread.join() {
        Ok(result) => result.map_err(Into::into),
        Err(_) => Err("HTTP server thread panicked".into()),
    }
}

fn connected_onboarding_transport(device: &OnboardedDevice) -> Result<MqttTransport, String> {
    let started = std::time::Instant::now();
    panel::diagnostics::Record {
        event: "mqtt_connect_start",
        operation: Some("startup"),
        ..Default::default()
    }
    .emit();
    let broker =
        BrokerEndpoint::parse(&device.broker.endpoint).map_err(|error| error.to_string())?;
    let mut transport = MqttTransport::new(
        MqttConfig::device(&device.identity.device_id, broker.host.clone(), broker.port)
            .with_credentials(
                device.broker.username.clone(),
                device.identity.mqtt_password().to_string(),
            )
            .with_tls(broker.tls),
    );
    let result = transport.connect();
    panel::diagnostics::Record {
        event: "mqtt_connect_end",
        operation: Some("startup"),
        state: Some(if result.is_ok() {
            "connected"
        } else {
            "failed"
        }),
        code: result.as_ref().err().map(|_| "mqtt_connect_failed"),
        elapsed_ms: Some(started.elapsed().as_millis()),
        ..Default::default()
    }
    .emit();
    result.map_err(|_| "registered MQTT connect failed".to_string())?;
    Ok(transport)
}

fn onboarding_transport(device: &OnboardedDevice) -> Result<MqttTransport, String> {
    let broker =
        BrokerEndpoint::parse(&device.broker.endpoint).map_err(|error| error.to_string())?;
    Ok(MqttTransport::new(
        MqttConfig::device(&device.identity.device_id, broker.host.clone(), broker.port)
            .with_credentials(
                device.broker.username.clone(),
                device.identity.mqtt_password().to_string(),
            )
            .with_tls(broker.tls),
    ))
}

fn update_onboarding_snapshot(hub: &PanelHub, device: &OnboardedDevice) {
    hub.set_onboarded(
        device.broker.endpoint.clone(),
        &device.claim_state,
        claim_display(
            &device.identity.device_id,
            &device.cloud_origin,
            &device.claim_state,
            device.claim.as_ref(),
        ),
        device.session.session_epoch,
    );
}

fn claim_display(
    device_id: &str,
    cloud_origin: &str,
    claim_state: &str,
    claim: Option<&panel::onboarding::ClaimCode>,
) -> Option<ClaimDisplay> {
    claim.map(|claim| ClaimDisplay {
        state: claim_state.to_string(),
        token: claim.token.clone(),
        pin: claim.pin.clone(),
        expires_at: claim.expires_at.clone(),
        qr_uri: claim_qr::claim_uri(cloud_origin, device_id, claim),
    })
}

fn registration_handler(
    manager: Arc<Mutex<RuntimeOnboarding>>,
    activations: mpsc::SyncSender<MqttActivation>,
    hub: Arc<PanelHub>,
    presence_generation: Arc<AtomicU64>,
    mqtt_connected: Arc<AtomicBool>,
) -> panel::http::RegistrationHandler {
    Arc::new(move || {
        hub.log("Cloud registration requested by local panel");
        panel::diagnostics::Record {
            event: "registration_runtime_start",
            ..Default::default()
        }
        .emit();
        let result = (|| {
            let mut guard = lock(&manager);
            let device = guard.register().map_err(|error| error.to_string())?;
            if !mqtt_connected.load(Ordering::SeqCst) {
                let transport = onboarding_transport(&device)?;
                let (reply, receiver) = mpsc::channel();
                activations
                    .try_send(MqttActivation { transport, reply })
                    .map_err(|_| "MQTT activation is already pending".to_string())?;
                receiver
                    .recv_timeout(Duration::from_secs(12))
                    .map_err(|_| "MQTT activation timed out".to_string())??;
            }
            update_onboarding_snapshot(&hub, &device);
            hub.set_connected();
            drop(guard);
            start_presence_worker(
                Arc::clone(&manager),
                device.session.clone(),
                Arc::clone(&hub),
                Arc::clone(&presence_generation),
                Arc::clone(&mqtt_connected),
            );
            Ok(json!({
                "accepted": "register",
                "device_id": device.identity.device_id,
                "registration_state": "ready",
                "claim_state": device.claim_state,
                "claim": device.claim.map(|claim| json!({
                    "token": claim.token,
                    "pin": claim.pin,
                    "expires_at": claim.expires_at,
                })),
            }))
        })();
        if let Err(error) = &result {
            hub.error(format!("Cloud registration failed: {error}"));
        }
        panel::diagnostics::Record {
            event: "registration_runtime_end",
            state: Some(if result.is_ok() { "ok" } else { "failed" }),
            ..Default::default()
        }
        .emit();
        result
    })
}

fn start_presence_worker(
    manager: Arc<Mutex<RuntimeOnboarding>>,
    mut session: DeviceSession,
    hub: Arc<PanelHub>,
    generation_counter: Arc<AtomicU64>,
    mqtt_connected: Arc<AtomicBool>,
) {
    let generation = generation_counter.fetch_add(1, Ordering::SeqCst) + 1;
    thread::spawn(move || {
        let (client, identity, boot_id) = {
            let manager = lock(&manager);
            (
                manager.client(),
                manager.identity().clone(),
                manager.boot_id().to_string(),
            )
        };
        let mut seq = 0_i64;
        loop {
            if generation_counter.load(Ordering::SeqCst) != generation {
                return;
            }
            if !mqtt_connected.load(Ordering::SeqCst) {
                hub.presence_error(
                    Some(session.session_epoch),
                    "MQTT transport is disconnected",
                );
                thread::sleep(Duration::from_secs(15));
                continue;
            }
            seq = seq.saturating_add(1);
            let state: Value = hub.snapshot().runtime;
            match client.report_presence(&identity, &session, &boot_id, seq, &state) {
                Ok(result) => {
                    let claim = lock(&manager)
                        .apply_claim_state(&result.claim_state, result.claim_expires_at.as_deref());
                    match claim {
                        Ok(claim) => {
                            hub.set_claim_state(
                                &result.claim_state,
                                claim_display(
                                    &identity.device_id,
                                    client.cloud_origin(),
                                    &result.claim_state,
                                    claim.as_ref(),
                                ),
                            );
                            hub.presence_ok(result.session_epoch, result.seq, result.last_seen);
                        }
                        Err(error) => {
                            hub.presence_error(Some(session.session_epoch), error.to_string())
                        }
                    }
                }
                Err(error) if error.is_unauthenticated() => {
                    match client.open_session(&identity, &boot_id) {
                        Ok(new_session) => {
                            match lock(&manager).apply_claim_state(
                                &new_session.claim_state,
                                new_session.claim_expires_at.as_deref(),
                            ) {
                                Ok(claim) => hub.set_claim_state(
                                    &new_session.claim_state,
                                    claim_display(
                                        &identity.device_id,
                                        client.cloud_origin(),
                                        &new_session.claim_state,
                                        claim.as_ref(),
                                    ),
                                ),
                                Err(error) => {
                                    hub.presence_error(
                                        Some(session.session_epoch),
                                        error.to_string(),
                                    );
                                    thread::sleep(Duration::from_secs(15));
                                    continue;
                                }
                            }
                            session = new_session;
                            seq = 0;
                            continue;
                        }
                        Err(session_error) => hub
                            .presence_error(Some(session.session_epoch), session_error.to_string()),
                    }
                }
                Err(error) => {
                    hub.presence_error(Some(session.session_epoch), error.to_string());
                }
            }
            thread::sleep(Duration::from_secs(15));
        }
    });
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn unique_runtime_id() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    format!("boot-{}-{nanos:x}", std::process::id())
}

#[cfg(test)]
mod integration_tests {
    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};
    use std::time::{Duration, Instant};

    use iot_app::{AppMessage, AppSdk, DeviceHandle};
    use iot_proto_core::{Addr, Frame};
    use serde_json::{json, Value};
    use tungstenite::stream::MaybeTlsStream;
    use tungstenite::{Message, WebSocket};

    use super::*;
    use crate::mqtt_broker::MockMqttBroker;

    const TIMEOUT: Duration = Duration::from_secs(8);
    const SAMPLE_GCODE: &[u8] = include_bytes!("../../c/fixtures/gcode/sample-raster.gcode");
    const CAMERA_FIXTURE: &[u8] = include_bytes!("../../c/fixtures/camera/bed-main-v1.jpg");
    type WsClient = WebSocket<MaybeTlsStream<TcpStream>>;

    #[test]
    fn isolated_mqtt_and_websocket_share_c_runtime_state() {
        let broker =
            MockMqttBroker::start_for_devices("A", ["A".to_string(), "camera-A".to_string()])
                .unwrap();
        let gcode_url = start_gcode_server(SAMPLE_GCODE);
        let (camera_upload_url, uploaded_camera) = start_camera_upload_server();
        let mut runtime = CRuntime::new("A", "boot-isolated-test", 1000.0).unwrap();
        let initial = runtime.snapshot().unwrap();
        let hub = Arc::new(PanelHub::new(PanelSnapshot::connecting(
            format!("mqtt://127.0.0.1:{}", broker.port()),
            "A".to_string(),
            "Cavo Virtual Device A".to_string(),
            initial,
        )));
        hub.set_connected();

        let mut device_transport =
            MqttTransport::new(MqttConfig::device("A", "127.0.0.1", broker.port()));
        device_transport.connect().unwrap();
        let mut camera_transport =
            MqttTransport::new(MqttConfig::device("camera-A", "127.0.0.1", broker.port()));
        camera_transport.connect().unwrap();
        let listener = panel::http::bind("127.0.0.1:0".parse().unwrap()).unwrap();
        let panel_address = listener.local_addr().unwrap();
        let (commands, command_receiver) = panel::engine::channel();
        let (_activation_sender, activation_receiver) = panel::engine::activation_channel();
        let mqtt_connected = Arc::new(AtomicBool::new(true));
        let engine_hub = Arc::clone(&hub);
        thread::spawn(move || {
            panel::engine::run(
                Some(device_transport),
                Some(camera_transport),
                runtime,
                "A".to_string(),
                "camera-A".to_string(),
                engine_hub,
                command_receiver,
                activation_receiver,
                mqtt_connected,
            )
        });
        let http_hub = Arc::clone(&hub);
        thread::spawn(move || panel::http::serve(listener, commands, http_hub, None).unwrap());

        let mut app = AppSdk::new(Addr::new("client", "A"));
        let handle = app
            .connect(
                Addr::new("device", "A"),
                Box::new(MqttTransport::new(MqttConfig::app(
                    "A",
                    "127.0.0.1",
                    broker.port(),
                ))),
            )
            .unwrap();
        app.send(handle, "device.device.get_status", json!({}))
            .unwrap();
        let initial_job = wait_app_job(&mut app, handle, |job| job["phase"] == "empty");

        let url = format!("ws://{panel_address}/api/ws");
        let (mut ws, _) = tungstenite::connect(url.as_str()).unwrap();
        if let MaybeTlsStream::Plain(stream) = ws.get_mut() {
            stream
                .set_read_timeout(Some(Duration::from_millis(100)))
                .unwrap();
        }
        let first = read_ws_until(&mut ws, |message| message["type"] == "snapshot");
        assert_eq!(first["runtime_id"], initial_job["runtime_id"]);
        assert!(first["state"]["job"].is_object());
        assert!(first["state"].get("state").is_none());
        ws_command(&mut ws, "status", "device.device.get_status", json!({}));

        let capture = ws_command(
            &mut ws,
            "camera-capture",
            "device.camera.capture",
            json!({
                "capture_id": "cap-isolated-1",
                "device_id": "A",
                "workspace_id": "bed-main",
                "image_id": "owner/object-isolated-1",
                "upload": {
                    "url": camera_upload_url,
                    "method": "PUT",
                    "headers": {
                        "Content-Type": "image/jpeg",
                        "x-amz-meta-fixture": "bed-main-v1"
                    },
                    "expires_at": "2099-01-01T00:00:00Z"
                }
            }),
        );
        assert!(capture["ok"].as_bool().unwrap());
        let uploaded_body = uploaded_camera.recv_timeout(TIMEOUT).unwrap();
        assert_eq!(uploaded_body, CAMERA_FIXTURE);
        let camera_ready = read_ws_until(&mut ws, |message| {
            message["type"] == "state" && message["state"]["camera"]["phase"] == "ready"
        });
        assert_eq!(camera_ready["state"]["camera"]["simulated"], true);
        assert_eq!(
            camera_ready["state"]["camera"]["image"]["fixture_id"],
            "bed-main-v1"
        );
        assert_eq!(
            camera_ready["state"]["camera"]["image"]["sha256"],
            "3cf756156ea37edf16f236a46fb4b8e8e18656e446ad543ceb466453a80afc31"
        );
        assert_eq!(
            camera_ready["state"]["camera"]["calibration"]["mode"],
            "device_rectified"
        );

        ws_command(
            &mut ws,
            "jog-start",
            "device.jog.start",
            json!({ "axis": "x", "direction": "+", "feedrate": 1200 }),
        );
        let jog = read_ws_until(&mut ws, |message| {
            message["type"] == "state"
                && message["state"]["position"]["x"]
                    .as_f64()
                    .is_some_and(|x| x > 0.0)
        });
        let jog_seq = jog["seq"].as_u64().unwrap();
        let app_position = wait_app_position(&mut app, handle, jog_seq);
        assert_eq!(app_position["runtime_id"], jog["runtime_id"]);
        assert_eq!(app_position["device_seq"], jog_seq);

        let stop = ws_command(
            &mut ws,
            "jog-stop",
            "device.jog.stop",
            json!({ "axis": "x" }),
        );
        let stop_seq = stop["accepted_seq"].as_u64().unwrap();
        let stopped = read_ws_until(&mut ws, |message| message["seq"] == stop_seq);
        let stopped_x = stopped["state"]["position"]["x"].as_f64().unwrap();
        thread::sleep(Duration::from_millis(180));
        let after_stop = hub.snapshot();
        assert_eq!(after_stop.runtime["state"]["position"]["x"], stopped_x);

        ws_command(
            &mut ws,
            "download",
            "device.job.download",
            json!({ "file_url": gcode_url }),
        );
        let downloading = read_ws_until(&mut ws, |message| {
            message["state"]["job"]["phase"] == "downloading"
                && message["state"]["job"]["progress"]["bytes_received"]
                    .as_u64()
                    .is_some_and(|bytes| bytes > 0)
        });
        assert_eq!(
            downloading["state"]["job"]["progress"]["mode"],
            "determinate"
        );
        assert_eq!(
            downloading["state"]["job"]["progress"]["bytes_total"],
            SAMPLE_GCODE.len()
        );
        assert_same_job_commit(
            &downloading,
            &wait_app_job(&mut app, handle, |job| {
                job["device_seq"] == downloading["seq"]
            }),
        );
        let downloaded = read_ws_job_phase(&mut ws, "downloaded");
        assert_same_job_commit(
            &downloaded,
            &wait_app_job(&mut app, handle, |job| job["phase"] == "downloaded"),
        );
        assert_eq!(downloaded["state"]["job"]["progress"]["percent"], 100);
        assert_eq!(
            downloaded["state"]["job"]["progress"]["bytes_total"],
            SAMPLE_GCODE.len()
        );

        let job_id = downloaded["state"]["job"]["job_id"]
            .as_str()
            .unwrap()
            .to_string();

        let load = ws_command(
            &mut ws,
            "load",
            "device.job.load",
            json!({ "job_id": job_id }),
        );
        assert!(load["ok"].as_bool().unwrap());
        assert_eq!(load["result"]["job_id"], job_id);
        for phase in ["loading", "loaded"] {
            let browser = read_ws_job_phase(&mut ws, phase);
            let mqtt = wait_app_job(&mut app, handle, |job| job["phase"] == phase);
            assert_same_job_commit(&browser, &mqtt);
        }

        let home = ws_command(&mut ws, "home", "device.device.home", json!({}));
        assert!(home["ok"].as_bool().unwrap());
        assert_eq!(home["result"]["accepted"], "home");
        let homing = read_ws_until(&mut ws, |message| {
            message["type"] == "state" && message["state"]["position"]["homing"] == "homing"
        });
        assert_eq!(homing["state"]["position"]["simulated"], true);
        let homed = read_ws_until(&mut ws, |message| {
            message["type"] == "state" && message["state"]["position"]["homing"] == "homed"
        });
        assert_eq!(homed["state"]["position"]["x"], 0.0);
        assert_eq!(homed["state"]["position"]["y"], 0.0);
        assert_eq!(homed["state"]["position"]["z"], 0.0);
        assert_eq!(homed["state"]["position"]["simulated"], true);
        let ready = &homed["state"]["job"];
        let mqtt_ready = wait_app_job(&mut app, handle, |job| {
            job["readiness"]["ready_seq"].is_string()
        });
        assert_same_job_commit(&homed, &mqtt_ready);
        assert_eq!(mqtt_ready["readiness"], ready["readiness"]);

        let start = ws_command(
            &mut ws,
            "start",
            "device.job.start",
            json!({
                "runtime_id": ready["runtime_id"],
                "job_id": job_id,
                "ready_seq": ready["readiness"]["ready_seq"],
            }),
        );
        assert!(start["ok"].as_bool().unwrap());
        assert_eq!(start["result"]["job_id"], job_id);
        for phase in ["running", "finished"] {
            let browser = read_ws_job_phase(&mut ws, phase);
            let mqtt = wait_app_job(&mut app, handle, |job| job["phase"] == phase);
            assert_same_job_commit(&browser, &mqtt);
        }
        let final_snapshot = hub.snapshot();
        assert_eq!(final_snapshot.runtime["state"]["job"]["phase"], "finished");
        assert_eq!(
            final_snapshot.runtime["state"]["job"]["progress"]["percent"],
            100
        );

        ws.close(None).unwrap();
        app.close(handle).unwrap();
    }

    #[test]
    fn download_events_poll_mqtt_between_observer_fan_outs() {
        const CHILD_ENV: &str = "IOT_PANEL_BACKPRESSURE_TEST_CHILD";
        if std::env::var_os(CHILD_ENV).is_none() {
            let status = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "integration_tests::download_events_poll_mqtt_between_observer_fan_outs",
                    "--nocapture",
                ])
                .env(CHILD_ENV, "1")
                .status()
                .unwrap();
            assert!(status.success(), "backpressure child test failed");
            return;
        }

        let broker = MockMqttBroker::start_for_devices("A", ["A".to_string()]).unwrap();
        let gcode = Box::leak(vec![b'\n'; 33_762].into_boxed_slice());
        let gcode_url = start_gcode_server(gcode);
        let mut runtime = CRuntime::new("A", "boot-backpressure-test", 1000.0).unwrap();
        for (request_id, observer) in [
            "stale-1", "stale-2", "stale-3", "stale-4", "stale-5", "stale-6", "stale-7",
        ]
        .into_iter()
        .enumerate()
        {
            let request_id = request_id as u64 + 1;
            runtime
                .feed_frame(&Frame::req(
                    Addr::new("client", observer),
                    Addr::new("device", "A"),
                    request_id,
                    json!({
                        "request_id": request_id,
                        "method": "device.device.get_status",
                        "params": {},
                    }),
                ))
                .unwrap();
            while runtime.poll_frame().unwrap().is_some() {}
        }
        runtime
            .feed_frame(&Frame::req(
                Addr::new("client", "A"),
                Addr::new("device", "A"),
                8,
                json!({
                    "request_id": 8,
                    "method": "device.job.download",
                    "params": { "file_url": gcode_url },
                }),
            ))
            .unwrap();
        while runtime.poll_frame().unwrap().is_some() {}
        let initial = runtime.snapshot().unwrap();
        let hub = Arc::new(PanelHub::new(PanelSnapshot::connecting(
            format!("mqtt://127.0.0.1:{}", broker.port()),
            "A".to_string(),
            "Cavo Virtual Device A".to_string(),
            initial,
        )));
        hub.set_connected();

        let mut device_transport =
            MqttTransport::new(MqttConfig::device("A", "127.0.0.1", broker.port()));
        device_transport.connect().unwrap();
        let (commands, command_receiver) = panel::engine::channel();
        let (_activation_sender, activation_receiver) = panel::engine::activation_channel();
        let mqtt_connected = Arc::new(AtomicBool::new(true));
        let engine_hub = Arc::clone(&hub);
        thread::spawn(move || {
            panel::engine::run(
                Some(device_transport),
                None,
                runtime,
                "A".to_string(),
                "camera-A".to_string(),
                engine_hub,
                command_receiver,
                activation_receiver,
                mqtt_connected,
            )
        });

        let deadline = Instant::now() + TIMEOUT;
        let downloaded = loop {
            let snapshot = hub.snapshot();
            if snapshot.runtime["state"]["job"]["phase"] == "downloaded" {
                break snapshot.runtime;
            }
            assert!(
                Instant::now() < deadline,
                "timed out waiting for backpressured download completion; last={}",
                snapshot.runtime
            );
            thread::sleep(Duration::from_millis(5));
        };
        assert_eq!(
            downloaded["state"]["job"]["progress"]["bytes_total"],
            33_762
        );
        drop(commands);
    }

    fn start_gcode_server(bytes: &'static [u8]) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = Vec::new();
            let mut byte = [0_u8; 1];
            while !request.ends_with(b"\r\n\r\n") {
                stream.read_exact(&mut byte).unwrap();
                request.push(byte[0]);
            }
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                bytes.len()
            )
            .unwrap();
            stream.write_all(bytes).unwrap();
        });
        format!("http://{address}/sample-raster.gcode")
    }

    fn start_camera_upload_server() -> (String, std::sync::mpsc::Receiver<Vec<u8>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let (sender, receiver) = std::sync::mpsc::sync_channel(1);
        thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut headers = Vec::new();
            let mut byte = [0_u8; 1];
            while !headers.ends_with(b"\r\n\r\n") {
                stream.read_exact(&mut byte).unwrap();
                headers.push(byte[0]);
            }
            let headers_text = String::from_utf8(headers).unwrap();
            assert!(headers_text.starts_with("PUT "));
            assert!(headers_text
                .to_ascii_lowercase()
                .contains("x-amz-meta-fixture: bed-main-v1"));
            if headers_text
                .to_ascii_lowercase()
                .contains("expect: 100-continue")
            {
                stream.write_all(b"HTTP/1.1 100 Continue\r\n\r\n").unwrap();
            }
            let content_length = headers_text
                .lines()
                .find_map(|line| {
                    let (name, value) = line.split_once(':')?;
                    name.eq_ignore_ascii_case("content-length")
                        .then(|| value.trim().parse::<usize>().unwrap())
                })
                .unwrap();
            let mut body = vec![0; content_length];
            stream.read_exact(&mut body).unwrap();
            // Keep command acceptance observably distinct from async ready.
            thread::sleep(Duration::from_millis(100));
            stream
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                .unwrap();
            sender.send(body).unwrap();
        });
        (format!("http://{address}/camera.jpg"), receiver)
    }

    fn ws_command(ws: &mut WsClient, id: &str, method: &str, params: Value) -> Value {
        ws.send(Message::Text(
            json!({ "v": 1, "type": "command", "id": id, "method": method, "params": params })
                .to_string()
                .into(),
        ))
        .unwrap();
        read_ws_until(ws, |message| {
            message["type"] == "command_result" && message["id"] == id
        })
    }

    fn read_ws_job_phase(ws: &mut WsClient, phase: &str) -> Value {
        read_ws_until(ws, |message| {
            message["type"] == "state" && message["state"]["job"]["phase"] == phase
        })
    }

    fn read_ws_until(ws: &mut WsClient, predicate: impl Fn(&Value) -> bool) -> Value {
        let deadline = Instant::now() + TIMEOUT;
        let mut last_message = Value::Null;
        while Instant::now() < deadline {
            match ws.read() {
                Ok(Message::Text(text)) => {
                    let value: Value = serde_json::from_str(&text).unwrap();
                    if predicate(&value) {
                        return value;
                    }
                    last_message = value;
                }
                Ok(_) => {}
                Err(tungstenite::Error::Io(error))
                    if matches!(
                        error.kind(),
                        std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock
                    ) => {}
                Err(error) => panic!("WebSocket read failed: {error}"),
            }
        }
        panic!("timed out waiting for WebSocket message; last={last_message}")
    }

    fn wait_app_job(
        app: &mut AppSdk,
        handle: DeviceHandle,
        predicate: impl Fn(&Value) -> bool,
    ) -> Value {
        let deadline = Instant::now() + TIMEOUT;
        while Instant::now() < deadline {
            match app.recv(handle).unwrap() {
                Some(AppMessage::Event { method, params })
                    if method.as_str() == "device.job.state" && predicate(&params) =>
                {
                    return params
                }
                _ => thread::sleep(Duration::from_millis(5)),
            }
        }
        panic!("timed out waiting for MQTT job.state")
    }

    fn wait_app_position(app: &mut AppSdk, handle: DeviceHandle, seq: u64) -> Value {
        let deadline = Instant::now() + TIMEOUT;
        while Instant::now() < deadline {
            match app.recv(handle).unwrap() {
                Some(AppMessage::Event { method, params })
                    if method.as_str() == "device.jog.position" && params["device_seq"] == seq =>
                {
                    return params
                }
                _ => thread::sleep(Duration::from_millis(5)),
            }
        }
        panic!("timed out waiting for MQTT jog.position")
    }

    fn assert_same_job_commit(browser: &Value, mqtt_job: &Value) {
        let browser_job = &browser["state"]["job"];
        assert_eq!(browser["runtime_id"], mqtt_job["runtime_id"]);
        assert_eq!(browser["seq"], mqtt_job["device_seq"]);
        assert_eq!(browser_job["job_id"], mqtt_job["job_id"]);
        assert_eq!(browser_job["phase"], mqtt_job["phase"]);
        assert_eq!(browser_job["progress"], mqtt_job["progress"]);
    }
}
