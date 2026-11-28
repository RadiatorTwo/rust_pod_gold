//! POD Gold recompiled to native code with recomp_kit.
//!
//! ```text
//! rust_pod_gold [path to the EXE]     the game (default: game_files next to the program)
//! ```

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod hooks;
mod options;

use recomp::smc::SmcSpec;
use recomp::ver::Version;
use win32::{Game, Identity};

/// The versions of the game's EXE this port knows; the first is the reference version: every
/// address in this crate (hooks, symbols.txt) is one of its addresses (`Us(0x...)`).
static VERSIONS: [Version; 1] = [Version {
    // WPOD3DFX.EXE of POD Gold (Glide, no MMX), 1997-10-25, 1194496 bytes
    sha256: "031f003e3682f1204fed702d0bad9bf797cf5777c7aae84566dfbda78afccbe7",
    name: "Gold",
    map: None,
}];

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

struct MyGame;

impl Game for MyGame {
    fn identity(&self) -> &'static Identity {
        &ID
    }

    fn functions(&self, img: &recomp::image::Image) -> Vec<(u32, u32, String)> {
        // a Ghidra export, when there is one (only function boundaries: fine to commit):
        // recomp::image::load_functions(include_str!("../data/functions.json"))
        let mut code = recomp::discover::Code::new(img);
        recomp::discover::find_functions(&mut code, &[(img.entry, "entry".into())])
    }

    fn smc(&self) -> SmcSpec {
        // self-modifying code beyond `mov [code], x` (see `rtools smc`)
        SmcSpec::default()
    }

    fn hooks(&self) -> Vec<(u32, recomp::rt::Hook)> {
        hooks::all()
    }

    fn options(&self) -> Vec<win32::platform::options::Page> {
        options::pages()
    }

    fn glide(&self) -> Option<&'static dyn win32::GlideExt> {
        Some(&PACING)
    }

    fn on_start(&self) {
        recomp::image::set_symbols(include_str!("../data/symbols.txt"));
        write_ubi_ini();
    }
}

/// What Ubi Soft's installer (UBISETUP.EXE) leaves in the Windows folder's UbiSoft\Ubi.ini, made
/// when it is missing. The game reads its folder (followed directly by "data\loader.exe", so
/// with a backslash at the end), the language and the installation type: the number of the
/// CONFIG in INSTDATA\UBI.INS (33: "3Dfx : Large installation", everything on the hard disk).
/// The language is set at every start (the menu's choice, `options::language`); the game reads
/// it only at its start.
fn write_ubi_ini() {
    let path = win32::platform::host_path(r"C:\WINDOWS\UbiSoft\Ubi.ini");
    let old = std::fs::read_to_string(&path).unwrap_or_else(|_| {
        format!(
            "[POD2_0]\r\nDirectory={}\\r\nLanguage=\r\nConfiguration=33\r\n",
            ID.install_dir
        )
    });
    let text = with_value(&old, "Language", options::language());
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

/// The frame pace. The game swaps without waiting for the display (grBufferSwap(0)) and takes
/// at least 700/65 ms per frame as its time step (0x4b0554): above ~93 pictures a second the
/// race ran faster than real time (at 1000 fps, ten times: the race clock, the cars). The
/// menu's frame rate limit is at most 90. With vsync the pictures keep to the display's
/// refreshes, one every n refreshes; without, they come at the limit.
struct Pacing(win32::platform::tween::Pacer);

static PACING: Pacing = Pacing(win32::platform::tween::Pacer::new());

impl win32::GlideExt for Pacing {
    fn before_shown(&self) {
        let min = options::min_period();
        if !options::vsync() {
            win32::platform::gl::set_vsync(false);
            return self.0.pace(min);
        }
        win32::platform::gl::set_vsync(true);
        let refresh = win32::platform::window::vblank();
        let period = match refresh {
            // the fewest refreshes not shorter than the limit's period (a little shorter is
            // fine: 60 fps on a 60.01 Hz display)
            Some((_, every)) if !every.is_zero() => {
                every * (min.div_duration_f64(every) - 0.02).ceil().max(1.0) as u32
            }
            _ => min,
        };
        self.0.pace_on(period, refresh);
    }
}

static GAME: MyGame = MyGame;

fn main() {
    win32::run(&GAME)
}
