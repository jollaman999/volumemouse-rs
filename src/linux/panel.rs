//! The desktop's panels in an X11 session, and the wheel over them.
//!
//! The wheel is taken with a grab of its buttons on each panel: turned
//! elsewhere it never comes here, and the panel does not get it, so its own
//! volume control does not change the volume a second time.
//!
//! Window managers have grabs of their own on the windows of others, for a
//! click to bring them to the front, and only one can be on a window. So the
//! grab is on the window manager's frame around the panel where there is
//! one, which also comes before any inside.
//!
//! Cinnamon has no windows for its panels: the shell draws them into one over
//! the whole screen, which gets input only where something of the shell is.
//! The wheel is taken from that one, and used where the panels are: outside
//! the part of a monitor that is left for windows.

use std::time::{Duration, Instant};

use x11rb::protocol::xproto::{
    AtomEnum, ButtonIndex, ConnectionExt as _, EventMask, GrabMode, MapState, ModMask, Window,
};

use super::x11::X11;
use crate::osd_layout::Rect;

/// The buttons an X server makes of a wheel turned up and down.
pub const WHEEL_UP: u8 = 4;
pub const WHEEL_DOWN: u8 = 5;

/// How long after a change of the windows the panels are looked for, and
/// once more: a panel may say late that it is one.
const LOOK_AFTER: [Duration; 2] = [Duration::from_millis(200), Duration::from_secs(2)];

/// A panel, and the window around it the wheel is taken from.
struct Panel {
    window: Window,
    taken: Window,
}

#[derive(Default)]
pub struct Panels {
    all: Vec<Panel>,
    /// Whether the desktop's shell draws its panels itself.
    drawn: bool,
    /// The shell's window, once the wheel is taken from it.
    shell: Option<Window>,
    looks: Vec<Instant>,
}

impl Panels {
    /// `drawn` is whether the desktop's shell draws its panels itself.
    pub fn new(drawn: bool) -> Self {
        Self { drawn, ..Self::default() }
    }

    /// The windows changed: looks for the panels again soon.
    pub fn changed(&mut self, now: Instant) {
        // Later changes do not put off the first look.
        if self.looks.len() < LOOK_AFTER.len() {
            self.looks = LOOK_AFTER.map(|after| now + after).to_vec();
        } else {
            self.looks[1] = now + LOOK_AFTER[1];
        }
    }

    pub fn deadline(&self) -> Option<Instant> {
        self.looks.first().copied()
    }

    /// Looks for the panels when it is time to.
    pub fn due(&mut self, x: &X11, now: Instant) {
        let before = self.looks.len();
        self.looks.retain(|&at| at > now);
        if self.looks.len() < before {
            self.look(x);
        }
    }

    /// Takes the wheel from the panels there are now.
    pub fn look(&mut self, x: &X11) {
        let now = panels(x);
        // The window manager may have come later or changed.
        let now: Vec<(Window, Window)> = now.into_iter().map(|w| (w, outermost(x, w))).collect();
        self.all.retain(|p| now.iter().any(|&(w, outer)| p.window == w && [w, outer].contains(&p.taken)));
        for (window, outer) in now {
            let old = self.all.iter().position(|p| p.window == window);
            if old.is_some_and(|at| self.all[at].taken == outer) {
                continue;
            }
            let taken = [outer, window].into_iter().find(|&w| take_wheel(x, w));
            if let Some(taken) = taken {
                if let Some(at) = old {
                    self.all.remove(at);
                }
                self.all.push(Panel { window, taken });
            }
        }
        if self.drawn && self.shell.is_none_or(|w| !is_mapped(x, w)) {
            self.shell = shell(x).filter(|&w| take_wheel(x, w));
        }
    }

    /// Where the panel is that the wheel at `point` was taken from with
    /// `window`. None on something else that the shell draws.
    pub fn rect(&self, x: &X11, window: Window, point: (i32, i32)) -> Option<Rect> {
        if self.shell == Some(window) {
            return drawn_panels(x, point).into_iter().find(|r| distance(r, point) == 0);
        }
        self.all.iter().find(|p| p.taken == window).and_then(|p| x.rect(p.window))
    }

    /// The panel at a point.
    pub fn at(&self, x: &X11, point: (i32, i32)) -> Option<Rect> {
        self.rects(x, point).into_iter().find(|r| distance(r, point) == 0)
    }

    /// The panel nearest to a point.
    pub fn nearest(&self, x: &X11, point: (i32, i32)) -> Option<Rect> {
        self.rects(x, point).into_iter().min_by_key(|r| distance(r, point))
    }

    /// The panels, of those the shell draws the ones on the monitor at
    /// `point`.
    fn rects(&self, x: &X11, point: (i32, i32)) -> Vec<Rect> {
        let mut rects: Vec<Rect> = self.all.iter().filter_map(|p| x.rect(p.window)).collect();
        if self.shell.is_some() {
            rects.extend(drawn_panels(x, point));
        }
        rects
    }
}

fn distance(r: &Rect, (x, y): (i32, i32)) -> i64 {
    let dx = (r.left - x).max(x - (r.right - 1)).max(0);
    let dy = (r.top - y).max(y - (r.bottom - 1)).max(0);
    i64::from(dx).pow(2) + i64::from(dy).pow(2)
}

/// The panels a shell draws on the monitor at `point`.
fn drawn_panels(x: &X11, point: (i32, i32)) -> Vec<Rect> {
    let monitor = x.monitor(point);
    beside(monitor, x.work_area(monitor))
}

/// What `work` leaves of `monitor` at its edges.
fn beside(monitor: Rect, work: Rect) -> Vec<Rect> {
    let mut edges = vec![
        Rect::new(monitor.left, monitor.top, monitor.right, work.top),
        Rect::new(monitor.left, work.bottom, monitor.right, monitor.bottom),
        Rect::new(monitor.left, work.top, work.left, work.bottom),
        Rect::new(work.right, work.top, monitor.right, work.bottom),
    ];
    edges.retain(|r| r.width() > 0 && r.height() > 0);
    edges
}

/// The window a shell draws its panels into: the one that gets the input in
/// the middle of a panel, if it is over the whole screen. A program that
/// fills the screen has one there too, which the window manager lists.
fn shell(x: &X11) -> Option<Window> {
    let screen = x.rect(x.root)?;
    let clients = x.values(x.root, x.atoms._NET_CLIENT_LIST, AtomEnum::WINDOW.into());
    let is_shell = |window: Window| {
        let inside = x.conn.query_tree(window).ok().and_then(|c| c.reply().ok());
        inside.is_some_and(|tree| !tree.children.iter().chain([&window]).any(|w| clients.contains(w)))
            && x.rect(window) == Some(screen)
    };
    let (right, bottom) = (screen.right - 1, screen.bottom - 1);
    // A panel may be on one of the monitors only.
    let points = [(right / 2, bottom / 2), (0, 0), (right, 0), (0, bottom), (right, bottom)];
    points.into_iter().flat_map(|point| drawn_panels(x, point)).find_map(|panel| {
        let (at_x, at_y) = ((panel.left + panel.right) / 2, (panel.top + panel.bottom) / 2);
        let at = x.conn.translate_coordinates(x.root, x.root, at_x as i16, at_y as i16);
        let window = at.ok()?.reply().ok()?.child;
        (window != x11rb::NONE && is_shell(window)).then_some(window)
    })
}

/// The mapped windows of the type dock. The window manager lists those it
/// manages; others are right on the root window.
fn panels(x: &X11) -> Vec<Window> {
    let mut windows = x.values(x.root, x.atoms._NET_CLIENT_LIST, AtomEnum::WINDOW.into());
    if let Ok(Ok(tree)) = x.conn.query_tree(x.root).map(|c| c.reply()) {
        windows.extend(tree.children);
    }
    windows.sort_unstable();
    windows.dedup();
    windows.retain(|&w| {
        let types = x.values(w, x.atoms._NET_WM_WINDOW_TYPE, AtomEnum::ATOM.into());
        types.contains(&x.atoms._NET_WM_WINDOW_TYPE_DOCK) && is_mapped(x, w)
    });
    windows
}

/// The window right on the root window that `window` is in.
fn outermost(x: &X11, window: Window) -> Window {
    // Deeper than any window manager goes.
    const DEPTH: usize = 8;
    let parents = std::iter::successors(Some(window), |&w| {
        let tree = x.conn.query_tree(w).ok()?.reply().ok()?;
        (tree.parent != x.root && tree.parent != x11rb::NONE).then_some(tree.parent)
    });
    parents.take(DEPTH).last().unwrap_or(window)
}

fn is_mapped(x: &X11, window: Window) -> bool {
    let attributes = x.conn.get_window_attributes(window).ok().and_then(|c| c.reply().ok());
    attributes.is_some_and(|a| a.map_state == MapState::VIEWABLE)
}

/// False when another program has the wheel there, or the window is gone.
fn take_wheel(x: &X11, window: Window) -> bool {
    let grab = |button| {
        let grab = x.conn.grab_button(
            false,
            window,
            EventMask::BUTTON_PRESS,
            GrabMode::ASYNC,
            GrabMode::ASYNC,
            x11rb::NONE,
            x11rb::NONE,
            button,
            ModMask::ANY,
        );
        grab.is_ok_and(|c| c.check().is_ok())
    };
    grab(ButtonIndex::M4) && grab(ButtonIndex::M5)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distances() {
        let bar = Rect::new(0, 770, 1280, 800);
        assert_eq!(distance(&bar, (0, 770)), 0);
        assert_eq!(distance(&bar, (1279, 799)), 0);
        assert_eq!(distance(&bar, (100, 769)), 1);
        assert_eq!(distance(&bar, (1282, 803)), 9 + 16);
    }

    #[test]
    fn panels_are_beside_the_work_area() {
        let monitor = Rect::new(1280, 0, 2560, 800);
        assert!(beside(monitor, monitor).is_empty());
        assert_eq!(beside(monitor, Rect::new(1280, 0, 2560, 760)), [Rect::new(1280, 760, 2560, 800)]);
        assert_eq!(
            beside(monitor, Rect::new(1320, 30, 2520, 760)),
            [
                Rect::new(1280, 0, 2560, 30),
                Rect::new(1280, 760, 2560, 800),
                Rect::new(1280, 30, 1320, 760),
                Rect::new(2520, 30, 2560, 760),
            ]
        );
    }

    #[test]
    fn many_changes_make_two_looks() {
        let (mut p, start) = (Panels::default(), Instant::now());
        for ms in 0..100 {
            p.changed(start + Duration::from_millis(ms));
        }
        assert_eq!(p.looks, [start + LOOK_AFTER[0], start + Duration::from_millis(99) + LOOK_AFTER[1]]);
    }
}
