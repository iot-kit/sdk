#![cfg(feature = "mqtt")]

#[path = "../examples/support/mqtt_broker/mod.rs"]
mod mqtt_broker;

use std::thread;
use std::time::{Duration, Instant};

use iot_app::{AppMessage, AppSdk, DeviceHandle};
use iot_common::{MqttConfig, MqttTransport, ReconnectPolicy, Session};
use iot_device::{DevicePoll, DeviceRuntime, VirtualIo};
use iot_proto_core::{Addr, ResponseResult};
use mqtt_broker::MockMqttBroker;
use serde_json::{json, Value};

const APP_ID: &str = "maker-mqtt";
const DEVICE_ID: &str = "virtual-mqtt";
const TIMEOUT: Duration = Duration::from_secs(3);
const POLL_INTERVAL: Duration = Duration::from_millis(10);

#[test]
fn job_and_device_requests_round_trip_over_mqtt() {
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

    round_trip(
        &mut app,
        &mut device,
        handle,
        "device.job.download",
        json!({ "file_url": "https://oss.example/mqtt-job.nc" }),
        &["device.job.download_progress"],
    );
    assert_eq!(device.behavior().job().phase, "downloaded");

    round_trip(
        &mut app,
        &mut device,
        handle,
        "device.device.set_fan",
        json!({ "speed": 70 }),
        &["device.device.fan_status"],
    );
    assert_eq!(device.behavior().peripherals().fan_speed, 70);
    assert_eq!(device.behavior().applied_count(), 2);

    assert!(app.close(handle).unwrap().is_empty());
    device.close().unwrap();
}

fn round_trip(
    app: &mut AppSdk,
    device: &mut DeviceRuntime<VirtualIo>,
    handle: DeviceHandle,
    method: &str,
    params: Value,
    expected_event_methods: &[&str],
) {
    let request_id = app.send(handle, method, params).unwrap();
    let handled = wait_for_handled(app, device, handle);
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
            assert_eq!(
                events
                    .iter()
                    .map(|event| event.method.as_str())
                    .collect::<Vec<_>>(),
                expected_event_methods
            );
        }
        other => panic!("expected handled request, got {other:?}"),
    }

    match next_app_message(app, device, handle) {
        AppMessage::Response {
            request_id: observed,
            response,
        } => {
            assert_eq!(observed, request_id);
            match response.result {
                ResponseResult::Ok(value) => {
                    let expected_action = method.rsplit('.').next().unwrap();
                    assert_eq!(value["accepted"], expected_action);
                }
                ResponseResult::Err(error) => panic!("unexpected response error: {error:?}"),
            }
        }
        other => panic!("expected response first, got {other:?}"),
    }

    for expected_method in expected_event_methods {
        match next_app_message(app, device, handle) {
            AppMessage::Event { method, params } => {
                assert_eq!(method.as_str(), *expected_method);
                if *expected_method == "device.job.download_progress" {
                    assert_eq!(params["percent"], 100);
                }
                if *expected_method == "device.device.fan_status" {
                    assert_eq!(params["speed"], 70);
                }
            }
            other => panic!("expected {expected_method} event, got {other:?}"),
        }
    }
}

fn wait_for_handled(
    app: &mut AppSdk,
    device: &mut DeviceRuntime<VirtualIo>,
    handle: DeviceHandle,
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
    handle: DeviceHandle,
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
