//! POD Gold recompiled to native code with recomp_kit.
//!
//! ```text
//! rust_pod_gold [path to the EXE]     the game (default: game_files next to the program)
//! ```

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    win32::run(&rust_pod_gold::GAME)
}
