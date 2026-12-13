//! Meshes read once (stage B1 of the GPU geometry, docs/superpowers/specs/2026-12-13-mesh-cache-design.md).
//!
//! `gpu_mesh::draw` walked a mesh's polygon records in guest memory every picture: indices,
//! normals, flag bytes, the same each time. Here a mesh's polygons are read once into a `Mesh`,
//! kept by its triangle and quad records' addresses (the game fills one header in turn for many
//! meshes) and checked against the header's counts at each use. The cache is dropped when a race's clock starts
//! anew (`frames::logic_step`), so a header that happens to match is not trusted across races.
//!
//! Read every picture, not kept: a polygon's drawn byte (its drawn bit and, for quads, the split
//! bit) and its mode-8 byte, the texture number (the first i16 of its texture places: animated
//! textures change it), the vertices and their light.

use std::collections::HashMap;
use std::rc::Rc;

/// The setting "Mesh cache" (F10 Advanced). Off: the records read from memory every picture.
pub static MESH_CACHE: win32::platform::setting::Setting =
    win32::platform::setting::Setting::new("MeshCache", "MESH_CACHE", true);

/// Guest memory as the cache reads it (the game's, or a test's).
pub trait Mem {
    fn rd8(&self, a: u32) -> u8;
    fn rd32(&self, a: u32) -> u32;
    fn rd_i16(&self, a: u32) -> i32 {
        (self.rd8(a) as u16 | (self.rd8(a + 1) as u16) << 8) as i16 as i32
    }
    fn rd_i32(&self, a: u32) -> i32 {
        self.rd32(a) as i32
    }
}

/// The game's memory.
pub struct Guest;

impl Mem for Guest {
    fn rd8(&self, a: u32) -> u8 {
        win32::platform::mem().rd8(a)
    }
    fn rd32(&self, a: u32) -> u32 {
        win32::platform::mem().rd32(a)
    }
    fn rd_i16(&self, a: u32) -> i32 {
        win32::platform::mem().rd16(a) as i16 as i32
    }
}

/// What identifies a mesh's polygons: the vertex, triangle and quad pointers and counts.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Header {
    pub verts: u32,
    pub tris: u32,
    pub quads: u32,
    pub count: i32,
    pub tri_count: i32,
    pub quad_count: i32,
}

impl Header {
    pub fn read(m: &impl Mem, mesh: u32) -> Header {
        Header {
            verts: m.rd32(mesh + 0xc),
            tris: m.rd32(mesh + 0x14),
            quads: m.rd32(mesh + 0x18),
            count: m.rd_i16(mesh),
            tri_count: m.rd_i16(mesh + 2),
            quad_count: m.rd_i16(mesh + 4),
        }
    }
}

/// A polygon (triangle record 0x28 bytes, quad record 0x44) as `gpu_mesh` draws it.
#[derive(Clone, PartialEq, Debug)]
pub struct Face {
    /// the record
    pub at: u32,
    /// its vertices' numbers (3 or 4: `n`)
    pub idx: [usize; 4],
    pub n: usize,
    /// the whole polygon's normal (16.16), and each half's (quads: drawn split when the drawn
    /// byte has bit 4, read each picture)
    pub normal: [i32; 3],
    pub halves: Option<[[i32; 3]; 2]>,
    /// the texture places (the texture number, then s t bytes a corner)
    pub uv: u32,
    pub colour: u32,
    /// the fill's flags: (b & 3) | the record's flag byte
    pub flags: u32,
    pub b: u8,
    pub quad: bool,
    /// the drawn byte and the mode-8 byte, read each picture
    pub drawn_at: u32,
    pub mode8_at: u32,
}

/// A mesh's polygons: its triangles, then its quads (the game's order).
#[derive(Clone, PartialEq, Debug)]
pub struct Mesh {
    pub header: Header,
    pub faces: Vec<Face>,
}

fn normal(m: &impl Mem, at: u32) -> [i32; 3] {
    std::array::from_fn(|k| m.rd_i32(at + 4 * k as u32))
}

/// Read mesh `mesh`'s polygons.
pub fn read_mesh(m: &impl Mem, mesh: u32) -> Mesh {
    let header = Header::read(m, mesh);
    let mut faces = Vec::with_capacity((header.tri_count.max(0) + header.quad_count.max(0)) as usize);
    for t in 0..header.tri_count.max(0) as u32 {
        let at = header.tris + 0x28 * t;
        let b = m.rd8(at + 0x1b);
        faces.push(Face {
            at,
            idx: [
                m.rd_i16(at + 0x14) as usize,
                m.rd_i16(at + 0x16) as usize,
                m.rd_i16(at + 0x18) as usize,
                0,
            ],
            n: 3,
            normal: normal(m, at),
            halves: None,
            uv: m.rd32(at + 0xc),
            colour: m.rd32(at + 0x10),
            flags: (b & 3) as u32 | m.rd8(at + 0x1a) as u32,
            b,
            quad: false,
            drawn_at: at + 0x1c,
            mode8_at: at + 0x1f,
        });
    }
    for q in 0..header.quad_count.max(0) as u32 {
        let at = header.quads + 0x44 * q;
        let b = m.rd8(at + 0x35);
        faces.push(Face {
            at,
            idx: std::array::from_fn(|k| m.rd_i16(at + 0x2c + 2 * k as u32) as usize),
            n: 4,
            normal: normal(m, at),
            halves: Some([normal(m, at + 0xc), normal(m, at + 0x18)]),
            uv: m.rd32(at + 0x24),
            colour: m.rd32(at + 0x28),
            flags: (b & 3) as u32 | m.rd8(at + 0x34) as u32,
            b,
            quad: true,
            drawn_at: at + 0x36,
            mode8_at: at + 0x39,
        });
    }
    Mesh { header, faces }
}

/// Cached meshes by their triangle and quad records' addresses: the game fills one header in
/// turn for many meshes (0x11b6b1c, a sector's objects), so its address names none of them.
pub type Cache = HashMap<(u32, u32), Rc<Mesh>>;

/// The mesh whose header is at `mesh`, from `cache`; read anew when missing or its counts
/// changed.
pub fn get_in(m: &impl Mem, cache: &mut Cache, mesh: u32) -> Rc<Mesh> {
    let h = Header::read(m, mesh);
    let same = |c: &Header| (c.count, c.tri_count, c.quad_count) == (h.count, h.tri_count, h.quad_count);
    match cache.get(&(h.tris, h.quads)) {
        Some(c) if same(&c.header) => c.clone(),
        _ => {
            let c = Rc::new(read_mesh(m, mesh));
            cache.insert((h.tris, h.quads), c.clone());
            c
        }
    }
}

/// The first field in which two readings of a face differ.
#[cfg(any(feature = "cheats", test))]
fn differs(a: &Face, b: &Face) -> Option<&'static str> {
    [
        (a.idx != b.idx || a.n != b.n, "indices"),
        (a.normal != b.normal, "normal"),
        (a.halves != b.halves, "halves"),
        (a.uv != b.uv, "texture places"),
        (a.colour != b.colour, "colour"),
        (a.flags != b.flags || a.b != b.b, "flags"),
    ]
    .into_iter()
    .find_map(|(d, name)| d.then_some(name))
}

/// The check build's test of a cached mesh against memory: each field found changed is logged
/// once a mesh (`mesh cache: ...`), for the races driven by hand on every track.
#[cfg(feature = "cheats")]
pub fn check(mesh: u32, cached: &Mesh) {
    use std::collections::HashSet;
    use std::sync::Mutex;
    static SEEN: Mutex<Option<HashSet<((u32, u32), &'static str)>>> = Mutex::new(None);
    let records = (cached.header.tris, cached.header.quads);
    let fresh = read_mesh(&Guest, mesh);
    let mut seen = SEEN.lock().unwrap();
    let seen = seen.get_or_insert_with(HashSet::new);
    for (k, (a, b)) in cached.faces.iter().zip(&fresh.faces).enumerate() {
        if let Some(field) = differs(a, b)
            && seen.insert((records, field))
        {
            eprintln!("mesh cache: {mesh:#x} face {k} {field} differs ({a:?} now {b:?})");
        }
    }
}

thread_local! {
    static CACHE: std::cell::RefCell<Cache> = std::cell::RefCell::new(HashMap::new());
}

/// The game's mesh at `mesh` (an `Rc`: drawing it may draw another mesh, which uses the cache
/// too).
pub fn get(mesh: u32) -> Rc<Mesh> {
    CACHE.with_borrow_mut(|c| get_in(&Guest, c, mesh))
}

/// Forget every mesh of `cache`.
fn clear_in(cache: &mut Cache) {
    cache.clear();
}

/// Forget every mesh (a race's clock started anew: memory may hold other meshes now).
pub fn clear() {
    CACHE.with_borrow_mut(clear_in);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    /// Bytes by address (0 where none written).
    #[derive(Default)]
    struct Fake(RefCell<HashMap<u32, u8>>);

    impl Mem for Fake {
        fn rd8(&self, a: u32) -> u8 {
            *self.0.borrow().get(&a).unwrap_or(&0)
        }
        fn rd32(&self, a: u32) -> u32 {
            u32::from_le_bytes(std::array::from_fn(|k| self.rd8(a + k as u32)))
        }
    }

    impl Fake {
        fn w8(&self, a: u32, v: u8) {
            self.0.borrow_mut().insert(a, v);
        }
        fn w16(&self, a: u32, v: i16) {
            for (k, b) in v.to_le_bytes().into_iter().enumerate() {
                self.w8(a + k as u32, b);
            }
        }
        fn w32(&self, a: u32, v: u32) {
            for (k, b) in v.to_le_bytes().into_iter().enumerate() {
                self.w8(a + k as u32, b);
            }
        }
    }

    const MESH: u32 = 0x1000;
    const VERTS: u32 = 0x2000;
    const TRIS: u32 = 0x3000;
    const QUADS: u32 = 0x4000;

    /// A mesh of 4 vertices, one triangle (0, 1, 2) and one split quad (0, 1, 2, 3).
    fn mesh() -> Fake {
        let f = Fake::default();
        f.w16(MESH, 4);
        f.w16(MESH + 2, 1);
        f.w16(MESH + 4, 1);
        f.w32(MESH + 0xc, VERTS);
        f.w32(MESH + 0x14, TRIS);
        f.w32(MESH + 0x18, QUADS);
        // the triangle: normal, texture places, colour, indices, flags
        f.w32(TRIS, 1);
        f.w32(TRIS + 4, 2);
        f.w32(TRIS + 8, 3);
        f.w32(TRIS + 0xc, 0x5000);
        f.w32(TRIS + 0x10, 0x00ff_8000);
        f.w16(TRIS + 0x14, 0);
        f.w16(TRIS + 0x16, 1);
        f.w16(TRIS + 0x18, 2);
        f.w8(TRIS + 0x1a, 0x60);
        f.w8(TRIS + 0x1b, 0x06);
        f.w8(TRIS + 0x1c, 1);
        // the quad: normal, halves' normals, texture places, colour, indices, flags
        f.w32(QUADS, 4);
        f.w32(QUADS + 0xc, 5);
        f.w32(QUADS + 0x18, 6);
        f.w32(QUADS + 0x24, 0x6000);
        f.w32(QUADS + 0x28, 7);
        for k in 0..4 {
            f.w16(QUADS + 0x2c + 2 * k, k as i16);
        }
        f.w8(QUADS + 0x34, 0x40);
        f.w8(QUADS + 0x35, 0x21);
        f.w8(QUADS + 0x36, 0x11);
        f
    }

    #[test]
    fn reads_triangle() {
        let m = read_mesh(&mesh(), MESH);
        let t = &m.faces[0];
        assert_eq!((t.at, t.idx, t.n, t.quad), (TRIS, [0, 1, 2, 0], 3, false));
        assert_eq!(t.normal, [1, 2, 3]);
        assert_eq!(t.halves, None);
        assert_eq!((t.uv, t.colour, t.b), (0x5000, 0x00ff_8000, 0x06));
        assert_eq!(t.flags, 0x06 & 3 | 0x60);
        assert_eq!((t.drawn_at, t.mode8_at), (TRIS + 0x1c, TRIS + 0x1f));
    }

    #[test]
    fn reads_split_quad() {
        let m = read_mesh(&mesh(), MESH);
        let q = &m.faces[1];
        assert_eq!((q.at, q.idx, q.n, q.quad), (QUADS, [0, 1, 2, 3], 4, true));
        assert_eq!(q.normal, [4, 0, 0]);
        assert_eq!(q.halves, Some([[5, 0, 0], [6, 0, 0]]));
        assert_eq!((q.uv, q.colour, q.b), (0x6000, 7, 0x21));
        assert_eq!(q.flags, 0x21 & 3 | 0x40);
        assert_eq!((q.drawn_at, q.mode8_at), (QUADS + 0x36, QUADS + 0x39));
    }

    #[test]
    fn header_change_rebuilds() {
        let f = mesh();
        let mut cache = HashMap::new();
        assert_eq!(get_in(&f, &mut cache, MESH).faces.len(), 2);
        f.w16(MESH + 2, 0);
        assert_eq!(get_in(&f, &mut cache, MESH).faces.len(), 1);
    }

    #[test]
    fn same_header_kept() {
        let f = mesh();
        let mut cache = HashMap::new();
        let a = get_in(&f, &mut cache, MESH);
        f.w32(TRIS, 9);
        let b = get_in(&f, &mut cache, MESH);
        assert!(Rc::ptr_eq(&a, &b));
    }

    #[test]
    fn scratch_header_keeps_both() {
        // the game fills one header in turn for different meshes (0x11b6b1c): each mesh's
        // polygons are kept by their own records, not by the header's address
        let f = mesh();
        let mut cache = HashMap::new();
        let a = get_in(&f, &mut cache, MESH);
        f.w32(MESH + 0x14, TRIS + 0x100);
        f.w32(MESH + 0x18, QUADS + 0x100);
        let b = get_in(&f, &mut cache, MESH);
        f.w32(MESH + 0x14, TRIS);
        f.w32(MESH + 0x18, QUADS);
        assert!(Rc::ptr_eq(&a, &get_in(&f, &mut cache, MESH)));
        assert!(!Rc::ptr_eq(&a, &b));
    }

    #[test]
    fn cleared_on_reset() {
        // another mesh in the same memory with the same header (a new race): only a cleared
        // cache sees it
        let f = mesh();
        let mut cache = HashMap::new();
        get_in(&f, &mut cache, MESH);
        f.w32(TRIS + 0x10, 1);
        assert_eq!(get_in(&f, &mut cache, MESH).faces[0].colour, 0x00ff_8000);
        clear_in(&mut cache);
        assert_eq!(get_in(&f, &mut cache, MESH).faces[0].colour, 1);
    }

    #[test]
    fn differs_names_field() {
        let f = mesh();
        let a = read_mesh(&f, MESH);
        f.w32(TRIS + 0x10, 1);
        let b = read_mesh(&f, MESH);
        assert_eq!(differs(&a.faces[0], &b.faces[0]), Some("colour"));
        assert_eq!(differs(&a.faces[1], &b.faces[1]), None);
    }

    #[test]
    fn texture_read_each_frame() {
        // the texture number is not kept: read through `uv` it shows a change
        let f = mesh();
        let m = read_mesh(&f, MESH);
        f.w16(0x5000, 42);
        assert_eq!(f.rd_i16(m.faces[0].uv), 42);
    }
}
