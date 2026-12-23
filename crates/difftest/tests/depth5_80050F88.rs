//! A step of the camera's travel (func_8000B318), a menu's camera swaying
//! (func_80050F88), a pod that starts to burn (func_8006E034), its boost
//! (func_8006E42C) and its engines' sparks (func_80075BA8), a trigger's model
//! put in the pod's way (func_8007C64C), a trackside thing that blows up
//! (func_8007C818) and the things that fall, each frame (func_8007EB7C),
//! game::misc. Recompiled C vs Rust with the callees
//! as C: whole RDRAM and the registers (`compare`), models that replay the
//! callees' C on a copy of the state in the same order, and cases worked out by
//! hand.

// Tests are named after the functions (func_80050F88), capitals included.
#![allow(non_snake_case)]

use difftest::rom::baserom;
use difftest::{compare, State};
use game::imports;
use game::misc;
use game::misc::{ENTRIES, RECORDS_170};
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

fn bits(x: f32) -> u64 {
    sext(x.to_bits())
}

fn row(s: &State, a: u32) -> [f32; 3] {
    [rf(s, a), rf(s, a + 4), rf(s, a + 8)]
}

fn put3(s: &mut State, a: u32, v: [f32; 3]) {
    for (k, x) in v.into_iter().enumerate() {
        wf(s, a + 4 * k as u32, x);
    }
}

fn double(s: &State, a: u32) -> f64 {
    f64::from_bits(u64::from(word(s, a)) << 32 | u64::from(word(s, a + 4)))
}

const RANDOM: u32 = 0x8012_0C30;
const SEEDED: u32 = 0x800A_6770;

fn random(w: &mut State, frame: u32) -> f32 {
    call_c(w, frame, &[], imports::func_80082BE0) as i32 as f32 / 2_147_483_648.0
}

fn put_random(s: &mut State, x: u32) {
    wr(s, RANDOM, x);
    wb(s, SEEDED, 1);
}

// ---- func_80050F88: a menu's camera swaying ----

const OFF: u32 = 0x800A_21A4;
const AGAIN: u32 = 0x800A_4BF8;
const SCREEN: u32 = 0x800A_5294;
const ANGLE: u32 = 0x800A_5278;
const KEPT_EYE: u32 = 0x800A_527C;
const KEPT_TARGET: u32 = 0x800A_5288;
const HALF: u32 = 0x800A_4BC0;
const DT: u32 = 0x8012_0BF8;
const CAMERA: u32 = 0x8011_8D60;
const EYE: u32 = 0x8011_8E10;
const TARGET: u32 = 0x8011_8ED0;

fn wb(s: &mut State, a: u32, v: u8) {
    s.rdram.mem().write_u8(a, v);
}

/// The state the C should leave, and whether the view was a new one (none
/// when it doesn't get that far).
fn sway_model(s: &State) -> (State, Option<bool>) {
    const F: u32 = 0x38;
    let fr = SP_AT - F;
    let mut w = s.clone();
    saves(&mut w, s, F, &[(0x14, RA)]);
    let vec = |w: &mut State, to: u32, from: u32| call_c(w, F, &[(A0, sext(to)), (A1, sext(from))], imports::func_80015288);
    if word(s, OFF) != 0 {
        wh(&mut w, HALF, 0);
        call_c(&mut w, F, &[(A0, sext(KEPT_EYE)), (A1, 0), (A2, 0), (A3, 0)], imports::func_80015268);
        return (w, None);
    }
    if word(s, s.ctx.gpr[A0] as u32 + 8) == 8 {
        wh(&mut w, HALF, 0);
        return (w, None);
    }
    vec(&mut w, fr + 0x18, CAMERA + 0x30);
    let mut a = rf(s, ANGLE) + 40.0 * rf(s, DT);
    if a > 360.0 {
        a -= 360.0;
    }
    wf(&mut w, ANGLE, a);
    let flags = [AGAIN, SCREEN].map(|a| (word(s, a) >> 24) as u8);
    let mut new = flags[0] != 0 || flags[1] != 5;
    for (kept, now) in [(KEPT_EYE, EYE), (KEPT_TARGET, TARGET)] {
        new = new || call_c(&mut w, F, &[(A0, sext(kept)), (A1, sext(now))], imports::func_800152CC) == 0;
    }
    if new {
        wb(&mut w, AGAIN, 0);
        call_c(&mut w, F, &[], imports::func_80028D60);
        for (to, from) in [(0x8011_8DE0, CAMERA), (0x8011_8EA0, 0x8011_8E20)] {
            call_c(&mut w, F, &[(A0, sext(to)), (A1, sext(from))], imports::func_800156DC);
        }
        vec(&mut w, KEPT_EYE, EYE);
        vec(&mut w, KEPT_TARGET, TARGET);
        wb(&mut w, SCREEN, 5);
        let half = (random(&mut w, F) * 2.0) as i32;
        a = half as f32 * 180.0;
        wf(&mut w, ANGLE, a);
    }
    w.ctx.fpr[12].set_fl(a);
    call_c(&mut w, F, &[(A1, sext(fr + 0x34)), (A2, sext(fr + 0x30))], imports::func_80014CC0);
    vec(&mut w, fr + 0x24, KEPT_EYE);
    let by = 8.0 * rf(&w, fr + 0x34);
    call_c(&mut w, F, &[(A0, sext(fr + 0x24)), (A1, sext(fr + 0x24)), (A2, bits(by)), (A3, sext(0x8011_8DE0))], imports::func_800155EC);
    vec(&mut w, CAMERA + 0x30, fr + 0x24);
    (w, Some(new))
}

fn sway_check(s: &State) -> Result<(State, Option<bool>), TestCaseError> {
    let (want, new) = sway_model(s);
    let after = run("func_80050F88", misc::func_80050F88, s)?;
    same_memory(&after, &want)?;
    Ok((after, new))
}

const MENU: u32 = 0x8030_0000;

#[derive(Clone, Debug)]
struct Sway {
    floats: Vec<f32>,
    more: Vec<f32>,
    /// Which components of the kept eye and target aren't those now.
    moved: [bool; 6],
    again: u8,
    screen: u8,
    angle: f32,
    dt: f32,
}

fn sway() -> BoxedStrategy<Sway> {
    let x = || prop_oneof![5 => -100.0f32..100.0, 1 => Just(0.0f32), 1 => Just(-0.0f32)];
    (
        (prop::collection::vec(x(), 32), prop::collection::vec(x(), 32), prop::array::uniform6(prop::bool::weighted(0.08))),
        (prop_oneof![4 => Just(0u8), 1 => any::<u8>()], prop_oneof![5 => Just(5u8), 1 => any::<u8>()], prop_oneof![3 => 0.0f32..360.0, 1 => 350.0f32..361.0, 1 => Just(359.0f32)], prop_oneof![3 => 0.0f32..0.1, 1 => Just(0.025f32), 1 => 0.0f32..20.0]),
    )
        .prop_map(|((floats, more, moved), (again, screen, angle, dt))| Sway { floats, more, moved, again, screen, angle, dt })
        .boxed()
}

fn put_sway(seed: u64, y: &Sway, off: u32, kind: u32) -> State {
    let mut s = state(seed);
    s.randomise_memory(seed ^ 0xF88, SP_AT - 0x100, 0x100);
    s.randomise_memory(seed ^ 0xF89, CAMERA, 0x180);
    for (k, x) in y.floats.iter().chain(&y.more).enumerate() {
        wf(&mut s, CAMERA + 4 * k as u32, *x);
    }
    // (The target as it is seen last in 0x80118D60..0x80118EE0.)
    put3(&mut s, TARGET, [y.more[5], y.more[7], y.more[9]]);
    for (j, (kept, now)) in [(KEPT_EYE, EYE), (KEPT_TARGET, TARGET)].into_iter().enumerate() {
        for k in 0..3 {
            let x = rf(&s, now + 4 * k);
            wf(&mut s, kept + 4 * k, if y.moved[3 * j + k as usize] { x + 1.0 } else { x });
        }
    }
    wb(&mut s, AGAIN, y.again);
    wb(&mut s, SCREEN, y.screen);
    wf(&mut s, ANGLE, y.angle);
    wf(&mut s, DT, y.dt);
    wr(&mut s, OFF, off);
    wr(&mut s, MENU + 8, kind);
    wh(&mut s, HALF, seed as u16 | 1);
    put_random(&mut s, (seed >> 32) as u32);
    s.ctx.gpr[A0] = sext(MENU);
    s
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1024))]

    /// Switched off or on, any kind, the view kept or a new one.
    #[test]
    fn func_80050F88(seed: u64, y in sway(), off in prop_oneof![8 => Just(0u32), 1 => any::<u32>()], kind in prop_oneof![8 => 0u32..12, 1 => any::<u32>()]) {
        let s = put_sway(seed, &y, off, kind);
        let (after, new) = sway_check(&s)?;
        let half = rh(&after, HALF);
        match new {
            None => prop_assert_eq!(half, 0),
            Some(new) => {
                prop_assert_eq!(half, rh(&s, HALF));
                prop_assert_eq!(new, y.again != 0 || y.screen != 5 || y.moved.contains(&true));
            }
        }
    }
}

/// A kept view: 8 to the side at 90 degrees, back at 180; past 360 the angle
/// starts again. A new one starts at 0 or 180 by the random number, each
/// about as often.
#[test]
fn func_80050F88_angles() {
    let mut y = Sway { floats: vec![0.0; 32], more: vec![0.0; 32], moved: [false; 6], again: 0, screen: 5, angle: 50.0, dt: 1.0 };
    // The kept matrix's first row, the eye.
    (y.more[0], y.more[1], y.more[2]) = (0.0, 1.0, 0.0);
    (y.more[12], y.more[13], y.more[14]) = (3.0, 4.0, 5.0);
    let mut go = |angle: f32, dt: f32, again: u8, seed: u64| {
        (y.angle, y.dt, y.again) = (angle, dt, again);
        sway_check(&put_sway(seed, &y, 0, 1)).unwrap()
    };
    for (angle, dt, a, side) in [(50.0, 1.0, 90.0, 8.0), (180.0, 0.0, 180.0, 0.0), (350.0, 7.0, 270.0, -8.0), (320.0, 1.0, 360.0, 0.0)] {
        let (after, new) = go(angle, dt, 0, 0);
        assert_eq!((new, rf(&after, ANGLE)), (Some(false), a));
        let at = row(&after, CAMERA + 0x30);
        assert!(at[0] == 3.0 && (at[1] - 4.0 - side).abs() < 0.05 && at[2] == 5.0, "{at:?}");
    }
    let mut starts = [0; 2];
    for i in 0..64u64 {
        let (after, new) = go(77.0, 0.1, 1, i.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        assert_eq!(new, Some(true));
        let a = rf(&after, ANGLE);
        assert!(a == 0.0 || a == 180.0, "{a}");
        starts[usize::from(a != 0.0)] += 1;
    }
    assert!(starts.iter().all(|&n| n > 16), "{starts:?}");
}

// ---- func_8006E034: a pod starts to burn ----

const POD: u32 = 0x8036_0000;
const SMOK: u32 = 0x536D_6F6B;
const ENTRY_BASE: u32 = 0x8030_6000;
const PAN_FLAGS: u32 = 0x800D_697C;
const STEREO: u32 = 0x8011_3688;
/// Each sound's factor and base (doubles).
const PITCH: [u32; 2] = [0x800A_D708, 0x800A_D718];

fn burn_model(s: &State) -> (State, bool) {
    const F: u32 = 0x68;
    let fr = SP_AT - F;
    let mut w = s.clone();
    saves(&mut w, s, F, &[(0x2C, RA)]);
    let o = s.ctx.gpr[A0] as u32;
    if word(s, o + 0x60) & 0x6000 != 0 || word(s, o + 0x31C) != 0 {
        return (w, false);
    }
    for (off, v) in [(0x30, o + 8), (0x68, o), (0x34, o + 0x50)] {
        wr(&mut w, fr + off, v);
    }
    for (k, what) in [(0, 0x87), (1, 0x88)] {
        let r = random(&mut w, F);
        let pitch = (f64::from(r) * double(s, PITCH[k]) + double(s, PITCH[k] + 8)) as f32;
        for (off, v) in [(0x10, o + 0x50), (0x14, 0), (0x18, 1), (0x1C, 50.0f32.to_bits()), (0x20, 500.0f32.to_bits())] {
            wr(&mut w, fr + off, v);
        }
        call_c(&mut w, F, &[(A0, what), (A1, 6 + k as u64), (A2, bits(pitch)), (A3, bits(1.0))], imports::func_80008BC4);
    }
    wf(&mut w, o + 0x268, 15.0);
    call_c(&mut w, F, &[(A0, sext(fr + 0x50)), (A1, sext(o + 0x50))], imports::func_80015288);
    wf(&mut w, fr + 0x10, 2.0);
    let e = call_c(&mut w, F, &[(A0, 8), (A1, 0), (A2, bits(8.0)), (A3, sext(fr + 0x50))], imports::func_80065810);
    wr(&mut w, o + 0x31C, e as u32);
    call_c(&mut w, F, &[(A0, e), (A1, sext(o + 0x31C))], imports::func_80065CB0);
    (w, true)
}

fn burn_check(s: &State) -> Result<(State, bool), TestCaseError> {
    let (want, burns) = burn_model(s);
    let after = run("func_8006E034", misc::func_8006E034, s)?;
    same_memory(&after, &want)?;
    Ok((after, burns))
}

/// A listener at the origin and what a sound's start reads.
fn put_sound(s: &mut State, seed: u64) {
    s.randomise_memory(seed ^ 0xE036, ENTRY_BASE, 0x100);
    wr(s, ENTRIES, ENTRY_BASE);
    for i in 0..16 {
        wf(s, ENTRY_BASE + 0x14 + 4 * i, if i % 5 == 0 { 1.0 } else { 0.0 });
    }
    for off in [0x170, 0x174, 0x2E0] {
        wr(s, RECORDS_170 + off, 0);
    }
    wr(s, PAN_FLAGS, 8);
    wr(s, STEREO, 1);
    put_random(s, (seed >> 32) as u32);
}

/// The pod `u` times 500 from a listener at the origin; `flagged` smoke
/// elements in use... or free (bit 8 of `+6`).
fn put_burn(seed: u64, dir: [f32; 3], u: f32, flags: u32, smoke: u32, flagged: [bool; 4], callback: u32) -> State {
    let mut s = state(seed);
    registry(&mut s, seed, [0, callback], [[false; 4], flagged]);
    wr(&mut s, POOL_DESCS + 0x40, SMOK);
    for i in 0..4 {
        wr(&mut s, elem(1, i), SMOK);
    }
    s.randomise_memory(seed ^ 0xE034, POD, 0x320);
    s.randomise_memory(seed ^ 0xE035, SP_AT - 0x100, 0x100);
    put_sound(&mut s, seed);
    put3(&mut s, POD + 0x50, dir.map(|x| x * 500.0 * u));
    wr(&mut s, POD + 0x60, flags);
    wr(&mut s, POD + 0x31C, smoke);
    s.ctx.gpr[A0] = sext(POD);
    s
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(768))]

    /// Any flags, smoke there or not, an element free or none; near and far
    /// from the listener; the ROM's pitches or others.
    #[test]
    fn func_8006E034(seed: u64, dir in prop::array::uniform3(-1.0f32..1.0), u in 0.0f32..1.5, flags in prop_oneof![3 => any::<u32>().prop_map(|x| x & !0x6000), 1 => any::<u32>()],
                     smoke in prop_oneof![4 => Just(0u32), 1 => any::<u32>()], flagged: [bool; 4], callback in prop_oneof![4 => Just(MARK), 1 => Just(0u32)],
                     pitch in prop_oneof![1 => Just(None), 2 => prop::array::uniform4(0.0f64..2.0).prop_map(Some)]) {
        let mut s = put_burn(seed, dir, u, flags, smoke, flagged, callback);
        if let Some(p) = pitch {
            for (k, v) in p.into_iter().enumerate() {
                let v = v.to_bits();
                wr(&mut s, PITCH[0] + 8 * k as u32, (v >> 32) as u32);
                wr(&mut s, PITCH[0] + 8 * k as u32 + 4, v as u32);
            }
        }
        burn_check(&s)?;
    }
}

/// Each of the two flags and the smoke alone keep it from burning; else the
/// smoke knows where its address is kept.
#[test]
fn func_8006E034_once() {
    let go = |flags, smoke| burn_check(&put_burn(6, [0.1, 0.0, 0.2], 1.0, flags, smoke, [false, true, true, false], MARK)).unwrap();
    for (flags, smoke) in [(0x2000, 0), (0x4000, 0), (0x6000, 0), (0, 1)] {
        let (after, burns) = go(flags, smoke);
        assert!(!burns && word(&after, POD + 0x31C) == smoke);
    }
    let (after, burns) = go(!0x6000, 0);
    let e = elem(1, 1);
    assert_eq!((burns, word(&after, POD + 0x31C), rf(&after, POD + 0x268)), (true, e, 15.0));
    assert_eq!((word(&after, e + 0xF0), word(&after, e + 0x60)), (POD + 0x31C, 8));
    assert_eq!(row(&after, e + 0x50), row(&after, POD + 0x50));
}

// ---- func_8007C64C: a trigger's model in the pod's way ----

const RECORD: u32 = 0x8030_9800;
/// A trigger that isn't in the pool.
const ALONE: u32 = 0x8030_9000;
const RECORDS: u32 = 0x8011_CA58;
const MODELS: u32 = 0x8011_CB20;
/// The shortest way that turns the model.
const LEAST: u32 = 0x800A_DB64;

fn record(i: u32) -> u32 {
    RECORD + 0x40 * i
}

fn trigger(pick: u32) -> u32 {
    if pick < 4 { elem(0, pick) } else { ALONE }
}

/// The state the C should leave, and the length of the pod's way.
fn way_model(s: &State) -> (State, f32) {
    const F: u32 = 0x80;
    let fr = SP_AT - F;
    let mut w = s.clone();
    let (t, p) = (s.ctx.gpr[A0] as u32, s.ctx.gpr[A1] as u32);
    saves(&mut w, s, F, &[(0x24, RA), (0x20, S0), (0x84, A1)]);
    w.ctx.gpr[S0] = sext(t);
    let show = |w: &mut State, n: u32, on: bool| {
        wr(w, fr + 0x10, if on { 2 } else { 3 });
        call_c(w, F, &[(A0, sext(n)), (A1, 2), (A2, if on { 3 } else { -4i64 as u64 }), (A3, 0x10)], imports::func_800181BC);
    };
    let flag = |w: &mut State, bit: u32| {
        let v = word(w, t + 0xC) | bit;
        wr(w, t + 0xC, v);
    };
    let n = word(s, t + 0x3C);
    wr(&mut w, fr + 0x28, n);
    if n != 0 {
        show(&mut w, n, false);
    }
    flag(&mut w, 2);
    if call_c(&mut w, F, &[(A0, 2)], imports::func_8007B7BC) == 0 {
        call_c(&mut w, F, &[(A0, 0x6C)], imports::func_8007B9E4);
    }
    flag(&mut w, 1);
    call_c(&mut w, F, &[(A0, sext(fr + 0x2C))], imports::func_80017874);
    let at = row(&w, word(&w, t + 0x4C));
    put3(&mut w, fr + 0x5C, [at[0] + 8.0, at[1], at[2] + -24.0]);
    let (now, last) = (row(&w, p + 0x50), row(&w, p + 0x16C));
    put3(&mut w, fr + 0x74, [now[0] - last[0], now[1] - last[1], now[2] - last[2]]);
    call_c(&mut w, F, &[(A0, sext(fr + 0x74))], imports::func_800151E0);
    let long = w.ctx.fpr[0].fl();
    if long > rf(s, LEAST) {
        let v = row(&w, fr + 0x74);
        for (off, x) in [(0x2C, v[1]), (0x30, -v[0]), (0x3C, v[0]), (0x40, v[1])] {
            wf(&mut w, fr + off, x);
        }
    }
    let n = word(&w, TABLE + 8);
    call_c(&mut w, F, &[(A0, sext(n)), (A1, sext(fr + 0x2C))], imports::func_80017BA8);
    let n = word(&w, TABLE + 8);
    if n != 0 {
        show(&mut w, n, true);
    }
    let place = word(&w, t + 0x4C);
    let r = call_c(&mut w, F, &[(A0, sext(place))], imports::func_8007BA9C) as u32;
    wr(&mut w, fr + 0x6C, r);
    wr(&mut w, t + 0x48, r);
    if r != 0 {
        show(&mut w, r, false);
        call_c(&mut w, F, &[(A0, sext(r)), (A1, sext(fr + 0x2C))], imports::func_80017BA8);
        wr(&mut w, r + 0x18, 0x8011_C940);
    }
    call_c(&mut w, F, &[(A0, 2)], imports::func_8007B6CC);
    (w, long)
}

fn way_check(s: &State) -> Result<(State, f32), TestCaseError> {
    let (want, long) = way_model(s);
    let after = run("func_8007C64C", misc::func_8007C64C, s)?;
    same_memory(&after, &want)?;
    Ok((after, long))
}

#[derive(Clone, Debug)]
struct Way {
    pick: u32,
    /// Each trigger's flags and kind.
    active: [(u32, u16); 5],
    place: [f32; 3],
    now: [f32; 3],
    by: [f32; 3],
    /// Where the triggers' places are in the list of records.
    known: [Option<u32>; 5],
    /// The trigger's node, none or one.
    node: Option<u32>,
}

fn way() -> BoxedStrategy<Way> {
    let x = || prop_oneof![4 => -100.0f32..100.0, 1 => Just(0.0f32)];
    let by = prop_oneof![3 => x(), 2 => -0.002f32..0.002, 1 => Just(0.0f32)];
    (
        (0u32..5, prop::array::uniform5((any::<u32>(), prop_oneof![3 => Just(0x6Cu16), 1 => Just(0x64u16)]))),
        (prop::array::uniform3(x()), prop::array::uniform3(x()), prop::array::uniform3(by)),
        (prop::array::uniform5(prop::option::weighted(0.7, 0u32..8)), prop::option::weighted(0.8, 0u32..8)),
    )
        .prop_map(|((pick, active), (place, now, by), (known, node))| Way { pick, active, place, now, by, known, node })
        .boxed()
}

fn put_way(seed: u64, p: &Pools, l: &Lists, t: &Table, y: &Way) -> State {
    let mut s = state(seed);
    registry(&mut s, seed, p.callbacks, p.flagged);
    put_lists(&mut s, seed, l);
    put_table(&mut s, seed, t, false);
    wr(&mut s, TABLE + 8, node(2));
    s.randomise_memory(seed ^ 0xC64C, RECORD, 0x180);
    s.randomise_memory(seed ^ 0xC64D, ALONE, 0x100);
    s.randomise_memory(seed ^ 0xC64E, SP_AT - 0x100, 0x100);
    s.randomise_memory(seed ^ 0xC64F, MODELS, 9 * 0x58);
    s.randomise_memory(seed ^ 0xC650, POD, 0x180);
    for i in 0..5 {
        let e = trigger(i);
        let (flags, kind) = y.active[i as usize];
        wr(&mut s, e + 0xC, flags);
        wr(&mut s, e + 8, u32::from(kind));
        wr(&mut s, e + 0x4C, record(i));
        wr(&mut s, e + 0x48, if flags & 2 != 0 { node(3) } else { 0 });
        wr(&mut s, e + 0x3C, y.node.map_or(0, node));
        put3(&mut s, record(i), y.place);
        wh(&mut s, record(i) + 0x24, kind);
        wr(&mut s, RECORDS + 4 * i, 0x1000 + i);
    }
    for i in 0..9 {
        wr(&mut s, RECORDS + 4 * i, if i < 8 { 0x1000 + i } else { 0 });
    }
    for (i, k) in y.known.iter().enumerate() {
        if let Some(k) = k {
            wr(&mut s, RECORDS + 4 * k, record(i as u32));
        }
    }
    put3(&mut s, POD + 0x50, y.now);
    put3(&mut s, POD + 0x16C, [0, 1, 2].map(|k| y.now[k] - y.by[k]));
    (s.ctx.gpr[A0], s.ctx.gpr[A1]) = (sext(trigger(y.pick)), sext(POD));
    s
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(768))]

    /// A trigger in the pool or not, the list 2 running or not, the pod
    /// standing or going; the ROM's least way or another.
    #[test]
    fn func_8007C64C(seed: u64, p in pools(), l in lists(), t in table(), y in way(), least in prop_oneof![1 => Just(None), 1 => (0.0f32..100.0).prop_map(Some)]) {
        let mut s = put_way(seed, &p, &l, &t, &y);
        if let Some(x) = least {
            wf(&mut s, LEAST, x);
        }
        way_check(&s)?;
    }
}

/// The model faces the way the pod goes; a pod standing still leaves it as it
/// is; the place's record gets the same matrix.
#[test]
fn func_8007C64C_turned() {
    let p = Pools { flagged: [[true; 4]; 2], callbacks: [0; 2] };
    let l = Lists { lists: core::array::from_fn(|_| vec![0]), flags: [0x1000_0000; 6], ends: [(4.0, 1.0); 6], keys: vec![0.0, 1.0] };
    let t = Table { nodes: core::array::from_fn(|_| Node { ty: 1, kids: vec![] }), present: [true; 8] };
    for (by, turn) in [([0.0; 3], [1.0, 0.0, 0.0, 1.0]), ([0.0, 0.0, 9.0], [1.0, 0.0, 0.0, 1.0]), ([3.0, 0.0, 1.0], [0.0, -1.0, 1.0, 0.0]), ([0.0, -2.0, 0.0], [-1.0, 0.0, 0.0, -1.0]), ([3.0, 4.0, 0.0], [0.8, -0.6, 0.6, 0.8])] {
        let y = Way { pick: 4, active: [(0, 0x6C); 5], place: [1.0, 2.0, 30.0], now: [5.0, 6.0, 7.0], by, known: [None, None, None, None, Some(3)], node: Some(5) };
        let s = put_way(8, &p, &l, &t, &y);
        let (after, _) = way_check(&s).unwrap();
        let model = MODELS + 0x58 * 3;
        for n in [node(2), model] {
            let got: Vec<f32> = [0x1C, 0x20, 0x28, 0x2C, 0x40, 0x44, 0x48].iter().map(|o| rf(&after, n + o)).collect();
            let want = [turn[0], turn[1], turn[2], turn[3], 9.0, 2.0, 6.0];
            assert!(got.iter().zip(want).all(|(a, b)| (a - b).abs() < 1.0e-6), "{by:?} {got:?}");
        }
        assert_eq!((word(&after, ALONE + 0xC), word(&after, ALONE + 0x48), word(&after, model + 0x18)), (3, model, 0x8011_C940));
        assert_eq!([(node(5), 0), (node(2), 3), (model, 0)].map(|(n, on)| word(&after, n + 4) & 3 == on), [true; 3]);
    }
}

// ---- func_8007EB7C: the falling things' step ----

const TIMES: u32 = 0x800A_66E0;
const PLACES: u32 = 0x8011_DC50;
/// The frame time (a double).
const FRAME: u32 = 0x8012_0BF0;
/// The constants from the first: a factor, the time of the sound before the
/// landing, that sound's pitch (factor, base), the landing's.
const FALLS: [u32; 6] = [0x800A_DC38, 0x800A_DC3C, 0x800A_DC40, 0x800A_DC44, 0x800A_DC48, 0x800A_DC4C];

fn wd(s: &mut State, a: u32, x: f64) {
    wr(s, a, (x.to_bits() >> 32) as u32);
    wr(s, a + 4, x.to_bits() as u32);
}

/// The state the C should leave; which ones made the sound before, which
/// landed.
fn fall_model(s: &State) -> (State, [Vec<u32>; 2]) {
    const F: u32 = 0xC0;
    let fr = SP_AT - F;
    let mut w = s.clone();
    let mut seen = [vec![], vec![]];
    saves(&mut w, s, F, &[(0x60, S0), (0x64, S1), (0x68, S2), (0x6C, S3), (0x70, S4), (0x74, S5), (0x78, S6), (0x7C, RA)]);
    for k in 0..6 {
        let v = s.ctx.fpr[20 + 2 * k as usize].u64;
        wr(&mut w, fr + 0x30 + 8 * k, (v >> 32) as u32);
        wr(&mut w, fr + 0x34 + 8 * k, v as u32);
    }
    if s.ctx.gpr[A1] != 0 {
        for i in 0..8 {
            wf(&mut w, TIMES + 4 * i, -1.0);
        }
        return (w, seen);
    }
    let kind = s.ctx.gpr[A0];
    let [by, near, a, b, c, d] = FALLS.map(|x| rf(s, x));
    for i in 0..8 {
        let at = PLACES + 12 * i;
        let t = rf(s, TIMES + 4 * i);
        if !(t > 0.0) {
            continue;
        }
        for (r, v) in [(S1, TIMES + 4 * i), (S2, i), (S3, 6), (S4, fr + 0x9C), (S5, 8)] {
            w.ctx.gpr[r] = sext(v);
        }
        w.ctx.gpr[S6] = kind;
        for (r, x) in [(22, 2_147_483_648.0f32), (24, near), (26, by), (28, 0.0), (30, 5.0)] {
            w.ctx.fpr[r].set_fl(x);
        }
        let left = (f64::from(t) - double(s, FRAME)) as f32;
        wf(&mut w, TIMES + 4 * i, left);
        if t > near && left <= near {
            seen[0].push(i);
            w.ctx.gpr[S0] = 0x43;
            let pitch = random(&mut w, F) * a + b;
            w.ctx.fpr[20].set_fl(pitch);
            let mut loud = random(&mut w, F) * by + 0.5;
            if kind == 6 {
                w.ctx.gpr[S0] = 0x6E;
                loud = random(&mut w, F) * by + near;
            }
            wr(&mut w, fr + 0x10, 0);
            let what = w.ctx.gpr[S0];
            call_c(&mut w, F, &[(A0, what), (A1, 7), (A2, bits(pitch)), (A3, bits(loud))], imports::func_80008B14);
        }
        if left <= 0.0 {
            seen[1].push(i);
            w.ctx.gpr[S0] = sext(at);
            let pitch = random(&mut w, F) * c + d;
            w.ctx.fpr[20].set_fl(pitch);
            let loud = random(&mut w, F) * by + near;
            for (off, v) in [(0x10, at), (0x14, 0), (0x18, 0), (0x1C, 1000.0f32.to_bits()), (0x20, 2000.0f32.to_bits())] {
                wr(&mut w, fr + off, v);
            }
            call_c(&mut w, F, &[(A0, 0x43), (A1, 6), (A2, bits(pitch)), (A3, bits(loud))], imports::func_80008BC4);
            let place = row(&w, at);
            put3(&mut w, fr + 0x9C, place);
            wf(&mut w, fr + 0x10, 5.0);
            call_c(&mut w, F, &[(A0, 2), (A1, 0), (A2, bits(5.0)), (A3, sext(fr + 0x9C))], imports::func_80065810);
        }
    }
    (w, seen)
}

fn fall_check(s: &State) -> Result<(State, [Vec<u32>; 2]), TestCaseError> {
    let (want, seen) = fall_model(s);
    let after = run("func_8007EB7C", misc::func_8007EB7C, s)?;
    same_memory(&after, &want)?;
    Ok((after, seen))
}

/// [`put_burn`]'s sounds and smoke; the times, the frame time, the places.
fn put_falls(seed: u64, times: [f32; 8], dt: f64, places: &[f32], flagged: [bool; 4], kind: u64, off: u64) -> State {
    let mut s = put_burn(seed, [0.0; 3], 0.0, 0, 0, flagged, MARK);
    s.randomise_memory(seed ^ 0xEB7C, SP_AT - 0x100, 0x100);
    for (i, t) in times.into_iter().enumerate() {
        wf(&mut s, TIMES + 4 * i as u32, t);
    }
    for (i, x) in places.iter().enumerate() {
        wf(&mut s, PLACES + 4 * i as u32, *x);
    }
    wd(&mut s, FRAME, dt);
    (s.ctx.gpr[A0], s.ctx.gpr[A1]) = (kind, off);
    s
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// Times around the two that matter (0.8 before the landing in the ROM
    /// and 0), every kind, the ROM's constants or others.
    #[test]
    fn func_8007EB7C(seed: u64, times in prop::array::uniform8(prop_oneof![2 => 0.3f32..0.7, 2 => 0.0f32..0.1, 2 => 0.75f32..0.9, 1 => -1.0f32..1.0, 1 => Just(0.0f32), 1 => 0.0f32..8.0]),
                     dt in prop_oneof![4 => 0.01f64..0.1, 1 => 0.0f64..4.0], places in prop::collection::vec(prop_oneof![-600.0f32..600.0, -3000.0f32..3000.0], 24), flagged: [bool; 4],
                     kind in prop_oneof![2 => Just(6u64), 1 => 0u64..12, 1 => any::<u64>()], off in prop_oneof![9 => Just(0u64), 1 => any::<u64>()],
                     falls in prop_oneof![1 => Just(None), 2 => (prop::array::uniform5(0.0f32..1.0), 0.0f32..3.0).prop_map(Some)]) {
        let mut s = put_falls(seed, times, dt, &places, flagged, kind, off);
        if let Some(([a, b, c, d, e], near)) = falls {
            for (at, x) in FALLS.into_iter().zip([a, near, b, c, d, e]) {
                wf(&mut s, at, x);
            }
        }
        fall_check(&s)?;
    }
}

/// By hand, half a second on: a sound for the time that passes the one before
/// the landing (reached exactly, too), a landing for the one that comes to 0
/// or below, both for the one that passes them at once; the idle stay.
#[test]
fn func_8007EB7C_half_second() {
    let times = [3.0, 2.5, 0.5, 0.25, 0.0, -1.0, 2.25, 0.75];
    for kind in [6, 5] {
        let mut s = put_falls(3, times, 0.5, &[10.0; 24], [false, true, true, true], kind, 0);
        wf(&mut s, FALLS[1], 2.0);
        let (after, seen) = fall_check(&s).unwrap();
        assert_eq!(seen, [vec![1, 6], vec![2, 3]]);
        assert_eq!([0, 1, 2, 3, 4, 5, 6, 7].map(|i| rf(&after, TIMES + 4 * i)), [2.5, 2.0, 0.0, -0.25, 0.0, -1.0, 1.75, 0.25]);
        // The first smoke is where the third lands.
        assert_eq!((word(&after, elem(1, 1) + 0x60), row(&after, elem(1, 1) + 0x50)), (2, [10.0; 3]));
        let mut s = put_falls(3, times, 0.5, &[10.0; 24], [true; 4], kind, 0);
        wf(&mut s, FALLS[1], 0.1);
        assert_eq!(fall_check(&s).unwrap().1, [vec![2, 3], vec![2, 3]]);
    }
    let (after, _) = fall_check(&put_falls(3, times, 0.5, &[10.0; 24], [true; 4], 6, 1)).unwrap();
    assert!((0..8).all(|i| rf(&after, TIMES + 4 * i) == -1.0));
}

// ---- func_8006E42C: whether a pod's boost goes off ----

const HELD: u32 = 0x800D_76F0;
const PRESSED: u32 = 0x800D_7700;
const STICK: u32 = 0x800D_7730;
const BUTTONS: u32 = 0x8009_B7D8;
/// The pair's stick; states 0, 1 and 2.
const STICKS: [u32; 4] = [0x800A_D728, 0x800A_D72C, 0x800A_D730, 0x800A_D734];
const OWN: u32 = 0x8030_9000;

/// The state the C should leave, and its result.
fn boost_model(s: &State) -> (State, u32) {
    const F: u32 = 0x50;
    let fr = SP_AT - F;
    let mut w = s.clone();
    saves(&mut w, s, F, &[(0x30, S0), (0x34, RA)]);
    let (o, mut i) = (s.ctx.gpr[A0] as u32, s.ctx.gpr[A1] as u32);
    w.ctx.gpr[S0] = sext(o);
    let mut held = word(s, HELD + 4 * i) & 1 != 0;
    let mut pressed = word(s, PRESSED + 4 * i) & 1 != 0;
    let [pair, first, second, third] = STICKS.map(|a| rf(s, a));
    if word(s, BUTTONS) >> 25 & 1 != 0 {
        i = u32::from(word(s, word(s, o + 0x1E70) + 0x10) >> 24 != 0);
        held = [i, i + 2].iter().any(|i| rf(s, STICK + 4 * i) > pair);
        pressed = [i, i + 2].iter().any(|i| word(s, PRESSED + 4 * i) & 0x100 != 0);
    }
    let forward = rf(s, STICK + 4 * i);
    let flags = word(s, o + 0x60);
    let was = word(s, o + 0x210);
    let mut goes = 0;
    let mut state = 0;
    if flags >> 21 & 1 == 0 || flags >> 23 & 1 != 0 {
        wr(&mut w, o + 0x60, flags & !(1 << 22));
    } else if was == 0 {
        if held && forward > first {
            state = 1;
            wf(&mut w, o + 0x214, 0.0);
        }
    } else if was == 1 && held && forward > second {
        let t = (f64::from(rf(s, o + 0x214)) + double(s, FRAME)) as f32;
        wf(&mut w, o + 0x214, t);
        state = if t > 1.0 { 2 } else { 1 };
    } else if was == 2 && forward >= third {
        state = 2;
        if pressed {
            (state, goes) = (0, 1);
        }
    }
    wr(&mut w, o + 0x210, state);
    wr(&mut w, fr + 0x3C, goes);
    if goes != 0 {
        let pitch = (f64::from(random(&mut w, F)) * double(s, 0x800A_D738) + double(s, 0x800A_D740)) as f32;
        for (off, v) in [(0x10, o + 0x50), (0x14, 0), (0x18, 1), (0x1C, 10.0f32.to_bits()), (0x20, 500.0f32.to_bits())] {
            wr(&mut w, fr + off, v);
        }
        call_c(&mut w, F, &[(A0, 0x72), (A1, 7), (A2, bits(pitch)), (A3, bits(1.0))], imports::func_80008BC4);
    }
    (w, goes)
}

fn boost_check(s: &State) -> Result<(State, u32), TestCaseError> {
    let (want, goes) = boost_model(s);
    let after = run("func_8006E42C", misc::func_8006E42C, s)?;
    same_memory(&after, &want)?;
    prop_assert_eq!(after.ctx.gpr[V0], u64::from(goes));
    Ok((after, goes))
}

#[derive(Clone, Debug)]
struct Boost {
    player: u32,
    flags: u32,
    buttons: u32,
    held: [u32; 4],
    pressed: [u32; 4],
    stick: [f32; 4],
    own: u8,
    state: u32,
    time: f32,
    dt: f64,
}

fn boost() -> BoxedStrategy<Boost> {
    let flags = (any::<u32>(), prop::bool::weighted(0.85)).prop_map(|(x, on)| if on { x & !0x80_0000 | 0x20_0000 } else { x });
    let stick = prop_oneof![4 => -1.0f32..1.0, 2 => 0.0f32..1.0, 1 => prop::sample::select(vec![0.0f32, 0.5, 0.9, 0.8, 0.95, 1.0, -0.5])];
    (
        (0u32..4, flags, any::<u32>(), prop::array::uniform4(any::<u32>()), prop::array::uniform4(any::<u32>())),
        (prop::array::uniform4(stick), prop_oneof![Just(0u8), any::<u8>()], prop_oneof![9 => 0u32..4, 1 => any::<u32>()], prop_oneof![3 => 0.0f32..1.2, 1 => Just(1.0f32)], prop_oneof![3 => 0.0f64..0.1, 1 => Just(0.0f64)]),
    )
        .prop_map(|((player, flags, buttons, held, pressed), (stick, own, state, time, dt))| Boost { player, flags, buttons, held, pressed, stick, own, state, time, dt })
        .boxed()
}

fn put_boost(seed: u64, b: &Boost) -> State {
    let mut s = put_burn(seed, [0.2, 0.1, 0.0], 1.0, b.flags, 0, [false; 4], MARK);
    s.randomise_memory(seed ^ 0xE42C, SP_AT - 0x100, 0x100);
    s.randomise_memory(seed ^ 0xE42D, OWN, 0x20);
    for i in 0..4 {
        wr(&mut s, HELD + 4 * i, b.held[i as usize]);
        wr(&mut s, PRESSED + 4 * i, b.pressed[i as usize]);
        wf(&mut s, STICK + 4 * i, b.stick[i as usize]);
    }
    wr(&mut s, BUTTONS, b.buttons);
    wr(&mut s, POD + 0x1E70, OWN);
    wb(&mut s, OWN + 0x10, b.own);
    wr(&mut s, POD + 0x210, b.state);
    wf(&mut s, POD + 0x214, b.time);
    wd(&mut s, FRAME, b.dt);
    s.ctx.gpr[A1] = u64::from(b.player);
    s
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2048))]

    /// Every state and any buttons; one controller or two; the ROM's limits or
    /// others.
    #[test]
    fn func_8006E42C(seed: u64, b in boost(), sticks in prop_oneof![1 => Just(None), 2 => prop::array::uniform4(-1.0f32..1.0).prop_map(Some)], pitch in prop::array::uniform2(0.0f64..2.0)) {
        let mut s = put_boost(seed, &b);
        for (a, x) in STICKS.into_iter().zip(sticks.into_iter().flatten()) {
            wf(&mut s, a, x);
        }
        wd(&mut s, 0x800A_D738, pitch[0]);
        wd(&mut s, 0x800A_D740, pitch[1]);
        boost_check(&s)?;
    }
}

/// Holding the button with the stick forward for over a second, then pressing
/// it: the boost; letting the stick go back or the button go starts over.
#[test]
fn func_8006E42C_sequence() {
    let mut b = Boost { player: 1, flags: 0x20_0000, buttons: 0, held: [0, 1, 0, 0], pressed: [0; 4], stick: [0.0, 1.0, 0.0, 0.0], own: 0, state: 0, time: 5.0, dt: 0.25 };
    let step = |b: &mut Boost| {
        let (after, goes) = boost_check(&put_boost(2, b)).unwrap();
        (b.state, b.time) = (word(&after, POD + 0x210), rf(&after, POD + 0x214));
        (b.state, b.time, goes)
    };
    assert_eq!(step(&mut b), (1, 0.0, 0));
    for t in [0.25, 0.5, 0.75, 1.0] {
        assert_eq!(step(&mut b), (1, t, 0));
    }
    assert_eq!(step(&mut b), (2, 1.25, 0));
    // The button may go now; the stick may not.
    b.held[1] = 0;
    assert_eq!(step(&mut b), (2, 1.25, 0));
    let mut back = b.clone();
    back.stick[1] = 0.0;
    assert_eq!(step(&mut back).0, 0);
    b.pressed[1] = 1;
    assert_eq!(step(&mut b), (0, 1.25, 1));
    // Two controllers: either's stick holds, either's button (another one)
    // sets it off.
    let mut b = Boost { buttons: 1 << 25, held: [0; 4], own: 9, ..b };
    assert_eq!(step(&mut b).0, 1);
    (b.state, b.pressed) = (2, [0, 0, 0, 0x100]);
    assert_eq!(step(&mut b), (0, 0.0, 1));
    (b.state, b.pressed) = (2, [0xFFFF, 0, 0xFFFF, 0xFEFF]);
    assert_eq!(step(&mut b).0, 2);
}

/// Exactly at the ROM's limits: the stick isn't far enough (states 0 and 1) or
/// still is (state 2); the same for the pair's stick with two controllers.
#[test]
fn func_8006E42C_limits() {
    let b = Boost { player: 1, flags: 0x20_0000, buttons: 0, held: [0, 1, 0, 0], pressed: [0; 4], stick: [0.0; 4], own: 0, state: 0, time: 0.0, dt: 0.25 };
    let state = |b: &Boost| word(&boost_check(&put_boost(2, b)).unwrap().0, POD + 0x210);
    let [pair, first, second, third] = STICKS.map(|a| rf(&put_boost(2, &b), a));
    let at = |stick: f32, state: u32| Boost { stick: [0.0, stick, 0.0, 0.0], state, ..b.clone() };
    let above = |x: f32| f32::from_bits(x.to_bits() + 1);
    assert_eq!([first, above(first)].map(|x| state(&at(x, 0))), [0, 1]);
    assert_eq!([second, above(second)].map(|x| state(&at(x, 1))), [0, 1]);
    assert_eq!([third, f32::from_bits(third.to_bits() - 1)].map(|x| state(&at(x, 2))), [2, 0]);
    // The pair's limit below the state's, which the first stick passes.
    for (sticks, on) in [([pair, 0.0, pair, 0.0], 0), ([above(pair), 0.0, 0.0, 0.0], 1), ([0.0, 0.0, above(pair), 0.0], 0)] {
        let mut s = put_boost(2, &Boost { buttons: 1 << 25, held: [0; 4], stick: sticks, ..b.clone() });
        wf(&mut s, STICKS[1], pair.min(first) - 0.01);
        assert_eq!(word(&boost_check(&s).unwrap().0, POD + 0x210), on, "{sticks:?}");
    }
    // No flag at all: not in the race.
    let (after, _) = boost_check(&put_boost(2, &Boost { flags: 0, ..at(1.0, 0) })).unwrap();
    assert_eq!(word(&after, POD + 0x210), 0);
}

// ---- func_80075BA8: the engines' sparks ----

/// `n` words from `a` on as floats between `-most` and `most`.
fn floats(s: &mut State, seed: u64, a: u32, n: u32, most: f32) {
    let mut x = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    for k in 0..n {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        wf(s, a + 4 * k, ((x >> 40) as f32 / 8_388_608.0 - 1.0) * most);
    }
}

const NOW: u32 = 0x8012_0C00;
/// When the next spark is heard.
const NEXT: u32 = 0x800A_66C8;
/// The pod's models, and what `[o + 0x1E70]` and its `+0x18` point at.
const VIEW: u32 = 0x8036_2000;

#[derive(Clone, Debug)]
struct Sparks {
    flags: u32,
    /// The models are there; `[v + 4]` isn't 0; each engine's node is there.
    models: bool,
    moved: bool,
    nodes: [bool; 2],
    now: f64,
    /// The next sound is this much ahead.
    ahead: f32,
    kind: u32,
}

fn sparks() -> BoxedStrategy<Sparks> {
    (
        (any::<u32>(), prop::bool::weighted(0.9), prop::bool::weighted(0.7), prop::array::uniform2(prop::bool::weighted(0.8))),
        (0.0f64..500.0, prop_oneof![2 => -1.0f32..1.5, 1 => 0.74f32..0.76, 1 => Just(0.0f32)], prop_oneof![1 => Just(14u32), 4 => 0u32..20]),
    )
        .prop_map(|((flags, models, moved, nodes), (now, ahead, kind))| Sparks { flags, models, moved, nodes, now, ahead, kind })
        .boxed()
}

fn put_sparks(seed: u64, c: &Sparks, t: &Table) -> State {
    let mut s = put_burn(seed, [0.1, 0.2, 0.3], 0.5, c.flags, 0, [false; 4], 0);
    put_table(&mut s, seed, t, true);
    floats(&mut s, seed, POD + 0x320, 0x700, 50.0);
    s.randomise_memory(seed ^ 0x5BA8, VIEW, 0x300);
    wr(&mut s, POD + 0x344, if c.models { VIEW } else { 0 });
    wr(&mut s, VIEW + 4, u32::from(c.moved));
    for k in 0..2 {
        let there = c.nodes[k as usize] || c.moved;
        wr(&mut s, VIEW + 0x104 + 4 * k, if there { node(1 + k) } else { 0 });
    }
    wr(&mut s, POD + 0x1E70, VIEW + 0x200);
    wr(&mut s, VIEW + 0x218, VIEW + 0x240);
    wr(&mut s, VIEW + 0x240, c.kind);
    wd(&mut s, NOW, c.now);
    wf(&mut s, NEXT, (c.now + f64::from(c.ahead)) as f32);
    s
}

fn sparks_check(s: &State, c: &Sparks) -> Result<State, TestCaseError> {
    let after = run("func_80075BA8", misc::func_80075BA8, s)?;
    let flags = if c.models { c.flags & !0x3000_0000 } else { c.flags };
    prop_assert_eq!(word(&after, POD + 0x60), flags);
    for k in 0..2 {
        let n = word(s, VIEW + 0x104 + 4 * k);
        if c.models && n != 0 {
            let on = c.flags & 0x1000_0000 << k != 0;
            prop_assert_eq!(word(&after, n + 4) & 3, if on { 3 } else { 0 });
        }
    }
    Ok(after)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1024))]

    /// Each engine sparking or not, the next sound past, near or too far
    /// ahead.
    #[test]
    fn func_80075BA8(seed: u64, c in sparks(), t in table()) {
        sparks_check(&put_sparks(seed, &c, &t), &c)?;
    }
}

/// The next sound comes half to three quarters of a second after one, and one
/// too far ahead is brought nearer, but only by the left engine.
#[test]
fn func_80075BA8_next() {
    let t = Table { nodes: core::array::from_fn(|_| Node { ty: 1, kids: vec![] }), present: [true; 8] };
    for (flags, ahead, new) in [(0x1000_0000, 0.7, false), (0x1000_0000, -0.1, true), (0x1000_0000, 0.8, true), (0x2000_0000, 0.8, false), (0x2000_0000, -0.1, true), (0, -0.1, false)] {
        let c = Sparks { flags, models: true, moved: true, nodes: [true; 2], now: 8.0, ahead, kind: 1 };
        let s = put_sparks(77, &c, &t);
        let next = rf(&sparks_check(&s, &c).unwrap(), NEXT);
        if new {
            assert!((8.5..=8.75).contains(&next), "{c:?} {next}");
        } else {
            assert_eq!(next, rf(&s, NEXT), "{c:?}");
        }
    }
}

/// Exactly at the times the C compares: nothing new yet.
#[test]
fn func_80075BA8_ties() {
    let t = Table { nodes: core::array::from_fn(|_| Node { ty: 1, kids: vec![] }), present: [true; 8] };
    for (flags, ahead) in [(0x1000_0000, 0.75), (0x1000_0000, 0.0), (0x2000_0000, 0.0)] {
        let c = Sparks { flags, models: true, moved: true, nodes: [true; 2], now: 8.0, ahead, kind: 1 };
        let s = put_sparks(77, &c, &t);
        assert_eq!(rf(&sparks_check(&s, &c).unwrap(), NEXT), rf(&s, NEXT), "{c:?}");
    }
}

// ---- func_8007C818: a trackside thing blows up ----

#[derive(Clone, Debug)]
struct Blast {
    kind: u32,
    /// The pod's flags, its speed and the frame time.
    flags: u32,
    speed: f32,
    dt: f64,
    /// What is on the stack where the model's number goes.
    left: u32,
}

fn blast() -> BoxedStrategy<Blast> {
    let kind = prop_oneof![2 => Just(0xC9u32), 2 => Just(0xCAu32), 1 => Just(0x64u32), 3 => Just(0x66u32), 1 => Just(0xD4u32), 1 => 0u32..0x100];
    (kind, any::<u32>(), -50.0f32..200.0, 0.001f64..0.2, 0u32..8).prop_map(|(kind, flags, speed, dt, left)| Blast { kind, flags, speed, dt, left }).boxed()
}

fn put_blast(seed: u64, p: &Pools, l: &Lists, t: &Table, y: &Way, b: &Blast) -> State {
    let mut s = put_way(seed, p, l, t, y);
    put_sound(&mut s, seed);
    put_table(&mut s, seed, t, true);
    for i in 0..5 {
        wr(&mut s, trigger(i) + 8, b.kind);
    }
    wr(&mut s, POD, TOSS);
    wh(&mut s, POD + 6, 0);
    wr(&mut s, POD + 0x60, b.flags);
    wf(&mut s, POD + 0x1A4, b.speed);
    wd(&mut s, FRAME, b.dt);
    wr(&mut s, SP_AT - 0xB8 + 0x94, b.left);
    s
}

/// The number of the model that comes in the stead of a thing of the kind.
fn blast_model(b: &Blast) -> u32 {
    match b.kind {
        0xCA => 1,
        0xC9 | 0x64 | 0x66 | 0xD4 => 0,
        _ => b.left,
    }
}

fn blast_check(s: &State, b: &Blast) -> Result<State, TestCaseError> {
    let after = run("func_8007C818", misc::func_8007C818, s)?;
    let t = s.ctx.gpr[A0] as u32;
    prop_assert_eq!(word(&after, t + 0xC), word(s, t + 0xC) | 3);
    prop_assert_eq!(rf(&after, t + 0x10), 0.0);
    let place = word(s, t + 0x4C);
    prop_assert_eq!(row(&after, t + 0x24), row(s, place));
    let n = node(blast_model(b));
    prop_assert_eq!(word(&after, n + 4) & 3, 3);
    prop_assert_eq!(row(&after, n + 0x40), row(s, place));
    let hit = matches!(b.kind, 0xC9 | 0xCA | 0x66) && word(s, POOL_DESCS + 0x40 + 0x24) == MARK;
    prop_assert_eq!(word(&after, POD + 0x14), word(s, POD + 0x14).wrapping_add(u32::from(hit)));
    Ok(after)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1024))]

    /// Every kind of thing, any pod.
    #[test]
    fn func_8007C818(seed: u64, p in pools(), l in lists(), t in table(), y in way(), b in blast()) {
        blast_check(&put_blast(seed, &p, &l, &t, &y, &b), &b)?;
    }
}

/// How much each kind slows the pod, what stays of its way, and the one that
/// comes eight times as large.
#[test]
fn func_8007C818_slowed() {
    let p = Pools { flagged: [[true; 4]; 2], callbacks: [0; 2] };
    let l = Lists { lists: core::array::from_fn(|_| vec![0]), flags: [0x1000_0000; 6], ends: [(4.0, 1.0); 6], keys: vec![0.0, 1.0] };
    let t = Table { nodes: core::array::from_fn(|_| Node { ty: 1, kids: vec![] }), present: [true; 8] };
    let y = Way { pick: 4, active: [(0, 0x6C); 5], place: [1.0, 2.0, 30.0], now: [5.0, 6.0, 7.0], by: [1.0, -2.0, 0.5], known: [None; 5], node: Some(5) };
    for (kind, a) in [(0xC9, Some(25.0f32)), (0xCA, Some(2.5)), (0x66, Some(2.5)), (0x64, None), (0xD4, None)] {
        for flags in [0, 0x80] {
            let b = Blast { kind, flags, speed: 100.0, dt: 0.05, left: 5 };
            let s = put_blast(3, &p, &l, &t, &y, &b);
            let after = blast_check(&s, &b).unwrap();
            let speed = rf(&after, POD + 0x1A4);
            match a {
                Some(a) => {
                    let r = 0.05 / rf(&s, 0x800A_DCB0);
                    assert!((speed - 100.0 * (1.0 - r / (r + a))).abs() < 1.0e-3, "{kind:X} {speed}");
                }
                None => assert_eq!(speed, 100.0),
            }
            let n = node(blast_model(&b));
            if kind == 0x66 && flags != 0 {
                assert_eq!([0x1C, 0x2C, 0x3C].map(|off| rf(&after, n + off)), [8.0; 3]);
            }
            let way = [0x18, 0x1C, 0x20].map(|off| rf(&after, ALONE + off));
            let k = way[0];
            assert!(k != 0.0 && (way[1] + 2.0 * k).abs() < 1.0e-3 * k.abs() && (way[2] - 0.5 * k).abs() < 1.0e-3 * k.abs(), "{way:?}");
        }
    }
}

// ---- func_8000B318: the camera's travel between two places ----

const TRAVEL: u32 = 0x800D_4B20;
const SELECTED: u32 = 0x8009_B798;
const PLACE_LIST: u32 = 0x8009_B790;
const SPOTS: u32 = 0x8034_0000;
const TARGETED: u32 = 0x8034_1000;
/// The node the camera hangs on.
const HUNG: u32 = 0x8034_2000;

fn spot(i: u32) -> u32 {
    SPOTS + 0x7C * i
}

/// The matrix of a place and three angles at `a`.
fn put_pose(s: &mut State, a: u32, v: [f32; 6]) {
    const V: u32 = 0x8034_3000;
    let mut w = s.clone();
    for (k, x) in v.into_iter().enumerate() {
        wf(&mut w, V + 4 * k as u32, x);
    }
    call_c(&mut w, 0x100, &[(A0, sext(V + 0x40)), (A1, sext(V))], imports::func_800174B8);
    for k in 0..16 {
        let x = word(&w, V + 0x40 + 4 * k);
        wr(s, a + 4 * k, x);
    }
}

#[derive(Clone, Debug)]
struct Travel {
    from: [f32; 6],
    to: [f32; 6],
    /// The camera's pose and its angles in the last step.
    was: [f32; 6],
    last: [f32; 6],
    time: f32,
    long: f32,
    dt: f64,
    target: Option<u16>,
    typed: bool,
    shown: [bool; 2],
    selected: i32,
    same: bool,
}

fn travel() -> BoxedStrategy<Travel> {
    let pose = || (prop::array::uniform3(-200.0f32..200.0), prop::array::uniform3(prop_oneof![4 => -179.0f32..179.0, 1 => Just(0.0f32), 1 => 160.0f32..179.0, 1 => -179.0f32..-160.0])).prop_map(|(p, a)| [p[0], p[1], p[2], a[0], a[1] * 0.49, a[2]]);
    (
        (pose(), pose(), pose(), prop::array::uniform6(-360.0f32..360.0)),
        (prop_oneof![3 => 0.0f32..4.0, 1 => Just(0.0f32), 1 => -1.0f32..0.0], 0.5f32..4.0, 0.0f64..0.5),
        (prop::option::weighted(0.6, prop_oneof![3 => 0u16..4, 1 => any::<u16>()]), any::<bool>(), any::<[bool; 2]>(), -1i32..4, prop::bool::weighted(0.2)),
    )
        .prop_map(|((from, to, was, last), (time, long, dt), (target, typed, shown, selected, same))| Travel { from, to, was, last, time, long, dt, target, typed, shown, selected, same })
        .boxed()
}

fn put_travel(seed: u64, c: &Travel, t: &Table) -> State {
    let mut s = state(seed);
    put_table(&mut s, seed, t, true);
    s.randomise_memory(seed ^ 0xB318, SP_AT - 0x180, 0x180);
    s.randomise_memory(seed ^ 0xB319, TRAVEL, 0x88);
    wr(&mut s, PLACE_LIST, SPOTS);
    floats(&mut s, seed ^ 1, SPOTS, 4 * 0x1F, 50.0);
    floats(&mut s, seed ^ 2, TARGETED, 0x60, 50.0);
    floats(&mut s, seed ^ 3, HUNG, 0x60, 4.0);
    let to = if c.same { 1 } else { 2 };
    put_pose(&mut s, spot(1) + 0x14, c.from);
    put_pose(&mut s, spot(to) + 0x14, c.to);
    put_pose(&mut s, TRAVEL + 0x28, c.was);
    for i in 0..4 {
        wr(&mut s, spot(i), seed as u32 | 1);
        wr(&mut s, spot(i) + 0x78, if c.shown[i as usize & 1] { node(i) } else { 0 });
    }
    wh(&mut s, TRAVEL + 4, 1);
    wh(&mut s, TRAVEL + 6, to as u16);
    for (k, x) in c.last.into_iter().enumerate() {
        wf(&mut s, TRAVEL + 8 + 4 * k as u32, x);
    }
    wf(&mut s, TRAVEL + 0x20, c.time);
    wf(&mut s, TRAVEL + 0x24, c.long);
    wh(&mut s, TRAVEL + 0x80, c.target.unwrap_or(7));
    wr(&mut s, TRAVEL + 0x84, if c.target.is_some() { TARGETED } else { 0 });
    if c.target.unwrap_or(0) > 1 {
        wr(&mut s, TARGETED, if c.typed { 0xD065 } else { 0x3064 });
    }
    wr(&mut s, SELECTED, c.selected as u32);
    wd(&mut s, FRAME, c.dt);
    s.ctx.gpr[A0] = sext(HUNG);
    s
}

fn travel_check(s: &State, c: &Travel) -> Result<State, TestCaseError> {
    let after = run("func_8000B318", misc::func_8000B318, s)?;
    let on = (f64::from(c.time) + c.dt) as f32;
    prop_assert_eq!(rf(&after, TRAVEL + 0x20), on);
    for k in 0..16 {
        prop_assert_eq!(word(&after, HUNG + 0xB0 + 4 * k), word(&after, TRAVEL + 0x28 + 4 * k));
    }
    let end = c.long <= on;
    let to = if c.same { 1 } else { 2 };
    prop_assert_eq!(word(&after, SELECTED) as i32, if end { to } else { c.selected });
    prop_assert_eq!(word(&after, spot(1)) & 1, u32::from(!end));
    if c.shown[to as usize & 1] {
        prop_assert_eq!(word(&after, node(to as u32) + 4) & 1, u32::from(!end));
    }
    Ok(after)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1024))]

    /// Any two poses and turns between them, before, at the start of and past
    /// the way; a target of each kind or none.
    #[test]
    fn func_8000B318(seed: u64, c in travel(), t in table()) {
        travel_check(&put_travel(seed, &c, &t), &c)?;
    }
}

/// Half way the camera is in the middle, turned the short way round through
/// 180 degrees; towards a target it looks at that.
#[test]
fn func_8000B318_half() {
    let t = Table { nodes: core::array::from_fn(|_| Node { ty: 1, kids: vec![] }), present: [true; 8] };
    let c = Travel {
        from: [0.0, 10.0, 0.0, 170.0, 0.0, 0.0],
        to: [10.0, 10.0, 4.0, -170.0, 0.0, 0.0],
        was: [0.0; 6],
        last: [170.0, 0.0, 0.0, 190.0, 0.0, 0.0],
        time: 1.0,
        long: 2.0,
        dt: 0.25,
        target: None,
        typed: false,
        shown: [true; 2],
        selected: -1,
        same: false,
    };
    let after = travel_check(&put_travel(5, &c, &t), &c).unwrap();
    let near = |a: [f32; 3], b: [f32; 3]| a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1.0e-2);
    let m = TRAVEL + 0x28;
    assert!(near(row(&after, m + 0x30), [5.0, 10.0, 2.0]), "{:?}", row(&after, m + 0x30));
    assert!(near(row(&after, m + 0x10), [0.0, -1.0, 0.0]), "{:?}", row(&after, m + 0x10));
    assert!(near(row(&after, TRAVEL + 8), [170.0, 0.0, 0.0]) && near(row(&after, TRAVEL + 0x14), [190.0, 0.0, 0.0]));
    // From the start `b`'s angles go by `a`'s instead.
    let c0 = Travel { time: 0.0, last: [0.0; 6], ..c.clone() };
    let after = travel_check(&put_travel(5, &c0, &t), &c0).unwrap();
    assert!(near(row(&after, TRAVEL + 0x14), [190.0, 0.0, 0.0]));
    let c = Travel { target: Some(1), ..c };
    let mut s = put_travel(5, &c, &t);
    put3(&mut s, TARGETED, [5.0, 90.0, 2.0]);
    let after = travel_check(&s, &c).unwrap();
    assert!(near(row(&after, m + 0x10), [0.0, 1.0, 0.0]) && near(row(&after, m + 0x30), [5.0, 10.0, 2.0]));
}

/// The travel ends when its time is exactly up.
#[test]
fn func_8000B318_ends() {
    let t = Table { nodes: core::array::from_fn(|_| Node { ty: 1, kids: vec![] }), present: [true; 8] };
    let c = Travel { from: [0.0; 6], to: [10.0, 0.0, 0.0, 0.0, 0.0, 0.0], was: [0.0; 6], last: [0.0; 6], time: 1.75, long: 2.0, dt: 0.25, target: None, typed: false, shown: [true; 2], selected: -1, same: false };
    let after = travel_check(&put_travel(5, &c, &t), &c).unwrap();
    assert_eq!((rf(&after, TRAVEL + 0x20), word(&after, SELECTED)), (2.0, 2));
}

// ---- func_8007CD50: a trigger's event begins ----

const WALKERS: u32 = 0x8036_8000;
/// A node with two animations, of the kinds 8 and 9.
const LIVELY: u32 = 0x8036_9000;
const CMAN: u32 = 0x634D_616E;
const EVENT: u32 = SP_AT - 0x1F0;

fn anim(k: u32) -> u32 {
    LIVELY + 0x100 + 0x140 * k
}

#[derive(Clone, Debug)]
struct Event {
    kind: u16,
    timer: f32,
    /// The rates of its two walkers, those there.
    walkers: [Option<f32>; 2],
    /// Its element's node: none, one of the table's, the lively one.
    node: Option<u32>,
    rates: [f32; 2],
    /// The second pool is the cameras'.
    camera: bool,
}

/// (The kinds that go along a spline are in depth5_80042970.rs and depth22_80027150.rs.)
const EVENTS: [u16; 14] = [100, 101, 102, 103, 105, 107, 201, 202, 212, 213, 304, 306, 307, 312];

fn event() -> BoxedStrategy<Event> {
    let kind = prop_oneof![
        12 => prop::sample::select(EVENTS.to_vec()),
        2 => prop::sample::select(vec![108u16, 314, 501]),
        1 => prop::sample::select(vec![0u16, 0xFFFB, 99, 109, 200, 204, 214, 215, 300, 301, 302, 313, 315, 502, 899, 901])
    ];
    let rate = || prop_oneof![4 => -30.0f32..30.0, 1 => Just(0.0f32), 1 => Just(-0.0f32)];
    let timer = prop_oneof![2 => 0.0f32..6.0, 2 => 3.0f32..9.0, 1 => Just(3.0f32)];
    (kind, timer, prop::array::uniform2(prop::option::weighted(0.75, rate())), prop_oneof![1 => Just(None), 2 => (0u32..8).prop_map(Some), 2 => Just(Some(8u32))], prop::array::uniform2(rate()), any::<bool>())
        .prop_map(|(kind, timer, walkers, node, rates, camera)| Event { kind, timer, walkers, node, rates, camera })
        .boxed()
}

fn put_event(seed: u64, p: &Pools, l: &Lists, t: &Table, y: &Way, b: &Blast, v: &Event) -> State {
    let mut s = put_blast(seed, p, l, t, y, b);
    s.randomise_memory(seed ^ 0xCD50, EVENT - 0x100, 0x2F0);
    wr(&mut s, EVENT - 0xB8 + 0x94, b.left);
    s.randomise_memory(seed ^ 0xCD51, WALKERS, 0x400);
    s.randomise_memory(seed ^ 0xCD52, LIVELY, 0x400);
    if v.camera {
        for at in (0..4).map(|i| elem(1, i)).chain([POOL_DESCS + 0x40]) {
            wr(&mut s, at, CMAN);
        }
    }
    let e = trigger(y.pick);
    wf(&mut s, e + 0x10, v.timer);
    for (k, rate) in (0..).zip(v.walkers) {
        let w = WALKERS + 0x200 * k;
        wr(&mut s, e + 0x40 + 4 * k, if rate.is_some() { w } else { 0 });
        wf(&mut s, w + 0x110, rate.unwrap_or(0.0));
    }
    let r = record(y.pick);
    wh(&mut s, r + 0x24, v.kind);
    // (314 and 501 take the node's matrix.)
    let n = if matches!(v.kind, 314 | 501) { Some(v.node.unwrap_or(8)) } else { v.node };
    wr(&mut s, r + 0x20, n.map_or(0, |k| if k < 8 { node(k) } else { LIVELY }));
    for (off, x) in [(0, 0xD065), (0x14, 0)] {
        wr(&mut s, LIVELY + off, x);
    }
    for k in 0..2 {
        let o = anim(k);
        let flags = word(&s, o + 0x100) & 0x7FFF_FFF0 | (8 + k);
        (wr(&mut s, o + 0x100, flags), wr(&mut s, o + 0x124, LIVELY), wf(&mut s, o + 0x110, v.rates[k as usize]));
        wr(&mut s, 0x800A_F4C0 + 4 * k, o);
        // (An element made of the node starts them: its key times are looked through.)
        (wr(&mut s, o + 0x104, l.keys.len() as u32), wr(&mut s, o + 0x11C, KEYS));
    }
    wr(&mut s, 0x8009_A2A0, 2);
    s.ctx.gpr[A2] = seed.rotate_left(17);
    s
}

fn event_check(s: &State, v: &Event) -> Result<State, TestCaseError> {
    let after = run("func_8007CD50", misc::func_8007CD50, s)?;
    let e = s.ctx.gpr[A0] as u32;
    let r = word(s, e + 0x4C);
    let (state, shown) = (word(s, e + 0xC), rh(s, r + 0x26));
    let late = v.timer > 3.0;
    let n = word(s, r + 0x20);
    let on = |w: u32| rf(&after, w + 0x110);
    // (Let go, an element in use is told so.)
    let told = e != ALONE && word(s, POOL_DESCS + 0x24) == MARK && word(s, e + 4) & 0x100 == 0;
    // (108 ends those of its kind, itself too, if nothing runs yet.)
    if !matches!(v.kind, 108 | 314 | 501) {
        prop_assert_eq!(word(&after, e + 0x14), u32::from(told && matches!(v.kind, 103 | 304)));
    }
    // What the lively node's animations do then.
    let lively = |clear: u32, set: u32, rate: f32| -> Result<(), TestCaseError> {
        for k in 0..2 {
            let o = anim(k);
            let flags = word(s, o + 0x100);
            let was = v.rates[k as usize];
            let want = if n == LIVELY { (flags & !clear | set, if was > 0.0 { -rate } else { rate }) } else { (flags, was) };
            prop_assert_eq!((word(&after, o + 0x100), on(o)), want);
        }
        Ok(())
    };
    let shook = |by: f32, most: f32| -> Result<(), TestCaseError> {
        prop_assert_eq!([0x3C, 0x40, 0x44].map(|k| word(&after, EVENT + k)), [0x5368_616B, by.to_bits(), most.to_bits()]);
        for i in 0..4 {
            let c = elem(1, i);
            let told = v.camera && word(s, POOL_DESCS + 0x40 + 0x24) == MARK && word(s, c + 4) & 0x100 == 0;
            prop_assert_eq!(word(&after, c + 0x14), word(s, c + 0x14).wrapping_add(u32::from(told)));
        }
        Ok(())
    };
    match v.kind {
        101 => {
            prop_assert_eq!(word(&after, e + 0xC), state | 1);
            if let Some(rate) = v.walkers[0] {
                prop_assert_eq!(word(&after, WALKERS + 0x100), word(s, WALKERS + 0x100) & !0x10);
                prop_assert_eq!(on(WALKERS), if !late { rate } else if rate <= 0.0 { 20.0 } else { -20.0 });
            }
            prop_assert_eq!(rf(&after, e + 0x10), if late && v.walkers[0].is_some() { 0.0 } else { v.timer });
        }
        103 | 304 => {
            prop_assert_eq!((word(&after, e + 0xC), rh(&after, r + 0x26)), (state & !1, shown | 1));
            prop_assert_eq!(word(&after, e + 4) & 0x100, 0x100);
            if v.kind == 103 && n != 0 {
                prop_assert_eq!(word(&after, n + 4) & 3, 0);
            }
            for (k, rate) in (0..).zip(v.walkers) {
                let rate = if v.kind == 304 { rate.map(|_| 1.0) } else { rate };
                prop_assert_eq!(on(WALKERS + 0x200 * k), rate.unwrap_or(0.0));
            }
        }
        105 | 312 => {
            prop_assert_eq!((word(&after, e + 0xC), rh(&after, r + 0x26), rf(&after, e + 0x10)), (state | 1, shown | 1, 0.0));
            lively(0, 0x1000_0000, 0.6)?;
            shook(rf(s, if v.kind == 105 { 0x800A_DC08 } else { 0x800A_DC0C }), 4.0)?;
        }
        213 | 306 => {
            prop_assert_eq!((word(&after, e + 0xC), rh(&after, r + 0x26)), ((state | 1) & !4, shown | 1));
            prop_assert_eq!([0x10, 0x50, 0x54].map(|k| word(&after, e + k)), [0; 3]);
            shook(0.25, 8.0)?;
        }
        307 => {
            prop_assert_eq!(word(&after, e + 0xC), state | 1);
            prop_assert_eq!(rf(&after, e + 0x10), if late && n != 0 { 0.0 } else { v.timer });
            if late {
                lively(0x10, 0, 1.0)?;
            }
        }
        100 | 102 | 108 | 201 | 202 | 212 => prop_assert_eq!(word(&after, e + 0xC), state | 3),
        314 | 501 => {}
        _ => {
            // Nothing but the 0 and the frame.
            let mut w = s.clone();
            for (off, x) in [(0x24, s.ctx.gpr[RA]), (0x20, s.ctx.gpr[S0]), (0x1F4, s.ctx.gpr[A1]), (0x1F8, s.ctx.gpr[A2])] {
                wr(&mut w, EVENT + off, x as u32);
            }
            wr(&mut w, e + 0x14, 0);
            same_memory(&after, &w)?;
        }
    }
    Ok(after)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(3072))]

    /// Every kind that needs no spline, and numbers that are none.
    #[test]
    fn func_8007CD50(seed: u64, p in pools(), l in lists(), t in table(), y in way(), b in blast(), v in event()) {
        event_check(&put_event(seed, &p, &l, &t, &y, &b, &v), &v)?;
    }
}

// ---- func_800665A4: a pod through the triggers ----

const SEAT: u32 = 0x8036_3000;

#[derive(Clone, Debug)]
struct Gate {
    kind: u16,
    flags: u16,
    turn: f32,
    long: f32,
    high: f32,
    /// Where the pod is: across in halves of the length, along the way, above in halves of the height.
    at: [f32; 3],
}

fn gate() -> BoxedStrategy<Gate> {
    let kind = prop_oneof![4 => Just(102u16), 1 => Just(104u16), 6 => prop::sample::select(EVENTS.to_vec()), 1 => Just(0u16)];
    let flags = prop_oneof![4 => Just(0u16), 3 => 0u16..0x40, 1 => any::<u16>()];
    let along = prop_oneof![2 => -60.0f32..60.0, 1 => -2.0f32..2.0];
    (kind, flags, -3.2f32..3.2, prop_oneof![8 => 1.0f32..300.0, 1 => Just(0.0f32)], 1.0f32..300.0, (-1.3f32..1.3, along, -1.3f32..1.3))
        .prop_map(|(kind, flags, turn, long, high, (a, b, c))| Gate { kind, flags, turn, long, high, at: [a, b, c] })
        .boxed()
}

/// Whether the trigger's bits let the pod be.
fn gate_waits(flags: u16, bit5: bool, speed: f32, mode: u32) -> bool {
    flags & 1 != 0 || flags & 2 != 0 && speed < 150.0 || flags & 0x20 != 0 && !bit5 || mode < 3 && flags & 4 << mode != 0
}

/// Whether the pod is in it, or none if that is near.
fn gate_entered(g: &Gate, before: f32) -> Option<bool> {
    let [across, along, above] = g.at;
    let half = g.long / 2.0;
    let near = |x: f32, by: f32| (x - by).abs() < 1.0e-3 * (1.0 + by.abs());
    let gates = matches!(g.kind, 102 | 104);
    if g.long == 0.0 {
        return Some(false);
    }
    let away = if gates { across.abs() * half } else { along.abs().hypot((across.abs() - 1.0).max(0.0) * half) };
    if near(above.abs(), 1.0) || near(away, half) || half < 0.1 || gates && (near(along, 0.0) || near(along + before, 0.0)) {
        return None;
    }
    let inside = away < half && above.abs() < 1.0;
    // (Through it, from either side.)
    Some(inside && (!gates || (along < 0.0) != (along + before < 0.0)))
}

#[derive(Clone, Debug)]
struct Through {
    seed: u64,
    p: Pools,
    l: Lists,
    t: Table,
    y: Way,
    b: Blast,
    v: Event,
    gates: Vec<Gate>,
    before: [f32; 3],
    speed: f32,
    mode: u32,
}

fn through() -> BoxedStrategy<Through> {
    ((any::<u64>(), pools(), lists(), table()), (way(), blast(), event()), (prop::collection::vec(gate(), 0..6), prop::array::uniform3(-80.0f32..80.0), 0.0f32..300.0, 0u32..4))
        .prop_map(|((seed, p, l, t), (y, b, v), (gates, before, speed, mode))| Through { seed, p, l, t, y, b, v, gates, before, speed, mode })
        .boxed()
}

/// The pod and the triggers' list; whether the pod is in each, or none if that is near.
fn put_through(c: &mut Through) -> (State, Vec<Option<bool>>) {
    let (b, v) = (&c.b, &c.v);
    let mut s = put_event(c.seed, &c.p, &c.l, &c.t, &c.y, b, v);
    s.randomise_memory(c.seed ^ 0x65A4, SP_AT - 0x100, 0x100);
    // The scene an element's place is looked for in.
    wr(&mut s, 0x8011_AC8C, if c.seed & 1 != 0 { node(0) } else { 0 });
    let now = c.y.now;
    put3(&mut s, POD + 0x50, now);
    put3(&mut s, POD + 0x16C, [0, 1, 2].map(|k| now[k] + c.before[k]));
    (wf(&mut s, POD + 0x1A0, c.speed), wr(&mut s, POD + 0x1E70, SEAT), wr(&mut s, SEAT + 0x78, c.mode));
    let many = c.gates.len();
    let mut want = vec![];
    for (i, g) in c.gates.iter_mut().enumerate() {
        let (r, e) = (record(i as u32), trigger(i as u32));
        let (sin, cos) = g.turn.sin_cos();
        // (How far along the pod was before.)
        let was = c.before[0] * cos + c.before[1] * sin;
        let waits = gate_waits(g.flags, b.flags & 0x20 != 0, c.speed, c.mode);
        if g.kind == 104 && !waits && gate_entered(g, was) != Some(false) {
            // (What that begins is func_80070764's test's.)
            g.kind = 102;
        }
        let half = g.long / 2.0;
        let [across, along, above] = g.at;
        put3(&mut s, r, [now[0] - along * cos - across * half * sin, now[1] - along * sin + across * half * cos, now[2] - above * g.high / 2.0]);
        for (off, x) in [(0xC, cos), (0x10, sin), (0x14, 0.0), (0x18, g.long), (0x1C, g.high)] {
            wf(&mut s, r + off, x);
        }
        (wh(&mut s, r + 0x24, g.kind), wh(&mut s, r + 0x26, g.flags));
        wr(&mut s, r + 0x28, if i + 1 < many { record(i as u32 + 1) } else { 0 });
        wr(&mut s, r + 0x20, v.node.map_or(0, |k| if k < 8 { node(k) } else { LIVELY }));
        (wr(&mut s, e + 8, g.kind.into()), wr(&mut s, e + 0x14, 0xABCDE));
        wf(&mut s, e + 0x10, v.timer);
        for (k, rate) in (0..).zip(v.walkers) {
            wr(&mut s, e + 0x40 + 4 * k, if rate.is_some() { WALKERS + 0x200 * k } else { 0 });
        }
        want.push(if waits { Some(false) } else { gate_entered(g, was) });
    }
    (s.ctx.gpr[A0], s.ctx.gpr[A1]) = (sext(POD), if many == 0 { 0 } else { sext(record(0)) });
    (s, want)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(3072))]

    #[test]
    fn func_800665A4(c in through()) {
        let mut c = c;
        let (s, want) = put_through(&mut c);
        let after = run("func_800665A4", misc::func_800665A4, &s)?;
        // (An element let go is taken again.)
        if c.gates.iter().any(|g| matches!(g.kind, 103 | 304)) {
            return Ok(());
        }
        for (i, want) in (0u32..4).zip(want) {
            let e = trigger(i);
            // Without an element of its own it takes another, and with bit 1 it is done with.
            let there = word(&s, e + 4) & 0x100 == 0;
            if let (true, Some(want)) = (there, want) {
                let begun = word(&after, e + 0x14) == 0;
                prop_assert_eq!(begun, want && word(&s, e + 0xC) & 2 == 0, "{} {:?}", i, c.gates[i as usize]);
            }
        }
    }
}

// ---- func_80066A80: the ground under a pod ----

const GROUND: u32 = 0x8036_4000;
const GROUND_NODE: u32 = 0x8036_4100;

#[derive(Clone, Debug)]
struct Under {
    /// The ground's halfword, its kinds, the bits off and on; no words; no ground.
    says: u16,
    kinds: u32,
    marks: [u32; 3],
    there: [bool; 2],
    /// The pod's `+0x60`, `+0x64`.
    flags: [u32; 2],
    asked: [f32; 3],
    /// The triggers are the ground's, the track's.
    whose: [bool; 2],
    test: [bool; 3],
    far: i32,
}

fn under() -> BoxedStrategy<Under> {
    let few = || prop_oneof![2 => any::<u32>(), 2 => (any::<u32>(), any::<u32>()).prop_map(|(a, b)| a & b), 3 => (0u32..32).prop_map(|k| 1 << k), 1 => Just(0u32)];
    let near = |x: Vec<f32>, by: f32| prop_oneof![1 => prop::sample::select(x), 3 => 0.0f32..by];
    (
        (any::<u16>(), few(), any::<[u32; 3]>(), [prop::bool::weighted(0.9), prop::bool::weighted(0.9)]),
        (few(), few(), (near(vec![0.0, 200.0, 199.9, 0.1], 210.0), near(vec![1.0, 0.75, 0.1], 1.2), near(vec![1.0, 0.2], 1.2)).prop_map(|(a, b, c)| [a, b, c])),
        (prop::array::uniform2(prop::bool::weighted(0.2)), prop::array::uniform3(prop::bool::weighted(0.7)), prop_oneof![3 => 0i32..2000, 1 => 998i32..1003, 1 => any::<i32>()]),
    )
        .prop_map(|((says, kinds, marks, there), (a, b, asked), (whose, test, far))| Under { says, kinds, marks, there, flags: [a, b], asked, whose, test, far })
        .boxed()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(3072))]

    #[test]
    fn func_80066A80(c in through(), u in under()) {
        let mut c = c;
        c.b.flags = u.flags[0];
        let (mut s, _) = put_through(&mut c);
        let first = if c.gates.is_empty() { 0 } else { record(0) };
        for (a, v) in [
            (POD + 0x64, u.flags[1]),
            (POD + 0x26C, u.marks[2]),
            (POD + 0x140, if u.there[0] { GROUND_NODE } else { 0 }),
            (GROUND_NODE + 4, if u.there[1] { GROUND } else { 0 }),
            (GROUND, u32::from(u.says) << 16 | c.seed as u32 & 0xFFFF),
            (GROUND + 0x2C, u.kinds),
            (GROUND + 0x34, u.marks[0]),
            (GROUND + 0x38, u.marks[1]),
            (GROUND + 0x3C, if u.whose[0] { first } else { 0 }),
            (0x800A_66D4, if u.whose[1] { first } else { 0 }),
            (0x8009_B7D8, 0xFFFF_DFFF | u32::from(u.test[0]) << 13),
            (0x800D_7700, 0xFFFF_FEFF | u32::from(u.test[1]) << 8),
            (0x800D_76F0, 0xFFFF_FF7F | u32::from(u.test[2]) << 7),
            (POD + 0x1998, u.far as u32),
        ] {
            wr(&mut s, a, v);
        }
        put3(&mut s, POD + 0x240, u.asked);
        let after = run("func_80066A80", misc::func_80066A80, &s)?;
        if u.whose != [false; 2] && first != 0 {
            return Ok(());
        }
        let [mut a, mut b] = [u.flags[0], u.flags[1] & 0xFF63_FB1E];
        let mut want = [if a >> 25 & 1 != 0 { (75.0 - c.speed).max(0.0) } else { 0.0 }, 1.0, 1.0];
        let kind = |k: u32| u.there == [true; 2] && u.kinds >> k & 1 != 0;
        let mut out = false;
        if u.there == [true; 2] {
            let bit = |x: bool, k: u32| u32::from(x) << k;
            b |= bit(u.says & 0x10 != 0, 7) | bit(u.says & 0x20 != 0, 10) | bit(kind(13), 18) | bit(kind(14), 19) | bit(kind(15), 20) | bit(kind(12), 6) | bit(kind(29), 5);
            b |= bit(kind(17) && a & 0x80 != 0 && b >> 26 & 1 == 0, 23) | bit(kind(10), 0);
            if u.test == [true; 3] {
                a ^= 1 << 25;
            }
            a |= bit(kind(0), 25);
            out = kind(1) && a >> 25 & 1 != 0;
            if out {
                a = a & !(1 << 25) | 1 << 26;
            }
            if kind(4) || kind(3) && a >> 25 & 1 != 0 {
                a &= !(1 << 23);
            }
            if kind(2) {
                want[0] = 200.0;
            }
            if kind(3) || kind(4) {
                want[1] = if kind(4) { 0.1 } else { 0.75 };
            }
            if kind(5) && b >> 25 & 1 == 0 {
                want[2] = 0.2;
            }
            prop_assert_eq!(word(&after, POD + 0x26C), (u.marks[2] & !u.marks[0] | u.marks[1]) & !0xFF);
        }
        if out {
            let [now, before] = [0x50, 0x16C].map(|off| row(&s, POD + off));
            prop_assert_eq!(row(&after, POD + 0x1B8), [0, 1, 2].map(|k| now[k] - before[k]));
            prop_assert_eq!((row(&after, POD + 0x1C4), rf(&after, POD + 0x228)), ([0.0; 3], 3.0));
        }
        let near = u.far < 1000 || a & 0x20 != 0 || b >> 26 & 1 != 0;
        if near && b >> 19 & 1 != 0 && b & 0x200 == 0 {
            a |= 0x1000;
        }
        prop_assert_eq!([word(&after, POD + 0x60), word(&after, POD + 0x64)], [a, b]);
        for (k, by) in [25.0 * c.b.dt, c.b.dt / 2.0, c.b.dt / 2.0].into_iter().enumerate() {
            let (was, to) = (u.asked[k], want[k]);
            let moved = if was < to { ((f64::from(was) + by) as f32).min(to) } else { ((f64::from(was) - by) as f32).max(to) };
            prop_assert_eq!(rf(&after, POD + 0x240 + 4 * k as u32), if was == to { was } else { moved });
        }
        prop_assert_eq!(word(&after, POD + 0x250), 0);
    }
}
