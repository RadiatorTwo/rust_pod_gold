# Mesh cache and lean 3D vertices (stage B) — design

Date: 2026-12-13. Status: the user chose the way "first B1, then B2 on top" and asked to lift the
1000 fps cap in a race (done, `lib.rs` `pace`, `frames::in_race`).

## Intent

The cap is gone in a race: 2560x1440 Beltane runs at 900-1200 fps, CPU-bound. The profile
(same script, cumulative from 23 s, linker map `target_map/pod.map`) of the game thread:

- the mesh path ~32 %: `gpu_mesh::Draw::polygon` 10.2 %, `Glide::add_3d` 5.7 %,
  `gpu_mesh::draw` 5.1 %, `Glide::flush` with the driver's upload 4.5 %,
  `gpu_mesh::transform_row` 2.9 %, mesh matrix 0x457b74 and frustum 0x457c98 ~3.7 %;
- light ~13 % (0x425e88 6.8 %, `light::light_sum` 3.7 %, cones 2.4 %);
- sky ~6 %.

Most of the mesh path is the same work every frame: reading the same polygon records from guest
memory, the same decisions, a 96-byte vertex (`VERTEX` = 24 words) built and uploaded for each
corner. Success: more pictures a second in a race, the same look.

## Goals

- **B1 (this design):** each mesh read once into a Rust structure (`MeshCache`); per frame only
  what can change is read. A lean vertex format for camera-space vertices (`draw_3d`), so less is
  built and uploaded. The same order, the same bit-exact CPU transform, the same look.
- **B2 (after B1 is measured, its own design then):** positions and texture places kept on the
  GPU per mesh; per frame the matrix, the light values and an index list of the faces seen.
- A setting "Mesh cache" (F10 Advanced, on by default; off: today's `gpu_mesh` path), as every
  improvement.
- Measured A/B at the same place (savestate or the scripted race), with the linker map.

## Non-goals

- B2 itself. The light (0x425e88, `light.rs`) and the sky: their own steps later.
- No change to the env-mapped polygons (the game rewrites their texture places each frame) and
  the shadows (mode 2): they keep today's path inside `gpu_mesh`.

## Anti-goals

- A different look: a missing or extra polygon, another texture, other light, another order.
- A cache that goes stale: a mesh freed and its memory reused (another track, another car) drawn
  with the old data.
- More draw calls than today.

## Constraints

- Nothing derived from the EXE is committed; meshes are read from guest memory at run time.
- `Us(..).at()` for addresses; the game's own functions still called where the fill sets state
  (texture 0x4a07b0, the grColorCombine etc. thunks) so Glide's state is the game's.
- The settings menu and registry, no environment variables for hand tests.
- Logic never stepped by pictures.

## How a mesh is drawn today (`src/gpu_mesh.rs`)

`draw` per mesh: frustum (guest), matrix (guest 0x457b74), `transform_row` x3 into XS/YS/ZS,
the light step, then for each triangle (record 0x28 bytes at [mesh+0x14], count i16 [mesh+2])
and quad (0x44 bytes at [mesh+0x18], count i16 [mesh+4]): drawn flag and mode-8 byte, indices,
normal(s), `seen` (ZS against near and view depth), back-face test against the camera in mesh
space, state (texture choice, combine, chroma through the game's thunks, cached in
[0x5ace1c]), then three `Vertex3` per triangle into `tris`, flushed to `glide::draw_3d(_lit)`.
`Glide::add_3d` turns each `Vertex3` into 24 words: pos, rgba, st*k, q, the constant colour
(4), the mode words (4), the triangle's st box (4), 0, 1/z.

## Design (B1)

### The cache (`src/gpu_mesh.rs` or a new `src/mesh_cache.rs`)

- Keyed by the mesh's address. An entry holds what does not change between frames: vertex
  count, per polygon its record address, corner indices (3/4), normal(s) (as f64 or i32, for the
  back-face test without guest reads), split halves, the record's flag bytes that select state
  (flags from +0x1a/+0x34 and b), the colour, the texture places (bytes) and whether it is
  env-mapped.
- **Validity:** an entry is checked cheaply on every use against the mesh header (vertex,
  triangle and quad counts; the vertex, triangle, quad and texture-place pointers). Any
  difference: rebuilt. All entries dropped when a track loads (the game's load, or the race's
  start) so reused memory can't match by chance.
- **Read every frame, not cached:** the drawn bit (+0x1c / +0x36) and the mode-8 byte, the
  texture number (first i16 of the texture places: animated textures may change it). Whether
  more of a polygon changes at run time is unknown: a check build (`cheats` feature or a debug
  assertion) compares the cache against memory each frame for a race on every track before the
  setting goes on by default.
- XS/YS/ZS stay computed by `transform_row` (bit-exact, `seen` needs ZS; light uses them).

### Per frame

`draw` walks the cached polygons instead of the records: the frame's reads are the drawn bits,
the texture number and the vertices' XS/YS/ZS and light values. State changes as today and in
the same order (no buckets in B1). Env-mapped polygons and shadows: today's code.

### The lean vertex (`crates/win32/src/platform/glide.rs`)

- Camera-space vertices get their own layout (details below), with a per-vertex index into a
  per-batch table of draw words instead of 8 words of them per vertex, so a batch still spans
  texture and combine changes as today. q = 1 is set in the vertex shader.
- 2D vertices (`Glide::add`) keep today's layout.

- **Every** camera-space vertex goes lean: meshes, env-mapped polygons, shadows, the sky
  (`draw_3d`, `draw_3d_lit`, `draw_3d_blended`). Only 2D vertices (`Glide::add`) keep the old
  layout. A batch holds one layout; where 2D and 3D meet under the same state a new draw starts
  (today they could share one). Those meetings are few (pass and view boundaries): the number of
  draw calls a frame is counted before and after, and must not grow noticeably. (Our call.)
- **Same numbers as today:** the colour stays 4 f32 (the bands' ramps have fractions), 1/z is
  still worked out on the CPU (the GPU's division is not IEEE-exact: depth and z-fighting could
  shift). The saving comes from the 12 words of constant colour, mode words and st box. The
  goal is pixel-identical pictures to today's GPU path. (Our call.)
- **The st box** stays per triangle, worked out in `add_3d` as today (4 f32): the sky and the
  env-mapped polygons have no cached places, and the min/max is cheap. The saving is the
  constant colour, the mode words, q and the spare word: 24 words become 15 (pos 3, colour 4,
  st 2, box 4, 1/z 1, the table index 1). The table of draw words (constant colour 4, mode 4)
  reaches the shader as a texture buffer (`usamplerBuffer`, GL 3.1 core; a uniform array would
  not fit beside the 128 cone vec4s), one entry for each run of vertices with the same words.
  (Our call.)
- **Dropping the cache:** when the race clock starts anew (`frames::logic_step`: a new race,
  back from a pause, a savestate loaded). Outside a race the header check alone guards.
  (Our call.)

### Setting

`MeshCache` setting (F10 Advanced, key "MeshCache", on by default once checked). Off: today's
`gpu_mesh` path. The lean vertex has no switch: it is an internal format with the same pixels,
checked by screenshots; it goes to recomp_kit too once checked (a framework change useful for
other games). A/B of each step: the cache by the switch, the lean vertex by the commit before
it.

## Left to the builder

- Module split, names, the exact lean layout and how the draw-word table reaches the shader
  (uniform block size, or texture buffer), as long as draw calls do not grow and the look is the
  same.
- The track-load hook point for dropping the cache (find the game's track load; `pictures::forget`
  and `frames::after_load` are near it).
- Whether the back-face test uses cached f64 normals or i32.

## Verification

- `cargo test` for the cache's validity rules (pure Rust parts).
- The check build on every track: no difference between cache and memory, or the field found
  moves to "read every frame". The user drives the races by hand (`cheats` build, a log line
  for each difference); Claude reads the log.
- Screenshots at the same savestate with the setting on and off: equal pictures.
- A/B profile with the linker map (`cargo rustc --release --bin rust_pod_gold -- -C
  link-arg=/MAP:...` into `target_map`, `SAMPLE=1 SAMPLE_RAW SAMPLE_FROM=23`).
