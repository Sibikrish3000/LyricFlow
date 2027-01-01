//! What is kept between runs: lyrics and translations (a cache) and choices made for a song.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use anyhow::Context;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::language::Extra;
use crate::model::Track;
use crate::sources::Found;

/// How long "no lyrics" is believed.
const NONE_FOR_MS: f64 = 24.0 * 3600.0 * 1000.0;
/// Entries of another version are fetched again.
const VERSION: u32 = 1;

/// Writes a file whole: readers see the old one or the new one, never half.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> anyhow::Result<()> {
    static COUNT: AtomicU32 = AtomicU32::new(0);
    let dir = path.parent().context("a file path has a folder")?;
    std::fs::create_dir_all(dir)?;
    let part = path.with_extension(format!("{}-{}.part", std::process::id(), COUNT.fetch_add(1, Ordering::Relaxed)));
    let written = std::fs::File::create(&part).and_then(|mut f| f.write_all(bytes)).and_then(|()| std::fs::rename(&part, path));
    if written.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    written.with_context(|| format!("couldn't write {}", path.display()))
}

/// Choices made for one song.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SongPrefs {
    /// The source picked by hand.
    pub source: Option<String>,
    /// Added to the offset for all songs.
    pub offset_ms: i64,
    /// Follow the lyrics' timing even though the song's length says it may be off.
    pub trust_timing: bool,
}

#[derive(Serialize, Deserialize)]
pub(crate) struct Entry {
    version: u32,
    saved_ms: f64,
    /// Whether every source answered. If not, they are asked again next time.
    pub complete: bool,
    pub found: Vec<Found>,
}

#[derive(Clone)]
pub(crate) struct Store {
    pub cache: PathBuf,
    pub data: PathBuf,
}

pub(crate) fn song_key(t: &Track) -> String {
    let secs = t.duration_ms.map(|d| (d + 500) / 1000);
    hash(&format!("{}\n{}\n{secs:?}\n{}", t.title.to_lowercase(), t.artist.to_lowercase(), t.browser))
}

fn hash(s: &str) -> String {
    format!("{:x}", Sha256::digest(s))[..32].to_owned()
}

fn read<T: DeserializeOwned>(path: &Path) -> Option<T> {
    let bytes = std::fs::read(path).ok()?;
    serde_json::from_slice(&bytes).inspect_err(|e| log::warn!("{} is damaged: {e}", path.display())).ok()
}

fn write(path: &Path, v: &impl Serialize) {
    let written = serde_json::to_vec(v).map_err(anyhow::Error::from).and_then(|b| write_atomic(path, &b));
    if let Err(e) = written {
        log::warn!("{e:#}");
    }
}

impl Store {
    fn lyrics_path(&self, key: &str) -> PathBuf {
        self.cache.join("lyrics").join(format!("{key}.json"))
    }

    pub fn prefs_path(&self, key: &str) -> PathBuf {
        self.data.join("songs").join(format!("{key}.json"))
    }

    fn extras_path(&self, lines: &[String], want: &str) -> PathBuf {
        self.cache.join("language").join(format!("{}.json", hash(&format!("{want}\n{}", lines.join("\n")))))
    }

    /// What is known about a song, unless it is too old or can't be read.
    pub fn lyrics(&self, key: &str, now_ms: f64) -> Option<Entry> {
        read::<Entry>(&self.lyrics_path(key)).filter(|e| e.version == VERSION && (!e.found.is_empty() || (0.0..NONE_FOR_MS).contains(&(now_ms - e.saved_ms))))
    }

    pub fn save_lyrics(&self, key: &str, found: &[Found], complete: bool, now_ms: f64) {
        write(&self.lyrics_path(key), &Entry { version: VERSION, saved_ms: now_ms, complete, found: found.to_vec() });
    }

    pub fn prefs(&self, key: &str) -> SongPrefs {
        read(&self.prefs_path(key)).unwrap_or_default()
    }

    pub fn save_prefs(&self, key: &str, prefs: &SongPrefs) {
        write(&self.prefs_path(key), prefs);
    }

    pub fn extras(&self, lines: &[String], want: &str) -> Option<Vec<Extra>> {
        read::<Vec<Extra>>(&self.extras_path(lines, want)).filter(|e| e.len() == lines.len())
    }

    pub fn save_extras(&self, lines: &[String], want: &str, extras: &[Extra]) {
        write(&self.extras_path(lines, want), &extras);
    }

    /// Forgets lyrics and translations. Choices made for songs stay.
    pub fn clear(&self) {
        for d in ["lyrics", "language"] {
            let _ = std::fs::remove_dir_all(self.cache.join(d));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store(dir: &Path) -> Store {
        Store { cache: dir.join("c"), data: dir.join("d") }
    }

    #[test]
    fn none_is_believed_for_a_day() {
        let dir = tempfile::tempdir().unwrap();
        let s = store(dir.path());
        s.save_lyrics("k", &[], true, 1000.0);
        assert!(s.lyrics("k", 2000.0).is_some());
        assert!(s.lyrics("k", 1000.0 + NONE_FOR_MS + 1.0).is_none());
    }

    #[test]
    fn a_damaged_entry_is_no_entry() {
        let dir = tempfile::tempdir().unwrap();
        let s = store(dir.path());
        s.save_lyrics("k", &[], true, 1000.0);
        std::fs::write(s.lyrics_path("k"), "{\"version\":1,").unwrap();
        assert!(s.lyrics("k", 2000.0).is_none());
    }

    #[test]
    fn clearing_keeps_choices() {
        let dir = tempfile::tempdir().unwrap();
        let s = store(dir.path());
        s.save_lyrics("k", &[], true, 1000.0);
        s.save_prefs("k", &SongPrefs { offset_ms: 7, ..Default::default() });
        s.clear();
        assert!(s.lyrics("k", 1001.0).is_none());
        assert_eq!(s.prefs("k").offset_ms, 7);
    }
}
