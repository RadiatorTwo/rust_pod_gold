# GPU meshes and sky — design

Date: 2026-12-11. Status: the user chose "all of it" (sky speed-up, meshes on the GPU, sky on
the GPU) and asked to go ahead.

## Intent

POD runs at 250+ fps on the user's machine, Expendable (newer, more effects) at 700+. The
profile of a race (Beltane, 640x480, 2026-12-11) shows where the game thread goes:

- 53 % our own Rust code, 30 % the game's code, 17 % system and driver.
- The sky band (`sky.rs`) 22 %: fixed first (grid points once, no allocations per quad): ~8 %.
- `subpixel.rs` ~15 % (`vertex` alone 10-14 %): it exists only because the game projects to
  whole pixels on the CPU and we look up the exact places afterwards.
- `Glide::add` ~8 %, the game's transform (0x4db803), projection, clipping (0x499be4,
  0x491a40), polygon walks (0x493160, 0x492838, 0x491e34) and fills (0x486ca4) together ~20 %.

As in Expendable, the real fix is to stop doing the 3D work on the CPU: the GPU projects and
clips, the CPU work per vertex shrinks to almost nothing.

## Goals

- Every mesh drawn through draw_mesh 0x4267f0 (track sectors, their objects, dynamic objects,
  cars, shadows) is drawn from Rust: vertices go to the GPU in camera space, the vertex shader
  projects them, the GPU clips at the near plane and the view's edges.
- The sky (the game's polygons and our band) is drawn the same way, as directions.
- `subpixel.rs`, `texel.rs` and the game's projection, clipping and fill code are no longer on
  the path of these meshes.
- Same look: same textures, combine, light bands, passes and order, chroma key, depth.
- A setting "GPU geometry" (F10 Advanced, on by default; off: the game's own path), as every
  improvement (memory: improvements switchable).
- Measured A/B, at the same place.

## Non-goals

- No new effects, no new lighting. The game's light (0x4267a4 with light.rs) stays on the CPU.
- No new graphics API. The Glide layer on OpenGL stays, and its fragment shader too.
- HUD, text, menus, videos, the LFB stay as they are.

## Anti-goals

- A different look: other light, missing polygons, other draw order of the blended passes.
- Only Beltane working. Every track, split screen, pictures in between, widescreen (Hor+),
  upright camera, the far draw distance must keep working.

## Constraints

- Nothing derived from the EXE is committed: meshes are read from guest memory at run time.
- Addresses through `Us(..).at()` as everywhere.
- No environment variables for what is tested by hand; the setting is in the F10 menu and the
  registry.
- Logic is never stepped by pictures (memory: logic never by FPS): only drawing changes.

## How the original draws a mesh (recon 2026-12-11; notes go to data/symbols.txt)

draw_mesh 0x4267f0 (eax mesh, edx camera, ebx light sector):

1. kind byte [mesh+6]: 1 or 4 (or [0x72d638]) no culling, else frustum 0x457c98.
2. 0x457b74: object-to-camera matrix (rows' = M^T * camera rows, 16.16 truncated; t = rows .
   (pos - cam), rounded).
3. 0x457a14 / 0x4db803: per vertex X, Y, Z (16.16, Z depth, forward positive) into 0x5463d0,
   0x550010, 0x559c50; then project 0x4db97c to whole pixels (x = cx - X*fx/Z, y = cy - Y*fy/Z).
4. 0x4267a4: per-vertex light (i32, 0..0x3ffe) into 0x656a30. Uses the camera-space arrays of
   step 3 for the cone lights (light.rs).
5. 0x492838: the triangles; then by mode [0x699e68]: 4 or 10 -> 0x493160 (quads, split when
   needed), else 0x491e34 (quads as 4-gons). They test each polygon (drawn bit, mode-8-only
   polygons, back face, view_depth, near, screen edges), near-clip (0x491a40) and call
   polygon_draw 0x488a14, which picks the fill function by mode (table 0x4889e8). The fill sets
   the Glide state per polygon (texture 0x4a07b0, combine, chroma; cached in [0x5ace1c]), 2D-clips
   (0x499be4) and draws a fan of grDrawTriangle.

Mesh record (0xd0): +0 vertex count i16, +2 triangles, +4 quads, +6 kind, +8 radius, +0xc
vertices (3 x i32 16.16), +0x10 normals, +0x14 triangles (0x28), +0x18 quads (0x44), +0x40
rotation (3x3 16.16), +0x98 place, +0xcc baked light bytes. Polygon records, flags, light bands,
texture choice, back-face rules, passes: scratchpad recon, copied into symbols.txt.

Depth: only oow = 65536 / Z is given (w-buffer, LEQUAL in a race).

## Approaches considered

1. **3D vertices into the existing Glide batch (chosen, stage A).** draw_mesh is hooked. Rust
   computes X, Y, Z per vertex (writing the game's arrays, so the light step stays the game's),
   runs the light step, then walks the polygons as the game does and sets the Glide state as
   the fill does. Each vertex goes into the batch with its camera-space place; the vertex shader
   projects it (fx, fy, centre, view offset as uniforms) and puts out a clip-space position, so
   the GPU clips at the near plane. The fragment shader, the state machine, the passes and the
   order stay. Removes transform-projection-clip-fill and all of subpixel's lookups for meshes.
2. **Static vertex buffers per mesh (stage B, after A is measured).** Each mesh uploaded once;
   per draw only the matrix and the light array. Removes the per-vertex batch building too.
   Needs the per-polygon state (texture layer, combine) in the buffer and buckets per state:
   larger, and only worth it if A leaves `Glide::add` on top.
3. **Keep the game's path, make our hooks cheaper.** Little gain: subpixel's lookups are the
   price of whole-pixel projection. Dropped.

## Design (stage A)

### Glide layer (crates/win32, `glide.rs`)

- The batched vertex gets a camera-space flag: attribute 0 becomes `vec3 pos` (x, y, w). For
  2D vertices w = 0 (as now). For 3D vertices (x, y, z) = camera space X, Y, Z in world units.
- New uniform block `proj`: fx, fy (pixels per unit at depth 1), centre (game pixels), the
  Glide x/y of game pixel 0 and the step per pixel (the tables 0x4ee4e8/0x4ee4ec are linear),
  the near plane. Set per mesh draw (one draw can't span two views: the projection is set by
  view).
- Vertex shader, 3D: px = cx - X*fx/Z, py = cy - Y*fy/Z; gx = x0 + px*sx (Glide space), as
  now to NDC; gl_Position = (ndc.xy * Z, Z - 2*near, Z): clipped at Z = near by the GPU, no far
  clip. The texture place and depth stay noperspective, given as s*oow, t*oow, oow, oow =
  1/Z: the same as the game's per-vertex values, interpolated linearly on the screen.
- A new entry `glide::draw_3d(tris, state)` or the existing `add` with host-side vertices
  (`Vertex3`), no guest memory: x, y, z, r, g, b, a, s, t. `add`'s `GlideExt::vertex` lookup is
  skipped for them.
- Back faces: decided by the CPU before (the game's rules); the GPU does not cull.

### Mesh drawer (src/gpu_mesh.rs, new)

- Hook 0x4267f0. If the setting is off, or the case is not handled (two-pass trilinear
  [0x699e62], an unknown mode or kind), `call_original`.
- Step 1-2: the game's own (call 0x457c98 / 0x457b74 through the CPU, or the same integer math
  in Rust; checked equal).
- Step 3 in Rust: X, Y, Z as the game rounds them (f64, the game's order), into the game's
  arrays (the light uses them). No projection.
- Step 4: the game's 0x4267a4 (light.rs hooks keep working).
- Step 5 in Rust: triangles then quads, the game's tests per polygon (drawn bit, mode-8-only,
  back face by the polygon's normal against the camera in object space, double-sided -> drawn,
  all beyond view_depth -> dropped, all behind near -> dropped), env-mapped UVs rewritten by the
  game's 0x4af5ac / 0x4af2d4 before reading them, state set as the fill function for the mode
  sets it (texture through 0x4a07b0, combine, chroma, constant colour; [0x5ace1c] invalidated
  after the mesh), light band -> r, g, b, a as the fill does, s = byte (+ half a texel as
  texel.rs does), t = byte. Quads as two triangles (i0 i1 i2, i0 i2 i3), split as the game.
- Modes first handled: 4 (track), 10 (dynamic), 0 (cars, objects), 2 (shadows). Others stay the
  game's until checked.
- The variants 0x4268f8 and 0x4274d4 (car parts) next, the same way.

### Sky (stage C, "3")

- The game's sky polygons (0x49b088) and our band are given as directions in camera space
  (x, y, z = the direction's components along the view's axes), with their own oow (the game's
  0.0002, the band's as now). The vertex shader projects them the same way; subpixel.rs's sky
  code and the 16.16 clipping of 0x48d774 are no longer needed for the look.
- The band's grid becomes a fixed list of directions; the CPU only writes colours.

### Check and measure

- `RUSTPODGOLD_GPU_CHECK=1` (a debug switch, not a setting): for each mesh the game's path runs
  too (into nothing drawn) and the polygons it draws are compared with ours: count, vertices
  (whole pixels vs our projection rounded), colours, texture. Mismatches logged.
- Screenshots with the savestate (cheats build), setting on and off, compared by pixels.
- Speed: `SAMPLE=1`, the same race, A/B, with the link map (GUIDE 8a).

## Left to the builder

- Whether steps 1-2 are called or ported (whichever is exact and cheaper).
- The vertex format change details, as long as 2D vertices draw as before.
- How state changes are batched (the Glide layer flushes on state change as now).
