//! Meshes projected by the GPU. Every mesh of a race (the track's sectors, their objects, the
//! dynamic objects, the cars) is drawn by draw_mesh 0x4267f0: the game transforms its vertices
//! into the camera's space (0x457a14), projects them to whole pixels (0x4db97c), lights them
//! (0x4267a4), then walks its triangles (0x492838) and quads (0x493160 or 0x491e34), which
//! test, near-clip (0x491a40) and fill (0x486ca4: Glide's state per polygon, 2D clipping
//! 0x499be4, a fan of grDrawTriangle) each polygon. `subpixel.rs` then looked up the exact
//! place of every vertex Glide got, `texel.rs` fixed the half texel of clipped polygons.
//!
//! With `GpuGeometry` (F10 Advanced, on by default) the hook does the same work without the
//! screen: the game's own matrix (0x457b74), transform rows (0x4db803) and light (0x4267a4),
//! then the polygons in Rust: the game's tests (drawn, the mode-8 pass's own, back face by the
//! polygon's normal, beyond the view's depth, behind the near plane), Glide's state set as
//! 0x486ca4 sets it (the same calls, the same cache [0x5ace1c]), the light's bands turned into
//! colours as it does, and the vertices given to Glide in the camera's space
//! (`glide::draw_3d`): the vertex shader projects them, the GPU clips them. No whole pixels,
//! no clipping on the CPU, no lookups. Modes whose fill is another function (shadows 2, the
//! passes 1, 5..9, 11) and the two-pass trilinear filter ([0x699e62]) stay the game's.

use recomp::rt::{Cpu, EAX, EBX, ECX, EDI, EDX, ESI, ESP, call_original};
use recomp::ver::Us;
use std::sync::OnceLock;
use win32::platform::glide::{self, Lights, Projection, Vertex3};
use win32::platform::setting::Setting;
use win32::platform::tween::call_regs;
use win32::platform::{alloc, guest_call, mem};

/// Meshes projected by the GPU (off: the game's own path, `subpixel.rs`).
pub static GPU_GEOMETRY: Setting = Setting::new("GpuGeometry", "GPU_GEOMETRY", true);
/// The cone lights added by the vertex shader (off: the game's light step on the CPU).
pub static LIGHT_IN_SHADER: Setting = Setting::new("GpuLight", "GPU_LIGHT", true);

/// draw_mesh: eax the mesh, edx the camera, ebx the sector whose lights shine on it.
pub const DRAW_MESH: Us = Us(0x4267f0);

/// The view's frustum test (stdcall: dx, dy, dz from the camera, the radius; ax != 0: seen).
const FRUSTUM: Us = Us(0x457c98);
/// The object-to-camera matrix: eax the rotation, edx the place, ebx the camera, ecx out
/// (0x30 bytes: the translation, then the rows for x, y and depth); the translation also into
/// `TRANSLATION`.
const MATRIX: Us = Us(0x457b74);
const TRANSLATION: Us = Us(0x54634c);
/// The light step: eax the mesh, edx the camera, ebx the light sector; into `LIGHT`.
const LIGHT_STEP: Us = Us(0x4267a4);
/// The environment map's texture places of a triangle or a quad (eax the mesh, edx it).
const ENV_TRIANGLE: Us = Us(0x4af5ac);
const ENV_QUAD: Us = Us(0x4af2d4);
/// grTexSource for the game's texture number (eax).
const TEXTURE: Us = Us(0x4a07b0);

/// The camera-space places (16.16) of the mesh's vertices and their light.
const XS: Us = Us(0x5463d0);
const YS: Us = Us(0x550010);
const ZS: Us = Us(0x559c50);
const LIGHT: Us = Us(0x656a30);

/// The pass's mode (picks the fill function), the two-pass trilinear filter, culling off.
const MODE: Us = Us(0x699e68);
const TRILINEAR: Us = Us(0x699e62);
const NO_CULL: Us = Us(0x72d638);
const NEAR: Us = Us(0x546358);
pub const VIEW_DEPTH: Us = Us(0x669b74);
/// The fill's flags: an environment-mapped polygon, the last state's flags (-1 unknown).
const ENV_POLYGON: Us = Us(0x6475b0);
const FILL_STATE: Us = Us(0x5ace1c);
/// The fill's floats: the light bands' scale, and 1/128 (texture places are bytes << 7).
const BAND_SCALE: Us = Us(0x4ea7fd);
const PLACE_SCALE: Us = Us(0x4ea801);

/// Glide's functions, through the game's import thunks.
const GR_COLOR_COMBINE: Us = Us(0x4e2264);
const GR_CHROMAKEY_MODE: Us = Us(0x4e225e);
const GR_CONSTANT_COLOR: Us = Us(0x4e224c);
const GU_COLOR_COMBINE_FUNCTION: Us = Us(0x4e2246);

/// The projection's constants (as `subpixel.rs` reads them).
const CENTRE: Us = Us(0x546380);
const SCREEN_X: Us = Us(0x4ee4e8);
const SCREEN_Y: Us = Us(0x4ee4ec);
const VIEW_OFFSET: Us = Us(0x656204);
const ROUND: f64 = 1.5 * (1u128 << 68) as f64;

/// The fill's flags: textured, lit (Gouraud), a flat colour, the chroma key; a back face drawn
/// (double-sided).
const TEXTURED: u32 = 0x40;
const LIT: u32 = 0x20;
const FLAT: u32 = 0x10;
const CHROMA: u32 = 0x01;
const BACK: u32 = 0x08;
/// Flags byte B: environment-mapped, double-sided.
const ENV: u8 = 0x20;
const DOUBLE_SIDED: u8 = 0x04;

fn rd_i32(a: u32) -> i32 {
    mem().rd32(a) as i32
}

fn rd_f32(a: u32) -> f32 {
    f32::from_bits(mem().rd32(a))
}

fn rd_i16(a: u32) -> i32 {
    mem().rd16(a) as i16 as i32
}

/// Guest scratch for the matrix.
fn scratch() -> u32 {
    static AT: OnceLock<u32> = OnceLock::new();
    *AT.get_or_init(|| alloc(0x40))
}

/// The modes whose fill function is 0x486ca4 (the jump table 0x4889e8), and the shadows'.
fn handled(mode: u8) -> bool {
    matches!(mode, 0 | 3 | 4 | 10 | SHADOW_MODE)
}

/// The shadows' pass (0x427078, blended ZERO, SRC_ALPHA): its fill 0x487824 sets no state and
/// gives every vertex alpha 127 (darkened by half), no light, no texture.
const SHADOW_MODE: u8 = 2;
const SHADOW_ALPHA: f32 = 127.0;

pub fn draw_mesh(c: &mut Cpu) {
    let m = mem();
    let mode = m.rd8(MODE.at());
    if !GPU_GEOMETRY.get() || !handled(mode) || m.rd8(TRILINEAR.at()) != 0 {
        call_original(c, DRAW_MESH.at());
        return;
    }
    let regs = c.r;
    let way = Way {
        frustum: None,
        light: Some((LIGHT_STEP, regs[EDX], regs[EBX])),
        light_values: LIGHT.at(),
        triangles: true,
    };
    draw(c, regs[EAX], regs[EDX], mode, way);
    // the registers as they were, the return address popped (the game's `ret`)
    c.r = regs;
    c.r[ESP] += 4;
}

/// The mesh's placement against the camera, for the back-face test: the camera's place in the
/// mesh's own space (units).
fn camera_in_mesh(mesh: u32, camera: u32) -> [f64; 3] {
    let d: [f64; 3] =
        std::array::from_fn(|i| (rd_i32(camera + 4 * i as u32) - rd_i32(mesh + 0x98 + 4 * i as u32)) as f64);
    std::array::from_fn(|j| {
        (0..3)
            .map(|i| rd_i32(mesh + 0x40 + 12 * i as u32 + 4 * j as u32) as f64 / 65536.0 * d[i])
            .sum::<f64>()
            / 65536.0
    })
}

/// The projection of the view drawn now.
fn projection() -> Projection {
    let m = mem();
    let rd_f64 = |a: u32| f64::from_bits(m.rd32(a) as u64 | (m.rd32(a + 4) as u64) << 32);
    let table = |t: Us, k: u32| f32::from_bits(m.rd32(m.rd32(t.at()) + 4 * k));
    // the step from a pixel inside every screen: the tables stop at the screen's last pixel
    // (at 640x480 y's holds 479 from 480 on, and a step taken at 512 squeezed the picture
    // by 6 % towards the top: the shadows, still drawn by the game, sank under the ground)
    const K: u32 = 256;
    let axis = |t: Us, o: u32| {
        let (a, b) = (table(t, 0), table(t, K));
        (rd_i32(VIEW_OFFSET.at() + o) as f32 + a, (b - a) / K as f32)
    };
    let (ox, sx) = axis(SCREEN_X, 0);
    let (oy, sy) = axis(SCREEN_Y, 4);
    Projection {
        centre: [
            ((rd_f64(CENTRE.at()) - ROUND) / 65536.0) as f32,
            ((rd_f64(CENTRE.at() + 8) - ROUND) / 65536.0) as f32,
        ],
        focal: [
            (crate::subpixel::focal_x() / 65536.0) as f32,
            (crate::subpixel::focal_y() / 65536.0) as f32,
        ],
        origin: [ox, oy],
        step: [sx, sy],
        near: rd_i32(NEAR.at()) as f32 / 65536.0,
    }
}

/// The fill's colour of a light value (0x486ca4): darkening bands (black, alpha the light),
/// brightening bands (grey, alpha 255), the coloured bands of baked light.
fn band(light: i32, scale: f32) -> [f32; 4] {
    let l = light & 0x7f80;
    let dark = ((l >> 4) & 0xff) as f32;
    let grey = ((l >> 5) & 0x7f) as f32;
    let ramp = |start: i32| (l - start) as f32 * scale;
    match l {
        _ if l < 0x1000 => [0.0, 0.0, 0.0, dark],
        _ if l < 0x2000 => [grey, grey, grey, 255.0],
        _ if l < 0x3000 => [0.0, 0.0, 0.0, dark],
        _ if l < 0x4000 => [grey, grey, grey, 255.0],
        _ if l < 0x5000 => [0.0, 0.0, 0.0, dark],
        _ if l < 0x6000 => [grey, grey, grey, 255.0],
        _ if l < 0x7480 => [0.0, 0.0, ramp(0x7100), 255.0],
        _ if l < 0x7800 => {
            let v = ramp(0x7480);
            [v, v, 0.0, 255.0]
        }
        _ if l < 0x7b80 => [ramp(0x7800), 0.0, 0.0, 255.0],
        _ if l < 0x7f00 => [0.0, ramp(0x7b80), 0.0, 255.0],
        _ => [dark, dark, dark, 255.0],
    }
}

/// One mesh's drawing.
struct Draw {
    mesh: u32,
    /// the light value of each vertex (i32)
    light_values: u32,
    /// the cones lighting it on the GPU (then the light values are without them)
    lights: Option<Lights>,
    /// a shadow (`SHADOW_MODE`)
    shadow: bool,
    projection: Projection,
    camera: [f64; 3],
    near: i32,
    view_depth: i32,
    band_scale: f32,
    place_scale: f32,
    /// triangles waiting for Glide, all with the state set now
    tris: Vec<Vertex3>,
    /// the game's texture number chosen last in this mesh
    texture: Option<u32>,
}

/// A polygon of the mesh: its vertices (3 or 4), the record's fields.
struct Polygon {
    at: u32,
    idx: [usize; 4],
    n: usize,
    /// the normal(s) for the back-face test: the whole polygon's, or (split) each half's
    normal: u32,
    halves: Option<[u32; 2]>,
    uv: u32,
    colour: u32,
    flags: u32,
    b: u8,
    quad: bool,
}

impl Draw {
    fn flush(&mut self) {
        if !self.tris.is_empty() {
            match &self.lights {
                Some(l) => glide::draw_3d_lit(&self.projection, l, &self.tris),
                None => glide::draw_3d(&self.projection, &self.tris),
            }
            self.tris.clear();
        }
    }

    fn glide(&mut self, c: &mut Cpu, thunk: Us, args: &[u32]) {
        self.flush();
        guest_call(c, thunk.at(), args);
    }

    /// Whether the face is turned away: its normal (16.16) against the way from the camera
    /// to its first vertex, in the mesh's space.
    fn turned_away(&self, normal: u32, first: usize) -> bool {
        let verts = mem().rd32(self.mesh + 0xc);
        let p: [f64; 3] = std::array::from_fn(|k| {
            rd_i32(verts + 12 * first as u32 + 4 * k as u32) as f64 / 65536.0 - self.camera[k]
        });
        let n: [f64; 3] = std::array::from_fn(|k| rd_i32(normal + 4 * k as u32) as f64);
        n[0] * p[0] + n[1] * p[1] + n[2] * p[2] > 0.0
    }

    /// The game's tests of a polygon (or a split half: `idx`): false when it is not drawn.
    fn seen(&self, idx: &[usize]) -> bool {
        let z = |i: usize| rd_i32(ZS.at() + 4 * i as u32);
        idx.iter().any(|&i| z(i) <= self.view_depth) && idx.iter().any(|&i| z(i) > self.near)
    }

    fn polygon(&mut self, c: &mut Cpu, p: &Polygon) {
        let idx = &p.idx[..p.n];
        if !self.seen(idx) {
            return;
        }
        // the faces drawn (vertices, count, turned away), each half on its own when split
        let i = p.idx;
        let halves = [
            ([i[0], i[1], i[2], 0], 3, p.halves.map_or(0, |h| h[0])),
            ([i[0], i[2], i[3], 0], 3, p.halves.map_or(0, |h| h[1])),
        ];
        let whole = [(p.idx, p.n, p.normal)];
        let candidates: &[([usize; 4], usize, u32)] = if p.halves.is_some() { &halves } else { &whole };
        let mut faces = [([0; 4], 0, false); 2];
        let mut n = 0;
        for &(f, count, normal) in candidates {
            let away = self.turned_away(normal, f[0]);
            if !away || p.b & DOUBLE_SIDED != 0 {
                faces[n] = (f, count, away);
                n += 1;
            }
        }
        self.faces(c, p, &faces[..n]);
    }

    /// The polygon's faces (fans of its vertices), Glide's state set for it first.
    fn faces(&mut self, c: &mut Cpu, p: &Polygon, faces: &[([usize; 4], usize, bool)]) {
        let m = mem();
        let Some(&(_, _, first_away)) = faces.first() else {
            return;
        };
        if self.shadow {
            for &(face, n, _) in faces {
                for k in 1..n - 1 {
                    for i in [face[0], face[k], face[k + 1]] {
                        let at = |a: Us| rd_i32(a.at() + 4 * i as u32) as f32 / 65536.0;
                        self.tris.push(Vertex3 {
                            pos: [at(XS), at(YS), at(ZS)],
                            rgba: [0.0, 0.0, 0.0, SHADOW_ALPHA],
                            ..Vertex3::default()
                        });
                    }
                }
            }
            return;
        }
        let env = p.b & ENV != 0;
        if env {
            self.flush();
            call_regs(
                c,
                if p.quad { ENV_QUAD } else { ENV_TRIANGLE }.at(),
                [self.mesh, p.at, 0x100, 0],
            );
            self.texture = None;
        }
        m.wr8(ENV_POLYGON.at(), env as u8);
        let flags = p.flags | if first_away { BACK } else { 0 };
        let textured = flags & TEXTURED != 0;
        let texture = if textured || env { rd_i16(p.uv) as u32 } else { 0 };
        let ecx = if textured || env { texture } else { p.colour };
        // the texture chosen again only when it changes: each choice ended the batch (one
        // draw a polygon)
        if textured && self.texture != Some(texture) {
            self.flush();
            call_regs(c, TEXTURE.at(), [texture, 0, 0, ecx]);
            self.texture = Some(texture);
        }
        let cache = m.rd32(FILL_STATE.at());
        if flags != cache {
            if flags & (TEXTURED | LIT) == TEXTURED | LIT || env {
                self.glide(c, GR_COLOR_COMBINE, &[4, 3, 0, 1, 0]);
            } else if textured {
                self.glide(c, GU_COLOR_COMBINE_FUNCTION, &[4]);
            } else if flags & LIT != 0 {
                self.glide(c, GR_CONSTANT_COLOR, &[ecx]);
                self.glide(c, GR_COLOR_COMBINE, &[4, 3, 0, 2, 0]);
            } else if flags & FLAT != 0 {
                self.glide(c, GR_CONSTANT_COLOR, &[ecx]);
                self.glide(c, GU_COLOR_COMBINE_FUNCTION, &[1]);
            }
            if flags & CHROMA != 0 {
                self.glide(c, GR_CHROMAKEY_MODE, &[1]);
            } else if cache & CHROMA != 0 {
                self.glide(c, GR_CHROMAKEY_MODE, &[0]);
            }
            m.wr32(FILL_STATE.at(), if env { u32::MAX } else { flags });
        }
        let lit = flags & LIT != 0;
        let mapped = textured || env;
        let shader_lit = lit && self.lights.is_some();
        let vertex = |k: usize, i: usize| -> Vertex3 {
            let at = |a: Us| rd_i32(a.at() + 4 * i as u32) as f32 / 65536.0;
            let value = || rd_i32(self.light_values + 4 * i as u32);
            let rgba = if shader_lit {
                [value() as f32, 0.0, 0.0, 0.0]
            } else if lit {
                band(value(), self.band_scale)
            } else {
                [255.0; 4]
            };
            let st = if mapped {
                let (s, t) = (m.rd8(p.uv + 2 + 2 * k as u32), m.rd8(p.uv + 3 + 2 * k as u32));
                // s gets half a texel (0x40 in bytes << 7), t does not (0x486ca4, texel.rs)
                [
                    ((s as u32) << 7 | 0x40) as f32 * self.place_scale,
                    ((t as u32) << 7) as f32 * self.place_scale,
                ]
            } else {
                [0.0; 2]
            };
            Vertex3 {
                pos: [at(XS), at(YS), at(ZS)],
                rgba,
                st,
                lit: shader_lit,
            }
        };
        for &(face, n, _) in faces {
            let face = &face[..n];
            // the polygon's corner numbers of the face's vertices (for the texture places)
            let corner = |i: usize| p.idx[..p.n].iter().position(|&j| j == i).unwrap_or(0);
            for k in 1..face.len() - 1 {
                for i in [face[0], face[k], face[k + 1]] {
                    self.tris.push(vertex(corner(i), i));
                }
            }
        }
    }
}

/// One row of the transform (0x4db803): eax the translation's part, edx the row, esi the
/// vertices, edi out (16.16), ecx the count; leaves esi and edi past them, ecx 0.
pub const TRANSFORM_ROW: Us = Us(0x4db803);

pub fn transform_row_hook(c: &mut Cpu) {
    let n = c.r[ECX];
    if n != 0 {
        transform_row(c.r[EAX], c.r[EDX], c.r[ESI], c.r[EDI], n);
        c.r[ESI] = c.r[ESI].wrapping_add(12 * n);
        c.r[EDI] = c.r[EDI].wrapping_add(4 * n);
        c.r[ECX] = 0;
    }
    c.r[ESP] += 4;
}

/// 0x4db803's scratch dword (left at 0x10000) and its rounding constant (a double).
const ROW_SCRATCH: Us = Us(0x4f1a0c);
const ROW_ROUND: Us = Us(0x4f1a20);

/// 0x4db803, one row of the transform: for each of `count` vertices (3 x i32 at `verts`) the
/// row (3 x i32 at `row`) times it plus `t` << 16, rounded by the game's constant, a dword
/// each into `out`. The same operations in the same order in doubles (the game's x87 rounds
/// to 53 bits); its `fstp qword` per vertex leaves the last sum's high dword after the end.
fn transform_row(t: u32, row: u32, verts: u32, out: u32, count: u32) {
    let m = mem();
    let i = |a: u32| m.rd32(a) as i32 as f64;
    let round = f64::from_bits(m.rd32(ROW_ROUND.at()) as u64 | (m.rd32(ROW_ROUND.at() + 4) as u64) << 32);
    let base = t as i32 as f64 * 65536.0 + round;
    let (r0, r1, r2) = (i(row), i(row + 4), i(row + 8));
    let mut last = 0u64;
    for k in 0..count {
        let v = verts + 12 * k;
        let sum = ((i(v) * r0 + base) + i(v + 4) * r1) + i(v + 8) * r2;
        last = sum.to_bits();
        m.wr32(out + 4 * k, last as u32);
    }
    m.wr32(out + 4 * count, (last >> 32) as u32);
    m.wr32(ROW_SCRATCH.at(), 0x10000);
}

/// The light step's formula: 0 the value limited to 0..=0x3ffe; else halved, at most 0x1fff,
/// an offset by the mesh's kind added.
const LIGHT_FORMULA: Us = Us(0x669b7f);

/// The light step (0x4267a4, through 0x425e88) without its cones, which the vertex shader adds
/// (`glide::Lights`): the cone lists hidden from it (counts 0) while it runs. A mesh with baked
/// light (a byte a vertex at [mesh + 0xcc]) takes only the lights on every point; one lit by
/// its normals also its light data's own (`ebx` + 0x30) and its groups'. None, nothing done:
/// the step lights some other way (kinds 2 with their own light, 5) or a light is not a cone.
/// Done: the light in `bufs.lights`.
fn shader_light(c: &mut Cpu, mesh: u32, camera: u32, data: u32, bufs: &mut Bufs) -> bool {
    let m = mem();
    let kind = m.rd8(mesh + 6);
    // 0x425e88 reads the light data's group count whatever the mesh
    if data == 0 || kind == 5 || kind == 2 && m.rd32(mesh + 0xc0) != 0 && m.rd32(mesh + 0xbc) != 0
    {
        return false;
    }
    let global = crate::light::GLOBAL_LIGHTS.at();
    let baked = m.rd32(mesh + 0xcc) != 0;
    let (lists, hidden) = (&mut bufs.lists, &mut bufs.hidden);
    lists.clear();
    hidden.clear();
    lists.push(global);
    // what is hidden: (address of a count, its value)
    hidden.push((global + 4, m.rd32(global + 4)));
    if !baked {
        let (n, groups) = (m.rd32(data + 0x28), m.rd32(data + 0x2c));
        if n > 1024 || n > 0 && groups == 0 {
            return false;
        }
        lists.push(data + 0x30);
        for k in 0..n {
            let g = m.rd32(groups + 4 * k);
            if g == 0 {
                return false;
            }
            lists.push(g + 0x30);
        }
        hidden.push((data + 0x34, m.rd32(data + 0x34)));
        hidden.push((data + 0x28, n));
    }
    if !crate::light::shader_cones(lists, &mut bufs.lights.cones) {
        return false;
    }
    let halved = m.rd8(LIGHT_FORMULA.at()) != 0;
    let offset = match kind {
        2 if halved => 0x2000,
        4 if halved => 0x4000,
        _ => 0,
    };
    for &(at, _) in hidden.iter() {
        m.wr32(at, 0);
    }
    call_regs(c, LIGHT_STEP.at(), [mesh, camera, data, 0]);
    for &(at, v) in hidden.iter() {
        m.wr32(at, v);
    }
    bufs.lights.k = [
        crate::light::k_near() as f32,
        halved as u32 as f32,
        offset as f32,
        rd_f32(BAND_SCALE.at()) * rd_f32(PLACE_SCALE.at()),
    ];
    true
}

/// How a drawing function goes about a mesh (draw_mesh and its variants).
#[derive(Clone, Copy)]
struct Way {
    /// the frustum test: by the mesh's kind (draw_mesh), always, never
    frustum: Option<bool>,
    /// the light step (eax mesh, edx, ebx), its edx and ebx, or none
    light: Option<(Us, u32, u32)>,
    /// where the light values are
    light_values: u32,
    triangles: bool,
}

/// 0x4268f8, the cars' parts: as draw_mesh, the frustum always tested, the light by 0x42666c
/// (eax mesh, edx the light values, ebx the camera).
pub const DRAW_PART: Us = Us(0x4268f8);
const PART_LIGHT: Us = Us(0x42666c);
/// 0x4274d4: no frustum, no light step (ebx the light values, 0: `LIGHT`), only the quads.
pub const DRAW_QUADS: Us = Us(0x4274d4);

pub fn draw_part(c: &mut Cpu) {
    variant(c, DRAW_PART, |r| Way {
        frustum: Some(true),
        light: Some((PART_LIGHT, LIGHT.at(), r[EDX])),
        light_values: LIGHT.at(),
        triangles: true,
    });
}

pub fn draw_quads(c: &mut Cpu) {
    variant(c, DRAW_QUADS, |r| Way {
        frustum: Some(false),
        light: None,
        light_values: if r[EBX] != 0 { r[EBX] } else { LIGHT.at() },
        triangles: false,
    });
}

fn variant(c: &mut Cpu, at: Us, way: impl Fn(&[u32]) -> Way) {
    let m = mem();
    let mode = m.rd8(MODE.at());
    if !GPU_GEOMETRY.get() || !handled(mode) || m.rd8(TRILINEAR.at()) != 0 {
        call_original(c, at.at());
        return;
    }
    let regs = c.r;
    let way = way(&regs[..]);
    draw(c, regs[EAX], regs[EDX], mode, way);
    c.r = regs;
    c.r[ESP] += 4;
}

fn draw(c: &mut Cpu, mesh: u32, camera: u32, mode: u8, way: Way) {
    let m = mem();
    let kind = m.rd8(mesh + 6);
    let test = way
        .frustum
        .unwrap_or(kind != 1 && kind != 4 && m.rd32(NO_CULL.at()) == 0);
    if test {
        let d = |k: u32| rd_i32(mesh + 0x98 + 4 * k).wrapping_sub(rd_i32(camera + 4 * k)) as u32;
        let seen = guest_call(c, FRUSTUM.at(), &[d(0), d(1), d(2), m.rd32(mesh + 8)]);
        if seen & 0xffff == 0 {
            return;
        }
    }
    let matrix = scratch();
    call_regs(c, MATRIX.at(), [mesh + 0x40, mesh + 0x98, camera, matrix]);
    let count = rd_i16(mesh) as u32;
    if count > 0 {
        let verts = m.rd32(mesh + 0xc);
        for (k, out) in [(2u32, ZS), (0, XS), (1, YS)] {
            let (t, row) = (m.rd32(TRANSLATION.at() + 4 * k), matrix + 0xc + 0xc * k);
            transform_row(t, row, verts, out.at(), count);
        }
    }
    // the buffers kept from mesh to mesh (taken: a mesh drawn within this one gets new ones)
    let mut bufs = BUFS.take();
    let mut lights = None;
    let shadow = mode == SHADOW_MODE;
    if let Some((step, edx, ebx)) = way.light.filter(|_| !shadow) {
        if step == LIGHT_STEP && LIGHT_IN_SHADER.get() && shader_light(c, mesh, edx, ebx, &mut bufs) {
            lights = Some(std::mem::take(&mut bufs.lights));
        } else {
            call_regs(c, step.at(), [mesh, edx, ebx, 0]);
        }
    }
    let mut d = Draw {
        mesh,
        light_values: way.light_values,
        lights,
        shadow,
        projection: projection(),
        camera: camera_in_mesh(mesh, camera),
        near: rd_i32(NEAR.at()),
        view_depth: rd_i32(VIEW_DEPTH.at()),
        band_scale: rd_f32(BAND_SCALE.at()) * rd_f32(PLACE_SCALE.at()),
        place_scale: rd_f32(PLACE_SCALE.at()),
        tris: std::mem::take(&mut bufs.tris),
        texture: None,
    };
    let only_mode_8 = |b: u8| b != 0 && mode != 8;
    // the triangles (0x492838)
    let tris = m.rd32(mesh + 0x14);
    let tri_count = if way.triangles { rd_i16(mesh + 2).max(0) as u32 } else { 0 };
    for t in 0..tri_count {
        let at = tris + 0x28 * t;
        if m.rd8(at + 0x1c) & 1 == 0 || only_mode_8(m.rd8(at + 0x1f)) {
            continue;
        }
        let b = m.rd8(at + 0x1b);
        d.polygon(
            c,
            &Polygon {
                at,
                idx: [
                    rd_i16(at + 0x14) as usize,
                    rd_i16(at + 0x16) as usize,
                    rd_i16(at + 0x18) as usize,
                    0,
                ],
                n: 3,
                normal: at,
                halves: None,
                uv: m.rd32(at + 0xc),
                colour: m.rd32(at + 0x10),
                flags: (b & 3) as u32 | m.rd8(at + 0x1a) as u32,
                b,
                quad: false,
            },
        );
    }
    // the quads (0x493160 / 0x491e34): split in two when not flat (+0x36 bit 4)
    let quads = m.rd32(mesh + 0x18);
    for q in 0..rd_i16(mesh + 4).max(0) as u32 {
        let at = quads + 0x44 * q;
        let drawn = m.rd8(at + 0x36);
        if drawn & 1 == 0 || only_mode_8(m.rd8(at + 0x39)) {
            continue;
        }
        let b = m.rd8(at + 0x35);
        d.polygon(
            c,
            &Polygon {
                at,
                idx: std::array::from_fn(|k| rd_i16(at + 0x2c + 2 * k as u32) as usize),
                n: 4,
                normal: at,
                halves: (drawn & 0x10 != 0).then_some([at + 0xc, at + 0x18]),
                uv: m.rd32(at + 0x24),
                colour: m.rd32(at + 0x28),
                flags: (b & 3) as u32 | m.rd8(at + 0x34) as u32,
                b,
                quad: true,
            },
        );
    }
    d.flush();
    bufs.tris = d.tris;
    if let Some(l) = d.lights {
        bufs.lights = l;
    }
    BUFS.set(bufs);
}

/// Buffers kept from mesh to mesh (no allocation per mesh).
#[derive(Default)]
struct Bufs {
    tris: Vec<Vertex3>,
    lights: Lights,
    lists: Vec<u32>,
    hidden: Vec<(u32, u32)>,
}

thread_local! {
    static BUFS: std::cell::Cell<Bufs> = std::cell::Cell::new(Bufs::default());
}
