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
//! `SkySoftHaze` (F10 Advanced, on by default): towards the horizon the sky of some tracks turns
//! white (City, Pompeii...). The 3dfx build adds grey to the whole texture (its colour combine:
//! texture * alpha + iterated colour, with alpha 255): clouds are cut off at white, their
//! shades lost. The software build (WINPOD.EXE) blends towards white: its table [0x634dcc]
//! holds, for the same light, texture * (1 - k / 256) + k (measured, rows 0xc0..0xdf, light >>
//! 7). Here the combine's factor is 1 - iterated colour, which is that. A sky that darkens is
//! the same in both.
//!
//! The band is drawn just before the sky's first polygon, with the Glide state the sky is
//! drawn with: the sky then covers the band's top edge, which reaches a little above 10.5
//! degrees (the game's edge is straight between its points, the band's another polyline).

use recomp::rt::Cpu;
use recomp::ver::Us;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use win32::platform::glide;
use win32::platform::mem;
use win32::platform::setting::Setting;

/// The band below the game's sky (off: the original's edge at 10.5 degrees).
pub static SKY_TO_HORIZON: Setting = Setting::new("SkyToHorizon", "SKY_TO_HORIZON", true);

/// The sky's haze blended over it as the software build does (off: added, the 3dfx build's).
pub static SOFT_HAZE: Setting = Setting::new("SkySoftHaze", "SKY_SOFT_HAZE", true);
/// GR_COMBINE_FACTOR_ONE_MINUS_LOCAL: the texture times 1 - the iterated colour.
const ONE_MINUS_LOCAL: u32 = 9;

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
/// The dome's rows above the band (radians of elevation, about 5 degrees).
const DOME_ROW: f64 = 0.09;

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

fn rd_i32(a: u32) -> i32 {
    mem().rd32(a) as i32
}

fn rd_vec(a: u32) -> Vec3 {
    std::array::from_fn(|k| rd_i32(a + 4 * k as u32) as f64)
}

fn dot(a: Vec3, b: Vec3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// The whole sky drawn here, projected by the GPU (off: the game's sky polygons above the band).
/// Off by default: not yet as the game draws it (Roc, 2026-12-13: brighter higher up, the
/// texture less stretched; see PLAN.md).
pub static GPU_SKY: Setting = Setting::new("GpuSky", "GPU_SKY", false);

pub fn dome_on() -> bool {
    GPU_SKY.get() && crate::gpu_mesh::GPU_GEOMETRY.get()
}

/// The view's sky was drawn here: the game's polygons are left out.
static DOME_DRAWN: AtomicBool = AtomicBool::new(false);

/// 0x48d774 has set its axes (`FRAME_SET_RETURN`; `frame` its esp): noted for the band.
pub fn frame_set(frame: u32) {
    if !SKY_TO_HORIZON.get() && !dome_on() {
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
    DOME_DRAWN.store(false, Ordering::Relaxed);
    let soft = SOFT_HAZE.get() && mem().rd8(WHITEN.at()) != 0;
    // everything drawn in here (the game's polygons, the band, the dome) has the grey as its
    // iterated colour
    let factor = if soft { glide::set_color_factor(ONE_MINUS_LOCAL) } else { None };
    // one picture over all of it: no steps along the polygons' edges or the picture's repeats
    glide::set_texture_use(if mem().rd8(SKY_TYPE.at()) & CENTRED != 0 {
        glide::TextureUse::Whole
    } else {
        glide::TextureUse::Repeated
    });
    crate::upright::sky(c);
    glide::set_texture_use(glide::TextureUse::Own);
    if let Some(f) = factor {
        glide::set_color_factor(f);
    }
    *FRAME.lock().unwrap() = None;
    DOME_DRAWN.store(false, Ordering::Relaxed);
}

/// The sky's polygon is about to be drawn (`subpixel::SKY_DRAW`, called by 0x48d774): before
/// its first one, the band (and with `GPU_SKY` the whole sky). True: the game's polygon is not
/// to be drawn (the sky is drawn here).
pub fn before_polygon() -> bool {
    if let Some(f) = FRAME.lock().unwrap().take() {
        let dome = dome_on();
        draw_band(&f, SKY_TO_HORIZON.get(), dome);
        DOME_DRAWN.store(dome, Ordering::Relaxed);
    }
    DOME_DRAWN.load(Ordering::Relaxed)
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

/// A colour of the sky's texture (0..1) with the tint step `k` (0..=248), 0..=255: darkened, or
/// whitened (`soft`: blended towards white, else grey added).
fn tinted(c: f32, k: f32, whiten: bool, soft: bool) -> f32 {
    match (whiten, soft) {
        (false, _) => c * (255.0 - k),
        (true, true) => c * (255.0 - k) + k,
        (true, false) => (c * 255.0 + k).min(255.0),
    }
}

/// Glide's x (or y) of the game's screen: pixel 0's and the step per pixel (the tables are
/// linear up to the screen's last pixel, then hold it: the step from pixel 256, inside every
/// screen).
struct Screen {
    start: f64,
    step: f64,
}

impl Screen {
    fn new(table: Us, offset: u32) -> Screen {
        let m = mem();
        let t = m.rd32(table.at());
        let at = |k: u32| f32::from_bits(m.rd32(t + 4 * k)) as f64;
        let (a, b) = (at(0), at(256));
        Screen {
            start: rd_i32(VIEW_OFFSET.at() + offset) as f64 + a,
            step: (b - a) / 256.0,
        }
    }
}

/// A point of the band: its place in the camera's space (on the sky's plane), its texture
/// coordinates, its unit height.
#[derive(Clone, Copy)]
struct Point {
    cam: [f64; 3],
    s: f32,
    t: f32,
    sin: f64,
}

/// The band below the game's sky (`band`) and the sky above it (`dome`, else the game's
/// polygons are drawn over the band's top).
fn draw_band(f: &Frame, band: bool, dome: bool) {
    let m = mem();
    let centred = m.rd8(SKY_TYPE.at()) & CENTRED != 0;
    let glow = centred && rd_i32(SUN_GLOW.at()) != 0;
    // the light 0x48d774 gives a direction of unit height `sin` (its distance on the plane
    // >> 15), at most 10.5 degrees' (where the game's sky ends; below the band keeps it)
    let light_at = |sin: f64| {
        if glow {
            rd_i32(LIGHT_MIN.at())
        } else {
            light(((f.height / sin.max(SKY_NEAR)) as i64 >> 15) as i32, rd_i32(LIGHT_MAX.at()))
        }
    };
    let edge_depth = ((f.height / SKY_NEAR) as i64 >> 15) as i32;
    let k_at = |sin: f64| tint(light_at(sin)) as f32;
    let whiten = m.rd8(WHITEN.at()) != 0;
    // whitened fully by 10.5 degrees: a haze, on to the horizon (a centred picture keeps one
    // light, its least: whether the tint would be full there)
    let haze = whiten && light(edge_depth, FULL_LIGHT) >= FULL_LIGHT;
    let bottom = if !band {
        SKY_NEAR
    } else if haze {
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
    let unshift = 0.5f64.powi(shift as i32);
    let depth_len = dot(f.depth, f.depth).sqrt();
    // the places scaled alike (the picture, the texture's interpolation stay), so the GPU's
    // depth puts the sky behind everything the view draws (the game: oow 0.0002): its corners
    // in view are at least about a quarter of the depth axis's length away
    let view_depth = rd_i32(crate::gpu_mesh::VIEW_DEPTH.at()) as f64 / 65536.0;
    let far = (16.0 * view_depth / depth_len).max(1.0);
    let (sx, sy) = (Screen::new(SCREEN_X, 0), Screen::new(SCREEN_Y, 4));
    // the GPU projects the band as 0x48d774 does its sky: x = cx - X * fx / Z (X, Y along the
    // view's scaled axes, Z along its depth axis). Each direction is given as the point where
    // it meets the sky's plane (divided by its unit height), so the texture, mapped on that
    // plane, is interpolated perspective-correct; the GPU clips what lies behind the eye.
    let projection = glide::Projection {
        centre: [f.cx as f32, f.cy as f32],
        focal: [f.fx as f32, f.fy as f32],
        origin: [sx.start as f32, sy.start as f32],
        step: [sx.step as f32, sy.step as f32],
        near: (depth_len * far * 1e-3) as f32,
    };
    let point = |v: Vec3| -> Point {
        let sin = v[2].max(HORIZON_SIN);
        let (u, w) = if centred {
            let h = (v[0] * v[0] + v[1] * v[1]).sqrt().max(1e-9);
            let r = (h / sin).min(rim) / h;
            (
                v[0] * r * f.centred_scale + 16384.0,
                v[1] * r * f.centred_scale + 16384.0,
            )
        } else {
            let to = |k: usize| ((v[k] * f.height / sin + f.eye[k]) * unshift) + drift;
            (to(0), to(1))
        };
        let to_cam = |a: Vec3| dot(v, a) / sin * far;
        let cam = [to_cam(f.x), to_cam(f.y), to_cam(f.depth)];
        Point {
            cam,
            s: (u * st) as f32,
            t: (w * st) as f32,
            sin: v[2],
        }
    };
    // the dome's rows from the zenith down, every `DOME_ROW` radians of elevation; else the
    // band's top just above the game's sky
    let mut rows = Vec::new();
    if dome {
        let edge = SKY_NEAR.asin();
        let n = ((std::f64::consts::FRAC_PI_2 - edge) / DOME_ROW).ceil() as usize;
        rows.extend((0..n).map(|r| {
            (std::f64::consts::FRAC_PI_2 - (std::f64::consts::FRAC_PI_2 - edge) * r as f64 / n as f64).sin()
        }));
    } else {
        rows.push(SKY_NEAR + OVERLAP);
    }
    let mut s = SKY_NEAR;
    while s > bottom + 1e-9 {
        rows.push(s);
        s -= ROW;
    }
    rows.push(bottom);
    let around: [(f64, f64); COLUMNS + 1] = std::array::from_fn(|k| {
        let a = std::f64::consts::TAU * k as f64 / COLUMNS as f64;
        (a.cos(), a.sin())
    });
    let edges = std::array::from_fn::<f64, 4, _>(|k| rd_i32(VIEW_EDGES.at() + 4 * k as u32) as f64);
    let fade = |sin: f64| ((SKY_NEAR - sin) / EDGE_FADE).clamp(0.0, 1.0) as f32;
    let average_share = |sin: f64| (1.0 - sin / SKY_NEAR).clamp(0.0, 1.0) as f32;
    let width = COLUMNS + 1;
    let points: Vec<Point> = rows
        .iter()
        .flat_map(|&sin| {
            let cos = (1.0 - sin * sin).sqrt();
            around.iter().map(move |&(c, s)| [cos * c, cos * s, sin])
        })
        .map(point)
        .collect();
    // the quads that may show: one corner in front of the eye, not all beyond one edge of the
    // view (the GPU clips the rest)
    let ahead = |p: &Point| p.cam[2] > projection.near as f64;
    let place = |p: &Point| {
        let z = p.cam[2];
        (f.cx - p.cam[0] / z * f.fx, f.cy - p.cam[1] / z * f.fy)
    };
    let mut quads: Vec<[usize; 4]> = Vec::new();
    for r in 0..rows.len() - 1 {
        for k in 0..COLUMNS {
            let q = [r * width + k, r * width + k + 1, (r + 1) * width + k + 1, (r + 1) * width + k];
            let qp = q.map(|i| &points[i]);
            if !qp.iter().any(|p| ahead(p)) {
                continue;
            }
            if qp.iter().all(|p| ahead(p)) {
                let px = qp.map(place);
                let [l, rt, t, b] = edges;
                if px.iter().all(|p| p.0 < l)
                    || px.iter().all(|p| p.0 > rt)
                    || px.iter().all(|p| p.1 < t)
                    || px.iter().all(|p| p.1 > b)
                {
                    continue;
                }
            }
            quads.push(q);
        }
    }
    if quads.is_empty() {
        return;
    }
    // the tint of each point (0x49b088's, by its light)
    let k = k_at(SKY_NEAR);
    let tints: Vec<f32> = points.iter().map(|p| if dome { k_at(p.sin) } else { k }).collect();
    let mut verts: Vec<glide::Vertex3> = Vec::with_capacity(quads.len() * 6);
    // the band's quads alone (below the game's sky) for its overlays
    let band_quads: Vec<[usize; 4]> =
        quads.iter().copied().filter(|q| q.iter().any(|&i| points[i].sin < SKY_NEAR)).collect();
    let build = |verts: &mut Vec<glide::Vertex3>, quads: &[[usize; 4]], colour: &dyn Fn(usize) -> [f32; 4]| {
        verts.clear();
        for q in quads {
            for i in [q[0], q[1], q[2], q[0], q[2], q[3]] {
                let p = &points[i];
                verts.push(glide::Vertex3 {
                    pos: p.cam.map(|c| c as f32),
                    rgba: colour(i),
                    st: [p.s, p.t],
                    lit: false,
                });
            }
        }
    };
    // the sky's texture, as the game tints it
    build(&mut verts, &quads, &|i| {
        let k = tints[i];
        if whiten { [k, k, k, 255.0] } else { [0.0, 0.0, 0.0, 255.0 - k] }
    });
    glide::draw_3d(&projection, &verts);
    if band_quads.is_empty() {
        return;
    }
    // its average colour, tinted the same way, more and more towards the horizon
    if let Some(avg) = glide::texture_average() {
        let c = avg.map(|c| tinted(c, k, whiten, SOFT_HAZE.get()));
        build(&mut verts, &band_quads, &|i| {
            [c[0], c[1], c[2], 255.0 * average_share(points[i].sin)]
        });
        glide::draw_3d_blended(&projection, &verts);
    }
    if !haze {
        build(&mut verts, &band_quads, &|i| [0.0, 0.0, 0.0, 255.0 * fade(points[i].sin)]);
        glide::draw_3d_blended(&projection, &verts);
    }
}

#[cfg(test)]
mod tests {
    use super::tinted;

    /// WINPOD.EXE's shade table [0x634dcc] in a race at City: the line fitted through each row
    /// (tint step, factor of the texture, white added), its colours 5 bits each.
    const SOFTWARE: [(f32, f32, f32); 5] = [
        (0.0, 1.0, 0.0),
        (64.0, 0.779, 58.7),
        (128.0, 0.519, 124.6),
        (192.0, 0.261, 190.3),
        (248.0, 0.033, 247.7),
    ];

    #[test]
    fn soft_haze_is_the_software_builds() {
        for (k, factor, white) in SOFTWARE {
            for c in [0.0, 0.25, 0.5, 0.75, 1.0] {
                let (ours, theirs) = (tinted(c, k, true, true), c * 255.0 * factor + white);
                assert!((ours - theirs).abs() < 8.0, "k {k}, texture {c}: {ours}, not {theirs}");
            }
        }
    }

    #[test]
    fn soft_haze_keeps_the_shades() {
        // two bright shades of a cloud: added grey makes both white
        let (a, b) = (0.7, 0.9);
        assert_eq!(tinted(a, 128.0, true, false), tinted(b, 128.0, true, false));
        assert!(tinted(b, 128.0, true, true) - tinted(a, 128.0, true, true) > 20.0);
    }
}
