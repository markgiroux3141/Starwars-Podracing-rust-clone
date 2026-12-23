//! A pod's engine heard (func_80073CD0), a computer pod steering
//! (func_8006D150), the posts and the sign at the start (func_8005FA38) and a
//! menu's group of objects (func_800494D0), game::misc. Recompiled C vs Rust
//! with the callees as C: registers and whole RDRAM (`compare`) on random
//! states, a few facts asserted beside, and cases worked out by hand.

// Tests are named after the functions (func_8005F948), capitals included.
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

// ---- what a sound's start reads ----

const ENTRY_BASE: u32 = 0x8030_6000;
const PAN_FLAGS: u32 = 0x800D_697C;
const STEREO: u32 = 0x8011_3688;
const RANDOM: u32 = 0x8012_0C30;
const SEEDED: u32 = 0x800A_6770;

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

fn put_random(s: &mut State, x: u32) {
    wr(s, RANDOM, x);
    s.rdram.mem().write_u8(SEEDED, 1);
}

/// The next `n` random numbers over 2^31.
fn randoms(s: &State, n: usize) -> Vec<f32> {
    let mut w = s.clone();
    (0..n)
        .map(|_| {
            call_c(&mut w, 0x200, &[], imports::func_80082BE0);
            w.ctx.gpr[V0] as u32 as i32 as f32 / 2_147_483_648.0
        })
        .collect()
}

// ---- func_80073CD0: a pod's engine heard ----

/// The pod whose walker (`+0xAC`) is the spline's.
const POD: u32 = WALKER - 0xAC;
const PARTS: u32 = 0x8012_0408;
const TRACK: u32 = 0x800A_59FC;
const RECORD: u32 = 0x8030_0000;
const KIND: u32 = 0x8030_0100;
const PLAYERS: u32 = 0x8011_B1BC;
const GEARS: u32 = 0x8011_C8A0;
const BOOSTS: u32 = 0x800A_6670;
const ONCE: u32 = 0x800A_669C;
const LIMITS: u32 = 0x800A_6688;
const TIME: u32 = 0x8012_0BF0;

#[derive(Clone, Debug)]
struct Engine {
    track: (u32, u32),
    kind: u32,
    /// The place of the pod's record among the players'; how many there are.
    player: Option<u32>,
    players: u32,
    flags: [u32; 2],
    speed: f32,
    top: f32,
    gears: [u32; 4],
    boosts: [f32; 4],
    once: u32,
    grip: f32,
    vol: f32,
    dt: f64,
    parts: Vec<[f32; 2]>,
}

fn engine() -> BoxedStrategy<Engine> {
    let flags = (any::<u32>(), prop::bool::weighted(0.6), prop::bool::weighted(0.8)).prop_map(|(f, two, heard)| {
        let f = if two { f & !0xF | 2 } else { f };
        if heard { f & !0x5800 } else { f }
    });
    let track = prop_oneof![3 => (0u32..8, 0u32..3), 1 => prop_oneof![Just((1u32, 3u32)), Just((4u32, 3u32))]];
    (
        (track, 0u32..23, prop_oneof![1 => Just(None), 4 => (0u32..4).prop_map(Some)], prop_oneof![1 => Just(0u32), 3 => Just(1u32), 2 => 1u32..5]),
        (flags, any::<u32>(), 0.0f32..1.5, prop_oneof![Just(500.0f32), 100.0f32..700.0]),
        (prop::array::uniform4(0u32..4), prop::array::uniform4(prop_oneof![1 => Just(0.0f32), 1 => Just(1.0f32), 1 => 0.0f32..1.0]), prop_oneof![2 => Just(0u32), 1 => any::<u32>()]),
        (prop_oneof![Just(0.5f32), 0.0f32..1.0], 0.0f32..1.0, prop_oneof![0.0f64..0.05, 0.0f64..1.0], prop::collection::vec(prop::array::uniform2(0.0f32..1.0), 24)),
    )
        .prop_map(|((track, kind, player, players), (f0, f1, speed, top), (gears, boosts, once), (grip, vol, dt, parts))| Engine { track, kind, player, players, flags: [f0, f1], speed, top, gears, boosts, once, grip, vol, dt, parts })
        .boxed()
}

fn put_engine(seed: u64, wk: &Walk, ids: &[[u16; 8]], fork: u32, e: &Engine) -> State {
    let mut s = placed(seed, wk, ids, fork);
    put_sound(&mut s, seed);
    s.randomise_memory(seed ^ 0xCD0, RECORD, 0x200);
    for (i, p) in e.parts.iter().enumerate() {
        wf(&mut s, PARTS + 8 * i as u32, p[0]);
        wf(&mut s, PARTS + 8 * i as u32 + 4, p[1]);
    }
    (0..2).for_each(|k| wr(&mut s, TRACK + 4 * k, if k == 0 { e.track.0 } else { e.track.1 }));
    wr(&mut s, POD + 0x1E70, RECORD);
    wr(&mut s, RECORD + 0x18, KIND);
    wf(&mut s, RECORD + 0x2C, e.top);
    wr(&mut s, KIND, e.kind);
    for i in 0..4 {
        wr(&mut s, PLAYERS + 4 * i, if i >= e.players { 0 } else if e.player == Some(i) { RECORD } else { RECORD + 0x1000 * (i + 1) });
        wr(&mut s, GEARS + 4 * i, e.gears[i as usize]);
        wf(&mut s, BOOSTS + 4 * i, e.boosts[i as usize]);
    }
    wr(&mut s, ONCE, e.once);
    wr(&mut s, POD + 0x60, e.flags[0]);
    wr(&mut s, POD + 0x64, e.flags[1]);
    wf(&mut s, POD + 0x18C, e.grip);
    wf(&mut s, POD + 0x1A0, e.speed * e.top);
    put3(&mut s, POD + 0x50, [30.0, -40.0, 5.0]);
    s.rdram.mem().write_f64(TIME, e.dt);
    (s.ctx.gpr[A0], s.ctx.gpr[A1]) = (sext(POD), u64::from(e.vol.to_bits()) | seed << 32);
    s
}

/// The player the pod is; none if there are others only.
fn player_of(e: &Engine) -> Option<u32> {
    if e.players == 0 { Some(0) } else { e.player.filter(|&i| i < e.players) }
}

fn engine_check(s: &State, e: &Engine) -> Result<State, TestCaseError> {
    let after = run("func_80073CD0", misc::func_80073CD0, s)?;
    let Some(i) = player_of(e) else {
        prop_assert_eq!((0..4).map(|k| word(&after, GEARS + 4 * k)).collect::<Vec<_>>(), e.gears);
        return Ok(after);
    };
    let start = e.flags[0] & 0xF != 2;
    // The gear.
    let old = if start { 0 } else { e.gears[i as usize] };
    let slack = rf(s, 0x800A_D944);
    let limit = |k: u32| rf(s, LIMITS + 4 * k);
    let speed = rf(s, POD + 0x1A0) / e.top;
    let mut gear = old as i32;
    if speed < (limit(old) - slack).max(0.0) {
        gear -= 1;
    }
    if limit(old + 1) + slack < speed {
        gear += 1;
    }
    prop_assert_eq!(word(&after, GEARS + 4 * i), gear.clamp(0, 3) as u32);
    // The boost's float on its way.
    let was = f64::from(if start { 1.0 } else { e.boosts[i as usize] });
    let now = if e.flags[0] & 0x200 != 0 { ((was - e.dt) as f32).max(0.0) } else { ((was + e.dt) as f32).min(1.0) };
    prop_assert_eq!(rf(&after, BOOSTS + 4 * i), now);
    let once = if start { 0 } else { e.once };
    prop_assert_eq!(word(&after, ONCE), if e.flags[1] & 0x2000 != 0 && once == 0 { 1 } else { once });
    Ok(after)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1536))]

    /// Any pod anywhere on a chain, a player's or not, at any speed and in any
    /// gear; on every track (those whose sounds need no word the function
    /// never sets).
    #[test]
    fn func_80073CD0(seed: u64, wk in chained(), ids in ids(), fork in prop_oneof![2 => Just(0u32), 1 => 1u32..8], e in engine()) {
        engine_check(&put_engine(seed, &wk, &ids, fork, &e), &e)?;
    }
}

/// The random numbers taken: one for the gear's sound (two if the first is
/// small), one for the sound that comes once, two more for a change of gear.
#[test]
fn func_80073CD0_numbers() {
    let base = Engine { track: (0, 0), kind: 3, player: Some(0), players: 1, flags: [2, 0], speed: 0.0, top: 500.0, gears: [1; 4], boosts: [0.5; 4], once: 0, grip: 0.0, vol: 0.5, dt: 0.0, parts: vec![[0.5, 0.0]; 24] };
    let ids = vec![[0; 8]; N as usize];
    let mut seen = [0u32; 3];
    for seed in 0..40u64 {
        for (speed, change) in [(0.0, true), (2.0, true), (f32::NAN, false)] {
            for bit in [0, 0x2000] {
                let mut e = Engine { flags: [2, bit], ..base.clone() };
                let s = state(0);
                e.speed = if speed.is_nan() { (rf(&s, LIMITS + 4) + rf(&s, LIMITS + 8)) / 2.0 } else { speed };
                let s = put_engine(seed << 32 | seed.wrapping_mul(0x9E37_79B9) & 0xFFFF_FFFE, &straight(), &ids, 0, &e);
                let r = randoms(&s, 8);
                let small = r[0] < rf(&s, 0x800A_D948);
                let n = 1 + usize::from(small) + usize::from(bit != 0) + if change { 2 } else { 0 };
                seen[0] += u32::from(small);
                let after = engine_check(&s, &e).unwrap();
                assert_eq!(randoms(&after, 1)[0], r[n], "{seed} {speed} {bit}");
                seen[if change { 1 } else { 2 }] += 1;
            }
        }
    }
    assert!(seen.iter().all(|&n| n > 3), "{seen:?}");
}

// ---- func_8006D150: a computer pod steers ----

const TRACK_ID: u32 = 0x800A_5B6C;
/// The bounds of the forks' places, from -0x29BC to -0x2984 off 0x800B0000.
const BOUNDS: u32 = 0x800A_D644;

#[derive(Clone, Debug)]
struct Steer {
    track: u32,
    /// Where on the track: a bound's number, and how far from it.
    near: usize,
    off: f32,
    speed: i32,
    flags: [u32; 2],
    ahead: f32,
    want: f32,
    at: [f32; 3],
    turned: [f32; 3],
    rate: [f32; 2],
}

fn steer() -> BoxedStrategy<Steer> {
    (
        (prop_oneof![5 => 0u32..8, 1 => any::<u32>()], 0usize..15, prop_oneof![1 => Just(0.0f32), 4 => -0.01f32..0.01, 1 => -0.5f32..0.5]),
        (prop_oneof![2 => 0i32..2000, 1 => 990i32..1010], any::<u32>(), any::<u32>()),
        (prop_oneof![1 => 0.0f32..0.1, 4 => 0.0f32..2.0, 1 => 1.9f32..4.0], prop_oneof![1 => 0.0f32..50.0, 1 => 0.0f32..5000.0]),
        (prop::array::uniform3(-60.0f32..60.0), prop::array::uniform3(-180.0f32..180.0), prop::array::uniform2(-3.0f32..3.0)),
    )
        .prop_map(|((track, near, off), (speed, f0, f1), (ahead, want), (at, turned, rate))| Steer { track, near, off, speed, flags: [f0, f1], ahead, want, at, turned, rate })
        .boxed()
}

fn put_steer(seed: u64, wk: &Walk, ids: &[[u16; 8]], fork: u32, c: &Steer) -> State {
    let mut s = placed(seed, wk, ids, fork);
    put_random(&mut s, (seed >> 32) as u32);
    let mut w = s.clone();
    put3(&mut w, RECORD, [0.0; 3]);
    put3(&mut w, RECORD + 0xC, c.turned);
    call_c(&mut w, 0x200, &[(A0, sext(RECORD + 0x40)), (A1, sext(RECORD))], imports::func_800174B8);
    for k in 0..16 {
        wr(&mut s, POD + 0x20 + 4 * k, word(&w, RECORD + 0x40 + 4 * k));
    }
    put3(&mut s, POD + 0x194, row(&w, RECORD + 0x40 + 0x20));
    put3(&mut s, POD + 0x50, c.at);
    wr(&mut s, TRACK_ID, c.track);
    let near = rf(&s, BOUNDS + 4 * c.near as u32);
    wf(&mut s, POD + 0xE0, near + c.off);
    let first = rf(&s, BOUNDS);
    wf(&mut s, POD + 0xE8, first + c.off * if c.near == 0 { 1.0 } else { 100.0 });
    wr(&mut s, POD + 0x1998, c.speed as u32);
    wr(&mut s, POD + 0x60, c.flags[0]);
    wr(&mut s, POD + 0x64, c.flags[1]);
    wf(&mut s, POD + 0x104, c.ahead);
    wf(&mut s, POD + 0x108, c.want);
    wf(&mut s, POD + 0x74, c.rate[0]);
    wf(&mut s, POD + 0x22C, c.rate[1]);
    wf(&mut s, POD + 0x184, 450.0);
    s.ctx.gpr[A0] = sext(POD);
    s
}

fn steer_check(s: &State, c: &Steer) -> Result<State, TestCaseError> {
    let after = run("func_8006D150", misc::func_8006D150, s)?;
    let way = word(&after, POD + 0xD4);
    let drawn = (randoms(s, 2)[1] * 2.0) as i32 as u32;
    prop_assert!(way == drawn || c.track.wrapping_sub(1) < 6 && way == u32::from(c.track > 4), "{} {}", way, drawn);
    Ok(after)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2048))]

    /// A pod anywhere near a chain, turned anyhow, on any track, about a
    /// fork's bounds.
    #[test]
    fn func_8006D150(seed: u64, wk in chained(), ids in ids(), fork in prop_oneof![2 => Just(0u32), 1 => 1u32..8], c in steer()) {
        steer_check(&put_steer(seed, &wk, &ids, fork, &c), &c)?;
    }
}

/// The ways set on the tracks with forks: strictly within the bounds.
#[test]
fn func_8006D150_forks() {
    let ids = vec![[0; 8]; N as usize];
    let base = Steer { track: 0, near: 0, off: 0.0, speed: 500, flags: [0; 2], ahead: 1.0, want: 100.0, at: [45.0, 3.0, 0.0], turned: [0.0; 3], rate: [1.0; 2] };
    // Each track's pairs of bounds, by the number of the first.
    for (track, pairs) in [(1u32, &[1usize][..]), (2, &[3, 5]), (3, &[7]), (4, &[9]), (5, &[11]), (6, &[13])] {
        for &p in pairs {
            for seed in 0..12u64 {
                let c = Steer { track, near: p, ..base.clone() };
                let mut s = put_steer(seed << 33, &straight(), &ids, 0, &c);
                wf(&mut s, POD + 0xE8, 1.0e6);
                let [low, high] = [p, p + 1].map(|k| rf(&s, BOUNDS + 4 * k as u32));
                assert!(low < high, "{track} {p} {low} {high}");
                let drawn = (randoms(&s, 2)[1] * 2.0) as i32 as u32;
                for (at, known) in [(low, false), ((low + high) / 2.0, true), (high, false)] {
                    wf(&mut s, POD + 0xE0, at);
                    let after = steer_check(&s, &c).unwrap();
                    assert_eq!(word(&after, POD + 0xD4), if known { u32::from(track > 4) } else { drawn }, "{track} {p} {at}");
                }
            }
        }
    }
}

/// On the straight track a pod left of it turns right as much as one right of
/// it left, not at all in the middle; across it the grip goes.
#[test]
fn func_8006D150_turns() {
    let ids = vec![[0; 8]; N as usize];
    let base = Steer { track: 0, near: 0, off: 0.0, speed: 500, flags: [0; 2], ahead: 1.0, want: 100.0, at: [45.0, 0.0, 0.0], turned: [-90.0, 0.0, 0.0], rate: [2.0, 0.5] };
    let turn = |y: f32, heading: f32| {
        let c = Steer { at: [45.0, y, 0.0], turned: [heading, 0.0, 0.0], ..base.clone() };
        let mut s = put_steer(7, &straight(), &ids, 0, &c);
        // (The place itself, whatever the speed.)
        wf(&mut s, WALKER + 4, 10.0);
        let after = steer_check(&s, &c).unwrap();
        (rf(&after, POD + 0x1F0), rf(&after, POD + 0x18C), rf(&after, POD + 0x104))
    };
    let grip = rf(&state(0), 0x800A_D638);
    assert_eq!(turn(0.0, -90.0).0.abs(), 0.0);
    let (a, b) = (turn(8.0, -90.0), turn(-8.0, -90.0));
    assert!(a.0 != 0.0 && (a.0 + b.0).abs() < 1.0e-3, "{a:?} {b:?}");
    let (sharp, less) = (turn(0.0, 0.0), turn(0.0, -80.0));
    assert!(sharp.1 < 0.1 * grip && sharp.0.abs() > less.0.abs(), "{sharp:?} {less:?} {grip}");
}

// ---- func_8005FA38: the posts and the sign at the start ----

const POST_NODES: u32 = 0x8030_1000;
const KEPT: u32 = 0x8011_DCB8;
const HAS_KEPT: u32 = 0x800A_6704;
const START: u32 = 0x8030_0000;

fn post_node(k: u32) -> u32 {
    POST_NODES + 0x100 * k
}

fn put_posts(seed: u64, first: [f32; 6], kept: Option<[f32; 6]>, kinds: [bool; 7], sign: bool) -> State {
    let mut s = state(seed);
    s.randomise_memory(seed ^ 0xFA38, START, 0x3000);
    s.randomise_memory(seed ^ 0xFA39, SP_AT - 0x300, 0x300);
    for (at, v) in [(START + 0x64, first), (KEPT, kept.unwrap_or([0.0; 6]))] {
        let mut w = s.clone();
        for (k, x) in v.into_iter().enumerate() {
            wf(&mut w, 0x8030_3000 + 4 * k as u32, x);
        }
        call_c(&mut w, 0x400, &[(A0, sext(0x8030_3040)), (A1, sext(0x8030_3000))], imports::func_800174B8);
        for k in 0..16 {
            wr(&mut s, at + 4 * k, word(&w, 0x8030_3040 + 4 * k));
        }
    }
    wr(&mut s, HAS_KEPT, if kept.is_some() { seed as u32 & 0xFFFF } else { seed as u32 | 0x8000_0000 });
    for k in 0..7 {
        let n = post_node(k);
        wr(&mut s, n, if kinds[k as usize] { 0x3064 } else { 0x1234 });
        wr(&mut s, n + 0x14, 0);
        wr(&mut s, START + 0x10 + 4 * k, if k == 6 && !sign { 0 } else { n });
    }
    // A leaf's materials (func_8000E9BC's).
    wr(&mut s, post_node(6) + 0x14, u32::from(kinds[6]));
    wr(&mut s, post_node(6) + 0x18, 0x8030_2000);
    wr(&mut s, 0x8030_2000, 0x8030_2100);
    wr(&mut s, 0x8030_2100, 0x8030_2200);
    wr(&mut s, 0x8030_2200 + 0xC, 0x8030_2300);
    s.ctx.gpr[A0] = sext(START);
    s
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1536))]

    /// Any frame at the start, one at the end kept or not.
    #[test]
    fn func_8005FA38(seed: u64, first in pose(), kept in prop::option::of(pose()), kinds: [bool; 7]) {
        let s = put_posts(seed, first, kept, kinds, true);
        let after = run("func_8005FA38", misc::func_8005FA38, &s)?;
        for k in 0..16 {
            let v = word(&s, START + 0x64 + 4 * k);
            prop_assert_eq!([0xA4, 0xE4].map(|off| word(&after, START + off + 4 * k)), [v; 2]);
        }
        let on = if kept.is_some() { 1 } else { word(&s, START + 0x1C8) };
        prop_assert_eq!(word(&after, START + 0x1C8), on);
        prop_assert_eq!(word(&after, post_node(6) + 4), word(&s, post_node(6) + 4) | 3);
    }
}

fn pose() -> BoxedStrategy<[f32; 6]> {
    (prop::array::uniform3(-500.0f32..500.0), -179.0f32..179.0, -80.0f32..80.0, -179.0f32..179.0).prop_map(|(p, a, b, c)| [p[0], p[1], p[2], a, b, c]).boxed()
}

/// Ten apart across the way, on the ground; the sign 22 above.
#[test]
fn func_8005FA38_row() {
    let places = |kept| {
        let s = put_posts(3, [100.0, 50.0, 1.0, 0.0, 0.0, 0.0], kept, [false; 7], true);
        let after = run("func_8005FA38", misc::func_8005FA38, &s).unwrap();
        core::array::from_fn::<_, 7, _>(|k| row(&after, post_node(k as u32) + 0x40))
    };
    let near = |a: [f32; 3], b: [f32; 3]| a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1.0e-3);
    let one = places(None);
    for (k, x) in [-25.0, -15.0, -5.0, 5.0, 15.0, 25.0].into_iter().enumerate() {
        assert!(near(one[k], [100.0 + x, 50.0, 1.0]), "{k} {:?}", one[k]);
    }
    assert!(near(one[6], [100.0, 50.0, 23.0]), "{:?}", one[6]);
    let two = places(Some([-7.0, 0.0, 2.0, 90.0, 0.0, 0.0]));
    for (k, x) in [-10.0, 0.0, 10.0].into_iter().enumerate() {
        assert!(near(two[k], [100.0 + x, 50.0, 1.0]), "{k} {:?}", two[k]);
        let there = two[3 + k];
        assert!(near([there[0], there[1].abs(), there[2]], [-7.0, x.abs(), 2.0]), "{k} {there:?}");
    }
    assert!(near(two[6], [-7.0, 0.0, 24.0]), "{:?}", two[6]);
}

// ---- func_800494D0: a menu's group of objects ----

const GROUPS: u32 = 0x800D_6DD8;
const OBJECTS: u32 = 0x8011_9670;
const SLOTS: u32 = 0x8011_A508;
const CAMERA: u32 = 0x8011_8D60;
const SLOT_AT: u32 = 0x8030_0000;
const GROUP_NODES: u32 = 0x8031_0000;
const DRAWN: u32 = 0x8011_A2A8;
const DT: u32 = 0x8012_0BF8;

fn group_node(k: u32) -> u32 {
    GROUP_NODES + 0x80 * k
}

#[derive(Clone, Debug)]
struct Groups {
    n: u32,
    size: f32,
    first: i32,
    count: i32,
    /// The groups' own nodes, the middle one, the objects'.
    nodes: [bool; 8],
    middle: bool,
    objects: Vec<bool>,
    slots: [bool; 8],
    angles: Vec<[f32; 2]>,
    sizes: Vec<[f32; 4]>,
    dt: f32,
    eye: [f32; 3],
    target: [f32; 3],
}

fn groups() -> BoxedStrategy<Groups> {
    let angle = || prop_oneof![4 => 0.0f32..360.0, 1 => -5.0f32..5.0, 1 => 355.0f32..365.0];
    let speed = || prop_oneof![4 => -40.0f32..40.0, 1 => Just(0.0f32)];
    (
        (prop_oneof![5 => 0u32..8, 1 => Just(6u32)], 0.0f32..2.0, 0i32..10, prop_oneof![1 => Just(0i32), 5 => 1i32..4]),
        (prop::array::uniform8(prop::bool::weighted(0.8)), prop::bool::weighted(0.8), prop::collection::vec(prop::bool::weighted(0.8), 20), prop::array::uniform8(prop::bool::weighted(0.8))),
        (prop::collection::vec((angle(), speed()).prop_map(|(a, v)| [a, v]), 35), prop::collection::vec(prop::array::uniform4(-20.0f32..20.0), 19), prop_oneof![Just(0.0f32), 0.0f32..0.5]),
        (prop::array::uniform3(-100.0f32..100.0), prop::array::uniform3(101.0f32..200.0)),
    )
        .prop_map(|((n, size, first, count), (nodes, middle, objects, slots), (angles, sizes, dt), (eye, target))| Groups { n, size, first, count, nodes, middle, objects, slots, angles, sizes, dt, eye, target })
        .boxed()
}

fn put_groups(seed: u64, c: &Groups) -> State {
    let mut s = state(seed);
    s.randomise_memory(seed ^ 0x94D0, GROUP_NODES, 0x80 * 32);
    s.randomise_memory(seed ^ 0x94D1, SP_AT - 0x400, 0x400);
    s.randomise_memory(seed ^ 0x94D2, SLOT_AT, 0x100);
    for k in 0..24 {
        let x = word(&s, SP_AT - 0x100 + 4 * k) as i32 as f32 / 2.0e8;
        wf(&mut s, CAMERA + 4 * k, x);
    }
    for k in 0..16 {
        wf(&mut s, 0x8011_8E20 + 4 * k, c.angles[k as usize][0] / 100.0);
    }
    put3(&mut s, CAMERA + 0x30, c.eye);
    put3(&mut s, 0x8011_8E50, c.target);
    // The nodes' slots: eight groups', the middle's, twenty objects'.
    let there = |k: usize| if k < 8 { c.nodes[k] } else if k == 8 { c.middle } else { c.objects[(k - 9) % 20] };
    for k in 0..29u32 {
        let slot = SLOT_AT + 4 * k;
        wr(&mut s, slot, if there(k as usize) { group_node(k) } else { 0 });
        let listed = k >= 8 || k == c.n || c.slots[k as usize];
        wr(&mut s, SLOTS + 0xF4 + 4 * k, if listed { slot } else { 0 });
        wr(&mut s, group_node(k), 0x1234);
    }
    for (k, a) in c.angles.iter().enumerate() {
        let at = match k {
            0..16 => GROUPS + 0x5C * (k as u32 / 2) + 0xC + 8 * (k as u32 % 2),
            _ => OBJECTS + 0x18 * (k as u32 - 16) + 0xC,
        };
        wf(&mut s, at, a[0]);
        wf(&mut s, at + 4, a[1]);
    }
    for (j, x) in c.sizes.iter().enumerate() {
        let q = OBJECTS + 0x18 * j as u32;
        put3(&mut s, q, [x[0], x[1], x[2]]);
        wf(&mut s, q + 0x14, x[3]);
    }
    for k in 0..8 {
        let r = GROUPS + 0x5C * k;
        wr(&mut s, r, c.first as u32);
        wr(&mut s, r + 4, (c.first + c.count - 1) as u32);
        wf(&mut s, r + 8, c.angles[k as usize][0] - 180.0);
    }
    // Each node drawn once: the reordering (func_80048F74) takes one of the
    // group's ids for every one it finds here, and reads past them otherwise.
    for k in 0..151 {
        wr(&mut s, DRAWN + 4 * k, group_node((k * 7) % 151));
    }
    wf(&mut s, DT, c.dt);
    (s.ctx.gpr[A1], s.ctx.gpr[A2]) = (sext(c.n), u64::from(c.size.to_bits()) | seed << 32);
    s
}

fn groups_check(s: &State, c: &Groups) -> Result<State, TestCaseError> {
    let after = run("func_800494D0", misc::func_800494D0, s)?;
    // Shown: the group's own node, the middle but for 6, the objects.
    let shown = |k: u32| word(&after, group_node(k) + 4) & 3 == 3;
    for k in 0..8 {
        if c.nodes[k as usize] && (c.slots[k as usize] || k == c.n) {
            prop_assert_eq!(shown(k), k == c.n, "group {}", k);
        }
    }
    if c.middle {
        prop_assert_eq!(shown(8), c.n != 6);
    }
    for j in 0..c.count as u32 {
        prop_assert!(!c.objects[j as usize] || shown(9 + j));
    }
    Ok(after)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1024))]

    /// Any group of up to three objects (func_80048F74's lists have room for no
    /// more), nodes there or not.
    #[test]
    fn func_800494D0(seed: u64, c in groups()) {
        groups_check(&put_groups(seed, &c), &c)?;
    }
}

/// The angles go round, the objects' at twice their speed; a group's object
/// stands beside the middle at its angle.
#[test]
fn func_800494D0_round() {
    let mut c = Groups { n: 2, size: 1.0, first: 3, count: 2, nodes: [true; 8], middle: true, objects: vec![true; 20], slots: [true; 8], angles: vec![[350.0, 40.0]; 35], sizes: vec![[2.0, 3.0, 0.0, 1.0]; 19], dt: 0.5, eye: [0.0; 3], target: [0.0, 100.0, 0.0] };
    c.angles[1] = [5.0, -20.0];
    c.angles[16 + 4] = [90.0, 0.0];
    let after = groups_check(&put_groups(1, &c), &c).unwrap();
    let angle = |a: u32| rf(&after, a);
    assert_eq!([angle(GROUPS + 0xC), angle(GROUPS + 0x14), angle(GROUPS + 0x5C + 0xC)], [10.0, 355.0, 10.0]);
    assert_eq!([angle(OBJECTS + 0xC), angle(OBJECTS + 0x18 * 4 + 0xC)], [30.0, 90.0]);
    let place = row(&after, 0x800A_508C);
    let (object, middle) = (row(&after, group_node(9 + 1) + 0x40), row(&after, group_node(8) + 0x40));
    assert_eq!(middle, place);
    // The camera looks along y: row 0 of its matrix is x.
    let d = [0, 1, 2].map(|k| object[k] - middle[k]);
    assert!((d[0].abs() - 2.0).abs() < 1.0e-3 && d[1].abs() < 1.0e-3 && d[2].abs() < 1.0e-3, "{d:?}");
}

// ---- func_8006E1CC: a computer pod's controls ----

const SNAP_ON: u32 = 0x800A_5998;
const TEST_ON: u32 = 0x8009_B7D8;
const TEST: u32 = 0x8009_B7D0;
const BUTTONS: u32 = 0x800D_76F0;
const EASED: u32 = 0x208;

#[derive(Clone, Debug)]
struct Controls {
    snap: u32,
    test: [u32; 2],
    buttons: u32,
    eased: f32,
    speed: f32,
    dt: f64,
}

fn controls() -> BoxedStrategy<Controls> {
    let on = || prop_oneof![1 => Just(0u32), 1 => any::<u32>()];
    (on(), any::<u32>(), on(), any::<u32>(), 0.0f32..1.0, 0.0f32..400.0, 0.0f64..0.05).prop_map(|(snap, a, b, buttons, eased, speed, dt)| Controls { snap, test: [a, b], buttons, eased, speed, dt }).boxed()
}

fn put_controls(s: &mut State, c: &Controls) {
    for (a, v) in [(SNAP_ON, c.snap), (TEST_ON, c.test[0]), (TEST, c.test[1]), (BUTTONS, c.buttons)] {
        wr(s, a, v);
    }
    wf(s, POD + EASED, c.eased);
    wf(s, POD + 0x1A0, c.speed);
    s.rdram.mem().write_f64(TIME, c.dt);
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1536))]

    /// func_8006D150's pods, the test switches and the buttons any.
    #[test]
    fn func_8006E1CC(seed: u64, wk in chained(), ids in ids(), fork in prop_oneof![2 => Just(0u32), 1 => 1u32..8], c in steer(), k in controls(), two in prop::bool::weighted(0.7)) {
        let mut s = put_steer(seed, &wk, &ids, fork, &c);
        put_controls(&mut s, &k);
        let flags = if two { c.flags[0] & !0xF | 2 } else { c.flags[0] };
        wr(&mut s, POD + 0x60, flags);
        let after = run("func_8006E1CC", misc::func_8006E1CC, &s)?;
        let eased = [&s, &after].map(|s| word(s, POD + EASED));
        // (Bit 12 may be set by the test's button.)
        if flags & 0xF != 2 {
            prop_assert_eq!(eased[0], eased[1]);
            prop_assert_eq!(word(&after, POD + 0x18C), word(&s, POD + 0x18C));
        } else if flags & 0x4000 != 0 {
            prop_assert_eq!((eased[0], word(&after, POD + 0x18C)), (eased[1], 0));
        } else if c.flags[1] & 0x20 != 0 && k.speed >= 200.0 {
            prop_assert!(f32::from_bits(eased[1]) >= k.eased);
        } else {
            prop_assert!(f32::from_bits(eased[1]) <= k.eased);
        }
    }
}

/// Which message goes where: a pool's callback that a pod of its kind gets
/// it by. (func_80060030's records nothing; the frame's words are the
/// message.)
#[test]
fn func_8006E1CC_messages() {
    let ids = vec![[0; 8]; N as usize];
    let base = Steer { track: 0, near: 0, off: 0.0, speed: 500, flags: [0; 2], ahead: 1.0, want: 100.0, at: [45.0, 3.0, 0.0], turned: [0.0; 3], rate: [1.0; 2] };
    let sent = |snap: u32, test: [u32; 2], buttons: u32| {
        let mut s = put_steer(8, &straight(), &ids, 0, &base);
        put_controls(&mut s, &Controls { snap, test, buttons, eased: 0.5, speed: 300.0, dt: 0.02 });
        for k in [0x24, 0x28] {
            wr(&mut s, SP_AT - 0x50 + k, 7);
        }
        let after = run("func_8006E1CC", misc::func_8006E1CC, &s).unwrap();
        ([0x24, 0x28].map(|k| word(&after, SP_AT - 0x50 + k)), word(&after, POD + 0x60) >> 12 & 1)
    };
    let snap = u32::from_be_bytes(*b"Snap");
    assert_eq!(sent(0, [0x100, 0], 0xC00), ([7, 7], 0));
    assert_eq!(sent(0, [!0x100, 1], 0xC00), ([7, 7], 0));
    assert_eq!(sent(1, [0, 1], 0xC00), ([snap, 2], 0));
    assert_eq!(sent(0, [0x100, 1], !0xC00), ([7, 7], 0));
    assert_eq!(sent(0, [0x100, 1], 0xC00), ([snap, u32::MAX], 0));
    assert_eq!(sent(0, [0x100, 1], 0x400), ([snap, 1], 0));
    assert_eq!(sent(1, [0x100, 1], 0x400), ([snap, 1], 0));
}

// ---- func_80074474: a pod heard ----

/// Below this the pod passes by with a sound of its own.
const FAR: u32 = 0x800A_D970;

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1536))]

    /// func_80073CD0's pods; the flags that make one an engine or not.
    #[test]
    fn func_80074474(seed: u64, wk in chained(), ids in ids(), fork in prop_oneof![2 => Just(0u32), 1 => 1u32..8], mut e in engine(), far in prop_oneof![3 => 0i32..1200, 1 => 495i32..505, 1 => any::<i32>()], own in prop::array::uniform2(prop::bool::weighted(0.25)), speed in 0.0f32..900.0) {
        e.flags[0] = e.flags[0] & !0x20 | u32::from(own[0]) << 5;
        // (Now and then none of the bits below, either.)
        e.flags[1] = e.flags[1] & if seed % 3 == 0 { 0xF800_0000 } else { !(1 << 26) } | u32::from(own[1]) << 26;
        let mut s = put_engine(seed, &wk, &ids, fork, &e);
        wr(&mut s, POD + 0x1998, far as u32);
        if !own[0] && !own[1] {
            wf(&mut s, POD + 0x1A0, speed);
        }
        let after = run("func_80074474", misc::func_80074474, &s)?;
        let engine = own[0] || own[1] || e.flags[0] & 0x100 != 0 && e.players == 0;
        let limit = s.rdram.mem().read_f64(FAR);
        if !engine && f64::from(far) >= limit {
            // Nothing at all.
            for a in (0x8010_0000..0x8013_0000).step_by(4) {
                prop_assert_eq!(word(&after, a), word(&s, a), "{:#X}", a);
            }
        } else if !engine {
            // The sound's arguments on the frame.
            let arg = |k: u32| word(&after, SP_AT - 0x38 + 0x10 + 4 * k);
            prop_assert_eq!([arg(0), arg(1), arg(2), arg(3), arg(4)], [POD + 0x50, 1, 0, 10.0f32.to_bits(), 500.0f32.to_bits()]);
        }
    }
}

// ---- func_8006FB00: a pod steered by the computer ----

const POOL_LIST: u32 = 0x8031_0000;
const OTHERS: u32 = 0x8031_1000;

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1536))]

    /// func_8006E1CC's pods, with parts on fire, and the others about them. (The
    /// other ways are in depth22_8006E6F8.rs.)
    #[test]
    fn func_8006FB00_computer(seed: u64, wk in chained(), ids in ids(), fork in prop_oneof![2 => Just(0u32), 1 => 1u32..8], c in steer(), k in controls(), races in prop::bool::weighted(0.8), count in 0u32..5,
                              off in prop::collection::vec(prop::array::uniform3(-30.0f32..30.0), 4), parts in prop::collection::vec((0.2f32..1.0, 0.0f32..0.9, any::<u32>()), 6),
                              x in prop::array::uniform6(0.5f32..3.0), left in prop_oneof![1 => Just(0.0f32), 1 => -3.0f32..3.0]) {
        let mut s = put_steer(seed, &wk, &ids, fork, &c);
        put_controls(&mut s, &k);
        let flags = c.flags[0] & !0x60 | 0x80;
        wr(&mut s, POD + 0x60, if races { flags & !0xF | 2 } else { flags });
        s.randomise_memory(seed ^ 0xFB00, POOL_LIST, 0x2000);
        wr(&mut s, game::pools::POOLS, POOL_LIST);
        for (off, v) in [(0, POOL_LIST + 0x100), (4, 0), (0x100, u32::from_be_bytes(*b"Test")), (0x104, 1), (0x108, count), (0x10C, 0x200), (0x110, OTHERS), (0x124, 0)] {
            wr(&mut s, POOL_LIST + off, v);
        }
        for (k, off) in (0..).zip(&off) {
            let at = [0, 1, 2].map(|i| c.at[i] + off[i]);
            put3(&mut s, OTHERS + 0x200 * k + 0x50, at);
        }
        for (k, &(size, damage, bits)) in (0..).zip(&parts) {
            wf(&mut s, POD + 0x270 + 4 * k, size);
            wf(&mut s, POD + 0x288 + 4 * k, damage);
            wr(&mut s, POD + 0x2A0 + 4 * k, bits);
        }
        wr(&mut s, POD + 0x1E70, RECORD);
        for (off, x) in [0x98, 0x1AC, 0x230, 0x234, 0x12C, 0x134].into_iter().zip(x) {
            wf(&mut s, POD + off, x);
        }
        for (off, x) in [(0x2BC, 0.3), (0x2C0, 5.0), (0x130, k.speed), (0x264, left)] {
            wf(&mut s, POD + off, x);
        }
        let after = run("func_8006FB00", misc::func_8006FB00, &s)?;
        let now = |off: u32| rf(&after, POD + off);
        let most = now(0x74) * now(0x22C);
        prop_assert!(now(0x1F0).abs() <= most.abs(), "{} {}", now(0x1F0), most);
        if now(0x264) > 0.0 {
            prop_assert_eq!(now(0x18C), 0.0);
        }
        // Its repairs, with bit 26.
        prop_assert_eq!(word(&after, POD + 0x2BC) != word(&s, POD + 0x2BC), c.flags[1] >> 26 & 1 != 0);
    }
}

/// Going backward the gear stays the lowest. The grip's bound of a half is
/// strict and exact.
#[test]
fn func_80073CD0_edges() {
    let ids = vec![[0; 8]; N as usize];
    let base = Engine { track: (0, 0), kind: 3, player: Some(0), players: 1, flags: [2, 0], speed: 0.0, top: 500.0, gears: [0; 4], boosts: [0.5; 4], once: 0, grip: 0.0, vol: 0.5, dt: 0.0, parts: vec![[0.5, 0.0]; 24] };
    for speed in [-1.0, -0.1, -0.011, -0.01, -0.009, 0.0] {
        for gear in 0..3 {
            let e = Engine { speed, gears: [gear; 4], ..base.clone() };
            let s = put_engine(3, &straight(), &ids, 0, &e);
            let after = engine_check(&s, &e).unwrap();
            assert_eq!(word(&after, GEARS), gear.saturating_sub(1), "{speed} {gear}");
        }
    }
    for grip in [0.499, 0.5, 0.500_01, 0.502, 0.6] {
        for flag in [0, 0x200] {
            let e = Engine { grip, flags: [2, flag], ..base.clone() };
            engine_check(&put_engine(4, &straight(), &ids, 0, &e), &e).unwrap();
        }
    }
}

/// A pod right at the place it steers for (less than a hundredth away) turns
/// nowhere; a little farther it does.
#[test]
fn func_8006D150_there() {
    let ids = vec![[0; 8]; N as usize];
    let base = Steer { track: 0, near: 0, off: 0.0, speed: 500, flags: [0; 2], ahead: 1.0, want: 100.0, at: [45.0, 0.0, 0.0], turned: [-90.0, 0.0, 0.0], rate: [2.0, 0.5] };
    // The place is the same wherever the pod is.
    let go = |at: [f32; 3]| {
        let s = put_steer(7, &straight(), &ids, 0, &Steer { at, ..base.clone() });
        let mut s = s;
        wf(&mut s, POD + 0x1F0, 77.0);
        run("func_8006D150", misc::func_8006D150, &s).unwrap()
    };
    let first = go(base.at);
    let place = [0xB8u32, 0xBC, 0xC0].map(|k| rf(&first, SP_AT - 0xC8 + k));
    for (off, turns) in [(0.0, false), (0.005, false), (0.015, true), (0.03, true)] {
        let after = go([place[0], place[1] + off, place[2]]);
        assert_eq!([0xB8u32, 0xBC, 0xC0].map(|k| rf(&after, SP_AT - 0xC8 + k)), place);
        assert_eq!(rf(&after, POD + 0x1F0) != 77.0, turns, "{off} {place:?}");
    }
}
