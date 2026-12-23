//! Depth 2 at 0x8007C3C4..0x8007DBA4 (game::misc): the `"Trig"` pool's
//! message handler, the `"Trig"` element of an object (found or
//! allocated, with its animation objects and world position), a transform
//! node listed for a node, and a box's 3 x 8 grid cell mask. Recompiled C
//! vs Rust with the callees as C. The models replay the callees' C on a
//! copy of the state in the same order with the same arguments (and the
//! `s` registers the port holds), adding the functions' own stores; whole
//! RDRAM and `v0` are compared.

// Tests are named after the functions (func_8007C3C4), capitals included.
#![allow(non_snake_case)]

use difftest::rom::baserom;
use difftest::{compare, State};
use game::anim::OBJECTS;
use game::imports;
use game::misc::{self, GRID};
use game::recomp::{reg::*, RecompFn};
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

/// A callee's C on `w` with these registers and `sp = SP_AT - frame`; its
/// `v0`.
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

// ---- pools: "Trig" (0x54726967) and "Toss" ----

const TRIG: u32 = 0x5472_6967;
const TOSS: u32 = 0x546F_7373;
const POOL_LIST: u32 = 0x8030_A000;
const POOL_DESCS: u32 = 0x8030_A100;
const POOL_ELEMS: u32 = 0x8030_B000;
/// func_8005F31C, a verified callback: `[elem + 0x14] += 1`, `[elem + 0x18]
/// = arg` (see indirect.rs).
const MARK: u32 = 0x8005_F31C;
/// The handler under test, as the `"Trig"` pool's callback.
const HANDLER: u32 = 0x8007_C3C4;
const SIZE: u32 = 0x100;
const ELEMS: u32 = 6;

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

fn frees() -> BoxedStrategy<[[bool; 6]; 2]> {
    prop::array::uniform2(prop::array::uniform6(any::<bool>())).boxed()
}

const TAGS: [u32; 5] = [0x416C_6F63, 0x4672_6565, 0x4C6F_6164, 0x5253_6574, 0x4D6F_646C];
const MSG: u32 = 0x8030_9F00;

fn tag() -> BoxedStrategy<u32> {
    prop_oneof![3 => (0usize..5).prop_map(|k| TAGS[k]), 1 => (0usize..5, 1u32..256).prop_map(|(k, d)| TAGS[k] ^ d), 1 => (0usize..4, 0u32..32).prop_map(|(k, b)| TAGS[k] ^ (1 << b)), 1 => any::<u32>()].boxed()
}

// ---- func_8007C3C4: the Trig handler ----

/// The handler's statement on `w` (a copy of `s`).
fn handler_model(w: &mut State, s: &State, frame: u32) {
    let e = s.ctx.gpr[A0] as u32;
    saves(w, s, frame, &[(0x1C, RA), (0x18, S0)]);
    wr(w, SP_AT - frame + 0x28, s.ctx.gpr[A2] as u32);
    let tag = word(w, s.ctx.gpr[A1] as u32);
    w.ctx.gpr[S0] = sext(e);
    let vec3 = |w: &mut State| {
        call_c(w, frame, &[(A0, sext(e + 0x30)), (A1, 0), (A2, 0), (A3, 0)], imports::func_80015268);
    };
    match tag {
        0x416C_6F63 => {
            for off in [8, 0xC, 0x10, 0x14] {
                wr(w, e + off, 0);
            }
            vec3(w);
            for off in [0x3C, 0x40, 0x44, 0x4C] {
                wr(w, e + off, 0);
            }
        }
        0x4672_6565 => {
            vec3(w);
            for off in [0x3C, 0x40, 0x44, 0x4C, 0xC] {
                wr(w, e + off, 0);
            }
        }
        0x4C6F_6164 | 0x5253_6574 => {
            call_c(w, frame, &[(A0, sext(e))], imports::func_8003FD7C);
        }
        _ => {}
    }
}

fn handled(tag: u32) -> bool {
    TAGS[..4].contains(&tag)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// Every tag, near misses (one byte or one bit off) and random words;
    /// the element in use or free, the pool's callback this handler (so a
    /// "Load" frees through a nested "Free"), MARK or none.
    #[test]
    fn func_8007C3C4(seed: u64, tag in tag(), i in 0u32..ELEMS, fr in frees(), cb in prop_oneof![2 => Just(HANDLER), 2 => Just(MARK), 1 => Just(0u32)], other: bool) {
        let mut s = state(seed);
        registry(&mut s, seed, [cb, MARK], fr, [ELEMS, ELEMS]);
        let e = elem(u32::from(other), i);
        wr(&mut s, MSG, tag);
        (s.ctx.gpr[A0], s.ctx.gpr[A1]) = (sext(e), sext(MSG));
        let mut w = s.clone();
        handler_model(&mut w, &s, 0x20);
        let after = run("func_8007C3C4", misc::func_8007C3C4, &s)?;
        same_memory(&after, &w)?;
        prop_assert_eq!(after.ctx.gpr[V0], u64::from(handled(tag)));
    }
}

// ---- func_8007C4C8: the Trig element of an object ----

const OBJ: u32 = 0x8030_9000;
const ANIM: u32 = 0x8031_0000;
const KEYS: u32 = 0x8031_2000;
const ROOT_WORD: u32 = 0x8011_AC8C;
const OBJECT_COUNT: u32 = 0x8009_A2A0;
const NODES: u32 = 0x8032_0000;
const LEAF: u32 = NODES + 0x100 * 8;
const TYPES: [u32; 6] = [0x5064, 0xD064, 0xD065, 0x3064, 0x8001, 0x5066];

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

/// The statement, replaying the callees' C.
fn trig_model(s: &State) -> State {
    let mut w = s.clone();
    let f = 0xC8;
    let sp = SP_AT - f;
    let o = s.ctx.gpr[A0] as u32;
    saves(&mut w, s, f, &[(0x28, S4), (0x24, S3), (0x2C, RA), (0x20, S2), (0x1C, S1), (0x18, S0)]);
    w.ctx.gpr[S3] = sext(o);
    w.ctx.gpr[S4] = sext(TRIG);
    let count = call_c(&mut w, f, &[(A0, sext(TRIG))], imports::func_8003F7B8) as u32;
    w.ctx.gpr[S2] = sext(count);
    w.ctx.gpr[S0] = 0;
    for i in 0..(count as i32).max(0) as u32 {
        let e = call_c(&mut w, f, &[(A0, sext(TRIG)), (A1, u64::from(i))], imports::func_8003F800) as u32;
        w.ctx.gpr[S0] = u64::from(i + 1);
        if e != 0 && half(&w, e + 6) & 0x100 == 0 && word(&w, e + 0x4C) == o {
            w.ctx.gpr[V0] = if word(&w, e + 0xC) & 2 != 0 { 0 } else { sext(e) };
            return w;
        }
    }
    let e = call_c(&mut w, f, &[(A0, sext(TRIG))], imports::func_8003FBD4) as u32;
    if e == 0 {
        w.ctx.gpr[V0] = 0;
        return w;
    }
    w.ctx.gpr[S1] = sext(e);
    wr(&mut w, e + 0x4C, o);
    let id = word(&w, o + 0x20);
    wr(&mut w, e + 0x3C, id);
    let h = half(&w, o + 0x24) as i16 as i32 as u32;
    wr(&mut w, e + 8, h);
    let a8 = call_c(&mut w, f, &[(A0, sext(id)), (A1, 8)], imports::func_80006D5C) as u32;
    wr(&mut w, e + 0x40, a8);
    let id2 = word(&w, e + 0x3C);
    let a9 = call_c(&mut w, f, &[(A0, sext(id2)), (A1, 9)], imports::func_80006D5C) as u32;
    wr(&mut w, e + 0x44, a9);
    w.ctx.gpr[S0] = sext(sp + 0x38);
    let id3 = word(&w, e + 0x3C);
    if id3 != 0 {
        call_c(&mut w, f, &[(A0, sext(sp + 0x38))], imports::func_80017874);
        let root = call_c(&mut w, f, &[], imports::func_8005EEFC);
        call_c(&mut w, f, &[(A0, sext(id3)), (A1, sext(sp + 0x78)), (A2, root), (A3, sext(sp + 0x38))], imports::func_80082C80);
        call_c(&mut w, f, &[(A0, sext(e + 0x30)), (A1, sext(sp + 0xA8))], imports::func_80015288);
    }
    for off in [0x40, 0x44] {
        let a = word(&w, e + off);
        if a != 0 {
            call_c(&mut w, f, &[(A0, sext(a)), (A1, 0)], imports::func_80006E74);
            let a = word(&w, e + off);
            call_c(&mut w, f, &[(A0, sext(a)), (A1, 0)], imports::func_80006EB4);
        }
    }
    w.ctx.gpr[V0] = sext(e);
    w
}

#[derive(Clone, Debug)]
struct TrigCase {
    seed: u64,
    free: [[bool; 6]; 2],
    /// Elements of the Trig pool that already belong to the object, and
    /// their `+0xC` bit 1.
    owned: [Option<bool>; 6],
    count: u32,
    cb: u32,
    nodes: Vec<Node>,
    /// The id: 0 for 0, else node `id - 1` (one past the nodes the leaf,
    /// beyond that an address no node has).
    id: u8,
    anims: Vec<Option<Anim>>,
    h: u16,
}

fn trig_case() -> BoxedStrategy<TrigCase> {
    (
        any::<u64>(),
        frees(),
        prop::array::uniform6(prop_oneof![6 => Just(None), 1 => any::<bool>().prop_map(Some)]),
        prop_oneof![4 => Just(ELEMS), 1 => 0u32..ELEMS, 1 => Just(0xFFFF_FFFF)],
        prop_oneof![3 => Just(HANDLER), 2 => Just(MARK), 1 => Just(0u32)],
        prop::collection::vec(node(), 1..6),
        prop_oneof![1 => Just(0u8), 4 => 1u8..8, 1 => Just(99u8)],
        prop::collection::vec(prop::option::weighted(0.8, anim()), 0..6),
        any::<u16>(),
    )
        .prop_map(|(seed, free, owned, count, cb, nodes, id, anims, h)| TrigCase { seed, free, owned, count, cb, nodes, id, anims, h })
        .boxed()
}

fn trig_state(c: &TrigCase) -> State {
    let mut s = state(c.seed);
    registry(&mut s, c.seed, [c.cb, MARK], c.free, [c.count, ELEMS]);
    s.randomise_memory(c.seed ^ 0x5EED, SP_AT - 0x200, 0x200);
    tree(&mut s, &c.nodes);
    wr(&mut s, ROOT_WORD, NODES);
    let id = match c.id {
        0 => 0,
        k if (k as usize) <= c.nodes.len() => node_at(u32::from(k) - 1),
        k if (k as usize) == c.nodes.len() + 1 => LEAF,
        _ => 0x8031_F000,
    };
    s.randomise_memory(c.seed ^ 0x0B, OBJ, 0x40);
    wr(&mut s, OBJ + 0x20, id);
    wh(&mut s, OBJ + 0x24, c.h);
    for (i, own) in c.owned.iter().enumerate() {
        let e = elem(0, i as u32);
        if let Some(bit) = own {
            wr(&mut s, e + 0x4C, OBJ);
            let v = word(&s, e + 0xC);
            wr(&mut s, e + 0xC, if *bit { v | 2 } else { v & !2 });
        }
    }
    objects(&mut s, c.seed, &c.anims, id);
    s.ctx.gpr[A0] = sext(OBJ);
    s
}

fn trig_check(c: &TrigCase) -> Result<(), TestCaseError> {
    let s = trig_state(c);
    let want = trig_model(&s);
    let after = run("func_8007C4C8", misc::func_8007C4C8, &s)?;
    same_memory(&after, &want)?;
    prop_assert_eq!(after.ctx.gpr[V0], want.ctx.gpr[V0]);
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// Elements of the object in use or free, with bit 1 or not; counts
    /// below, at and far above the pool's (negative: no search); the pool's
    /// callback this handler, MARK or none (no allocation); ids that are
    /// 0, a node of a random tree, the leaf or no node (the QUIRK);
    /// animation objects of both kinds, other kinds, other ids, bit 31.
    #[test]
    fn func_8007C4C8(c in trig_case()) {
        trig_check(&c)?;
    }
}

/// The inherited pivot QUIRK: a 0xD064 root with bit 4 takes its pivot
/// from the element func_8003FBD4 left in the frame (the floats at `e +
/// 0x4C`); every element free so the first is allocated.
#[test]
fn func_8007C4C8_pivot() {
    for seed in 0..16u64 {
        let nd = |ty: u8, kids: Vec<(bool, u32)>| Node { ty, flags: 0x10, kids, m: [0.5, 0.0, 0.0, 0.0, 2.0, 0.0, 0.0, 0.0, 1.0, 3.0 + seed as f32, -4.0, 5.0], p: [1.0, 2.0, 3.0] };
        let c = TrigCase {
            seed,
            free: [[true; 6]; 2],
            owned: [None; 6],
            count: ELEMS,
            cb: if seed % 2 == 0 { HANDLER } else { MARK },
            nodes: vec![nd(1, vec![(false, 0)]), nd(2, vec![])],
            id: 1 + (seed % 2) as u8,
            anims: vec![],
            h: 7,
        };
        trig_check(&c).unwrap_or_else(|e| panic!("seed {seed}: {e}"));
        // The element's position depends on the pivot, i.e. on [e + 0x50].
        let s = trig_state(&c);
        let a = compare("func_8007C4C8", misc::func_8007C4C8, &s).unwrap_or_else(|d| panic!("{d}"));
        let mut s2 = s.clone();
        wf(&mut s2, elem(0, 0) + 0x50, 77.0);
        let b = compare("func_8007C4C8", misc::func_8007C4C8, &s2).unwrap_or_else(|d| panic!("{d}"));
        assert_ne!(word(&a, elem(0, 0) + 0x34), word(&b, elem(0, 0) + 0x34), "seed {seed}");
    }
}

// ---- func_8007D310: a transform node listed ----

const T_TABLE: u32 = 0x8011_CA58;
const LIST: u32 = 0x8011_C950;

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// The table holding `n`, with a free entry or full (the QUIRK entry
    /// 50); list counts 0..40; any flags and child index.
    #[test]
    fn func_8007D310(seed: u64, n: u32, at in prop_oneof![2 => (0u32..50).prop_map(Some), 1 => Just(None)], holds: bool, count in 0u32..40, flags: u32, k: u32) {
        let mut s = state(seed);
        s.randomise_memory(seed ^ 0x77, LIST, 0x1600);
        for i in 0..50 {
            let v = word(&s, T_TABLE + 4 * i);
            wr(&mut s, T_TABLE + 4 * i, if v == 0 || v == n { 1 } else { v });
        }
        match at {
            Some(i) => wr(&mut s, T_TABLE + 4 * i, if holds { n } else { 0 }),
            // Full: entry 50 (node 0's first word) is n, 0 (the QUIRK
            // allocation of node 50) or random.
            None if holds => wr(&mut s, T_TABLE + 200, if seed % 2 == 0 { 0 } else { n }),
            None => {}
        }
        wr(&mut s, LIST + 0x14, count);
        (s.ctx.gpr[A0], s.ctx.gpr[A1], s.ctx.gpr[A2]) = (sext(n), sext(flags), sext(k));
        let f = 0x28;
        let mut w = s.clone();
        saves(&mut w, &s, f, &[(0x1C, RA), (0x2C, A1), (0x30, A2)]);
        let t = call_c(&mut w, f, &[(A0, sext(n))], imports::func_8007BB28) as u32;
        if t != 0 {
            wr(&mut w, t + 0x14, 1);
            wr(&mut w, t + 0x18, 0x8011_C930u32.wrapping_add(k << 2));
            let c = word(&w, LIST + 0x14);
            wr(&mut w, (LIST + 0x20).wrapping_add(c << 2), t);
            wr(&mut w, LIST + 0x14, c.wrapping_add(1));
            wr(&mut w, SP_AT - f + 0x10, 3);
            wr(&mut w, SP_AT - f + 0x24, t);
            call_c(&mut w, f, &[(A0, sext(t)), (A1, 2), (A2, 0xF), (A3, 0x10)], imports::func_800181BC);
            wr(&mut w, SP_AT - f + 0x10, 2);
            call_c(&mut w, f, &[(A0, sext(t)), (A1, 2), (A2, sext(flags & !0xF)), (A3, 0x10)], imports::func_800181BC);
        }
        let after = run("func_8007D310", misc::func_8007D310, &s)?;
        same_memory(&after, &w)?;
        prop_assert_eq!(after.ctx.gpr[V0], sext(t));
    }
}

// ---- func_8007DBA4: a box's grid cell mask ----

const BOX: u32 = 0x8030_8000;

/// The mask by the statement.
fn cell_mask(y0: f32, y1: f32, x0: f32, x1: f32, t: &[f32; 9], u: &[f32; 4]) -> u32 {
    let mut r = 0u32;
    for k in 0..8 {
        if y0 < t[k + 1] {
            r = (0xFF_0000u32 << k) & 0xFF_0000;
            break;
        }
    }
    if r != 0 {
        if y1 < t[0] {
            r = 0;
        } else {
            for k in 0..7 {
                if y1 < t[k + 1] {
                    r &= ((2u32 << k) - 1) << 16;
                    break;
                }
            }
        }
    }
    let (mut c0, mut c1, mut c2) = (r << 8, r, r >> 8);
    if c0 != 0 {
        if x1 < u[0] || u[1] < x0 {
            c0 = 0;
        }
        if x1 < u[1] || u[2] < x0 {
            c1 = 0;
        }
        if x1 < u[2] || u[3] < x0 {
            c2 = 0;
        }
    }
    c0 | c1 | c2
}

/// A coordinate: a threshold itself (ties), its neighbours, between, NaN,
/// infinities.
fn coord(thresholds: Vec<f32>) -> BoxedStrategy<f32> {
    let t2 = thresholds.clone();
    prop_oneof![
        4 => prop::sample::select(thresholds),
        2 => (prop::sample::select(t2), any::<bool>()).prop_map(|(x, up)| f32::from_bits(if (x >= 0.0) == up { x.to_bits() + 1 } else { x.to_bits().wrapping_sub(1) })),
        3 => -12.0f32..12.0,
        1 => prop::sample::select(vec![f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 0.0, -0.0]),
    ]
    .boxed()
}

fn dba4_check(seed: u64, t: [f32; 9], u: [f32; 4], b: [f32; 4], flags: u32) -> Result<(), TestCaseError> {
    let mut s = state(seed);
    s.randomise_memory(seed ^ 0x3, BOX, 0x80);
    for (k, &x) in u.iter().enumerate() {
        wf(&mut s, GRID + 4 * k as u32, x);
    }
    for (k, &x) in t.iter().enumerate() {
        wf(&mut s, GRID + 0x10 + 4 * k as u32, x);
    }
    let [y0, y1, x0, x1] = b;
    wf(&mut s, BOX + 0x20, y0);
    wf(&mut s, BOX + 0x2C, y1);
    wf(&mut s, BOX + 0x1C, x0);
    wf(&mut s, BOX + 0x28, x1);
    wr(&mut s, BOX + 8, flags);
    s.ctx.gpr[A0] = sext(BOX);
    let mask = cell_mask(y0, y1, x0, x1, &t, &u);
    let f = 0x38;
    let mut w = s.clone();
    saves(&mut w, &s, f, &[(0x1C, RA), (0x38, A0)]);
    wr(&mut w, SP_AT - f + 0x10, 3);
    wr(&mut w, SP_AT - f + 0x2C, mask & 0xFF_0000);
    wr(&mut w, SP_AT - f + 0x30, mask & 0xFF00_0000);
    wr(&mut w, SP_AT - f + 0x28, mask & 0xFF00);
    call_c(&mut w, f, &[(A0, sext(BOX)), (A1, 0), (A2, 0xFF), (A3, 0x10)], imports::func_800181BC);
    wr(&mut w, SP_AT - f + 0x20, mask);
    wr(&mut w, SP_AT - f + 0x10, 2);
    call_c(&mut w, f, &[(A0, sext(BOX)), (A1, 0), (A2, sext(mask)), (A3, 0x10)], imports::func_800181BC);
    let after = run("func_8007DBA4", misc::func_8007DBA4, &s)?;
    same_memory(&after, &w)?;
    prop_assert_eq!(after.ctx.gpr[V0], sext(mask));
    Ok(())
}

/// Thresholds: increasing (the grid's shape) or any order, sometimes NaN.
fn thresholds<const N: usize>() -> BoxedStrategy<[f32; N]> {
    prop_oneof![
        3 => prop::collection::vec(-10.0f32..10.0, N).prop_map(|mut v| { v.sort_by(f32::total_cmp); v.try_into().unwrap() }),
        2 => prop::collection::vec((-10i32..10).prop_map(|x| x as f32), N).prop_map(|mut v| { v.sort_by(f32::total_cmp); v.try_into().unwrap() }),
        1 => prop::collection::vec(prop_oneof![9 => -10.0f32..10.0, 1 => Just(f32::NAN)], N).prop_map(|v| v.try_into().unwrap()),
    ]
    .boxed()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// Box coordinates on the thresholds (ties), an ulp either side, between,
    /// NaN and infinities; increasing or unordered thresholds.
    #[test]
    fn func_8007DBA4((t, u, b) in (thresholds::<9>(), thresholds::<4>()).prop_flat_map(|(t, u)| {
        let all: Vec<f32> = t.iter().chain(&u).copied().collect();
        (Just(t), Just(u), prop::array::uniform4(coord(all)))
    }), seed: u64, flags: u32) {
        dba4_check(seed, t, u, b, flags)?;
    }
}

/// Every row and column boundary as a tie, both coordinates of each pair,
/// with increasing integer thresholds.
#[test]
fn func_8007DBA4_ties() {
    let t: [f32; 9] = core::array::from_fn(|k| k as f32 - 4.0);
    let u: [f32; 4] = [-3.0, -1.0, 1.0, 3.0];
    let mut seed = 0;
    for y0 in t {
        for y1 in t {
            seed += 1;
            dba4_check(seed, t, u, [y0, y1, 0.0, 0.0], seed as u32).unwrap();
        }
    }
    for x0 in u {
        for x1 in u {
            seed += 1;
            dba4_check(seed, t, u, [-4.0, 4.0, x0, x1], seed as u32).unwrap();
        }
    }
}
