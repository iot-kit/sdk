use alloc::string::{String, ToString};
use alloc::vec;
use alloc::vec::Vec;

use iot_proto_classical::{device::event as device_event, job::event as job_event};
use iot_proto_core::{Event, Method};
use serde_json::{json, Value};

use crate::behavior::{AppliedRequest, BehaviorError, DeviceBehavior};

#[derive(Debug, Clone, PartialEq)]
pub struct MachineState {
    pub state: String,
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub estopped: bool,
}

impl Default for MachineState {
    fn default() -> Self {
        Self {
            state: "idle".to_string(),
            x: 0.0,
            y: 0.0,
            z: 0.0,
            estopped: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JobState {
    pub phase: String,
    pub file_url: Option<String>,
}

impl Default for JobState {
    fn default() -> Self {
        Self {
            phase: "empty".to_string(),
            file_url: None,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PeripheralState {
    pub light_on: bool,
    pub brightness: Option<u8>,
    pub fan_speed: u8,
    pub last_beep: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FixtureState {
    pub temperature_c: f64,
    pub signal: i32,
    pub quality: u8,
    pub online: bool,
}

impl Default for FixtureState {
    fn default() -> Self {
        Self {
            temperature_c: 42.5,
            signal: -58,
            quality: 4,
            online: true,
        }
    }
}

/// In-memory device IO used by the virtual device examples and tests.
#[derive(Debug, Clone)]
pub struct VirtualIo {
    machine: MachineState,
    job: JobState,
    peripherals: PeripheralState,
    fixture: FixtureState,
    timestamp_ms: u64,
    applied_count: u64,
}

impl Default for VirtualIo {
    fn default() -> Self {
        Self::new()
    }
}

impl VirtualIo {
    pub fn new() -> Self {
        Self {
            machine: MachineState::default(),
            job: JobState::default(),
            peripherals: PeripheralState::default(),
            fixture: FixtureState::default(),
            timestamp_ms: 0,
            applied_count: 0,
        }
    }

    pub fn machine(&self) -> &MachineState {
        &self.machine
    }

    pub fn job(&self) -> &JobState {
        &self.job
    }

    pub fn peripherals(&self) -> &PeripheralState {
        &self.peripherals
    }

    pub fn fixture(&self) -> &FixtureState {
        &self.fixture
    }

    pub fn applied_count(&self) -> u64 {
        self.applied_count
    }

    pub fn timestamp_ms(&self) -> u64 {
        self.timestamp_ms
    }

    fn apply_job(&mut self, request: &AppliedRequest) -> Result<Vec<Event>, BehaviorError> {
        match request.method.action() {
            "download" => {
                if matches!(self.job.phase.as_str(), "running" | "paused") {
                    return Err(invalid_job_state("cannot download while a job is active"));
                }
                let file_url = required_str(&request.validated, "file_url", "bad_file_url")?;
                self.job.phase = "downloaded".to_string();
                self.job.file_url = Some(file_url.to_string());
                Ok(vec![native_event(
                    "device.job.download_progress",
                    job_event::download_progress(100),
                )?])
            }
            "load" => {
                if self.job.phase != "downloaded" || self.job.file_url.is_none() {
                    return Err(invalid_job_state(
                        "load requires a downloaded job file reference",
                    ));
                }
                self.job.phase = "loaded".to_string();
                Ok(Vec::new())
            }
            "start" => {
                if self.job.phase != "loaded" || self.job.file_url.is_none() {
                    return Err(invalid_job_state("start requires a loaded job"));
                }
                self.job.phase = "running".to_string();
                self.machine.state = "running".to_string();
                self.machine.estopped = false;
                Ok(vec![
                    native_event("device.job.started", job_event::started())?,
                    self.machine_state_event()?,
                ])
            }
            "pause" => {
                if self.job.phase != "running" {
                    return Err(invalid_job_state("pause requires a running job"));
                }
                self.job.phase = "paused".to_string();
                self.machine.state = "paused".to_string();
                Ok(vec![
                    native_event("device.job.paused", job_event::paused())?,
                    self.machine_state_event()?,
                ])
            }
            "resume" => {
                if self.job.phase != "paused" {
                    return Err(invalid_job_state("resume requires a paused job"));
                }
                self.job.phase = "running".to_string();
                self.machine.state = "running".to_string();
                self.machine.estopped = false;
                Ok(vec![
                    native_event("device.job.resumed", job_event::resumed())?,
                    self.machine_state_event()?,
                ])
            }
            "cancel" => {
                if !matches!(self.job.phase.as_str(), "running" | "paused") {
                    return Err(invalid_job_state("cancel requires a running or paused job"));
                }
                self.job.phase = "cancelled".to_string();
                self.machine.state = "idle".to_string();
                Ok(vec![self.machine_state_event()?])
            }
            other => Err(BehaviorError::new(
                "unknown_action",
                alloc::format!("virtual IO does not handle job action: {other}"),
            )),
        }
    }

    fn apply_jog(&mut self, request: &AppliedRequest) -> Result<Vec<Event>, BehaviorError> {
        if matches!(self.job.phase.as_str(), "running" | "paused") {
            return Err(BehaviorError::new(
                "job_active",
                "jog is unavailable while a job is running or paused",
            ));
        }
        if self.machine.estopped || self.machine.state == "alarm" {
            return Err(BehaviorError::new(
                "machine_alarm",
                "jog is unavailable after emergency stop",
            ));
        }

        match request.method.action() {
            "start" => {
                let axis = required_str(&request.validated, "axis", "bad_axis")?;
                let direction = required_str(&request.validated, "direction", "bad_direction")?;
                let delta = match direction {
                    "+" | "pos" => 0.1,
                    "-" | "neg" => -0.1,
                    other => {
                        return Err(BehaviorError::new(
                            "bad_direction",
                            alloc::format!("unsupported direction: {other}"),
                        ))
                    }
                };
                apply_axis_delta(&mut self.machine, axis, delta)?;
                self.machine.state = "running".to_string();
                Ok(vec![
                    native_event("device.jog.position", self.position_value())?,
                    self.machine_state_event()?,
                ])
            }
            "stop" => {
                let axis = required_str(&request.validated, "axis", "bad_axis")?;
                validate_axis(axis)?;
                self.machine.state = "idle".to_string();
                Ok(vec![self.machine_state_event()?])
            }
            other => Err(BehaviorError::new(
                "unknown_action",
                alloc::format!("virtual IO does not handle jog action: {other}"),
            )),
        }
    }

    fn apply_device(&mut self, request: &AppliedRequest) -> Result<Vec<Event>, BehaviorError> {
        match request.method.action() {
            "set_light" => {
                let on = required_bool(&request.validated, "on", "bad_light")?;
                let brightness = optional_u8(&request.validated, "brightness", "bad_light")?;
                self.peripherals.light_on = on;
                self.peripherals.brightness = brightness;
                Ok(vec![native_event(
                    "device.device.light_status",
                    device_event::light_status(on, brightness),
                )?])
            }
            "beep" => {
                let pattern = required_str(&request.validated, "pattern", "bad_beep")?;
                self.peripherals.last_beep = Some(pattern.to_string());
                Ok(Vec::new())
            }
            "set_fan" => {
                let speed = required_u8(&request.validated, "speed", "bad_fan")?;
                self.peripherals.fan_speed = speed;
                Ok(vec![native_event(
                    "device.device.fan_status",
                    device_event::fan_status(speed),
                )?])
            }
            "get_status" => Ok(vec![
                self.machine_state_event()?,
                native_event(
                    "device.device.temperature",
                    device_event::temperature(self.fixture.temperature_c),
                )?,
                native_event(
                    "device.device.fan_status",
                    device_event::fan_status(self.peripherals.fan_speed),
                )?,
                native_event(
                    "device.device.light_status",
                    device_event::light_status(
                        self.peripherals.light_on,
                        self.peripherals.brightness,
                    ),
                )?,
                native_event(
                    "device.device.network",
                    device_event::network(
                        self.fixture.signal,
                        self.fixture.quality,
                        self.fixture.online,
                    ),
                )?,
            ]),
            "estop" => {
                self.machine.estopped = true;
                self.machine.state = "alarm".to_string();
                Ok(vec![self.machine_state_event()?])
            }
            other => Err(BehaviorError::new(
                "unknown_action",
                alloc::format!("virtual IO does not handle device action: {other}"),
            )),
        }
    }

    fn machine_state_event(&self) -> Result<Event, BehaviorError> {
        native_event(
            "device.device.machine_state",
            device_event::machine_state(self.machine.state.clone()),
        )
    }

    fn position_value(&self) -> Value {
        json!({
            "x": self.machine.x,
            "y": self.machine.y,
            "z": self.machine.z
        })
    }
}

impl DeviceBehavior for VirtualIo {
    fn apply(&mut self, request: &AppliedRequest) -> Result<Vec<Event>, BehaviorError> {
        let events = match request.method.domain() {
            "job" => self.apply_job(request)?,
            "jog" => self.apply_jog(request)?,
            "device" => self.apply_device(request)?,
            other => {
                return Err(BehaviorError::new(
                    "unknown_domain",
                    alloc::format!("virtual IO does not handle domain: {other}"),
                ))
            }
        };
        self.applied_count = self.applied_count.saturating_add(1);
        self.timestamp_ms = self.timestamp_ms.saturating_add(1);
        Ok(events)
    }
}

fn native_event(method: &str, params: Value) -> Result<Event, BehaviorError> {
    let method =
        Method::parse(method).map_err(|error| BehaviorError::new("event_method", error.message))?;
    Ok(Event::new(method, params))
}

fn required_str<'a>(
    validated: &'a Value,
    field: &str,
    code: &str,
) -> Result<&'a str, BehaviorError> {
    validated
        .get(field)
        .and_then(Value::as_str)
        .ok_or_else(|| BehaviorError::new(code, alloc::format!("validated {field} is missing")))
}

fn required_bool(validated: &Value, field: &str, code: &str) -> Result<bool, BehaviorError> {
    validated
        .get(field)
        .and_then(Value::as_bool)
        .ok_or_else(|| BehaviorError::new(code, alloc::format!("validated {field} is missing")))
}

fn required_u8(validated: &Value, field: &str, code: &str) -> Result<u8, BehaviorError> {
    let value = validated
        .get(field)
        .and_then(Value::as_u64)
        .ok_or_else(|| BehaviorError::new(code, alloc::format!("validated {field} is missing")))?;
    u8::try_from(value)
        .map_err(|_| BehaviorError::new(code, alloc::format!("validated {field} is out of range")))
}

fn optional_u8(validated: &Value, field: &str, code: &str) -> Result<Option<u8>, BehaviorError> {
    match validated.get(field) {
        None | Some(Value::Null) => Ok(None),
        Some(value) => {
            let value = value.as_u64().ok_or_else(|| {
                BehaviorError::new(code, alloc::format!("validated {field} is not an integer"))
            })?;
            u8::try_from(value).map(Some).map_err(|_| {
                BehaviorError::new(code, alloc::format!("validated {field} is out of range"))
            })
        }
    }
}

fn apply_axis_delta(
    machine: &mut MachineState,
    axis: &str,
    delta: f64,
) -> Result<(), BehaviorError> {
    match axis {
        "x" => machine.x += delta,
        "y" => machine.y += delta,
        "z" => machine.z += delta,
        other => {
            return Err(BehaviorError::new(
                "bad_axis",
                alloc::format!("unsupported axis: {other}"),
            ))
        }
    }
    Ok(())
}

fn validate_axis(axis: &str) -> Result<(), BehaviorError> {
    match axis {
        "x" | "y" | "z" => Ok(()),
        other => Err(BehaviorError::new(
            "bad_axis",
            alloc::format!("unsupported axis: {other}"),
        )),
    }
}

fn invalid_job_state(message: impl Into<String>) -> BehaviorError {
    BehaviorError::new("invalid_job_state", message)
}

#[cfg(test)]
mod tests {
    use super::*;
    use iot_proto_core::{Request, ResponseResult};

    fn apply(io: &mut VirtualIo, method: &str, params: Value) -> Result<Vec<Event>, BehaviorError> {
        let request = Request::new(1, Method::parse(method).unwrap(), params);
        let validated = match iot_proto_classical::router().dispatch(&request).result {
            ResponseResult::Ok(validated) => validated,
            ResponseResult::Err(error) => panic!("router rejected {method}: {error:?}"),
        };
        io.apply(&AppliedRequest {
            method: request.method,
            params: request.params,
            validated,
        })
    }

    fn event_methods(events: &[Event]) -> Vec<&str> {
        events.iter().map(|event| event.method.as_str()).collect()
    }

    fn jog(io: &mut VirtualIo, axis: &str, direction: &str) -> Vec<Event> {
        apply(
            io,
            "device.jog.start",
            json!({ "axis": axis, "direction": direction, "feedrate": 1200.0 }),
        )
        .unwrap()
    }

    #[test]
    fn job_lifecycle_emits_native_events_and_tracks_phase() {
        let mut io = VirtualIo::new();

        let events = apply(
            &mut io,
            "device.job.download",
            json!({ "file_url": "https://oss.example/job.nc" }),
        )
        .unwrap();
        assert_eq!(io.job().phase, "downloaded");
        assert_eq!(
            io.job().file_url.as_deref(),
            Some("https://oss.example/job.nc")
        );
        assert_eq!(event_methods(&events), ["device.job.download_progress"]);
        assert_eq!(events[0].params["percent"], 100);

        assert!(apply(&mut io, "device.job.load", json!({}))
            .unwrap()
            .is_empty());
        assert_eq!(io.job().phase, "loaded");

        let events = apply(&mut io, "device.job.start", json!({})).unwrap();
        assert_eq!(io.job().phase, "running");
        assert_eq!(io.machine().state, "running");
        assert_eq!(
            event_methods(&events),
            ["device.job.started", "device.device.machine_state"]
        );

        let events = apply(&mut io, "device.job.pause", json!({})).unwrap();
        assert_eq!(io.job().phase, "paused");
        assert_eq!(io.machine().state, "paused");
        assert_eq!(
            event_methods(&events),
            ["device.job.paused", "device.device.machine_state"]
        );
        assert_eq!(events[1].params["state"], "paused");

        let events = apply(&mut io, "device.job.resume", json!({})).unwrap();
        assert_eq!(io.job().phase, "running");
        assert_eq!(io.machine().state, "running");
        assert_eq!(
            event_methods(&events),
            ["device.job.resumed", "device.device.machine_state"]
        );
        assert_eq!(events[1].params["state"], "running");

        let events = apply(&mut io, "device.job.cancel", json!({})).unwrap();
        assert_eq!(io.job().phase, "cancelled");
        assert_eq!(io.machine().state, "idle");
        assert_eq!(event_methods(&events), ["device.device.machine_state"]);
        assert_eq!(events[0].params["state"], "idle");
        assert_eq!(io.applied_count(), 6);
    }

    #[test]
    fn job_rejects_invalid_state_transitions_without_advancing_counters() {
        let mut io = VirtualIo::new();
        let error = apply(&mut io, "device.job.load", json!({})).unwrap_err();
        assert_eq!(error.code, "invalid_job_state");
        assert_eq!(io.applied_count(), 0);

        apply(
            &mut io,
            "device.job.download",
            json!({ "file_url": "https://oss.example/job.nc" }),
        )
        .unwrap();
        let error = apply(&mut io, "device.job.start", json!({})).unwrap_err();
        assert_eq!(error.code, "invalid_job_state");
        assert_eq!(io.job().phase, "downloaded");
        assert_eq!(io.applied_count(), 1);

        apply(&mut io, "device.job.load", json!({})).unwrap();
        apply(&mut io, "device.job.start", json!({})).unwrap();
        let error = apply(
            &mut io,
            "device.job.download",
            json!({ "file_url": "https://oss.example/other.nc" }),
        )
        .unwrap_err();
        assert_eq!(error.code, "invalid_job_state");
        assert_eq!(io.job().phase, "running");
    }

    #[test]
    fn jog_moves_each_axis_with_protocol_and_fixture_direction_tokens() {
        let mut io = VirtualIo::new();

        let events = jog(&mut io, "x", "+");
        assert_eq!(
            event_methods(&events),
            ["device.jog.position", "device.device.machine_state"]
        );
        assert_eq!(events[0].params["x"], 0.1);

        jog(&mut io, "y", "-");
        assert!((io.machine().y + 0.1).abs() < f64::EPSILON);

        jog(&mut io, "z", "pos");
        assert!((io.machine().z - 0.1).abs() < f64::EPSILON);

        jog(&mut io, "z", "neg");
        assert!(io.machine().z.abs() < f64::EPSILON);

        let events = apply(&mut io, "device.jog.stop", json!({ "axis": "x" })).unwrap();
        assert_eq!(io.machine().state, "idle");
        assert_eq!(event_methods(&events), ["device.device.machine_state"]);
        assert_eq!(events[0].params["state"], "idle");
    }

    #[test]
    fn jog_rejects_job_conflicts_and_emergency_stop() {
        let mut io = VirtualIo::new();
        apply(
            &mut io,
            "device.job.download",
            json!({ "file_url": "https://oss.example/job.nc" }),
        )
        .unwrap();
        apply(&mut io, "device.job.load", json!({})).unwrap();
        apply(&mut io, "device.job.start", json!({})).unwrap();

        let error = apply(
            &mut io,
            "device.jog.start",
            json!({ "axis": "x", "direction": "+", "feedrate": 1200.0 }),
        )
        .unwrap_err();
        assert_eq!(error.code, "job_active");
        assert_eq!(io.machine().x, 0.0);

        let mut stopped = VirtualIo::new();
        apply(&mut stopped, "device.device.estop", json!({})).unwrap();
        let error = apply(
            &mut stopped,
            "device.jog.start",
            json!({ "axis": "x", "direction": "+", "feedrate": 1200.0 }),
        )
        .unwrap_err();
        assert_eq!(error.code, "machine_alarm");
    }

    #[test]
    fn device_actions_update_peripherals_and_emit_status_snapshot() {
        let mut io = VirtualIo::new();

        let events = apply(
            &mut io,
            "device.device.set_light",
            json!({ "on": true, "brightness": 80 }),
        )
        .unwrap();
        assert!(io.peripherals().light_on);
        assert_eq!(io.peripherals().brightness, Some(80));
        assert_eq!(event_methods(&events), ["device.device.light_status"]);
        assert_eq!(events[0].params["brightness"], 80);

        assert!(
            apply(&mut io, "device.device.beep", json!({ "pattern": "short" }))
                .unwrap()
                .is_empty()
        );
        assert_eq!(io.peripherals().last_beep.as_deref(), Some("short"));

        let events = apply(&mut io, "device.device.set_fan", json!({ "speed": 70 })).unwrap();
        assert_eq!(io.peripherals().fan_speed, 70);
        assert_eq!(event_methods(&events), ["device.device.fan_status"]);

        let events = apply(&mut io, "device.device.get_status", json!({})).unwrap();
        assert_eq!(
            event_methods(&events),
            [
                "device.device.machine_state",
                "device.device.temperature",
                "device.device.fan_status",
                "device.device.light_status",
                "device.device.network",
            ]
        );
        assert_eq!(events[1].params["value"], 42.5);
        assert_eq!(events[2].params["speed"], 70);
        assert_eq!(events[3].params["on"], true);
        assert_eq!(events[3].params["brightness"], 80);
        assert_eq!(events[4].params["online"], true);

        let events = apply(&mut io, "device.device.estop", json!({})).unwrap();
        assert!(io.machine().estopped);
        assert_eq!(io.machine().state, "alarm");
        assert_eq!(event_methods(&events), ["device.device.machine_state"]);
        assert_eq!(events[0].params["state"], "alarm");
    }
}
