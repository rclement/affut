//! Known cameras. A model is a protocol plus how to wake and reach it, so
//! another camera speaking an existing protocol only needs an entry here.

use std::sync::Arc;

use serde::Serialize;

use crate::camera::{Camera, Options};
use crate::error::{Error, Result};
use crate::protocols::novatek::Novatek;

/// Bluetooth LE switch for a camera's WiFi.
#[derive(Debug, Serialize)]
pub struct WakeProfile {
    /// Advertised names start with this.
    pub name_prefix: &'static str,
    /// Characteristic receiving the messages below.
    pub command_characteristic: &'static str,
    pub wifi_on: &'static str,
    pub wifi_off: &'static str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Protocol {
    Novatek,
}

#[derive(Debug, Serialize)]
pub struct Model {
    pub id: &'static str,
    pub name: &'static str,
    pub protocol: Protocol,
    pub default_host: &'static str,
    /// Start of the WiFi network name.
    pub ssid_prefix: &'static str,
    /// Absent when the WiFi is switched on by hand.
    pub wake: Option<WakeProfile>,
}

pub static MODELS: &[Model] = &[Model {
    id: "zx5470",
    name: "ZX5470 bird feeder",
    protocol: Protocol::Novatek,
    default_host: "192.168.1.254",
    ssid_prefix: "CAM_",
    wake: Some(WakeProfile {
        name_prefix: "GCBT4",
        command_characteristic: "0000ff11-0000-1000-8000-00805f9b34fb",
        wifi_on: "open",
        wifi_off: "close",
    }),
}];

pub fn default_model() -> &'static Model {
    &MODELS[0]
}

pub fn find(id: &str) -> Result<&'static Model> {
    MODELS
        .iter()
        .find(|m| m.id.eq_ignore_ascii_case(id))
        .ok_or_else(|| Error::Invalid(format!("unknown camera model {id:?}")))
}

impl Model {
    /// `host` overrides the model's usual address (`ip` or `ip:port`).
    pub fn connect(&self, host: Option<&str>, options: Options) -> Arc<dyn Camera> {
        let host = host.unwrap_or(self.default_host);
        match self.protocol {
            Protocol::Novatek => Arc::new(Novatek::with_options(host, options)),
        }
    }
}
