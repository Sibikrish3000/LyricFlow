//! The settings window.

use eframe::egui::{self, Color32, ComboBox, DragValue, Grid, Panel, RichText, ScrollArea, Sense, Slider, Ui, vec2};
use lyricflow_core::{Command, Settings, State, now_ms, sources};

use crate::overlay;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Page {
    Display,
    Lyrics,
    Language,
    Apps,
    About,
}

const PAGES: [(Page, &str); 5] = [(Page::Display, "Display"), (Page::Lyrics, "Lyrics"), (Page::Language, "Language"), (Page::Apps, "Apps"), (Page::About, "About")];

const LANGUAGES: &[(&str, &str)] = &[
    ("ar", "Arabic"),
    ("bn", "Bengali"),
    ("zh-CN", "Chinese (Simplified)"),
    ("zh-TW", "Chinese (Traditional)"),
    ("nl", "Dutch"),
    ("en", "English"),
    ("fr", "French"),
    ("de", "German"),
    ("hi", "Hindi"),
    ("id", "Indonesian"),
    ("it", "Italian"),
    ("ja", "Japanese"),
    ("ko", "Korean"),
    ("ml", "Malayalam"),
    ("pl", "Polish"),
    ("pt", "Portuguese"),
    ("ru", "Russian"),
    ("es", "Spanish"),
    ("ta", "Tamil"),
    ("te", "Telugu"),
    ("th", "Thai"),
    ("tr", "Turkish"),
    ("uk", "Ukrainian"),
    ("vi", "Vietnamese"),
];

pub fn show(ui: &mut Ui, page: &mut Page, draft: &mut Settings, s: &State, fonts: &[String], send: impl Fn(Command)) {
    Panel::left("pages").exact_size(150.0).resizable(false).show(ui, |ui| {
        ui.add_space(12.0);
        for (p, name) in PAGES {
            ui.add_space(2.0);
            if ui.add_sized([ui.available_width(), 28.0], egui::Button::selectable(*page == p, name)).clicked() {
                *page = p;
            }
        }
    });
    egui::CentralPanel::default().show(ui, |ui| {
        if let Some(p) = &s.problem {
            ui.colored_label(ui.visuals().warn_fg_color, p);
            ui.separator();
        }
        if *page == Page::Display {
            preview(ui, draft);
        }
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            ui.add_space(8.0);
            match page {
                Page::Display => display(ui, draft, fonts),
                Page::Lyrics => lyrics(ui, draft),
                Page::Language => language(ui, draft),
                Page::Apps => apps(ui, draft),
                Page::About => about(ui, send),
            }
        });
    });
}

fn note(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).weak());
}

/// The overlay as it will look, on something like a desktop.
fn preview(ui: &mut Ui, draft: &Settings) {
    let now = now_ms();
    let mut o = draft.overlay.clone();
    o.width = ui.available_width();
    // Large type would take the whole window.
    o.font_size = o.font_size.min(40.0);
    let size = overlay::size(&o, draft.romanize, draft.translate);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), size.y), Sense::hover());
    let painter = ui.painter().with_clip_rect(rect);
    let halves = rect.split_left_right_at_fraction(0.5);
    painter.rect_filled(halves.0, 0.0, Color32::from_rgb(38, 70, 83));
    painter.rect_filled(halves.1, 0.0, Color32::from_rgb(214, 205, 190));
    let mut s = overlay::sample(now);
    if let Some(l) = s.lyrics.as_mut().map(std::sync::Arc::make_mut) {
        for line in &mut l.lines {
            line.romanized.take_if(|_| !draft.romanize);
            line.translated.take_if(|_| !draft.translate);
        }
    }
    overlay::draw(&painter, rect, &s, &o, now);
    ui.ctx().request_repaint();
}

fn display(ui: &mut Ui, draft: &mut Settings, fonts: &[String]) {
    let o = &mut draft.overlay;
    Grid::new("display").num_columns(2).spacing([24.0, 10.0]).show(ui, |ui| {
        ui.label("Font");
        ComboBox::from_id_salt("font").width(240.0).selected_text(o.font.as_deref().unwrap_or("Standard")).show_ui(ui, |ui| {
            ui.selectable_value(&mut o.font, None, "Standard");
            for f in fonts {
                ui.selectable_value(&mut o.font, Some(f.clone()), f);
            }
        });
        ui.end_row();
        ui.label("Size");
        ui.add(Slider::new(&mut o.font_size, overlay::FONT_SIZES.0..=overlay::FONT_SIZES.1).step_by(1.0));
        ui.end_row();
        ui.label("Width");
        ui.add(Slider::new(&mut o.width, overlay::WIDTHS.0..=overlay::WIDTHS.1).step_by(10.0));
        ui.end_row();
        for (name, c) in [("Sung", &mut o.sung), ("Not sung yet", &mut o.unsung), ("Outline", &mut o.outline), ("Background", &mut o.background)] {
            ui.label(name);
            ui.color_edit_button_srgba_unmultiplied(c);
            ui.end_row();
        }
    });
    ui.add_space(12.0);
    ui.checkbox(&mut o.visible, "Show lyrics over the desktop");
    ui.checkbox(&mut o.show_next, "Show the next line");
    ui.checkbox(&mut o.locked, "Lock in place, and let clicks through");
    ui.checkbox(&mut o.hide_when_paused, "Hide when paused");
    ui.checkbox(&mut o.hide_without_lyrics, "Hide when there are no lyrics");
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        if ui.button("Move to the standard place").clicked() {
            o.position = None;
        }
        if ui.button("Reset all of this").clicked() {
            *o = Default::default();
        }
    });
    note(ui, "While it isn't locked, drag the lyrics to move them, or their right edge to change the width.");
}

fn lyrics(ui: &mut Ui, draft: &mut Settings) {
    ui.horizontal(|ui| {
        ui.label("Show lyrics later by");
        ui.add(DragValue::new(&mut draft.offset_ms).range(-5000..=5000).speed(10).suffix(" ms"));
        if draft.offset_ms != 0 && ui.button("Reset").clicked() {
            draft.offset_ms = 0;
        }
    });
    note(ui, "For every song, to make up for slow speakers. Less than zero shows them sooner.");
    ui.add_space(16.0);
    ui.strong("Sources");
    note(ui, "Word-by-word lyrics always win. The order decides between equals.");
    ui.add_space(4.0);
    let mut order = ordered(&draft.sources);
    let mut swap = None;
    Grid::new("sources").num_columns(3).spacing([16.0, 6.0]).show(ui, |ui| {
        for (i, name) in order.iter().enumerate() {
            let mut on = !draft.disabled_sources.contains(name);
            if ui.checkbox(&mut on, name).changed() {
                draft.disabled_sources.retain(|d| d != name);
                if !on {
                    draft.disabled_sources.push(name.clone());
                }
            }
            if ui.add_enabled(i > 0, egui::Button::new("Up")).clicked() {
                swap = Some((i, i - 1));
            }
            if ui.add_enabled(i + 1 < order.len(), egui::Button::new("Down")).clicked() {
                swap = Some((i, i + 1));
            }
            ui.end_row();
        }
    });
    if let Some((a, b)) = swap {
        order.swap(a, b);
        draft.sources = order;
    }
}

/// Every source, the user's order first.
fn ordered(chosen: &[String]) -> Vec<String> {
    let all: Vec<String> = sources::defaults().iter().map(|s| s.name().to_owned()).collect();
    let mut out: Vec<String> = chosen.iter().filter(|c| all.contains(c)).cloned().collect();
    out.extend(all.into_iter().filter(|a| !chosen.contains(a)));
    out
}

fn language(ui: &mut Ui, draft: &mut Settings) {
    ui.checkbox(&mut draft.romanize, "Romanization");
    note(ui, "How the words sound, in Latin letters. Japanese is done on this computer. The first time, a dictionary of about 10 MB is downloaded.");
    ui.add_space(14.0);
    ui.checkbox(&mut draft.online_language, "Use online language services");
    note(ui, "Sends the lyrics of what you play to Better Lyrics' Unison, or to Google when that is busy. Translation needs it, and so does romanizing anything but Japanese.");
    ui.add_space(14.0);
    ui.add_enabled_ui(draft.online_language, |ui| {
        ui.checkbox(&mut draft.translate, "Translation");
        ui.horizontal(|ui| {
            ui.label("Translate to");
            let to = &mut draft.target_language;
            let name = LANGUAGES.iter().find(|(code, _)| code == to).map_or(to.as_str(), |(_, n)| n).to_owned();
            ComboBox::from_id_salt("language").width(200.0).selected_text(name).show_ui(ui, |ui| {
                for (code, name) in LANGUAGES {
                    ui.selectable_value(to, (*code).to_owned(), *name);
                }
            });
        });
    });
}

fn apps(ui: &mut Ui, draft: &mut Settings) {
    note(ui, "Music apps are looked up by themselves. Browsers and other apps only if you allow it, because the titles of what they play are sent to lyric services.");
    ui.add_space(10.0);
    if draft.apps.is_empty() {
        ui.label("No other app has played anything yet.");
    }
    let mut forget = None;
    Grid::new("apps").num_columns(2).spacing([24.0, 6.0]).show(ui, |ui| {
        for (app, allowed) in &mut draft.apps {
            ui.checkbox(allowed, app);
            if ui.button("Ask again").clicked() {
                forget = Some(app.clone());
            }
            ui.end_row();
        }
    });
    if let Some(app) = forget {
        draft.apps.remove(&app);
    }
}

fn about(ui: &mut Ui, send: impl Fn(Command)) {
    ui.heading("LyricFlow");
    ui.label(format!("Version {}", env!("CARGO_PKG_VERSION")));
    ui.add_space(8.0);
    ui.label(
        "Free software under the GNU General Public License, version 3. It builds on aeri, Prism and mediaremote-adapter. THIRD_PARTY.md in the source says what came from where.",
    );
    ui.add_space(16.0);
    if ui.button("Clear saved lyrics").clicked() {
        send(Command::ClearCache);
    }
    note(ui, "Lyrics and translations are fetched again when needed. Your choices for songs stay.");
}

#[cfg(test)]
mod tests {
    use eframe::egui::{Context, RawInput, Rect};

    use super::*;

    #[test]
    fn the_order_has_every_source_once() {
        let all = ordered(&[]);
        let o = ordered(&["NetEase".into(), "Gone".into()]);
        assert_eq!((o.len(), o[0].as_str()), (all.len(), "NetEase"));
    }

    #[test]
    fn looking_at_a_page_changes_nothing() {
        let ctx = Context::default();
        ctx.set_fonts(crate::fonts::System::empty().definitions(None));
        let mut draft = Settings::default();
        draft.online_language = true;
        draft.apps.insert("com.example".into(), true);
        let before = draft.clone();
        for (mut page, _) in PAGES {
            for _ in 0..2 {
                let input = RawInput { screen_rect: Some(Rect::from_min_size(Default::default(), vec2(760.0, 600.0))), ..Default::default() };
                let mut out = ctx.run_ui(input, |ui| show(ui, &mut page, &mut draft, &State::default(), &["Font".into()], |_| panic!("nothing was pressed")));
                out.textures_delta.clear();
            }
        }
        assert_eq!(draft, before);
    }
}
