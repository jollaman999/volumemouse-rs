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

    /// Moves the volume `notches` steps of `step` percent, up when
    /// positive. Going up unmutes, as the volume keys do; reaching 0 does
    /// not mute. Asks for the default device each time, so a change of
    /// output device needs no handling.
    pub fn step(&self, notches: i32, step: u32) -> Result<Level> {
        unsafe {
            let device = self.devices.GetDefaultAudioEndpoint(eRender, eConsole)?;
            let volume: IAudioEndpointVolume = device.Activate(CLSCTX_ALL, None)?;
            let now = volume.GetMasterVolumeLevelScalar()?;
            let to = wheel::next_level(now, notches, step);
            if to != now {
                volume.SetMasterVolumeLevelScalar(to, std::ptr::null())?;
            }
            let mut muted = volume.GetMute()?.as_bool();
            if muted && notches > 0 {
                volume.SetMute(false, std::ptr::null())?;
                muted = false;
            }
            Ok(Level {
                percent: wheel::percent(to),
                muted,
            })
        }
    }
}
