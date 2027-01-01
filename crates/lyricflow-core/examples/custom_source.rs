//! Adds a lyric source of your own: `.lrc` files named `Artist - Title.lrc` in a folder.
//!
//! `cargo run -p lyricflow-core --example custom_source -- ~/Music/lyrics`

use std::path::PathBuf;
use std::sync::Arc;

use async_trait::async_trait;
use lyricflow_core::{Engine, Fit, Found, LyricSource, Track, now_ms, parse};

struct Folder(PathBuf);

#[async_trait]
impl LyricSource for Folder {
    fn name(&self) -> &str {
        "My folder"
    }

    async fn fetch(&self, _: &reqwest::Client, track: &Track) -> anyhow::Result<Vec<Found>> {
        // Titles come from other apps: a slash must not lead out of the folder.
        let name = format!("{} - {}.lrc", track.artist, track.title).replace(['/', '\\'], "_");
        match std::fs::read_to_string(self.0.join(name)) {
            Ok(text) => Ok(Found::new(self.name(), parse::auto(&text), Fit::Full(3.0), false).into_iter().collect()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(vec![]),
            Err(e) => Err(e.into()),
        }
    }
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let folder = std::env::args_os().nth(1).map_or_else(|| PathBuf::from("."), PathBuf::from);
    // `.no_default_sources()` before `.source(…)` would ask only this one.
    let engine = Engine::builder().source(Arc::new(Folder(folder))).start()?;
    let mut state = engine.state();
    loop {
        let s = state.borrow_and_update().clone();
        let title = s.track.as_ref().map(|t| t.title.as_str()).unwrap_or("nothing");
        let line = s.lyrics.as_ref().filter(|_| s.synced()).and_then(|l| Some(l.lines[l.current(s.lyric_ms(now_ms()))?].text.as_str()));
        println!("{title}: {:?} {}", s.status, line.unwrap_or_default());
        state.changed().await?;
    }
}
