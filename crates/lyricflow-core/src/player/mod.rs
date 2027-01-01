//! What is playing, and control over it.

#[cfg(target_os = "macos")]
mod mac;

use futures_util::future::BoxFuture;
use serde::{Deserialize, Serialize};
use tokio::sync::mpsc;

use crate::model::Track;

#[derive(Clone, Debug, PartialEq)]
pub enum PlayerEvent {
    /// Sent on every change: a new song, pause, seek. `measured_ms` is the Unix time at
    /// which `elapsed_ms` was true; `rate` is 0 while paused.
    Playing {
        track: Track,
        elapsed_ms: f64,
        measured_ms: f64,
        rate: f64,
    },
    Nothing,
    /// The player can't be read. Later events mean it recovered.
    Error(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum PlayerCommand {
    PlayPause,
    Next,
    Previous,
    /// To this many milliseconds.
    Seek(i64),
}

/// Something that plays songs, or knows what is playing.
pub trait PlayerSource: Send + 'static {
    /// Runs until `events` is closed. Dropping the future must stop everything it started.
    fn run(self: Box<Self>, events: mpsc::Sender<PlayerEvent>, commands: mpsc::Receiver<PlayerCommand>) -> BoxFuture<'static, ()>;
}

/// The system's Now Playing.
pub fn system() -> Box<dyn PlayerSource> {
    #[cfg(target_os = "macos")]
    return Box::new(mac::NowPlaying);
    #[cfg(not(target_os = "macos"))]
    return Box::new(Unsupported);
}

#[cfg(not(target_os = "macos"))]
struct Unsupported;

#[cfg(not(target_os = "macos"))]
impl PlayerSource for Unsupported {
    fn run(self: Box<Self>, events: mpsc::Sender<PlayerEvent>, _: mpsc::Receiver<PlayerCommand>) -> BoxFuture<'static, ()> {
        Box::pin(async move {
            let _ = events.send(PlayerEvent::Error("LyricFlow can only see what is playing on macOS for now".into())).await;
            events.closed().await;
        })
    }
}

const MUSIC_APPS: &[&str] = &[
    "com.apple.Music",
    "com.spotify.client",
    "com.tidal.desktop",
    "com.deezer.deezer-desktop",
    "com.amazon.music",
    "com.qobuz.QobuzDesktop",
    "com.coppertino.Vox",
    "com.swinsian.Swinsian",
    "com.netease.163music",
    "com.tencent.QQMusicMac",
    "com.kugou.mac.Music",
    "sh.cider.genten",
    "sh.cider.genten.mac",
    "tv.plex.plexamp",
    "com.github.th-ch.youtube-music",
    // aeri
    "io.github.grapedjuice.ytm-rs",
];

const BROWSERS: &[&str] = &[
    "com.apple.Safari",
    "com.apple.WebKit",
    "com.google.Chrome",
    "com.brave.Browser",
    "com.microsoft.edgemac",
    "com.operasoftware.Opera",
    "com.vivaldi.Vivaldi",
    "company.thebrowser",
    "org.chromium.Chromium",
    "org.mozilla",
    "app.zen-browser",
    "com.kagi.kagimacOS",
];

/// Apps whose songs are looked up without asking.
pub fn is_music_app(app_id: &str) -> bool {
    MUSIC_APPS.iter().any(|a| a.eq_ignore_ascii_case(app_id))
}

/// Browsers, and web apps installed from one (`com.google.Chrome.app.…`).
pub fn is_browser(app_id: &str) -> bool {
    BROWSERS.iter().any(|b| app_id.get(..b.len()).is_some_and(|p| p.eq_ignore_ascii_case(b)) && !app_id[b.len()..].starts_with(|c: char| c.is_alphanumeric()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apps_are_told_apart() {
        assert!(is_music_app("com.spotify.client") && !is_browser("com.spotify.client"));
        assert!(is_browser("com.google.Chrome.app.abc") && is_browser("org.mozilla.firefox") && is_browser("com.brave.Browser"));
        assert!(!is_browser("com.google.ChromeLike") && !is_browser("") && !is_browser("å"));
        assert!(!is_music_app("org.videolan.vlc"));
    }
}
