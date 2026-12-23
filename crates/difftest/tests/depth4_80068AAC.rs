//! A pod's engine heat and its fire (func_80068AAC), its air brakes and
//! flaps (func_800745AC), its parts spinning out of control
//! (func_800747E4), game::misc. Recompiled C vs Rust with the callees as C.
//! The models replay the callees' C on a copy of the state in the same
//! order with the same arguments (and the s registers the port holds),
//! adding the functions' own loads and stores; whole RDRAM (and the
//! registers `compare` checks) is compared.

// Tests are named after the functions (func_80068AAC), capitals included.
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
/// it: the callees read constants and tables from there.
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

fn put3(s: &mut State, a: u32, v: [f32; 3]) {
    for (k, x) in v.into_iter().enumerate() {
        wf(s, a + 4 * k as u32, x);
    }
}

fn bits(x: f32) -> u64 {
    sext(x.to_bits())
}

const SEEDED: u32 = 0x800A_6770;
const RSTATE: u32 = 0x8012_0C30;

fn wb(s: &mut State, a: u32, v: u8) {
    s.rdram.mem().write_u8(a, v);
}

fn random(w: &mut State, frame: u32) -> f32 {
    call_c(w, frame, &[], imports::func_80082BE0);
    w.ctx.gpr[V0] as u32 as i32 as f32 / 2_147_483_648.0
}

/// The random number generator's state from which the `n`th number is `v`.
fn state_before(v: u32, n: u32) -> u32 {
    const BY: u32 = 0x41C6_4E6D;
    let inverse = (0..5).fold(BY, |x, _| x.wrapping_mul(2u32.wrapping_sub(BY.wrapping_mul(x))));
    (0..n).fold(v, |x, _| x.wrapping_sub(0x3039).wrapping_mul(inverse))
}

fn unit() -> BoxedStrategy<f32> {
    prop_oneof![4 => -1.0f32..1.0, 1 => Just(1.0f32), 1 => Just(-0.5f32), 1 => Just(-0.0f32)].boxed()
}

fn dt() -> BoxedStrategy<f64> {
    prop_oneof![4 => 0.0f64..0.1, 1 => Just(0.0f64), 1 => 0.1f64..3.0].boxed()
}

const POD: u32 = 0x8030_0000;

// ---- the flash's node, objects and pools (func_80075648's) ----

const FLASH_M: u32 = 0x8011_C7A0;
const FLASH_L: u32 = 0x8011_C7A4;
const LIST: u32 = 0x8032_4000;
const OBJS: u32 = 0x8032_6000;
const KEYS: u32 = 0x8032_5000;
const REC344: u32 = 0x8031_1000;
const TREE_A: u32 = 0x8034_0000;
const TREE_B: u32 = 0x8036_0000;
const N_AT: u32 = 0x8011_C8D8;
const C_AT: u32 = 0x8011_C8DC;
const MLIST: u32 = 0x8011_C8B0;
const TEST: u32 = 0x5465_7374;
const POOL_LIST: u32 = 0x8038_0000;
const POOL_DESCS: u32 = 0x8038_0100;
const POOL_ELEMS: u32 = 0x8038_1000;
/// func_8005F31C, a verified callback: `[elem + 0x14] += 1`, `[elem + 0x18]
/// = arg` (see indirect.rs).
const MARK: u32 = 0x8005_F31C;

/// Animation objects for `L` (at least two sorted keys each).
#[derive(Clone, Debug)]
struct Objs {
    n: usize,
    keys: Vec<f32>,
    flags: Vec<u32>,
    /// `[o + 0x108]`, `[o + 0x114]` (end and time) of each object.
    ends: Vec<(f32, f32)>,
}

fn objs() -> BoxedStrategy<Objs> {
    (
        0usize..4,
        prop::collection::vec(prop_oneof![-30.0f32..60.0, Just(0.0f32), Just(-0.0f32)], 2..6),
        prop::collection::vec(any::<u32>(), 3),
        prop::collection::vec((-60.0f32..60.0, -60.0f32..60.0), 3),
    )
        .prop_map(|(n, mut keys, flags, ends)| {
            keys.sort_by(|p, q| p.partial_cmp(q).unwrap());
            Objs { n, keys, flags, ends }
        })
        .boxed()
}

fn write_objs(s: &mut State, st: &Objs) {
    for i in 0..st.n {
        let o = OBJS + 0x200 * i as u32;
        wr(s, LIST + 4 * i as u32, o);
        wr(s, o + 0x100, st.flags[i]);
        wr(s, o + 0x104, st.keys.len() as u32);
        wf(s, o + 0x108, st.ends[i].0);
        wf(s, o + 0x114, st.ends[i].1);
        wr(s, o + 0x11C, KEYS);
    }
    wr(s, LIST + 4 * st.n as u32, 0);
    for (j, k) in st.keys.iter().enumerate() {
        wf(s, KEYS + 4 * j as u32, *k);
    }
}

/// A tree: node `i` at `base + 0x100 i` with its child list at `+0x80`;
/// `kind` 0 is a material node (type 0x3064: its children are records
/// whose first word is a material or 0), 1 a group (bit 14: children are
/// nodes), 2 neither. Records at `base + 0x8000`, materials (with their
/// id at `+8`) at `base + 0xC000` (as in depth2_80073470.rs).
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

/// The pool registry: one pool with id `id` (TEST or another) of four
/// elements, its callback MARK or none, elements flagged (bit 8 of `+6`)
/// by `flagged`.
fn registry(s: &mut State, seed: u64, id: u32, callback: u32, flagged: [bool; 4]) {
    s.randomise_memory(seed ^ 2, POOL_LIST, 0x200);
    s.randomise_memory(seed ^ 3, POOL_ELEMS, 0x400);
    let mut m = s.rdram.mem();
    m.write_u32(0x800A_2170, POOL_LIST);
    m.write_u32(POOL_LIST, POOL_DESCS);
    m.write_u32(POOL_LIST + 4, 0);
    m.write_u32(POOL_DESCS, id);
    m.write_u32(POOL_DESCS + 8, 4);
    m.write_u32(POOL_DESCS + 0xC, 0x100);
    m.write_u32(POOL_DESCS + 0x10, POOL_ELEMS);
    m.write_u32(POOL_DESCS + 0x24, callback);
    for i in 0..4u32 {
        let e = POOL_ELEMS + 0x100 * i;
        m.write_u32(e, id);
        let h = m.read_u16(e + 6);
        m.write_u16(e + 6, if flagged[i as usize] { h | 0x100 } else { h & !0x100 });
    }
}

// ---- func_80068AAC: the engine's heat ----

#[derive(Clone, Debug)]
struct Heat {
    seed: u64,
    /// `[o + 0x60]`, `[o + 0x64]`.
    flags: [u32; 2],
    /// `[o + 0x8C]`, `[o + 0x90]`, `[o + 0x208]`, `[o + 0x218]`.
    x: [f32; 4],
    dt: f64,
    parts: [u32; 8],
    objs: Objs,
    trees: (Tree, Tree),
    /// The flash's node, its list, the record at `[o + 0x344]`.
    there: [bool; 3],
    pool: (bool, bool, [bool; 4]),
    random: (bool, u32),
}

fn heat() -> BoxedStrategy<Heat> {
    let few = |bit: u32| (any::<u32>(), any::<bool>()).prop_map(move |(v, on)| if on { v | bit } else { v & !bit });
    let tilt = prop_oneof![3 => -1.5f32..1.5, 1 => Just(0.5f32), 1 => Just(-0.5f32)];
    let h = prop_oneof![3 => -1.0f32..1.0, 2 => 0.0f32..100.0, 1 => 99.0f32..101.0, 1 => Just(0.0f32), 1 => Just(100.0f32)];
    let rate = || prop_oneof![4 => 0.0f32..50.0, 1 => Just(0.0f32), 1 => -50.0f32..0.0];
    (
        (any::<u64>(), few(1 << 23), few(1 << 18), dt()),
        (rate(), rate(), tilt, h).prop_map(|(a, b, c, d)| [a, b, c, d]),
        prop::array::uniform8(any::<u32>()),
        (objs(), (tree_strategy(), tree_strategy()), prop::array::uniform3(prop::bool::weighted(0.8))),
        ((any::<bool>(), prop::bool::weighted(0.8), prop::array::uniform4(any::<bool>())), (prop::bool::weighted(0.8), any::<u32>())),
    )
        .prop_map(|((seed, a, b, dt), x, parts, (objs, trees, there), (pool, random))| Heat { seed, flags: [a, b], x, dt, parts, objs, trees, there, pool, random })
        .boxed()
}

fn put_heat(c: &Heat) -> State {
    let mut s = state(c.seed);
    s.randomise_memory(c.seed ^ 0x8AAC, POD, 0x1000);
    s.randomise_memory(c.seed ^ 0x8AAD, SP_AT - 0x300, 0x340);
    s.randomise_memory(c.seed ^ 0x8AAE, MLIST, 0x28);
    for (off, x) in [0x8C, 0x90, 0x208, 0x218].into_iter().zip(c.x) {
        wf(&mut s, POD + off, x);
    }
    wr(&mut s, POD + 0x60, c.flags[0]);
    wr(&mut s, POD + 0x64, c.flags[1]);
    for (k, v) in c.parts.into_iter().enumerate() {
        wr(&mut s, POD + 0x2A0 + 4 * k as u32, v);
    }
    write_objs(&mut s, &c.objs);
    tree(&mut s, TREE_A, &c.trees.0);
    tree(&mut s, TREE_B, &c.trees.1);
    wr(&mut s, FLASH_M, if c.there[0] { TREE_A } else { 0 });
    wr(&mut s, FLASH_L, if c.there[1] { LIST } else { 0 });
    wr(&mut s, N_AT, 7);
    wr(&mut s, C_AT, 5);
    wr(&mut s, POD + 0x344, if c.there[2] { REC344 } else { 0 });
    wr(&mut s, REC344 + 4, TREE_B);
    wr(&mut s, POD + 0x348, TREE_B);
    registry(&mut s, c.seed, if c.pool.0 { TEST } else { TEST + 1 }, if c.pool.1 { MARK } else { 0 }, c.pool.2);
    s.rdram.mem().write_f64(misc::FRAME_TIME, c.dt);
    wb(&mut s, SEEDED, u8::from(c.random.0));
    wr(&mut s, RSTATE, c.random.1);
    s.ctx.gpr[A0] = sext(POD);
    s
}

/// The state after, and the part that caught fire with whether it flashed.
fn heat_model(s: &State) -> (State, Option<(i32, bool)>) {
    let fr = SP_AT - 0x38;
    let mut w = s.clone();
    saves(&mut w, s, 0x38, &[(0x14, RA)]);
    let o = s.ctx.gpr[A0] as u32;
    let dt = double(s, misc::FRAME_TIME) as f32;
    let h = rf(s, o + 0x218);
    let mut side = 0;
    let mut h = if word(s, o + 0x64) & 1 << 18 != 0 {
        let tilt = rf(s, o + 0x208);
        side = if tilt < -0.5 { -1 } else { i32::from(tilt > 0.5) };
        h - 20.0 * dt
    } else if word(s, o + 0x60) & 1 << 23 != 0 {
        h - rf(s, o + 0x8C) * dt
    } else {
        h + rf(s, o + 0x90) * dt
    };
    if h >= 100.0 {
        h = 100.0;
    }
    let mut fire = None;
    if h <= 0.0 {
        wf(&mut w, o + 0x218, 0.0);
        wr(&mut w, SP_AT, o);
        let r = random(&mut w, 0x38);
        let i = match side {
            -1 => (r * 3.0) as i32,
            0 => (r * 6.0) as i32,
            _ => (r * 3.0) as i32 + 3,
        };
        let part = o + 4 * i as u32;
        let new = word(&w, part + 0x2A0) & 8 == 0;
        if new {
            wr(&mut w, fr + 0x20, part);
            put3(&mut w, fr + 0x2C, [0.0; 3]);
            call_c(&mut w, 0x38, &[(A0, sext(o)), (A1, (2 - i64::from(i) / 3) as u64), (A2, sext(fr + 0x2C)), (A3, bits(0.1))], imports::func_80075648);
        }
        let v = word(&w, part + 0x2A0);
        wr(&mut w, part + 0x2A0, v | 8);
        let v = word(&w, o + 0x60);
        wr(&mut w, o + 0x60, v & !(1 << 23));
        fire = Some((i, new));
    } else {
        wf(&mut w, o + 0x218, h);
    }
    (w, fire)
}

fn heat_check(c: &Heat) -> Result<(State, Option<(i32, bool)>), TestCaseError> {
    let s = put_heat(c);
    let _count = hw::install_count(vec![c.random.1 ^ 0x77]);
    let (want, fire) = heat_model(&s);
    let after = run("func_80068AAC", misc::func_80068AAC, &s)?;
    same_memory(&after, &want)?;
    Ok((after, fire))
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(768))]

    /// Boosting with any tilt, cooling and recovering, around both ends; any
    /// part burning already, the flash there or not.
    #[test]
    fn func_80068AAC(c in heat()) {
        heat_check(&c)?;
    }
}

/// The part by the side and the random number, the highest one giving a
/// seventh part (or the first of the other side); the ends and the sides'
/// limits.
#[test]
fn func_80068AAC_parts() {
    let base = Heat {
        seed: 4,
        flags: [1 << 23, 1 << 18],
        x: [3.0, 5.0, 0.0, 0.125],
        dt: 0.5,
        parts: [0; 8],
        objs: Objs { n: 0, keys: vec![0.0, 1.0], flags: vec![], ends: vec![] },
        trees: (vec![(2, 0, vec![])], vec![(2, 0, vec![])]),
        there: [true, true, true],
        pool: (false, false, [false; 4]),
        random: (true, 0),
    };
    let third = |k: u32| (k as f64 * 2f64.powi(31) / 3.0) as u32;
    let sixth = |k: u32| (k as f64 * 2f64.powi(31) / 6.0) as u32;
    const TOP: u32 = 0x7FFF_FFFF;
    for (tilt, v, part) in [
        (-0.51f32, 0u32, 0),
        (-0.51, third(1) - 1000, 0),
        (-0.51, third(1) + 1000, 1),
        (-0.51, third(2) + 1000, 2),
        (-0.51, TOP, 3),
        (0.51, 0, 3),
        (0.51, third(2) + 1000, 5),
        (0.51, TOP, 6),
        (-0.5, sixth(1) + 1000, 1),
        (0.5, sixth(4) + 1000, 4),
        (0.0, sixth(5) + 1000, 5),
        (0.0, 0x7FFF_FF00, 5),
        (0.0, TOP, 6),
    ] {
        for burning in [false, true] {
            let mut c = Heat { random: (true, state_before(v, 1)), ..base.clone() };
            c.x[2] = tilt;
            c.parts[part as usize] = if burning { 0xF } else { !8 };
            let (after, fire) = heat_check(&c).unwrap();
            assert_eq!(fire, Some((part, !burning)), "{tilt} {v:#X}");
            assert_eq!(word(&after, POD + 0x2A0 + 4 * part as u32) & 8, 8);
            assert_eq!(word(&after, POD + 0x60), 0);
        }
    }
    // The heat after: 1/2 a second of each way, and the ends (the way down to
    // exactly 0 burns, up to exactly 100 stays).
    for (flags, h, after_h, burns) in [
        ([0u32, 1u32 << 18], 10.5f32, 0.5f32, false),
        ([0, 1 << 18], 10.0, 0.0, true),
        ([1 << 23, 1 << 18], 12.0, 2.0, false),
        ([1 << 23, 0], 2.0, 0.5, false),
        ([1 << 23, 0], 1.5, 0.0, true),
        ([1 << 23, 0], 200.0, 100.0, false),
        ([0, 0], 1.0, 3.5, false),
        ([!(1 << 23), !(1 << 18)], 97.5, 100.0, false),
        ([0, 0], 98.0, 100.0, false),
        ([0, 0], -2.5, 0.0, true),
    ] {
        let mut c = Heat { flags, ..base.clone() };
        c.x[3] = h;
        let (after, fire) = heat_check(&c).unwrap();
        assert_eq!((rf(&after, POD + 0x218).to_bits(), fire.is_some()), (after_h.to_bits(), burns), "{flags:X?} {h}");
    }
}

// ---- func_800745AC: the air brakes and the flaps ----

const NODES: u32 = 0x8030_8000;
const RECORD: u32 = 0x8030_9000;
const FLAP: [u32; 3] = [0x800A_D97C, 0x800A_D980, 0x800A_D984];

fn flaps_model(s: &State) -> (State, [f32; 2]) {
    let fr = SP_AT - 0x50;
    let mut w = s.clone();
    saves(&mut w, s, 0x50, &[(0x24, RA), (0x20, S0)]);
    let o = s.ctx.gpr[A0] as u32;
    w.ctx.gpr[S0] = sext(o);
    let push = rf(s, o + 0x2FC);
    let to = if push < 0.0 && !(rf(s, o + 0x1A0) < 100.0) { push * -15.0 } else { 0.0 };
    let old = rf(s, o + 0x19B8);
    let x = (to - old) * rf(s, FLAP[0]) + old;
    wf(&mut w, o + 0x19B8, x);
    let lean = rf(s, o + 0x204) / 45.0;
    let part = |p: f32| match p {
        _ if p < 0.0 || p > 2.0 => 0.0,
        _ if p > 1.0 => 2.0 - p,
        _ => p,
    };
    let p = [part(lean), part(-lean)];
    for k in 0..2u32 {
        if word(&w, word(&w, o + 0x344) + 4 + 4 * k) == 0 {
            continue;
        }
        let mat = o + 0x390 + 0x40 * k;
        wr(&mut w, fr + 0x14, mat);
        wr(&mut w, fr + 0x28, mat - 0x350);
        wf(&mut w, fr + 0x10, 0.0);
        let up = x * rf(&w, FLAP[1 + k as usize]);
        if k == 0 {
            wf(&mut w, fr + 0x48, x);
            wf(&mut w, fr + 0x30, p[1]);
        } else {
            wf(&mut w, fr + 0x2C, up);
        }
        let angle = (p[k as usize] * 0.5 + 1.0) * x;
        call_c(&mut w, 0x50, &[(A0, sext(mat)), (A1, bits(angle)), (A2, bits(1.0)), (A3, bits(0.0))], imports::func_80017824);
        let z = rf(&w, mat + 0x38) + up;
        wf(&mut w, mat + 0x38, z);
    }
    (w, p)
}

#[derive(Clone, Debug)]
struct Flaps {
    seed: u64,
    /// `[o + 0x1A0]`, `[o + 0x204]`, `[o + 0x2FC]`, `[o + 0x19B8]`.
    x: [f32; 4],
    there: [bool; 2],
    mats: [f32; 32],
    k: Option<[f32; 3]>,
}

fn flaps() -> BoxedStrategy<Flaps> {
    let lean = prop_oneof![4 => -100.0f32..100.0, 1 => prop::sample::select(vec![0.0f32, -0.0, 45.0, -45.0, 90.0, -90.0])];
    let speed = prop_oneof![2 => 0.0f32..100.0, 4 => 100.0f32..700.0, 1 => Just(100.0f32)];
    let push = prop_oneof![4 => -2.0f32..0.0, 1 => 0.0f32..2.0, 1 => Just(0.0f32), 1 => Just(-0.0f32)];
    (
        any::<u64>(),
        (speed, lean, push, -40.0f32..40.0).prop_map(|(a, b, c, d)| [a, b, c, d]),
        prop::array::uniform2(prop::bool::weighted(0.8)),
        prop::array::uniform32(unit()),
        prop::option::of(prop::array::uniform3(-2.0f32..2.0)),
    )
        .prop_map(|(seed, x, there, mats, k)| Flaps { seed, x, there, mats, k })
        .boxed()
}

fn flaps_check(c: &Flaps) -> Result<(State, [f32; 2]), TestCaseError> {
    let mut s = state(c.seed);
    s.randomise_memory(c.seed ^ 0x45AC, POD, 0x2000);
    s.randomise_memory(c.seed ^ 0x45AD, SP_AT - 0x200, 0x200);
    s.randomise_memory(c.seed ^ 0x45AE, RECORD, 0x40);
    for (off, x) in [0x1A0, 0x204, 0x2FC, 0x19B8].into_iter().zip(c.x) {
        wf(&mut s, POD + off, x);
    }
    for (k, x) in c.mats.into_iter().enumerate() {
        wf(&mut s, POD + 0x390 + 4 * k as u32, x);
    }
    wr(&mut s, POD + 0x344, RECORD);
    for (k, on) in c.there.into_iter().enumerate() {
        wr(&mut s, RECORD + 4 + 4 * k as u32, if on { NODES } else { 0 });
    }
    if let Some(k) = c.k {
        for (a, x) in FLAP.into_iter().zip(k) {
            wf(&mut s, a, x);
        }
    }
    s.ctx.gpr[A0] = sext(POD);
    let (want, p) = flaps_model(&s);
    let after = run("func_800745AC", misc::func_800745AC, &s)?;
    same_memory(&after, &want)?;
    Ok((after, p))
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1024))]

    /// Any push, speed and lean, either flap there or not, the ROM's rates or
    /// others.
    #[test]
    fn func_800745AC(c in flaps()) {
        flaps_check(&c)?;
    }
}

/// The lean's part for each flap by hand; the angle's way at the speed's
/// limit.
#[test]
fn func_800745AC_leans() {
    let base = Flaps { seed: 5, x: [100.0, 0.0, -1.0, 5.0], there: [true, true], mats: [0.5; 32], k: Some([0.5, 1.0, 2.0]) };
    for (lean, p) in [
        (0.0f32, [0.0f32, -0.0]),
        (22.5, [0.5, 0.0]),
        (45.0, [1.0, 0.0]),
        (67.5, [0.5, 0.0]),
        (90.0, [0.0, 0.0]),
        (91.0, [0.0, 0.0]),
        (-22.5, [0.0, 0.5]),
        (-45.0, [0.0, 1.0]),
        (-67.5, [0.0, 0.5]),
        (-90.0, [0.0, 0.0]),
        (-300.0, [0.0, 0.0]),
    ] {
        let mut c = base.clone();
        c.x[1] = lean;
        let (_, seen) = flaps_check(&c).unwrap();
        assert_eq!(seen.map(f32::to_bits), p.map(f32::to_bits), "{lean}");
    }
    for (speed, push, x) in [(100.0f32, -1.0f32, 10.0f32), (100.0f32.next_down(), -1.0, 2.5), (100.0, 0.0, 2.5), (100.0, -0.0, 2.5), (100.0, 1.0, 2.5)] {
        let mut c = base.clone();
        (c.x[0], c.x[2]) = (speed, push);
        let (after, _) = flaps_check(&c).unwrap();
        assert_eq!(rf(&after, POD + 0x19B8), x, "{speed} {push}");
    }
}

/// No push from an angle of 0, neither flap there: a register keeps whether
/// the step was 0 or -0.
#[test]
fn func_800745AC_still() {
    for push in [0.0f32, -0.0] {
        flaps_check(&Flaps { seed: 5, x: [200.0, 45.0, push, 0.0], there: [false; 2], mats: [0.5; 32], k: None }).unwrap();
    }
}

// ---- func_800747E4: parts spinning ----

const SPIN: [u32; 2] = [0x800A_D988, 0x800A_D990];

fn double(s: &State, a: u32) -> f64 {
    f64::from_bits(u64::from(word(s, a)) << 32 | u64::from(word(s, a + 4)))
}

/// One turn: the matrix at `mat` about the axis built at `sp + axis` with the
/// components `x`, 1, 0, by `angle`; given to the node.
fn turn(w: &mut State, mat: u32, axis: u32, x: f32, angle: f32) {
    let fr = SP_AT - 0xB0;
    let at = |k: u32| sext(fr + k);
    call_c(w, 0xB0, &[(A0, at(0x4C)), (A1, sext(mat))], imports::func_800156DC);
    call_c(w, 0xB0, &[(A0, at(axis)), (A1, at(0x5C)), (A2, 0), (A3, at(0x4C))], imports::func_800155EC);
    call_c(w, 0xB0, &[(A0, at(axis)), (A1, at(0x5C))], imports::func_80015288);
    call_c(w, 0xB0, &[(A0, at(axis)), (A1, bits(x)), (A2, bits(1.0)), (A3, 0)], imports::func_80015268);
    call_c(w, 0xB0, &[(A0, at(axis))], imports::func_800154D0);
    call_c(w, 0xB0, &[(A0, at(0x8C)), (A1, sext(mat + 0x30))], imports::func_80015288);
    wr(w, fr + 0x14, mat);
    let v = [0, 4, 8].map(|k| word(w, fr + axis + k));
    wr(w, fr + 0x10, v[2]);
    call_c(w, 0xB0, &[(A0, sext(mat)), (A1, bits(angle)), (A2, sext(v[0])), (A3, sext(v[1]))], imports::func_80017824);
    call_c(w, 0xB0, &[(A0, sext(mat + 0x30)), (A1, at(0x8C))], imports::func_80015288);
}

fn spin_model(s: &State) -> (State, Option<f32>) {
    let fr = SP_AT - 0xB0;
    let mut w = s.clone();
    saves(&mut w, s, 0xB0, &[(0x24, RA), (0x20, S0)]);
    let o = s.ctx.gpr[A0] as u32;
    w.ctx.gpr[S0] = sext(o);
    let flags = word(s, o + 0x64);
    if word(s, o + 0x60) & 0x20 == 0 && flags & 1 << 26 == 0 {
        return (w, None);
    }
    let d = if flags & 0x8000 != 0 {
        -1.0f32
    } else if flags & 0x1_0000 != 0 {
        1.0
    } else {
        for off in [0x340, 0x33C, 0x338] {
            wf(&mut w, o + off, 0.0);
        }
        return (w, Some(0.0));
    };
    let dt = double(s, misc::FRAME_TIME);
    let v = (f64::from(rf(s, o + 0x340)) + dt * 0.5) as f32;
    let v = if v > 1.0 { 1.0 } else { v };
    wf(&mut w, o + 0x340, v);
    let angle = |s: &State, a: u32, k: u32| (f64::from(rf(s, a)) + f64::from(d) * double(s, k) * f64::from(v) * dt) as f32;
    let node = |w: &mut State, k: u32, mat: u32| {
        let n = word(w, word(w, o + 0x344) + 4 * k);
        if n != 0 {
            call_c(w, 0xB0, &[(A0, sext(n)), (A1, sext(mat))], imports::func_80017BA8);
        }
    };
    let i = if d > 0.0 { 1 } else { 2 };
    wr(&mut w, fr + 0x48, i);
    let a = angle(s, o + 0x338, SPIN[0]);
    wf(&mut w, o + 0x338, a);
    w.rdram.mem().write_f64(fr + 0x30, f64::from(d));
    let mat = o + 0x350 + 0x40 * i;
    wr(&mut w, fr + 0x28, mat);
    wr(&mut w, fr + 0x2C, mat - 0x350);
    wr(&mut w, fr + 0x3C, mat + 0x30);
    turn(&mut w, mat, 0xA4, 0.0, a);
    node(&mut w, i, mat);
    let b = angle(&w, o + 0x33C, SPIN[1]);
    wf(&mut w, o + 0x33C, b);
    let mat = o + 0x490;
    turn(&mut w, mat, 0x98, (f64::from(d) * 0.5) as f32, b);
    wr(&mut w, fr + 0x28, mat + 0x30);
    wr(&mut w, fr + 0x3C, mat - 0x350);
    wr(&mut w, fr + 0x2C, mat);
    node(&mut w, 5, mat);
    (w, Some(d))
}

#[derive(Clone, Debug)]
struct Spin {
    seed: u64,
    flags: [u32; 2],
    /// `[o + 0x338]`, `[o + 0x33C]`, `[o + 0x340]`.
    x: [f32; 3],
    dt: f64,
    there: [bool; 3],
    mats: [f32; 32],
    k: Option<[f64; 2]>,
}

fn spin() -> BoxedStrategy<Spin> {
    let gate = prop_oneof![1 => Just([0u32; 2]), 2 => Just([0x20, 0]), 2 => Just([0, 1 << 26]), 1 => Just([0x20, 1 << 26])];
    let way = prop_oneof![1 => Just(0u32), 2 => Just(0x8000), 2 => Just(0x1_0000), 1 => Just(0x1_8000)];
    let flags = (gate, way, any::<[u32; 2]>()).prop_map(|(g, d, r)| [r[0] & !0x20 | g[0], r[1] & !0x0401_8000 | g[1] | d]);
    (
        (any::<u64>(), flags, dt()),
        (-720.0f32..720.0, -720.0f32..720.0, prop_oneof![3 => 0.0f32..1.2, 1 => Just(0.0f32), 1 => Just(1.0f32)]).prop_map(|(a, b, c)| [a, b, c]),
        prop::array::uniform3(prop::bool::weighted(0.8)),
        prop::array::uniform32(unit()),
        prop::option::of(prop::array::uniform2(-900.0f64..900.0)),
    )
        .prop_map(|((seed, flags, dt), x, there, mats, k)| Spin { seed, flags, x, dt, there, mats, k })
        .boxed()
}

fn spin_check(c: &Spin) -> Result<(State, Option<f32>), TestCaseError> {
    let mut s = state(c.seed);
    s.randomise_memory(c.seed ^ 0x47E4, POD, 0x1000);
    s.randomise_memory(c.seed ^ 0x47E5, SP_AT - 0x300, 0x340);
    s.randomise_memory(c.seed ^ 0x47E6, RECORD, 0x40);
    s.randomise_memory(c.seed ^ 0x47E7, NODES, 0x300);
    for (k, x) in c.x.into_iter().enumerate() {
        wf(&mut s, POD + 0x338 + 4 * k as u32, x);
    }
    wr(&mut s, POD + 0x60, c.flags[0]);
    wr(&mut s, POD + 0x64, c.flags[1]);
    for (k, x) in c.mats.into_iter().enumerate() {
        wf(&mut s, POD + 0x390 + 4 * k as u32, x);
        if k < 16 {
            wf(&mut s, POD + 0x490 + 4 * k as u32, c.mats[31 - k]);
        }
    }
    wr(&mut s, POD + 0x344, RECORD);
    for (k, (off, on)) in [4, 8, 0x14].into_iter().zip(c.there).enumerate() {
        wr(&mut s, RECORD + off, if on { NODES + 0x100 * k as u32 } else { 0 });
    }
    s.rdram.mem().write_f64(misc::FRAME_TIME, c.dt);
    if let Some(k) = c.k {
        for (a, x) in SPIN.into_iter().zip(k) {
            s.rdram.mem().write_f64(a, x);
        }
    }
    s.ctx.gpr[A0] = sext(POD);
    let (want, d) = spin_model(&s);
    let after = run("func_800747E4", misc::func_800747E4, &s)?;
    same_memory(&after, &want)?;
    Ok((after, d))
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1024))]

    /// Out of control or not, either way or none, any speed so far; the nodes
    /// there or not.
    #[test]
    fn func_800747E4(c in spin()) {
        let (_, d) = spin_check(&c)?;
        let on = c.flags[0] & 0x20 != 0 || c.flags[1] & 1 << 26 != 0;
        prop_assert_eq!(d.is_some(), on);
    }
}

/// The speed and the angles by hand.
#[test]
fn func_800747E4_angles() {
    let base = Spin { seed: 7, flags: [0x20, 0x8000], x: [10.0, 20.0, 0.25], dt: 0.5, there: [true; 3], mats: [0.25; 32], k: None };
    for (flags, x, want) in [
        ([0x20u32, 0x8000u32], [10.0f32, 20.0, 0.25], [-80.0f32, -130.0, 0.5]),
        ([0x20, 0x1_0000], [10.0, 20.0, 0.25], [100.0, 170.0, 0.5]),
        ([0, 0x0401_8000], [10.0, 20.0, 0.25], [-80.0, -130.0, 0.5]),
        ([0x20, 0x1_0000], [0.0, 0.0, 0.75], [180.0, 300.0, 1.0]),
        ([0x20, 0x1_0000], [0.0, 0.0, 0.875], [180.0, 300.0, 1.0]),
        ([0x20, 0], [10.0, 20.0, 0.25], [0.0, 0.0, 0.0]),
        ([!0x20, !(1 << 26)], [10.0, 20.0, 0.25], [10.0, 20.0, 0.25]),
    ] {
        let (after, _) = spin_check(&Spin { flags, x, ..base.clone() }).unwrap();
        assert_eq!([0x338, 0x33C, 0x340].map(|off| rf(&after, POD + off)), want, "{flags:X?}");
    }
}

/// The products in double are rounded before the sums: with `3 dt` half a
/// unit above `3 + 5 / 2^24`, the sum with -2 is a tie as a float, but not
/// if the product were kept whole.
#[test]
fn func_800747E4_fused() {
    let dt = ((3u64 << 52) + (5 << 28) + 1) / 3;
    assert_eq!(3 * dt, (3 << 52) + (5 << 28) + 1);
    let dt = dt as f64 * 2f64.powi(-52);
    let (after, _) = spin_check(&Spin { seed: 7, flags: [0x20, 0x1_0000], x: [-2.0, -2.0, 1.0], dt, there: [true; 3], mats: [0.25; 32], k: Some([3.0, 3.0]) }).unwrap();
    let down = 1.0 + 4.0 * 2f32.powi(-24);
    assert_eq!([0x338, 0x33C].map(|off| rf(&after, POD + off)), [down, down]);
}
