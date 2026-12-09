//! The PowerVR build taken from the CD image into a game set up without it
//! (`win32::setup::add_optional`). Needs the player's CD image (POD2_0.CUE in the checkout);
//! without it the test does nothing.

use std::path::Path;

#[test]
fn powervr_build_from_the_image() {
    let image = Path::new(env!("CARGO_MANIFEST_DIR")).join("POD2_0.CUE");
    if !image.is_file() {
        eprintln!("no CD image: skipped");
        return;
    }
    win32::game::set(&rust_pod_gold::GAME);
    let dir = std::env::temp_dir().join(format!("pod_optional_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let exe = dir.join("WPOD3DFX.EXE");
    win32::setup::add_optional(&image, &exe).unwrap();
    let pvr = dir.join("WPODPVR.EXE");
    let known = win32::setup::check(&pvr).map(|v| v.name);
    std::fs::remove_file(&pvr).unwrap();
    std::fs::remove_dir(&dir).unwrap();
    assert_eq!(known, Ok("PowerVR"));
}
