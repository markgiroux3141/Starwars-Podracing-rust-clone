//! A view's closing steps (func_800419EC, game::misc). Recompiled C vs
//! Rust with the callees as C. The models replay the callees' C on a copy
//! of the state in the same order with the same arguments (and the s registers
//! the port holds), adding the functions' own loads and stores; whole RDRAM
//! (and the registers `compare` checks) is compared.

// Tests are named after the functions (func_800419EC), capitals included.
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

// ---- func_800419EC: a view's closing steps ----

const VIEW: u32 = 0x8036_0000;
const POD: u32 = 0x8036_1000;
/// The walker inside the view, and inside the pod.
const RIDE: u32 = VIEW + 0x1B4;
const POD_WALKER: u32 = POD + 0xAC;
const TIMER: u32 = VIEW + 0x70;
const STEP: u32 = VIEW + 0x6C;
const BACK: u32 = 0x800A_AC50;
const RIDE_SPEED: u32 = 0x800A_AC58;

fn double(s: &State, a: u32) -> f64 {
    f64::from_bits(u64::from(word(s, a)) << 32 | u64::from(word(s, a + 4)))
}

fn copy3(w: &mut State, from: u32, to: u32) {
    for k in 0..3 {
        let v = word(w, from + 4 * k);
        wr(w, to + 4 * k, v);
    }
}

fn closing_model(s: &State) -> State {
    let fr = SP_AT - 0xE8;
    let o = s.ctx.gpr[A0] as u32;
    let mut w = s.clone();
    saves(&mut w, s, 0xE8, &[(0x1C, RA), (0x18, S0)]);
    let v = word(s, o + 0xF4);
    w.ctx.gpr[S0] = sext(o);
    if v == 0 {
        call_c(&mut w, 0xE8, &[(A0, sext(o))], imports::func_80041214);
        return w;
    }
    let mut t = (f64::from(rf(s, o + 0x70)) - double(s, misc::FRAME_TIME)) as f32;
    wf(&mut w, o + 0x70, t);
    let (p, q) = (fr + 0x4C, fr + 0x40);
    match word(s, o + 0x6C) {
        0 => {
            let k = if t < 0.0 {
                wr(&mut w, o + 0x6C, 2);
                wf(&mut w, o + 0x70, 1.5);
                for k in 0..12 {
                    let x = word(&w, v + 0xAC + 4 * k);
                    wr(&mut w, o + 0x1B4 + 4 * k, x);
                }
                let place = (f64::from(rf(&w, o + 0x1BC)) - double(&w, BACK)) as f32;
                wf(&mut w, o + 0x1B8, 0.0);
                wf(&mut w, o + 0x1BC, place);
                call_c(&mut w, 0xE8, &[(A0, sext(o + 0x1B4)), (A1, sext(o + 0x1E4))], imports::func_8003B02C);
                let speed = word(&w, RIDE_SPEED);
                wr(&mut w, o + 0x1B8, speed);
                1.0
            } else {
                (1.0 - f64::from(t)) as f32
            };
            let a = o + 0x15C;
            wr(&mut w, fr + 0x20, a);
            wf(&mut w, fr + 0x58, k);
            let d = sext(fr + 0x5C);
            call_c(&mut w, 0xE8, &[(A0, d), (A1, sext(o + 0x168)), (A2, sext(a))], imports::func_8001535C);
            call_c(&mut w, 0xE8, &[(A0, d)], imports::func_800154D0);
            call_c(&mut w, 0xE8, &[(A0, sext(p)), (A1, sext(a)), (A2, sext((30.0 * k).to_bits())), (A3, d)], imports::func_800155EC);
            copy3(&mut w, p, o + 0x18C);
            call_c(&mut w, 0xE8, &[(A0, sext(q)), (A1, sext(a))], imports::func_80015288);
        }
        2 => {
            if t < 0.0 {
                t = 0.0;
                wf(&mut w, o + 0x70, t);
                wr(&mut w, o + 0x6C, 3);
            }
            wr(&mut w, fr + 0x3C, v);
            call_c(&mut w, 0xE8, &[(A0, sext(o + 0x1B4)), (A1, sext(o + 0x1E4))], imports::func_8003B02C);
            call_c(&mut w, 0xE8, &[(A0, sext(q)), (A1, sext(v + 0x50))], imports::func_80015288);
            copy3(&mut w, o + 0x214, p);
        }
        3 => {
            let flags = word(&w, v + 0x60) & !0x4000 | 0x2000;
            wr(&mut w, v + 0x60, flags);
            wf(&mut w, v + 0x30C, 3.0);
            call_c(&mut w, 0xE8, &[(A0, sext(o))], imports::func_80041214);
            copy3(&mut w, o + 0x50, p);
            copy3(&mut w, o + 0x138, q);
        }
        _ => {}
    }
    for (mat, row) in [(o + 0x20, p), (o + 0x108, q)] {
        for k in 0..16 {
            wf(&mut w, mat + 4 * k, if k % 5 == 0 { 1.0 } else { 0.0 });
        }
        copy3(&mut w, row, mat + 0x30);
    }
    w
}

#[derive(Clone, Debug)]
struct Closing {
    seed: u64,
    wk: Walk,
    pod: bool,
    step: u32,
    timer: f32,
    ends: [f32; 6],
    /// `[o + 0x80]`.
    next: u32,
}

fn closing() -> BoxedStrategy<Closing> {
    (
        (any::<u64>(), walk(), prop::bool::weighted(0.95)),
        prop_oneof![4 => Just(0u32), 3 => Just(2u32), 2 => Just(3u32), 1 => Just(1u32), 1 => any::<u32>()],
        prop_oneof![3 => -0.05f32..1.5, 1 => Just(0.0f32), 1 => -2.0f32..0.0],
        prop::array::uniform6(prop_oneof![4 => -300.0f32..300.0, 1 => Just(1.0f32)]),
        prop_oneof![0u32..4, any::<u32>()],
    )
        .prop_map(|((seed, wk, pod), step, timer, ends, next)| Closing { seed, wk, pod, step, timer, ends, next })
        .boxed()
}

fn put_closing(c: &Closing) -> State {
    let mut s = walk_state(c.seed, &c.wk);
    s.randomise_memory(c.seed ^ 0x19EC, VIEW, 0x400);
    s.randomise_memory(c.seed ^ 0x19ED, POD, 0x400);
    // The stack's old words (the QUIRK's P and Q).
    s.randomise_memory(c.seed ^ 0x19EE, SP_AT - 0x200, 0x200);
    for k in 0..12 {
        let x = word(&s, WALKER + 4 * k);
        wr(&mut s, POD_WALKER + 4 * k, x);
        // The view's own is in use from step 2 on; before that it holds
        // anything (left as put above), and step 0 copies the pod's to it.
        if c.step != 0 {
            wr(&mut s, RIDE + 4 * k, x);
        }
    }
    for (k, &x) in c.ends.iter().enumerate() {
        wf(&mut s, VIEW + 0x15C + 4 * k as u32, x);
    }
    wr(&mut s, VIEW + 0xF4, if c.pod { POD } else { 0 });
    wr(&mut s, VIEW + 0x80, c.next);
    wr(&mut s, STEP, c.step);
    wf(&mut s, TIMER, c.timer);
    s.ctx.gpr[A0] = sext(VIEW);
    s
}

fn closing_check(c: &Closing) -> Result<State, TestCaseError> {
    let s = put_closing(c);
    let after = run("func_800419EC", misc::func_800419EC, &s)?;
    same_memory(&after, &closing_model(&s))?;
    Ok(after)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(768))]

    /// Every step (and ones there aren't), the timer running out or not, any
    /// walker; no pod.
    #[test]
    fn func_800419EC(c in closing()) {
        closing_check(&c)?;
    }
}

/// The timer at exactly 0 and just past it, and what each step leaves.
#[test]
fn func_800419EC_ties() {
    let mut runner = proptest::test_runner::TestRunner::deterministic();
    let mut wk = walk().new_tree(&mut runner).unwrap().current();
    wk.dt = 0.25;
    let base = Closing { seed: 12, wk, pod: true, step: 0, timer: 0.25, ends: [1.0, 2.0, 3.0, 1.0, 2.0, 13.0], next: 0 };
    let row = |s: &State, a: u32| [rf(s, a), rf(s, a + 4), rf(s, a + 8)];
    for (step, timer, step_after, timer_after) in [(0u32, 0.25f32, 0u32, 0.0f32), (0, 0.25f32.next_down(), 2, 1.5), (0, 0.75, 0, 0.5), (2, 0.25, 2, 0.0), (2, 0.125, 3, 0.0), (3, 0.125, 3, -0.125)] {
        let after = closing_check(&Closing { step, timer, ..base.clone() }).unwrap();
        assert_eq!((word(&after, STEP), rf(&after, TIMER)), (step_after, timer_after), "{step} {timer}");
        if step == 0 {
            let far = if timer == 0.75 { 15.0 } else { 30.0 };
            assert_eq!(row(&after, VIEW + 0x50), [1.0, 2.0, 3.0 + far]);
            assert_eq!(row(&after, VIEW + 0x138), [1.0, 2.0, 3.0]);
        }
    }
}
