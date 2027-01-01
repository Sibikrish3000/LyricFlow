//! LyricFlow's engine: notices what is playing, finds its lyrics, and keeps time.
//!
//! Start an [`Engine`], watch its [`State`], and draw it. [`State::lyric_ms`] says where in
//! the song it is at any moment, and [`Line::sung_chars`] how much of a line has been sung.
//!
//! ```no_run
//! # async fn demo() -> anyhow::Result<()> {
//! let engine = lyricflow_core::Engine::builder().start()?;
//! let mut state = engine.state();
//! while state.changed().await.is_ok() {
//!     let s = state.borrow_and_update().clone();
//!     println!("{:?}: {:?}", s.track, s.status);
//! }
//! # Ok(())
//! # }
//! ```
//!
//! To add to it, implement [`LyricSource`], [`PlayerSource`] or [`Translator`] and give it to
//! the [`Builder`](engine::Builder). See `examples/custom_source.rs`.

pub mod clock;
pub mod engine;
mod japanese;
pub mod language;
pub mod matching;
pub mod model;
pub mod parse;
pub mod player;
mod romanize;
pub mod settings;
pub mod sources;
mod store;

/// What [`LyricSource`], [`PlayerSource`] and [`Translator`] are written with, so the versions match.
pub use async_trait::async_trait;
pub use reqwest;

pub use clock::Clock;
pub use engine::{Command, Engine, State, Status};
pub use language::{Extra, Translator};
pub use matching::Fit;
pub use model::{Line, Lyrics, Timing, Track, Word};
pub use player::{PlayerCommand, PlayerEvent, PlayerSource};
pub use settings::{Overlay, Settings, Terminal};
pub use sources::{Found, LyricSource};
pub use store::SongPrefs;

/// Unix time in milliseconds, which [`Clock`] counts in.
pub fn now_ms() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs_f64() * 1000.0
}

fn dirs() -> anyhow::Result<directories::ProjectDirs> {
    directories::ProjectDirs::from("", "", "lyricflow").ok_or_else(|| anyhow::anyhow!("no home folder"))
}
