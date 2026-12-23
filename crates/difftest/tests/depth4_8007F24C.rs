//! A walker moved along its spline to a point (func_8007F24C) and a pod's
//! way from its spline (func_800808E0), game::misc. Recompiled C vs Rust
//! with the callees as C. The models replay the callees' C on a copy of the
//! state in the same order with the same arguments (and the s registers and
//! callee-saved FPRs the port holds), adding the functions' own loads and
//! stores; whole RDRAM (and the registers `compare` checks) is compared.

// Tests are named after the functions (func_8007F24C), capitals included.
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

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[2] * b[2] + (a[0] * b[0] + a[1] * b[1])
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

// ---- func_8007F24C: a walker moved to a point ----

const STEP: [u32; 2] = [0x800A_DC54, 0x800A_DC58];

/// Forward and backward steps, and whether each way ended by standing still.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Steps {
    ahead: u32,
    back: u32,
    stuck: bool,
}

/// None if it takes more than `limit` steps (it might never end).
fn nearest_model(s: &State, limit: u32) -> Option<(State, Steps)> {
    let fr = SP_AT - 0xA0;
    let mut w = s.clone();
    saves(&mut w, s, 0xA0, &[(0x44, RA), (0x30, S0), (0x34, S1), (0x38, S2), (0x3C, S3), (0x40, S4)]);
    for (off, r) in [(0x18, 20), (0x20, 22), (0x28, 24)] {
        put_f64(&mut w, fr + off, s.ctx.fpr[r].u64);
    }
    let (at, p) = (s.ctx.gpr[A0] as u32, s.ctx.gpr[A1] as u32);
    let mat = fr + 0x58;
    (w.ctx.gpr[S1], w.ctx.gpr[S2], w.ctx.gpr[S3], w.ctx.gpr[S4]) = (sext(at), sext(p), sext(mat), 0);
    let frame = |w: &mut State| call_c(w, 0xA0, &[(A0, sext(at)), (A1, sext(mat))], imports::func_8003B02C);
    // How far along the frame's direction: the point, the walker.
    let along = |w: &State| {
        let d = row(w, mat + 0x10);
        let (x, o) = (row(w, p), row(w, mat + 0x30));
        (d[2] * x[2] + (x[0] * d[0] + x[1] * d[1]), dot(o, d))
    };
    frame(&mut w);
    let mut n = Steps::default();
    let by = rf(s, STEP[0]);
    loop {
        w.ctx.gpr[S0] = 1;
        w.ctx.fpr[24].set_fl(by);
        let (x, o) = along(&w);
        if !(o < x) {
            break;
        }
        let t = rf(&w, at + 8);
        w.ctx.gpr[S4] = 1;
        w.ctx.fpr[22].set_fl(t);
        wf(&mut w, at + 8, t + by);
        frame(&mut w);
        n.ahead += 1;
        if n.ahead > limit {
            return None;
        }
        if rf(&w, at + 8) == t {
            n.stuck = true;
            break;
        }
    }
    if n.ahead > 0 {
        return Some((w, n));
    }
    let by = rf(s, STEP[1]);
    w.ctx.fpr[24].set_fl(by);
    let mut t = rf(&w, at + 8);
    wf(&mut w, at + 8, t - by);
    frame(&mut w);
    t = rf(&w, at + 8);
    w.ctx.fpr[20].set_fl(t);
    loop {
        w.ctx.gpr[S0] = 1;
        let (x, o) = along(&w);
        if !(x < o) {
            break;
        }
        w.ctx.fpr[22].set_fl(t);
        wf(&mut w, at + 8, t - by);
        frame(&mut w);
        n.back += 1;
        if n.back > limit {
            return None;
        }
        let new = rf(&w, at + 8);
        w.ctx.fpr[20].set_fl(new);
        let same = new == t;
        t = new;
        if same {
            n.stuck = true;
            break;
        }
    }
    wf(&mut w, at + 8, t + by);
    frame(&mut w);
    Some((w, n))
}

const POINT: u32 = 0x8035_6000;

fn nearest_check(s: &State) -> Result<Option<(State, Steps)>, TestCaseError> {
    let Some((want, n)) = nearest_model(s, 400) else {
        return Ok(None);
    };
    let after = run("func_8007F24C", misc::func_8007F24C, s)?;
    same_memory(&after, &want)?;
    Ok(Some((after, n)))
}

/// A walk on a chain of points a few units apart, the walker in the middle.
fn chained() -> BoxedStrategy<Walk> {
    (walk(), prop::array::uniform3(-50.0f32..50.0), prop::array::uniform3(-10.0f32..10.0), prop_oneof![Just(0.0f32), 0.0f32..0.02], 1u32..7, any::<bool>())
        .prop_map(|(mut wk, at, way, bend, i, closed)| {
            chain(&mut wk, at, way, bend);
            wk.idx = [i, i + 1, i + 2, i + 3];
            wk.ends = (0, 0);
            if !closed {
                // The walker stands at the chain's end.
                wk.idx = [N - 4, N - 3, N - 2, N - 1];
            }
            wk.t = wk.t.clamp(0.0, 1.0);
            wk.speed = wk.speed.clamp(-1.0, 1.0);
            wk
        })
        .boxed()
}

fn put_point(s: &mut State, seed: u64, p: [f32; 3], steps: Option<[f32; 2]>) {
    s.randomise_memory(seed ^ 0xF24C, SP_AT - 0x300, 0x300);
    put3(s, POINT, p);
    if let Some(v) = steps {
        for (a, x) in STEP.into_iter().zip(v) {
            wf(s, a, x);
        }
    }
    (s.ctx.gpr[A0], s.ctx.gpr[A1]) = (sext(WALKER), sext(POINT));
}

fn steps() -> BoxedStrategy<Option<[f32; 2]>> {
    prop_oneof![1 => Just(None), 3 => prop::array::uniform2(0.02f32..0.6).prop_map(Some), 1 => prop::array::uniform2(prop_oneof![Just(0.125f32), Just(0.25f32), Just(0.0f32)]).prop_map(Some)].boxed()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// Chains of points, the target anywhere near their middle, small and
    /// large steps, a walker that also moves by itself.
    #[test]
    fn func_8007F24C(seed: u64, wk in chained(), near in prop::array::uniform3(-3.0f32..3.0), i in 0u32..N, steps in steps()) {
        let mut s = walk_state(seed, &wk);
        let q = row(&s, pt(i) + 0x10);
        put_point(&mut s, seed, [q[0] + near[0], q[1] + near[1], q[2] + near[2]], steps);
        prop_assume!(nearest_check(&s)?.is_some());
    }

    /// Any spline (forks, flat ones); those walks that end.
    #[test]
    fn func_8007F24C_any(seed: u64, wk in walk(), p in prop::array::uniform3(-100.0f32..100.0), steps in prop::array::uniform2(0.05f32..0.6)) {
        let mut s = walk_state(seed, &wk);
        put_point(&mut s, seed, p, Some(steps));
        prop_assume!(nearest_check(&s)?.is_some());
    }
}

/// Straight along x, 10 a segment: the walker's way by hand. On its way back
/// it stops one step before the point and goes one step on again.
#[test]
fn func_8007F24C_ways() {
    let points = vec![Point { succ: vec![], pred: vec![], floats: [0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0] }; N as usize];
    let mut wk = Walk { kind: 1, points, flat: false, speed: 0.0, t: 0.5, dt: 0.0, idx: [4, 5, 6, 7], ends: (0, 0), choice: 0, k: None };
    chain(&mut wk, [0.0; 3], [10.0, 0.0, 0.0], 0.0);
    let at = |idx: [u32; 4], t: f32, x: f32| {
        let mut s = walk_state(3, &Walk { idx, t, ..wk.clone() });
        put_point(&mut s, 3, [x, 7.0, -3.0], Some([0.125, 0.25]));
        let (after, n) = nearest_check(&s).unwrap().unwrap();
        (word(&after, WALKER + 0x10), rf(&after, WALKER + 8), n)
    };
    let mid = [4, 5, 6, 7];
    let steps = |ahead, back, stuck| Steps { ahead, back, stuck };
    // Ahead: past the point, or just to it.
    assert_eq!(at(mid, 0.5, 47.0), (4, 0.75, steps(2, 0, false)));
    assert_eq!(at(mid, 0.5, 57.0), (5, 0.75, steps(10, 0, false)));
    // Back: once at least, and a step on.
    assert_eq!(at(mid, 0.5, 45.0), (4, 0.5, steps(0, 0, false)));
    assert_eq!(at(mid, 0.5, 36.0), (3, 0.75, steps(0, 3, false)));
    // The ends of the chain.
    let (i, t, n) = at([N - 2, N - 1, N - 1, N - 1], 0.5, 500.0);
    assert_eq!((i, t, n.stuck, n.back), (N - 2, 1.0, true, 0));
    let (i, t, n) = at([0, 1, 2, 3], 0.5, -50.0);
    assert_eq!((i, t, n.stuck, n.ahead), (0, 0.25, true, 0));
}

// ---- func_800808E0: a pod's way from its spline ----

const POD: u32 = WALKER - 0xAC;
const FAR: u32 = 0x800A_DC6C;

/// The state after, and whether the way was long enough for a direction.
fn aside_model(s: &State) -> (State, bool) {
    let fr = SP_AT - 0x88;
    let mut w = s.clone();
    saves(&mut w, s, 0x88, &[(0x1C, RA), (0x18, S0)]);
    let o = s.ctx.gpr[A0] as u32;
    w.ctx.gpr[S0] = sext(o);
    call_c(&mut w, 0x88, &[(A0, sext(o + 0xAC)), (A1, sext(fr + 0x24))], imports::func_8003B02C);
    let (d, at, p) = (row(&w, fr + 0x34), row(&w, fr + 0x54), row(&w, o + 0x50));
    let along = dot(p, d) - dot(at, d);
    call_c(&mut w, 0x88, &[(A0, sext(fr + 0x70)), (A1, sext(fr + 0x54)), (A2, sext(along.to_bits())), (A3, sext(fr + 0x34))], imports::func_800155EC);
    let q = row(&w, fr + 0x70);
    put3(&mut w, fr + 0x64, [p[0] - q[0], p[1] - q[1], p[2] - q[2]]);
    call_c(&mut w, 0x88, &[(A0, sext(fr + 0x64))], imports::func_800153C0);
    let l = w.ctx.fpr[0].fl();
    wf(&mut w, o + 0x124, l);
    let far = l > rf(&w, FAR);
    let by = 1.0 / l;
    let v = if far { row(&w, fr + 0x64).map(|x| x * by) } else { [0.0, 0.0, 1.0] };
    put3(&mut w, o + 0x118, v);
    (w, far)
}

fn aside_check(s: &State) -> Result<(State, bool), TestCaseError> {
    let (want, far) = aside_model(s);
    let after = run("func_800808E0", misc::func_800808E0, s)?;
    same_memory(&after, &want)?;
    Ok((after, far))
}

/// The pod of the walk at `p`.
fn put_pod(s: &mut State, seed: u64, p: [f32; 3], far: Option<f32>) {
    s.randomise_memory(seed ^ 0x8E0, SP_AT - 0x300, 0x300);
    s.randomise_memory(seed ^ 0x8E1, POD, 0xAC);
    s.randomise_memory(seed ^ 0x8E2, POD + 0x118, 0x10);
    put3(s, POD + 0x50, p);
    if let Some(x) = far {
        wf(s, FAR, x);
    }
    s.ctx.gpr[A0] = sext(POD);
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(768))]

    /// Any spline, the pod near a point of it or far off, the ROM's limit or
    /// another.
    #[test]
    fn func_800808E0(seed: u64, wk in prop_oneof![walk(), chained()], i in 0u32..N, near in prop::array::uniform3(-1.0f32..1.0), size in prop_oneof![Just(0.0f32), Just(0.1f32), Just(100.0f32)], far in prop_oneof![2 => Just(None), 1 => (0.0f32..200.0).prop_map(Some)]) {
        let mut s = walk_state(seed, &wk);
        let q = row(&s, pt(i) + 0x10);
        put_pod(&mut s, seed, [0, 1, 2].map(|k| q[k] + near[k] * size), far);
        aside_check(&s)?;
    }
}

/// Beside a straight line along x: the way by hand, and the limit.
#[test]
fn func_800808E0_beside() {
    let points = vec![Point { succ: vec![], pred: vec![], floats: [0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0] }; N as usize];
    let mut wk = Walk { kind: 1, points, flat: false, speed: 0.0, t: 0.5, dt: 0.0, idx: [4, 5, 6, 7], ends: (0, 0), choice: 0, k: None };
    chain(&mut wk, [0.0; 3], [10.0, 0.0, 0.0], 0.0);
    for (p, limit, l, v) in [
        ([47.0f32, 4.0, 0.0], 0.5f32, 4.0f32, [0.0f32, 1.0, 0.0]),
        ([40.0, 0.0, -8.0], 0.5, 8.0, [0.0, 0.0, -1.0]),
        ([40.0, 0.0, -8.0], 8.0, 8.0, [0.0, 0.0, 1.0]),
        ([40.0, 0.0, -8.0], 8.0f32.next_down(), 8.0, [0.0, 0.0, -1.0]),
        ([45.0, 0.0, 0.0], 0.5, 0.0, [0.0, 0.0, 1.0]),
    ] {
        let mut s = walk_state(3, &wk);
        put_pod(&mut s, 3, p, Some(limit));
        let (after, _) = aside_check(&s).unwrap();
        assert_eq!((rf(&after, POD + 0x124), row(&after, POD + 0x118)), (l, v), "{p:?} {limit}");
    }
}
