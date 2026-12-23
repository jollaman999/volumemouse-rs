//! The list of output devices, the switch to another one and the default
//! microphone's mute.

use std::ffi::c_void;

use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{
    DEVICE_STATE_ACTIVE, EDataFlow, ERole, IMMDevice, IMMDeviceEnumerator, MMDeviceEnumerator,
    eCapture, eCommunications, eConsole, eMultimedia, eRender,
};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance, CoTaskMemFree, STGM_READ};
use windows::core::{GUID, HRESULT, HSTRING, IUnknown, IUnknown_Vtbl, Interface, PCWSTR, Result};

use super::audio::Level;
use crate::outputs::{Output, Outputs, Roles};
use crate::wheel;

/// PKEY_Device_FriendlyName, the name Windows shows.
const FRIENDLY_NAME: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0),
    pid: 14,
};

/// What Windows' own sound settings use to choose the default device. It
/// is not documented: Windows has no public call for that.
const POLICY_CONFIG: GUID = GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);

#[repr(transparent)]
#[derive(Clone)]
struct PolicyConfig(IUnknown);

unsafe impl Interface for PolicyConfig {
    type Vtable = PolicyConfigVtbl;
    const IID: GUID = GUID::from_u128(0xf8679f50_850a_41cf_9c72_430f290290c8);
}

#[repr(C)]
struct PolicyConfigVtbl {
    base: IUnknown_Vtbl,
    /// Formats, periods, share mode and properties.
    others: [usize; 10],
    set_default_endpoint: unsafe extern "system" fn(*mut c_void, PCWSTR, ERole) -> HRESULT,
}

impl PolicyConfig {
    unsafe fn set_default(&self, id: &HSTRING, role: ERole) -> Result<()> {
        let call = self.vtable().set_default_endpoint;
        unsafe { call(self.as_raw(), PCWSTR(id.as_ptr()), role).ok() }
    }
}

/// The devices that can be used now, by the names Windows shows.
pub fn outputs() -> Result<Outputs> {
    unsafe {
        let devices = enumerator()?;
        let all = devices.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)?;
        // One just unplugged, say, is left out.
        let list = (0..all.GetCount()?).filter_map(|i| output(&all.Item(i).ok()?).ok()).collect();
        Ok(Outputs { list, current: default_id(&devices, eRender, eConsole) })
    }
}

unsafe fn output(device: &IMMDevice) -> Result<Output> {
    unsafe {
        let name = device.OpenPropertyStore(STGM_READ)?.GetValue(&FRIENDLY_NAME)?;
        Ok(Output { id: id(device)?, name: name.to_string() })
    }
}

/// The default devices of Windows, in the order of [`Roles`].
const ROLES: [ERole; 3] = [eConsole, eMultimedia, eCommunications];

/// Makes an output device the default one. True when it then is for sounds,
/// whatever the calls said.
pub fn set_default(id: &str, roles: &mut Roles) -> bool {
    let Ok(devices) = enumerator() else {
        return false;
    };
    let now = || ROLES.map(|role| default_id(&devices, eRender, role));
    let before = now();
    let moving = roles.moving(&before);
    let done = |now: &[Option<String>; 3], i: usize| !moving[i] || now[i].as_deref() == Some(id);
    if (0..3).all(|i| done(&before, i)) {
        return true;
    }
    let to = HSTRING::from(id);
    unsafe {
        if let Ok(policy) = CoCreateInstance::<_, PolicyConfig>(&POLICY_CONFIG, None, CLSCTX_ALL) {
            for i in (0..3).filter(|&i| !done(&before, i)) {
                let _ = policy.set_default(&to, ROLES[i]);
            }
        }
    }
    let after = now();
    roles.moved(id, moving[2], &after);
    after[0].as_deref() == Some(id)
}

/// Mutes the default microphone, or unmutes it when muted.
pub fn toggle_mic_mute() -> Result<Level> {
    unsafe {
        let device = enumerator()?.GetDefaultAudioEndpoint(eCapture, eConsole)?;
        let volume: IAudioEndpointVolume = device.Activate(CLSCTX_ALL, None)?;
        let muted = !volume.GetMute()?.as_bool();
        volume.SetMute(muted, std::ptr::null())?;
        Ok(Level { percent: wheel::percent(volume.GetMasterVolumeLevelScalar()?), muted })
    }
}

fn enumerator() -> Result<IMMDeviceEnumerator> {
    unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
}

fn default_id(devices: &IMMDeviceEnumerator, flow: EDataFlow, role: ERole) -> Option<String> {
    unsafe { id(&devices.GetDefaultAudioEndpoint(flow, role).ok()?).ok() }
}

unsafe fn id(device: &IMMDevice) -> Result<String> {
    unsafe {
        let raw = device.GetId()?;
        let id = String::from_utf16_lossy(raw.as_wide());
        CoTaskMemFree(Some(raw.0 as *const c_void));
        Ok(id)
    }
}
