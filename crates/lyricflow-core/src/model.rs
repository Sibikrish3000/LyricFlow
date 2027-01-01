use serde::{Deserialize, Serialize};

/// Removes characters that could command a terminal. Titles and lyrics are strangers' text.
pub(crate) fn clean(s: &mut String) {
    s.retain(|c| !c.is_control());
}

/// The song a player reports.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Track {
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
    /// `None` for live streams and players that don't say.
    pub duration_ms: Option<u64>,
    pub app_id: String,
    /// Titles from browsers are video titles and need cleaning.
    pub browser: bool,
    /// The player doesn't say how far in the song is, so lyrics can't follow it.
    #[serde(default)]
    pub no_position: bool,
}

/// A sung word or syllable. A space after it is part of `text`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Word {
    pub start_ms: i64,
    pub end_ms: i64,
    pub text: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Line {
    /// `None` in lyrics without timing.
    pub start_ms: Option<i64>,
    pub end_ms: Option<i64>,
    pub text: String,
    /// Empty unless the source timed each word. Joined, they are `text`.
    #[serde(default)]
    pub words: Vec<Word>,
    /// Backing vocals sung with the line.
    #[serde(default)]
    pub background: Vec<Word>,
    #[serde(default)]
    pub romanized: Option<String>,
    #[serde(default)]
    pub translated: Option<String>,
}

impl Line {
    /// How many characters of `text` have been sung at `ms`, with a fraction for the one
    /// being sung. Without word timing the whole line counts as sung once it starts.
    pub fn sung_chars(&self, ms: i64) -> f32 {
        let total = self.text.chars().count() as f32;
        if self.words.is_empty() {
            return if self.start_ms.is_some_and(|s| ms >= s) { total } else { 0.0 };
        }
        sung_chars(&self.words, ms).min(total)
    }
}

/// How many characters of `words` have been sung at `ms`. See [`Line::sung_chars`].
pub fn sung_chars(words: &[Word], ms: i64) -> f32 {
    let mut sung = 0.0;
    for w in words {
        if ms < w.start_ms {
            break;
        }
        let len = w.text.trim_end().chars().count() as f32;
        if ms < w.end_ms {
            sung += len * (ms - w.start_ms) as f32 / (w.end_ms - w.start_ms) as f32;
            break;
        }
        sung += w.text.chars().count() as f32;
    }
    sung
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Timing {
    Plain,
    Line,
    Word,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Lyrics {
    pub source: String,
    pub lines: Vec<Line>,
}

impl Lyrics {
    pub fn timing(&self) -> Timing {
        if self.lines.iter().any(|l| !l.words.is_empty()) {
            Timing::Word
        } else if self.lines.iter().any(|l| l.start_ms.is_some()) {
            Timing::Line
        } else {
            Timing::Plain
        }
    }

    /// The line being sung at `ms`: the last one that has started.
    pub fn current(&self, ms: i64) -> Option<usize> {
        self.lines.iter().rposition(|l| l.start_ms.is_some_and(|s| s <= ms))
    }

    /// When what is shown changes next: `ms` itself while a word is being sung.
    pub fn next_change(&self, ms: i64) -> Option<i64> {
        let words = || self.lines.iter().flat_map(|l| l.words.iter().chain(&l.background));
        if words().any(|w| (w.start_ms..w.end_ms).contains(&ms)) {
            return Some(ms);
        }
        words().map(|w| w.start_ms).chain(self.lines.iter().filter_map(|l| l.start_ms)).filter(|s| *s > ms).min()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn word(start_ms: i64, end_ms: i64, text: &str) -> Word {
        Word { start_ms, end_ms, text: text.into() }
    }

    #[test]
    fn sung_chars_follow_the_words() {
        let line = Line { start_ms: Some(1000), text: "blue sky".into(), words: vec![word(1000, 1400, "blue "), word(2000, 2300, "sky")], ..Default::default() };
        assert_eq!(line.sung_chars(0), 0.0);
        assert_eq!(line.sung_chars(1200), 2.0);
        assert_eq!(line.sung_chars(1700), 5.0);
        assert_eq!(line.sung_chars(2100), 6.0);
        assert_eq!(line.sung_chars(9000), 8.0);
    }

    #[test]
    fn a_word_without_length_does_not_divide_by_zero() {
        let line = Line { start_ms: Some(0), text: "hey".into(), words: vec![word(5, 5, "hey")], ..Default::default() };
        assert_eq!(line.sung_chars(5), 3.0);
    }

    #[test]
    fn next_change_is_now_while_a_word_is_sung() {
        let line = Line { start_ms: Some(1000), text: "a b".into(), words: vec![word(1000, 1400, "a "), word(2000, 2300, "b")], ..Default::default() };
        let l = Lyrics { source: String::new(), lines: vec![line] };
        assert_eq!([0, 1200, 1400, 2299, 2300].map(|ms| l.next_change(ms)), [Some(1000), Some(1200), Some(2000), Some(2299), None]);
    }

    #[test]
    fn current_is_the_last_started_line() {
        let at = |s| Line { start_ms: Some(s), text: "x".into(), ..Default::default() };
        let l = Lyrics { source: String::new(), lines: vec![at(1000), at(2000)] };
        assert_eq!((l.current(0), l.current(1500), l.current(9999)), (None, Some(0), Some(1)));
    }
}
