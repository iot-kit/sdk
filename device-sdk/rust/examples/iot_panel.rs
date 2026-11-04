//! Local WebSocket console backed by the C virtual-device runtime.
//!
//! Required environment:
//! - `IOT_TEST_BROKER_URL`: `mqtt://host:port` or `mqtts://host:port`
//! - `IOT_TEST_DEVICE_A_PASSWORD`: password for `device:A`
//!
//! Optional environment:
//! - `IOT_TEST_DEVICE_A_USERNAME`, default `device:A`
//! - `IOT_PANEL_ADDRESS`, default `127.0.0.1:8787`
//! - `IOT_PANEL_TIME_SCALE`, default `20`

#[cfg(test)]
#[path = "support/mqtt_broker/mod.rs"]
mod mqtt_broker;
#[path = "support/panel/mod.rs"]
mod panel;

use std::error::Error;
use std::sync::Arc;
use std::thread;
use std::time::{SystemTime, UNIX_EPOCH};

use iot_common::{MqttConfig, MqttTransport, Transport};
use panel::c_runtime::CRuntime;
use panel::model::{PanelHub, PanelSnapshot};
use panel::settings::PanelSettings;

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
    let settings = PanelSettings::from_env()?;
    let broker = settings.broker.display_url();
    let device_id = settings.device_id().to_string();
    let runtime_id = unique_runtime_id();
    let mut runtime = CRuntime::new(&device_id, &runtime_id, settings.time_scale)?;
    let initial_state = runtime.snapshot()?;
    let hub = Arc::new(PanelHub::new(PanelSnapshot::connecting(
        broker.clone(),
        device_id.clone(),
        initial_state,
    )));

    let mut transport = MqttTransport::new(
        MqttConfig::device(&device_id, settings.broker.host, settings.broker.port)
            .with_credentials(settings.device_username, settings.device_password)
            .with_tls(settings.broker.tls),
    );
    transport.connect()?;
    hub.set_connected();
    hub.log(format!("device MQTT session connected to {broker}"));

    let listener = panel::http::bind(settings.panel_address)?;
    let panel_address = listener.local_addr()?;
    let (commands, command_receiver) = panel::engine::channel();
    let http_hub = Arc::clone(&hub);
    let http_thread = thread::Builder::new()
        .name("iot-panel-http-listener".to_string())
        .spawn(move || panel::http::serve(listener, commands, http_hub))?;
    println!("iot-panel listening on http://{panel_address}/");
    println!("runtime_id: {runtime_id}");
    println!("broker: {broker}");
    panel::engine::run(transport, runtime, device_id, hub, command_receiver);
    match http_thread.join() {
        Ok(result) => result.map_err(Into::into),
        Err(_) => Err("HTTP server thread panicked".into()),
    }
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
    use iot_proto_core::Addr;
    use serde_json::{json, Value};
    use tungstenite::stream::MaybeTlsStream;
    use tungstenite::{Message, WebSocket};

    use super::*;
    use crate::mqtt_broker::MockMqttBroker;

    const TIMEOUT: Duration = Duration::from_secs(8);
    const SAMPLE_GCODE: &[u8] = include_bytes!(
        "../../../../../maker-kit/desktop-studio/docs/spec/v9-core-decouple-raster25d/sample-raster.gcode"
    );
    type WsClient = WebSocket<MaybeTlsStream<TcpStream>>;

    #[test]
    fn isolated_mqtt_and_websocket_share_c_runtime_state() {
        let broker = MockMqttBroker::start("A", "A").unwrap();
        let gcode_url = start_gcode_server(SAMPLE_GCODE);
        let mut runtime = CRuntime::new("A", "boot-isolated-test", 1000.0).unwrap();
        let initial = runtime.snapshot().unwrap();
        let hub = Arc::new(PanelHub::new(PanelSnapshot::connecting(
            format!("mqtt://127.0.0.1:{}", broker.port()),
            "A".to_string(),
            initial,
        )));
        hub.set_connected();

        let mut device_transport =
            MqttTransport::new(MqttConfig::device("A", "127.0.0.1", broker.port()));
        device_transport.connect().unwrap();
        let listener = panel::http::bind("127.0.0.1:0".parse().unwrap()).unwrap();
        let panel_address = listener.local_addr().unwrap();
        let (commands, command_receiver) = panel::engine::channel();
        let engine_hub = Arc::clone(&hub);
        thread::spawn(move || {
            panel::engine::run(
                device_transport,
                runtime,
                "A".to_string(),
                engine_hub,
                command_receiver,
            )
        });
        let http_hub = Arc::clone(&hub);
        thread::spawn(move || panel::http::serve(listener, commands, http_hub).unwrap());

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
            "indeterminate"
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

        ws_command(&mut ws, "load", "device.job.load", json!({}));
        for phase in ["loading", "loaded"] {
            let browser = read_ws_job_phase(&mut ws, phase);
            let mqtt = wait_app_job(&mut app, handle, |job| job["phase"] == phase);
            assert_same_job_commit(&browser, &mqtt);
        }

        ws_command(&mut ws, "start", "device.job.start", json!({}));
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
            stream
                .write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nConnection: close\r\n\r\n",
                )
                .unwrap();
            stream.write_all(bytes).unwrap();
        });
        format!("http://{address}/sample-raster.gcode")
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
        while Instant::now() < deadline {
            match ws.read() {
                Ok(Message::Text(text)) => {
                    let value: Value = serde_json::from_str(&text).unwrap();
                    if predicate(&value) {
                        return value;
                    }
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
        panic!("timed out waiting for WebSocket message")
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
