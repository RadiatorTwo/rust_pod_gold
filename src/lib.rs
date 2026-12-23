//! POD Gold recompiled to native code with recomp_kit: who the game is and where it goes beyond
//! plain Windows. The program (main.rs) runs it; the launcher (launcher/) shows its settings.

mod championship;
mod collision;
mod controls;
mod force;
mod frame_picture;
mod frames;
mod hooks;
mod hud;
mod light;
mod mixer;
mod options;
mod pad;
mod pace_log;
mod pictures;
mod pvr;
mod shadow;
mod sky;
mod gpu_mesh;
mod subpixel;
mod texel;
mod upright;
mod view;
mod wide;

use recomp::smc::SmcSpec;
use recomp::ver::Version;
use win32::{Game, Identity};

/// The versions of the game's EXE this port knows; the first is the reference version: every
/// address in this crate (hooks, symbols.txt) is one of its addresses (`Us(0x...)`).
static VERSIONS: [Version; 2] = [
    Version {
        // WPOD3DFX.EXE of POD Gold (Glide, no MMX), 1997-10-25, 1194496 bytes
        sha256: "031f003e3682f1204fed702d0bad9bf797cf5777c7aae84566dfbda78afccbe7",
        name: "Gold",
        map: None,
    },
    Version {
        // WPODPVR.EXE of POD Gold (PowerVR SGL), 1997-10-29, 970752 bytes: another compiler
        // (MSVC, the 3dfx build is Watcom), so no address map: its hooks are its own (`pvr`)
        sha256: "bdf226dbf158a50ace2dacf3e0f204ba4de8aa785cbb8d8fc20af3feea472967",
        name: "PowerVR",
        map: None,
    },
];

/// The renderer chosen in the launcher: the PowerVR build (WPODPVR.EXE, drawn by sgl.dll's
/// display lists) instead of the 3dfx one (WPOD3DFX.EXE, Glide).
pub static POWERVR: win32::platform::setting::Setting =
    win32::platform::setting::Setting::new("PowerVR", "POWERVR", false);

/// The PowerVR build runs (WPODPVR.EXE): none of the 3dfx build's addresses apply.
pub fn pvr() -> bool {
    recomp::ver::selected() == Some("PowerVR")
}

static ID: Identity = Identity {
    title: "POD Gold",
    // the prefix of the debug switches (RUSTPODGOLD_INPUT, RUSTPODGOLD_SHOT, ...)
    env_prefix: "RUSTPODGOLD",
    exe: "WPOD3DFX.EXE",
    versions: &VERSIONS,
    // where the original installer put the game (GetModuleFileName answers with it)
    // TODO: check against UBI.INS (the installer's default folder)
    install_dir: r"C:\Program Files\Ubi Soft\POD",
    // the game folder's name in game_files; the game lies in the CD's root
    folder: "POD",
    cd_folder: None,
    // the CD's volume label (the EXE imports GetVolumeInformationA)
    // TODO: serial number, once it is known whether the game checks it
    cd: Some(("POD2_0", 0)),
    computer_name: "PC",
    // the EXE does not import advapi32: no registry
    registry_key: r"HKEY_LOCAL_MACHINE\Software\Ubi Soft\POD",
    registry_seed: &[],
    // files and folders next to the EXE without which the game cannot start: DATA holds
    // everything the game opens (Binary: tracks, cars, sounds, videos; Records: best times).
    // The other EXEs, DirectX, the installer and the drivers on the CD are not needed.
    required: &["DATA"],
    // the PowerVR build (sgl.dll's display lists, `win32::platform::sgl_list`), chosen in the
    // launcher (`renderer`)
    optional: &["WPODPVR.EXE"],
    // other files kept in the game folder (saves, the game's own settings)
    game_files: &[],
    // a file in the CD's video folder, if the game has videos there
    video_marker: None,
    // the game is on its CD only inside InstallShield cabinets (data1.cab): the file groups
    // not installed from them, e.g. Some(&["Uninstal Files", "AVI Files"]); None: the files
    // lie on the CD as they are
    cab_left_out: None,
    // network discovery (DirectPlay over UDP): 8 bytes of the game's own, question and answer
    net_magic: (b"GAMENET?", b"GAMENET!"),
    log_file: "rust_pod_gold.log",
};

pub struct MyGame;

impl Game for MyGame {
    fn identity(&self) -> &'static Identity {
        &ID
    }

    fn chosen_exe(&self, exe: &std::path::Path) -> std::path::PathBuf {
        match POWERVR.get() {
            true => exe.with_file_name("WPODPVR.EXE"),
            false => exe.to_path_buf(),
        }
    }

    fn functions(&self, img: &recomp::image::Image) -> Vec<(u32, u32, String)> {
        // a Ghidra export, when there is one (only function boundaries: fine to commit):
        // recomp::image::load_functions(include_str!("../data/functions.json"))
        let mut code = recomp::discover::Code::new(img);
        recomp::discover::find_functions(&mut code, &[(img.entry, "entry".into())])
    }

    fn smc(&self) -> SmcSpec {
        // self-modifying code beyond `mov [code], x` (see `rtools smc`)
        if pvr() {
            return SmcSpec::default();
        }
        SmcSpec {
            imm_fields: view::imm_fields(),
            ..SmcSpec::default()
        }
    }

    fn code_patches(&self) -> Vec<(u32, &'static [u8], &'static [u8])> {
        if pvr() {
            return Vec::new();
        }
        let mut patches = view::code_patches();
        patches.extend(hooks::code_patches());
        patches
    }

    fn hooks(&self) -> Vec<(u32, recomp::rt::Hook)> {
        if pvr() {
            return pvr::hooks();
        }
        hooks::all()
    }

    #[cfg(feature = "cheats")]
    fn cheats(&self) -> &'static [win32::Cheat] {
        &[
            win32::Cheat {
                name: "effect",
                key: 1,
                run: mixer::next_effect,
            },
            // savestates (test tool): Shift+F5 saves, Shift+F9 loads (a race, same track)
            win32::Cheat {
                name: "save",
                key: 5,
                run: win32::platform::savestate::save,
            },
            win32::Cheat {
                name: "load",
                key: 9,
                run: win32::platform::savestate::load,
            },
        ]
    }

    /// The track's file: a savestate is only for the track it was made on.
    fn is_mission_file(&self, name: &str) -> bool {
        name.contains("\\circuits\\") && name.ends_with(".bl4")
    }

    fn on_savestate_load(&self) {
        frames::after_load();
    }

    fn joystick_axes(&self, n: u32, p: &win32::platform::dinput::Pad) -> [f32; 6] {
        pad::joystick_axes(n, p)
    }

    fn pad_keys(&self) -> &'static [(u32, &'static str)] {
        pad::keys()
    }

    fn pad_start(&self) -> win32::PadStart {
        pad::start()
    }

    fn pads_as_one(&self) -> bool {
        // every pad drives, but in a split screen race each player has their own (issue #13)
        !pad::split_race()
    }

    fn options(&self) -> Vec<win32::platform::options::Page> {
        options::pages()
    }

    fn glide(&self) -> Option<&'static dyn win32::GlideExt> {
        if pvr() {
            return Some(&PVR_PACING);
        }
        Some(&PACING)
    }

    fn on_start(&self) {
        if !pvr() {
            recomp::image::set_symbols(include_str!("../data/symbols.txt"));
        }
        write_ubi_ini();
        if pvr() {
            write_sglhw_ini();
            win32::platform::sgl_list::set_tween(frames::tween);
        }
    }
}

/// The PowerVR driver's settings (Windows' folder, sglhw.ini), which the PowerVR build reads:
/// the board's tile size, [Default] SW_XRegionSize and SW_YRegionSize. Without them it divided
/// by 0 when a race started (0x49db22). 32 x 32: the board's 32 cells a row, the driver's own
/// handling of 32 (`Source/win32/hwdevice.c` of the published SGL).
fn write_sglhw_ini() {
    let path = win32::platform::host_path(r"C:\WINDOWS\sglhw.ini");
    if path.exists() {
        return;
    }
    let text = "[Default]
SW_XRegionSize=32
SW_YRegionSize=32
";
    if let Err(e) = std::fs::write(&path, text) {
        eprintln!("warn: {}: {e}", path.display());
    }
}

/// What Ubi Soft's installer (UBISETUP.EXE) leaves in the Windows folder's UbiSoft\Ubi.ini, made
/// when it is missing. The game reads its folder (followed directly by "data\loader.exe", so
/// with a backslash at the end), the language and the installation type: the number of the
/// CONFIG in INSTDATA\UBI.INS (33: "3Dfx : Large installation", everything on the hard disk).
/// The folder and the language are set at every start (the language: the menu's choice,
/// `options::language`); the game reads them only at its start.
fn write_ubi_ini() {
    let path = win32::platform::host_path(r"C:\WINDOWS\UbiSoft\Ubi.ini");
    let old = std::fs::read_to_string(&path)
        .unwrap_or_else(|_| "[POD2_0]\r\nConfiguration=33\r\n".to_string());
    // older versions wrote the folder with "r" after its backslash: the game took its files from
    // the CD drive instead
    let text = with_value(&old, "Directory", &format!("{}\\", ID.install_dir));
    let text = with_value(&text, "Language", options::language());
    if text == old && path.exists() {
        return;
    }
    let written = path
        .parent()
        .map_or(Ok(()), std::fs::create_dir_all)
        .and_then(|_| std::fs::write(&path, text));
    if let Err(e) = written {
        eprintln!("warn: {}: {e}", path.display());
    }
}

/// Set `key=value` in Ubi.ini (the game reads it at its start: set its running value too).
pub fn set_ubi_value(key: &str, value: &str) {
    let path = win32::platform::host_path(r"C:\WINDOWS\UbiSoft\Ubi.ini");
    let old = std::fs::read_to_string(&path).unwrap_or_else(|_| "[POD2_0]\r\n".to_string());
    if let Err(e) = std::fs::write(&path, with_value(&old, key, value)) {
        eprintln!("warn: {}: {e}", path.display());
    }
}

/// An .ini file's text with `key=value` in its first section (replaced, or added after the
/// section's first line).
fn with_value(text: &str, key: &str, value: &str) -> String {
    let line = format!("{key}={value}");
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    let is_key = |l: &str| {
        l.split_once('=')
            .is_some_and(|(k, _)| k.trim().eq_ignore_ascii_case(key))
    };
    match lines.iter().position(|l| is_key(l)) {
        Some(k) => lines[k] = line,
        None => lines.insert(1.min(lines.len()), line),
    }
    let mut out = lines.join("\r\n");
    out.push_str("\r\n");
    out
}

/// The frame pace (F10: VSync, Max FPS). The game swaps without waiting for the display
/// (grBufferSwap(0)). In a race the logic has a fixed rate and pictures come in between
/// (`frames.rs`); in the menus the time step is the real time in whole milliseconds
/// (`hooks::frame_time_step`): there at most 1000 pictures a second, or they run fast again.
/// A race's pictures have no such limit.
struct Pacing;

static PACING: Pacing = Pacing;

/// The wait for a picture's turn (both builds).
fn pace() {
    let shortest = if frames::in_race() {
        std::time::Duration::ZERO
    } else {
        std::time::Duration::from_millis(1)
    };
    win32::platform::frame_limit::pace(&frames::PACER, shortest);
}

impl win32::GlideExt for Pacing {
    fn before_shown(&self) {
        subpixel::picture_done();
        pace();
    }
    fn vertex(&self, x: f32, y: f32, oow: f32) -> Option<(f32, f32)> {
        subpixel::vertex(x, y, oow)
    }
    fn aspect(&self, window: Option<f32>) -> f32 {
        wide::aspect(window)
    }
}

/// The PowerVR build's frame pace: the same (its pictures go through our Glide too), without
/// the 3dfx build's vertices and widescreen.
struct PvrPacing;

static PVR_PACING: PvrPacing = PvrPacing;

impl win32::GlideExt for PvrPacing {
    fn before_shown(&self) {
        pace();
    }
}

pub static GAME: MyGame = MyGame;
