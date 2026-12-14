G923Uni gets a window, a built-in updater, and TrueForce from game audio.

**TrueForce (beta)**
- Plays game audio (engine, kerbs, impacts) through the G923's TrueForce channel, in any game.
- Turn it on in Feedback → TrueForce. G HUB must be closed (including its tray icon); the app waits until it is.
- While TrueForce runs, the G923 ignores the game's own force feedback, so G923Uni supplies the steering force from its spring, damper and vibration settings.
- Not yet tested on a real wheel. If the spring pushes away from center, turn on "Reverse steering force".

**App window**
- Connection status and Start/Stop, live steering/pedals/buttons, and a 10-second trace of throttle, brake and steering.
- All settings apply live; Save keeps them.

**Built-in updater**
- Checks GitHub Releases when the app opens, downloads the new exe, verifies it against GitHub's SHA-256, swaps it in and restarts.

**License:** G923Uni is now GPL-2.0-only, because TrueForce uses the protocol work and captured start-up data of the logitech-trueforce-linux-driver project (LGPL-2.1-or-later), with G923 findings from Trueforce For All (GPL-2.0-only).

Do not run G923Uni while playing a game that already reads the wheel directly (for example Race Driver: GRID with its wheel layout).
