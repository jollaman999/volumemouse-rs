//! The connection to the X server and what the program asks it.

use std::cell::RefCell;
use std::error::Error;
use std::sync::Arc;
use std::sync::mpsc::Sender;

use x11rb::connection::Connection;
use x11rb::protocol::randr::ConnectionExt as _;
use x11rb::protocol::xproto::{
    Atom, AtomEnum, ChangeWindowAttributesAux, ConnectionExt as _, EventMask, GrabMode, Window,
};
use x11rb::rust_connection::RustConnection;

use super::Event;
use super::hotkeys::Pointer;
use super::keys::Keymap;
use crate::osd_layout::Rect;

pub type Result<T> = std::result::Result<T, Box<dyn Error>>;

x11rb::atom_manager! {
    pub Atoms: AtomsCookie {
        UTF8_STRING,
        _NET_ACTIVE_WINDOW,
        _NET_CLIENT_LIST,
        _NET_CURRENT_DESKTOP,
        _NET_WM_NAME,
        _NET_WM_WINDOW_TYPE,
        _NET_WM_WINDOW_TYPE_DOCK,
        _NET_WM_WINDOW_TYPE_NOTIFICATION,
        _NET_WORKAREA,
        _GTK_WORKAREAS: b"_GTK_WORKAREAS_D0",
    }
}

pub struct X11 {
    pub conn: Arc<RustConnection>,
    pub screen: usize,
    pub root: Window,
    pub atoms: Atoms,
    pub pointer: Arc<Pointer>,
    keymap: RefCell<Keymap>,
}

impl X11 {
    pub fn connect() -> Result<Self> {
        let (conn, screen) = x11rb::connect(None)?;
        let root = conn.setup().roots[screen].root;
        let atoms = Atoms::new(&conn)?.reply()?;
        let (conn, pointer, keymap) = (Arc::new(conn), Arc::default(), RefCell::default());
        let x = Self { conn, screen, root, atoms, pointer, keymap };
        x.read_keymap()?;
        Ok(x)
    }

    /// Sends what the X server tells to the main thread, from one of its
    /// own, and [`Event::Quit`] when the connection ends.
    pub fn listen(&self, events: Sender<Event>) {
        let (conn, pointer, root) = (self.conn.clone(), self.pointer.clone(), self.root);
        std::thread::spawn(move || {
            while let Ok(event) = conn.wait_for_event() {
                pointer.heard(&conn, root, &event);
                if events.send(Event::X11(event)).is_err() {
                    return;
                }
            }
            let _ = events.send(Event::Quit);
        });
    }

    /// Has the changes of the root window's properties and of the windows
    /// on it told.
    pub fn watch_root(&self) -> Result<()> {
        let mask = EventMask::PROPERTY_CHANGE | EventMask::SUBSTRUCTURE_NOTIFY;
        let aux = ChangeWindowAttributesAux::new().event_mask(mask);
        self.conn.change_window_attributes(self.root, &aux)?.check()?;
        Ok(())
    }

    /// Reads the keyboard mapping, again after it changed.
    pub fn read_keymap(&self) -> Result<()> {
        let setup = self.conn.setup();
        let (first, last) = (setup.min_keycode, setup.max_keycode);
        let map = self.conn.get_keyboard_mapping(first, last - first + 1)?.reply()?;
        *self.keymap.borrow_mut() =
            Keymap { first, per_code: map.keysyms_per_keycode.into(), keysyms: map.keysyms };
        Ok(())
    }

    /// The keycodes of a virtual-key code, best first.
    pub fn keycodes(&self, vk: u16) -> Vec<u8> {
        self.keymap.borrow().codes(vk)
    }

    /// A bit for each keycode that is down.
    pub fn keys_down(&self) -> Result<[u8; 32]> {
        Ok(self.conn.query_keymap()?.reply()?.keys)
    }

    /// Has every key go to the window with the focus, those that another
    /// program or the desktop has as hotkeys too. They would take the focus
    /// from the window for a moment.
    pub fn keep_keys(&self, on: bool) -> Result<()> {
        if on {
            let focus = self.conn.get_input_focus()?.reply()?.focus;
            let (window, time) = (focus, x11rb::CURRENT_TIME);
            self.conn.grab_keyboard(false, window, time, GrabMode::ASYNC, GrabMode::ASYNC)?.reply()?;
        } else {
            self.conn.ungrab_keyboard(x11rb::CURRENT_TIME)?.check()?;
        }
        // The keys come here too and are not needed: they are asked for.
        while self.conn.poll_for_event()?.is_some() {}
        Ok(())
    }

    /// The cursor's position on the screen.
    pub fn cursor(&self) -> Result<(i32, i32)> {
        let p = self.conn.query_pointer(self.root)?.reply()?;
        Ok((p.root_x.into(), p.root_y.into()))
    }

    /// Where a window is on the screen. None once it is gone.
    pub fn rect(&self, window: Window) -> Option<Rect> {
        let size = self.conn.get_geometry(window).ok()?;
        let at = self.conn.translate_coordinates(window, self.root, 0, 0).ok()?;
        let (size, at) = (size.reply().ok()?, at.reply().ok()?);
        let (x, y) = (at.dst_x.into(), at.dst_y.into());
        Some(Rect::new(x, y, x + i32::from(size.width), y + i32::from(size.height)))
    }

    /// The monitors, the whole screen when RandR tells none.
    fn monitors(&self) -> Vec<Rect> {
        let all = self.conn.randr_get_monitors(self.root, true).ok().and_then(|c| c.reply().ok());
        let mut found: Vec<Rect> = all
            .map(|all| {
                let rect = |x: i16, y: i16, w: u16, h: u16| {
                    let (x, y) = (i32::from(x), i32::from(y));
                    Rect::new(x, y, x + i32::from(w), y + i32::from(h))
                };
                all.monitors.iter().map(|m| rect(m.x, m.y, m.width, m.height)).collect()
            })
            .unwrap_or_default();
        found.retain(|m| m.width() > 0 && m.height() > 0);
        if found.is_empty() {
            found.extend(self.rect(self.root));
        }
        found
    }

    /// The monitor at a point, or the nearest one.
    pub fn monitor(&self, (x, y): (i32, i32)) -> Rect {
        let distance = |m: &Rect| {
            let dx = (m.left - x).max(x - (m.right - 1)).max(0);
            let dy = (m.top - y).max(y - (m.bottom - 1)).max(0);
            i64::from(dx).pow(2) + i64::from(dy).pow(2)
        };
        self.monitors().into_iter().min_by_key(distance).unwrap_or(Rect::new(0, 0, 640, 480))
    }

    /// `monitor` without its panels, as the window manager tells it.
    pub fn work_area(&self, monitor: Rect) -> Rect {
        let gtk = self.cardinals(self.root, self.atoms._GTK_WORKAREAS);
        let areas = if gtk.is_empty() { self.cardinals(self.root, self.atoms._NET_WORKAREA) } else { gtk };
        let inside = areas.chunks_exact(4).filter_map(|a| {
            let [x, y, w, h] = [a[0], a[1], a[2], a[3]].map(|v| v as i32);
            let r = Rect::new(
                x.max(monitor.left),
                y.max(monitor.top),
                x.saturating_add(w).min(monitor.right),
                y.saturating_add(h).min(monitor.bottom),
            );
            (r.width() > 0 && r.height() > 0).then_some(r)
        });
        inside.max_by_key(|r| i64::from(r.width()) * i64::from(r.height())).unwrap_or(monitor)
    }

    /// That of every monitor.
    pub fn work_areas(&self) -> Vec<Rect> {
        self.monitors().into_iter().map(|monitor| self.work_area(monitor)).collect()
    }

    fn cardinals(&self, window: Window, property: Atom) -> Vec<u32> {
        self.values(window, property, AtomEnum::CARDINAL.into())
    }

    /// The 32-bit values of a property, none when it is missing.
    pub fn values(&self, window: Window, property: Atom, kind: Atom) -> Vec<u32> {
        let reply = self.conn.get_property(false, window, property, kind, 0, 4096);
        let reply = reply.ok().and_then(|c| c.reply().ok());
        reply.and_then(|r| r.value32().map(Iterator::collect)).unwrap_or_default()
    }

    /// The text of a property, empty when it is missing.
    pub fn text(&self, window: Window, property: Atom, kind: Atom) -> String {
        let reply = self.conn.get_property(false, window, property, kind, 0, 1 << 18);
        let reply = reply.ok().and_then(|c| c.reply().ok());
        reply.map(|r| String::from_utf8_lossy(&r.value).into_owned()).unwrap_or_default()
    }

    /// The scale of text and windows, in percent.
    pub fn scale(&self) -> i32 {
        let resources = self.text(self.root, AtomEnum::RESOURCE_MANAGER.into(), AtomEnum::STRING.into());
        scale(&resources)
    }

    /// Whether something mixes the windows' transparent parts with what is
    /// below.
    pub fn composited(&self) -> bool {
        let name = format!("_NET_WM_CM_S{}", self.screen);
        let owner = || -> Result<Window> {
            let atom = self.conn.intern_atom(false, name.as_bytes())?.reply()?.atom;
            Ok(self.conn.get_selection_owner(atom)?.reply()?.owner)
        };
        owner().is_ok_and(|w| w != x11rb::NONE)
    }
}

/// Reads Xft.dpi, 96 dots per inch being 100%.
fn scale(resources: &str) -> i32 {
    let dpi = resources.lines().filter_map(|line| line.split_once(':')).find(|(name, _)| name.trim() == "Xft.dpi");
    let dpi = dpi.and_then(|(_, v)| v.trim().parse::<f64>().ok()).filter(|v| (48.0..=960.0).contains(v));
    (dpi.unwrap_or(96.0) * 100.0 / 96.0).round() as i32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scales() {
        assert_eq!(scale("Xcursor.size:\t24\nXft.dpi:\t192\nXft.antialias:\t1\n"), 200);
        assert_eq!(scale("Xft.dpi: 120"), 125);
        assert_eq!(scale("Xft.dpi:\t0\n"), 100);
        assert_eq!(scale(""), 100);
    }
}
