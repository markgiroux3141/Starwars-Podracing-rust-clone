//! Walkers on a spline: a follower's start (func_8005F948), six markers
//! ahead of a pod (func_80053AD4), a trackside place's distance
//! (func_8007F430) and a pod on a new part of the track (func_800807E0),
//! game::misc. Recompiled C vs Rust with the callees as C. The models replay
//! the callees' C on a copy of the state in the same order with the same
//! arguments (and the s registers and callee-saved FPRs the port holds),
//! adding the functions' own loads and stores; whole RDRAM (and the
//! registers `compare` checks) is compared.

// Tests are named after the functions (func_8005F948), capitals included.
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

fn wh(s: &mut State, a: u32, v: u16) {
    s.rdram.mem().write_u16(a, v);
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

// ---- a spline and its walker (func_8003B02C's) ----

const SPLINE: u32 = 0x8035_0000;
const POINTS: u32 = 0x8035_1000;
const WALKER: u32 = 0x8035_4000;
const MAT: u32 = 0x8035_5000;
const N: u32 = 12;
/// The short-tangent threshold (a double).
const SHORT: u32 = 0x800A_AB00;

fn pt(i: u32) -> u32 {
    POINTS + i * 0x54
}

#[derive(Clone, Debug)]
struct Point {
    succ: Vec<u16>,
    pred: Vec<u16>,
    floats: [f32; 12],
}

#[derive(Clone, Debug)]
struct Walk {
    kind: i16,
    points: Vec<Point>,
    /// All points the same (tangents zero or rounding noise).
    flat: bool,
    speed: f32,
    t: f32,
    dt: f64,
    idx: [u32; 4],
    ends: (u32, u32),
    choice: u32,
    /// None: the ROM's threshold; Some: written.
    k: Option<f64>,
}

fn walk() -> BoxedStrategy<Walk> {
    let point = (
        prop::collection::vec(0u16..N as u16, 0..=2),
        prop::collection::vec(0u16..N as u16, 0..=3),
        prop::array::uniform12(prop_oneof![3 => -100.0f32..100.0, 1 => (-2i32..=2).prop_map(|n| n as f32), 1 => -0.01f32..0.01]),
    )
        .prop_map(|(succ, pred, floats)| Point { succ, pred, floats });
    let t = prop_oneof![
        4 => -1.5f32..2.5,
        1 => Just(0.5f32),
        1 => prop_oneof![Just(f32::from_bits(0x3EFF_FFFF)), Just(f32::from_bits(0x3F00_0001)), Just(0.0f32), Just(-0.0f32), Just(1.0f32)],
    ];
    let dt = prop_oneof![3 => 0.0f64..0.05, 2 => Just(0.0f64)];
    let speed = prop_oneof![2 => -40.0f32..40.0, 1 => Just(0.0f32)];
    let k = prop_oneof![
        3 => Just(None),
        1 => (1.0f64..2.0, -30i32..12).prop_map(|(m, e)| Some(m * 2f64.powi(e))),
        1 => Just(Some(0.0f64)),
        1 => Just(Some(-0.0f64)),
    ];
    (
        (prop_oneof![Just(0i16), Just(1i16), any::<i16>()], prop::collection::vec(point, N as usize), prop::bool::weighted(0.3)),
        (speed, t, dt),
        (prop::array::uniform4(0u32..N), (prop_oneof![Just(0u32), any::<u32>()], prop_oneof![Just(0u32), any::<u32>()])),
        // A negative choice indexes before the successor list (outside
        // the domain of func_8003ABA0).
        (0u32..4, k),
    )
        .prop_map(|((kind, points, flat), (speed, t, dt), (idx, ends), (choice, k))| Walk { kind, points, flat, speed, t, dt, idx, ends, choice, k })
        .boxed()
}

fn walk_state(seed: u64, wk: &Walk) -> State {
    let mut s = state(seed);
    s.randomise_memory(seed ^ 0xB02C, SPLINE, 0x6000);
    s.randomise_memory(seed ^ 0xB02D, MAT, 0x40);
    wh(&mut s, SPLINE, wk.kind as u16);
    wr(&mut s, SPLINE + 4, N);
    wr(&mut s, SPLINE + 0xC, POINTS);
    for (i, p) in wk.points.iter().enumerate() {
        let a = pt(i as u32);
        wh(&mut s, a, p.succ.len() as u16);
        wh(&mut s, a + 2, p.pred.len() as u16);
        for (k, &v) in p.succ.iter().enumerate() {
            wh(&mut s, a + 4 + 2 * k as u32, v);
        }
        for (k, &v) in p.pred.iter().enumerate() {
            wh(&mut s, a + 8 + 2 * k as u32, v);
        }
        let floats = if wk.flat { &wk.points[0].floats } else { &p.floats };
        for (k, &x) in floats.iter().enumerate() {
            wf(&mut s, a + 0x10 + 4 * k as u32, x);
        }
    }
    wr(&mut s, WALKER, SPLINE);
    wf(&mut s, WALKER + 4, wk.speed);
    wf(&mut s, WALKER + 8, wk.t);
    for (k, &i) in wk.idx.iter().enumerate() {
        wr(&mut s, WALKER + 0x10 + 4 * k as u32, i);
    }
    wr(&mut s, WALKER + 0x20, wk.ends.0);
    wr(&mut s, WALKER + 0x24, wk.ends.1);
    wr(&mut s, WALKER + 0x28, wk.choice);
    s.rdram.mem().write_f64(game::misc::FRAME_TIME, wk.dt);
    if let Some(k) = wk.k {
        s.rdram.mem().write_f64(SHORT, k);
    }
    (s.ctx.gpr[A0], s.ctx.gpr[A1]) = (sext(WALKER), sext(MAT));
    s
}

/// A straight chain of points from `at` along `way` (each succeeded by the
/// next one, if any), the up vectors as they were.
fn chain(wk: &mut Walk, at: [f32; 3], way: [f32; 3], bend: f32) {
    let last = wk.points.len() - 1;
    for (i, p) in wk.points.iter_mut().enumerate() {
        p.succ = if i < last { vec![i as u16 + 1] } else { vec![] };
        p.pred = if i > 0 { vec![i as u16 - 1] } else { vec![] };
        for k in 0..3 {
            // The place, the up vector (as it was) and the two handles a
            // third of the way before and after it; a little of the random
            // floats stays.
            let along = at[k] + way[k] * i as f32;
            for (j, off) in [(k, 0.0), (6 + k, -way[k] / 3.0), (9 + k, way[k] / 3.0)] {
                p.floats[j] = along + off + p.floats[j] * bend;
            }
        }
    }
    wk.flat = false;
}


fn row(s: &State, a: u32) -> [f32; 3] {
    [rf(s, a), rf(s, a + 4), rf(s, a + 8)]
}

fn put3(s: &mut State, a: u32, v: [f32; 3]) {
    for (k, x) in v.into_iter().enumerate() {
        wf(s, a + 4 * k as u32, x);
    }
}

fn put_f64(w: &mut State, a: u32, v: u64) {
    wr(w, a, (v >> 32) as u32);
    wr(w, a + 4, v as u32);
}

/// Twelve points along x, 10 a segment.
fn straight() -> Walk {
    let points = vec![Point { succ: vec![], pred: vec![], floats: [0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0] }; N as usize];
    let mut wk = Walk { kind: 1, points, flat: false, speed: 0.0, t: 0.5, dt: 0.5, idx: [4, 5, 6, 7], ends: (0, 0), choice: 0, k: None };
    chain(&mut wk, [0.0; 3], [10.0, 0.0, 0.0], 0.0);
    wk
}

/// A walk on an open chain of points a few units apart, the walker anywhere
/// on it: every way along it ends.
fn chained() -> BoxedStrategy<Walk> {
    (walk(), prop::array::uniform3(-50.0f32..50.0), prop::array::uniform3(-10.0f32..10.0), prop_oneof![Just(0.0f32), 0.0f32..0.02], 0u32..N)
        .prop_map(|(mut wk, at, way, bend, i)| {
            // (No points on top of each other.)
            let way = if way.iter().all(|x| x.abs() < 1.0) { [2.0, -1.0, 0.5] } else { way };
            chain(&mut wk, at, way, bend);
            wk.idx = std::array::from_fn(|k| (i + k as u32).min(N - 1));
            wk.ends = (0, 0);
            wk.t = wk.t.clamp(0.0, 1.0);
            wk.speed = wk.speed.clamp(-1.0, 1.0);
            wk.k = None;
            wk
        })
        .boxed()
}

/// [`walk_state`] with what the walkers' placements read as well: every next
/// point a point, the segment ids `ids` (+0x42, by the way through the
/// forks), and the walker's way `fork`.
fn placed(seed: u64, wk: &Walk, ids: &[[u16; 8]], fork: u32) -> State {
    let mut s = walk_state(seed, wk);
    s.randomise_memory(seed ^ 0xF430, SP_AT - 0x400, 0x420);
    for i in 0..N {
        for k in 0..2 {
            let v = wk.points[i as usize].succ.get(k as usize).copied().unwrap_or((i as u16 + 1).min(N as u16 - 1));
            wh(&mut s, pt(i) + 4 + 2 * k, v);
        }
        for (k, &v) in ids[i as usize].iter().enumerate() {
            wh(&mut s, pt(i) + 0x42 + 2 * k as u32, v);
        }
    }
    wr(&mut s, WALKER + 0x2C, fork);
    s
}

fn ids() -> BoxedStrategy<Vec<[u16; 8]>> {
    prop::collection::vec(prop::array::uniform8(0u16..20), N as usize).boxed()
}

// ---- func_8005F948: a follower at its spline's start ----

const FOLLOWER: u32 = WALKER - 0x34;
const SPEED: u32 = 0x800A_D090;

fn start_check(s: &State) -> Result<State, TestCaseError> {
    let o = s.ctx.gpr[A0] as u32;
    let mut w = s.clone();
    saves(&mut w, s, 0x20, &[(0x14, RA)]);
    for off in [0x38, 0x3C, 0x40, 0x54, 0x58, 0x5C, 0x60] {
        wr(&mut w, o + off, 0);
    }
    let spline = word(s, o + 0x2C);
    wr(&mut w, o + 0x34, spline);
    wr(&mut w, SP_AT, o);
    call_c(&mut w, 0x20, &[(A0, sext(o + 0x34)), (A1, 0)], imports::func_8003B250);
    wr(&mut w, SP_AT - 0x20 + 0x18, o + 0x34);
    call_c(&mut w, 0x20, &[(A0, sext(o + 0x34)), (A1, sext(o + 0x64)), (A2, 0)], imports::func_8003B184);
    let v = word(s, SPEED);
    wr(&mut w, o + 0x38, v);
    let after = run("func_8005F948", misc::func_8005F948, s)?;
    same_memory(&after, &w)?;
    Ok(after)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// Any spline, over any words; the ROM's speed or another.
    #[test]
    fn func_8005F948(seed: u64, wk in prop_oneof![walk(), chained()], ids in ids(), speed in prop_oneof![Just(None), any::<u32>().prop_map(Some)]) {
        let mut s = placed(seed, &wk, &ids, 0);
        s.randomise_memory(seed ^ 0xF948, FOLLOWER, 0xC0);
        wr(&mut s, FOLLOWER + 0x2C, SPLINE);
        if let Some(v) = speed {
            wr(&mut s, SPEED, v);
        }
        s.ctx.gpr[A0] = sext(FOLLOWER);
        start_check(&s)?;
    }
}

/// Along x: the walker and its frame at the first point (the points after
/// the next one only on a spline of the kind 0, whose curve starts at the
/// second of four).
#[test]
fn func_8005F948_first() {
    for (kind, next, x) in [(0, [0, 1, 2, 3], 10.0), (1, [0, 1, 0, 0], 0.0)] {
        let mut s = placed(3, &Walk { kind, ..straight() }, &vec![[0; 8]; N as usize], 0);
        s.randomise_memory(9, FOLLOWER, 0xC0);
        wr(&mut s, FOLLOWER + 0x2C, SPLINE);
        wf(&mut s, SPEED, 1.5);
        s.ctx.gpr[A0] = sext(FOLLOWER);
        let after = start_check(&s).unwrap();
        assert_eq!([0, 4, 8, 0xC].map(|k| word(&after, FOLLOWER + 0x44 + k)), next);
        assert_eq!([0, 4, 8].map(|k| rf(&after, FOLLOWER + 0x38 + k)), [1.5, 0.0, 0.0]);
        assert_eq!(row(&after, FOLLOWER + 0x94), [x, 0.0, 0.0]);
    }
}

// ---- func_80053AD4: six markers ahead of a pod ----

const POD: u32 = WALKER - 0xAC;
const MARKS: u32 = 0x8035_7000;
const OWNER: u32 = 0x8035_7100;
/// The first distance, the next two steps, the others.
const DISTANCES: [u32; 3] = [0x800A_CE94, 0x800A_CE98, 0x800A_CE9C];
const NODES: u32 = 0x8036_0000;

fn node(k: u32) -> u32 {
    NODES + 0x200 * k
}

/// The type of a node whose children's bytes are set.
const LEAF: u32 = 0x3064;
/// A group's.
const GROUP: u32 = 0x5065;

/// The material of the child `i` of the leaf at `a`; its colour (`+0xC`,
/// none for the third child) follows.
fn material(a: u32, i: u32) -> u32 {
    a + 0x100 + 0x40 * i
}

/// Node `k` (0..12) of the type `ty`: a leaf has `n` children with
/// materials; a group the leaf `k + 6`.
fn put_node(s: &mut State, seed: u64, k: u32, ty: u32, n: u32) {
    let a = node(k);
    s.randomise_memory(seed ^ u64::from(k) << 32, a, 0x200);
    wr(s, a, ty);
    if ty == LEAF {
        wr(s, a + 0x14, n);
        wr(s, a + 0x18, a + 0x80);
        for i in 0..n {
            wr(s, a + 0x80 + 4 * i, a + 0x90 + 0x10 * i);
            wr(s, a + 0x90 + 0x10 * i, material(a, i));
            wr(s, material(a, i) + 0xC, if i == 2 { 0 } else { material(a, i) + 0x10 });
        }
    } else if ty == GROUP {
        wr(s, a + 0x14, 1);
        wr(s, a + 0x18, a + 0x80);
        wr(s, a + 0x80, node(k + 6));
    }
}

fn markers_model(s: &State) -> (State, [f32; 7]) {
    const F: u32 = 0x280;
    let fr = SP_AT - F;
    let mut w = s.clone();
    saves(&mut w, s, F, &[(0x40, S0), (0x44, S1), (0x48, S2), (0x4C, S3), (0x50, S4), (0x54, RA)]);
    for k in 0..3 {
        put_f64(&mut w, fr + 0x28 + 8 * k, s.ctx.fpr[20 + 2 * k as usize].u64);
    }
    let (a, b) = (s.ctx.gpr[A0] as u32, s.ctx.gpr[A1] as u32);
    let [first, near, far] = DISTANCES.map(|a| rf(s, a));
    let pod = word(s, b + 0x84);
    for (r, v) in [(S0, fr + 0x140), (S2, fr + 0x280), (S3, b), (S4, a)] {
        w.ctx.gpr[r] = sext(v);
    }
    w.ctx.fpr[22].set_fl(far);
    w.ctx.fpr[24].set_fl(near);
    let mut d = first;
    let mut all = [0.0; 7];
    for (i, seen) in all.iter_mut().enumerate() {
        let mat = sext(fr + 0xC0 + 0x40 * i as u32);
        w.ctx.gpr[S1] = mat;
        w.ctx.fpr[20].set_fl(d);
        call_c(&mut w, F, &[(A0, sext(pod + 0xAC)), (A1, mat), (A2, sext(d.to_bits()))], imports::func_8003B184);
        *seen = d;
        d += if i < 2 { near } else { far };
    }
    w.ctx.fpr[20].set_fl(d);
    w.ctx.gpr[S4] = 0x18;
    for i in 0..6 {
        let n = sext(word(&w, a + 0x10 + 4 * i));
        let mat = sext(fr + 0xC0 + 0x40 * i);
        for (r, v) in [(S1, mat), (S2, sext(a + 4 * i)), (S3, u64::from(4 * i))] {
            w.ctx.gpr[r] = v;
        }
        call_c(&mut w, F, &[(A0, n), (A1, mat)], imports::func_80017BA8);
        w.ctx.gpr[S0] = n;
        wr(&mut w, fr + 0x10, 2);
        call_c(&mut w, F, &[(A0, n), (A1, 2), (A2, 3), (A3, 0x10)], imports::func_800181BC);
        for (k, v) in [0xFF, 0, u32::MAX].into_iter().enumerate() {
            wr(&mut w, fr + 0x10 + 4 * k as u32, v);
        }
        call_c(&mut w, F, &[(A0, n), (A1, u64::MAX), (A2, u64::MAX), (A3, 0)], imports::func_8000EA4C);
    }
    (w, all)
}

fn markers_check(s: &State) -> Result<(State, [f32; 7]), TestCaseError> {
    let (want, d) = markers_model(s);
    let after = run("func_80053AD4", misc::func_80053AD4, s)?;
    same_memory(&after, &want)?;
    Ok((after, d))
}

fn put_markers(s: &mut State, seed: u64, kinds: [(u32, u32); 6], distances: Option<[f32; 3]>) {
    s.randomise_memory(seed ^ 0x3AD4, SP_AT - 0x600, 0x600);
    for (k, (ty, n)) in kinds.into_iter().enumerate() {
        put_node(s, seed, k as u32, ty, n);
        put_node(s, seed, k as u32 + 6, LEAF, 1 + n % 3);
        wr(s, MARKS + 0x10 + 4 * k as u32, node(k as u32));
    }
    if let Some(d) = distances {
        for (a, x) in DISTANCES.into_iter().zip(d) {
            wf(s, a, x);
        }
    }
    wr(s, OWNER + 0x84, POD);
    (s.ctx.gpr[A0], s.ctx.gpr[A1]) = (sext(MARKS), sext(OWNER));
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(384))]

    /// Chains of points, the ROM's distances or others; nodes of every type.
    #[test]
    fn func_80053AD4(seed: u64, wk in chained(), ids in ids(), kinds in prop::array::uniform6((prop_oneof![3 => Just(LEAF), 1 => Just(GROUP), 1 => Just(0x3065u32), 1 => Just(0u32)], 0u32..4)),
                     distances in prop_oneof![1 => Just(None), 2 => prop::array::uniform3(-0.5f32..0.9).prop_map(Some)]) {
        let mut s = placed(seed, &wk, &ids, 0);
        put_markers(&mut s, seed, kinds, distances);
        markers_check(&s)?;
    }
}

/// Along x by hand: the places by the distances (in segments of 10), the
/// markers shown and coloured.
#[test]
fn func_80053AD4_places() {
    let mut s = placed(3, &Walk { t: 0.0, idx: [1, 2, 3, 4], ..straight() }, &vec![[0; 8]; N as usize], 0);
    put_markers(&mut s, 3, [(LEAF, 2); 6], Some([0.25, 0.5, 0.75]));
    let (after, d) = markers_check(&s).unwrap();
    assert_eq!(d, [0.25, 0.75, 1.25, 2.0, 2.75, 3.5, 4.25]);
    for k in 0..6 {
        let n = node(k);
        let x = rf(&after, n + 0x1C + 0x24);
        assert!((x - (10.0 + 10.0 * d[k as usize])).abs() < 0.01, "{k}: {x}");
        assert_eq!(word(&after, n + 4) & 3, 3);
        for i in 0..2 {
            let (at, was) = (material(n, i) + 0x30, |a| word(&s, a));
            assert_eq!(word(&after, at), was(at) & 0xFFFF_0000 | 0x00FF);
            assert_eq!(word(&after, at + 4), was(at + 4) & 0x00FF_FFFF);
        }
    }
}

// ---- func_8007F430: a trackside place's distance ----

/// The callees' steps along the spline: a hundredth in the ROM, larger ones
/// here mostly (a way of twelve points takes a while).
fn put_steps(s: &mut State, v: Option<f32>) {
    if let Some(v) = v {
        for a in [0x800A_DC54, 0x800A_DC58, 0x800A_DC64, 0x800A_DC68] {
            wf(s, a, v);
        }
    }
}

fn steps() -> BoxedStrategy<Option<f32>> {
    prop_oneof![1 => Just(None), 14 => (0.05f32..0.5).prop_map(Some)].boxed()
}

/// The track's parts, ten a point.
const TABLE: u32 = 0x8011_DCF8;
const PARTS: u32 = 0x8036_8000;
const HEADS: u32 = 0x8036_9000;

/// A part of the track: `[p + 4]` (none, or the first halfword there) and
/// its segment.
#[derive(Clone, Copy, Debug)]
struct Part {
    head: Option<u16>,
    segment: i16,
}

fn part() -> BoxedStrategy<Part> {
    let head = prop_oneof![1 => Just(None), 3 => any::<u16>().prop_map(|h| Some(h & !8)), 1 => any::<u16>().prop_map(|h| Some(h | 8))];
    (head, prop_oneof![8 => 1i16..10 * N as i16, 1 => Just(0i16)]).prop_map(|(head, segment)| Part { head, segment }).boxed()
}

fn part_at(k: u32) -> u32 {
    PARTS + 0x80 * k
}

fn put_parts(s: &mut State, seed: u64, parts: &[Part]) {
    s.randomise_memory(seed ^ 0x7E0, PARTS, 0x80 * parts.len() as u32);
    for (k, p) in parts.iter().enumerate() {
        let k = k as u32;
        wr(s, part_at(k) + 4, if p.head.is_some() { HEADS + 0x10 * k } else { 0 });
        wh(s, HEADS + 0x10 * k, p.head.unwrap_or(0));
        wh(s, part_at(k) + 0x3C, p.segment as u16);
    }
}

fn low_half(s: &State, a: u32) -> i16 {
    (word(s, a & !3) >> if a & 2 == 0 { 16 } else { 0 }) as i16
}

/// The state after, and the squared distance.
fn distance_model(s: &State) -> (State, Option<f32>) {
    const F: u32 = 0xF0;
    let fr = SP_AT - F;
    let at = |k: u32| sext(fr + k);
    let mut w = s.clone();
    saves(&mut w, s, F, &[(0x14, RA), (0xF0, A0), (0xF4, A1), (0xF8, A2), (0xFC, A3)]);
    let (o, scale) = (s.ctx.gpr[A0] as u32, f32::from_bits(s.ctx.gpr[A1] as u32));
    let spline = sext(word(s, o));
    call_c(&mut w, F, &[(A0, at(0x2C)), (A1, spline)], imports::func_8007EE4C);
    wr(&mut w, fr + 0x5C, fr + 0x2C);
    call_c(&mut w, F, &[(A0, sext(o)), (A1, 0)], imports::func_8003A568);
    let i = w.ctx.gpr[V0] as i32;
    let p = word(&w, TABLE.wrapping_add_signed(4 * ((i as f32 + rf(s, o + 8)) * scale) as i32));
    if p == 0 {
        return (w, None);
    }
    wr(&mut w, fr + 0x64, p);
    let head = word(s, p + 4);
    let segment = low_half(s, p + 0x3C);
    if head != 0 && low_half(s, head) & 8 != 0 || segment == 0 {
        return (w, None);
    }
    call_c(&mut w, F, &[(A0, at(0x2C)), (A1, segment as i64 as u64)], imports::func_8007EE98);
    call_c(&mut w, F, &[(A0, sext(o)), (A1, at(0xB0))], imports::func_8003B02C);
    let (d, p) = (row(&w, fr + 0xC0), row(&w, fr + 0xE0));
    put3(&mut w, fr + 0x20, [0, 1, 2].map(|k| d[k] * -0.5 + p[k]));
    call_c(&mut w, F, &[(A0, at(0x2C)), (A1, at(0x20))], imports::func_8007F24C);
    call_c(&mut w, F, &[(A0, at(0x2C)), (A1, at(0x70))], imports::func_8003B02C);
    let q = row(&w, fr + 0xA0);
    let [x, y, z] = [0, 1, 2].map(|k| p[k] - q[k]);
    (w, Some(x * x + y * y + z * z))
}

fn distance_check(s: &State) -> Result<(State, Option<f32>), TestCaseError> {
    let (want, d) = distance_model(s);
    let after = run("func_8007F430", misc::func_8007F430, s)?;
    same_memory(&after, &want)?;
    if let Some(d) = d {
        prop_assert_eq!(after.ctx.fpr[0].u32l(), d.to_bits());
    }
    Ok((after, d))
}

/// The table's words before and after its start.
const BEFORE: u32 = 256;

fn put_table(s: &mut State, parts: &[u32]) {
    for (k, &p) in parts.iter().enumerate() {
        wr(s, TABLE - 4 * BEFORE + 4 * k as u32, p);
    }
}

fn table() -> BoxedStrategy<Vec<u32>> {
    prop::collection::vec(prop_oneof![1 => Just(0u32), 9 => (0u32..8).prop_map(part_at)], 2 * BEFORE as usize).boxed()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(768))]

    /// Chains, the walker anywhere on it, by its point or a fork's id; every
    /// kind of part.
    #[test]
    fn func_8007F430(seed: u64, wk in chained(), ids in ids(), fork in prop_oneof![2 => Just(0u32), 1 => 1u32..8], parts in prop::collection::vec(part(), 8), table in table(),
                     scale in prop_oneof![2 => Just(10.0f32), 1 => -10.0f32..10.0], steps in steps()) {
        let mut s = placed(seed, &wk, &ids, fork);
        put_steps(&mut s, steps);
        put_parts(&mut s, seed, &parts);
        put_table(&mut s, &table);
        (s.ctx.gpr[A0], s.ctx.gpr[A1]) = (sext(WALKER), sext(scale.to_bits()));
        distance_check(&s)?;
    }
}

/// Along x, 10 a segment, by hand: which word of the table, which parts
/// count, and how far.
#[test]
fn func_8007F430_ways() {
    let go = |t: f32, scale: f32, slot: u32, part: Part| {
        let mut s = placed(3, &Walk { t, ..straight() }, &vec![[0; 8]; N as usize], 0);
        put_parts(&mut s, 3, &[part]);
        put_table(&mut s, &[0; 2 * BEFORE as usize]);
        wr(&mut s, TABLE + 4 * slot, part_at(0));
        put_steps(&mut s, Some(0.125));
        (s.ctx.gpr[A0], s.ctx.gpr[A1]) = (sext(WALKER), sext(scale.to_bits()));
        distance_check(&s).unwrap().1
    };
    let good = Part { head: None, segment: 45 };
    // At 45, the point is at 44.5: from the same segment and place it is
    // found from one step back on, at 45 again.
    assert_eq!(go(0.5, 10.0, 45, good), Some(0.0));
    assert_eq!(go(0.5, 10.0, 44, good), None);
    // From behind: the first step past 44.5 (from 32).
    let d = go(0.5, 10.0, 45, Part { head: None, segment: 32 }).unwrap();
    assert!((d - 0.75 * 0.75).abs() < 1e-3 || (d - 0.5 * 0.5).abs() < 1e-3, "{d}");
    assert_eq!(go(0.5, 2.0, 9, good), Some(0.0));
    for (head, on) in [(0u16, true), (8, false), (0xFFF7, true), (0xFFFF, false)] {
        assert_eq!(go(0.5, 10.0, 45, Part { head: Some(head), segment: 45 }).is_some(), on, "{head}");
    }
    assert_eq!(go(0.5, 10.0, 45, Part { head: None, segment: 0 }), None);
}

// ---- func_800807E0: a pod on a new part of the track ----

fn part_model(s: &State) -> (State, u64) {
    const F: u32 = 0x38;
    let fr = SP_AT - F;
    let at = |k: u32| sext(fr + k);
    let mut w = s.clone();
    saves(&mut w, s, F, &[(0x1C, RA), (0x18, S0)]);
    wr(&mut w, fr + 0x28, 0);
    let o = s.ctx.gpr[A0] as u32;
    let (now, kept) = (word(s, o + 0x140), word(s, o + 0xEC));
    if now == kept || now == 0 || kept == 0 || word(s, o + 0x64) >> 29 & 1 != 0 {
        return (w, 0);
    }
    let head = word(s, now + 4);
    if head != 0 && low_half(s, head) & 8 != 0 {
        wr(&mut w, fr + 0x28, u32::MAX);
        return (w, u64::MAX);
    }
    wr(&mut w, fr + 0x28, 1);
    w.ctx.gpr[S0] = sext(o);
    let walker = sext(o + 0xAC);
    let segment = low_half(s, now + 0x3C);
    if segment != 0 {
        call_c(&mut w, F, &[(A0, walker), (A1, segment as i64 as u64)], imports::func_8007EE98);
        call_c(&mut w, F, &[(A0, sext(o)), (A1, at(0x30)), (A2, at(0x2C)), (A3, at(0x2C))], imports::func_80080498);
    }
    wr(&mut w, fr + 0x24, o + 0xAC);
    call_c(&mut w, F, &[(A0, walker)], imports::func_80080408);
    let v = w.ctx.gpr[V0] as u32;
    wr(&mut w, o + 0xEC, v);
    call_c(&mut w, F, &[(A0, walker)], imports::func_80080350);
    let v = w.ctx.fpr[0].fl();
    wf(&mut w, o + 0xDC, v);
    for (off, f) in [(0xF4, imports::func_8007F22C as RecompFn), (0xFC, imports::func_8007F23C)] {
        call_c(&mut w, F, &[(A0, walker), (A1, sext(o + off))], f);
        let v = w.ctx.gpr[V0] as u32;
        wr(&mut w, o + off + 4, v);
    }
    (w, 1)
}

fn part_check(s: &State) -> Result<State, TestCaseError> {
    let (want, v) = part_model(s);
    let after = run("func_800807E0", misc::func_800807E0, s)?;
    same_memory(&after, &want)?;
    prop_assert_eq!(after.ctx.gpr[V0], v);
    Ok(after)
}

fn put_pod(s: &mut State, seed: u64, now: u32, kept: u32, flags: u32, p: [f32; 3], q: [f32; 3]) {
    s.randomise_memory(seed ^ 0x7E1, POD, 0xAC);
    s.randomise_memory(seed ^ 0x7E2, POD + 0xDC, 0x64);
    put3(s, POD + 0x50, p);
    put3(s, POD + 0x16C, q);
    wr(s, POD + 0x64, flags);
    wr(s, POD + 0x140, now);
    wr(s, POD + 0xEC, kept);
    s.ctx.gpr[A0] = sext(POD);
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(768))]

    /// Chains, the pod near one of the points; parts of every kind, the same
    /// as before, or none.
    #[test]
    fn func_800807E0(seed: u64, mut wk in chained(), ids in ids(), fork in prop_oneof![2 => Just(0u32), 1 => 1u32..8], parts in prop::collection::vec(part(), 8), table in table(),
                     now in prop_oneof![9 => (0u32..8).prop_map(part_at), 1 => Just(0u32)], kept in prop_oneof![9 => (0u32..8).prop_map(part_at), 1 => Just(0u32)],
                     flags in any::<u32>(), on in prop::bool::weighted(0.85), i in 0u32..N, near in prop::array::uniform3(-3.0f32..3.0), moved in prop::array::uniform3(-9.0f32..9.0), steps in steps()) {
        // (Moving by itself less than a step a frame: the way ends.)
        wk.speed *= 0.1;
        let mut s = placed(seed, &wk, &ids, fork);
        put_steps(&mut s, steps);
        put_parts(&mut s, seed, &parts);
        put_table(&mut s, &table);
        let q = row(&s, pt(i) + 0x10);
        let p = [0, 1, 2].map(|k| q[k] + near[k]);
        put_pod(&mut s, seed, now, kept, if on { flags & !(1 << 29) } else { flags }, p, [0, 1, 2].map(|k| p[k] - moved[k]));
        part_check(&s)?;
    }
}

/// What makes a part new; the walker then by the pod, and the part there
/// kept.
#[test]
fn func_800807E0_ways() {
    let go = |now: u32, kept: u32, flags: u32, part: Part| {
        let mut s = placed(3, &straight(), &vec![[0; 8]; N as usize], 0);
        put_parts(&mut s, 3, &[Part { head: None, segment: 11 }, part]);
        put_table(&mut s, &(0..2 * BEFORE).map(|k| 0x1000 + k - BEFORE).collect::<Vec<_>>());
        put_pod(&mut s, 3, now, kept, flags, [70.0, 1.0, 0.0], [69.0, 0.0, 0.0]);
        put_steps(&mut s, Some(0.125));
        let after = part_check(&s).unwrap();
        (after.ctx.gpr[V0] as i64, word(&after, POD + 0xEC), word(&after, WALKER + 0x10))
    };
    let (a, b) = (part_at(0), part_at(1));
    let good = Part { head: Some(0), segment: 65 };
    assert_eq!(go(b, a, !(1 << 29), good), (1, 0x1000 + 70, 7));
    assert_eq!(go(b, b, 0, good), (0, b, 4));
    assert_eq!(go(0, a, 0, good), (0, a, 4));
    assert_eq!(go(b, 0, 0, good), (0, 0, 4));
    assert_eq!(go(b, a, 1 << 29, good), (0, a, 4));
    assert_eq!(go(b, a, 0, Part { head: Some(8), ..good }), (-1, a, 4));
    assert_eq!(go(b, a, 0, Part { head: Some(0xFFF7), ..good }).0, 1);
    // No segment: the walker stays, the part there is taken.
    assert_eq!(go(b, a, 0, Part { segment: 0, ..good }), (1, 0x1000 + 45, 4));
}

// ---- func_80080BEC: a pod's place on the track, each frame ----

const PROGRESS: u32 = 0x8012_0408;
const TIME: u32 = 0x8012_0BF0;
/// Not negative: every part counts for the lap.
const LAPS: u32 = 0x800A_6704;

#[derive(Clone, Debug)]
struct Place {
    now: u32,
    kept: u32,
    flags: [u32; 2],
    i: u32,
    near: [f32; 3],
    moved: [f32; 3],
    /// `+0xE0`, `+0xE4`, `+0xE8`; the timer.
    progress: [f32; 3],
    timer: f32,
    behind: i16,
    ahead: i32,
    laps: u32,
    dt: f64,
    pairs: Vec<[f32; 2]>,
}

fn place() -> BoxedStrategy<Place> {
    let at = || prop_oneof![9 => (0u32..8).prop_map(part_at), 1 => Just(0u32)];
    let share = || prop_oneof![1 => Just(0.0f32), 1 => 0.95f32..1.0, 1 => 0.0f32..0.05, 3 => 0.0f32..1.0];
    (
        (at(), at(), prop::array::uniform2(any::<u32>()), prop::bool::weighted(0.5)),
        (0u32..N, prop::array::uniform3(-3.0f32..3.0), prop::array::uniform3(-9.0f32..9.0)),
        (prop::array::uniform3(share()), 0.0f32..20.0, any::<i16>(), prop_oneof![2 => 0i32..12, 1 => 190i32..205, 1 => any::<i32>()]),
        (prop_oneof![1 => Just(0u32), 1 => Just(u32::MAX)], 0.0f64..0.05, prop::collection::vec((share(), 0.0f32..0.2).prop_map(|(a, b)| [a, b]), 24)),
    )
        .prop_map(|((now, kept, flags, on), (i, near, moved), (progress, timer, behind, ahead), (laps, dt, pairs))| Place {
            now,
            kept,
            flags: [flags[0], if on { flags[1] & !(1 << 29) } else { flags[1] | 1 << 29 }],
            i,
            near,
            moved,
            progress,
            timer,
            behind,
            ahead,
            laps,
            dt,
            pairs,
        })
        .boxed()
}

fn put_place(s: &mut State, seed: u64, c: &Place) {
    let q = row(s, pt(c.i) + 0x10);
    let p = [0, 1, 2].map(|k| q[k] + c.near[k]);
    put_pod(s, seed, c.now, c.kept, c.flags[1], p, [0, 1, 2].map(|k| p[k] - c.moved[k]));
    wr(s, POD + 0x60, c.flags[0]);
    put3(s, POD + 0xE0, c.progress);
    wf(s, POD + 0x110, c.timer);
    wh(s, POD + 0x10C, c.behind as u16);
    wr(s, POD + 0x114, c.ahead as u32);
    wr(s, POD + 0x1EE4, seed as u32 | 1);
    wr(s, LAPS, c.laps);
    s.rdram.mem().write_f64(TIME, c.dt);
    for (i, p) in c.pairs.iter().enumerate() {
        wf(s, PROGRESS + 8 * i as u32, p[0]);
        wf(s, PROGRESS + 8 * i as u32 + 4, p[1]);
    }
}

fn place_check(s: &State) -> Result<State, TestCaseError> {
    let after = run("func_80080BEC", misc::func_80080BEC, s)?;
    let old = |a: u32| word(s, POD + a);
    let new = |a: u32| word(&after, POD + a);
    // The way it went, by what the function's frame holds.
    let [way, behind, ahead] = [0x2C, 0x30, 0x34].map(|k| word(&after, SP_AT - 0x38 + k));
    prop_assert_eq!(low_half(&after, POD + 0x10E), way as i16);
    let count = low_half(s, POD + 0x10C);
    prop_assert_eq!(low_half(&after, POD + 0x10C), if ahead != 0 { 0 } else { count.wrapping_add(i16::from(behind != 0)) });
    let since = old(0x114) as i32;
    prop_assert_eq!(new(0x114) as i32, if behind != 0 { 0 } else if ahead != 0 && since < 200 { since + 1 } else { since });
    prop_assert!(after.ctx.gpr[V0] <= 1);
    Ok(after)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1024))]

    /// Chains, the pod near one of the points, any parts, counts and
    /// progress.
    #[test]
    fn func_80080BEC(seed: u64, mut wk in chained(), ids in ids(), fork in prop_oneof![2 => Just(0u32), 1 => 1u32..8], parts in prop::collection::vec(part(), 8), table in table(), c in place(), steps in steps()) {
        wk.speed *= 0.1;
        let mut s = placed(seed, &wk, &ids, fork);
        put_steps(&mut s, steps);
        put_parts(&mut s, seed, &parts);
        put_table(&mut s, &table);
        put_place(&mut s, seed, &c);
        place_check(&s)?;
    }
}

/// On the straight track from point 4 to 7, back to 2, and staying; the parts
/// there and the one before kept, the lap by the progress.
#[test]
fn func_80080BEC_along() {
    let base = Place { now: 0, kept: 0, flags: [0; 2], i: 7, near: [0.0; 3], moved: [1.0, 0.0, 0.0], progress: [0.5; 3], timer: 0.0, behind: 3, ahead: 5, laps: 0, dt: 0.5, pairs: vec![[0.5, 0.0]; 24] };
    let go = |c: &Place| {
        let mut s = placed(3, &straight(), &vec![[0; 8]; N as usize], 0);
        put_table(&mut s, &(0..2 * BEFORE).map(|k| 0x1000 + k - BEFORE).collect::<Vec<_>>());
        put_place(&mut s, 3, c);
        put_steps(&mut s, Some(0.125));
        let after = place_check(&s).unwrap();
        let v = |a: u32| word(&after, POD + a);
        ((v(0xF0), v(0xEC)), low_half(&after, POD + 0x10C), v(0x114), v(0x1EE4), after.ctx.gpr[V0])
    };
    assert_eq!(go(&Place { kept: 0x1000, ..base.clone() }), ((0x1000, 0x1000 + 70), 0, 6, 0, 0));
    assert_eq!(go(&Place { kept: 0x1000 + 70, ahead: 200, ..base.clone() }), ((0x1000 + 70, 0x1000 + 70), 0, 200, 3, 0));
    let back = go(&Place { i: 2, ..base.clone() });
    assert_eq!((back.1, back.2), (4, 0));
    // Over the line with the last progress near the end: a lap.
    let lap = |pairs: [f32; 2]| go(&Place { progress: [1.0, 1.0, 0.9999], pairs: vec![pairs; 24], ..base.clone() }).4;
    assert_eq!([lap([1.0, 0.0]), lap([0.6, 0.0])], [1, 0]);
}
