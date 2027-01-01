//! The terminal UI's loop and keys. What it looks like is in render.rs.

use std::sync::Arc;
use std::time::Duration;

use lyricflow_core::{Command, Engine, PlayerCommand, State, Status, now_ms};
use ratatui::crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use tokio::sync::mpsc;

use crate::options::{Page, Row};
use crate::render::{Mode, View, draw};
use crate::theme::Depth;

/// Between frames while a word is being filled.
const FRAME: Duration = Duration::from_millis(33);
const SEEK_MS: i64 = 5000;
const NUDGE_MS: i64 = 100;

pub async fn run(engine: Engine) -> anyhow::Result<()> {
    let (tx, keys) = mpsc::unbounded_channel();
    // Also puts the terminal back if this panics.
    let mut terminal = ratatui::try_init()?;
    std::thread::spawn(move || {
        while let Ok(e) = event::read() {
            if tx.send(e).is_err() {
                break;
            }
        }
    });
    let result = tokio::select! {
        r = show(&mut terminal, &engine, keys) => r,
        () = crate::stopped() => Ok(()),
    };
    ratatui::restore();
    result
}

async fn show(terminal: &mut ratatui::DefaultTerminal, engine: &Engine, mut keys: mpsc::UnboundedReceiver<Event>) -> anyhow::Result<()> {
    let mut state = engine.state();
    let mut view = View { depth: Depth::detect(), narrow_marks: narrow_marks(), ..View::default() };
    let mut song = None;
    loop {
        let s = state.borrow_and_update().clone();
        if song != s.track {
            song = s.track.clone();
            view.cursor = None;
            // These are about the song that is over.
            if matches!(view.mode, Mode::Sources(_) | Mode::Search { .. }) {
                view.mode = Mode::Lyrics;
            }
        }
        let now = now_ms();
        terminal.draw(|f| draw(f, &s, &view, now))?;
        tokio::select! {
            r = state.changed() => r?,
            e = keys.recv() => match e {
                Some(Event::Key(k)) if k.kind != KeyEventKind::Release => {
                    if !key(k, &s, &mut view, now, |c| engine.send(c)) {
                        return Ok(());
                    }
                }
                Some(_) => {}
                None => return Ok(()),
            },
            () = next_frame(&s, now) => {}
        }
    }
}

/// Waits until something on screen moves by itself.
async fn next_frame(s: &State, now: f64) {
    if !s.playing() {
        return std::future::pending().await;
    }
    let lyrics = s.moves_in(now).unwrap_or(Duration::MAX).max(FRAME);
    tokio::time::sleep(next_second(s, now).min(lyrics)).await;
}

/// Until the clock shows another second.
fn next_second(s: &State, now: f64) -> Duration {
    Duration::from_secs_f64((1001 - s.clock.position(now) % 1000) as f64 / s.clock.rate / 1000.0)
}

/// Whether this is kitty, which draws a letter and its marks in one cell. Not through tmux,
/// which measures for itself.
// ponytail: other terminals keep the usual widths. Ask the terminal where its cursor went if one needs this.
fn narrow_marks() -> bool {
    std::env::var_os("KITTY_WINDOW_ID").is_some() && std::env::var_os("TMUX").is_none()
}

/// Acts on a key. `false` quits.
fn key(k: KeyEvent, s: &Arc<State>, view: &mut View, now: f64, send: impl Fn(Command)) -> bool {
    if k.code == KeyCode::Char('c') && k.modifiers.contains(KeyModifiers::CONTROL) {
        return false;
    }
    match &mut view.mode {
        Mode::Lyrics => return lyrics_key(k.code, s, view, now, send),
        Mode::Help => view.mode = Mode::Lyrics,
        Mode::ConfirmOnline => {
            if let KeyCode::Char('y' | 'Y') | KeyCode::Enter = k.code {
                send(Command::edit(|s| (s.online_language, s.translate) = (true, true)));
            }
            view.mode = Mode::Lyrics;
        }
        Mode::Sources(at) => match k.code {
            // The first row is "best".
            KeyCode::Up | KeyCode::Char('k') => *at = at.saturating_sub(1),
            KeyCode::Down | KeyCode::Char('j') => *at = (*at + 1).min(s.sources.len()),
            KeyCode::Enter => {
                send(Command::PickSource(at.checked_sub(1).and_then(|i| s.sources.get(i)).map(|(name, _)| name.clone())));
                view.mode = Mode::Lyrics;
            }
            _ => view.mode = Mode::Lyrics,
        },
        Mode::Settings(page, at) => {
            let rows = page.rows(&s.settings);
            let last = rows.len().saturating_sub(1);
            *at = (*at).min(last);
            let row = rows.get(*at);
            let shift = k.modifiers.contains(KeyModifiers::SHIFT);
            let up = match k.code {
                KeyCode::Char('K') => Some(true),
                KeyCode::Char('J') => Some(false),
                KeyCode::Up if shift => Some(true),
                KeyCode::Down if shift => Some(false),
                _ => None,
            };
            if let Some(up) = up {
                if let Some(c) = row.and_then(|r| r.shift(if up { -1 } else { 1 })) {
                    send(c);
                    // Stays on the source moved, which goes no further than the others.
                    let to = if up { *at - 1 } else { *at + 1 };
                    if let Some(Row::Source(_)) = rows.get(to) {
                        *at = to;
                    }
                }
                return true;
            }
            match k.code {
                KeyCode::Up | KeyCode::Char('k') => *at = at.saturating_sub(1),
                KeyCode::Down | KeyCode::Char('j') => *at = (*at + 1).min(last),
                KeyCode::Tab | KeyCode::BackTab => view.mode = Mode::Settings(page.turn(if k.code == KeyCode::Tab { 1 } else { -1 }), 0),
                // Not a value to step through.
                KeyCode::Left | KeyCode::Right if row == Some(&Row::Clear) => {}
                KeyCode::Left | KeyCode::Right | KeyCode::Char(' ') | KeyCode::Enter => {
                    if let Some(r) = row {
                        send(r.change(if k.code == KeyCode::Left { -1 } else { 1 }));
                    }
                }
                KeyCode::Backspace | KeyCode::Delete => row.and_then(|r| r.forget()).into_iter().for_each(send),
                KeyCode::Esc | KeyCode::Char('q' | ',') => view.mode = Mode::Lyrics,
                _ => {}
            }
        }
        Mode::Search { fields, at } => match k.code {
            KeyCode::Esc => view.mode = Mode::Lyrics,
            KeyCode::Tab | KeyCode::Up | KeyCode::Down => *at = 1 - *at,
            KeyCode::Backspace => drop(fields[*at].pop()),
            KeyCode::Char('u') if k.modifiers.contains(KeyModifiers::CONTROL) => fields[*at].clear(),
            KeyCode::Char(c) => fields[*at].push(c),
            KeyCode::Enter if !fields[0].trim().is_empty() => {
                let [title, artist] = fields.clone().map(|f| f.trim().to_owned());
                send(Command::Search { title, artist });
                view.mode = Mode::Lyrics;
            }
            _ => {}
        },
    }
    true
}

fn lyrics_key(code: KeyCode, s: &Arc<State>, view: &mut View, now: f64, send: impl Fn(Command)) -> bool {
    if s.status == Status::NeedsPermission {
        match code {
            KeyCode::Char('y' | 'Y') => return allow(true, send),
            KeyCode::Char('n' | 'N') => return allow(false, send),
            _ => {}
        }
    }
    let lines = s.lyrics.as_ref().map_or(0, |l| l.lines.len());
    let here = view.cursor.or_else(|| view.current(s, now)).unwrap_or(0);
    let scroll = |view: &mut View, to: usize| view.cursor = (lines > 0).then(|| to.min(lines - 1));
    match code {
        KeyCode::Char('q') => return false,
        KeyCode::Esc | KeyCode::Char('g') => view.cursor = None,
        KeyCode::Char(' ') => send(Command::Player(PlayerCommand::PlayPause)),
        KeyCode::Char('n') => send(Command::Player(PlayerCommand::Next)),
        KeyCode::Char('p') => send(Command::Player(PlayerCommand::Previous)),
        KeyCode::Left => send(Command::Player(PlayerCommand::Seek((s.clock.position(now) - SEEK_MS).max(0)))),
        KeyCode::Right => send(Command::Player(PlayerCommand::Seek(s.clock.position(now) + SEEK_MS))),
        KeyCode::Up | KeyCode::Char('k') => scroll(view, here.saturating_sub(1)),
        KeyCode::Down | KeyCode::Char('j') => scroll(view, here + 1),
        KeyCode::PageUp => scroll(view, here.saturating_sub(10)),
        KeyCode::PageDown => scroll(view, here + 10),
        KeyCode::Enter if s.synced() => {
            if let Some(ms) = view.cursor.and_then(|i| s.lyrics.as_ref()?.lines.get(i)?.start_ms) {
                send(s.seek_to(ms));
                view.cursor = None;
            }
        }
        KeyCode::Char('r') => send(Command::edit(|s| s.romanize = !s.romanize)),
        KeyCode::Char('t') if !s.settings.online_language => view.mode = Mode::ConfirmOnline,
        KeyCode::Char('t') => send(Command::edit(|s| s.translate = !s.translate)),
        KeyCode::Char('o') if s.settings.online_language => send(Command::edit(|s| s.online_language = false)),
        KeyCode::Char('o') => view.mode = Mode::ConfirmOnline,
        KeyCode::Char('f') if s.timing_off => send(Command::TrustTiming(!s.song.trust_timing)),
        KeyCode::Char('+' | '=') => send(Command::SongOffset(s.song.offset_ms + NUDGE_MS)),
        KeyCode::Char('-' | '_') => send(Command::SongOffset(s.song.offset_ms - NUDGE_MS)),
        KeyCode::Char('0') => send(Command::SongOffset(0)),
        KeyCode::Char('s') if !s.sources.is_empty() => {
            let picked = s.song.source.as_ref().and_then(|p| s.sources.iter().position(|(n, _)| n == p));
            view.mode = Mode::Sources(picked.map_or(0, |i| i + 1));
        }
        KeyCode::Char('/') => {
            if let Some(t) = s.track.as_ref().filter(|_| !matches!(s.status, Status::NeedsPermission | Status::AppOff)) {
                view.mode = Mode::Search { fields: [t.title.clone(), t.artist.clone()], at: 0 };
            }
        }
        KeyCode::Char(',') => view.mode = Mode::Settings(Page::default(), 0),
        KeyCode::Char('R') => send(Command::Research),
        KeyCode::Char('a') if s.status == Status::AppOff => return allow(true, send),
        KeyCode::Char('?' | 'h') => view.mode = Mode::Help,
        _ => {}
    }
    true
}

fn allow(yes: bool, send: impl Fn(Command)) -> bool {
    send(Command::Allow(yes));
    true
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use lyricflow_core::{Clock, Line, Lyrics, Timing, Track};

    use super::*;

    fn state() -> Arc<State> {
        let line = |ms, text: &str| Line { start_ms: Some(ms), text: text.into(), ..Default::default() };
        let mut s = State {
            status: Status::Ready,
            track: Some(Track { title: "One".into(), artist: "Two".into(), ..Default::default() }),
            clock: Clock::new(2500.0, 0.0, 0.0),
            ..Default::default()
        };
        s.lyrics = Some(Arc::new(Lyrics { source: "a".into(), lines: vec![line(1000, "a"), line(2000, "b"), line(3000, "c")] }));
        s.sources = vec![("a".into(), Timing::Line)];
        s.song.offset_ms = 200;
        Arc::new(s)
    }

    fn press(view: &mut View, s: &Arc<State>, codes: &[KeyCode]) -> Vec<Command> {
        let sent = RefCell::new(vec![]);
        for c in codes {
            assert!(key(KeyEvent::new(*c, KeyModifiers::NONE), s, view, 0.0, |c| sent.borrow_mut().push(c)));
        }
        sent.into_inner()
    }

    #[test]
    fn scrolling_stops_following_and_enter_jumps() {
        let (mut v, s) = (View::default(), state());
        press(&mut v, &s, &[KeyCode::Down, KeyCode::Down, KeyCode::Down]);
        assert_eq!(v.cursor, Some(2));
        let sent = press(&mut v, &s, &[KeyCode::Enter]);
        assert!(matches!(sent[..], [Command::Player(PlayerCommand::Seek(3200))]), "the offset is undone");
        assert_eq!(v.cursor, None);
    }

    #[test]
    fn translation_asks_before_anything_is_sent() {
        let (mut v, s) = (View::default(), state());
        assert!(press(&mut v, &s, &[KeyCode::Char('t'), KeyCode::Char('n')]).is_empty());
        assert!(matches!(press(&mut v, &s, &[KeyCode::Char('t'), KeyCode::Char('y')])[..], [Command::Edit(_)]));
    }

    #[test]
    fn searching_takes_letters_that_are_keys_elsewhere() {
        let (mut v, s) = (View::default(), state());
        let sent = press(&mut v, &s, &[KeyCode::Char('/'), KeyCode::Char('q'), KeyCode::Tab, KeyCode::Backspace, KeyCode::Enter]);
        assert!(matches!(&sent[..], [Command::Search { title, artist }] if title == "Oneq" && artist == "Tw"));
    }

    #[test]
    fn settings_are_changed_with_the_arrows() {
        let (mut v, s) = (View::default(), state());
        let sent = press(&mut v, &s, &[KeyCode::Char(','), KeyCode::Down, KeyCode::Right]);
        let mut settings = s.settings.clone();
        for c in sent {
            let Command::Edit(change) = c else { panic!("not an edit") };
            change(&mut settings);
        }
        assert!(settings.terminal.centered);
        // The second page's first source, moved down, stays selected.
        let sent = press(&mut v, &s, &[KeyCode::Tab, KeyCode::Down, KeyCode::Char('J')]);
        assert_eq!((sent.len(), &v.mode), (1, &Mode::Settings(Page::Lyrics, 2)));
        // The last source stays put, and the arrows don't clear what is saved.
        let last = Page::Lyrics.rows(&s.settings).len() - 1;
        v.mode = Mode::Settings(Page::Lyrics, last - 1);
        press(&mut v, &s, &[KeyCode::Char('J')]);
        assert_eq!(v.mode, Mode::Settings(Page::Lyrics, last - 1));
        assert!(press(&mut v, &s, &[KeyCode::Down, KeyCode::Right]).is_empty());
        assert!(matches!(press(&mut v, &s, &[KeyCode::Enter])[..], [Command::ClearCache]));
        press(&mut v, &s, &[KeyCode::Esc]);
        assert_eq!(v.mode, Mode::Lyrics);
    }

    #[test]
    fn permission_is_answered_only_when_asked() {
        let (mut v, s) = (View::default(), state());
        assert!(press(&mut v, &s, &[KeyCode::Char('y')]).is_empty());
        let mut asking = (*s).clone();
        asking.status = Status::NeedsPermission;
        assert!(matches!(press(&mut v, &Arc::new(asking), &[KeyCode::Char('n')])[..], [Command::Allow(false)]));
    }
}
