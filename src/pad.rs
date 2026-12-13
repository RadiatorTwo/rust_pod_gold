//! The gamepad. POD reads joysticks through winmm (joyGetPosEx, the framework's pads), but a
//! pad drives as the keyboard does, through the action bits (accelerate 1, brake 16, left 4,
//! right 8, gears 32 and 64) from the controls of our menu (controls.rs: the left stick, RT and
//! LT by default). With keys the game ramps steering, gas and brake up while they are held
//! (and limits the steering by the speed); the analog kinds (a "Wheel": 0x415ad0, 0x418098,
//! 0x418a24's other half) set them at once, from the axis, which with a thumb on a stick or a
//! trigger is far too abrupt. So a pad keeps the keys' ramps and how far it is pressed only
//! limits how far they go: the car's full lock (+0x484), full gas (+0x514) and full brake
//! (+0x548) are scaled for the calls of a pad player's car (`limited`).
//!
//! Nothing has to be set for it (`player_controls`): on one screen the player drives with what
//! was used last, the pad or the keyboard, and every connected pad drives (`split_race`,
//! `win32::Game::pads_as_one`: a second "gamepad" that is none, such as Steam's virtual pad,
//! cannot take the real one's place; issue #13). In a split screen race with two pads each
//! player has one, with one pad player 1 has the keyboard and player 2 the pad; F10 Controls
//! chooses a player's pad (`split_pad`).
//!
//! In the menus (they work with the keyboard) the D-pad or the left stick are the arrow keys,
//! A is Enter, B Escape and Start Enter; in a race Start pauses (Escape). The joystick's axes
//! are always at rest: the game's lists move with its Y (the triggers moved the selection).
//!
//! The PowerVR build (`crate::pvr`) has the same functions, compiled by MSVC: arguments on the
//! stack, the joystick records 3 bytes longer before the pedals (the kind a dword). Its hooks
//! are the `pvr_` ones; its split screen and the car reset are not done yet.

use crate::controls::{
    ACCELERATE, ACTIONS, ALL_BITS, BRAKE, LEFT_ACTION, RESET, RIGHT_ACTION, dead_zone,
};
use recomp::rt::{Cpu, ESP, call_original};
use recomp::ver::Us;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use win32::PadStart;
use win32::platform::dinput::{self, Pad};
use win32::platform::setting::Setting;
use win32::platform::{guest_call, mem};

/// Gas and brake also with the left stick's Y (F10, Controls), off by default.
pub static STICK_PEDALS: Setting = Setting::new("StickPedals", "STICK_PEDALS", false);

/// The stick's curve: steering = how far it is pushed to this power (half pushed: a third),
/// finer near the centre.
const STEERING_CURVE: f32 = 1.5;

/// What a pad player's car gets in a race frame: the action bits and how far (0...1) the
/// steering (negative: left), gas and brake go.
#[derive(Clone, Copy)]
struct Drive {
    car: u32,
    bits: u32,
    steer: f32,
    gas: f32,
    brake: f32,
}

impl Drive {
    fn of(car: u32, p: &Pad) -> Drive {
        let x = (ACTIONS[RIGHT_ACTION].on_pad(p) - ACTIONS[LEFT_ACTION].on_pad(p)).clamp(-1.0, 1.0);
        let steer = x.signum() * x.abs().powf(STEERING_CURVE);
        let mut gas = ACTIONS[ACCELERATE].on_pad(p);
        let mut brake = ACTIONS[BRAKE].on_pad(p);
        if STICK_PEDALS.get() {
            gas = gas.max(dead_zone(p.stick_direction(2)));
            brake = brake.max(dead_zone(p.stick_direction(3)));
        }
        // (a trigger at rest is rarely exactly 0)
        let (gas, brake) = (pedal(gas), pedal(brake));
        let on = [
            (ACCELERATE, gas > 0.0),
            (BRAKE, brake > 0.0),
            (LEFT_ACTION, steer < 0.0),
            (RIGHT_ACTION, steer > 0.0),
        ];
        let mut bits = crate::controls::pad_gear_bits(p);
        for (k, held) in on {
            if held {
                bits |= ACTIONS[k].bit;
            }
        }
        Drive {
            car,
            bits,
            steer: steer.abs(),
            gas,
            brake,
        }
    }
}

fn pedal(v: f32) -> f32 {
    if v < 0.03 { 0.0 } else { v }
}

/// The pad players' (player 1, 2) drives, None: on the keyboard.
static DRIVES: Mutex<[Option<Drive>; 2]> = Mutex::new([None; 2]);

fn drive_of(car: u32) -> Option<Drive> {
    DRIVES
        .lock()
        .unwrap()
        .iter()
        .flatten()
        .find(|d| d.car == car)
        .copied()
}

/// Run the game's function `f` for a car with its limit at `field` scaled by `part` (0...1;
/// at 0 the action is not held and the limit not needed).
fn limited(c: &mut Cpu, f: u32, field: u32, part: f32) {
    let m = mem();
    let full = m.rd32(field) as i32;
    let scaled = part > 0.0 && part < 1.0;
    if scaled {
        m.wr32(field, ((full as f32 * part) as i32).max(1) as u32);
    }
    call_original(c, f);
    if scaled {
        m.wr32(field, full as u32);
    }
}

/// joyGetPosEx's axes: always at rest (a pad drives through the action bits).
pub fn joystick_axes(_n: u32, _p: &Pad) -> [f32; 6] {
    [0.0; 6]
}

/// The steering of a player's car (0x415f98: eax the car, ebx the joystick record, edx the
/// action bits, ecx the controller; for the keyboard 0x415cac), called every frame of a race,
/// not in the menus or the pause menu.
pub const STEERING: Us = Us(0x415f98);

/// When the steering last ran.
static LAST_RACE_FRAME: Mutex<Option<Instant>> = Mutex::new(None);

pub fn steering(c: &mut Cpu) {
    let (car, bits, controller) = (c.r[0], c.r[2], c.r[1]);
    let (bits, part) = steer(car, bits, controller);
    c.r[2] = bits;
    limited(c, STEERING.at(), car + 0x484, part);
}

/// The PowerVR build's steering (0x4027b0: the car, the action bits, the joystick record's
/// number on the stack), called by its player controls (0x402800) after it stored the bits.
pub const PVR_STEERING: u32 = 0x4027b0;

pub fn pvr_steering(c: &mut Cpu) {
    let m = mem();
    let esp = c.r[ESP];
    let (car, bits) = (m.rd32(esp + 4), m.rd32(esp + 8));
    let controller = *PVR_CONTROLLER.lock().unwrap();
    let (bits, part) = steer(car, bits, controller);
    m.wr32(esp + 8, bits);
    limited(c, PVR_STEERING, car + 0x484, part);
}

/// Before a build's steering for `car`: the action bits it must be given (a pad's put into
/// `bits`, and into the controller's +0x34) and how much of its lock it may use. The caller
/// hands the bits to the game's function before it runs it.
fn steer(car: u32, bits: u32, controller: u32) -> (u32, f32) {
    *LAST_RACE_FRAME.lock().unwrap() = Some(Instant::now());
    let lock = speed_lock(car);
    let Some(d) = drive_of(car) else {
        return (bits, lock);
    };
    // the pad's action bits from our controls, not from the game's table for its buttons
    let bits = bits & !ALL_BITS | d.bits;
    if controller != 0 {
        mem().wr32(controller + 0x34, bits);
    }
    (bits, d.steer * lock)
}

/// Steering limited by the speed (F10, Advanced), off by default.
pub static SPEED_STEERING: Setting = Setting::new("SpeedSteering", "SPEED_STEERING", false);

/// The speed at which the full lock is halved (a car's top speed is about 60).
const HALF_LOCK_SPEED: f32 = 40.0;

/// How much of the full lock a car may use at its speed (0...1). The game's lock is the same at
/// every speed, so the faster the car, the sharper the same stick or key turns it.
fn speed_lock(car: u32) -> f32 {
    if !SPEED_STEERING.get() {
        return 1.0;
    }
    let m = mem();
    // the car's velocity (+0x294, 16.16)
    let v = |o: u32| m.rd32(car + 0x294 + o) as i32 as f32 / 65536.0;
    let speed = (v(0).powi(2) + v(4).powi(2) + v(8).powi(2)).sqrt();
    1.0 / (1.0 + speed / HALF_LOCK_SPEED)
}

/// A car's gas (0x418068: eax the car, edx its joystick record, bl the action bits), every
/// frame of a race for every car: held, it rises by +0x518 per second up to below +0x514.
pub const GAS: Us = Us(0x418068);

pub fn gas(c: &mut Cpu) {
    pedal_call(c, GAS.at(), c.r[0], 0x514, |d| d.gas);
}

/// The PowerVR build's gas (0x4045b0: the car, the joystick record's number, the bits).
pub const PVR_GAS: u32 = 0x4045b0;

pub fn pvr_gas(c: &mut Cpu) {
    let car = mem().rd32(c.r[ESP] + 4);
    pedal_call(c, PVR_GAS, car, 0x514, |d| d.gas);
}

/// Runs a build's pedal `f` for `car`, a pad's limit at `field` scaled by how far it is pressed.
fn pedal_call(c: &mut Cpu, f: u32, car: u32, field: u32, part: fn(&Drive) -> f32) {
    match drive_of(car) {
        Some(d) => limited(c, f, car + field, part(&d)),
        None => call_original(c, f),
    }
}

/// A car's brakes (0x418a24: eax the car, ebx its joystick record, ecx the action bits):
/// held, the force rises with the time held (+0x52c * +0x544) up to below +0x548.
pub const BRAKES: Us = Us(0x418a24);

pub fn brakes(c: &mut Cpu) {
    pedal_call(c, BRAKES.at(), c.r[0], 0x548, |d| d.brake);
}

/// The PowerVR build's brakes (0x404d00: the car, a record, the joystick record's number, the
/// bits).
pub const PVR_BRAKES: u32 = 0x404d00;

pub fn pvr_brakes(c: &mut Cpu) {
    let car = mem().rd32(c.r[ESP] + 4);
    pedal_call(c, PVR_BRAKES, car, 0x548, |d| d.brake);
}

/// The joysticks' records: 0x34 bytes each from 0x655fec, joystick n's state read into the
/// one n (0x47bfd4). +0x2c the kind (0 Keyboard, 1 Pad, 2 Wheel, 3 Joystick), +0x2d present,
/// +0x30 which pedals come from the axes (0x418084, 0x418a53). The game sets these at a race's
/// start from the assignment (0x46a080); here they are set every frame: the keyboard's.
const JOYSTICKS: Us = Us(0x655fec);
const KEYBOARD: u8 = 0;
/// The cars' records (0xb0 each): the players' cars first.
const CARS: Us = Us(0x669440);

/// A player's controls in a race frame (0x415fe4, the human car's control function; eax its
/// controller, the player's car record: +0 the car, +0x40 the joystick record it reads).
pub const PLAYER_CONTROLS: Us = Us(0x415fe4);

pub fn player_controls(c: &mut Cpu) {
    let controller = c.r[0];
    let split = crate::frames::views() == 2;
    controls(c, controller, CARS.at(), JOYSTICKS.at(), &KINDS_3DFX, split);
    call_original(c, PLAYER_CONTROLS.at());
}

/// Where a joystick record holds its kind (and how long it is) and its pedals from the axes.
struct Kinds {
    kind: u32,
    kind_dword: bool,
    pedals: u32,
}

const KINDS_3DFX: Kinds = Kinds {
    kind: 0x2c,
    kind_dword: false,
    pedals: 0x30,
};
const KINDS_PVR: Kinds = Kinds {
    kind: 0x2c,
    kind_dword: true,
    pedals: 0x33,
};

/// The PowerVR build's player controls (0x402800: the controller on the stack), its cars'
/// controllers from 0x7fc7b0 (0xb0 each), its joystick records from 0x7fdd48 (0x34 each).
pub const PVR_PLAYER_CONTROLS: u32 = 0x402800;
const PVR_CARS: u32 = 0x7fc7b0;
const PVR_JOYSTICKS: u32 = 0x7fdd48;

/// The controller whose controls run (for the PowerVR build's steering, which is not given it).
static PVR_CONTROLLER: Mutex<u32> = Mutex::new(0);

pub fn pvr_player_controls(c: &mut Cpu) {
    let controller = mem().rd32(c.r[ESP] + 4);
    *PVR_CONTROLLER.lock().unwrap() = controller;
    controls(c, controller, PVR_CARS, PVR_JOYSTICKS, &KINDS_PVR, false);
    call_original(c, PVR_PLAYER_CONTROLS);
    *PVR_CONTROLLER.lock().unwrap() = 0;
}

/// Before a player's controls: which pad drives (`DRIVES`), the joystick record set to the
/// keyboard's, the car reset.
fn controls(c: &mut Cpu, controller: u32, cars: u32, joysticks: u32, k: &Kinds, split: bool) {
    let m = mem();
    let player = controller.wrapping_sub(cars) / 0xb0;
    // the pad the player drives with, None: the keyboard
    let pad = if split {
        split_pad(player)
    } else {
        pad_in_hand().then_some(0)
    };
    // a pad player's joystick record is its pad's, a keyboard player's in split screen the
    // other one
    let n = match pad {
        Some(n) => n,
        None if split => 1 - split_pad(1 - player.min(1)).unwrap_or(player.min(1)),
        None => m.rd32(controller + 0x40),
    };
    let j = joysticks + 0x34 * n;
    m.wr32(controller + 0x40, n);
    if k.kind_dword {
        m.wr32(j + k.kind, KEYBOARD as u32);
    } else {
        m.wr8(j + k.kind, KEYBOARD);
    }
    m.wr8(j + k.pedals, 0);
    // force feedback (3dfx build only)
    if !k.kind_dword {
        crate::force::frame(player, m.rd32(controller), pad);
    }
    let drive = pad
        .and_then(dinput::player_pad)
        .map(|p| Drive::of(m.rd32(controller), &p));
    if let Some(slot) = DRIVES.lock().unwrap().get_mut(player as usize) {
        *slot = drive;
    }
    let reset = match pad {
        Some(n) => dinput::player_pad(n).is_some_and(|p| RESET.on_pad(&p)),
        None => RESET.on_keyboard(),
    };
    if let Some(held) = RESET_HELD.get(player as usize) {
        // once per press (not in the PowerVR build: its reset is not known yet)
        if reset && !held.swap(true, Ordering::Relaxed) {
            if !k.kind_dword {
                reset_car(c, m.rd32(controller));
                crate::force::forget(player);
            }
        } else if !reset {
            held.store(false, Ordering::Relaxed);
        }
    }
}

/// The reset's control held in the last frame, per player.
static RESET_HELD: [AtomicBool; 2] = [AtomicBool::new(false), AtomicBool::new(false)];

/// The game puts a car back on the track: the middle of the track's polygon it was last on
/// (+0x30 the sector, +0x34 the polygon), the camera too for the player looked at. It does so
/// when a car falls 10 below its sector (0x4179e0) or lies on its roof for a while (0x415a1c).
const CAR_RESET: Us = Us(0x415770);

/// Put a player's car (its record, 0x6656a0 + 0x558 * player) back on the track (issue #7).
fn reset_car(c: &mut Cpu, car: u32) {
    if mem().rd32(car + 0x30) == 0 {
        return;
    }
    let saved = c.r;
    c.r[0] = car;
    guest_call(c, CAR_RESET.at(), &[]);
    c.r = saved;
}

/// In a split screen race the pad (`dinput::player_pad` n) player p drives with: with two pads
/// each player their own; a single one player 2's, player 1 has the keyboard, unless a pad
/// was chosen for a player in F10 (then the one chosen).
fn split_pad(player: u32) -> Option<u32> {
    let has = |n| dinput::player_pad(n).is_some();
    split_pad_of(player.min(1), [has(0), has(1)], dinput::pads_chosen())
}

fn split_pad_of(player: u32, has: [bool; 2], chosen: bool) -> Option<u32> {
    match has {
        [true, true] => Some(player),
        [true, false] if !chosen => (player == 1).then_some(0),
        _ => has[player as usize].then_some(player),
    }
}

/// A split screen race runs: each player has their own pad (`win32::Game::pads_as_one` off).
pub fn split_race() -> bool {
    crate::frames::views() == 2 && racing()
}

/// The pad was used after the keyboard (and is still there).
fn pad_in_hand() -> bool {
    use win32::platform::window;
    let pad = dinput::pad_used();
    pad != 0 && pad >= window::keyboard_used() && dinput::player_pad(0).is_some()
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

#[cfg(test)]
mod tests {
    use super::split_pad_of;

    #[test]
    fn split_screen_pads() {
        // two pads: each player their own
        assert_eq!(split_pad_of(0, [true, true], false), Some(0));
        assert_eq!(split_pad_of(1, [true, true], false), Some(1));
        // one pad, nothing chosen: player 2's, player 1 on the keyboard
        assert_eq!(split_pad_of(0, [true, false], false), None);
        assert_eq!(split_pad_of(1, [true, false], false), Some(0));
        // one pad chosen for player 1 (or player 2 set to none)
        assert_eq!(split_pad_of(0, [true, false], true), Some(0));
        assert_eq!(split_pad_of(1, [true, false], true), None);
        // one pad chosen for player 2
        assert_eq!(split_pad_of(0, [false, true], true), None);
        assert_eq!(split_pad_of(1, [false, true], true), Some(1));
        assert_eq!(split_pad_of(1, [false, false], false), None);
    }
}
