//! Depth 2 at 0x80050C00..0x8005B764 (game::misc): moving a point toward a
//! target with acceleration and braking, the camera's point for an
//! object's segment, a racer's stats with and without a changed part, a
//! one-time reset of the race's objects, the player's progress along the
//! track, a menu option cycled by a button, and menu buttons gated by the
//! judge. Recompiled C vs Rust with the callees as C. The models replay the
//! callees' C on a copy of the state in the same order with the same
//! arguments, adding the functions' own stores; whole RDRAM (and the
//! result register) is compared.

// Tests are named after the functions (func_80050C00), capitals included.
#![allow(non_snake_case)]

use difftest::rom::baserom;
use difftest::{compare, State};
use game::imports;
use game::misc::{self, FRAME_DT};
use game::pools::POOLS;
use game::recomp::{reg::*, RecompFn};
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

fn sext(v: u32) -> u64 {
    v as i32 as i64 as u64
}

const SP_AT: u32 = 0x803F_0000;

fn state(seed: u64) -> State {
    let mut s = State::new();
    s.randomise_registers(seed);
    s.ctx.gpr[SP] = sext(SP_AT);
    load_data(&mut s);
    s
}

/// The game's data segment (`0x80098000..0x800AE8B0`) as the ROM image has
/// it.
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

fn wb(s: &mut State, a: u32, v: u8) {
    s.rdram.mem().write_u8(a, v);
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

/// As [`call_c`], returning `f0`.
fn call_cf(w: &mut State, frame: u32, args: &[(usize, u64)], f: RecompFn) -> f32 {
    call_c(w, frame, args, f);
    w.ctx.fpr[0].fl()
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
fn div(a: f32, b: f32) -> Option<f32> {
    Some(ok(a)? / ok(b)?)
}
fn sqrt(a: f32) -> Option<f32> {
    Some(ok(a)?.sqrt())
}

fn bits(x: f32) -> u64 {
    sext(x.to_bits())
}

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

// ---- the pool registry (game::pools) ----

const LIST: u32 = 0x8034_0000;
const DESCS: u32 = 0x8034_0100;
const ELEMS: u32 = 0x8035_0000;
/// func_8005F31C, a verified callback: `[elem + 0x14] += 1`, `[elem + 0x18]
/// = arg`.
const MARK: u32 = 0x8005_F31C;

#[derive(Clone, Debug)]
struct Pool {
    id: u32,
    count: i32,
    base: bool,
    callback: bool,
    /// Per element: its `+0` is the pool's id (else random), and bit 8 of
    /// the halfword `+6`.
    elems: [(bool, bool); 4],
}

fn pool(ids: &'static [u32]) -> BoxedStrategy<Pool> {
    (prop::sample::select(ids), prop_oneof![0i32..=4, Just(-1i32)], prop_oneof![5 => Just(true), 1 => Just(false)], any::<bool>(), prop::array::uniform4((any::<bool>(), any::<bool>())))
        .prop_map(|(id, count, base, callback, elems)| Pool { id, count, base, callback, elems })
        .boxed()
}

fn put_pools(s: &mut State, seed: u64, pools: &[Pool]) {
    s.randomise_memory(seed ^ 0x9001, LIST, 0x400);
    wr(s, POOLS, LIST);
    for (k, p) in pools.iter().enumerate() {
        let d = DESCS + 0x40 * k as u32;
        let base = ELEMS + 0x1000 * k as u32;
        s.randomise_memory(seed ^ (0x77 + k as u64), base, 0x400);
        wr(s, LIST + 4 * k as u32, d);
        wr(s, d, p.id);
        wr(s, d + 8, p.count as u32);
        wr(s, d + 0xC, 0x80);
        wr(s, d + 0x10, if p.base { base } else { 0 });
        wr(s, d + 0x24, if p.callback { MARK } else { 0 });
        for (i, &(own, flagged)) in p.elems.iter().enumerate() {
            let e = base + 0x80 * i as u32;
            if own {
                wr(s, e, p.id);
            }
            wh(s, e + 6, if flagged { 0x100 } else { 0 });
        }
    }
    wr(s, LIST + 4 * pools.len() as u32, 0);
}

const TEST: u32 = 0x5465_7374;
const JDGE: u32 = 0x4A64_6765;

// ---- func_80050C00: moving a point toward a target ----

const OBJ: u32 = 0x8030_0000;
const SPEED: u32 = 0x8030_0100;
const TGT: u32 = 0x8030_0200;
const POS: u32 = 0x8030_0300;
const FROM: u32 = 0x8030_0400;
const K_TOP: u32 = 0x800A_B354;
const SCALES: [u32; 3] = [0x800A_B358, 0x800A_B35C, 0x800A_B360];
const GATE: u32 = 0x800A_4BF4;
const FLAG3: u32 = 0x800A_4BDC;
const MODE: u32 = 0x800A_2198;
const ARRIVED: u32 = 0x800A_5274;

#[derive(Clone, Debug)]
struct Move {
    kind: u32,
    gate: f32,
    flag3: u32,
    mode: u32,
    /// `K` and the three scales written (else the ROM's).
    consts: Option<[f32; 4]>,
    frame_dt: f32,
    dt: f32,
    u: f32,
    t: [f32; 3],
    p: [f32; 3],
    r: [f32; 3],
}

fn put_move(s: &mut State, mv: &Move) {
    wr(s, OBJ + 8, mv.kind);
    wf(s, GATE, mv.gate);
    wr(s, FLAG3, mv.flag3);
    wr(s, MODE, mv.mode);
    if let Some(c) = mv.consts {
        wf(s, K_TOP, c[0]);
        for k in 0..3 {
            wf(s, SCALES[k], c[k + 1]);
        }
    }
    wf(s, FRAME_DT, mv.frame_dt);
    wf(s, SPEED, mv.u);
    put3(s, TGT, mv.t);
    put3(s, POS, mv.p);
    put3(s, FROM, mv.r);
    wr(s, SP_AT + 0x10, FROM);
    wf(s, SP_AT + 0x14, mv.dt);
    (s.ctx.gpr[A0], s.ctx.gpr[A1], s.ctx.gpr[A2], s.ctx.gpr[A3]) = (sext(OBJ), sext(SPEED), sext(TGT), sext(POS));
}

fn move_model(s: &State) -> Option<(State, u64)> {
    let mut w = s.clone();
    let fr = SP_AT - 0x78;
    saves(&mut w, s, 0x78, &[(0x14, RA), (0x78, A0), (0x7C, A1), (0x80, A2), (0x84, A3)]);
    let [o, v, t, p] = [A0, A1, A2, A3].map(|r| s.ctx.gpr[r] as u32);
    let r = word(s, SP_AT + 0x10);
    let dt = rf(s, SP_AT + 0x14);
    let big_t = rf(s, FRAME_DT);
    wr(&mut w, fr + 0x2C, word(s, v));
    let kind = word(s, o + 8);
    let scale = match kind {
        0x11 | 0x12 => Some(SCALES[0]),
        8 if 5.0 <= rf(s, GATE) => Some(SCALES[0]),
        3 if word(s, FLAG3) == 0 => Some(SCALES[1]),
        0x10 => Some(SCALES[2]),
        _ => None,
    };
    let (mut a, mut m) = (1600.0f32, mul(rf(s, K_TOP), big_t)?);
    if let Some(c) = scale {
        a = mul(1600.0, rf(s, c))?;
        m = mul(m, rf(s, c))?;
    }
    let (a, m) = (mul(a, dt)?, mul(m, dt)?);
    wf(&mut w, fr + 0x74, a);
    wf(&mut w, fr + 0x70, m);
    call_c(&mut w, 0x78, &[(A0, sext(fr + 0x20)), (A1, sext(p))], imports::func_80015288);
    wr(&mut w, ARRIVED, 0);
    // The vectors are bounded: no difference or length meets a NaN.
    call_c(&mut w, 0x78, &[(A0, sext(fr + 0x48)), (A1, sext(t)), (A2, sext(r))], imports::func_8001535C);
    let h = mul(call_cf(&mut w, 0x78, &[(A0, sext(fr + 0x48))], imports::func_800153C0), 0.5)?;
    wf(&mut w, fr + 0x38, h);
    call_c(&mut w, 0x78, &[(A0, sext(fr + 0x3C)), (A1, sext(r)), (A2, sext(p))], imports::func_8001535C);
    call_c(&mut w, 0x78, &[(A0, sext(fr + 0x3C))], imports::func_800153C0);
    call_c(&mut w, 0x78, &[(A0, sext(fr + 0x64)), (A1, sext(t)), (A2, sext(p))], imports::func_8001535C);
    let len = call_cf(&mut w, 0x78, &[(A0, sext(fr + 0x64))], imports::func_800153C0);
    let six = mul(m, 6.0)?;
    let c = if h < six { h } else { six };
    let flag = word(&w, ARRIVED);
    let mut u = rf(s, v);
    if c <= len {
        if u < m {
            let u2 = add(u, mul(mul(2000.0, big_t)?, dt)?)?;
            u = if m < u2 { m } else { u2 };
        }
    } else if len < c && 1.0 < len {
        if word(s, MODE) == u32::MAX || word(s, o + 8) == 0x12 {
            u = mul(sqrt(div(len, a)?)?, a)?;
        } else {
            wr(&mut w, ARRIVED, flag);
            return Some((w, 1));
        }
    }
    wf(&mut w, fr + 0x2C, u);
    wr(&mut w, ARRIVED, flag);
    if !(1.0 < len) {
        call_c(&mut w, 0x78, &[(A0, sext(p)), (A1, sext(t))], imports::func_80015288);
        wf(&mut w, v, 0.0);
        return Some((w, 1));
    }
    call_c(&mut w, 0x78, &[(A0, sext(fr + 0x64))], imports::func_800154D0);
    let step = mul(u, rf(&w, FRAME_DT))?;
    let (n, q) = (v3(&w, fr + 0x64), v3(&w, p));
    for k in 0..3 {
        add(mul(n[k], step)?, q[k])?;
    }
    call_c(&mut w, 0x78, &[(A0, sext(p)), (A1, sext(p)), (A2, bits(step)), (A3, sext(fr + 0x64))], imports::func_800155EC);
    call_c(&mut w, 0x78, &[(A0, sext(fr + 0x58)), (A1, sext(t)), (A2, sext(p))], imports::func_8001535C);
    let e = v3(&w, fr + 0x58);
    add(mul(e[2], n[2])?, add(mul(n[0], e[0])?, mul(n[1], e[1])?)?)?;
    let dot = call_cf(&mut w, 0x78, &[(A0, sext(fr + 0x64)), (A1, sext(fr + 0x58))], imports::func_80015390);
    if dot < 0.0 {
        call_c(&mut w, 0x78, &[(A0, sext(p)), (A1, sext(t))], imports::func_80015288);
        wf(&mut w, v, 0.0);
        Some((w, 1))
    } else {
        wf(&mut w, v, u);
        Some((w, 0))
    }
}

fn move_case(seed: u64, mv: &Move) -> Result<(), TestCaseError> {
    let mut s = state(seed);
    s.randomise_memory(seed ^ 0xC00, OBJ, 0x500);
    s.randomise_memory(seed ^ 0xC01, SP_AT - 0x80, 0x80);
    // The flag word and its neighbours (a wrong offset must read something
    // other than the 0 just stored).
    s.randomise_memory(seed ^ 0xC02, ARRIVED - 8, 0x14);
    put_move(&mut s, mv);
    let model = move_model(&s);
    prop_assume!(model.is_some());
    let (want, v0) = model.unwrap();
    let after = run("func_80050C00", misc::func_80050C00, &s)?;
    same_memory(&after, &want)?;
    prop_assert_eq!(after.ctx.gpr[V0], v0);
    Ok(())
}

fn vec_near(scale: BoxedStrategy<f32>) -> BoxedStrategy<[f32; 3]> {
    (prop::array::uniform3(-1.0f32..1.0), scale).prop_map(|(d, k)| d.map(|x| x * k)).boxed()
}

fn moves() -> BoxedStrategy<Move> {
    let dist = || prop_oneof![Just(0.5f32), Just(2.0f32), 0.0f32..2.0, 1.0f32..100.0, 100.0f32..6000.0].boxed();
    let five = 5.0f32.to_bits();
    (
        (
            prop_oneof![Just(0x11u32), Just(0x12u32), Just(8u32), Just(3u32), Just(0x10u32), Just(0u32), any::<u32>()],
            prop_oneof![Just(5.0f32), Just(f32::from_bits(five - 1)), Just(f32::from_bits(five + 1)), 0.0f32..10.0],
            prop_oneof![Just(0u32), Just(1u32), any::<u32>()],
            prop_oneof![Just(u32::MAX), Just(0u32), any::<u32>()],
            prop::option::weighted(0.4, (prop_oneof![1.0e4f32..1.0e5, 1.0f32..100.0, fin()], prop::array::uniform3(prop_oneof![0.0f32..1.0, fin()]))
                .prop_map(|(k, s)| [k, s[0], s[1], s[2]])),
        ),
        (
            prop_oneof![Just(1.0f32 / 60.0), 0.001f32..0.1, Just(1.0f32), fin()],
            prop_oneof![Just(1.0f32), 0.5f32..3.0, Just(0.0f32), fin()],
            prop_oneof![Just(0.0f32), 0.0f32..2000.0, -100.0f32..0.0, fin()],
        ),
        (prop::array::uniform3(-1000.0f32..1000.0), vec_near(dist()), vec_near(dist())),
    )
        .prop_map(|((kind, gate, flag3, mode, consts), (frame_dt, dt, u), (t, dp, dr))| {
            let p = [0, 1, 2].map(|k| t[k] + dp[k]);
            let r = [0, 1, 2].map(|k| p[k] + dr[k]);
            Move { kind, gate, flag3, mode, consts, frame_dt, dt, u, t, p, r }
        })
        .boxed()
}

/// A plain move to be adjusted: kind 0 (unscaled), `T = dt = 1`, `K` as
/// given, all vectors at the origin.
fn plain(k: f32, u: f32, mode: u32) -> Move {
    Move { kind: 0, gate: 0.0, flag3: 0, mode, consts: Some([k, 0.25, 0.5, 0.75]), frame_dt: 1.0, dt: 1.0, u, t: [0.0; 3], p: [0.0; 3], r: [0.0; 3] }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1024))]

    /// Every kind (scaled or not, the gate around 5.0 exactly), both modes,
    /// the constants from the ROM or perturbed, distances that accelerate,
    /// keep, brake or arrive.
    #[test]
    fn func_80050C00(seed: u64, mv in moves()) {
        move_case(seed, &mv)?;
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    /// The braking distance equal to the distance (`6m = L`, the target
    /// on an axis), with `u < m`: `c <= L` accelerates, `c < L` wouldn't.
    #[test]
    fn func_80050C00_braking_tie(seed: u64, m in 1.0f32..1000.0, frac in 0.0f32..1.0, mode in prop_oneof![Just(u32::MAX), Just(0u32)]) {
        let c6 = m * 6.0;
        prop_assume!((c6 * c6).sqrt() == c6);
        let u = m * frac;
        prop_assume!(u < m);
        let mut mv = plain(m, u, mode);
        mv.t = [c6, 0.0, 0.0];
        mv.r = [-4.0 * c6, 0.0, 0.0];
        move_case(seed, &mv)?;
    }

    /// `u == m` with a negative frame time: `u < m` keeps `u`, `u <= m`
    /// would add a negative step.
    #[test]
    fn func_80050C00_speed_tie(seed: u64, k in 0.001f32..1.0, ft in -1.0f32..-0.01, dt in 0.5f32..2.0, d in 50.0f32..500.0) {
        let m = k * ft * dt;
        let mut mv = plain(k, m, 0);
        (mv.frame_dt, mv.dt) = (ft, dt);
        prop_assume!(add(m, 2000.0 * ft * dt) != Some(m));
        mv.t = [d, 0.0, 0.0];
        mv.r = mv.t;
        move_case(seed, &mv)?;
    }

    /// The capped sum at `+0`: `K = -0` makes `m = -0`, and `u = -(2000 T
    /// dt)` makes `u + 2000 T dt = +0`; `m < u` keeps `+0`, `m <= u` would
    /// store `-0`.
    #[test]
    fn func_80050C00_zero_cap(seed: u64, ft in 0.001f32..0.1, dt in 0.5f32..2.0, d in 2.0f32..500.0) {
        let inc = 2000.0 * ft * dt;
        let mut mv = plain(-0.0, -inc, 0);
        (mv.frame_dt, mv.dt) = (ft, dt);
        prop_assert_eq!((-inc + inc).to_bits(), 0);
        mv.t = [d, 0.0, 0.0];
        mv.r = mv.t;
        move_case(seed, &mv)?;
    }

    /// The distance exactly 1.0 (a unit step on an axis between integer
    /// points), with small speeds: not `1 < L`, so it arrives.
    #[test]
    fn func_80050C00_unit_distance(seed: u64, mut mv in moves(), p in prop::array::uniform3(-100i32..100), axis in 0usize..3, neg: bool, u in 0.0f32..0.5, ft in 0.0f32..1.0) {
        mv.p = p.map(|x| x as f32);
        mv.t = mv.p;
        mv.t[axis] += if neg { -1.0 } else { 1.0 };
        (mv.u, mv.frame_dt) = (u, ft);
        move_case(seed, &mv)?;
    }

    /// `h = +0` (`t == r`) against `6m = -0` (`K = -0`): `h < 6m` keeps
    /// `-0` in `f12`, `<=` would take `+0`; `f12` survives the arrival
    /// (`|t - p| <= 1`).
    #[test]
    fn func_80050C00_min_zero(seed: u64, t in prop::array::uniform3(-100.0f32..100.0), d in prop::array::uniform3(-0.5f32..0.5), u in fin(), mode in prop_oneof![Just(u32::MAX), Just(0u32)]) {
        let mut mv = plain(-0.0, u, mode);
        mv.t = t;
        mv.r = t;
        mv.p = [0, 1, 2].map(|k| t[k] + d[k]);
        move_case(seed, &mv)?;
    }

    /// The step lands exactly on the target (`d . e = +0`): not `< 0`, so
    /// it keeps the speed and returns 0.
    #[test]
    fn func_80050C00_dot_tie(seed: u64, d in 2.0f32..1000.0, frac in 0.0f32..1.0) {
        let m = (d * frac).max(f32::MIN_POSITIVE);
        let mut mv = plain(m, d, 0);
        mv.t = [d, 0.0, 0.0];
        mv.r = mv.t;
        move_case(seed, &mv)?;
    }
}

// ---- func_800513E0: the camera's point ----

const CAM_OBJ: u32 = 0x8030_0000;
const ENTRIES: u32 = 0x800A_4C00;
const UP: u32 = 0x800A_5298;
const POINT: u32 = 0x8011_95F0;

#[derive(Clone, Debug)]
struct Cam {
    i: u32,
    kind: u32,
    which: u32,
    gate: u32,
    side: u64,
    h: u16,
    other: u32,
    entry: Option<[f32; 6]>,
    up: Option<[f32; 3]>,
}

fn cams() -> BoxedStrategy<Cam> {
    let coord = || prop_oneof![4 => -1000.0f32..1000.0, 1 => fin()].boxed();
    let entry = (prop::array::uniform3(coord()), prop::array::uniform3(coord()), 0u8..4).prop_map(|(a, b, shape)| {
        let b = match shape {
            0 => a,
            1 => [a[0], a[1], b[2]],
            _ => b,
        };
        [a[0], a[1], a[2], b[0], b[1], b[2]]
    });
    let up = prop_oneof![Just([0.0f32; 3]), prop::array::uniform3(coord()), prop::array::uniform3(-1.0f32..1.0)];
    (
        (prop_oneof![3 => 0u32..48, 1 => Just(0x24u32)], prop_oneof![Just(7u32), Just(8u32), any::<u32>()], prop_oneof![0u32..5, any::<u32>()]),
        (prop_oneof![Just(0u32), Just(1u32), any::<u32>()], prop_oneof![Just(0u64), Just(1u64), Just(1u64 << 32), any::<u64>()], prop_oneof![Just(0u16), Just(5u16), Just(1u16), Just(3u16), any::<u16>()], any::<u32>()),
        (prop::option::weighted(0.5, entry), prop::option::weighted(0.3, up)),
    )
        .prop_map(|((i, kind, which), (gate, side, h, other), (entry, up))| Cam { i, kind, which, gate, side, h, other, entry, up })
        .boxed()
}

fn cam_model(s: &State) -> State {
    let mut w = s.clone();
    let fr = SP_AT - 0x70;
    saves(&mut w, s, 0x70, &[(0x14, RA), (0x70, A0), (0x74, A1)]);
    for k in 0..3 {
        let v = word(&w, UP + 4 * k);
        wr(&mut w, fr + 0x34 + 4 * k, v);
    }
    let o = s.ctx.gpr[A0] as u32;
    let i = word(&w, o + 0x34);
    let e = ENTRIES.wrapping_add(i.wrapping_mul(32));
    call_c(&mut w, 0x70, &[(A0, sext(fr + 0x64)), (A1, sext(e))], imports::func_80015288);
    call_c(&mut w, 0x70, &[(A0, sext(fr + 0x58)), (A1, sext(e + 0xC))], imports::func_80015288);
    let kind = word(&w, o + 8);
    if word(&w, o + 0x34) == 0x24 {
        call_c(&mut w, 0x70, &[(A0, sext(POINT)), (A1, sext(0x800A_5080))], imports::func_80015288);
    } else if kind == 8 {
        call_c(&mut w, 0x70, &[(A0, sext(POINT)), (A1, sext(0x800A_4FCC))], imports::func_80015288);
    } else if word(&w, 0x800A_4BC4) != 0 && s.ctx.gpr[A1] as u32 == 0 && kind == 7 && [0, 5].contains(&(word(&w, 0x800A_4BC0) >> 16)) {
        call_c(&mut w, 0x70, &[(A0, sext(POINT)), (A1, sext(fr + 0x58))], imports::func_80015288);
    } else {
        let at = |k: u32| sext(fr + k);
        call_c(&mut w, 0x70, &[(A0, at(0x4C)), (A1, at(0x58)), (A2, at(0x64))], imports::func_8001535C);
        if s.ctx.gpr[A1] as u32 != 0 {
            call_c(&mut w, 0x70, &[(A0, at(0x40)), (A1, at(0x4C)), (A2, at(0x34))], imports::func_80015538);
        } else {
            call_c(&mut w, 0x70, &[(A0, at(0x40)), (A1, at(0x34)), (A2, at(0x4C))], imports::func_80015538);
        }
        call_c(&mut w, 0x70, &[(A0, at(0x40))], imports::func_800154D0);
        call_c(&mut w, 0x70, &[(A0, at(0x4C))], imports::func_800154D0);
        call_c(&mut w, 0x70, &[(A0, at(0x4C)), (A1, bits(3.0)), (A2, at(0x4C))], imports::func_800155C0);
        call_c(&mut w, 0x70, &[(A0, at(0x28)), (A1, at(0x4C)), (A2, at(0x40))], imports::func_80015328);
        call_c(&mut w, 0x70, &[(A0, at(0x28)), (A1, bits(60.0)), (A2, at(0x28))], imports::func_800155C0);
        call_c(&mut w, 0x70, &[(A0, at(0x28)), (A1, at(0x64)), (A2, at(0x28))], imports::func_80015328);
        call_c(&mut w, 0x70, &[(A0, sext(POINT)), (A1, at(0x28))], imports::func_80015288);
    }
    let z = match word(&w, o + 0x38) {
        0 | 3 => Some(-60.0f32),
        1 => Some(-145.0),
        2 => Some(-157.0),
        _ => None,
    };
    if let Some(z) = z {
        wf(&mut w, POINT + 8, z);
    }
    w
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1024))]

    /// Segment entries from the ROM or written (equal points, a difference
    /// along `up`), `up` from the ROM or written (zero, any), every branch
    /// of the point's choice, `side` with only high bits, the heights.
    #[test]
    fn func_800513E0(seed: u64, c in cams()) {
        let mut s = state(seed);
        s.randomise_memory(seed ^ 0x13E0, CAM_OBJ, 0x100);
        s.randomise_memory(seed ^ 0x13E1, POINT, 0x10);
        wr(&mut s, CAM_OBJ + 0x34, c.i);
        wr(&mut s, CAM_OBJ + 8, c.kind);
        wr(&mut s, CAM_OBJ + 0x38, c.which);
        wr(&mut s, 0x800A_4BC4, c.gate);
        wh(&mut s, 0x800A_4BC0, c.h);
        wr(&mut s, 0x800A_4BE0, c.other);
        let e = ENTRIES + 32 * (c.i & 0x3F);
        if let Some(v) = c.entry {
            for (k, x) in v.iter().enumerate() {
                wf(&mut s, e + 4 * k as u32, *x);
            }
        }
        if let Some(v) = c.up {
            put3(&mut s, UP, v);
        }
        // The computed path's domain: finite points and up.
        prop_assume!((0..6).all(|k| rf(&s, e + 4 * k).is_finite()) && v3(&s, UP).iter().all(|x| x.is_finite()));
        s.ctx.gpr[A0] = sext(CAM_OBJ);
        s.ctx.gpr[A1] = c.side;
        let w = cam_model(&s);
        let after = run("func_800513E0", misc::func_800513E0, &s)?;
        same_memory(&after, &w)?;
    }
}

// ---- func_800519C0: stats with and without a changed part ----

const RECORD: u32 = 0x8011_3E60;
/// The bounds func_800321F0 clamps each stat field to (+-100 for fields
/// it doesn't clamp). Three are data-segment words, read from
/// baserom.z64: field 0's low bound (0x800AA3D0), field 3's (0x800AA3F0)
/// and field 4's high bound (0x800AA418); the rest are immediates.
fn stats_bounds() -> ([f32; 15], [f32; 15]) {
    let rom_f = |va: u32| {
        let o = (va - 0x8000_0400 + 0x1000) as usize;
        f32::from_be_bytes(baserom()[o..o + 4].try_into().unwrap())
    };
    let lo = [rom_f(0x800A_A3D0), 50.0, -100.0, rom_f(0x800A_A3F0), 450.0, 1.0, -100.0, -100.0, -100.0, 1.0, -100.0, 0.0, -100.0, -100.0, -100.0];
    let hi = [1.0, 1000.0, 100.0, 5.0, rom_f(0x800A_A418), 1000.0, 100.0, 100.0, 100.0, 20.0, 100.0, 1.0, 100.0, 100.0, 100.0];
    (lo, hi)
}

/// Stats within the bounds func_800321F0 clamps to (every value then stays
/// finite through func_80032F2C and func_800320E0), and the bounds
/// themselves.
fn stats() -> BoxedStrategy<[f32; 15]> {
    let (los, his) = stats_bounds();
    prop::array::uniform15((0.0f32..=1.0, 0u8..8)).prop_map(move |v| {
        let mut out = [0.0f32; 15];
        for k in 0..15 {
            let (lo, hi) = (los[k], his[k]);
            out[k] = match v[k].1 {
                0 => lo,
                1 => hi,
                _ => lo + (hi - lo) * v[k].0,
            }
            .clamp(lo, hi);
        }
        out
    })
    .boxed()
}

fn parts_model(s: &State) -> State {
    let mut w = s.clone();
    let fr = SP_AT - 0x68;
    saves(&mut w, s, 0x68, &[(0x14, RA), (0x6C, A1), (0x70, A2), (0x74, A3)]);
    let k = s.ctx.gpr[A0] as u32;
    let src = 0x800A_368Cu32.wrapping_add(60u32.wrapping_mul(k));
    wr(&mut w, 0x8011_8F9C, 0x8011_3E60);
    wr(&mut w, 0x8011_8FA8, 0x800A_31E0u32.wrapping_add(52u32.wrapping_mul(k)));
    wr(&mut w, fr + 0x28, src);
    for j in 0..15 {
        let v = word(&w, src + 4 * j);
        wr(&mut w, 0x8011_8FAC + 4 * j, v);
    }
    let (lv, cd) = (fr + 0x54, fr + 0x4C);
    let refill = |w: &mut State| {
        let rec = word(w, 0x8011_8F9C);
        for i in 0..7 {
            let (l, c) = (byte(w, rec + 0x1D + i), byte(w, rec + 0x24 + i));
            wb(w, lv + i, l);
            wb(w, cd + i, c);
        }
    };
    refill(&mut w);
    let stats = |w: &mut State| call_c(w, 0x68, &[(A0, sext(0x8011_8FAC)), (A1, sext(src)), (A2, sext(lv)), (A3, sext(cd))], imports::func_80032F2C);
    stats(&mut w);
    call_c(&mut w, 0x68, &[(A0, sext(0x8011_9838)), (A1, sext(src))], imports::func_800320E0);
    call_c(&mut w, 0x68, &[(A0, sext(0x8011_9858)), (A1, sext(0x8011_8FAC))], imports::func_800320E0);
    for i in 0..7 {
        wh(&mut w, 0x8011_9898 + 2 * i, 0);
        let v = word(&w, 0x8011_9858 + 4 * i);
        wr(&mut w, 0x8011_9878 + 4 * i, v);
    }
    let slot = s.ctx.gpr[A1] as u32;
    if slot != u32::MAX {
        wb(&mut w, lv.wrapping_add(slot), s.ctx.gpr[A2] as u8);
        wb(&mut w, cd.wrapping_add(slot), s.ctx.gpr[A3] as u8);
        stats(&mut w);
        call_c(&mut w, 0x68, &[(A0, sext(0x8011_9878)), (A1, sext(0x8011_8FAC))], imports::func_800320E0);
        refill(&mut w);
        wh(&mut w, 0x8011_9898u32.wrapping_add(2u32.wrapping_mul(slot)), 1);
    }
    w
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// Racers 0..23 with the ROM's stats or written ones in bounds, parts
    /// at levels 1..5 and others, every slot (-1 none; 8..12 reach the
    /// other array: `cd + 8` is `lv`), levels and conditions with high
    /// bits.
    #[test]
    fn func_800519C0(seed: u64, k in 0u32..24, own in prop::option::weighted(0.4, stats()),
                     levels in prop::array::uniform7(prop_oneof![4 => 1u8..=5, 1 => any::<u8>()]), conds: [u8; 7],
                     slot in prop_oneof![Just(-1i32), 0i32..7, 7i32..13], level in prop_oneof![1u32..=5, any::<u32>()], cond: u32) {
        let mut s = state(seed);
        s.randomise_memory(seed ^ 0x19C0, 0x8011_8F90, 0x940);
        s.randomise_memory(seed ^ 0x19C1, RECORD, 0x40);
        s.randomise_memory(seed ^ 0x19C2, SP_AT - 0x70, 0x70);
        let src = 0x800A_368C + 60 * k;
        if let Some(v) = own {
            for (j, x) in v.iter().enumerate() {
                wf(&mut s, src + 4 * j as u32, *x);
            }
        }
        for i in 0..7u32 {
            wb(&mut s, RECORD + 0x1D + i, levels[i as usize]);
            wb(&mut s, RECORD + 0x24 + i, conds[i as usize]);
        }
        (s.ctx.gpr[A0], s.ctx.gpr[A1], s.ctx.gpr[A2], s.ctx.gpr[A3]) = (u64::from(k), sext(slot as u32), sext(level), sext(cond));
        let w = parts_model(&s);
        let after = run("func_800519C0", misc::func_800519C0, &s)?;
        same_memory(&after, &w)?;
    }
}

// ---- func_80051C80: the one-time reset ----

const RESET_IDS: [u32; 5] = [0x5465_7374, 0x546F_7373, 0x536D_6F6B, 0x5472_6967, 0x4368_7372];
static POOL_IDS: [u32; 7] = [0x5465_7374, 0x546F_7373, 0x536D_6F6B, 0x5472_6967, 0x4368_7372, 0x4A64_6765, 1];

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// The flag clear or set, pools with the five ids (and others), some
    /// elements flagged or not the pool's, `v` with high bits.
    #[test]
    fn func_80051C80(seed: u64, flag in prop_oneof![Just(0u32), Just(1u32), any::<u32>()], v: u64, pools in prop::collection::vec(pool(&POOL_IDS), 0..5)) {
        let mut s = state(seed);
        s.randomise_memory(seed ^ 0x1C80, OBJ, 0x200);
        // Domain: the pools freed have elements in RDRAM.
        let pools: Vec<Pool> = pools.into_iter().map(|p| Pool { base: true, ..p }).collect();
        put_pools(&mut s, seed, &pools);
        wr(&mut s, 0x800A_5340, flag);
        (s.ctx.gpr[A0], s.ctx.gpr[A1]) = (sext(OBJ), v);
        let mut w = s.clone();
        saves(&mut w, &s, 0x18, &[(0x14, RA), (0x1C, A1)]);
        if flag == 0 {
            wr(&mut w, 0x800A_5340, 1);
            saves(&mut w, &s, 0x18, &[(0x18, A0)]);
            call_c(&mut w, 0x18, &[], imports::func_80005B80);
            call_c(&mut w, 0x18, &[(A0, u64::MAX)], imports::func_800315D8);
            let kw = word(&w, OBJ + 8);
            wr(&mut w, OBJ + 8, (kw & !0xF) | 6);
            wf(&mut w, OBJ + 0xC, 0.5);
            wr(&mut w, OBJ + 0x128, v as u32);
            for id in RESET_IDS {
                call_c(&mut w, 0x18, &[(A0, sext(id))], imports::func_8003FC94);
            }
        }
        let after = run("func_80051C80", misc::func_80051C80, &s)?;
        same_memory(&after, &w)?;
    }
}

// ---- func_80052060: the player's progress ----

const PLAYER: u32 = 0x8011_B1BC;
const REC: u32 = 0x8030_0000;
const WALKER: u32 = 0x8030_1000;

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// With and without a "Test" pool element and a player record; the
    /// walker without path bits at a point whose pair and position are
    /// ordinary floats (the cap flag either way).
    #[test]
    fn func_80052060(seed: u64, pools in prop::collection::vec(pool(&POOL_IDS), 0..4), player: bool, i in 0u32..64,
                     ab in prop::array::uniform3(prop_oneof![-2.0f32..2.0, fin()]), flag in prop_oneof![Just(0u32), Just(u32::MAX), any::<u32>()]) {
        let mut s = state(seed);
        s.randomise_memory(seed ^ 0x2060, REC, 0x200);
        s.randomise_memory(seed ^ 0x2061, WALKER, 0x100);
        put_pools(&mut s, seed, &pools);
        wr(&mut s, PLAYER, if player { REC } else { 0 });
        wr(&mut s, REC + 0x84, WALKER - 0xAC);
        wr(&mut s, WALKER + 0x2C, 0);
        wr(&mut s, WALKER + 0x10, i);
        wf(&mut s, WALKER + 8, ab[2]);
        wf(&mut s, 0x8012_0408 + 8 * i, ab[0]);
        wf(&mut s, 0x8012_0408 + 8 * i + 4, ab[1]);
        wr(&mut s, 0x800A_6704, flag);
        let mut w = s.clone();
        saves(&mut w, &s, 0x18, &[(0x14, RA)]);
        let e = call_c(&mut w, 0x18, &[(A0, sext(TEST)), (A1, 0)], imports::func_8003F800);
        let f0 = if e == 0 || word(&w, PLAYER) == 0 {
            (-1.0f32).to_bits()
        } else {
            let wk = word(&w, word(&w, PLAYER) + 0x84).wrapping_add(0xAC);
            call_cf(&mut w, 0x18, &[(A0, sext(wk))], imports::func_8008035C).to_bits()
        };
        let after = run("func_80052060", misc::func_80052060, &s)?;
        same_memory(&after, &w)?;
        prop_assert_eq!(after.ctx.fpr[0].u32l(), f0);
    }
}

// ---- func_80053300 / func_8005B764: menu buttons ----

const PRESSED: u32 = 0x800D_7700;

#[derive(Clone, Debug)]
struct Menu {
    gate: [u32; 2],
    n: u32,
    sel: u32,
    other: u32,
    pressed: [u32; 6],
}

fn menus() -> BoxedStrategy<Menu> {
    let w = || prop_oneof![Just(0u32), Just(u32::MAX), any::<u32>()].boxed();
    (prop::array::uniform2(prop_oneof![Just(0u32), any::<u32>()]), prop_oneof![Just(0u32), Just(1u32), Just(2u32), Just(3u32), any::<u32>()], 0u32..6, any::<u32>(), prop::array::uniform6(w()))
        .prop_map(|(gate, n, sel, other, pressed)| Menu { gate, n, sel, other, pressed })
        .boxed()
}

fn put_menu(s: &mut State, mn: &Menu) {
    wr(s, 0x800A_5998, mn.gate[0]);
    wr(s, 0x800A_59A0, mn.gate[1]);
    wr(s, 0x800A_52BC, mn.n);
    wr(s, 0x800A_59A8, mn.sel);
    wr(s, 0x800A_26F4, mn.other);
    for (k, v) in mn.pressed.iter().enumerate() {
        wr(s, PRESSED + 4 * k as u32, *v);
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// Pressed or not, one player or more, values around both limits (most
    /// often just below and at them) and past them, the integer limits.
    #[test]
    fn func_80053300(seed: u64, mn in menus(), x in prop_oneof![4 => 3i32..=7, 2 => -2i32..10, 1 => Just(i32::MAX), 1 => Just(i32::MIN), 1 => any::<i32>()]) {
        let mut s = state(seed);
        s.randomise_memory(seed ^ 0x3300, OBJ, 0x200);
        put_menu(&mut s, &mn);
        wr(&mut s, OBJ + 0x124, x as u32);
        s.ctx.gpr[A0] = sext(OBJ);
        let mut w = s.clone();
        saves(&mut w, &s, 0x18, &[(0x14, RA), (0x18, A0)]);
        if call_c(&mut w, 0x18, &[(A0, 0x40)], imports::func_80053220) != 0 {
            let y = (word(&w, OBJ + 0x124) as i32).wrapping_add(1);
            let v = if (word(&w, 0x800A_52BC) as i32) < 2 {
                if y < 5 { y } else { 0 }
            } else if y < 8 {
                y
            } else {
                4
            };
            wr(&mut w, OBJ + 0x124, v as u32);
        }
        let after = run("func_80053300", misc::func_80053300, &s)?;
        same_memory(&after, &w)?;
    }

    /// The "Jdge" pool's first element with every kind 0..15 and bit 5 set
    /// or not (other pools before it, one of them maybe another "Jdge"
    /// with elements).
    #[test]
    fn func_8005B764(seed: u64, mn in menus(), pools in prop::collection::vec(pool(&POOL_IDS), 0..3), flags in prop_oneof![0u32..0x40, any::<u32>()]) {
        let mut s = state(seed);
        put_menu(&mut s, &mn);
        // Domain: the first "Jdge" pool has an element.
        let mut pools: Vec<Pool> = pools.into_iter().filter(|p| p.id != JDGE || (p.count > 0 && p.base)).collect();
        pools.push(Pool { id: JDGE, count: 1, base: true, callback: false, elems: [(true, false); 4] });
        put_pools(&mut s, seed, &pools);
        let k = pools.iter().position(|p| p.id == JDGE).unwrap() as u32;
        wr(&mut s, ELEMS + 0x1000 * k + 8, flags);
        let mut w = s.clone();
        saves(&mut w, &s, 0x20, &[(0x14, RA)]);
        let b = call_c(&mut w, 0x20, &[(A0, 0x200)], imports::func_80053220);
        wr(&mut w, SP_AT - 0x20 + 0x18, b as u32);
        let j = call_c(&mut w, 0x20, &[(A0, sext(JDGE)), (A1, 0)], imports::func_8003F800) as u32;
        let fl = word(&w, j + 8);
        let v0 = if fl & 0x20 != 0 || [2, 4, 5, 6].contains(&(fl & 0xF)) { 0 } else { sext(b as u32) };
        let after = run("func_8005B764", misc::func_8005B764, &s)?;
        same_memory(&after, &w)?;
        prop_assert_eq!(after.ctx.gpr[V0], v0);
    }
}
