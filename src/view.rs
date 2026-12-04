//! How far and how much of the track is drawn.
//!
//! The game drops every polygon none of whose vertices is nearer than the view depth
//! [0x669b74] (16.16; 800 in a race on Beltane, measured): scenery popped in a few hundred
//! units ahead. Here it is 6000 for every view of a race (the sky is clipped at 12000).
//!
//! What is drawn is the player car's sector and the sectors in its list (precomputed in the
//! track's file, read by 0x4649f4): from the camera behind the car whole surfaces were missing,
//! the clear colour flashed through. While a view is drawn every sector's list holds all
//! sectors: the others first, farthest first, then its own list in its order (the translucent
//! polygons are drawn in that order). Left out are the sectors no list names: the game never
//! draws them, and they are made only of untextured polygons in a flat colour (blue-green and
//! grey walls and road over the real ones, seen on the canyon track). The frustum test (with twice the margin) and the
//! per-polygon tests still cull what is not seen. The logic keeps the track's lists (they decide
//! which objects run). Measured on Beltane straight on: the clear colour showed through ~700
//! pixels a picture (1280x960), now ~150, most of that a face the track itself lacks.
//!
//! The cars: 0x4269b4 picks a car's model by its distance from the camera (the sum of |dx|,
//! |dy|, |dz|): full up to 35, then a simpler one, a simpler one still beyond 70, a sprite
//! beyond 130; a car just ahead of the chase camera turned simple. Here always the full one.
//!
//! Settings (F10, Advanced): `DrawDistance` (the depth, the lists, the frustum's margin),
//! `CarDetail` (the cars' full model), on by default; off: the original's.

use recomp::rt::{Cpu, ESP, call_original};
use recomp::ver::Us;
use win32::platform::mem;
use win32::platform::setting::Setting;

/// The view depth, every sector drawn, the frustum's margin doubled.
pub static DRAW_DISTANCE: Setting = Setting::new("DrawDistance", "DRAW_DISTANCE", true);
/// The cars always with their full model.
pub static CAR_DETAIL: Setting = Setting::new("CarDetail", "CAR_DETAIL", true);

/// One view of the race scene: eax the view.
pub const VIEW_SCENE: Us = Us(0x49ce04);
/// The view depth: polygons wholly beyond it are not drawn.
const FAR: Us = Us(0x669b74);
const FAR_DEPTH: u32 = 6000 << 16;

pub fn view_scene(c: &mut Cpu) {
    crate::wide::before_view(c);
    let m = mem();
    for (at, distance) in LOD_TESTS {
        let d = if CAR_DETAIL.get() {
            i32::MAX as u32
        } else {
            distance
        };
        m.wr32(Us(at).at() + 2, d);
    }
    crate::upright::view(c, |c| {
        if DRAW_DISTANCE.get() {
            far_view(c);
        } else {
            call_original(c, VIEW_SCENE.at());
        }
    });
    crate::wide::after_view();
}

/// The view with the view depth and every sector.
fn far_view(c: &mut Cpu) {
    let m = mem();
    m.wr32(FAR.at(), FAR_DEPTH);
    let lists = LISTS.lock().unwrap().clone();
    // the lists are still the track's (not another track's since)
    let ok = !lists.is_empty() && lists.iter().all(|v| m.rd32(v.sector + LIST) == v.own.1);
    if ok {
        for v in &lists {
            m.wr32(v.sector + LIST_COUNT, v.count);
            m.wr32(v.sector + LIST, v.list);
        }
    }
    call_original(c, VIEW_SCENE.at());
    if ok {
        for v in &lists {
            m.wr32(v.sector + LIST_COUNT, v.own.0);
            m.wr32(v.sector + LIST, v.own.1);
        }
    }
}

/// A sector's list while a view is drawn, and the track's own (count, pointer).
#[derive(Clone)]
struct List {
    sector: u32,
    count: u32,
    list: u32,
    own: (u32, u32),
}

/// Reads the sectors' visibility lists from the track's file.
pub const VISIBILITY_LOAD: Us = Us(0x4649f4);
/// The sectors: [SECTORS] an array of [SECTOR_COUNT] records of SECTOR bytes.
const SECTORS: Us = Us(0x57ef78);
const SECTOR_COUNT: Us = Us(0x57ef74);
const SECTOR: u32 = 0x58;
/// In a sector: its box (min x, y, z, max x, y, z; 16.16) and its list (count, pointer to
/// sector pointers).
const BOX: u32 = 0x10;
const LIST_COUNT: u32 = 0x28;
const LIST: u32 = 0x2c;
/// The lists for drawing, of the last track read.
static LISTS: std::sync::Mutex<Vec<List>> = std::sync::Mutex::new(Vec::new());

pub fn visibility_load(c: &mut Cpu) {
    let mut lists = LISTS.lock().unwrap();
    for v in lists.drain(..) {
        win32::platform::free(v.list);
    }
    call_original(c, VISIBILITY_LOAD.at());
    // a track is loaded: a race starts (savestates take its fingerprint at its first step)
    win32::platform::savestate::level_start();
    let m = mem();
    let (base, n) = (m.rd32(SECTORS.at()), m.rd32(SECTOR_COUNT.at()));
    if base == 0 || n == 0 || n > 4096 {
        return;
    }
    let sector = |i: u32| base + i * SECTOR;
    let centre = |s: u32| -> [f64; 3] {
        std::array::from_fn(|k| {
            let lo = m.rd32(s + BOX + 4 * k as u32) as i32 as f64;
            let hi = m.rd32(s + BOX + 12 + 4 * k as u32) as i32 as f64;
            (lo + hi) / 2.0
        })
    };
    // a sector's own list; sectors beyond the file's lists have none (their count is not set)
    let own_list = |s: u32| -> Vec<u32> {
        let (count, pointer) = (m.rd32(s + LIST_COUNT), m.rd32(s + LIST));
        if pointer == 0 || count > n {
            Vec::new()
        } else {
            (0..count).map(|k| m.rd32(pointer + 4 * k)).collect()
        }
    };
    // the sectors some list names (the others are flat-coloured stand-ins the game never draws)
    let listed: std::collections::HashSet<u32> = (0..n).flat_map(|i| own_list(sector(i))).collect();
    for i in 0..n {
        let s = sector(i);
        let (count, pointer) = (m.rd32(s + LIST_COUNT), m.rd32(s + LIST));
        let own = own_list(s);
        let at = centre(s);
        let dist = |o: u32| {
            let p = centre(o);
            (0..3).map(|k| (p[k] - at[k]).powi(2)).sum::<f64>()
        };
        let mut others: Vec<u32> = (0..n)
            .map(sector)
            .filter(|&o| o != s && listed.contains(&o) && !own.contains(&o))
            .collect();
        others.sort_by(|&a, &b| dist(b).total_cmp(&dist(a)));
        others.extend(&own);
        // not from the game's own heap (a pool too small for these)
        let list = win32::platform::alloc(4 * others.len() as u32);
        if list == 0 {
            break;
        }
        for (k, &o) in others.iter().enumerate() {
            m.wr32(list + 4 * k as u32, o);
        }
        lists.push(List {
            sector: s,
            count: others.len() as u32,
            list,
            own: (count, pointer),
        });
    }
}

/// 0x4269b4's three distance tests (`cmp edi, distance`, then `jg` to a simpler model): their
/// distances are read at run time (`imm_fields`), the largest one with `CAR_DETAIL`.
const LOD_TESTS: [(u32, u32); 3] = [
    (0x426abf, 0x82_0000),
    (0x426b4a, 0x46_0000),
    (0x426b70, 0x23_0000),
];

pub fn imm_fields() -> Vec<u32> {
    LOD_TESTS.iter().map(|&(a, _)| Us(a).at()).collect()
}

/// The alpha of the full model's dark polygons ((distance >> 6) * 225 / 0x8c00 + 30, 255 at
/// 35) takes the distance as at most 35: beyond it went past 255 (the full model only came
/// that far with `CAR_DETAIL`; nearer, the same).
pub fn code_patches() -> Vec<(u32, &'static [u8], &'static [u8])> {
    vec![(
        Us(0x426b7c).at(),
        // mov edx,edi; sar edx,6; edx *= 225 (lea, sub, shl, add); mov ecx,8c00h;
        // mov eax,edx; cdq; idiv ecx; add eax,1eh
        &[
            0x89, 0xfa, 0xc1, 0xfa, 0x06, 0x8d, 0x04, 0xd5, 0x00, 0x00, 0x00, 0x00, 0x29, 0xd0,
            0xc1, 0xe0, 0x05, 0x01, 0xc2, 0xb9, 0x00, 0x8c, 0x00, 0x00, 0x89, 0xd0, 0xc1, 0xfa,
            0x1f, 0xf7, 0xf9, 0x83, 0xc0, 0x1e,
        ],
        // mov eax,edi; cmp eax,230000h; jbe +5; mov eax,230000h; sar eax,6;
        // imul eax,eax,225; cdq; mov ecx,8c00h; idiv ecx; add eax,1eh
        &[
            0x89, 0xf8, 0x3d, 0x00, 0x00, 0x23, 0x00, 0x76, 0x05, 0xb8, 0x00, 0x00, 0x23, 0x00,
            0xc1, 0xf8, 0x06, 0x69, 0xc0, 0xe1, 0x00, 0x00, 0x00, 0x99, 0xb9, 0x00, 0x8c, 0x00,
            0x00, 0xf7, 0xf9, 0x83, 0xc0, 0x1e,
        ],
    )]
}

/// The frustum test of a sphere (stdcall: dx, dy, dz from the camera, radius; 16.16): 0 when it
/// lies beyond one of the view's four sides (the planes have a margin of only ~5 %).
pub const FRUSTUM: Us = Us(0x457c98);

/// The sphere twice as large: what lies at the view's edges is not dropped.
pub fn frustum(c: &mut Cpu) {
    if !DRAW_DISTANCE.get() {
        return call_original(c, FRUSTUM.at());
    }
    let m = mem();
    let r = c.r[ESP] + 16;
    m.wr32(r, (m.rd32(r) as i32).saturating_mul(2) as u32);
    call_original(c, FRUSTUM.at());
}
