use std::collections::HashMap;

use roxmltree::{Document, Node};

use super::{is_credit, joined, tidy};
use crate::model::{Line, Word};

fn attr<'a>(n: &Node<'a, '_>, name: &str) -> Option<&'a str> {
    n.attributes().find(|a| a.name() == name).map(|a| a.value())
}

/// `12.3`, `12.3s`, `1:02.5` or `1:01:02.5`.
fn time(t: Option<&str>) -> Option<i64> {
    let t = t?.trim();
    if let Some(ms) = t.strip_suffix("ms") {
        return ms.parse::<f64>().ok().map(|v| v as i64);
    }
    let secs = t.trim_end_matches('s').split(':').try_fold(0.0, |acc, p| p.parse::<f64>().ok().map(|v| acc * 60.0 + v))?;
    (secs.is_finite() && secs >= 0.0).then_some((secs * 1000.0).round() as i64)
}

/// Apple Music's TTML, timed by word or by line, or not at all.
pub fn ttml(text: &str) -> Vec<Line> {
    let Ok(doc) = Document::parse(text) else { return Vec::new() };
    // Apple keeps rōmaji apart, in <transliterations>, by each line's key.
    let roman: HashMap<&str, String> = doc
        .descendants()
        .filter(|n| n.tag_name().name() == "text" && n.ancestors().any(|a| a.tag_name().name() == "transliterations"))
        .filter_map(|n| Some((attr(&n, "for")?, sung_text(&n))))
        .collect();
    let lines = doc.descendants().filter(|n| n.tag_name().name() == "p").filter_map(|p| {
        let mut line = Line { start_ms: time(attr(&p, "begin")), end_ms: time(attr(&p, "end")), ..Default::default() };
        collect(&p, &mut line.words, &mut line.background, false);
        if let Some(w) = line.words.first_mut() {
            w.text = w.text.trim_start().to_owned();
        }
        line.text = if line.words.is_empty() { sung_text(&p) } else { joined(&line.words) };
        line.start_ms = line.start_ms.or(line.words.first().map(|w| w.start_ms));
        line.end_ms = line.end_ms.max(line.background.last().map(|w| w.end_ms));
        line.romanized = role_text(&p, "x-roman").or_else(|| roman.get(attr(&p, "key")?).cloned()).filter(|r| !r.is_empty());
        (!line.text.is_empty() && !is_credit(&line.text)).then_some(line)
    });
    tidy(lines.collect())
}

/// Timed spans in order. A space between two spans belongs to the word before it.
fn collect(node: &Node, words: &mut Vec<Word>, background: &mut Vec<Word>, in_background: bool) {
    for n in node.children() {
        if n.is_text() {
            let to = if in_background { &mut *background } else { &mut *words };
            if n.text().is_some_and(|t| t.contains(char::is_whitespace))
                && let Some(w) = to.last_mut().filter(|w| !w.text.ends_with(' '))
            {
                w.text.push(' ');
            }
            continue;
        }
        match attr(&n, "role") {
            Some("x-bg") => {
                if let Some(w) = background.last_mut().filter(|w| !w.text.ends_with(' ')) {
                    w.text.push(' ');
                }
                collect(&n, words, background, true);
            }
            Some(_) => {}
            None if n.children().any(|c| c.is_element()) => collect(&n, words, background, in_background),
            None => {
                let text = n.text().unwrap_or_default();
                if let (Some(start_ms), false) = (time(attr(&n, "begin")), text.is_empty()) {
                    let end_ms = time(attr(&n, "end")).unwrap_or(start_ms).max(start_ms);
                    let to = if in_background { &mut *background } else { &mut *words };
                    to.push(Word { start_ms, end_ms, text: text.to_owned() });
                }
            }
        }
    }
}

/// A line's text without backing vocals, translations and romanizations.
fn sung_text(node: &Node) -> String {
    fn add(n: &Node, out: &mut String) {
        for c in n.children() {
            if c.is_text() {
                out.push_str(c.text().unwrap_or_default());
            } else if attr(&c, "role").is_none() {
                add(&c, out);
            }
        }
    }
    let mut out = String::new();
    add(node, &mut out);
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn role_text(p: &Node, role: &str) -> Option<String> {
    p.descendants().find(|n| attr(n, "role") == Some(role)).map(|n| sung_text(&n))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Lyrics, Timing};
    use crate::parse::tests::words;

    fn doc(body: &str) -> String {
        format!(
            r#"<tt xmlns="http://www.w3.org/ns/ttml" xmlns:ttm="http://www.w3.org/ns/ttml#metadata" xmlns:itunes="http://music.apple.com/lyric-ttml-internal" itunes:timing="Word"><head><metadata><iTunesMetadata><transliterations><transliteration><text for="L1">ao <span begin="1">sora</span></text></transliteration></transliterations></iTunesMetadata></metadata></head><body><div>{body}</div></body></tt>"#
        )
    }

    #[test]
    fn words_background_and_romanization() {
        let l = ttml(&doc(
            r#"<p begin="1.0" end="1:02.5" itunes:key="L1"><span begin="1.0" end="1.4">Salt</span> <span begin="1.5" end="1.9">&amp;</span> <span begin="2" end="2.2">wa</span><span begin="2.2" end="2.9">ter</span><span ttm:role="x-bg"><span begin="3.0" end="3.5">(ooh</span> <span begin="3.5" end="4">ah)</span></span><span ttm:role="x-translation" xml:lang="en">nope</span></p>"#,
        ));
        assert_eq!(words(&l[0]), [(1000, 1400, "Salt "), (1500, 1900, "& "), (2000, 2200, "wa"), (2200, 2900, "ter")]);
        assert_eq!(l[0].text, "Salt & water");
        assert_eq!(joined(&l[0].background), "(ooh ah)");
        assert_eq!(l[0].end_ms, Some(62_500));
        assert_eq!(l[0].romanized.as_deref(), Some("ao sora"));
    }

    #[test]
    fn line_timed_and_untimed() {
        let timing = |lines| Lyrics { source: String::new(), lines }.timing();
        assert_eq!(timing(ttml(&doc(r#"<p begin="1" end="2">one</p><p begin="3" end="4">two</p>"#))), Timing::Line);
        let l = ttml(&doc("<p>one</p><p>two</p>"));
        assert_eq!((l.len(), timing(l)), (2, Timing::Plain));
    }

    #[test]
    fn inline_romanization() {
        let l = ttml(&doc(r#"<p begin="1" end="2">青い空<span ttm:role="x-roman">aoi sora</span></p>"#));
        assert_eq!((l[0].text.as_str(), l[0].romanized.as_deref()), ("青い空", Some("aoi sora")));
    }
}
