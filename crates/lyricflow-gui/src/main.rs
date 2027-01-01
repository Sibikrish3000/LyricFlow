//! `lyricflow-gui`: lyrics floating over the desktop, a menu-bar icon and a settings window.

// No console window behind the pop-over on Windows.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod control;
mod fonts;
#[cfg(target_os = "linux")]
mod layer;
#[cfg(target_os = "macos")]
mod mac;
mod overlay;
mod settings;
mod tray;
#[cfg(target_os = "linux")]
mod x11;

use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};

use eframe::egui::{self, Color32, CursorIcon, Pos2, Rect, Sense, Vec2, ViewportBuilder, ViewportCommand, ViewportId, pos2, vec2};
use lyricflow_core::{Command, Engine, Settings, State, Status, now_ms};
use tokio::sync::watch;

/// Changes are saved once they have settled this long, not on every step of a slider.
const SAVE_AFTER: Duration = Duration::from_millis(300);
/// How often to check that the overlay is still on a screen.
const CHECK_SCREENS: Duration = Duration::from_secs(3);
/// The strip at the right edge that changes the width.
const GRIP: f32 = 14.0;

const USAGE: &str = "Usage: lyricflow-gui [--settings | --quit] [--backend window|layer]
  --settings  open the settings, starting LyricFlow if it isn't running
  --quit      stop the running one
  --backend   Linux: how the pop-over is put on screen. Chosen for you without it";

#[derive(Clone, Copy, Debug, PartialEq)]
enum Backend {
    Window,
    Layer,
}

#[derive(Debug, Default, PartialEq)]
struct Options {
    request: Option<control::Request>,
    backend: Option<Backend>,
    /// Only the settings window, for a pop-over that can't open windows of its own.
    settings_window: Option<settings::Page>,
}

/// What was asked for on the command line.
fn asked(mut args: impl Iterator<Item = String>) -> anyhow::Result<Options> {
    let mut asked = Options::default();
    while let Some(a) = args.next() {
        match a.as_str() {
            "--settings" => asked.request = Some(control::Request::Settings),
            "--quit" => asked.request = Some(control::Request::Quit),
            "--backend" => {
                asked.backend = Some(match args.next().as_deref() {
                    Some("window") => Backend::Window,
                    Some("layer") => Backend::Layer,
                    _ => anyhow::bail!("--backend takes window or layer\n{USAGE}"),
                })
            }
            // Not for people: how a layer-surface pop-over starts its settings.
            "--settings-window" => asked.settings_window = Some(settings::Page::Display),
            "--settings-window=language" => asked.settings_window = Some(settings::Page::Language),
            _ => anyhow::bail!("unknown option {a}\n{USAGE}"),
        }
    }
    Ok(asked)
}

/// A windowed program has no console of its own, so `--help` and errors borrow the one it was started from.
#[cfg(windows)]
fn attach_console() {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn AttachConsole(process: u32) -> i32;
    }
    // SAFETY: takes no pointers; it fails harmlessly when there is no parent console.
    unsafe { AttachConsole(u32::MAX) };
}

fn main() -> anyhow::Result<()> {
    #[cfg(windows)]
    attach_console();
    if std::env::args().any(|a| a == "--help" || a == "-h") {
        println!("{USAGE}");
        return Ok(());
    }
    let options = asked(std::env::args().skip(1))?;
    // Without a Dock icon it is easy to start it twice.
    let path = Settings::default_path()?;
    let dir = path.parent().expect("it is in a folder").to_path_buf();
    std::fs::create_dir_all(&dir)?;
    // The settings process of a layer pop-over runs beside it.
    let running = std::fs::File::create(path.with_file_name(if options.settings_window.is_some() { "gui-settings.lock" } else { "gui.lock" }))?;
    if running.try_lock().is_err() {
        match options.request {
            Some(request) => return Ok(control::send(&dir, request)?),
            None => anyhow::bail!("lyricflow-gui is already running. Open its settings with --settings"),
        }
    }
    if options.request == Some(control::Request::Quit) {
        println!("lyricflow-gui isn't running");
        return Ok(());
    }
    // One left over from before isn't for this run.
    if options.settings_window.is_none() {
        control::take(&dir);
    }

    let runtime = tokio::runtime::Runtime::new()?;
    let engine = {
        let _inside = runtime.enter();
        Engine::builder().start()?
    };
    let open_settings = options.request == Some(control::Request::Settings);
    #[cfg(target_os = "linux")]
    if options.settings_window.is_none() {
        let wanted = options.backend.unwrap_or_else(|| if layer::available() { Backend::Layer } else { Backend::Window });
        if wanted == Backend::Layer {
            return layer::run(engine, runtime.handle(), dir, open_settings);
        }
    }
    #[cfg(not(target_os = "linux"))]
    if options.backend == Some(Backend::Layer) {
        anyhow::bail!("layer surfaces are a Wayland thing: leave out --backend");
    }
    let only_settings = options.settings_window;
    let viewport = ViewportBuilder::default()
        .with_title("LyricFlow")
        .with_icon(icon())
        .with_decorations(false)
        .with_transparent(true)
        .with_has_shadow(false)
        // The system would let any edge be dragged. The width has its own handle.
        .with_resizable(false)
        .with_always_on_top()
        .with_active(false)
        .with_taskbar(false)
        .with_mouse_passthrough(true)
        .with_inner_size([720.0, 160.0]);
    let viewport = match only_settings {
        Some(_) => settings_viewport(),
        None => viewport,
    };
    let native = eframe::NativeOptions {
        viewport,
        persist_window: false,
        #[cfg(target_os = "macos")]
        event_loop_builder: Some(Box::new(|b| {
            use winit::platform::macos::{ActivationPolicy, EventLoopBuilderExtMacOS};
            b.with_activation_policy(ActivationPolicy::Accessory).with_activate_ignoring_other_apps(false);
        })),
        // Wayland won't let a window place itself or stay on top, so go through XWayland.
        #[cfg(target_os = "linux")]
        event_loop_builder: Some(Box::new(|b| {
            use winit::platform::x11::EventLoopBuilderExtX11;
            if std::env::var_os("DISPLAY").is_some_and(|d| !d.is_empty()) {
                b.with_x11();
            }
        })),
        ..Default::default()
    };
    let handle = runtime.handle().clone();
    let app: eframe::AppCreator = Box::new(move |cc| {
        let mut app = App::build(&cc.egui_ctx, engine, &handle, dir, only_settings)?;
        app.window = cc.winit_window().cloned();
        #[cfg(target_os = "macos")]
        if let Some(w) = &app.window {
            mac::float(w);
        }
        if open_settings {
            app.open(settings::Page::Display);
        }
        Ok(Box::new(app))
    });
    eframe::run_native("lyricflow-gui", native, app).map_err(|e| anyhow::anyhow!("{e}"))
}

struct App {
    engine: Engine,
    state: watch::Receiver<Arc<State>>,
    /// The settings as edited here, a moment ahead of the saved ones in `seen`.
    draft: Settings,
    seen: Settings,
    draft_changed: Option<Instant>,
    settings: Option<settings::Page>,
    settings_focused: bool,
    window: Option<Arc<winit::window::Window>>,
    screens_checked: Option<Instant>,
    /// What the window was last told, so that it is told only changes.
    size: Vec2,
    passthrough: bool,
    dragged: bool,
    font: Option<String>,
    font_names: Vec<String>,
    /// `None` where there is nowhere to put an icon.
    menu: Option<tray::Menu>,
    requests: std::sync::mpsc::Receiver<control::Request>,
    /// Whether windows can be see-through. Only plain X11 can say no.
    composited: bool,
    /// Set for a layer surface, which can't open windows: the settings run as another process.
    apart: Option<Option<std::process::Child>>,
    /// This process is that other one: it shows only the settings.
    only_settings: Option<settings::Page>,
    monitors: Vec<String>,
    /// Read by the layer surface, which has no window to close.
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    closing: bool,
}

impl App {
    fn build(egui: &egui::Context, engine: Engine, runtime: &tokio::runtime::Handle, dir: std::path::PathBuf, only_settings: Option<settings::Page>) -> anyhow::Result<Self> {
        let state = engine.state();
        let settings = state.borrow().settings.clone();
        let mut fonts = fonts::System::load();
        egui.set_fonts(fonts.definitions(settings.overlay.font.as_deref()));
        let (ctx, mut changes) = (egui.clone(), engine.state());
        runtime.spawn(async move {
            while changes.changed().await.is_ok() {
                changes.borrow_and_update();
                ctx.request_repaint_of(ViewportId::ROOT);
            }
        });
        // Closing properly also stops the helper.
        let ctx = egui.clone();
        runtime.spawn(async move {
            stopped().await;
            ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Close);
        });
        let (asks, requests) = std::sync::mpsc::channel();
        let ctx = egui.clone();
        let pop_over = only_settings.is_none();
        runtime.spawn(async move {
            if !pop_over {
                return;
            }
            loop {
                tokio::time::sleep(Duration::from_millis(500)).await;
                if let Some(request) = control::take(&dir) {
                    if asks.send(request).is_err() {
                        return;
                    }
                    ctx.request_repaint_of(ViewportId::ROOT);
                }
            }
        });
        let menu = pop_over.then(|| tray::Menu::new(egui, runtime).inspect_err(|e| eprintln!("lyricflow-gui: no tray icon: {e:#}")).ok()).flatten();
        Ok(Self {
            engine,
            state,
            seen: settings.clone(),
            font: settings.overlay.font.clone(),
            draft: settings,
            draft_changed: None,
            settings: None,
            settings_focused: false,
            window: None,
            screens_checked: None,
            size: Vec2::ZERO,
            passthrough: true,
            dragged: false,
            font_names: fonts.names(),
            menu,
            requests,
            #[cfg(target_os = "linux")]
            composited: x11::composited(),
            #[cfg(not(target_os = "linux"))]
            composited: true,
            apart: None,
            only_settings,
            monitors: vec![],
            closing: false,
        })
    }

    /// Takes in changes made elsewhere, without losing ones made here that aren't saved yet.
    fn sync_settings(&mut self, s: &State) {
        if s.settings != self.seen {
            let mut next = s.settings.clone();
            merge(&mut next, &self.seen, &self.draft);
            self.draft = next;
            self.seen = s.settings.clone();
        }
    }

    fn save_settings(&mut self, ctx: &egui::Context, before: &Settings) {
        if self.draft != *before {
            self.draft_changed = Some(Instant::now());
        }
        let Some(changed) = self.draft_changed else { return };
        if let Some(wait) = SAVE_AFTER.checked_sub(changed.elapsed()) {
            ctx.request_repaint_after_for(wait, ViewportId::ROOT);
            return;
        }
        self.draft_changed = None;
        let (before, after) = (self.seen.clone(), self.draft.clone());
        self.engine.send(Command::edit(move |s| merge(s, &before, &after)));
    }

    fn menu_clicks(&mut self, ctx: &egui::Context, s: &State) {
        use tray::Item;
        while let Ok(request) = self.requests.try_recv() {
            match request {
                control::Request::Settings => self.open(settings::Page::Display),
                control::Request::Quit => ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Close),
            }
        }
        while let Some(item) = self.menu.as_ref().and_then(|m| m.clicked()) {
            match item {
                Item::Visible => self.draft.overlay.visible = !self.draft.overlay.visible,
                Item::Locked => self.draft.overlay.locked = !self.draft.overlay.locked,
                Item::Romanize => self.draft.romanize = !self.draft.romanize,
                // Sending lyrics out is switched on where it is explained.
                Item::Translate if !self.draft.online_language => self.open(settings::Page::Language),
                Item::Translate => self.draft.translate = !self.draft.translate,
                Item::Trust => self.engine.send(Command::TrustTiming(!s.song.trust_timing)),
                Item::Settings => self.open(settings::Page::Display),
                Item::Quit => ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Close),
            }
        }
        if let Some(menu) = &mut self.menu {
            menu.show(&self.draft, s);
        }
    }

    fn open(&mut self, page: settings::Page) {
        if self.apart.is_none() {
            self.settings = Some(page);
            self.settings_focused = false;
            return;
        }
        if self.settings_apart() {
            return;
        }
        let arg = if page == settings::Page::Language { "--settings-window=language" } else { "--settings-window" };
        match std::env::current_exe().and_then(|exe| std::process::Command::new(exe).arg(arg).spawn()) {
            Ok(child) => self.apart = Some(Some(child)),
            Err(e) => eprintln!("lyricflow-gui: can't open the settings: {e}"),
        }
    }

    /// Whether the settings process is running.
    fn settings_apart(&mut self) -> bool {
        match &mut self.apart {
            Some(Some(child)) => matches!(child.try_wait(), Ok(None)),
            _ => false,
        }
    }

    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    fn close_settings(&mut self) {
        if let Some(Some(child)) = &mut self.apart {
            let _ = child.kill();
            let _ = child.wait();
        }
    }

    /// The whole window of the settings process.
    fn settings_alone(&mut self, ui: &mut egui::Ui, s: &State, page: settings::Page) {
        let ctx = ui.ctx().clone();
        if self.monitors.is_empty() {
            self.monitors = self.window.iter().flat_map(|w| w.available_monitors()).filter_map(|m| m.name()).collect();
            // Some compositors have one listed twice.
            self.monitors.sort();
            self.monitors.dedup();
        }
        let before = self.draft.clone();
        let mut page = page;
        settings::show(ui, &mut page, &mut self.draft, s, &self.font_names, &self.monitors, |c| self.engine.send(c));
        self.only_settings = Some(page);
        self.save_settings(&ctx, &before);
        // Closing ends the process, so a change still waiting is saved now.
        if ctx.input(|i| i.viewport().close_requested()) && self.draft != self.seen {
            let (seen, draft) = (self.seen.clone(), self.draft.clone());
            if let Err(e) = Settings::default_path().and_then(|p| Settings::update(&p, |s| merge(s, &seen, &draft))) {
                eprintln!("lyricflow-gui: the last change wasn't saved: {e:#}");
            }
        }
    }

    /// Puts the overlay where it was left, or back on a screen if that one is gone.
    fn keep_on_screen(&mut self, ctx: &egui::Context) {
        if self.dragged || self.screens_checked.is_some_and(|t| t.elapsed() < CHECK_SCREENS) {
            return;
        }
        self.screens_checked = Some(Instant::now());
        let Some(w) = &self.window else { return };
        let screens: Vec<Rect> = w
            .available_monitors()
            .map(|m| {
                let (at, size) = (m.position().to_logical::<f32>(m.scale_factor()), m.size().to_logical::<f32>(m.scale_factor()));
                Rect::from_min_size(pos2(at.x, at.y), vec2(size.width, size.height))
            })
            .collect();
        let Some(to) = overlay::place(self.draft.overlay.position.map(Pos2::from), self.size, &screens) else { return };
        let here = ctx.input(|i| i.viewport().outer_rect);
        if here.is_none_or(|r| r.min.distance(to) > 1.0) {
            ctx.send_viewport_cmd(ViewportCommand::OuterPosition(to));
        }
    }

    fn drag(&mut self, ui: &mut egui::Ui) {
        let all = ui.max_rect();
        let ctx = ui.ctx().clone();
        let body = ui.interact(all.with_max_x(all.max.x - GRIP), ui.scope_id().with("move"), Sense::drag()).on_hover_cursor(CursorIcon::Grab);
        let grip = ui.interact(all.with_min_x(all.max.x - GRIP), ui.scope_id().with("width"), Sense::drag()).on_hover_cursor(CursorIcon::ResizeHorizontal);
        if body.hovered() || grip.hovered() || grip.dragged() {
            ui.painter().rect_filled(all, 12.0, Color32::from_black_alpha(90));
            ui.painter().rect_filled(Rect::from_center_size(pos2(all.max.x - GRIP / 2.0, all.center().y), vec2(3.0, 32.0)), 2.0, Color32::from_white_alpha(160));
        }
        if body.drag_started() {
            self.dragged = true;
            ctx.send_viewport_cmd(ViewportCommand::StartDrag);
        }
        if grip.dragged() {
            self.draft.overlay.width = (self.draft.overlay.width + grip.drag_delta().x).clamp(overlay::WIDTHS.0, overlay::WIDTHS.1);
        }
        if self.dragged
            && let Some(r) = ctx.input(|i| i.viewport().outer_rect)
        {
            #[cfg(target_os = "macos")]
            let held = mac::mouse_down();
            #[cfg(not(target_os = "macos"))]
            let held = ctx.input(|i| i.pointer.primary_down());
            self.dragged = follow(&mut self.draft.overlay.position, [r.min.x, r.min.y], held);
            ctx.request_repaint_after(Duration::from_millis(100));
        }
    }

    fn ask_permission(&self, ui: &mut egui::Ui, s: &State) {
        let app = s.track.as_ref().map(|t| t.app_id.as_str()).unwrap_or_default();
        let frame = egui::Frame::window(ui.style()).inner_margin(14.0);
        let area = Rect::from_center_size(ui.max_rect().center(), vec2(440.0f32.min(ui.max_rect().width()), 110.0));
        ui.scope_builder(egui::UiBuilder::new().max_rect(area), |ui| {
            frame.show(ui, |ui| {
                ui.vertical_centered(|ui| {
                    ui.strong(format!("Look up lyrics for what {app} plays?"));
                    ui.label("Its titles would be sent to lyric services.");
                    ui.add_space(6.0);
                    ui.columns(2, |c| {
                        if c[0].vertical_centered_justified(|ui| ui.button("Always")).inner.clicked() {
                            self.engine.send(Command::Allow(true));
                        }
                        if c[1].vertical_centered_justified(|ui| ui.button("Never")).inner.clicked() {
                            self.engine.send(Command::Allow(false));
                        }
                    });
                });
            });
        });
    }

    fn settings_window(&mut self, ctx: &egui::Context, s: &State) {
        let Some(mut page) = self.settings else { return };
        let id = ViewportId::from_hash_of("settings");
        let closed = ctx.show_viewport_immediate(id, settings_viewport(), |ui, _| {
            settings::show(ui, &mut page, &mut self.draft, s, &self.font_names, &[], |c| self.engine.send(c));
            ui.input(|i| i.viewport().close_requested())
        });
        if !self.settings_focused {
            self.settings_focused = true;
            ctx.send_viewport_cmd_to(id, ViewportCommand::Focus);
        }
        self.settings = (!closed).then_some(page);
    }
}

impl App {
    /// What happens whether or not anything is drawn.
    fn tick(&mut self, ctx: &egui::Context) {
        let s = self.state.borrow_and_update().clone();
        self.sync_settings(&s);
        let before = self.draft.clone();
        self.menu_clicks(ctx, &s);
        self.save_settings(ctx, &before);
    }

    fn draw(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let s = self.state.borrow().clone();
        if let Some(page) = self.only_settings {
            return self.settings_alone(ui, &s, page);
        }
        let before = self.draft.clone();
        let now = now_ms();

        if self.font != self.draft.overlay.font {
            self.font = self.draft.overlay.font.clone();
            ctx.set_fonts(fonts::System::load().definitions(self.font.as_deref()));
        }
        // While settings are open it always shows, so that it can be placed.
        let placing = self.settings.is_some() || self.settings_apart();
        if placing && self.apart.is_some() {
            // Nothing else says when that process has ended.
            ctx.request_repaint_after(Duration::from_millis(500));
        }
        let asking = s.status == Status::NeedsPermission && self.draft.overlay.visible;
        let shown = overlay::visible(&s, &self.draft.overlay, placing);
        // A hidden window would stop egui, settings included. So it stays, empty, and
        // lets clicks through.
        let passthrough = !shown || (self.draft.overlay.locked && !asking);
        if shown {
            if asking {
                self.ask_permission(ui, &s);
            } else {
                if !passthrough {
                    self.drag(ui);
                }
                let sample = (placing && overlay::words(&s).is_none()).then(|| overlay::sample(now));
                let mut look = self.draft.overlay.clone();
                if !self.composited {
                    // Nothing can show through, so it is solid rather than black where clear.
                    let [r, g, b, _] = look.background;
                    look.background = [r, g, b, 255];
                }
                overlay::draw(ui.painter(), ui.max_rect(), sample.as_ref().unwrap_or(&s), &look, now);
                if let Some(d) = sample.as_ref().unwrap_or(&s).moves_in(now) {
                    ctx.request_repaint_after(d);
                }
            }
        }
        if passthrough != self.passthrough {
            self.passthrough = passthrough;
            ctx.send_viewport_cmd(ViewportCommand::MousePassthrough(passthrough));
        }
        let size = overlay::size(&self.draft.overlay, self.draft.romanize, self.draft.translate);
        let is = ctx.input(|i| i.viewport().inner_rect).map(|r| r.size());
        if size != self.size || is.is_some_and(|is| (is - size).abs().max_elem() > 1.0) {
            self.size = size;
            self.screens_checked = None;
            ctx.send_viewport_cmd(ViewportCommand::InnerSize(size));
        }
        self.keep_on_screen(&ctx);
        self.settings_window(&ctx, &s);
        self.save_settings(&ctx, &before);
    }
}

impl eframe::App for App {
    fn logic(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        self.tick(ctx);
    }

    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        self.draw(ui);
    }

    fn clear_color(&self, _: &egui::Visuals) -> [f32; 4] {
        [0.0; 4]
    }
}

fn icon() -> Arc<egui::IconData> {
    static ICON: LazyLock<Arc<egui::IconData>> = LazyLock::new(|| {
        let png = include_bytes!("../../../packaging/icons/lyricflow.png");
        Arc::new(eframe::icon_data::from_png_bytes(png).expect("our own png"))
    });
    ICON.clone()
}

fn settings_viewport() -> ViewportBuilder {
    ViewportBuilder::default().with_title("LyricFlow Settings").with_icon(icon()).with_inner_size([760.0, 600.0]).with_min_inner_size([620.0, 420.0])
}

/// Being asked to stop from a terminal.
async fn stopped() {
    #[cfg(unix)]
    if let Ok(mut term) = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {}
            _ = term.recv() => {}
        }
        return;
    }
    let _ = tokio::signal::ctrl_c().await;
}

/// Remembers where a drag has taken the window. `false` once it is over: the button is up
/// and the window has stopped. The window hasn't moved yet when a drag begins.
fn follow(saved: &mut Option<[f32; 2]>, at: [f32; 2], held: bool) -> bool {
    let moved = *saved != Some(at);
    *saved = Some(at);
    moved || held
}

/// Carries what changed between `before` and `after` over to `to`, and nothing else: the
/// terminal app may have changed the rest.
fn merge(to: &mut Settings, before: &Settings, after: &Settings) {
    macro_rules! fields {
        ($($f:ident),*) => { $(if before.$f != after.$f { to.$f = after.$f.clone(); })* };
    }
    fields!(romanize, translate, online_language, target_language, offset_ms, sources, disabled_sources, apps, overlay);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn options_are_understood() {
        let ask = |a: &[&str]| asked(a.iter().map(|a| a.to_string()));
        assert_eq!(ask(&[]).unwrap(), Options::default());
        assert_eq!(ask(&["--quit"]).unwrap().request, Some(control::Request::Quit));
        assert_eq!(ask(&["--backend", "layer", "--settings"]).unwrap().backend, Some(Backend::Layer));
        assert!(ask(&["--backend", "wall"]).is_err());
        assert!(ask(&["--help-me"]).is_err());
    }

    #[test]
    fn a_drag_lasts_until_the_button_is_let_go() {
        let mut saved = Some([1.0, 1.0]);
        assert!(follow(&mut saved, [1.0, 1.0], true), "not moved yet");
        assert!(follow(&mut saved, [5.0, 5.0], true));
        assert!(follow(&mut saved, [9.0, 9.0], false), "the last step");
        assert!(!follow(&mut saved, [9.0, 9.0], false));
        assert_eq!(saved, Some([9.0, 9.0]));
    }

    #[test]
    fn merging_keeps_what_others_changed() {
        let before = Settings::default();
        let (mut after, mut file) = (before.clone(), before.clone());
        (after.offset_ms, file.translate) = (5, true);
        merge(&mut file, &before, &after);
        assert_eq!((file.offset_ms, file.translate), (5, true));
    }
}
