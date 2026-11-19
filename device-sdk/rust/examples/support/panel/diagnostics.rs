//! Fixed-schema diagnostic records. Never pass payloads, URLs or error strings.
use serde_json::{json, Value};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static REQUEST_ID: AtomicU64 = AtomicU64::new(1);

pub fn next_request_id() -> u64 {
    REQUEST_ID.fetch_add(1, Ordering::Relaxed)
}

pub fn safe_code(code: &str) -> &'static str {
    match code {
        "invalid_argument" => "invalid_argument",
        "unauthenticated" => "unauthenticated",
        "forbidden" => "forbidden",
        "not_found" => "not_found",
        "conflict" => "conflict",
        "unavailable" => "unavailable",
        "unknown_error" => "unknown_error",
        "invalid_error_response" => "invalid_error_response",
        _ => "unknown_error",
    }
}

#[derive(Default)]
pub struct Record<'a> {
    pub event: &'a str,
    pub request_id: Option<u64>,
    pub operation: Option<&'a str>,
    pub status: Option<u16>,
    pub code: Option<&'a str>,
    pub elapsed_ms: Option<u128>,
    pub state: Option<&'a str>,
    pub session_epoch: Option<i64>,
    pub seq: Option<i64>,
}

impl Record<'_> {
    fn value(&self) -> Value {
        json!({"timestamp_ms": SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis(),
            "component":"iot-panel", "pid":std::process::id(), "event":self.event, "request_id":self.request_id,
            "operation":self.operation, "http_status":self.status, "error_code":self.code,
            "elapsed_ms":self.elapsed_ms, "state":self.state,
            "session_epoch":self.session_epoch, "seq":self.seq})
    }
    pub fn emit(&self) {
        eprintln!("{}", self.value());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn remote_error_codes_are_allowlisted() {
        assert_eq!(safe_code("invalid_argument"), "invalid_argument");
        assert_eq!(safe_code("secret-token-signed-url"), "unknown_error");
        let value = Record {
            event: "cloud_request_end",
            code: Some(safe_code("secret-token")),
            ..Default::default()
        }
        .value();
        assert!(!value.to_string().contains("secret-token"));
        assert_eq!(value.as_object().unwrap().len(), 12);
    }
}
