//! The cars' shadows on the ground.
//!
//! The race's scene (0x49d4a0) places each car's shadow first (0x4be808: eax the car's group,
//! edx the sector the car's physics is in, [record + 0xf4]): 0x4be310 looks in that sector's
//! polygons for the one under the group's place ([group + 0x6c]); found, it is noted in
//! [group + 0x40] (or [group + 0x3c]) and the shadow takes its height and slope. The shadow
//! (0x427078, per car and view) is drawn only with one of them noted. The group's place is the
//! model's origin, not the point the physics picks the sector by: near the end of a sector it
//! has left that sector's polygons a few logic frames before the physics moves on, and the
//! shadow vanished for that long (Beltane, a straight after the start: 7 frames). Not found
//! there, the sectors whose box holds the place are tried too.
//!
//! Setting (F10, Advanced): `ShadowGround`, on by default; off: the original's.

use recomp::rt::{Cpu, EAX, EDX, call_original};
use recomp::ver::Us;
use std::sync::atomic::{AtomicBool, Ordering};
use win32::platform::mem;
use win32::platform::setting::Setting;
use win32::platform::tween::call_regs;

pub static SHADOW_GROUND: Setting = Setting::new("ShadowGround", "SHADOW_GROUND", true);

/// A car's shadow placed on the ground under it (eax the group, edx a sector).
pub const PLACE: Us = Us(0x4be808);
/// The sectors: [SECTORS] an array of [SECTOR_COUNT] records of SECTOR bytes, each with its
/// box (min x, y, z, max x, y, z; 16.16) at BOX.
const SECTORS: Us = Us(0x57ef78);
const SECTOR_COUNT: Us = Us(0x57ef74);
const SECTOR: u32 = 0x58;
const BOX: u32 = 0x10;
/// In a group: its place (16.16), the ground polygons found under it, its meshes' count.
const PLACE_AT: u32 = 0x6c;
const FOUND: [u32; 2] = [0x3c, 0x40];
const MESHES: u32 = 8;

/// The other sectors are being tried: the calls go through this hook again (`call_regs`),
/// and must not try further (each miss had tried every sector again, a stack overflow).
static TRYING: AtomicBool = AtomicBool::new(false);

pub fn place(c: &mut Cpu) {
    let (group, sector) = (c.r[EAX], c.r[EDX]);
    call_original(c, PLACE.at());
    if TRYING.load(Ordering::Relaxed) {
        return;
    }
    let m = mem();
    let found = || FOUND.iter().any(|&f| mem().rd32(group + f) != 0);
    if !SHADOW_GROUND.get() || group == 0 || sector == 0 || m.rd32(group + MESHES) == 0 {
        return;
    }
    if found() {
        return;
    }
    let (base, n) = (m.rd32(SECTORS.at()), m.rd32(SECTOR_COUNT.at()));
    if base == 0 || n > 4096 {
        return;
    }
    let (x, y) = (
        m.rd32(group + PLACE_AT) as i32,
        m.rd32(group + PLACE_AT + 4) as i32,
    );
    TRYING.store(true, Ordering::Relaxed);
    for s in (0..n).map(|i| base + i * SECTOR) {
        let lo = |k: u32| m.rd32(s + BOX + 4 * k) as i32;
        let hi = |k: u32| m.rd32(s + BOX + 12 + 4 * k) as i32;
        if s == sector || x < lo(0) || x > hi(0) || y < lo(1) || y > hi(1) {
            continue;
        }
        call_regs(c, PLACE.at(), [group, s, 0, 0]);
        if found() {
            break;
        }
    }
    TRYING.store(false, Ordering::Relaxed);
}
