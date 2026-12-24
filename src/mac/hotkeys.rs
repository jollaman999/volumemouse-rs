//! Hotkeys through Carbon's RegisterEventHotKey, which needs no permission.
//! Declared here, as no crate in use has it.

use std::ffi::c_void;
use std::ptr::null_mut;

use block2::RcBlock;
use objc2::AnyThread;
use objc2::rc::Retained;
use objc2_app_kit::{NSEvent, NSEventModifierFlags};
use objc2_core_foundation::{
    CFArray, CFBoolean, CFDictionary, CFNumber, CFRetained, CFString, CFType,
};
use objc2_core_graphics::{CGEventSource, CGEventSourceStateID};
use objc2_foundation::{NSDate, NSRunLoop, NSRunLoopCommonModes, NSTimer};

use super::app::{self, Awake};
use super::keys;
use super::logic::Repeat;
use crate::config::Settings;
use crate::hotkey::{Held, Hotkey, Left, Modifiers, Registrar};
use crate::ui::keys::Slot;

/// How soon a hotkey something else has is tried again, in seconds.
const TAKEN: f64 = 5.0;
/// How long after the settings window last asked for the hotkeys they are
/// taken back, as when it was ended while a field waited, in seconds.
const LENT: f64 = 2.0;
/// The shortest time between two repeats, in seconds.
const FASTEST: f64 = 0.01;

#[repr(C)]
#[derive(Clone, Copy)]
struct EventHotKeyId {
    signature: u32,
    id: u32,
}

#[repr(C)]
struct EventTypeSpec {
    class: u32,
    kind: u32,
}

type Ref = *mut c_void;
type Handler = unsafe extern "C-unwind" fn(Ref, Ref, *mut c_void) -> i32;

#[link(name = "Carbon", kind = "framework")]
unsafe extern "C-unwind" {
    fn GetApplicationEventTarget() -> Ref;
    fn InstallEventHandler(
        target: Ref,
        handler: Handler,
        count: usize,
        types: *const EventTypeSpec,
        data: *mut c_void,
        out: *mut Ref,
    ) -> i32;
    fn GetEventKind(event: Ref) -> u32;
    fn GetEventParameter(
        event: Ref,
        name: u32,
        kind: u32,
        out_kind: *mut u32,
        size: usize,
        out_size: *mut usize,
        out: *mut c_void,
    ) -> i32;
    fn RegisterEventHotKey(
        code: u32,
        modifiers: u32,
        id: EventHotKeyId,
        target: Ref,
        options: u32,
        out: *mut Ref,
    ) -> i32;
    fn UnregisterEventHotKey(hotkey: Ref) -> i32;
    fn CopySymbolicHotKeys(out: *mut *mut CFArray) -> i32;
}

const CLASS_KEYBOARD: u32 = u32::from_be_bytes(*b"keyb");
const HOT_KEY_PRESSED: u32 = 5;
const HOT_KEY_RELEASED: u32 = 6;
const PARAM_DIRECT_OBJECT: u32 = u32::from_be_bytes(*b"----");
const TYPE_HOT_KEY_ID: u32 = u32::from_be_bytes(*b"hkid");
const EXCLUSIVE: u32 = 1;
const SIGNATURE: u32 = u32::from_be_bytes(*b"vmrs");

pub struct Hotkeys {
    held: Held<{ Slot::ALL.len() }>,
    carbon: Carbon,
    /// Whether the settings window waits for a key: none is held then.
    lent: bool,
    /// Runs while a hotkey is still to be taken.
    again: Option<Retained<NSTimer>>,
    take_back: Option<Retained<NSTimer>>,
}

impl Hotkeys {
    /// None held until [`Hotkeys::follow`].
    pub fn new() -> Self {
        let kinds = [HOT_KEY_PRESSED, HOT_KEY_RELEASED];
        let types = kinds.map(|kind| EventTypeSpec { class: CLASS_KEYBOARD, kind });
        unsafe {
            InstallEventHandler(
                GetApplicationEventTarget(),
                on_hotkey,
                types.len(),
                types.as_ptr(),
                null_mut(),
                null_mut(),
            )
        };
        Self {
            held: Held::default(),
            carbon: Carbon::default(),
            lent: false,
            again: None,
            take_back: None,
        }
    }

    /// Holds the hotkeys in `settings`.
    pub fn follow(&mut self, settings: &Settings) {
        let mut settings = *settings;
        let wanted = Slot::ALL.map(|slot| slot.hotkey(&mut settings).filter(|_| !self.lent));
        let left = self.held.sync(wanted, &mut self.carbon);
        let seconds = (left != Left::Nothing).then_some(TAKEN);
        restart(&mut self.again, seconds, app::follow_hotkeys);
    }

    /// Those something else has, by place in [`Slot::ALL`].
    pub fn taken(&self) -> [bool; Slot::ALL.len()] {
        self.held.taken()
    }

    /// Whether the wheel turned with these keys held is to change the volume.
    pub fn has_wheel(&self, held: Modifiers, settings: &Settings) -> bool {
        !self.lent && settings.hot_wheel == Some(held)
    }

    /// Lets go of the hotkeys, or takes them back.
    pub fn lend(&mut self, on: bool, settings: &Settings) {
        self.lent = on;
        restart(&mut self.take_back, on.then_some(LENT), app::take_back_hotkeys);
        self.follow(settings);
    }

    /// The hotkey of `slot` was pressed. Holding it goes on changing the
    /// volume, and nothing else.
    pub fn pressed(&mut self, slot: Slot) {
        self.carbon.repeating = None;
        if matches!(slot, Slot::Up | Slot::Down)
            && let Some((_, hotkey)) = self.carbon.held[slot as usize]
        {
            self.carbon.repeating = Some(Repeating::new(slot, hotkey));
        }
    }

    pub fn released(&mut self, slot: Slot) {
        self.carbon.repeating.take_if(|r| r.slot == slot);
    }

    pub fn stop_repeating(&mut self) {
        self.carbon.repeating = None;
    }

    /// The function to do again now, None once its keys are up.
    pub fn repeats(&mut self) -> Option<Slot> {
        self.carbon.repeating.take_if(|r| !r.repeat.goes_on(down(r.hotkey)));
        self.carbon.repeating.as_ref().map(|r| r.slot)
    }
}

/// The hotkey held down, repeated as the keyboard's keys are.
struct Repeating {
    slot: Slot,
    hotkey: Hotkey,
    repeat: Repeat,
    timer: Retained<NSTimer>,
    _awake: Awake,
}

impl Repeating {
    fn new(slot: Slot, hotkey: Hotkey) -> Self {
        let again = RcBlock::new(|_| app::repeat_hotkey());
        let first = NSDate::dateWithTimeIntervalSinceNow(NSEvent::keyRepeatDelay());
        let timer = unsafe {
            NSTimer::initWithFireDate_interval_repeats_block(
                NSTimer::alloc(),
                &first,
                NSEvent::keyRepeatInterval().max(FASTEST),
                true,
                &again,
            )
        };
        // Also while a menu is open.
        unsafe { NSRunLoop::currentRunLoop().addTimer_forMode(&timer, NSRunLoopCommonModes) };
        Self { slot, hotkey, repeat: Repeat::new(down(hotkey)), timer, _awake: Awake::new() }
    }
}

impl Drop for Repeating {
    fn drop(&mut self) {
        self.timer.invalidate();
    }
}

/// Whether the key and its modifiers are down, as far as macOS tells: it may
/// say of the key that it is not.
fn down(hotkey: Hotkey) -> [bool; 2] {
    let modifiers = [
        (hotkey.ctrl, NSEventModifierFlags::Control),
        (hotkey.alt, NSEventModifierFlags::Option),
        (hotkey.shift, NSEventModifierFlags::Shift),
        (hotkey.win, NSEventModifierFlags::Command),
    ];
    let now = NSEvent::modifierFlags_class();
    let key = keys::key_code(hotkey.vk)
        .is_some_and(|code| CGEventSource::key_state(CGEventSourceStateID::CombinedSessionState, code));
    [key, modifiers.into_iter().all(|(wanted, flag)| !wanted || now.contains(flag))]
}

/// Has `timer` call `done` once `seconds` from now, or not at all.
fn restart(timer: &mut Option<Retained<NSTimer>>, seconds: Option<f64>, done: fn()) {
    if let Some(old) = timer.take() {
        old.invalidate();
    }
    *timer = seconds.map(|seconds| {
        let done = RcBlock::new(move |_| done());
        let timer = unsafe { NSTimer::timerWithTimeInterval_repeats_block(seconds, false, &done) };
        // Also while a menu is open.
        unsafe { NSRunLoop::currentRunLoop().addTimer_forMode(&timer, NSRunLoopCommonModes) };
        timer
    });
}

#[derive(Default)]
struct Carbon {
    /// The hotkeys as registered, by place in [`Slot::ALL`].
    held: [Option<(Ref, Hotkey)>; Slot::ALL.len()],
    repeating: Option<Repeating>,
}

impl Registrar for Carbon {
    /// The state of the whole keyboard may need a permission. The settings
    /// window gives the hotkeys back once the key is up instead.
    fn is_down(&self, _vk: u16) -> bool {
        false
    }

    fn register(&mut self, id: usize, hotkey: Hotkey) -> bool {
        let used = keys::carbon(hotkey).is_none_or(|wanted| symbolic().contains(&wanted));
        let held = if used { None } else { register(hotkey, id as u32, 0) };
        self.held[id] = held.map(|held| (held, hotkey));
        held.is_some()
    }

    fn unregister(&mut self, id: usize) {
        self.repeating.take_if(|r| r.slot == Slot::ALL[id]);
        if let Some((held, _)) = self.held[id].take() {
            unsafe { UnregisterEventHotKey(held) };
        }
    }
}

fn register(hotkey: Hotkey, id: u32, options: u32) -> Option<Ref> {
    let (code, modifiers) = keys::carbon(hotkey)?;
    let id = EventHotKeyId { signature: SIGNATURE, id };
    let mut out = null_mut();
    let status = unsafe {
        RegisterEventHotKey(code, modifiers, id, GetApplicationEventTarget(), options, &mut out)
    };
    (status == 0 && !out.is_null()).then_some(out)
}

unsafe extern "C-unwind" fn on_hotkey(_: Ref, event: Ref, _: *mut c_void) -> i32 {
    let mut id = EventHotKeyId { signature: 0, id: 0 };
    let status = unsafe {
        GetEventParameter(
            event,
            PARAM_DIRECT_OBJECT,
            TYPE_HOT_KEY_ID,
            null_mut(),
            size_of::<EventHotKeyId>(),
            null_mut(),
            (&raw mut id).cast(),
        )
    };
    if status == 0
        && id.signature == SIGNATURE
        && let Some(&slot) = Slot::ALL.get(id.id as usize)
    {
        match unsafe { GetEventKind(event) } {
            HOT_KEY_PRESSED => app::hotkey(slot),
            HOT_KEY_RELEASED => app::hotkey_released(slot),
            _ => {}
        }
    }
    status
}

/// Whether macOS itself uses the hotkey, a program holds it for itself
/// alone, or this Mac cannot have it. macOS does not tell of programs that
/// share it.
pub fn taken(hotkey: Hotkey) -> bool {
    let Some(wanted) = keys::carbon(hotkey) else {
        return true;
    };
    if symbolic().contains(&wanted) {
        return true;
    }
    match register(hotkey, 0, EXCLUSIVE) {
        Some(held) => {
            unsafe { UnregisterEventHotKey(held) };
            false
        }
        None => true,
    }
}

/// The key codes and modifiers of the shortcuts turned on in the Keyboard
/// settings.
fn symbolic() -> Vec<(u32, u32)> {
    let mut list = null_mut();
    let status = unsafe { CopySymbolicHotKeys(&mut list) };
    let Some(list) = std::ptr::NonNull::new(list).filter(|_| status == 0) else {
        return Vec::new();
    };
    // Documented as an array of dictionaries with text keys, to be released.
    let list = unsafe { CFRetained::from_raw(list) };
    let list = unsafe { list.cast_unchecked::<CFDictionary<CFString, CFType>>() };
    list.iter().filter_map(|hotkey| read_symbolic(&hotkey)).collect()
}

fn read_symbolic(hotkey: &CFDictionary<CFString, CFType>) -> Option<(u32, u32)> {
    let get = |name| hotkey.get(&CFString::from_static_str(name));
    let number = |name| get(name)?.downcast::<CFNumber>().ok()?.as_i64();
    let on = get("kHISymbolicHotKeyEnabled")?.downcast::<CFBoolean>().ok()?.as_bool();
    let code = u32::try_from(number("kHISymbolicHotKeyCode")?).ok()?;
    let modifiers = number("kHISymbolicHotKeyModifiers")? as u32;
    if on { keys::symbolic(code, modifiers) } else { None }
}
