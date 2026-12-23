//! The walk of a track's node tree that sets up its triggers and grid
//! masks (func_8007DED8, game::misc). Recompiled C vs Rust with the callees
//! (and its own recursion) as C, osGetCount as the hw double. The model
//! walks the tree itself, replaying the other callees' C on a copy of the
//! state in the same order with the same arguments (and the s registers
//! the port holds), adding the function's own loads and stores; whole
//! RDRAM (and the registers `compare` checks) is compared.

// Tests are named after the functions (func_8007DED8), capitals included.
#![allow(non_snake_case)]

use difftest::rom::baserom;
use difftest::{compare, hw, State};
use game::anim::OBJECTS;
use game::imports;
use game::misc;
use game::recomp::{reg::*, RecompFn};
use proptest::prelude::*;

const SP_AT: u32 = 0x803F_0000;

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

fn wb(s: &mut State, a: u32, v: u8) {
    s.rdram.mem().write_u8(a, v);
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

fn state(seed: u64) -> State {
    let mut s = State::new();
    s.randomise_registers(seed);
    s.ctx.gpr[SP] = sext(SP_AT);
    if seed & 1 != 0 {
        // A non-canonical `ra`: the frame's `sw`/`lw` gives back the
        // sign-extended low word.
        s.ctx.gpr[RA] ^= 0x5A5A_0000_0000_0000;
    }
    load_data(&mut s);
    s.randomise_memory(seed ^ 0x5717, SP_AT - 0x400, 0x420);
    s
}

fn wf(s: &mut State, a: u32, v: f32) {
    wr(s, a, v.to_bits());
}

fn wh(s: &mut State, a: u32, v: u16) {
    s.rdram.mem().write_u16(a, v);
}

// ---- the world: pools, a node tree, animation objects (as in depth2_8007C3C4.rs) ----

const TRIG: u32 = 0x5472_6967;
const TOSS: u32 = 0x546F_7373;
const POOL_LIST: u32 = 0x8030_A000;
const POOL_DESCS: u32 = 0x8030_A100;
const POOL_ELEMS: u32 = 0x8030_B000;
const MARK: u32 = 0x8005_F31C;
const HANDLER: u32 = 0x8007_C3C4;
const SIZE: u32 = 0x100;
const ELEMS: u32 = 6;
const ANIM: u32 = 0x8031_0000;
const KEYS: u32 = 0x8031_2000;
const ROOT_WORD: u32 = 0x8011_AC8C;
const OBJECT_COUNT: u32 = 0x8009_A2A0;
const NODES: u32 = 0x8032_0000;
const LEAF: u32 = NODES + 0x100 * 8;
const TYPES: [u32; 6] = [0x5064, 0xD064, 0xD065, 0x3064, 0x8001, 0x5066];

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

/// Element `i` of pool `k` (0: Trig, 1: Toss).
fn elem(k: u32, i: u32) -> u32 {
    POOL_ELEMS + 0x800 * k + SIZE * i
}

/// The two pools of `ELEMS` elements; element `i` of pool `k` free (bit 8
/// of `+6`) by `free[k][i]`; the elements' `+0x50`/`+0x54` finite (a pivot
/// may read them).
fn registry(s: &mut State, seed: u64, callbacks: [u32; 2], free: [[bool; 6]; 2], counts: [u32; 2]) {
    s.randomise_memory(seed ^ 2, POOL_LIST, 0x200);
    s.randomise_memory(seed ^ 3, POOL_ELEMS, 0x1000);
    let mut m = s.rdram.mem();
    m.write_u32(0x800A_2170, POOL_LIST);
    for (k, id) in [TRIG, TOSS].into_iter().enumerate() {
        let d = POOL_DESCS + 0x40 * k as u32;
        m.write_u32(POOL_LIST + 4 * k as u32, d);
        m.write_u32(d, id);
        m.write_u32(d + 8, counts[k]);
        m.write_u32(d + 0xC, SIZE);
        m.write_u32(d + 0x10, elem(k as u32, 0));
        m.write_u32(d + 0x24, callbacks[k]);
        for i in 0..ELEMS {
            let e = elem(k as u32, i);
            m.write_u32(e, id);
            let h = m.read_u16(e + 6);
            m.write_u16(e + 6, if free[k][i as usize] { h | 0x100 } else { h & !0x100 });
            m.write_f32(e + 0x50, (i as f32) * 1.5 - 2.0);
            m.write_f32(e + 0x54, 0.25 * k as f32 + 3.0);
        }
    }
    m.write_u32(POOL_LIST + 8, 0);
}

#[derive(Clone, Debug)]
struct Node {
    ty: u8,
    flags: u16,
    kids: Vec<(bool, u32)>,
    m: [f32; 12],
    p: [f32; 3],
}

fn node() -> BoxedStrategy<Node> {
    (0u8..6, any::<u16>(), prop::collection::vec((prop::bool::weighted(0.2), 0u32..64), 0..4), prop::array::uniform12(bounded()), prop::array::uniform3(bounded()))
        .prop_map(|(ty, flags, kids, m, p)| Node { ty, flags, kids, m, p })
        .boxed()
}

fn node_at(i: u32) -> u32 {
    NODES + 0x100 * i
}

/// Node `i` at `NODES + 0x100 i` (type word, flags `+0xC`, children `+0x14`
/// / `+0x18`, the 3x4 at `+0x1C`, the pivot at `+0x4C`); children null or
/// later nodes (the last node's a childless leaf). Below the root a 0xD064
/// has bit 4 clear (its pivot would come from near address 0).
fn tree(s: &mut State, nodes: &[Node]) {
    wr(s, LEAF, 0x3064);
    wr(s, LEAF + 0x14, 0);
    let len = nodes.len() as u32;
    for (i, nd) in nodes.iter().enumerate() {
        let i = i as u32;
        let n = node_at(i);
        let ty = TYPES[nd.ty as usize];
        wr(s, n, ty);
        wh(s, n + 0xC, if i > 0 && ty == 0xD064 { nd.flags & !0x10 } else { nd.flags });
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

/// An animation object: kind, id match, bit 31, two to five keys.
#[derive(Clone, Debug)]
struct Anim {
    kind: u32,
    same_id: bool,
    off: bool,
    keys: Vec<f32>,
}

fn anim() -> BoxedStrategy<Anim> {
    (prop_oneof![2 => Just(8u32), 2 => Just(9u32), 1 => 0u32..16], prop::bool::weighted(0.8), prop::bool::weighted(0.1), prop::collection::vec(-3.0f32..3.0, 2..6))
        .prop_map(|(kind, same_id, off, keys)| Anim { kind, same_id, off, keys })
        .boxed()
}

/// The object table: `anims` entries (`None` null) and the count.
fn objects(s: &mut State, seed: u64, anims: &[Option<Anim>], id: u32) {
    s.randomise_memory(seed ^ 0xA1, ANIM, 0x200 * anims.len() as u32 + 0x200);
    wr(s, OBJECT_COUNT, anims.len() as u32);
    for (j, a) in anims.iter().enumerate() {
        let j = j as u32;
        let Some(a) = a else {
            wr(s, OBJECTS + 4 * j, 0);
            continue;
        };
        let o = ANIM + 0x200 * j;
        wr(s, OBJECTS + 4 * j, o);
        let flags = word(s, o + 0x100) & !0x8000_000F;
        wr(s, o + 0x100, flags | a.kind | if a.off { 0x8000_0000 } else { 0 });
        wr(s, o + 0x124, if a.same_id { id } else { id ^ 0x40 });
        wr(s, o + 0x104, a.keys.len() as u32);
        wr(s, o + 0x11C, KEYS + 0x40 * j);
        for (k, &x) in a.keys.iter().enumerate() {
            wf(s, KEYS + 0x40 * j + 4 * k as u32, x);
        }
    }
}

// ---- the triggers (func_8007D3CC's) ----

const OBJ: u32 = 0x8030_9000;
/// The transform node pool: its owners, its nodes, and the list of those
/// handed out (count at `+0x14`, entries at `+0x20`).
const OWNERS: u32 = 0x8011_CA58;
const POOL: u32 = 0x8011_CB20;
const LISTED: u32 = 0x8011_C950;
const CURRENT_MODE: u32 = 0x800A_66D8;
const SEEDED: u32 = 0x800A_6770;
const RANDOM: u32 = 0x8012_0C30;

const KINDS: [u16; 17] = [0x6C, 0x64, 0x69, 0x68, 0xC9, 0xCA, 0xCB, 0xD0, 0xD4, 0xD3, 0xD5, 0x132, 0x133, 0x134, 0x136, 0x138, 0x13A];
const LAST_KIND: u16 = 0x1F5;

#[derive(Clone, Debug)]
struct Trigger {
    kind: u16,
    flags: u16,
    /// 0: none; else node `n - 1` of the tree, past them the leaf.
    node: u8,
    at: [f32; 3],
    dir: [f32; 3],
    height: f32,
}

fn object(i: u32) -> u32 {
    OBJ + 0x40 * i
}

fn put_trigger(s: &mut State, o: u32, g: &Trigger, nodes: usize) {
    for k in 0..3 {
        wf(s, o + 4 * k as u32, g.at[k]);
        wf(s, o + 0xC + 4 * k as u32, g.dir[k]);
    }
    wf(s, o + 0x1C, g.height);
    let n = match g.node {
        0 => 0,
        k if usize::from(k) <= nodes => node_at(u32::from(k) - 1),
        _ => LEAF,
    };
    wr(s, o + 0x20, n);
    wh(s, o + 0x24, g.kind);
    wh(s, o + 0x26, g.flags);
}

fn trigger() -> BoxedStrategy<Trigger> {
    let kind = prop_oneof![
        12 => prop::sample::select(KINDS.to_vec()),
        1 => Just(LAST_KIND),
        1 => any::<u16>(),
    ];
    let v = || prop::array::uniform3(bounded());
    (kind, any::<u16>(), prop_oneof![1 => Just(0u8), 5 => 1u8..7], v(), v(), bounded())
        .prop_map(|(kind, flags, node, at, dir, height)| Trigger { kind, flags, node, at, dir, height })
        .boxed()
}

// ---- func_8007DED8: the walk ----

/// The mode word (masks wanted) and the word that is 1 below a node with
/// bit 15.
const MASKS: u32 = 0x800A_5B5C;
const QUIET: u32 = 0x800A_66DC;
/// The grid's four column and nine row limits.
const GRID: u32 = misc::GRID;
/// Mesh entries: word `+4` one of the three records, whose word `+0x3C` is
/// a trigger list.
const ENTRY: u32 = 0x8030_8000;
const RECORD: u32 = 0x8030_8400;

fn record(i: u32) -> u32 {
    RECORD + 0x40 * i
}

/// A mesh node's entry: null, no record, or record 0..3.
#[derive(Clone, Copy, Debug)]
enum Entry {
    Null,
    Bare,
    Record(u32),
}

#[derive(Clone, Debug)]
struct Walk {
    seed: u64,
    nodes: Vec<Node>,
    /// Each node's entries, for the mesh nodes.
    entries: Vec<Vec<Entry>>,
    /// The flag words `[n + 4]`, `[n + 8]`.
    words: Vec<[u32; 2]>,
    /// The three records' lists.
    lists: [Vec<Trigger>; 3],
    anims: Vec<Option<Anim>>,
    used: u32,
    masks: u32,
    quiet: u32,
    start: u32,
    count: u32,
}

fn put_walk(t: &Walk) -> State {
    let mut s = state(t.seed);
    s.randomise_memory(t.seed ^ 0x5EED, SP_AT - 0x1000, 0x1000);
    registry(&mut s, t.seed, [HANDLER, MARK], [[true; 6]; 2], [ELEMS, ELEMS]);
    s.randomise_memory(t.seed ^ 0x77, LISTED, 0x108);
    for i in 0..50 {
        wr(&mut s, OWNERS + 4 * i, if i < t.used { 1 + i } else { 0 });
    }
    s.randomise_memory(t.seed ^ 0x78, POOL, 0x58 * 51);
    wr(&mut s, LISTED + 0x14, 0);
    tree(&mut s, &t.nodes);
    // Increasing limits within the boxes' range.
    for k in 0..4 {
        wf(&mut s, GRID + 4 * k, k as f32 * 3.0 - 4.0);
    }
    for k in 0..9 {
        wf(&mut s, GRID + 0x10 + 4 * k, k as f32 * 2.0 - 8.0);
    }
    s.randomise_memory(t.seed ^ 0x3E, ENTRY, 0x600);
    for (i, nd) in t.nodes.iter().enumerate() {
        let n = node_at(i as u32);
        wr(&mut s, n + 4, t.words[i][0]);
        wr(&mut s, n + 8, t.words[i][1]);
        if TYPES[nd.ty as usize] != 0x3064 {
            continue;
        }
        wr(&mut s, n + 0x14, t.entries[i].len() as u32);
        for (j, e) in t.entries[i].iter().enumerate() {
            let j = j as u32;
            let a = ENTRY + 0x40 * i as u32 + 0x10 * j;
            wr(&mut s, n + 0xC0 + 4 * j, if let Entry::Null = e { 0 } else { a });
            wr(&mut s, a + 4, if let Entry::Record(k) = e { record(*k) } else { 0 });
        }
    }
    let mut o = 0;
    for (k, list) in t.lists.iter().enumerate() {
        wr(&mut s, record(k as u32) + 0x3C, if list.is_empty() { 0 } else { object(o) });
        for (i, g) in list.iter().enumerate() {
            put_trigger(&mut s, object(o), g, t.nodes.len());
            wr(&mut s, object(o) + 0x28, if i + 1 < list.len() { object(o + 1) } else { 0 });
            o += 1;
        }
    }
    wr(&mut s, ROOT_WORD, NODES);
    objects(&mut s, t.seed, &t.anims, node_at(0));
    wr(&mut s, CURRENT_MODE, 1);
    wb(&mut s, SEEDED, 0);
    wr(&mut s, RANDOM, 5);
    wr(&mut s, MASKS, t.masks);
    wr(&mut s, QUIET, t.quiet);
    s.ctx.gpr[A0] = sext(node_at(t.start % t.nodes.len() as u32));
    s
}

/// What the walk went through.
#[derive(Clone, Copy, Default, Debug)]
struct Seen {
    masks: u32,
    lists: u32,
    quiet: u32,
    joined: u32,
    other: u32,
}

/// The walk at `n` with the stack at `sp`; its mask.
fn walk(w: &mut State, sp: u32, n: u32, seen: &mut Seen) -> u32 {
    let fr = sp - 0xA8;
    let frame = SP_AT - fr;
    let kept = [S0, S1, S2, S3, S4].map(|r| w.ctx.gpr[r]);
    for (off, r) in [(0x34, RA), (0x28, S2), (0x30, S4), (0x2C, S3), (0x24, S1), (0x20, S0)] {
        let v = w.ctx.gpr[r] as u32;
        wr(w, fr + off, v);
    }
    let ty = word(w, n);
    wr(w, fr + 0x9C, ty);
    (w.ctx.gpr[S2], w.ctx.gpr[S4]) = (sext(n), 0);
    let mut mask = 0;
    let on = |w: &State| word(w, MASKS) != 0 && word(w, QUIET) == 0;
    if ty == 0x3064 {
        if on(w) {
            seen.masks += 1;
            mask = call_c(w, frame, &[(A0, sext(n))], imports::func_8007DBA4) as u32;
            w.ctx.gpr[S4] = sext(mask);
        }
        let count = word(w, n + 0x14) as i32;
        w.ctx.gpr[S3] = sext(count as u32);
        for i in 0..count.max(0) as u32 {
            w.ctx.gpr[S0] = u64::from(i);
            let part = word(w, word(w, n + 0x18) + 4 * i);
            if part == 0 {
                continue;
            }
            let x = word(w, part + 4);
            w.ctx.gpr[S1] = sext(x);
            if x != 0 && word(w, x + 0x3C) != 0 {
                seen.lists += 1;
                let args = [(A0, sext(word(w, x + 0x3C))), (A1, sext(word(w, n + 4)))];
                call_c(w, frame, &args, imports::func_8007D3CC);
            }
        }
    } else if ty & 0x4000 != 0 {
        if ty & 0x8000 != 0 {
            seen.quiet += 1;
            let old = word(w, QUIET);
            wr(w, QUIET, 1);
            wr(w, fr + 0x38, old);
        }
        let count = word(w, n + 0x14) as i32;
        w.ctx.gpr[S0] = 0;
        if count > 0 {
            w.ctx.gpr[S1] = sext(4 * count as u32);
        }
        for i in 0..count.max(0) as u32 {
            let c = word(w, word(w, n + 0x18) + 4 * i);
            if c != 0 {
                mask |= walk(w, fr, c, seen);
                w.ctx.gpr[S4] = sext(mask);
            }
            w.ctx.gpr[S0] = u64::from(4 * i + 4);
        }
        if on(w) {
            seen.joined += 1;
            for (op, v) in [(3, 0xFF), (2, sext(mask))] {
                wr(w, fr + 0x10, op);
                call_c(w, frame, &[(A0, sext(n)), (A1, 0), (A2, v), (A3, 0x10)], imports::func_800181BC);
            }
        }
        if ty & 0x8000 != 0 {
            let old = word(w, fr + 0x38);
            wr(w, QUIET, old);
        }
    } else {
        seen.other += 1;
    }
    for (r, v) in [S0, S1, S2, S3, S4].into_iter().zip(kept) {
        w.ctx.gpr[r] = sext(v as u32);
    }
    mask
}

fn walk_check(s: &State, count: u32, seen: &mut Seen) -> Result<State, TestCaseError> {
    let _count = hw::install_count(vec![count]);
    let mut want = s.clone();
    let mask = walk(&mut want, SP_AT, s.ctx.gpr[A0] as u32, seen);
    let after = run("func_8007DED8", misc::func_8007DED8, s)?;
    same_memory(&after, &want)?;
    prop_assert_eq!(after.ctx.gpr[V0], sext(mask));
    Ok(after)
}

fn walks() -> BoxedStrategy<Walk> {
    let entry = || prop_oneof![1 => Just(Entry::Null), 1 => Just(Entry::Bare), 4 => (0u32..3).prop_map(Entry::Record)];
    let list = || prop::collection::vec(trigger(), 0..3);
    let on = || prop_oneof![3 => Just(0u32), 1 => Just(1u32), 1 => any::<u32>()];
    (
        (any::<u64>(), prop::collection::vec(node(), 1..7)),
        prop::collection::vec(prop::collection::vec(entry(), 0..4), 6),
        prop::collection::vec(any::<[u32; 2]>(), 6),
        prop::array::uniform3(list()),
        prop::collection::vec(prop::option::weighted(0.8, anim()), 0..6),
        prop_oneof![5 => 0u32..40, 1 => 46u32..=50],
        (prop_oneof![3 => Just(1u32), 1 => Just(0u32), 1 => any::<u32>()], on()),
        (prop_oneof![5 => Just(0u32), 1 => any::<u32>()], any::<u32>()),
    )
        .prop_map(|((seed, nodes), entries, words, lists, anims, used, (masks, quiet), (start, count))| Walk { seed, nodes, entries, words, lists, anims, used, masks, quiet, start, count })
        .boxed()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(768))]

    /// Trees of up to six nodes (shared children, null ones) of six types,
    /// meshes with entries null, bare and with trigger lists of every kind;
    /// masks wanted or not, below a bit 15 node or not at the start.
    #[test]
    fn func_8007DED8(t in walks()) {
        walk_check(&put_walk(&t), t.count, &mut Seen::default())?;
    }
}

/// A root of type `root` over meshes 1 and 2 (boxes in different cells) and
/// a group 3 of types `inner` over mesh 4.
fn small(root: u8, inner: u8) -> Walk {
    let nd = |ty: u8, kids: Vec<(bool, u32)>, x: f32| Node { ty, flags: 0, kids, m: [x, x, 0.0, x + 1.0, x + 1.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0], p: [0.0; 3] };
    Walk {
        seed: 11,
        nodes: vec![nd(root, vec![(false, 0), (true, 0), (false, 1), (false, 2)], 0.0), nd(3, vec![], -3.0), nd(3, vec![], 1.5), nd(inner, vec![(false, 0)], 0.0), nd(3, vec![], 3.5)],
        entries: vec![vec![], vec![Entry::Null, Entry::Record(0)], vec![Entry::Bare, Entry::Record(1), Entry::Record(0)], vec![], vec![Entry::Record(1)]],
        words: vec![[0x100, 0xFFFF_FFFF]; 5],
        lists: [vec![Trigger { kind: 0x64, flags: 0, node: 1, at: [0.0; 3], dir: [0.0; 3], height: 0.0 }], vec![Trigger { kind: 0xD5, flags: 0, node: 1, at: [0.0; 3], dir: [0.0; 3], height: 0.0 }], vec![]],
        anims: vec![],
        used: 0,
        masks: 1,
        quiet: 0,
        start: 0,
        count: 0,
    }
}

/// The masks of a small tree: each mesh's own, the groups' unions, none
/// below a node with bit 15 or with the masks off; the triggers set either
/// way, and the quiet word put back.
#[test]
fn func_8007DED8_masks() {
    let masks = |after: &State| [0, 1, 2, 3, 4].map(|i| word(after, node_at(i) + 8));
    let mut seen = Seen::default();
    let open = walk_check(&put_walk(&small(0, 0)), 0, &mut seen).unwrap();
    let m = masks(&open);
    assert_eq!((seen.masks, seen.lists, seen.joined, seen.quiet), (3, 4, 2, 0));
    assert!(m.iter().all(|&x| x & 0xFF == 0xFF && x >> 8 != 0), "{m:x?}");
    assert_eq!((m[0], m[3]), (m[1] | m[2] | m[4], m[4]));
    assert!(m[1] != m[2] && m[2] != m[4], "{m:x?}");
    // Below the inner bit 15 node: no mask, so its union is empty.
    let inner = walk_check(&put_walk(&small(0, 1)), 0, &mut Seen::default()).unwrap();
    let i = masks(&inner);
    assert_eq!((i[0], i[3], i[4]), (m[1] | m[2], u32::MAX, u32::MAX));
    // Below the root's, or none wanted: nothing written.
    for t in [small(1, 0), Walk { masks: 0, ..small(0, 0) }, Walk { quiet: 7, ..small(0, 0) }] {
        let mut seen = Seen::default();
        let after = walk_check(&put_walk(&t), 0, &mut seen).unwrap();
        assert_eq!(masks(&after), [u32::MAX; 5]);
        assert_eq!((word(&after, QUIET), seen.lists), (t.quiet, 4));
        assert_eq!(half(&after, object(0) + 0x26) & 2, 2);
    }
}
