use std::error::Error;

const APP_ID: &str = "A";
const DEVICE_ID: &str = "A";
const APP_PRINCIPAL: &str = "app:A";
const DEVICE_PRINCIPAL: &str = "device:A";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PanelSettings {
    pub broker: BrokerEndpoint,
    pub app_username: String,
    pub app_password: String,
    pub device_username: String,
    pub device_password: String,
}

impl PanelSettings {
    pub fn from_env() -> Result<Self, Box<dyn Error>> {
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

    pub fn app_id(&self) -> &'static str {
        APP_ID
    }

    pub fn device_id(&self) -> &'static str {
        DEVICE_ID
    }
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
    fn broker_endpoint_parses_and_renders_mqtt_and_mqtts() {
        let mqtt = BrokerEndpoint::parse("mqtt://broker.local").unwrap();
        assert_eq!(
            mqtt,
            BrokerEndpoint {
                host: "broker.local".to_string(),
                port: 1883,
                tls: false,
            }
        );
        assert_eq!(mqtt.display_url(), "mqtt://broker.local:1883");

        let mqtts = BrokerEndpoint::parse("mqtts://broker.local:8884").unwrap();
        assert_eq!(mqtts.port, 8884);
        assert!(mqtts.tls);
        assert_eq!(mqtts.display_url(), "mqtts://broker.local:8884");
    }

    #[test]
    fn broker_endpoint_supports_bracketed_ipv6() {
        let broker = BrokerEndpoint::parse("mqtt://[::1]:1884").unwrap();
        assert_eq!(broker.host, "::1");
        assert_eq!(broker.port, 1884);
        assert_eq!(broker.display_url(), "mqtt://[::1]:1884");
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
            "mqtt://broker local:1883",
        ] {
            assert!(BrokerEndpoint::parse(value).is_err(), "{value}");
        }
    }
}
