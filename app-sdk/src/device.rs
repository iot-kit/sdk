use alloc::boxed::Box;
use alloc::collections::{BTreeMap, BTreeSet};
use alloc::vec::Vec;

use iot_common::{
    InboundRequest, Incoming, ReconnectPolicy, SdkError, SdkErrorKind, Session, Transport,
};
use iot_proto_core::{Addr, Method, RequestId, Response};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Opaque app-side identity for one device connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct DeviceHandle(u64);

impl DeviceHandle {
    pub fn get(self) -> u64 {
        self.0
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum AppMessage {
    Response {
        request_id: RequestId,
        response: Response,
    },
    Event {
        method: Method,
        params: Value,
    },
    Failed {
        request_id: RequestId,
        reason: SdkError,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DevicePoll {
    pub handle: DeviceHandle,
    pub message: Result<Option<AppMessage>, SdkError>,
}

struct DeviceConnection {
    session: Session,
    target: Addr,
}

/// Multi-device app facade. Every handle owns an independent Session.
pub struct AppSdk {
    local: Addr,
    reconnect_policy: ReconnectPolicy,
    next_handle: u64,
    devices: BTreeMap<DeviceHandle, DeviceConnection>,
    closed: BTreeSet<DeviceHandle>,
}

impl AppSdk {
    pub fn new(local: Addr) -> Self {
        Self::with_reconnect(local, ReconnectPolicy::default())
    }

    pub fn with_reconnect(local: Addr, reconnect_policy: ReconnectPolicy) -> Self {
        Self {
            local,
            reconnect_policy,
            next_handle: 1,
            devices: BTreeMap::new(),
            closed: BTreeSet::new(),
        }
    }

    pub fn connect(
        &mut self,
        target: Addr,
        transport: Box<dyn Transport>,
    ) -> Result<DeviceHandle, SdkError> {
        let mut session = Session::new(
            self.local.clone(),
            target.clone(),
            transport,
            self.reconnect_policy,
        );
        session.connect()?;
        let handle = self.allocate_handle()?;
        self.devices
            .insert(handle, DeviceConnection { session, target });
        Ok(handle)
    }

    pub fn send(
        &mut self,
        handle: DeviceHandle,
        method: &str,
        params: Value,
    ) -> Result<RequestId, SdkError> {
        self.session_mut(handle)?.send_request(method, params)
    }

    pub fn recv(&mut self, handle: DeviceHandle) -> Result<Option<AppMessage>, SdkError> {
        let incoming = self.session_mut(handle)?.recv()?;
        Self::map_incoming(incoming)
    }

    /// Pull at most one item from every active handle. One failure does not
    /// stop later handles from being polled.
    pub fn poll_all(&mut self) -> Vec<DevicePoll> {
        let handles: Vec<_> = self.devices.keys().copied().collect();
        let mut polls = Vec::with_capacity(handles.len());
        for handle in handles {
            let message = match self.devices.get_mut(&handle) {
                Some(connection) => match connection.session.recv() {
                    Ok(incoming) => Self::map_incoming(incoming),
                    Err(error) => Err(error),
                },
                None => Err(SdkError::new(
                    SdkErrorKind::UnknownDevice,
                    alloc::format!("device handle {} is not active", handle.get()),
                )),
            };
            polls.push(DevicePoll { handle, message });
        }
        polls
    }

    pub fn close(&mut self, handle: DeviceHandle) -> Result<Vec<AppMessage>, SdkError> {
        if self.closed.contains(&handle) {
            return Err(SdkError::new(
                SdkErrorKind::DuplicateClose,
                alloc::format!("device handle {} is already closed", handle.get()),
            ));
        }
        let failures = self
            .devices
            .get_mut(&handle)
            .ok_or_else(|| {
                SdkError::new(
                    SdkErrorKind::UnknownDevice,
                    alloc::format!("device handle {} is unknown", handle.get()),
                )
            })?
            .session
            .close()?;
        if self.devices.remove(&handle).is_none() {
            return Err(SdkError::new(
                SdkErrorKind::UnknownDevice,
                alloc::format!("device handle {} disappeared while closing", handle.get()),
            ));
        }
        self.closed.insert(handle);

        let mut messages = Vec::new();
        for incoming in failures {
            if let Some(message) = Self::map_incoming(Some(incoming))? {
                messages.push(message);
            }
        }
        Ok(messages)
    }

    pub fn device_count(&self) -> usize {
        self.devices.len()
    }

    pub fn target(&self, handle: DeviceHandle) -> Result<&Addr, SdkError> {
        self.devices
            .get(&handle)
            .map(|connection| &connection.target)
            .ok_or_else(|| self.unknown_or_duplicate(handle))
    }

    fn session_mut(&mut self, handle: DeviceHandle) -> Result<&mut Session, SdkError> {
        let was_closed = self.closed.contains(&handle);
        if let Some(connection) = self.devices.get_mut(&handle) {
            return Ok(&mut connection.session);
        }
        if was_closed {
            Err(SdkError::new(
                SdkErrorKind::DuplicateClose,
                alloc::format!("device handle {} is already closed", handle.get()),
            ))
        } else {
            Err(SdkError::new(
                SdkErrorKind::UnknownDevice,
                alloc::format!("device handle {} is unknown", handle.get()),
            ))
        }
    }

    fn unknown_or_duplicate(&self, handle: DeviceHandle) -> SdkError {
        if self.closed.contains(&handle) {
            SdkError::new(
                SdkErrorKind::DuplicateClose,
                alloc::format!("device handle {} is already closed", handle.get()),
            )
        } else {
            SdkError::new(
                SdkErrorKind::UnknownDevice,
                alloc::format!("device handle {} is unknown", handle.get()),
            )
        }
    }

    fn allocate_handle(&mut self) -> Result<DeviceHandle, SdkError> {
        if self.next_handle == 0 {
            return Err(SdkError::new(
                SdkErrorKind::DeviceHandleExhausted,
                "device handle sequence is exhausted",
            ));
        }
        let handle = DeviceHandle(self.next_handle);
        self.next_handle = self.next_handle.checked_add(1).unwrap_or(0);
        Ok(handle)
    }

    fn map_incoming(incoming: Option<Incoming>) -> Result<Option<AppMessage>, SdkError> {
        match incoming {
            None => Ok(None),
            Some(Incoming::Response {
                request_id,
                response,
            }) => Ok(Some(AppMessage::Response {
                request_id,
                response,
            })),
            Some(Incoming::Event { event, .. }) => Ok(Some(AppMessage::Event {
                method: event.method,
                params: event.params,
            })),
            Some(Incoming::Failed { request_id, reason }) => {
                Ok(Some(AppMessage::Failed { request_id, reason }))
            }
            Some(Incoming::Request(inbound)) => Err(Self::unsupported_request(&inbound)),
        }
    }

    fn unsupported_request(inbound: &InboundRequest) -> SdkError {
        SdkError::new(
            SdkErrorKind::UnsupportedInboundRequest,
            alloc::format!(
                "app SDK does not consume inbound request {}",
                inbound.request.method.as_str()
            ),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iot_common::{Incoming, LoopbackBus, TransportError, TransportErrorKind};
    use iot_proto_core::{Event as ProtoEvent, Method, ResponseResult};

    struct CloseFailureTransport;

    impl Transport for CloseFailureTransport {
        fn connect(&mut self) -> Result<(), TransportError> {
            Ok(())
        }

        fn send_frame(&mut self, _frame: iot_proto_core::Frame) -> Result<(), TransportError> {
            Ok(())
        }

        fn try_recv_frame(&mut self) -> Result<Option<iot_proto_core::Frame>, TransportError> {
            Ok(None)
        }

        fn close(&mut self) -> Result<(), TransportError> {
            Err(TransportError::new(
                TransportErrorKind::Close,
                "injected close failure",
            ))
        }
    }

    fn connect_peer(app: &mut AppSdk, device_id: &str) -> (DeviceHandle, Session) {
        let bus = LoopbackBus::new();
        let app_addr = app.local.clone();
        let device_addr = Addr::new("device", device_id);
        let handle = app
            .connect(
                device_addr.clone(),
                Box::new(bus.transport(app_addr.clone())),
            )
            .unwrap();
        let mut peer = Session::new(
            device_addr.clone(),
            app_addr,
            Box::new(bus.transport(device_addr)),
            ReconnectPolicy::default(),
        );
        peer.connect().unwrap();
        (handle, peer)
    }

    fn take_request(peer: &mut Session) -> InboundRequest {
        match peer.recv().unwrap().unwrap() {
            Incoming::Request(request) => request,
            other => panic!("expected request, got {other:?}"),
        }
    }

    fn proto_event(method: &str, params: Value) -> ProtoEvent {
        ProtoEvent::new(Method::parse(method).unwrap(), params)
    }

    #[test]
    fn two_devices_keep_job_and_device_messages_isolated() {
        let mut app = AppSdk::new(Addr::new("client", "app-a"));
        let (first, mut first_peer) = connect_peer(&mut app, "d1");
        let (second, mut second_peer) = connect_peer(&mut app, "d2");

        let first_id = app
            .send(
                first,
                "device.job.download",
                serde_json::json!({ "file_url": "https://oss.example/one.nc" }),
            )
            .unwrap();
        let second_id = app
            .send(
                second,
                "device.device.set_fan",
                serde_json::json!({ "speed": 60 }),
            )
            .unwrap();
        assert_eq!(first_id, 1);
        assert_eq!(second_id, 1);
        assert_eq!(
            app.devices
                .get(&first)
                .map(|connection| connection.session.pending_len()),
            Some(1)
        );
        assert_eq!(
            app.devices
                .get(&second)
                .map(|connection| connection.session.pending_len()),
            Some(1)
        );

        let first_request = take_request(&mut first_peer);
        let second_request = take_request(&mut second_peer);
        assert_eq!(
            first_request.request.params["file_url"],
            "https://oss.example/one.nc"
        );
        assert_eq!(second_request.request.params["speed"], 60);
        assert_eq!(first_request.request.method.as_str(), "device.job.download");
        assert_eq!(
            second_request.request.method.as_str(),
            "device.device.set_fan"
        );
        first_peer
            .send_response(
                &first_request,
                Response::ok(
                    first_id,
                    serde_json::json!({ "accepted": "download", "slot": "one" }),
                ),
            )
            .unwrap();
        second_peer
            .send_response(
                &second_request,
                Response::ok(
                    second_id,
                    serde_json::json!({ "accepted": "set_fan", "slot": "two" }),
                ),
            )
            .unwrap();
        first_peer
            .send_event(proto_event(
                "device.job.download_progress",
                serde_json::json!({ "percent": 100 }),
            ))
            .unwrap();
        second_peer
            .send_event(proto_event(
                "device.device.fan_status",
                serde_json::json!({ "speed": 60 }),
            ))
            .unwrap();

        match app.recv(first).unwrap().unwrap() {
            AppMessage::Response { response, .. } => match response.result {
                ResponseResult::Ok(value) => assert_eq!(value["slot"], "one"),
                ResponseResult::Err(error) => panic!("unexpected first error: {error:?}"),
            },
            other => panic!("expected first response, got {other:?}"),
        }
        match app.recv(second).unwrap().unwrap() {
            AppMessage::Response { response, .. } => match response.result {
                ResponseResult::Ok(value) => assert_eq!(value["slot"], "two"),
                ResponseResult::Err(error) => panic!("unexpected second error: {error:?}"),
            },
            other => panic!("expected second response, got {other:?}"),
        }
        match app.recv(first).unwrap().unwrap() {
            AppMessage::Event { method, params } => {
                assert_eq!(method.as_str(), "device.job.download_progress");
                assert_eq!(params["percent"], 100);
            }
            other => panic!("expected first job event, got {other:?}"),
        }
        match app.recv(second).unwrap().unwrap() {
            AppMessage::Event { method, params } => {
                assert_eq!(method.as_str(), "device.device.fan_status");
                assert_eq!(params["speed"], 60);
            }
            other => panic!("expected second device event, got {other:?}"),
        }
        assert!(app.recv(first).unwrap().is_none());
        assert!(app.recv(second).unwrap().is_none());

        app.close(first).unwrap();
        assert_eq!(app.device_count(), 1);
        assert_eq!(app.target(second).unwrap().id, "d2");
    }

    #[test]
    fn poll_all_reports_idle_and_active_devices_once_per_handle() {
        let mut app = AppSdk::new(Addr::new("client", "app-poll"));
        let (idle, _idle_peer) = connect_peer(&mut app, "idle");
        let (active, mut active_peer) = connect_peer(&mut app, "active");
        active_peer
            .send_event(proto_event(
                "client.state.changed",
                serde_json::json!({ "schema_version": 0 }),
            ))
            .unwrap();

        let polls = app.poll_all();
        assert_eq!(polls.len(), 2);
        let idle_poll = polls
            .iter()
            .find(|poll| poll.handle == idle)
            .expect("idle handle must be polled");
        assert_eq!(idle_poll.message.as_ref().unwrap(), &None);
        let active_poll = polls
            .iter()
            .find(|poll| poll.handle == active)
            .expect("active handle must be polled");
        assert!(matches!(
            active_poll.message.as_ref().unwrap(),
            Some(AppMessage::Event { .. })
        ));
    }

    #[test]
    fn unknown_and_closed_handles_return_structured_errors() {
        let mut app = AppSdk::new(Addr::new("client", "app-errors"));
        let unknown = DeviceHandle(9_999);
        assert_eq!(
            app.send(unknown, "device.jog.start", serde_json::json!({}))
                .unwrap_err()
                .kind,
            SdkErrorKind::UnknownDevice
        );

        let (handle, _peer) = connect_peer(&mut app, "closing");
        app.close(handle).unwrap();
        for error in [
            app.send(handle, "device.jog.start", serde_json::json!({}))
                .unwrap_err(),
            app.recv(handle).unwrap_err(),
            app.close(handle).unwrap_err(),
        ] {
            assert_eq!(error.kind, SdkErrorKind::DuplicateClose);
        }
    }

    #[test]
    fn close_failure_keeps_handle_and_exposes_pending_failure() {
        let mut app = AppSdk::new(Addr::new("client", "app-close-error"));
        let handle = app
            .connect(
                Addr::new("device", "close-error"),
                Box::new(CloseFailureTransport),
            )
            .unwrap();
        let request_id = app
            .send(handle, "device.jog.start", serde_json::json!({}))
            .unwrap();

        let error = app.close(handle).unwrap_err();
        assert_eq!(error.kind, SdkErrorKind::Transport);
        assert_eq!(app.device_count(), 1);
        assert!(matches!(
            app.recv(handle).unwrap(),
            Some(AppMessage::Failed {
                request_id: got,
                ..
            }) if got == request_id
        ));
    }

    #[test]
    fn app_rejects_inbound_requests_instead_of_silently_consuming_them() {
        let mut app = AppSdk::new(Addr::new("client", "app-reject"));
        let (handle, mut peer) = connect_peer(&mut app, "request-sender");
        peer.send_request("client.state.query", serde_json::json!({}))
            .unwrap();

        let error = app.recv(handle).unwrap_err();
        assert_eq!(error.kind, SdkErrorKind::UnsupportedInboundRequest);
    }
}
