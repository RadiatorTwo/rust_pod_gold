# DONE — POD Gold

What is done, moved out of PLAN.md (2026-12-11). Open work and what was learned: PLAN.md.

## 1. Start

- [x] EXE's SHA-256 in `VERSIONS`, `Identity` filled in (title, exe, folder, registry key)
- [x] functions found (`rtools missing <exe>` runs; or a Ghidra export in data/functions.json)
- [x] every instruction supported (`rtools missing` lists none; new ones go into recomp with a test)
- [x] imports listed (`rtools imports <exe>`); the missing ones noted at start

## 2. Window and menu

- [x] the game opens its window (missing imports implemented in win32, or in this crate)
- [x] the main menu shows (`RUSTPODGOLD_SHOT`)
- [x] the menu answers to the mouse and the keyboard (`RUSTPODGOLD_INPUT`)

## 3. Playing

- [x] the first level starts and plays: a single race starts (main menu 250,166; single race
  190,70; track OK 573,427; car OK 410,436), world, HUD and race clock right (the car creeps
  forward without input: the original does that too). Escape opens the pause menu; closing
  (window, Alt+F4, "Spiel verlassen") ends the game.
- [x] sound, music, videos: sound (waveOut, CALLBACK_THREAD) and CD music (track 2) play; the
  videos (Indeo 4.1, MS ADPCM sound) play: the logo at the start, the intro with
  PlayIntroAtStart=1 in Ubi.ini
- [x] saving and loading
- [x] the framework's changes in recomp_kit (videos, Indeo 4, MS ADPCM, discovery, Glide's oow,
  TerminateThread, semaphores...): checked 2026-11-30, recomp_kit has all of them and more

## 4. Port

- [x] setup from the CD or a CD image: an image (.cue/.bin, .iso...) in game_files or next to
  the program, a copied CD or installed game: `setup` copies DATA (`required`, the videos are
  in DATA\BINARY\VIDEO) and WPOD3DFX.EXE into game_files/POD; Ubi.ini is written with the
  system's language (English, French, Spanish, German, Italian; else English); the music is
  taken once from the cue sheet's audio track into game_files/Music as Ogg Vorbis
  (recomp_kit's `win32::music`, at the launcher's install or the first start), cdaudio plays
  only that
- [x] launcher (recomp_kit's `crates/launcher`, `launcher/`): install from a CD image chosen
  anywhere, the F10 pages outside the game, save backups, Play. Its look (`launcher/src/
  look.rs`) suits the game's menus (rusty metal, bevelled plates, screws, an orange stripe,
  steel buttons, green displays) but is drawn from shapes and a noise texture of its own; the
  game crate is a library now (`src/lib.rs`: `GAME`) for it. F10's page "Game" is "Gameplay"
  (the launcher's first page is "Game")
- [x] settings menu (F10, src/options.rs): Display (fullscreen, resolution, VSync, Max FPS 30..360 or Unlimited,
  anti-aliasing, texture filter, frame rate display), Game (language: the system's or one of
  the five on the CD, written into Ubi.ini at every start)
- [x] frame rate (src/frames.rs, src/pictures.rs, recomp_kit GUIDE 8b): in a race the logic
  runs at 90 frames a second (steps of 722/723 units), fewer when the pictures are fewer (Max
  FPS or vsync below 90: a picture each frame, at least 20); pictures in between draw the HUD,
  swap, clear and the scene again, the static data put back, the cars' drawn groups and the
  camera a frame late between the last two frames. Measured (picture log): even steps at 60,
  144, 240 and unlimited (~500 fps); computer cars drive, pause and resume work
- [x] pictures on the window's own display (issue #8, 2026-12-08): v0.9.0 locked the race to
  the display (the logic stepped by the count of swaps), which ran 2x on 120 Hz and 4x on
  240 Hz beside a 60 Hz main display (the compositor's rate is the main display's) and slow
  whenever a picture missed its refresh; taken out again, the logic by the clock as before.
  The pace then kept to the compositor's refreshes or those the swaps' ends showed: wrong,
  see the next point
- [x] judder above 60 fps (issue #22, 2026-12-21): each picture has a numbered refresh of the
  window's display (`vblank.rs`: its own blanks, D3DKMTWaitForVerticalBlankEvent), is swapped
  for it and shows the race at its time (`tween::Turns`); at 100 Hz and above with a picture
  each refresh the driver keeps one picture ready (`gl::set_queue`). Two faults before:
  swaps at 120 on 240 Hz do not wait, so their ends gave no grid and the pace changed every
  30 swaps (101 fps, 8.3 and 12.3 ms apart); glFinish after each swap lost a refresh for each
  picture longer than one. Measured in a race, before -> after: 480 Hz 453 -> 478 of 479, 240 Hz
  limited to 120: 101 -> 120, to 144: 143 (was rounded to 120). "Display pace" is gone from F10.
  Not measured: G-Sync/FreeSync (no grid: the swap or the clock paces), Linux (no blanks)
- [x] judder above 90 fps, the second cause (issue #22, 2026-12-23): the logic frame's own
  drawing swaps first like the pictures, so it was shown up to two periods after the frame was
  due; above the logic's 90 a second that is more than a frame, with nothing newer in memory,
  and it stood at the newest frame (120 fps: steps of 0.75, 0.41, 1.0 and 0.84 frame, every
  fourth picture half the way). `LogicClock::frame` now counts the period in (`swaps_first`).
  Measured with `RUSTPODGOLD_PACELOG=file` (`pace_log.rs`: the camera's way per picture),
  pictures off the even way by more than 25%: 120 fps 27% -> 0, 90 fps 0.3% -> 0; with vsync
  at 120 on 480 Hz: 0
- [x] sub-pixel geometry (src/subpixel.rs, F10 Advanced "Sub-pixel geometry", on): the game
  projects to whole pixels (0x4db97c), the polygons wobbled; the exact places are noted at the
  projection and given to Glide's vertices with the same pixel and z (`GlideExt::vertex`). The
  clipping's new vertices (0x499be4) are put where the exact edge crosses the view's edge. The
  sky (0x48d774, 16.16): each point's exact place at its projection (hooks on 0x4daa46 and
  0x4da7ed, called right after it), its depth clipping interpolated in 1/depth as the game
  does. Measured: every vertex inside the view found; clipping 93 % (the rest corners, exact
  anyway), sky 98 % (a polygon with a point missing stays whole pixels)
  Clipped vertices: a thin polygon at the view's edge (a track's edge line) has two edges
  crossing it within a pixel or two, even on one whole pixel. They were matched by place (the
  nearest crossing, then the whole pixel as key): one took the other's place now and then, a
  sliver opened along the edge for one picture (flickering in buildings). Now each new vertex
  of a side is paired one to one with the edges crossing it by the oow the game interpolated
  (+0x10), the vertex's attributes (+0x10..+0x1c) are interpolated again at the exact crossing
  (the texture slid by up to a pixel), and Glide's vertex is found by its oow among those near.
  Checked with a recording replayed six times: no crack (before: in about every other replay)
  The near plane (0x491a40, the track's quads with a corner behind the camera's near plane):
  the game interpolates the new vertices in 16.16 over the whole edge and projects them to
  whole pixels, up to ~9 pixels off and z off by up to ~3 % (oow with it). The ground in front
  of the car slid sideways while driving. Now each new vertex is put exactly on the near plane
  (z = near in its record, its exact place noted for Glide and for the view's clipping)
- [x] clipped polygons' texture (src/texel.rs, a bug of the original): the textured fill
  functions (0x486ca4, 0x487c3c, 0x487fe8) add half a texel (0x40) to s for a polygon whole in
  the view, but not for one the game clips ([0x6475b1]: a corner behind the near plane or
  beyond the view's edges). When a corner of the square in front of the car went behind the
  near plane (right after driving off), its texture jumped by half a texel, many pixels that
  near, and stayed. Now a clipped polygon gets the half texel too
- [x] upright verticals (src/upright.rs, F10 Advanced "Upright verticals": Off, 25..100 %,
  default 50): the camera turned up about its right axis by that part of its tilt, the
  picture shifted by whole pixels ([0x546388]; the planes 0x41dcb8 made again, the sky's
  [0x655eac] shifted), all put back after the view. At 100 % with the original field of view
  the cars looked much longer (the shift's stretch at the bottom); 50 % with 90 degrees: walls
  nearly upright, the car in proportion (Beltane)
- [x] sky to the horizon (src/sky.rs, F10 Advanced "Sky to the horizon", on; open-pod's idea,
  docs/open-pod.md): the game draws the sky (0x48d774) only above a unit height of 0x2ee0
  (10.5 degrees), black below with a hard edge; lower its 16.16 would overflow (distance =
  height / sin). A band below it in floats, drawn just before the sky's first polygon (0x49b088)
  with the sky's Glide state (its texture, combine units, w-buffer depth test LEQUAL without
  writes: the sky is drawn after the track and only shows where nothing nearer is). The plane
  mapped on as 0x48d774 maps it (a centred sky: its picture's rim), oow in proportion to the
  view depth (the game's own 0.0002 for every sky vertex, the band's farther). Tinted as at
  10.5 degrees (0x49b088: [0x655e80] whiten: grey k added, else alpha 255 - k, k = (light &
  0x7f80) - 0x6000 >> 4), then blended towards the texture's average colour (glide
  `texture_average`) the nearer the horizon. Whitened fully by 10.5 degrees (Pompeii, City,
  Burrow; a centred sky by its light without the clamp): on to the horizon. Else it fades to
  black over 2 degrees below 10.5 (Roc: the red sky goes on softly). The blended passes keep
  the game's depth test (with ALWAYS they covered the walls)
- [x] soft sky haze (#24, 2026-12-28; src/sky.rs `SOFT_HAZE`, F10 Advanced "Soft sky haze", on):
  where the sky whitens towards the horizon (Pompeii, City, Burrow) the 3dfx build adds grey k
  to the whole texture, bright clouds are cut off at white. Compared with the software build
  (WINPOD.EXE, run with this port's runtime): the same light, but its shade table blends
  towards white, texture * (1 - k / 256) + k. Now the colour combine's factor is
  ONE_MINUS_LOCAL while the sky is drawn (`glide::set_color_factor`), which is that formula.
  Pompeii: white pixels above the hills 58..77 % -> 0. A darkening sky (HQ) was the same in
  both builds. City's sky stays white low down: its 3dfx panorama texture has a white sky
  painted in, opaque
  Seen mainly on Pompeii and City; Beltane, Canyon, DownTown and VeitLand look alike at the
  start, HQ, Roc, Nuke, Bank, Plant21 and Alderon do not whiten
- [x] tile edges across the sky (2026-12-28, came to light with the soft haze, which no longer
  hides them in white): the mipmap filter (`sample_mip`) kept every primitive half a texel
  inside its texture's repeat and inside its own rectangle, a hard step along both where a
  128 texel sky fills the screen. The shader now mixes across a repeat as the bilinear filter
  does (every repeated texture), and the sky's primitives read the whole texture
  (`glide::set_texture_use`: `Repeated`, a centred picture `Whole`). Both skies, the game's
  polygons and the GPU's dome
- [x] field of view (src/wide.rs, F10 Advanced "Field of view": Original, 110..70 degrees
  across at 4:3, default 90): POD projects with a focal length of 192 pixels for 640x480,
  ~118 degrees across, ~100 up and down, its chase camera looking ~25 degrees down. The
  verticals meet just below the picture (the bottom edge looks ~76 degrees down): in a turn
  the top swept far more than the bottom, the buildings swam. Both scales are multiplied by
  the zoom before every race view (with Hor+), [0x57711c]/[0x577120], the tables and the
  doubles made again. Checked on Beltane, City at 90
- [x] draw distance and detail (src/view.rs): view depth 6000 instead of 800, every sector drawn
  in every view (the track's lists only while drawing), frustum margin doubled, cars always at
  full detail. Measured: clear colour through ~700 pixels a picture before, ~150 after (a face
  the track lacks). F10, Advanced: "Draw distance", "Car detail" (on; the LOD distances are
  read at run time: `imm_fields`), and "Sub-pixel geometry" moved there
- [x] flat blue-green and grey walls and road on the canyon track (since the draw distance): the
  sectors no visibility list names (there 38, 43, 44, 59, 70, 97..100) are made only of
  untextured polygons (polygon flag 0x40 clear: the fill 0x486ca4 takes grConstantColorValue,
  CCRGB); the game never draws them. The extended lists leave them out. Found with a recording
  (texture.txt): every listed sector all textured, every unlisted one all flat
- [-] gaps filled (removed 2026-11-30): the clear colour's pixels took the colour around them
  (win32 fill.rs, `glide::fill_holes` after each view). With the far draw distance and the
  narrower field of view hardly any gaps remain; the filling itself made artefacts (smears
  left and right of the road on Beltane). The framework's code stays (recomp_kit)
- [x] widescreen (src/wide.rs, F10 Display "Widescreen", on): Hor+. POD projects x and y with
  scales of their own (0x4576dc: x [0x577110], y [0x577114]); in a wide race picture the x
  scale is (4/3) / aspect times the game's, [0x57711c], the tables (0x457500) and the x
  doubles made again, checked before every view (the game makes its own at the race's start
  and a camera change). The planes, the sky and subpixel.rs read the scale from memory. The
  3D over the whole frame, the HUD in the 4:3 middle, the clear over the whole frame. Measured
  at 1920x1080: the car as wide in pixels as at 4:3 (190), the track wider at the sides; the
  menus reset the projection themselves (the car selection after a race: the 4:3 scale). The
  pause menu is drawn once: its sides keep the race picture. Split screen and a rear view not
  checked
- [x] car shadows always on the ground (src/shadow.rs, F10 Advanced "Shadows", on): the scene
  places each car's shadow (0x4be808) on the polygon under the group's place, looked for
  (0x4be310) in the sector the physics has the car in ([record + 0xf4]); the group's place
  (the model's origin) leaves that sector's polygons a few logic frames before the physics
  moves on: nothing found, no shadow ([group + 0x3c], [+0x40] both 0; 0x427078 skips it).
  The original's too (a replay of Beltane's first straight: 7 frames without the shadow; 6
  to 27 misses per car in 20 s). Now the sectors whose box holds the place are tried as well:
  no miss left
- [x] HUD in the corners, each part hidden or shown (src/hud.rs, F10 page "HUD": "In the
  corners", "Steady messages" and Place, Lap, Standings, Lap times, Split times, Race clock,
  Bars, Speed and gear, Damage, Map, all on; issue #1: the 4:3 middle was crowded): the
  HUD's widgets (0x471fc0: slots with a kind
  and a place; the kinds' drawing functions at 0x5a5ed8 + 16 * kind + 0xc, eax the slot, edx
  the view, ebx x, ecx y) are drawn into the frame's left 4:3 part (`View::Hud(0)`) when left
  of the middle, the right part when right of it; the race clock (0x475168) and the
  countdown stay in the middle. Only the 9 kinds seen in a race are hooked (panels, gear,
  speed, bars, damage, map, standings, place, lap). A hidden part's widgets are not drawn (the panel
  frames, one kind 0x47925c, by their place). The HUD's own texts (0x475168: the race
  clock, the lap times at the right, messages through 0x414464 such as "Runde 2" at the top
  left; all through 0x488b0c) by their place (the clock by its call, 0x475366), and drawn at
  the frame's edge when at the screen's (x < 40, x >= 480). The split time is a timed
  message (0x414464, record 0x4f6244 + 0x50 per view, at 272,120); timed messages blink, on
  and off by the time step: the split time on 16384 / 65 ms and off 655 (less than a step,
  one picture off: a flicker, the original's too); "Steady messages" keeps the blink at its
  start. Corners: a single view only (split screen: the middle)
- [x] gamepad (src/pad.rs): winmm joysticks from the pads (framework); POD's "Wheel" (Options,
  Controls, the steering wheel) steers with the left stick and takes RT as gas, LT as brake,
  analog (0x415ad0, 0x418098); A/B gear up/down (the game's assignment). Menus: D-pad or stick
  as arrows, A Enter, B Escape, Start Enter; in a race Start pauses. Outside a race the axes
  rest (the game's lists moved with the triggers). The controls screen shows RT, LT, A, B...
  (hook 0x43a41c). F10, Gameplay: "Stick pedals" (gas/brake with the stick too, off). Tested by
  script: menus to a race with A only, the options and the controls screen, gas (RT: 122 MPH
  after 9 s, none: 14; this track's start rolls downhill without input), steering, pause
- [x] pad steering and pedals (src/controls.rs, src/pad.rs): F10 Controls binds a stick's
  direction too (pushed out while a binding waits, `dinput::STICK_CONTROLS` on), steering is
  right less left (default the left stick). The analog kinds (Wheel: 0x415ad0, 0x418098,
  0x418a24) set steering, gas and brake at once from the axis: far too abrupt with a stick or
  trigger. A pad drives as the keyboard (its ramps: steering 0x415cac, gas +0x440 by +0x518 per
  second, brake by the time held) and how far it is pressed scales the limit for the call
  (full lock +0x484, full gas +0x514, full brake +0x548; hooks 0x415f98, 0x418068, 0x418a24).
  The stick's curve: power 1.5 (no setting, the user wants none). Tested by script: half
  trigger rises to half gas in 1.5 s, half stick steers to 31%
- [x] reset car (issue #7, src/pad.rs, src/controls.rs): F10 Controls "reset car" (Backspace,
  pad Y) calls the game's own reset (0x415770: the middle of the polygon the car was last on,
  as after a fall, 0x4179e0, or on its roof, 0x415a1c), once per press. Tested by script: in a
  race at 131 km/h the key put the car on the track standing, Y too
- [x] every pad drives (issue #13, as Motorhead's issue #13; src/pad.rs, win32 dinput.rs): the
  race took player 1's pad as the first device gilrs lists, so a second "gamepad" that is none
  (Steam's virtual pad, a HID device, the same pad seen twice) left the real pad working in the
  menus only. `Game::pads_as_one` (recomp_kit's): outside a split screen race every pad is
  player 1's together (buttons from any, sticks and triggers from the one pushed furthest). In
  a split screen race each player keeps their own (two pads: pad i; one: player 2's). F10
  Controls: Player 1 Pad, Player 2 Pad (Auto, None or a connected pad, for this run), Swap
  Pads, Steam Input Fix. Tested by script (the scripted pad drives); the split screen choice
  by unit test only
- [x] release (tag `v*`): v0.2.0, v0.3.0, v0.4.0, v0.5.0, v0.6.0, v0.7.0, v0.8.0, v0.8.1, v0.9.0, v0.9.1, v0.10.0, v0.10.1, v0.11.0, v0.11.1, v0.11.2, v0.11.3, v0.12.0, v0.12.1, v0.12.2
- [x] the yellow stripes on the ground ended in the distance on flat parts (Beltane after the
  start) and came back where the track rises: they are in the ground's texture, its outer 8
  texels on both sides. The mip filter (glide.rs `sample_mip`) kept its place away from the
  texture rectangle's edge by half a texel of the level of the footprint's long side (seen
  flat: ~16 texels), but the anisotropic filter reads the much finer level of the short side:
  only brown. Now the GPU's level (EXT_texture_filter_anisotropic) and the margin per axis.
  The original (no mipmaps, FILTER 0) never had it. Beyond the GPU's anisotropy (more than
  16:1) the shader takes up to 8 samples of its own along the long side
- [x] savestates (test tool, feature `cheats`): Shift+F5 saves the race, Shift+F9 loads it (also
  "save", "load" in RUSTPODGOLD_INPUT), into game_files/POD/savestate.bin. Made and loaded at
  the start of the race loop's time step (0x4b0554 from 0x49d960, before the pictures), so a
  load puts the game back exactly there; the race's clock and the pictures' places start anew.
  A savestate loads only on the track it was made on (Circuits\*.BL4, `is_mission_file`) and
  in a race started the same way (heap, objects, textures). Tested: saved at 22.9 s on Beltane,
  loaded in another run at 8 s (640x480 and 1280x960), the race goes on from there
- [x] speed (performance review, 2026-12-02, race on Beltane, VSync off, Max FPS Unlimited):
  156 -> ~280 fps. The game's lighting (0x425e88) called a 6-instruction function (0x4dabb0)
  31 million times a second, each call ~100 host instructions of storing and loading the
  state: the lifter now lifts small functions into their callers (`Lifter::inline_call`, up to
  24 instructions, not hooked, no jump out; `RUSTPODGOLD_NO_INLINE=1` to compare; test
  crates/recomp/tests/inline.rs): 156 -> 238. Pictures in between copied all 2.3 MB of the
  static data there and back (tween::Statics kept one buffer for POD's two ranges): -> 280.
  subpixel.rs: one lock instead of three (no measurable change; ~20 ns a vertex, 2.6 million
  a second). A Rust hook of 0x425e88 is not worth it now: what is left there waits for memory
  (the light lists' pointers) and is the light records' x87 work (0x4dabf8)
- [x] white dots and dashes on the intro's frame picture (DATA\BINARY\VIDEO\PLAK3DFX.BBM, 24
  bits, 512x384, copied into Glide's LFB by 0x4a5e50 from 0x461118): not in the picture (its
  brightest pixel is ~220), but our Glide layer's: the LFB for writing starts as
  `LFB_UNTOUCHED` (565 0x0821) and only changed words are drawn, so the ~500 pixels whose
  colour came out as exactly 0x0821 were not drawn, and the white under them showed through.
  frame_picture.rs: such source colours (palette or 24 bits) get one step of green more while
  0x4a5e50 copies (the videos' frames too); near-white pixels around the frame 6823 -> 0

- [x] buildings at the picture's edge snapped as the camera moved (sub-pixel geometry): the
  clipping's new vertices on the view's edge are put where the exact edge crosses it, from
  its corners' exact places; those were looked up by Glide's x, y, whose tables reach only
  whole pixels 0..1023, so every corner beyond the left or top edge (a third of the corners
  clipped in a race) kept its whole pixel. Now also by whole pixel (subpixel.rs `by_pixel`):
  no corner left without its exact place

- [x] speed, the track's lighting (2026-12-02, Beltane, VSync off, unlimited): ~260 -> ~310 fps
  (runs vary by ~15 %). 0x425e88 goes through all of a part's ~140 light groups for each point,
  ~9 of them with lights: light.rs gives it a list of only those while it runs (the same
  result: compared over 300000 parts). 0x425e88 20.6 % -> 6.3 % of the game thread. Tried and
  dropped: the lights once per logic frame (they differ between pictures, cars' lights: up to
  2500 of 16383). Then a group's cone lights (0x4dabb0 with 0x4dabf8, x87, 16 %) in Rust,
  doubles in the game's order (the same bits over 71 million sums): ~325 -> ~355 fps. The
  profile is flat now: the fill 0x486ca4 6.6 %, 0x493160 6.4 %, 0x425e88 4.5 %
- [x] speed, our own code (2026-12-02): resolved by the link map (GUIDE 8a), half of the game
  thread was host code: light_sum 9 %, subpixel's vertex 9 %, Glide::add 6 %, and `mem()`,
  `Us::at` as calls across crates. Release builds with thin LTO now (CI releases: fat, one
  codegen unit): ~365 -> ~390 fps (fat ~400). Glide::add puts a vertex into the batch in one
  copy; subpixel's near-clipped vertices get their keys once when clipped, not for every
  vertex drawn. Left: light_sum and vertex ~9 % each (the lookups themselves), 0x493160 and
  the fill functions spread over many instructions (no hot spot)
- [x] car collisions (2026-12-05): cars bounced off with a wide gap. 0x420678 (both cars'
  boxes, called per pair by 0x421a9c via 0x4213ac) projects the boxes only on the line
  between their centres and returns that overlap as the depth both cars are pushed apart by:
  side by side and a little apart in length they "touch" while far apart (measured: 718
  contacts in a race start, 140 of them real overlaps, depths up to 1.8 units with the boxes
  apart; a box is ~6.3 to 7.2 x 2.9 to 3.3 x 1.2 units). collision.rs tests every separating axis (3 + 3
  sides, 9 crossings) and pushes apart along the least overlap (F10 Advanced "Collision
  boxes"; off: the original's)
- [x] PowerVR build (WPODPVR.EXE, launcher: Renderer): SGL (sgl.rs: SGL Direct, sgl_list.rs:
  display lists) drawn through our Glide. The far plane only drops a mesh wholly beyond it (the
  board's background is at infinity), so the sky and panorama show. pvr.rs: its own time step
  (0x4895f0, the race at 90 logic frames a second), the pad hooks of pad.rs at its addresses
  (MSVC: arguments on the stack). Address mode: the picture stays at the window's size in
  Glide, the HUD the game drew into its 640x480 surface is drawn over it at the flip.
- [x] PowerVR build, pictures between logic frames (2026-12-09): the logic at the 3dfx build's
  rate (`frames::logic_step`), pictures while the next frame is not due. The race's frame is
  the address mode callback (0x4a82f0, run by the first sgl_render): HUD and flip of the last
  picture, the logic, the time step, then the transforms set (measured: no SGL call between
  the flip and the time step). So pictures draw the last frame's renders again
  (`sgl_list::picture`), every transform between its matrices at the last two frames
  (by item, quaternions; a jump over 10 units or 60 degrees is not mixed), the last HUD
  over it. Measured: ~440 pictures a second unlimited, even steps on 240 Hz. A frame's own
  picture costs ~4.4 ms (the read-back into the game's surface alone ~1.7 ms), so at 240 Hz
  a refresh is missed now and then
- [x] The end of the championship (#23, 2026-12-21): "Continue" after the last race brought "Please
  insert POD CD-ROM" and the end of the game. Its CD check wants a CD without free space;
  GetDiskFreeSpaceA answered 1 GB free for D: too (now 0, also in recomp_kit). Found on the
  way: the lost championship's video (finpod2.avi) stayed black until a key (its sound is
  14 ms shorter than its pictures: the clock now goes on after the sound), and loading a ghost
  wanted PODX3DFX.EXE on the CD (check patched). Tested by starting the videos directly and by
  sending the check's message, not by driving a championship or loading a ghost in the menu
