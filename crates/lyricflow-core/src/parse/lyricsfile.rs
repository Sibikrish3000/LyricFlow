use serde::Deserialize;

use super::{is_credit, joined, pieces, tidy};
use crate::model::Line;

#[derive(Deserialize)]
struct File {
    #[serde(default)]
    lines: Vec<Cue>,
}

#[derive(Deserialize)]
struct Cue {
    #[serde(default)]
    text: String,
    start_ms: i64,
    end_ms: Option<i64>,
    #[serde(default)]
    words: Vec<Cue>,
}

/// LRCLIB's `lyricsfile` (YAML), which can time each word.
pub fn lyricsfile(text: &str) -> Vec<Line> {
    let Ok(mut file) = serde_yaml_ng::from_str::<File>(text) else { return Vec::new() };
    file.lines.sort_by_key(|l| l.start_ms);
    let lines = (0..file.lines.len()).filter_map(|i| {
        let l = &file.lines[i];
        let end = l.end_ms.or(file.lines.get(i + 1).map(|n| n.start_ms));
        let words = pieces(l.words.iter().enumerate().map(|(j, w)| {
            let until = w.end_ms.or(l.words.get(j + 1).map(|n| n.start_ms)).or(end).unwrap_or(w.start_ms);
            (w.start_ms, until.max(w.start_ms), w.text.clone())
        }));
        let text = if words.is_empty() { l.text.trim().to_owned() } else { joined(&words) };
        (!text.is_empty() && !is_credit(&text)).then_some(Line { start_ms: Some(l.start_ms), end_ms: end, text, words, ..Default::default() })
    });
    tidy(lines.collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse::tests::words;

    #[test]
    fn words_end_where_the_next_starts() {
        let l = lyricsfile(
            "version: '1.0'\nlines:\n- text: slow river\n  start_ms: 1000\n  end_ms: 2000\n  words:\n  - text: 'slow '\n    start_ms: 1000\n  - text: river\n    start_ms: 1300\n",
        );
        assert_eq!(words(&l[0]), [(1000, 1300, "slow "), (1300, 2000, "river")]);
        assert_eq!(l[0].text, "slow river");
    }

    #[test]
    fn whole_lines_called_words_are_line_timing() {
        let l = lyricsfile("lines:\n- text: slow river\n  start_ms: 1000\n  end_ms: 2000\n  words:\n  - text: slow river\n    start_ms: 1000\n");
        assert!(l[0].words.is_empty());
    }
}
