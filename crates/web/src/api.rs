use std::io::Read;
use std::sync::atomic::Ordering;

use birdcam_core::types::Mode;
use birdcam_core::{Confirmed, Error, Result};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use tiny_http::{Method, Request, Response, StatusCode};

use crate::{App, header, header_value, live};

#[derive(Deserialize)]
struct SettingBody {
    key: String,
    value: String,
}

#[derive(Deserialize)]
struct ModeBody {
    mode: Mode,
}

#[derive(Deserialize)]
struct RecordBody {
    on: bool,
}

#[derive(Deserialize)]
struct WifiBody {
    on: bool,
    address: String,
}

#[derive(Deserialize)]
struct DeleteBody {
    path: String,
    #[serde(default)]
    confirm: bool,
}

#[derive(Deserialize)]
struct RawBody {
    cmd: u32,
    par: Option<i64>,
    str: Option<String>,
    #[serde(default)]
    confirm: bool,
}

#[derive(Deserialize)]
struct MaintenanceBody {
    action: String,
    #[serde(default)]
    value: String,
    #[serde(default)]
    confirm: bool,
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

fn confirmed(confirm: bool) -> Result<Confirmed> {
    if confirm {
        Ok(Confirmed)
    } else {
        Err(Error::Invalid("this operation needs confirmation".into()))
    }
}

fn route(app: &App, request: &mut Request, path: &str, get: bool) -> Result<Option<Value>> {
    let camera = &app.camera;
    let ok = json!({ "ok": true });
    let value = match (get, path) {
        (true, "/api/status") => {
            let connected = app.connected.load(Ordering::Relaxed);
            match camera.info() {
                Ok(info) => json!({ "connected": true, "host": camera.host(), "info": info }),
                Err(e) => json!({
                    "connected": connected,
                    "host": camera.host(),
                    "error": e.to_string(),
                }),
            }
        }
        (true, "/api/settings") => json!(camera.settings()?),
        (true, "/api/files") => json!(camera.files()?),
        (true, "/api/live") => {
            let links = camera.live_links()?;
            json!({ "video": links.video, "photo": links.photo, "ffmpeg": live::has_ffmpeg() })
        }
        (true, "/api/cameras") => json!(birdcam_ble::scan()?),
        (true, "/api/log") => json!(camera.history()),
        (false, "/api/settings") => {
            let b: SettingBody = body(request)?;
            camera.set_setting(&b.key, &b.value)?;
            ok
        }
        (false, "/api/wifi") => {
            let b: WifiBody = body(request)?;
            birdcam_ble::set_wifi(b.on, Some(&b.address))?;
            ok
        }
        (false, "/api/mode") => {
            let b: ModeBody = body(request)?;
            camera.set_mode(b.mode)?;
            ok
        }
        (false, "/api/photo") => {
            camera.take_photo()?;
            ok
        }
        (false, "/api/record") => {
            let b: RecordBody = body(request)?;
            camera.record(b.on)?;
            ok
        }
        (false, "/api/time-sync") => {
            camera.sync_clock()?;
            ok
        }
        (false, "/api/live/stop") => {
            app.stream.fetch_add(1, Ordering::SeqCst);
            ok
        }
        (false, "/api/files/delete") => {
            let b: DeleteBody = body(request)?;
            camera.delete_file(&b.path, confirmed(b.confirm)?)?;
            ok
        }
        (false, "/api/raw") => {
            let b: RawBody = body(request)?;
            let text = b.str.as_deref().filter(|s| !s.is_empty());
            let reply = camera.raw(b.cmd, b.par, text, b.confirm.then_some(Confirmed))?;
            json!({ "reply": reply })
        }
        (false, "/api/maintenance") => {
            let b: MaintenanceBody = body(request)?;
            let yes = confirmed(b.confirm)?;
            match b.action.as_str() {
                "format" => camera.format_card(yes)?,
                "reset" => camera.factory_reset(yes)?,
                "wifi-name" => camera.set_wifi_name(&b.value, yes)?,
                "wifi-password" => camera.set_wifi_password(&b.value, yes)?,
                "wifi-restart" => camera.restart_wifi(yes)?,
                other => return Err(Error::Invalid(format!("unknown action {other:?}"))),
            }
            ok
        }
        _ => return Ok(None),
    };
    Ok(Some(value))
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
