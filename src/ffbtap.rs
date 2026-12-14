// SPDX-License-Identifier: GPL-2.0-only
#![cfg_attr(not(windows), allow(dead_code))]
//! Force-feedback pass-through for TrueForce.
//!
//! While a TrueForce stream runs, the G923 steers by the stream's torque value
//! and ignores the force feedback the game sends. To keep the game's force, we
//! read that force off the USB bus with USBPcap, rebuild the effects the wheel
//! would have played, and put the result into the stream.
//!
//! Decoding follows Logitech's classic force-feedback protocol (the G923
//! PlayStation/PC model) and the HID++ 0x8123 force report (G923 Xbox/PC), as
//! documented and hardware-tested by the Trueforce For All project
//! (https://github.com/Mhytee/Trueforce-For-All, GPL-2.0-only), whose capture
//! approach (USBPcapCMD with injected descriptors) this module follows.
//!
//! Sign convention (from TFFA's hardware tests): a positive force pulls the
//! wheel toward LOWER steering (left), and the stream torque is 0x8000 + force.

use std::time::{Duration, Instant};

const SLOTS: usize = 4;
const TYPE_CONSTANT: u8 = 0x00;
const TYPE_LORES_SPRING: u8 = 0x01;
const TYPE_LORES_DAMPER: u8 = 0x02;
const TYPE_AUTOCENTER: u8 = 0x03;
const TYPE_VARIABLE: u8 = 0x08;
const TYPE_HIRES_SPRING: u8 = 0x0b;
const TYPE_HIRES_DAMPER: u8 = 0x0c;
const TYPE_HIRES_AUTOCENTER: u8 = 0x0d;
const TYPE_FRICTION: u8 = 0x0e;
const MAX_TYPE: u8 = 0x0e;
const CMD_DOWNLOAD: u8 = 0x0;
const CMD_DOWNLOAD_PLAY: u8 = 0x1;
const CMD_PLAY: u8 = 0x2;
const CMD_STOP: u8 = 0x3;
const CMD_REFRESH: u8 = 0xc;
const FRICTION_LOCK: f32 = 0.025;
/// Game force older than this is treated as gone (game paused, closed, crashed).
const STALE: Duration = Duration::from_secs(2);

/// Logitech Table 27 (low-res 3-bit K), normalized so K = 7 is 1.0.
const LORES_K: [f32; 8] = [1.0 / 16.0, 1.0 / 8.0, 3.0 / 16.0, 1.0 / 4.0, 3.0 / 8.0, 1.0 / 2.0, 3.0 / 4.0, 1.0];

#[derive(Copy, Clone, Debug, PartialEq)]
enum Kind {
    Spring,
    Damper,
    Friction,
}

#[derive(Copy, Clone, Debug, PartialEq)]
struct Condition {
    kind: Kind,
    left: f32,
    right: f32,
    sat_l: f32,
    sat_r: f32,
    center: f32,
    band: f32,
}

#[derive(Copy, Clone, Debug, PartialEq)]
enum Effect {
    None,
    /// Scalar force, -1..1 in the pull-left-positive space.
    Force(f32),
    Cond(Condition),
}

/// The effect state the wheel would hold, rebuilt from captured commands.
#[derive(Debug)]
pub struct FfbState {
    slot: [Effect; SLOTS],
    playing: [bool; SLOTS],
    /// HID++ (G923 Xbox) scalar force and when it last arrived.
    hidpp: Option<(f32, Instant)>,
    friction_lock: Option<f32>,
    last_seen: Option<Instant>,
    pub commands: u64,
}

impl Default for FfbState {
    fn default() -> Self {
        FfbState {
            slot: [Effect::None; SLOTS],
            playing: [false; SLOTS],
            hidpp: None,
            friction_lock: None,
            last_seen: None,
            commands: 0,
        }
    }
}

fn level(b: u8) -> f32 {
    (b as f32 - 127.5) / 127.5
}

fn parse_condition(t: u8, p: &[u8]) -> Option<Condition> {
    if p.len() < 7 {
        return None;
    }
    let sgn = |s: bool| if s { -1.0 } else { 1.0 };
    Some(match t {
        TYPE_HIRES_DAMPER => Condition {
            kind: Kind::Damper,
            left: sgn(p[3] & 1 != 0) * (p[2] & 0x0f) as f32 / 15.0,
            right: sgn(p[5] & 1 != 0) * (p[4] & 0x0f) as f32 / 15.0,
            sat_l: 1.0,
            sat_r: 1.0,
            center: 0.0,
            band: 0.0,
        },
        TYPE_LORES_DAMPER => Condition {
            kind: Kind::Damper,
            left: sgn(p[3] & 1 != 0) * LORES_K[(p[2] & 7) as usize],
            right: sgn(p[5] & 1 != 0) * LORES_K[(p[4] & 7) as usize],
            sat_l: 1.0,
            sat_r: 1.0,
            center: 0.0,
            band: 0.0,
        },
        TYPE_FRICTION => Condition {
            kind: Kind::Friction,
            left: sgn(p[5] & 0x01 != 0) * p[2] as f32 / 255.0,
            right: sgn(p[5] & 0x10 != 0) * p[3] as f32 / 255.0,
            sat_l: p[4] as f32 / 255.0,
            sat_r: p[4] as f32 / 255.0,
            center: 0.0,
            band: 0.0,
        },
        TYPE_LORES_SPRING => {
            let (mut d1, mut d2) = (p[2] as f32, p[3] as f32);
            if d2 < d1 {
                std::mem::swap(&mut d1, &mut d2);
            }
            Condition {
                kind: Kind::Spring,
                left: sgn(p[5] & 0x01 != 0) * LORES_K[(p[4] & 7) as usize],
                right: sgn(p[5] & 0x10 != 0) * LORES_K[((p[4] >> 4) & 7) as usize],
                sat_l: p[6] as f32 / 255.0,
                sat_r: p[6] as f32 / 255.0,
                center: level(((d1 + d2) / 2.0) as u8),
                band: (d2 - d1) / 2.0 / 127.5,
            }
        }
        TYPE_HIRES_SPRING => {
            let lo = p[5];
            let a = ((p[2] as u32) << 3) | ((lo as u32 >> 1) & 7);
            let b = ((p[3] as u32) << 3) | ((lo as u32 >> 5) & 7);
            let (d1, d2) = (a.min(b) as f32 / 2047.0, a.max(b) as f32 / 2047.0);
            Condition {
                kind: Kind::Spring,
                left: sgn(lo & 0x01 != 0) * (p[4] & 0x0f) as f32 / 15.0,
                right: sgn(lo & 0x10 != 0) * ((p[4] >> 4) & 0x0f) as f32 / 15.0,
                sat_l: p[6] as f32 / 255.0,
                sat_r: p[6] as f32 / 255.0,
                // Band edges are on the 0..1 lock-to-lock axis; convert to -1..1.
                center: d1 + d2 - 1.0,
                band: d2 - d1,
            }
        }
        TYPE_AUTOCENTER | TYPE_HIRES_AUTOCENTER => {
            let hi = t == TYPE_HIRES_AUTOCENTER;
            let k = |v: u8| if hi { (v & 0x0f) as f32 / 15.0 } else { LORES_K[(v & 7) as usize] };
            Condition {
                kind: Kind::Spring,
                left: k(p[2]),
                right: k(p[3]),
                sat_l: p[4] as f32 / 255.0,
                sat_r: p[4] as f32 / 255.0,
                center: 0.0,
                band: 1.0 / 127.5,
            }
        }
        _ => return None,
    })
}

fn condition_term(c: &Condition, measure: f32, gain: f32) -> f32 {
    let dev = measure - c.center;
    let f = if dev > c.band {
        c.right * (dev - c.band) * gain
    } else if dev < -c.band {
        c.left * (dev + c.band) * gain
    } else {
        return 0.0;
    };
    let sat = if dev > 0.0 { c.sat_r } else { c.sat_l };
    f.clamp(-sat, sat)
}

/// Strength of each kind of game effect when rebuilt (1.0 = as sent).
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Gains {
    pub force: f32,
    pub spring: f32,
    pub damper: f32,
    pub friction: f32,
}

impl Default for Gains {
    fn default() -> Self {
        Gains { force: 1.0, spring: 1.0, damper: 0.35, friction: 0.5 }
    }
}

impl FfbState {
    /// Feed one interrupt-OUT report the game sent to the wheel.
    pub fn handle(&mut self, p: &[u8]) {
        if p.len() < 2 {
            return;
        }
        // HID++ 0x8123 force report (G923 Xbox/PC): 0x11, device 0xff, feature 0x0b,
        // function 2 (0x2X), force = big-endian i16 at offset 10.
        if p.len() >= 12 && p[0] == 0x11 && p[1] == 0xff && p[2] == 0x0b && p[3] & 0xf0 == 0x20 {
            let f = i16::from_be_bytes([p[10], p[11]]) as f32 / 32767.0;
            self.hidpp = Some((f, Instant::now()));
            self.seen();
            return;
        }
        let b0 = p[0];
        if b0 == 0xf8 {
            return; // extended command (rev LEDs etc.)
        }
        let slots = (b0 >> 4) & 0x0f;
        let cmd = b0 & 0x0f;
        // Slot mask 0 is not a classic command; it also keeps our own TrueForce
        // packets (report 0x01) out. Byte 1 above 0x0e means HID++, not classic.
        if slots == 0 || p[1] > MAX_TYPE {
            return;
        }
        let t = p[1];
        match cmd {
            CMD_DOWNLOAD | CMD_DOWNLOAD_PLAY | CMD_REFRESH => {
                let cond = parse_condition(t, p);
                for i in 0..SLOTS {
                    if slots & (1 << i) == 0 {
                        continue;
                    }
                    if cmd == CMD_REFRESH && !self.playing[i] {
                        continue;
                    }
                    self.slot[i] = match t {
                        TYPE_VARIABLE if p.len() >= 3 => Effect::Force(level(p[2])),
                        TYPE_CONSTANT if p.len() >= 6 => Effect::Force(level(p[2 + i])),
                        _ => cond.map(Effect::Cond).unwrap_or(Effect::None),
                    };
                    if cmd == CMD_DOWNLOAD_PLAY {
                        self.playing[i] = true;
                    }
                }
            }
            CMD_PLAY => (0..SLOTS).filter(|i| slots & (1 << i) != 0).for_each(|i| self.playing[i] = true),
            CMD_STOP => (0..SLOTS).filter(|i| slots & (1 << i) != 0).for_each(|i| self.playing[i] = false),
            _ => return,
        }
        self.seen();
    }

    fn seen(&mut self) {
        self.commands += 1;
        self.last_seen = Some(Instant::now());
    }

    /// True when the game has sent force feedback recently.
    pub fn active(&self) -> bool {
        self.last_seen.is_some_and(|t| t.elapsed() < STALE)
    }

    /// The game's force at this wheel position (-1..1) and velocity
    /// (full travels per second), pull-left-positive. None when the game
    /// is not commanding anything.
    pub fn evaluate(&mut self, pos: f32, vel: f32, g: &Gains) -> Option<f32> {
        if !self.active() {
            self.friction_lock = None;
            return None;
        }
        let mut sum = 0.0;
        if let Some((f, at)) = self.hidpp {
            if at.elapsed() < STALE {
                sum += f * g.force;
            }
        }
        for i in 0..SLOTS {
            if !self.playing[i] {
                continue;
            }
            match self.slot[i] {
                Effect::None => {}
                Effect::Force(f) => sum += f * g.force,
                Effect::Cond(c) => {
                    sum += match c.kind {
                        Kind::Spring => condition_term(&c, pos, g.spring),
                        Kind::Damper => condition_term(&c, vel, g.damper),
                        Kind::Friction => {
                            let lock = self.friction_lock.get_or_insert(pos);
                            let mut d = pos - *lock;
                            if d > FRICTION_LOCK {
                                *lock = pos - FRICTION_LOCK;
                                d = FRICTION_LOCK;
                            } else if d < -FRICTION_LOCK {
                                *lock = pos + FRICTION_LOCK;
                                d = -FRICTION_LOCK;
                            }
                            let frac = d / FRICTION_LOCK;
                            let (k, sat) = if frac >= 0.0 { (c.right, c.sat_r) } else { (c.left, c.sat_l) };
                            (k * (frac * g.friction + 0.35 * vel)).clamp(-sat, sat)
                        }
                    }
                }
            }
        }
        Some(sum.clamp(-1.0, 1.0))
    }
}

// ---------- pcap stream parsing ----------

pub const DLT_USBPCAP: u32 = 249;

/// One USBPcap record: (device address, endpoint, transfer type, info, payload).
pub struct Record<'a> {
    pub device: u16,
    pub endpoint: u8,
    pub transfer: u8,
    pub info: u8,
    pub data: &'a [u8],
}

/// Splits a USBPcap packet into its pseudo-header fields and data.
pub fn parse_record(pkt: &[u8]) -> Option<Record<'_>> {
    if pkt.len() < 27 {
        return None;
    }
    let hlen = u16::from_le_bytes([pkt[0], pkt[1]]) as usize;
    if hlen < 27 || hlen > pkt.len() {
        return None;
    }
    Some(Record {
        info: pkt[16],
        device: u16::from_le_bytes([pkt[19], pkt[20]]),
        endpoint: pkt[21],
        transfer: pkt[22],
        data: &pkt[hlen..],
    })
}

/// If this control-transfer record carries a USB device descriptor, its VID/PID.
pub fn device_descriptor(r: &Record) -> Option<(u16, u16)> {
    if r.transfer != 2 {
        return None;
    }
    for off in [0usize, 8] {
        let d = r.data.get(off..off + 12)?;
        if d[0] == 0x12 && d[1] == 0x01 {
            return Some((u16::from_le_bytes([d[8], d[9]]), u16::from_le_bytes([d[10], d[11]])));
        }
    }
    None
}

#[cfg(windows)]
pub use win::{Tap, TapState};

#[cfg(windows)]
mod win {
    use super::*;
    use std::io::{BufReader, Read};
    use std::os::windows::process::CommandExt;
    use std::process::{Child, Command, Stdio};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};
    use std::thread::JoinHandle;

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const LOGI: u16 = 0x046D;
    const G923: [u16; 2] = [0xC266, 0xC26E];

    #[derive(Clone, Debug, PartialEq)]
    pub enum TapState {
        Off,
        NotInstalled,
        NeedsAdmin,
        Searching,
        NotFound,
        /// Capturing; `game_ffb` is true when the game is sending force right now.
        Capturing { iface: String, address: u16, game_ffb: bool },
        Failed(String),
    }

    pub struct Tap {
        stop: Arc<AtomicBool>,
        child: Arc<Mutex<Option<Child>>>,
        handle: Option<JoinHandle<()>>,
        pub state: Arc<Mutex<TapState>>,
        pub ffb: Arc<Mutex<FfbState>>,
    }

    pub fn usbpcap_cmd(override_path: &str) -> Option<std::path::PathBuf> {
        let mut c: Vec<std::path::PathBuf> = vec![];
        if !override_path.trim().is_empty() {
            c.push(override_path.trim().into());
        }
        c.push(r"C:\Program Files\USBPcap\USBPcapCMD.exe".into());
        c.push(r"C:\Program Files (x86)\USBPcap\USBPcapCMD.exe".into());
        c.into_iter().find(|p| p.exists())
    }

    pub fn is_elevated() -> bool {
        use windows::Win32::Foundation::{CloseHandle, HANDLE};
        use windows::Win32::Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation};
        use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
        unsafe {
            let mut tok = HANDLE::default();
            if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut tok).is_err() {
                return false;
            }
            let mut e = TOKEN_ELEVATION::default();
            let mut len = 0u32;
            let ok = GetTokenInformation(
                tok,
                TokenElevation,
                Some(&mut e as *mut _ as *mut _),
                std::mem::size_of::<TOKEN_ELEVATION>() as u32,
                &mut len,
            )
            .is_ok();
            let _ = CloseHandle(tok);
            ok && e.TokenIsElevated != 0
        }
    }

    fn interfaces(cmd: &std::path::Path) -> Vec<String> {
        let out = Command::new(cmd).arg("--extcap-interfaces").creation_flags(CREATE_NO_WINDOW).output();
        let mut v: Vec<String> = out
            .ok()
            .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
            .unwrap_or_default()
            .lines()
            .filter_map(|l| {
                let s = l.find("{value=")? + 7;
                let e = l[s..].find('}')? + s;
                Some(l[s..e].to_string())
            })
            .collect();
        if v.is_empty() {
            v = (1..=8).map(|i| format!(r"\\.\USBPcap{i}")).collect();
        }
        v
    }

    fn read_exact(r: &mut impl Read, buf: &mut [u8]) -> bool {
        r.read_exact(buf).is_ok()
    }

    /// Opens a capture on `iface`; returns the child and its stdout after the pcap header.
    fn open_capture(cmd: &std::path::Path, iface: &str, inject: bool) -> Option<(Child, BufReader<std::process::ChildStdout>)> {
        let mut c = Command::new(cmd);
        c.args(["-d", iface, "-A"]);
        if inject {
            c.arg("--inject-descriptors");
        }
        c.args(["-o", "-"]).stdout(Stdio::piped()).stderr(Stdio::null()).stdin(Stdio::null()).creation_flags(CREATE_NO_WINDOW);
        let mut child = c.spawn().ok()?;
        let mut out = BufReader::with_capacity(1 << 16, child.stdout.take()?);
        let mut gh = [0u8; 24];
        if !read_exact(&mut out, &mut gh)
            || u32::from_le_bytes(gh[0..4].try_into().unwrap()) != 0xa1b2c3d4
            || u32::from_le_bytes(gh[20..24].try_into().unwrap()) != DLT_USBPCAP
        {
            let _ = child.kill();
            return None;
        }
        Some((child, out))
    }

    /// Reads one pcap record into `buf`; returns its length.
    fn next_packet(r: &mut impl Read, buf: &mut Vec<u8>) -> Option<usize> {
        let mut rh = [0u8; 16];
        if !read_exact(r, &mut rh) {
            return None;
        }
        let len = u32::from_le_bytes(rh[8..12].try_into().unwrap()) as usize;
        if len == 0 || len > 65535 {
            return None;
        }
        buf.resize(len, 0);
        read_exact(r, &mut buf[..len]).then_some(len)
    }

    /// Finds the interface and device address of the G923 from injected descriptors.
    fn find_wheel(cmd: &std::path::Path, stop: &AtomicBool) -> Option<(String, u16)> {
        for iface in interfaces(cmd) {
            if stop.load(Ordering::SeqCst) {
                return None;
            }
            let Some((mut child, mut out)) = open_capture(cmd, &iface, true) else { continue };
            let deadline = Instant::now() + Duration::from_millis(1500);
            let mut buf = Vec::new();
            let mut found = None;
            // Descriptors arrive first; give up on this interface after a short time.
            let killer = {
                let pid = child.id();
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_millis(1600));
                    let _ = Command::new("taskkill").args(["/PID", &pid.to_string(), "/F"]).creation_flags(CREATE_NO_WINDOW).output();
                })
            };
            while Instant::now() < deadline {
                let Some(n) = next_packet(&mut out, &mut buf) else { break };
                if let Some(r) = parse_record(&buf[..n]) {
                    if let Some((vid, pid)) = device_descriptor(&r) {
                        if vid == LOGI && G923.contains(&pid) {
                            found = Some((iface.clone(), r.device));
                            break;
                        }
                    }
                }
            }
            let _ = child.kill();
            let _ = child.wait();
            let _ = killer.join();
            if found.is_some() {
                return found;
            }
        }
        None
    }

    impl Tap {
        pub fn start(override_path: String) -> Self {
            let stop = Arc::new(AtomicBool::new(false));
            let state = Arc::new(Mutex::new(TapState::Searching));
            let ffb = Arc::new(Mutex::new(FfbState::default()));
            let child: Arc<Mutex<Option<Child>>> = Arc::new(Mutex::new(None));
            let (s2, st2, f2, c2) = (stop.clone(), state.clone(), ffb.clone(), child.clone());
            let handle = std::thread::spawn(move || {
                let set = |v: TapState| *st2.lock().unwrap() = v;
                while !s2.load(Ordering::SeqCst) {
                    let Some(cmd) = usbpcap_cmd(&override_path) else {
                        set(TapState::NotInstalled);
                        wait(&s2, 5000);
                        continue;
                    };
                    if !is_elevated() {
                        set(TapState::NeedsAdmin);
                        wait(&s2, 5000);
                        continue;
                    }
                    set(TapState::Searching);
                    let Some((iface, addr)) = find_wheel(&cmd, &s2) else {
                        set(TapState::NotFound);
                        wait(&s2, 10000);
                        continue;
                    };
                    let Some((ch, mut out)) = open_capture(&cmd, &iface, false) else {
                        set(TapState::Failed("could not start USBPcapCMD".into()));
                        wait(&s2, 5000);
                        continue;
                    };
                    *c2.lock().unwrap() = Some(ch);
                    set(TapState::Capturing { iface: iface.clone(), address: addr, game_ffb: false });
                    let mut buf = Vec::new();
                    let mut last_flag = Instant::now();
                    while !s2.load(Ordering::SeqCst) {
                        let Some(n) = next_packet(&mut out, &mut buf) else { break };
                        let Some(r) = parse_record(&buf[..n]) else { continue };
                        // Host -> wheel interrupt OUT data on our device.
                        if r.device == addr && r.transfer == 1 && r.endpoint & 0x80 == 0 && r.info & 1 == 0 && !r.data.is_empty() {
                            f2.lock().unwrap().handle(r.data);
                        }
                        if last_flag.elapsed() > Duration::from_millis(250) {
                            last_flag = Instant::now();
                            let active = f2.lock().unwrap().active();
                            set(TapState::Capturing { iface: iface.clone(), address: addr, game_ffb: active });
                        }
                    }
                    if let Some(mut ch) = c2.lock().unwrap().take() {
                        let _ = ch.kill();
                        let _ = ch.wait();
                    }
                    if !s2.load(Ordering::SeqCst) {
                        set(TapState::Searching); // capture ended (wheel replugged?): find it again
                        wait(&s2, 1000);
                    }
                }
                set(TapState::Off);
            });
            Tap { stop, child, handle: Some(handle), state, ffb }
        }

        pub fn state(&self) -> TapState {
            self.state.lock().unwrap().clone()
        }
    }

    fn wait(stop: &AtomicBool, ms: u64) {
        let end = Instant::now() + Duration::from_millis(ms);
        while Instant::now() < end && !stop.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    impl Drop for Tap {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::SeqCst);
            // Killing USBPcapCMD unblocks the reader thread.
            if let Some(mut ch) = self.child.lock().unwrap().take() {
                let _ = ch.kill();
                let _ = ch.wait();
            }
            if let Some(h) = self.handle.take() {
                let _ = h.join();
            }
        }
    }

    /// Relaunch G923Uni with administrator rights (UAC prompt), then exit this copy.
    pub fn restart_as_admin() {
        use windows::Win32::UI::Shell::ShellExecuteW;
        use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
        use windows::core::{HSTRING, w};
        if let Ok(exe) = std::env::current_exe() {
            let r = unsafe { ShellExecuteW(None, w!("runas"), &HSTRING::from(exe.as_os_str()), None, None, SW_SHOWNORMAL) };
            if r.0 as usize > 32 {
                std::process::exit(0);
            }
        }
    }
}

#[cfg(windows)]
pub use win::restart_as_admin;

#[cfg(test)]
mod tests {
    use super::*;

    fn g() -> Gains {
        Gains { force: 1.0, spring: 1.0, damper: 1.0, friction: 1.0 }
    }

    #[test]
    fn variable_force_play_and_stop() {
        let mut s = FfbState::default();
        // slot 1 download-and-play, variable force; above 0x80 is positive (pulls left)
        s.handle(&[0x11, 0x08, 0xff, 0x80, 0x00, 0x00, 0x00]);
        let f = s.evaluate(0.0, 0.0, &g()).unwrap();
        assert!((f - 1.0).abs() < 0.01, "{f}");
        s.handle(&[0x11, 0x08, 0x00, 0x80, 0, 0, 0]);
        assert!((s.evaluate(0.0, 0.0, &g()).unwrap() + 1.0).abs() < 0.01);
        // stop slot 1
        s.handle(&[0x13, 0x00, 0, 0, 0, 0, 0]);
        assert_eq!(s.evaluate(0.0, 0.0, &g()).unwrap(), 0.0);
    }

    #[test]
    fn hires_spring_pulls_back() {
        let mut s = FfbState::default();
        // center band (1023..1024 of 2047), K=15 both sides, clip 255, download+play slot 2
        s.handle(&[0x21, 0x0b, 0x7f, 0x80, 0xff, 0x0e, 0xff]);
        let right = s.evaluate(0.5, 0.0, &g()).unwrap();
        let left = s.evaluate(-0.5, 0.0, &g()).unwrap();
        assert!(right > 0.3, "turned right should pull left (positive): {right}");
        assert!(left < -0.3, "{left}");
    }

    #[test]
    fn null_spring_does_nothing() {
        let mut s = FfbState::default();
        // The Crew Motorfest's placeholder spring: band covers everything.
        s.handle(&[0x11, 0x0b, 0x00, 0xff, 0xff, 0xe0, 0xff]);
        assert_eq!(s.evaluate(0.7, 0.0, &g()).unwrap(), 0.0);
    }

    #[test]
    fn damper_resists_motion() {
        let mut s = FfbState::default();
        s.handle(&[0x11, 0x0c, 0x08, 0x00, 0x08, 0x00, 0x01]);
        assert!(s.evaluate(0.0, 1.0, &g()).unwrap() > 0.0);
        assert!(s.evaluate(0.0, -1.0, &g()).unwrap() < 0.0);
    }

    #[test]
    fn ignores_trueforce_and_hidpp_other_features() {
        let mut s = FfbState::default();
        let mut tf = [0u8; 64];
        tf[0] = 0x01;
        tf[4] = 0x01;
        s.handle(&tf);
        s.handle(&[0x11, 0xff, 0x05, 0x20, 0, 0, 0, 0, 0, 0, 0x40, 0x00]);
        assert!(s.evaluate(0.0, 0.0, &g()).is_none());
        // the real HID++ force feature
        s.handle(&[0x11, 0xff, 0x0b, 0x2d, 0, 0, 0, 0, 0, 0, 0x40, 0x00]);
        assert!((s.evaluate(0.0, 0.0, &g()).unwrap() - 0.5).abs() < 0.01);
    }

    #[test]
    fn pcap_record_and_descriptor() {
        let mut pkt = vec![0u8; 27];
        pkt[0] = 27;
        pkt[19] = 5;
        pkt[21] = 0x80;
        pkt[22] = 2;
        let mut desc = vec![0x12, 0x01, 0, 2, 0, 0, 0, 64, 0x6d, 0x04, 0x66, 0xc2, 0, 0, 0, 0, 0, 1];
        pkt.append(&mut desc);
        let r = parse_record(&pkt).unwrap();
        assert_eq!(r.device, 5);
        assert_eq!(device_descriptor(&r), Some((0x046d, 0xc266)));
    }
}
