//! Lyric formats. Adapted from Prism's Lyrics.kt and WordTiming.kt (GPL-3.0),
//! https://github.com/Yigder/Prism.
//!
//! Parsers never fail: what can't be read gives no lines.

mod karaoke;
mod lrc;
mod lyricsfile;
mod lyricsplus;
mod ttml;

use std::sync::LazyLock;

use regex::Regex;

pub use karaoke::{decode_krc, krc, yrc};
pub use lrc::{lrc, to_lrc};
pub use lyricsfile::lyricsfile;
pub use lyricsplus::lyricsplus;
pub use ttml::ttml;

use crate::model::{Line, Word};

/// Lyrics without timing.
pub fn plain(text: &str) -> Vec<Line> {
    text.lines().map(str::trim).filter(|l| !l.is_empty()).map(|l| Line { text: l.into(), ..Default::default() }).collect()
}

/// TTML, LRC or plain text, whichever `text` is.
pub fn auto(text: &str) -> Vec<Line> {
    if text.trim_start().starts_with('<') {
        return ttml(text);
    }
    let lines = lrc(text);
    if lines.is_empty() { plain(text) } else { lines }
}

/// "Lyrics by: …" and the like, which sources put in as if they were sung.
fn is_credit(text: &str) -> bool {
    static CREDIT: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)^(\s*(lyrics?|words|composed|composer|written|writer|produced|producer|arranged|music|mixed|mastered|vocals?)\s*(by)?\s*[:：]|.*(作词|作詞|作曲|编曲|編曲|制作人|制作|混音|母带|和声|吉他|贝斯|鼓)\s*[:：])").unwrap()
    });
    CREDIT.is_match(text)
}

fn joined(words: &[Word]) -> String {
    words.iter().map(|w| w.text.as_str()).collect::<String>().trim().to_owned()
}

/// Timed pieces as words. Syllables stay apart, so that a Japanese line, which has no
/// spaces, still fills as it is sung. A space always goes to the piece before it.
fn pieces(syllables: impl IntoIterator<Item = (i64, i64, String)>) -> Vec<Word> {
    let mut out: Vec<Word> = Vec::new();
    for (start_ms, end_ms, text) in syllables {
        if text.starts_with(char::is_whitespace)
            && let Some(w) = out.last_mut().filter(|w| !w.text.ends_with(' '))
        {
            w.text.push(' ');
        }
        let t = text.trim();
        if !t.is_empty() {
            let space = if text.ends_with(char::is_whitespace) { " " } else { "" };
            out.push(Word { start_ms, end_ms, text: format!("{t}{space}") });
        }
    }
    out
}

/// Puts lines in order, gives each an end, and drops timings that can't be real.
pub fn tidy(mut lines: Vec<Line>) -> Vec<Line> {
    lines.sort_by_key(|l| l.start_ms.unwrap_or(i64::MIN));
    // A blank line only says when the one before it ends.
    for i in 1..lines.len() {
        let start = lines[i].start_ms;
        let prev = &mut lines[i - 1];
        if prev.end_ms.is_none() && prev.start_ms.is_some() {
            prev.end_ms = start;
        }
    }
    lines.retain(|l| !l.text.trim().is_empty());
    if lines.len() >= 3 && lines.iter().all(|l| l.start_ms == lines[0].start_ms) {
        for l in &mut lines {
            (l.start_ms, l.end_ms) = (None, None);
            l.words.clear();
            l.background.clear();
        }
    }
    if bogus_words(&lines) {
        for l in &mut lines {
            l.words.clear();
            l.background.clear();
        }
    }
    lines
}

/// One "word" per line, which some sources call word timing. Or words stamped outside their line in 30% of lines, or a line's time shared out evenly
/// among its words in 70% of them: not how anyone sang it.
fn bogus_words(lines: &[Line]) -> bool {
    let timed: Vec<&Line> = lines.iter().filter(|l| l.words.len() >= 2).collect();
    if timed.is_empty() {
        return true;
    }
    let bad = timed.iter().filter(|l| !fits_line(l)).count();
    let long: Vec<_> = timed.iter().filter(|l| l.words.len() >= 3).collect();
    let even = long.iter().filter(|l| shared_out(l)).count();
    bad as f32 / timed.len() as f32 >= 0.3 || (long.len() >= 3 && even as f32 / long.len() as f32 >= 0.7)
}

fn fits_line(l: &Line) -> bool {
    const SLACK: i64 = 1000;
    let start = l.start_ms.unwrap_or(0) - SLACK;
    let end = l.end_ms.map_or(i64::MAX, |e| e + SLACK);
    let mut last = start;
    l.words.iter().all(|w| {
        let ok = w.end_ms >= w.start_ms && w.start_ms >= start && w.start_ms <= end && w.start_ms >= last - 50;
        last = w.start_ms;
        ok
    })
}

fn shared_out(l: &Line) -> bool {
    let lengths = || l.words.iter().map(|w| w.end_ms - w.start_ms);
    let (min, max) = (lengths().min().unwrap_or(0), lengths().max().unwrap_or(0));
    min > 0 && max - min <= 2 && l.words.windows(2).all(|p| (p[1].start_ms - p[0].end_ms).abs() <= 2)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Lyrics, Timing};

    pub fn words(l: &Line) -> Vec<(i64, i64, &str)> {
        l.words.iter().map(|w| (w.start_ms, w.end_ms, w.text.as_str())).collect()
    }

    fn timing(lines: Vec<Line>) -> Timing {
        Lyrics { source: String::new(), lines }.timing()
    }

    fn line(start: i64, lens: &[i64]) -> Line {
        let mut at = start;
        let words: Vec<Word> = lens
            .iter()
            .map(|d| {
                at += d;
                Word { start_ms: at - d, end_ms: at, text: "la ".into() }
            })
            .collect();
        Line { start_ms: Some(start), end_ms: Some(at), text: joined(&words), words, ..Default::default() }
    }

    #[test]
    fn evenly_shared_words_lose_their_timing() {
        let even = (0..4).map(|i| line(i * 1000, &[200, 200, 200])).collect();
        assert_eq!(timing(tidy(even)), Timing::Line);
        let sung = (0..4).map(|i| line(i * 1000, &[100, 310, 190])).collect();
        assert_eq!(timing(tidy(sung)), Timing::Word);
    }

    #[test]
    fn words_outside_their_line_lose_their_timing() {
        let mut l = line(10_000, &[100, 300]);
        l.words[1].start_ms = 90_000;
        l.words[1].end_ms = 90_100;
        assert_eq!(timing(tidy(vec![l])), Timing::Line);
    }

    #[test]
    fn lines_that_never_move_are_plain() {
        assert_eq!(timing(tidy(lrc("[00:00.00]one\n[00:00.00]two\n[00:00.00]three"))), Timing::Plain);
    }

    #[test]
    fn one_word_a_line_is_line_timing() {
        assert_eq!(timing(tidy(vec![line(0, &[900]), line(2000, &[700])])), Timing::Line);
    }

    #[test]
    fn auto_tells_formats_apart() {
        assert_eq!(timing(auto("[00:01.00]hello")), Timing::Line);
        assert_eq!(timing(auto("hello\n\nthere")), Timing::Plain);
        assert_eq!(auto("hello\n\nthere").len(), 2);
        assert_eq!(timing(auto("<tt><body><p begin=\"1\" end=\"2\">hi</p></body></tt>")), Timing::Line);
    }

    #[test]
    fn junk_gives_nothing_and_does_not_panic() {
        for s in ["", "[", "[00:", "[99999999999999999999:00.00]x", "<", "<tt><p begin=\"x\">", "{\"lyrics\":3}", "[1,2", "[1,2]<", "[99999999999999999999,1]<0,1,0>x", "(0,1,0)"] {
            lrc(s);
            ttml(s);
            yrc(s);
            krc(s);
            lyricsplus(s);
            lyricsfile(s);
            assert_eq!(decode_krc(s), None);
        }
    }
}
