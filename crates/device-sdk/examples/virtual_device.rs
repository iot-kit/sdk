use std::error::Error;

use iot_app::{AppMessage, AppSdk};
use iot_common::{LoopbackBus, ReconnectPolicy, Session};
use iot_device::{DeviceRuntime, VirtualIo};
use iot_proto_core::{Addr, ResponseResult};
use serde_json::json;

fn main() -> Result<(), Box<dyn Error>> {
    let bus = LoopbackBus::new();
    let app_addr = Addr::new("client", "app-example");
    let device_addr = Addr::new("device", "virtual-001");

    let mut app = AppSdk::new(app_addr.clone());
    let handle = app.connect(
        device_addr.clone(),
        Box::new(bus.transport(app_addr.clone())),
    )?;

    let mut device = DeviceRuntime::new(
        Session::new(
            device_addr,
            app_addr,
            Box::new(bus.transport(Addr::new("device", "virtual-001"))),
            ReconnectPolicy::default(),
        ),
        iot_proto_classical::router(),
        VirtualIo::new(),
    );
    device.connect()?;

    let request_id = app.send(
        handle,
        "device.jog.start",
        json!({
            "axis": "x",
            "direction": "pos",
            "feedrate": 1200.0
        }),
    )?;
    println!("app -> device: device.jog.start request_id={request_id}");

    let handled = device
        .poll()?
        .ok_or("virtual device did not receive the jog request")?;
    println!("device handled: {handled:?}");

    let response = app
        .recv(handle)?
        .ok_or("app did not receive the jog response")?;
    match response {
        AppMessage::Response {
            request_id: got,
            response,
        } => match response.result {
            ResponseResult::Ok(value) => {
                println!("device -> app response: request_id={got} ok={value}");
            }
            ResponseResult::Err(error) => {
                return Err(format!("jog was rejected: {error:?}").into());
            }
        },
        other => return Err(format!("expected jog response, got {other:?}").into()),
    }

    let event = app
        .recv(handle)?
        .ok_or("app did not receive the state event")?;
    match event {
        AppMessage::Event { method, params } => {
            println!(
                "device -> app event: method={} params={params}",
                method.as_str()
            );
        }
        other => return Err(format!("expected state event, got {other:?}").into()),
    }

    let machine = device.behavior().machine();
    println!(
        "virtual machine: state={} position=({}, {}, {})",
        machine.state, machine.x, machine.y, machine.z
    );
    Ok(())
}
