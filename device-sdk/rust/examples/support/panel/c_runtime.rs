use std::ffi::{c_char, CStr, CString};
use std::ptr::NonNull;
use std::slice;

use iot_proto_core::Frame;
use serde_json::{json, Value};

const STATUS_OK: i32 = 0;
const HOST_NONE: i32 = 0;
const HOST_DOWNLOAD: i32 = 1;
const HOST_LOAD_GCODE: i32 = 2;
const HOST_UPLOAD_CAMERA: i32 = 3;

#[repr(C)]
struct CDevice {
    _private: [u8; 0],
}

#[repr(C)]
struct CBytes {
    data: *mut u8,
    len: usize,
}

#[repr(C)]
struct CError {
    code: i32,
    message: CBytes,
}

#[repr(C)]
struct CHostAction {
    kind: i32,
    job_id: [c_char; 64],
    capture_id: [c_char; 64],
    image_id: [c_char; 256],
    value: [c_char; 2048],
    headers_json: [c_char; 1024],
    fixture_id: [c_char; 64],
}

#[link(name = "iot-device-c", kind = "static")]
unsafe extern "C" {
    fn iot_device_new(config_json: *const c_char, error: *mut CError) -> *mut CDevice;
    fn iot_device_free(device: *mut CDevice);
    fn iot_device_feed_rx(
        device: *mut CDevice,
        frame_json: *const u8,
        frame_len: usize,
        error: *mut CError,
    ) -> bool;
    fn iot_device_poll_tx(device: *mut CDevice, out_frame: *mut CBytes, error: *mut CError)
        -> bool;
    fn iot_device_tick(device: *mut CDevice, now_ms: u64, error: *mut CError) -> bool;
    fn iot_device_poll_host_action(
        device: *mut CDevice,
        action: *mut CHostAction,
        error: *mut CError,
    ) -> bool;
    fn iot_device_download_progress(
        device: *mut CDevice,
        job_id: *const c_char,
        bytes_received: u64,
        total_known: bool,
        bytes_total: u64,
        error: *mut CError,
    ) -> bool;
    fn iot_device_download_complete(
        device: *mut CDevice,
        job_id: *const c_char,
        error: *mut CError,
    ) -> bool;
    fn iot_device_download_failed(
        device: *mut CDevice,
        job_id: *const c_char,
        reason: *const c_char,
        error: *mut CError,
    ) -> bool;
    fn iot_device_load_gcode(
        device: *mut CDevice,
        job_id: *const c_char,
        gcode: *const u8,
        gcode_len: usize,
        error: *mut CError,
    ) -> bool;
    fn iot_device_camera_upload_complete(
        device: *mut CDevice,
        capture_id: *const c_char,
        captured_at: *const c_char,
        error: *mut CError,
    ) -> bool;
    fn iot_device_camera_upload_failed(
        device: *mut CDevice,
        capture_id: *const c_char,
        code: *const c_char,
        message: *const c_char,
        retryable: bool,
        error: *mut CError,
    ) -> bool;
    fn iot_device_snapshot_json(
        device: *mut CDevice,
        out: *mut u8,
        capacity: usize,
        out_len: *mut usize,
        error: *mut CError,
    ) -> bool;
}

pub enum HostAction {
    Download {
        job_id: String,
        url: String,
    },
    LoadGcode {
        job_id: String,
    },
    UploadCamera {
        capture_id: String,
        image_id: String,
        url: String,
        headers_json: String,
        fixture_id: String,
    },
}

pub struct CRuntime {
    inner: NonNull<CDevice>,
}

// The opaque C runtime is exclusively owned by this wrapper and has no thread affinity.
unsafe impl Send for CRuntime {}

impl CRuntime {
    pub fn new(device_id: &str, runtime_id: &str, time_scale: f64) -> Result<Self, String> {
        let config = CString::new(
            json!({
                "device_id": device_id,
                "runtime_id": runtime_id,
                "time_scale": time_scale,
            })
            .to_string(),
        )
        .map_err(|_| "runtime config contains NUL".to_string())?;
        let mut error = empty_error();
        // SAFETY: config is a live NUL-terminated string and error points to writable storage.
        let inner = unsafe { iot_device_new(config.as_ptr(), &mut error) };
        NonNull::new(inner)
            .map(|inner| Self { inner })
            .ok_or_else(|| error_message(&error))
    }

    pub fn feed_frame(&mut self, frame: &Frame) -> Result<(), String> {
        let encoded = frame.encode().map_err(|error| error.message)?;
        let mut error = empty_error();
        // SAFETY: the runtime is uniquely borrowed and the byte slice lives through the call.
        let ok = unsafe {
            iot_device_feed_rx(
                self.inner.as_ptr(),
                encoded.as_ptr(),
                encoded.len(),
                &mut error,
            )
        };
        result(ok, &error)
    }

    pub fn poll_frame(&mut self) -> Result<Option<Frame>, String> {
        let mut bytes = CBytes {
            data: std::ptr::null_mut(),
            len: 0,
        };
        let mut error = empty_error();
        // SAFETY: output pointers are valid for the call; returned bytes remain owned by runtime.
        let available = unsafe { iot_device_poll_tx(self.inner.as_ptr(), &mut bytes, &mut error) };
        if !available {
            return if error.code == STATUS_OK {
                Ok(None)
            } else {
                Err(error_message(&error))
            };
        }
        // SAFETY: a successful poll returns a non-null buffer of `len` bytes until the next poll.
        let raw = unsafe { slice::from_raw_parts(bytes.data, bytes.len) };
        let text = std::str::from_utf8(raw).map_err(|error| error.to_string())?;
        Frame::decode(text).map(Some).map_err(|error| error.message)
    }

    pub fn tick(&mut self, now_ms: u64) -> Result<(), String> {
        let mut error = empty_error();
        // SAFETY: runtime is uniquely borrowed.
        let ok = unsafe { iot_device_tick(self.inner.as_ptr(), now_ms, &mut error) };
        result(ok, &error)
    }

    pub fn poll_host_action(&mut self) -> Result<Option<HostAction>, String> {
        let mut action = CHostAction {
            kind: HOST_NONE,
            job_id: [0; 64],
            capture_id: [0; 64],
            image_id: [0; 256],
            value: [0; 2048],
            headers_json: [0; 1024],
            fixture_id: [0; 64],
        };
        let mut error = empty_error();
        // SAFETY: output pointers are valid for the call.
        let available =
            unsafe { iot_device_poll_host_action(self.inner.as_ptr(), &mut action, &mut error) };
        if !available {
            return if error.code == STATUS_OK {
                Ok(None)
            } else {
                Err(error_message(&error))
            };
        }
        let job_id = c_array(&action.job_id)?;
        match action.kind {
            HOST_DOWNLOAD => Ok(Some(HostAction::Download {
                job_id,
                url: c_array(&action.value)?,
            })),
            HOST_LOAD_GCODE => Ok(Some(HostAction::LoadGcode { job_id })),
            HOST_UPLOAD_CAMERA => Ok(Some(HostAction::UploadCamera {
                capture_id: c_array(&action.capture_id)?,
                image_id: c_array(&action.image_id)?,
                url: c_array(&action.value)?,
                headers_json: c_array(&action.headers_json)?,
                fixture_id: c_array(&action.fixture_id)?,
            })),
            other => Err(format!("unknown C host action kind: {other}")),
        }
    }

    pub fn download_progress(
        &mut self,
        job_id: &str,
        bytes_received: u64,
        bytes_total: Option<u64>,
    ) -> Result<(), String> {
        let job_id = c_string(job_id)?;
        let mut error = empty_error();
        // SAFETY: pointers live through the call and runtime is uniquely borrowed.
        let ok = unsafe {
            iot_device_download_progress(
                self.inner.as_ptr(),
                job_id.as_ptr(),
                bytes_received,
                bytes_total.is_some(),
                bytes_total.unwrap_or(0),
                &mut error,
            )
        };
        result(ok, &error)
    }

    pub fn download_complete(&mut self, job_id: &str) -> Result<(), String> {
        let job_id = c_string(job_id)?;
        let mut error = empty_error();
        // SAFETY: pointers live through the call and runtime is uniquely borrowed.
        let ok = unsafe {
            iot_device_download_complete(self.inner.as_ptr(), job_id.as_ptr(), &mut error)
        };
        result(ok, &error)
    }

    pub fn download_failed(&mut self, job_id: &str, reason: &str) -> Result<(), String> {
        let job_id = c_string(job_id)?;
        let reason = c_string(reason)?;
        let mut error = empty_error();
        // SAFETY: pointers live through the call and runtime is uniquely borrowed.
        let ok = unsafe {
            iot_device_download_failed(
                self.inner.as_ptr(),
                job_id.as_ptr(),
                reason.as_ptr(),
                &mut error,
            )
        };
        result(ok, &error)
    }

    pub fn load_gcode(&mut self, job_id: &str, gcode: &[u8]) -> Result<(), String> {
        let job_id = c_string(job_id)?;
        let mut error = empty_error();
        // SAFETY: pointers live through the call and runtime is uniquely borrowed.
        let ok = unsafe {
            iot_device_load_gcode(
                self.inner.as_ptr(),
                job_id.as_ptr(),
                gcode.as_ptr(),
                gcode.len(),
                &mut error,
            )
        };
        result(ok, &error)
    }

    pub fn camera_upload_complete(
        &mut self,
        capture_id: &str,
        captured_at: &str,
    ) -> Result<(), String> {
        let capture_id = c_string(capture_id)?;
        let captured_at = c_string(captured_at)?;
        let mut error = empty_error();
        // SAFETY: strings live through the call and runtime is uniquely borrowed.
        let ok = unsafe {
            iot_device_camera_upload_complete(
                self.inner.as_ptr(),
                capture_id.as_ptr(),
                captured_at.as_ptr(),
                &mut error,
            )
        };
        result(ok, &error)
    }

    pub fn camera_upload_failed(
        &mut self,
        capture_id: &str,
        code: &str,
        message: &str,
        retryable: bool,
    ) -> Result<(), String> {
        let capture_id = c_string(capture_id)?;
        let code = c_string(code)?;
        let message = c_string(message)?;
        let mut error = empty_error();
        // SAFETY: strings live through the call and runtime is uniquely borrowed.
        let ok = unsafe {
            iot_device_camera_upload_failed(
                self.inner.as_ptr(),
                capture_id.as_ptr(),
                code.as_ptr(),
                message.as_ptr(),
                retryable,
                &mut error,
            )
        };
        result(ok, &error)
    }

    pub fn snapshot(&mut self) -> Result<Value, String> {
        let mut buffer = vec![0_u8; 4096];
        let mut length = 0;
        let mut error = empty_error();
        // SAFETY: output buffer and length pointer are valid through the call.
        let ok = unsafe {
            iot_device_snapshot_json(
                self.inner.as_ptr(),
                buffer.as_mut_ptr(),
                buffer.len(),
                &mut length,
                &mut error,
            )
        };
        result(ok, &error)?;
        serde_json::from_slice(&buffer[..length]).map_err(|error| error.to_string())
    }
}

impl Drop for CRuntime {
    fn drop(&mut self) {
        // SAFETY: this wrapper owns the singleton handle exactly once.
        unsafe { iot_device_free(self.inner.as_ptr()) };
    }
}

fn empty_error() -> CError {
    CError {
        code: STATUS_OK,
        message: CBytes {
            data: std::ptr::null_mut(),
            len: 0,
        },
    }
}

fn result(ok: bool, error: &CError) -> Result<(), String> {
    if ok {
        Ok(())
    } else {
        Err(error_message(error))
    }
}

fn error_message(error: &CError) -> String {
    if error.message.data.is_null() || error.message.len == 0 {
        return format!("C device runtime error {}", error.code);
    }
    // SAFETY: C errors expose a static byte string with the reported length.
    let bytes = unsafe { slice::from_raw_parts(error.message.data, error.message.len) };
    String::from_utf8_lossy(bytes).into_owned()
}

fn c_string(value: &str) -> Result<CString, String> {
    CString::new(value).map_err(|_| "value contains NUL".to_string())
}

fn c_array<const N: usize>(value: &[c_char; N]) -> Result<String, String> {
    // SAFETY: C always zero-initializes and NUL-terminates these fixed arrays.
    unsafe { CStr::from_ptr(value.as_ptr()) }
        .to_str()
        .map(str::to_owned)
        .map_err(|error| error.to_string())
}
