//! NetEase's YRC and KuGou's KRC, which time every syllable.

use std::io::Read;
use std::sync::LazyLock;

use base64::Engine as _;
use regex::Regex;

use super::{is_credit, joined, pieces, tidy};
use crate::model::Line;

static HEAD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\[(\d{1,9}),(\d{1,9})\]").unwrap());
static YRC: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\((\d{1,9}),(\d{1,9}),-?\d+\)").unwrap());
static KRC: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<(\d{1,9}),(\d{1,9}),-?\d+>").unwrap());

/// `[start,length](start,length,0)word…`
pub fn yrc(text: &str) -> Vec<Line> {
    parse(text, &YRC, false)
}

/// `[start,length]<offset,length,0>word…`, offsets counted from the line.
pub fn krc(text: &str) -> Vec<Line> {
    parse(text, &KRC, true)
}

fn parse(text: &str, tag: &Regex, from_line: bool) -> Vec<Line> {
    let mut out: Vec<Line> = Vec::new();
    for raw in text.lines().map(str::trim) {
        let Some(head) = HEAD.captures(raw) else { continue };
        let num = |s: &str| s.parse::<i64>().unwrap_or(0);
        let (start, length) = (num(&head[1]), num(&head[2]));
        let rest = &raw[head[0].len()..];
        let tags: Vec<_> = tag
            .captures_iter(rest)
            .map(|c| {
                let m = c.get(0).expect("whole match");
                (m.start(), m.end(), num(&c[1]) + if from_line { start } else { 0 }, num(&c[2]))
            })
            .collect();
        let words = pieces(tags.iter().enumerate().map(|(i, &(_, from, at, len))| {
            let to = tags.get(i + 1).map_or(rest.len(), |n| n.0);
            (at, at + len, rest[from..to].to_owned())
        }));
        let text = joined(&words);
        // They open with a "Title - Artist" card before anyone sings.
        let card = out.is_empty() && start < 1000 && text.contains(" - ");
        if !text.is_empty() && !is_credit(&text) && !card {
            out.push(Line { start_ms: Some(start), end_ms: Some(start + length), text, words, ..Default::default() });
        }
    }
    tidy(out)
}

/// A KRC file: "krc1", then zlib under a fixed XOR key.
pub fn decode_krc(base64: &str) -> Option<String> {
    const KEY: [u8; 16] = [64, 71, 97, 119, 94, 50, 116, 71, 81, 54, 49, 45, 206, 210, 110, 105];
    const MAX: u64 = 4 * 1024 * 1024;
    let bytes = base64::engine::general_purpose::STANDARD.decode(base64.trim()).ok()?;
    let body: Vec<u8> = bytes.strip_prefix(b"krc1")?.iter().zip(KEY.iter().cycle()).map(|(b, k)| b ^ k).collect();
    let mut text = String::new();
    flate2::read::ZlibDecoder::new(&body[..]).take(MAX).read_to_string(&mut text).ok()?;
    Some(text.replace('\u{feff}', ""))
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;
    use crate::parse::tests::words;

    #[test]
    fn yrc_times_are_absolute() {
        let l = yrc("{\"t\":0,\"c\":[]}\n[0,900](0,900,0)Song - Band\n[1000,900](1000,200,0)soft (1200,300,0)rain(1500,400,0)ing");
        assert_eq!(l.len(), 1);
        assert_eq!(words(&l[0]), [(1000, 1200, "soft "), (1200, 1500, "rain"), (1500, 1900, "ing")]);
        assert_eq!((l[0].end_ms, l[0].text.as_str()), (Some(1900), "soft raining"));
    }

    #[test]
    fn krc_offsets_count_from_the_line() {
        let l = krc("[ti:x]\n[5000,800]<0,300,0>青<300,500,0>空");
        assert_eq!(words(&l[0]), [(5000, 5300, "青"), (5300, 5800, "空")]);
    }

    #[test]
    fn krc_files_decode() {
        let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
        z.write_all("\u{feff}[0,1]<0,1,0>hi".as_bytes()).unwrap();
        const KEY: [u8; 16] = [64, 71, 97, 119, 94, 50, 116, 71, 81, 54, 49, 45, 206, 210, 110, 105];
        let mut file = b"krc1".to_vec();
        file.extend(z.finish().unwrap().iter().zip(KEY.iter().cycle()).map(|(b, k)| b ^ k));
        let b64 = base64::engine::general_purpose::STANDARD.encode(file);
        assert_eq!(decode_krc(&b64).as_deref(), Some("[0,1]<0,1,0>hi"));
    }
}
