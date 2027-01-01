//! Where lyrics come from. Which services there are and how to ask them is adapted from
//! Prism's LyricsRepository (GPL-3.0), https://github.com/Yigder/Prism.

mod bini;
mod kugou;
mod lrclib;
mod lyricsplus;
mod netease;
mod unison;

use std::sync::Arc;
use std::time::Duration;

use anyhow::bail;
use async_trait::async_trait;
use reqwest::{Client, StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::matching::{self, Fit};
use crate::model::{Line, Lyrics, Track, clean};

/// A service that has lyrics.
#[async_trait]
pub trait LyricSource: Send + Sync + 'static {
    /// Shown to people, and how settings refer to it.
    fn name(&self) -> &str;

    /// Lyrics for `track`; none is an empty list. An error means it couldn't be asked, so
    /// it will be asked again.
    async fn fetch(&self, http: &Client, track: &Track) -> anyhow::Result<Vec<Found>>;
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Found {
    pub lyrics: Lyrics,
    /// See [`crate::matching::fit`].
    pub fit: Fit,
    /// Whether the source said how long its song is. A video's timing is only trusted
    /// when some source did, and it agrees.
    pub length_known: bool,
}

impl Found {
    /// `None` when there is nothing to show or it is another song.
    pub fn new(source: &str, mut lines: Vec<Line>, fit: Fit, length_known: bool) -> Option<Self> {
        for l in &mut lines {
            clean(&mut l.text);
            l.words.iter_mut().chain(&mut l.background).for_each(|w| clean(&mut w.text));
            l.romanized.iter_mut().chain(&mut l.translated).for_each(clean);
        }
        (!lines.is_empty() && fit != Fit::No).then(|| Self { lyrics: Lyrics { source: source.into(), lines }, fit, length_known })
    }
}

/// The built-in sources, in the order they are preferred when equally good.
pub fn defaults() -> Vec<Arc<dyn LyricSource>> {
    vec![Arc::new(lyricsplus::LyricsPlus), Arc::new(bini::Bini), Arc::new(unison::Unison), Arc::new(lrclib::Lrclib), Arc::new(kugou::KuGou), Arc::new(netease::NetEase)]
}

/// Best first: the song playing over another cut of it, then word over line over plain,
/// then the closer match, then the user's order.
pub fn rank(mut found: Vec<Found>, order: &[String], track: &Track) -> Vec<Found> {
    let confirmed = !track.browser || track.duration_ms.is_none() || found.iter().any(|f| f.length_known && matches!(f.fit, Fit::Full(_)));
    for f in &mut found {
        if let (Fit::Full(s), false, false) = (f.fit, f.length_known, confirmed) {
            f.fit = Fit::LengthOff(s);
        }
    }
    let place = |f: &Found| order.iter().position(|o| *o == f.lyrics.source).unwrap_or(order.len());
    let key = |f: &Found| match f.fit {
        Fit::Full(s) => (2, s),
        Fit::LengthOff(s) => (1, s),
        Fit::No => (0, 0.0),
    };
    found.sort_by(|a, b| {
        let ((ka, sa), (kb, sb)) = (key(a), key(b));
        kb.cmp(&ka)
            .then(b.lyrics.timing().cmp(&a.lyrics.timing()))
            // Tenths: a second's difference in length shouldn't outweigh the user's order.
            .then(((sb * 10.0).round() as i32).cmp(&((sa * 10.0).round() as i32)))
            .then(place(a).cmp(&place(b)))
    });
    found
}

/// The HTTP client sources are given.
pub fn client() -> Client {
    Client::builder().user_agent(concat!("lyricflow/", env!("CARGO_PKG_VERSION"))).connect_timeout(Duration::from_secs(5)).build().expect("the system's TLS works")
}

/// Asks one source for each spelling of the song in turn, until it has something.
pub(crate) async fn ask(source: &dyn LyricSource, http: &Client, queries: &[Track]) -> anyhow::Result<Vec<Found>> {
    let all = async {
        let mut trouble = None;
        for q in queries {
            match source.fetch(http, q).await {
                Ok(f) if !f.is_empty() => return Ok(f),
                Ok(_) => {}
                Err(e) => trouble = Some(e),
            }
        }
        trouble.map_or(Ok(vec![]), Err)
    };
    let r = tokio::time::timeout(ALL_TIMEOUT, all).await.unwrap_or_else(|_| Err(anyhow::anyhow!("took too long")));
    r.inspect_err(|e| log::info!("{}: {e:#}", source.name()))
}

/// Asks the built-in sources once, without an [`Engine`](crate::Engine). Best first. An error
/// means none of them could be reached.
pub async fn find(track: &Track) -> anyhow::Result<Vec<Found>> {
    let (http, sources, queries) = (client(), defaults(), matching::queries(track));
    let answers = futures_util::future::join_all(sources.iter().map(|s| ask(s.as_ref(), &http, &queries))).await;
    if answers.iter().all(Result::is_err) {
        bail!("no lyric source could be reached");
    }
    let order: Vec<String> = sources.iter().map(|s| s.name().to_owned()).collect();
    Ok(rank(answers.into_iter().flatten().flatten().collect(), &order, track))
}

/// For one request.
const TIMEOUT: Duration = Duration::from_secs(8);
/// A source that takes longer, all its requests together, is given up on.
const ALL_TIMEOUT: Duration = Duration::from_secs(25);
const MAX_BYTES: usize = 8 * 1024 * 1024;

/// Whether an answer has something in it. Being turned away or a broken server isn't "no".
fn has_answer(status: StatusCode) -> anyhow::Result<bool> {
    if status.is_server_error() || matches!(status.as_u16(), 401 | 403 | 408 | 429) {
        bail!("answered {status}");
    }
    Ok(status.is_success())
}

async fn get_text(http: &Client, url: &str, query: &[(&str, &str)]) -> anyhow::Result<Option<String>> {
    let mut resp = http.get(url).query(query).timeout(TIMEOUT).send().await?;
    if !has_answer(resp.status())? {
        return Ok(None);
    }
    let mut body = Vec::new();
    while let Some(chunk) = resp.chunk().await? {
        if body.len() + chunk.len() > MAX_BYTES {
            bail!("answer too large");
        }
        body.extend_from_slice(&chunk);
    }
    Ok(Some(String::from_utf8_lossy(&body).into_owned()))
}

async fn get_json(http: &Client, url: &str, query: &[(&str, &str)]) -> anyhow::Result<Value> {
    match get_text(http, url, query).await? {
        Some(t) => Ok(serde_json::from_str(&t)?),
        None => Ok(Value::Null),
    }
}

/// Seconds, as a number or a string, in milliseconds.
fn secs(v: &Value) -> Option<u64> {
    v.as_f64().or_else(|| v.as_str()?.parse().ok()).filter(|s| *s > 0.0).map(|s| (s * 1000.0) as u64)
}

fn whole_secs(track: &Track) -> Option<String> {
    track.duration_ms.map(|d| ((d + 500) / 1000).to_string())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::parse;

    pub fn song() -> Track {
        Track { title: "Glass Harbor".into(), artist: "Nola Reyes".into(), duration_ms: Some(200_000), ..Default::default() }
    }

    fn found(source: &str, text: &str, fit: Fit, length_known: bool) -> Found {
        Found::new(source, parse::auto(text), fit, length_known).unwrap()
    }

    fn order(found: Vec<Found>, track: &Track) -> Vec<String> {
        rank(found, &["b".into(), "a".into()], track).into_iter().map(|f| f.lyrics.source).collect()
    }

    const WORD: &str = "[00:01.00]<00:01.00>one <00:01.30>two<00:02.00>";
    const LINE: &str = "[00:01.00]one two";

    #[test]
    fn ranking() {
        let s = song();
        let all = vec![
            found("plain", "one two", Fit::Full(2.9), true),
            found("off", WORD, Fit::LengthOff(2.9), true),
            found("line", LINE, Fit::Full(2.9), true),
            found("a", WORD, Fit::Full(2.51), true),
            found("b", WORD, Fit::Full(2.5), true),
            found("close", WORD, Fit::Full(2.9), true),
        ];
        assert_eq!(order(all, &s), ["close", "b", "a", "line", "plain", "off"]);
    }

    #[test]
    fn a_video_needs_its_length_confirmed() {
        let video = Track { browser: true, ..song() };
        let blind = found("a", WORD, Fit::Full(2.0), false);
        assert!(matches!(rank(vec![blind.clone()], &[], &video)[0].fit, Fit::LengthOff(_)));
        assert!(matches!(rank(vec![blind.clone()], &[], &song())[0].fit, Fit::Full(_)));
        let both = rank(vec![blind, found("b", LINE, Fit::Full(2.0), true)], &[], &video);
        assert_eq!((both[0].lyrics.source.as_str(), matches!(both[0].fit, Fit::Full(_))), ("a", true));
    }

    #[test]
    fn lyrics_cannot_command_a_terminal() {
        let l = vec![Line { text: "a\u{1b}[2Jb\u{7}".into(), ..Default::default() }];
        assert_eq!(Found::new("a", l, Fit::Full(3.0), true).unwrap().lyrics.lines[0].text, "a[2Jb");
    }

    #[test]
    fn being_turned_away_is_not_a_no() {
        let s = |c| has_answer(StatusCode::from_u16(c).unwrap());
        assert!(s(200).unwrap() && !s(404).unwrap());
        for c in [403, 429, 500, 503] {
            assert!(s(c).is_err());
        }
    }

    /// Asks the real services. Run with `cargo test live -- --ignored --nocapture`.
    #[tokio::test]
    #[ignore = "asks real services"]
    async fn live() {
        let http = crate::sources::client();
        let track = Track { title: "Lemon".into(), artist: "Kenshi Yonezu".into(), duration_ms: Some(256_000), ..Default::default() };
        let asked = defaults().into_iter().map(|s| {
            let (http, track) = (&http, &track);
            async move { (s.name().to_owned(), s.fetch(http, track).await) }
        });
        for (name, r) in futures_util::future::join_all(asked).await {
            match r {
                Ok(f) => println!("{name}: {:?}", f.iter().map(|f| (f.lyrics.timing(), f.lyrics.lines.len(), f.fit)).collect::<Vec<_>>()),
                Err(e) => println!("{name}: {e:#}"),
            }
        }
    }
}
