//! The bridge loop on its own thread: wheel in, virtual Xbox 360 controller
//! out, vibration back to the wheel. The GUI and the command line both drive
//! it through `Bridge` and read its state through `Snapshot`.
//!
//! `Source::Demo` feeds simulated input and needs no hardware or drivers; it
//! is how the GUI is previewed off Windows.

use crate::config::Config;
use crate::mapping::{Mapper, Pad};
use crate::wheel::WheelState;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(not(windows), allow(dead_code))]
pub enum Status {
    Stopped,
    Starting,
    /// The ViGEmBus driver is missing or would not create a controller.
    NoDriver(String),
    /// Running, but the wheel is not connected (yet).
    Waiting,
    Connected { name: String, ffb: bool },
    Error(String),
}

#[derive(Clone, Debug)]
pub struct Snapshot {
    pub status: Status,
    pub wheel: Option<WheelState>,
    pub pad: Pad,
    /// Large and small motor values the game is sending (0..255).
    pub rumble: (u8, u8),
    pub tf: crate::trueforce::TfState,
    pub tap: TapView,
}

/// Platform-independent view of the USBPcap pass-through state, for the UI.
#[derive(Clone, Debug, PartialEq, Default)]
#[cfg_attr(not(windows), allow(dead_code))]
pub enum TapView {
    #[default]
    Off,
    NotInstalled,
    NeedsAdmin,
    Searching,
    NotFound,
    Capturing { game_ffb: bool },
    Failed(String),
}

impl Default for Snapshot {
    fn default() -> Self {
        Snapshot { status: Status::Stopped, wheel: None, pad: Pad::default(), rumble: (0, 0), tf: crate::trueforce::TfState::Off, tap: TapView::Off }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Source {
    Wheel,
    Demo,
}

struct Shared {
    snap: Mutex<Snapshot>,
    cfg: Mutex<Config>,
    cfg_version: AtomicU64,
    stop: AtomicBool,
}

pub struct Bridge {
    shared: Arc<Shared>,
    handle: Option<JoinHandle<()>>,
    source: Source,
}

impl Bridge {
    pub fn new(cfg: Config, source: Source) -> Self {
        Bridge {
            shared: Arc::new(Shared {
                snap: Mutex::new(Snapshot::default()),
                cfg: Mutex::new(cfg),
                cfg_version: AtomicU64::new(0),
                stop: AtomicBool::new(false),
            }),
            handle: None,
            source,
        }
    }

    pub fn source(&self) -> Source {
        self.source
    }

    pub fn is_running(&self) -> bool {
        self.handle.as_ref().is_some_and(|h| !h.is_finished())
    }

    pub fn start(&mut self) {
        if self.is_running() {
            return;
        }
        self.shared.stop.store(false, Ordering::SeqCst);
        set_status(&self.shared, Status::Starting);
        let shared = self.shared.clone();
        let source = self.source;
        self.handle = Some(std::thread::spawn(move || {
            match source {
                Source::Demo => run_demo(&shared),
                Source::Wheel => run_wheel(&shared),
            }
            let mut s = shared.snap.lock().unwrap();
            // Keep a driver or error message visible after the thread ends.
            if matches!(s.status, Status::Starting | Status::Waiting | Status::Connected { .. }) {
                s.status = Status::Stopped;
            }
            s.wheel = None;
            s.pad = Pad::default();
            s.rumble = (0, 0);
            s.tf = crate::trueforce::TfState::Off;
            s.tap = TapView::Off;
        }));
    }

    pub fn stop(&mut self) {
        self.shared.stop.store(true, Ordering::SeqCst);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
        set_status(&self.shared, Status::Stopped);
    }

    /// Apply new settings to the running bridge.
    pub fn set_config(&self, cfg: Config) {
        *self.shared.cfg.lock().unwrap() = cfg;
        self.shared.cfg_version.fetch_add(1, Ordering::SeqCst);
    }

    pub fn snapshot(&self) -> Snapshot {
        self.shared.snap.lock().unwrap().clone()
    }
}

impl Drop for Bridge {
    fn drop(&mut self) {
        self.stop();
    }
}

fn set_status(shared: &Shared, st: Status) {
    shared.snap.lock().unwrap().status = st;
}

fn publish(shared: &Shared, wheel: Option<WheelState>, pad: Pad, rumble: (u8, u8)) {
    let mut s = shared.snap.lock().unwrap();
    s.wheel = wheel;
    s.pad = pad;
    s.rumble = rumble;
}

/// Simulated driving: a lap-like loop of corners, throttle and braking.
fn run_demo(shared: &Shared) {
    let t0 = Instant::now();
    let mut seen = u64::MAX;
    let mut mapper = None;
    set_status(
        shared,
        Status::Connected { name: "G923 Racing Wheel for PlayStation and PC (demo)".into(), ffb: true },
    );
    while !shared.stop.load(Ordering::SeqCst) {
        let v = shared.cfg_version.load(Ordering::SeqCst);
        if v != seen {
            seen = v;
            mapper = Some(Mapper::new(&shared.cfg.lock().unwrap()));
        }
        let t = t0.elapsed().as_secs_f32();
        let s = demo_state(t);
        let pad = mapper.as_ref().unwrap().map(&s);
        let rumble = if (t % 6.0) < 0.5 { (180, 40) } else { (0, 0) };
        publish(shared, Some(s), pad, rumble);
        let (tf_on, pt) = {
            let c = shared.cfg.lock().unwrap();
            (c.trueforce.enabled, c.trueforce.passthrough)
        };
        shared.snap.lock().unwrap().tap = if tf_on && pt { TapView::Capturing { game_ffb: (t % 12.0) > 3.0 } } else { TapView::Off };
        shared.snap.lock().unwrap().tf = if tf_on {
            crate::trueforce::TfState::Streaming { level: (0.35 + 0.3 * (t * 7.0).sin().abs()).min(1.0) }
        } else {
            crate::trueforce::TfState::Off
        };
        std::thread::sleep(Duration::from_millis(4));
    }
}

pub fn demo_state(t: f32) -> WheelState {
    use crate::wheel::AXIS_MAX;
    let m = AXIS_MAX as f32;
    let lap = t % 12.0;
    // Steering: two corners per lap plus small corrections.
    let steer = (t * 0.55).sin() * 0.55 + (t * 2.3).sin() * 0.05;
    // Brake hard before each corner, throttle out of it.
    let brake = if (lap % 6.0) < 0.9 { 1.0 - (lap % 6.0) / 0.9 * 0.4 } else { 0.0 };
    let throttle = if brake > 0.0 { 0.0 } else { ((lap % 6.0 - 0.9) / 1.4).clamp(0.0, 1.0) * 0.92 };
    let mut s = WheelState { x: (steer * m) as i32, ..WheelState::default() };
    // Pedals read maximum when released.
    s.y = (m - throttle * 2.0 * m) as i32;
    s.rz = (m - brake * 2.0 * m) as i32;
    if (lap % 6.0) > 2.2 && (lap % 6.0) < 2.4 {
        s.buttons[4] = 0x80; // right paddle: upshift
    }
    if (lap % 6.0) < 0.25 {
        s.buttons[5] = 0x80; // left paddle: downshift
    }
    s
}

#[cfg(not(windows))]
fn run_wheel(shared: &Shared) {
    set_status(shared, Status::Error("Wheel input needs Windows. Use the demo to preview.".into()));
}

#[cfg(windows)]
fn run_wheel(shared: &Shared) {
    use crate::wheel::{DeviceInfo, DirectInput, Wheel};
    use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::Media::{timeBeginPeriod, timeEndPeriod};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::WindowsAndMessaging::*;
    use windows::core::w;

    unsafe extern "system" fn wndproc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        unsafe { DefWindowProcW(h, m, w, l) }
    }
    fn pump() {
        unsafe {
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }
    fn find(di: &DirectInput, needle: &str) -> Option<DeviceInfo> {
        let n = needle.to_lowercase();
        di.list().into_iter().find(|d| {
            d.product_name.to_lowercase().contains(&n) || d.instance_name.to_lowercase().contains(&n)
        })
    }
    fn to_x(p: Pad) -> vigem_client::XGamepad {
        vigem_client::XGamepad {
            buttons: vigem_client::XButtons { raw: p.buttons },
            left_trigger: p.left_trigger,
            right_trigger: p.right_trigger,
            thumb_lx: p.thumb_lx,
            thumb_ly: p.thumb_ly,
            thumb_rx: p.thumb_rx,
            thumb_ry: p.thumb_ry,
        }
    }

    // Virtual controller first: without the driver there is nothing to do.
    let client = match vigem_client::Client::connect() {
        Ok(c) => c,
        Err(e) => {
            set_status(shared, Status::NoDriver(format!("{e:?}")));
            return;
        }
    };
    let mut pad = vigem_client::XTarget::new(client, vigem_client::TargetId::XBOX360_WIRED);
    if let Err(e) = pad.plugin().and_then(|_| pad.wait_ready()) {
        set_status(shared, Status::NoDriver(format!("{e:?}")));
        return;
    }
    let rumble = Arc::new(std::sync::atomic::AtomicU32::new(0));
    let notif = {
        let r = rumble.clone();
        pad.request_notification().ok().map(|n| {
            n.spawn_thread(move |_, d| {
                r.store(((d.large_motor as u32) << 8) | d.small_motor as u32, Ordering::Relaxed);
            })
        })
    };

    // DirectInput wants a top-level window, even in background mode. Never shown.
    let (hinst, hwnd) = unsafe {
        let hinst: HINSTANCE = match GetModuleHandleW(None) {
            Ok(h) => h.into(),
            Err(e) => {
                set_status(shared, Status::Error(e.to_string()));
                return;
            }
        };
        let class = w!("G923UniBridge");
        let wc = WNDCLASSW { lpfnWndProc: Some(wndproc), hInstance: hinst, lpszClassName: class, ..Default::default() };
        RegisterClassW(&wc);
        match CreateWindowExW(WINDOW_EX_STYLE(0), class, w!("G923Uni"), WS_POPUP, 0, 0, 0, 0, None, None, Some(hinst), None) {
            Ok(h) => (hinst, h),
            Err(e) => {
                set_status(shared, Status::Error(format!("helper window: {e}")));
                return;
            }
        }
    };
    let di = match DirectInput::new(hinst) {
        Ok(d) => d,
        Err(e) => {
            set_status(shared, Status::Error(format!("DirectInput: {e}")));
            return;
        }
    };

    unsafe { timeBeginPeriod(1) };
    set_status(shared, Status::Waiting);
    let mut cfg = shared.cfg.lock().unwrap().clone();
    let mut mapper = Mapper::new(&cfg);
    let mut seen = shared.cfg_version.load(Ordering::SeqCst);
    let mut wheel: Option<Wheel> = None;
    let mut tf: Option<crate::trueforce::TrueForce> = None;
    let mut tap: Option<crate::ffbtap::Tap> = None;
    let mut last_search = Instant::now() - Duration::from_secs(10);

    while !shared.stop.load(Ordering::SeqCst) {
        let tick = Instant::now();
        pump();

        let v = shared.cfg_version.load(Ordering::SeqCst);
        if v != seen {
            seen = v;
            let new = shared.cfg.lock().unwrap().clone();
            if new.device.name_contains != cfg.device.name_contains || new.ffb.enabled != cfg.ffb.enabled {
                wheel = None; // reconnect with the new device filter / FFB mode
                set_status(shared, Status::Waiting);
                last_search = Instant::now() - Duration::from_secs(10);
            } else if let Some(w) = wheel.as_mut() {
                w.update_conditions(new.ffb.spring, new.ffb.damper, new.ffb.gain);
            }
            if let Some(t) = &tf {
                *t.params.lock().unwrap() = new.trueforce.params(&new.ffb);
            }
            if !new.trueforce.enabled {
                tf = None; // stops the stream and hands force back to the normal path
            }
            if !new.trueforce.enabled || !new.trueforce.passthrough || new.trueforce.usbpcap_path != cfg.trueforce.usbpcap_path {
                tap = None;
            }
            mapper = Mapper::new(&new);
            cfg = new;
        }
        // TrueForce runs only while the wheel is connected and it is switched on.
        if cfg.trueforce.enabled && wheel.is_some() && tf.is_none() {
            tf = Some(crate::trueforce::TrueForce::start(cfg.trueforce.params(&cfg.ffb)));
        } else if wheel.is_none() {
            tf = None;
        }
        // USB capture of the game's force feedback runs alongside the TrueForce stream.
        if tf.is_some() && cfg.trueforce.passthrough && tap.is_none() {
            let t = crate::ffbtap::Tap::start(cfg.trueforce.usbpcap_path.clone());
            if let Some(s) = &tf {
                *s.game.lock().unwrap() = Some(t.ffb.clone());
            }
            tap = Some(t);
        } else if tf.is_none() {
            tap = None;
        }

        if wheel.is_none() && last_search.elapsed() >= Duration::from_secs(2) {
            last_search = Instant::now();
            if let Some(info) = find(&di, &cfg.device.name_contains) {
                if let Ok(mut w) = di.open(&info, hwnd, cfg.ffb.enabled) {
                    if w.ffb.is_some() {
                        w.start_effects(cfg.ffb.spring, cfg.ffb.damper, cfg.ffb.gain);
                    }
                    set_status(shared, Status::Connected { name: info.product_name.clone(), ffb: w.ffb.is_some() });
                    wheel = Some(w);
                }
            }
        }

        if let Some(w) = wheel.as_mut() {
            match w.poll() {
                Ok(state) => {
                    let out = mapper.map(&state);
                    let _ = pad.update(&to_x(out));
                    let r = rumble.load(Ordering::Relaxed);
                    let r = ((r >> 8) as u8, (r & 0xFF) as u8);
                    w.set_rumble(r.0, r.1, cfg.ffb.rumble_gain);
                    publish(shared, Some(state), out, r);
                    let tf_state = match &tf {
                        Some(t) => {
                            t.pos.store(state.x, Ordering::Relaxed);
                            t.rumble.store(((r.0 as u32) << 8) | r.1 as u32, Ordering::Relaxed);
                            t.state()
                        }
                        None => crate::trueforce::TfState::Off,
                    };
                    let tap_view = match tap.as_ref().map(|t| t.state()) {
                        None | Some(crate::ffbtap::TapState::Off) => TapView::Off,
                        Some(crate::ffbtap::TapState::NotInstalled) => TapView::NotInstalled,
                        Some(crate::ffbtap::TapState::NeedsAdmin) => TapView::NeedsAdmin,
                        Some(crate::ffbtap::TapState::Searching) => TapView::Searching,
                        Some(crate::ffbtap::TapState::NotFound) => TapView::NotFound,
                        Some(crate::ffbtap::TapState::Capturing { game_ffb, .. }) => TapView::Capturing { game_ffb },
                        Some(crate::ffbtap::TapState::Failed(e)) => TapView::Failed(e),
                    };
                    let mut sn = shared.snap.lock().unwrap();
                    sn.tf = tf_state;
                    sn.tap = tap_view;
                }
                Err(_) => {
                    let _ = pad.update(&Default::default());
                    wheel = None;
                    publish(shared, None, Pad::default(), (0, 0));
                    set_status(shared, Status::Waiting);
                }
            }
        }

        let period = Duration::from_micros(1_000_000 / cfg.timing.rate_hz.max(1) as u64);
        if let Some(rest) = period.checked_sub(tick.elapsed()) {
            std::thread::sleep(rest);
        }
    }

    drop(tap);
    drop(tf); // ends the TrueForce stream first
    drop(wheel); // stops force feedback
    unsafe {
        timeEndPeriod(1);
        let _ = DestroyWindow(hwnd);
    }
    let _ = pad.unplug();
    drop(pad); // ends the notification thread
    if let Some(t) = notif {
        let _ = t.join();
    }
}
