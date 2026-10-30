use alloc::collections::{BTreeMap, VecDeque};
use alloc::string::String;
use std::sync::{Arc, Mutex};

use iot_proto_core::{Addr, Frame};

use crate::error::{TransportError, TransportErrorKind};
use crate::transport::Transport;
use crate::MAX_MESSAGE_BYTES;

#[derive(Default)]
struct LoopbackState {
    queues: BTreeMap<String, VecDeque<String>>,
}

/// In-process transport bus. Frames still pass through Frame JSON encode/decode.
#[derive(Clone, Default)]
pub struct LoopbackBus {
    state: Arc<Mutex<LoopbackState>>,
}

impl LoopbackBus {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn transport(&self, local: Addr) -> LoopbackTransport {
        if let Ok(mut state) = self.state.lock() {
            state.queues.entry(endpoint_key(&local)).or_default();
        }
        LoopbackTransport {
            bus: self.clone(),
            local,
            connected: false,
        }
    }
}

pub struct LoopbackTransport {
    bus: LoopbackBus,
    local: Addr,
    connected: bool,
}

impl LoopbackTransport {
    fn state(&self) -> Result<std::sync::MutexGuard<'_, LoopbackState>, TransportError> {
        self.bus.state.lock().map_err(|_| {
            TransportError::new(TransportErrorKind::Internal, "loopback lock poisoned")
        })
    }
}

impl Transport for LoopbackTransport {
    fn connect(&mut self) -> Result<(), TransportError> {
        {
            let mut state = self.state()?;
            state.queues.entry(endpoint_key(&self.local)).or_default();
        }
        self.connected = true;
        Ok(())
    }

    fn send_frame(&mut self, frame: Frame) -> Result<(), TransportError> {
        if !self.connected {
            return Err(TransportError::new(
                TransportErrorKind::Unavailable,
                "loopback transport is not connected",
            ));
        }
        let encoded = frame
            .encode()
            .map_err(|error| TransportError::new(TransportErrorKind::FrameEncode, error.message))?;
        if encoded.len() > MAX_MESSAGE_BYTES {
            return Err(TransportError::new(
                TransportErrorKind::PayloadTooLarge,
                alloc::format!(
                    "encoded frame is {} bytes; maximum is {}",
                    encoded.len(),
                    MAX_MESSAGE_BYTES
                ),
            ));
        }
        let mut state = self.state()?;
        let queue = state
            .queues
            .get_mut(&endpoint_key(&frame.target))
            .ok_or_else(|| {
                TransportError::new(
                    TransportErrorKind::TargetUnavailable,
                    alloc::format!("no loopback endpoint for {:?}", frame.target),
                )
            })?;
        queue.push_back(encoded);
        Ok(())
    }

    fn try_recv_frame(&mut self) -> Result<Option<Frame>, TransportError> {
        if !self.connected {
            return Err(TransportError::new(
                TransportErrorKind::Unavailable,
                "loopback transport is not connected",
            ));
        }
        let encoded = {
            let mut state = self.state()?;
            let queue = state
                .queues
                .get_mut(&endpoint_key(&self.local))
                .ok_or_else(|| {
                    TransportError::new(
                        TransportErrorKind::Internal,
                        alloc::format!("missing local loopback queue for {:?}", self.local),
                    )
                })?;
            queue.pop_front()
        };
        encoded
            .map(|text| {
                Frame::decode(&text).map_err(|error| {
                    TransportError::new(TransportErrorKind::FrameDecode, error.message)
                })
            })
            .transpose()
    }

    fn close(&mut self) -> Result<(), TransportError> {
        self.connected = false;
        Ok(())
    }
}

fn endpoint_key(addr: &Addr) -> String {
    alloc::format!("{}\0{}", addr.role, addr.id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use iot_proto_core::Kind;
    use serde_json::json;

    #[test]
    fn loopback_roundtrips_frame_json() {
        let bus = LoopbackBus::new();
        let a = Addr::new("client", "a");
        let d = Addr::new("device", "d");
        let mut sender = bus.transport(a.clone());
        let mut receiver = bus.transport(d.clone());
        sender.connect().unwrap();
        receiver.connect().unwrap();

        let frame = Frame::req(a, d, 7, json!({ "method": "device.jog.start" }));
        sender.send_frame(frame.clone()).unwrap();
        assert_eq!(receiver.try_recv_frame().unwrap(), Some(frame));
        assert_eq!(receiver.try_recv_frame().unwrap(), None);
    }

    #[test]
    fn loopback_keeps_payload_opaque() {
        let bus = LoopbackBus::new();
        let a = Addr::new("client", "a");
        let d = Addr::new("device", "d");
        let mut sender = bus.transport(a.clone());
        let mut receiver = bus.transport(d.clone());
        sender.connect().unwrap();
        receiver.connect().unwrap();

        let payload = json!({ "unexpected": [1, 2, { "nested": true }] });
        sender
            .send_frame(Frame::event(a, d, payload.clone()))
            .unwrap();
        let received = receiver.try_recv_frame().unwrap().unwrap();
        assert_eq!(received.kind, Kind::Event);
        assert_eq!(received.payload, payload);
    }
}
