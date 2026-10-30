#[path = "../examples/support/mqtt_broker/mod.rs"]
mod mqtt_broker;

use std::thread;
use std::time::{Duration, Instant};

use iot_app::{AppMessage, AppSdk};
use iot_common::{MqttConfig, MqttTransport, ReconnectPolicy, Session};
use iot_device::{DevicePoll, DeviceRuntime, VirtualIo};
use iot_proto_core::{Addr, ResponseResult};
use mqtt_broker::MockMqttBroker;
use serde_json::json;

const APP_ID: &str = "maker-mqtt";
const DEVICE_ID: &str = "virtual-mqtt";
const TIMEOUT: Duration = Duration::from_secs(3);
const POLL_INTERVAL: Duration = Duration::from_millis(10);

#[test]
fn method_request_response_and_event_round_trip_over_mqtt() {
    let broker = MockMqttBroker::start(APP_ID, DEVICE_ID).unwrap();
    let app_addr = Addr::new("client", APP_ID);
    let device_addr = Addr::new("device", DEVICE_ID);

    let mut app = AppSdk::new(app_addr.clone());
    let handle = app
        .connect(
            device_addr.clone(),
            Box::new(MqttTransport::new(MqttConfig::app(
                APP_ID,
                "127.0.0.1",
                broker.port(),
            ))),
        )
        .unwrap();

    let mut device = DeviceRuntime::new(
        Session::new(
            device_addr.clone(),
            app_addr,
            Box::new(MqttTransport::new(MqttConfig::device(
                DEVICE_ID,
                "127.0.0.1",
                broker.port(),
            ))),
            ReconnectPolicy::default(),
        ),
        iot_proto_classical::router(),
        VirtualIo::new(),
    );
    device.connect().unwrap();

    let request_id = app
        .send(
            handle,
            "device.jog.start",
            json!({
                "axis": "x",
                "direction": "pos",
                "feedrate": 1200.0
            }),
        )
        .unwrap();

    let handled = wait_for_handled(&mut app, &mut device, handle);
    match &handled {
        DevicePoll::Handled {
            request_id: observed,
            response,
            events,
            behavior_called,
            ..
        } => {
            assert_eq!(*observed, request_id);
            assert!(response.is_ok());
            assert!(behavior_called);
            assert_eq!(events.len(), 1);
        }
        other => panic!("expected handled request, got {other:?}"),
    }

    match next_app_message(&mut app, &mut device, handle) {
        AppMessage::Response {
            request_id: observed,
            response,
        } => {
            assert_eq!(observed, request_id);
            match response.result {
                ResponseResult::Ok(value) => {
                    assert_eq!(value["axis"], "x");
                    assert_eq!(value["direction"], "pos");
                }
                ResponseResult::Err(error) => panic!("unexpected response error: {error:?}"),
            }
        }
        other => panic!("expected response first, got {other:?}"),
    }

    match next_app_message(&mut app, &mut device, handle) {
        AppMessage::Event { method, params } => {
            assert_eq!(method.as_str(), "device.state.report");
            assert_eq!(params["schema_version"], 0);
            assert_eq!(params["machine"]["state"], "jogging");
            assert_eq!(params["machine"]["position"]["x"], 0.1);
        }
        other => panic!("expected state event second, got {other:?}"),
    }

    assert_eq!(device.behavior().applied_count(), 1);
    assert_eq!(device.behavior().machine().state, "jogging");
    assert!(app.close(handle).unwrap().is_empty());
    device.close().unwrap();
}

fn wait_for_handled(
    app: &mut AppSdk,
    device: &mut DeviceRuntime<VirtualIo>,
    handle: iot_app::DeviceHandle,
) -> DevicePoll {
    let deadline = Instant::now() + TIMEOUT;
    loop {
        if let Some(poll) = device.poll().unwrap() {
            return poll;
        }
        app.recv(handle).unwrap();
        assert!(Instant::now() < deadline, "MQTT request timed out");
        thread::sleep(POLL_INTERVAL);
    }
}

fn next_app_message(
    app: &mut AppSdk,
    device: &mut DeviceRuntime<VirtualIo>,
    handle: iot_app::DeviceHandle,
) -> AppMessage {
    let deadline = Instant::now() + TIMEOUT;
    loop {
        if let Some(message) = app.recv(handle).unwrap() {
            return message;
        }
        device.poll().unwrap();
        assert!(Instant::now() < deadline, "MQTT response/event timed out");
        thread::sleep(POLL_INTERVAL);
    }
}
