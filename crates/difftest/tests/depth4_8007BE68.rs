//! An active trigger's end by its kind (func_8007BE68), game::misc.
//! Recompiled C vs Rust with the callees as C. The model replays the
//! callees' C on a copy of the state in the same order with the same
//! arguments (and the s register the port holds), adding the function's own
//! loads and stores; whole RDRAM (and the registers `compare` checks) is
//! compared. The triggers' lists, nodes and pools are those of
//! depth3_80077C94.rs.

// Tests are named after the functions (func_8007BE68), capitals included.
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


// ---- pools: "Toss" (id 0x546F7373) and "cMan" (0x634D616E) ----

const TOSS: u32 = 0x546F_7373;
const CMAN: u32 = 0x634D_616E;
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

// ---- func_8007BE68 ----

const RECORD: u32 = 0x8030_9800;
const TREE: u32 = 0x8033_0000;
const BOX: u32 = 0x8033_0800;

/// The kinds tested, in the C's order, and what is done for each.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Act {
    /// Ended once a list has an object stopped.
    Done(u32),
    Shake,
    Move(u32),
}

const KINDS: [(u32, Act); 12] = [
    (0x64, Act::Done(0)),
    (0x66, Act::Done(0)),
    (0x69, Act::Shake),
    (0x6C, Act::Done(2)),
    (0xC9, Act::Done(0)),
    (0xCA, Act::Done(1)),
    (0xD4, Act::Done(0)),
    (0xD5, Act::Move(3)),
    (0x132, Act::Move(1)),
    (0x138, Act::Shake),
    (0x13A, Act::Done(0)),
    (0x1F5, Act::Done(5)),
];

/// The state after, and the acts done (`Done` only if it was).
fn trigger_model(s: &State) -> (State, Vec<Act>) {
    let mut w = s.clone();
    saves(&mut w, s, 0x20, &[(0x1C, RA), (0x18, S0)]);
    let t = s.ctx.gpr[A0] as u32;
    w.ctx.gpr[S0] = sext(t);
    let mut acts = vec![];
    if word(s, t + 0xC) & 1 == 0 {
        return (w, acts);
    }
    let dt = f64::from_bits(u64::from(word(s, misc::FRAME_TIME)) << 32 | u64::from(word(s, misc::FRAME_TIME + 4)));
    for off in [0x10, 0x14] {
        let x = (f64::from(rf(&w, t + off)) + dt) as f32;
        wf(&mut w, t + off, x);
    }
    for (kind, act) in KINDS {
        if word(&w, t + 8) != kind {
            continue;
        }
        match act {
            Act::Done(i) => {
                if call_c(&mut w, 0x20, &[(A0, u64::from(i))], imports::func_8007B7BC) == 0 {
                    continue;
                }
                call_c(&mut w, 0x20, &[(A0, sext(t))], imports::func_8007B828);
            }
            Act::Shake => {
                call_c(&mut w, 0x20, &[(A0, sext(t))], imports::func_8007BDF4);
            }
            Act::Move(i) => {
                call_c(&mut w, 0x20, &[(A0, sext(t)), (A1, u64::from(i))], imports::func_8007BBEC);
            }
        }
        acts.push(act);
    }
    (w, acts)
}

#[derive(Clone, Debug)]
struct Trigger {
    seed: u64,
    pools: Pools,
    lists: Lists,
    table: Table,
    kind: u32,
    flags: u32,
    clocks: [f32; 2],
    dt: f64,
    shown: bool,
    /// The box of the trigger's node, if it has one.
    size: Option<[f32; 6]>,
    /// The record laid over the trigger's own kind (`[t + 0x4C] = t - 0x1C`),
    /// so that ending it sets the kind's bit 0.
    over: bool,
}

fn trigger() -> BoxedStrategy<Trigger> {
    let kind = prop_oneof![
        8 => (0usize..12).prop_map(|k| KINDS[k].0),
        1 => (0usize..12, prop_oneof![Just(1u32), Just(u32::MAX), Just(0x100), Just(0x8000_0000)]).prop_map(|(k, d)| KINDS[k].0.wrapping_add(d)),
        1 => any::<u32>(),
    ];
    let flags = prop_oneof![6 => any::<u32>().prop_map(|v| v | 1), 1 => any::<u32>().prop_map(|v| v & !1)];
    let clock = || prop_oneof![4 => 0.0f32..6.0, 1 => Just(1.5f32), 1 => Just(4.0f32), 1 => Just(0.0f32)];
    (
        (any::<u64>(), pools(), lists(), table()),
        (kind, flags, clock(), clock(), prop_oneof![4 => 0.0f64..0.1, 1 => Just(0.0f64)]),
        (any::<bool>(), prop::option::weighted(0.8, prop::array::uniform6(-1.0e3f32..1.0e3)), prop::bool::weighted(0.2)),
    )
        .prop_map(|((seed, pools, lists, table), (kind, flags, a, b, dt), (shown, size, over))| {
            // (The word func_8007BBEC would take for its node is the freed
            // trigger's own flags there: too early for it to look.)
            let a = if over && flags & 4 == 0 { a.min(1.375) } else { a };
            Trigger { seed, pools, lists, table, kind, flags, clocks: [a, b], dt, shown, size, over }
        })
        .boxed()
}

fn trigger_check(c: &Trigger) -> Result<(State, Vec<Act>), TestCaseError> {
    let mut s = state(c.seed);
    registry(&mut s, c.seed, c.pools.callbacks, c.pools.flagged);
    put_lists(&mut s, c.seed, &c.lists);
    // func_8007BBEC needs its node on the way to a box's centre.
    put_table(&mut s, c.seed, &c.table, c.flags & 4 == 0);
    s.randomise_memory(c.seed ^ 0x800, RECORD, 0x40);
    s.randomise_memory(c.seed ^ 0x7EE, TREE, 0x100);
    wr(&mut s, RECORD + 0x20, TREE);
    match c.size {
        Some(b) => {
            wr(&mut s, TREE, 0x3064);
            wr(&mut s, TREE + 0x14, 1);
            wr(&mut s, TREE + 0x18, TREE + 0x80);
            wr(&mut s, TREE + 0x80, BOX);
            for (k, x) in [1.0f32, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0].into_iter().enumerate() {
                wf(&mut s, TREE + 0x1C + 4 * k as u32, x);
            }
            for (k, x) in b.into_iter().enumerate() {
                wf(&mut s, BOX + 8 + 4 * k as u32, x);
            }
        }
        None => wr(&mut s, TREE, 0x1234),
    }
    let t = elem(0, c.pools.idx);
    wr(&mut s, t + 8, c.kind);
    wr(&mut s, t + 0xC, c.flags);
    wf(&mut s, t + 0x10, c.clocks[0]);
    wf(&mut s, t + 0x14, c.clocks[1]);
    wr(&mut s, t + 0x48, if c.shown { node(3) } else { 0 });
    if c.over {
        wr(&mut s, t + 4, 0);
    }
    wr(&mut s, t + 0x4C, if c.over { t - 0x1C } else { RECORD });
    s.rdram.mem().write_f64(misc::FRAME_TIME, c.dt);
    s.ctx.gpr[A0] = sext(t);
    let (want, acts) = trigger_model(&s);
    let after = run("func_8007BE68", misc::func_8007BE68, &s)?;
    same_memory(&after, &want)?;
    Ok((after, acts))
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1024))]

    /// Every kind and near misses, active or not, the lists' objects running
    /// or stopped, the clocks around the callees' limits, a kind that changes
    /// on the way.
    #[test]
    fn func_8007BE68(c in trigger()) {
        trigger_check(&c)?;
    }
}

/// Each kind with every list stopped does its own act; with every list
/// running only the kinds without one act. Ending 0xD4 with the record over
/// the kind makes it 0xD5, which acts at once.
#[test]
fn func_8007BE68_kinds() {
    let objects = |running: bool| Lists {
        lists: std::array::from_fn(|k| vec![k as u8 % 6]),
        flags: [if running { 0x1000_0000 } else { 0 }; 6],
        ends: [(60.0, 1.0); 6],
        keys: vec![0.0, 60.0],
    };
    let base = Trigger {
        seed: 10,
        pools: Pools { flagged: [[false; 4]; 2], callbacks: [0; 2], idx: 1 },
        lists: objects(false),
        table: Table { nodes: std::array::from_fn(|_| Node { ty: 1, kids: vec![] }), present: [true; 8] },
        kind: 0,
        flags: 1,
        clocks: [1.0, 2.0],
        dt: 0.5,
        shown: false,
        size: Some([1.0; 6]),
        over: false,
    };
    for (kind, act) in KINDS {
        let (after, acts) = trigger_check(&Trigger { kind, ..base.clone() }).unwrap();
        assert_eq!(acts, [act], "{kind:#X}");
        let t = elem(0, 1);
        assert_eq!((rf(&after, t + 0x10), rf(&after, t + 0x14)), (1.5, 2.5));
        // Only one list stopped.
        for i in 0..8 {
            let mut lists = objects(true);
            lists.lists[i] = vec![5];
            lists.lists[5] = if i == 5 { vec![5] } else { vec![4] };
            lists.flags[5] = 0;
            let (_, acts) = trigger_check(&Trigger { kind, lists, ..base.clone() }).unwrap();
            let on = !matches!(act, Act::Done(l) if l as usize != i);
            assert_eq!(acts.len(), usize::from(on), "{kind:#X} {i}");
        }
        let (_, acts) = trigger_check(&Trigger { kind, flags: !1, ..base.clone() }).unwrap();
        assert_eq!(acts, []);
    }
    let (_, acts) = trigger_check(&Trigger { kind: 0xD4, over: true, ..base.clone() }).unwrap();
    assert_eq!(acts, [Act::Done(0), Act::Move(3)]);
}
