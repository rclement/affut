//! Resumable download of a camera file, for any protocol with ranged reads.

use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use crate::camera::Camera;
use crate::error::{Error, Result};
use crate::types::MediaFile;

/// Download into `dir`, resuming a previous `.part` file when the camera
/// honours ranges. `progress` receives the number of bytes on disk.
pub fn download(
    camera: &dyn Camera,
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
        let mut stream = camera.open_file(&file.path, range.as_deref())?;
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

/// The name comes from the camera, so it must not be able to leave `dir`.
fn safe_file_name(name: &str) -> Result<&str> {
    if name.is_empty() || name == "." || name == ".." || name.contains(['/', '\\', '\0']) {
        return Err(Error::Invalid(format!("unsafe file name {name:?}")));
    }
    Ok(name)
}
