#[path = "support/device_flow.rs"]
mod device_flow;
#[path = "support/mqtt_broker/mod.rs"]
mod mqtt_broker;

use std::error::Error;
use std::time::Duration;

use device_flow::run_command;
use iot_app::AppSdk;
use iot_common::{MqttConfig, MqttTransport, ReconnectPolicy, Session};
use iot_device::{DeviceRuntime, VirtualIo};
use iot_proto_core::Addr;
use mqtt_broker::MockMqttBroker;
use serde_json::json;

const APP_ID: &str = "maker-mqtt-example";
const DEVICE_ID: &str = "virtual-mqtt-001";
const TIMEOUT: Duration = Duration::from_secs(3);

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

    run_command(
        &mut app,
        &mut device,
        handle,
        "device.job.download",
        json!({ "file_url": "https://oss.example/mqtt-job.nc" }),
        TIMEOUT,
    )?;
    run_command(
        &mut app,
        &mut device,
        handle,
        "device.job.load",
        json!({}),
        TIMEOUT,
    )?;
    run_command(
        &mut app,
        &mut device,
        handle,
        "device.job.start",
        json!({}),
        TIMEOUT,
    )?;
    run_command(
        &mut app,
        &mut device,
        handle,
        "device.device.set_fan",
        json!({ "speed": 70 }),
        TIMEOUT,
    )?;
    run_command(
        &mut app,
        &mut device,
        handle,
        "device.device.get_status",
        json!({}),
        TIMEOUT,
    )?;

    println!(
        "final state: job_phase={} machine_state={} fan={}",
        device.behavior().job().phase,
        device.behavior().machine().state,
        device.behavior().peripherals().fan_speed,
    );

    app.close(handle)?;
    device.close()?;
    Ok(())
}
