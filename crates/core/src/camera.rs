//! What every camera can be asked to do, whatever its protocol.

use std::io::Read;
use std::time::Duration;

use chrono::NaiveDateTime;

use crate::error::{Error, Result};
use crate::transport::Exchange;
use crate::types::{DeviceInfo, LiveLinks, MediaFile, Mode, Setting};

/// Proof that the user explicitly asked for a destructive operation.
#[derive(Debug, Clone, Copy)]
pub struct Confirmed;

/// Callback receiving each control request.
pub type Sink = Box<dyn Fn(&Exchange) + Send + Sync>;

#[derive(Default)]
pub struct Options {
    /// Override every per-command timeout.
    pub timeout: Option<Duration>,
    /// Called for each control request, for tracing.
    pub on_exchange: Option<Sink>,
}

/// An open download from the camera.
pub struct MediaStream {
    pub status: u16,
    pub content_type: Option<String>,
    pub content_length: Option<u64>,
    pub content_range: Option<String>,
    pub body: Box<dyn Read + Send>,
}

/// One camera. A protocol implements what its hardware supports; the rest
/// answers [`Error::Unsupported`].
pub trait Camera: Send + Sync {
    fn host(&self) -> &str;

    /// Recent control requests, secrets masked.
    fn history(&self) -> Vec<Exchange> {
        Vec::new()
    }

    /// Cheap keep-alive.
    fn heartbeat(&self) -> Result<()>;

    /// Identity and health. Fails only if the camera cannot be reached.
    fn info(&self) -> Result<DeviceInfo>;

    /// Where the live view is. May first put the camera in the right mode.
    fn live_links(&self) -> Result<LiveLinks>;

    fn settings(&self) -> Result<Vec<Setting>> {
        Err(Error::Unsupported("settings"))
    }

    /// Change a setting, by choice label or number.
    fn set_setting(&self, _key: &str, _wanted: &str) -> Result<()> {
        Err(Error::Unsupported("settings"))
    }

    fn set_mode(&self, _mode: Mode) -> Result<()> {
        Err(Error::Unsupported("modes"))
    }

    fn take_photo(&self) -> Result<()> {
        Err(Error::Unsupported("photo"))
    }

    fn record(&self, _on: bool) -> Result<()> {
        Err(Error::Unsupported("recording"))
    }

    /// Set the camera clock to the given local time.
    fn set_clock(&self, _at: NaiveDateTime) -> Result<()> {
        Err(Error::Unsupported("clock"))
    }

    fn sync_clock(&self) -> Result<()> {
        self.set_clock(chrono::Local::now().naive_local())
    }

    fn files(&self) -> Result<Vec<MediaFile>> {
        Err(Error::Unsupported("files"))
    }

    fn thumbnail(&self, _path: &str) -> Result<Vec<u8>> {
        Err(Error::Unsupported("thumbnails"))
    }

    /// Open a file, optionally with an HTTP `Range` header value.
    fn open_file(&self, _path: &str, _range: Option<&str>) -> Result<MediaStream> {
        Err(Error::Unsupported("downloads"))
    }

    fn delete_file(&self, _path: &str, _: Confirmed) -> Result<()> {
        Err(Error::Unsupported("deleting files"))
    }

    fn format_card(&self, _: Confirmed) -> Result<()> {
        Err(Error::Unsupported("formatting the card"))
    }

    fn factory_reset(&self, _: Confirmed) -> Result<()> {
        Err(Error::Unsupported("factory reset"))
    }

    fn set_wifi_name(&self, _name: &str, _: Confirmed) -> Result<()> {
        Err(Error::Unsupported("renaming the network"))
    }

    fn set_wifi_password(&self, _password: &str, _: Confirmed) -> Result<()> {
        Err(Error::Unsupported("changing the password"))
    }

    fn restart_wifi(&self, _: Confirmed) -> Result<()> {
        Err(Error::Unsupported("restarting WiFi"))
    }

    /// Send a protocol-level command, for exploration.
    fn raw(
        &self,
        _command: u32,
        _par: Option<i64>,
        _text: Option<&str>,
        _confirmed: Option<Confirmed>,
    ) -> Result<String> {
        Err(Error::Unsupported("raw commands"))
    }
}
