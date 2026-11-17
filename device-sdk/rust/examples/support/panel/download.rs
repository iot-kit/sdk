use std::io::Read;
use std::sync::mpsc::SyncSender;
use std::thread;
use std::time::Instant;

const MAX_GCODE_BYTES: usize = 16 * 1024 * 1024;
const READ_CHUNK_BYTES: usize = 32 * 1024;

pub enum DownloadEvent {
    HttpResponse {
        job_id: String,
        status: u16,
        bytes_total: Option<u64>,
        elapsed_ms: u64,
    },
    Progress {
        job_id: String,
        bytes_received: u64,
        bytes_total: Option<u64>,
    },
    Complete {
        job_id: String,
        bytes: Vec<u8>,
        elapsed_ms: u64,
    },
    Failed {
        job_id: String,
        code: &'static str,
        message: &'static str,
        status: Option<u16>,
        elapsed_ms: u64,
    },
}

pub fn start(job_id: String, url: String, events: SyncSender<DownloadEvent>) {
    thread::spawn(move || {
        let started = Instant::now();
        if let Err(failure) = download(&job_id, &url, &events, started) {
            let _ = events.send(DownloadEvent::Failed {
                job_id,
                code: failure.code,
                message: failure.message,
                status: failure.status,
                elapsed_ms: elapsed_ms(started),
            });
        }
    });
}

struct DownloadFailure {
    code: &'static str,
    message: &'static str,
    status: Option<u16>,
}

fn failure(code: &'static str, message: &'static str) -> DownloadFailure {
    DownloadFailure {
        code,
        message,
        status: None,
    }
}

fn request_failure(error: ureq::Error) -> DownloadFailure {
    match error {
        ureq::Error::StatusCode(status) => DownloadFailure {
            code: "download_http_status",
            message: "HTTP download returned an error status",
            status: Some(status),
        },
        ureq::Error::Timeout(_) => failure("download_http_timeout", "HTTP download timed out"),
        ureq::Error::Io(_) | ureq::Error::HostNotFound | ureq::Error::ConnectionFailed => {
            failure("download_http_transport", "HTTP download transport failed")
        }
        ureq::Error::Tls(_) | ureq::Error::TlsRequired | ureq::Error::RequireHttpsOnly(_) => {
            failure("download_http_tls", "HTTP download TLS failed")
        }
        _ => failure(
            "download_http_request_failed",
            "HTTP download request failed",
        ),
    }
}

fn elapsed_ms(started: Instant) -> u64 {
    started.elapsed().as_millis().try_into().unwrap_or(u64::MAX)
}

fn download(
    job_id: &str,
    url: &str,
    events: &SyncSender<DownloadEvent>,
    started: Instant,
) -> Result<(), DownloadFailure> {
    let response = ureq::get(url).call().map_err(request_failure)?;
    let status = response.status().as_u16();
    let bytes_total = response.body().content_length();
    events
        .send(DownloadEvent::HttpResponse {
            job_id: job_id.to_string(),
            status,
            bytes_total,
            elapsed_ms: elapsed_ms(started),
        })
        .map_err(|_| {
            failure(
                "download_runtime_stopped",
                "runtime stopped during download",
            )
        })?;
    if bytes_total.is_some_and(|size| size > MAX_GCODE_BYTES as u64) {
        return Err(failure(
            "download_too_large",
            "G-code exceeds the download limit",
        ));
    }

    let (_, body) = response.into_parts();
    let mut reader = body.into_reader();
    let mut bytes = Vec::with_capacity(
        bytes_total
            .unwrap_or(READ_CHUNK_BYTES as u64)
            .min(MAX_GCODE_BYTES as u64) as usize,
    );
    let mut chunk = [0_u8; READ_CHUNK_BYTES];
    loop {
        let read = reader
            .read(&mut chunk)
            .map_err(|_| failure("download_http_read_failed", "HTTP response read failed"))?;
        if read == 0 {
            break;
        }
        if bytes.len().saturating_add(read) > MAX_GCODE_BYTES {
            return Err(failure(
                "download_too_large",
                "G-code exceeds the download limit",
            ));
        }
        bytes.extend_from_slice(&chunk[..read]);
        events
            .send(DownloadEvent::Progress {
                job_id: job_id.to_string(),
                bytes_received: bytes.len() as u64,
                bytes_total,
            })
            .map_err(|_| {
                failure(
                    "download_runtime_stopped",
                    "runtime stopped during download",
                )
            })?;
    }
    if bytes.is_empty() {
        return Err(failure("download_empty", "downloaded G-code is empty"));
    }
    events
        .send(DownloadEvent::Complete {
            job_id: job_id.to_string(),
            bytes,
            elapsed_ms: elapsed_ms(started),
        })
        .map_err(|_| failure("download_runtime_stopped", "runtime stopped after download"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::mpsc;
    use std::time::Duration;

    #[test]
    fn http_status_failure_keeps_status_without_signed_url() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = [0_u8; 2048];
            let _ = stream.read(&mut request).unwrap();
            stream
                .write_all(
                    b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                )
                .unwrap();
        });
        let secret = "signed-token-must-not-be-logged";
        let url = format!("http://{address}/job.gcode?token={secret}");
        let (sender, receiver) = mpsc::sync_channel(4);
        start("boot-test-job-1".to_string(), url, sender);
        let event = receiver.recv_timeout(Duration::from_secs(2)).unwrap();
        match event {
            DownloadEvent::Failed {
                job_id,
                code,
                message,
                status,
                ..
            } => {
                assert_eq!(job_id, "boot-test-job-1");
                assert_eq!(code, "download_http_status");
                assert_eq!(status, Some(403));
                assert!(!message.contains(secret));
                assert!(!message.contains("job.gcode"));
            }
            _ => panic!("expected a safe HTTP status failure"),
        }
        server.join().unwrap();
    }
}
