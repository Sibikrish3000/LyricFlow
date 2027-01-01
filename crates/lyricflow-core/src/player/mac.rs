//! macOS Now Playing. Since 15.4 only Apple's own programs may read it, so a helper
//! (vendor/mediaremote-adapter) is loaded into the system's perl, which may.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use anyhow::Context;
use futures_util::future::BoxFuture;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, BufReader};
use tokio::process::{Child, Command};
use tokio::sync::mpsc;

use super::{PlayerCommand, PlayerEvent, PlayerSource, is_browser};
use crate::model::Track;

const LIBRARY: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/MediaRemoteAdapter"));
const SCRIPT: &[u8] = include_bytes!("../../vendor/mediaremote-adapter/bin/mediaremote-adapter.pl");

/// Failures in a row before the user is told.
const TELL_AFTER: u32 = 3;
const LONGEST_WAIT: Duration = Duration::from_secs(30);
/// Having run this long, the helper works, and a later failure is a new one.
const SETTLED: Duration = Duration::from_secs(10);

pub struct NowPlaying;

impl PlayerSource for NowPlaying {
    fn run(self: Box<Self>, events: mpsc::Sender<PlayerEvent>, mut commands: mpsc::Receiver<PlayerCommand>) -> BoxFuture<'static, ()> {
        Box::pin(async move {
            let helper = match Helper::unpack() {
                Ok(h) => h,
                Err(e) => {
                    let _ = events.send(PlayerEvent::Error(format!("couldn't set up the now-playing helper: {e:#}"))).await;
                    events.closed().await;
                    return;
                }
            };
            let control = async {
                while let Some(c) = commands.recv().await {
                    if let Err(e) = helper.control(c).await {
                        log::warn!("player command {c:?}: {e:#}");
                    }
                }
                std::future::pending::<()>().await;
            };
            tokio::select! {
                () = watch(&helper, &events) => {}
                () = control => {}
                () = events.closed() => {}
            }
        })
    }
}

async fn watch(helper: &Helper, events: &mpsc::Sender<PlayerEvent>) {
    let mut failures = 0;
    loop {
        let started = tokio::time::Instant::now();
        let error = match stream(helper, events).await {
            Ok(()) => return,
            Err(e) => e,
        };
        log::warn!("now-playing helper: {error:#}");
        failures = if started.elapsed() > SETTLED { 1 } else { failures + 1 };
        if failures == TELL_AFTER {
            let _ = events.send(PlayerEvent::Error(format!("can't read what is playing: {error:#}"))).await;
        }
        tokio::time::sleep(Duration::from_secs(1 << (failures - 1).min(5)).min(LONGEST_WAIT)).await;
    }
}

/// Passes on updates until the helper ends (an error) or nobody listens.
async fn stream(helper: &Helper, events: &mpsc::Sender<PlayerEvent>) -> anyhow::Result<()> {
    let mut child = helper.start(&["stream", "--no-diff", "--no-artwork", "--micros", "--debounce=60"])?;
    let mut lines = BufReader::new(child.stdout.take().expect("piped")).lines();
    while let Some(line) = lines.next_line().await? {
        if let Some(e) = decode(&line, crate::now_ms())
            && events.send(e).await.is_err()
        {
            return Ok(());
        }
    }
    let status = child.wait().await?;
    let mut said = String::new();
    if let Some(err) = child.stderr.take() {
        let _ = err.take(2000).read_to_string(&mut said).await;
    }
    anyhow::bail!("it stopped ({status}) {}", said.trim())
}

struct Helper {
    script: PathBuf,
    framework: PathBuf,
}

impl Helper {
    /// Puts the embedded files where perl can load them, unless they are there already.
    fn unpack() -> anyhow::Result<Self> {
        let hash = Sha256::new().chain_update(LIBRARY).chain_update(SCRIPT).finalize();
        let dir = crate::dirs()?.cache_dir().join(format!("now-playing-{:x}", hash));
        let framework = dir.join("MediaRemoteAdapter.framework");
        std::fs::create_dir_all(&framework)?;
        let script = dir.join("mediaremote-adapter.pl");
        put(&script, SCRIPT)?;
        put(&framework.join("MediaRemoteAdapter"), LIBRARY)?;
        Ok(Self { script, framework })
    }

    fn start(&self, args: &[&str]) -> anyhow::Result<Child> {
        Command::new("/usr/bin/perl")
            .arg(&self.script)
            .arg(&self.framework)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .context("couldn't start /usr/bin/perl")
    }

    async fn control(&self, command: PlayerCommand) -> anyhow::Result<()> {
        let micros;
        let args = match command {
            PlayerCommand::PlayPause => ["send", "2"],
            PlayerCommand::Next => ["send", "4"],
            PlayerCommand::Previous => ["send", "5"],
            PlayerCommand::Seek(ms) => {
                micros = (ms.max(0) * 1000).to_string();
                ["seek", &micros]
            }
        };
        let out = tokio::time::timeout(Duration::from_secs(5), self.start(&args)?.wait_with_output()).await??;
        anyhow::ensure!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr).trim());
        Ok(())
    }
}

fn put(path: &Path, bytes: &[u8]) -> anyhow::Result<()> {
    if std::fs::read(path).is_ok_and(|had| had == bytes) {
        return Ok(());
    }
    crate::store::write_atomic(path, bytes)
}

#[derive(Deserialize)]
struct Update {
    payload: Payload,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Payload {
    bundle_identifier: Option<String>,
    parent_application_bundle_identifier: Option<String>,
    playing: Option<bool>,
    title: Option<String>,
    artist: Option<String>,
    album: Option<String>,
    duration_micros: Option<f64>,
    elapsed_time_micros: Option<f64>,
    timestamp_epoch_micros: Option<f64>,
    playback_rate: Option<f64>,
    is_advertisement: Option<bool>,
}

/// One line of the helper's output. `None` for a line that isn't an update.
fn decode(line: &str, now_ms: f64) -> Option<PlayerEvent> {
    let p = serde_json::from_str::<Update>(line).inspect_err(|e| log::debug!("helper said {line:.200}: {e}")).ok()?.payload;
    let (Some(app_id), Some(title)) = (p.parent_application_bundle_identifier.or(p.bundle_identifier), p.title.filter(|t| !t.trim().is_empty())) else {
        return Some(PlayerEvent::Nothing);
    };
    if p.is_advertisement == Some(true) {
        return Some(PlayerEvent::Nothing);
    }
    let rate = if p.playing == Some(true) { p.playback_rate.filter(|r| *r > 0.0).unwrap_or(1.0) } else { 0.0 };
    Some(PlayerEvent::Playing {
        track: Track {
            title,
            artist: p.artist.unwrap_or_default(),
            album: p.album.filter(|a| !a.is_empty()),
            duration_ms: p.duration_micros.filter(|d| d.is_finite() && *d > 0.0).map(|d| (d / 1000.0) as u64),
            browser: is_browser(&app_id),
            app_id,
            no_position: false,
        },
        elapsed_ms: p.elapsed_time_micros.unwrap_or(0.0) / 1000.0,
        measured_ms: p.timestamp_epoch_micros.map_or(now_ms, |t| t / 1000.0),
        rate,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn playing(line: &str) -> (Track, f64, f64, f64) {
        match decode(line, 777.0) {
            Some(PlayerEvent::Playing { track, elapsed_ms, measured_ms, rate }) => (track, elapsed_ms, measured_ms, rate),
            e => panic!("{e:?}"),
        }
    }

    #[test]
    fn a_full_update() {
        let (t, elapsed, measured, rate) = playing(
            r#"{"type":"data","diff":false,"payload":{"bundleIdentifier":"com.apple.WebKit.GPU","parentApplicationBundleIdentifier":"com.apple.Safari","playing":true,"title":"Song","artist":"Band","album":"","durationMicros":200000000,"elapsedTimeMicros":1500000,"timestampEpochMicros":5000000,"playbackRate":1.5,"somethingNew":{"a":1}}}"#,
        );
        assert_eq!((t.title.as_str(), t.artist.as_str(), t.album, t.duration_ms, t.app_id.as_str(), t.browser), ("Song", "Band", None, Some(200_000), "com.apple.Safari", true));
        assert_eq!((elapsed, measured, rate), (1500.0, 5000.0, 1.5));
    }

    #[test]
    fn what_is_missing() {
        let (t, elapsed, measured, rate) = playing(r#"{"payload":{"bundleIdentifier":"x","playing":false,"title":"Song","playbackRate":1,"artist":null}}"#);
        assert_eq!((t.artist.as_str(), t.duration_ms), ("", None));
        assert_eq!((elapsed, measured, rate), (0.0, 777.0, 0.0));
        assert_eq!(playing(r#"{"payload":{"bundleIdentifier":"x","playing":true,"title":"Song","playbackRate":0}}"#).3, 1.0);
    }

    #[test]
    fn nothing_and_junk() {
        assert_eq!(decode(r#"{"type":"data","diff":false,"payload":{}}"#, 0.0), Some(PlayerEvent::Nothing));
        assert_eq!(decode(r#"{"payload":{"bundleIdentifier":"x","title":"Ad","isAdvertisement":true}}"#, 0.0), Some(PlayerEvent::Nothing));
        assert_eq!(decode("not json", 0.0), None);
    }
}
