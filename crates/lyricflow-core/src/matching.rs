//! Whether a source's hit is the song playing. Adapted from Prism's SongMatch.kt and
//! Editions (GPL-3.0), https://github.com/Yigder/Prism.

use std::collections::BTreeSet;
use std::sync::LazyLock;

use regex::Regex;
use serde::{Deserialize, Serialize};
use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::is_combining_mark;

use crate::model::Track;

const LENGTH_GAP_MS: u64 = 8000;
/// Closer than this, length alone vouches for a title in another script.
const BLIND_GAP_MS: u64 = 2000;

fn re(s: &str) -> Regex {
    Regex::new(s).expect("valid pattern")
}

static BRACKETED: LazyLock<Regex> = LazyLock::new(|| re(r"[(\[（【「『〔]([^)\]）】」』〕]*)[)\]）】」』〕]"));
static FEAT: LazyLock<Regex> = LazyLock::new(|| re(r"(?i)\s+(?:feat|ft|featuring|prod)\.?\s.*$"));
static DASH_TAIL: LazyLock<Regex> = LazyLock::new(|| re(r"\s+[-–—~|]\s+.*$"));
static ARTISTS: LazyLock<Regex> = LazyLock::new(|| re(r"(?i)\s*(?:,|&|、|/|;|\+|\bx\b|\band\b|\bfeat\b\.?|\bft\b\.?|\bwith\b)\s*"));
/// What video titles add that isn't the song's name.
static VIDEO_NOTE: LazyLock<Regex> = LazyLock::new(|| {
    re(
        r"(?i)\s*[(\[【][^)\]】]*\b(?:official|video|audio|lyrics?|visuali[sz]er|mv|m/v|hd|hq|4k|color coded|sub(?:title)?s?)\b[^)\]】]*[)\]】]|\s+(?:official\s+)?(?:music\s+|lyrics?\s+)(?:video|audio)\s*$|\s+\|\s.*$",
    )
});
static JAPANESE_TITLE: LazyLock<Regex> = LazyLock::new(|| re(r"^\s*([^「『]{1,60}?)\s*[「『]([^」』]+)[」』]"));
static CHANNEL: LazyLock<Regex> = LazyLock::new(|| re(r"(?i)\s*(?:-\s*topic|vevo|official(?:\s+channel)?)\s*$"));

/// Another performance: its words come at other times.
static OTHER_TAKE: LazyLock<Vec<(&str, Regex)>> =
    LazyLock::new(|| marks(&["live", "remix", "acoustic", "instrumental", "karaoke", "demo", "unplugged", "sped up", "slowed", "nightcore"]));
/// The same performance, cut differently. Sources often don't say so.
static OTHER_CUT: LazyLock<Vec<(&str, Regex)>> = LazyLock::new(|| marks(&["edit", "extended", "single version", "radio version", "short version", "long version", "club mix"]));

fn marks(words: &[&'static str]) -> Vec<(&'static str, Regex)> {
    words.iter().map(|w| (*w, re(&format!(r"\b{w}\b")))).collect()
}

/// For comparing: one case, no accents or punctuation, full-width letters as ASCII.
fn key(s: &str) -> String {
    s.nfkc().flat_map(char::to_lowercase).nfd().filter(|c| !is_combining_mark(*c) || ('\u{3099}'..='\u{309a}').contains(c)).nfc().filter(|c| c.is_alphanumeric()).collect()
}

fn bare(title: &str) -> String {
    let t = BRACKETED.replace_all(title, " ");
    let t = FEAT.replace(&t, "");
    DASH_TAIL.replace(&t, "").trim().to_owned()
}

/// The scripts a text uses, Latin aside.
fn scripts(s: &str) -> BTreeSet<u8> {
    s.nfkc()
        .filter_map(|c| match c as u32 {
            0x3041..=0x30FF => Some(1),
            0x3400..=0x9FFF | 0xF900..=0xFAFF | 0x20000..=0x3134F => Some(2),
            0x1100..=0x11FF | 0x3130..=0x318F | 0xAC00..=0xD7AF => Some(3),
            0x0370..=0x03FF => Some(4),
            0x0400..=0x052F => Some(5),
            0x0590..=0x05FF => Some(6),
            0x0600..=0x06FF | 0x0750..=0x077F => Some(7),
            0x0900..=0x0DFF => Some(8),
            0x0E00..=0x0EFF => Some(9),
            _ => None,
        })
        .collect()
}

#[derive(Clone, Copy, PartialEq)]
enum Verdict {
    Match(f32),
    Unsaid,
    OtherScript,
    Mismatch,
}

fn title_verdict(found: &str, wanted: &str) -> Verdict {
    let forms = |t: &str| -> Vec<String> { [key(t), key(&bare(t))].into_iter().filter(|k| !k.is_empty()).collect() };
    let (f, w) = (forms(found), forms(wanted));
    if f.is_empty() || w.is_empty() {
        return Verdict::Unsaid;
    }
    if f.iter().any(|a| w.contains(a)) {
        return Verdict::Match(1.0);
    }
    if scripts(&bare(found)) != scripts(&bare(wanted)) {
        return Verdict::OtherScript;
    }
    if f.iter().any(|a| w.iter().any(|b| close(a, b))) { Verdict::Match(0.8) } else { Verdict::Mismatch }
}

/// Nearly the same letters, or one is most of the other.
fn close(a: &str, b: &str) -> bool {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let (short, long) = if a.len() <= b.len() { (&a, &b) } else { (&b, &a) };
    let contains = short.len() >= 3 && long.windows(short.len()).any(|w| w == &short[..]);
    (contains && short.len() as f32 >= long.len() as f32 * 0.6) || (long.len() >= 5 && edits(&a, &b) as f32 <= long.len() as f32 * 0.2)
}

fn edits(a: &[char], b: &[char]) -> usize {
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.iter().enumerate() {
        let mut cur = vec![i + 1];
        for (j, y) in b.iter().enumerate() {
            cur.push((prev[j + 1] + 1).min(cur[j] + 1).min(prev[j] + usize::from(x != y)));
        }
        prev = cur;
    }
    prev[b.len()]
}

fn artist_verdict(found: &str, wanted: &str) -> Verdict {
    let names = |s: &str| -> Vec<(String, BTreeSet<u8>)> {
        let all = std::iter::once(s).chain(ARTISTS.split(s));
        all.map(|n| (key(n), scripts(n))).filter(|(k, _)| !k.is_empty()).collect()
    };
    let (theirs, ours) = (names(found), names(wanted));
    if theirs.is_empty() || ours.is_empty() {
        return Verdict::Unsaid;
    }
    let mut comparable = false;
    for (a, sa) in &theirs {
        for (b, sb) in &ours {
            let (short, long) = if a.len() <= b.len() { (a, b) } else { (b, a) };
            if a == b || (short.chars().count() >= 3 && long.contains(short.as_str())) {
                return Verdict::Match(1.0);
            }
            comparable |= sa == sb;
        }
    }
    if comparable { Verdict::Mismatch } else { Verdict::OtherScript }
}

/// Whether one title names a performance or cut the other doesn't.
fn other_version(found: &str, wanted: &str) -> bool {
    let notes = |t: &str| -> String {
        let t = t.to_lowercase();
        let tail = t.split_once(" - ").map_or("", |(_, tail)| tail);
        BRACKETED.captures_iter(&t).map(|c| c[1].to_owned()).chain([tail.to_owned()]).collect::<Vec<_>>().join(" ")
    };
    let (f, w) = (notes(found), notes(wanted));
    OTHER_TAKE.iter().any(|(_, m)| m.is_match(&f) != m.is_match(&w)) || OTHER_CUT.iter().any(|(_, m)| m.is_match(&f) && !m.is_match(&w))
}

/// How well a hit fits. The number orders hits of the same kind, best highest.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Fit {
    Full(f32),
    /// The right song at another length, in a browser: a video with an intro, say.
    LengthOff(f32),
    No,
}

/// Compares what a source says about its hit with the song. What it leaves out isn't held
/// against it.
pub fn fit(track: &Track, title: Option<&str>, artist: Option<&str>, duration_ms: Option<u64>) -> Fit {
    let title = title.unwrap_or_default();
    let t = title_verdict(title, &track.title);
    let a = artist_verdict(artist.unwrap_or_default(), &track.artist);
    if t == Verdict::Mismatch || a == Verdict::Mismatch || other_version(title, &track.title) {
        return Fit::No;
    }
    let known = |d: Option<u64>| d.filter(|d| *d > 0);
    let gap = known(duration_ms).zip(known(track.duration_ms)).map(|(x, y)| x.abs_diff(y));
    let part = |v: Verdict| match v {
        Verdict::Match(s) => s,
        _ => 0.4,
    };
    let score = part(t) + part(a) + gap.map_or(0.3, |g| 1.0 - g.min(LENGTH_GAP_MS) as f32 / LENGTH_GAP_MS as f32);
    if gap.is_some_and(|g| g > LENGTH_GAP_MS) {
        let sure = matches!((t, a), (Verdict::Match(_), Verdict::Match(_)));
        return if track.browser && sure { Fit::LengthOff(score) } else { Fit::No };
    }
    // A title that can't be compared needs the artist or the length to vouch for it.
    let vouched = t != Verdict::OtherScript || matches!(a, Verdict::Match(_)) || gap.is_some_and(|g| g <= BLIND_GAP_MS);
    if vouched { Fit::Full(score) } else { Fit::No }
}

/// The ways to ask for a song: cleaned up first, as the player gave it last.
pub fn queries(track: &Track) -> Vec<Track> {
    let mut out = Vec::new();
    let mut add = |title: &str, artist: &str| {
        let q = Track { title: title.trim().to_owned(), artist: artist.trim().to_owned(), ..track.clone() };
        if !q.title.is_empty() && !out.contains(&q) {
            out.push(q);
        }
    };
    if track.browser {
        let title = VIDEO_NOTE.replace_all(&track.title, "");
        let channel = CHANNEL.replace(&track.artist, "");
        if let Some(c) = JAPANESE_TITLE.captures(&title) {
            add(&c[2], &c[1]);
        } else if let Some((left, right)) = title.split_once(" - ").or_else(|| title.split_once(" – ")) {
            // "Song - Artist" when the channel is the one on the right.
            let swapped = !key(right).is_empty() && key(&channel) == key(right);
            if swapped { add(left, right) } else { add(right, left) }
        }
        add(&title, &channel);
    } else {
        add(&FEAT.replace(&track.title, ""), &track.artist);
    }
    add(&track.title, &track.artist);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song(title: &str, artist: &str, secs: u64) -> Track {
        Track { title: title.into(), artist: artist.into(), duration_ms: (secs > 0).then_some(secs * 1000), ..Default::default() }
    }

    fn video(title: &str, channel: &str, secs: u64) -> Track {
        Track { browser: true, ..song(title, channel, secs) }
    }

    fn fits(t: &Track, title: &str, artist: &str, secs: u64) -> Fit {
        fit(t, Some(title), Some(artist), Some(secs * 1000))
    }

    fn first(t: &Track) -> (String, String) {
        let q = queries(t).remove(0);
        (q.title, q.artist)
    }

    #[test]
    fn the_same_song_written_differently() {
        let s = song("Glass Harbor", "Nola Reyes", 200);
        for (t, a) in
            [("glass harbor", "NOLA REYES"), ("Glass Harbor (feat. Ike)", "Nola Reyes & Ike"), ("Glass Harbor - Remastered 2011", "Nóla Reyes"), ("Ｇlass Harbor", "Nola Reyes")]
        {
            assert!(matches!(fits(&s, t, a, 203), Fit::Full(_)), "{t} / {a}");
        }
    }

    #[test]
    fn another_song_artist_or_take_is_refused() {
        let s = song("Glass Harbor", "Nola Reyes", 200);
        assert_eq!(fits(&s, "Paper Lanterns", "Nola Reyes", 200), Fit::No);
        assert_eq!(fits(&s, "Glass Harbor", "Someone Else", 200), Fit::No);
        for t in ["Glass Harbor (Live)", "Glass Harbor - Night Remix", "Glass Harbor (Instrumental)", "Glass Harbor (Radio Edit)"] {
            assert_eq!(fits(&s, t, "Nola Reyes", 200), Fit::No, "{t}");
        }
        assert_eq!(fits(&song("Glass Harbor (Live)", "Nola Reyes", 200), "Glass Harbor", "Nola Reyes", 200), Fit::No);
        assert!(matches!(fits(&song("Live Forever", "Nola Reyes", 200), "Live Forever", "Nola Reyes", 200), Fit::Full(_)));
    }

    #[test]
    fn length_decides_by_player() {
        assert_eq!(fits(&song("Glass Harbor", "Nola Reyes", 200), "Glass Harbor", "Nola Reyes", 230), Fit::No);
        assert!(matches!(fits(&video("Glass Harbor", "Nola Reyes", 200), "Glass Harbor", "Nola Reyes", 230), Fit::LengthOff(_)));
        assert!(matches!(fits(&song("Glass Harbor", "Nola Reyes", 200), "Glass Harbor", "Nola Reyes", 208), Fit::Full(_)));
    }

    #[test]
    fn unknown_length_is_not_held_against_it() {
        assert!(matches!(fits(&song("Glass Harbor", "Nola Reyes", 0), "Glass Harbor", "Nola Reyes", 200), Fit::Full(_)));
        assert!(matches!(fit(&song("Glass Harbor", "Nola Reyes", 200), Some("Glass Harbor"), None, None), Fit::Full(_)));
    }

    #[test]
    fn another_script_needs_the_artist_or_the_length() {
        let s = song("Lemon", "米津玄師", 255);
        assert!(matches!(fits(&s, "Lemon", "Kenshi Yonezu", 256), Fit::Full(_)));
        let s = song("夜の港", "青木", 200);
        assert!(matches!(fits(&s, "Yoru no Minato", "青木", 205), Fit::Full(_)));
        assert!(matches!(fits(&s, "Yoru no Minato", "Aoki", 201), Fit::Full(_)));
        assert_eq!(fits(&s, "Yoru no Minato", "Aoki", 206), Fit::No);
    }

    #[test]
    fn closer_hits_score_higher() {
        let s = song("Glass Harbor", "Nola Reyes", 200);
        let (Fit::Full(near), Fit::Full(far)) = (fits(&s, "Glass Harbor", "Nola Reyes", 200), fits(&s, "Glass Harbor", "Nola Reyes", 207)) else { panic!() };
        assert!(near > far);
    }

    #[test]
    fn video_titles_are_taken_apart() {
        let pair = |t: &str, a: &str| (t.to_owned(), a.to_owned());
        assert_eq!(first(&video("Nola Reyes - Glass Harbor (Official Video)", "NolaReyesVEVO", 200)), pair("Glass Harbor", "Nola Reyes"));
        assert_eq!(first(&video("Nola Reyes - Glass Harbor [Official Music Video] | 4K", "x", 200)), pair("Glass Harbor", "Nola Reyes"));
        assert_eq!(first(&video("Glass Harbor - Nola Reyes", "Nola Reyes - Topic", 200)), pair("Glass Harbor", "Nola Reyes"));
        assert_eq!(first(&video("Glass Harbor", "Nola Reyes - Topic", 200)), pair("Glass Harbor", "Nola Reyes"));
        assert_eq!(first(&video("青木「夜の港」Official Music Video", "Aoki Channel", 200)), pair("夜の港", "青木"));
        assert_eq!(queries(&video("Nola Reyes - Glass Harbor (Official Video)", "x", 200)).last().unwrap().title, "Nola Reyes - Glass Harbor (Official Video)");
    }

    #[test]
    fn music_app_titles_are_left_alone() {
        assert_eq!(first(&song("Glass Harbor - Live", "Nola Reyes", 200)).0, "Glass Harbor - Live");
        assert_eq!(first(&song("Glass Harbor feat. Ike", "Nola Reyes", 200)).0, "Glass Harbor");
    }
}
