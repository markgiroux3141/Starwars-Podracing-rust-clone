//! Depth 9, game::misc: where everybody is on a race's screen (func_800547EC), a driver's lap times and place
//! (func_80059E54). Recompiled C vs Rust with the callees as C,
//! and which pictures, texts and dots of the map there are, stated beside. What the ROM holds is read from baserom.z64 (at
//! test time).

// Tests are named after the functions (func_8003EA84), capitals included.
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

fn byte(s: &State, a: u32) -> u8 {
    (word(s, a & !3) >> (24 - 8 * (a & 3))) as u8
}

fn sext(v: u32) -> u64 {
    v as i32 as i64 as u64
}

fn wr(s: &mut State, a: u32, v: u32) {
    s.rdram.mem().write_u32(a, v);
}

fn wb(s: &mut State, a: u32, v: u8) {
    s.rdram.mem().write_u8(a, v);
}

const SP_AT: u32 = 0x803F_0000;
const TEXT: u32 = 0x8030_0000;

fn state(seed: u64) -> State {
    let mut s = State::new();
    s.randomise_registers(seed);
    s.ctx.gpr[SP] = sext(SP_AT);
    let rom = baserom();
    for va in (0x8009_8000u32..0x800A_E8B0).step_by(4) {
        let o = (va - 0x8000_0400 + 0x1000) as usize;
        wr(&mut s, va, u32::from_be_bytes(rom[o..o + 4].try_into().unwrap()));
    }
    s.randomise_memory(seed ^ 0xEA84, SP_AT - 0x900, 0x940);
    s
}

/// The text at `at`, up to its end.
fn text_at(s: &State, at: u32) -> Vec<u8> {
    (at..).map(|a| byte(s, a)).take_while(|&b| b != 0).collect()
}


fn half(s: &State, a: u32) -> i16 {
    (word(s, a & !3) >> (16 - 8 * (a & 2))) as i16
}

/// The list of the texts: how many, texts, places, colours.
const COUNT: u32 = 0x800A_4970;
const TEXTS: u32 = 0x8011_4550;
const PLACES: u32 = 0x8011_6550;
const COLOURS: u32 = 0x8011_6650;

/// A state with `count` texts already, and the arguments `words` in registers and on the stack.
fn put(seed: u64, count: u32, words: &[u32]) -> State {
    let mut s = state(seed);
    wr(&mut s, COUNT, count);
    // (The random numbers have been begun.)
    wb(&mut s, 0x800A_6770, 1);
    s.randomise_memory(seed ^ 0x2BE0, 0x8012_0C30, 0x10);
    for (k, &w) in words.iter().enumerate() {
        if k < 4 {
            s.ctx.gpr[A0 + k] = sext(w);
        } else {
            wr(&mut s, SP_AT + 4 * k as u32, w);
        }
    }
    s
}

/// What was added to the list: text, place, colour.
type Shown = (Vec<u8>, [i16; 2], u32);

fn shown(s: &State, after: &State) -> Vec<Shown> {
    (word(s, COUNT)..word(after, COUNT)).map(|n| (text_at(after, TEXTS + 0x80 * n), [0, 2].map(|k| half(after, PLACES + 4 * n + k)), word(after, COLOURS + 4 * n))).collect()
}

fn float(s: &State, a: u32) -> f32 {
    f32::from_bits(word(s, a))
}

fn wh(s: &mut State, a: u32, v: u16) {
    s.rdram.mem().write_u16(a, v);
}

/// The pictures: 0x20 bytes each.
const RECORDS: u32 = 0x800D_2190;

fn put_pictures(s: &mut State, seed: u64) {
    s.randomise_memory(seed ^ 0xA920, RECORDS, 0x20 * 0x180);
    for id in 0..0x180 {
        wr(s, RECORDS + 0x20 * id + 0x1C, 0);
    }
}

/// Whether a picture is on, its place, its colour.
type Picture = (bool, [i16; 2], u32);

fn picture(s: &State, id: u32) -> Picture {
    let r = RECORDS + 0x20 * id;
    (word(s, r + 0x14) & 0x20 != 0, [half(s, r), half(s, r + 2)], word(s, r + 0x18))
}

/// The text a format of the ROM begins with.
fn start(s: &State, at: u32) -> Vec<u8> {
    text_at(s, at).into_iter().take_while(|&b| b != b'%').collect()
}

/// The next number of the game's, below 1 (func_80082BE0's C).
fn next(s: &mut State) -> f32 {
    s.ctx.gpr[SP] = sext(SP_AT - 0x400);
    s.run(game::imports::func_80082BE0);
    s.ctx.gpr[V0] as i32 as f32 / 2_147_483_648.0
}

// ---- func_800547EC: where everybody is ----

const JUDGE: u32 = 0x8030_1000;
const LIST: u32 = 0x8030_2000;
const NUMBERS: u32 = 0x8030_3000;
const PODS: u32 = 0x8030_4000;
const SPLINE: u32 = 0x8031_0000;
const POINTS: u32 = 0x8031_1000;
const CAMERA: u32 = 0x8012_0DF0;
const PARTS: u32 = 0x8012_0408;
const FADE: u32 = 0x800A_59B0;
const DOTS: u32 = 0x800A_4984;
/// How many points the track has.
const N: u32 = 24;
const ROUND: f32 = 900.0;

#[derive(Clone, Debug)]
struct Driver {
    flags: u32,
    /// Whether it is a player of this machine's ("Locl").
    local: bool,
    pilot: i32,
    place: i16,
    point: u32,
    t: f32,
    laps: i32,
    checks: [f32; 2],
    /// From the camera.
    at: [f32; 2],
}

fn driver() -> impl Strategy<Value = Driver> {
    let near = prop_oneof![2 => -300.0f32..300.0, 2 => -1600.0f32..1600.0];
    (
        (prop_oneof![8 => Just(1u32), 1 => 0u32..4], any::<u32>(), prop::bool::weighted(0.3), prop_oneof![6 => 0i32..23, 1 => Just(-1i32)]),
        (prop_oneof![6 => 1i16..21, 1 => -2i16..1], 0u32..N, prop_oneof![8 => 0.0f32..1.0, 1 => -0.5f32..1.5]),
        (prop_oneof![3 => 0i32..3, 1 => -2i32..1], prop::array::uniform2(0.0f32..1.0), [near.clone(), near]),
    )
        .prop_map(|((flags, noise, local, pilot), (place, point, t), (laps, checks, at))| Driver { flags: noise << 2 | flags, local, pilot, place, point, t, laps, checks, at })
}

#[derive(Clone, Debug)]
struct Race {
    seed: u64,
    /// How many texts and dots there are already.
    lists: [u32; 2],
    players: u32,
    kind: u32,
    drivers: Vec<Driver>,
    /// Which drivers the players are (or nobody).
    who: [usize; 2],
    second: bool,
    length: f32,
    /// Where the camera stands on the track, and how it looks.
    stands: f32,
    looks: f32,
    mirror: bool,
    fine: [u32; 2],
    fade: f32,
    dt: f64,
    /// Where the start's line is from the camera, and its direction.
    start: [f32; 3],
}

fn race() -> BoxedStrategy<Race> {
    let angle = || 0.0f32..std::f32::consts::TAU;
    let near = || prop_oneof![2 => -300.0f32..300.0, 1 => -1600.0f32..1600.0];
    (
        (any::<u64>(), [prop_oneof![6 => 0u32..20, 1 => 50u32..66], prop_oneof![6 => 0u32..4, 1 => 150u32..192]], prop_oneof![4 => Just(1u32), 3 => Just(2u32), 1 => 0u32..5]),
        (prop_oneof![6 => 0u32..8, 1 => any::<u32>()], prop_oneof![1 => prop::collection::vec(driver(), 0..3), 4 => prop::collection::vec(driver(), 2..21)], prop::array::uniform2(0usize..24), any::<bool>()),
        (prop_oneof![6 => 50.0f32..400.0, 1 => Just(0.0f32), 1 => -10.0f32..2000.0], angle(), angle(), any::<bool>()),
        ([prop_oneof![3 => Just(1u32), 1 => 0u32..5], prop_oneof![2 => Just(3u32), 1 => 0u32..5]], prop_oneof![3 => 0.0f32..1.0, 1 => Just(0.0f32), 1 => Just(1.0f32)], prop_oneof![5 => 0.0f64..0.1, 1 => Just(0.0f64)], (near(), near(), angle())),
    )
        .prop_map(|((seed, lists, players), (kind, drivers, who, second), (length, stands, looks, mirror), (fine, fade, dt, start))| Race { seed, lists, players, kind, drivers, who, second, length, stands, looks, mirror, fine, fade, dt, start: [start.0, start.1, start.2] })
        .boxed()
}

fn wf(s: &mut State, a: u32, v: f32) {
    wr(s, a, v.to_bits());
}

/// The track: a circle of N points.
fn put_track(s: &mut State, seed: u64) {
    s.randomise_memory(seed ^ 0xB02C, SPLINE, 0x20);
    s.randomise_memory(seed ^ 0xB02D, POINTS, 0x54 * N);
    (wh(s, SPLINE, 1), wr(s, SPLINE + 4, N), wr(s, SPLINE + 0xC, POINTS));
    let turn = std::f32::consts::TAU / N as f32;
    for i in 0..N {
        let a = POINTS + 0x54 * i;
        (wh(s, a, 1), wh(s, a + 2, 1), wh(s, a + 4, ((i + 1) % N) as u16), wh(s, a + 8, ((i + N - 1) % N) as u16));
        let (sin, cos) = (turn * i as f32).sin_cos();
        let (x, y, third) = (ROUND * cos, ROUND * sin, ROUND * turn / 3.0);
        for (k, v) in (0..).zip([x, y, 0.0, 0.0, 0.0, 1.0, x + third * sin, y - third * cos, 0.0, x - third * sin, y + third * cos, 0.0]) {
            wf(s, a + 0x10 + 4 * k, v);
        }
    }
}

fn put_places(c: &Race) -> State {
    let mut s = put(c.seed, c.lists[0], &[JUDGE]);
    put_pictures(&mut s, c.seed);
    for (k, (at, size)) in (0..).zip([(JUDGE, 0x200), (LIST, 0x88 * 24), (NUMBERS, 0x60), (PODS, 0x300 * 24), (CAMERA, 0x170), (CAMERA + 0x1F0, 0x40)]) {
        s.randomise_memory(c.seed ^ 0x47EC ^ k << 32, at, size);
    }
    put_track(&mut s, c.seed);
    // The parts of the lap: each point's begins where the one before ends.
    for i in 0..N {
        (wf(&mut s, PARTS + 8 * i, i as f32 / N as f32), wf(&mut s, PARTS + 8 * i + 4, 1.0 / N as f32));
    }
    let stands = [ROUND * c.stands.cos(), ROUND * c.stands.sin(), 7.0];
    for (k, &v) in (0..).zip(&stands) {
        wf(&mut s, CAMERA + 0x210 + 4 * k, v);
    }
    (wf(&mut s, CAMERA + 0x1F0, c.looks.cos() * 0.8), wf(&mut s, CAMERA + 0x1F4, c.looks.sin() * 0.8));
    for (a, v) in [(0xA4, c.start[2].cos()), (0xA8, c.start[2].sin()), (0xD4, stands[0] + c.start[0]), (0xD8, stands[1] + c.start[1])] {
        wf(&mut s, JUDGE + a, v);
    }
    for (a, v) in [(0x124, c.kind), (0x1BC, c.drivers.len() as u32), (0x1AC, c.fine[0]), (0x1C0, c.fine[1]), (0x2C, SPLINE)] {
        wr(&mut s, JUDGE + a, v);
    }
    for (i, d) in (0..).zip(&c.drivers) {
        let (who, pod) = (LIST + 0x88 * i, PODS + 0x300 * i);
        for (a, v) in [(4, if d.local { 0x4C6F_636C } else { 0x4E50_4320 }), (8, d.flags), (0x18, NUMBERS + 4 * i), (0x78, d.laps as u32), (0x84, pod)] {
            wr(&mut s, who + a, v);
        }
        wh(&mut s, who + 0x5C, d.place as u16);
        wr(&mut s, NUMBERS + 4 * i, d.pilot as u32);
        for (a, v) in [(0xAC, SPLINE), (0xAC + 0x10, d.point), (0xAC + 0x2C, 0)] {
            wr(&mut s, pod + a, v);
        }
        for (a, v) in [(0xAC + 8, d.t), (0xE0, d.checks[0]), (0xE8, d.checks[1]), (0x50, stands[0] + d.at[0]), (0x54, stands[1] + d.at[1])] {
            wf(&mut s, pod + a, v);
        }
    }
    let mirror = word(&s, 0x800D_697C) & !0x4000 | u32::from(c.mirror) << 14 | (c.seed as u32 & 0xFFFF_0FFF);
    for (a, v) in [
        (0x800A_52BC, c.players),
        (0x800A_52C0, if c.second { c.seed as u32 | 1 } else { 0 }),
        (0x8011_B1B8, LIST),
        (0x8011_B1BC, player(c, 0)),
        (0x8011_B1C0, player(c, 1)),
        (0x800A_6700, c.length.to_bits()),
        (0x800A_6704, 0),
        (0x800A_6748, 0),
        (0x800D_697C, mirror),
        (FADE, c.fade.to_bits()),
        (DOTS, c.lists[1]),
    ] {
        wr(&mut s, a, v);
    }
    s.rdram.mem().write_f64(0x8012_0BF0, c.dt);
    s
}

/// The record of a player: none if there is no such driver.
fn player(c: &Race, k: usize) -> u32 {
    if c.who[k] < c.drivers.len() { LIST + 0x88 * c.who[k] as u32 } else { 0 }
}

/// What is to be seen: pictures (on), their sizes and, if set, colours; texts; dots of the map.
#[derive(Default)]
struct Seen {
    pictures: std::collections::BTreeMap<u32, ([i16; 2], f32, Option<u32>)>,
    texts: Vec<Shown>,
    dots: Vec<(u8, [i16; 2])>,
}

const WHITE: u32 = 0xFFFF_FFFF;

fn whole(x: f32, y: f32) -> [i16; 2] {
    [x as i32 as i16, y as i32 as i16]
}

/// How far along the lap (0 to 1).
fn along(d: &Driver) -> f32 {
    let r = 1.0 / N as f32 * d.t + d.point as f32 / N as f32;
    if r > 1.0 { 1.0 } else { r }
}

fn side(s: &State, c: &Race, seen: &mut Seen) {
    if c.drivers.len() < 2 || c.length <= 0.0 {
        return;
    }
    let there = |d: &&Driver| d.flags & 3 == 1;
    let lead = c.drivers.iter().filter(there).rfind(|d| d.local).map_or(0.0, along);
    for (i, d) in c.drivers.iter().enumerate().filter(|(_, d)| there(d)) {
        let mut far = lead - along(d);
        if far > 0.5 {
            far -= 1.0;
        }
        if far < -0.5 {
            far += 1.0;
        }
        let y = 119.0 + far * c.length / 45.0;
        if d.pilot == -1 || !(74.0..=164.0).contains(&y) {
            continue;
        }
        let one = c.who[0] == i;
        if one {
            seen.pictures.insert(0x42, (whole(274.0, y - 1.0), 0.75, Some(0xFFFF_FFDC)));
        } else {
            seen.pictures.insert(0x2B + d.pilot as u32, (whole(276.0, y), 0.5, Some(0xFFFF_FF80)));
        }
        if d.place > 0 {
            seen.texts.push((written(s, 0x800A_CC38, d.place), whole(284.0, y), if one { 0xFFFF_00FF } else { WHITE }));
        }
    }
}

/// The format's text with a place at its end.
fn written(s: &State, format: u32, place: i16) -> Vec<u8> {
    let start = text_at(s, format);
    [&start[..start.len() - 2], place.to_string().as_bytes()].concat()
}

fn round(s: &State, c: &Race, seen: &mut Seen) {
    for (i, d) in c.drivers.iter().enumerate().filter(|(_, d)| d.flags & 3 == 1 && d.pilot != -1) {
        let far = along(d) * 920.0;
        let (x, y) = if (0.0..=260.0).contains(&far) {
            (20.0 + far, 15.0)
        } else if far > 260.0 && far <= 460.0 {
            (280.0, 15.0 + (far - 260.0))
        } else if far > 460.0 && far <= 720.0 {
            (280.0 - (far - 460.0), 215.0)
        } else {
            (20.0, 215.0 - (far - 720.0))
        };
        let one = c.who[0] == i;
        seen.pictures.insert(if one { 0x42 } else { 0x2B + d.pilot as u32 }, (whole(x, y), 1.0, Some(WHITE)));
        if c.drivers.len() >= 2 && d.place > 0 {
            let (format, at, by) = if one { (0x800A_CC48, whole(x - 1.0, y - 3.0), 0xFFFF_00FF) } else { (0x800A_CC50, whole(x, y), WHITE) };
            seen.texts.push((written(s, format, d.place), at, by));
        }
    }
}

fn middle(s: &State, c: &Race, seen: &mut Seen) {
    for (i, d) in c.drivers.iter().enumerate().filter(|(_, d)| d.flags & 3 == 1) {
        // Begun: past the start's line.
        let [b, a] = d.checks;
        let apart = (a - b).abs();
        let apart = if apart > 0.5 { 1.0 - apart } else { apart };
        let far = if (d.laps as f32 + a) - apart > 0.0 { along(d) * 900.0 } else { 0.0 };
        let [one, two] = [0, 1].map(|k| c.who[k] == i);
        let y = if two { 120.0 } else if one { 108.0 } else { 114.0 };
        let x = far / 3.46 + 20.0;
        if d.pilot != -1 {
            let id = if one { 0x42 } else if two { 0x43 } else { 0x2B + d.pilot as u32 };
            seen.pictures.insert(id, (whole(x, y), 1.0, (two && !one && c.second).then_some(0xFF80_80FF)));
        }
        if d.place > 0 {
            let (at, by) = if one { (whole(x - 1.0, y - 2.0), 0xFFFF_00FF) } else if two { (whole(x - 1.0, y - 2.0), 0x00FF_FFFF) } else { (whole(x, y - 1.0), 0xBEBE_BEFF) };
            seen.texts.push((written(s, 0x800A_CC58, d.place), at, by));
        }
    }
}

fn map(s: &State, c: &Race, whole_track: bool, seen: &mut Seen) {
    let mut w = s.clone();
    w.ctx.gpr[SP] = sext(SP_AT - 0x1000);
    // How the camera looks, one long.
    for (k, v) in (0..).zip([float(s, CAMERA + 0x1F0), float(s, CAMERA + 0x1F4), 0.0]) {
        wf(&mut w, TEXT + 4 * k, v);
    }
    w.ctx.gpr[A0] = sext(TEXT);
    w.run(game::imports::func_800154D0);
    let [dx, dy] = [0, 4].map(|k| float(&w, TEXT + k));
    let (scale, steps) = if whole_track { (1500.0f32, if c.fine == [1, 3] { 3.0f32 } else { 5.0 }) } else { (500.0, 8.0) };
    let across = if c.mirror { -scale } else { scale };
    let turned = |x: f32, y: f32| {
        let (x, y) = (x * 25.0 / across, y * 25.0 / scale);
        [-dx * y + x * dy, dy * y + x * dx]
    };
    let dot = |[x, y]: [f32; 2]| whole(264.0 + x, 82.0 - y);
    let near = |p: &[f32; 2]| p.iter().all(|v| v.abs() < 25.0);
    // The track.
    for (r, v) in [(A0, SPLINE), (A1, CAMERA + 0x210), (A2, scale.to_bits()), (A3, 0xAA)] {
        w.ctx.gpr[r] = sext(v);
    }
    let at = SP_AT - 0x1000;
    (wr(&mut w, at + 0x10, TEXT + 0x100), wf(&mut w, at + 0x14, steps));
    w.ctx.gpr[SP] = sext(at);
    w.run(game::imports::func_80080DB4);
    let many = (w.ctx.gpr[V0] as i32).clamp(0, 0xAA) as u32;
    seen.dots.extend((0..many).map(|k| (0, dot(turned(float(&w, TEXT + 0x100 + 8 * k), float(&w, TEXT + 0x104 + 8 * k))))));
    let from = [0, 4].map(|k| float(s, CAMERA + 0x210 + k));
    for k in 0..4 {
        let by = (k as f32 - 1.5) * scale / 20.0;
        let [x, y] = [0u32, 1].map(|j| float(s, JUDGE + 0xA4 + 4 * j) * by + float(s, JUDGE + 0xD4 + 4 * j) - from[j as usize]);
        seen.dots.extend(Some(turned(x, y)).filter(near).map(|p| (1, dot(p))));
    }
    let pod = |i: usize| {
        let p = PODS + 0x300 * i as u32;
        Some(turned(float(s, p + 0x50) - from[0], float(s, p + 0x54) - from[1])).filter(near).map(dot)
    };
    for (i, _) in c.drivers.iter().enumerate().filter(|&(i, d)| d.flags & 3 == 1 && i != c.who[0]) {
        seen.dots.extend(pod(i).map(|p| (if whole_track { 2 } else { 3 }, p)));
    }
    if c.drivers.get(c.who[0]).is_some_and(|d| d.flags & 1 != 0) {
        seen.dots.extend(pod(c.who[0]).map(|p| (4, p)));
    }
}

fn check(c: &Race) -> Result<(), TestCaseError> {
    let s = put_places(c);
    let after = run("func_800547EC", misc::func_800547EC, &s)?;
    let mut seen = Seen::default();
    let kind = match (c.players as i32, c.kind as i32) {
        (0, k) => k,
        (..2, 5..) => 2,
        (2.., ..4) => 5,
        (_, k) => k,
    };
    prop_assert_eq!(word(&after, JUDGE + 0x124) as i32, kind);
    if c.players != 0 {
        match kind {
            0 => side(&s, c, &mut seen),
            1 => round(&s, c, &mut seen),
            2 | 3 => map(&s, c, kind == 2, &mut seen),
            5 | 7 => middle(&s, c, &mut seen),
            _ => {}
        }
        let by = c.dt * 2.0;
        let want = if kind == 2 || kind == 3 { ((f64::from(c.fade) + by) as f32).min(1.0) } else { ((f64::from(c.fade) - by) as f32).max(0.0) };
        prop_assert_eq!(float(&after, FADE), want);
    } else {
        prop_assert_eq!(float(&after, FADE), c.fade);
    }
    for id in 0x20..0x60 {
        let r = RECORDS + 0x20 * id;
        let was = picture(&s, id);
        let (want, sizes) = match seen.pictures.get(&id) {
            Some(&(at, size, by)) => ((true, at, by.unwrap_or(was.2)), [size; 2]),
            None => (was, [8, 0xC].map(|k| float(&s, r + k))),
        };
        prop_assert_eq!(picture(&after, id), want, "{:#X}", id);
        prop_assert_eq!([8, 0xC].map(|k| float(&after, r + k).to_bits()), sizes.map(f32::to_bits), "{:#X}", id);
    }
    seen.texts.truncate(0x40u32.saturating_sub(c.lists[0]) as usize);
    prop_assert_eq!(shown(&s, &after), seen.texts);
    seen.dots.truncate(190u32.saturating_sub(c.lists[1]) as usize);
    let dots: Vec<_> = (c.lists[1]..word(&after, DOTS)).map(|n| (byte(&after, 0x8011_8C50 + n), [0, 2].map(|k| half(&after, 0x8011_8958 + 4 * n + k)))).collect();
    prop_assert_eq!(dots, seen.dots);
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(4096))]

    #[test]
    fn func_800547EC(c in race()) {
        check(&c)?;
    }
}

// ---- func_80059E54: a driver's lap times and place ----

const WHO: u32 = 0x8030_5000;
const WAITS: u32 = 0x800A_26F4;

#[derive(Clone, Debug)]
struct Times {
    seed: u64,
    count: u32,
    /// How many players there are by their records, and by their number.
    players: [u32; 2],
    first: bool,
    laps: Vec<f32>,
    total: f32,
    best: [f32; 2],
    waits: bool,
    place: i16,
    others: u32,
    time: f32,
}

fn times() -> BoxedStrategy<Times> {
    let time = || prop_oneof![4 => 20.0f32..70.0, 1 => 0.0f32..700.0];
    (
        (any::<u64>(), prop_oneof![6 => 0u32..10, 1 => 45u32..66], [prop_oneof![1 => Just(1u32), 1 => Just(2u32), 1 => 0u32..5], prop_oneof![2 => Just(1u32), 1 => Just(2u32), 1 => 0u32..5]], any::<bool>()),
        (prop::collection::vec(time(), 0..6), prop_oneof![3 => 0.0f32..700.0, 1 => 500.0f32..70_000.0, 1 => prop::sample::select(vec![60.0f32, 600.0, 6000.0, 60_000.0])], [time(), prop_oneof![2 => 0.0f32..700.0, 1 => 1.0e6f32..1.0e7]]),
        (prop::bool::weighted(0.3), prop_oneof![4 => 1i16..5, 1 => -1i16..21], prop_oneof![1 => 0u32..2, 4 => 2u32..13], prop_oneof![3 => 0.0f32..0.6, 3 => 0.5f32..7.6, 3 => 7.4f32..8.1, 1 => prop::sample::select(vec![0.5f32, 7.5, 8.0]), 1 => 8.0f32..100.0]),
    )
        .prop_map(|((seed, count, players, first), (laps, total, best), (waits, place, others, time))| Times { seed, count, players, first, laps, total, best, waits, place, others, time })
        .boxed()
}

/// The texts of a time, by its own function's C.
fn time_shown(s: &State, at: [i16; 2], time: f32, colour: [u32; 4], format: u32) -> Shown {
    let mut w = s.clone();
    let sp = SP_AT - 0x1000;
    wr(&mut w, COUNT, 0);
    for (r, v) in [(SP, sp), (A0, at[0] as i32 as u32), (A1, at[1] as i32 as u32), (A2, time.to_bits()), (A3, colour[0])] {
        w.ctx.gpr[r] = sext(v);
    }
    for (k, v) in (4..).zip([colour[1], colour[2], colour[3], format]) {
        wr(&mut w, sp + 4 * k, v);
    }
    w.run(game::imports::func_8003F084);
    (text_at(&w, TEXTS), [0, 2].map(|k| half(&w, PLACES + k)), word(&w, COLOURS))
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(3072))]

    #[test]
    fn func_80059E54(c in times()) {
        let mut s = put(c.seed, c.count, &[JUDGE, WHO, c.seed as u32]);
        put_pictures(&mut s, c.seed);
        s.randomise_memory(c.seed ^ 0x9E54, JUDGE, 0x1E0);
        s.randomise_memory(c.seed ^ 0x9E55, WHO, 0x88);
        for (k, &x) in (0..).zip(&c.laps) {
            wf(&mut s, WHO + 0x60 + 4 * k, x);
        }
        // (A sixth lap's time would be the whole's.)
        let laps = c.laps.len() as u32;
        for (a, v) in [(WHO + 0x74, c.total), (JUDGE + 0x1D0, c.best[0]), (JUDGE + 0x1D4, c.best[1]), (JUDGE + 0xC, c.time)] {
            wf(&mut s, a, v);
        }
        for k in 0..4 {
            wr(&mut s, 0x8011_B1BC + 4 * k, if k >= c.players[0] { 0 } else if (k == 0) == c.first { WHO } else { LIST });
        }
        for (a, v) in [(JUDGE + 0x1C8, laps), (JUDGE + 0x1BC, c.others), (0x800A_52BC, c.players[1]), (WAITS, if c.waits { c.seed as u32 | 1 } else { 0 }), (0x8012_17B0, 0x8032_0000)] {
            wr(&mut s, a, v);
        }
        wh(&mut s, WHO + 0x5C, c.place as u16);
        let after = run("func_80059E54", misc::func_80059E54, &s)?;

        let alone = c.players[0] != 2;
        let (off, bottom, down) = if alone { (0..0x13, 215i16, 55i16) } else if c.first { (0xF..0x13, 105, 30) } else { (0x13..0x17, 215, 140) };
        let x = match c.total { t if t < 60.0 => 91i16, t if t < 600.0 => 105, t if t < 6000.0 => 115, t if t < 60_000.0 => 125, _ => 135 };
        let mut w = s.clone();
        let mut flickers = |by: f32, from: f32, still: u32| if c.waits { still } else { (next(&mut w) * by + from) as u32 };
        let mut said = vec![];
        let mut y = bottom - 14 * laps as i16;
        let words = |a: u32, b: u32| [start(&s, a), text_at(&s, b)].concat();
        for (k, &t) in c.laps.iter().enumerate() {
            said.push((words(0x800A_CD80, 0x800A_CD88), [25, y + 1], 0xFFFF_00FF));
            said.push(([start(&s, 0x800A_CD90), (k + 1).to_string().into_bytes()].concat(), [45, y], 0xFFFF_00FF));
            let by = if t <= c.best[0] { let red = flickers(127.0, 128.0, 223); [red, red - 20] } else { [255, 128] };
            said.push(time_shown(&s, [x, y - 3], t, [by[0], by[1], 0, 255], 0x800A_CD98));
            y += 14;
        }
        let new = c.total <= c.best[1];
        let by = if new { let red = flickers(26.0, 24.0, 43); [red, flickers(127.0, 128.0, 223), 0, 255] } else { [50, 255, 5, 255] };
        prop_assert_eq!(float(&after, JUDGE + 0x1D4), if new { c.total } else { c.best[1] });
        said.push((words(0x800A_CDA0, 0x800A_CDA8), [25, y + 1], 0xF0FF_00FF));
        said.push(time_shown(&s, [x, y - 3], c.total, by, 0x800A_CDB4));
        // The place.
        let one = (c.players[1] as i32) < 2;
        let mut pictures: Vec<(u32, Picture)> = off.map(|id| (id, picture(&s, id))).map(|(id, p)| (id, (false, p.1, p.2))).collect();
        if !one || c.others >= 2 && c.time <= 8.0 {
            let shades: [u32; 3] = std::array::from_fn(|_| flickers(127.0, 128.0, 223));
            let by = u32::from_be_bytes([shades[0] as u8, shades[1] as u8, shades[2] as u8, 0xFE]);
            let (mut at, mut y) = (160i16, down);
            if one {
                if c.time < 0.5 {
                    at = (160.0 - 2.0 * (0.5 - c.time) * 190.0) as i16;
                }
                if c.time > 7.5 {
                    at = (160.0 + 2.0 * (c.time - 7.5) * 190.0) as i16;
                }
                if c.place < 4 {
                    (at, y) = (at - 20, y + 20);
                    if c.place >= 1 {
                        let id = 0xA8 + c.place as u32;
                        pictures.push((id, (true, [320 - at, down], picture(&s, id).2)));
                    }
                }
            }
            let (format, letters) = if one { (0x800A_CE08, [0x800A_CE00, 0x800A_CDE8, 0x800A_CDF0, 0x800A_CDF8]) } else { (0x800A_CDDC, [0x800A_CDD4, 0x800A_CDBC, 0x800A_CDC4, 0x800A_CDCC]) };
            let letters = letters[if (1..4).contains(&c.place) { c.place as usize } else { 0 }];
            said.push(([start(&s, format), c.place.to_string().into_bytes()].concat(), [at, y], by));
            said.push((text_at(&s, letters), [at + 1, y], by));
        } else if c.others >= 2 {
            pictures.extend((0xA9..0xAC).map(|id| (id, picture(&s, id))).map(|(id, p)| (id, (false, p.1, p.2))));
        }
        said.truncate(0x40u32.saturating_sub(c.count) as usize);
        prop_assert_eq!(shown(&s, &after), said);
        for id in (0..0x20).chain(0xA5..0xB0) {
            let want = pictures.iter().find(|p| p.0 == id).map_or(picture(&s, id), |p| p.1);
            prop_assert_eq!(picture(&after, id), want, "{:#X}", id);
        }
    }
}
