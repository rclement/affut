use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use chrono::NaiveDateTime;

use crate::error::{Error, Result};
use crate::protocol::{self, cmd, encode};
use crate::transport::{Exchange, Transport};
use crate::types::{DeviceInfo, LiveLinks, MediaFile, Mode, Setting};
use crate::xml;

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

/// Handle on one camera. Cheap to clone; clones share the request queue.
#[derive(Clone)]
pub struct Camera {
    pub(crate) host: String,
    pub(crate) transport: Arc<Transport>,
}

enum Arg<'a> {
    None,
    Int(i64),
    Text(&'a str),
}

impl Camera {
    /// `host` is an IP or host name, optionally with `:port`.
    pub fn new(host: impl Into<String>) -> Self {
        Self::with_options(host, Options::default())
    }

    pub fn with_options(host: impl Into<String>, options: Options) -> Self {
        Self {
            host: host.into(),
            transport: Arc::new(Transport::new(options.timeout, options.on_exchange)),
        }
    }

    pub fn host(&self) -> &str {
        &self.host
    }

    pub fn history(&self) -> Vec<Exchange> {
        self.transport.history()
    }

    fn request(&self, command: u32, arg: Arg) -> Result<String> {
        let mut url = format!("http://{}/?custom=1&cmd={command}", self.host);
        match arg {
            Arg::None => {}
            Arg::Int(v) => url.push_str(&format!("&par={v}")),
            Arg::Text(v) => url.push_str(&format!("&str={}", encode(v))),
        }
        let body = self.transport.get(command, &url)?;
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

    pub fn firmware(&self) -> Result<String> {
        self.field(cmd::FIRMWARE_VERSION, "String")
    }

    pub fn ssid(&self) -> Result<String> {
        self.field(cmd::WIFI_INFO, "SSID")
    }

    pub fn heartbeat(&self) -> Result<()> {
        self.action(cmd::HEARTBEAT, Arg::None)
    }

    /// Identity and health. Fails only if the camera cannot be reached; fields
    /// the camera does not support are left empty.
    pub fn info(&self) -> Result<DeviceInfo> {
        fn optional<T>(r: Result<T>) -> Result<Option<T>> {
            match r {
                Ok(v) => Ok(Some(v)),
                Err(e @ Error::Unreachable(_)) => Err(e),
                Err(_) => Ok(None),
            }
        }
        Ok(DeviceInfo {
            ssid: optional(self.ssid())?,
            firmware: optional(self.firmware())?,
            battery: optional(self.value(cmd::BATTERY))?,
            card_state: optional(self.value(cmd::CARD_STATE))?,
            card_free: optional(self.value(cmd::CARD_FREE))?,
            card_total: optional(self.value(cmd::CARD_TOTAL))?,
            recording: optional(self.value(cmd::RECORDING_STATE))?,
        })
    }

    /// Current value of every setting, keyed by command id.
    pub fn current_values(&self) -> Result<BTreeMap<u32, i64>> {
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

    pub fn settings(&self) -> Result<Vec<Setting>> {
        let mut settings = self.settings_menu()?;
        let values = self.current_values()?;
        for s in &mut settings {
            s.current = values.get(&s.id).copied();
        }
        Ok(settings)
    }

    /// Change a setting, after checking the camera offers that choice.
    pub fn set_setting(&self, key: &str, wanted: &str) -> Result<()> {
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

    pub fn set_mode(&self, mode: Mode) -> Result<()> {
        self.action(cmd::SET_MODE, Arg::Int(mode as i64))
    }

    pub fn take_photo(&self) -> Result<()> {
        self.action(cmd::TAKE_PHOTO, Arg::None)
    }

    pub fn record(&self, on: bool) -> Result<()> {
        self.action(cmd::RECORD, Arg::Int(on.into()))
    }

    /// Set the camera clock to the given local time.
    pub fn set_clock(&self, at: NaiveDateTime) -> Result<()> {
        let date = at.format("%Y-%m-%d").to_string();
        let time = at.format("%H:%M:%S").to_string();
        self.action(cmd::SET_DATE, Arg::Text(&date))?;
        self.action(cmd::SET_TIME, Arg::Text(&time))
    }

    pub fn sync_clock(&self) -> Result<()> {
        self.set_clock(chrono::Local::now().naive_local())
    }

    /// Stream URLs. Falls back to the usual RTSP path if the reply is unusable.
    pub fn live_links(&self) -> Result<LiveLinks> {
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

    pub fn files(&self) -> Result<Vec<MediaFile>> {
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

    pub fn delete_file(&self, device_path: &str, _: Confirmed) -> Result<()> {
        self.action(cmd::DELETE_FILE, Arg::Text(device_path))
    }

    pub fn format_card(&self, _: Confirmed) -> Result<()> {
        self.action(cmd::FORMAT_CARD, Arg::Int(1))
    }

    pub fn factory_reset(&self, _: Confirmed) -> Result<()> {
        self.action(cmd::FACTORY_RESET, Arg::Int(1))
    }

    pub fn set_wifi_name(&self, name: &str, _: Confirmed) -> Result<()> {
        if name.is_empty() || name.len() > 32 {
            return Err(Error::Invalid("WiFi name must be 1-32 bytes".into()));
        }
        self.action(cmd::SET_WIFI_NAME, Arg::Text(name))
    }

    pub fn set_wifi_password(&self, password: &str, _: Confirmed) -> Result<()> {
        if !(8..=63).contains(&password.len()) || !password.is_ascii() {
            return Err(Error::Invalid(
                "WiFi password must be 8-63 ASCII characters".into(),
            ));
        }
        self.action(cmd::SET_WIFI_PASSWORD, Arg::Text(password))
    }

    pub fn restart_wifi(&self, _: Confirmed) -> Result<()> {
        self.request(cmd::RESTART_WIFI, Arg::None).map(drop)
    }

    /// Send any command and return the reply, for protocol exploration.
    /// Firmware update is always refused.
    pub fn raw(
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
        if protocol::is_destructive(command) && confirmed.is_none() {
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
            self.history().pop().map(|e| e.body).unwrap_or_default()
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
