//! Sizes, places and hit areas of the OSD in each of its shapes. Pure
//! arithmetic, tested on any OS.

use crate::config::{OsdPlace, OsdStyle};
use crate::wheel;

/// Sizes at 100%.
const LENGTH: i32 = 240;
const HEIGHT: i32 = 44;
/// The width of the vertical window.
const WIDTH: i32 = 56;
const PAD: i32 = 14;
const ICON: i32 = 20;
const GAP: i32 = 12;
const TEXT: i32 = 44;
/// The height of the number above the vertical bar.
const LINE: i32 = 20;
const TRACK: i32 = 4;
const RADIUS: i32 = 8;
const FONT: i32 = 15;
/// Room between the window and the taskbar or the edge of the work area.
const MARGIN: i32 = 8;
/// Room between the window and the cursor, or a tray icon under it.
const CLEAR: i32 = 24;

/// Left, top, right and bottom; the last two are just outside.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Rect {
    pub const fn new(left: i32, top: i32, right: i32, bottom: i32) -> Self {
        Self { left, top, right, bottom }
    }

    pub fn width(&self) -> i32 {
        self.right - self.left
    }

    pub fn height(&self) -> i32 {
        self.bottom - self.top
    }

    /// Moved as little as it takes to be inside `area`: where a taskbar that
    /// hides itself is once it is up.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub fn moved_into(self, area: Rect) -> Rect {
        let by = |from: i32, to: i32, low: i32, high: i32| (high - to).min(0).max(low - from);
        let x = by(self.left, self.right, area.left, area.right);
        let y = by(self.top, self.bottom, area.top, area.bottom);
        Rect::new(self.left + x, self.top + y, self.right + x, self.bottom + y)
    }
}

/// What the OSD tells the user.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Content {
    Level { percent: u32, muted: bool },
    /// A short text, such as the name of an output device.
    Message(String),
}

/// The form of the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    Horizontal,
    Vertical,
    Number,
    Message,
}

impl Shape {
    /// None when `style` shows no volume. A message shows in any style.
    pub fn of(style: OsdStyle, content: &Content) -> Option<Self> {
        match (content, style) {
            (Content::Message(_), _) => Some(Self::Message),
            (_, OsdStyle::Off) => None,
            (_, OsdStyle::Horizontal) => Some(Self::Horizontal),
            (_, OsdStyle::Vertical) => Some(Self::Vertical),
            (_, OsdStyle::Number) => Some(Self::Number),
        }
    }

    /// Width and height at 100%.
    fn size(self) -> (i32, i32) {
        match self {
            Self::Horizontal | Self::Message => (LENGTH, HEIGHT),
            Self::Vertical => (WIDTH, LENGTH),
            Self::Number => (PAD + ICON + GAP + TEXT + PAD, HEIGHT),
        }
    }
}

/// What a press on the window is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hit {
    Bar,
    Mute,
    Nothing,
}

/// The window's size and where its parts are in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Layout {
    pub shape: Shape,
    /// In percent.
    scale: i32,
    pub width: i32,
    pub height: i32,
    pub speaker: Option<Rect>,
    pub track: Option<Rect>,
    pub text: Rect,
}

impl Layout {
    /// `scale` is in percent.
    pub fn new(shape: Shape, scale: i32) -> Self {
        let px = |v: i32| v * scale / 100;
        let (w, h) = shape.size();
        let (width, height) = (px(w), px(h));
        let size = px(ICON);
        let half = px(TRACK).max(2) / 2;
        let (mid_x, mid_y) = (width / 2, height / 2);
        let square = |left: i32, top: i32| Some(Rect::new(left, top, left + size, top + size));
        let beside = square(px(PAD), mid_y - size / 2);
        let number = Rect::new(width - px(PAD) - px(TEXT), 0, width - px(PAD), height);
        let (speaker, track, text) = match shape {
            Shape::Horizontal => {
                let left = px(PAD) + size + px(GAP);
                let track = Rect::new(left, mid_y - half, number.left - px(GAP), mid_y + half);
                (beside, Some(track), number)
            }
            Shape::Vertical => {
                let text = Rect::new(0, px(PAD), width, px(PAD) + px(LINE));
                let top = height - px(PAD) - size;
                let track =
                    Rect::new(mid_x - half, text.bottom + px(GAP), mid_x + half, top - px(GAP));
                (square(mid_x - size / 2, top), Some(track), text)
            }
            Shape::Number => (beside, None, number),
            Shape::Message => (None, None, Rect::new(px(PAD), 0, width - px(PAD), height)),
        };
        Self { shape, scale, width, height, speaker, track, text }
    }

    pub fn radius(&self) -> i32 {
        RADIUS * self.scale / 100
    }

    pub fn font(&self) -> i32 {
        FONT * self.scale / 100
    }

    pub fn margin(&self) -> i32 {
        MARGIN * self.scale / 100
    }

    /// The part of the bar filled at `percent`: empty at 0, and else at least
    /// a dot, as its ends are round.
    pub fn filled(&self, percent: u32) -> Option<Rect> {
        let track = self.track?;
        let part = |length: i32, thickness: i32| match percent.min(100) as i32 {
            0 => 0,
            percent => (length * percent / 100).max(thickness),
        };
        Some(if self.shape == Shape::Vertical {
            Rect { top: track.bottom - part(track.height(), track.width()), ..track }
        } else {
            Rect { right: track.left + part(track.width(), track.height()), ..track }
        })
    }

    /// What is at (x, y). The bar, being thin, counts across the whole
    /// window, and with half the gap beyond each end.
    pub fn hit(&self, x: i32, y: i32) -> Hit {
        let gap = GAP * self.scale / 100 / 2;
        match (self.shape, self.track) {
            (Shape::Number, _) => Hit::Mute,
            (Shape::Vertical, Some(t)) if y > t.bottom + gap => Hit::Mute,
            (Shape::Vertical, Some(t)) if y >= t.top - gap => Hit::Bar,
            (Shape::Horizontal, Some(t)) if x < t.left - gap => Hit::Mute,
            (Shape::Horizontal, Some(t)) if x <= t.right + gap => Hit::Bar,
            _ => Hit::Nothing,
        }
    }

    /// The percent at (x, y) on the bar, 0 or 100 beyond its ends.
    pub fn percent_at(&self, x: i32, y: i32) -> u32 {
        match self.track {
            Some(t) if self.shape == Shape::Vertical => {
                wheel::percent_at(t.bottom - y, 0, t.height())
            }
            Some(t) => wheel::percent_at(x, t.left, t.right),
            None => 0,
        }
    }
}

/// The edge of the monitor the taskbar is at.
#[derive(Clone, Copy)]
enum Edge {
    Top,
    Bottom,
    Left,
    Right,
}

impl Edge {
    /// Of `bar` on the monitor `m`.
    fn of(bar: Rect, m: Rect) -> Self {
        if bar.width() >= bar.height() {
            let at_top = bar.top - m.top < m.bottom - bar.bottom;
            if at_top { Self::Top } else { Self::Bottom }
        } else {
            let at_left = bar.left - m.left < m.right - bar.right;
            if at_left { Self::Left } else { Self::Right }
        }
    }
}

/// `work` without the taskbar where `place` puts the window at the taskbar's
/// edge. The work area has a taskbar that hides itself in it.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn work_beside(work: Rect, bar: Rect, monitor: Rect, place: OsdPlace) -> Rect {
    match (place, Edge::of(bar, monitor)) {
        (OsdPlace::Bottom, Edge::Bottom) => Rect { bottom: work.bottom.min(bar.top), ..work },
        (OsdPlace::Top, Edge::Top) => Rect { top: work.top.max(bar.bottom), ..work },
        _ => work,
    }
}

/// Whether the taskbar `bar` is that of `monitor`. One that hides itself is
/// mostly past the edge of its own monitor, and so mostly on the next one.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn is_bar_of(bar: Rect, monitor: Rect) -> bool {
    let (b, m) = (bar, monitor);
    let touches = b.left < m.right && b.right > m.left && b.top < m.bottom && b.bottom > m.top;
    let up = bar.moved_into(monitor);
    let (x, y) = ((up.left - bar.left).abs(), (up.top - bar.top).abs());
    let (hidden, thick) = (x.max(y), bar.width().min(bar.height()));
    touches && x.min(y) == 0 && (hidden == 0 || (thick / 2..=thick).contains(&hidden))
}

/// What the window is placed by, in screen pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Spot {
    /// The taskbar the window shows next to.
    pub bar: Rect,
    /// The monitor of that taskbar.
    pub bar_monitor: Rect,
    pub cursor: (i32, i32),
    /// The cursor's monitor without its taskbar.
    pub work: Rect,
}

impl Spot {
    /// `scale`, or less where `shape` would not fit on the screen.
    pub fn fit(&self, place: OsdPlace, shape: Shape, scale: i32) -> i32 {
        let area = if place == OsdPlace::Taskbar { self.room() } else { self.work };
        let (w, h) = shape.size();
        let most = |room: i32, size: i32| (room * 100 / (size + 2 * MARGIN)).max(1);
        scale.min(most(area.width(), w)).min(most(area.height(), h))
    }

    /// The top left of the window. Not under the cursor, where it would be
    /// in the way and stay up, unless it leaves no room beside the cursor
    /// in both directions.
    pub fn place(&self, place: OsdPlace, layout: &Layout) -> (i32, i32) {
        let (w, h, margin) = (layout.width, layout.height, layout.margin());
        let work = self.work;
        let x = work.left + (work.width() - w) / 2;
        let (area, x, y) = match place {
            OsdPlace::Taskbar => {
                let (x, y) = self.beside_bar(w, h, margin);
                (self.room(), x, y)
            }
            OsdPlace::Bottom => (work, x, work.bottom - margin - h),
            OsdPlace::Top => (work, x, work.top + margin),
            OsdPlace::Center => (work, x, work.top + (work.height() - h) / 2),
        };
        let x = x.clamp(area.left, (area.right - w).max(area.left));
        let y = y.clamp(area.top, (area.bottom - h).max(area.top));
        let (cursor_x, cursor_y) = self.cursor;
        let off_cursor = |&(x, y): &(i32, i32)| {
            !(x..x + w).contains(&cursor_x) || !(y..y + h).contains(&cursor_y)
        };
        let inside = |&(x, y): &(i32, i32)| {
            x >= area.left && y >= area.top && x + w <= area.right && y + h <= area.bottom
        };
        let clear = CLEAR * layout.scale / 100;
        let beside = [
            (x, cursor_y - clear - h),
            (x, cursor_y + clear),
            (cursor_x - clear - w, y),
            (cursor_x + clear, y),
        ];
        let at_edges =
            [(x, area.top), (x, area.bottom - h), (area.left, y), (area.right - w, y)];
        std::iter::once((x, y))
            .chain(beside)
            .chain(at_edges)
            .find(|at| off_cursor(at) && inside(at))
            .unwrap_or((x, y))
    }

    /// Beside the taskbar, on the side away from the screen edge, centred
    /// on the cursor along the taskbar.
    fn beside_bar(&self, w: i32, h: i32, margin: i32) -> (i32, i32) {
        let bar = self.bar;
        match self.edge() {
            Edge::Top => (self.cursor.0 - w / 2, bar.bottom + margin),
            Edge::Bottom => (self.cursor.0 - w / 2, bar.top - margin - h),
            Edge::Left => (bar.right + margin, self.cursor.1 - h / 2),
            Edge::Right => (bar.left - margin - w, self.cursor.1 - h / 2),
        }
    }

    /// The taskbar's monitor without the taskbar.
    fn room(&self) -> Rect {
        let (bar, m) = (self.bar, self.bar_monitor);
        match self.edge() {
            Edge::Top => Rect { top: bar.bottom, ..m },
            Edge::Bottom => Rect { bottom: bar.top, ..m },
            Edge::Left => Rect { left: bar.right, ..m },
            Edge::Right => Rect { right: bar.left, ..m },
        }
    }

    fn edge(&self) -> Edge {
        Edge::of(self.bar, self.bar_monitor)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHAPES: [Shape; 4] =
        [Shape::Horizontal, Shape::Vertical, Shape::Number, Shape::Message];
    const MONITOR: Rect = Rect::new(0, 0, 1280, 800);

    fn spot(bar: Rect, work: Rect, cursor: (i32, i32)) -> Spot {
        Spot { bar, bar_monitor: MONITOR, cursor, work }
    }

    /// A taskbar at the bottom, 48 high.
    fn bottom(cursor: (i32, i32)) -> Spot {
        spot(Rect::new(0, 752, 1280, 800), Rect::new(0, 0, 1280, 752), cursor)
    }

    #[test]
    fn keeps_clear_of_the_cursor() {
        let l = Layout::new(Shape::Horizontal, 100);
        // On a tray icon in the flyout above the taskbar.
        assert_eq!(bottom((1046, 715)).place(OsdPlace::Taskbar, &l), (926, 647));
        // On the taskbar itself nothing is in the way.
        assert_eq!(bottom((1046, 776)).place(OsdPlace::Taskbar, &l), (926, 700));
        assert_eq!(bottom((640, 380)).place(OsdPlace::Center, &l), (520, 312));
        // No room above.
        assert_eq!(bottom((640, 20)).place(OsdPlace::Top, &l), (520, 44));
        assert_eq!(bottom((100, 380)).place(OsdPlace::Center, &l), (520, 354));
        // The vertical bar has no room above or below, so it goes aside.
        let l = Layout::new(Shape::Vertical, 200);
        assert_eq!(bottom((584, 272)).place(OsdPlace::Center, &l), (424, 136));
        assert_eq!(bottom((100, 700)).place(OsdPlace::Taskbar, &l), (44, 172));
        assert_eq!(bottom((130, 500)).place(OsdPlace::Taskbar, &l), (178, 256));
        // Room at the edge of the screen only.
        let l = Layout::new(Shape::Vertical, 293);
        let s = spot(Rect::new(0, 752, 400, 800), Rect::new(0, 0, 400, 752), (200, 380));
        let s = Spot { bar_monitor: Rect::new(0, 0, 400, 800), ..s };
        assert_eq!(s.place(OsdPlace::Center, &l), (0, 24));
    }

    #[test]
    fn never_covers_the_cursor() {
        let monitors = [
            (Rect::new(0, 0, 1280, 800), 48),
            (Rect::new(-1366, -300, 0, 468), 72),
            (Rect::new(1366, 200, 3286, 1280), 72),
            (Rect::new(-1080, 100, 0, 2020), 48),
        ];
        let along = |from: i32, to: i32| (from..to).step_by(31).chain([to - 1]);
        for (m, thick) in monitors {
            for (bar, work) in bars(m, thick) {
                for shape in SHAPES {
                    for place in OsdPlace::ALL {
                        for scale in (75..=600).step_by(25) {
                            let s = Spot { bar, bar_monitor: m, cursor: (0, 0), work };
                            let l = Layout::new(shape, s.fit(place, shape, scale));
                            let (w, h) = (l.width, l.height);
                            for cx in along(m.left, m.right) {
                                for cy in along(m.top, m.bottom) {
                                    let s = Spot { cursor: (cx, cy), ..s };
                                    let (x, y) = s.place(place, &l);
                                    let covered =
                                        (x..x + w).contains(&cx) && (y..y + h).contains(&cy);
                                    let inside = x >= work.left
                                        && y >= work.top
                                        && x + w <= work.right
                                        && y + h <= work.bottom;
                                    assert!(!covered && inside, "{s:?} {l:?} {place:?}: {x} {y}");
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn covers_the_cursor_only_without_room_beside_it() {
        let l = Layout::new(Shape::Horizontal, 100);
        // As wide as the area, and higher than what is above or below.
        let m = Rect::new(0, 0, 256, 100);
        let place = |cy: i32| {
            let s = Spot { bar: Rect::new(0, 100, 256, 148), bar_monitor: m, cursor: (128, cy), work: m };
            s.place(OsdPlace::Center, &l)
        };
        assert_eq!(place(43), (8, 56));
        assert_eq!(place(44), (8, 0));
        let m = Rect { bottom: 60, ..m };
        let s = Spot { bar: Rect::new(0, 60, 256, 108), bar_monitor: m, cursor: (128, 30), work: m };
        assert_eq!(s.place(OsdPlace::Center, &l), (8, 8));
    }

    #[test]
    fn shape_of_a_style() {
        let level = Content::Level { percent: 40, muted: false };
        assert_eq!(Shape::of(OsdStyle::Off, &level), None);
        assert_eq!(Shape::of(OsdStyle::Horizontal, &level), Some(Shape::Horizontal));
        assert_eq!(Shape::of(OsdStyle::Vertical, &level), Some(Shape::Vertical));
        assert_eq!(Shape::of(OsdStyle::Number, &level), Some(Shape::Number));
        for style in OsdStyle::ALL {
            let message = Content::Message("Speakers".into());
            assert_eq!(Shape::of(style, &message), Some(Shape::Message));
        }
    }

    #[test]
    fn horizontal_sizes() {
        let l = Layout::new(Shape::Horizontal, 100);
        assert_eq!((l.width, l.height), (240, 44));
        assert_eq!(l.speaker, Some(Rect::new(14, 12, 34, 32)));
        assert_eq!(l.track, Some(Rect::new(46, 20, 170, 24)));
        assert_eq!(l.text, Rect::new(182, 0, 226, 44));
        assert_eq!((l.radius(), l.font(), l.margin()), (8, 15, 8));
        assert_eq!(l.filled(50), Some(Rect::new(46, 20, 108, 24)));
        assert_eq!(l.filled(0).unwrap().width(), 0);
        assert_eq!(l.filled(1), Some(Rect::new(46, 20, 50, 24)));

        let l = Layout::new(Shape::Horizontal, 150);
        assert_eq!((l.width, l.height), (360, 66));
        assert_eq!(l.speaker, Some(Rect::new(21, 18, 51, 48)));
        assert_eq!(l.track, Some(Rect::new(69, 30, 255, 36)));
        assert_eq!(l.text, Rect::new(273, 0, 339, 66));
        assert_eq!((l.radius(), l.font(), l.margin()), (12, 22, 12));
    }

    #[test]
    fn vertical_from_the_top() {
        let l = Layout::new(Shape::Vertical, 100);
        let (speaker, track) = (l.speaker.unwrap(), l.track.unwrap());
        assert_eq!((l.width, l.height), (56, 240));
        assert_eq!(l.text, Rect::new(0, 14, 56, 34));
        assert_eq!(track, Rect::new(26, 46, 30, 194));
        assert_eq!(speaker, Rect::new(18, 206, 38, 226));
        assert_eq!(l.filled(0).unwrap().height(), 0);
        assert_eq!(l.filled(1), Some(Rect::new(26, 190, 30, 194)));
        assert_eq!(l.filled(25), Some(Rect::new(26, 157, 30, 194)));
        assert_eq!(l.filled(100), Some(track));
    }

    #[test]
    fn horizontal_presses() {
        let l = Layout::new(Shape::Horizontal, 100);
        assert_eq!(l.hit(20, 22), Hit::Mute);
        assert_eq!(l.hit(39, 22), Hit::Mute);
        assert_eq!((l.hit(40, 0), l.percent_at(40, 0)), (Hit::Bar, 0));
        assert_eq!((l.hit(108, 43), l.percent_at(108, 43)), (Hit::Bar, 50));
        assert_eq!((l.hit(176, 22), l.percent_at(176, 22)), (Hit::Bar, 100));
        assert_eq!(l.hit(177, 22), Hit::Nothing);
    }

    #[test]
    fn vertical_presses() {
        let l = Layout::new(Shape::Vertical, 100);
        assert_eq!(l.hit(28, 20), Hit::Nothing);
        assert_eq!(l.hit(28, 39), Hit::Nothing);
        assert_eq!((l.hit(0, 40), l.percent_at(0, 40)), (Hit::Bar, 100));
        assert_eq!((l.hit(55, 120), l.percent_at(55, 120)), (Hit::Bar, 50));
        assert_eq!((l.hit(28, 200), l.percent_at(28, 200)), (Hit::Bar, 0));
        assert_eq!(l.hit(28, 201), Hit::Mute);
        assert_eq!(l.hit(28, 239), Hit::Mute);
        // Dragged off the window.
        assert_eq!(l.percent_at(28, -400), 100);
        assert_eq!(l.percent_at(28, 700), 0);
        assert_eq!(l.percent_at(900, 157), 25);
    }

    #[test]
    fn presses_without_a_bar() {
        let number = Layout::new(Shape::Number, 100);
        assert_eq!((number.width, number.height), (104, 44));
        assert_eq!((number.track, number.filled(50)), (None, None));
        let message = Layout::new(Shape::Message, 100);
        assert_eq!((message.width, message.height), (240, 44));
        assert_eq!((message.speaker, message.track), (None, None));
        for x in [0, 20, 60, 103] {
            assert_eq!(number.hit(x, 22), Hit::Mute);
            assert_eq!(message.hit(x, 22), Hit::Nothing);
        }
    }

    #[test]
    fn next_to_the_taskbar() {
        let l = Layout::new(Shape::Horizontal, 100);
        let at = |s: Spot| s.place(OsdPlace::Taskbar, &l);
        assert_eq!(at(bottom((640, 780))), (520, 700));
        assert_eq!(at(bottom((3, 780))), (0, 700));
        assert_eq!(at(bottom((1279, 780))), (1040, 700));
        let work = MONITOR;
        assert_eq!(at(spot(Rect::new(0, 0, 1280, 48), work, (640, 9))), (520, 56));
        assert_eq!(at(spot(Rect::new(0, 0, 60, 800), work, (9, 400))), (68, 378));
        assert_eq!(at(spot(Rect::new(1220, 0, 1280, 800), work, (1270, 2))), (972, 0));
        let l = Layout::new(Shape::Vertical, 100);
        assert_eq!(bottom((640, 780)).place(OsdPlace::Taskbar, &l), (612, 504));
    }

    #[test]
    fn next_to_where_a_hidden_taskbar_comes_up() {
        for m in [MONITOR, Rect::new(-1920, -300, 0, 780), Rect::new(1280, 200, 3200, 1280)] {
            for (up, _) in bars(m, 48) {
                assert_eq!(up.moved_into(m), up);
                // Off the screen but for 2 pixels, or half way.
                for off in [46, 20] {
                    let (dx, dy) = match (up.width() > up.height(), up.left == m.left, up.top == m.top) {
                        (true, _, at_top) => (0, if at_top { -off } else { off }),
                        (false, at_left, _) => (if at_left { -off } else { off }, 0),
                    };
                    let hidden =
                        Rect::new(up.left + dx, up.top + dy, up.right + dx, up.bottom + dy);
                    assert_eq!(hidden.moved_into(m), up);
                }
            }
        }
        let l = Layout::new(Shape::Horizontal, 100);
        let hidden = Rect::new(0, 798, 1280, 846).moved_into(MONITOR);
        let s = spot(hidden, MONITOR, (1176, 799));
        assert_eq!(s.place(OsdPlace::Taskbar, &l), (1040, 700));
    }

    #[test]
    fn centred_in_the_work_area() {
        let l = Layout::new(Shape::Horizontal, 100);
        let s = bottom((3, 780));
        assert_eq!(s.place(OsdPlace::Bottom, &l), (520, 700));
        assert_eq!(s.place(OsdPlace::Top, &l), (520, 8));
        assert_eq!(s.place(OsdPlace::Center, &l), (520, 354));
        // A second monitor left of the main one, its taskbar at the top.
        let s = Spot { work: Rect::new(-1920, 48, 0, 1080), ..s };
        assert_eq!(s.place(OsdPlace::Bottom, &l), (-1080, 1028));
        assert_eq!(s.place(OsdPlace::Top, &l), (-1080, 56));
        assert_eq!(s.place(OsdPlace::Center, &l), (-1080, 542));
    }

    #[test]
    fn off_a_taskbar_that_hides_itself() {
        let l = Layout::new(Shape::Horizontal, 100);
        for m in [MONITOR, Rect::new(-1280, -800, 0, 0)] {
            let [bottom, top, left, right] = bars(m, 48);
            let at = |bar: Rect, work: Rect, place: OsdPlace| {
                let work = work_beside(work, bar, m, place);
                let cursor = (m.left + 640, m.top + 400);
                let (x, y) = Spot { bar, bar_monitor: m, cursor, work }.place(place, &l);
                (x - m.left, y - m.top)
            };
            // Hidden, the work area is the whole monitor.
            assert_eq!(at(bottom.0, m, OsdPlace::Bottom), (520, 700));
            assert_eq!(at(top.0, m, OsdPlace::Top), (520, 56));
            // The same as beside one that stays.
            assert_eq!(at(bottom.0, bottom.1, OsdPlace::Bottom), (520, 700));
            assert_eq!(at(top.0, top.1, OsdPlace::Top), (520, 56));
            // At another edge it is not in the way.
            for (bar, _) in [top, left, right] {
                assert_eq!(at(bar, m, OsdPlace::Bottom), (520, 748));
            }
            for (bar, _) in [bottom, left, right] {
                assert_eq!(at(bar, m, OsdPlace::Top), (520, 8));
            }
            for (bar, _) in bars(m, 48) {
                assert_eq!(work_beside(m, bar, m, OsdPlace::Center), m);
                assert_eq!(work_beside(m, bar, m, OsdPlace::Taskbar), m);
            }
        }
    }

    #[test]
    fn taskbar_of_a_monitor() {
        let main = MONITOR;
        let below = Rect::new(0, 800, 1920, 1880);
        let above = Rect::new(0, -1080, 1920, 0);
        let right = Rect::new(1280, 0, 3200, 800);
        let monitors = [main, below, above, right];
        // Hidden at the bottom of each, but for 2 pixels, and up.
        for own in monitors {
            let hidden = Rect { top: own.bottom - 2, bottom: own.bottom + 46, ..own };
            let up = Rect { top: own.bottom - 48, ..own };
            for m in monitors {
                assert_eq!(is_bar_of(hidden, m), m == own, "{hidden:?} {m:?}");
                assert_eq!(is_bar_of(up, m), m == own, "{up:?} {m:?}");
            }
        }
        // A monitor below that starts further right.
        assert!(!is_bar_of(Rect::new(0, 798, 1280, 846), Rect::new(40, 800, 1320, 1600)));
        // At the left of the right one, hidden over the main one.
        let left = Rect::new(1234, 0, 1282, 800);
        assert!(is_bar_of(left, right) && !is_bar_of(left, main));
    }

    /// Taskbars `thick` at the bottom, top, left and right of `m`, each
    /// with the rest of the monitor.
    fn bars(m: Rect, thick: i32) -> [(Rect, Rect); 4] {
        let (bottom, top) = (m.bottom - thick, m.top + thick);
        let (left, right) = (m.left + thick, m.right - thick);
        [
            (Rect { top: bottom, ..m }, Rect { bottom, ..m }),
            (Rect { bottom: top, ..m }, Rect { top, ..m }),
            (Rect { right: left, ..m }, Rect { left, ..m }),
            (Rect { left: right, ..m }, Rect { right, ..m }),
        ]
    }

    #[test]
    fn stays_off_the_taskbar_in_the_work_area() {
        for (left, top) in [(0, 0), (-1920, -300), (1366, 200)] {
            for (w, h, thick) in [(1366, 768, 72), (1920, 1080, 144), (1080, 1920, 48)] {
                let m = Rect::new(left, top, left + w, top + h);
                for (bar, work) in bars(m, thick) {
                    let middle = ((bar.left + bar.right) / 2, (bar.top + bar.bottom) / 2);
                    for cursor in [(bar.left, bar.top), (bar.right - 1, bar.bottom - 1), middle] {
                        let s = Spot { bar, bar_monitor: m, cursor, work };
                        for shape in SHAPES {
                            for place in OsdPlace::ALL {
                                for scale in (75..=600).step_by(25) {
                                    let l = Layout::new(shape, s.fit(place, shape, scale));
                                    let (x, y) = s.place(place, &l);
                                    let inside = x >= work.left
                                        && y >= work.top
                                        && x + l.width <= work.right
                                        && y + l.height <= work.bottom;
                                    assert!(inside, "{s:?} {shape:?} {place:?} {scale}: {x} {y} {l:?}");
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn shrinks_only_when_it_must() {
        let s = bottom((640, 780));
        assert_eq!(s.fit(OsdPlace::Taskbar, Shape::Vertical, 293), 293);
        assert_eq!(s.fit(OsdPlace::Taskbar, Shape::Vertical, 300), 293);
        assert_eq!(s.fit(OsdPlace::Center, Shape::Vertical, 300), 293);
    }
}
