use std::sync::LazyLock;

use regex::{Captures, Regex};

use super::{is_credit, joined, tidy};
use crate::model::{Line, Word};

static STAMP: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\s*\[(\d{1,3}):(\d{1,2})(?:[.:](\d{1,3}))?\]").unwrap());
static WORD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<(\d{1,3}):(\d{1,2})(?:[.:](\d{1,3}))?>").unwrap());
static OFFSET: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^\[offset:\s*([+-]?\d{1,9})\s*\]$").unwrap());
/// Apple's singer label, "v1: ".
static SINGER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(<[^>]*>)?\s*v\d{1,4}\s*:\s*").unwrap());

fn ms(c: &Captures) -> i64 {
    let n = |i: usize| c.get(i).map_or("", |m| m.as_str());
    // "5" is 500 ms and "05" is 50.
    let frac: i64 = format!("{:0<3}", n(3)).parse().unwrap_or(0);
    n(1).parse::<i64>().unwrap_or(0) * 60_000 + n(2).parse::<i64>().unwrap_or(0) * 1000 + frac
}

/// LRC, with word stamps (`<00:12.00>`) where it has them.
pub fn lrc(text: &str) -> Vec<Line> {
    let mut offset = 0;
    let mut raw: Vec<(i64, String)> = Vec::new();
    for line in text.lines().map(str::trim) {
        if let Some(c) = OFFSET.captures(line) {
            offset = c[1].parse().unwrap_or(0);
            continue;
        }
        let mut rest = line;
        let mut stamps = Vec::new();
        while let Some(c) = STAMP.captures(rest) {
            stamps.push(ms(&c));
            rest = &rest[c[0].len()..];
        }
        let content = SINGER.replace(rest.trim(), "$1");
        if stamps.is_empty() || is_credit(&WORD.replace_all(&content, "")) {
            continue;
        }
        raw.extend(stamps.into_iter().map(|s| (s, content.to_string())));
    }
    raw.sort_by_key(|(s, _)| *s);
    // A positive offset means the lyrics come sooner than stamped.
    let shift = |t: i64| (t - offset).max(0);
    let lines = (0..raw.len()).map(|i| {
        let (start, content) = &raw[i];
        let end = raw.get(i + 1).map(|n| n.0);
        let mut words = word_stamps(content, *start, end.unwrap_or(start + 5000));
        for w in &mut words {
            (w.start_ms, w.end_ms) = (shift(w.start_ms), shift(w.end_ms));
        }
        let text = if words.is_empty() { WORD.replace_all(content, "").trim().to_owned() } else { joined(&words) };
        Line { start_ms: Some(shift(*start)), end_ms: end.map(shift), text, words, ..Default::default() }
    });
    tidy(lines.collect())
}

fn word_stamps(content: &str, line_start: i64, line_end: i64) -> Vec<Word> {
    let stamps: Vec<(usize, usize, i64)> = WORD
        .captures_iter(content)
        .map(|c| {
            let m = c.get(0).expect("whole match");
            (m.start(), m.end(), ms(&c))
        })
        .collect();
    let Some(first) = stamps.first() else { return Vec::new() };
    let mut out = Vec::new();
    let mut push = |start: i64, end: i64, text: &str| {
        if !text.trim().is_empty() {
            out.push(Word { start_ms: start, end_ms: end.max(start), text: text.to_owned() });
        }
    };
    // Words before the first stamp start with the line.
    push(line_start, first.2, &content[..first.0]);
    for (i, (_, from, start)) in stamps.iter().enumerate() {
        let next = stamps.get(i + 1);
        push(*start, next.map_or(line_end, |n| n.2), &content[*from..next.map_or(content.len(), |n| n.0)]);
    }
    if let Some(w) = out.first_mut() {
        w.text = w.text.trim_start().to_owned();
    }
    out
}

/// Line-timed LRC, or plain text when there is no timing.
pub fn to_lrc(lines: &[Line]) -> String {
    let mut out = String::new();
    for l in lines {
        let stamp = l.start_ms.map(|ms| format!("[{:02}:{:02}.{:02}]", ms / 60_000, ms / 1000 % 60, ms / 10 % 100)).unwrap_or_default();
        for text in [Some(&l.text), l.romanized.as_ref(), l.translated.as_ref()].into_iter().flatten() {
            out.push_str(&format!("{stamp}{text}\n"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse::tests::words;

    #[test]
    fn lines_and_ends() {
        let l = lrc("[ti:Test]\n[00:01.50]first light\n[00:04.05]\n[01:02.5]second light");
        assert_eq!(l.len(), 2);
        assert_eq!((l[0].start_ms, l[0].end_ms, l[0].text.as_str()), (Some(1500), Some(4050), "first light"));
        assert_eq!((l[1].start_ms, l[1].end_ms), (Some(62_500), None));
    }

    #[test]
    fn offset_makes_lines_sooner() {
        assert_eq!(lrc("[offset:+500]\n[00:02.00]hi")[0].start_ms, Some(1500));
        assert_eq!(lrc("[offset:-500]\n[00:02.00]hi")[0].start_ms, Some(2500));
    }

    #[test]
    fn repeated_stamps_repeat_the_line() {
        let l = lrc("[00:10.00][00:02.00]chorus\n[00:05.00]verse");
        assert_eq!(l.iter().map(|l| l.text.as_str()).collect::<Vec<_>>(), ["chorus", "verse", "chorus"]);
    }

    #[test]
    fn word_stamps_keep_what_comes_before_them() {
        let l = lrc("[00:01.00]Oh <00:01.40>quiet <00:01.90>moon<00:02.50>\n[00:05.00]next");
        assert_eq!(words(&l[0]), [(1000, 1400, "Oh "), (1400, 1900, "quiet "), (1900, 2500, "moon")]);
        assert_eq!(l[0].text, "Oh quiet moon");
    }

    #[test]
    fn credits_and_singer_labels_go() {
        let l = lrc("[00:00.00]Lyrics by: Someone\n[00:00.50]作词 : 某人\n[00:03.00]v1: words fall down");
        assert_eq!(l.len(), 1);
        assert_eq!(l[0].text, "words fall down");
    }

    #[test]
    fn writes_what_it_reads() {
        let text = "[00:01.50]first light\n[01:02.50]second light\n";
        assert_eq!(to_lrc(&lrc(text)), text);
    }
}
