use alloc::string::{String, ToString};
use alloc::vec;
use alloc::vec::Vec;

use iot_proto_core::{Event, Method};
use serde_json::{json, Value};

use crate::behavior::{AppliedRequest, BehaviorError, DeviceBehavior};

const STATE_REPORT_METHOD: &str = "device.state.report";

#[derive(Debug, Clone, PartialEq)]
pub struct MachineState {
    pub state: String,
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

impl Default for MachineState {
    fn default() -> Self {
        Self {
            state: "idle".to_string(),
            x: 0.0,
            y: 0.0,
            z: 0.0,
        }
    }
}

impl MachineState {
    pub fn to_schema_value(&self, timestamp_ms: u64) -> Value {
        json!({
            "schema_version": 0,
            "machine": {
                "state": self.state,
                "position": {
                    "x": self.x,
                    "y": self.y,
                    "z": self.z
                }
            },
            "timestamp_ms": timestamp_ms
        })
    }
}

/// In-memory device IO used by the virtual device example and tests.
#[derive(Debug, Clone)]
pub struct VirtualIo {
    machine: MachineState,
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
            timestamp_ms: 0,
            applied_count: 0,
        }
    }

    pub fn machine(&self) -> &MachineState {
        &self.machine
    }

    pub fn applied_count(&self) -> u64 {
        self.applied_count
    }

    fn apply_jog(&mut self, request: &AppliedRequest) -> Result<(), BehaviorError> {
        match request.method.action() {
            "start" => {
                let axis = request
                    .validated
                    .get("axis")
                    .and_then(Value::as_str)
                    .ok_or_else(|| BehaviorError::new("bad_axis", "validated axis is missing"))?;
                let direction = request
                    .validated
                    .get("direction")
                    .and_then(Value::as_str)
                    .ok_or_else(|| {
                        BehaviorError::new("bad_direction", "validated direction is missing")
                    })?;
                let delta = match direction {
                    "pos" => 0.1,
                    "neg" => -0.1,
                    other => {
                        return Err(BehaviorError::new(
                            "bad_direction",
                            alloc::format!("unsupported direction: {other}"),
                        ))
                    }
                };
                match axis {
                    "x" => self.machine.x += delta,
                    "y" => self.machine.y += delta,
                    "z" => self.machine.z += delta,
                    other => {
                        return Err(BehaviorError::new(
                            "bad_axis",
                            alloc::format!("unsupported axis: {other}"),
                        ))
                    }
                }
                self.machine.state = "jogging".to_string();
            }
            "stop" => {
                self.machine.state = "idle".to_string();
            }
            other => {
                return Err(BehaviorError::new(
                    "unknown_action",
                    alloc::format!("virtual IO does not handle action: {other}"),
                ))
            }
        }
        Ok(())
    }
}

impl DeviceBehavior for VirtualIo {
    fn apply(&mut self, request: &AppliedRequest) -> Result<Vec<Event>, BehaviorError> {
        if request.method.domain() != "jog" {
            return Err(BehaviorError::new(
                "unknown_domain",
                alloc::format!(
                    "virtual IO does not handle domain: {}",
                    request.method.domain()
                ),
            ));
        }
        self.apply_jog(request)?;
        self.applied_count = self.applied_count.saturating_add(1);
        self.timestamp_ms = self.timestamp_ms.saturating_add(1);
        let method = Method::parse(STATE_REPORT_METHOD)
            .map_err(|error| BehaviorError::new("state_schema", error.message))?;
        Ok(vec![Event::new(
            method,
            self.machine.to_schema_value(self.timestamp_ms),
        )])
    }
}
