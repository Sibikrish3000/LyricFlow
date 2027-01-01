<img src="packaging/icons/lyricflow.svg" width="96" alt="">

# LyricFlow

Word-by-word lyrics for whatever your computer is playing, in the terminal or floating over your desktop. Written in Rust.

- **Follows your player:** it reads the system's "now playing" information, so there is nothing to connect.
- **Two apps:** `lyricflow` (terminal) and `lyricflow-gui` (a see-through pop-over with a settings window).
- **Romanization and translation:** Japanese, Korean, Cyrillic and Greek are romanized on your computer. Translation and other scripts use online services, and are off until you turn them on.

## Install

Packages are on the [releases page](https://github.com/Sibikrish3000/LyricFlow/releases):

| System | Download | Install |
|---|---|---|
| macOS (Intel and Apple silicon) | `.dmg` | drag LyricFlow to Applications. It isn't notarized, so allow it once: `xattr -dr com.apple.quarantine /Applications/LyricFlow.app` |
| Windows | `-setup.exe`, or `.zip` to run without installing | run it. SmartScreen warns, since it isn't signed |
| Debian, Ubuntu | `.deb` | `sudo apt install ./lyricflow_*.deb` |
| Fedora, openSUSE | `.rpm` | `sudo dnf install ./lyricflow-*.rpm` |
| Arch | `PKGBUILD`, in the package-manager files | `makepkg -si` |
| Other Linux | `.tar.gz` | unpack, and put the two programs on your `PATH` |

Homebrew, winget and the AUR don't list LyricFlow yet. Each release includes the files for submitting it.

## Build from source

With Rust 1.95 or newer:

```sh
git clone https://github.com/Sibikrish3000/LyricFlow.git
cd LyricFlow
cargo build --release
```

The two programs are in `target/release/`.

| System | Needed first |
|---|---|
| macOS | Apple's command line tools: `xcode-select --install` |
| Windows | Rust with the Visual Studio build tools |
| Debian, Ubuntu | `sudo apt install pkg-config libssl-dev libdbus-1-dev libxkbcommon-dev libwayland-dev libgl1-mesa-dev libfontconfig1-dev` |

## Terminal app

```sh
lyricflow              # the terminal UI
lyricflow now          # the song playing and the line being sung
lyricflow watch        # each line as it is sung (--json for other programs)
lyricflow fetch -t "Lemon" -a "Kenshi Yonezu" --romanize   # a song's lyrics as LRC
lyricflow config       # where the settings are and what they say
```

| Key | Does |
|---|---|
| `space`, `n`, `p` | pause or play, next, previous |
| `←` `→` | seek |
| `↑` `↓`, then `Enter` | scroll, then play from that line (`Esc` goes back to following) |
| `r`, `t` | romanization, translation |
| `+` `-` `0` | shift this song's timing, or reset it |
| `s`, `/` | choose the lyrics source, search by hand |
| `,` | settings: themes, layout, sources, language, apps |
| `q` | quit |

## Pop-over

```sh
lyricflow-gui              # start it
lyricflow-gui --settings   # open its settings
lyricflow-gui --quit       # stop it
```

Drag the lyrics to move them, or their right edge to change the width. Lock them from the tray or menu-bar icon (or in the settings) to let clicks through.

### Linux desktops

| Desktop | How it is shown |
|---|---|
| X11 | an ordinary window. Without a compositor it has a solid background |
| KDE, Sway, Hyprland, niri, COSMIC (Wayland) | a layer surface, chosen automatically |
| GNOME (Wayland) | through XWayland. Full-screen apps may cover it |

`--backend window` or `--backend layer` overrides the choice. GNOME shows no tray icons by default: use `--settings` and `--quit`. With a layer surface, pick the monitor in the settings.

### How well tested

- **macOS:** used with real music.
- **Linux:** checked in containers, on a virtual X11 screen and a headless Sway. Not yet tried on a real KDE, GNOME or Hyprland desktop.
- **Windows:** builds and passes its tests in CI. Nobody has tried it on a real desktop yet.

## Privacy

To find lyrics, the song's title and artist are sent to public lyric services. Music apps are looked up without asking; for a browser or an app LyricFlow doesn't know, it asks first. Lyric lines are sent to a translation or romanization service only after you turn that on.

## For developers

The engine is the [`lyricflow-core`](crates/lyricflow-core) crate: add your own lyric source, player or translator. `docker/run.sh` builds and checks the Linux version from any machine with Docker.

LyricFlow was first written in Python. That version is in the git history.

## License

GPL-3.0-only. See [LICENSE](LICENSE) and [THIRD_PARTY.md](THIRD_PARTY.md) for code adapted from other projects.
