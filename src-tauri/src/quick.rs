//! Quick settings: Bluetooth on/off, plus the current state of Night light and Do not disturb.
//!
//! Bluetooth is switched with the WinRT Radios API (the same way wifi.rs switches Wi-Fi).
//! Night light and Do not disturb have no public API, so the dock only *reads* them and the
//! tiles open the matching Settings page to change them:
//! - Night light: the CloudStore blob Windows keeps in the registry (see `night_light_on`).
//! - Do not disturb: the shell's "quiet hours profile" notification-state value (WNF).
#![allow(unsafe_op_in_unsafe_fn)]

use serde::Serialize;
use windows::Devices::Radios::{Radio, RadioKind, RadioState};
use windows_registry::CURRENT_USER;

#[derive(Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct QuickState {
    /// None when there's no Bluetooth radio.
    bluetooth: Option<bool>,
    /// None when the state couldn't be read.
    night_light: Option<bool>,
    /// None when the state couldn't be read.
    dnd: Option<bool>,
}

fn bluetooth_radio() -> Option<Radio> {
    let _ = Radio::RequestAccessAsync().ok()?.get();
    let radios = Radio::GetRadiosAsync().ok()?.get().ok()?;
    (0..radios.Size().ok()?)
        .filter_map(|i| radios.GetAt(i).ok())
        .find(|r| r.Kind().map(|k| k == RadioKind::Bluetooth).unwrap_or(false))
}

const NIGHT_LIGHT_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\CloudStore\Store\DefaultAccount\Current\default$windows.data.bluelightreduction.bluelightreductionstate\windows.data.bluelightreduction.bluelightreductionstate";

/// Reads whether Night light is on from Windows' CloudStore blob.
///
/// The blob is a small "CB" record: `43 42 01 00` header, a timestamp field (`2A 06 …`), then
/// a nested record introduced by `2A 2B 0E <len>` whose own `43 42 01 00` header is followed
/// by `10 00` only while Night light is on. A blob without the nested record means Night light
/// has never been switched on (still off). Anything else is unrecognised: `None`.
pub fn night_light_on(data: &[u8]) -> Option<bool> {
    const HEADER: [u8; 4] = [0x43, 0x42, 0x01, 0x00];
    if data.len() < 8 || data[..4] != HEADER {
        return None;
    }
    let marker = [0x2A, 0x2B, 0x0E];
    let Some(pos) = data.windows(3).position(|w| w == marker) else {
        // A valid record with no nested state: Night light has never been turned on.
        return Some(false);
    };
    // Skip the marker and the one-byte length of the nested record.
    let inner = data.get(pos + 4..)?;
    if inner.len() < 6 || inner[..4] != HEADER {
        return None;
    }
    Some(inner[4] == 0x10 && inner[5] == 0x00)
}

fn read_night_light() -> Option<bool> {
    let key = CURRENT_USER.open(NIGHT_LIGHT_KEY).ok()?;
    let value = key.get_value("Data").ok()?;
    night_light_on(&value)
}

#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "system" {
    fn NtQueryWnfStateData(
        state_name: *const u64,
        type_id: *const core::ffi::c_void,
        explicit_scope: *const core::ffi::c_void,
        change_stamp: *mut u32,
        buffer: *mut core::ffi::c_void,
        buffer_size: *mut u32,
    ) -> i32;
}

/// WNF_SHEL_QUIETHOURS_ACTIVE_PROFILE_CHANGED: the shell's current "quiet hours" profile.
/// 0 = off (all notifications), anything else = Do not disturb / Focus is holding them back.
const WNF_QUIET_HOURS_PROFILE: u64 = 0x0D83_063E_A3BF_1C75;

fn read_dnd() -> Option<bool> {
    let mut stamp = 0u32;
    let mut buf = [0u8; 16];
    let mut size = buf.len() as u32;
    let status = unsafe {
        NtQueryWnfStateData(
            &WNF_QUIET_HOURS_PROFILE,
            std::ptr::null(),
            std::ptr::null(),
            &mut stamp,
            buf.as_mut_ptr().cast(),
            &mut size,
        )
    };
    dnd_from_profile(status, &buf[..(size as usize).min(buf.len())])
}

fn dnd_from_profile(status: i32, data: &[u8]) -> Option<bool> {
    if status != 0 {
        return None;
    }
    if data.is_empty() {
        return Some(false); // never set since sign-in: notifications are allowed
    }
    let bytes: [u8; 4] = data.get(..4)?.try_into().ok()?;
    Some(u32::from_le_bytes(bytes) != 0)
}

#[tauri::command]
pub async fn quick_state() -> QuickState {
    QuickState {
        bluetooth: bluetooth_radio().and_then(|r| r.State().ok()).map(|s| s == RadioState::On),
        night_light: read_night_light(),
        dnd: read_dnd(),
    }
}

/// Turns the Bluetooth radio on or off.
#[tauri::command]
pub async fn bluetooth_set_enabled(enabled: bool) -> Result<(), String> {
    let radio = bluetooth_radio().ok_or("Couldn't find a Bluetooth radio")?;
    radio
        .SetStateAsync(if enabled { RadioState::On } else { RadioState::Off })
        .and_then(|op| op.get())
        .map_err(|e| e.message().to_string())
        .and_then(|access| match access {
            windows::Devices::Radios::RadioAccessStatus::Allowed => Ok(()),
            _ => Err("Windows didn't allow switching Bluetooth. Try it in Settings.".into()),
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(s: &str) -> Vec<u8> {
        s.split_whitespace().map(|b| u8::from_str_radix(b, 16).unwrap()).collect()
    }

    #[test]
    fn night_light_never_used_is_off() {
        // Captured from Paul's PC (Night light never switched on).
        assert_eq!(night_light_on(&hex("43 42 01 00 0a 02 01 00 2a 2a 00 00 00")), Some(false));
    }

    #[test]
    fn night_light_on_and_off_blobs() {
        // Built from the publicly documented layout Windows 10/11 writes once Night light has
        // been used (not captured here: Paul's PC has never had it on). Timestamps vary.
        let on = hex(
            "43 42 01 00 0a 02 01 00 2a 06 d5 c4 b9 a6 06 2a 2b 0e 15 43 42 01 00 10 00 d0 0a 02 c6 14 \
             a8 9f 8d e0 a4 fa ea ec 01 00 00 00 00",
        );
        let off = hex(
            "43 42 01 00 0a 02 01 00 2a 06 d5 c4 b9 a6 06 2a 2b 0e 13 43 42 01 00 d0 0a 02 c6 14 \
             a8 9f 8d e0 a4 fa ea ec 01 00 00 00 00",
        );
        assert_eq!(night_light_on(&on), Some(true));
        assert_eq!(night_light_on(&off), Some(false));
    }

    #[test]
    fn night_light_garbage_is_unknown() {
        assert_eq!(night_light_on(&[]), None);
        assert_eq!(night_light_on(&hex("00 11 22 33 44 55 66 77 88")), None);
        assert_eq!(night_light_on(&hex("43 42 01 00 0a 02 01 00 2a 2b 0e 15 99")), None);
    }

    #[test]
    fn dnd_profile() {
        assert_eq!(dnd_from_profile(0, &[0, 0, 0, 0]), Some(false));
        assert_eq!(dnd_from_profile(0, &[1, 0, 0, 0]), Some(true));
        assert_eq!(dnd_from_profile(0, &[]), Some(false));
        assert_eq!(dnd_from_profile(-1, &[1, 0, 0, 0]), None);
    }

    /// Reads the live values on this PC (read-only). Run with `cargo test -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn live_read() {
        println!("night light: {:?}", read_night_light());
        println!("do not disturb: {:?}", read_dnd());
        println!("bluetooth: {:?}", bluetooth_radio().and_then(|r| r.State().ok()).map(|s| s == RadioState::On));
    }
}
