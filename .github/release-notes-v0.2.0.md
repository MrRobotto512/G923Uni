G923Uni now has a window.

- **App window**: connection status and Start/Stop at the top, a live view of steering, pedals and pressed buttons, and a scrolling trace of the last ten seconds of throttle, brake and steering.
- **Settings that apply live**: steering range, deadzone and curve; pedal axes, deadzone and clutch; button mapping (press a wheel button to see its number); force feedback spring, damper, vibration and overall strength. Save writes `g923uni.toml`.
- **Built-in updater**: checks GitHub Releases when the app opens (can be turned off), shows the release notes, downloads the new exe, verifies it against GitHub's published SHA-256, swaps it in and restarts.
- **Demo mode** (`g923uni --demo`) to try the app without the wheel or the driver.
- The command-line options still work: `--run` (no window), `--list`, `--monitor`.

Still not tested against the real wheel in an Xbox-controller game, so this is a pre-release. Do not run G923Uni while playing a game that already reads the wheel directly (for example Race Driver: GRID with its wheel layout): its virtual Xbox controller is a second input and can fight the wheel.
