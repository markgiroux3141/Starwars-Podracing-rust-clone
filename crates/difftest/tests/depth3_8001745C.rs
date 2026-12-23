//! Depth 3 at 0x8001745C..0x8002D6EC (game::math, game::misc): 4x4
//! rotations from three angles (with a zero translation, or a position),
//! a matrix rotated about an axis (rotation first or last), a transform
//! node's rotation from angles, a node's world position and angles, a menu
//! sound at the sound volume, and fitting a part to the pod. Recompiled C
//! vs Rust with the callees as C. The models replay the callees' C on a
//! copy of the state in the same order with the same arguments, adding the
//! functions' own loads and stores; whole RDRAM is compared.

// Tests are named after the functions (func_8001745C), capitals included.
#![allow(non_snake_case)]

use difftest::rom::baserom;
use difftest::{compare, State};
use game::imports;
use game::recomp::{reg::*, RecompFn};
use game::{math, misc};
use proptest::prelude::*;

fn run(name: &str, port: RecompFn, s: &State) -> Result<State, TestCaseError> {
    compare(name, port, s).map_err(|d| TestCaseError::fail(d.to_string()))
}

fn word(s: &State, a: u32) -> u32 {
    s.rdram.as_words()[((a - 0x8000_0000) / 4) as usize]
}

fn byte(s: &State, a: u32) -> u8 {
    (word(s, a & !3) >> (8 * (3 - (a & 3)))) as u8
}

fn half(s: &State, a: u32) -> u16 {
    (word(s, a & !3) >> (8 * (2 - (a & 2)))) as u16
}

fn sext(v: u32) -> u64 {
    v as i32 as i64 as u64
}

const SP_AT: u32 = 0x803F_0000;

fn state(seed: u64) -> State {
    let mut s = State::new();
    s.randomise_registers(seed);
    s.ctx.gpr[SP] = sext(SP_AT);
    load_data(&mut s);
    s.randomise_memory(seed ^ 0x5717, SP_AT - 0x400, 0x420);
    s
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

fn rom_f(va: u32) -> f32 {
    let o = (va - 0x8000_0400 + 0x1000) as usize;
    f32::from_be_bytes(baserom()[o..o + 4].try_into().unwrap())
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

fn wb(s: &mut State, a: u32, v: u8) {
    s.rdram.mem().write_u8(a, v);
}

fn wf(s: &mut State, a: u32, v: f32) {
    wr(s, a, v.to_bits());
}

fn rf(s: &State, a: u32) -> f32 {
    f32::from_bits(word(s, a))
}

fn put(s: &mut State, a: u32, v: &[f32]) {
    for (k, x) in v.iter().enumerate() {
        wf(s, a + 4 * k as u32, *x);
    }
}

fn mat(s: &State, a: u32) -> [f32; 16] {
    std::array::from_fn(|k| rf(s, a + 4 * k as u32))
}

/// Runs a callee's C on `w` with `sp` at `SP_AT - frame`, `args` set and
/// `f12` (a float argument) if given.
fn call_c(w: &mut State, frame: u32, args: &[(usize, u64)], f12: Option<f32>, f: RecompFn) {
    for &(r, v) in args {
        w.ctx.gpr[r] = v;
    }
    if let Some(x) = f12 {
        w.ctx.fpr[12].set_fl(x);
    }
    w.ctx.gpr[SP] = sext(SP_AT - frame);
    w.run(f);
}

fn saves(w: &mut State, s: &State, frame: u32, regs: &[(u32, usize)]) {
    for &(off, r) in regs {
        wr(w, SP_AT - frame + off, s.ctx.gpr[r] as u32);
    }
}

fn low(s: &State, r: usize) -> u64 {
    sext(s.ctx.gpr[r] as u32)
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
fn sub(a: f32, b: f32) -> Option<f32> {
    Some(ok(a)? - ok(b)?)
}
fn div(a: f32, b: f32) -> Option<f32> {
    Some(ok(a)? / ok(b)?)
}

fn bits(x: f32) -> u64 {
    sext(x.to_bits())
}

fn float() -> BoxedStrategy<f32> {
    prop_oneof![
        Just(0.0f32),
        Just(-0.0f32),
        (1u32..0x0080_0000).prop_map(f32::from_bits),
        Just(1.0f32),
        (-64i32..64).prop_map(|n| n as f32 + 0.5),
        -1.0e4f32..1.0e4f32,
        -1.0f32..1.0,
        any::<u32>().prop_map(f32::from_bits).prop_filter("finite", |x| x.is_finite()),
    ]
    .boxed()
}

/// Finite values that stay finite through a few products.
fn fin() -> BoxedStrategy<f32> {
    prop_oneof![
        4 => -100.0f32..100.0,
        2 => -1.0f32..1.0,
        2 => (-4i32..=4).prop_map(|n| n as f32),
        1 => Just(-0.0f32),
        1 => (1u32..0x0080_0000).prop_map(f32::from_bits),
    ]
    .boxed()
}

fn angle() -> BoxedStrategy<f32> {
    prop_oneof![4 => -720.0f32..720.0, 1 => (-8i32..8).prop_map(|n| n as f32 * 45.0), 1 => Just(-0.0f32), 1 => float().prop_filter("moderate", |x| x.abs() < 1.0e5)].boxed()
}

/// The angles' domain (func_80014CC0 and the sine and cosine below it).
fn moderate(x: f32) -> bool {
    x.abs() < 1.0e5
}

const M: u32 = 0x8030_0000;
const V: u32 = 0x8030_0200;
const B: u32 = 0x8030_0300;
const OUT: u32 = 0x8030_0400;
const N: u32 = 0x8030_0500;
const T: u32 = 0x8030_0700;
const R: u32 = 0x8030_0780;
const O: u32 = 0x8030_0800;

// ---- func_8001745C / func_800174B8: 4x4 rotations from angles ----

fn rot4_model(s: &State) -> State {
    let mut w = s.clone();
    saves(&mut w, s, 0x18, &[(0x14, RA), (0x24, A3)]);
    let m = s.ctx.gpr[A0] as u32;
    for off in [0x30, 0x34, 0x38, 0xC, 0x1C, 0x2C] {
        wr(&mut w, m + off, 0);
    }
    wf(&mut w, m + 0x3C, 1.0);
    call_c(&mut w, 0x18, &[(A1, low(s, A1)), (A2, low(s, A2)), (A3, low(s, A3))], None, imports::func_8001723C);
    w
}

fn pose_model(s: &State) -> Option<State> {
    let mut w = s.clone();
    saves(&mut w, s, 0x20, &[(0x1C, RA), (0x18, S0)]);
    let (m, v) = (s.ctx.gpr[A0] as u32, s.ctx.gpr[A1] as u32);
    let x0 = word(&w, v);
    wr(&mut w, m + 0x30, x0);
    let x1 = word(&w, v + 4);
    wr(&mut w, m + 0x34, x1);
    let x2 = word(&w, v + 8);
    for off in [0xC, 0x1C, 0x2C] {
        wr(&mut w, m + off, 0);
    }
    wf(&mut w, m + 0x3C, 1.0);
    wr(&mut w, m + 0x38, x2);
    let (c, b, a) = (word(&w, v + 0x14), word(&w, v + 0x10), word(&w, v + 0xC));
    if ![a, b, c].iter().all(|&x| moderate(f32::from_bits(x))) {
        return None;
    }
    w.ctx.gpr[S0] = s.ctx.gpr[A1];
    call_c(&mut w, 0x20, &[(A1, sext(a)), (A2, sext(b)), (A3, sext(c))], None, imports::func_8001723C);
    Some(w)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// Angles anywhere in the domain; `a1`..`a3` with high halves that are
    /// not the sign extension (only the low words are passed on).
    #[test]
    fn func_8001745C(seed: u64, angles in prop::array::uniform3(angle()), highs: [u32; 3]) {
        let mut s = state(seed);
        s.randomise_memory(seed ^ 0x745C, M, 0x40);
        s.ctx.gpr[A0] = sext(M);
        for (k, r) in [A1, A2, A3].into_iter().enumerate() {
            s.ctx.gpr[r] = u64::from(highs[k]) << 32 | u64::from(angles[k].to_bits());
        }
        let want = rot4_model(&s);
        let after = run("func_8001745C", math::func_8001745C, &s)?;
        same_memory(&after, &want)?;
    }

    /// `v` apart from `m`, or over it at every word offset from -6 to 16
    /// (the loads then see the stores before them); `m` and `v` hold
    /// angle-sized values.
    #[test]
    fn func_800174B8(seed: u64, pos in prop::array::uniform3(fin()), angles in prop::array::uniform3(angle()),
                     fill in prop::array::uniform16(angle()), place in prop_oneof![2 => Just(None), 3 => (-6i32..=16).prop_map(Some)]) {
        let mut s = state(seed);
        put(&mut s, M - 0x18, &fill[..6]);
        put(&mut s, M, &fill);
        let v = match place {
            None => V,
            Some(k) => M.wrapping_add((4 * k) as u32),
        };
        put(&mut s, v, &pos);
        put(&mut s, v + 0xC, &angles);
        (s.ctx.gpr[A0], s.ctx.gpr[A1]) = (sext(M), sext(v));
        let want = pose_model(&s);
        prop_assume!(want.is_some());
        let after = run("func_800174B8", math::func_800174B8, &s)?;
        same_memory(&after, &want.unwrap())?;
    }
}

// ---- func_80017824 / func_800178C4: a matrix rotated about an axis ----

const POLE_UP: u32 = 0x800A_8810;
const POLE_DOWN: u32 = 0x800A_8814;

/// Whether func_800175E0 keeps every guarded operand from NaN for the
/// angle `a` and the axis `(x, y, z)` (its sine and cosine from
/// func_80014CC0's C on a scratch copy).
fn axis_ok(w: &State, a: f32, x: f32, y: f32, z: f32) -> bool {
    if !moderate(a) {
        return false;
    }
    let mut t = w.clone();
    let p = SP_AT - 0x800;
    t.ctx.gpr[SP] = sext(p);
    (t.ctx.gpr[A1], t.ctx.gpr[A2]) = (sext(p + 0x100), sext(p + 0x104));
    t.ctx.fpr[12].set_fl(a);
    t.run(oracle::recomp::by_name("func_80014CC0").unwrap());
    let (sn, c) = (rf(&t, p + 0x100), rf(&t, p + 0x104));
    if rf(w, POLE_UP) <= z || z <= rf(w, POLE_DOWN) {
        return ok(sn).is_some();
    }
    let general = || -> Option<()> {
        let tt = sub(1.0, c)?;
        let (_sx, sy, sz, yy) = (mul(sn, x)?, mul(sn, y)?, mul(sn, z)?, mul(y, y)?);
        let cyy = mul(c, yy)?;
        let xx = mul(x, x)?;
        let cxx = mul(c, xx)?;
        let q = sub(sub(1.0, xx)?, yy)?;
        let oq = sub(1.0, q)?;
        add(div(add(mul(cxx, q)?, cyy)?, oq)?, xx)?;
        add(div(add(mul(cyy, q)?, cxx)?, oq)?, yy)?;
        add(add(q, cxx)?, cyy)?;
        let txy = mul(tt, mul(x, y)?)?;
        add(txy, sz)?;
        sub(txy, sz)?;
        let tzx = mul(tt, mul(z, x)?)?;
        sub(tzx, sy)?;
        add(tzx, sy)?;
        let tzy = mul(tt, mul(z, y)?)?;
        add(tzy, mul(sn, x)?)?;
        sub(tzy, mul(sn, x)?)?;
        Some(())
    };
    general().is_some()
}

/// Whether func_80015724's product `a * b` keeps every operand from NaN.
fn product_ok(a: &[f32; 16], b: &[f32; 16]) -> bool {
    (0..4).all(|i| {
        (0..4).all(|j| {
            let e = || -> Option<f32> {
                let p3 = mul(a[4 * i + 3], b[12 + j])?;
                let s = add(add(mul(b[j], a[4 * i])?, mul(b[4 + j], a[4 * i + 1])?)?, mul(b[8 + j], a[4 * i + 2])?)?;
                add(p3, s)
            };
            e().is_some()
        })
    })
}

fn axis_then_model(s: &State, first: bool) -> Option<State> {
    let mut w = s.clone();
    let fr = SP_AT - 0x60;
    let g = |r: usize| s.ctx.gpr[r] as u32;
    let (a, x, y, z, other) = if first {
        // func_80017824(out, a, x, y, z, b)
        saves(&mut w, s, 0x60, &[(0x1C, RA), (0x60, A0), (0x6C, A3)]);
        (g(A1), g(A2), g(A3), word(&w, SP_AT + 0x10), word(&w, SP_AT + 0x14))
    } else {
        // func_800178C4(out, b, a, x, y, z)
        saves(&mut w, s, 0x60, &[(0x64, A1), (0x1C, RA), (0x60, A0)]);
        (g(A2), g(A3), word(&w, SP_AT + 0x10), word(&w, SP_AT + 0x14), g(A1))
    };
    wr(&mut w, fr + 0x10, z);
    let f = f32::from_bits;
    if !axis_ok(&w, f(a), f(x), f(y), f(z)) {
        return None;
    }
    let mut args = vec![(A0, sext(fr + 0x20)), (A1, sext(a)), (A2, sext(x))];
    if !first {
        args.push((A3, sext(y)));
    }
    call_c(&mut w, 0x60, &args, None, imports::func_800175E0);
    let rot = mat(&w, fr + 0x20);
    let o = mat(&w, other);
    let out = word(&w, fr + 0x60);
    if first {
        if !product_ok(&rot, &o) {
            return None;
        }
        call_c(&mut w, 0x60, &[(A0, sext(out)), (A1, sext(fr + 0x20)), (A2, sext(other))], None, imports::func_80015724);
    } else {
        if !product_ok(&o, &rot) {
            return None;
        }
        let b = word(&w, fr + 0x64);
        call_c(&mut w, 0x60, &[(A0, sext(out)), (A1, sext(b)), (A2, sext(fr + 0x20))], None, imports::func_80015724);
    }
    Some(w)
}

fn unit(v: [f32; 3]) -> [f32; 3] {
    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if l == 0.0 {
        [0.0, 0.0, 1.0]
    } else {
        v.map(|x| x / l)
    }
}

fn axis() -> BoxedStrategy<[f32; 3]> {
    prop_oneof![
        4 => prop::array::uniform3(-1.0f32..1.0).prop_map(unit),
        1 => (-0.05f32..0.05, -0.05f32..0.05, prop_oneof![Just(1.0f32), Just(-1.0f32)]).prop_map(|(x, y, s)| unit([x, y, s])),
        1 => prop::array::uniform3(fin()),
    ]
    .boxed()
}

#[derive(Debug, Clone)]
struct AxisCase {
    a: f32,
    axis: [f32; 3],
    b: [f32; 16],
    /// `out` apart, on `b`, or a word either side of it.
    place: u8,
    poles: Option<(f32, f32)>,
    highs: [u32; 4],
}

fn axis_case() -> BoxedStrategy<AxisCase> {
    (angle(), axis(), prop::array::uniform16(fin()), 0u8..6, prop_oneof![3 => Just(None), 1 => (0.5f32..1.0, -1.0f32..-0.5).prop_map(Some)], any::<[u32; 4]>())
        .prop_map(|(a, axis, b, place, poles, highs)| AxisCase { a, axis, b, place, poles, highs })
        .boxed()
}

fn axis_run(seed: u64, c: &AxisCase, first: bool) -> Result<(), TestCaseError> {
    let mut s = state(seed);
    s.randomise_memory(seed ^ 0x7824, OUT - 0x10, 0x60);
    if let Some((up, down)) = c.poles {
        wf(&mut s, POLE_UP, up);
        wf(&mut s, POLE_DOWN, down);
    }
    put(&mut s, B, &c.b);
    let out = match c.place {
        0 => B,
        1 => B + 4,
        2 => B - 4,
        _ => OUT,
    };
    let hi = |k: usize, v: f32| u64::from(c.highs[k]) << 32 | u64::from(v.to_bits());
    let [x, y, z] = c.axis;
    s.ctx.gpr[A0] = sext(out);
    if first {
        (s.ctx.gpr[A1], s.ctx.gpr[A2], s.ctx.gpr[A3]) = (hi(0, c.a), hi(1, x), hi(2, y));
        wf(&mut s, SP_AT + 0x10, z);
        wr(&mut s, SP_AT + 0x14, B);
    } else {
        (s.ctx.gpr[A1], s.ctx.gpr[A2], s.ctx.gpr[A3]) = (u64::from(c.highs[3]) << 32 | u64::from(B), hi(0, c.a), hi(1, x));
        wf(&mut s, SP_AT + 0x10, y);
        wf(&mut s, SP_AT + 0x14, z);
    }
    let want = axis_then_model(&s, first);
    prop_assume!(want.is_some());
    let (name, port): (&str, RecompFn) = if first { ("func_80017824", math::func_80017824) } else { ("func_800178C4", math::func_800178C4) };
    let after = run(name, port, &s)?;
    same_memory(&after, &want.unwrap())?;
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// Unit axes, near the poles, others; the pole thresholds perturbed;
    /// `out` apart from `b` or over it; register arguments with high halves.
    #[test]
    fn func_80017824(seed: u64, c in axis_case()) {
        axis_run(seed, &c, true)?;
    }

    #[test]
    fn func_800178C4(seed: u64, c in axis_case()) {
        axis_run(seed, &c, false)?;
    }
}

/// The axis exactly at each pole threshold (read from the ROM image) and
/// one ulp inside: the callee's paths, through both functions.
#[test]
fn func_80017824_func_800178C4_poles() {
    let (up, down) = (rom_f(POLE_UP), rom_f(POLE_DOWN));
    let b: [f32; 16] = std::array::from_fn(|k| (k as f32 - 7.5) * 0.37);
    for (i, z) in [up, down, f32::from_bits(up.to_bits() - 1), f32::from_bits(down.to_bits() - 1)].into_iter().enumerate() {
        let r = (1.0 - z * z).max(0.0).sqrt();
        let c = AxisCase { a: 37.0, axis: [r * 0.6, r * 0.8, z], b, place: 5, poles: None, highs: [0; 4] };
        axis_run(0x7824 + i as u64, &c, true).unwrap_or_else(|e| panic!("{i}: {e}"));
        axis_run(0x78C4 + i as u64, &c, false).unwrap_or_else(|e| panic!("{i}: {e}"));
    }
}

// ---- func_80017B34: a transform node's rotation ----

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// Angles in the domain, any flags, register arguments with high halves.
    #[test]
    fn func_80017B34(seed: u64, angles in prop::array::uniform3(angle()), flags: u16, highs: [u32; 4]) {
        let mut s = state(seed);
        s.randomise_memory(seed ^ 0x7B34, N, 0x50);
        wh(&mut s, N + 0xC, flags);
        s.ctx.gpr[A0] = u64::from(highs[3]) << 32 | u64::from(N);
        for (k, r) in [A1, A2, A3].into_iter().enumerate() {
            s.ctx.gpr[r] = u64::from(highs[k]) << 32 | u64::from(angles[k].to_bits());
        }
        let mut w = s.clone();
        saves(&mut w, &s, 0x18, &[(0x14, RA), (0x18, A0), (0x24, A3)]);
        call_c(&mut w, 0x18, &[(A0, sext(N + 0x1C)), (A1, low(&s, A1)), (A2, low(&s, A2))], None, imports::func_8001734C);
        let h = half(&w, N + 0xC) | 3;
        wh(&mut w, N + 0xC, h);
        let after = run("func_80017B34", misc::func_80017B34, &s)?;
        same_memory(&after, &w)?;
    }
}

// ---- func_80017F64: a node's world position and angles ----

const KS: [u32; 3] = [0x800A_87F8, 0x800A_8800, 0x800A_8808];

fn world_model(s: &State) -> State {
    let mut w = s.clone();
    let fr = SP_AT - 0x30;
    saves(&mut w, s, 0x30, &[(0x14, RA), (0x30, A0), (0x34, A1), (0x38, A2)]);
    let n = s.ctx.gpr[A0] as u32;
    call_c(&mut w, 0x30, &[(A3, s.ctx.gpr[A1]), (A1, sext(fr + 0x18)), (A0, sext(n + 0xB0))], None, imports::func_80016F0C);
    let (t, r) = (word(&w, fr + 0x34), word(&w, fr + 0x38));
    for k in 0..3 {
        let x = word(&w, fr + 0x18 + 4 * k);
        wr(&mut w, t + 4 * k, x);
    }
    for k in 0..3 {
        let x = word(&w, fr + 0x24 + 4 * k);
        wr(&mut w, r + 4 * k, x);
    }
    w
}

/// A world matrix: rows from func_8001723C's C (unit rows), or bounded
/// entries, rows with a short or zero xy part.
fn world_matrix() -> BoxedStrategy<[f32; 16]> {
    let rotation = |a: [f32; 3], t: [f32; 3]| {
        let mut s = state(1);
        s.ctx.gpr[A0] = sext(M);
        (s.ctx.gpr[A1], s.ctx.gpr[A2], s.ctx.gpr[A3]) = (bits(a[0]), bits(a[1]), bits(a[2]));
        s.run(oracle::recomp::by_name("func_8001723C").unwrap());
        let mut m = mat(&s, M);
        m[12..15].copy_from_slice(&t);
        m
    };
    prop_oneof![
        3 => (prop::array::uniform3(angle()), prop::array::uniform3(fin())).prop_map(move |(a, t)| rotation(a, t)),
        2 => prop::array::uniform16(fin()),
        1 => (prop::array::uniform16(fin()), prop::array::uniform2(-1.0e-3f32..1.0e-3)).prop_map(|(mut m, s)| { m[4] = s[0]; m[5] = s[1]; m }),
        1 => (prop::array::uniform16(fin()), any::<bool>()).prop_map(|(mut m, z)| { m[4] = 0.0; m[5] = if z { 0.0 } else { -0.0 }; m }),
    ]
    .boxed()
}

/// Returns the input and the state after.
fn world_case(seed: u64, m: &[f32; 16], place: u8, ks: Option<[f64; 3]>) -> Result<(State, State), TestCaseError> {
    let mut s = state(seed);
    if let Some(ks) = ks {
        for (a, k) in KS.iter().zip(ks) {
            wr(&mut s, *a, (k.to_bits() >> 32) as u32);
            wr(&mut s, a + 4, k.to_bits() as u32);
        }
    }
    s.randomise_memory(seed ^ 0x7F64, N, 0x100);
    s.randomise_memory(seed ^ 0x7F65, T, 0x100);
    put(&mut s, N + 0xB0, m);
    let (t, r) = match place {
        0 => (T, T + 4),
        1 => (T + 4, T),
        2 => (T, T + 8),
        3 => (T, T),
        4 => (T + 8, T),
        5 => (N + 0xB0, N + 0xBC),
        _ => (T, R),
    };
    (s.ctx.gpr[A0], s.ctx.gpr[A1], s.ctx.gpr[A2]) = (sext(N), sext(t), sext(r));
    let want = world_model(&s);
    let after = run("func_80017F64", misc::func_80017F64, &s)?;
    same_memory(&after, &want)?;
    Ok((s, after))
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// `t` and `r` apart or overlapping each other (the store order shows),
    /// or over the matrix; the thresholds as in the ROM or positive and
    /// unequal (the third angle then sometimes stays the stale frame word).
    #[test]
    fn func_80017F64(seed: u64, m in world_matrix(), place in prop_oneof![3 => Just(6u8), 2 => 0u8..6],
                     ks in prop_oneof![2 => Just(None), 1 => prop::array::uniform3(1.0e-4f64..2.0).prop_map(Some)]) {
        world_case(seed, &m, place, ks)?;
    }
}

/// The latent QUIRK: thresholds 0.25, 0.5, 1.0 and row 1's xy length 0.5
/// or 0.75 (between the first and the third), so func_80016F0C leaves the
/// third angle unwritten and `r[2]` is the stale frame word; and the
/// ROM's thresholds on the same matrices.
#[test]
fn func_80017F64_stale_angle() {
    for (i, (x, y)) in [(0.5f32, 0.0f32), (0.0, 0.75), (0.3, 0.4)].into_iter().enumerate() {
        let mut m = [0.0f32; 16];
        m[0..3].copy_from_slice(&[0.6, 0.0, 0.8]);
        m[4..7].copy_from_slice(&[x, y, 0.2]);
        m[8..11].copy_from_slice(&[0.0, 0.6, 0.8]);
        m[12..16].copy_from_slice(&[1.0, 2.0, 3.0, 1.0]);
        for place in [6u8, 0, 1] {
            let (s, after) = world_case(0x7F6 + i as u64, &m, place, Some([0.25, 0.5, 1.0])).unwrap_or_else(|e| panic!("{i}: {e}"));
            let (r, stale) = (s.ctx.gpr[A2] as u32, word(&s, SP_AT - 0x30 + 0x2C));
            assert_eq!(word(&after, r + 8), stale, "{i}: the third angle was written");
            world_case(0x7F7 + i as u64, &m, place, None).unwrap_or_else(|e| panic!("{i}: {e}"));
        }
    }
}

// ---- func_8002D4C4: a menu sound at the sound volume ----

const VOLUME: u32 = 0x8011_3685;

fn sound_model(s: &State) -> State {
    let mut w = s.clone();
    saves(&mut w, s, 0x20, &[(0x1C, RA)]);
    let vol = f32::from(byte(&w, VOLUME)) / 255.0;
    let (pitch, vol, keep) = match (s.ctx.gpr[A0] as u32).wrapping_sub(0x4B) {
        0 => (0.5f32, vol, 1u32),
        2 => (0.25, vol, 0),
        4 => (0.125, vol, 1),
        12 => (0.25, (f64::from(vol) * 0.75) as f32, 0),
        _ => (0.125, vol, 0),
    };
    wr(&mut w, SP_AT - 0x20 + 0x10, keep);
    call_c(&mut w, 0x20, &[(A1, 6), (A2, bits(pitch)), (A3, bits(vol))], None, imports::func_80008B14);
    w
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(768))]

    /// Every id of the table and around it, others, ids whose high half
    /// isn't the sign extension (the table uses the low word, the callee the
    /// whole register); every volume byte; the sound slots as they come.
    #[test]
    fn func_8002D4C4(seed: u64, id in prop_oneof![3 => 0x48u64..0x5A, 1 => any::<u32>().prop_map(u64::from), 1 => (any::<u32>(), 0x48u32..0x5A).prop_map(|(h, l)| u64::from(h) << 32 | u64::from(l))],
                     volume in prop_oneof![Just(0u8), Just(255u8), Just(1u8), any::<u8>()]) {
        let mut s = state(seed);
        s.randomise_memory(seed ^ 0xD4C4, 0x800D_2038, 0x100);
        wb(&mut s, VOLUME, volume);
        s.ctx.gpr[A0] = id;
        let want = sound_model(&s);
        let after = run("func_8002D4C4", misc::func_8002D4C4, &s)?;
        same_memory(&after, &want)?;
    }
}

// ---- func_8002D6EC: fit a part, trading in the fitted one ----

const SEL: u32 = 0x8011_A270;
const RECS: u32 = 0x8011_98A8;
const POD: u32 = 0x8011_3E60;
const PARTS: u32 = 0x800A_2DE0;

fn rec(i: u32) -> u32 {
    RECS.wrapping_add(56u32.wrapping_mul(i))
}

fn part(id: u8) -> u32 {
    PARTS.wrapping_add((i32::from(id as i8) * 16) as u32)
}

fn copy56(w: &mut State, from: u32, to: u32) {
    for k in 0..14 {
        let x = word(w, from + 4 * k);
        wr(w, to + 4 * k, x);
    }
}

fn fit_model(s: &State) -> Option<State> {
    let mut w = s.clone();
    let fr = SP_AT - 0x78;
    let i = word(&w, SEL);
    let r = rec(i);
    let v = u32::from(byte(&w, part(byte(&w, r)) + 3));
    // Domain: neither record over the selection word.
    if i == 44 || v == 9 {
        return None;
    }
    let q = rec(35 + v);
    let pv = POD + v;
    let price = word(&w, 0x800D_6CCC);
    let money = word(&w, POD + 0x18).wrapping_sub(price);
    let c = byte(&w, pv + 0x24);
    wr(&mut w, POD + 0x18, money);
    let trade = word(&w, 0x800D_6CC8);
    wr(&mut w, POD + 0x18, money.wrapping_add(trade));
    saves(&mut w, s, 0x78, &[(0x1C, RA), (0x18, S0), (0x78, A0)]);
    let o = s.ctx.gpr[A0] as u32;
    if word(&w, o + 0x38) == 1 {
        let at = 0x8011_A206u32.wrapping_add(3u32.wrapping_mul(word(&w, o + 0x34)));
        if (SEL..SEL + 4).contains(&at) {
            return None;
        }
        wb(&mut w, at, c);
    }
    copy56(&mut w, r, fr + 0x3C);
    copy56(&mut w, q, r);
    copy56(&mut w, fr + 0x3C, q);
    wr(&mut w, fr + 0x24, pv);
    wb(&mut w, fr + 0x3B, v as u8);
    w.ctx.gpr[S0] = sext(q);
    let vec_copy = imports::func_80015288;
    call_c(&mut w, 0x78, &[(A0, sext(fr + 0x2C)), (A1, sext(r + 4))], None, vec_copy);
    wr(&mut w, fr + 0x28, q + 4);
    let r2 = rec(word(&w, SEL)) + 4;
    call_c(&mut w, 0x78, &[(A0, sext(r2)), (A1, sext(q + 4)), (A2, sext(q + 4))], None, vec_copy);
    let q4 = word(&w, fr + 0x28);
    call_c(&mut w, 0x78, &[(A0, sext(q4)), (A1, sext(fr + 0x2C))], None, vec_copy);
    let pv = word(&w, fr + 0x24);
    let cond = byte(&w, q + 1);
    wb(&mut w, pv + 0x24, cond);
    let level = byte(&w, part(byte(&w, q)) + 1);
    wb(&mut w, pv + 0x1D, level);
    let (a, b) = (word(&w, SEL).wrapping_add(0x62), u32::from(byte(&w, fr + 0x3B)) + 0x8E);
    call_c(&mut w, 0x78, &[(A0, sext(a)), (A1, sext(b))], None, imports::func_80051994);
    wr(&mut w, 0x800A_21A8, 1);
    let r3 = rec(word(&w, SEL));
    let e = part(byte(&w, r3));
    let k = byte(&w, word(&w, fr + 0x78) + 0x72) as i8;
    let slot = byte(&w, e + 3);
    // Domain: a racer with in-bound stats, and a slot whose byte writes in
    // func_800519C0 stay below its re-read `slot` word.
    if !(0..24).contains(&k) || slot >= 0x18 {
        return None;
    }
    let (level, cond) = (byte(&w, e + 1), byte(&w, r3 + 1));
    call_c(&mut w, 0x78, &[(A0, sext(k as i32 as u32)), (A1, u64::from(slot)), (A2, u64::from(level)), (A3, u64::from(cond))], None, imports::func_800519C0);
    call_c(&mut w, 0x78, &[], None, imports::func_80029C24);
    Some(w)
}

#[derive(Debug, Clone)]
struct FitCase {
    /// The selection `i` (records 35..41 are the fitted parts: `r = q`).
    sel: u32,
    /// Part ids of the selected record and of every fitted record.
    ids: [u8; 8],
    /// Entries' level and slot bytes written over the ROM's (id, level, slot).
    entries: Vec<(u8, u8, u8)>,
    /// `[o + 0x38]` (1 writes the byte), `[o + 0x34]`, `[o + 0x72]`.
    flag: u32,
    index: u32,
    racer: u8,
    /// The pod's seven conditions, all set to this (the trade-in byte, so a
    /// part id when it lands on an id).
    conds: Option<u8>,
}

fn fit_case() -> BoxedStrategy<FitCase> {
    let id = || prop_oneof![4 => 0u8..42, 1 => any::<u8>()];
    (
        prop_oneof![2 => 0u32..44, 1 => 35u32..42, 1 => 45u32..50],
        prop::array::uniform8(id()),
        prop::collection::vec((0u8..42, any::<u8>(), prop_oneof![3 => 0u8..7, 1 => 0u8..0x18]), 0..4),
        prop_oneof![Just(1u32), Just(0u32), any::<u32>()],
        prop_oneof![3 => 0u32..36, 1 => 37u32..60, 1 => (-300i32..0).prop_map(|k| k as u32)],
        prop_oneof![4 => 0u8..24, 1 => any::<u8>()],
        prop_oneof![Just(None), (0u8..42).prop_map(Some)],
    )
        .prop_map(|(sel, ids, entries, flag, index, racer, conds)| FitCase { sel, ids, entries, flag, index, racer, conds })
        .boxed()
}

fn fit_put(seed: u64, c: &FitCase) -> State {
    let mut s = state(seed);
    s.randomise_memory(seed ^ 0xD6EC, RECS, 0x9E0);
    s.randomise_memory(seed ^ 0xD6ED, POD, 0x40);
    s.randomise_memory(seed ^ 0xD6EE, 0x800D_6CC0, 0x10);
    s.randomise_memory(seed ^ 0xD6EF, O, 0x80);
    s.randomise_memory(seed ^ 0xD6F0, 0x8011_8F90, 0x940);
    for &(id, level, slot) in &c.entries {
        wb(&mut s, part(id) + 1, level);
        wb(&mut s, part(id) + 3, slot);
    }
    wr(&mut s, SEL, c.sel);
    wb(&mut s, rec(c.sel), c.ids[0]);
    for k in 0..7 {
        wb(&mut s, rec(35 + k), c.ids[1 + k as usize]);
    }
    wr(&mut s, O + 0x38, c.flag);
    wr(&mut s, O + 0x34, c.index);
    wb(&mut s, O + 0x72, c.racer);
    if let Some(x) = c.conds {
        for k in 0..7 {
            wb(&mut s, POD + 0x24 + k, x);
        }
    }
    s.ctx.gpr[A0] = sext(O);
    s
}

fn fit_run(seed: u64, c: &FitCase) -> Result<(), TestCaseError> {
    fit_check(&fit_put(seed, c))
}

fn fit_check(s: &State) -> Result<(), TestCaseError> {
    let want = fit_model(s);
    prop_assume!(want.is_some());
    let after = run("func_8002D6EC", misc::func_8002D6EC, s)?;
    same_memory(&after, &want.unwrap())?;
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// Selections apart from and equal to the fitted record, part ids from
    /// the ROM's entries and others (negative ids index before the table),
    /// entries' levels and slots perturbed, the trade-in byte written into
    /// the records or not, racers in and out of the domain.
    #[test]
    fn func_8002D6EC(seed: u64, c in fit_case()) {
        fit_run(seed, &c)?;
    }
}

/// The trade-in byte written over a record's id or condition before the
/// swap (negative `[o + 0x34]` reach the fitted records: the slot was
/// taken from the old id), the selected record the fitted one (`r = q`:
/// in the ROM part `6s + l` has slot `s`, level `l`) or not.
#[test]
fn func_8002D6EC_cases() {
    let mut n = 0;
    for sel in [35u32, 38, 41, 42, 43, 20] {
        for index in -300i32..60 {
            let at = 0x8011_A206u32.wrapping_add((3 * index) as u32);
            let hit = |r: u32| at == r || at == r + 1;
            if !(hit(rec(sel)) || (35..42).any(|k| hit(rec(k)))) {
                continue;
            }
            let c = FitCase { sel, ids: [3, 3, 9, 14, 21, 27, 33, 38], entries: vec![], flag: 1, index: index as u32, racer: 5, conds: Some(9) };
            fit_run(0xD6E0 + n, &c).unwrap_or_else(|e| panic!("{sel} {index}: {e}"));
            n += 1;
        }
    }
    assert!(n >= 20, "{n}");
}

/// The two table words swapped, one of them the selection itself (`i` far
/// below 0): `i` read again after it is the other word.
#[test]
fn func_8002D6EC_selection_swapped() {
    let table = misc::PLAYER_TABLE;
    let sel = (SEL.wrapping_sub(table) as i32 / 4 - 0x62) as u32;
    assert_eq!(table.wrapping_add(4u32.wrapping_mul(sel.wrapping_add(0x62))), SEL);
    let c = FitCase { sel, ids: [3, 3, 9, 14, 21, 27, 33, 38], entries: vec![], flag: 0, index: 0, racer: 5, conds: None };
    let mut s = fit_put(0x2D6E, &c);
    let v = u32::from(byte(&s, part(3) + 3));
    wr(&mut s, table + 4 * (v + 0x8E), 20);
    wb(&mut s, rec(20), 14);
    assert!(fit_model(&s).is_some_and(|w| word(&w, SEL) == 20));
    fit_check(&s).unwrap();
}
