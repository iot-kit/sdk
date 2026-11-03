use alloc::string::String;
use alloc::vec::Vec;

use iot_proto_core::{Event, Method, ProtoError};
use serde_json::Value;

/// The validated request passed from the pure protocol Router to device IO.
#[derive(Debug, Clone, PartialEq)]
pub struct AppliedRequest {
    pub method: Method,
    pub params: Value,
    pub validated: Value,
}

/// A structured device behavior failure. It never changes the protocol error enum.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BehaviorError {
    pub code: String,
    pub message: String,
}

impl BehaviorError {
    pub fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
        }
    }

    pub(crate) fn to_proto_error(&self) -> ProtoError {
        ProtoError::bad_params(alloc::format!("behavior {}: {}", self.code, self.message))
    }
}

/// The only extension point for device IO or in-memory side effects.
pub trait DeviceBehavior {
    fn apply(&mut self, request: &AppliedRequest) -> Result<Vec<Event>, BehaviorError>;
}
