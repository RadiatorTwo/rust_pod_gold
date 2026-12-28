# POD Gold in Rust

A native port of **POD Gold** (Ubi Soft, 1997) in Rust. The game's own program is
recompiled: the player's `WPOD3DFX.EXE` is lifted to Cranelift IR and compiled to native code
when the game starts, and the Windows, Glide and DirectX functions it calls are implemented in
Rust (OpenGL 3.3 for the 3D renderer, winit, cpal for sound, gilrs for gamepads). No game code
or data is part of this repository or its releases: you need your own copy of the game.

Built with [recomp_kit].

![A race on Beltane in widescreen](docs/screenshots/race.png)

<table>
  <tr>
    <td width="33%"><img src="docs/screenshots/menu.png" alt="The main menu"></td>
    <td width="33%"><img src="docs/screenshots/car.png" alt="Choosing a car"></td>
    <td width="33%"><img src="docs/screenshots/settings.png" alt="The settings (F10)"></td>
  </tr>
  <tr>
    <td align="center"><em>The main menu</em></td>
    <td align="center"><em>Choosing a car</em></td>
    <td align="center"><em>The settings (F10)</em></td>
  </tr>
</table>

## Playing

1. Download from the [releases]: `rust_pod_gold-...-windows-x64.zip` for Windows or
   `rust_pod_gold-...-linux-x64.tar.gz` for Linux (x86-64, OpenGL 3.3), and unpack it.
2. Start `rust_pod_gold-launcher.exe` (Linux: `./rust_pod_gold-launcher`). On its Game page
   choose an image of your POD Gold CD (Browse): the `.cue` sheet with its `.bin` file(s),
   anywhere. Install takes the game out of it into `game_files/POD` (`WPOD3DFX.EXE` and
   `DATA` with the videos) and the music, the CD's audio track, into `game_files/Music` as Ogg
   Vorbis; the image stays where it is and is not needed after that. Play starts the game.
3. The launcher's other pages are the settings (the same as F10 in the game, see below) and
   backups of your saved games and settings.

Without the launcher: put the CD image next to `rust_pod_gold.exe` (Linux: `rust_pod_gold`)
or into the `game_files` folder and start `rust_pod_gold.exe`; it sets the game up the same
way. You can also copy the contents of the CD (or your installed POD folder) into
`game_files`; the music then needs the `.cue` with its `.bin` there or next to the program
once. An `.iso`, `.img` or `.mdf` has the game's files but no music, and without music the
game stops with "Problem with SoundDriver initialization". Nothing in `game_files` is ever
deleted: remove other copies yourself once the game runs. The first start compiles the game
(kept in `game_files/POD/compiled.bin`), later starts are quick.

The Glide version of POD Gold is supported (`WPOD3DFX.EXE`, 1194496 bytes, SHA-256
`031f003e...cbe7`); with any other, or without one, rust_pod_gold says so. Its messages go to
`rust_pod_gold.log` next to it on Windows, to the terminal on Linux. Settings go to
`registry.txt`, the game's own settings to `WINDOWS/UbiSoft/Ubi.ini`, both in
`game_files/POD`, with the saved games. On Linux the libraries for sound
(ALSA, or PipeWire/PulseAudio through it) and gamepads (libudev) are needed; every desktop
distribution has them. Linux has not been tested much yet.

### Gamepad

Just connect it. The game drives with the pad or the keyboard, whichever you used last. The left
stick steers, RT is gas, LT brake, A and B change gear, Y puts the car back on the track. All of
this can be changed in F10, Controls. The menus work with the D-pad, A and B.

## What is new compared to the original

- High resolution and widescreen (Hor+, with an adjustable field of view), fullscreen
  (Alt+Enter), anti-aliasing and texture filtering
- Frame rates up to unlimited (several hundred frames a second), with the game's logic
  unchanged
- The HUD in the corners of a wide picture, every part of it shown or hidden on its own
- Sub-pixel geometry: polygons at their exact place instead of whole pixels, so nothing
  wobbles or snaps
- The whole track drawn far ahead (no scenery popping in, no gaps), cars always with their
  full model, car shadows always on the ground
- Upright verticals: less of the camera's downward tilt, walls more upright
- The sky goes on down to the horizon (the original has a hard edge and black below it).
  The idea comes from [open-pod], see Thanks below
- Clouds keep their shades where the sky fades into haze, as in the game's software version
  (the 3dfx version cuts them off at plain white)
- No hard edges any more where the sky's picture repeats
- The PowerVR version of the game (`WPODPVR.EXE` from the same CD) as a second renderer, with
  its own look. Choose it in the launcher (Display, Renderer). Not every improvement works
  there yet
- Cars collide where their bodies touch (the original bounced them off with a wide gap)
- Gamepads (XInput layout, see above)
- A key to put the car back on the track (Backspace, on the pad Y), as the game does after a
  fall
- The game's language chosen in the settings (English, French, German, Italian, Spanish)
- A championship can be saved after every race (the original: only after every fourth)

Every improvement can be switched back to the original's behaviour in the settings.

## Settings

F10 opens the settings, in the menus and during a race. Arrows choose and change, PgUp/PgDn
switch the page, F10 or Esc closes it. Everything applies at once.

- **Display:** fullscreen, resolution, VSync, Max FPS (30 to 360 or Unlimited),
  anti-aliasing, textures (filtering), frame rate display, widescreen
- **HUD:** the parts in the corners or in the 4:3 middle, steady messages, and each part on
  its own: place, lap, standings, lap times, split times, race clock, bars, speed and gear,
  damage
- **Advanced:** field of view, sub-pixel geometry, upright verticals, sky to the
  horizon, soft sky haze, draw distance, shadows, quick sound, car detail, collision boxes, speed steering
- **Controls:** the keys and pad controls for driving and for putting the car back on the
  track, stick pedals
- **Gameplay:** language, save every race

## Building

```text
cargo build --release --workspace
cargo run --release -- path/to/WPOD3DFX.EXE
cargo build --release --manifest-path launcher/Cargo.toml
```

The launcher (`launcher/`, egui, a workspace of its own) goes next to the game's program
(`launcher/target/release/rust_pod_gold-launcher` into `target/release`). Its look is drawn
in `launcher/src/look.rs` from plain shapes and noise: no picture or font of the game.

Without a path it sets up and uses `game_files` (next to rust_pod_gold.exe, else in the
current folder) as above. `cargo test --release` needs no game files. How it works and what
is open: `CLAUDE.md` and `PLAN.md`.

## Thanks

The fix for the sky above the horizon is based on an idea from [open-pod] by wberger, a
reimplementation of POD in Rust. It showed how the sky can go on down to the horizon and
gave the angles and the fading for it. Our version is written new for the original game's
code, but the idea is theirs. Thank you! What else we took from there as ideas is listed in
`docs/open-pod.md`.

## License

MIT (the code here). The game and its files belong to their owners and are not part of this
project. The launcher's font is Inter (SIL Open Font License 1.1, `launcher/assets/OFL.txt`,
`Inter-OFL.txt` in a release).

[recomp_kit]: https://github.com/RadiatorTwo/recomp_kit
[open-pod]: https://github.com/wberger/open-pod
[releases]: https://github.com/RadiatorTwo/rust_pod_gold/releases
