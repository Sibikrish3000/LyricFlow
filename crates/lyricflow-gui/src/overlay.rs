//! What floats over the desktop: when it shows, where, and how it is drawn.

use std::sync::Arc;

use eframe::egui::text::{LayoutJob, TextFormat};
use eframe::egui::{Align, Color32, FontFamily, FontId, Galley, Painter, Pos2, Rect, Vec2, pos2, vec2};
use lyricflow_core::{Clock, Line, Lyrics, Overlay, State, Status, Track, Word};

use crate::fonts::LYRICS;

pub const WIDTHS: (f32, f32) = (320.0, 1600.0);
pub const FONT_SIZES: (f32, f32) = (14.0, 72.0);
const MARGIN: f32 = 12.0;
/// Of the font size.
const UNDER: f32 = 0.55;
const NEXT: f32 = 0.65;
const ROW: f32 = 1.35;
/// A long line wraps to this many rows, then gets smaller.
const ROWS: usize = 2;

/// The lyrics, when they can follow the song.
pub fn words(s: &State) -> Option<&Lyrics> {
    s.lyrics.as_deref().filter(|_| s.status == Status::Ready && s.synced())
}

/// Whether anything is drawn. `placing`: the settings are open.
pub fn visible(s: &State, o: &Overlay, placing: bool) -> bool {
    if placing {
        return true;
    }
    if !o.visible || s.track.is_none() {
        return false;
    }
    // A question isn't lyrics: the rules for hiding those don't hide it.
    s.status == Status::NeedsPermission || ((s.playing() || !o.hide_when_paused) && (words(s).is_some() || s.timing_off || !o.hide_without_lyrics))
}

/// The same for every line, so that the window doesn't change size while a song plays.
pub fn size(o: &Overlay, romanize: bool, translate: bool) -> Vec2 {
    let under = (romanize as u8 + translate as u8) as f32 * UNDER * ROW;
    let rows = ROWS as f32 * ROW + under + if o.show_next { NEXT * ROW } else { 0.0 };
    vec2(o.width.clamp(WIDTHS.0, WIDTHS.1), (o.font_size.clamp(FONT_SIZES.0, FONT_SIZES.1) * rows + 2.0 * MARGIN).max(140.0)).round()
}

/// Where the window goes: where it was, unless too little of it would be on a screen, else
/// low in the middle of the first one. `None` without screens.
pub fn place(saved: Option<Pos2>, size: Vec2, screens: &[Rect]) -> Option<Pos2> {
    let reachable = |p: &Pos2| {
        screens.iter().any(|s| {
            let seen = s.intersect(Rect::from_min_size(*p, size));
            seen.width() >= 80.0 && seen.height() >= 40.0
        })
    };
    let first = screens.first()?;
    Some(saved.filter(reachable).unwrap_or_else(|| pos2(first.center().x - size.x / 2.0, first.max.y - size.y - 100.0).round()))
}

fn colour([r, g, b, a]: [u8; 4]) -> Color32 {
    Color32::from_rgba_unmultiplied(r, g, b, a)
}

fn lay_out(painter: &Painter, text: &str, size: f32, width: f32) -> Arc<Galley> {
    let format = TextFormat { font_id: FontId::new(size, FontFamily::Name(LYRICS.into())), color: Color32::PLACEHOLDER, ..Default::default() };
    let mut job = LayoutJob::single_section(text.to_owned(), format);
    job.halign = Align::Center;
    job.wrap.max_width = width;
    painter.layout_job(job)
}

/// Smaller when the text takes more than `rows`.
fn fit(painter: &Painter, text: &str, mut size: f32, width: f32, rows: usize) -> Arc<Galley> {
    loop {
        let g = lay_out(painter, text, size, width);
        if g.rows.len() <= rows || size < 10.0 {
            return g;
        }
        size *= 0.88;
    }
}

/// The parts of `galley`, drawn at `at`, that hold its first `chars` characters.
// ponytail: fills left to right, so Arabic and Hebrew fill from the wrong side. Needs the text's direction from egui.
fn sung_part(galley: &Galley, at: Pos2, chars: f32) -> Vec<Rect> {
    let mut left = chars;
    let mut out = vec![];
    for row in &galley.rows {
        if left <= 0.0 {
            break;
        }
        let rect = row.rect().translate(at.to_vec2());
        let end = match row.glyphs.get(left as usize) {
            Some(g) => at.x + row.pos.x + g.pos.x + g.advance_width * left.fract(),
            None => rect.max.x + 2.0,
        };
        out.push(Rect::from_min_max(pos2(rect.min.x - 2.0, rect.min.y), pos2(end, rect.max.y)));
        left -= row.glyphs.len() as f32;
    }
    out
}

struct Text {
    galley: Arc<Galley>,
    size: f32,
    colour: Color32,
    /// Characters sung, in the line being sung.
    sung: f32,
}

pub fn draw(painter: &Painter, area: Rect, s: &State, o: &Overlay, now: f64) {
    let width = area.width() - 2.0 * MARGIN - 8.0;
    let size = o.font_size.clamp(FONT_SIZES.0, FONT_SIZES.1);
    let (sung, unsung, outline) = (colour(o.sung), colour(o.unsung), colour(o.outline));
    let mut texts: Vec<Text> = vec![];
    let mut add = |text: &str, size: f32, rows: usize, colour: Color32, sung: f32| {
        texts.push(Text { galley: fit(painter, text, size, width, rows), size, colour, sung });
    };
    if let Some(l) = words(s) {
        let ms = s.lyric_ms(now);
        // Before the first line, that line waits unsung.
        let at = l.current(ms).unwrap_or(0);
        let Some(line) = l.lines.get(at) else { return };
        add(&line.text, size, ROWS, unsung, line.sung_chars(ms));
        for t in line.romanized.iter().chain(&line.translated) {
            add(t, size * UNDER, 1, unsung.gamma_multiply(0.9), 0.0);
        }
        if let Some(next) = l.lines.get(at + 1).filter(|_| o.show_next) {
            add(&next.text, size * NEXT, 1, unsung.gamma_multiply(0.6), 0.0);
        }
    } else if let Some(t) = &s.track {
        let by = if t.artist.is_empty() { String::new() } else { format!(" · {}", t.artist) };
        add(&format!("♪ {}{by}", t.title), size * NEXT, 1, unsung, 0.0);
        add(message(s), size * UNDER, 1, unsung.gamma_multiply(0.8), 0.0);
    }

    let height: f32 = texts.iter().map(|t| t.galley.size().y).sum();
    let widest = texts.iter().map(|t| t.galley.size().x).fold(0.0, f32::max);
    let mut y = area.center().y - height / 2.0;
    if o.background[3] > 0 && !texts.is_empty() {
        painter.rect_filled(Rect::from_center_size(area.center(), vec2(widest + 2.0 * MARGIN + 8.0, height + 2.0 * MARGIN)).intersect(area), 12.0, colour(o.background));
    }
    for t in texts {
        let at = pos2(area.center().x, y);
        y += t.galley.size().y;
        if o.outline[3] > 0 {
            let r = (t.size * 0.045).clamp(1.0, 3.0);
            for i in 0..8 {
                painter.galley_with_override_text_color(at + Vec2::angled(i as f32 * std::f32::consts::FRAC_PI_4) * r, t.galley.clone(), outline);
            }
        }
        painter.galley_with_override_text_color(at, t.galley.clone(), t.colour);
        for part in sung_part(&t.galley, at, t.sung) {
            painter.with_clip_rect(part).galley_with_override_text_color(at, t.galley.clone(), sung);
        }
    }
}

fn message(s: &State) -> &str {
    match &s.status {
        Status::Searching => "Looking for lyrics…",
        Status::NoLyrics => "No lyrics found",
        Status::Offline => "No lyric service can be reached",
        Status::AppOff => "Lyrics are off for this app",
        Status::PlayerError(e) => e,
        Status::Ready if s.track.as_ref().is_some_and(|t| t.no_position) => "This player doesn't say where it is, so the lyrics can't follow",
        Status::Ready if s.timing_off => "Timing may be off. Follow anyway from ♪ in the menu bar",
        Status::Ready => "These lyrics have no timing",
        Status::Idle | Status::NeedsPermission => "",
    }
}

/// Something to look at while choosing colours: a line that is sung over and over.
pub fn sample(now: f64) -> State {
    let mut at = 400;
    let words: Vec<Word> = ["Every ", "word ", "lights ", "up ", "as ", "it ", "is ", "sung"]
        .into_iter()
        .map(|w| {
            at += 420;
            Word { start_ms: at - 420, end_ms: at - 40, text: w.into() }
        })
        .collect();
    let line = Line {
        start_ms: Some(0),
        text: words.iter().map(|w| w.text.as_str()).collect(),
        words,
        romanized: Some("romanization goes here".into()),
        translated: Some("and the translation here".into()),
        ..Default::default()
    };
    let next = Line { start_ms: Some(60_000), text: "The next line waits below".into(), ..Default::default() };
    State {
        status: Status::Ready,
        track: Some(Track::default()),
        clock: Clock::new(now % 4600.0, now, 1.0),
        lyrics: Some(Arc::new(Lyrics { source: String::new(), lines: vec![line, next] })),
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use eframe::egui::{Context, RawInput, Shape};

    use super::*;

    const SCREEN: Rect = Rect { min: Pos2::ZERO, max: Pos2::new(1440.0, 900.0) };

    #[test]
    fn a_lost_screen_brings_it_back() {
        let size = vec2(700.0, 160.0);
        let on_second = Some(pos2(1800.0, 300.0));
        let second = SCREEN.translate(vec2(1440.0, 0.0));
        assert_eq!(place(on_second, size, &[SCREEN, second]), on_second);
        let back = place(on_second, size, &[SCREEN]).unwrap();
        assert!(SCREEN.contains_rect(Rect::from_min_size(back, size)));
        assert_eq!(place(Some(pos2(1430.0, 10.0)), size, &[SCREEN]), Some(back), "a sliver can't be grabbed");
        assert_eq!(place(None, size, &[]), None);
    }

    #[test]
    fn when_it_hides() {
        let o = Overlay::default();
        let mut s = sample(0.0);
        assert!(visible(&s, &o, false));
        s.clock.rate = 0.0;
        assert!(!visible(&s, &o, false));
        assert!(visible(&s, &Overlay { hide_when_paused: false, ..o.clone() }, false));
        s.clock.rate = 1.0;
        s.status = Status::NoLyrics;
        assert!(!visible(&s, &o, false));
        assert!(visible(&s, &o, true), "it can be placed");
        s.status = Status::NeedsPermission;
        s.clock.rate = 0.0;
        assert!(visible(&s, &o, false), "the question is asked");
        assert!(!visible(&s, &Overlay { visible: false, ..o.clone() }, false));
        assert!(!visible(&State::default(), &Overlay { hide_when_paused: false, hide_without_lyrics: false, ..o }, false));
    }

    /// Draws without a window.
    fn with_painter(f: impl Fn(&Painter, Rect)) -> Vec<Shape> {
        let ctx = Context::default();
        ctx.set_fonts(crate::fonts::System::empty().definitions(None));
        let input = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(720.0, 200.0))), ..Default::default() };
        let mut out = ctx.run_ui(input, |ui| f(ui.painter(), ui.max_rect()));
        out.textures_delta.clear();
        std::mem::take(&mut out.shapes).into_iter().map(|s| s.shape).collect()
    }

    #[test]
    fn the_fill_stops_inside_the_character_being_sung() {
        with_painter(|p, _| {
            let g = lay_out(p, "abcd", 30.0, 500.0);
            let at = pos2(300.0, 0.0);
            let (row, c) = (&g.rows[0], g.rows[0].glyphs[2]);
            let end = sung_part(&g, at, 2.5)[0].max.x;
            assert!((end - (300.0 + row.pos.x + c.pos.x + c.advance_width / 2.0)).abs() < 0.01);
            assert!(sung_part(&g, at, 0.0).is_empty());
            assert!(sung_part(&g, at, 4.0)[0].max.x >= g.rect.max.x + 300.0);
        });
    }

    #[test]
    fn the_fill_goes_on_in_the_next_row() {
        with_painter(|p, _| {
            let g = lay_out(p, "one two three four", 30.0, 130.0);
            assert!(g.rows.len() > 1);
            let first = g.rows[0].glyphs.len() as f32;
            let parts = sung_part(&g, Pos2::ZERO, first + 1.0);
            assert_eq!(parts.len(), 2);
            assert!(parts[1].min.y >= parts[0].max.y - 1.0);
        });
    }

    #[test]
    fn a_long_line_shrinks_to_fit() {
        with_painter(|p, _| assert!(fit(p, &"long words ".repeat(12), 40.0, 600.0, 2).rows.len() <= 2));
    }

    #[test]
    fn everything_fits_in_the_window() {
        let o = Overlay::default();
        let s = sample(1000.0);
        let text = with_painter(|p, area| draw(p, Rect::from_min_size(area.min, size(&o, true, true)), &s, &o, 1000.0));
        let window = Rect::from_min_size(Pos2::ZERO, size(&o, true, true));
        let mut seen = 0;
        for t in text.iter().filter_map(|s| if let Shape::Text(t) = s { Some(t) } else { None }) {
            assert!(window.contains_rect(t.galley.rect.translate(t.pos.to_vec2())), "{:?}", t.galley.job.text);
            seen += 1;
        }
        assert!(seen > 4);
    }
}
