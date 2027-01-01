//! What egui can't do on macOS: float over full-screen apps, and the menu-bar icon.

use std::sync::{Arc, mpsc};

use eframe::egui;
use lyricflow_core::{Settings, State};
use objc2_app_kit::{NSEvent, NSView, NSWindowCollectionBehavior};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use tray_icon::menu::{CheckMenuItem, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{TrayIcon, TrayIconBuilder};

/// Above the menu bar's level, which full-screen apps don't cover (`NSStatusWindowLevel`).
const LEVEL: isize = 25;

/// On every Space, full-screen ones too, and out of the window switchers.
pub fn float(window: &winit::window::Window) {
    let Ok(RawWindowHandle::AppKit(h)) = window.window_handle().map(|h| h.as_raw()) else { return };
    // SAFETY: winit's handle points to the window's NSView, which lives as long as `window`,
    // and eframe creates apps on the main thread.
    let view: &NSView = unsafe { h.ns_view.cast().as_ref() };
    if let Some(w) = view.window() {
        w.setCollectionBehavior(
            NSWindowCollectionBehavior::CanJoinAllSpaces
                | NSWindowCollectionBehavior::FullScreenAuxiliary
                | NSWindowCollectionBehavior::Stationary
                | NSWindowCollectionBehavior::IgnoresCycle,
        );
        w.setLevel(LEVEL);
    }
}

/// The left button, even while the system is moving the window and egui hears nothing of it.
pub fn mouse_down() -> bool {
    NSEvent::pressedMouseButtons() & 1 != 0
}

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

pub struct Menu {
    _icon: TrayIcon,
    checks: Vec<(Item, CheckMenuItem)>,
    clicks: mpsc::Receiver<Item>,
}

impl Menu {
    pub fn new(ctx: &egui::Context) -> anyhow::Result<Self> {
        let menu = tray_icon::menu::Menu::new();
        let mut checks = vec![];
        for (i, (item, name)) in ITEMS.into_iter().enumerate() {
            let id = i.to_string();
            if matches!(item, Item::Romanize | Item::Settings | Item::Quit) {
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
        let icon = TrayIconBuilder::new().with_title("♪").with_tooltip("LyricFlow").with_menu(Box::new(menu)).build()?;
        Ok(Self { _icon: icon, checks, clicks })
    }

    pub fn clicked(&self) -> Option<Item> {
        self.clicks.try_recv().ok()
    }

    /// Makes the ticks say what is so.
    pub fn show(&self, settings: &Settings, s: &State) {
        for (item, check) in &self.checks {
            let on = match item {
                Item::Visible => settings.overlay.visible,
                Item::Locked => settings.overlay.locked,
                Item::Romanize => settings.romanize,
                Item::Translate => settings.translate && settings.online_language,
                Item::Trust => s.timing_off && s.song.trust_timing,
                Item::Settings | Item::Quit => continue,
            };
            if check.is_checked() != on {
                check.set_checked(on);
            }
            if *item == Item::Trust && check.is_enabled() != s.timing_off {
                check.set_enabled(s.timing_off);
            }
        }
    }
}
