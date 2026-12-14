//! G923Uni: makes a Logitech G923 usable in games that only support Xbox
//! controllers, by mirroring it to a virtual Xbox 360 controller (ViGEmBus)
//! and turning the game's vibration into wheel force feedback.

mod config;
mod mapping;
mod wheel;

#[cfg(not(windows))]
fn main() {
    eprintln!("G923Uni runs on Windows only.");
    std::process::exit(1);
}

#[cfg(windows)]
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let code = match args.first().map(String::as_str) {
        Some("--list") => app::list(),
        Some("--monitor") => app::monitor(),
        Some("--help") | Some("-h") => {
            println!("{}", HELP);
            0
        }
        None => app::run(),
        Some(other) => {
            eprintln!("Unknown option {other}\n\n{HELP}");
            2
        }
    };
    std::process::exit(code);
}

#[cfg(windows)]
const HELP: &str = "G923Uni - use a Logitech G923 as a virtual Xbox 360 controller

Usage:
  g923uni            Run the bridge (Ctrl+C to stop)
  g923uni --list     List game controllers with their exact DirectInput names
  g923uni --monitor  Show live wheel axes and pressed button numbers
  g923uni --help     This text

Settings live in g923uni.toml next to the exe (created on first run).
Requires the ViGEmBus driver: https://github.com/nefarius/ViGEmBus/releases";

#[cfg(windows)]
mod app {
    use crate::config;
    use crate::mapping::Mapper;
    use crate::wheel::{DeviceInfo, DirectInput, Wheel};
    use std::io::Write;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
    use std::time::{Duration, Instant};
    use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::Media::{timeBeginPeriod, timeEndPeriod};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::WindowsAndMessaging::*;
    use windows::core::w;

    unsafe extern "system" fn wndproc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        unsafe { DefWindowProcW(h, m, w, l) }
    }

    /// DirectInput needs a top-level window for its cooperative level, even in
    /// background mode. This one is never shown.
    fn hidden_window() -> Result<(HINSTANCE, HWND), String> {
        unsafe {
            let hinst: HINSTANCE = GetModuleHandleW(None).map_err(|e| e.to_string())?.into();
            let class = w!("G923UniHidden");
            let wc = WNDCLASSW { lpfnWndProc: Some(wndproc), hInstance: hinst, lpszClassName: class, ..Default::default() };
            RegisterClassW(&wc);
            let hwnd = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                class,
                w!("G923Uni"),
                WS_POPUP,
                0, 0, 0, 0,
                None, None, Some(hinst), None,
            )
            .map_err(|e| format!("could not create helper window: {e}"))?;
            Ok((hinst, hwnd))
        }
    }

    fn to_x(p: crate::mapping::Pad) -> vigem_client::XGamepad {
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

    fn ctrlc_flag() -> Arc<AtomicBool> {
        let running = Arc::new(AtomicBool::new(true));
        let r = running.clone();
        let _ = ctrlc::set_handler(move || r.store(false, Ordering::SeqCst));
        running
    }

    pub fn list() -> i32 {
        let Ok((hinst, _)) = hidden_window() else { return 1 };
        let di = match DirectInput::new(hinst) {
            Ok(d) => d,
            Err(e) => {
                eprintln!("DirectInput failed: {e}");
                return 1;
            }
        };
        let devs = di.list();
        if devs.is_empty() {
            println!("No game controllers found.");
        }
        for d in devs {
            println!("{}", d.product_name);
            if d.instance_name != d.product_name {
                println!("    instance name: {}", d.instance_name);
            }
            println!("    VID {:04X}  PID {:04X}", d.vid, d.pid);
        }
        0
    }

    pub fn monitor() -> i32 {
        let (cfg, _) = match config::load() {
            Ok(c) => c,
            Err(e) => {
                eprintln!("{e}");
                return 1;
            }
        };
        let Ok((hinst, hwnd)) = hidden_window() else { return 1 };
        let Ok(di) = DirectInput::new(hinst) else { return 1 };
        let Some(info) = find(&di, &cfg.device.name_contains) else {
            eprintln!("No controller matching \"{}\". Try --list.", cfg.device.name_contains);
            return 1;
        };
        let mut wheel = match di.open(&info, hwnd, false) {
            Ok(w) => w,
            Err(e) => {
                eprintln!("Could not open {}: {e}", info.product_name);
                return 1;
            }
        };
        println!("{} ({} axes, {} buttons). Ctrl+C to stop.\n", info.product_name, wheel.axes, wheel.buttons);
        let running = ctrlc_flag();
        while running.load(Ordering::SeqCst) {
            pump();
            if let Ok(s) = wheel.poll() {
                let pressed: Vec<String> =
                    (0..128u8).filter(|&b| s.button(b)).map(|b| b.to_string()).collect();
                print!(
                    "\rX {:>6}  Y {:>6}  Z {:>6}  Rz {:>6}  S0 {:>6}  POV {:>5}  buttons [{}]        ",
                    s.x, s.y, s.z, s.rz, s.slider[0],
                    if s.pov[0] & 0xFFFF == 0xFFFF { "-".to_string() } else { (s.pov[0] / 100).to_string() },
                    pressed.join(" ")
                );
                let _ = std::io::stdout().flush();
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        println!();
        0
    }

    pub fn run() -> i32 {
        let (cfg, path) = match config::load() {
            Ok(c) => c,
            Err(e) => {
                eprintln!("{e}");
                return 1;
            }
        };
        println!("G923Uni {} - settings: {}", env!("CARGO_PKG_VERSION"), path.display());

        let client = match vigem_client::Client::connect() {
            Ok(c) => c,
            Err(e) => {
                eprintln!(
                    "Could not connect to ViGEmBus ({e:?}).\n\
                     Install the ViGEmBus driver: https://github.com/nefarius/ViGEmBus/releases"
                );
                return 1;
            }
        };
        let mut pad = vigem_client::XTarget::new(client, vigem_client::TargetId::XBOX360_WIRED);
        if let Err(e) = pad.plugin().and_then(|_| pad.wait_ready()) {
            eprintln!("Could not create the virtual Xbox 360 controller: {e:?}");
            return 1;
        }

        // Rumble from the game arrives on a separate thread.
        let rumble = Arc::new(AtomicU32::new(0));
        let notif = {
            let r = rumble.clone();
            match pad.request_notification() {
                Ok(n) => Some(n.spawn_thread(move |_, d| {
                    r.store(((d.large_motor as u32) << 8) | d.small_motor as u32, Ordering::Relaxed);
                })),
                Err(e) => {
                    eprintln!("Vibration passthrough unavailable: {e:?}");
                    None
                }
            }
        };

        let (hinst, hwnd) = match hidden_window() {
            Ok(x) => x,
            Err(e) => {
                eprintln!("{e}");
                return 1;
            }
        };
        let di = match DirectInput::new(hinst) {
            Ok(d) => d,
            Err(e) => {
                eprintln!("DirectInput failed: {e}");
                return 1;
            }
        };

        let mapper = Mapper::new(&cfg);
        let running = ctrlc_flag();
        let period = Duration::from_micros(1_000_000 / cfg.timing.rate_hz as u64);
        unsafe { timeBeginPeriod(1) };

        let mut wheel: Option<Wheel> = None;
        let mut last_search = Instant::now() - Duration::from_secs(10);
        println!("Virtual Xbox 360 controller is plugged in. Waiting for the wheel... (Ctrl+C to stop)");

        while running.load(Ordering::SeqCst) {
            let tick = Instant::now();
            pump();

            if wheel.is_none() && last_search.elapsed() >= Duration::from_secs(2) {
                last_search = Instant::now();
                if let Some(info) = find(&di, &cfg.device.name_contains) {
                    match di.open(&info, hwnd, cfg.ffb.enabled) {
                        Ok(mut w) => {
                            if w.ffb.is_some() {
                                w.start_effects(cfg.ffb.spring, cfg.ffb.damper, cfg.ffb.gain);
                            } else if cfg.ffb.enabled {
                                println!("Note: force feedback unavailable (is another app holding the wheel?).");
                            }
                            println!(
                                "Connected: {} (VID {:04X} PID {:04X}){}",
                                info.product_name, info.vid, info.pid,
                                if w.ffb.is_some() { ", force feedback on" } else { "" }
                            );
                            wheel = Some(w);
                        }
                        Err(e) => eprintln!("Found {} but could not open it: {e}", info.product_name),
                    }
                }
            }

            if let Some(w) = wheel.as_mut() {
                match w.poll() {
                    Ok(state) => {
                        let _ = pad.update(&to_x(mapper.map(&state)));
                        let r = rumble.load(Ordering::Relaxed);
                        w.set_rumble((r >> 8) as u8, (r & 0xFF) as u8, cfg.ffb.rumble_gain);
                    }
                    Err(e) => {
                        println!("Wheel disconnected ({e}). Waiting for it to come back...");
                        let _ = pad.update(&Default::default());
                        wheel = None;
                    }
                }
            }

            if let Some(rest) = period.checked_sub(tick.elapsed()) {
                std::thread::sleep(rest);
            }
        }

        println!("Stopping...");
        drop(wheel); // stops force feedback
        unsafe { timeEndPeriod(1) };
        let _ = pad.unplug();
        drop(pad); // ends the notification thread
        if let Some(t) = notif {
            let _ = t.join();
        }
        0
    }
}
