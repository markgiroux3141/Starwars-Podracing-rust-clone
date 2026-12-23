//! Depth 3 at 0x80077C94..0x8007CC48 (game::misc): elements that stop,
//! start or restart the object lists `[0x8011C8F0 + 4i]` with their nodes
//! `[0x8011C910 + 4i]` (by an element's kind, at the centre of a node's
//! box, at a node's transform). Recompiled C vs Rust with the callees as
//! C. The models replay the callees' C on a copy of the state in the same
//! order with the same arguments (and the s registers the port holds),
//! adding the functions' own stores; whole RDRAM is compared (the C and
//! the port are compared on every register too). The data segment is
//! loaded from the ROM and the functions' own constants are perturbed in
//! some cases.

// Tests are named after the functions (func_8007B828), capitals included.
#![allow(non_snake_case)]

use difftest::rom::baserom;
use difftest::{compare, State};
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

/// A data-segment word as the ROM image has it.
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

fn rh(s: &State, a: u32) -> u16 {
    let w = word(s, a & !3);
    (if a & 2 == 0 { w >> 16 } else { w }) as u16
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

/// Hide: `func_800181BC(n, 2, -4, 0x10, 3)`; show: `(n, 2, 3, 0x10, 2)`;
/// the op is the stack argument at `[sp + 0x10]` of a frame of `frame`.
fn node_op(w: &mut State, frame: u32, n: u32, show: bool) {
    wr(w, SP_AT - frame + 0x10, if show { 2 } else { 3 });
    let v = if show { 3 } else { (-4i64) as u64 };
    call_c(w, frame, &[(A0, sext(n)), (A1, 2), (A2, v), (A3, 0x10)], imports::func_800181BC);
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

fn float() -> BoxedStrategy<f32> {
    prop_oneof![
        Just(0.0f32),
        Just(-0.0f32),
        (1u32..0x0080_0000).prop_map(f32::from_bits),
        Just(1.0f32),
        (-64i32..64).prop_map(|n| n as f32 + 0.5),
        -1.0e4f32..1.0e4f32,
        any::<u32>().prop_map(f32::from_bits).prop_filter("finite", |x| x.is_finite()),
    ]
    .boxed()
}

fn ordinary() -> BoxedStrategy<f32> {
    prop_oneof![4 => -1.0e3f32..1.0e3f32, 2 => -1.0f32..1.0, 2 => (-3i32..=3).prop_map(|n| n as f32), 1 => float()].boxed()
}

fn unit() -> BoxedStrategy<f32> {
    prop_oneof![4 => -0.5f32..0.5, 1 => Just(0.0f32), 1 => Just(-0.0f32), 1 => Just(1.0f32)].boxed()
}

// ---- pools: "Toss" (id 0x546F7373) and "cMan" (0x634D616E) ----

const TOSS: u32 = 0x546F_7373;
const CMAN: u32 = 0x634D_616E;
const SHAK: u32 = 0x5368_616B;
const POOL_LIST: u32 = 0x8030_A000;
const POOL_DESCS: u32 = 0x8030_A100;
const POOL_ELEMS: u32 = 0x8030_B000;
/// func_8005F31C, a verified callback: `[elem + 0x14] += 1`, `[elem + 0x18]
/// = arg` (see indirect.rs).
const MARK: u32 = 0x8005_F31C;
const SIZE: u32 = 0x100;

/// Element `i` (0..4) of pool `k` (0: Toss, 1: cMan).
fn elem(k: u32, i: u32) -> u32 {
    POOL_ELEMS + 0x400 * k + SIZE * i
}

/// The two pools, each of four elements, the callbacks MARK or none;
/// element `i` of pool `k` flagged (bit 8 of `+6`) by `flagged[k][i]`.
fn registry(s: &mut State, seed: u64, callbacks: [u32; 2], flagged: [[bool; 4]; 2]) {
    s.randomise_memory(seed ^ 2, POOL_LIST, 0x200);
    s.randomise_memory(seed ^ 3, POOL_ELEMS, 0x800);
    let mut m = s.rdram.mem();
    m.write_u32(0x800A_2170, POOL_LIST);
    for (k, id) in [TOSS, CMAN].into_iter().enumerate() {
        let d = POOL_DESCS + 0x40 * k as u32;
        m.write_u32(POOL_LIST + 4 * k as u32, d);
        m.write_u32(d, id);
        m.write_u32(d + 8, 4);
        m.write_u32(d + 0xC, SIZE);
        m.write_u32(d + 0x10, elem(k as u32, 0));
        m.write_u32(d + 0x24, callbacks[k]);
        for i in 0..4u32 {
            let e = elem(k as u32, i);
            m.write_u32(e, id);
            let h = m.read_u16(e + 6);
            m.write_u16(e + 6, if flagged[k][i as usize] { h | 0x100 } else { h & !0x100 });
        }
    }
    m.write_u32(POOL_LIST + 8, 0);
}

#[derive(Clone, Debug)]
struct Pools {
    flagged: [[bool; 4]; 2],
    callbacks: [u32; 2],
    idx: u32,
}

fn pools() -> BoxedStrategy<Pools> {
    (
        prop::array::uniform2(prop::array::uniform4(prop::bool::weighted(0.3))),
        prop::array::uniform2(prop_oneof![3 => Just(MARK), 1 => Just(0u32)]),
        0u32..4,
    )
        .prop_map(|(flagged, callbacks, idx)| Pools { flagged, callbacks, idx })
        .boxed()
}

// ---- object lists [0x8011C8F0 + 4i] and their nodes [0x8011C910 + 4i] ----

const LISTS: u32 = 0x8011_C8F0;
const TABLE: u32 = 0x8011_C910;
const LIST: u32 = 0x8030_2000;
const OBJS: u32 = 0x8030_0000;
const KEYS: u32 = 0x8030_3000;

fn list_at(i: u32) -> u32 {
    LIST + 0x20 * i
}

fn obj(k: u32) -> u32 {
    OBJS + 0x200 * k
}

#[derive(Clone, Debug)]
struct Lists {
    /// The objects of each list (indices into the six objects).
    lists: [Vec<u8>; 8],
    flags: [u32; 6],
    /// `[o + 0x108]`, `[o + 0x114]`: the end and the time.
    ends: [(f32, f32); 6],
    keys: Vec<f32>,
}

fn time() -> BoxedStrategy<f32> {
    prop_oneof![Just(0.0f32), Just(-0.0f32), Just(1.0f32), 0.0f32..60.0, -1.0f32..1.0].boxed()
}

fn lists() -> BoxedStrategy<Lists> {
    (
        prop::array::uniform8(prop::collection::vec(0u8..6, 0..4)),
        prop::array::uniform6((any::<u32>(), prop::bool::weighted(0.85)).prop_map(|(f, run)| if run { f | 0x1000_0000 } else { f & !0x1000_0000 })),
        prop::array::uniform6(prop_oneof![1 => time().prop_map(|t| (t, t)), 4 => (time(), time())]),
        prop::collection::vec(prop_oneof![0.0f32..60.0, Just(0.0f32)], 2..6).prop_map(|mut k| {
            k.sort_by(|p, q| p.partial_cmp(q).unwrap());
            k
        }),
    )
        .prop_map(|(lists, flags, ends, keys)| Lists { lists, flags, ends, keys })
        .boxed()
}

fn put_lists(s: &mut State, seed: u64, l: &Lists) {
    s.randomise_memory(seed ^ 0xB6C, OBJS, 0xC00);
    s.randomise_memory(seed ^ 0xB6D, LIST, 0x100);
    for k in 0..6u32 {
        let o = obj(k);
        wr(s, o + 0x100, l.flags[k as usize]);
        wr(s, o + 0x104, l.keys.len() as u32);
        wf(s, o + 0x108, l.ends[k as usize].0);
        wf(s, o + 0x114, l.ends[k as usize].1);
        wr(s, o + 0x11C, KEYS);
    }
    for (i, objs) in l.lists.iter().enumerate() {
        let a = list_at(i as u32);
        wr(s, LISTS + 4 * i as u32, a);
        for (j, &k) in objs.iter().enumerate() {
            wr(s, a + 4 * j as u32, obj(u32::from(k)));
        }
        wr(s, a + 4 * objs.len() as u32, 0);
    }
    for (j, k) in l.keys.iter().enumerate() {
        wf(s, KEYS + 4 * j as u32, *k);
    }
}

/// Nodes for the table: `NODES + 0x100 k` of type 0x3064 (children whose
/// first word is a material pointer or 0, materials with `+0xC` zero or
/// not), 0x1234 (no material) or 0x5064 (a group of later nodes).
const NODES: u32 = 0x8032_0000;
const KIDS: u32 = 0x8032_8000;
const MATS: u32 = 0x8032_C000;

fn node(k: u32) -> u32 {
    NODES + 0x100 * k
}

#[derive(Clone, Debug)]
struct Node {
    ty: u8,
    kids: Vec<(u8, bool)>,
}

#[derive(Clone, Debug)]
struct Table {
    nodes: [Node; 8],
    /// Table entry `i`: node `i` or 0.
    present: [bool; 8],
}

fn table() -> BoxedStrategy<Table> {
    let nd = (0u8..3, prop::collection::vec((0u8..8, any::<bool>()), 0..4)).prop_map(|(ty, kids)| Node { ty, kids });
    (prop::array::uniform8(nd), prop::array::uniform8(prop::bool::weighted(0.8))).prop_map(|(nodes, present)| Table { nodes, present }).boxed()
}

fn put_table(s: &mut State, seed: u64, t: &Table, nonzero: bool) {
    s.randomise_memory(seed ^ 0x910, NODES, 0x800);
    s.randomise_memory(seed ^ 0x911, KIDS, 0x800);
    s.randomise_memory(seed ^ 0x912, MATS, 0x800);
    for (k, nd) in t.nodes.iter().enumerate() {
        let k = k as u32;
        let n = node(k);
        let ty = [0x3064, 0x1234, 0x5064][nd.ty as usize];
        wr(s, n, ty);
        wr(s, n + 0x14, nd.kids.len() as u32);
        let kids = n + 0x80;
        wr(s, n + 0x18, kids);
        for (j, &(pick, zero)) in nd.kids.iter().enumerate() {
            let j = j as u32;
            let c = if ty == 0x5064 {
                // A later node, or a leaf without children.
                if k < 7 { node(k + 1 + u32::from(pick) % (7 - k)) } else { node(7) }
            } else {
                let c = KIDS + 0x100 * k + 0x10 * j;
                let mat = MATS + 0x100 * k + 0x20 * j;
                wr(s, c, if zero { 0 } else { mat });
                if pick % 3 == 0 {
                    wr(s, mat + 0xC, 0);
                }
                c
            };
            wr(s, kids + 4 * j, c);
        }
        if ty == 0x5064 && k == 7 {
            wr(s, n + 0x14, 0);
        }
        let present = t.present[k as usize] || nonzero;
        wr(s, TABLE + 4 * k, if present { n } else { 0 });
    }
}

// ---- func_8007B828: an element ended by its kind ----

const KINDS: [u32; 8] = [0x64, 0x66, 0xC9, 0xCA, 0xD4, 0x13A, 0x1F5, 0x6C];
const RECORD: u32 = 0x8030_9800;

fn kind() -> BoxedStrategy<u32> {
    prop_oneof![
        4 => (0usize..8).prop_map(|k| KINDS[k]),
        1 => (0usize..8, prop_oneof![Just(1u32), Just(u32::MAX), Just(0x100), Just(0x8000_0000)]).prop_map(|(k, d)| KINDS[k].wrapping_add(d)),
        1 => any::<u32>(),
    ]
    .boxed()
}

fn list_of(k: u32) -> Option<u64> {
    match k {
        0x64 | 0x66 | 0xC9 | 0xD4 | 0x13A => Some(0),
        0xCA => Some(1),
        0x1F5 => Some(5),
        _ => None,
    }
}

fn b828_model(s: &State) -> State {
    let mut w = s.clone();
    let fr = SP_AT - 0x30;
    saves(&mut w, s, 0x30, &[(0x24, RA), (0x20, S0)]);
    let e = s.ctx.gpr[A0] as u32;
    let k = word(&w, e + 8);
    let r = word(&w, e + 0x4C);
    let h = rh(&w, r + 0x26);
    wh(&mut w, r + 0x26, if k == 0x13A || k == 0x1F5 { h & 0xFFFE } else { h | 1 });
    w.ctx.gpr[S0] = sext(e);
    if let Some(i) = list_of(k) {
        wr(&mut w, fr + 0x2C, i as u32);
        call_c(&mut w, 0x30, &[(A0, i)], imports::func_8007B744);
        let n = word(&w, TABLE + 4 * i as u32);
        if n != 0 {
            node_op(&mut w, 0x30, n, false);
        }
        let c = word(&w, e + 0xC);
        wr(&mut w, e + 0xC, c & !1);
        call_c(&mut w, 0x30, &[(A0, sext(e))], imports::func_8003FD7C);
    }
    if word(&w, e + 8) == 0x6C {
        call_c(&mut w, 0x30, &[(A0, 2)], imports::func_8007B744);
        let n = word(&w, TABLE + 8);
        if n != 0 {
            node_op(&mut w, 0x30, n, false);
        }
        let n = word(&w, e + 0x48);
        if n != 0 {
            node_op(&mut w, 0x30, n, true);
        }
        let c = word(&w, e + 0xC);
        wr(&mut w, e + 0xC, c & !1);
        call_c(&mut w, 0x30, &[(A0, sext(e))], imports::func_8003FD7C);
    }
    w
}

/// The common state: pools, lists, table nodes, element `e` of kind `k`
/// with its record `r` (`+0x26` the halfword).
fn b828_state(seed: u64, p: &Pools, l: &Lists, t: &Table, k: u32, shown: bool) -> (State, u32) {
    let mut s = state(seed);
    registry(&mut s, seed, p.callbacks, p.flagged);
    put_lists(&mut s, seed, l);
    put_table(&mut s, seed, t, false);
    s.randomise_memory(seed ^ 0x800, RECORD, 0x40);
    let e = elem(0, p.idx);
    wr(&mut s, e + 8, k);
    wr(&mut s, e + 0x4C, RECORD);
    wr(&mut s, e + 0x48, if shown { node(3) } else { 0 });
    s.ctx.gpr[A0] = sext(e);
    (s, e)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// Every kind of the switch and 0x6C, near misses (the word compared
    /// whole), random words; lists of any objects, table nodes present or
    /// not, the element flagged or not, pools with or without callbacks.
    #[test]
    fn func_8007B828(seed: u64, p in pools(), l in lists(), t in table(), k in kind(), shown: bool) {
        let (s, _) = b828_state(seed, &p, &l, &t, k, shown);
        let want = b828_model(&s);
        let after = run("func_8007B828", misc::func_8007B828, &s)?;
        same_memory(&after, &want)?;
    }

    /// The record's halfword `+0x26` on the kind's low half (`[e + 0x4C] =
    /// e - 0x1C`): bit 0 set turns 0x6C into 0x6D before the kind is read
    /// again (and 0x6D stays), so the second part runs only from the
    /// re-read; kinds 0x13A and 0x1F5 lose bit 0 before the free.
    #[test]
    fn func_8007B828_aliased(seed: u64, p in pools(), l in lists(), t in table(), k in prop_oneof![Just(0x6Cu32), Just(0x6D), Just(0x13A), Just(0x1F5), Just(0xC9)], shown: bool) {
        let (mut s, e) = b828_state(seed, &p, &l, &t, k, shown);
        wr(&mut s, e + 0x4C, e - 0x1C);
        let want = b828_model(&s);
        let after = run("func_8007B828", misc::func_8007B828, &s)?;
        same_memory(&after, &want)?;
    }
}

// ---- func_8007BBEC: list i started at a box's centre, or a shake ----

/// The ROM's threshold for the shake.
const K_SHAKE: u32 = 0x800A_DB60;
const TREE: u32 = 0x8033_0000;
const BOX: u32 = 0x8033_0800;

#[derive(Clone, Debug)]
enum Tree {
    Null,
    /// A 0x3064 node with its box.
    Box([f32; 6]),
    /// A 0xD065 group with a 3x4 and one 0x3064 child.
    Group([f32; 12], [f32; 6]),
    /// A type that has no box.
    Other,
}

fn tree() -> BoxedStrategy<Tree> {
    prop_oneof![
        1 => Just(Tree::Null),
        3 => prop::array::uniform6(ordinary()).prop_map(Tree::Box),
        2 => (prop::array::uniform12(unit()), prop::array::uniform6(ordinary())).prop_map(|(m, b)| Tree::Group(m, b)),
        1 => Just(Tree::Other),
    ]
    .boxed()
}

/// The tree's top node at `TREE` (0 for Null); `m` its 3x4 at `+0x1C`
/// (also for the box node: func_80017C18 reads it).
fn put_tree(s: &mut State, seed: u64, t: &Tree, m: &[f32; 12]) -> u32 {
    s.randomise_memory(seed ^ 0x7EE, TREE, 0x400);
    s.randomise_memory(seed ^ 0x7EF, BOX, 0x40);
    let leaf = TREE + 0x200;
    let put_box = |s: &mut State, n: u32, b: &[f32; 6]| {
        wr(s, n, 0x3064);
        wr(s, n + 0x14, 1);
        wr(s, n + 0x18, n + 0x80);
        wr(s, n + 0x80, BOX);
        for (k, &x) in b.iter().enumerate() {
            wf(s, BOX + 8 + 4 * k as u32, x);
        }
    };
    for (k, &x) in m.iter().enumerate() {
        wf(s, TREE + 0x1C + 4 * k as u32, x);
    }
    match t {
        Tree::Null => 0,
        Tree::Box(b) => {
            put_box(s, TREE, b);
            TREE
        }
        Tree::Group(g, b) => {
            wr(s, TREE, 0xD065);
            for (k, &x) in g.iter().enumerate() {
                wf(s, TREE + 0x1C + 4 * k as u32, x);
            }
            wr(s, TREE + 0x14, 1);
            wr(s, TREE + 0x18, TREE + 0x80);
            wr(s, TREE + 0x80, leaf);
            put_box(s, leaf, b);
            TREE
        }
        Tree::Other => {
            wr(s, TREE, 0x1234);
            TREE
        }
    }
}

#[derive(Clone, Debug)]
struct Bbec {
    set: bool,
    x: f32,
    /// The threshold: the ROM's, or written (random or `x` itself).
    k: Option<f32>,
    tree: Tree,
    /// The frame's box words (used when no box is found).
    frame: [f32; 6],
    i: u32,
    /// `i`'s register high half (only the low word is shifted).
    high: bool,
}

fn bbec() -> BoxedStrategy<Bbec> {
    let x = prop_oneof![
        Just(1.5f32),
        Just(f32::from_bits(0x3FC0_0001)),
        Just(f32::from_bits(0x3FBF_FFFF)),
        Just(0.0f32),
        Just(-0.0f32),
        -10.0f32..10.0,
        float(),
        Just(f32::INFINITY),
        Just(f32::NEG_INFINITY),
        Just(f32::NAN),
    ];
    let k = prop_oneof![4 => Just(None), 2 => float().prop_map(Some), 1 => Just(Some(f32::INFINITY)), 1 => Just(Some(f32::NEG_INFINITY))];
    let frame = prop::array::uniform6(prop_oneof![8 => ordinary(), 1 => Just(f32::INFINITY), 1 => Just(f32::NEG_INFINITY)]);
    (any::<bool>(), x, k, tree(), frame, index(), prop::bool::weighted(0.2))
        .prop_map(|(set, x, k, tree, frame, i, high)| Bbec { set, x, k, tree, frame, i, high })
        .boxed()
}

/// List indices 0..8, and the multiples of 2^30 (all list 0: the index is
/// shifted by 2 in 32 bits).
fn index() -> BoxedStrategy<u32> {
    prop_oneof![6 => 0u32..8, 1 => (1u32..4).prop_map(|k| k << 30)].boxed()
}

fn bbec_state(seed: u64, p: &Pools, l: &Lists, t: &Table, b: &Bbec) -> (State, u32) {
    let mut s = state(seed);
    registry(&mut s, seed, p.callbacks, p.flagged);
    put_lists(&mut s, seed, l);
    put_table(&mut s, seed, t, !b.set);
    s.randomise_memory(seed ^ 0x800, RECORD, 0x40);
    let n = put_tree(&mut s, seed, &b.tree, &[1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0]);
    wr(&mut s, RECORD + 0x20, n);
    let e = elem(0, p.idx);
    let c = word(&s, e + 0xC);
    wr(&mut s, e + 0xC, if b.set { c | 4 } else { c & !4 });
    wf(&mut s, e + 0x10, b.x);
    wr(&mut s, e + 0x4C, RECORD);
    match b.k {
        Some(k) => wf(&mut s, K_SHAKE, k),
        None => assert_eq!(word(&s, K_SHAKE), rom_word(K_SHAKE)),
    }
    let fr = SP_AT - 0xB0;
    for (k, &x) in b.frame.iter().enumerate() {
        wf(&mut s, fr + 0x44 + 4 * k as u32, x);
    }
    let a1 = if b.high { u64::from(b.i) | 0x1234_5678_0000_0000 } else { sext(b.i) };
    (s.ctx.gpr[A0], s.ctx.gpr[A1]) = (sext(e), a1);
    (s, e)
}

fn bbec_model(s: &State) -> Option<State> {
    let mut w = s.clone();
    let fr = SP_AT - 0xB0;
    saves(&mut w, s, 0xB0, &[(0x24, RA), (0x20, S1), (0x1C, S0)]);
    let (e, i) = (s.ctx.gpr[A0] as u32, s.ctx.gpr[A1]);
    let slot = TABLE.wrapping_add((i as u32).wrapping_mul(4));
    (w.ctx.gpr[S0], w.ctx.gpr[S1]) = (sext(e), i);
    let c = word(&w, e + 0xC);
    let x = rf(&w, e + 0x10);
    if c & 4 != 0 {
        if rf(&w, K_SHAKE) < x {
            wr(&mut w, fr + 0xA0, SHAK);
            wr(&mut w, fr + 0xA4, 0);
            wr(&mut w, fr + 0xA8, 0);
            call_c(&mut w, 0xB0, &[(A0, sext(CMAN)), (A1, sext(fr + 0xA0))], imports::func_8003FA24);
            call_c(&mut w, 0xB0, &[(A0, i)], imports::func_8007B744);
            let n = word(&w, slot);
            if n != 0 {
                node_op(&mut w, 0xB0, n, false);
            }
            let c = word(&w, e + 0xC);
            wr(&mut w, e + 0xC, c & !1);
            call_c(&mut w, 0xB0, &[(A0, sext(e))], imports::func_8003FD7C);
        }
        return Some(w);
    }
    if !(1.5 < x) {
        return Some(w);
    }
    wr(&mut w, e + 0xC, c | 4);
    let n = word(&w, word(&w, e + 0x4C) + 0x20);
    call_c(&mut w, 0xB0, &[(A0, sext(n)), (A1, sext(fr + 0x44)), (A2, 0)], imports::func_80083D80);
    let b: Vec<f32> = (0..6).map(|k| rf(&w, fr + 0x44 + 4 * k)).collect();
    let sum = [add(b[3], b[0])?, add(b[4], b[1])?, add(b[5], b[2])?];
    let centre = [mul(sum[0], 0.5)?, mul(sum[1], 0.5)?, mul(sum[2], 0.5)?];
    for k in 0..3 {
        wf(&mut w, fr + 0x38 + 4 * k, centre[k as usize]);
    }
    let mut n = word(&w, word(&w, e + 0x4C) + 0x20);
    if n != 0 {
        node_op(&mut w, 0xB0, n, false);
        n = word(&w, word(&w, e + 0x4C) + 0x20);
    }
    wr(&mut w, fr + 0x10, 3);
    call_c(&mut w, 0xB0, &[(A0, sext(n)), (A1, 0), (A2, (-3i64) as u64), (A3, 0x10)], imports::func_800181BC);
    wr(&mut w, fr + 0x30, slot);
    let [cx, cy, cz] = centre.map(|v| sext(v.to_bits()));
    let n = word(&w, slot);
    call_c(&mut w, 0xB0, &[(A0, sext(n)), (A1, cx), (A2, cy), (A3, cz)], imports::func_80017B7C);
    let n = word(&w, slot);
    if n != 0 {
        node_op(&mut w, 0xB0, n, true);
    }
    call_c(&mut w, 0xB0, &[(A0, i)], imports::func_8007B6CC);
    wr(&mut w, e + 0x50, 0);
    let n = word(&w, slot);
    let v = call_c(&mut w, 0xB0, &[(A0, sext(n))], imports::func_8007B430);
    wr(&mut w, e + 0x54, v as u32);
    wr(&mut w, e + 0x10, 0);
    Some(w)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// Bit 2 set or clear; floats around 1.5 and the threshold (the ROM's
    /// or written), boxes found (directly, under a transform) or not (the
    /// frame's words), every list and its node.
    #[test]
    fn func_8007BBEC(seed: u64, p in pools(), l in lists(), t in table(), b in bbec()) {
        let (s, _) = bbec_state(seed, &p, &l, &t, &b);
        let want = bbec_model(&s);
        prop_assume!(want.is_some());
        let after = run("func_8007BBEC", misc::func_8007BBEC, &s)?;
        same_memory(&after, &want.unwrap())?;
    }

    /// The threshold written equal to the float or one ulp beside it.
    #[test]
    fn func_8007BBEC_tie(seed: u64, p in pools(), l in lists(), t in table(), mut b in bbec(), step in -1i32..=1) {
        b.set = true;
        b.k = Some(f32::from_bits((b.x.to_bits() as i32).wrapping_add(step) as u32));
        prop_assume!(!b.k.unwrap().is_nan());
        let (s, _) = bbec_state(seed, &p, &l, &t, &b);
        let want = bbec_model(&s);
        prop_assume!(want.is_some());
        let after = run("func_8007BBEC", misc::func_8007BBEC, &s)?;
        same_memory(&after, &want.unwrap())?;
    }

    /// The node `N` placed so that its translation word `j` is its own
    /// table slot, and the centre's coordinate `j` is +0: the slot reads 0
    /// after the move, so neither the show nor the material search gets a
    /// node (the frame's box, no tree).
    #[test]
    fn func_8007BBEC_aliased(seed: u64, p in pools(), l in lists(), t in table(), mut b in bbec(), j in 0u32..3, v in ordinary()) {
        b.set = false;
        b.x = 2.0;
        b.tree = Tree::Other;
        b.frame[j as usize] = v;
        b.frame[j as usize + 3] = -v;
        let (mut s, _) = bbec_state(seed, &p, &l, &t, &b);
        let slot = TABLE.wrapping_add(b.i.wrapping_mul(4));
        wr(&mut s, slot, slot - 0x40 - 4 * j);
        let want = bbec_model(&s);
        prop_assume!(want.is_some());
        let after = run("func_8007BBEC", misc::func_8007BBEC, &s)?;
        prop_assert_eq!(word(&after, slot), 0);
        same_memory(&after, &want.unwrap())?;
    }
}

// ---- func_8007CC48: list i restarted at a node's transform, or a free ----

#[derive(Clone, Debug)]
struct Cc48 {
    m: [f32; 12],
    i: u32,
    /// `i`'s register high half (only the low word is shifted).
    high: bool,
}

fn cc48() -> BoxedStrategy<Cc48> {
    (prop::array::uniform12(any::<u32>().prop_map(f32::from_bits)), index(), prop::bool::weighted(0.2))
        .prop_map(|(m, i, high)| Cc48 { m, i, high })
        .boxed()
}

fn cc48_state(seed: u64, p: &Pools, l: &Lists, t: &Table, c: &Cc48) -> (State, u32) {
    let mut s = state(seed);
    registry(&mut s, seed, p.callbacks, p.flagged);
    put_lists(&mut s, seed, l);
    put_table(&mut s, seed, t, true);
    s.randomise_memory(seed ^ 0x800, RECORD, 0x40);
    let n = put_tree(&mut s, seed, &Tree::Other, &c.m);
    wr(&mut s, RECORD + 0x20, n);
    let e = elem(0, p.idx);
    wr(&mut s, e + 0x4C, RECORD);
    let a1 = if c.high { u64::from(c.i) | 0x1234_5678_0000_0000 } else { sext(c.i) };
    (s.ctx.gpr[A0], s.ctx.gpr[A1]) = (sext(e), a1);
    (s, e)
}

fn cc48_model(s: &State) -> State {
    let mut w = s.clone();
    let fr = SP_AT - 0x70;
    saves(&mut w, s, 0x70, &[(0x20, S0), (0x24, RA), (0x74, A1)]);
    let e = s.ctx.gpr[A0] as u32;
    w.ctx.gpr[S0] = sext(e);
    let v = call_c(&mut w, 0x70, &[(A0, s.ctx.gpr[A1])], imports::func_8007B7BC);
    if v == 0 {
        call_c(&mut w, 0x70, &[(A0, sext(e))], imports::func_8003FD7C);
        return w;
    }
    let c = word(&w, e + 0xC);
    wr(&mut w, e + 0xC, c | 1);
    let r = word(&w, e + 0x4C);
    let h = rh(&w, r + 0x26);
    wh(&mut w, r + 0x26, h | 1);
    let n = word(&w, word(&w, e + 0x4C) + 0x20);
    call_c(&mut w, 0x70, &[(A0, sext(n)), (A1, sext(fr + 0x30))], imports::func_80017C18);
    let i = word(&w, fr + 0x74);
    let slot = TABLE.wrapping_add(i.wrapping_mul(4));
    wr(&mut w, fr + 0x2C, slot);
    let n = word(&w, slot);
    call_c(&mut w, 0x70, &[(A0, sext(n)), (A1, sext(fr + 0x30))], imports::func_80017BA8);
    let n = word(&w, slot);
    if n != 0 {
        node_op(&mut w, 0x70, n, true);
    }
    let i = word(&w, fr + 0x74);
    call_c(&mut w, 0x70, &[(A0, sext(i))], imports::func_8007B6CC);
    wr(&mut w, e + 0x50, 0);
    if slot == TABLE {
        let n = word(&w, slot);
        let v = call_c(&mut w, 0x70, &[(A0, sext(n))], imports::func_8007B430);
        wr(&mut w, e + 0x54, v as u32);
    } else {
        wr(&mut w, e + 0x54, 0);
    }
    wr(&mut w, e + 0x10, 0);
    w
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// Lists running or not (so both paths), every list and its node, the
    /// indices that alias list 0, `i` with a high half.
    #[test]
    fn func_8007CC48(seed: u64, p in pools(), l in lists(), t in table(), c in cc48()) {
        let (s, _) = cc48_state(seed, &p, &l, &t, &c);
        let want = cc48_model(&s);
        let after = run("func_8007CC48", misc::func_8007CC48, &s)?;
        same_memory(&after, &want)?;
    }

    /// The node `N` placed so that transform word `j` is its own table
    /// slot, the copied word +0: the slot reads 0 after the copy (no show,
    /// and for list 0 no node for the material search). The list stopped,
    /// so this path runs. `j` is not 4 or 8..12, where the flags halfword
    /// or the copy would reach list `i`'s pointer.
    #[test]
    fn func_8007CC48_aliased(seed: u64, p in pools(), mut l in lists(), t in table(), mut c in cc48(), j in prop_oneof![0u32..4, 5u32..8]) {
        c.high = false;
        c.m[j as usize] = 0.0;
        let i = (c.i.wrapping_mul(4) / 4) as usize;
        l.lists[i] = vec![0];
        l.flags[0] &= !0x1000_0000;
        let (mut s, _) = cc48_state(seed, &p, &l, &t, &c);
        let slot = TABLE.wrapping_add(c.i.wrapping_mul(4));
        wr(&mut s, slot, slot - 0x1C - 4 * j);
        let want = cc48_model(&s);
        let after = run("func_8007CC48", misc::func_8007CC48, &s)?;
        prop_assert_eq!(word(&after, slot), 0);
        same_memory(&after, &want)?;
    }
}

// ---- func_80077C94: a pod's puff (a Toss element) ----

/// The pod, its surface pointer `s` (`[s + 4]` the record) and the record.
const POD: u32 = 0x8034_0000;
const SURF: u32 = 0x8034_0400;
const SREC: u32 = 0x8034_0500;
/// The matrix argument.
const MAT: u32 = 0x8034_0600;
/// The planet word and the four constants.
const PLANET: u32 = 0x800A_59FC;
const K1: u32 = 0x800A_DA90;
const K2: u32 = 0x800A_DA94;
const K3: u32 = 0x800A_DA98;
const K4: u32 = 0x800A_DA9C;
/// The Toss elements' node trees.
const TNODES: u32 = 0x8035_0000;
/// The sound slots func_80008760 searches, its two volume bytes and flag
/// word (bit 0 of `[0x80113688]`: stereo), and the frame counter.
const SOUND_SLOTS: u32 = 0x800D_2038;
const SOUND_BYTES: u32 = 0x8011_3684;
const FRAMES: u32 = 0x8012_0BE8;

/// The C cast (`trunc.w.s`, cvttss2si).
fn trunc(x: f32) -> u32 {
    if x.is_nan() || x >= 2_147_483_648.0 || x < -2_147_483_648.0 {
        0x8000_0000
    } else {
        x.trunc() as i32 as u32
    }
}

/// The surface flags as the function keeps them.
#[derive(Clone, Copy, Debug, Default)]
struct Fl {
    a2: bool,
    a3: bool,
    t0: bool,
    f48: bool,
    f38: bool,
    f44: bool,
    f5c: bool,
    f60: bool,
}

/// `(r, g, b, A)` by planet and flags (the constants in the code).
fn colour(planet: u32, f: Fl) -> [f32; 4] {
    match planet {
        0 => {
            if f.a2 {
                [200.0, 170.0, 120.0, 255.0]
            } else if f.a3 {
                [150.0, 120.0, 100.0, 255.0]
            } else if f.f48 {
                [200.0, 170.0, 120.0, 255.0]
            } else {
                [182.0, 164.0, 136.0, 200.0]
            }
        }
        1 => {
            let a = if f.f38 {
                255.0
            } else if f.a2 {
                150.0
            } else if f.f44 || f.f5c {
                0.0
            } else {
                50.0
            };
            [220.0, 250.0, 255.0, a]
        }
        2 => {
            if f.t0 {
                [120.0, 100.0, 120.0, 255.0]
            } else if f.a2 {
                [75.0, 75.0, 120.0, 64.0]
            } else {
                [120.0, 100.0, 120.0, 16.0]
            }
        }
        4 => {
            if f.a2 {
                [190.0, 150.0, 110.0, 255.0]
            } else if f.a3 {
                [175.0, 135.0, 85.0, 255.0]
            } else if f.f48 {
                [75.0, 70.0, 50.0, 255.0]
            } else if f.t0 {
                [220.0, 220.0, 200.0, 255.0]
            } else if f.f60 {
                [255.0, 100.0, 30.0, 255.0]
            } else {
                [110.0, 90.0, 80.0, 50.0]
            }
        }
        5 => [210.0, 130.0, 60.0, if f.a2 { 200.0 } else if f.a3 { 255.0 } else { 16.0 }],
        6 => {
            if f.a2 {
                [186.0, 179.0, 170.0, 150.0]
            } else if f.a3 {
                [137.0, 122.0, 104.0, 255.0]
            } else {
                [203.0, 203.0, 204.0, 75.0]
            }
        }
        7 => {
            if f.t0 {
                [0.0, 255.0, 0.0, 255.0]
            } else if f.a3 {
                [150.0, 150.0, 230.0, 255.0]
            } else {
                [150.0, 150.0, 230.0, 128.0]
            }
        }
        _ => [0.0; 4],
    }
}

#[derive(Clone, Debug)]
struct Puff {
    null: bool,
    /// `[o + 0x60]`.
    pod_flags: u32,
    /// `[o + 0x1E8]`.
    lean: f32,
    speed: f32,
    /// `[o + 0x140]` nonzero, `[s + 4]` nonzero, the halfword `[t]`, `[t +
    /// 0x2C]`.
    surf: bool,
    rec: bool,
    half: u16,
    bits: u32,
    planet: u32,
    m: [f32; 16],
    args: [f32; 4],
    flag: u32,
    /// The uninitialised frame word `+0x30`.
    junk: u32,
    /// Written K1..K4, or the ROM's.
    ks: [Option<f32>; 4],
    stereo: bool,
    /// The Toss pool: element nodes (tree or not, child count) present.
    tree: bool,
    count: u32,
    present: bool,
}

/// The flag bits the function tests, in random subsets.
const BITS: [u32; 9] = [0x2000, 0x4000, 0x8000, 0x100, 0x200, 0x400, 0x1000, 0x80, 0x40];

fn bits() -> BoxedStrategy<u32> {
    prop_oneof![
        3 => prop::collection::vec(any::<bool>(), 9).prop_map(|v| v.iter().zip(BITS).filter(|(b, _)| **b).fold(0u32, |a, (_, x)| a | x)),
        2 => (0usize..9).prop_map(|k| BITS[k]),
        1 => Just(0u32),
        1 => any::<u32>(),
    ]
    .prop_map(|b| b & !0x4000)
    .boxed()
}

fn puff() -> BoxedStrategy<Puff> {
    let lean = prop_oneof![4 => -1.0f32..0.5, 1 => Just(0.5f32), 1 => Just(f32::from_bits(0x3F00_0001)), 1 => Just(f32::from_bits(0x3EFF_FFFF)), 1 => float()];
    let speed = prop_oneof![
        4 => 200.0f32..600.0,
        1 => Just(200.0f32),
        1 => Just(400.0f32),
        1 => Just(f32::from_bits(0x43C8_0001)),
        1 => Just(f32::from_bits(0x4348_0001)),
        1 => 0.0f32..200.0,
        1 => Just(f32::INFINITY),
        1 => float(),
    ];
    let pod_flags = prop_oneof![4 => Just(0u32), 1 => (0u32..5).prop_map(|k| [0x0200_0000, 0x4000, 0x2000, 0x1000, 0x800][k as usize]), 1 => any::<u32>().prop_map(|x| x & !0x0200_7800), 1 => any::<u32>()];
    let planet = prop_oneof![8 => 0u32..8, 1 => 8u32..12, 1 => any::<u32>()];
    let k = prop_oneof![3 => Just(None), 1 => (-1.0f32..1.0).prop_map(Some), 1 => float().prop_map(Some)];
    let k3 = prop_oneof![3 => Just(None), 1 => Just(Some(1.0f32)), 1 => Just(Some(f32::from_bits(0x3F7F_FFFF))), 1 => (0.0f32..2.0).prop_map(Some)];
    let first = (prop::bool::weighted(0.03), pod_flags, lean, speed, prop::bool::weighted(0.8), prop::bool::weighted(0.8), any::<u16>(), bits(), planet);
    let second = (
        prop::array::uniform16(ordinary()),
        prop::array::uniform4(ordinary()),
        prop_oneof![Just(0u32), Just(1u32), any::<u32>()],
        any::<u32>(),
        (k.clone(), k.clone(), k3, k),
        prop::bool::weighted(0.8),
        (any::<bool>(), 0u32..4, prop::bool::weighted(0.8)),
    );
    (first, second)
        .prop_map(|((null, pod_flags, lean, speed, surf, rec, half, bits, planet), (m, args, flag, junk, ks, stereo, (tree, count, present)))| Puff {
            null,
            pod_flags,
            lean,
            speed,
            surf,
            rec,
            half,
            bits,
            planet,
            m,
            args,
            flag,
            junk,
            ks: [ks.0, ks.1, ks.2, ks.3],
            stereo,
            tree,
            count,
            present,
        })
        .boxed()
}

fn puff_state(seed: u64, p: &Pools, c: &Puff) -> State {
    let mut s = state(seed);
    registry(&mut s, seed, p.callbacks, p.flagged);
    // The Toss elements' node trees (func_8000E8C4 reads them).
    s.randomise_memory(seed ^ 5, TNODES, 0x2400);
    wr(&mut s, TNODES, if c.tree { 0x3064 } else { 0x1234 });
    wr(&mut s, TNODES + 0x14, c.count);
    wr(&mut s, TNODES + 0x18, TNODES + 0x1000);
    for k in 0..c.count {
        wr(&mut s, TNODES + 0x1000 + 4 * k, TNODES + 0x2000 + 0x10 * k);
    }
    for i in 0..4 {
        wr(&mut s, elem(0, i) + 0x78, if c.present { TNODES } else { 0 });
    }
    s.randomise_memory(seed ^ 0xC94, POD, 0x800);
    s.randomise_memory(seed ^ 0xC95, SOUND_SLOTS, 0x100);
    s.randomise_memory(seed ^ 0xC96, SOUND_BYTES, 0x10);
    s.randomise_memory(seed ^ 0xC97, FRAMES, 4);
    let st = word(&s, 0x8011_3688);
    wr(&mut s, 0x8011_3688, if c.stereo { st | 1 } else { st & !1 });
    wr(&mut s, POD + 0x60, c.pod_flags);
    wf(&mut s, POD + 0x1E8, c.lean);
    wf(&mut s, POD + 0x1A0, c.speed);
    wr(&mut s, POD + 0x140, if c.surf { SURF } else { 0 });
    wr(&mut s, SURF + 4, if c.rec { SREC } else { 0 });
    wh(&mut s, SREC, c.half);
    wr(&mut s, SREC + 0x2C, c.bits);
    wr(&mut s, PLANET, c.planet);
    for (k, &x) in c.m.iter().enumerate() {
        wf(&mut s, MAT + 4 * k as u32, x);
    }
    for (k, v) in c.ks.iter().enumerate() {
        let a = K1 + 4 * k as u32;
        match v {
            Some(x) => wf(&mut s, a, *x),
            None => assert_eq!(word(&s, a), rom_word(a)),
        }
    }
    wf(&mut s, SP_AT + 0x10, c.args[2]);
    wf(&mut s, SP_AT + 0x14, c.args[3]);
    wr(&mut s, SP_AT + 0x18, c.flag);
    wr(&mut s, SP_AT - 0xD8 + 0x30, c.junk);
    let g = &mut s.ctx.gpr;
    (g[A0], g[A1], g[A2], g[A3]) = (if c.null { 0 } else { sext(POD) }, sext(MAT), sext(c.args[0].to_bits()), sext(c.args[1].to_bits()));
    s
}

fn puff_model(s: &State) -> Option<State> {
    let mut w = s.clone();
    let fr = SP_AT - 0xD8;
    saves(&mut w, s, 0xD8, &[(0x24, RA), (0xD8, A0), (0xE0, A2), (0xE4, A3)]);
    for off in [0x60, 0x5C, 0x48, 0x44, 0x40, 0x38] {
        wr(&mut w, fr + off, 0);
    }
    let o = s.ctx.gpr[A0] as u32;
    let mm = s.ctx.gpr[A1] as u32;
    if o == 0 || word(&w, o + 0x60) & 0x0200_7800 != 0 || 0.5 < rf(&w, o + 0x1E8) {
        return Some(w);
    }
    let mut f = Fl::default();
    let sp = word(&w, o + 0x140);
    if sp != 0 {
        wr(&mut w, fr + 0xDC, mm);
        for off in [0x3C, 0x54, 0x58] {
            wr(&mut w, fr + off, 0);
        }
        let t = call_c(&mut w, 0xD8, &[(A0, sext(sp))], imports::func_800183A8) as u32;
        if t != 0 {
            if rh(&w, t) & 0x20 != 0 {
                return Some(w);
            }
            let v = word(&w, t + 0x2C);
            let set = |w: &mut State, off: u32, bit: u32| -> bool {
                if v & bit != 0 {
                    wr(w, fr + off, 1);
                }
                v & bit != 0
            };
            f.f60 = set(&mut w, 0x60, 0x2000);
            if v & 0x4000 != 0 {
                return Some(w);
            }
            f.f5c = set(&mut w, 0x5C, 0x8000);
            f.t0 = v & 0x100 != 0;
            f.a3 = v & 0x200 != 0;
            f.f48 = set(&mut w, 0x48, 0x400);
            f.f44 = set(&mut w, 0x44, 0x1000);
            f.f38 = set(&mut w, 0x38, 0x80);
            f.a2 = v & 0x40 != 0;
        }
    }
    if word(&w, fr + 0xF0) != 0 {
        let j = word(&w, fr + 0x30);
        wr(&mut w, fr + 0x30, j | 1);
    }
    wr(&mut w, fr + 0xDC, mm);
    wr(&mut w, fr + 0x3C, f.a2 as u32);
    wr(&mut w, fr + 0x54, f.a3 as u32);
    wr(&mut w, fr + 0x58, f.t0 as u32);
    call_c(&mut w, 0xD8, &[(A0, sext(fr + 0x98))], imports::func_80017874);
    for (to, from) in [(0xC8, 0x30), (0xA8, 0x20), (0x98, 0x10), (0xB8, 0)] {
        for k in 0..3 {
            let x = word(&w, mm + from + 4 * k);
            wr(&mut w, fr + to + 4 * k, x);
        }
    }
    for row in [0x98, 0xA8, 0xB8] {
        call_c(&mut w, 0xD8, &[(A0, sext(fr + row))], imports::func_800154D0);
    }
    let q = div(sub(rf(&w, o + 0x1A0), 200.0)?, 200.0)?;
    wf(&mut w, fr + 0x90, q);
    if q <= 0.0 {
        return Some(w);
    }
    let q = if 1.0 < q { 1.0 } else { q };
    wf(&mut w, fr + 0x90, q);
    let planet = word(&w, PLANET);
    let [r, g, b, a] = colour(planet, f);
    if !(rf(&w, K1) < rf(&w, fr + 0xB0)) {
        return Some(w);
    }
    if f.t0 {
        wr(&mut w, fr + 0x40, 1);
        wr(&mut w, fr + 0xEC, 0);
    }
    let d = ok(rf(&w, fr + 0xEC))?;
    wf(&mut w, fr + 0x80, a);
    wf(&mut w, fr + 0x88, g);
    wf(&mut w, fr + 0x84, b);
    wf(&mut w, fr + 0x8C, r);
    for k in 0..3 {
        add(mul(rf(&w, fr + 0x98 + 4 * k), -d)?, rf(&w, fr + 0xC8 + 4 * k))?;
    }
    let (row3, row0) = (sext(fr + 0xC8), sext(fr + 0x98));
    call_c(&mut w, 0xD8, &[(A0, row3), (A1, row3), (A2, sext((-d).to_bits())), (A3, row0)], imports::func_800155EC);
    for (row, arg) in [(0x98, 0xE0), (0xA8, 0xE4), (0xB8, 0xE8)] {
        let x = rf(&w, fr + arg);
        for k in 0..3 {
            let v = mul(rf(&w, fr + row + 4 * k), x)?;
            wf(&mut w, fr + row + 4 * k, v);
        }
    }
    let p = mul(a, q)?;
    let alpha = if !(1.0 <= p) {
        1.0
    } else if !(p <= 254.0) {
        254.0
    } else {
        p
    };
    if f.f48 {
        wr(&mut w, fr + 0x40, 1);
    }
    wr(&mut w, fr + 0x10, trunc(alpha));
    let k2 = word(&w, K2);
    wr(&mut w, fr + 0x14, k2);
    let junk = word(&w, fr + 0x30);
    wr(&mut w, fr + 0x18, junk);
    let [r, g, b] = [r, g, b].map(|x| sext(trunc(x)));
    let v0 = call_c(&mut w, 0xD8, &[(A0, sext(fr + 0x98)), (A1, r), (A2, g), (A3, b)], imports::func_8007B34C);
    if v0 != 0 && word(&w, fr + 0x40) != 0 && rf(&w, K3) < 1.0 {
        wr(&mut w, fr + 0x10, 1);
        let pitch = mul(mul(rf(&w, fr + 0x90), rf(&w, K4))?, 0.25)?;
        call_c(&mut w, 0xD8, &[(A0, 69), (A1, 7), (A2, sext(pitch.to_bits())), (A3, sext(0x3F80_0000))], imports::func_80008B14);
    }
    Some(w)
}

fn check_puff(s: &State) -> Result<(), TestCaseError> {
    let want = puff_model(s);
    prop_assume!(want.is_some());
    let after = run("func_80077C94", misc::func_80077C94, s)?;
    same_memory(&after, &want.unwrap())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// Pods with and without the excluding bits, leans and speeds around
    /// their thresholds, every planet (and past the table), surfaces with
    /// any flag subset, the constants the ROM's or written, any flag and
    /// uninitialised frame word, the Toss pool full or not.
    #[test]
    fn func_80077C94(seed: u64, p in pools(), c in puff()) {
        check_puff(&puff_state(seed, &p, &c))?;
    }

    /// `K1` written equal to the normalised `M[1][2]` (row `m + 0x20`'s z)
    /// or one ulp beside it, and the bits that reach the sound.
    #[test]
    fn func_80077C94_k1_tie(seed: u64, p in pools(), mut c in puff(), step in -1i32..=1) {
        c.null = false;
        c.pod_flags = 0;
        c.lean = 0.0;
        let s = puff_state(seed, &p, &c);
        let mut w = s.clone();
        let v = MAT + 0x20;
        wr(&mut w, SP_AT - 0x100, word(&s, v));
        wr(&mut w, SP_AT - 0xFC, word(&s, v + 4));
        wr(&mut w, SP_AT - 0xF8, word(&s, v + 8));
        call_c(&mut w, 0, &[(A0, sext(SP_AT - 0x100))], imports::func_800154D0);
        let z = rf(&w, SP_AT - 0xF8);
        let k1 = f32::from_bits((z.to_bits() as i32).wrapping_add(step) as u32);
        prop_assume!(!k1.is_nan());
        let mut s = s;
        wf(&mut s, K1, k1);
        check_puff(&s)?;
    }
}

/// Speeds that put `A q` exactly on 1.0 or 254.0 (searched over
/// consecutive floats for each base alpha), and the ulps beside them.
#[test]
fn func_80077C94_alpha_ties() {
    let mut rng = difftest::Rng::new(0xC94);
    let mut cases = 0;
    for (planet, bits, a) in [(0u32, 0u32, 200.0f32), (2, 0, 16.0), (2, 0x40, 64.0), (7, 0, 128.0), (5, 0x200, 255.0), (1, 0, 50.0), (6, 0, 75.0)] {
        for target in [1.0f32, 254.0] {
            let want_q = target / a;
            if want_q > 1.0 {
                continue;
            }
            let s0 = 200.0 + want_q * 200.0;
            let mut found = Vec::new();
            for d in -4000i32..4000 {
                let sp = f32::from_bits((s0.to_bits() as i32 + d) as u32);
                let q = (sp - 200.0) / 200.0;
                if q * a == target {
                    found.push(sp);
                }
            }
            for &sp in found.iter().take(2) {
                for step in -1i32..=1 {
                    let speed = f32::from_bits((sp.to_bits() as i32 + step) as u32);
                    cases += 1;
                    let c = Puff {
                        null: false,
                        pod_flags: 0,
                        lean: 0.0,
                        speed,
                        surf: true,
                        rec: true,
                        half: 0,
                        bits,
                        planet,
                        m: [0.0, 0.0, 1.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 5.0, 6.0, 7.0, 0.0],
                        args: [1.0, 2.0, 0.5, 3.0],
                        flag: rng.next_u32(),
                        junk: rng.next_u32(),
                        ks: [Some(-0.5), None, Some(0.5), None],
                        stereo: true,
                        tree: false,
                        count: 0,
                        present: false,
                    };
                    let p = Pools { flagged: [[false; 4]; 2], callbacks: [MARK, MARK], idx: 0 };
                    let s = puff_state(rng.next_u64(), &p, &c);
                    let want = puff_model(&s).unwrap();
                    let after = compare("func_80077C94", misc::func_80077C94, &s).unwrap_or_else(|d| panic!("{d}"));
                    let a = after.rdram.as_words();
                    let w = want.rdram.as_words();
                    assert!(a == w, "speed {speed}: memory differs");
                }
            }
        }
    }
    assert!(cases >= 12, "only {cases} tie cases");
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// Every planet and flag subset with the gates open (a pod that
    /// passes, a surface record, `K1` below every normalised z, a positive
    /// `q`), so each colour branch is reached often.
    #[test]
    fn func_80077C94_colours(seed: u64, p in pools(), mut c in puff(), planet in 0u32..9, bits in bits(), speed in 201.0f32..600.0) {
        c.null = false;
        c.pod_flags = 0;
        c.lean = 0.0;
        c.speed = speed;
        c.surf = true;
        c.rec = true;
        c.half &= !0x20;
        c.bits = bits;
        c.planet = planet;
        c.ks[0] = Some(-2.0);
        check_puff(&puff_state(seed, &p, &c))?;
    }
}
