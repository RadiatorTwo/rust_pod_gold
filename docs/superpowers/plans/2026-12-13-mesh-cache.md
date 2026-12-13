# Mesh cache and lean 3D vertices (stage B1) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Fewer CPU cycles per mesh in a race: meshes read once into a Rust cache, camera-space
vertices 15 words instead of 24, the same pictures.

**Architecture:** `src/mesh_cache.rs` holds per mesh (keyed by address, checked against the
mesh header) the polygons as `gpu_mesh::draw` needs them; `gpu_mesh` walks the cache instead of
the guest records when the setting is on. `glide.rs` gets a second batch for camera-space
vertices with its own layout and a texture buffer of draw words.

**Tech Stack:** Rust, glow (OpenGL 3.3 core), GLSL 330.

**Spec:** `docs/superpowers/specs/2026-12-13-mesh-cache-design.md`

## Global Constraints

- Nothing derived from the EXE committed; meshes read from guest memory at run time.
- Addresses through `Us(..).at()`.
- No environment variables for hand tests: setting "Mesh cache" in F10 Advanced, registry key
  "MeshCache".
- Same pictures as today's GPU path; no more draw calls a frame than today (noticeably).
- Logic never stepped by pictures.
- Build: `cargo build --release --workspace`; test runs with `RUSTPODGOLD_BACKGROUND=1`; the
  game EXE is `target/release/game_files/POD/WPOD3DFX.EXE` (run with the working directory
  `target/release`).
- Commits without any AI attribution line.

## Review Focus

- A mesh freed and its memory reused by another mesh with the same counts and pointers (next
  race, other car): the cache must be dropped at the race clock's restart (Task 4 test
  `cleared_on_reset`).
- Animated textures: the texture number changes while the rest stays: read each frame (Task 3
  `texture_read_each_frame` in the check build).
- Split screen: two views, two projections, one cache: entries must not carry per-view data
  (Task 3: the cache holds no camera or projection).
- A batch whose draw-word table outgrows the texture buffer: flush, never drop vertices
  (Task 2 test `table_full_flushes`).
- The setting switched mid-race: off goes back to today's path the same frame, on rebuilds
  lazily (Task 4).

---

### Task 1: Commit the cap lift, count draw calls

**Files:**
- Modify: `src/lib.rs` (`pace`, done), `src/frames.rs` (`in_race`, done), `src/hooks.rs` (comment, done)
- Modify: `crates/win32/src/platform/glide.rs` (`Glide::flush`), `crates/win32/src/platform/stats.rs` (`summary`)

**Interfaces:**
- Produces: `stats::summary()` text gains `, {n} draws/frame` (draw calls per shown picture, the
  window's mean).

- [ ] **Step 1:** Commit the cap lift alone: `git commit -m "A race's pictures without the 1000 fps limit (its logic has a fixed rate); the menus keep it"` (files above, already edited and built).
- [ ] **Step 2:** In `Glide::flush`, count each `draw_arrays` in a static `AtomicU64`; `stats.rs` reads and resets it per window with the frame count and prints draws per frame.
- [ ] **Step 3:** Build, run the scripted race (CLAUDE.md INPUT plus `19000:pad@RT=1*25000`, `WINDOW=2560x1440`, `SAMPLE=1`), note the baseline draws/frame and fps in the plan's log section below.
- [ ] **Step 4:** Commit `"Stats: draw calls a frame"`.

### Task 2: Lean camera-space vertices in glide.rs

**Files:**
- Modify: `crates/win32/src/platform/glide.rs` (`add_3d`, `flush`, `vertex_layout`, `VS`, the `Glide` struct, program setup)

**Interfaces:**
- Consumes: `Vertex3`, `Projection`, `Lights` unchanged (callers `gpu_mesh.rs`, `sky.rs` untouched).
- Produces: `const VERTEX_3D: usize = 15;` layout `[pos 3 f32, rgba 4 f32, st 2 f32 (scaled by k), box 4 f32, 1/z f32, table index u32]`; table entries `[u32; 8]` = constant colour 4 (f32 bits) + mode 4.

- [ ] **Step 1: Write failing tests** (a `#[cfg(test)] mod tests` in glide.rs over a pure helper `fn push_words(table: &mut Vec<[u32; 8]>, words: [u32; 8], cap: usize) -> Option<u32>`):
  - `same_words_share_entry`: two pushes of equal words return the same index, table len 1.
  - `new_words_new_entry`: different words → index 1, len 2.
  - `table_full_flushes`: with `cap = 2` and a full table, a third distinct push returns `None` (the caller flushes, clears, pushes again).
- [ ] **Step 2:** `cargo test -p win32 push_words` → FAIL (not defined).
- [ ] **Step 3:** Implement `push_words` (compares with the last entry only: runs of equal words) and the lean path: a second `Vec<u32>` batch `batch3`, its own VBO/VAO with `VERTEX_3D` layout, the table uploaded to a `TEXTURE_BUFFER` (`RGBA32UI`, 2 texels an entry) bound to a free unit; the VS compiled a second time with `#define LEAN` reading `kc`/`mode` by `texelFetch(words, 2 * idx)` / `+1`, q = 1. `add` flushes a pending `batch3` and `add_3d` a pending 2D batch (one layout a batch). Cap: 4096 entries.
- [ ] **Step 4:** `cargo test -p win32 push_words` → PASS; `cargo build --release --workspace` clean.
- [ ] **Step 5: Same pictures.** Before the change (stash or the commit before) and after: savestate in a race (`cheats` build, `"23000:save"` once, then `"8000:load"`), press Esc after the load so the race pauses, `SHOT='shotN/s{t}.png'` at a time inside the pause; compare the two PNGs' decoded pixels (a small Python stdlib script in the scratchpad). Expected: identical. If the pause shows no 3D scene, compare the race shots by eye at the same savestate and say so.
- [ ] **Step 6:** Scripted race: draws/frame not noticeably above Task 1's baseline; fps noted.
- [ ] **Step 7:** Commit `"Glide: camera-space vertices 15 words, their draw words in a texture buffer"`.

### Task 3: The mesh cache

**Files:**
- Create: `src/mesh_cache.rs`
- Modify: `src/lib.rs` (`mod mesh_cache;`)

**Interfaces:**
- Produces:
  - `pub struct Header { verts: u32, tris: u32, quads: u32, count: i16, tri_count: i16, quad_count: i16 }` read from `[mesh+0xc]`, `[mesh+0x14]`, `[mesh+0x18]`, `[mesh]`, `[mesh+2]`, `[mesh+4]`.
  - `pub struct Face { at: u32, idx: [u16; 4], n: u8, normal: [i32; 3], halves: Option<[[i32; 3]; 2]>, uv: u32, colour: u32, flags: u32, b: u8, quad: bool, drawn_at: u32, mode8_at: u32 }` (`drawn_at`/`mode8_at`: the record's addresses read each frame: +0x1c/+0x1f, +0x36/+0x39).
  - `pub struct Mesh { header: Header, faces: Vec<Face> }`
  - `pub fn get(mesh: u32) -> std::rc::Rc<Mesh>` (built or rebuilt when the header differs). An `Rc`, no borrow held while drawing: the guest calls made while drawing a mesh can draw another one (`gpu_mesh::Bufs` notes the same).
  - `pub fn clear()`.
  - `fn read_mesh(rd8: impl Fn(u32) -> u8, rd32: impl Fn(u32) -> u32, mesh: u32) -> Mesh` (pure over readers, for tests).
  - `#[cfg(feature = "cheats")] pub fn check(mesh: u32, m: &Mesh)`: compares every cached field with memory, logs `mesh cache: {mesh:#x} face {k} {field} differs` once per (mesh, field).

- [ ] **Step 1: Write failing tests** in `mesh_cache.rs` over a fake memory (`HashMap<u32, u8>` with helpers to write a mesh: 4 vertices, 1 triangle, 1 split quad):
  - `reads_triangle`: face 0 idx `[a, b, c, 0]`, n 3, normal from the record, flags `(b & 3) | byte(+0x1a)`.
  - `reads_split_quad`: face 1 n 4, `halves == Some([normal at +0xc, normal at +0x18])` when `+0x36 & 0x10`.
  - `header_change_rebuilds`: `get` after changing `[mesh+2]` returns the new face count.
  - `texture_read_each_frame`: `Face` has no texture number field (it is read from `uv` each frame) — a compile-level check: the test reads `rd16(face.uv)` from the fake memory after changing it and sees the new value.
- [ ] **Step 2:** `cargo test --lib mesh_cache` → FAIL.
- [ ] **Step 3:** Implement as the Interfaces say; storage a `thread_local!` `RefCell<HashMap<u32, Mesh>>` (the game thread draws).
- [ ] **Step 4:** `cargo test --lib mesh_cache` → PASS.
- [ ] **Step 5:** Commit `"Mesh cache: a mesh's polygons read once, checked against its header"`.

### Task 4: gpu_mesh draws from the cache; setting; drop on reset

**Files:**
- Modify: `src/gpu_mesh.rs` (`draw`, `Draw::polygon`, `Draw::turned_away`, `Polygon`), `src/options.rs` (row after "GPU light"), `src/frames.rs` (`logic_step`)

**Interfaces:**
- Consumes: `mesh_cache::{get, clear, Face}`; Task 3's `check` under `cheats`.
- Produces: `pub static MESH_CACHE: Setting = Setting::new("MeshCache", "MESH_CACHE", true);` in `mesh_cache.rs`.

- [ ] **Step 1: Write failing test** `cleared_on_reset` in `mesh_cache.rs`: after `get(m)` then `clear()`, the next `get` reads memory again (fake memory changed between, counts and pointers equal: the new data is seen).
- [ ] **Step 2:** `cargo test --lib mesh_cache` → FAIL until `clear` is called as tested.
- [ ] **Step 3:** In `frames::logic_step`, where the clock starts anew (`logic.reset()`), call `crate::mesh_cache::clear()`.
- [ ] **Step 4:** `draw`: when `MESH_CACHE.get()`, walk `get(mesh)`'s faces instead of the records; per face read the drawn byte and mode-8 byte at `drawn_at`/`mode8_at` each frame; `turned_away` takes the cached normal; `Polygon` built from `Face` (or `Draw::polygon` takes `&Face`); env-mapped faces and shadows go through the same code as today. Under `cheats`, call `check` once per mesh per race (a `HashSet` of checked meshes, cleared with the cache).
- [ ] **Step 5:** F10 row "Mesh cache": "Each mesh's polygons read once (faster). Off: read from the game's memory every picture".
- [ ] **Step 6:** `cargo test --lib` PASS; build; same-pictures check as Task 2 Step 5 with the setting on vs off: identical.
- [ ] **Step 7:** Commit `"gpu_mesh: polygons from the mesh cache (F10 Mesh cache)"`.

### Task 5: Check on every track, measure, write up

**Files:**
- Modify: `PLAN.md`, `DONE.md`, `data/symbols.txt` (mesh header fields if new), `CLAUDE.md` (game files now under `target/release/game_files`)

- [ ] **Step 1:** Build `cargo build --release --features cheats`; give the user the start command `target\release\rust_pod_gold.exe 2> mesh_check.txt` (run in `target\release`). The user races several tracks; then `rg "mesh cache:" mesh_check.txt`. Expected: no lines. A field that differs moves to "read each frame" (Task 3/4 change, tests updated).
- [ ] **Step 2:** A/B profile with the linker map (`cargo rustc --release --bin rust_pod_gold -- -C link-arg=/MAP:<abs>\target_map\pod.map` with `CARGO_TARGET_DIR=target_map`; `SAMPLE=1 SAMPLE_RAW=<file> SAMPLE_FROM=23`), setting on vs off, symbolised. Note fps and the mesh path's share.
- [ ] **Step 3:** PLAN.md: B1 results, B2 still open; DONE.md entry; CLAUDE.md game file path.
- [ ] **Step 4:** Port the lean vertex (Task 2) to recomp_kit's `crates/win32` (framework change useful to other games), its own commit there.
- [ ] **Step 5:** Commit `"PLAN: mesh cache measured"`.

## Log

(baseline and results go here while working)
