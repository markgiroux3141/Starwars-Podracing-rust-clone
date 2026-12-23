//! The frame a little further along a spline (func_8003B184) and at a point
//! of one (func_8003B1F0), game::spline; an object riding one that fades
//! from and to black (func_800444B0, game::misc). Recompiled C vs Rust with the callees as C.
//! The models replay the callees' C on a copy of the state in the same
//! order with the same arguments (and the s registers the port holds),
//! adding the functions' own loads and stores; whole RDRAM (and the
//! registers `compare` checks) is compared.

// Tests are named after the functions (func_8003B184), capitals included.
#![allow(non_snake_case)]

use difftest::rom::baserom;
use difftest::{compare, State};
use game::imports;
use game::misc;
use game::recomp::{fpu, reg::*, RecompFn};
use game::spline;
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

// ---- func_8003B184: a little further ----

/// The callee on the walker built in the frame.
fn made_check(name: &str, port: RecompFn, s: &State, walker: &[u32]) -> Result<(), TestCaseError> {
    let fr = SP_AT - 0x48;
    let mut w = s.clone();
    saves(&mut w, s, 0x48, &[(0x14, RA), (0x48, A0)]);
    for (k, &v) in walker.iter().enumerate() {
        wr(&mut w, fr + 0x18 + 4 * k as u32, v);
    }
    call_c(&mut w, 0x48, &[(A0, sext(fr + 0x18)), (A1, s.ctx.gpr[A1])], imports::func_8003B02C);
    let after = run(name, port, s)?;
    same_memory(&after, &w)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// Random and flat splines, places around [0, 1] moved by up to 1 either
    /// way, a speed that must not count.
    #[test]
    fn func_8003B184(seed: u64, wk in walk(), d in prop_oneof![4 => -1.0f32..1.0, 1 => Just(0.0f32), 1 => Just(0.5f32)]) {
        let mut s = walk_state(seed, &wk);
        s.ctx.gpr[A2] = u64::from(d.to_bits()) | seed << 32;
        let mut walker: Vec<u32> = (0..12).map(|k| word(&s, WALKER + 4 * k)).collect();
        walker[1] = 0;
        walker[2] = (rf(&s, WALKER + 8) + d).to_bits();
        made_check("func_8003B184", spline::func_8003B184, &s, &walker)?;
    }

    /// Any four points, places around [0, 1]; the frame's last word as it
    /// was.
    #[test]
    fn func_8003B1F0(seed: u64, wk in walk()) {
        let mut s = walk_state(seed, &wk);
        s.randomise_memory(seed ^ 0x1F0, SP_AT - 0x100, 0x140);
        s.ctx.gpr[A0] = sext(SPLINE);
        let [a, b, c, d] = wk.idx;
        (s.ctx.gpr[A2], s.ctx.gpr[A3]) = (u64::from(a), u64::from(b));
        wr(&mut s, SP_AT + 0x10, c);
        wr(&mut s, SP_AT + 0x14, d);
        wf(&mut s, SP_AT + 0x18, wk.t);
        made_check("func_8003B1F0", spline::func_8003B1F0, &s, &[SPLINE, 0, wk.t.to_bits(), 0, a, b, c, d, 0, 0, 0])?;
    }
}

// ---- func_800444B0: a fade from and to black ----

/// The object whose walker is `WALKER`; its matrix.
const RIDER: u32 = WALKER - 0x54;
const LEFT: u32 = RIDER + 0xB68;
const GONE: u32 = RIDER + 0xC;

/// IDO's float-to-unsigned idiom as the oracle runs it (NOTES, "FPU control
/// register").
fn to_unsigned(x: f32) -> u32 {
    let v = fpu::cvt_w_s(x, fpu::TO_ZERO);
    if (v as i32) < 0 {
        u32::MAX
    } else {
        v
    }
}

/// The state after, and the alpha (none: turned off).
fn fade_check(s: &State) -> Result<(State, Option<u32>), TestCaseError> {
    let fr = SP_AT - 0x20;
    let mut w = s.clone();
    saves(&mut w, s, 0x20, &[(0x1C, RA)]);
    if word(&w, RIDER + 0x50) != 0 {
        wr(&mut w, fr + 0x20, RIDER);
        call_c(&mut w, 0x20, &[(A0, sext(WALKER)), (A1, sext(RIDER + 0x84))], imports::func_8003B02C);
    }
    let dt = f64::from_bits(u64::from(word(s, misc::FRAME_TIME)) << 32 | u64::from(word(s, misc::FRAME_TIME + 4)));
    let left = (f64::from(rf(&w, LEFT)) - dt) as f32;
    wf(&mut w, LEFT, left);
    let gone = (f64::from(rf(&w, GONE)) + dt) as f32;
    wf(&mut w, GONE, gone);
    let k = left.min(if gone < 0.5 { gone } else { 1.0 });
    let rectangle = -103i64 as u64;
    let alpha = (k < 0.5).then(|| if k < 0.0 { 255 } else { to_unsigned(255.0 - k / 0.5 * 255.0) });
    match alpha {
        Some(a) => {
            wr(&mut w, fr + 0x10, a);
            call_c(&mut w, 0x20, &[(A0, rectangle), (A1, 0), (A2, 0), (A3, 0)], imports::func_8000AB24);
        }
        None => call_c(&mut w, 0x20, &[(A0, rectangle), (A1, 0)], imports::func_8000A920),
    }
    let after = run("func_800444B0", misc::func_800444B0, s)?;
    same_memory(&after, &w)?;
    Ok((after, alpha))
}

fn put_rider(seed: u64, wk: &Walk, rides: u32, left: f32, gone: f32) -> State {
    let mut s = walk_state(seed, wk);
    wr(&mut s, RIDER + 0x50, rides);
    wf(&mut s, LEFT, left);
    wf(&mut s, GONE, gone);
    s.ctx.gpr[A0] = sext(RIDER);
    s
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// Riding or not; times around 0, 0.5 and 1 and far ones.
    #[test]
    fn func_800444B0(seed: u64, wk in walk(), rides in prop_oneof![1 => Just(0u32), 1 => any::<u32>()],
                     left in prop_oneof![4 => -0.2f32..1.2, 1 => 0.0f32..100.0, 1 => Just(0.5f32)], gone in prop_oneof![3 => 0.0f32..0.6, 1 => 0.0f32..100.0, 1 => -0.2f32..0.0]) {
        fade_check(&put_rider(seed, &wk, rides, left, gone))?;
    }
}

/// The limits themselves and their neighbours, with no time passing.
#[test]
fn func_800444B0_ties() {
    let mut runner = proptest::test_runner::TestRunner::deterministic();
    let mut wk = walk().new_tree(&mut runner).unwrap().current();
    wk.dt = 0.0;
    let below = 0.5f32.next_down();
    for (left, gone, alpha) in [
        (9.0, 9.0, None),
        (0.5, 9.0, None),
        (below, 9.0, Some(0)),
        (9.0, 0.5, None),
        (9.0, below, Some(0)),
        (0.25, 9.0, Some(127)),
        (9.0, 0.25, Some(127)),
        (0.125, 0.25, Some(191)),
        (0.25, 0.125, Some(191)),
        (0.0, 9.0, Some(255)),
        (-0.0, 9.0, Some(255)),
        (-1.0, 9.0, Some(255)),
        (1.0, 1.0, None),
    ] {
        assert_eq!(fade_check(&put_rider(4, &wk, 0, left, gone)).unwrap().1, alpha, "{left} {gone}");
    }
    // A frame's time off one and onto the other.
    wk.dt = 0.125;
    assert_eq!(fade_check(&put_rider(4, &wk, 0, 0.375, 9.0)).unwrap().1, Some(127));
    assert_eq!(fade_check(&put_rider(4, &wk, 0, 9.0, 0.125)).unwrap().1, Some(127));
}
