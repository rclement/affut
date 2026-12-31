use std::io::Read;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use affut_core::{Error, Result};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use tiny_http::{Method, Request, Response, StatusCode};

use crate::{App, header, header_value, live};

#[derive(Deserialize)]
struct WifiBody {
    on: bool,
    address: String,
}

pub(crate) fn handle(
    app: &App,
    mut request: Request,
    path: &str,
    query: &str,
) -> std::io::Result<()> {
    let get = *request.method() == Method::Get;
    match path {
        "/api/live/mjpeg" if get => return live::mjpeg(app, request),
        "/api/thumb" if get => return thumbnail(app, request, query),
        "/api/download" if get => return download(app, request, query),
        _ => {}
    }
    let result = route(app, &mut request, path, get);
    let (status, body) = match result {
        Ok(Some(value)) => (200, value),
        Ok(None) => (404, json!({ "error": "no such endpoint" })),
        Err(e) => (status_of(&e), json!({ "error": e.to_string() })),
    };
    request.respond(
        Response::from_string(body.to_string())
            .with_status_code(status)
            .with_header(header("Content-Type", "application/json"))
            .with_header(header("Cache-Control", "no-store")),
    )
}

fn status_of(e: &Error) -> u16 {
    match e {
        Error::Invalid(_) => 400,
        Error::Blocked(..) => 403,
        Error::Unsupported(_) => 501,
        Error::Rejected { .. } => 422,
        _ => 502,
    }
}

fn body<T: DeserializeOwned>(request: &mut Request) -> Result<T> {
    let mut text = String::new();
    request
        .as_reader()
        .take(64 * 1024)
        .read_to_string(&mut text)?;
    serde_json::from_str(&text).map_err(|e| Error::Invalid(format!("bad request body: {e}")))
}

/// URL paths are kept from the first version of the frontend.
fn method_of(get: bool, path: &str) -> Option<&'static str> {
    Some(match (get, path) {
        (true, "/api/settings") => "settings",
        (true, "/api/files") => "files",
        (true, "/api/log") => "history",
        (false, "/api/settings") => "set_setting",
        (false, "/api/mode") => "set_mode",
        (false, "/api/photo") => "take_photo",
        (false, "/api/record") => "record",
        (false, "/api/time-sync") => "sync_clock",
        (false, "/api/files/delete") => "delete_file",
        (false, "/api/raw") => "raw",
        (false, "/api/maintenance") => "maintenance",
        _ => return None,
    })
}

fn route(app: &App, request: &mut Request, path: &str, get: bool) -> Result<Option<Value>> {
    let camera = app.camera.as_ref();
    if let Some(method) = method_of(get, path) {
        let params = if get { Value::Null } else { body(request)? };
        return affut_rpc::call(camera, method, params);
    }
    let value = match (get, path) {
        (true, "/api/status") => status(app),
        (true, "/api/live") => {
            let links = camera.live_links()?;
            json!({ "video": links.video, "photo": links.photo, "ffmpeg": live::has_ffmpeg() })
        }
        (true, "/api/cameras") => json!(affut_ble::scan()?),
        (false, "/api/wifi") => {
            let b: WifiBody = body(request)?;
            affut_ble::set_wifi(b.on, Some(&b.address))?;
            json!({ "ok": true })
        }
        (false, "/api/live/stop") => {
            app.stream.fetch_add(1, Ordering::SeqCst);
            json!({ "ok": true })
        }
        _ => return Ok(None),
    };
    Ok(Some(value))
}

/// How long the camera's details are reused. The page asks every few seconds,
/// and reading them takes several requests.
const DETAILS_AGE: Duration = Duration::from_secs(60);

fn status(app: &App) -> Value {
    let host = app.camera.host();
    if !app.connected.load(Ordering::Relaxed) {
        *app.details.lock().unwrap() = None;
        return json!({ "connected": false, "host": host });
    }
    let mut details = app.details.lock().unwrap();
    if details
        .as_ref()
        .is_none_or(|(at, _)| at.elapsed() > DETAILS_AGE)
    {
        match app.camera.info() {
            Ok(info) => *details = Some((Instant::now(), info)),
            Err(e) => return json!({ "connected": true, "host": host, "error": e.to_string() }),
        }
    }
    let info = details.as_ref().map(|(_, info)| info);
    json!({ "connected": true, "host": host, "info": info })
}

fn decode(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = bytes
            .get(i + 1..i + 3)
            .filter(|_| bytes[i] == b'%')
            .and_then(|h| u8::from_str_radix(std::str::from_utf8(h).ok()?, 16).ok());
        match hex {
            Some(b) => {
                out.push(b);
                i += 3;
            }
            None => {
                out.push(bytes[i]);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn param(query: &str, name: &str) -> Option<String> {
    query
        .split('&')
        .filter_map(|p| p.split_once('='))
        .find(|(k, _)| *k == name)
        .map(|(_, v)| decode(v))
}

fn failure(request: Request, status: u16, message: String) -> std::io::Result<()> {
    request.respond(Response::from_string(message).with_status_code(status))
}

fn thumbnail(app: &App, request: Request, query: &str) -> std::io::Result<()> {
    let Some(path) = param(query, "path") else {
        return failure(request, 400, "missing path".into());
    };
    match app.camera.thumbnail(&path) {
        Ok(data) => {
            // Only ever label it as an image the browser cannot execute.
            let kind = if data.starts_with(&[0x89, b'P', b'N', b'G']) {
                "image/png"
            } else {
                "image/jpeg"
            };
            request.respond(
                Response::from_data(data)
                    .with_header(header("Content-Type", kind))
                    .with_header(header("X-Content-Type-Options", "nosniff")),
            )
        }
        Err(e) => failure(request, status_of(&e), e.to_string()),
    }
}

/// Pass a file through from the camera, ranges included so video can seek.
fn download(app: &App, request: Request, query: &str) -> std::io::Result<()> {
    let Some(path) = param(query, "path") else {
        return failure(request, 400, "missing path".into());
    };
    let range = header_value(&request, "Range").map(str::to_string);
    let stream = match app.camera.open_file(&path, range.as_deref()) {
        Ok(s) if matches!(s.status, 200 | 206) => s,
        Ok(s) => return failure(request, 502, format!("camera answered HTTP {}", s.status)),
        Err(e) => return failure(request, status_of(&e), e.to_string()),
    };
    let name: String = path
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or_default()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || "._-".contains(*c))
        .collect();
    let kind = match name
        .rsplit('.')
        .next()
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("mp4") => "video/mp4",
        Some("mov") => "video/quicktime",
        _ => "application/octet-stream",
    };
    let disposition = if param(query, "inline").is_some() {
        "inline"
    } else {
        "attachment"
    };
    let mut headers = vec![
        header("Content-Type", kind),
        header("X-Content-Type-Options", "nosniff"),
        header("Accept-Ranges", "bytes"),
        header(
            "Content-Disposition",
            &format!("{disposition}; filename=\"{name}\""),
        ),
    ];
    if let Some(value) = stream.content_range.as_deref().filter(|v| v.is_ascii()) {
        headers.push(header("Content-Range", value));
    }
    request.respond(
        Response::new(
            StatusCode(stream.status),
            headers,
            stream.body,
            stream.content_length.map(|n| n as usize),
            None,
        )
        .with_chunked_threshold(usize::MAX),
    )
}
