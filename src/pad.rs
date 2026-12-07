//! The gamepad. POD reads joysticks through winmm (joyGetPosEx, the framework's pads): as
//! "Wheel" (the game's options, Ubi.ini Player1Device) it steers with X and takes gas and brake
//! from Y, both analog (0x415ad0, 0x418098). The left stick steers; the triggers are the pedals
//! (RT gas, LT brake) on Y, the stick's Y too when the setting `StickPedals` is on (F10). The
//! buttons are the game's own assignment (Ubi.ini Player1Wheel, its control options), shown
//! with the pad's names (`control_name`).
//!
//! In the menus (they work with the keyboard) the D-pad or the left stick are the arrow keys,
//! A is Enter, B Escape and Start Enter; in a race Start pauses (Escape). Outside a race the
//! axes are at rest: the game's lists move with the joystick's Y (the triggers moved the
//! selection); the buttons stay, so they can be assigned.

use recomp::rt::{Cpu, call_original};
use recomp::ver::Us;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use win32::PadStart;
use win32::platform::dinput::Pad;
use win32::platform::setting::Setting;

/// The stick inside this is the centre (a resting stick is rarely exactly 0).
const DEAD_ZONE: f32 = 0.08;

fn dead_zone(v: f32) -> f32 {
    if v.abs() <= DEAD_ZONE {
        0.0
    } else {
        v.signum() * (v.abs() - DEAD_ZONE) / (1.0 - DEAD_ZONE)
    }
}

/// Gas and brake also with the left stick's Y (F10, Gameplay), off by default.
pub static STICK_PEDALS: Setting = Setting::new("StickPedals", "STICK_PEDALS", false);

/// joyGetPosEx's axes: in a race X the left stick, Y gas (RT, up) and brake (LT, down), with
/// the stick's Y if chosen; outside a race at rest.
pub fn joystick_axes(p: &Pad) -> [f32; 6] {
    if !racing() {
        return [0.0; 6];
    }
    let mut y = p.triggers[1] - p.triggers[0];
    if STICK_PEDALS.get() {
        y += dead_zone(p.stick[1]);
    }
    [dead_zone(p.stick[0]), y.clamp(-1.0, 1.0), 0.0, 0.0, 0.0, 0.0]
}

/// The controls screen's name for a joystick control (0x43a41c: row, control): 2 and 3 are
/// Y up and down (the game shows the keyboard's "Up" and "Down"), 4... the buttons ("Button
/// n"). Here the pad's names; the framework's winmm buttons are A B X Y LB RB Back Start L3 R3.
pub const CONTROL_NAME: Us = Us(0x43a41c);
/// the controls screen's rows: [[0x4fca1c + screen * 4] + 0x54 + row * 4] + 0x10 is the text
const SCREENS: Us = Us(0x4fca1c);
const SCREEN: Us = Us(0x4fcb44);

pub fn control_name(c: &mut Cpu) {
    let (row, control) = (c.r[0], c.r[2]);
    call_original(c, CONTROL_NAME.at());
    const BUTTONS: [&str; 10] = ["A", "B", "X", "Y", "LB", "RB", "Back", "Start", "L3", "R3"];
    let stick = STICK_PEDALS.get();
    let name = match control {
        2 if stick => "RT/Up",
        2 => "RT",
        3 if stick => "LT/Down",
        3 => "LT",
        n @ 4.. => match BUTTONS.get(n as usize - 4) {
            Some(b) => b,
            None => return,
        },
        _ => return,
    };
    let m = win32::platform::mem();
    let screen = m.rd32(SCREENS.at() + 4 * m.rd32(SCREEN.at()));
    let text = m.rd32(screen + 0x54 + 4 * row) + 0x10;
    win32::platform::put_cstr(text, name, 12);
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

/// The analog flags of both joysticks (0x46a080, at a race's start): per joystick (0x34 bytes
/// from 0x655fec; +0x2c its kind: 1 Pad, 2 Wheel, 3 Joystick) the byte +0x30 says which
/// controls come from its axes: 1 and 2 steering, 4 and 8 gas and brake (0x418a53, 0x418084).
/// They follow the first two values of the player's assignment (Ubi.ini Player1Wheel, ...):
/// the first 16 gives 1, else the second 16 gives 2; the first 1 gives 4, else the second 1
/// gives 8. For a Joystick the game adds these bits, for a Wheel it ANDs them into the byte it
/// has just set to 0: a Wheel never had analog steering, gas or brake (issue #6; the
/// controls screen set the byte by itself until the next race).
pub const ANALOG_FLAGS: Us = Us(0x46a080);
/// Player 1's joystick (Ubi.ini Player1DeviceNumber: 1 the first, 2 the second)
const PLAYER1_JOYSTICK: Us = Us(0x500f80);
/// the Wheel assignments: player 1's, the other player's (their values from +8)
const WHEEL_P1: Us = Us(0x5010a8);
const WHEEL_OTHER: Us = Us(0x501258);

pub fn analog_flags(c: &mut Cpu) {
    let joysticks = c.r[0];
    call_original(c, ANALOG_FLAGS.at());
    let m = win32::platform::mem();
    let player1 = m.rd32(PLAYER1_JOYSTICK.at()).wrapping_sub(1);
    for k in 0..2 {
        let j = joysticks + 0x34 * k;
        if m.rd8(j + 0x2c) != 2 {
            continue;
        }
        let table = if k == player1 { WHEEL_P1 } else { WHEEL_OTHER }.at();
        let (first, second) = (m.rd32(table + 8), m.rd32(table + 0xc));
        let mut flags = 0;
        if first == 16 {
            flags |= 1;
        } else if second == 16 {
            flags |= 2;
        }
        if first == 1 {
            flags |= 4;
        } else if second == 1 {
            flags |= 8;
        }
        m.wr8(j + 0x30, flags);
    }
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
