use std::error::Error;
use std::net::SocketAddr;
use std::path::PathBuf;

const DEVICE_ID: &str = "A";
const DEVICE_PRINCIPAL: &str = "device:A";
const CAMERA_ID: &str = "camera-A";
const CAMERA_PRINCIPAL: &str = "device:camera-A";
const DEFAULT_PANEL_ADDRESS: &str = "127.0.0.1:8787";
const DEFAULT_DEVICE_NAME: &str = "Cavo Virtual Device A";

#[derive(Debug, Clone, PartialEq)]
pub struct PanelSettings {
    pub mode: PanelMode,
    pub device_name: String,
    pub panel_address: SocketAddr,
    pub time_scale: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub enum PanelMode {
    Preprovisioned {
        broker: BrokerEndpoint,
        device_username: String,
        device_password: String,
        camera_username: String,
        camera_password: String,
    },
    Onboarding {
        cloud_url: String,
        identity_path: PathBuf,
    },
}

impl PanelSettings {
    pub fn from_env() -> Result<Self, Box<dyn Error>> {
        let device_name = optional_env("IOT_PANEL_DEVICE_NAME", DEFAULT_DEVICE_NAME);
        validate_device_name(&device_name)?;
        let panel_address =
            optional_env("IOT_PANEL_ADDRESS", DEFAULT_PANEL_ADDRESS).parse::<SocketAddr>()?;
        if !panel_address.ip().is_loopback() {
            return Err("IOT_PANEL_ADDRESS must be loopback-only".into());
        }
        let time_scale = optional_env("IOT_PANEL_TIME_SCALE", "20").parse::<f64>()?;
        if !(time_scale > 0.0 && time_scale <= 1000.0) {
            return Err("IOT_PANEL_TIME_SCALE must be in (0, 1000]".into());
        }
        let mode = match std::env::var("IOT_PANEL_CLOUD_URL") {
            Ok(value) if !value.trim().is_empty() => {
                let cloud_url = validate_cloud_url(&value)?;
                let identity_path = PathBuf::from(required_env("IOT_PANEL_IDENTITY_PATH")?);
                if !identity_path.is_absolute() {
                    return Err("IOT_PANEL_IDENTITY_PATH must be absolute".into());
                }
                PanelMode::Onboarding {
                    cloud_url,
                    identity_path,
                }
            }
            _ => {
                let broker = BrokerEndpoint::parse(&required_env("IOT_TEST_BROKER_URL")?)?;
                let device_username = optional_env("IOT_TEST_DEVICE_A_USERNAME", DEVICE_PRINCIPAL);
                if device_username != DEVICE_PRINCIPAL {
                    return Err("IOT_TEST_DEVICE_A_USERNAME must be device:A".into());
                }
                let camera_username = optional_env("IOT_TEST_CAMERA_A_USERNAME", CAMERA_PRINCIPAL);
                if camera_username != CAMERA_PRINCIPAL {
                    return Err("IOT_TEST_CAMERA_A_USERNAME must be device:camera-A".into());
                }
                PanelMode::Preprovisioned {
                    broker,
                    device_username,
                    device_password: required_env("IOT_TEST_DEVICE_A_PASSWORD")?,
                    camera_username,
                    camera_password: required_env("IOT_TEST_CAMERA_A_PASSWORD")?,
                }
            }
        };
        Ok(Self {
            mode,
            device_name,
            panel_address,
            time_scale,
        })
    }
}

pub fn preprovisioned_device_id() -> &'static str {
    DEVICE_ID
}

pub fn preprovisioned_camera_id() -> &'static str {
    CAMERA_ID
}

fn validate_device_name(value: &str) -> Result<(), Box<dyn Error>> {
    if value.trim().is_empty()
        || value.chars().count() > 80
        || value.len() > 100
        || value.chars().any(char::is_control)
    {
        return Err(
            "IOT_PANEL_DEVICE_NAME must be 1-80 printable characters and at most 100 UTF-8 bytes"
                .into(),
        );
    }
    Ok(())
}

fn validate_cloud_url(value: &str) -> Result<String, Box<dyn Error>> {
    let normalized = value.trim().trim_end_matches('/');
    let (authority, plaintext) = if let Some(authority) = normalized.strip_prefix("https://") {
        (authority, false)
    } else if let Some(authority) = normalized.strip_prefix("http://") {
        (authority, true)
    } else {
        return Err("IOT_PANEL_CLOUD_URL must start with https:// or loopback http://".into());
    };
    if authority.is_empty()
        || authority.contains(['/', '?', '#', '@'])
        || authority.chars().any(char::is_whitespace)
    {
        return Err("IOT_PANEL_CLOUD_URL must contain only scheme, host, and optional port".into());
    }
    let (host, _) = split_authority(authority, if plaintext { 80 } else { 443 })?;
    if plaintext && !matches!(host.as_str(), "127.0.0.1" | "localhost" | "::1") {
        return Err("plaintext IOT_PANEL_CLOUD_URL must use a loopback host".into());
    }
    Ok(normalized.to_string())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrokerEndpoint {
    pub host: String,
    pub port: u16,
    pub tls: bool,
}

impl BrokerEndpoint {
    pub fn parse(value: &str) -> Result<Self, Box<dyn Error>> {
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

    pub fn display_url(&self) -> String {
        let scheme = if self.tls { "mqtts" } else { "mqtt" };
        if self.host.contains(':') {
            format!("{scheme}://[{}]:{}", self.host, self.port)
        } else {
            format!("{scheme}://{}:{}", self.host, self.port)
        }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn broker_endpoint_parses_and_renders_mqtt_and_mqtts() {
        let mqtt = BrokerEndpoint::parse("mqtt://broker.local").unwrap();
        assert_eq!(mqtt.display_url(), "mqtt://broker.local:1883");
        let mqtts = BrokerEndpoint::parse("mqtts://broker.local:8884").unwrap();
        assert_eq!(mqtts.display_url(), "mqtts://broker.local:8884");
    }

    #[test]
    fn broker_endpoint_rejects_unsafe_urls() {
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

    #[test]
    fn device_name_is_bounded_and_printable() {
        assert!(validate_device_name("Cavo Virtual Device A").is_ok());
        assert!(validate_device_name(" ").is_err());
        assert!(validate_device_name("line\nbreak").is_err());
        assert!(validate_device_name(&"x".repeat(81)).is_err());
        assert!(validate_device_name(&"设备".repeat(40)).is_err());
    }

    #[test]
    fn onboarding_url_requires_https_or_loopback_http() {
        assert_eq!(
            validate_cloud_url("http://127.0.0.1:8080/").unwrap(),
            "http://127.0.0.1:8080"
        );
        assert!(validate_cloud_url("http://cloud.example").is_err());
        assert!(validate_cloud_url("https://cloud.example/path").is_err());
        assert!(validate_cloud_url("https://user@cloud.example").is_err());
    }
}
