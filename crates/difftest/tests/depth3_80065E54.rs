//! Depth 3 at 0x80065E54..0x8006C950 (game::misc): a pod's pitch and roll
//! eased toward the ground, a beam between a pod's points, a pod's matrix
//! turned by its spin, smoke near a pod, and random sparks on its meters
//! (all **guess**es at the purpose). Recompiled C vs Rust with the callees
//! as C (the osGetCount double under the random number generator's
//! seeding). The models replay the callees' C on a copy of the state in
//! the same order with the same arguments (and the s registers and
//! callee-saved FPRs the port holds), adding the functions' own loads and
//! stores; whole RDRAM (and the result registers) is compared.
//!
//! Thresholds that are ROM data constants are read from baserom.z64 at
//! test time (the data segment is loaded), perturbed in some cases, and
//! written equal to computed values for ties.

// Tests are named after the functions (func_80065E54), capitals included.
#![allow(non_snake_case)]

use difftest::rom::baserom;
use difftest::{compare, hw, State};
use game::imports;
use game::misc;
use game::recomp::{reg::*, RecompFn};
use proptest::prelude::*;
use std::cell::RefCell;

thread_local! {
    /// Paths the models took on this thread (by slot), for the coverage
    /// tests.
    static HITS: RefCell<[u32; 48]> = const { RefCell::new([0; 48]) };
}

fn hit(k: usize) {
    HITS.with(|h| h.borrow_mut()[k] += 1);
}

fn hits(r: std::ops::Range<usize>) -> Vec<u32> {
    HITS.with(|h| h.borrow()[r].to_vec())
}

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

fn wf(s: &mut State, a: u32, v: f32) {
    wr(s, a, v.to_bits());
}

fn wd(s: &mut State, a: u32, v: f64) {
    s.rdram.mem().write_f64(a, v);
}

fn rf(s: &State, a: u32) -> f32 {
    f32::from_bits(word(s, a))
}

fn rd(s: &State, a: u32) -> f64 {
    f64::from_bits(u64::from(word(s, a)) << 32 | u64::from(word(s, a + 4)))
}

fn v3(s: &State, a: u32) -> [f32; 3] {
    [rf(s, a), rf(s, a + 4), rf(s, a + 8)]
}

fn put3(s: &mut State, a: u32, v: [f32; 3]) {
    for (k, x) in v.iter().enumerate() {
        wf(s, a + 4 * k as u32, *x);
    }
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
fn neg(a: f32) -> Option<f32> {
    Some(-ok(a)?)
}
/// `f32(x)` of a double (`cvt.s.d`, a guarded operand).
fn narrow(x: f64) -> Option<f32> {
    (!x.is_nan()).then_some(x as f32)
}
/// A vector whose components are finite (no product of two of them, or
/// with a bounded factor, can make a NaN).
fn finite3(v: [f32; 3]) -> Option<[f32; 3]> {
    v.iter().all(|x| x.is_finite() && x.abs() <= 1.0e15).then_some(v)
}

fn fin() -> BoxedStrategy<f32> {
    prop_oneof![
        4 => -100.0f32..100.0,
        3 => -1.0f32..1.0,
        2 => (-4i32..=4).prop_map(|n| n as f32),
        1 => Just(-0.0f32),
        1 => (1u32..0x0080_0000).prop_map(f32::from_bits),
    ]
    .boxed()
}

fn bits(x: f32) -> u64 {
    sext(x.to_bits())
}

const FRAME_TIME: u32 = 0x8012_0BF0;

fn unit(v: [f32; 3]) -> [f32; 3] {
    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if l == 0.0 {
        [0.0, 1.0, 0.0]
    } else {
        v.map(|x| x / l)
    }
}

fn direction() -> BoxedStrategy<[f32; 3]> {
    prop_oneof![
        4 => prop::array::uniform3(-1.0f32..1.0).prop_map(unit),
        2 => prop::array::uniform3(fin()),
        1 => prop::array::uniform3(prop_oneof![Just(0.0f32), Just(-0.0), Just(1.0), Just(-1.0)]),
    ]
    .boxed()
}

fn frame_time() -> BoxedStrategy<f64> {
    prop_oneof![
        3 => Just(1.0f64 / 60.0),
        3 => 0.001f64..0.1,
        1 => -0.1f64..0.0,
        1 => Just(0.0f64),
        1 => Just(-0.0f64),
        1 => any::<u64>().prop_map(f64::from_bits).prop_filter("moderate", |x| x.abs() < 1.0e6),
    ]
    .boxed()
}

// ---- func_80065E54: pitch and roll eased toward the ground ----

const EO: u32 = 0x8030_0000;
const EA: u32 = 0x8030_0400;
const EB: u32 = 0x8030_0410;
const EC: u32 = 0x8030_0420;
const ED: u32 = 0x8030_0430;
const EOUT: u32 = 0x8030_0440;
const K1: u32 = 0x800A_D484;
const K2: u32 = 0x800A_D488;

/// What a model run saw: the two angles (`y`, `z` before the clamp) and the
/// two lengths.
struct Seen {
    y: f32,
    l1: f32,
    l2: f32,
}

/// The model.
fn ease_model(s: &State) -> Option<(State, Seen)> {
    let mut w = s.clone();
    let fr = SP_AT - 0x60;
    saves(&mut w, s, 0x60, &[(0x64, A1), (0x14, RA), (0x60, A0), (0x68, A2), (0x6C, A3)]);
    let [o, a, b, c] = [A0, A1, A2, A3].map(|r| s.ctx.gpr[r] as u32);
    let (u, v) = (fr + 0x48, fr + 0x54);
    let d = word(&w, SP_AT + 0x10);
    let (p, q, r) = (rf(&w, SP_AT + 0x14), rf(&w, SP_AT + 0x18), rf(&w, SP_AT + 0x1C));
    let out = word(&w, SP_AT + 0x20);
    // U = b x a, normalised or c
    finite3(v3(&w, a))?;
    finite3(v3(&w, b))?;
    call_c(&mut w, 0x60, &[(A0, sext(u)), (A1, sext(b)), (A2, sext(a))], imports::func_80015538);
    finite3(v3(&w, u))?;
    call_c(&mut w, 0x60, &[(A0, sext(u))], imports::func_800153C0);
    let l1 = w.ctx.fpr[0].fl();
    let l = l1;
    if !(l <= rf(&w, K1)) {
        hit(0);
        let k = div(1.0, l)?;
        call_c(&mut w, 0x60, &[(A0, sext(u)), (A1, bits(k)), (A2, sext(u))], imports::func_800155C0);
    } else {
        hit(10);
        for i in 0..3 {
            let x = word(&w, c + 4 * i);
            wr(&mut w, u + 4 * i, x);
        }
    }
    // V = a x U, normalised or b
    finite3(v3(&w, u))?;
    call_c(&mut w, 0x60, &[(A0, sext(v)), (A1, sext(a)), (A2, sext(u))], imports::func_80015538);
    finite3(v3(&w, v))?;
    call_c(&mut w, 0x60, &[(A0, sext(v))], imports::func_800153C0);
    let l2 = w.ctx.fpr[0].fl();
    let l = l2;
    if !(l <= rf(&w, K2)) {
        hit(1);
        let k = div(1.0, l)?;
        call_c(&mut w, 0x60, &[(A0, sext(v)), (A1, bits(k)), (A2, sext(v))], imports::func_800155C0);
    } else {
        hit(11);
        for i in 0..3 {
            let x = word(&w, b + 4 * i);
            wr(&mut w, v + 4 * i, x);
        }
    }
    finite3(v3(&w, v))?;
    finite3(v3(&w, d))?;
    call_c(&mut w, 0x60, &[(A0, sext(v)), (A1, sext(u)), (A2, sext(d)), (A3, sext(fr + 0x2C))], imports::func_80065CD0);
    let y = rf(&w, fr + 0x30);
    let z0 = rf(&w, fr + 0x34);
    let mut z = z0;
    if word(&w, o + 0x64) & 0x400 != 0 {
        if 85.0 < z {
            hit(2);
            z = 85.0;
        }
        wf(&mut w, fr + 0x34, z);
        if z < -85.0 {
            hit(3);
            z = -85.0;
            wf(&mut w, fr + 0x34, z);
        }
    }
    let (oy, oz) = (rf(&w, out + 4), rf(&w, out + 8));
    wf(&mut w, fr + 0x1C, oz);
    let mut dy = sub(y, oy)?;
    let mut dz = sub(z, oz)?;
    if y < oy {
        dy = div(dy, 3.0)?;
    } else if oy < y {
        dy = mul(dy, 0.5)?;
    } else {
        hit(4);
    }
    dz = mul(dz, 0.125)?;
    if word(&w, o + 0x60) & (1 << 26) == 0 {
        let t = div(sub(q, p)?, sub(q, r)?)?;
        if 0.0 < t {
            hit(5);
            if t < 1.0 {
                hit(6);
                dy = mul(dy, t)?;
                dz = mul(dz, t)?;
            }
        } else {
            dz = mul(neg(oz)?, 0.125)?;
            dy = 0.0;
            hit(7);
            if -37.0 < oy {
                hit(8);
                dy = mul(narrow(rd(&w, FRAME_TIME))?, -22.0)?;
            }
            let wv = rf(&w, o + 0x2FC);
            if wv < 0.0 && oy < -10.0 {
                hit(9);
                dy = sub(dy, mul(mul(20.0, wv)?, narrow(rd(&w, FRAME_TIME))?)?)?;
            }
        }
    }
    wf(&mut w, out + 4, add(oy, dy)?);
    let oz = rf(&w, fr + 0x1C);
    wf(&mut w, out + 8, add(oz, dz)?);
    let _ = z0;
    Some((w, Seen { y, l1, l2 }))
}

#[derive(Clone, Debug)]
struct Ease {
    seed: u64,
    a: [f32; 3],
    b: [f32; 3],
    c: [f32; 3],
    d: [f32; 3],
    pqr: [f32; 3],
    out: [f32; 2],
    flags: [u32; 2],
    w: f32,
    dt: f64,
    k: Option<[f32; 2]>,
    /// 0 none; 1 `out.y = y`; 2 `out.y = -37`; 3 `out.y = -10`; 4 `K1 =
    /// |U|`; 5 `K2 = |V|`.
    tie: u8,
}

fn ease_state(e: &Ease) -> State {
    let mut s = state(e.seed);
    s.randomise_memory(e.seed ^ 0x5E54, EO, 0x300);
    s.randomise_memory(e.seed ^ 0x5E55, EOUT, 0x10);
    put3(&mut s, EA, e.a);
    put3(&mut s, EB, e.b);
    put3(&mut s, EC, e.c);
    put3(&mut s, ED, e.d);
    wf(&mut s, EOUT + 4, e.out[0]);
    wf(&mut s, EOUT + 8, e.out[1]);
    wr(&mut s, EO + 0x60, e.flags[0]);
    wr(&mut s, EO + 0x64, e.flags[1]);
    wf(&mut s, EO + 0x2FC, e.w);
    wd(&mut s, FRAME_TIME, e.dt);
    if let Some(k) = e.k {
        wf(&mut s, K1, k[0]);
        wf(&mut s, K2, k[1]);
    }
    wr(&mut s, SP_AT + 0x10, ED);
    for (i, x) in e.pqr.iter().enumerate() {
        wf(&mut s, SP_AT + 0x14 + 4 * i as u32, *x);
    }
    wr(&mut s, SP_AT + 0x20, EOUT);
    (s.ctx.gpr[A0], s.ctx.gpr[A1], s.ctx.gpr[A2], s.ctx.gpr[A3]) = (sext(EO), sext(EA), sext(EB), sext(EC));
    match e.tie {
        1 | 4 | 5 => {
            if let Some((_, seen)) = ease_model(&s) {
                match e.tie {
                    1 => wf(&mut s, EOUT + 4, seen.y),
                    4 => wf(&mut s, K1, seen.l1),
                    _ => wf(&mut s, K2, seen.l2),
                }
            }
        }
        2 => wf(&mut s, EOUT + 4, -37.0),
        3 => wf(&mut s, EOUT + 4, -10.0),
        _ => {}
    }
    s
}

fn ease_case(e: &Ease) -> Result<bool, TestCaseError> {
    let s = ease_state(e);
    let Some((want, _)) = ease_model(&s) else { return Ok(false) };
    let after = run("func_80065E54", misc::func_80065E54, &s)?;
    same_memory(&after, &want)?;
    Ok(true)
}

fn ease_strategy() -> BoxedStrategy<Ease> {
    let level = prop_oneof![3 => -100.0f32..100.0, 1 => -50.0f32..0.0, 1 => fin()];
    let pqr = prop_oneof![
        3 => prop::array::uniform3(fin()),
        1 => (fin(), fin()).prop_map(|(p, r)| [p, p, r]),
        1 => (fin(), fin()).prop_map(|(p, q)| [p, q, p]),
        1 => (fin(), fin()).prop_map(|(p, q)| [p, q, q]),
    ];
    let flags = prop::array::uniform2(prop_oneof![any::<u32>(), Just(0u32), Just(u32::MAX), Just(0x400u32), Just(1u32 << 26)]);
    let w = prop_oneof![2 => -100.0f32..100.0, 1 => Just(0.0f32), 1 => Just(-0.0f32), 1 => fin()];
    let k = prop::option::of(prop::array::uniform2(prop_oneof![0.0f32..2.0, Just(1.0f32), Just(0.0f32), Just(-1.0f32)]));
    (
        (any::<u64>(), direction(), direction(), direction(), prop::array::uniform3(fin())),
        (pqr, prop::array::uniform2(level), flags, w, frame_time(), k, prop_oneof![3 => Just(0u8), 1 => 1u8..6]),
    )
        .prop_map(|((seed, a, b, c, d), (pqr, out, flags, w, dt, k, tie))| Ease { seed, a, b, c, d, pqr, out, flags, w, dt, k, tie })
        .boxed()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(768))]

    /// Unit and other vectors (axis-aligned, zero and signed zeros among
    /// them, so both lengths fall below their thresholds sometimes), the
    /// clamp and the bit-26 test both ways, `t` at 0, 1 and `0 / 0`, the
    /// levels around -37 and -10 (also exactly) and at `y`, `w` of both
    /// signs and zeros, frame times of both signs and zeros, `K1`, `K2`
    /// perturbed.
    #[test]
    fn func_80065E54(e in ease_strategy()) {
        let ran = ease_case(&e)?;
        prop_assume!(ran);
    }
}

/// Every path of the model is reached by the strategy (model only).
#[test]
fn coverage_80065E54() {
    use proptest::strategy::ValueTree;
    use proptest::test_runner::TestRunner;
    let mut runner = TestRunner::deterministic();
    let mut ran = 0;
    for _ in 0..1500 {
        let e = ease_strategy().new_tree(&mut runner).unwrap().current();
        ran += usize::from(ease_model(&ease_state(&e)).is_some());
    }
    let h = hits(0..12);
    println!("{ran} of 1500 in the domain; paths {h:?}");
    assert!(ran > 1200);
    assert!(h.iter().all(|&n| n > 10), "{h:?}");
}

/// Ties the strategy rarely builds: `out.y = y` with bit 26 set (the
/// equal case leaves `f10 = out.z`, the `oy < y` path 0.5); `w = -0` with
/// a zero frame time on the settling path (`dy = -0`, so `dy - (20 w) T`
/// is +0 only when `w` counts as negative); `t = 0` and `t = 1`; `|U| =
/// K1` and `|V| = K2` with axis vectors.
#[test]
fn func_80065E54_cases() {
    let base = Ease {
        seed: 0x5E54,
        a: [0.6, 0.8, 0.0],
        b: [0.0, 0.0, 1.0],
        c: [1.0, 0.0, 0.0],
        d: [0.3, -0.4, 0.5],
        pqr: [1.0, 3.0, 5.0],
        out: [-20.0, 7.5],
        flags: [0, 0],
        w: -2.0,
        dt: 1.0 / 60.0,
        k: None,
        tie: 0,
    };
    let mut cases = vec![base.clone()];
    for flags in [[1u32 << 26, 0x400], [0, 0x400], [1 << 26, 0]] {
        cases.push(Ease { flags, tie: 1, ..base.clone() });
    }
    for out in [[-20.0f32, 7.5], [-30.0, -7.5], [-5.0, 1.0]] {
        cases.push(Ease { pqr: [2.0, 2.0, 5.0], w: -0.0, dt: 0.0, out, ..base.clone() });
        cases.push(Ease { pqr: [2.0, 2.0, 5.0], w: 0.0, dt: 0.0, out, ..base.clone() });
    }
    cases.push(Ease { pqr: [2.0, 3.0, 2.0], ..base.clone() });
    cases.push(Ease { pqr: [2.0, 3.0, 3.0], ..base.clone() });
    for tie in [4u8, 5] {
        cases.push(Ease { tie, ..base.clone() });
        cases.push(Ease { tie, a: [1.0, 0.0, 0.0], b: [0.0, 1.0, 0.0], ..base.clone() });
    }
    for (i, e) in cases.iter().enumerate() {
        assert!(ease_case(e).unwrap_or_else(|err| panic!("{i}: {err}")), "{i}: outside the domain");
    }
}

// ---- the random number generator (func_80082BE0) ----

const SEEDED: u32 = 0x800A_6770;
const RSTATE: u32 = 0x8012_0C30;
const MUL: u32 = 0x41C6_4E6D;

fn inverse(a: u32) -> u32 {
    // Newton's iteration for the inverse of an odd number mod 2^32.
    let mut x = a;
    for _ in 0..5 {
        x = x.wrapping_mul(2u32.wrapping_sub(a.wrapping_mul(x)));
    }
    x
}

/// The generator's state: seeded or not (then the tick count from the
/// osGetCount double, `count`), and a state whose next value is `next`
/// (`x`, the output `|x|`) or a random one.
#[derive(Clone, Debug)]
struct Gen {
    seeded: u8,
    next: Option<u32>,
    state0: u32,
    count: u32,
}

fn gen() -> BoxedStrategy<Gen> {
    (
        prop_oneof![3 => Just(1u8), 1 => Just(0u8), 1 => any::<u8>()],
        prop_oneof![2 => Just(None), 1 => any::<u32>().prop_map(Some)],
        any::<u32>(),
        any::<u32>(),
    )
        .prop_map(|(seeded, next, state0, count)| Gen { seeded, next, state0, count })
        .boxed()
}

fn put_gen(s: &mut State, g: &Gen) {
    s.rdram.mem().write_u8(SEEDED, g.seeded);
    let x0 = match g.next {
        Some(n) if g.seeded != 0 => n.wrapping_sub(0x3039).wrapping_mul(inverse(MUL)),
        _ => g.state0,
    };
    wr(s, RSTATE, x0);
}

/// `f32(r) / 2^31` as the C computes it (`cvt.s.w` rounded to nearest).
fn unit_of(r: u64) -> f32 {
    (r as u32 as i32) as f32 / 2_147_483_648.0f32
}

// ---- func_80067718: a flickering flame ----

const FO: u32 = 0x8030_0000;
const FP: u32 = 0x8031_8000;
const FD: u32 = 0x8031_8010;
const FLAME_D: u32 = 0x800A_D4D0;
const FLAME_K: u32 = 0x800A_D4D8;

fn flame_model(s: &State) -> Option<State> {
    let mut w = s.clone();
    let fr = SP_AT - 0x38;
    saves(&mut w, s, 0x38, &[(0x1C, RA), (0x38, A0), (0x40, A2), (0x44, A3)]);
    let o = s.ctx.gpr[A0] as u32;
    let x = f32::from_bits(s.ctx.gpr[A1] as u32);
    let k = s.ctx.gpr[A2] as u32;
    let p = s.ctx.gpr[A3] as u32;
    let d = word(&w, SP_AT + 0x10);
    let which = word(&w, SP_AT + 0x14);
    let (mask, row) = if which == 1 { (0x1000_0000u32, 0x41u32) } else { (0x2000_0000, 0x42) };
    wr(&mut w, fr + 0x24, mask);
    ok(x)?;
    let mut h = if rd(&w, FLAME_D) < f64::from(x) { rf(&w, FLAME_K) } else { x };
    let mut wv = x;
    wr(&mut w, fr + 0x28, row);
    wf(&mut w, fr + 0x34, h);
    wf(&mut w, fr + 0x3C, x);
    wf(&mut w, fr + 0x30, wv);
    let r = call_c(&mut w, 0x38, &[], imports::func_80082BE0);
    if f64::from(unit_of(r)) < 0.5 {
        hit(12);
        let r2 = call_c(&mut w, 0x38, &[], imports::func_80082BE0);
        let sc = add(mul(unit_of(r2), 0.5)?, 0.25)?;
        h = mul(h, sc)?;
        wv = mul(x, sc)?;
    }
    let mm = o.wrapping_add(row << 6).wrapping_add(0x350);
    wr(&mut w, fr + 0x20, mm);
    wf(&mut w, fr + 0x34, h);
    wf(&mut w, fr + 0x30, wv);
    wr(&mut w, fr + 0x10, k);
    // the look-at's domain: its inputs finite (bounded by the strategy)
    finite3(v3(&w, p))?;
    finite3(v3(&w, d))?;
    finite3(v3(&w, o + 0x30))?;
    ok(f32::from_bits(k))?;
    call_c(&mut w, 0x38, &[(A0, sext(mm)), (A1, sext(p)), (A2, sext(d)), (A3, sext(o + 0x30))], imports::func_80082440);
    for i in 0..3 {
        finite3(v3(&w, mm + 0x10 * i))?;
        // the fourth word of the row (the look-at doesn't write it) is
        // scaled too
        ok(rf(&w, mm + 0x10 * i + 0xC))?;
    }
    ok(h)?;
    ok(wv)?;
    wr(&mut w, fr + 0x10, mm);
    call_c(&mut w, 0x38, &[(A0, sext(mm)), (A1, bits(wv)), (A2, bits(h)), (A3, bits(h))], imports::func_80017918);
    let fl = word(&w, o + 0x60);
    wr(&mut w, o + 0x60, fl | mask);
    Some(w)
}

#[derive(Clone, Debug)]
struct Flame {
    seed: u64,
    x: f32,
    k: f32,
    p: [f32; 3],
    d: [f32; 3],
    up: [f32; 3],
    which: u32,
    gen: Gen,
    consts: Option<(f64, f32)>,
    /// `D` written as `f64(x)`.
    tie: bool,
    /// `p` placed over the matrix (the look-at reads it after its first
    /// stores).
    alias: bool,
}

fn flame_case(c: &Flame) -> Result<bool, TestCaseError> {
    let _count = hw::install_count(vec![c.gen.count]);
    let mut s = state(c.seed);
    s.randomise_memory(c.seed ^ 0x7718, FO, 0x1420);
    s.randomise_memory(c.seed ^ 0x7719, FP, 0x20);
    let row = if c.which == 1 { 0x41u32 } else { 0x42 };
    let mm = FO + (row << 6) + 0x350;
    let p = if c.alias { mm + 0x30 } else { FP };
    put3(&mut s, p, c.p);
    put3(&mut s, FD, c.d);
    put3(&mut s, FO + 0x30, c.up);
    if c.seed % 4 != 0 {
        // the rows' fourth words (left as they are by the look-at, then
        // scaled): finite, or the background's bits
        for i in 0..3 {
            wf(&mut s, mm + 0x10 * i + 0xC, (c.seed >> (8 * i)) as u8 as f32 - 128.0);
        }
    }
    put_gen(&mut s, &c.gen);
    if let Some((d, k)) = c.consts {
        wd(&mut s, FLAME_D, d);
        wf(&mut s, FLAME_K, k);
    }
    if c.tie {
        wd(&mut s, FLAME_D, f64::from(c.x));
    }
    wr(&mut s, SP_AT + 0x10, FD);
    wr(&mut s, SP_AT + 0x14, c.which);
    (s.ctx.gpr[A0], s.ctx.gpr[A1], s.ctx.gpr[A2], s.ctx.gpr[A3]) = (sext(FO), bits(c.x), bits(c.k), sext(p));
    let Some(want) = flame_model(&s) else { return Ok(false) };
    let after = run("func_80067718", misc::func_80067718, &s)?;
    same_memory(&after, &want)?;
    Ok(true)
}

fn flame_strategy() -> BoxedStrategy<Flame> {
    let which = prop_oneof![2 => Just(1u32), 1 => Just(0u32), 1 => Just(2u32), 1 => Just(u32::MAX), 1 => any::<u32>()];
    let consts = prop::option::of((prop_oneof![-10.0f64..10.0, Just(0.0f64)], fin()));
    // outputs near 0.5 (2^30 and its neighbours; 2^30 - 32 rounds to 2^30)
    let edge = prop_oneof![Just(0x4000_0000u32), Just(0x3FFF_FFE0u32), Just(0x3FFF_FFC0u32), Just(0x3FFF_FFDFu32), Just(0xC000_0000u32)];
    let gen = prop_oneof![3 => gen(), 1 => (edge, any::<u32>()).prop_map(|(n, count)| Gen { seeded: 1, next: Some(n), state0: 0, count })];
    (
        (any::<u64>(), fin(), fin(), prop::array::uniform3(fin()), direction(), direction()),
        (which, gen, consts, prop_oneof![4 => Just(false), 1 => Just(true)], prop_oneof![5 => Just(false), 1 => Just(true)]),
    )
        .prop_map(|((seed, x, k, p, d, up), (which, gen, consts, tie, alias))| Flame { seed, x, k, p, d, up, which, gen, consts, tie, alias })
        .boxed()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// Lengths of all signs (subnormals, zeros), both slots and other
    /// `which`, the generator seeded or not and forced to outputs at the
    /// 0.5 test (`2^30` and the floats around it), the ROM's `D` and cap
    /// perturbed and `D` tied to `x`, `p` placed over the matrix.
    #[test]
    fn func_80067718(c in flame_strategy()) {
        let ran = flame_case(&c)?;
        prop_assume!(ran);
    }
}

// ---- func_80067C70: a pod's orientation turned by three angles ----

const TO: u32 = 0x8030_0000;
const TPOS: u32 = 0x8032_0000;
const TANG: u32 = 0x8032_0010;
const TURN_K: u32 = 0x800A_D4E8;
const POLE_UP: u32 = 0x800A_8810;
const POLE_DOWN: u32 = 0x800A_8814;

/// The angles' domain (func_80014CC0 and the sine and cosine below it).
fn moderate(x: f32) -> bool {
    x.abs() < 1.0e5
}

/// `func_80014CC0(a)` run on `w` (sine into `sp + so`, cosine `sp + co`
/// of the frame `SP_AT - frame`), `regs` held.
fn sincos(w: &mut State, frame: u32, a: f32, so: u32, co: u32, regs: &[(usize, u64)]) -> Option<(f32, f32)> {
    if !moderate(a) {
        return None;
    }
    let fr = SP_AT - frame;
    w.ctx.fpr[12].set_fl(a);
    let mut args = regs.to_vec();
    args.extend([(A1, sext(fr + so)), (A2, sext(fr + co))]);
    call_c(w, frame, &args, imports::func_80014CC0);
    Some((rf(w, fr + so), rf(w, fr + co)))
}

/// Whether func_800175E0(a, x, y, z) keeps every operand from NaN: its
/// guarded arithmetic redone, with its sine and cosine from
/// func_80014CC0's C on a scratch copy.
fn axis_ok(w: &State, a: f32, x: f32, y: f32, z: f32) -> bool {
    let mut t = w.clone();
    let Some((sn, c)) = sincos(&mut t, 0x800, a, 0x100, 0x104, &[]) else { return false };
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

/// A row turned about z: `(c R.x - R.y s, R.y c + s R.x, R.z)`.
fn turn_z(r: [f32; 3], s: f32, c: f32) -> Option<[f32; 3]> {
    Some([sub(mul(c, r[0])?, mul(r[1], s)?)?, add(mul(r[1], c)?, mul(s, r[0])?)?, r[2]])
}

fn turn_model(s: &State) -> Option<State> {
    let mut w = s.clone();
    let fr = SP_AT - 0x200;
    saves(&mut w, s, 0x200, &[(0x24, RA), (0x20, S0), (0x204, A1), (0x208, A2)]);
    let [o, pos, a] = [A0, A1, A2].map(|r| s.ctx.gpr[r] as u32);
    let held = [(S0, sext(o))];
    let r = [v3(&w, o + 0x20), v3(&w, o + 0x30), v3(&w, o + 0x40)];
    for (i, row) in r.iter().enumerate() {
        put3(&mut w, fr + 0x80 + 0x10 * i as u32, *row);
    }
    let n = word(&w, o + 0x1998) as i32;
    let e = div(sub(n as f32, 400.0)?, 600.0)?;
    let simple = !(f64::from(e) < 1.0) && word(&w, o + 0x60) & 0x20 == 0 && word(&w, o + 0x64) & (1 << 26) == 0;
    let new = if simple {
        hit(13);
        let a0 = rf(&w, a);
        let (sn, c) = sincos(&mut w, 0x200, a0, 0x58, 0x54, &held)?;
        [turn_z(r[0], sn, c)?, turn_z(r[1], sn, c)?, turn_z(r[2], sn, c)?]
    } else {
        // the horizontal axis
        let l = add(mul(r[1][1], r[1][1])?, mul(neg(r[1][0])?, neg(r[1][0])?)?)?.sqrt();
        let (hx, hy, l) = if !(l < rf(&w, TURN_K)) {
            hit(14);
            (div(r[1][1], l)?, neg(r[1][0])?, l)
        } else {
            hit(15);
            let l2 = add(mul(r[2][1], r[2][1])?, mul(neg(r[2][0])?, neg(r[2][0])?)?)?.sqrt();
            (div(r[2][1], l2)?, neg(r[2][0])?, l2)
        };
        let hy = div(hy, l)?;
        ok(hx)?;
        ok(hy)?;
        wf(&mut w, fr + 0x10, r[1][2]);
        wf(&mut w, fr + 0x44, hx);
        wf(&mut w, fr + 0x40, hy);
        // Q: the rotation about R1 by a[2]
        let a2 = rf(&w, a + 8);
        if !axis_ok(&w, a2, r[1][0], r[1][1], r[1][2]) {
            return None;
        }
        let q = fr + 0x180;
        let a2w = word(&w, a + 8);
        call_c(&mut w, 0x200, &[held[0], (A0, sext(q)), (A1, sext(a2w)), (A2, sext(r[1][0].to_bits())), (A3, sext(r[1][1].to_bits()))], imports::func_800175E0);
        let qm: Vec<[f32; 3]> = (0..3).map(|i| v3(&w, q + 0x10 * i)).collect();
        // P: the rotation about (hx, hy, 0) by a[1]
        let a1 = rf(&w, a + 4);
        let (s1, c1) = sincos(&mut w, 0x200, a1, 0x4C, 0x50, &held)?;
        let (xx, yy) = (mul(hx, hx)?, mul(hy, hy)?);
        let p00 = add(xx, mul(c1, yy)?)?;
        let p11 = add(yy, mul(c1, xx)?)?;
        let p01 = mul(sub(1.0, c1)?, mul(hx, hy)?)?;
        let p02 = neg(mul(s1, hy)?)?;
        let p12 = mul(s1, hx)?;
        let p20 = neg(p02)?;
        let p21 = neg(p12)?;
        let pm = [[p00, p01, p02], [p01, p11, p12], [p20, p21, c1]];
        for (i, row) in pm.iter().enumerate() {
            put3(&mut w, fr + 0x1C0 + 0x10 * i as u32, *row);
        }
        // T = Q P
        let mut t = [[0.0f32; 3]; 3];
        for i in 0..3 {
            for j in 0..3 {
                t[i][j] = add(mul(qm[i][2], pm[2][j])?, add(mul(pm[0][j], qm[i][0])?, mul(pm[1][j], qm[i][1])?)?)?;
            }
            put3(&mut w, fr + 0xC0 + 0x10 * i as u32, t[i]);
        }
        // U: T's rows turned about z by a[0]
        let a0 = rf(&w, a);
        let (sn, c) = sincos(&mut w, 0x200, a0, 0x58, 0x54, &held)?;
        let u = [turn_z(t[0], sn, c)?, turn_z(t[1], sn, c)?, turn_z(t[2], sn, c)?];
        for (i, row) in u.iter().enumerate() {
            put3(&mut w, fr + 0x100 + 0x10 * i as u32, *row);
        }
        wf(&mut w, fr + 0x28, p12);
        wf(&mut w, fr + 0x2C, c);
        wf(&mut w, fr + 0x30, u[0][0]);
        let mut new = [[0.0f32; 3]; 3];
        for i in 0..3 {
            for j in 0..3 {
                new[i][j] = add(mul(r[i][2], u[2][j])?, add(mul(u[0][j], r[i][0])?, mul(u[1][j], r[i][1])?)?)?;
            }
        }
        new
    };
    for (i, row) in new.iter().enumerate() {
        put3(&mut w, o + 0x20 + 0x10 * i as u32, *row);
    }
    let k = word(&w, o + 0x1E6C).wrapping_sub(1);
    wr(&mut w, o + 0x1E6C, k);
    if (k as i32) < 0 {
        hit(16);
        for i in 0..3 {
            finite3(v3(&w, o + 0x20 + 0x10 * i))?;
            call_c(&mut w, 0x200, &[held[0], (A0, sext(o + 0x20 + 0x10 * i))], imports::func_800154D0);
        }
        wr(&mut w, o + 0x1E6C, 8);
    }
    for i in 0..3 {
        let x = word(&w, pos + 4 * i);
        wr(&mut w, o + 0x50 + 4 * i, x);
    }
    Some(w)
}

#[derive(Clone, Debug)]
struct Turn {
    seed: u64,
    rows: [[f32; 3]; 3],
    ang: [f32; 3],
    n: u32,
    flags: [u32; 2],
    count: u32,
    k: Option<f32>,
    /// 0 apart; 1 `pos` over the first row, 2 over the third.
    place: u8,
    /// `K` written equal to `|(R1.y, -R1.x)|`.
    tie: bool,
}

/// A rotation's rows (from three angles), or rows of anything.
fn rows() -> BoxedStrategy<[[f32; 3]; 3]> {
    prop_oneof![
        3 => prop::array::uniform3(-180.0f32..180.0).prop_map(|[a, b, c]| {
            let (sa, ca) = a.to_radians().sin_cos();
            let (sb, cb) = b.to_radians().sin_cos();
            let (sc, cc) = c.to_radians().sin_cos();
            [[ca * cb, sa * cb, -sb], [ca * sb * sc - sa * cc, sa * sb * sc + ca * cc, cb * sc], [ca * sb * cc + sa * sc, sa * sb * cc - ca * sc, cb * cc]]
        }),
        1 => prop::array::uniform3(prop::array::uniform3(fin())),
        1 => prop::array::uniform3(prop::array::uniform3(prop_oneof![Just(0.0f32), Just(-0.0), Just(1.0), Just(-1.0)])),
    ]
    .boxed()
}

fn angle() -> BoxedStrategy<f32> {
    prop_oneof![4 => -360.0f32..360.0, 1 => -5.0f32..5.0, 1 => (-4i32..=4).prop_map(|n| 90.0 * n as f32), 1 => fin()].boxed()
}

fn turn_strategy() -> BoxedStrategy<Turn> {
    let n = prop_oneof![2 => 900u32..1100, 1 => Just(1000u32), 1 => Just(999u32), 1 => any::<u32>(), 1 => 0u32..2000];
    let flags = prop::array::uniform2(prop_oneof![any::<u32>(), Just(0u32), Just(0x20u32), Just(1u32 << 26)]);
    let count = prop_oneof![2 => 0u32..10, 1 => Just(0u32), 1 => Just(0x8000_0000u32), 1 => any::<u32>()];
    (
        (any::<u64>(), rows(), prop::array::uniform3(angle()), n, flags),
        (count, prop::option::of(prop_oneof![3 => 0.0f32..1.0, 1 => Just(0.0f32), 1 => Just(-1.0f32), 2 => Just(2.0f32)]), prop_oneof![6 => Just(0u8), 1 => 1u8..3], prop_oneof![5 => Just(false), 1 => Just(true)]),
    )
        .prop_map(|((seed, rows, ang, n, flags), (count, k, place, tie))| Turn { seed, rows, ang, n, flags, count, k, place, tie })
        .boxed()
}

fn turn_case(c: &Turn) -> Result<bool, TestCaseError> {
    let mut s = state(c.seed);
    s.randomise_memory(c.seed ^ 0xC70, TO, 0x60);
    s.randomise_memory(c.seed ^ 0xC71, TPOS, 0x20);
    for (i, row) in c.rows.iter().enumerate() {
        put3(&mut s, TO + 0x20 + 0x10 * i as u32, *row);
    }
    put3(&mut s, TANG, c.ang);
    wr(&mut s, TO + 0x1998, c.n);
    wr(&mut s, TO + 0x60, c.flags[0]);
    wr(&mut s, TO + 0x64, c.flags[1]);
    wr(&mut s, TO + 0x1E6C, c.count);
    if let Some(k) = c.k {
        wf(&mut s, TURN_K, k);
    }
    if c.tie {
        let r1 = c.rows[1];
        wf(&mut s, TURN_K, (r1[1] * r1[1] + (-r1[0]) * (-r1[0])).sqrt());
    }
    let pos = match c.place {
        1 => TO + 0x20,
        2 => TO + 0x44,
        _ => TPOS,
    };
    (s.ctx.gpr[A0], s.ctx.gpr[A1], s.ctx.gpr[A2]) = (sext(TO), sext(pos), sext(TANG));
    let Some(want) = turn_model(&s) else { return Ok(false) };
    let after = run("func_80067C70", misc::func_80067C70, &s)?;
    same_memory(&after, &want)?;
    Ok(true)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(768))]

    /// Rotations and other rows (axis-aligned and zero among them, so the
    /// horizontal axis falls back to the third row), angles of all sizes,
    /// `n` around 1000 (where `e` reaches 1.0) and anywhere, both flag bits,
    /// the counter at 0, 1, `0x80000000` (the decrement wraps to a positive
    /// word) and anywhere, `K` perturbed (2.0 sends rotations to the
    /// fallback axis) and tied to the length, `pos` over
    /// the rows (it is read after they are written).
    #[test]
    fn func_80067C70(c in turn_strategy()) {
        let ran = turn_case(&c)?;
        prop_assume!(ran);
    }
}

// ---- func_8006ABD0: smoke near a pod ----

const SO: u32 = 0x8030_0000;
const SPOS: u32 = 0x8032_0000;
const POOL_LIST: u32 = 0x8031_0000;
const POOL_DESC: u32 = 0x8031_0100;
const POOL_ELEMS: u32 = 0x8031_1000;
const ELEM_SIZE: u32 = 0x100;
const SMOK: u32 = 0x536D_6F6B;
const SMOKE_K: u32 = 0x800A_D5B8;

#[derive(Clone, Debug)]
struct Puff {
    /// Offset from `pos`.
    at: [f32; 3],
    kind: u32,
    size: f32,
    skip: bool,
}

#[derive(Clone, Debug)]
struct Smoke {
    seed: u64,
    pos: [f32; 3],
    puffs: Vec<Puff>,
    /// Pool id `"Smok"` or another, enabled or not.
    pool: (bool, bool),
    flags: u32,
    v: f32,
    dt: f64,
    o74: f32,
    row: [f32; 3],
    k: Option<f32>,
    gen: Gen,
    /// 0 none; 1 `v = F`, 2 `v = -F` (with bit 4 and a zero frame time
    /// the decay leaves `v`); 3 `K = |N|`.
    tie: u8,
}

/// What a smoke model run saw: the push `F` and `|N|`, when it got there.
#[derive(Default)]
struct SmokeSeen {
    f: Option<f32>,
    len: Option<f32>,
}

fn smoke_model(s: &State) -> Option<(State, SmokeSeen)> {
    let mut seen = SmokeSeen::default();
    let mut w = s.clone();
    let fr = SP_AT - 0x98;
    saves(&mut w, s, 0x98, &[(0x2C, RA), (0x28, S0)]);
    wf(&mut w, fr + 0x44, 1.0);
    let o = s.ctx.gpr[A0] as u32;
    let held = [(S0, sext(o))];
    let flags = word(&w, o + 0x64);
    if flags & 0x10 != 0 {
        let v = rf(&w, o + 0x1FC);
        let t = narrow(rd(&w, FRAME_TIME))?;
        wf(&mut w, o + 0x24C, 0.25);
        if !(0.0 < v) {
            hit(17);
            wf(&mut w, o + 0x1FC, add(v, mul(100.0, t)?)?);
            if 0.0 < rf(&w, o + 0x1FC) {
                hit(18);
                wf(&mut w, o + 0x1FC, 0.0);
                let x = word(&w, o + 0x64);
                wr(&mut w, o + 0x64, x & !0x10);
            }
        } else {
            wf(&mut w, o + 0x1FC, sub(v, mul(100.0, t)?)?);
            if rf(&w, o + 0x1FC) < 0.0 {
                hit(19);
                wf(&mut w, o + 0x1FC, 0.0);
                let x = word(&w, o + 0x64);
                wr(&mut w, o + 0x64, x & !0x10);
            }
        }
    }
    for (off, v) in [(0x10, 1), (0x14, fr + 0x80), (0x18, fr + 0x64), (0x1C, fr + 0x50)] {
        wr(&mut w, fr + off, v);
    }
    let n = call_c(&mut w, 0x98, &[held[0], (A0, sext(SMOK)), (A1, s.ctx.gpr[A1]), (A2, bits(75.0 * 75.0)), (A3, 0)], imports::func_8003FDCC);
    if (n as i64) <= 0 {
        return Some((w, seen));
    }
    let d = ok(rf(&w, fr + 0x80))?.sqrt();
    let e = word(&w, fr + 0x50);
    wf(&mut w, fr + 0x7C, d);
    let push = match word(&w, e + 0x60) {
        1 => true,
        2 => {
            if rf(&w, e + 0x68) < 2.0 {
                false
            } else {
                hit(20);
                wf(&mut w, fr + 0x44, -1.0);
                if d < 30.0 {
                    let r = call_c(&mut w, 0x98, &held, imports::func_80082BE0);
                    if f64::from(unit_of(r)) < 0.25 {
                        hit(21);
                        let r2 = call_c(&mut w, 0x98, &held, imports::func_80082BE0);
                        let i = add(mul(unit_of(r2), 7.0)?, 0.5)? as i32;
                        hit(31 + i as usize);
                        let i = if i < 6 { i } else { 0 };
                        let q = o.wrapping_add(4 * i as u32) + 0x2A0;
                        let x = word(&w, q);
                        wr(&mut w, q, x | 8);
                    }
                }
                true
            }
        }
        _ => false,
    };
    if !push {
        return Some((w, seen));
    }
    let f0 = mul(div(sub(75.0, d)?, 70.0)?, rf(&w, o + 0x74))?;
    let dv = v3(&w, fr + 0x64);
    wf(&mut w, fr + 0x60, 0.0);
    wf(&mut w, fr + 0x58, dv[1]);
    wf(&mut w, fr + 0x5C, neg(dv[0])?);
    wf(&mut w, fr + 0x90, f0);
    finite3(v3(&w, fr + 0x58))?;
    call_c(&mut w, 0x98, &[held[0], (A0, sext(fr + 0x58))], imports::func_800154D0);
    let len = w.ctx.fpr[0].fl();
    seen.len = Some(len);
    let f = if !(len < rf(&w, SMOKE_K)) {
        hit(28);
        let nv = v3(&w, fr + 0x58);
        let r0 = v3(&w, o + 0x20);
        let dot = add(add(mul(nv[0], r0[0])?, mul(nv[1], r0[1])?)?, mul(nv[2], r0[2])?)?;
        mul(f0, neg(dot)?)?
    } else {
        1.0
    };
    seen.f = Some(f);
    let g = rf(&w, fr + 0x44);
    let flags = word(&w, o + 0x64);
    if flags & 0x10 == 0 {
        let v = mul(f, g)?;
        wr(&mut w, o + 0x64, flags | 0x10);
        wf(&mut w, o + 0x1FC, v);
    } else {
        let af = if f < 0.0 { neg(f)? } else { f };
        let v = rf(&w, o + 0x1FC);
        let av = if v < 0.0 { neg(v)? } else { v };
        if av < af {
            hit(29);
            wf(&mut w, o + 0x1FC, mul(f, g)?);
        }
    }
    Some((w, seen))
}

fn put_smoke(c: &Smoke) -> State {
    let mut s = state(c.seed);
    s.randomise_memory(c.seed ^ 0xABD0, SO, 0x300);
    s.randomise_memory(c.seed ^ 0xABD1, POOL_LIST, 0x200);
    s.randomise_memory(c.seed ^ 0xABD2, POOL_ELEMS, ELEM_SIZE * c.puffs.len() as u32);
    wr(&mut s, 0x800A_2170, POOL_LIST);
    wr(&mut s, POOL_LIST, POOL_DESC);
    wr(&mut s, POOL_LIST + 4, 0);
    wr(&mut s, POOL_DESC, if c.pool.0 { SMOK } else { SMOK ^ 1 });
    let d4 = word(&s, POOL_DESC + 4);
    wr(&mut s, POOL_DESC + 4, if c.pool.1 { d4 | 1 } else { d4 & !1 });
    wr(&mut s, POOL_DESC + 8, c.puffs.len() as u32);
    wr(&mut s, POOL_DESC + 0xC, ELEM_SIZE);
    wr(&mut s, POOL_DESC + 0x10, POOL_ELEMS);
    for (k, p) in c.puffs.iter().enumerate() {
        let e = POOL_ELEMS + ELEM_SIZE * k as u32;
        wr(&mut s, e, SMOK);
        let h = word(&s, e + 4);
        wr(&mut s, e + 4, if p.skip { h | 0x100 } else { h & !0x100 });
        put3(&mut s, e + 0x50, [0, 1, 2].map(|i| c.pos[i] + p.at[i]));
        wr(&mut s, e + 0x60, p.kind);
        wf(&mut s, e + 0x68, p.size);
    }
    put3(&mut s, SPOS, c.pos);
    wr(&mut s, SO + 0x64, c.flags);
    wf(&mut s, SO + 0x1FC, c.v);
    wd(&mut s, FRAME_TIME, c.dt);
    wf(&mut s, SO + 0x74, c.o74);
    put3(&mut s, SO + 0x20, c.row);
    if let Some(k) = c.k {
        wf(&mut s, SMOKE_K, k);
    }
    put_gen(&mut s, &c.gen);
    (s.ctx.gpr[A0], s.ctx.gpr[A1]) = (sext(SO), sext(SPOS));
    if c.tie != 0 {
        if let Some((_, seen)) = smoke_model(&s) {
            match (c.tie, seen.f, seen.len) {
                (1, Some(f), _) => wf(&mut s, SO + 0x1FC, f),
                (2, Some(f), _) => wf(&mut s, SO + 0x1FC, -f),
                (3, _, Some(l)) => wf(&mut s, SMOKE_K, l),
                _ => {}
            }
        }
    }
    s
}

fn smoke_case(c: &Smoke) -> Result<bool, TestCaseError> {
    let _count = hw::install_count(vec![c.gen.count]);
    let s = put_smoke(c);
    let Some((want, _)) = smoke_model(&s) else { return Ok(false) };
    let after = run("func_8006ABD0", misc::func_8006ABD0, &s)?;
    same_memory(&after, &want)?;
    Ok(true)
}

fn smoke_strategy() -> BoxedStrategy<Smoke> {
    let offset = prop_oneof![
        3 => prop::array::uniform3(-50.0f32..50.0),
        1 => prop::array::uniform3(-20.0f32..20.0),
        1 => prop::array::uniform3(prop_oneof![Just(0.0f32), Just(-0.0), Just(10.0), Just(-30.0)]),
    ];
    let puff = (
        offset,
        prop_oneof![2 => Just(1u32), 3 => Just(2u32), 1 => 0u32..4, 1 => any::<u32>()],
        prop_oneof![Just(2.0f32), 0.0f32..4.0, fin()],
        prop_oneof![5 => Just(false), 1 => Just(true)],
    )
        .prop_map(|(at, kind, size, skip)| Puff { at, kind, size, skip });
    let flags = prop_oneof![any::<u32>(), Just(0u32), Just(0x10u32), Just(!0x10u32)];
    let v = prop_oneof![3 => -10.0f32..10.0, 1 => Just(0.0f32), 1 => Just(-0.0f32), 1 => -0.5f32..0.5, 1 => fin()];
    let gen = prop_oneof![
        2 => gen(),
        2 => (0u32..0x2000_0000, any::<bool>(), any::<u32>()).prop_map(|(n, minus, count)| Gen { seeded: 1, next: Some(if minus { n.wrapping_neg() } else { n }), state0: 0, count }),
        1 => (prop_oneof![Just(0x2000_0000u32), Just(0x1FFF_FFF0u32), Just(0x1FFF_FFE0u32), Just(0xE000_0000u32)], any::<u32>())
            .prop_map(|(n, count)| Gen { seeded: 1, next: Some(n), state0: 0, count }),
    ];
    (
        (
            any::<u64>(),
            prop::array::uniform3(-100.0f32..100.0),
            prop::collection::vec(puff, 0..4),
            (prop_oneof![5 => Just(true), 1 => Just(false)], prop_oneof![5 => Just(true), 1 => Just(false)]),
        ),
        (
            flags,
            v,
            frame_time(),
            fin(),
            direction(),
            prop::option::of(prop_oneof![0.0f32..2.0, Just(1.0f32), Just(-1.0f32)]),
            gen,
            prop_oneof![4 => Just(0u8), 1 => 1u8..4],
        ),
    )
        .prop_map(|((seed, pos, puffs, pool), (flags, v, dt, o74, row, k, gen, tie))| Smoke { seed, pos, puffs, pool, flags, v, dt, o74, row, k, gen, tie })
        .boxed()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(768))]

    /// Up to three puffs at any distance (some skipped, the pool another
    /// id or disabled), of kinds 1, 2 and others and sizes around 2, the
    /// push of both signs and zeros with bit 4 either way, frame times of
    /// both signs and zero, the generator steered below 0.25 (and at its
    /// edges) for sparks, `K` perturbed.
    #[test]
    fn func_8006ABD0(c in smoke_strategy()) {
        let ran = smoke_case(&c)?;
        prop_assume!(ran);
    }
}

// ---- func_8006C950: random charges on flagged meters ----

const MO: u32 = 0x8030_0000;
const SPARK_K: u32 = 0x800A_D610;

#[derive(Clone, Debug)]
struct Sparks {
    seed: u64,
    words: [u32; 6],
    gate: u32,
    dt: f64,
    k: Option<[f32; 2]>,
    gen: Gen,
}

fn sparks_model(s: &State) -> Option<State> {
    let mut w = s.clone();
    let fr = SP_AT - 0x48;
    for (a, r) in [(0x28, 24), (0x20, 22), (0x18, 20)] {
        let v = s.ctx.fpr[r].u64;
        wr(&mut w, fr + a, (v >> 32) as u32);
        wr(&mut w, fr + a + 4, v as u32);
    }
    saves(&mut w, s, 0x48, &[(0x38, S2), (0x40, S4), (0x3C, S3), (0x34, S1), (0x30, S0), (0x44, RA)]);
    let o = s.ctx.gpr[A0] as u32;
    let (k1, k2) = (rf(&w, SPARK_K), rf(&w, SPARK_K + 4));
    for i in 0..6u32 {
        if word(&w, o + 0x2A0 + 4 * i) & 8 == 0 {
            continue;
        }
        hit(30);
        let held = [(S0, u64::from(i)), (S1, sext(o + 4 * i)), (S2, sext(FRAME_TIME)), (S3, 6), (S4, sext(o))];
        w.ctx.fpr[20].set_u32l(0x4F00_0000);
        w.ctx.fpr[22].set_u32l(k2.to_bits());
        w.ctx.fpr[24].set_u32l(k1.to_bits());
        let r = call_c(&mut w, 0x48, &held, imports::func_80082BE0);
        let t = narrow(rd(&w, FRAME_TIME))?;
        let x = mul(add(mul(unit_of(r), k2)?, k1)?, t)?;
        let mut args = held.to_vec();
        args.extend([(A0, sext(o)), (A1, u64::from(i)), (A2, bits(x))]);
        call_c(&mut w, 0x48, &args, imports::func_80071820);
    }
    Some(w)
}

fn sparks_case(c: &Sparks) -> Result<bool, TestCaseError> {
    let _count = hw::install_count(vec![c.gen.count]);
    let mut s = state(c.seed);
    s.randomise_memory(c.seed ^ 0xC950, MO, 0x300);
    // the meters' fields func_80071820 computes with: finite
    let mut r = difftest::Rng::new(c.seed ^ 0xC951);
    let fields = [MO + 0xA0, MO + 0x2C4].into_iter().chain((0..6).map(|i| MO + 0x288 + 4 * i)).chain((0..6).map(|i| MO + 0x270 + 4 * i));
    for a in fields {
        wf(&mut s, a, (r.next_u32() % 2001) as f32 / 1000.0 - 1.0);
    }
    for (i, x) in c.words.iter().enumerate() {
        wr(&mut s, MO + 0x2A0 + 4 * i as u32, *x);
    }
    wr(&mut s, 0x800A_52D4, c.gate);
    wd(&mut s, FRAME_TIME, c.dt);
    if let Some(k) = c.k {
        wf(&mut s, SPARK_K, k[0]);
        wf(&mut s, SPARK_K + 4, k[1]);
    }
    put_gen(&mut s, &c.gen);
    s.ctx.gpr[A0] = sext(MO);
    let Some(want) = sparks_model(&s) else { return Ok(false) };
    let after = run("func_8006C950", misc::func_8006C950, &s)?;
    same_memory(&after, &want)?;
    Ok(true)
}

fn sparks_strategy() -> BoxedStrategy<Sparks> {
    let word = prop_oneof![any::<u32>(), Just(8u32), Just(0u32), Just(!8u32)];
    (any::<u64>(), prop::array::uniform6(word), prop_oneof![3 => Just(0u32), 1 => any::<u32>()], frame_time(), prop::option::of(prop::array::uniform2(fin())), gen())
        .prop_map(|(seed, words, gate, dt, k, gen)| Sparks { seed, words, gate, dt, k, gen })
        .boxed()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(384))]

    /// Every pattern of flagged meters (bit 3 alone, with others, all
    /// bits), the callee's gate open or shut, frame times of both signs and
    /// zero, the two ROM constants perturbed, the generator seeded or not.
    #[test]
    fn func_8006C950(c in sparks_strategy()) {
        let ran = sparks_case(&c)?;
        prop_assume!(ran);
    }
}

// ---- coverage and pinned cases ----

/// Runs `n` cases of a strategy through a model only; returns how many
/// were in the domain and the path counts of `slots`.
fn model_coverage<T: std::fmt::Debug>(st: BoxedStrategy<T>, n: usize, slots: std::ops::Range<usize>, model: impl Fn(&T) -> bool) -> (usize, Vec<u32>) {
    use proptest::strategy::ValueTree;
    use proptest::test_runner::TestRunner;
    let mut runner = TestRunner::deterministic();
    let before = hits(slots.clone());
    let mut ran = 0;
    for _ in 0..n {
        let c = st.new_tree(&mut runner).unwrap().current();
        ran += usize::from(model(&c));
    }
    let after = hits(slots);
    (ran, after.iter().zip(&before).map(|(a, b)| a - b).collect())
}

/// The strategies reach every path of the models (models only).
/// (Named without `func_` so the mutant runs, which filter by the
/// function name, skip them: they never run a port.)
#[test]
fn coverage_80067718() {
    let (ran, h) = model_coverage(flame_strategy(), 600, 12..13, flame_case_model);
    println!("{ran} of 600 in the domain; second draws {h:?}");
    assert!(ran > 500 && h[0] > 100 && h[0] < ran as u32 - 100, "{h:?}");
}

/// [`flame_model`] on a case's state.
fn flame_case_model(c: &Flame) -> bool {
    let _count = hw::install_count(vec![c.gen.count]);
    let mut s = state(c.seed);
    s.randomise_memory(c.seed ^ 0x7718, FO, 0x1420);
    let row = if c.which == 1 { 0x41u32 } else { 0x42 };
    let mm = FO + (row << 6) + 0x350;
    for i in 0..3 {
        wf(&mut s, mm + 0x10 * i + 0xC, 1.0);
    }
    put3(&mut s, FP, c.p);
    put3(&mut s, FD, c.d);
    put3(&mut s, FO + 0x30, c.up);
    put_gen(&mut s, &c.gen);
    wr(&mut s, SP_AT + 0x10, FD);
    wr(&mut s, SP_AT + 0x14, c.which);
    (s.ctx.gpr[A0], s.ctx.gpr[A1], s.ctx.gpr[A2], s.ctx.gpr[A3]) = (sext(FO), bits(c.x), bits(c.k), sext(FP));
    flame_model(&s).is_some()
}

#[test]
fn coverage_80067C70() {
    let (ran, h) = model_coverage(turn_strategy(), 800, 13..17, |c| {
        let mut s = state(c.seed);
        for (i, row) in c.rows.iter().enumerate() {
            put3(&mut s, TO + 0x20 + 0x10 * i as u32, *row);
        }
        put3(&mut s, TANG, c.ang);
        wr(&mut s, TO + 0x1998, c.n);
        wr(&mut s, TO + 0x60, c.flags[0]);
        wr(&mut s, TO + 0x64, c.flags[1]);
        wr(&mut s, TO + 0x1E6C, c.count);
        if let Some(k) = c.k {
            wf(&mut s, TURN_K, k);
        }
        (s.ctx.gpr[A0], s.ctx.gpr[A1], s.ctx.gpr[A2]) = (sext(TO), sext(TPOS), sext(TANG));
        turn_model(&s).is_some()
    });
    println!("{ran} of 800 in the domain; simple, axis from R1, from R2, renormalised: {h:?}");
    assert!(ran > 650 && h.iter().all(|&n| n > 30), "{h:?}");
}

#[test]
fn coverage_8006ABD0() {
    let (ran, h) = model_coverage(smoke_strategy(), 1500, 17..39, |c| {
        let _count = hw::install_count(vec![c.gen.count]);
        smoke_model(&put_smoke(c)).is_some()
    });
    println!("{ran} of 1500 in the domain; paths {h:?}");
    assert!(ran > 1300);
    // decays (up, crossing, crossing from above), kind 2, sparks, |N|
    // past K, |v| < |F|; then the raw spark index 0..7
    for k in [0, 1, 2, 3, 4, 11, 12] {
        assert!(h[k] > 10, "slot {}: {h:?}", 17 + k);
    }
    for k in 14..22 {
        assert!(h[k] > 0, "raw index {}: {h:?}", k - 14);
    }
}

#[test]
fn coverage_8006C950() {
    let (ran, h) = model_coverage(sparks_strategy(), 400, 30..31, |c| {
        let _count = hw::install_count(vec![c.gen.count]);
        let mut s = state(c.seed);
        for (i, x) in c.words.iter().enumerate() {
            wr(&mut s, MO + 0x2A0 + 4 * i as u32, *x);
        }
        wr(&mut s, 0x800A_52D4, c.gate);
        wd(&mut s, FRAME_TIME, c.dt);
        put_gen(&mut s, &c.gen);
        s.ctx.gpr[A0] = sext(MO);
        sparks_model(&s).is_some()
    });
    println!("{ran} of 400 in the domain; meters charged {h:?}");
    assert!(ran > 350 && h[0] > 600, "{h:?}");
}

/// Smoke ties and edges: a puff exactly 30 away (`d < 30` at the bound);
/// size exactly 2.0; `|v| = |F|` with `v = F` and `v = -F` (bit 4 set, a
/// zero frame time so the decay leaves `v`); `K = |N|`; pushes of +-0
/// decayed by a zero frame time (`0 < v'` at zero).
#[test]
fn func_8006ABD0_cases() {
    let puff = |at: [f32; 3], kind: u32, size: f32| Puff { at, kind, size, skip: false };
    let gen = Gen { seeded: 1, next: Some(0x0100_0000), state0: 0, count: 1 };
    let base = Smoke {
        seed: 0xABD,
        pos: [10.0, -20.0, 5.0],
        puffs: vec![puff([-30.0, 0.0, 0.0], 2, 2.0)],
        pool: (true, true),
        flags: 0,
        v: 3.0,
        dt: 1.0 / 60.0,
        o74: 1.5,
        row: [0.6, 0.8, 0.0],
        k: None,
        gen: gen.clone(),
        tie: 0,
    };
    let mut cases = vec![base.clone()];
    cases.push(Smoke { puffs: vec![puff([0.0, 30.0f32.next_down(), 0.0], 2, 2.0)], ..base.clone() });
    cases.push(Smoke { puffs: vec![puff([0.0, 0.0, 30.0], 2, 2.0f32.next_down())], ..base.clone() });
    for kind in [1u32, 2] {
        for v in [2.0f32, -2.0] {
            for tie in [1u8, 2] {
                cases.push(Smoke { puffs: vec![puff([5.0, -3.0, 1.0], kind, 2.5)], flags: 0x10, v, dt: 0.0, tie, ..base.clone() });
            }
        }
        cases.push(Smoke { puffs: vec![puff([5.0, -3.0, 1.0], kind, 2.5)], tie: 3, ..base.clone() });
        cases.push(Smoke { puffs: vec![puff([0.0, 0.0, 4.0], kind, 2.5)], tie: 3, ..base.clone() });
    }
    for v in [0.0f32, -0.0] {
        for dt in [0.0f64, -0.0] {
            cases.push(Smoke { flags: 0x10, v, dt, ..base.clone() });
        }
    }
    // the decay landing exactly on 0 from either side (`100 / 64` is
    // exact): `0 < v'` and `v' < 0` at the bound
    for v in [1.5625f32, -1.5625] {
        for flags in [0x10u32, 0x10 | 0x8000] {
            cases.push(Smoke { flags, v, dt: 1.0 / 64.0, ..base.clone() });
            cases.push(Smoke { flags, v, dt: 1.0 / 64.0, puffs: vec![], ..base.clone() });
        }
    }
    for (i, c) in cases.iter().enumerate() {
        assert!(smoke_case(c).unwrap_or_else(|e| panic!("{i}: {e}")), "{i}: outside the domain");
    }
}

/// Turn ties: `e = 1.0` exactly (`n = 1000`) and just below (`n = 999`) on
/// both paths' flags; `K` equal to `|(R1.y, -R1.x)|` (axis rows give 1.0)
/// and to its neighbours; the counter at 0 and `0x80000000`; `pos` over the
/// rows.
#[test]
fn func_80067C70_cases() {
    // R2 off the vertical, so the fallback axis exists
    let rows = [[0.0f32, 1.0, 0.0], [-1.0, 0.0, 0.0], [0.0, 0.6, 0.8]];
    let base = Turn { seed: 0xC70, rows, ang: [30.0, -45.0, 60.0], n: 1000, flags: [0, 0], count: 3, k: None, place: 0, tie: false };
    let mut cases = vec![base.clone()];
    for n in [999u32, 1000, 1001] {
        for flags in [[0u32, 0], [0x20, 0], [0, 1 << 26]] {
            cases.push(Turn { n, flags, ..base.clone() });
        }
    }
    for k in [1.0f32, 1.0f32.next_up(), 1.0f32.next_down()] {
        cases.push(Turn { n: 0, k: Some(k), ..base.clone() });
    }
    for count in [0u32, 1, 0x8000_0000] {
        for n in [0u32, 1000] {
            cases.push(Turn { n, count, ..base.clone() });
        }
    }
    for place in [1u8, 2] {
        for count in [0u32, 5] {
            cases.push(Turn { n: 0, place, count, ..base.clone() });
        }
    }
    for (i, c) in cases.iter().enumerate() {
        assert!(turn_case(c).unwrap_or_else(|e| panic!("{i}: {e}")), "{i}: outside the domain");
    }
}

/// Flame edges: the generator's first output at `2^30` (exactly 0.5),
/// `2^30 - 32` (rounds to `2^30`) and `2^30 - 64` (just below); `D` tied
/// to `x` with the cap different from `x`; `which` 1 and others.
#[test]
fn func_80067718_cases() {
    let gen = |n: u32| Gen { seeded: 1, next: Some(n), state0: 0, count: 7 };
    let base = Flame {
        seed: 0x7718,
        x: 3.5,
        k: 2.0,
        p: [1.0, 2.0, 3.0],
        d: [0.0, 0.6, 0.8],
        up: [0.0, 0.0, 1.0],
        which: 1,
        gen: gen(0x4000_0000),
        consts: Some((10.0, 1.25)),
        tie: false,
        alias: false,
    };
    let mut cases = vec![base.clone()];
    for n in [0x4000_0000u32, 0x3FFF_FFE0, 0x3FFF_FFC0, 0x3FFF_FFDF] {
        for which in [1u32, 0, u32::MAX] {
            cases.push(Flame { gen: gen(n), which, ..base.clone() });
        }
    }
    for x in [3.5f32, -0.0, 0.0, 1.0e-40] {
        cases.push(Flame { x, tie: true, ..base.clone() });
        cases.push(Flame { x, tie: true, gen: gen(0x3FFF_FFC0), ..base.clone() });
    }
    for (i, c) in cases.iter().enumerate() {
        assert!(flame_case(c).unwrap_or_else(|e| panic!("{i}: {e}")), "{i}: outside the domain");
    }
}


/// The spark index `trunc(7 r + 0.5)` for second draws placed around each
/// meter's bounds (`7 r` with fractions just below and above 0.5, near 0
/// and near 1, for `n = 0..6`), each with a first draw below 0.25 (the
/// states before searched); the cases run through the function.
#[test]
fn func_8006ABD0_spark_index() {
    let out = |x: u32| if x == 0x8000_0000 { 0 } else { (x as i32).unsigned_abs() };
    let mut ran = 0;
    for n in 0..7 {
        for frac in [0.03f64, 0.44, 0.47, 0.49, 0.51, 0.53, 0.97] {
            let target = ((f64::from(n) + frac) / 7.0 * 2_147_483_648.0) as u32;
            // the first state whose successor's output is near the target
            // and whose own output is below 0.25
            let found = (0..4096u32).flat_map(|j| [target + j, target.wrapping_add(j).wrapping_neg()]).find_map(|x2| {
                let x1 = x2.wrapping_sub(0x3039).wrapping_mul(inverse(MUL));
                (f64::from(unit_of(u64::from(out(x1)))) < 0.25).then_some(x1)
            });
            let x1 = found.unwrap_or_else(|| panic!("{n} {frac}: no state"));
            let c = Smoke {
                seed: 0x5A1 + ran,
                pos: [1.0, 2.0, 3.0],
                puffs: vec![Puff { at: [5.0, -2.0, 1.0], kind: 2, size: 2.5, skip: false }],
                pool: (true, true),
                flags: 0,
                v: 0.0,
                dt: 1.0 / 60.0,
                o74: 1.5,
                row: [0.6, 0.8, 0.0],
                k: None,
                gen: Gen { seeded: 1, next: Some(x1), state0: 0, count: 1 },
                tie: 0,
            };
            assert!(smoke_case(&c).unwrap_or_else(|e| panic!("{n} {frac}: {e}")), "{n} {frac}: outside the domain");
            ran += 1;
        }
    }
}
