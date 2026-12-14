//! Reads the G923 through DirectInput in background mode and drives its
//! force feedback. The platform-independent state types live at the top so
//! the mapping code can be unit-tested anywhere.

/// All axes are normalised to -AXIS_MAX..=AXIS_MAX.
pub const AXIS_MAX: i32 = 32767;

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Axis {
    X,
    Y,
    Z,
    Rx,
    Ry,
    Rz,
    Slider0,
    Slider1,
}

impl Axis {
    pub fn parse(s: &str) -> Option<Axis> {
        Some(match s.to_ascii_lowercase().as_str() {
            "x" => Axis::X,
            "y" => Axis::Y,
            "z" => Axis::Z,
            "rx" => Axis::Rx,
            "ry" => Axis::Ry,
            "rz" => Axis::Rz,
            "slider0" => Axis::Slider0,
            "slider1" => Axis::Slider1,
            _ => return None,
        })
    }
}

/// Mirrors the layout of the DirectInput data format defined below
/// (equivalent to DIJOYSTATE with 128 buttons).
#[repr(C)]
#[derive(Copy, Clone, Debug)]
pub struct WheelState {
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub rx: i32,
    pub ry: i32,
    pub rz: i32,
    pub slider: [i32; 2],
    pub pov: [u32; 4],
    pub buttons: [u8; 128],
}

impl Default for WheelState {
    fn default() -> Self {
        WheelState {
            x: 0,
            y: AXIS_MAX,
            z: AXIS_MAX,
            rx: 0,
            ry: 0,
            rz: AXIS_MAX,
            slider: [AXIS_MAX; 2],
            pov: [u32::MAX; 4],
            buttons: [0; 128],
        }
    }
}

impl WheelState {
    pub fn axis(&self, a: Axis) -> i32 {
        match a {
            Axis::X => self.x,
            Axis::Y => self.y,
            Axis::Z => self.z,
            Axis::Rx => self.rx,
            Axis::Ry => self.ry,
            Axis::Rz => self.rz,
            Axis::Slider0 => self.slider[0],
            Axis::Slider1 => self.slider[1],
        }
    }
    pub fn button(&self, i: u8) -> bool {
        self.buttons.get(i as usize).is_some_and(|b| b & 0x80 != 0)
    }
}

#[cfg(windows)]
pub use win::*;

#[cfg(windows)]
mod win {
    use super::*;
    use std::ffi::c_void;
    use std::mem::{offset_of, size_of};
    use windows::Win32::Devices::HumanInterfaceDevice::*;
    use windows::Win32::Foundation::{HINSTANCE, HWND};
    use windows::core::{BOOL, GUID, Interface};

    const DIDFT_OPTIONAL: u32 = 0x8000_0000;
    const INFINITE: u32 = 0xFFFF_FFFF;

    /// One DirectInput device as listed by `--list`.
    #[derive(Clone, Debug)]
    pub struct DeviceInfo {
        pub instance: GUID,
        pub product_name: String,
        pub instance_name: String,
        pub vid: u16,
        pub pid: u16,
    }

    pub struct DirectInput {
        di: IDirectInput8W,
    }

    impl DirectInput {
        pub fn new(hinst: HINSTANCE) -> windows::core::Result<Self> {
            let mut ptr: *mut c_void = std::ptr::null_mut();
            unsafe {
                DirectInput8Create(
                    hinst,
                    DIRECTINPUT_VERSION,
                    &IDirectInput8W::IID,
                    &mut ptr,
                    None,
                )?;
                Ok(DirectInput { di: IDirectInput8W::from_raw(ptr) })
            }
        }

        /// All attached game controllers.
        pub fn list(&self) -> Vec<DeviceInfo> {
            unsafe extern "system" fn cb(inst: *mut DIDEVICEINSTANCEW, ctx: *mut c_void) -> BOOL {
                let out = unsafe { &mut *(ctx as *mut Vec<DeviceInfo>) };
                let inst = unsafe { &*inst };
                // For HID devices the product GUID's first DWORD is PID<<16 | VID.
                let d1 = inst.guidProduct.data1;
                out.push(DeviceInfo {
                    instance: inst.guidInstance,
                    product_name: wstr(&inst.tszProductName),
                    instance_name: wstr(&inst.tszInstanceName),
                    vid: (d1 & 0xFFFF) as u16,
                    pid: (d1 >> 16) as u16,
                });
                BOOL(1) // DIENUM_CONTINUE
            }
            let mut out: Vec<DeviceInfo> = Vec::new();
            unsafe {
                let _ = self.di.EnumDevices(
                    DI8DEVCLASS_GAMECTRL,
                    Some(cb),
                    &mut out as *mut _ as *mut c_void,
                    DIEDFL_ATTACHEDONLY,
                );
            }
            out
        }

        pub fn open(&self, info: &DeviceInfo, hwnd: HWND, want_ffb: bool) -> windows::core::Result<Wheel> {
            let mut dev: Option<IDirectInputDevice8W> = None;
            unsafe {
                self.di.CreateDevice(&info.instance, &mut dev, None)?;
            }
            let dev = dev.ok_or_else(windows::core::Error::empty)?;
            Wheel::init(dev, hwnd, want_ffb)
        }
    }

    fn wstr(s: &[u16]) -> String {
        let n = s.iter().position(|&c| c == 0).unwrap_or(s.len());
        String::from_utf16_lossy(&s[..n])
    }

    // GUIDs referenced by the data format must outlive SetDataFormat.
    static AXIS_GUIDS: [GUID; 7] = [
        GUID_XAxis, GUID_YAxis, GUID_ZAxis, GUID_RxAxis, GUID_RyAxis, GUID_RzAxis, GUID_Slider,
    ];

    /// Builds a data format equivalent to c_dfDIJoystick2's first part
    /// (6 axes, 2 sliders, 4 POVs, 128 buttons) laid out as `WheelState`.
    fn data_format(objs: &mut Vec<DIOBJECTDATAFORMAT>) -> DIDATAFORMAT {
        let axis = DIDFT_OPTIONAL | DIDFT_AXIS | DIDFT_ANYINSTANCE;
        let offs = [
            offset_of!(WheelState, x),
            offset_of!(WheelState, y),
            offset_of!(WheelState, z),
            offset_of!(WheelState, rx),
            offset_of!(WheelState, ry),
            offset_of!(WheelState, rz),
        ];
        for (i, off) in offs.iter().enumerate() {
            objs.push(DIOBJECTDATAFORMAT {
                pguid: &AXIS_GUIDS[i],
                dwOfs: *off as u32,
                dwType: axis,
                dwFlags: DIDOI_ASPECTPOSITION,
            });
        }
        for i in 0..2 {
            objs.push(DIOBJECTDATAFORMAT {
                pguid: &AXIS_GUIDS[6],
                dwOfs: (offset_of!(WheelState, slider) + i * 4) as u32,
                dwType: axis,
                dwFlags: DIDOI_ASPECTPOSITION,
            });
        }
        for i in 0..4 {
            objs.push(DIOBJECTDATAFORMAT {
                pguid: &GUID_POV,
                dwOfs: (offset_of!(WheelState, pov) + i * 4) as u32,
                dwType: DIDFT_OPTIONAL | DIDFT_POV | DIDFT_ANYINSTANCE,
                dwFlags: 0,
            });
        }
        for i in 0..128 {
            objs.push(DIOBJECTDATAFORMAT {
                pguid: std::ptr::null(),
                dwOfs: (offset_of!(WheelState, buttons) + i) as u32,
                dwType: DIDFT_OPTIONAL | DIDFT_BUTTON | DIDFT_ANYINSTANCE,
                dwFlags: 0,
            });
        }
        DIDATAFORMAT {
            dwSize: size_of::<DIDATAFORMAT>() as u32,
            dwObjSize: size_of::<DIOBJECTDATAFORMAT>() as u32,
            dwFlags: DIDF_ABSAXIS,
            dwDataSize: size_of::<WheelState>() as u32,
            dwNumObjs: objs.len() as u32,
            rgodf: objs.as_mut_ptr(),
        }
    }

    pub struct Effects {
        spring: Option<IDirectInputEffect>,
        damper: Option<IDirectInputEffect>,
        rumble: Option<IDirectInputEffect>,
        last_rumble: (u32, u32),
    }

    pub struct Wheel {
        dev: IDirectInputDevice8W,
        pub ffb: Option<Effects>,
        pub buttons: u32,
        pub axes: u32,
    }

    impl Wheel {
        fn init(dev: IDirectInputDevice8W, hwnd: HWND, want_ffb: bool) -> windows::core::Result<Wheel> {
            unsafe {
                let mut objs = Vec::with_capacity(140);
                let mut fmt = data_format(&mut objs);
                dev.SetDataFormat(&mut fmt)?;

                let mut caps = DIDEVCAPS { dwSize: size_of::<DIDEVCAPS>() as u32, ..Default::default() };
                dev.GetCapabilities(&mut caps)?;
                let has_ffb = caps.dwFlags & DIDC_FORCEFEEDBACK != 0;

                // Background mode keeps input flowing while a game has focus.
                // Force feedback requires exclusive access.
                let ffb = want_ffb && has_ffb;
                let level = DISCL_BACKGROUND | if ffb { DISCL_EXCLUSIVE } else { DISCL_NONEXCLUSIVE };
                if dev.SetCooperativeLevel(hwnd, level).is_err() && ffb {
                    // Another app may already hold the wheel exclusively; fall back to input only.
                    dev.SetCooperativeLevel(hwnd, DISCL_BACKGROUND | DISCL_NONEXCLUSIVE)?;
                    return Self::finish(dev, false, caps);
                }
                Self::finish(dev, ffb, caps)
            }
        }

        unsafe fn finish(dev: IDirectInputDevice8W, ffb: bool, caps: DIDEVCAPS) -> windows::core::Result<Wheel> {
            unsafe {
                // Normalise every axis to -AXIS_MAX..AXIS_MAX.
                let mut range = DIPROPRANGE {
                    diph: DIPROPHEADER {
                        dwSize: size_of::<DIPROPRANGE>() as u32,
                        dwHeaderSize: size_of::<DIPROPHEADER>() as u32,
                        dwObj: 0,
                        dwHow: DIPH_DEVICE,
                    },
                    lMin: -AXIS_MAX,
                    lMax: AXIS_MAX,
                };
                let _ = dev.SetProperty(&DIPROP_RANGE, &mut range.diph);
                // Driver deadzone off; we apply our own.
                let mut dz = prop_dword(0);
                let _ = dev.SetProperty(&DIPROP_DEADZONE, &mut dz.diph);
                if ffb {
                    let mut ac = prop_dword(DIPROPAUTOCENTER_OFF);
                    let _ = dev.SetProperty(&DIPROP_AUTOCENTER, &mut ac.diph);
                }
                dev.Acquire()?;
                let mut w = Wheel { dev, ffb: None, buttons: caps.dwButtons, axes: caps.dwAxes };
                if ffb {
                    w.ffb = Some(Effects { spring: None, damper: None, rumble: None, last_rumble: (0, 0) });
                }
                Ok(w)
            }
        }

        /// Read the current state. Re-acquires transparently after focus/USB hiccups.
        pub fn poll(&mut self) -> windows::core::Result<WheelState> {
            let mut s = WheelState::default();
            unsafe {
                let _ = self.dev.Poll();
                let size = size_of::<WheelState>() as u32;
                if let Err(e) = self.dev.GetDeviceState(size, &mut s as *mut _ as *mut c_void) {
                    if e.code() == DIERR_INPUTLOST || e.code() == DIERR_NOTACQUIRED {
                        self.dev.Acquire()?;
                        self.restart_effects();
                        self.dev.GetDeviceState(size, &mut s as *mut _ as *mut c_void)?;
                    } else {
                        return Err(e);
                    }
                }
            }
            Ok(s)
        }

        /// Create and start the spring, damper and rumble effects.
        pub fn start_effects(&mut self, spring: f32, damper: f32, gain: f32) {
            let Some(fx) = self.ffb.as_mut() else { return };
            unsafe {
                let mut gp = prop_dword(pct(gain));
                let _ = self.dev.SetProperty(&DIPROP_FFGAIN, &mut gp.diph);
                if spring > 0.0 {
                    fx.spring = create_condition(&self.dev, &GUID_Spring, spring);
                }
                if damper > 0.0 {
                    fx.damper = create_condition(&self.dev, &GUID_Damper, damper);
                }
                fx.rumble = create_rumble(&self.dev);
            }
            self.restart_effects();
        }

        /// Change spring, damper and overall gain while running.
        pub fn update_conditions(&mut self, spring: f32, damper: f32, gain: f32) {
            let Some(fx) = self.ffb.as_mut() else { return };
            unsafe {
                let mut gp = prop_dword(pct(gain));
                let _ = self.dev.SetProperty(&DIPROP_FFGAIN, &mut gp.diph);
                for (slot, kind, v) in [(&mut fx.spring, &GUID_Spring, spring), (&mut fx.damper, &GUID_Damper, damper)] {
                    match slot {
                        Some(e) if v > 0.0 => set_condition(e, v),
                        Some(e) => {
                            let _ = e.Stop();
                            let _ = e.Unload();
                            *slot = None;
                        }
                        None if v > 0.0 => {
                            *slot = create_condition(&self.dev, kind, v);
                            if let Some(e) = slot {
                                let _ = e.Start(1, 0);
                            }
                        }
                        None => {}
                    }
                }
            }
        }

        fn restart_effects(&mut self) {
            let Some(fx) = self.ffb.as_ref() else { return };
            unsafe {
                let _ = self.dev.SendForceFeedbackCommand(DISFFC_SETACTUATORSON);
                for e in [&fx.spring, &fx.damper, &fx.rumble].into_iter().flatten() {
                    let _ = e.Start(1, 0);
                }
            }
        }

        /// Update the rumble effect from the virtual controller's motor values (0..255 each).
        pub fn set_rumble(&mut self, large: u8, small: u8, gain: f32) {
            let Some(fx) = self.ffb.as_mut() else { return };
            let Some(eff) = fx.rumble.as_ref() else { return };
            let strength = (large.max(small) as f32 / 255.0 * gain.clamp(0.0, 1.0)).clamp(0.0, 1.0);
            let mag = (strength * DI_FFNOMINALMAX as f32) as u32;
            // Heavy motor = slow shake, light motor = fast buzz.
            let period_ms = if large >= small { 70 } else { 25 };
            if (mag, period_ms) == fx.last_rumble {
                return;
            }
            fx.last_rumble = (mag, period_ms);
            let mut periodic = DIPERIODIC { dwMagnitude: mag, lOffset: 0, dwPhase: 0, dwPeriod: period_ms * 1000 };
            let mut axes = [0u32]; // X axis offset
            let mut dir = [0i32];
            let mut e = effect_base(&mut axes, &mut dir);
            e.cbTypeSpecificParams = size_of::<DIPERIODIC>() as u32;
            e.lpvTypeSpecificParams = &mut periodic as *mut _ as *mut c_void;
            unsafe {
                let _ = eff.SetParameters(&mut e, DIEP_TYPESPECIFICPARAMS);
            }
        }

        pub fn stop_effects(&mut self) {
            if let Some(fx) = self.ffb.take() {
                unsafe {
                    for e in [fx.spring, fx.damper, fx.rumble].into_iter().flatten() {
                        let _ = e.Stop();
                        let _ = e.Unload();
                    }
                    let _ = self.dev.SendForceFeedbackCommand(DISFFC_RESET);
                }
            }
        }
    }

    impl Drop for Wheel {
        fn drop(&mut self) {
            self.stop_effects();
            unsafe {
                let _ = self.dev.Unacquire();
            }
        }
    }

    fn pct(f: f32) -> u32 {
        (f.clamp(0.0, 1.0) * DI_FFNOMINALMAX as f32) as u32
    }

    fn prop_dword(v: u32) -> DIPROPDWORD {
        DIPROPDWORD {
            diph: DIPROPHEADER {
                dwSize: size_of::<DIPROPDWORD>() as u32,
                dwHeaderSize: size_of::<DIPROPHEADER>() as u32,
                dwObj: 0,
                dwHow: DIPH_DEVICE,
            },
            dwData: v,
        }
    }

    fn effect_base(axes: &mut [u32; 1], dir: &mut [i32; 1]) -> DIEFFECT {
        DIEFFECT {
            dwSize: size_of::<DIEFFECT>() as u32,
            dwFlags: DIEFF_CARTESIAN | DIEFF_OBJECTOFFSETS,
            dwDuration: INFINITE,
            dwSamplePeriod: 0,
            dwGain: DI_FFNOMINALMAX,
            dwTriggerButton: DIEB_NOTRIGGER,
            dwTriggerRepeatInterval: 0,
            cAxes: 1,
            rgdwAxes: axes.as_mut_ptr(),
            rglDirection: dir.as_mut_ptr(),
            lpEnvelope: std::ptr::null_mut(),
            cbTypeSpecificParams: 0,
            lpvTypeSpecificParams: std::ptr::null_mut(),
            dwStartDelay: 0,
        }
    }

    unsafe fn create_condition(dev: &IDirectInputDevice8W, kind: &GUID, strength: f32) -> Option<IDirectInputEffect> {
        let c = pct(strength) as i32;
        let mut cond = DICONDITION {
            lOffset: 0,
            lPositiveCoefficient: c,
            lNegativeCoefficient: c,
            dwPositiveSaturation: DI_FFNOMINALMAX,
            dwNegativeSaturation: DI_FFNOMINALMAX,
            lDeadBand: 0,
        };
        let mut axes = [0u32];
        let mut dir = [0i32];
        let mut e = effect_base(&mut axes, &mut dir);
        e.cbTypeSpecificParams = size_of::<DICONDITION>() as u32;
        e.lpvTypeSpecificParams = &mut cond as *mut _ as *mut c_void;
        let mut out = None;
        unsafe { dev.CreateEffect(kind, &mut e, &mut out, None).ok().and(out) }
    }

    unsafe fn set_condition(eff: &IDirectInputEffect, strength: f32) {
        let c = pct(strength) as i32;
        let mut cond = DICONDITION {
            lOffset: 0,
            lPositiveCoefficient: c,
            lNegativeCoefficient: c,
            dwPositiveSaturation: DI_FFNOMINALMAX,
            dwNegativeSaturation: DI_FFNOMINALMAX,
            lDeadBand: 0,
        };
        let mut axes = [0u32];
        let mut dir = [0i32];
        let mut e = effect_base(&mut axes, &mut dir);
        e.cbTypeSpecificParams = size_of::<DICONDITION>() as u32;
        e.lpvTypeSpecificParams = &mut cond as *mut _ as *mut c_void;
        unsafe {
            let _ = eff.SetParameters(&mut e, DIEP_TYPESPECIFICPARAMS);
        }
    }

    unsafe fn create_rumble(dev: &IDirectInputDevice8W) -> Option<IDirectInputEffect> {
        let mut periodic = DIPERIODIC { dwMagnitude: 0, lOffset: 0, dwPhase: 0, dwPeriod: 70_000 };
        let mut axes = [0u32];
        let mut dir = [0i32];
        let mut e = effect_base(&mut axes, &mut dir);
        e.cbTypeSpecificParams = size_of::<DIPERIODIC>() as u32;
        e.lpvTypeSpecificParams = &mut periodic as *mut _ as *mut c_void;
        let mut out = None;
        unsafe { dev.CreateEffect(&GUID_Sine, &mut e, &mut out, None).ok().and(out) }
    }
}
