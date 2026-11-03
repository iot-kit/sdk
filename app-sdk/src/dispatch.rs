use alloc::boxed::Box;
use alloc::vec::Vec;

use iot_common::{SdkError, Transport};
use iot_proto_core::{Addr, RequestId};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::device::{AppMessage, AppSdk, DeviceHandle, DevicePoll};
use crate::ipc::{AppIpcCommand, AppIpcReply};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct DispatchAccepted {
    pub request_id: RequestId,
}

/// Rust-side engine behind maker's thin TypeScript IDeviceDispatch adapter.
pub struct DeviceDispatchService {
    app: AppSdk,
}

impl DeviceDispatchService {
    pub fn new(local: Addr) -> Self {
        Self {
            app: AppSdk::new(local),
        }
    }

    pub fn from_app(app: AppSdk) -> Self {
        Self { app }
    }

    pub fn connect(
        &mut self,
        target: Addr,
        transport: Box<dyn Transport>,
    ) -> Result<DeviceHandle, SdkError> {
        self.app.connect(target, transport)
    }

    pub fn dispatch(
        &mut self,
        handle: DeviceHandle,
        method: &str,
        params: Value,
    ) -> Result<DispatchAccepted, SdkError> {
        let request_id = self.app.send(handle, method, params)?;
        Ok(DispatchAccepted { request_id })
    }

    pub fn recv(&mut self, handle: DeviceHandle) -> Result<Option<AppMessage>, SdkError> {
        self.app.recv(handle)
    }

    pub fn poll_all(&mut self) -> Vec<DevicePoll> {
        self.app.poll_all()
    }

    pub fn close(&mut self, handle: DeviceHandle) -> Result<Vec<AppMessage>, SdkError> {
        self.app.close(handle)
    }

    pub fn handle_ipc(&mut self, command: AppIpcCommand) -> Result<AppIpcReply, SdkError> {
        match command {
            AppIpcCommand::Send {
                handle,
                method,
                params,
            } => {
                let accepted = self.dispatch(handle, &method, params)?;
                Ok(AppIpcReply::Accepted { accepted })
            }
            AppIpcCommand::Recv { handle } => {
                let message = self.recv(handle)?;
                Ok(AppIpcReply::Message { message })
            }
            AppIpcCommand::Close { handle } => {
                let failures = self.close(handle)?;
                Ok(AppIpcReply::Closed { failures })
            }
        }
    }

    pub fn app(&self) -> &AppSdk {
        &self.app
    }

    pub fn app_mut(&mut self) -> &mut AppSdk {
        &mut self.app
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ipc::{AppIpcCommand, AppIpcReply};
    use iot_common::{Incoming, LoopbackBus, ReconnectPolicy, Session};
    use iot_proto_core::{Response, ResponseResult};
    use serde_json::json;

    #[test]
    fn dispatch_and_ipc_send_recv_close_share_the_same_engine() {
        let bus = LoopbackBus::new();
        let app_addr = Addr::new("client", "dispatch-app");
        let device_addr = Addr::new("device", "dispatch-device");
        let mut service = DeviceDispatchService::new(app_addr.clone());
        let handle = service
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

        let accepted = match service
            .handle_ipc(AppIpcCommand::Send {
                handle,
                method: "device.jog.start".into(),
                params: json!({ "axis": "x", "direction": "pos", "feedrate": 1.0 }),
            })
            .unwrap()
        {
            AppIpcReply::Accepted { accepted } => accepted,
            other => panic!("expected accepted reply, got {other:?}"),
        };
        let request = match peer.recv().unwrap().unwrap() {
            Incoming::Request(request) => request,
            other => panic!("expected request, got {other:?}"),
        };
        assert_eq!(request.request.request_id, accepted.request_id);
        peer.send_response(
            &request,
            Response::ok(accepted.request_id, json!({ "accepted": "start" })),
        )
        .unwrap();

        match service.handle_ipc(AppIpcCommand::Recv { handle }).unwrap() {
            AppIpcReply::Message {
                message: Some(AppMessage::Response { response, .. }),
            } => match response.result {
                ResponseResult::Ok(value) => assert_eq!(value["accepted"], "start"),
                ResponseResult::Err(error) => panic!("unexpected response error: {error:?}"),
            },
            other => panic!("expected response message, got {other:?}"),
        }
        assert!(matches!(
            service.handle_ipc(AppIpcCommand::Close { handle }).unwrap(),
            AppIpcReply::Closed { .. }
        ));
    }
}
