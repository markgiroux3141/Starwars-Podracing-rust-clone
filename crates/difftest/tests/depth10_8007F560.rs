//! A track's spline (func_8007F560, func_800801B8, func_8005F9CC, game::misc): all the ways through it step by step, how its
//! stretches are numbered and what of the ground is below them. Recompiled C vs Rust with the callees as C: registers and
//! whole RDRAM (`compare`), and facts asserted beside. The game's tracks and splines are read from baserom.z64 at test
//! time (nothing ROM-derived is stored in the repository).

// Tests are named after the functions (func_8007F560), capitals included.
#![allow(non_snake_case)]

use difftest::rom::{baserom, install_rom_doubles};
use difftest::world::{world, HEAP_8MB};
use difftest::{compare, hw, State};
use game::heap::{CURSORS, HEAP_END, LEVEL};
use game::imports;
use game::misc;
use game::recomp::{reg::*, RecompFn};
use oracle::doubles;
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

fn wr(s: &mut State, a: u32, v: u32) {
    s.rdram.mem().write_u32(a, v);
}

fn wh(s: &mut State, a: u32, v: u16) {
    s.rdram.mem().write_u16(a, v);
}

fn wf(s: &mut State, a: u32, v: f32) {
    wr(s, a, v.to_bits());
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

/// The game's words of the time and the sound: no frame of sound is due.
fn quiet(s: &mut State) {
    wr(s, 0x8009_A2B8, 0);
}

// ---- func_8007F560: a function along every way ----

/// Where the function called keeps what it was called with: 8 words a call.
const LOG: u32 = 0x8050_0000;
const LOG_LONG: u32 = 8 * 60_000;
/// A function the oracle has no C of; a double stands in for the one called at every step.
const STEP: u32 = 0x8008_27C0;

/// The calls of a run: the walker's nodes, ways and share, and the arguments, one after the other from [`LOG`].
fn logging() -> doubles::Installed {
    doubles::install("func_800827C0", |m, ctx| {
        let k = doubles::calls_in_run("func_800827C0") as u32 - 1;
        let walker = ctx.gpr[A0] as u32;
        let at = LOG + 32 * (k % (LOG_LONG / 8));
        for (j, off) in (0..).zip([8, 0x10, 0x14, 0x18, 0x1C, 0x2C]) {
            let v = m.read_u32(walker + off);
            m.write_u32(at + 4 * j, v);
        }
        m.write_u32(at + 24, ctx.gpr[A1] as u32);
        m.write_u32(at + 28, ctx.gpr[A2] as u32 ^ (ctx.gpr[A3] as u32).rotate_left(7));
        doubles::clobber_caller_saved(ctx, &[]);
    })
}

/// The shares from 0 on in `1 / step`, below 1 but for the first.
fn shares(step: f32) -> Vec<f32> {
    let mut all = vec![0.0f32];
    loop {
        let next = all[all.len() - 1] + 1.0 / step;
        if !(next < 1.0) {
            return all;
        }
        all.push(next);
    }
}

/// Every way of the spline: the nodes and the ways' bits.
fn ways(wk: &Walk) -> Vec<([u32; 4], u32)> {
    let after = |i: u32| wk.points[i as usize].succ.iter().map(|&n| u32::from(n)).enumerate();
    let mut all = vec![];
    for a in 0..N {
        for (i, b) in after(a) {
            let one = u32::from(i != 0);
            if wk.kind == 1 {
                all.push(([a, b, 0, 0], one));
                continue;
            }
            for (j, c) in after(b).filter(|x| x.1 != a) {
                for (k, d) in after(c).filter(|x| x.1 != b) {
                    all.push(([a, b, c, d], one | u32::from(j != 0) << 1 | u32::from(k != 0) << 2));
                }
            }
        }
    }
    all
}

fn along(wk: &Walk, seed: u64, step: f32, f: u32) -> State {
    let mut s = walk_state(seed, wk);
    s.randomise_memory(seed ^ 0xF560, SP_AT - 0x400, 0x420);
    sounding(&mut s);
    for (r, v) in [(A0, SPLINE), (A1, step.to_bits())] {
        s.ctx.gpr[r] = sext(v);
    }
    wr(&mut s, SP_AT + 0x10, f);
    s
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// Any spline; the function gets every way at every step, in order.
    #[test]
    fn func_8007F560(seed: u64, wk in prop_oneof![3 => walk(), 1 => chained()], step in prop_oneof![3 => 0.3f32..8.0, 1 => Just(10.0f32), 1 => Just(1.0f32)]) {
        let _log = (logging(), clocks());
        let s = along(&wk, seed, step, STEP);
        let after = run("func_8007F560", misc::func_8007F560, &s)?;
        let mut at = LOG;
        for (nodes, bits) in ways(&wk) {
            for share in shares(step) {
                let got: [u32; 8] = std::array::from_fn(|k| word(&after, at + 4 * k as u32));
                prop_assert_eq!(f32::from_bits(got[0]), share);
                let many = if wk.kind == 1 { 2 } else { 4 };
                prop_assert_eq!(&got[1..1 + many], &nodes[..many]);
                prop_assert_eq!([got[5], got[6]], [bits, step.to_bits()]);
                prop_assert_eq!(got[7], s.ctx.gpr[A2] as u32 ^ (s.ctx.gpr[A3] as u32).rotate_left(7));
                at += 32;
            }
        }
        prop_assert_eq!(word(&after, at), word(&s, at));
    }

    /// The same with the game's own function for a step, over no part of a track.
    #[test]
    fn func_8007F560_distance(seed: u64, wk in chained(), step in prop_oneof![1.0f32..6.0, Just(10.0f32)]) {
        let _d = clocks();
        let mut s = along(&wk, seed, step, 0x8007_F430);
        for k in 0..10 * N + 10 {
            wr(&mut s, 0x8011_DCF8 + 4 * k, 0);
        }
        run("func_8007F560", misc::func_8007F560, &s)?;
    }
}

/// An empty spline: nothing is called; and the shortest one.
#[test]
fn func_8007F560_empty() {
    let _log = (logging(), clocks());
    for n in [0u32, u32::MAX] {
        let mut s = along(&straight(), 5, 2.0, STEP);
        wr(&mut s, SPLINE + 4, n);
        let after = run("func_8007F560", misc::func_8007F560, &s).unwrap();
        assert_eq!(word(&after, LOG), word(&s, LOG));
    }
    // One node, with a way to another.
    for kind in [0, 1] {
        let mut s = along(&Walk { kind, ..straight() }, 6, 2.0, STEP);
        wr(&mut s, SPLINE + 4, 1);
        let after = run("func_8007F560", misc::func_8007F560, &s).unwrap();
        assert_ne!(word(&after, LOG + 4), word(&s, LOG + 4));
    }
}

// ---- func_800801B8: a track's spline made ready ----

/// How many stretches have got a number.
const NUMBERED: u32 = 0x800A_6704;
/// The parts of the track below the spline, ten a stretch, and the two floats of each stretch.
const PARTS: u32 = 0x8011_DCF8;
const FAR: u32 = 0x8012_0408;
/// Whether the way there is compared as well.
const COMPARED: u32 = 0x8011_DCB0;

/// The sound is on but paused, a frame of it always due: they are counted (`0x800B05B0`).
fn sounding(s: &mut State) {
    for (a, v) in [(0x8009_A2B8, 1), (0x8009_A2C0, 1), (0x800A_26B0, 0), (0x800A_26B4, 1)] {
        wr(s, a, v);
    }
}

fn clocks() -> impl Sized {
    (hw::install_count(vec![0x7234_5678, 0x7234_9999]), hw::install_devices(&[(hw::AI_STATUS, vec![0])]))
}

fn ready(wk: &Walk, seed: u64, stretches: u32, before: u16, compared: bool) -> State {
    let mut s = walk_state(seed, wk);
    s.randomise_memory(seed ^ 0x01B8, SP_AT - 0x600, 0x620);
    s.randomise_memory(seed ^ 0x01B9, PARTS, 40 * 256);
    s.randomise_memory(seed ^ 0x01BA, FAR, 8 * 256);
    sounding(&mut s);
    wr(&mut s, NUMBERED, seed as u32);
    for i in 0..N {
        wh(&mut s, pt(i) + 0x40, i as u16);
        for k in 0..8 {
            wh(&mut s, pt(i) + 0x42 + 2 * k, i as u16);
        }
    }
    wh(&mut s, POINTS + 2, before);
    for (a, v) in [(SPLINE + 8, stretches), (COMPARED, u32::from(compared) * (seed as u32 | 1))] {
        wr(&mut s, a, v);
    }
    (s.ctx.gpr[A0], s.ctx.gpr[A1]) = (sext(SPLINE), 0);
    s
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(192))]

    /// A chain, open or closed (perhaps with a last node of its own, on no way), over no ground; too many stretches.
    #[test]
    fn func_800801B8(seed: u64, wk in chained(), fork in prop::option::of(0u32..N - 4), ring: bool, alone: bool, stretches in prop_oneof![6 => N..40u32, 1 => 240u32..260, 1 => any::<u32>()], kind in 0i16..3, compared: bool) {
        let mut wk = Walk { kind, ..wk };
        if let Some(a) = fork {
            wk.points[a as usize].succ.push(a as u16 + 3);
            wk.points[a as usize + 3].pred.push(a as u16);
        }
        if ring {
            let last = N as usize - 1 - usize::from(alone);
            wk.points[last].succ = vec![0];
            wk.points[0].pred = vec![last as u16];
            if alone {
                (wk.points[last + 1].pred, wk.points[last].succ) = (vec![], vec![0]);
                for p in &mut wk.points[..last] {
                    p.succ.retain(|&x| x as usize <= last);
                }
            }
        }
        // (With fewer the callees read lengths that nobody has filled in.)
        let stretches = if (stretches as i32) < N as i32 { N } else { stretches };
        let _d = clocks();
        let s = ready(&wk, seed, stretches, wk.points[0].pred.len() as u16, compared);
        let after = run("func_800801B8", misc::func_800801B8, &s)?;
        if stretches > 250 {
            prop_assert_eq!(word(&after, NUMBERED), u32::MAX);
            prop_assert!((0..2560).all(|k| word(&after, PARTS + 4 * k) == word(&s, PARTS + 4 * k)));
            return Ok(());
        }
        if ring && alone {
            prop_assert!((0..10).all(|k| word(&after, PARTS + 40 * (N - 1) + 4 * k) == 0));
        }
        // Nothing below any of the stretches that are gone along.
        for i in ways(&wk).iter().map(|way| way.0[0]) {
            prop_assert!((0..10).all(|k| word(&after, PARTS + 40 * i + 4 * k) == 0), "{}", i);
        }
    }
}

/// Splines of no node, less than none, and one.
#[test]
fn func_800801B8_few() {
    let _d = clocks();
    for k in 0..12u32 {
        let (n, before, compared) = ([0, u32::MAX, 1][k as usize % 3], k as u16 / 3 & 1, k >= 6);
        let mut s = ready(&straight(), u64::from(k) + 0x1234_5678, N, before, compared);
        (wr(&mut s, SPLINE + 4, n), wh(&mut s, POINTS, 0));
        run("func_800801B8", misc::func_800801B8, &s).unwrap();
    }
}

/// No spline.
#[test]
fn func_800801B8_none() {
    let mut s = ready(&straight(), 3, N, 0, true);
    s.ctx.gpr[A0] = 0;
    let after = run("func_800801B8", misc::func_800801B8, &s).unwrap();
    assert_eq!(word(&after, NUMBERED), u32::MAX);
}

// ---- func_8005F9CC: a track's spline ----

/// The game's tracks: model, spline, two bytes, ...
const TRACKS: u32 = 0x800A_21B8;
const RACE: u32 = 0x8014_4000;
/// Below the loader's buffers, above the game's own words.
const SP_LOW: u32 = 0x8014_D000;
/// How much of the heap splines took.
const TOOK: u32 = 0x8011_B1E4;

/// The heap at its start, the data segment but for the heap's words as the ROM has it, the stack random.
fn on_heap(seed: u64) -> State {
    let mut s = world(seed, HEAP_8MB);
    s.ctx.gpr[SP] = sext(SP_LOW);
    if seed & 1 != 0 {
        s.ctx.gpr[RA] ^= 0x5A5A_0000_0000_0000;
    }
    let keep: Vec<(u32, u32)> = [LEVEL, CURSORS, HEAP_END].iter().flat_map(|&a| (0..10).map(move |k| a + 4 * k)).map(|a| (a, word(&s, a))).collect();
    load_data(&mut s);
    for (a, v) in keep {
        wr(&mut s, a, v);
    }
    s.randomise_memory(seed ^ 0xF9CC, SP_LOW - 0x600, 0x640);
    s.randomise_memory(seed ^ 0xF9CD, RACE, 0x200);
    s.randomise_memory(seed ^ 0xF9CE, PARTS, 40 * 256);
    s.randomise_memory(seed ^ 0xF9CF, FAR, 8 * 256);
    quiet(&mut s);
    s
}

/// The track `k`: its model loaded, its first node the ground.
fn track(seed: u64, k: u32, compared: bool) -> State {
    let mut s = on_heap(seed);
    let [model, spline] = [0, 4].map(|off| word(&s, TRACKS + 12 * k + off));
    let mut w = s.clone();
    (w.ctx.gpr[A0], w.ctx.gpr[SP]) = (sext(model), sext(SP_LOW - 0x200));
    w.run(imports::func_800305E8);
    s.rdram = w.rdram.clone();
    let head = w.ctx.gpr[V0] as u32;
    let ground = word(&s, head);
    for (a, v) in [(RACE + 0x30, ground), (RACE + 0x1B4, spline), (COMPARED, u32::from(compared))] {
        wr(&mut s, a, v);
    }
    s.ctx.gpr[A0] = sext(RACE);
    s
}

fn game_track(seed: u64, k: u32, compared: bool) {
    let _rom = install_rom_doubles();
    let s = track(seed, k, compared);
    let after = run("func_8005F9CC", misc::func_8005F9CC, &s).unwrap_or_else(|e| panic!("track {k}: {e}"));
    let [was, now] = [&s, &after].map(|s| word(s, CURSORS));
    let way = word(&after, RACE + 0x2C);
    assert_eq!((way, word(&after, TOOK)), (was, word(&s, TOOK).wrapping_add(now - was)));
    assert!(now > was);
    let many = word(&after, way + 4);
    // The ground is below nearly all of the way.
    let below = (0..10 * many).filter(|&j| word(&after, PARTS + 4 * j) > 0x8014_D000).count() as u32;
    assert!(below > 5 * many, "track {k}: {below} of {}", 10 * many);
    // The follower at its start.
    assert_eq!((word(&after, RACE + 0x34), word(&after, RACE + 0x44)), (way, 0));
}

#[test]
fn func_8005F9CC_0() {
    for k in (0..25).step_by(6) {
        game_track(0xF9CC ^ u64::from(k), k, k & 1 != 0);
    }
}

#[test]
fn func_8005F9CC_1() {
    for k in (1..25).step_by(6) {
        game_track(0xF9CC ^ u64::from(k), k, k & 1 != 0);
    }
}

#[test]
fn func_8005F9CC_2() {
    for k in (2..25).step_by(6) {
        game_track(0xF9CC ^ u64::from(k), k, k & 1 != 0);
    }
}

#[test]
fn func_8005F9CC_3() {
    for k in (3..25).step_by(6) {
        game_track(0xF9CC ^ u64::from(k), k, k & 1 != 0);
    }
}

#[test]
fn func_8005F9CC_4() {
    for k in (4..25).step_by(6) {
        game_track(0xF9CC ^ u64::from(k), k, k & 1 != 0);
    }
}

#[test]
fn func_8005F9CC_5() {
    for k in (5..25).step_by(6) {
        game_track(0xF9CC ^ u64::from(k), k, k & 1 != 0);
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(96))]

    /// Any spline of the ROM, over no ground.
    #[test]
    fn func_8005F9CC(seed: u64, which in 0u32..80, compared: bool) {
        let _rom = install_rom_doubles();
        let mut s = on_heap(seed);
        for (a, v) in [(RACE + 0x30, 0), (RACE + 0x1B4, which), (COMPARED, u32::from(compared))] {
            wr(&mut s, a, v);
        }
        s.ctx.gpr[A0] = sext(RACE);
        run("func_8005F9CC", misc::func_8005F9CC, &s)?;
    }
}
