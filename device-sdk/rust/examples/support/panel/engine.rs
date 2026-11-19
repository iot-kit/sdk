use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, SyncSender};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use iot_common::{MqttTransport, Transport};
use iot_proto_core::{Addr, Frame, Kind};
use serde::Serialize;
use serde_json::{json, Value};

use super::c_runtime::{CRuntime, HostAction};
use super::camera_upload::{self, UploadEvent};
use super::diagnostics::Record;
use super::download::{self, DownloadEvent};
use super::model::PanelHub;

const LOOP_INTERVAL: Duration = Duration::from_millis(10);
const COMMAND_QUEUE_CAPACITY: usize = 32;
const DOWNLOAD_QUEUE_CAPACITY: usize = 64;
const CAMERA_UPLOAD_QUEUE_CAPACITY: usize = 8;
const PANEL_CLIENT_ID: &str = "local-panel";

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct SnapshotCursor {
    device_seq: u64,
    camera_seq: u64,
}

fn log_job_event(
    level: &str,
    event: &str,
    runtime: &mut CRuntime,
    job_id: Option<&str>,
    request_id: Option<u64>,
    details: Value,
) {
    let snapshot = runtime.snapshot().unwrap_or(Value::Null);
    let job = snapshot.pointer("/state/job").unwrap_or(&Value::Null);
    let timestamp_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    eprintln!(
        "{}",
        json!({
            "timestamp_ms": timestamp_ms,
            "level": level,
            "component": "iot-panel",
            "event": event,
            "runtime_id": snapshot.get("runtime_id"),
            "device_seq": snapshot.get("seq"),
            "job_id": job_id.or_else(|| job.get("job_id").and_then(Value::as_str)),
            "request_id": request_id,
            "phase": job.get("phase"),
            "details": details,
        })
    );
}

fn job_method(frame: &Frame) -> Option<&str> {
    frame
        .payload
        .get("method")
        .and_then(Value::as_str)
        .filter(|method| {
            matches!(
                *method,
                "device.job.download"
                    | "device.job.load"
                    | "device.job.start"
                    | "device.job.cancel"
            )
        })
}

pub struct EngineCommand {
    pub id: String,
    pub method: String,
    pub params: Value,
    pub reply: Sender<CommandResult>,
}

pub struct MqttActivation {
    pub transport: MqttTransport,
    pub reply: Sender<Result<(), String>>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CommandResult {
    pub v: u8,
    #[serde(rename = "type")]
    pub message_type: &'static str,
    pub id: String,
    pub ok: bool,
    pub accepted_seq: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<Value>,
}

impl CommandResult {
    pub fn engine_error(id: String, message: impl Into<String>) -> Self {
        Self {
            v: 1,
            message_type: "command_result",
            id,
            ok: false,
            accepted_seq: None,
            result: None,
            error: Some(json!({ "kind": "runtime", "message": message.into() })),
        }
    }

    fn from_payload(id: String, payload: Value, accepted_seq: u64) -> Self {
        if let Some(result) = payload.get("ok") {
            Self {
                v: 1,
                message_type: "command_result",
                id,
                ok: true,
                accepted_seq: Some(accepted_seq),
                result: Some(result.clone()),
                error: None,
            }
        } else {
            Self {
                v: 1,
                message_type: "command_result",
                id,
                ok: false,
                accepted_seq: Some(accepted_seq),
                result: None,
                error: Some(
                    payload
                        .get("err")
                        .cloned()
                        .unwrap_or_else(|| json!({ "kind": "invalid_response" })),
                ),
            }
        }
    }
}

pub fn channel() -> (SyncSender<EngineCommand>, Receiver<EngineCommand>) {
    mpsc::sync_channel(COMMAND_QUEUE_CAPACITY)
}

pub fn activation_channel() -> (SyncSender<MqttActivation>, Receiver<MqttActivation>) {
    mpsc::sync_channel(1)
}

#[allow(clippy::too_many_arguments)]
pub fn run(
    mut main_transport: Option<MqttTransport>,
    mut camera_transport: Option<MqttTransport>,
    mut runtime: CRuntime,
    device_id: String,
    camera_id: String,
    hub: Arc<PanelHub>,
    commands: Receiver<EngineCommand>,
    activations: Receiver<MqttActivation>,
    mqtt_connected: Arc<AtomicBool>,
) {
    let (download_sender, download_receiver) = mpsc::sync_channel(DOWNLOAD_QUEUE_CAPACITY);
    let (upload_sender, upload_receiver) = mpsc::sync_channel(CAMERA_UPLOAD_QUEUE_CAPACITY);
    let started = Instant::now();
    let mut next_request_id = 1_u64;
    let mut downloads = BTreeMap::<String, Vec<u8>>::new();
    let mut active_download = None::<String>;
    let mut published = runtime
        .snapshot()
        .ok()
        .and_then(|snapshot| snapshot_cursor(&snapshot))
        .unwrap_or_default();

    if let Err(error) = runtime.tick(0) {
        hub.error(format!("initial runtime tick failed: {error}"));
    }

    loop {
        while let Ok(activation) = activations.try_recv() {
            let started = Instant::now();
            Record {
                event: "mqtt_connect_start",
                operation: Some("main"),
                ..Default::default()
            }
            .emit();
            let mut transport = activation.transport;
            let result = transport
                .connect()
                .map_err(|_| "main MQTT connect failed".to_string());
            if result.is_ok() {
                if let Some(current) = main_transport.as_mut() {
                    let _ = current.close();
                }
                main_transport = Some(transport);
                mqtt_connected.store(true, Ordering::SeqCst);
            }
            Record {
                event: "mqtt_connect_end",
                operation: Some("main"),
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
            let _ = activation.reply.send(result);
        }
        match commands.recv_timeout(LOOP_INTERVAL) {
            Ok(command) => {
                let result = execute_command(
                    &mut runtime,
                    &mut main_transport,
                    &mut camera_transport,
                    &device_id,
                    &camera_id,
                    &mut next_request_id,
                    &hub,
                    &mut published,
                    command.id,
                    command.method,
                    command.params,
                );
                let _ = command.reply.send(result);
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }

        poll_mqtt(
            &mut main_transport,
            &mut camera_transport,
            &mut runtime,
            &device_id,
            &camera_id,
            &hub,
            &mut published,
            &mqtt_connected,
        );
        if let Err(error) = handle_host_actions(
            &mut runtime,
            &mut main_transport,
            &mut camera_transport,
            &device_id,
            &camera_id,
            &download_sender,
            &upload_sender,
            &mut downloads,
            &mut active_download,
            &hub,
            &mut published,
        ) {
            hub.error(error);
        }
        // Keep each observer fan-out within one MQTT request batch; poll below before the next.
        if let Ok(event) = download_receiver.try_recv() {
            if let Err(error) = handle_download_event(
                &mut runtime,
                &mut main_transport,
                &mut camera_transport,
                &device_id,
                &camera_id,
                event,
                &mut downloads,
                active_download.as_deref(),
                &hub,
                &mut published,
            ) {
                hub.error(error);
            }
            poll_mqtt(
                &mut main_transport,
                &mut camera_transport,
                &mut runtime,
                &device_id,
                &camera_id,
                &hub,
                &mut published,
                &mqtt_connected,
            );
        }
        while let Ok(event) = upload_receiver.try_recv() {
            if let Err(error) = handle_camera_upload_event(
                &mut runtime,
                &mut main_transport,
                &mut camera_transport,
                &device_id,
                &camera_id,
                event,
                &hub,
                &mut published,
            ) {
                hub.error(error);
            }
        }

        let now_ms = started.elapsed().as_millis().try_into().unwrap_or(u64::MAX);
        if let Err(error) = runtime.tick(now_ms) {
            hub.error(format!("runtime tick failed: {error}"));
        } else if let Err(error) = flush_committed(
            &mut runtime,
            &mut main_transport,
            &mut camera_transport,
            &device_id,
            &camera_id,
            &hub,
            &mut published,
            None,
        ) {
            hub.error(error);
        }
    }

    if let Some(transport) = main_transport.as_mut() {
        let _ = transport.close();
    }
    mqtt_connected.store(false, Ordering::SeqCst);
    if let Some(transport) = camera_transport.as_mut() {
        let _ = transport.close();
    }
}

#[allow(clippy::too_many_arguments)]
fn poll_mqtt(
    main_transport: &mut Option<MqttTransport>,
    camera_transport: &mut Option<MqttTransport>,
    runtime: &mut CRuntime,
    device_id: &str,
    camera_id: &str,
    hub: &PanelHub,
    published: &mut SnapshotCursor,
    mqtt_connected: &AtomicBool,
) {
    if let Err(error) = receive_mqtt(
        main_transport,
        camera_transport,
        runtime,
        device_id,
        camera_id,
        hub,
        published,
    ) {
        if mqtt_connected.swap(false, Ordering::SeqCst) {
            Record {
                event: "mqtt_state_changed",
                operation: Some("main"),
                state: Some("disconnected"),
                code: Some("mqtt_receive_failed"),
                ..Default::default()
            }
            .emit();
        }
        hub.error(error);
    }
}

#[allow(clippy::too_many_arguments)]
fn execute_command(
    runtime: &mut CRuntime,
    main_transport: &mut Option<MqttTransport>,
    camera_transport: &mut Option<MqttTransport>,
    device_id: &str,
    camera_id: &str,
    next_request_id: &mut u64,
    hub: &PanelHub,
    published: &mut SnapshotCursor,
    id: String,
    method: String,
    params: Value,
) -> CommandResult {
    let request_id = *next_request_id;
    *next_request_id = next_request_id.saturating_add(1);
    let is_camera = method.starts_with("device.camera.");
    let traced_method = matches!(
        method.as_str(),
        "device.job.download" | "device.job.load" | "device.job.start" | "device.job.cancel"
    )
    .then(|| method.clone());
    if let Some(traced_method) = traced_method.as_deref() {
        log_job_event(
            "info",
            "job_command_received",
            runtime,
            None,
            Some(request_id),
            json!({"method": traced_method, "source": PANEL_CLIENT_ID}),
        );
    }
    let before = *published;
    let frame = Frame::req(
        Addr::new("client", PANEL_CLIENT_ID),
        Addr::new("device", if is_camera { camera_id } else { device_id }),
        request_id,
        json!({
            "request_id": request_id,
            "method": method,
            "params": params,
        }),
    );
    if let Err(error) = runtime.feed_frame(&frame) {
        return CommandResult::engine_error(id, error);
    }
    let response = match flush_committed(
        runtime,
        main_transport,
        camera_transport,
        device_id,
        camera_id,
        hub,
        published,
        Some(request_id),
    ) {
        Ok(response) => response,
        Err(error) => return CommandResult::engine_error(id, error),
    };
    if let Some(traced_method) = traced_method.as_deref() {
        let accepted = response
            .as_ref()
            .and_then(|payload| payload.get("ok"))
            .is_some();
        let state_changed = *published != before;
        log_job_event(
            if accepted { "info" } else { "warn" },
            "job_command_routed",
            runtime,
            None,
            Some(request_id),
            json!({
                "method": traced_method,
                "accepted": accepted,
                "state_changed": state_changed,
                "event_emitted": state_changed.then_some("device.job.state"),
            }),
        );
    }
    let cursor = runtime
        .snapshot()
        .ok()
        .and_then(|snapshot| snapshot_cursor(&snapshot))
        .unwrap_or(*published);
    let accepted_seq = if is_camera {
        cursor.camera_seq
    } else {
        cursor.device_seq
    };
    match response {
        Some(payload) => CommandResult::from_payload(id, payload, accepted_seq),
        None => CommandResult::engine_error(id, "C runtime did not emit a Response"),
    }
}

fn receive_mqtt(
    main_transport: &mut Option<MqttTransport>,
    camera_transport: &mut Option<MqttTransport>,
    runtime: &mut CRuntime,
    device_id: &str,
    camera_id: &str,
    hub: &PanelHub,
    published: &mut SnapshotCursor,
) -> Result<(), String> {
    loop {
        let frame = match main_transport.as_mut() {
            Some(transport) => transport
                .try_recv_frame()
                .map_err(|error| format!("main MQTT receive failed: {error}"))?,
            None => None,
        };
        let Some(frame) = frame else {
            break;
        };
        let traced_method = job_method(&frame).map(str::to_string);
        let request_id = frame.request_id;
        let source = frame.source.id.clone();
        let before = *published;
        if let Some(traced_method) = traced_method.as_deref() {
            log_job_event(
                "info",
                "job_command_received",
                runtime,
                None,
                request_id,
                json!({"method": traced_method, "source": source}),
            );
        }
        runtime
            .feed_frame(&frame)
            .map_err(|error| format!("C runtime rejected MQTT frame: {error}"))?;
        flush_committed(
            runtime,
            main_transport,
            camera_transport,
            device_id,
            camera_id,
            hub,
            published,
            None,
        )?;
        if let Some(traced_method) = traced_method.as_deref() {
            let state_changed = *published != before;
            log_job_event(
                if state_changed { "info" } else { "warn" },
                "job_command_routed",
                runtime,
                None,
                request_id,
                json!({
                    "method": traced_method,
                    "state_changed": state_changed,
                    "event_emitted": state_changed.then_some("device.job.state"),
                }),
            );
        }
    }
    loop {
        let frame = match camera_transport.as_mut() {
            Some(transport) => transport
                .try_recv_frame()
                .map_err(|error| format!("camera MQTT receive failed: {error}"))?,
            None => None,
        };
        let Some(frame) = frame else {
            return Ok(());
        };
        runtime
            .feed_frame(&frame)
            .map_err(|error| format!("C runtime rejected camera MQTT frame: {error}"))?;
        flush_committed(
            runtime,
            main_transport,
            camera_transport,
            device_id,
            camera_id,
            hub,
            published,
            None,
        )?;
    }
}

#[allow(clippy::too_many_arguments)]
fn handle_host_actions(
    runtime: &mut CRuntime,
    main_transport: &mut Option<MqttTransport>,
    camera_transport: &mut Option<MqttTransport>,
    device_id: &str,
    camera_id: &str,
    download_sender: &SyncSender<DownloadEvent>,
    upload_sender: &SyncSender<UploadEvent>,
    downloads: &mut BTreeMap<String, Vec<u8>>,
    active_download: &mut Option<String>,
    hub: &PanelHub,
    published: &mut SnapshotCursor,
) -> Result<(), String> {
    while let Some(action) = runtime.poll_host_action()? {
        match action {
            HostAction::Download { job_id, url } => {
                downloads.clear();
                *active_download = Some(job_id.clone());
                log_job_event(
                    "info",
                    "job_download_started",
                    runtime,
                    Some(&job_id),
                    None,
                    json!({"host_action": "http_get", "url_logged": false}),
                );
                download::start(job_id, url, download_sender.clone());
            }
            HostAction::LoadGcode { job_id } => {
                if let Some(bytes) = downloads.remove(&job_id) {
                    let bytes_received = bytes.len();
                    log_job_event(
                        "info",
                        "job_load_started",
                        runtime,
                        Some(&job_id),
                        None,
                        json!({"bytes_received": bytes_received}),
                    );
                    runtime.load_gcode(&job_id, &bytes)?;
                } else {
                    log_job_event(
                        "error",
                        "job_load_failed",
                        runtime,
                        Some(&job_id),
                        None,
                        json!({"code": "download_buffer_unavailable"}),
                    );
                    runtime.download_failed(&job_id, "downloaded G-code is unavailable")?;
                }
                flush_committed(
                    runtime,
                    main_transport,
                    camera_transport,
                    device_id,
                    camera_id,
                    hub,
                    published,
                    None,
                )?;
                let snapshot = runtime.snapshot()?;
                let phase = snapshot
                    .pointer("/state/job/phase")
                    .and_then(Value::as_str)
                    .unwrap_or("unknown");
                log_job_event(
                    if phase == "loaded" { "info" } else { "error" },
                    "job_load_parsed",
                    runtime,
                    Some(&job_id),
                    None,
                    json!({
                        "parse_result": if phase == "loaded" { "ok" } else { "failed" },
                        "event_emitted": "device.job.state",
                    }),
                );
            }
            HostAction::UploadCamera {
                capture_id,
                image_id,
                url,
                headers_json,
                fixture_id,
            } => {
                if image_id.is_empty() {
                    runtime.camera_upload_failed(
                        &capture_id,
                        "invalid_image_id",
                        "camera upload image_id is empty",
                        false,
                    )?;
                } else {
                    camera_upload::start(
                        capture_id,
                        url,
                        headers_json,
                        fixture_id,
                        upload_sender.clone(),
                    );
                }
            }
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn handle_download_event(
    runtime: &mut CRuntime,
    main_transport: &mut Option<MqttTransport>,
    camera_transport: &mut Option<MqttTransport>,
    device_id: &str,
    camera_id: &str,
    event: DownloadEvent,
    downloads: &mut BTreeMap<String, Vec<u8>>,
    active_download: Option<&str>,
    hub: &PanelHub,
    published: &mut SnapshotCursor,
) -> Result<(), String> {
    let event_job = match &event {
        DownloadEvent::HttpResponse { job_id, .. }
        | DownloadEvent::Progress { job_id, .. }
        | DownloadEvent::Complete { job_id, .. }
        | DownloadEvent::Failed { job_id, .. } => job_id,
    };
    if active_download != Some(event_job.as_str()) {
        return Ok(());
    }
    let mut completion_log = None::<(&str, &str, String, Value)>;
    match event {
        DownloadEvent::HttpResponse {
            job_id,
            status,
            bytes_total,
            elapsed_ms,
        } => {
            log_job_event(
                "info",
                "job_download_http_response",
                runtime,
                Some(&job_id),
                None,
                json!({
                    "status": status,
                    "bytes_total": bytes_total,
                    "elapsed_ms": elapsed_ms,
                }),
            );
            return Ok(());
        }
        DownloadEvent::Progress {
            job_id,
            bytes_received,
            bytes_total,
        } => runtime.download_progress(&job_id, bytes_received, bytes_total)?,
        DownloadEvent::Complete {
            job_id,
            bytes,
            elapsed_ms,
        } => {
            let bytes_received = bytes.len();
            downloads.insert(job_id.clone(), bytes);
            runtime.download_complete(&job_id)?;
            completion_log = Some((
                "info",
                "job_download_completed",
                job_id,
                json!({
                    "bytes_received": bytes_received,
                    "elapsed_ms": elapsed_ms,
                    "event_emitted": "device.job.state",
                }),
            ));
        }
        DownloadEvent::Failed {
            job_id,
            code,
            message,
            status,
            elapsed_ms,
        } => {
            runtime.download_failed(&job_id, message)?;
            completion_log = Some((
                "error",
                "job_download_failed",
                job_id,
                json!({
                    "code": code,
                    "status": status,
                    "elapsed_ms": elapsed_ms,
                    "event_emitted": "device.job.state",
                }),
            ));
        }
    }
    flush_committed(
        runtime,
        main_transport,
        camera_transport,
        device_id,
        camera_id,
        hub,
        published,
        None,
    )?;
    if let Some((level, event, job_id, details)) = completion_log {
        log_job_event(level, event, runtime, Some(&job_id), None, details);
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn handle_camera_upload_event(
    runtime: &mut CRuntime,
    main_transport: &mut Option<MqttTransport>,
    camera_transport: &mut Option<MqttTransport>,
    device_id: &str,
    camera_id: &str,
    event: UploadEvent,
    hub: &PanelHub,
    published: &mut SnapshotCursor,
) -> Result<(), String> {
    match event {
        UploadEvent::Complete {
            capture_id,
            captured_at,
        } => runtime.camera_upload_complete(&capture_id, &captured_at)?,
        UploadEvent::Failed {
            capture_id,
            code,
            message,
            retryable,
        } => runtime.camera_upload_failed(&capture_id, code, &message, retryable)?,
    }
    flush_committed(
        runtime,
        main_transport,
        camera_transport,
        device_id,
        camera_id,
        hub,
        published,
        None,
    )?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn flush_committed(
    runtime: &mut CRuntime,
    main_transport: &mut Option<MqttTransport>,
    camera_transport: &mut Option<MqttTransport>,
    device_id: &str,
    camera_id: &str,
    hub: &PanelHub,
    published: &mut SnapshotCursor,
    local_request_id: Option<u64>,
) -> Result<Option<Value>, String> {
    let response = route_outputs(
        runtime,
        main_transport,
        camera_transport,
        device_id,
        camera_id,
        local_request_id,
    )?;
    let snapshot = runtime.snapshot()?;
    let cursor = snapshot_cursor(&snapshot)
        .ok_or_else(|| "C runtime snapshot has no numeric seq values".to_string())?;
    if cursor != *published {
        hub.publish_runtime(snapshot);
        *published = cursor;
    }
    Ok(response)
}

fn route_outputs(
    runtime: &mut CRuntime,
    main_transport: &mut Option<MqttTransport>,
    camera_transport: &mut Option<MqttTransport>,
    device_id: &str,
    camera_id: &str,
    local_request_id: Option<u64>,
) -> Result<Option<Value>, String> {
    let mut response = None;
    while let Some(frame) = runtime.poll_frame()? {
        if frame.target.role == "client" && frame.target.id == PANEL_CLIENT_ID {
            if frame.kind == Kind::Resp && frame.request_id == local_request_id {
                response = Some(frame.payload);
            }
            continue;
        }
        if frame.source.id == device_id {
            main_transport
                .as_mut()
                .ok_or_else(|| "main MQTT transport is unavailable".to_string())?
                .send_frame(frame)
                .map_err(|error| format!("main MQTT send failed: {error}"))?;
        } else if frame.source.id == camera_id {
            camera_transport
                .as_mut()
                .ok_or_else(|| "camera MQTT transport is unavailable".to_string())?
                .send_frame(frame)
                .map_err(|error| format!("camera MQTT send failed: {error}"))?;
        } else {
            return Err(format!(
                "C runtime emitted unknown source identity {}",
                frame.source.id
            ));
        }
    }
    Ok(response)
}

fn snapshot_cursor(snapshot: &Value) -> Option<SnapshotCursor> {
    Some(SnapshotCursor {
        device_seq: snapshot.get("seq")?.as_u64()?,
        camera_seq: snapshot.get("camera_seq")?.as_u64()?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_result_preserves_protocol_success_error_and_acceptance_seq() {
        let success = CommandResult::from_payload("a".to_string(), json!({ "ok": {"n": 1} }), 9);
        assert!(success.ok);
        assert_eq!(success.accepted_seq, Some(9));
        assert_eq!(success.result.unwrap()["n"], 1);

        let failure = CommandResult::from_payload(
            "b".to_string(),
            json!({ "err": {"kind": "bad_params", "message": "no"} }),
            10,
        );
        assert!(!failure.ok);
        assert_eq!(failure.accepted_seq, Some(10));
        assert_eq!(failure.error.unwrap()["kind"], "bad_params");
    }
}
