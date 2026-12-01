//! Wi-Fi picker: list nearby networks, connect (with a password for new ones), disconnect,
//! and turn the Wi-Fi radio on or off. Uses Windows' Native Wifi API and the Radios API.
#![allow(unsafe_op_in_unsafe_fn)]

use serde::Serialize;
use windows::core::{GUID, HSTRING, PCWSTR};
use windows::Devices::Radios::{Radio, RadioKind, RadioState};
use windows::Win32::Foundation::{ERROR_ACCESS_DENIED, HANDLE};
use windows::Win32::NetworkManagement::WiFi::{
    dot11_BSS_type_infrastructure, wlan_connection_mode_profile, wlan_interface_state_connected, WlanCloseHandle,
    WlanConnect, WlanDisconnect, WlanEnumInterfaces, WlanFreeMemory, WlanGetAvailableNetworkList, WlanOpenHandle,
    WlanScan, WlanSetProfile, DOT11_AUTH_ALGO_80211_OPEN, DOT11_AUTH_ALGO_RSNA_PSK, DOT11_AUTH_ALGO_WPA3_SAE,
    WLAN_AVAILABLE_NETWORK, WLAN_AVAILABLE_NETWORK_LIST, WLAN_CONNECTION_PARAMETERS, WLAN_INTERFACE_INFO_LIST,
};

const WLAN_AVAILABLE_NETWORK_CONNECTED: u32 = 0x1;
const WLAN_AVAILABLE_NETWORK_HAS_PROFILE: u32 = 0x2;

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct WifiNetwork {
    ssid: String,
    /// 0–100
    signal: u32,
    secured: bool,
    connected: bool,
    /// Windows already knows this network (has a saved profile), so no password is needed.
    saved: bool,
    #[serde(skip)]
    profile: String,
    #[serde(skip)]
    auth: i32,
}

#[derive(Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct WifiState {
    /// There's a Wi-Fi adapter at all.
    available: bool,
    /// The Wi-Fi radio is switched on.
    enabled: bool,
    connected: Option<String>,
    signal: u32,
    networks: Vec<WifiNetwork>,
    /// "location" when Windows hides nearby networks because location access is off.
    problem: Option<String>,
}

/// An open Native Wifi session plus the first Wi-Fi adapter.
struct Wlan {
    handle: HANDLE,
    iface: GUID,
    connected: bool,
}

impl Wlan {
    unsafe fn open() -> Option<Wlan> {
        let mut version = 0u32;
        let mut handle = HANDLE::default();
        if WlanOpenHandle(2, None, &mut version, &mut handle) != 0 {
            return None;
        }
        let mut list: *mut WLAN_INTERFACE_INFO_LIST = std::ptr::null_mut();
        if WlanEnumInterfaces(handle, None, &mut list) != 0 || list.is_null() || (*list).dwNumberOfItems == 0 {
            if !list.is_null() {
                WlanFreeMemory(list as *const _);
            }
            WlanCloseHandle(handle, None);
            return None;
        }
        let info = &(*list).InterfaceInfo[0];
        let w = Wlan {
            handle,
            iface: info.InterfaceGuid,
            connected: info.isState == wlan_interface_state_connected,
        };
        WlanFreeMemory(list as *const _);
        Some(w)
    }
}

impl Drop for Wlan {
    fn drop(&mut self) {
        unsafe {
            WlanCloseHandle(self.handle, None);
        }
    }
}

unsafe fn networks(w: &Wlan) -> Result<Vec<WifiNetwork>, u32> {
    let mut list: *mut WLAN_AVAILABLE_NETWORK_LIST = std::ptr::null_mut();
    let err = WlanGetAvailableNetworkList(w.handle, &w.iface, 0, None, &mut list);
    if err != 0 || list.is_null() {
        return Err(err);
    }
    let count = (*list).dwNumberOfItems as usize;
    let first = (*list).Network.as_ptr();
    let mut out: Vec<WifiNetwork> = Vec::new();
    for i in 0..count {
        let n: &WLAN_AVAILABLE_NETWORK = &*first.add(i);
        let len = (n.dot11Ssid.uSSIDLength as usize).min(32);
        let ssid = String::from_utf8_lossy(&n.dot11Ssid.ucSSID[..len]).to_string();
        if ssid.trim().is_empty() {
            continue; // hidden network
        }
        let item = WifiNetwork {
            ssid: ssid.clone(),
            signal: n.wlanSignalQuality,
            secured: n.bSecurityEnabled.as_bool(),
            connected: n.dwFlags & WLAN_AVAILABLE_NETWORK_CONNECTED != 0,
            saved: n.dwFlags & WLAN_AVAILABLE_NETWORK_HAS_PROFILE != 0,
            profile: String::from_utf16_lossy(&n.strProfileName).trim_end_matches('\0').to_string(),
            auth: n.dot11DefaultAuthAlgorithm.0,
        };
        // The same network appears once per band/profile: keep one row, the best version of it.
        match out.iter_mut().find(|o| o.ssid == ssid) {
            Some(o) => {
                o.signal = o.signal.max(item.signal);
                o.connected |= item.connected;
                if item.saved && !o.saved {
                    o.saved = true;
                    o.profile = item.profile;
                }
            }
            None => out.push(item),
        }
    }
    WlanFreeMemory(list as *const _);
    out.sort_by(|a, b| b.connected.cmp(&a.connected).then(b.signal.cmp(&a.signal)));
    Ok(out)
}

/// The Wi-Fi radio (for the on/off switch), via the WinRT Radios API.
fn wifi_radio() -> Option<Radio> {
    let _ = Radio::RequestAccessAsync().ok()?.get();
    let radios = Radio::GetRadiosAsync().ok()?.get().ok()?;
    (0..radios.Size().ok()?)
        .filter_map(|i| radios.GetAt(i).ok())
        .find(|r| r.Kind().map(|k| k == RadioKind::WiFi).unwrap_or(false))
}

#[tauri::command]
pub async fn wifi_state() -> WifiState {
    let enabled = wifi_radio().and_then(|r| r.State().ok()).map(|s| s == RadioState::On);
    unsafe {
        let Some(w) = Wlan::open() else {
            return WifiState::default();
        };
        let mut st = WifiState { available: true, enabled: enabled.unwrap_or(true), ..Default::default() };
        match networks(&w) {
            Ok(list) => {
                if let Some(c) = list.iter().find(|n| n.connected) {
                    st.connected = Some(c.ssid.clone());
                    st.signal = c.signal;
                }
                // Only the connected network listed while connected usually means Windows is
                // hiding the rest because location access is off.
                st.networks = list;
            }
            Err(e) if e == ERROR_ACCESS_DENIED.0 => st.problem = Some("location".into()),
            Err(_) => {}
        }
        if st.connected.is_none() && w.connected {
            st.connected = Some(String::new());
        }
        st
    }
}

/// Asks the adapter to look for networks again (results arrive a few seconds later).
#[tauri::command]
pub async fn wifi_scan() {
    unsafe {
        if let Some(w) = Wlan::open() {
            let _ = WlanScan(w.handle, &w.iface, None, None, None);
        }
    }
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('\'', "&apos;")
}

/// A Windows Wi-Fi profile for a network we haven't joined before.
fn profile_xml(ssid: &str, auth: i32, password: Option<&str>) -> Result<String, String> {
    let name = xml_escape(ssid);
    let security = if auth == DOT11_AUTH_ALGO_80211_OPEN.0 {
        "<authEncryption><authentication>open</authentication><encryption>none</encryption><useOneX>false</useOneX></authEncryption>".to_string()
    } else {
        let auth_name = if auth == DOT11_AUTH_ALGO_WPA3_SAE.0 {
            "WPA3SAE"
        } else if auth == DOT11_AUTH_ALGO_RSNA_PSK.0 {
            "WPA2PSK"
        } else {
            return Err("This network uses a sign-in type the dock can't set up. Use Network settings instead.".into());
        };
        let key = password.filter(|p| !p.is_empty()).ok_or("Password needed")?;
        format!(
            "<authEncryption><authentication>{auth_name}</authentication><encryption>AES</encryption><useOneX>false</useOneX></authEncryption>\
             <sharedKey><keyType>passPhrase</keyType><protected>false</protected><keyMaterial>{}</keyMaterial></sharedKey>",
            xml_escape(key)
        )
    };
    Ok(format!(
        "<?xml version=\"1.0\"?><WLANProfile xmlns=\"http://www.microsoft.com/networking/WLAN/profile/v1\">\
         <name>{name}</name><SSIDConfig><SSID><name>{name}</name></SSID></SSIDConfig>\
         <connectionType>ESS</connectionType><connectionMode>auto</connectionMode>\
         <MSM><security>{security}</security></MSM></WLANProfile>"
    ))
}

/// Joins a network. Saved and open networks connect straight away; new secured ones need
/// `password` (it goes into a Windows Wi-Fi profile, exactly like joining from the taskbar).
#[tauri::command]
pub async fn wifi_connect(ssid: String, password: Option<String>) -> Result<(), String> {
    unsafe {
        let w = Wlan::open().ok_or("No Wi-Fi adapter")?;
        let list = networks(&w).map_err(|_| "Couldn't read the network list")?;
        let net = list.into_iter().find(|n| n.ssid == ssid).ok_or("That network is out of range")?;

        let profile = if net.saved && !net.profile.is_empty() {
            net.profile.clone()
        } else {
            let xml = profile_xml(&ssid, net.auth, password.as_deref())?;
            let mut reason = 0u32;
            let err = WlanSetProfile(w.handle, &w.iface, 0, &HSTRING::from(xml), PCWSTR::null(), true, None, &mut reason);
            if err != 0 {
                return Err(format!("Windows wouldn't save the network (code {err}, reason {reason})"));
            }
            ssid.clone()
        };

        let profile_w = HSTRING::from(profile);
        let params = WLAN_CONNECTION_PARAMETERS {
            wlanConnectionMode: wlan_connection_mode_profile,
            strProfile: PCWSTR(profile_w.as_ptr()),
            pDot11Ssid: std::ptr::null_mut(),
            pDesiredBssidList: std::ptr::null_mut(),
            dot11BssType: dot11_BSS_type_infrastructure,
            dwFlags: 0,
        };
        match WlanConnect(w.handle, &w.iface, &params, None) {
            0 => Ok(()),
            e => Err(format!("Couldn't connect (code {e})")),
        }
    }
}

#[tauri::command]
pub async fn wifi_disconnect() -> Result<(), String> {
    unsafe {
        let w = Wlan::open().ok_or("No Wi-Fi adapter")?;
        match WlanDisconnect(w.handle, &w.iface, None) {
            0 => Ok(()),
            e => Err(format!("Couldn't disconnect (code {e})")),
        }
    }
}

/// Turns the Wi-Fi radio on or off.
#[tauri::command]
pub async fn wifi_set_enabled(enabled: bool) -> Result<(), String> {
    let radio = wifi_radio().ok_or("Couldn't find the Wi-Fi radio")?;
    radio
        .SetStateAsync(if enabled { RadioState::On } else { RadioState::Off })
        .and_then(|op| op.get())
        .map(|_| ())
        .map_err(|e| e.message().to_string())
}
