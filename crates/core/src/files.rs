//! Media file access: URL derivation, thumbnails, resumable download.

use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::camera::Camera;
use crate::error::{Error, Result};
use crate::protocol::{cmd, encode};
use crate::types::MediaFile;

/// `A:\DCIM\X\Y.MP4` becomes `DCIM/X/Y.MP4`, percent-encoded so a crafted
/// path cannot smuggle a query string (and so a command) into the URL.
pub fn device_path_to_url_path(path: &str) -> Result<String> {
    let without_drive = match path.split_once(':') {
        Some((drive, rest)) if drive.len() == 1 => rest,
        _ => path,
    };
    let segments: Vec<&str> = without_drive
        .split(['\\', '/'])
        .filter(|s| !s.is_empty())
        .collect();
    if segments.is_empty() || segments.iter().any(|s| *s == "." || *s == "..") {
        return Err(Error::Invalid(format!("bad device path {path:?}")));
    }
    Ok(segments
        .iter()
        .map(|s| encode(s))
        .collect::<Vec<_>>()
        .join("/"))
}

/// An open download from the camera.
pub struct MediaStream {
    pub status: u16,
    pub content_type: Option<String>,
    pub content_length: Option<u64>,
    pub content_range: Option<String>,
    pub body: Box<dyn Read + Send>,
}

impl Camera {
    pub fn thumbnail(&self, device_path: &str) -> Result<Vec<u8>> {
        let url = format!(
            "http://{}/{}?custom=1&cmd={}",
            self.host,
            device_path_to_url_path(device_path)?,
            cmd::THUMBNAIL
        );
        self.transport.get(cmd::THUMBNAIL, &url)
    }

    /// Open a file, optionally with an HTTP `Range` header value. Does not wait
    /// for the control queue, so it can run beside other requests.
    pub fn open_file(&self, device_path: &str, range: Option<&str>) -> Result<MediaStream> {
        let url = format!(
            "http://{}/{}",
            self.host,
            device_path_to_url_path(device_path)?
        );
        let mut request = self
            .transport
            .agent
            .get(&url)
            .config()
            .timeout_connect(Some(Duration::from_secs(5)))
            .timeout_recv_response(Some(Duration::from_secs(15)))
            .timeout_recv_body(Some(Duration::from_secs(3600)))
            .build();
        if let Some(range) = range {
            request = request.header("Range", range);
        }
        let response = request
            .call()
            .map_err(|e| Error::Unreachable(e.to_string()))?;
        let header = |name: &str| {
            response
                .headers()
                .get(name)
                .and_then(|v| v.to_str().ok())
                .map(str::to_string)
        };
        Ok(MediaStream {
            status: response.status().as_u16(),
            content_type: header("content-type"),
            content_length: header("content-length").and_then(|v| v.parse().ok()),
            content_range: header("content-range"),
            body: Box::new(response.into_body().into_reader()),
        })
    }

    /// Download into `dir`, resuming a previous `.part` file when the camera
    /// honours ranges. `progress` receives the number of bytes on disk.
    pub fn download(
        &self,
        file: &MediaFile,
        dir: &Path,
        mut progress: impl FnMut(u64),
    ) -> Result<PathBuf> {
        let name = safe_file_name(&file.name)?;
        fs::create_dir_all(dir)?;
        let target = dir.join(name);
        let part = dir.join(format!("{name}.part"));
        if let (Ok(meta), Some(size)) = (fs::metadata(&target), file.size)
            && meta.len() == size
        {
            progress(size);
            return Ok(target);
        }

        let mut have = fs::metadata(&part).map_or(0, |m| m.len());
        // A part file that cannot belong to this file is started over.
        if file.size.is_none_or(|size| have > size) {
            have = 0;
        }
        if have == 0 || file.size != Some(have) {
            let range = (have > 0).then(|| format!("bytes={have}-"));
            let mut stream = self.open_file(&file.path, range.as_deref())?;
            let append = match stream.status {
                206 if stream
                    .content_range
                    .as_deref()
                    .is_some_and(|r| r.starts_with(&format!("bytes {have}-"))) =>
                {
                    true
                }
                200 => false,
                status => return Err(Error::Http(status)),
            };
            if !append {
                have = 0;
            }
            let mut out = OpenOptions::new()
                .create(true)
                .write(true)
                .append(append)
                .truncate(!append)
                .open(&part)?;
            let mut buffer = vec![0; 64 * 1024];
            loop {
                let n = stream.body.read(&mut buffer)?;
                if n == 0 {
                    break;
                }
                out.write_all(&buffer[..n])?;
                have += n as u64;
                progress(have);
            }
            out.flush()?;
        }

        match file.size {
            Some(size) if size != have => Err(Error::Invalid(format!(
                "incomplete download of {name}: {have} of {size} bytes"
            ))),
            _ => {
                fs::rename(&part, &target)?;
                Ok(target)
            }
        }
    }
}

/// The name comes from the camera, so it must not be able to leave `dir`.
fn safe_file_name(name: &str) -> Result<&str> {
    if name.is_empty() || name == "." || name == ".." || name.contains(['/', '\\', '\0']) {
        return Err(Error::Invalid(format!("unsafe file name {name:?}")));
    }
    Ok(name)
}
