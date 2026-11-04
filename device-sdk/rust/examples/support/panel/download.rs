use std::io::Read;
use std::sync::mpsc::SyncSender;
use std::thread;

const MAX_GCODE_BYTES: usize = 16 * 1024 * 1024;
const READ_CHUNK_BYTES: usize = 32 * 1024;

pub enum DownloadEvent {
    Progress {
        job_id: String,
        bytes_received: u64,
        bytes_total: Option<u64>,
    },
    Complete {
        job_id: String,
        bytes: Vec<u8>,
    },
    Failed {
        job_id: String,
        reason: String,
    },
}

pub fn start(job_id: String, url: String, events: SyncSender<DownloadEvent>) {
    thread::spawn(move || {
        if let Err(reason) = download(&job_id, &url, &events) {
            let _ = events.send(DownloadEvent::Failed { job_id, reason });
        }
    });
}

fn download(job_id: &str, url: &str, events: &SyncSender<DownloadEvent>) -> Result<(), String> {
    let response = ureq::get(url)
        .call()
        .map_err(|error| format!("HTTP download failed: {error}"))?;
    let bytes_total = response.body().content_length();
    if bytes_total.is_some_and(|size| size > MAX_GCODE_BYTES as u64) {
        return Err(format!(
            "G-code exceeds the {} byte download limit",
            MAX_GCODE_BYTES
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
            .map_err(|error| format!("HTTP response read failed: {error}"))?;
        if read == 0 {
            break;
        }
        if bytes.len().saturating_add(read) > MAX_GCODE_BYTES {
            return Err(format!(
                "G-code exceeds the {} byte download limit",
                MAX_GCODE_BYTES
            ));
        }
        bytes.extend_from_slice(&chunk[..read]);
        events
            .send(DownloadEvent::Progress {
                job_id: job_id.to_string(),
                bytes_received: bytes.len() as u64,
                bytes_total,
            })
            .map_err(|_| "runtime stopped during download".to_string())?;
    }
    if bytes.is_empty() {
        return Err("downloaded G-code is empty".to_string());
    }
    events
        .send(DownloadEvent::Complete {
            job_id: job_id.to_string(),
            bytes,
        })
        .map_err(|_| "runtime stopped after download".to_string())
}
