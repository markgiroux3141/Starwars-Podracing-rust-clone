//! A view's camera each frame (func_80043598) and its messages
//! (func_80043CD0), game::misc. Recompiled C vs Rust with the callees as C:
//! registers and whole RDRAM (`compare`); then what the functions leave.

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

// ---- func_800419EC: a view's closing steps ----

const VIEW: u32 = 0x8036_0000;
const POD: u32 = 0x8036_1000;
const INFO: u32 = 0x8036_4000;
const KIND: u32 = 0x8036_4100;
const MARKER: u32 = 0x8036_4200;
/// The pods' records, 0x6C bytes each.
const RECORDS: u32 = 0x800A_5CA0;
const CAMERAS: u32 = 0x8012_0DF0;
const PLAYERS: u32 = 0x8011_B1BC;
/// The test's switch, the time to the next view, its number, the numbers'
/// states.
const TEST: u32 = 0x800A_5998;
const NEXT_IN: u32 = 0x800A_4AD8;
const NUMBER: u32 = 0x800A_4ADC;
const STATES: u32 = 0x800A_4AE0;
const RANDOM: u32 = 0x8012_0C30;
const SEEDED: u32 = 0x800A_6770;

/// Plain floats: `n` words from `a`.
fn floats(s: &mut State, seed: u64, a: u32, n: u32, by: f32) {
    let mut x = seed | 1;
    for k in 0..n {
        x = x.wrapping_mul(0x5851_F42D_4C95_7F2D).wrapping_add(0x1405_7B7E_F767_814F);
        wf(s, a + 4 * k, ((x >> 40) as u32 as i32 - 0x80_0000) as f32 / 8_388_608.0 * by);
    }
}

#[derive(Clone, Debug)]
struct View {
    seed: u64,
    wk: Walk,
    state: u32,
    camera: u32,
    pod: bool,
    kind: u32,
    flags: [u32; 2],
    /// A closing camera's step, the timer.
    step: u32,
    timer: f32,
    /// The fog's flags and colours.
    fog: u32,
    colours: [i32; 6],
    /// Drawn; the players (with none and no frame time, func_80042BB8 has inf
    /// times 0); the marker there.
    drawn: bool,
    players: u32,
    marker: bool,
    test: u32,
    next: f32,
    number: i32,
    speed: f32,
}

fn view() -> BoxedStrategy<View> {
    (
        (any::<u64>(), walk(), prop_oneof![8 => 1u32..10, 1 => Just(0u32), 1 => any::<u32>()], prop_oneof![9 => 0u32..4, 1 => Just(u32::MAX)], prop::bool::weighted(0.95)),
        (0u32..23, any::<u32>(), any::<u32>(), prop::sample::select(vec![0u32, 2, 3]), -0.5f32..9.0, any::<u32>()),
        (prop::array::uniform6(0i32..256), prop::bool::weighted(0.7), 1u32..5, any::<bool>(), prop_oneof![3 => Just(0u32), 1 => any::<u32>()], prop_oneof![2 => -0.1f32..0.1, 1 => 0.0f32..10.0], 0i32..7),
        prop_oneof![1 => 0.0f32..100.0, 1 => 100.0f32..900.0],
    )
        .prop_map(|((seed, wk, state, camera, pod), (kind, f0, f1, step, timer, fog), (colours, drawn, players, marker, test, next, number), speed)| View {
            seed,
            wk,
            state,
            camera,
            pod,
            kind,
            flags: [f0, f1],
            step,
            timer,
            fog,
            colours,
            drawn,
            players,
            marker,
            test,
            next,
            number,
            speed,
        })
        .boxed()
}

fn put_view(c: &View) -> State {
    let mut s = walk_state(c.seed, &c.wk);
    floats(&mut s, c.seed ^ 1, VIEW, 0x100, 40.0);
    floats(&mut s, c.seed ^ 2, POD, 0x800, 40.0);
    s.randomise_memory(c.seed ^ 0x3598, SP_AT - 0x600, 0x640);
    s.randomise_memory(c.seed ^ 0x3599, MARKER, 0x40);
    floats(&mut s, c.seed ^ 3, CAMERAS, 4 * 0x5C, 90.0);
    // The pod's matrix and the view's, as the game makes them.
    let mut t = s.clone();
    for (k, a) in [POD + 0x20, VIEW + 0x20, POD + 0x490].into_iter().enumerate() {
        let angle = |j: u32| u64::from((rf(&s, VIEW + 0x300 + 12 * k as u32 + 4 * j) * 4.0).to_bits());
        call_c(&mut t, 0x100, &[(A0, sext(a)), (A1, angle(0)), (A2, angle(1)), (A3, angle(2))], imports::func_8001745C);
        for j in 0..12 {
            wr(&mut s, a + 4 * j, word(&t, a + 4 * j));
        }
        wf(&mut s, a + 0x3C, 1.0);
    }
    for k in 0..12 {
        let x = word(&s, WALKER + 4 * k);
        wr(&mut s, POD + 0xAC + 4 * k, x);
        if c.step != 0 {
            wr(&mut s, VIEW + 0x1B4 + 4 * k, x);
        }
    }
    let view = seed_word(c);
    for (a, v) in [
        (POD + 0x60, c.flags[0]),
        (POD + 0x64, c.flags[1]),
        (POD + 0x1E70, INFO),
        (POD + 0x254, if c.marker { MARKER } else { 0 }),
        (MARKER, 0x1234),
        // The node func_80060C6C shows or hides, or none.
        (0x8011_AC80, if view & 4 != 0 { MARKER } else { 0 }),
        (INFO + 0x18, KIND),
        (KIND, c.kind),
        (VIEW + 0xF4, if c.pod { POD } else { 0 }),
        (VIEW + 0x74, c.camera),
        (VIEW + 0x78, view),
        (VIEW + 0x7C, c.state),
        (VIEW + 0x80, 1 + (view & 3)),
        (VIEW + 0x6C, c.step),
        (VIEW + 0x2A8, c.fog),
        (VIEW + 0x2AC, view.rotate_left(9)),
        (TEST, c.test),
        (NUMBER, c.number as u32),
    ] {
        wr(&mut s, a, v);
    }
    for (k, v) in c.colours.into_iter().enumerate() {
        wr(&mut s, VIEW + 0x2BC + 4 * k as u32, v as u32);
    }
    for k in 0..4u32 {
        let r = CAMERAS + 0x170 * k;
        wr(&mut s, PLAYERS + 4 * k, u32::from(k < c.players));
        wr(&mut s, r, c.seed as u32 & !1 | u32::from(c.drawn));
        wr(&mut s, r + 4, if k == 2 { view } else { view + 1 + k });
        for (off, v) in [(0x20, 8), (0x24, 8), (0x28, 312), (0x2C, 232)] {
            wr(&mut s, r + off, v);
        }
    }
    for (a, x) in [(POD + 0x1A0, c.speed), (VIEW + 0x70, c.timer), (NEXT_IN, c.next), (0x800A_4AD4, 1.0), (0x800A_6664, 1.0)] {
        wf(&mut s, a, x);
    }
    wr(&mut s, 0x8011_4470, 320 << 16 | 240);
    wr(&mut s, RANDOM, (c.seed >> 32) as u32);
    s.rdram.mem().write_u8(SEEDED, 1);
    s.ctx.gpr[A0] = sext(VIEW);
    s
}

/// The id of the view.
fn seed_word(c: &View) -> u32 {
    (c.seed >> 20) as u32 & 0xFFFF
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

fn view_check(c: &View) -> Result<(State, State), TestCaseError> {
    let s = put_view(c);
    let after = run("func_80043598", misc::func_80043598, &s)?;
    let same = |a: u32| word(&after, a) == word(&s, a);
    if c.state == 0 || c.camera as i32 <= -1 {
        prop_assert!((0..0x100).all(|k| same(VIEW + 4 * k)));
        return Ok((s, after));
    }
    // The state, and the pod's bit 20.
    let (mut state, mut bit) = (c.state, c.flags[0] >> 20 & 1);
    let time = (f64::from(c.next) - c.wk.dt) as f32;
    if c.pod && c.test != 0 {
        (state, bit) = (4, 0);
    } else if c.pod && c.flags[0] & 0x20 == 0 {
        if time <= 0.0 {
            let r = randoms(&s, 2);
            let n = ((c.number as f32 + 7.0 * r[1]) as i32) % 7;
            let h = word(&s, (STATES + 2 * n as u32) & !3) >> (16 * (1 - (n & 1)));
            (state, bit) = (h as u16 as i16 as u32, u32::from(n == 6));
            prop_assert_eq!((rf(&after, NEXT_IN), word(&after, NUMBER) as i32), (r[0] * 7.0 + 3.0, n));
        } else {
            prop_assert_eq!(rf(&after, NEXT_IN), time);
        }
    }
    prop_assert_eq!(word(&after, POD + 0x60) >> 20 & 1, bit);
    // (The swing round the pod and the closing cameras end by themselves.)
    if state == 7 {
        prop_assert!([7, 1].contains(&word(&after, VIEW + 0x7C)));
    } else if state < 8 {
        prop_assert_eq!(word(&after, VIEW + 0x7C), state);
    }
    Ok((s, after))
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1536))]

    /// Every state, any pod near its spline, drawn or not, the fog easing.
    #[test]
    fn func_80043598(c in view()) {
        view_check(&c)?;
    }
}

/// The camera's record gets the view's word 0x2AC at its places 3 and 4 only
/// if the view is drawn; with the test's switch its place 4 is -0x100.
#[test]
fn func_80043598_drawn() {
    let mut runner = proptest::test_runner::TestRunner::deterministic();
    let base = view().new_tree(&mut runner).unwrap().current();
    let base = View { state: 3, camera: 1, pod: true, test: 0, flags: [0x20, 0], ..base };
    for (drawn, test) in [(false, 0), (true, 0), (true, 5)] {
        let (s, after) = view_check(&View { drawn, test, ..base.clone() }).unwrap();
        let r = CAMERAS + 0x170;
        let own = word(&s, VIEW + 0x2AC);
        // (What func_8001811C sets, by the C on its own.)
        let mut w = s.clone();
        if drawn {
            for (what, v) in [(4, if test != 0 { (-0x100i32) as u32 } else { own }), (3, own)] {
                call_c(&mut w, 0x400, &[(A0, sext(r)), (A1, what), (A2, sext(v))], imports::func_8001811C);
            }
        }
        let changed: Vec<u32> = (0..0x5C).map(|k| r + 4 * k).filter(|&a| word(&w, a) != word(&s, a)).collect();
        assert_eq!(changed.is_empty(), !drawn);
        for a in changed {
            assert_eq!(word(&after, a), word(&w, a), "{a:#X}");
        }
    }
}

// ---- func_80043CD0: a view's messages ----

const MSG: u32 = 0x8036_5000;
const EXTRA: u32 = 0x8036_5080;
const VECTORS: u32 = 0x8036_5100;
const IDS: [&[u8; 4]; 7] = [b"CBut", b"Deth", b"Load", b"NAsn", b"RSet", b"Shak", b"Swee"];

/// The message `id` with the words `args`.
fn put_message(c: &View, id: u32, args: [u32; 2]) -> State {
    let mut s = put_view(c);
    s.randomise_memory(c.seed ^ 0x3CD0, MSG, 0x100);
    floats(&mut s, c.seed ^ 5, VECTORS, 0x30, 100.0);
    for (k, v) in [id, args[0], args[1], VECTORS, VECTORS + 0x10, VECTORS + 0x20].into_iter().enumerate() {
        wr(&mut s, MSG + 4 * k as u32, v);
    }
    for (r, v) in [(A0, VIEW), (A1, MSG), (A2, EXTRA)] {
        s.ctx.gpr[r] = sext(v);
    }
    s
}

fn message_check(c: &View, id: u32, args: [u32; 2]) -> Result<(State, State), TestCaseError> {
    let s = put_message(c, id, args);
    let after = run("func_80043CD0", misc::func_80043CD0, &s)?;
    let known = IDS.iter().any(|&i| u32::from_be_bytes(*i) == id);
    prop_assert_eq!(after.ctx.gpr[V0], u64::from(known));
    let own = args[0] == word(&s, VIEW + 0xF4);
    let is = |i: &[u8; 4]| u32::from_be_bytes(*i) == id;
    let state = word(&after, VIEW + 0x7C);
    if is(b"CBut") && own {
        let want = match c.state {
            7 => 4,
            1 | 3 => 4,
            4 => 5,
            5 => 2,
            2 => 1,
            x => x,
        };
        prop_assert_eq!([state, word(&after, VIEW + 0x80), word(&after, VIEW + 0x84)], [want, want, 0]);
    } else if is(b"Deth") && own {
        prop_assert_eq!(state, if args[1] != 0 { 9 } else { 8 });
        for (to, from) in [(0x15C, VECTORS), (0x168, VIEW + 0x50), (0x174, VECTORS + 0x10), (0x180, VECTORS + 0x20)] {
            for k in 0..3 {
                prop_assert_eq!(word(&after, VIEW + to + 4 * k), word(&s, from + 4 * k));
            }
        }
    } else if is(b"NAsn") {
        prop_assert_eq!([state, word(&after, VIEW + 0x74), word(&after, VIEW + 0xF4)], [1, args[0], args[1]]);
        if args[1] != 0 {
            let r = RECORDS + 0x6C * c.kind;
            let h = (f64::from(rf(&s, r + 0x50)) + f64::from(rf(&s, POD + 0x19B4)) * 0.75) as f32;
            prop_assert_eq!([rf(&after, VIEW + 0x148), rf(&after, VIEW + 0x14C)], [rf(&s, r + 0x4C), h]);
        }
    } else if is(b"Load") || is(b"RSet") {
        prop_assert_eq!([state, word(&after, VIEW + 0x74), word(&after, VIEW + 0xF4)], [0, u32::MAX, 0]);
    } else if is(b"Swee") && args[0] != 0 {
        prop_assert_eq!((state, rf(&after, VIEW + 0x70)), (7, -1.0));
    } else if is(b"Swee") {
        // The swing's end, by the C on its own.
        let mut w = s.clone();
        call_c(&mut w, 0xA0, &[(A0, sext(VIEW))], imports::func_800419B4);
        prop_assert_eq!((state, word(&after, VIEW + 0x70)), (word(&w, VIEW + 0x7C), word(&w, VIEW + 0x70)));
    } else {
        prop_assert_eq!(state, c.state);
    }
    Ok((s, after))
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2048))]

    /// Every message, for the view's pod or another; ones it doesn't know.
    #[test]
    fn func_80043CD0(c in view(), k in 0usize..8, other: u32, first in prop_oneof![3 => Just(POD), 1 => Just(0u32), 1 => 0u32..4], second in prop_oneof![1 => Just(0u32), 1 => Just(POD)]) {
        let id = IDS.get(k).map_or(other, |&i| u32::from_be_bytes(*i));
        message_check(&c, id, [first, second])?;
    }
}

/// The next view is drawn with no time left to the bit, not with a bit of it.
#[test]
fn func_80043598_out() {
    let mut runner = proptest::test_runner::TestRunner::deterministic();
    let base = view().new_tree(&mut runner).unwrap().current();
    let base = View { state: 3, camera: 1, pod: true, test: 0, flags: [0, 0], players: 1, ..base };
    for (next, draws) in [(0.25, true), (0.2500001, false), (0.2499999, true)] {
        let c = View { next, wk: Walk { dt: 0.25, ..base.wk.clone() }, ..base.clone() };
        let (_, after) = view_check(&c).unwrap();
        assert_eq!(rf(&after, NEXT_IN) >= 3.0, draws, "{next}");
    }
}

// ---- func_80043B6C: a view's camera that shakes ----

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1024))]

    #[test]
    fn func_80043B6C(c in view(), most in prop_oneof![3 => 0.0f32..20.0, 1 => Just(0.0f32), 1 => -5.0f32..0.0], sway in -25.0f32..25.0, by in -200.0f32..200.0, ground in prop::option::of(any::<u32>()), named in prop::bool::weighted(0.7)) {
        const GROUND: u32 = 0x8036_6000;
        const TEXTS: u32 = 0x800A_4970;
        let mut s = put_view(&c);
        for (a, x) in [(VIEW + 0x39C, sway), (VIEW + 0x3A0, by), (VIEW + 0x3A4, most)] {
            wf(&mut s, a, x);
        }
        // (At most ten kinds: more than that is more than the room for their names.)
        let kinds = ground.unwrap_or(0) & 0x2003_1554;
        for (a, v) in [(VIEW + 0x2A4, if ground.is_some() { GROUND } else { 0 }), (GROUND + 0x2C, kinds), (0x800A_4AB0, u32::from(named)), (TEXTS, 0)] {
            wr(&mut s, a, v);
        }
        let mut w = s.clone();
        call_c(&mut w, 0x28, &[], imports::func_80043598);
        let after = run("func_80043B6C", misc::func_80043B6C, &s)?;
        let far = (f64::from(sway) + f64::from(by) * s.rdram.mem().read_f64(0x8012_0BF0)) as f32;
        let turns = far.abs() > most;
        let put = if turns { if far > 0.0 { most } else { -most } } else { far };
        let want = if most > 0.0 { [put, if turns { -by } else { by }, rf(&w, VIEW + 0x140) + put, rf(&w, VIEW + 0x58) + put * 0.5] } else { [sway, by, rf(&w, VIEW + 0x140), rf(&w, VIEW + 0x58)] };
        prop_assert_eq!([0x39C, 0x3A0, 0x140, 0x58].map(|off| rf(&after, VIEW + off)), want);
        let written = named && kinds != 0 && word(&w, VIEW + 0x7C) != 0 && c.camera != u32::MAX;
        prop_assert_eq!(word(&after, TEXTS), word(&w, TEXTS) + u32::from(written));
    }
}
