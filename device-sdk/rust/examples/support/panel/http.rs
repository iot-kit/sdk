use std::collections::BTreeMap;
use std::io::{self, ErrorKind, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::mpsc::{self, SyncSender, TrySendError};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use serde::Deserialize;
use serde_json::json;

use super::engine::EngineCommand;
use super::html;
use super::model::{PanelAction, PanelHub};

const MAX_HEADER_BYTES: usize = 16 * 1024;
const MAX_BODY_BYTES: usize = 8 * 1024;
const IO_TIMEOUT: Duration = Duration::from_secs(10);
const COMMAND_WAIT_TIMEOUT: Duration = Duration::from_secs(20);
const SSE_HEARTBEAT: Duration = Duration::from_secs(15);
const SECURITY_HEADERS: &str = concat!(
    "Cache-Control: no-store\r\n",
    "X-Content-Type-Options: nosniff\r\n",
    "X-Frame-Options: DENY\r\n",
    "Referrer-Policy: no-referrer\r\n",
    "Content-Security-Policy: default-src 'self'; ",
    "script-src 'self' 'unsafe-inline'; ",
    "style-src 'self' 'unsafe-inline'; ",
    "img-src 'self' data:; connect-src 'self'; ",
    "base-uri 'none'; frame-ancestors 'none'\r\n"
);

pub fn bind(address: SocketAddr) -> io::Result<TcpListener> {
    TcpListener::bind(address)
}

pub fn serve(
    listener: TcpListener,
    commands: SyncSender<EngineCommand>,
    hub: Arc<PanelHub>,
) -> io::Result<()> {
    for stream in listener.incoming() {
        let stream = stream?;
        let commands = commands.clone();
        let hub = Arc::clone(&hub);
        if let Err(error) = thread::Builder::new()
            .name("iot-panel-http".to_string())
            .spawn(move || handle_connection(stream, commands, hub))
        {
            eprintln!("iot-panel: cannot spawn HTTP connection worker: {error}");
        }
    }
    Ok(())
}

fn handle_connection(stream: TcpStream, commands: SyncSender<EngineCommand>, hub: Arc<PanelHub>) {
    let _ = stream.set_nodelay(true);
    let _ = stream.set_read_timeout(Some(IO_TIMEOUT));
    let _ = stream.set_write_timeout(Some(IO_TIMEOUT));

    let mut reader = match stream.try_clone() {
        Ok(reader) => reader,
        Err(error) => {
            let _ = write_error(&stream, 500, &format!("cannot read request: {error}"));
            return;
        }
    };

    let request = match read_request(&mut reader) {
        Ok(request) => request,
        Err(error) => {
            let _ = write_error(&stream, error.status, &error.message);
            return;
        }
    };

    if let Err(error) = route(&stream, request, commands, hub) {
        let _ = write_error(&stream, error.status, &error.message);
    }
}

fn route(
    stream: &TcpStream,
    request: HttpRequest,
    commands: SyncSender<EngineCommand>,
    hub: Arc<PanelHub>,
) -> Result<(), HttpError> {
    match select_route(&request.method, &request.path)? {
        Route::Page => write_response(
            stream,
            200,
            "text/html; charset=utf-8",
            html::PAGE.as_bytes(),
        )
        .map_err(io_error),
        Route::State => {
            let body = serde_json::to_vec(&hub.snapshot()).map_err(|error| {
                HttpError::new(500, format!("state serialization failed: {error}"))
            })?;
            write_response(stream, 200, "application/json; charset=utf-8", &body).map_err(io_error)
        }
        Route::Command => execute_http_command(stream, &request.body, commands),
        Route::Events => {
            stream_events(stream, hub).map_err(io_error)?;
            Ok(())
        }
        Route::Favicon => write_empty(stream, 204).map_err(io_error),
    }
}

fn execute_http_command(
    stream: &TcpStream,
    body: &[u8],
    commands: SyncSender<EngineCommand>,
) -> Result<(), HttpError> {
    let action = parse_command_body(body)?;
    let (reply_sender, reply_receiver) = mpsc::channel();
    commands
        .try_send(EngineCommand {
            action,
            reply: reply_sender,
        })
        .map_err(|error| match error {
            TrySendError::Full(_) => HttpError::new(503, "panel engine command queue is full"),
            TrySendError::Disconnected(_) => HttpError::new(503, "panel engine is unavailable"),
        })?;

    let result =
        reply_receiver
            .recv_timeout(COMMAND_WAIT_TIMEOUT)
            .map_err(|error| match error {
                mpsc::RecvTimeoutError::Timeout => {
                    HttpError::new(504, "panel engine command timed out")
                }
                mpsc::RecvTimeoutError::Disconnected => {
                    HttpError::new(503, "panel engine disconnected before replying")
                }
            })?;

    let status = if result.is_engine_failure() { 502 } else { 200 };
    let body = serde_json::to_vec(&result)
        .map_err(|error| HttpError::new(500, format!("command serialization failed: {error}")))?;
    write_response(stream, status, "application/json; charset=utf-8", &body).map_err(io_error)
}

fn stream_events(mut stream: &TcpStream, hub: Arc<PanelHub>) -> io::Result<()> {
    let subscriber = hub.subscribe();
    write!(
        stream,
        "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: keep-alive\r\n{}",
        SECURITY_HEADERS
    )?;
    stream.write_all(b"X-Accel-Buffering: no\r\n\r\n")?;
    stream.flush()?;

    loop {
        match subscriber.recv_timeout(SSE_HEARTBEAT) {
            Ok(event) => {
                let data = serde_json::to_string(&event).map_err(io::Error::other)?;
                write!(stream, "event: log\ndata: {data}\n\n")?;
                stream.flush()?;
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                stream.write_all(b": heartbeat\n\n")?;
                stream.flush()?;
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => return Ok(()),
        }
    }
}

fn parse_command_body(body: &[u8]) -> Result<PanelAction, HttpError> {
    let command: CommandBody = serde_json::from_slice(body)
        .map_err(|error| HttpError::new(400, format!("invalid command JSON: {error}")))?;
    PanelAction::parse(command.action.trim())
        .map_err(|error| HttpError::new(400, format!("invalid command: {error}")))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CommandBody {
    action: String,
}

#[derive(Debug)]
struct HttpRequest {
    method: String,
    path: String,
    body: Vec<u8>,
}

#[derive(Debug, PartialEq, Eq)]
struct RequestHead {
    method: String,
    path: String,
    headers: BTreeMap<String, String>,
}

impl RequestHead {
    fn content_length(&self) -> Result<usize, HttpError> {
        if self.headers.contains_key("transfer-encoding") {
            return Err(HttpError::new(400, "Transfer-Encoding is not supported"));
        }
        let Some(value) = self.headers.get("content-length") else {
            return Ok(0);
        };
        let length = value
            .parse::<usize>()
            .map_err(|_| HttpError::new(400, "invalid Content-Length"))?;
        if length > MAX_BODY_BYTES {
            return Err(HttpError::new(413, "request body exceeds 8 KiB"));
        }
        Ok(length)
    }
}

fn read_request(reader: &mut impl Read) -> Result<HttpRequest, HttpError> {
    let (head_bytes, body_prefix) = read_head(reader)?;
    let head = parse_request_head(&head_bytes)?;
    let content_length = head.content_length()?;
    let body = read_body(reader, &body_prefix, content_length)?;
    Ok(HttpRequest {
        method: head.method,
        path: head.path,
        body,
    })
}

fn read_head(reader: &mut impl Read) -> Result<(Vec<u8>, Vec<u8>), HttpError> {
    let mut buffer = Vec::new();
    let mut chunk = [0_u8; 4096];

    loop {
        let read = reader
            .read(&mut chunk)
            .map_err(|error| io_read_error("cannot read request", error))?;
        if read == 0 {
            return Err(HttpError::new(
                400,
                "request ended before headers completed",
            ));
        }
        buffer.extend_from_slice(&chunk[..read]);

        if let Some(header_end) = find_header_end(&buffer) {
            if header_end > MAX_HEADER_BYTES {
                return Err(HttpError::new(431, "request headers exceed 16 KiB"));
            }
            let body_prefix = buffer.split_off(header_end + 4);
            buffer.truncate(header_end);
            return Ok((buffer, body_prefix));
        }
        if buffer.len() > MAX_HEADER_BYTES {
            return Err(HttpError::new(431, "request headers exceed 16 KiB"));
        }
    }
}

fn read_body(
    reader: &mut impl Read,
    body_prefix: &[u8],
    content_length: usize,
) -> Result<Vec<u8>, HttpError> {
    let mut body = Vec::with_capacity(content_length);
    let prefix_length = body_prefix.len().min(content_length);
    body.extend_from_slice(&body_prefix[..prefix_length]);

    while body.len() < content_length {
        let remaining = content_length - body.len();
        let mut limited = reader.take(remaining as u64);
        let read = limited
            .read_to_end(&mut body)
            .map_err(|error| io_read_error("cannot read request body", error))?;
        if read == 0 {
            return Err(HttpError::new(
                400,
                "request body is shorter than Content-Length",
            ));
        }
    }
    Ok(body)
}

fn find_header_end(bytes: &[u8]) -> Option<usize> {
    bytes.windows(4).position(|window| window == b"\r\n\r\n")
}

fn parse_request_head(bytes: &[u8]) -> Result<RequestHead, HttpError> {
    let head = std::str::from_utf8(bytes)
        .map_err(|_| HttpError::new(400, "request headers must be UTF-8"))?;
    let mut lines = head.split("\r\n");
    let request_line = lines
        .next()
        .ok_or_else(|| HttpError::new(400, "missing request line"))?;
    let mut request_parts = request_line.split(' ');
    let method = request_parts
        .next()
        .filter(|value| !value.is_empty())
        .ok_or_else(|| HttpError::new(400, "missing HTTP method"))?;
    let path = request_parts
        .next()
        .filter(|value| value.starts_with('/'))
        .ok_or_else(|| HttpError::new(400, "invalid HTTP request target"))?;
    let version = request_parts
        .next()
        .ok_or_else(|| HttpError::new(400, "missing HTTP version"))?;
    if request_parts.next().is_some() || !matches!(version, "HTTP/1.0" | "HTTP/1.1") {
        return Err(HttpError::new(400, "invalid HTTP request line"));
    }
    if method.bytes().any(|byte| !byte.is_ascii_uppercase()) {
        return Err(HttpError::new(400, "HTTP method must be uppercase ASCII"));
    }

    let mut headers = BTreeMap::new();
    for line in lines {
        if line.is_empty() {
            continue;
        }
        if line.starts_with([' ', '\t']) {
            return Err(HttpError::new(400, "folded HTTP headers are not supported"));
        }
        let (name, value) = line
            .split_once(':')
            .ok_or_else(|| HttpError::new(400, "malformed HTTP header"))?;
        if !valid_header_name(name) {
            return Err(HttpError::new(400, "invalid HTTP header name"));
        }
        let name = name.to_ascii_lowercase();
        if headers.contains_key(&name) {
            return Err(HttpError::new(400, "duplicate HTTP header"));
        }
        headers.insert(name, value.trim().to_string());
    }

    Ok(RequestHead {
        method: method.to_string(),
        path: path.split('?').next().unwrap_or(path).to_string(),
        headers,
    })
}

fn valid_header_name(name: &str) -> bool {
    !name.is_empty()
        && name.bytes().all(|byte| {
            byte.is_ascii_alphanumeric()
                || matches!(
                    byte,
                    b'!' | b'#'
                        | b'$'
                        | b'%'
                        | b'&'
                        | b'\''
                        | b'*'
                        | b'+'
                        | b'-'
                        | b'.'
                        | b'^'
                        | b'_'
                        | b'`'
                        | b'|'
                        | b'~'
                )
        })
}

fn write_response(
    mut stream: &TcpStream,
    status: u16,
    content_type: &str,
    body: &[u8],
) -> io::Result<()> {
    write!(
        stream,
        "HTTP/1.1 {status} {}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n{}",
        reason_phrase(status),
        body.len(),
        SECURITY_HEADERS
    )?;
    stream.write_all(b"\r\n")?;
    stream.write_all(body)?;
    stream.flush()
}

fn write_empty(mut stream: &TcpStream, status: u16) -> io::Result<()> {
    write!(
        stream,
        "HTTP/1.1 {status} {}\r\nContent-Length: 0\r\nConnection: close\r\n{}\r\n",
        reason_phrase(status),
        SECURITY_HEADERS
    )?;
    stream.flush()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Route {
    Page,
    State,
    Command,
    Events,
    Favicon,
}

fn select_route(method: &str, path: &str) -> Result<Route, HttpError> {
    let (allowed_method, route) = match path {
        "/" => ("GET", Route::Page),
        "/api/state" => ("GET", Route::State),
        "/api/command" => ("POST", Route::Command),
        "/api/events" => ("GET", Route::Events),
        "/favicon.ico" => ("GET", Route::Favicon),
        _ => return Err(HttpError::new(404, "not found")),
    };
    if method == allowed_method {
        Ok(route)
    } else {
        Err(HttpError::new(405, "method not allowed"))
    }
}

fn write_error(stream: &TcpStream, status: u16, message: &str) -> io::Result<()> {
    let body = serde_json::to_vec(&json!({ "ok": false, "error": message }))
        .unwrap_or_else(|_| b"{\"ok\":false,\"error\":\"internal error\"}".to_vec());
    write_response(stream, status, "application/json; charset=utf-8", &body)
}

fn reason_phrase(status: u16) -> &'static str {
    match status {
        200 => "OK",
        204 => "No Content",
        400 => "Bad Request",
        404 => "Not Found",
        405 => "Method Not Allowed",
        413 => "Payload Too Large",
        431 => "Request Header Fields Too Large",
        500 => "Internal Server Error",
        502 => "Bad Gateway",
        503 => "Service Unavailable",
        504 => "Gateway Timeout",
        _ => "Error",
    }
}

#[derive(Debug)]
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

fn io_error(error: io::Error) -> HttpError {
    HttpError::new(500, format!("HTTP write failed: {error}"))
}

fn io_read_error(context: &str, error: io::Error) -> HttpError {
    if matches!(error.kind(), ErrorKind::TimedOut | ErrorKind::WouldBlock) {
        HttpError::new(408, "request read timed out")
    } else {
        HttpError::new(400, format!("{context}: {error}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::panel::engine::CommandResult;
    use std::io::Cursor;

    fn post_request(headers: &str, body: &[u8]) -> Vec<u8> {
        let mut request =
            format!("POST /api/command HTTP/1.1\r\nHost: localhost\r\n{headers}\r\n").into_bytes();
        request.extend_from_slice(body);
        request
    }

    #[test]
    fn parses_bounded_post_request() {
        let body = br#"{"action":"jog"}"#;
        let raw = post_request(&format!("Content-Length: {}\r\n", body.len()), body);
        let mut cursor = Cursor::new(raw);
        let request = read_request(&mut cursor).unwrap();
        assert_eq!(request.method, "POST");
        assert_eq!(request.path, "/api/command");
        assert_eq!(request.body, body);
    }

    #[test]
    fn parses_query_string_out_of_route_path() {
        let raw = b"GET /api/state?probe=1 HTTP/1.1\r\nHost: localhost\r\n\r\n";
        let head = parse_request_head(&raw[..raw.len() - 4]).unwrap();
        assert_eq!(head.path, "/api/state");
    }

    #[test]
    fn rejects_ambiguous_or_unsupported_framing() {
        for raw in [
            b"POST / HTTP/1.1\r\nContent-Length: 1\r\nContent-Length: 2\r\n\r\nx".as_slice(),
            b"POST / HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\n0\r\n\r\n".as_slice(),
        ] {
            let mut cursor = Cursor::new(raw);
            assert!(read_request(&mut cursor).is_err());
        }
    }

    #[test]
    fn rejects_non_utf8_headers() {
        let raw = b"GET / HTTP/1.1\r\nX-Test: \xff\r\n\r\n";
        let head_end = find_header_end(raw).unwrap();
        assert!(parse_request_head(&raw[..head_end]).is_err());
    }

    #[test]
    fn rejects_oversized_headers_and_body_declarations() {
        let mut oversized_head = b"GET / HTTP/1.1\r\nX-Fill: ".to_vec();
        oversized_head.extend(std::iter::repeat_n(b'a', MAX_HEADER_BYTES));
        oversized_head.extend_from_slice(b"\r\n\r\n");
        assert_eq!(
            read_request(&mut Cursor::new(oversized_head))
                .unwrap_err()
                .status,
            431
        );

        let body = vec![b'x'; MAX_BODY_BYTES + 1];
        let too_large = post_request(&format!("Content-Length: {}\r\n", body.len()), &body);
        assert_eq!(
            read_request(&mut Cursor::new(too_large))
                .unwrap_err()
                .status,
            413
        );
    }

    #[test]
    fn command_json_requires_only_a_known_action() {
        assert_eq!(
            parse_command_body(br#"{"action":"download"}"#).unwrap(),
            PanelAction::Download
        );
        assert!(parse_command_body(br#"{"action":"jog","extra":true}"#).is_err());
        assert!(parse_command_body(br#"{"action":"unknown"}"#).is_err());
        assert!(parse_command_body(br#"{"action":1}"#).is_err());
    }

    #[test]
    fn command_result_preserves_protocol_errors_as_http_success() {
        let result = CommandResult {
            action: "start".to_string(),
            ok: false,
            request_id: Some(4),
            response: Some(iot_proto_core::Response::err(
                4,
                iot_proto_core::ProtoError::new(
                    iot_proto_core::ErrorKind::BadParams,
                    "load a job first",
                ),
            )),
            event_count: 0,
            error: None,
        };
        assert!(!result.is_engine_failure());
    }

    #[test]
    fn known_paths_reject_wrong_methods_with_405() {
        assert_eq!(select_route("POST", "/api/state").unwrap_err().status, 405);
        assert_eq!(select_route("GET", "/api/command").unwrap_err().status, 405);
        assert_eq!(select_route("DELETE", "/").unwrap_err().status, 405);
        assert_eq!(select_route("GET", "/missing").unwrap_err().status, 404);
    }
}
