TrueForce now keeps the game's own force feedback.

**Game force feedback pass-through (USBPcap)**
- While TrueForce runs, the G923 ignores the force feedback a game sends. G923Uni now reads that force off the USB bus with USBPcap, rebuilds the effects the wheel would have played (constant and variable forces, springs, dampers, friction, auto-centering), and puts them into the TrueForce stream with the game audio on top.
- On by default with TrueForce. Needs [USBPcap](https://desowin.org/usbpcap/) installed and G923Uni running as administrator; the Feedback tab has a "Restart as administrator" button and a download link.
- Per-effect strength sliders (game forces, centering spring, damper, friction).
- When no game force is coming through (Xbox-controller games through G923Uni), the stream falls back to G923Uni's own spring and damper.
- Supports both G923 models: the PlayStation/PC model's classic force protocol and the Xbox/PC model's HID++ force report. Periodic effects (sine, square, sawtooth) are not rebuilt yet.

Decoding and the capture approach follow [Trueforce For All](https://github.com/Mhytee/Trueforce-For-All) (GPL-2.0-only). Not yet tested on a real wheel: if the wheel pushes away from center, turn on "Reverse steering force".
