//! PowerVR SGL (sgl.dll of the PCX1/PCX2 boards) drawn through our Glide (`glide.rs`). A game
//! loads sgl.dll itself and takes its functions with GetProcAddress (`proc_address`); the
//! DLL is always there, beside glide2x.dll: the game's own menu chooses between them.
//!
//! Only the "SGL Direct" part games used is here: textures (`sgl_create_texture` from an
//! intermediate map of 8-bit RGBA, or a map in the board's own form: 16-bit texels in
//! twiddled order, made earlier by `sgl_preprocess_texture` or kept on disk by a game), and
//! triangles and quads of D3D-like vertices (`SGLVERTEX`: screen x y, 1/w, colours, u v) with a
//! context (`SGLCONTEXT`) that says how they are drawn, rendered at `sgltri_render`. The
//! declarations are those of the SGL sources Imagination published
//! (github.com/powervr-graphics/PowerVR-Series1, `Source/sgl.h`, header 1.33; MIT).
//!
//! The board renders a whole frame at once: hidden surfaces are removed per pixel, whatever
//! the order. Here the opaque triangles are drawn first with the depth buffer (1/w, Glide's
//! W-buffer), then the translucent ones in the order they came, tested against it but not
//! writing it. Textures made from 8-bit texels stay at 8 bits (the board had 16: 555, or 4444
//! when translucent).

use super::sgl_list as L;
use super::{Import, alloc, arg, free, glide, log, mem, thunk};
use recomp::rt::{Cpu, ESP};
use std::collections::HashMap;
use std::sync::Mutex;

/// The module handle LoadLibraryA gives for sgl.dll.
pub const MODULE: u32 = 0x1100_0000;

// SGLTRIANGLETYPE flags (SGLCONTEXT.u32Flags)
const GOURAUD: u32 = 0x1;
const TEXTURE: u32 = 0x2;
const HIGHLIGHT: u32 = 0x4;
const GLOBALTRANS: u32 = 0x20;
const VERTEXTRANS: u32 = 0x200;
const FACESIND3DFORMAT: u32 = 0x800;
const DISABLEZBUFFER: u32 = 0x2000;
const AVERAGECOLOUR: u32 = 0x4000;
const VERTEXFOG: u32 = 0x8000;
const BILINEAR: u32 = 0x8_0000;

// sgl_map_types
const MAP_16BIT_MM: u32 = 1;
const MAP_8BIT: u32 = 2;
const MAP_TRANS16: u32 = 3;
const MAP_TRANS16_MM: u32 = 4;

const ERR_BAD_PARAMETER: i32 = -252;
const ERR_BAD_NAME: i32 = -253;

/// Glide's ARGB_8888 (a format of Glide 3 our Glide takes too).
const FMT_ARGB8888: u32 = 0x12;
/// TMU memory for each texture name: a 256x256 texture at 4 bytes a texel.
const TMU_SLOT: u32 = 256 * 256 * 4;
/// TMU addresses of SGL textures start here (past what Glide games use).
const TMU_BASE: u32 = 0x1000_0000;

/// A GrVertex: x y z r g b ooz a oow, tmu 0's sow tow oow (floats).
const GR_VERTEX: u32 = 0x3c;

/// The context's state a batch of triangles is drawn with.
#[derive(Clone, Copy, PartialEq)]
struct Look {
    flags: u32,
    texture: Option<i32>,
    fog: Option<u32>,
    global_alpha: u32,
    cull: bool,
}

impl Look {
    fn translucent(&self, textures: &HashMap<i32, Tex>) -> bool {
        self.flags & (GLOBALTRANS | VERTEXTRANS) != 0
            || self.texture.and_then(|n| textures.get(&n)).is_some_and(|t| t.translucent)
    }
}

/// A triangle's corners as Glide vertices.
type Tri = [[u32; 12]; 3];

struct Batch {
    look: Look,
    tris: Vec<Tri>,
}

struct Tex {
    /// downloaded to Glide yet (only once a screen is open)
    loaded: bool,
    translucent: bool,
    size: u32,
    /// the texels, rgba with alpha 255 opaque (empty: a texture without texels yet)
    rgba: Vec<u8>,
}

struct Sgl {
    textures: HashMap<i32, Tex>,
    batches: Vec<Batch>,
    /// the device's screen, while there is one
    screen: Option<(u32, u32)>,
    /// guest scratch: three GrVertex, a GrTexInfo
    scratch: u32,
    background: [f32; 3],
    /// the 8-bit texels of the maps sgl_preprocess_texture made, by their 16-bit texels
    /// (`processed_key`)
    originals: HashMap<u64, Vec<u8>>,
}

static SGL: Mutex<Option<Sgl>> = Mutex::new(None);

fn with<R>(f: impl FnOnce(&mut Sgl) -> R) -> R {
    let mut g = SGL.lock().unwrap_or_else(|e| e.into_inner());
    let s = g.get_or_insert_with(|| Sgl {
        textures: HashMap::new(),
        batches: Vec::new(),
        screen: None,
        scratch: alloc(4 * GR_VERTEX + 0x20),
        background: [0.0; 3],
        originals: HashMap::new(),
    });
    f(s)
}

/// Call one of our Glide functions with `args` on the guest stack, below the caller's.
fn gr(c: &mut Cpu, name: &str, args: &[u32]) -> u32 {
    let f = glide::function(name).unwrap_or_else(|| panic!("glide has no {name}"));
    let esp = c.r[ESP];
    let sp = (esp - 0x100 - 4 * args.len() as u32) & !15;
    let m = mem();
    m.wr32(sp, 0);
    for (k, &a) in args.iter().enumerate() {
        m.wr32(sp + 4 + 4 * k as u32, a);
    }
    c.r[ESP] = sp;
    let r = f(c);
    c.r[ESP] = esp;
    r
}

fn f32_at(a: u32) -> f32 {
    f32::from_bits(mem().rd32(a))
}

// ---- device -------------------------------------------------------------------------------------

/// sgl_get_versions(): { char *library; char *required_header }.
fn get_versions(_: &mut Cpu) -> u32 {
    static P: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *P.get_or_init(|| {
        let p = alloc(8);
        mem().wr32(p, super::new_cstr("3.2.1"));
        mem().wr32(p + 4, super::new_cstr("1.33"));
        p
    })
}

/// sgl_create_screen_device(device, width, height, colour type, double buffer): the device's
/// name (>= 0), the screen through Glide.
fn create_screen_device(c: &mut Cpu) -> u32 {
    let (w, h) = (arg(c, 1), arg(c, 2));
    let res = match (w, h) {
        (320, 200) => 0,
        (320, 240) => 1,
        (512, 384) => 3,
        (640, 400) => 6,
        (800, 600) => 8,
        (1024, 768) => 0xc,
        _ => 7,
    };
    log!("sgl: sgl_create_screen_device {w}x{h}");
    // grSstWinOpen(hwnd, res, refresh, ARGB, upper left, 2 buffers, 1 aux)
    if gr(c, "grSstWinOpen", &[0, res, 0, 0, 0, 2, 1]) == 0 {
        return (-244i32) as u32; // sgl_err_bad_device
    }
    with(|s| {
        s.screen = Some((w, h));
        // the textures go to the new screen's TMU memory when next drawn with
        for t in s.textures.values_mut() {
            t.loaded = false;
        }
    });
    0
}

fn delete_device(c: &mut Cpu) -> u32 {
    with(|s| {
        s.screen = None;
        s.batches.clear();
    });
    gr(c, "grSstWinClose", &[]);
    0
}

/// sgl_use_address_mode's callback and its parameters (CALLBACK_ADDRESS_PARAMS: the memory,
/// its stride, bits per pixel), and the status word given to the game.
static ADDRESS: Mutex<Option<(u32, u32)>> = Mutex::new(None);

/// sgl_use_address_mode(callback, status): the board writes its picture where the callback
/// says, and the game shows it itself (POD: the callback runs the game's frame, flips the
/// DirectDraw surface rendered into before and locks the next).
fn use_address_mode(c: &mut Cpu) -> u32 {
    let (callback, status) = (arg(c, 0), arg(c, 1));
    let params = alloc(16);
    if status != 0 {
        // a status word that always says the render is done
        mem().wr32(status, params + 12);
        mem().wr32(params + 12, 0);
    }
    *ADDRESS.lock().unwrap_or_else(|e| e.into_inner()) = (callback != 0).then_some((callback, params));
    0
}

/// In address mode: the game's callback run, and where the picture goes (memory, stride in
/// bytes, bits per pixel).
pub(super) fn next_address(c: &mut Cpu) -> Option<(u32, u32, u32)> {
    let (callback, params) = (*ADDRESS.lock().unwrap_or_else(|e| e.into_inner()))?;
    let m = mem();
    m.wr32(params, 0);
    super::guest_call(c, callback, &[params]);
    let p = m.rd32(params);
    (p != 0).then(|| (p, m.rd16(params + 4) as u32, m.rd8(params + 6) as u32))
}

/// Texture memory left: as much as a game may want.
fn get_free_texture_mem(_: &mut Cpu) -> u32 {
    32 << 20
}

/// sgl_get_free_texture_mem_info(info): plenty of every kind.
fn get_free_texture_mem_info(c: &mut Cpu) -> u32 {
    let p = arg(c, 0);
    let m = mem();
    for k in 0..12 {
        m.wr16(p + 4 + 2 * k, 1000);
    }
    m.wr32(p + 28, 32 << 20);
    m.wr32(p + 32, 32 << 20);
    0
}

// ---- textures -----------------------------------------------------------------------------------

/// An intermediate map: id ("IMAP", or "PT" type size for a preprocessed one), x_dim, y_dim,
/// pixels.
struct Map {
    id: [u8; 4],
    w: u32,
    h: u32,
    pixels: u32,
}

fn read_map(p: u32) -> Map {
    let m = mem();
    Map {
        id: m.rd32(p).to_le_bytes(),
        w: m.rd32(p + 4),
        h: m.rd32(p + 8),
        pixels: m.rd32(p + 12),
    }
}

/// An IMAP's pixels (r g b a, alpha 0 opaque) as rgba with alpha 255 opaque, `dim` square:
/// its top left corner, black where it is smaller (as the board's driver copied it).
fn imap_rgba(map: &Map, dim: u32) -> Vec<u8> {
    let m = mem();
    let mut out: Vec<u8> = [0, 0, 0, 255].repeat((dim * dim) as usize);
    for y in 0..dim.min(map.h) {
        for x in 0..dim.min(map.w) {
            let p = m.rd32(map.pixels + 4 * (y * map.w + x)).to_le_bytes();
            let at = 4 * (y * dim + x) as usize;
            out[at..at + 4].copy_from_slice(&[p[0], p[1], p[2], 255 - p[3]]);
        }
    }
    out
}

fn map_size(size: u32) -> u32 {
    32 << size.min(3)
}

fn mipmapped(ty: u32) -> bool {
    matches!(ty, MAP_16BIT_MM | MAP_TRANS16_MM)
}

fn translucent_map(ty: u32) -> bool {
    matches!(ty, MAP_TRANS16 | MAP_TRANS16_MM)
}

/// The bytes of a preprocessed map's texels (the driver's TextureSize).
fn processed_bytes(ty: u32, size: u32) -> u32 {
    const LENGTH: [[u32; 4]; 2] = [
        [0x800, 0x2000, 0x8000, 0x2_0000],
        [0xaac, 0x2aac, 0xa_aaac, 0x2_aaac],
    ];
    LENGTH[mipmapped(ty) as usize][size.min(3) as usize]
}

/// Where a level `dim` square starts in a preprocessed map, in texels: mipmaps lie smallest
/// first (the driver's EXTMapOffset).
fn level_offset(ty: u32, dim: u32) -> u32 {
    const OFFSET: [u32; 9] = [1, 2, 6, 0x16, 0x56, 0x156, 0x556, 0x1556, 0x5556];
    if mipmapped(ty) { OFFSET[dim.trailing_zeros().min(8) as usize] } else { 0 }
}

/// A texel's place in a twiddled level: the bits of y and x interleaved (x the odd ones).
fn twiddle(x: u32, y: u32) -> u32 {
    let spread = |v: u32| (0..8).fold(0, |a, k| a | (v >> k & 1) << (2 * k));
    spread(x) << 1 | spread(y)
}

/// rgba (alpha 255 opaque) as the board's 16-bit texel: 555, or 4444 with alpha 0 opaque.
fn texel16(p: &[u8], translucent: bool) -> u16 {
    let (r, g, b, a) = (p[0] as u16, p[1] as u16, p[2] as u16, p[3] as u16);
    if translucent {
        ((255 - a) & 0xf0) << 8 | (r & 0xf0) << 4 | (g & 0xf0) | b >> 4
    } else {
        (r & 0xf8) << 7 | (g & 0xf8) << 2 | b >> 3
    }
}

fn rgba_of_texel16(v: u16, translucent: bool) -> [u8; 4] {
    let v = v as u32;
    if translucent {
        let e4 = |x: u32| (x * 17) as u8;
        [e4(v >> 8 & 15), e4(v >> 4 & 15), e4(v & 15), 255 - e4(v >> 12)]
    } else {
        let e5 = |x: u32| (x << 3 | x >> 2) as u8;
        [e5(v >> 10 & 31), e5(v >> 5 & 31), e5(v & 31), 255]
    }
}

/// A level half the size: 2x2 boxes averaged.
fn halve(px: &[u8], dim: u32) -> Vec<u8> {
    let h = dim / 2;
    let mut out = Vec::with_capacity((h * h * 4) as usize);
    for y in 0..h {
        for x in 0..h {
            for c in 0..4 {
                let at = |xx: u32, yy: u32| px[(4 * (yy * dim + xx) + c) as usize] as u32;
                let s = at(2 * x, 2 * y) + at(2 * x + 1, 2 * y) + at(2 * x, 2 * y + 1)
                    + at(2 * x + 1, 2 * y + 1);
                out.push(((s + 2) / 4) as u8);
            }
        }
    }
    out
}

/// rgba `dim` square as a preprocessed map's texels: every level twiddled, 16 bits.
fn encode(rgba: &[u8], ty: u32, size: u32) -> Vec<u8> {
    let trans = translucent_map(ty);
    let mut out = vec![0u8; processed_bytes(ty, size) as usize];
    let mut level = rgba.to_vec();
    let mut dim = map_size(size);
    loop {
        let base = level_offset(ty, dim);
        for y in 0..dim {
            for x in 0..dim {
                let v = texel16(&level[4 * (y * dim + x) as usize..], trans);
                let at = 2 * (base + twiddle(x, y)) as usize;
                out[at..at + 2].copy_from_slice(&v.to_le_bytes());
            }
        }
        if !mipmapped(ty) || dim == 1 {
            return out;
        }
        level = halve(&level, dim);
        dim /= 2;
    }
}

/// A preprocessed map's top level as rgba (its texels from `data`).
fn decode(data: &[u8], ty: u32, dim: u32) -> Vec<u8> {
    let trans = translucent_map(ty);
    let base = level_offset(ty, dim);
    let mut out = Vec::with_capacity((dim * dim * 4) as usize);
    for y in 0..dim {
        for x in 0..dim {
            let at = 2 * (base + twiddle(x, y)) as usize;
            out.extend(rgba_of_texel16(u16::from_le_bytes([data[at], data[at + 1]]), trans));
        }
    }
    out
}

/// A preprocessed map's top level: its id ("PT", type, size), its texels.
fn processed_key(ty: u32, dim: u32, data: &[u8]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (ty, dim).hash(&mut h);
    let base = 2 * level_offset(ty, dim) as usize;
    data[base..base + (2 * dim * dim) as usize].hash(&mut h);
    h.finish()
}

/// sgl_preprocess_texture(type, size, mipmaps, dither, IMAP *src, filtered[], IMAP *out): the
/// texture as the board keeps it (a game may store that, Ultim@te Race keeps copies); its size
/// in bytes. The texels at 8 bits are remembered by the 16-bit ones, for sgl_create_texture.
fn preprocess_texture(c: &mut Cpu) -> u32 {
    let (ty, size, src, out) = (arg(c, 0), arg(c, 1), arg(c, 4), arg(c, 6));
    let map = read_map(src);
    if map.id != *b"IMAP" || map.pixels == 0 || out == 0 || ty > MAP_TRANS16_MM || ty == MAP_8BIT
    {
        log!("sgl: sgl_preprocess_texture type {ty}: not done");
        return ERR_BAD_PARAMETER as u32;
    }
    let size = size.min(3);
    let dim = map_size(size);
    let rgba = imap_rgba(&map, dim);
    let data = encode(&rgba, ty, size);
    let key = processed_key(ty, dim, &data);
    with(|s| {
        if s.originals.len() > 2048 {
            s.originals.clear();
        }
        s.originals.insert(key, rgba);
    });
    let p = alloc(data.len() as u32);
    let m = mem();
    m.slice(p, data.len()).copy_from_slice(&data);
    m.wr32(out, u32::from_le_bytes([b'P', b'T', ty as u8, size as u8]));
    m.wr32(out + 4, dim);
    m.wr32(out + 8, dim);
    m.wr32(out + 12, p);
    data.len() as u32
}

/// sgl_texture_size(map): the bytes of its texels.
fn texture_size(c: &mut Cpu) -> u32 {
    let map = read_map(arg(c, 0));
    if map.id == *b"IMAP" {
        return map.w * map.h * 4;
    }
    let (ty, size) = (map.id[2] as u32, map.id[3] as u32);
    if map.id[..2] != *b"PT" || ty > MAP_TRANS16_MM || size > 3 {
        return ERR_BAD_PARAMETER as u32;
    }
    processed_bytes(ty, size)
}

/// sgl_free_pixels(map): the texels sgl_preprocess_texture made.
fn free_pixels(c: &mut Cpu) -> u32 {
    let p = arg(c, 0);
    let px = mem().rd32(p + 12);
    if px != 0 {
        free(px);
        mem().wr32(p + 12, 0);
    }
    0
}

/// sgl_create_texture(type, size, mipmaps, dither, map, filtered[]): a texture's name (> 0).
/// The map may be an IMAP, a preprocessed map (its own type and size; a smaller size than it
/// was made with takes that mipmap), or NULL (texels later).
fn create_texture(c: &mut Cpu) -> u32 {
    let (ty, size, map) = (arg(c, 0), arg(c, 1), arg(c, 4));
    let (ty, dim, rgba) = if map == 0 {
        (ty, map_size(size), Vec::new())
    } else {
        let mp = read_map(map);
        if mp.id == *b"IMAP" {
            let dim = map_size(size);
            (ty, dim, imap_rgba(&mp, dim))
        } else {
            let (pty, psize) = (mp.id[2] as u32, mp.id[3] as u32);
            if mp.id[..2] != *b"PT" || pty > MAP_TRANS16_MM || pty == MAP_8BIT || psize > 3 {
                log!("sgl: sgl_create_texture: map {:?} not done", mp.id);
                return ERR_BAD_PARAMETER as u32;
            }
            let dim = map_size(psize);
            let data = mem().slice(mp.pixels, processed_bytes(pty, psize) as usize).to_vec();
            let key = processed_key(pty, dim, &data);
            let rgba = with(|s| s.originals.get(&key).cloned())
                .unwrap_or_else(|| decode(&data, pty, dim));
            (pty, dim, rgba)
        }
    };
    let tex = Tex {
        loaded: false,
        translucent: translucent_map(ty),
        size: dim,
        rgba,
    };
    with(|s| {
        // the lowest free name, as the driver's name table gives (and the same TMU memory:
        // a texture made again unchanged is not uploaded again)
        let name = (1..).find(|n| !s.textures.contains_key(n)).unwrap_or(1);
        s.textures.insert(name, tex);
        name as u32
    })
}

fn delete_texture(c: &mut Cpu) -> u32 {
    let name = arg(c, 0) as i32;
    if with(|s| s.textures.remove(&name)).is_none() {
        return ERR_BAD_NAME as u32;
    }
    0
}

/// Glide's TMU address for a texture name.
fn tmu_address(name: i32) -> u32 {
    TMU_BASE + name as u32 * TMU_SLOT
}

/// Glide's LOD of a square texture's side.
fn lod(size: u32) -> u32 {
    8 - size.trailing_zeros().min(8)
}

/// The texture into Glide's TMU memory, if it is not there yet; its GrTexInfo at `info`.
fn load_texture(c: &mut Cpu, name: i32, info: u32) -> bool {
    let Some((size, rgba)) = with(|s| {
        let t = s.textures.get_mut(&name)?;
        if t.rgba.is_empty() {
            return None;
        }
        let todo = (!t.loaded).then(|| t.rgba.clone());
        t.loaded = true;
        Some((t.size, todo))
    }) else {
        return false;
    };
    let m = mem();
    // GrTexInfo: smallLod, largeLod, aspect 1x1, format, data
    let l = lod(size);
    m.wr32(info, l);
    m.wr32(info + 4, l);
    m.wr32(info + 8, 3);
    m.wr32(info + 12, FMT_ARGB8888);
    if let Some(rgba) = rgba {
        // ARGB_8888: B G R A in memory
        let p = alloc(rgba.len() as u32);
        let dst = m.slice(p, rgba.len());
        for (d, s) in dst.chunks_exact_mut(4).zip(rgba.chunks_exact(4)) {
            d.copy_from_slice(&[s[2], s[1], s[0], s[3]]);
        }
        m.wr32(info + 16, p);
        // grTexDownloadMipMap(tmu 0, address, both levels, info)
        gr(c, "grTexDownloadMipMap", &[0, tmu_address(name), 3, info]);
        free(p);
    }
    m.wr32(info + 16, 0);
    true
}

// ---- triangles ----------------------------------------------------------------------------------

/// SGLCONTEXT (144 bytes): the fields drawing depends on.
fn read_look(p: u32) -> Look {
    let m = mem();
    let flags = m.rd32(p + 24);
    let name = m.rd32(p + 28) as i32;
    let fog = (m.rd32(p) != 0 || flags & VERTEXFOG != 0).then(|| {
        let ch = |o: u32| (f32_at(p + o).clamp(0.0, 1.0) * 255.0).round() as u32;
        ch(4) << 16 | ch(8) << 8 | ch(12)
    });
    Look {
        flags,
        texture: (flags & TEXTURE != 0 && name > 0).then_some(name),
        fog,
        global_alpha: m.rd32(p + 96) & 0xff,
        cull: m.rd32(p + 20) != 0,
    }
}

/// An SGLVERTEX (x y z 1/w colour specular u/w v/w; u and v as they are when the context's
/// bDoUVTimesInvW is set) as a GrVertex.
fn gr_vertex(v: u32, look: &Look, uv_times_invw: bool, flat: Option<u32>) -> [u32; 12] {
    let m = mem();
    let inv_w = f32_at(v + 12);
    let colour = flat.unwrap_or(m.rd32(v + 16));
    let spec = m.rd32(v + 20);
    let ch = |sh: u32| ((colour >> sh) & 0xff) as f32;
    // the alpha: the vertex's when it is translucent; with vertex fog the fog's share
    // (specular alpha 255: none), which Glide takes from the iterated alpha
    let alpha = if look.flags & VERTEXFOG != 0 && look.flags & VERTEXTRANS == 0 {
        255.0 - (spec >> 24) as f32
    } else {
        ch(24)
    };
    let (mut u, mut t) = (f32_at(v + 24), f32_at(v + 28));
    if uv_times_invw {
        u *= inv_w;
        t *= inv_w;
    }
    // Glide's s and t go 0..256 over the texture
    let st = |x: f32| (x * 256.0).to_bits();
    [
        m.rd32(v),
        m.rd32(v + 4),
        0,
        ch(16).to_bits(),
        ch(8).to_bits(),
        ch(0).to_bits(),
        (inv_w * 65535.0).min(65535.0).to_bits(),
        alpha.to_bits(),
        inv_w.to_bits(),
        st(u),
        st(t),
        inv_w.to_bits(),
    ]
}

/// The faces of a sgltri_triangles / sgltri_quads call (`corners` 3 or 4) as triangles.
fn add_faces(c: &Cpu, corners: u32) {
    let (ctx, n, faces, verts) = (arg(c, 0), arg(c, 1) as i32, arg(c, 2), arg(c, 3));
    if n <= 0 || ctx == 0 || faces == 0 || verts == 0 {
        return;
    }
    let m = mem();
    let look = read_look(ctx);
    if look.flags & HIGHLIGHT != 0 {
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| log!("warn: sgl: specular highlights (SGLTT_HIGHLIGHT) are not drawn"));
    }
    let uv_times_invw = m.rd32(ctx + 68) != 0;
    // D3D faces: three u16 indices and flags (triangles only)
    let d3d = corners == 3 && look.flags & FACESIND3DFORMAT != 0;
    let index = |f: u32, k: u32| {
        if d3d {
            m.rd16(faces + 8 * f + 2 * k) as u32
        } else {
            m.rd32(faces + 4 * (corners * f + k))
        }
    };
    let mut tris = Vec::with_capacity(n as usize * (corners as usize - 2));
    for f in 0..n as u32 {
        let idx: Vec<u32> = (0..corners).map(|k| index(f, k)).collect();
        let vaddr = |i: u32| verts + 32 * i;
        // flat shading: the first corner's colour, or the face's average
        let flat = (look.flags & GOURAUD == 0).then(|| {
            if look.flags & AVERAGECOLOUR != 0 {
                let mut sum = [0u32; 4];
                for &i in &idx {
                    let v = m.rd32(vaddr(i) + 16);
                    for (k, s) in sum.iter_mut().enumerate() {
                        *s += v >> (8 * k) & 0xff;
                    }
                }
                (0..4).fold(0, |a, k| a | (sum[k] / corners) << (8 * k))
            } else {
                m.rd32(vaddr(idx[0]) + 16)
            }
        });
        let g: Vec<[u32; 12]> = idx
            .iter()
            .map(|&i| gr_vertex(vaddr(i), &look, uv_times_invw, flat))
            .collect();
        for k in 1..corners as usize - 1 {
            tris.push([g[0], g[k], g[k + 1]]);
        }
    }
    with(|s| match s.batches.last_mut() {
        Some(b) if b.look == look => b.tris.extend(tris),
        _ => s.batches.push(Batch { look, tris }),
    });
}

fn triangles(c: &mut Cpu) -> u32 {
    add_faces(c, 3);
    0
}

fn quads(c: &mut Cpu) -> u32 {
    add_faces(c, 4);
    0
}

/// sgltri_startofframe(context): a new frame.
fn start_of_frame(_: &mut Cpu) -> u32 {
    with(|s| s.batches.clear());
    0
}

/// Glide's state for a batch: combine units, blending, depth, fog, texture.
fn set_look(c: &mut Cpu, look: &Look, translucent: bool, info: u32) {
    let textured = look.texture.is_some_and(|n| load_texture(c, n, info));
    if textured {
        let name = look.texture.unwrap_or(0);
        // grTexSource(tmu 0, address, both levels, info)
        gr(c, "grTexSource", &[0, tmu_address(name), 3, info]);
        let linear = look.flags & BILINEAR != 0;
        gr(c, "grTexFilterMode", &[0, linear as u32, linear as u32]);
        gr(c, "grTexClampMode", &[0, 0, 0]);
    }
    // colour: texture times the iterated colour, or the iterated colour (function, factor,
    // local, other, invert)
    if textured {
        gr(c, "grColorCombine", &[3, 1, 0, 1, 0]);
    } else {
        gr(c, "grColorCombine", &[1, 0, 0, 2, 0]);
    }
    // alpha: the vertex's (VERTEXTRANS) or the context's (GLOBALTRANS, constant), times the
    // texture's
    let vertex_alpha = look.flags & VERTEXTRANS != 0;
    let k = if look.flags & GLOBALTRANS != 0 { look.global_alpha } else { 255 };
    gr(c, "grConstantColorValue", &[k << 24]);
    let local = if vertex_alpha { 0 } else { 1 };
    if textured {
        gr(c, "grAlphaCombine", &[3, 1, local, 1, 0]);
    } else {
        gr(c, "grAlphaCombine", &[1, 0, local, 2, 0]);
    }
    if translucent {
        // src alpha, one minus src alpha
        gr(c, "grAlphaBlendFunction", &[1, 5, 1, 5]);
    } else {
        gr(c, "grAlphaBlendFunction", &[4, 0, 4, 0]);
    }
    // the depth buffer: 1/w, nearer wins
    let z = look.flags & DISABLEZBUFFER == 0;
    gr(c, "grDepthBufferMode", &[2]);
    gr(c, "grDepthBufferFunction", &[if z { 3 } else { 7 }]);
    gr(c, "grDepthMask", &[(z && !translucent) as u32]);
    gr(c, "grCullMode", &[0]);
    // vertex fog: the iterated alpha is the fog's share (`gr_vertex`)
    match look.fog {
        Some(colour) if look.flags & VERTEXFOG != 0 && !vertex_alpha => {
            gr(c, "grFogColorValue", &[colour | 0xff00_0000]);
            gr(c, "grFogMode", &[1]);
        }
        _ => {
            gr(c, "grFogMode", &[0]);
        }
    }
}

// ---- for the display lists (`sgl_list.rs`) ------------------------------------------------------

/// A corner of a display list's polygon, on the screen: pixels, 1/z, colour 0..255, the alpha
/// (translucent: its opacity 0..255; fogged: the fog's share 0..255), the texture's u v (0..1 over
/// the texture, not yet over z).
#[derive(Clone, Copy, Debug)]
pub(super) struct Corner {
    pub x: f32,
    pub y: f32,
    pub inv_z: f32,
    pub rgb: [f32; 3],
    pub alpha: f32,
    pub uv: [f32; 2],
}

/// The device's screen size, while there is one.
pub(super) fn screen() -> Option<(u32, u32)> {
    with(|s| s.screen)
}

/// Whether the texture has see-through texels (a translucent material).
pub(super) fn texture_translucent(name: i32) -> bool {
    with(|s| s.textures.get(&name).is_some_and(|t| t.translucent))
}

/// A convex polygon of a display list, drawn at the next `show`: textured (by the texture's
/// name), translucent (the corners' alpha), fogged (the fog's colour; the corners' alpha the
/// fog's share), filtered.
pub(super) fn add_polygon(
    texture: Option<i32>,
    translucent: bool,
    fog: Option<[f32; 3]>,
    filter: bool,
    corners: &[Corner],
) {
    if corners.len() < 3 {
        return;
    }
    let mut flags = GOURAUD;
    if texture.is_some() {
        flags |= TEXTURE;
    }
    if filter {
        flags |= BILINEAR;
    }
    if translucent {
        flags |= VERTEXTRANS;
    }
    let fog = fog.filter(|_| !translucent).map(|f| {
        flags |= VERTEXFOG;
        let ch = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u32;
        ch(f[0]) << 16 | ch(f[1]) << 8 | ch(f[2])
    });
    let look = Look {
        flags,
        texture,
        fog,
        global_alpha: 255,
        cull: false,
    };
    let g = |k: &Corner| -> [u32; 12] {
        let st = |x: f32| (x * 256.0 * k.inv_z).to_bits();
        [
            k.x.to_bits(),
            k.y.to_bits(),
            0,
            k.rgb[0].to_bits(),
            k.rgb[1].to_bits(),
            k.rgb[2].to_bits(),
            (k.inv_z * 65535.0).min(65535.0).to_bits(),
            k.alpha.to_bits(),
            k.inv_z.to_bits(),
            st(k.uv[0]),
            st(k.uv[1]),
            k.inv_z.to_bits(),
        ]
    };
    let v: Vec<[u32; 12]> = corners.iter().map(g).collect();
    let tris = (1..v.len() - 1).map(|k| [v[0], v[k], v[k + 1]]);
    with(|s| match s.batches.last_mut() {
        Some(b) if b.look == look => b.tris.extend(tris),
        _ => s.batches.push(Batch {
            look,
            tris: tris.collect(),
        }),
    });
}

/// Where a finished picture goes: shown, or (address mode) into the game's memory (memory,
/// stride in bytes, 16: 565 or 15: 555).
#[derive(Clone, Copy)]
pub(super) enum Out {
    Keep,
    Show,
    Memory(u32, u32, u32),
}

/// The display lists' picture (`sgl_list`): the polygons added so far drawn into `clip` (the
/// viewport, left top right bottom in pixels, inclusive) over `background`, then put `out`.
pub(super) fn show(c: &mut Cpu, clip: [u32; 4], background: [f32; 3], out: Out) {
    with(|s| s.background = background);
    draw(c, 0, Some(clip), out);
}

/// sgltri_render(context): the frame's triangles drawn and shown.
fn render(c: &mut Cpu) -> u32 {
    draw(c, arg(c, 0), None, Out::Show)
}

fn draw(c: &mut Cpu, ctx: u32, clip: Option<[u32; 4]>, out: Out) -> u32 {
    let (batches, scratch, open) = with(|s| {
        if ctx != 0 {
            s.background = [40, 44, 48].map(|o| f32_at(ctx + o).clamp(0.0, 1.0));
        }
        (std::mem::take(&mut s.batches), s.scratch, s.screen)
    });
    let Some((w, h)) = open else {
        return 0;
    };
    let [l, t, r, b] = clip.unwrap_or([0, 0, w - 1, h - 1]);
    gr(c, "grClipWindow", &[l, t, r + 1, b + 1]);
    let bg = with(|s| s.background).map(|v| (v * 255.0).round() as u32);
    let m = mem();
    gr(c, "grChromakeyMode", &[0]);
    gr(c, "grAlphaTestFunction", &[7]);
    gr(c, "grColorMask", &[1, 0]);
    gr(c, "grDepthBufferMode", &[2]);
    gr(c, "grDepthMask", &[1]);
    // grBufferClear(colour ARGB, alpha, depth: the farthest)
    gr(c, "grBufferClear", &[0xff00_0000 | bg[0] << 16 | bg[1] << 8 | bg[2], 0, 0xffff]);
    let info = scratch + 3 * GR_VERTEX;
    let translucent: Vec<bool> = with(|s| {
        batches.iter().map(|b| b.look.translucent(&s.textures)).collect()
    });
    // opaque first, then the translucent ones in their order
    for pass in [false, true] {
        for (b, _) in batches.iter().zip(&translucent).filter(|(_, t)| **t == pass) {
            set_look(c, &b.look, pass, info);
            for tri in &b.tris {
                for (k, v) in tri.iter().enumerate() {
                    let a = scratch + GR_VERTEX * k as u32;
                    for (i, &w) in v.iter().enumerate() {
                        m.wr32(a + 4 * i as u32, w);
                    }
                }
                if b.look.cull && back_facing(tri) {
                    continue;
                }
                gr(c, "grDrawTriangle", &[scratch, scratch + GR_VERTEX, scratch + 2 * GR_VERTEX]);
            }
        }
    }
    gr(c, "grClipWindow", &[0, 0, w, h]);
    match out {
        Out::Keep => {}
        Out::Show => {
            gr(c, "grBufferSwap", &[1]);
        }
        Out::Memory(p, stride, bits) => {
            // grLfbReadRegion(back buffer, x, y, w, h, stride, data): 565
            gr(c, "grLfbReadRegion", &[1, 0, 0, w, h, stride, p]);
            if bits == 15 {
                for y in 0..h {
                    let row = m.slice(p + y * stride, 2 * w as usize);
                    for px in row.chunks_exact_mut(2) {
                        let v = u16::from_le_bytes([px[0], px[1]]);
                        let v = (v >> 1) & 0x7fe0 | v & 0x1f;
                        px.copy_from_slice(&v.to_le_bytes());
                    }
                }
            }
            // the picture stays in Glide's back buffer at the window's size until the game
            // shows the surface (`flipped`)
            let base = (0..h)
                .flat_map(|y| (0..w).map(move |x| (y, x)))
                .map(|(y, x)| m.rd16(p + y * stride + 2 * x))
                .collect();
            *GIVEN.lock().unwrap_or_else(|e| e.into_inner()) = Some(Given {
                p,
                stride,
                size: (w, h),
                bits,
                base,
            });
        }
    }
    0
}

/// A picture given to the game's memory in address mode (`Out::Memory`): where, its stride, size
/// and bits per pixel, and its pixels as given.
struct Given {
    p: u32,
    stride: u32,
    size: (u32, u32),
    bits: u32,
    base: Vec<u16>,
}

static GIVEN: Mutex<Option<Given>> = Mutex::new(None);

/// The game shows the DirectDraw surface whose pixels are at `pixels` (a flip). If it is the one
/// the last picture went to, the picture in Glide's back buffer (the window's size, not the
/// surface's 640x480) is shown instead, with what the game drew over it since (the HUD: the
/// pixels it changed) drawn into it as Glide's LFB writes are. True: shown.
pub fn flipped(c: &mut Cpu, pixels: u32) -> bool {
    let Some(g) = GIVEN.lock().unwrap_or_else(|e| e.into_inner()).take() else {
        return false;
    };
    if g.p != pixels {
        return false;
    }
    let (w, h) = g.size;
    let m = mem();
    let mut hud = Vec::new();
    for y in 0..h {
        for x in 0..w {
            let v = m.rd16(g.p + y * g.stride + 2 * x);
            if v == g.base[(y * w + x) as usize] {
                continue;
            }
            let v = if g.bits == 15 {
                (v << 1) & 0xffc0 | v & 0x1f
            } else {
                v
            };
            hud.push((x, y, v));
        }
    }
    *HUD.lock().unwrap_or_else(|e| e.into_inner()) = hud;
    show_with_hud(c)
}

/// The HUD of the last picture the game showed: its pixels (x, y, 565) that the game changed.
static HUD: Mutex<Vec<(u32, u32, u16)>> = Mutex::new(Vec::new());

/// The picture in Glide's back buffer shown with the last HUD over it (pictures between logic
/// frames, `sgl_list::picture`, have the HUD of the frame before them). True: shown.
pub(super) fn show_with_hud(c: &mut Cpu) -> bool {
    let info = with(|s| s.scratch) + 4 * GR_VERTEX;
    let m = mem();
    m.wr32(info, 20);
    // grLfbLock(write, back buffer, 565, upper left, no pixel pipeline, info)
    if gr(c, "grLfbLock", &[1, 1, 0, 0, 0, info]) == 0 {
        return false;
    }
    let (buf, lfb_stride) = (m.rd32(info + 4), m.rd32(info + 8));
    for &(x, y, v) in HUD.lock().unwrap_or_else(|e| e.into_inner()).iter() {
        m.wr16(buf + y * lfb_stride + 2 * x, v);
    }
    gr(c, "grLfbUnlock", &[0, 1]);
    gr(c, "grBufferSwap", &[1]);
    true
}

/// Whether a triangle faces away (clockwise on the screen, y down, is the front).
fn back_facing(t: &Tri) -> bool {
    let p = |v: &[u32; 12]| (f32::from_bits(v[0]), f32::from_bits(v[1]));
    let (a, b, c) = (p(&t[0]), p(&t[1]), p(&t[2]));
    (b.0 - a.0) * (c.1 - a.1) - (b.1 - a.1) * (c.0 - a.0) < 0.0
}

// ---- the DLL ------------------------------------------------------------------------------------

const FUNCTIONS: &[Import] = &[
    ("sgl_get_versions", -1, get_versions),
    ("sgl_create_screen_device", -1, create_screen_device),
    ("sgl_delete_device", -1, delete_device),
    ("sgl_use_address_mode", -1, use_address_mode),
    ("sgl_get_free_texture_mem", -1, get_free_texture_mem),
    ("sgl_get_free_texture_mem_info", -1, get_free_texture_mem_info),
    ("sgl_preprocess_texture", -1, preprocess_texture),
    ("sgl_texture_size", -1, texture_size),
    ("sgl_free_pixels", -1, free_pixels),
    ("sgl_create_texture", -1, create_texture),
    ("sgl_delete_texture", -1, delete_texture),
    ("sgltri_startofframe", -1, start_of_frame),
    ("sgltri_triangles", -1, triangles),
    ("sgltri_quads", -1, quads),
    ("sgltri_render", -1, render),
    // the display lists (`sgl_list.rs`)
    ("sgl_rotate", -1, L::sgl_rotate),
    ("sgl_modify_transform", -1, L::sgl_modify_transform),
    ("sgl_scale", -1, L::sgl_scale),
    ("sgl_set_ignore_list", -1, L::sgl_set_ignore_list),
    ("sgl_to_parent", -1, L::sgl_to_parent),
    ("sgl_add_face", -1, L::sgl_add_face),
    ("sgl_add_vertices", -1, L::sgl_add_vertices),
    ("sgl_set_opacity", -1, L::sgl_set_opacity),
    ("sgl_set_texture_map", -1, L::sgl_set_texture_map),
    ("sgl_set_texture_effect", -1, L::sgl_set_texture_effect),
    ("sgl_set_ambient", -1, L::sgl_set_ambient),
    ("sgl_set_diffuse", -1, L::sgl_set_diffuse),
    ("sgl_set_specular", -1, L::sgl_set_specular),
    ("sgl_create_mesh", -1, L::sgl_create_mesh),
    ("sgl_create_list", -1, L::sgl_create_list),
    ("sgl_modify_list", -1, L::sgl_modify_list),
    ("sgl_set_glow", -1, L::sgl_set_glow),
    ("sgl_delete_list", -1, L::sgl_delete_list),
    ("sgl_set_ambient_light", -1, L::sgl_set_ambient_light),
    ("sgl_set_point_light", -1, L::sgl_set_point_light),
    ("sgl_render", -1, L::sgl_render),
    ("sgl_set_viewport", -1, L::sgl_set_viewport),
    ("sgl_translate", -1, L::sgl_translate),
    ("sgl_create_ambient_light", -1, L::sgl_create_ambient_light),
    ("sgl_create_camera", -1, L::sgl_create_camera),
    ("sgl_create_transform", -1, L::sgl_create_transform),
    ("sgl_set_fog", -1, L::sgl_set_fog),
    ("sgl_set_background_colour", -1, L::sgl_set_background_colour),
    ("sgl_qual_fog", -1, L::sgl_qual_fog),
    ("sgl_add_simple_plane", -1, L::sgl_add_simple_plane),
    ("sgl_add_plane", -1, L::sgl_add_plane),
    ("sgl_create_light_volume", -1, L::sgl_create_light_volume),
    ("sgl_create_point_light", -1, L::sgl_create_point_light),
    ("sgl_switch_light", -1, L::sgl_switch_light),
    ("sgl_new_translucent", -1, L::sgl_new_translucent),
    ("sgl_delete_viewport", -1, L::sgl_delete_viewport),
    ("sgl_get_device", -1, L::sgl_get_device),
    ("sgl_create_viewport", -1, L::sgl_create_viewport),
    ("sgl_subtract_viewport", -1, L::sgl_subtract_viewport),
];

/// GetProcAddress on sgl.dll.
pub fn proc_address(name: &str) -> u32 {
    match FUNCTIONS.iter().find(|e| e.0 == name) {
        Some(&(n, k, f)) => thunk(&format!("sgl!{n}"), k, f),
        None => super::thunk_not_implemented(&format!("sgl!{name}"), -1),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn twiddled_order() {
        // x on the odd bits, y on the even ones
        assert_eq!(twiddle(1, 0), 2);
        assert_eq!(twiddle(0, 1), 1);
        assert_eq!(twiddle(3, 3), 15);
        assert_eq!(twiddle(4, 0), 32);
    }

    #[test]
    fn texels_round_trip() {
        let px = [0xf8, 0x80, 0x08, 255];
        assert_eq!(rgba_of_texel16(texel16(&px, false), false), [0xff, 0x84, 0x08, 255]);
        let tp = [0xf0, 0x80, 0x10, 0x11];
        assert_eq!(rgba_of_texel16(texel16(&tp, true), true), [0xff, 0x88, 0x11, 0x11]);
    }

    #[test]
    fn mipmapped_layout() {
        // 32x32 mipmapped: 1x1 at texel 1 ... 32x32 at 0x156, 0xaac bytes in all
        assert_eq!(level_offset(MAP_16BIT_MM, 32), 0x156);
        assert_eq!(processed_bytes(MAP_16BIT_MM, 0), 2 * (0x156 + 32 * 32));
        let rgba: Vec<u8> = (0..32 * 32).flat_map(|k| [k as u8, (k >> 2) as u8, 7, 255]).collect();
        let data = encode(&rgba, MAP_16BIT_MM, 0);
        let back = decode(&data, MAP_16BIT_MM, 32);
        assert_eq!(back[4 * 33..4 * 33 + 3], rgba_of_texel16(texel16(&rgba[4 * 33..], false), false)[..3]);
    }

    #[test]
    fn lods() {
        assert_eq!([256, 128, 64, 32].map(lod), [0, 1, 2, 3]);
    }
}
