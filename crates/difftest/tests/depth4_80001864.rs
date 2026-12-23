//! The collision query's centre against a triangle (func_80001864,
//! game::collide). Recompiled C vs
//! Rust with the callees as C. The models replay the callees' C on a copy
//! of the state in the same order with the same arguments (and the s registers
//! the port holds), adding the functions' own loads and stores; whole RDRAM
//! (and the registers `compare` checks) is compared.
//! The clipped triangle's own model (depth3_80000E94.rs) says which states its
//! C can run (no NaN operand).

// Tests are named after the functions (func_80001864), capitals included.
#![allow(non_snake_case)]

use difftest::{compare, rom::baserom, State};
use game::collide;
use game::imports;
use game::recomp::{reg::*, RecompFn};
use proptest::prelude::*;

fn run(name: &str, port: RecompFn, s: &State) -> Result<State, TestCaseError> {
    compare(name, port, s).map_err(|d| TestCaseError::fail(d.to_string()))
}

fn word(s: &State, a: u32) -> u32 {
    s.rdram.as_words()[((a - 0x8000_0000) / 4) as usize]
}

fn sext(v: u32) -> u64 {
    v as i32 as i64 as u64
}

const SP_AT: u32 = 0x803F_0000;

/// The game's data segment (`0x80098000..0x800AE8B0`) as the ROM image has
/// it: the test background is random, and the callees read constants from
/// there.
fn load_data(s: &mut State) {
    let rom = baserom();
    let mut m = s.rdram.mem();
    for va in (0x8009_8000u32..0x800A_E8B0).step_by(4) {
        let o = (va - 0x8000_0400 + 0x1000) as usize;
        m.write_u32(va, u32::from_be_bytes(rom[o..o + 4].try_into().unwrap()));
    }
}

fn state(seed: u64) -> State {
    let mut s = State::new();
    s.randomise_registers(seed);
    s.ctx.gpr[SP] = sext(SP_AT);
    if seed & 1 != 0 {
        // A non-canonical `ra`: the frame's `sw`/`lw` gives back the
        // sign-extended low word.
        s.ctx.gpr[RA] ^= 0x5A5A_0000_0000_0000;
    }
    load_data(&mut s);
    // The query and TRACKED, the frames and the stack arguments.
    s.randomise_memory(seed ^ 0x51, TRACKED, 0x3D0);
    s.randomise_memory(seed ^ 0x52, SP_AT - 0x400, 0x440);
    s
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

fn wh(s: &mut State, a: u32, v: u16) {
    s.rdram.mem().write_u16(a, v);
}

fn wf(s: &mut State, a: u32, v: f32) {
    wr(s, a, v.to_bits());
}

fn rf(s: &State, a: u32) -> f32 {
    f32::from_bits(word(s, a))
}

fn v3(s: &State, a: u32) -> [f32; 3] {
    [0, 1, 2].map(|k| rf(s, a + 4 * k))
}

fn put3(s: &mut State, a: u32, v: [f32; 3]) {
    for (k, x) in v.iter().enumerate() {
        wf(s, a + 4 * k as u32, *x);
    }
}

/// Runs a callee's C on `w` with `sp` at `SP_AT - frame` and `args` set.
fn call_c(w: &mut State, frame: u32, args: &[(usize, u64)], f: RecompFn) {
    for &(r, v) in args {
        w.ctx.gpr[r] = v;
    }
    w.ctx.gpr[SP] = sext(SP_AT - frame);
    w.run(f);
}

fn saves(w: &mut State, s: &State, frame: u32, regs: &[(u32, usize)]) {
    for &(off, r) in regs {
        wr(w, SP_AT - frame + off, s.ctx.gpr[r] as u32);
    }
}

fn ok(x: f32) -> Option<f32> {
    (!x.is_nan()).then_some(x)
}
fn mul(a: f32, b: f32) -> Option<f32> {
    Some(ok(a)? * ok(b)?)
}
fn add(a: f32, b: f32) -> Option<f32> {
    Some(ok(a)? + ok(b)?)
}

// ---- func_80000E94: a point against a triangle clipped to the slab ----

const TRACKED: u32 = 0x800A_E8B0;
/// The query's plane pair (func_80004000): `n`, then `hi`, `lo`.
const QN: u32 = 0x800A_E948;
const QHI: u32 = 0x800A_E954;
const QLO: u32 = 0x800A_E958;
const NORM_K: u32 = 0x800A_87F4;
const PT: [u32; 4] = [0x8030_0000, 0x8030_0100, 0x8030_0200, 0x8030_0300];
const Q: u32 = 0x8030_0400;
const FRAME: u32 = 0xA8;

/// A point's height `n.z*x.z + (x.x*n.x + x.y*n.y)`, in the C's order.
fn height(n: [f32; 3], x: [f32; 3]) -> Option<f32> {
    add(mul(n[2], x[2])?, add(mul(x[0], n[0])?, mul(x[1], n[1])?)?)
}

/// func_80000D80's domain for the line `u v` and the plane `w`: finite
/// values, a direction neither tiny nor near parallel to the planes, so
/// `t` and the point are finite (checked in f64 with a wide margin).
fn line_ok(s: &State, u: u32, v: u32, w: f32) -> Option<()> {
    let n = v3(s, QN).map(f64::from);
    let (u, v) = (v3(s, u).map(f64::from), v3(s, v).map(f64::from));
    if !w.is_finite() || !u.iter().chain(&v).all(|x| x.is_finite()) {
        return None;
    }
    let d = [v[0] - u[0], v[1] - u[1], v[2] - u[2]];
    let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
    let nl = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
    let k = f64::from(rf(s, NORM_K)).abs();
    let dn = n[0] * d[0] + n[1] * d[1] + n[2] * d[2];
    (len > 1.0e-3 + 2.0 * k && dn.abs() > 1.0e-3 * nl * len).then_some(())
}

/// The class of a height: -1 below `lo`, 2 above `hi`, else 0.
fn class(h: f32, lo: f32, hi: f32) -> i32 {
    if h < lo {
        -1
    } else if hi < h {
        2
    } else {
        0
    }
}

fn clip_model(s: &State) -> Option<State> {
    let mut w = s.clone();
    let fr = SP_AT - FRAME;
    let [p, a, b, c] = [A0, A1, A2, A3].map(|r| s.ctx.gpr[r] as u32);
    let (q, t, r) = (word(s, SP_AT + 0x10), word(s, SP_AT + 0x14), word(s, SP_AT + 0x18));
    saves(&mut w, s, FRAME, &[(0x1C, S0), (0x2C, RA), (0x28, S3), (0x24, S2), (0x20, S1), (0xA8, A0)]);
    let n = v3(s, QN);
    let (hi, lo) = (rf(s, QHI), rf(s, QLO));
    (w.ctx.gpr[S0], w.ctx.gpr[S1], w.ctx.gpr[S2], w.ctx.gpr[S3]) = (sext(QN), s.ctx.gpr[A1], s.ctx.gpr[A2], s.ctx.gpr[A3]);
    let hp = height(n, v3(s, p))?;
    if lo < hp && hp < hi {
        w.ctx.fpr[12].set_u32l(t);
        call_c(&mut w, FRAME, &[(A1, sext(q)), (A2, sext(p)), (A3, sext(r))], imports::func_8000097C);
        return Some(w);
    }
    let v = [a, b, c];
    let mut cls = [0i32; 3];
    for k in 0..3 {
        cls[k] = class(height(n, v3(s, v[k]))?, lo, hi);
    }
    for (k, off) in [0x38, 0x34, 0x30].into_iter().enumerate() {
        wr(&mut w, fr + off, word(s, v[k]));
    }
    wf(&mut w, fr + 0xA0, height(n, v3(s, b))?);
    wf(&mut w, fr + 0x9C, height(n, v3(s, c))?);
    // X: func_80000D80(fr + out, v[i], v[j], n, wv); T: func_80000B00(p,
    // x, y, z, q, r).
    let x = |w: &mut State, out: u32, i: usize, j: usize, wv: f32| -> Option<()> {
        line_ok(w, v[i], v[j], wv)?;
        wf(w, fr + 0x10, wv);
        call_c(w, FRAME, &[(A0, sext(fr + out)), (A1, sext(v[i])), (A2, sext(v[j])), (A3, sext(QN))], imports::func_80000D80);
        Some(())
    };
    let tri = |w: &mut State, x: u32, y: u32, z: u32| {
        wr(w, fr + 0x10, q);
        wr(w, fr + 0x14, r);
        call_c(w, FRAME, &[(A0, sext(p)), (A1, sext(x)), (A2, sext(y)), (A3, sext(z))], imports::func_80000B00);
    };
    let sum = cls[0] + cls[1] + cls[2];
    let at = |o: u32| fr + o;
    match sum {
        -2 | 4 | -1 | 2 => {
            let wv = if sum < 0 { lo } else { hi };
            let i = (0..3).find(|&k| if sum == -2 || sum == 4 { cls[k] == 0 } else { cls[k] != 0 }).unwrap();
            let (next, prev) = ((i + 1) % 3, (i + 2) % 3);
            wf(&mut w, fr + 0x54, wv);
            x(&mut w, 0x88, i, next, wv)?;
            x(&mut w, 0x7C, i, prev, wv)?;
            w.ctx.gpr[S0] = sext(q);
            if sum == -2 || sum == 4 {
                tri(&mut w, v[i], at(0x88), at(0x7C));
            } else {
                if i == 2 {
                    w.ctx.gpr[S3] = sext(r);
                }
                tri(&mut w, at(0x88), v[next], at(0x7C));
                tri(&mut w, at(0x7C), v[next], v[prev]);
            }
        }
        1 => {
            let i = (0..3).find(|&k| cls[k] == 0).unwrap();
            let (next, prev) = ((i + 1) % 3, (i + 2) % 3);
            for k in 0..3 {
                wr(&mut w, fr + 0x70 + 4 * k, word(s, v[i] + 4 * k));
            }
            let slot = [0x98, 0x96, 0x9A][i];
            wh(&mut w, fr + slot, cls[next] as u16);
            x(&mut w, 0x88, next, prev, hi)?;
            x(&mut w, 0x58, next, prev, lo)?;
            if cls[next] != 2 {
                x(&mut w, 0x7C, i, prev, hi)?;
                x(&mut w, 0x64, i, next, lo)?;
            } else {
                x(&mut w, 0x7C, i, next, hi)?;
                x(&mut w, 0x64, i, prev, lo)?;
            }
            (w.ctx.gpr[S0], w.ctx.gpr[S3]) = (sext(q), sext(r));
            tri(&mut w, at(0x88), at(0x7C), at(0x70));
            tri(&mut w, at(0x88), at(0x70), at(0x58));
            tri(&mut w, at(0x70), at(0x64), at(0x58));
        }
        0 | 3 => {
            let o = if cls[1] != cls[2] {
                if cls[2] != cls[0] {
                    2
                } else {
                    1
                }
            } else {
                0
            };
            let (next, prev) = ((o + 1) % 3, (o + 2) % 3);
            x(&mut w, 0x88, o, next, hi)?;
            x(&mut w, 0x7C, o, prev, hi)?;
            x(&mut w, 0x70, o, prev, lo)?;
            x(&mut w, 0x64, o, next, lo)?;
            w.ctx.gpr[S0] = sext(q);
            tri(&mut w, at(0x88), at(0x7C), at(0x70));
            tri(&mut w, at(0x88), at(0x70), at(0x64));
        }
        _ => {}
    }
    Some(w)
}

fn coord() -> BoxedStrategy<f32> {
    prop_oneof![
        4 => -500.0f32..500.0,
        1 => (-8i32..=8).prop_map(|n| n as f32),
        1 => Just(-0.0f32),
        1 => -1.0f32..1.0,
    ]
    .boxed()
}

fn coord3() -> BoxedStrategy<[f32; 3]> {
    prop::array::uniform3(coord()).boxed()
}

fn normal() -> BoxedStrategy<[f32; 3]> {
    prop_oneof![
        4 => prop::array::uniform3(-1.0f32..1.0).prop_filter("not short", |n| n.iter().map(|x| x * x).sum::<f32>() > 0.1),
        1 => (0usize..3, any::<bool>(), any::<bool>()).prop_map(|(k, neg, nz)| {
            let z = if nz { -0.0 } else { 0.0 };
            let mut n = [z; 3];
            n[k] = if neg { -1.0 } else { 1.0 };
            n
        }),
        1 => prop::array::uniform3((-3i32..=3).prop_map(|k| k as f32)).prop_filter("nonzero", |n| n.iter().any(|&x| x != 0.0)),
    ]
    .boxed()
}

// ---- func_80001864: the query's centre against a triangle ----

const TRI_FRAME: u32 = 0xB0;
/// The triangle's plane (`n`, `d`).
const PLANE: u32 = 0x8030_0600;
const BACK_FACES: u32 = 0x8009_A27C;
const LIST_ON: u32 = 0x8009_A288;
const LIST_N: u32 = 0x8009_A284;
const LIST: u32 = 0x800A_E978;
const REACH: u32 = 0x800A_E8DC;
const MODE: u32 = 0x800A_E934;
const FOUND: u32 = 0x800A_EC7C;
const BEST: u32 = 0x800A_E8B8;
/// What is being tested and what was hit (words).
const THIS: u32 = 0x800A_E938;
const HIT: u32 = 0x800A_E8D8;

fn sub(a: f32, b: f32) -> Option<f32> {
    Some(ok(a)? - ok(b)?)
}

/// `dz*dz + (dx*dx + dy*dy)` for `d = q - x`.
fn distance(q: [f32; 3], x: [f32; 3]) -> Option<f32> {
    let d = [sub(q[0], x[0])?, sub(q[1], x[1])?, sub(q[2], x[2])?];
    add(mul(d[2], d[2])?, add(mul(d[0], d[0])?, mul(d[1], d[1])?)?)
}

#[derive(Clone, Copy, Default, Debug, PartialEq)]
struct Seen {
    behind: bool,
    /// The foot's distance.
    foot: Option<f32>,
    inside: bool,
    /// The edge whose point was taken.
    edge: usize,
    listed: bool,
    last: Option<f32>,
    clipped: bool,
    best: bool,
}

/// None outside the domain.
fn triangle_model(s: &State) -> Option<(State, Seen)> {
    let mut w = s.clone();
    let mut seen = Seen::default();
    let fr = SP_AT - TRI_FRAME;
    let [n, a, b, c] = [A0, A1, A2, A3].map(|r| s.ctx.gpr[r] as u32);
    let q = word(s, SP_AT + 0x10);
    saves(&mut w, s, TRI_FRAME, &[(0x44, RA), (0x40, S4), (0x3C, S3), (0x38, S2), (0x34, S1), (0x30, S0)]);
    wr(&mut w, fr + 0x28, (s.ctx.fpr[20].u64 >> 32) as u32);
    wr(&mut w, fr + 0x2C, s.ctx.fpr[20].u64 as u32);
    for (r, v) in [(S0, q), (S1, a), (S2, n), (S3, b), (S4, c)] {
        w.ctx.gpr[r] = sext(v);
    }
    wr(&mut w, fr + 0x68, 0);
    let (nv, qv) = (v3(s, n), v3(s, q));
    let mut d = [0.0; 3];
    for k in 0..3 {
        d[k] = sub(qv[k], v3(s, a)[k])?;
    }
    put3(&mut w, fr + 0x80, d);
    if height(d, nv)? < 0.0 {
        seen.behind = true;
        if word(s, BACK_FACES) == 0 {
            return Some((w, seen));
        }
        wr(&mut w, fr + 0x68, 1);
    }
    let p = fr + 0x74;
    call_c(&mut w, TRI_FRAME, &[(A0, sext(n)), (A1, sext(q)), (A2, sext(p))], imports::func_800819A4);
    let mut best = distance(qv, v3(&w, p))?;
    seen.foot = Some(best);
    if !(best <= rf(s, REACH)) {
        return Some((w, seen));
    }
    w.ctx.fpr[20].set_u32l(best.to_bits());
    let edges = [(a, b, fr + 0xA4), (b, c, fr + 0x98), (c, a, fr + 0x8C)];
    for (from, to, slot) in edges {
        for k in 0..3 {
            let e = sub(v3(s, to)[k], v3(s, from)[k])?;
            wf(&mut w, slot + 4 * k as u32, e);
        }
    }
    for (off, (_, _, slot)) in [0x10, 0x14, 0x18].into_iter().zip(edges) {
        wr(&mut w, fr + off, slot);
    }
    call_c(&mut w, TRI_FRAME, &[(A0, sext(p)), (A1, sext(a)), (A2, sext(b)), (A3, sext(c))], imports::func_800005B4);
    seen.inside = w.ctx.gpr[V0] != 0;
    if !seen.inside {
        for (from, to, slot) in edges {
            call_c(&mut w, TRI_FRAME, &[(A0, sext(p)), (A1, sext(from)), (A2, sext(to)), (A3, sext(slot))], imports::func_80081A2C);
        }
        for (i, (_, _, slot)) in edges.into_iter().enumerate() {
            let k = v3(&w, slot);
            let near = distance(qv, k)?;
            if i == 0 || near < best {
                seen.edge = i;
                best = near;
                put3(&mut w, p, k);
            }
            if i == 1 {
                wf(&mut w, fr + 0x50, qv[1] - k[1]);
            }
            wf(&mut w, fr + 0x48, k[2]);
        }
        // The second's z goes nowhere: the first's, then the third's.
        for (off, x) in [(0x64, qv[0]), (0x60, qv[1]), (0x5C, qv[2])] {
            wf(&mut w, fr + off, x);
        }
        w.ctx.fpr[20].set_u32l(best.to_bits());
    }
    seen.last = Some(best);
    let point = v3(&w, p);
    if word(s, LIST_ON) != 0 {
        let n = (word(s, LIST_N) >> 16) as i16;
        if n < 63 {
            seen.listed = true;
            wh(&mut w, LIST_N, (n + 1) as u16);
            put3(&mut w, LIST.wrapping_add((12 * i32::from(n)) as u32), point);
        }
    }
    if !(best <= rf(&w, TRACKED)) {
        return Some((w, seen));
    }
    if word(&w, MODE) >> 16 == 3 {
        seen.clipped = true;
        let (mut u, mut v) = (b, c);
        if seen.behind {
            (u, v) = (c, b);
            for k in 0..3 {
                let x = -rf(&w, n + 4 * k);
                wf(&mut w, n + 4 * k, x);
            }
        }
        for (off, x) in [(0x10, q), (0x14, best.to_bits()), (0x18, n)] {
            wr(&mut w, fr + off, x);
        }
        // The callee's domain, on its model with the point out of the frame.
        let mut inside = w.clone();
        put3(&mut inside, PT[0], point);
        for (r, x) in [(A0, PT[0]), (A1, a), (A2, u), (A3, v)] {
            inside.ctx.gpr[r] = sext(x);
        }
        for (off, x) in [(0x10, q), (0x14, best.to_bits()), (0x18, n)] {
            wr(&mut inside, SP_AT + off, x);
        }
        clip_model(&inside)?;
        call_c(&mut w, TRI_FRAME, &[(A0, sext(p)), (A1, sext(a)), (A2, sext(u)), (A3, sext(v))], imports::func_80000E94);
    } else {
        seen.best = true;
        wr(&mut w, FOUND, 1);
        wf(&mut w, TRACKED, best);
        let id = word(&w, THIS);
        wr(&mut w, HIT, id);
        put3(&mut w, BEST, point);
    }
    Some((w, seen))
}

/// How a limit is chosen against the distance it is compared with.
#[derive(Clone, Copy, Debug)]
enum Limit {
    At,
    Below,
    Any(f32),
}

#[derive(Clone, Debug)]
struct Tri {
    seed: u64,
    corners: [[f32; 3]; 3],
    q: [f32; 3],
    /// The plane, or the triangle's own.
    plane: Option<([f32; 3], f32)>,
    flip: bool,
    back: u32,
    reach: Limit,
    tracked: Limit,
    mode: u16,
    slab: ([f32; 3], f32, f32),
    list: (u32, i16),
}

fn tri() -> BoxedStrategy<Tri> {
    let limit = || prop_oneof![2 => Just(Limit::At), 1 => Just(Limit::Below), 4 => Just(Limit::Any(1.0e9)), 2 => (0.0f32..1.0e5).prop_map(Limit::Any)];
    (
        (any::<u64>(), prop::array::uniform3(coord3()), prop_oneof![1 => Just(None), 5 => (-0.4f32..1.4, -0.4f32..1.4, -80.0f32..80.0).prop_map(Some)], coord3()),
        (prop_oneof![5 => Just(None), 1 => (normal(), coord()).prop_map(Some)], any::<bool>(), prop_oneof![1 => Just(0u32), 3 => any::<u32>()]),
        (limit(), limit(), prop_oneof![3 => Just(3u16), 1 => Just(2u16), 1 => any::<u16>()]),
        (normal(), -200.0f32..200.0, 0.0f32..200.0),
        (prop_oneof![1 => Just(0u32), 2 => any::<u32>()], prop_oneof![3 => 0i16..70, 1 => 60i16..66, 1 => -20i16..0]),
    )
        .prop_map(|((seed, corners, near, far), (plane, flip, back), (reach, tracked, mode), (n, lo, gap), list)| {
            let [a, b, c] = corners;
            let q = match near {
                None => far,
                Some((u, v, h)) => {
                    let m = unit(cross(minus(b, a), minus(c, a)));
                    [0, 1, 2].map(|k| a[k] + u * (b[k] - a[k]) + v * (c[k] - a[k]) + h * m[k])
                }
            };
            Tri { seed, corners, q, plane, flip, back, reach, tracked, mode, slab: (n, lo, lo + gap), list }
        })
        .boxed()
}

fn minus(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [0, 1, 2].map(|k| a[k] - b[k])
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn unit(v: [f32; 3]) -> [f32; 3] {
    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if l < 1.0e-6 {
        [0.0, 0.0, 1.0]
    } else {
        v.map(|x| x / l)
    }
}

fn put_tri(x: &Tri) -> State {
    let mut s = state(x.seed);
    let [a, b, c] = x.corners;
    for (k, v) in [a, b, c].into_iter().enumerate() {
        put3(&mut s, PT[k + 1], v);
    }
    put3(&mut s, Q, x.q);
    let (n, d) = x.plane.unwrap_or_else(|| {
        let mut n = unit(cross(minus(b, a), minus(c, a)));
        if x.flip {
            n = n.map(|v| -v);
        }
        (n, n[0] * a[0] + n[1] * a[1] + n[2] * a[2])
    });
    put3(&mut s, PLANE, n);
    wf(&mut s, PLANE + 0xC, d);
    put3(&mut s, QN, x.slab.0);
    wf(&mut s, QLO, x.slab.1);
    wf(&mut s, QHI, x.slab.2);
    put3(&mut s, TRACKED + 0x18, x.slab.0);
    wr(&mut s, BACK_FACES, x.back);
    wh(&mut s, MODE, x.mode);
    wr(&mut s, LIST_ON, x.list.0);
    wh(&mut s, LIST_N, x.list.1 as u16);
    wr(&mut s, SP_AT + 0x10, Q);
    for (r, v) in [(A0, PLANE), (A1, PT[1]), (A2, PT[2]), (A3, PT[3])] {
        s.ctx.gpr[r] = sext(v);
    }
    // The limits, from the distances the model meets without them.
    wf(&mut s, REACH, f32::MAX);
    wf(&mut s, TRACKED, -1.0);
    let seen = triangle_model(&s).map(|(_, seen)| seen).unwrap_or_default();
    for (at, limit, d) in [(REACH, x.reach, seen.foot), (TRACKED, x.tracked, seen.last)] {
        let d = d.unwrap_or(1.0);
        wf(&mut s, at, match limit {
            Limit::At => d,
            Limit::Below => d.next_down(),
            Limit::Any(v) => v,
        });
    }
    s
}

fn tri_check(x: &Tri) -> Result<Option<(State, Seen)>, TestCaseError> {
    let s = put_tri(x);
    let Some((want, seen)) = triangle_model(&s) else { return Ok(None) };
    let after = run("func_80001864", collide::func_80001864, &s)?;
    same_memory(&after, &want)?;
    Ok(Some((after, seen)))
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1024))]

    /// Triangles in their own plane (either way up) or another, centres over
    /// and around them; limits at the distances, just below and anywhere.
    #[test]
    fn func_80001864(x in tri()) {
        prop_assume!(tri_check(&x)?.is_some());
    }
}

/// A flat triangle: over its inside, and beyond each edge and corner.
#[test]
fn func_80001864_places() {
    let base = Tri {
        seed: 9,
        corners: [[0.0, 0.0, 0.0], [40.0, 0.0, 0.0], [0.0, 40.0, 0.0]],
        q: [0.0; 3],
        plane: None,
        flip: false,
        back: 0,
        reach: Limit::Any(1.0e9),
        tracked: Limit::Any(1.0e9),
        mode: 0,
        slab: ([0.0, 0.0, 1.0], -10.0, 10.0),
        list: (1, 0),
    };
    for (q, inside, edge, point) in [
        ([10.0, 10.0, 5.0], true, 0, [10.0, 10.0, 0.0]),
        ([10.0, -10.0, 5.0], false, 0, [10.0, 0.0, 0.0]),
        ([30.0, 30.0, 5.0], false, 1, [20.0, 20.0, 0.0]),
        ([-10.0, 10.0, 5.0], false, 2, [0.0, 10.0, 0.0]),
        // Corners: the first of the two edges that reaches them.
        ([-5.0, -5.0, 1.0], false, 0, [0.0, 0.0, 0.0]),
        ([60.0, -5.0, 1.0], false, 0, [40.0, 0.0, 0.0]),
        ([-5.0, 60.0, 1.0], false, 1, [0.0, 40.0, 0.0]),
    ] {
        for mode in [0, 2, 3] {
            for (up, back) in [(1.0, 0), (-1.0, 1), (-1.0, 0)] {
                let x = Tri { q: [q[0], q[1], up * q[2]], back, mode, ..base.clone() };
                let (after, seen) = tri_check(&x).unwrap().expect("in the domain");
                assert_eq!(seen.behind, up < 0.0);
                if up < 0.0 && back == 0 {
                    assert_eq!(seen.foot, None);
                    continue;
                }
                assert_eq!((seen.inside, seen.edge, seen.clipped, seen.best), (inside, edge, mode == 3, mode != 3));
                assert_eq!(v3(&after, LIST), point);
                if mode != 3 {
                    assert_eq!(v3(&after, BEST), point);
                }
            }
        }
    }
    // In the plane itself: not behind.
    let (_, seen) = tri_check(&Tri { q: [10.0, 10.0, 0.0], ..base.clone() }).unwrap().unwrap();
    assert_eq!((seen.behind, seen.last), (false, Some(0.0)));
    // The list full, or all but, or before its start.
    for (n, listed) in [(62, true), (63, false), (64, false), (-1, true)] {
        let x = Tri { q: [10.0, 10.0, 5.0], list: (1, n), ..base.clone() };
        assert_eq!(tri_check(&x).unwrap().unwrap().1.listed, listed);
    }
}
