use alloc::string::String;
use core::fmt;
use std::time::{Duration, Instant};

use iot_proto_core::{Addr, Frame};
use rumqttc::{
    Client, ConnectReturnCode, Connection, ConnectionError, Event, Incoming, MqttOptions, Publish,
    QoS, RecvTimeoutError, SubscribeReasonCode,
};

use crate::error::{TransportError, TransportErrorKind};
use crate::topic::{
    app_recv_topic, app_send_topic, device_down_topic, device_up_topic, validate_id, QOS, RETAINED,
};
use crate::transport::Transport;
use crate::MAX_MESSAGE_BYTES;

const DEFAULT_CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const KEEP_ALIVE: Duration = Duration::from_secs(30);
const RECV_POLL_TIMEOUT: Duration = Duration::from_millis(1);
const REQUEST_CAPACITY: usize = 16;
const MQTT_PACKET_HEADROOM: usize = 1024;
const MQTT_PACKET_LIMIT: usize = MAX_MESSAGE_BYTES + MQTT_PACKET_HEADROOM;
const MQTT_QOS: QoS = QoS::AtLeastOnce;
const _: () = assert!(QOS == 1);
const _: () = assert!(MQTT_PACKET_LIMIT > MAX_MESSAGE_BYTES);
const _: () = assert!(MQTT_PACKET_LIMIT - MAX_MESSAGE_BYTES >= MQTT_PACKET_HEADROOM);

/// The cloud identity assumed by this MQTT connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MqttRole {
    App,
    Device,
}

impl MqttRole {
    fn local_addr(self, id: &str) -> Addr {
        match self {
            Self::App => Addr::new("client", id),
            Self::Device => Addr::new("device", id),
        }
    }

    fn client_id(self, id: &str) -> String {
        match self {
            Self::App => alloc::format!("app-{id}"),
            Self::Device => alloc::format!("device-{id}"),
        }
    }

    fn publish_topic(self, id: &str) -> String {
        match self {
            Self::App => app_send_topic(id),
            Self::Device => device_up_topic(id),
        }
    }

    fn subscribe_topic(self, id: &str) -> String {
        match self {
            Self::App => app_recv_topic(id),
            Self::Device => device_down_topic(id),
        }
    }

    fn principal(self, id: &str) -> String {
        match self {
            Self::App => crate::topic::app_principal(id),
            Self::Device => crate::topic::device_principal(id),
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
struct Credentials {
    username: String,
    password: String,
}

/// MQTT endpoint configuration for one app or device identity.
///
/// The identity determines the frozen topics and principal. Credentials are
/// intentionally redacted from `Debug`.
#[derive(Clone, PartialEq, Eq)]
pub struct MqttConfig {
    role: MqttRole,
    id: String,
    host: String,
    port: u16,
    credentials: Option<Credentials>,
    tls: bool,
    connect_timeout: Duration,
}

impl fmt::Debug for MqttConfig {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("MqttConfig")
            .field("role", &self.role)
            .field("id", &self.id)
            .field("host", &self.host)
            .field("port", &self.port)
            .field(
                "credentials",
                &self.credentials.as_ref().map(|_| "<redacted>"),
            )
            .field("tls", &self.tls)
            .field("connect_timeout", &self.connect_timeout)
            .finish()
    }
}

impl MqttConfig {
    pub fn app(app_id: impl Into<String>, host: impl Into<String>, port: u16) -> Self {
        Self::new(MqttRole::App, app_id.into(), host.into(), port)
    }

    pub fn device(device_id: impl Into<String>, host: impl Into<String>, port: u16) -> Self {
        Self::new(MqttRole::Device, device_id.into(), host.into(), port)
    }

    pub fn with_credentials(
        mut self,
        username: impl Into<String>,
        password: impl Into<String>,
    ) -> Self {
        self.credentials = Some(Credentials {
            username: username.into(),
            password: password.into(),
        });
        self
    }

    pub fn with_password(self, password: impl Into<String>) -> Self {
        let username = self.principal();
        self.with_credentials(username, password)
    }

    pub fn with_tls(mut self, enabled: bool) -> Self {
        self.tls = enabled;
        self
    }

    pub fn with_connect_timeout(mut self, timeout: Duration) -> Self {
        self.connect_timeout = timeout.max(Duration::from_millis(1));
        self
    }

    pub fn role(&self) -> MqttRole {
        self.role
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn local_addr(&self) -> Addr {
        self.role.local_addr(&self.id)
    }

    pub fn publish_topic(&self) -> String {
        self.role.publish_topic(&self.id)
    }

    pub fn subscribe_topic(&self) -> String {
        self.role.subscribe_topic(&self.id)
    }

    pub fn principal(&self) -> String {
        self.role.principal(&self.id)
    }

    fn new(role: MqttRole, id: String, host: String, port: u16) -> Self {
        Self {
            role,
            id,
            host,
            port,
            credentials: None,
            tls: false,
            connect_timeout: DEFAULT_CONNECT_TIMEOUT,
        }
    }

    fn validate(&self) -> Result<(), TransportError> {
        validate_id(&self.id)
            .map_err(|error| invalid_config(alloc::format!("invalid MQTT id: {error:?}")))?;
        if self.host.trim().is_empty() {
            return Err(invalid_config("MQTT host must not be empty"));
        }
        if self.port == 0 {
            return Err(invalid_config("MQTT port must not be zero"));
        }
        if let Some(credentials) = &self.credentials {
            if credentials.username != self.principal() {
                return Err(invalid_config(
                    "MQTT username must match the configured app/device principal",
                ));
            }
        }
        Ok(())
    }

    fn options(&self) -> Result<MqttOptions, TransportError> {
        self.validate()?;
        let mut options = MqttOptions::new(self.role.client_id(&self.id), &self.host, self.port);
        options
            .set_clean_session(true)
            .set_keep_alive(KEEP_ALIVE)
            .set_max_packet_size(MQTT_PACKET_LIMIT, MQTT_PACKET_LIMIT);
        if let Some(credentials) = &self.credentials {
            options.set_credentials(&credentials.username, &credentials.password);
        }
        if self.tls {
            options.set_transport(rumqttc::Transport::tls_with_default_config());
        }
        Ok(options)
    }
}

/// Synchronous MQTT transport for the std Linux runtime.
///
/// It moves opaque Frame JSON through the frozen cloud topics. Payload semantic
/// decoding remains exclusively in `Session`.
pub struct MqttTransport {
    config: MqttConfig,
    client: Option<Client>,
    connection: Option<Connection>,
    connected: bool,
}

impl MqttTransport {
    pub fn new(config: MqttConfig) -> Self {
        Self {
            config,
            client: None,
            connection: None,
            connected: false,
        }
    }

    pub fn config(&self) -> &MqttConfig {
        &self.config
    }

    pub fn is_connected(&self) -> bool {
        self.connected
    }

    fn ensure_source(&self, frame: &Frame) -> Result<(), TransportError> {
        if frame.source != self.config.local_addr() {
            return Err(TransportError::new(
                TransportErrorKind::Send,
                "MQTT frame source does not match the configured cloud identity",
            ));
        }
        Ok(())
    }

    fn wait_for_connack(
        connection: &mut Connection,
        timeout: Duration,
    ) -> Result<(), TransportError> {
        let deadline = Instant::now() + timeout;
        loop {
            let event = recv_before(connection, deadline, TransportErrorKind::Connect)?;
            if let Event::Incoming(Incoming::ConnAck(ack)) = event {
                if ack.code == ConnectReturnCode::Success {
                    return Ok(());
                }
                return Err(TransportError::new(
                    TransportErrorKind::Connect,
                    alloc::format!("MQTT broker rejected connection: {:?}", ack.code),
                ));
            }
        }
    }

    fn wait_for_suback(
        connection: &mut Connection,
        timeout: Duration,
    ) -> Result<(), TransportError> {
        let deadline = Instant::now() + timeout;
        loop {
            let event = recv_before(connection, deadline, TransportErrorKind::Connect)?;
            if let Event::Incoming(Incoming::SubAck(ack)) = event {
                if ack.return_codes.contains(&SubscribeReasonCode::Failure) {
                    return Err(TransportError::new(
                        TransportErrorKind::Connect,
                        "MQTT broker rejected the receive topic subscription",
                    ));
                }
                return Ok(());
            }
        }
    }

    fn mark_disconnected(&mut self) {
        self.connected = false;
        self.client = None;
        self.connection = None;
    }

    fn reset(&mut self) {
        if let Some(client) = self.client.take() {
            let _ = client.disconnect();
        }
        self.connection = None;
        self.connected = false;
    }
}

impl Transport for MqttTransport {
    fn connect(&mut self) -> Result<(), TransportError> {
        if self.connected {
            return Ok(());
        }
        self.reset();

        let options = self.config.options()?;
        let subscribe_topic = self.config.subscribe_topic();
        let (client, mut connection) = Client::new(options, REQUEST_CAPACITY);
        Self::wait_for_connack(&mut connection, self.config.connect_timeout)?;
        client
            .subscribe(subscribe_topic, MQTT_QOS)
            .map_err(|error| {
                TransportError::new(
                    TransportErrorKind::Connect,
                    alloc::format!("MQTT subscribe request failed: {error}"),
                )
            })?;
        Self::wait_for_suback(&mut connection, self.config.connect_timeout)?;

        self.client = Some(client);
        self.connection = Some(connection);
        self.connected = true;
        Ok(())
    }

    fn send_frame(&mut self, frame: Frame) -> Result<(), TransportError> {
        if !self.connected {
            return Err(TransportError::new(
                TransportErrorKind::Unavailable,
                "MQTT transport is not connected",
            ));
        }
        self.ensure_source(&frame)?;
        let encoded = frame
            .encode()
            .map_err(|error| TransportError::new(TransportErrorKind::FrameEncode, error.message))?;
        if encoded.len() > MAX_MESSAGE_BYTES {
            return Err(TransportError::new(
                TransportErrorKind::PayloadTooLarge,
                alloc::format!(
                    "encoded frame is {} bytes; maximum is {}",
                    encoded.len(),
                    MAX_MESSAGE_BYTES
                ),
            ));
        }

        let client = self.client.as_ref().ok_or_else(|| {
            TransportError::new(
                TransportErrorKind::Unavailable,
                "MQTT transport has no active client",
            )
        })?;
        client
            .publish(
                self.config.publish_topic(),
                MQTT_QOS,
                RETAINED,
                encoded.into_bytes(),
            )
            .map_err(|error| {
                TransportError::new(
                    TransportErrorKind::Send,
                    alloc::format!("MQTT publish failed: {error}"),
                )
            })
    }

    fn try_recv_frame(&mut self) -> Result<Option<Frame>, TransportError> {
        if !self.connected {
            return Err(TransportError::new(
                TransportErrorKind::Unavailable,
                "MQTT transport is not connected",
            ));
        }
        let connection = self.connection.as_mut().ok_or_else(|| {
            TransportError::new(
                TransportErrorKind::Unavailable,
                "MQTT transport has no active connection",
            )
        })?;
        let subscribe_topic = self.config.subscribe_topic();

        loop {
            // rumqttc's synchronous event loop needs a bounded wait to drive
            // socket readiness; `try_recv` can strand readable bytes on some
            // runtimes after handshake events have already been consumed.
            match connection.recv_timeout(RECV_POLL_TIMEOUT) {
                Ok(Ok(Event::Incoming(Incoming::Publish(publish)))) => {
                    if publish.topic != subscribe_topic {
                        continue;
                    }
                    return decode_publish(&publish).map(Some);
                }
                Ok(Ok(_)) => continue,
                Ok(Err(error)) => {
                    let message = alloc::format!("MQTT connection failed: {error}");
                    self.mark_disconnected();
                    return Err(TransportError::new(
                        TransportErrorKind::Disconnected,
                        message,
                    ));
                }
                Err(RecvTimeoutError::Timeout) => return Ok(None),
                Err(RecvTimeoutError::Disconnected) => {
                    self.mark_disconnected();
                    return Err(TransportError::new(
                        TransportErrorKind::Disconnected,
                        "MQTT connection stopped",
                    ));
                }
            }
        }
    }

    fn close(&mut self) -> Result<(), TransportError> {
        let Some(client) = self.client.take() else {
            self.connection = None;
            self.connected = false;
            return Ok(());
        };
        let result = client.disconnect().map_err(|error| {
            TransportError::new(
                TransportErrorKind::Close,
                alloc::format!("MQTT disconnect request failed: {error}"),
            )
        });
        self.connection = None;
        self.connected = false;
        result
    }
}

fn recv_before(
    connection: &mut Connection,
    deadline: Instant,
    timeout_kind: TransportErrorKind,
) -> Result<Event, TransportError> {
    let remaining = deadline.saturating_duration_since(Instant::now());
    if remaining.is_zero() {
        return Err(TransportError::new(
            timeout_kind,
            "MQTT handshake timed out",
        ));
    }
    match connection.recv_timeout(remaining) {
        Ok(Ok(event)) => Ok(event),
        Ok(Err(error)) => Err(map_connection_error(error, timeout_kind)),
        Err(RecvTimeoutError::Timeout) => Err(TransportError::new(
            timeout_kind,
            "MQTT handshake timed out",
        )),
        Err(RecvTimeoutError::Disconnected) => Err(TransportError::new(
            timeout_kind,
            "MQTT client disconnected during handshake",
        )),
    }
}

fn map_connection_error(error: ConnectionError, kind: TransportErrorKind) -> TransportError {
    TransportError::new(kind, alloc::format!("MQTT connection failed: {error}"))
}

fn decode_publish(publish: &Publish) -> Result<Frame, TransportError> {
    let text = core::str::from_utf8(&publish.payload).map_err(|error| {
        TransportError::new(
            TransportErrorKind::FrameDecode,
            alloc::format!("MQTT frame payload is not UTF-8: {error}"),
        )
    })?;
    Frame::decode(text)
        .map_err(|error| TransportError::new(TransportErrorKind::FrameDecode, error.message))
}

fn invalid_config(message: impl Into<String>) -> TransportError {
    TransportError::new(TransportErrorKind::InvalidConfig, message)
}

#[cfg(test)]
mod tests {
    use super::*;
    use iot_proto_core::Kind;
    use serde_json::json;

    #[test]
    fn app_and_device_topics_are_role_exclusive() {
        let app = MqttConfig::app("maker-1", "broker.local", 1883);
        assert_eq!(app.local_addr(), Addr::new("client", "maker-1"));
        assert_eq!(app.publish_topic(), "app/maker-1/send");
        assert_eq!(app.subscribe_topic(), "app/maker-1/recv");
        assert_eq!(app.principal(), "app:maker-1");

        let device = MqttConfig::device("laser-1", "broker.local", 1883);
        assert_eq!(device.local_addr(), Addr::new("device", "laser-1"));
        assert_eq!(device.publish_topic(), "iot/laser-1/up");
        assert_eq!(device.subscribe_topic(), "iot/laser-1/down");
        assert_eq!(device.principal(), "device:laser-1");
    }

    #[test]
    fn debug_redacts_credentials() {
        let config = MqttConfig::device("laser-1", "broker.local", 1883)
            .with_credentials("device:laser-1", "top-secret");
        let debug = alloc::format!("{config:?}");
        assert!(debug.contains("<redacted>"));
        assert!(!debug.contains("top-secret"));
        assert!(!debug.contains("device:laser-1"));
    }

    #[test]
    fn password_helper_uses_the_contract_principal() {
        let config = MqttConfig::app("maker-1", "broker.local", 1883).with_password("not-printed");
        assert!(config.validate().is_ok());
        assert_eq!(
            config
                .credentials
                .as_ref()
                .map(|value| value.username.as_str()),
            Some("app:maker-1")
        );
    }

    #[test]
    fn credentials_must_match_the_contract_principal() {
        let config = MqttConfig::app("maker-1", "broker.local", 1883)
            .with_credentials("device:maker-1", "secret-value");
        let error = config.options().unwrap_err();
        assert_eq!(error.kind, TransportErrorKind::InvalidConfig);
        assert!(!error.message.contains("secret-value"));
    }

    #[test]
    fn source_must_match_configured_identity() {
        let local = Addr::new("device", "laser-1");
        let transport = MqttTransport::new(MqttConfig::device("laser-1", "broker.local", 1883));
        let valid = Frame::event(
            local,
            Addr::new("client", "maker-1"),
            json!({ "method": "device.state.report" }),
        );
        assert!(transport.ensure_source(&valid).is_ok());

        let invalid = Frame::event(
            Addr::new("device", "other"),
            Addr::new("client", "maker-1"),
            json!({}),
        );
        let error = transport.ensure_source(&invalid).unwrap_err();
        assert_eq!(error.kind, TransportErrorKind::Send);
    }

    #[test]
    fn decode_keeps_payload_opaque() {
        let frame = Frame::event(
            Addr::new("device", "laser-1"),
            Addr::new("client", "maker-1"),
            json!({ "unexpected": [1, 2, { "nested": true }] }),
        );
        let encoded = frame.encode().unwrap();
        let publish = Publish::new("iot/laser-1/down", QoS::AtLeastOnce, encoded.into_bytes());
        let decoded = decode_publish(&publish).unwrap();
        assert_eq!(decoded.kind, Kind::Event);
        assert_eq!(decoded.payload, frame.payload);
    }

    #[test]
    fn invalid_config_is_reported_without_credentials() {
        let config =
            MqttConfig::app("", "broker.local", 1883).with_credentials("user", "secret-value");
        let error = config.options().unwrap_err();
        assert_eq!(error.kind, TransportErrorKind::InvalidConfig);
        assert!(!error.message.contains("secret-value"));
    }
}
