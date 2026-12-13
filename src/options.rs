//! The port's settings menu (F10): the display (the framework's rows: fullscreen,
//! resolution, vsync, frame rate limit, pictures, widescreen), the HUD (hud.rs: its parts
//! in the corners, each shown or hidden), the game's language, and Advanced (field of view,
//! sub-pixel geometry, upright verticals, sky to the horizon, draw distance, shadows, quick sound, car detail, collision boxes, speed steering),
//! the controls (controls.rs) and Gameplay. Saved in the
//! game's registry key (game_files/POD/registry.txt).

use std::sync::atomic::{AtomicU32, Ordering};
use win32::platform::advapi32;
use win32::platform::options::{self, Page, Row};

pub fn pages() -> Vec<Page> {
    vec![
        Page {
            title: "Display",
            rows: vec![
                Row::choice(
                    "Renderer",
                    "The game's build: 3dfx (Glide) or PowerVR (its own look: lighting, fog, the far scenery)",
                    || {
                        let k = crate::POWERVR.get() as usize;
                        (vec!["3dfx".into(), "PowerVR".into()], k)
                    },
                    |k| crate::POWERVR.set(k == 1),
                )
                .launcher_only(),
                options::fullscreen(),
                options::window_size(),
                options::vsync(),
                options::max_fps(),
                options::anti_aliasing(),
                options::textures(),
                options::frame_rate_display(),
                crate::wide::option(),
            ],
        },
        crate::hud::page(),
        Page {
            title: "Advanced",
            rows: vec![
                crate::wide::fov_option(),
                options::display_pace(),
                Row::on_off(
                    "Sub-pixel geometry",
                    "Polygons at their exact place. Off: the original's whole pixels (they wobble)",
                    || crate::subpixel::SUBPIXEL.get(),
                    |on| crate::subpixel::SUBPIXEL.set(on),
                ),
                Row::on_off(
                    "GPU geometry",
                    "The GPU projects and clips the 3D scene (faster, exact). Off: the game's own projection on the CPU",
                    || crate::gpu_mesh::GPU_GEOMETRY.get(),
                    |on| crate::gpu_mesh::GPU_GEOMETRY.set(on),
                ),
                Row::on_off(
                    "GPU light",
                    "With GPU geometry the GPU adds the track's cone lights (faster). Off: the game's light on the CPU",
                    || crate::gpu_mesh::LIGHT_IN_SHADER.get(),
                    |on| crate::gpu_mesh::LIGHT_IN_SHADER.set(on),
                ),
                Row::on_off(
                    "Mesh cache",
                    "With GPU geometry each mesh's polygons are read once (faster). Off: read from the game's memory every picture",
                    || crate::mesh_cache::MESH_CACHE.get(),
                    |on| crate::mesh_cache::MESH_CACHE.set(on),
                ),
                Row::on_off(
                    "GPU sky",
                    "Experimental: with GPU geometry the whole sky is one dome on the GPU (faster; its light and texture not yet the game's). Off: the game's sky polygons",
                    || crate::sky::GPU_SKY.get(),
                    |on| crate::sky::GPU_SKY.set(on),
                ),
                crate::upright::option(),
                Row::on_off(
                    "Sky to the horizon",
                    "The sky goes on below its edge, to the horizon or fading out. Off: the original's hard edge, black below",
                    || crate::sky::SKY_TO_HORIZON.get(),
                    |on| crate::sky::SKY_TO_HORIZON.set(on),
                ),
                Row::on_off(
                    "Draw distance",
                    "The whole track drawn far ahead. Off: the original's (scenery pops in, gaps)",
                    || crate::view::DRAW_DISTANCE.get(),
                    |on| crate::view::DRAW_DISTANCE.set(on),
                ),
                Row::on_off(
                    "Shadows",
                    "Car shadows always on the ground. Off: the original's (they vanish now and then)",
                    || crate::shadow::SHADOW_GROUND.get(),
                    |on| crate::shadow::SHADOW_GROUND.set(on),
                ),
                Row::on_off(
                    "Quick sound",
                    "Sounds 60 ms after what makes them. Off: the original's second (from the next start)",
                    || crate::mixer::LOW_LATENCY.get(),
                    |on| crate::mixer::LOW_LATENCY.set(on),
                ),
                Row::on_off(
                    "Car detail",
                    "Cars always with their full model. Off: simpler ones from a short distance",
                    || crate::view::CAR_DETAIL.get(),
                    |on| crate::view::CAR_DETAIL.set(on),
                ),
                Row::on_off(
                    "Collision boxes",
                    "Cars touch where their bodies do. Off: the original's (they bounce off with a gap)",
                    || crate::collision::EXACT.get(),
                    |on| crate::collision::EXACT.set(on),
                ),
                Row::on_off(
                    "Speed steering",
                    "Less steering lock the faster the car. Off: the original's (the same lock at every speed)",
                    || crate::pad::SPEED_STEERING.get(),
                    |on| crate::pad::SPEED_STEERING.set(on),
                ),
            ],
        },
        crate::controls::page(),
        Page {
            title: "Gameplay",
            rows: vec![
                language_row(),
                Row::on_off(
                    "Save every race",
                    "A championship can be saved after every race. Off: the original's every fourth",
                    || crate::championship::SAVE_EVERY_RACE.get(),
                    |on| crate::championship::SAVE_EVERY_RACE.set(on),
                ),
            ],
        },
    ]
}

/// A REG_DWORD of the game's key, `u32::MAX` in `cache` until read.
pub fn dword(cache: &AtomicU32, name: &str, ok: impl Fn(u32) -> bool, default: u32) -> u32 {
    let v = cache.load(Ordering::Relaxed);
    if v != u32::MAX {
        return v;
    }
    let v = advapi32::value("", name)
        .and_then(|(_, d)| Some(u32::from_le_bytes(d.get(..4)?.try_into().ok()?)))
        .filter(|&v| ok(v))
        .unwrap_or(default);
    cache.store(v, Ordering::Relaxed);
    v
}

pub fn set_dword(cache: &AtomicU32, name: &str, v: u32) {
    cache.store(v, Ordering::Relaxed);
    advapi32::set_value("", name, 4, &v.to_le_bytes());
}

/// The languages on the CD (DATA\BINARY\DICOS), as Ubi.ini names them; 0 in the setting
/// `Language` is the system's.
const LANGUAGES: [&str; 5] = ["English", "French", "German", "Italian", "Spanish"];
static LANGUAGE: AtomicU32 = AtomicU32::new(u32::MAX);

fn language_choice() -> u32 {
    dword(&LANGUAGE, "Language", |l| l as usize <= LANGUAGES.len(), 0)
}

/// The game's language: the chosen one, else the system's when the CD has it, else English.
pub fn language() -> &'static str {
    match language_choice() {
        0 => system_language(),
        k => LANGUAGES[k as usize - 1],
    }
}

fn language_row() -> Row {
    Row::choice(
        "Language",
        "Texts, menus and the intro's voice. Used from the next start",
        || {
            let mut names = vec![format!("System ({})", system_language())];
            names.extend(LANGUAGES.iter().map(|l| l.to_string()));
            (names, language_choice() as usize)
        },
        |k| set_dword(&LANGUAGE, "Language", k as u32),
    )
}

/// The system's language when the game has it, else English.
fn system_language() -> &'static str {
    match system_language_code().as_deref() {
        Some("de") => "German",
        Some("fr") => "French",
        Some("es") => "Spanish",
        Some("it") => "Italian",
        _ => "English",
    }
}

/// The user's interface language as an ISO 639-1 code ("de"), for the languages the game has.
#[cfg(windows)]
fn system_language_code() -> Option<String> {
    // the primary language: a LANGID's low 10 bits
    let id = unsafe { windows_sys::Win32::Globalization::GetUserDefaultUILanguage() } & 0x3ff;
    let code = match id {
        0x07 => "de",
        0x0c => "fr",
        0x0a => "es",
        0x10 => "it",
        _ => return None,
    };
    Some(code.into())
}

/// The locale's language as an ISO 639-1 code ("de"): LC_ALL, LC_MESSAGES or LANG.
#[cfg(not(windows))]
fn system_language_code() -> Option<String> {
    ["LC_ALL", "LC_MESSAGES", "LANG"]
        .iter()
        .filter_map(|v| std::env::var(v).ok())
        .find(|l| !l.is_empty())
        .map(|l| l.chars().take(2).collect::<String>().to_ascii_lowercase())
}
