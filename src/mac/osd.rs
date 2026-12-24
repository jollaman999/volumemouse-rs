//! A small window that shows the volume for a moment after a change, in
//! the shape and place of the settings. A click or drag on the bar sets
//! the volume, a click on the speaker mutes or unmutes. It never takes
//! focus and stays while the cursor is on it.

use std::cell::{Cell, RefCell};

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{AnyThread, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{
    NSAppearanceCustomization, NSAppearanceNameAqua, NSAppearanceNameDarkAqua, NSBackingStoreType,
    NSBezierPath, NSColor, NSEvent, NSFont, NSFontAttributeName, NSFontWeightSemibold,
    NSForegroundColorAttributeName, NSLineBreakMode, NSMutableParagraphStyle, NSPanel,
    NSParagraphStyleAttributeName, NSPopUpMenuWindowLevel, NSRectFill, NSStringDrawing,
    NSTextAlignment, NSTrackingArea, NSTrackingAreaOptions, NSView, NSWindowCollectionBehavior,
    NSWindowStyleMask,
};
use objc2_foundation::{
    NSArray, NSDictionary, NSPoint, NSRect, NSRunLoop, NSRunLoopCommonModes, NSSize, NSString,
    NSTimer,
};

use super::{bar, menu};
use crate::config::{OsdStyle, Settings, Theme};
use crate::icon;
use crate::osd_colors::Colors;
use crate::osd_layout::{Content, Hit, Layout, Rect, Shape, Spot};

/// What the window is drawn and placed by.
#[derive(Clone, Copy)]
struct Look {
    settings: Settings,
    spot: Spot,
}

/// The window as it is up.
#[derive(Clone)]
struct Shown {
    content: Content,
    layout: Layout,
    look: Look,
    /// The look to take on when the drag ends.
    next: Option<Look>,
}

thread_local! {
    /// None until the window first shows. Never borrowed during a call
    /// that may come back into the view.
    static SHOWN: RefCell<Option<Shown>> = const { RefCell::new(None) };
    /// Whether the bar is being dragged.
    static DRAGGING: Cell<bool> = const { Cell::new(false) };
    /// Hides the window.
    static TIMER: RefCell<Option<Retained<NSTimer>>> = const { RefCell::new(None) };
}

fn shown() -> Option<Shown> {
    SHOWN.with(|s| s.borrow().clone())
}

/// What the user did on the window.
pub enum Action {
    /// Set the volume to this percent.
    Set(u32),
    ToggleMute,
}

/// Clones are of the same window.
#[derive(Clone)]
pub struct Osd {
    panel: Retained<NSPanel>,
    view: Retained<View>,
}

impl Osd {
    pub fn new(mtm: MainThreadMarker) -> Self {
        let nowhere = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(1.0, 1.0));
        let panel = NSPanel::initWithContentRect_styleMask_backing_defer(
            NSPanel::alloc(mtm),
            nowhere,
            NSWindowStyleMask::Borderless | NSWindowStyleMask::NonactivatingPanel,
            NSBackingStoreType::Buffered,
            true,
        );
        let view: Retained<View> = unsafe { msg_send![View::alloc(mtm), initWithFrame: nowhere] };
        // Always active: the program never is.
        let options = NSTrackingAreaOptions::MouseEnteredAndExited
            | NSTrackingAreaOptions::ActiveAlways
            | NSTrackingAreaOptions::InVisibleRect;
        let owner: &AnyObject = &view;
        let area = unsafe {
            NSTrackingArea::initWithRect_options_owner_userInfo(
                NSTrackingArea::alloc(),
                nowhere,
                options,
                Some(owner),
                None,
            )
        };
        view.addTrackingArea(&area);
        panel.setContentView(Some(&view));
        panel.setLevel(NSPopUpMenuWindowLevel);
        panel.setCollectionBehavior(
            NSWindowCollectionBehavior::CanJoinAllSpaces
                | NSWindowCollectionBehavior::FullScreenAuxiliary
                | NSWindowCollectionBehavior::Stationary
                | NSWindowCollectionBehavior::IgnoresCycle,
        );
        panel.setHidesOnDeactivate(false);
        panel.setOpaque(false);
        panel.setBackgroundColor(Some(&NSColor::clearColor()));
        panel.setHasShadow(false);
        Self { panel, view }
    }

    /// Shows the volume for the time in `settings`, at `spot` or where else
    /// they say. While the window is up it stays where it is and only the
    /// number changes; it finds a new place when its shape, size or place
    /// in the settings changes or it shows again after hiding. New settings
    /// wait for the end of a drag.
    pub fn show(&self, settings: &Settings, spot: Spot, percent: u32, muted: bool) {
        self.put(Look { settings: *settings, spot }, Content::Level { percent, muted });
    }

    /// Shows a short text in place of the volume, in every style.
    pub fn message(&self, settings: &Settings, spot: Spot, text: String) {
        self.put(Look { settings: *settings, spot }, Content::Message(text));
    }

    /// Changes what the window shows and restarts its time, if it is up.
    pub fn update(&self, percent: u32, muted: bool) {
        if let Some(s) = shown().filter(|_| self.panel.isVisible()) {
            self.put(s.next.unwrap_or(s.look), Content::Level { percent, muted });
        }
    }

    /// Takes on changed settings if the window is up, after a drag if there
    /// is one. Hides the volume when they turn it off.
    pub fn follow(&self, settings: &Settings) {
        let Some(s) = shown().filter(|_| self.panel.isVisible()) else {
            return;
        };
        let look = Look { settings: *settings, ..s.next.unwrap_or(s.look) };
        if DRAGGING.get() {
            SHOWN.set(Some(Shown { next: Some(look), ..s }));
        } else if settings.osd_style == OsdStyle::Off && matches!(s.content, Content::Level { .. }) {
            self.hide();
        } else {
            self.put(look, s.content);
        }
    }

    fn put(&self, look: Look, content: Content) {
        let old = shown().filter(|_| self.panel.isVisible());
        let shape = Shape::of(look.settings.osd_style, &content);
        match (old, shape) {
            (Some(old), _) if DRAGGING.get() && matches!(content, Content::Level { .. }) => {
                SHOWN.set(Some(Shown { content, next: Some(look), ..old }));
            }
            // A message stays up when the style shows no volume.
            (Some(_), None) => {}
            (None, None) => return,
            (Some(old), Some(shape)) if shape == old.layout.shape && same_place(&old.look, &look) => {
                let look = Look { settings: look.settings, ..old.look };
                SHOWN.set(Some(Shown { content, look, next: None, ..old }));
            }
            (_, Some(shape)) => {
                let place = look.settings.osd_place;
                let scale = look.spot.fit(place, shape, look.settings.osd_size as i32);
                let layout = Layout::new(shape, scale);
                SHOWN.set(Some(Shown { content, layout, look, next: None }));
                self.move_to(&layout, look.spot.place(place, &layout));
            }
        }
        self.view.setNeedsDisplay(true);
        self.restart_timer();
    }

    /// Takes on what came during the drag that just ended.
    fn drag_ended(&self) {
        match shown() {
            Some(Shown { next: Some(next), .. }) => self.follow(&next.settings),
            _ => self.restart_timer(),
        }
    }

    fn move_to(&self, layout: &Layout, at: (i32, i32)) {
        DRAGGING.set(false);
        let size = NSSize::new(f64::from(layout.width), f64::from(layout.height));
        let origin = bar::origin(self.panel.mtm(), at, layout.height);
        self.panel.setFrame_display(NSRect::new(origin, size), true);
        self.panel.orderFrontRegardless();
    }

    fn hide(&self) {
        self.panel.orderOut(None);
        // Last: called from the timer, `self` may be gone with it.
        if let Some(timer) = TIMER.take() {
            timer.invalidate();
        }
    }

    /// Hides the window once its time passes from now. In use then, it
    /// stays for that time again.
    fn restart_timer(&self) {
        let Some(s) = shown() else {
            return;
        };
        let osd = self.clone();
        let passed = RcBlock::new(move |_| {
            if !DRAGGING.get() && !osd.under_cursor() {
                osd.hide();
            }
        });
        let seconds = f64::from(s.look.settings.osd_ms) / 1000.0;
        let timer = unsafe { NSTimer::timerWithTimeInterval_repeats_block(seconds, true, &passed) };
        // Also while a menu is open.
        unsafe { NSRunLoop::currentRunLoop().addTimer_forMode(&timer, NSRunLoopCommonModes) };
        if let Some(old) = TIMER.replace(Some(timer)) {
            old.invalidate();
        }
    }

    /// Whether the cursor is on the window; false while it is hidden.
    pub fn under_cursor(&self) -> bool {
        let (at, r) = (NSEvent::mouseLocation(), self.panel.frame());
        self.panel.isVisible()
            && (r.origin.x..r.origin.x + r.size.width).contains(&at.x)
            && (r.origin.y..r.origin.y + r.size.height).contains(&at.y)
    }
}

/// Whether the settings of both put a window of one shape at one place in
/// one size.
fn same_place(a: &Look, b: &Look) -> bool {
    (a.settings.osd_place, a.settings.osd_size) == (b.settings.osd_place, b.settings.osd_size)
}

define_class!(
    // SAFETY: NSView may be subclassed, and View does not implement Drop.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "VolumeMouseOsdView"]
    struct View;

    impl View {
        /// Places count from the top left, as in the layout.
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }

        #[unsafe(method(acceptsFirstMouse:))]
        fn accepts_first_mouse(&self, _event: Option<&NSEvent>) -> bool {
            true
        }

        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, _dirty: NSRect) {
            if let Some(s) = shown() {
                draw(&s, self.is_dark(s.look.settings.theme));
            }
        }

        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, event: &NSEvent) {
            press(self.mouse_at(event));
        }

        #[unsafe(method(mouseDragged:))]
        fn mouse_dragged(&self, event: &NSEvent) {
            if DRAGGING.get() {
                drag(self.mouse_at(event));
            }
        }

        #[unsafe(method(mouseUp:))]
        fn mouse_up(&self, _event: &NSEvent) {
            if DRAGGING.replace(false) {
                super::app::with_osd(Osd::drag_ended);
            }
        }

        #[unsafe(method(mouseExited:))]
        fn mouse_exited(&self, _event: &NSEvent) {
            super::app::with_osd(Osd::restart_timer);
        }
    }
);

impl View {
    fn is_dark(&self, theme: Theme) -> bool {
        match theme {
            Theme::Light => false,
            Theme::Dark => true,
            Theme::System => {
                let (light, dark) = unsafe { (NSAppearanceNameAqua, NSAppearanceNameDarkAqua) };
                let names = NSArray::from_slice(&[light, dark]);
                let best = self.effectiveAppearance().bestMatchFromAppearancesWithNames(&names);
                best.is_some_and(|name| *name == *dark)
            }
        }
    }

    fn mouse_at(&self, event: &NSEvent) -> (i32, i32) {
        let at = self.convertPoint_fromView(event.locationInWindow(), None);
        (at.x.floor() as i32, at.y.floor() as i32)
    }
}

/// The button went down at (x, y).
fn press((x, y): (i32, i32)) {
    let Some(s) = shown() else {
        return;
    };
    match s.layout.hit(x, y) {
        Hit::Mute => super::app::osd_action(Action::ToggleMute),
        Hit::Bar => {
            DRAGGING.set(true);
            super::app::osd_action(Action::Set(s.layout.percent_at(x, y)));
        }
        Hit::Nothing => {}
    }
}

/// The mouse moved to (x, y) with the bar held.
fn drag((x, y): (i32, i32)) {
    let Some(s) = shown() else {
        return;
    };
    let to = s.layout.percent_at(x, y);
    if !matches!(s.content, Content::Level { percent, .. } if percent == to) {
        super::app::osd_action(Action::Set(to));
    }
}

fn draw(s: &Shown, dark: bool) {
    let l = &s.layout;
    let c = Colors::new(dark, s.look.settings.osd_back);
    let all = ns_rect(Rect::new(0, 0, l.width, l.height));
    // Nothing of the last drawing may show through this one.
    NSColor::clearColor().set();
    NSRectFill(all);
    // Of the background alone: what is on it stays easy to read.
    let opacity = f64::from(s.look.settings.osd_opacity) / 100.0;
    let radius = f64::from(l.radius());
    color(c.back, opacity).setFill();
    rounded(all, radius).fill();
    // A line is drawn to both sides of its path.
    let inside = NSRect::new(
        NSPoint::new(0.5, 0.5),
        NSSize::new(all.size.width - 1.0, all.size.height - 1.0),
    );
    color(c.edge, opacity).setStroke();
    rounded(inside, radius - 0.5).stroke();
    match &s.content {
        Content::Level { percent, muted } => {
            draw_level(s, &c, *percent, *muted);
            draw_text(l, &format!("{percent}%"), if *muted { c.text_muted } else { c.text });
        }
        Content::Message(text) => draw_text(l, text, c.text),
    }
}

/// The speaker and the bar, where the shape has them.
fn draw_level(s: &Shown, c: &Colors, percent: u32, muted: bool) {
    if let Some(r) = s.layout.speaker {
        let speaker = if muted { icon::speaker_muted } else { icon::speaker };
        let [_, red, green, blue] = c.text.to_be_bytes();
        if let Some(image) = menu::image(r.width() as u32, [red, green, blue], speaker) {
            // Upright although the view counts from the top.
            unsafe {
                image.drawInRect_fromRect_operation_fraction_respectFlipped_hints(
                    ns_rect(r),
                    NSRect::ZERO,
                    objc2_app_kit::NSCompositingOperation::SourceOver,
                    1.0,
                    true,
                    None,
                )
            };
        }
    }
    if let (Some(track), Some(full)) = (s.layout.track, s.layout.filled(percent)) {
        fill(track, c.empty);
        if full.width() > 0 && full.height() > 0 {
            fill(full, if muted { c.muted } else { s.look.settings.osd_color });
        }
    }
}

/// One line, in the middle of its area from top to bottom.
fn draw_text(l: &Layout, text: &str, rgb: u32) {
    let style = NSMutableParagraphStyle::new();
    style.setAlignment(match l.shape {
        Shape::Horizontal | Shape::Number => NSTextAlignment::Right,
        Shape::Vertical | Shape::Message => NSTextAlignment::Center,
    });
    style.setLineBreakMode(if l.shape == Shape::Message {
        NSLineBreakMode::ByTruncatingTail
    } else {
        NSLineBreakMode::ByClipping
    });
    let weight = unsafe { NSFontWeightSemibold };
    let font = NSFont::monospacedDigitSystemFontOfSize_weight(f64::from(l.font()), weight);
    let color = color(rgb, 1.0);
    let names = unsafe {
        [NSFontAttributeName, NSForegroundColorAttributeName, NSParagraphStyleAttributeName]
    };
    let values: [&AnyObject; 3] = [&font, &color, &style];
    let attributes = NSDictionary::from_slices(&names, &values);
    let text = NSString::from_str(text);
    unsafe {
        let height = text.sizeWithAttributes(Some(&attributes)).height;
        let mut area = ns_rect(l.text);
        area.origin.y += (area.size.height - height) / 2.0;
        area.size.height = height;
        text.drawInRect_withAttributes(area, Some(&attributes));
    }
}

/// A bar with round ends.
fn fill(r: Rect, rgb: u32) {
    color(rgb, 1.0).setFill();
    rounded(ns_rect(r), f64::from(r.width().min(r.height())) / 2.0).fill();
}

fn rounded(r: NSRect, radius: f64) -> Retained<NSBezierPath> {
    NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(r, radius, radius)
}

fn color(rgb: u32, alpha: f64) -> Retained<NSColor> {
    let [_, r, g, b] = rgb.to_be_bytes().map(|v| f64::from(v) / 255.0);
    NSColor::colorWithSRGBRed_green_blue_alpha(r, g, b, alpha)
}

fn ns_rect(r: Rect) -> NSRect {
    NSRect::new(
        NSPoint::new(f64::from(r.left), f64::from(r.top)),
        NSSize::new(f64::from(r.width()), f64::from(r.height())),
    )
}
