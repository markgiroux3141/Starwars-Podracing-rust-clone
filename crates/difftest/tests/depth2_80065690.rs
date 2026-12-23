//! Depth 2 at 0x80065690..0x80068D04 (game::misc): an element's message
//! handler, starting a smoke puff, two angles between vectors, steering a
//! pod's velocity. Recompiled C vs Rust with the callees as C. The models
//! replay the callees' C on a copy of the state in the same order with the
//! same arguments (and the s registers the port holds at each call),
//! adding the functions' own stores; whole RDRAM is compared.

// Tests are named after the functions (func_80065690), capitals included.
#![allow(non_snake_case)]

use difftest::rom::baserom;
use difftest::{compare, State};
use game::imports;
use game::recomp::{reg::*, RecompFn};
use game::misc;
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

fn state(seed: u64) -> State {
    let mut s = State::new();
    s.randomise_registers(seed);
    s.ctx.gpr[SP] = sext(SP_AT);
    load_data(&mut s);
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
    wr(s, a, (v.to_bits() >> 32) as u32);
    wr(s, a + 4, v.to_bits() as u32);
}

fn rd(s: &State, a: u32) -> f64 {
    f64::from_bits(u64::from(word(s, a)) << 32 | u64::from(word(s, a + 4)))
}

fn v3(s: &State, a: u32) -> [f32; 3] {
    [0, 1, 2].map(|k| rf(s, a + 4 * k))
}

fn put3(s: &mut State, a: u32, v: [f32; 3]) {
    for (k, x) in v.iter().enumerate() {
        wf(s, a + 4 * k as u32, *x);
    }
}

fn bits(x: f32) -> u64 {
    sext(x.to_bits())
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
fn sub(a: f32, b: f32) -> Option<f32> {
    Some(ok(a)? - ok(b)?)
}
fn neg(a: f32) -> Option<f32> {
    Some(-ok(a)?)
}
fn div(a: f32, b: f32) -> Option<f32> {
    Some(ok(a)? / ok(b)?)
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

fn mul(a: f32, b: f32) -> Option<f32> {
    Some(ok(a)? * ok(b)?)
}
fn add(a: f32, b: f32) -> Option<f32> {
    Some(ok(a)? + ok(b)?)
}

// ---- pools: a registry with one descriptor ----

const POOL_LIST: u32 = 0x8031_0000;
const POOL_DESC: u32 = 0x8031_0100;
const POOL_ELEMS: u32 = 0x8031_1000;
/// func_8005F31C, a verified callback: `[elem + 0x14] += 1`, `[elem + 0x18]
/// = arg` (see indirect.rs).
const MARK: u32 = 0x8005_F31C;
const ELEM_SIZE: u32 = 0x100;

/// The registry at `[0x800A2170]` holding one pool of `count` elements with
/// the id `id` and `callback`; `flagged[k]` sets bit 8 of element `k`'s
/// halfword `+6`; every element's id is `id`.
fn one_pool(s: &mut State, id: u32, callback: u32, count: u32, flagged: &[bool]) {
    s.randomise_memory(0x7001, POOL_LIST, 0x200);
    wr(s, 0x800A_2170, POOL_LIST);
    wr(s, POOL_LIST, POOL_DESC);
    wr(s, POOL_LIST + 4, 0);
    wr(s, POOL_DESC, id);
    wr(s, POOL_DESC + 8, count);
    wr(s, POOL_DESC + 0xC, ELEM_SIZE);
    wr(s, POOL_DESC + 0x10, POOL_ELEMS);
    wr(s, POOL_DESC + 0x24, callback);
    for (k, f) in flagged.iter().enumerate() {
        let e = POOL_ELEMS + ELEM_SIZE * k as u32;
        wr(s, e, id);
        let h = half(s, e + 6);
        wh(s, e + 6, if *f { h | 0x100 } else { h & !0x100 });
    }
}

// ---- func_80065690: an element's messages ----

const ALOC: u32 = 0x416C_6F63;
const FREE: u32 = 0x4672_6565;
const LOAD: u32 = 0x4C6F_6164;
const RSET: u32 = 0x5253_6574;
const NODE_TABLE: u32 = 0x8032_0000;
const NODES: u32 = 0x8033_0000;
const MSG: u32 = 0x8030_0800;

fn messages_model(s: &State) -> State {
    let mut w = s.clone();
    let fr = SP_AT - 0x40;
    saves(&mut w, s, 0x40, &[(0x3C, RA), (0x38, S5), (0x34, S4), (0x30, S3), (0x2C, S2), (0x28, S1), (0x24, S0), (0x48, A2)]);
    save_fpr(&mut w, s, fr + 0x18, 20);
    let e = s.ctx.gpr[A0] as u32;
    let msg = word(&w, s.ctx.gpr[A1] as u32);
    let mut v0 = 1;
    if msg == ALOC {
        for off in [0x60, 0x64, 0xF0, 0x68] {
            wr(&mut w, e + off, 0);
        }
        for i in 0..5u32 {
            let h = half(&w, e + 4) as i16 as i32;
            let table = word(&w, 0x8011_C840);
            let n = word(&w, table.wrapping_add((4 * (5 * h)) as u32).wrapping_add(4 * i));
            wr(&mut w, e + 0xF4 + 4 * i, n);
            if n != 0 {
                wr(&mut w, fr + 0x10, 3);
                let held = [(S0, sext(e + 4 * i)), (S1, u64::from(i)), (S2, u64::from(4 * i)), (S3, 5), (S4, sext(e)), (S5, sext(0x8011_C840))];
                w.ctx.fpr[20].set_u32l(0);
                let mut regs = held.to_vec();
                regs.extend([(A0, sext(n)), (A1, 2), (A2, (-4i64) as u64), (A3, 0x10)]);
                call_c(&mut w, 0x40, &regs, imports::func_800181BC);
            }
            wr(&mut w, e + 0xDC + 4 * i, 0);
        }
    } else if msg == FREE {
        for off in [0xF4, 0xFC, 0x100, 0x104, 0xF8] {
            wr(&mut w, e + off, 0);
        }
    } else if msg == LOAD || msg == RSET {
        call_c(&mut w, 0x40, &[(A0, sext(e)), (S4, sext(e)), (S1, 1)], imports::func_8003FD7C);
        wr(&mut w, e + 0xF0, 0);
    } else {
        v0 = 0;
    }
    w.ctx.gpr[V0] = v0;
    w
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(384))]

    /// The four messages and others, node table rows (negative indices
    /// too) with null and non-null nodes, the element flagged or not for
    /// "Load"/"RSet" (in a pool with the MARK callback).
    #[test]
    fn func_80065690(seed: u64, msg in prop_oneof![Just(ALOC), Just(FREE), Just(LOAD), Just(RSET), Just(ALOC ^ 1), Just(RSET ^ 0x100), any::<u32>()],
                     h in -3i16..6, nodes in prop::array::uniform5(prop_oneof![1 => Just(None), 2 => (0u32..8).prop_map(Some)]),
                     flagged: bool, junk: u32) {
        let mut s = state(seed);
        let e = POOL_ELEMS;
        one_pool(&mut s, 0x5A, MARK, 1, &[flagged]);
        s.randomise_memory(seed ^ 0x5690, e + 8, 0xF8);
        wh(&mut s, e + 4, h as u16);
        s.randomise_memory(seed ^ 0x5691, NODES, 0x100);
        let table = NODE_TABLE + 0x100;
        wr(&mut s, 0x8011_C840, table);
        for (i, n) in nodes.iter().enumerate() {
            let at = table.wrapping_add((4 * (5 * h as i32)) as u32) + 4 * i as u32;
            wr(&mut s, at, n.map_or(0, |k| NODES + 0x20 * k));
        }
        wr(&mut s, MSG, msg);
        (s.ctx.gpr[A0], s.ctx.gpr[A1], s.ctx.gpr[A2]) = (sext(e), sext(MSG), sext(junk));
        let want = messages_model(&s);
        let after = run("func_80065690", misc::func_80065690, &s)?;
        prop_assert_eq!(after.ctx.gpr[V0], want.ctx.gpr[V0]);
        same_memory(&after, &want)?;
    }
}

// ---- func_80065810: a smoke puff ----

const SMOK: u32 = 0x536D_6F6B;
const VEC: u32 = 0x8030_0900;

fn smoke_model(s: &State) -> Option<State> {
    let mut w = s.clone();
    let fr = SP_AT - 0x38;
    saves(&mut w, s, 0x38, &[(0x34, RA), (0x30, S0), (0x38, A0), (0x3C, A1), (0x44, A3)]);
    save_fpr(&mut w, s, fr + 0x28, 22);
    save_fpr(&mut w, s, fr + 0x20, 20);
    let e = call_c(&mut w, 0x38, &[(A0, sext(SMOK))], imports::func_8003FBD4) as u32;
    if e == 0 {
        w.ctx.gpr[V0] = 0;
        return Some(w);
    }
    let kind = word(&w, SP_AT);
    let sv = rf(&w, SP_AT + 0x10);
    let c = s.ctx.gpr[A2] as u32;
    wr(&mut w, e + 0x60, kind);
    wr(&mut w, e + 0x68, c);
    let b = word(&w, SP_AT + 4);
    wr(&mut w, e + 0x64, b);
    let held = [(S0, sext(e))];
    w.ctx.fpr[20].set_fl(sv);
    w.ctx.fpr[22].set_u32l(c);
    call_c(&mut w, 0x38, &[held[0], (A0, sext(e + 0x20)), (A1, bits(sv)), (A2, bits(sv)), (A3, bits(sv))], imports::func_80017520);
    let p = sext(word(&w, SP_AT + 0xC));
    call_c(&mut w, 0x38, &[held[0], (A0, sext(e + 0x50)), (A1, p)], imports::func_80015288);
    let kind = word(&w, SP_AT);
    let (vel, k_at, eighty_at, three, a4) = match kind {
        2 | 3 => {
            if sv.is_nan() {
                return None;
            }
            ([0.0, 0.0, (10.0 * f64::from(sv)) as f32], 0x800A_D470, 0x800A_D474, 5.0f32, 0.0f32)
        }
        6 | 8 => {
            if sv.is_nan() {
                return None;
            }
            let y = (5.0f64 * -2.0 * f64::from(sv)) as f32;
            let (k_at, eighty_at, a4) = if kind == 6 { (0x800A_D468, 0x800A_D46C, 0.0) } else { (0x800A_D478, 0x800A_D47C, 0.5) };
            ([0.0, y, 0.0], k_at, eighty_at, 3.0, a4)
        }
        _ => {
            w.ctx.gpr[V0] = sext(e);
            return Some(w);
        }
    };
    wr(&mut w, e + 0x70, 5);
    w.ctx.fpr[22].set_u32l(0);
    call_c(&mut w, 0x38, &[held[0], (A0, sext(e + 0x74)), (A1, bits(vel[0])), (A2, bits(vel[1])), (A3, bits(vel[2]))], imports::func_80015268);
    let fields = [(0x88, sv), (0x8C, mul(sv, three)?), (0x90, mul(sv, 10.0)?), (0x94, mul(sv, 5.0)?), (0x98, 360.0), (0x9C, -9.0)];
    for (off, v) in fields {
        wf(&mut w, e + off, v);
    }
    let k = word(&w, k_at);
    wr(&mut w, e + 0xA0, k);
    for (off, v) in [(0xA4, a4), (0xA8, 3.0), (0xAC, 1.0), (0xB0, 0.5)] {
        wf(&mut w, e + off, v);
    }
    wf(&mut w, fr + 0x10, 1.0);
    call_c(&mut w, 0x38, &[held[0], (A0, sext(e + 0xB4)), (A1, bits(1.0)), (A2, bits(1.0)), (A3, bits(1.0))], imports::func_80016D78);
    wf(&mut w, fr + 0x10, 1.0);
    call_c(&mut w, 0x38, &[held[0], (A0, sext(e + 0xC4)), (A1, 0), (A2, 0), (A3, 0)], imports::func_80016D78);
    let k2 = word(&w, eighty_at);
    wr(&mut w, e + 0x80, k2);
    wf(&mut w, e + 0x84, 0.5);
    wr(&mut w, e + 0xD4, 0);
    wr(&mut w, e + 0xD8, 0);
    w.ctx.gpr[V0] = sext(e);
    Some(w)
}

fn smoke_case(seed: u64, kind: u32, s_arg: f32, c: u32, callback: bool, flagged: [bool; 3], consts: Option<[u32; 6]>) -> Result<(), TestCaseError> {
    let mut s = state(seed);
    one_pool(&mut s, SMOK, if callback { MARK } else { 0 }, 3, &flagged);
    s.randomise_memory(seed ^ 0x5810, POOL_ELEMS + 8, 3 * ELEM_SIZE - 8);
    for (k, f) in flagged.iter().enumerate() {
        let e = POOL_ELEMS + ELEM_SIZE * k as u32;
        wr(&mut s, e, SMOK);
        let h = half(&s, e + 6);
        wh(&mut s, e + 6, if *f { h | 0x100 } else { h & !0x100 });
    }
    if let Some(cs) = consts {
        for (k, v) in cs.iter().enumerate() {
            wr(&mut s, 0x800A_D468 + 4 * k as u32, *v);
        }
    }
    put3(&mut s, VEC, [1.5, -2.0, 3.25]);
    wf(&mut s, SP_AT + 0x10, s_arg);
    (s.ctx.gpr[A0], s.ctx.gpr[A1], s.ctx.gpr[A2], s.ctx.gpr[A3]) = (u64::from(kind), sext(seed as u32), sext(c), sext(VEC));
    let want = smoke_model(&s);
    prop_assume!(want.is_some());
    let want = want.unwrap();
    let after = run("func_80065810", misc::func_80065810, &s)?;
    prop_assert_eq!(after.ctx.gpr[V0], want.ctx.gpr[V0]);
    same_memory(&after, &want)?;
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(384))]

    /// Every kind around the four handled ones, free or no element, scales
    /// of all kinds, the six ROM constants perturbed.
    #[test]
    fn func_80065810(seed: u64, kind in prop_oneof![Just(2u32), Just(3), Just(6), Just(8), 0u32..10, any::<u32>()],
                     s_arg in prop_oneof![fin(), any::<u32>().prop_map(f32::from_bits).prop_filter("not NaN", |x| !x.is_nan())],
                     c: u32, callback in prop_oneof![4 => Just(true), 1 => Just(false)], flagged: [bool; 3],
                     consts in prop::option::of(any::<[u32; 6]>())) {
        smoke_case(seed, kind, s_arg, c, callback, flagged, consts)?;
    }
}

/// Edge scales: signed zeros, the largest float (`10 s` overflows to
/// infinity in the narrowing), the smallest normal, and a subnormal.
#[test]
fn func_80065810_cases() {
    for (i, &sv) in [0.0f32, -0.0, f32::MAX, -f32::MAX, f32::MIN_POSITIVE, f32::from_bits(3), 1.0e37].iter().enumerate() {
        for kind in [2u32, 3, 6, 8] {
            smoke_case(0x5810 + i as u64, kind, sv, 0x3F80_0000, true, [false, true, true], None).unwrap_or_else(|e| panic!("{i} {kind}: {e}"));
        }
    }
}

// ---- func_80065CD0: two angles ----

const VA: u32 = 0x8030_0000;
const VB: u32 = 0x8030_0010;
const VC: u32 = 0x8030_0020;
const OUT: u32 = 0x8030_0030;
const ANGLE_K: u32 = 0x800A_D480;

fn acos(w: &mut State, frame: u32, held: &[(usize, u64)], x: f32) -> f32 {
    w.ctx.fpr[12].set_fl(x);
    call_c(w, frame, held, imports::func_80014F2C);
    w.ctx.fpr[0].fl()
}

fn angles_model(s: &State) -> Option<State> {
    let mut w = s.clone();
    let fr = SP_AT - 0x48;
    saves(&mut w, s, 0x48, &[(0x1C, RA), (0x18, S1), (0x14, S0), (0x4C, A1), (0x50, A2)]);
    let [a, b, c, out] = [A0, A1, A2, A3].map(|r| s.ctx.gpr[r] as u32);
    let held = [(S0, sext(a)), (S1, sext(out))];
    wf(&mut w, out, 0.0);
    wf(&mut w, out + 8, 0.0);
    let (av, cv) = (v3(&w, a), v3(&w, c));
    // c.z a.z + (a.x c.x + a.y c.y)
    let x = add(mul(cv[2], av[2])?, add(mul(av[0], cv[0])?, mul(av[1], cv[1])?)?)?;
    let t = acos(&mut w, 0x48, &held, x);
    wf(&mut w, out + 4, add(t, -90.0)?);
    call_c(&mut w, 0x48, &[held[0], held[1], (A0, sext(fr + 0x30)), (A1, sext(c)), (A2, sext(a))], imports::func_80015538);
    call_c(&mut w, 0x48, &[held[0], held[1], (A0, sext(fr + 0x24)), (A1, sext(b)), (A2, sext(fr + 0x30))], imports::func_80015538);
    let e = v3(&w, fr + 0x30);
    if e.iter().any(|v| v.is_nan()) {
        return None;
    }
    call_c(&mut w, 0x48, &[held[0], held[1], (A0, sext(fr + 0x30))], imports::func_800153C0);
    let l = w.ctx.fpr[0].fl();
    if rf(&w, ANGLE_K) < l {
        let bv = v3(&w, b);
        // b.z E.z + (E.x b.x + E.y b.y)
        let q = add(mul(bv[2], e[2])?, add(mul(e[0], bv[0])?, mul(e[1], bv[1])?)?)?;
        let t = acos(&mut w, 0x48, &held, ok(div(q, l)?)?);
        let gv = v3(&w, fr + 0x24);
        let av = v3(&w, a);
        // a.z G.z + (G.x a.x + G.y a.y)
        let side = add(mul(av[2], gv[2])?, add(mul(gv[0], av[0])?, mul(gv[1], av[1])?)?)?;
        wf(&mut w, out + 8, if 0.0 < side { neg(t)? } else { t });
    }
    Some(w)
}

fn angles_case(seed: u64, a: [f32; 3], b: [f32; 3], c: [f32; 3], place: u8, k: Option<f32>) -> Result<(), TestCaseError> {
    let mut s = state(seed);
    s.randomise_memory(seed ^ 0x5CD0, OUT, 0x10);
    put3(&mut s, VA, a);
    put3(&mut s, VB, b);
    put3(&mut s, VC, c);
    if let Some(k) = k {
        wf(&mut s, ANGLE_K, k);
    }
    let out = match place {
        0 => VA,
        1 => VB,
        2 => VC,
        _ => OUT,
    };
    (s.ctx.gpr[A0], s.ctx.gpr[A1], s.ctx.gpr[A2], s.ctx.gpr[A3]) = (sext(VA), sext(VB), sext(VC), sext(out));
    let want = angles_model(&s);
    prop_assume!(want.is_some());
    let after = run("func_80065CD0", misc::func_80065CD0, &s)?;
    same_memory(&after, &want.unwrap())?;
    Ok(())
}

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
        1 => prop::array::uniform3(fin()),
        1 => prop::array::uniform3(prop_oneof![Just(0.0f32), Just(-0.0), Just(1.0), Just(-1.0)]),
    ]
    .boxed()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(768))]

    /// Unit and other vectors (axis-aligned and signed zeros among them),
    /// `out` over an input or apart, `K` perturbed.
    #[test]
    fn func_80065CD0(seed: u64, a in direction(), b in direction(), c in direction(), place in prop_oneof![4 => Just(3u8), 1 => 0u8..3],
                     k in prop::option::of(prop_oneof![Just(0.0f32), Just(-1.0f32), 0.0f32..2.0])) {
        angles_case(seed, a, b, c, place, k)?;
    }
}

/// Ties: `|E|` equal to `K` (`E = c x a` of axis vectors has length 1, `K`
/// written as 1.0 and its neighbours), the side test at exactly 0 (`a` in
/// the plane of `b`, `G` perpendicular to it) and `+-0`.
#[test]
fn func_80065CD0_cases() {
    let (x, y, z) = ([1.0f32, 0.0, 0.0], [0.0f32, 1.0, 0.0], [0.0f32, 0.0, 1.0]);
    let mut cases = Vec::new();
    for k in [1.0f32, 1.0f32.next_up(), 1.0f32.next_down()] {
        cases.push((x, y, z, Some(k)));
        cases.push((x, [0.6, 0.8, 0.0], y, Some(k)));
    }
    cases.push((x, x, y, None));
    cases.push((x, [-0.0, 1.0, 0.0], y, None));
    cases.push((y, z, x, None));
    cases.push((x, z, [0.0, 0.6, -0.8], None));
    for (i, (a, b, c, k)) in cases.into_iter().enumerate() {
        angles_case(0x5CD + i as u64, a, b, c, 3, k).unwrap_or_else(|e| panic!("{i}: {e}"));
    }
}

/// The side sum `a.z G.z + (G.x a.x + G.y a.y)` with `G = b x (c x a)` as
/// the callee computes it, unfused and with each product fused.
fn side_sums(a: [f32; 3], b: [f32; 3], c: [f32; 3]) -> (f32, [f32; 3]) {
    let cr = |p: [f32; 3], q: [f32; 3]| [p[1] * q[2] - q[1] * p[2], p[2] * q[0] - q[2] * p[0], p[0] * q[1] - q[0] * p[1]];
    let g = cr(b, cr(c, a));
    let plain = a[2] * g[2] + (g[0] * a[0] + g[1] * a[1]);
    let fused = [
        a[2].mul_add(g[2], g[0] * a[0] + g[1] * a[1]),
        a[2] * g[2] + g[0].mul_add(a[0], g[1] * a[1]),
        a[2] * g[2] + g[1].mul_add(a[1], g[0] * a[0]),
    ];
    (plain, fused)
}

/// Fused-sum separators for the side test (a sign-only sum): along `a(s)
/// = (cos s, sin s, 0.3)` each sign change of the unfused sum is bisected,
/// and the floats around it are searched until a fused form has the other
/// sign; each found case runs through the function.
#[test]
fn func_80065CD0_side_separators() {
    let b = unit([0.3, -0.5, 0.8]);
    let c = unit([0.9, 0.2, -0.1]);
    let a_of = |s: f64| [s.cos() as f32, s.sin() as f32, 0.3f32];
    let pos = |s: f64| 0.0 < side_sums(a_of(s), b, c).0;
    let n = 4000;
    let mut found = [0usize; 3];
    for k in 0..n {
        let (s1, s2) = (std::f64::consts::TAU * k as f64 / n as f64, std::f64::consts::TAU * (k + 1) as f64 / n as f64);
        if pos(s1) == pos(s2) {
            continue;
        }
        let (mut lo, mut hi) = (s1, s2);
        for _ in 0..60 {
            let mid = (lo + hi) / 2.0;
            if pos(mid) == pos(lo) {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        let a0 = a_of(lo);
        let step = |x: f32, d: i32| f32::from_bits((x.to_bits() as i32 + d) as u32);
        for (j, f) in found.iter_mut().enumerate() {
            'scan: for di in -48..48 {
                for dj in -48..48 {
                    let a = [step(a0[0], di), step(a0[1], dj), a0[2]];
                    let (plain, fused) = side_sums(a, b, c);
                    if (0.0 < fused[j]) != (0.0 < plain) {
                        angles_case(0x51DE + 100 * k as u64 + j as u64, a, b, c, 3, None).unwrap_or_else(|e| panic!("{k} {j}: {e}"));
                        *f += 1;
                        break 'scan;
                    }
                }
            }
        }
    }
    assert!(found.iter().all(|&f| f > 0), "separators per fused product: {found:?}");
}

// ---- func_80068D04: steering a velocity ----

const PO: u32 = 0x8030_0000;
const PN: u32 = 0x8030_0400;
const POUT: u32 = 0x8030_0410;
const FRAME_TIME: u32 = 0x8012_0BF0;

fn steer_model(s: &State) -> Option<State> {
    let mut w = s.clone();
    let fr = SP_AT - 0x50;
    saves(&mut w, s, 0x50, &[(0x54, A1), (0x18, S0), (0x1C, RA)]);
    let (o, n, out) = (s.ctx.gpr[A0] as u32, s.ctx.gpr[A2] as u32, s.ctx.gpr[A3] as u32);
    let x = f32::from_bits(s.ctx.gpr[A1] as u32);
    let nv = v3(&w, n);
    let u = if 0.0 < x { nv } else { [neg(nv[0])?, neg(nv[1])?, neg(nv[2])?] };
    put3(&mut w, fr + 0x38, u);
    let v = v3(&w, o + 0x1B8);
    // V.z u.z + (u.x V.x + u.y V.y)
    let d = add(mul(v[2], u[2])?, add(mul(u[0], v[0])?, mul(u[1], v[1])?)?)?;
    if d < 0.0 {
        let k = -d;
        for i in 0..3 {
            let vi = add(mul(u[i as usize], k)?, v[i as usize])?;
            wf(&mut w, o + 0x1B8 + 4 * i, vi);
        }
    }
    wr(&mut w, SP_AT + 0xC, out);
    let held = (S0, sext(o));
    if nv.iter().any(|c| c.is_nan()) || x.is_nan() {
        return None;
    }
    call_c(&mut w, 0x50, &[held, (A0, sext(out)), (A1, sext(x.to_bits())), (A2, sext(n))], imports::func_800155C0);
    let q = mul(mul(rf(&w, o + 0x6C), rf(&w, o + 0x248))?, rf(&w, o + 0x24C))?;
    let mut wt = mul(sub(1.0, mul(q, q)?)?, rf(&w, 0x800A_D528))?;
    let r = rf(&w, o + 0x22C);
    if 1.0 < r {
        wt = if !(2.0 < r) { mul(wt, sub(2.0, r)?)? } else { 0.0 };
    }
    let dt = rd(&w, FRAME_TIME);
    if dt.is_nan() {
        return None;
    }
    let t = dt as f32;
    let ov = v3(&w, out);
    let p = [mul(ov[0], t)?, mul(ov[1], t)?, mul(ov[2], t)?];
    put3(&mut w, fr + 0x2C, p);
    let v = v3(&w, o + 0x1B8);
    let wv = [mul(v[0], t)?, mul(v[1], t)?, mul(v[2], t)?];
    put3(&mut w, fr + 0x20, wv);
    let c = sub(1.0, wt)?;
    let mut blend = [0.0f32; 3];
    for i in 0..3 {
        blend[i] = add(mul(p[i], c)?, mul(wt, wv[i])?)?;
    }
    put3(&mut w, fr + 0x20, blend);
    for i in 0..3u32 {
        let vi = mul(blend[i as usize], div(1.0, t)?)?;
        wf(&mut w, o + 0x1B8 + 4 * i, vi);
    }
    for i in 0..3u32 {
        let vi = word(&w, o + 0x1B8 + 4 * i);
        wr(&mut w, out + 4 * i, vi);
    }
    if v3(&w, out).iter().any(|c| c.is_nan()) {
        return None;
    }
    call_c(&mut w, 0x50, &[held, (A0, sext(out))], imports::func_800154D0);
    let ax = if x < 0.0 { neg(x)? } else { x };
    if v3(&w, out).iter().any(|c| c.is_nan()) {
        return None;
    }
    call_c(&mut w, 0x50, &[held, (A0, sext(out)), (A1, bits(ax)), (A2, sext(out))], imports::func_800155C0);
    let flags = word(&w, o + 0x64);
    if flags & 0x10 == 0 {
        let mut lim = 1.0f32;
        if flags & 4 != 0 {
            lim = mul(1.0, rf(&w, 0x800A_D52C))?;
        }
        if flags & 8 != 0 {
            lim = mul(lim, rf(&w, 0x800A_D530))?;
        }
        let sv = rf(&w, o + 0x24C);
        let two_t = add(t, t)?;
        if lim < sv {
            wf(&mut w, o + 0x24C, sub(sv, two_t)?);
            if rf(&w, o + 0x24C) < lim {
                wf(&mut w, o + 0x24C, lim);
            }
        } else if sv < lim {
            wf(&mut w, o + 0x24C, add(sv, two_t)?);
            if lim < rf(&w, o + 0x24C) {
                wf(&mut w, o + 0x24C, lim);
            }
        }
    }
    Some(w)
}

#[derive(Clone, Debug)]
struct SteerCase {
    seed: u64,
    x: f32,
    n: [f32; 3],
    v: [f32; 3],
    q: [f32; 3],
    r: f32,
    dt: f64,
    flags: u32,
    consts: Option<[f32; 3]>,
}

fn steer_case(c: &SteerCase) -> Result<(), TestCaseError> {
    let mut st = state(c.seed);
    st.randomise_memory(c.seed ^ 0x8D04, PO, 0x300);
    put3(&mut st, PN, c.n);
    st.randomise_memory(c.seed ^ 0x8D05, POUT, 0xC);
    put3(&mut st, PO + 0x1B8, c.v);
    wf(&mut st, PO + 0x6C, c.q[0]);
    wf(&mut st, PO + 0x248, c.q[1]);
    wf(&mut st, PO + 0x24C, c.q[2]);
    wf(&mut st, PO + 0x22C, c.r);
    wr(&mut st, PO + 0x64, c.flags);
    wd(&mut st, FRAME_TIME, c.dt);
    if let Some(k) = c.consts {
        for (j, v) in k.iter().enumerate() {
            wf(&mut st, 0x800A_D528 + 4 * j as u32, *v);
        }
    }
    (st.ctx.gpr[A0], st.ctx.gpr[A1], st.ctx.gpr[A2], st.ctx.gpr[A3]) = (sext(PO), bits(c.x), sext(PN), sext(POUT));
    let want = steer_model(&st);
    prop_assume!(want.is_some());
    let after = run("func_80068D04", misc::func_80068D04, &st)?;
    same_memory(&after, &want.unwrap())?;
    Ok(())
}

fn steer_strategy() -> BoxedStrategy<SteerCase> {
    let small = prop_oneof![4 => -2.0f32..2.0, 1 => Just(0.0f32), 1 => Just(-0.0f32), 1 => (-3i32..=3).prop_map(|k| k as f32)];
    let dt = prop_oneof![3 => Just(1.0f64 / 60.0), 3 => 0.001f64..0.1, 1 => -0.1f64..-0.001, 1 => any::<u64>().prop_map(f64::from_bits).prop_filter("moderate", |x| x.abs() > 1.0e-6 && x.abs() < 1.0e6)];
    let r = prop_oneof![2 => 0.0f32..3.0, 1 => Just(1.0f32), 1 => Just(2.0f32), 1 => Just(1.5f32)];
    let flags = prop_oneof![(0u32..0x20), any::<u32>()];
    (
        any::<u64>(),
        prop_oneof![3 => -5.0f32..5.0, 1 => Just(0.0f32), 1 => Just(-0.0f32)],
        prop::array::uniform3(small.clone()),
        prop::array::uniform3(prop_oneof![4 => -100.0f32..100.0, 1 => small.clone()]),
        prop::array::uniform3(small.clone()),
        r,
        dt,
        flags,
        prop::option::of(prop::array::uniform3(-3.0f32..3.0)),
    )
        .prop_map(|(seed, x, n, v, q, r, dt, flags, consts)| SteerCase { seed, x, n, v, q, r, dt, flags, consts })
        .boxed()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(768))]

    /// Directions of both signs and zero, velocities into and away from
    /// them, blend factors on every branch (`r` at 1 and 2), frame times of
    /// both signs, every flag combination, the three ROM constants
    /// perturbed.
    #[test]
    fn func_80068D04(c in steer_strategy()) {
        steer_case(&c)?;
    }
}

/// Ties and signed zeros: `r` exactly 1 and 2 with a negative weight (`q >
/// 1`) and `P.x = -0` (so `w * 0 = -0` only shows in a zero sum); `d`
/// exactly 0 with `V.x = -0`; `x = +-0`; the limit reached exactly by `2t`
/// from either side, also at a limit of -0.
#[test]
fn func_80068D04_cases() {
    let base = SteerCase { seed: 0x8D0, x: 1.0, n: [-0.0, 0.6, 0.8], v: [0.0, 3.0, -2.0], q: [1.0, 1.0, 1.5], r: 2.0, dt: 1.0 / 64.0, flags: 0, consts: Some([1.0, 0.5, 2.0]) };
    let mut cases = vec![base.clone()];
    for r in [1.0f32, 2.0, 1.0f32.next_up(), 2.0f32.next_down(), 2.0f32.next_up()] {
        cases.push(SteerCase { r, ..base.clone() });
    }
    for x in [0.0f32, -0.0] {
        cases.push(SteerCase { x, ..base.clone() });
    }
    cases.push(SteerCase { v: [-0.0, 0.0, 0.0], n: [-0.6, 0.0, 0.8], ..base.clone() });
    cases.push(SteerCase { v: [-0.0, 0.0, 0.0], n: [0.6, 0.0, 0.8], x: -1.0, ..base.clone() });
    // the limit: [o + 0x24C] = c +- 2t exactly (t = 1/64, c = 1)
    for (q2, flags) in [(1.0 + 2.0 / 64.0, 0u32), (1.0 - 2.0 / 64.0, 0), (1.0f32, 0), (0.5 + 2.0 / 64.0, 4), (1.0 - 2.0 / 64.0, 0x10)] {
        cases.push(SteerCase { q: [0.5, 0.5, q2], flags, r: 0.5, ..base.clone() });
    }
    // `d` exactly +0 (`x = +0`, so `u = -n`, `V = (-0, 0, 0)`): only the
    // sign of `V.x` changes, and it shows with `P.x = +0` and `1 - w < 0`.
    cases.push(SteerCase { x: 0.0, n: [0.6, 0.0, 0.8], v: [-0.0, 0.0, 0.0], q: [0.0, 0.0, 0.0], r: 0.5, consts: Some([2.0, 0.5, 2.0]), ..base.clone() });
    // the limit `c = 1.0 * -0.0` reached exactly from both sides (`s = -+2t`
    // lands on +0, which differs from `c` only in its sign)
    for q2 in [-2.0f32 / 64.0, 2.0 / 64.0] {
        cases.push(SteerCase { q: [0.5, 0.5, q2], flags: 4, r: 0.5, consts: Some([1.0, -0.0, 2.0]), ..base.clone() });
    }
    for (i, c) in cases.iter().enumerate() {
        steer_case(c).unwrap_or_else(|e| panic!("{i}: {e}"));
    }
}
