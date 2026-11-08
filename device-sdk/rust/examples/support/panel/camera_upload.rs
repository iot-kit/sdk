use std::collections::BTreeMap;
use std::sync::mpsc::SyncSender;
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const FIXTURE_ID: &str = "bed-main-v1";
const FIXTURE: &[u8] = include_bytes!("../../../../c/fixtures/camera/bed-main-v1.jpg");
const UPLOAD_TIMEOUT: Duration = Duration::from_secs(30);

pub enum UploadEvent {
    Complete {
        capture_id: String,
        captured_at: String,
    },
    Failed {
        capture_id: String,
        code: &'static str,
        message: String,
        retryable: bool,
    },
}

pub fn start(
    capture_id: String,
    url: String,
    headers_json: String,
    fixture_id: String,
    events: SyncSender<UploadEvent>,
) {
    thread::spawn(move || {
        let event = match upload(&url, &headers_json, &fixture_id) {
            Ok(()) => UploadEvent::Complete {
                capture_id,
                captured_at: rfc3339_now(),
            },
            Err(message) => UploadEvent::Failed {
                capture_id,
                code: "upload_failed",
                message,
                retryable: true,
            },
        };
        let _ = events.send(event);
    });
}

fn upload(url: &str, headers_json: &str, fixture_id: &str) -> Result<(), String> {
    if fixture_id != FIXTURE_ID {
        return Err(format!("unknown camera fixture: {fixture_id}"));
    }
    let headers: BTreeMap<String, String> = serde_json::from_str(headers_json)
        .map_err(|error| format!("invalid upload headers: {error}"))?;
    let config = ureq::Agent::config_builder()
        .timeout_global(Some(UPLOAD_TIMEOUT))
        .build();
    let agent: ureq::Agent = config.into();
    let mut request = agent.put(url);
    for (name, value) in headers {
        request = request.header(&name, &value);
    }
    request.send(FIXTURE).map_err(upload_error)?;
    Ok(())
}

fn upload_error(error: ureq::Error) -> String {
    match error {
        ureq::Error::StatusCode(status) => {
            format!("camera PUT returned HTTP status {status}")
        }
        ureq::Error::Timeout(_) => "camera PUT timed out".to_string(),
        _ => "camera PUT transport failed".to_string(),
    }
}

fn rfc3339_now() -> String {
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    rfc3339_from_unix(seconds)
}

fn rfc3339_from_unix(seconds: u64) -> String {
    let days = (seconds / 86_400) as i64;
    let day_seconds = seconds % 86_400;
    let (year, month, day) = civil_from_days(days);
    let hour = day_seconds / 3_600;
    let minute = day_seconds % 3_600 / 60;
    let second = day_seconds % 60;
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z")
}

fn civil_from_days(days_since_epoch: i64) -> (i64, u64, u64) {
    let shifted = days_since_epoch + 719_468;
    let era = if shifted >= 0 {
        shifted
    } else {
        shifted - 146_096
    } / 146_097;
    let day_of_era = shifted - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let mut year = year_of_era + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_prime = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_prime + 2) / 5 + 1;
    let month = month_prime + if month_prime < 10 { 3 } else { -9 };
    year += i64::from(month <= 2);
    (year, month as u64, day as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixture_and_timestamp_are_stable() {
        assert_eq!(FIXTURE.len(), 23_404);
        assert_eq!(rfc3339_from_unix(0), "1970-01-01T00:00:00Z");
        assert_eq!(rfc3339_from_unix(86_400), "1970-01-02T00:00:00Z");
        assert_eq!(
            upload_error(ureq::Error::BadUri(
                "https://secret.example/upload?signature=hidden".to_string()
            )),
            "camera PUT transport failed"
        );
    }
}
