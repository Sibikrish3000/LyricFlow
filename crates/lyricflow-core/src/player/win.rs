//! Windows: the System Media Transport Controls, which players and browsers report to.

/// Between 1601, where Windows counts from, and 1970.
const EPOCH_MS: f64 = 11_644_473_600_000.0;

/// Windows counts time in tenths of microseconds.
const TICKS_PER_MS: f64 = 10_000.0;

#[derive(Debug, PartialEq)]
struct Timeline {
    elapsed_ms: f64,
    measured_ms: f64,
    duration_ms: Option<u64>,
    no_position: bool,
}

/// All but `now_ms` in Windows' ticks. A player without a timeline leaves it all zero.
fn timeline(start: i64, end: i64, position: i64, updated: i64, now_ms: f64) -> Timeline {
    let length = end.saturating_sub(start);
    let updated_ms = updated as f64 / TICKS_PER_MS - EPOCH_MS;
    Timeline {
        elapsed_ms: position.saturating_sub(start).max(0) as f64 / TICKS_PER_MS,
        // A time before 1970 means it was never set.
        measured_ms: if updated_ms > 0.0 { updated_ms.min(now_ms) } else { now_ms },
        duration_ms: (length > 0).then_some((length as f64 / TICKS_PER_MS) as u64),
        no_position: end == 0 && position == 0,
    }
}

#[cfg(windows)]
mod system {
    use std::time::Duration;

    use anyhow::Context;
    use futures_util::future::BoxFuture;
    use tokio::sync::mpsc;
    use windows::Media::Control::{
        GlobalSystemMediaTransportControlsSession as Session, GlobalSystemMediaTransportControlsSessionManager as Manager,
        GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
    };

    use super::timeline;
    use crate::model::Track;
    use crate::player::{PlayerCommand, PlayerEvent, PlayerSource, is_browser};

    // ponytail: asked four times a second rather than listening for its events, which
    // would need handlers re-registered on every change of session.
    const LOOK_AGAIN: Duration = Duration::from_millis(250);
    const ANSWER: Duration = Duration::from_secs(2);
    const RETRY: Duration = Duration::from_secs(30);

    pub struct NowPlaying;

    impl PlayerSource for NowPlaying {
        fn run(self: Box<Self>, events: mpsc::Sender<PlayerEvent>, mut commands: mpsc::Receiver<PlayerCommand>) -> BoxFuture<'static, ()> {
            Box::pin(async move {
                loop {
                    let error = tokio::select! {
                        r = watch(&events, &mut commands) => match r {
                            Ok(()) => return,
                            Err(e) => e,
                        },
                        () = events.closed() => return,
                    };
                    log::warn!("media controls: {error:#}");
                    let _ = events.send(PlayerEvent::Error(format!("can't read what is playing: {error:#}"))).await;
                    tokio::select! {
                        () = tokio::time::sleep(RETRY) => {}
                        () = events.closed() => return,
                    }
                }
            })
        }
    }

    async fn watch(events: &mpsc::Sender<PlayerEvent>, commands: &mut mpsc::Receiver<PlayerCommand>) -> anyhow::Result<()> {
        let manager = Manager::RequestAsync()?.await.context("Windows has no media controls")?;
        let mut last = None;
        loop {
            // No session is an error to Windows.
            let session = manager.GetCurrentSession().ok();
            let event = match &session {
                Some(s) => {
                    tokio::time::timeout(ANSWER, look(s)).await.ok().and_then(|r| r.inspect_err(|e| log::debug!("media controls: {e:#}")).ok()).unwrap_or(PlayerEvent::Nothing)
                }
                None => PlayerEvent::Nothing,
            };
            if last.as_ref() != Some(&event) {
                if events.send(event.clone()).await.is_err() {
                    return Ok(());
                }
                last = Some(event);
            }
            tokio::select! {
                c = commands.recv() => {
                    let Some(c) = c else { return Ok(()) };
                    if let Some(s) = &session && let Err(e) = control(s, c).await {
                        log::warn!("player command {c:?}: {e:#}");
                    }
                }
                () = tokio::time::sleep(LOOK_AGAIN) => {}
            }
        }
    }

    async fn look(session: &Session) -> anyhow::Result<PlayerEvent> {
        let media = session.TryGetMediaPropertiesAsync()?.await?;
        let title = media.Title()?.to_string();
        if title.trim().is_empty() {
            return Ok(PlayerEvent::Nothing);
        }
        let info = session.GetPlaybackInfo()?;
        let playing = info.PlaybackStatus()? == Status::Playing;
        let rate = info.PlaybackRate().and_then(|r| r.Value()).ok().filter(|r| *r > 0.0).unwrap_or(1.0);
        let t = session.GetTimelineProperties()?;
        let now = crate::now_ms();
        let t = timeline(t.StartTime()?.Duration, t.EndTime()?.Duration, t.Position()?.Duration, t.LastUpdatedTime()?.UniversalTime, now);
        let app_id = session.SourceAppUserModelId()?.to_string();
        let album = media.AlbumTitle()?.to_string();
        Ok(PlayerEvent::Playing {
            track: Track {
                title,
                artist: media.Artist()?.to_string(),
                album: (!album.is_empty()).then_some(album),
                duration_ms: t.duration_ms,
                browser: is_browser(&app_id),
                app_id,
                no_position: t.no_position,
            },
            elapsed_ms: t.elapsed_ms,
            // Paused, the position is true now and stays so. The time is then the same on
            // every look, or each would count as news.
            measured_ms: if playing { t.measured_ms } else { 0.0 },
            rate: if playing { rate } else { 0.0 },
        })
    }

    async fn control(session: &Session, command: PlayerCommand) -> anyhow::Result<()> {
        let call = async {
            let done = match command {
                PlayerCommand::PlayPause => session.TryTogglePlayPauseAsync()?.await?,
                PlayerCommand::Next => session.TrySkipNextAsync()?.await?,
                PlayerCommand::Previous => session.TrySkipPreviousAsync()?.await?,
                PlayerCommand::Seek(ms) => {
                    let start = session.GetTimelineProperties()?.StartTime()?.Duration;
                    session.TryChangePlaybackPositionAsync(start + ms.max(0) * 10_000)?.await?
                }
            };
            anyhow::ensure!(done, "the player refused");
            Ok(())
        };
        tokio::time::timeout(ANSWER, call).await.context("no answer")?
    }
}

#[cfg(windows)]
pub use system::NowPlaying;

#[cfg(test)]
mod tests {
    use super::*;

    /// 2027-01-01, in milliseconds since 1970.
    const NOW: f64 = 1_798_761_600_000.0;

    fn ticks(unix_ms: f64) -> i64 {
        ((unix_ms + EPOCH_MS) * TICKS_PER_MS) as i64
    }

    #[test]
    fn positions_are_milliseconds_from_the_start() {
        let t = timeline(10_000, 2_000_010_000, 15_010_000, ticks(NOW - 3000.0), NOW);
        assert_eq!(t, Timeline { elapsed_ms: 1500.0, measured_ms: NOW - 3000.0, duration_ms: Some(200_000), no_position: false });
    }

    #[test]
    fn a_player_without_a_timeline_has_no_position() {
        let t = timeline(0, 0, 0, 0, NOW);
        assert_eq!((t.no_position, t.duration_ms, t.measured_ms), (true, None, NOW));
        assert!(!timeline(0, 0, 50_000, 0, NOW).no_position, "a live stream");
    }
}
