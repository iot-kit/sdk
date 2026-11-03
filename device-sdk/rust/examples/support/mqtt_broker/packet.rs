use std::io::{self, ErrorKind, Read, Write};
use std::net::TcpStream;
use std::sync::atomic::{AtomicBool, Ordering};

const MAX_PACKET_BYTES: usize = 16 * 1024 * 1024;

pub(crate) enum Packet {
    Connect {
        client_id: String,
    },
    Subscribe {
        packet_id: u16,
        filters: Vec<(String, u8)>,
    },
    Publish {
        topic: String,
        payload: Vec<u8>,
        qos: u8,
        packet_id: Option<u16>,
    },
    PubAck,
    PingReq,
    Disconnect,
    Other,
}

pub(crate) fn read_packet(stream: &mut TcpStream, stop: &AtomicBool) -> io::Result<Option<Packet>> {
    let Some(first) = read_byte(stream, stop)? else {
        return Ok(None);
    };
    let body_len = read_remaining_len(stream, stop)?;
    if body_len > MAX_PACKET_BYTES {
        return Err(invalid_data("MQTT packet exceeds mock broker limit"));
    }

    let mut body = vec![0; body_len];
    if !read_exact_interruptible(stream, &mut body, stop)? {
        return Ok(None);
    }
    parse_packet(first, &body).map(Some)
}

pub(crate) fn encode_connack(accepted: bool) -> Vec<u8> {
    let code = if accepted { 0 } else { 5 };
    encode_packet(0x20, &[0, code])
}

pub(crate) fn encode_suback(packet_id: u16, return_codes: &[u8]) -> Vec<u8> {
    let mut body = Vec::with_capacity(2 + return_codes.len());
    body.extend_from_slice(&packet_id.to_be_bytes());
    body.extend_from_slice(return_codes);
    encode_packet(0x90, &body)
}

pub(crate) fn encode_puback(packet_id: u16) -> Vec<u8> {
    encode_packet(0x40, &packet_id.to_be_bytes())
}

pub(crate) fn encode_publish(
    topic: &str,
    payload: &[u8],
    qos: u8,
    packet_id: u16,
) -> io::Result<Vec<u8>> {
    if qos != 1 {
        return Err(invalid_input("mock broker only publishes QoS 1"));
    }
    let topic_len =
        u16::try_from(topic.len()).map_err(|_| invalid_input("MQTT topic exceeds u16 length"))?;
    let mut body = Vec::with_capacity(2 + topic.len() + 2 + payload.len());
    body.extend_from_slice(&topic_len.to_be_bytes());
    body.extend_from_slice(topic.as_bytes());
    body.extend_from_slice(&packet_id.to_be_bytes());
    body.extend_from_slice(payload);
    Ok(encode_packet(0x32, &body))
}

pub(crate) fn encode_pingresp() -> Vec<u8> {
    encode_packet(0xd0, &[])
}

pub(crate) fn write_packet(stream: &mut TcpStream, packet: &[u8]) -> io::Result<()> {
    stream.write_all(packet)
}

fn read_byte(stream: &mut TcpStream, stop: &AtomicBool) -> io::Result<Option<u8>> {
    loop {
        if stop.load(Ordering::Relaxed) {
            return Ok(None);
        }
        let mut byte = [0];
        match stream.read(&mut byte) {
            Ok(0) => return Ok(None),
            Ok(_) => return Ok(Some(byte[0])),
            Err(error) if is_retryable(&error) => continue,
            Err(error) => return Err(error),
        }
    }
}

fn read_remaining_len(stream: &mut TcpStream, stop: &AtomicBool) -> io::Result<usize> {
    let mut value = 0usize;
    let mut multiplier = 1usize;
    for _ in 0..4 {
        let byte = read_byte(stream, stop)?
            .ok_or_else(|| io::Error::new(ErrorKind::UnexpectedEof, "truncated MQTT length"))?;
        value = value
            .checked_add(usize::from(byte & 0x7f) * multiplier)
            .ok_or_else(|| invalid_data("MQTT length overflow"))?;
        if byte & 0x80 == 0 {
            return Ok(value);
        }
        multiplier = multiplier
            .checked_mul(128)
            .ok_or_else(|| invalid_data("MQTT length multiplier overflow"))?;
    }
    Err(invalid_data("MQTT remaining length exceeds four bytes"))
}

fn read_exact_interruptible(
    stream: &mut TcpStream,
    buffer: &mut [u8],
    stop: &AtomicBool,
) -> io::Result<bool> {
    let mut filled = 0;
    while filled < buffer.len() {
        if stop.load(Ordering::Relaxed) {
            return Ok(false);
        }
        match stream.read(&mut buffer[filled..]) {
            Ok(0) => return Ok(false),
            Ok(read) => filled += read,
            Err(error) if is_retryable(&error) => continue,
            Err(error) => return Err(error),
        }
    }
    Ok(true)
}

fn parse_packet(first: u8, body: &[u8]) -> io::Result<Packet> {
    match first >> 4 {
        1 => parse_connect(body),
        3 => parse_publish(first, body),
        4 => Ok(Packet::PubAck),
        8 => parse_subscribe(body),
        12 => Ok(Packet::PingReq),
        14 => Ok(Packet::Disconnect),
        _ => Ok(Packet::Other),
    }
}

fn parse_connect(body: &[u8]) -> io::Result<Packet> {
    let mut cursor = Cursor::new(body);
    let protocol = cursor.take_string()?;
    let level = cursor.take_u8()?;
    let flags = cursor.take_u8()?;
    let _keep_alive = cursor.take_u16()?;
    if protocol != "MQTT" || level != 4 {
        return Err(invalid_data("mock broker expects MQTT 3.1.1"));
    }

    let client_id = cursor.take_string()?;
    if flags & 0x04 != 0 {
        let _will_topic = cursor.take_string()?;
        let _will_payload = cursor.take_binary()?;
    }
    if flags & 0x80 != 0 {
        let _username = cursor.take_string()?;
    }
    if flags & 0x40 != 0 {
        let _password = cursor.take_binary()?;
    }
    Ok(Packet::Connect { client_id })
}

fn parse_subscribe(body: &[u8]) -> io::Result<Packet> {
    let mut cursor = Cursor::new(body);
    let packet_id = cursor.take_u16()?;
    let mut filters = Vec::new();
    while cursor.remaining() > 0 {
        let topic = cursor.take_string()?;
        let qos = cursor.take_u8()? & 0x03;
        if qos > 2 {
            return Err(invalid_data("invalid MQTT subscription QoS"));
        }
        filters.push((topic, qos));
    }
    if filters.is_empty() {
        return Err(invalid_data("MQTT subscribe has no filters"));
    }
    Ok(Packet::Subscribe { packet_id, filters })
}

fn parse_publish(first: u8, body: &[u8]) -> io::Result<Packet> {
    let qos = (first >> 1) & 0x03;
    if qos > 1 {
        return Err(invalid_data("mock broker does not support QoS 2"));
    }
    let mut cursor = Cursor::new(body);
    let topic = cursor.take_string()?;
    let packet_id = if qos == 1 {
        Some(cursor.take_u16()?)
    } else {
        None
    };
    let payload = body[cursor.position..].to_vec();
    Ok(Packet::Publish {
        topic,
        payload,
        qos,
        packet_id,
    })
}

fn encode_packet(first: u8, body: &[u8]) -> Vec<u8> {
    let mut packet = Vec::with_capacity(1 + 4 + body.len());
    packet.push(first);
    encode_remaining_len(body.len(), &mut packet);
    packet.extend_from_slice(body);
    packet
}

fn encode_remaining_len(mut value: usize, output: &mut Vec<u8>) {
    loop {
        let mut byte = (value % 128) as u8;
        value /= 128;
        if value > 0 {
            byte |= 0x80;
        }
        output.push(byte);
        if value == 0 {
            break;
        }
    }
}

fn is_retryable(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        ErrorKind::Interrupted | ErrorKind::WouldBlock | ErrorKind::TimedOut
    )
}

fn invalid_data(message: &'static str) -> io::Error {
    io::Error::new(ErrorKind::InvalidData, message)
}

fn invalid_input(message: &'static str) -> io::Error {
    io::Error::new(ErrorKind::InvalidInput, message)
}

struct Cursor<'a> {
    body: &'a [u8],
    position: usize,
}

impl<'a> Cursor<'a> {
    fn new(body: &'a [u8]) -> Self {
        Self { body, position: 0 }
    }

    fn remaining(&self) -> usize {
        self.body.len().saturating_sub(self.position)
    }

    fn take_u8(&mut self) -> io::Result<u8> {
        let byte = *self
            .body
            .get(self.position)
            .ok_or_else(|| invalid_data("truncated MQTT packet"))?;
        self.position += 1;
        Ok(byte)
    }

    fn take_u16(&mut self) -> io::Result<u16> {
        let bytes = self.take(2)?;
        Ok(u16::from_be_bytes([bytes[0], bytes[1]]))
    }

    fn take_string(&mut self) -> io::Result<String> {
        let bytes = self.take_binary()?;
        String::from_utf8(bytes).map_err(|_| invalid_data("MQTT string is not UTF-8"))
    }

    fn take_binary(&mut self) -> io::Result<Vec<u8>> {
        let length = usize::from(self.take_u16()?);
        Ok(self.take(length)?.to_vec())
    }

    fn take(&mut self, length: usize) -> io::Result<&'a [u8]> {
        let end = self
            .position
            .checked_add(length)
            .ok_or_else(|| invalid_data("MQTT field length overflow"))?;
        let bytes = self
            .body
            .get(self.position..end)
            .ok_or_else(|| invalid_data("truncated MQTT field"))?;
        self.position = end;
        Ok(bytes)
    }
}
