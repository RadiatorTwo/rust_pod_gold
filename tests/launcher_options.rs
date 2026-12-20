//! The launcher shows the settings in a window of its own (eframe's event loop, winit allows
//! one per program): asking the rows what they show must not open the framework's.

use winit::event_loop::EventLoop;

#[test]
fn rows_are_shown_beside_another_event_loop() {
    win32::game::set(&rust_pod_gold::GAME);
    win32::platform::set_game_dir(std::env::temp_dir().join("rust_pod_gold_no_such_folder"));
    let mut b = EventLoop::builder();
    #[cfg(windows)]
    winit::platform::windows::EventLoopBuilderExtWindows::with_any_thread(&mut b, true);
    #[cfg(target_os = "linux")]
    winit::platform::x11::EventLoopBuilderExtX11::with_any_thread(&mut b, true);
    // no display (a build machine): the launcher cannot run there either
    let Ok(_launcher) = b.build() else { return };
    for page in win32::game::game().options() {
        for row in page.rows.iter().filter(|r| !r.run_only) {
            if let Some((choices, cur)) = row.saved_choices((1920, 1080)) {
                assert!(cur < choices.len(), "{}: choice {cur} of {}", row.name, choices.len());
            }
        }
    }
}
