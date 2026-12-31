use std::time::Duration;

use affut_core::download::download;
use affut_core::protocols::novatek::{Novatek, device_path_to_url_path};
use affut_core::{Camera, Confirmed, Error, Options};
use affut_mock::{Mock, MockOptions, media_bytes};

fn start(options: MockOptions) -> (Mock, Novatek) {
    let mock = Mock::start("127.0.0.1:0", options).unwrap();
    let camera = Novatek::new(mock.host());
    (mock, camera)
}

fn scratch(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("affut-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn info_from_captured_replies() {
    let (_mock, camera) = start(MockOptions::default());
    let info = camera.info().unwrap();
    assert_eq!(info.ssid.as_deref(), Some("CAM_a8f8"));
    assert_eq!(info.firmware.as_deref(), Some("ZX-5470CLSF_20240129"));
    assert_eq!(info.battery, Some(1));
    assert_eq!(
        info.battery_level,
        Some(affut_core::types::BatteryLevel::Medium)
    );
    assert_eq!(info.card_state, Some(0));
}

#[test]
fn settings_join_menu_and_values() {
    let (_mock, camera) = start(MockOptions::default());
    let settings = camera.settings().unwrap();
    let get = |key: &str| settings.iter().find(|s| s.key == key).unwrap();
    assert_eq!(settings.len(), 10);
    assert_eq!(get("MOVIE_SIZE").current_label(), Some("1296P"));
    // The camera lists this one in reverse order.
    assert_eq!(get("PIR_SENSITIVITY").current_label(), Some("High"));
}

#[test]
fn set_setting_validates_then_sends_the_value() {
    let (mock, camera) = start(MockOptions::default());
    camera.set_setting("pir_sensitivity", "low").unwrap();
    assert!(
        mock.requests()
            .iter()
            .any(|r| r == "/?custom=1&cmd=8506&par=0")
    );
    let settings = camera.settings().unwrap();
    let pir = settings
        .iter()
        .find(|s| s.key == "PIR_SENSITIVITY")
        .unwrap();
    assert_eq!(pir.current_label(), Some("Low"));

    let before = mock.requests().len();
    assert!(matches!(
        camera.set_setting("PIR_SENSITIVITY", "extreme"),
        Err(Error::Invalid(_))
    ));
    // Only the menu was read.
    assert_eq!(mock.requests().len(), before + 1);
}

#[test]
fn rejected_status_is_an_error() {
    let (_mock, camera) = start(MockOptions::default());
    assert!(matches!(
        camera.set_mode(affut_core::types::Mode::Photo),
        Err(Error::Rejected {
            cmd: 3001,
            status: -36
        })
    ));
}

#[test]
fn password_never_appears_in_the_history() {
    let (_mock, camera) = start(MockOptions::default());
    camera.info().unwrap();
    camera
        .set_wifi_password("hunter2hunter2", Confirmed)
        .unwrap();
    let raw = camera.raw(8200, None, None, None).unwrap();
    let history = format!("{:?}{raw}", camera.history());
    assert!(!history.contains("redacted-pass"), "{history}");
    assert!(!history.contains("hunter2"), "{history}");
}

#[test]
fn destructive_raw_commands_are_gated() {
    let (mock, camera) = start(MockOptions::default());
    for cmd in [3003, 3004, 3010, 3011, 3018, 4003] {
        assert!(matches!(
            camera.raw(cmd, Some(1), None, None),
            Err(Error::Blocked(..))
        ));
    }
    assert!(matches!(
        camera.raw(3013, None, None, Some(Confirmed)),
        Err(Error::Blocked(..))
    ));
    assert!(mock.requests().is_empty());
}

#[test]
fn files_download_and_delete() {
    let (_mock, camera) = start(MockOptions::default());
    let files = camera.files().unwrap();
    assert_eq!(files.len(), 2);
    assert!(files[1].is_video());

    let dir = scratch("download");
    let path = download(&camera, &files[0], &dir, |_| {}).unwrap();
    assert_eq!(std::fs::read(path).unwrap(), media_bytes());
    assert!(camera.thumbnail(&files[0].path).unwrap().len() > 8);

    camera.delete_file(&files[0].path, Confirmed).unwrap();
    assert_eq!(camera.files().unwrap().len(), 1);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn download_resumes_with_and_without_range_support() {
    for no_range in [false, true] {
        let (_mock, camera) = start(MockOptions {
            no_range,
            ..Default::default()
        });
        let file = camera.files().unwrap().remove(0);
        let dir = scratch(if no_range { "norange" } else { "range" });
        std::fs::write(
            dir.join(format!("{}.part", file.name)),
            &media_bytes()[..1000],
        )
        .unwrap();
        let mut first = None;
        let path = download(&camera, &file, &dir, |n| {
            first.get_or_insert(n);
        })
        .unwrap();
        // With ranges, the first progress report is past the existing bytes.
        if !no_range {
            assert!(first.unwrap() > 1000);
        }
        assert_eq!(std::fs::read(path).unwrap(), media_bytes());
        std::fs::remove_dir_all(dir).unwrap();
    }
}

#[test]
fn hostile_names_and_paths_are_refused() {
    let (_mock, camera) = start(MockOptions::default());
    let mut file = camera.files().unwrap().remove(0);
    file.name = "../escape".into();
    assert!(download(&camera, &file, &scratch("escape"), |_| {}).is_err());
    assert!(device_path_to_url_path("A:\\..\\x").is_err());
    assert_eq!(
        device_path_to_url_path("A:\\x?custom=1&cmd=3011").unwrap(),
        "x%3Fcustom%3D1%26cmd%3D3011"
    );
}

#[test]
fn unreachable_camera() {
    let (_mock, _) = start(MockOptions::default());
    let camera = Novatek::with_options(
        "127.0.0.1:1",
        Options {
            timeout: Some(Duration::from_millis(500)),
            ..Default::default()
        },
    );
    assert!(matches!(camera.info(), Err(Error::Unreachable(_))));
}
