//! The gamepad. POD reads joysticks through winmm (joyGetPosEx, the framework's pads): as
//! "Wheel" (the game's options, Ubi.ini Player1Device) it steers with X and takes gas and brake
//! from Y, both analog (0x415ad0, 0x418098). The left stick steers; the triggers are the pedals
//! (RT gas, LT brake) on Y, together with the stick's Y. The buttons are the game's own
//! assignment (Ubi.ini Player1Wheel, its control options).
//!
//! In the menus (they work with the keyboard) the D-pad or the left stick are the arrow keys,
//! A is Enter, B Escape and Start Enter; in a race Start pauses (Escape).

use recomp::rt::{Cpu, call_original};
use recomp::ver::Us;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use win32::PadStart;
use win32::platform::dinput::Pad;

/// The stick inside this is the centre (a resting stick is rarely exactly 0).
const DEAD_ZONE: f32 = 0.08;

fn dead_zone(v: f32) -> f32 {
    if v.abs() <= DEAD_ZONE {
        0.0
    } else {
        v.signum() * (v.abs() - DEAD_ZONE) / (1.0 - DEAD_ZONE)
    }
}

/// joyGetPosEx's axes: X the left stick, Y the stick's Y with gas (RT, up) and brake (LT, down).
pub fn joystick_axes(p: &Pad) -> [f32; 6] {
    let y = dead_zone(p.stick[1]) - p.triggers[0] + p.triggers[1];
    [dead_zone(p.stick[0]), y.clamp(-1.0, 1.0), 0.0, 0.0, 0.0, 0.0]
}

/// The steering of a player's car (0x415f98: by its controller, keyboard or joystick), called
/// every frame of a race, not in the menus or the pause menu.
pub const STEERING: Us = Us(0x415f98);

/// When the steering last ran.
static LAST_RACE_FRAME: Mutex<Option<Instant>> = Mutex::new(None);

pub fn steering(c: &mut Cpu) {
    *LAST_RACE_FRAME.lock().unwrap() = Some(Instant::now());
    call_original(c, STEERING.at());
}

/// A race runs (not paused): the steering ran in the last quarter second.
fn racing() -> bool {
    LAST_RACE_FRAME
        .lock()
        .unwrap()
        .is_some_and(|t| t.elapsed() < Duration::from_millis(250))
}

/// The pad in the menus (`win32::Game::pad_keys`): D-pad (or stick) as arrows, A Enter, B Escape.
pub fn keys() -> &'static [(u32, &'static str)] {
    const MENU: [(u32, &str); 6] = [
        (11, "Up"),
        (12, "Down"),
        (13, "Left"),
        (14, "Right"),
        (3, "Enter"),
        (2, "Escape"),
    ];
    if racing() { &[] } else { &MENU }
}

/// Start: Escape in a race (the pause menu), Enter in the menus.
pub fn start() -> PadStart {
    if racing() {
        PadStart::Escape
    } else {
        PadStart::Enter
    }
}
