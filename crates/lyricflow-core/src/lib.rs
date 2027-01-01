//! LyricFlow's engine: notices what is playing, finds its lyrics, and keeps time.

pub mod clock;
pub mod matching;
pub mod model;
pub mod parse;
pub mod player;
pub mod sources;
mod store;

pub use clock::Clock;
pub use matching::Fit;
pub use model::{Line, Lyrics, Timing, Track, Word};
pub use player::{PlayerCommand, PlayerEvent, PlayerSource};
pub use sources::{Found, LyricSource};

/// Unix time in milliseconds, which [`Clock`] counts in.
pub fn now_ms() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs_f64() * 1000.0
}

fn dirs() -> anyhow::Result<directories::ProjectDirs> {
    directories::ProjectDirs::from("", "", "lyricflow").ok_or_else(|| anyhow::anyhow!("no home folder"))
}
