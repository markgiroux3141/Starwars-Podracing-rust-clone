//! The closest point on a triangle (func_80081FB0, game::math) and a
//! camera's perspective matrix (func_80085FB0, game::misc). Recompiled C vs
//! Rust with the callees as C. The models replay the callees' C on a copy
//! of the state in the same order with the same arguments (stack arguments
//! stored first, and the s registers and f20 the ports hold), adding the
//! functions' own arithmetic, loads and stores; whole RDRAM (and the
//! registers `compare` checks) is compared.

// Tests are named after the functions (func_80081FB0), capitals included.
#![allow(non_snake_case)]

use difftest::rom::baserom;
use difftest::{compare, Rng, State};
use game::imports;
use game::{math, misc};
use game::recomp::{reg::*, RecompFn};
use proptest::prelude::*;

const SP_AT: u32 = 0x803F_0000;

fn run(name: &str, port: RecompFn, s: &State) -> Result<State, TestCaseError> {
    compare(name, port, s).map_err(|d| TestCaseError::fail(d.to_string()))
}

fn word(s: &State, a: u32) -> u32 {
    s.rdram.as_words()[((a - 0x8000_0000) / 4) as usize]
}

fn sext(v: u32) -> u64 {
    v as i32 as i64 as u64
}

/// The game's data segment (`0x80098000..0x800AE8B0`) as the ROM image has
/// it: the functions and their callees read constants from there.
fn load_data(s: &mut State) {
    let rom = baserom();
    let mut m = s.rdram.mem();
    for va in (0x8009_8000u32..0x800A_E8B0).step_by(4) {
        let o = (va - 0x8000_0400 + 0x1000) as usize;
        m.write_u32(va, u32::from_be_bytes(rom[o..o + 4].try_into().unwrap()));
    }
}

fn same_memory(after: &State, want: &State) -> Result<(), TestCaseError> {
    let (a, w) = (after.rdram.as_words(), want.rdram.as_words());
    if a == w {
        return Ok(());
    }
    if let Some(i) = (0..a.len()).find(|&i| a[i] != w[i]) {
        return Err(TestCaseError::fail(format!("word {:#010X}: {:#010X}, model {:#010X}", 0x8000_0000 + 4 * i as u32, a[i], w[i])));
    }
    Ok(())
}

fn wr(s: &mut State, a: u32, v: u32) {
    s.rdram.mem().write_u32(a, v);
}

fn rf(s: &State, a: u32) -> f32 {
    f32::from_bits(word(s, a))
}

fn wf(s: &mut State, a: u32, v: f32) {
    wr(s, a, v.to_bits());
}

/// Runs a callee's C on `w` with `sp` at `SP_AT - frame` and `args` set;
/// returns `v0`.
fn call_c(w: &mut State, frame: u32, args: &[(usize, u64)], f: RecompFn) -> u64 {
    for &(r, v) in args {
        w.ctx.gpr[r] = v;
    }
    w.ctx.gpr[SP] = sext(SP_AT - frame);
    w.run(f);
    w.ctx.gpr[V0]
}

fn saves(w: &mut State, s: &State, frame: u32, regs: &[(u32, usize)]) {
    for &(off, r) in regs {
        wr(w, SP_AT - frame + off, s.ctx.gpr[r] as u32);
    }
}

fn state(seed: u64) -> State {
    let mut s = State::new();
    s.randomise_registers(seed);
    s.ctx.gpr[SP] = sext(SP_AT);
    load_data(&mut s);
    s.randomise_memory(seed ^ 0x5717, SP_AT - 0x400, 0x420);
    s
}

fn v3(s: &State, a: u32) -> [f32; 3] {
    [0, 1, 2].map(|k| rf(s, a + 4 * k))
}

fn put3(s: &mut State, a: u32, v: [f32; 3]) {
    for k in 0..3 {
        wf(s, a + 4 * k as u32, v[k]);
    }
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

/// `z^2 + (x^2 + y^2)`, not fused.
fn square(v: [f32; 3]) -> f32 {
    v[2] * v[2] + (v[0] * v[0] + v[1] * v[1])
}

/// The ROM's word at `va` (data segment), read from baserom.z64.
fn rom_word(va: u32) -> u32 {
    let rom = baserom();
    let o = (va - 0x8000_0400 + 0x1000) as usize;
    u32::from_be_bytes(rom[o..o + 4].try_into().unwrap())
}

// ---- func_80081FB0: the closest point on a triangle ----

const P: u32 = 0x8030_0000;
const TRI: [u32; 3] = [0x8030_0020, 0x8030_0040, 0x8030_0060];
const OUT: u32 = 0x8030_0080;
const NORMAL: u32 = 0x8030_00A0;

#[derive(Clone, Debug)]
struct Closest {
    seed: u64,
    p: [f32; 3],
    tri: [[f32; 3]; 3],
    radius: f32,
    /// Where `out` goes: apart, over `p`, over a corner, over `n`.
    out: u32,
}

#[derive(Default, Debug)]
struct Seen {
    behind: u32,
    front: u32,
    far: u32,
    inside: u32,
    /// The edge the nearest point came from.
    edge: [u32; 3],
}

fn put_closest(c: &Closest) -> State {
    let mut s = state(c.seed);
    s.randomise_memory(c.seed ^ 0x33, P, 0x100);
    put3(&mut s, P, c.p);
    for (at, v) in TRI.into_iter().zip(c.tri) {
        put3(&mut s, at, v);
    }
    for (r, v) in [(A0, P), (A1, TRI[0]), (A2, TRI[1]), (A3, TRI[2])] {
        s.ctx.gpr[r] = sext(v);
    }
    wf(&mut s, SP_AT + 0x10, c.radius);
    wr(&mut s, SP_AT + 0x14, c.out);
    wr(&mut s, SP_AT + 0x18, NORMAL);
    s
}

/// The state after, and `f0`.
fn closest_model(s: &State, out: u32, seen: &mut Seen) -> (State, f32) {
    let mut w = s.clone();
    let fr = SP_AT - 0xB8;
    let [a, b, c] = TRI;
    saves(&mut w, s, 0xB8, &[(0x44, RA), (0x40, S4), (0x3C, S3), (0x38, S2), (0x34, S1), (0x30, S0)]);
    let f20 = s.ctx.fpr[20].u64;
    wr(&mut w, fr + 0x28, (f20 >> 32) as u32);
    wr(&mut w, fr + 0x2C, f20 as u32);
    for (r, v) in [(S1, a), (S2, P), (S3, b), (S4, c)] {
        w.ctx.gpr[r] = sext(v);
    }
    let plane = fr + 0x6C;
    call_c(&mut w, 0xB8, &[(A0, sext(plane)), (A1, sext(a)), (A2, sext(b)), (A3, sext(c))], imports::func_800179EC);
    let d = sub(v3(&w, P), v3(&w, a));
    put3(&mut w, fr + 0x88, d);
    let n = v3(&w, plane);
    let side = n[2] * d[2] + (d[0] * n[0] + d[1] * n[1]);
    let behind = side < 0.0;
    *(if behind { &mut seen.behind } else { &mut seen.front }) += 1;
    wr(&mut w, fr + 0x60, u32::from(behind));
    w.ctx.gpr[S0] = sext(out);
    call_c(&mut w, 0xB8, &[(A0, sext(plane)), (A1, sext(P)), (A2, sext(out))], imports::func_800819A4);
    let mut near = square(sub(v3(&w, P), v3(&w, out)));
    let radius = rf(&w, SP_AT + 0x10);
    if 0.0 < radius && radius < near {
        seen.far += 1;
        return (w, -1.0);
    }
    let edges = [fr + 0xAC, fr + 0xA0, fr + 0x94];
    for (e, (to, from)) in edges.into_iter().zip([(b, a), (c, b), (a, c)]) {
        let v = sub(v3(&w, to), v3(&w, from));
        put3(&mut w, e, v);
    }
    for (k, e) in edges.into_iter().enumerate() {
        wr(&mut w, fr + 0x10 + 4 * k as u32, e);
    }
    w.ctx.fpr[20].set_fl(near);
    let inside = call_c(&mut w, 0xB8, &[(A0, sext(out)), (A1, sext(a)), (A2, sext(b)), (A3, sext(c))], imports::func_80081BE8);
    if inside != 0 {
        seen.inside += 1;
    } else {
        for (e, (from, to)) in edges.into_iter().zip([(a, b), (b, c), (c, a)]) {
            call_c(&mut w, 0xB8, &[(A0, sext(out)), (A1, sext(from)), (A2, sext(to)), (A3, sext(e))], imports::func_80081A2C);
        }
        let mut from = 0;
        let u = v3(&w, edges[0]);
        near = square(sub(v3(&w, P), u));
        put3(&mut w, out, u);
        // p is read again after each time out is stored.
        let mut p = v3(&w, P);
        let v = v3(&w, edges[1]);
        let e = sub(p, v);
        wf(&mut w, fr + 0x48, e[1]);
        if square(e) < near {
            from = 1;
            near = square(e);
            put3(&mut w, out, v);
            p = v3(&w, P);
        }
        for (off, k) in [(0x54u32, 2), (0x58, 1), (0x5C, 0)] {
            wf(&mut w, fr + off, p[k]);
        }
        let v = v3(&w, edges[2]);
        if square(sub(p, v)) < near {
            from = 2;
            near = square(sub(p, v));
            put3(&mut w, out, v);
        }
        seen.edge[from] += 1;
    }
    let n = v3(&w, plane);
    put3(&mut w, NORMAL, if behind { n.map(|x| -x) } else { n });
    (w, near)
}

fn closest_case(c: &Closest, seen: &mut Seen) -> Result<State, TestCaseError> {
    let s = put_closest(c);
    let (want, f0) = closest_model(&s, c.out, seen);
    let after = run("func_80081FB0", math::func_80081FB0, &s)?;
    same_memory(&after, &want)?;
    prop_assert_eq!(after.ctx.fpr[0].fl().to_bits(), f0.to_bits(), "f0");
    Ok(after)
}

fn coordinate() -> BoxedStrategy<f32> {
    prop_oneof![2 => (-4i32..=4).prop_map(|n| n as f32), 3 => -10.0f32..10.0, 1 => -3000.0f32..3000.0].boxed()
}

fn closest() -> BoxedStrategy<Closest> {
    let v = || prop::array::uniform3(coordinate());
    (
        any::<u64>(),
        v(),
        prop::array::uniform3(v()),
        // p anywhere, or a corner mix pushed off the plane: feet inside and
        // near the edges.
        prop_oneof![1 => Just(None), 3 => (-0.5f32..1.5, -0.5f32..1.5, prop::array::uniform3(-3.0f32..3.0)).prop_map(Some)],
        prop_oneof![2 => Just(0.0f32), 1 => Just(-0.0f32), 1 => Just(-1.0f32), 2 => 0.0f32..50.0, 1 => 0.0f32..1.0e7],
        prop::sample::select(vec![OUT, OUT, OUT, P, TRI[0], TRI[1], TRI[2], NORMAL]),
        prop_oneof![8 => Just(false), 1 => Just(true)],
    )
        .prop_map(|(seed, mut p, mut tri, mix, radius, out, degenerate)| {
            if degenerate {
                tri[2] = tri[1];
            }
            if let Some((s, t, off)) = mix {
                for k in 0..3 {
                    p[k] = tri[0][k] + (tri[1][k] - tri[0][k]) * s + (tri[2][k] - tri[0][k]) * t + off[k];
                }
            }
            Closest { seed, p, tri, radius, out }
        })
        .boxed()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1024))]

    /// Triangles of small exact, ordinary and large coordinates (some
    /// degenerate), points around them, limits on both sides of the
    /// distance, `out` over the point, a corner or the normal.
    #[test]
    fn func_80081FB0(c in closest()) {
        closest_case(&c, &mut Seen::default())?;
    }
}

const FLAT: [[f32; 3]; 3] = [[0.0, 0.0, 0.0], [4.0, 0.0, 0.0], [0.0, 4.0, 0.0]];

fn flat(p: [f32; 3], radius: f32) -> Closest {
    Closest { seed: 1, p, tri: FLAT, radius, out: OUT }
}

/// Each branch by hand on a flat triangle: the results are known.
#[test]
fn func_80081FB0_known() {
    // p, the limit, then f0, the nearest point and the normal's z.
    let cases: [([f32; 3], f32, f32, [f32; 3], f32); 9] = [
        ([1.0, 1.0, 2.0], 0.0, 4.0, [1.0, 1.0, 0.0], 1.0),
        ([1.0, 1.0, -2.0], 0.0, 4.0, [1.0, 1.0, 0.0], -1.0),
        ([1.0, 1.0, 0.0], 0.0, 0.0, [1.0, 1.0, 0.0], 1.0),
        ([1.0, 1.0, 2.0], 4.0, 4.0, [1.0, 1.0, 0.0], 1.0),
        ([2.0, -3.0, 0.0], 0.0, 9.0, [2.0, 0.0, 0.0], 1.0),
        ([4.0, 4.0, 0.0], 0.0, 8.0, [2.0, 2.0, 0.0], 1.0),
        ([-3.0, 2.0, 0.0], 0.0, 9.0, [0.0, 2.0, 0.0], 1.0),
        ([-3.0, -4.0, 0.0], 0.0, 25.0, [0.0, 0.0, 0.0], 1.0),
        ([2.0, -3.0, 1.0], 2.0, 10.0, [2.0, 0.0, 0.0], 1.0),
    ];
    let mut seen = Seen::default();
    for (p, radius, d, near, nz) in cases {
        let after = closest_case(&flat(p, radius), &mut seen).unwrap();
        assert_eq!((after.ctx.fpr[0].fl(), v3(&after, OUT), rf(&after, NORMAL + 8)), (d, near, nz), "{p:?}");
    }
    assert!(seen.behind == 1 && seen.inside == 4 && seen.edge[0] >= 2 && seen.edge[1] == 1 && seen.edge[2] >= 1, "{seen:?}");
    // Just past the limit: -1, the foot in `out`, the normal as it was.
    let c = flat([1.0, 1.0, 2.0], f32::from_bits(4.0f32.to_bits() - 1));
    let before = v3(&put_closest(&c), NORMAL).map(f32::to_bits);
    let after = closest_case(&c, &mut seen).unwrap();
    assert_eq!((after.ctx.fpr[0].fl(), v3(&after, OUT), seen.far), (-1.0, [1.0, 1.0, 0.0], 1));
    assert_eq!(v3(&after, NORMAL).map(f32::to_bits), before);
}

/// Two edges at the same distance from `p` but at different points: a foot
/// has one nearest point, but with `out` over `p` the first edge's point is
/// stored there and the second edge measured from it. The first is kept.
/// (`p` is the origin: with that aliasing the foot comes out as 0 anyway,
/// func_800819A4 storing before it reads `p` again.)
#[test]
fn func_80081FB0_tie() {
    let mut seen = Seen::default();
    let tri = [[2.0, -2.0, 0.0], [2.0, 2.0, 0.0], [6.0, 2.0, 0.0]];
    let c = Closest { seed: 1, p: [0.0; 3], tri, radius: 0.0, out: P };
    let after = closest_case(&c, &mut seen).unwrap();
    // (2, 0, 0) is 2 from p; (2, 2, 0), the second edge's, 2 from that.
    assert_eq!((after.ctx.fpr[0].fl(), v3(&after, P), seen.edge), (4.0, [2.0, 0.0, 0.0], [1, 0, 0]));
}

/// Points within rounding of the plane where a fused sum would put them on
/// the other side: the normal's sign shows it. `a` is the origin, so `p -
/// a` is `p` exactly.
#[test]
fn func_80081FB0_separators() {
    let mut rng = Rng::new(0x81FB);
    let mut unit = move || (rng.next_u32() as f64 / 4_294_967_296.0 * 2.0 - 1.0) as f32;
    let mut found = [0u32; 3];
    let mut w = state(3);
    let mut seen = Seen::default();
    'search: for _ in 0..2000 {
        let tri = [[0.0; 3], [unit(), unit(), unit()], [unit(), unit(), unit()]];
        for (at, v) in TRI.into_iter().zip(tri) {
            put3(&mut w, at, v);
        }
        call_c(&mut w, 0xB8, &[(A0, sext(OUT)), (A1, sext(TRI[0])), (A2, sext(TRI[1])), (A3, sext(TRI[2]))], imports::func_800179EC);
        let n = v3(&w, OUT);
        if n[2].abs() < 0.1 {
            continue;
        }
        for _ in 0..200 {
            let (x, y) = (unit(), unit());
            let z = -(x * n[0] + y * n[1]) / n[2];
            let plain = n[2] * z + (x * n[0] + y * n[1]) < 0.0;
            let fused = [
                n[2] * z + x.mul_add(n[0], y * n[1]) < 0.0,
                n[2] * z + y.mul_add(n[1], x * n[0]) < 0.0,
                n[2].mul_add(z, x * n[0] + y * n[1]) < 0.0,
            ];
            for k in 0..3 {
                if fused[k] != plain && found[k] < 3 {
                    found[k] += 1;
                    closest_case(&Closest { seed: 2, p: [x, y, z], tri, radius: 0.0, out: OUT }, &mut seen).unwrap();
                }
            }
            if found == [3; 3] {
                break 'search;
            }
        }
    }
    assert_eq!(found, [3; 3]);
}

// ---- func_80085FB0: the perspective matrix ----

const CAMERA: u32 = 0x8030_1000;
const NARROW: u32 = 0x800A_DD64;

#[derive(Clone, Debug)]
struct Camera {
    seed: u64,
    corners: [i32; 4],
    fov: f32,
    aspect: f32,
    near: f32,
    far: f32,
    scale: (f32, f32),
}

fn put_camera(c: &Camera) -> State {
    let mut s = state(c.seed);
    s.randomise_memory(c.seed ^ 0x44, CAMERA, 0x200);
    for (k, v) in c.corners.into_iter().enumerate() {
        wr(&mut s, CAMERA + 0x20 + 4 * k as u32, v as u32);
    }
    for (off, v) in [(0x134, c.fov), (0x138, c.aspect), (0x140, c.near), (0x144, c.far), (0x148, c.scale.0), (0x150, c.scale.1)] {
        wf(&mut s, CAMERA + off, v);
    }
    s.ctx.gpr[A0] = sext(CAMERA);
    s
}

/// `f(f12, f14)` run as C; `f0`.
fn call_f(w: &mut State, f12: f32, f14: Option<f32>, f: RecompFn) -> f32 {
    w.ctx.fpr[12].set_fl(f12);
    if let Some(x) = f14 {
        w.ctx.fpr[14].set_fl(x);
    }
    call_c(w, 0x68, &[], f);
    w.ctx.fpr[0].fl()
}

/// None outside the domain (a NaN); else the state and whether the angle
/// was the fixed one.
fn camera_model(s: &State) -> Option<(State, bool)> {
    let mut w = s.clone();
    let fr = SP_AT - 0x68;
    let at = |off: u32| CAMERA + off;
    saves(&mut w, s, 0x68, &[(0x24, RA), (0x20, S0)]);
    let f20 = s.ctx.fpr[20].u64;
    wr(&mut w, fr + 0x18, (f20 >> 32) as u32);
    wr(&mut w, fr + 0x1C, f20 as u32);
    let [x0, y0, x1, y1] = [0x20, 0x24, 0x28, 0x2C].map(|o| word(&w, at(o)) as i32);
    let (width, height) = (x1.wrapping_sub(x0) as f32, y1.wrapping_sub(y0) as f32);
    let q = rf(&w, at(0x138)) * width / height;
    if q.is_nan() {
        return None;
    }
    wf(&mut w, fr + 0x50, q);
    w.ctx.gpr[S0] = sext(CAMERA);
    let narrow = q < rf(&w, NARROW);
    let v = if narrow {
        3.0
    } else {
        let half = rf(&w, at(0x134)) * 0.5;
        let t = call_f(&mut w, half, None, imports::func_80014D20);
        if t.is_nan() || (t.is_infinite() && q.is_infinite()) {
            return None;
        }
        call_f(&mut w, t, Some(q), imports::func_80014F54) * 2.0
    };
    let (near, far) = (rf(&w, at(0x140)), rf(&w, at(0x144)));
    w.ctx.fpr[20].set_fl(near);
    wf(&mut w, fr + 0x44, far);
    let y = call_f(&mut w, v * 0.5, None, imports::func_80014D20) * near;
    let x = y * q;
    let bad = |v: f32| v == 0.0 || !(v + v).is_finite();
    let (sum, depth) = (far + near, far - near);
    let shift = -2.0 * far * near;
    if bad(x) || bad(y) || !sum.is_finite() || !shift.is_finite() || (depth == 0.0 && (sum == 0.0 || shift == 0.0)) {
        return None;
    }
    let row2 = [(x + -x) / (x - -x), (y + -y) / (y - -y)];
    for (off, v) in [(0x40, x), (0x3C, y), (0x38, -x), (0x34, -y), (0x30, row2[0]), (0x2C, row2[1])] {
        wf(&mut w, fr + off, v);
    }
    let matrix = [
        [(near + near) / (x - -x), 0.0, 0.0, 0.0],
        [0.0, (near + near) / (y - -y), 0.0, 0.0],
        [row2[0], row2[1], -(sum / depth), -1.0],
        [0.0, 0.0, shift / depth, 0.0],
    ];
    for (k, v) in matrix.concat().into_iter().enumerate() {
        wf(&mut w, at(0xF0 + 4 * k as u32), v);
    }
    call_c(&mut w, 0x68, &[(A0, sext(CAMERA))], imports::func_80085F78);
    Some((w, narrow))
}

fn camera_case(c: &Camera) -> Result<Option<bool>, TestCaseError> {
    let s = put_camera(c);
    let Some((want, narrow)) = camera_model(&s) else {
        return Ok(None);
    };
    let after = run("func_80085FB0", misc::func_80085FB0, &s)?;
    same_memory(&after, &want)?;
    Ok(Some(narrow))
}

fn camera() -> BoxedStrategy<Camera> {
    let edge = || prop_oneof![4 => 0i32..640, 1 => any::<i32>()];
    (
        (any::<u64>(), prop::array::uniform4(edge())),
        prop_oneof![4 => 1.0f32..179.0, 1 => prop::sample::select(vec![90.0f32, 45.0, 180.0, 360.0, -60.0])],
        prop_oneof![4 => 0.1f32..4.0, 1 => -2.0f32..0.1, 1 => 0.0f32..0.01],
        prop_oneof![4 => 0.1f32..100.0, 1 => -10.0f32..10.0],
        prop_oneof![4 => 100.0f32..20000.0, 1 => -10.0f32..10.0],
        (0.1f32..10.0, 0.1f32..10.0),
    )
        .prop_map(|((seed, corners), fov, aspect, near, far, scale)| Camera { seed, corners, fov, aspect, near, far, scale })
        .boxed()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// Screen rectangles of both orientations (and any words), angles
    /// around the circle, aspects around the narrow limit, near and far
    /// planes of any order.
    #[test]
    fn func_80085FB0(c in camera()) {
        prop_assume!(camera_case(&c)?.is_some());
    }
}

/// The narrow limit: an aspect exactly `K` (from the ROM; equal widths, so
/// the quotient is exact) isn't narrow, the next float below is; and equal
/// near and far planes (infinite depth terms).
#[test]
fn func_80085FB0_ties() {
    let k = f32::from_bits(rom_word(NARROW));
    assert!(k > 0.0);
    let base = Camera { seed: 4, corners: [0, 0, 256, 256], fov: 60.0, aspect: k, near: 5.0, far: 1000.0, scale: (1.0, 2.0) };
    assert_eq!(camera_case(&base).unwrap(), Some(false));
    let below = Camera { aspect: f32::from_bits(k.to_bits() - 1), ..base.clone() };
    assert_eq!(camera_case(&below).unwrap(), Some(true));
    assert_eq!(camera_case(&Camera { far: 5.0, aspect: 1.5, ..base }).unwrap(), Some(false));
}
