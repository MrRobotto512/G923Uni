First release: use a Logitech G923 as a virtual Xbox 360 controller.

**Not yet tested on real hardware**, so this is marked as a pre-release.

- Reads the wheel in the background via DirectInput (works while a game has focus)
- Mirrors it to a ViGEmBus virtual Xbox 360 controller
- Game vibration becomes wheel force feedback, plus a centering spring and damper
- `g923uni.toml` (created on first run) for button map, steering curve/deadzone/range, pedals, clutch and FFB strengths
- `--list` prints exact controller names; `--monitor` shows live axes and button numbers

Requires the [ViGEmBus driver](https://github.com/nefarius/ViGEmBus/releases). Close x360ce and other controller emulators first. See the README for the default mapping and limitations.
