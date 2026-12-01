//! Volume: the main output level and a per-app mixer, through Windows Core Audio.
#![allow(unsafe_op_in_unsafe_fn)]

use serde::Serialize;
use std::ffi::c_void;
use windows::core::{Interface, GUID, HRESULT, IUnknown, PCWSTR, Result};
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{
    eCapture, eCommunications, eConsole, eMultimedia, eRender, AudioSessionStateExpired, EDataFlow, ERole,
    IAudioSessionControl2, IAudioSessionManager2, IMMDevice, IMMDeviceEnumerator, ISimpleAudioVolume,
    MMDeviceEnumerator, DEVICE_STATE_ACTIVE,
};
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoTaskMemFree, CLSCTX_ALL, COINIT_MULTITHREADED, STGM_READ};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppVolume {
    exe: String,
    volume: f32,
    muted: bool,
}

/// A speaker / headset / monitor that sound can play through.
#[derive(Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct OutputDevice {
    id: String,
    name: String,
    is_default: bool,
}

/// The default recording device (microphone).
#[derive(Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct MicState {
    name: String,
    muted: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioState {
    volume: f32,
    muted: bool,
    apps: Vec<AppVolume>,
    /// Active playback devices; empty if they couldn't be read.
    outputs: Vec<OutputDevice>,
    /// None when there is no microphone (or it couldn't be read).
    mic: Option<MicState>,
}

/// PKEY_Device_FriendlyName, e.g. "Speakers (Realtek(R) Audio)".
const PKEY_DEVICE_FRIENDLY_NAME: PROPERTYKEY =
    PROPERTYKEY { fmtid: GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0), pid: 14 };

/// Undocumented IPolicyConfig (Windows 10/11): the only way to change the default endpoint.
const CLSID_POLICY_CONFIG: GUID = GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);
const IID_POLICY_CONFIG: GUID = GUID::from_u128(0xf8679f50_850a_41cf_9c72_430f290290c8);
/// Vtable slot of SetDefaultEndpoint: IUnknown (3) + GetMixFormat, GetDeviceFormat, ResetDeviceFormat,
/// SetDeviceFormat, GetProcessingPeriod, SetProcessingPeriod, GetShareMode, SetShareMode,
/// GetPropertyValue, SetPropertyValue (10).
const SET_DEFAULT_ENDPOINT_SLOT: usize = 13;
type SetDefaultEndpointFn = unsafe extern "system" fn(this: *mut c_void, id: PCWSTR, role: ERole) -> HRESULT;

/// Core Audio wants COM; run each call on a short-lived thread that has it set up.
fn on_com_thread<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::spawn(move || unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        f()
    })
    .join()
    .expect("audio thread")
}

unsafe fn enumerator() -> Result<IMMDeviceEnumerator> {
    CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
}

unsafe fn device() -> Result<IMMDevice> {
    enumerator()?.GetDefaultAudioEndpoint(eRender, eMultimedia)
}

unsafe fn device_id(dev: &IMMDevice) -> Result<String> {
    let p = dev.GetId()?;
    let s = p.to_string().unwrap_or_default();
    CoTaskMemFree(Some(p.0 as *const c_void));
    Ok(s)
}

unsafe fn device_name(dev: &IMMDevice) -> Option<String> {
    let store = dev.OpenPropertyStore(STGM_READ).ok()?;
    let v = store.GetValue(&PKEY_DEVICE_FRIENDLY_NAME).ok()?;
    let s = v.to_string();
    (!s.trim().is_empty()).then_some(s)
}

/// Active devices for one direction, with the default one marked.
unsafe fn list_devices(flow: EDataFlow) -> Result<Vec<OutputDevice>> {
    let e = enumerator()?;
    let default_id = e.GetDefaultAudioEndpoint(flow, eConsole).ok().and_then(|d| device_id(&d).ok());
    let col = e.EnumAudioEndpoints(flow, DEVICE_STATE_ACTIVE)?;
    let mut out = Vec::new();
    for i in 0..col.GetCount()? {
        let Ok(dev) = col.Item(i) else { continue };
        let Ok(id) = device_id(&dev) else { continue };
        let Some(name) = device_name(&dev) else { continue };
        let is_default = default_id.as_deref() == Some(id.as_str());
        out.push(OutputDevice { id, name, is_default });
    }
    Ok(out)
}

unsafe fn mic_volume() -> Result<(IMMDevice, IAudioEndpointVolume)> {
    let dev = enumerator()?.GetDefaultAudioEndpoint(eCapture, eConsole)?;
    let ep: IAudioEndpointVolume = dev.Activate(CLSCTX_ALL, None)?;
    Ok((dev, ep))
}

unsafe fn mic_state() -> Option<MicState> {
    let (dev, ep) = mic_volume().ok()?;
    Some(MicState {
        name: device_name(&dev).unwrap_or_else(|| "Microphone".into()),
        muted: ep.GetMute().ok()?.as_bool(),
    })
}

/// Makes `id` the default device for every role, through IPolicyConfig.
unsafe fn set_default_endpoint(id: &str) -> Result<()> {
    let unk: IUnknown = CoCreateInstance(&CLSID_POLICY_CONFIG, None, CLSCTX_ALL)?;
    let mut raw: *mut c_void = std::ptr::null_mut();
    unk.query(&IID_POLICY_CONFIG, &mut raw).ok()?;
    // Take ownership so the reference is released when we're done.
    let policy = IUnknown::from_raw(raw);
    let vtbl = *(policy.as_raw() as *const *const usize);
    let set: SetDefaultEndpointFn = std::mem::transmute(*vtbl.add(SET_DEFAULT_ENDPOINT_SLOT));
    let wide: Vec<u16> = id.encode_utf16().chain(std::iter::once(0)).collect();
    for role in [eConsole, eMultimedia, eCommunications] {
        set(policy.as_raw(), PCWSTR(wide.as_ptr()), role).ok()?;
    }
    Ok(())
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
            outputs: list_devices(eRender).unwrap_or_default(),
            mic: mic_state(),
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

/// Makes another playback device the default (for games, music and calls alike).
#[tauri::command]
pub async fn set_default_output(id: String) -> std::result::Result<(), String> {
    on_com_thread(move || unsafe {
        // Only switch to a device that is actually plugged in and enabled right now.
        let known = list_devices(eRender).map_err(|e| e.message().to_string())?;
        if !known.iter().any(|d| d.id == id) {
            return Err("That sound device isn't available any more.".to_string());
        }
        set_default_endpoint(&id).map_err(|e| e.message().to_string())
    })
}

/// Mutes or unmutes the default microphone.
#[tauri::command]
pub async fn set_mic_muted(muted: bool) -> std::result::Result<(), String> {
    on_com_thread(move || unsafe {
        let (_, ep) = mic_volume()?;
        ep.SetMute(muted, std::ptr::null())
    })
    .map_err(|e: windows::core::Error| e.message().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Read-only: lists this PC's devices and checks the IPolicyConfig object exists.
    /// It never changes the default device. Run with `cargo test --lib audio -- --nocapture`.
    #[test]
    fn lists_devices_without_switching() {
        on_com_thread(|| unsafe {
            let outs = list_devices(eRender).expect("enumerate playback devices");
            for d in &outs {
                println!("output: {}{}", d.name, if d.is_default { "  (default)" } else { "" });
            }
            assert!(outs.iter().filter(|d| d.is_default).count() <= 1);
            if !outs.is_empty() {
                assert_eq!(outs.iter().filter(|d| d.is_default).count(), 1, "one output should be the default");
            }
            for d in list_devices(eCapture).unwrap_or_default() {
                println!("input:  {}{}", d.name, if d.is_default { "  (default)" } else { "" });
            }
            println!("mic: {:?}", mic_state());
            // The policy object and interface must be there for switching to work (no call is made).
            let unk: IUnknown = CoCreateInstance(&CLSID_POLICY_CONFIG, None, CLSCTX_ALL).expect("PolicyConfig class");
            let mut raw: *mut c_void = std::ptr::null_mut();
            unk.query(&IID_POLICY_CONFIG, &mut raw).ok().expect("IPolicyConfig interface");
            drop(IUnknown::from_raw(raw));
        });
    }
}