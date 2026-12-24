//! The resident program: the wheel, the menu's choices, the hotkeys and
//! what comes from the settings window.

use std::collections::VecDeque;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};

use x11rb::protocol::Event as X11Event;

use super::audio::{Audio, Level};
use super::draw::Painter;
use super::hotkeys::Hotkeys;
use super::logic::{self, Backlog, HotkeyState};
use super::notice::{Button, Notice};
use super::osd::Osd;
use super::panel::{Panels, WHEEL_DOWN, WHEEL_UP};
use super::settings::{self, Request};
use super::tray::{Choice, Offer, Tray, View};
use super::x11::{self, X11};
use super::{Event, OsdEvent, fonts, language, portal, text, theme, wayland};
use crate::config::Settings;
use crate::lang::Lang;
use crate::osd_layout::{Content, Rect};
use crate::ui::FontFile;
use crate::ui::keys::Slot;
use crate::update::{self, Release, Watch};
use crate::wheel::{Accum, NOTCH};

/// How long after the sound server went away it is tried again.
const RETRY: Duration = Duration::from_secs(5);
/// How long after a change at the sound server the menu's devices are read:
/// a turn of the wheel makes many.
const SETTLE: Duration = Duration::from_millis(300);

/// How long a program that takes the place of another waits for its end.
const REPLACED: Duration = Duration::from_secs(10);

struct App {
    events: Sender<Event>,
    updates: Watch,
    /// The new version found, whether it is being installed, and whether the
    /// last try to failed.
    found: Option<Release>,
    installing: bool,
    failed: bool,
    accum: Accum,
    audio: Audio,
    settings: Settings,
    /// The language whose fonts the volume window has.
    lang: Lang,
    desktop: Desktop,
    tray: Option<Tray>,
    /// When to read what the menu shows, or to look for a sound server.
    look_at: Option<Instant>,
    backlog: Backlog,
    /// Whether the event being handled waited while the program was busy.
    old: bool,
    /// Whether the program goes on.
    runs: bool,
}

/// What the session lets the program do.
enum Desktop {
    X11(Box<Session>),
    /// Without what the compositor or the desktop lacks. The wheel is told
    /// of by the tray alone.
    Wayland { osd: Option<wayland::Osd>, hotkeys: Portal },
}

/// The desktop portal, which gives the hotkeys on Wayland.
enum Portal {
    /// It may take seconds to start.
    Starting,
    Missing,
    Ready(portal::Hotkeys),
}

struct Session {
    x: X11,
    panels: Panels,
    osd: Osd,
    hotkeys: Hotkeys,
}

fn show_error(e: impl std::fmt::Display) {
    eprintln!("volumemouse-rs: {e}");
}

pub fn run() {
    settings::exe();
    // One copy per user; a second start just leaves. Locked until the
    // process ends.
    let replaces = logic::replaces(std::env::args());
    let patience = if replaces.is_some() { REPLACED } else { Duration::ZERO };
    settings::take_over(replaces.unwrap_or_default());
    let Some(_lock) = settings::first_within("", patience) else {
        return;
    };
    let settings = settings::load();
    let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
    if logic::is_gnome_shell(&desktop) {
        let message = text(&settings).use_extension;
        show_error(message);
        Notice { title: "volumemouse-rs".into(), body: message.into(), button: None }.show_now();
        return;
    }
    update::clean_old();
    let (events, received) = channel();
    let lang = language(&settings);
    let desktop = match Desktop::new(&events, &fonts::files(lang)) {
        Ok(desktop) => desktop,
        Err(e) => {
            show_error(format!("cannot use the X server: {e}"));
            return;
        }
    };
    let mut audio = Audio::new(events.clone());
    let (starts, outputs) = (settings::starts_at_sign_in(), audio.outputs());
    let view = View { settings, starts, outputs, offer: Offer::None, failed: false };
    settings::listen(events.clone());
    theme::watch({
        let events = events.clone();
        move |dark| {
            let _ = events.send(Event::Dark(dark));
        }
    });
    let updates = Watch::start(settings::Updates, {
        let events = events.clone();
        move |event| {
            let _ = events.send(Event::Update(event));
        }
    });
    let tray = Tray::new(view, events.clone()).inspect_err(|e| show_error(e)).ok();
    let mut app = App {
        events,
        updates,
        found: None,
        installing: false,
        failed: false,
        accum: Accum::default(),
        audio,
        settings,
        lang,
        desktop,
        tray,
        look_at: None,
        backlog: Backlog::default(),
        old: false,
        runs: true,
    };
    app.follow();
    app.run(&received);
    if let Some(tray) = app.tray.take() {
        tray.remove();
    }
}

impl Desktop {
    fn new(events: &Sender<Event>, fonts: &[FontFile]) -> x11::Result<Self> {
        if !settings::is_wayland() {
            return Ok(Self::X11(Box::new(Session::new(events, fonts)?)));
        }
        let osd = wayland::Osd::new(events.clone(), fonts.to_vec());
        let events = events.clone();
        std::thread::spawn(move || {
            let hotkeys = portal::Hotkeys::new(events.clone());
            let _ = events.send(Event::Portal(hotkeys));
        });
        Ok(Self::Wayland { osd, hotkeys: Portal::Starting })
    }

    fn deadline(&self) -> Option<Instant> {
        match self {
            Self::X11(s) => {
                [s.osd.deadline(), s.panels.deadline(), s.hotkeys.deadline()].into_iter().flatten().min()
            }
            Self::Wayland { .. } => None,
        }
    }

    /// Does what it is time for.
    fn due(&mut self, settings: &Settings, now: Instant) {
        if let Self::X11(s) = self {
            s.osd.due(&s.x, now);
            s.panels.due(&s.x, now);
            s.hotkeys.due(&s.x, settings, now);
        }
    }

    /// Whether the wheel at the cursor comes from the panel itself.
    fn has_wheel(&self) -> bool {
        match self {
            Self::X11(s) => s.x.cursor().is_ok_and(|cursor| s.panels.at(&s.x, cursor).is_some()),
            Self::Wayland { .. } => false,
        }
    }

    /// Shows `content` next to the panel nearest to the cursor.
    fn show(&mut self, settings: &Settings, content: Content) {
        match self {
            Self::X11(s) => {
                let cursor = s.x.cursor().unwrap_or_default();
                let bar = s.panels.nearest(&s.x, cursor);
                s.osd.show(&s.x, settings, bar, cursor, content);
            }
            Self::Wayland { osd, .. } => {
                if let Some(osd) = osd {
                    osd.show(settings, content);
                }
            }
        }
    }

    /// Changes what the volume window shows, if it is up.
    fn update(&mut self, content: Content) {
        match self {
            Self::X11(s) => s.osd.update(&s.x, content),
            Self::Wayland { osd: Some(osd), .. } => osd.update(content),
            Self::Wayland { .. } => {}
        }
    }

    /// Has the volume window drawn with other fonts.
    fn use_fonts(&mut self, fonts: Vec<FontFile>) {
        match self {
            Self::X11(s) => s.osd.use_fonts(&fonts),
            Self::Wayland { osd: Some(osd), .. } => osd.use_fonts(fonts),
            Self::Wayland { .. } => {}
        }
    }

    /// Has the volume window drawn for a dark or a light desktop.
    fn set_dark(&mut self, dark: bool) {
        match self {
            Self::X11(s) => s.osd.set_dark(&s.x, dark),
            Self::Wayland { osd: Some(osd), .. } => osd.set_dark(dark),
            Self::Wayland { .. } => {}
        }
    }

    /// Takes on changed settings.
    fn follow(&mut self, settings: &Settings) {
        match self {
            Self::X11(s) => {
                s.osd.follow(&s.x, settings);
                s.hotkeys.follow(&s.x, settings);
            }
            Self::Wayland { osd, hotkeys } => {
                if let Some(osd) = osd {
                    osd.follow(settings);
                }
                if let Portal::Ready(hotkeys) = hotkeys {
                    hotkeys.follow(settings);
                }
            }
        }
    }

    /// Has the hotkeys do nothing, or work again.
    fn lend(&mut self, on: bool, settings: &Settings) {
        match self {
            Self::X11(s) => s.hotkeys.lend(on, &s.x, settings),
            Self::Wayland { hotkeys: Portal::Ready(hotkeys), .. } => hotkeys.lend(on),
            Self::Wayland { .. } => {}
        }
    }

    fn hotkeys(&self) -> HotkeyState {
        match self {
            Self::X11(s) => HotkeyState {
                taken: s.hotkeys.taken(),
                wheel_taken: s.hotkeys.wheel_taken(),
                ..HotkeyState::default()
            },
            Self::Wayland { hotkeys: Portal::Ready(hotkeys), .. } => {
                let (works, taken, there) = (hotkeys.works(), hotkeys.taken(), hotkeys.bound());
                HotkeyState { works, taken, there, ..HotkeyState::default() }
            }
            Self::Wayland { hotkeys: Portal::Starting, .. } => HotkeyState::default(),
            Self::Wayland { hotkeys: Portal::Missing, .. } => {
                HotkeyState { works: false, ..HotkeyState::default() }
            }
        }
    }
}

impl Session {
    fn new(events: &Sender<Event>, fonts: &[FontFile]) -> x11::Result<Self> {
        let x = X11::connect()?;
        x.watch_root()?;
        let osd = Osd::new(&x, Painter::new(fonts))?;
        let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
        let mut panels = Panels::new(logic::draws_panels(&desktop));
        panels.look(&x);
        // One may just be starting.
        panels.changed(Instant::now());
        x.listen(events.clone());
        Ok(Self { x, panels, osd, hotkeys: Hotkeys::default() })
    }
}

impl App {
    fn run(&mut self, received: &Receiver<Event>) {
        let mut waiting = VecDeque::new();
        while self.runs {
            waiting.extend(received.try_iter());
            let event = match (waiting.pop_front(), self.deadline()) {
                (Some(event), _) => Some(event),
                (None, None) => received.recv().ok(),
                (None, Some(at)) => {
                    match received.recv_timeout(at.saturating_duration_since(Instant::now())) {
                        Ok(event) => Some(event),
                        Err(RecvTimeoutError::Timeout) => None,
                        Err(RecvTimeoutError::Disconnected) => return,
                    }
                }
            };
            let begun = Instant::now();
            if let Some(event) = event {
                self.old = self.backlog.next_is_old();
                if !waiting.front().is_some_and(|next| replaces(next, &event)) {
                    self.handle(event);
                }
            }
            self.due(Instant::now());
            waiting.extend(received.try_iter());
            self.backlog.handled(begun.elapsed(), waiting.len());
        }
    }

    fn deadline(&self) -> Option<Instant> {
        self.desktop.deadline().into_iter().chain(self.look_at).min()
    }

    /// Does what it is time for.
    fn due(&mut self, now: Instant) {
        self.desktop.due(&self.settings, now);
        if self.look_at.take_if(|at| *at <= now).is_some() {
            if !self.audio.connect() {
                self.look_at = Some(now + RETRY);
            }
            self.audio.heard();
            self.refresh_menu();
        }
    }

    fn handle(&mut self, event: Event) {
        match event {
            Event::X11(event) => self.x11(event),
            Event::Quit => self.runs = false,
            Event::Dark(dark) => self.desktop.set_dark(dark),
            Event::Audio => {
                self.audio.heard();
                self.look_at.get_or_insert(Instant::now() + SETTLE);
            }
            Event::TrayWheel(units) => {
                // Such a turn comes from the X server as well.
                if !self.desktop.has_wheel() {
                    self.wheel(units, None);
                }
            }
            Event::TrayMiddle => self.run_slot(Slot::Mute),
            Event::Menu(choice) => self.choose(choice),
            Event::Osd(event) => self.osd(event),
            Event::Hotkey(slot) => self.run_slot(slot),
            // The settings window asks by itself.
            Event::HotkeysChanged => {}
            Event::Portal(ready) => {
                if let Desktop::Wayland { hotkeys, .. } = &mut self.desktop {
                    *hotkeys = ready.map_or(Portal::Missing, Portal::Ready);
                    self.follow();
                }
            }
            Event::Update(event) => self.updated(event),
            Event::Asked(request, answer) => {
                let _ = answer.send(self.answer(request));
                if request == Request::Restart {
                    self.restart();
                }
            }
        }
    }

    fn x11(&mut self, event: X11Event) {
        let Desktop::X11(s) = &mut self.desktop else {
            return;
        };
        if let Some(event) = s.osd.handle(&s.x, &event) {
            self.osd(event);
            return;
        }
        match event {
            X11Event::ButtonPress(e) => {
                if let Some(units) = s.hotkeys.turned(&s.x, &e) {
                    self.turned_with_keys(units);
                    return;
                }
                let units = match e.detail {
                    WHEEL_UP => NOTCH,
                    WHEEL_DOWN => -NOTCH,
                    _ => return,
                };
                let cursor = (e.root_x.into(), e.root_y.into());
                if let Some(bar) = s.panels.rect(&s.x, e.event, cursor) {
                    self.wheel(units, Some((bar, cursor)));
                }
            }
            X11Event::KeyPress(e) => {
                if let Some(slot) = s.hotkeys.pressed(e.detail, e.state, e.time) {
                    self.run_slot(slot);
                }
            }
            X11Event::KeyRelease(e) => s.hotkeys.released(e.detail, e.time),
            X11Event::MappingNotify(_) => {
                if s.x.read_keymap().is_ok() {
                    s.hotkeys.moved(&s.x, &self.settings);
                }
            }
            X11Event::PropertyNotify(e) if e.atom == s.x.atoms._NET_CLIENT_LIST => {
                s.panels.changed(Instant::now());
            }
            X11Event::MapNotify(_) | X11Event::DestroyNotify(_) => s.panels.changed(Instant::now()),
            _ => {}
        }
    }

    /// The whole notches of a turned wheel, none of one turned while the
    /// program was busy.
    fn notches(&mut self, units: i32) -> i32 {
        if self.old {
            self.accum.reset();
            return 0;
        }
        self.accum.feed(units)
    }

    /// The wheel turned over the panel at a place, or over the tray icon.
    fn wheel(&mut self, units: i32, at: Option<(Rect, (i32, i32))>) {
        let notches = self.notches(units);
        if notches == 0 {
            return;
        }
        let Some(level) = self.audio.wheel(notches, at.is_some(), &self.settings) else {
            return;
        };
        match (&mut self.desktop, at) {
            (Desktop::X11(s), Some((bar, cursor))) => {
                s.osd.show(&s.x, &self.settings, Some(bar), cursor, content(level));
            }
            (desktop, _) => desktop.show(&self.settings, content(level)),
        }
    }

    /// The wheel turned anywhere with the keys set for it held.
    fn turned_with_keys(&mut self, units: i32) {
        let notches = self.notches(units);
        if notches != 0
            && let Some(level) = self.audio.step(notches, &self.settings)
        {
            self.show(content(level));
        }
    }

    /// A click, drag or turn of the wheel on the volume window.
    fn osd(&mut self, event: OsdEvent) {
        let level = match event {
            OsdEvent::Set(percent) => self.audio.set(percent, &self.settings),
            OsdEvent::ToggleMute => self.audio.toggle_mute(),
            OsdEvent::Wheel(units) => match self.notches(units) {
                0 => return,
                notches => self.audio.step(notches, &self.settings),
            },
        };
        if let Some(level) = level {
            self.desktop.update(content(level));
        }
    }

    /// Does what a hotkey asks for.
    fn run_slot(&mut self, slot: Slot) {
        let level = match slot {
            // Repeats of a key held down.
            Slot::Up | Slot::Down if self.old => return,
            Slot::Up => self.audio.step(1, &self.settings),
            Slot::Down => self.audio.step(-1, &self.settings),
            Slot::Mute => self.audio.toggle_mute(),
            Slot::MicMute => {
                if let Some(level) = self.audio.toggle_microphone() {
                    let t = text(&self.settings);
                    self.message(if level.muted {
                        t.pair(t.microphone, t.hot_mute)
                    } else {
                        t.pair(t.microphone, format_args!("{}%", level.percent))
                    });
                }
                return;
            }
            Slot::Output => {
                if let Some(next) = self.audio.outputs().next() {
                    self.switch(&next.id, next.name.clone());
                }
                return;
            }
        };
        if let Some(level) = level {
            self.show(content(level));
        }
    }

    /// Makes an output device the default one and shows its name if that
    /// worked.
    fn switch(&mut self, id: &str, name: String) {
        if self.audio.use_output(id) {
            self.message(name);
        }
    }

    fn message(&mut self, text: String) {
        self.show(Content::Message(text));
    }

    fn show(&mut self, content: Content) {
        self.desktop.show(&self.settings, content);
    }

    fn choose(&mut self, choice: Choice) {
        match choice {
            Choice::OpenPage => settings::open_page(env!("CARGO_PKG_REPOSITORY")),
            Choice::OpenDownloads => settings::open_page(update::RELEASES_PAGE),
            Choice::Update => {
                if let Some(release) = self.found.clone().filter(|_| !self.installing) {
                    (self.installing, self.failed) = (true, false);
                    self.updates.install(release);
                    self.refresh_menu();
                }
            }
            Choice::OpenSettings => settings::start_window(),
            Choice::Step(step) => self.update(|s| s.step = step),
            Choice::Output(id) => {
                let outputs = self.audio.outputs();
                if let Some(output) = outputs.list.into_iter().find(|o| o.id == id) {
                    self.switch(&output.id, output.name);
                }
            }
            Choice::ToggleOsd => self.update(Settings::toggle_osd),
            Choice::ToggleKeepMute => self.update(|s| s.keep_mute = !s.keep_mute),
            Choice::ToggleStart => {
                settings::set_start_at_sign_in(!settings::starts_at_sign_in());
                self.refresh_menu();
            }
            Choice::Exit => self.runs = false,
        }
    }

    fn updated(&mut self, event: update::Event) {
        match event {
            update::Event::Found { release, tell } => {
                let t = text(&self.settings);
                if tell {
                    let label = t.update_to(&release.version);
                    // The body speaks of a click.
                    let without = format!("volumemouse-rs {}", release.version);
                    let button = Button { label, choice: Choice::Update, without };
                    self.tell(t.update_found, t.update_ready.into(), button);
                }
                self.found = Some(release);
                self.failed = false;
                self.refresh_menu();
            }
            update::Event::Installed(_) => self.restart(),
            update::Event::Failed(e) => self.update_failed(e.to_string()),
        }
    }

    /// The new version stays in the menu, to be tried again, and the page to
    /// download it from gets there: the message may never be seen.
    fn update_failed(&mut self, why: String) {
        (self.installing, self.failed) = (false, true);
        let t = text(&self.settings);
        let without = format!("{why}\n{}", update::RELEASES_PAGE);
        let button = Button { label: t.open_downloads.into(), choice: Choice::OpenDownloads, without };
        self.tell(t.update_failed, why, button);
        self.refresh_menu();
    }

    fn tell(&self, title: &str, body: String, button: Button) {
        Notice { title: title.into(), body, button: Some(button) }.show(self.events.clone());
    }

    /// Goes on as the version installed.
    fn restart(&mut self) {
        let e = settings::restart();
        self.update_failed(e.to_string());
    }

    /// Changes the settings as they are stored now, not as last read here.
    fn update(&mut self, change: impl FnOnce(&mut Settings)) {
        self.settings = settings::load();
        change(&mut self.settings);
        settings::save(&self.settings);
        self.follow();
        self.refresh_menu();
    }

    /// Has everything take on changed settings.
    fn follow(&mut self) {
        let lang = language(&self.settings);
        if lang != self.lang {
            self.lang = lang;
            self.desktop.use_fonts(fonts::files(lang));
        }
        self.desktop.follow(&self.settings);
        self.updates.settings_changed();
    }

    fn answer(&mut self, request: Request) -> String {
        match request {
            Request::Reload => {
                self.settings = settings::load();
                self.follow();
                self.refresh_menu();
                String::new()
            }
            Request::Lend(on) => {
                self.desktop.lend(on, &self.settings);
                String::new()
            }
            Request::Hotkeys => self.desktop.hotkeys().print(),
            // Done by the caller, after this answer.
            Request::Restart => String::new(),
        }
    }

    fn refresh_menu(&mut self) {
        if let Some(tray) = &self.tray {
            let (starts, outputs) = (settings::starts_at_sign_in(), self.audio.outputs());
            let offer = match &self.found {
                _ if self.installing => Offer::Busy,
                Some(release) => Offer::Ready(release.version.clone()),
                None => Offer::None,
            };
            tray.update(View { settings: self.settings, starts, outputs, offer, failed: self.failed });
        }
    }
}

fn content(level: Level) -> Content {
    Content::Level { percent: level.percent, muted: level.muted }
}

/// Whether `next` makes the event before it not matter: the cursor moved on
/// during a drag.
fn replaces(next: &Event, event: &Event) -> bool {
    matches!(
        (next, event),
        (Event::X11(X11Event::MotionNotify(next)), Event::X11(X11Event::MotionNotify(event)))
            if next.event == event.event
    )
}
