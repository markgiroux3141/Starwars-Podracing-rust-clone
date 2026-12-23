//! Depth 2 at 0x80073470..0x80075FC4 (game::misc, anim): a model's parts
//! shown, hidden and stretched through its node table `[o + 0x344]`, a
//! marker node, two lists of animation objects restarted, materials shared
//! between two node trees, and a beam matrix between two pods' points.
//! Recompiled C vs Rust with the callees as C. The models replay the
//! callees' C on a copy of the state in the same order with the same
//! arguments (and the s registers and callee-saved FPRs the port holds at
//! each call), adding the functions' own stores; whole RDRAM is compared.

// Tests are named after the functions (func_80073470), capitals included.
#![allow(non_snake_case)]

use difftest::rom::baserom;
use difftest::{compare, State};
use game::imports;
use game::recomp::{reg::*, RecompFn};
use game::{anim, misc};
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

fn rd(s: &State, a: u32) -> f64 {
    f64::from_bits((u64::from(word(s, a)) << 32) | u64::from(word(s, a + 4)))
}

fn wd(s: &mut State, a: u32, v: f64) {
    s.rdram.mem().write_f64(a, v);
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

/// Floats in the game's range, with signed zeros, small integers and
/// subnormals.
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

fn bits(x: f32) -> u64 {
    sext(x.to_bits())
}

const O: u32 = 0x8030_0000;
const TABLE: u32 = 0x8030_2000;
const NODES: u32 = 0x8031_0000;

fn node(i: u32) -> u32 {
    NODES + 0x60 * i
}

/// [`func_800181BC`]'s call as the ports make it: `(n, 2, 3, 0x10)` with op
/// 2 at `sp + 0x10` to set flag bits 0 and 1, `(n, 2, -4, 0x10)` with op 3
/// to clear them.
fn flag_call(w: &mut State, frame: u32, n: u32, set: bool) {
    wr(w, SP_AT - frame + 0x10, if set { 2 } else { 3 });
    let v = if set { 3 } else { sext(-4i32 as u32) };
    call_c(w, frame, &[(A0, sext(n)), (A1, 2), (A2, v), (A3, 0x10)], imports::func_800181BC);
}

/// A node table of `n` words, each 0 or one of 96 nodes: mostly
/// distinct (so a skipped entry shows), some of the first four repeating
/// (so the order of the calls shows).
fn table(n: usize) -> BoxedStrategy<Vec<Option<u32>>> {
    prop::collection::vec(prop::option::weighted(0.6, prop_oneof![3 => 0u32..96, 1 => 0u32..4]), n).boxed()
}

/// The table and random nodes (their flag words included).
fn write_table(s: &mut State, seed: u64, entries: &[Option<u32>]) {
    s.randomise_memory(seed ^ 0x7AB1E, NODES, 0x60 * 96);
    for (k, e) in entries.iter().enumerate() {
        wr(s, TABLE + 4 * k as u32, e.map_or(0, node));
    }
}

// ---- func_80073470: show a model's parts ----

fn parts_model(s: &State) -> State {
    let mut w = s.clone();
    saves(&mut w, s, 0x30, &[(0x2C, RA), (0x28, S2), (0x24, S1), (0x20, S0)]);
    if word(&w, O + 0x344) == 0 {
        return w;
    }
    wr(&mut w, 0x800A_6668, 0);
    w.ctx.gpr[S2] = sext(O);
    let entry = |w: &State, off: u32| word(w, word(w, O + 0x344) + off);
    for k in 0..75u32 {
        let n = entry(&w, 4 * k);
        if n != 0 {
            w.ctx.gpr[S0] = u64::from(4 * k);
            flag_call(&mut w, 0x30, n, true);
        }
    }
    let n = entry(&w, 0xF4);
    if n != 0 {
        w.ctx.gpr[S0] = 0x12C;
        flag_call(&mut w, 0x30, n, false);
    }
    w.ctx.gpr[S1] = 0x104;
    for off in [0xF8u32, 0xFC, 0x100] {
        let n = entry(&w, off);
        if n != 0 {
            w.ctx.gpr[S0] = u64::from(off);
            flag_call(&mut w, 0x30, n, true);
        }
    }
    w.ctx.gpr[S0] = 0x104;
    for off in [0x40u32, 0x38, 0x3C] {
        let n = entry(&w, off);
        if n != 0 {
            flag_call(&mut w, 0x30, n, false);
        }
    }
    w
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    /// Tables of 75 words (each 0 or one of four nodes) or a null table.
    #[test]
    fn func_80073470(seed: u64, entries in table(75), null in prop_oneof![5 => Just(false), 1 => Just(true)], g: u32) {
        let mut s = state(seed);
        write_table(&mut s, seed, &entries);
        wr(&mut s, O + 0x344, if null { 0 } else { TABLE });
        wr(&mut s, 0x800A_6668, g);
        s.ctx.gpr[A0] = sext(O);
        let w = parts_model(&s);
        let after = run("func_80073470", misc::func_80073470, &s)?;
        same_memory(&after, &w)?;
    }
}

// ---- func_800735BC / func_80073640: restarting lists of animation objects ----

const LIST: u32 = 0x8030_4000;
const OBJS: u32 = 0x8030_6000;
const KEYS: u32 = 0x8030_5000;

#[derive(Clone, Debug)]
struct Objs {
    n: usize,
    keys: Vec<f32>,
    flags: Vec<u32>,
}

fn objs() -> BoxedStrategy<Objs> {
    (0usize..4, prop::collection::vec(prop_oneof![-30.0f32..60.0, Just(0.0f32), Just(-0.0f32)], 2..6), prop::collection::vec(any::<u32>(), 3))
        .prop_map(|(n, mut keys, flags)| {
            keys.sort_by(|p, q| p.partial_cmp(q).unwrap());
            Objs { n, keys, flags }
        })
        .boxed()
}

fn write_objs(s: &mut State, st: &Objs) {
    for i in 0..st.n {
        let o = OBJS + 0x200 * i as u32;
        wr(s, LIST + 4 * i as u32, o);
        wr(s, o + 0x100, st.flags[i]);
        wr(s, o + 0x104, st.keys.len() as u32);
        wr(s, o + 0x11C, KEYS);
    }
    wr(s, LIST + 4 * st.n as u32, 0);
    for (j, k) in st.keys.iter().enumerate() {
        wf(s, KEYS + 4 * j as u32, *k);
    }
}

/// Both functions: per object, set (`run`) or clear bit 28, the time 0.0,
/// and for `run` the rate `r`.
fn restart_model(s: &State, run: Option<u32>) -> State {
    let mut w = s.clone();
    let frame = if run.is_some() { 0x30 } else { 0x28 };
    let fr = SP_AT - frame;
    if run.is_some() {
        saves(&mut w, s, frame, &[(0x2C, RA), (0x28, S1), (0x24, S0)]);
        save_fpr(&mut w, s, fr + 0x18, 22);
        save_fpr(&mut w, s, fr + 0x10, 20);
    } else {
        saves(&mut w, s, frame, &[(0x24, RA), (0x20, S1), (0x1C, S0)]);
        save_fpr(&mut w, s, fr + 0x10, 20);
    }
    let list = s.ctx.gpr[A0] as u32;
    if word(&w, list) == 0 {
        return w;
    }
    w.ctx.fpr[20].set_u32l(0);
    if let Some(r) = run {
        w.ctx.fpr[22].set_u32l(r);
    }
    w.ctx.gpr[S1] = sext(0x1000_0000);
    let mut cur = list;
    loop {
        w.ctx.gpr[S0] = sext(cur);
        let bit = if run.is_some() { imports::func_80006E50 } else { imports::func_80006E60 };
        let a0 = sext(word(&w, cur));
        call_c(&mut w, frame, &[(A0, a0), (A1, sext(0x1000_0000))], bit);
        let a0 = sext(word(&w, cur));
        call_c(&mut w, frame, &[(A0, a0), (A1, 0)], imports::func_80006E74);
        if let Some(r) = run {
            let a0 = sext(word(&w, cur));
            call_c(&mut w, frame, &[(A0, a0), (A1, sext(r))], imports::func_80006EB4);
        }
        let next = word(&w, cur + 4);
        cur += 4;
        if next == 0 {
            return w;
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    /// Lists of 0 to 3 objects with keys around 0; any rate bits (only
    /// copied).
    #[test]
    fn func_800735BC(seed: u64, st in objs(), r in prop_oneof![any::<u32>(), fin().prop_map(f32::to_bits)]) {
        let mut s = state(seed);
        write_objs(&mut s, &st);
        (s.ctx.gpr[A0], s.ctx.gpr[A1]) = (sext(LIST), sext(r));
        let w = restart_model(&s, Some(r));
        let after = run("func_800735BC", anim::func_800735BC, &s)?;
        same_memory(&after, &w)?;
    }

    #[test]
    fn func_80073640(seed: u64, st in objs()) {
        let mut s = state(seed);
        write_objs(&mut s, &st);
        s.ctx.gpr[A0] = sext(LIST);
        let w = restart_model(&s, None);
        let after = run("func_80073640", anim::func_80073640, &s)?;
        same_memory(&after, &w)?;
    }
}

// ---- func_80073714: the marker node ----

#[derive(Clone, Debug)]
struct Marker {
    null: bool,
    w64: u32,
    w60: u32,
    g1: u32,
    g2: u32,
    g3: u32,
    x: f32,
    flags: u32,
}

fn marker() -> BoxedStrategy<Marker> {
    let flip = |bit: u32| (any::<u32>(), any::<bool>()).prop_map(move |(v, on)| if on { v | bit } else { v & !bit });
    (
        prop_oneof![5 => Just(false), 1 => Just(true)],
        flip(0x40),
        prop_oneof![any::<u32>(), Just(0u32), Just(0x4000u32), Just(0x8_0000u32), any::<u32>().prop_map(|v| v & !0x8_4000)],
        flip(0x100),
        prop_oneof![Just(0u32), any::<u32>()],
        flip(0x1000),
        prop_oneof![fin(), Just(1.5f32), Just(f32::INFINITY), Just(f32::NEG_INFINITY), Just(f32::MAX)],
        any::<u32>(),
    )
        .prop_map(|(null, w64, w60, g1, g2, g3, x, flags)| Marker { null, w64, w60, g1, g2, g3, x, flags })
        .boxed()
}

fn marker_model(s: &State) -> Option<State> {
    let mut w = s.clone();
    saves(&mut w, s, 0x28, &[(0x24, RA), (0x20, S1), (0x1C, S0)]);
    let n = word(&w, O + 0x1994);
    if n == 0 {
        return Some(w);
    }
    let mut hide = if word(&w, O + 0x64) & 0x40 == 0 { true } else { word(&w, O + 0x60) & 0x8_4000 != 0 };
    if word(&w, 0x8009_B7D8) & 0x100 != 0 && word(&w, 0x8009_B7D0) != 0 && word(&w, 0x800D_76F0) & 0x1000 != 0 {
        hide = true;
    }
    (w.ctx.gpr[S0], w.ctx.gpr[S1]) = (sext(n), sext(O));
    if hide {
        flag_call(&mut w, 0x28, n, false);
        return Some(w);
    }
    flag_call(&mut w, 0x28, n, true);
    let n = word(&w, O + 0x1994);
    w.ctx.gpr[S0] = sext(n);
    let x = rf(&w, O + 0x188);
    let z = sub(add(x, x)?, 3.0)?;
    call_c(&mut w, 0x28, &[(A0, sext(n)), (A1, 0), (A2, 0), (A3, bits(z))], imports::func_80017B7C);
    Some(w)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// Each test's bits on and off, the globals' conjunction, a null node.
    #[test]
    fn func_80073714(seed: u64, st in marker()) {
        let mut s = state(seed);
        let n = node(0);
        s.randomise_memory(seed ^ 0x3714, n, 0x60);
        wr(&mut s, O + 0x1994, if st.null { 0 } else { n });
        wr(&mut s, O + 0x64, st.w64);
        wr(&mut s, O + 0x60, st.w60);
        wf(&mut s, O + 0x188, st.x);
        wr(&mut s, 0x8009_B7D8, st.g1);
        wr(&mut s, 0x8009_B7D0, st.g2);
        wr(&mut s, 0x800D_76F0, st.g3);
        wr(&mut s, n + 4, st.flags);
        s.ctx.gpr[A0] = sext(O);
        let w = marker_model(&s);
        prop_assume!(w.is_some());
        let after = run("func_80073714", misc::func_80073714, &s)?;
        same_memory(&after, &w.unwrap())?;
    }
}

// ---- func_80074B08: hide a set of parts ----

fn hide_model(s: &State) -> State {
    let mut w = s.clone();
    saves(&mut w, s, 0x28, &[(0x24, RA), (0x20, S0)]);
    if word(&w, O + 0x60) & 0x20 == 0 && (word(&w, O + 0x64) << 5) as i32 >= 0 {
        return w;
    }
    let v = word(&w, O + 0x64);
    let set: [u32; 5] = if v & 0x8000 != 0 {
        [4, 0x18, 0x28, 0xF8, 0x10C]
    } else if ((v << 15) as i32) < 0 {
        [8, 0x18, 0x2C, 0xFC, 0x110]
    } else {
        return w;
    };
    w.ctx.gpr[S0] = sext(O);
    for off in set {
        let n = word(&w, word(&w, O + 0x344) + off);
        if n != 0 {
            flag_call(&mut w, 0x28, n, false);
        }
    }
    w
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// Bit 5 of `+0x60`, bits 26, 15 and 16 of `+0x64` on and off; tables
    /// of 0x45 words.
    #[test]
    fn func_80074B08(seed: u64, entries in table(0x45), w60: u32, b5: bool, w64: u32, b26: bool, b15: bool, b16: bool) {
        let mut s = state(seed);
        write_table(&mut s, seed, &entries);
        wr(&mut s, O + 0x344, TABLE);
        let w60 = if b5 { w60 | 0x20 } else { w60 & !0x20 };
        let mut w64 = w64 & !0x0400_8000 & !0x1_0000;
        w64 |= if b26 { 0x0400_0000 } else { 0 } | if b15 { 0x8000 } else { 0 } | if b16 { 0x1_0000 } else { 0 };
        wr(&mut s, O + 0x60, w60);
        wr(&mut s, O + 0x64, w64);
        s.ctx.gpr[A0] = sext(O);
        let w = hide_model(&s);
        let after = run("func_80074B08", misc::func_80074B08, &s)?;
        same_memory(&after, &w)?;
    }
}

// ---- func_800755FC: sharing materials between two trees ----

const N_AT: u32 = 0x8011_C8D8;
const C_AT: u32 = 0x8011_C8DC;
const MLIST: u32 = 0x8011_C8B0;
const TREE_A: u32 = 0x8032_0000;
const TREE_B: u32 = 0x8034_0000;

/// A tree: node `i` at `base + 0x100 i` with its child list at `+0x80`;
/// `kind` 0 is a material node (type 0x3064: its children are records
/// whose first word is a material or 0), 1 a group (bit 14: children are
/// nodes), 2 neither. Records at `base + 0x8000`, materials (with their
/// id at `+8`) at `base + 0xC000`.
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

fn share_model(s: &State) -> State {
    let mut w = s.clone();
    let (a, b) = (s.ctx.gpr[A0], s.ctx.gpr[A1]);
    wr(&mut w, N_AT, 0);
    wr(&mut w, C_AT, 0);
    saves(&mut w, s, 0x18, &[(0x14, RA), (0x18, A0)]);
    call_c(&mut w, 0x18, &[(A0, b)], imports::func_8007531C);
    if word(&w, N_AT) as i32 > 0 {
        call_c(&mut w, 0x18, &[(A0, a)], imports::func_80075490);
    }
    w
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    /// Two trees (or the same one twice), the counts anything before they
    /// are cleared, the rotating index around the list.
    #[test]
    fn func_800755FC(seed: u64, ta in tree_strategy(), tb in tree_strategy(), same: bool, n: u32, c: u32,
                     i in prop_oneof![0u32..12, (-12i32..0).prop_map(|x| x as u32)]) {
        let mut s = state(seed);
        tree(&mut s, TREE_A, &ta);
        tree(&mut s, TREE_B, &tb);
        wr(&mut s, N_AT, n);
        wr(&mut s, C_AT, c);
        wr(&mut s, 0x800A_66C4, i);
        s.randomise_memory(seed ^ 0x55FC, MLIST, 0x28);
        let b = if same { TREE_A } else { TREE_B };
        (s.ctx.gpr[A0], s.ctx.gpr[A1]) = (sext(TREE_A), sext(b));
        let w = share_model(&s);
        let after = run("func_800755FC", misc::func_800755FC, &s)?;
        same_memory(&after, &w)?;
    }
}

// ---- func_80075940: placing the marker from a list ----

const MNODE: u32 = 0x8011_C7A0;
const MLIST_AT: u32 = 0x8011_C7A4;
const MMAT: u32 = 0x8011_C7A8;
const ALIST: u32 = 0x8030_4800;

#[derive(Clone, Debug)]
struct Place {
    node: bool,
    list: bool,
    objs: Vec<(u32, f32, f32)>,
    i: u32,
    konst: Option<u32>,
}

fn place() -> BoxedStrategy<Place> {
    let obj = (any::<u32>(), any::<bool>(), fin(), fin(), any::<bool>()).prop_map(|(f, run, end, t, tie)| {
        let f = if run { f | 0x1000_0000 } else { f & !0x1000_0000 };
        (f, end, if tie { end } else { t })
    });
    (
        prop_oneof![6 => Just(true), 1 => Just(false)],
        prop_oneof![6 => Just(true), 1 => Just(false)],
        prop::collection::vec(obj, 0..4),
        prop_oneof![0u32..6, Just(u32::MAX), (-8i32..-1).prop_map(|x| x as u32), Just(0x8000_0000u32)],
        prop::option::of(any::<u32>()),
    )
        .prop_map(|(node, list, objs, i, konst)| Place { node, list, objs, i, konst })
        .boxed()
}

fn place_model(s: &State) -> State {
    let mut w = s.clone();
    let fr = SP_AT - 0x70;
    saves(&mut w, s, 0x70, &[(0x1C, RA), (0x70, A0)]);
    let o = s.ctx.gpr[A0] as u32;
    if word(&w, MNODE) == 0 || word(&w, MLIST_AT) == 0 {
        return w;
    }
    let a0 = sext(word(&w, MLIST_AT));
    let stop = call_c(&mut w, 0x70, &[(A0, a0)], imports::func_800736AC);
    if stop != 0 {
        let n = word(&w, MNODE);
        if n != 0 {
            flag_call(&mut w, 0x70, n, false);
        }
        wr(&mut w, o + 0x324, u32::MAX);
        let v = word(&w, 0x800A_D9C0);
        wr(&mut w, 0x8011_C7E0, v);
        return w;
    }
    call_c(&mut w, 0x70, &[(A0, sext(fr + 0x30)), (A1, sext(MMAT))], imports::func_800156DC);
    let i = word(&w, o + 0x324);
    if (i as i32) >= 0 {
        call_c(&mut w, 0x70, &[(A0, sext(fr + 0x60)), (A1, sext(o.wrapping_add(i << 6).wrapping_add(0x380)))], imports::func_80015288);
    }
    call_c(&mut w, 0x70, &[(A0, sext(MMAT)), (A1, sext(fr + 0x30))], imports::func_800156DC);
    let a0 = sext(word(&w, MNODE));
    call_c(&mut w, 0x70, &[(A0, a0), (A1, sext(fr + 0x30))], imports::func_80017BA8);
    let n = word(&w, MNODE);
    if n != 0 {
        flag_call(&mut w, 0x70, n, true);
    }
    w
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// Lists whose objects run or not and reach their end (ties included),
    /// a point index past both signs, the copied constant perturbed.
    #[test]
    fn func_80075940(seed: u64, st in place()) {
        let mut s = state(seed);
        s.randomise_memory(seed ^ 0x5940, MMAT, 0x40);
        s.randomise_memory(seed ^ 0x5941, node(0), 0x60);
        s.randomise_memory(seed ^ 0x5942, O + 0x380, 0x180);
        wr(&mut s, MNODE, if st.node { node(0) } else { 0 });
        wr(&mut s, MLIST_AT, if st.list { ALIST } else { 0 });
        for (k, &(f, end, t)) in st.objs.iter().enumerate() {
            let a = OBJS + 0x200 * k as u32;
            wr(&mut s, ALIST + 4 * k as u32, a);
            wr(&mut s, a + 0x100, f);
            wf(&mut s, a + 0x108, end);
            wf(&mut s, a + 0x114, t);
        }
        wr(&mut s, ALIST + 4 * st.objs.len() as u32, 0);
        wr(&mut s, O + 0x324, st.i);
        if let Some(k) = st.konst {
            wr(&mut s, 0x800A_D9C0, k);
        }
        s.ctx.gpr[A0] = sext(O);
        let w = place_model(&s);
        let after = run("func_80075940", misc::func_80075940, &s)?;
        same_memory(&after, &w)?;
    }
}

// ---- func_80075FC4: the beam matrix between two pods' points ----

const MA: u32 = 0x8030_8000;
const MB: u32 = 0x8030_8100;
const MOUT: u32 = 0x8030_8200;
const PODS: u32 = 0x800A_5CA0;

#[derive(Clone, Debug)]
struct Pods {
    a: [f32; 16],
    b: [f32; 16],
    sx: f32,
    sy: f32,
    k: u32,
    rom: bool,
    e: [f32; 6],
    konst: Option<f32>,
    same: bool,
}

fn pods() -> BoxedStrategy<Pods> {
    (
        (prop::array::uniform16(fin()), prop::array::uniform16(fin()), fin(), fin()),
        (0u32..26, any::<bool>(), prop::array::uniform6(fin()), prop::option::of(fin()), prop_oneof![6 => Just(false), 1 => Just(true)]),
    )
        .prop_map(|((a, b, sx, sy), (k, rom, e, konst, same))| Pods { a, b, sx, sy, k, rom, e, konst, same })
        .boxed()
}

fn pods_model(s: &State) -> Option<State> {
    let mut w = s.clone();
    let fr = SP_AT - 0xB0;
    saves(&mut w, s, 0xB0, &[(0x20, S0), (0x24, RA), (0xB4, A1), (0xB8, A2), (0xBC, A3)]);
    let (a, b) = (s.ctx.gpr[A0] as u32, s.ctx.gpr[A1] as u32);
    let (sx, sy) = (f32::from_bits(s.ctx.gpr[A2] as u32), f32::from_bits(s.ctx.gpr[A3] as u32));
    let ptr = |x: u32| sext(x);
    w.ctx.gpr[S0] = ptr(a);
    call_c(&mut w, 0xB0, &[(A0, ptr(fr + 0xA4)), (A1, ptr(a + 0x30))], imports::func_80015288);
    call_c(&mut w, 0xB0, &[(A0, ptr(fr + 0x98)), (A1, ptr(b + 0x30))], imports::func_80015288);
    let k = word(&w, SP_AT + 0x10);
    let e = PODS.wrapping_add(k.wrapping_mul(0x6C));
    let u = [mul(rf(&w, e + 0x24), sx)?, rf(&w, e + 0x28), rf(&w, e + 0x2C)];
    let v = [mul(rf(&w, e + 0x30), sx)?, rf(&w, e + 0x34), mul(rf(&w, e + 0x38), sy)?];
    for j in 0..3u32 {
        wf(&mut w, fr + 0x8C + 4 * j, u[j as usize]);
        wf(&mut w, fr + 0x80 + 4 * j, v[j as usize]);
    }
    call_c(&mut w, 0xB0, &[(A0, ptr(fr + 0x8C)), (A1, ptr(fr + 0x8C)), (A2, ptr(a))], imports::func_80016BF4);
    call_c(&mut w, 0xB0, &[(A0, ptr(fr + 0xA4)), (A1, ptr(fr + 0x8C)), (A2, ptr(fr + 0xA4))], imports::func_80015328);
    w.ctx.gpr[S0] = ptr(fr + 0x80);
    call_c(&mut w, 0xB0, &[(A0, ptr(fr + 0x80)), (A1, ptr(fr + 0x80)), (A2, ptr(b))], imports::func_80016BF4);
    call_c(&mut w, 0xB0, &[(A0, ptr(fr + 0x98)), (A1, ptr(fr + 0x80)), (A2, ptr(fr + 0x98))], imports::func_80015328);
    call_c(&mut w, 0xB0, &[(A0, ptr(fr + 0x74)), (A1, ptr(fr + 0xA4)), (A2, ptr(fr + 0x98))], imports::func_8001535C);
    call_c(&mut w, 0xB0, &[(A0, ptr(fr + 0x74))], imports::func_800153C0);
    let l = w.ctx.fpr[0].fl();
    wf(&mut w, fr + 0x70, l);
    call_c(&mut w, 0xB0, &[(A0, ptr(fr + 0x74))], imports::func_800154D0);
    w.ctx.gpr[S0] = ptr(fr + 0x30);
    let p = [word(&w, fr + 0xA4), word(&w, fr + 0xA8), word(&w, fr + 0xAC)];
    call_c(&mut w, 0xB0, &[(A0, ptr(fr + 0x30)), (A1, sext(p[0])), (A2, sext(p[1])), (A3, sext(p[2]))], imports::func_80017580);
    call_c(&mut w, 0xB0, &[(A0, ptr(fr + 0x40)), (A1, ptr(fr + 0x74))], imports::func_80015288);
    call_c(&mut w, 0xB0, &[(A0, ptr(fr + 0x50)), (A1, 0), (A2, 0), (A3, bits(1.0))], imports::func_80015268);
    call_c(&mut w, 0xB0, &[(A0, ptr(fr + 0x30)), (A1, ptr(fr + 0x40)), (A2, ptr(fr + 0x50))], imports::func_80015538);
    call_c(&mut w, 0xB0, &[(A0, ptr(fr + 0x50)), (A1, ptr(fr + 0x30)), (A2, ptr(fr + 0x40))], imports::func_80015538);
    let kk = rf(&w, 0x800A_D9D4);
    let y = div(l, 100.0)?;
    wr(&mut w, fr + 0x10, fr + 0x30);
    call_c(&mut w, 0xB0, &[(A0, ptr(fr + 0x30)), (A1, bits(kk)), (A2, bits(y)), (A3, bits(kk))], imports::func_80017918);
    let a0 = sext(word(&w, SP_AT + 0x14));
    call_c(&mut w, 0xB0, &[(A0, a0), (A1, ptr(fr + 0x30))], imports::func_800156DC);
    Some(w)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// Matrices and scales in the game's range, the ROM's records (0..25)
    /// or written ones, the scale constant perturbed, and both points the
    /// same (a zero `d`, left unnormalised).
    #[test]
    fn func_80075FC4(seed: u64, st in pods()) {
        let mut s = state(seed);
        let mut st = st;
        if st.same {
            st.b = st.a;
            st.sy = 1.0;
            st.rom = false;
            (st.e[3], st.e[4], st.e[5]) = (st.e[0], st.e[1], st.e[2]);
        }
        for j in 0..16u32 {
            wf(&mut s, MA + 4 * j, st.a[j as usize]);
            wf(&mut s, MB + 4 * j, st.b[j as usize]);
        }
        let e = PODS + 0x6C * st.k;
        if !st.rom {
            for j in 0..6u32 {
                wf(&mut s, e + 0x24 + 4 * j, st.e[j as usize]);
            }
        }
        // The ROM's records 0..25 are finite (asserted, not assumed).
        for j in 0..6u32 {
            prop_assert!(rf(&s, e + 0x24 + 4 * j).is_finite());
        }
        if let Some(k) = st.konst {
            wf(&mut s, 0x800A_D9D4, k);
        }
        s.randomise_memory(seed ^ 0x5FC4, MOUT, 0x40);
        wr(&mut s, SP_AT + 0x10, st.k);
        wr(&mut s, SP_AT + 0x14, MOUT);
        (s.ctx.gpr[A0], s.ctx.gpr[A1], s.ctx.gpr[A2], s.ctx.gpr[A3]) = (sext(MA), sext(MB), bits(st.sx), bits(st.sy));
        let w = pods_model(&s);
        prop_assume!(w.is_some());
        let after = run("func_80075FC4", misc::func_80075FC4, &s)?;
        same_memory(&after, &w.unwrap())?;
    }
}

// ---- func_800738D4: a part stretched between two points ----

const G_AT: u32 = 0x800A_6664;
const C_CONST: u32 = 0x800A_D930;
const D_CONST: u32 = 0x800A_D938;
const K_CONST: u32 = 0x800A_D940;
const PV: u32 = 0x8030_9000;
const QV: u32 = 0x8030_9010;

/// The value the function compares with the double: `G - f32(h) c`,
/// squared if positive (with `G = 1000.0` for kind 2).
fn stretch_t(s: &State) -> Option<f32> {
    let g = if word(s, O + 0x60) & 0xF == 2 { 1000.0 } else { rf(s, G_AT) };
    let h = half(s, O + 4) as i16 as f32;
    let t = sub(g, mul(h, rf(s, C_CONST))?)?;
    if 0.0 < t {
        mul(t, t)
    } else {
        Some(t)
    }
}

fn stretch_model(s: &State) -> Option<State> {
    let mut w = s.clone();
    let fr = SP_AT - 0xB0;
    saves(&mut w, s, 0xB0, &[(0x24, RA), (0x20, S0)]);
    if word(&w, O + 0x344) == 0 {
        return Some(w);
    }
    let (a, b) = if s.ctx.gpr[A1] == 1 { (6u32, 7u32) } else { (8, 9) };
    wr(&mut w, fr + 0x44, a);
    wr(&mut w, fr + 0x40, b);
    let t = stretch_t(&w)?;
    if word(&w, O + 0x60) & 0xF == 2 {
        wf(&mut w, G_AT, 1000.0);
    }
    let c = rf(&w, C_CONST);
    let (ma, mb) = (O + 0x350 + 0x40 * a, O + 0x350 + 0x40 * b);
    let ptr = |x: u32| sext(x);
    w.ctx.gpr[S0] = ptr(O);
    if f64::from(t) < rd(&w, D_CONST) {
        let n = word(&w, word(&w, O + 0x344) + 4 * a);
        if n != 0 {
            flag_call(&mut w, 0xB0, n, false);
        }
        call_c(&mut w, 0xB0, &[(A0, ptr(ma)), (A1, 0), (A2, 0), (A3, bits(-100000.0))], imports::func_80017580);
        call_c(&mut w, 0xB0, &[(A0, ptr(mb))], imports::func_80017874);
        return Some(w);
    }
    let mut sc = mul(t, 8.0)?;
    if 1.0 < sc {
        sc = 1.0;
    }
    let mut u = mul(t, c)?;
    if 1.0 < u {
        u = 1.0;
    }
    let (p, q) = (s.ctx.gpr[A2] as u32, s.ctx.gpr[A3] as u32);
    let mut d = [0.0f32; 3];
    for j in 0..3u32 {
        d[j as usize] = sub(rf(&w, p + 4 * j), rf(&w, q + 4 * j))?;
        wf(&mut w, fr + 0xA4 + 4 * j, d[j as usize]);
    }
    wf(&mut w, fr + 0x48, sc);
    wf(&mut w, fr + 0x4C, u);
    wr(&mut w, SP_AT + 8, p);
    wr(&mut w, SP_AT + 0xC, q);
    call_c(&mut w, 0xB0, &[(A0, ptr(fr + 0xA4))], imports::func_800153C0);
    let l = w.ctx.fpr[0].fl();
    wf(&mut w, fr + 0x54, l);
    let inv = div(1.0, l)?;
    // A zero or underflowing length: 0 * inf, or inf / inf in the
    // normalisation, reaches a guarded operand.
    if !inv.is_finite() || d.iter().any(|&x| (x * inv).is_nan()) {
        return None;
    }
    call_c(&mut w, 0xB0, &[(A0, ptr(fr + 0xA4)), (A1, bits(inv)), (A2, ptr(fr + 0xA4))], imports::func_800155C0);
    let (dx, dy) = (rf(&w, fr + 0xA4), rf(&w, fr + 0xA8));
    wf(&mut w, fr + 0x9C, -ok(dx)?);
    wf(&mut w, fr + 0x98, dy);
    wr(&mut w, fr + 0xA0, 0);
    call_c(&mut w, 0xB0, &[(A0, ptr(fr + 0x98))], imports::func_800154D0);
    call_c(&mut w, 0xB0, &[(A0, ptr(fr + 0x58)), (A1, ptr(fr + 0xA4)), (A2, ptr(fr + 0x98))], imports::func_80015538);
    call_c(&mut w, 0xB0, &[(A0, ptr(fr + 0x78)), (A1, ptr(fr + 0xA4))], imports::func_80015288);
    call_c(&mut w, 0xB0, &[(A0, ptr(fr + 0x68)), (A1, ptr(fr + 0x98))], imports::func_80015288);
    for off in [0x64u32, 0x74, 0x84] {
        wr(&mut w, fr + off, 0);
    }
    wf(&mut w, fr + 0x94, 1.0);
    call_c(&mut w, 0xB0, &[(A0, ptr(fr + 0x88)), (A1, bits(0.5)), (A2, ptr(p))], imports::func_800155C0);
    call_c(&mut w, 0xB0, &[(A0, ptr(fr + 0x88)), (A1, ptr(fr + 0x88)), (A2, bits(0.5)), (A3, ptr(q))], imports::func_800155EC);
    wr(&mut w, fr + 0x30, ma);
    call_c(&mut w, 0xB0, &[(A0, ptr(ma)), (A1, ptr(fr + 0x58))], imports::func_800156DC);
    let x = mul(u, rf(&w, K_CONST))?;
    let z = div(mul(sc, l)?, 20.0)?;
    call_c(&mut w, 0xB0, &[(A0, ptr(fr + 0x58)), (A1, bits(x)), (A2, bits(u)), (A3, bits(z))], imports::func_80017520);
    wr(&mut w, fr + 0x2C, mb);
    call_c(&mut w, 0xB0, &[(A0, ptr(mb)), (A1, ptr(fr + 0x58))], imports::func_800156DC);
    let entry = |w: &State, k: u32| word(w, word(w, O + 0x344) + 4 * k);
    let na = entry(&w, a);
    if na != 0 {
        wr(&mut w, fr + 0x38, 4 * a);
        flag_call(&mut w, 0xB0, na, true);
    }
    let nb = entry(&w, b);
    if nb != 0 {
        wr(&mut w, fr + 0x38, 4 * a);
        call_c(&mut w, 0xB0, &[(A0, ptr(nb)), (A1, ptr(mb))], imports::func_80017BA8);
    }
    let na = entry(&w, a);
    if na != 0 {
        call_c(&mut w, 0xB0, &[(A0, ptr(na)), (A1, ptr(ma))], imports::func_80017BA8);
    }
    Some(w)
}

/// How the test sets `G`: random, `fl(h c) + delta` (a small positive
/// `t`, where fusing `h c` into the subtraction shows), exactly `fl(h c)`
/// (`t = 0`), or -0.0 with `h = 0` (`t = -0.0`, which squaring would make
/// +0.0).
#[derive(Clone, Debug)]
enum GMode {
    Any(f32),
    Near(f32),
    Exact,
    NegZero,
}

/// How the test sets the double: the ROM's, random, or the doubles at and
/// next to `f64(t)`.
#[derive(Clone, Debug)]
enum DMode {
    Rom,
    Any(f64),
    Tie(i8),
}

#[derive(Clone, Debug)]
struct Stretch {
    null: bool,
    kind: u64,
    w60: u32,
    h: i16,
    g: GMode,
    c: Option<f32>,
    d: DMode,
    k: Option<f32>,
    p: [f32; 3],
    q: [f32; 3],
    na: Option<u32>,
    nb: Option<u32>,
}

fn stretch() -> BoxedStrategy<Stretch> {
    let gmode = prop_oneof![
        2 => prop_oneof![fin(), -5000.0f32..5000.0].prop_map(GMode::Any),
        3 => prop_oneof![0.0f32..1.0, 0.0f32..0.01, 1.0f32..4.0].prop_map(GMode::Near),
        1 => Just(GMode::Exact),
        1 => Just(GMode::NegZero),
    ];
    let dmode = prop_oneof![
        2 => Just(DMode::Rom),
        1 => prop_oneof![-1.0f64..1.0, Just(0.0f64), Just(-0.0f64)].prop_map(DMode::Any),
        2 => (-1i8..=1).prop_map(DMode::Tie),
    ];
    let vec3 = || prop::array::uniform3(fin());
    (
        (prop_oneof![7 => Just(false), 1 => Just(true)], prop_oneof![Just(0u64), Just(1u64), Just(2u64), any::<u32>().prop_map(sext)], prop_oneof![any::<u32>(), any::<u32>().prop_map(|v| (v & !0xF) | 2)], any::<i16>()),
        (gmode, prop::option::of(fin()), dmode, prop::option::of(fin())),
        (vec3(), vec3(), prop::option::weighted(0.7, 0u32..3), prop::option::weighted(0.7, 0u32..3)),
    )
        .prop_map(|((null, kind, w60, h), (g, c, d, k), (p, q, na, nb))| Stretch { null, kind, w60, h, g, c, d, k, p, q, na, nb })
        .boxed()
}

fn stretch_state(seed: u64, st: &Stretch) -> Option<State> {
    let mut s = state(seed);
    s.randomise_memory(seed ^ 0x38D4, O + 0x350 + 0x180, 0x100);
    s.randomise_memory(seed ^ 0x38D5, NODES, 0x120);
    for k in 0..12u32 {
        wr(&mut s, TABLE + 4 * k, 0);
    }
    let (a, b) = if st.kind == 1 { (6u32, 7u32) } else { (8, 9) };
    wr(&mut s, TABLE + 4 * a, st.na.map_or(0, node));
    wr(&mut s, TABLE + 4 * b, st.nb.map_or(0, node));
    wr(&mut s, O + 0x344, if st.null { 0 } else { TABLE });
    wr(&mut s, O + 0x60, st.w60);
    let h = if matches!(st.g, GMode::NegZero) { 0 } else { st.h };
    wh(&mut s, O + 4, h as u16);
    if let Some(c) = st.c {
        wf(&mut s, C_CONST, c);
    }
    if let Some(k) = st.k {
        wf(&mut s, K_CONST, k);
    }
    let hc = mul(f32::from(h), rf(&s, C_CONST))?;
    let g = match st.g {
        GMode::Any(g) => g,
        GMode::Near(dt) => hc + dt,
        GMode::Exact => hc,
        GMode::NegZero => -0.0,
    };
    wf(&mut s, G_AT, g);
    match st.d {
        DMode::Rom => {}
        DMode::Any(d) => wd(&mut s, D_CONST, d),
        DMode::Tie(k) => {
            let t = f64::from(stretch_t(&s)?);
            let d = match k {
                -1 => t.next_down(),
                1 => t.next_up(),
                _ => t,
            };
            wd(&mut s, D_CONST, d);
        }
    }
    for j in 0..3u32 {
        wf(&mut s, PV + 4 * j, st.p[j as usize]);
        wf(&mut s, QV + 4 * j, st.q[j as usize]);
    }
    (s.ctx.gpr[A0], s.ctx.gpr[A1], s.ctx.gpr[A2], s.ctx.gpr[A3]) = (sext(O), st.kind, sext(PV), sext(QV));
    Some(s)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1024))]

    /// Both kinds, kind 2's write, `t` at 0 and just above it, the double
    /// at `f64(t)` and next to it, the constants perturbed, null and shared
    /// nodes.
    #[test]
    fn func_800738D4(seed: u64, st in stretch()) {
        let s = stretch_state(seed, &st);
        prop_assume!(s.is_some());
        let s = s.unwrap();
        let w = stretch_model(&s);
        prop_assume!(w.is_some());
        let after = run("func_800738D4", misc::func_800738D4, &s)?;
        same_memory(&after, &w.unwrap())?;
    }
}
