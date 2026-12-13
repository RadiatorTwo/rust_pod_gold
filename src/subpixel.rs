//! Polygons without the wobble. POD projects its vertices to whole pixels: 0x4db97c computes
//! x = cx - X * f / z as a double and keeps only the whole part (a store with 1.5 * 2^68 added,
//! the low dword is the pixel), and its 1/z comes from a table of 1024 mantissas. The game's
//! polygon code (clipping 0x499be4, the fill functions 0x486ca4..0x48a828, through 0x488a14)
//! works with these whole pixels and gives Glide x = offset + table[x]: every vertex jumps from
//! pixel to pixel as the camera moves, the polygons wobble (as on a PlayStation). The sky
//! (0x48d774, drawn by 0x49b088) does the same in 16.16 fixed point.
//!
//! The setting `SubpixelGeometry` (F10, Advanced, on by default) gives Glide the exact places:
//!
//! - After the game's projection the exact place of each vertex is noted (f / z exact, the
//!   fraction kept). A vertex Glide gets at one of these whole pixels with the same z (its oow
//!   is 65536 / z) is drawn at the exact place. The game draws an object's polygons right after
//!   projecting it, so only the last projection's places are kept.
//! - The clipping (at the view's edges) makes new vertices on the edges, interpolated between
//!   whole pixels. Each lies on an edge of the polygon it got: it is put where the exact edge
//!   crosses the view's edge. The game draws each polygon right after clipping it.
//! - The sky: 0x49b088 draws one polygon of it; its points (3D, in 0x48d774's frame) and the
//!   view's axes are still there, so their exact places are computed again, and the vertices
//!   the sky's own clipping (by depth) made are interpolated between them as the game does.

use recomp::rt::{Cpu, EAX, EBP, EBX, ECX, EDI, EDX, ESI, ESP, call_original};
use recomp::ver::Us;
use std::sync::Mutex;
use win32::platform::mem;
use win32::platform::setting::Setting;

/// The projection: eax X, ebx Y, esi z (arrays of i32), edi and edx the screen's x and y (out),
/// ecx the count.
pub const PROJECT: Us = Us(0x4db97c);
/// The clipping to the view: eax the vertices (records of 0x2c, in place), edx their count;
/// gives the new count.
pub const CLIP: Us = Us(0x499be4);
/// The clipping at the near plane (the track's polygons with a corner nearer than it): eax
/// the count, edx the vertices (records of 0x2c: X, Y in the camera's space at +0, +4, the
/// texture's s, t at +8, +0xc, the light at +0x1c, z at +0x20, whole pixels x, y at +0x24,
/// +0x28), ecx the near plane's z, ebx where the clipped polygon goes (its count to
/// `NEAR_COUNT`). A new vertex: X, Y, z, s, t and the light interpolated in 16.16, its place
/// cx - X * f / near projected to whole pixels ([0x5463c0], [0x5463c8]: f / near).
pub const NEAR_CLIP: Us = Us(0x491a40);
const NEAR_COUNT: Us = Us(0x577124);
const NEAR_SCALE: Us = Us(0x5463c0);
/// One polygon of the sky: eax the count, ebx the vertices (records of 0x2c).
pub const SKY_DRAW: Us = Us(0x49b088);
/// Where 0x48d774 calls `SKY_DRAW` (its return address).
const SKY_CALL_RETURN: Us = Us(0x48e3b7);
/// Scales a vector (esi) by eax in place. 0x48d774 calls it right after projecting each point
/// of a sky polygon (ebp: the point's record's offset), with the point still as projected (in
/// both of its ways: the second one changes the points afterwards).
pub const SCALE_VECTOR: Us = Us(0x4daa46);
const SKY_PROJECTED_RETURNS: [Us; 2] = [Us(0x48e00c), Us(0x48e58f)];
/// A vector's length (eax: the vector); 0x48d774 calls it for each sky point (ebp: its
/// record's offset) and keeps the length >> 15 as the record's depth (+0x20).
pub const VECTOR_LENGTH: Us = Us(0x4da7ed);
const SKY_DEPTH_RETURN: Us = Us(0x48e08f);

/// The view's centre (x, y) as doubles: 1.5 * 2^68 + centre * 65536.
const CENTRE: Us = Us(0x546380);
/// Vertices nearer than this are not projected.
const NEAR: Us = Us(0x546358);
/// The game's f / z for x and y: per 10-bit mantissa of z.
const RECIP_X: Us = Us(0x57bf5c);
const RECIP_Y: Us = Us(0x57cf5c);
/// Pointers to the f32 tables Glide's x and y are taken from (per whole pixel).
const SCREEN_X: Us = Us(0x4ee4e8);
const SCREEN_Y: Us = Us(0x4ee4ec);
/// The view's place on the screen (x, y; i32), added to the tables' values.
const VIEW_OFFSET: Us = Us(0x656204);
/// The view's edges (whole pixels): left, right, top, bottom.
const VIEW_EDGES: Us = Us(0x6561f4);

/// The sky's vertices before its clipping: records of 0x2c (x, y at +0, depth at +0x20).
const SKY_PROJECTED: Us = Us(0x647680);
/// In 0x48d774's frame (its esp): the polygon's point count, the view's depth axis (a
/// pointer), its x and y axes, the focal lengths and the centre.
const SKY_COUNT: u32 = 0xc74;
const SKY_DEPTH_AXIS: u32 = 0xc4c;
const SKY_X_AXIS: u32 = 0xbd8;
const SKY_Y_AXIS: u32 = 0xbe4;
const SKY_FX: u32 = 0xc38;
const SKY_CX: u32 = 0xc3c;
const SKY_FY: u32 = 0xc40;
const SKY_CY: u32 = 0xc44;

/// A vertex record of the polygon code.
const RECORD: u32 = 0x2c;

/// 1.5 * 2^68: added before the store, its low dword is then the value / 65536, rounded.
const ROUND: f64 = 1.5 * (1u128 << 68) as f64;

/// Vertices at their exact place (off: the original's whole pixels).
pub static SUBPIXEL: Setting = Setting::new("SubpixelGeometry", "SUBPIXEL", true);

/// A vertex with its exact place: Glide's x and y as the game gives them (the bits, for
/// searching), its z (None: any) and how far the exact place is from them.
#[derive(Clone, Copy)]
struct Fine {
    key: u64,
    z: Option<i32>,
    dx: f32,
    dy: f32,
}

/// What `vertex` looks up, under one lock (it runs for every vertex drawn, ~2.6 million a
/// second: three locks were ~6% of the game thread).
struct Verts {
    /// The last projection's vertices, by key.
    projected: Vec<Fine>,
    /// The same by whole pixel, also those beyond Glide's tables (outside the view: a large
    /// polygon's corners there, where the clipping takes its edges from).
    by_pixel: Vec<SkyPoint>,
    /// The vertices the near plane's clipping made for the polygon drawn now: whole pixels, z
    /// as in the record, exact place (often beyond the view, where Glide's tables do not reach).
    near_clipped: Vec<SkyPoint>,
    /// The same with their keys (Glide's x, y; z), as ertex looks them up (those beyond the
    /// tables left out).
    near_keys: Vec<Fine>,
    /// The vertices of the polygon drawn now that the clipping made (or the sky's), with their
    /// oow as the clipping interpolated it (NaN: not known). Two of them can lie on the same
    /// whole pixel (a thin polygon at the view's edge); the oow tells them apart.
    polygon: Vec<(Fine, f32)>,
}

static VERTS: Mutex<Verts> = Mutex::new(Verts {
    projected: Vec::new(),
    by_pixel: Vec::new(),
    near_clipped: Vec::new(),
    near_keys: Vec::new(),
    polygon: Vec::new(),
});
/// A point of the sky polygon: its record's whole pixels and depth, and its exact place.
#[derive(Clone, Copy, Default)]
struct SkyPoint {
    at: (i32, i32),
    z: i32,
    exact: (f64, f64),
}

/// The sky polygon's points, by record (0x48d774 clips them afterwards, over their records).
static SKY: Mutex<Vec<SkyPoint>> = Mutex::new(Vec::new());
/// The vertices the sky's depth clipping made so far for this polygon: it cuts it in bands of
/// depth one after another (0x48e1db..), each band's far part is cut again, so a vertex of a
/// later band lies between one of these and a point.
static SKY_CLIPPED: Mutex<Vec<SkyPoint>> = Mutex::new(Vec::new());

fn key(x: f32, y: f32) -> u64 {
    (x.to_bits() as u64) << 32 | y.to_bits() as u64
}

fn rd_i32(a: u32) -> i32 {
    mem().rd32(a) as i32
}

fn rd_f64(a: u32) -> f64 {
    let m = mem();
    f64::from_bits(m.rd32(a) as u64 | (m.rd32(a + 4) as u64) << 32)
}

fn rd_f32(a: u32) -> f32 {
    f32::from_bits(mem().rd32(a))
}

/// Glide's x and y for a whole pixel (None: beyond the tables).
fn screen(px: i32, py: i32) -> Option<(f32, f32)> {
    if !(0..1024).contains(&px) || !(0..1024).contains(&py) {
        return None;
    }
    let m = mem();
    Some((
        rd_i32(VIEW_OFFSET.at()) as f32 + rd_f32(m.rd32(SCREEN_X.at()) + 4 * px as u32),
        rd_i32(VIEW_OFFSET.at() + 4) as f32 + rd_f32(m.rd32(SCREEN_Y.at()) + 4 * py as u32),
    ))
}

/// A vertex at whole pixel (px, py) is at (x, y).
fn fine(px: i32, py: i32, z: Option<i32>, (x, y): (f64, f64)) -> Option<Fine> {
    let (gx, gy) = screen(px, py)?;
    Some(Fine {
        key: key(gx, gy),
        z,
        dx: (x - px as f64) as f32,
        dy: (y - py as f64) as f32,
    })
}

/// The game's f / z (* 65536) from its table: the exponent of z negated, the mantissa looked up.
fn table_recip(table: u32, z: i32) -> f64 {
    let b = (z as f32).to_bits();
    let e = (b & 0x7f80_0000).wrapping_neg();
    let m = mem().rd32(table + ((b & 0x7f_ffff) >> 13) * 4);
    f32::from_bits(e.wrapping_add(m)) as f64
}

/// f (* 65536) for x and y.
pub fn focal_x() -> f64 {
    focal(RECIP_X.at())
}

pub fn focal_y() -> f64 {
    focal(RECIP_Y.at())
}

/// f (* 65536) of a table: z in the middle of the first mantissa's range.
fn focal(table: u32) -> f64 {
    let z = (1 << 20) + (1 << 9);
    table_recip(table, z) * z as f64
}

pub fn project(c: &mut Cpu) {
    let (xs, ys, zs, out_x, out_y, n) =
        (c.r[EAX], c.r[EBX], c.r[ESI], c.r[EDI], c.r[EDX], c.r[ECX]);
    call_original(c, PROJECT.at());
    let mut v = VERTS.lock().unwrap();
    v.polygon.clear();
    v.near_clipped.clear();
    v.near_keys.clear();
    let v = &mut *v;
    let (last, by_pixel) = (&mut v.projected, &mut v.by_pixel);
    last.clear();
    by_pixel.clear();
    if !SUBPIXEL.get() {
        return;
    }
    let (cx, cy) = (rd_f64(CENTRE.at()) - ROUND, rd_f64(CENTRE.at() + 8) - ROUND);
    let (fx, fy) = (focal(RECIP_X.at()), focal(RECIP_Y.at()));
    let near = rd_i32(NEAR.at());
    for i in 0..n {
        let z = rd_i32(zs + 4 * i);
        if z < near || z <= 0 {
            continue;
        }
        let x = (cx - rd_i32(xs + 4 * i) as f64 * fx / z as f64) / 65536.0;
        let y = (cy - rd_i32(ys + 4 * i) as f64 * fy / z as f64) / 65536.0;
        let (px, py) = (rd_i32(out_x + 4 * i), rd_i32(out_y + 4 * i));
        last.extend(fine(px, py, Some(z), (x, y)));
        by_pixel.push(SkyPoint {
            at: (px, py),
            z,
            exact: (x, y),
        });
    }
    last.sort_unstable_by_key(|p| p.key);
    by_pixel.sort_unstable_by_key(|p| p.at);
}

/// The near plane's clipping: the exact places of the vertices it makes. They lie on the near
/// plane, nearest the camera: a whole camera unit there is several pixels, and the polygon's
/// texture near the car slid by that as it moved.
pub fn near_clip(c: &mut Cpu) {
    let (n, records, near) = (c.r[EAX], c.r[EDX], c.r[ECX] as i32);
    let scale = (rd_f64(NEAR_SCALE.at()), rd_f64(NEAR_SCALE.at() + 8));
    let corners: Vec<(f64, f64, i32)> = (0..n.min(64))
        .map(|i| {
            let r = records + i * RECORD;
            (rd_i32(r) as f64, rd_i32(r + 4) as f64, rd_i32(r + 0x20))
        })
        .collect();
    let out = c.r[EBX];
    call_original(c, NEAR_CLIP.at());
    let mut v = VERTS.lock().unwrap();
    let v = &mut *v;
    v.near_keys.clear();
    let clipped = &mut v.near_clipped;
    clipped.clear();
    if !SUBPIXEL.get() || corners.is_empty() {
        return;
    }
    let (cx, cy) = (rd_f64(CENTRE.at()) - ROUND, rd_f64(CENTRE.at() + 8) - ROUND);
    let count = rd_i32(NEAR_COUNT.at()).max(0) as u32;
    // the output in the game's order: for each corner after the one before it, the crossing
    // if one of the two is in front and the other not, then the corner if it is in front
    let mut k = 0;
    let mut add = |a: (f64, f64, i32), b: (f64, f64, i32), k: u32| {
        if k >= count {
            return;
        }
        let t = (near - a.2) as f64 / (b.2 - a.2) as f64;
        let (x, y) = (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t);
        let r = out + k * RECORD;
        // exactly on the near plane: the game's z, interpolated in 16.16 over a long edge, is
        // off by up to a few per cent there (its oow with it), its X and Y by several pixels
        mem().wr32(r + 0x20, near as u32);
        clipped.push(SkyPoint {
            at: (rd_i32(r + 0x24), rd_i32(r + 0x28)),
            z: near,
            exact: ((cx - x * scale.0) / 65536.0, (cy - y * scale.1) / 65536.0),
        });
    };
    for i in 0..corners.len() {
        let cur = corners[i];
        let prev = corners[(i + corners.len() - 1) % corners.len()];
        match (cur.2 >= near, prev.2 >= near) {
            (true, false) => {
                add(prev, cur, k);
                k += 2;
            }
            (false, true) => {
                add(cur, prev, k);
                k += 1;
            }
            (true, true) => k += 1,
            (false, false) => {}
        }
    }
    let keys = clipped
        .iter()
        .filter_map(|p| fine(p.at.0, p.at.1, Some(p.z), p.exact))
        .collect();
    v.near_keys = keys;
}

/// The exact place of a vertex the near plane's clipping made, by its whole pixels and z.
fn near_clipped(clipped: &[SkyPoint], at: (i32, i32), z: i32) -> Option<(f64, f64)> {
    clipped
        .iter()
        .find(|p| p.at == at && p.z == z)
        .map(|p| p.exact)
}

/// The last projection's vertices at Glide's (x, y), the one with z first.
fn projected_at(last: &[Fine], k: u64, z: f64) -> impl Iterator<Item = (f64, &Fine)> {
    let first = last.partition_point(|p| p.key < k);
    last[first..]
        .iter()
        .take_while(move |p| p.key == k)
        .map(move |p| (p.z.map_or(f64::MAX, |pz| (pz as f64 - z).abs()), p))
}

/// The exact place of a vertex record (whole pixels x, y at +0, z at +0x20 before the
/// clipping): from the last projection (also beyond the view, where Glide's tables do not
/// reach: a third of the corners there; their edges' crossings with the view's edge were cut
/// from whole pixels, and buildings at the picture's edge snapped as the camera moved), else
/// its whole pixels.
fn exact_record(v: &Verts, r: u32) -> (f64, f64) {
    let last = &v.by_pixel;
    let (px, py) = (rd_i32(r), rd_i32(r + 4));
    if let Some(exact) = near_clipped(&v.near_clipped, (px, py), rd_i32(r + 0x20)) {
        return exact;
    }
    let z = rd_i32(r + 0x20) as i64;
    let first = last.partition_point(|p| p.at < (px, py));
    last[first..]
        .iter()
        .take_while(|p| p.at == (px, py))
        .min_by_key(|p| (p.z as i64 - z).abs())
        .map_or((px as f64, py as f64), |p| p.exact)
}

pub fn clip(c: &mut Cpu) {
    let (records, n) = (c.r[EAX], c.r[EDX]);
    if !SUBPIXEL.get() {
        call_original(c, CLIP.at());
        return;
    }
    let corners: Vec<(i32, i32)> = (0..n)
        .map(|i| {
            (
                rd_i32(records + i * RECORD),
                rd_i32(records + i * RECORD + 4),
            )
        })
        .collect();
    let exact: Vec<(f64, f64)> = {
        let v = VERTS.lock().unwrap();
        (0..n)
            .map(|i| exact_record(&v, records + i * RECORD))
            .collect()
    };
    let attributes: Vec<Attributes> = (0..n)
        .map(|i| Attributes::read(records + i * RECORD))
        .collect();
    let flags = c.r[EBX];
    call_original(c, CLIP.at());
    let count = c.r[EAX];
    let edges = view_edges();
    // the vertices the clipping made, by the view's edge they lie on
    let mut made: Vec<(Side, u32, f64)> = Vec::new();
    for i in 0..count.min(64) {
        let r = records + i * RECORD;
        let (px, py) = (rd_i32(r), rd_i32(r + 4));
        if corners.contains(&(px, py)) {
            continue;
        }
        if let Some((side, along)) = Side::of((px, py), edges) {
            made.push((side, r, along));
        }
    }
    let mut v = VERTS.lock().unwrap();
    let polygon = &mut v.polygon;
    polygon.clear();
    let mut sides: Vec<Side> = Vec::new();
    for m in &made {
        if !sides.contains(&m.0) {
            sides.push(m.0);
        }
    }
    for side in sides {
        let on: Vec<(u32, f64)> = made
            .iter()
            .filter(|m| m.0 == side)
            .map(|m| (m.1, m.2))
            .collect();
        let crossings = side.crossings(&corners, &exact);
        // As many as the polygon's edges crossing there (a few): each to one, the way where
        // the oow the game interpolated for them is nearest the edges' (in a thin polygon two
        // crossings lie within a pixel or two, even on the same whole pixel: the nearest
        // place took one twice, a crack along a track's edge, flickering). Else each the
        // nearest.
        let pairs: Vec<(u32, Crossing)> = if on.len() == crossings.len() && on.len() <= 4 {
            let cost = |v: &(u32, f64), c: &Crossing| {
                let theirs = rd_f32(v.0 + 0x10) as f64;
                let ours = attributes[c.from].lerp(&attributes[c.to], c.t).f[0] as f64;
                ((theirs - ours) / ours.abs().max(1e-9)).abs() + (c.whole - v.1).abs() * 1e-3
            };
            let best = permutations(on.len())
                .into_iter()
                .min_by(|a, b| {
                    let total = |p: &Vec<usize>| -> f64 {
                        p.iter()
                            .enumerate()
                            .map(|(k, &m)| cost(&on[k], &crossings[m]))
                            .sum()
                    };
                    total(a).total_cmp(&total(b))
                })
                .unwrap_or_default();
            best.iter()
                .enumerate()
                .map(|(k, &m)| (on[k].0, crossings[m]))
                .collect()
        } else {
            on.iter()
                .filter_map(|&(r, along)| {
                    crossings
                        .iter()
                        .filter(|c| (c.whole - along).abs() < 2.0)
                        .min_by(|a, b| (a.whole - along).abs().total_cmp(&(b.whole - along).abs()))
                        .map(|&c| (r, c))
                })
                .collect()
        };
        for (r, c) in pairs {
            let (px, py) = (rd_i32(r), rd_i32(r + 4));
            let at = attributes[c.from].lerp(&attributes[c.to], c.t);
            at.write(r, flags);
            polygon.extend(fine(px, py, None, side.place(c.exact)).map(|f| (f, at.f[0])));
        }
    }
}

/// Every order of 0..n.
fn permutations(n: usize) -> Vec<Vec<usize>> {
    if n == 0 {
        return vec![Vec::new()];
    }
    let mut out = Vec::new();
    for p in permutations(n - 1) {
        for k in 0..=p.len() {
            let mut q = p.clone();
            q.insert(k, n - 1);
            out.push(q);
        }
    }
    out
}

/// One of the view's edges: x (true) or y fixed at a whole pixel, and the range along it.
#[derive(Clone, Copy, PartialEq)]
struct Side {
    on_x: bool,
    fixed: f64,
    lo: f64,
    hi: f64,
}

/// Where an edge of the polygon (from corner `from` to `to`, `t` of the way) crosses a side of
/// the view: along it, at the corners' whole pixels and at their exact places.
#[derive(Clone, Copy)]
struct Crossing {
    whole: f64,
    exact: f64,
    from: usize,
    to: usize,
    t: f64,
}

impl Side {
    /// The side whole pixel `p` lies on, and how far along it (None: on none, or in a corner).
    fn of(p: (i32, i32), [l, r, t, b]: [i32; 4]) -> Option<(Side, f64)> {
        let on_x = p.0 == l || p.0 == r;
        let on_y = p.1 == t || p.1 == b;
        if on_x == on_y {
            return None;
        }
        Some(if on_x {
            let side = Side {
                on_x,
                fixed: p.0 as f64,
                lo: t as f64,
                hi: b as f64,
            };
            (side, p.1 as f64)
        } else {
            let side = Side {
                on_x,
                fixed: p.1 as f64,
                lo: l as f64,
                hi: r as f64,
            };
            (side, p.0 as f64)
        })
    }

    /// (fixed, along) of a point.
    fn split(&self, q: (f64, f64)) -> (f64, f64) {
        if self.on_x { q } else { (q.1, q.0) }
    }

    /// A place along the side as a point.
    fn place(&self, along: f64) -> (f64, f64) {
        if self.on_x {
            (self.fixed, along)
        } else {
            (along, self.fixed)
        }
    }

    /// Where the edge from a to b crosses the side, and how far from a (None: it does not).
    fn cross(&self, a: (f64, f64), b: (f64, f64)) -> Option<(f64, f64)> {
        let (a, b) = (self.split(a), self.split(b));
        if (a.0 - self.fixed) * (b.0 - self.fixed) > 0.0 || a.0 == b.0 {
            return None;
        }
        let t = (self.fixed - a.0) / (b.0 - a.0);
        Some((a.1 + t * (b.1 - a.1), t))
    }

    /// The polygon's edges that cross the side, in order along it.
    fn crossings(&self, corners: &[(i32, i32)], exact: &[(f64, f64)]) -> Vec<Crossing> {
        let whole = |q: (i32, i32)| (q.0 as f64, q.1 as f64);
        let n = exact.len().min(corners.len());
        let mut out: Vec<Crossing> = (0..n)
            .filter_map(|from| {
                let to = (from + 1) % n;
                let (w, _) = self.cross(whole(corners[from]), whole(corners[to]))?;
                let (o, t) = self.cross(exact[from], exact[to])?;
                Some(Crossing {
                    whole: w,
                    exact: o.clamp(self.lo, self.hi),
                    from,
                    to,
                    t,
                })
            })
            .collect();
        out.sort_by(|a, b| a.exact.total_cmp(&b.exact));
        out
    }
}

/// What the clipping interpolates for a new vertex (linearly on the screen, between the two
/// ends of the edge it lies on): +0x10, and with flag 0x40 +0x14 and +0x18 (f32: the texture's
/// coordinates and depth over w), with flag 0x20 +0x1c (16.16: the light).
#[derive(Clone, Copy)]
struct Attributes {
    f: [f32; 3],
    light: i32,
}

impl Attributes {
    fn read(r: u32) -> Attributes {
        Attributes {
            f: std::array::from_fn(|k| rd_f32(r + 0x10 + 4 * k as u32)),
            light: rd_i32(r + 0x1c),
        }
    }

    fn lerp(&self, b: &Attributes, t: f64) -> Attributes {
        Attributes {
            f: std::array::from_fn(|k| {
                (self.f[k] as f64 + (b.f[k] as f64 - self.f[k] as f64) * t) as f32
            }),
            light: (self.light as f64 + (b.light as f64 - self.light as f64) * t).round() as i32,
        }
    }

    /// Into a vertex record, the parts the clipping wrote by `flags` (its ebx).
    fn write(&self, r: u32, flags: u32) {
        let m = mem();
        m.wr32(r + 0x10, self.f[0].to_bits());
        if flags & 0x40 != 0 {
            m.wr32(r + 0x14, self.f[1].to_bits());
            m.wr32(r + 0x18, self.f[2].to_bits());
        }
        if flags & 0x20 != 0 {
            m.wr32(r + 0x1c, self.light as u32);
        }
    }
}

/// A point of a sky polygon projected (`SCALE_VECTOR`): its exact place.
pub fn sky_point(c: &mut Cpu) {
    let back = mem().rd32(c.r[ESP]);
    if back == crate::sky::FRAME_SET_RETURN.at() {
        crate::sky::frame_set(c.r[ESP] + 4);
    }
    if SUBPIXEL.get() && !crate::sky::dome_on() && SKY_PROJECTED_RETURNS.iter().any(|r| r.at() == back) {
        let k = (c.r[EBP] / RECORD) as usize;
        if k == 0 {
            SKY_CLIPPED.lock().unwrap().clear();
        }
        if k < 16 {
            let mut sky = SKY.lock().unwrap();
            if sky.len() <= k {
                sky.resize(k + 1, SkyPoint::default());
            }
            let r = SKY_PROJECTED.at() + c.r[EBP];
            sky[k] = SkyPoint {
                at: (rd_i32(r), rd_i32(r + 4)),
                z: 0,
                exact: sky_place(c.r[ESP] + 4, c.r[ESI]),
            };
        }
    }
    call_original(c, SCALE_VECTOR.at());
}

/// A sky point's depth (`VECTOR_LENGTH`): noted with it.
pub fn sky_depth(c: &mut Cpu) {
    let back = mem().rd32(c.r[ESP]);
    call_original(c, VECTOR_LENGTH.at());
    if SUBPIXEL.get() && !crate::sky::dome_on() && back == SKY_DEPTH_RETURN.at() {
        let k = (c.r[EBP] / RECORD) as usize;
        if let Some(p) = SKY.lock().unwrap().get_mut(k) {
            p.z = c.r[EAX] as i32 >> 15;
        }
    }
}

fn dot(a: u32, b: u32) -> f64 {
    (0..3)
        .map(|k| rd_i32(a + 4 * k) as f64 * rd_i32(b + 4 * k) as f64)
        .sum()
}

/// Where 0x48d774 (its esp `frame`) projects point `v`, exact (clamped to the view as it does).
fn sky_place(frame: u32, v: u32) -> (f64, f64) {
    let depth = dot(v, mem().rd32(frame + SKY_DEPTH_AXIS));
    let [l, r, t, b] = view_edges();
    let axis = |a: u32, f: u32, cx: u32, lo: i32, hi: i32| {
        let ratio = dot(v, frame + a) / depth;
        (rd_i32(frame + cx) as f64 - ratio * rd_i32(frame + f) as f64 / 65536.0)
            .clamp(lo as f64, hi as f64)
    };
    (
        axis(SKY_X_AXIS, SKY_FX, SKY_CX, l, r),
        axis(SKY_Y_AXIS, SKY_FY, SKY_CY, t, b),
    )
}

fn view_edges() -> [i32; 4] {
    std::array::from_fn(|k| rd_i32(VIEW_EDGES.at() + 4 * k as u32))
}

pub fn sky_draw(c: &mut Cpu) {
    let (n, records) = (c.r[EAX], c.r[EBX]);
    let from_sky = mem().rd32(c.r[ESP]) == SKY_CALL_RETURN.at();
    if from_sky && crate::sky::before_polygon() {
        // the whole sky drawn by sky.rs: 0x49b088 left out (it keeps ecx, esi, edi, ebp)
        c.r[ESP] += 4;
        return;
    }
    let ours = SUBPIXEL.get() && from_sky;
    if ours {
        let p = sky_vertices(c.r[ESP] + 4, records, n);
        VERTS.lock().unwrap().polygon = p;
    }
    call_original(c, SKY_DRAW.at());
    if ours {
        VERTS.lock().unwrap().polygon.clear();
    }
}

/// The sky polygon's vertices with their exact places.
fn sky_vertices(frame: u32, records: u32, n: u32) -> Vec<(Fine, f32)> {
    let sky = SKY.lock().unwrap();
    let count = (mem().rd32(frame + SKY_COUNT) as usize).min(sky.len());
    let mut clipped = SKY_CLIPPED.lock().unwrap();
    let source: Vec<SkyPoint> = sky[..count].iter().chain(clipped.iter()).copied().collect();
    let mut out = Vec::new();
    for i in 0..n.min(32) {
        let r = records + i * RECORD;
        let (at, z) = ((rd_i32(r), rd_i32(r + 4)), rd_i32(r + 0x20));
        let place = match source.iter().find(|s| s.at == at && s.z == z) {
            Some(s) => Some(s.exact),
            None => sky_clipped(&source, at, z).inspect(|&exact| {
                clipped.push(SkyPoint { at, z, exact });
            }),
        };
        if let Some(p) = place {
            out.extend(fine(at.0, at.1, None, p).map(|f| (f, f32::NAN)));
        }
    }
    out
}

/// A vertex the sky's clipping (by depth) made: interpolated between the exact places of the
/// edge it lies on (two of the points, or a point and a vertex an earlier band made), as the
/// game interpolates the whole pixels (by 1 / depth).
fn sky_clipped(source: &[SkyPoint], at: (i32, i32), z: i32) -> Option<(f64, f64)> {
    let n = source.len();
    (0..n)
        .flat_map(|i| (i + 1..n).map(move |j| (i, j)))
        .filter_map(|(i, j)| {
            let (a, b) = (source[i], source[j]);
            if a.z == b.z
                || a.z <= 0
                || b.z <= 0
                || z <= 0
                || (a.z - z) as i64 * (b.z - z) as i64 > 0
            {
                return None;
            }
            // in 1 / depth, as the game clips
            let w = |z: i32| 1.0 / z as f64;
            let t = (w(z) - w(a.z)) / (w(b.z) - w(a.z));
            let lerp = |u: f64, v: f64| u + (v - u) * t;
            let whole = (
                lerp(a.at.0 as f64, b.at.0 as f64),
                lerp(a.at.1 as f64, b.at.1 as f64),
            );
            let d = (whole.0 - at.0 as f64).abs() + (whole.1 - at.1 as f64).abs();
            Some((d, (lerp(a.exact.0, b.exact.0), lerp(a.exact.1, b.exact.1))))
        })
        .filter(|&(d, _)| d < 3.0)
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, p)| p)
}

/// Glide's vertex (`GlideExt::vertex`): its exact place if known.
pub fn vertex(x: f32, y: f32, oow: f32) -> Option<(f32, f32)> {
    let k = key(x, y);
    let z = if oow > 0.0 {
        65536.0 / oow as f64
    } else {
        -1.0
    };
    // the near plane's clipping's, by whole pixel and z
    let v = VERTS.lock().unwrap();
    let near = v
        .near_keys
        .iter()
        .find(|p| p.key == k && p.z.is_some_and(|pz| (pz as f64 - z).abs() <= 0.5))
        .copied();
    if let Some(p) = near {
        return Some((x + p.dx, y + p.dy));
    }
    let found = {
        let last = &v.projected;
        // oow is an f32: z to about 1e-7 of it
        projected_at(last, k, z)
            .filter(|&(d, _)| d <= 1.0 + z * 1e-6)
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, p)| *p)
    };
    let found = found.or_else(|| {
        let polygon = &v.polygon;
        // the clipping's: by its oow among those near (the game may still move one by a whole
        // pixel after the clipping, and two may share one), else the sky's by place
        let near = |p: &&(Fine, f32)| {
            let (gx, gy) = (
                f32::from_bits((p.0.key >> 32) as u32),
                f32::from_bits(p.0.key as u32),
            );
            (gx - x).abs() <= 1.5 && (gy - y).abs() <= 1.5
        };
        let off = |p: &(Fine, f32)| ((p.1 - oow) / oow).abs();
        polygon
            .iter()
            .filter(|p| !p.1.is_nan())
            .filter(near)
            .filter(|p| off(p) < 0.005)
            .min_by(|a, b| off(a).total_cmp(&off(b)))
            .or_else(|| polygon.iter().find(|p| p.0.key == k))
            .map(|p| {
                // its exact place relative to this vertex
                let (gx, gy) = (
                    f32::from_bits((p.0.key >> 32) as u32),
                    f32::from_bits(p.0.key as u32),
                );
                Fine {
                    dx: gx + p.0.dx - x,
                    dy: gy + p.0.dy - y,
                    ..p.0
                }
            })
    });
    found.map(|p| (x + p.dx, y + p.dy))
}

/// A picture is done: nothing of it stays for the next (menus draw at the same places).
pub fn picture_done() {
    let mut v = VERTS.lock().unwrap();
    v.projected.clear();
    v.by_pixel.clear();
    v.polygon.clear();
    v.near_clipped.clear();
    v.near_keys.clear();
}
