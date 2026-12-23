//! A pod's walker moved along the spline to the pod (func_80080498) and the
//! places of a spline near a point (func_80080DB4), game::misc. Recompiled
//! C vs Rust with the callees as C. The models replay the callees' C on a
//! copy of the state in the same order with the same arguments (and the s
//! registers and callee-saved FPRs the port holds), adding the functions'
//! own loads and stores; whole RDRAM (and the registers `compare` checks)
//! is compared. The splines are those of depth4_8007F24C.rs.

// Tests are named after the functions (func_80080498), capitals included.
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

// ---- func_80080498: a pod's walker moved to the pod ----

const POD: u32 = WALKER - 0xAC;
const LAST: u32 = POD + 0x16C;
const OUT: u32 = 0x8035_7000;
/// The steps ahead and back.
const STEP: [u32; 2] = [0x800A_DC64, 0x800A_DC68];

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Followed {
    ahead: u32,
    back: u32,
    /// The time since the line was written.
    line: bool,
    /// It stopped at an end of the spline.
    end: bool,
}

/// None if it takes more than `limit` steps (it might never end).
fn follow_model(s: &State, limit: u32) -> Option<(State, Followed)> {
    let fr = SP_AT - 0xD8;
    let mut w = s.clone();
    saves(&mut w, s, 0xD8, &[(0x58, S6), (0x50, S4), (0x44, S1), (0x40, S0), (0x64, RA), (0x60, FP), (0x5C, S7), (0x54, S5), (0x4C, S3), (0x48, S2)]);
    for k in 0..5 {
        put_f64(&mut w, fr + 0x18 + 8 * k, s.ctx.fpr[20 + 2 * k as usize].u64);
    }
    let [o, time, ahead, behind] = [A0, A1, A2, A3].map(|r| s.ctx.gpr[r] as u32);
    let (at, mat) = (o + 0xAC, fr + 0x84);
    wr(&mut w, ahead, 0);
    wr(&mut w, behind, 0);
    let mut point = word(s, o + 0xBC);
    for (r, v) in [(S0, o), (S1, time), (S2, point), (S4, at), (S5, behind), (S6, mat), (FP, ahead)] {
        w.ctx.gpr[r] = sext(v);
    }
    let frame = |w: &mut State| call_c(w, 0xD8, &[(A0, sext(at)), (A1, sext(mat))], imports::func_8003B02C);
    let along = |w: &State, a: u32| dot(row(w, mat + 0x10), row(w, a));
    frame(&mut w);
    let (p, q) = (row(&w, o + 0x50), row(&w, o + 0x16C));
    put3(&mut w, fr + 0xC8, [p[0] - q[0], p[1] - q[1], p[2] - q[2]]);
    call_c(&mut w, 0xD8, &[(A0, sext(fr + 0xC8))], imports::func_800153C0);
    wf(&mut w, time, 0.0);
    let by = rf(s, STEP[0]);
    let dt = f64::from_bits(u64::from(word(s, misc::FRAME_TIME)) << 32 | u64::from(word(s, misc::FRAME_TIME + 4))) as f32;
    w.ctx.fpr[28].set_fl(0.0);
    w.ctx.fpr[26].set_fl(by);
    (w.ctx.gpr[S3], w.ctx.gpr[S7]) = (sext(misc::FRAME_TIME), 1);
    let mut n = Followed::default();
    let step = |w: &mut State, by: f32| {
        let t = rf(w, o + 0xB4) + by;
        wf(w, o + 0xB4, t);
        frame(w);
    };
    loop {
        let [p, q, line] = [o + 0x50, o + 0x16C, mat + 0x30].map(|a| along(&w, a));
        for (r, v) in [(20, p), (22, q), (24, line)] {
            w.ctx.fpr[r].set_fl(v);
        }
        if !(line < p) {
            break;
        }
        let since = |w: &mut State| wf(w, time, if p - q < by { 0.0 } else { dt * (line - q) / (p - q) });
        if word(&w, o + 0xCC) != 0 {
            since(&mut w);
            wr(&mut w, ahead, 1);
            (n.end, n.line) = (true, true);
            break;
        }
        step(&mut w, by);
        n.ahead += 1;
        if n.ahead > limit {
            return None;
        }
        let new = word(&w, o + 0xBC);
        if new != point && new == 0 {
            since(&mut w);
            n.line = true;
        }
        point = new;
        w.ctx.gpr[S2] = sext(point);
        wr(&mut w, ahead, 1);
    }
    if word(&w, ahead) != 0 || word(&w, o + 0xD0) != 0 {
        return Some((w, n));
    }
    let by = rf(s, STEP[1]);
    w.ctx.fpr[26].set_fl(by);
    step(&mut w, -by);
    loop {
        let [p, line] = [o + 0x50, mat + 0x30].map(|a| along(&w, a));
        for (r, v) in [(20, p), (24, line)] {
            w.ctx.fpr[r].set_fl(v);
        }
        if !(p < line) {
            break;
        }
        wr(&mut w, behind, 1);
        if word(&w, o + 0xD0) != 0 {
            break;
        }
        step(&mut w, -by);
        n.back += 1;
        if n.back > limit {
            return None;
        }
    }
    if word(&w, o + 0xD0) != 0 {
        n.end = true;
    } else {
        step(&mut w, by);
    }
    Some((w, n))
}

fn follow_check(s: &State) -> Result<Option<(State, Followed)>, TestCaseError> {
    let Some((want, n)) = follow_model(s, 400) else {
        return Ok(None);
    };
    let after = run("func_80080498", misc::func_80080498, s)?;
    same_memory(&after, &want)?;
    Ok(Some((after, n)))
}

fn put_follow(s: &mut State, seed: u64, p: [f32; 3], q: [f32; 3], steps: Option<[f32; 2]>) {
    s.randomise_memory(seed ^ 0x498, SP_AT - 0x300, 0x300);
    s.randomise_memory(seed ^ 0x499, OUT, 0x40);
    put3(s, POD + 0x50, p);
    put3(s, LAST, q);
    if let Some(v) = steps {
        for (a, x) in STEP.into_iter().zip(v) {
            wf(s, a, x);
        }
    }
    (s.ctx.gpr[A0], s.ctx.gpr[A1], s.ctx.gpr[A2], s.ctx.gpr[A3]) = (sext(POD), sext(OUT), sext(OUT + 8), sext(OUT + 0x10));
}

fn steps() -> BoxedStrategy<Option<[f32; 2]>> {
    prop_oneof![1 => Just(None), 4 => prop::array::uniform2(0.02f32..0.6).prop_map(Some), 1 => prop::array::uniform2(prop_oneof![Just(0.125f32), Just(0.25f32)]).prop_map(Some)].boxed()
}

/// A walk on a chain (closed or not) of points a few units apart, the
/// walker anywhere on it.
fn chained() -> BoxedStrategy<Walk> {
    (walk(), prop::array::uniform3(-50.0f32..50.0), prop::array::uniform3(-10.0f32..10.0), prop_oneof![Just(0.0f32), 0.0f32..0.02], 0u32..N, any::<bool>())
        .prop_map(|(mut wk, at, way, bend, i, closed)| {
            chain(&mut wk, at, way, bend);
            if closed {
                wk.points[N as usize - 1].succ = vec![0];
                wk.points[0].pred = vec![N as u16 - 1];
            }
            wk.idx = std::array::from_fn(|k| if closed { (i + k as u32) % N } else { (i + k as u32).min(N - 1) });
            wk.ends = (0, 0);
            wk.t = wk.t.clamp(0.0, 1.0);
            wk.speed = wk.speed.clamp(-1.0, 1.0);
            wk
        })
        .boxed()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(768))]

    /// Chains, open or closed, the pod near one of the points, its last place
    /// near it; those walks that end.
    #[test]
    fn func_80080498(seed: u64, wk in chained(), i in 0u32..4, near in prop::array::uniform3(-3.0f32..3.0), moved in prop::array::uniform3(-9.0f32..9.0), steps in steps()) {
        let mut s = walk_state(seed, &wk);
        let q = row(&s, pt((wk.idx[0] + N + i - 1) % N) + 0x10);
        let p = [0, 1, 2].map(|k| q[k] + near[k]);
        put_follow(&mut s, seed, p, [0, 1, 2].map(|k| p[k] - moved[k]), steps);
        prop_assume!(follow_check(&s)?.is_some());
    }

    /// Any spline (forks, flat ones); those walks that end.
    #[test]
    fn func_80080498_any(seed: u64, wk in walk(), p in prop::array::uniform3(-100.0f32..100.0), q in prop::array::uniform3(-100.0f32..100.0), steps in prop::array::uniform2(0.05f32..0.6)) {
        let mut s = walk_state(seed, &wk);
        put_follow(&mut s, seed, p, q, Some(steps));
        prop_assume!(follow_check(&s)?.is_some());
    }
}

/// Twelve points along x, 10 a segment.
fn straight() -> Walk {
    let points = vec![Point { succ: vec![], pred: vec![], floats: [0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0] }; N as usize];
    let mut wk = Walk { kind: 1, points, flat: false, speed: 0.0, t: 0.5, dt: 0.5, idx: [4, 5, 6, 7], ends: (0, 0), choice: 0, k: None };
    chain(&mut wk, [0.0; 3], [10.0, 0.0, 0.0], 0.0);
    wk
}

/// Along a straight line by hand: ahead, back, the spline's ends with the
/// time since.
#[test]
fn func_80080498_ways() {
    let wk = straight();
    let at = |idx: [u32; 4], t: f32, x: f32, from: f32| {
        let mut s = walk_state(3, &Walk { idx, t, ..wk.clone() });
        put_follow(&mut s, 3, [x, 7.0, -3.0], [from, 0.0, 0.0], Some([0.125, 0.25]));
        let (after, n) = follow_check(&s).unwrap().unwrap();
        ((word(&after, POD + 0xBC), rf(&after, POD + 0xB4)), (rf(&after, OUT), word(&after, OUT + 8), word(&after, OUT + 0x10)), n)
    };
    let n = |ahead, back, line, end| Followed { ahead, back, line, end };
    let mid = [4, 5, 6, 7];
    assert_eq!(at(mid, 0.5, 47.0, 40.0), ((4, 0.75), (0.0, 1, 0), n(2, 0, false, false)));
    assert_eq!(at(mid, 0.5, 45.0, 40.0), ((4, 0.5), (0.0, 0, 0), n(0, 0, false, false)));
    assert_eq!(at(mid, 0.5, 41.0, 40.0), ((4, 0.25), (0.0, 0, 1), n(0, 1, false, false)));
    // The end is at 110 (to where a step went from 108.75), the pod 20 past
    // it since 10 before it: 0.5 s times 10 / 30.
    let last = [N - 2, N - 1, N - 1, N - 1];
    let (place, (time, ahead, behind), seen) = at(last, 0.875, 130.0, 100.0);
    assert_eq!((place, ahead, behind, seen.line, seen.end), ((N - 2, 1.0), 1, 0, true, true));
    assert!((time - 0.5 / 3.0).abs() < 1e-6, "{time}");
    // Moved by less than the step's number: no time.
    let (_, (time, _, _), seen) = at(last, 0.875, 110.0625, 110.0);
    assert_eq!((time, seen.line), (0.0, true));
    let (_, (time, _, _), _) = at(last, 0.875, 110.125, 110.0);
    assert_eq!(time, 0.0);
    let (_, (time, _, _), _) = at(last, 0.875, 110.25, 109.75);
    assert_eq!(time, 0.25);
    assert_eq!(at([0, 1, 2, 3], 0.375, -5.0, 0.0), ((0, 0.0), (0.0, 0, 1), n(0, 1, false, true)));
}

/// A closed chain: stepping from the last point onto the first is over the
/// line, onto another one isn't.
#[test]
fn func_80080498_line() {
    let mut wk = straight();
    wk.points[N as usize - 1].succ = vec![0];
    wk.points[0].pred = vec![N as u16 - 1];
    // Point 0 just past the last one, so that the way across it goes on.
    wk.points[0].floats = [120.0, 0.0, 0.0, 0.0, 0.0, 1.0, 116.0, 0.0, 0.0, 124.0, 0.0, 0.0];
    wk.points[1].floats = [130.0, 0.0, 0.0, 0.0, 0.0, 1.0, 126.0, 0.0, 0.0, 134.0, 0.0, 0.0];
    let mut s = walk_state(3, &Walk { idx: [N - 1, 0, 1, 2], t: 0.75, ..wk.clone() });
    put_follow(&mut s, 3, [123.0, 0.0, 0.0], [113.0, 0.0, 0.0], Some([0.125, 0.25]));
    let (after, n) = follow_check(&s).unwrap().unwrap();
    assert_eq!((n.line, n.end, word(&after, POD + 0xBC)), (true, false, 0));
    let time = rf(&after, OUT);
    assert!(time > 0.25 && time < 0.5, "{time}");
    let mut s = walk_state(3, &Walk { idx: [N - 2, N - 1, 0, 1], t: 0.75, ..wk });
    put_follow(&mut s, 3, [112.0, 0.0, 0.0], [105.0, 0.0, 0.0], Some([0.125, 0.25]));
    let (after, n) = follow_check(&s).unwrap().unwrap();
    assert_eq!((n.line, word(&after, POD + 0xBC), rf(&after, OUT)), (false, N - 1, 0.0));
}

// ---- func_80080DB4: a spline's places near a point ----

const CENTRE: u32 = 0x8035_7100;
const PLACES: u32 = 0x8035_8000;
const TRACK: u32 = 0x800A_6748;

/// The state after with the count, and the points left out.
fn near_model(s: &State) -> (State, Vec<u32>) {
    const F: u32 = 0x148;
    let fr = SP_AT - F;
    let mut w = s.clone();
    saves(&mut w, s, F, &[(0x6C, RA), (0x68, FP), (0x64, S7), (0x60, S6), (0x5C, S5), (0x58, S4), (0x54, S3), (0x50, S2), (0x4C, S1), (0x48, S0)]);
    for k in 0..6 {
        put_f64(&mut w, fr + 0x18 + 8 * k, s.ctx.fpr[20 + 2 * k as usize].u64);
    }
    let [spline, centre, r, max] = [A0, A1, A2, A3].map(|r| s.ctx.gpr[r] as u32);
    let r = f32::from_bits(r);
    let max = max as i32;
    let mut out = vec![];
    if word(s, spline) >> 16 != 1 {
        w.ctx.gpr[V0] = 0;
        return (w, out);
    }
    let (list, steps) = (word(s, SP_AT + 0x10), rf(s, SP_AT + 0x14));
    let walker = fr + 0x110;
    for (reg, v) in [(FP, spline), (S1, 0), (S2, centre), (S5, max as u32)] {
        w.ctx.gpr[reg] = sext(v);
    }
    w.ctx.fpr[20].set_fl(r);
    call_c(&mut w, F, &[(A0, sext(walker)), (A1, sext(spline))], imports::func_8007EE4C);
    for (reg, v) in [(S0, walker), (S3, list), (S4, fr + 0x8C)] {
        w.ctx.gpr[reg] = sext(v);
    }
    for (reg, v) in [(24, 1.0), (28, 0.0), (30, steps)] {
        w.ctx.fpr[reg].set_fl(v);
    }
    let track = word(s, TRACK);
    let mut count = 0i32;
    let from = |w: &State, a: u32| {
        let (x, c) = (row(w, a), row(w, centre));
        [x[0] - c[0], x[1] - c[1], x[2] - c[2]]
    };
    for i in 0..word(s, spline + 4) as i32 {
        let i = i.max(0) as u32;
        wr(&mut w, walker + 0x10, i);
        wr(&mut w, fr + 0x10C, i);
        wr(&mut w, fr + 0x7C, 0x54 * i);
        let left = match track {
            1 => (0x63..0x72).contains(&i),
            2 => (0x67..0x74).contains(&i),
            3 => (0x84..0x91).contains(&i),
            _ => false,
        } && i != 1;
        wr(&mut w, fr + 0x88, u32::from(left));
        if left {
            out.push(i);
            continue;
        }
        let ways = (word(s, pt(i)) >> 16) as i16;
        let ways = if track != 0 && i == 1 { 1 } else { ways };
        wr(&mut w, walker + 0x2C, 0);
        wr(&mut w, fr + 0x84, ways as u32);
        w.ctx.gpr[S6] = 0;
        call_c(&mut w, F, &[(A0, sext(spline)), (A1, u64::from(i)), (A2, sext(fr + 0xF0))], imports::func_8003A4A0);
        let v = from(&w, fr + 0xF0);
        put3(&mut w, fr + 0xD8, v);
        w.ctx.fpr[26].set_fl(-r);
        for j in 0..ways.max(0) as u32 {
            wr(&mut w, walker + 0x2C, u32::from(j > 0));
            let a = pt(i) + 4 + 2 * j;
            let next = (word(s, a & !3) >> if a & 2 == 0 { 16 } else { 0 }) as u16 as i16;
            wr(&mut w, walker + 0x14, next as u32);
            (w.ctx.gpr[S6], w.ctx.gpr[S7]) = (u64::from(j), u64::from(2 * j));
            call_c(&mut w, F, &[(A0, sext(spline)), (A1, next as u64), (A2, sext(fr + 0xE4))], imports::func_8003A4A0);
            let v = from(&w, fr + 0xE4);
            put3(&mut w, fr + 0xCC, v);
            let ends = [row(&w, fr + 0xD8), v];
            if (0..2).any(|k| ends.iter().all(|e| e[k] < -r) || ends.iter().all(|e| e[k] > r)) {
                continue;
            }
            let by = 1.0 / steps;
            w.ctx.fpr[22].set_fl(by);
            let mut t = 0.0f32;
            wf(&mut w, walker + 8, t);
            while t < 1.0 {
                call_c(&mut w, F, &[(A0, sext(walker)), (A1, sext(fr + 0x8C))], imports::func_8003B02C);
                let v = from(&w, fr + 0xBC);
                put3(&mut w, fr + 0xD8, v);
                if v[0].abs() < r && v[1].abs() < r {
                    if count < max {
                        wf(&mut w, list + 8 * count as u32, v[0]);
                        wf(&mut w, list + 8 * count as u32 + 4, v[1]);
                    }
                    count += 1;
                    w.ctx.gpr[S1] = count as u64;
                }
                t = rf(&w, walker + 8) + by;
                wf(&mut w, walker + 8, t);
            }
        }
    }
    w.ctx.gpr[V0] = count as u64;
    (w, out)
}

/// The state after, the count, the points left out.
fn near_check(s: &mut State, p: [f32; 3], r: f32, max: i32, steps: f32, track: u32) -> Result<(State, i32, Vec<u32>), TestCaseError> {
    s.randomise_memory(0xDB4, SP_AT - 0x400, 0x420);
    s.randomise_memory(0xDB5, PLACES, 0x400);
    put3(s, CENTRE, p);
    wr(s, TRACK, track);
    (s.ctx.gpr[A0], s.ctx.gpr[A1], s.ctx.gpr[A2], s.ctx.gpr[A3]) = (sext(SPLINE), sext(CENTRE), sext(r.to_bits()), sext(max as u32));
    wr(s, SP_AT + 0x10, PLACES);
    wf(s, SP_AT + 0x14, steps);
    let (want, left) = near_model(s);
    let after = run("func_80080DB4", misc::func_80080DB4, s)?;
    same_memory(&after, &want)?;
    prop_assert_eq!(after.ctx.gpr[V0], want.ctx.gpr[V0]);
    let count = after.ctx.gpr[V0] as i32;
    Ok((after, count, left))
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// Any spline of kind 1 (or another), a square around a point of it or
    /// anywhere; few or many places kept.
    #[test]
    fn func_80080DB4(seed: u64, mut wk in prop_oneof![walk(), chained()], kind in prop_oneof![9 => Just(1i16), 1 => any::<i16>()], i in 0u32..N, near in prop::array::uniform3(-10.0f32..10.0), r in prop_oneof![0.5f32..20.0, 20.0f32..300.0],
                     max in prop_oneof![3 => 0i32..100, 1 => Just(-1i32)], steps in 0.7f32..5.0, track in 0u32..5) {
        wk.kind = kind;
        // On a track with a kind, point 1 has one way whatever its count
        // says: without one the C reads the point the leftover word names.
        if track != 0 && wk.points[1].succ.is_empty() {
            wk.points[1].succ.push(2);
        }
        let mut s = walk_state(seed, &wk);
        let q = row(&s, pt(i) + 0x10);
        near_check(&mut s, [0, 1, 2].map(|k| q[k] + near[k]), r, max, steps, track)?;
    }
}

/// Along the straight line, four steps a segment: the places counted, those
/// kept, and the square's edges (which don't count).
#[test]
fn func_80080DB4_places() {
    let wk = straight();
    let mut s = walk_state(5, &wk);
    let (after, count, _) = near_check(&mut s, [50.0, 1.0, 9.0], 5.0, 2, 4.0, 0).unwrap();
    // 47.5, 50 and 52.5; 45 and 55 are on the edge.
    assert_eq!(count, 3);
    assert_eq!([0, 4, 8, 12].map(|k| rf(&after, PLACES + k)), [-2.5, -1.0, 0.0, -1.0]);
    let (_, count, _) = near_check(&mut s, [50.0, 1.0, 9.0], 5.0f32.next_up(), 9, 4.0, 0).unwrap();
    assert_eq!(count, 5);
    for (y, some) in [(4.0f32, true), (-4.0, true), (5.0, false), (-5.0, false), (6.0, false), (-6.0, false)] {
        let (_, count, _) = near_check(&mut s, [50.0, y, 9.0], 5.0, 9, 4.0, 0).unwrap();
        assert_eq!(count, if some { 3 } else { 0 }, "{y}");
    }
    let mut s = walk_state(5, &Walk { kind: 0, ..wk });
    assert_eq!(near_check(&mut s, [50.0, 1.0, 9.0], 5.0, 2, 4.0, 0).unwrap().1, 0);
}

/// A line with both ends of its segments exactly on an edge of the square
/// (gone along, with no place counted), and splines without points or ways.
#[test]
fn func_80080DB4_edges() {
    let mut wk = straight();
    chain(&mut wk, [0.0; 3], [0.0, 10.0, 0.0], 0.0);
    let mut s = walk_state(5, &wk);
    for x in [5.0f32, -5.0] {
        assert_eq!(near_check(&mut s, [x, 50.0, 0.0], 5.0, 9, 4.0, 0).unwrap().1, 0);
        assert!(near_check(&mut s, [x, 50.0, 0.0], 5.0f32.next_up(), 9, 4.0, 0).unwrap().1 > 0);
    }
    for i in [0u32, 3] {
        let v = word(&s, pt(i));
        for ways in [0u32, 0xFFFF] {
            wr(&mut s, pt(i), ways << 16 | v & 0xFFFF);
            near_check(&mut s, [1.0, 50.0, 0.0], 500.0, 9, 4.0, 0).unwrap();
        }
        wr(&mut s, pt(i), v);
    }
    for points in [0, u32::MAX] {
        wr(&mut s, SPLINE + 4, points);
        assert_eq!(near_check(&mut s, [1.0, 50.0, 0.0], 500.0, 9, 4.0, 0).unwrap().1, 0);
    }
}

/// A chain of 150 points with a fork at point 1: the points left out by the
/// track's kind, and the fork's second way.
#[test]
fn func_80080DB4_tracks() {
    const MANY: u32 = 150;
    let mut s = walk_state(5, &straight());
    wr(&mut s, SPLINE + 4, MANY);
    for i in 0..MANY {
        let a = pt(i);
        for k in 0..0x54 / 4 {
            wr(&mut s, a + 4 * k, 0);
        }
        wh(&mut s, a, if i == 1 { 2 } else { u16::from(i + 1 < MANY) });
        wh(&mut s, a + 2, u16::from(i > 0));
        wh(&mut s, a + 4, i as u16 + 1);
        wh(&mut s, a + 6, i as u16 + 2);
        wh(&mut s, a + 8, i.saturating_sub(1) as u16);
        for (off, x) in [(0x10, 0.0f32), (0x28, -3.0), (0x34, 3.0)] {
            wf(&mut s, a + off, 10.0 * i as f32 + x);
        }
        wf(&mut s, a + 0x24, 1.0);
    }
    for (track, from, to) in [(0u32, 0u32, 0u32), (1, 0x63, 0x72), (2, 0x67, 0x74), (3, 0x84, 0x91), (4, 0, 0), (u32::MAX, 0, 0)] {
        let (_, count, left) = near_check(&mut s, [700.0, 0.0, 0.0], 5000.0, 20, 1.0, track).unwrap();
        assert_eq!(left, (from..to).collect::<Vec<_>>(), "{track}");
        assert_eq!(count as u32, MANY - 1 - (to - from) + u32::from(track == 0), "{track}");
    }
}
