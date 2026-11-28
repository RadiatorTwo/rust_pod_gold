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
    ];
    table.iter().map(|&(a, h)| (a.at(), h)).collect()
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

#[allow(dead_code)]
fn _example(_c: &mut Cpu) {}
