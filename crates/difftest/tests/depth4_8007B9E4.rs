//! An active trigger's end by kind and its time step (func_8007B9E4,
//! func_8007C074, game::misc). Recompiled C vs Rust with the callees as C.
//! The models replay the callees' C on a copy of the state in the same
//! order with the same arguments (and the s registers the port holds),
//! adding the functions' own loads and stores; whole RDRAM (and the
//! registers `compare` checks) is compared.

// Tests are named after the functions (func_8007B9E4), capitals included.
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

fn sext(v: u32) -> u64 {
    v as i32 as i64 as u64
}

const SP_AT: u32 = 0x803F_0000;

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

// ---- pools: "Trig" (id 0x54726967) and "Toss" (0x546F7373) ----

const TRIG: u32 = 0x5472_6967;
const TOSS: u32 = 0x546F_7373;
const POOL_LIST: u32 = 0x8030_A000;
const POOL_DESCS: u32 = 0x8030_A100;
const POOL_ELEMS: u32 = 0x8030_B000;
/// func_8005F31C, a verified callback: `[elem + 0x14] += 1`, `[elem + 0x18]
/// = arg` (see indirect.rs).
const MARK: u32 = 0x8005_F31C;
const SIZE: u32 = 0x100;

/// Element `i` (0..4) of pool `k` (0: Trig, 1: Toss).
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
    for (k, id) in [TRIG, TOSS].into_iter().enumerate() {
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
}

fn pools() -> BoxedStrategy<Pools> {
    (
        prop::array::uniform2(prop::array::uniform4(prop::bool::weighted(0.3))),
        prop::array::uniform2(prop_oneof![3 => Just(MARK), 1 => Just(0u32)]),
    )
        .prop_map(|(flagged, callbacks)| Pools { flagged, callbacks })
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

// ---- func_8007B9E4: the first active element of a kind ended ----

const RECORD: u32 = 0x8030_9800;

fn record(i: u32) -> u32 {
    RECORD + 0x40 * i
}

/// One element: `[e + 0xC]`, the object's halfword kind, `[e + 8]`.
#[derive(Clone, Debug)]
struct Active {
    flags: u32,
    object: u16,
    kind: u32,
}

const KINDS: [u16; 6] = [0x64, 0x66, 0xCA, 0x1F5, 0x6C, 0x8064];

fn active() -> BoxedStrategy<Active> {
    (prop_oneof![3 => any::<u32>().prop_map(|x| x | 1), 1 => any::<u32>().prop_map(|x| x & !1)], prop::sample::select(KINDS.to_vec()), prop_oneof![3 => Just(None), 1 => any::<u32>().prop_map(Some)])
        .prop_map(|(flags, object, kind)| Active { flags, object, kind: kind.unwrap_or(u32::from(object)) })
        .boxed()
}

fn end_model(s: &State) -> (State, Option<u32>) {
    let mut w = s.clone();
    saves(&mut w, s, 0x28, &[(0x20, S3), (0x1C, S2), (0x24, RA), (0x18, S1), (0x14, S0)]);
    let kind = s.ctx.gpr[A0];
    (w.ctx.gpr[S3], w.ctx.gpr[S2]) = (sext(TRIG), kind);
    let count = call_c(&mut w, 0x28, &[(A0, sext(TRIG))], imports::func_8003F7B8);
    let mut i = 0u64;
    while (i as i64) < count as i64 {
        (w.ctx.gpr[S0], w.ctx.gpr[S1]) = (i, count);
        let e = call_c(&mut w, 0x28, &[(A0, sext(TRIG)), (A1, i)], imports::func_8003F800) as u32;
        if e != 0 && rh(&w, e + 6) & 0x100 == 0 && word(&w, e + 0xC) & 1 != 0 {
            let o = word(&w, e + 0x4C);
            if i64::from(rh(&w, o + 0x24) as i16) as u64 == kind {
                call_c(&mut w, 0x28, &[(A0, sext(e))], imports::func_8007B828);
                return (w, Some(i as u32));
            }
        }
        i += 1;
    }
    (w, None)
}

fn put_active(seed: u64, p: &Pools, l: &Lists, t: &Table, es: &[Active; 4], count: u32) -> State {
    let mut s = state(seed);
    registry(&mut s, seed, p.callbacks, p.flagged);
    wr(&mut s, POOL_DESCS + 8, count);
    put_lists(&mut s, seed, l);
    put_table(&mut s, seed, t, false);
    s.randomise_memory(seed ^ 0x800, RECORD, 0x100);
    for (i, a) in es.iter().enumerate() {
        let i = i as u32;
        let e = elem(0, i);
        wr(&mut s, e + 0xC, a.flags);
        wr(&mut s, e + 8, a.kind);
        wr(&mut s, e + 0x4C, record(i));
        wr(&mut s, e + 0x48, if a.flags & 2 != 0 { node(3) } else { 0 });
        wh(&mut s, record(i) + 0x24, a.object);
    }
    s
}

fn end_check(s: &State) -> Result<Option<u32>, TestCaseError> {
    let (want, ended) = end_model(s);
    let after = run("func_8007B9E4", misc::func_8007B9E4, s)?;
    same_memory(&after, &want)?;
    Ok(ended)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(768))]

    /// Elements free or not, active or not, of a few kinds; the kind asked
    /// for among them (sign-extended or not) or any; empty and negative
    /// counts.
    #[test]
    fn func_8007B9E4(seed: u64, p in pools(), l in lists(), t in table(), es in prop::array::uniform4(active()),
                     count in prop_oneof![8 => Just(4u32), 2 => 0u32..4, 1 => Just(u32::MAX)],
                     kind in prop_oneof![6 => prop::sample::select(KINDS.to_vec()).prop_map(|k| i64::from(k as i16) as u64), 1 => Just(0x8064u64), 1 => Just(0x1_0000_0064), 1 => any::<u64>()]) {
        let mut s = put_active(seed, &p, &l, &t, &es, count);
        s.ctx.gpr[A0] = kind;
        end_check(&s)?;
    }
}

fn four(objects: [u16; 4]) -> [Active; 4] {
    objects.map(|object| Active { flags: 1, object, kind: u32::from(object) })
}

fn plain() -> (Pools, Lists, Table) {
    (
        Pools { flagged: [[false; 4]; 2], callbacks: [0; 2] },
        Lists { lists: core::array::from_fn(|_| vec![0]), flags: [0x1000_0000; 6], ends: [(4.0, 1.0); 6], keys: vec![0.0, 1.0] },
        Table { nodes: core::array::from_fn(|_| Node { ty: 1, kids: vec![] }), present: [true; 8] },
    )
}

/// Each element alone of the kind, then two of it (the first is ended),
/// and none; a free or idle one of the kind is passed over.
#[test]
fn func_8007B9E4_first() {
    let (mut p, l, t) = plain();
    let mut go = |es: &[Active; 4], flagged: [bool; 4]| {
        p.flagged[0] = flagged;
        let mut s = put_active(7, &p, &l, &t, es, 4);
        s.ctx.gpr[A0] = 0x64;
        end_check(&s).unwrap()
    };
    for i in 0..4 {
        assert_eq!(go(&four(core::array::from_fn(|j| if i == j { 0x64 } else { 0x66 })), [false; 4]), Some(i as u32));
        assert_eq!(go(&four(core::array::from_fn(|j| if i <= j { 0x64 } else { 0x66 })), [false; 4]), Some(i as u32));
        let mut es = four([0x64; 4]);
        es[..i].iter_mut().for_each(|e| e.flags = !1);
        assert_eq!(go(&es, [false; 4]), Some(i as u32));
        assert_eq!(go(&four([0x64; 4]), core::array::from_fn(|j| j < i)), Some(i as u32));
    }
    assert_eq!(go(&four([0x66; 4]), [false; 4]), None);
}

/// A pool whose element 0 is at address 0 (base 0): skipped.
#[test]
fn func_8007B9E4_null() {
    let (p, l, t) = plain();
    let mut s = put_active(9, &p, &l, &t, &four([0x64; 4]), 2);
    wr(&mut s, POOL_DESCS + 0xC, elem(0, 1));
    wr(&mut s, POOL_DESCS + 0x10, 0);
    s.ctx.gpr[A0] = 0x64;
    assert_eq!(end_check(&s).unwrap(), Some(1));
}

// ---- func_8007C074: an active element's time step ----

const P: u32 = 0x8030_9000;
const Q: u32 = 0x8030_9100;
const FR: u32 = SP_AT - 0x88;

const MARKED: [u32; 9] = [0x64, 0x66, 0xC9, 0xCA, 0xD4, 0xD5, 0x132, 0x13A, 0x1F5];

/// The marker's index.
fn marker(kind: u32) -> Option<u32> {
    match kind {
        0x64 | 0x66 | 0xC9 | 0xD4 | 0x13A => Some(0),
        0xCA | 0x132 => Some(1),
        0xD5 => Some(3),
        0x1F5 => Some(5),
        _ => None,
    }
}

/// IDO's float-to-unsigned idiom as the oracle runs it: toward zero, a
/// negative word (or the out-of-range 0) as the conversion gives it, then
/// `0xFFFFFFFF` for a negative word (NOTES, "FPU control register").
fn to_unsigned(x: f32) -> u32 {
    let v = fpu::cvt_w_s(x, fpu::TO_ZERO);
    if (v as i32) < 0 {
        u32::MAX
    } else {
        v
    }
}

fn step_model(s: &State) -> State {
    let mut w = s.clone();
    saves(&mut w, s, 0x88, &[(0x24, RA), (0x20, S0)]);
    let e = s.ctx.gpr[A0] as u32;
    if word(&w, e + 0xC) & 1 == 0 {
        return w;
    }
    w.ctx.gpr[S0] = sext(e);
    let kind = word(&w, e + 8);
    if kind == 0x134 || kind == 0xD0 {
        let n = word(&w, word(&w, e + 0x4C) + 0x20);
        if n != 0 {
            call_c(&mut w, 0x88, &[(A0, sext(n)), (A1, sext(FR + 0x38))], imports::func_80017C18);
            let t = word(&w, e + 0x48);
            if t != 0 {
                wr(&mut w, FR + 0x10, 2);
                call_c(&mut w, 0x88, &[(A0, sext(t)), (A1, 2), (A2, 3), (A3, 0x10)], imports::func_800181BC);
                call_c(&mut w, 0x88, &[(A0, sext(t)), (A1, sext(FR + 0x38))], imports::func_80017BA8);
            }
        }
        return w;
    }
    let Some(j) = marker(kind) else { return w };
    let up = if kind == 0x66 { 0.0f32 } else { 20.0 };
    wr(&mut w, FR + 0x78, j);
    let q = word(&w, e + 0x54);
    if q != 0 {
        let t = rf(&w, e + 0x10);
        let glow = if 2.0 < t { 0.0 } else { (2.0 - t) * 0.5 };
        w.rdram.mem().write_u8(q + 0x25, to_unsigned(glow * 255.0) as u8);
    }
    let p = word(&w, e + 0x50);
    if p != 0 {
        for k in 0..3 {
            let v = word(&w, p + 0x30 + 4 * k);
            wr(&mut w, e + 0x24 + 4 * k, v);
        }
        if word(&w, e + 8) == 0x66 {
            wf(&mut w, FR + 0x34, up);
            call_c(&mut w, 0x88, &[(A0, sext(e + 0x24)), (A1, sext(e + 0x24)), (A2, sext(12.0f32.to_bits())), (A3, sext(p + 0x10))], imports::func_800155EC);
        }
        let z = rf(&w, e + 0x2C) + up;
        let n = word(&w, TABLE + 4 * j);
        let at = [word(&w, e + 0x24), word(&w, e + 0x28), z.to_bits()].map(sext);
        call_c(&mut w, 0x88, &[(A0, sext(n)), (A1, at[0]), (A2, at[1]), (A3, at[2])], imports::func_80017B7C);
    }
    w
}

#[derive(Clone, Debug)]
struct Step {
    seed: u64,
    kind: u32,
    flags: u32,
    time: f32,
    /// `[e + 0x48]`, the object's node, `[e + 0x54]`, `[e + 0x50]` nonzero.
    given: [bool; 4],
    at: [f32; 3],
    dir: [f32; 3],
    /// `p`'s position this many bytes from the element's; else apart.
    over: Option<i32>,
}

fn coordinate() -> BoxedStrategy<f32> {
    prop_oneof![
        4 => -1.0e4f32..1.0e4,
        2 => -1.0f32..1.0,
        1 => prop::sample::select(vec![0.0f32, -0.0, f32::INFINITY, 1.0, f32::MIN_POSITIVE]),
        1 => (1u32..0x0080_0000).prop_map(f32::from_bits),
    ]
    .boxed()
}

fn step() -> BoxedStrategy<Step> {
    let kind = prop_oneof![
        4 => prop::sample::select(vec![0x134u32, 0xD0]),
        9 => prop::sample::select(MARKED.to_vec()),
        1 => (prop::sample::select(MARKED.to_vec()), 0u32..32).prop_map(|(k, b)| k ^ 1 << b),
        1 => any::<u32>(),
    ];
    let time = prop_oneof![
        6 => 0.0f32..2.0,
        2 => -3.0f32..5.0,
        1 => prop::sample::select(vec![2.0f32, 2.0f32.next_up(), 2.0f32.next_down(), 0.0, -0.0, f32::INFINITY, f32::NEG_INFINITY]),
        1 => -1.0e9f32..0.0,
        1 => -2.0e7f32..-1.0e7,
    ];
    let v = || prop::array::uniform3(coordinate());
    (any::<u64>(), kind, prop_oneof![9 => any::<u32>().prop_map(|x| x | 1), 1 => any::<u32>().prop_map(|x| x & !1)], time, prop::array::uniform4(prop::bool::weighted(0.8)), v(), v(), prop_oneof![4 => Just(None), 1 => (-2i32..3).prop_map(|k| Some(4 * k))])
        .prop_map(|(seed, kind, flags, time, given, at, dir, over)| Step { seed, kind, flags, time, given, at, dir, over })
        .boxed()
}

fn put_step(c: &Step) -> State {
    let mut s = state(c.seed);
    s.randomise_memory(c.seed ^ 0x57E9, P - 0x100, 0x400);
    s.randomise_memory(c.seed ^ 0x910, NODES, 0x800);
    s.randomise_memory(c.seed ^ 0x57A, SP_AT - 0x100, 0x100);
    for k in 0..6 {
        wr(&mut s, TABLE + 4 * k, node(k));
    }
    let e = P + 0x200;
    wr(&mut s, e + 0xC, c.flags);
    wr(&mut s, e + 8, c.kind);
    wf(&mut s, e + 0x10, c.time);
    let p = c.over.map_or(P, |k| (e - 0xC).wrapping_add_signed(k));
    for (k, x) in c.dir.into_iter().enumerate() {
        wf(&mut s, p + 0x10 + 4 * k as u32, x);
    }
    for (k, x) in c.at.into_iter().enumerate() {
        wf(&mut s, p + 0x30 + 4 * k as u32, x);
    }
    let some = |i: usize, a: u32| if c.given[i] { a } else { 0 };
    wr(&mut s, e + 0x4C, Q);
    wr(&mut s, e + 0x48, some(0, node(6)));
    wr(&mut s, Q + 0x20, some(1, node(7)));
    wr(&mut s, e + 0x54, some(2, Q));
    wr(&mut s, e + 0x50, some(3, p));
    s.ctx.gpr[A0] = sext(e);
    s
}

fn step_check(s: &State) -> Result<State, TestCaseError> {
    let want = step_model(s);
    let after = run("func_8007C074", misc::func_8007C074, s)?;
    same_memory(&after, &want)?;
    Ok(after)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1024))]

    /// Every kind (and one bit off, and any), active or not, each pointer
    /// null or not, times around 2.0 and far below 0 (the conversion's
    /// range), the marked position overlapping the element's.
    #[test]
    fn func_8007C074(c in step()) {
        // The direction and position would overlap the kind and the time.
        prop_assume!(c.over.is_none() || c.kind != 0x66);
        let mut s = put_step(&c);
        let e = P + 0x200;
        // Written last: an overlapping direction may cover them.
        wr(&mut s, e + 0xC, c.flags);
        wr(&mut s, e + 8, c.kind);
        wf(&mut s, e + 0x10, c.time);
        step_check(&s)?;
    }
}

fn still(kind: u32) -> Step {
    Step { seed: 3, kind, flags: 1, time: 0.5, given: [true; 4], at: [1.0, 2.0, 3.0], dir: [0.5, -1.0, 0.25], over: None }
}

/// Every kind's marker and height; the glow at the ends of its range, and
/// 0 for a time so far back that the conversion overflows (the host's; NOTES,
/// "Floats in ports").
#[test]
fn func_8007C074_markers() {
    for kind in MARKED {
        let after = step_check(&put_step(&still(kind))).unwrap();
        let n = node(marker(kind).unwrap());
        let want = if kind == 0x66 { [7.0, -10.0, 6.0] } else { [1.0, 2.0, 23.0] };
        assert_eq!([0x40, 0x44, 0x48].map(|o| rf(&after, n + o)), want, "{kind:#x}");
    }
    for (time, glow) in [(0.0f32, 255u8), (2.0, 0), (1.0, 127), (2.5, 0), (-2.0, 0xFE), (f32::NEG_INFINITY, 0), (-2.0e7, 0)] {
        let after = step_check(&put_step(&Step { time, ..still(0x64) })).unwrap();
        let got = (word(&after, Q + 0x24) >> 16) as u8;
        assert_eq!(got, glow, "{time}");
    }
    // At 2.0 without a marked position: the subtraction's registers stay.
    step_check(&put_step(&Step { time: 2.0, given: [true, true, true, false], ..still(0x64) })).unwrap();
}

/// The glow's byte over the kind's low byte: the kind is read again before
/// the move along the direction, so 0x66 may stop or start being it.
#[test]
fn func_8007C074_kind_again() {
    for (kind, time, moved) in [(0x66, 0.5f32, false), (0x64, 1.196, true), (0x66, 1.196, true)] {
        let mut s = put_step(&still(kind));
        let e = P + 0x200;
        wf(&mut s, e + 0x10, time);
        wr(&mut s, e + 0x54, e + 0xB - 0x25);
        let after = step_check(&s).unwrap();
        assert_eq!(rf(&after, e + 0x24) != 1.0, moved, "{kind:#x} {time}: {:#x}", word(&after, e + 8));
    }
}
