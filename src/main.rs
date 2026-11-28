//! POD Gold recompiled to native code with recomp_kit.
//!
//! ```text
//! rust_pod_gold [path to the EXE]     the game (default: game_files next to the program)
//! ```

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod hooks;

use std::time::Duration;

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
    // files and folders next to the EXE without which the game cannot start
    required: &[],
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
fn write_ubi_ini() {
    let path = win32::platform::host_path(r"C:\WINDOWS\UbiSoft\Ubi.ini");
    if path.exists() {
        return;
    }
    let text = format!(
        "[POD2_0]\r\nDirectory={}\\\r\nLanguage=German\r\nConfiguration=33\r\n",
        ID.install_dir
    );
    let written = path
        .parent()
        .map_or(Ok(()), std::fs::create_dir_all)
        .and_then(|_| std::fs::write(&path, text));
    if let Err(e) = written {
        eprintln!("warn: {}: {e}", path.display());
    }
}

/// The frame pace. The game swaps without waiting for the display (grBufferSwap(0)) and takes
/// at least 700/65 ms per frame as its time step (0x4b0554): above ~93 pictures a second the
/// race ran faster than real time (at 1000 fps, ten times: the race clock, the cars). The
/// pictures keep to the display's refreshes, one every n refreshes, at least 11 ms apart.
struct Pacing(win32::platform::tween::Pacer);

static PACING: Pacing = Pacing(win32::platform::tween::Pacer::new());

/// The shortest time between two pictures (90 a second).
const MIN_PERIOD: Duration = Duration::from_millis(11);

impl win32::GlideExt for Pacing {
    fn before_shown(&self) {
        let refresh = win32::platform::window::vblank();
        let period = match refresh {
            Some((_, every)) if !every.is_zero() => {
                every * MIN_PERIOD.div_duration_f64(every).ceil() as u32
            }
            _ => Duration::from_secs(1) / 60,
        };
        self.0.pace_on(period, refresh);
    }
}

static GAME: MyGame = MyGame;

fn main() {
    win32::run(&GAME)
}
