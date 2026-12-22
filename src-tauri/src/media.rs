//! "Now playing" via Windows' media controls — the same source as the volume flyout's
//! media card, so it works for Spotify, browsers, and anything else that reports playback.

use base64::Engine;
use serde::Serialize;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as Session,
    GlobalSystemMediaTransportControlsSessionManager as Manager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
};
use windows::Storage::Streams::DataReader;

#[derive(Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct NowPlaying {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub source: String,
    pub playing: bool,
    /// Seconds into the track, and the track length (0 if the app doesn't say).
    pub position: f64,
    pub duration: f64,
}

/// The connection to Windows' media service.
struct Connection {
    manager: Option<Manager>,
    /// After a failure, don't connect again before this.
    retry_at: Option<Instant>,
}

static CONNECTION: Mutex<Connection> = Mutex::new(Connection { manager: None, retry_at: None });
const RETRY_AFTER: Duration = Duration::from_secs(10);

/// The one shared connection, so a poll every second doesn't mean a new connection every second.
/// (Windows' media service and the dock were once seen with 20,000+ threads each while the
/// service was stuck; the exact trigger was never reproduced.)
fn manager() -> windows::core::Result<Manager> {
    let mut c = CONNECTION.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(m) = &c.manager {
        return Ok(m.clone());
    }
    if c.retry_at.is_some_and(|t| Instant::now() < t) {
        return Err(windows::core::Error::empty());
    }
    match Manager::RequestAsync().and_then(|op| op.get()) {
        Ok(m) => {
            *c = Connection { manager: Some(m.clone()), retry_at: None };
            Ok(m)
        }
        Err(e) => {
            c.retry_at = Some(Instant::now() + RETRY_AFTER);
            Err(e)
        }
    }
}

/// The app Windows considers "now playing". Errors when there isn't one.
fn session() -> windows::core::Result<Session> {
    manager()?.GetCurrentSession().inspect_err(|e| {
        // "Nothing playing" is an error with a success code. A real failure means the
        // connection is dead (the service restarted), so make a new one after a pause.
        if e.code().is_err() {
            *CONNECTION.lock().unwrap_or_else(|e| e.into_inner()) =
                Connection { manager: None, retry_at: Some(Instant::now() + RETRY_AFTER) };
        }
    })
}

fn read_now_playing() -> windows::core::Result<NowPlaying> {
    let s = session()?;
    let props = s.TryGetMediaPropertiesAsync()?.get()?;
    let playing = s.GetPlaybackInfo()?.PlaybackStatus()? == Status::Playing;
    let tl = s.GetTimelineProperties()?;
    // TimeSpan is in 100-nanosecond units.
    let secs = |d: windows::Foundation::TimeSpan| d.Duration as f64 / 10_000_000.0;
    Ok(NowPlaying {
        title: props.Title()?.to_string(),
        artist: props.Artist()?.to_string(),
        album: props.AlbumTitle()?.to_string(),
        source: s.SourceAppUserModelId()?.to_string(),
        playing,
        position: secs(tl.Position()?),
        duration: secs(tl.EndTime()?),
    })
}

/// Returns nothing when no app is playing media.
#[tauri::command]
pub async fn now_playing() -> Option<NowPlaying> {
    read_now_playing().ok().filter(|n| !n.title.is_empty())
}

fn read_art() -> windows::core::Result<String> {
    let props = session()?.TryGetMediaPropertiesAsync()?.get()?;
    let stream = props.Thumbnail()?.OpenReadAsync()?.get()?;
    let size = stream.Size()? as u32;
    let mime = stream.ContentType()?.to_string();
    let reader = DataReader::CreateDataReader(&stream)?;
    reader.LoadAsync(size)?.get()?;
    let mut buf = vec![0u8; size as usize];
    reader.ReadBytes(&mut buf)?;
    let mime = if mime.is_empty() { "image/png".into() } else { mime };
    Ok(format!(
        "data:{mime};base64,{}",
        base64::engine::general_purpose::STANDARD.encode(buf)
    ))
}

/// Album art of the current track as a data URL.
#[tauri::command]
pub async fn now_playing_art() -> Option<String> {
    read_art().ok()
}

/// action: "toggle", "next" or "previous".
#[tauri::command]
pub async fn media_control(action: String) -> Result<(), String> {
    let run = || -> windows::core::Result<bool> {
        let s = session()?;
        match action.as_str() {
            "next" => s.TrySkipNextAsync()?.get(),
            "previous" => s.TrySkipPreviousAsync()?.get(),
            _ => s.TryTogglePlayPauseAsync()?.get(),
        }
    };
    run().map(|_| ()).map_err(|e| e.message().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessHandleCount};

    fn handles() -> u32 {
        let mut n = 0;
        unsafe { GetProcessHandleCount(GetCurrentProcess(), &mut n).unwrap() };
        n
    }

    /// Needs a signed-in desktop with a working media service, so it only runs when asked:
    /// `cargo test --lib polling_reuses_one_connection -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn polling_reuses_one_connection() {
        let first = manager().expect("connect to the media service");
        for _ in 0..20 {
            let _ = read_now_playing();
        }
        let before = handles();
        for _ in 0..300 {
            let _ = read_now_playing();
        }
        let after = handles();
        println!("handles: {before} -> {after}");
        assert!(manager().unwrap() == first, "still the same connection");
        assert!(after < before + 50, "handles grew from {before} to {after}");
    }
}
