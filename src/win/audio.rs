//! The default output device's master volume through Core Audio.

use std::cell::RefCell;
use std::ffi::c_void;
use std::sync::atomic::{AtomicIsize, Ordering};

use windows::Win32::Foundation::{E_NOINTERFACE, E_POINTER, HWND, LPARAM, S_OK, WPARAM};
use windows::Win32::Media::Audio::Endpoints::{
    IAudioEndpointVolume, IAudioEndpointVolumeCallback, IAudioEndpointVolumeCallback_Vtbl,
};
use windows::Win32::Media::Audio::{
    AUDIO_VOLUME_NOTIFICATION_DATA, IMMDeviceEnumerator, MMDeviceEnumerator, eConsole, eRender,
};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance, CoTaskMemFree};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};
use windows::core::{GUID, HRESULT, HSTRING, IUnknown, IUnknown_Vtbl, Interface, Result};

pub use crate::watch::Level;
use crate::config::Settings;
use crate::watch::{self, Watch};
use crate::wheel::{self, Mute, ZeroMutes};

/// Posted when another program changed the volume: the level's f32 bits
/// in wParam; in lParam 1 for the mute and 2 for a device that is not in
/// use, one of `Audio::aside`.
pub const WM_VOLUME: u32 = WM_APP + 2;

/// Marks this program's own changes in the notifications.
const OURS: GUID = GUID::from_u128(0x6f0c52a4_0f0e_4c0b_9d3b_7a1c5e2f8b64);

pub struct Audio {
    devices: IMMDeviceEnumerator,
    output: RefCell<Option<Output>>,
    /// The devices muted by reaching 0.
    muted_by_zero: RefCell<ZeroMutes<Vec<u16>>>,
    /// Those of them no longer in use, watched on: a mute someone takes
    /// off is not of reaching 0 any more when it comes back.
    aside: RefCell<Vec<Output>>,
}

/// The output device in use, watched for changes by others.
struct Output {
    id: Vec<u16>,
    volume: IAudioEndpointVolume,
    watch: Watch,
    callback: &'static Callback,
    /// When something else last took the mute off.
    unmuted: Option<u32>,
}

impl Audio {
    /// Needs COM initialised on this thread. `hwnd` gets [`WM_VOLUME`].
    pub fn new(hwnd: HWND) -> Result<Self> {
        NOTIFY.store(hwnd.0 as isize, Ordering::Relaxed);
        let devices = unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)? };
        let audio = Self {
            devices,
            output: RefCell::new(None),
            muted_by_zero: RefCell::default(),
            aside: RefCell::default(),
        };
        // From now on, so the first wheel turn already knows the level
        // before it. Without a device yet, the next use tries again.
        let _ = audio.with(|_| Ok(()));
        Ok(audio)
    }

    /// Runs `f` on the default output device. Looked up each time, so a
    /// change of output device needs no handling.
    fn with<R>(&self, f: impl FnOnce(&mut Output) -> Result<R>) -> Result<R> {
        let mut output = self.output.borrow_mut();
        let result = (|| unsafe {
            let device = self.devices.GetDefaultAudioEndpoint(eRender, eConsole)?;
            let raw = device.GetId()?;
            let id = raw.as_wide().to_vec();
            CoTaskMemFree(Some(raw.0 as *const c_void));
            if output.as_ref().is_none_or(|o| o.id != id) {
                if let Some(o) = output.take() {
                    self.settle(&o, None);
                }
                let o = self.open(id, &IN_USE)?;
                if !o.level()?.muted {
                    self.muted_by_zero.borrow_mut().set(&o.id, false);
                }
                self.watch_aside(&o.id);
                *output = Some(o);
            }
            f(output.as_mut().expect("set above"))
        })();
        if result.is_err() {
            // Such as after the audio service restarted: opened anew.
            *output = None;
            self.aside.borrow_mut().clear();
        }
        result
    }

    /// Watches the devices muted by reaching 0 that are not `in_use`, also
    /// again after the audio service restarted. One that is unplugged keeps
    /// its mark.
    fn watch_aside(&self, in_use: &Vec<u16>) {
        self.heard_aside();
        {
            let mut aside = self.aside.borrow_mut();
            aside.retain(|o| o.id != *in_use);
            for id in self.muted_by_zero.borrow().ids() {
                if id != in_use
                    && aside.iter().all(|o| o.id != *id)
                    && let Ok(o) = self.open(id.clone(), &ASIDE)
                {
                    aside.push(o);
                }
            }
        }
        // Taken off just before it was watched.
        self.heard_aside();
    }

    fn open(&self, id: Vec<u16>, callback: &'static Callback) -> Result<Output> {
        unsafe {
            let device = self.devices.GetDevice(&HSTRING::from_wide(&id))?;
            Output::new(id, device.Activate(CLSCTX_ALL, None)?, callback)
        }
    }

    /// Something else changed a device put aside. One that cannot be read,
    /// as when unplugged, tells nothing of its mute.
    pub fn heard_aside(&self) {
        self.aside.borrow_mut().retain(|o| match o.level() {
            Ok(level) if !level.muted => {
                self.muted_by_zero.borrow_mut().set(&o.id, false);
                false
            }
            level => level.is_ok(),
        });
    }

    /// Drops the mark of a mute by reaching 0 when something else took that
    /// mute off meanwhile. Windows answering the wheel turn at `turn` does
    /// not count.
    fn settle(&self, o: &Output, turn: Option<u32>) {
        let answer = |at: u32| turn.is_some_and(|turn| watch::since(at, turn).is_some());
        if o.unmuted.is_some_and(|at| !answer(at)) {
            self.muted_by_zero.borrow_mut().set(&o.id, false);
        }
    }

    /// Moves the volume `notches` of the settings' steps, up when positive,
    /// for a wheel turn or a hotkey at `time`. The mute follows
    /// [`wheel::next_mute`], and the maximum [`wheel::capped`]. `taskbar`
    /// when the wheel turned there, where Windows may answer the same turn;
    /// that is undone, also for a turn short of a whole notch.
    pub fn step(&self, notches: i32, settings: &Settings, taskbar: bool, time: u32) -> Result<Level> {
        self.with(|o| {
            self.settle(o, taskbar.then_some(time));
            o.unmuted = None;
            let now = if taskbar {
                o.watch.turn(time)
            } else {
                o.watch.release();
                o.level()?
            };
            if notches == 0 {
                return o.set(now);
            }
            let to = wheel::percent(wheel::next_level(now.percent as f32 / 100.0, notches, settings.step));
            self.change(o, now, to, notches > 0, settings)
        })
    }

    /// Sets the volume to `percent`. The mute and the maximum are as for
    /// [`Audio::step`].
    pub fn set(&self, percent: u32, settings: &Settings) -> Result<Level> {
        self.with(|o| {
            self.settle(o, None);
            o.unmuted = None;
            o.watch.release();
            let now = o.level()?;
            let to = percent.min(100);
            self.change(o, now, to, to > now.percent, settings)
        })
    }

    /// Mutes, or unmutes when muted.
    pub fn toggle_mute(&self) -> Result<Level> {
        self.with(|o| {
            o.watch.release();
            let now = o.level()?;
            self.muted_by_zero.borrow_mut().set(&o.id, false);
            o.unmuted = None;
            o.set(Level { muted: !now.muted, ..now })
        })
    }

    /// Another program set `level` at `time`. Puts the volume back when
    /// that was Windows answering a wheel turn.
    pub fn heard(&self, level: Level, time: u32) {
        if let Some(o) = self.output.borrow_mut().as_mut() {
            if let Some(back) = o.watch.heard(level, time) {
                let _ = o.set(back);
            } else if !level.muted {
                o.unmuted = Some(time);
            }
        }
    }

    fn change(&self, o: &mut Output, now: Level, to: u32, up: bool, settings: &Settings) -> Result<Level> {
        let mut zero = self.muted_by_zero.borrow_mut();
        let to = wheel::capped(now.percent, to, settings.max_volume);
        let mute = Mute { on: now.muted, by_zero: zero.has(&o.id) };
        let next = wheel::next_mute(mute, now.percent, to, up, settings.keep_mute);
        let level = o.set(Level { percent: to, muted: next.on })?;
        zero.set(&o.id, next.by_zero);
        Ok(level)
    }
}

impl Output {
    /// `callback` hears of changes, [`IN_USE`] or [`ASIDE`].
    fn new(id: Vec<u16>, volume: IAudioEndpointVolume, callback: &'static Callback) -> Result<Self> {
        unsafe { volume.RegisterControlChangeNotify(&callback.interface())? };
        let watch = Watch::new(level(&volume)?);
        Ok(Self { id, volume, watch, callback, unmuted: None })
    }

    fn level(&self) -> Result<Level> {
        level(&self.volume)
    }

    /// Sets what differs from `to`.
    fn set(&mut self, to: Level) -> Result<Level> {
        let now = self.level()?;
        unsafe {
            // Muting first and unmuting last keeps a muted change silent.
            if to.muted && !now.muted {
                self.volume.SetMute(true, &OURS)?;
            }
            if to.percent != now.percent {
                self.volume.SetMasterVolumeLevelScalar(to.percent as f32 / 100.0, &OURS)?;
            }
            if !to.muted && now.muted {
                self.volume.SetMute(false, &OURS)?;
            }
        }
        self.watch.set(to);
        Ok(to)
    }
}

impl Drop for Output {
    fn drop(&mut self) {
        let _ = unsafe { self.volume.UnregisterControlChangeNotify(&self.callback.interface()) };
    }
}

fn level(volume: &IAudioEndpointVolume) -> Result<Level> {
    unsafe {
        Ok(Level {
            percent: wheel::percent(volume.GetMasterVolumeLevelScalar()?),
            muted: volume.GetMute()?.as_bool(),
        })
    }
}

/// The window that gets [`WM_VOLUME`].
static NOTIFY: AtomicIsize = AtomicIsize::new(0);

/// A notification object, there for the whole run and never freed, so it
/// counts no references. The number goes into lParam.
#[repr(C)]
struct Callback(&'static IAudioEndpointVolumeCallback_Vtbl, isize);

static IN_USE: Callback = Callback(&VTABLE, 0);
static ASIDE: Callback = Callback(&VTABLE, 2);

static VTABLE: IAudioEndpointVolumeCallback_Vtbl = IAudioEndpointVolumeCallback_Vtbl {
    base__: IUnknown_Vtbl { QueryInterface: query, AddRef: count, Release: count },
    OnNotify: on_notify,
};

impl Callback {
    fn interface(&'static self) -> IAudioEndpointVolumeCallback {
        unsafe { IAudioEndpointVolumeCallback::from_raw((&raw const *self) as *mut c_void) }
    }
}

unsafe extern "system" fn query(this: *mut c_void, iid: *const GUID, out: *mut *mut c_void) -> HRESULT {
    if iid.is_null() || out.is_null() {
        return E_POINTER;
    }
    let known = [IUnknown::IID, IAudioEndpointVolumeCallback::IID].contains(unsafe { &*iid });
    unsafe { *out = if known { this } else { std::ptr::null_mut() } };
    if known { S_OK } else { E_NOINTERFACE }
}

unsafe extern "system" fn count(_: *mut c_void) -> u32 {
    1
}

/// Called on a thread of Core Audio, which must not be kept waiting.
unsafe extern "system" fn on_notify(this: *mut c_void, data: *mut AUDIO_VOLUME_NOTIFICATION_DATA) -> HRESULT {
    // The struct is packed on some targets: copied out, not borrowed.
    let (context, level, muted) =
        unsafe { ((*data).guidEventContext, (*data).fMasterVolume, (*data).bMuted.as_bool()) };
    if context != OURS {
        let hwnd = HWND(NOTIFY.load(Ordering::Relaxed) as *mut c_void);
        let wp = WPARAM(level.to_bits() as usize);
        let lp = LPARAM(muted as isize | unsafe { (*this.cast::<Callback>()).1 });
        let _ = unsafe { PostMessageW(Some(hwnd), WM_VOLUME, wp, lp) };
    }
    S_OK
}
