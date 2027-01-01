//! The settings panel's rows: what they say and what changing them does.

use lyricflow_core::settings::LANGUAGES;
use lyricflow_core::{Command, Settings};

use crate::theme::{THEMES, theme};

const OFFSET_STEP_MS: i64 = 50;
const OFFSET_MOST_MS: i64 = 5000;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Page {
    #[default]
    Display,
    Lyrics,
    Language,
    Apps,
}

pub const PAGES: [(Page, &str); 4] = [(Page::Display, "Display"), (Page::Lyrics, "Lyrics"), (Page::Language, "Language"), (Page::Apps, "Apps")];

impl Page {
    /// The page `by` tabs further, round and round.
    pub fn turn(self, by: i64) -> Self {
        let at = PAGES.iter().position(|(p, _)| *p == self).unwrap_or(0) as i64;
        PAGES[(at + by).rem_euclid(PAGES.len() as i64) as usize].0
    }

    pub fn rows(self, s: &Settings) -> Vec<Row> {
        match self {
            Self::Display => vec![Row::Theme, Row::Centered, Row::Spaced, Row::RomanizedFirst],
            Self::Lyrics => std::iter::once(Row::Offset).chain(s.source_order().into_iter().map(Row::Source)).chain([Row::Clear]).collect(),
            Self::Language => vec![Row::Romanize, Row::Online, Row::Translate, Row::Target],
            Self::Apps => s.apps.keys().cloned().map(Row::App).collect(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Row {
    Theme,
    Centered,
    Spaced,
    RomanizedFirst,
    Offset,
    Source(String),
    Clear,
    Romanize,
    Online,
    Translate,
    Target,
    App(String),
}

fn on(yes: bool) -> String {
    if yes { "on" } else { "off" }.into()
}

/// The place `by` further in a list, round and round. From nowhere, the first.
fn step(at: Option<usize>, by: i64, len: usize) -> usize {
    at.map_or(0, |i| (i as i64 + by).rem_euclid(len as i64) as usize)
}

impl Row {
    pub fn name(&self, s: &Settings) -> String {
        match self {
            Self::Theme => "Theme".into(),
            Self::Centered => "Centre the lyrics".into(),
            Self::Spaced => "Space between lines".into(),
            Self::RomanizedFirst => "First in a line".into(),
            Self::Offset => "Show lyrics later by".into(),
            Self::Source(name) => format!("{}. {name}", s.source_order().iter().position(|o| o == name).map_or(0, |i| i + 1)),
            Self::Clear => "Clear saved lyrics".into(),
            Self::Romanize => "Romanization".into(),
            Self::Online => "Online language services".into(),
            Self::Translate => "Translation".into(),
            Self::Target => "Translate to".into(),
            Self::App(id) => id.clone(),
        }
    }

    pub fn value(&self, s: &Settings) -> String {
        match self {
            Self::Theme => theme(&s.terminal.theme).name.into(),
            Self::Centered => on(s.terminal.centered),
            Self::Spaced => on(s.terminal.spaced),
            Self::RomanizedFirst => if s.terminal.romanized_first { "romanization" } else { "original" }.into(),
            Self::Offset => format!("{} ms", s.offset_ms),
            Self::Source(name) => on(!s.disabled_sources.contains(name)),
            Self::Clear => "enter".into(),
            Self::Romanize => on(s.romanize),
            Self::Online => on(s.online_language),
            Self::Translate => on(s.translate && s.online_language),
            Self::Target => LANGUAGES.iter().find(|(code, _)| *code == s.target_language).map_or(s.target_language.clone(), |(_, n)| (*n).into()),
            Self::App(id) => if s.apps.get(id) == Some(&true) { "allowed" } else { "never" }.into(),
        }
    }

    pub fn hint(&self) -> &'static str {
        match self {
            Self::Theme => "The colours of the terminal. The pop-over has its own.",
            Self::Centered => "Or along the left side.",
            Self::Spaced => "An empty row after each line.",
            Self::RomanizedFirst => "Which one is on top and fills as it is sung.",
            Self::Offset => "For every song, to make up for slow speakers. Less than zero is sooner.",
            Self::Source(_) => "Shift+↑↓ or K J moves it. Word-by-word lyrics always win; the order decides between equals.",
            Self::Clear => "Every song is looked up again when it next plays.",
            Self::Romanize => "How the words sound, in Latin letters. Japanese, Korean, Cyrillic and Greek are done on this computer.",
            Self::Online => "Sends lyrics to Unison, or to Google. Needed to translate, and to romanize other scripts.",
            Self::Translate => "Sends lyrics to Unison, or to Google: turning it on turns online language services on.",
            Self::Target => "The language to translate to.",
            Self::App(_) => "Whether its titles may be sent to lyric services. Backspace forgets the answer, to be asked again.",
        }
    }

    /// Steps through the values, or switches between two.
    pub fn change(&self, by: i64) -> Command {
        match self.clone() {
            Self::Theme => Command::edit(move |s| {
                let at = THEMES.iter().position(|t| t.name == theme(&s.terminal.theme).name);
                s.terminal.theme = THEMES[step(at, by, THEMES.len())].name.into();
            }),
            Self::Centered => Command::edit(|s| s.terminal.centered = !s.terminal.centered),
            Self::Spaced => Command::edit(|s| s.terminal.spaced = !s.terminal.spaced),
            Self::RomanizedFirst => Command::edit(|s| s.terminal.romanized_first = !s.terminal.romanized_first),
            Self::Offset => Command::edit(move |s| s.offset_ms = (s.offset_ms + by * OFFSET_STEP_MS).clamp(-OFFSET_MOST_MS, OFFSET_MOST_MS)),
            Self::Source(name) => Command::edit(move |s| {
                let had = s.disabled_sources.len();
                s.disabled_sources.retain(|d| *d != name);
                if s.disabled_sources.len() == had {
                    s.disabled_sources.push(name);
                }
            }),
            Self::Clear => Command::ClearCache,
            Self::Romanize => Command::edit(|s| s.romanize = !s.romanize),
            Self::Online => Command::edit(|s| s.online_language = !s.online_language),
            Self::Translate => Command::edit(|s| {
                s.translate = !(s.translate && s.online_language);
                s.online_language |= s.translate;
            }),
            Self::Target => Command::edit(move |s| {
                let at = LANGUAGES.iter().position(|(code, _)| *code == s.target_language);
                s.target_language = LANGUAGES[step(at, by, LANGUAGES.len())].0.into();
            }),
            Self::App(id) => Command::edit(move |s| {
                if let Some(allowed) = s.apps.get_mut(&id) {
                    *allowed = !*allowed;
                }
            }),
        }
    }

    /// Moves a source up (-1) or down (1).
    pub fn shift(&self, by: i64) -> Option<Command> {
        let Self::Source(name) = self.clone() else { return None };
        Some(Command::edit(move |s| {
            let mut order = s.source_order();
            let from = order.iter().position(|o| *o == name);
            let to = from.and_then(|i| i.checked_add_signed(by as isize)).filter(|to| *to < order.len());
            if let (Some(from), Some(to)) = (from, to) {
                order.swap(from, to);
                s.sources = order;
            }
        }))
    }

    pub fn forget(&self) -> Option<Command> {
        let Self::App(id) = self.clone() else { return None };
        Some(Command::edit(move |s| s.apps.retain(|app, _| *app != id)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn apply(s: &mut Settings, c: Command) {
        let Command::Edit(change) = c else { panic!("not an edit") };
        change(s);
    }

    #[test]
    fn every_row_changes_and_says_so() {
        let mut s = Settings::default();
        s.apps.insert("com.example".into(), true);
        for (page, _) in PAGES {
            for row in page.rows(&s).into_iter().filter(|r| *r != Row::Clear) {
                let (before, mut next) = (row.value(&s), s.clone());
                apply(&mut next, row.change(1));
                assert_ne!(row.value(&next), before, "{row:?}");
            }
        }
    }

    #[test]
    fn sources_move_and_stop_at_the_ends() {
        let mut s = Settings::default();
        let first = s.source_order()[0].clone();
        apply(&mut s, Row::Source(first.clone()).shift(-1).unwrap());
        assert_eq!(s.source_order()[0], first);
        apply(&mut s, Row::Source(first.clone()).shift(1).unwrap());
        assert_eq!(s.source_order()[1], first);
        assert!(Row::Theme.shift(1).is_none());
    }

    #[test]
    fn translation_brings_what_it_needs() {
        let mut s = Settings::default();
        (s.translate, s.online_language) = (true, false);
        apply(&mut s, Row::Translate.change(1));
        assert!(s.translate && s.online_language);
        apply(&mut s, Row::Translate.change(1));
        assert!(!s.translate && s.online_language);
    }

    #[test]
    fn forgetting_an_app_asks_again() {
        let mut s = Settings::default();
        s.apps.insert("com.example".into(), false);
        apply(&mut s, Row::App("com.example".into()).forget().unwrap());
        assert!(s.apps.is_empty());
    }
}
