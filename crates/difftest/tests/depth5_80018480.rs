//! A pod shown whole from its parts, outside the race (func_80018480),
//! game::misc. Recompiled C vs Rust with the callees as C: registers and
//! whole RDRAM (`compare`) on random states, a few facts asserted beside, and
//! cases worked out by hand.

// Tests are named after the functions (func_8005F948), capitals included.
#![allow(non_snake_case)]

use difftest::rom::baserom;
use difftest::{compare, State};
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

fn wf(s: &mut State, a: u32, v: f32) {
    wr(s, a, v.to_bits());
}

fn rf(s: &State, a: u32) -> f32 {
    f32::from_bits(word(s, a))
}

fn row(s: &State, a: u32) -> [f32; 3] {
    [rf(s, a), rf(s, a + 4), rf(s, a + 8)]
}

fn put3(s: &mut State, a: u32, v: [f32; 3]) {
    for (k, x) in v.into_iter().enumerate() {
        wf(s, a + 4 * k as u32, x);
    }
}

const RANDOM: u32 = 0x8012_0C30;
const SEEDED: u32 = 0x800A_6770;

fn put_random(s: &mut State, x: u32) {
    wr(s, RANDOM, x);
    s.rdram.mem().write_u8(SEEDED, 1);
}

/// A quiet stream of numbers from a seed, `-1.0..1.0`.
struct Stream(u64);

impl Stream {
    fn next(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(0x5851_F42D_4C95_7F2D).wrapping_add(0x1405_7B7E_F767_814F);
        ((self.0 >> 40) as u32 as i32 - 0x80_0000) as f32 / 8_388_608.0
    }

    fn put(&mut self, s: &mut State, a: u32, n: u32, by: f32) {
        for k in 0..n {
            let x = self.next() * by;
            wf(s, a + 4 * k, x);
        }
    }
}

const LIST: u32 = 0x8038_0000;
const FROM: u32 = 0x8038_0200;
const WALLS: u32 = 0x8031_0000;
/// The counter, the time, the object whose boxes are taken at 4, the test
/// switches and the buttons.
const LEFT: u32 = 0x800A_21AC;
const TIME: u32 = 0x8012_0C00;
const BOXED: u32 = 0x8011_A544;
const SWITCHES: u32 = 0x8009_B7D8;
const PRESSED: u32 = 0x800D_76F4;
/// The places in the kinds' models.
const PLACES: u32 = 0x800A_5CA0;

/// The offsets of the list's nodes.
const NODES: [u32; 25] = [
    0, 4, 8, 0xC, 0x10, 0x14, 0x18, 0x1C, 0x20, 0x24, 0x28, 0x2C, 0x30, 0x34, 0x70, 0x74, 0xA8, 0xAC, 0xEC, 0xF8, 0xFC, 0x100, 0x128, 0x12C, 0x130,
];

/// The node of the list's place `off`.
fn part(off: u32) -> u32 {
    let k = NODES.iter().position(|&o| o == off).unwrap() as u32;
    0x8030_0000 + 0x8000 * (k / 16) + 0x400 * (k % 16)
}

/// A node: type `ty` with a child, which has a material (`kind` above 0) with
/// a texture and a colour (above 1), a box, and a display list and corners of
/// its own; a transform of plain numbers.
fn node(s: &mut State, off: u32, ty: u32, kind: u8, x: &mut Stream) {
    let n = part(off);
    let k = NODES.iter().position(|&o| o == off).unwrap() as u32;
    let (child, mat, texture, colour) = (n + 0x100, n + 0x140, n + 0x180, n + 0x200);
    x.put(s, n + 0x1C, 12, 20.0);
    x.put(s, child + 8, 6, 20.0);
    x.put(s, WALLS + 0x400 * k, 0x100, 30.0);
    for (a, v) in [
        (n, ty),
        (n + 0x14, 1),
        (n + 0x18, n + 0x80),
        (n + 0x80, child),
        (child, if kind > 0 { mat } else { 0 }),
        (child + 0x30, WALLS + 0x400 * k),
        (child + 0x34, WALLS + 0x400 * k + 0x100),
        (mat + 8, if kind > 1 { texture } else { 0 }),
        (mat + 0xC, if kind > 1 { colour } else { 0 }),
    ] {
        wr(s, a, v);
    }
}

#[derive(Clone, Debug)]
struct Whole {
    seed: u64,
    /// Which of [`NODES`] are there; no list at all.
    there: u32,
    none: bool,
    kind: u32,
    weighed: bool,
    looks: u8,
    sized: bool,
    by: Option<f32>,
    size: [f32; 3],
    low: f32,
    sway: bool,
    burn: [f32; 2],
    left: i32,
    time: f64,
    test: [bool; 3],
}

impl Whole {
    fn has(&self, off: u32) -> bool {
        self.there >> NODES.iter().position(|&o| o == off).unwrap() & 1 != 0
    }
}

fn whole() -> BoxedStrategy<Whole> {
    (
        (any::<u64>(), (any::<u32>(), any::<u32>(), prop::bool::weighted(0.3)).prop_map(|(a, b, no_cables)| (a | b) & if no_cables { !(0xF << 10) } else { u32::MAX }), prop::bool::weighted(0.02), 0u32..23, any::<bool>(), 0u8..3),
        (any::<bool>(), prop::option::weighted(0.5, prop_oneof![0.0f32..7.0, Just(5.0f32), Just(0.1f32), Just(0.01f32)]), prop::array::uniform3(0.05f32..3.0), -50.0f32..50.0, any::<bool>()),
        (prop::array::uniform2(-0.5f32..1.5), prop_oneof![4 => 0i32..8, 1 => -3i32..200], 0.0f64..500.0, prop::array::uniform3(prop::bool::weighted(0.6))),
    )
        .prop_map(|((seed, there, none, kind, weighed, looks), (sized, by, size, low, sway), (burn, left, time, test))| Whole {
            seed,
            // The cables' ends are there when a cable is.
            there: if there >> 10 & 0xF != 0 { there | 0x3E } else { there },
            none,
            kind,
            weighed,
            looks,
            sized,
            by,
            size,
            low,
            sway,
            burn,
            left,
            time,
            test,
        })
        .boxed()
}

fn put_whole(c: &Whole) -> State {
    let mut s = state(c.seed);
    let mut x = Stream(c.seed ^ 0x8480);
    s.randomise_memory(c.seed ^ 0x8481, SP_AT - 0x400, 0x500);
    s.randomise_memory(c.seed ^ 0x8482, LIST, 0x200);
    for (k, off) in NODES.into_iter().enumerate() {
        let weighed = c.weighed && [4, 8, 0xC, 0x10, 0x14].contains(&off);
        node(&mut s, off, if weighed { 0x5066 } else { 0x3064 }, (k as u8 + c.looks) % 3, &mut x);
        wr(&mut s, LIST + off, if c.has(off) { part(off) } else { 0 });
    }
    wr(&mut s, LIST + 0xF0, c.kind);
    x.put(&mut s, FROM, 16, 1.0);
    x.put(&mut s, FROM + 0x30, 3, 80.0);
    if let Some(by) = c.by {
        wf(&mut s, 0x800A_31FC + 0x34 * c.kind, by);
    }
    wr(&mut s, LEFT, c.left as u32);
    s.rdram.mem().write_f64(TIME, c.time);
    wr(&mut s, BOXED, LIST);
    // (The other bits are any.)
    let noise = (c.seed >> 16) as u32;
    wr(&mut s, SWITCHES, noise & !0x80 | if c.test[0] { 0x80 } else { 0 });
    wr(&mut s, PRESSED, noise.rotate_left(9) & !0x1400 | if c.test[1] { 0x400 } else { 0 } | if c.test[2] { 0x1000 } else { 0 });
    put_random(&mut s, (c.seed >> 32) as u32);
    let sp = SP_AT;
    for (r, v) in [(A0, if c.none { 0 } else { LIST }), (A1, FROM), (A2, u32::from(c.sized)), (A3, c.size[0].to_bits())] {
        s.ctx.gpr[r] = sext(v);
    }
    for (off, v) in [(0x10, c.size[1].to_bits()), (0x14, c.size[2].to_bits()), (0x18, c.low.to_bits()), (0x1C, u32::from(c.sway)), (0x20, c.burn[0].to_bits()), (0x24, c.burn[1].to_bits())] {
        wr(&mut s, sp + off, v);
    }
    s
}

fn whole_check(c: &Whole) -> Result<(State, State), TestCaseError> {
    let s = put_whole(c);
    let after = run("func_80018480", misc::func_80018480, &s)?;
    if c.none {
        prop_assert_eq!(word(&after, LEFT), c.left as u32);
        return Ok((s, after));
    }
    let shown = |off: u32| c.has(off).then(|| word(&after, part(off) + 4) & 3 == 3);
    let simple = c.test[0] && c.test[1];
    if c.has(0) {
        prop_assert_eq!(word(&after, part(0) + 0x1C), u32::from(simple));
        prop_assert_eq!(shown(0), Some(true));
    }
    if simple {
        prop_assert_eq!(shown(0x128), c.has(0x128).then_some(true));
        prop_assert_eq!(word(&after, LEFT), c.left as u32);
        return Ok((s, after));
    }
    prop_assert_eq!(word(&after, LEFT) as i32, c.left - i32::from(c.left > 0));
    for off in [4, 8, 0x14, 0x28, 0x2C, 0x30, 0x34] {
        prop_assert_eq!(shown(off), c.has(off).then_some(true), "{:#X}", off);
    }
    for (off, of) in [(0xC, 4), (0xF8, 4), (0x10, 8), (0xFC, 8), (0x100, 0x14)] {
        if c.has(of) {
            prop_assert_eq!(shown(off), c.has(off).then_some(true), "{:#X}", off);
        }
        // The shadows lie on the ground.
        if c.has(of) && c.has(off) && off >= 0xF8 {
            prop_assert_eq!(rf(&after, part(off) + 0x48), c.low);
        }
    }
    for off in [0x18, 0x1C, 0x20, 0x24] {
        prop_assert_eq!(shown(off), c.has(off).then_some(false), "{:#X}", off);
    }
    prop_assert_eq!(shown(0xEC), c.has(0xEC).then_some(c.test[0] && c.test[2]));
    Ok((s, after))
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1536))]

    /// A pod with any of its parts, at any time.
    #[test]
    fn func_80018480(c in whole()) {
        whole_check(&c)?;
    }
}

/// The parts stand at the kind's places, the second side's mirrored; a cable
/// goes from the cockpit's place for it to the engine's: its second row is a
/// hundredth of the way.
#[test]
fn func_80018480_places() {
    for kind in 0..23 {
        let c = Whole { seed: 9, there: u32::MAX, none: false, kind, weighed: false, looks: 0, sized: false, by: None, size: [1.0; 3], low: -7.0, sway: false, burn: [1.0; 2], left: 0, time: 0.0, test: [false; 3] };
        let mut s = put_whole(&c);
        for j in 0..16 {
            wf(&mut s, FROM + 4 * j, if j % 5 == 0 { 1.0 } else { 0.0 });
        }
        put3(&mut s, FROM + 0x30, [100.0, 200.0, 300.0]);
        let after = run("func_80018480", misc::func_80018480, &s).unwrap();
        let place = |off: u32| row(&after, part(off) + 0x40);
        let given = |off: u32, side: f32| {
            let [x, y, z] = row(&s, PLACES + 0x6C * kind + off);
            [100.0 + side * x, 200.0 + y, 300.0 + z]
        };
        let near = |a: [f32; 3], b: [f32; 3]| a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1.0e-3);
        let sides = [1.0, -1.0, 1.0, -1.0];
        let whole = row(&s, PLACES + 0x6C * kind)[1] == 0.0;
        let engines = if whole { [given(0, 1.0); 2] } else { [given(0xC, 1.0), given(0xC, -1.0)] };
        assert!(near(place(0x14), given(0, 1.0)) && near(place(4), engines[0]) && near(place(8), engines[1]), "{kind}");
        for (off, of) in [(0xF8, 0xC), (0xFC, 0x10), (0x100, 0x14)] {
            let [x, y, _] = place(of);
            assert!(near(place(off), [x, y, -7.0]), "{kind} {off:#X}");
        }
        for k in 0..4u32 {
            let side = sides[k as usize];
            let end = |from: [f32; 3], off: u32| {
                let [x, y, z] = row(&s, PLACES + 0x6C * kind + off);
                [from[0] + side * x, from[1] + y, from[2] + z]
            };
            let c = end(place(0x14), 0x24);
            let e = end([place(4), place(8), place(0xC), place(0x10)][k as usize], 0x30);
            let n = 0x28 + 4 * k;
            assert!(near(place(n), c), "{kind} {k}: {:?} {c:?}", place(n));
            let way = row(&after, part(n) + 0x28);
            assert!(near(way.map(|x| 100.0 * x), [0, 1, 2].map(|j| c[j] - e[j])), "{kind} {k}: {way:?} {c:?} {e:?}");
        }
    }
}

// ---- func_80027A0C: a pod flies past the menu's camera ----

/// The time left, whether the camera turned, the pod's place and angles.
const FLIGHT: u32 = 0x800D_7148;
const STARTS: u32 = 0x800A_4BBC;
const TURNING: u32 = 0x800A_4BC0;
const OVER: u32 = 0x800A_4BDC;
const KEYS: u32 = 0x800A_4BA4;
const MENU_STATE: u32 = 0x800A_2198;
const FRAME: u32 = 0x8012_0BF8;
const FIGURE: u32 = 0x8011_A5D8;
const EYE: u32 = 0x8011_8D90;

#[derive(Clone, Debug)]
struct Flight {
    pod: Whole,
    there: bool,
    starts: bool,
    time: f32,
    turned: u32,
    dt: f32,
    over: u32,
    keys: u32,
    figure: [bool; 3],
}

fn flight() -> BoxedStrategy<Flight> {
    (
        (whole(), prop::bool::weighted(0.8), prop::bool::weighted(0.3)),
        (prop_oneof![3 => -0.1f32..12.0, 1 => 0.0f32..0.1, 1 => Just(10.0f32), 1 => Just(0.0f32)], prop_oneof![1 => Just(0u32), 1 => any::<u32>()], prop_oneof![4 => 0.0f32..0.1, 1 => Just(0.0f32)]),
        (prop_oneof![1 => Just(u32::MAX), 4 => Just(1u32), 1 => any::<u32>()], prop_oneof![2 => any::<u32>().prop_map(|v| v & !3), 1 => any::<u32>()], prop::array::uniform3(prop::bool::weighted(0.8))),
    )
        .prop_map(|((pod, there, starts), (time, turned, dt), (over, keys, figure))| Flight { pod, there, starts, time, turned, dt, over, keys, figure })
        .boxed()
}

fn put_flight(c: &Flight) -> State {
    let mut s = put_whole(&c.pod);
    let mut x = Stream(c.pod.seed ^ 0x7A0C);
    x.put(&mut s, FLIGHT + 8, 3, 400.0);
    x.put(&mut s, FLIGHT + 0x14, 3, 180.0);
    x.put(&mut s, 0x8011_8D60, 0x60, 90.0);
    let nodes = 0x8039_0000;
    x.put(&mut s, nodes + 0x100, 0x80, 50.0);
    for (k, n) in [nodes + 0x100, nodes + 0x200].into_iter().enumerate() {
        wr(&mut s, n, 0xD064);
        wr(&mut s, nodes + 4 * k as u32, if c.figure[k + 1] { n } else { 0 });
    }
    wr(&mut s, FIGURE, if c.figure[0] { nodes } else { 0 });
    wr(&mut s, BOXED, if c.there { LIST } else { 0 });
    for (a, v) in [(STARTS, u32::from(c.starts) << 8), (FLIGHT, c.time.to_bits()), (FLIGHT + 4, c.turned), (FRAME, c.dt.to_bits()), (OVER, c.over), (KEYS, c.keys), (MENU_STATE, 77)] {
        wr(&mut s, a, v);
    }
    s
}

fn flight_check(c: &Flight) -> Result<(State, State), TestCaseError> {
    let s = put_flight(c);
    let after = run("func_80027A0C", misc::func_80027A0C, &s)?;
    let (time, turned) = if c.starts { (12.0, 0) } else { (c.time, c.turned) };
    let turns = time <= 10.0 && turned == 0;
    prop_assert_eq!(word(&after, FLIGHT + 4), if turns { 1 } else { turned });
    if turns {
        prop_assert_eq!(word(&after, TURNING) >> 16, 1);
        let [x, y, z] = row(&s, EYE);
        prop_assert_eq!(row(&after, 0x8011_8E10), [x + 500.0, y, z]);
        prop_assert_eq!(row(&after, 0x8011_8DD0), [x, y, z]);
    }
    let from = if c.starts { [0.0, 1200.0, 50.0] } else { row(&s, FLIGHT + 8) };
    prop_assert_eq!(row(&after, FLIGHT + 8), [from[0], from[1] - 100.0 * c.dt, from[2]]);
    let left = if time < 0.0 { time } else { time - c.dt };
    let over = time >= 0.0 && left <= 0.0;
    let keys = c.keys & 3 != 0;
    let want = if c.over == u32::MAX {
        (time, u32::MAX, 77)
    } else if over || keys {
        (if over { left } else { 0.0 }, u32::MAX, 5)
    } else {
        (left, c.over, 77)
    };
    prop_assert_eq!((rf(&after, FLIGHT), word(&after, OVER), word(&after, MENU_STATE)), want);
    prop_assert_eq!(word(&after, STARTS), 0);
    Ok((s, after))
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1024))]

    /// Any time of the flight, a pod with any parts or none.
    #[test]
    fn func_80027A0C(c in flight()) {
        flight_check(&c)?;
    }
}

/// At the start the camera is 500 before the menu's figure along y, low.
#[test]
fn func_80027A0C_start() {
    let pod = Whole { seed: 9, there: u32::MAX, none: false, kind: 2, weighed: false, looks: 0, sized: false, by: None, size: [1.0; 3], low: -7.0, sway: false, burn: [1.0; 2], left: 0, time: 0.0, test: [false; 3] };
    let c = Flight { pod, there: true, starts: true, time: 3.0, turned: 1, dt: 0.0, over: 1, keys: 0, figure: [true, false, true] };
    let (_, after) = flight_check(&c).unwrap();
    assert_eq!(row(&after, 0x8011_8E50), [0.0, 0.0, -97.0]);
    assert_eq!(row(&after, EYE), [0.0, 500.0, -97.0]);
    assert_eq!(row(&after, FLIGHT + 0x14), [0.0; 3]);
}

// ---- func_80026B3C: the two pilots before a race ----

const FACES: u32 = 0x800D_70D0;
const TWO: u32 = 0x800D_6C20;
const FACE_MENU: u32 = 0x8039_2000;
const ELMO: u32 = 0x8039_4000;
const NAMES: u32 = 0x800A_2588;

#[derive(Clone, Debug)]
struct Faces {
    pod: Whole,
    there: [bool; 2],
    figures: [bool; 2],
    starts: bool,
    time: f32,
    told: [bool; 2],
    dt: f32,
    keys: u32,
    pilot: u8,
    track: u8,
    own: u8,
}

fn faces() -> BoxedStrategy<Faces> {
    let time = prop_oneof![6 => 0.0f32..5.0, 1 => -1.0f32..0.1, 1 => prop::sample::select(vec![4.5f32, 2.75, 2.5, 0.25, 0.0])];
    (
        (whole(), prop::array::uniform2(prop::bool::weighted(0.6)), any::<[bool; 2]>(), prop::bool::weighted(0.3)),
        (time, any::<[bool; 2]>(), prop_oneof![4 => 0.0f32..0.1, 1 => Just(0.0f32)], prop_oneof![5 => Just(0u32), 1 => any::<u32>()]),
        (prop_oneof![3 => 0u8..23, 1 => Just(7u8), 1 => Just(17u8)], 0u8..25, 0u8..23),
    )
        .prop_map(|((pod, there, figures, starts), (time, told, dt, keys), (pilot, track, own))| Faces { pod, there, figures, starts, time, told, dt, keys, pilot, track, own })
        .boxed()
}

fn put_faces(c: &Faces) -> State {
    let mut s = put_whole(&c.pod);
    if !c.there[0] && c.pod.left == 5 {
        // (At 4 a pod's boxes are made from the first one's model.)
        wr(&mut s, LEFT, 3);
    }
    let mut x = Stream(c.pod.seed ^ 0x6B3C);
    x.put(&mut s, 0x8011_8D60, 0x60, 90.0);
    x.put(&mut s, FACES + 0x10, 0x10, 90.0);
    x.put(&mut s, TWO, 20, 90.0);
    let nodes = 0x8039_0000;
    x.put(&mut s, nodes + 0x100, 0x80, 50.0);
    wr(&mut s, nodes + 0x100, 0xD064);
    (wr(&mut s, nodes, nodes + 0x100), wr(&mut s, nodes + 4, 0));
    for k in 0..2 {
        wr(&mut s, 0x8011_A578 + 4 * k, if c.figures[k as usize] { nodes } else { 0 });
        wr(&mut s, BOXED + 4 * k, if c.there[k as usize] { LIST } else { 0 });
        wr(&mut s, FACES + 4 + 4 * k, u32::from(c.told[k as usize]));
    }
    let (elmo, pools) = (u32::from_be_bytes(*b"Elmo"), ELMO - 0x100);
    for (a, v) in [
        (STARTS, u32::from(c.starts) << 8),
        (FACES, c.time.to_bits()),
        (FRAME, c.dt.to_bits()),
        (OVER, 1),
        (KEYS, c.keys),
        (0x800A_4970, 0),
        (FACE_MENU + 0x5C, u32::from(c.track) << 16),
        (FACE_MENU + 0x70, u32::from(c.pilot) << 8),
        (0x8011_3E64, u32::from(c.own)),
        (0x800A_2170, pools),
        (pools, pools + 0x40),
        (pools + 4, 0),
        (pools + 0x40, elmo),
        (pools + 0x48, 30),
        (pools + 0x4C, 0xC8),
        (pools + 0x50, ELMO),
        (pools + 0x64, 0),
    ] {
        wr(&mut s, a, v);
    }
    wr(&mut s, ELMO - 0x40, 0);
    for k in 0..30 {
        let e = ELMO + 0xC8 * k;
        // (Its model isn't there, nor an animation.)
        for (off, v) in [(0, elmo), (4, k << 16), (8, 6), (0x14, 0x33), (0x30, 0), (0x34, ELMO - 0x40)] {
            wr(&mut s, e + off, v);
        }
    }
    s.ctx.gpr[A0] = sext(FACE_MENU);
    s
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1024))]

    #[test]
    fn func_80026B3C(c in faces()) {
        let s = put_faces(&c);
        let after = run("func_80026B3C", misc::func_80026B3C, &s)?;
        let (time, told) = if c.starts { (5.0, [false; 2]) } else { (c.time, c.told) };
        let left = if time < 0.0 { time } else { time - c.dt * 0.5 };
        let over = time >= 0.0 && left <= 0.0;
        let keys = c.keys & 3 != 0;
        let left = if keys { 0.0 } else { left };
        prop_assert_eq!((rf(&after, FACES), word(&after, OVER), word(&after, STARTS)), (left, if over || keys { u32::MAX } else { 1 }, 0));
        let faces = [2.75 < left && left < 4.5, 0.25 < left && left < 2.5];
        prop_assert_eq!([4, 8].map(|k| word(&after, FACES + k)), [0, 1].map(|k| u32::from(told[k] || faces[k])));
        // Who is shown: the track's pilot, then the player's.
        let named = |pilot: u32| -> Vec<u8> {
            let at = word(&s, NAMES + 4 * pilot);
            (at..).map(|a| (word(&s, a & !3) >> (24 - 8 * (a & 3))) as u8).take_while(|&b| b != 0).collect()
        };
        let other = word(&s, 0x800A_21C0 + 12 * u32::from(c.track)) >> 8 & 0xFF;
        let shown = if faces[0] { Some((named(other), 0x78AA_AAFFu32)) } else if faces[1] { Some((named(c.own.into()), 0xAAAA_00FF)) } else { None };
        prop_assert_eq!(word(&after, 0x800A_4970), u32::from(shown.is_some()));
        if let Some((name, colour)) = shown {
            let said: Vec<u8> = (0x8011_4550u32..).map(|a| (word(&after, a & !3) >> (24 - 8 * (a & 3))) as u8).take_while(|&b| b != 0).collect();
            prop_assert_eq!((said, word(&after, 0x8011_6550), word(&after, 0x8011_6650)), (name, 0xA0 << 16 | 0xC8, colour));
        }
        let begins = [0, 1].map(|k| faces[k] && !told[k]);
        let mood = |k: u32| word(&after, ELMO + 0xC8 * k + 0x14);
        prop_assert_eq!([mood(29), mood(28), mood(27)], [if begins[0] { 24 } else { 0x33 }, if begins[1] { 24 } else { 0x33 }, 0x33]);
        // The cameras.
        let kept = if c.starts { [[-315.0, 365.0, -82.0], [315.0, -566.0, -70.0]] } else { [row(&s, FACES + 0x20), row(&s, FACES + 0x30)] };
        prop_assert_eq!([0x20, 0x30].map(|off| row(&after, FACES + off)), kept);
        let cameras = [EYE, 0x8011_8E50];
        let want = if begins[1] { [kept[1], kept[0]] } else if c.starts { [[296.0, -206.0, -68.0], [0.0, -680.0, -68.0]] } else { cameras.map(|a| row(&s, a)) };
        prop_assert_eq!(cameras.map(|a| row(&after, a)), want);
        // The pods.
        let first = match c.pilot { 7 => Some(200.0), 17 => Some(400.0), _ => None }.filter(|_| c.there != [false; 2]);
        for k in 0..2 {
            let a = TWO + 0x28 * k;
            let there = c.there[k as usize];
            let mut place = if there { [0.0, -2500.0 * k as f32, 50.0] } else { row(&s, a) };
            if let (0, Some(y)) = (k, first) {
                place[1] = y;
            }
            prop_assert_eq!(row(&after, a), place);
        }
    }
}
