//! The settings window, the same on every OS. It runs in a process of its
//! own, so the resident program never loads the graphics. What differs by
//! OS is behind [`Host`].

mod form;
mod glass;
pub mod keys;
mod look;
mod preview;
mod update;

use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use eframe::egui::{self, vec2};

use crate::config::{Settings, Theme, Value};
use crate::hotkey::{Hotkey, Modifiers};
use crate::icon;
use crate::lang::Lang;
use crate::text;
use form::{Form, Tab};
use keys::{Keys, Press, Refused};
use update::{Ask, Updates};

/// A font in a file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FontFile {
    pub path: PathBuf,
    /// Its place in a collection, 0 in other files.
    pub index: u32,
}

/// What the window needs from the OS.
pub trait Host {
    /// Tells, from any thread, all that others may change of what the
    /// window shows and of [`Host::room`]: it is then drawn only when
    /// something changed. None where only the window's own thread can: it
    /// then draws every [`READ_EVERY`] to look by itself.
    fn state(&self) -> Option<fn() -> String> {
        None
    }
    /// The language to talk in unless the settings name one.
    fn system_language(&self) -> Lang;
    /// Fonts for the language, best first. Not all have to exist.
    fn fonts(&self, lang: Lang) -> Vec<FontFile>;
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
    /// The modifiers held as the wheel turned, with `told` the window's own
    /// word on them. Asked for right after a look at all keys.
    fn modifiers(&self, _told: egui::Modifiers) -> Modifiers {
        keys::modifiers(|vk| self.key_down(vk))
    }
    /// The modifiers now held were used to set the wheel's: letting go of
    /// them is not to open a menu.
    fn wheel_set(&self) {}
    /// Whether another program has the wheel with these keys held.
    fn wheel_taken(&self, _keys: Modifiers) -> bool {
        false
    }
    /// Whether the running program could not take the wheel as another
    /// program has it.
    fn wheel_missing(&self) -> bool {
        false
    }
    /// Whether the volume window is dark when the theme follows the system,
    /// where that is not what windows such as this one go by.
    fn system_osd_dark(&self) -> Option<bool> {
        None
    }
    /// The window has taken on another theme: draws again what of its frame
    /// did not follow. False while the window is not on the screen yet.
    fn themed(&self) -> bool {
        true
    }
    /// Whether programs can have the wheel anywhere on the screen.
    fn wheel_works(&self) -> bool {
        true
    }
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
    /// What no taskbar takes of the monitor that is there, both in pixels.
    /// On X11 winit may tell of a monitor as it was once: what counts there
    /// is `_middle`, that of the window. None when the OS does not tell.
    fn room(&self, _monitor: egui::Rect, _middle: egui::Pos2) -> Option<egui::Rect> {
        None
    }
    /// Whether a mouse button is down, also outside the window, such as to
    /// drag it by its title bar.
    fn button_down(&self) -> bool {
        false
    }
    /// Has the screen show what was done to the window, though the thread
    /// is about to wait.
    fn flush(&self) {}
    /// Has the running program let go of its hotkeys while a field waits
    /// for a key. Said again every [`READ_EVERY`]: it takes them back by
    /// itself once that stops.
    fn lend_hotkeys(&self, on: bool);
    /// Has the running program start anew from its file, which is another
    /// version now. Nothing if none runs.
    fn restart_running(&self);
    /// Opens an address in the browser.
    fn open_page(&self, url: &str);
    /// The window is gone, though its process may go on to put a new version
    /// in place: lets another window open.
    fn closed(&self) {}
}

/// What draws the window: OpenGL, and Direct3D where that fails.
#[cfg(windows)]
const RENDERERS: [eframe::Renderer; 2] = [eframe::Renderer::Glow, eframe::Renderer::Wgpu];
#[cfg(not(windows))]
const RENDERERS: [eframe::Renderer; 1] = [eframe::Renderer::Glow];

const WIDTH: f32 = 480.0;
const TITLE_BAR: f32 = 32.0;
/// The height left to a taskbar at the bottom where the OS does not tell.
const TASKBAR: f32 = 48.0;
/// How often the settings are read again, in seconds: the tray menu may
/// change them too.
const READ_EVERY: f64 = 0.5;
/// How often the keys are looked at while a field waits for them, besides at
/// every key the window is told of: it is not told of all.
const KEYS_EVERY: Duration = Duration::from_millis(50);
/// How long the window's place may take to follow a new scale, in seconds.
const SETTLED_AFTER: f64 = 1.0;
/// How long the window has to stay where it is before it is moved, in
/// seconds: the user may be dragging it.
const STILL_AFTER: f64 = 0.3;

const ICON_SIZE: u32 = 64;
const ICON_RGB: [u8; 3] = [0x00, 0x78, 0xd4];

/// The window's title, by which a second start finds the first window. In
/// the language the window is in.
#[cfg_attr(target_os = "macos", allow(dead_code))]
pub fn title(host: &dyn Host) -> String {
    title_in(Drawn::new(host, language(host, &host.load()), false).shown)
}

fn title_in(lang: Lang) -> String {
    format!("{} - volumemouse-rs", text::of(lang).settings)
}

fn language(host: &dyn Host, settings: &Settings) -> Lang {
    settings.language.unwrap_or_else(|| host.system_language())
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

/// The argument of a settings window that opens in place of the one of the
/// version before.
pub const UPDATED: &str = "--updated";

/// Whether this process is to show such a window.
pub fn is_updated() -> bool {
    std::env::args().any(|arg| arg == UPDATED)
}

/// Shows the window until it is closed. Returns whether that was for the new
/// version's to open, with [`UPDATED`], which is up to the caller.
pub fn run(host: &dyn Host) -> Result<bool, String> {
    let _ = crate::update::locate();
    let drawn = Drawn::new(host, language(host, &host.load()), false);
    let height = drawn.height();
    let updates = RefCell::new(Updates::default());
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
            #[cfg(windows)]
            wgpu_options: direct3d(),
            centered: true,
            ..Default::default()
        };
        let drawn = drawn.clone();
        let updates = &updates;
        result = eframe::run_native(
            &title_in(drawn.shown),
            options,
            Box::new(move |cc| {
                prepare(&cc.egui_ctx, drawn.fonts.clone());
                cc.egui_ctx.set_theme(preference(host.load().theme));
                #[cfg(target_os = "linux")]
                crate::linux::follow_theme(&cc.egui_ctx);
                let mut window = Window::new(host, drawn, height, updates);
                // For Wayland, where winit has no event for a monitor whose
                // size changes. Elsewhere the host tells, and macOS would
                // have the thread wait for this one.
                let monitor = cfg!(target_os = "linux").then(|| window.monitor.clone());
                window.news = host.state().map(|state| watch(state, monitor, &cc.egui_ctx));
                if is_updated() {
                    window.form.tab = form::Tab::Updates;
                }
                Ok(Box::new(window))
            }),
        )
        .map_err(|e| e.to_string());
        if result.is_ok() {
            break;
        }
    }
    host.closed();
    let mut updates = updates.borrow_mut();
    updates.finish(host);
    result.map(|()| updates.reopens)
}

/// Direct3D with the shader compiler that is part of Windows. wgpu would
/// first look everywhere for another one, which is not shipped.
#[cfg(windows)]
fn direct3d() -> eframe::egui_wgpu::WgpuConfiguration {
    let mut options = eframe::egui_wgpu::WgpuConfiguration::default();
    if let eframe::egui_wgpu::WgpuSetup::CreateNew(setup) = &mut options.wgpu_setup {
        setup.instance_descriptor.backend_options.dx12.shader_compiler = wgpu::Dx12Compiler::Fxc;
    }
    options
}

/// Tells of the monitor the window is on, in pixels, once there is a window.
type Monitor = Arc<OnceLock<Box<dyn Fn() -> Option<egui::Rect> + Send + Sync>>>;

/// Has the window drawn when `state` or `monitor` tells something else, for
/// as long as the flag it then sets is kept.
fn watch(
    state: fn() -> String,
    monitor: Option<Monitor>,
    ctx: &egui::Context,
) -> Arc<AtomicBool> {
    let news = Arc::new(AtomicBool::new(false));
    let (flag, ctx, program) = (Arc::downgrade(&news), ctx.clone(), crate::update::Mark::now());
    std::thread::spawn(move || {
        let mut last = None;
        while let Some(news) = flag.upgrade() {
            let on = monitor.as_ref().and_then(|monitor| monitor.get()?());
            let now = Some((state(), program.is_old(), on));
            if last != now {
                last = now;
                news.store(true, Relaxed);
                ctx.request_repaint();
            }
            drop(news);
            std::thread::sleep(Duration::from_secs_f64(READ_EVERY));
        }
    });
    news
}

/// What a language is drawn with.
#[derive(Clone)]
struct Drawn {
    /// The language asked for.
    lang: Lang,
    /// Whether the names of the other languages were asked for too.
    names: bool,
    fonts: egui::FontDefinitions,
    /// The language to show: English when no font has the letters of `lang`.
    shown: Lang,
    /// Languages found to have no font for their names.
    no_font: Vec<Lang>,
}

impl Drawn {
    /// egui's fonts with the OS's own font for `lang` first and, for
    /// `names`, those that have the letters still missing last.
    fn new(host: &dyn Host, lang: Lang, names: bool) -> Self {
        let fonts = egui::FontDefinitions::default();
        let mut drawn = Self { lang, names, fonts, shown: lang, no_font: Vec::new() };
        if !drawn.add(host, lang, 0) && lang.needs_font() {
            drawn.shown = Lang::En;
            drawn.no_font.push(lang);
            drawn.add(host, Lang::En, 0);
        }
        // Simplified Chinese fonts mostly have the other two's letters.
        for other in [Lang::Ko, Lang::ZhCn, Lang::Ja, Lang::ZhTw] {
            let wanted = names && other != lang && !has(&drawn.fonts, other);
            if wanted && !drawn.add(host, other, usize::MAX) {
                drawn.no_font.push(other);
            }
        }
        drawn
    }

    /// Puts the first font there is for a language at a place among the
    /// others. False without one that has its letters.
    fn add(&mut self, host: &dyn Host, lang: Lang, place: usize) -> bool {
        let found = host.fonts(lang).into_iter().find_map(|file| {
            let data = Arc::new(centered(std::fs::read(&file.path).ok()?, file.index)?);
            let mut alone = egui::FontDefinitions::empty();
            insert(&mut alone, lang, data.clone(), 0);
            has(&alone, lang).then_some(data)
        });
        let any = found.is_some();
        if let Some(data) = found {
            insert(&mut self.fonts, lang, data, place);
        }
        any
    }

    fn height(&self) -> f32 {
        content_height(&self.fonts, self.shown)
    }
}

fn insert(fonts: &mut egui::FontDefinitions, lang: Lang, data: Arc<egui::FontData>, place: usize) {
    let name = format!("system-{}", lang.code());
    fonts.font_data.insert(name.clone(), data);
    for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
        let family = fonts.families.entry(family).or_default();
        family.insert(place.min(family.len()), name.clone());
    }
}

/// Whether the fonts have the letters of a language, going by its name.
fn has(fonts: &egui::FontDefinitions, lang: Lang) -> bool {
    let mut fonts = egui::epaint::text::Fonts::new(Default::default(), fonts.clone());
    fonts.has_glyphs(&egui::FontId::proportional(14.0), lang.native_name())
}

/// Font `index` of a file, drawn in the middle of its lines: egui puts all
/// of the space between lines below the text. None unless it is
/// [`readable`].
fn centered(file: Vec<u8>, index: u32) -> Option<egui::FontData> {
    let y_offset_factor = line_gap(&file, index)? / 2.0;
    let tweak = egui::FontTweak { y_offset_factor, ..Default::default() };
    Some(egui::FontData { index, ..egui::FontData::from_owned(file) }.tweak(tweak))
}

/// Whether the file has a font `index` and is whole. egui panics at a font
/// it cannot read, which ends the program.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub fn readable(file: &[u8], index: u32) -> bool {
    line_gap(file, index).is_some()
}

/// The space font `index` of a file asks for between lines, in parts of its
/// size. Only a collection has fonts past 0. None for what egui cannot read
/// and for a file cut short.
fn line_gap(file: &[u8], index: u32) -> Option<f32> {
    let u16_at = |at: usize| Some(u16::from_be_bytes(*file.get(at..)?.first_chunk()?));
    let u32_at = |at: usize| Some(u32::from_be_bytes(*file.get(at..)?.first_chunk()?) as usize);
    let font = if file.starts_with(b"ttcf") {
        let count = u32_at(8)?;
        file.get(12..12 + 4 * count)?;
        // Later minor versions list their fonts elsewhere.
        if u16_at(6)? != 0 || index as usize >= count {
            return None;
        }
        u32_at(12 + 4 * index as usize)?
    } else if index == 0 {
        0
    } else {
        return None;
    };
    if !matches!(file.get(font..font + 4)?, b"\0\x01\0\0" | b"OTTO" | b"true") {
        return None;
    }
    let (mut head, mut hhea) = (None, None);
    for at in (0..usize::from(u16_at(font + 4)?)).map(|i| font + 12 + 16 * i) {
        let (start, length) = (u32_at(at + 8)?, u32_at(at + 12)?);
        file.get(start..start + length)?;
        match &file[at..at + 4] {
            b"head" => head = Some(start),
            b"hhea" => hhea = Some(start),
            _ => {}
        }
    }
    let em = u16_at(head? + 18)?;
    let gap = u16_at(hhea? + 8)?.cast_signed();
    (em > 0).then(|| f32::from(gap) / f32::from(em))
}

fn prepare(ctx: &egui::Context, fonts: egui::FontDefinitions) {
    ctx.set_fonts(fonts);
    look::style(ctx);
}

/// With that of the system, egui goes by what the OS tells and, where it
/// tells nothing, by what `follow_theme` found out.
fn preference(theme: Theme) -> egui::ThemePreference {
    match theme {
        Theme::System => egui::ThemePreference::System,
        Theme::Light => egui::ThemePreference::Light,
        Theme::Dark => egui::ThemePreference::Dark,
    }
}

/// The height the window needs for each tab, laid out without one.
fn content_height(fonts: &egui::FontDefinitions, lang: Lang) -> f32 {
    let mut form = Form::new(text::of(lang), Settings::default(), false);
    let heights = Tab::ALL.map(|tab| {
        form.tab = tab;
        height_of(&mut form, fonts)
    });
    heights.into_iter().fold(0.0, f32::max)
}

/// The height the window needs for what `form` shows.
fn height_of(form: &mut Form, fonts: &egui::FontDefinitions) -> f32 {
    let ctx = egui::Context::default();
    prepare(&ctx, fonts.clone());
    let mut height = 0.0;
    let input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(WIDTH, 4000.0))),
        ..Default::default()
    };
    let mut output = ctx.run_ui(input, |ui| height = form.show(ui));
    output.textures_delta.clear();
    height.ceil()
}

struct Window<'a> {
    host: &'a dyn Host,
    form: Form,
    drawn: Drawn,
    /// The settings and the sign-in start as last stored or read.
    stored: (Settings, bool),
    read_at: f64,
    /// Set when others changed something, where a thread looks for that.
    news: Option<Arc<AtomicBool>>,
    keys: Keys,
    /// The modifiers told with a turn of the wheel not looked at yet.
    turned: Option<egui::Modifiers>,
    /// When the running program was last told to let go of its hotkeys.
    lent_at: Option<f64>,
    /// The height of everything in the window.
    height: f32,
    /// The screen the window was last fitted to, and since when, infinity
    /// for a window yet to be let go.
    fitted: Option<(Screen, f64)>,
    /// The size inside the window's frame, as last seen.
    size: Option<egui::Vec2>,
    /// Where the window is, and since when.
    place: Option<(egui::Pos2, f64)>,
    updates: &'a RefCell<Updates>,
    /// Whether the window is yet to look for a new version by itself.
    unasked: bool,
    /// The theme the window was last drawn in, and the frame it was new in
    /// until the window's own frame has followed.
    theme: Option<(egui::ThemePreference, egui::Theme)>,
    theme_new: Option<u64>,
    /// Takes the window off the screen.
    hide: Option<Box<dyn Fn()>>,
    monitor: Monitor,
}

impl<'a> Window<'a> {
    fn new(
        host: &'a dyn Host,
        drawn: Drawn,
        height: f32,
        updates: &'a RefCell<Updates>,
    ) -> Self {
        let stored = (host.load(), host.starts_at_sign_in());
        let mut form = Form::new(text::of(drawn.shown), stored.0, stored.1);
        form.no_font.clone_from(&drawn.no_font);
        form.wheel_works = host.wheel_works();
        form.system_osd_dark = host.system_osd_dark();
        Self {
            host,
            form,
            drawn,
            stored,
            read_at: 0.0,
            news: None,
            keys: Keys::default(),
            turned: None,
            lent_at: None,
            height,
            fitted: None,
            size: None,
            place: None,
            updates,
            unasked: true,
            theme: None,
            theme_new: None,
            hide: None,
            monitor: Monitor::default(),
        }
    }

    /// The window itself gets the theme only after the frame drawn in it.
    fn follow_theme(&mut self, ctx: &egui::Context) {
        let theme = Some((ctx.options(|o| o.theme_preference), ctx.theme()));
        let frame = ctx.cumulative_frame_nr();
        if self.theme != theme {
            self.theme = theme;
            self.theme_new = Some(frame);
        } else if self.theme_new.is_some_and(|new| new < frame) && self.host.themed() {
            self.theme_new = None;
        }
        if self.theme_new.is_some() {
            ctx.request_repaint();
        }
    }

    /// Moves the window, opened in the middle of the screen, to the middle
    /// of what a taskbar leaves of it. Later, once that has another size or
    /// scale, only as far as it takes to lie within, and not while the user
    /// drags the window.
    fn fit(&mut self, ctx: &egui::Context, screen: Screen, now: f64) {
        let (outer, inner) = ctx.input(|i| (i.viewport().outer_rect, i.viewport().inner_rect));
        let moving = self.moving(outer.map(|o| o.min), now);
        self.sized(inner.map(|i| i.size()));
        let Some(first) = self.to_fit(screen, now, moving) else {
            return;
        };
        ctx.request_repaint_after_secs(0.1);
        if !first && moving {
            return;
        }
        let (size, place) = fitted(self.height, screen.area(), outer, inner, first);
        if first || inner.is_none_or(|i| (i.size() - size).abs().max_elem() > 1.0) {
            ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(size));
            // A window of the wrong size may count as on the wrong screen.
            if !first {
                return;
            }
        }
        if let (Some(outer), Some(place)) = (outer, place)
            && (outer.min - place).length() > 1.0
        {
            ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(place));
        }
    }

    /// Whether the window, now at `place`, moves or may be about to.
    fn moving(&mut self, place: Option<egui::Pos2>, now: f64) -> bool {
        if self.place.map(|(p, _)| p) != place {
            self.place = place.map(|p| (p, now));
        }
        self.host.button_down() || self.place.is_some_and(|(_, since)| now - since < STILL_AFTER)
    }

    /// Has the window fitted again once its size changes. Windows and winit
    /// may leave it several times as large when it is dragged to a screen
    /// with another scale.
    fn sized(&mut self, size: Option<egui::Vec2>) {
        if self.size != size {
            self.size = size;
            self.fitted = self.fitted.map(|(screen, _)| (screen, f64::INFINITY));
        }
    }

    /// Whether the window is to be fitted to `screen`, and if so, whether
    /// for the first time. What it was fitted to stays while it moves.
    fn to_fit(&mut self, screen: Screen, now: f64, moving: bool) -> Option<bool> {
        match self.fitted {
            None => {
                self.fitted = Some((screen, now));
                Some(true)
            }
            Some((last, _)) if !last.same_size(&screen) => {
                if !moving {
                    self.fitted = Some((screen, now));
                }
                Some(false)
            }
            Some((_, since)) if now - since > SETTLED_AFTER => None,
            Some((_, since)) => {
                // Not from now while it is held: it may not be drawn then.
                let since = if moving { f64::INFINITY } else { since.min(now) };
                self.fitted = Some((screen, since));
                Some(false)
            }
        }
    }

    /// Takes on the language chosen, and draws the names of all of them
    /// once their list is open.
    fn speak(&mut self, ctx: &egui::Context, now: f64) {
        let lang = language(self.host, &self.form.settings);
        let changed = lang != self.drawn.lang;
        let names = self.form.listed || (self.drawn.names && !changed);
        if !changed && names == self.drawn.names {
            return;
        }
        self.drawn = Drawn::new(self.host, lang, names);
        self.form.text = text::of(self.drawn.shown);
        self.form.no_font.clone_from(&self.drawn.no_font);
        ctx.set_fonts(self.drawn.fonts.clone());
        if changed {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title_in(self.drawn.shown)));
            // The next frame fits the window to the new height.
            self.height = self.drawn.height();
            self.fitted = self.fitted.map(|(screen, _)| (screen, now));
        }
        ctx.request_repaint();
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
        } else if self.take_news() || now - self.read_at >= self.read_every() {
            let before = self.known();
            self.stored = (self.host.load(), self.host.starts_at_sign_in());
            (self.form.settings, self.form.start) = self.stored;
            self.form.missing = self.host.hotkeys_missing();
            self.form.wheel_missing = self.host.wheel_missing();
            self.form.works = self.host.hotkeys_work();
            self.form.there = self.host.hotkeys_there();
            self.form.system_osd_dark = self.host.system_osd_dark();
            self.read_at = now;
            before != self.known()
        } else {
            false
        }
    }

    fn take_news(&self) -> bool {
        self.news.as_ref().is_some_and(|news| news.swap(false, Relaxed))
    }

    fn read_every(&self) -> f64 {
        if self.news.is_some() { f64::INFINITY } else { READ_EVERY }
    }

    /// What [`Window::sync`] reads again, to tell whether any of it changed.
    fn known(&self) -> impl PartialEq + use<'a> {
        let form = &self.form;
        let hotkeys = (form.missing, form.wheel_missing, form.works, form.there.clone());
        (self.stored, hotkeys, form.system_osd_dark)
    }

    /// How long until [`Window::sync`] has something to do, in seconds:
    /// infinite if that is told of. A change held back waits for the mouse
    /// button, which draws by itself.
    fn next_look(&self, now: f64) -> f64 {
        if (self.form.settings, self.form.start) != self.stored || self.form.restored {
            return READ_EVERY;
        }
        // Told of while a change was being stored, which came first.
        if self.news.as_ref().is_some_and(|news| news.load(Relaxed)) {
            return 0.01;
        }
        (self.read_every() - (now - self.read_at)).max(0.01)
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
        if !self.form.waits() {
            if self.lent_at.take().is_some() {
                self.host.lend_hotkeys(false);
            }
        } else if self.lent_at.is_none_or(|at| now - at >= READ_EVERY) {
            self.host.lend_hotkeys(true);
            self.lent_at = Some(now);
        }
    }

    /// Does what is asked for about updates, and once after opening looks
    /// for one, unless that is turned off.
    fn follow_updates(&mut self, ctx: &egui::Context) {
        if std::mem::take(&mut self.unasked) && self.stored.0.update_check {
            self.form.asked.get_or_insert(Ask::Check);
        }
        let mut updates = self.updates.borrow_mut();
        if let Some(ask) = self.form.asked.take() {
            updates.take(ask, self.host, ctx);
        }
        updates.hear(self.host);
        if self.form.update != updates.state {
            self.form.update = updates.state.clone();
            ctx.request_repaint();
        }
        if !updates.reopens && updates.is_old() {
            updates.reopens = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    /// Takes the hotkey pressed for the waiting field, if any, or the keys
    /// the wheel turned with.
    fn listen(&mut self, focused: bool) {
        let turned = self.turned.take();
        if !self.form.waits() {
            self.keys = Keys::default();
            return;
        }
        if !focused {
            self.form.stop_waiting();
            return;
        }
        match (self.keys.pressed(|vk| self.host.key_down(vk)), self.form.waiting) {
            (Some(Press::Cancel), _) => self.form.stop_waiting(),
            (Some(Press::Hotkey(hotkey)), Some(slot)) => {
                self.form.waiting = None;
                let taken = |h| self.host.hotkey_taken(h);
                self.form.refused = slot.put(&mut self.form.settings, hotkey, taken).err();
            }
            (_, None) => {
                let held = turned.map(|told| self.host.modifiers(told));
                if let Some(keys) = held.filter(Modifiers::any) {
                    self.take_wheel(keys);
                }
            }
            _ => {}
        }
    }

    fn take_wheel(&mut self, keys: Modifiers) {
        self.form.wheel_waits = false;
        self.host.wheel_set();
        // The running program may hold its own itself.
        if self.form.settings.hot_wheel != Some(keys) && self.host.wheel_taken(keys) {
            self.form.refused = Some(Refused::Taken);
        } else {
            self.form.settings.hot_wheel = Some(keys);
        }
    }
}

/// What a taskbar leaves of a monitor in pixels, and how many of them make
/// a point.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Screen {
    pixels: egui::Rect,
    scale: f32,
}

impl Screen {
    fn of(host: &dyn Host, ctx: &egui::Context, monitor: &Monitor) -> Option<Self> {
        let monitor = monitor.get()?()?;
        let scale = ctx.pixels_per_point();
        let above = || monitor.with_max_y(monitor.max.y - TASKBAR * scale);
        let outer = ctx.input(|i| i.viewport().outer_rect);
        let middle = outer.map_or(monitor.center(), |outer| outer.center() * scale);
        Some(Self { pixels: host.room(monitor, middle).unwrap_or_else(above), scale })
    }

    /// Whether a window that fits one fits the other, wherever that is.
    fn same_size(&self, other: &Self) -> bool {
        self.scale == other.scale && self.pixels.size() == other.pixels.size()
    }

    fn area(&self) -> egui::Rect {
        self.pixels / self.scale
    }
}

/// The size inside the window's frame, and where its corner goes, for the
/// window to show as much of `height` as fits in `room`.
fn fitted(
    height: f32,
    room: egui::Rect,
    outer: Option<egui::Rect>,
    inner: Option<egui::Rect>,
    center: bool,
) -> (egui::Vec2, Option<egui::Pos2>) {
    let edge = outer.zip(inner).map_or(egui::Vec2::ZERO, |(o, i)| o.size() - i.size());
    let edge = edge.max(vec2(0.0, TITLE_BAR));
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
    /// a button, and the wheel meant for one from scrolling.
    fn raw_input_hook(&mut self, _ctx: &egui::Context, input: &mut egui::RawInput) {
        self.host.told(&input.events);
        if self.form.waits() {
            input.events.retain(|e| !matches!(e, egui::Event::Key { .. } | egui::Event::Text(_)));
        }
        if self.form.wheel_waits {
            input.events.retain(|e| {
                if let egui::Event::MouseWheel { delta, modifiers, .. } = e
                    && *delta != egui::Vec2::ZERO
                {
                    self.turned = Some(*modifiers);
                }
                !matches!(e, egui::Event::MouseWheel { .. })
            });
        }
    }

    /// Also while the window is minimized or covered.
    fn logic(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        if self.hide.is_none() {
            let window = frame.winit_window().cloned();
            if let Some(window) = window.as_ref().map(Arc::downgrade) {
                let _ = self.monitor.set(Box::new(move || {
                    let window = window.upgrade()?;
                    let on = window.current_monitor()?;
                    let (at, size) = (on.position(), on.size());
                    let min = egui::pos2(at.x as f32, at.y as f32);
                    let size = vec2(size.width as f32, size.height as f32);
                    Some(egui::Rect::from_min_size(min, size))
                }));
            }
            self.hide = window.map(|w| Box::new(move || w.set_visible(false)) as Box<dyn Fn()>);
        }
        self.follow_updates(ctx);
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if let Some(screen) = Screen::of(self.host, &ctx, &self.monitor) {
            self.fit(&ctx, screen, ctx.input(|i| i.time));
        }
        self.listen(ctx.input(|i| i.focused));
        egui::CentralPanel::default().frame(egui::Frame::NONE).show(ui, |ui| self.form.show(ui));
        let (now, pointer_down) = ctx.input(|i| (i.time, i.pointer.any_down()));
        let changed = self.sync(now, pointer_down);
        self.speak(&ctx, now);
        self.lend(now);
        let theme = preference(self.form.settings.theme);
        if ctx.options(|o| o.theme_preference) != theme {
            ctx.set_theme(theme);
            ctx.request_repaint();
        }
        self.follow_theme(&ctx);
        if changed || self.form.asked.is_some() {
            ctx.request_repaint();
        } else if self.form.waits() {
            ctx.request_repaint_after(KEYS_EVERY);
        } else {
            let next = self.next_look(now);
            if next.is_finite() {
                ctx.request_repaint_after_secs(next as f32);
            }
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.store();
        self.form.stop_waiting();
        self.lend(0.0);
        // Quit from the menu, macOS ends the process after this.
        if cfg!(target_os = "macos") {
            self.hide.iter().for_each(|hide| hide());
            self.host.flush();
            self.host.closed();
            self.updates.borrow_mut().finish(self.host);
        }
    }
}

/// Font files that cannot be used, and last one that can, in a folder of
/// their own to be removed.
#[cfg(test)]
pub fn font_files(test: &str) -> (PathBuf, Vec<FontFile>) {
    let folder = std::env::temp_dir().join(format!("volumemouse-rs-{test}-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let whole = egui::FontDefinitions::default().font_data["Ubuntu-Light"].bytes().to_vec();
    let file = |name: &str, bytes: &[u8], index| {
        let path = folder.join(name);
        std::fs::write(&path, bytes).unwrap();
        FontFile { path, index }
    };
    let files = vec![
        file("empty.ttf", b"", 0),
        file("text.ttf", b"This is no font, though long enough to be one.", 0),
        file("header.ttf", &whole[..100], 0),
        file("half.ttf", &whole[..whole.len() / 2], 0),
        file("end.ttf", &whole[..whole.len() - 4], 0),
        file("whole.ttf", &whole, 1),
        file("whole.ttf", &whole, 0),
    ];
    (folder, files)
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::update::State;
    use super::*;
    use crate::config::{OsdPlace, OsdStyle};

    #[derive(Default)]
    struct Fake {
        osd_dark: Cell<Option<bool>>,
        settings: Cell<Option<Settings>>,
        start: Cell<bool>,
        saves: Cell<u32>,
        down: RefCell<Vec<u16>>,
        taken: Cell<bool>,
        lent: RefCell<Vec<bool>>,
        missing: Cell<[bool; 5]>,
        wheel_missing: Cell<bool>,
        held: Cell<bool>,
        fonts: Vec<FontFile>,
        restarts: Cell<u32>,
        pages: RefCell<Vec<String>>,
        updates: RefCell<Updates>,
    }

    impl Host for Fake {
        fn system_language(&self) -> Lang {
            Lang::Ko
        }
        fn fonts(&self, _: Lang) -> Vec<FontFile> {
            let nowhere = FontFile { path: "/nowhere/font.ttf".into(), index: 0 };
            std::iter::once(nowhere).chain(self.fonts.clone()).collect()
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
        fn wheel_taken(&self, _: Modifiers) -> bool {
            self.taken.get()
        }
        fn wheel_missing(&self) -> bool {
            self.wheel_missing.get()
        }
        fn system_osd_dark(&self) -> Option<bool> {
            self.osd_dark.get()
        }
        fn button_down(&self) -> bool {
            self.held.get()
        }
        fn lend_hotkeys(&self, on: bool) {
            self.lent.borrow_mut().push(on);
        }
        fn restart_running(&self) {
            self.restarts.set(self.restarts.get() + 1);
        }
        fn open_page(&self, url: &str) {
            self.pages.borrow_mut().push(url.to_string());
        }
    }

    fn window(host: &Fake) -> Window<'_> {
        Window::new(host, Drawn::new(host, host.system_language(), false), 0.0, &host.updates)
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
    fn a_change_held_back_is_not_drawn_all_the_time() {
        let host = Fake::default();
        let mut w = window(&host);
        assert!((w.next_look(0.2) - (READ_EVERY - 0.2)).abs() < 1e-9);
        w.form.settings.step = 9;
        w.sync(5.0, true);
        assert_eq!(w.next_look(5.0), READ_EVERY);
        // Stored with the button up, and then read again at once.
        w.sync(5.1, false);
        assert_eq!(w.next_look(5.1), 0.01);
        w.sync(5.11, false);
        assert_eq!(w.next_look(5.11), READ_EVERY);
    }

    #[test]
    fn with_a_thread_that_looks_the_window_rests() {
        let host = Fake::default();
        let mut w = window(&host);
        let news = Arc::new(AtomicBool::new(false));
        w.news = Some(news.clone());
        elsewhere(&host, |s| s.step = 5);
        assert!(!w.sync(READ_EVERY * 2.0, false));
        assert_eq!(w.next_look(0.0), f64::INFINITY);
        news.store(true, Relaxed);
        assert!(w.sync(READ_EVERY * 2.0, false));
        assert_eq!((w.form.settings.step, news.load(Relaxed)), (5, false));
    }

    #[test]
    fn a_window_that_is_told_is_not_drawn_for_nothing() {
        let host = Fake::default();
        let mut w = window(&host);
        let news = Arc::new(AtomicBool::new(false));
        w.news = Some(news.clone());
        assert!(!w.sync(1000.0, false));
        assert_eq!(w.next_look(1000.0), f64::INFINITY);
        // Told of something in the frame that stores a change of its own.
        elsewhere(&host, |s| s.step = 5);
        news.store(true, Relaxed);
        w.form.settings.keep_mute = false;
        w.sync(1000.1, false);
        assert_eq!(w.next_look(1000.1), 0.01);
        w.sync(1000.11, false);
        assert_eq!((w.form.settings.step, w.form.settings.keep_mute), (5, false));
        assert_eq!(w.next_look(1000.11), f64::INFINITY);
    }

    #[test]
    fn a_change_is_told_of_once() {
        static STEP: AtomicBool = AtomicBool::new(false);
        let monitor = Monitor::default();
        let state = || STEP.load(Relaxed).to_string();
        let news = watch(state, Some(monitor.clone()), &egui::Context::default());
        let wait = || (0..100).any(|_| {
            std::thread::sleep(Duration::from_millis(50));
            news.swap(false, Relaxed)
        });
        // The first look counts as one: the window has not asked yet.
        assert!(wait());
        std::thread::sleep(Duration::from_secs_f64(READ_EVERY * 2.0));
        assert!(!news.load(Relaxed));
        STEP.store(true, Relaxed);
        assert!(wait());
        assert!(monitor.set(Box::new(|| Some(egui::Rect::EVERYTHING))).is_ok());
        assert!(wait());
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
            osd_back: Some(0x1e293b),
            osd_opacity: 45,
            theme: Theme::Dark,
            hot_up: Hotkey::parse("Ctrl+Alt+Up"),
            hot_down: Hotkey::parse("Ctrl+Alt+Down"),
            hot_mute: Hotkey::parse("F9"),
            hot_mic_mute: Hotkey::parse("Shift+Win+M"),
            hot_output: Hotkey::parse("Shift+Left"),
            hot_wheel: Modifiers::parse("Ctrl+Alt"),
            language: Some(Lang::ZhTw),
            update_check: false,
            update_hours: 168,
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
            osd_back: Some(0x030201),
            osd_opacity: 33,
            ..Settings::default()
        };
        let mut form = Form::new(text::of(Lang::En), odd, false);
        // Tab goes into each value box and out of it again.
        for i in 0..Tab::ALL.len() * 40 {
            form.tab = Tab::ALL[i / 40];
            for pressed in [true, false] {
                let tab = egui::Event::Key {
                    key: egui::Key::Tab,
                    physical_key: None,
                    pressed,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                };
                let input = egui::RawInput { events: vec![tab], ..Default::default() };
                ctx.run_ui(input, |ui| _ = form.show(ui)).textures_delta.clear();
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
    fn a_waiting_field_takes_the_wheel_with_keys_held() {
        let host = Fake::default();
        let mut w = window(&host);
        let turn = |w: &mut Window, down: &[u16]| {
            *host.down.borrow_mut() = down.to_vec();
            w.turned = Some(egui::Modifiers::NONE);
            w.listen(true);
            (w.form.settings.hot_wheel, w.form.wheel_waits)
        };
        let [ctrl_alt, shift] = ["Ctrl+Alt", "Shift"].map(Modifiers::parse);
        // Not while no field waits, nor without a key.
        assert_eq!(turn(&mut w, &[0x11, 0x12]), (None, false));
        w.form.wheel_waits = true;
        assert_eq!(turn(&mut w, &[]), (None, true));
        assert_eq!(turn(&mut w, &[0x11, 0x12]), (ctrl_alt, false));
        // A key alone is none for the wheel, and Escape gives up.
        w.form.wheel_waits = true;
        host.down.borrow_mut().clear();
        w.listen(true);
        *host.down.borrow_mut() = vec![0x26];
        w.listen(true);
        assert!(w.form.wheel_waits);
        host.down.borrow_mut().push(0x1b);
        w.listen(true);
        assert_eq!((w.form.settings.hot_wheel, w.form.wheel_waits), (ctrl_alt, false));
        // Of another program, but for the keys the running one has.
        host.taken.set(true);
        w.form.wheel_waits = true;
        assert_eq!(turn(&mut w, &[0x11, 0x12]), (ctrl_alt, false));
        assert_eq!(w.form.refused, None);
        w.form.wheel_waits = true;
        assert_eq!(turn(&mut w, &[0x10]), (ctrl_alt, false));
        assert_eq!(w.form.refused, Some(Refused::Taken));
        host.taken.set(false);
        w.form.wheel_waits = true;
        assert_eq!(turn(&mut w, &[0x10]), (shift, false));
        // The hotkeys are other settings.
        assert_eq!((w.form.settings.hot_up, w.form.settings.hot_down), (None, None));
        w.form.wheel_waits = true;
        w.listen(false);
        assert!(!w.form.wheel_waits);
    }

    #[test]
    fn a_key_alone_is_told_of() {
        let host = Fake::default();
        let mut w = window(&host);
        let t = w.form.text;
        for (hotkey, note) in [
            ("F9", None),
            ("Ctrl+Up", None),
            ("Up", Some(t.key_alone)),
            ("Shift+A", Some(t.key_alone)),
        ] {
            w.form.settings.hot_mic_mute = Hotkey::parse(hotkey);
            assert_eq!(w.form.note(), note, "{hotkey}");
        }
        w.form.wheel_works = false;
        assert_eq!(w.form.note(), Some(t.key_alone));
        w.form.settings.hot_mic_mute = None;
        assert_eq!(w.form.note(), Some(t.no_hot_wheel));
        // The wheel of another program.
        host.wheel_missing.set(true);
        assert!(w.sync(READ_EVERY, false));
        assert_eq!(w.form.warning().as_deref(), Some(t.hotkey_taken));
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
        w.form.wheel_waits = true;
        w.lend(1.8);
        assert_eq!(*host.lent.borrow(), [true, true, false, true]);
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
        assert_eq!(w.form.warning().as_deref(), Some(w.form.text.hotkey_taken));
        // What was just refused comes first.
        let used = Hotkey::parse("F9").unwrap();
        w.form.refused = Some(keys::Refused::UsedBy(keys::Slot::Up, used));
        assert_ne!(w.form.warning().as_deref(), Some(w.form.text.hotkey_taken));
        w.form.refused = None;
        host.missing.set([false; 5]);
        assert!(w.sync(READ_EVERY * 2.0, false));
        assert_eq!(w.form.warning(), None);
    }

    #[test]
    fn a_change_of_the_volume_windows_theme_is_shown() {
        let host = Fake::default();
        host.osd_dark.set(Some(true));
        let mut w = window(&host);
        assert_eq!(w.form.system_osd_dark, Some(true));
        assert!(!w.sync(READ_EVERY, false));
        host.osd_dark.set(Some(false));
        assert!(w.sync(READ_EVERY * 2.0, false));
        assert_eq!(w.form.system_osd_dark, Some(false));
    }

    /// A font file with only the tables looked at, starting `at` bytes into
    /// its file.
    fn font_file(at: usize, em: u16, gap: i16) -> Vec<u8> {
        let mut f = vec![0, 1, 0, 0, 0, 2, 0, 0, 0, 0, 0, 0];
        for (tag, offset, length) in [(b"head", 44, 20_u32), (b"hhea", 64, 10)] {
            f.extend(tag);
            f.extend([0; 4]);
            f.extend(((at + offset) as u32).to_be_bytes());
            f.extend(length.to_be_bytes());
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
        for (index, shift) in [(0, 0.25), (1, 0.125)] {
            let font = centered(collection(), index).unwrap();
            assert_eq!((font.index, font.tweak.y_offset_factor), (index, shift));
        }
        assert_eq!(centered(collection(), 2), None);
    }

    #[test]
    fn a_broken_font_file_is_passed_over() {
        let (folder, files) = font_files("window");
        let first = |fonts: &[FontFile]| {
            let host = Fake { fonts: fonts.to_vec(), ..Default::default() };
            let fonts = Drawn::new(&host, Lang::De, false).fonts;
            let data = fonts.font_data.get("system-de").map(|data| (data.bytes().len(), data.index));
            (fonts.families[&egui::FontFamily::Proportional][0] == "system-de", data)
        };
        let whole = std::fs::metadata(&files.last().unwrap().path).unwrap().len() as usize;
        let used = (first(&files), first(&files[..files.len() - 1]));
        std::fs::remove_dir_all(folder).unwrap();
        assert_eq!(used, ((true, Some((whole, 0))), (false, None)));
    }

    #[test]
    fn what_egui_cannot_read_is_told() {
        let font = font_file(0, 1000, 500);
        assert!(readable(&font, 0));
        assert!(!readable(&font, 1));
        assert!(!readable(&[&b"wOFF"[..], &font[4..]].concat(), 0));
        assert_eq!([0, 1, 2].map(|i| readable(&collection(), i)), [true, true, false]);
        let mut later = collection();
        later[7] = 1;
        assert!(!readable(&later, 0));
        // More fonts listed than the file has room for.
        let mut long = collection();
        long[10] = 1;
        assert!(!readable(&long, 0));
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
        assert_eq!(w.form.warning().as_deref(), Some(w.form.text.no_hotkeys));
        w.sync(READ_EVERY, false);
        assert_eq!(w.form.warning(), None);
    }

    #[test]
    fn english_without_a_font() {
        let shown = |lang| {
            let drawn = Drawn::new(&Fake::default(), lang, false);
            (drawn.shown, drawn.no_font)
        };
        assert_eq!(shown(Lang::Ko), (Lang::En, vec![Lang::Ko]));
        // egui's own fonts have its letters.
        assert_eq!(shown(Lang::De), (Lang::De, vec![]));
        let names = Drawn::new(&Fake::default(), Lang::Fr, true);
        assert_eq!(names.no_font, [Lang::Ko, Lang::ZhCn, Lang::Ja, Lang::ZhTw]);
    }

    /// About how much wider than egui's own font DejaVu Sans is, the widest
    /// of the systems'.
    const WIDEST: f32 = 1.15;

    #[test]
    fn every_language_fits() {
        let ctx = egui::Context::default();
        prepare(&ctx, egui::FontDefinitions::default());
        ctx.run_ui(egui::RawInput::default(), |_| {}).textures_delta.clear();
        let width = |text: &str| {
            // East Asian letters are as wide as they are high.
            let wide = text.chars().filter(|&c| c >= '\u{1100}').count() as f32;
            let rest: String = text.chars().filter(|&c| c < '\u{1100}').collect();
            let font = egui::FontId::proportional(14.0);
            let galley = ctx.fonts_mut(|f| f.layout_no_wrap(rest, font, egui::Color32::WHITE));
            wide * 14.0 + galley.size().x * WIDEST
        };
        // Inside a card.
        let row = WIDTH - 2.0 * form::MARGIN - 2.0 * 16.0;
        let beside = |field: f32| row - field - 12.0;
        let padding = 2.0 * 11.0;
        let mut long = Vec::new();
        for lang in Lang::ALL {
            let t = text::of(lang);
            let choices = [
                t.system_language, t.style_off, t.style_horizontal, t.style_vertical,
                t.style_number, t.place_taskbar, t.place_bottom, t.place_top, t.place_center,
                t.every_hour, t.every_6_hours, t.every_12_hours, t.every_day, t.every_week,
            ];
            let states = [
                t.checking, t.check_failed, t.up_to_date, t.update_found, t.updating, t.updated,
                t.update_failed,
            ];
            let pill = |text: &str| width(text) + 2.0 * glass::PAD;
            let themes = [t.theme_system, t.theme_light, t.theme_dark].map(pill).iter().sum::<f32>();
            let tabs = Tab::ALL.map(|tab| width(tab.name(t)) + 2.0 * glass::LEAST_PAD).iter().sum::<f32>();
            if tabs > WIDTH - 2.0 * form::MARGIN - 8.0 {
                long.push(format!("{lang:?} tabs: {tabs}"));
            }
            let back = width(t.osd_back_theme) + 30.0 + 8.0 + look::swatches_width(4);
            let update_to = t.update_to("0.10.10");
            let sliders = [t.step, t.max_volume, t.osd_size, t.osd_time, t.osd_opacity];
            let lists = [t.language, t.osd_style, t.osd_place, t.update_every];
            let hotkeys = keys::Slot::ALL.map(|slot| slot.name(t));
            // In the volume window, where letters are larger and bold.
            let unmutable = t.pair(t.microphone, t.cannot_mute);
            let message = width(&unmutable) * 15.0 / 14.0;
            if message > 240.0 - 2.0 * 14.0 {
                long.push(format!("{lang:?} {unmutable}: {message}"));
            }
            for (texts, room) in [
                (&sliders[..], beside(look::SLIDER_WIDTH)),
                (&lists[..], beside(look::FIELD_WIDTH)),
                (&hotkeys[..], beside(form::KEYS_WIDTH)),
                (&[t.hot_wheel][..], beside(form::KEYS_WIDTH)),
                (&[t.key_alone, t.no_hot_wheel][..], row),
                (&[t.keep_mute, t.start, t.update_check][..], beside(glass::SWITCH.x)),
                (&[t.theme][..], beside(themes + 6.0)),
                (&[t.osd_color][..], beside(look::swatches_width(7))),
                (&[t.osd_back][..], beside(back)),
                // With the arrow.
                (&choices[..], look::FIELD_WIDTH - padding - 8.0 - 14.0),
                (&[t.press_key, t.turn_wheel, t.no_hotkey][..], look::FIELD_WIDTH - 2.0 * glass::PAD),
                (&[t.defaults, t.check_now, update_to.as_str()][..], row - 2.0 * glass::PAD),
                (&states[..], row - 16.0),
                (&[t.open_downloads][..], row),
            ] {
                let wide = texts.iter().filter(|text| width(text) > room);
                long.extend(wide.map(|text| format!("{lang:?} {text}: {} > {room}", width(text))));
            }
        }
        assert!(long.is_empty(), "{long:#?}");
    }

    #[test]
    fn a_language_is_shown_at_once() {
        let host = Fake::default();
        let mut w = window(&host);
        let ctx = egui::Context::default();
        let mut choose = |lang| {
            w.form.settings.language = lang;
            w.sync(0.1, false);
            w.speak(&ctx, 0.0);
            (w.form.text.exit, w.form.no_font.clone())
        };
        assert_eq!(choose(Some(Lang::De)), ("Beenden", vec![]));
        assert_eq!(host.load().language, Some(Lang::De));
        assert_eq!(choose(Some(Lang::Ja)), (text::of(Lang::En).exit, vec![Lang::Ja]));
        assert_eq!(choose(Some(Lang::Es)), ("Salir", vec![]));
        assert_eq!(choose(None), (text::of(Lang::En).exit, vec![Lang::Ko]));
        // The window is in English without a font for Korean.
        assert_eq!(title(&host), "Settings - volumemouse-rs");
    }

    #[test]
    fn height_fits_a_scaled_screen() {
        let height = content_height(&egui::FontDefinitions::default(), Lang::En);
        // As a window: a Full HD screen at 125%, less the taskbar.
        assert!((400.0..864.0 - TASKBAR - TITLE_BAR).contains(&height), "{height}");
    }

    #[test]
    fn whatever_is_said_fits_in_the_window() {
        let fonts = egui::FontDefinitions::default();
        let long = crate::update::Error::Get("https://host/".into(), "a long reason ".repeat(20));
        let release = crate::update::release("99.0.0");
        for lang in Lang::ALL {
            let room = content_height(&fonts, lang);
            let mut form = Form::new(text::of(lang), Settings::default(), false);
            form.tab = Tab::Updates;
            for state in [
                State::UpToDate,
                State::Found(release.clone()),
                State::CheckFailed(long.clone()),
                State::Failed(release.clone(), long.clone()),
            ] {
                form.update = state;
                let height = height_of(&mut form, &fonts);
                assert!(height <= room, "{lang:?} {:?}: {height} > {room}", form.update);
            }
            form.tab = Tab::Hotkeys;
            form.works = false;
            let height = height_of(&mut form, &fonts);
            assert!(height <= room, "{lang:?} hotkeys: {height} > {room}");
        }
    }

    #[test]
    fn a_new_version_is_told_of_on_its_tab() {
        let release = crate::update::release("99.0.0");
        for (state, checks, told) in [
            (State::Found(release.clone()), true, true),
            (State::Found(release), false, false),
            (State::UpToDate, true, false),
        ] {
            let ctx = egui::Context::default();
            ctx.enable_accesskit();
            let t = text::of(Lang::En);
            let settings = Settings { update_check: checks, ..Settings::default() };
            let mut form = Form::new(t, settings, false);
            form.update = state;
            let mut output = ctx.run_ui(egui::RawInput::default(), |ui| _ = form.show(ui));
            output.textures_delta.clear();
            let nodes = output.platform_output.accesskit_update.unwrap().nodes;
            for tab in Tab::ALL {
                let node = nodes.iter().find(|(_, n)| {
                    n.role() == egui::accesskit::Role::Tab && n.label() == Some(tab.name(t))
                });
                let says = node.unwrap().1.description();
                assert_eq!(says, (told && tab == Tab::Updates).then_some(t.update_found), "{tab:?}");
            }
        }
    }

    #[test]
    fn the_theme_chosen_is_drawn() {
        for (theme, fallback, dark) in [
            (Theme::System, egui::Theme::Dark, true),
            (Theme::System, egui::Theme::Light, false),
            (Theme::Light, egui::Theme::Dark, false),
            (Theme::Dark, egui::Theme::Light, true),
        ] {
            let ctx = egui::Context::default();
            ctx.set_theme(preference(theme));
            // As follow_theme does, also later.
            ctx.options_mut(|o| o.fallback_theme = fallback);
            assert_eq!(ctx.theme() == egui::Theme::Dark, dark, "{theme:?} {fallback:?}");
        }
    }

    #[test]
    fn the_running_program_starts_anew_once_updated() {
        let host = Fake::default();
        host.settings.set(Some(Settings { update_check: false, ..Settings::default() }));
        let mut w = window(&host);
        let ctx = egui::Context::default();
        w.follow_updates(&ctx);
        assert_eq!(w.form.update, State::Unknown);
        assert!(!host.updates.borrow().reopens);
        host.updates.borrow().tell(State::Installed);
        w.follow_updates(&ctx);
        w.follow_updates(&ctx);
        assert_eq!((w.form.update.clone(), host.restarts.get()), (State::Installed, 1));
        assert!(host.updates.borrow().reopens);
        w.form.asked = Some(Ask::OpenPage);
        w.follow_updates(&ctx);
        assert_eq!(*host.pages.borrow(), [crate::update::RELEASES_PAGE]);
    }

    #[test]
    fn an_update_goes_on_after_the_window_is_closed() {
        let release = crate::update::release("99.0.0");
        let failed = State::Failed(release, crate::update::Error::Busy);
        // What was going on at the end, what came of it and the restarts.
        for (state, done, restarts) in [
            (State::Installing, Some(State::Installed), 1),
            (State::Installing, Some(failed), 0),
            (State::Checking, None, 0),
            (State::Installed, None, 0),
        ] {
            let host = Fake::default();
            let mut updates = host.updates.borrow_mut();
            updates.state = state;
            done.into_iter().for_each(|done| updates.tell(done));
            updates.finish(&host);
            assert_eq!(host.restarts.get(), restarts, "{:?}", updates.state);
            assert!(!updates.reopens);
        }
    }

    fn rect(x: f32, y: f32, w: f32, h: f32) -> egui::Rect {
        egui::Rect::from_min_size(egui::pos2(x, y), vec2(w, h))
    }

    fn above_taskbar(screen: egui::Rect) -> egui::Rect {
        screen.with_max_y(screen.max.y - TASKBAR)
    }

    #[test]
    fn a_taskbar_at_the_top_does_not_cover_the_title() {
        let room = rect(0.0, 48.0, 960.0, 552.0);
        let (outer, inner) = (rect(300.0, 0.0, 480.0, 634.0), rect(300.0, 32.0, 480.0, 602.0));
        for center in [true, false] {
            let (size, place) = fitted(602.0, room, Some(outer), Some(inner), center);
            assert_eq!((size.y, place.unwrap().y), (520.0, 48.0));
        }
    }

    #[test]
    fn a_window_is_fitted_once_it_is_let_go() {
        let host = Fake::default();
        let mut w = window(&host);
        let screen = |x, h, scale| Screen { pixels: rect(x, 0.0, 1920.0, h), scale };
        let one = screen(0.0, 1032.0, 1.0);
        assert_eq!(w.to_fit(one, 0.0, true), Some(true));
        assert_eq!(w.to_fit(one, SETTLED_AFTER, false), Some(false));
        assert_eq!(w.to_fit(one, 1.1, false), None);
        // Dragged to another of that size, then to one of another scale.
        assert_eq!(w.to_fit(screen(1920.0, 1032.0, 1.0), 5.0, true), None);
        let two = screen(3840.0, 984.0, 2.0);
        for now in [6.0, 9.0] {
            assert_eq!(w.to_fit(two, now, true), Some(false));
            assert_eq!(w.fitted, Some((one, 0.0)));
        }
        assert_eq!(w.to_fit(two, 9.5, false), Some(false));
        assert_eq!(w.fitted, Some((two, 9.5)));
        // The time starts anew once it is let go.
        assert_eq!(w.to_fit(two, 10.4, true), Some(false));
        assert_eq!(w.to_fit(two, 13.0, false), Some(false));
        assert_eq!(w.to_fit(two, 13.9, false), Some(false));
        assert_eq!(w.to_fit(two, 14.1, false), None);
        // And back before it was let go: nothing to do.
        assert_eq!(w.to_fit(one, 15.0, true), Some(false));
        assert_eq!(w.to_fit(two, 15.5, false), None);
        // Unless that made it larger, however long it was held.
        w.sized(Some(vec2(1418.0, 1726.0)));
        assert_eq!(w.to_fit(two, 20.0, true), Some(false));
        assert_eq!(w.to_fit(two, 22.0, false), Some(false));
        w.sized(Some(vec2(460.0, 602.0)));
        assert_eq!(w.to_fit(two, 22.1, false), Some(false));
        assert_eq!(w.to_fit(two, 23.2, false), None);
    }

    #[test]
    fn a_window_moves_until_it_stays() {
        let host = Fake::default();
        let mut w = window(&host);
        let at = |x| Some(egui::pos2(x, 10.0));
        assert!(w.moving(at(1.0), 1.0));
        assert!(w.moving(at(2.0), 1.4));
        assert!(w.moving(at(2.0), 1.6));
        assert!(!w.moving(at(2.0), 1.8));
        // Held, but not moved.
        host.held.set(true);
        assert!(w.moving(at(2.0), 9.0));
        host.held.set(false);
        assert!(!w.moving(None, 9.1));
    }

    #[test]
    fn opens_in_the_middle_of_what_the_taskbar_leaves() {
        let fit = |screen, outer, inner| fitted(602.0, above_taskbar(screen), Some(outer), Some(inner), true);
        let (size, place) = fit(rect(0.0, 0.0, 1920.0, 1200.0), rect(700.0, 300.0, 496.0, 641.0), rect(708.0, 331.0, 480.0, 602.0));
        assert_eq!((size, place), (vec2(480.0, 602.0), Some(egui::pos2(712.0, 255.5))));
        // At 200%, whatever size it was opened with.
        for h in [602.0, 560.0] {
            let (size, place) = fit(rect(0.0, 0.0, 960.0, 600.0), rect(240.0, 0.0, 480.0, h + 32.0), rect(240.0, 32.0, 480.0, h));
            assert_eq!((size, place), (vec2(480.0, 520.0), Some(egui::pos2(240.0, 0.0))));
        }
    }

    #[test]
    fn a_new_scale_moves_the_window_only_into_the_screen() {
        let fit = |screen, x, y| {
            fitted(602.0, above_taskbar(screen), Some(rect(x, y, 480.0, 634.0)), Some(rect(x, y + 32.0, 480.0, 602.0)), false)
        };
        let large = rect(0.0, 0.0, 1920.0, 1200.0);
        assert_eq!(fit(large, 100.0, 90.0), (vec2(480.0, 602.0), Some(egui::pos2(100.0, 90.0))));
        let small = rect(0.0, 0.0, 960.0, 600.0);
        assert_eq!(fit(small, 336.0, 90.0), (vec2(480.0, 520.0), Some(egui::pos2(336.0, 0.0))));
        assert_eq!(fit(small, 700.0, -5.0), (vec2(480.0, 520.0), Some(egui::pos2(480.0, 0.0))));
        let left = rect(-960.0, 100.0, 960.0, 600.0);
        assert_eq!(fit(left, -1000.0, 90.0), (vec2(480.0, 520.0), Some(egui::pos2(-960.0, 100.0))));
    }
}
