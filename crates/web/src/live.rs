//! Browsers cannot play RTSP, so ffmpeg turns the stream into MJPEG.

use std::io::{Read, Write};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use birdcam_core::types::Mode;
use birdcam_core::{Error, Result};
use tiny_http::{Request, Response};

use crate::App;

pub fn ffmpeg() -> String {
    std::env::var("BIRDCAM_FFMPEG").unwrap_or_else(|_| "ffmpeg".into())
}

pub(crate) fn has_ffmpeg() -> bool {
    Command::new(ffmpeg())
        .arg("-version")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

/// The URL comes from the camera and is handed to external programs, which
/// understand far more than RTSP (files, pipes...).
pub fn checked_stream_url(url: &str) -> Result<String> {
    if url.starts_with("rtsp://") {
        Ok(url.to_string())
    } else {
        Err(Error::Invalid(format!("not an RTSP URL: {url:?}")))
    }
}

/// A running ffmpeg. On drop it is asked to quit, so that it closes its RTSP
/// session; the camera would otherwise keep the session open.
struct Transcoder(Child);

impl Drop for Transcoder {
    fn drop(&mut self) {
        if let Some(mut stdin) = self.0.stdin.take() {
            let _ = stdin.write_all(b"q");
        }
        // Keep reading, or ffmpeg blocks on a full pipe and never sees the q.
        if let Some(mut stdout) = self.0.stdout.take() {
            std::thread::spawn(move || std::io::copy(&mut stdout, &mut std::io::sink()));
        }
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline {
            if !matches!(self.0.try_wait(), Ok(None)) {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn start(app: &App) -> Result<Transcoder> {
    app.camera.set_mode(Mode::Video)?;
    let url = checked_stream_url(&app.camera.live_links()?.video)?;
    let child = Command::new(ffmpeg())
        .args(["-loglevel", "error"])
        .args(["-rtsp_transport", "tcp", "-timeout", "10000000"])
        .args(["-fflags", "nobuffer", "-flags", "low_delay", "-i", &url])
        .args(["-an", "-vf", "fps=12,scale='min(960,iw)':-2", "-q:v", "6"])
        .args(["-f", "mpjpeg", "-boundary_tag", "ffmpeg", "pipe:1"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    Ok(Transcoder(child))
}

pub(crate) fn mjpeg(app: &App, request: Request) -> std::io::Result<()> {
    let generation = app.stream.fetch_add(1, Ordering::SeqCst) + 1;
    let mut child = match start(app) {
        Ok(child) => child,
        Err(e) => {
            return request.respond(Response::from_string(e.to_string()).with_status_code(502));
        }
    };
    // Borrowed, the transcoder shuts it down.
    let video = child.0.stdout.as_mut().expect("stdout is piped");
    let mut buffer = vec![0; 32 * 1024];
    // Wait for data, so a dead stream is reported as an error.
    let mut n = video.read(&mut buffer)?;
    if n == 0 {
        let reason = "ffmpeg produced no video; see the server terminal";
        return request.respond(Response::from_string(reason).with_status_code(502));
    }
    let mut out = request.into_writer();
    out.write_all(
        b"HTTP/1.1 200 OK\r\n\
          Content-Type: multipart/x-mixed-replace; boundary=ffmpeg\r\n\
          Cache-Control: no-store\r\n\
          Connection: close\r\n\r\n",
    )?;
    while n > 0 && app.stream.load(Ordering::SeqCst) == generation {
        out.write_all(&buffer[..n])?;
        out.flush()?;
        n = video.read(&mut buffer)?;
    }
    out.write_all(b"\r\n--ffmpeg--\r\n")?;
    out.flush()
}
