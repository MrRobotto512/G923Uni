# G923Uni

Use a Logitech G923 in games that don't support it.

G923Uni runs in the background, reads the wheel and pedals, and presents them to Windows as a
**virtual Xbox 360 controller**. Any game that works with an Xbox controller will then work with the
wheel. Vibration the game sends to that controller is played back through the wheel as force
feedback, alongside a light centering spring so the wheel never feels dead.

> Status: v0.1, first version. It builds and its mapping logic is unit-tested, but it has not
> yet been tested against real hardware.

## Requirements

- Windows 10 or 11, 64-bit
- [ViGEmBus driver](https://github.com/nefarius/ViGEmBus/releases) (x360ce v4 installs it too)
- Logitech G HUB, with the wheel working in `joy.cpl`
- Close x360ce and any other controller emulators while using G923Uni

## Usage

```
g923uni            run the bridge (Ctrl+C to stop)
g923uni --list     list game controllers with their exact DirectInput names
g923uni --monitor  show live axes and the numbers of pressed buttons
```

Start `g923uni.exe`, wait for `Connected: ...`, then launch the game and choose the Xbox / gamepad
controls.

`--list` is also useful for old games that match wheels by name (Race Driver: GRID, DiRT, etc.):
it prints the exact product name the game sees.

## Default mapping (G923 PlayStation/PC version)

| Wheel | Xbox 360 |
| --- | --- |
| Steering | Left stick X |
| Throttle / Brake | RT / LT |
| Clutch | not mapped (see `clutch_to`) |
| Cross / Circle / Square / Triangle | A / B / X / Y |
| Right / left paddle | RB / LB |
| Options / Share | Start / Back |
| R3 / L3 | Right / left stick click |
| PS button | Guide |
| D-pad | D-pad |

Everything is configurable in `g923uni.toml`, created next to the exe on first run: button
mapping, steering deadzone, curve and range, pedal axes, clutch, and the spring, damper and
vibration strengths. Use `--monitor` to find a button's number.

## Limitations

- The virtual controller is a gamepad, so games see a stick and triggers, not a wheel.
  Steering precision is limited to what the game's gamepad handling allows.
- Force feedback is built from the game's vibration plus a fixed spring and damper.
  Games send no real steering forces to an Xbox controller, so this cannot match native support.
- Games that support DirectInput wheels may see both the real wheel and the virtual controller.
  Bind controls from only one of them, or hide the real wheel from that game with
  [HidHide](https://github.com/nefarius/HidHide).
- G923Uni holds the wheel in exclusive mode to drive force feedback, so a game that also wants
  exclusive force feedback on the real wheel will not get it while G923Uni runs.

## Building

```
cargo build --release
```

On Linux, cross-compile with mingw-w64:

```
rustup target add x86_64-pc-windows-gnu
cargo build --release --target x86_64-pc-windows-gnu
```

GitHub Actions builds `g923uni.exe` on every push to `main` (see the workflow's artifacts).

## Roadmap

- Per-game profiles switched automatically when a game starts
- Config writer for old Codemasters games (GRID, DiRT) that match wheels by name
- Tray icon and settings window
- Optional automatic HidHide setup
