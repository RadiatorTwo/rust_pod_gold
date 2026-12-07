//! The race's HUD (issue #1: the 4:3 middle was crowded): in a wide frame its parts in the
//! frame's corners, and each part shown or hidden (F10, page HUD).
//!
//! The HUD is made of widgets (0x471fc0, every picture): slots with a kind ([0x5a9888 + 4 *
//! slot]) and a place; the kinds are a table of 16-byte entries at 0x5a5ed8 (filled by
//! 0x4723ff.., 17 kinds), whose +0xc is the drawing function: eax the slot, edx the view, ebx
//! x and ecx y (the screen's pixels, 640x480). A widget left of the middle is drawn into the
//! frame's left 4:3 part (`View::Hud(0.0)`), one right of it into the right part
//! (`View::Hud(1.0)`); the widgets whose place is not their drawing's stay in the middle.
//!
//! Besides the widgets the HUD draws texts of its own (0x475168: the race clock, the lap
//! times at the right, timed messages through 0x414464 such as the split time at the top
//! middle; a widget's too: "Runde 2" at the top left), all
//! through `draw_text` (0x488b0c). Such a text belongs to a part by where it is (the clock by
//! its call, 0x475366); at the left edge it is drawn into the left part, at the right into the
//! right part, in between it stays in the middle (the countdown, messages).
//!
//! Kinds seen in a single race (Beltane): 0x47925c a panel's frame or label (the bars' frame
//! at the left above y 400, the speed's frame and its labels KMH and Gang below; the damage's
//! frame at the right above y 420, the map's below), 0x479090 the bars (three rows that fill
//! with the speed), 0x47b5f4 the speed, 0x473e68 the gear, 0x4799a0 the car's damage, 0x47ab14
//! the map's content, 0x4782f4 the standings (top right: place, gap, name per car), 0x47a578
//! the place ("8/8"), 0x47a238 the lap ("Runde 1/3", below the place).

use recomp::rt::{Cpu, call_original};
use recomp::ver::Us;
use std::sync::atomic::{AtomicBool, Ordering};
use win32::platform::glide::{self, View};
use win32::platform::mem;
use win32::platform::options::{Page, Row};
use win32::platform::setting::Setting;

static CORNERS: Setting = Setting::new("HudCorners", "HUD_CORNERS", true);
static STEADY: Setting = Setting::new("HudSteadyMessages", "HUD_STEADY", true);

/// A part of the HUD that can be hidden.
struct Part {
    name: &'static str,
    note: &'static str,
    shown: Setting,
}

/// `value`: the registry value; `env`: the switch (`RUSTPODGOLD_<env>`).
const fn part(
    name: &'static str,
    note: &'static str,
    value: &'static str,
    env: &'static str,
) -> Part {
    Part {
        name,
        note,
        shown: Setting::new(value, env, true),
    }
}

static PLACE: Part = part(
    "Place",
    "The car's place at the top left (8/8)",
    "HudPlace",
    "HUD_PLACE",
);
static LAP: Part = part(
    "Lap",
    "The lap at the top left (Lap 1/3)",
    "HudLap",
    "HUD_LAP",
);
static STANDINGS: Part = part(
    "Standings",
    "The places and gaps of the cars at the top right",
    "HudStandings",
    "HUD_STANDINGS",
);
static LAP_TIMES: Part = part(
    "Lap times",
    "The laps' times at the right",
    "HudLapTimes",
    "HUD_LAP_TIMES",
);
static SPLIT: Part = part(
    "Split times",
    "Faster or slower than before, at the track's checkpoints (+ 00\"00)",
    "HudSplit",
    "HUD_SPLIT",
);
static CLOCK: Part = part(
    "Race clock",
    "The race's time at the bottom",
    "HudClock",
    "HUD_CLOCK",
);
static BARS: Part = part(
    "Bars",
    "The three coloured bars at the bottom left that fill with the speed",
    "HudBars",
    "HUD_BARS",
);
static SPEED: Part = part(
    "Speed and gear",
    "The speed and the gear at the bottom left",
    "HudSpeed",
    "HUD_SPEED",
);
static DAMAGE: Part = part(
    "Damage",
    "The car's damage at the bottom right",
    "HudDamage",
    "HUD_DAMAGE",
);
static MAP: Part = part("Map", "The map at the bottom right", "HudMap", "HUD_MAP");

static PARTS: [&Part; 10] = [
    &PLACE, &LAP, &STANDINGS, &LAP_TIMES, &SPLIT, &CLOCK, &BARS, &SPEED, &DAMAGE, &MAP,
];

/// The settings menu's page.
pub fn page() -> Page {
    let mut rows = vec![Row::on_off(
        "In the corners",
        "Wide races: the HUD's parts at the frame's edges. Off: all in the 4:3 middle",
        || CORNERS.get(),
        |on| CORNERS.set(on),
    )];
    rows.push(Row::on_off(
        "Steady messages",
        "Split times and messages shown steadily. Off: the original's blink (one picture off every quarter second, a flicker)",
        || STEADY.get(),
        |on| STEADY.set(on),
    ));
    rows.extend(PARTS.iter().map(|&p| {
        Row::on_off(
            p.name,
            p.note,
            move || p.shown.get(),
            move |on| p.shown.set(on),
        )
    }));
    Page { title: "HUD", rows }
}

/// The widgets' drawing functions that draw at their slot's place.
const FRAME: Us = Us(0x47925c);
pub const PLACED: [Us; 9] = [
    FRAME,
    Us(0x473e68),
    Us(0x479090),
    Us(0x47b5f4),
    Us(0x47ab14),
    Us(0x4799a0),
    Us(0x4782f4),
    Us(0x47a578),
    Us(0x47a238),
];

/// The HUD's text drawing (eax the font, ecx the string, edx x, ebx y; one dword pushed, its
/// own to pop).
pub const DRAW_TEXT: Us = Us(0x488b0c);
/// The HUD's own drawing (0x475168): the race clock, the lap times, messages.
pub const HUD_TEXTS: Us = Us(0x475168);
/// A timed message (eax its record): drawn while its time lasts, blinking (below).
pub const MESSAGE: Us = Us(0x414464);
/// The split time's message records (one per view, 0x50 apart).
const SPLIT_RECORDS: [Us; 2] = [Us(0x4f6244), Us(0x4f6294)];
/// The return address of the race clock's text.
const CLOCK_TEXT: Us = Us(0x47536b);

/// The screen's middle column (640x480).
const MIDDLE: i32 = 320;
/// A text left of this column is at the left edge, one from `RIGHT_EDGE` on at the right.
const LEFT_EDGE: i32 = 40;
const RIGHT_EDGE: i32 = 480;

/// The part a widget of drawing function `f` at `x`, `y` belongs to.
fn widget_part(f: Us, x: i32, y: i32) -> &'static Part {
    match f {
        FRAME if x < MIDDLE && y < 400 => &BARS,
        FRAME if x < MIDDLE => &SPEED,
        FRAME if y < 420 => &DAMAGE,
        FRAME => &MAP,
        Us(0x473e68) | Us(0x47b5f4) => &SPEED,
        Us(0x479090) => &BARS,
        Us(0x47ab14) => &MAP,
        Us(0x4799a0) => &DAMAGE,
        Us(0x4782f4) => &STANDINGS,
        Us(0x47a238) => &LAP,
        _ => &PLACE,
    }
}

/// The part a text of the HUD's own (not a widget's) belongs to: `ret` its call's return
/// address, `x`, `y` its place.
fn text_part(ret: u32, x: i32, y: i32) -> Option<&'static Part> {
    if ret == CLOCK_TEXT.at() {
        Some(&CLOCK)
    } else if x < LEFT_EDGE && y < 120 {
        Some(&LAP)
    } else if x >= RIGHT_EDGE && (120..330).contains(&y) {
        Some(&LAP_TIMES)
    } else {
        None
    }
}

macro_rules! placed {
    ($($name:ident = $k:expr),*) => {
        $(fn $name(c: &mut Cpu) { draw(c, PLACED[$k]) })*
        /// Every hook: (address, function).
        pub fn hooks() -> Vec<(Us, recomp::rt::Hook)> {
            vec![(MESSAGE, message as recomp::rt::Hook), (DRAW_TEXT, draw_text as recomp::rt::Hook), (HUD_TEXTS, hud_texts as recomp::rt::Hook), $((PLACED[$k], $name as recomp::rt::Hook)),*]
        }
    };
}
placed!(
    w0 = 0,
    w1 = 1,
    w2 = 2,
    w3 = 3,
    w4 = 4,
    w5 = 5,
    w6 = 6,
    w7 = 7,
    w8 = 8
);

/// A widget is being drawn (its texts are its own).
static IN_WIDGET: AtomicBool = AtomicBool::new(false);
/// The HUD's own texts are being drawn.
static IN_TEXTS: AtomicBool = AtomicBool::new(false);

/// A hidden message is being drawn.
static HIDE_MESSAGE: AtomicBool = AtomicBool::new(false);

/// A timed message's record: +4 how long it is shown, +8 and +0xc how long it is on and off
/// in a blink (1/65 ms), +0x14 where in the blink it is (above 0 on, below 0 off; grows
/// and falls by the time step [0x6569d8]), +0x18 the text, +0x40 the font, +0x48 x, +0x4c y.
/// The split time is on 16384 (a quarter second) and off 655 (less than a step: one picture
/// off), a flicker; steady: the blink kept at its start, on. A hidden part's message runs
/// (its result keeps it alive) but its text is not drawn.
fn message(c: &mut Cpu) {
    let m = mem();
    let r = c.r[0];
    if STEADY.get() && m.rd32(r + 0x14) != 0 {
        m.wr32(r + 0x14, 1);
    }
    let hide = SPLIT_RECORDS.iter().any(|s| s.at() == r) && !SPLIT.shown.get();
    HIDE_MESSAGE.store(hide, Ordering::Relaxed);
    call_original(c, MESSAGE.at());
    HIDE_MESSAGE.store(false, Ordering::Relaxed);
}

fn hud_texts(c: &mut Cpu) {
    IN_TEXTS.store(true, Ordering::Relaxed);
    call_original(c, HUD_TEXTS.at());
    IN_TEXTS.store(false, Ordering::Relaxed);
}

/// The HUD's parts go to the frame's edges.
fn to_corners() -> bool {
    CORNERS.get() && crate::wide::wide_now() && crate::frames::views() == 1
}

/// Draws with `f` into the frame's left part (`x` left of the middle) or right part.
fn at_side(x: i32, f: impl FnOnce()) {
    glide::set_view(View::Hud(if x < MIDDLE { 0.0 } else { 1.0 }));
    f();
    glide::set_view(View::Hud(0.5));
}

/// A widget at its place: not drawn when its part is hidden; into the frame's left or right
/// 4:3 part when the frame is wide.
fn draw(c: &mut Cpu, f: Us) {
    let (x, y) = (c.r[3] as i32, c.r[1] as i32);
    if !widget_part(f, x, y).shown.get() {
        // the return address popped (registers kept, as the function does)
        c.r[4] += 4;
        return;
    }
    IN_WIDGET.store(true, Ordering::Relaxed);
    if to_corners() {
        at_side(x, || call_original(c, f.at()));
    } else {
        call_original(c, f.at());
    }
    IN_WIDGET.store(false, Ordering::Relaxed);
}

/// A text: a hidden message's or the HUD's own (0x475168's) of a hidden part not drawn; at
/// the frame's edges when at the screen's.
fn draw_text(c: &mut Cpu) {
    if HIDE_MESSAGE.load(Ordering::Relaxed) {
        // the return address and the pushed dword popped
        c.r[4] += 8;
        return;
    }
    if IN_WIDGET.load(Ordering::Relaxed) || !IN_TEXTS.load(Ordering::Relaxed) {
        return call_original(c, DRAW_TEXT.at());
    }
    let (x, y) = (c.r[2] as i32, c.r[3] as i32);
    let ret = mem().rd32(c.r[4]);
    if text_part(ret, x, y).is_some_and(|p| !p.shown.get()) {
        // the return address and the pushed dword popped
        c.r[4] += 8;
        return;
    }
    if (x < LEFT_EDGE || x >= RIGHT_EDGE) && to_corners() {
        at_side(x, || call_original(c, DRAW_TEXT.at()));
    } else {
        call_original(c, DRAW_TEXT.at());
    }
}
