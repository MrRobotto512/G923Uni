# tf_init.bin

The 68 TrueForce start-up packets (64 bytes each) that G HUB sends before streaming,
extracted from `userspace/libtrueforce/src/tf_init_data.h` of the
[logitech-trueforce-linux-driver](https://github.com/mescon/logitech-trueforce-linux-driver)
project (LGPL-2.1-or-later). The packets were captured from Logitech G HUB by that project's
contributors. G923Uni replays them unchanged except for the sequence byte (offset 5) and the
operating-range float of the type-0x0e packet.
