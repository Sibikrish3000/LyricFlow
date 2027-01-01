//! The pop-over as a layer surface, for Wayland compositors with `wlr-layer-shell` (KDE,
//! Sway, Hyprland, niri, COSMIC), where a plain window can't place itself or stay on top.
//!
//! It runs the same [`App`] as the window does, and does what that asks of a window (size,
//! click-through, dragging, closing) with margins and an input region instead.

use std::num::NonZeroU32;
use std::ptr::NonNull;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::Context as _;
use eframe::egui::{self, Pos2, Rect, Vec2, ViewportCommand, ViewportId, pos2, vec2};
use egui_glow::glow;
use glutin::config::{ConfigTemplateBuilder, GlConfig};
use glutin::context::{ContextApi, ContextAttributesBuilder, NotCurrentGlContext, PossiblyCurrentContext, PossiblyCurrentGlContext};
use glutin::display::{Display, DisplayApiPreference, GlDisplay};
use glutin::surface::{GlSurface, Surface, SurfaceAttributesBuilder, SwapInterval, WindowSurface};
use lyricflow_core::Engine;
use raw_window_handle::{RawDisplayHandle, RawWindowHandle, WaylandDisplayHandle, WaylandWindowHandle};
use smithay_client_toolkit::compositor::{CompositorHandler, CompositorState, Region};
use smithay_client_toolkit::output::{OutputHandler, OutputState};
use smithay_client_toolkit::reexports::calloop::{EventLoop, ping::make_ping};
use smithay_client_toolkit::reexports::calloop_wayland_source::WaylandSource;
use smithay_client_toolkit::registry::{ProvidesRegistryState, RegistryState};
use smithay_client_toolkit::seat::pointer::{PointerEvent, PointerEventKind, PointerHandler};
use smithay_client_toolkit::seat::relative_pointer::{RelativeMotionEvent, RelativePointerHandler, RelativePointerState};
use smithay_client_toolkit::seat::{Capability, SeatHandler, SeatState};
use smithay_client_toolkit::shell::WaylandSurface;
use smithay_client_toolkit::shell::wlr_layer::{Anchor, KeyboardInteractivity, Layer, LayerShell, LayerShellHandler, LayerSurface, LayerSurfaceConfigure};
use smithay_client_toolkit::{
    delegate_compositor, delegate_layer, delegate_output, delegate_pointer, delegate_registry, delegate_relative_pointer, delegate_seat, registry_handlers,
};
use wayland_client::globals::registry_queue_init;
use wayland_client::protocol::{wl_output, wl_pointer, wl_seat, wl_surface};
use wayland_client::{Connection, Proxy, QueueHandle};
use wayland_protocols::wp::relative_pointer::zv1::client::zwp_relative_pointer_v1::ZwpRelativePointerV1;

use crate::{App, overlay, settings};

/// A compositor stops asking for frames of what can't be seen; the menu still has to work.
const FRAME_WAIT: Duration = Duration::from_secs(1);

/// Whether the compositor offers layer surfaces.
pub fn available() -> bool {
    let Ok(conn) = Connection::connect_to_env() else { return false };
    let Ok((globals, _queue)) = registry_queue_init::<Pop>(&conn) else { return false };
    globals.contents().with_list(|l| l.iter().any(|g| g.interface == "zwlr_layer_shell_v1"))
}

/// Top and left margins that put the pop-over where it was left, all of it on the output,
/// else low in the middle.
fn margins(saved: Option<[f32; 2]>, size: Vec2, output: Vec2) -> (i32, i32) {
    let [x, y] = saved.unwrap_or([(output.x - size.x) / 2.0, output.y - size.y - 100.0]);
    let within = |at: f32, free: f32| at.clamp(0.0, free.max(0.0)).round() as i32;
    (within(y, output.y - size.y), within(x, output.x - size.x))
}

/// The wanted monitor, else the one it is on, else the first.
fn pick(names: &[Option<String>], wanted: Option<&str>, current: Option<usize>) -> Option<usize> {
    let found = wanted.and_then(|w| names.iter().position(|n| n.as_deref() == Some(w)));
    found.or(current).or((!names.is_empty()).then_some(0))
}

/// One layer surface, on one output. The field order drops the EGL surface first.
struct Shown {
    egl: Surface<WindowSurface>,
    layer: LayerSurface,
    output: wl_output::WlOutput,
    configured: bool,
    /// Top, left, width, height, scale and click-through, as last told to the compositor.
    told: Option<(i32, i32, u32, u32, i32, bool)>,
}

struct Gpu {
    context: PossiblyCurrentContext,
    painter: egui_glow::Painter,
}

struct Pop {
    registry: RegistryState,
    outputs: OutputState,
    seats: SeatState,
    compositor: CompositorState,
    layers: LayerShell,
    qh: QueueHandle<Pop>,
    relative: RelativePointerState,
    pointer: Option<(wl_pointer::WlPointer, Option<ZwpRelativePointerV1>)>,
    shown: Option<Shown>,
    events: Vec<egui::Event>,
    /// Whether a button is down, and how far the mouse has gone since, not yet followed.
    held: bool,
    moved: Vec2,
    margins: (i32, i32),
    size: Vec2,
    scale: i32,
    passthrough: bool,
    due: Option<Instant>,
    frame_asked: Option<Instant>,
}

impl Pop {
    fn redraw(&mut self) {
        self.due = Some(Instant::now());
    }

    fn output_size(&self, output: &wl_output::WlOutput) -> Vec2 {
        let size = self.outputs.info(output).and_then(|i| {
            let mode = i.modes.iter().find(|m| m.current).map(|m| (m.dimensions.0 / i.scale_factor, m.dimensions.1 / i.scale_factor));
            i.logical_size.or(mode)
        });
        size.map_or(vec2(1920.0, 1080.0), |(w, h)| vec2(w as f32, h as f32))
    }

    /// Makes the surface, or moves it to another output. Nothing while there are no outputs.
    fn place(&mut self, app: &App, display: &Display, config: &glutin::config::Config) -> anyhow::Result<()> {
        let all: Vec<wl_output::WlOutput> = self.outputs.outputs().collect();
        let names: Vec<Option<String>> = all.iter().map(|o| self.outputs.info(o).and_then(|i| i.name)).collect();
        let current = self.shown.as_ref().and_then(|s| all.iter().position(|o| *o == s.output));
        let Some(at) = pick(&names, app.draft.overlay.monitor.as_deref(), current) else {
            self.shown = None;
            return Ok(());
        };
        if current == Some(at) {
            return Ok(());
        }
        let output = all[at].clone();
        self.shown = None;
        self.frame_asked = None;
        self.scale = self.outputs.info(&output).map_or(1, |i| i.scale_factor.max(1));
        let (w, h) = (self.size.x.max(1.0) as u32, self.size.y.max(1.0) as u32);
        let surface = self.compositor.create_surface(&self.qh);
        let layer = self.layers.create_layer_surface(&self.qh, surface, Layer::Overlay, Some("lyricflow"), Some(&output));
        layer.set_anchor(Anchor::TOP | Anchor::LEFT);
        // Placed on the whole output, panels or not.
        layer.set_exclusive_zone(-1);
        layer.set_keyboard_interactivity(KeyboardInteractivity::None);
        layer.set_size(w, h);
        layer.commit();
        let window = RawWindowHandle::Wayland(WaylandWindowHandle::new(NonNull::new(layer.wl_surface().id().as_ptr().cast()).context("no surface")?));
        let px = |n: u32| NonZeroU32::new(n * self.scale as u32).unwrap_or(NonZeroU32::MIN);
        let attributes = SurfaceAttributesBuilder::<WindowSurface>::new().build(window, px(w), px(h));
        // SAFETY: the surface outlives the EGL surface, which `Shown` drops first.
        let egl = unsafe { display.create_window_surface(config, &attributes) }.context("no EGL surface")?;
        self.shown = Some(Shown { egl, layer, output, configured: false, told: None });
        Ok(())
    }

    fn render(&mut self, app: &mut App, ctx: &egui::Context, gpu: &mut Gpu, started: Instant) -> anyhow::Result<()> {
        let Some(output) = self.shown.as_ref().map(|s| s.output.clone()) else { return Ok(()) };
        let free = self.output_size(&output);
        if app.dragged {
            // Whole points: what is left over is followed with the next movement.
            let step = self.moved.round();
            if step != Vec2::ZERO {
                self.moved -= step;
                let to = [self.margins.1 as f32 + step.x, self.margins.0 as f32 + step.y];
                self.margins = margins(Some(to), self.size, free);
            }
        } else {
            self.margins = margins(app.draft.overlay.position, self.size, free);
        }
        let rect = Rect::from_min_size(pos2(self.margins.1 as f32, self.margins.0 as f32), self.size);
        let viewport = egui::ViewportInfo { native_pixels_per_point: Some(self.scale as f32), inner_rect: Some(rect), outer_rect: Some(rect), ..Default::default() };
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)),
            time: Some(started.elapsed().as_secs_f64()),
            events: std::mem::take(&mut self.events),
            viewports: std::iter::once((ViewportId::ROOT, viewport)).collect(),
            max_texture_side: Some(gpu.painter.max_texture_side()),
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| {
            app.tick(&ui.ctx().clone());
            app.draw(ui);
        });

        let mut exit = false;
        self.due = None;
        if let Some(v) = out.viewport_output.get(&ViewportId::ROOT) {
            self.due = Instant::now().checked_add(v.repaint_delay);
            for command in &v.commands {
                match *command {
                    ViewportCommand::MousePassthrough(p) => self.passthrough = p,
                    ViewportCommand::InnerSize(s) => {
                        self.size = s;
                        self.redraw();
                    }
                    ViewportCommand::StartDrag => self.redraw(),
                    ViewportCommand::Close => exit = true,
                    _ => {}
                }
            }
        }
        if exit {
            app.closing = true;
            return Ok(());
        }

        let Some(shown) = &mut self.shown else { return Ok(()) };
        let (w, h) = (self.size.x.max(1.0) as u32, self.size.y.max(1.0) as u32);
        let px = [w * self.scale as u32, h * self.scale as u32];
        gpu.context.make_current(&shown.egl)?;
        let want = (self.margins.0, self.margins.1, w, h, self.scale, self.passthrough);
        if shown.told != Some(want) {
            let layer = &shown.layer;
            layer.set_margin(want.0, 0, 0, want.1);
            layer.set_size(w, h);
            layer.wl_surface().set_buffer_scale(self.scale);
            let empty = self.passthrough.then(|| Region::new(&self.compositor)).transpose()?;
            layer.wl_surface().set_input_region(empty.as_ref().map(Region::wl_region));
            if let (Some(w), Some(h)) = (NonZeroU32::new(px[0]), NonZeroU32::new(px[1])) {
                shown.egl.resize(&gpu.context, w, h);
            }
            shown.told = Some(want);
        }
        let primitives = ctx.tessellate(std::mem::take(&mut out.shapes), out.pixels_per_point);
        gpu.painter.clear(px, [0.0; 4]);
        gpu.painter.paint_and_update_textures(px, out.pixels_per_point, &primitives, &mut out.textures_delta);
        shown.layer.wl_surface().frame(&self.qh, shown.layer.wl_surface().clone());
        self.frame_asked = Some(Instant::now());
        // The buffer swap commits everything set above.
        shown.egl.swap_buffers(&gpu.context)?;
        Ok(())
    }
}

fn gpu(display: &Display, config: &glutin::config::Config, surface: &Surface<WindowSurface>) -> anyhow::Result<Gpu> {
    let desktop = ContextAttributesBuilder::new().build(None);
    let embedded = ContextAttributesBuilder::new().with_context_api(ContextApi::Gles(None)).build(None);
    // SAFETY: no raw window handle is given.
    let context = unsafe { display.create_context(config, &desktop).or_else(|_| display.create_context(config, &embedded)) }.context("no OpenGL")?;
    let context = context.make_current(surface)?;
    // Frame callbacks set the pace, so a swap never waits.
    let _ = surface.set_swap_interval(&context, SwapInterval::DontWait);
    // SAFETY: the context is current, and the loader is its display's.
    let gl = unsafe { glow::Context::from_loader_function_cstr(|name| display.get_proc_address(name).cast()) };
    let painter = egui_glow::Painter::new(Arc::new(gl), "", None, false).map_err(|e| anyhow::anyhow!("{e}"))?;
    Ok(Gpu { context, painter })
}

pub fn run(engine: Engine, runtime: &tokio::runtime::Handle, dir: std::path::PathBuf, open_settings: bool) -> anyhow::Result<()> {
    let conn = Connection::connect_to_env().context("no Wayland compositor")?;
    let (globals, mut queue) = registry_queue_init::<Pop>(&conn)?;
    let qh = queue.handle();
    let settings = engine.state().borrow().settings.clone();
    let mut pop = Pop {
        registry: RegistryState::new(&globals),
        outputs: OutputState::new(&globals, &qh),
        seats: SeatState::new(&globals, &qh),
        compositor: CompositorState::bind(&globals, &qh)?,
        layers: LayerShell::bind(&globals, &qh).context("this compositor has no layer surfaces")?,
        relative: RelativePointerState::bind(&globals, &qh),
        qh,
        pointer: None,
        shown: None,
        events: vec![],
        held: false,
        moved: Vec2::ZERO,
        margins: (0, 0),
        size: overlay::size(&settings.overlay, settings.romanize, settings.translate),
        scale: 1,
        passthrough: true,
        due: Some(Instant::now()),
        frame_asked: None,
    };
    // Twice: the outputs, then what they are.
    queue.roundtrip(&mut pop)?;
    queue.roundtrip(&mut pop)?;

    let handle = NonNull::new(conn.backend().display_ptr().cast()).context("no display")?;
    // SAFETY: the connection lives until this function returns, longer than the display.
    let display = unsafe { Display::new(RawDisplayHandle::Wayland(WaylandDisplayHandle::new(handle)), DisplayApiPreference::Egl) }.context("no EGL")?;
    // SAFETY: the template has no raw window handle.
    let config = unsafe { display.find_configs(ConfigTemplateBuilder::new().with_alpha_size(8).build()) }?.find(|c| c.alpha_size() == 8).context("no see-through OpenGL setup")?;

    let mut event_loop: EventLoop<Pop> = EventLoop::try_new()?;
    WaylandSource::new(conn.clone(), queue).insert(event_loop.handle()).map_err(|e| anyhow::anyhow!("{e}"))?;
    let (wake, woken) = make_ping()?;
    event_loop.handle().insert_source(woken, |_, _, pop| pop.redraw()).map_err(|e| anyhow::anyhow!("{e}"))?;
    let ctx = egui::Context::default();
    ctx.set_request_repaint_callback(move |info| {
        if info.delay.is_zero() {
            wake.ping();
        }
    });
    // For scripts the chosen font lacks, as the window one gets from its library.
    ctx.add_font_provider(Arc::new(egui_system_font_provider::SystemFontProvider::new()));
    let mut app = App::build(&ctx, engine, runtime, dir, None)?;
    // It can't open windows of its own, so the settings are another process.
    app.apart = Some(None);
    if open_settings {
        app.open(settings::Page::Display);
    }

    let started = Instant::now();
    let mut gpu_made: Option<Gpu> = None;
    while !app.closing {
        pop.place(&app, &display, &config)?;
        let now = Instant::now();
        let ready = pop.due.is_some_and(|d| d <= now) && pop.frame_asked.is_none_or(|t| now.duration_since(t) >= FRAME_WAIT);
        if ready && let Some(shown) = pop.shown.as_ref().filter(|s| s.configured) {
            if gpu_made.is_none() {
                gpu_made = Some(gpu(&display, &config, &shown.egl)?);
            }
            pop.render(&mut app, &ctx, gpu_made.as_mut().expect("just made"), started)?;
        }
        let waiting = pop.shown.as_ref().is_some_and(|s| s.configured);
        let timeout = pop.due.filter(|_| waiting).map(|due| pop.frame_asked.map_or(due, |t| due.max(t + FRAME_WAIT)).saturating_duration_since(Instant::now()));
        event_loop.dispatch(timeout, &mut pop).context("the compositor went away")?;
    }
    app.close_settings();
    if let Some(gpu) = &mut gpu_made {
        gpu.painter.destroy();
    }
    pop.shown = None;
    Ok(())
}

impl CompositorHandler for Pop {
    fn scale_factor_changed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, factor: i32) {
        self.scale = factor.max(1);
        self.redraw();
    }

    fn transform_changed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: wl_output::Transform) {}

    fn frame(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: u32) {
        self.frame_asked = None;
    }

    fn surface_enter(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: &wl_output::WlOutput) {}

    fn surface_leave(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: &wl_output::WlOutput) {}
}

impl LayerShellHandler for Pop {
    /// Its output went away: another one is made.
    fn closed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &LayerSurface) {
        self.shown = None;
        self.redraw();
    }

    fn configure(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &LayerSurface, _: LayerSurfaceConfigure, _: u32) {
        if let Some(s) = &mut self.shown {
            s.configured = true;
        }
        self.redraw();
    }
}

impl OutputHandler for Pop {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.outputs
    }

    fn new_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {
        self.redraw();
    }

    fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {
        self.redraw();
    }

    fn output_destroyed(&mut self, _: &Connection, _: &QueueHandle<Self>, output: wl_output::WlOutput) {
        if self.shown.as_ref().is_some_and(|s| s.output == output) {
            self.shown = None;
        }
        self.redraw();
    }
}

impl SeatHandler for Pop {
    fn seat_state(&mut self) -> &mut SeatState {
        &mut self.seats
    }

    fn new_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}

    // ponytail: the cursor is left as the compositor has it. A themed one needs the cursor protocol.
    fn new_capability(&mut self, _: &Connection, qh: &QueueHandle<Self>, seat: wl_seat::WlSeat, capability: Capability) {
        if capability == Capability::Pointer && self.pointer.is_none() {
            self.pointer = self.seats.get_pointer(qh, &seat).inspect_err(|e| log::warn!("no pointer: {e}")).ok().map(|p| {
                // The pointer's place is told relative to where the surface was when the button
                // went down, on some compositors: dragging needs the mouse's own movement.
                let relative = self.relative.get_relative_pointer(&p, qh).inspect_err(|e| log::warn!("can't be dragged: {e}")).ok();
                (p, relative)
            });
        }
    }

    fn remove_capability(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat, capability: Capability) {
        if capability == Capability::Pointer
            && let Some((pointer, relative)) = self.pointer.take()
        {
            if let Some(r) = relative {
                r.destroy();
            }
            pointer.release();
            self.held = false;
        }
    }

    fn remove_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
}

impl PointerHandler for Pop {
    fn pointer_frame(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_pointer::WlPointer, events: &[PointerEvent]) {
        for event in events {
            if self.shown.as_ref().is_none_or(|s| s.layer.wl_surface() != &event.surface) {
                continue;
            }
            let pos = pos2(event.position.0 as f32, event.position.1 as f32);
            let button = |code| match code {
                0x111 => egui::PointerButton::Secondary,
                0x112 => egui::PointerButton::Middle,
                _ => egui::PointerButton::Primary,
            };
            match event.kind {
                PointerEventKind::Enter { .. } | PointerEventKind::Motion { .. } => self.events.push(egui::Event::PointerMoved(pos)),
                PointerEventKind::Leave { .. } => self.events.push(egui::Event::PointerGone),
                PointerEventKind::Press { button: code, .. } => {
                    (self.held, self.moved) = (true, Vec2::ZERO);
                    self.events.push(egui::Event::PointerButton { pos, button: button(code), pressed: true, modifiers: Default::default() });
                }
                PointerEventKind::Release { button: code, .. } => {
                    self.held = false;
                    self.events.push(egui::Event::PointerButton { pos, button: button(code), pressed: false, modifiers: Default::default() });
                }
                PointerEventKind::Axis { .. } => {}
            }
        }
        self.redraw();
    }
}

impl RelativePointerHandler for Pop {
    fn relative_pointer_motion(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &ZwpRelativePointerV1, _: &wl_pointer::WlPointer, event: RelativeMotionEvent) {
        if self.held {
            self.moved += vec2(event.delta.0 as f32, event.delta.1 as f32);
            self.redraw();
        }
    }
}

impl ProvidesRegistryState for Pop {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry
    }

    registry_handlers![OutputState, SeatState];
}

delegate_compositor!(Pop);
delegate_output!(Pop);
delegate_seat!(Pop);
delegate_pointer!(Pop);
delegate_layer!(Pop);
delegate_relative_pointer!(Pop);
delegate_registry!(Pop);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_stays_on_its_output() {
        let (size, output) = (vec2(720.0, 160.0), vec2(1280.0, 720.0));
        assert_eq!(margins(None, size, output), (460, 280), "low in the middle");
        assert_eq!(margins(Some([100.0, 50.0]), size, output), (50, 100));
        assert_eq!(margins(Some([5000.0, -40.0]), size, output), (0, 560));
        assert_eq!(margins(Some([10.0, 10.0]), size, vec2(400.0, 100.0)), (0, 0), "bigger than the output");
    }

    #[test]
    fn a_monitor_that_is_gone_is_replaced() {
        let names = [Some("DP-1".to_owned()), Some("HDMI-1".to_owned())];
        assert_eq!(pick(&names, Some("HDMI-1"), Some(0)), Some(1));
        assert_eq!(pick(&names, Some("DP-9"), Some(1)), Some(1), "stays where it is");
        assert_eq!(pick(&names, Some("DP-9"), None), Some(0));
        assert_eq!(pick(&[], None, None), None);
    }

    /// A mouse for docker/sway-smoke.sh, whose headless screen has none. Drags as
    /// `LYRICFLOW_DRAG` says: "x y dx dy", eight steps of dx, dy from x, y on 1280x720.
    #[test]
    #[ignore = "moves the pointer of a running compositor"]
    fn be_a_mouse() {
        use wayland_client::globals::{GlobalListContents, registry_queue_init};
        use wayland_client::protocol::{wl_pointer::ButtonState, wl_registry::WlRegistry};
        use wayland_client::{Dispatch, delegate_noop};
        use wayland_protocols_wlr::virtual_pointer::v1::client::{
            zwlr_virtual_pointer_manager_v1::ZwlrVirtualPointerManagerV1 as Manager, zwlr_virtual_pointer_v1::ZwlrVirtualPointerV1 as Pointer,
        };

        let Ok(drag) = std::env::var("LYRICFLOW_DRAG") else { return };
        let n: Vec<i32> = drag.split_whitespace().map(|n| n.parse().unwrap()).collect();

        struct Mouse;
        impl Dispatch<WlRegistry, GlobalListContents> for Mouse {
            fn event(_: &mut Self, _: &WlRegistry, _: <WlRegistry as Proxy>::Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<Self>) {}
        }
        delegate_noop!(Mouse: ignore Manager);
        delegate_noop!(Mouse: ignore Pointer);

        let conn = Connection::connect_to_env().unwrap();
        let (globals, mut queue) = registry_queue_init::<Mouse>(&conn).unwrap();
        let manager: Manager = globals.bind(&queue.handle(), 1..=1, ()).unwrap();
        let pointer = manager.create_virtual_pointer(None, &queue.handle(), ());
        let mut time = 0;
        let mut step = |act: &dyn Fn(&Pointer, u32)| {
            time += 100;
            act(&pointer, time);
            pointer.frame();
            queue.roundtrip(&mut Mouse).unwrap();
            std::thread::sleep(Duration::from_millis(300));
        };
        let to = |x: i32, y: i32| move |p: &Pointer, t: u32| p.motion_absolute(t, x as u32, y as u32, 1280, 720);
        // Time for the pop-over to take up the new pointer.
        std::thread::sleep(Duration::from_millis(500));
        step(&to(n[0], n[1]));
        step(&|p, t| p.button(t, 0x110, ButtonState::Pressed));
        for i in 1..=8 {
            step(&to(n[0] + i * n[2], n[1] + i * n[3]));
        }
        step(&|p, t| p.button(t, 0x110, ButtonState::Released));
    }
}
