//! SGL's display lists: lists, transforms, convex objects of planes, meshes, materials, lights,
//! cameras and viewports, rendered by `sgl_render` into `sgl.rs`'s polygons. POD's PowerVR
//! build (WPODPVR.EXE) draws its whole picture this way.
//!
//! As the SGL sources Imagination published describe it (github.com/powervr-graphics/
//! PowerVR-Series1, `Source/dl*.c` building, `Source/rn*.c` rendering; MIT):
//! - Transforms post-multiply (a later call applies to the object first). Camera space is x
//!   right, y up, z into the screen; a point shows at `zoom * camera rectangle / 2 * x / z`.
//! - A convex object is the intersection of the half-spaces behind its planes (normals point
//!   out). The board ray-casts every pixel, so an object with few planes (a floor, the sky) goes
//!   to the horizon. Here each visible plane is a big quad cut by the object's other planes, then
//!   by the view's frustum (near, far, the viewport's sides), in camera space.
//! - Meshes: faces of 3 or 4 vertices, the first three give the plane, the shading and the
//!   texture's mapping.
//! - Shading is SGL's flat model (ambient, glow, diffuse, specular, point lights with spots, no
//!   distance falloff), per vertex where the vertices have normals. A texture multiplies the
//!   terms its texture effect names; the others (a highlight added on top) are left out.
//! - Light and shadow volumes are not drawn (they are never visible themselves).

use super::sgl::{self, Corner};
use super::{arg, log, mem, tween};
use recomp::rt::Cpu;
use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

type V3 = [f32; 3];

fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn mul(a: V3, k: f32) -> V3 {
    [a[0] * k, a[1] * k, a[2] * k]
}
fn times(a: V3, b: V3) -> V3 {
    [a[0] * b[0], a[1] * b[1], a[2] * b[2]]
}
fn dot(a: V3, b: V3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn norm(a: V3) -> V3 {
    let l = dot(a, a).sqrt();
    if l > 1e-20 { mul(a, 1.0 / l) } else { a }
}
fn min1(a: V3) -> V3 {
    a.map(|v| v.clamp(0.0, 1.0))
}

const ERR_BAD_NAME: i32 = -253;
const ERR_NO_MESH: i32 = -247;
const DEFAULT_LIST: i32 = -1;
const NULL_TEXTURE: i32 = -1;

// ---- guest arguments -------------------------------------------------------------------------

fn f(c: &Cpu, k: usize) -> f32 {
    f32::from_bits(arg(c, k as u32))
}

/// A vector (or colour) the argument points to; None for NULL.
fn v3(c: &Cpu, k: usize) -> Option<V3> {
    let p = arg(c, k as u32);
    (p != 0).then(|| v3_at(p))
}

fn v3_at(p: u32) -> V3 {
    let m = mem();
    [0, 4, 8].map(|o| f32::from_bits(m.rd32(p + o)))
}

fn uv_at(p: u32) -> [f32; 2] {
    let m = mem();
    [0, 4].map(|o| f32::from_bits(m.rd32(p + o)))
}

fn colour(c: &Cpu, k: usize) -> V3 {
    min1(v3(c, k).unwrap_or([0.0; 3]))
}

// ---- matrices ----------------------------------------------------------------------------------

/// A 3x4 matrix (column vectors: `v' = M v`, the last column the translation).
#[derive(Clone, Copy, PartialEq)]
struct Mat([[f32; 4]; 3]);

impl Mat {
    const ID: Mat = Mat([[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]]);

    fn mul(&self, o: &Mat) -> Mat {
        let (a, b) = (&self.0, &o.0);
        let mut r = [[0.0; 4]; 3];
        for i in 0..3 {
            for j in 0..4 {
                r[i][j] = a[i][0] * b[0][j] + a[i][1] * b[1][j] + a[i][2] * b[2][j];
            }
            r[i][3] += a[i][3];
        }
        Mat(r)
    }

    fn point(&self, v: V3) -> V3 {
        let m = &self.0;
        [0, 1, 2].map(|i| m[i][0] * v[0] + m[i][1] * v[1] + m[i][2] * v[2] + m[i][3])
    }

    fn dir(&self, v: V3) -> V3 {
        let m = &self.0;
        [0, 1, 2].map(|i| m[i][0] * v[0] + m[i][1] * v[1] + m[i][2] * v[2])
    }

    /// A normal: by the 3x3 part's cofactors (its inverse transpose times the determinant),
    /// right for any scaling; not normalised.
    fn normal(&self, n: V3) -> V3 {
        let m = &self.0;
        let col = |j: usize| [m[0][j], m[1][j], m[2][j]];
        let (c0, c1, c2) = (col(0), col(1), col(2));
        let (r0, r1, r2) = (cross(c1, c2), cross(c2, c0), cross(c0, c1));
        // cofactor matrix rows r0 r1 r2 as columns: C n = r0 n0 + r1 n1 + r2 n2
        add(add(mul(r0, n[0]), mul(r1, n[1])), mul(r2, n[2]))
    }

    /// The inverse of the matrix with its scaling taken out (the axes made unit length,
    /// reflections kept): the camera's view.
    fn view_of(&self) -> Mat {
        let m = &self.0;
        let col = |j: usize| norm([m[0][j], m[1][j], m[2][j]]);
        let (x, y, z) = (col(0), col(1), col(2));
        let t = [m[0][3], m[1][3], m[2][3]];
        let row = |a: V3| [a[0], a[1], a[2], -dot(a, t)];
        Mat([row(x), row(y), row(z)])
    }

    /// The 3x3 part as a rotation and the length of each axis (column), if it is one with
    /// its axes scaled (no reflection, no shear).
    fn rotation_scale(&self) -> Option<([f64; 9], [f64; 3])> {
        let m = &self.0;
        let s: [f64; 3] =
            std::array::from_fn(|j| (0..3).map(|i| (m[i][j] as f64).powi(2)).sum::<f64>().sqrt());
        if s.iter().any(|&v| v < 1e-9) {
            return None;
        }
        let r: [f64; 9] = std::array::from_fn(|k| m[k / 3][k % 3] as f64 / s[k % 3]);
        let det = r[0] * (r[4] * r[8] - r[5] * r[7]) - r[1] * (r[3] * r[8] - r[5] * r[6])
            + r[2] * (r[3] * r[7] - r[4] * r[6]);
        (tween::is_rotation(&r, 0.02) && det > 0.0).then_some((r, s))
    }
}

/// The most a transform's origin moves between two logic frames to be interpolated: more is a
/// jump (a car put back on the track, the camera switched). POD's cars went 0.75 a frame at
/// 166 km/h (measured, 90 frames a second).
const MAX_STEP: f32 = 10.0;

/// `a` to `b` by `t` (0..1): the origin on a line, rotations the short way (quaternions),
/// the axes' lengths on a line; anything else element by element. None: a jump (take `b`).
fn mix(a: &Mat, b: &Mat, t: f32) -> Option<Mat> {
    if a == b {
        return Some(*b);
    }
    let origin = |m: &Mat| [m.0[0][3], m.0[1][3], m.0[2][3]];
    let d = sub(origin(b), origin(a));
    if dot(d, d).sqrt() > MAX_STEP {
        return None;
    }
    let l = |p: f32, q: f32| p + (q - p) * t;
    let mut r = Mat(std::array::from_fn(|i| {
        std::array::from_fn(|j| l(a.0[i][j], b.0[i][j]))
    }));
    if let (Some((ra, sa)), Some((rb, sb))) = (a.rotation_scale(), b.rotation_scale()) {
        let (qa, mut qb) = (tween::quat(&ra), tween::quat(&rb));
        let mut dt: f64 = (0..4).map(|i| qa[i] * qb[i]).sum();
        if dt < 0.0 {
            qb = qb.map(|v| -v);
            dt = -dt;
        }
        // more than 60° in a frame: which way it turned cannot be told
        if dt < 0.866 {
            return None;
        }
        let t = t as f64;
        let q: [f64; 4] = std::array::from_fn(|i| qa[i] + (qb[i] - qa[i]) * t);
        let n = q.iter().map(|v| v * v).sum::<f64>().sqrt();
        let rot = tween::from_quat(q.map(|v| v / n));
        for i in 0..3 {
            for j in 0..3 {
                r.0[i][j] = (rot[3 * i + j] * (sa[j] + (sb[j] - sa[j]) * t)) as f32;
            }
        }
    }
    Some(r)
}

// ---- pictures between logic frames -------------------------------------------------------------

/// Where a picture drawn now is in the game's race (set by the game, `set_tween`): the newest
/// logic frame's number and the share of the way from the frame before it (0..1). None:
/// not in a race, every picture as the lists are.
static TWEEN: Mutex<Option<fn() -> Option<(u64, f32)>>> = Mutex::new(None);

/// The game's clock for pictures between its logic frames (`picture`).
pub fn set_tween(f: fn() -> Option<(u64, f32)>) {
    *TWEEN.lock().unwrap_or_else(|e| e.into_inner()) = Some(f);
}

fn tween_now() -> Option<(u64, f32)> {
    (*TWEEN.lock().unwrap_or_else(|e| e.into_inner()))?()
}

/// The transforms at the last two logic frames, by item (an item's number is never used
/// again, so the same number is the same transform).
struct Noted {
    frame: u64,
    cur: HashMap<usize, Mat>,
    prev: HashMap<usize, Mat>,
}

static NOTED: Mutex<Option<Noted>> = Mutex::new(None);

/// The renders of the last frame (viewport or device, camera or list), drawn again by a
/// picture.
static RENDERS: Mutex<Vec<(i32, i32)>> = Mutex::new(Vec::new());

impl Scene {
    fn transforms(&self) -> HashMap<usize, Mat> {
        self.items
            .iter()
            .enumerate()
            .filter_map(|(k, it)| match it {
                Some(Item::Transform(m)) => Some((k, *m)),
                _ => None,
            })
            .collect()
    }

    /// At logic frame `frame`'s own render: the transforms as they are.
    fn note(&self, frame: u64) {
        let mut n = NOTED.lock().unwrap_or_else(|e| e.into_inner());
        let cur = self.transforms();
        *n = Some(match n.take() {
            Some(old) if old.frame == frame => Noted { cur, ..old },
            Some(old) if old.frame + 1 == frame => Noted {
                frame,
                cur,
                prev: old.cur,
            },
            _ => Noted {
                frame,
                cur,
                prev: HashMap::new(),
            },
        });
    }

    /// `f` with every noted transform at `t` of the way from the frame before to the newest
    /// noted one, then put back.
    fn tweened<R>(&mut self, t: f32, f: impl FnOnce(&Scene) -> R) -> R {
        let mut put = Vec::new();
        if let Some(n) = NOTED.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            for (&k, cur) in &n.cur {
                let Some(prev) = n.prev.get(&k) else { continue };
                if let (Some(m), Some(Some(Item::Transform(now)))) =
                    (mix(prev, cur, t), self.items.get_mut(k))
                {
                    put.push((k, *now));
                    *now = m;
                }
            }
        }
        let r = f(self);
        for (k, m) in put {
            self.items[k] = Some(Item::Transform(m));
        }
        r
    }
}

/// A picture between two logic frames: the last frame's renders again, everything noted at
/// its place between them, the game's HUD of the last frame over it, shown. False: not in a
/// race, nothing drawn.
pub fn picture(c: &mut Cpu) -> bool {
    let (Some((_, t)), Some((w, h))) = (tween_now(), sgl::screen()) else {
        return false;
    };
    let renders = RENDERS.lock().unwrap_or_else(|e| e.into_inner()).clone();
    if renders.is_empty() {
        return false;
    }
    for (target, what) in renders {
        let (polys, rect, background) = with(|s| s.tweened(t, |s| s.polys(target, what, w, h)));
        for (texture, translucent, fog, corners) in &polys {
            sgl::add_polygon(*texture, *translucent, *fog, true, corners);
        }
        sgl::show(c, rect.map(|v| v as u32), background, sgl::Out::Keep);
    }
    sgl::show_with_hud(c)
}

// ---- the display lists -------------------------------------------------------------------------

#[derive(Clone, Copy)]
struct Material {
    diffuse: V3,
    ambient: V3,
    specular: V3,
    shininess: i32,
    glow: V3,
    opacity: f32,
    texture: Option<i32>,
    /// the texture multiplies: ambient, diffuse, specular, glow
    effect: [bool; 4],
}

impl Material {
    const START: Material = Material {
        diffuse: [0.5; 3],
        ambient: [0.5; 3],
        specular: [0.0; 3],
        shininess: 0,
        glow: [0.0; 3],
        opacity: 1.0,
        texture: None,
        effect: [true, true, false, false],
    };
}

/// A material node: the fields it sets.
#[derive(Clone, Copy, Default)]
struct MatDelta {
    diffuse: Option<V3>,
    ambient: Option<V3>,
    specular: Option<(V3, i32)>,
    glow: Option<V3>,
    opacity: Option<f32>,
    texture: Option<Option<i32>>,
    effect: Option<[bool; 4]>,
}

impl MatDelta {
    fn apply(&self, m: &mut Material) {
        if let Some(v) = self.diffuse {
            m.diffuse = v;
        }
        if let Some(v) = self.ambient {
            m.ambient = v;
        }
        if let Some((v, s)) = self.specular {
            m.specular = v;
            m.shininess = s;
        }
        if let Some(v) = self.glow {
            m.glow = v;
        }
        if let Some(v) = self.opacity {
            m.opacity = v;
        }
        if let Some(v) = self.texture {
            m.texture = v;
        }
        if let Some(v) = self.effect {
            m.effect = v;
        }
    }
}

struct Plane {
    p: V3,
    n: V3,
    invisible: bool,
    /// the three points of `sgl_add_plane`, their normals and uvs (None: a simple plane)
    pts: Option<[V3; 3]>,
    normals: Option<[V3; 3]>,
    uvs: Option<[[f32; 2]; 3]>,
}

struct Vertex {
    p: V3,
    n: Option<V3>,
    uv: Option<[f32; 2]>,
}

enum Item {
    List {
        nodes: Vec<usize>,
        preserve: bool,
        process: bool,
    },
    Transform(Mat),
    Convex {
        planes: Vec<Plane>,
        /// a light or shadow volume: never drawn
        volume: bool,
    },
    Mesh {
        verts: Vec<Vertex>,
        faces: Vec<Vec<usize>>,
    },
    Material(MatDelta),
    Ambient {
        colour: V3,
        relative: bool,
    },
    Point {
        colour: V3,
        dir: V3,
        pos: V3,
        concentration: i32,
    },
    Switch {
        light: i32,
        on: bool,
    },
    Camera(Camera),
    Translucent,
    QualFog(bool),
}

#[derive(Clone, Copy)]
struct Camera {
    zoom: f32,
    foreground: f32,
    inv_background: f32,
    background: V3,
    /// colour, density
    fog: Option<(V3, f32)>,
}

#[derive(Clone, Copy)]
struct Viewport {
    /// left top right bottom, pixels, inclusive
    rect: [i32; 4],
    /// the camera rectangle
    cam: [f32; 4],
}

struct Scene {
    items: Vec<Option<Item>>,
    /// the list each item is in
    parent: HashMap<usize, usize>,
    names: HashMap<i32, usize>,
    name_of: HashMap<usize, i32>,
    next_name: i32,
    default_list: usize,
    cur_list: usize,
    cur_transform: Option<usize>,
    cur_convex: Option<usize>,
    cur_mesh: Option<usize>,
    cur_material: Option<usize>,
    viewports: HashMap<i32, Viewport>,
}

static SCENE: Mutex<Option<Scene>> = Mutex::new(None);

fn with<R>(f: impl FnOnce(&mut Scene) -> R) -> R {
    let mut g = SCENE.lock().unwrap_or_else(|e| e.into_inner());
    let s = g.get_or_insert_with(|| Scene {
        items: vec![Some(Item::List {
            nodes: Vec::new(),
            preserve: true,
            process: true,
        })],
        parent: HashMap::new(),
        names: HashMap::new(),
        name_of: HashMap::new(),
        next_name: 1,
        default_list: 0,
        cur_list: 0,
        cur_transform: None,
        cur_convex: None,
        cur_mesh: None,
        cur_material: None,
        viewports: HashMap::new(),
    });
    f(s)
}

/// What a call completes (the current material, transform, convex, mesh).
const ALL: [bool; 4] = [true; 4];

impl Scene {
    fn complete(&mut self, [mat, tr, cvx, mesh]: [bool; 4]) {
        if mat {
            self.cur_material = None;
        }
        if tr {
            self.cur_transform = None;
        }
        if cvx {
            self.cur_convex = None;
        }
        if mesh {
            self.cur_mesh = None;
        }
    }

    fn new_item(&mut self, item: Item) -> usize {
        self.items.push(Some(item));
        self.items.len() - 1
    }

    /// An item appended to the current list.
    fn append(&mut self, item: Item) -> usize {
        let k = self.new_item(item);
        let l = self.cur_list;
        if let Some(Item::List { nodes, .. }) = &mut self.items[l] {
            nodes.push(k);
        }
        self.parent.insert(k, l);
        k
    }

    fn name(&mut self, k: usize) -> i32 {
        let n = self.next_name;
        self.next_name += 1;
        self.names.insert(n, k);
        self.name_of.insert(k, n);
        n
    }

    fn named(&self, n: i32) -> Option<usize> {
        self.names.get(&n).copied()
    }

    fn item(&self, k: usize) -> Option<&Item> {
        self.items.get(k)?.as_ref()
    }

    /// An item and everything in it gone, their names freed.
    fn drop_item(&mut self, k: usize) {
        if let Some(Some(Item::List { nodes, .. })) = self.items.get(k) {
            for n in nodes.clone() {
                self.drop_item(n);
            }
        }
        if let Some(n) = self.name_of.remove(&k) {
            self.names.remove(&n);
        }
        self.parent.remove(&k);
        self.items[k] = None;
    }

    fn transform(&mut self) -> usize {
        self.complete([false, false, true, false]);
        match self.cur_transform {
            Some(t) => t,
            None => {
                let t = self.append(Item::Transform(Mat::ID));
                self.cur_transform = Some(t);
                t
            }
        }
    }

    fn post_multiply(&mut self, op: Mat) {
        let t = self.transform();
        if let Some(Some(Item::Transform(m))) = self.items.get_mut(t) {
            *m = m.mul(&op);
        }
    }

    fn material(&mut self, f: impl FnOnce(&mut MatDelta)) {
        self.complete([false, true, true, true]);
        let k = match self.cur_material {
            Some(k) => k,
            None => {
                let k = self.append(Item::Material(MatDelta::default()));
                self.cur_material = Some(k);
                k
            }
        };
        if let Some(Some(Item::Material(d))) = self.items.get_mut(k) {
            f(d);
        }
    }

    fn open_convex(&mut self) -> usize {
        self.complete([true, true, false, true]);
        match self.cur_convex {
            Some(k) => k,
            None => {
                let k = self.append(Item::Convex {
                    planes: Vec::new(),
                    volume: false,
                });
                self.cur_convex = Some(k);
                k
            }
        }
    }

    fn add_plane(&mut self, plane: Plane) {
        let k = self.open_convex();
        if let Some(Some(Item::Convex { planes, .. })) = self.items.get_mut(k) {
            if planes.len() < 100 {
                planes.push(plane);
            }
        }
    }
}

// ---- calls: lists ------------------------------------------------------------------------------

/// sgl_create_list(generate_name, preserve_state, separate_list)
pub(super) fn sgl_create_list(c: &mut Cpu) -> u32 {
    let (want_name, preserve, separate) = (arg(c, 0) != 0, arg(c, 1) != 0, arg(c, 2) != 0);
    let want_name = want_name || separate || !preserve;
    with(|s| {
        s.complete(ALL);
        let list = Item::List {
            nodes: Vec::new(),
            preserve,
            process: true,
        };
        let k = if separate { s.new_item(list) } else { s.append(list) };
        s.cur_list = k;
        if want_name { s.name(k) } else { -1 }
    }) as u32
}

pub(super) fn sgl_to_parent(_: &mut Cpu) -> u32 {
    with(|s| {
        s.complete(ALL);
        if let Some(&p) = s.parent.get(&s.cur_list) {
            s.cur_list = p;
        }
    });
    0
}

/// sgl_modify_list(name, clear)
pub(super) fn sgl_modify_list(c: &mut Cpu) -> u32 {
    let (name, clear) = (arg(c, 0) as i32, arg(c, 1) != 0);
    with(|s| {
        s.complete(ALL);
        let k = if name == DEFAULT_LIST {
            s.default_list
        } else {
            match s.named(name) {
                Some(k) if matches!(s.item(k), Some(Item::List { .. })) => k,
                _ => return ERR_BAD_NAME,
            }
        };
        s.cur_list = k;
        if clear {
            let old = match &mut s.items[k] {
                Some(Item::List { nodes, .. }) => std::mem::take(nodes),
                _ => Vec::new(),
            };
            for n in old {
                s.drop_item(n);
            }
        }
        0
    }) as u32
}

pub(super) fn sgl_delete_list(c: &mut Cpu) -> u32 {
    let name = arg(c, 0) as i32;
    with(|s| {
        s.complete(ALL);
        let Some(k) = s.named(name).filter(|&k| matches!(s.item(k), Some(Item::List { .. })))
        else {
            return ERR_BAD_NAME;
        };
        let parent = s.parent.get(&k).copied();
        // the current list inside it: its parent becomes current
        let mut l = Some(s.cur_list);
        while let Some(x) = l {
            if x == k {
                s.cur_list = parent.unwrap_or(s.default_list);
                break;
            }
            l = s.parent.get(&x).copied();
        }
        if let Some(p) = parent {
            if let Some(Item::List { nodes, .. }) = &mut s.items[p] {
                nodes.retain(|&n| n != k);
            }
        }
        s.drop_item(k);
        0
    }) as u32
}

/// sgl_set_ignore_list(name, ignore)
pub(super) fn sgl_set_ignore_list(c: &mut Cpu) -> u32 {
    let (name, ignore) = (arg(c, 0) as i32, arg(c, 1) != 0);
    with(|s| match s.named(name).and_then(|k| s.items[k].as_mut()) {
        Some(Item::List { process, .. }) => {
            *process = !ignore;
            0
        }
        _ => ERR_BAD_NAME,
    }) as u32
}

// ---- calls: transforms -------------------------------------------------------------------------

pub(super) fn sgl_create_transform(c: &mut Cpu) -> u32 {
    let want_name = arg(c, 0) != 0;
    with(|s| {
        s.complete([false, true, true, false]);
        let k = s.append(Item::Transform(Mat::ID));
        s.cur_transform = Some(k);
        if want_name { s.name(k) } else { -1 }
    }) as u32
}

/// sgl_modify_transform(name, clear)
pub(super) fn sgl_modify_transform(c: &mut Cpu) -> u32 {
    let (name, clear) = (arg(c, 0) as i32, arg(c, 1) != 0);
    with(|s| {
        s.complete([false, true, true, false]);
        match s.named(name).filter(|&k| matches!(s.item(k), Some(Item::Transform(_)))) {
            Some(k) => {
                s.cur_transform = Some(k);
                if clear {
                    s.items[k] = Some(Item::Transform(Mat::ID));
                }
                0
            }
            None => ERR_BAD_NAME,
        }
    }) as u32
}

pub(super) fn sgl_translate(c: &mut Cpu) -> u32 {
    let (x, y, z) = (f(c, 0), f(c, 1), f(c, 2));
    let mut m = Mat::ID;
    m.0[0][3] = x;
    m.0[1][3] = y;
    m.0[2][3] = z;
    with(|s| s.post_multiply(m));
    0
}

pub(super) fn sgl_scale(c: &mut Cpu) -> u32 {
    let k = |v: f32| v.signum() * v.abs().clamp(1e-9, 1e9);
    let (x, y, z) = (k(f(c, 0)), k(f(c, 1)), k(f(c, 2)));
    let mut m = Mat::ID;
    m.0[0][0] = x;
    m.0[1][1] = y;
    m.0[2][2] = z;
    with(|s| s.post_multiply(m));
    0
}

/// sgl_rotate(axis, angle): a quaternion of the axis as it is (not normalised).
pub(super) fn sgl_rotate(c: &mut Cpu) -> u32 {
    let a = v3(c, 0).unwrap_or([0.0, 0.0, 1.0]);
    let angle = f(c, 1);
    let (sn, w) = ((angle / 2.0).sin(), (angle / 2.0).cos());
    let (x, y, z) = (a[0] * sn, a[1] * sn, a[2] * sn);
    let q2 = w * w + x * x + y * y + z * z;
    if q2 <= 0.0 {
        return 0;
    }
    let s = 2.0 / q2;
    let m = Mat([
        [1.0 - s * (y * y + z * z), s * (x * y - z * w), s * (x * z + y * w), 0.0],
        [s * (x * y + z * w), 1.0 - s * (x * x + z * z), s * (y * z - x * w), 0.0],
        [s * (x * z - y * w), s * (y * z + x * w), 1.0 - s * (x * x + y * y), 0.0],
    ]);
    with(|st| st.post_multiply(m));
    0
}

// ---- calls: convex objects ---------------------------------------------------------------------

/// sgl_add_simple_plane(surface_point, normal, invisible)
pub(super) fn sgl_add_simple_plane(c: &mut Cpu) -> u32 {
    let p = v3(c, 0).unwrap_or([0.0; 3]);
    let n = norm(v3(c, 1).unwrap_or([0.0, 0.0, 1.0]));
    let invisible = arg(c, 2) != 0;
    with(|s| {
        s.add_plane(Plane {
            p,
            n,
            invisible,
            pts: None,
            normals: None,
            uvs: None,
        })
    });
    0
}

/// sgl_add_plane(p1, p2, p3, invisible, n1, n2, n3, uv1, uv2, uv3)
pub(super) fn sgl_add_plane(c: &mut Cpu) -> u32 {
    let p = [0, 1, 2].map(|k| v3(c, k).unwrap_or([0.0; 3]));
    let invisible = arg(c, 3) != 0;
    let mut n = cross(sub(p[1], p[0]), sub(p[2], p[0]));
    let (pt, n) = if n.iter().all(|v| v.abs() < 1e-5) {
        ([0.0; 3], [0.0, 0.0, 1.0])
    } else {
        n = norm(n);
        (p[0], n)
    };
    let normals = (arg(c, 4) != 0 && arg(c, 5) != 0 && arg(c, 6) != 0).then(|| {
        let ns = [4, 5, 6].map(|k| norm(v3(c, k).unwrap_or(n)));
        // pointing against the plane: all three turned
        if dot(add(add(ns[0], ns[1]), ns[2]), n) < 0.0 {
            ns.map(|v| mul(v, -1.0))
        } else {
            ns
        }
    });
    let uvs = (arg(c, 7) != 0 && arg(c, 8) != 0 && arg(c, 9) != 0)
        .then(|| [7, 8, 9].map(|k| uv_at(arg(c, k))));
    with(|s| {
        s.add_plane(Plane {
            p: pt,
            n,
            invisible,
            pts: Some(p),
            normals,
            uvs,
        })
    });
    0
}

/// sgl_create_light_volume(generate_name, light_volume, light_name): a convex whose planes
/// follow; never drawn.
pub(super) fn sgl_create_light_volume(c: &mut Cpu) -> u32 {
    let want_name = arg(c, 0) != 0;
    with(|s| {
        s.complete(ALL);
        let k = s.append(Item::Convex {
            planes: Vec::new(),
            volume: true,
        });
        s.cur_convex = Some(k);
        if want_name { s.name(k) } else { 0 }
    }) as u32
}

// ---- calls: meshes -----------------------------------------------------------------------------

pub(super) fn sgl_create_mesh(c: &mut Cpu) -> u32 {
    let want_name = arg(c, 0) != 0;
    with(|s| {
        s.complete(ALL);
        let k = s.append(Item::Mesh {
            verts: Vec::new(),
            faces: Vec::new(),
        });
        s.cur_mesh = Some(k);
        if want_name { s.name(k) } else { 0 }
    }) as u32
}

/// sgl_add_vertices(n, vertices, normals, uvs)
pub(super) fn sgl_add_vertices(c: &mut Cpu) -> u32 {
    let n = arg(c, 0) as i32;
    let (vp, np, tp) = (arg(c, 1), arg(c, 2), arg(c, 3));
    if n <= 0 || vp == 0 {
        return 0;
    }
    let verts: Vec<Vertex> = (0..n as u32)
        .map(|k| Vertex {
            p: v3_at(vp + 12 * k),
            n: (np != 0).then(|| norm(v3_at(np + 12 * k))),
            uv: (tp != 0).then(|| uv_at(tp + 8 * k)),
        })
        .collect();
    with(|s| {
        s.complete([true, true, true, false]);
        let k = match s.cur_mesh {
            Some(k) => k,
            None => {
                let k = s.append(Item::Mesh {
                    verts: Vec::new(),
                    faces: Vec::new(),
                });
                s.cur_mesh = Some(k);
                k
            }
        };
        if let Some(Some(Item::Mesh { verts: v, .. })) = s.items.get_mut(k) {
            v.extend(verts);
        }
    });
    0
}

/// sgl_add_face(n, vertex_ids)
pub(super) fn sgl_add_face(c: &mut Cpu) -> u32 {
    let n = (arg(c, 0) as i32).clamp(3, 4) as u32;
    let ids = arg(c, 1);
    let m = mem();
    let face: Vec<usize> = (0..n).map(|k| m.rd32(ids + 4 * k) as usize).collect();
    with(|s| {
        s.complete([true, true, true, false]);
        let Some(k) = s.cur_mesh else {
            return ERR_NO_MESH;
        };
        if let Some(Some(Item::Mesh { verts, faces })) = s.items.get_mut(k) {
            if face.iter().all(|&i| i < verts.len()) {
                faces.push(face);
            }
        }
        0
    }) as u32
}

// ---- calls: materials --------------------------------------------------------------------------

pub(super) fn sgl_set_diffuse(c: &mut Cpu) -> u32 {
    let v = colour(c, 0);
    with(|s| s.material(|d| d.diffuse = Some(v)));
    0
}

pub(super) fn sgl_set_ambient(c: &mut Cpu) -> u32 {
    let v = colour(c, 0);
    with(|s| s.material(|d| d.ambient = Some(v)));
    0
}

pub(super) fn sgl_set_glow(c: &mut Cpu) -> u32 {
    let v = colour(c, 0);
    with(|s| s.material(|d| d.glow = Some(v)));
    0
}

/// sgl_set_specular(colour, shininess)
pub(super) fn sgl_set_specular(c: &mut Cpu) -> u32 {
    let v = colour(c, 0);
    let sh = arg(c, 1) as i32;
    let sh = if sh <= 0 { 0 } else { sh.clamp(1, 1000) };
    with(|s| s.material(|d| d.specular = Some((v, sh))));
    0
}

pub(super) fn sgl_set_opacity(c: &mut Cpu) -> u32 {
    let o = f(c, 0).clamp(0.0, 1.0);
    with(|s| s.material(|d| d.opacity = Some(o)));
    0
}

/// sgl_set_texture_map(texture, flip_u, flip_v)
pub(super) fn sgl_set_texture_map(c: &mut Cpu) -> u32 {
    let name = arg(c, 0) as i32;
    if arg(c, 1) != 0 || arg(c, 2) != 0 {
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| log!("warn: sgl: mirrored textures (flip u/v) repeat plainly"));
    }
    let t = (name != NULL_TEXTURE).then_some(name);
    with(|s| s.material(|d| d.texture = Some(t)));
    0
}

/// sgl_set_texture_effect(affect_ambient, affect_diffuse, affect_specular, affect_glow)
pub(super) fn sgl_set_texture_effect(c: &mut Cpu) -> u32 {
    let e = [0, 1, 2, 3].map(|k| arg(c, k) != 0);
    with(|s| s.material(|d| d.effect = Some(e)));
    0
}

// ---- calls: lights -----------------------------------------------------------------------------

/// sgl_create_ambient_light(generate_name, colour, relative)
pub(super) fn sgl_create_ambient_light(c: &mut Cpu) -> u32 {
    let (want_name, colour, relative) = (arg(c, 0) != 0, v3(c, 1).unwrap_or([0.0; 3]), arg(c, 2) != 0);
    with(|s| {
        s.complete(ALL);
        let k = s.append(Item::Ambient { colour, relative });
        if want_name { s.name(k) } else { -1 }
    }) as u32
}

/// sgl_set_ambient_light(name, colour, relative)
pub(super) fn sgl_set_ambient_light(c: &mut Cpu) -> u32 {
    let (name, colour, relative) = (arg(c, 0) as i32, v3(c, 1).unwrap_or([0.0; 3]), arg(c, 2) != 0);
    with(|s| {
        s.complete(ALL);
        match s.named(name).and_then(|k| s.items[k].as_mut()) {
            Some(it @ Item::Ambient { .. }) => {
                *it = Item::Ambient { colour, relative };
                0
            }
            _ => ERR_BAD_NAME,
        }
    }) as u32
}

fn point_light(c: &Cpu, first: usize) -> Item {
    Item::Point {
        colour: v3(c, first).unwrap_or([0.0; 3]).map(|v| v.clamp(0.0, 10.0)),
        dir: norm(v3(c, first + 1).unwrap_or([0.0, 0.0, 1.0])),
        pos: v3(c, first + 2).unwrap_or([0.0; 3]),
        concentration: arg(c, (first + 3) as u32) as i32,
    }
}

/// sgl_create_point_light(generate_name, colour, direction, position, concentration, shadows,
/// smooth)
pub(super) fn sgl_create_point_light(c: &mut Cpu) -> u32 {
    let want_name = arg(c, 0) != 0;
    let light = point_light(c, 1);
    with(|s| {
        s.complete(ALL);
        let k = s.append(light);
        if want_name { s.name(k) } else { -1 }
    }) as u32
}

/// sgl_set_point_light(name, colour, direction, position, concentration, shadows, smooth)
pub(super) fn sgl_set_point_light(c: &mut Cpu) -> u32 {
    let name = arg(c, 0) as i32;
    let light = point_light(c, 1);
    with(|s| {
        s.complete(ALL);
        match s.named(name).and_then(|k| s.items[k].as_mut()) {
            Some(it @ Item::Point { .. }) => {
                *it = light;
                0
            }
            _ => ERR_BAD_NAME,
        }
    }) as u32
}

/// sgl_switch_light(name, on, shadows, smooth)
pub(super) fn sgl_switch_light(c: &mut Cpu) -> u32 {
    let (light, on) = (arg(c, 0) as i32, arg(c, 1) != 0);
    with(|s| {
        s.complete(ALL);
        s.append(Item::Switch { light, on });
    });
    0
}

// ---- calls: cameras, viewports, quality -----------------------------------------------------------

/// sgl_create_camera(zoom, foreground, inv_background)
pub(super) fn sgl_create_camera(c: &mut Cpu) -> u32 {
    let cam = camera(f(c, 0), f(c, 1), f(c, 2));
    with(|s| {
        s.complete(ALL);
        let k = s.append(Item::Camera(cam));
        s.name(k)
    }) as u32
}

fn camera(zoom: f32, fg: f32, inv_bg: f32) -> Camera {
    let foreground = fg.clamp(1e-6, 1e10);
    Camera {
        zoom: zoom.clamp(0.4, 200.0),
        foreground,
        inv_background: inv_bg.clamp(0.0, 1.0 / foreground),
        background: [0.0; 3],
        fog: None,
    }
}

fn with_camera(name: i32, f: impl FnOnce(&mut Camera)) -> i32 {
    with(|s| {
        s.complete(ALL);
        match s.named(name).and_then(|k| s.items[k].as_mut()) {
            Some(Item::Camera(cam)) => {
                f(cam);
                0
            }
            _ => ERR_BAD_NAME,
        }
    })
}

/// sgl_set_fog(camera, colour, density)
pub(super) fn sgl_set_fog(c: &mut Cpu) -> u32 {
    let (name, colour, density) = (arg(c, 0) as i32, colour(c, 1), f(c, 2));
    with_camera(name, |cam| cam.fog = (density > 0.0).then_some((colour, density))) as u32
}

/// sgl_set_background_colour(camera, colour)
pub(super) fn sgl_set_background_colour(c: &mut Cpu) -> u32 {
    let (name, colour) = (arg(c, 0) as i32, colour(c, 1));
    with_camera(name, |cam| cam.background = colour) as u32
}

/// sgl_qual_fog(enable)
pub(super) fn sgl_qual_fog(c: &mut Cpu) -> u32 {
    let on = arg(c, 0) != 0;
    with(|s| {
        s.complete(ALL);
        s.append(Item::QualFog(on));
    });
    0
}

pub(super) fn sgl_new_translucent(_: &mut Cpu) -> u32 {
    with(|s| {
        s.append(Item::Translucent);
    });
    0
}

fn viewport_args(c: &Cpu, first: usize) -> Viewport {
    let (w, h) = sgl::screen().unwrap_or((640, 480));
    let i = |k: usize| arg(c, (first + k) as u32) as i32;
    let (mut l, mut t, mut r, mut b) = (i(0), i(1), i(2), i(3));
    if l > r {
        std::mem::swap(&mut l, &mut r);
    }
    if t > b {
        std::mem::swap(&mut t, &mut b);
    }
    Viewport {
        rect: [
            l.clamp(0, w as i32 - 1),
            t.clamp(0, h as i32 - 1),
            r.clamp(0, w as i32 - 1),
            b.clamp(0, h as i32 - 1),
        ],
        cam: [4, 5, 6, 7].map(|k| f(c, first + k)),
    }
}

/// sgl_create_viewport(device, left, top, right, bottom, cam left, top, right, bottom)
pub(super) fn sgl_create_viewport(c: &mut Cpu) -> u32 {
    let vp = viewport_args(c, 1);
    with(|s| {
        let k = s.new_item(Item::Translucent);
        let n = s.name(k);
        s.viewports.insert(n, vp);
        n
    }) as u32
}

/// sgl_set_viewport(viewport, left, top, right, bottom, cam left, top, right, bottom)
pub(super) fn sgl_set_viewport(c: &mut Cpu) -> u32 {
    let name = arg(c, 0) as i32;
    let vp = viewport_args(c, 1);
    with(|s| match s.viewports.get_mut(&name) {
        Some(v) => {
            *v = vp;
            0
        }
        None => ERR_BAD_NAME,
    }) as u32
}

pub(super) fn sgl_delete_viewport(c: &mut Cpu) -> u32 {
    let name = arg(c, 0) as i32;
    with(|s| {
        s.viewports.remove(&name);
        if let Some(k) = s.names.remove(&name) {
            s.name_of.remove(&k);
        }
    });
    0
}

/// sgl_subtract_viewport(viewport, removed): not done (POD's views do not overlap).
pub(super) fn sgl_subtract_viewport(_: &mut Cpu) -> u32 {
    0
}

/// sgl_get_device(name, &number, &x, &y, &mode, &double_buffer)
pub(super) fn sgl_get_device(c: &mut Cpu) -> u32 {
    let (w, h) = sgl::screen().unwrap_or((640, 480));
    let m = mem();
    let put = |k: u32, v: u32| {
        let p = arg(c, k);
        if p != 0 {
            m.wr32(p, v);
        }
    };
    put(1, 0);
    put(2, w);
    put(3, h);
    // sgl_device_16bit
    put(4, 1);
    put(5, 1);
    0
}

// ---- rendering ---------------------------------------------------------------------------------

/// A light in camera space.
#[derive(Clone, Copy)]
struct Light {
    name: Option<i32>,
    colour: V3,
    pos: V3,
    /// the spot's axis and concentration (<= 0: no spot)
    dir: V3,
    concentration: i32,
    on: bool,
}

#[derive(Clone)]
struct State {
    m: Mat,
    mat: Material,
    ambient: V3,
    lights: Vec<Light>,
    fog: bool,
}

/// A corner in camera space while it is clipped: colour 0..1, uv.
#[derive(Clone, Copy)]
struct Pt {
    x: V3,
    rgb: V3,
    uv: [f32; 2],
}

fn lerp(a: &Pt, b: &Pt, t: f32) -> Pt {
    let l = |p: f32, q: f32| p + (q - p) * t;
    Pt {
        x: [0, 1, 2].map(|i| l(a.x[i], b.x[i])),
        rgb: [0, 1, 2].map(|i| l(a.rgb[i], b.rgb[i])),
        uv: [l(a.uv[0], b.uv[0]), l(a.uv[1], b.uv[1])],
    }
}

/// The polygon's part where `n . x + d >= 0`.
fn clip(poly: Vec<Pt>, n: V3, d: f32) -> Vec<Pt> {
    let mut out = Vec::with_capacity(poly.len() + 2);
    for k in 0..poly.len() {
        let (a, b) = (&poly[k], &poly[(k + 1) % poly.len()]);
        let (da, db) = (dot(n, a.x) + d, dot(n, b.x) + d);
        if da >= 0.0 {
            out.push(*a);
        }
        if (da >= 0.0) != (db >= 0.0) {
            out.push(lerp(a, b, da / (da - db)));
        }
    }
    out
}

/// The view: projection and frustum.
struct View {
    sx: f32,
    sy: f32,
    ox: f32,
    oy: f32,
    near: f32,
    far: f32,
    /// the frustum's side planes (n, d)
    sides: [(V3, f32); 4],
    fog: Option<(V3, f32)>,
}

impl View {
    fn new(cam: &Camera, vp: &Viewport) -> View {
        let [cl, ct, cr, cb] = vp.cam;
        let sx = cam.zoom * 0.5 * (cr - cl).max(0.1);
        let sy = -cam.zoom * 0.5 * (cb - ct).max(0.1);
        let (ox, oy) = ((cl + cr) / 2.0, (ct + cb) / 2.0);
        let [l, t, r, b] = vp.rect.map(|v| v as f32);
        let (kl, kr) = ((l - ox) / sx, (r + 1.0 - ox) / sx);
        let (kt, kb) = ((t - oy) / sy, (b + 1.0 - oy) / sy);
        let near = cam.foreground;
        let far = if cam.inv_background > 0.0 {
            1.0 / cam.inv_background
        } else {
            near * 1e5
        };
        View {
            sx,
            sy,
            ox,
            oy,
            near,
            far,
            sides: [
                ([1.0, 0.0, -kl], 0.0),
                ([-1.0, 0.0, kr], 0.0),
                ([0.0, -1.0, kt], 0.0),
                ([0.0, 1.0, -kb], 0.0),
            ],
            fog: cam.fog,
        }
    }

    /// The polygon cut to the frustum, on the screen. Not at the far plane: the board's
    /// background plane is at infinity (`rnrender.c`), the far plane only rejects whole objects
    /// beyond it (`Scene::mesh`).
    fn project(&self, poly: Vec<Pt>, fogged: bool, opacity: Option<f32>) -> Vec<Corner> {
        let mut p = clip(poly, [0.0, 0.0, 1.0], -self.near);
        for &(n, d) in &self.sides {
            if p.len() < 3 {
                return Vec::new();
            }
            p = clip(p, n, d);
        }
        p.iter()
            .map(|q| {
                let z = q.x[2].max(self.near);
                let alpha = match (opacity, fogged.then_some(self.fog).flatten()) {
                    (Some(o), _) => o * 255.0,
                    (None, Some((_, density))) => 255.0 * fog_share(density, z, self.near),
                    (None, None) => 255.0,
                };
                Corner {
                    x: self.sx * q.x[0] / z + self.ox,
                    y: self.sy * q.x[1] / z + self.oy,
                    inv_z: 1.0 / z,
                    rgb: q.rgb.map(|v| (v * 255.0).clamp(0.0, 255.0)),
                    alpha,
                    uv: q.uv,
                }
            })
            .collect()
    }
}

/// The fog's share at depth `z`: exponential in powers of two, `-log2(1 - density)` doublings
/// per distance unit (its scale against the board's not known exactly).
fn fog_share(density: f32, z: f32, near: f32) -> f32 {
    let l = -(1.0 - density.clamp(0.0, 0.9999)).log2();
    1.0 - (-l * z / (FOG_UNIT * near)).exp2()
}

/// The fog's distance unit, in foregrounds.
const FOG_UNIT: f32 = 1000.0;

/// SGL's flat shading at `p` with the unit normal `n` facing the viewer: the colour, or with a
/// texture the part the texel multiplies.
fn shade(st: &State, p: V3, n: V3) -> V3 {
    let m = &st.mat;
    let (mut d, mut s) = ([0.0; 3], [0.0; 3]);
    let tiny = 1.0 / 1024.0;
    for l in st.lights.iter().filter(|l| l.on) {
        let to = norm(sub(l.pos, p));
        let mut col = l.colour;
        if l.concentration > 0 {
            let mut k = dot(mul(l.dir, -1.0), to);
            if k <= tiny {
                continue;
            }
            if l.concentration > 1 {
                let lg = (l.concentration as f32).log2();
                k = (1.0 - ((1.0 - k.min(1.0)) * lg).min(1.0)).powi(2);
            }
            col = mul(col, k);
        }
        let nl = dot(n, to);
        if nl >= tiny {
            d = add(d, mul(col, nl));
        }
        if m.shininess > 0 {
            let v = p;
            let lv = dot(v, v).sqrt().max(1e-20);
            let r = mul(sub(v, mul(n, 2.0 * dot(v, n))), 1.0 / lv);
            let mut sf = dot(r, to);
            if sf > tiny {
                let k = 2f32.powi(((m.shininess as f32).log2().floor() as i32 - 1).max(0));
                sf = (1.0 - ((1.0 - sf.min(1.0)) * k).min(1.0)).powi(2);
                s = add(s, mul(col, sf));
            }
        }
    }
    let terms = [
        times(m.ambient, st.ambient),
        times(d, m.diffuse),
        times(s, m.specular),
        m.glow,
    ];
    let textured = m.texture.is_some();
    let mut out = [0.0; 3];
    for (k, t) in terms.iter().enumerate() {
        if !textured || m.effect[k] {
            out = add(out, *t);
        }
    }
    min1(out)
}

/// SGL's smooth shading (`rnshade.c`, `CalcAverageCol` in `rnlights.c`) at `p` with the unit
/// normal `n` facing the viewer: the lights' summed colour (scaled to at most 1) times the
/// material's diffuse, plus glow, times an intensity of the ambient's and each light's share of
/// the summed brightness, the lights' by their angle (no spot cone, material ambient and
/// specular unused).
fn shade_smooth(st: &State, p: V3, n: V3) -> V3 {
    let m = &st.mat;
    let len = |c: V3| dot(c, c).sqrt();
    let on: Vec<&Light> = st.lights.iter().filter(|l| l.on).collect();
    let mut sum = st.ambient;
    let mut bright = len(st.ambient);
    for l in &on {
        sum = add(sum, l.colour);
        bright += len(l.colour);
    }
    let glow_mean = (m.glow[0] + m.glow[1] + m.glow[2]) / 3.0;
    if bright <= 0.0 {
        return min1(mul(m.glow, glow_mean.min(1.0)));
    }
    let top = sum[0].max(sum[1]).max(sum[2]);
    let scale = if top > 1.0 { top } else { 1.0 };
    let colour = mul(sum, 1.0 / scale);
    let mut i = len(st.ambient) / bright * scale + glow_mean;
    for l in &on {
        let k = dot(n, norm(sub(l.pos, p))).max(0.0);
        i += len(l.colour) / bright * scale * k;
    }
    mul(min1(add(m.glow, times(m.diffuse, colour))), i.clamp(0.0, 1.0))
}

/// (a, b) with `x = p0 + a (p1 - p0) + b (p2 - p0)` for a point of the plane of p0 p1 p2.
fn plane_coords(p: &[V3; 3], x: V3) -> (f32, f32) {
    let (e1, e2, d) = (sub(p[1], p[0]), sub(p[2], p[0]), sub(x, p[0]));
    let (a11, a12, a22) = (dot(e1, e1), dot(e1, e2), dot(e2, e2));
    let (b1, b2) = (dot(e1, d), dot(e2, d));
    let det = a11 * a22 - a12 * a12;
    if det.abs() < 1e-20 {
        return (0.0, 0.0);
    }
    ((b1 * a22 - b2 * a12) / det, (a11 * b2 - a12 * b1) / det)
}

fn interp2(v: &[[f32; 2]; 3], (a, b): (f32, f32)) -> [f32; 2] {
    [0, 1].map(|i| v[0][i] + a * (v[1][i] - v[0][i]) + b * (v[2][i] - v[0][i]))
}

fn interp3(v: &[V3; 3], (a, b): (f32, f32)) -> V3 {
    [0, 1, 2].map(|i| v[0][i] + a * (v[1][i] - v[0][i]) + b * (v[2][i] - v[0][i]))
}

struct Frame<'a> {
    view: &'a View,
    polys: Vec<(Option<i32>, bool, bool, Vec<Corner>)>,
}

impl Frame<'_> {
    /// A polygon in camera space shaded and textured by `st`, cut and on the screen.
    fn emit(&mut self, st: &State, poly: Vec<Pt>) {
        let m = &st.mat;
        let translucent =
            m.opacity < 1.0 || m.texture.is_some_and(sgl::texture_translucent);
        let corners = self.view.project(poly, st.fog, translucent.then_some(m.opacity));
        if corners.len() >= 3 {
            self.polys.push((m.texture, translucent, st.fog, corners));
        }
    }
}

impl Scene {
    /// Everything under `list` drawn with `st`.
    fn walk(&self, list: usize, st: &mut State, fr: &mut Frame) {
        let Some(Item::List { nodes, .. }) = self.item(list) else {
            return;
        };
        for &k in nodes {
            match self.item(k) {
                Some(Item::List {
                    process: true,
                    preserve,
                    ..
                }) => {
                    if *preserve {
                        let mut inner = st.clone();
                        self.walk(k, &mut inner, fr);
                    } else {
                        self.walk(k, st, fr);
                    }
                }
                Some(Item::Transform(t)) => st.m = st.m.mul(t),
                Some(Item::Material(d)) => d.apply(&mut st.mat),
                Some(Item::Ambient { colour, relative }) => {
                    st.ambient = if *relative {
                        times(st.ambient, *colour)
                    } else {
                        *colour
                    };
                }
                Some(Item::Point {
                    colour,
                    dir,
                    pos,
                    concentration,
                }) => {
                    if st.lights.len() < 8 {
                        st.lights.push(Light {
                            name: self.name_of.get(&k).copied(),
                            colour: *colour,
                            pos: st.m.point(*pos),
                            dir: norm(st.m.dir(*dir)),
                            concentration: *concentration,
                            on: true,
                        });
                    }
                }
                Some(Item::Switch { light, on }) => {
                    for l in st.lights.iter_mut().filter(|l| l.name == Some(*light)) {
                        l.on = *on;
                    }
                }
                Some(Item::QualFog(on)) => st.fog = *on && fr.view.fog.is_some(),
                Some(Item::Convex {
                    planes,
                    volume: false,
                }) => self.convex(planes, st, fr),
                Some(Item::Mesh { verts, faces }) => self.mesh(verts, faces, st, fr),
                _ => {}
            }
        }
    }

    fn convex(&self, planes: &[Plane], st: &State, fr: &mut Frame) {
        let cam: Vec<(V3, V3)> = planes
            .iter()
            .map(|p| (st.m.point(p.p), norm(st.m.normal(p.n))))
            .collect();
        let big = fr.view.far * 4.0;
        for (i, pl) in planes.iter().enumerate() {
            if pl.invisible {
                continue;
            }
            let (p, n) = cam[i];
            let d = dot(n, p);
            // the plane's point nearest the eye, two directions along it
            let centre = mul(n, d);
            let t1 = norm(if n[0].abs() < 0.9 {
                cross(n, [1.0, 0.0, 0.0])
            } else {
                cross(n, [0.0, 1.0, 0.0])
            });
            let t2 = cross(n, t1);
            // facing the viewer: the normal turned towards the eye for reverse planes
            let facing = if d > 0.0 { mul(n, -1.0) } else { n };
            let pts = pl.pts.map(|q| q.map(|v| st.m.point(v)));
            let normals = pl.normals.map(|q| {
                q.map(|v| {
                    let v = norm(st.m.normal(v));
                    if d > 0.0 { mul(v, -1.0) } else { v }
                })
            });
            let flat = (normals.is_none()).then(|| shade(st, p, facing));
            let corner = |x: V3| {
                let ab = pts.as_ref().map(|q| plane_coords(q, x));
                let rgb = match (flat, &normals, ab) {
                    (Some(c), ..) => c,
                    (None, Some(ns), Some(ab)) if st.mat.opacity >= 1.0 => {
                        shade_smooth(st, x, norm(interp3(ns, ab)))
                    }
                    (None, Some(ns), Some(ab)) => shade(st, x, norm(interp3(ns, ab))),
                    _ => shade(st, x, facing),
                };
                let uv = match (&pl.uvs, ab) {
                    (Some(uvs), Some(ab)) => interp2(uvs, ab),
                    _ => [0.0; 2],
                };
                Pt { x, rgb, uv }
            };
            let quad = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)]
                .map(|(a, b)| add(centre, add(mul(t1, a * big), mul(t2, b * big))));
            let mut poly: Vec<Pt> = quad.iter().map(|&x| Pt { x, rgb: [0.0; 3], uv: [0.0; 2] }).collect();
            for (j, &(pj, nj)) in cam.iter().enumerate() {
                if j != i {
                    // inside: n . x <= n . p
                    poly = clip(poly, mul(nj, -1.0), dot(nj, pj));
                    if poly.len() < 3 {
                        break;
                    }
                }
            }
            if poly.len() < 3 {
                continue;
            }
            // cut to the frustum's near and far first (the shading is per corner)
            let poly: Vec<Pt> = clip(clip(poly, [0.0, 0.0, 1.0], -fr.view.near), [0.0, 0.0, -1.0], fr.view.far)
                .into_iter()
                .map(|q| corner(q.x))
                .collect();
            let mut st2 = st.clone();
            if pl.uvs.is_none() {
                st2.mat.texture = None;
            }
            fr.emit(&st2, poly);
        }
    }

    fn mesh(&self, verts: &[Vertex], faces: &[Vec<usize>], st: &State, fr: &mut Frame) {
        let cam: Vec<(V3, Option<V3>)> = verts
            .iter()
            .map(|v| (st.m.point(v.p), v.n.map(|n| norm(st.m.normal(n)))))
            .collect();
        // a mesh wholly beyond the far plane is not drawn (`rnreject.c`, the box test), one
        // that reaches nearer is drawn whole: POD's sky and panorama lie far beyond it
        if cam.iter().all(|(x, _)| x[2] > fr.view.far) {
            return;
        }
        for face in faces {
            let p3 = [cam[face[0]].0, cam[face[1]].0, cam[face[2]].0];
            let n = norm(cross(sub(p3[1], p3[0]), sub(p3[2], p3[0])));
            let d = dot(n, p3[0]);
            let toward = |v: V3| if d > 0.0 { mul(v, -1.0) } else { v };
            let smooth = face[..3].iter().all(|&i| cam[i].1.is_some());
            let uvs: Option<[[f32; 2]; 3]> = (face[..3].iter().all(|&i| verts[i].uv.is_some()))
                .then(|| [0, 1, 2].map(|k| verts[face[k]].uv.unwrap_or([0.0; 2])));
            let flat = (!smooth).then(|| shade(st, p3[0], toward(n)));
            let poly: Vec<Pt> = face
                .iter()
                .enumerate()
                .map(|(k, &i)| {
                    let x = cam[i].0;
                    let rgb = flat.unwrap_or_else(|| {
                        let vn = toward(cam[i].1.unwrap_or(n));
                        if st.mat.opacity >= 1.0 {
                            shade_smooth(st, x, vn)
                        } else {
                            shade(st, x, vn)
                        }
                    });
                    let uv = match &uvs {
                        Some(u) if k < 3 => u[k],
                        Some(u) => interp2(u, plane_coords(&p3, x)),
                        None => [0.0; 2],
                    };
                    Pt { x, rgb, uv }
                })
                .collect();
            if uvs.is_none() && st.mat.texture.is_some() {
                let mut st2 = st.clone();
                st2.mat.texture = None;
                fr.emit(&st2, poly);
            } else {
                fr.emit(st, poly);
            }
        }
    }

    /// The camera's place: the transforms before it in its list and in every list above, also
    /// those in processed lists before it that do not keep their state.
    fn camera_place(&self, cam: usize) -> (Mat, usize) {
        let mut chain = Vec::new();
        let mut child = cam;
        while let Some(&l) = self.parent.get(&child) {
            chain.push((l, child));
            child = l;
        }
        let root = child;
        let mut m = Mat::ID;
        for &(l, ch) in chain.iter().rev() {
            if let Some(Item::List { nodes, .. }) = self.item(l) {
                for &n in nodes.iter().take_while(|&&n| n != ch) {
                    m = self.leak(n, m);
                }
            }
        }
        (m, root)
    }

    fn leak(&self, n: usize, m: Mat) -> Mat {
        match self.item(n) {
            Some(Item::Transform(t)) => m.mul(t),
            Some(Item::List {
                nodes,
                preserve: false,
                process: true,
            }) => nodes.iter().fold(m, |m, &k| self.leak(k, m)),
            _ => m,
        }
    }
}

/// sgl_render(viewport or device, camera or list, swap_buffers)
pub(super) fn sgl_render(c: &mut Cpu) -> u32 {
    let (target, what, swap) = (arg(c, 0) as i32, arg(c, 1) as i32, arg(c, 2) != 0);
    let Some((w, h)) = sgl::screen() else {
        return 0;
    };
    // address mode: the game's frame runs first (it changes the lists), and says where the
    // picture goes; once a frame, at its first render
    let first = NEW_FRAME.swap(false, Ordering::Relaxed);
    let out = if first {
        let a = sgl::next_address(c);
        ADDR.store(
            a.map_or(0, |a| a.0 as u64 | (a.1 as u64) << 32 | (a.2 as u64) << 48),
            Ordering::Relaxed,
        );
        a
    } else {
        let a = ADDR.load(Ordering::Relaxed);
        (a != 0).then(|| (a as u32, (a >> 32) as u32 & 0xffff, (a >> 48) as u32))
    };
    if swap {
        NEW_FRAME.store(true, Ordering::Relaxed);
    }
    let out = match (swap, out) {
        (false, _) => sgl::Out::Keep,
        (true, Some((p, stride, bits @ (15 | 16)))) => sgl::Out::Memory(p, stride, bits),
        (true, Some((_, _, bits))) => {
            static ONCE: std::sync::Once = std::sync::Once::new();
            ONCE.call_once(|| log!("warn: sgl: address mode at {bits} bits per pixel not drawn"));
            sgl::Out::Keep
        }
        (true, None) => sgl::Out::Show,
    };
    {
        let mut r = RENDERS.lock().unwrap_or_else(|e| e.into_inner());
        if first {
            r.clear();
        }
        r.push((target, what));
    }
    let tween = tween_now();
    let (polys, rect, background) = with(|s| {
        s.complete(ALL);
        match tween {
            // a race's logic frame: its transforms noted, its picture a frame late as every
            // picture between (`picture`)
            Some((frame, t)) => {
                s.note(frame);
                s.tweened(t, |s| s.polys(target, what, w, h))
            }
            None => {
                *NOTED.lock().unwrap_or_else(|e| e.into_inner()) = None;
                s.polys(target, what, w, h)
            }
        }
    });
    for (texture, translucent, fog, corners) in &polys {
        sgl::add_polygon(*texture, *translucent, *fog, true, corners);
    }
    sgl::show(c, rect.map(|v| v as u32), background, out);
    0
}

/// A render's polygons: texture, translucent, fog colour, corners.
type Polys = Vec<(Option<i32>, bool, Option<V3>, Vec<Corner>)>;

impl Scene {
    /// What a render of `what` (a camera or a list) into `target` (a viewport or the
    /// device, `w` x `h`) draws: the polygons, the viewport's rectangle, the background.
    fn polys(&self, target: i32, what: i32, w: u32, h: u32) -> (Polys, [i32; 4], V3) {
        let vp = self.viewports.get(&target).copied().unwrap_or_else(|| {
            let (w, h) = (w as f32, h as f32);
            let (xc, yc) = ((w - 2.0) / 2.0, h / 2.0);
            Viewport {
                rect: [0, 0, w as i32 - 1, h as i32 - 1],
                cam: [xc - yc, 0.0, xc + yc, h - 1.0],
            }
        });
        let (cam, view_m, root) = match self.named(what).map(|k| (k, self.item(k))) {
            Some((k, Some(Item::Camera(cam)))) => {
                let (place, root) = self.camera_place(k);
                (*cam, place.view_of(), root)
            }
            Some((k, Some(Item::List { .. }))) => {
                let mut cam = camera(4.0, 1.0, 0.0);
                cam.background = [0.5; 3];
                (cam, Mat::ID, k)
            }
            _ => {
                let mut cam = camera(4.0, 1.0, 0.0);
                cam.background = [0.5; 3];
                (cam, Mat::ID, self.default_list)
            }
        };
        let view = View::new(&cam, &vp);
        let mut st = State {
            m: view_m,
            mat: Material::START,
            ambient: [0.1; 3],
            lights: Vec::new(),
            fog: cam.fog.is_some(),
        };
        let mut fr = Frame {
            view: &view,
            polys: Vec::new(),
        };
        self.walk(root, &mut st, &mut fr);
        let fog = view.fog.map(|f| f.0);
        let polys = fr
            .polys
            .into_iter()
            .map(|(t, tr, fogged, corners)| (t, tr, fogged.then_some(fog).flatten(), corners))
            .collect();
        (polys, vp.rect, cam.background)
    }
}

/// The next render starts a frame (address mode asks the game for its memory then; its
/// renders are noted anew, `RENDERS`).
static NEW_FRAME: AtomicBool = AtomicBool::new(true);
/// The frame's memory (address, stride << 32), 0: none.
static ADDR: AtomicU64 = AtomicU64::new(0);
