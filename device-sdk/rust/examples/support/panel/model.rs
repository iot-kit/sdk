use std::sync::mpsc::{self, Receiver, SyncSender};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::Serialize;
use serde_json::{json, Value};

const SUBSCRIBER_CAPACITY: usize = 64;
const MAX_RECENT_EVENTS: usize = 100;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LogEvent {
    pub timestamp_ms: u64,
    pub level: String,
    pub summary: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PanelSnapshot {
    pub connection_status: String,
    pub broker: String,
    pub device_id: String,
    pub device_name: String,
    pub simulated: bool,
    pub camera_mqtt_supported: bool,
    pub provisioning_mode: String,
    pub registration_state: String,
    pub claim_supported: bool,
    pub claim_state: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub claim: Option<ClaimDisplay>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub presence: Option<PresenceDisplay>,
    pub supported_methods: Vec<&'static str>,
    pub runtime: Value,
    pub last_error: Option<String>,
    pub recent_events: Vec<LogEvent>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ClaimDisplay {
    pub state: String,
    pub token: String,
    pub pin: String,
    pub expires_at: String,
    pub qr_uri: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PresenceDisplay {
    pub state: String,
    pub session_epoch: Option<i64>,
    pub seq: i64,
    pub last_seen: Option<String>,
    pub error: Option<String>,
}

impl PanelSnapshot {
    pub fn connecting(
        broker: String,
        device_id: String,
        device_name: String,
        runtime: Value,
    ) -> Self {
        Self {
            connection_status: "connecting".to_string(),
            broker,
            device_id,
            device_name,
            simulated: true,
            camera_mqtt_supported: true,
            provisioning_mode: "preprovisioned".to_string(),
            registration_state: "ready".to_string(),
            claim_supported: false,
            claim_state: "unsupported".to_string(),
            claim: None,
            presence: None,
            supported_methods: supported_methods(),
            runtime,
            last_error: None,
            recent_events: Vec::new(),
        }
    }

    pub fn onboarding(device_id: String, device_name: String, runtime: Value) -> Self {
        Self {
            connection_status: "awaiting_registration".to_string(),
            broker: String::new(),
            device_id,
            device_name,
            simulated: true,
            camera_mqtt_supported: false,
            provisioning_mode: "device_registration".to_string(),
            registration_state: "unregistered".to_string(),
            claim_supported: true,
            claim_state: "unclaimed".to_string(),
            claim: None,
            presence: Some(PresenceDisplay {
                state: "offline".to_string(),
                session_epoch: None,
                seq: 0,
                last_seen: None,
                error: None,
            }),
            supported_methods: supported_methods(),
            runtime,
            last_error: None,
            recent_events: Vec::new(),
        }
    }
}

fn supported_methods() -> Vec<&'static str> {
    vec![
        "device.device.get_status",
        "device.device.home",
        "device.jog.start",
        "device.jog.stop",
        "device.job.download",
        "device.job.load",
        "device.job.start",
        "device.job.cancel",
        "device.camera.capture",
        "device.camera.cancel",
        "device.camera.get_status",
    ]
}

struct HubState {
    snapshot: PanelSnapshot,
    subscribers: Vec<SyncSender<Value>>,
}

pub struct PanelHub {
    inner: Mutex<HubState>,
}

impl PanelHub {
    pub fn new(snapshot: PanelSnapshot) -> Self {
        Self {
            inner: Mutex::new(HubState {
                snapshot,
                subscribers: Vec::new(),
            }),
        }
    }

    pub fn snapshot(&self) -> PanelSnapshot {
        lock(&self.inner).snapshot.clone()
    }

    pub fn subscribe_snapshot(&self) -> (PanelSnapshot, Receiver<Value>) {
        let (sender, receiver) = mpsc::sync_channel(SUBSCRIBER_CAPACITY);
        let mut inner = lock(&self.inner);
        inner.subscribers.push(sender);
        (inner.snapshot.clone(), receiver)
    }

    pub fn set_connected(&self) {
        let mut inner = lock(&self.inner);
        if inner.snapshot.connection_status != "connected" {
            super::diagnostics::Record {
                event: "connection_state_changed",
                state: Some("connected"),
                ..Default::default()
            }
            .emit();
        }
        inner.snapshot.connection_status = "connected".to_string();
        inner.snapshot.last_error = None;
        publish_panel(&mut inner);
    }

    pub fn set_onboarded(
        &self,
        broker: String,
        claim_state: &str,
        claim: Option<ClaimDisplay>,
        session_epoch: i64,
    ) {
        let mut inner = lock(&self.inner);
        inner.snapshot.broker = broker;
        inner.snapshot.registration_state = "ready".to_string();
        inner.snapshot.claim_state = claim_state.to_string();
        inner.snapshot.claim = claim;
        inner.snapshot.presence = Some(PresenceDisplay {
            state: "connecting".to_string(),
            session_epoch: Some(session_epoch),
            seq: 0,
            last_seen: None,
            error: None,
        });
        if claim_state == "ready" {
            inner.snapshot.claim = None;
        }
        inner.snapshot.last_error = None;
        publish_panel(&mut inner);
    }

    pub fn set_claim_state(&self, claim_state: &str, claim: Option<ClaimDisplay>) {
        let mut inner = lock(&self.inner);
        let claim = if claim_state == "ready" { None } else { claim };
        if inner.snapshot.claim_state == claim_state && inner.snapshot.claim == claim {
            return;
        }
        super::diagnostics::Record {
            event: "claim_state_changed",
            state: Some(match claim_state {
                "ready" => "ready",
                "pending" => "pending",
                "unclaimed" => "unclaimed",
                _ => "unknown",
            }),
            ..Default::default()
        }
        .emit();
        inner.snapshot.claim_state = claim_state.to_string();
        inner.snapshot.claim = claim;
        publish_panel(&mut inner);
    }

    pub fn presence_ok(&self, session_epoch: i64, seq: i64, last_seen: String) {
        let mut inner = lock(&self.inner);
        if inner
            .snapshot
            .presence
            .as_ref()
            .is_none_or(|presence| presence.state != "online")
        {
            super::diagnostics::Record {
                event: "presence_state_changed",
                state: Some("online"),
                session_epoch: Some(session_epoch),
                seq: Some(seq),
                ..Default::default()
            }
            .emit();
        }
        inner.snapshot.presence = Some(PresenceDisplay {
            state: "online".to_string(),
            session_epoch: Some(session_epoch),
            seq,
            last_seen: Some(last_seen),
            error: None,
        });
        publish_panel(&mut inner);
    }

    pub fn presence_error(&self, session_epoch: Option<i64>, message: impl Into<String>) {
        let mut inner = lock(&self.inner);
        if inner
            .snapshot
            .presence
            .as_ref()
            .is_none_or(|presence| presence.state != "degraded")
        {
            super::diagnostics::Record {
                event: "presence_state_changed",
                state: Some("degraded"),
                session_epoch,
                ..Default::default()
            }
            .emit();
        }
        let previous_seq = inner
            .snapshot
            .presence
            .as_ref()
            .map(|presence| presence.seq)
            .unwrap_or(0);
        inner.snapshot.presence = Some(PresenceDisplay {
            state: "degraded".to_string(),
            session_epoch,
            seq: previous_seq,
            last_seen: None,
            error: Some(message.into()),
        });
        publish_panel(&mut inner);
    }

    pub fn publish_runtime(&self, runtime: Value) {
        let message = runtime_message("state", &runtime);
        let mut inner = lock(&self.inner);
        inner.snapshot.runtime = runtime;
        inner
            .subscribers
            .retain(|subscriber| subscriber.try_send(message.clone()).is_ok());
    }

    pub fn error(&self, message: impl Into<String>) {
        let message = message.into();
        let mut inner = lock(&self.inner);
        inner.snapshot.last_error = Some(message.clone());
        inner.snapshot.recent_events.push(LogEvent {
            timestamp_ms: now_ms(),
            level: "error".to_string(),
            summary: message,
        });
        trim_events(&mut inner.snapshot.recent_events);
        publish_panel(&mut inner);
    }

    pub fn log(&self, summary: impl Into<String>) {
        let mut inner = lock(&self.inner);
        inner.snapshot.recent_events.push(LogEvent {
            timestamp_ms: now_ms(),
            level: "info".to_string(),
            summary: summary.into(),
        });
        trim_events(&mut inner.snapshot.recent_events);
    }
}

pub fn runtime_message(message_type: &str, runtime: &Value) -> Value {
    json!({
        "v": 1,
        "type": message_type,
        "runtime_id": runtime.get("runtime_id").cloned().unwrap_or(Value::Null),
        "seq": runtime.get("seq").cloned().unwrap_or(Value::Null),
        "camera_seq": runtime.get("camera_seq").cloned().unwrap_or(Value::Null),
        "state": runtime.get("state").cloned().unwrap_or(Value::Null),
    })
}

fn trim_events(events: &mut Vec<LogEvent>) {
    let overflow = events.len().saturating_sub(MAX_RECENT_EVENTS);
    if overflow > 0 {
        events.drain(0..overflow);
    }
}

fn publish_panel(inner: &mut HubState) {
    let message = json!({
        "v": 1,
        "type": "panel",
        "panel": &inner.snapshot,
    });
    inner
        .subscribers
        .retain(|subscriber| subscriber.try_send(message.clone()).is_ok());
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

    fn runtime(seq: u64) -> Value {
        json!({
            "runtime_id": "boot-test",
            "seq": seq,
            "camera_seq": 0,
            "state": { "job": { "phase": "empty" }, "position": {} },
        })
    }

    #[test]
    fn subscription_and_snapshot_share_one_ordering_boundary() {
        let hub = PanelHub::new(PanelSnapshot::connecting(
            "mqtt://127.0.0.1:1883".to_string(),
            "A".to_string(),
            "Cavo Virtual Device A".to_string(),
            runtime(1),
        ));
        let (snapshot, updates) = hub.subscribe_snapshot();
        assert_eq!(snapshot.device_name, "Cavo Virtual Device A");
        assert!(snapshot.simulated);
        assert_eq!(snapshot.provisioning_mode, "preprovisioned");
        assert_eq!(snapshot.registration_state, "ready");
        assert!(!snapshot.claim_supported);
        assert!(snapshot.supported_methods.contains(&"device.device.home"));
        assert_eq!(runtime_message("snapshot", &snapshot.runtime)["seq"], 1);
        hub.publish_runtime(runtime(2));
        let message = updates.recv().unwrap();
        assert_eq!(message["type"], "state");
        assert_eq!(message["seq"], 2);
        assert_eq!(message["camera_seq"], 0);
        assert_eq!(message["state"]["job"]["phase"], "empty");
    }

    #[test]
    fn lagging_subscriber_is_disconnected_instead_of_losing_terminal_state() {
        let hub = PanelHub::new(PanelSnapshot::connecting(
            "mqtt://127.0.0.1:1883".to_string(),
            "A".to_string(),
            "Cavo Virtual Device A".to_string(),
            runtime(1),
        ));
        let (_, updates) = hub.subscribe_snapshot();
        for seq in 2..=(SUBSCRIBER_CAPACITY as u64 + 2) {
            hub.publish_runtime(runtime(seq));
        }
        while updates.try_recv().is_ok() {}
        assert!(matches!(
            updates.try_recv(),
            Err(mpsc::TryRecvError::Disconnected)
        ));
    }

    #[test]
    fn errors_are_retained_and_pushed_to_panel_subscribers() {
        let hub = PanelHub::new(PanelSnapshot::onboarding(
            "virtual-test".into(),
            "Virtual Device".into(),
            runtime(1),
        ));
        let (_, updates) = hub.subscribe_snapshot();
        hub.error("Cloud registration failed: HTTP 400 (invalid_argument)");
        let message = updates.recv().unwrap();
        assert_eq!(message["type"], "panel");
        assert_eq!(
            message["panel"]["last_error"],
            "Cloud registration failed: HTTP 400 (invalid_argument)"
        );
    }

    #[test]
    fn authoritative_claim_changes_are_pushed_as_panel_metadata() {
        let hub = PanelHub::new(PanelSnapshot::onboarding(
            "virtual-test".to_string(),
            "Virtual Device".to_string(),
            runtime(1),
        ));
        let (_, updates) = hub.subscribe_snapshot();
        hub.set_claim_state("ready", None);
        let message = updates.recv().unwrap();
        assert_eq!(message["type"], "panel");
        assert_eq!(message["panel"]["claim_state"], "ready");
        assert!(message["panel"]["claim"].is_null());
    }
}
