use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::Serialize;
use serde_json::{json, Value};

pub const MAX_RECENT_EVENTS: usize = 200;
const DEMO_JOB_URL: &str = "https://oss.example/panel-demo.nc";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PanelAction {
    Jog,
    Stop,
    Download,
    Load,
    Start,
    GetStatus,
}

impl PanelAction {
    pub fn parse(value: &str) -> Result<Self, &'static str> {
        match value {
            "jog" => Ok(Self::Jog),
            "stop" => Ok(Self::Stop),
            "download" => Ok(Self::Download),
            "load" => Ok(Self::Load),
            "start" => Ok(Self::Start),
            "get_status" => Ok(Self::GetStatus),
            _ => Err("unknown action"),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Jog => "jog",
            Self::Stop => "stop",
            Self::Download => "download",
            Self::Load => "load",
            Self::Start => "start",
            Self::GetStatus => "get_status",
        }
    }

    pub fn request(self) -> (&'static str, Value) {
        match self {
            Self::Jog => (
                "device.jog.start",
                json!({ "axis": "x", "direction": "+", "feedrate": 1200.0 }),
            ),
            Self::Stop => ("device.jog.stop", json!({ "axis": "x" })),
            Self::Download => ("device.job.download", json!({ "file_url": DEMO_JOB_URL })),
            Self::Load => ("device.job.load", json!({})),
            Self::Start => ("device.job.start", json!({})),
            Self::GetStatus => ("device.device.get_status", json!({})),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct DeviceSnapshot {
    pub job_phase: String,
    pub machine_state: String,
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub fan_speed: u8,
    pub light_on: bool,
    pub estopped: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LogEvent {
    pub seq: u64,
    pub timestamp_ms: u64,
    pub direction: String,
    pub level: String,
    pub request_id: Option<u64>,
    pub method: Option<String>,
    pub summary: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PanelSnapshot {
    pub connection_status: String,
    pub broker: String,
    pub app_id: String,
    pub device_id: String,
    pub last_request_id: Option<u64>,
    pub last_method: Option<String>,
    pub last_response: Option<Value>,
    pub last_error: Option<String>,
    pub device: DeviceSnapshot,
    pub recent_events: Vec<LogEvent>,
}

impl PanelSnapshot {
    pub fn connecting(broker: String, app_id: String, device_id: String) -> Self {
        Self {
            connection_status: "connecting".to_string(),
            broker,
            app_id,
            device_id,
            last_request_id: None,
            last_method: None,
            last_response: None,
            last_error: None,
            device: DeviceSnapshot::default(),
            recent_events: Vec::new(),
        }
    }
}

pub struct PanelHub {
    snapshot: Mutex<PanelSnapshot>,
    subscribers: Mutex<Vec<Sender<LogEvent>>>,
    next_seq: AtomicU64,
}

impl PanelHub {
    pub fn new(snapshot: PanelSnapshot) -> Self {
        Self {
            snapshot: Mutex::new(snapshot),
            subscribers: Mutex::new(Vec::new()),
            next_seq: AtomicU64::new(1),
        }
    }

    pub fn snapshot(&self) -> PanelSnapshot {
        lock(&self.snapshot).clone()
    }

    pub fn update(&self, update: impl FnOnce(&mut PanelSnapshot)) {
        update(&mut lock(&self.snapshot));
    }

    pub fn subscribe(&self) -> mpsc::Receiver<LogEvent> {
        let (sender, receiver) = mpsc::channel();
        lock(&self.subscribers).push(sender);
        receiver
    }

    pub fn log(
        &self,
        direction: &str,
        level: &str,
        request_id: Option<u64>,
        method: Option<&str>,
        summary: impl Into<String>,
    ) -> LogEvent {
        let event = LogEvent {
            seq: self.next_seq.fetch_add(1, Ordering::Relaxed),
            timestamp_ms: now_ms(),
            direction: direction.to_string(),
            level: level.to_string(),
            request_id,
            method: method.map(ToString::to_string),
            summary: summary.into(),
        };

        {
            let mut snapshot = lock(&self.snapshot);
            snapshot.recent_events.push(event.clone());
            let overflow = snapshot
                .recent_events
                .len()
                .saturating_sub(MAX_RECENT_EVENTS);
            if overflow > 0 {
                snapshot.recent_events.drain(0..overflow);
            }
        }

        lock(&self.subscribers).retain(|subscriber| subscriber.send(event.clone()).is_ok());
        event
    }

    pub fn set_connected(&self) {
        self.update(|snapshot| {
            snapshot.connection_status = "connected".to_string();
            snapshot.last_error = None;
        });
    }
}

pub fn request_log_summary(method: &str, params: &Value) -> String {
    if method == "device.job.download" {
        return format!("{method} file_url=<provided>");
    }
    format!("{method} {params}")
}

pub fn response_log_summary(response: &iot_proto_core::Response) -> String {
    match &response.result {
        iot_proto_core::ResponseResult::Ok(value) => {
            format!("response request_id={} ok={value}", response.request_id)
        }
        iot_proto_core::ResponseResult::Err(error) => format!(
            "response request_id={} error={:?}: {}",
            response.request_id, error.kind, error.message
        ),
    }
}

pub fn device_snapshot(device: &iot_device::VirtualIo) -> DeviceSnapshot {
    DeviceSnapshot {
        job_phase: device.job().phase.clone(),
        machine_state: device.machine().state.clone(),
        x: device.machine().x,
        y: device.machine().y,
        z: device.machine().z,
        fan_speed: device.peripherals().fan_speed,
        light_on: device.peripherals().light_on,
        estopped: device.machine().estopped,
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
        .try_into()
        .unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn action_mapping_is_explicit_and_schema_only() {
        assert_eq!(
            PanelAction::Jog.request(),
            (
                "device.jog.start",
                json!({ "axis": "x", "direction": "+", "feedrate": 1200.0 })
            )
        );
        assert_eq!(
            PanelAction::Stop.request(),
            ("device.jog.stop", json!({ "axis": "x" }))
        );
        assert_eq!(
            PanelAction::Download.request(),
            ("device.job.download", json!({ "file_url": DEMO_JOB_URL }))
        );
        assert_eq!(PanelAction::Load.request(), ("device.job.load", json!({})));
        assert_eq!(
            PanelAction::Start.request(),
            ("device.job.start", json!({}))
        );
        assert_eq!(
            PanelAction::GetStatus.request(),
            ("device.device.get_status", json!({}))
        );
        for action in [
            PanelAction::Jog,
            PanelAction::Stop,
            PanelAction::Download,
            PanelAction::Load,
            PanelAction::Start,
            PanelAction::GetStatus,
        ] {
            assert_eq!(PanelAction::parse(action.as_str()), Ok(action));
        }
        assert!(PanelAction::parse("unsupported").is_err());
    }

    #[test]
    fn download_log_does_not_expose_the_url() {
        let (method, params) = PanelAction::Download.request();
        let summary = request_log_summary(method, &params);
        assert_eq!(summary, "device.job.download file_url=<provided>");
        assert!(!summary.contains(DEMO_JOB_URL));
    }

    #[test]
    fn hub_retains_only_the_recent_event_window_and_broadcasts() {
        let hub = PanelHub::new(PanelSnapshot::connecting(
            "mqtt://localhost:1883".to_string(),
            "A".to_string(),
            "A".to_string(),
        ));
        let receiver = hub.subscribe();
        for index in 0..(MAX_RECENT_EVENTS + 3) {
            hub.log("system", "info", None, None, format!("event-{index}"));
        }

        let snapshot = hub.snapshot();
        assert_eq!(snapshot.recent_events.len(), MAX_RECENT_EVENTS);
        assert_eq!(snapshot.recent_events[0].seq, 4);
        assert_eq!(
            snapshot.recent_events[MAX_RECENT_EVENTS - 1].seq,
            (MAX_RECENT_EVENTS + 3) as u64
        );
        assert_eq!(receiver.recv().unwrap().seq, 1);
        assert_eq!(receiver.recv().unwrap().seq, 2);
    }

    #[test]
    fn snapshot_serializes_stable_api_field_names() {
        let snapshot = PanelSnapshot::connecting(
            "mqtt://localhost:1883".to_string(),
            "A".to_string(),
            "A".to_string(),
        );
        let value = serde_json::to_value(snapshot).unwrap();
        assert_eq!(value["connection_status"], "connecting");
        assert_eq!(value["app_id"], "A");
        assert_eq!(value["device"]["job_phase"], "");
        assert!(value["recent_events"].is_array());
    }
}
