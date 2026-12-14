// SPDX-License-Identifier: GPL-2.0-only
#![cfg_attr(not(windows), allow(dead_code))]
//! TrueForce for the G923: game audio played through the wheel's high-rate
//! haptic channel.
//!
//! Protocol (from the logitech-trueforce-linux-driver project's
//! docs/TRUEFORCE_PROTOCOL.md and libtrueforce, LGPL-2.1-or-later):
//! - HID interface 2 (usage page 0xFFFD, usage 0xFD01), 64-byte reports with ID 0x01.
//! - Start-up: the 68 captured G HUB packets, sent twice, ~2 ms apart, with the
//!   sequence byte reset to 1 at the start of each pass.
//! - Stream: type 0x01 at 1 kHz. Bytes 6-9 "cur" are the motor torque target
//!   (u16 offset binary, duplicated). Bytes 12-63 are a 13-sample window of
//!   4 kHz audio (each u16 duplicated L/R), newest last; byte 10 says how many
//!   are new and byte 11 must then be 0x0d.
//! - On the G923, while the stream runs the motor follows `cur` and ignores
//!   classic force feedback, so G923Uni puts its own spring/damper force there.
//! - Teardown: 0x04 (stop/clear), ~2 ms, 0x03 (arm).
//!
//! Attribution: protocol and start-up data by the logitech-trueforce-linux-driver
//! contributors; the G923-specific findings came from the Trueforce For All project.

pub const INIT: &[u8] = include_bytes!("../assets/tf_init.bin");
pub const INIT_PACKETS: usize = 68;
pub const PKT: usize = 64;
pub const WINDOW: usize = 13;
pub const SAMPLE_RATE: f32 = 4000.0;
/// Most new samples one packet may carry when catching up.
pub const CATCHUP_MAX: usize = 12;
pub const CENTER: u16 = 0x8000;

/// One start-up packet with its sequence byte set and the range packet patched.
pub fn init_packet(i: usize, seq: u8, range_deg: f32) -> [u8; PKT] {
    let mut p = [0u8; PKT];
    p.copy_from_slice(&INIT[i * PKT..(i + 1) * PKT]);
    p[5] = seq;
    // Type 0x0e carries the operating range as a little-endian f32. The capture
    // says 2700; write the user's range so the wheel is not swept to another one.
    if p[4] == 0x0e && range_deg > 0.0 {
        p[6..10].copy_from_slice(&range_deg.to_le_bytes());
    }
    p
}

pub fn ctrl_packet(kind: u8, seq: u8) -> [u8; PKT] {
    let mut p = [0u8; PKT];
    p[0] = 0x01;
    p[4] = kind;
    p[5] = seq;
    p
}

/// Stream packet: torque target `cur` plus the sample window, `new_count` of
/// which are new. With no new samples this is the silent keepalive (bytes 10..63 zero).
pub fn stream_packet(seq: u8, cur: u16, window: &[u16; WINDOW], new_count: u8) -> [u8; PKT] {
    let mut p = [0u8; PKT];
    p[0] = 0x01;
    p[4] = 0x01;
    p[5] = seq;
    p[6..8].copy_from_slice(&cur.to_le_bytes());
    p[8..10].copy_from_slice(&cur.to_le_bytes());
    if new_count == 0 {
        return p;
    }
    p[10] = new_count;
    p[11] = 0x0d;
    for (i, v) in window.iter().enumerate() {
        let b = v.to_le_bytes();
        let o = 12 + i * 4;
        p[o..o + 2].copy_from_slice(&b);
        p[o + 2..o + 4].copy_from_slice(&b);
    }
    p
}

/// Signed -1..1 to offset-binary u16 (0x0000 = full left, 0xFFFF = full right).
pub fn to_u16(v: f32) -> u16 {
    let v = v.clamp(-1.0, 1.0);
    (CENTER as f32 + v * 32767.0).round().clamp(0.0, 65535.0) as u16
}

/// G923Uni's own torque from the wheel position (-1 left .. 1 right) and its
/// velocity (full travels per second). Positive pulls toward the left (the sign
/// Trueforce For All measured on hardware), so a spring is +pos and a damper +vel.
pub fn force(pos: f32, vel: f32, spring: f32, damper: f32) -> f32 {
    (spring * pos * 2.5 + damper * vel * 0.15).clamp(-1.0, 1.0)
}

/// Final torque target: overall gain, optional reversal, offset binary.
pub fn torque(f: f32, gain: f32, reverse: bool) -> u16 {
    let f = (f * gain).clamp(-1.0, 1.0);
    to_u16(if reverse { -f } else { f })
}

/// Turns game audio (any sample rate, mono) into 4 kHz haptic samples: low-pass
/// to keep the part you can feel, decimate, remove DC, gain and soft clip.
pub struct Shaper {
    in_rate: f32,
    lp1: f32,
    lp2: f32,
    hp_x: f32,
    hp_y: f32,
    phase: f32,
    acc: f32,
    acc_n: u32,
    pub cutoff_hz: f32,
    pub gain: f32,
}

impl Shaper {
    pub fn new(in_rate: f32) -> Self {
        Shaper { in_rate, lp1: 0.0, lp2: 0.0, hp_x: 0.0, hp_y: 0.0, phase: 0.0, acc: 0.0, acc_n: 0, cutoff_hz: 250.0, gain: 0.6 }
    }

    /// Feed mono input samples; calls `out` with each finished 4 kHz sample (-1..1).
    pub fn push(&mut self, input: &[f32], mut out: impl FnMut(f32)) {
        let fc = self.cutoff_hz.clamp(20.0, 1800.0);
        let a = 1.0 - (-2.0 * std::f32::consts::PI * fc / self.in_rate).exp();
        let step = SAMPLE_RATE / self.in_rate;
        // High-pass at ~15 Hz on the 4 kHz output removes DC and slow drift.
        let r = (-2.0 * std::f32::consts::PI * 15.0 / SAMPLE_RATE).exp();
        for &x in input {
            // Two cascaded one-pole low-passes (12 dB/oct) also act as the anti-alias filter.
            self.lp1 += a * (x - self.lp1);
            self.lp2 += a * (self.lp1 - self.lp2);
            self.acc += self.lp2;
            self.acc_n += 1;
            self.phase += step;
            if self.phase >= 1.0 {
                self.phase -= 1.0;
                let v = self.acc / self.acc_n as f32;
                self.acc = 0.0;
                self.acc_n = 0;
                let y = v - self.hp_x + r * self.hp_y;
                self.hp_x = v;
                self.hp_y = y;
                out((y * self.gain * 4.0).tanh());
            }
        }
    }
}

/// Controller vibration from the game as a haptic tone: heavy motor = low rumble,
/// light motor = buzz. `t` is the running sample index at 4 kHz.
pub fn rumble_sample(t: u64, large: u8, small: u8, gain: f32) -> f32 {
    if large == 0 && small == 0 {
        return 0.0;
    }
    let s = t as f32 / SAMPLE_RATE;
    let l = (large as f32 / 255.0) * (2.0 * std::f32::consts::PI * 40.0 * s).sin();
    let h = (small as f32 / 255.0) * 0.6 * (2.0 * std::f32::consts::PI * 160.0 * s).sin();
    (l + h) * gain * 0.5
}

/// Settings the stream thread reads every tick.
#[derive(Clone, Debug, PartialEq)]
pub struct Params {
    pub audio_gain: f32,
    pub cutoff_hz: f32,
    pub spring: f32,
    pub damper: f32,
    pub rumble_gain: f32,
    pub gain: f32,
    pub reverse: bool,
    pub range_deg: f32,
    /// Rebuild the game's own force feedback from USB capture when available.
    pub passthrough: bool,
    pub game_gains: crate::ffbtap::Gains,
}

#[derive(Clone, Debug, PartialEq)]
pub enum TfState {
    Off,
    /// G HUB is running; it owns the TrueForce channel.
    GHubRunning,
    NoInterface,
    Starting,
    /// Streaming; `level` is the recent haptic level 0..1.
    Streaming { level: f32 },
    Failed(String),
}

#[cfg(windows)]
pub use win::TrueForce;

#[cfg(windows)]
mod win {
    use super::*;
    use std::collections::VecDeque;
    use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, Ordering};
    use std::sync::{Arc, Mutex};
    use std::thread::JoinHandle;
    use std::time::{Duration, Instant};

    const LOGI_VID: u16 = 0x046D;
    const G923_PIDS: [u16; 2] = [0xC266, 0xC26E];
    const TF_USAGE_PAGE: u16 = 0xFFFD;
    /// Keep at most this much audio queued (in 4 kHz samples) so haptics stay in sync.
    const MAX_QUEUE: usize = 4000 / 20; // 50 ms

    pub struct TrueForce {
        stop: Arc<AtomicBool>,
        handle: Option<JoinHandle<()>>,
        pub state: Arc<Mutex<TfState>>,
        pub params: Arc<Mutex<Params>>,
        /// Wheel X axis (-32767..32767) and rumble (large << 8 | small), fed by the bridge.
        pub pos: Arc<AtomicI32>,
        pub rumble: Arc<AtomicU32>,
        /// Captured game force feedback (USBPcap), when pass-through is running.
        pub game: Arc<Mutex<Option<Arc<Mutex<crate::ffbtap::FfbState>>>>>,
    }

    impl TrueForce {
        pub fn start(params: Params) -> Self {
            let mut tf = TrueForce {
                stop: Arc::new(AtomicBool::new(false)),
                handle: None,
                state: Arc::new(Mutex::new(TfState::Starting)),
                params: Arc::new(Mutex::new(params)),
                pos: Arc::new(AtomicI32::new(0)),
                rumble: Arc::new(AtomicU32::new(0)),
                game: Arc::new(Mutex::new(None)),
            };
            let (stop, state, params, pos, rumble, game) =
                (tf.stop.clone(), tf.state.clone(), tf.params.clone(), tf.pos.clone(), tf.rumble.clone(), tf.game.clone());
            let handle = std::thread::spawn(move || {
                while !stop.load(Ordering::SeqCst) {
                    if ghub_running() {
                        *state.lock().unwrap() = TfState::GHubRunning;
                    } else {
                        match run_session(&stop, &state, &params, &pos, &rumble, &game) {
                            Ok(()) => break,
                            Err(e) => *state.lock().unwrap() = e,
                        }
                    }
                    // Retry every 2 s (G HUB closed, wheel plugged back in...).
                    for _ in 0..20 {
                        if stop.load(Ordering::SeqCst) {
                            break;
                        }
                        std::thread::sleep(Duration::from_millis(100));
                    }
                }
                *state.lock().unwrap() = TfState::Off;
            });
            tf.handle = Some(handle);
            tf
        }

        pub fn state(&self) -> TfState {
            self.state.lock().unwrap().clone()
        }
    }

    impl Drop for TrueForce {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::SeqCst);
            if let Some(h) = self.handle.take() {
                let _ = h.join();
            }
        }
    }

    fn ghub_running() -> bool {
        use windows::Win32::Foundation::CloseHandle;
        use windows::Win32::System::Diagnostics::ToolHelp::*;
        unsafe {
            let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return false };
            let mut e = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
            let mut found = false;
            if Process32FirstW(snap, &mut e).is_ok() {
                loop {
                    let n = e.szExeFile.iter().position(|&c| c == 0).unwrap_or(e.szExeFile.len());
                    let name = String::from_utf16_lossy(&e.szExeFile[..n]).to_ascii_lowercase();
                    // lghub.exe, lghub_agent.exe, lghub_system_tray.exe, lghub_updater.exe
                    if name.starts_with("lghub") && name != "lghub_updater.exe" {
                        found = true;
                        break;
                    }
                    if Process32NextW(snap, &mut e).is_err() {
                        break;
                    }
                }
            }
            let _ = CloseHandle(snap);
            found
        }
    }

    fn open_interface() -> Result<hidapi::HidDevice, TfState> {
        let api = hidapi::HidApi::new().map_err(|e| TfState::Failed(format!("HID: {e}")))?;
        let info = api
            .device_list()
            .find(|d| {
                d.vendor_id() == LOGI_VID
                    && G923_PIDS.contains(&d.product_id())
                    && (d.usage_page() == TF_USAGE_PAGE || d.interface_number() == 2)
            })
            .ok_or(TfState::NoInterface)?;
        info.open_device(&api).map_err(|e| TfState::Failed(format!("could not open the TrueForce interface: {e}")))
    }

    /// Captures the default output device (what you hear) and queues 4 kHz haptic samples.
    fn start_audio(queue: Arc<Mutex<VecDeque<f32>>>, shaper_cfg: Arc<Mutex<(f32, f32)>>) -> Result<cpal::Stream, String> {
        use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
        let host = cpal::default_host();
        let dev = host.default_output_device().ok_or("no audio output device")?;
        let sc = dev.default_output_config().map_err(|e| e.to_string())?;
        let channels = sc.channels() as usize;
        let rate = sc.sample_rate() as f32;
        let fmt = sc.sample_format();
        let mut shaper = Shaper::new(rate);
        let mut mono: Vec<f32> = Vec::with_capacity(4096);
        let mut feed = move |frames: &mut dyn Iterator<Item = f32>| {
            mono.clear();
            let mut sum = 0.0;
            let mut k = 0;
            for v in frames {
                sum += v;
                k += 1;
                if k == channels {
                    mono.push(sum / channels as f32);
                    sum = 0.0;
                    k = 0;
                }
            }
            let (g, fc) = *shaper_cfg.lock().unwrap();
            shaper.gain = g;
            shaper.cutoff_hz = fc;
            let mut q = queue.lock().unwrap();
            shaper.push(&mono, |s| q.push_back(s));
            while q.len() > MAX_QUEUE {
                q.pop_front();
            }
        };
        let err = |e| eprintln!("audio capture: {e}");
        let cfg: cpal::StreamConfig = sc.into();
        let stream = match fmt {
            cpal::SampleFormat::F32 => dev.build_input_stream(cfg, move |d: &[f32], _: &_| feed(&mut d.iter().copied()), err, None),
            cpal::SampleFormat::I16 => dev.build_input_stream(cfg, move |d: &[i16], _: &_| feed(&mut d.iter().map(|&v| v as f32 / 32768.0)), err, None),
            other => return Err(format!("unsupported audio format {other:?}")),
        }
        .map_err(|e| format!("audio capture: {e}"))?;
        stream.play().map_err(|e| e.to_string())?;
        Ok(stream)
    }

    fn run_session(
        stop: &AtomicBool,
        state: &Mutex<TfState>,
        params: &Mutex<Params>,
        pos: &AtomicI32,
        rumble: &AtomicU32,
        game: &Mutex<Option<Arc<Mutex<crate::ffbtap::FfbState>>>>,
    ) -> Result<(), TfState> {
        let dev = open_interface()?;
        *state.lock().unwrap() = TfState::Starting;
        let write = |p: &[u8; PKT]| dev.write(p).map(|_| ()).map_err(|e| TfState::Failed(format!("wheel write failed: {e}")));
        let range = params.lock().unwrap().range_deg;

        // Start-up: two passes of the captured sequence.
        for _ in 0..2 {
            for i in 0..INIT_PACKETS {
                if stop.load(Ordering::SeqCst) {
                    return Ok(());
                }
                write(&init_packet(i, (i + 1) as u8, range))?;
                std::thread::sleep(Duration::from_millis(2));
            }
        }
        let mut seq: u8 = (INIT_PACKETS + 1) as u8;

        let queue = Arc::new(Mutex::new(VecDeque::<f32>::with_capacity(MAX_QUEUE * 2)));
        let p0 = params.lock().unwrap().clone();
        let shaper_cfg = Arc::new(Mutex::new((p0.audio_gain, p0.cutoff_hz)));
        // Audio is optional: without it the stream still carries force and vibration.
        let _audio = start_audio(queue.clone(), shaper_cfg.clone()).map_err(|e| eprintln!("{e}")).ok();

        let mut window = [CENTER; WINDOW];
        let t0 = Instant::now();
        let mut sent: u64 = 0;
        let mut last_pos = 0.0f32;
        let mut last_t = Instant::now();
        let mut level = 0.0f32;
        let result = loop {
            if stop.load(Ordering::SeqCst) {
                break Ok(());
            }
            let p = params.lock().unwrap().clone();
            *shaper_cfg.lock().unwrap() = (p.audio_gain, p.cutoff_hz);

            // Force from the wheel position.
            let now = Instant::now();
            let dt = now.duration_since(last_t).as_secs_f32().max(1e-4);
            last_t = now;
            let x = pos.load(Ordering::Relaxed) as f32 / 32767.0;
            let vel = ((x - last_pos) / dt).clamp(-20.0, 20.0);
            last_pos = x;
            // The game's own force when we can see it on the bus, otherwise ours.
            let from_game = if p.passthrough {
                game.lock().unwrap().as_ref().and_then(|g| g.lock().unwrap().evaluate(x, vel, &p.game_gains))
            } else {
                None
            };
            let cur = torque(from_game.unwrap_or_else(|| force(x, vel, p.spring, p.damper)), p.gain, p.reverse);

            // How many 4 kHz samples are due by the clock.
            let due = (t0.elapsed().as_secs_f64() * SAMPLE_RATE as f64) as u64;
            let want = due.saturating_sub(sent).min(CATCHUP_MAX as u64) as usize;
            let r = rumble.load(Ordering::Relaxed);
            let mut q = queue.lock().unwrap();
            for _ in 0..want {
                let a = q.pop_front().unwrap_or(0.0);
                let v = a + rumble_sample(sent, (r >> 8) as u8, (r & 0xff) as u8, p.rumble_gain);
                level = level * 0.995 + v.abs() * 0.005;
                window.rotate_left(1);
                window[WINDOW - 1] = to_u16(v * p.gain);
                sent += 1;
            }
            drop(q);

            if let Err(e) = write(&stream_packet(seq, cur, &window, want as u8)) {
                break Err(e);
            }
            seq = seq.wrapping_add(1);
            *state.lock().unwrap() = TfState::Streaming { level: (level * 4.0).min(1.0) };

            // One packet per millisecond (the endpoint's interval).
            let next = Duration::from_micros(1000);
            if let Some(rest) = next.checked_sub(now.elapsed()) {
                spin_sleep(rest);
            }
        };

        // Clean teardown so the wheel returns to normal force feedback.
        let _ = write(&ctrl_packet(0x04, seq));
        std::thread::sleep(Duration::from_millis(2));
        let _ = write(&ctrl_packet(0x03, seq.wrapping_add(1)));
        result
    }

    /// Sleep that keeps ~1 ms accuracy: coarse sleep, then yield until the deadline.
    fn spin_sleep(d: Duration) {
        let end = Instant::now() + d;
        if d > Duration::from_micros(1500) {
            std::thread::sleep(d - Duration::from_micros(1000));
        }
        while Instant::now() < end {
            std::thread::yield_now();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn init_data_shape() {
        assert_eq!(INIT.len(), INIT_PACKETS * PKT);
        let p50 = init_packet(49, 50, 900.0);
        assert_eq!(p50[4], 0x0e);
        assert_eq!(f32::from_le_bytes(p50[6..10].try_into().unwrap()), 900.0);
        assert_eq!(p50[5], 50);
        assert_eq!(init_packet(66, 67, 900.0)[4], 0x04);
        assert_eq!(init_packet(67, 68, 900.0)[4], 0x03);
        // Only the range packet is patched.
        assert_eq!(&init_packet(0, 1, 900.0)[6..], &INIT[6..PKT]);
    }

    #[test]
    fn stream_layout() {
        let mut w = [CENTER; WINDOW];
        w[WINDOW - 1] = 0x1234;
        let p = stream_packet(7, 0x8001, &w, 4);
        assert_eq!(&p[..6], &[1, 0, 0, 0, 1, 7]);
        assert_eq!(&p[6..10], &[0x01, 0x80, 0x01, 0x80]);
        assert_eq!((p[10], p[11]), (4, 0x0d));
        assert_eq!(&p[60..64], &[0x34, 0x12, 0x34, 0x12]);
        let idle = stream_packet(8, CENTER, &w, 0);
        assert!(idle[10..].iter().all(|&b| b == 0));
    }

    #[test]
    fn spring_pulls_to_center() {
        assert!(force(0.5, 0.0, 0.5, 0.0) > 0.0); // turned right -> pull left (positive)
        assert!(force(-0.5, 0.0, 0.5, 0.0) < 0.0);
        assert!(torque(0.5, 1.0, false) > CENTER);
        assert!(torque(0.5, 1.0, true) < CENTER);
        assert_eq!(to_u16(0.0), CENTER);
        assert_eq!(to_u16(-1.0), 1);
    }

    #[test]
    fn shaper_outputs_4khz_and_removes_dc() {
        let mut s = Shaper::new(48000.0);
        let mut n = 0;
        let mut last = 1.0;
        let input = vec![0.5f32; 48000];
        s.push(&input, |v| {
            n += 1;
            last = v;
        });
        assert!((3990..=4010).contains(&n), "{n}");
        assert!(last.abs() < 0.05, "DC not removed: {last}");
    }
}
