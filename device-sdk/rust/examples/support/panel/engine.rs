use std::collections::BTreeMap;
use std::sync::mpsc::{self, Receiver, Sender, SyncSender};
use std::sync::Arc;
use std::time::{Duration, Instant};

use iot_common::{MqttTransport, Transport};
use iot_proto_core::{Addr, Frame, Kind};
use serde::Serialize;
use serde_json::{json, Value};

use super::c_runtime::{CRuntime, HostAction};
use super::download::{self, DownloadEvent};
use super::model::PanelHub;

const LOOP_INTERVAL: Duration = Duration::from_millis(10);
const COMMAND_QUEUE_CAPACITY: usize = 32;
const DOWNLOAD_QUEUE_CAPACITY: usize = 64;
const PANEL_CLIENT_ID: &str = "local-panel";

pub struct EngineCommand {
    pub id: String,
    pub method: String,
    pub params: Value,
    pub reply: Sender<CommandResult>,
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

pub fn run(
    mut transport: MqttTransport,
    mut runtime: CRuntime,
    device_id: String,
    hub: Arc<PanelHub>,
    commands: Receiver<EngineCommand>,
) {
    let (download_sender, download_receiver) = mpsc::sync_channel(DOWNLOAD_QUEUE_CAPACITY);
    let started = Instant::now();
    let mut next_request_id = 1_u64;
    let mut downloads = BTreeMap::<String, Vec<u8>>::new();
    let mut active_download = None::<String>;
    let mut published_seq = runtime
        .snapshot()
        .ok()
        .and_then(|snapshot| snapshot.get("seq").and_then(Value::as_u64))
        .unwrap_or(0);

    if let Err(error) = runtime.tick(0) {
        hub.error(format!("initial runtime tick failed: {error}"));
    }

    loop {
        match commands.recv_timeout(LOOP_INTERVAL) {
            Ok(command) => {
                let result = execute_command(
                    &mut runtime,
                    &mut transport,
                    &device_id,
                    &mut next_request_id,
                    &hub,
                    &mut published_seq,
                    command.id,
                    command.method,
                    command.params,
                );
                let _ = command.reply.send(result);
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }

        if let Err(error) = receive_mqtt(&mut transport, &mut runtime, &hub, &mut published_seq) {
            hub.error(error);
        }
        if let Err(error) = handle_host_actions(
            &mut runtime,
            &mut transport,
            &download_sender,
            &mut downloads,
            &mut active_download,
            &hub,
            &mut published_seq,
        ) {
            hub.error(error);
        }
        while let Ok(event) = download_receiver.try_recv() {
            if let Err(error) = handle_download_event(
                &mut runtime,
                &mut transport,
                event,
                &mut downloads,
                active_download.as_deref(),
                &hub,
                &mut published_seq,
            ) {
                hub.error(error);
            }
        }

        let now_ms = started.elapsed().as_millis().try_into().unwrap_or(u64::MAX);
        if let Err(error) = runtime.tick(now_ms) {
            hub.error(format!("runtime tick failed: {error}"));
        } else if let Err(error) =
            flush_committed(&mut runtime, &mut transport, &hub, &mut published_seq, None)
        {
            hub.error(error);
        }
    }

    let _ = transport.close();
}

#[allow(clippy::too_many_arguments)]
fn execute_command(
    runtime: &mut CRuntime,
    transport: &mut MqttTransport,
    device_id: &str,
    next_request_id: &mut u64,
    hub: &PanelHub,
    published_seq: &mut u64,
    id: String,
    method: String,
    params: Value,
) -> CommandResult {
    let request_id = *next_request_id;
    *next_request_id = next_request_id.saturating_add(1);
    let frame = Frame::req(
        Addr::new("client", PANEL_CLIENT_ID),
        Addr::new("device", device_id),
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
    let response = match flush_committed(runtime, transport, hub, published_seq, Some(request_id)) {
        Ok(response) => response,
        Err(error) => return CommandResult::engine_error(id, error),
    };
    let accepted_seq = runtime
        .snapshot()
        .ok()
        .and_then(|snapshot| snapshot.get("seq").and_then(Value::as_u64))
        .unwrap_or(*published_seq);
    match response {
        Some(payload) => CommandResult::from_payload(id, payload, accepted_seq),
        None => CommandResult::engine_error(id, "C runtime did not emit a Response"),
    }
}

fn receive_mqtt(
    transport: &mut MqttTransport,
    runtime: &mut CRuntime,
    hub: &PanelHub,
    published_seq: &mut u64,
) -> Result<(), String> {
    loop {
        let frame = transport
            .try_recv_frame()
            .map_err(|error| format!("MQTT receive failed: {error}"))?;
        let Some(frame) = frame else {
            return Ok(());
        };
        runtime
            .feed_frame(&frame)
            .map_err(|error| format!("C runtime rejected MQTT frame: {error}"))?;
        flush_committed(runtime, transport, hub, published_seq, None)?;
    }
}

#[allow(clippy::too_many_arguments)]
fn handle_host_actions(
    runtime: &mut CRuntime,
    transport: &mut MqttTransport,
    download_sender: &SyncSender<DownloadEvent>,
    downloads: &mut BTreeMap<String, Vec<u8>>,
    active_download: &mut Option<String>,
    hub: &PanelHub,
    published_seq: &mut u64,
) -> Result<(), String> {
    while let Some(action) = runtime.poll_host_action()? {
        match action {
            HostAction::Download { job_id, url } => {
                downloads.clear();
                *active_download = Some(job_id.clone());
                download::start(job_id, url, download_sender.clone());
            }
            HostAction::LoadGcode { job_id } => {
                if let Some(bytes) = downloads.remove(&job_id) {
                    runtime.load_gcode(&job_id, &bytes)?;
                } else {
                    runtime.download_failed(&job_id, "downloaded G-code is unavailable")?;
                }
                flush_committed(runtime, transport, hub, published_seq, None)?;
            }
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn handle_download_event(
    runtime: &mut CRuntime,
    transport: &mut MqttTransport,
    event: DownloadEvent,
    downloads: &mut BTreeMap<String, Vec<u8>>,
    active_download: Option<&str>,
    hub: &PanelHub,
    published_seq: &mut u64,
) -> Result<(), String> {
    let event_job = match &event {
        DownloadEvent::Progress { job_id, .. }
        | DownloadEvent::Complete { job_id, .. }
        | DownloadEvent::Failed { job_id, .. } => job_id,
    };
    if active_download != Some(event_job.as_str()) {
        return Ok(());
    }
    match event {
        DownloadEvent::Progress {
            job_id,
            bytes_received,
            bytes_total,
        } => runtime.download_progress(&job_id, bytes_received, bytes_total)?,
        DownloadEvent::Complete { job_id, bytes } => {
            downloads.insert(job_id.clone(), bytes);
            runtime.download_complete(&job_id)?;
        }
        DownloadEvent::Failed { job_id, reason } => {
            runtime.download_failed(&job_id, &reason)?;
        }
    }
    flush_committed(runtime, transport, hub, published_seq, None)?;
    Ok(())
}

fn flush_committed(
    runtime: &mut CRuntime,
    transport: &mut MqttTransport,
    hub: &PanelHub,
    published_seq: &mut u64,
    local_request_id: Option<u64>,
) -> Result<Option<Value>, String> {
    let response = route_outputs(runtime, transport, local_request_id)?;
    let snapshot = runtime.snapshot()?;
    let seq = snapshot
        .get("seq")
        .and_then(Value::as_u64)
        .ok_or_else(|| "C runtime snapshot has no numeric seq".to_string())?;
    if seq > *published_seq {
        hub.publish_runtime(snapshot);
        *published_seq = seq;
    }
    Ok(response)
}

fn route_outputs(
    runtime: &mut CRuntime,
    transport: &mut MqttTransport,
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
        transport
            .send_frame(frame)
            .map_err(|error| format!("MQTT send failed: {error}"))?;
    }
    Ok(response)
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
