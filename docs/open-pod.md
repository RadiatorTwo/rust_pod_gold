# Ideas from open-pod

open-pod (https://github.com/wberger/open-pod, looked at in version 1.2.1, 2026-12-09) is a
reimplementation of POD in Rust on raylib. It does not run the original code, so none of its
code fits into our Glide layer. Its findings about the original do. It is GPL-3.0: take ideas
and constants, not code.

## Worth doing here

- **Sky to the horizon.** The game draws the sky plane only above 10.5° (unit direction height
  `0x2ee0`) and leaves black below, a hard edge. open-pod goes on to the horizon. Towards it the
  texture turns into its average colour (so nothing streaks), and it fades to black over about
  2° (sin 0.035) where the original stops. On tracks whose sky is white by 10.5° behind a
  panorama (the haze of POMPEII and VEITLAND) the sky goes on to the horizon. The tint stops
  growing at 10.5°. The panorama's top and bottom fade over 6 rows. Done here (src/sky.rs,
  "Sky to the horizon"), the panorama's fading not yet.
- **Lines at sprite edges with anti-aliasing** (their 1.2.0). Letters, pictures and the lens
  flare's sprites took the texels next to them: thin lines beside letters, square outlines around
  the flare. Check whether our MSAA with bilinear filtering does the same.
- **Car shadows of JAERO and BAKAR.** Their shadow faces are Gouraud instead of flat (one face
  of BAKAR), a mistake in the data. In PODMMX they show solid black instead of stippled. In the
  3dfx version every shadow face is darkened the same way, so probably nothing to see for us.
  Look at JAERO once.

## Already done here, or comes with the original code

- The far plane: PODX3DFX leaves it at 800 after the panorama while the fog ends at 418, so the
  track shows black between. Our draw distance (view.rs, 6000) replaces both.
- The 3dfx lens flare (17 depth samples around the sun, ghosts on the line sun to screen centre,
  15 rays): the original code draws it, our Glide layer gives it the depth buffer.
- The 3dfx version's wider view (scale 192 instead of PODMMX's 234 at 640x480).
- Sound: they have the Dolby Surround mix and the tunnel reverb too. They lack the flanger
  (effect mode 5).
