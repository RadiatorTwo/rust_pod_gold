//! The sky on to the horizon. The game draws the sky (0x48d774) only where a direction rises
//! above 10.5 degrees (its unit height 0x2ee0, 16.16): below, the clear colour shows, black,
//! with a hard edge (the panorama and the track cover some of it). Its fixed point would
//! overflow further down (the distance to the sky plane is its height / sin).
//!
//! `SkyToHorizon` (F10 Advanced, on by default) draws a band below the game's sky, in floats:
//! its texture mapped on as the game maps it (the plane, or the centred picture's rim) and
//! tinted as at 10.5 degrees (the tint grows with distance, it would rush to full strength in
//! the last degree). Towards the horizon the texture gives way to its average colour, so it
//! does not streak. A sky that is fully whitened by 10.5 degrees (the haze of tracks with a
//! panorama) goes on to the horizon; any other fades to black over about 2 degrees below
//! 10.5. The idea and the constants are open-pod's (docs/open-pod.md).
//!
//! The band is drawn just before the sky's first polygon, with the Glide state the sky is
//! drawn with: the sky then covers the band's top edge, which reaches a little above 10.5
//! degrees (the game's edge is straight between its points, the band's another polyline).

use recomp::rt::Cpu;
use recomp::ver::Us;
use std::sync::Mutex;
use win32::platform::glide;
use win32::platform::mem;
use win32::platform::setting::Setting;

/// The band below the game's sky (off: the original's edge at 10.5 degrees).
pub static SKY_TO_HORIZON: Setting = Setting::new("SkyToHorizon", "SKY_TO_HORIZON", true);

/// Where 0x48d774 calls `subpixel::SCALE_VECTOR` with its axes, focal lengths and centre set
/// (its return address): the frame is noted there.
pub const FRAME_SET_RETURN: Us = Us(0x48dac9);

/// In 0x48d774's frame (its esp): the view's x and y axes (3 x i32, scaled), the focal lengths
/// and the centre (x: f, centre; y: f negated, centre), the centred picture's scale, the sky
/// plane's height above the eye (16.16) and the camera (place, then right, up, depth axes).
const X_AXIS: u32 = 0xbd8;
const Y_AXIS: u32 = 0xbe4;
const FX: u32 = 0xc38;
const CX: u32 = 0xc3c;
const FY: u32 = 0xc40;
const CY: u32 = 0xc44;
const CENTRED_SCALE: u32 = 0xc50;
const HEIGHT: u32 = 0xc54;
const CAMERA: u32 = 0xc60;
const CAMERA_DEPTH: u32 = 0x24;

/// The sky's kind: bit 0x10 the picture centred above the eye (else the plane, fixed in the
/// world and drifting).
const SKY_TYPE: Us = Us(0x656730);
const CENTRED: u8 = 0x10;
/// The plane's texture coordinates: the place's shift (a byte) and the drift added.
const MAP_SHIFT: Us = Us(0x656748);
const DRIFT: Us = Us(0x65674c);
/// The light by distance (0x48e0da..): which formula (a byte), where it starts, its slope, the
/// least and the most.
const LIGHT_FORMULA: Us = Us(0x669b7f);
const LIGHT_START: Us = Us(0x656758);
const LIGHT_SLOPE: Us = Us(0x656754);
const LIGHT_MIN: Us = Us(0x5b0a30);
const LIGHT_MAX: Us = Us(0x5b0a2c);
/// The most light a tint step has (0x49b088: 248).
const FULL_LIGHT: i32 = 0x6f80;
/// The sun's glow in the sky: with it a centred picture takes the least light everywhere.
const SUN_GLOW: Us = Us(0x656740);
/// How 0x49b088 tints: whiten (grey added, a byte not 0) or darken (by the alpha).
const WHITEN: Us = Us(0x655e80);
/// 0x49b088's factor from a texture coordinate (16.16) to Glide's s and t (a double).
const ST_SCALE: Us = Us(0x4eadf2);
/// 0x49b088's first GrVertex (its depth and the rest taken as they are).
const TEMPLATE: Us = Us(0x6475c8);
/// The f32 tables of Glide's x and y per whole pixel (pointers), the view's place added.
const SCREEN_X: Us = Us(0x4ee4e8);
const SCREEN_Y: Us = Us(0x4ee4ec);
const VIEW_OFFSET: Us = Us(0x656204);
/// The view's edges (whole pixels): left, right, top, bottom.
const VIEW_EDGES: Us = Us(0x6561f4);

/// The lowest unit height the game draws the sky at (0x2ee0 in 16.16, about 10.5 degrees).
const SKY_NEAR: f64 = 12000.0 / 65536.0;
/// Below it the band ends at this unit height (about 0.2 degrees): the average colour covers
/// the texture all but fully there, and its coordinates stay small enough for floats.
const HORIZON_SIN: f64 = 0.004;
/// A sky that does not go on to the horizon fades to black over this unit height below
/// `SKY_NEAR` (about 2 degrees, open-pod's).
const EDGE_FADE: f64 = 0.035;
/// The band's top: a little above `SKY_NEAR`, under the sky's polygons.
const OVERLAP: f64 = 0.01;
/// The band's rows (in unit height) and columns (around the eye).
const ROW: f64 = 0.008;
const COLUMNS: usize = 64;
/// Directions nearer the view's plane than this (the cosine to its depth axis) are cut off.
const NEAR_COS: f64 = 0.1;
/// The game's oow for every sky vertex (0x49b088's 0x3951b717): the band's are below it
/// (farther), in proportion to the depth, so its texture is perspective correct.
const SKY_OOW: f64 = 0.0002;

/// A GrVertex: x y z r g b ooz a oow, then tmu 0's sow tow oow.
const VERTEX: u32 = 0x3c;

type Vec3 = [f64; 3];

/// 0x48d774's projection and mapping for the view drawn now.
#[derive(Clone, Copy)]
struct Frame {
    x: Vec3,
    y: Vec3,
    depth: Vec3,
    fx: f64,
    cx: f64,
    fy: f64,
    cy: f64,
    centred_scale: f64,
    /// the plane above the eye (16.16), the eye's place
    height: f64,
    eye: Vec3,
}

/// The frame of the sky drawn now (None: not reached, or its band drawn).
static FRAME: Mutex<Option<Frame>> = Mutex::new(None);
/// The GrVertex the band is written to (guest memory, grown as needed).
static BUFFER: Mutex<(u32, u32)> = Mutex::new((0, 0));

fn rd_i32(a: u32) -> i32 {
    mem().rd32(a) as i32
}

fn rd_vec(a: u32) -> Vec3 {
    std::array::from_fn(|k| rd_i32(a + 4 * k as u32) as f64)
}

fn dot(a: Vec3, b: Vec3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// 0x48d774 has set its axes (`FRAME_SET_RETURN`; `frame` its esp): noted for the band.
pub fn frame_set(frame: u32) {
    if !SKY_TO_HORIZON.get() {
        return;
    }
    let camera = mem().rd32(frame + CAMERA);
    *FRAME.lock().unwrap() = Some(Frame {
        x: rd_vec(frame + X_AXIS),
        y: rd_vec(frame + Y_AXIS),
        depth: rd_vec(camera + CAMERA_DEPTH),
        fx: rd_i32(frame + FX) as f64 / 65536.0,
        cx: rd_i32(frame + CX) as f64,
        fy: rd_i32(frame + FY) as f64 / 65536.0,
        cy: rd_i32(frame + CY) as f64,
        centred_scale: rd_i32(frame + CENTRED_SCALE) as f64,
        height: rd_i32(frame + HEIGHT) as f64,
        eye: rd_vec(camera),
    });
}

/// The sky's polygons (hooked on `upright::SKY`): what is noted for one view's sky is not
/// taken for another's.
pub fn sky(c: &mut Cpu) {
    *FRAME.lock().unwrap() = None;
    crate::upright::sky(c);
    *FRAME.lock().unwrap() = None;
}

/// The sky's polygon is about to be drawn (`subpixel::SKY_DRAW`, called by 0x48d774): before
/// its first one, the band.
pub fn before_polygon() {
    let Some(f) = FRAME.lock().unwrap().take() else {
        return;
    };
    draw_band(&f);
}

/// The light 0x48d774 gives a point at `depth` (its distance >> 15), without the sun's glow,
/// at most `hi` (the game's: `LIGHT_MAX`).
fn light(depth: i32, hi: i32) -> i32 {
    let m = mem();
    let (start, slope) = (rd_i32(LIGHT_START.at()), rd_i32(LIGHT_SLOPE.at()));
    let lo = rd_i32(LIGHT_MIN.at());
    let e = depth.wrapping_shl(3);
    let scaled = |slope: i32| ((e.wrapping_sub(start) as i64 * slope as i64) >> 16) as i32;
    let l = if m.rd8(LIGHT_FORMULA.at()) != 0 {
        if e > start {
            scaled(slope).wrapping_add(lo)
        } else {
            lo
        }
    } else if e > start {
        scaled(slope.wrapping_mul(2)).wrapping_add(0x2000)
    } else {
        0x2000
    };
    if l > hi {
        hi
    } else if l < lo {
        lo
    } else {
        l
    }
}

/// 0x49b088's tint step for a light: 0..=248.
fn tint(light: i32) -> u32 {
    ((light & 0x7f80).wrapping_sub(0x6000) as u32 >> 4) & 0xff
}

/// Glide's x (or y) for a pixel of the game's screen, between the table's whole pixels.
fn screen(table: Us, offset: u32, px: f64) -> f32 {
    let m = mem();
    let t = m.rd32(table.at());
    let at = |k: u32| f32::from_bits(m.rd32(t + 4 * k)) as f64;
    let (a, b) = (at(0), at(512));
    (rd_i32(VIEW_OFFSET.at() + offset) as f64 + a + px * (b - a) / 512.0) as f32
}

/// A point of the band: where it is drawn, its texture coordinates, its unit height.
#[derive(Clone, Copy)]
struct Point {
    x: f32,
    y: f32,
    oow: f32,
    s: f32,
    t: f32,
    sin: f64,
}

fn draw_band(f: &Frame) {
    let m = mem();
    let centred = m.rd8(SKY_TYPE.at()) & CENTRED != 0;
    // the light as at 10.5 degrees, where the game's sky ends
    let edge_depth = ((f.height / SKY_NEAR) as i64 >> 15) as i32;
    let edge_light = if centred && rd_i32(SUN_GLOW.at()) != 0 {
        rd_i32(LIGHT_MIN.at())
    } else {
        light(edge_depth, rd_i32(LIGHT_MAX.at()))
    };
    let k = tint(edge_light) as f32;
    let whiten = m.rd8(WHITEN.at()) != 0;
    // whitened fully by 10.5 degrees: a haze, on to the horizon (a centred picture keeps one
    // light, its least: whether the tint would be full there)
    let haze = whiten && light(edge_depth, FULL_LIGHT) >= FULL_LIGHT;
    let bottom = if haze {
        HORIZON_SIN
    } else {
        SKY_NEAR - EDGE_FADE
    };
    let (shift, drift) = (
        f64::from(m.rd8(MAP_SHIFT.at()) & 31),
        rd_i32(DRIFT.at()) as f64,
    );
    let st =
        f64::from_bits(m.rd32(ST_SCALE.at()) as u64 | (m.rd32(ST_SCALE.at() + 4) as u64) << 32);
    // the centred picture's rim: x / z at 10.5 degrees
    let rim = (1.0 - SKY_NEAR * SKY_NEAR).sqrt() / SKY_NEAR;
    let point = |v: Vec3| -> Point {
        let len = dot(v, v).sqrt();
        let v = v.map(|c| c / len);
        let d = dot(v, f.depth);
        let px = f.cx - dot(v, f.x) / d * f.fx;
        let py = f.cy - dot(v, f.y) / d * f.fy;
        let sin = v[2].max(HORIZON_SIN);
        let (u, w) = if centred {
            let h = (v[0] * v[0] + v[1] * v[1]).sqrt().max(1e-9);
            let r = (h / sin).min(rim) / h;
            (
                v[0] * r * f.centred_scale + 16384.0,
                v[1] * r * f.centred_scale + 16384.0,
            )
        } else {
            let to = |k: usize| ((v[k] * f.height / sin + f.eye[k]) / 2f64.powf(shift)) + drift;
            (to(0), to(1))
        };
        // 1 / the depth along the view, up to a constant: sin / the cosine to the depth axis
        // (at most 1.93 in the band, so halved it stays below the game's)
        let cos = d / dot(f.depth, f.depth).sqrt();
        let oow = (SKY_OOW * 0.5 * sin / cos.max(NEAR_COS)) as f32;
        Point {
            x: screen(SCREEN_X, 0, px),
            y: screen(SCREEN_Y, 4, py),
            oow,
            s: (u * st) as f32,
            t: (w * st) as f32,
            sin: v[2],
        }
    };
    let dir = |sin: f64, k: usize| -> Vec3 {
        let a = std::f64::consts::TAU * k as f64 / COLUMNS as f64;
        let cos = (1.0 - sin * sin).sqrt();
        [cos * a.cos(), cos * a.sin(), sin]
    };
    let mut rows = vec![SKY_NEAR + OVERLAP];
    let mut s = SKY_NEAR;
    while s > bottom + 1e-9 {
        rows.push(s);
        s -= ROW;
    }
    rows.push(bottom);
    let edges = std::array::from_fn::<f64, 4, _>(|k| rd_i32(VIEW_EDGES.at() + 4 * k as u32) as f64);
    let fade = |sin: f64| ((SKY_NEAR - sin) / EDGE_FADE).clamp(0.0, 1.0) as f32;
    let average_share = |sin: f64| (1.0 - sin / SKY_NEAR).clamp(0.0, 1.0) as f32;
    let mut tris: Vec<[Point; 3]> = Vec::new();
    for r in rows.windows(2) {
        for k in 0..COLUMNS {
            let quad = [
                dir(r[0], k),
                dir(r[0], k + 1),
                dir(r[1], k + 1),
                dir(r[1], k),
            ];
            let poly = clip_near(&quad, f.depth);
            if poly.len() < 3 {
                continue;
            }
            if !in_view(f, &poly, edges) {
                continue;
            }
            let pts: Vec<Point> = poly.iter().map(|&v| point(v)).collect();
            for i in 1..pts.len() - 1 {
                tris.push([pts[0], pts[i], pts[i + 1]]);
            }
        }
    }
    if tris.is_empty() {
        return;
    }
    let (rgb, a) = if whiten { (k, 255.0) } else { (0.0, 255.0 - k) };
    let buf = buffer(tris.len() as u32 * 3);
    let put = |at: u32, p: &Point, colour: [f32; 4]| {
        for w in 0..VERTEX / 4 {
            m.wr32(at + 4 * w, m.rd32(TEMPLATE.at() + 4 * w));
        }
        let wf = |o: u32, v: f32| m.wr32(at + o, v.to_bits());
        wf(0, p.x);
        wf(4, p.y);
        wf(0xc, colour[0]);
        wf(0x10, colour[1]);
        wf(0x14, colour[2]);
        wf(0x1c, colour[3]);
        wf(0x20, p.oow);
        wf(0x24, p.s * p.oow);
        wf(0x28, p.t * p.oow);
        wf(0x2c, p.oow);
    };
    let addrs: Vec<u32> = (0..tris.len() as u32 * 3)
        .map(|i| buf + i * VERTEX)
        .collect();
    let write = |colour: &dyn Fn(&Point) -> [f32; 4]| {
        for (i, p) in tris.iter().flatten().enumerate() {
            put(addrs[i], p, colour(p));
        }
    };
    // the sky's texture, as the game tints it
    write(&|_| [rgb, rgb, rgb, a]);
    glide::draw_triangles(&addrs);
    // its average colour, tinted the same way, more and more towards the horizon
    if let Some(avg) = glide::texture_average() {
        let c = avg.map(|c| {
            if whiten {
                (c * 255.0 + k).min(255.0)
            } else {
                c * (255.0 - k)
            }
        });
        write(&|p| [c[0], c[1], c[2], 255.0 * average_share(p.sin)]);
        glide::draw_blended(&addrs);
    }
    if !haze {
        write(&|p| [0.0, 0.0, 0.0, 255.0 * fade(p.sin)]);
        glide::draw_blended(&addrs);
    }
}

/// Whether a polygon (directions) may show in the view: not all beyond one of its edges.
fn in_view(f: &Frame, poly: &[Vec3], [l, r, t, b]: [f64; 4]) -> bool {
    let px: Vec<(f64, f64)> = poly
        .iter()
        .map(|&v| {
            let d = dot(v, f.depth);
            (f.cx - dot(v, f.x) / d * f.fx, f.cy - dot(v, f.y) / d * f.fy)
        })
        .collect();
    !(px.iter().all(|p| p.0 < l)
        || px.iter().all(|p| p.0 > r)
        || px.iter().all(|p| p.1 < t)
        || px.iter().all(|p| p.1 > b))
}

/// A polygon of directions cut where it comes nearer the view's plane than `NEAR_COS`.
fn clip_near(poly: &[Vec3], depth: Vec3) -> Vec<Vec3> {
    let dl = dot(depth, depth).sqrt();
    let side = |v: Vec3| dot(v, depth) / dl - NEAR_COS * dot(v, v).sqrt();
    let mut out = Vec::new();
    for i in 0..poly.len() {
        let (a, b) = (poly[i], poly[(i + 1) % poly.len()]);
        let (sa, sb) = (side(a), side(b));
        if sa >= 0.0 {
            out.push(a);
        }
        if (sa >= 0.0) != (sb >= 0.0) {
            // the side is not linear along the chord: found by halving
            let (mut lo, mut hi) = (0.0, 1.0);
            let at = |t: f64| std::array::from_fn(|k| a[k] + (b[k] - a[k]) * t);
            for _ in 0..24 {
                let mid = (lo + hi) / 2.0;
                if (side(at(mid)) >= 0.0) == (sa >= 0.0) {
                    lo = mid;
                } else {
                    hi = mid;
                }
            }
            out.push(at((lo + hi) / 2.0));
        }
    }
    out
}

/// Guest memory for `n` GrVertex.
fn buffer(n: u32) -> u32 {
    let mut b = BUFFER.lock().unwrap();
    if b.1 < n {
        *b = (win32::platform::alloc(n.max(1024) * VERTEX), n.max(1024));
    }
    b.0
}
