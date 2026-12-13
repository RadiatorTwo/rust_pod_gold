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
//!
//! The lights there are cones (0x4dabf8, x87): a group's sum (0x4dabb0) is done here in
//! doubles, the same operations in the same order (the game's x87 rounds to 53 bits: the same
//! bits, compared over 71 million sums: sums, registers, its scratch double). Groups with a
//! light of another kind run the game's.

use recomp::rt::{Cpu, EBX, ECX, EDI, EDX, ESI, ESP, call_original};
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

/// A group's lights summed: esi the list (records, count), edi the point (3 x i32), ecx the
/// sum (an i32 each light's part is added to). Each record's function ([record + 0x3c]) is
/// called with esi the record (it advances esi by 0x40) and gives its part in ebx. Leaves esi
/// and edx at the list's end, ebx the last part.
pub const LIGHT_SUM: Us = Us(0x4dabb0);
/// The light records' function of the lights here (a cone).
const CONE: Us = Us(0x4dabf8);
const RECORD: u32 = 0x40;
const CALL: u32 = 0x3c;
/// 0x4dabf8's constants (doubles) and its scratch double.
const K_SCALE: Us = Us(0x4f19d0);
const K_NEAR: Us = Us(0x4f19b0);
const K_ROUND: Us = Us(0x4f19d8);
const SCRATCH: Us = Us(0x4f19a0);

fn rd_f64(a: u32) -> f64 {
    let m = mem();
    f64::from_bits(m.rd32(a) as u64 | (m.rd32(a + 4) as u64) << 32)
}

fn wr_f64(a: u32, v: f64) {
    let m = mem();
    m.wr32(a, v.to_bits() as u32);
    m.wr32(a + 4, (v.to_bits() >> 32) as u32);
}

/// 0x4dabf8: a cone light's part at point `p` (record `rec`; its light's place at [rec + 8]
/// +0, its axes at +0xc (x row), +0x18 (y row), +0x24 (depth row); i32), the same operations
/// in the same order in doubles. Also its scratch double, as it leaves it (None: untouched).
fn cone(rec: u32, p: [i32; 3], k: (f64, f64, f64)) -> (u32, Option<f64>) {
    let m = mem();
    let o = m.rd32(rec + 8);
    let i = |a: u32| m.rd32(a) as i32 as f64;
    let (k_scale, k_near, k_round) = k;
    let dx = p[0] as f64 - i(o);
    let dy = p[1] as f64 - i(o + 4);
    let dz = p[2] as f64 - i(o + 8);
    let depth = (i(o + 0x28) * dy + i(o + 0x24) * dx + i(o + 0x2c) * dz) * k_scale;
    let reach = i(rec + 0xc);
    if !(reach > depth) || k_near >= depth {
        return (0, None);
    }
    let d2 = depth * depth;
    let u = (i(o + 0x10) * dy + i(o + 0xc) * dx + i(o + 0x14) * dz) * k_scale;
    let v = (i(o + 0x18) * dx + i(o + 0x1c) * dy + i(o + 0x20) * dz) * k_scale;
    let w = d2 * rd_f64(rec + 0x28) - u * u;
    let v2 = v * v;
    if v2 >= w {
        return (0, Some(d2));
    }
    let y = (w - v2) * rd_f64(rec + 0x30) * i(rec + 0x10) + k_round;
    (y.to_bits() as u32, Some(y))
}

/// The lights shining on every lit point (records, count), camera space: the cars' and the
/// like (empty on Beltane).
pub const GLOBAL_LIGHTS: Us = Us(0x4fc99c);

/// The cones of light lists (each: records, count) for the vertex shader (`glide::Lights`)
/// into `out`; false when a light is not a cone, a cone would darken, or there are too many.
pub fn shader_cones(lists: &[u32], out: &mut Vec<[f32; 16]>) -> bool {
    let m = mem();
    out.clear();
    let k_scale = rd_f64(K_SCALE.at());
    // 0x4dabf8 rounds by adding 1.5 * 2^52: its low dword is then the whole number
    if rd_f64(K_ROUND.at()) != 6755399441055744.0 {
        return false;
    }
    let cone_at = CONE.at();
    for &list in lists {
        let (records, n) = (m.rd32(list), m.rd32(list + 4));
        for r in 0..n {
            let rec = records + r * RECORD;
            if m.rd32(rec + CALL) != cone_at || out.len() == win32::platform::glide::MAX_CONES {
                return false;
            }
            let o = m.rd32(rec + 8);
            let i = |a: u32| m.rd32(a) as i32 as f64;
            let strength = rd_f64(rec + 0x30) * i(rec + 0x10);
            let width = rd_f64(rec + 0x28);
            if !(strength >= 0.0) || !width.is_finite() {
                return false;
            }
            // a row per camera unit (the game's are per 1/65536)
            let row = |a: u32, b: u32, c: u32| [i(o + a), i(o + b), i(o + c)].map(|v| (v * k_scale * 65536.0) as f32);
            let (u, v, d) = (row(0xc, 0x10, 0x14), row(0x18, 0x1c, 0x20), row(0x24, 0x28, 0x2c));
            out.push([
                (i(o) / 65536.0) as f32,
                (i(o + 4) / 65536.0) as f32,
                (i(o + 8) / 65536.0) as f32,
                i(rec + 0xc) as f32,
                u[0],
                u[1],
                u[2],
                width as f32,
                v[0],
                v[1],
                v[2],
                strength as f32,
                d[0],
                d[1],
                d[2],
                0.0,
            ]);
        }
    }
    true
}

/// The cones' nearest depth (0x4dabf8's).
pub fn k_near() -> f64 {
    rd_f64(K_NEAR.at())
}

pub fn light_sum(c: &mut Cpu) {
    let m = mem();
    let (list, point, sum) = (c.r[ESI], c.r[EDI], c.r[ECX]);
    let (records, n) = (m.rd32(list), m.rd32(list + 4));
    let cone_at = CONE.at();
    if (0..n).any(|k| m.rd32(records + k * RECORD + CALL) != cone_at) {
        call_original(c, LIGHT_SUM.at());
        return;
    }
    let p = [0, 4, 8].map(|o| m.rd32(point + o) as i32);
    let k = (
        rd_f64(K_SCALE.at()),
        rd_f64(K_NEAR.at()),
        rd_f64(K_ROUND.at()),
    );
    let start = m.rd32(sum);
    let mut total = start;
    let mut last = c.r[EBX];
    let mut scratch = None;
    for r in 0..n {
        let (part, s) = cone(records + r * RECORD, p, k);
        total = total.wrapping_add(part);
        last = part;
        scratch = s.or(scratch);
    }
    let end = records.wrapping_add(n << 6);
    m.wr32(sum, total);
    if let Some(s) = scratch {
        wr_f64(SCRATCH.at(), s);
    }
    if n > 0 {
        c.r[EBX] = last;
    }
    c.r[ESI] = end;
    c.r[EDX] = end;
    c.r[ESP] += 4;
}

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
