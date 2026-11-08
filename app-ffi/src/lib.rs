//! Stable C ABI for the generic app SDK facade.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::ffi::{c_char, CStr};
use std::ptr;
use std::rc::Rc;
use std::time::Duration;

use iot_app::{AppMessage, AppSdk, DeviceHandle};
use iot_common::{
    validate_id, MqttConfig, MqttTransport, SdkError, SdkErrorKind, Transport, TransportError,
    TransportErrorKind,
};
use iot_proto_core::{Addr, Frame};
use serde::Deserialize;
use serde_json::{json, Value};

const MAX_CONFIG_BYTES: usize = 64 * 1024;
const MAX_ROUTE_PUMP: usize = 64;
const MAX_ENDPOINT_QUEUE: usize = 64;

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IotAppStatus {
    Ok = 0,
    InvalidArgument = 1,
    InvalidConfig = 2,
    InvalidJson = 3,
    UnknownHandle = 4,
    Transport = 5,
    SdkError = 6,
    Panic = 7,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IotAppBytes {
    pub data: *mut u8,
    pub len: usize,
}

impl IotAppBytes {
    const EMPTY: Self = Self {
        data: ptr::null_mut(),
        len: 0,
    };
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IotAppError {
    pub code: IotAppStatus,
    pub message: IotAppBytes,
}

impl IotAppError {
    const OK: Self = Self {
        code: IotAppStatus::Ok,
        message: IotAppBytes::EMPTY,
    };
}

pub struct IotApp {
    inner: HostApp,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AppConfig {
    app_id: String,
    broker: BrokerConfig,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BrokerConfig {
    host: String,
    port: u16,
    #[serde(default)]
    password: Option<String>,
    #[serde(default)]
    tls: bool,
    #[serde(default = "default_connect_timeout_ms")]
    connect_timeout_ms: u64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TargetConfig {
    role: String,
    id: String,
}

fn default_connect_timeout_ms() -> u64 {
    5_000
}

struct HostApp {
    app: AppSdk,
    hub: Rc<RefCell<TransportHub>>,
    handles: BTreeMap<u64, DeviceHandle>,
    active: BTreeSet<u64>,
}

impl HostApp {
    fn new(config: AppConfig) -> Result<Self, FfiError> {
        validate_id(&config.app_id)
            .map_err(|error| FfiError::invalid_config(format!("invalid app_id: {error:?}")))?;
        if config.broker.host.trim().is_empty() {
            return Err(FfiError::invalid_config("broker.host must not be empty"));
        }
        if config.broker.port == 0 {
            return Err(FfiError::invalid_config("broker.port must not be zero"));
        }
        if config.broker.connect_timeout_ms == 0 {
            return Err(FfiError::invalid_config(
                "broker.connect_timeout_ms must be greater than zero",
            ));
        }

        let mut mqtt = MqttConfig::app(
            config.app_id.clone(),
            config.broker.host,
            config.broker.port,
        )
        .with_tls(config.broker.tls)
        .with_connect_timeout(Duration::from_millis(config.broker.connect_timeout_ms));
        if let Some(password) = config.broker.password {
            mqtt = mqtt.with_password(password);
        }
        let transport: Box<dyn Transport> = Box::new(MqttTransport::new(mqtt));
        Ok(Self {
            app: AppSdk::new(Addr::new("client", config.app_id)),
            hub: Rc::new(RefCell::new(TransportHub::new(transport))),
            handles: BTreeMap::new(),
            active: BTreeSet::new(),
        })
    }

    fn connect(&mut self, target: Addr) -> Result<u64, FfiError> {
        validate_id(&target.role)
            .map_err(|error| FfiError::invalid_config(format!("invalid target role: {error:?}")))?;
        validate_id(&target.id)
            .map_err(|error| FfiError::invalid_config(format!("invalid target id: {error:?}")))?;
        let transport = SharedEndpointTransport::new(Rc::clone(&self.hub), target.clone())?;
        let handle = self
            .app
            .connect(target, Box::new(transport))
            .map_err(FfiError::from_sdk)?;
        let raw = handle.get();
        self.handles.insert(raw, handle);
        self.active.insert(raw);
        Ok(raw)
    }

    fn send(&mut self, raw: u64, method: &str, params: Value) -> Result<u64, FfiError> {
        let handle = self.handle(raw)?;
        self.app
            .send(handle, method, params)
            .map_err(FfiError::from_sdk)
    }

    fn recv(&mut self, raw: u64) -> Result<Option<Vec<u8>>, FfiError> {
        let handle = self.handle(raw)?;
        let message = self.app.recv(handle).map_err(FfiError::from_sdk)?;
        message.map(encode_message).transpose()
    }

    fn close(&mut self, raw: u64) -> Result<Vec<u8>, FfiError> {
        let handle = self.handle(raw)?;
        let failures = self.app.close(handle).map_err(FfiError::from_sdk)?;
        self.active.remove(&raw);
        let values = failures.into_iter().map(message_value).collect::<Vec<_>>();
        serde_json::to_vec(&values).map_err(FfiError::from_json)
    }

    fn handle(&self, raw: u64) -> Result<DeviceHandle, FfiError> {
        self.handles
            .get(&raw)
            .copied()
            .ok_or_else(|| FfiError::unknown_handle(format!("unknown handle {raw}")))
    }
}

impl Drop for HostApp {
    fn drop(&mut self) {
        let active: Vec<_> = self.active.iter().copied().collect();
        for raw in active {
            if let Some(handle) = self.handles.get(&raw).copied() {
                let _ = self.app.close(handle);
            }
        }
    }
}

struct TransportHub {
    transport: Box<dyn Transport>,
    connected: bool,
    queues: BTreeMap<String, VecDeque<Frame>>,
}

impl TransportHub {
    fn new(transport: Box<dyn Transport>) -> Self {
        Self {
            transport,
            connected: false,
            queues: BTreeMap::new(),
        }
    }

    fn register(&mut self, target: &Addr) -> Result<String, TransportError> {
        let key = address_key(target);
        if self.queues.contains_key(&key) {
            return Err(TransportError::new(
                TransportErrorKind::InvalidConfig,
                "a handle for this target is already active",
            ));
        }
        self.queues.insert(key.clone(), VecDeque::new());
        Ok(key)
    }

    fn connect(&mut self) -> Result<(), TransportError> {
        if !self.connected {
            self.transport.connect()?;
            self.connected = true;
        }
        Ok(())
    }

    fn unregister(&mut self, key: &str) -> Result<(), TransportError> {
        self.queues.remove(key);
        if self.queues.is_empty() && self.connected {
            self.connected = false;
            return self.transport.close();
        }
        Ok(())
    }

    fn recv_for(&mut self, key: &str) -> Result<Option<Frame>, TransportError> {
        if let Some(frame) = self.queues.get_mut(key).and_then(VecDeque::pop_front) {
            return Ok(Some(frame));
        }
        if !self.connected {
            return Err(TransportError::new(
                TransportErrorKind::Unavailable,
                "shared MQTT transport is not connected",
            ));
        }
        for _ in 0..MAX_ROUTE_PUMP {
            let Some(frame) = self.transport.try_recv_frame()? else {
                return Ok(None);
            };
            let source_key = address_key(&frame.source);
            if source_key == key {
                return Ok(Some(frame));
            }
            if let Some(queue) = self.queues.get_mut(&source_key) {
                if queue.len() == MAX_ENDPOINT_QUEUE {
                    return Err(TransportError::new(
                        TransportErrorKind::Receive,
                        "endpoint receive queue is full",
                    ));
                }
                queue.push_back(frame);
            }
        }
        Ok(None)
    }
}

struct SharedEndpointTransport {
    hub: Rc<RefCell<TransportHub>>,
    target: Addr,
    key: String,
    registered: bool,
    connected: bool,
}

impl SharedEndpointTransport {
    fn new(hub: Rc<RefCell<TransportHub>>, target: Addr) -> Result<Self, FfiError> {
        let key = hub
            .borrow_mut()
            .register(&target)
            .map_err(FfiError::from_transport)?;
        Ok(Self {
            hub,
            target,
            key,
            registered: true,
            connected: false,
        })
    }

    fn unregister(&mut self) -> Result<(), TransportError> {
        if !self.registered {
            return Ok(());
        }
        self.registered = false;
        self.connected = false;
        self.hub.borrow_mut().unregister(&self.key)
    }
}

impl Transport for SharedEndpointTransport {
    fn connect(&mut self) -> Result<(), TransportError> {
        self.hub.borrow_mut().connect()?;
        self.connected = true;
        Ok(())
    }

    fn send_frame(&mut self, frame: Frame) -> Result<(), TransportError> {
        if !self.connected {
            return Err(TransportError::new(
                TransportErrorKind::Unavailable,
                "endpoint transport is not connected",
            ));
        }
        if frame.target != self.target {
            return Err(TransportError::new(
                TransportErrorKind::TargetUnavailable,
                "frame target does not match the handle target",
            ));
        }
        self.hub.borrow_mut().transport.send_frame(frame)
    }

    fn try_recv_frame(&mut self) -> Result<Option<Frame>, TransportError> {
        if !self.connected {
            return Err(TransportError::new(
                TransportErrorKind::Unavailable,
                "endpoint transport is not connected",
            ));
        }
        self.hub.borrow_mut().recv_for(&self.key)
    }

    fn close(&mut self) -> Result<(), TransportError> {
        self.unregister()
    }
}

impl Drop for SharedEndpointTransport {
    fn drop(&mut self) {
        let _ = self.unregister();
    }
}

fn address_key(address: &Addr) -> String {
    format!("{}\0{}", address.role, address.id)
}

fn message_value(message: AppMessage) -> Value {
    match message {
        AppMessage::Response {
            request_id,
            response,
        } => json!({
            "type": "response",
            "request_id": request_id,
            "response": response
        }),
        AppMessage::Event { method, params } => json!({
            "type": "event",
            "method": method,
            "params": params
        }),
        AppMessage::Failed { request_id, reason } => json!({
            "type": "failed",
            "request_id": request_id,
            "reason": reason
        }),
    }
}

fn encode_message(message: AppMessage) -> Result<Vec<u8>, FfiError> {
    serde_json::to_vec(&message_value(message)).map_err(FfiError::from_json)
}

#[derive(Debug)]
struct FfiError {
    status: IotAppStatus,
    message: String,
}

impl FfiError {
    fn new(status: IotAppStatus, message: impl Into<String>) -> Self {
        Self {
            status,
            message: message.into(),
        }
    }

    fn invalid_argument(message: impl Into<String>) -> Self {
        Self::new(IotAppStatus::InvalidArgument, message)
    }

    fn invalid_config(message: impl Into<String>) -> Self {
        Self::new(IotAppStatus::InvalidConfig, message)
    }

    fn unknown_handle(message: impl Into<String>) -> Self {
        Self::new(IotAppStatus::UnknownHandle, message)
    }

    fn from_json(error: serde_json::Error) -> Self {
        Self::new(IotAppStatus::InvalidJson, format!("invalid JSON: {error}"))
    }

    fn from_transport(error: TransportError) -> Self {
        Self::new(IotAppStatus::Transport, error.message)
    }

    fn from_sdk(error: SdkError) -> Self {
        let status = match error.kind {
            SdkErrorKind::UnknownDevice | SdkErrorKind::DuplicateClose => {
                IotAppStatus::UnknownHandle
            }
            SdkErrorKind::Transport | SdkErrorKind::Disconnected | SdkErrorKind::Closed => {
                IotAppStatus::Transport
            }
            _ => IotAppStatus::SdkError,
        };
        Self::new(status, error.message)
    }
}

/// Create a native app owner from a null-terminated JSON configuration.
///
/// # Safety
///
/// `config_json` must point to a readable null-terminated string. `out_error`,
/// when non-null, must be writable and its previous message must already have
/// been released.
#[no_mangle]
pub unsafe extern "C" fn iot_app_new(
    config_json: *const c_char,
    out_error: *mut IotAppError,
) -> *mut IotApp {
    unsafe { clear_error(out_error) };
    match ffi_guard(|| {
        let text = unsafe { required_c_str(config_json, "config_json") }?;
        if text.len() > MAX_CONFIG_BYTES {
            return Err(FfiError::invalid_config("config_json is too large"));
        }
        let config: AppConfig = serde_json::from_str(text).map_err(FfiError::from_json)?;
        Ok(Box::into_raw(Box::new(IotApp {
            inner: HostApp::new(config)?,
        })))
    }) {
        Ok(app) => app,
        Err(error) => {
            unsafe { write_error(out_error, error) };
            ptr::null_mut()
        }
    }
}

/// Release a native app owner.
///
/// # Safety
///
/// `app` must be null or a live pointer returned by [`iot_app_new`], used
/// exactly once and not accessed concurrently.
#[no_mangle]
pub unsafe extern "C" fn iot_app_free(app: *mut IotApp) {
    if !app.is_null() {
        unsafe { drop(Box::from_raw(app)) };
    }
}

/// Connect one logical target handle.
///
/// # Safety
///
/// `app` must be live and exclusively accessed. `target_json` must be a valid
/// null-terminated string. Output pointers, when required/non-null, must be
/// writable and previous returned byte values must already be released.
#[no_mangle]
pub unsafe extern "C" fn iot_app_connect(
    app: *mut IotApp,
    target_json: *const c_char,
    out_handle: *mut u64,
    out_error: *mut IotAppError,
) -> bool {
    unsafe {
        clear_error(out_error);
        if !out_handle.is_null() {
            out_handle.write(0);
        }
    }
    match ffi_guard(|| {
        let app = unsafe { required_app(app)? };
        if out_handle.is_null() {
            return Err(FfiError::invalid_argument("out_handle must not be NULL"));
        }
        let target_text = unsafe { required_c_str(target_json, "target_json") }?;
        let target: TargetConfig =
            serde_json::from_str(target_text).map_err(FfiError::from_json)?;
        let handle = app.inner.connect(Addr::new(target.role, target.id))?;
        unsafe { out_handle.write(handle) };
        Ok(())
    }) {
        Ok(()) => true,
        Err(error) => {
            unsafe { write_error(out_error, error) };
            false
        }
    }
}

/// Send one generic request through a connected handle.
///
/// # Safety
///
/// `app` must be live and exclusively accessed, `method` must be a readable
/// null-terminated string, and `params_json` must reference `params_len`
/// readable bytes. Output pointers must be writable as documented by the C
/// header.
#[no_mangle]
pub unsafe extern "C" fn iot_app_send(
    app: *mut IotApp,
    handle: u64,
    method: *const c_char,
    params_json: *const u8,
    params_len: usize,
    out_request_id: *mut u64,
    out_error: *mut IotAppError,
) -> bool {
    unsafe {
        clear_error(out_error);
        if !out_request_id.is_null() {
            out_request_id.write(0);
        }
    }
    match ffi_guard(|| {
        let app = unsafe { required_app(app)? };
        if out_request_id.is_null() {
            return Err(FfiError::invalid_argument(
                "out_request_id must not be NULL",
            ));
        }
        let method = unsafe { required_c_str(method, "method") }?;
        if params_json.is_null() || params_len == 0 {
            return Err(FfiError::invalid_argument(
                "params_json must contain one JSON value",
            ));
        }
        let params_bytes = unsafe { std::slice::from_raw_parts(params_json, params_len) };
        let params: Value = serde_json::from_slice(params_bytes).map_err(FfiError::from_json)?;
        let request_id = app.inner.send(handle, method, params)?;
        unsafe { out_request_id.write(request_id) };
        Ok(())
    }) {
        Ok(()) => true,
        Err(error) => {
            unsafe { write_error(out_error, error) };
            false
        }
    }
}

/// Poll one logical handle for an app message.
///
/// # Safety
///
/// `app` must be live and exclusively accessed. `out_message` must be writable;
/// `out_error`, when non-null, must be writable. Previous returned byte values
/// stored in either output must already be released.
#[no_mangle]
pub unsafe extern "C" fn iot_app_recv(
    app: *mut IotApp,
    handle: u64,
    out_message: *mut IotAppBytes,
    out_error: *mut IotAppError,
) -> bool {
    unsafe {
        clear_error(out_error);
        clear_bytes(out_message);
    }
    match ffi_guard(|| {
        let app = unsafe { required_app(app)? };
        if out_message.is_null() {
            return Err(FfiError::invalid_argument("out_message must not be NULL"));
        }
        let Some(message) = app.inner.recv(handle)? else {
            return Ok(false);
        };
        unsafe { out_message.write(into_bytes(message)) };
        Ok(true)
    }) {
        Ok(has_message) => has_message,
        Err(error) => {
            unsafe { write_error(out_error, error) };
            false
        }
    }
}

/// Close one logical handle and return pending-request failures.
///
/// # Safety
///
/// `app` must be live and exclusively accessed. `out_failures` must be writable;
/// `out_error`, when non-null, must be writable. Previous returned byte values
/// stored in either output must already be released.
#[no_mangle]
pub unsafe extern "C" fn iot_app_close(
    app: *mut IotApp,
    handle: u64,
    out_failures: *mut IotAppBytes,
    out_error: *mut IotAppError,
) -> bool {
    unsafe {
        clear_error(out_error);
        clear_bytes(out_failures);
    }
    match ffi_guard(|| {
        let app = unsafe { required_app(app)? };
        if out_failures.is_null() {
            return Err(FfiError::invalid_argument("out_failures must not be NULL"));
        }
        let failures = app.inner.close(handle)?;
        unsafe { out_failures.write(into_bytes(failures)) };
        Ok(())
    }) {
        Ok(()) => true,
        Err(error) => {
            unsafe { write_error(out_error, error) };
            false
        }
    }
}

/// Release bytes returned by this ABI.
///
/// # Safety
///
/// `value` must be zeroed or exactly one unreleased value returned by this ABI.
#[no_mangle]
pub unsafe extern "C" fn iot_app_free_bytes(value: IotAppBytes) {
    if value.data.is_null() {
        return;
    }
    unsafe {
        let raw = ptr::slice_from_raw_parts_mut(value.data, value.len);
        drop(Box::from_raw(raw));
    }
}

unsafe fn required_app<'a>(app: *mut IotApp) -> Result<&'a mut IotApp, FfiError> {
    if app.is_null() {
        return Err(FfiError::invalid_argument("app must not be NULL"));
    }
    Ok(unsafe { &mut *app })
}

unsafe fn required_c_str<'a>(value: *const c_char, name: &str) -> Result<&'a str, FfiError> {
    if value.is_null() {
        return Err(FfiError::invalid_argument(format!(
            "{name} must not be NULL"
        )));
    }
    unsafe { CStr::from_ptr(value) }
        .to_str()
        .map_err(|error| FfiError::invalid_argument(format!("{name} is not UTF-8: {error}")))
}

unsafe fn clear_error(out_error: *mut IotAppError) {
    if !out_error.is_null() {
        unsafe { out_error.write(IotAppError::OK) };
    }
}

unsafe fn clear_bytes(out_bytes: *mut IotAppBytes) {
    if !out_bytes.is_null() {
        unsafe { out_bytes.write(IotAppBytes::EMPTY) };
    }
}

unsafe fn write_error(out_error: *mut IotAppError, error: FfiError) {
    if !out_error.is_null() {
        unsafe {
            out_error.write(IotAppError {
                code: error.status,
                message: into_bytes(error.message.into_bytes()),
            });
        }
    }
}

fn into_bytes(bytes: Vec<u8>) -> IotAppBytes {
    if bytes.is_empty() {
        return IotAppBytes::EMPTY;
    }
    let boxed = bytes.into_boxed_slice();
    let len = boxed.len();
    IotAppBytes {
        data: Box::into_raw(boxed) as *mut u8,
        len,
    }
}

fn ffi_guard<T>(body: impl FnOnce() -> Result<T, FfiError>) -> Result<T, FfiError> {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(body)) {
        Ok(result) => result,
        Err(payload) => Err(FfiError::new(
            IotAppStatus::Panic,
            panic_message(payload.as_ref()),
        )),
    }
}

fn panic_message(payload: &(dyn std::any::Any + Send)) -> String {
    if let Some(message) = payload.downcast_ref::<&str>() {
        (*message).to_string()
    } else if let Some(message) = payload.downcast_ref::<String>() {
        message.clone()
    } else {
        "Rust panic crossed the app FFI boundary".to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iot_proto_core::{codec, Response};

    #[derive(Default)]
    struct FakeState {
        connected: usize,
        closed: usize,
        rx: VecDeque<Frame>,
        tx: Vec<Frame>,
    }

    struct FakeTransport(Rc<RefCell<FakeState>>);

    impl Transport for FakeTransport {
        fn connect(&mut self) -> Result<(), TransportError> {
            self.0.borrow_mut().connected += 1;
            Ok(())
        }

        fn send_frame(&mut self, frame: Frame) -> Result<(), TransportError> {
            self.0.borrow_mut().tx.push(frame);
            Ok(())
        }

        fn try_recv_frame(&mut self) -> Result<Option<Frame>, TransportError> {
            Ok(self.0.borrow_mut().rx.pop_front())
        }

        fn close(&mut self) -> Result<(), TransportError> {
            self.0.borrow_mut().closed += 1;
            Ok(())
        }
    }

    #[test]
    fn shared_transport_connects_once_and_routes_by_source() {
        let state = Rc::new(RefCell::new(FakeState::default()));
        let hub = Rc::new(RefCell::new(TransportHub::new(Box::new(FakeTransport(
            Rc::clone(&state),
        )))));
        let local = Addr::new("client", "qt-test");
        let main = Addr::new("device", "A");
        let camera = Addr::new("device", "camera-A");
        let mut app = AppSdk::new(local.clone());
        let main_handle = app
            .connect(
                main.clone(),
                Box::new(SharedEndpointTransport::new(Rc::clone(&hub), main.clone()).unwrap()),
            )
            .unwrap();
        let camera_handle = app
            .connect(
                camera.clone(),
                Box::new(SharedEndpointTransport::new(Rc::clone(&hub), camera.clone()).unwrap()),
            )
            .unwrap();
        assert_eq!(state.borrow().connected, 1);

        let request_id = app
            .send(camera_handle, "device.camera.get_status", json!({}))
            .unwrap();
        let payload =
            codec::encode_response(&Response::ok(request_id, json!({"accepted":"get_status"})))
                .unwrap();
        state
            .borrow_mut()
            .rx
            .push_back(Frame::resp(camera, local, request_id, payload));

        assert!(app.recv(main_handle).unwrap().is_none());
        let message = app.recv(camera_handle).unwrap().unwrap();
        assert!(matches!(message, AppMessage::Response { request_id: id, .. } if id == request_id));

        app.close(main_handle).unwrap();
        assert_eq!(state.borrow().closed, 0);
        app.close(camera_handle).unwrap();
        assert_eq!(state.borrow().closed, 1);
    }

    #[test]
    fn config_validation_does_not_require_a_broker_connection() {
        let config: AppConfig = serde_json::from_value(json!({
            "app_id": "qt-test",
            "broker": {"host": "127.0.0.1", "port": 1883}
        }))
        .unwrap();
        let app = HostApp::new(config).unwrap();
        assert!(app.active.is_empty());
    }

    #[test]
    fn message_json_has_stable_type_tag() {
        let value = message_value(AppMessage::Failed {
            request_id: 9,
            reason: SdkError::disconnected("gone"),
        });
        assert_eq!(value["type"], "failed");
        assert_eq!(value["request_id"], 9);
        assert_eq!(value["reason"]["message"], "gone");
    }
}
