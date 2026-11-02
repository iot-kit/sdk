use std::error::Error;
use std::thread;
use std::time::{Duration, Instant};

use iot_app::{AppMessage, AppSdk, DeviceHandle};
use iot_device::{DevicePoll, DeviceRuntime, VirtualIo};
use iot_proto_core::ResponseResult;
use serde_json::Value;

const POLL_INTERVAL: Duration = Duration::from_millis(10);

pub fn run_command(
    app: &mut AppSdk,
    device: &mut DeviceRuntime<VirtualIo>,
    handle: DeviceHandle,
    method: &str,
    params: Value,
    timeout: Duration,
) -> Result<(), Box<dyn Error>> {
    let request_id = app.send(handle, method, params)?;
    println!("app -> MQTT -> device: {method} request_id={request_id}");

    let handled = wait_for_handled(app, device, handle, timeout)?;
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

    match next_app_message(app, device, handle, timeout)? {
        AppMessage::Response {
            request_id: observed,
            response,
        } if observed == request_id => match response.result {
            ResponseResult::Ok(value) => {
                println!("device -> MQTT -> app response: request_id={observed} ok={value}")
            }
            ResponseResult::Err(error) => {
                return Err(format!("{method} returned an error: {error:?}").into())
            }
        },
        other => return Err(format!("expected response first, got {other:?}").into()),
    }

    for _ in 0..expected_events {
        match next_app_message(app, device, handle, timeout)? {
            AppMessage::Event { method, params } => {
                println!(
                    "device -> MQTT -> app event: request_id={request_id} method={} params={params}",
                    method.as_str()
                );
            }
            other => return Err(format!("expected event, got {other:?}").into()),
        }
    }
    Ok(())
}

fn wait_for_handled(
    app: &mut AppSdk,
    device: &mut DeviceRuntime<VirtualIo>,
    handle: DeviceHandle,
    timeout: Duration,
) -> Result<DevicePoll, Box<dyn Error>> {
    let deadline = Instant::now() + timeout;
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
    timeout: Duration,
) -> Result<AppMessage, Box<dyn Error>> {
    let deadline = Instant::now() + timeout;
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
