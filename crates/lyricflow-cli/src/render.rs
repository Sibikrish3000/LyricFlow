//! What the terminal UI looks like.

use lyricflow_core::model::sung_chars;
use lyricflow_core::{Line as Lyric, State, Status, Timing};
use ratatui::Frame;
use ratatui::layout::{Alignment, Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Clear, Paragraph, Wrap};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

#[derive(Clone, Debug, Default, PartialEq)]
pub enum Mode {
    #[default]
    Lyrics,
    Help,
    /// The row selected: 0 is "best", then the sources.
    Sources(usize),
    /// Title and artist, and which is being typed.
    Search {
        fields: [String; 2],
        at: usize,
    },
    ConfirmOnline,
}

#[derive(Clone, Debug, Default)]
pub struct View {
    pub mode: Mode,
    /// The line scrolled to, or `None` to follow the song.
    pub cursor: Option<usize>,
    pub palette: Palette,
}

impl View {
    /// The line being sung.
    pub fn current(&self, s: &State, now: f64) -> Option<usize> {
        s.lyrics.as_ref().filter(|_| s.synced())?.current(s.lyric_ms(now))
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Palette {
    /// `NO_COLOR`: bold and underlined instead.
    None,
    #[default]
    Basic,
    /// The word being sung fades in.
    True,
}

const SUNG: (u8, u8, u8) = (255, 196, 84);
const UNSUNG: (u8, u8, u8) = (150, 150, 160);

impl Palette {
    pub fn detect() -> Self {
        let var = |n| std::env::var(n).unwrap_or_default();
        if !var("NO_COLOR").is_empty() {
            Self::None
        } else if matches!(var("COLORTERM").as_str(), "truecolor" | "24bit") {
            Self::True
        } else {
            Self::Basic
        }
    }

    /// The line being sung, `part` of the way (0 to 1) through a character.
    fn fill(self, part: f32) -> Style {
        let bold = Style::new().add_modifier(Modifier::BOLD);
        match self {
            Self::None if part >= 0.5 => bold.add_modifier(Modifier::UNDERLINED),
            Self::None => bold,
            Self::Basic if part >= 0.5 => bold.fg(Color::Yellow),
            Self::Basic => bold,
            Self::True => {
                let mix = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * part) as u8;
                bold.fg(Color::Rgb(mix(UNSUNG.0, SUNG.0), mix(UNSUNG.1, SUNG.1), mix(UNSUNG.2, SUNG.2)))
            }
        }
    }

    fn dim(self) -> Style {
        match self {
            Self::None => Style::new().add_modifier(Modifier::DIM),
            _ => Style::new().fg(Color::DarkGray),
        }
    }

    fn accent(self) -> Style {
        match self {
            Self::None => Style::new().add_modifier(Modifier::BOLD),
            _ => Style::new().fg(Color::Cyan),
        }
    }
}

/// A character as it is shown, and which of the text's characters it starts at.
struct Cell<'a> {
    text: &'a str,
    at: usize,
}

/// Breaks at spaces where it can, between any characters where it can't.
fn wrap(text: &str, width: usize) -> Vec<Vec<Cell<'_>>> {
    let mut rows = vec![];
    let mut row: Vec<Cell> = vec![];
    let mut at = 0;
    let wide = |row: &[Cell]| row.iter().map(|c| c.text.width()).sum::<usize>();
    for g in text.graphemes(true) {
        let space = g.trim().is_empty();
        while !row.is_empty() && !space && wide(&row) + g.width() > width {
            let rest = row.iter().rposition(|c| c.text.trim().is_empty()).map(|i| row.split_off(i + 1)).unwrap_or_default();
            rows.push(std::mem::replace(&mut row, rest));
        }
        row.push(Cell { text: g, at });
        at += g.chars().count();
    }
    rows.push(row);
    rows
}

/// Wrapped rows of a line, `sung` characters of it filled.
fn filled(text: &str, sung: f32, width: usize, palette: Palette) -> Vec<Line<'static>> {
    let style = |c: &Cell| palette.fill(((sung - c.at as f32) / c.text.chars().count() as f32).clamp(0.0, 1.0));
    wrap(text, width).iter().map(|row| row.iter().map(|c| Span::styled(c.text.to_owned(), style(c))).collect::<Vec<_>>().into()).collect()
}

fn plain(text: &str, width: usize, style: Style) -> Vec<Line<'static>> {
    wrap(text, width).iter().map(|row| Line::styled(row.iter().map(|c| c.text).collect::<String>(), style)).collect()
}

fn time(ms: i64) -> String {
    format!("{}:{:02}", ms / 60_000, ms / 1000 % 60)
}

pub fn draw(f: &mut Frame, s: &State, v: &View, now: f64) {
    let small = f.area().height < 6;
    let [head, _, body, bar, keys] =
        Layout::vertical([Constraint::Length(1), Constraint::Length(!small as u16), Constraint::Fill(1), Constraint::Length(!small as u16), Constraint::Length(!small as u16)])
            .areas(f.area());
    header(f, head, s, now, v.palette);
    let message = message(s);
    match (&s.lyrics, message) {
        (Some(_), None) => lyrics(f, body, s, v, now),
        (_, text) => {
            let [_, middle, _] = Layout::vertical([Constraint::Fill(1), Constraint::Max(4), Constraint::Fill(1)]).areas(body);
            f.render_widget(Paragraph::new(text.unwrap_or_default()).alignment(Alignment::Center).wrap(Wrap { trim: true }), middle);
        }
    }
    if !small {
        footer(f, bar, keys, s, v, now);
    }
    popup(f, s, v);
}

fn header(f: &mut Frame, area: Rect, s: &State, now: f64, palette: Palette) {
    let Some(t) = &s.track else {
        f.render_widget(Line::styled(" ♪ LyricFlow", palette.accent()), area);
        return;
    };
    let clock = match t.duration_ms {
        Some(d) => format!(" {} / {} ", time(s.clock.position(now).min(d as i64)), time(d as i64)),
        None => format!(" {} ", time(s.clock.position(now))),
    };
    let [left, right] = Layout::horizontal([Constraint::Fill(1), Constraint::Length(clock.width() as u16)]).areas(area);
    let sign = if s.playing() { " ♪ " } else { " ⏸ " };
    let by = if t.artist.is_empty() { String::new() } else { format!(" · {}", t.artist) };
    f.render_widget(Line::from(vec![Span::styled(sign, palette.accent()), Span::styled(t.title.clone(), Style::new().add_modifier(Modifier::BOLD)), Span::raw(by)]), left);
    f.render_widget(Line::styled(clock, palette.dim()), right);
}

/// Shown instead of lyrics.
fn message(s: &State) -> Option<String> {
    let app = s.track.as_ref().map(|t| t.app_id.as_str()).unwrap_or_default();
    Some(match &s.status {
        Status::Ready => return None,
        Status::Idle => "Nothing is playing. Start a song in any app.".into(),
        Status::NeedsPermission => format!("Look up lyrics for what {app} plays?\nIts titles would be sent to lyric services.\n\n[y] always   [n] never"),
        Status::AppOff => format!("Lyrics are off for {app}.\n[a] allow"),
        Status::Searching => "Looking for lyrics…".into(),
        Status::NoLyrics => "No lyrics found.\n[/] search by name   [R] try again".into(),
        Status::Offline => "No lyric service can be reached. Trying again every 30 seconds.".into(),
        Status::PlayerError(e) => e.clone(),
    })
}

fn lyrics(f: &mut Frame, area: Rect, s: &State, v: &View, now: f64) {
    let Some(l) = &s.lyrics else { return };
    let width = (area.width as usize).saturating_sub(6).max(1);
    let current = v.current(s, now);
    let focus = v.cursor.or(current).unwrap_or(0);
    let mut rows: Vec<Line> = vec![];
    let mut focused = 0..0;
    for (i, line) in l.lines.iter().enumerate() {
        let start = rows.len();
        rows.extend(block(line, current == Some(i), s, v.palette, width, now));
        let mark = if v.cursor == Some(i) { "› " } else { "▶ " };
        for (n, row) in rows[start..].iter_mut().enumerate() {
            let marked = n == 0 && (v.cursor == Some(i) || current == Some(i));
            row.spans.insert(0, Span::styled(if marked { format!(" {mark}") } else { "   ".into() }, v.palette.accent()));
        }
        if i == focus {
            focused = start..rows.len();
        }
        if !line.text.is_empty() && area.height > 8 {
            rows.push(Line::default());
        }
    }
    // The focused line in the middle, or its first row at the top when it doesn't fit.
    let middle = focused.start + focused.len() / 2;
    let top = (middle as isize - area.height as isize / 2).min(focused.start as isize);
    let above = (-top).max(0) as u16;
    let rows: Vec<Line> = rows.into_iter().skip(top.max(0) as usize).collect();
    let area = Rect { y: area.y + above.min(area.height), height: area.height.saturating_sub(above), ..area };
    f.render_widget(Paragraph::new(rows), area);
}

/// A line of lyrics with what goes under it.
fn block(line: &Lyric, current: bool, s: &State, palette: Palette, width: usize, now: f64) -> Vec<Line<'static>> {
    let ms = s.lyric_ms(now);
    let dim = if s.synced() { palette.dim() } else { Style::new() };
    let mut rows = if current { filled(&line.text, line.sung_chars(ms), width, palette) } else { plain(&line.text, width, dim) };
    if !line.background.is_empty() {
        let text: String = line.background.iter().map(|w| w.text.as_str()).collect();
        rows.extend(if current { filled(&text, sung_chars(&line.background, ms), width, palette) } else { plain(&text, width, dim) });
    }
    let under = if current { palette.accent() } else { palette.dim() };
    for t in line.romanized.iter().chain(&line.translated) {
        rows.extend(plain(t, width, under));
    }
    rows
}

fn footer(f: &mut Frame, bar: Rect, keys: Rect, s: &State, v: &View, now: f64) {
    let mut about = vec![];
    if let Some(l) = s.lyrics.as_ref().filter(|_| s.status == Status::Ready) {
        about.push(format!("{} · {}", l.source, timing_name(l.timing())));
    }
    if s.song.offset_ms != 0 {
        about.push(format!("{:+.1} s", s.song.offset_ms as f64 / 1000.0));
    }
    if s.timing_off {
        about.push(if s.song.trust_timing { "timing may be off · [f] stop following" } else { "timing may be off · [f] follow anyway" }.into());
    }
    let about = format!(" {} ", about.join("  "));
    let [line, right] = Layout::horizontal([Constraint::Fill(1), Constraint::Length(about.width() as u16)]).areas(bar);
    if let Some(d) = s.track.as_ref().and_then(|t| t.duration_ms) {
        let width = (line.width as usize).saturating_sub(1);
        let done = (s.clock.position(now) as f64 / d as f64 * width as f64).clamp(0.0, width as f64) as usize;
        f.render_widget(Line::from(vec![Span::styled(format!(" {}", "━".repeat(done)), v.palette.accent()), Span::styled("─".repeat(width - done), v.palette.dim())]), line);
    }
    f.render_widget(Line::styled(about, v.palette.dim()), right);
    let hint = match &s.problem {
        Some(p) => format!(" {p}"),
        None if v.cursor.is_some() => " enter play from here  esc follow the song".into(),
        None => " space play  ←→ seek  r romanize  t translate  s source  +- timing  / search  ? help  q quit".into(),
    };
    f.render_widget(Line::styled(hint, v.palette.dim()), keys);
}

fn timing_name(t: Timing) -> &'static str {
    match t {
        Timing::Word => "word",
        Timing::Line => "line",
        Timing::Plain => "no timing",
    }
}

const HELP: &str = "\
space    play or pause
n p      next, previous song
← →      back or ahead 5 seconds
↑ ↓      scroll; enter plays from there
esc      follow the song again
r        romanization
t        translation
o        online language services
s        choose the source
+ - 0    lyrics later, sooner, reset
f        follow lyrics whose timing may be off
/        search by title and artist
R        ask the sources again
q        quit";

fn popup(f: &mut Frame, s: &State, v: &View) {
    let title;
    let text: Vec<Line> = match &v.mode {
        Mode::Lyrics => return,
        Mode::Help => {
            title = " Keys ";
            HELP.lines().map(Line::raw).collect()
        }
        Mode::ConfirmOnline => {
            title = " Online language services ";
            let to = &s.settings.target_language;
            vec![
                format!("Translating (to {to}) and romanizing anything").into(),
                "but Japanese sends the lyrics to an online".into(),
                "service. Turn it on?".into(),
                "".into(),
                "[y] yes   [n] no".into(),
            ]
        }
        Mode::Sources(at) => {
            title = " Source ";
            let names = std::iter::once("Best available".to_owned()).chain(s.sources.iter().map(|(n, t)| format!("{n} · {}", timing_name(*t))));
            names
                .enumerate()
                .map(|(i, n)| if i == *at { Line::styled(format!("› {n}"), v.palette.accent().add_modifier(Modifier::BOLD)) } else { Line::raw(format!("  {n}")) })
                .collect()
        }
        Mode::Search { fields, at } => {
            title = " Search ";
            let field = |i: usize, name: &str| {
                // The end is what is being typed.
                let shown: String = fields[i].graphemes(true).rev().take(30).collect::<Vec<_>>().into_iter().rev().collect();
                Line::from(vec![Span::styled(format!("{name} "), v.palette.dim()), Span::raw(shown), Span::raw(if *at == i { "▏" } else { "" })])
            };
            vec![field(0, "Title "), field(1, "Artist"), "".into(), Line::styled("tab switch  enter search  esc close", v.palette.dim())]
        }
    };
    let width = (text.iter().map(Line::width).max().unwrap_or(0).max(if matches!(v.mode, Mode::Search { .. }) { 42 } else { 0 }) + 4) as u16;
    let area = f.area().centered(Constraint::Length(width), Constraint::Length(text.len() as u16 + 2));
    f.render_widget(Clear, area);
    f.render_widget(
        Paragraph::new(text)
            .block(Block::bordered().border_type(BorderType::Rounded).border_style(v.palette.accent()).title(title).padding(ratatui::widgets::Padding::horizontal(1))),
        area,
    );
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use lyricflow_core::{Clock, Lyrics, Track, Word};
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use ratatui::buffer::Buffer;

    use super::*;

    fn words(line: &[(i64, i64, &str)]) -> Lyric {
        Lyric {
            start_ms: Some(line[0].0),
            text: line.iter().map(|w| w.2).collect(),
            words: line.iter().map(|w| Word { start_ms: w.0, end_ms: w.1, text: w.2.into() }).collect(),
            ..Default::default()
        }
    }

    fn state(lines: Vec<Lyric>, at_ms: f64) -> State {
        State {
            status: Status::Ready,
            track: Some(Track { title: "One".into(), artist: "Two".into(), duration_ms: Some(60_000), app_id: "com.example".into(), ..Default::default() }),
            clock: Clock::new(at_ms, 0.0, 0.0),
            lyrics: Some(Arc::new(Lyrics { source: "Src".into(), lines })),
            ..Default::default()
        }
    }

    fn render(s: &State, v: &View, w: u16, h: u16) -> Buffer {
        let mut t = Terminal::new(TestBackend::new(w, h)).unwrap();
        t.draw(|f| draw(f, s, v, 0.0)).unwrap();
        t.backend().buffer().clone()
    }

    fn rows(b: &Buffer) -> Vec<String> {
        b.content.chunks(b.area.width as usize).map(|r| r.iter().map(|c| c.symbol()).collect::<String>().trim_end().to_owned()).collect()
    }

    /// The characters shown as sung.
    fn sung(b: &Buffer, style: impl Fn(&ratatui::buffer::Cell) -> bool) -> String {
        b.content.iter().filter(|c| style(c) && !c.symbol().trim().is_empty()).map(|c| c.symbol()).collect()
    }

    fn yellow(c: &ratatui::buffer::Cell) -> bool {
        c.fg == Color::Yellow
    }

    #[test]
    fn the_line_being_sung_is_in_the_middle_and_fills() {
        let lines = (0..9).map(|i| words(&[(i * 1000, i * 1000 + 400, "blue "), (i * 1000 + 500, i * 1000 + 900, "moon")])).collect();
        let b = render(&state(lines, 4700.0), &View::default(), 40, 21);
        let r = rows(&b);
        assert_eq!(r.iter().position(|l| l.contains('▶')), Some(10), "{r:#?}");
        assert_eq!(sung(&b, yellow), "bluemo");
    }

    #[test]
    fn wide_characters_wrap_whole_and_keep_filling() {
        let s = state(vec![words(&[(0, 1000, "夢ならば"), (1000, 2000, "どれほど")])], 1500.0);
        let b = render(&s, &View::default(), 16, 8);
        let r = rows(&b).join("|").replace(' ', "");
        assert!(r.contains("夢ならばど|れほど"), "{r}");
        assert_eq!(sung(&b, yellow), "夢ならばどれ");
    }

    #[test]
    fn without_colour_sung_is_underlined() {
        let s = state(vec![words(&[(0, 1000, "abcd")])], 500.0);
        let b = render(&s, &View { palette: Palette::None, ..View::default() }, 30, 9);
        assert_eq!(sung(&b, |c| c.modifier.contains(Modifier::UNDERLINED)), "ab");
        assert!(b.content.iter().all(|c| c.fg == Color::Reset));
    }

    #[test]
    fn any_size_draws() {
        let mut line = words(&[(0, 1000, "夢 a"), (1000, 2000, "どれほど")]);
        line.romanized = Some("yume".into());
        let s = state(vec![line; 30], 1500.0);
        let search = Mode::Search { fields: ["夢".repeat(50), String::new()], at: 0 };
        for mode in [Mode::Lyrics, Mode::Help, Mode::Sources(9), search, Mode::ConfirmOnline] {
            for (w, h) in [(1, 1), (3, 2), (20, 5), (7, 30), (200, 60)] {
                render(&s, &View { mode: mode.clone(), cursor: Some(29), ..View::default() }, w, h);
            }
        }
    }

    #[test]
    fn each_state_says_what_to_do() {
        for (status, says) in [
            (Status::NeedsPermission, "[y] always"),
            (Status::NoLyrics, "[/] search"),
            (Status::Offline, "can be reached"),
            (Status::AppOff, "off for com.example"),
            (Status::PlayerError("broken".into()), "broken"),
        ] {
            let s = State { status, lyrics: None, ..state(vec![], 0.0) };
            let r = rows(&render(&s, &View::default(), 90, 12)).join("\n");
            assert!(r.contains(says), "{r}");
        }
    }

    #[test]
    fn unsure_timing_shows_no_fill_until_trusted() {
        let mut s = state(vec![words(&[(0, 1000, "blue")])], 5000.0);
        s.timing_off = true;
        let b = render(&s, &View::default(), 90, 12);
        assert!(rows(&b).join("").contains("timing may be off"));
        assert_eq!(sung(&b, yellow), "");
        s.song.trust_timing = true;
        assert_eq!(sung(&render(&s, &View::default(), 90, 12), yellow), "blue");
    }

    #[test]
    fn breaks_at_spaces() {
        let text: Vec<String> = wrap("one two three", 8).iter().map(|r| r.iter().map(|c| c.text).collect()).collect();
        assert_eq!(text, ["one two ", "three"]);
    }
}
