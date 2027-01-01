use async_trait::async_trait;
use base64::Engine as _;
use reqwest::Client;
use serde_json::Value;

use super::{Found, LyricSource, get_json};
use crate::matching::{Fit, fit};
use crate::model::Track;
use crate::parse;

pub struct KuGou;

#[async_trait]
impl LyricSource for KuGou {
    fn name(&self) -> &str {
        "KuGou"
    }

    async fn fetch(&self, http: &Client, track: &Track) -> anyhow::Result<Vec<Found>> {
        let common = [("ver", "1"), ("client", "pc")];
        let keyword = format!("{} - {}", track.artist, track.title);
        let length = track.duration_ms.unwrap_or(0).to_string();
        let query = [&common[..], &[("man", "yes"), ("keyword", &keyword), ("duration", &length)]].concat();
        let hits = get_json(http, "https://lyrics.kugou.com/search", &query).await?;
        let Some((id, key, fit)) = pick(&hits, track) else { return Ok(vec![]) };
        let get = async |format: &str| {
            let query = [&common[..], &[("fmt", format), ("charset", "utf8"), ("id", &id), ("accesskey", &key)]].concat();
            let v = get_json(http, "https://lyrics.kugou.com/download", &query).await?;
            anyhow::Ok(v["content"].as_str().unwrap_or_default().to_owned())
        };
        let mut lines = parse::decode_krc(&get("krc").await?).map(|t| parse::krc(&t)).unwrap_or_default();
        if lines.is_empty() {
            let text = base64::engine::general_purpose::STANDARD.decode(get("lrc").await?.trim()).unwrap_or_default();
            lines = parse::lrc(&String::from_utf8_lossy(&text));
        }
        // An instrumental is one line that says so.
        if lines.len() == 1 && lines[0].text.contains("纯音乐") {
            lines.clear();
        }
        Ok(Found::new(self.name(), lines, fit, true).into_iter().collect())
    }
}

/// The candidate that is the song: its lyric id, its key, and how well it fits.
fn pick(hits: &Value, track: &Track) -> Option<(String, String, Fit)> {
    let text = |v: &Value| v.as_str().map(str::to_owned).or_else(|| v.as_u64().map(|n| n.to_string()));
    let fits = hits["candidates"].as_array()?.iter().filter_map(|c| {
        let length = c["duration"].as_u64();
        let f = fit(track, c["song"].as_str(), c["singer"].as_str(), length);
        let score = match f {
            Fit::Full(s) => (true, s),
            Fit::LengthOff(s) => (false, s),
            Fit::No => return None,
        };
        Some((score, (text(&c["id"])?, text(&c["accesskey"])?, f)))
    });
    fits.max_by(|a, b| a.0.partial_cmp(&b.0).expect("scores are numbers")).map(|(_, hit)| hit)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sources::tests::song;

    #[test]
    fn picks_the_song_by_name_not_only_length() {
        let c = |id: &str, song: &str, ms: u64| serde_json::json!({"id": id, "accesskey": "k", "song": song, "singer": "Nola Reyes", "duration": ms});
        let hits = serde_json::json!({"candidates": [c("1", "Paper Lanterns", 200_000), c("2", "Glass Harbor", 206_000), c("3", "Glass Harbor", 200_500)]});
        assert_eq!(pick(&hits, &song()).unwrap().0, "3");
        assert!(pick(&serde_json::json!({"candidates": []}), &song()).is_none());
    }
}
