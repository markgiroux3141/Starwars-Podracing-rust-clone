//! The menu's figures lining up and the picked one going to its place
//! (func_80028498), game::misc. Recompiled C vs Rust with the callees as C:
//! registers and whole RDRAM (`compare`) on random states, a few facts
//! asserted beside, and cases worked out by hand.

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

const OBJ: u32 = 0x8030_0000;
/// The figures: place `+4`, from `+0x10`, to `+0x1C`, turn `+0x28`, height
/// `+0x2C`.
const FIGURES: u32 = 0x8011_98A8;
const COUNT: u32 = 0x8011_A26C;
const PICKED: u32 = 0x8011_A270;
/// The choices' figures, three bytes a choice.
const CHOICES: u32 = 0x8011_A204;
/// The camera's matrix, its place and its target.
const CAMERA: u32 = 0x8011_8D60;
const TARGET: u32 = 0x8011_8E50;
const DT: u32 = 0x8012_0BF8;
const SWAY: u32 = 0x800A_4BCC;
const DOWN: u32 = 0x800A_4BC8;
const ASKED: u32 = 0x800A_21A8;
const NEAR: u32 = 0x800A_21A4;
const MOVING: u32 = 0x800A_21A0;
const TIME: u32 = 0x800A_25F8;
const TAKES: u32 = 0x800A_9DC0;
const QUICK: u32 = 0x800A_4BD0;
const BACK: u32 = 0x800A_4BEC;
/// The picked figure's place in state 0, and the choices' in state 1.
const FRONT: u32 = 0x800A_5148;
const CHOSEN: u32 = 0x800A_4C0C;

#[derive(Clone, Debug)]
struct Lineup {
    seed: u64,
    state: u32,
    choice: u32,
    count: i32,
    picked: u32,
    /// `[CHOICES + 3 choice]`.
    figure: i8,
    /// Which figures have a z of 106.
    front: u32,
    asked: bool,
    near: bool,
    moving: bool,
    quick: bool,
    back: bool,
    sway: f32,
    down: f32,
    time: f32,
    dt: f32,
}

fn lineup() -> BoxedStrategy<Lineup> {
    let small = || prop_oneof![3 => -1.5f32..1.5, 1 => -0.05f32..0.05, 1 => Just(0.0f32)];
    (
        (any::<u64>(), prop_oneof![3 => Just(0u32), 3 => Just(1u32), 1 => 2u32..5], prop_oneof![5 => 4u32..12, 1 => 0u32..5], prop_oneof![6 => 1i32..8, 1 => -1i32..1], 0u32..8, prop_oneof![6 => 0i8..8, 1 => any::<i8>().prop_map(|x| x | -0x80)]),
        (any::<u32>(), any::<bool>(), any::<bool>(), prop::bool::weighted(0.8), any::<bool>(), any::<bool>()),
        (small(), small(), prop_oneof![4 => 0.0f32..0.6, 1 => Just(0.0f32), 1 => Just(0.5f32)], prop_oneof![4 => 0.0f32..0.1, 1 => 0.0f32..0.6, 1 => Just(0.0f32)]),
    )
        .prop_map(|((seed, state, choice, count, picked, figure), (front, asked, near, moving, quick, back), (sway, down, time, dt))| Lineup {
            seed,
            state,
            choice,
            count,
            picked,
            figure,
            front,
            asked,
            near,
            moving,
            quick,
            back,
            sway,
            down,
            time,
            dt,
        })
        .boxed()
}

fn figure(i: u32) -> u32 {
    FIGURES + 0x38 * i
}

fn put_lineup(c: &Lineup) -> State {
    let mut s = state(c.seed);
    let mut x = Stream(c.seed ^ 0x8498);
    s.randomise_memory(c.seed ^ 0x8499, SP_AT - 0x400, 0x500);
    for i in 0..9 {
        x.put(&mut s, figure(i), 14, 150.0);
        if c.front >> i & 1 != 0 {
            wf(&mut s, figure(i) + 0xC, 106.0);
        }
    }
    x.put(&mut s, CAMERA, 16, 1.0);
    x.put(&mut s, CAMERA + 0x30, 3, 200.0);
    x.put(&mut s, TARGET, 3, 200.0);
    s.rdram.mem().write_u8(CHOICES + 3 * c.choice, c.figure as u8);
    for (a, v) in [(OBJ + 0x34, c.choice), (OBJ + 0x38, c.state), (COUNT, c.count as u32), (PICKED, c.picked), (ASKED, u32::from(c.asked)), (NEAR, u32::from(c.near)), (MOVING, u32::from(c.moving)), (QUICK, u32::from(c.quick)), (BACK, u32::from(c.back))] {
        wr(&mut s, a, v);
    }
    for (a, v) in [(SWAY, c.sway), (DOWN, c.down), (TIME, c.time), (DT, c.dt)] {
        wf(&mut s, a, v);
    }
    s.ctx.gpr[A0] = sext(OBJ);
    s
}

fn toward(x: f32, dt: f32) -> f32 {
    if x < 0.0 {
        let up = x + dt;
        if up > 0.0 { 0.0 } else { up }
    } else {
        (x - dt).max(0.0)
    }
}

fn lineup_check(c: &Lineup) -> Result<(State, State), TestCaseError> {
    let s = put_lineup(c);
    let after = run("func_80028498", misc::func_80028498, &s)?;
    prop_assert_eq!(rf(&after, SWAY), toward(c.sway, c.dt));
    prop_assert_eq!(rf(&after, DOWN), if c.down > 0.0 { toward(c.down, c.dt) } else { c.down });
    let one = c.state == 1 && c.asked;
    let picked = if one { c.figure as i32 as u32 } else { c.picked };
    prop_assert_eq!(word(&after, PICKED), picked);
    prop_assert_eq!(word(&after, ASKED), 0);
    if one && (c.figure < 0 || c.choice < 4) {
        prop_assert_eq!(word(&after, MOVING), u32::from(c.moving));
        prop_assert_eq!(rf(&after, TIME), c.time);
        return Ok((s, after));
    }
    let (moving, from) = if c.asked { (true, 0.0) } else { (c.moving, c.time) };
    let takes = if c.quick { 0.5 } else { rf(&s, TAKES) };
    if !moving || from >= takes {
        prop_assert_eq!(word(&after, MOVING), u32::from(moving));
        prop_assert_eq!(rf(&after, TIME), from);
        return Ok((s, after));
    }
    let done = from + c.dt >= takes;
    prop_assert_eq!(rf(&after, TIME), if done { takes } else { from + c.dt });
    prop_assert_eq!(word(&after, MOVING), u32::from(!done));
    prop_assert_eq!(word(&after, BACK), u32::from(c.back && !done));
    let share = rf(&after, TIME) / takes;
    for i in 0..c.count.max(0) as u32 {
        let [place, from, to] = [4, 0x10, 0x1C].map(|off| row(&after, figure(i) + off));
        let want = if done && c.back && i == picked {
            row(&s, if c.state != 0 { TARGET } else { FRONT })
        } else if c.state != 1 || i == picked {
            [0, 1, 2].map(|k| (to[k] - from[k]) * share + from[k])
        } else {
            row(&s, figure(i) + 4)
        };
        prop_assert_eq!(place, want, "{}", i);
    }
    Ok((s, after))
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(4096))]

    /// Any figures, asked to move or on their way.
    #[test]
    fn func_80028498(c in lineup()) {
        lineup_check(&c)?;
    }
}

const STILL: Lineup = Lineup { seed: 4, state: 0, choice: 5, count: 5, picked: 2, figure: 3, front: 0, asked: true, near: false, moving: false, quick: true, back: false, sway: 0.0, down: 0.0, time: 0.0, dt: 0.0 };

fn near(a: [f32; 3], b: [f32; 3]) -> bool {
    a.iter().zip(b).all(|(x, y)| (x - y).abs() < 2.0e-3)
}

/// A fan about the picked figure, which goes to the front; or, in state 1, to
/// its choice's place; all from where they are.
#[test]
fn func_80028498_fan() {
    let (s, after) = lineup_check(&STILL).unwrap();
    for i in 0..5 {
        let to = row(&after, figure(i) + 0x1C);
        if i == 2 {
            assert_eq!(to, row(&s, FRONT));
            assert_eq!(rf(&after, figure(i) + 0x2C), 0.0);
        } else {
            let a = (90.0 - 10.0 * (i as f32 - 2.0)).to_radians();
            assert!(near(to, [12.0 + 256.0 * a.cos(), 256.0 * a.sin() - 116.0, 106.0]), "{i} {to:?}");
        }
        assert_eq!(row(&after, figure(i) + 0x10), row(&s, figure(i) + 4));
    }
    let (s, after) = lineup_check(&Lineup { state: 1, ..STILL }).unwrap();
    assert_eq!(row(&after, figure(3) + 0x1C), row(&s, CHOSEN + 0x20 * 5));
    // With the menu going back, a fifth of the way from the camera.
    let (s, after) = lineup_check(&Lineup { state: 1, back: true, ..STILL }).unwrap();
    let (at, camera) = (row(&s, CHOSEN + 0x20 * 5), row(&s, CAMERA + 0x30));
    assert!(near(row(&after, figure(3) + 0x1C), [0, 1, 2].map(|k| 0.2 * at[k] + 0.8 * camera[k])));
}

/// The move is over with the frame that ends on its time exactly.
#[test]
fn func_80028498_just_over() {
    for (dt, moving) in [(0.25, 0), (0.125, 1)] {
        let (_, after) = lineup_check(&Lineup { asked: false, moving: true, time: 0.25, dt, ..STILL }).unwrap();
        assert_eq!(word(&after, MOVING), moving);
    }
}

/// The turn is away from (12, -116); the bob of a figure at the front.
#[test]
fn func_80028498_idle() {
    let mut s = put_lineup(&Lineup { asked: false, front: 1, sway: -0.5, down: 0.25, ..STILL });
    for (i, at) in [[12.0, 84.0, 106.0], [212.0, -116.0, 0.0]].into_iter().enumerate() {
        put3(&mut s, figure(i as u32) + 4, at);
    }
    let after = run("func_80028498", misc::func_80028498, &s).unwrap();
    // atan2(0, -200) and atan2(200, 0), less 90.
    assert!((rf(&after, figure(0) + 0x28) - 90.0).abs() < 1.0e-3, "{}", rf(&after, figure(0) + 0x28));
    assert!(rf(&after, figure(1) + 0x28).abs() < 1.0e-3, "{}", rf(&after, figure(1) + 0x28));
    let up = -0.5 * 45.0 * (1.25f64 * 360.0).to_radians().cos();
    assert!((f64::from(rf(&after, figure(0) + 0x2C)) - up).abs() < 1.0e-2, "{} {up}", rf(&after, figure(0) + 0x2C));
    assert_eq!(word(&after, figure(1) + 0x2C), word(&s, figure(1) + 0x2C));
}
