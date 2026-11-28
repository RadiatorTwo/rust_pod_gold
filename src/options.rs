//! The port's settings menu (F10): the display (fullscreen, resolution, vsync, frame rate
//! limit, the framework's picture rows) and the game's language. Saved in the game's
//! registry key (game_files/POD/registry.txt).

use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;
use win32::platform::advapi32;
use win32::platform::options::{self, Page, Row};

pub fn pages() -> Vec<Page> {
    vec![
        Page {
            title: "Display",
            rows: vec![
                options::fullscreen(),
                options::window_size(),
                vsync_row(),
                max_fps_row(),
                options::anti_aliasing(),
                options::textures(),
                options::frame_rate_display(),
            ],
        },
        Page {
            title: "Game",
            rows: vec![language_row()],
        },
    ]
}

/// A REG_DWORD of the game's key, `u32::MAX` in `cache` until read.
fn dword(cache: &AtomicU32, name: &str, ok: impl Fn(u32) -> bool, default: u32) -> u32 {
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

fn set_dword(cache: &AtomicU32, name: &str, v: u32) {
    cache.store(v, Ordering::Relaxed);
    advapi32::set_value("", name, 4, &v.to_le_bytes());
}

/// Vsync (setting `VSync`, on by default): pictures change at the display's refresh, no
/// tearing.
static VSYNC: AtomicU32 = AtomicU32::new(u32::MAX);

pub fn vsync() -> bool {
    dword(&VSYNC, "VSync", |v| v <= 1, 1) == 1
}

fn vsync_row() -> Row {
    Row::on_off(
        "VSync",
        "Pictures change at the display's refresh (no tearing)",
        vsync,
        |on| set_dword(&VSYNC, "VSync", on as u32),
    )
}

/// The most pictures a second (setting `MaxFps`). Not above 90: the game's time step is at
/// least 700/65 ms a frame (0x4b0554), above ~93 pictures a second the race runs too fast.
const FPS_CHOICES: [u32; 4] = [30, 60, 75, 90];
const DEFAULT_MAX_FPS: u32 = 90;
static MAX_FPS: AtomicU32 = AtomicU32::new(u32::MAX);

pub fn max_fps() -> u32 {
    dword(
        &MAX_FPS,
        "MaxFps",
        |f| FPS_CHOICES.contains(&f),
        DEFAULT_MAX_FPS,
    )
}

/// The shortest time between two pictures.
pub fn min_period() -> Duration {
    Duration::from_secs(1) / max_fps()
}

fn max_fps_row() -> Row {
    Row::choice(
        "Max FPS",
        "The most pictures a second (the game runs too fast above 90)",
        || {
            let cur = max_fps();
            let k = FPS_CHOICES.iter().position(|&f| f == cur).unwrap_or(0);
            (FPS_CHOICES.iter().map(|f| f.to_string()).collect(), k)
        },
        |k| set_dword(&MAX_FPS, "MaxFps", FPS_CHOICES[k.min(FPS_CHOICES.len() - 1)]),
    )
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
        "Texts, menus and the intro's voice; used from the next start",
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
