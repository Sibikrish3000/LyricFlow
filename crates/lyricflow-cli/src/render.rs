//! What the terminal UI looks like.

use lyricflow_core::model::sung_chars;
use lyricflow_core::{Line as Lyric, State, Status, Timing};
use std::num::NonZeroU16;

use ratatui::Frame;
use ratatui::buffer::{Buffer, CellDiffOption};
use ratatui::layout::{Alignment, Constraint, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Clear, Paragraph, Wrap};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use crate::options::{PAGES, Page};
use crate::theme::{Depth, Look, theme};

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
    /// The page, and the row selected.
    Settings(Page, usize),
}

#[derive(Clone, Debug, Default)]
pub struct View {
    pub mode: Mode,
    /// The line scrolled to, or `None` to follow the song.
    pub cursor: Option<usize>,
    pub depth: Depth,
    pub narrow_marks: bool,
}

impl View {
    fn look(&self, s: &State) -> Look {
        Look { depth: self.depth, theme: theme(&s.settings.terminal.theme), narrow_marks: self.narrow_marks }
    }

    /// The line being sung.
    pub fn current(&self, s: &State, now: f64) -> Option<usize> {
        s.lyrics.as_ref().filter(|_| s.synced())?.current(s.lyric_ms(now))
    }
}

/// A character as it is shown, and which of the text's characters it starts at.
struct Cell<'a> {
    text: &'a str,
    at: usize,
}

/// The cells a character takes. Where marks get no room, a Tamil or Hindi letter with its
/// vowel signs is one cell, though it counts as two everywhere else.
fn columns(g: &str, narrow_marks: bool) -> usize {
    // Lyrics and titles come from outside: an escape code in one would command the terminal.
    // No room here means `put` never writes it.
    if g.contains(char::is_control) {
        return 0;
    }
    match g.chars().next() {
        Some(first) if narrow_marks && first.is_alphabetic() => first.width().unwrap_or(0),
        _ => g.width(),
    }
}

/// Writes rows cell by cell, so that each character is where the terminal will draw it.
/// A `Paragraph` would leave cells between them that are then never redrawn.
fn put(buf: &mut Buffer, area: Rect, rows: &[Line], look: Look) {
    for (row, y) in rows.iter().zip(area.y..area.bottom()) {
        let mut x = area.x;
        for span in &row.spans {
            for g in span.content.graphemes(true) {
                let wide = columns(g, look.narrow_marks) as u16;
                if wide == 0 || x + wide > area.right() {
                    continue;
                }
                let cell = &mut buf[(x, y)];
                cell.set_symbol(g).set_style(row.style.patch(span.style));
                if wide as usize != g.width() {
                    cell.set_diff_option(CellDiffOption::ForcedWidth(NonZeroU16::new(wide).expect("more than none")));
                }
                x += wide;
            }
        }
    }
}

/// Breaks at spaces where it can, between any characters where it can't.
fn wrap(text: &str, width: usize, narrow_marks: bool) -> Vec<Vec<Cell<'_>>> {
    let mut rows = vec![];
    let mut row: Vec<Cell> = vec![];
    let mut at = 0;
    let wide = |row: &[Cell]| row.iter().map(|c| columns(c.text, narrow_marks)).sum::<usize>();
    for g in text.graphemes(true) {
        let space = g.trim().is_empty();
        while !row.is_empty() && !space && wide(&row) + columns(g, narrow_marks) > width {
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
fn filled(text: &str, sung: f32, width: usize, look: Look) -> Vec<Line<'static>> {
    let style = |c: &Cell| look.fill(((sung - c.at as f32) / c.text.chars().count() as f32).clamp(0.0, 1.0));
    wrap(text, width, look.narrow_marks).iter().map(|row| row.iter().map(|c| Span::styled(c.text.to_owned(), style(c))).collect::<Vec<_>>().into()).collect()
}

fn plain(text: &str, width: usize, style: Style, look: Look) -> Vec<Line<'static>> {
    wrap(text, width, look.narrow_marks).iter().map(|row| Line::styled(row.iter().map(|c| c.text).collect::<String>(), style)).collect()
}

fn time(ms: i64) -> String {
    format!("{}:{:02}", ms / 60_000, ms / 1000 % 60)
}

pub fn draw(f: &mut Frame, s: &State, v: &View, now: f64) {
    let small = f.area().height < 6;
    let [head, _, body, bar, keys] =
        Layout::vertical([Constraint::Length(1), Constraint::Length(!small as u16), Constraint::Fill(1), Constraint::Length(!small as u16), Constraint::Length(!small as u16)])
            .areas(f.area());
    header(f, head, s, now, v.look(s));
    let body = match v.mode {
        Mode::Settings(page, at) => {
            // Beside the lyrics, which show what each change does, or instead of them.
            let [left, panel] =
                if body.width >= PANEL + 40 { Layout::horizontal([Constraint::Fill(1), Constraint::Length(PANEL)]).areas(body) } else { [Rect { width: 0, ..body }, body] };
            settings(f, panel, s, page, at, v.look(s));
            left
        }
        _ => body,
    };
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

const PANEL: u16 = 46;

fn settings(f: &mut Frame, area: Rect, s: &State, page: Page, at: usize, look: Look) {
    let frame = Block::bordered().border_type(BorderType::Rounded).border_style(look.accent()).title(" Settings ").padding(ratatui::widgets::Padding::horizontal(1));
    let inner = frame.inner(area);
    f.render_widget(frame, area);
    let [tabs, _, list, hint, keys] = Layout::vertical([Constraint::Length(1), Constraint::Length(1), Constraint::Fill(1), Constraint::Max(4), Constraint::Length(1)]).areas(inner);
    let bold = look.accent().add_modifier(Modifier::BOLD);
    let tab = |(p, name): &(Page, &'static str)| if *p == page { Span::styled(format!("[{name}] "), bold) } else { Span::styled(format!(" {name}  "), look.dim()) };
    f.render_widget(Line::from(PAGES.iter().map(tab).collect::<Vec<_>>()), tabs);

    let rows = page.rows(&s.settings);
    let width = list.width as usize;
    let row = |(i, r): (usize, &crate::options::Row)| {
        let value = r.value(&s.settings);
        let value = if i == at { format!("‹ {value} ›") } else { format!("  {value}  ") };
        let name = format!("{} {}", if i == at { "›" } else { " " }, r.name(&s.settings));
        // The value is what matters when there isn't room for both.
        let room = width.saturating_sub(value.width() + 1);
        let mut shown = String::new();
        for g in name.graphemes(true) {
            if shown.width() + g.width() > room {
                break;
            }
            shown.push_str(g);
        }
        let gap = " ".repeat(width.saturating_sub(shown.width() + value.width()));
        Line::styled(format!("{shown}{gap}{value}"), if i == at { bold } else { Style::new() })
    };
    let skip = (at + 1).saturating_sub(list.height as usize);
    let lines: Vec<Line> = rows.iter().enumerate().skip(skip).map(row).collect();
    if rows.is_empty() {
        f.render_widget(Paragraph::new("No app has needed permission yet. Music apps work by themselves.").wrap(Wrap { trim: true }), list);
    }
    f.render_widget(Paragraph::new(lines), list);
    let about = s.problem.as_deref().or(rows.get(at).map(|r| r.hint())).unwrap_or_default();
    f.render_widget(Paragraph::new(about).style(look.dim()).wrap(Wrap { trim: true }), hint);
    f.render_widget(Line::styled("↑↓ choose  ←→ change  tab page  esc close", look.dim()), keys);
}

fn header(f: &mut Frame, area: Rect, s: &State, now: f64, look: Look) {
    let Some(t) = &s.track else {
        f.render_widget(Line::styled(" ♪ LyricFlow", look.accent()), area);
        return;
    };
    let clock = match t.duration_ms {
        Some(d) => format!(" {} / {} ", time(s.clock.position(now).min(d as i64)), time(d as i64)),
        None => format!(" {} ", time(s.clock.position(now))),
    };
    let [left, right] = Layout::horizontal([Constraint::Fill(1), Constraint::Length(clock.width() as u16)]).areas(area);
    let sign = if s.playing() { " ♪ " } else { " ⏸ " };
    let by = if t.artist.is_empty() { String::new() } else { format!(" · {}", t.artist) };
    put(
        f.buffer_mut(),
        left,
        &[Line::from(vec![Span::styled(sign, look.accent()), Span::styled(t.title.clone(), Style::new().add_modifier(Modifier::BOLD)), Span::raw(by)])],
        look,
    );
    f.render_widget(Line::styled(clock, look.dim()), right);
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
    let look = v.look(s);
    let width = (area.width as usize).saturating_sub(6).max(1);
    let current = v.current(s, now);
    let focus = v.cursor.or(current).unwrap_or(0);
    let mut rows: Vec<Line> = vec![];
    let mut focused = 0..0;
    for (i, line) in l.lines.iter().enumerate() {
        let start = rows.len();
        rows.extend(block(line, current == Some(i), s, v.look(s), width, now));
        let mark = if v.cursor == Some(i) { "› " } else { "▶ " };
        for (n, row) in rows[start..].iter_mut().enumerate() {
            let marked = n == 0 && (v.cursor == Some(i) || current == Some(i));
            // A space at the end, where it was broken, would push it to the side.
            let wide = row.spans.iter().map(|s| s.content.as_ref()).collect::<String>().trim_end().graphemes(true).map(|g| columns(g, look.narrow_marks)).sum::<usize>();
            let left = if s.settings.terminal.centered { (area.width as usize).saturating_sub(wide) / 2 } else { 3 }.max(3);
            row.spans.insert(0, Span::styled(format!("{}{}", " ".repeat(left - 2), if marked { mark } else { "  " }), look.accent()));
        }
        if i == focus {
            focused = start..rows.len();
        }
        if s.settings.terminal.spaced && !line.text.is_empty() && area.height > 8 {
            rows.push(Line::default());
        }
    }
    // The focused line in the middle, or its first row at the top when it doesn't fit.
    let middle = focused.start + focused.len() / 2;
    let top = (middle as isize - area.height as isize / 2).min(focused.start as isize);
    let above = (-top).max(0) as u16;
    let rows: Vec<Line> = rows.into_iter().skip(top.max(0) as usize).collect();
    let area = Rect { y: area.y + above.min(area.height), height: area.height.saturating_sub(above), ..area };
    put(f.buffer_mut(), area, &rows, look);
}

/// A line of lyrics with what goes under it.
fn block(line: &Lyric, current: bool, s: &State, look: Look, width: usize, now: f64) -> Vec<Line<'static>> {
    let ms = s.lyric_ms(now);
    let dim = if s.synced() { look.dim() } else { Style::new() };
    let main = |text: &str, sung: f32| if current { filled(text, sung, width, look) } else { plain(text, width, dim, look) };
    let under = |text: &str| plain(text, width, if current { look.accent() } else { look.dim() }, look);
    let sung = line.sung_chars(ms);
    let mut rows = match line.romanized.as_ref().filter(|_| s.settings.terminal.romanized_first) {
        Some(r) => {
            // Its words aren't timed: it fills in step with the original.
            let part = sung / line.text.chars().count().max(1) as f32;
            let mut rows = main(r, part * r.chars().count() as f32);
            rows.extend(under(&line.text));
            rows
        }
        None => main(&line.text, sung),
    };
    if !line.background.is_empty() {
        let text: String = line.background.iter().map(|w| w.text.as_str()).collect();
        rows.extend(main(&text, sung_chars(&line.background, ms)));
    }
    for t in line.romanized.iter().filter(|_| !s.settings.terminal.romanized_first).chain(&line.translated) {
        rows.extend(under(t));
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
        f.render_widget(Line::from(vec![Span::styled(format!(" {}", "━".repeat(done)), v.look(s).accent()), Span::styled("─".repeat(width - done), v.look(s).dim())]), line);
    }
    f.render_widget(Line::styled(about, v.look(s).dim()), right);
    let hint = match &s.problem {
        Some(p) => format!(" {p}"),
        None if v.cursor.is_some() => " enter play from here  esc follow the song".into(),
        None => " space play  ←→ seek  r romanize  t translate  s source  +- timing  , settings  ? help  q quit".into(),
    };
    f.render_widget(Line::styled(hint, v.look(s).dim()), keys);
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
,        settings
q        quit";

fn popup(f: &mut Frame, s: &State, v: &View) {
    let title;
    let text: Vec<Line> = match &v.mode {
        Mode::Lyrics | Mode::Settings(..) => return,
        Mode::Help => {
            title = " Keys ";
            HELP.lines().map(Line::raw).collect()
        }
        Mode::ConfirmOnline => {
            title = " Online language services ";
            let to = &s.settings.target_language;
            vec![
                format!("Translating (to {to}), and romanizing other").into(),
                "scripts than Japanese, Korean, Cyrillic and".into(),
                "Greek, sends the lyrics online. Turn it on?".into(),
                "".into(),
                "[y] yes   [n] no".into(),
            ]
        }
        Mode::Sources(at) => {
            title = " Source ";
            let names = std::iter::once("Best available".to_owned()).chain(s.sources.iter().map(|(n, t)| format!("{n} · {}", timing_name(*t))));
            names
                .enumerate()
                .map(|(i, n)| if i == *at { Line::styled(format!("› {n}"), v.look(s).accent().add_modifier(Modifier::BOLD)) } else { Line::raw(format!("  {n}")) })
                .collect()
        }
        Mode::Search { fields, at } => {
            title = " Search ";
            let field = |i: usize, name: &str| {
                // The end is what is being typed.
                let shown: String = fields[i].graphemes(true).rev().take(30).collect::<Vec<_>>().into_iter().rev().collect();
                Line::from(vec![Span::styled(format!("{name} "), v.look(s).dim()), Span::raw(shown), Span::raw(if *at == i { "▏" } else { "" })])
            };
            vec![field(0, "Title "), field(1, "Artist"), "".into(), Line::styled("tab switch  enter search  esc close", v.look(s).dim())]
        }
    };
    let width = (text.iter().map(Line::width).max().unwrap_or(0).max(if matches!(v.mode, Mode::Search { .. }) { 42 } else { 0 }) + 4) as u16;
    let area = f.area().centered(Constraint::Length(width), Constraint::Length(text.len() as u16 + 2));
    f.render_widget(Clear, area);
    f.render_widget(
        Paragraph::new(text)
            .block(Block::bordered().border_type(BorderType::Rounded).border_style(v.look(s).accent()).title(title).padding(ratatui::widgets::Padding::horizontal(1))),
        area,
    );
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use lyricflow_core::{Clock, Lyrics, Track, Word};
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use ratatui::style::Color;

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
        let b = render(&s, &View { depth: Depth::None, ..View::default() }, 30, 9);
        assert_eq!(sung(&b, |c| c.modifier.contains(Modifier::UNDERLINED)), "ab");
        assert!(b.content.iter().all(|c| c.fg == Color::Reset));
    }

    #[test]
    fn any_size_draws() {
        let mut line = words(&[(0, 1000, "夢 a"), (1000, 2000, "どれほど")]);
        line.romanized = Some("yume".into());
        let s = state(vec![line; 30], 1500.0);
        let search = Mode::Search { fields: ["夢".repeat(50), String::new()], at: 0 };
        for mode in [Mode::Lyrics, Mode::Help, Mode::Sources(9), search, Mode::ConfirmOnline, Mode::Settings(Page::Lyrics, 6), Mode::Settings(Page::Apps, 0)] {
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
    fn centred_lyrics_have_as_much_on_both_sides() {
        let mut s = state(vec![words(&[(0, 1000, "abcd")])], 500.0);
        s.settings.terminal.centered = true;
        let r = rows(&render(&s, &View::default(), 40, 12));
        let row = r.iter().find(|r| r.contains("abcd")).unwrap();
        assert_eq!(row.chars().position(|c| c == 'a'), Some(18), "{row}");
    }

    #[test]
    fn the_romanization_can_come_first_and_fill() {
        let mut line = words(&[(0, 1000, "夢夢"), (1000, 2000, "夢夢")]);
        line.romanized = Some("yumeyume".into());
        let mut s = state(vec![line], 1000.0);
        s.settings.terminal.romanized_first = true;
        let b = render(&s, &View::default(), 40, 12);
        assert_eq!(sung(&b, yellow), "yume");
        let r = rows(&b).join("|").replace(' ', "");
        assert!(r.find("yumeyume") < r.find("夢夢夢夢"), "{r}");
    }

    #[test]
    fn a_gap_in_the_singing_is_one_empty_row() {
        let s = state(vec![words(&[(0, 1000, "abcd")]), words(&[(1000, 2000, "")]), words(&[(2000, 3000, "efgh")])], 500.0);
        let r = rows(&render(&s, &View::default(), 40, 24));
        let at = |t: &str| r.iter().position(|r| r.contains(t)).unwrap();
        // One after the line, and the gap itself.
        assert_eq!(at("efgh") - at("abcd"), 3, "{r:?}");
    }

    #[test]
    fn themes_change_the_colours() {
        let mut s = state(vec![words(&[(0, 1000, "abcd")])], 2000.0);
        s.settings.terminal.theme = "forest".into();
        assert_eq!(sung(&render(&s, &View::default(), 40, 12), |c| c.fg == Color::LightGreen), "abcd");
        s.settings.terminal.theme = "from the future".into();
        assert_eq!(sung(&render(&s, &View::default(), 40, 12), yellow), "abcd");
    }

    #[test]
    fn settings_show_beside_the_lyrics() {
        let s = state(vec![words(&[(0, 1000, "abcd")])], 2000.0);
        let v = View { mode: Mode::Settings(Page::Display, 0), ..View::default() };
        let wide = rows(&render(&s, &v, 100, 24)).join("\n");
        assert!(wide.contains("abcd") && wide.contains("‹ amber ›"), "{wide}");
        let narrow = rows(&render(&s, &v, 50, 24)).join("\n");
        assert!(!narrow.contains("abcd") && narrow.contains("‹ amber ›"), "{narrow}");
    }

    #[test]
    fn marks_take_no_room_where_the_terminal_gives_none() {
        let s = state(vec![words(&[(0, 1000, "ரே ab")])], 2000.0);
        for (narrow_marks, at) in [(false, 3), (true, 2)] {
            let b = render(&s, &View { narrow_marks, ..View::default() }, 40, 12);
            let y = (0..12).find(|y| (0..40).any(|x| b[(x, *y)].symbol() == "a")).unwrap();
            let a = (0..40).find(|x| b[(*x, y)].symbol() == "a").unwrap();
            // Three cells of margin, then the word and a space.
            assert_eq!(a, 3 + at, "{narrow_marks}");
            // Every cell up to there is sent to the terminal.
            let sent: Vec<u16> = Buffer::empty(b.area).diff(&b).iter().filter(|(_, row, _)| *row == y).map(|(x, ..)| *x).collect();
            assert!(!narrow_marks || (3..=a).filter(|x| b[(*x, y)].symbol() != " ").all(|x| sent.contains(&x)), "{sent:?}");
        }
    }

    #[test]
    fn escape_codes_never_reach_the_terminal() {
        let evil = "a\x1b]52;c;AAAA\x07b\r\n\u{9b}2J";
        let mut s = state(vec![words(&[(0, 1000, evil)])], 2000.0);
        s.track.as_mut().unwrap().title = evil.into();
        s.track.as_mut().unwrap().artist = evil.into();
        for narrow_marks in [false, true] {
            let b = render(&s, &View { narrow_marks, ..View::default() }, 60, 12);
            assert!(b.content.iter().all(|c| !c.symbol().contains(char::is_control)));
        }
    }

    #[test]
    fn breaks_at_spaces() {
        let text: Vec<String> = wrap("one two three", 8, false).iter().map(|r| r.iter().map(|c| c.text).collect()).collect();
        assert_eq!(text, ["one two ", "three"]);
    }
}
