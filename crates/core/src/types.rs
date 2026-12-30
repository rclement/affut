use serde::{Deserialize, Serialize};

/// Working mode of the camera. Only `Video` is confirmed on real hardware.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    Photo = 0,
    Video = 1,
    Playback = 2,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum BatteryLevel {
    Full,
    Medium,
    Low,
    Empty,
    Charging,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct DeviceInfo {
    pub ssid: Option<String>,
    pub firmware: Option<String>,
    /// Raw battery level. The scale is not verified.
    pub battery: Option<i64>,
    /// The level the raw value stands for, if the protocol knows it.
    pub battery_level: Option<BatteryLevel>,
    /// Raw card state; 0 means no card.
    pub card_state: Option<i64>,
    pub card_free: Option<i64>,
    pub card_total: Option<i64>,
    /// Raw recording state; 0 means idle.
    pub recording: Option<i64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Choice {
    pub value: i64,
    pub label: String,
}

/// A setting as described by the camera itself.
#[derive(Debug, Clone, Serialize)]
pub struct Setting {
    pub id: u32,
    pub key: String,
    pub choices: Vec<Choice>,
    pub current: Option<i64>,
}

impl Setting {
    /// Find a choice by label (case-insensitive), then by numeric value.
    pub fn choice(&self, wanted: &str) -> Option<&Choice> {
        self.choices
            .iter()
            .find(|c| c.label.eq_ignore_ascii_case(wanted))
            .or_else(|| {
                let v: i64 = wanted.parse().ok()?;
                self.choices.iter().find(|c| c.value == v)
            })
    }

    pub fn current_label(&self) -> Option<&str> {
        let current = self.current?;
        self.choices
            .iter()
            .find(|c| c.value == current)
            .map(|c| c.label.as_str())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MediaFile {
    pub name: String,
    /// Path as the camera reports it, e.g. `A:\DCIM\...`.
    pub path: String,
    pub size: Option<u64>,
    /// Camera-local time, verbatim.
    pub time: Option<String>,
    pub attributes: Option<String>,
}

impl MediaFile {
    pub fn is_video(&self) -> bool {
        let n = self.name.to_ascii_lowercase();
        [".mp4", ".mov", ".ts", ".avi"]
            .iter()
            .any(|e| n.ends_with(e))
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct LiveLinks {
    /// RTSP URL of the video stream.
    pub video: String,
    /// Stream advertised for photo mode, if any.
    pub photo: Option<String>,
}
