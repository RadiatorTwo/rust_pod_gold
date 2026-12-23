//! The race's pictures written down to measure how evenly it moves (`RUSTPODGOLD_PACELOG=file`,
//! issue #22): a line for each drawn scene with the time it is shown at, where between the
//! logic frames it is and where the first view's camera is drawn. Even motion: the camera's way
//! from one line to the next divided by the time between them stays the same.
//!
//! Columns: the time shown (µs from the first line), `L` the logic frame's own drawing or `P` a
//! picture between frames, the newest logic frame, alpha (1/256 of a frame, `-` none), the
//! camera's place (16.16), how many cars and cameras were drawn as the memory has them (no
//! frame before to come from, or a jump). A line `# skip a b`: the logic went from frame a to b.

use std::fs::File;
use std::io::{BufWriter, Write};
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

struct Log {
    out: BufWriter<File>,
    start: Instant,
    lines: u32,
}

fn log() -> Option<&'static Mutex<Log>> {
    static LOG: OnceLock<Option<Mutex<Log>>> = OnceLock::new();
    LOG.get_or_init(|| {
        let path = recomp::config::env("PACELOG").filter(|p| !p.is_empty())?;
        let out = BufWriter::new(File::create(path).ok()?);
        Some(Mutex::new(Log {
            out,
            start: Instant::now(),
            lines: 0,
        }))
    })
    .as_ref()
}

pub fn on() -> bool {
    log().is_some()
}

fn line(text: std::fmt::Arguments) {
    let Some(l) = log() else { return };
    let mut l = l.lock().unwrap();
    let _ = writeln!(l.out, "{text}");
    l.lines += 1;
    if l.lines % 64 == 0 {
        let _ = l.out.flush();
    }
}

/// A scene drawn for `shown`.
pub fn scene(
    shown: Instant,
    picture: bool,
    frame: u64,
    alpha: Option<u32>,
    camera: [i32; 3],
    plain: u32,
) {
    let Some(l) = log() else { return };
    let start = l.lock().unwrap().start;
    let t = shown.saturating_duration_since(start).as_micros();
    let kind = if picture { 'P' } else { 'L' };
    let alpha = alpha.map_or("-".to_string(), |a| a.to_string());
    let [x, y, z] = camera;
    line(format_args!("{t} {kind} {frame} {alpha} {x} {y} {z} {plain}"));
}

/// The logic left frames out (too slow for its rate).
pub fn skip(from: u64, to: u64) {
    line(format_args!("# skip {from} {to}"));
}
