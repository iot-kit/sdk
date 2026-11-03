use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, SyncSender};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use iot_app::{AppMessage, AppSdk, DeviceHandle};
use iot_common::{SdkError, SdkErrorKind};
use iot_device::{DevicePoll, DeviceRuntime, VirtualIo};
use iot_proto_core::{RequestId, Response, ResponseResult};
use serde::Serialize;
use serde_json::{json, Value};

use super::model::{
    device_snapshot, request_log_summary, response_log_summary, PanelAction, PanelHub,
};

const POLL_INTERVAL: Duration = Duration::from_millis(10);
const COMMAND_TIMEOUT: Duration = Duration::from_secs(15);
const COMMAND_QUEUE_CAPACITY: usize = 32;

pub struct EngineCommand {
    pub action: PanelAction,
    pub reply: Sender<CommandResult>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CommandResult {
    pub action: String,
    pub ok: bool,
    pub request_id: Option<u64>,
    pub response: Option<Response>,
    pub event_count: usize,
    pub error: Option<String>,
}

impl CommandResult {
    fn engine_failure(action: PanelAction, request_id: Option<RequestId>, error: String) -> Self {
        Self {
            action: action.as_str().to_string(),
            ok: false,
            request_id,
            response: None,
            event_count: 0,
            error: Some(error),
        }
    }

    pub fn is_engine_failure(&self) -> bool {
        self.response.is_none()
    }
}

pub fn channel() -> (SyncSender<EngineCommand>, Receiver<EngineCommand>) {
    mpsc::sync_channel(COMMAND_QUEUE_CAPACITY)
}

pub fn run(
    mut app: AppSdk,
    mut device: DeviceRuntime<VirtualIo>,
    handle: DeviceHandle,
    hub: Arc<PanelHub>,
    commands: Receiver<EngineCommand>,
) {
    let mut healthy = true;

    loop {
        match commands.recv_timeout(POLL_INTERVAL) {
            Ok(EngineCommand { action, reply }) => {
                let result = execute_command(&mut app, &mut device, handle, &hub, action);
                let _ = reply.send(result);
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => {
                let _ = app.close(handle);
                let _ = device.close();
                return;
            }
        }

        if healthy {
            if let Err(error) = poll_idle(&mut app, &mut device, handle, &hub) {
                healthy = !error.connection_failed;
                record_engine_error(&hub, None, None, error.message, error.connection_failed);
            }
        }
    }
}

struct PollFailure {
    message: String,
    connection_failed: bool,
}

impl PollFailure {
    fn new(context: &str, error: SdkError) -> Self {
        Self {
            message: format!("{context}: {error}"),
            connection_failed: is_connection_failure(error.kind),
        }
    }
}

fn poll_idle(
    app: &mut AppSdk,
    device: &mut DeviceRuntime<VirtualIo>,
    handle: DeviceHandle,
    hub: &PanelHub,
) -> Result<(), PollFailure> {
    if let Some(poll) = device
        .poll()
        .map_err(|error| PollFailure::new("device poll failed", error))?
    {
        observe_device_poll(hub, poll);
    }

    if let Some(message) = app
        .recv(handle)
        .map_err(|error| PollFailure::new("app receive failed", error))?
    {
        observe_idle_app_message(hub, message);
    }

    update_device_snapshot(hub, device);
    Ok(())
}

fn is_connection_failure(kind: SdkErrorKind) -> bool {
    matches!(
        kind,
        SdkErrorKind::Transport
            | SdkErrorKind::Disconnected
            | SdkErrorKind::Closed
            | SdkErrorKind::Io
    )
}

fn execute_command(
    app: &mut AppSdk,
    device: &mut DeviceRuntime<VirtualIo>,
    handle: DeviceHandle,
    hub: &PanelHub,
    action: PanelAction,
) -> CommandResult {
    let (method, params) = action.request();
    let request_id = match app.send(handle, method, params.clone()) {
        Ok(request_id) => request_id,
        Err(error) => {
            let message = format!("app send failed for {method}: {error}");
            record_engine_error(hub, None, Some(method), message.clone(), true);
            return CommandResult::engine_failure(action, None, message);
        }
    };

    hub.update(|snapshot| {
        snapshot.last_request_id = Some(request_id);
        snapshot.last_method = Some(method.to_string());
        snapshot.last_response = None;
        snapshot.last_error = None;
    });
    hub.log(
        "app_to_device",
        "info",
        Some(request_id),
        Some(method),
        request_log_summary(method, &params),
    );

    let deadline = Instant::now() + COMMAND_TIMEOUT;
    let mut device_handled = false;
    let mut expected_events = None;
    let mut response = None;
    let mut event_count = 0;

    while Instant::now() < deadline {
        match device.poll() {
            Ok(Some(poll)) => {
                if let ObservedDevicePoll::Handled {
                    request_id: observed,
                    event_count: expected,
                } = observe_device_poll(hub, poll)
                {
                    if observed == request_id {
                        device_handled = true;
                        expected_events = Some(expected);
                    }
                }
            }
            Ok(None) => {}
            Err(error) => {
                let message = format!("device poll failed while waiting for {method}: {error}");
                record_engine_error(hub, Some(request_id), Some(method), message.clone(), true);
                return CommandResult::engine_failure(action, Some(request_id), message);
            }
        }

        match app.recv(handle) {
            Ok(Some(AppMessage::Response {
                request_id: observed,
                response: observed_response,
            })) if observed == request_id => {
                log_app_response(hub, request_id, &observed_response);
                response = Some(observed_response);
            }
            Ok(Some(AppMessage::Event { method, params })) => {
                event_count += 1;
                log_app_event(hub, Some(request_id), &method, &params);
            }
            Ok(Some(AppMessage::Failed {
                request_id: observed,
                reason,
            })) if observed == request_id => {
                let message = format!("request {request_id} failed: {reason}");
                record_engine_error(hub, Some(request_id), Some(method), message.clone(), false);
                return CommandResult::engine_failure(action, Some(request_id), message);
            }
            Ok(Some(other)) => observe_idle_app_message(hub, other),
            Ok(None) => {}
            Err(error) => {
                let message = format!("app receive failed while waiting for {method}: {error}");
                record_engine_error(hub, Some(request_id), Some(method), message.clone(), true);
                return CommandResult::engine_failure(action, Some(request_id), message);
            }
        }

        update_device_snapshot(hub, device);

        if device_handled
            && response.is_some()
            && expected_events.is_some_and(|expected| event_count >= expected)
        {
            break;
        }
        thread::sleep(POLL_INTERVAL);
    }

    let Some(response) = response else {
        let message = format!("{method} timed out waiting for Response");
        record_engine_error(hub, Some(request_id), Some(method), message.clone(), false);
        return CommandResult::engine_failure(action, Some(request_id), message);
    };

    if !device_handled
        || expected_events
            .map(|expected| event_count < expected)
            .unwrap_or(true)
    {
        let message = format!(
            "{method} received Response but timed out waiting for {expected_events:?} Event(s)"
        );
        record_engine_error(hub, Some(request_id), Some(method), message.clone(), false);
        return CommandResult::engine_failure(action, Some(request_id), message);
    }

    CommandResult {
        action: action.as_str().to_string(),
        ok: response.is_ok(),
        request_id: Some(request_id),
        response: Some(response),
        event_count,
        error: None,
    }
}

enum ObservedDevicePoll {
    Handled {
        request_id: RequestId,
        event_count: usize,
    },
    Other,
}

fn observe_device_poll(hub: &PanelHub, poll: DevicePoll) -> ObservedDevicePoll {
    match poll {
        DevicePoll::Handled {
            request_id,
            method,
            response,
            events,
            ..
        } => {
            let level = if response.is_ok() { "info" } else { "error" };
            hub.log(
                "system",
                level,
                Some(request_id),
                Some(method.as_str()),
                format!(
                    "device handled request: {}; emitted {} Event(s)",
                    response_log_summary(&response),
                    events.len()
                ),
            );
            ObservedDevicePoll::Handled {
                request_id,
                event_count: events.len(),
            }
        }
        DevicePoll::Other(incoming) => {
            hub.log(
                "system",
                "info",
                None,
                None,
                format!("device observed unsolicited inbound: {incoming:?}"),
            );
            ObservedDevicePoll::Other
        }
    }
}

fn observe_idle_app_message(hub: &PanelHub, message: AppMessage) {
    match message {
        AppMessage::Response {
            request_id,
            response,
        } => log_app_response(hub, request_id, &response),
        AppMessage::Event { method, params } => {
            log_app_event(hub, None, &method, &params);
        }
        AppMessage::Failed { request_id, reason } => {
            let message = format!("request {request_id} failed: {reason}");
            record_engine_error(hub, Some(request_id), None, message, false);
        }
    }
}

fn log_app_response(hub: &PanelHub, request_id: RequestId, response: &Response) {
    let response_value = serde_json::to_value(response)
        .unwrap_or_else(|error| json!({ "serialization_error": error.to_string() }));
    let protocol_error = match &response.result {
        ResponseResult::Ok(_) => None,
        ResponseResult::Err(error) => Some(error.message.clone()),
    };
    hub.update(|snapshot| {
        snapshot.last_request_id = Some(request_id);
        snapshot.last_response = Some(response_value);
        snapshot.last_error = protocol_error.clone();
    });
    hub.log(
        "device_to_app",
        if response.is_ok() { "info" } else { "error" },
        Some(request_id),
        None,
        response_log_summary(response),
    );
}

fn log_app_event(
    hub: &PanelHub,
    request_id: Option<RequestId>,
    method: &iot_proto_core::Method,
    params: &Value,
) {
    hub.log(
        "device_to_app",
        "info",
        request_id,
        Some(method.as_str()),
        format!("event {} params={params}", method.as_str()),
    );
}

fn update_device_snapshot(hub: &PanelHub, device: &DeviceRuntime<VirtualIo>) {
    let snapshot = device_snapshot(device.behavior());
    hub.update(|state| state.device = snapshot);
}

fn record_engine_error(
    hub: &PanelHub,
    request_id: Option<RequestId>,
    method: Option<&str>,
    message: String,
    connection_failed: bool,
) {
    hub.update(|snapshot| {
        if connection_failed {
            snapshot.connection_status = "error".to_string();
        }
        snapshot.last_error = Some(message.clone());
    });
    hub.log("error", "error", request_id, method, message);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn engine_failure_never_fabricates_a_response() {
        let result = CommandResult::engine_failure(
            PanelAction::GetStatus,
            Some(7),
            "transport failed".to_string(),
        );
        assert!(result.is_engine_failure());
        assert!(!result.ok);
        assert_eq!(result.request_id, Some(7));
        assert!(result.response.is_none());
        assert_eq!(result.error.as_deref(), Some("transport failed"));
    }

    #[test]
    fn malformed_messages_do_not_stop_the_panel_engine() {
        assert!(!is_connection_failure(SdkErrorKind::Protocol));
        assert!(!is_connection_failure(SdkErrorKind::InvalidFrame));
        assert!(!is_connection_failure(SdkErrorKind::InvalidJson));
        assert!(is_connection_failure(SdkErrorKind::Transport));
        assert!(is_connection_failure(SdkErrorKind::Disconnected));
        assert!(is_connection_failure(SdkErrorKind::Closed));
    }
}
