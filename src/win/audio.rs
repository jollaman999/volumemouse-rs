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
    /// positive. Going up unmutes, also at 100, unless `keep_mute`.
    pub fn step(&self, notches: i32, step: u32, keep_mute: bool) -> Result<Level> {
        let volume = self.volume()?;
        let now = unsafe { volume.GetMasterVolumeLevelScalar()? };
        let to = wheel::next_level(now, notches, step);
        apply(&volume, (to != now).then_some(to), notches > 0 && !keep_mute)?;
        level(&volume, wheel::percent(to))
    }

    /// Sets the volume to `percent`. Going up unmutes unless `keep_mute`.
    pub fn set(&self, percent: u32, keep_mute: bool) -> Result<Level> {
        let percent = percent.min(100);
        let volume = self.volume()?;
        let now = wheel::percent(unsafe { volume.GetMasterVolumeLevelScalar()? });
        apply(&volume, Some(percent as f32 / 100.0), percent > now && !keep_mute)?;
        level(&volume, percent)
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

/// Sets the level, if any, and unmutes if asked.
fn apply(volume: &IAudioEndpointVolume, to: Option<f32>, unmute: bool) -> Result<()> {
    unsafe {
        if let Some(to) = to {
            volume.SetMasterVolumeLevelScalar(to, std::ptr::null())?;
        }
        if unmute && volume.GetMute()?.as_bool() {
            volume.SetMute(false, std::ptr::null())?;
        }
    }
    Ok(())
}

/// `percent` with the mute as it now is.
fn level(volume: &IAudioEndpointVolume, percent: u32) -> Result<Level> {
    Ok(Level {
        percent,
        muted: unsafe { volume.GetMute()? }.as_bool(),
    })
}
