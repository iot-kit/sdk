use alloc::vec::Vec;

use serde::de::DeserializeOwned;
use serde::Serialize;

use crate::error::{SdkError, SdkErrorKind};
use crate::MAX_MESSAGE_BYTES;

pub const MAX_IPC_PACKET_BYTES: usize = MAX_MESSAGE_BYTES;

pub fn encode_packet<T: Serialize>(value: &T) -> Result<Vec<u8>, SdkError> {
    let payload = serde_json::to_vec(value).map_err(|error| {
        SdkError::new(
            SdkErrorKind::InvalidJson,
            alloc::format!("IPC JSON encode failed: {error}"),
        )
    })?;
    if payload.len() > MAX_IPC_PACKET_BYTES {
        return Err(SdkError::new(
            SdkErrorKind::IpcTooLarge,
            alloc::format!(
                "IPC payload is {} bytes; maximum is {}",
                payload.len(),
                MAX_IPC_PACKET_BYTES
            ),
        ));
    }
    let length = u32::try_from(payload.len())
        .map_err(|_| SdkError::new(SdkErrorKind::IpcTooLarge, "IPC length does not fit in u32"))?;
    let mut packet = Vec::with_capacity(4 + payload.len());
    packet.extend_from_slice(&length.to_be_bytes());
    packet.extend_from_slice(&payload);
    Ok(packet)
}

pub fn decode_packet<T: DeserializeOwned>(packet: &[u8]) -> Result<T, SdkError> {
    if packet.len() < 4 {
        return Err(SdkError::new(
            SdkErrorKind::IpcTruncated,
            "IPC packet is shorter than the u32 length header",
        ));
    }
    let mut header = [0_u8; 4];
    header.copy_from_slice(&packet[..4]);
    let declared = u32::from_be_bytes(header) as usize;
    if declared > MAX_IPC_PACKET_BYTES {
        return Err(SdkError::new(
            SdkErrorKind::IpcTooLarge,
            alloc::format!(
                "IPC header declares {declared} bytes; maximum is {MAX_IPC_PACKET_BYTES}"
            ),
        ));
    }
    let available = packet.len() - 4;
    if declared > available {
        return Err(SdkError::new(
            SdkErrorKind::IpcTruncated,
            alloc::format!("IPC declares {declared} bytes but only {available} are available"),
        ));
    }
    if declared < available {
        return Err(SdkError::new(
            SdkErrorKind::IpcInvalidLength,
            alloc::format!("IPC declares {declared} bytes but contains {available}"),
        ));
    }
    serde_json::from_slice(&packet[4..]).map_err(|error| {
        SdkError::new(
            SdkErrorKind::InvalidJson,
            alloc::format!("IPC JSON decode failed: {error}"),
        )
    })
}

#[cfg(feature = "std")]
pub fn write_packet<W: std::io::Write, T: Serialize>(
    writer: &mut W,
    value: &T,
) -> Result<(), SdkError> {
    let packet = encode_packet(value)?;
    writer.write_all(&packet).map_err(|error| {
        SdkError::new(
            SdkErrorKind::Io,
            alloc::format!("IPC write failed: {error}"),
        )
    })
}

#[cfg(feature = "std")]
pub fn read_packet<R: std::io::Read, T: DeserializeOwned>(reader: &mut R) -> Result<T, SdkError> {
    let mut header = [0_u8; 4];
    reader.read_exact(&mut header).map_err(|error| {
        SdkError::new(
            SdkErrorKind::IpcTruncated,
            alloc::format!("IPC length header read failed: {error}"),
        )
    })?;
    let declared = u32::from_be_bytes(header) as usize;
    if declared > MAX_IPC_PACKET_BYTES {
        return Err(SdkError::new(
            SdkErrorKind::IpcTooLarge,
            alloc::format!(
                "IPC header declares {declared} bytes; maximum is {MAX_IPC_PACKET_BYTES}"
            ),
        ));
    }
    let mut payload = alloc::vec![0_u8; declared];
    reader.read_exact(&mut payload).map_err(|error| {
        SdkError::new(
            SdkErrorKind::IpcTruncated,
            alloc::format!("IPC payload read failed: {error}"),
        )
    })?;
    serde_json::from_slice(&payload).map_err(|error| {
        SdkError::new(
            SdkErrorKind::InvalidJson,
            alloc::format!("IPC JSON decode failed: {error}"),
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    #[test]
    fn packet_roundtrip() {
        let value = json!({ "handle": 1, "method": "device.jog.start" });
        let packet = encode_packet(&value).unwrap();
        let decoded: Value = decode_packet(&packet).unwrap();
        assert_eq!(decoded, value);
    }

    #[test]
    fn truncated_and_invalid_packets_are_structured_errors() {
        let short = decode_packet::<Value>(&[0, 0]).unwrap_err();
        assert_eq!(short.kind, SdkErrorKind::IpcTruncated);

        let short_payload = decode_packet::<Value>(&[0, 0, 0, 3, b'{']).unwrap_err();
        assert_eq!(short_payload.kind, SdkErrorKind::IpcTruncated);

        let invalid = decode_packet::<Value>(&[0, 0, 0, 1, b'{']).unwrap_err();
        assert_eq!(invalid.kind, SdkErrorKind::InvalidJson);

        let trailing = decode_packet::<Value>(&[0, 0, 0, 1, b'{', b'}']).unwrap_err();
        assert_eq!(trailing.kind, SdkErrorKind::IpcInvalidLength);

        let too_large = decode_packet::<Value>(&[0, 128, 0, 1]).unwrap_err();
        assert_eq!(too_large.kind, SdkErrorKind::IpcTooLarge);
    }

    #[cfg(feature = "std")]
    #[test]
    fn read_write_packet_roundtrip_and_short_read() {
        let mut bytes = Vec::new();
        write_packet(&mut bytes, &json!({ "ok": true })).unwrap();
        let decoded: Value = read_packet(&mut bytes.as_slice()).unwrap();
        assert_eq!(decoded, json!({ "ok": true }));

        let mut truncated = &bytes[..bytes.len() - 1];
        let error = read_packet::<_, Value>(&mut truncated).unwrap_err();
        assert_eq!(error.kind, SdkErrorKind::IpcTruncated);
    }
}
