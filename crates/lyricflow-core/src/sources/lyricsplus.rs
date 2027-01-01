use anyhow::anyhow;
use async_trait::async_trait;
use reqwest::Client;
use serde_json::Value;

use super::{Found, LyricSource, get_text, whole_secs};
use crate::matching::fit;
use crate::model::Track;
use crate::parse;

/// Run by volunteers; the next is asked when one can't be reached.
const MIRRORS: [&str; 3] = ["https://lyricsplus.binimum.org", "https://lyricsplus.atomix.one", "https://lyricsplus.prjktla.workers.dev"];

pub struct LyricsPlus;

#[async_trait]
impl LyricSource for LyricsPlus {
    fn name(&self) -> &str {
        "LyricsPlus"
    }

    async fn fetch(&self, http: &Client, track: &Track) -> anyhow::Result<Vec<Found>> {
        let secs = whole_secs(track);
        let mut query = vec![("title", track.title.as_str()), ("artist", track.artist.as_str())];
        query.extend(secs.as_deref().map(|s| ("duration", s)));
        query.extend(track.album.as_deref().map(|a| ("album", a)));
        let mut trouble = anyhow!("no mirrors");
        for mirror in MIRRORS {
            match get_text(http, &format!("{mirror}/v2/lyrics/get"), &query).await {
                Ok(body) => return Ok(body.and_then(|b| read(self.name(), &b, track)).into_iter().collect()),
                Err(e) => trouble = e,
            }
        }
        Err(trouble)
    }
}

fn read(name: &str, body: &str, track: &Track) -> Option<Found> {
    let v: Value = serde_json::from_str(body).ok()?;
    let meta = &v["metadata"];
    // Its "totalDuration" is the lyrics' own, not the song's.
    let fit = fit(track, meta["title"].as_str(), meta["artist"].as_str(), None);
    Found::new(name, parse::lyricsplus(body), fit, false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sources::tests::song;

    #[test]
    fn reads_the_song_and_refuses_another() {
        let body = |title: &str| format!(r#"{{"type":"Line","metadata":{{"title":"{title}","artist":"Nola Reyes"}},"lyrics":[{{"time":5,"duration":10,"text":"boats"}}]}}"#);
        let f = read("x", &body("Glass Harbor"), &song()).unwrap();
        assert_eq!((f.lyrics.lines.len(), f.length_known), (1, false));
        assert!(read("x", &body("Paper Lanterns"), &song()).is_none());
        assert!(read("x", "<html>", &song()).is_none());
    }
}
