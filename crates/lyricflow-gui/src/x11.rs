//! Whether X11 has something that can show one window through another.

use x11rb::connection::Connection;
use x11rb::protocol::xproto::ConnectionExt;

/// A compositor says it is there by owning this. `true` when there is no X11 to ask, as on
/// Wayland, which always composites.
pub fn composited() -> bool {
    let ask = || -> Option<bool> {
        let (x, screen) = x11rb::connect(None).ok()?;
        let name = format!("_NET_WM_CM_S{screen}");
        let atom = x.intern_atom(false, name.as_bytes()).ok()?.reply().ok()?.atom;
        let owner = x.get_selection_owner(atom).ok()?.reply().ok()?.owner;
        x.flush().ok()?;
        Some(owner != x11rb::NONE)
    };
    ask().unwrap_or(true)
}
