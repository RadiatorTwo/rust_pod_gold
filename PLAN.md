# PLAN — POD Gold

The way through: recomp_kit's docs/GUIDE.md. What is done moves to DONE.md; note what was
learned here. Framework in `crates/`: copied from recomp_kit c86f16a 2026-11-28.

## Open

- [ ] the whole game played through (finishing a race works)

- [ ] Blue screen when the game ends (#14; not seen here). 2026-12-24, the reporter's dump:
  also without the launcher, so the handles handed down (0.12.0) were not it. Stop code 0x119
  with 0x3000, in `rust_pod_gold` ending: dxgkrnl `DestroyDxgProcess` -> `DestroyContext` ->
  dxgmms2 `VidSchTerminateHwQueue` -> `VidSchiDecrementHwQueueReference`; Windows 10 19041
  line, NVIDIA (nvlddmkm of 2026-11-21), hardware-accelerated GPU scheduling on. A fault of
  Windows or the driver, met on our way out: `terminate` ended the process with the present
  and the game thread's OpenGL still open. Measured with cdb (breakpoints on win32u's
  `NtGdiDdDDICreate/DestroyContext`, `...HwQueue`, on ntdll's `NtTerminateProcess`): 9 GPU
  contexts and 6 hardware queues made, none destroyed before the end. Now `window::close_gl`
  has each thread finish and delete its context first, and the threads really end
  (`kernel32::end_thread`): NVIDIA's driver destroys a deleted context's GPU side only when
  its thread ends. All 9 are destroyed before the end. Until the reporter confirms, open; if
  it stays: ask for a run with GPU scheduling off.

- [ ] Pictures by the clock (vsync off) at a limit equal to the display's rate (120 on
  120 Hz) do not look smooth (user 2026-12-23; the swaps are even, 8.33 ms apart): the
  clock drifts against the display's refreshes. Not measured. An idea: the refreshes' grid
  also without vsync when the limit is a whole number of them.

- [ ] GPU geometry (spec docs/superpowers/specs/2026-12-11-gpu-meshes-design.md). Done
  2026-12-11, not yet checked by the user: `gpu_mesh.rs` hooks draw_mesh 0x4267f0 and its
  variants 0x4268f8, 0x4274d4 in the modes whose fill is 0x486ca4 (0, 3, 4, 10): the game's
  matrix, transform rows and light, then the polygons in Rust, Glide's state as the fill sets
  it, the vertices in camera space to `glide::draw_3d` (the vertex shader projects, the GPU
  clips). The sky band goes the same way (`sky.rs`). Profile at Beltane: `subpixel::vertex`
  14 % -> 2 %, the band 22 % -> 1.7 %; the game thread now mostly waits for the picture to
  be shown. Open: an A/B of the frame rate on a quiet machine; check env-mapped polygons,
  split screen, pictures in between and a track with an open horizon (F10 "GPU geometry" off
  to compare); the other passes still the game's; then stage B (vertex buffers per mesh):
  `Glide::add_3d` and `Draw::polygon` now on top (~8 % each).
  2026-12-13: the cone lights in the vertex shader (F10 "GPU light"; `light::shader_cones`
  packs the cone records, the game's light step runs with their counts hidden and gives the
  base value), the shadows (mode 2, fill 0x487824: alpha 127, ZERO/SRC_ALPHA) through
  `gpu_mesh`, transform_row 0x4db803 in Rust (bit-exact: 112 M rows compared), a texture
  chosen again only when it changes. Beltane 2560x1440, same script, cumulative from 23 s:
  HEAD ~750 fps with 1-2 % waiting (CPU-bound), now ~975 fps (the 1000 fps cap) with
  15-20 % waiting. User 2026-12-13: frame rate steady, never below 900 fps. The picture
  (env-mapped polygons, split screen, open horizon) not yet checked.
  Open: the sky dome (F10 "GPU sky", off by default): the whole sky in `sky::draw_band`
  instead of the game's polygons 0x49b088 works but is darker higher up and its texture
  stretched differently than the game's (Roc savestate). The game's record depths on screen
  (~4300..6840) do not fit height/sin >> 15; the game scales the point by 0x10000/z and the
  height [frame+0xc54] first (0x48d774, 0x48dfcb..0x48e6e8). The base light from normals
  (0x425e88, ~5 %) could go into the shader too.
  2026-12-13, branch `mesh-cache` (not merged, not pushed; spec
  docs/superpowers/specs/2026-12-13-mesh-cache-design.md, plan docs/superpowers/plans/2026-12-13-mesh-cache.md):
  a race's pictures without the 1000 fps cap (logic fixed rate; menus keep it), draw calls a
  frame in the sampler's log (~25 in a race), camera-space vertices 15 words with their draw
  words in a ring of buffer textures (~1 % of the game thread), the mesh cache
  (`mesh_cache.rs`, F10 "Mesh cache", keyed by the records' addresses: header 0x11b6b1c is
  filled in turn for many meshes) ~0.5 %, within the noise. Reading the records was not the
  cost: `gpu_mesh::draw` with `polygon`/`faces` inlined ~12 % is per-polygon and per-vertex
  work. The cache is removed again: the game rewrites polygon records under an unchanged
  header (a pool of one-quad meshes, the tyre marks, stride 0x1828, filled after their first
  drawing: their quads went across the track; texture-place pointers [quad+0x24] switched
  between buffers), and a cache trusting the counts drew stale records. B2 must read or check
  every record a picture, or know which meshes are static. Next: measure line by line where
  those 12 % go, then design B2 (vertices kept on the GPU per mesh). A/B method: race.ps1/ab.ps1 style runs, builds
  with `/MAP` into target_map (new) and target_base (old, from a worktree), symbolised.

- [ ] Force feedback (2026-12-13, `force.rs`, after Motorhead's force_v10.rs): the game has
  none (its three EXEs import DirectInput only as IDirectInputDevice for keyboard and mouse,
  no IDirectInputDevice2, no effect GUIDs; joysticks through winmm). Made from the car: the
  velocity (player record +0x4c8, 16.16 m/s; the HUD's speed 0x47b5f4 is its dot with the
  rotation's first row +0x4a4, * 3.6 km/h): the change of its acceleration is the jolt (the
  acceleration itself was not: steering hard at 150 km/h pulls a steady 9 g, the big motor
  ran through every slide). Driving and cornering < 2 g, scraping a wall ~5 g in pulses, a
  wall at 30 km/h ~115 g. Beyond 2.5 g both motors, sqrt((g - 2.5) / 20), falling 5/s.
  Slides: the record's four wheels (+0, +0xd8, +0x1b0, +0x288; the body +0x360; each one's
  velocity +0xc, axes +0x60/+0x6c, the front ones' steering +0x58, turning +0xa4) moving
  sideways, on the small motor: 0.6 * ((v - 3) / 12)^1.5 (steering hard flat out: 8 m/s,
  0.16; the user: linear from 2 m/s to all at 8 was full power at the slightest slide). No wheelspin
  in POD: +0xa4 is always the wheel's speed along the ground * 2.1. F10 Controls "Pad: road
  rumble" as Motorhead's: Off (only jolts), Light (default: slides too, nothing on a
  straight road), Medium/High/Full (also 0.25/0.5/1 of the speed's hum), REG_DWORD
  `RoadRumble`. The user: the speed's hum as Light rumbled all the time while driving, "Player n Vibration" rows from recomp_kit. Set
  for 150 ms each race frame (`dinput::rumble_for`, also in recomp_kit): a pause stops it. Checked by script (PAD_LOG=1: the jolts at a wall); open: felt by the
  user on a real pad; the surface (grass, gravel) and the wheels off the ground not known yet.

- The track's own brightening bands (light 0x1000.., 0x3000.., 0x5000..: grey 0..127 added,
  0x486ca4, `gpu_mesh::band`) differ from the software build too: its table blends towards
  white there (light 0x3000..0x3fff: texture * (1 - t) + 255 t). Only the sky is changed
  (#24); whether the track should be: ask the user.
- Ideas from open-pod (docs/open-pod.md): the panorama's top and bottom fading out, lines at
  sprite edges with anti-aliasing.
- PowerVR build: split screen with two pads, the car reset. A frame's own picture without the
  read-back (the HUD found another way), for 240 Hz.

## Learned

- The software build as a reference without any GPU (#24): WINPOD.EXE from the CD (Watcom, no
  MMX, 16 bit 555) runs with this runtime up to a race, with no hooks (a `Version` of its own,
  the `pvr()` way) and about 340 more entries for the function discovery (`mov reg, imm` of
  code addresses that follow a `ret` or padding). It hangs in the menus now and then (not
  looked into). Its shade table: [0x634dcc], 256 rows (light >> 7) of 256 colours, u32 with
  the 555 word twice; the sky's spans 0x4d6900, its polygons 0x494ee8, drawn by 0x4950d4; the
  sky 0x48c8f4 is the 3dfx build's 0x48d774. The track chosen last is kept for the next start,
  in either build.

- A pace must never be left to the driver (#22, 2026-12-23): with vsync and a picture each
  refresh in fullscreen `Pacer::pace_on` did not wait, the driver held each swap back until
  the one before was shown (8.1 ms at 120 Hz). After a pause it let them through (0.2 ms; 3
  of 4 runs here at 120 Hz, never at 240) and the pictures came with the logic's frames, 2,
  8, 11 and 11 ms apart. PACELOG did not show it (it writes the times planned): measure the
  swaps' own times.

- Linux, present thread (recomp_kit 9e41d9b, 2026-12-12): its context, first current without a
  surface, had GL_NONE as draw/read buffer and kept it once it got the window: it drew
  nothing. `Shared::present` now sets BACK after take_surface.

- MMX build PODX3DFX.EXE (tried 2026-12-11, dropped): its 524 MMX instructions (18 functions
  from 0x4ce590) are only the sound mixers (0x4c0568, Dolby 0x4c0828), which mixer.rs replaces;
  drawing, physics and AI are plain x86/x87 as in WPOD3DFX. It ran with every hook (vermap
  map, its own mixer addresses, its larger DGROUP), showed Intel's MMX splash (~4 s) and gave
  fewer fps with steadier frame times: no gain worth a second build. Kept from it: the MMX
  lifter (recomp_kit 6fd23e4); vermap pairs import thunks by name (their order differed),
  `--check`; discovery takes no number pointing at Watcom's filler; fault reports name the
  host code (`rust_pod_gold.exe+0x...`, look it up in the .pdb); recomp_kit f1fcfaa.

- Championship saving (issue #5, 2026-12-05): not a port bug. The statistics screen after a
  championship race (menu 60, set up by 0x43404a) lets Save be pressed only after every fourth
  race ([0x6681ac] = 3, 7, 11; it only counts up when the race was won), so after the others the
  button stays dark and quitting loses the progress, also in the original. Save leads to the 16
  slots (menu 45), the name, then Data\ChShip\PODn.NS (works, the folder is made). F10 Gameplay
  "Save every race" (on) makes it pressable after every race but the last; a save loads back to
  the same statistics screen and race. Scripted name input needs `char@` events (keys give no
  WM_CHAR).

- Sound late and with gaps (issue #5, 2026-12-05): the game keeps 100 buffers of 10 ms written
  to waveOut ([0x4ed268], written at 0x4c4d40) and mixes one when one is done, so every sound
  was heard a second late. With fewer buffers, three things in the framework gave gaps (logged
  now as "audio stream gap"): GetMessageA off the window thread did not wait (window::pump
  returns at once there): the sound thread spun, taking the mixer's lock against the audio
  callback all the time (likely the distortion on other machines); it also polled the CD, whose
  lock was held while MCI_PLAY read the whole track (~155 MB); and the semaphores were unfair:
  the game thread released its render lock [0x69b4e4] and took it again at once, the sound
  thread waited up to 90 ms for it (Windows hands a released count to a waiting thread). Now:
  a condvar wait for thread messages, the track read without the lock, semaphores first come
  first served, and 6 buffers (F10 Advanced "Quick sound"; off: the original's 100). The render
  lock is still held ~55 ms once while the game loads at its start (no sound then).

- Fog: no version has it. WPOD3DFX has table fog code (0x4981d8: table 0x498110, grFogMode(2),
  grFogTable), but nothing calls it; a race only sets grFogMode(0). WPODD3D (Direct3D 1,
  execute buffers) sets no fog render state (0x1c, 0x22..0x26). The 3dfx version is the
  richest: only it has FINPOD2.AVI and PLAK3DFX.BBM, its own Mirror_Faces and
  ModeCameraDuplex allocations; the D3D one only adds texture shrinking/swapping
  (Texture.swp) and a Gouraud table.
- The sky's depth clipping cuts a polygon in bands one after another (0x48e1db..), each band's
  far part again: a vertex of a later band lies between a point and an earlier band's vertex.
  subpixel.rs keeps the vertices it placed for the next bands (else a gap stayed in the sky).
- Missing surfaces in the distance (the clear colour flashing through, Beltane straight on): the
  game never sends them to Glide, also in the original. Not the sub-pixel places, not the
  pictures in between, not Glide (no culling, no depth clipping). LevelView (bits 6..7 of
  [0x4ee0e1]) changes nothing in this EXE.
- Sound effects: the tracks' sound events of type 12 ("lance reverb force N", FIX.MEG) set an
  effect mode 0..6 (0x4c5ed8) in every version. The 3dfx mixer (0x4dc10a) does one echo for any
  mode but 0; the MMX version's (PODMMX 0x4b8f38) has a reverb per mode 1..4, a flanger (5) and
  an echo (6, never fed there), and with the "Dolby" option (read by all versions, used only by
  MMX: 0x4b91f8) a surround channel per voice (+0x44) through a Hilbert band-pass FIR, Lt = L + S,
  Rt = R - S. mixer.rs replaces the 3dfx mixer with all of it (the FIR's taps are designed at
  start as the MMX version does). The voice records and the sound engine are the same in both.

- Panini projection against the swimming (2026-12-01): tried and removed, the user did not like
  it. Done in Glide: each triangle of the race view taken back to the camera's space (exact
  place, centre and focal lengths, depth from oow), cut into up to 8x8 pieces (a power of two
  per edge, points on a coarser shared edge on its straight pieces: no cracks) and projected
  with Panini scaled to keep the side edges; ~2 ms more per view. It works, but the bent lines
  and the magnified middle looked worse than the field of view setting.
- The logo is opened twice: the first pass (0x48f9d0 with [0x5b1308] = 0: DrawDibDraw into the
  window, 2000 frames, no sound) takes ~0.23 s and is never meant to be seen (on a Voodoo the
  window is not the screen); the second plays it through Glide's LFB with its sound. Nothing
  to fix.
- Joysticks: POD reads them with joyGetPosEx (only X, Y and the buttons; 0x47bb00 detects,
  0x47bce4 calibrates from joyGetDevCapsA's ranges and wants the stick centred at the start,
  0x47bfd4 reads into 0x655edc, player 2 at +0x88). The steering per car (0x415f98) picks by
  the controller: analog X in 0x415ad0, Y as gas/brake in 0x418098. The pad must be connected
  when the game starts.
- Fog: glide.rs does table fog now (grFogTable, grFogMode 2: the entry for the pixel's w,
  interpolated). POD itself never turns Glide fog on: every grFogMode call passes 0 (0x4a6a61,
  0x4a6b0b, 0x4a6c3d); 0x4a5e00 loads an exponential table first, and the only
  grFogMode(GR_FOG_WITH_TABLE) is in 0x4981d8, which nothing calls.
- The cars were white: POD downloads their textures, then calls grSstWinOpen again and draws
  with them. The Voodoo keeps its TMU memory through grSstWinClose/grSstWinOpen; glide.rs
  dropped it with the old screen. Now the textures and the palette go over to the new one
  (`Tmu`).
- The intro "wobbled" after ~49 s: Indeo 4 B-frame groups come as I+P1 B B P2 B B ... Pn B B
  NULL and are shown I B B P1 B B P2 ... Pn. FFmpeg (and our port of it) showed each P at once
  and P1 at the NULL, so every third picture jumped ahead and back. The `indeo` crate now
  holds each P back until the B-frames after it are shown. game_videos.rs compares with
  FFmpeg's pictures put into that order (`ffmpeg_order`).
- Ubi.ini's Directory was written as "...\POD\r" (write_ubi_ini wrote a backslash and "r"
  where it meant a backslash and a line end): the
  game did not find its folder and took every file from the CD drive (D:, which maps to the
  game folder too, so nothing showed). The folder is now set at every start.
- What the game opens (TRACE_API, menu to race): only files below DATA (BINARY, RECORDS), the
  Ubi.ini and IR41_32.DLL's name. It also tries pod2_0\pod2_02.exe and terrain.det and goes on
  without them. The first start without Ubi.ini's PlayIntroAtStart plays the intro (as the
  original does after its installer).

- The CD holds every version loose (WPOD3DFX.EXE: Glide without MMX; PODX3DFX.EXE: Glide with
  MMX; PODFXM64.EXE: Glide with the Maxi Sound 64's MIDI). The port uses WPOD3DFX.EXE. The
  Maxi Sound version only adds MIDI music on the card's wavetable chip (94DLL32.dll
  mpuMessage); the CD's audio track sounds better anyway.
- The game reads C:\WINDOWS\UbiSoft\Ubi.ini ([POD2_0] Directory with a backslash at the end,
  Language, Configuration = the CONFIG's number in INSTDATA\UBI.INS). `write_ubi_ini` in
  lib.rs makes it below the game folder when it is missing. Paths under `install_dir` are
  the game folder (`host_path`).
- Watcom: a function's jump table lies in front of its code (`past_own_table`); the linker
  keeps unused library functions (found after the code before them, `gap_starts`); functions
  share tails that are called on their own (an operand naming an instruction start becomes
  an entry). `ret n` with n not a multiple of 4 marks data decoded as code.
- `cargo build --release` does not build rtools: use `--workspace` after changing recomp.
- The sound thread waits in GetMessageA for waveOut's MM_WOM_DONE (CALLBACK_THREAD): messages
  posted to a thread go only to that thread, the windows' messages only to the thread that
  made the first window.
- Glide 2 uses the vertex's oow for TMU 0 unless grHints(GR_HINT_STWHINT,
  GR_STWHINT_W_DIFF_TMU0) says otherwise. POD never calls grHints and leaves garbage in the
  TMU's oow (98, 569, NaN): the HUD drew one texel (beige rectangles) and parts of the track
  vanished once the car was in a curve. glide.rs now prefers the vertex's oow (the TMU's only
  when the vertex's is 0, as Recoil leaves it). Also in recomp_kit.
- The game swaps with grBufferSwap(0) and its time step is at least 700/65 ms (0x4b0554):
  above ~93 fps the race ran too fast. Giving it the real time instead (whole ms, at least
  1 ms) kept the race clock right but broke the physics (fixed point, made for steps of 700
  and more): at unlimited (~870 fps, steps of 1 to 2 ms) the computer's cars stopped after
  the start (measured: positions per second of the 8 cars, 0 at steps of 1, 2 and 4 ms, some
  at 7, none at 11) and every touch did great damage (collision speeds are a distance divided
  by the step, 0x420c0c). Never shorten the logic's frame (GUIDE 8b): the race now has a
  fixed logic rate with pictures in between (frames.rs); the menus keep the real-time step.
- The race loop (0x49d5e4): logic (0x49d843..0x49d953), the time step (call at 0x49d960),
  the render lock, [0x585120] = 0: the HUD over the last picture inline (0x49dabf..0x49dbac,
  per view), the swap 0x49cda0, the clear 0x49cd64, the scene 0x49d4a0. The logic comes before
  the time step: pictures drawn there already have the next frame's logic in memory. What the
  scene draws: per car the group [0x669440 + i*0xb0 + 4] (16.16 rotation at +0x48, place at
  +0x6c, written by the logic; the physics' own values in the player's record
  [0x669440 + i*0xb0] = 0x6656a0 + i*0x558 are not drawn from), the view 0x6699c0 + k*0xd4
  (place +4, rotation +0x10). Found by moving each candidate in pictures only.
- A picture swaps first and is shown a swap later: `LogicClock::frame` checks only the
  pending swap, so a picture can be shown after the next frame is due. Its alpha then goes up
  to 512: between the newest noted frame and the memory's (the logic has run).
- Closing hung now and then: the shutdown (0x4a8704) takes the render lock (semaphore
  [0x69b4e4]), kills the game thread with TerminateThread and asks the sound thread to stop;
  the sound thread takes the same lock around every waveOutWrite. TerminateThread was ignored
  (the dead thread took the lock back), and the shutdown never gives the lock back: the hook
  on 0x4c0414 does. `RUSTPODGOLD_WATCH=1` shows each thread's last import and what it waits
  for.
- Keys reach the game only through DirectInput's event (SetEventNotification): the message
  loop waits for it, then reads GetDeviceData (Escape, Enter in menus).
- The sound start-up asks MCI_SYSINFO (number of CD drives). Without the music (game_files/
  Music, taken from a cue sheet in game_files or next to the program) the game shows "Problem
  with SoundDriver initialization".
- Videos (0x48f114): AVIFileOpenA, every stream by AVIFileGetStream, AVIStreamGetFrame with
  no wanted format (a packed 24-bit bottom-up DIB the game copies itself); the sound goes to
  waveOut as MS ADPCM with CALLBACK_WINDOW, the game polls WHDR_DONE. The game plays them
  only when SYSTEM.INI [Drivers32] VIDC.IV41 names ir41_32.dll and that file is in the system
  folder: kernel32 answers both for the codecs avi.rs decodes. The `indeo` crate now has
  FFmpeg's Indeo 4 (B-frames: FINPOD2), all six videos bit-exact with FFmpeg (`cargo test
  --release -p indeo -- --include-ignored`); adpcm.rs bit-exact too (`-p win32 adpcm`).
