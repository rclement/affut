//! Command ids, timeouts and risk level. Hardware findings should only require
//! edits here.

use std::time::Duration;

pub mod cmd {
    pub const TAKE_PHOTO: u32 = 1001;
    pub const RECORD: u32 = 2001;
    pub const RECORDING_STATE: u32 = 2016;
    pub const LIVE_LINKS: u32 = 2019;
    pub const SET_MODE: u32 = 3001;
    pub const SET_WIFI_NAME: u32 = 3003;
    pub const SET_WIFI_PASSWORD: u32 = 3004;
    pub const SET_DATE: u32 = 3005;
    pub const SET_TIME: u32 = 3006;
    pub const FORMAT_CARD: u32 = 3010;
    pub const FACTORY_RESET: u32 = 3011;
    pub const FIRMWARE_VERSION: u32 = 3012;
    pub const FIRMWARE_UPDATE: u32 = 3013;
    pub const CURRENT_VALUES: u32 = 3014;
    pub const LIST_FILES: u32 = 3015;
    pub const CARD_FREE: u32 = 3017;
    pub const RESTART_WIFI: u32 = 3018;
    pub const BATTERY: u32 = 3019;
    pub const CARD_STATE: u32 = 3024;
    pub const CARD_TOTAL: u32 = 3028;
    pub const SETTINGS_MENU: u32 = 3031;
    pub const HEARTBEAT: u32 = 3036;
    pub const THUMBNAIL: u32 = 4002;
    pub const DELETE_FILE: u32 = 4003;
    pub const WIFI_INFO: u32 = 8200;
}

/// Commands that lose data or cut the connection.
pub fn is_destructive(c: u32) -> bool {
    use cmd::*;
    matches!(
        c,
        SET_WIFI_NAME
            | SET_WIFI_PASSWORD
            | FORMAT_CARD
            | FACTORY_RESET
            | FIRMWARE_UPDATE
            | RESTART_WIFI
            | DELETE_FILE
    )
}

/// Read-only commands, safe to retry once on a network error.
pub fn is_query(c: u32) -> bool {
    use cmd::*;
    matches!(
        c,
        RECORDING_STATE
            | LIVE_LINKS
            | FIRMWARE_VERSION
            | CURRENT_VALUES
            | LIST_FILES
            | CARD_FREE
            | BATTERY
            | CARD_STATE
            | CARD_TOTAL
            | SETTINGS_MENU
            | WIFI_INFO
    )
}

pub fn timeout(c: u32) -> Duration {
    Duration::from_secs(match c {
        cmd::LIST_FILES => 15,
        cmd::CURRENT_VALUES | cmd::SETTINGS_MENU => 60,
        cmd::FORMAT_CARD | cmd::FACTORY_RESET => 60,
        cmd::TAKE_PHOTO | cmd::RECORD | cmd::SET_MODE => 10,
        _ => 3,
    })
}
