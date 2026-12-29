//! Settings kept in the user defaults of [`ID`], and the start at login as
//! a launch agent. Also what the settings window needs from macOS.

use std::cell::{Cell, OnceCell, RefCell};
use std::fs::File;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::ptr::NonNull;
use std::rc::Rc;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use block2::RcBlock;
use eframe::egui::{self, Pos2, Rect, pos2};
use objc2::rc::{Retained, autoreleasepool};
use objc2::{AnyThread, ClassType, MainThreadMarker, MainThreadOnly, class, define_class, msg_send, sel};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationOptions, NSApplicationActivationPolicy, NSEvent,
    NSEventMask, NSEventModifierFlags, NSEventType, NSMenuItem, NSRunningApplication, NSWorkspace,
};
use objc2_core_foundation::{
    CFNumber, CFPreferencesCopyValue, CFPreferencesSetValue, CFPreferencesSynchronize,
    CFPropertyList, CFRetained, CFString, kCFPreferencesAnyHost, kCFPreferencesCurrentUser,
};
use objc2_foundation::{
    NSBundle, NSDistributedNotificationCenter, NSLocale, NSNotification,
    NSNotificationSuspensionBehavior, NSObject, NSString,
};

use super::{ID, bar, hotkeys, keys, logic, menu};
use crate::config::{Settings, Value};
use crate::hotkey::{Hotkey, Modifiers};
use crate::lang::{self, Lang};
use crate::osd_layout;
use crate::text::{self, Text};
use crate::ui::keys::Slot;
use crate::ui::{self, FontFile, Host};
use crate::update::Store;

/// Posted when the settings window stored new settings.
pub const CHANGED: &str = "io.github.jollaman999.volumemouse-rs.changed";
/// Posted again and again while the settings window waits for a hotkey,
/// which must not do its work then.
pub const LENT: &str = "io.github.jollaman999.volumemouse-rs.lent";
/// Posted when the hotkeys may work again.
pub const RETURNED: &str = "io.github.jollaman999.volumemouse-rs.returned";
/// Asks the running program for [`MISSING`].
pub const ASKED: &str = "io.github.jollaman999.volumemouse-rs.asked";
/// Tells with [`logic::flags_text`] which hotkeys something else has.
pub const MISSING: &str = "io.github.jollaman999.volumemouse-rs.missing";
/// Posted when the settings window put a new version in place.
pub const RESTART: &str = "io.github.jollaman999.volumemouse-rs.restart";
/// How long after it last asked for a key the window counts as waiting.
const WAITING: Duration = Duration::from_millis(300);

/// The text in the language chosen, or else that of the system.
pub fn text(settings: &Settings) -> &'static Text {
    text::of(settings.language.unwrap_or_else(system_language))
}

/// From the environment when started in a terminal, else the first of the
/// user's languages.
fn system_language() -> Lang {
    let first = || NSLocale::preferredLanguages().firstObject().map(|tag| tag.to_string());
    let locale = lang::env_locale(|name| std::env::var(name).ok()).or_else(first);
    lang::from_locale(&locale.unwrap_or_default())
}

pub fn load() -> Settings {
    synchronize();
    Settings::read(
        |name| {
            let number = value(name)?.downcast::<CFNumber>().ok()?;
            u32::try_from(number.as_i64()?).ok()
        },
        string,
    )
}

fn string(name: &str) -> Option<String> {
    Some(value(name)?.downcast::<CFString>().ok()?.to_string())
}

fn value(name: &str) -> Option<CFRetained<CFPropertyList>> {
    let (user, host) = unsafe { (kCFPreferencesCurrentUser, kCFPreferencesAnyHost) };
    CFPreferencesCopyValue(&CFString::from_str(name), &CFString::from_static_str(ID), user, host)
}

/// A failure is dropped: the setting then lasts until the stored ones are
/// next read.
pub fn save(settings: &Settings) {
    for (name, value) in settings.values() {
        match value {
            Value::Number(v) => set(name, &CFNumber::new_i64(i64::from(v))),
            Value::Text(t) => set(name, &CFString::from_str(&t)),
        }
    }
    synchronize();
}

fn set(name: &str, value: &CFPropertyList) {
    let (name, id) = (CFString::from_str(name), CFString::from_static_str(ID));
    unsafe {
        let (user, host) = (kCFPreferencesCurrentUser, kCFPreferencesAnyHost);
        CFPreferencesSetValue(&name, Some(value), &id, user, host);
    }
}

const LOOKED: &str = "UpdateLooked";
const TOLD_OF: &str = "UpdateTold";

/// What the search for updates keeps, next to the settings.
pub struct Defaults;

impl Store for Defaults {
    fn settings(&self) -> Settings {
        load()
    }

    fn looked(&self) -> Option<u64> {
        synchronize();
        string(LOOKED)?.parse().ok()
    }

    fn set_looked(&self, unix_seconds: u64) {
        set(LOOKED, &CFString::from_str(&unix_seconds.to_string()));
        synchronize();
    }

    fn told(&self) -> Option<String> {
        synchronize();
        string(TOLD_OF)
    }

    fn set_told(&self, version: &str) {
        set(TOLD_OF, &CFString::from_str(version));
        synchronize();
    }
}

/// Writes what was set here and has what others set read anew.
fn synchronize() {
    let (user, host) = unsafe { (kCFPreferencesCurrentUser, kCFPreferencesAnyHost) };
    CFPreferencesSynchronize(&CFString::from_static_str(ID), user, host);
}

/// Whether the launch agent starts this very program.
pub fn starts_at_sign_in() -> bool {
    let (Some(path), Some(agent)) = (agent_path(), agent()) else {
        return false;
    };
    std::fs::read_to_string(path).is_ok_and(|text| text == agent)
}

/// Works from the next login on. A failure is dropped, and shows as the
/// setting not changing.
pub fn set_start_at_sign_in(on: bool) {
    let Some(path) = agent_path() else {
        return;
    };
    if !on {
        let _ = std::fs::remove_file(path);
    } else if let (Some(agent), Some(dir)) = (agent(), path.parent()) {
        let _ = std::fs::create_dir_all(dir);
        let _ = std::fs::write(path, agent);
    }
}

fn agent_path() -> Option<PathBuf> {
    Some(std::env::home_dir()?.join(format!("Library/LaunchAgents/{ID}.plist")))
}

/// None for a program macOS runs from a passing copy, as it does until a
/// downloaded one is moved: that copy is gone at the next login.
fn agent() -> Option<String> {
    let exe = std::env::current_exe().ok()?;
    let exe = exe.to_str().filter(|exe| !exe.contains("/AppTranslocation/"))?;
    Some(logic::agent(ID, exe))
}

/// The file whose lock says that the program runs for this user. None when
/// it cannot be made.
pub fn lock_file() -> Option<File> {
    let dir = std::env::home_dir()?.join("Library/Application Support").join(ID);
    std::fs::create_dir_all(&dir).ok()?;
    File::options().create(true).append(true).open(dir.join("lock")).ok()
}

/// Has the program's other process hear of `name`, with `text`.
pub fn post(name: &str, text: Option<&str>) {
    unsafe {
        NSDistributedNotificationCenter::defaultCenter()
            .postNotificationName_object_userInfo_deliverImmediately(
                &NSString::from_str(name),
                text.map(NSString::from_str).as_deref(),
                None,
                true,
            );
    }
}

/// The process of the settings window: another one of this program, with an
/// icon in the Dock.
fn running() -> Option<Retained<NSRunningApplication>> {
    let this = NSRunningApplication::currentApplication();
    let (exe, pid) = (this.executableURL()?, this.processIdentifier());
    NSWorkspace::sharedWorkspace().runningApplications().iter().find(|app| {
        app.processIdentifier() != pid
            && app.activationPolicy() == NSApplicationActivationPolicy::Regular
            && app.executableURL().is_some_and(|other| other == exe)
    })
}

/// Starts the settings window in a process of its own, or brings the one
/// already open to the front.
pub fn start_window() {
    if !raise() {
        open_window(&[]);
    }
}

fn open_window(more: &[&str]) {
    let bundle = NSBundle::mainBundle().bundlePath().to_string();
    // Through `open`: macOS lets a program started so come to the front.
    let open = Command::new("/usr/bin/open")
        .args(["-n", &bundle, "--args", "--settings"])
        .args(more)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    if let Ok(mut open) = open {
        std::thread::spawn(move || open.wait());
    }
}

fn raise() -> bool {
    running().is_some_and(|app| {
        app.activateWithOptions(NSApplicationActivationOptions::ActivateAllWindows)
    })
}

/// Closes the settings window: with only that running, opening the program
/// again would bring up the window and not start the program.
pub fn close_window() {
    if let Some(app) = running() {
        app.terminate();
    }
}

/// Shows the settings window until it is closed, or brings the one already
/// open to the front.
pub fn window() {
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    // The window this one takes the place of may still be about to end.
    if !ui::is_updated() && raise() {
        return;
    }
    // The bundle asks for no icon in the Dock; the window needs one to be
    // found again.
    NSApplication::sharedApplication(mtm).setActivationPolicy(NSApplicationActivationPolicy::Regular);
    match ui::run(&Mac::default()) {
        Ok(true) => open_window(&[ui::UPDATED]),
        Ok(false) => {}
        Err(e) => super::app::show_error(mtm, &e),
    }
}

/// The keys pressed in the settings window since they were asked for.
#[derive(Default)]
struct Pressed {
    typed: RefCell<logic::Typed>,
    /// Those still down.
    down: RefCell<Vec<u16>>,
    /// When a key was last asked for.
    asked: Cell<Option<Instant>>,
    /// Whether to give the hotkeys back once no key is down.
    returns: Cell<bool>,
}

impl Pressed {
    /// Whether the window waits for a hotkey now, asking at each frame.
    fn waiting(&self) -> bool {
        self.asked.get().is_some_and(|at| at.elapsed() < WAITING)
    }

    /// Gives the hotkeys back if that is due. Taken back with its key still
    /// down, the one just set could do its work at once.
    fn give_back(&self) {
        if self.down.borrow().is_empty() && self.returns.take() {
            post(RETURNED, None);
        }
    }
}

type Missing = [bool; Slot::ALL.len()];

#[derive(Default)]
struct Mac {
    pressed: OnceCell<Rc<Pressed>>,
    ear: OnceCell<Retained<Ear>>,
    closes: OnceCell<()>,
}

impl Mac {
    /// Listens to the window's own key events from the first call on. The
    /// state of the whole keyboard may need a permission.
    fn pressed(&self) -> &Pressed {
        self.pressed.get_or_init(|| {
            let pressed = Rc::new(Pressed::default());
            let heard = pressed.clone();
            let block = RcBlock::new(move |event: NonNull<NSEvent>| {
                let key = unsafe { event.as_ref() };
                if key.r#type() == NSEventType::KeyUp {
                    heard.down.borrow_mut().retain(|&code| code != key.keyCode());
                    heard.give_back();
                    return event.as_ptr();
                }
                if !heard.waiting() {
                    return event.as_ptr();
                }
                if !key.isARepeat() {
                    let flags = key.modifierFlags();
                    let modifiers = [
                        NSEventModifierFlags::Shift,
                        NSEventModifierFlags::Control,
                        NSEventModifierFlags::Option,
                        NSEventModifierFlags::Command,
                    ];
                    let modifiers = modifiers.map(|m| flags.contains(m));
                    heard.typed.borrow_mut().press(key.keyCode(), modifiers);
                    heard.down.borrow_mut().push(key.keyCode());
                }
                // Kept from the menu, where Cmd+Q would quit.
                std::ptr::null_mut()
            });
            // Never removed, so the monitor itself is not kept.
            let mask = NSEventMask::KeyDown | NSEventMask::KeyUp;
            unsafe { NSEvent::addLocalMonitorForEventsMatchingMask_handler(mask, &block) };
            pressed
        })
    }

    /// Has Cmd+W close the window from the first call on, which has to come
    /// once winit made the menu.
    fn close_by_key(&self) {
        self.closes.get_or_init(|| {
            let mtm = MainThreadMarker::new().unwrap();
            let menu = NSApplication::sharedApplication(mtm).mainMenu();
            let Some(menu) = menu.and_then(|bar| bar.itemAtIndex(0)?.submenu()) else {
                return;
            };
            let item = unsafe {
                NSMenuItem::initWithTitle_action_keyEquivalent(
                    NSMenuItem::alloc(mtm),
                    &NSString::new(),
                    Some(sel!(performClose:)),
                    &NSString::from_str("w"),
                )
            };
            item.setHidden(true);
            item.setAllowsKeyEquivalentWhenHidden(true);
            menu.addItem(&item);
        });
    }

    /// Hears the answers from the first call on.
    fn hear_missing(&self) {
        self.ear.get_or_init(|| {
            let ear: Retained<Ear> = unsafe { msg_send![Ear::alloc(), init] };
            // Also while the window is behind others.
            unsafe {
                NSDistributedNotificationCenter::defaultCenter()
                    .addObserver_selector_name_object_suspensionBehavior(
                        &ear,
                        sel!(told:),
                        Some(&NSString::from_str(MISSING)),
                        None,
                        NSNotificationSuspensionBehavior::DeliverImmediately,
                    )
            };
            ear
        });
    }
}

/// The last answer to [`ASKED`].
static TOLD: Mutex<Missing> = Mutex::new([false; Slot::ALL.len()]);

fn told() -> Missing {
    *TOLD.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What the menu bar and the Dock left of each screen when last looked.
static ROOMS: Mutex<Vec<(osd_layout::Rect, f64)>> = Mutex::new(Vec::new());

fn known_rooms() -> Vec<(osd_layout::Rect, f64)> {
    ROOMS.lock().unwrap_or_else(PoisonError::into_inner).clone()
}

/// Has the main thread look, the only one that may, without waiting for it.
fn look_at_rooms() {
    let no: Option<&NSObject> = None;
    let () = unsafe {
        msg_send![Ear::class(), performSelectorOnMainThread: sel!(look:), withObject: no, waitUntilDone: false]
    };
}

define_class!(
    // SAFETY: NSObject may be subclassed, and Ear does not implement Drop.
    #[unsafe(super(NSObject))]
    #[name = "VolumeMouseEar"]
    struct Ear;

    impl Ear {
        #[unsafe(method(told:))]
        fn told(&self, answer: &NSNotification) {
            let text = answer.object().and_then(|text| text.downcast::<NSString>().ok());
            if let Some(missing) = text.and_then(|text| logic::flags(&text.to_string())) {
                *TOLD.lock().unwrap_or_else(PoisonError::into_inner) = missing;
            }
        }

        #[unsafe(method(look:))]
        fn look(_: Option<&NSObject>) {
            if let Some(mtm) = MainThreadMarker::new() {
                *ROOMS.lock().unwrap_or_else(PoisonError::into_inner) = bar::rooms(mtm);
            }
        }
    }
);

const VK_ESC: u16 = 0x1b;
const CODE_ESC: u16 = 0x35;

impl Host for Mac {
    /// Asks for the hotkeys missing and the rooms each time: the answers are
    /// told of at the next.
    fn state(&self) -> Option<fn() -> String> {
        Some(|| {
            autoreleasepool(|_| {
                post(ASKED, None);
                look_at_rooms();
                format!("{:?}", (load(), starts_at_sign_in(), told(), known_rooms()))
            })
        })
    }

    fn system_language(&self) -> Lang {
        system_language()
    }

    fn fonts(&self, lang: Lang) -> Vec<FontFile> {
        // STHeiti holds Traditional Chinese, then Simplified.
        let fonts: &[(&str, u32)] = match lang {
            Lang::Ko => &[("AppleSDGothicNeo.ttc", 0)],
            Lang::Ja => &[("ヒラギノ角ゴシック W3.ttc", 0), ("Hiragino Sans GB.ttc", 0)],
            Lang::ZhCn => {
                &[("PingFang.ttc", 0), ("Hiragino Sans GB.ttc", 0), ("STHeiti Light.ttc", 1)]
            }
            Lang::ZhTw => {
                &[("STHeiti Light.ttc", 0), ("PingFang.ttc", 0), ("Hiragino Sans GB.ttc", 0)]
            }
            Lang::En | Lang::De | Lang::Fr | Lang::Es => &[("SFNS.ttf", 0), ("Helvetica.ttc", 0)],
        };
        let dir = PathBuf::from("/System/Library/Fonts");
        fonts.iter().map(|&(name, index)| FontFile { path: dir.join(name), index }).collect()
    }

    fn load(&self) -> Settings {
        load()
    }

    fn save(&self, settings: &Settings) {
        save(settings);
        post(CHANGED, None);
    }

    fn starts_at_sign_in(&self) -> bool {
        starts_at_sign_in()
    }

    fn set_start_at_sign_in(&self, on: bool) {
        set_start_at_sign_in(on);
    }

    fn key_down(&self, vk: u16) -> bool {
        let pressed = self.pressed();
        let mut typed = pressed.typed.borrow_mut();
        if !pressed.waiting() {
            *typed = logic::Typed::default();
        }
        pressed.asked.set(Some(Instant::now()));
        let code = if vk == VK_ESC { Some(CODE_ESC) } else { keys::key_code(vk) };
        typed.is_down(vk, code)
    }

    /// The keys looked at are those pressed with another one.
    fn modifiers(&self, told: egui::Modifiers) -> Modifiers {
        Modifiers { ctrl: told.ctrl, alt: told.alt, shift: told.shift, win: told.mac_cmd }
    }

    fn hotkey_taken(&self, hotkey: Hotkey) -> bool {
        hotkeys::taken(hotkey)
    }

    /// The last answer to what [`Host::state`] asks.
    fn hotkeys_missing(&self) -> Missing {
        self.close_by_key();
        self.hear_missing();
        told()
    }

    fn restart_running(&self) {
        post(RESTART, None);
    }

    fn open_page(&self, url: &str) {
        menu::open_page(url);
    }

    fn room(&self, monitor: Rect, _: Pos2) -> Option<Rect> {
        let at = (monitor.min.x.into(), monitor.min.y.into());
        let (room, scale) = bar::room(MainThreadMarker::new()?, at)?;
        let pixels = |x: i32, y: i32| pos2(x as f32, y as f32) * scale as f32;
        Some(Rect::from_min_max(pixels(room.left, room.top), pixels(room.right, room.bottom)))
    }

    fn flush(&self) {
        let () = unsafe { msg_send![class!(CATransaction), flush] };
    }

    /// Without its icon in the Dock [`running`] finds this process no more.
    fn closed(&self) {
        if let Some(mtm) = MainThreadMarker::new() {
            let app = NSApplication::sharedApplication(mtm);
            app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
        }
    }

    fn lend_hotkeys(&self, on: bool) {
        let pressed = self.pressed();
        pressed.returns.set(!on);
        if on {
            pressed.down.borrow_mut().clear();
            post(LENT, None);
        } else {
            pressed.give_back();
        }
    }
}
