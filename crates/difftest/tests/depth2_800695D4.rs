//! Depth 2 at 0x800695D4..0x8006A3EC (game::misc): a pod against a wall
//! (scraping, turning by speed band, the hit itself). Recompiled C vs Rust
//! with the callees as C. The models replay the callees' C on a copy of
//! the state in the same order with the same arguments, adding the
//! functions' own stores; whole RDRAM is compared (the C and the port are
//! compared on every register too). The data segment is loaded from the
//! ROM (the thresholds and the callees' constants live there) and the
//! functions' own constants are perturbed in some cases.
//!
//! Every multiply feeding an add has a fused-multiply-add mutant. Most
//! sums feed stored values and random inputs catch them; the sums that
//! are only compared get separators built here: thresholds written equal
//! to the larger or smaller of the unfused and a fused sum (`d` against the
//! doubles), and exact zeros against which the fused sum keeps a product's
//! rounding error (`func_80069A64`'s side test, `func_80069EC0`'s side).

// Tests are named after the functions (func_800695D4), capitals included.
#![allow(non_snake_case)]

use difftest::{compare, rom::baserom, State};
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

const SP_AT: u32 = 0x803F_0000;
/// The pod object.
const O: u32 = 0x8030_0000;
/// The vec3 arguments.
const N: u32 = 0x8030_2000;
const OUT: u32 = 0x8030_2100;
const V: u32 = 0x8030_2200;
const DT: u32 = 0x8012_0BF0;
const ANGLE: u32 = 0x8011_C854;
const POOL_LIST: u32 = 0x8031_0000;
const POOL_DESC: u32 = 0x8031_0100;
/// func_8005F31C, a verified callback: `[elem + 0x14] += 1`, `[elem + 0x18]
/// = arg` (see indirect.rs).
const MARK: u32 = 0x8005_F31C;

fn state(seed: u64) -> State {
    let mut s = State::new();
    s.randomise_registers(seed);
    s.ctx.gpr[SP] = sext(SP_AT);
    load_data(&mut s);
    s.randomise_memory(seed ^ 1, O, 0x400);
    s.randomise_memory(seed ^ 2, N, 0x300);
    s.randomise_memory(seed ^ 3, SP_AT - 0x200, 0x240);
    s.randomise_memory(seed ^ 4, ANGLE, 4);
    s
}

/// The game's data segment (`0x80098000..0x800AE8B0`) as the ROM image has
/// it (the thresholds and the callees' constants live there).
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

fn wh(s: &mut State, a: u32, v: u16) {
    s.rdram.mem().write_u16(a, v);
}

fn wf(s: &mut State, a: u32, v: f32) {
    wr(s, a, v.to_bits());
}

fn wd(s: &mut State, a: u32, v: f64) {
    let b = v.to_bits();
    wr(s, a, (b >> 32) as u32);
    wr(s, a + 4, b as u32);
}

fn wv(s: &mut State, a: u32, v: [f32; 3]) {
    for (k, x) in v.into_iter().enumerate() {
        wf(s, a + 4 * k as u32, x);
    }
}

fn rf(s: &State, a: u32) -> f32 {
    f32::from_bits(word(s, a))
}

fn rd(s: &State, a: u32) -> f64 {
    f64::from_bits(u64::from(word(s, a)) << 32 | u64::from(word(s, a + 4)))
}

fn rv(s: &State, a: u32) -> [f32; 3] {
    [rf(s, a), rf(s, a + 4), rf(s, a + 8)]
}

/// Runs a callee's C on `w` with `sp` and `args` set.
fn call_c(w: &mut State, sp: u32, args: &[(usize, u64)], f: RecompFn) {
    for &(r, v) in args {
        w.ctx.gpr[r] = v;
    }
    w.ctx.gpr[SP] = sext(sp);
    w.run(f);
}

fn ok(x: f32) -> Option<f32> {
    (!x.is_nan()).then_some(x)
}
fn okd(x: f64) -> Option<f64> {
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
/// `cvt.s.d` (guarded).
fn narrow(x: f64) -> Option<f32> {
    Some(okd(x)? as f32)
}
/// `cvt.d.s` (guarded).
fn widen(x: f32) -> Option<f64> {
    Some(f64::from(ok(x)?))
}
/// The C's absolute value: a move unless `x < 0`, then `neg.s`.
fn abs(x: f32) -> Option<f32> {
    if x < 0.0 {
        neg(x)
    } else {
        Some(x)
    }
}
/// `(a.x b.x + a.y b.y) + a.z b.z` (every dot here sums the x and y
/// products first; the operand order inside a product or a sum doesn't
/// change the value).
fn dot(a: [f32; 3], b: [f32; 3]) -> Option<f32> {
    add(add(mul(a[0], b[0])?, mul(a[1], b[1])?)?, mul(a[2], b[2])?)
}

/// The callees' domains, conservatively: finite inputs keep every guarded
/// operand inside them (a product of finite floats is never NaN, and the
/// cross product's difference, the length's sums and the normalising
/// division never see a NaN operand); NaN results are caught by the
/// models' own checked operations afterwards.
fn fin(x: f32) -> Option<f32> {
    x.is_finite().then_some(x)
}
fn fin3(w: &State, a: u32) -> Option<[f32; 3]> {
    let v = rv(w, a);
    for x in v {
        fin(x)?;
    }
    Some(v)
}

fn special() -> BoxedStrategy<f32> {
    prop_oneof![
        Just(0.0f32),
        Just(-0.0f32),
        (1u32..0x0080_0000).prop_map(f32::from_bits),
        (1u32..0x0080_0000).prop_map(|b| -f32::from_bits(b)),
        Just(1.0f32),
        Just(-1.0f32),
        (-64i32..64).prop_map(|n| n as f32 + 0.5),
    ]
    .boxed()
}

fn ordinary() -> BoxedStrategy<f32> {
    prop_oneof![4 => -1.0e3f32..1.0e3f32, 3 => -1.0f32..1.0, 2 => (-3i32..=3).prop_map(|n| n as f32), 1 => special()].boxed()
}

/// A unit-ish vector (normalised in f64, rounded to f32).
fn unit3() -> BoxedStrategy<[f32; 3]> {
    prop::array::uniform3(-1.0f64..1.0)
        .prop_map(|v| {
            let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
            if l < 1e-3 {
                [0.0, 0.0, 1.0]
            } else {
                [(v[0] / l) as f32, (v[1] / l) as f32, (v[2] / l) as f32]
            }
        })
        .boxed()
}

/// Axis vectors (signed zeros included) and two exact ones.
fn axis3() -> BoxedStrategy<[f32; 3]> {
    prop_oneof![
        Just([1.0f32, 0.0, 0.0]),
        Just([-1.0f32, 0.0, -0.0]),
        Just([0.0f32, 1.0, 0.0]),
        Just([-0.0f32, -1.0, 0.0]),
        Just([0.0f32, 0.0, 1.0]),
        Just([0.0f32, -0.0, -1.0]),
        Just([0.6f32, 0.8, 0.0]),
        Just([0.0f32, 0.6, -0.8]),
    ]
    .boxed()
}

fn vec3() -> BoxedStrategy<[f32; 3]> {
    prop_oneof![4 => unit3(), 2 => axis3(), 1 => prop::array::uniform3(ordinary()), 1 => (unit3(), ordinary()).prop_map(|(v, k)| v.map(|x| x * k))].boxed()
}

fn dt() -> BoxedStrategy<f64> {
    prop_oneof![Just(1.0f64 / 60.0), Just(0.5f64), Just(0.0f64), 0.0f64..0.1, -1.0f64..1.0].boxed()
}

// ---- func_800695D4: the scrape ----

/// The inputs: `n`, `h = [o + 0x194..]`, `w = [o + 0x1C4..]`, `r = [o +
/// 0x30], [o + 0x34]`, `a` (the float in `a3`) and `dt`.
#[derive(Clone, Debug)]
struct In1 {
    n: [f32; 3],
    h: [f32; 3],
    w: [f32; 3],
    r: [f32; 2],
    a: f32,
    dt: f64,
}

fn scrape_state(seed: u64, i: &In1) -> State {
    let mut s = state(seed);
    wv(&mut s, N, i.n);
    wv(&mut s, O + 0x194, i.h);
    wv(&mut s, O + 0x1C4, i.w);
    wf(&mut s, O + 0x30, i.r[0]);
    wf(&mut s, O + 0x34, i.r[1]);
    wd(&mut s, DT, i.dt);
    wr(&mut s, SP_AT + 0x10, N);
    wr(&mut s, SP_AT + 0x14, OUT);
    wr(&mut s, SP_AT + 0x18, V);
    s.ctx.gpr[A0] = sext(O);
    s.ctx.gpr[A3] = sext(i.a.to_bits());
    s
}

/// Intermediate values of a model run (for constructed cases).
#[derive(Clone, Copy, Debug, Default)]
struct Trace {
    d: f32,
    e: f32,
    ep: f32,
    k: f32,
    l: f32,
    lu: f32,
    c: f32,
    s: f32,
    q: f32,
    t: f32,
}

fn scrape_model(s: &State) -> Option<(State, Trace)> {
    let mut w = s.clone();
    let mut t = Trace::default();
    let sp = SP_AT - 0xA0;
    let o = s.ctx.gpr[A0] as u32;
    let (n, out, v) = (word(s, SP_AT + 0x10), word(s, SP_AT + 0x14), word(s, SP_AT + 0x18));
    wr(&mut w, sp + 0xA4, s.ctx.gpr[A1] as u32);
    wr(&mut w, sp + 0x1C, s.ctx.gpr[RA] as u32);
    wr(&mut w, sp + 0x18, s.ctx.gpr[S1] as u32);
    wr(&mut w, sp + 0x14, s.ctx.gpr[S0] as u32);
    wr(&mut w, sp + 0xA8, s.ctx.gpr[A2] as u32);
    wr(&mut w, sp + 0xAC, s.ctx.gpr[A3] as u32);
    w.ctx.gpr[S1] = sext(o);
    t.d = dot(rv(&w, n), rv(&w, o + 0x194))?;
    let dd = widen(t.d)?;
    if dd < rd(&w, 0x800A_D540) || rd(&w, 0x800A_D548) < dd {
        // out = 0, w *= 0.9, v = w.
        call_c(&mut w, sp, &[(A0, sext(out)), (A1, 0), (A2, 0), (A3, 0)], imports::func_80015268);
        wr(&mut w, sp + 0x2C, o + 0x1C4);
        fin3(&w, o + 0x1C4)?;
        call_c(&mut w, sp, &[(A0, sext(o + 0x1C4)), (A1, sext(0x3F66_6666)), (A2, sext(o + 0x1C4))], imports::func_800155C0);
        call_c(&mut w, sp, &[(A0, sext(v)), (A1, sext(o + 0x1C4))], imports::func_80015288);
        wr(&mut w, o + 0x1F8, 0);
        return Some((w, t));
    }
    // c = n x h, out = n x c normalised.
    fin3(&w, n)?;
    fin3(&w, o + 0x194)?;
    call_c(&mut w, sp, &[(A0, sext(sp + 0x94)), (A1, sext(n)), (A2, sext(o + 0x194))], imports::func_80015538);
    w.ctx.gpr[S0] = sext(out);
    fin3(&w, sp + 0x94)?;
    call_c(&mut w, sp, &[(A0, sext(out)), (A1, sext(n)), (A2, sext(sp + 0x94))], imports::func_80015538);
    fin3(&w, out)?;
    call_c(&mut w, sp, &[(A0, sext(out))], imports::func_800154D0);
    t.e = dot(rv(&w, out), rv(&w, o + 0x194))?;
    wf(&mut w, sp + 0x80, t.e);
    w.ctx.fpr[12].set_fl(t.e);
    call_c(&mut w, sp, &[], imports::func_80014D4C);
    let ang = w.ctx.fpr[0].u32l();
    wr(&mut w, ANGLE, ang);
    // e' and k.
    let a = rf(&w, sp + 0xAC);
    t.ep = if !(50.0 < a) { mul(sub(1.0, div(a, 50.0)?)?, rf(&w, sp + 0x80))? } else { 0.0 };
    t.k = mul(mul(t.ep, t.ep)?, 400.0)?;
    let nk = neg(t.k)?;
    wf(&mut w, sp + 0x80, t.ep);
    wf(&mut w, sp + 0x28, t.k);
    wf(&mut w, sp + 0x24, nk);
    fin(nk)?;
    fin3(&w, out)?;
    call_c(&mut w, sp, &[(A0, sext(sp + 0x88)), (A1, sext(nk.to_bits())), (A2, sext(out))], imports::func_800155C0);
    // v = t (dt 2) + w; L = |v|.
    let dtf = narrow(okd(rd(&w, DT))?)?;
    let two = mul(dtf, 2.0)?;
    wr(&mut w, sp + 0x2C, o + 0x1C4);
    fin3(&w, o + 0x1C4)?;
    fin3(&w, sp + 0x88)?;
    fin(two)?;
    call_c(&mut w, sp, &[(A0, sext(v)), (A1, sext(o + 0x1C4)), (A2, sext(two.to_bits())), (A3, sext(sp + 0x88))], imports::func_800155EC);
    fin3(&w, v)?;
    call_c(&mut w, sp, &[(A0, sext(v))], imports::func_800153C0);
    t.l = w.ctx.fpr[0].fl();
    let al = abs(t.l)?;
    let k = rf(&w, sp + 0x28);
    let ak = if k < 0.0 { rf(&w, sp + 0x24) } else { k };
    if ak < al {
        let aq = abs(div(k, t.l)?)?;
        fin(aq)?;
        fin3(&w, v)?;
        call_c(&mut w, sp, &[(A0, sext(v)), (A1, sext(aq.to_bits())), (A2, sext(v))], imports::func_800155C0);
    }
    call_c(&mut w, sp, &[(A0, sext(o + 0x1C4)), (A1, sext(v))], imports::func_80015288);
    // u = (out.x, out.y, 0), r = ([o + 0x30], [o + 0x34], 0), normalised.
    let (ox, oy) = (word(&w, out), word(&w, out + 4));
    wr(&mut w, sp + 0x50, ox);
    wr(&mut w, sp + 0x58, 0);
    wr(&mut w, sp + 0x54, oy);
    let (rx, ry) = (word(&w, o + 0x30), word(&w, o + 0x34));
    wr(&mut w, sp + 0x5C, rx);
    wr(&mut w, sp + 0x64, 0);
    wr(&mut w, sp + 0x60, ry);
    fin3(&w, sp + 0x50)?;
    call_c(&mut w, sp, &[(A0, sext(sp + 0x50))], imports::func_800154D0);
    t.lu = w.ctx.fpr[0].fl();
    if t.lu < rf(&w, 0x800A_D550) {
        for k in 0..3 {
            let x = neg(rf(&w, n + 4 * k))?;
            wf(&mut w, sp + 0x50 + 4 * k, x);
        }
    }
    fin3(&w, sp + 0x5C)?;
    call_c(&mut w, sp, &[(A0, sext(sp + 0x5C))], imports::func_800154D0);
    let (u, r) = (rv(&w, sp + 0x50), rv(&w, sp + 0x5C));
    t.c = dot(u, r)?;
    t.t = if !(t.c < 0.0) {
        let k3 = rf(&w, 0x800A_D554);
        let g = if k3 < t.c { mul(div(sub(1.0, t.c)?, rf(&w, 0x800A_D558))?, k3)? } else { t.c };
        let pos = mul(r[0], u[1])? < mul(u[0], r[1])?;
        t.s = dot(u, rv(&w, out))?;
        let sg = mul(t.s, g)?;
        if !pos {
            div(neg(sg)?, 0.5)?
        } else {
            div(sg, 0.5)?
        }
    } else {
        0.0
    };
    t.q = add(rf(&w, sp + 0x80), rf(&w, 0x800A_D55C))?;
    let val = if !(0.0 <= t.q) {
        let q = div(t.q, rf(&w, 0x800A_D560))?;
        mul(mul(t.t, mul(q, q)?)?, 600.0)?
    } else {
        0.0
    };
    wf(&mut w, O + 0x1F8, val);
    Some((w, t))
}

/// The scrape's constants, perturbed: the doubles `D0`, `D1` and the floats
/// `K2`..`K6` (`0x800AD550..0x800AD560`).
#[derive(Clone, Debug)]
struct Consts {
    d: [f64; 2],
    k: [f32; 5],
}

fn consts() -> BoxedStrategy<Option<Consts>> {
    let c = (
        prop::array::uniform2(-1.2f64..1.2),
        (0.0f32..0.5, -0.5f32..1.5, prop_oneof![0.1f32..2.0, -2.0f32..-0.1], -1.0f32..1.0, prop_oneof![0.1f32..2.0, -2.0f32..-0.1]),
    )
        .prop_map(|(d, (k2, k3, k4, k5, k6))| Consts { d, k: [k2, k3, k4, k5, k6] });
    prop_oneof![3 => Just(None), 1 => c.prop_map(Some)].boxed()
}

fn put_consts(s: &mut State, c: &Consts) {
    wd(s, 0x800A_D540, c.d[0]);
    wd(s, 0x800A_D548, c.d[1]);
    for (k, x) in c.k.iter().enumerate() {
        wf(s, 0x800A_D550 + 4 * k as u32, *x);
    }
}

fn scrape_in() -> BoxedStrategy<In1> {
    (vec3(), vec3(), prop::array::uniform3(ordinary()), prop_oneof![1 => prop::array::uniform2(ordinary()), 1 => unit3().prop_map(|v| [v[0], v[1]])],
     prop_oneof![Just(50.0f32), Just(50.0f32.next_up()), Just(0.0f32), 0.0f32..100.0, ordinary()], dt())
        .prop_map(|(n, h, w, r, a, dt)| In1 { n, h, w, r, a, dt })
        .boxed()
}

fn scrape_check(s: &State) -> Result<Trace, TestCaseError> {
    let model = scrape_model(s);
    prop_assume!(model.is_some());
    let (w, t) = model.unwrap();
    let after = run("func_800695D4", misc::func_800695D4, s)?;
    same_memory(&after, &w)?;
    Ok(t)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(768))]

    /// Unit-ish, axis and arbitrary vectors (both paths, `u` replaced by
    /// `-n` for vertical `out`), `a` around 50, frame times of both signs,
    /// and perturbed constants in some cases.
    #[test]
    fn func_800695D4(seed: u64, i in scrape_in(), c in consts()) {
        let mut s = scrape_state(seed, &i);
        if let Some(c) = &c {
            put_consts(&mut s, c);
        }
        scrape_check(&s)?;
    }
}

// ---- func_80069A64: the turn by speed band ----

/// The inputs: as [`In1`] with the speed `[o + 0x1A0]` instead of `a`.
#[derive(Clone, Debug)]
struct In2 {
    n: [f32; 3],
    h: [f32; 3],
    w: [f32; 3],
    r: [f32; 2],
    speed: f32,
    dt: f64,
}

fn turn_state(seed: u64, i: &In2) -> State {
    let mut s = state(seed);
    wv(&mut s, N, i.n);
    wv(&mut s, O + 0x194, i.h);
    wv(&mut s, O + 0x1C4, i.w);
    wf(&mut s, O + 0x30, i.r[0]);
    wf(&mut s, O + 0x34, i.r[1]);
    wf(&mut s, O + 0x1A0, i.speed);
    wd(&mut s, DT, i.dt);
    wr(&mut s, SP_AT + 0x10, N);
    wr(&mut s, SP_AT + 0x14, OUT);
    wr(&mut s, SP_AT + 0x18, V);
    s.ctx.gpr[A0] = sext(O);
    s
}

/// Intermediate values of a turn model run: `d`, `e`, the angle `A`, `b`
/// (after the clamp and doubling), `L`, the length of `u`, `c'`, the side
/// sum and `T`.
#[derive(Clone, Copy, Debug, Default)]
struct Trace2 {
    d: f32,
    e: f32,
    ang: f32,
    b: f32,
    l: f32,
    lu: f32,
    c: f32,
    side: f32,
    t: f32,
}

fn turn_model(s: &State) -> Option<(State, Trace2)> {
    let mut w = s.clone();
    let mut t = Trace2::default();
    let sp = SP_AT - 0x98;
    let o = s.ctx.gpr[A0] as u32;
    let (n, out, v) = (word(s, SP_AT + 0x10), word(s, SP_AT + 0x14), word(s, SP_AT + 0x18));
    wr(&mut w, sp + 0x9C, s.ctx.gpr[A1] as u32);
    wr(&mut w, sp + 0x1C, s.ctx.gpr[RA] as u32);
    wr(&mut w, sp + 0x18, s.ctx.gpr[S0] as u32);
    wr(&mut w, sp + 0xA0, s.ctx.gpr[A2] as u32);
    wr(&mut w, sp + 0xA4, s.ctx.gpr[A3] as u32);
    w.ctx.gpr[S0] = sext(o);
    t.d = dot(rv(&w, n), rv(&w, o + 0x194))?;
    let dd = widen(t.d)?;
    if dd < rd(&w, 0x800A_D568) || rd(&w, 0x800A_D570) < dd {
        call_c(&mut w, sp, &[(A0, sext(out)), (A1, 0), (A2, 0), (A3, 0)], imports::func_80015268);
        wr(&mut w, sp + 0x2C, o + 0x1C4);
        fin3(&w, o + 0x1C4)?;
        call_c(&mut w, sp, &[(A0, sext(o + 0x1C4)), (A1, sext(0x3F66_6666)), (A2, sext(o + 0x1C4))], imports::func_800155C0);
        call_c(&mut w, sp, &[(A0, sext(v)), (A1, sext(o + 0x1C4))], imports::func_80015288);
        wr(&mut w, o + 0x1F8, 0);
        return Some((w, t));
    }
    // c = n x h normalised, out = n x c.
    fin3(&w, n)?;
    fin3(&w, o + 0x194)?;
    call_c(&mut w, sp, &[(A0, sext(sp + 0x8C)), (A1, sext(n)), (A2, sext(o + 0x194))], imports::func_80015538);
    fin3(&w, sp + 0x8C)?;
    call_c(&mut w, sp, &[(A0, sext(sp + 0x8C))], imports::func_800154D0);
    fin3(&w, sp + 0x8C)?;
    call_c(&mut w, sp, &[(A0, sext(out)), (A1, sext(n)), (A2, sext(sp + 0x8C))], imports::func_80015538);
    t.e = dot(rv(&w, out), rv(&w, o + 0x194))?;
    wf(&mut w, sp + 0x78, t.e);
    w.ctx.fpr[12].set_fl(t.e);
    call_c(&mut w, sp, &[], imports::func_80014D4C);
    t.ang = w.ctx.fpr[0].fl();
    // b by the speed band.
    let b0 = div(mul(-100.0, t.ang)?, 90.0)?;
    let speed = rf(&w, o + 0x1A0);
    let mut b = if speed < 200.0 {
        b0
    } else if speed < 250.0 {
        div(sub(b0, 25.0)?, 0.75)?
    } else if speed < 300.0 {
        div(sub(b0, 40.0)?, rf(&w, 0x800A_D578))?
    } else if speed < 350.0 {
        div(sub(b0, 60.0)?, rf(&w, 0x800A_D57C))?
    } else {
        div(sub(b0, 80.0)?, rf(&w, 0x800A_D580))?
    };
    if b < 0.0 {
        b = 0.0;
    }
    if 87.0 < t.ang {
        b = add(b, b)?;
    }
    t.b = b;
    let nb = neg(b)?;
    wf(&mut w, sp + 0x74, b);
    wf(&mut w, sp + 0x28, nb);
    fin(nb)?;
    fin3(&w, out)?;
    call_c(&mut w, sp, &[(A0, sext(sp + 0x80)), (A1, sext(nb.to_bits())), (A2, sext(out))], imports::func_800155C0);
    // v = t (dt + dt) + w; L = |v|.
    let dtf = narrow(okd(rd(&w, DT))?)?;
    let two = add(dtf, dtf)?;
    wr(&mut w, sp + 0x2C, o + 0x1C4);
    fin3(&w, o + 0x1C4)?;
    fin3(&w, sp + 0x80)?;
    fin(two)?;
    call_c(&mut w, sp, &[(A0, sext(v)), (A1, sext(o + 0x1C4)), (A2, sext(two.to_bits())), (A3, sext(sp + 0x80))], imports::func_800155EC);
    fin3(&w, v)?;
    call_c(&mut w, sp, &[(A0, sext(v))], imports::func_800153C0);
    t.l = w.ctx.fpr[0].fl();
    let al = abs(t.l)?;
    let b = rf(&w, sp + 0x74);
    let ab = if b < 0.0 { rf(&w, sp + 0x28) } else { b };
    if ab < al {
        let aq = abs(div(b, t.l)?)?;
        fin(aq)?;
        fin3(&w, v)?;
        call_c(&mut w, sp, &[(A0, sext(v)), (A1, sext(aq.to_bits())), (A2, sext(v))], imports::func_800155C0);
    }
    call_c(&mut w, sp, &[(A0, sext(o + 0x1C4)), (A1, sext(v))], imports::func_80015288);
    // u = (out.x, out.y, 0), r = ([o + 0x30], [o + 0x34], 0), normalised.
    let (ox, oy) = (word(&w, out), word(&w, out + 4));
    wr(&mut w, sp + 0x50, ox);
    wr(&mut w, sp + 0x58, 0);
    wr(&mut w, sp + 0x54, oy);
    let (rx, ry) = (word(&w, o + 0x30), word(&w, o + 0x34));
    wr(&mut w, sp + 0x5C, rx);
    wr(&mut w, sp + 0x64, 0);
    wr(&mut w, sp + 0x60, ry);
    fin3(&w, sp + 0x50)?;
    call_c(&mut w, sp, &[(A0, sext(sp + 0x50))], imports::func_800154D0);
    t.lu = w.ctx.fpr[0].fl();
    if t.lu < rf(&w, 0x800A_D584) {
        for k in 0..3 {
            let x = neg(rf(&w, n + 4 * k))?;
            wf(&mut w, sp + 0x50 + 4 * k, x);
        }
    }
    fin3(&w, sp + 0x5C)?;
    call_c(&mut w, sp, &[(A0, sext(sp + 0x5C))], imports::func_800154D0);
    let (u, r, c) = (rv(&w, sp + 0x50), rv(&w, sp + 0x5C), rv(&w, sp + 0x8C));
    t.c = dot(u, r)?;
    t.t = if !(t.c < 0.0) {
        t.side = dot(c, r)?;
        w.ctx.fpr[12].set_fl(t.c);
        call_c(&mut w, sp, &[], imports::func_80014D4C);
        let a = w.ctx.fpr[0].fl();
        if 0.0 < t.side {
            neg(a)?
        } else {
            a
        }
    } else {
        0.0
    };
    let val = mul(t.t, neg(rf(&w, sp + 0x78))?)?;
    wf(&mut w, o + 0x1F8, val);
    Some((w, t))
}

/// The turn's constants, perturbed: the doubles `D0`, `D1`, the band
/// divisors `K1`..`K3` and the length threshold `K` (`0x800AD568..84`).
#[derive(Clone, Debug)]
struct Consts2 {
    d: [f64; 2],
    k: [f32; 4],
}

fn consts2() -> BoxedStrategy<Option<Consts2>> {
    let div = || prop_oneof![0.1f32..2.0, -2.0f32..-0.1];
    let c = (prop::array::uniform2(-1.2f64..1.2), (div(), div(), div(), 0.0f32..0.5)).prop_map(|(d, (k1, k2, k3, k))| Consts2 { d, k: [k1, k2, k3, k] });
    prop_oneof![3 => Just(None), 1 => c.prop_map(Some)].boxed()
}

fn put_consts2(s: &mut State, c: &Consts2) {
    wd(s, 0x800A_D568, c.d[0]);
    wd(s, 0x800A_D570, c.d[1]);
    for (k, x) in c.k.iter().enumerate() {
        wf(s, 0x800A_D578 + 4 * k as u32, *x);
    }
}

/// A speed on, next to or between the band edges, or anything.
fn speed() -> BoxedStrategy<f32> {
    let edge = || prop_oneof![Just(200.0f32), Just(250.0f32), Just(300.0f32), Just(350.0f32)];
    prop_oneof![2 => edge(), 1 => edge().prop_map(f32::next_up), 1 => edge().prop_map(f32::next_down), 3 => 150.0f32..400.0, 1 => ordinary()].boxed()
}

fn turn_in() -> BoxedStrategy<In2> {
    (vec3(), vec3(), prop::array::uniform3(ordinary()), prop_oneof![1 => prop::array::uniform2(ordinary()), 1 => unit3().prop_map(|v| [v[0], v[1]])], speed(), dt())
        .prop_map(|(n, h, w, r, speed, dt)| In2 { n, h, w, r, speed, dt })
        .boxed()
}

fn turn_check(s: &State) -> Result<Trace2, TestCaseError> {
    let model = turn_model(s);
    prop_assume!(model.is_some());
    let (w, t) = model.unwrap();
    let after = run("func_80069A64", misc::func_80069A64, s)?;
    same_memory(&after, &w)?;
    Ok(t)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(768))]

    /// As the scrape, with speeds on and around the band edges.
    #[test]
    fn func_80069A64(seed: u64, i in turn_in(), c in consts2()) {
        let mut s = turn_state(seed, &i);
        if let Some(c) = &c {
            put_consts2(&mut s, c);
        }
        turn_check(&s)?;
    }
}

// ---- func_80069EC0: the hit ----

/// The inputs: `v`, `n`, `r = [o + 0x30..]`, `h = [o + 0x194..]`, the
/// speed `[o + 0x1A0]`, `[o + 0x1A4]`, `[o + 0x1D0..]`, the flag words `[o
/// + 0x60]`, `[o + 0x64]`, `dt`, and whether the message is delivered (bit
/// 8 of the halfword `[o + 6]` clear).
#[derive(Clone, Debug)]
struct In3 {
    v: [f32; 3],
    n: [f32; 3],
    r: [f32; 3],
    h: [f32; 3],
    speed: f32,
    f1a4: f32,
    acc: [f32; 3],
    f60: u32,
    f64_: u32,
    dt: f64,
    deliver: bool,
}

fn hit_state(seed: u64, i: &In3) -> State {
    let mut s = state(seed);
    wv(&mut s, V, i.v);
    wv(&mut s, N, i.n);
    wv(&mut s, O + 0x30, i.r);
    wv(&mut s, O + 0x194, i.h);
    wf(&mut s, O + 0x1A0, i.speed);
    wf(&mut s, O + 0x1A4, i.f1a4);
    wv(&mut s, O + 0x1D0, i.acc);
    wr(&mut s, O + 0x60, i.f60);
    wr(&mut s, O + 0x64, i.f64_);
    wd(&mut s, DT, i.dt);
    // o in a pool with the MARK callback (or not, by bit 8 of +6).
    wr(&mut s, 0x800A_2170, POOL_LIST);
    wr(&mut s, POOL_LIST, POOL_DESC);
    wr(&mut s, POOL_LIST + 4, 0);
    wr(&mut s, POOL_DESC, 7);
    wr(&mut s, POOL_DESC + 0x24, MARK);
    wr(&mut s, O, 7);
    let h = half(&s, O + 6);
    wh(&mut s, O + 6, if i.deliver { h & !0x100 } else { h | 0x100 });
    (s.ctx.gpr[A0], s.ctx.gpr[A1], s.ctx.gpr[A2]) = (sext(O), sext(V), sext(N));
    s
}

/// Intermediate values of a hit model run: `d`, `L`, `p`, `l`, `s`, the
/// side sum and `F`.
#[derive(Clone, Copy, Debug, Default)]
struct Trace3 {
    d: f32,
    len: f32,
    p: f32,
    l: f32,
    s: f32,
    side: f32,
    f: f32,
}

fn hit_model(s: &State) -> Option<(State, Trace3)> {
    let mut w = s.clone();
    let mut t = Trace3::default();
    let sp = SP_AT - 0x98;
    let (o, v, n) = (s.ctx.gpr[A0] as u32, s.ctx.gpr[A1] as u32, s.ctx.gpr[A2] as u32);
    wr(&mut w, sp + 0x14, s.ctx.gpr[RA] as u32);
    wr(&mut w, sp + 0x30, 0);
    for k in 0..3 {
        let x = word(&w, n + 4 * k);
        wr(&mut w, sp + 0x7C + 4 * k, x);
    }
    let nn = rv(&w, sp + 0x7C);
    t.d = dot(rv(&w, v), nn)?;
    wr(&mut w, sp + 0x98, o);
    wr(&mut w, sp + 0x9C, v);
    wf(&mut w, sp + 0x94, t.d);
    fin3(&w, v)?;
    call_c(&mut w, sp, &[(A0, sext(v))], imports::func_800153C0);
    t.len = w.ctx.fpr[0].fl();
    // p
    let p0 = if !(t.len < rf(&w, 0x800A_D588)) { sub(rf(&w, 0x800A_D58C), div(t.d, t.len)?)? } else { 0.0 };
    let nd = neg(t.d)?;
    t.p = if !(p0 < 0.0) { div(p0, rf(&w, 0x800A_D590))? } else { 0.0 };
    // v -= n d; t = v; l = |t|.
    for k in 0..3 {
        let x = add(mul(nn[k as usize], nd)?, rf(&w, v + 4 * k))?;
        wf(&mut w, v + 4 * k, x);
    }
    let (vx, vy, vz) = (word(&w, v), word(&w, v + 4), word(&w, v + 8));
    wr(&mut w, sp + 0x70, vx);
    wr(&mut w, sp + 0x74, vy);
    wf(&mut w, sp + 0x60, t.p);
    wr(&mut w, sp + 0x98, o);
    wr(&mut w, sp + 0x78, vz);
    fin3(&w, sp + 0x70)?;
    call_c(&mut w, sp, &[(A0, sext(sp + 0x70))], imports::func_800153C0);
    t.l = w.ctx.fpr[0].fl();
    wf(&mut w, sp + 0x88, t.l);
    if !(rf(&w, 0x800A_D594) <= t.l) {
        return Some((w, t));
    }
    // t /= l; s, c, side, F.
    let inv = div(1.0, t.l)?;
    let tt = [mul(rf(&w, sp + 0x70), inv)?, mul(rf(&w, sp + 0x74), inv)?, mul(rf(&w, sp + 0x78), inv)?];
    wv(&mut w, sp + 0x70, tt);
    t.s = dot(tt, rv(&w, o + 0x30))?;
    wf(&mut w, sp + 0x18, tt[2]);
    wf(&mut w, sp + 0x1C, tt[0]);
    wf(&mut w, sp + 0x60, t.p);
    wr(&mut w, sp + 0x98, o);
    wf(&mut w, sp + 0x90, t.s);
    fin3(&w, o + 0x194)?;
    fin3(&w, o + 0x30)?;
    call_c(&mut w, sp, &[(A0, sext(sp + 0x64)), (A1, sext(o + 0x194)), (A2, sext(o + 0x30))], imports::func_80015538);
    fin3(&w, sp + 0x64)?;
    call_c(&mut w, sp, &[(A0, sext(sp + 0x64))], imports::func_800154D0);
    t.side = dot(tt, rv(&w, sp + 0x64))?;
    t.f = mul(mul(t.p, t.s)?, t.s)?;
    if rf(&w, 0x800A_D598) < t.f {
        let f = word(&w, o + 0x60);
        wr(&mut w, o + 0x60, f & !0x10);
        wr(&mut w, sp + 0x30, 1);
        if word(&w, o + 0x60) & 0x7000 == 0 {
            let k5 = word(&w, 0x800A_D59C);
            wr(&mut w, o + 0x264, k5);
        }
    }
    // [o + 0x1D0..] += t G
    let g = mul(mul(1.5, t.f)?, rf(&w, o + 0x1A0))?;
    let f64_ = word(&w, o + 0x64);
    for k in 0..3 {
        let x = add(mul(tt[k as usize], g)?, rf(&w, o + 0x1D0 + 4 * k))?;
        wf(&mut w, o + 0x1D0 + 4 * k, x);
    }
    // [o + 0x1F4]
    if f64_ & 0x400 == 0 {
        if !(t.s < 0.0) {
            wr(&mut w, o + 0x1F4, 0);
        } else if !(t.side < 0.0) {
            let q = div(sub(sub(t.side, t.s)?, 1.0)?, rf(&w, 0x800A_D5A4))?;
            wf(&mut w, o + 0x1F4, q);
            if q < 0.0 {
                wr(&mut w, o + 0x1F4, 0);
            }
        } else {
            let q = div(add(add(t.side, t.s)?, 1.0)?, rf(&w, 0x800A_D5A0))?;
            wf(&mut w, o + 0x1F4, q);
            if 0.0 < q {
                wr(&mut w, o + 0x1F4, 0);
            }
        }
        let x = mul(rf(&w, o + 0x1F4), mul(-150.0, t.p)?)?;
        wf(&mut w, o + 0x1F4, x);
    } else {
        wr(&mut w, o + 0x1F4, 0);
    }
    // The message.
    if !(0.0 < widen(t.f)?) {
        return Some((w, t));
    }
    wf(&mut w, sp + 0x24, t.f);
    if !(100.0 < widen(rf(&w, o + 0x1A0))?) {
        return Some((w, t));
    }
    let dt = okd(rd(&w, DT))?;
    let dtf = narrow(dt)?;
    wr(&mut w, sp + 0x98, o);
    wf(&mut w, sp + 0x8C, t.side);
    wf(&mut w, sp + 0x90, t.s);
    // func_80081700(50, dt): r = dt / K, 1 - r / (r + 50).
    let rr = div(dtf, rf(&w, 0x800A_DCB0))?;
    sub(1.0, div(rr, add(rr, 50.0)?)?)?;
    w.ctx.fpr[12].set_fl(50.0);
    w.ctx.fpr[14].set_fl(dtf);
    call_c(&mut w, sp, &[], imports::func_80081700);
    let x = mul(rf(&w, o + 0x1A4), w.ctx.fpr[0].fl())?;
    wf(&mut w, o + 0x1A4, x);
    if rf(&w, 0x800A_D5A8) < t.f {
        let f = word(&w, o + 0x60);
        wr(&mut w, o + 0x60, f | 0x4_0000);
    }
    let hit = word(&w, sp + 0x30) != 0;
    wr(&mut w, sp + 0x38, 0x4869_7474);
    let kind = if hit {
        0x4B50_6F77
    } else {
        let a_s = abs(t.s)?;
        let a_side = abs(t.side)?;
        let right = widen(t.side)? < 0.0;
        match (a_side < a_s, right) {
            (true, true) => 0x5274_4674,
            (true, false) => 0x4C74_4674,
            (false, true) => 0x5274_5364,
            (false, false) => 0x4C74_5364,
        }
    };
    wr(&mut w, sp + 0x3C, kind);
    let sp_l = narrow(widen(rf(&w, sp + 0x88))? / dt)?;
    wf(&mut w, sp + 0x40, sp_l);
    call_c(&mut w, sp, &[(A0, sext(o)), (A1, sext(sp + 0x38))], imports::func_8003F99C);
    Some((w, t))
}

/// The hit's constants, perturbed: `K0`..`K8` (`0x800AD588..0x800AD5A8`).
fn consts3() -> BoxedStrategy<Option<[f32; 9]>> {
    let div = || prop_oneof![0.1f32..2.0, -2.0f32..-0.1];
    let c = ((0.0f32..1.0, -1.0f32..1.5, div(), 0.0f32..0.5, -0.5f32..3.0), (any::<u32>(), div(), div(), -0.5f32..1.0))
        .prop_map(|((k0, k1, k2, k3, k4), (k5, k7, k6, k8))| [k0, k1, k2, k3, k4, f32::from_bits(k5), k7, k6, k8]);
    prop_oneof![3 => Just(None), 1 => c.prop_map(Some)].boxed()
}

fn put_consts3(s: &mut State, c: &[f32; 9]) {
    for (k, x) in c.iter().enumerate() {
        wf(s, 0x800A_D588 + 4 * k as u32, *x);
    }
}

fn hit_in() -> BoxedStrategy<In3> {
    let vel = prop_oneof![2 => (unit3(), prop_oneof![0.5f32..50.0, ordinary()]).prop_map(|(v, k)| v.map(|x| x * k)), 1 => prop::array::uniform3(ordinary()), 1 => axis3()];
    let speed = prop_oneof![Just(100.0f32), Just(100.0f32.next_up()), 50.0f32..200.0, ordinary()];
    let flags = (any::<u32>(), any::<u32>(), any::<bool>(), any::<bool>()).prop_map(|(a, b, clear, b10)| {
        (if clear { a & !0x7000 } else { a }, if b10 { b | 0x400 } else { b & !0x400 })
    });
    ((vel, vec3(), vec3(), vec3()), (speed, ordinary(), prop::array::uniform3(ordinary()), flags, dt(), prop::bool::weighted(0.8)))
        .prop_map(|((v, n, r, h), (speed, f1a4, acc, (f60, f64_), dt, deliver))| In3 { v, n, r, h, speed, f1a4, acc, f60, f64_, dt, deliver })
        .boxed()
}

fn hit_check(s: &State) -> Result<Trace3, TestCaseError> {
    let model = hit_model(s);
    prop_assume!(model.is_some());
    let (w, t) = model.unwrap();
    let after = run("func_80069EC0", misc::func_80069EC0, s)?;
    same_memory(&after, &w)?;
    Ok(t)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(768))]

    /// Velocities of all sizes, unit-ish and axis normals and directions,
    /// speeds around 100, both flag bits, the message delivered or not,
    /// and perturbed constants in some cases.
    #[test]
    fn func_80069EC0(seed: u64, i in hit_in(), c in consts3()) {
        let mut s = hit_state(seed, &i);
        if let Some(c) = &c {
            put_consts3(&mut s, c);
        }
        hit_check(&s)?;
    }
}

// ---- constructed cases ----

fn rnd(r: &mut difftest::Rng, lo: f32, hi: f32) -> f32 {
    lo + (hi - lo) * (r.next_u32() as f32 / 4_294_967_296.0)
}

fn rnd_unit(r: &mut difftest::Rng) -> [f32; 3] {
    loop {
        let v = [rnd(r, -1.0, 1.0), rnd(r, -1.0, 1.0), rnd(r, -1.0, 1.0)].map(f64::from);
        let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
        if l > 0.1 {
            return v.map(|x| (x / l) as f32);
        }
    }
}

/// `d = (n.x h.x + n.y h.y) + h.z n.z` as the ports compute it, and its
/// three fused forms (each product fused into the add it feeds).
fn d_variants(n: [f32; 3], h: [f32; 3]) -> (f32, [f32; 3]) {
    let (p, q, z) = (n[0] * h[0], n[1] * h[1], h[2] * n[2]);
    let u = (p + q) + z;
    (u, [n[0].mul_add(h[0], q) + z, n[1].mul_add(h[1], p) + z, h[2].mul_add(n[2], p + q)])
}

/// Pairs `(n, h)` with `|d| < 0.9` whose fused form `k` differs from `d`,
/// one per fused form, searched from a fixed seed.
fn d_separators(seed: u64) -> Vec<([f32; 3], [f32; 3], usize)> {
    let mut r = difftest::Rng::new(seed);
    let mut found = Vec::new();
    for k in 0..3 {
        loop {
            let (n, h) = (rnd_unit(&mut r), rnd_unit(&mut r));
            let (u, f) = d_variants(n, h);
            if u.abs() < 0.9 && f[k] != u {
                found.push((n, h, k));
                break;
            }
        }
    }
    found
}

fn scrape_run(s: &State) -> Trace {
    let (w, t) = scrape_model(s).expect("the case is in the domain");
    let after = compare("func_800695D4", misc::func_800695D4, s).unwrap_or_else(|d| panic!("{d}"));
    same_memory(&after, &w).unwrap();
    t
}

fn turn_run(s: &State) -> Trace2 {
    let (w, t) = turn_model(s).expect("the case is in the domain");
    let after = compare("func_80069A64", misc::func_80069A64, s).unwrap_or_else(|d| panic!("{d}"));
    same_memory(&after, &w).unwrap();
    t
}

fn hit_run(s: &State) -> Trace3 {
    let (w, t) = hit_model(s).expect("the case is in the domain");
    let after = compare("func_80069EC0", misc::func_80069EC0, s).unwrap_or_else(|d| panic!("{d}"));
    same_memory(&after, &w).unwrap();
    t
}

/// The fused-multiply-add separators of `d` against the doubles: for each
/// fused form `f` of `d`, `D0` written as `f64(max(d, f))` (exactly one of
/// the two is below it) and `D1` as `f64(min(d, f))`, in both functions,
/// plus `D0` and `D1` written equal to `d` itself (the `<` vs `<=` ties).
#[test]
fn func_800695D4_d_separators() {
    for (k, (n, h, v)) in d_separators(11).into_iter().enumerate() {
        let (u, f) = d_variants(n, h);
        assert_ne!(u, f[v]);
        let i = In1 { n, h, w: [1.0, -2.0, 0.5], r: [0.6, -0.8], a: 10.0, dt: 1.0 / 60.0 };
        for (j, (at, x)) in [(0x800A_D540u32, u.max(f[v])), (0x800A_D548, u.min(f[v])), (0x800A_D540, u), (0x800A_D548, u)].into_iter().enumerate() {
            let mut s = scrape_state((10 * k + j) as u64, &i);
            wd(&mut s, at, f64::from(x));
            scrape_run(&s);
        }
    }
}

#[test]
fn func_80069A64_d_separators() {
    for (k, (n, h, v)) in d_separators(12).into_iter().enumerate() {
        let (u, f) = d_variants(n, h);
        let i = In2 { n, h, w: [1.0, -2.0, 0.5], r: [0.6, -0.8], speed: 260.0, dt: 1.0 / 60.0 };
        for (j, (at, x)) in [(0x800A_D568u32, u.max(f[v])), (0x800A_D570, u.min(f[v])), (0x800A_D568, u), (0x800A_D570, u)].into_iter().enumerate() {
            let mut s = turn_state((10 * k + j) as u64, &i);
            wd(&mut s, at, f64::from(x));
            turn_run(&s);
        }
    }
}

/// The scrape's ties: `u = r` (so `r.x u.y == u.x r.y`, and `c'` past
/// `K3`); `c' == 0` (`u = (-1, 0, 0)`, `r = (0, 1, 0)`, where the two sides
/// give `T = -0` and `+0`); `u` replaced by `-n` (`out` vertical); and the
/// thresholds `K3`, `K2` and `-K5` written equal to the traced `c'`, `|u|`
/// and `e'` (the last with `T < 0`, so `q = +0` gives `-0` past the test).
#[test]
fn func_800695D4_ties() {
    let mut seed = 100;
    let mut next = || {
        seed += 1;
        seed
    };
    let mut r = difftest::Rng::new(5);
    // u = r: r copied from the traced out.
    for _ in 0..4 {
        let (n, h) = (rnd_unit(&mut r), rnd_unit(&mut r));
        let i = In1 { n, h, w: [1.0, 2.0, 3.0], r: [1.0, 0.0], a: 0.0, dt: 1.0 / 60.0 };
        let s = scrape_state(next(), &i);
        let Some((w, t)) = scrape_model(&s) else { continue };
        if t.e == 0.0 {
            continue;
        }
        let mut s = scrape_state(next(), &In1 { r: [rf(&w, OUT), rf(&w, OUT + 4)], ..i.clone() });
        let t = scrape_run(&s);
        // and K3 written equal to c' (about 1).
        wf(&mut s, 0x800A_D554, t.c);
        scrape_run(&s);
    }
    // c' == 0: n = z, h = x give out = (-1, 0, 0).
    for a in [0.0f32, 20.0] {
        let i = In1 { n: [0.0, 0.0, 1.0], h: [1.0, 0.0, 0.0], w: [1.0, 2.0, 3.0], r: [0.0, 1.0], a, dt: 1.0 / 60.0 };
        let t = scrape_run(&scrape_state(next(), &i));
        assert!(t.c == 0.0 && t.q < 0.0, "{t:?}");
    }
    // u = -n: n = x, h = z give out = (0, 0, -1). With a small n.z, `u.z =
    // -n.z` is not 0 and `out.z u.z` reaches `s` (the sum is rounding noise
    // around 0, `u` being -n and `out` perpendicular to n); r on either
    // side picks either sign of T.
    for (n, r) in [([1.0f32, 0.0, 0.0], [0.3f32, 0.4f32]), ([-0.0, 1.0, 0.0], [0.3, 0.4])] {
        let i = In1 { n, h: [0.0, 0.0, 1.0], w: [1.0, 2.0, 3.0], r, a: 5.0, dt: 0.5 };
        let t = scrape_run(&scrape_state(next(), &i));
        assert!(t.lu < 0.01, "{t:?}");
    }
    for nz in [0.005f32, -0.003, 0.0071, 0.0013, -0.0091, 0.0047] {
        let nx = (1.0 - f64::from(nz) * f64::from(nz)).sqrt() as f32;
        for r in [[-1.0f32, 1.0], [-1.0, -1.0], [-1.0, 0.3], [-0.2, -1.0]] {
            let i = In1 { n: [nx, 0.0, nz], h: [0.0, 0.0, 1.0], w: [1.0, 2.0, 3.0], r, a: 0.0, dt: 0.5 };
            let t = scrape_run(&scrape_state(next(), &i));
            assert!(t.lu < 0.01 && t.c >= 0.0 && t.q < 0.0, "{t:?}");
        }
    }
    // K3, K2 and K5 ties from traced values.
    let mut done = [0; 3];
    for _ in 0..200 {
        if done.iter().all(|&d| d >= 2) {
            break;
        }
        let (n, h) = (rnd_unit(&mut r), rnd_unit(&mut r));
        let rr = [rnd(&mut r, -1.0, 1.0), rnd(&mut r, -1.0, 1.0)];
        let i = In1 { n, h, w: [1.0, 2.0, 3.0], r: rr, a: rnd(&mut r, 0.0, 40.0), dt: 1.0 / 60.0 };
        let s = scrape_state(next(), &i);
        let Some((_, t)) = scrape_model(&s) else { continue };
        if 0.0 < t.c && t.c < 1.0 && t.q < 0.0 && done[0] < 2 {
            let mut s2 = s.clone();
            wf(&mut s2, 0x800A_D554, t.c);
            scrape_run(&s2);
            done[0] += 1;
        }
        if t.lu > 0.0 && done[1] < 2 {
            let mut s2 = s.clone();
            wf(&mut s2, 0x800A_D550, t.lu);
            scrape_run(&s2);
            done[1] += 1;
        }
        if t.t < 0.0 && t.ep < 0.0 && done[2] < 2 {
            let mut s2 = s.clone();
            wf(&mut s2, 0x800A_D55C, -t.ep);
            let t2 = scrape_run(&s2);
            assert_eq!(t2.q.to_bits(), 0);
            done[2] += 1;
        }
    }
    assert!(done.iter().all(|&d| d >= 2), "{done:?}");
}

/// Unit `(hx, hy)` whose computed length is exactly 1.0 (`sqrt(fl(hx^2) +
/// fl(hy^2))` in f32), with `hx hy` inexact and its rounding error of the
/// sign asked for.
fn unit_pair(r: &mut difftest::Rng, positive_err: bool) -> (f32, f32) {
    loop {
        let hx = rnd(r, 0.3, 0.95);
        let hy0 = (1.0 - f64::from(hx) * f64::from(hx)).sqrt() as f32;
        let mut hy = hy0;
        for _ in 0..8 {
            if (hy * hy + hx * hx).sqrt() == 1.0 {
                let err = f64::from(hx) * f64::from(hy) - f64::from(hx * hy);
                if err != 0.0 && (err > 0.0) == positive_err {
                    return (hx, hy);
                }
            }
            hy = hy.next_up();
        }
    }
}

/// The turn's side test `0 < (c.x r.x + c.y r.y) + r.z c.z` at an exact
/// zero: `n = z`, `h = (hx, hy, 0)` of computed length 1 (so `c = (-hy, hx,
/// 0)` exactly), `r = -h` (so `c' ~ 1`): the unfused sum is `fl(hx hy) -
/// fl(hx hy) = 0`, the fused ones are `+-` the product's rounding error,
/// one of each sign per case (both signs searched). Also `b` at `-0`
/// (`n x h = 0` gives `A = 0`), the length threshold `K` written equal to
/// the traced `|u|`, and `u = -n`.
#[test]
fn func_80069A64_ties() {
    let mut r = difftest::Rng::new(7);
    let mut seed = 200;
    for positive in [true, false, true, false] {
        let (hx, hy) = unit_pair(&mut r, positive);
        let p = hx * hy;
        assert_ne!((-hy).mul_add(-hx, hx * -hy), 0.0);
        assert_ne!(hx.mul_add(-hy, p), 0.0);
        let i = In2 { n: [0.0, 0.0, 1.0], h: [hx, hy, 0.0], w: [1.0, 2.0, 3.0], r: [-hx, -hy], speed: 120.0, dt: 1.0 / 60.0 };
        seed += 1;
        let t = turn_run(&turn_state(seed, &i));
        assert!(t.side == 0.0 && t.c > 0.0, "{t:?}");
    }
    // b = -0: n x h = 0.
    for speed in [100.0f32, 220.0] {
        let i = In2 { n: [0.1, 0.0, 0.0], h: [0.1, 0.0, 0.0], w: [1.0, 2.0, 3.0], r: [0.5, 0.5], speed, dt: 1.0 / 60.0 };
        seed += 1;
        let t = turn_run(&turn_state(seed, &i));
        assert_eq!(t.ang, 0.0);
    }
    // u = -n.
    let i = In2 { n: [1.0, 0.0, 0.0], h: [0.0, 0.0, 1.0], w: [1.0, 2.0, 3.0], r: [0.3, 0.4], speed: 300.0, dt: 0.5 };
    let t = turn_run(&turn_state(seed + 1, &i));
    assert!(t.lu < 0.01);
    // K = |u|.
    let mut n = 0;
    while n < 3 {
        let i = In2 { n: rnd_unit(&mut r), h: rnd_unit(&mut r), w: [1.0, 2.0, 3.0], r: [rnd(&mut r, -1.0, 1.0), 0.5], speed: 180.0, dt: 1.0 / 60.0 };
        seed += 1;
        let mut s = turn_state(seed, &i);
        let Some((_, t)) = turn_model(&s) else { continue };
        if t.lu > 0.0 {
            wf(&mut s, 0x800A_D584, t.lu);
            turn_run(&s);
            n += 1;
        }
    }
}

/// A plain hit: `n = z`, a direction `r` and heading `h = -z`, speed 150
/// (no message unless changed), the frame time 1/60.
fn hit_in_base(v: [f32; 3], r: [f32; 3]) -> In3 {
    In3 { v, n: [0.0, 0.0, 1.0], r, h: [0.0, 0.0, -1.0], speed: 150.0, f1a4: 1.0, acc: [1.0, 2.0, 3.0], f60: 0, f64_: 0, dt: 1.0 / 60.0, deliver: true }
}

/// The hit's ties and exact zeros (with `n = z`, `h = -z`, so `c = h x r`
/// is `r` turned by 90 degrees in the plane, and `d = 0`, `p = 1`):
/// - `s = +0` with `side = fl(a^2) + fl(b^2) > 1` (`t = (a, b, 0)`, `r =
///   (-b, a, 0)`): only `s <= 0` would reach `q = (side - 1) / K6 > 0`.
/// - `side = +0` with `s = -2` (`t = -(rx, ry)`, `r = 2 (rx, ry)`): the
///   `side < 0` tie, and the fused side products leave `+-` the rounding
///   error of `rx ry` (both signs searched); only a negative side changes
///   `q`.
/// - `|side| == |s|` (`t.x == t.y`, `r = x`) and `side = 0` against `0.0`
///   in the message kind.
/// - `q == 0` in both branches with `K6`, `K7` written negative (so `q =
///   -0` and the replacement `+0` differ).
/// - `K0`, `K3`, `K4`, `K8` written equal to the traced `L`, `l`, `F`.
#[test]
fn func_80069EC0_ties() {
    let mut rg = difftest::Rng::new(9);
    let mut seed = 300;
    let mut next = || {
        seed += 1;
        seed
    };
    // s = +0, side > 1.
    let mut n = 0;
    while n < 2 {
        let a = rnd(&mut rg, 0.3, 0.95);
        let mut b = (1.0 - f64::from(a) * f64::from(a)).sqrt() as f32;
        for _ in 0..8 {
            if (b * b + a * a).sqrt() == 1.0 && a * a + b * b > 1.0 {
                let t = hit_run(&hit_state(next(), &hit_in_base([a, b, 0.0], [-b, a, 0.0])));
                assert!(t.s == 0.0 && t.side > 1.0, "{t:?}");
                n += 1;
                break;
            }
            b = b.next_up();
        }
    }
    // side = +0, s = -2: the tie and both error signs.
    for positive in [true, false] {
        let (rx, ry) = unit_pair(&mut rg, positive);
        for speed in [150.0f32, 50.0] {
            let mut i = hit_in_base([-rx, -ry, 0.0], [2.0 * rx, 2.0 * ry, 0.0]);
            i.speed = speed;
            let t = hit_run(&hit_state(next(), &i));
            assert!(t.side == 0.0 && t.s < -1.0, "{t:?}");
        }
    }
    // |side| == |s| (s = t.x, side = -t.y) and side = 0 in the kind.
    for (v, rr) in [([0.3f32, 0.3, 0.0], [1.0f32, 0.0, 0.0]), ([2.0, 2.0, 0.0], [1.0, 0.0, 0.0]), ([1.0, 0.0, 0.0], [0.5, 0.0, 0.0]), ([-1.0, 0.0, 0.0], [-0.5, 0.0, 0.0])] {
        let t = hit_run(&hit_state(next(), &hit_in_base(v, rr)));
        assert!(t.f > 0.0 && t.f <= 0.7 && (t.side.abs() == t.s.abs() || t.side == 0.0), "{t:?}");
    }
    // q == 0 with K6, K7 negative (side >= 0: t = (-1, 0, 0); side < 0: t =
    // (-1, 2^-30, 0)).
    for (v, at) in [([-1.0f32, 0.0, 0.0], 0x800A_D5A4u32), ([-1.0, 2.0f32.powi(-30), 0.0], 0x800A_D5A0)] {
        for k in [-0.5f32, 0.4] {
            let mut s = hit_state(next(), &hit_in_base(v, [1.0, 0.0, 0.0]));
            wf(&mut s, at, k);
            hit_run(&s);
        }
    }
    // K0 = L, K3 = l, K4 = F, K8 = F from traced values.
    let mut done = [0; 4];
    for _ in 0..400 {
        if done.iter().all(|&d| d >= 2) {
            break;
        }
        let mut i = hit_in_base([rnd(&mut rg, -3.0, 3.0), rnd(&mut rg, -3.0, 3.0), rnd(&mut rg, -3.0, 3.0)], rnd_unit(&mut rg));
        i.n = rnd_unit(&mut rg);
        i.h = rnd_unit(&mut rg);
        i.speed = 120.0;
        let s = hit_state(next(), &i);
        let Some((_, t)) = hit_model(&s) else { continue };
        for (k, at, x) in [(0, 0x800A_D588u32, t.len), (1, 0x800A_D594, t.l), (2, 0x800A_D598, t.f), (3, 0x800A_D5A8, t.f)] {
            if done[k] < 2 && x > 0.0 && (k < 2 || t.l >= 0.01) {
                let mut s2 = s.clone();
                wf(&mut s2, at, x);
                hit_run(&s2);
                done[k] += 1;
            }
        }
    }
    assert!(done.iter().all(|&d| d >= 2), "{done:?}");
}

/// The turn's `|b| < |L|` at a tie: `n = z`, `h = x` give `c = y`, `out =
/// (-1, 0, 0)` exactly, `e = -1`, `A = -90`, `b = 100` below speed 200; with
/// `w = 0` and `dt = 0.5`, `v = t = (100, -0, -0)` and `L = sqrt(100^2) =
/// 100 = |b|`. Scaling by `|b / L| = 1` would leave memory alone but `a2 =
/// v` (the scale's argument) instead of the value left by the
/// multiply-add.
#[test]
fn func_80069A64_length_tie() {
    for speed in [100.0f32, 150.0] {
        let i = In2 { n: [0.0, 0.0, 1.0], h: [1.0, 0.0, 0.0], w: [0.0, 0.0, 0.0], r: [0.6, 0.8], speed, dt: 0.5 };
        let t = turn_run(&turn_state(400, &i));
        assert!(t.b == 100.0 && t.l == 100.0, "{t:?}");
    }
}

/// The scrape's `|k| < |L|` at `k = L = 0`: `a` past 50 gives `e' = k = 0`,
/// and `w = 0` makes `v = t (dt 2) + w = 0`. The C doesn't divide; `<=`
/// would scale by `0 / 0`.
#[test]
fn func_800695D4_zero_step() {
    for (n, h) in [([0.0f32, 0.0, 1.0], [1.0f32, 0.0, 0.0]), ([0.6, 0.0, 0.8], [0.0, 1.0, 0.0])] {
        let i = In1 { n, h, w: [0.0, 0.0, 0.0], r: [0.6, 0.8], a: 60.0, dt: 1.0 / 60.0 };
        let t = scrape_run(&scrape_state(500, &i));
        assert!(t.k == 0.0 && t.l == 0.0, "{t:?}");
    }
}
