//! Camera operations as named calls with JSON arguments and results, shared by
//! the web app and the mobile bindings.

use std::path::Path;

use birdcam_core::download::download;
use birdcam_core::types::{MediaFile, Mode};
use birdcam_core::{Camera, Confirmed, Error, Result};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

#[derive(Deserialize)]
struct SettingParams {
    key: String,
    value: String,
}

#[derive(Deserialize)]
struct ModeParams {
    mode: Mode,
}

#[derive(Deserialize)]
struct RecordParams {
    on: bool,
}

#[derive(Deserialize)]
struct DeleteParams {
    path: String,
    #[serde(default)]
    confirm: bool,
}

#[derive(Deserialize)]
struct FileParams {
    file: MediaFile,
    /// Local folder to write into.
    dir: String,
}

#[derive(Deserialize)]
struct RawParams {
    cmd: u32,
    par: Option<i64>,
    str: Option<String>,
    #[serde(default)]
    confirm: bool,
}

#[derive(Deserialize)]
struct MaintenanceParams {
    action: String,
    #[serde(default)]
    value: String,
    #[serde(default)]
    confirm: bool,
}

fn parse<T: DeserializeOwned>(params: Value) -> Result<T> {
    serde_json::from_value(params).map_err(|e| Error::Invalid(format!("bad arguments: {e}")))
}

fn confirmed(confirm: bool) -> Result<Confirmed> {
    if confirm {
        Ok(Confirmed)
    } else {
        Err(Error::Invalid("this operation needs confirmation".into()))
    }
}

/// Run `method`. Returns `None` if there is no such method.
pub fn call(camera: &dyn Camera, method: &str, params: Value) -> Result<Option<Value>> {
    let ok = json!({ "ok": true });
    let value = match method {
        "info" => json!(camera.info()?),
        "heartbeat" => {
            camera.heartbeat()?;
            ok
        }
        "settings" => json!(camera.settings()?),
        "set_setting" => {
            let p: SettingParams = parse(params)?;
            camera.set_setting(&p.key, &p.value)?;
            ok
        }
        "set_mode" => {
            camera.set_mode(parse::<ModeParams>(params)?.mode)?;
            ok
        }
        "take_photo" => {
            camera.take_photo()?;
            ok
        }
        "record" => {
            camera.record(parse::<RecordParams>(params)?.on)?;
            ok
        }
        "sync_clock" => {
            camera.sync_clock()?;
            ok
        }
        "live_links" => json!(camera.live_links()?),
        "files" => json!(camera.files()?),
        "delete_file" => {
            let p: DeleteParams = parse(params)?;
            camera.delete_file(&p.path, confirmed(p.confirm)?)?;
            ok
        }
        "download" => {
            let p: FileParams = parse(params)?;
            let path = download(camera, &p.file, Path::new(&p.dir), |_| {})?;
            json!({ "path": path })
        }
        "thumbnail" => {
            let p: FileParams = parse(params)?;
            let data = camera.thumbnail(&p.file.path)?;
            // The camera chooses the name, so keep only harmless characters.
            let name: String = p
                .file
                .name
                .chars()
                .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
                .collect();
            std::fs::create_dir_all(&p.dir)?;
            let path = Path::new(&p.dir).join(format!("thumb-{name}"));
            std::fs::write(&path, data)?;
            json!({ "path": path })
        }
        "history" => json!(camera.history()),
        "raw" => {
            let p: RawParams = parse(params)?;
            let text = p.str.as_deref().filter(|s| !s.is_empty());
            let reply = camera.raw(p.cmd, p.par, text, p.confirm.then_some(Confirmed))?;
            json!({ "reply": reply })
        }
        "maintenance" => {
            let p: MaintenanceParams = parse(params)?;
            let yes = confirmed(p.confirm)?;
            match p.action.as_str() {
                "format" => camera.format_card(yes)?,
                "reset" => camera.factory_reset(yes)?,
                "wifi-name" => camera.set_wifi_name(&p.value, yes)?,
                "wifi-password" => camera.set_wifi_password(&p.value, yes)?,
                "wifi-restart" => camera.restart_wifi(yes)?,
                other => return Err(Error::Invalid(format!("unknown action {other:?}"))),
            }
            ok
        }
        _ => return Ok(None),
    };
    Ok(Some(value))
}
