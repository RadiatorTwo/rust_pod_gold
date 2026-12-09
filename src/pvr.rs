//! The PowerVR build (WPODPVR.EXE): its own hooks, by its own addresses (another compiler, no
//! address map to the 3dfx build).
//!
//! The time step (0x4895f0) is the 3dfx build's (0x4b0554): timeGetTime's difference since the
//! last frame in 1/65 ms into [0x7fe100], at least 700 (10.8 ms) and at most 30000, the
//! difference added to the game clock [0x7adf98] and to [0x4d3be0]. Above ~93 frames a second
//! the game ran faster than real time, and unevenly. In a race (its loop, 0x467b20, calls it at
//! 0x467d5a) the logic runs at a fixed rate: steps of 722 or 723 (90 a second), the frame
//! waiting for its time. The board's lists are drawn in the frame, so there are no pictures in
//! between. Elsewhere (menus, videos) the step is the time since the last frame, at least 1 ms.

use recomp::rt::{Cpu, ESP, Hook, call_original};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use win32::platform::mem;

const FRAME_TIME_STEP: u32 = 0x4895f0;
/// The race loop's call of the time step returns here.
const RACE_STEP_RETURN: u32 = 0x467d5f;
const TIME_STEP: u32 = 0x7fe100;
const GAME_CLOCK: u32 = 0x7adf98;
/// A second clock the time step keeps (the countdown's).
const CLOCK_2: u32 = 0x4d3be0;

/// The game's time unit: 1/65 ms.
const UNITS_A_SECOND: u64 = 65_000;
/// Race logic frames a second (as the 3dfx build's most).
const RACE_RATE: u64 = 90;
/// The game's largest step (461 ms).
const STEP_MAX_MS: i64 = 30000 / 65;

pub fn hooks() -> Vec<(u32, Hook)> {
    use crate::pad;
    vec![
        (FRAME_TIME_STEP, frame_time_step),
        (pad::PVR_PLAYER_CONTROLS, pad::pvr_player_controls),
        (pad::PVR_STEERING, pad::pvr_steering),
        (pad::PVR_GAS, pad::pvr_gas),
        (pad::PVR_BRAKES, pad::pvr_brakes),
    ]
}

/// The race's clock: when its frame 0 was and the last frame's number.
static RACE: Mutex<Option<(Instant, u64)>> = Mutex::new(None);
/// Outside a race: the last frame's time and the rest (ns) the steps have not yet given.
static STEP: Mutex<Option<(Instant, i64)>> = Mutex::new(None);

fn frame_time_step(c: &mut Cpu) {
    let m = mem();
    let race = m.rd32(c.r[ESP]) == RACE_STEP_RETURN;
    let (clock, clock2) = (m.rd32(GAME_CLOCK), m.rd32(CLOCK_2));
    call_original(c, FRAME_TIME_STEP);
    let step = if race {
        race_step()
    } else {
        *RACE.lock().unwrap() = None;
        match other_step() {
            Some(s) => s,
            // the first frame keeps the game's own step
            None => return,
        }
    };
    m.wr32(TIME_STEP, step);
    m.wr32(GAME_CLOCK, clock.wrapping_add(step));
    m.wr32(CLOCK_2, clock2.wrapping_add(step));
}

/// The race's next frame: waits for its time, gives its step (722 or 723).
fn race_step() -> u32 {
    let period = Duration::from_nanos(1_000_000_000 / RACE_RATE);
    let mut r = RACE.lock().unwrap();
    let now = Instant::now();
    let (start, n) = match *r {
        // more than a few frames late (loading, a pause): the clock starts anew
        Some((start, n)) if now < start + period * (n as u32 + 6) => (start, n + 1),
        _ => (now, 0),
    };
    *r = Some((start, n));
    drop(r);
    let due = start + period * n as u32;
    let wait = due.saturating_duration_since(Instant::now());
    if !wait.is_zero() {
        std::thread::sleep(wait);
    }
    let units = |n: u64| n * UNITS_A_SECOND / RACE_RATE;
    (units(n + 1) - units(n)) as u32
}

/// The step outside a race: the time since the last frame, whole ms, the rest carried.
fn other_step() -> Option<u32> {
    let now = Instant::now();
    let mut s = STEP.lock().unwrap();
    let (last, rest) = s.replace((now, 0))?;
    let ns = (now - last).as_nanos() as i64 + rest;
    let ms = (ns / 1_000_000).clamp(1, STEP_MAX_MS);
    let rest = if ms == STEP_MAX_MS {
        0
    } else {
        (ns - ms * 1_000_000).max(-1_000_000)
    };
    *s = Some((now, rest));
    Some((ms * 65) as u32)
}
