//! The default output device's master volume through Core Audio.

use std::cell::Cell;

use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{IMMDeviceEnumerator, MMDeviceEnumerator, eConsole, eRender};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance};
use windows::core::Result;

use crate::wheel::{self, Mute};

pub struct Audio {
    devices: IMMDeviceEnumerator,
    /// Whether the mute came from the volume reaching 0.
    muted_by_zero: Cell<bool>,
}

/// The volume after a change, as the OSD shows it.
pub struct Level {
    pub percent: u32,
    pub muted: bool,
}

impl Audio {
    /// Needs COM initialised on this thread.
    pub fn new() -> Result<Self> {
        let devices = unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)? };
        Ok(Self { devices, muted_by_zero: Cell::new(false) })
    }

    /// The default output device's volume. Asked for each time, so a
    /// change of output device needs no handling.
    fn volume(&self) -> Result<IAudioEndpointVolume> {
        unsafe {
            let device = self.devices.GetDefaultAudioEndpoint(eRender, eConsole)?;
            device.Activate(CLSCTX_ALL, None)
        }
    }

    /// Moves the volume `notches` steps of `step` percent, up when
    /// positive. The mute follows [`wheel::next_mute`].
    pub fn step(&self, notches: i32, step: u32, keep_mute: bool) -> Result<Level> {
        let volume = self.volume()?;
        let now = unsafe { volume.GetMasterVolumeLevelScalar()? };
        let to = wheel::next_level(now, notches, step);
        self.change(&volume, now, to, notches > 0, keep_mute)
    }

    /// Sets the volume to `percent`. The mute follows [`wheel::next_mute`].
    pub fn set(&self, percent: u32, keep_mute: bool) -> Result<Level> {
        let volume = self.volume()?;
        let now = unsafe { volume.GetMasterVolumeLevelScalar()? };
        let to = percent.min(100) as f32 / 100.0;
        self.change(&volume, now, to, percent > wheel::percent(now), keep_mute)
    }

    /// Mutes, or unmutes when muted.
    pub fn toggle_mute(&self) -> Result<Level> {
        let volume = self.volume()?;
        unsafe {
            let muted = !volume.GetMute()?.as_bool();
            volume.SetMute(muted, std::ptr::null())?;
            self.muted_by_zero.set(false);
            Ok(Level {
                percent: wheel::percent(volume.GetMasterVolumeLevelScalar()?),
                muted,
            })
        }
    }

    fn change(&self, volume: &IAudioEndpointVolume, now: f32, to: f32, up: bool, keep_mute: bool) -> Result<Level> {
        let percent = wheel::percent(to);
        unsafe {
            if to != now {
                volume.SetMasterVolumeLevelScalar(to, std::ptr::null())?;
            }
            let on = volume.GetMute()?.as_bool();
            let mute = Mute { on, by_zero: self.muted_by_zero.get() };
            let next = wheel::next_mute(mute, wheel::percent(now), percent, up, keep_mute);
            if next.on != on {
                volume.SetMute(next.on, std::ptr::null())?;
            }
            self.muted_by_zero.set(next.by_zero);
            Ok(Level { percent, muted: next.on })
        }
    }
}
