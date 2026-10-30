use iot_proto_core::Frame;

use crate::error::TransportError;

#[cfg(feature = "std")]
mod loopback;

#[cfg(feature = "mqtt")]
mod mqtt;

#[cfg(feature = "std")]
pub use loopback::{LoopbackBus, LoopbackTransport};
#[cfg(feature = "mqtt")]
pub use mqtt::{MqttConfig, MqttRole, MqttTransport};

/// The only protocol-to-channel seam. Transports move Frames and never inspect
/// payload business semantics.
pub trait Transport {
    fn connect(&mut self) -> Result<(), TransportError>;
    fn send_frame(&mut self, frame: Frame) -> Result<(), TransportError>;
    fn try_recv_frame(&mut self) -> Result<Option<Frame>, TransportError>;
    fn close(&mut self) -> Result<(), TransportError>;
}
