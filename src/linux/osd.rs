//! The volume window in an X11 session: shows the volume for a moment after
//! a change, in the shape and place of the settings. A click or drag on the
//! bar sets the volume, a click on the speaker mutes or unmutes. It never
//! takes focus and stays while the cursor is on it.

use std::time::{Duration, Instant};

use x11rb::connection::{Connection, RequestConnection};
use x11rb::protocol::Event;
use x11rb::protocol::shape::{self, ConnectionExt as _};
use x11rb::protocol::xproto::{
    AtomEnum, ChangeWindowAttributesAux, ClipOrdering, ColormapAlloc, ConfigureWindowAux,
    ConnectionExt as _, CreateGCAux, CreateWindowAux, EventMask, ImageFormat, ImageOrder, PropMode,
    Rectangle, StackMode, VisualClass, Visualid, Window, WindowClass,
};
use x11rb::wrapper::ConnectionExt as _;

use super::OsdEvent;
use super::draw::{Image, Paint, Painter};
use super::panel::{WHEEL_DOWN, WHEEL_UP};
use super::x11::{Result, X11};
use crate::config::{OsdPlace, OsdStyle, Settings};
use crate::osd_layout::{Content, Hit, Layout, Rect, Shape, Spot};
use crate::ui::FontFile;
use crate::wheel::NOTCH;

const LEFT_BUTTON: u8 = 1;

/// What the window is drawn and placed by.
#[derive(Clone, Copy)]
struct Look {
    settings: Settings,
    /// The panel the window shows next to, None without one.
    bar: Option<Rect>,
    cursor: (i32, i32),
}

/// The window as it is up.
struct Shown {
    content: Content,
    layout: Layout,
    look: Look,
    /// The look to take on when the drag ends.
    next: Option<Look>,
}

pub struct Osd {
    window: Window,
    depth: u8,
    painter: Painter,
    /// Whether the desktop is dark.
    dark: bool,
    /// None while the window is hidden.
    shown: Option<Shown>,
    /// Whether the bar is being dragged.
    dragging: bool,
    hide_at: Option<Instant>,
}

impl Osd {
    pub fn new(x: &X11, painter: Painter) -> Result<Self> {
        let screen = &x.conn.setup().roots[x.screen];
        let (depth, visual) = argb_visual(x).unwrap_or((screen.root_depth, screen.root_visual));
        let (window, colormap) = (x.conn.generate_id()?, x.conn.generate_id()?);
        x.conn.create_colormap(ColormapAlloc::NONE, colormap, x.root, visual)?;
        let events = EventMask::BUTTON_PRESS
            | EventMask::BUTTON_RELEASE
            | EventMask::BUTTON1_MOTION
            | EventMask::LEAVE_WINDOW;
        let aux = CreateWindowAux::new()
            .override_redirect(1)
            .border_pixel(0)
            .colormap(colormap)
            .event_mask(events);
        x.conn
            .create_window(depth, window, x.root, 0, 0, 1, 1, 0, WindowClass::INPUT_OUTPUT, visual, &aux)?
            .check()?;
        let kind = [x.atoms._NET_WM_WINDOW_TYPE_NOTIFICATION];
        x.conn.change_property32(PropMode::REPLACE, window, x.atoms._NET_WM_WINDOW_TYPE, AtomEnum::ATOM, &kind)?;
        let name = b"volumemouse-rs";
        x.conn.change_property8(PropMode::REPLACE, window, AtomEnum::WM_NAME, AtomEnum::STRING, name)?;
        let class = b"volumemouse-rs\0volumemouse-rs\0";
        x.conn.change_property8(PropMode::REPLACE, window, AtomEnum::WM_CLASS, AtomEnum::STRING, class)?;
        Ok(Self { window, depth, painter, dark: false, shown: None, dragging: false, hide_at: None })
    }

    /// Shows `content` for the time in `settings`, next to the panel `bar`
    /// near `cursor` or where else they say. While the window is up it stays
    /// where it is and only the content changes; it finds a new place when
    /// its shape, size or place in the settings changes or it shows again
    /// after hiding. New settings wait for the end of a drag.
    pub fn show(&mut self, x: &X11, settings: &Settings, bar: Option<Rect>, cursor: (i32, i32), content: Content) {
        self.put(x, Look { settings: *settings, bar, cursor }, content);
    }

    /// Changes what the window shows and restarts its time, if it is up.
    pub fn update(&mut self, x: &X11, content: Content) {
        if let Some(s) = &self.shown {
            self.put(x, s.next.unwrap_or(s.look), content);
        }
    }

    /// Draws with other fonts from the next time on.
    pub fn use_fonts(&mut self, fonts: &[FontFile]) {
        self.painter = Painter::new(fonts);
    }

    /// Draws for a dark or a light desktop, at once if the window is up.
    pub fn set_dark(&mut self, x: &X11, dark: bool) {
        if std::mem::replace(&mut self.dark, dark) != dark {
            self.paint(x);
            let _ = x.conn.flush();
        }
    }

    /// Takes on changed settings if the window is up, after a drag if there
    /// is one. Hides the volume when they turn it off.
    pub fn follow(&mut self, x: &X11, settings: &Settings) {
        let Some(s) = &mut self.shown else {
            return;
        };
        let look = Look { settings: *settings, ..s.next.unwrap_or(s.look) };
        if self.dragging {
            s.next = Some(look);
        } else if settings.osd_style == OsdStyle::Off && matches!(s.content, Content::Level { .. }) {
            self.hide(x);
        } else {
            let content = s.content.clone();
            self.put(x, look, content);
        }
    }

    fn put(&mut self, x: &X11, look: Look, content: Content) {
        let shape = Shape::of(look.settings.osd_style, &content);
        let level = matches!(content, Content::Level { .. });
        match (&mut self.shown, shape) {
            (Some(old), _) if self.dragging && level => {
                old.content = content;
                old.next = Some(look);
                self.paint(x);
            }
            // A message stays up when the style shows no volume.
            (Some(_), None) => {}
            (None, None) => return,
            (Some(old), Some(shape)) if shape == old.layout.shape && same_place(&old.look, &look) => {
                old.content = content;
                old.look.settings = look.settings;
                old.next = None;
                self.paint(x);
                // A tooltip of the panel may have come over it.
                let aux = ConfigureWindowAux::new().stack_mode(StackMode::ABOVE);
                let _ = x.conn.configure_window(self.window, &aux);
            }
            (_, Some(shape)) => {
                self.dragging = false;
                let (layout, at) = lay_out(x, &look, shape);
                self.shown = Some(Shown { content, layout, look, next: None });
                self.move_to(x, &layout, at);
                self.paint(x);
                let _ = x.conn.map_window(self.window);
            }
        }
        self.restart_timer();
        let _ = x.conn.flush();
    }

    fn move_to(&self, x: &X11, layout: &Layout, (left, top): (i32, i32)) {
        let aux = ConfigureWindowAux::new()
            .x(left)
            .y(top)
            .width(layout.width.max(1) as u32)
            .height(layout.height.max(1) as u32)
            .stack_mode(StackMode::ABOVE);
        let _ = x.conn.configure_window(self.window, &aux);
    }

    fn paint(&mut self, x: &X11) {
        if let Some(s) = &self.shown {
            let paint = Paint::new(&s.look.settings, self.dark);
            let clear = self.depth == 32 && x.composited();
            let paint = if clear { paint } else { paint.solid() };
            let mut image = self.painter.image(&s.layout, &s.content, &paint);
            if !clear {
                image.harden();
            }
            // The connection's end is told elsewhere.
            let _ = self.put_image(x, &image, clear);
        }
    }

    /// Makes `image` the window's background, so that the X server draws it
    /// again by itself. `clear` tells whether it may be see-through.
    fn put_image(&self, x: &X11, image: &Image, clear: bool) -> Result<()> {
        let (width, height) = (image.width as u16, image.height as u16);
        let (pixmap, gc) = (x.conn.generate_id()?, x.conn.generate_id()?);
        x.conn.create_pixmap(self.depth, pixmap, self.window, width, height)?;
        x.conn.create_gc(gc, pixmap, &CreateGCAux::new())?;
        let bytes: Vec<u8> = match x.conn.setup().image_byte_order {
            ImageOrder::MSB_FIRST => image.pixels.iter().flat_map(|p| p.to_be_bytes()).collect(),
            _ => image.pixels.iter().flat_map(|p| p.to_le_bytes()).collect(),
        };
        let row = usize::from(width) * 4;
        // What fits in one request, whose own fields take less than 64.
        let rows = ((x.conn.maximum_request_bytes() - 64) / row.max(1)).max(1);
        for (i, part) in bytes.chunks(rows * row).enumerate() {
            x.conn.put_image(
                ImageFormat::Z_PIXMAP,
                pixmap,
                gc,
                width,
                (part.len() / row) as u16,
                0,
                (i * rows) as i16,
                0,
                self.depth,
                part,
            )?;
        }
        self.cut(x, image, clear)?;
        let aux = ChangeWindowAttributesAux::new().background_pixmap(pixmap);
        x.conn.change_window_attributes(self.window, &aux)?;
        x.conn.clear_area(false, self.window, 0, 0, 0, 0)?;
        x.conn.free_gc(gc)?;
        x.conn.free_pixmap(pixmap)?;
        Ok(())
    }

    /// Without a compositor the see-through corners would be black: cuts
    /// them off.
    fn cut(&self, x: &X11, image: &Image, clear: bool) -> Result<()> {
        if x.conn.extension_information(shape::X11_EXTENSION_NAME)?.is_none() {
            return Ok(());
        }
        if clear {
            x.conn.shape_mask(shape::SO::SET, shape::SK::BOUNDING, self.window, 0, 0, x11rb::NONE)?;
            return Ok(());
        }
        let rows = solid_rows(image);
        let order = ClipOrdering::YX_BANDED;
        x.conn.shape_rectangles(shape::SO::SET, shape::SK::BOUNDING, order, self.window, 0, 0, &rows)?;
        Ok(())
    }

    fn hide(&mut self, x: &X11) {
        self.shown = None;
        self.dragging = false;
        self.hide_at = None;
        let _ = x.conn.unmap_window(self.window);
        let _ = x.conn.flush();
    }

    /// Hides the window once its time passes from now.
    fn restart_timer(&mut self) {
        if let Some(s) = &self.shown {
            self.hide_at = Some(Instant::now() + Duration::from_millis(s.look.settings.osd_ms.into()));
        }
    }

    pub fn deadline(&self) -> Option<Instant> {
        self.hide_at
    }

    /// Hides the window when its time passed and it is not in use.
    pub fn due(&mut self, x: &X11, now: Instant) {
        if self.hide_at.is_none_or(|at| at > now) {
            return;
        }
        if self.dragging || self.under_cursor(x) {
            self.restart_timer();
        } else {
            self.hide(x);
        }
    }

    fn under_cursor(&self, x: &X11) -> bool {
        let Some(s) = &self.shown else {
            return false;
        };
        let pointer = x.conn.query_pointer(self.window).ok().and_then(|c| c.reply().ok());
        pointer.is_some_and(|p| {
            (0..s.layout.width).contains(&p.win_x.into()) && (0..s.layout.height).contains(&p.win_y.into())
        })
    }

    /// What the user did on the window, if the event is one of its own.
    pub fn handle(&mut self, x: &X11, event: &Event) -> Option<OsdEvent> {
        match event {
            Event::ButtonPress(e) if e.event == self.window => {
                let s = self.shown.as_ref()?;
                let (at_x, at_y) = (e.event_x.into(), e.event_y.into());
                match (e.detail, s.layout.hit(at_x, at_y)) {
                    (WHEEL_UP, _) => Some(OsdEvent::Wheel(NOTCH)),
                    (WHEEL_DOWN, _) => Some(OsdEvent::Wheel(-NOTCH)),
                    (LEFT_BUTTON, Hit::Mute) => Some(OsdEvent::ToggleMute),
                    (LEFT_BUTTON, Hit::Bar) => {
                        self.dragging = true;
                        Some(OsdEvent::Set(s.layout.percent_at(at_x, at_y)))
                    }
                    _ => None,
                }
            }
            Event::MotionNotify(e) if e.event == self.window && self.dragging => {
                let s = self.shown.as_ref()?;
                let to = s.layout.percent_at(e.event_x.into(), e.event_y.into());
                let same = matches!(s.content, Content::Level { percent, .. } if percent == to);
                (!same).then_some(OsdEvent::Set(to))
            }
            Event::ButtonRelease(e) if e.event == self.window && e.detail == LEFT_BUTTON => {
                if std::mem::take(&mut self.dragging) {
                    match self.shown.as_ref().and_then(|s| s.next) {
                        Some(next) => self.follow(x, &next.settings),
                        None => self.restart_timer(),
                    }
                }
                None
            }
            Event::LeaveNotify(e) if e.event == self.window => {
                self.restart_timer();
                None
            }
            _ => None,
        }
    }
}

/// Whether the settings of both put a window of one shape at one place in
/// one size.
fn same_place(a: &Look, b: &Look) -> bool {
    (a.settings.osd_place, a.settings.osd_size) == (b.settings.osd_place, b.settings.osd_size)
}

/// The window's layout in `shape` and its top left on the screen.
fn lay_out(x: &X11, look: &Look, shape: Shape) -> (Layout, (i32, i32)) {
    let Look { settings, bar, cursor } = *look;
    let place = if bar.is_none() { OsdPlace::Bottom } else { settings.osd_place };
    let bar = bar.unwrap_or_default();
    let on_bar = (
        cursor.0.min(bar.right - 1).max(bar.left),
        cursor.1.min(bar.bottom - 1).max(bar.top),
    );
    let work = x.work_area(x.monitor(cursor));
    let spot = Spot { bar, bar_monitor: x.monitor(on_bar), cursor, work };
    let scale = spot.fit(place, shape, x.scale() * settings.osd_size as i32 / 100);
    let layout = Layout::new(shape, scale);
    (layout, spot.place(place, &layout))
}

/// The depth and visual with 8 bits of alpha.
fn argb_visual(x: &X11) -> Option<(u8, Visualid)> {
    let depths = &x.conn.setup().roots[x.screen].allowed_depths;
    let visuals = &depths.iter().find(|d| d.depth == 32)?.visuals;
    let visual = visuals.iter().find(|v| v.class == VisualClass::TRUE_COLOR && v.red_mask == 0xff_0000)?;
    Some((32, visual.visual_id))
}

/// The part of each row between its first and last pixel that is more solid
/// than not.
fn solid_rows(image: &Image) -> Vec<Rectangle> {
    let solid = |p: &u32| p >> 24 >= 0x80;
    let rows = image.pixels.chunks(image.width.max(1) as usize).enumerate();
    rows.filter_map(|(y, row)| {
        let (first, last) = (row.iter().position(solid)?, row.iter().rposition(solid)?);
        Some(Rectangle { x: first as i16, y: y as i16, width: (last - first + 1) as u16, height: 1 })
    })
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn corners_are_cut_by_row() {
        let (o, x) = (0x2000_0000, 0xeb00_0000);
        let image = Image { width: 3, height: 3, pixels: vec![o, x, o, x, o, x, 0, 0, 0] };
        let rows: Vec<_> = solid_rows(&image).iter().map(|r| (r.x, r.y, r.width, r.height)).collect();
        assert_eq!(rows, [(1, 0, 1, 1), (0, 1, 3, 1)]);
    }
}
