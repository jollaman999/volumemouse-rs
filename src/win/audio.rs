//! The default output device's master volume through Core Audio.

use std::cell::{Cell, RefCell};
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
use windows::core::{GUID, HRESULT, IUnknown, IUnknown_Vtbl, Interface, Result};

pub use crate::watch::Level;
use crate::watch::Watch;
use crate::wheel::{self, Mute};

/// Posted when another program changed the volume: the level's f32 bits
/// in wParam, the mute in lParam.
pub const WM_VOLUME: u32 = WM_APP + 2;

/// Marks this program's own changes in the notifications.
const OURS: GUID = GUID::from_u128(0x6f0c52a4_0f0e_4c0b_9d3b_7a1c5e2f8b64);

pub struct Audio {
    devices: IMMDeviceEnumerator,
    output: RefCell<Option<Output>>,
    /// Whether the mute came from the volume reaching 0.
    muted_by_zero: Cell<bool>,
}

/// The output device in use, watched for changes by others.
struct Output {
    id: Vec<u16>,
    volume: IAudioEndpointVolume,
    watch: Watch,
}

impl Audio {
    /// Needs COM initialised on this thread. `hwnd` gets [`WM_VOLUME`].
    pub fn new(hwnd: HWND) -> Result<Self> {
        NOTIFY.store(hwnd.0 as isize, Ordering::Relaxed);
        let devices = unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)? };
        let audio = Self {
            devices,
            output: RefCell::new(None),
            muted_by_zero: Cell::new(false),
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
                *output = None;
                *output = Some(Output::new(id, device.Activate(CLSCTX_ALL, None)?)?);
            }
            f(output.as_mut().expect("set above"))
        })();
        if result.is_err() {
            // Such as after the audio service restarted: opened anew.
            *output = None;
        }
        result
    }

    /// Moves the volume `notches` steps of `step` percent, up when
    /// positive, for a wheel turn at `time`. The mute follows
    /// [`wheel::next_mute`]. `taskbar` when the wheel turned there, where
    /// Windows may answer the same turn; that is undone, also for a turn
    /// short of a whole notch.
    pub fn step(&self, notches: i32, step: u32, keep_mute: bool, taskbar: bool, time: u32) -> Result<Level> {
        self.with(|o| {
            let now = if taskbar {
                o.watch.turn(time)
            } else {
                o.watch.release();
                o.level()?
            };
            if notches == 0 {
                return o.set(now);
            }
            let to = wheel::percent(wheel::next_level(now.percent as f32 / 100.0, notches, step));
            self.change(o, now, to, notches > 0, keep_mute)
        })
    }

    /// Sets the volume to `percent`. The mute follows [`wheel::next_mute`].
    pub fn set(&self, percent: u32, keep_mute: bool) -> Result<Level> {
        self.with(|o| {
            o.watch.release();
            let now = o.level()?;
            let to = percent.min(100);
            self.change(o, now, to, to > now.percent, keep_mute)
        })
    }

    /// Mutes, or unmutes when muted.
    pub fn toggle_mute(&self) -> Result<Level> {
        self.with(|o| {
            o.watch.release();
            let now = o.level()?;
            self.muted_by_zero.set(false);
            o.set(Level { muted: !now.muted, ..now })
        })
    }

    /// Another program set `level` at `time`. Puts the volume back when
    /// that was Windows answering a wheel turn.
    pub fn heard(&self, level: Level, time: u32) {
        if let Some(o) = self.output.borrow_mut().as_mut()
            && let Some(back) = o.watch.heard(level, time)
        {
            let _ = o.set(back);
        }
    }

    fn change(&self, o: &mut Output, now: Level, to: u32, up: bool, keep_mute: bool) -> Result<Level> {
        let mute = Mute { on: now.muted, by_zero: self.muted_by_zero.get() };
        let next = wheel::next_mute(mute, now.percent, to, up, keep_mute);
        let level = o.set(Level { percent: to, muted: next.on })?;
        self.muted_by_zero.set(next.by_zero);
        Ok(level)
    }
}

impl Output {
    fn new(id: Vec<u16>, volume: IAudioEndpointVolume) -> Result<Self> {
        unsafe { volume.RegisterControlChangeNotify(&callback())? };
        let watch = Watch::new(level(&volume)?);
        Ok(Self { id, volume, watch })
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
        let _ = unsafe { self.volume.UnregisterControlChangeNotify(&callback()) };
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

/// The notification object, one for the whole run and never freed, so it
/// counts no references.
#[repr(C)]
struct Callback(&'static IAudioEndpointVolumeCallback_Vtbl);

static CALLBACK: Callback = Callback(&IAudioEndpointVolumeCallback_Vtbl {
    base__: IUnknown_Vtbl { QueryInterface: query, AddRef: count, Release: count },
    OnNotify: on_notify,
});

fn callback() -> IAudioEndpointVolumeCallback {
    unsafe { IAudioEndpointVolumeCallback::from_raw((&raw const CALLBACK) as *mut c_void) }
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
unsafe extern "system" fn on_notify(_: *mut c_void, data: *mut AUDIO_VOLUME_NOTIFICATION_DATA) -> HRESULT {
    // The struct is packed on some targets: copied out, not borrowed.
    let (context, level, muted) =
        unsafe { ((*data).guidEventContext, (*data).fMasterVolume, (*data).bMuted.as_bool()) };
    if context != OURS {
        let hwnd = HWND(NOTIFY.load(Ordering::Relaxed) as *mut c_void);
        let wp = WPARAM(level.to_bits() as usize);
        let _ = unsafe { PostMessageW(Some(hwnd), WM_VOLUME, wp, LPARAM(muted as isize)) };
    }
    S_OK
}
