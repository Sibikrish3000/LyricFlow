use async_trait::async_trait;
use reqwest::Client;
use serde_json::Value;

use super::{Found, LyricSource, get_json, rank, secs};
use crate::matching::fit;
use crate::model::Track;
use crate::parse;

pub struct Lrclib;

#[async_trait]
impl LyricSource for Lrclib {
    fn name(&self) -> &str {
        "LRCLIB"
    }

    async fn fetch(&self, http: &Client, track: &Track) -> anyhow::Result<Vec<Found>> {
        let hits = get_json(http, "https://lrclib.net/api/search", &[("track_name", &track.title), ("artist_name", &track.artist)]).await?;
        Ok(read(self.name(), &hits, track).into_iter().collect())
    }
}

/// The best of the hits that are the song. Many people file the same one.
fn read(name: &str, hits: &Value, track: &Track) -> Option<Found> {
    let found = hits.as_array()?.iter().filter_map(|h| {
        let length = secs(&h["duration"]);
        let fit = fit(track, h["trackName"].as_str(), h["artistName"].as_str(), length);
        let text = |k: &str| h[k].as_str().unwrap_or_default();
        let lines = [parse::lyricsfile(text("lyricsfile")), parse::lrc(text("syncedLyrics")), parse::plain(text("plainLyrics"))].into_iter().find(|l| !l.is_empty())?;
        Found::new(name, lines, fit, length.is_some())
    });
    rank(found.collect(), &[], track).into_iter().next()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Timing;
    use crate::sources::tests::song;

    #[test]
    fn takes_the_best_timed_hit_of_the_song() {
        let hit = |title: &str, d: f64, synced: Option<&str>| serde_json::json!({"trackName": title, "artistName": "Nola Reyes", "duration": d, "plainLyrics": "boats", "syncedLyrics": synced});
        let hits = serde_json::json!([hit("Paper Lanterns", 200.0, Some("[00:01.00]no")), hit("Glass Harbor", 200.0, None), hit("Glass Harbor", 203.5, Some("[00:01.00]boats"))]);
        let f = read("x", &hits, &song()).unwrap();
        assert_eq!((f.lyrics.timing(), f.lyrics.lines[0].text.as_str()), (Timing::Line, "boats"));
        assert!(read("x", &serde_json::json!([]), &song()).is_none());
    }
}
