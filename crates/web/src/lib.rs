//! Local web app: a small JSON API in front of the camera, plus static files.
//!
//! There is no login, so it only listens on loopback. A `Host` check blocks DNS
//! rebinding, and writes need a custom header that other sites cannot send.

mod api;
mod live;

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use birdcam_core::types::DeviceInfo;
use birdcam_core::{Camera, start_heartbeat};
use tiny_http::{Header, Method, Request, Response, Server};

pub use live::{checked_stream_url, ffmpeg};

const HEARTBEAT: Duration = Duration::from_secs(3);

pub(crate) struct App {
    pub(crate) camera: Arc<dyn Camera>,
    pub(crate) connected: AtomicBool,
    /// Bumped to end the running live stream.
    pub(crate) stream: AtomicU64,
    /// The camera's details and when they were read.
    pub(crate) details: Mutex<Option<(Instant, DeviceInfo)>>,
    assets: Option<PathBuf>,
}

pub fn serve(
    camera: Arc<dyn Camera>,
    listen: SocketAddr,
    assets: Option<PathBuf>,
) -> std::io::Result<()> {
    if !listen.ip().is_loopback() {
        return Err(std::io::Error::other(
            "the web app has no login; listen on a loopback address",
        ));
    }
    let server = Server::http(listen).map_err(std::io::Error::other)?;
    let app = Arc::new(App {
        camera,
        connected: AtomicBool::new(false),
        stream: AtomicU64::new(0),
        details: Mutex::new(None),
        assets,
    });
    let state = app.clone();
    let _heartbeat = start_heartbeat(app.camera.clone(), HEARTBEAT, move |up| {
        state.connected.store(up, Ordering::Relaxed);
        eprintln!("camera {}", if up { "connected" } else { "unreachable" });
    });
    println!("open http://{listen}");
    for request in server.incoming_requests() {
        let app = app.clone();
        std::thread::spawn(move || handle(&app, request, listen.port()));
    }
    Ok(())
}

pub(crate) fn header(name: &str, value: &str) -> Header {
    Header::from_bytes(name, value).expect("header is ascii")
}

fn header_value<'a>(request: &'a Request, name: &'static str) -> Option<&'a str> {
    request
        .headers()
        .iter()
        .find(|h| h.field.equiv(name))
        .map(|h| h.value.as_str())
}

fn allowed(request: &Request, port: u16) -> bool {
    let host_ok = header_value(request, "Host").is_some_and(|h| {
        ["127.0.0.1", "localhost", "[::1]"]
            .iter()
            .any(|name| h == format!("{name}:{port}"))
    });
    let write_ok = *request.method() == Method::Get || header_value(request, "X-Birdcam").is_some();
    host_ok && write_ok
}

fn handle(app: &App, request: Request, port: u16) {
    if !allowed(&request, port) {
        let _ = request.respond(Response::from_string("forbidden").with_status_code(403));
        return;
    }
    let url = request.url().to_string();
    let (path, query) = url.split_once('?').unwrap_or((&url, ""));
    let sent = if path.starts_with("/api/") {
        api::handle(app, request, path, query)
    } else {
        asset(app, request, path)
    };
    if let Err(e) = sent {
        // Browsers drop connections all the time (thumbnails, video seeking).
        if !matches!(
            e.kind(),
            std::io::ErrorKind::BrokenPipe | std::io::ErrorKind::ConnectionReset
        ) {
            eprintln!("{path}: {e}");
        }
    }
}

fn asset(app: &App, request: Request, path: &str) -> std::io::Result<()> {
    let (file, content_type, builtin) = match path {
        "/" => (
            "index.html",
            "text/html; charset=utf-8",
            include_str!("../static/index.html"),
        ),
        "/app.js" => (
            "app.js",
            "text/javascript; charset=utf-8",
            include_str!("../static/app.js"),
        ),
        "/style.css" => (
            "style.css",
            "text/css; charset=utf-8",
            include_str!("../static/style.css"),
        ),
        "/favicon.svg" => (
            "favicon.svg",
            "image/svg+xml",
            include_str!("../static/favicon.svg"),
        ),
        _ => return request.respond(Response::empty(404)),
    };
    // The favicon carries its own style sheet, for light and dark.
    let policy = if content_type == "image/svg+xml" {
        "default-src 'self'; style-src 'unsafe-inline'"
    } else {
        "default-src 'self'"
    };
    let body = match &app.assets {
        Some(dir) => std::fs::read_to_string(dir.join(file))?,
        None => builtin.to_string(),
    };
    request.respond(
        Response::from_string(body)
            .with_header(header("Content-Type", content_type))
            .with_header(header("Content-Security-Policy", policy))
            .with_header(header("Cache-Control", "no-store")),
    )
}
