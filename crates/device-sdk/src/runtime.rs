use alloc::vec::Vec;

use iot_common::{Incoming, SdkError, Session};
use iot_proto_core::{Event, Method, RequestId, Response, ResponseResult, Router};

use crate::behavior::{AppliedRequest, DeviceBehavior};

#[derive(Debug, Clone, PartialEq)]
pub enum DevicePoll {
    Handled {
        request_id: RequestId,
        method: Method,
        response: Response,
        events: Vec<Event>,
        behavior_called: bool,
    },
    Other(Incoming),
}

/// Device-side orchestration owner. One instance owns one Session, Router, and behavior.
pub struct DeviceRuntime<B> {
    session: Session,
    router: Router,
    behavior: B,
}

impl<B: DeviceBehavior> DeviceRuntime<B> {
    pub fn new(session: Session, router: Router, behavior: B) -> Self {
        Self {
            session,
            router,
            behavior,
        }
    }

    pub fn session(&self) -> &Session {
        &self.session
    }

    pub fn session_mut(&mut self) -> &mut Session {
        &mut self.session
    }

    pub fn router(&self) -> &Router {
        &self.router
    }

    pub fn behavior(&self) -> &B {
        &self.behavior
    }

    pub fn behavior_mut(&mut self) -> &mut B {
        &mut self.behavior
    }

    pub fn connect(&mut self) -> Result<(), SdkError> {
        self.session.connect()
    }

    /// Process at most one inbound item. Requests are routed, applied, responded to,
    /// and only then followed by behavior events.
    pub fn poll(&mut self) -> Result<Option<DevicePoll>, SdkError> {
        let Some(incoming) = self.session.recv()? else {
            return Ok(None);
        };

        let Incoming::Request(inbound) = incoming else {
            return Ok(Some(DevicePoll::Other(incoming)));
        };

        let request_id = inbound.request.request_id;
        let method = inbound.request.method.clone();
        let routed = self.router.dispatch(&inbound.request);

        let validated = match routed.result {
            ResponseResult::Err(_) => {
                self.session.send_response(&inbound, routed.clone())?;
                return Ok(Some(DevicePoll::Handled {
                    request_id,
                    method,
                    response: routed,
                    events: Vec::new(),
                    behavior_called: false,
                }));
            }
            ResponseResult::Ok(validated) => validated,
        };

        let applied = AppliedRequest {
            method: method.clone(),
            params: inbound.request.params.clone(),
            validated,
        };

        let (response, events, behavior_called) = match self.behavior.apply(&applied) {
            Ok(events) => {
                let response = Response::ok(request_id, applied.validated);
                (response, events, true)
            }
            Err(error) => {
                let response = Response::err(request_id, error.to_proto_error());
                (response, Vec::new(), true)
            }
        };

        self.session.send_response(&inbound, response.clone())?;
        for event in &events {
            self.session.send_event(event.clone())?;
        }

        Ok(Some(DevicePoll::Handled {
            request_id,
            method,
            response,
            events,
            behavior_called,
        }))
    }

    pub fn poll_until_idle(&mut self) -> Result<Vec<DevicePoll>, SdkError> {
        let mut processed = Vec::new();
        while let Some(item) = self.poll()? {
            processed.push(item);
        }
        Ok(processed)
    }

    pub fn close(&mut self) -> Result<Vec<Incoming>, SdkError> {
        self.session.close()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::behavior::{AppliedRequest, BehaviorError, DeviceBehavior};
    use crate::virtual_io::VirtualIo;
    use alloc::vec;
    use iot_app::{AppMessage, AppSdk, DeviceHandle};
    use iot_common::{LoopbackBus, ReconnectPolicy};
    use iot_proto_core::{Addr, ErrorKind, Event, Method, ResponseResult};
    use serde_json::json;

    struct RecordingBehavior {
        calls: u32,
        should_fail: bool,
    }

    impl RecordingBehavior {
        fn succeeding() -> Self {
            Self {
                calls: 0,
                should_fail: false,
            }
        }

        fn failing() -> Self {
            Self {
                calls: 0,
                should_fail: true,
            }
        }
    }

    impl DeviceBehavior for RecordingBehavior {
        fn apply(&mut self, request: &AppliedRequest) -> Result<Vec<Event>, BehaviorError> {
            self.calls = self.calls.saturating_add(1);
            if self.should_fail {
                return Err(BehaviorError::new(
                    "test_failure",
                    alloc::format!("failed after validating {}", request.method.as_str()),
                ));
            }
            let method = Method::parse("device.device.machine_state")
                .map_err(|error| BehaviorError::new("test_event", error.message))?;
            Ok(vec![Event::new(method, json!({ "state": "idle" }))])
        }
    }

    fn rig<B: DeviceBehavior>(behavior: B) -> (AppSdk, DeviceRuntime<B>, DeviceHandle) {
        let bus = LoopbackBus::new();
        let app_addr = Addr::new("client", "app-test");
        let device_addr = Addr::new("device", "device-test");
        let mut app = AppSdk::new(app_addr.clone());
        let handle = app
            .connect(
                device_addr.clone(),
                Box::new(bus.transport(app_addr.clone())),
            )
            .unwrap();
        let session = Session::new(
            device_addr.clone(),
            app_addr,
            Box::new(bus.transport(device_addr)),
            ReconnectPolicy::default(),
        );
        let mut device = DeviceRuntime::new(session, iot_proto_classical::router(), behavior);
        device.connect().unwrap();
        (app, device, handle)
    }

    fn valid_jog_params() -> serde_json::Value {
        json!({ "axis": "x", "direction": "pos", "feedrate": 1200.0 })
    }

    #[test]
    fn valid_request_applies_virtual_io_then_response_precedes_native_events() {
        let (mut app, mut device, handle) = rig(VirtualIo::new());
        let request_id = app
            .send(handle, "device.jog.start", valid_jog_params())
            .unwrap();

        let handled = device.poll().unwrap().unwrap();
        match &handled {
            DevicePoll::Handled {
                request_id: got,
                response,
                events,
                behavior_called,
                ..
            } => {
                assert_eq!(*got, request_id);
                assert!(response.is_ok());
                assert!(behavior_called);
                assert_eq!(events.len(), 2);
                assert_eq!(events[0].method.as_str(), "device.jog.position");
                assert_eq!(events[0].params["x"], 0.1);
                assert_eq!(events[1].method.as_str(), "device.device.machine_state");
                assert_eq!(events[1].params["state"], "running");
            }
            other => panic!("expected handled request, got {other:?}"),
        }
        assert_eq!(device.behavior().applied_count(), 1);
        assert_eq!(device.behavior().machine().state, "running");
        assert_eq!(device.behavior().machine().x, 0.1);

        let response = app.recv(handle).unwrap().unwrap();
        match response {
            AppMessage::Response {
                request_id: got,
                response,
            } => {
                assert_eq!(got, request_id);
                assert!(response.is_ok());
            }
            other => panic!("expected response first, got {other:?}"),
        }

        match app.recv(handle).unwrap().unwrap() {
            AppMessage::Event { method, params } => {
                assert_eq!(method.as_str(), "device.jog.position");
                assert_eq!(params["x"], 0.1);
                assert_eq!(params["y"], 0.0);
                assert_eq!(params["z"], 0.0);
            }
            other => panic!("expected jog position event second, got {other:?}"),
        }
        match app.recv(handle).unwrap().unwrap() {
            AppMessage::Event { method, params } => {
                assert_eq!(method.as_str(), "device.device.machine_state");
                assert_eq!(params["state"], "running");
            }
            other => panic!("expected machine state event third, got {other:?}"),
        }
        assert!(app.recv(handle).unwrap().is_none());
    }

    #[test]
    fn router_error_does_not_call_behavior_and_returns_structured_response() {
        let (mut app, mut device, handle) = rig(RecordingBehavior::succeeding());
        let request_id = app.send(handle, "device.jog.wiggle", json!({})).unwrap();

        let handled = device.poll().unwrap().unwrap();
        match &handled {
            DevicePoll::Handled {
                request_id: got,
                response,
                events,
                behavior_called,
                ..
            } => {
                assert_eq!(*got, request_id);
                assert!(!response.is_ok());
                assert!(!behavior_called);
                assert!(events.is_empty());
            }
            other => panic!("expected handled error, got {other:?}"),
        }
        assert_eq!(device.behavior().calls, 0);

        match app.recv(handle).unwrap().unwrap() {
            AppMessage::Response { response, .. } => match response.result {
                ResponseResult::Err(error) => {
                    assert_eq!(error.kind, ErrorKind::ActionNotFound);
                }
                ResponseResult::Ok(value) => panic!("unexpected ok response: {value}"),
            },
            other => panic!("expected error response, got {other:?}"),
        }
    }

    #[test]
    fn router_param_error_does_not_call_behavior() {
        let (mut app, mut device, handle) = rig(RecordingBehavior::succeeding());
        let request_id = app.send(handle, "device.job.download", json!({})).unwrap();

        let handled = device.poll().unwrap().unwrap();
        match &handled {
            DevicePoll::Handled {
                request_id: got,
                response,
                events,
                behavior_called,
                ..
            } => {
                assert_eq!(*got, request_id);
                assert!(!response.is_ok());
                assert!(!behavior_called);
                assert!(events.is_empty());
            }
            other => panic!("expected handled parameter error, got {other:?}"),
        }
        assert_eq!(device.behavior().calls, 0);
    }

    #[test]
    fn behavior_failure_replaces_success_response_and_emits_no_event() {
        let (mut app, mut device, handle) = rig(RecordingBehavior::failing());
        let request_id = app
            .send(handle, "device.jog.start", valid_jog_params())
            .unwrap();

        let handled = device.poll().unwrap().unwrap();
        match &handled {
            DevicePoll::Handled {
                request_id: got,
                response,
                events,
                behavior_called,
                ..
            } => {
                assert_eq!(*got, request_id);
                assert!(!response.is_ok());
                assert!(behavior_called);
                assert!(events.is_empty());
            }
            other => panic!("expected handled behavior failure, got {other:?}"),
        }
        assert_eq!(device.behavior().calls, 1);

        match app.recv(handle).unwrap().unwrap() {
            AppMessage::Response { response, .. } => match response.result {
                ResponseResult::Err(error) => {
                    assert_eq!(error.kind, ErrorKind::BadParams);
                    assert!(error.message.contains("test_failure"));
                }
                ResponseResult::Ok(value) => panic!("unexpected ok response: {value}"),
            },
            other => panic!("expected behavior error response, got {other:?}"),
        }
        assert!(app.recv(handle).unwrap().is_none());
    }
}
