//! The icon in the menu bar or tray, and its menu: the same on every system.

use std::sync::mpsc;

use eframe::egui;
use lyricflow_core::{Settings, State};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Item {
    Visible,
    Locked,
    Romanize,
    Translate,
    Trust,
    Settings,
    Quit,
}

const ITEMS: [(Item, &str); 7] = [
    (Item::Visible, "Show Lyrics"),
    (Item::Locked, "Lock in Place"),
    (Item::Romanize, "Romanization"),
    (Item::Translate, "Translation"),
    (Item::Trust, "Follow Although Timing May Be Off"),
    (Item::Settings, "Settings…"),
    (Item::Quit, "Quit LyricFlow"),
];

/// Whether a line goes above this one.
fn starts_a_group(item: Item) -> bool {
    matches!(item, Item::Romanize | Item::Settings | Item::Quit)
}

/// The tick, for the items that have one.
fn ticked(item: Item, settings: &Settings, s: &State) -> Option<bool> {
    Some(match item {
        Item::Visible => settings.overlay.visible,
        Item::Locked => settings.overlay.locked,
        Item::Romanize => settings.romanize,
        Item::Translate => settings.translate && settings.online_language,
        Item::Trust => s.timing_off && s.song.trust_timing,
        Item::Settings | Item::Quit => return None,
    })
}

/// A white note, for the systems whose icons are pictures.
#[cfg_attr(target_os = "macos", allow(dead_code))]
fn icon_rgba(size: u32) -> Vec<u8> {
    let s = size as f32;
    let on = |x: f32, y: f32| {
        let head = ((x - 0.36) / 0.18).powi(2) + ((y - 0.75) / 0.14).powi(2) <= 1.0;
        let stem = (0.46..0.56).contains(&x) && (0.14..0.75).contains(&y);
        let flag = (0.56..0.76).contains(&x) && (0.14..0.30).contains(&y);
        head || stem || flag
    };
    (0..size * size).flat_map(|i| if on((i % size) as f32 / s, (i / size) as f32 / s) { [255, 255, 255, 255] } else { [0; 4] }).collect()
}

#[cfg(any(target_os = "macos", windows))]
mod system {
    use std::sync::Arc;

    use tray_icon::menu::{CheckMenuItem, MenuEvent, MenuItem, PredefinedMenuItem};
    use tray_icon::{TrayIcon, TrayIconBuilder};

    use super::*;

    pub struct Menu {
        _icon: TrayIcon,
        checks: Vec<(Item, CheckMenuItem)>,
        clicks: mpsc::Receiver<Item>,
    }

    impl Menu {
        pub fn new(ctx: &egui::Context, _: &tokio::runtime::Handle) -> anyhow::Result<Self> {
            let menu = tray_icon::menu::Menu::new();
            let mut checks = vec![];
            for (i, (item, name)) in ITEMS.into_iter().enumerate() {
                let id = i.to_string();
                if starts_a_group(item) {
                    menu.append(&PredefinedMenuItem::separator())?;
                }
                if matches!(item, Item::Settings | Item::Quit) {
                    menu.append(&MenuItem::with_id(id, name, true, None))?;
                } else {
                    let check = CheckMenuItem::with_id(id, name, true, false, None);
                    menu.append(&check)?;
                    checks.push((item, check));
                }
            }
            let (tx, clicks) = mpsc::channel();
            let ctx = ctx.clone();
            MenuEvent::set_event_handler(Some(Arc::new(move |e: MenuEvent| {
                if let Some((item, _)) = e.id.0.parse::<usize>().ok().and_then(|i| ITEMS.get(i)) {
                    let _ = tx.send(*item);
                    ctx.request_repaint_of(egui::ViewportId::ROOT);
                }
            })));
            let builder = TrayIconBuilder::new().with_tooltip("LyricFlow").with_menu(Box::new(menu));
            #[cfg(target_os = "macos")]
            let builder = builder.with_title("♪");
            #[cfg(windows)]
            let builder = builder.with_icon(tray_icon::Icon::from_rgba(icon_rgba(32), 32, 32)?);
            Ok(Self { _icon: builder.build()?, checks, clicks })
        }

        pub fn clicked(&self) -> Option<Item> {
            self.clicks.try_recv().ok()
        }

        /// Makes the ticks say what is so.
        pub fn show(&mut self, settings: &Settings, s: &State) {
            for (item, check) in &self.checks {
                let on = ticked(*item, settings, s).unwrap_or_default();
                if check.is_checked() != on {
                    check.set_checked(on);
                }
                if *item == Item::Trust && check.is_enabled() != s.timing_off {
                    check.set_enabled(s.timing_off);
                }
            }
        }
    }
}

#[cfg(target_os = "linux")]
mod system {
    use ksni::TrayMethods;
    use ksni::menu::{CheckmarkItem, MenuItem, StandardItem};

    use super::*;

    struct Tray {
        ticks: [bool; ITEMS.len()],
        can_trust: bool,
        clicks: mpsc::Sender<Item>,
        ctx: egui::Context,
    }

    impl Tray {
        fn click(&mut self, item: Item) {
            let _ = self.clicks.send(item);
            self.ctx.request_repaint_of(egui::ViewportId::ROOT);
        }
    }

    impl ksni::Tray for Tray {
        fn id(&self) -> String {
            "lyricflow".into()
        }

        fn title(&self) -> String {
            "LyricFlow".into()
        }

        fn icon_pixmap(&self) -> Vec<ksni::Icon> {
            // ARGB, where `icon_rgba` is RGBA.
            let data = icon_rgba(32).as_chunks::<4>().0.iter().flat_map(|p| [p[3], p[0], p[1], p[2]]).collect();
            vec![ksni::Icon { width: 32, height: 32, data }]
        }

        fn menu(&self) -> Vec<MenuItem<Self>> {
            let mut menu = vec![];
            for (i, (item, name)) in ITEMS.into_iter().enumerate() {
                if starts_a_group(item) {
                    menu.push(MenuItem::Separator);
                }
                let label = name.to_owned();
                let activate = Box::new(move |t: &mut Self, _| t.click(item));
                menu.push(if matches!(item, Item::Settings | Item::Quit) {
                    StandardItem { label, activate, ..Default::default() }.into()
                } else {
                    CheckmarkItem { label, checked: self.ticks[i], enabled: item != Item::Trust || self.can_trust, activate, ..Default::default() }.into()
                });
            }
            menu
        }
    }

    pub struct Menu {
        handle: ksni::Handle<Tray>,
        runtime: tokio::runtime::Handle,
        shown: ([bool; ITEMS.len()], bool),
        clicks: mpsc::Receiver<Item>,
    }

    impl Menu {
        /// Without a tray to show it, as on plain GNOME, this still succeeds: one may come.
        pub fn new(ctx: &egui::Context, runtime: &tokio::runtime::Handle) -> anyhow::Result<Self> {
            let (tx, clicks) = mpsc::channel();
            let shown = ([false; ITEMS.len()], false);
            let tray = Tray { ticks: shown.0, can_trust: shown.1, clicks: tx, ctx: ctx.clone() };
            let handle = runtime.block_on(tray.assume_sni_available(true).spawn())?;
            Ok(Self { handle, runtime: runtime.clone(), shown, clicks })
        }

        pub fn clicked(&self) -> Option<Item> {
            self.clicks.try_recv().ok()
        }

        pub fn show(&mut self, settings: &Settings, s: &State) {
            let next = (ITEMS.map(|(item, _)| ticked(item, settings, s).unwrap_or_default()), s.timing_off);
            if next != self.shown {
                self.shown = next;
                let handle = self.handle.clone();
                self.runtime.spawn(async move {
                    handle.update(|t| (t.ticks, t.can_trust) = next).await;
                });
            }
        }
    }
}

pub use system::Menu;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_icon_has_something_on_it() {
        let icon = icon_rgba(32);
        assert_eq!(icon.len(), 32 * 32 * 4);
        let white = icon.as_chunks::<4>().0.iter().filter(|p| p[3] == 255).count();
        assert!((100..600).contains(&white), "{white}");
    }
}
