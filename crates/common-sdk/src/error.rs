//! SDK structured errors.
//!
//! Errors are values, never panics, and never contain credentials.
//! Protocol errors remain owned by `iot-proto-core`.

use alloc::string::String;
use core::fmt;

use serde::{Deserialize, Serialize};

use crate::topic::IdError;

/// Transport failure category.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TransportErrorKind {
    InvalidConfig,
    Connect,
    Unavailable,
    Send,
    Receive,
    Close,
    Disconnected,
    Closed,
    FrameEncode,
    FrameDecode,
    PayloadTooLarge,
    TargetUnavailable,
    Internal,
}

/// Structured transport error. Messages must never contain credentials.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TransportError {
    pub kind: TransportErrorKind,
    pub message: String,
}

impl TransportError {
    pub fn new(kind: TransportErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
        }
    }
}

impl fmt::Display for TransportError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{:?}: {}", self.kind, self.message)
    }
}

#[cfg(feature = "std")]
impl std::error::Error for TransportError {}

/// SDK failure category.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SdkErrorKind {
    Transport,
    Protocol,
    InvalidFrame,
    InvalidJson,
    InvalidId,
    RequestIdExhausted,
    UnexpectedRequestId,
    PayloadTooLarge,
    IpcTooLarge,
    IpcTruncated,
    IpcInvalidLength,
    Io,
    Disconnected,
    Closed,
    UnknownDevice,
    DuplicateClose,
    DeviceHandleExhausted,
    UnsupportedInboundRequest,
}

/// Unified SDK error.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SdkError {
    pub kind: SdkErrorKind,
    pub message: String,
}

impl SdkError {
    pub fn new(kind: SdkErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
        }
    }

    pub fn invalid_frame(message: impl Into<String>) -> Self {
        Self::new(SdkErrorKind::InvalidFrame, message)
    }

    pub fn disconnected(message: impl Into<String>) -> Self {
        Self::new(SdkErrorKind::Disconnected, message)
    }

    pub fn payload_too_large(actual: usize, maximum: usize) -> Self {
        Self::new(
            SdkErrorKind::PayloadTooLarge,
            alloc::format!("payload is {actual} bytes; maximum is {maximum}"),
        )
    }
}

impl fmt::Display for SdkError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{:?}: {}", self.kind, self.message)
    }
}

#[cfg(feature = "std")]
impl std::error::Error for SdkError {}

impl From<TransportError> for SdkError {
    fn from(error: TransportError) -> Self {
        let kind = match error.kind {
            TransportErrorKind::Disconnected => SdkErrorKind::Disconnected,
            TransportErrorKind::Closed => SdkErrorKind::Closed,
            _ => SdkErrorKind::Transport,
        };
        Self::new(kind, error.message)
    }
}

impl From<iot_proto_core::ProtoError> for SdkError {
    fn from(error: iot_proto_core::ProtoError) -> Self {
        Self::new(SdkErrorKind::Protocol, error.message)
    }
}

impl From<IdError> for SdkError {
    fn from(error: IdError) -> Self {
        let message = match error {
            IdError::Empty => "id must not be empty",
            IdError::TooLong => "id exceeds 128 characters",
            IdError::IllegalChar => "id contains a character outside A-Za-z0-9._:-",
            IdError::EdgeWhitespace => "id must not have leading or trailing whitespace",
        };
        Self::new(SdkErrorKind::InvalidId, message)
    }
}
