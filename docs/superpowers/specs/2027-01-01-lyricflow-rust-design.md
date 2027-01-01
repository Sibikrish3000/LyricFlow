# LyricFlow in Rust: design

Status: approved by the owner. Date: 2027-01-01.

## Intent

Rewrite LyricFlow from Python to Rust. It notices whatever song the system is playing and shows its lyrics word by word, in an interactive terminal UI and in a transparent pop-over.

**Why:** the owner wants LyricFlow to reach the quality of aeri, Prism, Pano Scrobbler and Lyrimuse, with lyrics that genuinely *flow* in the terminal and on the desktop. The terminal UI and the pop-over matter equally. The engine should be something other people can build on.

## Goals

1. Play a song in any app that reports to the system's Now Playing; its lyrics appear without typing anything. (Browsers and unknown apps need a one-time OK; see Players.)
2. Word-by-word fill when a source has word timing, line-by-line otherwise, plain text as a last resort.
3. Romanization and translation under each line, each switched on or off separately.
4. `lyricflow` (CLI and TUI) and `lyricflow-gui` (pop-over and settings), both thin layers over one public engine.
5. Others can add a lyric source, a player or a front end without editing the engine.

## Non-goals

- Whisper or any speech recognition.
- The REST API, writing lyrics into audio files, batch-processing folders. These go away with the Python code.
- Playing music. It is a later project with its own design. The engine only leaves room for it (see Extension points). Two references for that project: drift (terminal YouTube Music player; drives `mpv`, gets streams with `yt-dlp`, needs no account) and aeri (plays natively in Rust, no outside programs). Until then, drift already reports to macOS Now Playing, so LyricFlow should be able to show lyrics beside it.
- Scrobbling, Discord status, notch/menu-bar/Touch Bar lyrics, loading plugins at run time, a background service.

## Anti-goals

- Highlighting that stutters, jumps or drifts from the song.
- Showing another song's lyrics confidently. No lyrics is better than wrong lyrics.
- An overlay that steals focus or blocks clicks.
- Noticeable CPU use while paused or idle.

## Constraints

- **Licence: GPL-3.0-only**, replacing MIT (owner's decision). Code is adapted from aeri, Prism, and possibly Lyrimuse, all GPL-3.0. Each adapted file names its origin, and a `THIRD_PARTY` file lists them, including mediaremote-adapter (BSD-3-Clause).
- **macOS first**, as it is the only platform available for testing. Linux (MPRIS) and Windows (SMTC) follow behind the same trait. Code outside the player modules and window tweaks stays portable.
- Since macOS 15.4 ordinary apps cannot read Now Playing. We bundle **mediaremote-adapter** (owner's decision), run through `/usr/bin/perl`.
- **The first version is installed from source by developers, with one command (owner's decision).** App bundle, signing, notarization and downloads are later work. Building the helper needs Apple's command line tools, and the README says so.
- Lyric services are unofficial and can change or vanish. No single one may be essential.

## Approaches considered

| Approach | Trade-off |
|---|---|
| **A. Shared engine library, two apps (chosen by the owner)** | Either app runs alone with identical behaviour. With both open, each detects songs separately. |
| B. Background service with two clients | Always in step, but there is a service to start, stop and debug. |
| C. Fork aeri | Polished animation at once, but it is a full music player that would have to be stripped down, and it has no TUI. |

## Structure

A Cargo workspace replacing the Python tree:

```
crates/lyricflow-core/   engine (library)
crates/lyricflow-cli/    binary `lyricflow`
crates/lyricflow-gui/    binary `lyricflow-gui`
crates/lyricflow-core/vendor/mediaremote-adapter/
```

Flow: player → track and position → cache or sources → match and choose → romanize/translate → state → front ends.

### Engine state

The engine runs on tokio and publishes one state value through a watch channel: current track, playback clock, chosen lyrics, extras (romanization and translation), and status (`Idle`, `NeedsPermission`, `Searching`, `Ready`, `NoLyrics`, `Offline`, `PlayerError`). Front ends read the state and send commands: re-search, pick a source, change offset, toggle extras, play/pause, next, previous, seek.

Lyrics appear as soon as they are found. Romanization and translation fill in afterwards and never delay them. When the track changes, work for the old track is cancelled, and late results for it are discarded.

### Playback clock

The helper reports an elapsed time, the moment it was measured, and the playback rate. Position is calculated as `elapsed + (now − measured) × rate`, so front ends can ask for it at any frame without polling. Small corrections are eased in; a seek or a jump over about 1 second is applied at once. Position never runs backwards from easing alone. There is a global offset and a per-song offset, since players and Bluetooth add delay.

### Players

`mediaremote-adapter stream` runs as a child process. If it dies it is restarted with increasing delays, and the user sees a clear message if it keeps failing. It must not outlive the app.

Browsers (YouTube and similar) often report titles such as `Artist - Song (Official Video)`. Before searching, titles are cleaned and the artist is split out where the pattern is clear. The original title is tried too.

**Which apps are looked up (owner's decision).** Known music apps work automatically. The first time a browser or unknown app plays something, LyricFlow asks once whether to allow it and remembers the answer per app. Nothing about that item is sent anywhere before the answer. The state for this is `NeedsPermission`; the TUI asks inline, the pop-over asks in a small prompt, and answers can be changed in settings. Script commands never prompt: they report the state and exit or keep waiting. `fetch` is an explicit request, so it needs no permission.

### Lyric sources

Tested on 2027-01-01 from the owner's network, with one song (Lemon, Kenshi Yonezu):

| Source | Result |
|---|---|
| LyricsPlus | Works, word timing |
| BiniLyrics | Works, word timing (redirects to `lrc.red`) |
| Unison | Works, word timing |
| LRCLIB | Works, line timing; says word timing exists |
| KuGou | Search works; word timing (KRC) not yet confirmed |
| NetEase | Search works; the song fetched had no lyrics |
| Better Lyrics | Needs an API key for songs it hasn't cached. Left out of the first version. |

The first version ships the first six. Musixmatch is left out: the old client depended on scraped tokens and hit captchas (see `summaries/MUSIXMATCH_CAPTCHA_ISSUE.md`). aeri's own proxy is never used, because it is for its official builds.

Sources are asked at the same time, each with a timeout of about 8 seconds. Every result is checked against the song's title, artist, length and version (live, remix, instrumental), following Prism's `SongMatch`. Results that don't match are rejected, with one exception.

**Right song, different length (owner's decision).** In a browser, when title, artist and version match but the length doesn't, the lyrics are shown without highlighting and marked "timing may be off". One key (or the menu-bar menu) turns the fill on, after which the timing can be nudged. Both choices are remembered for that song. Results that fully match always win over these.

Results that fully match rank by timing (word, line, plain), then match quality, then the user's source order. A good result is shown immediately; a clearly better one may replace it only within the first few seconds, so lyrics don't swap mid-song. A source the user picked by hand always wins for that song.

Formats to parse: TTML, LRC, enhanced LRC, LyricsPlus JSON, KRC, YRC. Word timings that are clearly bogus fall back to line timing.

### Romanization and translation

- Romanization supplied with the lyrics is used first. Japanese is done locally with lindera, adapted from aeri. Its dictionary (about 10.5 MB) is downloaded on first use and verified by SHA-256. Korean, Cyrillic and Greek are also done locally, adapted from Prism. Other scripts need an online service (Unison, then Google), which sends lyric text out, so they stay off until the user turns on online language services. That same switch covers translation. (Builder's call.)
- Translation uses Unison's service first (tested, works without a key), then Google's keyless endpoint (it returned 429 when tested, so it is only a fallback).
- Romanization is on by default. Translation is off by default, because it sends lyric text to an online service. Target language defaults to the system language.

### Storage

Standard per-user folders. Settings are one TOML file shared by both apps; each app notices when the other changes it. Toggles such as romanize and translate are saved settings, so pressing `r` in the TUI also changes the pop-over. Per-song choices (picked source, offset) are stored per song, and the other app picks them up within about a second. Both apps can write safely at the same time. (Builder's call.) Lyrics and extras are cached as one file per song, written atomically, so known songs work offline. "No lyrics" is remembered for only a day, and a network failure is never saved as "no lyrics". A damaged cache file is ignored and fetched again; a damaged settings file is kept and reported, never overwritten.

## Terminal

`lyricflow` opens the TUI. Built with ratatui. drift (GPL-3.0-or-later, also ratatui) is a reference for layout, keys and rendering tests.

```
 ♪ Lemon · Kenshi Yonezu                    1:12 / 4:15
   previous line, dimmed
 ▶ 夢ならば どれほど ░░░░░░░     fills as it is sung
   yume naraba dorehodo …
   If only it were a dream …
   next line, dimmed
 ━━━━━━━━━━━━●──────────────────────────  LyricsPlus · word
 space play  ←→ seek  r romanize  t translate  s source  ± timing  / search  ? help
```

- Scrolls to keep the current line centred. Scrolling by hand pauses following; a key resumes it. Enter on a line jumps the song there.
- `s` lists the sources found, with timing type. `/` searches by title and artist when detection is wrong.
- Handles double-width characters, resizing, small windows, 16-colour terminals and `NO_COLOR`. The terminal is always restored on exit or crash.
- Redraws about 30 times a second only while word-timed lyrics are playing, otherwise only on change.

Commands for scripts:

| Command | Does |
|---|---|
| `lyricflow now` | Prints the current song and line; `--json` |
| `lyricflow watch --json` | Streams state changes as JSON lines |
| `lyricflow fetch -t TITLE -a ARTIST [-o FILE]` | Gets lyrics as LRC; `--romanize`, `--translate LANG` |
| `lyricflow config` | Shows the settings path and values |

## Pop-over and settings

`lyricflow-gui`, built with egui/eframe. Lyrimuse's floating lyrics and settings are the visual reference.

**Overlay:** a transparent, borderless window above other windows, on every Space, without taking focus. It shows the current line with its fill, then any of romanization, translation and next line. Text has an outline or shadow so it is readable on any wallpaper, with an optional tinted background. Unlocked, it can be dragged and resized; locked, clicks pass through it. It remembers its position, and returns to a visible screen if a monitor is unplugged. It hides when paused or when there are no lyrics (both optional).

**Menu-bar icon:** show/hide, lock/unlock, romanize, translate, settings, quit. This is how a locked overlay is unlocked. No Dock icon while only the overlay is showing.

**Settings window:** a sidebar, and a live preview of the overlay above its options, as in Lyrimuse.

| Page | Options |
|---|---|
| Display | Font, size, sung/unsung/outline colours, background, width, lines shown, lock, hide rules |
| Lyrics | Source order and on/off, global offset |
| Language | Romanization, online language services, translation, target language |
| Apps | Which apps LyricFlow may look up |
| About | Version, licences, clear cache |

## Extension points

- `PlayerSource`: supplies tracks and position, accepts playback commands. A future built-in player is one more of these.
- `LyricSource`: takes a track, returns candidate lyrics.
- `Translator`: takes lines and a target language.

A builder lets a host program register its own, replace the defaults, and subscribe to state. The crate has documentation and one runnable example adding a custom source. Programs in other languages can use `lyricflow watch --json`. Its format carries a version number.

The first version is used from the Git repository. Publishing to crates.io, with compatibility promises, waits until both apps have proven the API. (Builder's call.)

Because the engine is GPL-3.0, apps that link it and are distributed must be GPL-compatible. Programs that only read the JSON stream are generally treated as separate works.

## Testing

- Unit tests with saved responses: each parser, matching (right song, cover, live, wrong length), title cleaning, clock (pause, seek, rate, easing), ranking, romanization.
- Engine tests with a fake player and fake sources: fast track changes, late results, offline, helper crash.
- TUI rendering tests on a fixed-size buffer, including Japanese text.
- Live source checks exist but run only on request, so a service outage does not fail the normal tests.
- By hand on macOS: Music, and a browser; overlay over full-screen apps, on several Spaces, locked and unlocked.

Done means: with Music playing, or an allowed browser playing a recording whose length matches, both apps show matching word-by-word lyrics that stay visually in time through pause, seek and track changes. A music video of a different length shows the "timing may be off" behaviour instead.

## Order of work

1. Workspace, licence, clock, parsers, matching.
2. macOS player, sources, cache, and the `now`, `watch` and `fetch` commands.
3. TUI.
4. Romanization and translation.
5. Overlay, then settings.
6. Extension example, README, removal of the Python code.

Linux and Windows follow as separate pieces of work. Work happens on a branch. The Python code is removed only once the Rust apps work; git history keeps it.

## Left to the builder

Crate choices beyond ratatui, egui/eframe, tokio and lindera; module layout; exact thresholds, key bindings and default colours; the cache file format; how the helper is built and located at run time.
