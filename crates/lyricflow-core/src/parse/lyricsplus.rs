use serde_json::Value;

use super::{is_credit, joined, pieces, tidy};
use crate::model::Line;

/// A number, or one written as a string.
fn num(v: &Value) -> Option<i64> {
    v.as_f64().or_else(|| v.as_str()?.parse().ok()).filter(|n| n.is_finite()).map(|n| n as i64)
}

/// LyricsPlus v2 JSON.
pub fn lyricsplus(body: &str) -> Vec<Line> {
    let root: Value = serde_json::from_str(body).unwrap_or_default();
    let untimed = root["type"] == "None";
    let lines = root["lyrics"].as_array().into_iter().flatten().filter_map(|l| {
        let start = num(&l["time"]);
        let syllables = |background: bool| {
            let all = l["syllabus"].as_array().into_iter().flatten();
            pieces(all.filter(move |s| (s["isBackground"] == true) == background).filter_map(|s| {
                let at = num(&s["time"])?;
                Some((at, at + num(&s["duration"]).unwrap_or(0).max(0), s["text"].as_str()?.to_owned()))
            }))
        };
        let (words, background) = if untimed { Default::default() } else { (syllables(false), syllables(true)) };
        let text = match joined(&words) {
            t if t.is_empty() && background.is_empty() => l["text"].as_str()?.trim().to_owned(),
            t => t,
        };
        if text.is_empty() || is_credit(&text) || (start.is_none() && !untimed) {
            return None;
        }
        let end = start.zip(num(&l["duration"]).filter(|d| *d > 0)).map(|(s, d)| s + d);
        let romanized = l["transliteration"]["text"].as_str().map(|t| t.trim().to_owned()).filter(|t| !t.is_empty());
        Some(Line {
            start_ms: start.filter(|_| !untimed),
            end_ms: end.max(background.last().map(|w| w.end_ms)).filter(|_| !untimed),
            text,
            words,
            background,
            romanized,
            ..Default::default()
        })
    });
    tidy(lines.collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse::tests::words;

    #[test]
    fn syllables_keep_their_times() {
        let l = lyricsplus(
            r#"{"type":"Word","lyrics":[{"time":1000,"duration":900,"text":"run away","syllabus":[
            {"time":1000,"duration":200,"text":"run "},{"time":"1200","duration":100,"text":"a"},{"time":1300,"duration":600,"text":"way"},
            {"time":1900,"duration":300,"text":"(hey)","isBackground":true}],"transliteration":{"text":"ran"}}]}"#,
        );
        assert_eq!(words(&l[0]), [(1000, 1200, "run "), (1200, 1300, "a"), (1300, 1900, "way")]);
        assert_eq!((l[0].end_ms, l[0].text.as_str()), (Some(2200), "run away"));
        assert_eq!(l[0].romanized.as_deref(), Some("ran"));
    }

    #[test]
    fn line_timed_and_untimed() {
        let l = lyricsplus(r#"{"type":"Line","lyrics":[{"time":5,"duration":10,"text":"only a line","syllabus":[]}]}"#);
        assert_eq!((l[0].start_ms, l[0].end_ms, l[0].words.len()), (Some(5), Some(15), 0));
        let l = lyricsplus(r#"{"type":"None","lyrics":[{"time":0,"duration":0,"text":"no times"}]}"#);
        assert_eq!((l[0].start_ms, l[0].text.as_str()), (None, "no times"));
    }
}
