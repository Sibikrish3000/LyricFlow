use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use reqwest::Client;
use tokio::sync::{mpsc, watch};
use tokio::task::{AbortHandle, JoinSet};
use tokio::time::Instant;

use crate::language::{self, Extra, Filled, Translator, Want};
use crate::matching::{self, Fit};
use crate::model::{Lyrics, Timing, Track, clean};
use crate::player::{self, PlayerCommand, PlayerEvent, PlayerSource};
use crate::settings::Settings;
use crate::sources::{self, Found, LyricSource, rank};
use crate::store::{SongPrefs, Store, song_key};
use crate::{Clock, now_ms};

/// Once lyrics have been up this long, better ones don't replace them mid-song.
const SETTLED: Duration = Duration::from_secs(5);
/// Between tries when everything failed.
const RETRY: Duration = Duration::from_secs(30);
/// Between tries when translating failed. The services are often busy.
const RETRY_LANGUAGE: Duration = Duration::from_secs(60);
/// How often files are checked for changes by another app.
const TICK: Duration = Duration::from_secs(1);

#[derive(Clone, Debug, Default, PartialEq)]
pub enum Status {
    /// Nothing is playing.
    #[default]
    Idle,
    /// An app LyricFlow doesn't know is playing. Answer with [`Command::Allow`].
    NeedsPermission,
    /// The user said not to look this app's titles up.
    AppOff,
    Searching,
    Ready,
    NoLyrics,
    /// No source could be reached. Tried again by itself.
    Offline,
    PlayerError(String),
}

/// Everything a front end shows.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    pub status: Status,
    pub track: Option<Track>,
    pub clock: Clock,
    pub lyrics: Option<Arc<Lyrics>>,
    /// Every source that has the song, best first.
    pub sources: Vec<(String, Timing)>,
    /// The song is another length than the lyrics' one. They aren't followed unless the
    /// user says so, see [`State::synced`].
    pub timing_off: bool,
    pub song: SongPrefs,
    pub settings: Settings,
    /// Something the user should know that doesn't stop lyrics.
    pub problem: Option<String>,
}

impl State {
    /// Where in the lyrics the song is, offsets included.
    pub fn lyric_ms(&self, now_ms: f64) -> i64 {
        self.clock.position(now_ms) - self.settings.offset_ms - self.song.offset_ms
    }

    /// Whether the lyrics should follow the song.
    pub fn synced(&self) -> bool {
        let followable = !self.track.as_ref().is_some_and(|t| t.no_position);
        followable && (!self.timing_off || self.song.trust_timing) && self.lyrics.as_ref().is_some_and(|l| l.timing() > Timing::Plain)
    }

    /// How long until the lyrics look different: zero while a word is being sung, `None` when
    /// nothing moves by itself.
    pub fn moves_in(&self, now_ms: f64) -> Option<Duration> {
        let lyrics = self.lyrics.as_ref().filter(|_| self.playing() && self.synced())?;
        let at = self.lyric_ms(now_ms);
        // Positions are whole milliseconds, rounded down: one more makes sure it has changed.
        lyrics.next_change(at).map(|next| if next == at { Duration::ZERO } else { Duration::from_secs_f64((next - at + 1) as f64 / self.clock.rate / 1000.0) })
    }

    pub fn playing(&self) -> bool {
        self.track.is_some() && self.clock.rate > 0.0
    }

    /// The command that plays from a line's start.
    pub fn seek_to(&self, line_ms: i64) -> Command {
        Command::Player(PlayerCommand::Seek((line_ms + self.settings.offset_ms + self.song.offset_ms).max(0)))
    }
}

pub enum Command {
    /// Whether the playing app's titles may be looked up, now and later.
    Allow(bool),
    /// Forget what is known about the song and ask again.
    Research,
    /// Look for this instead of what the player says.
    Search {
        title: String,
        artist: String,
    },
    /// Use a source for this song, or `None` for the best.
    PickSource(Option<String>),
    SongOffset(i64),
    TrustTiming(bool),
    Edit(Box<dyn FnOnce(&mut Settings) + Send>),
    ClearCache,
    Player(PlayerCommand),
}

impl Command {
    pub fn edit(change: impl FnOnce(&mut Settings) + Send + 'static) -> Self {
        Self::Edit(Box::new(change))
    }
}

/// Runs until dropped.
pub struct Engine {
    state: watch::Receiver<Arc<State>>,
    commands: mpsc::UnboundedSender<Command>,
    task: AbortHandle,
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl Engine {
    pub fn builder() -> Builder {
        Builder { player: None, sources: sources::defaults(), translators: language::defaults(), dir: None }
    }

    pub fn state(&self) -> watch::Receiver<Arc<State>> {
        self.state.clone()
    }

    pub fn send(&self, command: Command) {
        let _ = self.commands.send(command);
    }
}

pub struct Builder {
    player: Option<Box<dyn PlayerSource>>,
    sources: Vec<Arc<dyn LyricSource>>,
    translators: Vec<Arc<dyn Translator>>,
    dir: Option<PathBuf>,
}

impl Builder {
    /// Replaces the system's Now Playing.
    pub fn player(mut self, player: Box<dyn PlayerSource>) -> Self {
        self.player = Some(player);
        self
    }

    /// Adds a source.
    pub fn source(mut self, source: Arc<dyn LyricSource>) -> Self {
        self.sources.push(source);
        self
    }

    pub fn no_default_sources(mut self) -> Self {
        self.sources.clear();
        self
    }

    /// Adds a translator, asked before the built-in ones.
    pub fn translator(mut self, translator: Arc<dyn Translator>) -> Self {
        self.translators.insert(0, translator);
        self
    }

    pub fn no_default_translators(mut self) -> Self {
        self.translators.clear();
        self
    }

    /// Keeps settings, cache and choices here instead of sharing LyricFlow's.
    pub fn data_dir(mut self, dir: PathBuf) -> Self {
        self.dir = Some(dir);
        self
    }

    /// Starts the engine. Must be called inside a tokio runtime.
    pub fn start(self) -> anyhow::Result<Engine> {
        let (settings_path, store) = match self.dir {
            Some(d) => (d.join("settings.toml"), Store { cache: d.join("cache"), data: d }),
            None => {
                let dirs = crate::dirs()?;
                (Settings::default_path()?, Store { cache: dirs.cache_dir().into(), data: dirs.data_dir().into() })
            }
        };
        let (events_tx, events) = mpsc::channel(32);
        let (player, player_rx) = mpsc::channel(8);
        let (commands, commands_rx) = mpsc::unbounded_channel();
        let (out, state) = watch::channel(Arc::new(State::default()));
        let mut core = Core {
            state: State::default(),
            out,
            settings_seen: None,
            prefs_seen: None,
            settings_path,
            store,
            http: sources::client(),
            sources: self.sources,
            translators: self.translators,
            player,
            key: String::new(),
            search: None,
            found: Vec::new(),
            work: JoinSet::new(),
            extras_work: JoinSet::new(),
            failures: 0,
            waiting: 0,
            chosen: None,
            chosen_at: None,
            extras: None,
            retry_at: None,
            retry_language_at: None,
            settings_problem: None,
            language_problem: false,
        };
        core.read_settings();
        let run = self.player.unwrap_or_else(player::system).run(events_tx, player_rx);
        let task = tokio::spawn(async move {
            tokio::join!(run, core.run(events, commands_rx));
        });
        Ok(Engine { state, commands, task: task.abort_handle() })
    }
}

struct Core {
    state: State,
    out: watch::Sender<Arc<State>>,
    settings_path: PathBuf,
    settings_seen: Option<SystemTime>,
    prefs_seen: Option<SystemTime>,
    store: Store,
    http: Client,
    sources: Vec<Arc<dyn LyricSource>>,
    translators: Vec<Arc<dyn Translator>>,
    player: mpsc::Sender<PlayerCommand>,
    /// The song's, for the store.
    key: String,
    /// What the user typed to look for, for this song.
    search: Option<Track>,
    found: Vec<Found>,
    /// Sources being asked. Emptied when the song changes, so nothing late gets through.
    work: JoinSet<anyhow::Result<Vec<Found>>>,
    extras_work: JoinSet<Filled>,
    failures: usize,
    waiting: usize,
    chosen: Option<Found>,
    chosen_at: Option<Instant>,
    extras: Option<Vec<Extra>>,
    retry_at: Option<Instant>,
    retry_language_at: Option<Instant>,
    settings_problem: Option<String>,
    language_problem: bool,
}

fn modified(path: &std::path::Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

/// A player may fill in a song's details after naming it; a length a little off is the same.
fn same_song(a: &Track, b: &Track) -> bool {
    let length = match (a.duration_ms, b.duration_ms) {
        (Some(x), Some(y)) => x.abs_diff(y) <= 2000,
        (x, y) => x == y,
    };
    a.title == b.title && a.artist == b.artist && a.app_id == b.app_id && length
}

impl Core {
    async fn run(mut self, mut events: mpsc::Receiver<PlayerEvent>, mut commands: mpsc::UnboundedReceiver<Command>) {
        let mut tick = tokio::time::interval(TICK);
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            self.publish();
            tokio::select! {
                Some(e) = events.recv() => self.player_event(e),
                Some(c) = commands.recv() => self.command(c).await,
                Some(r) = self.work.join_next() => self.source_done(r.unwrap_or_else(|e| Err(e.into()))),
                Some(Ok(f)) = self.extras_work.join_next() => self.extras_done(f),
                _ = tick.tick() => self.tick(),
            }
        }
    }

    fn publish(&mut self) {
        let busy = self.language_problem.then(|| "Some translation or romanization is unavailable right now. Trying again shortly.".to_owned());
        self.state.problem = self.settings_problem.clone().or(busy);
        self.out.send_if_modified(|old| {
            let changed = **old != self.state;
            if changed {
                *old = Arc::new(self.state.clone());
            }
            changed
        });
    }

    fn player_event(&mut self, event: PlayerEvent) {
        match event {
            PlayerEvent::Playing { mut track, elapsed_ms, measured_ms, rate } => {
                clean(&mut track.title);
                clean(&mut track.artist);
                if self.state.track.as_ref().is_some_and(|t| same_song(t, &track)) {
                    self.state.clock = self.state.clock.update(elapsed_ms, measured_ms, rate, now_ms());
                } else {
                    self.state.clock = Clock::new(elapsed_ms, measured_ms, rate);
                    self.new_song(Some(track));
                }
            }
            PlayerEvent::Nothing => self.new_song(None),
            PlayerEvent::Error(e) => {
                self.new_song(None);
                self.state.status = Status::PlayerError(e);
            }
        }
    }

    fn new_song(&mut self, track: Option<Track>) {
        self.key = track.as_ref().map(song_key).unwrap_or_default();
        self.state.song = track.as_ref().map(|_| self.store.prefs(&self.key)).unwrap_or_default();
        self.prefs_seen = modified(&self.store.prefs_path(&self.key));
        self.state.track = track;
        self.search = None;
        self.look_up();
    }

    fn forget_lyrics(&mut self) {
        self.work = JoinSet::new();
        self.extras_work = JoinSet::new();
        self.found.clear();
        self.chosen = None;
        self.chosen_at = None;
        self.extras = None;
        self.retry_at = None;
        self.retry_language_at = None;
        self.language_problem = false;
        self.state.lyrics = None;
        self.state.sources.clear();
        self.state.timing_off = false;
    }

    /// Starts over for the current song: permission, then the cache, then the sources.
    fn look_up(&mut self) {
        self.forget_lyrics();
        let Some(track) = &self.state.track else {
            self.state.status = Status::Idle;
            return;
        };
        let allowed = self.state.settings.apps.get(&track.app_id).copied().or(player::is_music_app(&track.app_id).then_some(true));
        match allowed {
            None => self.state.status = Status::NeedsPermission,
            Some(false) => self.state.status = Status::AppOff,
            Some(true) => {
                if let Some(e) = self.store.lyrics(&self.key, now_ms()) {
                    self.found = e.found;
                    self.choose(false);
                    if e.complete {
                        self.settle_status();
                        return;
                    }
                }
                self.ask_sources();
            }
        }
    }

    fn ask_sources(&mut self) {
        let Some(track) = &self.state.track else { return };
        let queries = match &self.search {
            Some(t) => vec![t.clone()],
            None => matching::queries(track),
        };
        self.work = JoinSet::new();
        self.failures = 0;
        self.retry_at = None;
        for s in self.sources.iter().filter(|s| !self.state.settings.disabled_sources.iter().any(|d| d == s.name())) {
            let (s, http, queries) = (s.clone(), self.http.clone(), queries.clone());
            self.work.spawn(async move { sources::ask(s.as_ref(), &http, &queries).await });
        }
        self.waiting = self.work.len();
        self.settle_status();
    }

    fn source_done(&mut self, result: anyhow::Result<Vec<Found>>) {
        match result {
            Ok(f) => {
                // Over what the cache had from the same source.
                self.found.retain(|old| !f.iter().any(|n| n.lyrics.source == old.lyrics.source));
                self.found.extend(f.into_iter().filter(|f| f.fit != Fit::No));
                self.choose(false);
            }
            Err(_) => self.failures += 1,
        }
        if self.work.is_empty() && (self.failures == 0 || !self.found.is_empty()) {
            self.store.save_lyrics(&self.key, &self.found, self.failures == 0, now_ms());
        }
        self.settle_status();
    }

    fn settle_status(&mut self) {
        self.state.status = if self.chosen.is_some() {
            Status::Ready
        } else if !self.work.is_empty() {
            Status::Searching
        } else if self.waiting > 0 && self.failures == self.waiting {
            self.retry_at = Some(Instant::now() + RETRY);
            Status::Offline
        } else {
            Status::NoLyrics
        };
    }

    /// Picks what to show from what was found. `force` also replaces lyrics that have been
    /// up for a while.
    fn choose(&mut self, force: bool) {
        let Some(track) = &self.state.track else { return };
        let settings = &self.state.settings;
        // The user's order, then the order the sources were added in.
        let order: Vec<String> = settings.sources.iter().cloned().chain(self.sources.iter().map(|s| s.name().to_owned())).collect();
        let usable = self.found.iter().filter(|f| !settings.disabled_sources.contains(&f.lyrics.source)).cloned().collect();
        let ranked = rank(usable, &order, track);
        self.state.sources = ranked.iter().map(|f| (f.lyrics.source.clone(), f.lyrics.timing())).collect();
        let named = |name: &str| ranked.iter().find(|f| f.lyrics.source == name);
        let settled = !force && self.chosen_at.is_some_and(|t| t.elapsed() > SETTLED);
        let current = self.chosen.as_ref().filter(|_| settled).and_then(|c| named(&c.lyrics.source));
        let next = self.state.song.source.as_deref().and_then(named).or(current).or(ranked.first()).cloned();
        let same = match (&self.chosen, &next) {
            (Some(a), Some(b)) => a.lyrics == b.lyrics,
            (None, None) => true,
            _ => false,
        };
        self.state.timing_off = next.as_ref().is_some_and(|f| matches!(f.fit, Fit::LengthOff(_)));
        self.chosen = next;
        if !same {
            self.chosen_at = self.chosen.as_ref().map(|_| Instant::now());
            self.extras = None;
            self.ask_extras();
        }
        self.show();
    }

    /// The chosen lyrics with what goes under each line.
    fn show(&mut self) {
        let s = &self.state.settings;
        self.state.lyrics = self.chosen.as_ref().map(|f| {
            let mut l = f.lyrics.clone();
            language::apply(&mut l.lines, self.extras.as_deref().unwrap_or_default(), s.romanize, s.translate);
            Arc::new(l)
        });
    }

    fn ask_extras(&mut self) {
        self.extras_work = JoinSet::new();
        self.retry_language_at = None;
        self.language_problem = false;
        let s = &self.state.settings;
        let want = Want { romanize: s.romanize, translate: s.translate, online: s.online_language, to: s.target_language.clone() };
        let Some(chosen) = self.chosen.as_ref().filter(|_| want.romanize || want.translate) else { return };
        let (http, store, translators, lines) = (self.http.clone(), self.store.clone(), self.translators.clone(), chosen.lyrics.lines.clone());
        self.extras_work.spawn(async move {
            let texts: Vec<String> = lines.iter().map(|l| l.text.clone()).collect();
            // The number is raised when the same wish gives something else.
            let named = format!("2 {want:?}");
            if let Some(extras) = store.extras(&texts, &named) {
                return Filled { extras, complete: true };
            }
            let filled = language::fill(&http, &store.data, &translators, &lines, &want).await;
            if filled.complete {
                store.save_extras(&texts, &named, &filled.extras);
            }
            filled
        });
    }

    fn extras_done(&mut self, filled: Filled) {
        self.extras = Some(filled.extras);
        if !filled.complete {
            self.retry_language_at = Some(Instant::now() + RETRY_LANGUAGE);
            self.language_problem = self.state.settings.online_language;
        }
        self.show();
    }

    fn save_prefs(&mut self) {
        if self.state.track.is_some() {
            self.store.save_prefs(&self.key, &self.state.song);
            self.prefs_seen = modified(&self.store.prefs_path(&self.key));
        }
    }

    async fn command(&mut self, command: Command) {
        match command {
            Command::Allow(yes) => {
                if let Some(app) = self.state.track.as_ref().map(|t| t.app_id.clone()) {
                    self.edit(move |s| s.apps.extend([(app, yes)]));
                }
            }
            Command::Research | Command::Search { .. } => {
                // Neither may get around the question whether this app is looked up.
                if matches!(self.state.status, Status::NeedsPermission | Status::AppOff | Status::Idle | Status::PlayerError(_)) {
                    return;
                }
                self.search = match (command, &self.state.track) {
                    // As for a video: another length is fine, as the user is looking at it.
                    (Command::Search { title, artist }, Some(t)) => Some(Track { title, artist, album: None, browser: true, ..t.clone() }),
                    _ => None,
                };
                self.state.song.source = None;
                self.save_prefs();
                self.forget_lyrics();
                self.ask_sources();
            }
            Command::PickSource(name) => {
                self.state.song.source = name;
                self.save_prefs();
                self.choose(true);
            }
            Command::SongOffset(ms) => {
                self.state.song.offset_ms = ms;
                self.save_prefs();
            }
            Command::TrustTiming(yes) => {
                self.state.song.trust_timing = yes;
                self.save_prefs();
            }
            Command::Edit(change) => self.edit(change),
            Command::ClearCache => self.store.clear(),
            Command::Player(c) => {
                let _ = self.player.try_send(c);
            }
        }
    }

    fn edit(&mut self, change: impl FnOnce(&mut Settings)) {
        match Settings::update(&self.settings_path, change) {
            Ok(s) => {
                self.settings_seen = modified(&self.settings_path);
                self.settings_problem = None;
                self.apply_settings(s);
            }
            Err(e) => self.settings_problem = Some(format!("Settings weren't saved: {e:#}")),
        }
    }

    fn read_settings(&mut self) {
        self.settings_seen = modified(&self.settings_path);
        match Settings::load(&self.settings_path) {
            Ok(s) => {
                self.settings_problem = None;
                self.apply_settings(s);
            }
            Err(e) => self.settings_problem = Some(format!("{e:#}")),
        }
    }

    fn apply_settings(&mut self, next: Settings) {
        let old = std::mem::replace(&mut self.state.settings, next);
        let new = &self.state.settings;
        let app = self.state.track.as_ref().map(|t| &t.app_id);
        let app_changed = app.is_some_and(|a| old.apps.get(a) != new.apps.get(a));
        let language = |s: &Settings| (s.romanize, s.translate, s.online_language, s.target_language.clone());
        let language_changed = language(&old) != language(new);
        let sources_changed = (&old.sources, &old.disabled_sources) != (&new.sources, &new.disabled_sources);
        if app_changed {
            self.look_up();
            return;
        }
        if language_changed {
            self.ask_extras();
            self.show();
        }
        if sources_changed && self.chosen.is_some() {
            self.choose(true);
        }
    }

    fn tick(&mut self) {
        if modified(&self.settings_path) != self.settings_seen {
            self.read_settings();
        }
        if self.state.track.is_some() {
            let seen = modified(&self.store.prefs_path(&self.key));
            if seen != self.prefs_seen {
                self.prefs_seen = seen;
                self.state.song = self.store.prefs(&self.key);
                if self.chosen.is_some() {
                    self.choose(true);
                }
            }
        }
        let due = |t: &mut Option<Instant>| t.take_if(|t| *t <= Instant::now()).is_some();
        if due(&mut self.retry_at) {
            self.ask_sources();
        }
        if due(&mut self.retry_language_at) {
            self.ask_extras();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use async_trait::async_trait;
    use futures_util::future::BoxFuture;

    use super::*;
    use crate::parse;

    struct FakePlayer(mpsc::Receiver<PlayerEvent>);

    impl PlayerSource for FakePlayer {
        fn run(mut self: Box<Self>, events: mpsc::Sender<PlayerEvent>, _: mpsc::Receiver<PlayerCommand>) -> BoxFuture<'static, ()> {
            Box::pin(async move {
                while let Some(e) = self.0.recv().await {
                    let _ = events.send(e).await;
                }
                std::future::pending().await
            })
        }
    }

    type Answer = Box<dyn Fn(&Track) -> anyhow::Result<Option<(&'static str, Fit)>> + Send + Sync>;

    struct FakeSource {
        name: &'static str,
        asked: AtomicUsize,
        delay: Mutex<Duration>,
        answer: Answer,
    }

    #[async_trait]
    impl LyricSource for FakeSource {
        fn name(&self) -> &str {
            self.name
        }
        async fn fetch(&self, _: &Client, track: &Track) -> anyhow::Result<Vec<Found>> {
            self.asked.fetch_add(1, Ordering::SeqCst);
            let delay = *self.delay.lock().unwrap();
            tokio::time::sleep(delay).await;
            let found = (self.answer)(track)?;
            Ok(found.and_then(|(text, fit)| Found::new(self.name, parse::auto(text), fit, true)).into_iter().collect())
        }
    }

    const LINE: &str = "[00:01.00]by line";
    const WORD: &str = "[00:01.00]<00:01.00>by <00:01.30>word<00:02.00>";

    fn source(name: &'static str, answer: impl Fn(&Track) -> anyhow::Result<Option<(&'static str, Fit)>> + Send + Sync + 'static) -> Arc<FakeSource> {
        Arc::new(FakeSource { name, asked: AtomicUsize::new(0), delay: Mutex::new(Duration::ZERO), answer: Box::new(answer) })
    }

    struct Rig {
        engine: Engine,
        player: mpsc::Sender<PlayerEvent>,
        state: watch::Receiver<Arc<State>>,
    }

    fn rig(dir: &Path, sources: &[Arc<FakeSource>]) -> Rig {
        let (player, rx) = mpsc::channel(8);
        let mut b = Engine::builder().player(Box::new(FakePlayer(rx))).no_default_sources().no_default_translators().data_dir(dir.into());
        for s in sources {
            b = b.source(s.clone());
        }
        let engine = b.start().unwrap();
        Rig { state: engine.state(), engine, player }
    }

    impl Rig {
        async fn play(&self, title: &str, app: &str, elapsed_ms: f64) {
            let track =
                Track { title: title.into(), artist: "Nola Reyes".into(), duration_ms: Some(200_000), app_id: app.into(), browser: player::is_browser(app), ..Default::default() };
            self.player.send(PlayerEvent::Playing { track, elapsed_ms, measured_ms: now_ms(), rate: 1.0 }).await.unwrap();
        }

        async fn until(&mut self, what: &str, test: impl Fn(&State) -> bool) -> Arc<State> {
            let waited = tokio::time::timeout(Duration::from_secs(5), self.state.wait_for(|s| test(s))).await;
            waited.unwrap_or_else(|_| panic!("never: {what}")).unwrap().clone()
        }
    }

    const MUSIC: &str = "com.apple.Music";

    fn text(s: &State) -> Option<&str> {
        s.lyrics.as_ref().map(|l| l.lines[0].text.as_str())
    }

    #[tokio::test]
    async fn the_best_source_wins_and_the_cache_answers_next_time() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = (source("a", |_| Ok(Some((LINE, Fit::Full(3.0))))), source("b", |_| Ok(Some((WORD, Fit::Full(3.0))))));
        let mut r = rig(dir.path(), &[a.clone(), b.clone()]);
        r.play("One", MUSIC, 0.0).await;
        let s = r.until("both", |s| s.sources.len() == 2).await;
        assert_eq!((text(&s), &s.status), (Some("by word"), &Status::Ready));
        tokio::time::sleep(Duration::from_millis(50)).await;
        drop(r);
        let mut r = rig(dir.path(), &[a.clone(), b.clone()]);
        r.play("One", MUSIC, 0.0).await;
        r.until("cached", |s| text(s) == Some("by word")).await;
        assert_eq!((a.asked.load(Ordering::SeqCst), b.asked.load(Ordering::SeqCst)), (1, 1));
    }

    #[tokio::test]
    async fn without_a_position_the_lyrics_are_not_followed() {
        let dir = tempfile::tempdir().unwrap();
        let mut r = rig(dir.path(), &[source("a", |_| Ok(Some((WORD, Fit::Full(3.0)))))]);
        let track = Track { title: "One".into(), artist: "Nola Reyes".into(), app_id: MUSIC.into(), no_position: true, ..Default::default() };
        r.player.send(PlayerEvent::Playing { track, elapsed_ms: 0.0, measured_ms: now_ms(), rate: 1.0 }).await.unwrap();
        let s = r.until("lyrics", |s| s.status == Status::Ready).await;
        assert!(!s.synced());
    }

    #[tokio::test]
    async fn late_answers_for_the_last_song_are_dropped() {
        let dir = tempfile::tempdir().unwrap();
        let a = source("a", |t| Ok((t.title == "Slow").then_some((WORD, Fit::Full(3.0)))));
        *a.delay.lock().unwrap() = Duration::from_millis(300);
        let mut r = rig(dir.path(), std::slice::from_ref(&a));
        r.play("Slow", MUSIC, 0.0).await;
        r.until("searching", |s| s.status == Status::Searching).await;
        *a.delay.lock().unwrap() = Duration::ZERO;
        r.play("Quick", MUSIC, 0.0).await;
        r.until("no lyrics", |s| s.status == Status::NoLyrics).await;
        tokio::time::sleep(Duration::from_millis(500)).await;
        assert_eq!(text(&r.state.borrow()), None);
    }

    #[tokio::test]
    async fn repeat_restarts_without_asking_again() {
        let dir = tempfile::tempdir().unwrap();
        let a = source("a", |_| Ok(Some((WORD, Fit::Full(3.0)))));
        let mut r = rig(dir.path(), std::slice::from_ref(&a));
        r.play("One", MUSIC, 190_000.0).await;
        r.until("ready", |s| s.status == Status::Ready).await;
        r.play("One", MUSIC, 0.0).await;
        let s = r.until("restarted", |s| s.clock.position(now_ms()) < 5000).await;
        assert!(s.lyrics.is_some());
        assert_eq!(a.asked.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn an_unknown_app_is_asked_about_first() {
        let dir = tempfile::tempdir().unwrap();
        let a = source("a", |_| Ok(Some((WORD, Fit::Full(3.0)))));
        let mut r = rig(dir.path(), std::slice::from_ref(&a));
        r.play("Secret lecture", "com.google.Chrome", 0.0).await;
        r.until("question", |s| s.status == Status::NeedsPermission).await;
        r.engine.send(Command::Research);
        r.engine.send(Command::Search { title: "x".into(), artist: "y".into() });
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(a.asked.load(Ordering::SeqCst), 0);
        r.engine.send(Command::Allow(false));
        r.until("off", |s| s.status == Status::AppOff).await;
        assert_eq!(a.asked.load(Ordering::SeqCst), 0);
        r.engine.send(Command::Allow(true));
        r.until("ready", |s| s.status == Status::Ready).await;
        assert!(Settings::load(&dir.path().join("settings.toml")).unwrap().apps["com.google.Chrome"]);
    }

    #[tokio::test]
    async fn failures_are_offline_and_not_remembered() {
        let dir = tempfile::tempdir().unwrap();
        let a = source("a", |_| anyhow::bail!("no network"));
        let mut r = rig(dir.path(), std::slice::from_ref(&a));
        r.play("One", MUSIC, 0.0).await;
        r.until("offline", |s| s.status == Status::Offline).await;
        assert!(!dir.path().join("cache/lyrics").exists());
        drop(r);
        let b = source("b", |_| Ok(None));
        let mut r = rig(dir.path(), std::slice::from_ref(&b));
        r.play("One", MUSIC, 0.0).await;
        r.until("none", |s| s.status == Status::NoLyrics).await;
        r.play("Two", MUSIC, 0.0).await;
        r.until("two", |s| s.track.as_ref().is_some_and(|t| t.title == "Two") && s.status == Status::NoLyrics).await;
        r.play("One", MUSIC, 0.0).await;
        r.until("one", |s| s.track.as_ref().is_some_and(|t| t.title == "One") && s.status == Status::NoLyrics).await;
        assert_eq!(b.asked.load(Ordering::SeqCst), 2, "a true miss is remembered");
    }

    #[tokio::test]
    async fn a_picked_source_stays_picked() {
        let dir = tempfile::tempdir().unwrap();
        let sources = [source("a", |_| Ok(Some((LINE, Fit::Full(3.0))))), source("b", |_| Ok(Some((WORD, Fit::Full(3.0)))))];
        let mut r = rig(dir.path(), &sources);
        r.play("One", MUSIC, 0.0).await;
        r.until("both", |s| s.sources.len() == 2).await;
        r.engine.send(Command::PickSource(Some("a".into())));
        r.until("picked", |s| text(s) == Some("by line")).await;
        r.play("Two", MUSIC, 0.0).await;
        r.until("best again", |s| text(s) == Some("by word")).await;
        r.play("One", MUSIC, 0.0).await;
        r.until("still picked", |s| text(s) == Some("by line")).await;
    }

    #[tokio::test]
    async fn a_video_of_another_length_waits_for_the_user() {
        let dir = tempfile::tempdir().unwrap();
        let mut r = rig(dir.path(), &[source("a", |_| Ok(Some((WORD, Fit::LengthOff(3.0)))))]);
        r.play("One", "com.google.Chrome", 0.0).await;
        r.until("question", |s| s.status == Status::NeedsPermission).await;
        r.engine.send(Command::Allow(true));
        let s = r.until("ready", |s| s.status == Status::Ready).await;
        assert!(s.timing_off && !s.synced());
        r.engine.send(Command::TrustTiming(true));
        r.engine.send(Command::SongOffset(4000));
        let s = r.until("trusted", |s| s.song.offset_ms == 4000).await;
        assert!(s.synced());
        assert_eq!(s.lyric_ms(s.clock.measured_ms), -4000);
    }

    #[tokio::test]
    async fn another_apps_changes_are_picked_up() {
        let dir = tempfile::tempdir().unwrap();
        let sources = [source("a", |_| Ok(Some((LINE, Fit::Full(3.0))))), source("b", |_| Ok(Some((WORD, Fit::Full(3.0)))))];
        let (mut one, mut two) = (rig(dir.path(), &sources), rig(dir.path(), &sources));
        for r in [&mut one, &mut two] {
            r.play("One", MUSIC, 0.0).await;
            r.until("both", |s| s.sources.len() == 2).await;
        }
        one.engine.send(Command::edit(|s| s.romanize = false));
        one.engine.send(Command::PickSource(Some("a".into())));
        two.until("the same", |s| !s.settings.romanize && text(s) == Some("by line")).await;
    }

    #[tokio::test]
    async fn damaged_settings_are_reported_and_kept() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        std::fs::write(&path, "romanize = maybe").unwrap();
        let mut r = rig(dir.path(), &[source("a", |_| Ok(Some((WORD, Fit::Full(3.0)))))]);
        r.play("One", MUSIC, 0.0).await;
        r.until("lyrics and a word about it", |s| s.status == Status::Ready && s.problem.is_some()).await;
        r.engine.send(Command::edit(|s| s.translate = true));
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "romanize = maybe");
    }
}
