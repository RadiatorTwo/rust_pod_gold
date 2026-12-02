//! The texture of a clipped polygon half a texel off (a bug of the original). The textured
//! fill functions (0x486ca4, 0x487c3c, 0x487fe8, through 0x488a14) take a polygon two ways: one
//! the game clips (`CLIPPED` set: a corner behind the near plane or beyond the view's edges)
//! has its texture's s taken as it is (0x487c90), one that lies whole in the view has 0x40
//! (half a texel) added to it (0x487f17). When a corner of the square in front of the car went
//! behind the near plane, its texture jumped by half a texel (many pixels that near) and
//! stayed there. Now a clipped polygon gets the half texel too.

use recomp::rt::{Cpu, EAX, EBX, EDX, call_original};
use recomp::ver::Us;
use win32::platform::mem;

/// The textured fill functions with a clipped way: eax the vertices (records of 0x2c, the
/// texture's s at +0xc, t at +8: the track's coordinate bytes * 128), edx their count, ebx the flags.
pub const FILLS: [Us; 3] = [Us(0x486ca4), Us(0x487c3c), Us(0x487fe8)];
/// A byte: the polygon is clipped (set by the caller, 0x491e34).
const CLIPPED: Us = Us(0x6475b1);
/// The flag of a textured polygon.
const TEXTURED: u32 = 0x40;
/// What the unclipped way adds to s.
const HALF_TEXEL: u32 = 0x40;
const RECORD: u32 = 0x2c;

fn fill(c: &mut Cpu, f: Us) {
    let m = mem();
    if m.rd8(CLIPPED.at()) != 0 && c.r[EBX] & TEXTURED != 0 {
        let (records, n) = (c.r[EAX], c.r[EDX]);
        for i in 0..n.min(64) {
            let s = records + i * RECORD + 0xc;
            m.wr32(s, m.rd32(s).wrapping_add(HALF_TEXEL));
        }
    }
    call_original(c, f.at());
}

pub fn fill_0(c: &mut Cpu) {
    fill(c, FILLS[0]);
}

pub fn fill_1(c: &mut Cpu) {
    fill(c, FILLS[1]);
}

pub fn fill_2(c: &mut Cpu) {
    fill(c, FILLS[2]);
}
