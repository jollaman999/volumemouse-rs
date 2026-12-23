//! The settings window, the same on every OS. It runs in a process of its
//! own, so the resident program never loads the graphics. What differs by
//! OS is behind [`Host`].

mod form;
pub mod keys;

use std::path::PathBuf;
use std::sync::Arc;

use eframe::egui::{self, vec2};

use crate::config::{Settings, Value};
use crate::hotkey::Hotkey;
use crate::icon;
use crate::text::{self, Text};
use form::Form;
use keys::{Keys, Press};

/// What the window needs from the OS.
pub trait Host {
    fn text(&self) -> &'static Text;
    /// Font files that draw [`Host::text`], best first.
    fn fonts(&self) -> Vec<PathBuf>;
    fn load(&self) -> Settings;
    /// Stores the settings and has the running program read them again.
    fn save(&self, settings: &Settings);
    fn starts_at_sign_in(&self) -> bool;
    fn set_start_at_sign_in(&self, on: bool);
    /// The events the window is about to handle, before [`Host::key_down`]
    /// is asked at a frame.
    fn told(&self, _events: &[egui::Event]) {}
    /// Whether the key of a Windows virtual-key code is down, or was since
    /// the last call.
    fn key_down(&self, vk: u16) -> bool;
    /// Whether another program holds the hotkey.
    fn hotkey_taken(&self, hotkey: Hotkey) -> bool;
    /// The hotkeys the running program could not take as another program
    /// has them, by place in [`keys::Slot::ALL`].
    fn hotkeys_missing(&self) -> [bool; 5];
    /// Whether the desktop has hotkeys for programs at all.
    fn hotkeys_work(&self) -> bool {
        true
    }
    /// The hotkeys as the desktop has them, by place in [`keys::Slot::ALL`],
    /// where the user can change them there too. None for one as it is set
    /// here.
    fn hotkeys_there(&self) -> [Option<String>; 5] {
        Default::default()
    }
    /// Has the running program let go of its hotkeys while a field waits
    /// for a key. Said again every [`READ_EVERY`]: it takes them back by
    /// itself once that stops.
    fn lend_hotkeys(&self, on: bool);
}

/// What draws the window: OpenGL, and Direct3D where that fails.
#[cfg(windows)]
const RENDERERS: [eframe::Renderer; 2] = [eframe::Renderer::Glow, eframe::Renderer::Wgpu];
#[cfg(not(windows))]
const RENDERERS: [eframe::Renderer; 1] = [eframe::Renderer::Glow];

const WIDTH: f32 = 460.0;
const MARGIN: egui::Margin = egui::Margin::symmetric(24, 16);
const TITLE_BAR: f32 = 32.0;
const TASKBAR: f32 = 48.0;
/// How often the settings are read again, in seconds: the tray menu may
/// change them too.
const READ_EVERY: f64 = 0.5;
/// How long the window's place may take to follow a new scale, in seconds.
const SETTLED_AFTER: f64 = 1.0;

/// Whose text needs no font of the OS.
const LANGID_EN_US: u16 = 0x0409;

const ICON_SIZE: u32 = 64;
const ICON_RGB: [u8; 3] = [0x00, 0x78, 0xd4];

/// The window's title, by which a second start finds the first window.
pub fn title(host: &dyn Host) -> String {
    format!("{} - volumemouse-rs", host.text().settings)
}

/// The empty one leaves the bundle's own icon in the Dock.
fn window_icon() -> egui::IconData {
    if cfg!(target_os = "macos") {
        return egui::IconData::default();
    }
    egui::IconData {
        rgba: icon::speaker(ICON_SIZE, ICON_RGB),
        width: ICON_SIZE,
        height: ICON_SIZE,
    }
}

/// Shows the window until it is closed.
pub fn run(host: &dyn Host) -> Result<(), String> {
    let (fonts, text) = fonts(host);
    let height = content_height(&fonts, text);
    let mut result = Ok(());
    for renderer in RENDERERS {
        let options = eframe::NativeOptions {
            viewport: egui::ViewportBuilder::default()
                .with_app_id("volumemouse-rs")
                .with_inner_size([WIDTH, height])
                .with_resizable(false)
                .with_maximize_button(false)
                .with_icon(window_icon()),
            renderer,
            centered: true,
            ..Default::default()
        };
        let fonts = fonts.clone();
        result = eframe::run_native(
            &title(host),
            options,
            Box::new(move |cc| {
                prepare(&cc.egui_ctx, fonts);
                Ok(Box::new(Window::new(host, text, height)))
            }),
        )
        .map_err(|e| e.to_string());
        if result.is_ok() {
            break;
        }
    }
    result
}

/// egui's fonts with the OS's own font first, and the text to show:
/// English when no font for the user's language can be read.
fn fonts(host: &dyn Host) -> (egui::FontDefinitions, &'static Text) {
    let mut fonts = egui::FontDefinitions::default();
    let Some(bytes) = host.fonts().iter().find_map(|path| std::fs::read(path).ok()) else {
        return (fonts, text::for_langid(LANGID_EN_US));
    };
    let name = "system".to_string();
    fonts.font_data.insert(name.clone(), Arc::new(centered(bytes, 0)));
    for family in fonts.families.values_mut() {
        family.insert(0, name.clone());
    }
    (fonts, host.text())
}

/// Font `index` of a file, drawn in the middle of its lines: egui puts all
/// of the space between lines below the text.
fn centered(file: Vec<u8>, index: u32) -> egui::FontData {
    let y_offset_factor = line_gap(&file, index).unwrap_or(0.0) / 2.0;
    let tweak = egui::FontTweak { y_offset_factor, ..Default::default() };
    egui::FontData { index, ..egui::FontData::from_owned(file) }.tweak(tweak)
}

/// The space font `index` of a file asks for between lines, in parts of its
/// size. Only a collection has fonts past 0.
fn line_gap(file: &[u8], index: u32) -> Option<f32> {
    let u16_at = |at: usize| Some(u16::from_be_bytes(*file.get(at..)?.first_chunk()?));
    let u32_at = |at: usize| Some(u32::from_be_bytes(*file.get(at..)?.first_chunk()?) as usize);
    let font = if file.starts_with(b"ttcf") {
        if index as usize >= u32_at(8)? {
            return None;
        }
        u32_at(12 + 4 * index as usize)?
    } else if index == 0 {
        0
    } else {
        return None;
    };
    let table = |tag: &[u8]| {
        let mut records = (0..usize::from(u16_at(font + 4)?)).map(|i| font + 12 + 16 * i);
        u32_at(records.find(|&at| file.get(at..at + 4) == Some(tag))? + 8)
    };
    let em = u16_at(table(b"head")? + 18)?;
    let gap = u16_at(table(b"hhea")? + 8)?.cast_signed();
    (em > 0).then(|| f32::from(gap) / f32::from(em))
}

fn prepare(ctx: &egui::Context, fonts: egui::FontDefinitions) {
    ctx.set_fonts(fonts);
    ctx.all_styles_mut(|style| {
        style.spacing.item_spacing = vec2(8.0, 3.0);
        style.spacing.button_padding = vec2(10.0, 3.0);
        style.spacing.interact_size = vec2(form::SIDE_WIDTH, form::ROW_HEIGHT);
        style.spacing.icon_width = 18.0;
        style.spacing.icon_width_inner = 11.0;
        style.spacing.slider_width = form::FIELD_WIDTH;
        style.spacing.combo_width = form::FIELD_WIDTH;
        let widgets = &mut style.visuals.widgets;
        widgets.noninteractive.fg_stroke.color = widgets.inactive.fg_stroke.color;
        for font in style.text_styles.values_mut() {
            font.size = 14.0;
        }
    });
}

/// The height of everything in the window, laid out without one.
fn content_height(fonts: &egui::FontDefinitions, text: &'static Text) -> f32 {
    let ctx = egui::Context::default();
    prepare(&ctx, fonts.clone());
    let mut form = Form::new(text, Settings::default(), false);
    let mut height = 0.0;
    let input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(WIDTH, 4000.0))),
        ..Default::default()
    };
    let mut output = ctx.run_ui(input, |ui| {
        ui.set_width(WIDTH - MARGIN.sum().x);
        form.show(ui);
        height = ui.min_rect().height();
    });
    output.textures_delta.clear();
    height.ceil() + MARGIN.sum().y + 2.0
}

struct Window<'a> {
    host: &'a dyn Host,
    form: Form,
    /// The settings and the sign-in start as last stored or read.
    stored: (Settings, bool),
    read_at: f64,
    keys: Keys,
    /// When the running program was last told to let go of its hotkeys.
    lent_at: Option<f64>,
    /// The height of everything in the window.
    height: f32,
    /// The screen the window was last fitted to, and when.
    fitted: Option<(Screen, f64)>,
}

impl<'a> Window<'a> {
    fn new(host: &'a dyn Host, text: &'static Text, height: f32) -> Self {
        let stored = (host.load(), host.starts_at_sign_in());
        Self {
            host,
            form: Form::new(text, stored.0, stored.1),
            stored,
            read_at: 0.0,
            keys: Keys::default(),
            lent_at: None,
            height,
            fitted: None,
        }
    }

    /// Moves the window, opened in the middle of the screen, to the middle
    /// of what a taskbar leaves of it. Later, once the screen or its scale
    /// is another, only as far as it takes to lie within that.
    fn fit(&mut self, ctx: &egui::Context, screen: Screen, now: f64) {
        let since = match self.fitted {
            Some((last, at)) if last == screen => at,
            _ => now,
        };
        let first = self.fitted.is_none();
        self.fitted = Some((screen, since));
        if now - since > SETTLED_AFTER {
            return;
        }
        let (outer, inner) = ctx.input(|i| (i.viewport().outer_rect, i.viewport().inner_rect));
        let (size, place) = fitted(self.height, screen.area(), outer, inner, first);
        if first || inner.is_none_or(|i| (i.height() - size.y).abs() > 1.0) {
            ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(size));
        }
        if let (Some(outer), Some(place)) = (outer, place)
            && (outer.min - place).length() > 1.0
        {
            ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(place));
        }
        ctx.request_repaint_after_secs(0.1);
    }

    /// Stores a change once no mouse button is down, so a drag is stored
    /// at its end; without one, takes over what others changed. Whether
    /// that is still to be shown.
    fn sync(&mut self, now: f64, pointer_down: bool) -> bool {
        let shown = (self.form.settings, self.form.start);
        if shown != self.stored || self.form.restored {
            if !pointer_down {
                self.store();
            }
            false
        } else if now - self.read_at >= READ_EVERY {
            let before = (self.stored, self.form.missing);
            self.stored = (self.host.load(), self.host.starts_at_sign_in());
            (self.form.settings, self.form.start) = self.stored;
            self.form.missing = self.host.hotkeys_missing();
            self.form.works = self.host.hotkeys_work();
            self.form.there = self.host.hotkeys_there();
            self.read_at = now;
            before != (self.stored, self.form.missing)
        } else {
            false
        }
    }

    fn store(&mut self) {
        let shown = (self.form.settings, self.form.start);
        let restored = std::mem::take(&mut self.form.restored);
        if shown.0 != self.stored.0 || restored {
            if !restored {
                self.form.settings = with_changes(self.host.load(), &self.stored.0, &shown.0);
            }
            self.host.save(&self.form.settings);
        }
        if shown.1 != self.stored.1 {
            self.host.set_start_at_sign_in(shown.1);
        }
        self.stored = (self.form.settings, shown.1);
    }

    /// Has the hotkeys do nothing for as long as a field waits.
    fn lend(&mut self, now: f64) {
        if self.form.waiting.is_none() {
            if self.lent_at.take().is_some() {
                self.host.lend_hotkeys(false);
            }
        } else if self.lent_at.is_none_or(|at| now - at >= READ_EVERY) {
            self.host.lend_hotkeys(true);
            self.lent_at = Some(now);
        }
    }

    /// Takes the hotkey pressed for the waiting field, if any.
    fn listen(&mut self, focused: bool) {
        let Some(slot) = self.form.waiting else {
            self.keys = Keys::default();
            return;
        };
        if !focused {
            self.form.waiting = None;
            return;
        }
        match self.keys.pressed(|vk| self.host.key_down(vk)) {
            Some(Press::Cancel) => self.form.waiting = None,
            Some(Press::Hotkey(hotkey)) => {
                self.form.waiting = None;
                let taken = |h| self.host.hotkey_taken(h);
                self.form.refused = slot.put(&mut self.form.settings, hotkey, taken).err();
            }
            None => {}
        }
    }
}

/// A monitor in pixels, and how many of them make a point.
#[derive(Clone, Copy, PartialEq)]
struct Screen {
    pixels: egui::Rect,
    scale: f32,
}

impl Screen {
    fn of(ctx: &egui::Context, frame: &eframe::Frame) -> Option<Self> {
        let monitor = frame.winit_window()?.current_monitor()?;
        let (at, size) = (monitor.position(), monitor.size());
        let min = egui::pos2(at.x as f32, at.y as f32);
        let pixels = egui::Rect::from_min_size(min, vec2(size.width as f32, size.height as f32));
        Some(Self { pixels, scale: ctx.pixels_per_point() })
    }

    fn area(&self) -> egui::Rect {
        self.pixels / self.scale
    }
}

/// The size inside the window's frame, and where its corner goes, for the
/// window to show as much of `height` as fits on `screen` above a taskbar.
fn fitted(
    height: f32,
    screen: egui::Rect,
    outer: Option<egui::Rect>,
    inner: Option<egui::Rect>,
    center: bool,
) -> (egui::Vec2, Option<egui::Pos2>) {
    let edge = outer.zip(inner).map_or(egui::Vec2::ZERO, |(o, i)| o.size() - i.size());
    let edge = edge.max(vec2(0.0, TITLE_BAR));
    let room = screen.with_max_y(screen.max.y - TASKBAR);
    let size = vec2(WIDTH, height.min(room.height() - edge.y));
    let last = room.max - size - edge;
    let place = if center {
        Some(room.min + (last - room.min) / 2.0)
    } else {
        outer.map(|o| o.min.min(last).max(room.min))
    };
    (size, place)
}

/// `latest` with what was changed from `before` to `after`. The OSD's last
/// style goes with its style.
fn with_changes(latest: Settings, before: &Settings, after: &Settings) -> Settings {
    let mut values = latest.values();
    let styled = before.osd_style != after.osd_style;
    for ((value, before), after) in values.iter_mut().zip(before.values()).zip(after.values()) {
        if before != after || (styled && after.0 == "OsdLast") {
            *value = after;
        }
    }
    let get = |name: &str| values.iter().find(|(n, _)| *n == name).map(|(_, v)| v.clone());
    Settings::read(
        |name| match get(name) {
            Some(Value::Number(n)) => Some(n),
            _ => None,
        },
        |name| match get(name) {
            Some(Value::Text(t)) => Some(t),
            _ => None,
        },
    )
}

impl eframe::App for Window<'_> {
    /// Keeps the keys meant for a hotkey from moving the focus or pressing
    /// a button.
    fn raw_input_hook(&mut self, _ctx: &egui::Context, input: &mut egui::RawInput) {
        self.host.told(&input.events);
        if self.form.waiting.is_some() {
            input.events.retain(|e| !matches!(e, egui::Event::Key { .. } | egui::Event::Text(_)));
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if let Some(screen) = Screen::of(&ctx, frame) {
            self.fit(&ctx, screen, ctx.input(|i| i.time));
        }
        self.listen(ctx.input(|i| i.focused));
        let frame = egui::Frame::central_panel(ui.style()).inner_margin(MARGIN);
        egui::CentralPanel::default().frame(frame).show(ui, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| self.form.show(ui));
        });
        let (now, pointer_down) = ctx.input(|i| (i.time, i.pointer.any_down()));
        let changed = self.sync(now, pointer_down);
        self.lend(now);
        if changed || self.form.waiting.is_some() {
            ctx.request_repaint();
        } else {
            let left = READ_EVERY - (now - self.read_at);
            ctx.request_repaint_after_secs(left.clamp(0.01, READ_EVERY) as f32);
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.store();
        self.form.waiting = None;
        self.lend(0.0);
    }
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};

    use super::*;
    use crate::config::{OsdPlace, OsdStyle};

    #[derive(Default)]
    struct Fake {
        settings: Cell<Option<Settings>>,
        start: Cell<bool>,
        saves: Cell<u32>,
        down: RefCell<Vec<u16>>,
        taken: Cell<bool>,
        lent: RefCell<Vec<bool>>,
        missing: Cell<[bool; 5]>,
    }

    impl Host for Fake {
        fn text(&self) -> &'static Text {
            text::for_langid(0x0412)
        }
        fn fonts(&self) -> Vec<PathBuf> {
            vec!["/nowhere/font.ttf".into()]
        }
        fn load(&self) -> Settings {
            self.settings.get().unwrap_or_default()
        }
        fn save(&self, settings: &Settings) {
            self.settings.set(Some(*settings));
            self.saves.set(self.saves.get() + 1);
        }
        fn starts_at_sign_in(&self) -> bool {
            self.start.get()
        }
        fn set_start_at_sign_in(&self, on: bool) {
            self.start.set(on);
        }
        fn key_down(&self, vk: u16) -> bool {
            self.down.borrow().contains(&vk)
        }
        fn hotkey_taken(&self, _: Hotkey) -> bool {
            self.taken.get()
        }
        fn hotkeys_missing(&self) -> [bool; 5] {
            self.missing.get()
        }
        fn lend_hotkeys(&self, on: bool) {
            self.lent.borrow_mut().push(on);
        }
    }

    fn window(host: &Fake) -> Window<'_> {
        Window::new(host, host.text(), 0.0)
    }

    #[test]
    fn a_drag_is_stored_once_at_its_end() {
        let host = Fake::default();
        let mut w = window(&host);
        for step in 3..10 {
            w.form.settings.step = step;
            w.sync(1.0, true);
        }
        assert_eq!(host.saves.get(), 0);
        w.sync(1.0, false);
        w.sync(1.1, false);
        assert_eq!((host.saves.get(), host.load().step), (1, 9));
        w.form.start = true;
        w.sync(1.2, false);
        assert_eq!((host.saves.get(), host.start.get()), (1, true));
    }

    #[test]
    fn changes_by_others_are_taken_over() {
        let host = Fake::default();
        let mut w = window(&host);
        host.settings.set(Some(Settings { step: 5, ..Settings::default() }));
        host.start.set(true);
        w.sync(READ_EVERY, false);
        assert_eq!((w.form.settings.step, w.form.start), (5, true));
        w.form.settings.keep_mute = false;
        w.sync(READ_EVERY + 0.1, false);
        let s = host.load();
        assert_eq!((s.step, s.keep_mute, host.saves.get()), (5, false, 1));
    }

    /// Something else changes the stored settings, the tray menu mostly.
    fn elsewhere(host: &Fake, change: impl FnOnce(&mut Settings)) {
        let mut s = host.load();
        change(&mut s);
        host.settings.set(Some(s));
    }

    #[test]
    fn storing_keeps_what_others_changed_since_the_last_read() {
        let host = Fake::default();
        let mut w = window(&host);
        elsewhere(&host, |s| (s.step, s.keep_mute) = (10, false));
        w.form.settings.osd_size = 150;
        w.sync(0.1, false);
        let expected =
            Settings { step: 10, keep_mute: false, osd_size: 150, ..Settings::default() };
        assert_eq!((host.load(), w.form.settings), (expected, expected));
    }

    #[test]
    fn a_drag_keeps_what_others_changed_during_it() {
        let host = Fake::default();
        let mut w = window(&host);
        w.form.settings.osd_size = 120;
        w.sync(0.1, true);
        elsewhere(&host, |s| (s.step, s.osd_size) = (10, 80));
        w.form.settings.osd_size = 150;
        w.sync(5.0, true);
        assert_eq!(host.load().osd_size, 80);
        w.sync(5.1, false);
        let s = host.load();
        assert_eq!((s.step, s.osd_size, host.saves.get()), (10, 150, 1));
    }

    #[test]
    fn restoring_the_defaults_stores_them_all() {
        let host = Fake::default();
        host.settings.set(Some(Settings { osd_size: 150, ..Settings::default() }));
        let mut w = window(&host);
        elsewhere(&host, |s| s.step = 10);
        w.form.settings = Settings::default();
        w.form.restored = true;
        w.sync(0.1, false);
        assert_eq!((host.load(), w.form.settings), (Settings::default(), Settings::default()));
        assert!(!w.form.restored);
    }

    #[test]
    fn every_setting_is_taken_from_the_side_that_changed_it() {
        let changed = Settings {
            step: 7,
            keep_mute: false,
            max_volume: 60,
            osd_style: OsdStyle::Number,
            osd_last: OsdStyle::Number,
            osd_place: OsdPlace::Center,
            osd_size: 150,
            osd_ms: 1250,
            osd_color: 0xff8000,
            hot_up: Hotkey::parse("Ctrl+Alt+Up"),
            hot_down: Hotkey::parse("Ctrl+Alt+Down"),
            hot_mute: Hotkey::parse("F9"),
            hot_mic_mute: Hotkey::parse("Shift+Win+M"),
            hot_output: Hotkey::parse("Ctrl+]"),
        };
        let default = Settings::default();
        assert_eq!(with_changes(default, &default, &changed), changed);
        assert_eq!(with_changes(changed, &default, &default), changed);
        assert_eq!(with_changes(changed, &changed, &default), default);
    }

    #[test]
    fn the_last_style_goes_with_the_style() {
        let styled = |styles: &[OsdStyle]| {
            let mut s = Settings::default();
            styles.iter().for_each(|&style| s.set_osd_style(style));
            s
        };
        let before = styled(&[OsdStyle::Vertical]);
        let off = styled(&[OsdStyle::Vertical, OsdStyle::Off]);
        // Another style was stored meanwhile.
        let mut got = with_changes(styled(&[OsdStyle::Number]), &before, &off);
        assert_eq!((got.osd_style, got.osd_last), (OsdStyle::Off, OsdStyle::Vertical));
        got.toggle_osd();
        assert_eq!(got.osd_style, OsdStyle::Vertical);
        // Turned off meanwhile, and something else changed here.
        let sized = Settings { osd_size: 150, ..before };
        let got = with_changes(off, &before, &sized);
        assert_eq!(got, Settings { osd_size: 150, ..off });
    }

    #[test]
    fn showing_the_window_changes_nothing() {
        let ctx = egui::Context::default();
        let odd = Settings {
            step: 7,
            max_volume: 63,
            osd_size: 133,
            osd_ms: 1250,
            osd_color: 0x010203,
            ..Settings::default()
        };
        let mut form = Form::new(text::for_langid(LANGID_EN_US), odd, false);
        // Tab goes into each value box and out of it again.
        for _ in 0..60 {
            for pressed in [true, false] {
                let tab = egui::Event::Key {
                    key: egui::Key::Tab,
                    physical_key: None,
                    pressed,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                };
                let input = egui::RawInput { events: vec![tab], ..Default::default() };
                ctx.run_ui(input, |ui| form.show(ui)).textures_delta.clear();
                assert_eq!(form.settings, odd);
            }
        }
    }

    #[test]
    fn a_waiting_field_takes_a_hotkey() {
        let host = Fake::default();
        let mut w = window(&host);
        let ctrl_k = Hotkey::parse("Ctrl+K");
        w.form.waiting = Some(keys::Slot::Mute);
        w.listen(true);
        *host.down.borrow_mut() = vec![0x11, 0x4b];
        w.listen(true);
        assert_eq!((w.form.settings.hot_mute, w.form.waiting), (ctrl_k, None));

        // The same for another function, then one another program holds.
        for (vk, taken, why) in [
            (0x4b, false, keys::Refused::UsedBy(keys::Slot::Mute, ctrl_k.unwrap())),
            (0x4c, true, keys::Refused::Taken),
        ] {
            host.taken.set(taken);
            host.down.borrow_mut().clear();
            w.listen(true);
            w.form.waiting = Some(keys::Slot::Up);
            w.listen(true);
            *host.down.borrow_mut() = vec![0x11, vk];
            w.listen(true);
            assert_eq!(w.form.settings.hot_up, None);
            assert_eq!(w.form.refused, Some(why));
        }

        w.form.waiting = Some(keys::Slot::Up);
        w.listen(false);
        assert_eq!(w.form.waiting, None);
    }

    #[test]
    fn hotkeys_are_lent_while_a_field_waits() {
        let host = Fake::default();
        let mut w = window(&host);
        w.lend(1.0);
        assert!(host.lent.borrow().is_empty());
        w.form.waiting = Some(keys::Slot::Up);
        w.lend(1.0);
        w.lend(1.0 + READ_EVERY / 2.0);
        assert_eq!(*host.lent.borrow(), [true]);
        w.lend(1.0 + READ_EVERY);
        assert_eq!(*host.lent.borrow(), [true, true]);
        w.form.waiting = None;
        w.lend(1.6);
        w.lend(1.7);
        assert_eq!(*host.lent.borrow(), [true, true, false]);
    }

    #[test]
    fn a_hotkey_of_another_program_is_shown() {
        let host = Fake::default();
        let mut w = window(&host);
        assert_eq!(w.form.warning(), None);
        host.missing.set([false, true, false, false, false]);
        assert!(!w.sync(READ_EVERY / 2.0, false));
        assert!(w.sync(READ_EVERY, false));
        assert!(!w.sync(READ_EVERY * 1.5, false));
        assert_eq!(w.form.warning().as_deref(), Some(w.form.text().hotkey_taken));
        // What was just refused comes first.
        let used = Hotkey::parse("F9").unwrap();
        w.form.refused = Some(keys::Refused::UsedBy(keys::Slot::Up, used));
        assert_ne!(w.form.warning().as_deref(), Some(w.form.text().hotkey_taken));
        w.form.refused = None;
        host.missing.set([false; 5]);
        assert!(w.sync(READ_EVERY * 2.0, false));
        assert_eq!(w.form.warning(), None);
    }

    /// A font file with only the tables looked at, starting `at` bytes into
    /// its file.
    fn font_file(at: usize, em: u16, gap: i16) -> Vec<u8> {
        let mut f = vec![0, 1, 0, 0, 0, 2, 0, 0, 0, 0, 0, 0];
        for (tag, offset) in [(b"head", 44), (b"hhea", 64)] {
            f.extend(tag);
            f.extend([0; 4]);
            f.extend(((at + offset) as u32).to_be_bytes());
            f.extend([0; 4]);
        }
        f.extend([0; 18]);
        f.extend(em.to_be_bytes());
        f.extend([0; 8]);
        f.extend(gap.to_be_bytes());
        f
    }

    /// A collection of two fonts, with half and a quarter of a line gap.
    fn collection() -> Vec<u8> {
        let mut f = b"ttcf\0\x01\0\0\0\0\0\x02\0\0\0\x14".to_vec();
        let first = font_file(20, 1000, 500);
        let second = 20 + first.len();
        f.extend((second as u32).to_be_bytes());
        f.extend(first);
        f.extend(font_file(second, 1000, 250));
        f
    }

    #[test]
    fn line_gap_of_a_font_file() {
        assert_eq!(line_gap(&font_file(0, 2048, 1024), 0), Some(0.5));
        assert_eq!(line_gap(&font_file(0, 1000, 0), 0), Some(0.0));
        assert_eq!(line_gap(&font_file(0, 1000, -250), 0), Some(-0.25));
        assert_eq!(line_gap(&font_file(0, 1000, 500), 1), None);
        assert_eq!([0, 1, 2].map(|i| line_gap(&collection(), i)), [Some(0.5), Some(0.25), None]);
    }

    #[test]
    fn each_font_is_moved_by_half_its_own_gap() {
        for (index, shift) in [(0, 0.25), (1, 0.125), (2, 0.0)] {
            let font = centered(collection(), index);
            assert_eq!((font.index, font.tweak.y_offset_factor), (index, shift));
        }
    }

    #[test]
    fn no_line_gap_of_a_broken_font_file() {
        let whole = font_file(0, 2048, 1024);
        for end in 0..whole.len() {
            assert_eq!(line_gap(&whole[..end], 0), None, "{end}");
        }
        let whole = collection();
        for end in 0..whole.len() {
            assert_eq!(line_gap(&whole[..end], 1), None, "{end}");
        }
        assert_eq!(line_gap(&font_file(0, 0, 1024), 0), None);
        assert_eq!(line_gap(b"ttcf\0\x01\0\0\0\0\0\x01\xff\xff\xff\xff", 0), None);
        assert_eq!(line_gap(&[0xff; 64], 0), None);
    }

    #[test]
    fn a_desktop_without_hotkeys_is_told_of() {
        let host = Fake::default();
        let mut w = window(&host);
        w.form.works = false;
        assert_eq!(w.form.warning().as_deref(), Some(w.form.text().no_hotkeys));
        w.sync(READ_EVERY, false);
        assert_eq!(w.form.warning(), None);
    }

    #[test]
    fn english_without_a_font() {
        let (_, t) = fonts(&Fake::default());
        assert_eq!(t.settings, text::for_langid(LANGID_EN_US).settings);
    }

    #[test]
    fn height_fits_a_small_screen() {
        let height = content_height(&egui::FontDefinitions::default(), text::for_langid(0));
        assert!((400.0..640.0).contains(&height), "{height}");
    }

    fn rect(x: f32, y: f32, w: f32, h: f32) -> egui::Rect {
        egui::Rect::from_min_size(egui::pos2(x, y), vec2(w, h))
    }

    #[test]
    fn opens_in_the_middle_of_what_the_taskbar_leaves() {
        let fit = |screen, outer, inner| fitted(602.0, screen, Some(outer), Some(inner), true);
        let (size, place) = fit(rect(0.0, 0.0, 1920.0, 1200.0), rect(700.0, 300.0, 476.0, 641.0), rect(708.0, 331.0, 460.0, 602.0));
        assert_eq!((size, place), (vec2(460.0, 602.0), Some(egui::pos2(722.0, 255.5))));
        // At 200%, whatever size it was opened with.
        for h in [602.0, 560.0] {
            let (size, place) = fit(rect(0.0, 0.0, 960.0, 600.0), rect(250.0, 0.0, 460.0, h + 32.0), rect(250.0, 32.0, 460.0, h));
            assert_eq!((size, place), (vec2(460.0, 520.0), Some(egui::pos2(250.0, 0.0))));
        }
    }

    #[test]
    fn a_new_scale_moves_the_window_only_into_the_screen() {
        let fit = |screen, x, y| {
            fitted(602.0, screen, Some(rect(x, y, 460.0, 634.0)), Some(rect(x, y + 32.0, 460.0, 602.0)), false)
        };
        let large = rect(0.0, 0.0, 1920.0, 1200.0);
        assert_eq!(fit(large, 100.0, 90.0), (vec2(460.0, 602.0), Some(egui::pos2(100.0, 90.0))));
        let small = rect(0.0, 0.0, 960.0, 600.0);
        assert_eq!(fit(small, 336.0, 90.0), (vec2(460.0, 520.0), Some(egui::pos2(336.0, 0.0))));
        assert_eq!(fit(small, 700.0, -5.0), (vec2(460.0, 520.0), Some(egui::pos2(500.0, 0.0))));
        let left = rect(-960.0, 100.0, 960.0, 600.0);
        assert_eq!(fit(left, -1000.0, 90.0), (vec2(460.0, 520.0), Some(egui::pos2(-960.0, 100.0))));
    }
}
