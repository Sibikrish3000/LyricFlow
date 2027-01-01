# LyricFlow on Linux and Windows

## Intent

`lyricflow` and `lyricflow-gui` already work on macOS. This makes both work on Windows and on any Linux desktop or compositor, with the same features and the same settings file format. It extends the [main design](2027-01-01-lyricflow-rust-design.md).

## Goals

1. Detect what is playing and control it: MPRIS on Linux, System Media Transport Controls on Windows.
2. The terminal app works on both with no loss of features.
3. The pop-over floats above other windows, clicks pass through it when locked, and it can be dragged and stays where it is left, on Windows, X11, and Wayland compositors.
4. Each platform builds from source with one documented command.

## Non-goals

- AUR, Flatpak and MSI packages, and autostart. (CI, and `.deb`, `.tar.gz` and zip releases, were added later at the user's request: `.github/workflows`, `packaging`.)
- A GNOME Shell extension (approach C).
- Playing music.
- Staying above full-screen apps where the system does not allow it (GNOME on Wayland, exclusive full-screen games on Windows).

## Approaches

| | Wayland pop-over | Trade-off |
|---|---|---|
| **A (chosen)** | Layer-shell where the compositor has it, XWayland where it does not (GNOME) | Behaves properly on nearly all desktops; a second window backend to write |
| B | XWayland everywhere | Little code, but tiling compositors need manual rules |
| C | A plus a GNOME Shell extension | Best on GNOME, but a second thing to install and keep up with GNOME releases |

The user chose A.

## Design

### Players

Both implement the existing `PlayerSource` trait in `lyricflow-core/src/player/`.

**Linux (`zbus`, MPRIS).** Watches every `org.mpris.MediaPlayer2.*` name on the session bus. The one shown is the one playing; among several, the one that started most recently; with none playing, the last one shown. MPRIS does not announce position, so it is read on every change and `Seeked` signal, and every few seconds while playing. The app id is the player's `DesktopEntry`, else its `Identity`, else the bus name without the `.instance…` suffix: browsers and Electron apps often share a `chromium` bus name, and one "Always" must not cover several of them. `playerctld` is ignored, and so is a browser-integration player that repeats a browser already listed. Phone playback mirrored by KDE Connect counts as an unknown app, so it is asked about once. (Builder's call.)

**Windows (`windows` crate, SMTC).** Asks the system's current session for its media, playback and timeline four times a second. The position is corrected by how long ago the timeline was updated. The app id is the session's source app id.

Each platform gets its own list of music apps (looked up without asking) and browsers (ask once), as on macOS. When a player reports no position, there is no way to know the current line. The lyrics are treated as untimed: the terminal app shows them to scroll by hand, and the pop-over says they can't follow the song. (Builder's call.)

### Pop-over

Drawing and behaviour (`overlay.rs`) are shared. Two backends put it on screen:

- **Window** (the current eframe window): macOS, Windows, X11, and GNOME on Wayland through XWayland.
- **Layer surface** (new): Wayland compositors that offer `wlr-layer-shell`, such as KDE, Sway, Hyprland, niri and COSMIC. Anchored to the top left and placed by margins; dragging changes the margins; locking empties the input region; it never takes the keyboard. It remembers which monitor it was on and moves to another if that one is gone.

The backend is picked at start by asking the compositor what it offers. A command-line option forces one.

On GNOME the window backend may be covered by full-screen apps.

A layer surface belongs to one monitor. Dragging moves it within that monitor, and the monitor is chosen in the settings. The settings file gains an optional monitor name; files without it still load. On X11 without a compositor nothing can be see-through, so the pop-over gets a solid background, and the README says so. (Builder's calls.)

### Settings and tray

- `lyricflow-gui --settings` opens the settings whether or not the pop-over is running, and `lyricflow-gui --quit` stops it. A second launch tells the running one what was asked instead of just refusing. The pop-over still shows a sample line while the settings are open, so it can be placed. With a layer surface the settings window may be its own process sharing the settings file. (Builder's call.)
- Tray icon: `tray-icon` on Windows and macOS; `ksni` (StatusNotifierItem, no GTK) on Linux. Same menu everywhere.
- GNOME shows no tray icons without an extension, so `lyricflow-gui --settings` works everywhere, and everything in the menu is also in the settings.

### Elsewhere

- The macOS helper is built and shipped only on macOS.
- Fonts come from the system through `fontique`.
- The kitty width adjustment applies on Linux as it does on macOS.

## Testing

Only a Mac is available, with Docker.

| What | How | Proves |
|---|---|---|
| Linux build, tests, lint | Docker | It compiles and logic holds |
| MPRIS | A fake player on a session bus in Docker | Detection and control |
| Layer-shell pop-over | Headless Sway in Docker, with screenshots | Placement and drawing on a wlroots compositor |
| X11 pop-over | Headless X server with a window manager and compositor in Docker, with screenshots | Placement, drawing and transparency on that window manager only. Says nothing about XWayland under GNOME |
| Windows build | Cross-compiled in Docker (`x86_64-pc-windows-gnu`) | It compiles and links |

**Not provable here:** anything running on Windows, the MSVC build that a normal Windows Rust install uses, XWayland under GNOME, and the look and behaviour on real KDE, GNOME or Hyprland. These are reported as untested until someone tries them.

## Build order

1. Linux and Windows players, so that the CLI and terminal app work on both.
2. The window pop-over on Windows and X11/XWayland, with tray and settings.
3. The layer-surface pop-over.
4. README: what to install and how to build on each system, and what is known not to work.

## Left to the builder

How the layer surface is rendered (`smithay-client-toolkit` with egui on `wgpu` or `glow`), polling intervals, and the app lists.
