//! The default output device's master volume through Core Audio.

use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{IMMDeviceEnumerator, MMDeviceEnumerator, eConsole, eRender};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance};
use windows::core::Result;

use crate::wheel;

pub struct Audio {
    devices: IMMDeviceEnumerator,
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
        Ok(Self { devices })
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
    /// positive. Leaves the mute as it is.
    pub fn step(&self, notches: i32, step: u32) -> Result<Level> {
        let volume = self.volume()?;
        unsafe {
            let now = volume.GetMasterVolumeLevelScalar()?;
            let to = wheel::next_level(now, notches, step);
            if to != now {
                volume.SetMasterVolumeLevelScalar(to, std::ptr::null())?;
            }
            Ok(Level {
                percent: wheel::percent(to),
                muted: volume.GetMute()?.as_bool(),
            })
        }
    }

    /// Sets the volume to `percent`. Leaves the mute as it is.
    pub fn set(&self, percent: u32) -> Result<Level> {
        let percent = percent.min(100);
        let volume = self.volume()?;
        unsafe {
            volume.SetMasterVolumeLevelScalar(percent as f32 / 100.0, std::ptr::null())?;
            Ok(Level {
                percent,
                muted: volume.GetMute()?.as_bool(),
            })
        }
    }

    /// Mutes, or unmutes when muted.
    pub fn toggle_mute(&self) -> Result<Level> {
        let volume = self.volume()?;
        unsafe {
            let muted = !volume.GetMute()?.as_bool();
            volume.SetMute(muted, std::ptr::null())?;
            Ok(Level {
                percent: wheel::percent(volume.GetMasterVolumeLevelScalar()?),
                muted,
            })
        }
    }
}
