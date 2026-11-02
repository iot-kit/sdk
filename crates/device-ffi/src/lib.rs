//! C ABI for the iot-kit virtual device.
//!
//! The ABI transports complete Frame JSON values. It does not expose protocol
//! messages, Rust types, transport implementations, or business-specific APIs.

#![cfg_attr(not(feature = "std"), no_std)]

#[cfg(not(any(feature = "alloc", feature = "std")))]
compile_error!("iot-device-ffi requires the alloc feature");

extern crate alloc;

use alloc::boxed::Box;
use alloc::collections::VecDeque;
use alloc::format;
use alloc::rc::Rc;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::cell::RefCell;
use core::ptr;
use core::str;

use iot_common::{
    validate_id, ReconnectPolicy, SdkError, Session, Transport, TransportError, TransportErrorKind,
    MAX_MESSAGE_BYTES,
};
use iot_device::{DeviceRuntime, VirtualIo};
use iot_proto_core::{Addr, Frame};
use serde::Deserialize;

#[cfg(not(feature = "std"))]
mod freestanding {
    use core::alloc::{GlobalAlloc, Layout};
    use core::ffi::c_void;
    use core::panic::PanicInfo;
    use core::ptr;

    const MALLOC_MAX_ALIGN: usize = 16;

    struct CAllocator;

    unsafe impl GlobalAlloc for CAllocator {
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            if layout.align() > MALLOC_MAX_ALIGN {
                return ptr::null_mut();
            }
            unsafe { malloc(layout.size().max(1)) }.cast()
        }

        unsafe fn dealloc(&self, pointer: *mut u8, _layout: Layout) {
            unsafe { free(pointer.cast()) };
        }
    }

    #[global_allocator]
    static ALLOCATOR: CAllocator = CAllocator;

    #[panic_handler]
    fn panic(_info: &PanicInfo<'_>) -> ! {
        unsafe { abort() }
    }

    unsafe extern "C" {
        fn malloc(size: usize) -> *mut c_void;
        fn free(pointer: *mut c_void);
        fn abort() -> !;
    }
}

const MAX_CONFIG_BYTES: usize = 64 * 1024;
const MAX_QUEUED_BYTES: usize = MAX_MESSAGE_BYTES.saturating_mul(2);

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IotDeviceStatus {
    Ok = 0,
    InvalidArgument = 1,
    InvalidConfig = 2,
    InvalidFrame = 3,
    QueueFull = 4,
    SdkError = 5,
    Panic = 6,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IotDeviceBytes {
    pub data: *mut u8,
    pub len: usize,
}

impl IotDeviceBytes {
    const EMPTY: Self = Self {
        data: ptr::null_mut(),
        len: 0,
    };
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IotDeviceError {
    pub code: IotDeviceStatus,
    pub message: IotDeviceBytes,
}

impl IotDeviceError {
    const OK: Self = Self {
        code: IotDeviceStatus::Ok,
        message: IotDeviceBytes::EMPTY,
    };
}

pub struct IotDevice {
    inner: HostDevice,
}

#[derive(Debug)]
struct DeviceConfig {
    device_id: String,
    target: Addr,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DeviceConfigJson {
    device_id: String,
    target: Addr,
}

struct HostDevice {
    runtime: DeviceRuntime<VirtualIo>,
    queue: Rc<RefCell<QueueState>>,
}

impl HostDevice {
    fn new(config: DeviceConfig) -> Result<Self, FfiError> {
        let local = Addr::new("device", config.device_id);
        let queue = Rc::new(RefCell::new(QueueState::new()));
        let transport = QueueTransport::new(Rc::clone(&queue));
        let session = Session::new(
            local,
            config.target,
            Box::new(transport),
            ReconnectPolicy::default(),
        );
        let mut runtime =
            DeviceRuntime::new(session, iot_proto_classical::router(), VirtualIo::new());
        runtime.connect().map_err(FfiError::from_sdk)?;
        Ok(Self { runtime, queue })
    }

    fn feed_frame(&mut self, frame_json: &[u8]) -> Result<(), FfiError> {
        if frame_json.len() > MAX_MESSAGE_BYTES {
            return Err(FfiError::new(
                IotDeviceStatus::InvalidFrame,
                format!(
                    "inbound frame is {} bytes; maximum is {MAX_MESSAGE_BYTES}",
                    frame_json.len()
                ),
            ));
        }
        let frame_text = str::from_utf8(frame_json).map_err(|error| {
            FfiError::new(
                IotDeviceStatus::InvalidFrame,
                format!("inbound frame is not UTF-8: {error}"),
            )
        })?;
        let frame = Frame::decode(frame_text).map_err(FfiError::from_proto)?;
        let wire_len = frame_wire_len(&frame)?;
        self.queue.borrow_mut().push_rx(frame, wire_len)
    }

    fn tick(&mut self, now_ms: u64) -> Result<(), FfiError> {
        self.runtime
            .session_mut()
            .reconnect_tick(now_ms)
            .map_err(FfiError::from_sdk)?;
        self.runtime.poll_until_idle().map_err(FfiError::from_sdk)?;
        Ok(())
    }

    fn poll_frame(&mut self) -> Result<Option<Vec<u8>>, FfiError> {
        let mut queue = self.queue.borrow_mut();
        let Some(frame) = queue.tx.front() else {
            return Ok(None);
        };
        let encoded = frame.frame.encode().map_err(FfiError::from_proto)?;
        if encoded.len() > MAX_MESSAGE_BYTES {
            return Err(FfiError::new(
                IotDeviceStatus::QueueFull,
                format!(
                    "outbound frame is {} bytes; maximum is {MAX_MESSAGE_BYTES}",
                    encoded.len()
                ),
            ));
        }
        let bytes = encoded.into_bytes();
        queue.pop_tx();
        Ok(Some(bytes))
    }

    fn close(&mut self) {
        let _ = self.runtime.close();
    }
}

struct QueuedFrame {
    frame: Frame,
    wire_len: usize,
}

struct QueueState {
    rx: VecDeque<QueuedFrame>,
    tx: VecDeque<QueuedFrame>,
    queued_bytes: usize,
    connected: bool,
    closed: bool,
}

impl QueueState {
    fn new() -> Self {
        Self {
            rx: VecDeque::new(),
            tx: VecDeque::new(),
            queued_bytes: 0,
            connected: false,
            closed: false,
        }
    }

    fn push_rx(&mut self, frame: Frame, wire_len: usize) -> Result<(), FfiError> {
        if self.closed || !self.connected {
            return Err(FfiError::new(
                IotDeviceStatus::SdkError,
                "inbound transport is not connected",
            ));
        }
        self.reserve(wire_len)?;
        self.rx.push_back(QueuedFrame { frame, wire_len });
        Ok(())
    }

    fn push_tx(&mut self, frame: Frame, wire_len: usize) -> Result<(), TransportError> {
        if self.closed || !self.connected {
            return Err(TransportError::new(
                TransportErrorKind::Disconnected,
                "outbound transport is not connected",
            ));
        }
        if wire_len > MAX_MESSAGE_BYTES {
            return Err(TransportError::new(
                TransportErrorKind::PayloadTooLarge,
                format!("outbound frame is {wire_len} bytes; maximum is {MAX_MESSAGE_BYTES}"),
            ));
        }
        if self.queued_bytes.saturating_add(wire_len) > MAX_QUEUED_BYTES {
            return Err(TransportError::new(
                TransportErrorKind::Unavailable,
                format!("transport queue would exceed {MAX_QUEUED_BYTES} bytes"),
            ));
        }
        self.queued_bytes += wire_len;
        self.tx.push_back(QueuedFrame { frame, wire_len });
        Ok(())
    }

    fn pop_rx(&mut self) -> Option<QueuedFrame> {
        let frame = self.rx.pop_front()?;
        self.queued_bytes = self.queued_bytes.saturating_sub(frame.wire_len);
        Some(frame)
    }

    fn pop_tx(&mut self) -> Option<QueuedFrame> {
        let frame = self.tx.pop_front()?;
        self.queued_bytes = self.queued_bytes.saturating_sub(frame.wire_len);
        Some(frame)
    }

    fn reserve(&mut self, wire_len: usize) -> Result<(), FfiError> {
        if wire_len > MAX_MESSAGE_BYTES {
            return Err(FfiError::new(
                IotDeviceStatus::InvalidFrame,
                format!("inbound frame is {wire_len} bytes; maximum is {MAX_MESSAGE_BYTES}"),
            ));
        }
        if self.queued_bytes.saturating_add(wire_len) > MAX_QUEUED_BYTES {
            return Err(FfiError::new(
                IotDeviceStatus::QueueFull,
                format!("inbound queue would exceed {MAX_QUEUED_BYTES} bytes"),
            ));
        }
        self.queued_bytes += wire_len;
        Ok(())
    }
}

struct QueueTransport {
    state: Rc<RefCell<QueueState>>,
}

impl QueueTransport {
    fn new(state: Rc<RefCell<QueueState>>) -> Self {
        Self { state }
    }
}

impl Transport for QueueTransport {
    fn connect(&mut self) -> Result<(), TransportError> {
        let mut state = self.state.borrow_mut();
        if state.closed {
            return Err(TransportError::new(
                TransportErrorKind::Closed,
                "transport is closed",
            ));
        }
        state.connected = true;
        Ok(())
    }

    fn send_frame(&mut self, frame: Frame) -> Result<(), TransportError> {
        let wire_len = frame
            .encode()
            .map_err(|error| TransportError::new(TransportErrorKind::FrameEncode, error.message))?
            .len();
        self.state.borrow_mut().push_tx(frame, wire_len)
    }

    fn try_recv_frame(&mut self) -> Result<Option<Frame>, TransportError> {
        let mut state = self.state.borrow_mut();
        if state.closed || !state.connected {
            return Err(TransportError::new(
                TransportErrorKind::Disconnected,
                "inbound transport is not connected",
            ));
        }
        Ok(state.pop_rx().map(|queued| queued.frame))
    }

    fn close(&mut self) -> Result<(), TransportError> {
        let mut state = self.state.borrow_mut();
        state.connected = false;
        state.closed = true;
        Ok(())
    }
}

fn frame_wire_len(frame: &Frame) -> Result<usize, FfiError> {
    frame
        .encode()
        .map(|encoded| encoded.len())
        .map_err(FfiError::from_proto)
}

impl DeviceConfig {
    fn parse(config_json: &str) -> Result<Self, FfiError> {
        let parsed: DeviceConfigJson = serde_json::from_str(config_json).map_err(|error| {
            FfiError::new(
                IotDeviceStatus::InvalidConfig,
                format!("config is not valid JSON: {error}"),
            )
        })?;
        validate_config_id("device_id", &parsed.device_id)?;
        validate_config_id("target.role", &parsed.target.role)?;
        validate_config_id("target.id", &parsed.target.id)?;
        Ok(Self {
            device_id: parsed.device_id,
            target: parsed.target,
        })
    }
}

fn validate_config_id(field: &str, value: &str) -> Result<(), FfiError> {
    validate_id(value).map_err(|error| {
        FfiError::new(
            IotDeviceStatus::InvalidConfig,
            format!("{field} is invalid: {error:?}"),
        )
    })
}

#[derive(Debug)]
struct FfiError {
    status: IotDeviceStatus,
    message: String,
}

impl FfiError {
    fn new(status: IotDeviceStatus, message: impl Into<String>) -> Self {
        Self {
            status,
            message: message.into(),
        }
    }

    fn invalid_argument(message: impl Into<String>) -> Self {
        Self::new(IotDeviceStatus::InvalidArgument, message)
    }

    fn from_sdk(error: SdkError) -> Self {
        let status = match error.kind {
            iot_common::SdkErrorKind::InvalidFrame
            | iot_common::SdkErrorKind::InvalidJson
            | iot_common::SdkErrorKind::Protocol => IotDeviceStatus::InvalidFrame,
            iot_common::SdkErrorKind::PayloadTooLarge => IotDeviceStatus::QueueFull,
            _ => IotDeviceStatus::SdkError,
        };
        Self::new(status, error.to_string())
    }

    fn from_proto(error: iot_proto_core::ProtoError) -> Self {
        Self::new(IotDeviceStatus::InvalidFrame, error.message)
    }

    #[cfg(feature = "std")]
    fn panic(message: impl Into<String>) -> Self {
        Self::new(IotDeviceStatus::Panic, message)
    }
}

/// Create a virtual device from a null-terminated UTF-8 JSON config.
///
/// # Safety
///
/// `config_json` must point to a valid null-terminated C string for the
/// duration of this call. `out_error`, when non-NULL, must point to writable
/// storage whose existing message has already been released.
#[no_mangle]
pub unsafe extern "C" fn iot_device_new(
    config_json: *const core::ffi::c_char,
    out_error: *mut IotDeviceError,
) -> *mut IotDevice {
    unsafe { clear_error(out_error) };
    match ffi_guard(|| {
        if config_json.is_null() {
            return Err(FfiError::invalid_argument("config_json must not be NULL"));
        }
        let config_bytes = unsafe { core::ffi::CStr::from_ptr(config_json) }.to_bytes();
        if config_bytes.len() > MAX_CONFIG_BYTES {
            return Err(FfiError::new(
                IotDeviceStatus::InvalidConfig,
                format!(
                    "config is {} bytes; maximum is {MAX_CONFIG_BYTES}",
                    config_bytes.len()
                ),
            ));
        }
        let config_text = str::from_utf8(config_bytes).map_err(|error| {
            FfiError::new(
                IotDeviceStatus::InvalidConfig,
                format!("config is not UTF-8: {error}"),
            )
        })?;
        let config = DeviceConfig::parse(config_text)?;
        let host = HostDevice::new(config)?;
        Ok(Box::into_raw(Box::new(IotDevice { inner: host })))
    }) {
        Ok(device) => device,
        Err(error) => {
            unsafe { write_error(out_error, error) };
            ptr::null_mut()
        }
    }
}

/// Release a device returned by [`iot_device_new`].
///
/// # Safety
///
/// `device` must be NULL or a pointer returned by [`iot_device_new`] that has
/// not already been freed. No other API call for the same device may run
/// concurrently.
#[no_mangle]
pub unsafe extern "C" fn iot_device_free(device: *mut IotDevice) {
    if device.is_null() {
        return;
    }
    let _ = ffi_guard(|| {
        let mut boxed = unsafe { Box::from_raw(device) };
        boxed.inner.close();
        drop(boxed);
        Ok(())
    });
}

/// Queue one complete Frame JSON value received from the transport.
///
/// # Safety
///
/// `device` must be a live pointer returned by [`iot_device_new`].
/// `frame_json` must point to `frame_len` readable bytes, and `out_error`,
/// when non-NULL, must point to writable storage whose existing message has
/// already been released. The device and error storage must not be accessed
/// concurrently by another thread.
#[no_mangle]
pub unsafe extern "C" fn iot_device_feed_rx(
    device: *mut IotDevice,
    frame_json: *const u8,
    frame_len: usize,
    out_error: *mut IotDeviceError,
) -> bool {
    unsafe { clear_error(out_error) };
    match ffi_guard(|| {
        if device.is_null() {
            return Err(FfiError::invalid_argument("device must not be NULL"));
        }
        if frame_json.is_null() {
            return Err(FfiError::invalid_argument("frame_json must not be NULL"));
        }
        let frame_bytes = unsafe { core::slice::from_raw_parts(frame_json, frame_len) };
        let device = unsafe { &mut *device };
        device.inner.feed_frame(frame_bytes)
    }) {
        Ok(()) => true,
        Err(error) => {
            unsafe { write_error(out_error, error) };
            false
        }
    }
}

/// Remove at most one complete Frame JSON value from the transmit queue.
///
/// # Safety
///
/// `device` must be a live pointer returned by [`iot_device_new`].
/// `out_frame` and `out_error`, when non-NULL, must point to writable storage.
/// Any existing message in `out_error` must already have been released. The
/// device and output storage must not be accessed concurrently by another
/// thread.
#[no_mangle]
pub unsafe extern "C" fn iot_device_poll_tx(
    device: *mut IotDevice,
    out_frame: *mut IotDeviceBytes,
    out_error: *mut IotDeviceError,
) -> bool {
    unsafe {
        clear_error(out_error);
        clear_bytes(out_frame);
    }
    match ffi_guard(|| {
        if device.is_null() {
            return Err(FfiError::invalid_argument("device must not be NULL"));
        }
        if out_frame.is_null() {
            return Err(FfiError::invalid_argument("out_frame must not be NULL"));
        }
        let device = unsafe { &mut *device };
        let Some(bytes) = device.inner.poll_frame()? else {
            return Ok(false);
        };
        unsafe { out_frame.write(into_bytes(bytes)) };
        Ok(true)
    }) {
        Ok(has_frame) => has_frame,
        Err(error) => {
            unsafe { write_error(out_error, error) };
            false
        }
    }
}

/// Advance reconnect state and process all currently queued inbound frames.
///
/// # Safety
///
/// `device` must be a live pointer returned by [`iot_device_new`]. `out_error`,
/// when non-NULL, must point to writable storage whose existing message has
/// already been released. The device and error storage must not be accessed
/// concurrently by another thread.
#[no_mangle]
pub unsafe extern "C" fn iot_device_tick(
    device: *mut IotDevice,
    now_ms: u64,
    out_error: *mut IotDeviceError,
) -> bool {
    unsafe { clear_error(out_error) };
    match ffi_guard(|| {
        if device.is_null() {
            return Err(FfiError::invalid_argument("device must not be NULL"));
        }
        let device = unsafe { &mut *device };
        device.inner.tick(now_ms)
    }) {
        Ok(()) => true,
        Err(error) => {
            unsafe { write_error(out_error, error) };
            false
        }
    }
}

#[no_mangle]
pub extern "C" fn iot_device_free_string(value: IotDeviceBytes) {
    if value.data.is_null() {
        return;
    }
    unsafe {
        let raw = ptr::slice_from_raw_parts_mut(value.data, value.len);
        drop(Box::from_raw(raw));
    }
}

unsafe fn clear_error(out_error: *mut IotDeviceError) {
    if !out_error.is_null() {
        unsafe { out_error.write(IotDeviceError::OK) };
    }
}

unsafe fn clear_bytes(out_bytes: *mut IotDeviceBytes) {
    if !out_bytes.is_null() {
        unsafe { out_bytes.write(IotDeviceBytes::EMPTY) };
    }
}

unsafe fn write_error(out_error: *mut IotDeviceError, error: FfiError) {
    if !out_error.is_null() {
        unsafe {
            out_error.write(IotDeviceError {
                code: error.status,
                message: into_bytes(error.message.into_bytes()),
            });
        }
    }
}

fn into_bytes(bytes: Vec<u8>) -> IotDeviceBytes {
    if bytes.is_empty() {
        return IotDeviceBytes::EMPTY;
    }
    let boxed = bytes.into_boxed_slice();
    let len = boxed.len();
    IotDeviceBytes {
        data: Box::into_raw(boxed) as *mut u8,
        len,
    }
}

#[cfg(feature = "std")]
fn ffi_guard<T>(body: impl FnOnce() -> Result<T, FfiError>) -> Result<T, FfiError> {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(body)) {
        Ok(result) => result,
        Err(payload) => Err(FfiError::panic(panic_message(payload.as_ref()))),
    }
}

#[cfg(not(feature = "std"))]
fn ffi_guard<T>(body: impl FnOnce() -> Result<T, FfiError>) -> Result<T, FfiError> {
    body()
}

#[cfg(feature = "std")]
fn panic_message(payload: &(dyn std::any::Any + Send)) -> String {
    if let Some(message) = payload.downcast_ref::<&str>() {
        (*message).to_string()
    } else if let Some(message) = payload.downcast_ref::<String>() {
        message.clone()
    } else {
        "Rust panic crossed the device FFI boundary".to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iot_proto_core::{Kind, ResponseResult};
    use serde_json::json;

    fn request_frame() -> Vec<u8> {
        Frame::req(
            Addr::new("client", "panel"),
            Addr::new("device", "virtual-001"),
            7,
            json!({
                "request_id": 7,
                "method": "device.jog.start",
                "params": {"axis": "x", "direction": "+", "feedrate": 1200.0}
            }),
        )
        .encode()
        .unwrap()
        .into_bytes()
    }

    fn device() -> HostDevice {
        HostDevice::new(DeviceConfig {
            device_id: "virtual-001".to_string(),
            target: Addr::new("client", "panel"),
        })
        .unwrap()
    }

    #[test]
    fn queued_request_produces_response_then_events() {
        let mut device = device();
        device.feed_frame(&request_frame()).unwrap();
        device.tick(10).unwrap();

        let response =
            Frame::decode(str::from_utf8(&device.poll_frame().unwrap().unwrap()).unwrap()).unwrap();
        assert_eq!(response.kind, Kind::Resp);
        assert_eq!(response.request_id, Some(7));
        let payload: iot_proto_core::Response = serde_json::from_value(response.payload).unwrap();
        assert!(matches!(payload.result, ResponseResult::Ok(_)));

        let position =
            Frame::decode(str::from_utf8(&device.poll_frame().unwrap().unwrap()).unwrap()).unwrap();
        assert_eq!(position.kind, Kind::Event);
        assert_eq!(position.payload["method"], "device.jog.position");

        let machine =
            Frame::decode(str::from_utf8(&device.poll_frame().unwrap().unwrap()).unwrap()).unwrap();
        assert_eq!(machine.kind, Kind::Event);
        assert_eq!(machine.payload["method"], "device.device.machine_state");
        assert!(device.poll_frame().unwrap().is_none());
    }

    #[test]
    fn invalid_frame_is_rejected_without_poisoning_queue() {
        let mut device = device();
        let error = device.feed_frame(b"{").unwrap_err();
        assert_eq!(error.status, IotDeviceStatus::InvalidFrame);

        device.feed_frame(&request_frame()).unwrap();
        device.tick(10).unwrap();
        assert!(device.poll_frame().unwrap().is_some());
    }

    #[test]
    fn unknown_config_fields_are_rejected() {
        let error = DeviceConfig::parse(
            r#"{"device_id":"virtual-001","target":{"role":"client","id":"panel"},"extra":true}"#,
        )
        .unwrap_err();
        assert_eq!(error.status, IotDeviceStatus::InvalidConfig);
    }
}
