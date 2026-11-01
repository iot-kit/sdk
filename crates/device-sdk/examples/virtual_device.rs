use std::error::Error;

use iot_app::{AppMessage, AppSdk, DeviceHandle};
use iot_common::{LoopbackBus, ReconnectPolicy, Session};
use iot_device::{DevicePoll, DeviceRuntime, VirtualIo};
use iot_proto_core::{Addr, ResponseResult};
use serde_json::{json, Value};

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
            device_addr.clone(),
            app_addr,
            Box::new(bus.transport(device_addr)),
            ReconnectPolicy::default(),
        ),
        iot_proto_classical::router(),
        VirtualIo::new(),
    );
    device.connect()?;

    run_command(
        &mut app,
        &mut device,
        handle,
        "device.jog.start",
        json!({ "axis": "x", "direction": "+", "feedrate": 1200.0 }),
    )?;
    run_command(
        &mut app,
        &mut device,
        handle,
        "device.jog.stop",
        json!({ "axis": "x" }),
    )?;
    run_command(
        &mut app,
        &mut device,
        handle,
        "device.job.download",
        json!({ "file_url": "https://oss.example/virtual-job.nc" }),
    )?;
    run_command(&mut app, &mut device, handle, "device.job.load", json!({}))?;
    run_command(&mut app, &mut device, handle, "device.job.start", json!({}))?;
    run_command(
        &mut app,
        &mut device,
        handle,
        "device.device.set_fan",
        json!({ "speed": 70 }),
    )?;
    run_command(
        &mut app,
        &mut device,
        handle,
        "device.device.get_status",
        json!({}),
    )?;

    println!(
        "final state: job_phase={} machine_state={} position=({}, {}, {}) fan={} light_on={}",
        device.behavior().job().phase,
        device.behavior().machine().state,
        device.behavior().machine().x,
        device.behavior().machine().y,
        device.behavior().machine().z,
        device.behavior().peripherals().fan_speed,
        device.behavior().peripherals().light_on,
    );

    app.close(handle)?;
    device.close()?;
    Ok(())
}

fn run_command(
    app: &mut AppSdk,
    device: &mut DeviceRuntime<VirtualIo>,
    handle: DeviceHandle,
    method: &str,
    params: Value,
) -> Result<(), Box<dyn Error>> {
    let request_id = app.send(handle, method, params)?;
    println!("app -> device: {method} request_id={request_id}");

    let handled = device
        .poll()?
        .ok_or_else(|| format!("virtual device did not receive {method}"))?;
    let expected_events = match &handled {
        DevicePoll::Handled {
            request_id: observed,
            response,
            events,
            ..
        } => {
            if *observed != request_id || !response.is_ok() {
                return Err(format!("device rejected {method}: {response:?}").into());
            }
            events.len()
        }
        other => return Err(format!("expected handled request, got {other:?}").into()),
    };

    match app
        .recv(handle)?
        .ok_or_else(|| format!("app did not receive response for {method}"))?
    {
        AppMessage::Response {
            request_id: observed,
            response,
        } if observed == request_id => match response.result {
            ResponseResult::Ok(value) => {
                println!("device -> app response: request_id={observed} ok={value}")
            }
            ResponseResult::Err(error) => {
                return Err(format!("{method} returned an error: {error:?}").into())
            }
        },
        other => return Err(format!("expected response first, got {other:?}").into()),
    }

    for _ in 0..expected_events {
        match app
            .recv(handle)?
            .ok_or_else(|| format!("app did not receive all events for {method}"))?
        {
            AppMessage::Event { method, params } => {
                println!(
                    "device -> app event: request_id={request_id} method={} params={params}",
                    method.as_str()
                );
            }
            other => return Err(format!("expected event, got {other:?}").into()),
        }
    }
    Ok(())
}
