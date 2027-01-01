//! Romanization and translation. The services and how their answers are read are adapted
//! from aeri's translate.rs (GPL-3.0-only), https://github.com/grapedjuice/aeri.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, ensure};
use async_trait::async_trait;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::model::{Line, Lyrics, clean};
use crate::{japanese, romanize};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Extra {
    pub romanized: Option<String>,
    pub translated: Option<String>,
}

/// A service that translates lyrics, and may romanize them.
#[async_trait]
pub trait Translator: Send + Sync + 'static {
    fn name(&self) -> &str;

    /// One [`Extra`] per line, in order. What it can't do it leaves out.
    async fn translate(&self, http: &Client, lines: &[String], to: &str) -> anyhow::Result<Vec<Extra>>;
}

pub fn defaults() -> Vec<Arc<dyn Translator>> {
    vec![Arc::new(Unison), Arc::new(Google)]
}

/// What the user wants under each line.
#[derive(Clone, Debug, PartialEq)]
pub struct Want {
    pub romanize: bool,
    pub translate: bool,
    /// Whether lyrics may be sent to a service.
    pub online: bool,
    pub to: String,
}

pub(crate) struct Filled {
    pub extras: Vec<Extra>,
    /// Whether everything that was asked for could be asked.
    pub complete: bool,
}

pub(crate) async fn fill(http: &Client, data_dir: &Path, translators: &[Arc<dyn Translator>], lines: &[Line], want: &Want) -> Filled {
    // Choruses repeat: each distinct line once.
    let mut texts: Vec<String> = Vec::new();
    for l in lines {
        if !texts.contains(&l.text) {
            texts.push(l.text.clone());
        }
    }
    let mut done = vec![Extra::default(); texts.len()];
    let mut complete = true;
    let has_own = |text: &str| lines.iter().any(|l| l.text == text && l.romanized.is_some());

    let ja = japanese::japanese_lines(None, &texts.iter().map(String::as_str).collect::<Vec<_>>());
    if want.romanize {
        // Even when the lyrics came with some: sources run Japanese words together.
        if ja.contains(&true) {
            match japanese::reader(http, data_dir, true).await {
                Some(r) => {
                    for (i, d) in done.iter_mut().enumerate().filter(|(i, _)| ja[*i]) {
                        d.romanized = r.romanize(&texts[i]);
                    }
                }
                None => complete = false,
            }
        }
        // Korean, Cyrillic and Greek are read here too. What the lyrics brought still wins.
        for (i, d) in done.iter_mut().enumerate().filter(|(i, _)| !ja[*i] && !has_own(&texts[*i])) {
            d.romanized = romanize::romanize(&texts[i]);
        }
    }

    if want.online {
        for t in translators {
            // What a service left while translating the rest is in the language already.
            let translate = want.translate && done.iter().all(|d| d.translated.is_none());
            let missing = |i: usize, d: &Extra| translate || (want.romanize && d.romanized.is_none() && non_latin(&texts[i]) && !has_own(&texts[i]));
            let ask: Vec<usize> = (0..texts.len()).filter(|&i| missing(i, &done[i])).collect();
            if ask.is_empty() {
                complete = true;
                break;
            }
            let asked: Vec<String> = ask.iter().map(|&i| texts[i].clone()).collect();
            match t.translate(http, &asked, &want.to).await {
                Ok(got) if got.len() == asked.len() => {
                    for (&i, e) in ask.iter().zip(got) {
                        done[i].romanized = done[i].romanized.take().or(e.romanized);
                        done[i].translated = done[i].translated.take().or(e.translated);
                    }
                    complete = true;
                }
                Ok(got) => {
                    log::warn!("{}: {} lines for {}", t.name(), got.len(), asked.len());
                    complete = false;
                }
                Err(e) => {
                    log::warn!("{}: {e:#}", t.name());
                    complete = false;
                }
            }
        }
    }

    let extras = lines
        .iter()
        .map(|l| {
            let i = texts.iter().position(|t| *t == l.text).expect("every line's text is there");
            let d = &done[i];
            Extra {
                romanized: d.romanized.clone().filter(|s| want.romanize && differs(s, &l.text) && (ja[i] || l.romanized.is_none())),
                translated: d.translated.clone().filter(|s| want.translate && differs(s, &l.text)),
            }
        })
        .collect();
    Filled { extras, complete }
}

fn differs(s: &str, text: &str) -> bool {
    !s.trim().is_empty() && !s.trim().eq_ignore_ascii_case(text.trim())
}

/// Puts `extras` under their lines. Lines without keep what came with the lyrics.
pub(crate) fn apply(lines: &mut [Line], extras: &[Extra], romanize: bool, translate: bool) {
    for (i, l) in lines.iter_mut().enumerate() {
        let mut extra = extras.get(i).cloned().unwrap_or_default();
        extra.romanized.iter_mut().chain(&mut extra.translated).for_each(clean);
        l.romanized = extra.romanized.or(l.romanized.take()).filter(|s| romanize && differs(s, &l.text));
        l.translated = l.translated.take().or(extra.translated).filter(|_| translate);
    }
}

/// Romanizes and translates lyrics once, without an [`Engine`](crate::Engine). Returns whether
/// everything wanted could be asked for.
pub async fn annotate(lyrics: &mut Lyrics, want: &Want) -> anyhow::Result<bool> {
    let filled = fill(&crate::sources::client(), crate::dirs()?.data_dir(), &defaults(), &lyrics.lines, want).await;
    apply(&mut lyrics.lines, &filled.extras, want.romanize, want.translate);
    Ok(filled.complete)
}

/// Whether a line has letters outside the Latin script.
pub(crate) fn non_latin(s: &str) -> bool {
    s.chars().any(|c| c.is_alphabetic() && !matches!(c as u32, 0..=0x024F | 0x1E00..=0x1EFF | 0x2C60..=0x2C7F | 0xA720..=0xA7FF | 0xFF21..=0xFF5A))
}

fn text(v: &Value) -> Option<String> {
    v.as_str().map(|s| s.trim().to_owned()).filter(|s| !s.is_empty())
}

const TIMEOUT: Duration = Duration::from_secs(15);

/// Better Lyrics' translation service.
struct Unison;

#[async_trait]
impl Translator for Unison {
    fn name(&self) -> &str {
        "Unison"
    }

    async fn translate(&self, http: &Client, lines: &[String], to: &str) -> anyhow::Result<Vec<Extra>> {
        let asked = http.post("https://unison.betterlyrics.org/translate").json(&json!({ "lines": lines, "to": to })).timeout(TIMEOUT);
        read_unison(&asked.send().await?.error_for_status()?.json().await?)
    }
}

fn read_unison(v: &Value) -> anyhow::Result<Vec<Extra>> {
    let rows = v["lines"].as_array().context("no lines in the answer")?;
    Ok(rows.iter().map(|r| Extra { romanized: text(&r["romanization"]), translated: text(&r["translation"]).filter(|_| r["needsTranslation"] != false) }).collect())
}

/// Google Translate's keyless address, which turns people away when it is busy.
struct Google;

/// The same service twice. When the first turns people away, the second often doesn't.
const GOOGLE: [(&str, &str); 2] = [("https://translate.googleapis.com/translate_a/single", "gtx"), ("https://clients5.google.com/translate_a/single", "dict-chrome-ex")];

/// `parts`: `t` for the translation, `rm` for the romanization.
async fn ask_google(http: &Client, to: &str, parts: &[&str], text: &str) -> anyhow::Result<Value> {
    let mut trouble = None;
    for (url, client) in GOOGLE {
        let mut query = vec![("client", client), ("sl", "auto"), ("tl", to)];
        query.extend(parts.iter().map(|p| ("dt", *p)));
        match http.post(url).query(&query).form(&[("q", text)]).timeout(TIMEOUT).send().await?.error_for_status() {
            Ok(answer) => return Ok(answer.json().await?),
            Err(e) => trouble = Some(e),
        }
    }
    Err(trouble.expect("there are two").into())
}

/// Google keeps this between lines.
const SEPARATOR: &str = "\n\n;\n\n";

#[async_trait]
impl Translator for Google {
    fn name(&self) -> &str {
        "Google"
    }

    async fn translate(&self, http: &Client, lines: &[String], to: &str) -> anyhow::Result<Vec<Extra>> {
        let translated = read_google(&ask_google(http, to, &["t"], &lines.join(SEPARATOR)).await?, lines.len())?;
        let mut out: Vec<Extra> = translated.into_iter().map(|t| Extra { romanized: None, translated: t }).collect();
        let foreign: Vec<usize> = (0..lines.len()).filter(|&i| non_latin(&lines[i])).collect();
        if !foreign.is_empty() {
            // Romanization comes back as one string, in which only a number survives.
            let mut sep = "0000".to_owned();
            while lines.iter().any(|l| l.contains(&sep)) {
                sep.push('0');
            }
            let joined = foreign.iter().map(|&i| lines[i].as_str()).collect::<Vec<_>>().join(&format!(" {sep} "));
            let v = ask_google(http, to, &["t", "rm"], &joined).await?;
            let all: String = v[0].as_array().into_iter().flatten().filter_map(|p| p[3].as_str()).collect();
            let parts: Vec<&str> = all.split(sep.as_str()).collect();
            if parts.len() == foreign.len() {
                for (&i, p) in foreign.iter().zip(parts) {
                    out[i].romanized = Some(p.trim().to_owned()).filter(|p| !p.is_empty());
                }
            }
        }
        Ok(out)
    }
}

fn read_google(v: &Value, expected: usize) -> anyhow::Result<Vec<Option<String>>> {
    let all: String = v[0].as_array().context("no text in the answer")?.iter().filter_map(|s| s[0].as_str()).collect();
    let full = |parts: Vec<&str>| -> Vec<String> { parts.iter().map(|p| p.trim().to_owned()).filter(|p| !p.is_empty() && p != ";").collect() };
    let parts = [all.split(SEPARATOR).collect(), all.split(';').collect(), all.lines().collect()].into_iter().map(full).find(|p| p.len() == expected);
    ensure!(parts.is_some(), "the translation didn't split into {expected} lines");
    Ok(parts.unwrap_or_default().into_iter().map(Some).collect())
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    /// Answers every line with its text and a mark, or as told.
    struct Fake(AtomicUsize, fn(&[String]) -> anyhow::Result<Vec<Extra>>);

    #[async_trait]
    impl Translator for Fake {
        fn name(&self) -> &str {
            "fake"
        }
        async fn translate(&self, _: &Client, lines: &[String], _: &str) -> anyhow::Result<Vec<Extra>> {
            self.0.fetch_add(1, Ordering::SeqCst);
            (self.1)(lines)
        }
    }

    fn fake(f: fn(&[String]) -> anyhow::Result<Vec<Extra>>) -> Arc<Fake> {
        Arc::new(Fake(AtomicUsize::new(0), f))
    }

    fn marked(lines: &[String]) -> anyhow::Result<Vec<Extra>> {
        Ok(lines.iter().map(|l| Extra { romanized: Some(format!("r-{l}")), translated: Some(format!("t-{l}")) }).collect())
    }

    fn lines(texts: &[&str]) -> Vec<Line> {
        texts.iter().map(|t| Line { text: (*t).into(), ..Default::default() }).collect()
    }

    async fn run(t: &[Arc<Fake>], lines: &[Line], romanize: bool, translate: bool, online: bool) -> Filled {
        let t: Vec<Arc<dyn Translator>> = t.iter().map(|t| t.clone() as _).collect();
        fill(&Client::new(), Path::new("/nonexistent"), &t, lines, &Want { romanize, translate, online, to: "en".into() }).await
    }

    #[tokio::test]
    async fn korean_is_romanized_without_a_service() {
        let t = fake(marked);
        let filled = run(std::slice::from_ref(&t), &lines(&["사랑해"]), true, false, false).await;
        assert_eq!(filled.extras[0].romanized.as_deref(), Some("saranghae"));
        assert!(filled.complete);
    }

    #[tokio::test]
    async fn nothing_is_sent_unless_allowed() {
        let t = fake(marked);
        let f = run(std::slice::from_ref(&t), &lines(&["你好"]), true, true, false).await;
        assert_eq!((t.0.load(Ordering::SeqCst), &f.extras[0]), (0, &Extra::default()));
    }

    #[tokio::test]
    async fn repeated_lines_are_asked_once_and_filled_everywhere() {
        let t = fake(|l| {
            assert_eq!(l.len(), 2);
            marked(l)
        });
        let f = run(&[t], &lines(&["你好", "мир", "你好"]), true, true, true).await;
        assert_eq!(f.extras[2], Extra { romanized: Some("r-你好".into()), translated: Some("t-你好".into()) });
        assert!(f.complete);
    }

    #[tokio::test]
    async fn the_next_service_is_asked_when_one_fails_or_miscounts() {
        for bad in [fake(|_| anyhow::bail!("busy")), fake(|_| Ok(vec![]))] {
            let f = run(&[bad.clone(), fake(marked)], &lines(&["привет", "мир"]), false, true, true).await;
            assert_eq!((f.extras[1].translated.as_deref(), f.complete), (Some("t-мир"), true));
            assert!(!run(std::slice::from_ref(&bad), &lines(&["привет", "мир"]), false, true, true).await.complete);
        }
    }

    #[tokio::test]
    async fn the_next_service_romanizes_what_the_first_only_translated() {
        let first = fake(|l| Ok(l.iter().map(|l| Extra { romanized: None, translated: non_latin(l).then(|| format!("t-{l}")) }).collect()));
        let second = fake(|l| {
            assert_eq!(l, ["早安"], "only what is missing is sent");
            marked(l)
        });
        let f = run(&[first, second], &lines(&["早安", "hello"]), true, true, true).await;
        assert_eq!(f.extras, [Extra { romanized: Some("r-早安".into()), translated: Some("t-早安".into()) }, Extra::default()]);
    }

    #[tokio::test]
    async fn what_only_repeats_the_line_is_hidden() {
        let same = fake(|l| Ok(l.iter().map(|l| Extra { romanized: None, translated: Some(l.to_uppercase()) }).collect()));
        assert_eq!(run(&[same], &lines(&["hello"]), true, true, true).await.extras[0], Extra::default());
    }

    #[tokio::test]
    async fn own_romanization_is_not_asked_for() {
        let t = fake(marked);
        let l = vec![Line { text: "привет".into(), romanized: Some("privet".into()), ..Default::default() }];
        run(std::slice::from_ref(&t), &l, true, false, true).await;
        assert_eq!(t.0.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn better_romanization_replaces_what_came_with_the_lyrics() {
        let own = |text: &str, r: &str| Line { text: text.into(), romanized: Some(r.into()), ..Default::default() };
        let mut l = vec![own("愛憎に踠いて", "aizounimogaite"), own("мир", "mir"), own("LUV ME", "LUV ME")];
        apply(&mut l, &[Extra { romanized: Some("aizou ni mogaite".into()), translated: None }, Extra::default(), Extra::default()], true, true);
        assert_eq!(l.iter().map(|l| l.romanized.as_deref()).collect::<Vec<_>>(), [Some("aizou ni mogaite"), Some("mir"), None]);
    }

    /// Asks the real services, as `sources::tests::live` does.
    #[tokio::test]
    #[ignore = "asks real services"]
    async fn live() {
        let lines = ["代償なんて気にしないよ", "안녕 내 사랑"].map(str::to_owned);
        for t in defaults() {
            println!("{}: {:?}", t.name(), t.translate(&Client::new(), &lines, "en").await);
        }
    }

    #[test]
    fn answers_are_read() {
        let v =
            json!({"lines": [{"translation": " hi ", "romanization": "privet", "needsTranslation": true}, {"translation": "ok", "romanization": null, "needsTranslation": false}]});
        assert_eq!(read_unison(&v).unwrap(), [Extra { romanized: Some("privet".into()), translated: Some("hi".into()) }, Extra::default()]);
        assert!(read_unison(&json!({"error": "busy"})).is_err());
        let v = json!([[["one\n\n;\n\n", "x"], ["two", "y"]], null, "ru"]);
        assert_eq!(read_google(&v, 2).unwrap(), [Some("one".to_owned()), Some("two".to_owned())]);
        assert!(read_google(&v, 3).is_err());
    }
}
