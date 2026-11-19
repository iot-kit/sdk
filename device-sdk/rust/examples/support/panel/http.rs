use std::io::{self, ErrorKind, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::mpsc::{self, SyncSender, TrySendError};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use serde::Deserialize;
use serde_json::{json, Value};
use tungstenite::{Message, WebSocket};

use super::claim_qr;
use super::engine::{CommandResult, EngineCommand};
use super::html;
use super::model::{runtime_message, PanelHub};

pub type RegistrationHandler = Arc<dyn Fn() -> Result<Value, String> + Send + Sync>;

const MAX_HEADER_BYTES: usize = 16 * 1024;
const MAX_BODY_BYTES: usize = 16 * 1024;
const MAX_WS_MESSAGE_BYTES: usize = 16 * 1024;
const IO_TIMEOUT: Duration = Duration::from_secs(10);
const WS_POLL_INTERVAL: Duration = Duration::from_millis(50);
const COMMAND_WAIT_TIMEOUT: Duration = Duration::from_secs(20);
const SECURITY_HEADERS: &str = concat!(
    "Cache-Control: no-store\r\n",
    "X-Content-Type-Options: nosniff\r\n",
    "X-Frame-Options: DENY\r\n",
    "Referrer-Policy: no-referrer\r\n",
    "Content-Security-Policy: default-src 'self'; ",
    "script-src 'self' 'unsafe-inline'; ",
    "style-src 'self' 'unsafe-inline'; ",
    "connect-src 'self' ws:; img-src 'self' data:; ",
    "base-uri 'none'; frame-ancestors 'none'\r\n"
);

pub fn bind(address: SocketAddr) -> io::Result<TcpListener> {
    if !address.ip().is_loopback() {
        return Err(io::Error::new(
            ErrorKind::PermissionDenied,
            "panel listener must be loopback-only",
        ));
    }
    TcpListener::bind(address)
}

pub fn serve(
    listener: TcpListener,
    commands: SyncSender<EngineCommand>,
    hub: Arc<PanelHub>,
    registration: Option<RegistrationHandler>,
) -> io::Result<()> {
    for stream in listener.incoming() {
        let stream = stream?;
        let commands = commands.clone();
        let hub = Arc::clone(&hub);
        let registration = registration.clone();
        if let Err(error) = thread::Builder::new()
            .name("iot-panel-connection".to_string())
            .spawn(move || handle_connection(stream, commands, hub, registration))
        {
            eprintln!("iot-panel: cannot spawn connection worker: {error}");
        }
    }
    Ok(())
}

fn handle_connection(
    mut stream: TcpStream,
    commands: SyncSender<EngineCommand>,
    hub: Arc<PanelHub>,
    registration: Option<RegistrationHandler>,
) {
    let _ = stream.set_nodelay(true);
    let _ = stream.set_read_timeout(Some(IO_TIMEOUT));
    let _ = stream.set_write_timeout(Some(IO_TIMEOUT));

    if matches!(peek_path(&stream), Ok(Some(path)) if path == "/api/ws") {
        if let Err(error) = serve_websocket(stream, commands, hub) {
            eprintln!("iot-panel WebSocket closed: {error}");
        }
        return;
    }

    let request = match read_request(&mut stream) {
        Ok(request) => request,
        Err(error) => {
            let _ = write_error(&mut stream, error.status, &error.message);
            return;
        }
    };
    let is_registration = request.method == "POST" && request.path == "/api/register";
    let request_id = super::diagnostics::next_request_id();
    let started = std::time::Instant::now();
    if is_registration {
        super::diagnostics::Record {
            event: "panel_registration_received",
            request_id: Some(request_id),
            ..Default::default()
        }
        .emit();
    }
    let result = route_http(&mut stream, request, commands, hub, registration);
    if is_registration {
        super::diagnostics::Record {
            event: "panel_registration_end",
            request_id: Some(request_id),
            status: Some(result.as_ref().err().map_or(200, |error| error.status)),
            elapsed_ms: Some(started.elapsed().as_millis()),
            ..Default::default()
        }
        .emit();
    }
    if let Err(error) = result {
        let _ = write_error(&mut stream, error.status, &error.message);
    }
}

fn serve_websocket(
    stream: TcpStream,
    commands: SyncSender<EngineCommand>,
    hub: Arc<PanelHub>,
) -> Result<(), String> {
    let mut socket = tungstenite::accept(stream).map_err(|error| error.to_string())?;
    socket
        .get_mut()
        .set_read_timeout(Some(WS_POLL_INTERVAL))
        .map_err(|error| error.to_string())?;
    let (snapshot, updates) = hub.subscribe_snapshot();
    let mut last_seq = snapshot.runtime["seq"].as_u64().unwrap_or(0);
    let mut last_camera_seq = snapshot.runtime["camera_seq"].as_u64().unwrap_or(0);
    send_json(&mut socket, &runtime_message("snapshot", &snapshot.runtime))?;

    loop {
        loop {
            match updates.try_recv() {
                Ok(update) => {
                    if update["type"] == "panel" {
                        send_json(&mut socket, &update)?;
                        continue;
                    }
                    let seq = update["seq"].as_u64().unwrap_or(0);
                    let camera_seq = update["camera_seq"].as_u64().unwrap_or(0);
                    if seq > last_seq || camera_seq > last_camera_seq {
                        send_json(&mut socket, &update)?;
                        last_seq = seq;
                        last_camera_seq = camera_seq;
                    }
                }
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    return Err(
                        "state subscriber lagged; reconnect for a fresh snapshot".to_string()
                    )
                }
            }
        }
        match socket.read() {
            Ok(Message::Text(text)) => {
                if text.len() > MAX_WS_MESSAGE_BYTES {
                    send_json(
                        &mut socket,
                        &CommandResult::engine_error(
                            "invalid".to_string(),
                            "WebSocket command exceeds 16 KiB",
                        ),
                    )?;
                    continue;
                }
                let result = match parse_ws_command(text.as_bytes()) {
                    Ok(command) => dispatch_command(command, &commands),
                    Err(error) => CommandResult::engine_error("invalid".to_string(), error),
                };
                send_json(&mut socket, &result)?;
            }
            Ok(Message::Close(_)) => return Ok(()),
            Ok(Message::Ping(_)) | Ok(Message::Pong(_)) => {
                socket.flush().map_err(|error| error.to_string())?;
            }
            Ok(Message::Binary(_)) => {
                send_json(
                    &mut socket,
                    &CommandResult::engine_error(
                        "invalid".to_string(),
                        "binary WebSocket messages are unsupported",
                    ),
                )?;
            }
            Ok(Message::Frame(_)) => {}
            Err(tungstenite::Error::Io(error))
                if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
            Err(tungstenite::Error::ConnectionClosed | tungstenite::Error::AlreadyClosed) => {
                return Ok(())
            }
            Err(error) => return Err(error.to_string()),
        }
    }
}

fn send_json(
    socket: &mut WebSocket<TcpStream>,
    value: &impl serde::Serialize,
) -> Result<(), String> {
    let text = serde_json::to_string(value).map_err(|error| error.to_string())?;
    socket
        .send(Message::Text(text.into()))
        .map_err(|error| error.to_string())
}

fn dispatch_command(command: WsCommand, commands: &SyncSender<EngineCommand>) -> CommandResult {
    let id = command.id;
    let (reply_sender, reply_receiver) = mpsc::channel();
    let engine_command = EngineCommand {
        id: id.clone(),
        method: command.method,
        params: command.params,
        reply: reply_sender,
    };
    if let Err(error) = commands.try_send(engine_command) {
        let message = match error {
            TrySendError::Full(_) => "panel engine command queue is full",
            TrySendError::Disconnected(_) => "panel engine is unavailable",
        };
        return CommandResult::engine_error(id, message);
    }
    match reply_receiver.recv_timeout(COMMAND_WAIT_TIMEOUT) {
        Ok(result) => result,
        Err(mpsc::RecvTimeoutError::Timeout) => {
            CommandResult::engine_error(id, "panel engine command timed out")
        }
        Err(mpsc::RecvTimeoutError::Disconnected) => {
            CommandResult::engine_error(id, "panel engine disconnected")
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct WsCommand {
    v: u8,
    #[serde(rename = "type")]
    message_type: String,
    id: String,
    method: String,
    params: Value,
}

fn parse_ws_command(bytes: &[u8]) -> Result<WsCommand, String> {
    let command: WsCommand =
        serde_json::from_slice(bytes).map_err(|error| format!("invalid command JSON: {error}"))?;
    if command.v != 1 || command.message_type != "command" {
        return Err("command requires v=1 and type=command".to_string());
    }
    if command.id.is_empty() || command.id.len() > 128 {
        return Err("command id must contain 1..=128 bytes".to_string());
    }
    if command.method.is_empty() || command.method.len() > 128 {
        return Err("command method must contain 1..=128 bytes".to_string());
    }
    if !command.params.is_object() {
        return Err("command params must be an object".to_string());
    }
    Ok(command)
}

fn route_http(
    stream: &mut TcpStream,
    request: HttpRequest,
    commands: SyncSender<EngineCommand>,
    hub: Arc<PanelHub>,
    registration: Option<RegistrationHandler>,
) -> Result<(), HttpError> {
    match (request.method.as_str(), request.path.as_str()) {
        ("GET", "/") => write_response(
            stream,
            200,
            "text/html; charset=utf-8",
            html::PAGE.as_bytes(),
        ),
        ("GET", "/api/state") => {
            let body = serde_json::to_vec(&hub.snapshot())
                .map_err(|error| HttpError::new(500, error.to_string()))?;
            write_response(stream, 200, "application/json; charset=utf-8", &body)
        }
        ("GET", "/api/claim-qr.svg") => {
            let snapshot = hub.snapshot();
            let claim = snapshot
                .claim
                .as_ref()
                .ok_or_else(|| HttpError::new(404, "no active claim code"))?;
            let body =
                claim_qr::render_svg(&claim.qr_uri).map_err(|error| HttpError::new(500, error))?;
            write_response(stream, 200, "image/svg+xml; charset=utf-8", &body)
        }
        ("POST", "/api/command") => {
            require_json_content_type(&request)?;
            let command =
                parse_ws_command(&request.body).map_err(|error| HttpError::new(400, error))?;
            let result = dispatch_command(command, &commands);
            let body = serde_json::to_vec(&result)
                .map_err(|error| HttpError::new(500, error.to_string()))?;
            write_response(stream, 200, "application/json; charset=utf-8", &body)
        }
        ("POST", "/api/register") => {
            require_json_content_type(&request)?;
            let params: Value = serde_json::from_slice(&request.body)
                .map_err(|error| HttpError::new(400, format!("invalid JSON: {error}")))?;
            if params.as_object().is_none_or(|object| !object.is_empty()) {
                return Err(HttpError::new(
                    400,
                    "registration body must be an empty object",
                ));
            }
            let handler = registration
                .ok_or_else(|| HttpError::new(409, "device registration is not enabled"))?;
            let result = handler().map_err(|error| HttpError::new(502, error))?;
            let body = serde_json::to_vec(&json!({ "ok": result }))
                .map_err(|error| HttpError::new(500, error.to_string()))?;
            write_response(stream, 200, "application/json; charset=utf-8", &body)
        }
        ("GET", "/favicon.ico") => write_response(stream, 204, "text/plain", &[]),
        ("GET", "/api/ws") => Err(HttpError::new(426, "WebSocket upgrade required")),
        _ => Err(HttpError::new(404, "route not found")),
    }
}

fn peek_path(stream: &TcpStream) -> io::Result<Option<String>> {
    let mut buffer = [0_u8; MAX_HEADER_BYTES];
    let deadline = Instant::now() + IO_TIMEOUT;
    loop {
        let read = stream.peek(&mut buffer)?;
        if let Some(line_end) = buffer[..read]
            .windows(2)
            .position(|window| window == b"\r\n")
        {
            let line = std::str::from_utf8(&buffer[..line_end])
                .map_err(|_| io::Error::new(ErrorKind::InvalidData, "request line is not UTF-8"))?;
            let mut parts = line.split_whitespace();
            let _method = parts.next();
            return Ok(parts.next().map(str::to_string));
        }
        if read == buffer.len() || Instant::now() >= deadline {
            return Ok(None);
        }
        thread::sleep(Duration::from_millis(2));
    }
}

struct HttpRequest {
    method: String,
    path: String,
    content_type: Option<String>,
    body: Vec<u8>,
}

fn read_request(reader: &mut impl Read) -> Result<HttpRequest, HttpError> {
    let mut bytes = Vec::new();
    let mut chunk = [0_u8; 4096];
    let header_end = loop {
        let read = reader
            .read(&mut chunk)
            .map_err(|error| HttpError::new(400, format!("cannot read request: {error}")))?;
        if read == 0 {
            return Err(HttpError::new(400, "request ended before headers"));
        }
        bytes.extend_from_slice(&chunk[..read]);
        if let Some(index) = bytes.windows(4).position(|window| window == b"\r\n\r\n") {
            break index;
        }
        if bytes.len() > MAX_HEADER_BYTES {
            return Err(HttpError::new(431, "request headers exceed 16 KiB"));
        }
    };
    let header = std::str::from_utf8(&bytes[..header_end])
        .map_err(|_| HttpError::new(400, "request headers must be UTF-8"))?;
    let mut lines = header.split("\r\n");
    let mut request_line = lines
        .next()
        .ok_or_else(|| HttpError::new(400, "missing request line"))?
        .split_whitespace();
    let method = request_line
        .next()
        .ok_or_else(|| HttpError::new(400, "missing method"))?
        .to_string();
    let path = request_line
        .next()
        .filter(|path| path.starts_with('/'))
        .ok_or_else(|| HttpError::new(400, "invalid path"))?
        .to_string();
    let version = request_line
        .next()
        .ok_or_else(|| HttpError::new(400, "missing HTTP version"))?;
    if version != "HTTP/1.1" || request_line.next().is_some() {
        return Err(HttpError::new(400, "invalid request line"));
    }
    let mut content_length = 0_usize;
    let mut content_type = None::<String>;
    for line in lines {
        let (name, value) = line
            .split_once(':')
            .ok_or_else(|| HttpError::new(400, "malformed header"))?;
        if name.eq_ignore_ascii_case("content-length") {
            content_length = value
                .trim()
                .parse()
                .map_err(|_| HttpError::new(400, "invalid Content-Length"))?;
        }
        if name.eq_ignore_ascii_case("transfer-encoding") {
            return Err(HttpError::new(400, "Transfer-Encoding is unsupported"));
        }
        if name.eq_ignore_ascii_case("content-type") {
            if content_type.is_some() {
                return Err(HttpError::new(400, "duplicate Content-Type"));
            }
            content_type = Some(value.trim().to_ascii_lowercase());
        }
    }
    if content_length > MAX_BODY_BYTES {
        return Err(HttpError::new(413, "request body exceeds 16 KiB"));
    }
    let body_start = header_end + 4;
    let mut body = bytes[body_start..].to_vec();
    while body.len() < content_length {
        let remaining = content_length - body.len();
        let read = reader
            .take(remaining as u64)
            .read_to_end(&mut body)
            .map_err(|error| HttpError::new(400, error.to_string()))?;
        if read == 0 {
            return Err(HttpError::new(400, "request body is truncated"));
        }
    }
    body.truncate(content_length);
    Ok(HttpRequest {
        method,
        path,
        content_type,
        body,
    })
}

fn require_json_content_type(request: &HttpRequest) -> Result<(), HttpError> {
    let media_type = request
        .content_type
        .as_deref()
        .and_then(|value| value.split(';').next())
        .map(str::trim);
    if media_type != Some("application/json") {
        return Err(HttpError::new(415, "Content-Type must be application/json"));
    }
    Ok(())
}

fn write_response(
    stream: &mut TcpStream,
    status: u16,
    content_type: &str,
    body: &[u8],
) -> Result<(), HttpError> {
    let reason = match status {
        200 => "OK",
        204 => "No Content",
        _ => "Error",
    };
    write!(
        stream,
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n{}\r\n",
        body.len(),
        SECURITY_HEADERS
    )
    .and_then(|_| stream.write_all(body))
    .map_err(|error| HttpError::new(500, error.to_string()))
}

fn write_error(stream: &mut TcpStream, status: u16, message: &str) -> Result<(), HttpError> {
    let body = serde_json::to_vec(&json!({ "error": message }))
        .map_err(|error| HttpError::new(500, error.to_string()))?;
    write_response(stream, status, "application/json; charset=utf-8", &body)
}

struct HttpError {
    status: u16,
    message: String,
}

impl HttpError {
    fn new(status: u16, message: impl Into<String>) -> Self {
        Self {
            status,
            message: message.into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::net::TcpStream;

    use super::*;
    use crate::panel::model::{ClaimDisplay, PanelSnapshot};

    #[test]
    fn websocket_command_contract_is_strict() {
        let valid = br#"{"v":1,"type":"command","id":"1","method":"device.job.load","params":{}}"#;
        assert!(parse_ws_command(valid).is_ok());
        assert!(
            parse_ws_command(br#"{"v":2,"type":"command","id":"1","method":"x","params":{}}"#)
                .is_err()
        );
        assert!(parse_ws_command(
            br#"{"v":1,"type":"command","id":"1","method":"x","params":{},"extra":1}"#
        )
        .is_err());
    }

    #[test]
    fn registration_endpoint_calls_only_the_local_runtime_handler() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let (commands, _receiver) = super::super::engine::channel();
        let hub = Arc::new(PanelHub::new(PanelSnapshot::onboarding(
            "virtual-test".to_string(),
            "Virtual Device".to_string(),
            json!({
                "runtime_id": "boot-test",
                "seq": 0,
                "camera_seq": 0,
                "state": {}
            }),
        )));
        let registration: RegistrationHandler = Arc::new(|| {
            Ok(json!({
                "accepted": "register",
                "device_id": "virtual-test",
                "registration_state": "ready"
            }))
        });
        let worker = thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            handle_connection(stream, commands, hub, Some(registration));
        });
        let mut client = TcpStream::connect(address).unwrap();
        client
            .write_all(
                b"POST /api/register HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}",
            )
            .unwrap();
        let mut response = String::new();
        client.read_to_string(&mut response).unwrap();
        worker.join().unwrap();
        assert!(response.starts_with("HTTP/1.1 200 OK"));
        assert!(response.contains("\"accepted\":\"register\""));
        assert!(!response.contains("secret"));
    }

    #[test]
    fn claim_qr_endpoint_renders_the_frozen_uri_without_plaintext_token() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let (commands, _receiver) = super::super::engine::channel();
        let mut snapshot = PanelSnapshot::onboarding(
            "virtual-test".to_string(),
            "Virtual Device".to_string(),
            json!({
                "runtime_id": "boot-test",
                "seq": 0,
                "camera_seq": 0,
                "state": {}
            }),
        );
        snapshot.claim = Some(ClaimDisplay {
            state: "unclaimed".to_string(),
            token: "short-lived-token".to_string(),
            pin: "12345678".to_string(),
            expires_at: "2026-11-18T12:00:00Z".to_string(),
            qr_uri: "cavo://device-claim/v1?claim_token=short-lived-token".to_string(),
        });
        let hub = Arc::new(PanelHub::new(snapshot));
        let worker = thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            handle_connection(stream, commands, hub, None);
        });
        let mut client = TcpStream::connect(address).unwrap();
        client
            .write_all(
                b"GET /api/claim-qr.svg HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
            )
            .unwrap();
        let mut response = String::new();
        client.read_to_string(&mut response).unwrap();
        worker.join().unwrap();
        assert!(response.starts_with("HTTP/1.1 200 OK"));
        assert!(response.contains("Content-Type: image/svg+xml"));
        assert!(response.contains("<svg"));
        assert!(!response.contains("short-lived-token"));
    }
}
