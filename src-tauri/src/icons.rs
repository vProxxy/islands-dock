//! Turns a file path, shortcut, or `shell:AppsFolder\<AUMID>` into a PNG data URL
//! using the same shell image API File Explorer uses.
//!
//! The shell sometimes answers "not ready yet" (E_PENDING) when several icons are asked for at
//! once, or right after sign-in while its icon cache is still filling. Those requests are retried,
//! and programs fall back to reading the icon straight out of the .exe, so an app doesn't end up
//! showing just its first letter.
#![allow(unsafe_op_in_unsafe_fn)]

use base64::Engine;
use std::collections::HashMap;
use windows::core::{HRESULT, HSTRING};
use windows::Win32::Foundation::SIZE;
use windows::Win32::Graphics::Gdi::{
    DeleteObject, GetDC, GetDIBits, GetObjectW, ReleaseDC, BITMAP, BITMAPINFO, BITMAPINFOHEADER, BI_RGB,
    DIB_RGB_COLORS, HBITMAP, HGDIOBJ,
};
use windows::Win32::Storage::FileSystem::FILE_FLAGS_AND_ATTRIBUTES;
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
use windows::Win32::UI::Shell::{
    IShellItemImageFactory, SHCreateItemFromParsingName, SHDefExtractIconW, SHGetFileInfoW, SHGetStockIconInfo,
    SHFILEINFOW, SHGFI_ICON, SHGFI_LARGEICON, SHGSI_ICONLOCATION, SHSTOCKICONID, SHSTOCKICONINFO,
    SIIGBF_BIGGERSIZEOK, SIIGBF_ICONONLY,
};
use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, GetIconInfo, HICON, ICONINFO};

/// Raw top-down 32-bit BGRA pixels of a bitmap (the bitmap is not freed).
unsafe fn bitmap_bgra(hbmp: HBITMAP) -> Option<(u32, u32, Vec<u8>)> {
    let mut bm = BITMAP::default();
    GetObjectW(HGDIOBJ(hbmp.0), std::mem::size_of::<BITMAP>() as i32, Some(&mut bm as *mut _ as *mut _));
    let (w, h) = (bm.bmWidth, bm.bmHeight.abs());
    if w <= 0 || h <= 0 {
        return None;
    }
    let mut info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -h, // top-down rows
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut buf = vec![0u8; (w * h * 4) as usize];
    let hdc = GetDC(None);
    let lines = GetDIBits(hdc, hbmp, 0, h as u32, Some(buf.as_mut_ptr() as *mut _), &mut info, DIB_RGB_COLORS);
    ReleaseDC(None, hdc);
    (lines != 0).then_some((w as u32, h as u32, buf))
}

/// BGRA -> straight RGBA. `premultiplied` says whether the colours were already multiplied by
/// alpha (shell images are; icon bitmaps aren't). Pixels with no alpha at all are opaque.
fn bgra_to_rgba(buf: &mut [u8], premultiplied: bool) {
    let has_alpha = buf.chunks_exact(4).any(|p| p[3] != 0);
    for p in buf.chunks_exact_mut(4) {
        let (b, g, r, a) = (p[0], p[1], p[2], p[3]);
        if !has_alpha {
            p.copy_from_slice(&[r, g, b, 255]);
        } else if a == 0 {
            p.copy_from_slice(&[0, 0, 0, 0]);
        } else if premultiplied {
            let un = |c: u8| ((c as u32 * 255 + a as u32 / 2) / a as u32).min(255) as u8;
            p.copy_from_slice(&[un(r), un(g), un(b), a]);
        } else {
            p.copy_from_slice(&[r, g, b, a]);
        }
    }
}

/// "The data necessary to complete this operation is not yet available."
const E_PENDING: HRESULT = HRESULT(0x8000000A_u32 as i32);

/// The shell's own picture for a file / app, retrying while the shell says it's still busy.
unsafe fn shell_image_rgba(target: &str, size: i32) -> Option<(u32, u32, Vec<u8>)> {
    let factory: IShellItemImageFactory = SHCreateItemFromParsingName(&HSTRING::from(target), None).ok()?;
    let mut tries = 0;
    let hbmp = loop {
        match factory.GetImage(SIZE { cx: size, cy: size }, SIIGBF_ICONONLY | SIIGBF_BIGGERSIZEOK) {
            Ok(h) => break h,
            Err(e) if e.code() == E_PENDING && tries < 8 => {
                tries += 1;
                std::thread::sleep(std::time::Duration::from_millis(40 * tries));
            }
            Err(_) => return None,
        }
    };
    let got = bitmap_bgra(hbmp);
    let _ = DeleteObject(HGDIOBJ(hbmp.0));
    let (w, h, mut buf) = got?;
    bgra_to_rgba(&mut buf, true);
    Some((w, h, buf))
}

/// Pixels of an icon handle (the icon is not destroyed).
pub(crate) unsafe fn hicon_rgba(icon: HICON) -> Option<(u32, u32, Vec<u8>)> {
    let mut ii = ICONINFO::default();
    GetIconInfo(icon, &mut ii).ok()?;
    let color = (!ii.hbmColor.is_invalid()).then(|| bitmap_bgra(ii.hbmColor)).flatten();
    let mask = (!ii.hbmMask.is_invalid()).then(|| bitmap_bgra(ii.hbmMask)).flatten();
    if !ii.hbmColor.is_invalid() {
        let _ = DeleteObject(HGDIOBJ(ii.hbmColor.0));
    }
    if !ii.hbmMask.is_invalid() {
        let _ = DeleteObject(HGDIOBJ(ii.hbmMask.0));
    }
    let (w, h, mut buf) = color?; // black-and-white-only icons aren't worth showing
    if !buf.chunks_exact(4).any(|p| p[3] != 0) {
        // An old-style icon without alpha: its mask says which pixels are see-through (white).
        // (The mask's top half lines up with the colour bitmap.)
        if let Some((_, _, m)) = mask.filter(|(mw, mh, _)| *mw == w && *mh >= h) {
            for (p, mp) in buf.chunks_exact_mut(4).zip(m.chunks_exact(4)) {
                p[3] = if mp[0] != 0 { 0 } else { 255 };
            }
        }
    }
    bgra_to_rgba(&mut buf, false);
    Some((w, h, buf))
}

/// An icon read straight from a file's resources (an .exe, .dll or .ico), at about `size` px.
pub(crate) unsafe fn extracted_icon_rgba(file: &str, index: i32, size: i32) -> Option<(u32, u32, Vec<u8>)> {
    let mut icon = HICON::default();
    let hr = SHDefExtractIconW(&HSTRING::from(file), index, 0, Some(&mut icon), None, size.clamp(16, 256) as u32);
    if hr.is_err() || icon.is_invalid() {
        return None;
    }
    let out = hicon_rgba(icon);
    let _ = DestroyIcon(icon);
    out
}

/// Last resort for any file: the 32 px icon Explorer's list views use.
unsafe fn file_info_icon_rgba(path: &str) -> Option<(u32, u32, Vec<u8>)> {
    let mut info = SHFILEINFOW::default();
    let ok = SHGetFileInfoW(
        &HSTRING::from(path),
        FILE_FLAGS_AND_ATTRIBUTES(0),
        Some(&mut info),
        std::mem::size_of::<SHFILEINFOW>() as u32,
        SHGFI_ICON | SHGFI_LARGEICON,
    );
    if ok == 0 || info.hIcon.is_invalid() {
        return None;
    }
    let out = hicon_rgba(info.hIcon);
    let _ = DestroyIcon(info.hIcon);
    out
}

/// One of Windows' standard icons (e.g. the Recycle Bin, empty or full), at about `size` px.
pub(crate) unsafe fn stock_icon_rgba(id: SHSTOCKICONID, size: i32) -> Option<(u32, u32, Vec<u8>)> {
    let mut info = SHSTOCKICONINFO { cbSize: std::mem::size_of::<SHSTOCKICONINFO>() as u32, ..Default::default() };
    SHGetStockIconInfo(id, SHGSI_ICONLOCATION, &mut info).ok()?;
    let file = String::from_utf16_lossy(&info.szPath[..info.szPath.iter().position(|&c| c == 0).unwrap_or(0)]);
    if file.is_empty() {
        return None;
    }
    extracted_icon_rgba(&file, info.iIcon, size)
}

fn has_icon_resources(target: &str) -> bool {
    let t = target.to_lowercase();
    [".exe", ".dll", ".ico", ".cpl"].iter().any(|x| t.ends_with(x))
}

fn icon_rgba(target: &str, size: i32) -> Option<(u32, u32, Vec<u8>)> {
    unsafe {
        shell_image_rgba(target, size)
            .or_else(|| has_icon_resources(target).then(|| extracted_icon_rgba(target, 0, size)).flatten())
            .or_else(|| {
                // Only real files and folders: shell: / ms- links have nothing to read.
                std::path::Path::new(target).exists().then(|| file_info_icon_rgba(target)).flatten()
            })
    }
}

pub(crate) fn to_png_data_url(w: u32, h: u32, rgba: &[u8]) -> Option<String> {
    let mut out = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut out, w, h);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut writer = enc.write_header().ok()?;
        writer.write_image_data(rgba).ok()?;
    }
    Some(format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(out)))
}

/// Looks up many icons on one dedicated COM thread. Missing icons are simply left out
/// (the dock asks again for those a little later).
#[tauri::command]
pub async fn get_icons(targets: Vec<String>, size: Option<i32>) -> HashMap<String, String> {
    let size = size.unwrap_or(96);
    std::thread::spawn(move || {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        }
        let mut map = HashMap::new();
        let mut missing = Vec::new();
        for t in targets {
            match icon_rgba(&t, size).and_then(|(w, h, rgba)| to_png_data_url(w, h, &rgba)) {
                Some(url) => {
                    map.insert(t, url);
                }
                None => missing.push(t),
            }
        }
        if !missing.is_empty() {
            crate::log(&format!("icons: none yet for {}", missing.join(", ")));
        }
        unsafe { CoUninitialize() };
        map
    })
    .join()
    .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::UI::Shell::{SIID_RECYCLER, SIID_RECYCLERFULL};

    fn com() {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        }
    }

    /// Many threads asking for File Explorer's icon at once used to get "not ready yet" now and
    /// then, which left the pin showing a plain "F". Every request should now get a picture.
    #[test]
    fn explorer_icon_under_load() {
        let explorer = format!("{}\\explorer.exe", std::env::var("WINDIR").unwrap());
        let handles: Vec<_> = (0..6)
            .map(|_| {
                let t = explorer.clone();
                std::thread::spawn(move || {
                    com();
                    (0..30).filter(|_| icon_rgba(&t, 96).is_none()).count()
                })
            })
            .collect();
        let fails: usize = handles.into_iter().map(|h| h.join().unwrap()).sum();
        assert_eq!(fails, 0, "{fails} of 180 lookups got no icon");
    }

    #[test]
    fn exe_fallback_reads_the_icon() {
        com();
        let explorer = format!("{}\\explorer.exe", std::env::var("WINDIR").unwrap());
        let (w, h, px) = unsafe { extracted_icon_rgba(&explorer, 0, 96) }.expect("icon from explorer.exe");
        assert!(w >= 32 && h >= 32);
        assert!(px.chunks_exact(4).any(|p| p[3] == 255), "icon has visible pixels");
        assert!(px.chunks_exact(4).any(|p| p[3] == 0), "icon has see-through corners");
    }

    #[test]
    fn recycle_bin_stock_icons() {
        com();
        for id in [SIID_RECYCLER, SIID_RECYCLERFULL] {
            let (w, _, px) = unsafe { stock_icon_rgba(id, 96) }.expect("stock icon");
            assert!(w >= 48, "icon is big enough ({w}px)");
            assert!(px.chunks_exact(4).any(|p| p[3] == 255));
        }
    }
}
