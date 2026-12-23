//! Depth 2 at 0x80060030..0x80064E90 (game::render, misc): the default
//! light, showing and hiding object nodes, an element's message handler,
//! turning an object toward a target, and hiding and freeing an object.
//! Recompiled C vs Rust with the callees as C. The models replay the
//! callees' C on a copy of the state in the same order with the same
//! arguments (and the s registers and callee-saved FPRs the port holds),
//! adding the functions' own stores; whole RDRAM (and `v0` where there is
//! a result) is compared.

// Tests are named after the functions (func_80060030), capitals included.
#![allow(non_snake_case)]

use difftest::rom::baserom;
use difftest::{compare, State};
use game::imports;
use game::recomp::{reg::*, RecompFn};
use game::{misc, render};
use proptest::prelude::*;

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

fn wf(s: &mut State, a: u32, v: f32) {
    wr(s, a, v.to_bits());
}

fn rf(s: &State, a: u32) -> f32 {
    f32::from_bits(word(s, a))
}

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
fn add(a: f32, b: f32) -> Option<f32> {
    Some(ok(a)? + ok(b)?)
}

fn ordinary() -> BoxedStrategy<f32> {
    prop_oneof![4 => -100.0f32..100.0, 2 => -1.0f32..1.0, 2 => (-3i32..=3).prop_map(|n| n as f32), 1 => Just(-0.0f32)].boxed()
}

/// Hide: `func_800181BC(n, 2, -4, 0x10, 3)`; show: `(n, 2, 3, 0x10, 2)`;
/// the op is the stack argument at `[sp + 0x10]` of a frame of `frame`.
fn node_op(w: &mut State, frame: u32, n: u32, show: bool) {
    wr(w, SP_AT - frame + 0x10, if show { 2 } else { 3 });
    let v = if show { 3 } else { (-4i64) as u64 };
    call_c(w, frame, &[(A0, sext(n)), (A1, 2), (A2, v), (A3, 0x10)], imports::func_800181BC);
}

/// Nodes for func_800181BC: a type word at `+0`, the flag words at `+4` /
/// `+8` (random).
const NODES: u32 = 0x8030_8000;

fn node(k: u32) -> u32 {
    NODES + 0x40 * k
}

// ---- func_80060030: the default light ----

proptest! {
    #![proptest_config(ProptestConfig::with_cases(128))]

    #[test]
    fn func_80060030(seed: u64, x: u64) {
        let mut s = state(seed);
        s.ctx.gpr[A0] = x;
        let mut w = s.clone();
        let fr = SP_AT - 0x40;
        wr(&mut w, fr + 0x14, s.ctx.gpr[RA] as u32);
        wr(&mut w, SP_AT, x as u32);
        for (off, v) in [(0x34, 64.0f32), (0x38, 64.0), (0x3C, 64.0), (0x28, 255.0), (0x2C, 255.0), (0x30, 255.0), (0x1C, 0.0), (0x20, 0.0), (0x24, -100.0)] {
            wf(&mut w, fr + off, v);
        }
        call_c(&mut w, 0x40, &[(A0, u64::MAX), (A1, sext(fr + 0x34)), (A2, sext(fr + 0x28)), (A3, sext(fr + 0x1C))], imports::func_80086A20);
        let after = run("func_80060030", render::func_80060030, &s)?;
        same_memory(&after, &w)?;
    }
}

// ---- func_80060C6C: a node shown or hidden by a flag ----

const H: u32 = 0x800D_6980;
const NODEP: u32 = 0x8011_AC80;

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// Both values of bit 2, the node present or not, and every way the
    /// three later tests can go (bit 9, a signed count around 0, the two
    /// bits 0x1100 all, some or none).
    #[test]
    fn func_80060C6C(seed: u64, x: u32, flags in prop_oneof![Just(0u32), Just(4u32), any::<u32>()], present: bool, h: u16,
                     w1 in prop_oneof![Just(0x200u32), Just(0u32), any::<u32>()], count in prop_oneof![Just(0i32), Just(1i32), Just(-1i32), Just(i32::MIN), any::<i32>()],
                     w3 in prop_oneof![Just(0x1100u32), Just(0x100u32), Just(0x1000u32), Just(u32::MAX), any::<u32>()]) {
        let mut s = state(seed);
        s.randomise_memory(seed ^ 0xC6C, NODES, 0x100);
        wr(&mut s, NODEP, if present { node(1) } else { 0 });
        wh(&mut s, H, h);
        wr(&mut s, 0x8009_B7D8, w1);
        wr(&mut s, 0x8009_B7D0, count as u32);
        wr(&mut s, 0x800D_76F0, w3);
        (s.ctx.gpr[A0], s.ctx.gpr[A1]) = (sext(x), sext(flags));
        let mut w = s.clone();
        wr(&mut w, SP_AT - 0x20 + 0x1C, s.ctx.gpr[RA] as u32);
        wr(&mut w, SP_AT, x);
        let n = word(&w, NODEP);
        let hide = flags & 4 != 0;
        let hv = half(&w, H);
        wh(&mut w, H, if hide { hv | 2 } else { hv & 0xFFFD });
        if n != 0 {
            node_op(&mut w, 0x20, n, !hide);
        }
        if w1 & 0x200 != 0 && count > 0 && w3 & 0x1100 == 0x1100 {
            let hv = half(&w, H);
            wh(&mut w, H, hv | 2);
            call_c(&mut w, 0x20, &[(A0, 0), (A1, 0), (A2, 0)], imports::func_80086CC8);
        }
        let after = run("func_80060C6C", misc::func_80060C6C, &s)?;
        same_memory(&after, &w)?;
    }
}

// ---- func_80062C80: an object's nodes by its state ----

const OBJ: u32 = 0x8030_0000;
const LIST: u32 = 0x8030_0400;
const GLOBAL: u32 = 0x8011_A240;

#[derive(Clone, Debug)]
struct Shown {
    state: u32,
    kind: u32,
    present: [bool; 3],
    pending: i32,
    total: f32,
    global_on: u32,
    global_f: f32,
}

fn shown() -> BoxedStrategy<Shown> {
    (
        prop_oneof![Just(0u32), Just(1u32), Just(6u32), any::<u32>()],
        prop_oneof![Just(0u32), Just(7u32), Just(8u32), Just(9u32), Just(0x1Bu32), Just(1u32), any::<u32>()],
        prop::array::uniform3(prop_oneof![4 => Just(true), 1 => Just(false)]),
        prop_oneof![Just(0i32), -100i32..100, any::<i32>(), Just(16_777_217i32), Just(-16_777_219i32)],
        ordinary(),
        prop_oneof![Just(0u32), any::<u32>()],
        prop_oneof![Just(0.0f32), Just(-0.0f32), ordinary()],
    )
        .prop_map(|(state, kind, present, pending, total, global_on, global_f)| Shown { state, kind, present, pending, total, global_on, global_f })
        .boxed()
}

fn shown_model(s: &State) -> Option<State> {
    let mut w = s.clone();
    let o = s.ctx.gpr[A0] as u32;
    saves(&mut w, s, 0x30, &[(0x24, RA), (0x20, S0)]);
    w.ctx.gpr[S0] = s.ctx.gpr[A0];
    if word(&w, o + 8) == 6 {
        return Some(w);
    }
    if word(&w, GLOBAL + 8) != 0 && rf(&w, GLOBAL) == 0.0 && word(&w, o + 0x14) == 0x1B {
        return Some(w);
    }
    let n0 = word(&w, word(&w, o + 0x30));
    wr(&mut w, SP_AT - 0x30 + 0x2C, n0);
    if n0 == 0 {
        return Some(w);
    }
    node_op(&mut w, 0x30, n0, false);
    if word(&w, o + 0x14) == 0 {
        return Some(w);
    }
    let pending = word(&w, o + 0xB4);
    let mut st = word(&w, o + 8);
    if pending != 0 && st == 1 {
        wr(&mut w, o + 0xB4, 0);
        let t = add(rf(&w, o + 0x68), pending as i32 as f32)?;
        wf(&mut w, o + 0x68, t);
        st = word(&w, o + 8);
        let t = word(&w, o + 0x68);
        wr(&mut w, o + 0x70, t);
    }
    if st == 1 {
        let n = word(&w, word(&w, o + 0x30) + 0xC);
        if n != 0 {
            node_op(&mut w, 0x30, n, false);
        }
        let kind = word(&w, o + 0x14);
        if kind != 7 && kind != 8 && kind != 9 {
            let n = word(&w, word(&w, o + 0x30) + 0x10);
            if n != 0 {
                node_op(&mut w, 0x30, n, false);
            }
        }
    }
    let n0 = word(&w, SP_AT - 0x30 + 0x2C);
    node_op(&mut w, 0x30, n0, true);
    Some(w)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(768))]

    /// Every state and kind the code tests (and others), each node present
    /// or not, pending counts of both signs (past 2^24, where the
    /// conversion rounds), the global word and float at their tests.
    #[test]
    fn func_80062C80(seed: u64, c in shown()) {
        let mut s = state(seed);
        s.randomise_memory(seed ^ 0xC80, OBJ, 0x500);
        s.randomise_memory(seed ^ 0xC81, NODES, 0x100);
        wr(&mut s, OBJ + 8, c.state);
        wr(&mut s, OBJ + 0x14, c.kind);
        wr(&mut s, OBJ + 0x30, LIST);
        for (k, off) in [0u32, 0xC, 0x10].iter().enumerate() {
            wr(&mut s, LIST + off, if c.present[k] { node(k as u32) } else { 0 });
        }
        wr(&mut s, OBJ + 0xB4, c.pending as u32);
        wf(&mut s, OBJ + 0x68, c.total);
        wr(&mut s, GLOBAL + 8, c.global_on);
        wf(&mut s, GLOBAL, c.global_f);
        s.ctx.gpr[A0] = sext(OBJ);
        let want = shown_model(&s);
        prop_assume!(want.is_some());
        let after = run("func_80062C80", misc::func_80062C80, &s)?;
        same_memory(&after, &want.unwrap())?;
    }
}

// ---- pools: a registry of elements (as depth1_80039178.rs) ----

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

/// One pool of four elements (id 2), the callback MARK or none; element
/// `i` flagged (bit 8 of `+6`) by `flagged[i]`.
fn registry(s: &mut State, seed: u64, callback: u32, flagged: [bool; 4]) {
    s.randomise_memory(seed ^ 2, POOL_LIST, 0x100);
    let mut m = s.rdram.mem();
    m.write_u32(0x800A_2170, POOL_LIST);
    m.write_u32(POOL_LIST, POOL_DESCS);
    m.write_u32(POOL_LIST + 4, 0);
    m.write_u32(POOL_DESCS, 2);
    m.write_u32(POOL_DESCS + 8, 4);
    m.write_u32(POOL_DESCS + 0xC, SIZE);
    m.write_u32(POOL_DESCS + 0x10, elem(0));
    m.write_u32(POOL_DESCS + 0x24, callback);
    for i in 0..4u32 {
        let e = elem(i);
        m.write_u32(e, 2);
        let h = m.read_u16(e + 6);
        m.write_u16(e + 6, if flagged[i as usize] { h | 0x100 } else { h & !0x100 });
    }
}

/// func_8003FD7C(e) replayed under a frame of `frame`.
fn free(w: &mut State, frame: u32, e: u32) {
    call_c(w, frame, &[(A0, sext(e))], imports::func_8003FD7C);
}

const TAGS: [u32; 5] = [0x416C_6F63, 0x4672_6565, 0x4C6F_6164, 0x4D6F_646C, 0x5253_6574];

// ---- func_80062E14: an element's message handler ----

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// Each tag, near misses (a tag with its low byte changed) and random
    /// words; the element flagged or not, with and without a callback.
    #[test]
    fn func_80062E14(seed: u64, tag in prop_oneof![(0usize..5).prop_map(|k| TAGS[k]), (0usize..5, 1u32..256).prop_map(|(k, d)| TAGS[k] ^ d), any::<u32>()],
                     i in 0u32..4, flagged: [bool; 4], cb in prop_oneof![Just(MARK), Just(0u32)], arg: u32, junk: u32) {
        let mut s = state(seed);
        s.randomise_memory(seed ^ 0xE14, POOL_ELEMS, 4 * SIZE);
        registry(&mut s, seed, cb, flagged);
        let msg = 0x8030_9000u32;
        wr(&mut s, msg, tag);
        wr(&mut s, 0x800A_4BE0, junk);
        (s.ctx.gpr[A0], s.ctx.gpr[A1], s.ctx.gpr[A2]) = (sext(elem(i)), sext(msg), sext(arg));
        let mut w = s.clone();
        wr(&mut w, SP_AT - 0x18 + 0x14, s.ctx.gpr[RA] as u32);
        wr(&mut w, SP_AT + 8, arg);
        let v0 = match tag {
            0x416C_6F63 | 0x4672_6565 | 0x4D6F_646C => 1,
            0x4C6F_6164 | 0x5253_6574 => {
                free(&mut w, 0x18, elem(i));
                1
            }
            _ => 0,
        };
        let after = run("func_80062E14", misc::func_80062E14, &s)?;
        same_memory(&after, &w)?;
        prop_assert_eq!(after.ctx.gpr[V0], v0);
    }
}

// ---- func_80063B60: turning toward a target ----

const C_AT: u32 = 0x8011_8D90;
const T_AT: u32 = 0x8011_8E50;
const FACTOR: u32 = 0x8012_0BF8;
const PAIR: u32 = 0x8030_C000;
const NODE_A: u32 = 0x8030_C100;
const NODE_B: u32 = 0x8030_C200;

#[derive(Clone, Debug)]
struct Turn {
    p: [f32; 3],
    target: [f32; 3],
    c: [f32; 3],
    t: [f32; 3],
    factor: f32,
    /// 0: no pair; 1: a null node a; 2: a with no b; 3: both.
    pair: u8,
    ta: [f32; 12],
    tb: [f32; 12],
}

fn turn() -> BoxedStrategy<Turn> {
    (
        (prop::array::uniform3(ordinary()), prop::array::uniform3(ordinary()), prop::array::uniform3(ordinary()), prop::array::uniform3(ordinary())),
        prop_oneof![3 => 0.0f32..0.2, 1 => Just(0.0f32), 1 => Just(-0.0f32), 1 => -0.1f32..0.0],
        (0u8..4, prop::array::uniform12(ordinary()), prop::array::uniform12(ordinary())),
    )
        .prop_map(|((p, target, c, t), factor, (pair, ta, tb))| Turn { p, target, c, t, factor, pair, ta, tb })
        .boxed()
}

fn turn_state(seed: u64, tn: &Turn) -> State {
    let mut s = state(seed);
    s.randomise_memory(seed ^ 0xB60, OBJ, 0x100);
    s.randomise_memory(seed ^ 0xB61, PAIR, 0x300);
    for k in 0..3u32 {
        wf(&mut s, OBJ + 0x44 + 4 * k, tn.p[k as usize]);
        wf(&mut s, OBJ + 0x50 + 4 * k, tn.target[k as usize]);
        wf(&mut s, C_AT + 4 * k, tn.c[k as usize]);
        wf(&mut s, T_AT + 4 * k, tn.t[k as usize]);
    }
    wf(&mut s, FACTOR, tn.factor);
    for k in 0..12u32 {
        wf(&mut s, NODE_A + 0x1C + 4 * k, tn.ta[k as usize]);
        wf(&mut s, NODE_B + 0x1C + 4 * k, tn.tb[k as usize]);
    }
    wr(&mut s, OBJ + 0x30, if tn.pair == 0 { 0 } else { PAIR });
    wr(&mut s, PAIR, if tn.pair == 1 { 0 } else { NODE_A });
    wr(&mut s, PAIR + 4, if tn.pair == 3 { NODE_B } else { 0 });
    s.ctx.gpr[A0] = sext(OBJ);
    s
}

/// The model; also returns the number of moves and the last `c`.
fn turn_model(s: &State) -> (State, u32, f32) {
    let mut w = s.clone();
    let fr = SP_AT - 0x80;
    let o = s.ctx.gpr[A0] as u32;
    saves(&mut w, s, 0x80, &[(0x48, FP), (0x34, S3), (0x4C, RA), (0x44, S7), (0x40, S6), (0x3C, S5), (0x38, S4), (0x30, S2), (0x2C, S1), (0x28, S0)]);
    save_fpr(&mut w, s, fr + 0x20, 22);
    save_fpr(&mut w, s, fr + 0x18, 20);
    wr(&mut w, SP_AT, o);
    let (p, d, a, b) = (o + 0x44, fr + 0x68, fr + 0x74, fr + 0x5C);
    w.ctx.gpr[FP] = sext(d);
    w.ctx.gpr[S3] = sext(p);
    let sub = |w: &mut State, out: u32, x: u32, y: u32| {
        call_c(w, 0x80, &[(A0, sext(out)), (A1, sext(x)), (A2, sext(y))], imports::func_8001535C);
    };
    let norm = |w: &mut State, v: u32| {
        call_c(w, 0x80, &[(A0, sext(v))], imports::func_800154D0);
    };
    let dot = |w: &mut State| {
        call_c(w, 0x80, &[(A0, sext(a)), (A1, sext(b))], imports::func_80015390);
        w.ctx.fpr[0].fl()
    };
    sub(&mut w, d, o + 0x50, p);
    (w.ctx.gpr[S4], w.ctx.gpr[S7], w.ctx.gpr[S1]) = (sext(C_AT), sext(T_AT), sext(a));
    sub(&mut w, a, T_AT, C_AT);
    w.ctx.gpr[S2] = sext(b);
    sub(&mut w, b, p, C_AT);
    norm(&mut w, d);
    norm(&mut w, a);
    norm(&mut w, b);
    w.ctx.gpr[S0] = 0;
    let mut c = dot(&mut w);
    let mut n = 0u32;
    w.ctx.fpr[20].u64 = 0x3FE0_0000_0000_0000;
    w.ctx.gpr[S6] = 0x28;
    w.ctx.gpr[S5] = sext(0x8012_0000);
    if f64::from(c) < 0.5 {
        w.ctx.fpr[22].set_u32l(130.0f32.to_bits());
        w.ctx.gpr[S5] = sext(FACTOR);
        loop {
            let k = 130.0f32 * rf(&w, FACTOR);
            call_c(&mut w, 0x80, &[(A0, sext(p)), (A1, sext(p)), (A2, sext(k.to_bits())), (A3, sext(d))], imports::func_800155EC);
            sub(&mut w, a, T_AT, C_AT);
            sub(&mut w, b, p, C_AT);
            norm(&mut w, a);
            norm(&mut w, b);
            n += 1;
            w.ctx.gpr[S0] = u64::from(n);
            c = dot(&mut w);
            if !(f64::from(c) < 0.5) || n == 40 {
                break;
            }
        }
    }
    if n > 0 {
        let pair = word(&w, o + 0x30);
        call_c(&mut w, 0x80, &[(A0, sext(pair)), (A1, sext(p))], imports::func_80033878);
    }
    (w, n, c)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// Positions, targets and the two reference points in a bounded range
    /// (the products in the callees stay finite), factors around 0 of both
    /// signs, and each kind of node pair.
    #[test]
    fn func_80063B60(seed: u64, tn in turn()) {
        let s = turn_state(seed, &tn);
        let (want, _, _) = turn_model(&s);
        let after = run("func_80063B60", misc::func_80063B60, &s)?;
        same_memory(&after, &want)?;
    }
}

/// `c` exactly 0.5 (`a = (1, 0, 0)`, `b = (0.5, sqrt(0.75), 0)` scaled by
/// powers of two, which the normalise leaves exact): the loop is not
/// entered; and a case that takes all 40 moves.
#[test]
fn func_80063B60_cases() {
    let y = 0.75f32.sqrt();
    for (scale, want_c) in [(1.0f32, Some(0.5f32)), (4.0, Some(0.5)), (0.25, Some(0.5))] {
        let tn = Turn { p: [0.5 * scale, y * scale, 0.0], target: [3.0, 1.0, 2.0], c: [0.0; 3], t: [2.0, 0.0, 0.0], factor: 0.1, pair: 2, ta: [0.5; 12], tb: [0.25; 12] };
        let s = turn_state(5, &tn);
        let (want, n, c) = turn_model(&s);
        if let Some(cc) = want_c {
            assert_eq!(c, cc, "scale {scale}");
            assert_eq!(n, 0);
        }
        let after = compare("func_80063B60", misc::func_80063B60, &s).unwrap_or_else(|d| panic!("{d}"));
        assert!(after.rdram.as_words() == want.rdram.as_words());
    }
    // One move lands `p` exactly on the 0.5 position: `p = (0.25, y, 0)`
    // moving along `d = (1, 0, 0)` by `130 * factor = 0.25` (a factor found
    // here so that the f32 product is exactly 0.25); the loop stops on `c
    // = 0.5` after one move.
    let mut factor = 0.25f32 / 130.0;
    let mut tries = 0;
    while 130.0f32 * factor != 0.25 {
        factor = f32::from_bits(factor.to_bits() + 1);
        tries += 1;
        assert!(tries < 1000);
    }
    let tn = Turn { p: [0.25, y, 0.0], target: [10.0, y, 0.0], c: [0.0; 3], t: [2.0, 0.0, 0.0], factor, pair: 2, ta: [0.5; 12], tb: [0.25; 12] };
    let s = turn_state(7, &tn);
    let (want, n, c) = turn_model(&s);
    assert_eq!((n, c), (1, 0.5));
    let after = compare("func_80063B60", misc::func_80063B60, &s).unwrap_or_else(|d| panic!("{d}"));
    assert!(after.rdram.as_words() == want.rdram.as_words());
    // Facing away, a tiny step: all 40 moves.
    let tn = Turn { p: [-10.0, 0.5, 0.0], target: [-20.0, 0.5, 0.0], c: [0.0; 3], t: [5.0, 0.0, 0.0], factor: 0.0001, pair: 3, ta: [0.5; 12], tb: [0.25; 12] };
    let s = turn_state(6, &tn);
    let (want, n, _) = turn_model(&s);
    assert_eq!(n, 40);
    let after = compare("func_80063B60", misc::func_80063B60, &s).unwrap_or_else(|d| panic!("{d}"));
    assert!(after.rdram.as_words() == want.rdram.as_words());
}

// ---- func_80064E90: hiding an object's nodes and freeing it ----

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// Counts of 0 to 5 (and negative), slots present or not, the cleared
    /// word's pointer present or not, the object flagged or not.
    #[test]
    fn func_80064E90(seed: u64, count in prop_oneof![0i32..6, Just(-1i32), Just(i32::MIN)], present: [bool; 5], cleared: bool, flagged: [bool; 4], i in 0u32..4) {
        let mut s = state(seed);
        s.randomise_memory(seed ^ 0xE90, POOL_ELEMS, 4 * SIZE);
        s.randomise_memory(seed ^ 0xE91, NODES, 0x200);
        registry(&mut s, seed, MARK, flagged);
        let o = elem(i);
        wr(&mut s, o + 0x70, count as u32);
        for k in 0..5u32 {
            wr(&mut s, o + 0xF4 + 4 * k, if present[k as usize] { node(k) } else { 0 });
        }
        let target = 0x8030_9100u32;
        wr(&mut s, o + 0xF0, if cleared { target } else { 0 });
        s.ctx.gpr[A0] = sext(o);
        let mut w = s.clone();
        saves(&mut w, &s, 0x30, &[(0x2C, RA), (0x28, S2), (0x24, S1), (0x20, S0)]);
        w.ctx.gpr[S2] = sext(o);
        let mut k = 0i32;
        if count > 0 {
            loop {
                w.ctx.gpr[S0] = sext(o + 4 * k as u32);
                w.ctx.gpr[S1] = k as u64;
                let n = word(&w, o + 0xF4 + 4 * k as u32);
                if n != 0 {
                    node_op(&mut w, 0x30, n, false);
                }
                k += 1;
                if k >= word(&w, o + 0x70) as i32 {
                    break;
                }
            }
        }
        (w.ctx.gpr[S0], w.ctx.gpr[S1]) = (sext(o + 4 * k as u32), k as u64);
        let p = word(&w, o + 0xF0);
        if p != 0 {
            wr(&mut w, p, 0);
        }
        free(&mut w, 0x30, o);
        let after = run("func_80064E90", misc::func_80064E90, &s)?;
        same_memory(&after, &w)?;
    }
}
