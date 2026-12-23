//! A view's camera on the track beside its pod (func_80042970), a pod's
//! place on the starting grid (func_8005F33C), a computer pod steered along
//! its spline (func_8006AF48), a pod put on its spline again (func_800704A8),
//! the things that fall ahead of a pod (func_8007E988) and a way of the track
//! measured (func_8007F914), game::misc. Recompiled C vs Rust with the callees
//! as C: whole RDRAM and the registers (`compare`), models that replay the
//! callees' C on a copy of the state in the same order, and cases worked out by
//! hand.

// Tests are named after the functions (func_8005F948), capitals included.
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

fn bits(x: f32) -> u64 {
    sext(x.to_bits())
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[2] * b[2] + (a[0] * b[0] + a[1] * b[1])
}

// ---- func_80042970: a view's camera beside its pod ----

const POD: u32 = WALKER - 0xAC;
const VIEW: u32 = 0x8036_0000;
/// The shortest step squared (a double) and the step.
const LEAST: u32 = 0x800A_AC98;
const STEP: u32 = 0x800A_ACA0;
const TEST: u32 = 0x5465_7374;
const POOL_LIST: u32 = 0x8030_A000;

/// The state the C should leave, and how far the pod is behind the walker in
/// steps (none without a pod).
fn beside_model(s: &State) -> (State, Option<f32>) {
    const F: u32 = 0x158;
    let fr = SP_AT - F;
    let mut w = s.clone();
    saves(&mut w, s, F, &[(0x1C, RA), (0x18, S0)]);
    let o = s.ctx.gpr[A0] as u32;
    w.ctx.gpr[S0] = sext(o);
    let p = word(s, o + 0xF4);
    if p == 0 {
        call_c(&mut w, F, &[(A0, sext(TEST)), (A1, 0)], imports::func_8003F714);
        let found = w.ctx.gpr[V0] as u32;
        wr(&mut w, o + 0xF4, found);
        return (w, None);
    }
    let copy = |w: &mut State, to: u32, from: u32| call_c(w, F, &[(A0, sext(to)), (A1, sext(from))], imports::func_800156DC);
    wr(&mut w, fr + 0x154, p);
    copy(&mut w, fr + 0xCC, p + 0x20);
    let z = rf(&w, fr + 0x104) + rf(&w, p + 0x250);
    wf(&mut w, fr + 0x104, z);
    for off in (0..0x30).step_by(4) {
        let v = word(&w, p + 0xAC + off);
        wr(&mut w, o + 0x84 + off, v);
    }
    wr(&mut w, o + 0x88, 0);
    wr(&mut w, fr + 0x2C, o + 0xB4);
    wr(&mut w, fr + 0x30, o + 0x84);
    call_c(&mut w, F, &[(A0, sext(o + 0x84)), (A1, sext(o + 0xB4))], imports::func_8003B02C);
    call_c(&mut w, F, &[(A0, sext(o + 0x84)), (A1, sext(fr + 0x8C)), (A2, bits(-0.01))], imports::func_8003B184);
    let at = row(&w, o + 0xE4);
    let back = row(&w, fr + 0xBC);
    let d = [back[0] - at[0], back[1] - at[1], back[2] - at[2]];
    put3(&mut w, fr + 0x74, d);
    let l = dot(d, d);
    let least = f64::from_bits(u64::from(word(s, LEAST)) << 32 | u64::from(word(s, LEAST + 4)));
    let t = if f64::from(l) > least { (dot(d, row(&w, fr + 0xFC)) - dot(d, at)) / l } else { 0.0 };
    let t = if t > 1.0 { 1.0 } else { t };
    let place = rf(&w, o + 0x8C) - rf(s, STEP) * t;
    wf(&mut w, o + 0x8C, place);
    call_c(&mut w, F, &[(A0, sext(o + 0x84)), (A1, sext(o + 0xB4))], imports::func_8003B02C);
    copy(&mut w, fr + 0x10C, o + 0xB4);
    wf(&mut w, fr + 0x144, (f64::from(z) + 5.0) as f32);
    let x = rf(&w, fr + 0x13C);
    wf(&mut w, fr + 0x13C, (f64::from(x) + 7.0) as f32);
    copy(&mut w, o + 0x20, fr + 0x10C);
    let p = word(&w, o + 0xF4);
    copy(&mut w, fr + 0x10C, p + 0x20);
    copy(&mut w, o + 0x108, fr + 0x10C);
    wf(&mut w, o + 0x2B0, 60.0);
    (w, Some(t))
}

fn beside_check(s: &State) -> Result<(State, Option<f32>), TestCaseError> {
    let (want, t) = beside_model(s);
    let after = run("func_80042970", misc::func_80042970, s)?;
    same_memory(&after, &want)?;
    Ok((after, t))
}

/// The pod's matrix, `off` from its walker's place, and its height.
fn put_pod(s: &mut State, mat: &[f32; 16], up: f32) {
    for (k, &x) in mat.iter().enumerate() {
        wf(s, POD + 0x20 + 4 * k as u32, x);
    }
    wf(s, POD + 0x250, up);
    wr(s, VIEW + 0xF4, POD);
    s.ctx.gpr[A0] = sext(VIEW);
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(768))]

    /// Any chain and any spline; the pod anywhere; the ROM's step or
    /// another, its least square near the step's.
    #[test]
    fn func_80042970(seed: u64, wk in prop_oneof![2 => chained(), 1 => walk()], ids in ids(), mat in prop::array::uniform16(-100.0f32..100.0), up in -20.0f32..20.0,
                     step in prop_oneof![1 => Just(None), 1 => (-0.05f32..0.05).prop_map(Some)],
                     least in prop_oneof![2 => Just(None), 1 => (-12i32..4).prop_map(|e| Some(2f64.powi(e)))]) {
        let mut s = placed(seed, &wk, &ids, 0);
        s.randomise_memory(seed ^ 0x2970, VIEW, 0x2C0);
        put_pod(&mut s, &mat, up);
        if let Some(x) = step {
            wf(&mut s, STEP, x);
        }
        if let Some(x) = least {
            put_f64(&mut s, LEAST, x.to_bits());
        }
        let (want, _) = beside_model(&s);
        prop_assume!(!rf(&want, VIEW + 0x8C).is_nan());
        beside_check(&s)?;
    }

    /// Without a pod: the first element of the pool "Test" with the tag 0.
    #[test]
    fn func_80042970_none(seed: u64, tags in prop::array::uniform4(0u16..2), flagged: [bool; 4], id in prop_oneof![4 => Just(TEST), 1 => any::<u32>()]) {
        let mut s = state(seed);
        s.randomise_memory(seed ^ 0x2970, VIEW, 0x2C0);
        wr(&mut s, VIEW + 0xF4, 0);
        s.ctx.gpr[A0] = sext(VIEW);
        let elem = |i: u32| POOL_LIST + 0x100 + 0x40 * i;
        s.randomise_memory(seed ^ 1, POOL_LIST, 0x200);
        for (a, v) in [(0x800A_2170, POOL_LIST), (POOL_LIST, POOL_LIST + 0x40), (POOL_LIST + 4, 0), (POOL_LIST + 0x40, id), (POOL_LIST + 0x48, 4), (POOL_LIST + 0x4C, 0x40), (POOL_LIST + 0x50, elem(0))] {
            wr(&mut s, a, v);
        }
        for i in 0..4 {
            wh(&mut s, elem(i) + 4, tags[i as usize]);
            wh(&mut s, elem(i) + 6, if flagged[i as usize] { 0x100 } else { 0 });
        }
        let (after, _) = beside_check(&s)?;
        let want = (0..4).find(|&i| id == TEST && tags[i as usize] == 0 && !flagged[i as usize]).map_or(0, elem);
        prop_assert_eq!(word(&after, VIEW + 0xF4), want);
    }
}

/// Along x by hand, 10 a segment, the walker in the middle of the segment
/// from 40 to 50: a pod 0.05 behind it (half the ROM's 0.01 of the segment)
/// takes it back by that; one far behind by no more than 0.01.
#[test]
fn func_80042970_beside() {
    for (behind, t) in [(0.0f32, 0.0f32), (0.05, 0.5), (0.1, 1.0), (3.0, 1.0), (-0.2, -2.0)] {
        let mut s = placed(3, &straight(), &vec![[0; 8]; N as usize], 0);
        s.randomise_memory(9, VIEW, 0x2C0);
        let mut mat = [0.0; 16];
        for (k, x) in [(0, 1.0), (5, 1.0), (10, 1.0), (12, 45.0 - behind), (13, 3.0), (14, 2.0)] {
            mat[k] = x;
        }
        put_pod(&mut s, &mat, 1.5);
        let (after, got) = beside_check(&s).unwrap();
        assert!((got.unwrap() - t).abs() < 1.0e-3, "{behind}: {got:?}");
        assert!((rf(&after, VIEW + 0x8C) - (0.5 - 0.01 * t)).abs() < 1.0e-4);
        // 7 further along x, 5 above the pod's raised height.
        let at = row(&after, VIEW + 0x50);
        assert!((at[0] - (45.0 - 0.1 * t + 7.0)).abs() < 1.0e-3 && at[1] == 0.0 && at[2] == 8.5, "{at:?}");
        assert_eq!([0, 4, 8].map(|k| rf(&after, VIEW + 0x138 + k)), [45.0 - behind, 3.0, 2.0]);
        assert_eq!((rf(&after, VIEW + 0x88), rf(&after, VIEW + 0x2B0)), (0.0, 60.0));
    }
}

// ---- func_8005F33C: a pod's place on the grid ----

const PLACE: u32 = WALKER - 0x34;
const ROWS: u32 = 0x800A_5A04;

/// The state the C should leave; the row, the place in it, the pods in it.
fn grid_model(s: &State) -> (State, [i32; 3]) {
    const F: u32 = 0x78;
    let fr = SP_AT - F;
    let mut w = s.clone();
    saves(&mut w, s, F, &[(0x18, S1), (0x14, S0), (0x1C, RA)]);
    let g = &s.ctx.gpr;
    let (o, mat, k) = (g[A0] as u32, g[A1] as u32, g[A2] as i32);
    (w.ctx.gpr[S0], w.ctx.gpr[S1]) = (sext(mat), g[A2]);
    let rows: Vec<i32> = (0..10).map(|i| word(s, ROWS + 4 * i) as i32).collect();
    for (i, &n) in rows.iter().enumerate() {
        wr(&mut w, fr + 0x24 + 4 * i as u32, n as u32);
    }
    let count = word(s, o + 0x1BC) as i32;
    wr(&mut w, fr + 0x4C, count as u32);
    call_c(&mut w, F, &[(A0, sext(o + 0x34)), (A1, sext(mat)), (A2, 0)], imports::func_8003B184);
    let (at, along) = (row(&w, mat + 0x30), row(&w, mat + 0x10));
    put3(&mut w, mat + 0x30, [0, 1, 2].map(|i| along[i] * -100.0 + at[i]));
    // The first row that reaches past k.
    let sum = |i: usize| rows[..=i].iter().sum::<i32>();
    let i = (0..10).find(|&i| k < sum(i)).unwrap();
    let j = k - (sum(i) - rows[i]);
    let n = rows[i] - (sum(i) - count).max(0);
    let side = j as f32 * 20.0 + (n as f32 - 1.0) * 0.5 * -20.0;
    wr(&mut w, fr + 0x20, mat + 0x30);
    wf(&mut w, fr + 0x70, side);
    for (by, r) in [(-30.0 * i as f32, mat + 0x10), (side, mat)] {
        call_c(&mut w, F, &[(A0, sext(mat + 0x30)), (A1, sext(mat + 0x30)), (A2, bits(by)), (A3, sext(r))], imports::func_800155EC);
    }
    (w, [i as i32, j, n])
}

fn grid_check(s: &State) -> Result<(State, [i32; 3]), TestCaseError> {
    let (want, seen) = grid_model(s);
    let after = run("func_8005F33C", misc::func_8005F33C, s)?;
    same_memory(&after, &want)?;
    Ok((after, seen))
}

fn put_grid(s: &mut State, seed: u64, count: i32, k: i32) {
    s.randomise_memory(seed ^ 0xF33C, SP_AT - 0x78, 0x78);
    wr(s, PLACE + 0x1BC, count as u32);
    (s.ctx.gpr[A0], s.ctx.gpr[A1], s.ctx.gpr[A2]) = (sext(PLACE), sext(MAT), sext(k as u32));
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(768))]

    /// Any spline; the ROM's rows or others; every place, a negative one too.
    #[test]
    fn func_8005F33C(seed: u64, wk in prop_oneof![walk(), chained()], ids in ids(), rows in prop_oneof![1 => Just(None), 1 => prop::array::uniform10(0i32..6).prop_map(Some)],
                     count in -2i32..40, k in prop_oneof![6 => 0i32..35, 1 => -5i32..0]) {
        let mut s = placed(seed, &wk, &ids, 0);
        for (i, n) in rows.iter().flatten().enumerate() {
            wr(&mut s, ROWS + 4 * i as u32, *n as u32);
        }
        let all: i32 = (0..10).map(|i| word(&s, ROWS + 4 * i) as i32).sum();
        prop_assume!(all > 0);
        put_grid(&mut s, seed, count, if k < 0 { k } else { k % all });
        grid_check(&s)?;
    }
}

/// Along x by hand: twelve pods in rows of 4, 3, 4 and 1; the places 30
/// apart back, 20 to the side about the middle.
#[test]
fn func_8005F33C_twelve() {
    let mut seen = vec![];
    for k in 0..12 {
        let mut s = placed(3, &straight(), &vec![[0; 8]; N as usize], 0);
        put_grid(&mut s, 5, 12, k);
        let (after, [i, j, n]) = grid_check(&s).unwrap();
        let (side, at) = (row(&after, MAT), row(&after, MAT + 0x30));
        assert_eq!(row(&after, MAT + 0x10), [1.0, 0.0, 0.0]);
        let by = 20.0 * j as f32 - 10.0 * (n - 1) as f32;
        assert_eq!(at, [45.0 - 100.0 - 30.0 * i as f32 + by * side[0], by * side[1], by * side[2]]);
        seen.push([i, j, n]);
    }
    let rows = [(0, 4), (1, 3), (2, 4), (3, 1)];
    let want: Vec<[i32; 3]> = rows.iter().flat_map(|&(i, n)| (0..n).map(move |j| [i, j, n])).collect();
    assert_eq!(seen, want);
}

// ---- func_8007E988: the things that fall ahead of a pod ----

const TIMES: u32 = 0x800A_66E0;
const PLACES: u32 = 0x8011_DC50;
const AHEAD: u32 = 0x800A_DC34;
const RANDOM: u32 = 0x8012_0C30;
const SEEDED: u32 = 0x800A_6770;

fn random(w: &mut State, frame: u32) -> f32 {
    call_c(w, frame, &[], imports::func_80082BE0);
    w.ctx.gpr[V0] as i32 as f32 / 2_147_483_648.0
}

/// The state the C should leave, and the distances ahead.
fn fall_model(s: &State) -> (State, Vec<(u32, f32)>) {
    const F: u32 = 0x110;
    let fr = SP_AT - F;
    let mut w = s.clone();
    saves(&mut w, s, F, &[(0x48, S0), (0x4C, S1), (0x50, S2), (0x54, S3), (0x58, S4), (0x5C, S5), (0x60, S6), (0x64, S7), (0x68, FP), (0x6C, RA)]);
    for k in 0..6 {
        put_f64(&mut w, fr + 0x18 + 8 * k, s.ctx.fpr[20 + 2 * k as usize].u64);
    }
    let o = s.ctx.gpr[A0] as u32;
    random(&mut w, F);
    random(&mut w, F);
    let mut seen = vec![];
    for i in 0..8 {
        if rf(s, TIMES + 4 * i) > 0.0 {
            continue;
        }
        let at = PLACES + 12 * i;
        for (r, v) in [(S0, at), (S1, TIMES + 4 * i), (S2, i), (S3, o + 0x20), (S4, o + 0xAC), (S5, o), (S6, fr + 0xC4), (S7, fr + 0x84), (FP, 8)] {
            w.ctx.gpr[r] = sext(v);
        }
        for (r, x) in [(20, -100.0f32), (22, 200.0), (24, 2_147_483_648.0), (26, 0.0), (28, 6.0), (30, 2.0)] {
            w.ctx.fpr[r].set_fl(x);
        }
        let life = random(&mut w, F) * 6.0 + 2.0;
        wf(&mut w, TIMES + 4 * i, life);
        call_c(&mut w, F, &[(A0, sext(fr + 0xC4)), (A1, sext(o + 0x20))], imports::func_800156DC);
        let far = life / 3.5 * rf(s, AHEAD) * (rf(s, o + 0x1A0) / 300.0);
        call_c(&mut w, F, &[(A0, sext(o + 0xAC)), (A1, sext(fr + 0x84)), (A2, bits(far))], imports::func_8003B184);
        let v = row(&w, fr + 0xB4);
        put3(&mut w, at, [v[0], v[1], v[2] - 8.0]);
        for k in 0..2 {
            let by = 200.0 * random(&mut w, F) + -100.0;
            wf(&mut w, at + 4 * k, v[k as usize] + by);
        }
        seen.push((i, far));
    }
    (w, seen)
}

fn fall_check(s: &State) -> Result<(State, Vec<(u32, f32)>), TestCaseError> {
    let (want, seen) = fall_model(s);
    let after = run("func_8007E988", misc::func_8007E988, s)?;
    same_memory(&after, &want)?;
    Ok((after, seen))
}

fn put_fall(s: &mut State, seed: u64, times: [f32; 8], speed: f32) {
    s.randomise_memory(seed ^ 0xE988, SP_AT - 0x110, 0x110);
    s.randomise_memory(seed ^ 0xE989, PLACES, 0x60);
    for (i, t) in times.into_iter().enumerate() {
        wf(s, TIMES + 4 * i as u32, t);
    }
    wf(s, POD + 0x1A0, speed);
    wr(s, RANDOM, (seed >> 32) as u32);
    s.rdram.mem().write_u8(SEEDED, 1);
    s.ctx.gpr[A0] = sext(POD);
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(384))]

    /// Any chain, any of the times run out; the ROM's distance or another.
    #[test]
    fn func_8007E988(seed: u64, wk in chained(), ids in ids(), times in prop::array::uniform8(prop_oneof![2 => -1.0f32..0.0, 1 => Just(0.0f32), 1 => Just(-0.0f32), 1 => 0.0f32..8.0]), speed in -600.0f32..600.0,
                     ahead in prop_oneof![1 => Just(None), 1 => (-2.0f32..2.0).prop_map(Some)]) {
        let mut s = placed(seed, &wk, &ids, 0);
        put_fall(&mut s, seed, times, speed);
        if let Some(x) = ahead {
            wf(&mut s, AHEAD, x);
        }
        fall_check(&s)?;
    }
}

/// Along x: every new one within 100 of the place ahead, 8 below, for 2 to 8
/// seconds; the others stay.
#[test]
fn func_8007E988_ahead() {
    let mut s = placed(4, &straight(), &vec![[0; 8]; N as usize], 0);
    put_fall(&mut s, 0x1234_5678_9ABC_DEF0, [-1.0, 3.0, 0.0, 1.0e-9, -0.0, 5.0, -2.0, 0.5], 450.0);
    let (after, seen) = fall_check(&s).unwrap();
    assert_eq!(seen.iter().map(|x| x.0).collect::<Vec<_>>(), [0, 2, 4, 6]);
    for i in 0..8 {
        let (life, at) = (rf(&after, TIMES + 4 * i), row(&after, PLACES + 12 * i));
        if let Some((_, far)) = seen.iter().find(|x| x.0 == i) {
            assert!((2.0..=8.0).contains(&life) && (far - life / 3.5 * 1.2 * 1.5).abs() < 1.0e-5, "{life} {far}");
            let x = 45.0 + 10.0 * far;
            assert!((at[0] - x).abs() <= 100.0 && at[1].abs() <= 100.0 && at[2] == -8.0, "{at:?}");
        } else {
            assert_eq!((life, at), (rf(&s, TIMES + 4 * i), row(&s, PLACES + 12 * i)));
        }
    }
}

// ---- func_800704A8: a pod put on its spline again ----

/// What it sets to other values than 0.
const REST: [(u32, f32); 8] = [(0x124, 1.0), (0x120, 1.0), (0x190, 32.0), (0x218, 100.0), (0x1EBC, 0.25), (0x19AC, 1.0), (0x19B4, 1.0), (0x268, 60.0)];
/// What it sets to 0 (words; vectors apart).
const ZEROS: [u32; 38] = [
    0xEC, 0xF8, 0x100, 0x10C, 0x114, 0xDC, 0x118, 0x11C, 0x110, 0x18C, 0x1A0, 0x1B0, 0x1B4, 0x1A4, 0x1A8, 0x1EC, 0x1F0, 0x228, 0x220, 0x224, 0x1F4, 0x1F8, 0x1FC, 0x200, 0x204, 0x150, 0x1ED8,
    0x250, 0x338, 0x33C, 0x340, 0x1ED4, 0x208, 0x20C, 0x264, 0x184, 0x188, 0x19B0,
];
/// The vectors: where, the z (x and y are 0).
const VECTORS: [(u32, f32); 7] = [(0x194, -1.0), (0x1B8, 0.0), (0x1C4, 0.0), (0x1D0, 0.0), (0x1DC, 0.0), (0x154, 0.0), (0x144, 1.0)];

fn again_model(s: &State) -> State {
    const F: u32 = 0x88;
    let fr = SP_AT - F;
    let mut w = s.clone();
    saves(&mut w, s, F, &[(0x20, S0), (0x24, RA), (0x8C, A1)]);
    put_f64(&mut w, fr + 0x18, s.ctx.fpr[20].u64);
    let (o, far) = (s.ctx.gpr[A0] as u32, s.ctx.gpr[A1] as u32);
    w.ctx.gpr[S0] = sext(o);
    call_c(&mut w, F, &[(A0, sext(o + 0xAC)), (A1, sext(fr + 0x48)), (A2, sext(far))], imports::func_8003B184);
    call_c(&mut w, F, &[(A0, sext(fr + 0x48)), (A1, sext(fr + 0x30))], imports::func_80016F0C);
    for off in (0..0x18).step_by(4) {
        let v = word(&w, fr + 0x30 + off);
        wr(&mut w, o + 8 + off, v);
    }
    call_c(&mut w, F, &[(A0, sext(o + 0x20)), (A1, sext(o + 8))], imports::func_800174B8);
    let bits_of = |b: &[u32]| b.iter().map(|b| 1 << b).sum::<u32>();
    wr(&mut w, o + 0x60, word(s, o + 0x60) & !bits_of(&[4, 9, 17, 19, 20, 23, 26]));
    wr(&mut w, o + 0x64, word(s, o + 0x64) & !bits_of(&[22, 23]));
    if f32::from_bits(far) < 0.0 {
        wr(&mut w, o + 0xE8, word(s, o + 0xE0));
    }
    w.ctx.fpr[20].set_u32l(0);
    for off in ZEROS {
        wr(&mut w, o + off, 0);
    }
    for (off, x) in REST {
        wf(&mut w, o + off, x);
    }
    for (off, z) in VECTORS {
        call_c(&mut w, F, &[(A0, sext(o + off)), (A1, 0), (A2, 0), (A3, bits(z))], imports::func_80015268);
    }
    wr(&mut w, fr + 0x2C, o + 0x50);
    for off in [0x16C, 0x178] {
        call_c(&mut w, F, &[(A0, sext(o + off)), (A1, sext(o + 0x50))], imports::func_80015288);
    }
    w
}

fn again_check(s: &State) -> Result<State, TestCaseError> {
    let want = again_model(s);
    let after = run("func_800704A8", misc::func_800704A8, s)?;
    same_memory(&after, &want)?;
    Ok(after)
}

fn put_again(seed: u64, wk: &Walk, ids: &[[u16; 8]], far: f32) -> State {
    let mut s = placed(seed, wk, ids, 0);
    // (All but the walker.)
    s.randomise_memory(seed ^ 0x4A8, POD, 0xAC);
    s.randomise_memory(seed ^ 0x4A9, POD + 0xDC, 0x1EE0 - 0xDC);
    (s.ctx.gpr[A0], s.ctx.gpr[A1]) = (sext(POD), bits(far));
    s
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// Any spline, over any words, forwards and back.
    #[test]
    fn func_800704A8(seed: u64, wk in prop_oneof![1 => walk(), 2 => chained()], ids in ids(), far in prop_oneof![3 => -1.5f32..1.5, 1 => Just(0.0f32), 1 => Just(-0.0f32)]) {
        // (On any spline only the frame here: the way along may not end.)
        let far = if wk.ends == (0, 0) { far } else { 0.0 };
        again_check(&put_again(seed, &wk, &ids, far))?;
    }
}

/// Along x: the place and its two copies `far` segments of 10 on, the matrix
/// facing along x; back, the kept word is copied.
#[test]
fn func_800704A8_along() {
    for (far, x) in [(0.0, 45.0), (0.3, 48.0), (-0.4, 41.0)] {
        let s = put_again(7, &straight(), &vec![[0; 8]; N as usize], far);
        let after = again_check(&s).unwrap();
        for off in [8, 0x50, 0x16C, 0x178] {
            let at = row(&after, POD + off);
            assert!((at[0] - x).abs() < 1.0e-4 && at[1] == 0.0 && at[2] == 0.0, "{far} {off:#X}: {at:?}");
        }
        let way = row(&after, POD + 0x30);
        assert!((way[0] - 1.0).abs() < 1.0e-3 && way[1].abs() < 1.0e-3 && way[2].abs() < 1.0e-3, "{way:?}");
        let kept = word(&s, POD + if far < 0.0 { 0xE0 } else { 0xE8 });
        assert_eq!(word(&after, POD + 0xE8), kept);
    }
}

// ---- func_8006AF48: a computer pod steered along its spline ----

/// The least way ahead, how much it changes, and between which squares of the
/// distance it stays.
const AHEAD_K: [u32; 4] = [0x800A_D5BC, 0x800A_D5C4, 0x800A_D5C8, 0x800A_D5CC];

#[derive(Clone, Debug)]
struct Steer {
    /// The matrix's three rows and the place.
    rows: [[f32; 3]; 4],
    to: [f32; 3],
    ahead: f32,
    flags: u32,
    /// `[o + ..]` for 0x1EC, 0x1F0, 0x208, 0x21C, 0x220, 0x2EC.
    turns: [f32; 6],
    limits: Option<[f32; 2]>,
}

fn steer() -> BoxedStrategy<Steer> {
    let r = || prop::array::uniform3(-1.0f32..1.0).prop_filter("a direction", |v| dot(*v, *v) > 0.01);
    (
        (r(), r(), r(), prop::array::uniform3(-80.0f32..80.0), prop::array::uniform3(-80.0f32..80.0)),
        (prop_oneof![4 => -0.5f32..3.0, 1 => 0.0f32..0.1], any::<u32>(), prop::array::uniform5(-90.0f32..90.0), prop_oneof![2 => -1.0f32..1.0, 1 => -90.0f32..90.0]),
        prop::option::weighted(0.6, prop::array::uniform2(0.0f32..600.0)),
    )
        .prop_map(|((a, b, c, at, to), (ahead, flags, t, push), limits)| Steer { rows: [a, b, c, at], to, ahead, flags, turns: [t[0], t[1], push, t[2] * 3.0, t[3], t[4]], limits })
        .boxed()
}

fn put_steer(seed: u64, wk: &Walk, ids: &[[u16; 8]], c: &Steer) -> State {
    let mut s = placed(seed, wk, ids, 0);
    s.randomise_memory(seed ^ 0xAF48, POD, 0xAC);
    s.randomise_memory(seed ^ 0xAF49, POD + 0xDC, 0x220);
    s.randomise_memory(seed ^ 0xAF4A, VIEW, 0x10);
    for (k, r) in c.rows.into_iter().enumerate() {
        put3(&mut s, POD + 0x20 + 0x10 * k as u32, r);
        wf(&mut s, POD + 0x2C + 0x10 * k as u32, if k == 3 { 1.0 } else { 0.0 });
    }
    put3(&mut s, VIEW, c.to);
    wf(&mut s, POD + 0x104, c.ahead);
    wr(&mut s, POD + 0x60, c.flags);
    for (off, x) in [0x1EC, 0x1F0, 0x208, 0x21C, 0x220, 0x2EC].into_iter().zip(c.turns) {
        wf(&mut s, POD + off, x);
    }
    if let Some([a, b]) = c.limits {
        wf(&mut s, AHEAD_K[2], a.min(b));
        wf(&mut s, AHEAD_K[3], a.max(b));
    }
    (s.ctx.gpr[A0], s.ctx.gpr[A1]) = (sext(POD), sext(VIEW));
    s
}

fn steer_check(s: &State, c: &Steer) -> Result<State, TestCaseError> {
    let after = run("func_8006AF48", misc::func_8006AF48, s)?;
    prop_assert_eq!(row(&after, POD + 0x50), c.to);
    prop_assert_eq!(rf(&after, POD + 0x204), 0.0);
    let (least, step) = (rf(s, AHEAD_K[0]), rf(s, AHEAD_K[1]));
    let was = c.ahead.max(least).min(2.0);
    let now = rf(&after, POD + 0x104);
    prop_assert!([was, was + step, was - step].contains(&now), "{} {}", was, now);
    if c.flags & 0x400_0000 != 0 {
        prop_assert_eq!(rf(&after, POD + 0x21C), 10.0 * c.turns[5]);
    }
    let rows = [0x20, 0x30, 0x40].map(|off| row(&after, POD + off));
    // Square and of the length 1, unless the products were too short to be
    // made so (their floats rounded, or below func_800154D0's least length).
    let cross = |a: [f32; 3], b: [f32; 3]| [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
    let forward = row(&after, SP_AT - 0xC8 + 0xA4);
    let right = cross(forward, c.rows[2]);
    let up = cross(right, forward);
    if [forward, right, up].iter().any(|&v| dot(v, v) < 4.0e-4) {
        return Ok(after);
    }
    for i in 0..3 {
        prop_assert!((dot(rows[i], rows[i]) - 1.0).abs() < 1.0e-3, "{:?}", rows);
        prop_assert!(dot(rows[i], rows[(i + 1) % 3]).abs() < 1.0e-2, "{:?}", rows);
    }
    Ok(after)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1024))]

    /// Any chain and pod; the distances ahead of the ROM or others.
    #[test]
    fn func_8006AF48(seed: u64, wk in chained(), ids in ids(), c in steer()) {
        steer_check(&put_steer(seed, &wk, &ids, &c), &c)?;
    }
}

/// Along x: the pod's forward turns a fifth of the way to it; the roll goes by
/// `[o + 0x1F0]` and `[o + 0x208]` and is held at half a turn.
#[test]
fn func_8006AF48_fifth() {
    let c = Steer { rows: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [35.0, 0.0, 0.0]], to: [36.0, 1.0, 2.0], ahead: 1.0, flags: 0, turns: [0.0; 6], limits: Some([0.0, 1.0e6]) };
    let ids = vec![[0; 8]; N as usize];
    let after = steer_check(&put_steer(1, &straight(), &ids, &c), &c).unwrap();
    let long = (0.2f32 * 0.2 + 0.8 * 0.8).sqrt();
    let f = row(&after, POD + 0x30);
    assert!((f[0] - 0.2 / long).abs() < 1.0e-5 && (f[1] - 0.8 / long).abs() < 1.0e-5 && f[2].abs() < 1.0e-5, "{f:?}");
    assert_eq!(rf(&after, POD + 0x104), 1.0);
    let k = rf(&after, 0x800A_D5E0);
    for (turns, want) in [([0.0, 10.0, 0.0, 30.0, 0.0, 0.0], 20.0), ([0.0, 0.0, 0.1, 30.0, 0.0, 0.0], 80.0), ([0.0, 0.0, 1.0, 0.0, 0.0, 0.0], 180.0), ([0.0, 0.0, -1.0, 0.0, 0.0, 0.0], -180.0)] {
        let c = Steer { turns, ..c.clone() };
        let after = steer_check(&put_steer(1, &straight(), &ids, &c), &c).unwrap();
        assert!((rf(&after, POD + 0x21C) - want * k).abs() < 1.0e-3, "{turns:?} {}", rf(&after, POD + 0x21C));
    }
    // Too near and too far: longer and shorter.
    for (limits, by) in [([1.0e5, 1.0e6], 1.0), ([0.0, 1.0], -1.0)] {
        let c = Steer { limits: Some(limits), ..c.clone() };
        let s = put_steer(1, &straight(), &ids, &c);
        assert_eq!(rf(&steer_check(&s, &c).unwrap(), POD + 0x104), 1.0 + by * rf(&s, AHEAD_K[1]));
    }
}

// ---- func_8007F914: a way of the track measured ----

const PARTS: u32 = 0x8012_0408;
const TOTAL: u32 = 0x800A_6700;
const LAST: u32 = 0x800A_6704;
const LAST_FRAME: u32 = 0x8011_DCB8;
/// The parts' numbers, and the next one.
const NUMBERS: u32 = VIEW;
const NEXT_NUMBER: u32 = VIEW + 0x100;

#[derive(Clone, Debug)]
struct Way {
    steps: f32,
    fork: u32,
    /// The parts that have a place already.
    placed: Vec<(u32, f32)>,
    /// Where the fork leaves, and whether the chain is closed.
    start: f32,
    ring: Option<u16>,
    next: i16,
    last: i32,
}

fn way() -> BoxedStrategy<Way> {
    let place = prop_oneof![1 => Just(0.0f32), 4 => 0.0f32..1.0];
    (
        (prop_oneof![1 => 0.0f32..1.0, 4 => 1.0f32..5.0, 2 => (1i32..5).prop_map(|n| n as f32)], prop_oneof![2 => Just(0u32), 1 => 1u32..8]),
        (prop::collection::vec((0u32..20, place), 0..4), 0.0f32..0.9, prop::option::weighted(0.4, 0u16..N as u16)),
        (any::<i16>(), prop_oneof![3 => Just(-2i32), 1 => -4i32..20]),
    )
        .prop_map(|((steps, fork), (placed, start, ring), (next, last))| Way { steps, fork, placed, start, ring, next, last })
        .boxed()
}

fn put_parts(seed: u64, wk: &Walk, ids: &[[u16; 8]], c: &Way) -> State {
    let mut s = placed(seed, wk, ids, c.fork);
    s.randomise_memory(seed ^ 0xF914, VIEW, 0x110);
    s.randomise_memory(seed ^ 0xF915, LAST_FRAME, 0x40);
    for i in 0..24 {
        wf(&mut s, PARTS + 8 * i, -1.0);
        wf(&mut s, PARTS + 8 * i + 4, -1.0);
    }
    for &(i, x) in &c.placed {
        wf(&mut s, PARTS + 8 * i, x);
    }
    if c.fork != 0 {
        wf(&mut s, PARTS + 8 * wk.idx[0], c.start);
    }
    if let Some(i) = c.ring {
        wh(&mut s, pt(N - 1), 1);
        wh(&mut s, pt(N - 1) + 4, i);
        if c.fork == 0 {
            // (It comes to a part with a place, or goes round for ever.)
            wf(&mut s, PARTS + 8 * u32::from(i), 0.0);
        }
    }
    wh(&mut s, NEXT_NUMBER, c.next as u16);
    wr(&mut s, LAST, c.last as u32);
    let g = &mut s.ctx.gpr;
    (g[A0], g[A1], g[A2], g[A3]) = (sext(WALKER), bits(c.steps), sext(NUMBERS), sext(NEXT_NUMBER));
    s
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(768))]

    /// Any chain, open or closed, from anywhere on it; a fork or not; parts
    /// with places already.
    #[test]
    fn func_8007F914(seed: u64, wk in chained(), ids in ids(), c in way()) {
        // Backwards there is no way either.
        let wk = Walk { speed: wk.speed.abs(), ..wk };
        let s = put_parts(seed, &wk, &ids, &c);
        // From the last point the way has no length: 0 / 0.
        prop_assume!(wk.idx[0] < N - 1);
        let after = run("func_8007F914", misc::func_8007F914, &s)?;
        prop_assert_eq!(&s.rdram.as_words()[(WALKER & 0x7F_FFFF) as usize / 4..][..12], &after.rdram.as_words()[(WALKER & 0x7F_FFFF) as usize / 4..][..12]);
    }
}

/// The straight chain from its point 4 on: seven segments of 10. The last
/// step (of three) of the last one isn't counted: the way is that much
/// short. The walker's part being placed, nothing happens.
#[test]
fn func_8007F914_sevenths() {
    let c = Way { steps: 3.0, fork: 0, placed: vec![], start: 0.0, ring: None, next: 5, last: -2 };
    let ids = vec![[0; 8]; N as usize];
    let s = put_parts(1, &straight(), &ids, &c);
    let after = run("func_8007F914", misc::func_8007F914, &s).unwrap();
    let all = 70.0 - 10.0 / 3.0;
    assert!((rf(&after, TOTAL) - all).abs() < 1.0e-3, "{}", rf(&after, TOTAL));
    for i in 0..7u32 {
        let at = PARTS + 8 * (4 + i);
        let (x, long) = (rf(&after, at), rf(&after, at + 4));
        assert!((x - i as f32 * 10.0 / all).abs() < 1.0e-5 && (long - if i < 6 { 10.0 / all } else { 1.0 - 60.0 / all }).abs() < 1.0e-5, "{i} {x} {long}");
        assert_eq!(word(&after, NUMBERS + 2 * (4 + i) & !3) >> (16 * (1 - (i & 1))) & 0xFFFF, 5);
    }
    assert_eq!((word(&after, NEXT_NUMBER) >> 16, word(&after, LAST)), (6, 10));
    // Again: the part is at 0.0, so once more the same; at more, nothing.
    let mut s = after.clone();
    s.ctx = put_parts(1, &straight(), &ids, &c).ctx;
    wf(&mut s, PARTS + 8 * 4, 0.25);
    let again = run("func_8007F914", misc::func_8007F914, &s).unwrap();
    assert_eq!((word(&again, NEXT_NUMBER) >> 16, rf(&again, PARTS + 8 * 4)), (6, 0.25));
}

/// A fork from a quarter of the way to the part at three quarters; the places
/// between are a quarter of a unit (of 30) too low.
#[test]
fn func_8007F914_fork() {
    let mut ids = vec![[0; 8]; N as usize];
    for (i, p) in ids.iter_mut().enumerate() {
        p[1] = i as u16 + 10;
    }
    let c = Way { steps: 2.0, fork: 1, placed: vec![(7, 0.75)], start: 0.25, ring: None, next: 2, last: 9 };
    let s = put_parts(2, &straight(), &ids, &c);
    let after = run("func_8007F914", misc::func_8007F914, &s).unwrap();
    for (i, want) in [(14, 0.25), (5, 0.25 + 0.5 * 9.75 / 30.0), (6, 0.25 + 0.5 * 19.75 / 30.0), (7, 0.75), (8, -1.0)] {
        assert!((rf(&after, PARTS + 8 * i) - want).abs() < 1.0e-5, "{i} {}", rf(&after, PARTS + 8 * i));
    }
    assert_eq!((word(&after, TOTAL), word(&after, LAST)), (word(&s, TOTAL), 9));
}

// ---- func_8007FD98: the same by another name ----

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    /// func_8007F914's cases, the steps' high half anything.
    #[test]
    fn func_8007FD98(seed: u64, wk in chained(), ids in ids(), c in way()) {
        let wk = Walk { speed: wk.speed.abs(), ..wk };
        let mut s = put_parts(seed, &wk, &ids, &c);
        prop_assume!(wk.idx[0] < N - 1);
        let same = run("func_8007F914", misc::func_8007F914, &s)?;
        s.ctx.gpr[A1] ^= seed << 32;
        let after = run("func_8007FD98", misc::func_8007FD98, &s)?;
        prop_assert_eq!(&same.rdram.as_words()[..(SP_AT as usize & 0x7F_FFFF) / 4 - 0x400], &after.rdram.as_words()[..(SP_AT as usize & 0x7F_FFFF) / 4 - 0x400]);
    }
}

// ---- func_8007FDC0: every way of a track measured ----

/// A chain, its points' ids `names`, with forks from the points `forks` past the next.
#[derive(Clone, Debug)]
struct Net {
    kind: i16,
    names: Vec<u16>,
    forks: Vec<u32>,
    ring: bool,
    steps: f32,
    /// How many parts are cleared (more than there are points), how many ids asked for.
    parts: u32,
    asked: u32,
}

fn net() -> BoxedStrategy<Net> {
    (prop_oneof![1 => Just(1i16), 2 => prop::sample::select(vec![0i16, 2])], prop_oneof![1 => Just((0..N as u16).collect::<Vec<_>>()), 2 => prop::collection::vec(0u16..N as u16 + 2, N as usize)], prop_oneof![3 => prop::collection::btree_set(0u32..N - 4, 0..=1), 2 => prop::collection::btree_set(0u32..N - 4, 2..=4)], any::<bool>(), prop_oneof![1.5f32..5.0, (2i32..5).prop_map(|n| n as f32)], (prop_oneof![12 => 20u32..23, 1 => 0u32..3], prop_oneof![12 => Just(N), 1 => 0u32..3]))
        .prop_map(|(kind, names, forks, ring, steps, (parts, asked))| Net { kind, names, forks: forks.into_iter().collect(), ring, steps, parts, asked })
        .boxed()
}

fn put_net(seed: u64, wk: &Walk, ids: &[[u16; 8]], c: &Net) -> State {
    let mut wk = wk.clone();
    for &a in &c.forks {
        wk.points[a as usize].succ.push(a as u16 + 3);
        wk.points[a as usize + 3].pred.push(a as u16);
    }
    if c.ring {
        wk.points[N as usize - 1].succ = vec![0];
        wk.points[0].pred = vec![N as u16 - 1];
    }
    let mut s = placed(seed, &wk, ids, 0);
    s.randomise_memory(seed ^ 0xFDC0, VIEW, 0x110);
    s.randomise_memory(seed ^ 0xFDC1, LAST_FRAME, 0x40);
    s.randomise_memory(seed ^ 0xFDC2, PARTS, 8 * 24);
    // (Those that aren't cleared are read: numbers.)
    for k in 0..48u32 {
        wr(&mut s, PARTS + 4 * k, bits((seed >> (k % 40) & 0xFF) as f32 / 8.0 - 8.0) as u32);
    }
    wh(&mut s, SPLINE, c.kind as u16);
    wr(&mut s, SPLINE + 4, c.asked);
    wr(&mut s, SPLINE + 8, c.parts);
    for (i, &x) in (0..).zip(&c.names) {
        wh(&mut s, pt(i) + 0x40, x);
    }
    // (The sound is on but paused, a frame of it always due: they are counted.)
    for (a, v) in [(0x8009_A2B8, 1), (0x8009_A2C0, 1), (0x800A_26B0, 0), (0x800A_26B4, 1), (0x800B_05B0, 0)] {
        wr(&mut s, a, v);
    }
    wr(&mut s, LAST, -2i32 as u32);
    let g = &mut s.ctx.gpr;
    (g[A0], g[A1], g[A2]) = (sext(SPLINE), bits(c.steps), sext(NUMBERS));
    s
}

/// What the sound's frames ask.
fn clocks() -> impl Sized {
    (hw::install_count(vec![0x7234_5678, 0x7234_9999]), hw::install_devices(&[(hw::AI_STATUS, vec![0])]))
}

/// The number of part `i`, and how many there are.
fn number(s: &State, i: u32) -> i16 {
    (word(s, NUMBERS + 2 * i & !3) >> (16 * (1 - (i & 1)))) as i16
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1024))]

    /// Any chain, open or closed, with or without a fork, its points named in any order.
    #[test]
    fn func_8007FDC0(seed: u64, wk in chained(), ids in ids(), c in net()) {
        let s = put_net(seed, &wk, &ids, &c);
        let _clocks = clocks();
        let after = run("func_8007FDC0", misc::func_8007FDC0, &s)?;
        let next = (word(&after, SP_AT - 0xA8 + 0x5C) & 0xFFFF) as i16;
        let numbers: Vec<i16> = (0..c.parts).map(|i| number(&after, i)).collect();
        prop_assert!(numbers.iter().all(|&x| (-1..next).contains(&x)), "{:?} {}", numbers, next);
        if c.parts >= 20 {
            prop_assert_eq!(number(&after, c.parts), number(&s, c.parts));
        }
    }
}

/// The straight chain with its points named in order is one way, up to its last point, which
/// leads nowhere; one the other way round
/// is a way for each point, the last part's.
#[test]
fn func_8007FDC0_straight() {
    let _clocks = clocks();
    let ids = vec![[0; 8]; N as usize];
    let c = Net { kind: 1, names: (0..N as u16).collect(), forks: vec![], ring: false, steps: 2.0, parts: 20, asked: N };
    let after = run("func_8007FDC0", misc::func_8007FDC0, &put_net(1, &straight(), &ids, &c)).unwrap();
    assert_eq!(word(&after, SP_AT - 0xA8 + 0x5C) & 0xFFFF, 1);
    assert_eq!((0..14).map(|i| number(&after, i)).collect::<Vec<_>>(), [[0; 11].as_slice(), &[-1; 3]].concat());
    let c = Net { names: (0..N as u16).rev().collect(), ..c };
    let after = run("func_8007FDC0", misc::func_8007FDC0, &put_net(1, &straight(), &ids, &c)).unwrap();
    assert_eq!(word(&after, SP_AT - 0xA8 + 0x5C) & 0xFFFF, N - 1);
}

// ---- func_8007CD50: a trigger's events that go along the pod's spline (its others are in depth5_80050F88.rs) ----

const TRIGGER: u32 = 0x8037_8000;
const DESCRIPTOR: u32 = 0x8037_8100;
const ENTRY_BASE: u32 = 0x8037_8200;
/// The message on the screen, its mark (`~_` before it) and how long it stays.
const MESSAGE: [u32; 3] = [0x800A_498C, 0x800A_4A8C, 0x800A_4A90];

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// Falling things at once or every three seconds; a message and the pod put back.
    #[test]
    fn func_8007CD50(seed: u64, wk in chained(), ids in ids(), kind in prop::sample::select(vec![106u16, 203, 900]), times in prop::array::uniform8(prop_oneof![2 => -1.0f32..0.0, 1 => 0.0f32..8.0]), speed in -600.0f32..600.0,
                     timer in prop_oneof![2 => 0.0f32..6.0, 1 => Just(3.0f32)], text in prop::collection::vec(1u8..=255, 0..0xF0)) {
        let mut s = put_again(seed, &wk, &ids, 0.0);
        put_fall(&mut s, seed, times, speed);
        s.randomise_memory(seed ^ 0xCD50, SP_AT - 0x400, 0x420);
        s.randomise_memory(seed ^ 0xCD51, TRIGGER, 0x300);
        s.randomise_memory(seed ^ 0xCD52, MESSAGE[0], 0x10C);
        wr(&mut s, TRIGGER + 0x4C, DESCRIPTOR);
        wh(&mut s, DESCRIPTOR + 0x24, kind);
        wf(&mut s, TRIGGER + 0x10, timer);
        // A listener, and no voice there.
        wr(&mut s, misc::ENTRIES, ENTRY_BASE);
        for i in 0..16 {
            wf(&mut s, ENTRY_BASE + 0x14 + 4 * i, if i % 5 == 0 { 1.0 } else { 0.0 });
        }
        for (a, v) in [(misc::RECORDS_170 + 0x170, 0), (misc::RECORDS_170 + 0x174, 0), (misc::RECORDS_170 + 0x2E0, 0), (0x800D_697C, 8), (0x8011_3688, 1)] {
            wr(&mut s, a, v);
        }
        // (QUIRK: the message is what the stack holds.)
        for (k, b) in (0..).zip(text.iter().copied().chain([0])) {
            s.rdram.mem().write_u8(SP_AT - 0x1F0 + 0x5C + k, b);
        }
        (s.ctx.gpr[A0], s.ctx.gpr[A1]) = (sext(TRIGGER), sext(POD));
        let after = run("func_8007CD50", misc::func_8007CD50, &s)?;
        prop_assert_eq!(word(&after, TRIGGER + 0x14), 0);
        // (The first one that is out is new, if they fall.)
        let falls = times.iter().position(|&t| t <= 0.0).is_some_and(|i| rf(&after, TIMES + 4 * i as u32) >= 2.0);
        let out = times.iter().any(|&t| t <= 0.0);
        let state = word(&s, TRIGGER + 0xC);
        match kind {
            203 => {
                let now = if state & 1 == 0 { 100.0 } else { timer };
                prop_assert_eq!((falls, word(&after, TRIGGER + 0xC)), (out && now > 3.0, state | 1));
                prop_assert_eq!(rf(&after, TRIGGER + 0x10), if now > 3.0 { 0.0 } else { now });
            }
            106 => prop_assert_eq!((falls, word(&after, TRIGGER + 0xC)), (out, state)),
            _ => {
                prop_assert!(!falls && word(&after, TRIGGER + 0xC) == state);
                prop_assert_eq!([word(&after, MESSAGE[1]), word(&after, MESSAGE[2])], [u32::from(text.starts_with(b"~_")), 3.0f32.to_bits()]);
                prop_assert_eq!([0x190, 0x218, 0x1A0].map(|off| rf(&after, POD + off)), [32.0, 100.0, 0.0]);
            }
        }
    }
}
