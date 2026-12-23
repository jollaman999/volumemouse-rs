//! The volume, mute and choice of audio devices through Core Audio.

use std::ffi::c_void;
use std::ptr::NonNull;
use std::sync::Mutex;
use std::time::Instant;

use objc2_core_audio::{
    AudioObjectAddPropertyListener,
    AudioObjectGetPropertyData, AudioObjectGetPropertyDataSize, AudioObjectID,
    AudioObjectPropertyAddress, AudioObjectPropertyScope, AudioObjectPropertySelector,
    AudioObjectIsPropertySettable, AudioObjectSetPropertyData, kAudioDevicePropertyDeviceCanBeDefaultDevice,
    kAudioDevicePropertyDeviceUID, kAudioDevicePropertyMute, kAudioHardwarePropertyDefaultInputDevice,
    kAudioHardwarePropertyDefaultOutputDevice, kAudioHardwarePropertyDevices,
    kAudioObjectPropertyElementMain, kAudioObjectPropertyName, kAudioObjectPropertyScopeGlobal,
    kAudioObjectPropertyScopeInput, kAudioObjectPropertyScopeOutput, kAudioObjectSystemObject,
};
use objc2_core_foundation::{CFRetained, CFString};

use super::volume::{Devices, Level};
use crate::outputs::{Output, Outputs};
use crate::wheel;

const SYSTEM: AudioObjectID = kAudioObjectSystemObject as AudioObjectID;
const GLOBAL: AudioObjectPropertyScope = kAudioObjectPropertyScopeGlobal;
const INPUT: AudioObjectPropertyScope = kAudioObjectPropertyScopeInput;
const OUTPUT: AudioObjectPropertyScope = kAudioObjectPropertyScopeOutput;
/// A device as a whole, not one channel.
const MAIN: u32 = kAudioObjectPropertyElementMain;
/// More channels than this are not looked for.
const MOST_CHANNELS: u32 = 32;

/// The volume the Sound settings show, of all channels together:
/// kAudioHardwareServiceDeviceProperty_VirtualMainVolume, of AudioToolbox.
const MAIN_VOLUME: AudioObjectPropertySelector = u32::from_be_bytes(*b"vmvc");

/// The devices that had their mute taken off, noted on Core Audio's own
/// thread.
static UNMUTED: Mutex<Vec<AudioObjectID>> = Mutex::new(Vec::new());

/// Core Audio's devices.
pub struct CoreAudio {
    started: Instant,
}

impl CoreAudio {
    pub fn new() -> Self {
        Self { started: Instant::now() }
    }
}

impl Devices for CoreAudio {
    fn output(&self) -> Option<u32> {
        default_device(kAudioHardwarePropertyDefaultOutputDevice)
    }

    fn uid(&self, device: u32) -> Option<String> {
        text(device, kAudioDevicePropertyDeviceUID)
    }

    fn volume(&self, device: u32) -> Option<f32> {
        get(device, MAIN_VOLUME, OUTPUT)
    }

    fn set_volume(&self, device: u32, level: f32) -> Option<()> {
        set(device, MAIN_VOLUME, OUTPUT, level)
    }

    fn muted(&self, device: u32) -> Option<bool> {
        is_muted(device, OUTPUT, MAIN)
    }

    fn set_muted(&self, device: u32, on: bool) -> Option<()> {
        set_mute(device, OUTPUT, MAIN, on)
    }

    fn can_mute(&self, device: u32) -> bool {
        can_mute(device, OUTPUT, MAIN)
    }

    fn watch_mute(&self, device: u32) {
        let address = mute(OUTPUT, MAIN);
        // Ends with the device. One without a mute is refused.
        unsafe {
            AudioObjectAddPropertyListener(
                device,
                NonNull::from(&address),
                Some(mute_changed),
                std::ptr::null_mut(),
            )
        };
    }

    fn unmuted(&self) -> Vec<u32> {
        UNMUTED.lock().map(|mut unmuted| std::mem::take(&mut *unmuted)).unwrap_or_default()
    }

    fn now(&self) -> u64 {
        self.started.elapsed().as_millis() as u64
    }
}

unsafe extern "C-unwind" fn mute_changed(
    device: AudioObjectID,
    _: u32,
    _: NonNull<AudioObjectPropertyAddress>,
    _: *mut c_void,
) -> i32 {
    if is_muted(device, OUTPUT, MAIN) == Some(false)
        && let Ok(mut unmuted) = UNMUTED.lock()
        && !unmuted.contains(&device)
    {
        unmuted.push(device);
    }
    0
}

/// The devices the user can choose for output, by Core Audio's ids.
pub fn outputs() -> Outputs {
    let list = devices().into_iter().filter_map(|id| {
        let usable: u32 = get(id, kAudioDevicePropertyDeviceCanBeDefaultDevice, OUTPUT)?;
        let name = (usable != 0).then(|| text(id, kAudioObjectPropertyName))??;
        Some(Output { id: id.to_string(), name })
    });
    let current = default_device(kAudioHardwarePropertyDefaultOutputDevice);
    Outputs { list: list.collect(), current: current.map(|id| id.to_string()) }
}

/// Makes an output device the default one.
pub fn use_output(id: &str) -> Option<()> {
    set(SYSTEM, kAudioHardwarePropertyDefaultOutputDevice, GLOBAL, id.parse::<AudioObjectID>().ok()?)
}

/// Mutes the default input device, or unmutes it when muted: as a whole,
/// or each channel where only those can be muted. None without an input
/// device, Some(None) for one that cannot be muted. The percent is that of
/// its input volume, 100 without one.
pub fn toggle_microphone() -> Option<Option<Level>> {
    default_device(kAudioHardwarePropertyDefaultInputDevice).map(toggle_input)
}

fn toggle_input(device: AudioObjectID) -> Option<Level> {
    let elements: Vec<u32> = if can_mute(device, INPUT, MAIN) {
        vec![MAIN]
    } else {
        (1..=MOST_CHANNELS).filter(|&channel| can_mute(device, INPUT, channel)).collect()
    };
    if elements.is_empty() {
        return None;
    }
    let muted = !elements.iter().all(|&e| is_muted(device, INPUT, e) == Some(true));
    for &element in &elements {
        set_mute(device, INPUT, element, muted)?;
    }
    let percent = wheel::percent(get(device, MAIN_VOLUME, INPUT).unwrap_or(1.0));
    Some(Level { percent, muted })
}

fn default_device(which: AudioObjectPropertySelector) -> Option<AudioObjectID> {
    get(SYSTEM, which, GLOBAL).filter(|&id| id != 0)
}

/// `element` is a channel, from 1, or [`MAIN`].
fn is_muted(device: AudioObjectID, scope: AudioObjectPropertyScope, element: u32) -> Option<bool> {
    get_at::<u32>(device, mute(scope, element)).map(|v| v != 0)
}

fn set_mute(device: AudioObjectID, scope: AudioObjectPropertyScope, element: u32, on: bool) -> Option<()> {
    set_at(device, mute(scope, element), u32::from(on))
}

/// Some devices show a mute that cannot be changed.
fn can_mute(device: AudioObjectID, scope: AudioObjectPropertyScope, element: u32) -> bool {
    let (address, mut settable) = (mute(scope, element), 0);
    let status = unsafe {
        AudioObjectIsPropertySettable(device, NonNull::from(&address), NonNull::from(&mut settable))
    };
    status == 0 && settable != 0
}

fn mute(scope: AudioObjectPropertyScope, element: u32) -> AudioObjectPropertyAddress {
    AudioObjectPropertyAddress { mElement: element, ..address(kAudioDevicePropertyMute, scope) }
}

/// A property that is a text.
fn text(device: AudioObjectID, selector: AudioObjectPropertySelector) -> Option<String> {
    let text: *mut CFString = get(device, selector, GLOBAL)?;
    // The caller is to release it.
    Some(unsafe { CFRetained::from_raw(NonNull::new(text)?) }.to_string())
}

fn devices() -> Vec<AudioObjectID> {
    let address = address(kAudioHardwarePropertyDevices, GLOBAL);
    let at = NonNull::from(&address);
    let mut size = 0;
    let status = unsafe {
        AudioObjectGetPropertyDataSize(SYSTEM, at, 0, std::ptr::null(), NonNull::from(&mut size))
    };
    if status != 0 || size == 0 {
        return Vec::new();
    }
    let mut ids: Vec<AudioObjectID> = vec![0; size as usize / size_of::<AudioObjectID>()];
    let data = NonNull::from(ids.as_mut_slice()).cast::<c_void>();
    let status = unsafe {
        AudioObjectGetPropertyData(SYSTEM, at, 0, std::ptr::null(), NonNull::from(&mut size), data)
    };
    ids.truncate(if status == 0 { size as usize / size_of::<AudioObjectID>() } else { 0 });
    ids
}

fn address(selector: AudioObjectPropertySelector, scope: AudioObjectPropertyScope) -> AudioObjectPropertyAddress {
    AudioObjectPropertyAddress {
        mSelector: selector,
        mScope: scope,
        mElement: MAIN,
    }
}

/// What a property can be read into and set from.
trait Plain: Copy {
    const EMPTY: Self;
}

impl Plain for u32 {
    const EMPTY: Self = 0;
}

impl Plain for f32 {
    const EMPTY: Self = 0.0;
}

impl Plain for *mut CFString {
    const EMPTY: Self = std::ptr::null_mut();
}

/// None when the object does not have the property.
fn get<T: Plain>(object: AudioObjectID, selector: AudioObjectPropertySelector, scope: AudioObjectPropertyScope) -> Option<T> {
    get_at(object, address(selector, scope))
}

fn get_at<T: Plain>(object: AudioObjectID, address: AudioObjectPropertyAddress) -> Option<T> {
    let mut value = T::EMPTY;
    let mut size = size_of::<T>() as u32;
    let status = unsafe {
        AudioObjectGetPropertyData(
            object,
            NonNull::from(&address),
            0,
            std::ptr::null(),
            NonNull::from(&mut size),
            NonNull::from(&mut value).cast(),
        )
    };
    (status == 0 && size as usize == size_of::<T>()).then_some(value)
}

/// None when it cannot be set.
fn set<T: Plain>(object: AudioObjectID, selector: AudioObjectPropertySelector, scope: AudioObjectPropertyScope, value: T) -> Option<()> {
    set_at(object, address(selector, scope), value)
}

fn set_at<T: Plain>(object: AudioObjectID, address: AudioObjectPropertyAddress, value: T) -> Option<()> {
    let status = unsafe {
        AudioObjectSetPropertyData(
            object,
            NonNull::from(&address),
            0,
            std::ptr::null(),
            size_of::<T>() as u32,
            NonNull::from(&value).cast(),
        )
    };
    (status == 0).then_some(())
}
