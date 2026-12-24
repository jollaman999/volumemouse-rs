//! The resident program: the wheel, the menu's choices, the hotkeys and
//! what comes from the settings window.

use std::cell::{Cell, RefCell};
use std::ptr::NonNull;
use std::time::Duration;

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{ClassType, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSAlert, NSAlertSecondButtonReturn, NSApplication, NSApplicationActivationPolicy, NSEvent, NSEventMask,
    NSEventModifierFlags, NSEventPhase,
    NSEventType, NSMenu, NSMenuDelegate, NSMenuItem, NSStatusItem, NSWorkspace,
    NSWorkspaceDidWakeNotification, NSWorkspaceScreensDidWakeNotification,
    NSWorkspaceSessionDidBecomeActiveNotification, NSWorkspaceSessionDidResignActiveNotification,
    NSWorkspaceWillSleepNotification,
};
use objc2_core_graphics::{
    CGEvent, CGEventField, CGEventSource, CGEventSourceStateID, CGEventType,
};
use objc2_foundation::{
    NSActivityOptions, NSDistributedNotificationCenter, NSNotification,
    NSNotificationSuspensionBehavior, NSObject, NSObjectProtocol, NSProcessInfo, NSRunLoop, NSRunLoopCommonModes, NSString, NSTimer,
};

use super::audio::{self, CoreAudio};
use super::hotkeys::Hotkeys;
use super::logic::{Merged, Scroll};
use super::osd::{self, Osd};
use super::volume::{Level, Limits, Volume};
use super::{bar, logic, menu, settings, updater};
use crate::config::Settings;
use crate::hotkey::Modifiers;
use crate::outputs::{Output, Outputs};
use crate::ui::keys::Slot;
use crate::wheel::Accum;

/// How often the audio device is looked at after a change, in seconds.
const POLL: f64 = 0.01;
/// How long a program that takes the place of another waits for its end.
const REPLACING: Duration = Duration::from_secs(10);

/// What macOS tells when the screen is unlocked.
const UNLOCKED: &str = "com.apple.screenIsUnlocked";

struct App {
    mtm: MainThreadMarker,
    accum: Accum,
    audio: Volume<CoreAudio>,
    /// Runs while the audio device may still show a change late.
    poll: Option<(Retained<NSTimer>, Awake)>,
    settings: Settings,
    icon: Retained<NSStatusItem>,
    osd: Osd,
    hotkeys: Hotkeys,
    /// The output devices as the menu shows them.
    outputs: Outputs,
    /// Neither the menu nor the notifications keep it.
    _delegate: Retained<Delegate>,
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
    /// The stored settings changed and are still to be read.
    static STALE: Cell<bool> = const { Cell::new(false) };
}

/// Runs `f` on the app unless it is already in use further up the stack,
/// when it is dropped. Settings that changed meanwhile are read once `f` is
/// done.
fn with_app<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    APP.with(|a| {
        let mut app = a.try_borrow_mut().ok()?;
        let app = app.as_mut()?;
        let r = f(app);
        app.poll_audio();
        while STALE.take() {
            app.settings = settings::load();
            app.follow();
        }
        Some(r)
    })
}

/// Keeps macOS from slowing down the timers of a program without a window,
/// as long as it lives.
pub struct Awake(Retained<ProtocolObject<dyn NSObjectProtocol>>);

impl Awake {
    pub fn new() -> Self {
        Self(NSProcessInfo::processInfo().beginActivityWithOptions_reason(
            NSActivityOptions::UserInitiatedAllowingIdleSystemSleep,
            &NSString::from_str("Changing the volume"),
        ))
    }
}

impl Drop for Awake {
    fn drop(&mut self) {
        unsafe { NSProcessInfo::processInfo().endActivity(&self.0) };
    }
}

pub fn show_error(mtm: MainThreadMarker, e: &str) {
    show(mtm, e, None);
}

/// Shows `text` in front of the other programs: this one has no icon in the
/// Dock to find it by. Whether the user chose `other`, a button next to OK.
pub fn show(mtm: MainThreadMarker, text: &str, other: Option<&str>) -> bool {
    let app = NSApplication::sharedApplication(mtm);
    let to_front = RcBlock::new(move |_: NonNull<NSTimer>| {
        // What takes its place needs macOS 14.
        #[allow(deprecated)]
        NSApplication::sharedApplication(mtm).activateIgnoringOtherApps(true);
    });
    // Once the message is there: macOS 15 leaves a program without a window
    // behind the others.
    let timer = unsafe { NSTimer::timerWithTimeInterval_repeats_block(0.3, false, &to_front) };
    unsafe { NSRunLoop::currentRunLoop().addTimer_forMode(&timer, NSRunLoopCommonModes) };
    let alert = NSAlert::new(mtm);
    alert.setMessageText(&NSString::from_str("volumemouse-rs"));
    alert.setInformativeText(&NSString::from_str(text));
    if let Some(other) = other {
        alert.addButtonWithTitle(&NSString::from_str("OK"));
        alert.addButtonWithTitle(&NSString::from_str(other));
    }
    let chosen = alert.runModal();
    timer.invalidate();
    // Gives the keyboard back to the program that had it.
    app.hide(None);
    app.unhideWithoutActivation();
    chosen == NSAlertSecondButtonReturn
}

/// Has the main thread call [`updater::hear`]. From any thread.
pub fn wake() {
    let nothing: Option<&AnyObject> = None;
    let () = unsafe {
        msg_send![
            Delegate::class(),
            performSelectorOnMainThread: sel!(hearUpdater),
            withObject: nothing,
            waitUntilDone: false
        ]
    };
}

pub fn run() {
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    // One copy per user; a second start just leaves, unless it is there to
    // take over. Locked until the process ends.
    let lock = settings::lock_file();
    let replaces = std::env::args().any(|arg| arg == updater::REPLACE);
    let wait = if replaces { REPLACING } else { Duration::ZERO };
    if let Some(lock) = &lock
        && !logic::within(wait, Duration::from_millis(50), || {
            !matches!(lock.try_lock(), Err(std::fs::TryLockError::WouldBlock))
        })
    {
        return;
    }
    crate::update::clean_old();
    let ns_app = NSApplication::sharedApplication(mtm);
    ns_app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);

    let delegate = Delegate::new(mtm);
    let menu = NSMenu::new(mtm);
    menu.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
    let settings = settings::load();
    let mut hotkeys = Hotkeys::new();
    hotkeys.follow(&settings);
    let app = App {
        mtm,
        accum: Accum::default(),
        audio: Volume::new(CoreAudio::new()),
        poll: None,
        settings,
        icon: menu::add_icon(mtm, &menu),
        osd: Osd::new(mtm),
        hotkeys,
        outputs: Outputs::default(),
        _delegate: delegate.clone(),
    };
    APP.with(|a| *a.borrow_mut() = Some(app));
    listen(&delegate);
    monitor(mtm);
    updater::start();
    ns_app.run();
}

/// Has `delegate` hear from the settings window, and when the Mac goes to
/// sleep or to another user and comes back.
fn listen(delegate: &Delegate) {
    let center = NSDistributedNotificationCenter::defaultCenter();
    for (name, selector) in [
        (settings::CHANGED, sel!(settingsChanged:)),
        (settings::LENT, sel!(hotkeysLent:)),
        (settings::RETURNED, sel!(hotkeysReturned:)),
        (settings::ASKED, sel!(hotkeysAsked:)),
        (settings::RESTART, sel!(newVersionPlaced:)),
        (UNLOCKED, sel!(comesBack:)),
    ] {
        unsafe {
            center.addObserver_selector_name_object_suspensionBehavior(
                delegate,
                selector,
                Some(&NSString::from_str(name)),
                None,
                NSNotificationSuspensionBehavior::DeliverImmediately,
            );
        }
    }
    let center = NSWorkspace::sharedWorkspace().notificationCenter();
    unsafe {
        for name in [NSWorkspaceWillSleepNotification, NSWorkspaceSessionDidResignActiveNotification] {
            center.addObserver_selector_name_object(delegate, sel!(goesAway:), Some(name), None);
        }
        for name in [
            NSWorkspaceDidWakeNotification,
            NSWorkspaceScreensDidWakeNotification,
            NSWorkspaceSessionDidBecomeActiveNotification,
        ] {
            center.addObserver_selector_name_object(delegate, sel!(comesBack:), Some(name), None);
        }
    }
}

/// Gets a copy of each turn of the wheel and press of a volume key. The two
/// are watched apart: macOS may refuse the keys, and the volume then goes by
/// the levels the device shows.
fn monitor(mtm: MainThreadMarker) {
    if !watch(NSEventMask::ScrollWheel, NSEventMask::OtherMouseUp) {
        // Once the program runs: macOS lets none come to the front before.
        let refused = RcBlock::new(move |_| {
            show_error(mtm, settings::text(&settings::load()).wheel_refused);
        });
        unsafe { NSTimer::scheduledTimerWithTimeInterval_repeats_block(0.0, false, &refused) };
    }
    watch(NSEventMask::SystemDefined, NSEventMask::empty());
}

/// Watches the events of `mask` wherever they go: to other programs, the
/// menu bar among them, and to the icon and the OSD, which are this
/// program's own; those of `own` only there. False when macOS refuses.
/// The monitors are never removed and so not kept.
fn watch(mask: NSEventMask, own: NSEventMask) -> bool {
    let elsewhere = RcBlock::new(|event: NonNull<NSEvent>| heard(unsafe { event.as_ref() }));
    let here = RcBlock::new(|event: NonNull<NSEvent>| {
        heard(unsafe { event.as_ref() });
        event.as_ptr()
    });
    let elsewhere = NSEvent::addGlobalMonitorForEventsMatchingMask_handler(mask, &elsewhere);
    let here = unsafe { NSEvent::addLocalMonitorForEventsMatchingMask_handler(mask | own, &here) };
    elsewhere.is_some() && here.is_some()
}

fn heard(event: &NSEvent) {
    match event.r#type() {
        NSEventType::ScrollWheel => turned(event),
        NSEventType::OtherMouseUp => {
            with_app(|app| app.middle_click(event));
        }
        NSEventType::SystemDefined => {
            if event.subtype().0 == logic::MEDIA_KEYS
                && let Some(key) = logic::volume_key(event.data1())
            {
                with_app(|app| app.audio.others(key));
            }
        }
        _ => {}
    }
}

thread_local! {
    static MERGED: RefCell<Merged> = RefCell::default();
}

fn turned(event: &NSEvent) {
    let cg = event.CGEvent();
    let field = |field| CGEvent::double_value_field(cg.as_deref(), field);
    let flags = event.modifierFlags();
    let held = Modifiers {
        ctrl: flags.contains(NSEventModifierFlags::Control),
        alt: flags.contains(NSEventModifierFlags::Option),
        shift: flags.contains(NSEventModifierFlags::Shift),
        win: flags.contains(NSEventModifierFlags::Command),
    };
    let with_keys = held.any() && with_app(|app| app.hotkeys.has_wheel(held, &app.settings)) == Some(true);
    // macOS has the wheel turn sideways with Shift held.
    let sideways = with_keys && held.shift && event.scrollingDeltaY() == 0.0;
    let scroll = Scroll {
        count: CGEventSource::counter_for_event_type(
            CGEventSourceStateID::CombinedSessionState,
            CGEventType::ScrollWheel,
        ),
        at: event.timestamp(),
        delta: if sideways { event.scrollingDeltaX() } else { event.scrollingDeltaY() },
        precise: event.hasPreciseScrollingDeltas(),
        accelerated: field(if sideways {
            CGEventField::ScrollWheelEventAcceleratedDeltaAxis2
        } else {
            CGEventField::ScrollWheelEventAcceleratedDeltaAxis1
        }),
        raw: field(if sideways {
            CGEventField::ScrollWheelEventRawDeltaAxis2
        } else {
            CGEventField::ScrollWheelEventRawDeltaAxis1
        }),
    };
    let notches = MERGED.with_borrow_mut(|merged| merged.notches(&scroll));
    // A trackpad goes on scrolling by itself once the fingers are off.
    if event.momentumPhase() != NSEventPhase::None {
        return;
    }
    let units = logic::wheel_units(
        scroll.delta,
        notches,
        scroll.precise,
        event.isDirectionInvertedFromDevice(),
    );
    if units != 0 {
        with_app(|app| if with_keys { app.turned_with_keys(units) } else { app.wheel(units) });
    }
}

impl App {
    /// Has everything take on the settings as they are now.
    fn follow(&mut self) {
        self.osd.follow(&self.settings);
        self.hotkeys.follow(&self.settings);
        updater::settings_changed();
    }

    /// Keeps looking at the audio device as long as it may still show a
    /// change made here.
    fn poll_audio(&mut self) {
        let waiting = self.audio.poll();
        if !waiting {
            if let Some((timer, _)) = self.poll.take() {
                timer.invalidate();
            }
        } else if self.poll.is_none() {
            let look = RcBlock::new(|_| {
                with_app(|_| ());
            });
            let timer = unsafe { NSTimer::timerWithTimeInterval_repeats_block(POLL, true, &look) };
            // Also while a menu is open.
            unsafe { NSRunLoop::currentRunLoop().addTimer_forMode(&timer, NSRunLoopCommonModes) };
            self.poll = Some((timer, Awake::new()));
        }
    }

    fn limits(&self) -> Limits {
        Limits { keep_mute: self.settings.keep_mute, max: self.settings.max_volume }
    }

    fn wheel(&mut self, units: i32) {
        // Over the OSD the wheel works as it does over the menu bar.
        let spot = bar::under_cursor(self.mtm);
        if spot.is_none() && !self.osd.under_cursor() {
            self.accum.reset();
            return;
        }
        let notches = self.accum.feed(units);
        if notches == 0 {
            return;
        }
        let Some(level) = self.audio.step(notches, self.settings.step, self.limits()) else {
            return;
        };
        match spot {
            Some(spot) => self.osd.show(&self.settings, spot, level.percent, level.muted),
            None => self.osd.update(level.percent, level.muted),
        }
    }

    /// The wheel turned anywhere with the keys set for it held.
    fn turned_with_keys(&mut self, units: i32) {
        let notches = self.accum.feed(units);
        if notches != 0 {
            let level = self.audio.step(notches, self.settings.step, self.limits());
            self.show_beside_bar(level);
        }
    }

    /// The middle button on the icon mutes, or unmutes when muted.
    fn middle_click(&mut self, event: &NSEvent) {
        let on = event.window(self.mtm);
        let icon = self.icon.button(self.mtm).and_then(|button| button.window());
        if event.buttonNumber() == 2 && on.is_some() && on == icon {
            let level = self.audio.toggle_mute();
            self.show_beside_bar(level);
        }
    }

    fn hotkey(&mut self, slot: Slot) {
        let step = self.settings.step;
        match slot {
            Slot::Up | Slot::Down => {
                let notches = if slot == Slot::Up { 1 } else { -1 };
                let level = self.audio.step(notches, step, self.limits());
                self.show_beside_bar(level);
            }
            Slot::Mute => {
                let level = self.audio.toggle_mute();
                self.show_beside_bar(level);
            }
            Slot::MicMute => {
                if let Some(level) = audio::toggle_microphone() {
                    let t = settings::text(&self.settings);
                    let state = match level {
                        Some(level) if level.muted => t.hot_mute.to_string(),
                        Some(level) => format!("{}%", level.percent),
                        None => t.cannot_mute.to_string(),
                    };
                    self.message(t.pair(t.microphone, state));
                }
            }
            Slot::Output => {
                if let Some(next) = audio::outputs().next() {
                    self.switch(next);
                }
            }
        }
    }

    /// Makes `output` the default one and shows its name if that worked.
    fn switch(&self, output: &Output) {
        if audio::use_output(&output.id).is_some() {
            self.message(output.name.clone());
        }
    }

    fn show_beside_bar(&self, level: Option<Level>) {
        if let (Some(level), Some(spot)) = (level, bar::main(self.mtm)) {
            self.osd.show(&self.settings, spot, level.percent, level.muted);
        }
    }

    fn message(&self, text: String) {
        if let Some(spot) = bar::main(self.mtm) {
            self.osd.message(&self.settings, spot, text);
        }
    }
}

pub fn hotkey(slot: Slot) {
    with_app(|app| {
        app.hotkey(slot);
        app.hotkeys.pressed(slot);
    });
}

pub fn hotkey_released(slot: Slot) {
    with_app(|app| app.hotkeys.released(slot));
}

/// Does again what the hotkey held down does.
pub fn repeat_hotkey() {
    with_app(|app| {
        if let Some(slot) = app.hotkeys.repeats() {
            app.hotkey(slot);
        }
    });
}

/// Tries again to take the hotkeys something else had.
pub fn follow_hotkeys() {
    with_app(|app| app.hotkeys.follow(&app.settings));
}

/// Ends the lending of the hotkeys to the settings window.
pub fn take_back_hotkeys() {
    with_app(|app| app.hotkeys.lend(false, &app.settings));
}

/// A click or drag on the OSD, called from its view.
pub fn osd_action(action: osd::Action) {
    with_app(|app| {
        let limits = app.limits();
        let level = match action {
            osd::Action::Set(percent) => app.audio.set(percent, limits),
            osd::Action::ToggleMute => app.audio.toggle_mute(),
        };
        if let Some(level) = level {
            app.osd.update(level.percent, level.muted);
        }
    });
}

pub fn with_osd(f: impl FnOnce(&Osd)) {
    with_app(|app| f(&app.osd));
}

fn choose(mtm: MainThreadMarker, choice: menu::Choice) {
    match choice {
        menu::Choice::OpenPage => menu::open_page(env!("CARGO_PKG_REPOSITORY")),
        menu::Choice::Update => updater::install(),
        menu::Choice::OpenSettings => settings::start_window(),
        menu::Choice::Step(step) => update(|s| s.step = step),
        menu::Choice::Output(i) => {
            with_app(|app| {
                if let Some(output) = app.outputs.list.get(i) {
                    app.switch(output);
                }
            });
        }
        menu::Choice::ToggleOsd => update(Settings::toggle_osd),
        menu::Choice::ToggleKeepMute => update(|s| s.keep_mute = !s.keep_mute),
        menu::Choice::ToggleStart => settings::set_start_at_sign_in(!settings::starts_at_sign_in()),
        menu::Choice::Exit => {
            settings::close_window();
            NSApplication::sharedApplication(mtm).terminate(None);
        }
    }
}

/// Changes the settings as they are stored now, not as last read here.
fn update(change: impl FnOnce(&mut Settings)) {
    with_app(|app| {
        app.settings = settings::load();
        change(&mut app.settings);
        settings::save(&app.settings);
        app.follow();
    });
}

define_class!(
    // SAFETY: NSObject may be subclassed, and Delegate does not implement
    // Drop.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "VolumeMouseDelegate"]
    struct Delegate;

    unsafe impl NSObjectProtocol for Delegate {}

    unsafe impl NSMenuDelegate for Delegate {
        /// The menu is about to open.
        #[unsafe(method(menuNeedsUpdate:))]
        fn menu_needs_update(&self, menu: &NSMenu) {
            let settings = settings::load();
            with_app(|app| {
                app.outputs = audio::outputs();
                let (outputs, update) = (&app.outputs, updater::update());
                menu::fill(self.mtm(), menu, &settings, outputs, &update, self, sel!(choose:));
            });
        }
    }

    impl Delegate {
        #[unsafe(method(choose:))]
        fn choose(&self, item: &NSMenuItem) {
            if let Some(choice) = menu::choice(item.tag()) {
                choose(self.mtm(), choice);
            }
        }

        #[unsafe(method(settingsChanged:))]
        fn settings_changed(&self, _: &NSNotification) {
            STALE.set(true);
            with_app(|_| ());
        }

        #[unsafe(method(goesAway:))]
        fn goes_away(&self, _: &NSNotification) {
            with_app(|app| app.hotkeys.stop_repeating());
        }

        /// Scrolls the system saw meanwhile did not come here.
        #[unsafe(method(comesBack:))]
        fn comes_back(&self, _: &NSNotification) {
            MERGED.set(Merged::default());
        }

        #[unsafe(method(hearUpdater))]
        fn hear_updater() {
            if let Some(mtm) = MainThreadMarker::new() {
                updater::hear(mtm);
            }
        }

        #[unsafe(method(newVersionPlaced:))]
        fn new_version_placed(&self, _: &NSNotification) {
            updater::restart();
        }

        #[unsafe(method(hotkeysLent:))]
        fn hotkeys_lent(&self, _: &NSNotification) {
            with_app(|app| app.hotkeys.lend(true, &app.settings));
        }

        #[unsafe(method(hotkeysReturned:))]
        fn hotkeys_returned(&self, _: &NSNotification) {
            take_back_hotkeys();
        }

        #[unsafe(method(hotkeysAsked:))]
        fn hotkeys_asked(&self, _: &NSNotification) {
            if let Some(taken) = with_app(|app| app.hotkeys.taken()) {
                settings::post(settings::MISSING, Some(&logic::flags_text(taken)));
            }
        }
    }
);

impl Delegate {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        unsafe { msg_send![Self::alloc(mtm), init] }
    }
}
