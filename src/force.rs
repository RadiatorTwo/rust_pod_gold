//! Force feedback: the pad's motors. The game has none (no effects of DirectInput's, only
//! joyGetPosEx for joysticks), so it is worked out here from the car, after Motorhead's port
//! (its 1.0 version's force feedback, also made from the car's data): crashes on the big motor,
//! the road on the small one.
//!
//! Each race frame of a pad player's car (`pad::controls`):
//! - the jolt: the change of the acceleration, from its velocity (player record +0x4c8, 16.16
//!   metres a second; the HUD's speed is its forward part * 3.6) of the last three frames. Not
//!   the acceleration itself: steering hard at 150 km/h pulls a steady 9 g. Driving, braking
//!   and cornering stay below 2 g, scraping a wall pulses at about 5 g, a crash into a wall at
//!   30 km/h is 115 g. Beyond 2.5 g it shakes both motors (a crash fully), falling off in a
//!   fifth of a second.
//! - a slide: the wheels' speed sideways (the record's four wheels, `WHEELS`: each one's
//!   velocity +0xc against its own sideways axis +0x6c, the front ones' turned by the
//!   steering). Driving and gentle bends stay below 1 m/s, steering hard at 150 km/h slides
//!   the front wheels at 8 m/s. Beyond 3 m/s it shakes the small motor (`sliding`). POD has no wheelspin:
//!   a wheel's turning (+0xa4) is always its speed along the ground (* 2.1).
//! - the road: a share of the speed on the small motor.
//!
//! F10 Controls "Pad: road rumble" (as Motorhead's "Road rumble"): Off, then Light (the
//! default: nothing on a straight road, only slides, bumps and crashes; the speed's rumble all
//! the time while driving was too much), Medium, High, Full with more and more of the speed's.
//! The motors are set for a short while each frame (`dinput::rumble_for`): a paused or ended
//! race stops them.

use crate::options::{dword, set_dword};
use std::sync::Mutex;
use std::sync::atomic::AtomicU32;
use std::time::{Duration, Instant};
use win32::platform::options::Row;
use win32::platform::{dinput, mem};

/// The car's velocity in its player record (3 x 16.16, metres a second).
const VELOCITY: u32 = 0x4c8;
/// The car's four wheels in its player record (0xd8 each; the body is the fifth, +0x360): the
/// wheel's velocity at +0xc, its sideways axis at +0x6c (3 x 16.16 each).
const WHEELS: [u32; 4] = [0, 0xd8, 0x1b0, 0x288];
const WHEEL_VELOCITY: u32 = 0xc;
const WHEEL_SIDEWAYS: u32 = 0x6c;
/// The race's time step (1/65 ms).
const STEP: u32 = 0x6569d8;
const UNITS_A_SECOND: f32 = 65_000.0;
/// Steps longer than this are no race frames (the start, a load): no jolt from them.
const STEP_MAX: u32 = 1_000;

/// Jolts up to this (in g) are driving; above it they shake.
const JOLT_FREE: f32 = 2.5;
/// The jolt beyond `JOLT_FREE` that shakes fully (a crash).
const JOLT_FULL: f32 = 20.0;
/// How fast a jolt's shaking falls off (of full, a second).
const JOLT_FALL: f32 = 5.0;
/// Sideways speeds of a wheel up to this (m/s) are driving; above it the car slides.
const SLIDE_FREE: f32 = 3.0;
/// The sideways speed beyond `SLIDE_FREE` that shakes the most (`SLIDE_MOST`).
const SLIDE_FULL: f32 = 12.0;
/// The most a slide shakes: a slide is no crash.
const SLIDE_MOST: f32 = 0.6;
/// The speed (m/s) at which the road rumbles fully (a car's top speed is about 60).
const ROAD_FULL_SPEED: f32 = 60.0;
/// The motors are set for this long each frame.
const HOLD: Duration = Duration::from_millis(150);
/// A gap between two frames longer than this starts anew (a pause, the next race).
const GAP: Duration = Duration::from_millis(250);

#[derive(Clone, Copy)]
struct State {
    velocity: [f32; 3],
    /// The last frame's acceleration (g).
    acceleration: [f32; 3],
    at: Instant,
    /// The jolt's shaking now (0...1).
    jolt: f32,
}

/// Per player (0, 1).
static STATE: Mutex<[Option<State>; 2]> = Mutex::new([None; 2]);

/// A choice of the road rumble: its name, the speed's share, slides felt.
struct Road {
    name: &'static str,
    speed: f32,
    slides: bool,
}

const ROAD: [Road; 5] = [
    Road {
        name: "Off",
        speed: 0.0,
        slides: false,
    },
    Road {
        name: "Light",
        speed: 0.0,
        slides: true,
    },
    Road {
        name: "Medium",
        speed: 0.25,
        slides: true,
    },
    Road {
        name: "High",
        speed: 0.5,
        slides: true,
    },
    Road {
        name: "Full",
        speed: 1.0,
        slides: true,
    },
];
const ROAD_DEFAULT: u32 = 1;
static ROAD_CHOICE: AtomicU32 = AtomicU32::new(u32::MAX);

fn road_choice() -> u32 {
    dword(
        &ROAD_CHOICE,
        "RoadRumble",
        |k| (k as usize) < ROAD.len(),
        ROAD_DEFAULT,
    )
}

/// F10 Controls: how much the road rumbles.
pub fn road_row() -> Row {
    Row::choice(
        "Pad: road rumble",
        "The small motor. Light: slides only. Medium to Full: also more and more with the speed. Crashes and bumps always",
        || {
            let names = ROAD.iter().map(|r| r.name.to_string()).collect();
            (names, road_choice() as usize)
        },
        |k| set_dword(&ROAD_CHOICE, "RoadRumble", k as u32),
    )
}

fn vector(a: u32) -> [f32; 3] {
    let m = mem();
    std::array::from_fn(|k| m.rd32(a + 4 * k as u32) as i32 as f32 / 65536.0)
}

/// The fastest a wheel moves sideways (m/s).
fn sideways(rec: u32) -> f32 {
    WHEELS
        .iter()
        .map(|&w| {
            let v = vector(rec + w + WHEEL_VELOCITY);
            let side = vector(rec + w + WHEEL_SIDEWAYS);
            (0..3).map(|k| v[k] * side[k]).sum::<f32>().abs()
        })
        .fold(0.0, f32::max)
}

/// A player's car was put back on the track: its velocity jumps, no jolt from that.
pub fn forget(player: u32) {
    if let Some(s) = STATE.lock().unwrap().get_mut(player as usize) {
        *s = None;
    }
}

/// The motors (weak, strong; 0...1) for a jolt's shaking, a slide's (0...1) and the speed.
fn motors(jolt: f32, slide: f32, speed: f32, road: &Road) -> (f32, f32) {
    let hum = if speed > 1.0 {
        (0.3 + 0.7 * (speed / ROAD_FULL_SPEED).min(1.0)) * road.speed
    } else {
        0.0
    };
    let slide = if road.slides { slide } else { 0.0 };
    (hum.max(slide).max(jolt), jolt)
}

/// How much a jolt of `g` shakes (0...1): a square root, so a bump is felt well.
fn shaking(g: f32) -> f32 {
    ((g - JOLT_FREE) / JOLT_FULL).clamp(0.0, 1.0).sqrt()
}

/// How much a wheel sliding sideways at `v` m/s shakes (0...1).
/// Growing slowly at first (to the power 1.5): a slight slide (5 m/s) 0.05, steering hard flat
/// out (8 m/s) 0.16, 15 m/s the most. Linear from 2 m/s to all at 8 was full power at the
/// slightest slide (the user).
fn sliding(v: f32) -> f32 {
    SLIDE_MOST * ((v - SLIDE_FREE) / SLIDE_FULL).clamp(0.0, 1.0).powf(1.5)
}

/// Each race frame of a player's car (`rec` its player record), `pad` the game's pad it drives
/// with (None: the keyboard, no motors).
pub fn frame(player: u32, rec: u32, pad: Option<u32>) {
    let slot = player as usize;
    if slot >= 2 {
        return;
    }
    let now = Instant::now();
    let v = vector(rec + VELOCITY);
    let step = mem().rd32(STEP);
    let mut states = STATE.lock().unwrap();
    let s = states[slot]
        .filter(|s| now - s.at < GAP && step > 0 && step <= STEP_MAX)
        .map_or(
            State {
                velocity: v,
                acceleration: [0.0; 3],
                at: now,
                jolt: 0.0,
            },
            |s| {
                let dt = step as f32 / UNITS_A_SECOND;
                let a: [f32; 3] = std::array::from_fn(|k| (v[k] - s.velocity[k]) / dt / 9.81);
                // the change of the acceleration: a corner's steady pull is no jolt
                let g = (0..3)
                    .map(|k| (a[k] - s.acceleration[k]).powi(2))
                    .sum::<f32>()
                    .sqrt();
                if dinput::pad_log_on() && g > 1.0 {
                    eprintln!("force: player {player} jolt {g:.1} g");
                }
                State {
                    velocity: v,
                    acceleration: a,
                    at: now,
                    jolt: (s.jolt - JOLT_FALL * dt).max(shaking(g)),
                }
            },
        );
    states[slot] = Some(s);
    drop(states);
    let Some(pad) = pad else {
        return;
    };
    let slide = sliding(sideways(rec));
    let speed = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    let (weak, strong) = motors(s.jolt, slide, speed, &ROAD[road_choice() as usize]);
    if dinput::pad_log_on() && weak > 0.0 {
        eprintln!(
            "force: player {player} jolt {:.2} slide {slide:.2}: weak {weak:.2} strong {strong:.2}",
            s.jolt
        );
    }
    let byte = |x: f32| (x * 255.0).round() as u8;
    dinput::rumble_for(pad as usize, byte(weak), byte(strong), HOLD);
}

#[cfg(test)]
mod tests {
    use super::{ROAD, motors, shaking, sliding};

    #[test]
    fn jolts() {
        // driving and cornering do not shake, a crash fully
        assert_eq!(shaking(1.5), 0.0);
        assert!(shaking(3.5) > 0.1 && shaking(3.5) < 0.3);
        assert!(shaking(6.4) > 0.3 && shaking(6.4) < 0.6);
        assert_eq!(shaking(95.0), 1.0);
    }

    #[test]
    fn slides() {
        assert_eq!(sliding(2.5), 0.0);
        assert!(sliding(5.0) < 0.1);
        assert!(sliding(8.0) > 0.1 && sliding(8.0) < 0.25);
        assert_eq!(sliding(20.0), 0.6);
    }

    #[test]
    fn road() {
        let [off, light, medium, ..] = &ROAD;
        // standing: nothing
        assert_eq!(motors(0.0, 0.0, 0.5, medium), (0.0, 0.0));
        // Light: nothing on a straight road flat out, a slide felt
        assert_eq!(motors(0.0, 0.0, 60.0, light), (0.0, 0.0));
        assert_eq!(motors(0.0, 0.5, 60.0, light), (0.5, 0.0));
        // Off: only jolts
        assert_eq!(motors(0.4, 0.8, 40.0, off), (0.4, 0.4));
        // flat out on Medium: a quarter
        assert_eq!(motors(0.0, 0.0, 60.0, medium), (0.25, 0.0));
    }
}
