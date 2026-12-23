//! Depth 3 at 0x8006DB1C..0x80076B34 (game::misc): a pod's engine pitch.
//! Recompiled C vs Rust with the callees as C (osGetCount as the hw double
//! under the random number generator's first call). The models replay the
//! callees' C on a copy of the state in the same order with the same
//! arguments (and the s registers and callee-saved FPRs the port holds),
//! adding the functions' own loads and stores; whole RDRAM is compared.

// Tests are named after the functions (func_8006DB1C), capitals included.
#![allow(non_snake_case)]

use difftest::rom::baserom;
use difftest::{compare, hw, State};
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

fn half(s: &State, a: u32) -> i16 {
    (word(s, a & !3) >> (16 * (1 - ((a >> 1) & 1)))) as u16 as i16
}

fn rf(s: &State, a: u32) -> f32 {
    f32::from_bits(word(s, a))
}

fn rd(s: &State, a: u32) -> f64 {
    f64::from_bits(u64::from(word(s, a)) << 32 | u64::from(word(s, a + 4)))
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
    s.randomise_memory(seed ^ 0xDB1C, SP_AT - 0x600, 0x640);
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

fn rom_word(va: u32) -> u32 {
    let o = (va - 0x8000_0400 + 0x1000) as usize;
    u32::from_be_bytes(baserom()[o..o + 4].try_into().unwrap())
}

fn rom_d(va: u32) -> f64 {
    f64::from_bits(u64::from(rom_word(va)) << 32 | u64::from(rom_word(va + 4)))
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

fn wd(s: &mut State, a: u32, v: f64) {
    let b = v.to_bits();
    wr(s, a, (b >> 32) as u32);
    wr(s, a + 4, b as u32);
}

/// Runs a callee's C on `w` with `sp` at `SP_AT - frame` and `regs` set
/// (arguments, and the registers the port holds at the call); returns
/// `v0`.
fn call_c(w: &mut State, frame: u32, regs: &[(usize, u64)], f: RecompFn) -> u64 {
    for &(r, v) in regs {
        w.ctx.gpr[r] = v;
    }
    w.ctx.gpr[SP] = sext(SP_AT - frame);
    w.run(f);
    w.ctx.gpr[V0]
}

// ---- guarded arithmetic (NaN operands abort the C) ----

fn ck(x: f32) -> Option<f32> {
    (!x.is_nan()).then_some(x)
}

fn ckd(x: f64) -> Option<f64> {
    (!x.is_nan()).then_some(x)
}

fn mul(a: f32, b: f32) -> Option<f32> {
    Some(ck(a)? * ck(b)?)
}

fn add(a: f32, b: f32) -> Option<f32> {
    Some(ck(a)? + ck(b)?)
}

fn sub(a: f32, b: f32) -> Option<f32> {
    Some(ck(a)? - ck(b)?)
}

fn div(a: f32, b: f32) -> Option<f32> {
    Some(ck(a)? / ck(b)?)
}

fn to_d(a: f32) -> Option<f64> {
    Some(f64::from(ck(a)?))
}

fn to_s(a: f64) -> Option<f32> {
    Some(ckd(a)? as f32)
}

fn dmul(a: f64, b: f64) -> Option<f64> {
    Some(ckd(a)? * ckd(b)?)
}

fn dadd(a: f64, b: f64) -> Option<f64> {
    Some(ckd(a)? + ckd(b)?)
}

fn dsub(a: f64, b: f64) -> Option<f64> {
    Some(ckd(a)? - ckd(b)?)
}

/// Finite values in the game's range.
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

/// Finite values over a wider range (thresholds of a few thousand).
fn wide() -> BoxedStrategy<f32> {
    prop_oneof![3 => fin(), 2 => -4000.0f32..4000.0, 1 => -1.0e6f32..1.0e6].boxed()
}

// ---- the random number generator ----

const SEEDED: u32 = 0x800A_6770;
const RSTATE: u32 = 0x8012_0C30;
const MUL: u32 = 0x41C6_4E6D;

fn inverse(a: u32) -> u32 {
    let mut x = a;
    for _ in 0..5 {
        x = x.wrapping_mul(2u32.wrapping_sub(a.wrapping_mul(x)));
    }
    x
}

/// The state before `x` (the generator's step backwards).
fn before(x: u32) -> u32 {
    x.wrapping_sub(0x3039).wrapping_mul(inverse(MUL))
}

/// Seeds the generator so that output `nth` (0-based, when seeded) is
/// `x`, or sets the state as given.
fn seed_rng(s: &mut State, seeded: bool, state0: u32, force: Option<(u32, u32)>) {
    wb(s, SEEDED, u8::from(seeded));
    let x0 = match (seeded, force) {
        (true, Some((nth, x))) => {
            let mut st = x;
            for _ in 0..=nth {
                st = before(st);
            }
            st
        }
        _ => state0,
    };
    wr(s, RSTATE, x0);
}

/// `f32(v) / 2^31` as the C computes it.
fn unit(v: u64) -> f32 {
    (v as u32 as i32) as f32 / 2_147_483_648.0f32
}

fn edge() -> BoxedStrategy<u32> {
    prop_oneof![Just(0x7FFF_FFFFu32), Just(0x7FFF_FFC0u32), Just(0u32), Just(0x8000_0000u32), any::<u32>()].boxed()
}

// ---- func_8006DB1C: a pod's engine pitch ----

const PO: u32 = 0x8030_0000;
const REC: u32 = 0x8031_0000;
const DT: u32 = 0x8012_0BF0;
/// The ROM floats `K0..K15` (`0x800AD6B8 + 4k`) and the doubles `D0`, `D1`.
const KS: u32 = 0x800A_D6B8;
const D0: u32 = 0x800A_D6F8;
const D1: u32 = 0x800A_D700;
const T0: u32 = 0x800A_5B64;
const E: u32 = 0x800A_5B60;
const A: u32 = 0x800A_5B68;
const C: u32 = 0x800A_6700;

/// The random number whose `f32(n) / 2^31` is about the ROM's `K_i`
/// (read from baserom.z64), for the gear thresholds `K8`, `K9`.
fn at_k(i: u32) -> u32 {
    (f64::from(f32::from_bits(rom_word(KS + 4 * i))) * 2_147_483_648.0) as u32
}

fn k(s: &State, i: u32) -> f32 {
    rf(s, KS + 4 * i)
}

#[derive(Clone, Debug)]
struct Engine {
    seed: u64,
    bit25: bool,
    /// The bits of `[o + 0x64]` below 25 all clear (so the shifted word is
    /// 0 when bit 25 is).
    low64: bool,
    bit8: bool,
    /// Bits 15, 16 of `[o + 0x60]`.
    b15: bool,
    b16: bool,
    /// `h[r + 0x5C]`: 1 or any.
    h: Option<i16>,
    /// `r` placed so that `h` is a half of `[o + 0x138]` (0 upper, 1 lower).
    alias: Option<u8>,
    /// `[o + 0x108]`, `+0x12C`, `+0x130`, `+0x134`, `+0x22C`, `+0x234`.
    x: [f32; 6],
    gear: u32,
    base: u32,
    t0: f32,
    e: f32,
    /// `[0x800A5B68]` and `[0x800A6700]` written, or the ROM's.
    a: Option<f32>,
    c: Option<f32>,
    /// Perturbed `K`s (index, value) and doubles.
    ks: Vec<(u32, f32)>,
    d: Option<(f64, f64)>,
    dt: f64,
    seeded: bool,
    state0: u32,
    force: Option<(u32, u32)>,
    count0: u32,
}

fn gear() -> BoxedStrategy<u32> {
    prop_oneof![6 => (-3i32..10).prop_map(|g| g as u32), 1 => Just(i32::MIN as u32), 1 => Just(i32::MAX as u32), 1 => Just((i32::MIN + 1) as u32), 1 => any::<u32>()].boxed()
}

fn engine_strategy() -> BoxedStrategy<Engine> {
    (
        (any::<u64>(), prop::bool::weighted(0.2), prop::bool::weighted(0.1), prop::bool::weighted(0.25), any::<bool>(), any::<bool>(), prop::option::weighted(0.8, any::<i16>()), prop::option::weighted(0.1, 0u8..2)),
        (prop::array::uniform6(wide()), gear(), gear(), prop_oneof![fin(), wide()], prop_oneof![2 => fin(), 1 => Just(0.0f32), 1 => Just(-0.0f32)]),
        (prop_oneof![3 => fin().prop_map(Some), 1 => Just(None)], prop_oneof![4 => fin().prop_map(Some), 1 => Just(None), 1 => Just(Some(0.0f32))]),
        (
            prop::collection::vec((0u32..16, wide()), 0..4),
            prop::option::weighted(0.3, (-3.0f64..3.0, -3.0f64..3.0)),
            prop_oneof![4 => 0.0f64..0.1, 1 => Just(0.0f64), 1 => -0.1f64..0.0, 1 => 0.0f64..100.0],
        ),
        (prop::bool::weighted(0.8), any::<u32>(), prop::option::weighted(0.4, (0u32..2, prop_oneof![3 => edge(), 1 => Just(at_k(8)), 1 => Just(at_k(9))])), any::<u32>()),
    )
        .prop_map(|((seed, bit25, low64, bit8, b15, b16, h, alias), (x, gear, base, t0, e), (a, c), (ks, d, dt), (seeded, state0, force, count0))| Engine {
            seed,
            bit25,
            low64,
            bit8,
            b15,
            b16,
            h,
            alias,
            x,
            gear,
            base,
            t0,
            e,
            a,
            c,
            ks,
            d,
            dt,
            seeded,
            state0,
            force,
            count0,
        })
        .boxed()
}

fn engine_state(c: &Engine) -> State {
    let mut s = state(c.seed);
    s.randomise_memory(c.seed ^ 0x6DB1, PO, 0x2000);
    s.randomise_memory(c.seed ^ 0x1E70, REC, 0x100);
    let set = |w: u32, bit: u32, on: bool| if on { w | 1 << bit } else { w & !(1 << bit) };
    let w64 = word(&s, PO + 0x64) & if c.low64 { !0x01FF_FFFF } else { !0 };
    wr(&mut s, PO + 0x64, set(w64, 25, c.bit25));
    let w60 = set(set(set(word(&s, PO + 0x60), 8, c.bit8), 15, c.b15), 16, c.b16);
    wr(&mut s, PO + 0x60, w60);
    let r = match c.alias {
        Some(lo) => PO + 0x138 - 0x5C + 2 * u32::from(lo),
        None => REC,
    };
    wr(&mut s, PO + 0x1E70, r);
    if c.alias.is_none() {
        wh(&mut s, REC + 0x5C, c.h.unwrap_or(1) as u16);
    }
    for (off, v) in [0x108u32, 0x12C, 0x130, 0x134, 0x22C, 0x234].into_iter().zip(c.x) {
        wf(&mut s, PO + off, v);
    }
    wr(&mut s, PO + 0x23C, c.gear);
    wr(&mut s, PO + 0x238, c.base);
    wf(&mut s, T0, c.t0);
    wf(&mut s, E, c.e);
    if let Some(a) = c.a {
        wf(&mut s, A, a);
    }
    if let Some(x) = c.c {
        wf(&mut s, C, x);
    }
    for &(i, v) in &c.ks {
        wf(&mut s, KS + 4 * i, v);
    }
    if let Some((d0, d1)) = c.d {
        wd(&mut s, D0, d0);
        wd(&mut s, D1, d1);
    }
    wd(&mut s, DT, c.dt);
    seed_rng(&mut s, c.seeded, c.state0, c.force);
    s.ctx.gpr[A0] = sext(PO);
    s
}

/// What a case of [`engine_model`] went through.
#[derive(Default, Debug, Clone)]
struct Path {
    bit25: bool,
    clamp108: bool,
    h1: bool,
    q3: bool,
    timer: bool,
    down: bool,
    up: bool,
    moved: bool,
    e_pos: bool,
    qy: bool,
    bits: bool,
    y_pos: bool,
    cap: bool,
    floor: bool,
    rise: bool,
    fall: bool,
    over: bool,
}

/// The gear test `|d| < 3` as two signed tests of `d` and `-d`.
fn near(d: u32) -> bool {
    (d as i32) < 3 && (0u32.wrapping_sub(d) as i32) < 3
}

fn engine_model(s: &State) -> Option<(State, Path)> {
    let mut w = s.clone();
    let mut p = Path::default();
    let fr = SP_AT - 0x30;
    let o = s.ctx.gpr[A0] as u32;
    let dt = rd(&w, DT);
    wr(&mut w, fr + 0x14, s.ctx.gpr[RA] as u32);
    let t0 = word(&w, T0);
    wr(&mut w, o + 0x230, t0);
    if word(&w, o + 0x64) & 1 << 25 != 0 {
        p.bit25 = true;
        let (k0, k1) = (k(&w, 0), k(&w, 1));
        let x = rf(&w, o + 0x108);
        wf(&mut w, o + 0x230, k1);
        if k0 < x {
            let v = to_s(dsub(to_d(x)?, dmul(100.0, dt)?)?)?;
            wf(&mut w, o + 0x108, v);
        } else {
            p.clamp108 = true;
            wf(&mut w, o + 0x108, k0);
        }
        let k2 = k(&w, 2);
        wf(&mut w, o + 0x70, k2);
        wf(&mut w, o + 0x74, 400.0);
    } else {
        wr(&mut w, fr + 0x30, o);
        call_c(&mut w, 0x30, &[], imports::func_8007EE40);
        let c = w.ctx.fpr[0].fl();
        let b = div(k(&w, 3), c)?;
        let a = div(rf(&w, A), k(&w, 4))?;
        let q = mul(a, b)?;
        wf(&mut w, fr + 0x1C, q);
        let flags = word(&w, o + 0x60);
        let r = word(&w, o + 0x1E70);
        if flags & 0x100 != 0 {
            wf(&mut w, o + 0x138, 0.0);
            if half(&w, r + 0x5C) == 1 {
                p.h1 = true;
                let t = mul(rf(&w, o + 0x230), k(&w, 5))?;
                wf(&mut w, o + 0x230, t);
            } else {
                let q3 = mul(q, 3.0)?;
                let kk = if q3 < rf(&w, o + 0x130) {
                    p.q3 = true;
                    k(&w, 6)
                } else {
                    k(&w, 7)
                };
                let t = mul(rf(&w, o + 0x230), kk)?;
                wf(&mut w, o + 0x230, t);
            }
        } else if half(&w, r + 0x5C) == 1 {
            p.h1 = true;
            wf(&mut w, o + 0x138, 0.0);
        } else {
            let t = to_s(dsub(to_d(rf(&w, o + 0x234))?, dt)?)?;
            wf(&mut w, o + 0x234, t);
            if rf(&w, o + 0x234) < 0.0 {
                p.timer = true;
                wr(&mut w, fr + 0x30, o);
                wf(&mut w, fr + 0x20, a);
                wf(&mut w, fr + 0x28, b);
                let n = call_c(&mut w, 0x30, &[], imports::func_80082BE0);
                let t = add(mul(unit(n), 10.0)?, 8.0)?;
                wf(&mut w, o + 0x234, t);
                let n = call_c(&mut w, 0x30, &[], imports::func_80082BE0);
                let u = unit(n);
                if u < k(&w, 8) {
                    p.down = true;
                    let g = word(&w, o + 0x23C).wrapping_sub(1);
                    wr(&mut w, o + 0x23C, g);
                    let keep = !((g as i32) < 2) && near(g.wrapping_sub(word(&w, o + 0x238)));
                    if keep {
                        p.moved = true;
                    } else {
                        wr(&mut w, o + 0x23C, g.wrapping_add(1));
                    }
                } else if k(&w, 9) < u {
                    p.up = true;
                    let g = word(&w, o + 0x23C).wrapping_add(1);
                    let d = g.wrapping_sub(word(&w, o + 0x238));
                    wr(&mut w, o + 0x23C, g);
                    if near(d) {
                        p.moved = true;
                    } else {
                        wr(&mut w, o + 0x23C, g.wrapping_sub(1));
                    }
                }
            }
            let gf = word(&w, o + 0x23C) as i32 as f32;
            if 0.0 < rf(&w, E) {
                p.e_pos = true;
                let t = mul(rf(&w, o + 0x230), k(&w, 10))?;
                wf(&mut w, o + 0x230, t);
                let (e, t) = (rf(&w, E), rf(&w, o + 0x230));
                let z = sub(1.0, mul(sub(gf, 1.0)?, e)?)?;
                let t = mul(t, z)?;
                wf(&mut w, o + 0x230, t);
            } else {
                let sv = mul(add(mul(sub(gf, 1.0)?, a)?, k(&w, 11))?, b)?;
                wf(&mut w, o + 0x138, sv);
                let y = rf(&w, o + 0x12C);
                let qq = mul(rf(&w, fr + 0x1C), 0.25)?;
                let bits = word(&w, o + 0x60);
                let z = if qq < y && bits & 0x1_8000 != 0 {
                    p.qy = true;
                    p.bits = true;
                    let y2 = rf(&w, o + if bits & 0x8000 != 0 { 0x130 } else { 0x134 });
                    if 0.0 < y2 {
                        p.y_pos = true;
                        mul(k(&w, 12), y2)?
                    } else {
                        mul(k(&w, 13), y2)?
                    }
                } else {
                    p.qy |= qq < y;
                    mul(sub(y, rf(&w, o + 0x138))?, 10.0)?
                };
                let mut t = add(div(mul(z, 40.0)?, b)?, k(&w, 15))?;
                let k14 = k(&w, 14);
                if k14 < t {
                    p.cap = true;
                    t = k14;
                }
                if t < 0.5 {
                    p.floor = true;
                    t = 0.5;
                }
                wf(&mut w, o + 0x230, t);
            }
        }
    }
    let v = rf(&w, o + 0x22C);
    let t = rf(&w, o + 0x230);
    if v < t {
        p.rise = true;
        let x = to_s(dadd(to_d(v)?, dmul(rd(&w, D0), dt)?)?)?;
        wf(&mut w, o + 0x22C, x);
        if t < rf(&w, o + 0x22C) {
            p.over = true;
            wf(&mut w, o + 0x22C, t);
        }
    } else if t < v {
        p.fall = true;
        let x = to_s(dsub(to_d(v)?, dmul(rd(&w, D1), dt)?)?)?;
        wf(&mut w, o + 0x22C, x);
        if rf(&w, o + 0x22C) < t {
            p.over = true;
            wf(&mut w, o + 0x22C, t);
        }
    }
    Some((w, p))
}

fn engine_case(c: &Engine) -> Result<Option<Path>, TestCaseError> {
    let _count = hw::install_count(vec![c.count0]);
    let s = engine_state(c);
    let Some((want, p)) = engine_model(&s) else { return Ok(None) };
    let after = run("func_8006DB1C", misc::func_8006DB1C, &s)?;
    same_memory(&after, &want)?;
    Ok(Some(p))
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// Both flag bits, `h` 1 or any (or a half of `[o + 0x138]`), the
    /// fields over a wide range, gears near and far from the base (and at
    /// the integer limits), the globals and the `K`s perturbed, `dt` small,
    /// zero, negative or large, the generator seeded or not with outputs
    /// forced near the gear thresholds.
    #[test]
    fn func_8006DB1C(c in engine_strategy()) {
        let p = engine_case(&c)?;
        prop_assume!(p.is_some());
    }
}

fn base_engine() -> Engine {
    Engine {
        seed: 3,
        bit25: false,
        low64: false,
        bit8: false,
        b15: false,
        b16: false,
        h: Some(0),
        alias: None,
        x: [0.0, 10.0, 20.0, -30.0, 1.0, 1.0],
        gear: 4,
        base: 3,
        t0: 0.5,
        e: 0.0,
        a: Some(2.0),
        c: Some(2.0),
        ks: vec![],
        d: None,
        dt: 1.0 / 60.0,
        seeded: true,
        state0: 0x1234_5678,
        force: None,
        count0: 1,
    }
}

fn must(c: &Engine) -> Path {
    engine_case(c).unwrap_or_else(|e| panic!("{c:?}: {e}")).unwrap_or_else(|| panic!("{c:?}: outside the domain"))
}

/// The strategy reaches every path, by the model alone.
#[test]
fn coverage_8006DB1C() {
    use proptest::strategy::ValueTree;
    use proptest::test_runner::TestRunner;
    let mut runner = TestRunner::deterministic();
    let mut n = [0usize; 17];
    let mut ended = 0;
    for _ in 0..2000 {
        let c = engine_strategy().new_tree(&mut runner).unwrap().current();
        let _count = hw::install_count(vec![c.count0]);
        let Some((_, p)) = engine_model(&engine_state(&c)) else { continue };
        ended += 1;
        for (i, b) in [p.bit25, p.clamp108, p.h1, p.q3, p.timer, p.down, p.up, p.moved, p.e_pos, p.qy, p.bits, p.y_pos, p.cap, p.floor, p.rise, p.fall, p.over].into_iter().enumerate() {
            n[i] += usize::from(b);
        }
    }
    println!("{ended} of 2000: {n:?}");
    assert!(ended > 1500);
    assert!(n.iter().all(|&x| x > 15), "{n:?}");
}

/// The `q` the model spilled at `sp + 0x1C` (bit 25 clear).
fn model_q(s: &State) -> f32 {
    let (w, _) = engine_model(s).expect("in the domain");
    rf(&w, SP_AT - 0x30 + 0x1C)
}

/// Thresholds written equal to the value compared: `x = K0`, `3 q = [o +
/// 0x130]`, `q / 4 = [o + 0x12C]` (with bit 15 or 16, so both sides differ),
/// the timer landing on `+0` and `-0`, the random number equal to `K8` and
/// `K9`, `v = T` with a negative `dt`, and the approach landing on a signed
/// zero against the other zero.
#[test]
fn func_8006DB1C_ties() {
    let b = base_engine();
    // x = K0 (K0 written): clamped, not decreased.
    for x in [7.0f32, -2.5, 0.0] {
        let p = must(&Engine { bit25: true, x: [x, 0.0, 0.0, 0.0, 1.0, 1.0], ks: vec![(0, x)], dt: 0.5, ..b.clone() });
        assert!(p.clamp108);
    }
    // 3 q = [o + 0x130] and q / 4 = [o + 0x12C].
    for (c, a) in [(2.0f32, 5.0f32), (3.0, 7.0), (-0.75, 1.5)] {
        for bits in [(true, false), (false, true), (true, true)] {
            let e = Engine { bit8: true, h: Some(0), c: Some(c), a: Some(a), b15: bits.0, b16: bits.1, ..b.clone() };
            let q = model_q(&engine_state(&e));
            let mut x = e.x;
            x[2] = q * 3.0;
            let p = must(&Engine { x, ..e.clone() });
            assert!(!p.q3 && !p.h1);
            let mut x = e.x;
            x[1] = q * 0.25;
            x[5] = 5.0;
            let p = must(&Engine { bit8: false, x, ..e.clone() });
            assert!(!p.qy && !p.timer);
        }
    }
    // The timer lands on +0 (t = dt) or -0 (t = -0, dt = 0): no new gear.
    for (t, dt) in [(0.25f32, 0.25f64), (1.0 / 3.0, f64::from(1.0f32 / 3.0)), (-0.0, 0.0)] {
        let p = must(&Engine { x: [0.0, 10.0, 20.0, -30.0, 1.0, t], dt, ..b.clone() });
        assert!(!p.timer);
    }
    // The second random number equal to K8, to K9, or both.
    // (0x4000_0041 and 0x2000_0021 convert up to nearest, down toward
    // zero: the conversion's rounding then decides the tie.)
    for out in [0x0100_0000u32, 0x2000_0000, 0x4000_0000, 0x7000_0000, 0x4000_0041, 0x2000_0021] {
        let u = unit(u64::from(out));
        for ks in [vec![(8, u), (9, u)], vec![(8, u)], vec![(9, u)]] {
            let p = must(&Engine { force: Some((1, out)), ks, x: [0.0, 10.0, 20.0, -30.0, 1.0, -1.0], gear: 5, base: 4, ..b.clone() });
            assert!(p.timer);
        }
    }
    // v = T (T = K1, bit 25) with dt negative: no approach.
    for d in [None, Some((0.5, 0.25))] {
        let p = must(&Engine { bit25: true, ks: vec![(1, 3.0)], x: [0.0, 0.0, 0.0, 0.0, 3.0, 0.0], d, dt: -0.01, ..b.clone() });
        assert!(!p.rise && !p.fall);
    }
    // Falling onto +0 against T = -0, rising onto -0 (a double below the
    // smallest float) against T = +0: the result stays.
    let p = must(&Engine { bit25: true, ks: vec![(1, -0.0)], x: [0.0, 0.0, 0.0, 0.0, 1.0, 0.0], d: Some((1.0, 1.0)), dt: 1.0, ..b.clone() });
    assert!(p.fall && !p.over);
    // dt is the double just below 2^-100 (spacing 2^-153 there): the sum
    // -2^-153 narrows to -0.
    let tiny = 2f32.powi(-100);
    let dt = f64::from(tiny) - 2f64.powi(-153);
    assert!(dt < f64::from(tiny));
    let e = Engine { bit25: true, ks: vec![(1, 0.0)], x: [0.0, 0.0, 0.0, 0.0, -tiny, 0.0], d: Some((1.0, 1.0)), dt, ..b.clone() };
    let p = must(&e);
    assert!(p.rise && !p.over);
    let _count = hw::install_count(vec![e.count0]);
    let (w, _) = engine_model(&engine_state(&e)).unwrap();
    assert_eq!(word(&w, PO + 0x22C), 0x8000_0000);
}

/// The gear's tests at every boundary: `G - 1` against 2, `d` and `-d`
/// against 3, both directions, and the integer limits.
#[test]
fn func_8006DB1C_gears() {
    let b = base_engine();
    let mut moved = 0;
    let lim = [i32::MIN, i32::MIN + 1, i32::MAX, i32::MAX - 1, -1, 0];
    let mut pairs: Vec<(i32, i32)> = (-1..8).flat_map(|g| (-1..8).map(move |s| (g, s))).collect();
    pairs.extend(lim.iter().flat_map(|&g| lim.iter().map(move |&s| (g, s))));
    pairs.extend(lim.iter().map(|&g| (g, 3)));
    pairs.extend(lim.iter().map(|&s| (4, s)));
    for (g, s) in pairs {
        for out in [0u32, 0x7FFF_FFFF] {
            let p = must(&Engine { force: Some((1, out)), x: [0.0, 10.0, 20.0, -30.0, 1.0, -1.0], gear: g as u32, base: s as u32, ..b.clone() });
            assert!(p.down || p.up);
            moved += usize::from(p.moved);
        }
    }
    assert!(moved > 20, "{moved}");
}

/// Inputs where `f32(f64(v) + s fl(k dt))` and the fused `f32(fma(s k, dt,
/// v))` differ, searched (exact in f64) with `v` near `-s k dt`
/// (cancellation), `dt` in `[lo, hi)`.
fn separators(k: f64, sign: f64, lo: f64, hi: f64, n: usize, seed: u64) -> Vec<(f32, f64)> {
    let mut rng = difftest::Rng::new(seed);
    let mut out = vec![];
    for _ in 0..1_000_000 {
        if out.len() >= n {
            break;
        }
        let dt = lo + (hi - lo) * ((rng.next_u64() >> 11) as f64 / 2f64.powi(53));
        let p = k * dt;
        let v0 = (-sign * p) as f32;
        for j in -8i32..=8 {
            let v = f32::from_bits((v0.to_bits() as i32).wrapping_add(j) as u32);
            if !v.is_finite() {
                continue;
            }
            let un = (f64::from(v) + sign * p) as f32;
            let fu = (sign * k).mul_add(dt, f64::from(v)) as f32;
            if un.to_bits() != fu.to_bits() {
                out.push((v, dt));
                break;
            }
        }
    }
    out
}

/// The three double multiply-adds narrowed to f32, by separators: `x -
/// 100 dt` (bit 25, `K0` written 0), `v + D0 dt` under `T = K1` written
/// large, `v - D1 dt` over `T` written very negative; `D0`, `D1` as in the
/// ROM and written.
#[test]
fn func_8006DB1C_separators() {
    let b = base_engine();
    let mut ran = 0;
    for (i, &(x, dt)) in separators(100.0, -1.0, 0.01, 50.0, 8, 1).iter().enumerate() {
        let p = must(&Engine { seed: i as u64, bit25: true, ks: vec![(0, 0.0), (1, 0.0)], x: [x, 0.0, 0.0, 0.0, 0.0, 0.0], dt, ..b.clone() });
        assert!(!p.clamp108);
        ran += 1;
    }
    for d in [(rom_d(D0), rom_d(D1)), (0.3, 0.7), (1.75, 3.1)] {
        for (i, &(v, dt)) in separators(d.0, 1.0, 0.01, 50.0, 6, 2).iter().enumerate() {
            let p = must(&Engine { seed: i as u64, bit25: true, ks: vec![(1, 1.0e30)], x: [0.0, 0.0, 0.0, 0.0, v, 0.0], d: Some(d), dt, ..b.clone() });
            assert!(p.rise && !p.over);
            ran += 1;
        }
        for (i, &(v, dt)) in separators(d.1, -1.0, 0.01, 50.0, 6, 3).iter().enumerate() {
            let p = must(&Engine { seed: i as u64, bit25: true, ks: vec![(1, -1.0e30)], x: [0.0, 0.0, 0.0, 0.0, v, 0.0], d: Some(d), dt, ..b.clone() });
            assert!(p.fall && !p.over);
            ran += 1;
        }
    }
    assert_eq!(ran, 8 + 3 * 12);
}

// ---- func_80075648: a flash node at a pod part ----

fn saves(w: &mut State, s: &State, frame: u32, regs: &[(u32, usize)]) {
    for &(off, r) in regs {
        wr(w, SP_AT - frame + off, s.ctx.gpr[r] as u32);
    }
}

fn save_fpr(w: &mut State, s: &State, a: u32, r: usize) {
    let v = s.ctx.fpr[r].u64;
    wr(w, a, (v >> 32) as u32);
    wr(w, a + 4, v as u32);
}

/// FPR `r` with its low word set to `v` and its high word as in `s` (the
/// port sets single-precision values with `mtc1`/`lwc1`/`set_fl`).
fn low(s: &State, r: usize, v: u32) -> u64 {
    (s.ctx.fpr[r].u64 & !0xFFFF_FFFF) | u64::from(v)
}

fn set_fprs(w: &mut State, f: &[(usize, u64)]) {
    for &(r, v) in f {
        w.ctx.fpr[r].u64 = v;
    }
}

const FLASH_M: u32 = 0x8011_C7A0;
const FLASH_L: u32 = 0x8011_C7A4;
const FLASH_R: u32 = 0x8011_C7A8;
const FK: u32 = 0x800A_D9B8;
const LIST: u32 = 0x8032_4000;
const OBJS: u32 = 0x8032_6000;
const KEYS: u32 = 0x8032_5000;
const PSRC: u32 = 0x8031_0000;
const REC344: u32 = 0x8031_1000;
const TREE_A: u32 = 0x8034_0000;
const TREE_B: u32 = 0x8036_0000;
const N_AT: u32 = 0x8011_C8D8;
const C_AT: u32 = 0x8011_C8DC;
const MLIST: u32 = 0x8011_C8B0;
const TEST: u32 = 0x5465_7374;
const POOL_LIST: u32 = 0x8038_0000;
const POOL_DESCS: u32 = 0x8038_0100;
const POOL_ELEMS: u32 = 0x8038_1000;
/// func_8005F31C, a verified callback: `[elem + 0x14] += 1`, `[elem + 0x18]
/// = arg` (see indirect.rs).
const MARK: u32 = 0x8005_F31C;

/// Animation objects for `L` (at least two sorted keys each).
#[derive(Clone, Debug)]
struct Objs {
    n: usize,
    keys: Vec<f32>,
    flags: Vec<u32>,
    /// `[o + 0x108]`, `[o + 0x114]` (end and time) of each object.
    ends: Vec<(f32, f32)>,
}

fn objs() -> BoxedStrategy<Objs> {
    (
        0usize..4,
        prop::collection::vec(prop_oneof![-30.0f32..60.0, Just(0.0f32), Just(-0.0f32)], 2..6),
        prop::collection::vec(any::<u32>(), 3),
        prop::collection::vec((fin(), fin()), 3),
    )
        .prop_map(|(n, mut keys, flags, ends)| {
            keys.sort_by(|p, q| p.partial_cmp(q).unwrap());
            Objs { n, keys, flags, ends }
        })
        .boxed()
}

fn write_objs(s: &mut State, st: &Objs) {
    for i in 0..st.n {
        let o = OBJS + 0x200 * i as u32;
        wr(s, LIST + 4 * i as u32, o);
        wr(s, o + 0x100, st.flags[i]);
        wr(s, o + 0x104, st.keys.len() as u32);
        wf(s, o + 0x108, st.ends[i].0);
        wf(s, o + 0x114, st.ends[i].1);
        wr(s, o + 0x11C, KEYS);
    }
    wr(s, LIST + 4 * st.n as u32, 0);
    for (j, k) in st.keys.iter().enumerate() {
        wf(s, KEYS + 4 * j as u32, *k);
    }
}

/// A tree: node `i` at `base + 0x100 i` with its child list at `+0x80`;
/// `kind` 0 is a material node (type 0x3064: its children are records
/// whose first word is a material or 0), 1 a group (bit 14: children are
/// nodes), 2 neither. Records at `base + 0x8000`, materials (with their
/// id at `+8`) at `base + 0xC000` (as in depth2_80073470.rs).
fn tree(s: &mut State, base: u32, nodes: &[(u8, u32, Vec<(u8, u32)>)]) {
    let leaf = base + 0x100 * 8;
    wr(s, leaf, 1);
    wr(s, leaf + 0x14, 0);
    let len = nodes.len() as u32;
    let mats = base + 0x8000;
    for j in 0..12u32 {
        wr(s, mats + 0x4000 + 0x40 * j + 8, 0x100 + j % 6);
    }
    for (i, (kind, extra, kids)) in nodes.iter().enumerate() {
        let i = i as u32;
        let n = base + 0x100 * i;
        let ty = match kind {
            0 => 0x3064,
            1 => extra | 0x4000,
            _ => (extra & !0x4000) | 1,
        };
        wr(s, n, ty);
        wr(s, n + 0x14, kids.len() as u32);
        wr(s, n + 0x18, n + 0x80);
        for (j, &(ck, cv)) in kids.iter().enumerate() {
            let j = j as u32;
            let c = if *kind == 0 {
                let r = mats + 0x400 * i + 0x10 * j;
                let mat = if ck == 0 { 0 } else { mats + 0x4000 + 0x40 * (cv % 12) };
                wr(s, r, mat);
                if mat != 0 {
                    wr(s, mat + 8, if ck == 1 { 0 } else { 0x100 + cv % 6 });
                }
                r
            } else if i + 1 < len {
                base + 0x100 * (i + 1 + cv % (len - i - 1))
            } else {
                leaf
            };
            wr(s, n + 0x80 + 4 * j, c);
        }
    }
}

type Tree = Vec<(u8, u32, Vec<(u8, u32)>)>;

fn tree_strategy() -> BoxedStrategy<Tree> {
    prop::collection::vec((0u8..3, any::<u32>(), prop::collection::vec((0u8..3, 0u32..64), 0..4)), 1..5).boxed()
}

/// The pool registry: one pool with id `id` (TEST or another) of four
/// elements, its callback MARK or none, elements flagged (bit 8 of `+6`)
/// by `flagged`.
fn registry(s: &mut State, seed: u64, id: u32, callback: u32, flagged: [bool; 4]) {
    s.randomise_memory(seed ^ 2, POOL_LIST, 0x200);
    s.randomise_memory(seed ^ 3, POOL_ELEMS, 0x400);
    let mut m = s.rdram.mem();
    m.write_u32(0x800A_2170, POOL_LIST);
    m.write_u32(POOL_LIST, POOL_DESCS);
    m.write_u32(POOL_LIST + 4, 0);
    m.write_u32(POOL_DESCS, id);
    m.write_u32(POOL_DESCS + 8, 4);
    m.write_u32(POOL_DESCS + 0xC, 0x100);
    m.write_u32(POOL_DESCS + 0x10, POOL_ELEMS);
    m.write_u32(POOL_DESCS + 0x24, callback);
    for i in 0..4u32 {
        let e = POOL_ELEMS + 0x100 * i;
        m.write_u32(e, id);
        let h = m.read_u16(e + 6);
        m.write_u16(e + 6, if flagged[i as usize] { h | 0x100 } else { h & !0x100 });
    }
}

#[derive(Clone, Debug)]
struct Flash {
    seed: u64,
    m_zero: bool,
    l_zero: bool,
    objs: Objs,
    i: u32,
    s: f32,
    ks: Option<(f32, f32)>,
    /// `[o + 0x344]` a record (whose `+4` is tree B or 0) or 0; `[o +
    /// 0x348]` tree B or 0.
    rec: Option<bool>,
    b348: bool,
    ta: Tree,
    tb: Tree,
    counts: (u32, u32, u32),
    pool: (bool, bool, [bool; 4]),
    seeded: bool,
    state0: u32,
    force: Option<(u32, u32)>,
    count0: u32,
}

fn index() -> BoxedStrategy<u32> {
    prop_oneof![6 => 0u32..12, 2 => (-3i32..0).prop_map(|x| x as u32), 1 => Just(i32::MIN as u32), 1 => Just(0x0400_0002u32)].boxed()
}

fn flash_strategy() -> BoxedStrategy<Flash> {
    (
        (any::<u64>(), prop::bool::weighted(0.05), prop::bool::weighted(0.05), objs(), index(), prop_oneof![3 => fin(), 1 => wide(), 1 => Just(0.0f32)]),
        (prop::option::weighted(0.4, (fin(), fin())), prop::option::of(any::<bool>()), any::<bool>(), tree_strategy(), tree_strategy()),
        ((any::<u32>(), any::<u32>(), prop_oneof![0u32..12, (-12i32..0).prop_map(|x| x as u32)]), (any::<bool>(), prop::bool::weighted(0.8), prop::array::uniform4(any::<bool>()))),
        (prop::bool::weighted(0.8), any::<u32>(), prop::option::weighted(0.3, (0u32..16, edge())), any::<u32>()),
    )
        .prop_map(|((seed, m_zero, l_zero, objs, i, s), (ks, rec, b348, ta, tb), (counts, pool), (seeded, state0, force, count0))| Flash {
            seed,
            m_zero,
            l_zero,
            objs,
            i,
            s,
            ks,
            rec,
            b348,
            ta,
            tb,
            counts,
            pool,
            seeded,
            state0,
            force,
            count0,
        })
        .boxed()
}

fn flash_state(c: &Flash) -> State {
    let mut s = state(c.seed);
    s.randomise_memory(c.seed ^ 0x7564, PO, 0x1000);
    s.randomise_memory(c.seed ^ 0x8031, PSRC, 0x20);
    s.randomise_memory(c.seed ^ 0xC7A8, FLASH_R, 0x40);
    s.randomise_memory(c.seed ^ 0x5648, MLIST, 0x28);
    write_objs(&mut s, &c.objs);
    tree(&mut s, TREE_A, &c.ta);
    tree(&mut s, TREE_B, &c.tb);
    wr(&mut s, FLASH_M, if c.m_zero { 0 } else { TREE_A });
    wr(&mut s, FLASH_L, if c.l_zero { 0 } else { LIST });
    wr(&mut s, N_AT, c.counts.0);
    wr(&mut s, C_AT, c.counts.1);
    wr(&mut s, 0x800A_66C4, c.counts.2);
    let (test, mark, flagged) = c.pool;
    registry(&mut s, c.seed, if test { TEST } else { 0x5465_7375 }, if mark { MARK } else { 0 }, flagged);
    match c.rec {
        None => wr(&mut s, PO + 0x344, 0),
        Some(b) => {
            wr(&mut s, PO + 0x344, REC344);
            wr(&mut s, REC344 + 4, if b { TREE_B } else { 0 });
        }
    }
    wr(&mut s, PO + 0x348, if c.b348 { TREE_B } else { 0 });
    if let Some((k0, k1)) = c.ks {
        wf(&mut s, FK, k0);
        wf(&mut s, FK + 4, k1);
    }
    seed_rng(&mut s, c.seeded, c.state0, c.force);
    s.ctx.gpr[A0] = sext(PO);
    s.ctx.gpr[A1] = sext(c.i);
    s.ctx.gpr[A2] = sext(PSRC);
    s.ctx.gpr[A3] = sext(c.s.to_bits());
    s
}

#[derive(Default, Debug, Clone)]
struct Lit {
    ran: bool,
    odd: usize,
    negative: bool,
    rec: bool,
}

fn flash_model(s: &State) -> Option<(State, Lit)> {
    let mut w = s.clone();
    let mut lit = Lit::default();
    let fr = SP_AT - 0xA0;
    saves(&mut w, s, 0xA0, &[(0x38, S0), (0x3C, RA)]);
    save_fpr(&mut w, s, fr + 0x30, 24);
    save_fpr(&mut w, s, fr + 0x28, 22);
    save_fpr(&mut w, s, fr + 0x20, 20);
    saves(&mut w, s, 0xA0, &[(0xA0, A0), (0xA8, A2), (0xAC, A3)]);
    if word(&w, FLASH_M) == 0 {
        return Some((w, lit));
    }
    let l = word(&w, FLASH_L);
    if l == 0 {
        return Some((w, lit));
    }
    let i = s.ctx.gpr[A1];
    if call_c(&mut w, 0xA0, &[(S0, i), (A0, sext(l))], imports::func_800736AC) == 0 {
        return Some((w, lit));
    }
    lit.ran = true;
    wr(&mut w, fr + 0x48, 0x4269_7473);
    call_c(&mut w, 0xA0, &[(S0, i), (A0, sext(TEST)), (A1, sext(fr + 0x48))], imports::func_8003FA24);
    let o = word(&w, fr + 0xA0);
    wr(&mut w, o + 0x324, i as u32);
    call_c(&mut w, 0xA0, &[(S0, i), (A0, sext(fr + 0x60))], imports::func_80017874);
    let (k0, k1) = (rf(&w, FK), rf(&w, FK + 4));
    let f24 = (24, low(s, 24, 0x4F00_0000));
    let f22 = (22, low(s, 22, k0.to_bits()));
    let mut f20 = (20, low(s, 20, k1.to_bits()));
    for j in 0..3u32 {
        let c = fr + 0x60 + 4 * j;
        let held = [(S0, sext(c))];
        for row in [c, c + 0x10] {
            set_fprs(&mut w, &[f20, f22, f24]);
            let n = call_c(&mut w, 0xA0, &held, imports::func_80082BE0);
            let x = add(mul(unit(n), k1)?, k0)?;
            wf(&mut w, row, x);
            set_fprs(&mut w, &[f20, f22, f24]);
            if call_c(&mut w, 0xA0, &held, imports::func_80082BE0) & 1 != 0 {
                lit.odd += 1;
                let x = ck(rf(&w, row))?;
                wf(&mut w, row, -x);
            }
        }
    }
    let held = [(S0, sext(fr + 0x70))];
    let (r0, r1, r2) = (sext(fr + 0x60), sext(fr + 0x70), sext(fr + 0x80));
    for (a0, a1, a2) in [(r2, r0, r1), (r1, r2, r0)] {
        set_fprs(&mut w, &[f20, f22, f24]);
        call_c(&mut w, 0xA0, &[held[0], (A0, a0), (A1, a1), (A2, a2)], imports::func_80015538);
    }
    for r in [r0, r1, r2] {
        set_fprs(&mut w, &[f20, f22, f24]);
        call_c(&mut w, 0xA0, &[held[0], (A0, r)], imports::func_800154D0);
    }
    let mut h = 0.0;
    for (k, r) in [r0, r1, r2].into_iter().enumerate() {
        set_fprs(&mut w, &[f20, f22, f24]);
        let n = call_c(&mut w, 0xA0, &held, imports::func_80082BE0);
        let sv = rf(&w, fr + 0xAC);
        if k == 0 {
            h = sub(mul(1.5, sv)?, sv)?;
            f20 = (20, low(s, 20, h.to_bits()));
        }
        let sc = add(mul(unit(n), h)?, sv)?;
        set_fprs(&mut w, &[f20, f22, f24]);
        call_c(&mut w, 0xA0, &[held[0], (A0, r), (A1, sext(sc.to_bits())), (A2, r)], imports::func_800155C0);
    }
    set_fprs(&mut w, &[f20, f22, f24]);
    let l = word(&w, FLASH_L);
    call_c(&mut w, 0xA0, &[held[0], (A0, sext(l))], imports::func_80073640);
    set_fprs(&mut w, &[f20, f22, f24]);
    let l = word(&w, FLASH_L);
    call_c(&mut w, 0xA0, &[held[0], (A0, sext(l)), (A1, sext(0x4040_0000))], imports::func_800735BC);
    let o = word(&w, fr + 0xA0);
    let x = word(&w, o + 0x324);
    let src = if (x as i32) < 0 {
        lit.negative = true;
        word(&w, fr + 0xA8)
    } else {
        o.wrapping_add(x << 6).wrapping_add(0x380)
    };
    set_fprs(&mut w, &[f20, f22, f24]);
    call_c(&mut w, 0xA0, &[held[0], (A0, sext(fr + 0x90)), (A1, sext(src))], imports::func_80015288);
    let o = word(&w, fr + 0xA0);
    let v = word(&w, o + 0x344);
    let mm = word(&w, FLASH_M);
    let b = if v == 0 {
        word(&w, o + 0x348)
    } else {
        lit.rec = true;
        word(&w, v + 4)
    };
    set_fprs(&mut w, &[f20, f22, f24]);
    call_c(&mut w, 0xA0, &[held[0], (A0, sext(mm)), (A1, sext(b))], imports::func_800755FC);
    set_fprs(&mut w, &[f20, f22, f24]);
    call_c(&mut w, 0xA0, &[held[0], (A0, sext(FLASH_R)), (A1, r0)], imports::func_800156DC);
    set_fprs(&mut w, &[f20, f22, f24]);
    let mm = word(&w, FLASH_M);
    call_c(&mut w, 0xA0, &[held[0], (A0, sext(mm)), (A1, r0)], imports::func_80017BA8);
    let mm = word(&w, FLASH_M);
    if mm != 0 {
        wr(&mut w, fr + 0x10, 2);
        set_fprs(&mut w, &[f20, f22, f24]);
        call_c(&mut w, 0xA0, &[held[0], (A0, sext(mm)), (A1, 2), (A2, 3), (A3, 0x10)], imports::func_800181BC);
    }
    Some((w, lit))
}

fn flash_case(c: &Flash) -> Result<Option<Lit>, TestCaseError> {
    let _count = hw::install_count(vec![c.count0]);
    let s = flash_state(c);
    let Some((want, lit)) = flash_model(&s) else { return Ok(None) };
    let after = run("func_80075648", misc::func_80075648, &s)?;
    same_memory(&after, &want)?;
    Ok(Some(lit))
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    /// `M` and `L` zero or not, zero to three animation objects (stopped,
    /// running, at their end), part indices (negative, past 2^26), `s`
    /// over a wide range and 0, `K0`/`K1` perturbed, `[o + 0x344]` a
    /// record or 0, trees for the materials, a "Test" pool or another id
    /// with or without the callback, the material counts anything, the
    /// generator seeded or not with outputs forced at its edges.
    #[test]
    fn func_80075648(c in flash_strategy()) {
        let lit = flash_case(&c)?;
        prop_assume!(lit.is_some());
    }
}

/// The strategy reaches every path, by the model alone.
#[test]
fn coverage_80075648() {
    use proptest::strategy::ValueTree;
    use proptest::test_runner::TestRunner;
    let mut runner = TestRunner::deterministic();
    let (mut ended, mut ran, mut odd, mut neg, mut rec) = (0, 0, 0, 0, 0);
    for _ in 0..300 {
        let c = flash_strategy().new_tree(&mut runner).unwrap().current();
        let _count = hw::install_count(vec![c.count0]);
        let Some((_, lit)) = flash_model(&flash_state(&c)) else { continue };
        ended += 1;
        ran += usize::from(lit.ran);
        odd += lit.odd;
        neg += usize::from(lit.negative);
        rec += usize::from(lit.rec);
    }
    println!("{ended} of 300: ran {ran}, odd {odd}, negative {neg}, record {rec}");
    assert!(ended > 280 && ran > 100 && odd > 200 && neg > 20 && rec > 40);
}

// ---- func_80076B34: a pod's engine smoke and flame ----

/// `o`: element 0 of the "Test" pool's memory (the pool starts there or
/// one element later); the other pods every 0x2000 bytes.
const BO: u32 = 0x8040_0000;
const BSTRIDE: u32 = 0x2000;
const BREC: u32 = 0x8031_2000;
const SMOK: u32 = 0x536D_6F6B;
const SMOK_ELEMS: u32 = 0x8039_0000;
const SLOTS: u32 = 0x8039_4000;
const FLAME: u32 = 0x8039_8000;
const BPOOLS: u32 = 0x8038_8000;
const BDESCS: u32 = 0x8038_8100;

/// A pod found by the search: its position's offset from `P`, its
/// direction `+0x30`, `[v + 0x60]`, `[v + 0x64]`.
#[derive(Clone, Debug)]
struct Pod {
    off: [f32; 3],
    fwd: [f32; 3],
    f60: u32,
    f64_: u32,
}

#[derive(Clone, Debug)]
struct Burn {
    seed: u64,
    has344: bool,
    /// Bit 3 of the six words at `o + 0x2A0`.
    damage: [bool; 6],
    /// Side slots: none, or an element (`[S + 0x68]` random).
    slots: [bool; 2],
    kind_e: bool,
    o60: u32,
    o64: u32,
    /// The flame: none, or its kind word and `[E + 0x68]`.
    flame: Option<(u32, f32)>,
    /// `o`'s floats at `+0x20..+0x5C` and `+0x380..+0x41C`.
    floats: Vec<f32>,
    /// `o`'s direction at `+0x30` (overrides `floats`) when given.
    ofwd: Option<[f32; 3]>,
    /// The "Smok" pool: callback, elements available.
    smok: (bool, [bool; 3]),
    /// The "Test" pool: enabled, `o` in it, the other pods.
    test: (bool, bool),
    pods: Vec<Pod>,
    seeded: bool,
    state0: u32,
    force: Option<(u32, u32)>,
    count0: u32,
}

fn sparse(bits: &'static [u32]) -> BoxedStrategy<u32> {
    let b: Vec<u32> = bits.to_vec();
    prop_oneof![5 => Just(0u32), 3 => prop::sample::select(b), 1 => any::<u32>()].boxed()
}

fn pod() -> BoxedStrategy<Pod> {
    let off = prop_oneof![3 => -4.0f32..4.0, 1 => -12.0f32..12.0];
    (
        prop::array::uniform3(off),
        prop::array::uniform3(fin()),
        sparse(&[1 << 11, 1 << 12, 1 << 13, 1 << 14, 1 << 10, 1 << 15]),
        sparse(&[1 << 25, 1 << 24, 1 << 26]),
    )
        .prop_map(|(off, fwd, f60, f64_)| Pod { off, fwd, f60, f64_ })
        .boxed()
}

fn burn_strategy() -> BoxedStrategy<Burn> {
    (
        (any::<u64>(), prop::bool::weighted(0.7), prop::array::uniform6(prop::bool::weighted(0.3)), prop::array::uniform2(any::<bool>()), prop::bool::weighted(0.4)),
        (
            sparse(&[1 << 11, 1 << 12, 1 << 13, 1 << 14, 1 << 19, 1 << 10, 1 << 15, 1 << 18, 1 << 20]),
            sparse(&[1 << 14, 1 << 13, 1 << 15]),
            prop::option::weighted(0.8, (prop_oneof![4 => Just(8u32), 1 => Just(9u32), 1 => Just(0x108u32)], prop_oneof![1 => Just(3.0f32), 1 => Just(f32::from_bits(0x4040_0001)), 4 => 3.0f32..100.0, 2 => fin()])),
        ),
        (prop::collection::vec(fin(), 55), prop::option::weighted(0.2, prop::array::uniform3(prop_oneof![Just(0.0f32), Just(-0.0f32), Just(1.0f32), Just(-1.0f32)]))),
        ((any::<bool>(), prop::array::uniform3(any::<bool>())), (prop::bool::weighted(0.9), any::<bool>()), prop::collection::vec(pod(), 0..5)),
        (prop::bool::weighted(0.8), any::<u32>(), prop::option::weighted(0.3, (0u32..3, prop_oneof![edge(), Just(0x2AAA_AAABu32), Just(0x5555_5555u32), Just(0x7FFF_FFBFu32)])), any::<u32>()),
    )
        .prop_map(|((seed, has344, damage, slots, kind_e), (o60, o64, flame), (floats, ofwd), (smok, test, pods), (seeded, state0, force, count0))| Burn {
            seed,
            has344,
            damage,
            slots,
            kind_e,
            o60,
            o64,
            flame,
            floats,
            ofwd,
            smok,
            test,
            pods,
            seeded,
            state0,
            force,
            count0,
        })
        .boxed()
}

fn pod_at(k: usize) -> u32 {
    BO + BSTRIDE * k as u32
}

/// Everything but the pods' positions.
fn burn_base(c: &Burn) -> State {
    let mut s = state(c.seed);
    for k in 0..=c.pods.len() {
        s.randomise_memory(c.seed ^ k as u64 ^ 0x6B34, pod_at(k), 0x480);
    }
    s.randomise_memory(c.seed ^ 0x1E70, BREC, 0x80);
    s.randomise_memory(c.seed ^ 0x5310, SMOK_ELEMS, 0x300);
    s.randomise_memory(c.seed ^ 0x5340, SLOTS, 0x200);
    s.randomise_memory(c.seed ^ 0x5380, FLAME, 0x100);
    let o = BO;
    let x344 = if c.has344 { word(&s, o + 0x344) | 1 } else { 0 };
    wr(&mut s, o + 0x344, x344);
    for (i, &d) in c.damage.iter().enumerate() {
        let a = o + 0x2A0 + 4 * i as u32;
        let x = word(&s, a);
        wr(&mut s, a, if d { x | 8 } else { x & !8 });
    }
    for (k, &on) in c.slots.iter().enumerate() {
        wr(&mut s, o + 0x314 + 4 * k as u32, if on { SLOTS + 0x100 * k as u32 } else { 0 });
    }
    wr(&mut s, o + 0x1E70, BREC);
    wr(&mut s, BREC + 0x18, BREC + 0x40);
    let kw = word(&s, BREC + 0x40);
    wr(&mut s, BREC + 0x40, if c.kind_e { 0xE } else if kw == 0xE { 0xF } else { kw });
    wr(&mut s, o + 0x60, c.o60);
    wr(&mut s, o + 0x64, c.o64);
    match c.flame {
        None => wr(&mut s, o + 0x31C, 0),
        Some((kind, x)) => {
            wr(&mut s, o + 0x31C, FLAME);
            wr(&mut s, FLAME + 0x60, kind);
            wf(&mut s, FLAME + 0x68, x);
        }
    }
    let offs = (0x20u32..0x5C).step_by(4).chain((0x380u32..0x41C).step_by(4));
    for (a, &x) in offs.zip(&c.floats) {
        wf(&mut s, o + a, x);
    }
    if let Some(v) = c.ofwd {
        for (j, x) in v.iter().enumerate() {
            wf(&mut s, o + 0x30 + 4 * j as u32, *x);
        }
    }
    // The registry: "Smok" then "Test".
    s.randomise_memory(c.seed ^ 0x8800, BPOOLS, 0x200);
    wr(&mut s, 0x800A_2170, BPOOLS);
    wr(&mut s, BPOOLS, BDESCS);
    wr(&mut s, BPOOLS + 4, BDESCS + 0x40);
    wr(&mut s, BPOOLS + 8, 0);
    let (cb, avail) = c.smok;
    wr(&mut s, BDESCS, SMOK);
    wr(&mut s, BDESCS + 8, 3);
    wr(&mut s, BDESCS + 0xC, 0x100);
    wr(&mut s, BDESCS + 0x10, SMOK_ELEMS);
    wr(&mut s, BDESCS + 0x24, if cb { MARK } else { 0 });
    for (k, &a) in avail.iter().enumerate() {
        let e = SMOK_ELEMS + 0x100 * k as u32;
        wr(&mut s, e, SMOK);
        let h = half(&s, e + 6) as u16;
        wh(&mut s, e + 6, if a { h | 0x100 } else { h & !0x100 });
    }
    let (on, with_o) = c.test;
    let d = BDESCS + 0x40;
    wr(&mut s, d, TEST);
    let f4 = word(&s, d + 4);
    wr(&mut s, d + 4, if on { f4 | 1 } else { f4 & !1 });
    wr(&mut s, d + 8, c.pods.len() as u32 + u32::from(with_o));
    wr(&mut s, d + 0xC, BSTRIDE);
    wr(&mut s, d + 0x10, if with_o { BO } else { BO + BSTRIDE });
    for (k, p) in c.pods.iter().enumerate() {
        let v = pod_at(k + 1);
        wr(&mut s, v, TEST);
        let h = half(&s, v + 6) as u16;
        wh(&mut s, v + 6, h & !0x100);
        for j in 0..3u32 {
            wf(&mut s, v + 0x30 + 4 * j, p.fwd[j as usize]);
        }
        wr(&mut s, v + 0x60, p.f60);
        wr(&mut s, v + 0x64, p.f64_);
        // Placeholder position (finite) until P is known.
        for j in 0..3u32 {
            wf(&mut s, v + 0x50 + 4 * j, 0.0);
        }
    }
    let h = half(&s, BO + 6) as u16;
    wh(&mut s, BO + 6, h & !0x100);
    seed_rng(&mut s, c.seeded, c.state0, c.force);
    s.ctx.gpr[A0] = sext(o);
    s
}

/// The full state: the pods placed around `P` (computed by the model on
/// the base state; it doesn't depend on them).
fn burn_state(c: &Burn) -> State {
    let mut s = burn_base(c);
    let _count = hw::install_count(vec![c.count0]);
    if let Some((w, b)) = burn_model(&s) {
        if b.search {
            let p = SP_AT - 0x160 + 0x74;
            for (k, pd) in c.pods.iter().enumerate() {
                for j in 0..3u32 {
                    wf(&mut s, pod_at(k + 1) + 0x50 + 4 * j, rf(&w, p + 4 * j) + pd.off[j as usize]);
                }
            }
        }
    }
    s
}

#[derive(Default, Debug, Clone)]
struct Burned {
    sides: usize,
    started: usize,
    cleared: bool,
    search: bool,
    found: usize,
    marked: usize,
    back: usize,
    j3: usize,
}

/// The registers the port holds at its calls (`s0`..`s7`, `f20`).
struct Held {
    s: [u64; 8],
    f20: u64,
}

impl Held {
    fn call(&self, w: &mut State, args: &[(usize, u64)], f: RecompFn) -> u64 {
        for (k, &v) in self.s.iter().enumerate() {
            w.ctx.gpr[S0 + k] = v;
        }
        w.ctx.fpr[20].u64 = self.f20;
        call_c(w, 0x160, args, f)
    }
}

fn bits(x: f32) -> u64 {
    sext(x.to_bits())
}

fn burn_model(s: &State) -> Option<(State, Burned)> {
    let mut w = s.clone();
    let mut b = Burned::default();
    let fr = SP_AT - 0x160;
    saves(&mut w, s, 0x160, &[(0x4C, RA), (0x48, S7), (0x44, S6), (0x40, S5), (0x3C, S4), (0x38, S3), (0x34, S2), (0x30, S1), (0x2C, S0)]);
    save_fpr(&mut w, s, fr + 0x20, 20);
    wr(&mut w, fr + 0x13C, 0);
    wr(&mut w, fr + 0x138, 0);
    let o = s.ctx.gpr[A0] as u32;
    let g = &s.ctx.gpr;
    let mut h = Held { s: [g[S0], sext(o), 0, g[S3], g[S4], g[S5], sext(o), g[S7]], f20: s.ctx.fpr[20].u64 };
    let (v, wv) = (fr + 0x14C, fr + 0x140);
    if word(&w, o + 0x344) != 0 {
        for i in 0..6u32 {
            if word(&w, o + 0x2A0 + 4 * i) & 8 != 0 {
                wr(&mut w, fr + 0x138 + 4 * (i / 3), 1);
            }
        }
        h.f20 = low(s, 20, 0xC000_0000);
        (h.s[5], h.s[7]) = (sext(v), sext(wv));
        for k in 0..2u32 {
            let slot = o + 0x314 + 4 * k;
            let fl = fr + 0x138 + 4 * k;
            let base = o.wrapping_sub(64 * k);
            (h.s[1], h.s[2], h.s[4], h.s[0]) = (sext(o + 4 * k), u64::from(k), sext(fl), sext(base));
            if word(&w, fl) == 0 && word(&w, slot) == 0 {
                continue;
            }
            b.sides += 1;
            let x = word(&w, base + 0x400);
            (h.s[0], h.s[3]) = (sext(base + 0x80), sext(base + 0x3E0));
            wr(&mut w, v, x);
            let x = word(&w, base + 0x404);
            wr(&mut w, v + 4, x);
            let x = word(&w, base + 0x408);
            wr(&mut w, v + 8, x);
            h.call(&mut w, &[(A0, sext(v)), (A1, sext(v)), (A2, bits(-2.0)), (A3, sext(base + 0x3E0))], imports::func_800155EC);
            let r = word(&w, o + 0x1E70);
            if word(&w, word(&w, r + 0x18)) == 0xE {
                let c = if k != 0 { 2.0 } else { -2.0 };
                h.call(&mut w, &[(A0, sext(v)), (A1, sext(v)), (A2, bits(c)), (A3, sext(base + 0x3D0))], imports::func_800155EC);
            }
            h.call(&mut w, &[(A0, sext(wv)), (A1, bits(-20.0)), (A2, sext(base + 0x3E0))], imports::func_800155C0);
            if word(&w, fl) != 0 {
                let e = word(&w, slot);
                if e != 0 {
                    h.call(&mut w, &[(A0, sext(e)), (A1, bits(5.0)), (A2, bits(1000.0)), (A3, sext(v))], imports::func_80065C98);
                } else {
                    b.started += 1;
                    h.s[0] = sext(slot);
                    wf(&mut w, fr + 0x10, 1.0);
                    let e = h.call(&mut w, &[(A0, 6), (A1, 0), (A2, bits(1000.0)), (A3, sext(v))], imports::func_80065810);
                    wr(&mut w, slot, e as u32);
                    h.call(&mut w, &[(A0, e), (A1, sext(slot))], imports::func_80065CB0);
                }
            }
            let e = word(&w, slot);
            if e != 0 {
                h.call(&mut w, &[(A0, sext(e)), (A1, sext(v))], imports::func_80065C50);
                let e = word(&w, slot);
                h.call(&mut w, &[(A0, sext(e)), (A1, sext(wv))], imports::func_80065C74);
            }
        }
        (h.s[0], h.s[1], h.s[2], h.s[4]) = (0, sext(o + 8), 2, sext(fr + 0x140));
        if word(&w, o + 0x60) & 0x8_7800 != 0 || word(&w, o + 0x64) & 0x4000 != 0 {
            b.cleared = true;
            h.f20 = low(s, 20, 0);
            h.s[2] = 8;
            for k in 0..2u32 {
                (h.s[0], h.s[1]) = (u64::from(4 * k), sext(o + 4 * k));
                let e = word(&w, o + 0x314 + 4 * k);
                if e != 0 {
                    h.call(&mut w, &[(A0, sext(e)), (A1, 0)], imports::func_80065C98);
                }
            }
            (h.s[0], h.s[1]) = (8, sext(o + 8));
        }
    }
    h.s[4] = sext(o + 8);
    h.f20 = low(s, 20, 0);
    (h.s[5], h.s[7]) = (sext(v), sext(wv));
    let e = word(&w, o + 0x31C);
    if e == 0 {
        return Some((w, b));
    }
    h.s[2] = sext(e);
    if !(word(&w, e + 0x60) == 8 && 3.0 < rf(&w, e + 0x68)) {
        return Some((w, b));
    }
    h.s[0] = sext(o + 0x40);
    let (src, q, r, kq) = if word(&w, o + 0x344) == 0 { (o + 0x50, o + 0x30, o + 0x20, 15.0f32) } else { (o + 0x3C0, o + 0x3A0, o + 0x390, 12.0) };
    for j in 0..3 {
        let x = word(&w, src + 4 * j);
        wr(&mut w, v + 4 * j, x);
    }
    h.call(&mut w, &[(A0, sext(v)), (A1, sext(v)), (A2, bits(1.0)), (A3, sext(q))], imports::func_800155EC);
    if word(&w, o + 0x344) == 0 {
        h.s[0] = sext(r);
    } else {
        h.s[1] = sext(r);
    }
    h.call(&mut w, &[(A0, sext(v)), (A1, sext(v)), (A2, bits(kq)), (A3, sext(r))], imports::func_800155EC);
    h.call(&mut w, &[(A0, sext(wv)), (A1, bits(10.0)), (A2, sext(r))], imports::func_800155C0);
    h.call(&mut w, &[(A0, sext(e)), (A1, sext(v))], imports::func_80065C50);
    h.call(&mut w, &[(A0, sext(e)), (A1, sext(wv))], imports::func_80065C74);
    h.s[0] = sext(fr + 0x74);
    h.call(&mut w, &[(A0, sext(fr + 0x74)), (A1, sext(v)), (A2, bits(0.5)), (A3, sext(wv))], imports::func_800155EC);
    b.search = true;
    wr(&mut w, fr + 0x1C, fr + 0x110);
    wr(&mut w, fr + 0x18, fr + 0x88);
    wr(&mut w, fr + 0x14, fr + 0xF0);
    wr(&mut w, fr + 0x10, 2);
    let n = h.call(&mut w, &[(A0, sext(TEST)), (A1, sext(fr + 0x74)), (A2, bits(64.0)), (A3, 0)], imports::func_8003FDCC);
    let found = fr + 0x110;
    h.s[0] = sext(found);
    if (n as i64) > 0 {
        b.found += n as usize;
        (h.s[1], h.s[2]) = (sext(found.wrapping_add((n as u32) << 2)), 0x200_0000);
        for j in 0..n as u32 {
            h.s[0] = sext(found + 4 * j);
            let p = word(&w, found + 4 * j);
            if p == o || word(&w, p + 0x60) & 0x7800 != 0 || word(&w, p + 0x64) & 0x200_0000 != 0 {
                continue;
            }
            let u = unit(h.call(&mut w, &[], imports::func_80082BE0));
            let p = word(&w, found + 4 * j);
            let t = mul(u, 3.0)?;
            let [ox, oy, oz] = [0, 4, 8].map(|d| rf(&w, o + 0x30 + d));
            let [px, py, pz] = [0, 4, 8].map(|d| rf(&w, p + 0x30 + d));
            let d = add(mul(pz, oz)?, add(mul(ox, px)?, mul(oy, py)?)?)?;
            let mut i = t as i32 as u32;
            b.j3 += usize::from(i == 3);
            if d < 0.0 {
                b.back += 1;
                i += 3;
            }
            b.marked += 1;
            let a = p.wrapping_add(4 * i) + 0x2A0;
            let x = word(&w, a);
            wr(&mut w, a, x | 8);
        }
    }
    if word(&w, o + 0x60) & 0x8_7800 != 0 || word(&w, o + 0x64) & 0x4000 != 0 {
        let e = word(&w, o + 0x31C);
        if e != 0 {
            h.call(&mut w, &[(A0, sext(e)), (A1, 0)], imports::func_80065C98);
        }
    }
    Some((w, b))
}

fn burn_case(c: &Burn) -> Result<Option<Burned>, TestCaseError> {
    let s = burn_state(c);
    let _count = hw::install_count(vec![c.count0]);
    let Some((want, b)) = burn_model(&s) else { return Ok(None) };
    let after = run("func_80076B34", misc::func_80076B34, &s)?;
    same_memory(&after, &want)?;
    Ok(Some(b))
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    /// `[o + 0x344]` zero or not, damage bits, side slots empty or not
    /// (new smoke started when a pool element is free), the kind word 0xE
    /// or not, sparse flag bits, the flame's kind and `+0x68` (3.0 and its
    /// neighbour among them), `o`'s triples, zero directions, the "Test"
    /// pool on or off with `o` in it or not, up to three pods around `P`
    /// (near and far, flagged or not), the generator seeded or not with
    /// outputs forced at the conversion's edges.
    #[test]
    fn func_80076B34(c in burn_strategy()) {
        let b = burn_case(&c)?;
        prop_assume!(b.is_some());
    }
}

/// The strategy reaches every path, by the model alone.
#[test]
fn coverage_80076B34() {
    use proptest::strategy::ValueTree;
    use proptest::test_runner::TestRunner;
    let mut runner = TestRunner::deterministic();
    let (mut ended, mut t) = (0, Burned::default());
    let mut cleared = 0;
    for _ in 0..300 {
        let c = burn_strategy().new_tree(&mut runner).unwrap().current();
        let s = burn_state(&c);
        let _count = hw::install_count(vec![c.count0]);
        let Some((_, b)) = burn_model(&s) else { continue };
        ended += 1;
        t.sides += b.sides;
        t.started += b.started;
        cleared += usize::from(b.cleared);
        t.search |= b.search;
        t.found += b.found;
        t.marked += b.marked;
        t.back += b.back;
        t.j3 += b.j3;
    }
    println!("{ended} of 300: {t:?}, cleared {cleared}");
    assert!(ended > 280 && t.sides > 150 && t.started > 20 && cleared > 30 && t.found > 100 && t.marked > 50 && t.back > 20);
}

fn base_burn() -> Burn {
    Burn {
        seed: 11,
        has344: false,
        damage: [false; 6],
        slots: [false; 2],
        kind_e: false,
        o60: 0,
        o64: 0,
        flame: Some((8, 10.0)),
        floats: (0..55).map(|i| (i % 7) as f32 - 3.0).collect(),
        ofwd: None,
        smok: (true, [true; 3]),
        test: (true, false),
        pods: vec![Pod { off: [0.0; 3], fwd: [1.0, 0.0, 0.0], f60: 0, f64_: 0 }],
        seeded: true,
        state0: 0x1234_5678,
        force: None,
        count0: 1,
    }
}

fn burn_must(c: &Burn) -> Burned {
    burn_case(c).unwrap_or_else(|e| panic!("{c:?}: {e}")).unwrap_or_else(|| panic!("{c:?}: outside the domain"))
}

/// `a`, `b` whose f32 product rounds up (`fl(a b) > a b`, exact in f64).
fn rounds_up(n: usize) -> Vec<(f32, f32)> {
    let mut out = vec![];
    let mut rng = difftest::Rng::new(77);
    while out.len() < n {
        let a = 1.0 + (rng.next_u32() >> 9) as f32 / 8_388_608.0;
        let b = 1.0 + (rng.next_u32() >> 9) as f32 / 8_388_608.0;
        if f64::from(a * b) > f64::from(a) * f64::from(b) {
            out.push((a, b));
        }
    }
    out
}

/// The flame's `3.0 < [E + 0x68]` at 3.0 and its neighbour; `d = +0` from
/// products that cancel after rounding (each of the three products in turn,
/// so a fused add makes `d` negative), `d = -0` and `+0` from zeros; the
/// random number at 1.0 (`j = 3`, QUIRK) on both sides, and near 1/3, 2/3.
#[test]
fn func_80076B34_cases() {
    let b = base_burn();
    assert!(!burn_must(&Burn { flame: Some((8, 3.0)), ..b.clone() }).search);
    assert!(burn_must(&Burn { flame: Some((8, f32::from_bits(0x4040_0001))), ..b.clone() }).search);
    let mut back = 0;
    for (a, x) in rounds_up(4) {
        let p = a * x;
        for (o, v) in [([a, -1.0, 0.0], [x, p, 1.0]), ([-1.0, a, 0.0], [p, x, 1.0]), ([1.0, 0.0, a], [-p, 0.0, x])] {
            let pods = vec![Pod { fwd: v, ..b.pods[0].clone() }];
            let r = burn_must(&Burn { ofwd: Some(o), pods, force: Some((0, 0x4000_0000)), ..b.clone() });
            assert_eq!((r.marked, r.back), (1, 0));
        }
    }
    for (o, v) in [([0.0, 0.0, 0.0], [-1.0, -1.0, -1.0]), ([0.0, 0.0, 0.0], [1.0, 1.0, 1.0]), ([1.0, 0.0, 0.0], [-1.0, 0.0, 0.0])] {
        let pods = vec![Pod { fwd: v, ..b.pods[0].clone() }];
        back += burn_must(&Burn { ofwd: Some(o), pods, ..b.clone() }).back;
    }
    assert_eq!(back, 1);
    let mut j3 = 0;
    for out in [0x7FFF_FFFFu32, 0x7FFF_FFC0, 0x7FFF_FFBF, 0x2AAA_AAAB, 0x2AAA_AAAA, 0x5555_5555, 0x5555_5556, 0] {
        for v in [[1.0f32, 0.0, 0.0], [-1.0, 0.0, 0.0]] {
            let pods = vec![Pod { fwd: v, ..b.pods[0].clone() }];
            j3 += burn_must(&Burn { ofwd: Some([1.0, 0.0, 0.0]), pods, force: Some((0, out)), ..b.clone() }).j3;
        }
    }
    assert_eq!(j3, 4);
}

/// The two single multiply-adds whose sums the clamps and `K15` swamp,
/// by cancellation: `z = (y - s) 10` with `y` written equal to the
/// rounded `s = m b` (`b = 3`: `K3 = 6`, `c = 2`; `a = 1`; `m = 3 +
/// K11`), so `z = 0` and `T = K15 = 1` unfused while the fused `y - m b`
/// is the product's error; and `1 - (G - 1) e` with `G = 4` and `e` near
/// 1/3 where `3 e` rounds.
#[test]
fn func_8006DB1C_fused() {
    let b = base_engine();
    let mut ran = 0;
    for k11 in [0.1f32, 0.3, 0.7, 1.1, 0.123_456_7, 0.9, 1.3, 0.55] {
        let m = 3.0 + k11;
        let sv = m * 3.0;
        if f64::from(sv) == f64::from(m) * 3.0 {
            continue;
        }
        let ks = vec![(3, 6.0), (4, 1.0), (11, k11), (14, 1.0e30), (15, 1.0)];
        let p = must(&Engine { ks, a: Some(1.0), c: Some(2.0), gear: 4, x: [0.0, sv, 20.0, -30.0, 1.0, 5.0], ..b.clone() });
        assert!(p.qy && !p.bits && !p.timer && !p.e_pos);
        ran += 1;
    }
    let third = 1.0f32 / 3.0;
    for e in (-6i32..=6).map(|d| f32::from_bits((third.to_bits() as i32 + d) as u32)) {
        if f64::from(3.0 * e) == 3.0 * f64::from(e) {
            continue;
        }
        let p = must(&Engine { e, gear: 4, x: [0.0, 10.0, 20.0, -30.0, 1.0, 5.0], ..b.clone() });
        assert!(p.e_pos && !p.timer);
        ran += 1;
    }
    assert!(ran >= 8, "{ran}");
}

/// `o` found first (its `+0x20` and `+0x30` triples zero, so `P` is its
/// own position) and a pod after it: the pod is marked.
#[test]
fn func_80076B34_self_first() {
    let b = base_burn();
    let mut floats = b.floats.clone();
    for x in &mut floats[..7] {
        *x = 0.0;
    }
    for off in [[1.0f32, 0.0, 0.0], [0.0, -2.0, 1.0]] {
        let pods = vec![Pod { off, ..b.pods[0].clone() }];
        let r = burn_must(&Burn { floats: floats.clone(), test: (true, true), pods, ..b.clone() });
        assert_eq!((r.found, r.marked), (2, 1));
    }
}
