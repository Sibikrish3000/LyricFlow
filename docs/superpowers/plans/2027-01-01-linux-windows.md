# Linux and Windows Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** `lyricflow` and `lyricflow-gui` work on Windows and any Linux desktop.

**Architecture:** One new `PlayerSource` per system behind the existing trait. The pop-over keeps its drawing code and gains a second window backend (Wayland layer surface). Everything platform-specific sits behind `cfg(target_os)`.

**Tech Stack:** zbus (MPRIS), windows (SMTC), ksni (Linux tray), smithay-client-toolkit (layer shell), Docker for Linux builds and Windows cross-builds.

**Spec:** [2027-01-01-linux-windows-design.md](../specs/2027-01-01-linux-windows-design.md)

## Global Constraints

- macOS behaviour does not change; `cargo test --workspace` and clippy `-D warnings` stay clean there after every task.
- Rust 1.95, edition 2024. New dependencies are target-specific.
- Text from players is cleaned of control characters by the engine, as now.
- Local commits on `rust-rewrite` only. Nothing is pushed.
- What could not be run is reported as untested.

## Review Focus

- A player that quits while shown: the next one is shown, or "nothing is playing".
- A player with missing or oddly typed metadata (no artist list, length as signed or unsigned, no title): no crash, and no lookup without a title.
- Several players at once: a paused one never replaces a playing one.
- No session bus, no compositor, no tray host: a plain message or a degraded pop-over, never a crash.
- A saved monitor that is gone: the pop-over appears on another.

---

### Task 1: Linux build harness

**Files:** Create `docker/linux.Dockerfile`, `docker/run.sh` (runs a command in the image with the repo mounted and a named volume for `target/`).

- [ ] Image with Rust 1.95+, the libraries eframe and reqwest need, `dbus`, mingw-w64 and the `x86_64-pc-windows-gnu` target.
- [ ] `docker/run.sh cargo test --workspace` on the unchanged code. Expected: passes, or the first list of Linux compile errors to fix in the tasks that own them.
- [ ] Commit.

### Task 2: MPRIS player

**Files:** Create `crates/lyricflow-core/src/player/linux.rs`, `player/linux_tests.rs` if the fake player is large. Modify `player/mod.rs`, `model.rs`, `engine.rs`.

**Produces:** `pub struct NowPlaying` implementing `PlayerSource`; `Track::no_position: bool` (serde default), which makes `State::synced()` false.

- [ ] Failing engine test `without_a_position_the_lyrics_are_not_followed`: a track with `no_position` gets lyrics and `!state.synced()`.
- [ ] Failing unit tests for the pure parts: `choose(players) -> Option<name>` (playing beats paused; latest started wins; else the last shown), `app_id(desktop_entry, identity, bus_name)`, and metadata decoding from a `HashMap<String, OwnedValue>` with missing and mistyped entries.
- [ ] Implement with zbus; Linux music-app and browser lists in `mod.rs`.
- [ ] Test against a fake MPRIS player served with zbus under `dbus-run-session` in Docker: appears, pauses, seeks, receives Next, disappears.
- [ ] Commit.

### Task 3: Windows player

**Files:** Create `player/windows.rs`. Modify `player/mod.rs`.

**Produces:** `pub struct NowPlaying` for Windows.

- [ ] Unit tests for the pure parts: timeline ticks and last-updated time to `elapsed_ms`/`measured_ms`; all-zero timeline gives `no_position`.
- [ ] Implement with the `windows` crate; Windows app lists in `mod.rs`.
- [ ] `docker/run.sh cargo build --release --target x86_64-pc-windows-gnu`. Expected: both programs link. Commit.

### Task 4: Pop-over on Windows and X11/XWayland

**Files:** Modify `crates/lyricflow-gui/src/main.rs`, `Cargo.toml`. Create `src/tray.rs` (menu shared with `mac.rs`), `src/control.rs`.

**Produces:** `control::{Request::{Settings, Quit}, send(Request), pending() -> Option<Request>}` through a file in the data folder; `tray::Menu` with the same `clicked()`/`show()` on every system.

- [ ] Failing test: a request sent is read once.
- [ ] `--settings` and `--quit`, whether or not it is running.
- [ ] Tray: `tray-icon` on Windows and macOS, `ksni` on Linux; no tray host is only a warning.
- [ ] On X11 with no compositing manager, a solid background.
- [ ] Under Wayland without layer shell, ask winit for X11.
- [ ] Headless X server with a window manager and compositor in Docker: screenshot, drag, lock. Commit.

### Task 5: Layer-surface pop-over

**Files:** Create `crates/lyricflow-gui/src/layer.rs` (Linux only). Modify `main.rs`, `overlay.rs` only if drawing needs a seam; `settings.rs` in core and GUI for `overlay.monitor: Option<String>`.

**Consumes:** `overlay::{draw, size, visible}`, `control`.

**Produces:** `layer::available() -> bool`, `layer::run(engine) -> anyhow::Result<()>`; `--backend window|layer`.

- [ ] Failing tests for `margins(saved, size, output) -> (top, left)` (kept on the output) and output choice when the saved one is gone.
- [ ] Layer surface with transparent background, drag by margins, empty input region when locked, no keyboard; settings run as a second process.
- [ ] Headless Sway in Docker: screenshot shows the lyrics over a background; dragging and `--backend` checked. Commit.

### Task 6: README

**Files:** Modify `README.md` (or the new Rust README section).

- [ ] Per system: what to install, the one build command with its toolchain, what is untested, and what GNOME and uncompositing X11 can't do. Commit.
