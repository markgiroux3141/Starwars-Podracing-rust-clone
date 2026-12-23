//! Depth 3 at 0x80045004..0x80051934 (game::misc): a pod's start-up sounds,
//! a pod's part paths, the race's racer slots, a random line-up and a
//! random sign. Recompiled C vs Rust with the callees as C (osGetCount as
//! the hw double under the random number generator's first call). The
//! models replay the callees' C on a copy of the state in the same order
//! with the same arguments (and the s registers and callee-saved FPRs the
//! port holds), adding the functions' own loads and stores; whole RDRAM
//! (and `v0` or `f0` where there is a result) is compared.

// Tests are named after the functions (func_80045004), capitals included.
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

fn byte(s: &State, a: u32) -> u8 {
    (word(s, a & !3) >> (8 * (3 - (a & 3)))) as u8
}

/// A byte loaded with `lb`.
fn sb8(s: &State, a: u32) -> i32 {
    i32::from(byte(s, a) as i8)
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
    s.randomise_memory(seed ^ 0x5004, SP_AT - 0x600, 0x640);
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

/// FPR `r` with its low word set to `v` and its high word as in `s` (the
/// port sets single-precision constants with `mtc1`).
fn low(s: &State, r: usize, v: u32) -> u64 {
    (s.ctx.fpr[r].u64 & !0xFFFF_FFFF) | u64::from(v)
}

fn set_fprs(w: &mut State, f: &[(usize, u64)]) {
    for &(r, v) in f {
        w.ctx.fpr[r].u64 = v;
    }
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

/// The generator's next state and output from state `x` (seeded).
fn step(x: u32) -> (u32, u32) {
    let x = x.wrapping_mul(MUL).wrapping_add(0x3039);
    (x, if x == 0x8000_0000 { 0 } else { (x as i32).wrapping_abs() as u32 })
}

/// `trunc(f32(v) / 2^31 * k)` as the C computes it (round to nearest
/// conversion, f32 arithmetic, truncation).
fn scaled(v: u64, k: f32) -> i32 {
    let r = (v as u32 as i32) as f32 / 2_147_483_648.0f32;
    (r * k) as i32
}

/// Seeds the generator so that output `nth` (0-based, when seeded) is
/// `x`, or sets the state as given.
fn seed_rng(s: &mut State, seeded: bool, state0: u32, force: Option<(u32, u32)>) {
    wb(s, SEEDED, u8::from(seeded));
    let x0 = match (seeded, force) {
        (true, Some((nth, x))) => {
            // The state whose (nth + 1)-th step outputs x: x is the state
            // after that step (outputs are |state|).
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

// ---- func_80045004: a pod's start-up sounds ----

const PO: u32 = 0x8030_0000;
const NODES: u32 = 0x8030_4000;
const SOUND_SLOTS: u32 = 0x800D_2038;

#[derive(Clone, Debug)]
struct Node {
    kind: u8,
    pivot: bool,
    m: [f32; 12],
    p: [f32; 3],
}

fn node() -> BoxedStrategy<Node> {
    let entry = prop_oneof![3 => -1.0f32..1.0, 1 => (-2i32..=2).prop_map(|n| n as f32)];
    (0u8..4, any::<bool>(), prop::array::uniform12(entry), prop::array::uniform3(fin()))
        .prop_map(|(kind, pivot, mut m, p)| {
            for t in &mut m[9..] {
                *t *= 50.0;
            }
            Node { kind, pivot, m, p }
        })
        .boxed()
}

/// Eight nodes at NODES (0x60 apart): types 0xD064, 0xD065 (transforms),
/// 0x5064 (skipped), 0x3064; bit 4 of the halfword only on 0xD065 nodes,
/// which are their own pivot (so func_80083190's uninitialised first pivot
/// is never read).
fn write_nodes(s: &mut State, nodes: &[Node]) {
    for (k, n) in nodes.iter().enumerate() {
        let a = NODES + 0x60 * k as u32;
        let t = [0xD064u32, 0xD065, 0x5064, 0x3064][n.kind as usize];
        wr(s, a, t);
        let h = (word(s, a + 0xC) >> 16) as u16 & !0x10;
        wh(s, a + 0xC, if t == 0xD065 && n.pivot { h | 0x10 } else { h });
        for (j, x) in n.m.iter().enumerate() {
            wf(s, a + 0x1C + 4 * j as u32, *x);
        }
        for (j, x) in n.p.iter().enumerate() {
            wf(s, a + 0x4C + 4 * j as u32, *x);
        }
    }
}

/// A list of up to three nodes (indices into the eight), null-terminated.
fn write_list(s: &mut State, at: u32, list: &[u8]) {
    for (k, &i) in list.iter().enumerate() {
        wr(s, at + 4 * k as u32, NODES + 0x60 * u32::from(i));
    }
    wr(s, at + 4 * list.len() as u32, 0);
}

#[derive(Clone, Debug)]
struct SoundsCase {
    seed: u64,
    /// Per entry: 0 a zero flag word, else a nonzero one.
    flags: [u8; 6],
    nodes: Vec<Node>,
    lists: Vec<Vec<u8>>,
    /// The floats at `o + 0xB7C` (any bits: only compared).
    floats: [u32; 6],
    k: Option<f32>,
}

fn sounds_strategy() -> BoxedStrategy<SoundsCase> {
    (
        any::<u64>(),
        prop::array::uniform6(prop_oneof![1 => Just(0u8), 3 => Just(1u8)]),
        prop::collection::vec(node(), 8),
        prop::collection::vec(prop_oneof![1 => Just(vec![]), 4 => prop::collection::vec(0u8..8, 1..4)], 6),
        prop::array::uniform6(prop_oneof![2 => fin().prop_map(f32::to_bits), 1 => any::<u32>(), 1 => Just(0x8000_0000u32), 1 => Just(0u32)]),
        prop::option::of(prop_oneof![fin(), Just(0.0f32)]),
    )
        .prop_map(|(seed, flags, nodes, lists, floats, k)| SoundsCase { seed, flags, nodes, lists, floats, k })
        .boxed()
}

fn sounds_state(c: &SoundsCase) -> State {
    let mut s = state(c.seed);
    s.randomise_memory(c.seed ^ 0x4500, PO, 0xC00);
    // The sound slots and the request's globals (fade byte, volumes,
    // stereo flag, frame counter).
    s.randomise_memory(c.seed ^ 0x2038, SOUND_SLOTS, 0x100);
    s.randomise_memory(c.seed ^ 0xB77C, 0x8009_B77C, 4);
    s.randomise_memory(c.seed ^ 0x3684, 0x8011_3684, 8);
    s.randomise_memory(c.seed ^ 0x0BE8, 0x8012_0BE8, 4);
    for (i, &f) in c.flags.iter().enumerate() {
        let a = PO + 0xEC + 4 * i as u32;
        let x = word(&s, a);
        wr(&mut s, a, if f == 0 { 0 } else { x | 1 << (x % 32) });
        write_list(&mut s, PO + 0x7C4 + 0x30 * i as u32, &c.lists[i]);
        wr(&mut s, PO + 0xB7C + 4 * i as u32, c.floats[i]);
    }
    write_nodes(&mut s, &c.nodes);
    if let Some(k) = c.k {
        wf(&mut s, 0x800A_81E0, k);
    }
    s.ctx.gpr[A0] = sext(PO);
    s
}

fn sounds_model(s: &State) -> State {
    let mut w = s.clone();
    let fr = SP_AT - 0xC8;
    saves(&mut w, s, 0xC8, &[(0x54, S2), (0x64, RA), (0x60, S5), (0x5C, S4), (0x58, S3), (0x50, S1), (0x4C, S0)]);
    for (off, r) in [(0x40, 30), (0x38, 28), (0x30, 26), (0x28, 24), (0x20, 22), (0x18, 20)] {
        save_fpr(&mut w, s, fr + off, r);
    }
    let o = s.ctx.gpr[A0] as u32;
    wr(&mut w, fr + 0x10, 1);
    call_c(&mut w, 0xC8, &[(S2, sext(o)), (A0, 0x93), (A1, 6), (A2, bits(0.25)), (A3, bits(0.8))], imports::func_80008B14);
    let held_f = [(20, low(s, 20, 30.0f32.to_bits())), (26, low(s, 26, 0)), (28, low(s, 28, 10.0f32.to_bits()))];
    for i in 0..6u32 {
        if word(&w, o + 0xEC + 4 * i) == 0 {
            continue;
        }
        set_fprs(&mut w, &held_f);
        let held = [(S0, u64::from(i)), (S1, sext(o + 4 * i)), (S2, sext(o)), (S3, 0x30), (S4, sext(fr + 0x74)), (S5, 6)];
        let args = [(A0, sext(o + 0x7C4 + 0x30 * i)), (A1, sext(fr + 0x74))];
        call_c(&mut w, 0xC8, &[&held[..], &args[..]].concat(), imports::func_80083190);
    }
    set_fprs(&mut w, &held_f);
    let held = [(S0, 6), (S1, sext(o + 0x18)), (S2, sext(o)), (S3, 0x30), (S4, sext(fr + 0x74)), (S5, 6)];
    wr(&mut w, fr + 0x10, 1);
    call_c(&mut w, 0xC8, &[&held[..], &[(A0, 0x7E), (A1, 7), (A2, bits(0.25)), (A3, bits(0.3))][..]].concat(), imports::func_80008B14);
    wr(&mut w, fr + 0x10, 1);
    call_c(&mut w, 0xC8, &[&held[..], &[(A0, 0x78), (A1, 7), (A2, bits(0.25)), (A3, bits(0.5))][..]].concat(), imports::func_80008B14);
    w
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(192))]

    /// Six entries with random flags and lists (empty ones among them),
    /// nodes of every kind, any float bits at `o + 0xB7C`, the sound slots
    /// and globals random, `K` perturbed.
    #[test]
    fn func_80045004(c in sounds_strategy()) {
        let s = sounds_state(&c);
        let want = sounds_model(&s);
        let after = run("func_80045004", misc::func_80045004, &s)?;
        same_memory(&after, &want)?;
    }
}

/// The requests' volumes 0.8 (slot 0) and 0.3 (slot 1) against their
/// neighbours below: with both volume bytes 255, fade 0 and free slots, a
/// slot's volume is `trunc(v K)`; `K` is searched (at test time) so that
/// `v K` rounds onto an integer that the neighbour's product misses.
#[test]
fn func_80045004_volume() {
    let mut found = 0;
    for (v, slot) in [(0.8f32, 0u32), (0.3, 1)] {
        let below = f32::from_bits(v.to_bits() - 1);
        for n in [1000i32, 3000, 77777] {
            let k0 = n as f32 / v;
            let Some(k) = (-64i32..64).map(|d| f32::from_bits((k0.to_bits() as i32 + d) as u32)).find(|&k| (v * k) as i32 != (below * k) as i32) else { continue };
            found += 1;
            for seed in 0..4u64 {
                let c = SoundsCase { seed, flags: [0; 6], nodes: vec![], lists: vec![vec![]; 6], floats: [0; 6], k: Some(k) };
                let mut s = sounds_state(&c);
                for slot in 0..8u32 {
                    let r = SOUND_SLOTS + 0x20 * slot;
                    wr(&mut s, r, u32::MAX);
                    wr(&mut s, r + 4, 0);
                    wr(&mut s, r + 8, 0);
                    wr(&mut s, r + 0x10, 0);
                }
                wb(&mut s, 0x8011_3685, 0xFF);
                wb(&mut s, 0x8011_3686, 0xFF);
                wb(&mut s, 0x8009_B77F, 0);
                let want = sounds_model(&s);
                assert_eq!(word(&want, SOUND_SLOTS + 0x20 * slot + 0x18), (v * k) as i32 as u32);
                let after = compare("func_80045004", misc::func_80045004, &s).unwrap_or_else(|e| panic!("{e}"));
                same_memory(&after, &want).unwrap_or_else(|e| panic!("{e}"));
            }
        }
    }
    assert!(found >= 4, "{found}");
}

/// The ROM's sound constant `K` (used unperturbed in about half the cases)
/// is finite.
#[test]
fn func_80045004_rom_constant() {
    assert!(f32::from_bits(rom_word(0x800A_81E0)).is_finite());
}

// ---- func_80045F60: a pod's part paths ----

const TNODES: u32 = 0x8032_0000;
const LEAF: u32 = TNODES + 0x100 * 8;
const TYPES: [u32; 8] = [0x5064, 0xD064, 0xD065, 0x3064, 0x8001, 0x5066, 0x4000, 0xC000];
const RECS: u32 = 0x8031_0000;
/// (the word of the record, the list's offset in `o`)
const PART_LISTS: [(u32, u32); 9] = [(0, 0x104), (0x10, 0x224), (0x20, 0x344), (8, 0x464), (0x18, 0x584), (0xC, 0x6A4), (0x1C, 0x7C4), (0x28, 0x8E4), (0x2C, 0xA04)];

#[derive(Clone, Debug)]
struct TNode {
    ty: u8,
    kids: Vec<(bool, u32)>,
}

fn tnode() -> BoxedStrategy<TNode> {
    (0u8..8, prop::collection::vec((prop::bool::weighted(0.2), 0u32..64), 0..4)).prop_map(|(ty, kids)| TNode { ty, kids }).boxed()
}

fn tnode_at(i: u32) -> u32 {
    TNODES + 0x100 * i
}

/// Node `i` at `TNODES + 0x100 i`: the type word, the child count at
/// `+0x14` and list pointer at `+0x18` (to `+0xC0`). Children are null or
/// later nodes (the last node's go to a childless leaf of type 0x3064), so
/// every walk ends.
fn tree(s: &mut State, nodes: &[TNode]) {
    wr(s, LEAF, 0x3064);
    wr(s, LEAF + 0x14, 0);
    let len = nodes.len() as u32;
    for (i, nd) in nodes.iter().enumerate() {
        let i = i as u32;
        let n = tnode_at(i);
        wr(s, n, TYPES[nd.ty as usize]);
        wr(s, n + 0x14, nd.kids.len() as u32);
        wr(s, n + 0x18, n + 0xC0);
        for (j, &(null, pick)) in nd.kids.iter().enumerate() {
            let c = if null {
                0
            } else if i + 1 < len {
                tnode_at(i + 1 + pick % (len - i - 1))
            } else {
                LEAF
            };
            wr(s, n + 0xC0 + 4 * j as u32, c);
        }
    }
}

/// One of the nodes, the leaf, an address no node has, or 0.
fn target(len: usize, k: u32) -> u32 {
    let len = len as u32;
    match k % (len + 3) {
        x if x < len => tnode_at(x),
        x if x == len => LEAF,
        x if x == len + 1 => 0x8031_8000,
        _ => 0,
    }
}

#[derive(Clone, Debug)]
struct PathsCase {
    seed: u64,
    nodes: Vec<TNode>,
    null_root: bool,
    targets: Vec<u32>,
    /// A record placed inside the lists (entry, word offset from `o +
    /// 0x104`), so the paths written overwrite later ids.
    inside: Option<(usize, u32)>,
}

fn paths_strategy() -> BoxedStrategy<PathsCase> {
    (
        any::<u64>(),
        prop::collection::vec(tnode(), 1..7),
        prop::bool::weighted(0.1),
        prop::collection::vec(any::<u32>(), 54),
        prop::option::weighted(0.3, (0usize..6, 0u32..(0x900 / 4))),
    )
        .prop_map(|(seed, nodes, null_root, targets, inside)| PathsCase { seed, nodes, null_root, targets, inside })
        .boxed()
}

fn paths_state(c: &PathsCase) -> State {
    let mut s = state(c.seed);
    s.randomise_memory(c.seed ^ 0x5F60, PO, 0xC00);
    s.randomise_memory(c.seed ^ 0x1000, RECS, 0x200);
    tree(&mut s, &c.nodes);
    wr(&mut s, PO + 0xC8, if c.null_root { 0 } else { TNODES });
    for i in 0..6 {
        let rec = match c.inside {
            Some((e, off)) if e == i => PO + 0x104 + 4 * off,
            _ => RECS + 0x40 * i as u32,
        };
        wr(&mut s, PO + 0xEC + 4 * i as u32, rec);
        for (j, (k, _)) in PART_LISTS.iter().enumerate() {
            wr(&mut s, rec + k, target(c.nodes.len(), c.targets[9 * i + j]));
        }
    }
    s.ctx.gpr[A0] = sext(PO);
    s
}

fn paths_model(s: &State) -> State {
    let mut w = s.clone();
    let fr = SP_AT - 0x78;
    saves(&mut w, s, 0x78, &[(0x38, FP), (0x34, S7), (0x30, S6), (0x2C, S5), (0x28, S4), (0x24, S3), (0x20, S2), (0x1C, S1), (0x18, S0), (0x3C, RA)]);
    let o = s.ctx.gpr[A0] as u32;
    for i in 0..6u32 {
        let d = 0x30 * i;
        wr(&mut w, fr + 0x44, o + 0xA04 + d);
        wr(&mut w, fr + 0x48, o + 0x8E4 + d);
        wr(&mut w, fr + 0x4C, o + 0x7C4 + d);
        let held = [(S0, sext(o + 4 * i)), (S1, sext(o)), (S2, u64::from(d)), (S3, sext(o + 0x104 + d)), (S4, sext(o + 0x224 + d)), (S5, sext(o + 0x344 + d)), (S6, sext(o + 0x464 + d)), (S7, sext(o + 0x584 + d)), (FP, sext(o + 0x6A4 + d))];
        for (k, list) in PART_LISTS {
            let e = word(&w, o + 0xEC + 4 * i);
            let root = word(&w, o + 0xC8);
            let t = word(&w, e + k);
            let args = [(A0, sext(t)), (A1, sext(root)), (A2, sext(o + list + d)), (A3, 0xC)];
            call_c(&mut w, 0x78, &[&held[..], &args[..]].concat(), imports::func_80083134);
        }
    }
    wr(&mut w, fr + 0x44, o + 0xA04 + 0x120);
    wr(&mut w, fr + 0x48, o + 0x8E4 + 0x120);
    wr(&mut w, fr + 0x4C, o + 0x7C4 + 0x120);
    w
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(192))]

    /// Random trees (a null root sometimes), targets found or not (nodes,
    /// the leaf, a stray address, 0), and a record placed inside the lists
    /// so that paths overwrite its later ids.
    #[test]
    fn func_80045F60(c in paths_strategy()) {
        let s = paths_state(&c);
        let want = paths_model(&s);
        let after = run("func_80045F60", misc::func_80045F60, &s)?;
        same_memory(&after, &want)?;
    }
}

/// The call order: entry 0's record placed so that its word `+0x18` is
/// the first word of the list `o + 0x464`, which the fourth call writes
/// just before the fifth reads that id (and its other words over lists
/// filled later). Checks that the path really overwrote the id in some
/// cases.
#[test]
fn func_80045F60_order() {
    use proptest::strategy::ValueTree;
    use proptest::test_runner::TestRunner;
    let mut runner = TestRunner::deterministic();
    let off = (0x464 - 0x18 - 0x104) / 4;
    let mut overwritten = 0;
    for _ in 0..64 {
        let mut c = paths_strategy().new_tree(&mut runner).unwrap().current();
        c.null_root = false;
        c.inside = Some((0, off));
        let s = paths_state(&c);
        let e = PO + 0x104 + 4 * off;
        let id = word(&s, e + 0x18);
        let want = paths_model(&s);
        let mut probe = s.clone();
        // The id as the fifth call reads it: after the fourth call's path.
        let regs = [(A0, sext(word(&s, e + 8))), (A1, sext(TNODES)), (A2, sext(PO + 0x464)), (A3, 0xC)];
        call_c(&mut probe, 0x78, &regs, imports::func_80083134);
        overwritten += usize::from(word(&probe, e + 0x18) != id);
        let after = compare("func_80045F60", misc::func_80045F60, &s).unwrap_or_else(|d| panic!("{d}"));
        same_memory(&after, &want).unwrap_or_else(|d| panic!("{d}"));
    }
    assert!(overwritten > 10, "{overwritten}");
}

// ---- func_8004F790: the race's racer slots ----

const RO: u32 = 0x8030_0000;
const SLOT0: u32 = 0x8011_8F90;
const SAVES: u32 = 0x8011_3E60;
const DEFAULTS: u32 = 0x800A_3BF0;
const STATS: u32 = 0x800A_368C;
const ROWS: u32 = 0x800A_31E0;
const KEYS: u32 = 0x800A_21B8;
const AAII: u32 = 0x4141_4949;
const LOCL: u32 = 0x4C6F_636C;
/// Draws the model allows before it gives up on a case (the C would draw
/// on until every slot has a distinct racer).
const DRAWS: usize = 400;
/// Words of a stats row that no float code reads (the callees use `+0`,
/// `+4`, `+0xC`, `+0x10`, `+0x14`, `+0x24`, `+0x2C`): perturbed freely.
const FREE: [u32; 8] = [0x8, 0x18, 0x1C, 0x20, 0x28, 0x30, 0x34, 0x38];

#[derive(Clone, Debug)]
struct Roster {
    seed: u64,
    go: u64,
    p: i8,
    n: i8,
    mode: u32,
    /// The bytes at `o + 0x72` (the players' reduced to 0..=23 in mode 0).
    picks: Vec<u8>,
    b5d: u8,
    /// The key byte for `[o + 0x5D]`: 0 the ROM's, 1 equal to `c_0`, 2
    /// `key_byte`.
    key: u8,
    key_byte: u8,
    seeded: bool,
    state0: u32,
    force: Option<(u32, u32)>,
    count0: u32,
    perturb: bool,
}

fn edge() -> BoxedStrategy<u32> {
    prop_oneof![Just(0x7FFF_FFFFu32), Just(0x8000_0001u32), Just(0x7FFF_FFC0u32), Just(0x7FFF_FFBFu32), Just(0u32), Just(0x8000_0000u32)].boxed()
}

fn roster_strategy() -> BoxedStrategy<Roster> {
    (
        (
            any::<u64>(),
            prop_oneof![1 => Just(0u64), 1 => Just(1u64 << 40), 8 => any::<u64>().prop_map(|v| v | 1)],
            prop_oneof![6 => 0i8..=4, 1 => -3i8..0, 1 => 5i8..=8],
            prop_oneof![6 => 0i8..=12, 1 => -2i8..0, 1 => 13i8..=17],
        ),
        (
            prop_oneof![2 => Just(0u32), 1 => Just(1u32), 2 => Just(2u32), 1 => any::<u32>()],
            prop::collection::vec(prop_oneof![3 => 0u8..=23, 1 => any::<u8>()], 24),
            prop_oneof![2 => 0u8..8, 1 => any::<u8>()],
        ),
        (0u8..3, any::<u8>(), prop::bool::weighted(0.8), any::<u32>(), prop::option::weighted(0.2, (0u32..3, edge())), any::<u32>(), any::<bool>()),
    )
        .prop_map(|((seed, go, p, n), (mode, picks, b5d), (key, key_byte, seeded, state0, force, count0, perturb))| Roster {
            seed,
            go,
            p,
            n,
            mode,
            picks,
            b5d,
            key,
            key_byte,
            seeded,
            state0,
            force,
            count0,
            perturb,
        })
        .boxed()
}

fn roster_state(r: &Roster) -> State {
    let mut s = state(r.seed);
    s.randomise_memory(r.seed ^ 0xF790, RO, 0x100);
    s.randomise_memory(r.seed ^ 0x8F90, SLOT0, 0x88 * 18);
    s.randomise_memory(r.seed ^ 0x9838, 0x8011_9838, 0x40);
    s.randomise_memory(r.seed ^ 0x3E60, SAVES, 0x2C * 9);
    wb(&mut s, RO + 0x70, r.p as u8);
    wb(&mut s, RO + 0x71, r.n as u8);
    wr(&mut s, RO + 0x64, r.mode);
    wb(&mut s, RO + 0x5D, r.b5d);
    for (j, &c) in r.picks.iter().enumerate() {
        // Only "Locl" slots (players in mode 0) need racers in 0..=23.
        let local = (j as i32) < i32::from(r.p) && r.mode == 0;
        wb(&mut s, RO + 0x72 + j as u32, if local { c % 24 } else { c });
    }
    seed_rng(&mut s, r.seeded, r.state0, r.force);
    let c0 = if r.mode == 2 && r.seeded {
        let (_, v) = step(word(&s, RSTATE));
        scaled(u64::from(v), 23.0) as u8
    } else {
        byte(&s, RO + 0x72)
    };
    let key_at = KEYS.wrapping_add(12u32.wrapping_mul(i32::from(r.b5d as i8) as u32)) + 0xA;
    match r.key {
        1 => wb(&mut s, key_at, c0),
        2 => wb(&mut s, key_at, r.key_byte),
        _ => {}
    }
    if r.perturb {
        let mut x = r.seed as u32 | 1;
        for c in 0..24 {
            for off in FREE {
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                wr(&mut s, STATS + 0x3C * c + off, x);
            }
        }
    }
    (s.ctx.gpr[A0], s.ctx.gpr[A1]) = (sext(RO), r.go);
    s
}

/// What a case of [`roster_model`] went through.
#[derive(Default, Debug)]
struct Seen {
    draws: usize,
    again: usize,
    forced: usize,
    tie: usize,
    c23: usize,
    ai: usize,
    local: usize,
    local_saved: usize,
    chosen: usize,
    wide: bool,
}

fn roster_model(s: &State) -> Option<(State, Seen)> {
    let mut w = s.clone();
    let fr = SP_AT - 0xD0;
    saves(&mut w, s, 0xD0, &[(0x30, S2), (0x38, S4), (0x4C, RA), (0x48, FP), (0x44, S7), (0x40, S6), (0x3C, S5), (0x34, S3), (0x2C, S1), (0x28, S0)]);
    save_fpr(&mut w, s, fr + 0x20, 22);
    save_fpr(&mut w, s, fr + 0x18, 20);
    let mut seen = Seen::default();
    if s.ctx.gpr[A1] == 0 {
        return Some((w, seen));
    }
    let o = s.ctx.gpr[A0] as u32;
    let g = &s.ctx.gpr;
    let p = sb8(&w, o + 0x70);
    let mut m = 0x0FFF_FFFFu64;
    for j in 0..p.max(0) as u32 {
        m |= sext(word(&w, SAVES + 0x2C * j + 0x14));
    }
    if word(&w, o + 0x64) == 2 {
        let v = call_c(&mut w, 0xD0, &[(S2, m), (S4, sext(o))], imports::func_80082BE0);
        let c = scaled(v, 23.0);
        seen.c23 += usize::from(c == 23);
        wb(&mut w, o + 0x72, c as u8);
    }
    let fl = [(20, low(s, 20, 0x4F00_0000)), (22, low(s, 22, 0x41B8_0000))];
    // What the port holds in s0, s2, s3, s5, s6, fp after step 3.
    let mut held = (g[S0], m, g[S3], g[S5], g[S6], g[FP]);
    let mut i = p;
    if i < sb8(&w, o + 0x71) {
        loop {
            seen.draws += 1;
            if seen.draws > DRAWS {
                return None;
            }
            set_fprs(&mut w, &fl);
            let regs = [(S0, 0), (S1, sext(i as u32)), (S2, m), (S3, sext(o.wrapping_add(i as u32))), (S4, sext(o)), (S5, 1), (S6, sext(KEYS)), (S7, 12)];
            let v = call_c(&mut w, 0xD0, &regs, imports::func_80082BE0);
            let c = scaled(v, 23.0);
            seen.c23 += usize::from(c == 23);
            let at = o.wrapping_add(0x72).wrapping_add(i as u32);
            wb(&mut w, at, c as u8);
            let mut forced = false;
            if i == 1 {
                let b = sb8(&w, o + 0x5D);
                let key = sb8(&w, KEYS.wrapping_add(12u32.wrapping_mul(b as u32)) + 0xA);
                if sb8(&w, o + 0x72) != key {
                    wb(&mut w, at, key as u8);
                    forced = true;
                    seen.forced += 1;
                } else {
                    seen.tie += 1;
                }
            }
            let mut again = false;
            if !forced && i > 0 {
                let cur = sb8(&w, at);
                let bit = (1u32 << (cur as u32 & 31)) & m as u32;
                for j in 0..i as u32 {
                    if sb8(&w, o + 0x72 + j) == cur || bit == 0 {
                        again = true;
                    }
                }
            }
            if again {
                seen.again += 1;
                continue;
            }
            i += 1;
            if i >= sb8(&w, o + 0x71) {
                break;
            }
        }
        held = (0, m, sext(o.wrapping_add(i as u32)), 1, sext(KEYS), g[FP]);
    }
    let mut k: i16 = 0;
    if sb8(&w, o + 0x71) > 0 {
        let mut i = 0u32;
        loop {
            let slot = SLOT0 + 0x88 * i;
            let cursor = fr + 0x94 + 4 * i;
            seen.wide |= i >= 15;
            wr(&mut w, cursor, i);
            wr(&mut w, slot + 0xC, if i < 2 { SAVES + 0x2C * i } else { 0 });
            wr(&mut w, slot, i);
            if (i as i32) < sb8(&w, o + 0x70) {
                wr(&mut w, slot + 4, LOCL);
                if word(&w, o + 0x64) != 0 {
                    wr(&mut w, slot + 4, AAII);
                }
            } else {
                wr(&mut w, slot + 4, AAII);
            }
            let x = word(&w, slot + 8) & !1;
            wr(&mut w, slot + 8, x);
            if (i as i32) < sb8(&w, o + 0x70) {
                wb(&mut w, slot + 0x10, k as u8);
                wb(&mut w, slot + 0x11, k as u8);
                k = k.wrapping_add(1);
            }
            let wi = word(&w, cursor);
            wr(&mut w, slot + 0x14, wi);
            let c = sb8(&w, o + 0x72 + i);
            wr(&mut w, slot + 0x18, ROWS.wrapping_add(52u32.wrapping_mul(c as u32)));
            if word(&w, slot + 4) == AAII {
                seen.ai += 1;
                for j in 0..15 {
                    let v = word(&w, DEFAULTS + 4 * j);
                    wr(&mut w, slot + 0x1C + 4 * j, v);
                }
                for off in [0x28, 0x30, 0x38] {
                    let c = sb8(&w, o + 0x72 + i);
                    let v = word(&w, STATS.wrapping_add(0x3Cu32.wrapping_mul(c as u32)) + off);
                    wr(&mut w, slot + 0x1C + off, v);
                }
            } else {
                seen.local += 1;
                let rec = word(&w, slot + 0xC);
                seen.local_saved += usize::from(rec != 0);
                for j in 0..7 {
                    let (l, cn) = if rec == 0 { (0, 0xFF) } else { (byte(&w, rec + 0x1D + j), byte(&w, rec + 0x24 + j)) };
                    wb(&mut w, fr + 0x70 + j, l);
                    wb(&mut w, fr + 0x68 + j, cn);
                }
                let c = sb8(&w, o + 0x72 + i);
                if !(0..=23).contains(&c) {
                    return None;
                }
                seen.c23 += usize::from(c == 23);
                let r = STATS + 0x3C * c as u32;
                wr(&mut w, fr + 0x7C, r);
                wr(&mut w, fr + 0x5C, cursor);
                set_fprs(&mut w, &fl);
                let regs = [
                    (S0, sext(slot)),
                    (FP, sext(slot + 0x1C)),
                    (S1, u64::from(i)),
                    (S2, 0xFF),
                    (S3, sext(o + i)),
                    (S4, sext(o)),
                    (S5, sext(fr + 0x70)),
                    (S6, sext(fr + 0x68)),
                    (S7, k as i64 as u64),
                ];
                call_c(&mut w, 0xD0, &[&regs[..], &[(A0, sext(slot + 0x1C)), (A1, sext(r)), (A2, sext(fr + 0x70)), (A3, sext(fr + 0x68))][..]].concat(), imports::func_80032F2C);
                call_c(&mut w, 0xD0, &[&regs[..], &[(A0, sext(0x8011_9838)), (A1, sext(r))][..]].concat(), imports::func_800320E0);
                call_c(&mut w, 0xD0, &[&regs[..], &[(A0, sext(0x8011_9858)), (A1, sext(slot + 0x1C))][..]].concat(), imports::func_800320E0);
            }
            i += 1;
            if (i as i32) >= sb8(&w, o + 0x71) {
                break;
            }
        }
        held = (sext(SLOT0 + 0x88 * i), 0xFF, sext(o + i), sext(fr + 0x70), sext(fr + 0x68), sext(SLOT0 + 0x1C + 0x88 * i));
    }
    set_fprs(&mut w, &fl);
    let (h0, h2, h3, h5, h6, hfp) = held;
    let regs = [(S0, h0), (S1, 0), (S2, h2), (S3, h3), (S4, sext(o)), (S5, h5), (S6, h6), (S7, k as i64 as u64), (FP, hfp), (A0, sext(o))];
    let v = call_c(&mut w, 0xD0, &regs, imports::func_8004FE30);
    if sb8(&w, o + 0x71) > 0 {
        let mut i = 0u32;
        loop {
            let a = SLOT0 + 0x88 * i;
            let x = word(&w, a + 8);
            if v == u64::from(i) {
                seen.chosen += 1;
                wr(&mut w, a + 8, x | 0x20);
            } else {
                wr(&mut w, a + 8, x & !0x20);
            }
            i += 1;
            if (i as i32) >= sb8(&w, o + 0x71) {
                break;
            }
        }
    }
    Some((w, seen))
}

fn roster_case(r: &Roster) -> Result<Option<Seen>, TestCaseError> {
    let _count = hw::install_count(vec![r.count0]);
    let s = roster_state(r);
    let Some((want, seen)) = roster_model(&s) else { return Ok(None) };
    let after = run("func_8004F790", misc::func_8004F790, &s)?;
    same_memory(&after, &want)?;
    prop_assert_eq!(after.ctx.gpr[V0], sext(SLOT0));
    Ok(Some(seen))
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(384))]

    /// `go` zero or not (also only high bits), players from -3 to 8, racers
    /// from -2 to 17, every mode, the players' racers 0..=23 and the others
    /// any byte, the key byte from the ROM, equal to `c_0` or random, the
    /// stats rows' free words perturbed, the generator seeded or not and
    /// forced outputs at the conversion's edges.
    #[test]
    fn func_8004F790(r in roster_strategy()) {
        let seen = roster_case(&r)?;
        prop_assume!(seen.is_some());
    }
}

/// Steered cases: a first, second or third output of `0x7FFFFFFF` or
/// `0x7FFFFFC0` (23, one past the racers), `0x7FFFFFBF` (22) or
/// `0x80000000` (0), with and without a first player's random racer (mode
/// 2); the key tie at slot 1; negative player counts; more than 15 racers;
/// players beyond the racers; no racers; `go` zero.
#[test]
fn func_8004F790_edges() {
    let base = Roster {
        seed: 7,
        go: 1,
        p: 1,
        n: 6,
        mode: 0,
        picks: (0..24).map(|j| (5 * j as u8) % 23).collect(),
        b5d: 2,
        key: 0,
        key_byte: 0,
        seeded: true,
        state0: 0x1234_5678,
        force: None,
        count0: 1,
        perturb: false,
    };
    let mut ran = 0;
    let mut c23 = 0;
    for force in [(0u32, 0x7FFF_FFFFu32), (1, 0x7FFF_FFC0), (0, 0x7FFF_FFBF), (1, 0x8000_0000), (2, 0x7FFF_FFFF)] {
        for (mode, p) in [(0u32, 1i8), (2, 1), (0, 0), (1, 2)] {
            let r = Roster { force: Some(force), mode, p, ..base.clone() };
            if let Some(seen) = roster_case(&r).unwrap_or_else(|e| panic!("{force:x?} {mode} {p}: {e}")) {
                ran += 1;
                c23 += seen.c23;
            }
        }
    }
    let mut tie = 0;
    for (p, n, key, mode, go) in [(1i8, 6i8, 1u8, 0u32, 1u64), (1, 6, 1, 2, 1), (-2, 5, 0, 0, 1), (-1, 4, 2, 1, 1), (2, 17, 0, 0, 1), (3, 16, 1, 1, 1), (4, 2, 0, 0, 1), (0, -1, 0, 0, 1), (2, 6, 0, 0, 0)] {
        let r = Roster { p, n, key, mode, go, ..base.clone() };
        if let Some(seen) = roster_case(&r).unwrap_or_else(|e| panic!("{p} {n} {key} {mode}: {e}")) {
            ran += 1;
            tie += seen.tie;
        }
    }
    // A negative c_0 (a player's byte 0xC8 outside mode 0) with the key
    // byte equal to it: a tie only when both are loaded signed.
    let mut picks = base.picks.clone();
    picks[0] = 0xC8;
    let r = Roster { mode: 1, key: 1, picks, ..base.clone() };
    if let Some(seen) = roster_case(&r).unwrap_or_else(|e| panic!("negative c_0: {e}")) {
        ran += 1;
        tie += seen.tie;
    }
    assert_eq!(ran, 30);
    assert!(c23 >= 6 && tie >= 3, "{c23} {tie}");
}

/// The strategy reaches what it should, by the model alone: most cases
/// end, and over them redraws, the slot-1 key both ways, the draw 23, both
/// slot kinds (with and without a save record), a chosen slot and more
/// than 15 racers happen.
#[test]
fn func_8004F790_coverage() {
    use proptest::strategy::ValueTree;
    use proptest::test_runner::TestRunner;
    let mut runner = TestRunner::deterministic();
    let (mut ended, mut t) = (0, Seen::default());
    for _ in 0..400 {
        let r = roster_strategy().new_tree(&mut runner).unwrap().current();
        let _count = hw::install_count(vec![r.count0]);
        if let Some((_, seen)) = roster_model(&roster_state(&r)) {
            ended += 1;
            t.draws += seen.draws;
            t.again += seen.again;
            t.forced += seen.forced;
            t.tie += seen.tie;
            t.c23 += seen.c23;
            t.ai += seen.ai;
            t.local += seen.local;
            t.local_saved += seen.local_saved;
            t.chosen += seen.chosen;
            t.wide |= seen.wide;
        }
    }
    println!("{ended} of 400 ended: {t:?}");
    assert!(ended > 250);
    assert!(t.again > 100 && t.forced > 50 && t.tie > 10 && t.c23 > 3 && t.ai > 200 && t.local > 100 && t.local_saved > 50 && t.chosen > 50 && t.wide);
}

// ---- func_8005163C: a random line-up ----

const LINEUP: u32 = 0x8011_A210;
const LINEUP_H: u32 = 0x800A_4C98;
/// Draws of the second loop the model allows before it gives up.
const RANKS: usize = 400;

#[derive(Clone, Debug)]
struct Lineup {
    seed: u64,
    seeded: bool,
    state0: u32,
    force: Option<(u32, u32)>,
    count0: u32,
    /// The byte just past the records (`0x8011A240`) as -1.
    past: bool,
}

fn lineup_strategy() -> BoxedStrategy<Lineup> {
    (any::<u64>(), prop::bool::weighted(0.8), any::<u32>(), prop::option::weighted(0.3, (prop_oneof![0u32..2, 30u32..40], edge())), any::<u32>(), any::<bool>())
        .prop_map(|(seed, seeded, state0, force, count0, past)| Lineup { seed, seeded, state0, force, count0, past })
        .boxed()
}

fn lineup_state(l: &Lineup) -> State {
    let mut s = state(l.seed);
    s.randomise_memory(l.seed ^ 0xA210, LINEUP, 0x40);
    s.randomise_memory(l.seed ^ 0x4C00, 0x800A_4C00, 0x2A0);
    if l.past {
        wb(&mut s, LINEUP + 48, 0xFF);
    }
    seed_rng(&mut s, l.seeded, l.state0, l.force);
    s
}

#[derive(Default, Debug)]
struct Ranked {
    draws: usize,
    taken: usize,
    k16: usize,
    edge: usize,
}

fn lineup_model(s: &State) -> Option<(State, Ranked)> {
    let mut w = s.clone();
    let fr = SP_AT - 0x50;
    save_fpr(&mut w, s, fr + 0x28, 24);
    save_fpr(&mut w, s, fr + 0x20, 22);
    save_fpr(&mut w, s, fr + 0x18, 20);
    saves(&mut w, s, 0x50, &[(0x3C, S3), (0x34, S1), (0x30, S0), (0x40, S4), (0x38, S2), (0x4C, RA), (0x48, S6), (0x44, S5), (0x50, A0)]);
    let mut seen = Ranked::default();
    let f22 = (22, low(s, 22, 0x4F00_0000));
    let f24 = (24, low(s, 24, 0x4301_0000));
    for k in 0..16u32 {
        let r = LINEUP + 3 * k;
        wb(&mut w, r, 0xFF);
        wh(&mut w, LINEUP_H + 32 * k, 0xFFFF);
        set_fprs(&mut w, &[(20, low(s, 20, 0x40A0_0000)), f22, f24]);
        let regs = [(S0, sext(r)), (S1, sext(0x800A_4C00 + 32 * k)), (S2, u64::MAX), (S3, sext(0x800A_4E00)), (S4, 0)];
        let v = call_c(&mut w, 0x50, &regs, imports::func_80082BE0);
        let a = scaled(v, 5.0);
        seen.edge += usize::from(a == 5);
        wb(&mut w, r + 1, a.wrapping_add(1) as u8);
        let v = call_c(&mut w, 0x50, &regs, imports::func_80082BE0);
        let b = scaled(v, 129.0);
        seen.edge += usize::from(b == 129);
        wb(&mut w, r + 2, b.wrapping_add(0x66) as u8);
    }
    let (mut rank, mut count) = (0u32, 0u32);
    loop {
        seen.draws += 1;
        if seen.draws > RANKS {
            return None;
        }
        set_fprs(&mut w, &[(20, low(s, 20, 0x4180_0000)), f22, f24]);
        let regs = [(S0, sext(LINEUP)), (S1, 3), (S2, u64::MAX), (S3, u64::from(rank)), (S4, u64::from(count)), (S5, sext(0x800A_4C00)), (S6, 4)];
        let v = call_c(&mut w, 0x50, &regs, imports::func_80082BE0);
        let k = scaled(v, 16.0) as u32;
        let a = LINEUP.wrapping_add(3u32.wrapping_mul(k));
        if sb8(&w, a) != -1 {
            seen.taken += 1;
            continue;
        }
        seen.k16 += usize::from(k == 16);
        wb(&mut w, a, rank as u8);
        rank += 1;
        wh(&mut w, LINEUP_H.wrapping_add(k << 5), 4);
        count += 1;
        if rank >= 7 || count >= 16 {
            break;
        }
    }
    Some((w, seen))
}

fn lineup_case(l: &Lineup) -> Result<Option<Ranked>, TestCaseError> {
    let _count = hw::install_count(vec![l.count0]);
    let s = lineup_state(l);
    let Some((want, seen)) = lineup_model(&s) else { return Ok(None) };
    let after = run("func_8005163C", misc::func_8005163C, &s)?;
    same_memory(&after, &want)?;
    Ok(Some(seen))
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    /// The generator seeded or not, outputs forced at the conversion's
    /// edges in the first loop (calls 0, 1) and the second (calls 30..39),
    /// the byte past the records -1 or not.
    #[test]
    fn func_8005163C(l in lineup_strategy()) {
        let seen = lineup_case(&l)?;
        prop_assume!(seen.is_some());
    }
}

/// Steered: the 33rd output `0x7FFFFFFF` or `0x7FFFFFC0` (`k = 16`, the
/// byte past the records -1 or not), `0x7FFFFFBF` (`k = 15`); the first
/// and second outputs `0x7FFFFFFF` (6 and 231).
#[test]
fn func_8005163C_edges() {
    let (mut k16, mut edge, mut taken) = (0, 0, 0);
    for (nth, x) in [(32u32, 0x7FFF_FFFFu32), (32, 0x7FFF_FFC0), (32, 0x7FFF_FFBF), (0, 0x7FFF_FFFF), (1, 0x7FFF_FFFF), (33, 0x8000_0040)] {
        for past in [false, true] {
            let l = Lineup { seed: u64::from(x) ^ u64::from(nth), seeded: true, state0: 0, force: Some((nth, x)), count0: 1, past };
            let seen = lineup_case(&l).unwrap_or_else(|e| panic!("{nth} {x:#x}: {e}")).expect("ends");
            k16 += seen.k16;
            edge += seen.edge;
            taken += seen.taken;
        }
    }
    assert!(k16 >= 2 && edge >= 4 && taken > 0, "{k16} {edge} {taken}");
}

// ---- func_80051934: a random sign ----

fn sign_model(s: &State) -> (State, f32) {
    let mut w = s.clone();
    saves(&mut w, s, 0x18, &[(0x14, RA)]);
    let v = call_c(&mut w, 0x18, &[], imports::func_80082BE0);
    let r = (v as u32 as i32) as f32 / 2_147_483_648.0f32;
    let t = (f64::from(r) * 2.0) as i32;
    (w, t.wrapping_mul(2).wrapping_sub(1) as f32)
}

fn sign_case(seed: u64, seeded: bool, state0: u32, force: Option<u32>, count0: u32) -> Result<f32, TestCaseError> {
    let _count = hw::install_count(vec![count0]);
    let mut s = state(seed);
    seed_rng(&mut s, seeded, state0, force.map(|x| (0, x)));
    let (want, f0) = sign_model(&s);
    let after = run("func_80051934", misc::func_80051934, &s)?;
    same_memory(&after, &want)?;
    prop_assert_eq!(after.ctx.fpr[0].fl().to_bits(), f0.to_bits());
    Ok(f0)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// Seeded or not, outputs around 0.5 and 1.0 after the conversion.
    #[test]
    fn func_80051934(seed: u64, seeded in prop::bool::weighted(0.8), state0: u32, count0: u32,
                     force in prop::option::of(prop_oneof![Just(0x4000_0000u32), Just(0x3FFF_FFFFu32), Just(0x3FFF_FFE0u32), Just(0x3FFF_FFDFu32), Just(0x7FFF_FFFFu32), Just(0x7FFF_FFC0u32), Just(0x7FFF_FFBFu32), Just(0u32), Just(0x8000_0000u32), Just(0xC000_0000u32), Just(0xC000_0001u32)])) {
        sign_case(seed, seeded, state0, force, count0)?;
    }
}

/// The three outcomes: -1 below 0.5, 1 from 0.5 (`2^30 - 32` converts to
/// `2^30`), 3 at 1.0 (QUIRK).
#[test]
fn func_80051934_values() {
    let cases = [(0x3FFF_FFDFu32, -1.0f32), (0x3FFF_FFE0, 1.0), (0x4000_0000, 1.0), (0x7FFF_FFBF, 1.0), (0x7FFF_FFC0, 3.0), (0x7FFF_FFFF, 3.0), (0, -1.0)];
    for (x, want) in cases {
        let f0 = sign_case(u64::from(x), true, 0, Some(x), 1).unwrap_or_else(|e| panic!("{x:#x}: {e}"));
        assert_eq!(f0, want, "{x:#x}");
    }
}

// ---- func_8004F358: from the menu to the race ----

const SAVED: u32 = 0x8011_3680;
const LIST_OF_POOLS: u32 = 0x8031_0000;
/// func_8005F31C, a verified callback: `[elem + 0x14] += 1`, `[elem + 0x18] = arg`.
const TOLD: u32 = 0x8005_F31C;

fn letters(w: &[u8; 4]) -> u32 {
    u32::from_be_bytes(*w)
}

/// What the menu has chosen.
#[derive(Clone, Debug)]
struct Race {
    r: Roster,
    own: u32,
    player: u8,
    track: u8,
    /// Whether the track has no model, no splines, or neither.
    lacks: u32,
    scene: i32,
    three: u8,
    mirrored: u8,
    modes: [u8; 2],
}

fn race() -> BoxedStrategy<Race> {
    (roster_strategy(), prop_oneof![2 => Just(0u32), 1 => any::<u32>()], (0u8..5, 0u8..25), 0u32..6, prop_oneof![1 => Just(-1i32), 1 => any::<i32>()], (prop_oneof![2 => Just(0u8), 1 => any::<u8>()], 0u8..2), prop::array::uniform2(0u8..8))
        .prop_map(|(r, own, (player, track), lacks, scene, (three, mirrored), modes)| Race { r, own, player, track, lacks, scene, three, mirrored, modes })
        .boxed()
}

/// The menu `RO`, the pools, the heap.
fn put_race(c: &Race) -> State {
    let r = &c.r;
    let demonstration = r.mode == 2;
    let r = Roster { p: r.p.clamp(0, 4), n: r.n.clamp(1, 12), ..r.clone() };
    // (Each of its pods has another racer: that may take the C forever.)
    let mut s = roster_state(&r);
    s.randomise_memory(r.seed ^ 0xF358, SAVED, 0x400);
    s.randomise_memory(r.seed ^ 0xF359, LIST_OF_POOLS, 0x1000);
    for (at, x) in [(0x5D, c.track), (0x6C, c.three), (0x6E, c.mirrored)] {
        wb(&mut s, RO + at, x);
    }
    (wr(&mut s, 0x800A_5998, c.own), wb(&mut s, 0x800A_4BFC, c.player), wb(&mut s, 0x8011_9668 + u32::from(c.player), c.track));
    let known = |k: u32| KEYS + 12 * k;
    let at = known(c.track.into());
    match c.lacks {
        0 | 1 => wr(&mut s, at + 4 * c.lacks, u32::MAX),
        2 => (wr(&mut s, at, u32::MAX), wr(&mut s, at + 4, u32::MAX)).1,
        _ => {}
    }
    // (With what comes after the last, which the demonstration can take.)
    for k in 0..26 {
        wb(&mut s, known(k) + 9, c.modes[usize::from(k == 16 && !demonstration)]);
    }
    // The picture has that mode already.
    let mode = c.modes[usize::from(c.track == 16 && !demonstration)];
    (wr(&mut s, 0x800A_40F4, u32::from(mode) + 8), wr(&mut s, 0x800A_40F0, 0));
    wr(&mut s, RO + 0x68, c.scene as u32);
    // The heap at its level 1 or beyond; nothing to wait for and no sound.
    for (a, v) in [(game::heap::LEVEL, 1 + r.seed as u32 % 4), (game::heap::CURSORS, 0x8032_0000), (0x800A_68A0, 1), (0x8009_A2B8, 0), (game::heap::HEAP_END, 0x8060_0000)] {
        wr(&mut s, a, v);
    }
    for k in 0..31 {
        wr(&mut s, 0x8009_A32C + 4 * k, 0);
    }
    wr(&mut s, 0x800A_2170, LIST_OF_POOLS);
    for (k, (id, count)) in (0u32..).zip([(b"cMan", 4), (b"Jdge", 1), (b"Scen", 0)]) {
        let d = LIST_OF_POOLS + 0x40 + 0x40 * k;
        for (a, v) in [(LIST_OF_POOLS + 4 * k, d), (d, letters(id)), (d + 8, count), (d + 0xC, 0x68), (d + 0x10, LIST_OF_POOLS + 0x400 + 0x200 * k), (d + 0x24, TOLD)] {
            wr(&mut s, a, v);
        }
        for i in 0..count {
            let e = LIST_OF_POOLS + 0x400 + 0x200 * k + 0x68 * i;
            (wr(&mut s, e, letters(id)), wh(&mut s, e + 4, i as u16), wh(&mut s, e + 6, 0));
        }
    }
    wr(&mut s, LIST_OF_POOLS + 0xC, 0);
    s.ctx.gpr[A1] |= 1;
    s
}

/// Whether the C ends, by the roster's model. (The demonstration's track is random too: far fewer
/// draws than it takes.)
fn race_ends(s: &State, c: &Race) -> bool {
    c.r.mode == 2 || roster_model(s).is_some()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// The demonstration, a game of its own, any race; a scene of the pods or not; tracks with neither
    /// model nor splines.
    #[test]
    fn func_8004F358(c in race()) {
        let _count = hw::install_count(vec![c.r.count0]);
        let _q = difftest::mq::install();
        let demonstration = c.r.mode == 2;
        let s = put_race(&c);
        prop_assume!(race_ends(&s, &c));
        let known = |k: u32| KEYS + 12 * k;
        let Race { r, own, track, scene, three, mirrored, .. } = c.clone();
        let after = run("func_8004F358", misc::func_8004F358, &s)?;

        let menu = |off: u32| byte(&after, RO + off);
        let now = u32::from(menu(0x5D));
        if demonstration && own == 0 {
            prop_assert_eq!((menu(0x70), menu(0x71)), (1, 3));
            // (25, past the last, for a random number that is rounded to 1.)
            prop_assert!(now <= 25 && now != 19 && byte(&s, known(now) + 8) == 0 && word(&s, known(now)) != u32::MAX);
        } else {
            prop_assert_eq!(now, u32::from(track));
        }
        prop_assert_eq!(word(&after, RO + 0x64), if own != 0 { 1 } else { r.mode });
        prop_assert_eq!(word(&after, SAVED + 8), word(&s, SAVED + 8) | if own != 0 { 0x40 } else { 0 });
        let from = if word(&s, known(now)) == u32::MAX || word(&s, known(now) + 4) == u32::MAX { known(16) } else { known(now) };
        let demonstrated = demonstration && own == 0;
        let half_of = |s: &State, a: u32| byte(s, a) as i8 as i32 as u32;
        let best = SAVED + 8 * now + 4 * u32::from(mirrored);
        let message = SP_AT - 0x78 + 0x38;
        let want = [
            letters(b"Begn"),
            if scene >= 0 { scene as u32 } else { SLOT0 },
            if demonstrated { 3 } else if own != 0 { 2 } else { half_of(&after, RO + 0x71) },
            half_of(&s, from + 9),
            word(&s, from),
            word(&s, from + 4),
            u32::MAX,
            half_of(&s, from + 8),
            if demonstrated { 30 } else if own != 0 { 1_000_000 } else { 0 },
            if three != 0 { 3 } else { half_of(&s, RO + 0x8E) },
            word(&s, best + 0x18C),
            word(&s, best + 0xC4),
            if three != 0 { 0 } else { half_of(&s, RO + 0x8F).wrapping_sub(2) },
            mirrored.into(),
            byte(&s, SAVED + 0x380 + 2 * now + u32::from(mirrored)).into(),
        ];
        prop_assert_eq!((0..15).map(|k| word(&after, message + 4 * k)).collect::<Vec<_>>(), want);
        let judge = LIST_OF_POOLS + 0x600;
        if scene >= 0 {
            // (The pool's one element, told this if what the heap held there doesn't say
            // that it is off.)
            let d = LIST_OF_POOLS + 0xC0;
            let e = word(&after, d + 0x10);
            let told = if word(&after, e + 4) & 0x100 == 0 { message } else { word(&s, e + 0x18) };
            prop_assert_eq!([word(&after, d + 8), word(&after, e + 0x18), word(&after, game::heap::LEVEL)], [1, told, 1]);
            prop_assert_eq!(word(&after, judge + 0x14), word(&s, judge + 0x14));
        } else {
            prop_assert_eq!([word(&after, judge + 0x14), word(&after, judge + 0x18)], [word(&s, judge + 0x14).wrapping_add(1), message]);
            prop_assert_eq!(word(&after, 0x800A_40F0), 1);
        }
    }
}

// ---- func_8004A6A4, func_80019B80: a race begins ----

/// [`put_race`]'s with the menu's figures and the hangar there too.
fn put_begins(c: &Race) -> State {
    let mut s = put_race(c);
    for (k, (id, count)) in (3u32..).zip([(b"Hang", 1), (b"Elmo", 2)]) {
        let d = LIST_OF_POOLS + 0x40 + 0x40 * k;
        for (a, v) in [(LIST_OF_POOLS + 4 * k, d), (d, letters(id)), (d + 8, count), (d + 0xC, 0x68), (d + 0x10, LIST_OF_POOLS + 0x400 + 0x200 * k), (d + 0x24, TOLD)] {
            wr(&mut s, a, v);
        }
        for i in 0..count {
            let e = LIST_OF_POOLS + 0x400 + 0x200 * k + 0x68 * i;
            (wr(&mut s, e, letters(id)), wh(&mut s, e + 4, i as u16), wh(&mut s, e + 6, 0));
        }
    }
    wr(&mut s, LIST_OF_POOLS + 0x14, 0);
    s
}

/// The figures gone, the hangar stopped, the race told to begin and to wake.
fn begins_check(s: &State, after: &State, c: &Race, sp: u32) -> Result<(), TestCaseError> {
    let count = |s: &State, k: u32| word(s, LIST_OF_POOLS + 0x400 + 0x200 * k + 0x14);
    let message = sp - 0x20;
    prop_assert_eq!([word(after, RO + 0x38), word(after, LIST_OF_POOLS + 0x40 + 0x100 + 8), byte(after, 0x8009_B77F).into()], [u32::MAX, 0, 0]);
    prop_assert_eq!(word(after, message), letters(b"Wake"));
    prop_assert_eq!([count(after, 3), word(after, LIST_OF_POOLS + 0x400 + 0x600 + 0x18)], [count(s, 3).wrapping_add(1), message]);
    prop_assert_eq!(count(after, 1), count(s, 1).wrapping_add(if c.scene < 0 { 2 } else { 0 }));
    if c.scene >= 0 {
        let e = word(after, LIST_OF_POOLS + 0xC0 + 0x10);
        prop_assert_eq!(word(after, e + 0x18), if word(after, e + 4) & 0x100 == 0 { message } else { word(s, e + 0x18) });
    }
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(384))]

    #[test]
    fn func_8004A6A4(c in race()) {
        let _count = hw::install_count(vec![c.r.count0]);
        let _q = difftest::mq::install();
        let s = put_begins(&c);
        prop_assume!(race_ends(&s, &c));
        let after = run("func_8004A6A4", misc::func_8004A6A4, &s)?;
        begins_check(&s, &after, &c, SP_AT)?;
    }

    #[test]
    fn func_80019B80(mut c in race(), none in prop::bool::weighted(0.4)) {
        let _count = hw::install_count(vec![c.r.count0]);
        let _q = difftest::mq::install();
        c.scene = if none { 0 } else { c.scene };
        let s = put_begins(&c);
        let mut w = s.clone();
        w.ctx.gpr[A1] = u64::from(c.scene != 0);
        prop_assume!(race_ends(&w, &c));
        let after = run("func_80019B80", misc::func_80019B80, &s)?;
        begins_check(&s, &after, &c, SP_AT - 0x18)?;
    }
}
