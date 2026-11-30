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
//! back). The HUD after the scene is drawn in the frame's 4:3 middle (`View::Hud(0.5)`), the
//! clear (0x49cd64) over the whole frame.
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
        "Races as wide as the window, the HUD in the middle",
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
/// 2^29 * near / the x scale.
const NEAR_OVER_X: Us = Us(0x57711c);
const NEAR: Us = Us(0x546358);
/// The tables x / z, y / z (eax the x scale, edx the y scale).
const MAKE_TABLES: Us = Us(0x457500);
/// Doubles: the x scale over the near, a view depth, the far depth.
const X_OVER: [Us; 3] = [Us(0x5463b0), Us(0x546390), Us(0x5463a0)];
/// The race view's clear (before its scene).
pub const CLEAR: Us = Us(0x49cd64);

/// The x scale the game made itself (0: none yet).
static OWN_X: AtomicU32 = AtomicU32::new(0);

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
fn wide_now() -> bool {
    glide::frame_aspect() > 4.0 / 3.0 + 0.01
}

/// The game's set-up of the projection: its own x scale noted.
pub fn set_projection(c: &mut Cpu) {
    call_original(c, SET_PROJECTION.at());
    OWN_X.store(mem().rd32(SCALE_X.at()), Ordering::Relaxed);
}

/// Before a view's scene: the x scale for the frame's aspect, the whole frame as the view.
pub fn before_view(c: &mut Cpu) {
    *LAST_RACE.lock().unwrap() = Some(Instant::now());
    let own = OWN_X.load(Ordering::Relaxed) as i32;
    if own <= 0 {
        return;
    }
    let k = if wide_now() {
        (4.0 / 3.0) / glide::frame_aspect()
    } else {
        1.0
    };
    let want = (own as f32 * k).round() as i32;
    let m = mem();
    if m.rd32(SCALE_X.at()) as i32 != want {
        // the game's own values first (its doubles depend on the depths it had then)
        let fov = m.rd32(FOV.at());
        call_regs(c, SET_PROJECTION.at(), [fov, 0, 0, 0]);
        if want != own {
            widen(c, own, want);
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

/// The x scale `own` made `want` and what the game derives from it made again.
fn widen(c: &mut Cpu, own: i32, want: i32) {
    let m = mem();
    m.wr32(SCALE_X.at(), want as u32);
    let near = m.rd32(NEAR.at()) as i32 as i64;
    m.wr32(
        NEAR_OVER_X.at(),
        ((0x2000_0000 * near) / want as i64) as i32 as u32,
    );
    let y = m.rd32(SCALE_Y.at());
    call_regs(c, MAKE_TABLES.at(), [want as u32, y, 0, 0]);
    let r = want as f64 / own as f64;
    for a in X_OVER {
        let a = a.at();
        let v = f64::from_bits(m.rd32(a) as u64 | (m.rd32(a + 4) as u64) << 32) * r;
        m.wr32(a, v.to_bits() as u32);
        m.wr32(a + 4, (v.to_bits() >> 32) as u32);
    }
}
