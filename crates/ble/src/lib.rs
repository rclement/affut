//! Switch the camera's WiFi over Bluetooth LE.
//!
//! Linux only: this drives the BlueZ daemon through `busctl`. A mobile app
//! would do the same three steps with its native Bluetooth API.

use std::io;
use std::process::{Child, Command, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

use birdcam_core::models::{MODELS, Model, WakeProfile};
use serde_json::Value;

const SERVICE: &str = "org.bluez";
const DEVICE: &str = "org.bluez.Device1";
const CHARACTERISTIC: &str = "org.bluez.GattCharacteristic1";
const SCAN: Duration = Duration::from_secs(20);
/// Time given to other feeders to show up once one has been heard.
const SETTLE: Duration = Duration::from_secs(4);

fn fail(message: impl Into<String>) -> io::Error {
    io::Error::other(message.into())
}

fn busctl(args: &[&str]) -> io::Result<String> {
    let output = Command::new("busctl")
        .args(["--timeout=20", "--json=short"])
        .args(args)
        .output()
        .map_err(|e| fail(format!("cannot run busctl: {e}")))?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    } else {
        Err(fail(String::from_utf8_lossy(&output.stderr).trim()))
    }
}

/// Every object BlueZ knows, by path.
fn objects() -> io::Result<serde_json::Map<String, Value>> {
    let reply = busctl(&[
        "call",
        SERVICE,
        "/",
        "org.freedesktop.DBus.ObjectManager",
        "GetManagedObjects",
    ])?;
    let mut reply: Value = serde_json::from_str(&reply)?;
    match reply["data"][0].take() {
        Value::Object(map) => Ok(map),
        _ => Err(fail("unexpected reply from BlueZ")),
    }
}

/// Keeps discovery running while alive.
struct Scan(Child);

impl Scan {
    fn start() -> io::Result<Self> {
        Command::new("bluetoothctl")
            .args(["--timeout", "60", "scan", "le"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map(Self)
            .map_err(|e| fail(format!("cannot run bluetoothctl: {e}")))
    }
}

impl Drop for Scan {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// A feeder heard over Bluetooth.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct Feeder {
    pub address: String,
    pub name: String,
    /// Id of the matching camera model.
    pub model: &'static str,
    /// Signal strength in dBm, closer to zero is stronger. Unknown while
    /// something on this computer is connected to it.
    pub rssi: Option<i64>,
    #[serde(skip)]
    path: String,
}

/// The model advertising under this name, with its wake profile.
fn recognise(name: &str) -> Option<(&'static Model, &'static WakeProfile)> {
    MODELS.iter().find_map(|m| {
        let wake = m.wake.as_ref()?;
        name.starts_with(wake.name_prefix).then_some((m, wake))
    })
}

/// Feeders present now, strongest first. BlueZ remembers devices that are
/// gone, but only gives a signal strength to those it can hear.
fn feeders(objects: &serde_json::Map<String, Value>) -> Vec<Feeder> {
    let mut found: Vec<Feeder> = objects
        .iter()
        .filter_map(|(path, interfaces)| {
            let device = &interfaces[DEVICE];
            let name = device["Name"]["data"].as_str()?;
            let rssi = device["RSSI"]["data"].as_i64();
            let present = rssi.is_some() || device["Connected"]["data"] == true;
            let (model, _) = recognise(name)?;
            present.then(|| Feeder {
                model: model.id,
                address: device["Address"]["data"].as_str().unwrap_or("").to_string(),
                name: name.to_string(),
                rssi,
                path: path.clone(),
            })
        })
        .collect();
    found.sort_by_key(|f| std::cmp::Reverse(f.rssi.unwrap_or(i64::MIN)));
    found
}

/// Listen until a feeder is heard, then a little longer for the others.
fn listen() -> io::Result<Vec<Feeder>> {
    if wait_for(SCAN, |o| (!feeders(o).is_empty()).then_some(()))?.is_some() {
        sleep(SETTLE);
    }
    Ok(feeders(&objects()?))
}

pub fn scan() -> io::Result<Vec<Feeder>> {
    let _scan = Scan::start()?;
    listen()
}

/// The feeder with this address, or the only one around. Never guesses.
fn choose(found: Vec<Feeder>, address: Option<&str>) -> io::Result<Feeder> {
    let mut matching: Vec<Feeder> = found
        .into_iter()
        .filter(|f| address.is_none_or(|a| f.address.eq_ignore_ascii_case(a)))
        .collect();
    match matching.len() {
        1 => Ok(matching.remove(0)),
        0 => Err(fail(
            "no feeder found over Bluetooth; check that it is powered and in range",
        )),
        _ => {
            let list: Vec<_> = matching
                .iter()
                .map(|f| match f.rssi {
                    Some(rssi) => format!("{} ({rssi} dBm)", f.address),
                    None => f.address.clone(),
                })
                .collect();
            Err(fail(format!(
                "several feeders in range, choose one: {}",
                list.join(", ")
            )))
        }
    }
}

fn find_command_characteristic(
    objects: &serde_json::Map<String, Value>,
    device: &str,
    wanted: &str,
) -> Option<String> {
    let inside = format!("{device}/");
    objects.iter().find_map(|(path, interfaces)| {
        let uuid = interfaces[CHARACTERISTIC]["UUID"]["data"].as_str()?;
        (path.starts_with(&inside) && uuid == wanted).then(|| path.clone())
    })
}

/// Poll until `found` returns something.
fn wait_for<T>(
    limit: Duration,
    mut found: impl FnMut(&serde_json::Map<String, Value>) -> Option<T>,
) -> io::Result<Option<T>> {
    let deadline = Instant::now() + limit;
    loop {
        if let Some(value) = found(&objects()?) {
            return Ok(Some(value));
        }
        if Instant::now() > deadline {
            return Ok(None);
        }
        sleep(Duration::from_millis(500));
    }
}

/// Connecting to a low-energy device often fails the first time.
fn connect(device: &str, wanted: &str) -> io::Result<String> {
    let mut last = fail("could not connect");
    for _ in 0..4 {
        match busctl(&["call", SERVICE, device, DEVICE, "Connect"]) {
            Ok(_) => {
                let found = wait_for(Duration::from_secs(8), |o| {
                    find_command_characteristic(o, device, wanted)
                })?;
                match found {
                    Some(path) => return Ok(path),
                    None => last = fail("the device has no command characteristic"),
                }
            }
            Err(e) => last = e,
        }
        sleep(Duration::from_secs(1));
    }
    Err(last)
}

/// Turn the WiFi access point on or off. Returns once the message is delivered;
/// the network takes some seconds more to appear or vanish.
pub fn set_wifi(on: bool, address: Option<&str>) -> io::Result<()> {
    let _scan = Scan::start()?;
    let feeder = choose(listen()?, address)?;
    let (_, wake) = recognise(&feeder.name).ok_or_else(|| fail("unknown camera"))?;
    let device = feeder.path;
    let result = send(&device, wake, on);
    // Even after a failure: a connected feeder stops advertising, which would
    // hide it from this and every other client.
    let _ = busctl(&["call", SERVICE, &device, DEVICE, "Disconnect"]);
    result
}

fn send(device: &str, wake: &WakeProfile, on: bool) -> io::Result<()> {
    let characteristic = connect(device, wake.command_characteristic)?;
    let message = if on { wake.wifi_on } else { wake.wifi_off }.as_bytes();

    let length = message.len().to_string();
    let bytes: Vec<String> = message.iter().map(u8::to_string).collect();
    let mut args = vec![
        "call",
        SERVICE,
        &characteristic,
        CHARACTERISTIC,
        "WriteValue",
        "aya{sv}",
        &length,
    ];
    args.extend(bytes.iter().map(String::as_str));
    args.push("0");
    let written = busctl(&args);

    // Give the camera a moment before the link drops.
    sleep(Duration::from_secs(2));
    written.map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn map(value: Value) -> serde_json::Map<String, Value> {
        value.as_object().unwrap().clone()
    }

    fn device(name: &str, address: &str, rssi: Option<i64>) -> Value {
        let mut d = json!({ "Name": { "data": name }, "Address": { "data": address } });
        if let Some(rssi) = rssi {
            d["RSSI"] = json!({ "data": rssi });
        }
        json!({ DEVICE: d })
    }

    #[test]
    fn lists_feeders_in_range_strongest_first() {
        let found = feeders(&map(json!({
            "/a": device("Keyboard", "K", Some(-40)),
            "/b": device("GCBT41", "FAR", Some(-80)),
            "/c": device("GCBT41", "GONE", None),
            "/d": device("GCBT40", "NEAR", Some(-50)),
        })));
        let addresses: Vec<_> = found.iter().map(|f| f.address.as_str()).collect();
        assert_eq!(addresses, ["NEAR", "FAR"]);

        assert!(choose(found.clone(), None).is_err());
        assert_eq!(choose(found.clone(), Some("far")).unwrap().path, "/b");
        assert!(choose(found, Some("GONE")).is_err());
    }

    #[test]
    fn characteristic_must_belong_to_the_device() {
        let wanted = MODELS[0].wake.as_ref().unwrap().command_characteristic;
        let uuid = json!({ CHARACTERISTIC: { "UUID": { "data": wanted } } });
        let objects = map(json!({ "/dev_A/s/c": uuid, "/dev_B/s/c": uuid }));
        assert_eq!(
            find_command_characteristic(&objects, "/dev_B", wanted).as_deref(),
            Some("/dev_B/s/c")
        );
    }
}
