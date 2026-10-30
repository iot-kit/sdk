use alloc::vec::Vec;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::device::{AppMessage, DeviceHandle};
use crate::dispatch::DispatchAccepted;

/// Minimal app IPC command set. Business actions remain method + params data.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum AppIpcCommand {
    Send {
        handle: DeviceHandle,
        method: alloc::string::String,
        params: Value,
    },
    Recv {
        handle: DeviceHandle,
    },
    Close {
        handle: DeviceHandle,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum AppIpcReply {
    Accepted { accepted: DispatchAccepted },
    Message { message: Option<AppMessage> },
    Closed { failures: Vec<AppMessage> },
}

#[cfg(test)]
mod tests {
    use super::*;
    use iot_common::{decode_packet, encode_packet};
    use serde_json::json;

    #[test]
    fn commands_reuse_common_length_framing_and_stable_json_shape() {
        let command: AppIpcCommand = serde_json::from_value(json!({
            "op": "send",
            "handle": 7,
            "method": "device.jog.start",
            "params": { "axis": "x" }
        }))
        .unwrap();
        assert!(matches!(
            command,
            AppIpcCommand::Send {
                handle,
                ref method,
                ..
            } if handle.get() == 7 && method == "device.jog.start"
        ));

        let packet = encode_packet(&command).unwrap();
        let decoded: AppIpcCommand = decode_packet(&packet).unwrap();
        assert_eq!(decoded, command);
    }
}
