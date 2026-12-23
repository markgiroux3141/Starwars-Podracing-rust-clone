//! Depth 22, game::misc: a player's controls of a pod, each frame
//! (func_8006E6F8). Recompiled C vs Rust with the callees as C, the voices'
//! banks from baserom.z64 (read at test time; nothing ROM-derived is stored in
//! the repository): registers and whole RDRAM (`compare`), and facts asserted
//! beside.

// Tests are named after the functions (func_8006E6F8), capitals included.
#![allow(non_snake_case)]

use difftest::rom::{baserom, install_rom_doubles};
use difftest::world::{world, Heap, HEAP_8MB};
use difftest::{compare, State};
use game::channels::{self, CHANNELS};
use game::heap::{CURSORS, HEAP_END, LEVEL};
use game::misc::{self, ENTRIES, FLAG_WORDS, RECORDS, RECORDS_170};
use game::pools::POOLS;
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

fn wr(s: &mut State, a: u32, v: u32) {
    s.rdram.mem().write_u32(a, v);
}

/// Below the loader's buffers, above the game's own words.
const SP_AT: u32 = 0x8014_D000;

/// The heap at `cursor`, the data segment as the ROM has it but for the heap's
/// words, the records and the stack random.
fn state(seed: u64, cursor: u32) -> State {
    let mut s = world(seed, Heap { cursor, ..HEAP_8MB });
    s.ctx.gpr[SP] = sext(SP_AT);
    if seed & 1 != 0 {
        s.ctx.gpr[RA] ^= 0x5A5A_0000_0000_0000;
    }
    let keep: Vec<(u32, u32)> = [LEVEL, CURSORS, HEAP_END].iter().flat_map(|&a| (0..10).map(move |k| a + 4 * k)).map(|a| (a, word(&s, a))).collect();
    let rom = baserom();
    for va in (0x8009_8000u32..0x800A_E8B0).step_by(4) {
        let o = (va - 0x8000_0400 + 0x1000) as usize;
        wr(&mut s, va, u32::from_be_bytes(rom[o..o + 4].try_into().unwrap()));
    }
    for (a, v) in keep {
        wr(&mut s, a, v);
    }
    s.randomise_memory(seed ^ 0xAFD4, RECORDS, 0x20 * 200);
    s.randomise_memory(seed ^ 0xAFD5, SP_AT - 0x100, 0x140);
    s
}

fn heap() -> BoxedStrategy<u32> {
    prop_oneof![2 => Just(HEAP_8MB.cursor), 1 => (0x8019_8820u32..0x8020_0000).prop_map(|a| a & !3)].boxed()
}

fn wf(s: &mut State, a: u32, v: f32) {
    wr(s, a, v.to_bits());
}

fn wb(s: &mut State, a: u32, v: u8) {
    s.rdram.mem().write_u8(a, v);
}

// ---- pools ----

const POOL_LIST: u32 = 0x8014_1000;

/// Pools `(id, count, element size)`, each one's elements placed at `0x80142000 +
/// 0x1000 i`.
fn put_pools(s: &mut State, seed: u64, pools: &[(u32, u32, u32)]) {
    s.randomise_memory(seed ^ 0x9001, POOL_LIST, 0x200);
    wr(s, POOLS, POOL_LIST);
    for (k, &(id, count, size)) in (0..).zip(pools) {
        let d = POOL_LIST + 0x40 + 0x40 * k;
        wr(s, POOL_LIST + 4 * k, d);
        for (off, v) in [(0, id), (8, count), (0xC, size), (0x10, 0x8014_2000 + 0x1000 * k), (0x24, 0)] {
            wr(s, d + off, v);
        }
    }
    wr(s, POOL_LIST + 4 * pools.len() as u32, 0);
}

// ---- the voices ----

const TEST: u32 = 0x5465_7374;
const RANDOM: u32 = 0x8012_0C30;
const SEEDED: u32 = 0x800A_6770;
/// The voices' times: 8, then 23.
const TIMES: u32 = 0x8009_AD10;

/// Voices with no bank yet, their times as given, the last things said others
/// than any handle; no pods.
fn quiet(seed: u64, cursor: u32, times: impl Fn(u32) -> f32) -> State {
    let mut s = state(seed, cursor);
    put_pools(&mut s, seed, &[(TEST, 0, 0x40)]);
    s.randomise_memory(seed ^ 0x9704, 0x800D_2038, 0x100);
    for k in 0..31 {
        wr(&mut s, 0x8009_A32C + 4 * k, 0);
        wf(&mut s, TIMES + 4 * k, times(k));
    }
    for k in 0..3 {
        s.rdram.mem().write_u16(misc::RECENT + 2 * k, 0x7000 + k as u16);
    }
    s.rdram.mem().write_u16(misc::RECENT_NEXT, 0);
    s
}

fn put_random(s: &mut State, x: u32) {
    wr(s, RANDOM, x);
    wb(s, SEEDED, 1);
}

const POD: u32 = 0x8014_5000;
const SEAT: u32 = 0x8014_7000;
const SMOK: u32 = 0x536D_6F6B;
/// func_8005F31C, a verified callback: `[elem + 0x14] += 1`, `[elem + 0x18]
/// = arg` (see indirect.rs).
const MARK: u32 = 0x8005_F31C;
const MEMORY: u32 = 0x8000_0318;
/// The smoke's elements (the second pool of [`put_pools`]).
const PUFFS: u32 = 0x8014_3000;

/// A pod with its seat (channel, pilot) and a listener at the origin.
fn put_pod(s: &mut State, seed: u64, flags: [u32; 2], pak: bool, pilot: u32) {
    s.randomise_memory(seed ^ 0x764, POD, 0x500);
    s.randomise_memory(seed ^ 0x765, SP_AT - 0x100, 0x100);
    for (a, v) in [(POD + 0x60, flags[0]), (POD + 0x64, flags[1]), (POD + 0x1E70, SEAT), (SEAT + 0x18, SEAT + 0x40), (SEAT + 0x40, pilot), (MEMORY, if pak { 0x80_0000 } else { 0x40_0000 })] {
        wr(s, a, v);
    }
    let entries = 0x8014_7800;
    s.randomise_memory(seed ^ 0x766, entries, 0x100);
    wr(s, ENTRIES, entries);
    for i in 0..16 {
        wf(s, entries + 0x14 + 4 * i, if i % 5 == 0 { 1.0 } else { 0.0 });
    }
    for off in [0x170, 0x174, 0x2E0] {
        wr(s, RECORDS_170 + off, 0);
    }
    wr(s, 0x800D_697C, 8);
    wr(s, 0x8011_3688, 1);
}

fn rf(s: &State, a: u32) -> f32 {
    f32::from_bits(word(s, a))
}

fn double(s: &State, a: u32) -> f64 {
    f64::from_bits(u64::from(word(s, a)) << 32 | u64::from(word(s, a + 4)))
}

/// The time of a frame, a double and a float.
const TIME: u32 = 0x8012_0BF0;

fn put_time(s: &mut State, dt: f64) {
    s.rdram.mem().write_f64(TIME, dt);
    wf(s, TIME + 8, dt as f32);
}

/// The engines a pod loses at `POD`: no flash, a pool with room for the smoke.
fn put_smoke(s: &mut State, seed: u64, places: [[f32; 3]; 2]) {
    put_pools(s, seed, &[(TEST, 0, 0x40), (SMOK, 4, 0x100)]);
    s.randomise_memory(seed ^ 0x767, PUFFS, 0x400);
    wr(s, POOL_LIST + 0x80 + 0x24, MARK);
    for k in 0..4 {
        wr(s, PUFFS + 0x100 * k, SMOK);
        let h = word(s, PUFFS + 0x100 * k + 4) | 0x100;
        wr(s, PUFFS + 0x100 * k + 4, h);
    }
    for a in [0x8011_C7A0, 0x8011_C7A4, POD + 0x344, POD + 0x348] {
        wr(s, a, 0);
    }
    for (at, p) in [0x3C0, 0x400].into_iter().zip(places) {
        for (k, x) in (0..).zip(p) {
            wf(s, POD + at + 4 * k, x);
        }
    }
}

const REPAIRS: u32 = 0x1_0000;

#[derive(Clone, Debug)]
struct Engines {
    flags: [u32; 2],
    /// The parts' sizes, damages and flags.
    parts: Vec<(f32, f32, u32)>,
    rate: f32,
    timer: f32,
    until: f32,
    dt: f64,
    channel: u32,
    said: bool,
}

fn engines() -> BoxedStrategy<Engines> {
    let bits = |on: Vec<(u32, f64)>| (any::<u32>(), on.into_iter().map(|(b, p)| prop::bool::weighted(p).prop_map(move |on| (b, on))).collect::<Vec<_>>()).prop_map(|(x, v)| v.into_iter().fold(x, |x, (b, on)| x & !b | if on { b } else { 0 }));
    let damage = prop_oneof![2 => 0.0f32..1.0, 1 => Just(0.0f32), 1 => Just(0.5f32), 1 => Just(1.0f32), 1 => 0.9f32..1.1];
    (
        (bits(vec![(0x400, 0.4), (0x20, 0.7), (0x4000_0000, 0.1), (0x7000, 0.1)]), bits(vec![(0x4_0000, 0.3), (0x4000, 0.1)])),
        prop_oneof![3 => prop::collection::vec((0.1f32..1.5, damage.clone(), bits(vec![(4, 0.1), (8, 0.3)])), 6), 1 => prop::collection::vec((0.1f32..1.5, 0.0f32..0.6, bits(vec![(4, 0.0), (8, 0.9)])), 6), 1 => prop::collection::vec((Just(1.0f32), prop::sample::select(vec![0.7f32, 0.75]), Just(0u32)), 6)],
        (0.0f32..2.0, prop_oneof![1 => -0.1f32..0.0, 2 => 0.0f32..0.3], prop_oneof![1 => -0.1f32..0.05, 2 => 0.05f32..9.0]),
        (0.0f64..0.05, 0u32..4, prop::bool::weighted(0.4)),
    )
        .prop_map(|((a, b), parts, (rate, timer, until), (dt, channel, said))| Engines { flags: [a, b], parts, rate, timer, until, dt, channel, said })
        .boxed()
}

fn put_engines(s: &mut State, seed: u64, c: &Engines, pak: bool, pilot: u32) {
    put_pod(s, seed, c.flags, pak, pilot);
    put_smoke(s, seed, [[1.0, 2.0, 3.0], [-4.0, 5.0, -6.0]]);
    s.randomise_memory(seed ^ 0xCA2C, SEAT, 0x14);
    wb(s, SEAT + 0x10, c.channel as u8);
    s.rdram.mem().write_u16(CHANNELS + 28 * c.channel + 8, 1);
    wr(s, channels::CURRENT + 4 * c.channel, u32::MAX);
    for (k, &(size, damage, flags)) in (0..).zip(&c.parts) {
        wf(s, POD + 0x270 + 4 * k, size);
        wf(s, POD + 0x288 + 4 * k, damage);
        wr(s, POD + 0x2A0 + 4 * k, flags);
    }
    for (a, x) in [(0x98, c.rate), (0x2BC, c.timer), (0x2C0, c.until)] {
        wf(s, POD + a, x);
    }
    put_time(s, c.dt);
    let said = word(s, FLAG_WORDS + 4 * c.channel) & !REPAIRS | if c.said { REPAIRS } else { 0 };
    wr(s, FLAG_WORDS + 4 * c.channel, said);
    s.ctx.gpr[A0] = sext(POD);
}

// ---- func_8006E6F8: a player's controls of a pod ----

const HELD: u32 = 0x800D_76F0;
const PRESSED: u32 = 0x800D_7700;
const LET_GO: u32 = 0x800D_7710;
const SIDES: u32 = 0x800D_7720;
const UPS: u32 = 0x800D_7730;
const OPTIONS: u32 = 0x800D_697C;
/// Bit 25: two controllers for one player; bit 8 with the word below: `"Snap"`.
const CHEATS: u32 = 0x8009_B7D8;
const SNAPS: u32 = 0x8009_B7D0;
const BAND: u32 = 0x800A_5B6C;
const NOW: u32 = 0x8012_0C00;
const DRIVER: u32 = SEAT + 0x80;
const CMAN: u32 = 0x634D_616E;
const CAMERA: u32 = 0x8014_4000;

/// The controllers.
#[derive(Clone, Debug)]
struct Pads {
    player: u32,
    kind: u8,
    two: bool,
    snaps: [bool; 2],
    mirrored: bool,
    held: [u32; 4],
    pressed: [u32; 4],
    let_go: [u32; 4],
    sides: [f32; 4],
    ups: [f32; 4],
}

/// The pod.
#[derive(Clone, Debug)]
struct Ride {
    seat: u32,
    band: u32,
    meter: f32,
    speed: f32,
    agility: f32,
    left: f32,
    brake: f32,
    lean: f32,
    /// The boost's state and clock.
    boost: (u32, f32),
    /// The button's time ago, how often.
    tapped: (f32, u8),
    now: f64,
    smokes: bool,
    hears: bool,
}

fn stick() -> BoxedStrategy<f32> {
    prop_oneof![5 => -1.0f32..1.0, 1 => Just(0.0f32), 1 => -0.12f32..0.12, 1 => prop::sample::select(vec![0.3f32, -0.6, 0.5, -0.5, 0.05, -0.05, 0.1, -0.1, 1.0, -1.0])].boxed()
}

fn pads() -> BoxedStrategy<Pads> {
    // The throttle, the brake and the repairs' button as likely as not, by any
    // of the four.
    let buttons = || prop::array::uniform4(any::<u32>());
    (
        (0u32..4, prop_oneof![2 => 0u8..8, 2 => Just(1u8), 1 => Just(8u8), 1 => any::<u8>()], prop::bool::weighted(0.4), prop::array::uniform2(prop::bool::weighted(0.6)), any::<bool>()),
        (buttons(), buttons(), buttons(), prop_oneof![1 => prop::array::uniform4(stick()), 1 => (stick(), stick(), stick(), stick()).prop_map(|(a, b, c, d)| [a, b, a * c.abs(), b * d.abs()])], prop::array::uniform4(stick())),
    )
        .prop_map(|((player, kind, two, snaps, mirrored), (held, pressed, let_go, sides, ups))| Pads { player, kind, two, snaps, mirrored, held, pressed, let_go, sides, ups })
        .boxed()
}

fn ride() -> BoxedStrategy<Ride> {
    let edge = |x: f32| prop_oneof![Just(x), Just(x - 0.001), Just(x + 0.001)];
    let speed = prop_oneof![2 => -20.0f32..20.0, 2 => 0.0f32..120.0, 2 => 100.0f32..700.0, 1 => edge(20.0), 1 => edge(70.0), 1 => edge(100.0), 1 => edge(290.0), 1 => edge(200.0)];
    (
        (any::<u32>(), prop_oneof![1 => 0u32..5, 2 => Just(5u32), 2 => Just(6u32), 1 => any::<u32>()], prop_oneof![3 => 0.05f32..0.12, 1 => 0.0f32..1.0], speed, prop_oneof![4 => 0.1f32..3.0, 1 => Just(0.0f32)]),
        (prop_oneof![1 => Just(0.0f32), 1 => -5.0f32..5.0], prop_oneof![1 => Just(0.0f32), 1 => Just(1.0f32), 2 => 0.0f32..1.0], prop_oneof![1 => Just(0.0f32), 1 => -1.0f32..1.0]),
        ((prop_oneof![2 => Just(2u32), 3 => 0u32..4], 0.0f32..1.2), (prop_oneof![3 => 0.0f32..0.3, 3 => 0.4f32..0.6, 1 => 0.0f32..9.0, 1 => prop::sample::select(vec![0.25f32, 0.5])], prop_oneof![4 => 0u8..3, 1 => any::<u8>()]), prop_oneof![3 => 10.0f64..500.0, 1 => Just(64.0f64)]),
        (any::<bool>(), any::<bool>()),
    )
        .prop_map(|((seat, band, meter, speed, agility), (left, brake, lean), (boost, tapped, now), (smokes, hears))| Ride { seat, band, meter, speed, agility, left, brake, lean, boost, tapped, now, smokes, hears })
        .boxed()
}

/// The pod's flags: mostly racing.
fn race_flags() -> BoxedStrategy<[u32; 2]> {
    let some = |x: u32, b: u32, on: bool| if on { x | b } else { x & !b };
    (any::<[u32; 2]>(), prop::bool::weighted(0.85), prop::array::uniform3(prop::bool::weighted(0.08)), prop::bool::weighted(0.6), prop::array::uniform2(prop::bool::weighted(0.1)))
        .prop_map(move |(x, races, out, may, [lost, still])| {
            let a = if races { x[0] & !0xF | 2 } else { x[0] };
            let a = out.iter().zip([0x4000, 0x1000, 0x800]).fold(a, |a, (&on, b)| some(a, b, on));
            [if may { a & !0x80_0000 | 0x20_0000 } else { a }, some(some(x[1], 0x4000, lost), 0x200_0000, still)]
        })
        .boxed()
}

fn put_controls(seed: u64, cursor: u32, p: &Pads, r: &Ride, e: &Engines, pak: bool, pilot: u32, random: u32) -> State {
    let mut s = quiet(seed, cursor, |_| -0.25);
    put_random(&mut s, random);
    let mut e = e.clone();
    e.channel = p.player;
    put_engines(&mut s, seed, &e, pak, pilot);
    // A third pool: the camera's.
    s.randomise_memory(seed ^ 0xE6F8, CAMERA, 0x40);
    let d = POOL_LIST + 0x40 + 0x40 * 2;
    for (a, v) in [(POOL_LIST + 8, d), (POOL_LIST + 12, 0), (d, CMAN), (d + 8, 1), (d + 0xC, 0x40), (d + 0x10, CAMERA), (d + 0x24, MARK), (CAMERA, CMAN), (CAMERA + 4, 0), (POD, SMOK), (POD + 4, if r.hears { 0 } else { 0x100 })] {
        wr(&mut s, a, v);
    }
    wr(&mut s, SEAT + 8, r.seat);
    wr(&mut s, SEAT + 0xC, DRIVER);
    wb(&mut s, DRIVER + 6, p.kind);
    for k in 0..4 {
        let i = k as usize;
        for (a, v) in [(HELD, p.held[i]), (PRESSED, p.pressed[i]), (LET_GO, p.let_go[i])] {
            wr(&mut s, a + 4 * k, v);
        }
        wf(&mut s, SIDES + 4 * k, p.sides[i]);
        wf(&mut s, UPS + 4 * k, p.ups[i]);
    }
    let options = word(&s, OPTIONS) & !0x4000 | u32::from(p.mirrored) << 14;
    wr(&mut s, OPTIONS, options);
    wr(&mut s, CHEATS, u32::from(p.two) << 25 | u32::from(p.snaps[0]) << 8);
    wr(&mut s, SNAPS, u32::from(p.snaps[1]));
    wr(&mut s, BAND, r.band);
    s.rdram.mem().write_f64(NOW, r.now);
    for (off, x) in [(0xE0, r.meter), (0x1A0, r.speed), (0x74, r.agility), (0x264, r.left), (0x1E8, r.brake), (0x208, r.lean), (0x214, r.boost.1), (0x2F4, r.now as f32 - r.tapped.0), (0x1ED4, 3.0), (0xA0, e.rate), (0x2C4, e.timer), (0x50, 4.0), (0x54, -20.0), (0x58, 9.0)] {
        wf(&mut s, POD + off, x);
    }
    wr(&mut s, POD + 0x210, r.boost.0);
    wb(&mut s, POD + 0x2F9, r.tapped.1);
    if !r.smokes {
        wr(&mut s, POD + 0x31C, 0);
    }
    s
}

/// What the controllers say (the last stick, both halves; pressed twice).
#[derive(Debug, Default)]
struct Does {
    go: bool,
    brake: bool,
    slide: bool,
    look: bool,
    camera: bool,
    turn: f32,
    nose: f32,
}

fn does(p: &Pads) -> Does {
    let i = p.player as usize;
    let mirror = if p.mirrored { -1.0 } else { 1.0 };
    if p.two {
        let i = usize::from(i != 0);
        let ([a, b], [x, y]) = ([p.ups[i], p.ups[i + 2]], [p.sides[i], p.sides[i + 2]]);
        return Does {
            go: a > 0.3 || b > 0.3,
            brake: x > 0.5 && y < -0.5,
            slide: a < -0.6 && b < -0.6,
            look: p.held[i] & 8 != 0,
            camera: p.pressed[i] & 4 != 0,
            turn: mirror * (a - b) / 2.0,
            nose: (a + b) * 0.5,
        };
    }
    if p.kind >= 8 {
        return Does::default();
    }
    let h = p.held[i];
    let go = h & 1 != 0 || p.kind == 1 && h & 0x100 != 0;
    Does { go, brake: if p.kind == 1 { !go } else { h & 0x100 != 0 }, slide: h & 2 != 0, look: h & 8 != 0, camera: p.pressed[i] & 4 != 0, turn: mirror * p.sides[i], nose: p.ups[i] }
}

/// A stick's square over 0.8, its sign kept.
fn curve(x: f32) -> f32 {
    if x.abs() < 0.05 { 0.0 } else { x * x.abs() / 0.8 }
}

fn controls_check(s: &State, p: &Pads, r: &Ride) -> Result<State, TestCaseError> {
    let after = run("func_8006E6F8", misc::func_8006E6F8, s)?;
    let d = does(p);
    let was = [0x60, 0x64].map(|k| word(s, POD + k));
    let now = [0x60, 0x64].map(|k| word(&after, POD + k));
    prop_assert_eq!(word(&after, SEAT + 8), r.seat & !0xC);
    let band = match r.band {
        5 => (0.063..0.072).contains(&r.meter) && r.meter != 0.063,
        6 => (0.093..0.108).contains(&r.meter) && r.meter != 0.093,
        _ => false,
    };
    prop_assert_eq!(word(&after, POD + 0xD4), u32::from(band));
    prop_assert_eq!(now[0] >> 20 & 1 != 0, d.look, "{:?}", d);
    let cut = d.camera && was[0] & 0xF != 0 && was[0] & 0x4000 == 0;
    prop_assert_eq!(word(&after, CAMERA + 0x14).wrapping_sub(word(s, CAMERA + 0x14)), u32::from(cut));
    let i = p.player as usize;
    let snaps = p.snaps == [true; 2] && p.held[i] & 0xC00 != 0 && r.hears;
    prop_assert_eq!(word(&after, POD + 0x14).wrapping_sub(word(s, POD + 0x14)), u32::from(snaps));
    let nose = -curve(d.nose) * r.agility * 0.5;
    if was[0] & 0x200_0000 != 0 {
        prop_assert!((rf(&after, POD + 0x224) - nose).abs() < 1.0e-4, "{} {}", rf(&after, POD + 0x224), nose);
    } else {
        prop_assert_eq!(word(&after, POD + 0x224), word(s, POD + 0x224));
    }
    // An engine lost in the frame stops the race for it.
    if now[1] & !was[1] & 0x4000 != 0 || (now[0] ^ was[0]) & 0x5000 != 0 {
        return Ok(after);
    }
    if was[0] & 0xF != 2 || was[0] & 0x4000 != 0 {
        prop_assert_eq!([0x18C, 0x1F0].map(|k| word(&after, POD + k)), [0; 2]);
        prop_assert_eq!(word(&after, POD + 0x22C), word(s, POD + 0x22C));
        return Ok(after);
    }
    prop_assert_eq!(rf(&after, POD + 0x22C), 1.0);
    prop_assert_eq!(now[1] >> 2 & 1 != 0, !d.go);
    prop_assert_eq!(now[1] >> 3 & 1 != 0, d.brake || was[1] & 0x200 != 0);
    prop_assert_eq!(now[0] >> 9 & 1 != 0, d.slide);
    let share = r.brake + if (d.brake || was[1] & 0x200 != 0) && r.speed > 100.0 { 0.5 } else { -0.5 } * double(s, TIME) as f32;
    prop_assert!((rf(&after, POD + 0x1E8) - share.clamp(0.0, 1.0)).abs() < 1.0e-5);
    let nose = if was[0] & 0x200_0000 != 0 { 0.0 } else { d.nose };
    prop_assert_eq!(rf(&after, POD + 0x2FC), nose);
    if was[0] & 0x10 == 0 || was[0] & 0x200 != 0 || was[1] & 0x200_0000 != 0 {
        // Nothing pulls.
        let less = if nose.abs() > 0.1 { 1.0 - 0.4 * nose } else { 1.0 };
        let turn = -curve(d.turn) * r.agility * less;
        prop_assert!((rf(&after, POD + 0x1F0) - turn).abs() < 1.0e-4, "{} {}", rf(&after, POD + 0x1F0), turn);
    }
    Ok(after)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(6144))]

    #[test]
    fn func_8006E6F8(seed: u64, cursor in heap(), p in pads(), r in ride(), mut e in engines(), flags in race_flags(), clean in prop::bool::weighted(0.7), pak: bool, pilot in prop_oneof![1 => Just(2u32), 1 => Just(14u32), 3 => 0u32..23], random: u32) {
        let _rom = install_rom_doubles();
        e.flags = flags;
        if clean {
            // No parts under repair.
            e.parts.iter_mut().for_each(|x| x.2 &= 8);
        }
        controls_check(&put_controls(seed, cursor, &p, &r, &e, pak, pilot, random), &p, &r)?;
    }
}

/// The thrust, by hand: the throttle, half of it under repair, nothing, back, a seat
/// that starts.
#[test]
fn func_8006E6F8_thrust() {
    let _rom = install_rom_doubles();
    let go = |held: u32, up: f32, speed: f32, repair: u32, seat: u32, flags: u32| {
        let p = Pads { player: 1, kind: 0, two: false, snaps: [false; 2], mirrored: false, held: [0, held, 0, 0], pressed: [0; 4], let_go: [0; 4], sides: [0.0; 4], ups: [0.0, up, 0.0, 0.0] };
        let r = Ride { seat, band: 0, meter: 0.0, speed, agility: 1.0, left: 1.0, brake: 0.0, lean: 0.0, boost: (0, 0.0), tapped: (9.0, 0), now: 64.0, smokes: true, hears: true };
        let e = Engines { flags: [flags, 0], parts: vec![(1.0, 0.0, repair); 6], rate: 0.0, timer: 0.0, until: 5.0, dt: 0.0, channel: 1, said: false };
        let after = controls_check(&put_controls(7, HEAP_8MB.cursor, &p, &r, &e, true, 3, 5), &p, &r).unwrap();
        (rf(&after, POD + 0x18C), word(&after, POD + 0x60))
    };
    assert_eq!(go(1, 0.0, 50.0, 0, 0, 2), (1.0, 2));
    assert_eq!(go(1, 0.0, 50.0, 4, 0, 2), (0.5, 2));
    assert_eq!(go(0, 0.0, 50.0, 0, 0, 2), (0.1, 2));
    // The stick back: backwards only when slow.
    assert_eq!(go(0, -1.0, 10.0, 0, 0, 2).0, -0.4);
    assert_eq!(go(0, -1.0, 30.0, 0, 0, 2).0, 0.1);
    // Bit 22 (which stays with bit 21): 1.2 at least.
    assert_eq!(go(1, 0.0, 50.0, 0, 0, 0x40_0002), (1.0, 2));
    assert_eq!(go(1, 0.0, 50.0, 0, 0, 0x60_0002), (1.2, 0x60_0002));
    // The seat's bit 3 is cleared first: it is never there.
    assert_eq!(go(0, 0.0, 50.0, 0, 8, 2).0, 0.1);
    // The boost's end: bit 23 goes without the throttle.
    assert_eq!(go(1, 0.0, 50.0, 0, 0, 0x80_0002), (1.0, 0x80_0002));
    assert_eq!(go(0, 0.0, 50.0, 0, 0, 0x80_0002), (0.1, 2));
}

// ---- func_8006FB00: a pod steered by whoever does ----

/// Who steers: a player, a recorded race, nobody.
#[derive(Clone, Copy, Debug, PartialEq)]
enum By {
    Player,
    Race,
    Nobody,
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2048))]

    /// The computer's is in depth5_80073CD0.rs.
    #[test]
    fn func_8006FB00(seed: u64, cursor in heap(), p in pads(), r in ride(), mut e in engines(), flags in race_flags(), by in prop_oneof![3 => Just(By::Player), 2 => Just(By::Race), 1 => Just(By::Nobody)], gone: bool,
                     clean in prop::bool::weighted(0.7), pilot in 0u32..23, x in prop::array::uniform6(0.5f32..3.0), turn in prop_oneof![3 => -4.0f32..4.0, 1 => Just(0.0f32)], random: u32) {
        let _rom = install_rom_doubles();
        e.flags = flags;
        // A player without a controller is none; the later bits don't matter to one.
        let bits = match by {
            By::Player => 0x20 | seed as u32 & 0x40,
            By::Race => 0x40 | seed as u32 & 0x80 | if gone { 0x20 } else { 0 },
            By::Nobody => if gone { 0x20 } else { 0 },
        };
        e.flags[0] = flags[0] & !0xE0 | bits;
        if clean {
            e.parts.iter_mut().for_each(|x| x.2 &= 8);
        }
        let mut s = put_controls(seed, cursor, &p, &r, &e, true, pilot, random);
        if by != By::Player {
            wr(&mut s, SEAT + 0xC, 0);
        }
        for (off, x) in [0x22C, 0x74, 0x1AC, 0x230, 0x108, 0x12C].into_iter().zip(x) {
            wf(&mut s, POD + off, x);
        }
        for (off, x) in [(0x130, r.speed), (0x134, 1.0), (0x234, 1.0), (0x1E88, turn)] {
            wf(&mut s, POD + off, x);
        }
        for k in 0..4 {
            wr(&mut s, 0x8011_B1BC + 4 * k, (seed >> (8 + k)) as u32 & 1);
        }
        let after = run("func_8006FB00", misc::func_8006FB00, &s)?;
        let now = |off: u32| rf(&after, POD + off);
        let racing = e.flags[0] & 0xF == 2;
        if by == By::Race && !racing {
            prop_assert_eq!([now(0x18C), now(0x1F0)], [0.0; 2]);
            prop_assert_eq!(now(0x22C), x[0]);
            return Ok(());
        }
        let most = now(0x74) * now(0x22C);
        prop_assert!(now(0x1F0).abs() <= most, "{} {}", now(0x1F0), most);
        if now(0x264) > 0.0 {
            prop_assert_eq!(now(0x18C), 0.0);
        }
        if by == By::Race {
            prop_assert_eq!(now(0x1F0), (turn * now(0x22C)).clamp(-most, most));
        } else if by == By::Nobody {
            prop_assert_eq!([now(0x18C), now(0x1F0)], [0.0; 2]);
        }
    }
}
