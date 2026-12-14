# G923Uni

Use a Logitech G923 in games that don't support it.

G923Uni runs in the background, reads the wheel and pedals, and presents them to Windows as a
**virtual Xbox 360 controller**. Any game that works with an Xbox controller will then work with the
wheel. Vibration the game sends to that controller is played back through the wheel as force
feedback, alongside a light centering spring so the wheel never feels dead.

> Status: v0.2, pre-release. It builds and its mapping and updater logic are unit-tested, but the
> virtual-controller path has not yet been tested in a game with the real wheel.

## Requirements

- Windows 10 or 11, 64-bit
- [ViGEmBus driver](https://github.com/nefarius/ViGEmBus/releases) (x360ce v4 installs it too)
- Logitech G HUB, with the wheel working in `joy.cpl`
- Close x360ce and any other controller emulators while using G923Uni

## Usage

Open `g923uni.exe`. The window shows whether the wheel is connected, a live view of steering,
pedals and buttons, and a trace of the last ten seconds of input. Settings are on the right and
apply as you change them; Save keeps them. Then launch the game and choose its Xbox / gamepad
controls.

Don't run G923Uni with a game that already reads the wheel directly: the virtual Xbox controller
becomes a second input and the two fight.

```
g923uni            open the app
g923uni --demo     open the app with simulated input (no wheel or driver needed)
g923uni --run      run the bridge without a window (Ctrl+C to stop)
g923uni --list     list game controllers with their exact DirectInput names
g923uni --monitor  show live axes and the numbers of pressed buttons
```

## Updates

The app checks GitHub Releases when it opens (turn this off on the App tab). When a newer version
exists, the status bar offers it; the update is downloaded, checked against the SHA-256 GitHub
publishes for the file, swapped in beside the running exe, and applied on restart.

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

## Design

The window follows [DESIGN.md](DESIGN.md), written with the
[Impeccable](https://github.com/pbakaus/impeccable) design rules. Fonts: Barlow and IBM Plex Mono
(SIL Open Font License, see `assets/fonts/`).

## Roadmap

- Per-game profiles switched automatically when a game starts
- Config writer for old Codemasters games (GRID, DiRT) that match wheels by name
- Tray icon
- Optional automatic HidHide setup
