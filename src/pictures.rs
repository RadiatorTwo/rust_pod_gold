//! What moves in a race, put between its last two logic frames while a picture is drawn
//! (recomp_kit GUIDE 8b, step 3). Every picture, the logic frame's own too, shows the race a
//! little more than a frame late (`LogicClock::alpha`): the cars and the camera are set to
//! their places at that time for the drawing and put back after it, so the logic only ever sees
//! its own values. All of them are 16.16 fixed point.
//!
//! - A car's drawn group (`[CARS + i * CAR + 4]`, a record in .bss the logic writes each frame):
//!   its rotation (3x3) at +0x48, its place at +0x6c. (The physics' own values, in the player's
//!   record `[CARS + i * CAR]`, are not what the drawing reads.)
//! - A view's camera (`VIEWS + k * VIEW`): its place at +4, its rotation (3x3) at +0x10.

use std::collections::HashMap;
use std::sync::Mutex;
use recomp::ver::Us;
use win32::platform::mem;
use win32::platform::tween::{Hist, from_quat, is_rotation, quat};

/// The cars' records: 8, 0xb0 bytes apart.
const CARS: Us = Us(0x669440);
const CAR: u32 = 0xb0;
const PLAYERS: u32 = 8;
/// The views (one per player on the screen, two at most).
const VIEWS: Us = Us(0x6699c0);
const VIEW: u32 = 0xd4;
const VIEW_COUNT: u32 = 2;

/// 1.0 in 16.16.
const ONE: f64 = 65536.0;

/// Something that moves: where its rotation and its place are.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Mover {
    rot: u32,
    at: u32,
}

#[derive(Clone, Copy, PartialEq)]
struct Pose {
    rot: [i32; 9],
    at: [i32; 3],
}

/// The most anything moves in a logic frame to be interpolated: more is a jump (a car put back
/// on the track, the camera switched). The cars go about 1.5 a frame at full speed.
const MAX_STEP: f64 = 30.0 * ONE;

/// The most a rotation turns in a frame to be interpolated (cos of half the turn: 60°).
const MAX_TURN_COS: f64 = 0.866;

static HIST: Mutex<Option<HashMap<Mover, Hist<Pose>>>> = Mutex::new(None);

fn movers() -> Vec<Mover> {
    let m = mem();
    let mut v: Vec<Mover> = (0..VIEW_COUNT)
        .map(|k| Mover {
            rot: VIEWS.at() + k * VIEW + 0x10,
            at: VIEWS.at() + k * VIEW + 4,
        })
        .collect();
    for i in 0..PLAYERS {
        let group = m.rd32(CARS.at() + i * CAR + 4);
        if group != 0 {
            v.push(Mover {
                rot: group + 0x48,
                at: group + 0x6c,
            });
        }
    }
    v
}

fn read(o: Mover) -> Pose {
    let m = mem();
    Pose {
        rot: std::array::from_fn(|k| m.rd32(o.rot + 4 * k as u32) as i32),
        at: std::array::from_fn(|k| m.rd32(o.at + 4 * k as u32) as i32),
    }
}

fn write(o: Mover, p: &Pose) {
    let m = mem();
    for (k, v) in p.rot.iter().enumerate() {
        m.wr32(o.rot + 4 * k as u32, *v as u32);
    }
    for (k, v) in p.at.iter().enumerate() {
        m.wr32(o.at + 4 * k as u32, *v as u32);
    }
}

/// After logic frame `frame` (at its own drawing): where everything is.
pub fn noted(frame: u64) {
    let mut h = HIST.lock().unwrap();
    let old = h.take().unwrap_or_default();
    let new = movers()
        .into_iter()
        .map(|o| (o, Hist::note(old.get(&o), frame, read(o))))
        .collect();
    *h = Some(new);
}

/// Out of the race: nothing to interpolate from.
pub fn forget() {
    *HIST.lock().unwrap() = None;
}

/// `a` to `b` by `t`; None for a jump.
fn mix(a: &Pose, b: &Pose, t: f64) -> Option<Pose> {
    let d: f64 = (0..3)
        .map(|k| (b.at[k] as f64 - a.at[k] as f64).powi(2))
        .sum::<f64>()
        .sqrt();
    if d > MAX_STEP {
        return None;
    }
    let at =
        std::array::from_fn(|k| (a.at[k] as f64 + (b.at[k] - a.at[k]) as f64 * t).round() as i32);
    let rot = mix_rotation(&a.rot, &b.rot, t)?;
    Some(Pose { rot, at })
}

/// Rotations the short way (quaternions); anything else element by element.
fn mix_rotation(a: &[i32; 9], b: &[i32; 9], t: f64) -> Option<[i32; 9]> {
    if a == b {
        return Some(*b);
    }
    let (ma, mb) = (a.map(|v| v as f64 / ONE), b.map(|v| v as f64 / ONE));
    if !(is_rotation(&ma, 0.02) && is_rotation(&mb, 0.02)) {
        return Some(std::array::from_fn(|k| {
            (a[k] as f64 + (b[k] - a[k]) as f64 * t).round() as i32
        }));
    }
    let (qa, mut qb) = (quat(&ma), quat(&mb));
    let mut dot: f64 = (0..4).map(|i| qa[i] * qb[i]).sum();
    if dot < 0.0 {
        qb = qb.map(|v| -v);
        dot = -dot;
    }
    if dot < MAX_TURN_COS {
        return None;
    }
    let q: [f64; 4] = std::array::from_fn(|i| qa[i] + (qb[i] - qa[i]) * t);
    let n = q.iter().map(|v| v * v).sum::<f64>().sqrt();
    Some(from_quat(q.map(|v| v / n)).map(|v| (v * ONE).round() as i32))
}

/// Draw (`f`) with everything at `alpha` / 256 of the way from the last logic frame to the
/// newest (above 256: from the newest towards the logic's next, as the memory holds it), then
/// everything put back. Returns the first view's camera as drawn and how many movers were drawn
/// as the memory has them (nothing to come from, or a jump), for `pace_log`.
pub fn draw(alpha: Option<u32>, f: impl FnOnce()) -> ([i32; 3], u32) {
    let mut put = Vec::new();
    let mut plain = 0;
    if let Some(alpha) = alpha {
        let t = alpha as f64 / 256.0;
        let h = HIST.lock().unwrap();
        for (&o, hist) in h.iter().flatten() {
            let (Some(prev), now) = (hist.prev, read(o)) else {
                plain += 1;
                continue;
            };
            // after the newest noted frame: towards the logic's next (`frames::alpha`)
            let (a, b, t) = if t > 1.0 {
                (hist.cur, now, t - 1.0)
            } else {
                (prev, hist.cur, t)
            };
            if let Some(p) = mix(&a, &b, t) {
                write(o, &p);
                put.push((o, now));
            } else {
                plain += 1;
            }
        }
    }
    let camera = std::array::from_fn(|k| mem().rd32(VIEWS.at() + 4 + 4 * k as u32) as i32);
    f();
    for (o, p) in put {
        write(o, &p);
    }
    (camera, plain)
}
