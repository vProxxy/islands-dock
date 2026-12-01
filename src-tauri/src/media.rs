//! "Now playing" via Windows' media controls — the same source as the volume flyout's
//! media card, so it works for Spotify, browsers, and anything else that reports playback.

use base64::Engine;
use serde::Serialize;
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

fn session() -> windows::core::Result<Session> {
    Manager::RequestAsync()?.get()?.GetCurrentSession()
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
