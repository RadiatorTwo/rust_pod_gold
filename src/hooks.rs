//! Game functions replaced by Rust functions. A hook gets the guest's registers (`Cpu`); its
//! arguments are on the guest stack above the return address (`win32::platform::arg(c, k)`).
//! `call_original(c, address)` runs the game's own function (it pops the return address
//! itself); a hook that does not call it must pop the return address (and, for stdcall, the
//! arguments) and set eax itself.
//!
//! Addresses are the reference version's (`Us(0x...)`), `.at()` gives their place in the
//! version that runs. Write what you learn about each function into data/symbols.txt.

#[allow(unused_imports)]
use recomp::rt::call_original;
use recomp::rt::{Cpu, Hook};
#[allow(unused_imports)]
use recomp::ver::Us;

/// Every hook: (address in the version that runs, function).
pub fn all() -> Vec<(u32, Hook)> {
    let table: &[(Us, Hook)] = &[
        // (FRAME_WAIT, frame_wait),
        (SHUTDOWN_AFTER_GAME_THREAD, give_back_render_lock),
        (FRAME_TIME_STEP, frame_time_step),
        (crate::frames::SCENE, crate::frames::scene),
        (crate::pad::STEERING, crate::pad::steering),
        (crate::controls::SET_SCREEN, crate::controls::set_screen),
        (crate::pad::PLAYER_CONTROLS, crate::pad::player_controls),
        (crate::pad::GAS, crate::pad::gas),
        (crate::pad::BRAKES, crate::pad::brakes),
        (crate::gpu_mesh::DRAW_MESH, crate::gpu_mesh::draw_mesh),
        (crate::gpu_mesh::DRAW_PART, crate::gpu_mesh::draw_part),
        (crate::gpu_mesh::DRAW_QUADS, crate::gpu_mesh::draw_quads),
        (crate::gpu_mesh::TRANSFORM_ROW, crate::gpu_mesh::transform_row_hook),
        (crate::subpixel::PROJECT, crate::subpixel::project),
        (crate::subpixel::CLIP, crate::subpixel::clip),
        (crate::subpixel::NEAR_CLIP, crate::subpixel::near_clip),
        (crate::texel::FILLS[0], crate::texel::fill_0),
        (crate::texel::FILLS[1], crate::texel::fill_1),
        (crate::texel::FILLS[2], crate::texel::fill_2),
        (crate::subpixel::SKY_DRAW, crate::subpixel::sky_draw),
        (crate::subpixel::SCALE_VECTOR, crate::subpixel::sky_point),
        (crate::subpixel::VECTOR_LENGTH, crate::subpixel::sky_depth),
        (crate::view::VIEW_SCENE, crate::view::view_scene),
        (crate::wide::SET_PROJECTION, crate::wide::set_projection),
        (crate::wide::CLEAR, crate::wide::clear),
        (crate::view::VISIBILITY_LOAD, crate::view::visibility_load),
        (crate::view::FRUSTUM, crate::view::frustum),
        (crate::mixer::MIX, crate::mixer::mix),
        (crate::mixer::SOUND_OPEN, crate::mixer::sound_open),
        (crate::mixer::CPU_KIND, crate::mixer::cpu_kind),
        (crate::mixer::SET_EFFECT_MODE, crate::mixer::set_effect_mode),
        (crate::upright::SKY, crate::sky::sky),
        (crate::shadow::PLACE, crate::shadow::place),
        (crate::frame_picture::BLIT, crate::frame_picture::blit),
        (crate::light::LIGHT_PART, crate::light::light_part),
        (crate::light::LIGHT_SUM, crate::light::light_sum),
        (
            crate::championship::STATS_EVENT,
            crate::championship::stats_event,
        ),
        (crate::collision::BOX_OVERLAP, crate::collision::box_overlap),
    ];
    table
        .iter()
        .copied()
        .chain(crate::hud::hooks())
        .map(|(a, h)| (a.at(), h))
        .collect()
}

// Example: the game's frame wait, where debug commands and savestates can run.
//
// const FRAME_WAIT: Us = Us(0x406a30);
//
// fn frame_wait(c: &mut Cpu) {
//     win32::platform::savestate::frame();
//     win32::platform::cheats::run_pending(c);
//     call_original(c, FRAME_WAIT.at());
// }

/// An empty function the shutdown (0x4a8704) calls right after TerminateThread of the game
/// thread. To stop that thread safely the shutdown takes the render lock (semaphore
/// [0x69b4e4]) and never gives it back. The sound thread takes the same lock around every
/// waveOutWrite (0x4c52df): a buffer done before it reads its quit message, and it waited for
/// the lock while the shutdown waited for its answer. The game hung at closing (the window's
/// close button, Alt+F4), now and then. The lock goes back here.
const SHUTDOWN_AFTER_GAME_THREAD: Us = Us(0x4c0414);
const RENDER_LOCK: Us = Us(0x69b4e4);

fn give_back_render_lock(c: &mut Cpu) {
    let h = win32::platform::mem().rd32(RENDER_LOCK.at());
    win32::platform::kernel32::semaphore_release(h);
    call_original(c, SHUTDOWN_AFTER_GAME_THREAD.at());
}

/// The game's time step (0x4b0554): timeGetTime's difference since the last frame in 1/65 ms
/// into [0x6569d8], at least 700 (10.8 ms) and at most 30000, added to the game clock
/// [0x6569dc]. Above ~93 frames a second the game went faster than real time (at 1000 fps ten
/// times). In a race (called by its loop) the logic runs at a fixed rate with pictures in
/// between (`frames.rs`): its physics breaks with short steps. Elsewhere (the menus, the
/// videos) the step is the time since the last frame, at least 1 ms. It stays whole
/// milliseconds, a multiple of 65 as timeGetTime gives them (the rest, or what a 1 ms step
/// took too much, is carried to the next frame). A step of less than 1 ms stopped the logo
/// video (it waits for the clock with steps of 0). Above 1000 frames a second the game would
/// run fast again: outside a race the pictures are at most 1000 a second (`Pacing` in lib.rs).
const FRAME_TIME_STEP: Us = Us(0x4b0554);
const TIME_STEP: Us = Us(0x6569d8);
const GAME_CLOCK: Us = Us(0x6569dc);
const STEP_MAX_MS: i64 = 30000 / 65;

/// The last frame's time and the rest (ns) the steps have not yet given (below 0: given too
/// much).
static STEP: std::sync::Mutex<Option<(std::time::Instant, i64)>> = std::sync::Mutex::new(None);

fn frame_time_step(c: &mut Cpu) {
    let race = crate::frames::is_race_step(c);
    if race {
        // between two logic frames, always at the same place of the race loop: debug commands
        // and savestates (a savestate loaded puts the registers back as they were here)
        win32::platform::savestate::frame();
        #[cfg(feature = "cheats")]
        win32::platform::cheats::run_pending(c);
    }
    let m = win32::platform::mem();
    let clock = m.rd32(GAME_CLOCK.at());
    call_original(c, FRAME_TIME_STEP.at());
    if race {
        let step = crate::frames::race_step(c);
        m.wr32(TIME_STEP.at(), step);
        m.wr32(GAME_CLOCK.at(), clock.wrapping_add(step));
        return;
    }
    let now = std::time::Instant::now();
    let mut s = STEP.lock().unwrap();
    // the first frame keeps the game's own step (100 ms)
    let Some((last, rest)) = s.replace((now, 0)) else {
        return;
    };
    let ns = (now - last).as_nanos() as i64 + rest;
    let ms = (ns / 1_000_000).clamp(1, STEP_MAX_MS);
    // a frame longer than the most: the rest dropped, as the game does; owed at most 1 ms (the
    // logo video's loop takes a step thousands of times a second)
    let rest = if ms == STEP_MAX_MS {
        0
    } else {
        (ns - ms * 1_000_000).max(-1_000_000)
    };
    *s = Some((now, rest));
    let step = (ms * 65) as u32;
    m.wr32(TIME_STEP.at(), step);
    m.wr32(GAME_CLOCK.at(), clock.wrapping_add(step));
}

#[allow(dead_code)]
fn _example(_c: &mut Cpu) {}
