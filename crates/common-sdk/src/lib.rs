//! Shared SDK mechanisms above the pure protocol core.
//!
//! Frame routing belongs to transports, request matching belongs to sessions,
//! and process framing belongs to IPC. No business method is interpreted here.

#![cfg_attr(not(feature = "std"), no_std)]

extern crate alloc;

pub mod error;
pub mod ipc;
pub mod reconnect;
pub mod session;
pub mod topic;
pub mod transport;

pub use error::{SdkError, SdkErrorKind, TransportError, TransportErrorKind};
pub use ipc::{decode_packet, encode_packet, MAX_IPC_PACKET_BYTES};
#[cfg(feature = "std")]
pub use ipc::{read_packet, write_packet};
pub use reconnect::{ReconnectAction, ReconnectPolicy, ReconnectState};
pub use session::{InboundRequest, Incoming, PendingRequest, Session};
pub use topic::{
    app_principal, app_recv_topic, app_send_topic, device_down_topic, device_principal,
    device_up_topic, validate_id, IdError, MAX_ID_LEN, QOS, RETAINED,
};
pub use transport::Transport;
#[cfg(feature = "std")]
pub use transport::{LoopbackBus, LoopbackTransport};
#[cfg(feature = "mqtt")]
pub use transport::{MqttConfig, MqttRole, MqttTransport};

/// Hard bound shared by Frame payloads and IPC JSON packets.
pub const MAX_MESSAGE_BYTES: usize = 8 * 1024 * 1024;
