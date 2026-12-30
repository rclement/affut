//! C interface; see `include/birdcam.h`.

use std::ffi::{CStr, CString, c_char, c_void};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::ptr;
use std::sync::Arc;

use birdcam_core::models::{self, MODELS};
use birdcam_core::{Camera, Options};
use birdcam_stream::{Event, LiveStream};
use serde_json::{Value, json};

pub struct BirdcamCamera(Arc<dyn Camera>);
/// Held only to be dropped.
pub struct BirdcamStream {
    _stream: LiveStream,
}

pub type BirdcamStreamCallback = extern "C" fn(*mut c_void, i32, *const u8, usize, i32, i32);

/// # Safety
/// `text` is NULL or a NUL-terminated string.
unsafe fn borrow<'a>(text: *const c_char) -> Option<&'a str> {
    if text.is_null() {
        return None;
    }
    unsafe { CStr::from_ptr(text) }.to_str().ok()
}

fn give(text: String) -> *mut c_char {
    // JSON output never holds a NUL byte.
    CString::new(text).map_or(ptr::null_mut(), CString::into_raw)
}

#[unsafe(no_mangle)]
pub extern "C" fn birdcam_models() -> *mut c_char {
    give(json!(MODELS).to_string())
}

/// # Safety
/// Both arguments are NULL or NUL-terminated strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn birdcam_open(
    model: *const c_char,
    host: *const c_char,
) -> *mut BirdcamCamera {
    let (model, host) = unsafe { (borrow(model), borrow(host)) };
    match model.and_then(|id| models::find(id).ok()) {
        Some(model) => Box::into_raw(Box::new(BirdcamCamera(
            model.connect(host, Options::default()),
        ))),
        None => ptr::null_mut(),
    }
}

/// # Safety
/// `camera` comes from `birdcam_open` and is not used afterwards.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn birdcam_close(camera: *mut BirdcamCamera) {
    if !camera.is_null() {
        drop(unsafe { Box::from_raw(camera) });
    }
}

/// # Safety
/// `camera` comes from `birdcam_open`; the strings are NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn birdcam_call(
    camera: *const BirdcamCamera,
    method: *const c_char,
    params_json: *const c_char,
) -> *mut c_char {
    let (camera, method, params) =
        unsafe { (camera.as_ref(), borrow(method), borrow(params_json)) };
    let outcome = catch_unwind(AssertUnwindSafe(|| {
        let camera = camera.ok_or("no camera")?;
        let method = method.ok_or("no method")?;
        let params: Value =
            serde_json::from_str(params.unwrap_or("null")).map_err(|e| e.to_string())?;
        birdcam_rpc::call(camera.0.as_ref(), method, params)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("no such method {method:?}"))
    }))
    .unwrap_or_else(|_| Err("internal error".to_string()));
    give(
        match outcome {
            Ok(value) => json!({ "ok": value }),
            Err(message) => json!({ "error": message }),
        }
        .to_string(),
    )
}

/// The caller promises that its context may be used from another thread.
struct Context(*mut c_void);
unsafe impl Send for Context {}

/// # Safety
/// `url` is NUL-terminated; `callback` and `context` stay valid until
/// `birdcam_stream_stop` returns.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn birdcam_stream_start(
    url: *const c_char,
    callback: BirdcamStreamCallback,
    context: *mut c_void,
) -> *mut BirdcamStream {
    let Some(url) = (unsafe { borrow(url) }) else {
        return ptr::null_mut();
    };
    let context = Context(context);
    let mut previous = 0;
    let stream = LiveStream::start(url, move |event| {
        let context = &context;
        let send = |kind, data: &[u8], a, b| {
            callback(context.0, kind, data.as_ptr(), data.len(), a, b);
        };
        match event {
            Event::Format {
                avcc,
                width,
                height,
            } => send(0, avcc, width as i32, height as i32),
            Event::Frame {
                data,
                keyframe,
                timestamp,
            } => {
                let elapsed = (timestamp - previous).clamp(0, i64::from(i32::MAX)) as i32;
                previous = timestamp;
                send(1, data, keyframe.into(), elapsed)
            }
            Event::Failed(reason) => send(2, reason.as_bytes(), 0, 0),
        }
    });
    stream.map_or(ptr::null_mut(), |s| {
        Box::into_raw(Box::new(BirdcamStream { _stream: s }))
    })
}

/// # Safety
/// `stream` comes from `birdcam_stream_start` and is not used afterwards.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn birdcam_stream_stop(stream: *mut BirdcamStream) {
    if !stream.is_null() {
        drop(unsafe { Box::from_raw(stream) });
    }
}

/// # Safety
/// `text` comes from this library and is not used afterwards.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn birdcam_string_free(text: *mut c_char) {
    if !text.is_null() {
        drop(unsafe { CString::from_raw(text) });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::CString;

    #[test]
    fn calls_answer_with_json() {
        let model = CString::new("zx5470").unwrap();
        let host = CString::new("127.0.0.1:1").unwrap();
        let method = CString::new("nonsense").unwrap();
        unsafe {
            let camera = birdcam_open(model.as_ptr(), host.as_ptr());
            let reply = birdcam_call(camera, method.as_ptr(), ptr::null());
            let text = CStr::from_ptr(reply).to_str().unwrap().to_string();
            birdcam_string_free(reply);
            birdcam_close(camera);
            assert!(text.contains("no such method"), "{text}");
        }
    }
}
