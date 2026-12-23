//! What is asked of the track's meshes (game::misc): the faces of a mesh (func_800035BC), a node's meshes and a
//! tree of nodes against a ball (func_80003BF8, func_80003E4C, func_80004670) and against a ray (func_800049FC,
//! func_80004DFC, func_80004FB0, func_80005134, func_80005240); and who asks: the way to a place without going
//! through walls (func_80033010, func_80033140), a pod's height (func_800670CC), its place between walls
//! (func_800678A8), its shadows (func_80044668, func_80045144), the ground on the way ahead (func_800703A0), the
//! track's pieces by the spline (func_8007F098). Recompiled C vs Rust with the callees as C; what a ray meets is
//! worked out again here, triangle by triangle in the world, in f64.

// Tests are named after the functions (func_800035BC), capitals included.
#![allow(non_snake_case)]

use difftest::rom::baserom;
use difftest::{compare, Rng, State};
use game::imports;
use game::misc;
use game::recomp::{reg::*, RecompFn};
use proptest::prelude::*;

fn run(name: &str, port: RecompFn, s: &State) -> Result<State, TestCaseError> {
    compare(name, port, s).map_err(|d| TestCaseError::fail(d.to_string()))
}

fn word(s: &State, a: u32) -> u32 {
    s.rdram.as_words()[((a - 0x8000_0000) / 4) as usize]
}

fn half(s: &State, a: u32) -> u16 {
    let w = word(s, a & !3);
    (if a & 2 == 0 { w >> 16 } else { w }) as u16
}

fn sext(v: u32) -> u64 {
    v as i32 as i64 as u64
}

fn bits(x: f32) -> u64 {
    sext(x.to_bits())
}

const SP_AT: u32 = 0x803F_0000;

fn state(seed: u64) -> State {
    let mut s = State::new();
    s.randomise_registers(seed);
    s.ctx.gpr[SP] = sext(SP_AT);
    load_data(&mut s);
    s.randomise_memory(seed ^ 0xE8B0, 0x800A_E8B0, 0x3E0);
    s.randomise_memory(seed ^ 0x57AC, SP_AT - 0x800, 0x820);
    s
}

/// The game's data segment (`0x80098000..0x800AE8B0`) as the ROM image has
/// it: the callees read constants and tables from there.
fn load_data(s: &mut State) {
    let rom = baserom();
    let mut m = s.rdram.mem();
    for va in (0x8009_8000u32..0x800A_E8B0).step_by(4) {
        let o = (va - 0x8000_0400 + 0x1000) as usize;
        m.write_u32(va, u32::from_be_bytes(rom[o..o + 4].try_into().unwrap()));
    }
}

fn wr(s: &mut State, a: u32, v: u32) {
    s.rdram.mem().write_u32(a, v);
}

fn wh(s: &mut State, a: u32, v: u16) {
    s.rdram.mem().write_u16(a, v);
}

fn wf(s: &mut State, a: u32, v: f32) {
    wr(s, a, v.to_bits());
}

fn rf(s: &State, a: u32) -> f32 {
    f32::from_bits(word(s, a))
}

fn row(s: &State, a: u32) -> [f32; 3] {
    [rf(s, a), rf(s, a + 4), rf(s, a + 8)]
}

fn put3(s: &mut State, a: u32, v: [f32; 3]) {
    for (k, x) in (0..).zip(v) {
        wf(s, a + 4 * k, x);
    }
}

fn args(s: &mut State, v: &[u64]) {
    for (r, x) in [A0, A1, A2, A3].into_iter().zip(v) {
        s.ctx.gpr[r] = *x;
    }
}

/// A C function on `s`, with its registers as they were afterwards (`v0`, `f0` returned).
fn done(s: &mut State, v: &[u64], f: RecompFn) -> (u64, f32) {
    let was = s.ctx.clone();
    args(s, v);
    s.ctx.gpr[SP] = sext(SP_AT - 0x400);
    s.run(f);
    let told = (s.ctx.gpr[V0], s.ctx.fpr[0].fl());
    s.ctx = was;
    told
}

/// All but the stack below `sp` alike, `but` the words there.
fn same_but_stack(a: &State, b: &State, but: &[u32]) -> Result<(), TestCaseError> {
    let (x, y) = (a.rdram.as_words(), b.rdram.as_words());
    for i in 0..x.len() {
        let at = 0x8000_0000 + 4 * i as u32;
        if x[i] != y[i] && !(SP_AT - 0x1000..SP_AT + 0x40).contains(&at) && !but.contains(&at) {
            return Err(TestCaseError::fail(format!("word {at:#010X}: {:#010X}, {:#010X}", x[i], y[i])));
        }
    }
    Ok(())
}

// ---- the world: a tree of nodes with meshes ----

type V3 = [f64; 3];

fn add(a: V3, b: V3) -> V3 {
    [0, 1, 2].map(|k| a[k] + b[k])
}
fn sub(a: V3, b: V3) -> V3 {
    [0, 1, 2].map(|k| a[k] - b[k])
}
fn by(a: V3, x: f64) -> V3 {
    a.map(|y| x * y)
}
fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: V3, b: V3) -> V3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
fn long(a: V3) -> f64 {
    dot(a, a).sqrt()
}
fn unit(a: V3) -> V3 {
    by(a, 1.0 / long(a))
}
fn wide(a: [f32; 3]) -> V3 {
    a.map(f64::from)
}
fn narrow(a: V3) -> [f32; 3] {
    a.map(|x| x as f32)
}

/// Three rows and a place.
type M34 = [V3; 4];
const ONE: M34 = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [0.0; 3]];

fn turned(m: &M34, v: V3) -> V3 {
    add(add(by(m[0], v[0]), by(m[1], v[1])), by(m[2], v[2]))
}
fn moved(m: &M34, v: V3) -> V3 {
    add(turned(m, v), m[3])
}
fn inside(m: &M34, of: &M34) -> M34 {
    [turned(of, m[0]), turned(of, m[1]), turned(of, m[2]), moved(of, m[3])]
}

const MESHES: u32 = 0x8030_0000;
const LENGTHS: u32 = 0x8030_2000;
const MATERIALS: u32 = 0x8030_3000;
const SURFACES: u32 = 0x8030_3100;
const POINTS: u32 = 0x8031_0000;
const NUMBERS: u32 = 0x8031_8000;
const NODES: u32 = 0x8032_0000;

fn mesh_at(i: usize) -> u32 {
    MESHES + 0x40 * i as u32
}
fn node_at(k: usize) -> u32 {
    NODES + 0x200 * k as u32
}

/// A range's number.
fn pick(r: &mut Rng, n: u32) -> u32 {
    (r.next_u64() >> 33) as u32 % n
}
fn between(r: &mut Rng, a: f64, b: f64) -> f64 {
    a + (b - a) * (r.next_u32() as f64 / 4294967296.0)
}
fn chance(r: &mut Rng, percent: u32) -> bool {
    pick(r, 100) < percent
}
fn way(r: &mut Rng) -> V3 {
    loop {
        let v = [0; 3].map(|_| between(r, -1.0, 1.0));
        if (0.1..1.0).contains(&long(v)) {
            return unit(v);
        }
    }
}

#[derive(Clone, Debug)]
struct Mesh {
    kind: u16,
    faces: i16,
    lengths: Vec<u32>,
    numbered: bool,
    /// None: no points.
    points: Option<Vec<[i16; 3]>>,
    /// The material's kind: none, 0 both sides, 1 the front, 2 the back, 3 neither.
    sides: Option<u32>,
    /// The place noted; what it is made of.
    noted: u16,
    made: Option<u32>,
}

impl Mesh {
    /// The faces' points, and whether each is half of a quad.
    fn triangles(&self) -> Vec<[V3; 3]> {
        let Some(p) = &self.points else { return vec![] };
        let at = |i: usize| p[i].map(f64::from);
        let n = self.faces.max(0) as usize;
        match self.kind {
            3 => (0..n).map(|k| [0, 1, 2].map(|j| at(3 * k + j))).collect(),
            4 => (0..n).flat_map(|k| [[0, 1, 3], [1, 2, 3]].map(|f| f.map(|j| at(4 * k + j)))).collect(),
            5 | 7 => {
                let (mut out, mut first) = (vec![], 0);
                for &l in &self.lengths[..n] {
                    let l = l as i32;
                    for k in 0..(l - 2).max(0) as usize {
                        let f = if k % 2 == 0 { [0, 1, 2] } else { [0, 2, 1] };
                        out.push(f.map(|j| at(first + k + j)));
                    }
                    first += (l - 2).max(0) as usize + 2;
                }
                out
            }
            _ => vec![],
        }
    }
    fn bounds(&self) -> [V3; 2] {
        let mut b: [V3; 2] = [[1.0e4; 3], [-1.0e4; 3]];
        for p in self.points.iter().flatten() {
            for k in 0..3 {
                (b[0][k], b[1][k]) = (b[0][k].min(f64::from(p[k])), b[1][k].max(f64::from(p[k])));
            }
        }
        b
    }
}

#[derive(Clone, Debug)]
struct Node {
    kind: u32,
    m: M34,
    /// The halfword's bit 3: the matrix only moves.
    only_moves: bool,
    word: u32,
    meshes: Vec<usize>,
    children: Vec<Option<usize>>,
    /// The box isn't the meshes', but anything.
    any_box: bool,
}

#[derive(Clone, Debug)]
struct World {
    seed: u64,
    meshes: Vec<Mesh>,
    nodes: Vec<Node>,
    all: u32,
    any: u32,
}

fn a_mesh(r: &mut Rng) -> Mesh {
    let kind = [3, 3, 4, 4, 5, 5, 7, 7, 6, 0][pick(r, 10) as usize];
    let faces = if chance(r, 8) { 0 - pick(r, 2) as i16 } else { 1 + pick(r, 4) as i16 };
    let lengths: Vec<u32> = (0..faces.max(1)).map(|_| if chance(r, 10) { pick(r, 3) } else { 3 + pick(r, 4) }).collect();
    let many = match kind {
        3 => 3 * faces.max(1) as usize,
        4 => 4 * faces.max(1) as usize,
        _ => lengths.iter().map(|l| (*l).max(2) as usize).sum(),
    };
    let middle = [0; 3].map(|_| between(r, -120.0, 120.0) as i16);
    let size = 10 + pick(r, 90);
    let mut points: Vec<[i16; 3]> = vec![];
    while points.len() < many {
        let p = middle.map(|x| x + pick(r, 2 * size) as i16 - size as i16);
        // No three following ones on a line, nor of the last four.
        let n = points.len();
        let line = |a: usize, b: usize| {
            let at = |i: usize| points[i].map(f64::from);
            long(cross(sub(at(b), at(a)), sub(p.map(f64::from), at(b)))) == 0.0
        };
        if n >= 1 && points[n - 1] == p || n >= 2 && line(n - 2, n - 1) || n >= 3 && (line(n - 3, n - 1) || line(n - 3, n - 2)) {
            continue;
        }
        points.push(p);
    }
    Mesh {
        kind,
        faces,
        lengths,
        numbered: chance(r, 50),
        points: (!chance(r, 5)).then_some(points),
        sides: (!chance(r, 20)).then(|| [0, 0, 1, 1, 2, 2, 3][pick(r, 7) as usize]),
        noted: if chance(r, 50) { 0 } else { pick(r, 60) as u16 },
        made: (!chance(r, 30)).then(|| pick(r, 4)),
    }
}

/// A turn about any axis, `size` times as large.
fn a_matrix(r: &mut Rng, size: f64) -> M34 {
    let x = way(r);
    let y = unit(cross(way(r), x));
    let z = cross(x, y);
    [by(x, size), by(y, size), by(z, size), [0; 3].map(|_| between(r, -80.0, 80.0))]
}

/// `rigid`: no matrix makes anything larger.
fn a_world(seed: u64, rigid: bool) -> World {
    let r = &mut Rng::new(seed ^ 0x3012_4DE5);
    let meshes: Vec<Mesh> = (0..1 + pick(r, 8)).map(|_| a_mesh(r)).collect();
    let many = 1 + pick(r, 9) as usize;
    let nodes = (0..many)
        .map(|k| {
            let inner = 2 * k + 1 < many;
            let kind = if inner && !chance(r, 10) { [0x5064, 0xD064, 0xD065, 0xD065, 0xD064][pick(r, 5) as usize] } else { [0x3064, 0x3064, 0x3064, 0x3064, 0x3064, 0x3064, 0x3064, 0x1234, 0x8001][pick(r, 9) as usize] };
            let only_moves = chance(r, 25);
            let size = if rigid || chance(r, 50) { 1.0 } else { between(r, 0.5, 2.0) };
            let turn = a_matrix(r, size);
            let m = if only_moves { [ONE[0], ONE[1], ONE[2], turn[3]] } else { turn };
            let children = if kind & 0x4000 != 0 {
                (0..[0, 1, 2, 2, 2, 3, 3, 3, 3, 3][pick(r, 10) as usize]).map(|j| (j < 2 && 2 * k + 1 + j < many).then_some(2 * k + 1 + j)).collect()
            } else {
                vec![]
            };
            Node { kind, m, only_moves, word: r.next_u32() & !7 | if chance(r, 85) { 7 } else { pick(r, 8) }, meshes: (0..pick(r, 4)).map(|_| pick(r, meshes.len() as u32) as usize).collect(), children, any_box: chance(r, 8) }
        })
        .collect();
    World { seed, meshes, nodes, all: [0, 1, 1, 3][pick(r, 4) as usize], any: [4, 7, 6, 0xFFFF_FFFF, 0][if chance(r, 3) { 4 } else { pick(r, 4) as usize }] }
}

/// A triangle in the world, its mesh; which sides of it count (the front, the back).
#[derive(Clone, Debug)]
struct Face {
    p: [V3; 3],
    mesh: usize,
    sides: [bool; 2],
    /// A turn into the space it is asked about in, for lengths there.
    m: M34,
}

impl World {
    fn put(&self, s: &mut State) {
        let r = &mut Rng::new(self.seed ^ 0x77);
        s.randomise_memory(self.seed ^ 0x1001, MESHES, 0x4000);
        s.randomise_memory(self.seed ^ 0x1002, POINTS, 0xA000);
        s.randomise_memory(self.seed ^ 0x1003, NODES, 0x2000);
        for k in 0..4 {
            // (The kind is by the bits 3 and 6: 0, 8 the front, 0x40 the back, both none.)
            let bits = [0, 8, 0x40, 0x48][k as usize];
            wr(s, MATERIALS + 0x10 * k, r.next_u32() & !0x48 | bits);
        }
        for (i, h) in self.meshes.iter().enumerate() {
            let (a, at, ids, lengths) = (mesh_at(i), POINTS + 0x400 * i as u32, NUMBERS + 0x200 * i as u32, LENGTHS + 0x20 * i as u32);
            wr(s, a, h.sides.map_or(0, |k| MATERIALS + 0x10 * k));
            wr(s, a + 4, h.made.map_or(0, |k| SURFACES + 0x40 * k));
            for (j, side) in (0..).zip(h.bounds()) {
                put3(s, a + 8 + 0xC * j, narrow(side));
            }
            wh(s, a + 0x20, h.faces as u16);
            wh(s, a + 0x22, h.kind);
            wr(s, a + 0x24, lengths);
            wr(s, a + 0x28, if h.numbered { ids } else { 0 });
            wr(s, a + 0x2C, if h.points.is_some() { at } else { 0 });
            wh(s, a + 0x3C, h.noted);
            for (j, l) in (0..).zip(&h.lengths) {
                wr(s, lengths + 4 * j, *l);
            }
            // By numbers the points are anywhere in the list.
            let mut free: Vec<u16> = (0..160).collect();
            for (j, p) in (0..).zip(h.points.iter().flatten()) {
                let k = if h.numbered { free.swap_remove(pick(r, free.len() as u32) as usize) } else { j };
                wh(s, ids + 2 * u32::from(j), k);
                for (c, x) in (0..).zip(p) {
                    wh(s, at + 6 * u32::from(k) + 2 * c, *x as u16);
                }
            }
        }
        for (k, n) in self.nodes.iter().enumerate() {
            let a = node_at(k);
            let list: Vec<u32> = if n.kind & 0x4000 != 0 { n.children.iter().map(|c| c.map_or(0, node_at)).collect() } else { n.meshes.iter().map(|i| mesh_at(*i)).collect() };
            wr(s, a, n.kind);
            wr(s, a + 8, n.word);
            let h = half(s, a + 0xC) & !0x18;
            wh(s, a + 0xC, if n.only_moves { h | 8 } else { h });
            wr(s, a + 0x14, list.len() as u32);
            wr(s, a + 0x18, a + 0x100);
            for (j, x) in (0..).zip(list) {
                wr(s, a + 0x100 + 4 * j, x);
            }
            if n.kind & 0x4000 != 0 {
                for j in 0..4 {
                    put3(s, a + 0x1C + 0xC * j, narrow(n.m[j as usize]));
                }
            } else {
                for (j, side) in (0..).zip(self.node_box(k)) {
                    put3(s, a + 0x1C + 0xC * j, narrow(side));
                }
            }
        }
        // Which sides the query before asked for.
        for a in [0x8009_A274, 0x8009_A278] {
            wr(s, a, pick(r, 2));
        }
        wr(s, 0x8009_A28C, self.all);
        wr(s, 0x8009_A290, self.any);
    }

    fn node_box(&self, k: usize) -> [V3; 2] {
        let n = &self.nodes[k];
        if n.any_box {
            return [n.m[3].map(|x| x - 200.0), n.m[3].map(|x| x + 200.0)];
        }
        let mut b: [V3; 2] = [[1.0e4; 3], [-1.0e4; 3]];
        for i in &n.meshes {
            let c = self.meshes[*i].bounds();
            for j in 0..3 {
                (b[0][j], b[1][j]) = (b[0][j].min(c[0][j]), b[1][j].max(c[1][j]));
            }
        }
        b
    }

    /// The faces of the tree that are asked, `all` sides or by the meshes' materials; whether that is all there is
    /// to it.
    fn faces(&self, all: bool) -> (Vec<Face>, bool) {
        let (mut out, mut plain) = (vec![], true);
        self.below(0, &ONE, all, &mut out, &mut plain);
        (out, plain)
    }

    fn below(&self, k: usize, m: &M34, all: bool, out: &mut Vec<Face>, plain: &mut bool) {
        let n = &self.nodes[k];
        if n.kind == 0x3064 {
            *plain &= !n.any_box;
            for i in &n.meshes {
                out.extend(self.faces_of(*i, m, all));
            }
        } else if n.kind & 0x4000 != 0 {
            let m = if n.kind & 0x8000 != 0 { inside(&n.m, m) } else { *m };
            for c in n.children.iter().flatten() {
                let w = self.nodes[*c].word;
                if w & self.all == self.all && w & self.any != 0 {
                    self.below(*c, &m, all, out, plain);
                }
            }
        }
    }

    fn faces_of(&self, i: usize, m: &M34, all: bool) -> Vec<Face> {
        let kind = self.meshes[i].sides;
        let sides = if all { [true; 2] } else { [!matches!(kind, Some(2 | 3)), !matches!(kind, Some(1 | 3))] };
        self.meshes[i].triangles().into_iter().map(|t| Face { p: t.map(|v| moved(m, v)), mesh: i, sides, m: *m }).collect()
    }
}

/// What a ray meets.
#[derive(Clone, Debug)]
struct Met {
    far: f64,
    at: V3,
    n: V3,
    mesh: usize,
    /// How much larger its space makes it (the direction is as long).
    size: f64,
}

#[derive(Clone, Copy, Debug)]
struct Ray {
    from: V3,
    way: V3,
    long: f64,
}

/// The nearest face of `faces` on the ray, if any; None if it is too near to tell.
fn nearest(faces: &[Face], ray: &Ray) -> Option<Option<Met>> {
    let mut best: Option<Met> = None;
    let mut unsure = f64::MAX;
    for f in faces {
        let [a, b, c] = f.p;
        let n = cross(sub(b, a), sub(c, a));
        let size = long(n);
        let along = dot(n, ray.way) / size;
        let far = dot(n, sub(a, ray.from)) / size / along;
        let at = add(ray.from, by(ray.way, far));
        // How far in from each side.
        let within = [(a, b), (b, c), (c, a)].map(|(p, q)| dot(cross(sub(q, p), sub(at, p)), n) / size / long(sub(q, p)));
        let least = within.into_iter().fold(f64::MAX, f64::min);
        let counts = f.sides[usize::from(along > 0.0)];
        if along.abs() < 0.02 {
            // Seen from the side: might be anywhere on it.
            let near = f.p.map(|p| dot(sub(p, ray.from), ray.way)).into_iter().fold(f64::MAX, f64::min);
            let off = f.p.map(|p| long(cross(sub(p, ray.from), ray.way))).into_iter().fold(f64::MAX, f64::min);
            let wide = [(a, b), (b, c), (c, a)].map(|(p, q)| long(sub(p, q))).into_iter().fold(0.0, f64::max);
            if off < wide + 1.0 {
                unsure = unsure.min(near.max(0.0));
            }
            continue;
        }
        if !counts || least < -0.05 || far < -0.05 || far > ray.long + 0.1 {
            continue;
        }
        if least < 0.05 || far < 0.05 || far > ray.long - 0.1 {
            unsure = unsure.min(far.max(0.0));
            continue;
        }
        if let Some(b) = best.as_ref().filter(|b| (b.far - far).abs() < 0.05 && b.mesh != f.mesh) {
            unsure = unsure.min(b.far.min(far));
        }
        if best.as_ref().map_or(true, |b| far < b.far) {
            best = Some(Met { far, at, n: by(n, if along > 0.0 { -1.0 / size } else { 1.0 / size }), mesh: f.mesh, size: long(f.m[0]) });
        }
    }
    if unsure < best.as_ref().map_or(f64::MAX, |b| b.far + 0.1) {
        return None;
    }
    Some(best)
}

fn close(a: V3, b: V3, e: f64) -> bool {
    long(sub(a, b)) < e
}

/// A ray to a place on one of the faces, or past them all.
fn a_ray(r: &mut Rng, faces: &[Face]) -> Ray {
    let to = if faces.is_empty() || chance(r, 10) {
        [0; 3].map(|_| between(r, -200.0, 200.0))
    } else {
        let f = &faces[pick(r, faces.len() as u32) as usize];
        let (a, b) = (between(r, 0.05, 0.9), between(r, 0.05, 0.9));
        let (a, b) = if a + b > 0.95 { (a / 2.0, b / 2.0) } else { (a, b) };
        add(add(by(f.p[0], a), by(f.p[1], b)), by(f.p[2], 1.0 - a - b))
    };
    let (mut to_there, far) = (way(r), if chance(r, 20) { between(r, 1.0, 30.0) } else { between(r, 30.0, 500.0) });
    if chance(r, 15) {
        // Along an axis, mostly the third.
        let k = [0, 1, 2, 2, 2, 2][pick(r, 6) as usize];
        to_there = [0.0; 3];
        to_there[k] = if chance(r, 50) { 1.0 } else { -1.0 };
    }
    // (As the game has it.)
    let mut from = wide(narrow(sub(to, by(to_there, far))));
    if chance(r, 8) {
        from[pick(r, 3) as usize] = -0.0;
    }
    Ray { from, way: wide(narrow(to_there)), long: f64::from((far * between(r, 0.7, 3.0)) as f32) }
}

const RAY: u32 = 0x8033_0000;
const TO: u32 = 0x8033_0040;
const FACING: u32 = 0x8033_0050;

fn put_ray(s: &mut State, a: u32, ray: &Ray) {
    put3(s, a, narrow(ray.from));
    put3(s, a + 0xC, narrow(ray.way));
    wf(s, a + 0x18, ray.long as f32);
}

const TRACKED: u32 = 0x800A_E8B0;
const HIT_NOW: u32 = 0x800A_E8D8;
const ALL_FACES: u32 = 0x8009_A270;
const HIT: u32 = 0x8009_A280;
const CHANGED: u32 = 0x800A_EC78;
const FOUND: u32 = 0x800A_EC7C;
const ASKED: u32 = 0x800A_E8E8;

/// The ray asked about, as [`func_80004FB0`] leaves it before the tree; the box around it.
fn ask_ray(s: &mut State, ray: &Ray) {
    put_ray(s, ASKED, ray);
    wf(s, TRACKED, ray.long as f32 + 200.0);
    wr(s, HIT_NOW, 0);
    wh(s, 0x800A_E934, 1);
    (wr(s, 0x800A_E93C, 0x8000_26BC), wr(s, 0x800A_E940, 0x8000_20D8));
    let end = add(ray.from, by(ray.way, ray.long));
    put3(s, 0x800A_E918, narrow([0, 1, 2].map(|k| ray.from[k].max(end[k]))));
    put3(s, 0x800A_E928, narrow([0, 1, 2].map(|k| ray.from[k].min(end[k]))));
    done(s, &[], imports::func_8000550C);
}

/// A ball of the size `r` at `c`, between the planes `h` above and below it along `up`.
#[derive(Clone, Debug)]
struct Ball {
    c: V3,
    r: f64,
    up: V3,
    h: [f64; 2],
}

fn a_ball(r: &mut Rng, faces: &[Face]) -> Ball {
    let c = a_ray(r, faces);
    let size = between(r, 1.5, 60.0);
    let near = add(c.from, by(c.way, c.long * between(r, 0.2, 1.0)));
    let near = if chance(r, 60) && !faces.is_empty() {
        let f = &faces[pick(r, faces.len() as u32) as usize];
        add(by(add(add(f.p[0], f.p[1]), f.p[2]), 1.0 / 3.0), by(way(r), size * between(r, 0.1, 1.2)))
    } else {
        near
    };
    let h = if chance(r, 50) { [1.0, -1.0] } else { [between(r, 0.05, 0.95) * size, -between(r, 0.05, 0.95) * size] };
    Ball { c: near, r: size, up: way(r), h }
}

const BALL_AT: u32 = 0x8033_0060;
const BALL_UP: u32 = 0x8033_0070;

fn put_ball(s: &mut State, b: &Ball) {
    put3(s, BALL_AT, narrow(b.c));
    put3(s, BALL_UP, narrow(b.up));
}

fn ask_ball(s: &mut State, b: &Ball) {
    put_ball(s, b);
    wf(s, SP_AT - 0x400 + 0x10, b.h[1] as f32);
    done(s, &[sext(BALL_AT), bits(b.r as f32), sext(BALL_UP), bits(b.h[0] as f32)], imports::func_80004000);
}

/// How far `p` is from the triangle, in the space the ball is asked about in.
fn apart(f: &Face, p: V3) -> f64 {
    let size = long(f.m[0]);
    let [a, b, c] = f.p;
    let n = unit(cross(sub(b, a), sub(c, a)));
    let foot = sub(p, by(n, dot(sub(p, a), n)));
    let sides = [(a, b), (b, c), (c, a)];
    let d = if sides.iter().all(|(p, q)| dot(cross(sub(*q, *p), sub(foot, *p)), n) >= 0.0) {
        long(sub(p, foot))
    } else {
        sides.iter().map(|(u, v)| { let w = sub(*v, *u); let t = (dot(sub(p, *u), w) / dot(w, w)).clamp(0.0, 1.0); long(sub(p, add(*u, by(w, t)))) }).fold(f64::MAX, f64::min)
    };
    d / size
}

// ---- func_800035BC: a mesh's faces ----

/// What the C should have done with each of the faces: the calls one after the other on a copy.
fn faces_model(s: &State, mesh: u32, h: &Mesh) -> State {
    let mut w = s.clone();
    wr(&mut w, 0x800A_E938, mesh);
    let at = word(s, mesh + 0x2C);
    if at == 0 || h.faces <= 0 {
        return w;
    }
    let ids = word(s, mesh + 0x28);
    let n = h.faces as u32;
    let mut calls: Vec<(u32, u32)> = vec![];
    match h.kind {
        3 => calls.extend((0..n).map(|k| (3 * k, 0))),
        4 => calls.extend((0..n).map(|k| (4 * k, 2))),
        5 | 7 => {
            let mut first = 0;
            for &l in &h.lengths {
                let l = l as i32;
                calls.extend((0..(l - 2).max(0) as u32).map(|k| (first + k, k % 2)));
                first += (l - 2).max(0) as u32 + 2;
            }
        }
        _ => {}
    }
    let f = |a| unsafe { imports::runtime::get_function(word(s, a) as i32) }.unwrap();
    for (k, how) in calls {
        if ids == 0 {
            done(&mut w, &[sext(at + 6 * k), u64::from(how)], f(0x800A_E93C));
        } else {
            done(&mut w, &[sext(at), u64::from(how), sext(ids + 2 * k)], f(0x800A_E940));
        }
    }
    w
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(768))]

    /// Meshes of all kinds, with their points in place or by numbers, a ray or a ball asked about.
    #[test]
    fn func_800035BC(seed: u64, ball: bool, sides in 0u32..4) {
        let world = a_world(seed, true);
        let r = &mut Rng::new(seed ^ 0x35BC);
        let faces: Vec<Face> = world.faces_of(0, &ONE, true);
        let mut s = state(seed);
        world.put(&mut s);
        if ball {
            let b = a_ball(r, &faces);
            ask_ball(&mut s, &b);
        } else {
            let ray = a_ray(r, &faces);
            ask_ray(&mut s, &ray);
            (wr(&mut s, 0x8009_A274, sides & 1), wr(&mut s, 0x8009_A278, sides >> 1));
        }
        args(&mut s, &[sext(mesh_at(0))]);
        let after = run("func_800035BC", misc::func_800035BC, &s)?;
        same_but_stack(&after, &faces_model(&s, mesh_at(0), &world.meshes[0]), &[])?;
        prop_assert_eq!(after.ctx.fpr[0].u32l(), 0);
    }
}

// ---- func_80003BF8, func_80003E4C, func_80004670: a ball ----

/// The matrix the query's node is in goes on the stack.
fn put_space(s: &mut State, m: &M34) {
    const AT: u32 = 0x8033_0100;
    for k in 0..4u32 {
        put3(s, AT + 0x10 * k, narrow(m[k as usize]));
        wf(s, AT + 0x10 * k + 0xC, if k == 3 { 1.0 } else { 0.0 });
    }
    done(s, &[sext(AT)], imports::func_8000556C);
}

/// What the query found before (numbers: it is moved to the world if the query says it was found).
fn put_found(s: &mut State, r: &mut Rng) {
    let at = [0; 3].map(|_| between(r, -200.0, 200.0));
    put3(s, TRACKED + 8, narrow(at));
    let n = way(r);
    put3(s, TRACKED + 0x18, narrow(n));
}

/// A node's space: its matrix and the flags that say what it does.
fn a_space(r: &mut Rng) -> (M34, u64) {
    match pick(r, 3) {
        0 => (ONE, u64::from(pick(r, 2)) << 1),
        1 => ([ONE[0], ONE[1], ONE[2], [0; 3].map(|_| between(r, -50.0, 50.0))], 1),
        _ => { let size = between(r, 0.5, 2.0); (a_matrix(r, size), 3) }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1024))]

    #[test]
    fn func_80003BF8(seed: u64, (none, changed, found) in (prop::bool::weighted(0.05), prop::bool::weighted(0.9), prop::bool::weighted(0.1))) {
        let world = a_world(seed, true);
        let r = &mut Rng::new(seed ^ 0x3BF8);
        let (m, flags) = a_space(r);
        let k = (0..world.nodes.len()).find(|k| world.nodes[*k].kind == 0x3064 && (world.nodes[*k].any_box || !world.nodes[*k].meshes.is_empty()));
        prop_assume!(k.is_some());
        let k = k.unwrap();
        let faces: Vec<Face> = world.nodes[k].meshes.iter().flat_map(|i| world.faces_of(*i, &m, true)).collect();
        let b = a_ball(r, &faces);
        let mut s = state(seed);
        world.put(&mut s);
        ask_ball(&mut s, &b);
        put_space(&mut s, &m);
        put_found(&mut s, r);
        wr(&mut s, CHANGED, u32::from(changed));
        wr(&mut s, FOUND, u32::from(found));
        args(&mut s, &[if none { 0 } else { sext(node_at(k)) }, sext(BALL_AT), flags]);
        let after = run("func_80003BF8", misc::func_80003BF8, &s)?;
        if none {
            return same_but_stack(&after, &s, &[]);
        }
        prop_assert_eq!(word(&after, CHANGED), 0);
        // Nothing of the node's is touched: nothing is found.
        if changed && !found && faces.iter().all(|f| apart(f, b.c) > 1.06 * b.r + 0.1) {
            prop_assert_eq!(word(&after, TRACKED), word(&s, TRACKED));
            prop_assert_eq!(word(&after, HIT_NOW), 0);
        }
    }

    #[test]
    fn func_80003E4C(seed: u64) {
        let world = a_world(seed, false);
        let r = &mut Rng::new(seed ^ 0x3E4C);
        let (faces, _) = world.faces(true);
        let b = a_ball(r, &faces);
        let mut s = state(seed);
        world.put(&mut s);
        ask_ball(&mut s, &b);
        args(&mut s, &[sext(node_at(0)), sext(BALL_AT), 0]);
        let after = run("func_80003E4C", misc::func_80003E4C, &s)?;
        if faces.iter().all(|f| apart(f, b.c) > 1.06 * b.r + 0.1) {
            prop_assert_eq!(word(&after, TRACKED), word(&s, TRACKED));
            prop_assert_eq!(word(&after, HIT_NOW), 0);
        }
        // The matrices are as many as before.
        prop_assert_eq!(word(&after, 0x8009_A29C), word(&s, 0x8009_A29C));
    }

    #[test]
    fn func_80004670(seed: u64, none in prop::bool::weighted(0.05)) {
        let world = a_world(seed, false);
        let r = &mut Rng::new(seed ^ 0x4670);
        let (faces, _) = world.faces(true);
        let b = a_ball(r, &faces);
        let mut s = state(seed);
        world.put(&mut s);
        put_ball(&mut s, &b);
        s.randomise_memory(seed ^ 0x4671, 0x8033_0080, 0x40);
        for (off, x) in [(0x10, (b.h[0] as f32).to_bits()), (0x14, (b.h[1] as f32).to_bits()), (0x18, 0x8033_0080), (0x1C, 0x8033_0090), (0x20, 0x8033_00A0)] {
            wr(&mut s, SP_AT + off, x);
        }
        args(&mut s, &[if none { 0 } else { sext(node_at(0)) }, sext(BALL_AT), bits(b.r as f32), sext(BALL_UP)]);
        let after = run("func_80004670", misc::func_80004670, &s)?;
        let hit = after.ctx.gpr[V0];
        prop_assert!(hit <= 1);
        if hit == 0 {
            prop_assert_eq!(row(&after, BALL_AT), row(&s, BALL_AT));
        }
        if none || faces.iter().all(|f| apart(f, b.c) > b.r + 0.05) {
            prop_assert_eq!(hit, 0);
        } else if hit == 1 {
            // A direction, and a mesh of the tree.
            let (mesh, size) = (word(&after, HIT), long(wide(row(&after, 0x8033_0080))));
            prop_assert!(faces.iter().any(|f| mesh_at(f.mesh) == mesh && (size / long(f.m[0]) - 1.0).abs() < 1.0e-2), "{:#X} {}", mesh, size);
        }
    }
}

/// A square of 200 in the plane z = 0 as one node with one mesh.
fn floor(kind: u32, m: M34) -> World {
    let mesh = Mesh { kind: 4, faces: 1, lengths: vec![], numbered: false, points: Some(vec![[-100, -100, 0], [100, -100, 0], [100, 100, 0], [-100, 100, 0]]), sides: None, noted: 0, made: None };
    let node = |kind, m: M34, meshes: Vec<usize>, children: Vec<Option<usize>>| Node { kind, m, only_moves: false, word: 7, meshes, children, any_box: false };
    let nodes = if kind == 0x3064 { vec![node(0x3064, ONE, vec![0], vec![])] } else { vec![node(kind, m, vec![], vec![Some(1)]), node(0x3064, ONE, vec![0], vec![])] };
    World { seed: 1, meshes: vec![mesh], nodes, all: 1, any: 2 }
}

/// A ball that stands a little too deep in a floor comes out of it, wherever the floor is; not if the floor is
/// only in the part beyond the planes above and below.
#[test]
fn func_80004670_floor() {
    let up = unit([0.01, 0.02, 1.0]);
    for (kind, m) in [(0x3064, ONE), (0xD064, [ONE[0], ONE[1], ONE[2], [10.0, 20.0, 30.0]]), (0xD065, [[0.0, 1.0, 0.0], [-1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, 0.0, -7.0]])] {
        let world = floor(kind, m);
        for (over, hit) in [(4.0, true), (4.4, true), (4.9, false), (6.0, false)] {
            let mut s = state(3);
            world.put(&mut s);
            let b = Ball { c: [m[3][0] + 5.0, m[3][1] - 8.0, m[3][2] + over], r: 5.0, up, h: [4.5, -4.5] };
            put_ball(&mut s, &b);
            for (off, x) in [(0x10, 4.5f32.to_bits()), (0x14, (-4.5f32).to_bits()), (0x18, 0x8033_0080), (0x1C, 0x8033_0090), (0x20, 0x8033_00A0)] {
                wr(&mut s, SP_AT + off, x);
            }
            args(&mut s, &[sext(node_at(0)), sext(BALL_AT), bits(5.0), sext(BALL_UP)]);
            let after = run("func_80004670", misc::func_80004670, &s).unwrap();
            assert_eq!(after.ctx.gpr[V0], u64::from(hit), "{kind:#X} {over}");
            let z = wide(row(&after, BALL_AT))[2] - m[3][2];
            if hit {
                assert!((z - 4.5).abs() < 0.06 && close(wide(row(&after, 0x8033_0080)), [0.0, 0.0, 1.0], 1.0e-3), "{kind:#X} {over} {z}");
                assert_eq!(word(&after, HIT), mesh_at(0));
            }
        }
    }
}

// ---- func_800049FC, func_80004DFC, func_80004FB0, func_80005134, func_80005240: a ray ----

/// What is found, as the query has it.
fn told(after: &State, met: &Option<Met>, ray: &Ray, far: f32, at: u32, n: u32) -> Result<(), TestCaseError> {
    match met {
        None => prop_assert!(far < 0.0 || f64::from(far) > ray.long, "none, but {}", far),
        Some(m) => {
            prop_assert!((f64::from(far) - m.far).abs() < 0.05 + 1.0e-4 * m.far, "{} {:?}", far, m);
            let (a, b) = (wide(row(after, at)), wide(row(after, n)));
            prop_assert!(close(a, m.at, 0.1) && close(b, by(m.n, m.size), 0.02 * m.size), "{:?} {:?} {:?}", a, b, m);
        }
    }
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1024))]

    #[test]
    fn func_800049FC(seed: u64, (none, changed, found, all) in (prop::bool::weighted(0.05), prop::bool::weighted(0.9), prop::bool::weighted(0.1), any::<bool>())) {
        let world = a_world(seed, true);
        let r = &mut Rng::new(seed ^ 0x49FC);
        let (m, flags) = a_space(r);
        let k = (0..world.nodes.len()).find(|k| world.nodes[*k].kind == 0x3064 && (world.nodes[*k].any_box || !world.nodes[*k].meshes.is_empty()));
        prop_assume!(k.is_some());
        let n = &world.nodes[k.unwrap()];
        let faces: Vec<Face> = n.meshes.iter().flat_map(|i| world.faces_of(*i, &m, all)).collect();
        let ray = a_ray(r, &faces);
        let mut s = state(seed);
        world.put(&mut s);
        put_ray(&mut s, RAY, &ray);
        ask_ray(&mut s, &ray);
        put_space(&mut s, &m);
        put_found(&mut s, r);
        for (a, x) in [(CHANGED, changed), (FOUND, found), (ALL_FACES, all)] {
            wr(&mut s, a, u32::from(x));
        }
        args(&mut s, &[if none { 0 } else { sext(node_at(k.unwrap())) }, sext(RAY), flags]);
        let after = run("func_800049FC", misc::func_800049FC, &s)?;
        if none {
            prop_assert_eq!(rf(&after, TRACKED), -1.0);
            return same_but_stack(&after, &s, &[TRACKED]);
        }
        prop_assert_eq!(word(&after, CHANGED), 0);
        if changed && !found && !n.any_box {
            if let Some(met) = nearest(&faces, &ray) {
                told(&after, &met, &ray, rf(&after, TRACKED), TRACKED + 8, TRACKED + 0x18)?;
            }
        }
    }

    #[test]
    fn func_80004DFC(seed: u64, all: bool) {
        let world = a_world(seed, false);
        let (faces, plain) = world.faces(all);
        let ray = a_ray(&mut Rng::new(seed ^ 0x4DFC), &faces);
        let mut s = state(seed);
        world.put(&mut s);
        put_ray(&mut s, RAY, &ray);
        ask_ray(&mut s, &ray);
        for (a, x) in [(CHANGED, 0), (FOUND, 0), (ALL_FACES, u32::from(all))] {
            wr(&mut s, a, x);
        }
        args(&mut s, &[sext(node_at(0)), sext(RAY), 0]);
        let after = run("func_80004DFC", misc::func_80004DFC, &s)?;
        prop_assert_eq!(word(&after, 0x8009_A29C), word(&s, 0x8009_A29C));
        if let (true, Some(met)) = (plain, nearest(&faces, &ray)) {
            told(&after, &met, &ray, rf(&after, TRACKED), TRACKED + 8, TRACKED + 0x18)?;
        }
    }

    #[test]
    fn func_80004FB0(seed: u64, (none, all) in (prop::bool::weighted(0.05), any::<bool>())) {
        let world = a_world(seed, false);
        let (faces, plain) = world.faces(all);
        let ray = a_ray(&mut Rng::new(seed ^ 0x4FB0), &faces);
        let mut s = state(seed);
        world.put(&mut s);
        put_ray(&mut s, RAY, &ray);
        s.randomise_memory(seed ^ 0x4FB1, TO, 0x20);
        wr(&mut s, ALL_FACES, u32::from(all));
        args(&mut s, &[if none { 0 } else { sext(node_at(0)) }, sext(RAY), sext(TO), sext(FACING)]);
        if none && seed & 1 != 0 {
            wr(&mut s, HIT_NOW, 0);
        }
        let after = run("func_80004FB0", misc::func_80004FB0, &s)?;
        let far = after.ctx.fpr[0].fl();
        let mesh = word(&after, HIT_NOW);
        prop_assert_eq!(word(&after, HIT), if mesh != 0 { mesh } else { word(&s, HIT) });
        if none || far < 0.0 {
            prop_assert!(far == -1.0 && row(&after, TO).map(f32::to_bits) == row(&s, TO).map(f32::to_bits) && word(&after, FACING) == word(&s, FACING));
        }
        if none {
            return Ok(());
        }
        if let (true, Some(met)) = (plain, nearest(&faces, &ray)) {
            told(&after, &met, &ray, far, TO, FACING)?;
            prop_assert!(met.is_some() || far == -1.0);
            if let Some(x) = met {
                prop_assert_eq!(mesh, mesh_at(x.mesh));
            }
        }
    }

    #[test]
    fn func_80005134(seed: u64, (none, all) in (prop::bool::weighted(0.05), any::<bool>())) {
        let world = a_world(seed, false);
        let (faces, plain) = world.faces(all);
        let ray = a_ray(&mut Rng::new(seed ^ 0x5134), &faces);
        let mut s = state(seed);
        world.put(&mut s);
        put_ray(&mut s, RAY, &ray);
        wr(&mut s, ALL_FACES, u32::from(all));
        args(&mut s, &[if none { 0 } else { sext(node_at(0)) }, sext(RAY)]);
        let after = run("func_80005134", misc::func_80005134, &s)?;
        let told = after.ctx.gpr[V0];
        prop_assert_eq!(word(&after, HIT), word(&s, HIT));
        if none {
            prop_assert_eq!(told, 0);
            return same_but_stack(&after, &s, &[]);
        }
        if let (true, Some(met)) = (plain, nearest(&faces, &ray)) {
            prop_assert_eq!(told, met.map_or(0, |x| sext(mesh_at(x.mesh))));
        }
    }

    #[test]
    fn func_80005240(seed: u64, (none, all) in (prop::bool::weighted(0.05), any::<bool>())) {
        let world = a_world(seed, true);
        let faces = world.faces_of(0, &ONE, all);
        let ray = a_ray(&mut Rng::new(seed ^ 0x5240), &faces);
        let mut s = state(seed);
        world.put(&mut s);
        put_ray(&mut s, RAY, &ray);
        s.randomise_memory(seed ^ 0x5241, TO, 0x20);
        wr(&mut s, ALL_FACES, u32::from(all));
        if seed & 1 != 0 {
            wr(&mut s, HIT_NOW, 0);
        }
        args(&mut s, &[if none { 0 } else { sext(mesh_at(0)) }, sext(RAY), sext(TO), sext(FACING)]);
        let after = run("func_80005240", misc::func_80005240, &s)?;
        let far = after.ctx.fpr[0].fl();
        let mesh = word(&after, HIT_NOW);
        prop_assert_eq!(word(&after, HIT), if mesh != 0 { mesh } else { word(&s, HIT) });
        if none {
            prop_assert_eq!(far, -1.0);
            return Ok(());
        }
        if let Some(met) = nearest(&faces, &ray) {
            told(&after, &met, &ray, far, TO, FACING)?;
            // The last one's stays if there is none now.
            prop_assert_eq!(mesh, if met.is_some() { mesh_at(0) } else if mesh == mesh_at(0) { mesh } else { word(&s, HIT_NOW) });
        }
    }
}

/// A face just at the ray's end is met, one a little further is not.
#[test]
fn func_80005134_end() {
    for (long, met) in [(10.0, true), (9.5, false), (10.5, true)] {
        let mut s = state(5);
        floor(0x3064, ONE).put(&mut s);
        put_ray(&mut s, RAY, &Ray { from: [5.0, -8.0, 10.0], way: [0.0, 0.0, -1.0], long });
        wr(&mut s, ALL_FACES, 1);
        args(&mut s, &[sext(node_at(0)), sext(RAY), sext(TO), sext(FACING)]);
        let after = run("func_80005134", misc::func_80005134, &s).unwrap();
        assert_eq!(after.ctx.gpr[V0], if met { sext(mesh_at(0)) } else { 0 }, "{long}");
        let after = run("func_80004FB0", misc::func_80004FB0, &s).unwrap();
        assert_eq!(after.ctx.fpr[0].fl(), if met { 10.0 } else { -1.0 }, "{long}");
        args(&mut s, &[sext(mesh_at(0))]);
        let after = run("func_80005240", misc::func_80005240, &s).unwrap();
        assert_eq!(after.ctx.fpr[0].fl(), if met { 10.0 } else { -1.0 }, "{long}");
    }
}

// ---- func_80033010, func_80033140: a way that must not go through a wall ----

const HERE: u32 = 0x8033_0200;
const BEFORE: u32 = 0x8033_0210;
const WALL: u32 = 0x8033_0220;

/// A ray's way as two places in a state; `how`: 0 the end, 1 no way at all, 2 a very short one, 3 as long as the
/// least (the float `least`).
fn put_way(s: &mut State, seed: u64, ray: &Ray, how: u32, least: u32) -> Ray {
    s.randomise_memory(seed ^ 0x3301, HERE, 0x40);
    let far = [ray.long, 0.0, 1.0e-5, ray.long][how as usize];
    let (a, b) = (narrow(ray.from), narrow(add(ray.from, by(ray.way, far))));
    put3(s, BEFORE, a);
    put3(s, HERE, b);
    let d = [0, 1, 2].map(|k| b[k] - a[k]);
    if how == 3 {
        let mut w = s.clone();
        put3(&mut w, TO, d);
        let (_, size) = done(&mut w, &[sext(TO)], imports::func_800153C0);
        wf(s, least, size);
    }
    let long = long(wide(d));
    Ray { from: wide(a), way: if long == 0.0 { ray.way } else { by(wide(d), 1.0 / long) }, long }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1024))]

    #[test]
    fn func_80033010(seed: u64, (how, all, none) in (prop_oneof![6 => Just(0u32), 1 => 1u32..4], any::<bool>(), prop::bool::weighted(0.05))) {
        let world = a_world(seed, false);
        let (faces, plain) = world.faces(all);
        let ray = a_ray(&mut Rng::new(seed ^ 0x3010), &faces);
        let mut s = state(seed);
        world.put(&mut s);
        let ray = put_way(&mut s, seed, &ray, how, 0x800A_A470);
        wr(&mut s, ALL_FACES, u32::from(all));
        let faces = if none { vec![] } else { faces };
        args(&mut s, &[sext(HERE), sext(BEFORE), if none { 0 } else { sext(node_at(0)) }, sext(WALL)]);
        let after = run("func_80033010", misc::func_80033010, &s)?;
        let stopped = after.ctx.gpr[V0];
        prop_assert!(stopped <= 1 && (how == 0 || stopped == 0));
        let at = |s: &State, a: u32| row(s, a).map(f32::to_bits);
        prop_assert_eq!(at(&after, HERE), at(&s, if stopped == 1 { BEFORE } else { HERE }));
        if stopped == 0 {
            prop_assert_eq!(at(&after, WALL), at(&s, WALL));
        }
        if let (0, true, Some(met)) = (how, plain, nearest(&faces, &ray)) {
            prop_assert_eq!(stopped == 1, met.is_some());
            if let Some(m) = met {
                prop_assert!(close(wide(row(&after, WALL)), by(m.n, m.size), 0.02 * m.size));
            }
        }
    }

    #[test]
    fn func_80033140(seed: u64, (how, all, none) in (prop_oneof![6 => Just(0u32), 1 => 1u32..4], any::<bool>(), prop::bool::weighted(0.05))) {
        let world = a_world(seed, true);
        let (faces, plain) = world.faces(all);
        let ray = a_ray(&mut Rng::new(seed ^ 0x3140), &faces);
        let mut s = state(seed);
        world.put(&mut s);
        let ray = put_way(&mut s, seed, &ray, how, 0x800A_A474);
        wr(&mut s, ALL_FACES, u32::from(all));
        let faces = if none { vec![] } else { faces };
        args(&mut s, &[sext(HERE), sext(BEFORE), if none { 0 } else { sext(node_at(0)) }, sext(WALL)]);
        let after = run("func_80033140", misc::func_80033140, &s)?;
        let stopped = after.ctx.gpr[V0];
        prop_assert!(stopped <= 1 && (how == 0 || stopped == 0));
        if stopped == 0 {
            for a in [HERE, WALL] {
                prop_assert_eq!(row(&after, a).map(f32::to_bits), row(&s, a).map(f32::to_bits));
            }
        }
        if let (0, true, Some(met)) = (how, plain, nearest(&faces, &ray)) {
            prop_assert_eq!(stopped == 1, met.is_some());
            if let Some(m) = met {
                // 2 in front of the face, straight out from where it was.
                let (was, now) = (wide(row(&s, HERE)), wide(row(&after, HERE)));
                let out = dot(m.n, sub(m.at, was)) + 2.0;
                prop_assert!(close(wide(row(&after, WALL)), m.n, 0.02));
                prop_assert!((dot(m.n, sub(now, m.at)) - 2.0).abs() < 0.02 * out.abs() + 0.1, "{:?} {:?}", now, m);
                prop_assert!(close(now, add(was, by(m.n, out)), 0.02 * out.abs() + 0.1), "{:?} {:?}", now, m);
            }
        }
    }
}

/// From just on a wall there is no way through it.
#[test]
fn func_80033010_start() {
    from_the_wall("func_80033010", misc::func_80033010, 0.0);
}

/// The same, but it ends 2 in front.
#[test]
fn func_80033140_start() {
    from_the_wall("func_80033140", misc::func_80033140, 2.0);
}

fn from_the_wall(name: &str, port: RecompFn, z: f32) {
    let mut s = state(6);
    floor(0x3064, ONE).put(&mut s);
    wr(&mut s, ALL_FACES, 1);
    put3(&mut s, BEFORE, [5.0, -8.0, 0.0]);
    put3(&mut s, HERE, [5.0, -8.0, -3.0]);
    args(&mut s, &[sext(HERE), sext(BEFORE), sext(node_at(0)), sext(WALL)]);
    let after = run(name, port, &s).unwrap();
    assert_eq!((after.ctx.gpr[V0], row(&after, HERE)), (1, [5.0, -8.0, z]));
}

// ---- func_800670CC: how high a pod is ----

const POD: u32 = 0x8034_0000;

fn a_pod(s: &mut State, seed: u64) {
    s.randomise_memory(seed ^ 0x90D, POD, 0x2000);
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1024))]

    #[test]
    fn func_800670CC(seed: u64, (own, known, all, none) in (any::<bool>(), 0u32..4, any::<bool>(), prop::bool::weighted(0.1))) {
        let world = a_world(seed, false);
        let r = &mut Rng::new(seed ^ 0x70CC);
        let (faces, plain) = world.faces(all);
        // The mesh the pod was over (as if in the world), if it is asked.
        let last = if known & 1 != 0 { world.faces_of(0, &ONE, all) } else { vec![] };
        let near = if known & 1 != 0 && chance(r, 50) { &last } else { &faces };
        let ray = a_ray(r, near);
        let (first, down) = if own { (if chance(r, 50) { ray.way } else { way(r) }, ray.way) } else { (ray.way, ray.way) };
        let p = narrow(add(ray.from, by(first, 2.0)));
        let mut s = state(seed);
        world.put(&mut s);
        a_pod(&mut s, seed);
        let flags = word(&s, POD + 0x64) & !0x480 | if own { 0x400 } else { 0 } | if known & 2 != 0 { 0x80 } else { 0 };
        wr(&mut s, POD + 0x64, flags);
        let third = if own { by(first, -1.0) } else { way(r) };
        put3(&mut s, POD + 0x160, narrow(third));
        put3(&mut s, POD + 0x194, narrow(down));
        wr(&mut s, POD + 0xEC, if known & 1 != 0 { mesh_at(0) } else { 0 });
        wr(&mut s, POD + 0x13C, if none { 0 } else { node_at(0) });
        wr(&mut s, ALL_FACES, u32::from(all));
        if chance(r, 50) {
            wr(&mut s, HIT_NOW, 0);
        }
        wr(&mut s, HIT, r.next_u32());
        put3(&mut s, HERE, p);
        args(&mut s, &[sext(POD), sext(HERE), sext(WALL)]);
        let after = run("func_800670CC", misc::func_800670CC, &s)?;
        let far = f64::from(after.ctx.fpr[0].fl());
        let mesh = word(&after, POD + 0x140);
        let from = sub(wide(p), by(first, 2.0));
        let asked = |faces: &[Face], way: V3| nearest(faces, &Ray { from, way, long: f64::from(rf(&s, 0x800A_D4B8)) });
        let in_tree = |way| if none { Some(None) } else if plain { asked(&faces, way) } else { None };
        // One after the other; None as soon as one is unsure.
        let met = || -> Option<Option<Met>> {
            if known == 1 {
                if let Some(m) = asked(&last, first)? {
                    return Some(Some(m));
                }
            }
            if let Some(m) = in_tree(first)? {
                return Some(Some(m));
            }
            if own { in_tree(down) } else { Some(None) }
        };
        if let Some(met) = met() {
            match met {
                Some(m) => {
                    prop_assert!((far - (m.far - 2.0)).abs() < 0.05 + 1.0e-3 * m.far, "{} {:?}", far, m);
                    prop_assert!(close(wide(row(&after, WALL)), by(m.n, m.size), 0.02 * m.size));
                    prop_assert!((f64::from(rf(&after, POD + 0x188)) - m.at[2]).abs() < 0.1 + 1.0e-3 * m.far);
                    prop_assert_eq!(mesh, mesh_at(m.mesh));
                }
                None => {
                    prop_assert_eq!(after.ctx.fpr[0].u32l(), word(&s, 0x800A_D4C0));
                    prop_assert_eq!(row(&after, WALL), [0.0, 0.0, 1.0]);
                    prop_assert_eq!(word(&after, POD + 0x188), word(&s, 0x800A_D4BC));
                    // (The mesh of the query before stays if the pod's own is asked first, or no tree at all.)
                    prop_assert_eq!(mesh, if known & 2 == 0 || none { word(&s, HIT_NOW) } else { 0 });
                }
            }
        }
    }
}

/// Ground just where the ray starts, 2 above the pod, is met: the pod's own mesh (nothing else is asked), or the
/// tree's (not asked again the other way, where there is none).
#[test]
fn func_800670CC_start() {
    for own in [true, false] {
        let mut s = state(7);
        floor(0x3064, ONE).put(&mut s);
        a_pod(&mut s, 7);
        let flags = word(&s, POD + 0x64) & !0x480 | if own { 0 } else { 0x480 };
        wr(&mut s, POD + 0x64, flags);
        put3(&mut s, POD + 0x160, [0.0, 0.0, 1.0]);
        put3(&mut s, POD + 0x194, if own { [0.0, 0.0, -1.0] } else { [0.0, 0.6, 0.8] });
        wr(&mut s, POD + 0xEC, if own { mesh_at(0) } else { 0 });
        wr(&mut s, POD + 0x13C, if own { 0 } else { node_at(0) });
        wr(&mut s, ALL_FACES, 1);
        put3(&mut s, HERE, [5.0, -8.0, -2.0]);
        args(&mut s, &[sext(POD), sext(HERE), sext(WALL)]);
        let after = run("func_800670CC", misc::func_800670CC, &s).unwrap();
        assert_eq!(after.ctx.fpr[0].fl(), -2.0, "{own}");
        assert_eq!((word(&after, POD + 0x140), rf(&after, POD + 0x188)), (mesh_at(0), 0.0), "{own}");
    }
}

// ---- func_800678A8: a pod kept out of the walls ----

/// Sparks on a floor by how the pod stands on it: none from half its direction on. The pod comes from where the
/// floor puts it, so nothing is asked about the way.
#[test]
fn func_800678A8_sparks() {
    for (z, sparks) in [(0.5, false), (-0.5, false), (0.4, true), (-0.4, true), (0.0, true)] {
        let mut s = state(9);
        floor(0x3064, ONE).put(&mut s);
        a_pod(&mut s, 9);
        let seeded = 1 << 24 | word(&s, 0x800A_6770) & 0xFF_FFFF;
        wr(&mut s, 0x800A_6770, seeded);
        for (off, x) in [(0xA8, 5.0), (0x208, 0.0), (0x1A0, 100.0)] {
            wf(&mut s, POD + off, x);
        }
        let x = 0.7f64;
        put3(&mut s, POD + 0x40, narrow([x, (1.0 - x * x - z * z).sqrt(), z]));
        put3(&mut s, POD + 0x30, narrow(unit([0.3, 0.2, 0.9])));
        for k in 0..8 {
            wf(&mut s, POD + 0x1390 + 0x10 * k + 0xC, 0.5);
        }
        wr(&mut s, POD + 0x13C, node_at(0));
        let fl = word(&s, POD + 0x60) & !0x3000_0000;
        wr(&mut s, POD + 0x60, fl);
        wr(&mut s, ALL_FACES, 1);
        put3(&mut s, HERE, [5.0, -8.0, 0.75]);
        let mut c = s.clone();
        for k in 0..2 {
            for (off, x) in [(0x10, 1.0f32.to_bits()), (0x14, (-1.0f32).to_bits()), (0x18, TO), (0x1C, FACING), (0x20, RAY)] {
                wr(&mut c, SP_AT - 0x400 + off, x);
            }
            let (hit, _) = done(&mut c, &[sext(node_at(0)), sext(HERE), bits(5.0), sext(POD + 0x40)], imports::func_80004670);
            if k == 0 {
                assert_eq!((hit, row(&c, TO)), (1, [0.0, 0.0, 1.0]), "{z}");
            }
        }
        let at = row(&c, HERE);
        put3(&mut s, BEFORE, at);
        args(&mut s, &[sext(POD), sext(HERE), sext(BEFORE)]);
        let after = run("func_800678A8", misc::func_800678A8, &s).unwrap();
        assert_eq!((word(&after, POD + 0x60) != fl, row(&after, HERE)), (sparks, at), "{z}");
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1024))]

    #[test]
    fn func_800678A8(seed: u64, (how, fast, none) in (0u32..4, 0u32..5, prop::bool::weighted(0.05))) {
        let world = a_world(seed, false);
        let r = &mut Rng::new(seed ^ 0x78A8);
        let (faces, plain) = world.faces(true);
        let b = a_ball(r, &faces);
        let tilt = [0.0, 1.0, -1.0, between(r, -1.4, 1.4), between(r, -1.4, 1.4)][pick(r, 5) as usize];
        let size = if chance(r, 10) { between(r, 0.0, 2.0) } else { b.r };
        let w = (size - tilt.abs() * 0.75 * size).max(1.5);
        let mut s = state(seed);
        world.put(&mut s);
        a_pod(&mut s, seed);
        let seeded = 1 << 24 | word(&s, 0x800A_6770) & 0xFF_FFFF;
        wr(&mut s, 0x800A_6770, seeded);
        for (off, x) in [(0xA8, size), (0x208, tilt), (0x1A0, [0.0, 50.0, 51.0, between(r, 50.0, 300.0), between(r, 50.0, 300.0)][fast as usize])] {
            wf(&mut s, POD + off, x as f32);
        }
        put3(&mut s, POD + 0x40, narrow(b.up));
        put3(&mut s, POD + 0x30, narrow(way(r)));
        for k in 0..8 {
            wf(&mut s, POD + 0x1390 + 0x10 * k + 0xC, 0.5);
        }
        let tree = if none { 0 } else { node_at(0) };
        wr(&mut s, POD + 0x13C, tree);
        let fl = word(&s, POD + 0x60) & !0x3000_0000;
        wr(&mut s, POD + 0x60, fl);
        // Both sides of the faces count for the way too, or as they are.
        wr(&mut s, ALL_FACES, u32::from(how & 1));
        // From nearby, or from anywhere.
        let from = add(b.c, by(way(r), if how < 2 { between(r, 0.0, 3.0) } else { between(r, 3.0, 200.0) }));
        put3(&mut s, HERE, narrow(b.c));
        put3(&mut s, BEFORE, narrow(from));
        args(&mut s, &[sext(POD), sext(HERE), sext(BEFORE)]);
        let after = run("func_800678A8", misc::func_800678A8, &s)?;
        // The ball once more, by the C.
        let mut c = s.clone();
        for (off, x) in [(0x10, 1.0f32.to_bits()), (0x14, (-1.0f32).to_bits()), (0x18, TO), (0x1C, FACING), (0x20, RAY)] {
            wr(&mut c, SP_AT - 0x400 + off, x);
        }
        let (hit, _) = done(&mut c, &[sext(tree), sext(HERE), bits(w as f32), sext(POD + 0x40)], imports::func_80004670);
        let along = dot(wide(row(&c, TO)), wide(row(&s, POD + 0x40)));
        let sparks = hit != 0 && fast > 1 && along.abs() < 0.5;
        prop_assert_eq!(word(&after, POD + 0x60), fl | if sparks { 0x1000_0000 } else { 0 });
        let now = row(&after, HERE);
        if faces.iter().all(|f| apart(f, b.c) > w + 0.05) {
            prop_assert_eq!(hit, 0);
        }
        if hit == 0 && now != row(&s, BEFORE) {
            prop_assert_eq!(now, row(&s, HERE));
        }
        let faces = if none { vec![] } else { world.faces(how & 1 != 0).0 };
        if let (0, true) = (hit, plain) {
            let d = sub(wide(narrow(b.c)), wide(narrow(from)));
            if long(d) > 0.01 {
                if let Some(met) = nearest(&faces, &Ray { from: wide(narrow(from)), way: unit(d), long: long(d) }) {
                    prop_assert_eq!(now, row(&s, if met.is_some() { BEFORE } else { HERE }));
                }
            }
        }
    }
}

// ---- func_80044668, func_80045144: a pod shown, with its shadows ----

const PATHS: u32 = 0x8035_0000;

/// Paths of one to three nodes at `POD + base + 0x30 i`, each with its own nodes.
fn put_paths(s: &mut State, r: &mut Rng, bases: &[u32]) {
    let mut node = PATHS;
    for base in bases {
        for i in 0..6 {
            let list = POD + base + 0x30 * i;
            let many = if *base < 0x400 || !chance(r, 15) { 1 + pick(r, 3) } else { 0 };
            for k in 0..many {
                let kind = if k == 0 { [0xD064, 0xD065][pick(r, 2) as usize] } else { [0xD064, 0xD065, 0x5064, 0x3064][pick(r, 4) as usize] };
                wr(s, node, kind);
                let h = half(s, node + 0xC) & !0x10;
                wh(s, node + 0xC, if kind == 0xD065 && chance(r, 50) { h | 0x10 } else { h });
                let m = a_matrix(r, 1.0);
                for j in 0..4 {
                    put3(s, node + 0x1C + 0xC * j, narrow(m[j as usize]));
                }
                put3(s, node + 0x4C, [0; 3].map(|_| between(r, -20.0, 20.0) as f32));
                wr(s, list + 4 * k, node);
                node += 0x60;
            }
            wr(s, list + 4 * many, 0);
        }
    }
}

/// Where a path of nodes ends.
fn path_place(s: &State, path: u32) -> [f32; 3] {
    let mut w = s.clone();
    done(&mut w, &[sext(path), sext(BALL_AT)], imports::func_80083190);
    row(&w, BALL_AT + 0x30)
}

/// The pod's parts over the ground; what each of the three shadows meets, if sure.
fn put_shadows(s: &mut State, r: &mut Rng, world: &World, none: bool) -> Vec<Option<Option<Met>>> {
    let (faces, plain) = if none { (vec![], true) } else { world.faces(true) };
    let mut met = vec![];
    for i in 0..18 {
        let path = POD + [0x104, 0x224, 0x344][i % 3] + 0x30 * (i / 3) as u32;
        // Above a face, or anywhere.
        let to = if faces.is_empty() || chance(r, 25) {
            [0; 3].map(|_| between(r, -200.0, 200.0))
        } else {
            let f = &faces[pick(r, faces.len() as u32) as usize];
            let (a, b) = (between(r, 0.05, 0.45), between(r, 0.05, 0.45));
            add(add(add(by(f.p[0], a), by(f.p[1], b)), by(f.p[2], 1.0 - a - b)), [0.0, 0.0, between(r, -50.0, 300.0)])
        };
        let node = word(s, path);
        let by_now = sub(to, wide(path_place(s, path)));
        // (The first node is the outermost.)
        let m = add(wide(row(s, node + 0x40)), by_now);
        put3(s, node + 0x40, narrow(m));
        let ray = Ray { from: wide(path_place(s, path)), way: [0.0, 0.0, -1.0], long: 1000.0 };
        met.push(if plain { nearest(&faces, &ray) } else { None });
    }
    met
}

fn shadow_node(i: usize) -> u32 {
    POD + 0x1094 + 0x58 * (i % 3) as u32 + 0x108 * (i / 3) as u32
}

/// The pod's nodes and flags; which parts are there.
fn put_parts(s: &mut State, r: &mut Rng, tree: u32) -> [bool; 6] {
    let there = [0; 6].map(|_| chance(r, 60));
    for (i, x) in (0..).zip(there) {
        wr(s, POD + 0xEC + 4 * i, if x { r.next_u32() | 1 } else { 0 });
    }
    wr(s, POD + 0xBB4, tree);
    there
}

fn shadows_told(s: &State, after: &State, there: &[bool; 6], met: &[Option<Option<Met>>]) -> Result<(), TestCaseError> {
    for (i, met) in met.iter().enumerate() {
        let (node, k) = (shadow_node(i), i / 3);
        let (was, now) = (word(s, node + 4), word(after, node + 4));
        if !there[k] {
            prop_assert_eq!(was, now);
            continue;
        }
        let far = rf(after, POD + 0xB7C + 4 * k as u32);
        match met {
            None => {}
            Some(None) => {
                prop_assert_eq!(now, was & !3);
                prop_assert!(i % 3 != 2 || far == -1.0);
            }
            Some(Some(m)) => {
                prop_assert_eq!(now, was | 3);
                prop_assert!(i % 3 != 2 || (f64::from(far) - m.far).abs() < 0.1);
                prop_assert!(close(wide(row(after, node + 0x40)), m.at, 0.1) && close(wide(row(after, node + 0x34)), by(m.n, m.size), 0.02 * m.size));
                // The first axis is square to the ground.
                prop_assert!(dot(wide(row(after, node + 0x1C)), m.n).abs() < 0.01);
            }
        }
    }
    Ok(())
}

/// A part right on the ground (0 below it) has no shadow, one a little over it has.
#[test]
fn func_80044668_ground() {
    for (over, shown) in [(0.0, false), (0.25, true)] {
        let mut s = state(8);
        floor(0x3064, ONE).put(&mut s);
        a_pod(&mut s, 8);
        s.randomise_memory(8, PATHS, 0x4000);
        put_parts(&mut s, &mut Rng::new(8), node_at(0));
        for i in 0..18 {
            let node = PATHS + 0x60 * i as u32;
            let path = POD + [0x104, 0x224, 0x344][i % 3] + 0x30 * (i / 3) as u32;
            wr(&mut s, path, node);
            wr(&mut s, path + 4, 0);
            wr(&mut s, node, 0xD064);
            let h = half(&s, node + 0xC) & !0x10;
            wh(&mut s, node + 0xC, h);
            for (j, x) in (0..).zip([ONE[0], ONE[1], ONE[2], [5.0, -8.0, over]]) {
                put3(&mut s, node + 0x1C + 0xC * j, narrow(x));
            }
            wr(&mut s, POD + 0xEC + 4 * (i / 3) as u32, 1);
        }
        args(&mut s, &[sext(POD)]);
        let after = run("func_80044668", misc::func_80044668, &s).unwrap();
        assert_eq!(f64::from(rf(&after, POD + 0xB7C)), over);
        for i in 0..18 {
            let at = shadow_node(i) + 4;
            assert_eq!(word(&after, at), if shown { word(&s, at) | 3 } else { word(&s, at) & !3 }, "{over} {i}");
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    #[test]
    fn func_80044668(seed: u64, none in prop::bool::weighted(0.05)) {
        let world = a_world(seed, false);
        let r = &mut Rng::new(seed ^ 0x4668);
        let mut s = state(seed);
        world.put(&mut s);
        a_pod(&mut s, seed);
        s.randomise_memory(seed ^ 0x4669, PATHS, 0x4000);
        put_paths(&mut s, r, &[0x104, 0x224, 0x344]);
        let there = put_parts(&mut s, r, if none { 0 } else { node_at(0) });
        let met = put_shadows(&mut s, r, &world, none);
        wr(&mut s, ALL_FACES, pick(r, 2));
        args(&mut s, &[sext(POD)]);
        let after = run("func_80044668", misc::func_80044668, &s)?;
        shadows_told(&s, &after, &there, &met)?;
        if there.contains(&true) {
            prop_assert_eq!(word(&after, ALL_FACES), 0);
        }
    }

    #[test]
    fn func_80045144(seed: u64, none in prop::bool::weighted(0.05)) {
        let world = a_world(seed, false);
        let r = &mut Rng::new(seed ^ 0x5144);
        let mut s = state(seed);
        world.put(&mut s);
        a_pod(&mut s, seed);
        s.randomise_memory(seed ^ 0x4669, PATHS, 0x4000);
        // The sound slots, a sound's globals.
        s.randomise_memory(seed ^ 0x2038, 0x800D_2038, 0x100);
        s.randomise_memory(seed ^ 0xB77C, 0x8009_B77C, 4);
        s.randomise_memory(seed ^ 0x3684, 0x8011_3684, 8);
        s.randomise_memory(seed ^ 0x0BE8, 0x8012_0BE8, 4);
        put_paths(&mut s, r, &[0x104, 0x224, 0x344, 0x464, 0x584, 0x6A4, 0x7C4, 0x8E4, 0xA04]);
        let there = put_parts(&mut s, r, if none { 0 } else { node_at(0) });
        let met = put_shadows(&mut s, r, &world, none);
        // The nodes of the pod: its own, the size's, the other's, the one shown.
        const OWN: u32 = 0x8033_0400;
        s.randomise_memory(seed ^ 0x4670, OWN, 0x200);
        let mut m = [ONE; 4];
        for (k, off) in (0..).zip([0xB24, 0xCC, 0xD0, 0xC8]) {
            let node = OWN + 0x60 * k;
            let there = !chance(r, 25);
            wr(&mut s, POD + off, if there { node } else { 0 });
            let size = between(r, 0.5, 2.0);
            let x = a_matrix(r, size);
            for j in 0..4 {
                put3(&mut s, node + 0x1C + 0xC * j, narrow(x[j as usize]));
            }
            if there {
                m[k as usize] = x;
            }
        }
        let with = chance(r, 50);
        wr(&mut s, POD + 0x50, if with { 1 << pick(r, 32) } else { 0 });
        let mat = a_matrix(r, 1.0);
        for j in 0..4u32 {
            put3(&mut s, POD + 0x84 + 0x10 * j, narrow(mat[j as usize]));
            wf(&mut s, POD + 0x84 + 0x10 * j + 0xC, if j == 3 { 1.0 } else { 0.0 });
        }
        args(&mut s, &[sext(POD)]);
        let after = run("func_80045144", misc::func_80045144, &s)?;
        shadows_told(&s, &after, &there, &met)?;
        // The pod's matrix: lying down, its place as large as the other's first row is long.
        let [a, size, other, _] = m;
        let lying = [a[0], by(a[2], -1.0), a[1], by(a[3], long(size[0]))];
        let want = inside(&lying, if with { &mat } else { &other });
        for j in 0..4u32 {
            prop_assert!(close(wide(row(&after, POD + 0xB28 + 0x10 * j)), want[j as usize], 0.01), "{} {:?} {:?}", j, row(&after, POD + 0xB28 + 0x10 * j), want);
        }
        let shown = word(&s, POD + 0xC8);
        if shown != 0 {
            for j in 0..4u32 {
                prop_assert_eq!(row(&after, shown + 0x1C + 0xC * j), narrow(mat[j as usize]));
            }
        }
    }
}

// ---- func_800703A0, func_8007F098: along the spline ----

const SPLINE: u32 = 0x8035_8000;
const WALKED: u32 = 0x8035_9000;
const MAT: u32 = 0x8033_0600;
const N: u32 = 12;

/// A spline of `N` points and a walker on it, its place now above one of the faces (or anywhere).
fn put_walker(s: &mut State, r: &mut Rng, walker: u32, faces: &[Face], over: [f64; 2], place: impl Fn(&State) -> V3) {
    s.randomise_memory(r.next_u64(), SPLINE, 0x2000);
    wh(s, SPLINE, pick(r, 3) as u16);
    wr(s, SPLINE + 4, N);
    wr(s, SPLINE + 0xC, WALKED);
    for i in 0..N {
        let a = WALKED + 0x54 * i;
        wh(s, a, pick(r, 3) as u16);
        wh(s, a + 2, pick(r, 4) as u16);
        for k in 0..6 {
            wh(s, a + 4 + 2 * k, pick(r, N) as u16);
        }
        for k in 0..12 {
            wf(s, a + 0x10 + 4 * k, between(r, -100.0, 100.0) as f32);
        }
    }
    wr(s, walker, SPLINE);
    wf(s, walker + 4, if chance(r, 30) { 0.0 } else { between(r, -40.0, 40.0) as f32 });
    wf(s, walker + 8, between(r, 0.0, 1.0) as f32);
    for k in 0..4 {
        wr(s, walker + 0x10 + 4 * k, pick(r, N));
    }
    (wr(s, walker + 0x20, pick(r, 2)), wr(s, walker + 0x24, pick(r, 2)));
    (wr(s, walker + 0x28, pick(r, 4)), wr(s, walker + 0x2C, 0));
    s.rdram.mem().write_f64(game::misc::FRAME_TIME, between(r, 0.0, 0.05));
    if faces.is_empty() || chance(r, 15) {
        return;
    }
    let f = &faces[pick(r, faces.len() as u32) as usize];
    let (a, b) = (between(r, 0.05, 0.45), between(r, 0.05, 0.45));
    let to = add(add(add(by(f.p[0], a), by(f.p[1], b)), by(f.p[2], 1.0 - a - b)), [0.0, 0.0, between(r, over[0], over[1])]);
    // All of the spline that much further.
    let far = sub(to, place(s));
    for i in 0..N {
        for k in 0..4 {
            let a = WALKED + 0x54 * i + 0x10 + 0xC * k;
            let x = add(wide(row(s, a)), far);
            put3(s, a, narrow(x));
        }
    }
}

/// The matrix a little further for the pod's walker; the place 50 along it.
fn matrix(s: &State) -> M34 {
    let mut w = s.clone();
    done(&mut w, &[sext(POD + 0xAC), sext(MAT), bits(1.0)], imports::func_8003B184);
    [0, 1, 2, 3].map(|k| wide(row(&w, MAT + 0x10 * k)))
}

fn ahead(s: &State) -> V3 {
    let m = matrix(s);
    add(m[3], by(m[0], 50.0))
}

/// Ground just where the ray starts (1000 above the place ahead) is met.
#[test]
fn func_800703A0_start() {
    let r = &mut Rng::new(12);
    let mut s = state(12);
    a_pod(&mut s, 12);
    put_walker(&mut s, r, POD + 0xAC, &[], [0.0; 2], ahead);
    let mut w = s.clone();
    done(&mut w, &[sext(POD + 0xAC), sext(MAT), bits(1.0)], imports::func_8003B184);
    done(&mut w, &[sext(TO), sext(MAT + 0x30), bits(50.0), sext(MAT)], imports::func_800155EC);
    let [x, y, z] = row(&w, TO);
    let from = [x, y, z + 1000.0];
    let world = floor(0xD064, [ONE[0], ONE[1], ONE[2], wide(from)]);
    world.put(&mut s);
    wr(&mut s, POD + 0x13C, node_at(0));
    wr(&mut s, ALL_FACES, 1);
    args(&mut s, &[sext(HERE), sext(POD)]);
    let after = run("func_800703A0", misc::func_800703A0, &s).unwrap();
    assert_eq!(rf(&after, TRACKED), 0.0);
    assert_eq!(row(&after, HERE), [from[0], from[1], from[2] + 20.0]);
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1024))]

    #[test]
    fn func_800703A0(seed: u64, (all, none) in (any::<bool>(), prop::bool::weighted(0.05))) {
        let world = a_world(seed, false);
        let r = &mut Rng::new(seed ^ 0x3A0);
        let (faces, plain) = if none { (vec![], true) } else { world.faces(all) };
        let mut s = state(seed);
        world.put(&mut s);
        a_pod(&mut s, seed);
        put_walker(&mut s, r, POD + 0xAC, &faces, [-1200.0, 700.0], ahead);
        wr(&mut s, POD + 0x13C, if none { 0 } else { node_at(0) });
        wr(&mut s, ALL_FACES, u32::from(all));
        args(&mut s, &[sext(HERE), sext(POD)]);
        let after = run("func_800703A0", misc::func_800703A0, &s)?;
        let to = wide(row(&after, HERE));
        let ray = Ray { from: add(ahead(&s), [0.0, 0.0, 1000.0]), way: [0.0, 0.0, -1.0], long: f64::from(rf(&s, 0x800A_D800)) };
        if let (true, Some(met)) = (plain, nearest(&faces, &ray)) {
            let want = met.map_or(matrix(&s)[3], |m| add(m.at, [0.0, 0.0, 20.0]));
            prop_assert!(close(to, want, 0.1), "{:?} {:?}", to, want);
        }
    }

    #[test]
    fn func_8007F098(seed: u64, (step, none) in (prop_oneof![Just(1.0f32), Just(2.0), Just(4.0), 0.3f32..6.0], prop::bool::weighted(0.05))) {
        const WALKER: u32 = POD + 0x40;
        const PLACES: u32 = 0x8033_0800;
        const TABLE: u32 = 0x8011_DCF8;
        let world = a_world(seed, false);
        let r = &mut Rng::new(seed ^ 0xF098);
        let (faces, plain) = if none { (vec![], true) } else { world.faces(true) };
        let mut s = state(seed);
        world.put(&mut s);
        a_pod(&mut s, seed);
        let moved = |s: &State| {
            let mut w = s.clone();
            done(&mut w, &[sext(WALKER), sext(MAT)], imports::func_8003B02C);
            (wide(row(&w, MAT + 0x30)), w)
        };
        put_walker(&mut s, r, WALKER, &faces, [-600.0, 600.0], |s| moved(s).0);
        s.randomise_memory(seed ^ 0xDCF8, TABLE - 0x10, 0x200);
        for k in 0..0x200 {
            wh(&mut s, PLACES + 2 * k, (pick(r, 3) as u16).wrapping_sub(1));
        }
        wr(&mut s, ALL_FACES, pick(r, 2));
        args(&mut s, &[sext(WALKER), bits(step), if none { 0 } else { sext(node_at(0)) }, sext(PLACES)]);
        let after = run("func_8007F098", misc::func_8007F098, &s)?;
        prop_assert_eq!(word(&after, ALL_FACES), 0);
        let (from, mut w) = moved(&s);
        let (point, _) = done(&mut w, &[sext(WALKER), 0], imports::func_8003A568);
        let along = (point as u32 as i32 as f32 + rf(&w, WALKER + 8)) * step;
        let place = along as i32;
        let at = (TABLE as i32 + 4 * place) as u32;
        let mesh = word(&after, at);
        let ray = |z: f64| nearest(&faces, &Ray { from, way: [0.0, 0.0, z], long: f64::from(rf(&s, 0x800A_DC50)) });
        let met = || Some(match ray(-1.0)? { None => ray(1.0)?, m => m });
        if let (true, Some(met)) = (plain, met()) {
            prop_assert_eq!(mesh, met.map_or(0, |m| mesh_at(m.mesh)));
        }
        // What is noted for the mesh, by hand.
        let mut want = s.clone();
        let nothing = [at, 0x800A_E8B0];
        if mesh != 0 {
            let noted = half(&s, mesh + 0x3C) as i16;
            if noted == 0 {
                wh(&mut want, mesh + 0x3C, place as u16);
            } else {
                let first = (f32::from(noted) / step) as i32;
                let kept = |k: i32| half(&s, (PLACES as i32 + 2 * k) as u32);
                if kept(first) != kept(point as i32) {
                    let made = word(&s, mesh + 4);
                    if made == 0 {
                        wr(&mut want, mesh + 4, 0x800A_6708);
                    } else {
                        let h = half(&s, made);
                        wh(&mut want, made, h | 8);
                    }
                }
            }
        }
        for a in (MESHES..MESHES + 0x4000).step_by(4) {
            prop_assert_eq!(word(&after, a), word(&want, a), "{:#X}", a);
        }
        for a in (TABLE - 0x10..TABLE + 0x1F0).step_by(4).filter(|a| !nothing.contains(a)) {
            prop_assert_eq!(word(&after, a), word(&s, a), "{:#X}", a);
        }
    }
}
