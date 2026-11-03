use alloc::boxed::Box;
use alloc::collections::{BTreeMap, VecDeque};
use alloc::string::ToString;
use alloc::vec::Vec;
use core::mem;

use iot_proto_core::codec;
use iot_proto_core::{Addr, Event, Frame, Kind, Method, Request, RequestId, Response};
use serde_json::Value;

use crate::error::{SdkError, SdkErrorKind};
use crate::reconnect::{ReconnectAction, ReconnectPolicy, ReconnectState};
use crate::transport::Transport;
use crate::MAX_MESSAGE_BYTES;

#[derive(Debug, Clone, PartialEq)]
pub struct PendingRequest {
    pub method: Method,
    pub target: Addr,
}

#[derive(Debug, Clone, PartialEq)]
pub struct InboundRequest {
    pub source: Addr,
    pub target: Addr,
    pub request: Request,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Incoming {
    Request(InboundRequest),
    Response {
        request_id: RequestId,
        response: Response,
    },
    Event {
        source: Addr,
        event: Event,
    },
    Failed {
        request_id: RequestId,
        reason: SdkError,
    },
}

pub struct Session {
    local: Addr,
    target: Addr,
    transport: Box<dyn Transport>,
    next_request_id: RequestId,
    pending: BTreeMap<RequestId, PendingRequest>,
    inbox: VecDeque<Incoming>,
    reconnect: ReconnectState,
    connected: bool,
}

impl Session {
    pub fn new(
        local: Addr,
        target: Addr,
        transport: Box<dyn Transport>,
        reconnect_policy: ReconnectPolicy,
    ) -> Self {
        Self {
            local,
            target,
            transport,
            next_request_id: 1,
            pending: BTreeMap::new(),
            inbox: VecDeque::new(),
            reconnect: ReconnectState::new(reconnect_policy),
            connected: false,
        }
    }

    pub fn local(&self) -> &Addr {
        &self.local
    }

    pub fn target(&self) -> &Addr {
        &self.target
    }

    pub fn is_connected(&self) -> bool {
        self.connected
    }

    pub fn pending_len(&self) -> usize {
        self.pending.len()
    }

    pub fn connect(&mut self) -> Result<(), SdkError> {
        self.transport.connect().map_err(SdkError::from)?;
        self.connected = true;
        self.reconnect.on_connected();
        Ok(())
    }

    pub fn send_request(&mut self, method: &str, params: Value) -> Result<RequestId, SdkError> {
        if !self.connected {
            return Err(SdkError::disconnected("session is not connected"));
        }
        let method = Method::parse(method).map_err(SdkError::from)?;
        let request_id = self.allocate_request_id()?;
        let payload = codec::encode_request(&Request::new(request_id, method.clone(), params))
            .map_err(SdkError::from)?;
        ensure_payload_limit(&payload)?;
        let frame = Frame::req(self.local.clone(), self.target.clone(), request_id, payload);
        self.pending.insert(
            request_id,
            PendingRequest {
                method,
                target: self.target.clone(),
            },
        );
        if let Err(error) = self.transport.send_frame(frame) {
            self.pending.remove(&request_id);
            return Err(SdkError::from(error));
        }
        Ok(request_id)
    }

    pub fn send_response(
        &mut self,
        request: &InboundRequest,
        response: Response,
    ) -> Result<(), SdkError> {
        if response.request_id != request.request.request_id {
            return Err(SdkError::invalid_frame(alloc::format!(
                "response request_id {} does not match inbound request_id {}",
                response.request_id,
                request.request.request_id
            )));
        }
        let payload = codec::encode_response(&response).map_err(SdkError::from)?;
        ensure_payload_limit(&payload)?;
        let frame = Frame::resp(
            self.local.clone(),
            request.source.clone(),
            response.request_id,
            payload,
        );
        self.transport.send_frame(frame).map_err(SdkError::from)
    }

    pub fn send_event(&mut self, event: Event) -> Result<(), SdkError> {
        let payload = codec::encode_event(&event).map_err(SdkError::from)?;
        ensure_payload_limit(&payload)?;
        let frame = Frame::event(self.local.clone(), self.target.clone(), payload);
        self.transport.send_frame(frame).map_err(SdkError::from)
    }

    pub fn recv(&mut self) -> Result<Option<Incoming>, SdkError> {
        if let Some(incoming) = self.inbox.pop_front() {
            return Ok(Some(incoming));
        }

        let frame = match self.transport.try_recv_frame() {
            Ok(frame) => frame,
            Err(error) => {
                let sdk_error = SdkError::from(error);
                self.disconnect_with_reason(0, sdk_error.clone());
                return Err(sdk_error);
            }
        };
        let Some(frame) = frame else {
            return Ok(None);
        };
        self.decode_frame(frame).map(Some)
    }

    pub fn close(&mut self) -> Result<Vec<Incoming>, SdkError> {
        self.connected = false;
        self.fail_pending(SdkError::new(
            SdkErrorKind::Closed,
            "session closed with unfinished requests",
        ));
        self.transport.close().map_err(SdkError::from)?;
        Ok(self.drain_failures())
    }

    pub fn disconnect(&mut self, reason: SdkError) {
        self.disconnect_with_reason(0, reason);
    }

    pub fn reconnect_tick(&mut self, now_ms: u64) -> Result<Option<ReconnectAction>, SdkError> {
        let action = self.reconnect.tick(now_ms);
        if action == Some(ReconnectAction::Connect) {
            if let Err(error) = self.transport.connect() {
                let sdk_error = SdkError::from(error);
                self.reconnect.on_disconnect(now_ms);
                return Err(sdk_error);
            }
            self.connected = true;
            self.reconnect.on_connected();
        }
        Ok(action)
    }

    fn allocate_request_id(&mut self) -> Result<RequestId, SdkError> {
        if self.next_request_id == 0 {
            return Err(SdkError::new(
                SdkErrorKind::RequestIdExhausted,
                "request_id sequence is exhausted",
            ));
        }
        let mut candidate = self.next_request_id;
        loop {
            if !self.pending.contains_key(&candidate) {
                self.next_request_id = candidate.checked_add(1).unwrap_or(0);
                return Ok(candidate);
            }
            candidate = candidate.checked_add(1).ok_or_else(|| {
                SdkError::new(
                    SdkErrorKind::RequestIdExhausted,
                    "no monotonic request_id remains after the current pending set",
                )
            })?;
        }
    }

    fn decode_frame(&mut self, frame: Frame) -> Result<Incoming, SdkError> {
        if frame.target != self.local {
            return Err(SdkError::invalid_frame(alloc::format!(
                "frame target {:?} is not session local {:?}",
                frame.target,
                self.local
            )));
        }
        match frame.kind {
            Kind::Req => {
                let request = codec::decode_request(&frame.payload).map_err(SdkError::from)?;
                if frame.request_id != Some(request.request_id) {
                    return Err(SdkError::invalid_frame(
                        "request frame and payload request_id differ",
                    ));
                }
                Ok(Incoming::Request(InboundRequest {
                    source: frame.source,
                    target: frame.target,
                    request,
                }))
            }
            Kind::Resp => {
                let frame_id = frame.request_id.ok_or_else(|| {
                    SdkError::invalid_frame("response frame is missing request_id")
                })?;
                let pending = self.pending.get(&frame_id).ok_or_else(|| {
                    SdkError::new(
                        SdkErrorKind::UnexpectedRequestId,
                        alloc::format!("response request_id {frame_id} is not pending"),
                    )
                })?;
                if frame.source != pending.target {
                    return Err(SdkError::invalid_frame(alloc::format!(
                        "response source {:?} does not match pending target {:?}",
                        frame.source,
                        pending.target
                    )));
                }
                let response = codec::decode_response(&frame.payload).map_err(SdkError::from)?;
                if response.request_id != frame_id {
                    return Err(SdkError::invalid_frame(
                        "response frame and payload request_id differ",
                    ));
                }
                self.pending.remove(&frame_id);
                Ok(Incoming::Response {
                    request_id: frame_id,
                    response,
                })
            }
            Kind::Event => {
                if frame.request_id.is_some() {
                    return Err(SdkError::invalid_frame(
                        "event frame must not contain request_id",
                    ));
                }
                let event = codec::decode_event(&frame.payload).map_err(SdkError::from)?;
                Ok(Incoming::Event {
                    source: frame.source,
                    event,
                })
            }
        }
    }

    fn disconnect_with_reason(&mut self, now_ms: u64, reason: SdkError) {
        self.connected = false;
        self.fail_pending(reason);
        self.reconnect.on_disconnect(now_ms);
    }

    fn fail_pending(&mut self, reason: SdkError) {
        let pending = mem::take(&mut self.pending);
        for (request_id, _) in pending {
            self.inbox.push_back(Incoming::Failed {
                request_id,
                reason: reason.clone(),
            });
        }
    }

    fn drain_failures(&mut self) -> Vec<Incoming> {
        let mut failures = Vec::new();
        let mut remaining = VecDeque::new();
        while let Some(incoming) = self.inbox.pop_front() {
            match incoming {
                Incoming::Failed { .. } => failures.push(incoming),
                other => remaining.push_back(other),
            }
        }
        self.inbox = remaining;
        failures
    }
}

fn ensure_payload_limit(payload: &Value) -> Result<(), SdkError> {
    let size = serde_json::to_vec(payload)
        .map_err(|error| SdkError::new(SdkErrorKind::InvalidJson, error.to_string()))?
        .len();
    if size > MAX_MESSAGE_BYTES {
        return Err(SdkError::payload_too_large(size, MAX_MESSAGE_BYTES));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::TransportErrorKind;
    use crate::transport::LoopbackBus;
    use alloc::collections::VecDeque;
    use iot_proto_core::ResponseResult;
    use serde_json::json;

    #[derive(Default)]
    struct QueueTransport {
        frames: VecDeque<Frame>,
        fail_send: bool,
        fail_recv: bool,
        fail_close: bool,
    }

    impl Transport for QueueTransport {
        fn connect(&mut self) -> Result<(), crate::error::TransportError> {
            Ok(())
        }

        fn send_frame(&mut self, _frame: Frame) -> Result<(), crate::error::TransportError> {
            if self.fail_send {
                return Err(crate::error::TransportError::new(
                    TransportErrorKind::Send,
                    "injected send failure",
                ));
            }
            Ok(())
        }

        fn try_recv_frame(&mut self) -> Result<Option<Frame>, crate::error::TransportError> {
            if self.fail_recv {
                return Err(crate::error::TransportError::new(
                    TransportErrorKind::Receive,
                    "injected receive failure",
                ));
            }
            Ok(self.frames.pop_front())
        }

        fn close(&mut self) -> Result<(), crate::error::TransportError> {
            if self.fail_close {
                return Err(crate::error::TransportError::new(
                    TransportErrorKind::Close,
                    "injected close failure",
                ));
            }
            Ok(())
        }
    }

    fn sessions() -> (Session, Session) {
        let bus = LoopbackBus::new();
        let app = Addr::new("client", "app");
        let device = Addr::new("device", "dev");
        let mut app_session = Session::new(
            app.clone(),
            device.clone(),
            Box::new(bus.transport(app.clone())),
            ReconnectPolicy::new(10, 100),
        );
        let mut device_session = Session::new(
            device.clone(),
            app,
            Box::new(bus.transport(device)),
            ReconnectPolicy::new(10, 100),
        );
        app_session.connect().unwrap();
        device_session.connect().unwrap();
        (app_session, device_session)
    }

    #[test]
    fn request_response_roundtrip_matches_request_id() {
        let (mut app, mut device) = sessions();
        let request_id = app
            .send_request("device.jog.start", json!({ "axis": "x" }))
            .unwrap();
        let inbound = match device.recv().unwrap().unwrap() {
            Incoming::Request(request) => request,
            other => panic!("expected request, got {other:?}"),
        };
        assert_eq!(inbound.request.request_id, request_id);
        device
            .send_response(
                &inbound,
                Response::ok(request_id, json!({ "accepted": true })),
            )
            .unwrap();
        match app.recv().unwrap().unwrap() {
            Incoming::Response {
                request_id: got,
                response,
            } => {
                assert_eq!(got, request_id);
                assert_eq!(
                    response.result,
                    ResponseResult::Ok(json!({ "accepted": true }))
                );
            }
            other => panic!("expected response, got {other:?}"),
        }
        assert_eq!(app.pending_len(), 0);
    }

    #[test]
    fn each_session_starts_at_one_and_keeps_pending_isolated() {
        let bus = LoopbackBus::new();
        let d1 = Addr::new("device", "d1");
        let d2 = Addr::new("device", "d2");
        let d1_peer = bus.transport(d1.clone());
        let d2_peer = bus.transport(d2.clone());
        drop((d1_peer, d2_peer));

        let mut a1 = Session::new(
            Addr::new("client", "a1"),
            d1.clone(),
            Box::new(bus.transport(Addr::new("client", "a1"))),
            ReconnectPolicy::default(),
        );
        let mut a2 = Session::new(
            Addr::new("client", "a2"),
            d2.clone(),
            Box::new(bus.transport(Addr::new("client", "a2"))),
            ReconnectPolicy::default(),
        );
        let mut remote1 = Session::new(
            d1,
            Addr::new("client", "a1"),
            Box::new(bus.transport(Addr::new("device", "d1"))),
            ReconnectPolicy::default(),
        );
        let mut remote2 = Session::new(
            d2,
            Addr::new("client", "a2"),
            Box::new(bus.transport(Addr::new("device", "d2"))),
            ReconnectPolicy::default(),
        );
        a1.connect().unwrap();
        a2.connect().unwrap();
        remote1.connect().unwrap();
        remote2.connect().unwrap();

        assert_eq!(a1.send_request("device.jog.start", json!({})).unwrap(), 1);
        assert_eq!(a2.send_request("device.jog.start", json!({})).unwrap(), 1);
        assert_eq!(a1.pending_len(), 1);
        assert_eq!(a2.pending_len(), 1);
    }

    #[test]
    fn disconnect_turns_every_pending_request_into_visible_failure() {
        let bus = LoopbackBus::new();
        let app_addr = Addr::new("client", "app");
        let device_addr = Addr::new("device", "dev");
        let _remote = bus.transport(device_addr.clone());
        let mut app = Session::new(
            app_addr.clone(),
            device_addr,
            Box::new(bus.transport(app_addr)),
            ReconnectPolicy::default(),
        );
        app.connect().unwrap();
        let first = app.send_request("device.jog.start", json!({})).unwrap();
        let second = app.send_request("device.jog.stop", json!({})).unwrap();
        app.disconnect(SdkError::disconnected("link lost"));

        let mut failed_ids = Vec::new();
        while let Some(Incoming::Failed { request_id, .. }) = app.recv().unwrap() {
            failed_ids.push(request_id);
        }
        assert_eq!(failed_ids, alloc::vec![first, second]);
        assert_eq!(app.pending_len(), 0);
    }

    #[test]
    fn close_returns_unconsumed_pending_failures() {
        let bus = LoopbackBus::new();
        let app_addr = Addr::new("client", "app");
        let device_addr = Addr::new("device", "dev");
        let _remote = bus.transport(device_addr.clone());
        let mut app = Session::new(
            app_addr.clone(),
            device_addr,
            Box::new(bus.transport(app_addr)),
            ReconnectPolicy::default(),
        );
        app.connect().unwrap();
        let request_id = app.send_request("device.jog.start", json!({})).unwrap();
        let failures = app.close().unwrap();
        assert!(matches!(
            failures.as_slice(),
            [Incoming::Failed {
                request_id: got,
                ..
            }] if *got == request_id
        ));
    }

    #[test]
    fn close_failure_still_disconnects_and_exposes_pending_failure() {
        let app_addr = Addr::new("client", "app");
        let device_addr = Addr::new("device", "dev");
        let mut app = Session::new(
            app_addr,
            device_addr,
            Box::new(QueueTransport {
                fail_close: true,
                ..QueueTransport::default()
            }),
            ReconnectPolicy::default(),
        );
        app.connect().unwrap();
        let request_id = app.send_request("device.jog.start", json!({})).unwrap();

        let error = app.close().unwrap_err();
        assert_eq!(error.kind, SdkErrorKind::Transport);
        assert!(!app.is_connected());
        assert_eq!(app.pending_len(), 0);
        assert!(matches!(
            app.recv().unwrap(),
            Some(Incoming::Failed {
                request_id: got,
                ..
            }) if got == request_id
        ));
    }

    #[test]
    fn request_id_exhaustion_is_structured_not_panic() {
        let bus = LoopbackBus::new();
        let app_addr = Addr::new("client", "app");
        let device_addr = Addr::new("device", "dev");
        let _remote = bus.transport(device_addr.clone());
        let mut app = Session::new(
            app_addr.clone(),
            device_addr,
            Box::new(bus.transport(app_addr)),
            ReconnectPolicy::default(),
        );
        app.connect().unwrap();
        app.next_request_id = RequestId::MAX;
        app.pending.insert(
            RequestId::MAX,
            PendingRequest {
                method: Method::parse("device.jog.start").unwrap(),
                target: app.target.clone(),
            },
        );
        let error = app.send_request("device.jog.stop", json!({})).unwrap_err();
        assert_eq!(error.kind, SdkErrorKind::RequestIdExhausted);
    }

    #[test]
    fn send_failure_rolls_back_the_pending_request() {
        let app_addr = Addr::new("client", "app");
        let device_addr = Addr::new("device", "dev");
        let mut app = Session::new(
            app_addr,
            device_addr,
            Box::new(QueueTransport {
                fail_send: true,
                ..QueueTransport::default()
            }),
            ReconnectPolicy::default(),
        );
        app.connect().unwrap();

        let error = app
            .send_request(
                "device.jog.start",
                json!({ "axis": "x", "direction": "pos", "feedrate": 1.0 }),
            )
            .unwrap_err();

        assert_eq!(error.kind, SdkErrorKind::Transport);
        assert_eq!(app.pending_len(), 0);
    }

    #[test]
    fn unknown_response_request_id_is_rejected_without_removing_pending() {
        let app_addr = Addr::new("client", "app");
        let device_addr = Addr::new("device", "dev");
        let unknown_id = 43;
        let payload = codec::encode_response(&Response::ok(unknown_id, json!({}))).unwrap();
        let mut app = Session::new(
            app_addr.clone(),
            device_addr.clone(),
            Box::new(QueueTransport {
                frames: VecDeque::from([Frame::resp(device_addr, app_addr, unknown_id, payload)]),
                ..QueueTransport::default()
            }),
            ReconnectPolicy::default(),
        );
        app.connect().unwrap();
        app.send_request("device.jog.start", json!({})).unwrap();

        let error = app.recv().unwrap_err();
        assert_eq!(error.kind, SdkErrorKind::UnexpectedRequestId);
        assert_eq!(app.pending_len(), 1);
    }

    #[test]
    fn response_from_a_different_source_cannot_complete_a_pending_request() {
        let app_addr = Addr::new("client", "app");
        let device_addr = Addr::new("device", "dev");
        let intruder_addr = Addr::new("device", "intruder");
        let payload = codec::encode_response(&Response::ok(1, json!({}))).unwrap();
        let mut app = Session::new(
            app_addr.clone(),
            device_addr,
            Box::new(QueueTransport {
                frames: VecDeque::from([Frame::resp(intruder_addr, app_addr, 1, payload)]),
                ..QueueTransport::default()
            }),
            ReconnectPolicy::default(),
        );
        app.connect().unwrap();
        assert_eq!(app.send_request("device.jog.start", json!({})).unwrap(), 1);

        let error = app.recv().unwrap_err();
        assert_eq!(error.kind, SdkErrorKind::InvalidFrame);
        assert_eq!(app.pending_len(), 1);
    }

    #[test]
    fn delayed_response_from_before_reconnect_cannot_match_a_new_request() {
        let app_addr = Addr::new("client", "app");
        let device_addr = Addr::new("device", "dev");
        let mut app = Session::new(
            app_addr.clone(),
            device_addr.clone(),
            Box::new(QueueTransport::default()),
            ReconnectPolicy::new(10, 100),
        );
        app.connect().unwrap();
        let old_id = app.send_request("device.jog.start", json!({})).unwrap();
        app.disconnect(SdkError::disconnected("injected disconnect"));
        assert_eq!(
            app.reconnect_tick(10).unwrap(),
            Some(ReconnectAction::Connect)
        );
        let new_id = app.send_request("device.jog.stop", json!({})).unwrap();
        assert!(new_id > old_id);

        let old_response = codec::encode_response(&Response::ok(old_id, json!({}))).unwrap();
        app.transport = Box::new(QueueTransport {
            frames: VecDeque::from([Frame::resp(device_addr, app_addr, old_id, old_response)]),
            ..QueueTransport::default()
        });

        assert!(matches!(
            app.recv().unwrap(),
            Some(Incoming::Failed {
                request_id,
                ..
            }) if request_id == old_id
        ));
        let error = app.recv().unwrap_err();
        assert_eq!(error.kind, SdkErrorKind::UnexpectedRequestId);
        assert_eq!(app.pending_len(), 1);
    }
}
