//! Widescreen (Hor+, recomp_kit GUIDE 8c): a race takes the window's aspect and shows more at
//! the left and right; menus, videos and the loading screens stay 4:3.
//!
//! The game projects x and y with scales of their own: 0x4576dc (eax the field of view) makes
//! the x scale [0x577110] from the view's width and the y scale [0x577114] from its height,
//! and from them [0x57711c], the tables of 0x457500 (x / z, y / z: `project` 0x4db97c reads
//! them) and the doubles 0x5463b0, 0x546390, 0x5463a0 (the x scale over the near, a view
//! depth and the far depth; the y ones at +8). Everything else that projects or culls reads
//! the x scale from memory when it runs: the view's planes (0x41dcb8, made every picture), the
//! sky (0x48d87f), 0x4697ff.. In a wide race picture the x scale is k = (4/3) / aspect times
//! the game's and its derived values made again; the game draws its 640 columns wider, the
//! frame's width stretches them back to their proportions (`View::Full`). The y scale stays.
//!
//! The view's scene (0x49ce04) checks the x scale before every view and makes it anew when the
//! frame's aspect changed (the window, the setting) or the game made its own (0x4576dc runs
//! at the race's start and at a camera change; the pictures in between put the static data
//! back). The HUD after the scene is drawn in the frame's 4:3 middle (`View::Hud(0.5)`; its
//! widgets in the corners: hud.rs), the clear (0x49cd64) over the whole frame.
//!
//! The field of view (F10, Advanced; 90 degrees across at 4:3 by default, the game's ~118):
//! both scales times the zoom, made again with the aspect's.
//!
//! On by default; the settings menu (F10, page Display) switches it.

use recomp::rt::{Cpu, call_original};
use recomp::ver::Us;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};
use win32::platform::glide::{self, View};
use win32::platform::mem;
use win32::platform::setting::Setting;
use win32::platform::tween::call_regs;

static WIDE: Setting = Setting::new("Widescreen", "WIDE", true);

/// The settings menu's row.
pub fn option() -> win32::platform::options::Row {
    win32::platform::options::Row::on_off(
        "Widescreen",
        "Races as wide as the window (where the HUD goes: page HUD)",
        || WIDE.get(),
        |on| WIDE.set(on),
    )
}

/// The projection's set-up: eax the field of view (kept in `FOV`).
pub const SET_PROJECTION: Us = Us(0x4576dc);
const FOV: Us = Us(0x546340);
/// The x and y scales.
const SCALE_X: Us = Us(0x577110);
const SCALE_Y: Us = Us(0x577114);
/// 2^29 * near / the x scale (y: the next).
const NEAR_OVER_X: Us = Us(0x57711c);
const NEAR_OVER_Y: Us = Us(0x577120);
const NEAR: Us = Us(0x546358);
/// The tables x / z, y / z (eax the x scale, edx the y scale).
const MAKE_TABLES: Us = Us(0x457500);
/// Doubles: the x scale over the near, a view depth, the far depth (the y scale's at +8).
const OVER_NEAR: [Us; 3] = [Us(0x5463b0), Us(0x546390), Us(0x5463a0)];
/// The race view's clear (before its scene).
pub const CLEAR: Us = Us(0x49cd64);

/// The x and y scales the game made itself (0: none yet).
static OWN_X: AtomicU32 = AtomicU32::new(0);
static OWN_Y: AtomicU32 = AtomicU32::new(0);
/// The game's own focal length in pixels (x; f32 bits).
static OWN_FOCAL: AtomicU32 = AtomicU32::new(0);

/// The view's half width (pixels) the game projects to, at 4:3.
const HALF_WIDTH: f64 = 320.0;
/// The field of view's choices (degrees across at 4:3; 0: the game's own).
const FOV_CHOICES: [u32; 6] = [0, 110, 100, 90, 80, 70];
/// The chosen field of view (a REG_DWORD of the game's key).
static FOV_SETTING: AtomicU32 = AtomicU32::new(u32::MAX);
const FOV_DEFAULT: u32 = 90;

fn fov_choice() -> u32 {
    crate::options::dword(
        &FOV_SETTING,
        "FieldOfView",
        |d| FOV_CHOICES.contains(&d),
        FOV_DEFAULT,
    )
}

/// The settings menu's row (F10, Advanced).
pub fn fov_option() -> win32::platform::options::Row {
    win32::platform::options::Row::choice(
        "Field of view",
        "Degrees across at 4:3. Narrower: less distortion at the edges and walls that do not swim in turns",
        || {
            let own = f32::from_bits(OWN_FOCAL.load(Ordering::Relaxed)) as f64;
            let names = FOV_CHOICES
                .iter()
                .map(|&d| match d {
                    0 if own > 0.0 => format!(
                        "Original ({:.0})",
                        2.0 * (HALF_WIDTH / own).atan().to_degrees()
                    ),
                    0 => "Original".to_string(),
                    d => d.to_string(),
                })
                .collect();
            let cur = fov_choice();
            (
                names,
                FOV_CHOICES.iter().position(|&d| d == cur).unwrap_or(0),
            )
        },
        |k| crate::options::set_dword(&FOV_SETTING, "FieldOfView", FOV_CHOICES[k]),
    )
}

/// How much nearer the chosen field of view brings the picture than the game's own (1: none).
fn zoom() -> f64 {
    let own = f32::from_bits(OWN_FOCAL.load(Ordering::Relaxed)) as f64;
    match fov_choice() {
        0 => 1.0,
        _ if own <= 0.0 => 1.0,
        d => (HALF_WIDTH / (d as f64 / 2.0).to_radians().tan() / own).clamp(0.5, 4.0),
    }
}

/// How long after the last race picture the frame stays wide.
const LINGER: Duration = Duration::from_millis(250);

/// When the last race picture was drawn.
static LAST_RACE: Mutex<Option<Instant>> = Mutex::new(None);

/// The aspect the next frame is drawn with, for a window of aspect `window`.
pub fn aspect(window: Option<f32>) -> f32 {
    let race = LAST_RACE
        .lock()
        .unwrap()
        .is_some_and(|t| t.elapsed() < LINGER);
    match window {
        Some(a) if WIDE.get() && race => a.max(4.0 / 3.0),
        _ => 4.0 / 3.0,
    }
}

/// The frame being drawn is wide.
pub fn wide_now() -> bool {
    glide::frame_aspect() > 4.0 / 3.0 + 0.01
}

/// The game's set-up of the projection: its own x scale noted.
pub fn set_projection(c: &mut Cpu) {
    call_original(c, SET_PROJECTION.at());
    let m = mem();
    OWN_X.store(m.rd32(SCALE_X.at()), Ordering::Relaxed);
    OWN_Y.store(m.rd32(SCALE_Y.at()), Ordering::Relaxed);
    let f = crate::subpixel::focal_x() / 65536.0;
    OWN_FOCAL.store((f as f32).to_bits(), Ordering::Relaxed);
}

/// Before a view's scene: the scales for the frame's aspect and the field of view, the whole
/// frame as the view.
pub fn before_view(c: &mut Cpu) {
    *LAST_RACE.lock().unwrap() = Some(Instant::now());
    let own = (
        OWN_X.load(Ordering::Relaxed) as i32,
        OWN_Y.load(Ordering::Relaxed) as i32,
    );
    if own.0 <= 0 || own.1 <= 0 {
        return;
    }
    let k = if wide_now() {
        (4.0 / 3.0) / glide::frame_aspect() as f64
    } else {
        1.0
    };
    let z = zoom();
    let want = (
        (own.0 as f64 * k * z).round() as i32,
        (own.1 as f64 * z).round() as i32,
    );
    let m = mem();
    if (m.rd32(SCALE_X.at()) as i32, m.rd32(SCALE_Y.at()) as i32) != want {
        // the game's own values first (its doubles depend on the depths it had then)
        let fov = m.rd32(FOV.at());
        call_regs(c, SET_PROJECTION.at(), [fov, 0, 0, 0]);
        if want != own {
            rescale(c, own, want);
        }
    }
    glide::set_view(View::Full);
}

/// After a view's scene: the HUD in the 4:3 middle.
pub fn after_view() {
    if wide_now() {
        glide::set_view(View::Hud(0.5));
    }
}

/// The race view's clear: over the whole frame.
pub fn clear(c: &mut Cpu) {
    glide::set_view(View::Full);
    call_original(c, CLEAR.at());
}

/// The scales (x, y) `own` made `want` and what the game derives from them made again.
fn rescale(c: &mut Cpu, own: (i32, i32), want: (i32, i32)) {
    let m = mem();
    m.wr32(SCALE_X.at(), want.0 as u32);
    m.wr32(SCALE_Y.at(), want.1 as u32);
    let near = m.rd32(NEAR.at()) as i32 as i64;
    for (at, scale) in [(NEAR_OVER_X, want.0), (NEAR_OVER_Y, want.1)] {
        m.wr32(at.at(), ((0x2000_0000 * near) / scale as i64) as i32 as u32);
    }
    call_regs(c, MAKE_TABLES.at(), [want.0 as u32, want.1 as u32, 0, 0]);
    let r = (want.0 as f64 / own.0 as f64, want.1 as f64 / own.1 as f64);
    for a in OVER_NEAR {
        for (a, r) in [(a.at(), r.0), (a.at() + 8, r.1)] {
            let v = f64::from_bits(m.rd32(a) as u64 | (m.rd32(a + 4) as u64) << 32) * r;
            m.wr32(a, v.to_bits() as u32);
            m.wr32(a + 4, (v.to_bits() >> 32) as u32);
        }
    }
}
