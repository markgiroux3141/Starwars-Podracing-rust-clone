//! Depth 2 at 0x80048F74..0x800503E8 (game::misc): a group's objects split
//! by a facing test and reordered, the node flag bits of listed objects
//! and of an object's two nodes, a cosine ease, the selection screen's
//! layout by mode, and a camera preset. Recompiled C vs Rust with the
//! callees as C. The models replay the callees' C on a copy of the state
//! in the same order with the same arguments (stack arguments stored
//! first, and the registers the callees save), adding the functions' own
//! stores and spills; whole RDRAM (and `f0` where there is a result) is
//! compared.

// Tests are named after the functions (func_80048F74), capitals included.
#![allow(non_snake_case)]

use difftest::rom::baserom;
use difftest::{compare, State};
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
    // The frames (uninitialised words included).
    s.randomise_memory(seed ^ 0x5F5F, SP_AT - 0x100, 0x100);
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

/// Runs a callee's C on `w` with `sp` at `SP_AT - frame` and `args` set.
fn call_c(w: &mut State, frame: u32, args: &[(usize, u64)], f: RecompFn) {
    for &(r, v) in args {
        w.ctx.gpr[r] = v;
    }
    w.ctx.gpr[SP] = sext(SP_AT - frame);
    w.run(f);
}

fn saves(w: &mut State, s: &State, frame: u32, regs: &[(u32, usize)]) {
    for &(off, r) in regs {
        wr(w, SP_AT - frame + off, s.ctx.gpr[r] as u32);
    }
}

/// `sd` of an FPR: the high word first.
fn save_fpr(w: &mut State, s: &State, a: u32, r: usize) {
    let v = s.ctx.fpr[r].u64;
    wr(w, a, (v >> 32) as u32);
    wr(w, a + 4, v as u32);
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

fn f32w(v: i32) -> f32 {
    fpu::cvt_s_w(v as u32, fpu::NEAREST)
}

fn fin() -> BoxedStrategy<f32> {
    prop_oneof![
        4 => -1.0e3f32..1.0e3f32,
        2 => -1.0f32..1.0,
        2 => (-4i32..=4).prop_map(|n| n as f32),
        1 => Just(-0.0f32),
        1 => Just(0.0f32),
        1 => (1u32..0x0080_0000).prop_map(f32::from_bits),
        1 => (-64i32..64).prop_map(|n| n as f32 + 0.5),
    ]
    .boxed()
}

// ---- func_80048F74: a group's objects split and reordered ----

const GROUPS: u32 = 0x800D_6DD8;
const RECS: u32 = 0x8011_9670;
const SLOTS: u32 = 0x8011_A2A8;
const TABLE: u32 = 0x8011_A508;
const OBJS: u32 = 0x8032_0000;

#[derive(Clone, Debug)]
struct Group {
    n: u32,
    first: i32,
    count: i32,
    recs: Vec<(f32, f32, u32)>,
    rom_keys: Option<Vec<u32>>,
    k5: u32,
    slots: Vec<u32>,
    objs: Vec<u32>,
    table: Vec<u32>,
    caller: Vec<u32>,
}

fn key() -> BoxedStrategy<u32> {
    prop_oneof![
        3 => (-3i32..=3).prop_map(|k| (k as f32).to_bits()),
        3 => fin().prop_map(f32::to_bits),
        1 => Just(0x8000_0000u32),
        1 => any::<u32>(),
    ]
    .boxed()
}

fn group() -> BoxedStrategy<Group> {
    let rec = (
        prop_oneof![4 => fin(), 1 => Just(0.0f32), 1 => Just(-0.0f32)],
        prop_oneof![4 => -400.0f32..400.0, 2 => (-4i32..=4).prop_map(|k| (90 * k) as f32), 1 => fin(), 1 => Just(f32::INFINITY)],
        key(),
    );
    (
        (prop_oneof![4 => 0u32..12, 1 => 12u32..24], -3i32..40, prop_oneof![1 => -2i32..=0, 2 => 1i32..=4, 3 => 4i32..=12]),
        prop::collection::vec(rec, 13),
        (prop_oneof![Just(None), prop::collection::vec(key(), 5).prop_map(Some)], key()),
        (prop::collection::vec(0u32..8, 151), prop::collection::vec(0u32..8, 64), prop::collection::vec(0u32..64, 202), prop::collection::vec(0u32..151, 200)),
    )
        .prop_map(|((n, first, count), recs, (rom_keys, k5), (slots, objs, table, caller))| Group { n, first, count, recs, rom_keys, k5, slots, objs, table, caller })
        .boxed()
}

fn put_group(s: &mut State, gr: &Group) {
    // The ids past the frame (the caller's frame), all valid.
    for (k, id) in gr.caller.iter().enumerate() {
        wr(s, SP_AT + 4 + 4 * k as u32, *id);
    }
    let r = GROUPS + 0x5C * gr.n;
    wr(s, r, gr.first as u32);
    wr(s, r + 4, gr.first.wrapping_add(gr.count).wrapping_sub(1) as u32);
    for j in 0..gr.count.max(0) {
        let (scale, angle, k) = gr.recs[j as usize];
        let q = RECS.wrapping_add((24 * (gr.first + j)) as u32);
        wf(s, q + 4, scale);
        wf(s, q + 0xC, angle);
        wr(s, q + 0x14, k);
    }
    if let Some(keys) = &gr.rom_keys {
        for (k, v) in keys.iter().enumerate() {
            wr(s, 0x800A_51DC + 4 * k as u32, *v);
        }
    }
    wr(s, SP_AT - 0xB0 + 0x74, gr.k5);
    for (t, v) in gr.slots.iter().enumerate() {
        wr(s, SLOTS + 4 * t as u32, *v);
    }
    for (j, v) in gr.objs.iter().enumerate() {
        wr(s, OBJS + 4 * j as u32, *v);
    }
    // Ids -1 ..= 200.
    for (k, j) in gr.table.iter().enumerate() {
        wr(s, TABLE - 4 + 4 * k as u32, OBJS + 4 * j);
    }
    s.ctx.gpr[A0] = sext(gr.n);
}

/// The first word of the object id `id` names.
fn obj_word(w: &State, id: u32) -> u32 {
    word(w, word(w, TABLE.wrapping_add(id << 2)))
}

fn order_model(s: &State) -> Option<State> {
    let mut w = s.clone();
    let fr = SP_AT - 0xB0;
    let kk = |k: i32| fr.wrapping_add(0x60).wrapping_add((4 * k) as u32);
    let ii = |k: i32| fr.wrapping_add(0x9C).wrapping_add((4 * k) as u32);
    saves(&mut w, s, 0xB0, &[(0x24, RA), (0x20, S2), (0x1C, S1), (0x18, S0), (0xB0, A0)]);
    for k in 0..5 {
        let v = word(&w, 0x800A_51DC + 4 * k as u32);
        wr(&mut w, kk(k), v);
    }
    for k in 0..5 {
        wr(&mut w, ii(k), u32::MAX);
    }
    let n = word(&w, SP_AT);
    let r = GROUPS.wrapping_add(n.wrapping_mul(0x5C));
    let (first, last) = (word(&w, r) as i32, word(&w, r + 4) as i32);
    let count = last.wrapping_sub(first).wrapping_add(1);
    wr(&mut w, fr + 0x98, count as u32);
    wr(&mut w, fr + 0x48, count.wrapping_add(1) as u32);
    let (mut p, mut back) = (0i32, count.wrapping_add(1));
    if last >= first {
        wr(&mut w, fr + 0x88, 0);
        let mut i = first;
        loop {
            let q = RECS.wrapping_add((i as u32).wrapping_mul(24));
            wr(&mut w, fr + 0x54, r);
            wr(&mut w, fr + 0x84, i as u32);
            wr(&mut w, fr + 0x4C, count.wrapping_add(2) as u32);
            wr(&mut w, fr + 0x94, count.wrapping_add(2) as u32);
            ok(rf(&w, q + 0xC))?;
            w.ctx.fpr[12].set_u32l(word(&w, q + 0xC));
            (w.ctx.gpr[RA], w.ctx.gpr[S0], w.ctx.gpr[S1], w.ctx.gpr[S2]) = (sext(p as u32), sext(ii(0)), sext(q), sext(back as u32));
            call_c(&mut w, 0xB0, &[(A1, sext(fr + 0x7C)), (A2, sext(fr + 0x78))], imports::func_80014CC0);
            let c = rf(&w, fr + 0x78);
            let front = 0.0 < mul(rf(&w, q + 4), c)?;
            let k = word(&w, q + 0x14);
            let id = (i as u32).wrapping_sub(word(&w, r)).wrapping_add(0x46);
            if front {
                wr(&mut w, kk(p), k);
                wr(&mut w, ii(p), id);
                p += 1;
            } else {
                wr(&mut w, kk(back), k);
                wr(&mut w, ii(back), id);
                back -= 1;
            }
            i = i.wrapping_add(1);
            if (word(&w, r + 4) as i32) < i {
                break;
            }
            wr(&mut w, fr + 0x88, p as u32);
        }
    }
    let n2 = word(&w, SP_AT);
    wr(&mut w, ii(p), n2.wrapping_add(0x3D));
    wr(&mut w, ii(p + 1), 0x45);
    wr(&mut w, fr + 0x44, (p - 1) as u32);
    let swap = |w: &mut State, t: i32, u: i32| {
        let (a, b) = (word(w, ii(u)), word(w, ii(t)));
        wr(w, ii(t), a);
        wr(w, ii(u), b);
    };
    // Pass 1: the pivot's key against the others', never moved.
    for t in 0..p - 1 {
        let f0 = rf(&w, kk(t));
        for u in t + 1..p {
            if f0 < rf(&w, kk(u)) {
                swap(&mut w, t, u);
            }
        }
    }
    // Pass 2, the other way round.
    for t in back..=count {
        let f0 = rf(&w, kk(t));
        for u in t + 1..count + 2 {
            if rf(&w, kk(u)) < f0 {
                swap(&mut w, t, u);
            }
        }
    }
    // The replacements.
    let mut v = 0i32;
    for t in 0..151u32 {
        let slot = SLOTS + 4 * t;
        for a in 0..count.wrapping_add(2) {
            if obj_word(&w, word(&w, ii(a))) == word(&w, slot) {
                let x = obj_word(&w, word(&w, ii(v)));
                v += 1;
                wr(&mut w, slot, x);
                break;
            }
        }
    }
    Some(w)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// Groups of up to 12 objects (or none), keys with ties, zeros, NaNs
    /// and the ROM's defaults or written ones, facing products of both
    /// zeros, slots and objects drawn from few values (so slots match
    /// several ids, and more replacements than ids happen).
    #[test]
    fn func_80048F74(seed: u64, gr in group()) {
        let mut s = state(seed);
        put_group(&mut s, &gr);
        let want = order_model(&s);
        prop_assume!(want.is_some());
        let after = run("func_80048F74", misc::func_80048F74, &s)?;
        same_memory(&after, &want.unwrap())?;
    }

    /// Every object facing (scale 1, angle 0, so `cos = 1`) with keys 0 or
    /// 1: long front lists full of equal keys, through pass 1's unrolled
    /// loop.
    #[test]
    fn func_80048F74_ties(seed: u64, gr in group(), count in 5i32..=12, keys in prop::collection::vec(0u32..2, 13)) {
        let mut gr = gr;
        gr.count = count;
        for (r, k) in gr.recs.iter_mut().zip(&keys) {
            *r = (1.0, 0.0, (*k as f32).to_bits());
        }
        let mut s = state(seed);
        put_group(&mut s, &gr);
        let want = order_model(&s);
        prop_assume!(want.is_some());
        let after = run("func_80048F74", misc::func_80048F74, &s)?;
        same_memory(&after, &want.unwrap())?;
    }
}

// ---- func_8004A780 / func_8004A7F8: node flag bits ----

const POOL: u32 = 0x8030_0000;
const NODES: u32 = 0x8031_0000;

/// `func_800181BC(n, 2, v, 0x10, op)` with `op` stored first; `s0`, `s1`
/// as the caller holds them.
fn flags_c(w: &mut State, frame: u32, n: u32, v: u32, op: u32) {
    wr(w, SP_AT - frame + 0x10, op);
    call_c(w, frame, &[(A0, sext(n)), (A1, 2), (A2, sext(v)), (A3, 0x10)], imports::func_800181BC);
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    /// Table entries null, pointing at a null word, or at a node (nodes
    /// shared by several entries).
    #[test]
    fn func_8004A780(seed: u64, entries in prop::collection::vec((0u32..4, 0u32..32), 151), node_words in prop::collection::vec(any::<u32>(), 32)) {
        let mut s = state(seed);
        for (k, (kind, j)) in entries.iter().enumerate() {
            let cell = POOL + 8 * k as u32;
            let (p, n) = match kind {
                0 => (0, 0),
                1 => (cell, 0),
                _ => (cell, NODES + 16 * j),
            };
            wr(&mut s, TABLE + 4 * k as u32, p);
            wr(&mut s, cell, n);
        }
        for (j, v) in node_words.iter().enumerate() {
            wr(&mut s, NODES + 16 * j as u32 + 4, *v);
        }
        let mut w = s.clone();
        saves(&mut w, &s, 0x28, &[(0x20, S1), (0x1C, S0), (0x24, RA), (0x28, A0)]);
        for k in 0..151u32 {
            let p = word(&w, TABLE + 4 * k);
            if p == 0 || word(&w, p) == 0 {
                continue;
            }
            let n = word(&w, p);
            (w.ctx.gpr[S0], w.ctx.gpr[S1]) = (sext(TABLE + 4 * k), sext(0x8011_A764));
            flags_c(&mut w, 0x28, n, u32::MAX - 3, 3);
        }
        let after = run("func_8004A780", misc::func_8004A780, &s)?;
        same_memory(&after, &w)?;
    }

    /// Both node words null or set, the camera mode 5 or anything else
    /// (negative halfwords included).
    #[test]
    fn func_8004A7F8(seed: u64, n1 in prop_oneof![Just(0u32), (0u32..8).prop_map(|j| NODES + 16 * j)], n2 in prop_oneof![Just(0u32), (0u32..8).prop_map(|j| NODES + 16 * j)], mode in prop_oneof![Just(5u16), Just(4u16), Just(0u16), Just(0xFFFBu16), any::<u16>()], node_words in prop::collection::vec(any::<u32>(), 8)) {
        let mut s = state(seed);
        let o = POOL;
        wr(&mut s, o + 0x28, n1);
        wr(&mut s, o + 0x30, n2);
        wh(&mut s, 0x800A_4BC0, mode);
        for (j, v) in node_words.iter().enumerate() {
            wr(&mut s, NODES + 16 * j as u32 + 4, *v);
        }
        s.ctx.gpr[A0] = sext(o);
        let mut w = s.clone();
        saves(&mut w, &s, 0x28, &[(0x1C, RA), (0x28, A0)]);
        wr(&mut w, SP_AT - 0x28 + 0x24, n1);
        for off in [0x28, 0x30] {
            let n = word(&w, word(&w, SP_AT) + off);
            if n != 0 {
                flags_c(&mut w, 0x28, n, 3, 2);
            }
        }
        if half(&w, 0x800A_4BC0) == 5 {
            wh(&mut w, 0x800A_4BC0, 0);
        }
        let after = run("func_8004A7F8", misc::func_8004A7F8, &s)?;
        same_memory(&after, &w)?;
    }
}

// ---- func_8004E034: a cosine ease ----

fn ease_model(s: &State, t: f32, d: f32) -> Option<(State, f32)> {
    let mut w = s.clone();
    let fr = SP_AT - 0x28;
    wf(&mut w, SP_AT, t);
    wf(&mut w, SP_AT + 4, d);
    saves(&mut w, s, 0x28, &[(0x14, RA)]);
    let a = mul(div(t, d)?, 180.0)?;
    w.ctx.fpr[12].set_u32l(a.to_bits());
    call_c(&mut w, 0x28, &[(A1, sext(fr + 0x1C)), (A2, sext(fr + 0x18))], imports::func_80014CC0);
    let c = rf(&w, fr + 0x18);
    let f0 = mul(div(sub(1.0, c)?, 2.0)?, rf(&w, SP_AT + 4))?;
    Some((w, f0))
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// Ordinary values, both zeros, `t = d`, infinities against finite
    /// values.
    #[test]
    fn func_8004E034(seed: u64, t in prop_oneof![4 => fin(), 1 => Just(f32::INFINITY), 1 => Just(f32::NEG_INFINITY)], d in prop_oneof![4 => fin(), 1 => Just(f32::INFINITY), 1 => Just(-1.0e30f32)], same: bool) {
        let mut s = state(seed);
        let t = if same { d } else { t };
        s.ctx.fpr[12].set_u32l(t.to_bits());
        s.ctx.fpr[14].set_u32l(d.to_bits());
        let want = ease_model(&s, t, d);
        prop_assume!(want.is_some());
        let (w, f0) = want.unwrap();
        let after = run("func_8004E034", misc::func_8004E034, &s)?;
        same_memory(&after, &w)?;
        prop_assert_eq!(after.ctx.fpr[0].u32l(), f0.to_bits());
    }
}

// ---- func_8004E4F4: the selection screen's layout ----

const A: u32 = 0x8011_98A8;
const B: u32 = 0x8011_A050;
const ENTRIES: u32 = 0x8011_A210;
const N_AT: u32 = 0x8011_A26C;
const OBJ: u32 = 0x8030_0000;

fn rec_a(i: i32) -> u32 {
    A.wrapping_add((i as u32).wrapping_mul(0x38))
}

fn rec_b(i: i32) -> u32 {
    B.wrapping_add((i as u32).wrapping_mul(0x38))
}

#[derive(Clone, Debug)]
struct Layout {
    mode: u32,
    n: i32,
    sel: bool,
    b0s: Vec<i8>,
    target: Option<usize>,
    want: u32,
    hi_byte: Option<u8>,
    uy: Option<(f32, f32)>,
    entries: Vec<(i8, i8)>,
    presets: Option<u64>,
    fs: Option<(f32, f32, f32, f32)>,
    alias: bool,
}

fn index() -> BoxedStrategy<i8> {
    prop_oneof![3 => Just(-1i8), 4 => 0i8..35, 1 => 35i8..50, 1 => Just(43i8), 1 => any::<i8>()].boxed()
}

fn layout() -> BoxedStrategy<Layout> {
    (
        (prop_oneof![3 => Just(0u32), 3 => Just(1u32), 3 => Just(2u32), 1 => Just(3u32), 1 => any::<u32>()], prop_oneof![1 => -3i32..=1, 1 => Just(0i32), 1 => Just(1i32), 4 => 2i32..=12, 2 => 12i32..=40, 1 => Just(i32::MIN), 1 => any::<i32>().prop_map(|n| n | i32::MIN)], any::<bool>()),
        (prop::collection::vec(prop_oneof![0i8..40, any::<i8>()], 48), prop_oneof![1 => Just(Some(0usize)), 3 => prop::option::of(0usize..40)], any::<u32>(), prop::option::of(0x80u8..=0xFF)),
        (prop::option::of((fin(), prop_oneof![fin(), Just(1.0e30f32)])), prop::collection::vec((index(), index()), 8), prop::option::of(any::<u64>())),
        (prop::option::of((fin(), prop_oneof![fin(), -20.0f32..20.0], fin(), fin())), prop_oneof![5 => Just(false), 1 => Just(true)]),
    )
        .prop_map(|((mode, n, sel), (b0s, target, want, hi_byte), (uy, entries, presets), (fs, alias))| {
            // n - 1 wraps for INT_MIN, and the search would run off RDRAM.
            let sel = sel && n != i32::MIN;
            Layout { mode, n, sel, b0s, target, want, hi_byte, uy, entries, presets, fs, alias }
        })
        .boxed()
}

fn put_layout(s: &mut State, l: &Layout, seed: u64) {
    // With alias, [o + 0x38] is A[50] + 8, which mode 1 sets from a preset
    // word (written below, after the A bytes, A[43] being the entries).
    let o = if l.alias { rec_a(50) + 8 - 0x38 } else { OBJ };
    wr(s, N_AT, l.n as u32);
    wr(s, 0x800A_21B0, if l.sel { 1 } else { l.want | 2 });
    for (i, b) in l.b0s.iter().enumerate() {
        wb(s, rec_a(i as i32), *b as u8);
    }
    let pick = |s: &State, i: usize| 0x800A_2DE0u32.wrapping_add((i32::from(byte(s, rec_a(i as i32)) as i8) * 16) as u32) + 3;
    if let Some(i) = l.target {
        if let Some(hb) = l.hi_byte {
            let a = pick(s, i);
            wb(s, a, hb);
        }
        let v = byte(s, pick(s, i));
        wr(s, 0x800A_4BE8, u32::from(v));
    } else {
        wr(s, 0x800A_4BE8, l.want);
    }
    if let Some((u, y)) = l.uy {
        wf(s, 0x800A_4BC8, u);
        wf(s, 0x800A_4BCC, y);
    }
    if !l.alias {
        for (e, (b0, b3)) in l.entries.iter().enumerate() {
            wb(s, ENTRIES + 6 * e as u32, *b0 as u8);
            wb(s, ENTRIES + 6 * e as u32 + 3, *b3 as u8);
        }
    }
    if let Some(p) = l.presets {
        s.randomise_memory(p, 0x800A_4C80, 0x220);
    }
    if l.alias {
        wr(s, ENTRIES, 50 << 24 | (word(s, ENTRIES) & 0xFF_FFFF));
        wr(s, 0x800A_4C90, 2);
    }
    if let Some((f0, f1, f2, f3)) = l.fs {
        for (k, v) in [f0, f1, f2, f3].iter().enumerate() {
            wf(s, 0x800A_B2DC + 4 * k as u32, *v);
        }
    }
    s.randomise_memory(seed ^ 0xE4F4, o, 0x38);
    wr(s, o + 0x38, if l.alias { 1 } else { l.mode });
    s.ctx.gpr[A0] = sext(o);
}

fn layout_model(s: &State) -> Option<State> {
    let mut w = s.clone();
    let fr = SP_AT - 0x90;
    saves(&mut w, s, 0x90, &[(0x58, S7), (0x44, S2), (0x40, S1), (0x3C, S0), (0x48, S3), (0x5C, RA), (0x54, S6), (0x50, S5), (0x4C, S4), (0x90, A0)]);
    for (off, r) in [(0x10, 20), (0x30, 28), (0x28, 26), (0x20, 24), (0x18, 22)] {
        save_fpr(&mut w, s, fr + off, r);
    }
    w.ctx.fpr[20].set_u32l(0);
    // 1: the positions zeroed.
    for i in 0..35 {
        (w.ctx.gpr[S1], w.ctx.gpr[S3]) = (sext(rec_a(i) + 4), sext(0x38 * i as u32));
        call_c(&mut w, 0x90, &[(A0, sext(rec_a(i) + 4)), (A1, 0), (A2, 0), (A3, 0)], imports::func_80015268);
        if i < 8 {
            call_c(&mut w, 0x90, &[(A0, sext(rec_b(i) + 4)), (A1, 0), (A2, 0), (A3, 0)], imports::func_80015268);
        }
    }
    let o = word(&w, SP_AT);
    if word(&w, o + 0x38) == 0 {
        // 2: mode 0.
        let n = word(&w, N_AT) as i32;
        let h = fpu::trunc_w_s(mul(f32w(n.wrapping_add(1)), 0.5)?);
        wr(&mut w, N_AT + 4, h);
        if n == 0 {
            wr(&mut w, N_AT + 4, u32::MAX);
            return Some(w);
        }
        if word(&w, 0x800A_21B0) == 1 {
            for i in 0..n.wrapping_sub(1).max(0) {
                let b = i32::from(byte(&w, rec_a(i)) as i8);
                if u32::from(byte(&w, 0x800A_2DE0u32.wrapping_add((b * 16) as u32) + 3)) == word(&w, 0x800A_4BE8) {
                    wr(&mut w, N_AT + 4, i as u32);
                    break;
                }
            }
        }
        if n > 0 {
            for (r, v) in [(28, 90.0f32), (26, -116.0), (24, 12.0), (22, 256.0)] {
                w.ctx.fpr[r].set_u32l(v.to_bits());
            }
            (w.ctx.gpr[S5], w.ctx.gpr[S6], w.ctx.gpr[S7]) = (sext(fr + 0x80), sext(fr + 0x7C), sext(B));
            let mut i = 0i32;
            loop {
                let q = rec_a(i);
                let deg = (h as i32).wrapping_mul(10).wrapping_add(90).wrapping_sub(10 * i);
                (w.ctx.gpr[S0], w.ctx.gpr[S1], w.ctx.gpr[S2], w.ctx.gpr[S3], w.ctx.gpr[S4]) = (sext(q), sext(q + 4), sext(i as u32), sext(deg as u32), sext(q + 0x10));
                w.ctx.fpr[12].set_u32l(f32w(deg).to_bits());
                call_c(&mut w, 0x90, &[(A1, sext(fr + 0x80)), (A2, sext(fr + 0x7C))], imports::func_80014CC0);
                let (c, sn) = (rf(&w, fr + 0x7C), rf(&w, fr + 0x80));
                let x = add(mul(256.0, c)?, 12.0)?;
                let y = add(mul(256.0, sn)?, -116.0)?;
                wf(&mut w, q + 4, x);
                wf(&mut w, q + 8, y);
                wf(&mut w, q + 0xC, 106.0);
                call_c(&mut w, 0x90, &[(A0, sext(q + 0x10)), (A1, sext(q + 4))], imports::func_80015288);
                let (y12, x12) = (sub(rf(&w, q + 4), 12.0)?, sub(-116.0, rf(&w, q + 8))?);
                w.ctx.fpr[12].set_u32l(y12.to_bits());
                w.ctx.fpr[14].set_u32l(x12.to_bits());
                call_c(&mut w, 0x90, &[], imports::func_80014F54);
                let a = w.ctx.fpr[0].fl();
                wf(&mut w, q + 0x28, sub(a, 90.0)?);
                let turn = mul(sub(1.5, rf(&w, 0x800A_4BC8))?, 360.0)?;
                w.ctx.fpr[12].set_u32l(turn.to_bits());
                call_c(&mut w, 0x90, &[(A1, sext(fr + 0x80)), (A2, sext(fr + 0x7C))], imports::func_80014CC0);
                let v = mul(mul(45.0, rf(&w, 0x800A_4BCC))?, rf(&w, fr + 0x7C))?;
                wf(&mut w, q + 0x2C, v);
                i += 1;
                if i >= word(&w, N_AT) as i32 {
                    break;
                }
            }
        }
    }
    let mut mode = word(&w, o + 0x38);
    if mode == 1 {
        // 3: mode 1.
        for e in 0..8u32 {
            for (b, off) in [(0u32, 0x8Cu32), (3, 0xAC)] {
                let j = byte(&w, ENTRIES + 6 * e + b) as i8;
                if j == -1 {
                    continue;
                }
                let q = rec_a(i32::from(j));
                let v = 0x800A_4C00 + 64 * e;
                let (x, y) = (word(&w, v + off), word(&w, v + off + 4));
                wf(&mut w, q + 0xC, -130.0);
                wr(&mut w, q + 0x2C, 0);
                wr(&mut w, q + 0x28, 0);
                wr(&mut w, q + 4, x);
                wr(&mut w, q + 8, y);
            }
        }
        mode = word(&w, o + 0x38);
    }
    if mode == 2 {
        // 4: mode 2.
        let n = word(&w, N_AT) as i32;
        if n.wrapping_add(1) > 0 {
            let f = |k: u32| rf(&w, 0x800A_B2DC + 4 * k);
            let (f0, f1, f2, f3) = (f(0), f(1), f(2), f(3));
            for i in 0..=n {
                let q = rec_b(i);
                wf(&mut w, q + 8, 40.0);
                wr(&mut w, q + 0x2C, 0);
                wr(&mut w, q + 0x28, 0);
                wf(&mut w, q + 4, add(mul(f32w(i % 2), f3)?, f2)?);
                wf(&mut w, q + 0xC, add(mul(f32w(i / 2), f1)?, 9.0)?);
                if i == n {
                    let z = rf(&w, q + 0xC);
                    wf(&mut w, q + 0x28, 90.0);
                    wf(&mut w, q + 0xC, sub(z, f0)?);
                }
            }
        }
    }
    // 5: the copies.
    for i in 0..35 {
        let q = rec_a(i);
        (w.ctx.gpr[S0], w.ctx.gpr[S1], w.ctx.gpr[S3], w.ctx.gpr[S4]) = (sext(q + 0x1C), sext(q + 4), sext(0x38 * i as u32), sext(q + 0x10));
        call_c(&mut w, 0x90, &[(A0, sext(q + 0x10)), (A1, sext(q + 4))], imports::func_80015288);
        call_c(&mut w, 0x90, &[(A0, sext(q + 0x1C)), (A1, sext(q + 4))], imports::func_80015288);
        if i < 8 {
            call_c(&mut w, 0x90, &[(A0, sext(rec_b(i) + 0x10)), (A1, sext(q + 4))], imports::func_80015288);
            call_c(&mut w, 0x90, &[(A0, sext(rec_b(i) + 0x1C)), (A1, sext(q + 4))], imports::func_80015288);
        }
    }
    Some(w)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    /// All modes (and others), counts around 0 and past the 35 records,
    /// negative ones (INT_MIN), the search's byte matched (high bytes
    /// included) or not, the ROM's floats or written ones, entries of -1,
    /// in range, past it or aliasing the entry table (A[43]), and a mode
    /// word that mode 1 rewrites to 2.
    #[test]
    fn func_8004E4F4(seed: u64, l in layout()) {
        let mut s = state(seed);
        put_layout(&mut s, &l, seed);
        let want = layout_model(&s);
        prop_assume!(want.is_some());
        let after = run("func_8004E4F4", misc::func_8004E4F4, &s)?;
        same_memory(&after, &want.unwrap())?;
    }

    /// Mode 2 with `F1` placed where `f32(i / 2) * F1 + 9` rounds
    /// differently fused (searched near `-9 / h`, checked exactly in f64;
    /// `h` not a power of two, whose products are exact).
    #[test]
    fn func_8004E4F4_fused(seed: u64, h in prop_oneof![Just(3i32), Just(5), Just(6), Just(7)], start in 0u32..0x4000) {
        let mut s = state(seed);
        let mut f1 = None;
        let mut x = (-9.0 / h as f32).to_bits() - 0x2000 + start;
        for _ in 0..0x10000 {
            let c = f32::from_bits(x);
            let unfused = (h as f32 * c) + 9.0;
            let fused = (f64::from(h) * f64::from(c) + 9.0) as f32;
            if unfused.to_bits() != fused.to_bits() {
                f1 = Some(c);
                break;
            }
            x += 1;
        }
        let f1 = f1.expect("a separator");
        wf(&mut s, 0x800A_B2E0, f1);
        wr(&mut s, OBJ + 0x38, 2);
        wr(&mut s, N_AT, (2 * h + (seed & 1) as i32) as u32);
        s.ctx.gpr[A0] = sext(OBJ);
        let want = layout_model(&s);
        prop_assume!(want.is_some());
        let after = run("func_8004E4F4", misc::func_8004E4F4, &s)?;
        same_memory(&after, &want.unwrap())?;
    }
}

// ---- func_800503E8: a camera preset ----

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    /// Presets in the ROM's table (or written), `mode` -1 or not (over a
    /// random old word: the ROM's is -1 itself), and `p`
    /// placed so that `[p + 0x34]` is the home slot of `first` or of `mode`
    /// (re-read after the store).
    #[test]
    fn func_800503E8(seed: u64, k in prop_oneof![4 => 0u32..24, 1 => 0u32..0x1000], mode in prop_oneof![Just(u32::MAX), Just(0u32), any::<u32>()], first in prop_oneof![Just(0u32), any::<u32>()], place in 0u32..4, presets: Option<u64>, old: u32) {
        let mut s = state(seed);
        wr(&mut s, 0x800A_2198, old);
        if let Some(p) = presets {
            s.randomise_memory(p, 0x800A_4C00, 0x300);
        }
        let p = match place {
            2 => SP_AT + 0xC - 0x34,
            3 => SP_AT + 8 - 0x34,
            _ => POOL,
        };
        (s.ctx.gpr[A0], s.ctx.gpr[A1], s.ctx.gpr[A2], s.ctx.gpr[A3]) = (sext(p), sext(k), sext(mode), sext(first));
        let mut w = s.clone();
        saves(&mut w, &s, 0x20, &[(0x1C, RA), (0x20, A0), (0x24, A1), (0x28, A2), (0x2C, A3)]);
        wr(&mut w, p + 0x34, k);
        let first = word(&w, SP_AT + 0xC);
        wr(&mut w, SP_AT - 0x20 + 0x10, first);
        let e = 0x800A_4C00u32.wrapping_add(k << 5);
        call_c(&mut w, 0x20, &[(A0, sext(e)), (A1, sext(e + 0xC)), (A2, 1), (A3, 0)], imports::func_8005058C);
        let mode = word(&w, SP_AT + 8);
        if mode != u32::MAX {
            wr(&mut w, 0x800A_2198, mode);
        }
        let after = run("func_800503E8", misc::func_800503E8, &s)?;
        same_memory(&after, &w)?;
    }
}
