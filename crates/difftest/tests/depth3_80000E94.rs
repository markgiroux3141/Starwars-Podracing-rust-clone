//! Depth 3 at 0x80000E94..0x800026BC (game::collide): a point against a
//! triangle clipped to the query's slab, and the box reject and ray tests
//! of a mesh triangle or quad (indexed vertices, or inline). Recompiled C
//! vs Rust with the callees as C. The models replay the callees' C on a
//! copy of the state in the same order with the same arguments (and the s
//! registers the port holds), adding the functions' own stores; whole
//! RDRAM is compared (the C and the port are compared on every register
//! too). The data segment is loaded from the ROM (the callees' constants
//! live there).
//!
//! The only arithmetic of the functions themselves is func_80000E94's
//! four heights `n . x`, which are only compared: their fused-multiply-add
//! separators are bounds written equal to the unfused height, on the side
//! a fused height crosses.

// Tests are named after the functions (func_80000E94), capitals included.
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
const R: u32 = 0x8030_0500;
const FRAME: u32 = 0xA8;

/// A point's height `n.z*x.z + (x.x*n.x + x.y*n.y)`, in the C's order.
fn height(n: [f32; 3], x: [f32; 3]) -> Option<f32> {
    add(mul(n[2], x[2])?, add(mul(x[0], n[0])?, mul(x[1], n[1])?)?)
}

/// The height with one product fused: `k` = 0 (`x.x*n.x` into the inner
/// sum), 1 (`x.y*n.y`), 2 (`n.z*x.z` into the outer sum).
fn height_fused(n: [f32; 3], x: [f32; 3], k: usize) -> f32 {
    let inner = match k {
        0 => x[0].mul_add(n[0], x[1] * n[1]),
        1 => x[1].mul_add(n[1], x[0] * n[0]),
        _ => x[0] * n[0] + x[1] * n[1],
    };
    if k == 2 {
        n[2].mul_add(x[2], inner)
    } else {
        n[2] * x[2] + inner
    }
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

#[derive(Clone, Debug)]
struct Clip {
    n: [f32; 3],
    lo: f32,
    hi: f32,
    /// p, a, b, c.
    pts: [[f32; 3]; 4],
    q: [f32; 3],
    r: [f32; 3],
    t: f32,
    big_t: f32,
    /// The tracked direction `[TRACKED + 0x18]` (func_8000097C's test).
    sdir: [f32; 3],
    /// p (and q) at one address.
    p_is_q: bool,
}

fn clip_case(seed: u64, x: &Clip) -> Result<(), TestCaseError> {
    let mut s = state(seed);
    put3(&mut s, QN, x.n);
    wf(&mut s, QHI, x.hi);
    wf(&mut s, QLO, x.lo);
    wf(&mut s, TRACKED, x.big_t);
    put3(&mut s, TRACKED + 0x18, x.sdir);
    for (k, pt) in x.pts.iter().enumerate() {
        put3(&mut s, PT[k], *pt);
    }
    let q = if x.p_is_q { PT[0] } else { Q };
    if !x.p_is_q {
        put3(&mut s, Q, x.q);
    }
    put3(&mut s, R, x.r);
    wr(&mut s, SP_AT + 0x10, q);
    wf(&mut s, SP_AT + 0x14, x.t);
    wr(&mut s, SP_AT + 0x18, R);
    (s.ctx.gpr[A0], s.ctx.gpr[A1], s.ctx.gpr[A2], s.ctx.gpr[A3]) = (sext(PT[0]), sext(PT[1]), sext(PT[2]), sext(PT[3]));
    let want = clip_model(&s);
    prop_assume!(want.is_some());
    let after = run("func_80000E94", collide::func_80000E94, &s)?;
    same_memory(&after, &want.unwrap())?;
    Ok(())
}

/// `base` moved along `n` to height `target` (f64, then rounded).
fn place(base: [f32; 3], n: [f32; 3], target: f64) -> [f32; 3] {
    let nd = n.map(f64::from);
    let b = base.map(f64::from);
    let nn = nd[0] * nd[0] + nd[1] * nd[1] + nd[2] * nd[2];
    let k = (target - (nd[0] * b[0] + nd[1] * b[1] + nd[2] * b[2])) / nn;
    [0, 1, 2].map(|i| (b[i] + k * nd[i]) as f32)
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

/// One point: a class to aim at (0 below, 1 inside, 2 above, 3 none), a
/// base point, where inside, how far outside.
type Aim = (u8, [f32; 3], f64, f64);

fn aim() -> BoxedStrategy<Aim> {
    (0u8..4, coord3(), 0.0f64..1.0, prop_oneof![3 => 0.01f64..300.0, 1 => 0.0f64..0.01]).boxed()
}

/// A tie: a point (p, a, b, c) whose exact height becomes a bound: `lo`
/// (kind 0), `hi` (1), or the bound a fused height (kinds 2..4: product
/// `kind - 2` fused) crosses.
type Tie = Option<(usize, usize)>;

fn build(n: [f32; 3], lo: f32, gap: f32, aims: [Aim; 4], rest: ([f32; 3], [f32; 3], f32, f32, [f32; 3], bool), tie: Tie) -> Clip {
    let hi = lo + gap;
    let pts = aims.map(|(k, base, frac, far)| {
        let (l, h) = (f64::from(lo), f64::from(hi));
        match k {
            0 => place(base, n, l - far),
            1 => place(base, n, l + frac * (h - l)),
            2 => place(base, n, h + far),
            _ => base,
        }
    });
    let (q, r, t, big_t, sdir, p_is_q) = rest;
    let mut x = Clip { n, lo, hi, pts, q, r, t, big_t, sdir, p_is_q };
    if let Some((i, kind)) = tie {
        set_tie(&mut x, i, kind, gap.abs() + 1.0);
    }
    x
}

/// Writes the bound for a tie (see [`Tie`]), keeping the other bound on
/// the far side.
fn set_tie(x: &mut Clip, i: usize, kind: usize, gap: f32) {
    let Some(h) = height(x.n, x.pts[i]) else { return };
    // A corner's class changes when the fused height crosses the bound
    // outward (below `lo`, above `hi`); p's inside test when it crosses
    // inward.
    let to_lo = match kind {
        0 => true,
        1 => false,
        k => (height_fused(x.n, x.pts[i], k - 2) < h) != (i == 0),
    };
    if to_lo {
        x.lo = h;
        if !(h < x.hi) {
            x.hi = h + gap;
        }
    } else {
        x.hi = h;
        if !(x.lo < h) {
            x.lo = h - gap;
        }
    }
}

fn clip() -> BoxedStrategy<Clip> {
    (
        normal(),
        prop_oneof![4 => -200.0f32..200.0, 1 => (-8i32..=8).prop_map(|k| k as f32)],
        prop_oneof![5 => 0.0f32..300.0, 1 => Just(0.0f32), 1 => -100.0f32..0.0],
        prop::array::uniform4(aim()),
        (coord3(), coord3(), coord(), prop_oneof![3 => 0.0f32..1.0e6, 1 => 0.0f32..10.0, 1 => coord()], coord3(), prop::bool::weighted(0.1)),
        prop_oneof![2 => Just(None), 3 => (0usize..4, 0usize..5).prop_map(Some)],
    )
        .prop_map(|(n, lo, gap, aims, rest, tie)| build(n, lo, gap, aims, rest, tie))
        .boxed()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1024))]

    /// Random slabs and triangles of every class pattern, ties of a bound
    /// with a height (exact, or on the side a fused height crosses),
    /// inverted and empty slabs.
    #[test]
    fn func_80000E94(seed: u64, x in clip()) {
        clip_case(seed, &x)?;
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    /// An infinite bound, used or not.
    #[test]
    fn func_80000E94_infinite(seed: u64, x in clip(), which in any::<bool>(), neg in any::<bool>()) {
        let mut x = x;
        let v = if neg { f32::NEG_INFINITY } else { f32::INFINITY };
        if which { x.lo = v } else { x.hi = v }
        clip_case(seed, &x)?;
    }
}

fn base_clip() -> Clip {
    Clip {
        n: [0.0, 0.0, 1.0],
        lo: -10.0,
        hi: 10.0,
        pts: [[3.0, 4.0, 50.0], [0.0, 0.0, 0.0], [20.0, 0.0, 0.0], [0.0, 20.0, 0.0]],
        q: [1.0, 2.0, 3.0],
        r: [0.0, 0.0, 1.0],
        t: 5.0,
        big_t: 1.0e6,
        sdir: [0.0, 1.0, 0.0],
        p_is_q: false,
    }
}

/// Every class pattern (27, each rotation) with `p` outside and inside,
/// on a tilted normal; then for each point and each fused product a
/// separator: a bound written equal to the unfused height on the side the
/// fused height crosses (searched over random points until they differ).
#[test]
fn func_80000E94_cases() {
    let mut n_run = 0;
    let n = [0.3f32, -0.4, 0.86];
    let targets = [-37.5f64, 1.25, 41.0];
    for pat in 0..27 {
        for p_in in [false, true] {
            let mut x = Clip { n, ..base_clip() };
            let cls = [pat % 3, pat / 3 % 3, pat / 9];
            let bases = [[0.0f32, 0.0, 0.0], [17.0, 3.0, -2.0], [-5.0, 13.0, 4.0]];
            for k in 0..3 {
                x.pts[k + 1] = place(bases[k], n, targets[cls[k]] + k as f64);
            }
            x.pts[0] = place([2.0, -3.0, 1.0], n, if p_in { 0.5 } else { 60.0 });
            let mut s = 0x0E94_0000 + (pat * 2) as u64;
            s += u64::from(p_in);
            clip_case(s, &x).unwrap_or_else(|e| panic!("pattern {pat} p_in {p_in}: {e}"));
            n_run += 1;
        }
    }
    let mut rng = difftest::Rng::new(0x0E94);
    let mut f = |lo: f32, hi: f32| lo + (hi - lo) * (rng.next_u32() as f32 / u32::MAX as f32);
    for i in 0..4 {
        for k in 0..3 {
            for side in 0..2 {
                // Find a point whose fused height differs, on the wanted side.
                let x = (0..100_000)
                    .find_map(|_| {
                        let n = [f(-1.0, 1.0), f(-1.0, 1.0), f(0.3, 1.0)];
                        let mut x = Clip { n, ..base_clip() };
                        x.pts[1] = place([f(-50.0, 50.0), f(-50.0, 50.0), 0.0], n, -30.0);
                        x.pts[2] = place([f(-50.0, 50.0), f(-50.0, 50.0), 0.0], n, 3.0);
                        x.pts[3] = place([f(-50.0, 50.0), f(-50.0, 50.0), 0.0], n, 33.0);
                        x.pts[0] = place([f(-50.0, 50.0), f(-50.0, 50.0), 0.0], n, 70.0);
                        if i != 0 {
                            x.pts[i] = [f(-300.0, 300.0), f(-300.0, 300.0), f(-300.0, 300.0)];
                        } else {
                            x.pts[0] = [f(-300.0, 300.0), f(-300.0, 300.0), f(-300.0, 300.0)];
                        }
                        let h = height(x.n, x.pts[i])?;
                        let hf = height_fused(x.n, x.pts[i], k);
                        let want_below = side == 0;
                        if hf == h || (hf < h) != want_below {
                            return None;
                        }
                        set_tie(&mut x, i, k + 2, 20.0);
                        clip_model(&{
                            let mut s = state(1);
                            put3(&mut s, QN, x.n);
                            wf(&mut s, QHI, x.hi);
                            wf(&mut s, QLO, x.lo);
                            for (j, pt) in x.pts.iter().enumerate() {
                                put3(&mut s, PT[j], *pt);
                            }
                            (s.ctx.gpr[A0], s.ctx.gpr[A1], s.ctx.gpr[A2], s.ctx.gpr[A3]) = (sext(PT[0]), sext(PT[1]), sext(PT[2]), sext(PT[3]));
                            wr(&mut s, SP_AT + 0x10, Q);
                            wr(&mut s, SP_AT + 0x18, R);
                            put3(&mut s, Q, x.q);
                            put3(&mut s, R, x.r);
                            wf(&mut s, TRACKED, x.big_t);
                            s
                        })?;
                        Some(x)
                    })
                    .unwrap_or_else(|| panic!("no separator for point {i} product {k} side {side}"));
                clip_case(0x0E94_1000 + (i * 6 + k * 2 + side) as u64, &x).unwrap_or_else(|e| panic!("separator {i} {k} {side}: {e}"));
                n_run += 1;
            }
        }
    }
    assert_eq!(n_run, 54 + 24);
}


// ---- func_800020D8 / func_800026BC: a mesh face against the box and ray ----

const TABLE: u32 = 0x8030_1000;
const IDX: u32 = 0x8030_1100;
const RAY: u32 = 0x800A_E8E8;
const BOX_MIN: u32 = 0x800A_E928;
const BOX_MAX: u32 = 0x800A_E918;
const FRONT: u32 = 0x8009_A274;
const BACK: u32 = 0x8009_A278;
const MESH_FRAME: u32 = 0x68;

fn sub(a: f32, b: f32) -> Option<f32> {
    Some(ok(a)? - ok(b)?)
}
fn div(a: f32, b: f32) -> Option<f32> {
    Some(ok(a)? / ok(b)?)
}

fn half_s(s: &State, a: u32) -> i16 {
    let w = word(s, a & !3);
    (if a & 2 == 0 { w >> 16 } else { w }) as i16
}

/// func_80001D34's domain for `plane`, `ray` (no NaN operand of its
/// guarded operations, `cvt.d.s` included), with the hit point bounded so
/// func_800005B4's crosses stay finite (as in depth2_80000D80.rs).
fn ray_plane_ok(s: &State, plane: u32, ray: u32) -> Option<()> {
    let (n, d) = (v3(s, plane), rf(s, plane + 0xC));
    let (o, v, l) = (v3(s, ray), v3(s, ray + 0xC), rf(s, ray + 0x18));
    let no = add(mul(n[2], o[2])?, add(mul(o[0], n[0])?, mul(o[1], n[1])?)?)?;
    let nv = ok(add(mul(n[2], v[2])?, add(mul(v[0], n[0])?, mul(v[1], n[1])?)?)?)?;
    let lo = f64::from_bits(u64::from(word(s, 0x800A_8128)) << 32 | u64::from(word(s, 0x800A_812C)));
    let hi = f64::from_bits(u64::from(word(s, 0x800A_8130)) << 32 | u64::from(word(s, 0x800A_8134)));
    if lo <= f64::from(nv) && f64::from(nv) <= hi {
        return Some(());
    }
    let t = div(sub(d, no)?, nv)?;
    if t < 0.0 || l < t {
        return Some(());
    }
    for k in 0..3 {
        let x = mul(v[k], t)?;
        if !(add(x, o[k])?.abs() < 1.0e15) {
            return None;
        }
    }
    Some(())
}

/// The statement of both functions, given where each corner's halfwords
/// are: corners to the frame as floats, the box reject (all corners below
/// `min` or above `max` on one axis), then the faces by the mode.
fn mesh_model(s: &State, corner_at: &dyn Fn(usize) -> u32) -> Option<State> {
    let mut w = s.clone();
    let fr = SP_AT - MESH_FRAME;
    saves(&mut w, s, MESH_FRAME, &[(0x1C, RA), (0x6C, A1)]);
    let mode = s.ctx.gpr[A1] as u16 as i16;
    let count = if mode == 2 { 4 } else { 3 };
    let mut c = [[0f32; 3]; 4];
    for k in 0..count {
        for i in 0..3 {
            c[k][i] = f32::from(half_s(s, corner_at(k) + 2 * i as u32));
            wf(&mut w, fr + 0x28 + 12 * k as u32 + 4 * i as u32, c[k][i]);
        }
    }
    let (lo, hi) = (v3(s, BOX_MIN), v3(s, BOX_MAX));
    for i in 0..3 {
        if c[..count].iter().all(|p| p[i] < lo[i]) || c[..count].iter().all(|p| hi[i] < p[i]) {
            return Some(w);
        }
    }
    let faces: &[[u32; 3]] = match mode {
        2 => &[[0, 1, 3], [1, 2, 3]],
        1 => &[[0, 2, 1]],
        _ => &[[0, 1, 2]],
    };
    for face in faces {
        let [a, b, cc] = face.map(|k| fr + 0x28 + 12 * k);
        let pl = fr + 0x58;
        call_c(&mut w, MESH_FRAME, &[(A0, sext(pl)), (A1, sext(a)), (A2, sext(b)), (A3, sext(cc))], imports::func_800179EC);
        ray_plane_ok(&w, pl, RAY)?;
        wr(&mut w, fr + 0x10, RAY);
        call_c(&mut w, MESH_FRAME, &[(A0, sext(pl)), (A1, sext(a)), (A2, sext(b)), (A3, sext(cc))], imports::func_80001E80);
    }
    Some(w)
}

#[derive(Clone, Debug)]
struct Mesh {
    table: [[i16; 3]; 8],
    idx: [u16; 4],
    /// `a1`: the mode in the low half.
    a1: u32,
    min: [f32; 3],
    max: [f32; 3],
    o: [f32; 3],
    v: [f32; 3],
    l: f32,
    big_t: f32,
    flags: (u32, u32),
}

fn mesh_state(seed: u64, x: &Mesh) -> State {
    let mut s = state(seed);
    s.randomise_memory(seed ^ 0x20D8, TABLE, 0x200);
    for (k, p) in x.table.iter().enumerate() {
        for i in 0..3 {
            wh(&mut s, TABLE + 6 * k as u32 + 2 * i as u32, p[i] as u16);
        }
    }
    for (k, &i) in x.idx.iter().enumerate() {
        wh(&mut s, IDX + 2 * k as u32, i);
    }
    put3(&mut s, BOX_MIN, x.min);
    put3(&mut s, BOX_MAX, x.max);
    put3(&mut s, RAY, x.o);
    put3(&mut s, RAY + 0xC, x.v);
    wf(&mut s, RAY + 0x18, x.l);
    wf(&mut s, TRACKED, x.big_t);
    wr(&mut s, FRONT, x.flags.0);
    wr(&mut s, BACK, x.flags.1);
    s.ctx.gpr[A1] = sext(x.a1);
    s
}

fn indexed_case(seed: u64, x: &Mesh) -> Result<(), TestCaseError> {
    let mut s = mesh_state(seed, x);
    (s.ctx.gpr[A0], s.ctx.gpr[A2]) = (sext(TABLE), sext(IDX));
    let idx: Vec<u32> = (0..4).map(|k| u32::from(half_s(&s, IDX + 2 * k) as u16)).collect();
    let want = mesh_model(&s, &|k| TABLE + 6 * idx[k]);
    prop_assume!(want.is_some());
    let after = run("func_800020D8", collide::func_800020D8, &s)?;
    same_memory(&after, &want.unwrap())?;
    Ok(())
}

fn inline_case(seed: u64, x: &Mesh) -> Result<(), TestCaseError> {
    let mut s = mesh_state(seed, x);
    s.ctx.gpr[A0] = sext(TABLE);
    let want = mesh_model(&s, &|k| TABLE + 6 * k as u32);
    prop_assume!(want.is_some());
    let after = run("func_800026BC", collide::func_800026BC, &s)?;
    same_memory(&after, &want.unwrap())?;
    Ok(())
}

fn coord16() -> BoxedStrategy<i16> {
    prop_oneof![
        6 => -300i16..300,
        1 => Just(i16::MIN),
        1 => Just(i16::MAX),
        1 => any::<i16>(),
    ]
    .boxed()
}

/// A bound on one axis from the corners' values `xs`: below or above all,
/// equal to the smallest or largest or to one of them, between, or
/// anything (signed zeros, infinities, NaN).
fn bound(xs: &[f32], k: u8, frac: f32, junk: f32) -> f32 {
    let (lo, hi) = (xs.iter().copied().fold(f32::INFINITY, f32::min), xs.iter().copied().fold(f32::NEG_INFINITY, f32::max));
    match k {
        0 => lo - 1.0 - frac * 100.0,
        1 => lo,
        2 => lo + (hi - lo) * frac,
        3 => hi,
        4 => hi + 1.0 + frac * 100.0,
        5 => xs[(frac * xs.len() as f32) as usize % xs.len()],
        _ => junk,
    }
}

/// Which bound (see [`bound`]): mostly ones that let some corner through.
fn bound_kind() -> BoxedStrategy<u8> {
    prop_oneof![1 => Just(0u8), 3 => Just(1u8), 3 => Just(2u8), 3 => Just(3u8), 1 => Just(4u8), 2 => Just(5u8), 1 => Just(6u8)].boxed()
}

fn junk_float() -> BoxedStrategy<f32> {
    prop_oneof![
        Just(0.0f32),
        Just(-0.0f32),
        Just(f32::INFINITY),
        Just(f32::NEG_INFINITY),
        Just(f32::NAN),
        any::<u32>().prop_map(f32::from_bits),
    ]
    .boxed()
}

/// Corners from an 8-entry table (indices mostly into it, sometimes any
/// u16), a mode (0, 1, 2 or any, with junk in the high half of `a1`), a box
/// placed against the corners (ties included) and a ray aimed at the first
/// triangle, near or past the tracked time.
fn mesh(inline: bool) -> BoxedStrategy<Mesh> {
    (
        prop::array::uniform8(prop::array::uniform3(coord16())),
        prop::array::uniform4(prop_oneof![8 => 0u16..8, 1 => any::<u16>()]),
        (prop_oneof![Just(0u16), Just(1u16), Just(2u16), Just(2u16), any::<u16>()], any::<u16>()),
        (prop::array::uniform3((bound_kind(), bound_kind())), prop::array::uniform2(prop::array::uniform3(0.0f32..1.0)), prop::array::uniform2(prop::array::uniform3(junk_float()))),
        (
            prop_oneof![3 => (0.0f32..1.0, 0.0f32..1.0).prop_map(|(u, w)| if u + w > 1.0 { (1.0 - u, 1.0 - w) } else { (u, w) }), 1 => (-0.5f32..1.5, -0.5f32..1.5)],
            prop::array::uniform3(prop_oneof![4 => -10.0f32..10.0, 1 => (-2i32..=2).prop_map(|k| k as f32)]),
            prop_oneof![6 => 0.0f32..50.0, 1 => -5.0f32..0.0, 1 => Just(0.0f32)],
            any::<bool>(),
        ),
        (prop_oneof![3 => 1.0f32..2.0, 1 => 0.5f32..1.0, 1 => Just(1.0f32), 1 => Just(1.0e30f32)], prop_oneof![3 => 1.0f32..2.0, 1 => 0.5f32..1.0, 1 => Just(1.0f32), 1 => Just(1.0e30f32)]),
        (prop_oneof![1 => Just(0u32), 2 => Just(1u32), 2 => any::<u32>()], prop_oneof![1 => Just(0u32), 2 => Just(1u32), 2 => any::<u32>()]),
    )
        .prop_map(move |(table, idx, (mode, high), (ks, fr, junk), ((u, wv), v, t0, second), (lf, tf), flags)| {
            let corners: Vec<[f32; 3]> = (0..4)
                .filter(|&k| k < 3 || mode == 2)
                .filter_map(|k| {
                    let i = if inline { k } else { usize::from(idx[k]) };
                    table.get(i).map(|p| p.map(f32::from))
                })
                .collect();
            let mut min = [0f32; 3];
            let mut max = [0f32; 3];
            for i in 0..3 {
                let xs: Vec<f32> = if corners.is_empty() { vec![0.0] } else { corners.iter().map(|p| p[i]).collect() };
                min[i] = bound(&xs, ks[i].0, fr[0][i], junk[0][i]);
                max[i] = bound(&xs, ks[i].1, fr[1][i], junk[1][i]);
            }
            let at = |k: usize| table[if inline { k } else { usize::from(idx[k]) % 8 }].map(f32::from);
            // The face aimed at: the first, or a quad's second.
            let (a, b, c) = match (mode, second) {
                (2, false) => (at(0), at(1), at(3)),
                (2, true) => (at(1), at(2), at(3)),
                _ => (at(0), at(1), at(2)),
            };
            let q = [0, 1, 2].map(|k| a[k] + u * (b[k] - a[k]) + wv * (c[k] - a[k]));
            let o = [0, 1, 2].map(|k| q[k] - v[k] * t0);
            Mesh { table, idx, a1: u32::from(high) << 16 | u32::from(mode), min, max, o, v, l: t0 * lf, big_t: t0 * tf, flags }
        })
        .boxed()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1024))]

    /// Indexed corners: boxes against the corners (ties, NaN and infinite
    /// bounds), every mode, rays at the face.
    #[test]
    fn func_800020D8(seed: u64, x in mesh(false)) {
        indexed_case(seed, &x)?;
    }

    /// Inline corners, the same.
    #[test]
    fn func_800026BC(seed: u64, x in mesh(true)) {
        inline_case(seed, &x)?;
    }
}
