use std::collections::BTreeMap;
use std::fs::File;
use std::path::{Path, PathBuf};

use anyhow::Context;
use serde::{Deserialize, Serialize};

use crate::store::write_atomic;

/// Shared by every LyricFlow app, in `settings.toml`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub romanize: bool,
    pub translate: bool,
    /// Lets lyrics be sent to online services, which translation and romanizing anything
    /// but Japanese, Korean, Cyrillic and Greek need.
    pub online_language: bool,
    pub target_language: String,
    /// Positive shows lyrics later.
    pub offset_ms: i64,
    /// Preferred first. Sources not named come after.
    pub sources: Vec<String>,
    pub disabled_sources: Vec<String>,
    /// Browsers and other apps, by id: whether their titles may be looked up.
    pub apps: BTreeMap<String, bool>,
    pub overlay: Overlay,
    pub terminal: Terminal,
    /// Written by a newer version: kept.
    #[serde(flatten)]
    other: toml::Table,
}

impl Default for Settings {
    fn default() -> Self {
        let language = sys_locale::get_locale().and_then(|l| l.split(['-', '_', '.']).next().map(str::to_lowercase)).filter(|l| (2..=3).contains(&l.len()));
        Self {
            romanize: true,
            translate: false,
            online_language: false,
            target_language: language.unwrap_or_else(|| "en".into()),
            offset_ms: 0,
            sources: Vec::new(),
            disabled_sources: Vec::new(),
            apps: BTreeMap::new(),
            overlay: Overlay::default(),
            terminal: Terminal::default(),
            other: toml::Table::new(),
        }
    }
}

/// How the terminal UI looks.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Terminal {
    pub theme: String,
    pub centered: bool,
    /// An empty row after each line.
    pub spaced: bool,
    /// The romanization above the original, and filled in its place.
    pub romanized_first: bool,
}

impl Default for Terminal {
    fn default() -> Self {
        Self { theme: "amber".into(), centered: false, spaced: true, romanized_first: false }
    }
}

/// Languages to offer for translations: code and name.
pub const LANGUAGES: &[(&str, &str)] = &[
    ("ar", "Arabic"),
    ("bn", "Bengali"),
    ("zh-CN", "Chinese (Simplified)"),
    ("zh-TW", "Chinese (Traditional)"),
    ("nl", "Dutch"),
    ("en", "English"),
    ("fr", "French"),
    ("de", "German"),
    ("hi", "Hindi"),
    ("id", "Indonesian"),
    ("it", "Italian"),
    ("ja", "Japanese"),
    ("ko", "Korean"),
    ("ml", "Malayalam"),
    ("pl", "Polish"),
    ("pt", "Portuguese"),
    ("ru", "Russian"),
    ("es", "Spanish"),
    ("ta", "Tamil"),
    ("te", "Telugu"),
    ("th", "Thai"),
    ("tr", "Turkish"),
    ("uk", "Ukrainian"),
    ("vi", "Vietnamese"),
];

/// How the pop-over looks. Colours are RGBA.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Overlay {
    pub visible: bool,
    /// Clicks go through to what is below.
    pub locked: bool,
    /// Top left corner, in points.
    pub position: Option<[f32; 2]>,
    /// The monitor for a Wayland layer surface, which belongs to one. Any when `None`.
    pub monitor: Option<String>,
    pub width: f32,
    pub font: Option<String>,
    pub font_size: f32,
    pub sung: [u8; 4],
    pub unsung: [u8; 4],
    pub outline: [u8; 4],
    pub background: [u8; 4],
    pub show_next: bool,
    pub hide_when_paused: bool,
    pub hide_without_lyrics: bool,
}

impl Default for Overlay {
    fn default() -> Self {
        Self {
            visible: true,
            locked: false,
            position: None,
            monitor: None,
            width: 720.0,
            font: None,
            font_size: 30.0,
            sung: [255, 196, 84, 255],
            unsung: [255, 255, 255, 235],
            outline: [0, 0, 0, 200],
            background: [0, 0, 0, 0],
            show_next: true,
            hide_when_paused: true,
            hide_without_lyrics: true,
        }
    }
}

impl Settings {
    pub fn default_path() -> anyhow::Result<PathBuf> {
        Ok(crate::dirs()?.config_dir().join("settings.toml"))
    }

    /// The defaults when there is no file. An unreadable file is an error, so that nobody
    /// writes over it.
    pub fn load(path: &Path) -> anyhow::Result<Self> {
        match std::fs::read_to_string(path) {
            Ok(text) => toml::from_str(&text).with_context(|| format!("{} can't be read", path.display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e).with_context(|| format!("{} can't be read", path.display())),
        }
    }

    /// Changes the file as it is now, one program at a time, and returns the result.
    pub fn update(path: &Path, change: impl FnOnce(&mut Self)) -> anyhow::Result<Self> {
        std::fs::create_dir_all(path.parent().context("a file path has a folder")?)?;
        let lock = File::create(path.with_extension("lock"))?;
        lock.lock()?;
        let had = Self::load(path)?;
        let mut next = had.clone();
        change(&mut next);
        if next != had || !path.exists() {
            write_atomic(path, next.to_toml()?.as_bytes())?;
        }
        Ok(next)
    }

    /// Every built-in source, the user's order first.
    pub fn source_order(&self) -> Vec<String> {
        let all: Vec<String> = crate::sources::defaults().iter().map(|s| s.name().to_owned()).collect();
        let mut out: Vec<String> = self.sources.iter().filter(|c| all.contains(c)).cloned().collect();
        out.extend(all.into_iter().filter(|a| !self.sources.contains(a)));
        out
    }

    /// As it is written to the file.
    pub fn to_toml(&self) -> anyhow::Result<String> {
        Ok(toml::to_string_pretty(self)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changes_are_kept_with_what_it_does_not_know() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a/settings.toml");
        assert_eq!(Settings::load(&path).unwrap(), Settings::default());
        Settings::update(&path, |s| s.offset_ms = 5).unwrap();
        let text = format!("from_the_future = 3\n{}", std::fs::read_to_string(&path).unwrap());
        std::fs::write(&path, text).unwrap();
        Settings::update(&path, |s| s.translate = true).unwrap();
        let s = Settings::load(&path).unwrap();
        assert_eq!((s.offset_ms, s.translate), (5, true));
        assert!(std::fs::read_to_string(&path).unwrap().contains("from_the_future = 3"));
    }

    #[test]
    fn the_order_has_every_source_once() {
        let all = Settings::default().source_order();
        let o = Settings { sources: vec!["NetEase".into(), "Gone".into()], ..Default::default() }.source_order();
        assert_eq!((o.len(), o[0].as_str()), (all.len(), "NetEase"));
    }

    #[test]
    fn a_damaged_file_is_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        std::fs::write(&path, "romanize = maybe").unwrap();
        assert!(Settings::load(&path).is_err());
        assert!(Settings::update(&path, |s| s.translate = true).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "romanize = maybe");
    }

    #[test]
    fn two_writers_lose_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        std::thread::scope(|s| {
            for t in 0..4 {
                let path = &path;
                s.spawn(move || {
                    for i in 0..10 {
                        Settings::update(path, |s| s.apps.extend([(format!("app{t}-{i}"), true)])).unwrap();
                    }
                });
            }
        });
        assert_eq!(Settings::load(&path).unwrap().apps.len(), 40);
    }
}
