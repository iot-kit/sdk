use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use super::diagnostics::{self, Record};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::Value;

const IDENTITY_VERSION: u8 = 1;
const HTTP_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_RESPONSE_BYTES: u64 = 128 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BrokerAccess {
    pub endpoint: String,
    pub username: String,
    pub publish_topic: String,
    pub subscribe_topic: String,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClaimCode {
    pub token: String,
    pub pin: String,
    pub expires_at: String,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredRegistration {
    broker: BrokerAccess,
    claim: Option<ClaimCode>,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeviceIdentity {
    version: u8,
    pub device_id: String,
    pub device_name: String,
    device_secret: String,
    registration: Option<StoredRegistration>,
}

impl DeviceIdentity {
    pub(crate) fn mqtt_password(&self) -> &str {
        &self.device_secret
    }
}

impl fmt::Debug for DeviceIdentity {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("DeviceIdentity")
            .field("version", &self.version)
            .field("device_id", &self.device_id)
            .field("device_name", &self.device_name)
            .field("device_secret", &"[REDACTED]")
            .field("registered", &self.registration.is_some())
            .finish()
    }
}

#[derive(Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
struct RegisterResult {
    device_id: String,
    device_name: String,
    provisioning_state: String,
    broker: BrokerAccess,
    claim: ClaimCode,
}

#[derive(Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeviceSession {
    pub device_id: String,
    pub session_id: String,
    pub session_token: String,
    pub session_epoch: i64,
    pub expires_at: String,
    pub claim_state: String,
    pub claim_expires_at: Option<String>,
}

impl fmt::Debug for DeviceSession {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("DeviceSession")
            .field("device_id", &self.device_id)
            .field("session_id", &self.session_id)
            .field("session_token", &"[REDACTED]")
            .field("session_epoch", &self.session_epoch)
            .field("expires_at", &self.expires_at)
            .field("claim_state", &self.claim_state)
            .field("claim_expires_at", &self.claim_expires_at)
            .finish()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PresenceResult {
    pub accepted: bool,
    pub session_epoch: i64,
    pub seq: i64,
    pub last_seen: String,
    pub claim_state: String,
    pub claim_expires_at: Option<String>,
}

#[derive(Clone)]
pub struct OnboardedDevice {
    pub identity: DeviceIdentity,
    pub broker: BrokerAccess,
    pub claim: Option<ClaimCode>,
    pub claim_state: String,
    pub cloud_origin: String,
    pub session: DeviceSession,
}

pub struct RuntimeOnboarding {
    client: OnboardingClient,
    identity_path: PathBuf,
    identity: DeviceIdentity,
    boot_id: String,
}

#[derive(Debug, Clone)]
pub struct OnboardingClient {
    base_url: String,
    agent: ureq::Agent,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OnboardingError {
    Api { status: u16, code: String },
    Message(String),
}

impl OnboardingError {
    pub fn is_unauthenticated(&self) -> bool {
        matches!(self, Self::Api { status: 401, .. })
    }

    fn is_forbidden(&self) -> bool {
        matches!(self, Self::Api { status: 403, .. })
    }
}

impl fmt::Display for OnboardingError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Api { status, code } => {
                write!(formatter, "onboarding API returned HTTP {status} ({code})")
            }
            Self::Message(message) => formatter.write_str(message),
        }
    }
}

impl std::error::Error for OnboardingError {}

impl OnboardingClient {
    pub fn new(base_url: String) -> Self {
        let config = ureq::Agent::config_builder()
            .timeout_global(Some(HTTP_TIMEOUT))
            .http_status_as_error(false)
            .build();
        Self {
            base_url,
            agent: config.into(),
        }
    }

    pub fn cloud_origin(&self) -> &str {
        &self.base_url
    }

    pub fn open_session(
        &self,
        identity: &DeviceIdentity,
        boot_id: &str,
    ) -> Result<DeviceSession, OnboardingError> {
        let result: DeviceSession = self.post(
            "/v1/device-sessions",
            &serde_json::json!({
                "device_id": identity.device_id,
                "device_secret": identity.device_secret,
                "boot_id": boot_id,
            }),
        )?;
        if result.device_id != identity.device_id
            || result.session_id.trim().is_empty()
            || result.session_token.trim().is_empty()
            || result.session_epoch <= 0
            || result.expires_at.trim().is_empty()
            || !valid_claim_status(&result.claim_state, result.claim_expires_at.as_deref())
        {
            return Err(OnboardingError::Message(
                "onboarding API returned an invalid device session".to_string(),
            ));
        }
        Ok(result)
    }

    pub fn report_presence(
        &self,
        identity: &DeviceIdentity,
        session: &DeviceSession,
        boot_id: &str,
        seq: i64,
        state: &Value,
    ) -> Result<PresenceResult, OnboardingError> {
        if seq <= 0 || !state.is_object() {
            return Err(OnboardingError::Message(
                "presence requires a positive sequence and object state".to_string(),
            ));
        }
        let result: PresenceResult = self.post(
            "/v1/device-presence",
            &serde_json::json!({
                "device_id": identity.device_id,
                "session_id": session.session_id,
                "session_token": session.session_token,
                "boot_id": boot_id,
                "seq": seq,
                "state": state,
            }),
        )?;
        if !result.accepted
            || result.session_epoch != session.session_epoch
            || result.seq != seq
            || !valid_claim_status(&result.claim_state, result.claim_expires_at.as_deref())
        {
            return Err(OnboardingError::Message(
                "onboarding API returned an inconsistent presence acknowledgement".to_string(),
            ));
        }
        Ok(result)
    }

    fn register(&self, identity: &DeviceIdentity) -> Result<RegisterResult, OnboardingError> {
        self.post(
            "/v1/device-registrations",
            &serde_json::json!({
                "device_id": identity.device_id,
                "device_name": identity.device_name,
                "device_secret": identity.device_secret,
            }),
        )
    }

    fn post<T: DeserializeOwned>(&self, path: &str, body: &Value) -> Result<T, OnboardingError> {
        let request_id = diagnostics::next_request_id();
        let started = Instant::now();
        let mut status = None;
        let operation = match path {
            "/v1/device-registrations" => "registration",
            "/v1/device-sessions" => "session",
            "/v1/device-presence" => "presence",
            _ => "unknown",
        };
        Record {
            event: "cloud_request_start",
            request_id: Some(request_id),
            operation: Some(operation),
            seq: body.get("seq").and_then(Value::as_i64),
            ..Default::default()
        }
        .emit();
        let result = self.post_inner(path, body, &mut status);
        let code = match &result {
            Err(OnboardingError::Api { code, .. }) => Some(diagnostics::safe_code(code)),
            Err(_) if status.is_some() => Some("invalid_response"),
            Err(OnboardingError::Message(message)) if message.contains("timed out") => {
                Some("timeout")
            }
            Err(_) => Some("transport_or_encoding_error"),
            Ok(_) => None,
        };
        Record {
            event: "cloud_request_end",
            request_id: Some(request_id),
            operation: Some(operation),
            status,
            seq: body.get("seq").and_then(Value::as_i64),
            code,
            elapsed_ms: Some(started.elapsed().as_millis()),
            state: Some(if result.is_ok() { "ok" } else { "failed" }),
            ..Default::default()
        }
        .emit();
        result
    }

    fn post_inner<T: DeserializeOwned>(
        &self,
        path: &str,
        body: &Value,
        observed_status: &mut Option<u16>,
    ) -> Result<T, OnboardingError> {
        let url = format!("{}{}", self.base_url, path);
        let encoded = serde_json::to_vec(body).map_err(|_| {
            OnboardingError::Message("cannot encode onboarding API request".to_string())
        })?;
        let mut response = self
            .agent
            .post(&url)
            .header("Content-Type", "application/json")
            .send(&encoded)
            .map_err(|error| match error {
                ureq::Error::Timeout(_) => {
                    OnboardingError::Message("onboarding API request timed out".to_string())
                }
                _ => OnboardingError::Message("onboarding API transport failed".to_string()),
            })?;
        let status = response.status().as_u16();
        *observed_status = Some(status);
        if !(200..300).contains(&status) {
            #[derive(Deserialize)]
            struct ApiError {
                code: String,
            }
            let code = response
                .body_mut()
                .with_config()
                .limit(MAX_RESPONSE_BYTES)
                .read_to_vec()
                .ok()
                .and_then(|bytes| serde_json::from_slice::<ApiError>(&bytes).ok())
                .map(|error| diagnostics::safe_code(&error.code).to_string())
                .unwrap_or_else(|| "invalid_error_response".to_string());
            return Err(OnboardingError::Api { status, code });
        }
        let bytes = response
            .body_mut()
            .with_config()
            .limit(MAX_RESPONSE_BYTES)
            .read_to_vec()
            .map_err(|_| {
                OnboardingError::Message("onboarding API returned invalid JSON".to_string())
            })?;
        serde_json::from_slice(&bytes).map_err(|_| {
            OnboardingError::Message("onboarding API returned invalid JSON".to_string())
        })
    }
}

impl RuntimeOnboarding {
    pub fn new(
        base_url: String,
        identity_path: PathBuf,
        requested_name: &str,
        boot_id: String,
    ) -> Result<Self, OnboardingError> {
        let identity = DeviceIdentity::load_or_create(&identity_path, requested_name)?;
        Ok(Self {
            client: OnboardingClient::new(base_url),
            identity_path,
            identity,
            boot_id,
        })
    }

    pub fn device_id(&self) -> &str {
        &self.identity.device_id
    }

    pub fn device_name(&self) -> &str {
        &self.identity.device_name
    }

    pub fn identity(&self) -> &DeviceIdentity {
        &self.identity
    }

    pub fn resume(&mut self) -> Result<Option<OnboardedDevice>, OnboardingError> {
        let Some(registration) = self.identity.registration.as_ref() else {
            return Ok(None);
        };
        validate_broker(&self.identity.device_id, &registration.broker)?;
        let broker = registration.broker.clone();
        let session = self.client.open_session(&self.identity, &self.boot_id)?;
        let claim_state = session.claim_state.clone();
        let claim = self.apply_claim_state(&claim_state, session.claim_expires_at.as_deref())?;
        Ok(Some(OnboardedDevice {
            identity: self.identity.clone(),
            broker,
            claim,
            claim_state,
            cloud_origin: self.client.cloud_origin().to_string(),
            session,
        }))
    }

    pub fn register(&mut self) -> Result<OnboardedDevice, OnboardingError> {
        let broker = match self.client.register(&self.identity) {
            Ok(result) => {
                validate_registration(&self.identity, &result)?;
                self.identity.registration = Some(StoredRegistration {
                    broker: result.broker.clone(),
                    claim: Some(result.claim.clone()),
                });
                self.identity.save(&self.identity_path)?;
                result.broker
            }
            Err(error) if error.is_forbidden() => {
                let registration = self.identity.registration.as_ref().ok_or_else(|| {
                    OnboardingError::Message(
                        "cloud reports an existing owner but no local broker registration is stored"
                            .to_string(),
                    )
                })?;
                registration.broker.clone()
            }
            Err(error) => return Err(error),
        };
        validate_broker(&self.identity.device_id, &broker)?;
        let session = self.client.open_session(&self.identity, &self.boot_id)?;
        let claim_state = session.claim_state.clone();
        let claim = self.apply_claim_state(&claim_state, session.claim_expires_at.as_deref())?;
        Ok(OnboardedDevice {
            identity: self.identity.clone(),
            broker,
            claim,
            claim_state,
            cloud_origin: self.client.cloud_origin().to_string(),
            session,
        })
    }

    pub fn apply_claim_state(
        &mut self,
        claim_state: &str,
        claim_expires_at: Option<&str>,
    ) -> Result<Option<ClaimCode>, OnboardingError> {
        if !valid_claim_status(claim_state, claim_expires_at) {
            return Err(OnboardingError::Message(
                "onboarding API returned an invalid claim state".to_string(),
            ));
        }
        self.identity.registration.as_ref().ok_or_else(|| {
            OnboardingError::Message("device has no stored registration".to_string())
        })?;
        let mut updated = self.identity.clone();
        let registration = updated.registration.as_mut().unwrap();
        match (claim_state, claim_expires_at, registration.claim.as_mut()) {
            ("unclaimed", Some(expires_at), Some(claim)) => {
                claim.expires_at = expires_at.to_string();
            }
            ("unclaimed", Some(_), None) => {}
            ("unclaimed", None, _) | ("pending" | "ready", None, _) => {
                registration.claim = None;
            }
            _ => unreachable!("claim status was validated before applying it"),
        }
        if updated != self.identity {
            updated.save(&self.identity_path)?;
            self.identity = updated;
        }
        Ok(self
            .identity
            .registration
            .as_ref()
            .and_then(|registration| registration.claim.clone()))
    }

    pub fn client(&self) -> OnboardingClient {
        self.client.clone()
    }

    pub fn boot_id(&self) -> &str {
        &self.boot_id
    }
}

impl DeviceIdentity {
    fn load_or_create(path: &Path, requested_name: &str) -> Result<Self, OnboardingError> {
        match fs::symlink_metadata(path) {
            Ok(metadata) => {
                if metadata.file_type().is_symlink() || !metadata.is_file() {
                    return Err(OnboardingError::Message(
                        "device identity path must be a regular file".to_string(),
                    ));
                }
                ensure_private_permissions(&metadata)?;
                let mut bytes = Vec::new();
                File::open(path)
                    .and_then(|mut file| file.read_to_end(&mut bytes))
                    .map_err(|_| {
                        OnboardingError::Message("cannot read the device identity file".to_string())
                    })?;
                let mut identity: Self = serde_json::from_slice(&bytes).map_err(|_| {
                    OnboardingError::Message(
                        "device identity file contains invalid JSON".to_string(),
                    )
                })?;
                identity.validate()?;
                // Only unregistered legacy identities can change wire encoding safely.
                // Registered credentials remain byte-for-byte unchanged for MQTT/session auth.
                if identity.registration.is_none() && legacy_hex_secret(&identity.device_secret) {
                    let secret_bytes: Vec<u8> = identity
                        .device_secret
                        .as_bytes()
                        .as_chunks::<2>()
                        .0
                        .iter()
                        .map(|pair| {
                            u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap()
                        })
                        .collect();
                    identity.device_secret = URL_SAFE_NO_PAD.encode(secret_bytes);
                    identity.save(path)?;
                }
                Ok(identity)
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                let identity = Self::generate(requested_name)?;
                identity.save_new(path)?;
                Ok(identity)
            }
            Err(_) => Err(OnboardingError::Message(
                "cannot inspect the device identity path".to_string(),
            )),
        }
    }

    fn generate(device_name: &str) -> Result<Self, OnboardingError> {
        let mut id_bytes = [0_u8; 16];
        let mut secret_bytes = [0_u8; 32];
        getrandom::fill(&mut id_bytes).map_err(|_| {
            OnboardingError::Message("secure random identity generation failed".to_string())
        })?;
        getrandom::fill(&mut secret_bytes).map_err(|_| {
            OnboardingError::Message("secure random secret generation failed".to_string())
        })?;
        let identity = Self {
            version: IDENTITY_VERSION,
            device_id: format!("virtual-{}", hex(&id_bytes)),
            device_name: device_name.trim().to_string(),
            device_secret: URL_SAFE_NO_PAD.encode(secret_bytes),
            registration: None,
        };
        identity.validate()?;
        Ok(identity)
    }

    fn save_new(&self, path: &Path) -> Result<(), OnboardingError> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|_| {
                OnboardingError::Message("cannot create the device identity directory".to_string())
            })?;
        }
        let bytes = serde_json::to_vec(self).map_err(|_| {
            OnboardingError::Message("cannot encode the device identity".to_string())
        })?;
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        set_private_create_mode(&mut options);
        let mut file = options.open(path).map_err(|_| {
            OnboardingError::Message("cannot create the device identity file".to_string())
        })?;
        file.write_all(&bytes)
            .and_then(|_| file.sync_all())
            .map_err(|_| OnboardingError::Message("cannot persist the device identity".to_string()))
    }

    fn save(&self, path: &Path) -> Result<(), OnboardingError> {
        self.validate()?;
        let parent = path.parent().ok_or_else(|| {
            OnboardingError::Message("device identity path has no parent".to_string())
        })?;
        let temp = temporary_path(path)?;
        let bytes = serde_json::to_vec(self).map_err(|_| {
            OnboardingError::Message("cannot encode the device identity".to_string())
        })?;
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        set_private_create_mode(&mut options);
        let write_result = (|| -> std::io::Result<()> {
            let mut file = options.open(&temp)?;
            file.write_all(&bytes)?;
            file.sync_all()?;
            fs::rename(&temp, path)?;
            File::open(parent)?.sync_all()?;
            Ok(())
        })();
        if write_result.is_err() {
            let _ = fs::remove_file(&temp);
            return Err(OnboardingError::Message(
                "cannot update the device identity file".to_string(),
            ));
        }
        Ok(())
    }

    fn validate(&self) -> Result<(), OnboardingError> {
        if self.version != IDENTITY_VERSION
            || !valid_id(&self.device_id)
            || self.device_name.trim().is_empty()
            || self.device_name.len() > 100
            || self.device_name.chars().any(char::is_control)
            || !(legacy_hex_secret(&self.device_secret)
                || URL_SAFE_NO_PAD
                    .decode(&self.device_secret)
                    .is_ok_and(|bytes| bytes.len() == 32))
        {
            return Err(OnboardingError::Message(
                "device identity file failed validation".to_string(),
            ));
        }
        Ok(())
    }
}

fn legacy_hex_secret(secret: &str) -> bool {
    secret.len() == 64 && secret.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn validate_registration(
    identity: &DeviceIdentity,
    result: &RegisterResult,
) -> Result<(), OnboardingError> {
    if result.device_id != identity.device_id
        || result.device_name != identity.device_name
        || result.provisioning_state != "ready"
        || result.claim.token.trim().is_empty()
        || result.claim.pin.len() != 8
        || !result.claim.pin.bytes().all(|byte| byte.is_ascii_digit())
        || result.claim.expires_at.trim().is_empty()
    {
        return Err(OnboardingError::Message(
            "onboarding API returned an invalid registration".to_string(),
        ));
    }
    validate_broker(&identity.device_id, &result.broker)
}

fn validate_broker(device_id: &str, broker: &BrokerAccess) -> Result<(), OnboardingError> {
    if broker.username != format!("device:{device_id}")
        || broker.publish_topic != format!("iot/{device_id}/up")
        || broker.subscribe_topic != format!("iot/{device_id}/down")
    {
        return Err(OnboardingError::Message(
            "onboarding API returned broker access for a different identity".to_string(),
        ));
    }
    Ok(())
}

fn valid_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 128
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b':' | b'-'))
}

fn valid_claim_status(state: &str, expires_at: Option<&str>) -> bool {
    matches!(state, "unclaimed" | "pending" | "ready")
        && expires_at.is_none_or(|value| !value.trim().is_empty())
        && (state == "unclaimed" || expires_at.is_none())
}

fn temporary_path(path: &Path) -> Result<PathBuf, OnboardingError> {
    let file_name = path
        .file_name()
        .and_then(|value| value.to_str())
        .ok_or_else(|| {
            OnboardingError::Message("device identity path has an invalid file name".to_string())
        })?;
    let mut random = [0_u8; 8];
    getrandom::fill(&mut random).map_err(|_| {
        OnboardingError::Message("secure temporary name generation failed".to_string())
    })?;
    Ok(path.with_file_name(format!(".{file_name}.{}.tmp", hex(&random))))
}

fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut output = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        output.push(DIGITS[(byte >> 4) as usize] as char);
        output.push(DIGITS[(byte & 0x0f) as usize] as char);
    }
    output
}

#[cfg(unix)]
fn set_private_create_mode(options: &mut OpenOptions) {
    use std::os::unix::fs::OpenOptionsExt;
    options.mode(0o600);
}

#[cfg(not(unix))]
fn set_private_create_mode(_options: &mut OpenOptions) {}

#[cfg(unix)]
fn ensure_private_permissions(metadata: &fs::Metadata) -> Result<(), OnboardingError> {
    use std::os::unix::fs::PermissionsExt;
    if metadata.permissions().mode() & 0o077 != 0 {
        return Err(OnboardingError::Message(
            "device identity file permissions must be 0600".to_string(),
        ));
    }
    Ok(())
}

#[cfg(not(unix))]
fn ensure_private_permissions(_metadata: &fs::Metadata) -> Result<(), OnboardingError> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::mpsc;
    use std::thread;

    use super::*;

    fn temp_identity_path() -> PathBuf {
        let mut random = [0_u8; 8];
        getrandom::fill(&mut random).unwrap();
        std::env::temp_dir()
            .join(format!("iot-panel-identity-test-{}", hex(&random)))
            .join("identity.json")
    }

    #[test]
    fn identity_is_stable_private_and_contains_a_256_bit_secret() {
        let path = temp_identity_path();
        let first = DeviceIdentity::load_or_create(&path, "Virtual Device").unwrap();
        let second = DeviceIdentity::load_or_create(&path, "Ignored Rename").unwrap();
        assert_eq!(first, second);
        assert!(first.device_id.starts_with("virtual-"));
        assert_eq!(first.device_secret.len(), 43);
        assert_eq!(
            URL_SAFE_NO_PAD.decode(&first.device_secret).unwrap().len(),
            32
        );
        assert!(first.registration.is_none());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(&path).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
        fs::remove_file(&path).unwrap();
        fs::remove_dir(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn cloud_error_payload_is_not_exposed_in_diagnostics_or_panel_error() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut bytes = [0; 4096];
            stream.read(&mut bytes).unwrap();
            let body = br#"{"code":"secret-token-signed-url","message":"sensitive-payload"}"#;
            write!(
                stream,
                "HTTP/1.1 400 Bad Request\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            )
            .unwrap();
            stream.write_all(body).unwrap();
        });
        let identity = DeviceIdentity::generate("Isolated Error Test").unwrap();
        let error = OnboardingClient::new(format!("http://{address}"))
            .register(&identity)
            .err()
            .unwrap();
        assert_eq!(
            error,
            OnboardingError::Api {
                status: 400,
                code: "unknown_error".into()
            }
        );
        assert!(!error.to_string().contains("sensitive"));
        server.join().unwrap();
    }

    #[test]
    fn legacy_secret_migration_preserves_identity_bytes_and_registered_credentials() {
        for registered in [false, true] {
            let path = temp_identity_path();
            let mut original = DeviceIdentity::generate("Legacy Device").unwrap();
            original.device_secret = "Ab".repeat(32);
            if registered {
                original.registration = Some(StoredRegistration {
                    broker: BrokerAccess {
                        endpoint: "mqtt://127.0.0.1:1883".into(),
                        username: format!("device:{}", original.device_id),
                        publish_topic: format!("iot/{}/up", original.device_id),
                        subscribe_topic: format!("iot/{}/down", original.device_id),
                    },
                    claim: None,
                });
            }
            original.save_new(&path).unwrap();
            let loaded = DeviceIdentity::load_or_create(&path, "Ignored Rename").unwrap();
            assert_eq!(loaded.device_id, original.device_id);
            assert_eq!(loaded.device_name, original.device_name);
            if registered {
                assert_eq!(loaded, original);
            } else {
                assert_eq!(
                    URL_SAFE_NO_PAD.decode(&loaded.device_secret).unwrap(),
                    [0xab; 32]
                );
                assert_eq!(
                    DeviceIdentity::load_or_create(&path, "Ignored Rename").unwrap(),
                    loaded
                );
            }
            fs::remove_file(&path).unwrap();
            fs::remove_dir(path.parent().unwrap()).unwrap();
        }
    }

    #[test]
    fn broker_access_must_match_the_registered_device() {
        let valid = BrokerAccess {
            endpoint: "mqtt://127.0.0.1:1883".to_string(),
            username: "device:virtual-a".to_string(),
            publish_topic: "iot/virtual-a/up".to_string(),
            subscribe_topic: "iot/virtual-a/down".to_string(),
        };
        assert!(validate_broker("virtual-a", &valid).is_ok());
        let mut wrong = valid;
        wrong.publish_topic = "iot/other/up".to_string();
        assert!(validate_broker("virtual-a", &wrong).is_err());
    }

    #[test]
    fn cloud_adapter_uses_the_delivered_registration_session_and_presence_dtos() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let (sender, receiver) = mpsc::channel();
        thread::spawn(move || {
            for response in [
                serde_json::json!({
                    "device_id": "virtual-contract-test",
                    "device_name": "Virtual Device",
                    "provisioning_state": "ready",
                    "broker": {
                        "endpoint": "mqtt://127.0.0.1:1883",
                        "username": "device:virtual-contract-test",
                        "publish_topic": "iot/virtual-contract-test/up",
                        "subscribe_topic": "iot/virtual-contract-test/down"
                    },
                    "claim": {
                        "token": "claim-token",
                        "pin": "12345678",
                        "expires_at": "2026-11-13T12:10:00Z"
                    }
                }),
                serde_json::json!({
                    "device_id": "virtual-contract-test",
                    "session_id": "session-id",
                    "session_token": "session-token",
                    "session_epoch": 3,
                    "expires_at": "2026-11-14T12:00:00Z",
                    "claim_state": "unclaimed",
                    "claim_expires_at": "2026-11-13T12:10:00Z"
                }),
                serde_json::json!({
                    "accepted": true,
                    "session_epoch": 3,
                    "seq": 1,
                    "last_seen": "2026-11-13T12:00:01Z",
                    "claim_state": "unclaimed",
                    "claim_expires_at": "2026-11-13T12:10:00Z"
                }),
            ] {
                let (mut stream, _) = listener.accept().unwrap();
                let (path, body) = read_json_request(&mut stream);
                sender.send((path, body)).unwrap();
                let bytes = serde_json::to_vec(&response).unwrap();
                write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    bytes.len()
                )
                .unwrap();
                stream.write_all(&bytes).unwrap();
            }
        });

        let identity = DeviceIdentity {
            version: IDENTITY_VERSION,
            device_id: "virtual-contract-test".to_string(),
            device_name: "Virtual Device".to_string(),
            device_secret: URL_SAFE_NO_PAD.encode([0xab; 32]),
            registration: None,
        };
        let client = OnboardingClient::new(format!("http://{address}"));
        let registered = client.register(&identity).unwrap();
        validate_registration(&identity, &registered).unwrap();
        let session = client
            .open_session(&identity, "boot-contract-test")
            .unwrap();
        let presence = client
            .report_presence(
                &identity,
                &session,
                "boot-contract-test",
                1,
                &serde_json::json!({ "runtime_id": "boot-contract-test", "seq": 0 }),
            )
            .unwrap();
        assert_eq!(presence.last_seen, "2026-11-13T12:00:01Z");

        let (path, register) = receiver.recv().unwrap();
        assert_eq!(path, "/v1/device-registrations");
        assert_eq!(register["device_id"], "virtual-contract-test");
        assert_eq!(register["device_name"], "Virtual Device");
        assert_eq!(
            URL_SAFE_NO_PAD
                .decode(register["device_secret"].as_str().unwrap())
                .unwrap(),
            [0xab; 32]
        );
        assert!(register.get("owner").is_none());
        let (path, session_request) = receiver.recv().unwrap();
        assert_eq!(path, "/v1/device-sessions");
        assert_eq!(session_request["boot_id"], "boot-contract-test");
        let (path, presence_request) = receiver.recv().unwrap();
        assert_eq!(path, "/v1/device-presence");
        assert_eq!(presence_request["session_id"], "session-id");
        assert_eq!(presence_request["session_token"], "session-token");
        assert_eq!(presence_request["seq"], 1);
        assert_eq!(
            presence_request["state"]["runtime_id"],
            "boot-contract-test"
        );
    }

    #[test]
    fn stored_registration_resumes_with_a_session_without_registering_again() {
        let path = temp_identity_path();
        let first_listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let first_address = first_listener.local_addr().unwrap();
        let first_server = thread::spawn(move || {
            let (mut stream, _) = first_listener.accept().unwrap();
            let (request_path, request) = read_json_request(&mut stream);
            assert_eq!(request_path, "/v1/device-registrations");
            let device_id = request["device_id"].as_str().unwrap();
            write_json_response(
                &mut stream,
                &serde_json::json!({
                    "device_id": device_id,
                    "device_name": request["device_name"],
                    "provisioning_state": "ready",
                    "broker": {
                        "endpoint": "mqtt://127.0.0.1:1883",
                        "username": format!("device:{device_id}"),
                        "publish_topic": format!("iot/{device_id}/up"),
                        "subscribe_topic": format!("iot/{device_id}/down")
                    },
                    "claim": {
                        "token": "claim-token",
                        "pin": "12345678",
                        "expires_at": "2026-11-13T12:10:00Z"
                    }
                }),
            );
            let (mut stream, _) = first_listener.accept().unwrap();
            let (session_path, session) = read_json_request(&mut stream);
            assert_eq!(session_path, "/v1/device-sessions");
            write_json_response(
                &mut stream,
                &serde_json::json!({
                    "device_id": session["device_id"],
                    "session_id": "session-1",
                    "session_token": "token-1",
                    "session_epoch": 1,
                    "expires_at": "2026-11-14T12:00:00Z",
                    "claim_state": "unclaimed",
                    "claim_expires_at": "2026-11-13T12:10:00Z"
                }),
            );
        });
        let mut first = RuntimeOnboarding::new(
            format!("http://{first_address}"),
            path.clone(),
            "Virtual Device",
            "boot-1".to_string(),
        )
        .unwrap();
        first.register().unwrap();
        first_server.join().unwrap();

        let resume_listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let resume_address = resume_listener.local_addr().unwrap();
        let resume_server = thread::spawn(move || {
            let (mut stream, _) = resume_listener.accept().unwrap();
            let (request_path, request) = read_json_request(&mut stream);
            assert_eq!(request_path, "/v1/device-sessions");
            write_json_response(
                &mut stream,
                &serde_json::json!({
                    "device_id": request["device_id"],
                    "session_id": "session-2",
                    "session_token": "token-2",
                    "session_epoch": 2,
                    "expires_at": "2026-11-14T13:00:00Z",
                    "claim_state": "ready"
                }),
            );
        });
        let resumed = RuntimeOnboarding::new(
            format!("http://{resume_address}"),
            path.clone(),
            "Ignored Rename",
            "boot-2".to_string(),
        )
        .unwrap()
        .resume()
        .unwrap()
        .unwrap();
        assert_eq!(resumed.session.session_epoch, 2);
        assert_eq!(resumed.claim_state, "ready");
        assert!(resumed.claim.is_none());
        let stored: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert!(stored["registration"]["claim"].is_null());
        resume_server.join().unwrap();
        fs::remove_file(&path).unwrap();
        fs::remove_dir(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn refreshing_claim_code_preserves_the_stable_device_identity() {
        let path = temp_identity_path();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = thread::spawn(move || {
            let mut first_identity = None::<(String, String)>;
            for generation in 1..=2 {
                let (mut stream, _) = listener.accept().unwrap();
                let (request_path, request) = read_json_request(&mut stream);
                assert_eq!(request_path, "/v1/device-registrations");
                let device_id = request["device_id"].as_str().unwrap().to_string();
                let device_secret = request["device_secret"].as_str().unwrap().to_string();
                if let Some((expected_id, expected_secret)) = first_identity.as_ref() {
                    assert_eq!(&device_id, expected_id);
                    assert_eq!(&device_secret, expected_secret);
                } else {
                    first_identity = Some((device_id.clone(), device_secret));
                }
                write_json_response(
                    &mut stream,
                    &serde_json::json!({
                        "device_id": device_id,
                        "device_name": request["device_name"],
                        "provisioning_state": "ready",
                        "broker": {
                            "endpoint": "mqtt://127.0.0.1:1883",
                            "username": format!("device:{device_id}"),
                            "publish_topic": format!("iot/{device_id}/up"),
                            "subscribe_topic": format!("iot/{device_id}/down")
                        },
                        "claim": {
                            "token": format!("claim-token-{generation}"),
                            "pin": format!("{generation:08}"),
                            "expires_at": "2026-11-18T12:10:00Z"
                        }
                    }),
                );
                let (mut stream, _) = listener.accept().unwrap();
                let (session_path, session) = read_json_request(&mut stream);
                assert_eq!(session_path, "/v1/device-sessions");
                write_json_response(
                    &mut stream,
                    &serde_json::json!({
                        "device_id": session["device_id"],
                        "session_id": format!("session-{generation}"),
                        "session_token": format!("session-token-{generation}"),
                        "session_epoch": generation,
                        "expires_at": "2026-11-19T12:00:00Z",
                        "claim_state": "unclaimed",
                        "claim_expires_at": "2026-11-18T12:10:00Z"
                    }),
                );
            }
        });
        let mut manager = RuntimeOnboarding::new(
            format!("http://{address}"),
            path.clone(),
            "Virtual Device",
            "boot-refresh".to_string(),
        )
        .unwrap();
        let device_id = manager.device_id().to_string();
        let secret = manager.identity.device_secret.clone();
        let first = manager.register().unwrap();
        let second = manager.register().unwrap();
        assert_eq!(first.identity.device_id, device_id);
        assert_eq!(second.identity.device_id, device_id);
        assert_eq!(manager.identity.device_secret, secret);
        assert_eq!(first.claim.unwrap().pin, "00000001");
        assert_eq!(second.claim.unwrap().pin, "00000002");
        assert!(manager
            .apply_claim_state("unclaimed", None)
            .unwrap()
            .is_none());
        assert!(manager
            .apply_claim_state("pending", Some("2026-11-18T12:10:00Z"))
            .is_err());
        server.join().unwrap();
        fs::remove_file(&path).unwrap();
        fs::remove_dir(path.parent().unwrap()).unwrap();
    }

    fn read_json_request(stream: &mut std::net::TcpStream) -> (String, Value) {
        let mut bytes = Vec::new();
        let mut byte = [0_u8; 1];
        while !bytes.ends_with(b"\r\n\r\n") {
            stream.read_exact(&mut byte).unwrap();
            bytes.push(byte[0]);
        }
        let headers = String::from_utf8(bytes).unwrap();
        let path = headers
            .lines()
            .next()
            .and_then(|line| line.split_whitespace().nth(1))
            .unwrap()
            .to_string();
        let content_length = headers
            .lines()
            .find_map(|line| {
                let (name, value) = line.split_once(':')?;
                name.eq_ignore_ascii_case("content-length")
                    .then(|| value.trim().parse::<usize>().unwrap())
            })
            .unwrap();
        let mut body = vec![0_u8; content_length];
        stream.read_exact(&mut body).unwrap();
        (path, serde_json::from_slice(&body).unwrap())
    }

    fn write_json_response(stream: &mut std::net::TcpStream, value: &Value) {
        let bytes = serde_json::to_vec(value).unwrap();
        write!(
            stream,
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            bytes.len()
        )
        .unwrap();
        stream.write_all(&bytes).unwrap();
    }
}
