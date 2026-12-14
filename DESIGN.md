# G923Uni design brief

Written with the [Impeccable](https://github.com/pbakaus/impeccable) design rules as a guide.

## Surface and mode

One desktop window, **Operate** mode: the user has a job to do (get the wheel working,
check it, tune it) and then goes racing. Standard controls only: buttons, sliders,
checkboxes, tabs. Nothing is reinvented for flavor.

## Scene

A sim rig or desk, often in a dim room, glanced at from the seat with hands on the wheel.
That is why the theme is dark (chosen for the room, not by habit), the live readouts are large, and
the connection state is readable from arm's length.

## Type

One family, **Barlow**, for everything: labels, headings, buttons. Its roots in road
signage suit the subject, and it stays clear at small sizes. **IBM Plex Mono** only for
numbers that change (percentages, raw axis values, button numbers), so digits do not jitter
as they update. Fixed scale, about 1.2 between steps: 13 / 15 / 18 / 22.

## Color roles

Restrained. Color means something every time it appears.

| Role | Value | Use |
| --- | --- | --- |
| Canvas | `#141518` | Main work area |
| Panel | `#1C1D21` | Settings side panel, top bar (the second neutral layer) |
| Raised | `#25272C` | Inputs, slider rails, trace background |
| Border | `#34363D` | Separators |
| Text | `#ECEAE4` | Primary text |
| Text secondary | `#A9A69E` | Labels and hints (warm, never a cold gray) |
| Accent, pit-lane amber | `#F0A31A` | Primary action, selected tab, focus, slider fill |
| Throttle | `#3DD68C` | Throttle bar and trace; "connected" state |
| Brake | `#FF5A4E` | Brake bar and trace; error state |
| Steering | `#7AB8FF` | Steering bar and trace |
| Clutch | `#C7B9A0` | Clutch bar |

Throttle green and brake red follow motorsport telemetry conventions. Every colored value is also
labeled in text, so nothing is coded by color alone.

## Layout

- **Top bar:** product name, the connection status as words ("Connected: G923 Racing Wheel..."),
  and the one primary action, Start or Stop.
- **Main area (live):** steering, then pedals, then the input trace, then the buttons
  currently pressed with the Xbox button each one sends. This is what you look at while
  testing.
- **Side panel (settings):** tabs for Steering, Pedals, Buttons and Force feedback.
  Changes apply live; Save writes `g923uni.toml`, Revert reloads it.

## Signature element

The **input trace**: a scrolling strip of the last ten seconds of throttle, brake and steering,
the way a motorsport data logger draws a lap. It is not decoration. It shows that input is
flowing, how far each pedal really travels, and whether the steering is centered. It is the one
distinctive element on a screen that is otherwise standard.

## States

- **Not started:** explains what Start does.
- **Waiting for the wheel:** says what to check (USB, G HUB, the PC/PS mode switch).
- **ViGEmBus missing:** names the driver and links to its download.
- **Connected:** live readouts move; the force-feedback state is shown in words.
- **Unsaved changes:** Save and Revert become active only when something changed.

## Motion

None beyond the live data itself. Readouts update at the screen's refresh rate.
