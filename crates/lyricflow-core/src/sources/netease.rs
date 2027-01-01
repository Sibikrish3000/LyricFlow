use async_trait::async_trait;
use reqwest::Client;
use serde_json::Value;

use super::{Found, LyricSource, get_json, rank};
use crate::matching::{Fit, fit};
use crate::model::{Line, Timing, Track};
use crate::parse;

pub struct NetEase;

#[async_trait]
impl LyricSource for NetEase {
    fn name(&self) -> &str {
        "NetEase"
    }

    async fn fetch(&self, http: &Client, track: &Track) -> anyhow::Result<Vec<Found>> {
        let words = format!("{} {}", track.title, track.artist);
        let hits = get_json(http, "https://music.163.com/api/search/get", &[("s", &words), ("type", "1"), ("limit", "10")]).await?;
        let mut found = Vec::new();
        // One release may have words timed where another has lines, or nothing.
        for (id, fit) in pick(&hits, track).into_iter().take(3) {
            let v = get_json(http, "https://music.163.com/api/song/lyric/v1", &[("id", &id), ("lv", "-1"), ("rv", "-1"), ("yv", "-1")]).await?;
            found.extend(Found::new(self.name(), read(&v), fit, true));
            if found.last().is_some_and(|f| f.lyrics.timing() == Timing::Word) {
                break;
            }
        }
        Ok(rank(found, &[], track).into_iter().take(1).collect())
    }
}

/// Hits that are the song, best first.
fn pick(hits: &Value, track: &Track) -> Vec<(String, Fit)> {
    let score = |f: &Fit| match f {
        Fit::Full(s) => s + 10.0,
        Fit::LengthOff(s) => *s,
        Fit::No => 0.0,
    };
    let songs = hits["result"]["songs"].as_array().into_iter().flatten();
    let mut fits: Vec<(String, Fit)> = songs
        .filter_map(|s| {
            let artists: Vec<&str> = s["artists"].as_array().into_iter().flatten().filter_map(|a| a["name"].as_str()).collect();
            let f = fit(track, s["name"].as_str(), Some(&artists.join(", ")), s["duration"].as_u64());
            (f != Fit::No).then_some((s["id"].as_u64()?.to_string(), f))
        })
        .collect();
    fits.sort_by(|a, b| score(&b.1).total_cmp(&score(&a.1)));
    fits
}

fn read(v: &Value) -> Vec<Line> {
    let text = |k: &str| v[k]["lyric"].as_str().unwrap_or_default();
    let mut lines = parse::yrc(text("yrc"));
    if lines.is_empty() {
        lines = parse::lrc(text("lrc"));
    }
    if lines.len() == 1 && lines[0].text.contains("纯音乐") {
        return Vec::new();
    }
    // Its rōmaji is LRC of its own, line by line at nearly the same times.
    let roman = parse::lrc(text("romalrc"));
    for l in &mut lines {
        let near = |r: &&Line| r.start_ms.zip(l.start_ms).map_or(i64::MAX, |(a, b)| (a - b).abs());
        l.romanized = roman.iter().min_by_key(near).filter(|r| near(r) <= 400).map(|r| r.text.clone());
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sources::tests::song;

    #[test]
    fn picks_matching_songs_closest_first() {
        let s = |id: u64, name: &str, ms: u64| serde_json::json!({"id": id, "name": name, "duration": ms, "artists": [{"name": "Nola Reyes"}]});
        let hits = serde_json::json!({"result": {"songs": [s(1, "Glass Harbor", 206_000), s(2, "Glass Harbor (Live)", 200_000), s(3, "Glass Harbor", 200_000)]}});
        assert_eq!(pick(&hits, &song()).iter().map(|p| p.0.as_str()).collect::<Vec<_>>(), ["3", "1"]);
        assert!(pick(&Value::Null, &song()).is_empty());
    }

    #[test]
    fn romaji_goes_to_its_line() {
        let v = serde_json::json!({"lrc": {"lyric": "[00:01.00]青い\n[00:09.00]空"}, "romalrc": {"lyric": "[00:01.20]aoi"}});
        let l = read(&v);
        assert_eq!((l[0].romanized.as_deref(), l[1].romanized.as_deref()), (Some("aoi"), None));
    }
}
