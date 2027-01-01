use async_trait::async_trait;
use reqwest::Client;
use serde_json::Value;

use super::{Found, LyricSource, get_json, get_text, secs};
use crate::matching::{Fit, fit};
use crate::model::Track;
use crate::parse;

/// BiniLyrics, a catalogue of Apple-style TTML.
pub struct Bini;

#[async_trait]
impl LyricSource for Bini {
    fn name(&self) -> &str {
        "BiniLyrics"
    }

    async fn fetch(&self, http: &Client, track: &Track) -> anyhow::Result<Vec<Found>> {
        // Not asked by length: it is strict about it, and players are often a second off.
        let hits = get_json(http, "https://lyrics-api.binimum.org/", &[("track", &track.title), ("artist", &track.artist)]).await?;
        let Some((url, fit, known)) = pick(&hits, track) else { return Ok(vec![]) };
        let text = get_text(http, &url, &[]).await?.unwrap_or_default();
        Ok(Found::new(self.name(), parse::ttml(&text), fit, known).into_iter().collect())
    }
}

/// The hit that is the song: word-timed first, then the best fit.
fn pick(hits: &Value, track: &Track) -> Option<(String, Fit, bool)> {
    let rank = |h: &Value| match h["timing_type"].as_str() {
        Some("word") => 2,
        Some("line") => 1,
        _ => 0,
    };
    let fits = hits["results"].as_array()?.iter().filter_map(|h| {
        let length = secs(&h["duration"]);
        let f = fit(track, h["track_name"].as_str(), h["artist_name"].as_str(), length);
        let (full, score) = match f {
            Fit::Full(s) => (true, s),
            Fit::LengthOff(s) => (false, s),
            Fit::No => return None,
        };
        let url = h["lyricsUrl"].as_str().filter(|u| u.starts_with("https://"))?;
        Some(((full, rank(h), score), url.to_owned(), f, length.is_some()))
    });
    fits.max_by(|a, b| a.0.partial_cmp(&b.0).expect("scores are numbers")).map(|(_, url, f, known)| (url, f, known))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sources::tests::song;

    #[test]
    fn picks_the_songs_word_timed_edition() {
        let hit = |id: &str, title: &str, d: u32, t: &str| serde_json::json!({"track_name": title, "artist_name": "Nola Reyes", "duration": d, "timing_type": t, "lyricsUrl": format!("https://x/{id}")});
        let hits = serde_json::json!({"results": [hit("other", "Paper Lanterns", 200, "word"), hit("line", "Glass Harbor", 200, "line"), hit("word", "Glass Harbor", 202, "word"), hit("long", "Glass Harbor", 290, "word")]});
        assert_eq!(pick(&hits, &song()).unwrap().0, "https://x/word");
        assert!(pick(&serde_json::json!({"results": []}), &song()).is_none());
        assert!(pick(&Value::Null, &song()).is_none());
    }
}
