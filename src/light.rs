//! The track's lighting without its empty light groups.
//!
//! 0x425e88 lights the points of a drawn track part (eax the part, ebx its light data, ecx and
//! two stack arguments), each point's light a dword into the buffer 0x656a30. For each point it
//! goes through all of the part's light groups ([ebx + 0x28] of them, pointers at [ebx +
//! 0x2c]; a group's lights at +0x30: records, count) and adds what each light gives (0x4dabb0).
//! In a race on Beltane a part has ~140 groups, ~9 of them with lights: the empty ones' calls
//! were about a fifth of the game thread. While it runs the part's list holds only the groups
//! with lights, in their order (the sum is of whole numbers: the same result, compared over
//! 300000 parts: lights and registers alike); then the list is put back.

use recomp::rt::{Cpu, EBX, call_original};
use recomp::ver::Us;
use std::sync::atomic::{AtomicU32, Ordering};
use win32::platform::{alloc, mem};

pub const LIGHT_PART: Us = Us(0x425e88);
const GROUP_COUNT: u32 = 0x28;
const GROUPS: u32 = 0x2c;
/// In a group: its lights (records, count).
const LIGHTS: u32 = 0x30;

/// The most groups a part's list holds here (more: the game's list as it is).
const MAX_GROUPS: u32 = 1024;
/// Guest memory for the shortened list.
static LIST: AtomicU32 = AtomicU32::new(0);

pub fn light_part(c: &mut Cpu) {
    let m = mem();
    let data = c.r[EBX];
    let (count, groups) = if data == 0 {
        (0, 0)
    } else {
        (m.rd32(data + GROUP_COUNT), m.rd32(data + GROUPS))
    };
    if count == 0 || count > MAX_GROUPS || groups == 0 {
        call_original(c, LIGHT_PART.at());
        return;
    }
    let mut list = LIST.load(Ordering::Relaxed);
    if list == 0 {
        list = alloc(4 * MAX_GROUPS);
        LIST.store(list, Ordering::Relaxed);
    }
    let mut kept = 0;
    for k in 0..count {
        let g = m.rd32(groups + 4 * k);
        if g != 0 && m.rd32(g + LIGHTS + 4) != 0 {
            m.wr32(list + 4 * kept, g);
            kept += 1;
        }
    }
    m.wr32(data + GROUP_COUNT, kept);
    m.wr32(data + GROUPS, list);
    call_original(c, LIGHT_PART.at());
    m.wr32(data + GROUP_COUNT, count);
    m.wr32(data + GROUPS, groups);
}
