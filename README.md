# POD Gold in Rust

> **Work in progress.** This port still has lots of problems. I'm working on it.

POD Gold (1997) recompiled to native code: your own copy of the game's EXE is translated to
the machine code of your computer when the program starts, and Windows and DirectX are
replaced by Rust code (OpenGL, winit, cpal, gilrs). Runs on 64-bit Windows and Linux.

Built with [recomp_kit](https://github.com/RadiatorTwo/recomp_kit).

## Playing

You need the PC version of the game. Download the release, unpack it, and put your CD image
(the .cue with its .bin: the music is the CD's audio track) next to `rust_pod_gold.exe` or
into `game_files` (see `game_files/README.txt`). Start `rust_pod_gold.exe`. F10 opens the
settings (window, resolution, VSync, frame rate, language; Advanced: sub-pixel geometry, draw
distance, car detail, fill gaps).

Gamepad: connect it before starting, then choose the steering wheel in Options, Controls.
The left stick steers, RT is gas, LT brake (both analog; F10 "Stick pedals" adds the stick's
up and down); the menus work with the D-pad, A and B.

Linux has not been tested yet.

## Building

```text
cargo build --release
```

## License

MIT (the code here). The game and its files belong to their owners and are not part of this
project.
