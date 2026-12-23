//! Depth 3 at 0x8005B810..0x80064F1C (game::misc): the start lights, an
//! element's motion state reset with two random draws, a pulsing value,
//! and an object's timer and fade. Recompiled C vs Rust with the callees as C (osGetCount
//! as the hw double). The models replay the callees' C on a copy of the
//! state in the same order with the same arguments (and the s registers and
//! callee-saved FPRs the port holds), adding the functions' own loads and
//! stores; whole RDRAM is compared.

// Tests are named after the functions (func_80062EC8), capitals included.
#![allow(non_snake_case)]

use difftest::rom::baserom;
use difftest::{compare, hw, State};
use game::imports;
use game::misc;
use game::recomp::{reg::*, RecompFn};
use proptest::prelude::*;
use proptest::strategy::ValueTree;

fn run(name: &str, port: RecompFn, s: &State) -> Result<State, TestCaseError> {
    compare(name, port, s).map_err(|d| TestCaseError::fail(d.to_string()))
}

fn word(s: &State, a: u32) -> u32 {
    s.rdram.as_words()[((a - 0x8000_0000) / 4) as usize]
}

fn half(s: &State, a: u32) -> u16 {
    let w = word(s, a & !3);
    if a & 2 == 0 {
        (w >> 16) as u16
    } else {
        w as u16
    }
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
        m.write_u32(va, rom_word(&rom, va));
    }
}

fn rom_word(rom: &[u8], va: u32) -> u32 {
    let o = (va - 0x8000_0400 + 0x1000) as usize;
    u32::from_be_bytes(rom[o..o + 4].try_into().unwrap())
}

/// A data-segment float as baserom.z64 has it.
fn rom_f(va: u32) -> f32 {
    f32::from_bits(rom_word(&baserom(), va))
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

fn wd(s: &mut State, a: u32, v: f64) {
    let b = v.to_bits();
    wr(s, a, (b >> 32) as u32);
    wr(s, a + 4, b as u32);
}

fn rd(s: &State, a: u32) -> f64 {
    f64::from_bits(u64::from(word(s, a)) << 32 | u64::from(word(s, a + 4)))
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

fn save_fpr(w: &mut State, s: &State, a: u32, r: usize) {
    let v = s.ctx.fpr[r].u64;
    wr(w, a, (v >> 32) as u32);
    wr(w, a + 4, v as u32);
}

fn ok(x: f32) -> Option<f32> {
    (!x.is_nan()).then_some(x)
}

fn okd(x: f64) -> Option<f64> {
    (!x.is_nan()).then_some(x)
}

fn ordinary() -> BoxedStrategy<f32> {
    prop_oneof![4 => -100.0f32..100.0, 2 => -1.0f32..1.0, 2 => (-3i32..=3).prop_map(|n| n as f32), 1 => Just(-0.0f32)].boxed()
}

// ---- the random number generator (as depth2_80082440.rs) ----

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

/// `f32(v) / 2^31` as the C computes it (round-to-nearest conversion of
/// the low word, an f32 division).
fn unit(v: u64) -> f32 {
    (v as u32 as i32) as f32 / 2_147_483_648.0f32
}

/// The generator seeded (byte 1) with the state that gives `r` next, or
/// left as the state has it (`None`).
fn force_rng(s: &mut State, r: Option<u32>) {
    if let Some(r) = r {
        s.rdram.mem().write_u8(SEEDED, 1);
        wr(s, RSTATE, before(r));
    }
}

// ---- func_80062EC8: an element's motion state reset ----

const O: u32 = 0x8030_0000;

#[derive(Clone, Debug)]
struct Reset {
    null: bool,
    /// The element at `O`, or placed so that a store before a draw lands on
    /// the generator's state (`RSTATE - off`).
    alias: Option<u32>,
    args: [u32; 3],
    seeded: u8,
    state0: u32,
    first: Option<u32>,
    count: u32,
}

fn reset() -> BoxedStrategy<Reset> {
    (
        prop_oneof![9 => Just(false), 1 => Just(true)],
        prop_oneof![4 => Just(None), 1 => prop_oneof![Just(0x88u32), Just(0x18u32), Just(0x84u32), Just(0xB8u32), Just(0x1Cu32), Just(0x44u32)].prop_map(Some)],
        any::<[u32; 3]>(),
        prop_oneof![Just(0u8), Just(1u8), any::<u8>()],
        any::<u32>(),
        prop_oneof![3 => Just(None), 1 => prop_oneof![Just(0u32), Just(0x7FFF_FFFFu32), Just(0x7FFF_FFC0u32), Just(1u32), any::<u32>().prop_map(|v| v >> 1)].prop_map(Some)],
        any::<u32>(),
    )
        .prop_map(|(null, alias, args, seeded, state0, first, count)| Reset { null, alias, args, seeded, state0, first, count })
        .boxed()
}

fn reset_state(seed: u64, c: &Reset) -> State {
    let mut s = state(seed);
    let o = c.alias.map_or(O, |off| RSTATE - off);
    s.randomise_memory(seed ^ 0xEC8, o, 0x100);
    // The tick count's high word and last value (0 in the ROM): an unseeded
    // draw leaves the first in a1.
    s.randomise_memory(seed ^ 0xEC9, 0x800A_675C, 8);
    s.rdram.mem().write_u8(SEEDED, c.seeded);
    wr(&mut s, RSTATE, c.state0);
    force_rng(&mut s, c.first);
    s.ctx.gpr[A0] = if c.null { 0 } else { sext(o) };
    (s.ctx.gpr[A1], s.ctx.gpr[A2], s.ctx.gpr[A3]) = (sext(c.args[0]), sext(c.args[1]), sext(c.args[2]));
    s
}

fn reset_model(s: &State) -> State {
    let mut w = s.clone();
    let fr = SP_AT - 0x30;
    saves(&mut w, s, 0x30, &[(0x28, S0), (0x2C, RA)]);
    save_fpr(&mut w, s, fr + 0x20, 22);
    save_fpr(&mut w, s, fr + 0x18, 20);
    for (k, r) in [A1, A2, A3].into_iter().enumerate() {
        wr(&mut w, SP_AT + 4 + 4 * k as u32, s.ctx.gpr[r] as u32);
    }
    if s.ctx.gpr[A0] == 0 {
        return w;
    }
    let o = s.ctx.gpr[A0] as u32;
    let h = half(&w, o + 6);
    wh(&mut w, o + 6, h & 0xFEFF);
    wr(&mut w, o + 0x30, s.ctx.gpr[A1] as u32);
    wr(&mut w, o + 0x34, s.ctx.gpr[A2] as u32);
    w.ctx.gpr[S0] = s.ctx.gpr[A0];
    w.ctx.fpr[22].set_u32l(0);
    let zero3 = |w: &mut State, v: u32| {
        call_c(w, 0x30, &[(A0, sext(v)), (A1, 0), (A2, 0), (A3, 0)], imports::func_80015268);
    };
    zero3(&mut w, o + 0x44);
    zero3(&mut w, o + 0x50);
    zero3(&mut w, o + 0x5C);
    wr(&mut w, o + 0x88, u32::MAX);
    w.ctx.fpr[20].set_u32l(0);
    wr(&mut w, o + 0x14, 0);
    wr(&mut w, o + 0x10, 0);
    wr(&mut w, o + 8, s.ctx.gpr[A3] as u32);
    wr(&mut w, o + 0x18, 0);
    let r1 = call_c(&mut w, 0x30, &[], imports::func_80082BE0);
    wf(&mut w, o + 0x1C, unit(r1) * 5.0 + 3.0);
    zero3(&mut w, o + 0x20);
    wr(&mut w, o + 0x2C, 0);
    zero3(&mut w, o + 0x38);
    for off in [0x74u32, 0x7C, 0x8C, 0x90, 0x98, 0x9C] {
        wr(&mut w, o + off, 0);
    }
    wr(&mut w, o + 0xA0, 0);
    wr(&mut w, o + 0xA4, u32::MAX);
    wr(&mut w, o + 0xA8, 0);
    for off in [0x68u32, 0x6C, 0x70] {
        wf(&mut w, o + off, 90.0);
    }
    wf(&mut w, o + 0x78, 1.0);
    wf(&mut w, o + 0x94, 1.0);
    wf(&mut w, o + 0x80, -1.0);
    wf(&mut w, o + 0x84, -1.0);
    let r2 = call_c(&mut w, 0x30, &[], imports::func_80082BE0);
    wr(&mut w, o + 0xB0, 0);
    wr(&mut w, o + 0xB4, 0);
    wr(&mut w, o + 0xB8, u32::MAX);
    wf(&mut w, o + 0xAC, unit(r2) * 2.0 + 3.0);
    w
}

fn reset_case(seed: u64, c: &Reset) -> Result<(), TestCaseError> {
    let _count = hw::install_count(vec![c.count]);
    let s = reset_state(seed, c);
    let want = reset_model(&s);
    let after = run("func_80062EC8", misc::func_80062EC8, &s)?;
    same_memory(&after, &want)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// Null and real elements (some placed so that a store before a draw
    /// overwrites the generator's state), random arguments, the generator
    /// seeded or not (from the tick count), and first draws at the ends of
    /// the range.
    #[test]
    fn func_80062EC8(seed: u64, c in reset()) {
        reset_case(seed, &c)?;
    }
}

/// `5 q + 3` with `q = f32(r) / 2^31`: draws where the rounded product and
/// the fused multiply-add give different floats (searched here, exact in
/// f64), so a fused `[o + 0x1C]` shows.
#[test]
fn func_80062EC8_separators() {
    let mut found = 0;
    let mut r = 0x1234_5677u32;
    let mut rng = difftest::Rng::new(0xEC8);
    while found < 24 {
        r = (r.wrapping_add(rng.next_u32() >> 9)) & 0x7FFF_FFFF;
        let q = unit(u64::from(r));
        let plain = q * 5.0 + 3.0;
        let fused = (f64::from(q) * 5.0 + 3.0) as f32;
        if plain == fused {
            continue;
        }
        found += 1;
        let c = Reset { null: false, alias: None, args: [1, 2, 3], seeded: 1, state0: 0, first: Some(r), count: 0 };
        reset_case(found, &c).unwrap_or_else(|e| panic!("{e}"));
    }
}

// ---- func_80063AE0: a pulsing value ----

const PHASE: u32 = 0x800A_5B38;
const PULSE: u32 = 0x800A_5B30;
const DTF: u32 = 0x8012_0BF8;
const KD: u32 = 0x800A_D424;

#[derive(Clone, Debug)]
struct Pulse {
    t0: f32,
    dt: f32,
    /// The ROM's `d`, or a written one.
    d: Option<f32>,
}

fn pulse() -> BoxedStrategy<Pulse> {
    (
        prop_oneof![3 => -10.0f32..10.0, 1 => 0.0f32..7.0, 1 => Just(0.0f32), 1 => Just(-0.0f32)],
        prop_oneof![3 => 0.0f32..0.2, 1 => Just(0.0f32), 1 => Just(-0.0f32), 1 => -1.0f32..1.0],
        prop_oneof![2 => Just(None), 1 => prop_oneof![0.01f32..20.0, -20.0f32..-0.01].prop_map(Some)],
    )
        .prop_map(|(t0, dt, d)| Pulse { t0, dt, d })
        .boxed()
}

fn pulse_state(seed: u64, c: &Pulse) -> State {
    let mut s = state(seed);
    wf(&mut s, PHASE, c.t0);
    wf(&mut s, DTF, c.dt);
    if let Some(d) = c.d {
        wf(&mut s, KD, d);
    }
    s
}

fn pulse_model(s: &State) -> Option<State> {
    let mut w = s.clone();
    let fr = SP_AT - 0x20;
    wr(&mut w, fr + 0x14, s.ctx.gpr[RA] as u32);
    let d = ok(rf(&w, KD))?;
    let p = d + d;
    let mut t = ok(rf(&w, PHASE))? + ok(rf(&w, DTF))?;
    if p < ok(t)? {
        t = t - p;
    }
    wf(&mut w, fr + 0x18, p);
    wf(&mut w, PHASE, t);
    // The callee: t / d, then that times 180 widened and through sin/cos.
    let a = ok(t / d)? * 180.0;
    if !(a.abs() < 1.0e6) {
        return None;
    }
    w.ctx.fpr[12].set_fl(t);
    w.ctx.fpr[14].set_fl(d);
    call_c(&mut w, 0x20, &[], imports::func_8004E034);
    let e = ok(w.ctx.fpr[0].fl())?;
    let q = ok(e / p)?;
    wf(&mut w, PULSE, (f64::from(q) + 0.5) as f32);
    Some(w)
}

fn pulse_case(seed: u64, c: &Pulse) -> Result<bool, TestCaseError> {
    let s = pulse_state(seed, c);
    let Some(want) = pulse_model(&s) else { return Ok(false) };
    let after = run("func_80063AE0", misc::func_80063AE0, &s)?;
    same_memory(&after, &want)?;
    Ok(true)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// Phases inside and past the period, frame times of both signs and
    /// zero, the ROM's `d` and written ones of both signs.
    #[test]
    fn func_80063AE0(seed: u64, c in pulse()) {
        prop_assume!(pulse_case(seed, &c)?);
    }
}

/// The wrap test at its tie: `t = p` exactly (no wrap) and the float above
/// (a wrap to one ulp), `-0` against `p = -0` (`d = -0` is outside the
/// domain: `0 / 0`), and `t` just below `p`; for the ROM's `d` and others.
#[test]
fn func_80063AE0_ties() {
    let rom_d = rom_f(KD);
    let mut n = 0;
    for d in [rom_d, 0.75, 1.5, -2.0, 3.0] {
        let p = d + d;
        for (t0, dt) in [(p, 0.0f32), (p, -0.0), (f32::from_bits(p.to_bits() + 1), 0.0), (f32::from_bits(p.to_bits() - 1), 0.0), (p - 0.5, 0.5), (p - 0.25, 0.25)] {
            let c = Pulse { t0, dt, d: if d == rom_d { None } else { Some(d) } };
            assert!(pulse_case(n, &c).unwrap_or_else(|e| panic!("{e}")), "{c:?}");
            n += 1;
        }
    }
}

// ---- func_80064F1C: an object's timer and fade ----

const DT: u32 = 0x8012_0BF0;

/// Nodes for func_800181BC: a type word at `+0`, the flag words at `+4` /
/// `+8` (random).
const NODES: u32 = 0x8030_8000;

fn node(k: u32) -> u32 {
    NODES + 0x40 * k
}

const POOL_LIST: u32 = 0x8030_A000;
const POOL_DESCS: u32 = 0x8030_A100;
const POOL_ELEMS: u32 = 0x8030_B000;
/// func_8005F31C, a verified callback: `[elem + 0x14] += 1`, `[elem + 0x18]
/// = arg` (see indirect.rs).
const MARK: u32 = 0x8005_F31C;
const SIZE: u32 = 0x200;

fn elem(i: u32) -> u32 {
    POOL_ELEMS + SIZE * i
}

/// One pool of four elements (id 2) with the callback MARK; element `i`
/// flagged (bit 8 of `+6`) by `flagged[i]` (as depth2_80060030.rs).
fn registry(s: &mut State, seed: u64, flagged: [bool; 4]) {
    s.randomise_memory(seed ^ 2, POOL_LIST, 0x100);
    let mut m = s.rdram.mem();
    m.write_u32(0x800A_2170, POOL_LIST);
    m.write_u32(POOL_LIST, POOL_DESCS);
    m.write_u32(POOL_LIST + 4, 0);
    m.write_u32(POOL_DESCS, 2);
    m.write_u32(POOL_DESCS + 8, 4);
    m.write_u32(POOL_DESCS + 0xC, SIZE);
    m.write_u32(POOL_DESCS + 0x10, elem(0));
    m.write_u32(POOL_DESCS + 0x24, MARK);
    for i in 0..4u32 {
        let e = elem(i);
        m.write_u32(e, 2);
        let h = m.read_u16(e + 6);
        m.write_u16(e + 6, if flagged[i as usize] { h | 0x100 } else { h & !0x100 });
    }
}

/// Hide: `func_800181BC(n, 2, -4, 0x10, 3)` under a frame of `frame`.
fn hide(w: &mut State, frame: u32, n: u32) {
    wr(w, SP_AT - frame + 0x10, 3);
    call_c(w, frame, &[(A0, sext(n)), (A1, 2), (A2, (-4i64) as u64), (A3, 0x10)], imports::func_800181BC);
}

#[derive(Clone, Debug)]
struct Fade {
    l: f32,
    d8: f32,
    a8: f32,
    d4: f32,
    t: f64,
    /// 0: an element; 1: `o + 0x68` on the frame time's high word; 2: `o +
    /// 0xD4`, `o + 0xD8` on its two words.
    place: u8,
    /// `[o + 0xA8]` written equal to the new `[o + 0x68]` (or the float
    /// above it).
    tie: u8,
    flags: u32,
    count: i32,
    present: [bool; 5],
    cleared: bool,
    flagged: [bool; 4],
    i: u32,
}

fn timer() -> BoxedStrategy<f32> {
    prop_oneof![4 => -2.0f32..5.0, 1 => Just(0.0f32), 1 => Just(-0.0f32), 1 => Just(f32::from_bits(1)), 1 => Just(1.0f32), 1 => Just(f32::from_bits(0x3F7F_FFFF)), 1 => Just(f32::INFINITY), 1 => Just(f32::NEG_INFINITY), 1 => Just(f32::NAN), 2 => ordinary()].boxed()
}

fn fade() -> BoxedStrategy<Fade> {
    (
        (timer(), timer(), timer(), timer()),
        prop_oneof![3 => 0.0f64..0.2, 1 => Just(0.0f64), 1 => Just(-0.0f64), 1 => Just(1.0f64 / 60.0), 1 => -1.0f64..1.0, 1 => -100.0f64..100.0],
        (prop_oneof![6 => Just(0u8), 1 => Just(1u8), 1 => Just(2u8)], prop_oneof![3 => Just(0u8), 1 => Just(1u8), 1 => Just(2u8)]),
        (prop_oneof![Just(0u32), Just(1u32), any::<u32>()], prop_oneof![0i32..6, Just(-1i32), Just(i32::MIN)], any::<[bool; 5]>(), any::<bool>(), any::<[bool; 4]>(), 0u32..4),
    )
        .prop_map(|((l, d8, a8, d4), t, (place, tie), (flags, count, present, cleared, flagged, i))| Fade { l, d8, a8, d4, t, place, tie, flags, count, present, cleared, flagged, i })
        .boxed()
}

fn fade_obj(c: &Fade) -> u32 {
    match c.place {
        0 => elem(c.i),
        1 => DT - 0x68,
        _ => DT + 4 - 0xD8,
    }
}

fn fade_state(seed: u64, c: &Fade) -> State {
    let mut s = state(seed);
    s.randomise_memory(seed ^ 0xF1C, POOL_ELEMS, 4 * SIZE);
    s.randomise_memory(seed ^ 0xF1D, NODES, 0x200);
    registry(&mut s, seed, c.flagged);
    let o = fade_obj(c);
    wr(&mut s, o + 0x64, c.flags);
    wf(&mut s, o + 0x68, c.l);
    wf(&mut s, o + 0xD8, c.d8);
    wf(&mut s, o + 0xA8, c.a8);
    wf(&mut s, o + 0xD4, c.d4);
    if o == elem(c.i) {
        wr(&mut s, o + 0x70, c.count as u32);
        for k in 0..5u32 {
            wr(&mut s, o + 0xF4 + 4 * k, if c.present[k as usize] { node(k) } else { 0 });
        }
        wr(&mut s, o + 0xF0, if c.cleared { 0x8030_9100 } else { 0 });
    }
    match c.place {
        0 => wd(&mut s, DT, c.t),
        // `T > 0`, so `[o + 0x68]` (its high word) is a positive float.
        1 => wd(&mut s, DT, c.t.abs().max(1.0e-3)),
        // A high word near `c.t`'s and a low word that is the float `d8`.
        _ => {
            let hi = c.t.abs().max(1.0e-3).to_bits() >> 32;
            wd(&mut s, DT, f64::from_bits(hi << 32 | u64::from(c.d8.to_bits())));
        }
    }
    if c.tie != 0 && rf(&s, o + 0x68) > 0.0 {
        let lp = (f64::from(rf(&s, o + 0x68)) - rd(&s, DT)) as f32;
        let a8 = if c.tie == 1 { lp } else { f32::from_bits(lp.to_bits().wrapping_add(1)) };
        wf(&mut s, o + 0xA8, a8);
    }
    s.ctx.gpr[A0] = sext(o);
    s
}

/// `f32(f64(x) + (4 T) / f64(a))`.
fn fade_step(x: f32, t: f64, a: f32) -> Option<f32> {
    let q = okd((4.0 * okd(t)?) / f64::from(ok(a)?))?;
    Some(okd(f64::from(ok(x)?) + q)? as f32)
}

fn fade_model(s: &State) -> Option<State> {
    let mut w = s.clone();
    let o = s.ctx.gpr[A0] as u32;
    saves(&mut w, s, 0x30, &[(0x2C, RA), (0x28, S3), (0x24, S2), (0x20, S1), (0x1C, S0)]);
    let l = rf(&w, o + 0x68);
    if 0.0 < l {
        let d8 = rf(&w, o + 0xD8);
        let lp = okd(f64::from(l) - okd(rd(&w, DT))?)? as f32;
        wf(&mut w, o + 0x68, lp);
        if d8 < 1.0 {
            let v = fade_step(d8, rd(&w, DT), rf(&w, o + 0xA8))?;
            wf(&mut w, o + 0xD8, v);
        }
        let a8 = rf(&w, o + 0xA8);
        if rf(&w, o + 0x68) < a8 {
            let v = fade_step(rf(&w, o + 0xD4), rd(&w, DT), a8)?;
            wf(&mut w, o + 0xD4, v);
        }
        return Some(w);
    }
    let flags = word(&w, o + 0x64);
    wr(&mut w, o + 0x68, 0);
    if flags & 1 != 0 {
        return Some(w);
    }
    (w.ctx.gpr[S3], w.ctx.gpr[S2]) = (sext(o), 0x14);
    for k in 0..5u32 {
        (w.ctx.gpr[S0], w.ctx.gpr[S1]) = (u64::from(4 * k), sext(o + 4 * k));
        let n = word(&w, o + 0xF4 + 4 * k);
        if n != 0 {
            hide(&mut w, 0x30, n);
        }
    }
    (w.ctx.gpr[S0], w.ctx.gpr[S1]) = (0x14, sext(o + 0x14));
    call_c(&mut w, 0x30, &[(A0, sext(o))], imports::func_80064E90);
    Some(w)
}

fn fade_case(seed: u64, c: &Fade) -> Result<bool, TestCaseError> {
    let s = fade_state(seed, c);
    let o = fade_obj(c);
    // An aliased object takes the positive path only (its slots aren't
    // nodes).
    if o != elem(c.i) && !(0.0 < rf(&s, o + 0x68)) {
        return Ok(false);
    }
    let Some(want) = fade_model(&s) else { return Ok(false) };
    let after = run("func_80064F1C", misc::func_80064F1C, &s)?;
    same_memory(&after, &want)?;
    Ok(true)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(768))]

    /// Timers at and around 0 (both zeros, the smallest positive float),
    /// infinities and NaNs where only compared, fades at and below 1.0,
    /// `[o + 0xA8]` tied to the new timer, frame times of both signs and
    /// zero, objects over the frame time's words, and on the other path
    /// the flag bit, slots present or not, counts for the callee.
    #[test]
    fn func_80064F1C(seed: u64, c in fade()) {
        prop_assume!(fade_case(seed, &c)?);
    }
}

// ---- func_8005B810: the start lights ----

/// The word choosing ROM colours (nonzero) or random ones.
const FIXED: u32 = 0x800A_26F4;
/// The nine colour floats (three per lamp).
const COLOURS: u32 = 0x800A_CFD0;
/// Records 0xA6..0xA8 (`RECORDS + 0x20 id`).
const LAMP_RECORDS: u32 = 0x800D_2190 + 0x20 * 0xA6;
/// The sound slots func_80008760 searches, its two volume bytes and flag
/// word, and the frame counter.
const SOUND_SLOTS: u32 = 0x800D_2038;
const SOUND_BYTES: u32 = 0x8011_3684;
const FRAMES: u32 = 0x8012_0BE8;
const ARENA: u32 = 0x8031_0000;

/// The C's `trunc.w.s` (`cvttss2si`): `0x80000000` for NaN and out of
/// range.
fn trunc(x: f32) -> u32 {
    if x.is_nan() || x >= 2_147_483_648.0 || x < -2_147_483_648.0 {
        0x8000_0000
    } else {
        x as i32 as u32
    }
}

#[derive(Clone, Debug)]
enum Node {
    Null,
    /// Type 0x3064: children; each a byte block or none (`None`), or a block
    /// at `o - 0x1A` (`Some(true)`: its bytes 2..5 land on `o + 8..o + 0xB`).
    Leaf(Vec<Option<bool>>),
    /// A type with bit 14 and leaf children.
    Group(u32, Vec<Vec<Option<bool>>>),
    /// Any other type.
    Other(u32),
}

fn kids() -> BoxedStrategy<Vec<Option<bool>>> {
    prop::collection::vec(prop_oneof![1 => Just(None), 4 => Just(Some(false))], 0..3).boxed()
}

fn tree_node() -> BoxedStrategy<Node> {
    prop_oneof![
        1 => Just(Node::Null),
        4 => kids().prop_map(Node::Leaf),
        1 => (any::<u32>(), prop::collection::vec(kids(), 0..3)).prop_map(|(t, k)| Node::Group(if (t | 0x4000) == 0x3064 { 0x4064 } else { t | 0x4000 }, k)),
        1 => any::<u32>().prop_filter("not a group or leaf", |t| t & 0x4000 == 0 && *t != 0x3064).prop_map(Node::Other),
    ]
    .boxed()
}

fn alloc(next: &mut u32, k: u32) -> u32 {
    let a = *next;
    *next += (k + 0xF) & !0xF;
    a
}

/// A 0x3064 node with its children laid out from `*next`.
fn lay_leaf(s: &mut State, ks: &[Option<bool>], o: u32, next: &mut u32) -> u32 {
    let n = alloc(next, 0x20);
    let arr = alloc(next, 4 * ks.len() as u32 + 4);
    wr(s, n, 0x3064);
    wr(s, n + 0x14, ks.len() as u32);
    wr(s, n + 0x18, arr);
    for (i, k) in ks.iter().enumerate() {
        let c = alloc(next, 0x10);
        let p = alloc(next, 0x10);
        wr(s, arr + 4 * i as u32, c);
        wr(s, c, p);
        let q = match k {
            None => 0,
            Some(false) => alloc(next, 0x30),
            Some(true) => o - 0x1A,
        };
        wr(s, p + 0xC, q);
    }
    n
}

/// Lays a node out from `*next` (over random contents); returns its
/// address.
fn lay(s: &mut State, n: &Node, o: u32, next: &mut u32) -> u32 {
    match n {
        Node::Null => 0,
        Node::Other(t) => {
            let a = alloc(next, 0x20);
            wr(s, a, *t);
            a
        }
        Node::Leaf(ks) => lay_leaf(s, ks, o, next),
        Node::Group(t, kk) => {
            let a = alloc(next, 0x20);
            let arr = alloc(next, 4 * kk.len() as u32 + 4);
            wr(s, a, *t);
            wr(s, a + 0x14, kk.len() as u32);
            wr(s, a + 0x18, arr);
            for (i, ks) in kk.iter().enumerate() {
                let c = lay_leaf(s, ks, o, next);
                wr(s, arr + 4 * i as u32, c);
            }
            a
        }
    }
}

#[derive(Clone, Debug)]
struct Lights {
    mode: u32,
    t: f32,
    fixed: u32,
    /// Colour floats written over the ROM's (`None`: the ROM's).
    colours: Option<[f32; 9]>,
    /// Four nodes; the seven slots `o + 0x10..0x28` pick one each (or
    /// null), so slots share nodes.
    nodes: [Node; 4],
    slots: [u8; 7],
    /// `[o + 0x28]`'s first leaf block over `o + 6..o + 0xB`.
    alias: bool,
    seeded: u8,
    state0: u32,
    first: Option<u32>,
    count: u32,
}

fn lamp_time() -> BoxedStrategy<f32> {
    let edges = prop_oneof![Just(0.0f32), Just(-0.0f32), Just(1.0f32), Just(2.0f32), Just(3.0f32), Just(2.5f32)];
    prop_oneof![
        6 => -0.5f32..3.5,
        2 => edges.clone(),
        2 => (edges, any::<bool>()).prop_map(|(e, up)| if e == 0.0 { if up { f32::from_bits(1) } else { -f32::from_bits(1) } } else if up { f32::from_bits(e.to_bits() + 1) } else { f32::from_bits(e.to_bits() - 1) }),
        1 => prop_oneof![Just(f32::NAN), Just(f32::INFINITY), Just(f32::NEG_INFINITY), any::<f32>()],
    ]
    .boxed()
}

fn colour() -> BoxedStrategy<f32> {
    prop_oneof![4 => 0.0f32..256.0, 1 => -300.0f32..300.0, 1 => Just(255.999f32), 1 => any::<f32>()].boxed()
}

fn lights() -> BoxedStrategy<Lights> {
    (
        (prop_oneof![4 => Just(0u32), 2 => Just(1u32), 2 => Just(3u32), 1 => any::<u32>()], any::<u32>(), lamp_time()),
        (prop_oneof![Just(0u32), Just(1u32), any::<u32>()], prop_oneof![3 => Just(None), 1 => prop::array::uniform9(colour()).prop_map(Some)]),
        (prop::array::uniform4(tree_node()), prop::array::uniform7(0u8..6), prop_oneof![5 => Just(false), 1 => Just(true)]),
        (prop_oneof![Just(0u8), Just(1u8), any::<u8>()], any::<u32>(), prop_oneof![3 => Just(None), 1 => prop_oneof![Just(0u32), Just(0x7FFF_FFFFu32), Just(0x7FFF_FFC0u32), any::<u32>().prop_map(|v| v >> 1)].prop_map(Some)], any::<u32>()),
    )
        .prop_map(|((mode, high, t), (fixed, colours), (nodes, slots, alias), (seeded, state0, first, count))| Lights {
            mode: (high & !0xF) | (mode & 0xF),
            t,
            fixed,
            colours,
            nodes,
            slots,
            alias,
            seeded,
            state0,
            first,
            count,
        })
        .boxed()
}

fn lights_state(seed: u64, c: &Lights) -> State {
    let mut s = state(seed);
    let o = O;
    s.randomise_memory(seed ^ 0xB810, o - 0x40, 0x100);
    s.randomise_memory(seed ^ 0xB811, ARENA, 0x2000);
    s.randomise_memory(seed ^ 0xB812, LAMP_RECORDS - 0x10, 0x80);
    s.randomise_memory(seed ^ 0xB813, SOUND_SLOTS, 0x100);
    s.randomise_memory(seed ^ 0xB814, SOUND_BYTES, 0x10);
    s.randomise_memory(seed ^ 0xB815, FRAMES, 4);
    // The word after the colour switch (0 in the ROM), so a re-read from
    // the wrong place shows.
    s.randomise_memory(seed ^ 0xB816, FIXED + 4, 4);
    wr(&mut s, o + 8, c.mode);
    wf(&mut s, o + 0xC, c.t);
    wr(&mut s, FIXED, c.fixed);
    if let Some(cs) = c.colours {
        for (k, v) in cs.iter().enumerate() {
            wf(&mut s, COLOURS + 4 * k as u32, *v);
        }
    }
    let mut next = ARENA;
    let addrs: Vec<u32> = c.nodes.iter().map(|n| lay(&mut s, n, o, &mut next)).collect();
    for (k, &p) in c.slots.iter().enumerate() {
        wr(&mut s, o + 0x10 + 4 * k as u32, if p < 4 { addrs[p as usize] } else { 0 });
    }
    if c.alias {
        let a = lay(&mut s, &Node::Leaf(vec![Some(true), Some(false)]), o, &mut next);
        wr(&mut s, o + 0x28, a);
    }
    s.rdram.mem().write_u8(SEEDED, c.seeded);
    wr(&mut s, RSTATE, c.state0);
    force_rng(&mut s, c.first);
    s.ctx.gpr[A0] = sext(o);
    s
}

#[derive(Default, Debug)]
struct LightsSeen {
    window: [usize; 3],
    random: usize,
    sound: usize,
    chain: [usize; 4],
    mode1: usize,
    mode3: usize,
}

/// func_8000EA4C(n, -1, -1, c, d, e, f) under the frame.
fn bytes(w: &mut State, n: u32, c: u32, rest: [u32; 3]) {
    let fr = SP_AT - 0x60;
    for (k, v) in rest.iter().enumerate() {
        wr(w, fr + 0x10 + 4 * k as u32, *v);
    }
    call_c(w, 0x60, &[(A0, sext(n)), (A1, u64::MAX), (A2, u64::MAX), (A3, sext(c))], imports::func_8000EA4C);
}

fn lights_model(s: &State) -> (State, LightsSeen) {
    let mut w = s.clone();
    let mut seen = LightsSeen::default();
    let fr = SP_AT - 0x60;
    let o = s.ctx.gpr[A0] as u32;
    saves(&mut w, s, 0x60, &[(0x28, S0), (0x2C, RA)]);
    w.ctx.gpr[S0] = s.ctx.gpr[A0];
    for id in [0xA6u64, 0xA7, 0xA8] {
        call_c(&mut w, 0x60, &[(A0, id), (A1, 0)], imports::func_8000A920);
    }
    let mut mode = word(&w, o + 8) & 0xF;
    if mode == 0 {
        let t = rf(&w, o + 0xC);
        let window = if 2.0 < t && t < 3.0 {
            Some((0xA8u64, t - 2.0, 0usize, 0x100u32, 0u32))
        } else if 1.0 < t && t < 2.0 {
            Some((0xA7, t - 1.0, 1, 0x200, 0x80))
        } else if 0.0 < t && t < 1.0 {
            Some((0xA6, t, 2, 0x400, 0xFF))
        } else {
            None
        };
        if let Some((id, u, k, bit, v)) = window {
            seen.window[k] += 1;
            wf(&mut w, fr + 0x3C, u);
            let mut fixed = word(&w, FIXED);
            let mut rgb = [0u32; 3];
            for (c, x) in rgb.iter_mut().enumerate() {
                if fixed != 0 {
                    *x = trunc(rf(&w, COLOURS + 12 * k as u32 + 4 * c as u32));
                } else {
                    seen.random += 1;
                    let r = call_c(&mut w, 0x60, &[], imports::func_80082BE0);
                    *x = trunc(unit(r) * 255.0);
                    fixed = word(&w, FIXED);
                }
                wr(&mut w, fr + 0x38 - 4 * c as u32, *x);
            }
            call_c(&mut w, 0x60, &[(A0, id), (A1, 1)], imports::func_8000A920);
            call_c(&mut w, 0x60, &[(A0, id), (A1, 0xA0), (A2, 0x64)], imports::func_8000AA04);
            let uu = sext((u + u).to_bits());
            call_c(&mut w, 0x60, &[(A0, id), (A1, uu), (A2, uu)], imports::func_8000AAC0);
            wr(&mut w, fr + 0x10, trunc(u * 254.0));
            call_c(&mut w, 0x60, &[(A0, id), (A1, u64::from(rgb[0] & 0xFF)), (A2, u64::from(rgb[1] & 0xFF)), (A3, u64::from(rgb[2] & 0xFF))], imports::func_8000AB24);
            let n = word(&w, o + 0x28);
            bytes(&mut w, n, 0xFF, [v, 0, 0xFF]);
            if word(&w, o + 8) & bit != 0 {
                seen.sound += 1;
                wr(&mut w, fr + 0x10, 0);
                call_c(&mut w, 0x60, &[(A0, 0x59), (A1, 7), (A2, sext(0x3E80_0000)), (A3, sext(0x3F80_0000))], imports::func_80008B14);
                let x = word(&w, o + 8);
                wr(&mut w, o + 8, x & !bit);
            }
        }
        let t = rf(&w, o + 0xC);
        if 2.5 < t {
            seen.chain[0] += 1;
            for k in 0..6u32 {
                let n = word(&w, o + 0x10 + 4 * k);
                bytes(&mut w, n, 0xFF, [0, 0, u32::MAX]);
            }
        } else if 2.0 < t {
            seen.chain[1] += 1;
            for k in 0..6u32 {
                let n = word(&w, o + 0x10 + 4 * k);
                bytes(&mut w, n, 0, [0, 0, u32::MAX]);
            }
        } else if 1.0 < t {
            seen.chain[2] += 1;
            for off in [0x10u32, 0x24] {
                let n = word(&w, o + off);
                bytes(&mut w, n, 0xFF, [0, 0, u32::MAX]);
            }
        } else {
            seen.chain[3] += 1;
            for off in [0x14u32, 0x20] {
                let n = word(&w, o + off);
                bytes(&mut w, n, 0xFF, [0xFF, 0, u32::MAX]);
            }
        }
        mode = word(&w, o + 8) & 0xF;
    }
    if mode == 1 {
        seen.mode1 += 1;
        let r = call_c(&mut w, 0x60, &[], imports::func_80082BE0);
        let v = trunc(unit(r) * 127.0 + 128.0);
        let n = word(&w, o + 0x28);
        bytes(&mut w, n, 0, [0xFF, 0, v]);
        mode = word(&w, o + 8) & 0xF;
    }
    if mode == 3 {
        seen.mode3 += 1;
        let n = word(&w, o + 0x28);
        bytes(&mut w, n, 0, [0xFF, 0, 0]);
    }
    (w, seen)
}

fn lights_case(seed: u64, c: &Lights) -> Result<LightsSeen, TestCaseError> {
    let _count = hw::install_count(vec![c.count]);
    let s = lights_state(seed, c);
    let (want, seen) = lights_model(&s);
    let after = run("func_8005B810", misc::func_8005B810, &s)?;
    same_memory(&after, &want)?;
    Ok(seen)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(768))]

    /// Every mode the code tests (and others, with random high bits), times
    /// in and around the three windows and the chain's thresholds (the
    /// edges and the floats next to them, NaN, infinities), ROM colours or
    /// random ones, written colour floats (out of range too), node trees
    /// shared between slots, `[o + 0x28]`'s block over the mode word.
    #[test]
    fn func_8005B810(seed: u64, c in lights()) {
        lights_case(seed, &c)?;
    }
}

/// Coverage of the random cases, and mode 1's draw rewriting the mode to 3
/// through `[o + 0x28]`'s block (the re-read mode then draws once more).
#[test]
fn func_8005B810_cases() {
    let mut runner = proptest::test_runner::TestRunner::deterministic();
    let mut total = LightsSeen::default();
    for n in 0..400u64 {
        let c = lights().new_tree(&mut runner).unwrap().current();
        let seen = lights_case(n, &c).unwrap_or_else(|e| panic!("{e}"));
        for k in 0..3 {
            total.window[k] += seen.window[k];
        }
        for k in 0..4 {
            total.chain[k] += seen.chain[k];
        }
        total.random += seen.random;
        total.sound += seen.sound;
        total.mode1 += seen.mode1;
        total.mode3 += seen.mode3;
    }
    assert!(total.window.iter().all(|&k| k >= 10) && total.chain.iter().all(|&k| k >= 10), "{total:?}");
    assert!(total.random >= 30 && total.sound >= 10 && total.mode1 >= 20 && total.mode3 >= 20, "{total:?}");
    // A draw whose value has low nibble 3: written over the mode, it makes
    // the mode-3 call happen after mode 1.
    let mut found = 0u64;
    let mut r = 0x0123_4567u32;
    while found < 4 {
        r = r.wrapping_mul(MUL).wrapping_add(0x3039) & 0x7FFF_FFFF;
        if trunc(unit(u64::from(r)) * 127.0 + 128.0) & 0xF != 3 {
            continue;
        }
        found += 1;
        let c = Lights {
            mode: 1,
            t: 0.5,
            fixed: 0,
            colours: None,
            nodes: [Node::Null, Node::Null, Node::Null, Node::Null],
            slots: [4; 7],
            alias: true,
            seeded: 1,
            state0: 0,
            first: Some(r),
            count: 0,
        };
        let seen = lights_case(found, &c).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!((seen.mode1, seen.mode3), (1, 1));
    }
}

/// `trunc(q * 127 + 128)`: draws where the rounded product and the fused
/// multiply-add truncate to different integers (the exact product just
/// below `n - 128 - 2^-17`, so the rounded sum is a tie that rounds up to
/// `n`). Searched here near each `(n - 128) / 127` (exact in f64); the
/// value is written by `[o + 0x28]`'s block.
#[test]
fn func_8005B810_separators() {
    let mut found = 0;
    for n in 129..256u32 {
        let q0 = ((n - 128) as f64 / 127.0) as f32;
        for d in -64i32..64 {
            let q = f32::from_bits((q0.to_bits() as i32 + d) as u32);
            let r = (f64::from(q) * 2_147_483_648.0) as u32;
            if r > 0x7FFF_FFFF || unit(u64::from(r)) != q {
                continue;
            }
            let plain = trunc(q * 127.0 + 128.0);
            let fused = trunc((f64::from(q) * 127.0 + 128.0) as f32);
            if plain == fused {
                continue;
            }
            found += 1;
            let c = Lights {
                mode: 1,
                t: 0.5,
                fixed: 0,
                colours: None,
                nodes: [Node::Leaf(vec![Some(false)]), Node::Null, Node::Null, Node::Null],
                slots: [4, 4, 4, 4, 4, 4, 0],
                alias: false,
                seeded: 1,
                state0: 0,
                first: Some(r),
                count: 0,
            };
            lights_case(u64::from(n), &c).unwrap_or_else(|e| panic!("{e}"));
        }
    }
    assert!(found >= 8, "{found} separators");
}
