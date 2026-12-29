//! Where the menu bar and the cursor are. Reads only. Places are in points
//! from the top left of the main screen, as [`Spot`] wants them; AppKit
//! counts from its bottom left.

use objc2::MainThreadMarker;
use objc2_app_kit::{NSEvent, NSScreen, NSStatusBar};
use objc2_core_foundation::{CFDictionary, CFNumber, CFString, CFType, CGRect};
use objc2_core_graphics::{
    CGRectMakeWithDictionaryRepresentation, CGWindowListCopyWindowInfo, CGWindowListOption,
    kCGNullWindowID, kCGWindowBounds, kCGWindowLayer,
};
use objc2_foundation::{NSPoint, NSRect};

use crate::osd_layout::{Rect, Spot};

/// The window level of the menu bar, kCGMainMenuWindowLevel.
const MENU_BAR_LEVEL: i64 = 24;
/// More than any menu bar is high.
const NEAR: i32 = 64;

/// The height of the main screen, from which AppKit's places are turned
/// over.
fn main_height(mtm: MainThreadMarker) -> f64 {
    NSScreen::screens(mtm).firstObject().map_or(0.0, |s| s.frame().size.height)
}

fn flipped(r: NSRect, main_height: f64) -> Rect {
    let top = main_height - r.origin.y - r.size.height;
    Rect::new(
        r.origin.x.round() as i32,
        top.round() as i32,
        (r.origin.x + r.size.width).round() as i32,
        (top + r.size.height).round() as i32,
    )
}

/// The bottom left of a window for AppKit whose top left is at (x, y).
pub fn origin(mtm: MainThreadMarker, (x, y): (i32, i32), height: i32) -> NSPoint {
    NSPoint::new(f64::from(x), main_height(mtm) - f64::from(y + height))
}

fn contains(r: &Rect, (x, y): (i32, i32)) -> bool {
    (r.left..r.right).contains(&x) && (r.top..r.bottom).contains(&y)
}

fn cursor(main_height: f64) -> (i32, i32) {
    let at = NSEvent::mouseLocation();
    (at.x.floor() as i32, (main_height - at.y).floor() as i32)
}

/// A screen: all of it, and without the menu bar and the Dock.
#[derive(Clone, Copy)]
struct Screen {
    frame: Rect,
    work: Rect,
}

/// The main screen first.
fn screens(mtm: MainThreadMarker, main_height: f64) -> Vec<Screen> {
    let screen = |s: &NSScreen| Screen {
        frame: flipped(s.frame(), main_height),
        work: flipped(s.visibleFrame(), main_height),
    };
    NSScreen::screens(mtm).iter().map(|s| screen(&s)).collect()
}

/// The menu bar under the cursor, None when the cursor is elsewhere or the
/// menu bar is hidden there, as by a full screen window.
pub fn under_cursor(mtm: MainThreadMarker) -> Option<Spot> {
    let height = main_height(mtm);
    let cursor = cursor(height);
    let screen = screens(mtm, height).into_iter().find(|s| contains(&s.frame, cursor))?;
    // The list of windows is slow to get, and most scrolling is elsewhere.
    if cursor.1 >= screen.frame.top + NEAR {
        return None;
    }
    let bar = menu_bars().into_iter().find(|bar| {
        contains(bar, cursor) && bar.width() >= screen.frame.width() && bar.height() < NEAR
    })?;
    Some(Spot { bar, bar_monitor: screen.frame, cursor, work: screen.work })
}

/// The main screen's menu bar, for what does not start at the cursor.
pub fn main(mtm: MainThreadMarker) -> Option<Spot> {
    let height = main_height(mtm);
    let cursor = cursor(height);
    let screens = screens(mtm, height);
    let main = *screens.first()?;
    let work = screens.iter().find(|s| contains(&s.frame, cursor)).unwrap_or(&main).work;
    // No room is kept for a menu bar that hides.
    let thickness = NSStatusBar::systemStatusBar().thickness().ceil() as i32;
    let bottom = main.work.top.max(main.frame.top + thickness);
    let bar = Rect { bottom, ..main.frame };
    Some(Spot { bar, bar_monitor: main.frame, cursor, work })
}

/// What the menu bar and the Dock leave of the screen whose top left is at
/// `at`, that in the screen's pixels, and how many of them make a point.
pub fn room(mtm: MainThreadMarker, at: (f64, f64)) -> Option<(Rect, f64)> {
    let height = main_height(mtm);
    NSScreen::screens(mtm).iter().find_map(|s| {
        let (frame, scale) = (flipped(s.frame(), height), s.backingScaleFactor());
        let near = |points: i32, pixels: f64| (f64::from(points) * scale - pixels).abs() <= scale;
        (near(frame.left, at.0) && near(frame.top, at.1))
            .then(|| (flipped(s.visibleFrame(), height), scale))
    })
}

/// The same of every screen, in points.
pub fn rooms(mtm: MainThreadMarker) -> Vec<(Rect, f64)> {
    let height = main_height(mtm);
    let room = |s: &NSScreen| (flipped(s.visibleFrame(), height), s.backingScaleFactor());
    NSScreen::screens(mtm).iter().map(|s| room(&s)).collect()
}

/// The windows on the screen at the menu bar's level. Their level and
/// place, unlike their name, can be read without a permission.
fn menu_bars() -> Vec<Rect> {
    let Some(list) = CGWindowListCopyWindowInfo(CGWindowListOption::OptionOnScreenOnly, kCGNullWindowID)
    else {
        return Vec::new();
    };
    // Documented as an array of dictionaries with text keys.
    let list = unsafe { list.cast_unchecked::<CFDictionary<CFString, CFType>>() };
    list.iter().filter_map(|window| menu_bar(&window)).collect()
}

fn menu_bar(window: &CFDictionary<CFString, CFType>) -> Option<Rect> {
    let level = window.get(unsafe { kCGWindowLayer })?.downcast::<CFNumber>().ok()?;
    if level.as_i64() != Some(MENU_BAR_LEVEL) {
        return None;
    }
    let bounds = window.get(unsafe { kCGWindowBounds })?.downcast::<CFDictionary>().ok()?;
    let mut r = CGRect::default();
    // Counted from the top left already.
    unsafe { CGRectMakeWithDictionaryRepresentation(Some(&bounds), &mut r) }.then(|| {
        Rect::new(
            r.origin.x.round() as i32,
            r.origin.y.round() as i32,
            (r.origin.x + r.size.width).round() as i32,
            (r.origin.y + r.size.height).round() as i32,
        )
    })
}
