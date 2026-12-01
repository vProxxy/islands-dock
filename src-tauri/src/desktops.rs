//! Virtual desktops (Task View): which one you're on, and switching between them.
//!
//! Windows has no public API to list desktops, but Explorer keeps the list in the registry:
//!   HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\VirtualDesktops
//!     VirtualDesktopIDs     every desktop's GUID, 16 bytes each, in order
//!     CurrentVirtualDesktop the GUID of the one you're on (Windows 11)
//! Windows 10 keeps CurrentVirtualDesktop under ...\Explorer\SessionInfo\<session>\VirtualDesktops
//! instead, so we look there too. Switching is done the way you would by hand: Ctrl+Win+Left/Right.

use serde::Serialize;
use std::time::Duration;
use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    SendInput, INPUT, VIRTUAL_KEY, VK_CONTROL, VK_LEFT, VK_LWIN, VK_RIGHT,
};
use windows_registry::CURRENT_USER;

const ROOT: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\VirtualDesktops";

#[derive(Serialize, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Desktops {
    /// How many desktops there are (1 when you've never made a second one).
    pub count: usize,
    /// Which one you're on (0-based), if Windows says.
    pub current: Option<usize>,
}

/// Works out the desktop count and the current index from the raw registry bytes.
fn parse(ids: Option<&[u8]>, current: Option<&[u8]>) -> Desktops {
    let ids = ids.unwrap_or_default();
    let count = (ids.len() / 16).max(1);
    let current = current
        .filter(|c| c.len() == 16)
        .and_then(|c| ids.chunks_exact(16).position(|id| id == c))
        .or_else(|| (count == 1).then_some(0));
    Desktops { count, current }
}

fn session_id() -> u32 {
    let mut id = 0u32;
    unsafe {
        let _ = ProcessIdToSessionId(std::process::id(), &mut id);
    }
    id
}

fn read_bytes(path: &str, name: &str) -> Option<Vec<u8>> {
    let key = CURRENT_USER.open(path).ok()?;
    let v = key.get_value(name).ok()?;
    Some(v.to_vec())
}

fn read() -> Desktops {
    let ids = read_bytes(ROOT, "VirtualDesktopIDs");
    let session = format!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\SessionInfo\{}\VirtualDesktops", session_id());
    // Windows 11 keeps the current desktop next to the list; Windows 10 per sign-in session.
    // Take whichever one actually matches a desktop in the list.
    let root_cur = read_bytes(ROOT, "CurrentVirtualDesktop");
    let first = parse(ids.as_deref(), root_cur.as_deref());
    if first.current.is_some() {
        return first;
    }
    let session_cur = read_bytes(&session, "CurrentVirtualDesktop");
    parse(ids.as_deref(), session_cur.as_deref())
}

/// The desktops, for the little dots on the dock.
#[tauri::command]
pub fn virtual_desktops() -> Desktops {
    read()
}

/// Switches to desktop `index` (0-based) by pressing Ctrl+Win+Left/Right the right number of times.
#[tauri::command]
pub fn switch_desktop(index: usize) -> Result<(), String> {
    let d = read();
    let Some(cur) = d.current else {
        return Err("couldn't tell which desktop you're on".into());
    };
    if index >= d.count || index == cur {
        return Ok(());
    }
    let (arrow, steps) = if index > cur { (VK_RIGHT, index - cur) } else { (VK_LEFT, cur - index) };
    std::thread::spawn(move || {
        for i in 0..steps {
            if i > 0 {
                // Give Windows a moment to start each switch, or it drops some of the presses.
                std::thread::sleep(Duration::from_millis(120));
            }
            press_ctrl_win(arrow);
        }
    });
    Ok(())
}

fn press_ctrl_win(arrow: VIRTUAL_KEY) {
    use crate::taskbar::key;
    let ext = |vk: VIRTUAL_KEY, up: bool| {
        let mut k = key(vk, up);
        // The arrows and the Win key are "extended" keys; without the flag the arrows read as numpad keys.
        if vk == arrow || vk == VK_LWIN {
            unsafe {
                k.Anonymous.ki.dwFlags |= windows::Win32::UI::Input::KeyboardAndMouse::KEYEVENTF_EXTENDEDKEY;
            }
        }
        k
    };
    let inputs = [
        ext(VK_CONTROL, false),
        ext(VK_LWIN, false),
        ext(arrow, false),
        ext(arrow, true),
        ext(VK_LWIN, true),
        ext(VK_CONTROL, true),
    ];
    unsafe {
        SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn guid(n: u8) -> [u8; 16] {
        [n; 16]
    }

    #[test]
    fn one_desktop_when_nothing_is_stored() {
        assert_eq!(parse(None, None), Desktops { count: 1, current: Some(0) });
    }

    #[test]
    fn finds_the_current_desktop() {
        let ids: Vec<u8> = [guid(1), guid(2), guid(3)].concat();
        assert_eq!(parse(Some(&ids), Some(&guid(2))), Desktops { count: 3, current: Some(1) });
        assert_eq!(parse(Some(&ids), Some(&guid(3))), Desktops { count: 3, current: Some(2) });
    }

    #[test]
    fn unknown_current_desktop() {
        let ids: Vec<u8> = [guid(1), guid(2)].concat();
        assert_eq!(parse(Some(&ids), Some(&guid(9))), Desktops { count: 2, current: None });
        assert_eq!(parse(Some(&ids), None), Desktops { count: 2, current: None });
        assert_eq!(parse(Some(&ids), Some(&[1, 2, 3])), Desktops { count: 2, current: None });
    }

    /// Read-only look at the real registry; prints what the dock would show.
    #[test]
    fn reads_the_registry() {
        println!("{:?}", read());
    }
}
