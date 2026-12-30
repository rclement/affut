//! HTTP `?custom=1&cmd=N` commands with XML replies and RTSP video, as found
//! on cameras built around Novatek chips.

mod commands;
mod xml;

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use chrono::NaiveDateTime;

pub use commands::{cmd, is_destructive, is_query, timeout};

use crate::camera::{Camera, Confirmed, MediaStream, Options};
use crate::error::{Error, Result};
use crate::transport::{Exchange, Request, Transport};
use crate::types::{BatteryLevel, DeviceInfo, LiveLinks, MediaFile, Mode, Setting};

/// Handle on one camera. Cheap to clone; clones share the request queue.
#[derive(Clone)]
pub struct Novatek {
    host: String,
    transport: Arc<Transport>,
    timeout: Option<Duration>,
}

enum Arg<'a> {
    None,
    Int(i64),
    Text(&'a str),
}

/// Percent-encode a query value or path segment. `:` and `\` are left alone
/// because device paths are made of them.
fn encode(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for b in value.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~:\\".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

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

fn redact_body(body: &str) -> String {
    const OPEN: &str = "<PASSPHRASE>";
    match (body.find(OPEN), body.find("</PASSPHRASE>")) {
        (Some(a), Some(b)) if a + OPEN.len() <= b => {
            format!("{}***{}", &body[..a + OPEN.len()], &body[b..])
        }
        // A truncated or odd document: drop everything after the tag.
        (Some(a), _) => format!("{}***", &body[..a + OPEN.len()]),
        _ => body.to_string(),
    }
}

fn redact_url(command: u32, url: &str) -> String {
    match url.split_once("&str=") {
        Some((head, _)) if command == cmd::SET_WIFI_PASSWORD => format!("{head}&str=***"),
        _ => url.to_string(),
    }
}

impl Novatek {
    /// `host` is an IP or host name, optionally with `:port`.
    pub fn new(host: impl Into<String>) -> Self {
        Self::with_options(host, Options::default())
    }

    pub fn with_options(host: impl Into<String>, options: Options) -> Self {
        Self {
            host: host.into(),
            transport: Arc::new(Transport::new(options.on_exchange, redact_body)),
            timeout: options.timeout,
        }
    }

    fn get(&self, command: u32, url: &str) -> Result<Vec<u8>> {
        self.transport.get(Request {
            url,
            log_url: &redact_url(command, url),
            timeout: self.timeout.unwrap_or_else(|| timeout(command)),
            retry: is_query(command),
        })
    }

    fn request(&self, command: u32, arg: Arg) -> Result<String> {
        let mut url = format!("http://{}/?custom=1&cmd={command}", self.host);
        match arg {
            Arg::None => {}
            Arg::Int(v) => url.push_str(&format!("&par={v}")),
            Arg::Text(v) => url.push_str(&format!("&str={}", encode(v))),
        }
        let body = self.get(command, &url)?;
        Ok(String::from_utf8_lossy(&body).into_owned())
    }

    /// Send a command and require a zero status.
    fn action(&self, command: u32, arg: Arg) -> Result<()> {
        let body = self.request(command, arg)?;
        let doc = xml::parse(command, &body)?;
        match status(&doc) {
            Some(0) => Ok(()),
            Some(status) => Err(Error::Rejected {
                cmd: command,
                status,
            }),
            None => Err(unparsed(command, "no status")),
        }
    }

    /// Read one field of a query reply.
    fn field(&self, command: u32, tag: &str) -> Result<String> {
        let body = self.request(command, Arg::None)?;
        let doc = xml::parse(command, &body)?;
        if let Some(status) = status(&doc).filter(|s| *s != 0) {
            return Err(Error::Rejected {
                cmd: command,
                status,
            });
        }
        xml::text(&doc, tag).ok_or_else(|| unparsed(command, &format!("no <{tag}>")))
    }

    fn value(&self, command: u32) -> Result<i64> {
        self.field(command, "Value")?
            .parse()
            .map_err(|_| unparsed(command, "value is not a number"))
    }

    /// Current value of every setting, keyed by command id.
    fn current_values(&self) -> Result<BTreeMap<u32, i64>> {
        let body = self.request(cmd::CURRENT_VALUES, Arg::None)?;
        Ok(xml::current_values(&xml::parse(
            cmd::CURRENT_VALUES,
            &body,
        )?))
    }

    fn settings_menu(&self) -> Result<Vec<Setting>> {
        let body = self.request(cmd::SETTINGS_MENU, Arg::Text("all"))?;
        let menu = xml::settings_menu(&xml::parse(cmd::SETTINGS_MENU, &body)?);
        if menu.is_empty() {
            return Err(unparsed(cmd::SETTINGS_MENU, "no settings"));
        }
        Ok(menu)
    }
}

impl Camera for Novatek {
    fn host(&self) -> &str {
        &self.host
    }

    fn history(&self) -> Vec<Exchange> {
        self.transport.history()
    }

    fn heartbeat(&self) -> Result<()> {
        self.action(cmd::HEARTBEAT, Arg::None)
    }

    /// Fields the camera does not support are left empty.
    fn info(&self) -> Result<DeviceInfo> {
        fn optional<T>(r: Result<T>) -> Result<Option<T>> {
            match r {
                Ok(v) => Ok(Some(v)),
                Err(e @ Error::Unreachable(_)) => Err(e),
                Err(_) => Ok(None),
            }
        }
        let battery = optional(self.value(cmd::BATTERY))?;
        Ok(DeviceInfo {
            ssid: optional(self.field(cmd::WIFI_INFO, "SSID"))?,
            firmware: optional(self.field(cmd::FIRMWARE_VERSION, "String"))?,
            battery,
            battery_level: battery.and_then(battery_level),
            card_state: optional(self.value(cmd::CARD_STATE))?,
            card_free: optional(self.value(cmd::CARD_FREE))?,
            card_total: optional(self.value(cmd::CARD_TOTAL))?,
            recording: optional(self.value(cmd::RECORDING_STATE))?,
        })
    }

    /// Switches to video mode, which serves the stream. Falls back to the
    /// usual RTSP path if the reply is unusable.
    fn live_links(&self) -> Result<LiveLinks> {
        self.set_mode(Mode::Video)?;
        let body = self.request(cmd::LIVE_LINKS, Arg::None)?;
        let links = xml::parse(cmd::LIVE_LINKS, &body)
            .ok()
            .and_then(|d| xml::live_links(&d));
        Ok(links.unwrap_or_else(|| {
            let ip = self.host.split(':').next().unwrap_or(&self.host);
            LiveLinks {
                video: format!("rtsp://{ip}/xxx.mov"),
                photo: None,
            }
        }))
    }

    fn settings(&self) -> Result<Vec<Setting>> {
        let mut settings = self.settings_menu()?;
        let values = self.current_values()?;
        for s in &mut settings {
            s.current = values.get(&s.id).copied();
        }
        Ok(settings)
    }

    /// Checks first that the camera offers that choice.
    fn set_setting(&self, key: &str, wanted: &str) -> Result<()> {
        let menu = self.settings_menu()?;
        let setting = menu
            .iter()
            .find(|s| s.key.eq_ignore_ascii_case(key))
            .ok_or_else(|| Error::Invalid(format!("unknown setting {key:?}")))?;
        let choice = setting.choice(wanted).ok_or_else(|| {
            let labels: Vec<_> = setting.choices.iter().map(|c| c.label.as_str()).collect();
            Error::Invalid(format!(
                "{} has no choice {wanted:?}; choose from: {}",
                setting.key,
                labels.join(", ")
            ))
        })?;
        self.action(setting.id, Arg::Int(choice.value))
    }

    fn set_mode(&self, mode: Mode) -> Result<()> {
        let value = match mode {
            Mode::Photo => 0,
            Mode::Video => 1,
            Mode::Playback => 2,
        };
        self.action(cmd::SET_MODE, Arg::Int(value))
    }

    fn take_photo(&self) -> Result<()> {
        self.action(cmd::TAKE_PHOTO, Arg::None)
    }

    fn record(&self, on: bool) -> Result<()> {
        self.action(cmd::RECORD, Arg::Int(on.into()))
    }

    fn set_clock(&self, at: NaiveDateTime) -> Result<()> {
        let date = at.format("%Y-%m-%d").to_string();
        let time = at.format("%H:%M:%S").to_string();
        self.action(cmd::SET_DATE, Arg::Text(&date))?;
        self.action(cmd::SET_TIME, Arg::Text(&time))
    }

    fn files(&self) -> Result<Vec<MediaFile>> {
        let body = self.request(cmd::LIST_FILES, Arg::None)?;
        let doc = xml::parse(cmd::LIST_FILES, &body)?;
        if let Some(status) = status(&doc).filter(|s| *s != 0) {
            return Err(Error::Rejected {
                cmd: cmd::LIST_FILES,
                status,
            });
        }
        Ok(xml::files(&doc))
    }

    fn thumbnail(&self, path: &str) -> Result<Vec<u8>> {
        let url = format!(
            "http://{}/{}?custom=1&cmd={}",
            self.host,
            device_path_to_url_path(path)?,
            cmd::THUMBNAIL
        );
        self.get(cmd::THUMBNAIL, &url)
    }

    /// Does not wait for the control queue, so it can run beside other requests.
    fn open_file(&self, path: &str, range: Option<&str>) -> Result<MediaStream> {
        let url = format!("http://{}/{}", self.host, device_path_to_url_path(path)?);
        self.transport.open(&url, range)
    }

    fn delete_file(&self, path: &str, _: Confirmed) -> Result<()> {
        self.action(cmd::DELETE_FILE, Arg::Text(path))
    }

    fn format_card(&self, _: Confirmed) -> Result<()> {
        self.action(cmd::FORMAT_CARD, Arg::Int(1))
    }

    fn factory_reset(&self, _: Confirmed) -> Result<()> {
        self.action(cmd::FACTORY_RESET, Arg::Int(1))
    }

    fn set_wifi_name(&self, name: &str, _: Confirmed) -> Result<()> {
        if name.is_empty() || name.len() > 32 {
            return Err(Error::Invalid("WiFi name must be 1-32 bytes".into()));
        }
        self.action(cmd::SET_WIFI_NAME, Arg::Text(name))
    }

    fn set_wifi_password(&self, password: &str, _: Confirmed) -> Result<()> {
        if !(8..=63).contains(&password.len()) || !password.is_ascii() {
            return Err(Error::Invalid(
                "WiFi password must be 8-63 ASCII characters".into(),
            ));
        }
        self.action(cmd::SET_WIFI_PASSWORD, Arg::Text(password))
    }

    fn restart_wifi(&self, _: Confirmed) -> Result<()> {
        self.request(cmd::RESTART_WIFI, Arg::None).map(drop)
    }

    /// Firmware update is always refused.
    fn raw(
        &self,
        command: u32,
        par: Option<i64>,
        text: Option<&str>,
        confirmed: Option<Confirmed>,
    ) -> Result<String> {
        if command == cmd::FIRMWARE_UPDATE {
            return Err(Error::Blocked(
                command,
                "firmware update can brick the camera",
            ));
        }
        if is_destructive(command) && confirmed.is_none() {
            return Err(Error::Blocked(command, "destructive, needs confirmation"));
        }
        let arg = match (par, text) {
            (Some(_), Some(_)) => {
                return Err(Error::Invalid("give either par or str, not both".into()));
            }
            (Some(v), None) => Arg::Int(v),
            (None, Some(v)) => Arg::Text(v),
            (None, None) => Arg::None,
        };
        let reply = self.request(command, arg)?;
        // The history holds the masked copy of what was just received.
        Ok(if command == cmd::WIFI_INFO {
            redact_body(&reply)
        } else {
            reply
        })
    }
}

fn status(doc: &roxmltree::Document) -> Option<i64> {
    xml::text(doc, "Status")?.parse().ok()
}

fn unparsed(cmd: u32, reason: &str) -> Error {
    Error::Unparsed {
        cmd,
        reason: reason.into(),
    }
}

/// The scale commonly reported for this protocol family, where 4 is
/// "exhausted". Not verified on hardware beyond the value 1.
fn battery_level(raw: i64) -> Option<BatteryLevel> {
    match raw {
        0 => Some(BatteryLevel::Full),
        1 => Some(BatteryLevel::Medium),
        2 => Some(BatteryLevel::Low),
        3 | 4 => Some(BatteryLevel::Empty),
        5 => Some(BatteryLevel::Charging),
        _ => None,
    }
}
