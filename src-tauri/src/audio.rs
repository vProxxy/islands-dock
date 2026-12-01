//! Volume: the main output level and a per-app mixer, through Windows Core Audio.
#![allow(unsafe_op_in_unsafe_fn)]

use serde::Serialize;
use windows::core::{Interface, Result};
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{
    eMultimedia, eRender, AudioSessionStateExpired, IAudioSessionControl2, IAudioSessionManager2, IMMDevice,
    IMMDeviceEnumerator, ISimpleAudioVolume, MMDeviceEnumerator,
};
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_ALL, COINIT_MULTITHREADED};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppVolume {
    exe: String,
    volume: f32,
    muted: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioState {
    volume: f32,
    muted: bool,
    apps: Vec<AppVolume>,
}

/// Core Audio wants COM; run each call on a short-lived thread that has it set up.
fn on_com_thread<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::spawn(move || unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        f()
    })
    .join()
    .expect("audio thread")
}

unsafe fn device() -> Result<IMMDevice> {
    let e: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
    e.GetDefaultAudioEndpoint(eRender, eMultimedia)
}

/// Every live app audio session: (exe path, its volume control).
unsafe fn sessions(dev: &IMMDevice) -> Result<Vec<(String, ISimpleAudioVolume)>> {
    let mgr: IAudioSessionManager2 = dev.Activate(CLSCTX_ALL, None)?;
    let list = mgr.GetSessionEnumerator()?;
    let mut out = Vec::new();
    for i in 0..list.GetCount()? {
        let Ok(ctl) = list.GetSession(i) else { continue };
        if ctl.GetState().map(|s| s == AudioSessionStateExpired).unwrap_or(true) {
            continue;
        }
        let Ok(ctl2) = ctl.cast::<IAudioSessionControl2>() else { continue };
        if ctl2.IsSystemSoundsSession().0 == 0 {
            continue; // S_OK means "this is the system sounds session"
        }
        let pid = ctl2.GetProcessId().unwrap_or(0);
        if pid == 0 {
            continue;
        }
        let exe = crate::apps::process_exe(pid);
        if exe.is_empty() {
            continue;
        }
        if let Ok(vol) = ctl.cast::<ISimpleAudioVolume>() {
            out.push((exe, vol));
        }
    }
    Ok(out)
}

#[tauri::command]
pub async fn audio_state() -> Option<AudioState> {
    on_com_thread(|| unsafe {
        let dev = device().ok()?;
        let ep: IAudioEndpointVolume = dev.Activate(CLSCTX_ALL, None).ok()?;
        let mut apps: Vec<AppVolume> = Vec::new();
        for (exe, vol) in sessions(&dev).unwrap_or_default() {
            // One row per program, even if it has several audio sessions (Discord, browsers).
            if apps.iter().any(|a| a.exe.eq_ignore_ascii_case(&exe)) {
                continue;
            }
            apps.push(AppVolume {
                exe,
                volume: vol.GetMasterVolume().unwrap_or(1.0),
                muted: vol.GetMute().map(|b| b.as_bool()).unwrap_or(false),
            });
        }
        Some(AudioState {
            volume: ep.GetMasterVolumeLevelScalar().ok()?,
            muted: ep.GetMute().ok()?.as_bool(),
            apps,
        })
    })
}

/// Sets the main volume (0–1) and/or mute.
#[tauri::command]
pub async fn set_volume(volume: Option<f32>, muted: Option<bool>) -> std::result::Result<(), String> {
    on_com_thread(move || unsafe {
        let dev = device()?;
        let ep: IAudioEndpointVolume = dev.Activate(CLSCTX_ALL, None)?;
        if let Some(v) = volume {
            ep.SetMasterVolumeLevelScalar(v.clamp(0.0, 1.0), std::ptr::null())?;
        }
        if let Some(m) = muted {
            ep.SetMute(m, std::ptr::null())?;
        }
        Ok(())
    })
    .map_err(|e: windows::core::Error| e.message().to_string())
}

/// Sets one program's volume (0–1) and/or mute, across all its audio sessions.
#[tauri::command]
pub async fn set_app_volume(exe: String, volume: Option<f32>, muted: Option<bool>) -> std::result::Result<(), String> {
    on_com_thread(move || unsafe {
        let dev = device()?;
        for (e, vol) in sessions(&dev)? {
            if e.eq_ignore_ascii_case(&exe) {
                if let Some(v) = volume {
                    vol.SetMasterVolume(v.clamp(0.0, 1.0), std::ptr::null())?;
                }
                if let Some(m) = muted {
                    vol.SetMute(m, std::ptr::null())?;
                }
            }
        }
        Ok(())
    })
    .map_err(|e: windows::core::Error| e.message().to_string())
}
