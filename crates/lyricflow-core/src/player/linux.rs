//! Linux: MPRIS, which nearly every player speaks over the session bus.

use std::collections::HashMap;
use std::time::Duration;

use anyhow::Context;
use futures_util::future::BoxFuture;
use futures_util::{StreamExt, stream};
use tokio::sync::mpsc;
use zbus::fdo::{DBusProxy, PropertiesProxy};
use zbus::names::InterfaceName;
use zbus::{Connection, MatchRule, MessageStream, ObjectPath, OwnedVariant, Variant, message};

use super::pick::{self, Player};
use super::{PlayerCommand, PlayerEvent, PlayerSource, is_browser};
use crate::model::Track;

const PREFIX: &str = "org.mpris.MediaPlayer2.";
const PATH: &str = "/org/mpris/MediaPlayer2";
const ROOT: &str = "org.mpris.MediaPlayer2";
const PLAYER: &str = "org.mpris.MediaPlayer2.Player";
/// MPRIS doesn't say when the position moves, so it is read this often.
const LOOK_AGAIN: Duration = Duration::from_secs(3);
/// A player that hangs mustn't hang the others.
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
                log::warn!("MPRIS: {error:#}");
                let _ = events.send(PlayerEvent::Error(format!("can't read what is playing: {error:#}"))).await;
                tokio::select! {
                    () = tokio::time::sleep(RETRY) => {}
                    () = events.closed() => return,
                }
            }
        })
    }
}

type Properties = HashMap<String, OwnedVariant>;

/// What one player says.
struct Seen {
    player: Player,
    track: Track,
    track_id: Option<String>,
    elapsed_ms: f64,
    measured_ms: f64,
    rate: f64,
}

fn text(p: &Properties, key: &str) -> Option<String> {
    match &**p.get(key)? {
        Variant::Str(s) => Some(s.to_string()),
        Variant::ObjectPath(o) => Some(o.to_string()),
        _ => None,
    }
}

/// Players disagree about the type of numbers.
fn number(p: &Properties, key: &str) -> Option<f64> {
    match &**p.get(key)? {
        Variant::I64(n) => Some(*n as f64),
        Variant::U64(n) => Some(*n as f64),
        Variant::I32(n) => Some(f64::from(*n)),
        Variant::U32(n) => Some(f64::from(*n)),
        Variant::F64(n) => Some(*n),
        _ => None,
    }
    .filter(|n| n.is_finite())
}

/// A list of names, or the one name some players send instead.
fn names(p: &Properties, key: &str) -> String {
    match p.get(key).map(|v| &**v) {
        Some(Variant::Array(a)) => a.iter().filter_map(|v| if let Variant::Str(s) = v { Some(s.as_str()) } else { None }).collect::<Vec<_>>().join(", "),
        Some(Variant::Str(s)) => s.to_string(),
        _ => String::new(),
    }
}

/// What a player's two sets of properties add up to.
fn read(name: &str, root: &Properties, player: &Properties, measured_ms: f64) -> Seen {
    let metadata: Properties = player.get("Metadata").and_then(|v| v.try_clone().ok()).and_then(|v| v.try_into().ok()).unwrap_or_default();
    let playing = text(player, "PlaybackStatus").as_deref() == Some("Playing");
    let position = number(player, "Position");
    let app_id = pick::app_id(text(root, "DesktopEntry").as_deref(), text(root, "Identity").as_deref(), name);
    let title = text(&metadata, "xesam:title").unwrap_or_default();
    Seen {
        player: Player { name: name.to_owned(), title: title.clone(), playing, since: 0 },
        track: Track {
            title,
            artist: names(&metadata, "xesam:artist"),
            album: text(&metadata, "xesam:album").filter(|a| !a.is_empty()),
            duration_ms: number(&metadata, "mpris:length").filter(|l| *l > 0.0).map(|l| (l / 1000.0) as u64),
            browser: is_browser(&app_id),
            app_id,
            no_position: position.is_none(),
        },
        track_id: text(&metadata, "mpris:trackid"),
        elapsed_ms: position.unwrap_or(0.0).max(0.0) / 1000.0,
        measured_ms,
        rate: if playing { number(player, "Rate").filter(|r| *r > 0.0).unwrap_or(1.0) } else { 0.0 },
    }
}

async fn properties(bus: &Connection, name: &str, interface: &'static str) -> anyhow::Result<Properties> {
    let proxy = PropertiesProxy::builder(bus).destination(name.to_owned()).path(PATH).build().await?;
    Ok(proxy.get_all(InterfaceName::from_static_str(interface)?).await?)
}

async fn look(bus: &Connection, name: &str) -> anyhow::Result<Seen> {
    let both = async { Ok::<_, anyhow::Error>((properties(bus, name, ROOT).await?, properties(bus, name, PLAYER).await?)) };
    let (root, player) = tokio::time::timeout(ANSWER, both).await.context("no answer")??;
    Ok(read(name, &root, &player, crate::now_ms()))
}

/// Passes on what is playing until the bus fails (an error) or nobody listens.
async fn watch(events: &mpsc::Sender<PlayerEvent>, commands: &mut mpsc::Receiver<PlayerCommand>) -> anyhow::Result<()> {
    let bus = Connection::session().await.context("no session bus")?;
    let dbus = DBusProxy::new(&bus).await?;
    let signal = || MatchRule::builder().msg_type(message::Type::Signal);
    let from_players = signal().path(PATH).build()?;
    let coming_and_going = signal().sender("org.freedesktop.DBus").member("NameOwnerChanged").arg0ns(ROOT).build()?;
    let mut changes = stream::select(MessageStream::for_match_rule(from_players, &bus, None).await?, MessageStream::for_match_rule(coming_and_going, &bus, None).await?);
    // When each playing player started, to tell the latest.
    let mut started: HashMap<String, u64> = HashMap::new();
    let mut count = 0;
    let mut shown: Option<Seen> = None;
    loop {
        // ponytail: every player is read again on every change. There are only a few.
        let mut all = vec![];
        for name in dbus.list_names().await? {
            if name.starts_with(PREFIX) {
                match look(&bus, &name).await {
                    Ok(seen) => all.push(seen),
                    Err(e) => log::debug!("{}: {e:#}", name.as_str()),
                }
            }
        }
        started.retain(|name, _| all.iter().any(|s| s.player.playing && s.player.name == *name));
        for s in all.iter_mut().filter(|s| s.player.playing) {
            s.player.since = *started.entry(s.player.name.clone()).or_insert_with(|| {
                count += 1;
                count
            });
        }
        let players: Vec<Player> = all.iter().map(|s| s.player.clone()).collect();
        let chosen = pick::choose(&players, shown.as_ref().map(|s| s.player.name.as_str()));
        shown = chosen.map(|i| all.swap_remove(i));
        let event = match &shown {
            Some(s) => PlayerEvent::Playing { track: s.track.clone(), elapsed_ms: s.elapsed_ms, measured_ms: s.measured_ms, rate: s.rate },
            None => PlayerEvent::Nothing,
        };
        if events.send(event).await.is_err() {
            return Ok(());
        }
        loop {
            tokio::select! {
                m = changes.next() => {
                    m.context("the session bus closed")??;
                    break;
                }
                c = commands.recv() => {
                    let Some(c) = c else { return Ok(()) };
                    if let Some(s) = &shown && let Err(e) = control(&bus, s, c).await {
                        log::warn!("player command {c:?}: {e:#}");
                    }
                }
                () = tokio::time::sleep(LOOK_AGAIN) => break,
            }
        }
    }
}

async fn control(bus: &Connection, s: &Seen, command: PlayerCommand) -> anyhow::Result<()> {
    let name = s.player.name.as_str();
    let call = async {
        let to = Some(name);
        let (path, player) = (PATH, Some(PLAYER));
        match command {
            PlayerCommand::PlayPause => bus.call_method(to, path, player, "PlayPause", &()).await?,
            PlayerCommand::Next => bus.call_method(to, path, player, "Next", &()).await?,
            PlayerCommand::Previous => bus.call_method(to, path, player, "Previous", &()).await?,
            PlayerCommand::Seek(ms) => {
                let target = ms.max(0) * 1000;
                match s.track_id.as_deref().and_then(|id| ObjectPath::try_from(id).ok()) {
                    Some(id) => bus.call_method(to, path, player, "SetPosition", &(id, target)).await?,
                    // Without an id only a relative jump is possible.
                    None => {
                        let now = s.elapsed_ms + (crate::now_ms() - s.measured_ms) * s.rate;
                        bus.call_method(to, path, player, "Seek", &(target - (now * 1000.0) as i64)).await?
                    }
                }
            }
        };
        anyhow::Ok(())
    };
    tokio::time::timeout(ANSWER, call).await.context("no answer")?
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use zbus::interface;

    use super::*;

    fn props(all: &[(&str, Variant<'_>)]) -> Properties {
        all.iter().map(|(k, v)| ((*k).to_owned(), v.try_to_owned().unwrap())).collect()
    }

    #[test]
    fn missing_and_odd_values_are_not_fatal() {
        let metadata: HashMap<&str, Variant<'_>> =
            HashMap::from([("xesam:title", Variant::from("Song")), ("xesam:artist", Variant::from("Band")), ("mpris:length", Variant::from(200_000_000_u64))]);
        let s = read("org.mpris.MediaPlayer2.x", &Properties::new(), &props(&[("Metadata", Variant::from(metadata)), ("PlaybackStatus", Variant::from("Playing"))]), 5.0);
        assert_eq!((s.track.artist.as_str(), s.track.duration_ms, s.track.no_position, s.rate), ("Band", Some(200_000), true, 1.0));
        let s = read("org.mpris.MediaPlayer2.x", &Properties::new(), &props(&[("Metadata", Variant::from(7_u32)), ("Position", Variant::from("soon"))]), 5.0);
        assert_eq!((s.track.title.as_str(), s.track.app_id.as_str(), s.rate), ("", "x", 0.0));
    }

    /// What the fake player was told.
    type Told = Arc<Mutex<Vec<String>>>;

    struct Fake(Told);

    #[interface(name = "org.mpris.MediaPlayer2.Player")]
    impl Fake {
        fn next(&self) {
            self.0.lock().unwrap().push("next".into());
        }
        fn set_position(&self, id: ObjectPath<'_>, at: i64) {
            self.0.lock().unwrap().push(format!("{id} {at}"));
        }
        #[zbus(property)]
        fn playback_status(&self) -> &str {
            "Playing"
        }
        #[zbus(property)]
        fn position(&self) -> i64 {
            if std::env::var_os("LYRICFLOW_FAKE").is_some() { 60_000_000 } else { 1_500_000 }
        }
        #[zbus(property)]
        fn metadata(&self) -> HashMap<&str, Variant<'_>> {
            // "Title;Artist;seconds" from docker/x11-smoke.sh, to have real lyrics on screen.
            let real = std::env::var("LYRICFLOW_FAKE").unwrap_or_default();
            let mut real = real.split(';').map(str::to_owned);
            let title = real.next().filter(|t| !t.is_empty()).unwrap_or_else(|| "Song".into());
            let artist = real.next().unwrap_or_else(|| "Band".into());
            let seconds: i64 = real.next().and_then(|n| n.parse().ok()).unwrap_or(200);
            HashMap::from([
                ("xesam:title", Variant::from(title)),
                ("xesam:artist", Variant::from(vec![artist])),
                ("mpris:length", Variant::from(seconds * 1_000_000)),
                ("mpris:trackid", Variant::from(ObjectPath::from_static_str_unchecked("/track/1"))),
            ])
        }
    }

    struct Root(&'static str);

    #[interface(name = "org.mpris.MediaPlayer2")]
    impl Root {
        #[zbus(property)]
        fn identity(&self) -> &str {
            self.0
        }
    }

    async fn next(events: &mut mpsc::Receiver<PlayerEvent>) -> PlayerEvent {
        tokio::time::timeout(Duration::from_secs(10), events.recv()).await.expect("an event").expect("still running")
    }

    /// Needs a bus of its own: `dbus-run-session -- cargo test -p lyricflow-core -- --ignored mpris`.
    #[tokio::test]
    #[ignore = "needs a session bus"]
    async fn mpris_player_is_followed_and_controlled() {
        let (events, mut got) = mpsc::channel(8);
        let (commands, rx) = mpsc::channel(8);
        tokio::spawn(Box::new(NowPlaying).run(events, rx));
        assert_eq!(next(&mut got).await, PlayerEvent::Nothing);

        let told = Told::default();
        let player = zbus::connection::Builder::session().serve_at(PATH, Root("Fake")).serve_at(PATH, Fake(told.clone()));
        let player = player.name("org.mpris.MediaPlayer2.fake").build().await.unwrap();

        loop {
            if let PlayerEvent::Playing { track, elapsed_ms, rate, .. } = next(&mut got).await {
                assert_eq!((track.title.as_str(), track.artist.as_str(), track.duration_ms, track.app_id.as_str()), ("Song", "Band", Some(200_000), "Fake"));
                assert_eq!((elapsed_ms, rate), (1500.0, 1.0));
                break;
            }
        }
        commands.send(PlayerCommand::Next).await.unwrap();
        commands.send(PlayerCommand::Seek(9000)).await.unwrap();
        tokio::time::sleep(Duration::from_millis(500)).await;
        assert_eq!(*told.lock().unwrap(), ["next", "/track/1 9000000"]);

        drop(player);
        while next(&mut got).await != PlayerEvent::Nothing {}
    }

    /// A music app for docker/x11-smoke.sh to look at; does nothing when run otherwise.
    #[tokio::test]
    #[ignore = "serves a player for a minute"]
    async fn serve_a_song_for_screenshots() {
        if std::env::var_os("LYRICFLOW_FAKE").is_none() {
            return;
        }
        let player = zbus::connection::Builder::session().serve_at(PATH, Root("spotify")).serve_at(PATH, Fake(Told::default()));
        let _player = player.name("org.mpris.MediaPlayer2.fake").build().await.unwrap();
        tokio::time::sleep(Duration::from_secs(60)).await;
    }
}
