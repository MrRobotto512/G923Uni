//! G923Uni: makes a Logitech G923 usable in games that only support Xbox
//! controllers, by mirroring it to a virtual Xbox 360 controller (ViGEmBus)
//! and turning the game's vibration into wheel force feedback.

// No console window when started normally; command-line flags attach to the
// parent console instead (see `attach_console`).
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod bridge;
mod config;
mod ffbtap;
mod gui;
mod mapping;
mod trueforce;
mod updater;
mod wheel;

use bridge::{Bridge, Source, Status};

const HELP: &str = "G923Uni - use a Logitech G923 as a virtual Xbox 360 controller

Usage:
  g923uni            Open the app
  g923uni --demo     Open the app with simulated input (no wheel or driver needed)
  g923uni --run      Run the bridge without a window (Ctrl+C to stop)
  g923uni --list     List game controllers with their exact DirectInput names
  g923uni --monitor  Show live wheel axes and pressed button numbers
  g923uni --help     This text

Settings live in g923uni.toml next to the exe (created on first run).
Requires the ViGEmBus driver: https://github.com/nefarius/ViGEmBus/releases";

fn main() {
    updater::cleanup_old();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let flag = args.first().map(String::as_str);
    if flag.is_some_and(|f| f != "--demo") {
        attach_console();
    }
    let code = match flag {
        None => open_gui(if cfg!(windows) { Source::Wheel } else { Source::Demo }),
        Some("--demo") => open_gui(Source::Demo),
        Some("--run") => run_headless(),
        Some("--list") => cli::list(),
        Some("--monitor") => cli::monitor(),
        Some("--help") | Some("-h") => {
            println!("{HELP}");
            0
        }
        Some(other) => {
            eprintln!("Unknown option {other}\n\n{HELP}");
            2
        }
    };
    std::process::exit(code);
}

fn open_gui(source: Source) -> i32 {
    let (cfg, path) = match config::load() {
        Ok(c) => c,
        Err(e) => {
            // Bad settings should not lock the user out: open with defaults.
            eprintln!("{e}");
            (config::defaults(), config::config_path())
        }
    };
    match gui::run(cfg, path, source) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("Could not open the window: {e}");
            1
        }
    }
}

fn run_headless() -> i32 {
    let (cfg, path) = match config::load() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("{e}");
            return 1;
        }
    };
    println!("G923Uni {} - settings: {}", env!("CARGO_PKG_VERSION"), path.display());
    let running = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
    let r = running.clone();
    let _ = ctrlc::set_handler(move || r.store(false, std::sync::atomic::Ordering::SeqCst));
    let mut bridge = Bridge::new(cfg, Source::Wheel);
    bridge.start();
    let mut last = None;
    while running.load(std::sync::atomic::Ordering::SeqCst) && bridge.is_running() {
        let st = bridge.snapshot().status;
        if last.as_ref() != Some(&st) {
            match &st {
                Status::Waiting => println!("Virtual Xbox 360 controller ready. Waiting for the wheel..."),
                Status::Connected { name, ffb } => {
                    println!("Connected: {name}{}", if *ffb { ", force feedback on" } else { "" })
                }
                Status::NoDriver(e) => println!(
                    "ViGEmBus driver not found ({e}). Install it: https://github.com/nefarius/ViGEmBus/releases"
                ),
                Status::Error(e) => println!("Error: {e}"),
                _ => {}
            }
            last = Some(st);
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    let failed = matches!(bridge.snapshot().status, Status::NoDriver(_) | Status::Error(_));
    bridge.stop();
    if failed { 1 } else { 0 }
}

#[cfg(windows)]
fn attach_console() {
    use windows::Win32::System::Console::{ATTACH_PARENT_PROCESS, AttachConsole};
    unsafe {
        let _ = AttachConsole(ATTACH_PARENT_PROCESS);
    }
}

#[cfg(not(windows))]
fn attach_console() {}

#[cfg(not(windows))]
mod cli {
    pub fn list() -> i32 {
        eprintln!("--list needs Windows.");
        1
    }
    pub fn monitor() -> i32 {
        eprintln!("--monitor needs Windows.");
        1
    }
}

#[cfg(windows)]
mod cli {
    use crate::config;
    use crate::wheel::DirectInput;
    use std::io::Write;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Duration;
    use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::WindowsAndMessaging::*;
    use windows::core::w;

    unsafe extern "system" fn wndproc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        unsafe { DefWindowProcW(h, m, w, l) }
    }

    fn hidden_window() -> Option<(HINSTANCE, HWND)> {
        unsafe {
            let hinst: HINSTANCE = GetModuleHandleW(None).ok()?.into();
            let class = w!("G923UniCli");
            let wc = WNDCLASSW { lpfnWndProc: Some(wndproc), hInstance: hinst, lpszClassName: class, ..Default::default() };
            RegisterClassW(&wc);
            let hwnd = CreateWindowExW(WINDOW_EX_STYLE(0), class, w!("G923Uni"), WS_POPUP, 0, 0, 0, 0, None, None, Some(hinst), None).ok()?;
            Some((hinst, hwnd))
        }
    }

    pub fn list() -> i32 {
        let Some((hinst, _)) = hidden_window() else { return 1 };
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
        let Some((hinst, hwnd)) = hidden_window() else { return 1 };
        let Ok(di) = DirectInput::new(hinst) else { return 1 };
        let needle = cfg.device.name_contains.to_lowercase();
        let Some(info) = di.list().into_iter().find(|d| d.product_name.to_lowercase().contains(&needle)) else {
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
        let running = Arc::new(AtomicBool::new(true));
        let r = running.clone();
        let _ = ctrlc::set_handler(move || r.store(false, Ordering::SeqCst));
        while running.load(Ordering::SeqCst) {
            unsafe {
                let mut msg = MSG::default();
                while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
            if let Ok(s) = wheel.poll() {
                let pressed: Vec<String> = (0..128u8).filter(|&b| s.button(b)).map(|b| b.to_string()).collect();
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
}
