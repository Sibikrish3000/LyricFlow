//! What egui can't do on macOS: float over full-screen apps, and see the mouse button.

use objc2_app_kit::{NSEvent, NSView, NSWindowCollectionBehavior};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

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
