mod options;
mod render;
mod theme;
mod tui;

use std::io::Write;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use clap::{Parser, Subcommand};
use lyricflow_core::language::{Want, annotate};
use lyricflow_core::{Engine, Settings, State, Status, Timing, Track, now_ms, parse, sources};
use serde_json::{Value, json};
use tokio::sync::watch;

/// The format of `--json`. Raised when something is removed or changes meaning.
const JSON_VERSION: u32 = 1;

/// Word-by-word lyrics for whatever is playing. Without a command, opens the terminal UI.
#[derive(Parser)]
#[command(version)]
struct Args {
    #[command(subcommand)]
    command: Option<Cmd>,
    /// Say on stderr what goes wrong along the way
    #[arg(short, long, global = true)]
    verbose: bool,
}

#[derive(Subcommand)]
enum Cmd {
    /// Print the song playing and the line being sung
    Now {
        #[arg(long)]
        json: bool,
    },
    /// Print each line as it is sung, until stopped
    Watch {
        /// Every change as a line of JSON, for other programs
        #[arg(long)]
        json: bool,
    },
    /// Get a song's lyrics as LRC
    Fetch {
        #[arg(short, long)]
        title: String,
        #[arg(short, long)]
        artist: String,
        /// Write here instead of printing
        #[arg(short, long)]
        output: Option<PathBuf>,
        /// Add romanization. Scripts other than Japanese, Korean, Cyrillic and Greek are sent
        /// to an online service. The first
        /// time, Japanese downloads a dictionary of 10 MB
        #[arg(long)]
        romanize: bool,
        /// Add a translation, such as `en`. Sends the lyrics to an online service
        #[arg(long, value_name = "LANG")]
        translate: Option<String>,
    },
    /// Show where the settings are and what they say
    Config,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let args = Args::parse();
    // In the terminal UI it would be written over the lyrics.
    if args.verbose && args.command.is_some() && log::set_logger(&Stderr).is_ok() {
        log::set_max_level(log::LevelFilter::Debug);
    }
    match args.command {
        None => tui::run(Engine::builder().start()?).await,
        Some(Cmd::Now { json }) => now(json).await,
        Some(Cmd::Watch { json }) => tokio::select! {
            r = watch(json) => r,
            () = stopped() => Ok(()),
        },
        Some(Cmd::Fetch { title, artist, output, romanize, translate }) => fetch(title, artist, output, romanize, translate).await,
        Some(Cmd::Config) => {
            let path = Settings::default_path()?;
            print(&format!("# {}\n{}", path.display(), Settings::load(&path)?.to_toml()?))
        }
    }
}

struct Stderr;

impl log::Log for Stderr {
    fn enabled(&self, m: &log::Metadata) -> bool {
        m.target().starts_with("lyricflow")
    }

    fn log(&self, r: &log::Record) {
        if self.enabled(r.metadata()) {
            eprintln!("{}: {}", r.level().as_str().to_lowercase(), r.args());
        }
    }

    fn flush(&self) {}
}

/// Being asked to stop, so that the helper is stopped too.
async fn stopped() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        if let (Ok(mut term), Ok(mut hup)) = (signal(SignalKind::terminate()), signal(SignalKind::hangup())) {
            tokio::select! {
                _ = tokio::signal::ctrl_c() => {}
                _ = term.recv() => {}
                _ = hup.recv() => {}
            }
            return;
        }
    }
    let _ = tokio::signal::ctrl_c().await;
}

/// Unlike `println!`, doesn't panic when the reader is gone (`lyricflow watch | head`).
fn print(text: &str) -> anyhow::Result<()> {
    let mut out = std::io::stdout().lock();
    match writeln!(out, "{}", text.trim_end()).and_then(|()| out.flush()) {
        Err(e) if e.kind() == std::io::ErrorKind::BrokenPipe => std::process::exit(0),
        r => Ok(r?),
    }
}

fn status_name(s: &Status) -> &'static str {
    match s {
        Status::Idle => "idle",
        Status::NeedsPermission => "needs_permission",
        Status::AppOff => "app_off",
        Status::Searching => "searching",
        Status::Ready => "ready",
        Status::NoLyrics => "no_lyrics",
        Status::Offline => "offline",
        Status::PlayerError(_) => "player_error",
    }
}

fn status_text(s: &State) -> String {
    let app = s.track.as_ref().map(|t| t.app_id.as_str()).unwrap_or_default();
    match &s.status {
        Status::Idle => "Nothing is playing".into(),
        Status::NeedsPermission => format!("LyricFlow may not look up what {app} plays yet. Run `lyricflow` to allow it"),
        Status::AppOff => format!("Lyrics are off for {app}"),
        Status::Searching => "Looking for lyrics".into(),
        Status::Ready => String::new(),
        Status::NoLyrics => "No lyrics found".into(),
        Status::Offline => "No lyric source can be reached".into(),
        Status::PlayerError(e) => e.clone(),
    }
}

fn current_line(s: &State, now: f64) -> Option<usize> {
    s.lyrics.as_ref().filter(|_| s.synced())?.current(s.lyric_ms(now))
}

fn state_json(s: &State, now: f64) -> Value {
    let error = if let Status::PlayerError(e) = &s.status { Some(e) } else { None };
    json!({
        "version": JSON_VERSION,
        "type": "state",
        "status": status_name(&s.status),
        "error": error,
        "track": s.track,
        "playing": s.playing(),
        // Position at `measured_ms` (Unix time), moving at `rate`.
        "position_ms": s.clock.position(now),
        "measured_ms": now as i64,
        "rate": s.clock.rate,
        // Subtract from the position to get the time in the lyrics.
        "offset_ms": s.settings.offset_ms + s.song.offset_ms,
        "synced": s.synced(),
        "timing": s.lyrics.as_ref().map(|l| l.timing()),
        "lyrics": s.lyrics.as_deref(),
        "line": current_line(s, now),
    })
}

fn line_json(s: &State, line: Option<usize>) -> Value {
    let l = line.and_then(|i| s.lyrics.as_ref()?.lines.get(i));
    json!({
        "version": JSON_VERSION,
        "type": "line",
        "line": line,
        "text": l.map(|l| &l.text),
        "romanized": l.and_then(|l| l.romanized.as_ref()),
        "translated": l.and_then(|l| l.translated.as_ref()),
    })
}

async fn now(json: bool) -> anyhow::Result<()> {
    let engine = Engine::builder().start()?;
    let mut state = engine.state();
    // The engine says "nothing" until the helper has reported, which takes a moment.
    let _ = tokio::time::timeout(Duration::from_secs(3), state.wait_for(|s| s.status != Status::Idle)).await;
    let _ = tokio::time::timeout(Duration::from_secs(15), state.wait_for(|s| s.status != Status::Searching)).await;
    let s = state.borrow().clone();
    let now = now_ms();
    if json {
        return print(&state_json(&s, now).to_string());
    }
    let mut out = String::new();
    if let Some(t) = &s.track {
        out = format!("{} · {}\n", t.title, t.artist);
    }
    match current_line(&s, now).and_then(|i| s.lyrics.as_ref()?.lines.get(i)) {
        Some(l) => [Some(&l.text), l.romanized.as_ref(), l.translated.as_ref()].into_iter().flatten().for_each(|t| out += &format!("{t}\n")),
        None => out += &status_text(&s),
    }
    print(&out)
}

/// How long until another line starts, or for ever.
async fn next_line(s: &State, now: f64) {
    let at = s.lyric_ms(now);
    let next = s.lyrics.as_ref().filter(|_| s.synced() && s.playing()).and_then(|l| l.lines.iter().filter_map(|l| l.start_ms).find(|ms| *ms > at));
    match next {
        Some(ms) => tokio::time::sleep(Duration::from_secs_f64(((ms - at) as f64 / s.clock.rate / 1000.0).max(0.005))).await,
        None => std::future::pending().await,
    }
}

async fn watch(json: bool) -> anyhow::Result<()> {
    let engine = Engine::builder().start()?;
    let mut state: watch::Receiver<Arc<State>> = engine.state();
    let mut line = None;
    let mut said = String::new();
    let mut shown: Option<Arc<State>> = None;
    loop {
        let s = state.borrow_and_update().clone();
        let now = now_ms();
        let at = current_line(&s, now);
        if shown.as_ref().is_none_or(|old| **old != *s) {
            if json {
                print(&state_json(&s, now).to_string())?;
                line = at;
            } else {
                let title = s.track.as_ref().map(|t| format!("♪ {} · {}", t.title, t.artist)).unwrap_or_default();
                let text = [title, status_text(&s)].into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join("\n");
                // Pausing and seeking change the state but not this.
                if text != said {
                    print(&text)?;
                    said = text;
                    line = None;
                }
            }
            shown = Some(s.clone());
        }
        if at != line {
            line = at;
            if json {
                print(&line_json(&s, line).to_string())?;
            } else if let Some(l) = line.and_then(|i| s.lyrics.as_ref()?.lines.get(i)) {
                for t in [Some(&l.text), l.romanized.as_ref(), l.translated.as_ref()].into_iter().flatten() {
                    print(&format!("  {t}"))?;
                }
            }
        }
        tokio::select! {
            r = state.changed() => r?,
            () = next_line(&s, now) => {}
        }
    }
}

async fn fetch(title: String, artist: String, output: Option<PathBuf>, romanize: bool, translate: Option<String>) -> anyhow::Result<()> {
    let track = Track { title, artist, ..Default::default() };
    let Some(best) = sources::find(&track).await?.into_iter().next() else {
        anyhow::bail!("no lyrics found for {} by {}", track.title, track.artist);
    };
    let mut lyrics = best.lyrics;
    if romanize || translate.is_some() {
        let want = Want { romanize, translate: translate.is_some(), online: true, to: translate.unwrap_or_default() };
        if !annotate(&mut lyrics, &want).await? {
            eprintln!("Some lines couldn't be romanized or translated: the service is unavailable right now");
        }
    } else {
        lyrics.lines.iter_mut().for_each(|l| (l.romanized, l.translated) = (None, None));
    }
    let timing = match lyrics.timing() {
        Timing::Plain => "no timing",
        _ => "timed",
    };
    let text = parse::to_lrc(&lyrics.lines);
    match output {
        Some(path) => {
            std::fs::write(&path, text)?;
            eprintln!("{} lines from {} ({timing}) written to {}", lyrics.lines.len(), lyrics.source, path.display());
            Ok(())
        }
        None => print(&text),
    }
}

#[cfg(test)]
mod tests {
    use lyricflow_core::{Clock, Line, Lyrics};

    use super::*;

    #[test]
    fn json_keeps_its_format() {
        let line = Line { start_ms: Some(1000), text: "hi".into(), ..Default::default() };
        let s = State {
            status: Status::Ready,
            track: Some(Track { title: "One".into(), ..Default::default() }),
            clock: Clock::new(1500.0, 0.0, 1.0),
            lyrics: Some(Arc::new(Lyrics { source: "a".into(), lines: vec![line] })),
            ..Default::default()
        };
        let v = state_json(&s, 100.0);
        assert_eq!((&v["version"], &v["type"], &v["status"], &v["timing"]), (&json!(1), &json!("state"), &json!("ready"), &json!("line")));
        assert_eq!((&v["position_ms"], &v["line"], &v["track"]["title"], &v["lyrics"]["lines"][0]["text"]), (&json!(1600), &json!(0), &json!("One"), &json!("hi")));
        assert_eq!(line_json(&s, Some(0))["text"], "hi");
        assert_eq!(line_json(&s, None)["text"], Value::Null);
    }
}
