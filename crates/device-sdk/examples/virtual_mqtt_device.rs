#[path = "support/mqtt_broker/mod.rs"]
mod mqtt_broker;

use std::error::Error;
use std::thread;
use std::time::{Duration, Instant};

use iot_app::{AppMessage, AppSdk, DeviceHandle};
use iot_common::{MqttConfig, MqttTransport, ReconnectPolicy, Session};
use iot_device::{DevicePoll, DeviceRuntime, VirtualIo};
use iot_proto_core::{Addr, ResponseResult};
use mqtt_broker::MockMqttBroker;
use serde_json::json;

const APP_ID: &str = "maker-mqtt-example";
const DEVICE_ID: &str = "virtual-mqtt-001";
const TIMEOUT: Duration = Duration::from_secs(3);
const POLL_INTERVAL: Duration = Duration::from_millis(10);

fn main() -> Result<(), Box<dyn Error>> {
    let broker = MockMqttBroker::start(APP_ID, DEVICE_ID)?;
    let app_addr = Addr::new("client", APP_ID);
    let device_addr = Addr::new("device", DEVICE_ID);

    let mut app = AppSdk::new(app_addr.clone());
    let handle = app.connect(
        device_addr.clone(),
        Box::new(MqttTransport::new(MqttConfig::app(
            APP_ID,
            "127.0.0.1",
            broker.port(),
        ))),
    )?;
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
    device.connect()?;
    println!(
        "mock MQTT broker: 127.0.0.1:{} (app={APP_ID}, device={DEVICE_ID})",
        broker.port()
    );

    let request_id = app.send(
        handle,
        "device.jog.start",
        json!({
            "axis": "x",
            "direction": "pos",
            "feedrate": 1200.0
        }),
    )?;
    println!("app -> MQTT -> device: device.jog.start request_id={request_id}");

    let handled = wait_for_handled(&mut app, &mut device, handle)?;
    match &handled {
        DevicePoll::Handled {
            request_id,
            response,
            events,
            ..
        } => println!(
            "device handled: request_id={request_id} ok={} events={}",
            response.is_ok(),
            events.len()
        ),
        other => return Err(format!("expected handled request, got {other:?}").into()),
    }

    match next_app_message(&mut app, &mut device, handle)? {
        AppMessage::Response {
            request_id,
            response,
        } => match response.result {
            ResponseResult::Ok(value) => {
                println!("device -> MQTT -> app response: request_id={request_id} ok={value}");
            }
            ResponseResult::Err(error) => {
                return Err(format!("jog was rejected: {error:?}").into());
            }
        },
        other => return Err(format!("expected response, got {other:?}").into()),
    }

    match next_app_message(&mut app, &mut device, handle)? {
        AppMessage::Event { method, params } => {
            println!(
                "device -> MQTT -> app event: method={} params={params}",
                method.as_str()
            );
        }
        other => return Err(format!("expected event, got {other:?}").into()),
    }

    let machine = device.behavior().machine();
    println!(
        "virtual machine: state={} position=({}, {}, {})",
        machine.state, machine.x, machine.y, machine.z
    );

    app.close(handle)?;
    device.close()?;
    Ok(())
}

fn wait_for_handled(
    app: &mut AppSdk,
    device: &mut DeviceRuntime<VirtualIo>,
    handle: DeviceHandle,
) -> Result<DevicePoll, Box<dyn Error>> {
    let deadline = Instant::now() + TIMEOUT;
    loop {
        if let Some(poll) = device.poll()? {
            return Ok(poll);
        }
        app.recv(handle)?;
        if Instant::now() >= deadline {
            return Err("MQTT request timed out".into());
        }
        thread::sleep(POLL_INTERVAL);
    }
}

fn next_app_message(
    app: &mut AppSdk,
    device: &mut DeviceRuntime<VirtualIo>,
    handle: DeviceHandle,
) -> Result<AppMessage, Box<dyn Error>> {
    let deadline = Instant::now() + TIMEOUT;
    loop {
        if let Some(message) = app.recv(handle)? {
            return Ok(message);
        }
        device.poll()?;
        if Instant::now() >= deadline {
            return Err("MQTT response/event timed out".into());
        }
        thread::sleep(POLL_INTERVAL);
    }
}
