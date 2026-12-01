//! Real tray icons in the dock.
//!
//! Apps add tray icons with Shell_NotifyIcon, which finds the window named "Shell_TrayWnd" and
//! sends it a WM_COPYDATA message. We create our own (invisible, topmost) window with that class
//! name so apps find ours first. Every message is passed straight on to Explorer's real tray, so
//! Windows keeps working exactly as before; we just also keep a copy of each icon (picture,
//! tooltip, owner) to show in the dock, and send clicks back to the app the way the tray would.
//!
//! When the dock exits, our window disappears and apps talk to Explorer directly again.
#![allow(unsafe_op_in_unsafe_fn)]

use base64::Engine;
use serde::Serialize;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::{Mutex, OnceLock};
use tauri::Emitter;
use windows::core::{w, GUID};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    DeleteObject, GetDC, GetDIBits, GetObjectW, ReleaseDC, BITMAP, BITMAPINFO, BITMAPINFOHEADER, BI_RGB,
    DIB_RGB_COLORS, HGDIOBJ,
};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, CreateWindowExW, DefWindowProcW, DispatchMessageW, EnumWindows, GetClassNameW,
    GetCursorPos, GetIconInfo, GetMessageW, GetWindowThreadProcessId, IsWindow, PostMessageW,
    RegisterClassW, RegisterWindowMessageW, SendMessageTimeoutW, SendNotifyMessageW, SetTimer, SetWindowPos,
    TranslateMessage, HICON, HWND_BROADCAST, HWND_TOPMOST, ICONINFO, MSG, SMTO_ABORTIFHUNG, SWP_NOACTIVATE,
    SWP_NOMOVE, SWP_NOSIZE, WM_CONTEXTMENU, WM_COPYDATA, WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_LBUTTONUP,
    WM_RBUTTONDOWN, WM_RBUTTONUP, WM_TIMER, WM_USER, WNDCLASSW, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

// Shell_NotifyIcon data as the shell receives it (32-bit handles, so it works across 32/64-bit apps).
#[repr(C)]
#[derive(Clone, Copy)]
struct NotifyIconData32 {
    cb_size: u32,
    hwnd: u32,
    uid: u32,
    flags: u32,
    callback_message: u32,
    hicon: u32,
    tip: [u16; 128],
    state: u32,
    state_mask: u32,
    info: [u16; 256],
    version: u32, // union with uTimeout
    info_title: [u16; 64],
    info_flags: u32,
    guid: GUID,
    balloon_icon: u32,
}

#[repr(C)]
struct ShellTrayData {
    signature: u32,
    message: u32,
    nid: NotifyIconData32,
}

const NIM_ADD: u32 = 0;
const NIM_MODIFY: u32 = 1;
const NIM_DELETE: u32 = 2;
const NIM_SETVERSION: u32 = 4;
const NIF_MESSAGE: u32 = 0x1;
const NIF_ICON: u32 = 0x2;
const NIF_TIP: u32 = 0x4;
const NIF_STATE: u32 = 0x8;
const NIF_GUID: u32 = 0x20;
const NIS_HIDDEN: u32 = 0x1;
const NIN_SELECT: u32 = WM_USER;

/// One tray icon, as the dock sees it.
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TrayItem {
    /// Stable id for the UI: the icon's GUID, or "<window>:<uid>".
    pub id: String,
    pub tip: String,
    /// PNG data URL.
    pub icon: String,
    pub exe: String,
    pub hidden: bool,
    #[serde(skip)]
    hwnd: isize,
    #[serde(skip)]
    uid: u32,
    #[serde(skip)]
    callback: u32,
    #[serde(skip)]
    version: u32,
    #[serde(skip)]
    guid: Option<GUID>,
}

static ITEMS: Mutex<Vec<TrayItem>> = Mutex::new(Vec::new());
static OUR_TRAY: AtomicIsize = AtomicIsize::new(0);
static EXPLORER_TRAY: AtomicIsize = AtomicIsize::new(0);
static APP: OnceLock<tauri::AppHandle> = OnceLock::new();

fn wide(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}

/// Explorer's real tray window (not ours).
unsafe fn explorer_tray() -> HWND {
    let cached = HWND(EXPLORER_TRAY.load(Ordering::Relaxed) as *mut _);
    if !cached.is_invalid() && IsWindow(Some(cached)).as_bool() {
        return cached;
    }
    unsafe extern "system" fn find(h: HWND, l: LPARAM) -> windows::core::BOOL {
        let mut class = [0u16; 64];
        GetClassNameW(h, &mut class);
        if wide(&class) == "Shell_TrayWnd" && h.0 as isize != OUR_TRAY.load(Ordering::Relaxed) {
            *(l.0 as *mut isize) = h.0 as isize;
            return false.into();
        }
        true.into()
    }
    let mut found: isize = 0;
    let _ = EnumWindows(Some(find), LPARAM(&mut found as *mut _ as isize));
    EXPLORER_TRAY.store(found, Ordering::Relaxed);
    HWND(found as *mut _)
}

pub(crate) unsafe fn icon_to_png(hicon: HICON) -> Option<String> {
    let mut info = ICONINFO::default();
    GetIconInfo(hicon, &mut info).ok()?;
    let read = |bmp: windows::Win32::Graphics::Gdi::HBITMAP| -> Option<(i32, i32, Vec<u8>)> {
        let mut bm = BITMAP::default();
        GetObjectW(HGDIOBJ(bmp.0), std::mem::size_of::<BITMAP>() as i32, Some(&mut bm as *mut _ as *mut _));
        let (w, h) = (bm.bmWidth, bm.bmHeight.abs());
        if w <= 0 || h <= 0 {
            return None;
        }
        let mut bi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut buf = vec![0u8; (w * h * 4) as usize];
        let dc = GetDC(None);
        let n = GetDIBits(dc, bmp, 0, h as u32, Some(buf.as_mut_ptr() as *mut _), &mut bi, DIB_RGB_COLORS);
        ReleaseDC(None, dc);
        (n > 0).then_some((w, h, buf))
    };
    let color = if info.hbmColor.is_invalid() { None } else { read(info.hbmColor) };
    let mask = read(info.hbmMask);
    if !info.hbmColor.is_invalid() {
        let _ = DeleteObject(HGDIOBJ(info.hbmColor.0));
    }
    let _ = DeleteObject(HGDIOBJ(info.hbmMask.0));
    let (w, h, mut px) = color?;
    let has_alpha = px.chunks_exact(4).any(|p| p[3] != 0);
    for (i, p) in px.chunks_exact_mut(4).enumerate() {
        let a = if has_alpha {
            p[3]
        } else {
            // Old-style icon: transparency comes from the mask (black = visible).
            match &mask {
                Some((_, _, m)) if m.len() >= (i + 1) * 4 && m[i * 4] != 0 => 0,
                _ => 255,
            }
        };
        let (b, g, r) = (p[0], p[1], p[2]);
        p.copy_from_slice(&[r, g, b, a]);
    }
    let mut out = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut out, w as u32, h as u32);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut wr = enc.write_header().ok()?;
        wr.write_image_data(&px).ok()?;
    }
    Some(format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(out)))
}

unsafe fn owner_exe(hwnd: HWND) -> String {
    let mut pid = 0u32;
    GetWindowThreadProcessId(hwnd, Some(&mut pid));
    if pid == 0 {
        return String::new();
    }
    crate::apps::process_exe(pid)
}

fn notify_ui() {
    if let Some(app) = APP.get() {
        let _ = app.emit("tray-changed", ());
    }
}

/// Records an icon message (add / modify / delete / set version).
unsafe fn handle_notify(message: u32, nid: &NotifyIconData32) {
    let hwnd = nid.hwnd as isize;
    let has_guid = nid.flags & NIF_GUID != 0;
    let matches = |it: &TrayItem| {
        if has_guid {
            it.guid == Some(nid.guid)
        } else {
            it.hwnd == hwnd && it.uid == nid.uid
        }
    };
    let mut items = ITEMS.lock().unwrap();
    match message {
        NIM_ADD | NIM_MODIFY => {
            let idx = items.iter().position(matches);
            if idx.is_none() && message == NIM_MODIFY {
                return; // modify of something we never saw added
            }
            let i = match idx {
                Some(i) => i,
                None => {
                    items.push(TrayItem {
                        id: if has_guid { format!("{:?}", nid.guid) } else { format!("{hwnd}:{}", nid.uid) },
                        tip: String::new(),
                        icon: String::new(),
                        exe: owner_exe(HWND(hwnd as *mut _)),
                        hidden: false,
                        hwnd,
                        uid: nid.uid,
                        callback: 0,
                        version: 0,
                        guid: has_guid.then_some(nid.guid),
                    });
                    items.len() - 1
                }
            };
            let it = &mut items[i];
            it.hwnd = hwnd;
            it.uid = nid.uid;
            if nid.flags & NIF_MESSAGE != 0 {
                it.callback = nid.callback_message;
            }
            if nid.flags & NIF_TIP != 0 {
                it.tip = wide(&nid.tip);
            }
            if nid.flags & NIF_ICON != 0 && nid.hicon != 0 {
                if let Some(png) = icon_to_png(HICON(nid.hicon as usize as *mut _)) {
                    it.icon = png;
                }
            }
            if nid.flags & NIF_STATE != 0 && nid.state_mask & NIS_HIDDEN != 0 {
                it.hidden = nid.state & NIS_HIDDEN != 0;
            }
        }
        NIM_DELETE => items.retain(|it| !matches(it)),
        NIM_SETVERSION => {
            if let Some(it) = items.iter_mut().find(|it| matches(it)) {
                it.version = nid.version;
            }
        }
        _ => {}
    }
    drop(items);
    notify_ui();
}

unsafe extern "system" fn tray_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_COPYDATA => {
            let cds = &*(lp.0 as *const COPYDATASTRUCT);
            // dwData 1 = tray icon message. Read it, then pass everything on to Explorer.
            let mut ours = false;
            if cds.dwData == 1 && cds.cbData as usize >= std::mem::size_of::<ShellTrayData>() - 4 {
                let data = &*(cds.lpData as *const ShellTrayData);
                if data.signature == 0x34753423 {
                    handle_notify(data.message, &data.nid);
                    ours = data.message == NIM_ADD || data.message == NIM_MODIFY;
                }
            }
            let explorer = explorer_tray();
            let mut result = 0usize;
            if !explorer.is_invalid() {
                SendMessageTimeoutW(explorer, msg, wp, lp, SMTO_ABORTIFHUNG, 3000, Some(&mut result));
            }
            // Report success if either of us accepted it, so apps don't think their icon failed.
            LRESULT(if ours { result.max(1) } else { result } as isize)
        }
        WM_TIMER => {
            // Stay ahead of Explorer's tray in the window order, so apps keep finding us first.
            let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
            // Drop icons whose app has gone away without saying so.
            let mut items = ITEMS.lock().unwrap();
            let before = items.len();
            items.retain(|it| IsWindow(Some(HWND(it.hwnd as *mut _))).as_bool());
            let changed = items.len() != before;
            drop(items);
            if changed {
                notify_ui();
            }
            LRESULT(0)
        }
        // Anything else apps send "the taskbar" goes to the real one.
        m if m >= WM_USER => {
            let explorer = explorer_tray();
            let mut result = 0usize;
            if !explorer.is_invalid() {
                SendMessageTimeoutW(explorer, m, wp, lp, SMTO_ABORTIFHUNG, 3000, Some(&mut result));
            }
            LRESULT(result as isize)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

/// Starts the tray host on its own thread. Apps re-announce their icons straight away.
pub fn start(app: tauri::AppHandle) {
    let _ = APP.set(app);
    std::thread::spawn(|| unsafe {
        let Ok(module) = GetModuleHandleW(None) else { return };
        let class = WNDCLASSW {
            lpfnWndProc: Some(tray_proc),
            hInstance: module.into(),
            lpszClassName: w!("Shell_TrayWnd"),
            ..Default::default()
        };
        RegisterClassW(&class);
        let Ok(hwnd) = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
            w!("Shell_TrayWnd"),
            w!(""),
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(module.into()),
            None,
        ) else {
            crate::log("tray: couldn't create the tray window");
            return;
        };
        OUR_TRAY.store(hwnd.0 as isize, Ordering::Relaxed);
        let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        SetTimer(Some(hwnd), 1, 1000, None);
        // "TaskbarCreated" is what Windows sends after Explorer restarts: every app re-adds its icons.
        let created = RegisterWindowMessageW(w!("TaskbarCreated"));
        let _ = SendNotifyMessageW(HWND_BROADCAST, created, WPARAM(0), LPARAM(0));
        crate::log("tray: started");

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    });
}

/// Icons for the dock (hidden ones left out).
#[tauri::command]
pub fn tray_items() -> Vec<TrayItem> {
    ITEMS.lock().unwrap().iter().filter(|i| !i.hidden && !i.icon.is_empty()).cloned().collect()
}

/// Clicks a tray icon the way the real tray would. `button`: "left", "double" or "right".
#[tauri::command]
pub fn tray_click(id: String, button: String) -> Result<(), String> {
    let item = ITEMS.lock().unwrap().iter().find(|i| i.id == id).cloned().ok_or("icon gone")?;
    unsafe {
        let hwnd = HWND(item.hwnd as *mut _);
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        // Let the app bring its window or menu to the front.
        let _ = AllowSetForegroundWindow(pid);
        let mut p = POINT::default();
        let _ = GetCursorPos(&mut p);
        let v4 = item.version >= 4;
        let send = |m: u32| {
            let (wp, lp) = if v4 {
                (
                    WPARAM(((p.y as u16 as usize) << 16) | p.x as u16 as usize),
                    LPARAM((((item.uid & 0xFFFF) as isize) << 16) | m as isize),
                )
            } else {
                (WPARAM(item.uid as usize), LPARAM(m as isize))
            };
            let _ = PostMessageW(Some(hwnd), item.callback, wp, lp);
        };
        match button.as_str() {
            "right" => {
                send(WM_RBUTTONDOWN);
                send(WM_RBUTTONUP);
                if v4 {
                    send(WM_CONTEXTMENU);
                }
            }
            "double" => {
                send(WM_LBUTTONDOWN);
                send(WM_LBUTTONUP);
                send(WM_LBUTTONDBLCLK);
                send(WM_LBUTTONUP);
            }
            _ => {
                send(WM_LBUTTONDOWN);
                send(WM_LBUTTONUP);
                if v4 {
                    send(NIN_SELECT);
                }
            }
        }
    }
    Ok(())
}
