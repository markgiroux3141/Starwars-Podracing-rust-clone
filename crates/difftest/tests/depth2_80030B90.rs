//! Depth 2 at 0x80030B90..0x80086EB4 (game::heap, game::misc): the
//! screen-sized buffer on the heap, a lap progress step, the transform path
//! to a node, a point and a direction through a path's matrix, and a camera
//! record's viewport, scissor and perspective commands. Recompiled C vs
//! Rust with the callees as C. The models replay the callees' C on a copy
//! of the state in the same order with the same arguments (stack arguments
//! stored first), adding the functions' own stores and spills; whole RDRAM
//! (and `v0` where there is a result) is compared.

// Tests are named after the functions (func_80030B90), capitals included.
#![allow(non_snake_case)]

use difftest::rom::baserom;
use difftest::{compare, State};
use game::heap::{self, CURSORS, HEAP_END, LEVEL};
use game::imports;
use game::misc;
use game::recomp::{fpu, reg::*, RecompFn};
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
    s.randomise_memory(seed ^ 0x5F5F, SP_AT - 0x200, 0x200);
    s
}

/// The game's data segment (`0x80098000..0x800AE8B0`) as the ROM image has
/// it: the functions and callees read constants from there.
fn load_data(s: &mut State) {
    let rom = baserom();
    let mut m = s.rdram.mem();
    for va in (0x8009_8000u32..0x800A_E8B0).step_by(4) {
        let o = (va - 0x8000_0400 + 0x1000) as usize;
        m.write_u32(va, u32::from_be_bytes(rom[o..o + 4].try_into().unwrap()));
    }
}

/// A float of the data segment, from baserom.z64.
fn rom_f(va: u32) -> f32 {
    let o = (va - 0x8000_0400 + 0x1000) as usize;
    f32::from_bits(u32::from_be_bytes(baserom()[o..o + 4].try_into().unwrap()))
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
fn add(a: f32, b: f32) -> Option<f32> {
    Some(ok(a)? + ok(b)?)
}
fn sub(a: f32, b: f32) -> Option<f32> {
    Some(ok(a)? - ok(b)?)
}

fn fin() -> BoxedStrategy<f32> {
    prop_oneof![
        4 => -1.0e3f32..1.0e3f32,
        2 => -1.0f32..1.0,
        2 => (-4i32..=4).prop_map(|n| n as f32),
        1 => Just(-0.0f32),
        1 => Just(0.0f32),
        1 => (1u32..0x0080_0000).prop_map(f32::from_bits),
    ]
    .boxed()
}

/// Finite values that stay finite through a few matrix products (the
/// recursive walks run the C below the top level, where a model can't
/// check for NaN).
fn bounded() -> BoxedStrategy<f32> {
    prop_oneof![
        4 => -100.0f32..100.0,
        2 => -1.0f32..1.0,
        2 => (-3i32..=3).prop_map(|n| n as f32),
        1 => Just(-0.0f32),
        1 => (1u32..0x0080_0000).prop_map(f32::from_bits),
    ]
    .boxed()
}

// ---- func_80030B90: the buffer on the heap ----

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// Cursors at any alignment, level 0 or 1, RDRAM sizes at and around
    /// 8 MB (the unsigned test) and anything.
    #[test]
    fn func_80030B90(seed: u64, cursor in prop_oneof![Just(0x8019_8820u32), 0x8019_0000u32..0x8030_0000], end: u32, level in prop_oneof![3 => Just(0u32), 1 => Just(1u32)], mem in prop_oneof![Just(0x80_0000u32), Just(0x40_0000u32), Just(0x7F_FFFFu32), any::<u32>()], off in 0u32..64) {
        let mut s = state(seed);
        wr(&mut s, LEVEL, level);
        wr(&mut s, CURSORS + 4 * level, (cursor & !3) + off);
        // (The list of cursors ends with a 0: func_8002FC80 walks it to there.)
        wr(&mut s, CURSORS + 8, 0);
        wr(&mut s, HEAP_END, end);
        wr(&mut s, 0x8000_0318, mem);
        let mut w = s.clone();
        saves(&mut w, &s, 0x18, &[(0x14, RA)]);
        let p = call_c(&mut w, 0x18, &[], imports::func_8002FAFC) as u32;
        wr(&mut w, 0x8011_4528, p);
        wr(&mut w, 0x8011_4528, p.wrapping_add(0x3F) & !0x3F);
        let size = if mem < 0x80_0000 { 320 * 480u32 } else { 640 * 480 };
        call_c(&mut w, 0x18, &[(A0, sext(size.wrapping_add(p).wrapping_add(0x40)))], imports::func_8002FAC4);
        let after = run("func_80030B90", heap::func_80030B90, &s)?;
        same_memory(&after, &w)?;
    }
}

// ---- func_80080A1C: the lap progress step ----

const W: u32 = 0x8030_0000;
const FLAG: u32 = 0x800A_6704;
const T: u32 = 0x800A_DC70;
const DT: u32 = 0x8012_0BF0;

#[derive(Clone, Debug)]
struct Lap {
    flags: u32,
    check: u64,
    i: u32,
    pair: (f32, f32),
    t: f32,
    prev: f32,
    best: f32,
    timer: f32,
    count: i32,
    dt: f64,
    flag: u32,
    th: Option<[f32; 4]>,
}

/// The progress: a threshold of the ROM (or its neighbours), 1.0 and its
/// neighbours, values in [0, 1], anything finite.
fn progress() -> BoxedStrategy<f32> {
    let near = |x: f32, d: i32| f32::from_bits((x.to_bits() as i32 + d) as u32);
    prop_oneof![
        3 => (0usize..4, -1i32..=1).prop_map(move |(k, d)| near(rom_f(T + 4 * k as u32), d)),
        2 => (-1i32..=1).prop_map(move |d| near(1.0, d)),
        1 => (-1i32..=1).prop_map(move |d| near(0.0f32.max(rom_f(T + 4)) - 1.0, d)),
        3 => 0.0f32..1.0,
        1 => -1.5f32..1.5,
        1 => fin(),
    ]
    .boxed()
}

fn lap() -> BoxedStrategy<Lap> {
    (
        (prop_oneof![Just(0u32), Just(0x4000u32), any::<u32>()], prop_oneof![Just(0u64), Just(1u64), any::<u32>().prop_map(sext)], 0u32..64),
        (prop_oneof![3 => progress().prop_map(|a| (a, 0.0f32)), 1 => (fin(), fin())], fin(), progress(), progress()),
        (fin(), prop_oneof![7i32..=10, any::<i32>()], prop_oneof![Just(1.0f64 / 60.0), -1.0f64..1.0, Just(1.0e300f64)], prop_oneof![Just(0u32), Just(u32::MAX), any::<u32>()]),
        prop_oneof![3 => Just(None), 1 => prop::array::uniform4(prop_oneof![0.0f32..1.0, progress()]).prop_map(Some)],
    )
        .prop_map(|((flags, check, i), (pair, t, prev, best), (timer, count, dt, flag), th)| Lap { flags, check, i, pair, t, prev, best, timer, count, dt, flag, th })
        .boxed()
}

fn put_lap(s: &mut State, l: &Lap) {
    wr(s, W + 0x60, l.flags);
    // The walker at W + 0xAC without path bits: its point is [+0x10].
    wr(s, W + 0xAC + 0x2C, 0);
    wr(s, W + 0xAC + 0x10, l.i);
    wf(s, W + 0xAC + 8, l.t);
    wf(s, 0x8012_0408 + 8 * l.i, l.pair.0);
    wf(s, 0x8012_0408 + 8 * l.i + 4, l.pair.1);
    wf(s, W + 0xE0, l.prev);
    wf(s, W + 0xE8, l.best);
    wf(s, W + 0x110, l.timer);
    wr(s, W + 0x114, l.count as u32);
    s.rdram.mem().write_f64(DT, l.dt);
    wr(s, FLAG, l.flag);
    if let Some(th) = l.th {
        for (k, x) in th.iter().enumerate() {
            wf(s, T + 4 * k as u32, *x);
        }
    }
    (s.ctx.gpr[A0], s.ctx.gpr[A1]) = (sext(W), l.check);
}

fn lap_model(s: &State) -> Option<(State, u64)> {
    let mut w = s.clone();
    let fr = SP_AT - 0x20;
    saves(&mut w, s, 0x20, &[(0x14, RA)]);
    let o = s.ctx.gpr[A0] as u32;
    let check = if word(&w, o + 0x60) & 0x4000 != 0 { 1 } else { s.ctx.gpr[A1] as u32 };
    let p = word(&w, o + 0xE0);
    wr(&mut w, o + 0xE4, p);
    wr(&mut w, SP_AT, o);
    wr(&mut w, SP_AT + 4, check);
    wr(&mut w, fr + 0x1C, 0);
    call_c(&mut w, 0x20, &[(A0, sext(o + 0xAC))], imports::func_8008035C);
    let r = w.ctx.fpr[0].u32l();
    wr(&mut w, o + 0xE0, r);
    if (word(&w, o + 0x114) as i32) < 9 {
        let d = w.rdram.mem().read_f64(DT);
        if d.is_nan() {
            return None;
        }
        let v = add(rf(&w, o + 0x110), fpu::cvt_s_d(d, fpu::NEAREST))?;
        wf(&mut w, o + 0x110, v);
    } else {
        wr(&mut w, o + 0x110, 0);
    }
    let mut result = 0;
    if check != 0 {
        let t = |k: u32| rf(&w, T + 4 * k);
        let (t0, t1, t2, t3) = (t(0), t(1), t(2), t(3));
        let mut r2 = rf(&w, o + 0xE0);
        if !(t0 < r2 && rf(&w, o + 0xE4) < t1) {
            let mut b = rf(&w, o + 0xE8);
            if r2 < t2 {
                let pv = rf(&w, o + 0xE4);
                if t0 < b {
                    b = sub(b, 1.0)?;
                }
                if t0 < pv {
                    r2 = rf(&w, o + 0xE0);
                    wf(&mut w, o + 0xE4, sub(pv, 1.0)?);
                }
            }
            if (word(&w, FLAG) as i32) >= 0 {
                wr(&mut w, o + 0x110, 0);
                wf(&mut w, o + 0xE8, r2);
                result = u64::from(1.0 <= r2);
            } else if b < r2 && sub(rf(&w, o + 0xE4), t3)? <= b {
                wr(&mut w, o + 0x110, 0);
                wf(&mut w, o + 0xE8, r2);
                result = u64::from(b < 0.0);
            }
        }
    }
    Some((w, result))
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1024))]

    /// Progress values at the ROM's thresholds and their neighbours, at 1.0
    /// (and 1.0 below the backward threshold), the previous and best
    /// values likewise, `check` from the argument or the flag bit, both
    /// signs of the flag word, the timer counter around 9, frame times
    /// that overflow f32, written thresholds.
    #[test]
    fn func_80080A1C(seed: u64, l in lap()) {
        let mut s = state(seed);
        put_lap(&mut s, &l);
        let want = lap_model(&s);
        prop_assume!(want.is_some());
        let (w, v0) = want.unwrap();
        let after = run("func_80080A1C", misc::func_80080A1C, &s)?;
        same_memory(&after, &w)?;
        prop_assert_eq!(after.ctx.gpr[V0], v0);
    }

    /// The negative-flag path at its tie: `prev - T3` equal to the best
    /// value (written as the rounded difference, `T3` the ROM's), progress
    /// above `T2` and the best below it, so neither wrap applies.
    #[test]
    fn func_80080A1C_tie(seed: u64, l in lap(), p in 0.2f32..0.7, r in 0.75f32..0.8) {
        let mut l = l;
        l.flags = 0x4000;
        l.flag = u32::MAX;
        l.th = None;
        l.pair = (r, 0.0);
        l.prev = p;
        l.best = p - rom_f(T + 12);
        prop_assert!(l.best < r && (l.prev - rom_f(T + 12)) == l.best && !(rom_f(T) < r));
        let mut s = state(seed);
        put_lap(&mut s, &l);
        let want = lap_model(&s);
        prop_assume!(want.is_some());
        let (w, v0) = want.unwrap();
        let after = run("func_80080A1C", misc::func_80080A1C, &s)?;
        same_memory(&after, &w)?;
        prop_assert_eq!(after.ctx.gpr[V0], v0);
    }
}

// ---- node walks ----

const NODES: u32 = 0x8032_0000;
const LEAF: u32 = NODES + 0x100 * 8;
const TYPES: [u32; 8] = [0x5064, 0xD064, 0xD065, 0x3064, 0x8001, 0x5066, 0x4000, 0xC000];
const LIST: u32 = 0x8034_4000;
const PIVOT: u32 = 0x8034_2000;

#[derive(Clone, Debug)]
struct Node {
    ty: u8,
    flags: u16,
    kids: Vec<(bool, u32)>,
    m: [f32; 12],
    p: [f32; 3],
}

fn node() -> BoxedStrategy<Node> {
    (0u8..8, any::<u16>(), prop::collection::vec((prop::bool::weighted(0.2), 0u32..64), 0..4), prop::array::uniform12(bounded()), prop::array::uniform3(bounded()))
        .prop_map(|(ty, flags, kids, m, p)| Node { ty, flags, kids, m, p })
        .boxed()
}

fn nodes() -> BoxedStrategy<Vec<Node>> {
    prop::collection::vec(node(), 1..6).boxed()
}

fn node_at(i: u32) -> u32 {
    NODES + 0x100 * i
}

/// Node `i` at `NODES + 0x100 i`: the type word `TYPES[ty]`, the halfword
/// flags at `+0xC`, the child count at `+0x14` and list pointer at `+0x18`
/// (to `+0xC0`), the 3x4 at `+0x1C`, the pivot floats at `+0x4C`. Children
/// are null or later nodes (the last node's go to a childless leaf of type
/// 0x3064), so every walk ends.
fn tree(s: &mut State, nodes: &[Node]) {
    wr(s, LEAF, 0x3064);
    wr(s, LEAF + 0x14, 0);
    let len = nodes.len() as u32;
    for (i, nd) in nodes.iter().enumerate() {
        let i = i as u32;
        let n = node_at(i);
        wr(s, n, TYPES[nd.ty as usize]);
        wh(s, n + 0xC, nd.flags);
        wr(s, n + 0x14, nd.kids.len() as u32);
        wr(s, n + 0x18, n + 0xC0);
        for (k, &x) in nd.m.iter().chain(&nd.p).enumerate() {
            wf(s, n + 0x1C + 4 * k as u32, x);
        }
        for (j, &(null, pick)) in nd.kids.iter().enumerate() {
            let c = if null {
                0
            } else if i + 1 < len {
                node_at(i + 1 + pick % (len - i - 1))
            } else {
                LEAF
            };
            wr(s, n + 0xC0 + 4 * j as u32, c);
        }
    }
}

/// One of the nodes, the leaf, or an address no node has.
fn target(len: usize, k: u32) -> u32 {
    let len = len as u32;
    match k % (len + 2) {
        x if x < len => node_at(x),
        x if x == len => LEAF,
        _ => 0x8031_0000,
    }
}

// ---- func_80083134: the path to a node, or an empty one ----

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// Random trees, any target (found or not), limits around the depth
    /// reached (and wrapping ones), a null root.
    #[test]
    fn func_80083134(seed: u64, nodes in nodes(), tk: u32, max in prop_oneof![3 => 0i32..8, 1 => Just(i32::MIN), 1 => any::<i32>()], null in prop::bool::weighted(0.1)) {
        let mut s = state(seed);
        s.randomise_memory(seed ^ 0x3134, LIST - 0x40, 0x100);
        tree(&mut s, &nodes);
        let root = if null { 0 } else { NODES };
        (s.ctx.gpr[A0], s.ctx.gpr[A1], s.ctx.gpr[A2], s.ctx.gpr[A3]) = (sext(target(nodes.len(), tk)), sext(root), sext(LIST), sext(max as u32));
        let mut w = s.clone();
        let fr = SP_AT - 0x28;
        saves(&mut w, &s, 0x28, &[(0x1C, RA), (0x34, A3)]);
        let mut found = 0;
        if root != 0 {
            wr(&mut w, fr + 0x24, 0);
            wr(&mut w, fr + 0x14, fr + 0x24);
            wr(&mut w, SP_AT + 8, LIST);
            wr(&mut w, fr + 0x10, max as u32);
            call_c(&mut w, 0x28, &[(A3, 0)], imports::func_80082FA4);
            found = word(&w, fr + 0x24);
        }
        if found == 0 {
            let path = if root != 0 { word(&w, SP_AT + 8) } else { LIST };
            wr(&mut w, path, 0);
        }
        let after = run("func_80083134", misc::func_80083134, &s)?;
        same_memory(&after, &w)?;
    }
}

// ---- func_80084BDC: a point and a direction through a path's matrix ----

const P: u32 = 0x8030_5000;
const D: u32 = 0x8030_5010;
const OUT_P: u32 = 0x8030_5020;
const OUT_D: u32 = 0x8030_5030;

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// Lists of any nodes (repeats, non-transforms, pivots before and after
    /// a 0xD065, so the uninitialised pivot word is read), the empty list,
    /// outputs on their inputs.
    #[test]
    fn func_80084BDC(seed: u64, nodes in nodes(), list in prop::collection::vec(0u32..8, 0..7), q in prop::array::uniform3(bounded()), p in prop::array::uniform3(bounded()), d in prop::array::uniform3(bounded()), in_place: bool) {
        let mut s = state(seed);
        tree(&mut s, &nodes);
        for (k, &i) in list.iter().enumerate() {
            wr(&mut s, LIST + 4 * k as u32, node_at(i % nodes.len() as u32));
        }
        wr(&mut s, LIST + 4 * list.len() as u32, 0);
        for (k, &x) in q.iter().enumerate() {
            wf(&mut s, PIVOT + 0x4C + 4 * k as u32, x);
        }
        // func_80083190's uninitialised pivot word, 0xC below the frame.
        wr(&mut s, SP_AT - 0x64, PIVOT);
        for k in 0..3 {
            wf(&mut s, P + 4 * k, p[k as usize]);
            wf(&mut s, D + 4 * k, d[k as usize]);
        }
        let (op, od) = if in_place { (P, D) } else { (OUT_P, OUT_D) };
        wr(&mut s, SP_AT + 0x10, D);
        (s.ctx.gpr[A0], s.ctx.gpr[A1], s.ctx.gpr[A2], s.ctx.gpr[A3]) = (sext(op), sext(od), sext(LIST), sext(P));
        let mut w = s.clone();
        let fr = SP_AT - 0x58;
        saves(&mut w, &s, 0x58, &[(0x14, RA), (0x58, A0), (0x5C, A1), (0x64, A3)]);
        call_c(&mut w, 0x58, &[(A0, sext(LIST)), (A1, sext(fr + 0x18))], imports::func_80083190);
        call_c(&mut w, 0x58, &[(A0, sext(op)), (A1, sext(P)), (A2, sext(fr + 0x18))], imports::func_80016CAC);
        let dv = word(&w, SP_AT + 0x10);
        call_c(&mut w, 0x58, &[(A0, sext(od)), (A1, sext(dv)), (A2, sext(fr + 0x18))], imports::func_80016BF4);
        let after = run("func_80084BDC", misc::func_80084BDC, &s)?;
        same_memory(&after, &w)?;
    }
}

// ---- func_80086EB4: a camera record's viewport, scissor and perspective ----

const PP: u32 = 0x8012_17B0;
const DL: u32 = 0x8030_6000;
const RECORDS: u32 = 0x8012_0DF0;
const SCREEN: u32 = 0x8011_4470;
const VIEW: u32 = 0x8011_2E20;
const RING_INDEX: u32 = 0x800A_3CC4;

/// A rectangle coordinate: on screen, negative, past 2^24 (rounded by the
/// float step), or anything (out of range).
fn coord() -> BoxedStrategy<i32> {
    prop_oneof![4 => -16i32..700, 1 => (1i32 << 24)..(1 << 25), 1 => any::<i32>()].boxed()
}

/// `trunc(f32(trunc(f64(x) * s)) * 4.0) & 0xFFF`.
fn quarter(x: i32, s: f64) -> u32 {
    let t = fpu::trunc_w_d(f64::from(x) * s);
    fpu::trunc_w_s(fpu::cvt_s_w(t, fpu::NEAREST) * 4.0) & 0xFFF
}

/// One `func_80086EB4` case: record `i`, the screen halfwords, the
/// rectangle, the normalisation halfword, the view matrix and ring index
/// for the projection.
fn scissor_case(seed: u64, i: u32, screen: (i16, i16), rect: [i32; 4], norm: u16, view: [f32; 16], index: u32) -> Result<(), TestCaseError> {
    let mut s = state(seed);
    let r = RECORDS + 0x170 * i;
    s.randomise_memory(seed ^ 0x6EB4, r, 0x170);
    for (k, c) in rect.iter().enumerate() {
        wr(&mut s, r + 0x20 + 4 * k as u32, *c as u32);
    }
    wh(&mut s, r + 0x130, norm);
    wh(&mut s, SCREEN, screen.0 as u16);
    wh(&mut s, SCREEN + 2, screen.1 as u16);
    for (k, x) in view.iter().enumerate() {
        wf(&mut s, VIEW + 4 * k as u32, *x);
    }
    wr(&mut s, RING_INDEX, index);
    wr(&mut s, PP, DL);
    s.ctx.gpr[A0] = sext(i);
    let mut w = s.clone();
    saves(&mut w, &s, 0x18, &[(0x14, RA), (0x18, A0)]);
    let append = |w: &mut State, a: u32, b: u32| {
        let dl = word(w, PP);
        wr(w, PP, dl + 8);
        wr(w, dl, a);
        wr(w, dl + 4, b);
    };
    append(&mut w, 0xDC08_0008, r + 0x10);
    let sx = f64::from(half(&w, SCREEN) as i16) / 320.0;
    let sy = f64::from(half(&w, SCREEN + 2) as i16) / 240.0;
    let c = |k: u32, sc: f64| quarter(word(&w, r + 0x20 + 4 * k) as i32, sc);
    let (x0, y0, x1, y1) = (c(0, sx), c(1, sy), c(2, sx), c(3, sy));
    append(&mut w, 0xED00_0000 | x0 << 12 | y0, x1 << 12 | y1);
    let n = u32::from(half(&w, r + 0x130));
    append(&mut w, 0xDB0E_0000, n);
    call_c(&mut w, 0x18, &[(A0, sext(PP))], imports::func_80038D5C);
    let after = run("func_80086EB4", misc::func_80086EB4, &s)?;
    same_memory(&after, &w)?;
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// Records 0..3 (and a few further), the screen 320x240, 640x480 or
    /// any halfwords (negative, zero), rectangles on screen and far off,
    /// any normalisation halfword.
    #[test]
    fn func_80086EB4(seed: u64, i in prop_oneof![4 => 0u32..4, 1 => 0u32..16], screen in prop_oneof![Just((320i16, 240i16)), Just((640i16, 480i16)), any::<(i16, i16)>()], rect in prop::array::uniform4(coord()), norm: u16, view in prop::array::uniform16(bounded()), index in 0u32..3072) {
        scissor_case(seed, i, screen, rect, norm, view, index)?;
    }
}

/// Screen widths and rectangle x coordinates where `x * (h / 320)` and `x *
/// (h * (1 / 320))` truncate to different integers (the two doubles differ
/// by an ulp and an integer lies between the products), searched at test
/// time; each case puts one in `x0` and `x1` (with a height of 240).
#[test]
fn func_80086EB4_divide() {
    let mut found = Vec::new();
    'h: for h in 1i16..2000 {
        let (a, b) = (f64::from(h) / 320.0, f64::from(h) * (1.0 / 320.0));
        if a == b {
            continue;
        }
        for x in 1i32..5000 {
            if quarter(x, a) != quarter(x, b) {
                found.push((h, x));
                if found.len() % 8 == 0 {
                    continue 'h;
                }
            }
        }
    }
    assert!(found.len() >= 64, "only {} separators", found.len());
    for (k, &(h, x)) in found.iter().take(64).enumerate() {
        scissor_case(k as u64, k as u32 % 4, (h, 240), [x, 7, x, 200], 1, [0.5f32; 16], 7).unwrap();
    }
}
