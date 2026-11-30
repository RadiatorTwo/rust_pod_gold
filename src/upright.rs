//! Upright verticals (perspective correction, as a shift lens does it). POD's chase camera looks
//! down at the car by about 25 degrees: the walls' vertical edges meet in a point far below the
//! picture, and a turn (about the world's vertical) turns the picture about that point, the top
//! sweeping farther than the bottom. The buildings seemed to swim.
//!
//! For each view of a race the camera (0x656764: place, then the right, up and depth axes in
//! 16.16; the world's up is +z) is turned up about its right axis (towards level),
//! by an angle whose shift of the picture is a whole number of pixels; the projection's centre
//! [0x546388] goes up by that many pixels, so the old view's centre stays where it was. The
//! view's 4 planes (0x41dcb8) are made for the shifted view. The sky (0x48d774) takes its centre
//! from the view's top and bottom [0x655eac], [0x655eb0]: they are shifted while it is drawn.
//! After the view everything is put back (the logic sees the game's camera).
//!
//! A part of the tilt only (`UprightVerticals`, F10 Advanced: Off, 25..100 %, 50 by default):
//! the walls lean less, and the stretch near the bottom (the own car looks longer) stays small.
//! With a narrower field of view (wide.rs) both are smaller still.

use recomp::rt::{Cpu, call_original};
use recomp::ver::Us;
use std::sync::atomic::{AtomicI32, AtomicU32, Ordering};
use win32::platform::mem;
use win32::platform::tween::call_regs;

/// How much of the camera's tilt is taken out, in percent (a REG_DWORD of the game's key; 0:
/// the camera as the game made it).
static STRENGTH: AtomicU32 = AtomicU32::new(u32::MAX);
const STRENGTH_CHOICES: [u32; 5] = [0, 25, 50, 75, 100];
const STRENGTH_DEFAULT: u32 = 50;

fn strength() -> u32 {
    crate::options::dword(
        &STRENGTH,
        "UprightVerticals",
        |v| STRENGTH_CHOICES.contains(&v),
        STRENGTH_DEFAULT,
    )
}

/// The settings menu's row (F10, Advanced).
pub fn option() -> win32::platform::options::Row {
    win32::platform::options::Row::choice(
        "Upright verticals",
        "How much of the camera's downward tilt is taken out: walls more upright, the car at the bottom longer",
        || {
            let names = STRENGTH_CHOICES
                .iter()
                .map(|&v| match v {
                    0 => "Off".to_string(),
                    v => format!("{v} %"),
                })
                .collect();
            let cur = strength();
            (
                names,
                STRENGTH_CHOICES.iter().position(|&v| v == cur).unwrap_or(0),
            )
        },
        |k| crate::options::set_dword(&STRENGTH, "UprightVerticals", STRENGTH_CHOICES[k]),
    )
}

/// The camera of the view drawn: place, right (+0xc), up, depth (3 x i32 each, 16.16).
const CAMERA: Us = Us(0x656764);
const UP: u32 = 0x18;
const DEPTH: u32 = 0x24;
/// Makes the view's planes from the camera (eax).
const VIEW_PLANES: Us = Us(0x41dcb8);
/// The projection's centre y: a double, 1.5 * 2^68 + centre * 65536.
const CENTRE_Y: Us = Us(0x546388);
/// The view's top and bottom (whole pixels) the sky takes its centre from.
const SKY_TOP: Us = Us(0x655eac);
const SKY_BOTTOM: Us = Us(0x655eb0);
/// The sky's polygons.
pub const SKY: Us = Us(0x48d774);

/// Beyond this (a camera looking nearly straight up or down) the camera stays.
const MAX_TILT: f64 = 1.0; // tan 45 degrees

/// The shift (pixels, up) of the view drawn now; 0: none.
static SHIFT: AtomicI32 = AtomicI32::new(0);

type Vec3 = [f64; 3];

fn rd_vec(a: u32) -> Vec3 {
    let m = mem();
    std::array::from_fn(|k| m.rd32(a + 4 * k as u32) as i32 as f64 / 65536.0)
}

fn wr_vec(a: u32, v: Vec3) {
    let m = mem();
    for (k, x) in v.iter().enumerate() {
        m.wr32(a + 4 * k as u32, (x * 65536.0).round() as i32 as u32);
    }
}

fn rd_f64(a: u32) -> f64 {
    let m = mem();
    f64::from_bits(m.rd32(a) as u64 | (m.rd32(a + 4) as u64) << 32)
}

fn wr_f64(a: u32, v: f64) {
    let m = mem();
    m.wr32(a, v.to_bits() as u32);
    m.wr32(a + 4, (v.to_bits() >> 32) as u32);
}

fn add(a: Vec3, b: Vec3, s: f64) -> Vec3 {
    std::array::from_fn(|k| a[k] + b[k] * s)
}

fn scale(a: Vec3, s: f64) -> Vec3 {
    a.map(|x| x * s)
}

/// Draws a view (`draw`) with the camera level and the picture shifted.
pub fn view(c: &mut Cpu, draw: impl FnOnce(&mut Cpu)) {
    let part = strength() as f64 / 100.0;
    if part <= 0.0 {
        draw(c);
        return;
    }
    let m = mem();
    let cam = CAMERA.at();
    let saved: Vec<u32> = (0..12).map(|k| m.rd32(cam + 4 * k)).collect();
    let (up, depth) = (rd_vec(cam + UP), rd_vec(cam + DEPTH));
    // the turn about the right axis that levels the depth axis: tan = -depth.z / up.z
    let f = crate::subpixel::focal_y() / 65536.0;
    let shift = if up[2] > 0.0 && f > 0.0 {
        let tan = -depth[2] / up[2];
        if tan.abs() < MAX_TILT {
            (f * (tan.atan() * part).tan()).round() as i32
        } else {
            0
        }
    } else {
        0
    };
    if shift == 0 {
        draw(c);
        return;
    }
    let tan = shift as f64 / f;
    let h = (1.0 + tan * tan).sqrt();
    let (cos, sin) = (1.0 / h, tan / h);
    let level = add(scale(depth, cos), up, sin);
    let upright = add(scale(up, cos), depth, -sin);
    wr_vec(cam + UP, upright);
    // the planes through the shifted view's corners: its centre is the old depth axis
    wr_vec(cam + DEPTH, add(level, upright, -tan));
    call_regs(c, VIEW_PLANES.at(), [cam, 0, 0, 0]);
    wr_vec(cam + DEPTH, level);
    let centre = rd_f64(CENTRE_Y.at());
    wr_f64(CENTRE_Y.at(), centre - shift as f64 * 65536.0);
    SHIFT.store(shift, Ordering::Relaxed);

    draw(c);

    SHIFT.store(0, Ordering::Relaxed);
    wr_f64(CENTRE_Y.at(), centre);
    for (k, v) in saved.iter().enumerate() {
        m.wr32(cam + 4 * k as u32, *v);
    }
    call_regs(c, VIEW_PLANES.at(), [cam, 0, 0, 0]);
}

/// The sky with its centre shifted as the view's.
pub fn sky(c: &mut Cpu) {
    let shift = SHIFT.load(Ordering::Relaxed);
    if shift == 0 {
        call_original(c, SKY.at());
        return;
    }
    let m = mem();
    let (top, bottom) = (m.rd32(SKY_TOP.at()), m.rd32(SKY_BOTTOM.at()));
    m.wr32(SKY_TOP.at(), (top as i32 - shift) as u32);
    m.wr32(SKY_BOTTOM.at(), (bottom as i32 - shift) as u32);
    call_original(c, SKY.at());
    m.wr32(SKY_TOP.at(), top);
    m.wr32(SKY_BOTTOM.at(), bottom);
}
