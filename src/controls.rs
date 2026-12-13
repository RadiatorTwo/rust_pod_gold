//! The controls, set in our menu (F10, page Controls) and not in the game's: its controls
//! screen (Options, "Controls": a device for each player, then its buttons) did not work with
//! the pads and crashed, so its button does nothing (`no_controls_screen`). Which device a
//! player drives with is chosen by itself (pad.rs).
//!
//! The game has six actions (bits of a controller's state, 0x415fe4): accelerate 1, brake 16,
//! left 4, right 8, gear up 32, gear down 64. The keyboard's keys are the game's own
//! (DirectInput codes at 0x6567a0, Ubi.ini KeyboardAccelerate...): set here they go into the
//! running game and into Ubi.ini. The pad's are ours (registry, `PadAccelerate`...): any pad
//! button or a stick's direction, the triggers and sticks analog (steering by default the left
//! stick).
//!
//! One action is ours: the car put back on the track (issue #7), as the game does after a
//! fall or when the car lies on its roof (`RESET`).

use crate::options::{dword, set_dword};
use recomp::rt::{Cpu, call_original};
use recomp::ver::Us;
use std::sync::atomic::AtomicU32;
use win32::platform::dinput::{self, CONTROLS, Pad, STICK_CONTROLS, STICK_DIRECTIONS};
use win32::platform::mem;
use win32::platform::options::{self, Bound, Page, Row};

pub struct Action {
    /// its rows in the menu: the key's, the pad's
    key_row: &'static str,
    pad_row: &'static str,
    /// the controller state's bit
    pub bit: u32,
    /// the key's place in the game's keys (0x6567a0 + offset), its Ubi.ini name, its default
    /// (a DirectInput code, or where the language's default is: the gears' keys are letters)
    key: u32,
    ini: &'static str,
    key_default: KeyDefault,
    /// the pad control (`dinput::CONTROLS`): registry name, default, the cache
    pad: &'static str,
    pad_default: u32,
    cache: AtomicU32,
}

enum KeyDefault {
    Code(u8),
    At(Us),
}

const fn action(
    (key_row, pad_row): (&'static str, &'static str),
    bit: u32,
    key: u32,
    ini: &'static str,
    key_default: KeyDefault,
    pad: &'static str,
    pad_default: u32,
) -> Action {
    Action {
        key_row,
        pad_row,
        bit,
        key,
        ini,
        key_default,
        pad,
        pad_default,
        cache: AtomicU32::new(u32::MAX),
    }
}

/// our pad controls (`dinput::CONTROLS`)
const RT: u32 = 0;
const LT: u32 = 1;
const B: u32 = 2;
const A: u32 = 3;
const STICK_LEFT: u32 = STICK_CONTROLS;
const STICK_RIGHT: u32 = STICK_CONTROLS + 1;

pub static ACTIONS: [Action; 6] = [
    action(
        ("Keyboard: accelerate", "Pad: accelerate"),
        1,
        0,
        "KeyboardAccelerate",
        KeyDefault::Code(0xc8),
        "PadAccelerate",
        RT,
    ),
    action(
        ("Keyboard: brake", "Pad: brake"),
        16,
        1,
        "KeyBoardBrake",
        KeyDefault::Code(0xd0),
        "PadBrake",
        LT,
    ),
    action(
        ("Keyboard: left", "Pad: left"),
        4,
        2,
        "KeyboardLeft",
        KeyDefault::Code(0xcb),
        "PadLeft",
        STICK_LEFT,
    ),
    action(
        ("Keyboard: right", "Pad: right"),
        8,
        3,
        "KeyboardRight",
        KeyDefault::Code(0xcd),
        "PadRight",
        STICK_RIGHT,
    ),
    action(
        ("Keyboard: gear up", "Pad: gear up"),
        32,
        7,
        "KeyboardGearUp",
        KeyDefault::At(Us(0x58fc49)),
        "PadGearUp",
        A,
    ),
    action(
        ("Keyboard: gear down", "Pad: gear down"),
        64,
        8,
        "KeyboardGearDown",
        KeyDefault::At(Us(0x58fc4b)),
        "PadGearDown",
        B,
    ),
];
pub const ACCELERATE: usize = 0;
pub const BRAKE: usize = 1;
pub const LEFT_ACTION: usize = 2;
pub const RIGHT_ACTION: usize = 3;

/// Player 1's keys (DirectInput codes), read from Ubi.ini at the start (0x46d0b4..).
const KEYS: Us = Us(0x6567a0);

impl Action {
    /// The pad control for it.
    pub fn pad_control(&self) -> u32 {
        dword(
            &self.cache,
            self.pad,
            |c| c < STICK_CONTROLS + STICK_DIRECTIONS.len() as u32,
            self.pad_default,
        )
    }

    /// How far it is pressed on pad `p` (0...1, a trigger or stick analog).
    pub fn on_pad(&self, p: &Pad) -> f32 {
        match self.pad_control() {
            RT => p.triggers[0],
            LT => p.triggers[1],
            c if c >= STICK_CONTROLS => dead_zone(p.stick_direction(c - STICK_CONTROLS)),
            c => (p.buttons() >> c & 1) as f32,
        }
    }

    fn key(&self) -> u8 {
        mem().rd8(KEYS.at() + self.key)
    }

    fn set_key(&self, dik: u8) {
        mem().wr8(KEYS.at() + self.key, dik);
        crate::set_ubi_value(self.ini, &dik.to_string());
    }

    fn default_key(&self) -> u8 {
        match self.key_default {
            KeyDefault::Code(k) => k,
            KeyDefault::At(a) => mem().rd8(a.at()),
        }
    }
}

/// The stick's dead zone, a choice of the Controls page (`PadDeadZone`, in percent): a stick
/// inside it is at rest (a resting stick is rarely exactly 0). Zero for hall-effect sticks.
const DEAD_ZONES: [u32; 7] = [0, 3, 5, 8, 12, 16, 20];
const DEAD_ZONE_DEFAULT: u32 = 8;
static DEAD_ZONE: AtomicU32 = AtomicU32::new(u32::MAX);

fn dead_zone_percent() -> u32 {
    dword(
        &DEAD_ZONE,
        "PadDeadZone",
        |v| DEAD_ZONES.contains(&v),
        DEAD_ZONE_DEFAULT,
    )
}

/// A stick's value (0...1) less its dead zone.
pub fn dead_zone(v: f32) -> f32 {
    let dead = dead_zone_percent() as f32 / 100.0;
    ((v - dead) / (1.0 - dead)).max(0.0)
}

/// A pad control's name.
fn pad_name(c: u32) -> String {
    match c {
        11..=14 => format!("D-pad {}", CONTROLS[c as usize]),
        c if c >= STICK_CONTROLS => STICK_DIRECTIONS
            .get((c - STICK_CONTROLS) as usize)
            .unwrap_or(&"?")
            .to_string(),
        _ => CONTROLS.get(c as usize).unwrap_or(&"?").to_string(),
    }
}

/// Our action: the car put back on the track, by a key and a pad control of its own
/// (registry `KeyboardReset`, `PadReset`).
pub struct Reset {
    key: AtomicU32,
    pad: AtomicU32,
}

pub static RESET: Reset = Reset {
    key: AtomicU32::new(u32::MAX),
    pad: AtomicU32::new(u32::MAX),
};

/// DIK_BACK, our pad's Y
const RESET_KEY: u32 = 0x0e;
const RESET_PAD: u32 = 5;

impl Reset {
    fn key(&self) -> u8 {
        dword(&self.key, "KeyboardReset", |k| k < 256, RESET_KEY) as u8
    }

    fn pad_control(&self) -> u32 {
        dword(
            &self.pad,
            "PadReset",
            |c| c < STICK_CONTROLS + STICK_DIRECTIONS.len() as u32,
            RESET_PAD,
        )
    }

    /// Its key is held.
    pub fn on_keyboard(&self) -> bool {
        dinput::key_held(self.key())
    }

    /// Its control is pressed on pad `p`.
    pub fn on_pad(&self, p: &Pad) -> bool {
        match self.pad_control() {
            RT => p.triggers[0] > 0.5,
            LT => p.triggers[1] > 0.5,
            c if c >= STICK_CONTROLS => dead_zone(p.stick_direction(c - STICK_CONTROLS)) > 0.5,
            c => p.buttons() >> c & 1 != 0,
        }
    }
}

/// The page Controls: the keyboard's keys, the pad's controls.
pub fn page() -> Page {
    let mut rows = Vec::new();
    for a in &ACTIONS {
        rows.push(
            Row::bind(
                a.key_row,
                "The key for it (Enter, then the key. Delete: the default)",
                move || dinput::dik_name(a.key()),
                move |b| {
                    if let Bound::Key(k) = b {
                        a.set_key(k)
                    }
                },
                move || a.set_key(a.default_key()),
            )
            .run_only(),
        );
    }
    for a in &ACTIONS {
        rows.push(
            Row::bind(
                a.pad_row,
                "The pad control for it (Enter, then a button or a stick's direction. Delete: the default)",
                move || pad_name(a.pad_control()),
                move |b| {
                    if let Bound::Pad(c) = b {
                        set_dword(&a.cache, a.pad, c)
                    }
                },
                move || set_dword(&a.cache, a.pad, a.pad_default),
            )
            .run_only(),
        );
    }
    let r = &RESET;
    rows.push(
        Row::bind(
            "Keyboard: reset car",
            "Puts the car back on the track (Enter, then the key. Delete: the default)",
            move || dinput::dik_name(r.key()),
            move |b| {
                if let Bound::Key(k) = b {
                    set_dword(&r.key, "KeyboardReset", k as u32)
                }
            },
            move || set_dword(&r.key, "KeyboardReset", RESET_KEY),
        )
        .run_only(),
    );
    rows.push(
        Row::bind(
            "Pad: reset car",
            "Puts the car back on the track (Enter, then a button or a stick's direction. Delete: the default)",
            move || pad_name(r.pad_control()),
            move |b| {
                if let Bound::Pad(c) = b {
                    set_dword(&r.pad, "PadReset", c)
                }
            },
            move || set_dword(&r.pad, "PadReset", RESET_PAD),
        )
        .run_only(),
    );
    rows.push(Row::on_off(
        "Pad: stick pedals",
        "Gas and brake with the left stick too (up, down)",
        || crate::pad::STICK_PEDALS.get(),
        |on| crate::pad::STICK_PEDALS.set(on),
    ));
    rows.push(Row::choice(
        "Pad: dead zone",
        "Stick travel ignored around the middle. 0 for hall-effect sticks",
        || {
            let cur = DEAD_ZONES.iter().position(|&v| v == dead_zone_percent());
            (
                DEAD_ZONES.iter().map(|v| format!("{v}%")).collect(),
                cur.unwrap_or(0),
            )
        },
        |k| set_dword(&DEAD_ZONE, "PadDeadZone", DEAD_ZONES[k]),
    ));
    rows.extend([
        options::vibration(0),
        options::vibration(1),
        crate::force::road_row(),
        options::player_pad(0),
        options::player_pad(1),
        options::swap_pads(),
        options::steam_input(),
    ]);
    Page {
        title: "Controls",
        rows,
    }
}

/// A switch of the menus' screen (0x42a820, eax the new one, then in [0x4fcb44]). Screen n's
/// record is at [0x4fca1c + 4 * n], its button k at [record + 0x54 + 4 * k]. A button: +0x70 1
/// when it can be pressed, +0x74 0xb when it leads to another screen, +0x84 which.
pub const SET_SCREEN: Us = Us(0x42a820);
const SCREENS: Us = Us(0x4fca1c);
const SCREEN: Us = Us(0x4fcb44);
/// the options screen, its buttons (16 seen), and the controls screen its "Controls" leads to
const OPTIONS_SCREEN: u32 = 10;
const OPTIONS_BUTTONS: u32 = 16;
const CONTROLS_SCREEN: u32 = 11;

pub fn set_screen(c: &mut Cpu) {
    call_original(c, SET_SCREEN.at());
    let m = mem();
    if m.rd32(SCREEN.at()) != OPTIONS_SCREEN {
        return;
    }
    // the button to the controls screen does nothing
    let screen = m.rd32(SCREENS.at() + 4 * OPTIONS_SCREEN);
    for k in 0..OPTIONS_BUTTONS {
        let b = m.rd32(screen + 0x54 + 4 * k);
        if b != 0 && m.rd32(b + 0x74) == 0xb && m.rd32(b + 0x84) == CONTROLS_SCREEN {
            m.wr32(b + 0x70, 0);
        }
    }
}

/// The gear bits of pad `p` (as the keyboard gives them, 0x46a148).
pub fn pad_gear_bits(p: &Pad) -> u32 {
    ACTIONS[4..]
        .iter()
        .filter(|a| a.on_pad(p) > 0.5)
        .fold(0, |bits, a| bits | a.bit)
}

/// All action bits.
pub const ALL_BITS: u32 = 1 | 4 | 8 | 16 | 32 | 64;
