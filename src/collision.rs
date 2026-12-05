//! The cars' collisions. 0x420678 tests two boxes (a car's shape [group + 0x44]: half sizes
//! +0, the sphere's radius +0xc, the centre in the car's frame +0x10; the rotation, 16.16,
//! world = M * local + place) and returns how deep they overlap, with the contact (out +4) and
//! the direction from the first to the second (out +0x10). The original projects both boxes
//! only on the line between their centres: two cars side by side but a little apart in length
//! touch while still far apart (with a car twice as long as wide, up to 60 % of its width).
//! With "Collision boxes" (F10, Advanced) the boxes are tested on every axis that can separate
//! them (their 3 + 3 sides and the 9 crossings) and pushed apart along the one with the least
//! overlap: cars touch where their boxes do.

use recomp::rt::{Cpu, EAX, EBX, ECX, EDX, ESP, call_original};
use recomp::ver::Us;
use win32::platform::mem;
use win32::platform::setting::Setting;

pub static EXACT: Setting = Setting::new("CarCollisions", "CAR_COLLISIONS", true);

/// eax shape A, edx its rotation, ebx its place, ecx shape B; stack: B's rotation, B's place,
/// out; ret 0xc. eax: the overlap (0: none).
pub const BOX_OVERLAP: Us = Us(0x420678);

type V = [f64; 3];

fn dot(a: V, b: V) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: V, b: V) -> V {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

struct Box3 {
    centre: V,
    axes: [V; 3],
    half: V,
}

impl Box3 {
    fn read(shape: u32, rot: u32, place: u32) -> Box3 {
        let m = mem();
        let fx = |a: u32| m.rd32(a) as i32 as f64;
        let r: [f64; 9] = std::array::from_fn(|k| fx(rot + 4 * k as u32) / 65536.0);
        let local: V = std::array::from_fn(|k| fx(shape + 0x10 + 4 * k as u32));
        let centre = std::array::from_fn(|i| {
            fx(place + 4 * i as u32)
                + r[3 * i] * local[0]
                + r[3 * i + 1] * local[1]
                + r[3 * i + 2] * local[2]
        });
        Box3 {
            centre,
            axes: std::array::from_fn(|k| [r[k], r[3 + k], r[6 + k]]),
            half: std::array::from_fn(|k| fx(shape + 4 * k as u32)),
        }
    }
    /// Half its extent along the unit vector n.
    fn reach(&self, n: V) -> f64 {
        (0..3)
            .map(|k| dot(n, self.axes[k]).abs() * self.half[k])
            .sum()
    }
    /// Its corner farthest along n.
    fn support(&self, n: V) -> V {
        let mut p = self.centre;
        for k in 0..3 {
            let s = if dot(n, self.axes[k]) < 0.0 {
                -1.0
            } else {
                1.0
            };
            for i in 0..3 {
                p[i] += s * self.half[k] * self.axes[k][i];
            }
        }
        p
    }
}

pub fn box_overlap(c: &mut Cpu) {
    if !EXACT.get() {
        return call_original(c, BOX_OVERLAP.at());
    }
    let m = mem();
    let sp = c.r[ESP];
    let (shape_a, rot_a, place_a, shape_b) = (c.r[EAX], c.r[EDX], c.r[EBX], c.r[ECX]);
    let (rot_b, place_b, out) = (m.rd32(sp + 4), m.rd32(sp + 8), m.rd32(sp + 12));
    c.r[ESP] += 16;
    c.r[EAX] = 0;
    // the original's quick tests: the places and the spheres
    let radii = (m.rd32(shape_a + 0xc) as i32).wrapping_add(m.rd32(shape_b + 0xc) as i32) as f64;
    if (0..3).any(|i| {
        let d = m.rd32(place_a + 4 * i) as i32 as f64 - m.rd32(place_b + 4 * i) as i32 as f64;
        d.abs() > radii
    }) {
        return;
    }
    let (a, b) = (
        Box3::read(shape_a, rot_a, place_a),
        Box3::read(shape_b, rot_b, place_b),
    );
    let d: V = std::array::from_fn(|i| b.centre[i] - a.centre[i]);
    if dot(d, d).sqrt() > radii {
        return;
    }
    // the axis of least overlap; the sides' first, a crossing only when clearly less
    let mut best: Option<(f64, V)> = None;
    let mut test = |n: V, bias: f64| -> bool {
        let len = dot(n, n).sqrt();
        if len < 1e-6 {
            return true;
        }
        let n = n.map(|x| x / len);
        let overlap = a.reach(n) + b.reach(n) - dot(d, n).abs();
        if overlap < 0.0 {
            return false;
        }
        if best.is_none_or(|(o, _)| overlap * bias < o) {
            let n = if dot(d, n) < 0.0 { n.map(|x| -x) } else { n };
            best = Some((overlap, n));
        }
        true
    };
    for k in 0..3 {
        if !test(a.axes[k], 1.0) || !test(b.axes[k], 1.0) {
            return;
        }
    }
    for i in 0..3 {
        for j in 0..3 {
            if !test(cross(a.axes[i], b.axes[j]), 1.05) {
                return;
            }
        }
    }
    let Some((overlap, n)) = best else { return };
    let depth = overlap.round() as i32;
    if depth <= 0 {
        return;
    }
    // as the original: the contact between the two nearest corners, half their distance
    let pa = a.support(n);
    let pb = b.support(n.map(|x| -x));
    let spread: f64 = (0..3).map(|i| (pa[i] - pb[i]).abs()).sum();
    m.wr32(out, (spread / 2.0) as i32 as u32);
    for i in 0..3 {
        m.wr32(
            out + 4 + 4 * i as u32,
            ((pa[i] + pb[i]) / 2.0) as i32 as u32,
        );
        m.wr32(
            out + 0x10 + 4 * i as u32,
            (n[i] * 65536.0).round() as i32 as u32,
        );
    }
    c.r[EAX] = depth as u32;
}
