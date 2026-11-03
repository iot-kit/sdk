//! Virtual device against a real iot-cloud broker.
//!
//! Required environment:
//! - `IOT_TEST_BROKER_URL`: `mqtt://host:port` or `mqtts://host:port`
//! - `IOT_TEST_APP_A_PASSWORD`: password for dynsec principal `app:A`
//! - `IOT_TEST_DEVICE_A_PASSWORD`: password for dynsec principal `device:A`
//!
//! Optional overrides:
//! - `IOT_TEST_APP_A_USERNAME`, default `app:A`
//! - `IOT_TEST_DEVICE_A_USERNAME`, default `device:A`
//!
//! Run with:
//! `cargo run -p iot-device --features mqtt --example virtual-device-remote`

#[path = "support/device_flow.rs"]
mod device_flow;

use std::error::Error;
use std::time::Duration;

use device_flow::run_command;
use iot_app::AppSdk;
use iot_common::{MqttConfig, MqttTransport, ReconnectPolicy, Session};
use iot_device::{DeviceRuntime, VirtualIo};
use iot_proto_core::Addr;
use serde_json::json;

const APP_ID: &str = "A";
const DEVICE_ID: &str = "A";
const APP_PRINCIPAL: &str = "app:A";
const DEVICE_PRINCIPAL: &str = "device:A";
const TIMEOUT: Duration = Duration::from_secs(15);

fn main() -> Result<(), Box<dyn Error>> {
    let settings = RemoteSettings::from_env()?;
    let app_addr = Addr::new("client", APP_ID);
    let device_addr = Addr::new("device", DEVICE_ID);

    let mut app = AppSdk::new(app_addr.clone());
    let handle = app.connect(
        device_addr.clone(),
        Box::new(MqttTransport::new(
            MqttConfig::app(APP_ID, settings.broker.host.clone(), settings.broker.port)
                .with_credentials(settings.app_username.clone(), settings.app_password.clone())
                .with_tls(settings.broker.tls),
        )),
    )?;
    let mut device = DeviceRuntime::new(
        Session::new(
            device_addr.clone(),
            app_addr,
            Box::new(MqttTransport::new(
                MqttConfig::device(
                    DEVICE_ID,
                    settings.broker.host.clone(),
                    settings.broker.port,
                )
                .with_credentials(
                    settings.device_username.clone(),
                    settings.device_password.clone(),
                )
                .with_tls(settings.broker.tls),
            )),
            ReconnectPolicy::default(),
        ),
        iot_proto_classical::router(),
        VirtualIo::new(),
    );
    device.connect()?;
    println!(
        "remote MQTT broker: {}://{}:{} (app={APP_PRINCIPAL}, device={DEVICE_PRINCIPAL})",
        if settings.broker.tls { "mqtts" } else { "mqtt" },
        settings.broker.host,
        settings.broker.port,
    );

    run_command(
        &mut app,
        &mut device,
        handle,
        "device.jog.start",
        json!({ "axis": "x", "direction": "+", "feedrate": 1200.0 }),
        TIMEOUT,
    )?;
    run_command(
        &mut app,
        &mut device,
        handle,
        "device.jog.stop",
        json!({ "axis": "x" }),
        TIMEOUT,
    )?;
    run_command(
        &mut app,
        &mut device,
        handle,
        "device.job.download",
        json!({ "file_url": "https://oss.example/remote-job.nc" }),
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

struct RemoteSettings {
    broker: BrokerEndpoint,
    app_username: String,
    app_password: String,
    device_username: String,
    device_password: String,
}

impl RemoteSettings {
    fn from_env() -> Result<Self, Box<dyn Error>> {
        let broker = BrokerEndpoint::parse(&required_env("IOT_TEST_BROKER_URL")?)?;
        let app_username = optional_env("IOT_TEST_APP_A_USERNAME", APP_PRINCIPAL);
        let device_username = optional_env("IOT_TEST_DEVICE_A_USERNAME", DEVICE_PRINCIPAL);
        require_principal("IOT_TEST_APP_A_USERNAME", &app_username, APP_PRINCIPAL)?;
        require_principal(
            "IOT_TEST_DEVICE_A_USERNAME",
            &device_username,
            DEVICE_PRINCIPAL,
        )?;

        Ok(Self {
            broker,
            app_username,
            app_password: required_env("IOT_TEST_APP_A_PASSWORD")?,
            device_username,
            device_password: required_env("IOT_TEST_DEVICE_A_PASSWORD")?,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct BrokerEndpoint {
    host: String,
    port: u16,
    tls: bool,
}

impl BrokerEndpoint {
    fn parse(value: &str) -> Result<Self, Box<dyn Error>> {
        let value = value.trim();
        let (tls, authority, default_port) = if let Some(authority) = value.strip_prefix("mqtt://")
        {
            (false, authority, 1883)
        } else if let Some(authority) = value.strip_prefix("mqtts://") {
            (true, authority, 8883)
        } else {
            return Err("IOT_TEST_BROKER_URL must start with mqtt:// or mqtts://".into());
        };
        if authority.is_empty()
            || authority.contains(['/', '?', '#', '@'])
            || authority.chars().any(char::is_whitespace)
        {
            return Err(
                "IOT_TEST_BROKER_URL must contain only scheme, host, and optional port".into(),
            );
        }

        let (host, port) = split_authority(authority, default_port)?;
        if host.is_empty() {
            return Err("IOT_TEST_BROKER_URL host must not be empty".into());
        }
        Ok(Self { host, port, tls })
    }
}

fn split_authority(authority: &str, default_port: u16) -> Result<(String, u16), Box<dyn Error>> {
    if let Some(rest) = authority.strip_prefix('[') {
        let (host, suffix) = rest
            .split_once(']')
            .ok_or("IOT_TEST_BROKER_URL has an unterminated IPv6 host")?;
        let port = if suffix.is_empty() {
            default_port
        } else {
            parse_port(
                suffix
                    .strip_prefix(':')
                    .ok_or("IOT_TEST_BROKER_URL has an invalid IPv6 authority")?,
            )?
        };
        return Ok((host.to_string(), port));
    }

    let mut parts = authority.split(':');
    let host = parts.next().unwrap_or_default();
    let port = match parts.next() {
        Some(port) => parse_port(port)?,
        None => default_port,
    };
    if parts.next().is_some() {
        return Err("IOT_TEST_BROKER_URL must wrap IPv6 hosts in brackets".into());
    }
    Ok((host.to_string(), port))
}

fn parse_port(value: &str) -> Result<u16, Box<dyn Error>> {
    match value.parse::<u16>() {
        Ok(0) | Err(_) => Err("IOT_TEST_BROKER_URL port must be between 1 and 65535".into()),
        Ok(port) => Ok(port),
    }
}

fn required_env(name: &str) -> Result<String, Box<dyn Error>> {
    match std::env::var(name) {
        Ok(value) if !value.is_empty() => Ok(value),
        _ => Err(format!("{name} is required").into()),
    }
}

fn optional_env(name: &str, default: &str) -> String {
    std::env::var(name)
        .ok()
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| default.to_string())
}

fn require_principal(name: &str, value: &str, expected: &str) -> Result<(), Box<dyn Error>> {
    if value == expected {
        Ok(())
    } else {
        Err(format!("{name} must be {expected}").into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn broker_endpoint_parses_mqtt_and_mqtts() {
        assert_eq!(
            BrokerEndpoint::parse("mqtt://broker.local").unwrap(),
            BrokerEndpoint {
                host: "broker.local".to_string(),
                port: 1883,
                tls: false,
            }
        );
        assert_eq!(
            BrokerEndpoint::parse("mqtts://broker.local:8884").unwrap(),
            BrokerEndpoint {
                host: "broker.local".to_string(),
                port: 8884,
                tls: true,
            }
        );
        assert_eq!(
            BrokerEndpoint::parse("mqtt://[::1]:1884").unwrap(),
            BrokerEndpoint {
                host: "::1".to_string(),
                port: 1884,
                tls: false,
            }
        );
    }

    #[test]
    fn broker_endpoint_rejects_ambiguous_or_unsafe_urls() {
        for value in [
            "broker.local:1883",
            "mqtt://",
            "mqtt://broker.local/path",
            "mqtt://user:password@broker.local",
            "mqtt://broker.local:0",
            "mqtt://::1:1883",
        ] {
            assert!(BrokerEndpoint::parse(value).is_err(), "{value}");
        }
    }
}
