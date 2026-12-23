# CLAUDE.md — POD Gold in Rust

Hand-over for future sessions. What is open and what was learned: **PLAN.md** (keep it current); what is done: **DONE.md**.

## Goal

A native port of POD Gold (Ubi Soft, 1997) with recomp_kit: the player's own EXE recompiled to native
code (Cranelift), Windows and DirectX in Rust (`win32` crate), playable on Windows and Linux.
Only code is shared; players supply their own game files. **Never commit anything derived
from the EXE** (translated code, extracted data). `game_files/` is git-ignored. Function
boundaries (`data/functions.json`) and our notes by address (`data/symbols.txt`) are fine.

## Rules

- Confirm before anything outward-facing or destructive (pushing, deleting).
- Clean Rust first, performance later.
- The GPU is never the limit with this old game: a low frame rate is CPU side (game code,
  our code, draw calls, driver). Measure (recomp_kit GUIDE 8a).
- Better than the original: glitches are fixed whether or not the original has them.
- No environment variables for what is tested by hand (cheat keys: Cargo feature
  `cheats`, never in a release; settings: menu or registry). Replay recordings with exactly
  the settings they were made with.

## How it works

- The framework, copied from recomp_kit into `crates/` (`recomp`: discovery, lifter, JIT,
  runtime; `win32`: the Windows layer; `tools`: `rtools`). This project's own copy: change it
  freely, with a test for the lifter (`crates/recomp/tests/`). recomp_kit's docs/GUIDE.md is
  the way through a new port, docs/LESSONS.md the known traps. A fix that other games need
  too: also into recomp_kit (ask the user).
- `src/lib.rs`: `Identity` (names, paths, registry key, CD) and `impl Game` (functions,
  self-modifying code, hooks, extensions); `src/main.rs` runs it.
- `launcher/`: the launcher (recomp_kit's `crates/launcher`, a workspace of its own), its look
  in `launcher/src/look.rs`: suits the game but drawn by us, never a picture or font of the
  game. Build: `cargo build --release --manifest-path launcher/Cargo.toml`.
- `src/hooks.rs`: game functions replaced by Rust (`call_original` runs the game's own).
- `data/symbols.txt`: what we know about the game's functions and data, by address.
- Switches (prefix `RUSTPODGOLD_`): `TRACE_API=1` every import call, `TRACE_MSG=1` window
  messages, `WATCH=1` where the game is every 2 s, `SHOT=file.png` screenshots,
  `INPUT="5000:click@320,240 8000:Enter"` scripted input, `RECORD=file.txt` records input,
  `NO_VIDEO=1`, `WINDOW=1280x960`, `COUNT=file` calls per function, `PACELOG=file` the camera's way per picture in a race
  (`pace_log.rs`: how evenly it moves), `BACKGROUND=1` (test runs:
  no start window, the window on the second monitor without taking the focus).
- Savestates (build `--features cheats`): Shift+F5 saves a race, Shift+F9 loads it, by script
  `"23000:save"` / `"8000:load"` (same track, race started the same way). A visual bug that
  depends on where the car is: load the same state in every test run. Times in shot names
  and INPUT count from the game's start, about 2.5 s after the program's: give `timeout` that
  much more.

## Known facts about the game

- EXE: `game_files/POD/WPOD3DFX.EXE` (Glide 2, no MMX, Watcom: sections AUTO/DGROUP). The
  CD's content is in `game_files/POD/`, the CD image (`POD2_0.BIN`/`.CUE`, track 2 = music)
  in `game_files/`. The music is taken from it once into `game_files/Music` (Ogg Vorbis,
  `win32::music`); without music the sound start-up fails.
- Ubi.ini: `game_files/POD/WINDOWS/UbiSoft/Ubi.ini`, made by `write_ubi_ini` (lib.rs).
- Threads: the main thread (window, game), a sound thread (waveOut with CALLBACK_THREAD,
  waits in GetMessageA for MM_WOM_DONE), a Glide/render thread synchronised by semaphores
  (ReleaseSemaphore/WaitForSingleObject around grBufferSwap, 0x4a32c7).
- 0x46f6c5.. reads Ubi.ini; 0x48ece9 asks SYSTEM.INI [Drivers32] VIDC.IV41 (Indeo 4.1; the win32
  layer answers for the codecs it decodes, avi.rs);
  0x4c70b0 waveOut caps check; 0x4c70e4 MCI_SYSINFO check; dialog 142 = sound driver
  problem; 0x472404.. stores the renderer's function pointers (mov reg, imm).

## How to work on it

- Build: `cargo build --release --workspace` (without `--workspace` rtools stays old).
- Run: `target/release/rust_pod_gold.exe target/release/game_files/POD/WPOD3DFX.EXE`, working
  directory `target/release` (the game files now live in `target/release/game_files`; the
  repo's `game_files/` is empty). Another build (target_map, target_cheats): give it that EXE path.
  Test runs always with `RUSTPODGOLD_BACKGROUND=1` (the user keeps working on the main monitor).
- Into a race (scripted): `RUSTPODGOLD_INPUT="1300:Enter 3600:Enter 4300:Enter
  8500:click@250,166 11500:click@190,70 14500:click@573,427 17500:click@410,436"` (the Enters
  skip the intro movies, the main menu shows at about 7.3 s; then single player, single race,
  track OK, car OK). The race shows at about 18 s. A scripted pad: `19000:pad@RT=1*25000`,
  `23500:pad@LX=0.3*1500` (control=value*ms).
- Screenshots: `RUSTPODGOLD_SHOT='shotN/s{t}.png'` into a new folder each run (shot*/ is
  git-ignored; Claude may not delete them with a wildcard, ask the user).
- After a fatal "call to unknown address": the function discovery missed an entry
  (`rtools dis <exe> all`, look who names the address; see PLAN.md Learned, Watcom).

## Next steps

See PLAN.md.
