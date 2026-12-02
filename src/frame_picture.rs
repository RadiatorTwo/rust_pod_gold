//! Pictures the game copies into Glide's LFB (0x4a5e50): the intro's frame
//! (DATA\BINARY\VIDEO\PLAK3DFX.BBM, 24 bits, from 0x461118) and the videos' frames (24 bits,
//! from 0x48fbd8), scaled, as 565 words.
//!
//! The Glide layer hands out the LFB filled with `LFB_UNTOUCHED` and draws only the words that
//! changed: a pixel whose colour came out as that word was not drawn, and what was there
//! before showed through (the frame had ~500 white dots and dashes along its parts' edges, in
//! its dark colours). Such source colours get one step of green more while the picture is
//! copied (8, 4, 8 becomes 8, 8, 8), then the source is put back.
//!
//! The arguments: eax the source's top row (rows go down in memory: a bottom-up DIB), edx its
//! width, ebx its height, ecx the place's x; on the stack the place's y, the bits per pixel
//! (8: the palette's index, 4 bytes B, G, R per entry; 24: B, G, R, rows not padded), the
//! palette, the width and height drawn.

use recomp::rt::{Cpu, EAX, EBX, EDX, call_original};
use recomp::ver::Us;
use win32::platform::glide::LFB_UNTOUCHED;
use win32::platform::{arg, mem};

/// Copies a picture scaled into Glide's LFB.
pub const BLIT: Us = Us(0x4a5e50);

/// The 565 word the copy makes of a pixel (B, G, R).
fn word(b: u8, g: u8, r: u8) -> u16 {
    (r as u16 >> 3) << 11 | (g as u16 >> 2) << 5 | b as u16 >> 3
}

/// The colours (B, G, R at `at`, `step` bytes apart) that would come out as `LFB_UNTOUCHED` get
/// one step of green more; their places and old green are returned.
fn avoid_untouched(at: u32, count: u32, step: u32) -> Vec<(u32, u8)> {
    let m = mem();
    let bytes = m.slice(at, (count * step) as usize);
    let mut changed = Vec::new();
    for (k, p) in bytes.chunks_exact_mut(step as usize).enumerate() {
        if word(p[0], p[1], p[2]) == LFB_UNTOUCHED {
            changed.push((at + k as u32 * step + 1, p[1]));
            p[1] = (p[1] & 0xfc) + 4;
        }
    }
    changed
}

pub fn blit(c: &mut Cpu) {
    let (top, w, h) = (c.r[EAX], c.r[EDX], c.r[EBX]);
    let changed = match arg(c, 1) {
        8 => avoid_untouched(arg(c, 2), 256, 4),
        24 if w > 0 && h > 0 => avoid_untouched(top - (h - 1) * w * 3, w * h, 3),
        _ => Vec::new(),
    };
    call_original(c, BLIT.at());
    let m = mem();
    for (a, g) in changed {
        m.wr8(a, g);
    }
}
