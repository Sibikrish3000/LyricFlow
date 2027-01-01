use async_trait::async_trait;
use reqwest::Client;
use serde_json::Value;

use super::{Found, LyricSource, get_json, secs, whole_secs};
use crate::matching::fit;
use crate::model::Track;
use crate::parse;

/// Lyrics people submit to Better Lyrics.
pub struct Unison;

#[async_trait]
impl LyricSource for Unison {
    fn name(&self) -> &str {
        "Unison"
    }

    async fn fetch(&self, http: &Client, track: &Track) -> anyhow::Result<Vec<Found>> {
        let secs = whole_secs(track);
        let mut query = vec![("song", track.title.as_str()), ("artist", track.artist.as_str())];
        query.extend(track.album.as_deref().map(|a| ("album", a)));
        query.extend(secs.as_deref().map(|s| ("duration", s)));
        let v = get_json(http, "https://unison.boidu.dev/lyrics", &query).await?;
        Ok(read(self.name(), &v["data"], track).into_iter().collect())
    }
}

fn read(name: &str, data: &Value, track: &Track) -> Option<Found> {
    let length = secs(&data["duration"]);
    let fit = fit(track, data["song"].as_str(), data["artist"].as_str(), length);
    Found::new(name, parse::auto(data["lyrics"].as_str()?), fit, length.is_some())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sources::tests::song;

    #[test]
    fn reads_any_format_and_refuses_another_song() {
        let data = |song: &str| serde_json::json!({"song": song, "artist": "Nola Reyes", "lyrics": "[00:01.00]boats"});
        assert_eq!(read("x", &data("Glass Harbor"), &song()).unwrap().lyrics.lines[0].text, "boats");
        assert!(read("x", &data("Paper Lanterns"), &song()).is_none());
        assert!(read("x", &Value::Null, &song()).is_none());
    }
}
