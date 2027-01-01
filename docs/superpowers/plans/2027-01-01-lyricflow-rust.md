# LyricFlow in Rust Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Replace the Python LyricFlow with a Rust engine, terminal app and pop-over that show word-by-word lyrics for whatever is playing.

**Architecture:** `lyricflow-core` detects the song, finds and parses lyrics, and publishes one `State` on a watch channel. `lyricflow` and `lyricflow-gui` only draw `State` and send `Command`s.

**Tech Stack:** Rust (edition 2024), tokio, reqwest, ratatui, eframe/egui, lindera, serde, toml, clap.

**Spec:** `docs/superpowers/specs/2027-01-01-lyricflow-rust-design.md`

**Execution:** Native: one session implements every task, then a fresh reviewer checks the whole branch. (The owner asked for the build to start with the plan.)

## Global Constraints

- Licence GPL-3.0-only. Adapted files name their origin in the header; `THIRD_PARTY.md` lists them.
- macOS first. Platform code only in `player/mac.rs` and GUI window setup.
- One-command install from source. Nothing may depend on the repository still being present after installing.
- No request about a browser's or unknown app's item before the user allows that app.
- Online romanization and translation only when `online_language` is on.
- Never use aeri's lyrics proxy or Musixmatch.
- A network failure is never stored as "no lyrics". "No lyrics" is stored for 24 hours.
- Test fixtures use invented lyrics, never real songs' text. Live tests are `#[ignore]`.
- Local commits on `rust-rewrite` only. Nothing is pushed.

## Review Focus

1. Track with no length (live stream, radio): searched and shown, never rejected for length. Task 3.
2. App opened while the song is already paused, with an old timestamp: position stays still. Task 2.
3. Same song on repeat: position returns to the start and lyrics restart without a new search. Task 6.
4. Title or artist in another script (米津玄師 / Kenshi Yonezu): accepted when the rest fits. Task 3.
5. A lyric line wider than the window, in Japanese: wraps without splitting a character, and the fill follows onto the next row. Task 7.

## Files

```
Cargo.toml                          workspace
crates/lyricflow-core/src/
  lib.rs model.rs clock.rs matching.rs
  parse/{mod,lrc,ttml,karaoke,lyricsplus}.rs
  player/{mod,mac}.rs
  sources/{mod,lyricsplus,bini,unison,lrclib,kugou,netease}.rs
  store.rs settings.rs engine.rs language.rs japanese.rs
crates/lyricflow-core/examples/custom_source.rs
crates/lyricflow-cli/src/{main,commands,tui,render}.rs
crates/lyricflow-gui/src/{main,overlay,settings_ui,tray}.rs
vendor/mediaremote-adapter/
```

---

### Task 1: Workspace, model and parsers

**Interfaces — Produces:**
- `Word { start_ms: i64, end_ms: i64, text: String }` (trailing space kept in `text`)
- `Line { start_ms: Option<i64>, end_ms: Option<i64>, text: String, words: Vec<Word>, background: Vec<Word>, romanized: Option<String>, translated: Option<String> }`
- `enum Timing { Plain, Line, Word }` (ordered), `Lyrics { source: String, lines: Vec<Line> }`, `Lyrics::timing()`
- `parse::{lrc, plain, ttml, yrc, krc, lyricsplus}(&str) -> Vec<Line>`, `parse::decode_krc(&str) -> Option<String>`, `parse::auto(&str) -> Vec<Line>`, `parse::tidy(Vec<Line>) -> Vec<Line>`, `parse::to_lrc(&[Line]) -> String`

- [ ] Workspace, GPL licence text, `THIRD_PARTY.md`, `.gitignore` entry for `target/`.
- [ ] Failing tests, one per format, asserting start, end and text of each word. Plus: LRC `[offset:+500]` moves lines 500 ms earlier; two stamps on one line give two lines; enhanced LRC keeps text before the first word stamp; TTML background vocals land in `background`, entities are decoded, `timing="None"` gives `Plain`; KRC offsets are relative to the line; credit lines are dropped; malformed input returns no lines and never panics.
- [ ] Failing tests for `tidy`: words outside their line, or every word the same length across most lines, lose word timing; all lines at 0:00 become plain.
- [ ] Implement, adapting Prism's `Lyrics.kt` and `WordTiming.kt`. TTML through a real XML parser. Tests pass. Commit.

### Task 2: Playback clock

**Produces:** `Clock { elapsed_ms: f64, measured_ms: f64, rate: f64, ease_ms: f64 }` (`measured_ms` is Unix time), `Clock::position(now_ms) -> i64`, `Clock::update(self, elapsed_ms, measured_ms, rate, now_ms) -> Clock`.

- [ ] Failing tests: advances at rate 1 and 2; rate 0 never moves however old the timestamp; a 300 ms correction eases over 500 ms and never goes backwards between frames; a jump over 1000 ms applies at once; never negative.
- [ ] Implement, pass, commit.

### Task 3: Titles and matching

**Produces:**
- `Track { title, artist, album: Option<String>, duration_ms: Option<u64>, app_id: String, browser: bool }`
- `matching::queries(&Track) -> Vec<Track>` (cleaned first, original last)
- `enum Fit { Full(f32), LengthOff(f32), No }`, `matching::fit(&Track, title: Option<&str>, artist: Option<&str>, duration_ms: Option<u64>) -> Fit`

- [ ] Failing tests: `Artist - Song (Official Video)` from a browser splits; a music app's `Song - Live` does not; feat./remaster ignored; live, remix, instrumental refused against the studio song and the reverse; other artist refused; 8 s tolerance; beyond it `LengthOff` for browsers, `No` otherwise; unknown length passes (Review Focus 1); other script passes with matching artist, or length within 2 s (Review Focus 4).
- [ ] Implement, adapting Prism's `SongMatch.kt`, pass, commit.

### Task 4: Player on macOS

**Produces:**
- `PlayerEvent::{Playing { track, elapsed_ms, measured_ms, rate }, Nothing, Error(String)}`
- `PlayerCommand::{PlayPause, Next, Previous, Seek(i64)}`
- `trait PlayerSource { fn run(self: Box<Self>, events: mpsc::Sender<PlayerEvent>, commands: mpsc::Receiver<PlayerCommand>) -> BoxFuture<'static, ()> }`
- `player::system() -> Box<dyn PlayerSource>`, `player::is_music_app(&str) -> bool`, `player::is_browser(&str) -> bool`

- [ ] `build.rs` compiles the vendored helper; library and script are embedded and written to the cache folder at run time, named by content hash.
- [ ] Failing tests for decoding helper output: full payload, empty payload, missing length, paused, unknown keys.
- [ ] Implement with restart delays 1, 2, 4 … 30 s, `kill_on_drop`, and an error after 3 failures in a row. Run it against the real system. Commit.

### Task 5: Sources

**Produces:**
- `trait LyricSource { fn name(&self) -> &str; async fn fetch(&self, http: &reqwest::Client, track: &Track) -> anyhow::Result<Vec<Found>> }`
- `Found { lyrics: Lyrics, fit: Fit }`, `sources::defaults() -> Vec<Arc<dyn LyricSource>>`
- `sources::rank(Vec<Found>, order: &[String]) -> Vec<Found>`

- [ ] Failing tests from saved, invented responses for each source: picks the matching hit, ignores the rest; empty answer gives `Ok(vec![])`; 429 and 5xx give `Err`.
- [ ] Failing tests for `rank`: full match beats length-off, then word > line > plain, then fit, then user order.
- [ ] Implement, pass, run the `#[ignore]` live test once per source in parallel. Commit.

### Task 6: Settings, cache and engine

**Produces:**
- `Settings` (TOML): `romanize: bool = true`, `translate: bool = false`, `online_language: bool = false`, `target_language: String`, `offset_ms: i64`, `sources: Vec<String>`, `disabled_sources: Vec<String>`, `apps: BTreeMap<String, bool>`, `overlay: Overlay`. `Settings::load(&Path)`, `Settings::update(&Path, impl FnOnce(&mut Settings))` under a file lock, unknown keys kept.
- `SongPrefs { source: Option<String>, offset_ms: i64, trust_timing: bool }`
- `State { track, clock, lyrics, sources: Vec<(String, Timing)>, status: Status, timing_off: bool, song: SongPrefs, settings: Settings }`
- `Status::{Idle, NeedsPermission, Searching, Ready, NoLyrics, Offline, PlayerError(String)}`
- `Command::{Allow(bool), Research, Search { title, artist }, PickSource(Option<String>), SongOffset(i64), TrustTiming(bool), Edit(Box<dyn FnOnce(&mut Settings) + Send>), Player(PlayerCommand)}`
- `Engine::builder().player(..).source(..).no_default_sources().translator(..).data_dir(..).start() -> Engine`; `engine.state() -> watch::Receiver<Arc<State>>`; `engine.send(Command)`

- [ ] Failing tests with a fake player, fake sources and a temporary folder: late results for the previous track are dropped; repeat keeps lyrics and restarts position (Review Focus 3); unknown app gives `NeedsPermission` and no source is called; failure of all sources gives `Offline` and stores nothing; a true miss is stored; cached song needs no source; picked source wins; damaged cache is refetched; damaged settings file is left as is and reported; two writers lose no change.
- [ ] Implement, pass, commit.
- [ ] `lyricflow now`, `watch --json` (`"version": 1`), `fetch`, `config`. Check each against real playback. Commit.

### Task 7: Terminal UI

**Produces:** `render::draw(frame, &State, &View, now_ms)`, pure except for the frame.

- [ ] Failing buffer tests: current line centred; fill is at the right cell halfway through a word; Japanese wraps whole characters and the fill continues on the next row (Review Focus 5); 20×5 window does not panic; `NO_COLOR` still distinguishes sung text; permission prompt, no lyrics, offline and timing-off messages.
- [ ] Implement keys from the spec, source list, search box, help. 30 fps only while word-timed lyrics play. Terminal restored on panic.
- [ ] Run it in a real terminal session. Commit.

### Task 8: Romanization and translation

**Produces:** `trait Translator { fn name(&self) -> &str; async fn translate(&self, http, lines: &[String], from: Option<&str>, to: &str) -> anyhow::Result<Vec<Extra>> }`, `Extra { romanized: Option<String>, translated: Option<String> }`, `language::fill(..)`.

- [ ] Failing tests: lyrics' own romanization kept; `online_language` off means no request; second translator used when the first fails; wrong number of lines back is an error; same-language translation is hidden. aeri's own romanization tests come with its file.
- [ ] Implement, adapting aeri's `japanese.rs` and `translate.rs`. Extras cached per target language and never delay lyrics. Commit.

### Task 9: Overlay and menu-bar icon

- [ ] Failing tests: saved position off every screen returns to a visible one; hide rules; fill position shared with the terminal through `Line::progress(ms)`.
- [ ] Transparent, always on top, on every Space, never takes focus, no Dock icon; click-through when locked; drag and resize when unlocked; permission prompt; menu-bar menu. Repaints only when something moves. Run and screenshot. Commit.

### Task 10: Settings window

- [ ] Sidebar pages Display (live preview), Lyrics, Language, Apps, About. Saves through `Command::Edit`. Run and screenshot. Commit.

### Task 11: Hand-over

- [ ] `examples/custom_source.rs`, crate docs, README (install, keys, JSON format, licence note for integrators).
- [ ] Remove the Python code, its tests and its documents only after every check below passes. Commit.
- [ ] `cargo test`, `cargo clippy -- -D warnings`, `cargo fmt --check`, release build, install from a clean copy. Fresh reviewer on the whole branch; fix what is real.
- [ ] By hand with the owner: Music and a browser, pause, seek, track change, full-screen app, several Spaces.
