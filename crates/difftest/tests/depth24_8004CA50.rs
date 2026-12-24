//! Depths 21 to 24, game::misc: the menu's figures: a scene's set-up
//! (func_8004CA50, func_8002932C, func_80050450), a page that begins
//! (func_800469B4) and a figure each frame
//! (func_80062270). Recompiled C vs Rust with the callees as C, the voices'
//! banks from baserom.z64 (read at test time; nothing ROM-derived is stored in
//! the repository): registers and whole RDRAM (`compare`), and facts asserted
//! beside.

// Tests are named after the functions (func_8004CA50), capitals included.
#![allow(non_snake_case)]

use std::sync::OnceLock;

use difftest::{hw, mq};
use difftest::rom::{baserom, install_rom_doubles};
use difftest::world::{world, Heap, HEAP_8MB};
use difftest::{compare, State};
use game::heap::{CURSORS, HEAP_END, LEVEL};
use game::misc::{self, ENTRIES, FLAG_WORDS, RECORDS};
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

fn half(s: &State, a: u32) -> i16 {
    (word(s, a & !3) >> (16 * (1 - (a >> 1 & 1)))) as i16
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

/// The next `n` random numbers over 2^31.
fn randoms(s: &State, n: usize) -> Vec<f32> {
    let mut w = s.clone();
    w.ctx.gpr[SP] = sext(SP_AT - 0x200);
    (0..n)
        .map(|_| {
            w.run(game::imports::func_80082BE0);
            w.ctx.gpr[V0] as u32 as i32 as f32 / 2_147_483_648.0
        })
        .collect()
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

// ---- a figure ----

const ELMO: u32 = 0x456C_6D6F;
const FIGURE: u32 = 0x8014_5000;
const OTHER: u32 = 0x8014_2000 + 0xC8 * 0x15;
const LIST: u32 = 0x8014_6000;
const ANIMATIONS: u32 = 0x8014_6100;
const MENU_STATE: u32 = 0x8011_8EF8;
const PILOT: u32 = 0x8011_3E67;

#[derive(Clone, Debug)]
struct Figure {
    kind: u32,
    /// `+0xC`; the mood before, the clip before, the last choice.
    none: bool,
    before: u32,
    clip: u32,
    last: u32,
    speed: f32,
    /// Where it is, where it goes, what is there; its angle and the last one's.
    at: [f32; 3],
    to: [f32; 3],
    place: Option<[f32; 2]>,
    angles: [f32; 2],
    animations: u32,
    other: u32,
    menu: u32,
    pilot: u8,
    flags: u32,
}

fn figure() -> BoxedStrategy<Figure> {
    let angle = || prop_oneof![5 => -180.0f32..180.0, 1 => prop::sample::select(vec![5.0f32, -5.0, 85.0, -85.0, 175.0, -175.0, 180.0, 0.0])];
    let at = || prop::array::uniform3(-60.0f32..60.0);
    (
        (prop_oneof![1 => Just(6u32), 2 => Just(3u32), 1 => Just(2u32), 6 => 1u32..13, 1 => 0u32..15], prop::bool::weighted(0.05), prop_oneof![2 => Just(0x13u32), 1 => Just(6u32), 3 => 0u32..67], prop_oneof![2 => Just(1u32), 3 => 0u32..29], 0u32..6),
        (prop_oneof![1 => Just(0.0f32), 1 => -2.0f32..0.0, 3 => 0.0f32..2.0], at(), prop_oneof![3 => at().prop_map(Some), 1 => Just(None)], prop::option::weighted(0.2, (0u32..3).prop_map(|k| k)), [angle(), angle()]),
        (0u32..4, prop_oneof![2 => Just(0x20u32), 2 => Just(0x1Du32), 1 => 0u32..67], prop_oneof![1 => Just(4u32), 1 => Just(7u32), 2 => Just(8u32), 1 => 0u32..12], prop_oneof![1 => Just(2u8), 3 => 0u8..23], prop_oneof![3 => any::<u32>().prop_map(|x| x & !0x8000_0020 | 0x10), 1 => any::<u32>()]),
    )
        .prop_map(|((kind, none, before, clip, last), (speed, at, to, place, angles), (animations, other, menu, pilot, flags))| {
            let to = to.unwrap_or(at);
            Figure { kind, none, before, clip, last, speed, at, to, place: place.map(|k| [if k == 1 { to[0] + 1.0 } else { to[0] }, if k == 2 { to[1] + 1.0 } else { to[1] }]), angles, animations, other, menu, pilot, flags }
        })
        .boxed()
}

/// The clips each kind has: those from one frame to a later one. (For another the
/// game reads past the kind's table, and stops for good if the range is none.)
fn has_clip(kind: u32, clip: u32) -> bool {
    static CLIPS: OnceLock<Vec<Vec<bool>>> = OnceLock::new();
    CLIPS.get_or_init(|| {
        let mut w = state(0, HEAP_8MB.cursor);
        let mut there = |kind: u32, clip: u32| {
            wr(&mut w, FIGURE + 8, kind);
            wr(&mut w, FIGURE + 0x88, clip);
            (w.ctx.gpr[A0], w.ctx.gpr[A1], w.ctx.gpr[A2], w.ctx.gpr[SP]) = (sext(FIGURE), sext(FIGURE + 0x100), sext(FIGURE + 0x104), sext(SP_AT - 0x200));
            w.run(game::imports::func_80063344);
            let [a, b] = [0x100, 0x104].map(|k| rf(&w, FIGURE + k));
            a >= 0.0 && a <= b && b < 1.0e5
        };
        (0..15).map(|kind| (0..29).map(|clip| there(kind, clip)).collect()).collect()
    })[kind as usize][clip as usize]
}

fn put_figure(seed: u64, cursor: u32, c: &Figure, mood: u32, random: u32) -> State {
    let mut s = quiet(seed, cursor, |_| -0.25);
    put_pools(&mut s, seed, &[(ELMO, 22, 0xC8), (TEST, 0, 0x40)]);
    put_random(&mut s, random);
    s.randomise_memory(seed ^ 0xDE4, SP_AT - 0x200, 0x200);
    for (k, o, mood) in [(0, FIGURE, c.before), (1, OTHER, c.other)] {
        s.randomise_memory(seed ^ 0xDE5 ^ k, o, 0xC8);
        let list = LIST + 0x40 * k as u32;
        for (off, v) in [(8, c.kind), (0xC, if c.none && k == 0 { u32::MAX } else { 5 }), (0x14, mood), (0x34, list), (0x88, c.clip), (0xA4, c.last)] {
            wr(&mut s, o + off, v);
        }
        wf(&mut s, o + 0x78, c.speed);
        for i in 0..3 {
            wf(&mut s, o + 0x44 + 4 * i, c.at[i as usize]);
            wf(&mut s, o + 0x50 + 4 * i, c.to[i as usize]);
        }
        wf(&mut s, o + 0x68, c.angles[0]);
        wf(&mut s, o + 0x6C, c.angles[1]);
        for i in 0..4 {
            let a = ANIMATIONS + 0x200 * (4 * k as u32 + i);
            wr(&mut s, list + 4 * i, if i < c.animations { a } else { 0 });
            s.randomise_memory(seed ^ 0xDE6 ^ u64::from(a), a, 0x180);
            wr(&mut s, a + 0x104, 2);
            wr(&mut s, a + 0x11C, a + 0x180);
            for (off, x) in [(0x108, 2.0), (0x10C, 0.5), (0x110, 1.0), (0x114, 0.5), (0x118, 0.25), (0x120, 0.0), (0x124, 0.0), (0x180, 0.0), (0x184, 2.0)] {
                wf(&mut s, a + off, x);
            }
        }
    }
    if let Some(p) = c.place {
        wf(&mut s, 0x800A_4C2C, p[0]);
        wf(&mut s, 0x800A_4C30, p[1]);
    }
    wr(&mut s, MENU_STATE, c.menu);
    wb(&mut s, PILOT, c.pilot);
    wr(&mut s, FLAG_WORDS, c.flags);
    (s.ctx.gpr[A0], s.ctx.gpr[A1]) = (sext(FIGURE), sext(mood));
    s
}

/// The clips a mood can have; none: as it was.
fn clips(c: &Figure, mood: u32, there: bool) -> Vec<u32> {
    let one = |x: u32| vec![x];
    match mood {
        1 => vec![0x1B, 0x1C, 0xF, 0x19, 0x1A],
        2 | 33 => one(0xF),
        3 | 38 => one(0xE),
        4 | 5 => one(0x10),
        6 | 31 => one(0xB),
        7 => one(0x13),
        8 => one(0x14),
        9 => one(0x15),
        10 => one(8),
        11 | 24 | 25 => one(9),
        12 | 26 => one(0xA),
        13 | 35 | 46 | 50 | 54 | 59 | 64 => one(3),
        14 | 55 | 60 | 65 => one(4),
        15 | 17 | 66 => one(5),
        18 => if there { vec![4, 8] } else { vec![3, 6, 7, 4, 8] },
        19 | 36 | 44 | 48 | 52 | 57 | 62 => one(1),
        20 => vec![1, 0xB, 0xC],
        27 | 28 | 37 => one(0xD),
        32 => one(0xC),
        39 | 45 | 49 | 53 | 58 | 63 => one(2),
        16 | 29 | 30 | 34 | 43 | 47 | 51 | 56 | 61 => one(0),
        _ => one(c.clip),
    }
}

// ---- the menu's figures ----

/// A menu's record.
const MENU: u32 = 0x8014_0000;
/// Each figure's nodes and clips, far up in the heap.
const DATA: u32 = 0x8070_0000;
/// The nodes of each figure's model, a list.
const MODELS: u32 = 0x8011_A508;
/// Where a figure goes.
const POINT: u32 = 0x8011_95F0;
const MANY: u32 = 60;

fn figure_at(k: u32) -> u32 {
    0x8014_2000 + 0xC8 * k
}

fn v3(s: &State, a: u32) -> [f32; 3] {
    [0, 4, 8].map(|off| rf(s, a + off))
}

fn put3(s: &mut State, a: u32, v: [f32; 3]) {
    for (k, x) in (0..).zip(v) {
        wf(s, a + 4 * k, x);
    }
}

/// The figure `k`'s nodes (`nodes` of three) and its clip's list.
fn put_model(s: &mut State, seed: u64, k: u32, nodes: u32, clip: f32) {
    let o = figure_at(k);
    let d = DATA + 0x400 * k;
    s.randomise_memory(seed ^ 0x3062 ^ u64::from(k) << 20, d, 0x400);
    let n = |i: u32| d + 0x80 + 0x80 * i;
    let a = d + 0x200;
    wr(s, o + 0x30, d);
    wr(s, o + 0x34, d + 0x40);
    wr(s, MODELS + 4 * k, d);
    for i in 0..3 {
        wr(s, d + 4 * i, if i < nodes { n(i) } else { 0 });
        wr(s, n(i), 0xD065);
        wr(s, n(i) + 0x14, 0);
        for off in 0..12 {
            let x = f32::from((seed.rotate_left(off + 7 * i + k) as i16) / 128) / if off < 9 { 256.0 } else { 1.0 };
            wf(s, n(i) + 0x1C + 4 * off, x);
        }
    }
    for i in 0..4 {
        wr(s, d + 0x40 + 4 * i, if i == 0 { a } else { 0 });
    }
    wr(s, a + 0x104, 2);
    wr(s, a + 0x11C, a + 0x180);
    for (off, x) in [(0xF0, 0.0), (0xF4, 2.0), (0xF8, 2.0), (0x108, 2.0), (0x10C, 0.5), (0x110, 1.0), (0x114, clip), (0x118, 0.25), (0x120, 0.0), (0x124, 0.0), (0x180, 0.0), (0x184, 2.0)] {
        wf(s, a + off, x);
    }
}

/// The moods the figure `k` can come to in the menu's scenes.
fn moods_of(k: u32) -> &'static [u32] {
    match k {
        4 => &[0x43],
        0x13 => &[0x28],
        0x14 => &[0x29],
        0x15 => &[0x1E, 0x1D, 0x23, 0x24, 0x25, 0x26],
        0x16 => &[0x2A],
        0x17..=0x1B => &[0x2E, 0x32, 0x37, 0x3C, 0x41],
        0x1C..=0x1F => &[0, 0x13, 0x14, 0x19, 0x1A, 0x1B, 0x1C],
        0x33..=0x37 => &[0, 3, 4, 5, 8, 0xA, 0xE, 0x10],
        0x38 | 0x39 => &[0, 0x11, 2],
        0x3A => &[0, 0x11],
        _ => &[0],
    }
}

#[derive(Clone, Debug)]
struct Figures {
    /// How many there are.
    many: u32,
    /// The first kind tried for each, which have none, which no model.
    kinds: Vec<u32>,
    none: u64,
    bare: u64,
    nodes: u32,
    dt: f64,
    random: u32,
}

fn figures() -> BoxedStrategy<Figures> {
    let few = || prop_oneof![1 => Just(0u64), 1 => (any::<u64>(), any::<u64>()).prop_map(|(a, b)| a & b)];
    (prop_oneof![5 => Just(MANY), 1 => 0x1Cu32..0x3A], prop::collection::vec(prop_oneof![1 => Just(1u32), 2 => 1u32..13], MANY as usize), few(), few(), 1u32..4, 0.0f64..0.05, any::<u32>())
        .prop_map(|(many, kinds, none, bare, nodes, dt, random)| Figures { many, kinds, none, bare, nodes, dt, random })
        .boxed()
}

/// The menu's figures, each of a kind that has the clips it may play.
fn put_figures(seed: u64, cursor: u32, c: &Figures) -> State {
    let mut s = quiet(seed, cursor, |_| -0.25);
    put_pools(&mut s, seed, &[(ELMO, c.many, 0xC8), (TEST, 0, 0x40)]);
    put_random(&mut s, c.random);
    put_time(&mut s, c.dt);
    s.randomise_memory(seed ^ 0x3063, SP_AT - 0x400, 0x400);
    s.randomise_memory(seed ^ 0x3064, MENU, 0x100);
    s.randomise_memory(seed ^ 0x3065, figure_at(0), 0xC8 * MANY);
    for k in 0..MANY {
        let o = figure_at(k);
        let has = |kind: u32| moods_of(k).iter().all(|&mood| mood_clips(mood, 1).iter().all(|&clip| has_clip(kind, clip)));
        let first = c.kinds[k as usize];
        let kind = (0..12).map(|i| (first - 1 + i) % 12 + 1).find(|&kind| has(kind)).unwrap();
        for (off, v) in [(8, kind), (0xC, if c.none >> k & 1 != 0 { u32::MAX } else { k }), (0x14, seed.rotate_left(k) as u32 % 67), (0x88, 1), (0xA4, 1)] {
            wr(&mut s, o + off, v);
        }
        put_model(&mut s, seed, k, c.nodes, 0.5);
        if c.bare >> k & 1 != 0 {
            wr(&mut s, MODELS + 4 * k, 0);
        }
        let x = |i: u32| f32::from(seed.rotate_right(k + 9 * i) as i16) / 64.0;
        for i in 0..3 {
            wf(&mut s, o + 0x44 + 4 * i, x(i));
            wf(&mut s, o + 0x50 + 4 * i, x(i + 3));
        }
        for (off, x) in [(0x18, 1.0), (0x1C, 2.0), (0x68, x(6) / 4.0), (0x6C, x(7) / 4.0), (0x78, 1.0), (0x94, 1.5), (0xA8, 0.5), (0xAC, 1.0)] {
            wf(&mut s, o + off, x);
        }
    }
    wr(&mut s, 0x8011_8EF8, 8);
    wb(&mut s, 0x8011_3E67, (seed >> 8) as u8 % 23);
    s.ctx.gpr[A0] = sext(MENU);
    s
}

/// The clips a mood may play, for a figure that plays `clip`.
fn mood_clips(mood: u32, clip: u32) -> Vec<u32> {
    let c = Figure { kind: 1, none: false, before: 0, clip, last: 0, speed: 1.0, at: [0.0; 3], to: [0.0; 3], place: None, angles: [0.0; 2], animations: 1, other: 0, menu: 0, pilot: 0, flags: 0 };
    [false, true].iter().flat_map(|&there| clips(&c, mood, there)).collect()
}

/// Whether the figure `k` is there, and has a mood.
fn there(c: &Figures, k: u32) -> bool {
    k < c.many && c.none >> k & 1 == 0
}

/// The figure `k` was put at `at`, to go to `to`, turned as given, in the mood.
fn put_so(s: &State, after: &State, c: &Figures, k: u32, mood: u32, at: [f32; 3], to: [f32; 3], angles: [Option<f32>; 2]) -> Result<(), TestCaseError> {
    let o = figure_at(k);
    if k >= c.many {
        prop_assert!((0..0xC8).step_by(4).all(|off| word(after, o + off) == word(s, o + off)));
        return Ok(());
    }
    // (The kind 2 may go to the height it is at.)
    let to = if word(s, o + 8) == 2 { [to[0], to[1], rf(after, o + 0x58)] } else { to };
    prop_assert_eq!([v3(after, o + 0x44), v3(after, o + 0x50), v3(after, o + 0x5C)], [at, to, at], "{:#X}", k);
    for (off, angle) in [0x68, 0x6C].into_iter().zip(angles) {
        if let Some(angle) = angle {
            let got = rf(after, o + off);
            prop_assert!((got - angle).abs() < 0.01, "{:#X} {:#X} {} {}", k, off, got, angle);
        }
    }
    prop_assert_eq!(word(after, o + 0x14), if there(c, k) { mood } else { word(s, o + 0x14) }, "{:#X}", k);
    Ok(())
}

/// The game's angle of a way, in degrees.
fn degrees(from: [f32; 3], to: [f32; 3]) -> f32 {
    (to[0] - from[0]).atan2(from[1] - to[1]).to_degrees()
}

// ---- func_8002932C: the keepers when a scene begins ----

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    #[test]
    fn func_8002932C(seed: u64, cursor in heap(), c in figures(), one in prop_oneof![1 => Just(0u8), 1 => any::<u8>()]) {
        let _rom = install_rom_doubles();
        let mut s = put_figures(seed, cursor, &c);
        wb(&mut s, MENU + 0x6C, one);
        let after = run("func_8002932C", misc::func_8002932C, &s)?;
        prop_assert_eq!(word(&after, MENU + 0x40), u32::MAX);
        put_so(&s, &after, &c, 0x1C, 0x1B, [0.0; 3], [0.0; 3], [Some(0.0); 2])?;
        let mood = |s: &State, k: u32| word(s, figure_at(k) + 0x14);
        for k in 0..MANY {
            let kind = word(&s, figure_at(k) + 8);
            let want = match k {
                0x1C => continue,
                4 => 0x43,
                0x16 => 0x2A,
                0x17 => 0x2E,
                0x38..=0x3A if c.bare >> k & 1 == 0 => if k == 0x38 + u32::from(one != 0) || kind == 1 { 0 } else { 0x11 },
                _ => mood(&s, k),
            };
            prop_assert_eq!(mood(&after, k), if there(&c, k) { want } else { mood(&s, k) }, "{:#X}", k);
        }
    }
}

// ---- func_80050450: the racers before the menu's camera ----

/// The menu's views: a place, a target, 0x20 bytes.
const VIEWS: u32 = 0x800A_4C00;

/// The point of the menu's racer `k` (func_800513E0's), by the C.
fn point_of(w: &mut State, k: u32) -> [f32; 3] {
    (w.ctx.gpr[A0], w.ctx.gpr[A1], w.ctx.gpr[SP]) = (sext(MENU), sext(k), sext(SP_AT - 0x300));
    w.run(game::imports::func_800513E0);
    v3(w, POINT)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    #[test]
    fn func_80050450(seed: u64, cursor in heap(), c in figures(), view in prop_oneof![3 => 0u32..40, 1 => Just(0x24u32)], players in prop_oneof![5 => 0i8..5, 1 => any::<i8>().prop_map(|x| x.min(0))], kind in 0u32..19) {
        let _rom = install_rom_doubles();
        let mut s = put_figures(seed, cursor, &c);
        wr(&mut s, MENU + 0x34, view);
        wr(&mut s, MENU + 8, kind);
        wb(&mut s, MENU + 0x70, players as u8);
        let after = run("func_80050450", misc::func_80050450, &s)?;
        let mut w = s.clone();
        let target = v3(&s, VIEWS + 0x20 * view + 0xC);
        for k in 0..4 {
            let i = 0x1C + k;
            if i32::from(players) <= k as i32 || i >= c.many {
                prop_assert!((0..0xC8).step_by(4).all(|off| word(&after, figure_at(i) + off) == word(&s, figure_at(i) + off)));
                continue;
            }
            let to = point_of(&mut w, k);
            let at = if c.bare >> i & 1 != 0 {
                [0.0; 3]
            } else {
                (w.ctx.gpr[A0], w.ctx.gpr[A1], w.ctx.gpr[SP]) = (sext(DATA + 0x400 * i), sext(SP_AT - 0x100), sext(SP_AT - 0x300));
                w.run(game::imports::func_80033590);
                v3(&w, SP_AT - 0x100)
            };
            let from = rf(&s, figure_at(i) + 0x68);
            put_so(&s, &after, &c, i, 0x14, at, to, [Some(from), None])?;
            if (to[0] - target[0]).hypot(to[1] - target[1]) < 0.01 {
                // (There is no way to tell.)
                continue;
            }
            // (The game's angles are 0 to 360, or -180 to 180: compared as ways.)
            let [a, b] = [rf(&after, figure_at(i) + 0x6C), degrees(target, to)].map(|x| x.to_radians().sin_cos());
            prop_assert!((a.0 - b.0).abs() < 0.01 && (a.1 - b.1).abs() < 0.01, "{:?} {:?}", a, b);
        }
    }
}

// ---- func_80062270: a figure, each frame ----

/// The sixteen places, 12 bytes each.
const PLACES: u32 = 0x800A_5100;
const CAMERA_AT: u32 = 0x8011_8D90;
const CAMERA_TO: u32 = 0x8011_8E50;

#[derive(Clone, Debug)]
struct Frame {
    c: Figure,
    mood: u32,
    /// How far its clip is from the end, its nodes, the times it waits for.
    clip: f32,
    nodes: u32,
    waits: [f32; 4],
    dt: f64,
    /// Where it goes: one of the places; how far from there it is.
    place: Option<u32>,
    off: [f32; 3],
    level: bool,
    who: u32,
    random: u32,
}

fn frame() -> BoxedStrategy<Frame> {
    let near = prop_oneof![1 => Just([0.0f32; 3]), 1 => prop::array::uniform3(-5.0f32..5.0), 2 => prop::array::uniform3(-90.0f32..90.0)];
    (
        (figure(), prop_oneof![1 => 0u32..70, 4 => prop::sample::select(vec![6u32, 8, 11, 12, 14, 17, 18, 19, 20, 29, 30, 32, 33, 34, 46, 27]), 1 => any::<u32>()]),
        (prop_oneof![1 => Just(0.0f32), 1 => -0.4f32..0.0, 1 => -8.0f32..0.0, 2 => 0.0f32..8.0], prop_oneof![1 => 0u32..3, 3 => Just(3u32)], prop::array::uniform4(prop_oneof![1 => 0.0f32..0.1, 2 => 0.0f32..9.0]), 0.0f64..0.05),
        (prop::option::weighted(0.8, prop_oneof![3 => 0u32..6, 1 => 0u32..16]), near, prop::bool::weighted(0.8), prop_oneof![1 => Just(28u32), 1 => 0u32..60], any::<u32>()),
    )
        .prop_map(|((c, mood), (clip, nodes, waits, dt), (place, off, level, who, random))| Frame { c, mood, clip, nodes, waits, dt, place, off, level, who, random })
        .boxed()
}

/// The moods that can come after one in a frame.
fn after_mood(c: &Figure, mood: u32) -> Vec<u32> {
    let turns: &[u32] = match c.kind {
        1 => &[10],
        2 => &[19, 17],
        3 => &[30, 29, 31],
        _ => &[],
    };
    let mut v = vec![mood];
    v.extend(match mood {
        1 => vec![6],
        3 => vec![2],
        6 => [&[10], turns].concat(),
        7 => vec![8],
        8 => vec![9],
        9 => vec![7],
        10 => vec![11],
        11 | 12 => vec![0, 19],
        13 => vec![14],
        14 => vec![15],
        15 => vec![13],
        17 => vec![18, 0, 19],
        18 => vec![17],
        19 => vec![20, 0, 19],
        20 | 34 => turns.to_vec(),
        25 | 26 => vec![17],
        29 => vec![39, 34],
        30 => vec![34],
        31 | 37 | 38 => vec![32],
        32 => vec![33],
        33 => vec![34],
        35 | 36 | 39 => vec![29],
        _ => vec![],
    });
    v
}

fn put_frame(seed: u64, cursor: u32, t: &Frame) -> State {
    let mut c = t.c.clone();
    let mood = t.mood;
    let fits = |c: &Figure| after_mood(c, mood).iter().all(|&m| [false, true].iter().all(|&there| clips(c, m, there).iter().all(|&clip| has_clip(c.kind, clip)))) && has_clip(c.kind, c.clip);
    if !fits(&c) {
        if c.clip != 12 || !has_clip(c.kind, 12) {
            c.clip = 1;
        }
        c.kind = [c.kind, 1, 2, 3].into_iter().find(|&kind| fits(&Figure { kind, ..c.clone() })).unwrap_or(1);
    }
    c.animations = 1;
    let mut s = put_figure(seed, cursor, &c, mood, t.random);
    wr(&mut s, FIGURE + 0x14, mood);
    put_time(&mut s, t.dt);
    let to = t.place.map_or(c.to, |k| v3(&s, PLACES + 12 * k));
    put3(&mut s, FIGURE + 0x50, to);
    let at = [0, 1, 2].map(|k| to[k] + t.off[k]);
    // Its nodes put it there.
    put_model(&mut s, seed, 0, t.nodes, 0.0);
    let animation = DATA + 0x200;
    for off in [0x30, 0x34] {
        let v = word(&s, figure_at(0) + off);
        wr(&mut s, FIGURE + off, v);
    }
    put3(&mut s, DATA + 0x80 + 0x1C + 36, at);
    wf(&mut s, DATA + 0x100 + 0x1C + 40, 0.0);
    let second = v3(&s, DATA + 0x100 + 0x1C + 36);
    put3(&mut s, FIGURE + 0x38, second);
    if !t.level {
        wf(&mut s, FIGURE + 0x3C, second[1] + 100.0 * t.off[1] / 90.0);
    }
    let bits = word(&s, animation + 0x100) & !(1 << 30);
    wr(&mut s, animation + 0x100, bits | u32::from(!t.level) << 30);
    let mut w = s.clone();
    (w.ctx.gpr[A0], w.ctx.gpr[A1], w.ctx.gpr[A2], w.ctx.gpr[SP]) = (sext(FIGURE), sext(SP_AT - 0x100), sext(SP_AT - 0xFC), sext(SP_AT - 0x200));
    wr(&mut w, SP_AT - 0x100, 0);
    wr(&mut w, SP_AT - 0xFC, 0);
    w.run(game::imports::func_80063344);
    let [first, last] = [0x100, 0xFC].map(|k| rf(&w, SP_AT - k));
    for (off, x) in [(0xF0, first), (0xF4, last), (0xF8, last - first), (0x108, last + 10.0), (0x114, last + t.clip)] {
        wf(&mut s, animation + off, x);
    }
    for (off, x) in [(0x18, t.waits[0]), (0x1C, t.waits[1]), (0xA8, t.waits[2]), (0xAC, t.waits[3]), (0x94, 0.5 + (seed >> 16) as u8 as f32 / 128.0)] {
        wf(&mut s, FIGURE + off, x);
    }
    wr(&mut s, FIGURE + 0xA0, u32::from(t.off == [0.0; 3]));
    if !c.none {
        wr(&mut s, FIGURE + 0xC, t.who);
    }
    put3(&mut s, CAMERA_AT, [12.0, -300.0, 20.0]);
    put3(&mut s, CAMERA_TO, [12.0, -116.0 + (seed >> 8) as u8 as f32, -60.0]);
    wr(&mut s, 0x800A_5B34, 0);
    s.randomise_memory(seed ^ 0x3066, SP_AT - 0x400, 0x400);
    s.ctx.gpr[A0] = sext(FIGURE);
    s
}

fn frame_check(s: &State, t: &Frame) -> Result<State, TestCaseError> {
    let after = run("func_80062270", misc::func_80062270, s)?;
    let o = |s: &State, k: u32| word(s, FIGURE + k);
    let mood = t.mood;
    let kind = o(s, 8);
    let c = Figure { kind, ..t.c.clone() };
    let next = o(&after, 0x14);
    if c.none || kind == 6 {
        // (No new mood takes effect in the end, or it has no clips.)
        prop_assert!(kind == 6 || next == mood);
        return Ok(after);
    }
    prop_assert!(after_mood(&c, mood).contains(&next), "{} {}", mood, next);
    let on = rf(s, FIGURE + 0x18) + t.dt as f32;
    if next != mood {
        prop_assert_eq!(rf(&after, FIGURE + 0x18), 0.0);
    } else if !matches!(mood, 11 | 12 | 17 | 19) {
        prop_assert_eq!(rf(&after, FIGURE + 0x18), on);
    }
    // (The clip's time as it was: nothing plays it on.)
    let over = rf(s, DATA + 0x200 + 0x114) >= rf(s, DATA + 0x200 + 0xF4);
    let then = match mood {
        1 => 6,
        3 => 2,
        7 => 8,
        9 => 7,
        10 => 11,
        13 => 14,
        15 => 13,
        25 | 26 => 17,
        31 | 37 | 38 => 32,
        35 | 36 | 39 => 29,
        18 => 17,
        33 => 34,
        6 if o(s, 0x88) != 12 => 10,
        _ => return Ok(after),
    };
    prop_assert_eq!(next, if over { then } else { mood });
    if mood == 18 && over {
        prop_assert_eq!(o(&after, 0xA8), 0);
        let waits = randoms(s, 1)[0] * 2.0 + 3.0;
        prop_assert!((rf(&after, FIGURE + 0xAC) - waits).abs() < 0.001);
    }
    Ok(after)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(4096))]

    #[test]
    fn func_80062270(seed: u64, cursor in heap(), t in frame()) {
        let _rom = install_rom_doubles();
        let s = put_frame(seed, cursor, &t);
        frame_check(&s, &t)?;
    }
}

/// While it speaks, now and then the kind 28 goes a twentieth nearer to where it is
/// going; no other.
#[test]
fn func_80062270_nearer() {
    let _rom = install_rom_doubles();
    let c = Figure { kind: 2, none: false, before: 0, clip: 1, last: 0, speed: 1.0, at: [0.0; 3], to: [0.0; 3], place: None, angles: [0.0; 2], animations: 1, other: 0, menu: 0, pilot: 0, flags: 0 };
    let base = Frame { c, mood: 17, clip: 0.0, nodes: 1, waits: [0.0, 0.0, 1.0, 9.0], dt: 0.02, place: Some(5), off: [40.0, 20.0, 0.0], level: true, who: 28, random: 0 };
    let mut w = quiet(1, HEAP_8MB.cursor, |_| -0.25);
    w.ctx.gpr[SP] = sext(SP_AT - 0x200);
    let mut found = [None; 2];
    for x in 0u32.. {
        put_random(&mut w, x.wrapping_mul(0x9E37_79B9));
        w.run(game::imports::func_80082BE0);
        let k = usize::from((w.ctx.gpr[V0] as u32 as f64 / 2_147_483_648.0 * 101.0) as u32 != 0);
        found[k].get_or_insert(x.wrapping_mul(0x9E37_79B9));
        if found.iter().all(Option::is_some) {
            break;
        }
    }
    let go = |random: u32, who: u32| {
        let t = Frame { random, who, ..base.clone() };
        let s = put_frame(4, HEAP_8MB.cursor, &t);
        let after = frame_check(&s, &t).unwrap();
        let to = v3(&s, FIGURE + 0x50);
        let at = v3(&after, FIGURE + 0x44);
        [0, 1].map(|k| ((at[k] - to[k]) * 100.0).round() / 100.0)
    };
    let [now, not] = found.map(Option::unwrap);
    assert_eq!([go(now, 28), go(now, 27), go(not, 28)], [[38.0, 19.0], [40.0, 20.0], [40.0, 20.0]]);
}

// ---- func_8004CA50: a menu scene's set-up ----

const FADE: u32 = 0x8011_A240;
const PLAYERS: u32 = 0x8011_3E7C;
const NAME: u32 = 0x8011_3E60;
const CHEATS: u32 = 0x8009_B7D8;
const CAMERAS: u32 = 0x8012_0DF0;
const LISTED: u32 = 0x8071_8000;

#[derive(Clone, Debug)]
struct Scene {
    state: u32,
    before: u32,
    /// `+0x38`, `+0x3C`, `+0x6C`, `+0x70`.
    which: [u32; 2],
    one: u8,
    players: i8,
    /// The players' byte, `[0x800A21B0]`, one of the two names or none.
    seats: u8,
    side: u32,
    name: Option<u32>,
    named: bool,
}

fn scene() -> BoxedStrategy<Scene> {
    (
        (prop_oneof![4 => prop::sample::select(vec![4u32, 7, 7, 18]), 4 => prop::sample::select(vec![8u32, 9, 12, 13, 15, 16, 17]), 1 => 0u32..20, 1 => any::<u32>()], prop_oneof![2 => Just(4u32), 1 => Just(12u32), 1 => Just(13u32), 1 => 0u32..19]),
        ([prop_oneof![2 => Just(3u32), 1 => 0u32..5], prop_oneof![1 => Just(3u32), 2 => 0u32..5]], prop_oneof![1 => Just(0u8), 1 => any::<u8>()], prop_oneof![5 => 0i8..5, 1 => any::<i8>().prop_map(|x| x.min(0))]),
        (prop_oneof![5 => 0u8..6, 1 => any::<u8>()], 0u32..4, prop::option::weighted(0.7, 0u32..2), prop::bool::weighted(0.8)),
    )
        .prop_map(|((state, before), (which, one, players), (seats, side, name, named))| Scene { state, before, which, one, players, seats, side, name, named })
        .boxed()
}

fn put_scene(seed: u64, cursor: u32, c: &Figures, e: &Scene) -> State {
    let mut c = c.clone();
    let shop = e.which[0] == 3 && e.which[1] != 3;
    if shop || e.state == 18 {
        // (The game reads these figures' kinds whether they are there or not.)
        c.many = MANY;
    }
    let mut s = put_figures(seed, cursor, &c);
    for (off, v) in [(8, e.state), (0xC, e.before), (0x38, e.which[0]), (0x3C, e.which[1])] {
        wr(&mut s, MENU + off, v);
    }
    wb(&mut s, MENU + 0x6C, e.one);
    wb(&mut s, MENU + 0x70, e.players as u8);
    wb(&mut s, PLAYERS, e.seats);
    wr(&mut s, 0x800A_21B0, e.side);
    let cheats = word(&s, CHEATS) & !0x4000 | u32::from(e.named) << 14;
    wr(&mut s, CHEATS, cheats);
    if let Some(k) = e.name {
        let v = word(&s, 0x800A_AE4C + 4 * k);
        wr(&mut s, NAME, v ^ 0x55);
    }
    // The entries, the four cameras' records.
    s.randomise_memory(seed ^ 0x3067, LISTED, 0x7C * 64);
    wr(&mut s, ENTRIES, LISTED);
    wr(&mut s, 0x8009_B798, (seed >> 40) as u32 & 31);
    s.randomise_memory(seed ^ 0x3068, CAMERAS, 0x5C0);
    for k in 0..4 {
        let r = CAMERAS + 0x170 * k;
        wr(&mut s, r + 4, (seed >> (44 + 4 * k)) as u32 & 15);
        for (off, x) in [(0x134, 50.0), (0x138, 1.3), (0x13C, 1.0), (0x140, 10.0), (0x144, 900.0), (0x148, 2.0), (0x14C, 1.0), (0x150, 0.5), (0x154, 1.0)] {
            wf(&mut s, r + off, x);
        }
    }
    s.rdram.mem().write_u16(0x8011_4470, 320);
    s.rdram.mem().write_u16(0x8011_4472, 240);
    s.randomise_memory(seed ^ 0x3069, FADE, 0x30);
    s.randomise_memory(seed ^ 0x306A, 0x8011_8D20, 0x220);
    s
}

/// The view the scene is seen from.
fn view_of(s: &State, e: &Scene) -> u32 {
    match (e.state, e.before) {
        (4, _) => (4..0x13).find(|&k| half(s, VIEWS + 0x20 * k + 0x18) == 4).unwrap_or(4),
        (7, _) => match e.side {
            1 => 1,
            2 => 2,
            _ => 1 + u32::from(word(s, MENU + 0x10) == 1),
        },
        (8 | 15, _) => 0x14,
        (9, 12) | (12, 13) | (13, 12) => 0x25,
        (17, _) => 0x1A,
        (18, _) => 0x27,
        _ => 0x24,
    }
}

fn scene_check(s: &State, c: &Figures, e: &Scene) -> Result<State, TestCaseError> {
    let after = run("func_8004CA50", misc::func_8004CA50, s)?;
    // (First of all the players' figures have no mood, there or not.)
    let mut calm = s.clone();
    for k in (0x1C..0x1C + e.players.max(0) as u32).filter(|&k| k < word(s, POOL_LIST + 0x40 + 8)) {
        wr(&mut calm, figure_at(k) + 0x14, 0);
    }
    let s = &calm;
    let c = &Figures { many: word(s, POOL_LIST + 0x40 + 8), ..c.clone() };
    let view = view_of(s, e);
    prop_assert_eq!(word(&after, MENU + 0x34), view);
    let from = VIEWS + 0x20 * view;
    prop_assert_eq!([v3(&after, CAMERA_AT), v3(&after, CAMERA_TO)], [v3(s, from), v3(s, from + 0xC)]);
    prop_assert_eq!(v3(&after, 0x8011_8DA0 + 0x30), v3(s, from));
    // The fade.
    let fade = |k: u32| word(&after, FADE + k);
    let (after_other, begins) = (matches!((e.state, e.before), (12, 13) | (13, 12)), matches!(e.state, 9 | 12 | 13 | 18));
    prop_assert_eq!([fade(4), fade(8)], [u32::from(begins), u32::from(e.state == 9)]);
    prop_assert_eq!(f32::from_bits(fade(0)), if after_other || e.state == 18 { 1.0 } else { 0.0 });
    prop_assert_eq!(fade(0x2C), if e.state == 8 { 7 } else { word(s, FADE + 0x2C) });
    let place = |k: u32| v3(s, PLACES + 12 * k);
    let mood = |k: u32| word(&after, figure_at(k) + 0x14);
    let shop = e.which[0] == 3 && e.which[1] != 3;
    if shop && e.state != 7 {
        let one = v3(&after, figure_at(0x39) + 0x44);
        let other = v3(&after, figure_at(0x17) + 0x44);
        if e.state != 18 {
            prop_assert!((10..13).any(|k| place(k) == one));
            prop_assert_eq!(v3(&after, figure_at(0x38) + 0x44), place(9));
            if there(c, 0x39) {
                prop_assert_eq!(mood(0x39), if word(s, figure_at(0x39) + 8) == 1 { 0 } else { 0x11 });
            }
            prop_assert_ne!(one, other);
        }
        let k = word(&after, MENU + 0x50) >> 24;
        prop_assert!((1..4).contains(&k) && place(9 + k) == other);
        put_so(s, &after, c, 0x16, 0x2A, place(8), place(8), [None; 2])?;
    }
    let players = e.players.max(0) as u32;
    let free = 4u32.saturating_sub(u32::from(e.seats));
    match e.state {
        4 => {
            let mut w = after.clone();
            for k in 0..players {
                let at = [50.0 * k as f32 + double(s, 0x800A_B248) as f32, -569.0, -145.0];
                put_so(s, &after, c, 0x1C + k, 0x14, at, point_of(&mut w, k), [None; 2])?;
            }
            let at = v3(s, 0x800A_4C6C);
            put_so(s, &after, c, 0x15, 0x1E, [at[0], at[1], -125.0], place(5), [None; 2])?;
            for k in 0..free {
                put_so(s, &after, c, 0x34 + k, 0, [0.0; 3], [0.0; 3], [None; 2])?;
            }
            let named = e.named.then_some(e.name).flatten();
            for (k, mood) in [(0x13, 0x28), (0x14, 0x29)] {
                if named == Some(k - 0x13) {
                    let mut at = place(15);
                    at[1] -= if k == 0x14 { 20.0 } else { 0.0 };
                    put_so(s, &after, c, k, mood, at, at, [Some(if k == 0x14 { 192.0 } else { 180.0 }); 2])?;
                } else if named.is_some() || !e.named {
                    prop_assert_eq!(word(&after, figure_at(k) + 0x14), word(s, figure_at(k) + 0x14));
                }
            }
        }
        7 => {
            let (at, m) = if e.before == 4 { (v3(s, from + 0xC), 0x1E) } else { (place(4), 0x1D) };
            let at = if e.before == 4 { [at[0], at[1], -40.0] } else { at };
            put_so(s, &after, c, 0x15, m, at, place(4), [None; 2])?;
            for k in 0..players {
                put_so(s, &after, c, 0x1C + k, 0x13, [-20.0, -100.0, -60.0], [0.0, 0.0, -60.0], [None; 2])?;
            }
            let ring = 256.0 * rf(s, 0x800A_B240);
            for k in 0..free {
                let i = 0x34 + k;
                if i >= c.many {
                    break;
                }
                let at = v3(&after, figure_at(i) + 0x44);
                let (x, y) = (at[0] - 12.0, at[1] + 116.0);
                prop_assert!((x.hypot(y) - ring).abs() < 0.1 && at[2] == -60.0);
                let turn = y.atan2(x).to_degrees().rem_euclid(360.0);
                prop_assert!((turn - (290.0 - 10.0 * k as f32)).abs() < 0.1, "{}", turn);
                prop_assert!(!there(c, i) || mood(i) == 5);
            }
            if !shop {
                let come: Vec<u32> = (0x17..0x1C).filter(|&k| k < c.many && [13, 14].iter().any(|&p| place(p) == v3(&after, figure_at(k) + 0x44))).collect();
                prop_assert!(come.len() == 1 || c.many < 0x1C, "{:?}", come);
                for k in come {
                    prop_assert!(!there(c, k) || mood(k) == [0x2E, 0x32, 0x37, 0x3C, 0x41][k as usize - 0x17]);
                }
            }
        }
        15 => {
            for k in 0..2 {
                let at = [200.0, -300.0 - 200.0 * k as f32, -157.0];
                put_so(s, &after, c, 0x1C + k, 0x14, at, at, [Some(180.0 * (1 - k) as f32); 2])?;
            }
        }
        16 => {
            for k in 0..3 {
                let at = [0.0, [0.0, -150.0, 150.0][k as usize], 0.0];
                put_so(s, &after, c, 0x1C + k, 0x1C, at, at, [Some(-90.0); 2])?;
            }
        }
        17 => put_so(s, &after, c, 0x34, 0x10, [0.0, -1000.0, -157.0], [0.0, -1000.0, -157.0], [Some(0.0); 2])?,
        18 => {
            let one = 0x38 + u32::from(e.one != 0);
            prop_assert_eq!(word(&after, MENU + 0x40), one);
            let kind = |k: u32| word(s, figure_at(k) + 8);
            let [a, b] = [v3(s, 0x800A_5080), v3(s, 0x800A_508C)];
            let at = [0, 1].map(|k| a[k] * 0.6 + b[k] * 0.4);
            let got = v3(&after, figure_at(one) + 0x44);
            prop_assert!((got[0] - at[0]).abs() < 0.01 && (got[1] - at[1]).abs() < 0.01 && got[2] == -60.0);
            if there(c, one) {
                prop_assert_eq!(mood(one), if kind(one) == 1 { 2 } else { 0x11 });
            }
            if kind(one) != 1 {
                prop_assert_eq!(rf(&after, figure_at(one) + 0xAC), 100.0);
            }
            let other = 0x71 - one;
            put_so(s, &after, c, other, if kind(other) == 1 { 0 } else { 0x11 }, place(9), place(9), [None; 2])?;
        }
        _ => {}
    }
    if !matches!(e.state, 4 | 7 | 15 | 16 | 17) {
        for k in 0..players {
            let i = 0x1C + k;
            prop_assert!(i >= c.many || mood(i) == 0);
        }
    }
    if !matches!(e.state, 18) {
        prop_assert_eq!(word(&after, MENU + 0x40), u32::MAX);
    }
    Ok(after)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1536))]

    #[test]
    fn func_8004CA50(seed: u64, cursor in heap(), c in figures(), e in scene()) {
        let _rom = install_rom_doubles();
        let mut s = put_scene(seed, cursor, &c, &e);
        wh(&mut s, WAY, seed as u16);
        scene_check(&s, &c, &e)?;
    }
}

// ---- func_800469B4: a page of the menus begins ----

/// What the C's steps are, one after the other, on a copy.
fn page_model(s: &State, page: u32) -> State {
    let mut w = s.clone();
    let at = |w: &State, off: u32| word(w, MENU + off);
    if at(s, 0x14) & 1 != 0 {
        let (last, loaded) = (at(s, 8), at(s, 0x38));
        w.rdram.mem().write_u16(0x800A_219C, 0);
        for (a, v) in [(MENU + 8, page), (MENU + 0xC, last), (MENU + 0x3C, loaded), (MENU + 0x54, 0), (MENU + 0x58, 0), (0x800A_2198, u32::MAX), (0x800A_4BBC, 1)] {
            wr(&mut w, a, v);
        }
        w.rdram.mem().write_u8(MENU + 0x5C, 1);
        if word(s, 0x800A_4BDC) != 0 || loaded == 3 || last != 3 && page != 3 {
            if page != 0 {
                go(&mut w, game::imports::func_8004BE90, &[MENU]);
                go(&mut w, game::imports::func_8004CA50, &[MENU]);
            }
            for a in [0x8011_A278, 0x8011_A27C, 0x8011_A280] {
                wr(&mut w, a, 0);
            }
            let flags = at(&w, 0x14) | 4;
            wr(&mut w, MENU + 0x14, flags);
        }
    }
    // The voice's flags, the picture's size, by the page now on.
    let set = game::imports::func_8000953C as RecompFn;
    let clear = game::imports::func_8000955C as RecompFn;
    let [page, last, loaded, before] = [8, 0xC, 0x38, 0x3C].map(|off| at(&w, off));
    go(&mut w, if matches!(page, 1 | 2 | 5 | 9 | 12 | 13) { set } else { clear }, &[0, 0x8000_0000]);
    let mode = match page {
        0 | 1 => 0,
        3 => [5, 6, 4].get(loaded as usize).copied().unwrap_or(1),
        4 => {
            if before != 1 {
                go(&mut w, set, &[0, 0x20]);
                go(&mut w, clear, &[0, 1]);
            }
            6
        }
        7 => {
            if before != 0 || last == 3 {
                go(&mut w, set, &[0, 0x20]);
                go(&mut w, set, &[0, 1]);
            }
            5
        }
        8 => 4,
        15 => 2,
        16 => 7,
        _ => 1,
    };
    go(&mut w, game::imports::func_80039EC0, &[mode]);
    wr(&mut w, 0x8011_8EF8, page);
    w
}

fn page_check(s: &State, page: u32) -> Result<State, TestCaseError> {
    let after = run("func_800469B4", misc::func_800469B4, s)?;
    let want = page_model(s, page);
    let differs = after.first_difference(&want, SP_AT - 0x1000..SP_AT);
    prop_assert_eq!(differs.map(|a| (a, word(&after, a), word(&want, a))), None);
    // The name, on the stack.
    let name = match word(&after, MENU + 8) {
        0 => 0x800A_AD20,
        1 => 0x800A_AD28,
        2 => 0x800A_AD30,
        3 => 0x800A_AD44,
        4 => 0x800A_AD50,
        5 => 0x800A_AD5C,
        7 => 0x800A_AD3C,
        8 => 0x800A_AD6C,
        9 => 0x800A_AD80,
        12 => 0x800A_AD90,
        13 => 0x800A_ADA0,
        _ => 0x800A_ADB0u32,
    };
    let byte = |s: &State, a: u32| word(s, a & !3).to_be_bytes()[(a & 3) as usize];
    let long = (0..).position(|k| byte(s, name + k) == 0).unwrap() as u32;
    prop_assert!((0..=long).all(|k| byte(&after, SP_AT - 0x100 + k) == byte(s, name + k)));
    Ok(after)
}

/// What sets the picture's size looks at: the television, the memory, the size it has, the queue it waits for.
fn put_television(s: &mut State, seed: u64, was: u32) {
    s.rdram.mem().write_u16(0x8011_4484, (seed >> 32) as u16 % 14);
    for (a, v) in [(0x8000_0300, 1), (0x8000_0318, 0x80_0000), (0x8009_A2B8, 0), (0x800A_40F0, 7), (0x800A_40F4, was)] {
        wr(s, a, v);
    }
    let q = 0x800D_9C10;
    for (off, v) in [(0, 0x800A_7BB0), (4, 0x800A_7BB0), (8, 4), (0xC, 0), (0x10, 8), (0x14, 0x8014_1300)] {
        wr(s, q + off, v);
    }
    for k in 0..8 {
        wr(s, 0x8014_1300 + 4 * k, 0);
    }
}

/// From which page to which, what is loaded, the switch, whether the menu is on.
type Turn = (u32, u32, u32, u32, bool);

/// Nothing new to be loaded.
fn turn() -> BoxedStrategy<Turn> {
    let any_page = || prop_oneof![8 => 0u32..20, 1 => any::<u32>()];
    let switch = || prop_oneof![1 => Just(0u32), 1 => any::<u32>()];
    prop_oneof![
        3 => (any_page(), prop::sample::select(vec![1u32, 2, 3, 5, 9, 10, 11, 12, 13, 18]), switch()).prop_map(|(last, page, x)| (last, page, 3, x, true)),
        1 => (any_page(), 0u32..5, switch()).prop_map(|(last, loaded, x)| (last, 14, loaded, x, true)),
        1 => (any_page(), 0u32..5, switch()).prop_map(|(last, loaded, x)| (last, 0, loaded, x, true)),
        3 => (any_page(), 0u32..3, 0u32..2).prop_map(|(page, loaded, way)| if way == 0 { (page, 3, loaded, 0, true) } else { (3, page, loaded, 0, true) }),
        2 => (any_page(), any_page(), 0u32..5, switch()).prop_map(|(last, page, loaded, x)| (last, page, loaded, x, false)),
        // (The two whose size sets more flags.)
        2 => (prop::sample::select(vec![4u32, 7]), any_page(), 0u32..5, switch()).prop_map(|(last, page, loaded, x)| (last, page, loaded, x, false)),
    ]
    .boxed()
}

/// The picture's size a page has.
fn size_of(page: u32, loaded: u32) -> u32 {
    match page {
        0 | 1 => 0,
        3 => [5, 6, 4, 1, 1][loaded as usize],
        4 => 6,
        7 => 5,
        8 => 4,
        15 => 2,
        16 => 7,
        _ => 1,
    }
}

/// A menu that may go to another page, the doubles there.
fn put_turn(seed: u64, cursor: u32, c: &Figures, e: Scene, (last, page, loaded, switch, on): Turn, was: Option<u32>, flags: u32) -> State {
    let e = Scene { state: page, before: last, which: [loaded; 2], ..e };
    let mut s = put_scene(seed, cursor, c, &e);
    put_television(&mut s, seed, was.unwrap_or(size_of(if on { page } else { last }, loaded)));
    for (off, v) in [(8, last), (0xC, seed as u32 % 8), (0x38, loaded), (0x3C, (seed >> 8) as u32 % 4), (0x14, flags & !1 | 2 | u32::from(on))] {
        wr(&mut s, MENU + off, v);
    }
    wr(&mut s, 0x800A_4BDC, switch);
    s.randomise_memory(seed ^ 0x69B4, FLAG_WORDS, 8);
    s
}

fn size_before() -> BoxedStrategy<Option<u32>> {
    prop_oneof![1 => Just(None), 1 => (0u32..8).prop_map(Some)].boxed()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    #[test]
    fn func_800469B4(seed: u64, cursor in heap(), c in figures(), e in scene(), t in turn(), was in size_before(), flags: u32) {
        let _rom = install_rom_doubles();
        let _q = mq::install();
        let _c = hw::install_count(vec![seed as u32]);
        let (_i, _) = hw::install_int_mask(0x3F);
        let (last, page, loaded, _, on) = t;
        let mut s = put_turn(seed, cursor, &c, e, t, was, flags);
        // What it sets, something else before.
        for (k, a) in (0..).zip([PAGE_NEXT, SLIDE_WAY, BEGINS]) {
            wr(&mut s, a, seed.rotate_left(17 * k) as u32);
        }
        s.ctx.gpr[A1] = sext(page);
        let after = page_check(&s, page)?;
        let shown = if on { page } else { last };
        prop_assert_eq!([word(&after, 0x8011_8EF8), word(&after, 0x800A_40F4)], [shown, size_of(shown, loaded)]);
    }
}

// ---- func_80028320, func_800509E8, func_80026644: what goes on on a page, until the next one comes ----

const PAGE_NEXT: u32 = 0x800A_2198;
const SLIDE_WAY: u32 = 0x800A_219C;
const SLIDE: u32 = 0x800D_6CC0;
const WAY: u32 = 0x800A_4BC0;
const SWITCH: u32 = 0x800A_4BC4;

fn wh(s: &mut State, a: u32, v: u16) {
    s.rdram.mem().write_u16(a, v);
}

/// One of the C's functions on a copy, with room above for its caller's frame.
fn go(w: &mut State, f: RecompFn, args: &[u32]) -> u32 {
    w.ctx.gpr[SP] = sext(SP_AT - 0x128);
    for (k, &v) in args.iter().enumerate() {
        if k < 4 {
            w.ctx.gpr[A0 + k] = sext(v);
        } else {
            wr(w, SP_AT - 0x128 + 4 * k as u32, v);
        }
    }
    w.run(f);
    w.ctx.gpr[V0] as u32
}

/// The same memory but for the stack.
fn same(after: &State, want: &State) -> Result<(), TestCaseError> {
    let differs = after.first_difference(want, SP_AT - 0x1000..SP_AT + 0x10);
    prop_assert_eq!(differs.map(|a| (a, word(after, a), word(want, a))), None);
    Ok(())
}

/// The page to be next, if there is one.
fn next_page() -> BoxedStrategy<Option<bool>> {
    prop_oneof![4 => Just(Some(true)), 2 => Just(None), 1 => Just(Some(false))].boxed()
}

/// What the camera looks at, or where it is: how far it has to go, and which way.
type Way = ([f32; 3], f32, [f32; 3], f32);

fn way() -> BoxedStrategy<Way> {
    let v = || prop::array::uniform3(-400.0f32..400.0);
    (v(), prop_oneof![2 => Just(0.0f32), 2 => 0.0f32..0.004, 2 => 0.0f32..0.1, 2 => 0.0f32..2.0], v(), prop_oneof![1 => Just(0.0f32), 2 => 0.0f32..900.0]).boxed()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    #[test]
    fn func_80028320(seed: u64, cursor in heap(), c in figures(), e in scene(), t in turn(), was in size_before(), flags: u32,
                     begins in prop_oneof![4 => Just(0u32), 1 => Just(1u32), 1 => any::<u32>()], at in prop_oneof![2 => -320.0f32..100.0, 2 => -5.0f32..30.0, 1 => Just(-300.0f32)],
                     slides in prop_oneof![4 => Just(1u16), 2 => Just(0xFFFFu16), 1 => Just(0u16), 1 => any::<u16>()], end in prop_oneof![3 => Just(20i32), 1 => -400i32..100],
                     next in next_page(), moves in prop_oneof![4 => Just(0u16), 1 => any::<u16>()]) {
        let _rom = install_rom_doubles();
        let _q = mq::install();
        let _c = hw::install_count(vec![seed as u32]);
        let (_i, _) = hw::install_int_mask(0x3F);
        let (last, page, ..) = t;
        let mut s = put_turn(seed, cursor, &c, e, t, was, flags);
        let page = if next == Some(false) { u32::MAX } else { page };
        wf(&mut s, SLIDE, at);
        (wh(&mut s, SLIDE_WAY, slides), wh(&mut s, WAY, moves), wr(&mut s, PAGE_NEXT, if next.is_none() { u32::MAX } else { page }));
        (s.ctx.gpr[A1], s.ctx.gpr[A2]) = (sext(begins), sext(end as u32));
        let after = run("func_80028320", misc::func_80028320, &s)?;
        let mut w = s.clone();
        let mut comes = false;
        if begins != 0 {
            if !matches!(last, 4 | 7) {
                (wf(&mut w, SLIDE, -300.0), wh(&mut w, SLIDE_WAY, 1), wr(&mut w, PAGE_NEXT, u32::MAX));
            }
        } else if slides != 0 {
            let by = 300.0 * rf(&s, TIME + 8) * f32::from(slides as i16);
            let mut x = (f64::from(at) + f64::from(by) * 4.0) as f32;
            let mut there = false;
            if x <= -300.0 {
                (x, there) = (-300.0, true);
            }
            if x >= end as f32 {
                (x, there) = (end as f32, true);
            }
            wf(&mut w, SLIDE, x);
            if there {
                wh(&mut w, SLIDE_WAY, 0);
                comes = word(&s, PAGE_NEXT) != u32::MAX && word(&s, 0x800A_4BDC) == 0 && moves == 0;
            }
        }
        if comes {
            w = page_model(&w, page);
        }
        prop_assert_eq!(after.ctx.gpr[V0], u64::from(comes));
        same(&after, &w)?;
    }

    #[test]
    fn func_800509E8(seed: u64, cursor in heap(), c in figures(), e in scene(), t in turn(), was in size_before(), flags: u32,
                     ways in [way(), way()], (news, next, turns) in (any::<bool>(), next_page(), any::<bool>()), far in prop_oneof![2 => Just(1.0f32), 1 => 1.0f32..4.0],
                     shown in 0u32..2, page8 in prop::bool::weighted(0.3), slides in prop_oneof![3 => Just(0u16), 1 => any::<u16>()]) {
        let _rom = install_rom_doubles();
        let _q = mq::install();
        let _c = hw::install_count(vec![seed as u32]);
        let (_i, _) = hw::install_int_mask(0x3F);
        let (last, page, loaded, switch, on) = t;
        let t = (if page8 && page != 3 && last != 3 { 8 } else { last }, page, loaded, switch, on);
        let mut s = put_turn(seed, cursor, &c, e, t, was, flags);
        s.randomise_memory(seed ^ 0x9E8, 0x8011_8D60, 0x180);
        for (k, (to, left, off, speed)) in ways.into_iter().enumerate() {
            let (speed_at, target, now, begun) = [(0x800A_5264u32, 0x8011_8ED0u32, 0x8011_8E50u32, 0x8011_8E90u32), (0x800A_5260, 0x8011_8E10, 0x8011_8D90, 0x8011_8DD0)][k];
            (put3(&mut s, target, to), wf(&mut s, speed_at, speed));
            let far = if k == 0 { far } else { 1.0 };
            put3(&mut s, now, [0, 1, 2].map(|k| to[k] + off[k] * left * far));
            put3(&mut s, begun, [0, 1, 2].map(|k| to[k] + off[k] * far));
        }
        let point = v3(&s, 0x8011_8ED0);
        put3(&mut s, 0x800A_5268, if news { [point[0], point[1] + 1.0, point[2]] } else { point });
        (wr(&mut s, 0x800A_4BD0, if turns { seed as u32 | 1 } else { 0 }), wr(&mut s, SWITCH, shown * (seed >> 7 | 1) as u32));
        (wh(&mut s, SLIDE_WAY, slides), wr(&mut s, PAGE_NEXT, match next { None => u32::MAX, _ => page }));
        let after = run("func_800509E8", misc::func_800509E8, &s)?;
        let mut w = s.clone();
        let eye = 0x8011_8D90;
        if news {
            put3(&mut w, 0x800A_5268, point);
            let (a, b) = (v3(&s, 0x8011_8E50), v3(&s, eye));
            let d = SP_AT - 0x80;
            put3(&mut w, d, [0, 1, 2].map(|k| a[k] - b[k]));
            w.ctx.gpr[A0] = sext(d);
            go(&mut w, game::imports::func_800153C0, &[d]);
            if w.ctx.fpr[0].fl() > 500.0 {
                go(&mut w, game::imports::func_800154D0, &[d]);
                go(&mut w, game::imports::func_800155EC, &[0x8011_8E50, eye, 500.0f32.to_bits(), d]);
            }
        }
        let first = go(&mut w, game::imports::func_80050C00, &[MENU, 0x800A_5264, 0x8011_8ED0, 0x8011_8E50, 0x8011_8E90, 1.5f32.to_bits()]);
        let second = go(&mut w, game::imports::func_80050C00, &[MENU, 0x800A_5260, 0x8011_8E10, eye, 0x8011_8DD0, 1.0f32.to_bits()]);
        if first != 0 && second != 0 {
            wh(&mut w, WAY, if t.0 == 8 { 0 } else { 5 });
            wb(&mut w, 0x800A_4BF8, 1);
            let mut slides = slides;
            if turns {
                let now = u32::from(word(&s, SWITCH) == 0);
                (wr(&mut w, 0x800A_4BD0, 0), wr(&mut w, SWITCH, now));
                if now == 1 && loaded_and(&s) {
                    slides = 1;
                    wh(&mut w, SLIDE_WAY, 1);
                }
            }
            for k in 0..16 {
                for (to, from) in [(0x8011_8E60, 0x8011_8E20), (0x8011_8DA0, 0x8011_8D60)] {
                    let v = word(&w, from + 4 * k);
                    wr(&mut w, to + 4 * k, v);
                }
            }
            if word(&s, PAGE_NEXT) != u32::MAX && slides == 0 {
                wr(&mut w, SWITCH, 0);
                if switch == 0 {
                    w = page_model(&w, page);
                }
            }
        }
        same(&after, &w)?;
    }
}

/// Whether the panel slides in once its switch is on.
fn loaded_and(s: &State) -> bool {
    word(s, MENU + 0x38) == 1 && word(s, MENU + 0x34) != 3
}

// (func_80026644: a figure walks up to the turning model of a group.)

const WALK_STATE: u32 = 0x800D_6CD0;
const WALK_TIME: u32 = 0x800A_2584;
const WALK_GROUP: u32 = 0x800D_6CD4;
const PRESSED: u32 = 0x800A_4BA4;
/// The eight groups' records, the objects', the nodes in the order drawn (as in depth5_80073CD0.rs).
const GROUPS: u32 = 0x800D_6DD8;
const OBJECTS: u32 = 0x8011_9670;
const DRAWN: u32 = 0x8011_A2A8;
const GROUP_NODES: u32 = 0x8073_0000;

fn put_groups(s: &mut State, seed: u64) {
    s.randomise_memory(seed ^ 0x94D0, GROUP_NODES, 0x80 * 160);
    let node = |k: u32| GROUP_NODES + 0x200 + 0x80 * k;
    let some = |k: u32, far: f32| f32::from(seed.rotate_left(5 * k) as i16) / 32768.0 * far;
    for k in 0..29 {
        let there = seed.rotate_right(k) & 3 != 0;
        wr(s, GROUP_NODES + 4 * k, if there { node(k) } else { 0 });
        wr(s, MODELS + 0xF4 + 4 * k, GROUP_NODES + 4 * k);
        wr(s, node(k), 0x1234);
    }
    for j in 0..19 {
        let q = OBJECTS + 0x18 * j;
        for (off, far) in [(0, 40.0), (4, 40.0), (8, 40.0), (0xC, 180.0), (0x10, 90.0), (0x14, 3.0)] {
            wf(s, q + off, some(j + off, far));
        }
    }
    for k in 0..8 {
        let r = GROUPS + 0x5C * k;
        let first = (seed >> (6 * k)) as u32 % 17;
        (wr(s, r, first), wr(s, r + 4, first + (seed >> (3 * k)) as u32 % 3));
        for (off, far) in [(8, 180.0), (0xC, 180.0), (0x10, 90.0), (0x14, 180.0), (0x18, 90.0)] {
            wf(s, r + off, some(k + off, far));
        }
    }
    for k in 0..151 {
        wr(s, DRAWN + 4 * k, node((k * 7) % 151));
    }
}

/// What the C's steps are, one after the other, on a copy.
fn walk_model(s: &State) -> State {
    use game::imports;
    let mut w = s.clone();
    let turns_to = |w: &mut State, from: u32, at: u32, state: u32| {
        go(w, imports::func_8005058C, &[from, at, 1, 0, 0]);
        wr(w, WALK_STATE, state);
    };
    let dt = rf(s, TIME + 8);
    if word(s, 0x800A_4BBC) != 0 {
        wr(&mut w, 0x800A_4BBC, 0);
        go(&mut w, imports::func_80007A80, &[]);
        wf(&mut w, WALK_TIME, 3.0);
        turns_to(&mut w, 0x800A_50CC, 0x800A_50EC, 0);
        let x = go(&mut w, imports::func_80082BE0, &[]) as i32 as f32 / 2_147_483_648.0 * 8.0;
        wb(&mut w, WALK_GROUP, x as u8);
    }
    let model = word(&w, MENU + 0x40);
    let figure = go(&mut w, imports::func_8003F800, &[ELMO, model]);
    let high = rf(&w, figure + 0xBC) * rf(&w, 0x800A_9D7C);
    let state = word(&w, WALK_STATE);
    if state as i32 >= 2 {
        w.ctx.fpr[12].set_fl(rf(s, 0x800A_9D80));
        go(&mut w, imports::func_80064A88, &[]);
    }
    let left = rf(&w, WALK_TIME);
    if state == 3 && left > 0.0 {
        wf(&mut w, MENU + 0x4C, high - 60.0);
        let to = v3(&w, MENU + 0x44);
        put3(&mut w, CAMERA_TO, to);
        wf(&mut w, WALK_TIME, left - dt);
    }
    let players = word(s, MENU + 0x70).to_be_bytes()[0] as i8;
    let keys: Vec<u32> = (0..i32::from(players).max(0) as u32).map(|p| word(s, PRESSED + 4 * p)).collect();
    for _ in keys.iter().filter(|&k| k & 1 != 0) {
        let model = word(&w, MODELS.wrapping_add(word(&w, MENU + 0x40).wrapping_mul(4)));
        go(&mut w, imports::func_80033878, &[model, 0x800A_516C]);
        go(&mut w, imports::func_80060DE4, &[figure, 0]);
        (wr(&mut w, MENU + 0x40, u32::MAX), wr(&mut w, FADE, 0), wr(&mut w, PAGE_NEXT, 9));
    }
    let light = rf(&w, FADE);
    if light > 0.0 {
        let group = word(&w, WALK_GROUP) >> 24;
        let size = light * rf(s, 0x800A_9D84);
        go(&mut w, imports::func_800494D0, &[MENU, group, size.to_bits()]);
    }
    if word(&w, PAGE_NEXT) == 9 {
        return page_model(&w, 9);
    }
    if keys.iter().any(|&k| k & 3 == 2) {
        (wr(&mut w, PAGE_NEXT, 1), wr(&mut w, 0x800A_4BDC, u32::MAX));
        return w;
    }
    if word(&w, WALK_STATE) == 0 && rf(&w, WALK_TIME) > 0.0 {
        let left = rf(&w, WALK_TIME) - dt;
        wf(&mut w, WALK_TIME, left);
        if left <= 0.0 {
            turns_to(&mut w, 0x800A_50CC, 0x800A_508C, 1);
        }
    }
    let there = |w: &State| half(w, WAY) == 0;
    if there(&w) && word(&w, WALK_STATE) == 1 {
        let place = SP_AT - 0x80;
        let model = word(&w, MODELS + 4 * word(&w, MENU + 0x40));
        go(&mut w, imports::func_80033590, &[model, place]);
        wf(&mut w, place + 8, high - 60.0);
        turns_to(&mut w, CAMERA_AT, place, 2);
        let at = v3(&w, 0x800A_510C);
        put3(&mut w, figure + 0x50, [at[0], -320.0, at[2]]);
        let kind = word(&w, figure + 8);
        go(&mut w, imports::func_80060DE4, &[figure, if kind == 1 { 6 } else { 0x14 }]);
    }
    if there(&w) && word(&w, WALK_STATE) == 2 {
        (wr(&mut w, WALK_STATE, 3), wf(&mut w, WALK_TIME, 5.0));
    }
    if rf(&w, WALK_TIME) <= 0.0 && word(&w, WALK_STATE) == 3 {
        turns_to(&mut w, CAMERA_AT, 0x800A_508C, 4);
    }
    if there(&w) && word(&w, WALK_STATE) == 4 {
        turns_to(&mut w, 0x800A_5080, CAMERA_TO, 5);
    }
    if there(&w) && word(&w, WALK_STATE) == 5 {
        w = page_model(&w, 9);
    }
    w
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(768))]

    #[test]
    fn func_80026644(seed: u64, cursor in heap(), c in figures(), e in scene(), (last, switch, on) in (0u32..20, prop_oneof![1 => Just(0u32), 1 => any::<u32>()], prop::bool::weighted(0.8)), was in size_before(), flags: u32,
                     (k, first) in (0u32..0x3A, 1u32..13), (begins, state, left) in (prop::bool::weighted(0.15), 0u32..7, prop_oneof![2 => 0.0f32..5.0, 1 => Just(0.0f32), 2 => 0.0f32..0.03, 1 => -0.1f32..0.0]),
                     moves in prop_oneof![3 => Just(0u16), 1 => 1u16..6], next in prop_oneof![5 => Just(u32::MAX), 1 => Just(9u32), 1 => 0u32..19],
                     keys in prop::array::uniform4(prop_oneof![6 => Just(0u32), 1 => any::<u32>().prop_map(|x| x & !3), 1 => any::<u32>()]), (light, high, group) in (prop_oneof![1 => Just(0.0f32), 2 => 0.0f32..1.0], 0.0f32..120.0, 0u8..8)) {
        let _rom = install_rom_doubles();
        let _q = mq::install();
        let _c = hw::install_count(vec![seed as u32]);
        let (_i, _) = hw::install_int_mask(0x3F);
        let mut c = c;
        let k = k % c.many;
        (c.none &= !(1 << k), c.bare &= !(1 << k));
        let mut s = put_turn(seed, cursor, &c, e, (last, 9, 3, switch, on), was, flags);
        put_groups(&mut s, seed);
        // (A kind that has the clips it may play here.)
        let plays = |kind: u32| [0, if kind == 1 { 6 } else { 0x14 }].iter().chain(moods_of(k)).all(|&mood| mood_clips(mood, 1).iter().all(|&clip| has_clip(kind, clip)));
        let kind = (0..12).map(|i| (first - 1 + i) % 12 + 1).find(|&kind| plays(kind));
        prop_assume!(kind.is_some());
        for (a, v) in [
            (MENU + 0x40, k),
            (figure_at(k) + 8, kind.unwrap()),
            (figure_at(k) + 0xBC, high.to_bits()),
            (MODELS - 4, 0),
            (0x800A_4BBC, u32::from(begins)),
            (WALK_STATE, state),
            (WALK_TIME, left.to_bits()),
            (PAGE_NEXT, next),
            (FADE, light.to_bits()),
            (0x8009_A2B8, 0),
        ] {
            wr(&mut s, a, v);
        }
        for (p, v) in (0..).zip(keys) {
            wr(&mut s, PRESSED + 4 * p, v);
        }
        (wh(&mut s, WAY, moves), wb(&mut s, WALK_GROUP, group));
        for i in 0..3 {
            let x = |k: u32| f32::from(seed.rotate_left(11 * i + k) as i16) / 100.0;
            (wf(&mut s, CAMERA_AT + 4 * i, x(0)), wf(&mut s, CAMERA_TO + 4 * i, x(7)), wf(&mut s, MENU + 0x44 + 4 * i, x(13)));
        }
        // (The matrix the groups' things start from.)
        for i in 0..16 {
            wf(&mut s, 0x8011_8E20 + 4 * i, f32::from(seed.rotate_left(3 * i + 5) as i16) / 32768.0);
        }
        let after = run("func_80026644", misc::func_80026644, &s)?;
        same(&after, &walk_model(&s))?;
    }
}

// ---- func_80050290: another view of its group ----


/// The view `by` on from `view`, round and round, of the same group; none if it
/// goes nowhere.
fn next_view(s: &State, view: i32, by: i32, wraps: bool) -> Option<i32> {
    let group = |k: i32| half(s, VIEWS + 0x20 * k as u32 + 0x18);
    let mut k = view + by;
    if !wraps && (!(0..40).contains(&k) || group(k) != group(view)) {
        return Some(-1);
    }
    for _ in 0..200 {
        k = if k < 0 { 39 } else if k >= 40 { 0 } else { k };
        if group(k) == group(view) {
            return Some(k);
        }
        k += by;
    }
    None
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1024))]

    #[test]
    fn func_80050290(seed: u64, cursor in heap(), c in figures(), view in 0i32..40, by in prop_oneof![5 => prop_oneof![Just(-1i16), Just(1i16)], 1 => Just(0i16), 1 => -5i16..6], wraps: bool, still in prop::bool::weighted(0.2), shifted in prop::option::weighted(0.4, (0u32..40, 0u32..6)), players in 0u8..5) {
        let _rom = install_rom_doubles();
        let mut s = put_figures(seed, cursor, &c);
        let next = next_view(&s, view, i32::from(by), wraps);
        prop_assume!(next.is_some());
        let next = next.unwrap();
        if let Some((k, i)) = shifted {
            let k = if seed & 2 != 0 && next >= 0 { next as u32 } else { k };
            let x = rf(&s, VIEWS + 0x20 * k + 4 * i);
            wf(&mut s, VIEWS + 0x20 * k + 4 * i, x + 11.0);
        }
        if still && next >= 0 {
            wr(&mut s, VIEWS + 0x20 * next as u32 + 0x1C, 0);
        }
        s.randomise_memory(seed ^ 0x306A, 0x8011_8D20, 0x220);
        s.rdram.mem().write_u16(WAY, 7);
        wr(&mut s, MENU + 0x34, view as u32);
        wb(&mut s, MENU + 0x70, players);
        s.ctx.gpr[A1] = sext((seed >> 32) as u32 & 0xFFFF_0000 | u32::from(by as u16));
        s.ctx.gpr[A2] = if wraps { seed | 1 } else { 0 };
        let after = run("func_80050290", misc::func_80050290, &s)?;
        let entry = |k: i32| [0, 0xC].map(|off| v3(&s, VIEWS + 0x20 * k as u32 + off));
        let moves = next >= 0 && word(&s, VIEWS + 0x20 * next as u32 + 0x1C) != 0 && entry(next) != entry(view);
        prop_assert_eq!(word(&after, MENU + 0x34) as i32, if next < 0 { view } else { next });
        prop_assert_eq!(half(&after, WAY), if moves { 1 } else { 7 });
        let place = |s: &State| v3(s, 0x8011_8DE0 + 0x30).map(f32::to_bits);
        prop_assert_eq!(place(&after), if moves { entry(next)[0].map(f32::to_bits) } else { place(&s) });
        for k in 0..u32::from(players) {
            let i = 0x1C + k;
            if there(&c, i) {
                prop_assert_eq!(word(&after, figure_at(i) + 0x14), if moves { 0x14 } else { word(&s, figure_at(i) + 0x14) });
            }
        }
    }
}

// ---- the pages that choose something: func_80019BB4, func_80021F84, func_80024954, func_8001DDA8, func_80021294, func_80025148 ----

const HELD: u32 = 0x800A_4B94;
const BEGINS: u32 = 0x800A_4BBC;
const KEEPS: u32 = 0x800A_4BDC;
const TRACKS: u32 = 0x800A_21B8;
const SAVED: u32 = 0x8011_3680;
const OWN_PARTS: u32 = 0x8011_A050;

fn byte(s: &State, a: u32) -> u8 {
    word(s, a & !3).to_be_bytes()[(a & 3) as usize]
}

/// What a page that chooses is seen with: the players and what they press, the menu's numbers.
#[derive(Clone, Debug)]
struct Choice {
    seed: u64,
    cursor: u32,
    c: Figures,
    e: Scene,
    was: Option<u32>,
    flags: u32,
    begins: bool,
    players: u32,
    pressed: [u32; 4],
    held: [u32; 4],
    sticks: [[f32; 2]; 4],
    light: f32,
    track: u8,
    circuit: u8,
    pilot: u8,
    cup: bool,
    clock: bool,
    waits: u32,
    texts: u32,
}

fn choice() -> BoxedStrategy<Choice> {
    let keys = || {
        prop::array::uniform4(prop_oneof![
            6 => Just(0u32),
            2 => prop::sample::select(vec![1u32, 2, 0x4000, 0x8000, 0x1_0000, 0x2_0000]),
            2 => any::<u32>().prop_map(|x| x & !3),
            1 => any::<u32>()
        ])
    };
    let stick = || prop_oneof![2 => Just(0.0f32), 2 => -1.0f32..1.0, 1 => -0.15f32..0.15];
    (
        (any::<u64>(), heap(), figures(), scene(), size_before(), any::<u32>()),
        (prop::bool::weighted(0.25), prop_oneof![5 => 1u32..5, 1 => Just(0u32)], keys(), keys(), prop::array::uniform4([stick(), stick()])),
        (prop_oneof![1 => Just(0.0f32), 2 => 0.0f32..1.0, 3 => Just(1.0f32)], 0u8..25, 0u8..4, 0u8..23, any::<bool>(), any::<bool>()),
        (prop_oneof![4 => Just(0u32), 1 => any::<u32>()], prop_oneof![5 => Just(0u32), 1 => 0u32..66]),
    )
        .prop_map(|((seed, cursor, c, e, was, flags), (begins, players, pressed, held, sticks), (light, track, circuit, pilot, cup, clock), (waits, texts))| Choice {
            seed, cursor, c, e, was, flags, begins, players, pressed, held, sticks, light, track, circuit, pilot, cup, clock, waits, texts,
        })
        .boxed()
}

/// The menu with that turn to come.
fn put_choice(c: &Choice, t: Turn) -> State {
    let seed = c.seed;
    let mut s = put_turn(seed, c.cursor, &c.c, c.e.clone(), t, c.was, c.flags);
    put_groups(&mut s, seed);
    // The list of models for the places, one for each track: nodes with a transform and nothing below.
    let nodes = |k: u32| GROUP_NODES + 0x200 + 0x80 * k;
    for k in 0..151 {
        (wr(&mut s, nodes(k), 0x1234), wr(&mut s, nodes(k) + 0x14, 0));
        for i in 0..12 {
            let x = f32::from(seed.rotate_left(5 * i + k) as i16) / 32768.0;
            wf(&mut s, nodes(k) + 0x1C + 4 * i, if i < 9 { x } else { 80.0 * x });
        }
    }
    for k in 0..12 {
        wr(&mut s, GROUP_NODES + 0x100 + 4 * k, nodes(40 + k));
    }
    wr(&mut s, 0x8011_A544, GROUP_NODES + 0x100);
    (wr(&mut s, 0x800A_2190, seed as u32 % 12), wr(&mut s, 0x800A_2194, (seed >> 5) as u32 % 12));
    for k in 0..25 {
        wr(&mut s, 0x8011_A690 + 4 * k, GROUP_NODES + 0x140 + 4 * k);
        wr(&mut s, GROUP_NODES + 0x140 + 4 * k, if seed.rotate_left(k) & 3 != 0 { nodes(60 + k) } else { 0 });
    }
    // The camera: numbers.
    let x = |k: u32, far: f32| f32::from(seed.rotate_left(11 * k + 3) as i16) / 32768.0 * far;
    for k in 0..0x70 {
        wf(&mut s, 0x8011_8D50 + 4 * k, x(k, if k % 4 == 3 { 1.0 } else { 300.0 }));
    }
    for (a, far) in [(0x800D_7388, 700.0), (0x800D_739C, 180.0), (0x800D_73A0, 90.0), (0x800D_70C4, 700.0), (0x800D_70C8, 180.0), (0x800D_70CC, 50.0)] {
        wf(&mut s, a, x(a & 63, far));
    }
    for k in 0..10 {
        wf(&mut s, 0x800D_6DB0 + 4 * k, x(k + 9, 200.0));
    }
    // The parts' models, and how many parts there are.
    for k in 0..10 {
        let list = GROUP_NODES + 0x1C0 + 4 * k;
        (wr(&mut s, 0x8011_A740 + 4 * k, list), wr(&mut s, list, if seed.rotate_right(3 * k) & 3 != 0 { nodes(90 + k) } else { 0 }));
    }
    wr(&mut s, 0x8011_A26C, 7);
    // Which part each view shows.
    for k in 0..0x3C {
        let v = seed.rotate_left(5 * k) as u8;
        wb(&mut s, 0x8011_A204 + k, if v & 7 == 0 { 0xFF } else { v % 35 });
    }
    // A font for each of the four: the characters 0x20..'z', no other table.
    for i in 0..4 {
        let font = 0x8072_0000 + 0x1000 * i;
        (wr(&mut s, 0x800D_6940 + 4 * i, font), wb(&mut s, font + 0x5A, 0x20), wb(&mut s, font + 0x5B, b'z'));
        (wr(&mut s, font + 0x5C, font + 0x100), wr(&mut s, font + 0x60, 0));
        for c in 0..0x60 {
            wh(&mut s, font + 0x102 + 16 * c, (c % 7 + i) as u16);
        }
    }
    s.randomise_memory(seed ^ 0x9BB4, OWN_PARTS, 0x38 * 8);
    for k in 0..8 {
        wb(&mut s, OWN_PARTS + 0x38 * k, seed.rotate_left(7 * k) as u8 % 35);
    }
    // Who holds the records, and when.
    for k in 0..100 {
        let time = if seed.rotate_right(k) & 7 == 0 { 3599.99 } else { 20.0 + x(k, 20.0).abs() * 9.0 };
        wf(&mut s, SAVED + 0xC4 + 4 * k, time);
        wb(&mut s, SAVED + 0x380 + k, seed.rotate_left(k) as u8 % 23);
    }
    for (off, v) in [(0x5D, c.track), (0x5E, c.circuit), (0x5F, seed as u8 % 8), (0x6C, u8::from(c.cup)), (0x6D, u8::from(c.clock)), (0x6E, (seed >> 9) as u8 & 1), (0x6F, (seed >> 10) as u8 & 3), (0x70, c.players as u8), (0x72, c.pilot), (0x73, (seed >> 13) as u8 % 23), (0x74, (seed >> 23) as u8 % 23), (0x75, (seed >> 33) as u8 % 23), (0x8E, 1 + (seed >> 12) as u8 % 5), (0x8F, 1 + (seed >> 15) as u8 % 3), (0x90, 1 + (seed >> 17) as u8 % 3)] {
        wb(&mut s, MENU + off, v);
    }
    (wr(&mut s, MENU + 0x64, (seed >> 20) as u32 & 1), wr(&mut s, MENU + 0x68, ((seed >> 21) as u32 % 22).wrapping_sub(1)));
    // What was on the stack: numbers (a view that isn't one of the camera's is wherever they say).
    for k in 0..0x100 {
        wf(&mut s, SP_AT - 0x400 + 4 * k, x(k, 50.0));
    }
    for p in 0..4 {
        let k = p as usize;
        (wr(&mut s, PRESSED + 4 * p, c.pressed[k]), wr(&mut s, HELD + 4 * p, c.held[k]));
        (wf(&mut s, 0x800D_7720 + 4 * p, c.sticks[k][0]), wf(&mut s, 0x800D_7730 + 4 * p, c.sticks[k][1]));
    }
    for (a, v) in [
        (BEGINS, u32::from(c.begins)),
        (FADE, c.light.to_bits()),
        (FADE + 0x28, (seed >> 25) as u32 % 4),
        (FADE + 0x2C, 1 + (seed >> 27) as u32 % 7),
        (FADE + 0x30, (seed >> 30) as u32 % 7),
        (FADE + 0x34, if seed >> 33 & 3 == 0 { u32::MAX } else { (seed >> 30) as u32 % 7 }),
        (0x8011_9658, c.waits),
        (0x800A_4970, c.texts),
        (WALK_STATE, 0),
        (0x8009_A2B8, 0),
        (0x800A_4BF0, x(1, 1.0).abs().to_bits()),
        (0x800A_4B50, x(2, 9.0).abs().to_bits()),
    ] {
        wr(&mut s, a, v);
    }
    wh(&mut s, WAY, if seed >> 35 & 3 == 0 { (seed >> 37) as u16 % 6 } else { 0 });
    s
}

/// The doubles of these pages.
fn doubles(seed: u64) -> impl Sized {
    (install_rom_doubles(), mq::install(), hw::install_count(vec![seed as u32]), hw::install_int_mask(0x3F))
}

/// The page after: another if there was a turn.
fn page_now(s: &State) -> u32 {
    word(s, MENU + 8)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(768))]

    /// The notices before the title.
    #[test]
    fn func_80019BB4(c in choice(), last in 0u32..20, (page, on) in (prop_oneof![2 => Just(14u32), 1 => Just(0u32)], any::<bool>()), number in prop_oneof![6 => 0u8..3, 1 => any::<u8>()], keeps in prop_oneof![2 => Just(0u32), 1 => Just(1u32), 1 => Just(u32::MAX)],
                     (left, light, ends, waits) in (prop_oneof![1 => Just(0.0f32), 2 => 0.0f32..0.05, 2 => 0.0f32..3.0], prop_oneof![1 => Just(255.0f32), 2 => 0.0f32..13.0, 1 => 0.0f32..255.0], prop::bool::weighted(0.6), prop_oneof![2 => Just(0u32), 1 => any::<u32>()]),
                     (tv, room, plugged) in (prop::bool::weighted(0.9), any::<bool>(), any::<bool>())) {
        let _d = doubles(c.seed);
        let mut s = put_choice(&c, (last, page, 3, 0, on));
        for (a, v) in [(0x800A_2378, left.to_bits()), (0x800A_237C, light.to_bits()), (0x800A_2384, waits), (KEEPS, keeps), (PAGE_NEXT, page), (0x8000_0300, u32::from(tv)), (0x8000_0318, if room { 0x80_0000 } else { 0x40_0000 })] {
            wr(&mut s, a, v);
        }
        (wb(&mut s, 0x800A_2374, number), wb(&mut s, 0x800A_2380, u8::from(ends)));
        let settings = word(&s, 0x800D_697C) & !0x1000 | u32::from(plugged) << 12;
        wr(&mut s, 0x800D_697C, settings);
        let there = go(&mut s.clone(), game::imports::func_8002E8D4, &[0]) != 0;
        let after = run("func_80019BB4", misc::func_80019BB4, &s)?;
        let number = number.wrapping_add(u8::from(c.begins && tv));
        prop_assert_eq!(byte(&after, 0x800A_2374), number);
        let light = if c.begins { 255.0 } else { light };
        let goes = tv && !plugged && there && number == 2 && !(keeps == 1 && !ends);
        let comes = goes && light - 255.0 * rf(&s, TIME + 8) < 0.0 && ends;
        prop_assert_eq!(page_now(&after), if comes && on { page } else { last });
    }

    /// A part to be bought: which one.
    #[test]
    fn func_80021F84(c in choice(), last in 0u32..20, (loaded, on) in (0u32..3, prop::bool::weighted(0.8)), again in prop::bool::weighted(0.2), chosen in 0u32..8, (since, new, droids, news) in (0u32..3, prop::bool::weighted(0.3), 0u8..6, any::<bool>())) {
        let _d = doubles(c.seed);
        let mut s = put_choice(&c, (last, 3, loaded, 0, on));
        for (a, v) in [(0x800A_2550, u32::from(again)), (0x800A_4BE8, chosen), (0x800A_254C, since), (0x800A_2180, u32::from(new)), (0x800A_2184, u32::from(news))] {
            wr(&mut s, a, v);
        }
        wb(&mut s, PLAYERS, droids);
        let after = run("func_80021F84", misc::func_80021F84, &s)?;
        let keys = c.pressed[(byte(&s, MENU + 0x6F)) as usize];
        let mut part = if again && !c.begins { 0 } else { chosen };
        if keys & 2 == 0 {
            for (bit, may, by) in [(0x1_0000, 1..8, -1), (0x2_0000, 0..7, 1), (0x4000, 2..8, -2), (0x8000, 0..6, 2)] {
                if keys & bit != 0 && may.contains(&part) {
                    part = part.wrapping_add_signed(by);
                }
            }
        }
        prop_assert_eq!(word(&after, 0x800A_4BE8), part);
        prop_assert_eq!(page_now(&after), if keys & 2 != 0 && on { 3 } else { last });
        let taken = keys & 3 == 1 && !(part == 7 && droids == 4);
        prop_assert_eq!(word(&after, KEEPS), if taken { u32::MAX } else { word(&s, KEEPS) });
    }

    /// A circuit and a track.
    #[test]
    fn func_80024954(c in choice(), last in 0u32..20, from in prop_oneof![1 => Just(9u32), 1 => Just(12u32), 1 => 0u32..20], on in prop::bool::weighted(0.8), ends in prop::bool::weighted(0.1), shown in prop_oneof![4 => Just(true), 1 => Just(false)], whole in prop::bool::weighted(0.8)) {
        let _d = doubles(c.seed);
        let taken = c.pressed[0] & 1 != 0;
        let mut s = put_choice(&c, (last, if taken { 13 } else { 9 }, 3, 0, on));
        (wr(&mut s, MENU + 0xC, from), wr(&mut s, 0x800A_256C, u32::from(ends)));
        wb(&mut s, 0x800D_73E4, c.track % 8);
        wb(&mut s, 0x800D_73E5, if shown { c.circuit } else { (c.seed >> 40) as u8 & 3 });
        if !whole {
            for k in 0..25 {
                wr(&mut s, TRACKS + 12 * k + 4 * (c.seed as u32 >> k & 1), u32::MAX);
            }
        }
        wr(&mut s, FADE + 0x30, c.seed as u32);
        let after = run("func_80024954", misc::func_80024954, &s)?;
        let may = c.begins || !ends;
        let page = match c.pressed[0] & 3 {
            _ if c.waits != 0 || !may => None,
            // (Not while the row slides on: func_80064B44 takes the two buttons away then.)
            _ if word(&after, 0x8011_A250) | word(&after, 0x8011_A254) != 0 => None,
            0 => None,
            2 => Some(9),
            _ => Some(13),
        };
        prop_assert_eq!(page_now(&after), page.filter(|_| on).unwrap_or(last));
        if !c.begins && page.is_none() {
            let mut circuit = u32::from(c.circuit);
            // (The circuit shown may have become this one just now.)
            if may && u32::from(byte(&after, 0x800D_73E5)) == circuit {
                if c.pressed[0] & 0x8000 != 0 && circuit < word(&s, FADE + 0x28) {
                    circuit += 1;
                }
                if c.pressed[0] & 0x4000 != 0 && circuit > 0 {
                    circuit -= 1;
                }
            }
            prop_assert_eq!(u32::from(byte(&after, MENU + 0x5E)), circuit);
        }
    }

    /// The main menu.
    #[test]
    fn func_8001DDA8(c in choice(), last in 0u32..20, from in prop_oneof![1 => Just(13u32), 1 => 0u32..20], (many, lines) in (1u8..9, any::<u64>()), on in prop::bool::weighted(0.8), (droids, name) in (0u8..6, prop::option::of(0u32..2))) {
        let _d = doubles(c.seed);
        // (Which page is next is seen only later: the pictures' size is whatever it was.)
        let mut s = put_choice(&c, (last, 9, 3, 0, on));
        (wr(&mut s, MENU + 0xC, from), wb(&mut s, 0x800A_251C, many), wb(&mut s, PLAYERS, droids));
        for k in 0..12 {
            wb(&mut s, 0x800D_70B8 + k, (lines >> (4 * k)) as u8 & 7);
        }
        wb(&mut s, MENU + 0x5F, (c.seed >> 41) as u8 % many);
        if name == Some(1) {
            for k in 0..4 {
                let v = word(&s, 0x800A_8D44 + 4 * k);
                wr(&mut s, 0x8011_3E60 + 4 * k, v);
            }
        }
        let after = run("func_8001DDA8", misc::func_8001DDA8, &s)?;
        prop_assert!(page_now(&after) == last || word(&after, BEGINS) != 0);
        if c.begins {
            let mut want = vec![0u8];
            want.extend((c.players == 1).then_some(1));
            if c.cup {
                want.extend([2, 3, 4]);
                want.extend((droids < 4).then_some(5));
            }
            want.extend([6, 7]);
            prop_assert_eq!(usize::from(byte(&after, 0x800A_251C)), want.len());
            want.resize(12, 0xFF);
            prop_assert_eq!((0..12).map(|k| byte(&after, 0x800D_70B8 + k)).collect::<Vec<_>>(), want);
        } else if c.pressed.iter().take(c.players as usize).all(|&k| k & 3 == 0) {
            // The line chosen, round and round.
            let mut line = i32::from(byte(&s, MENU + 0x5F));
            for p in 0..c.players as usize {
                if c.held[p] & 0x100 == 0 {
                    if c.pressed[p] & 0x8000 != 0 {
                        line = (line + 1) % i32::from(many);
                    }
                    if c.pressed[p] & 0x4000 != 0 {
                        line = (line - 1).rem_euclid(i32::from(many));
                    }
                }
            }
            prop_assert_eq!(i32::from(byte(&after, MENU + 0x5F)), line);
            prop_assert_eq!(page_now(&after), last);
        }
    }

    /// A pod from near. (Views 0x14 to 0x1E: for another func_8002AFFC takes what is on the stack for a place, once in ten
    /// thousand cases no number.)
    #[test]
    fn func_80021294(c in choice(), last in 0u32..20, (loaded, on) in (0u32..3, prop::bool::weighted(0.8)), view in 0x14u32..0x1F, (still, itself, again) in (prop_oneof![1 => Just(5.0f32), 2 => 0.0f32..5.0], any::<bool>(), prop::bool::weighted(0.1)), droids in 0u8..6, buttons in prop::array::uniform4(prop_oneof![1 => Just(0u32), 1 => prop::sample::select(vec![4u32, 8, 0x10, 0x20]), 1 => any::<u32>()])) {
        let _d = doubles(c.seed);
        let mut s = put_choice(&c, (last, 3, loaded, 0, on));
        for (a, v) in [(MENU + 0x34, view), (0x800A_4BF4, still.to_bits()), (0x800A_2544, u32::from(itself)), (0x800A_2540, u32::from(again))] {
            wr(&mut s, a, v);
        }
        // (The camera level, or no distance from a point below the floor: the C divides by 0 and comes to no number.)
        for (a, least) in [(0x800D_7388, 100.0), (0x800D_73A0, 0.5)] {
            if rf(&s, a) == 0.0 {
                wf(&mut s, a, least);
            }
        }
        wb(&mut s, PLAYERS, droids);
        for (p, v) in (0..).zip(buttons) {
            wr(&mut s, HELD + 4 * p, v);
        }
        let after = run("func_80021294", misc::func_80021294, &s)?;
        let leaves = c.pressed.iter().take(c.players as usize).any(|&k| k & 3 != 0);
        prop_assert_eq!(page_now(&after), if leaves && on { 3 } else { last });
        let far = rf(&after, 0x800D_7388);
        prop_assert!(far.is_finite());
    }

    /// What a race is like.
    #[test]
    fn func_80025148(c in choice(), last in 0u32..20, from in prop_oneof![1 => Just(12u32), 1 => 0u32..20], on in prop::bool::weighted(0.8), ends in prop::bool::weighted(0.1), whole in prop::bool::weighted(0.8), (many, lines, line) in (0u8..8, any::<u64>(), 0u32..8),
                     (racers, two) in (prop::sample::select(vec![0u8, 2, 4, 8, 12]), prop::sample::select(vec![0u8, 2, 4, 6]))) {
        let _d = doubles(c.seed);
        let mut s = put_choice(&c, (last, 12, 3, 0, on));
        let line = if many > 0 { line % u32::from(many) } else { 0 };
        for (a, v) in [(MENU + 0xC, from), (0x800A_2570, line), (0x800A_2574, u32::from(ends))] {
            wr(&mut s, a, v);
        }
        for (a, v) in [(0x800A_2578, racers), (0x800A_257C, two), (0x800A_2580, many)] {
            wb(&mut s, a, v);
        }
        for k in 0..12 {
            let v = (lines >> (4 * k)) as u8 & 15;
            wb(&mut s, 0x800D_73E8 + k, if v > 8 { v & 7 } else { v });
        }
        for k in 0..16 {
            wh(&mut s, MENU + 0x8A + 8 + 2 * k, (c.seed.rotate_left(3 * k) as u16) % 20000);
        }
        (wb(&mut s, MENU + 0x8E, 1 + (c.seed >> 12) as u8 % 5), wb(&mut s, MENU + 0x8F, 1 + (c.seed >> 15) as u8 % 3), wb(&mut s, MENU + 0x90, 1 + (c.seed >> 17) as u8 % 3));
        // (The number at `+0x68`, one more or less than there are now and then.)
        match c.seed >> 44 & 15 {
            0 => wr(&mut s, MENU + 0x68, (-2i32) as u32),
            1 => wr(&mut s, MENU + 0x68, 0x15),
            2 => wr(&mut s, MENU + 0x68, 0x14),
            _ => {}
        }
        if !whole {
            wr(&mut s, TRACKS + 12 * u32::from(c.track) + 4 * (c.seed as u32 & 1), u32::MAX);
        }
        let after = run("func_80025148", misc::func_80025148, &s)?;
        let keys = c.pressed[0];
        // (A page that has just been left for another has its light anew.)
        let may = (c.begins || !ends) && (rf(&after, FADE) >= 1.0 || page_now(&after) != last);
        let takes = may && c.waits == 0 && keys & 1 != 0;
        let back = may && c.waits == 0 && keys & 3 == 2;
        prop_assert_eq!(page_now(&after), if back && on { 12 } else { last });
        let racers = if racers == 0 { 12 } else { racers };
        let two = if two == 0 { 2 } else { two };
        if takes {
            let want = if c.cup { 12 } else if c.clock { 1 } else if c.players >= 2 { two } else if word(&s, MENU + 0x64) != 0 && racers == 2 { 1 } else { racers };
            prop_assert_eq!((byte(&after, MENU + 0x71), word(&after, 0x800A_2574)), (want, 1));
        } else if !back && !c.begins && may && many > 0 {
            let mut line = line as i32;
            if many > 1 {
                line += i32::from(keys & 0x8000 != 0) - i32::from(keys & 0x4000 != 0);
                line = line.rem_euclid(i32::from(many));
            }
            prop_assert_eq!(word(&after, 0x800A_2570), line as u32);
            let what = byte(&s, 0x800D_73E8 + line as u32);
            let by = i32::from(keys & 0x2_0000 != 0) - i32::from(keys & 0x1_0000 != 0);
            for (this, off, most) in [(2, 0x8E, 5), (4, 0x8F, 3), (1, 0x90, 3)] {
                let was = i32::from(byte(&s, MENU + off));
                let want = if what == this { (was - 1 + by).rem_euclid(most) + 1 } else { was };
                prop_assert_eq!(i32::from(byte(&after, MENU + off)), want);
            }
            if what == 3 && by != 0 {
                let (at, of, was): (u32, &[u8], u8) = if c.players >= 2 { (0x800A_257C, &[2, 4, 6], two) } else { (0x800A_2578, &[2, 4, 8, 12], racers) };
                let k = of.iter().position(|&v| v == was).unwrap() as i32;
                prop_assert_eq!(byte(&after, at), of[(k + by).rem_euclid(of.len() as i32) as usize]);
            }
        }
    }
}

// ---- func_80020030: the hangar ----

const POD_NODES: u32 = 0x8074_0000;
const POD_LISTS: u32 = 0x8075_0000;
const POD_LIST: u32 = 0x8073_F000;
const WORK_PLACES: u32 = 0x800D_7170;
/// The places in a pod's list that have nodes: its parts, then three meshes.
const POD_PARTS: [u32; 28] = [
    0, 4, 8, 0xC, 0x10, 0x14, 0x18, 0x1C, 0x20, 0x24, 0x28, 0x2C, 0x30, 0x34, 0x70, 0x74, 0xA8, 0xAC, 0xEC, 0xF8, 0xFC, 0x100, 0x128, 0x12C, 0x130, 0x44, 0x7C, 0xB4,
];

fn pod_part(k: u32) -> u32 {
    POD_NODES + 0x400 * k
}

/// The node `k` with a child that has a material (`kind` above 0) with a texture and a colour (above 1), a display list of triangles and their vertices.
fn put_part(s: &mut State, seed: u64, k: u32, ty: u32, kind: u32) {
    let n = pod_part(k);
    let (child, mat, texture, colour, list) = (n + 0x100, n + 0x140, n + 0x180, n + 0x200, POD_LISTS + 0x400 * k);
    let x = |i: u32| f32::from(seed.rotate_left(5 * i + 3 * k) as i16) / 32768.0;
    for i in 0..12 {
        wf(s, n + 0x1C + 4 * i, if i % 4 == 0 { 1.0 } else { 0.3 * x(i) } * if i < 9 { 1.0 } else { 90.0 });
    }
    for i in 0..6 {
        wf(s, child + 8 + 4 * i, 20.0 * x(i + 12));
    }
    for i in 0..64 {
        wh(s, list + 0x100 + 2 * i, seed.rotate_left(3 * i + 7 * k) as u16 as i16 as u16 & 0x7F);
    }
    for (a, v) in [
        (n, ty),
        (n + 4, seed as u32 | 3),
        (n + 0x14, 1),
        (n + 0x18, n + 0x80),
        (n + 0x80, child),
        (child, if kind > 0 { mat } else { 0 }),
        (child + 0x30, list),
        (child + 0x34, list + 0x100),
        (child + 0x38, 8),
        (mat + 8, if kind > 1 { texture } else { 0 }),
        (mat + 0xC, if kind > 1 { colour } else { 0 }),
    ] {
        wr(s, a, v);
    }
    // Eight vertices, four triangles.
    let words = [0x0100_8010, list + 0x100, 0x0500_0204, 0, 0x0600_0406, 0x0008_0A0C, 0x0500_0C0E, 0, 0xDF00_0000, 0];
    for (i, v) in (0..).zip(words) {
        wr(s, list + 4 * i, v);
    }
}

/// A pod with its meshes, the droids about it, the lamps.
fn put_hangar(s: &mut State, seed: u64) {
    s.randomise_memory(seed ^ 0x3072, POD_LIST, 0x200);
    s.randomise_memory(seed ^ 0x3073, POD_NODES, 0x400 * 28);
    s.randomise_memory(seed ^ 0x3074, POD_LISTS, 0x400 * 28);
    for (k, off) in (0..).zip(POD_PARTS) {
        put_part(s, seed, k, 0x3064, (k + seed as u32 % 3) % 3);
        // (A cable needs both its ends: the engines and the parts beside them.)
        let there = [0, 4, 8, 0xC, 0x10, 0x14, 0x44, 0x7C, 0xB4].contains(&off) || seed.rotate_right(k) & 7 != 0;
        wr(s, POD_LIST + off, if there { pod_part(k) } else { 0 });
    }
    // The whole has the meshes below it.
    (wr(s, pod_part(0), 0x5064), wr(s, pod_part(0) + 0x14, 3));
    for i in 0..3 {
        wr(s, pod_part(0) + 0x80 + 4 * i, pod_part(25 + i));
    }
    wr(s, POD_LIST + 0xF0, (seed >> 7) as u32 % 23);
    for k in 0..4 {
        wr(s, MODELS + 0x3C + 4 * k, if k == 0 || seed.rotate_left(k) & 3 != 0 { POD_LIST } else { 0 });
    }
    // The lamps' and shadows' nodes, one list each.
    for k in 0..4 {
        for (j, off) in (0..).zip([0x174, 0x164, 0x2C]) {
            let slot = POD_LIST + 0x200 + 0x10 * k + 4 * j;
            let there = seed.rotate_right(4 * k + j) & 3 != 0;
            wr(s, slot, if there { pod_part(28 + 3 * k + j) } else { 0 });
            put_part(s, seed, 28 + 3 * k + j, 0x3064, (k + j) % 3);
            wr(s, MODELS + off + 4 * k, slot);
        }
    }
    // Where the droids' points were: on the pod itself.
    for k in 0..4 {
        (wr(s, 0x800D_7178 + 0x28 * k, pod_part(1 + k)), wr(s, 0x800D_717C + 0x28 * k, 0));
        for i in 0..3 {
            wf(s, 0x800D_7218 + 0xC * k + 4 * i, f32::from(seed.rotate_left(k + 5 * i) as i8));
            wf(s, 0x800D_7248 + 0xC * k + 4 * i, f32::from(seed.rotate_right(k + 5 * i) as i8) / 128.0);
        }
        wh(s, WORK_PLACES + 2 * k, ((seed >> 40) as u32 + k) as u16 % 4);
    }
    s.randomise_memory(seed ^ 0x3075, 0x8012_0D80, 0x60);
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// The page and the shop's, when it begins and later.
    #[test]
    fn func_80020030(mut c in choice(), page in prop_oneof![4 => Just(3u32), 3 => Just(8u32), 1 => 0u32..20], (loaded, on) in (0u32..3, prop::bool::weighted(0.8)), first in prop::bool::weighted(0.1), begins in any::<bool>(), (kind, side) in (0u32..3, 0u32..3), view in 0x14u32..0x1F,
                     droids in 0u8..5, engines in prop::array::uniform2(prop::bool::weighted(0.8)), (welder, mood, light, engine) in (prop::option::of(0u32..4), 0xCu32..0x10, 0.0f32..2.0, 1u32..4), again in prop::bool::weighted(0.2)) {
        let _d = doubles(c.seed);
        c.begins = begins;
        (c.c.none, c.c.bare, c.c.many) = (0, 0, MANY);
        let mut s = put_choice(&c, (page, 3, loaded, 0, on));
        put_hangar(&mut s, c.seed);
        // (Its views look at both engines on the page 8.)
        let engines = engines.map(|there| there || page == 8);
        for (off, there) in [4, 8].into_iter().zip(engines) {
            if !there {
                // (Without an engine no cable either.)
                for off in [off, 0x28, 0x2C, 0x30, 0x34] {
                    wr(&mut s, POD_LIST + off, 0);
                }
            }
            // (Which part it is: kept from when the page began, anything before.)
            wr(&mut s, 0x800A_2190 + off - 4, if begins { c.seed.rotate_left(off) as u32 % 7 } else if there { off / 4 } else { 5 });
        }
        wb(&mut s, MENU + 0x60, u8::from(!first));
        wb(&mut s, PLAYERS, droids);
        for (a, v) in [(MENU + 0x10, kind), (MENU + 0x34, view), (0x800A_21B0, side), (0x800A_2538, welder.map_or(u32::MAX, |k| 0x34 + k)), (0x800A_253C, light.to_bits()), (0x800A_2534, engine), (0x800A_4BF4, 1.0f32.to_bits()), (0x800A_2544, 0), (0x800A_2540, u32::from(again)), (0x800A_2550, u32::from(again)), (0x800A_4BE8, 3), (0x800A_254C, 1), (0x800A_2180, 0), (0x800A_2184, 0)] {
            wr(&mut s, a, v);
        }
        if let Some(k) = welder {
            wr(&mut s, figure_at(0x34 + k) + 0x14, mood);
        }
        let after = run("func_80020030", misc::func_80020030, &s)?;
        if first || !matches!(page, 3 | 8) {
            if first {
                wb(&mut s, MENU + 0x60, 1);
            }
            return same(&after, &s);
        }
        prop_assert_eq!(byte(&after, MENU + 0x60), 1);
        let places: Vec<i16> = (0..4).map(|k| half(&after, WORK_PLACES + 2 * k)).collect();
        if begins && word(&s, MENU + 0x3C) != 2 {
            // Each place once; the droids in the moods for them.
            let mut each = places.clone();
            each.sort_unstable();
            prop_assert_eq!(each, vec![0, 1, 2, 3]);
            for k in 0..u32::from(droids) {
                let mood = if places[k as usize] == 0 { 0xE } else { 8 };
                prop_assert_eq!(word(&after, figure_at(0x34 + k) + 0x14), mood);
            }
            prop_assert_eq!(word(&after, 0x800A_2538), places.iter().take(usize::from(droids)).position(|&p| p == 0).map_or(u32::MAX, |k| 0x34 + k as u32));
            let engines = [1, 2].map(|k| if engines[k as usize - 1] { k } else { 5 });
            prop_assert_eq!([word(&after, 0x800A_2190), word(&after, 0x800A_2194)], engines);
            prop_assert_eq!([0x13, 0x14].map(|k| word(&after, figure_at(k) + 0x14)), [0x28, 0x29]);
        } else {
            prop_assert_eq!(places, (0..4).map(|k| half(&s, WORK_PLACES + 2 * k)).collect::<Vec<_>>());
        }
        // The panel, in or out.
        if page == 3 {
            let kind = if begins && side == 1 { 1 } else { kind };
            prop_assert_eq!(word(&after, MENU + 0x10), kind);
            let (was, by) = (rf(&s, 0x800A_4BF0), rf(&s, TIME + 8));
            prop_assert_eq!(rf(&after, 0x800A_4BF0), if kind == 1 { (was + by).min(rf(&s, 0x800A_9C78)) } else { (was - by).max(0.0) });
        }
    }
}

// ---- func_8001F5AC, func_80024070: the shop and the junkyard; func_8004AF60 ----

const OFFERED: u32 = 0x8011_98A8;
const PARTS_LAST: u32 = 0x8011_A26C;
const PART_AT: u32 = 0x8011_A270;
const PART_KINDS: u32 = 0x800A_2DE0;
const VIEW_PARTS: u32 = 0x8011_A204;
const MONEY: u32 = 0x8011_3E78;
const DROID_CHOICE: u32 = 0x800D_6CC4;
const SHOP_ASKS: u32 = 0x800A_21A4;
const SHOP_LAST: u32 = 0x800A_252C;
const SHOP_FROM: u32 = 0x800A_21B0;
const DROID_ASKS: u32 = 0x800A_2528;
const DROIDS_LEFT: u32 = 0x800D_7168;
const YARD_ASKS: u32 = 0x800A_2564;
const YARD_ANSWERED: u32 = 0x800A_2568;
const YARD_NEAR: u32 = 0x800A_4BC4;
const YARD_MOVES: u32 = 0x800A_4BD0;
/// What the part costs, what is given for the old one.
const COSTS: u32 = 0x800D_6CCC;
const GIVES: u32 = 0x800D_6CC8;

/// Parts for sale.
#[derive(Clone, Debug)]
struct Sale {
    many: u32,
    at: u32,
    /// It was offered already; it is asked about; the choice; the panel slides.
    known: bool,
    asks: bool,
    choice: u16,
    slides: u16,
    slide: f32,
    /// The page 3 or another to be next, once it is out.
    next: Option<bool>,
    way: u16,
    money: u32,
    droids: u8,
    left: u32,
    droid_asks: bool,
    from: u32,
    /// Is there a part on show, does one move, does the last one go back.
    near: bool,
    moves: bool,
    back: bool,
    speeds: [f32; 2],
}

fn sale() -> BoxedStrategy<Sale> {
    (
        (prop_oneof![4 => Just(7u32), 2 => 1u32..25], any::<u32>(), prop::bool::weighted(0.8), any::<bool>(), 0u16..2, prop_oneof![5 => Just(0u16), 1 => Just(1u16), 1 => Just(0xFFFFu16)]),
        (prop_oneof![2 => Just(20.0f32), 2 => Just(-300.0f32), 1 => -300.0f32..20.0], prop_oneof![6 => Just(None), 1 => any::<bool>().prop_map(Some)], prop_oneof![3 => Just(0u16), 2 => Just(5u16), 1 => 0u16..6]),
        (prop_oneof![1 => 0u32..1000, 1 => 990u32..1010, 3 => 1000u32..100_000], 0u8..5, prop_oneof![1 => Just(None), 4 => (0u32..5).prop_map(Some)], any::<bool>(), 0u32..4),
        (prop::bool::weighted(0.3), prop::bool::weighted(0.2), prop::bool::weighted(0.2), (prop_oneof![1 => Just(0.0f32), 2 => 0.0f32..1.5, 1 => Just(1.5f32)], prop_oneof![1 => Just(0.0f32), 2 => -1.0f32..1.0, 1 => prop::sample::select(vec![1.0f32, -1.0])]).prop_map(|(up, side)| [up, side])),
    )
        .prop_map(|((many, at, known, asks, choice, slides), (slide, next, way), (money, droids, left, droid_asks, from), (near, moves, back, speeds))| Sale {
            many, at: at % many, known, asks, choice, slides, slide, next, way, money, droids, left: left.unwrap_or(4 - u32::from(droids)), droid_asks, from, near, moves, back, speeds,
        })
        .boxed()
}

/// The parts for sale, on a page of the menu.
fn put_sale(c: &Choice, x: &mut Sale, (last, loaded, on): (u32, u32, bool)) -> State {
    if loaded == 2 {
        // (The pod's own: no more than there is room for.)
        (x.many, x.at) = (x.many.min(7), x.at % x.many.min(7));
    }
    let mut c = c.clone();
    (c.c.none, c.c.bare, c.c.many) = (0, 0, MANY);
    let seed = c.seed;
    // (With the page kept another one would be loaded.)
    let kept = x.next == Some(false);
    let mut s = put_choice(&c, (last, 3, loaded, u32::from(kept), on && !kept));
    let near = |k: u32| f32::from(seed.rotate_left(7 * k + 1) as i16) / 32768.0;
    for k in 0..43 {
        let r = if k < 35 { OFFERED + 0x38 * k } else { OWN_PARTS + 0x38 * (k - 35) };
        for off in 1..14 {
            wf(&mut s, r + 4 * off, near(k + off) * 100.0);
        }
        (wb(&mut s, r, seed.rotate_right(3 * k) as u8 % 35), wb(&mut s, r + 1, seed.rotate_right(5 * k) as u8));
    }
    for k in 0..0x3C {
        wb(&mut s, VIEW_PARTS + k, seed.rotate_left(5 * k) as u8 % x.many as u8);
    }
    for k in 0..14 {
        wf(&mut s, 0x8011_9858 + 4 * k, near(k).abs());
        wh(&mut s, 0x8011_9898 + 2 * (k % 7), (seed >> k) as u16 & 1);
    }
    for k in 0..7 {
        (wb(&mut s, 0x8011_3E7D + k, seed.rotate_right(9 * k) as u8 % 6), wb(&mut s, 0x8011_3E84 + k, seed.rotate_right(11 * k) as u8));
    }
    wb(&mut s, PLAYERS, x.droids);
    let switch = |on: bool| u32::from(on);
    for (a, v) in [
        (PARTS_LAST, x.many),
        (PART_AT, x.at),
        (SHOP_LAST, if x.known { x.at } else { x.at.wrapping_sub(1) }),
        (SHOP_ASKS, switch(x.asks)),
        (0x800A_21A8, switch(seed >> 11 & 7 == 0)),
        (0x800A_21A0, switch(seed >> 14 & 3 == 0)),
        (SHOP_FROM, x.from),
        (DROID_ASKS, switch(x.droid_asks)),
        (DROIDS_LEFT, x.left),
        (MONEY, x.money),
        (COSTS, (seed >> 17) as u32 % 5000),
        (GIVES, (seed >> 27) as u32 % 2000),
        (YARD_ASKS, 0),
        (YARD_ANSWERED, switch(x.back && !x.asks)),
        (YARD_NEAR, switch(x.near)),
        (YARD_MOVES, switch(x.moves)),
        (0x800A_4BEC, switch(seed >> 41 & 3 == 0)),
        (0x800A_4BB4, seed as u32 % 20),
        (0x800A_25F8, near(3).abs().to_bits()),
        (0x800A_4BC8, x.speeds[0].to_bits()),
        (0x800A_4BCC, x.speeds[1].to_bits()),
        (SLIDE, x.slide.to_bits()),
        (PAGE_NEXT, match x.next { None => u32::MAX, Some(true) => 3, Some(false) => 8 }),
    ] {
        wr(&mut s, a, v);
    }
    for (a, v) in [(DROID_CHOICE, x.choice), (SLIDE_WAY, x.slides), (WAY, x.way)] {
        wh(&mut s, a, v);
    }
    s
}

/// The record of a part, its number and how whole it is.
fn part_of(s: &State, r: u32) -> [u8; 2] {
    [byte(s, r), byte(s, r + 1)]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(768))]

    /// The shop: parts, or droids.
    #[test]
    fn func_8001F5AC(c in choice(), mut x in sale(), last in prop_oneof![6 => Just(7u32), 1 => 0u32..20], (loaded, on) in (0u32..3, prop::bool::weighted(0.8)), kind in prop_oneof![5 => 0u32..2, 1 => Just(2u32)], view in prop::option::weighted(0.2, 0u32..0x14)) {
        let _d = doubles(c.seed);
        let mut c = c;
        if x.from == 2 && kind != 0 {
            // (Who leaves for the page 8 doesn't also leave for the page 3: that one would have to be loaded then.)
            c.players = c.players.min(1);
            c.pressed[0] &= if c.pressed[0] & 1 != 0 { !2 } else { !0 };
        }
        let mut s = put_sale(&c, &mut x, (last, loaded, on));
        (wr(&mut s, MENU + 0x10, kind), wr(&mut s, MENU + 0x34, view.unwrap_or(1 + kind.min(1))));
        let after = run("func_8001F5AC", misc::func_8001F5AC, &s)?;
        let keys = c.pressed[0];
        let still = last == 7 && x.slides == 0 && !c.begins && c.players == 1;
        let page = page_now(&after);
        prop_assert!([last, 3].contains(&page));
        let on = on && x.next != Some(false);
        if !still {
            return Ok(());
        }
        prop_assert!(on || page == last);
        let money = |s: &State| word(s, MONEY) as i32;
        if kind == 0 && keys & 1 != 0 && word(&after, FADE + 0x10) | word(&after, FADE + 0x14) == 0 {
            // A part: asked about first, then the answer.
            let r = OFFERED + 0x38 * x.at;
            let slot = u32::from(byte(&s, PART_KINDS + 16 * u32::from(byte(&s, r)) + 3));
            let own = OWN_PARTS + 0x38 * slot;
            if x.asks {
                prop_assert_eq!(word(&after, SHOP_ASKS), 0);
                // (With a way pressed too the part beside it is the one bought.)
                let bought = half(&s, DROID_CHOICE) == 0 && money(&after) != money(&s) && word(&after, PART_AT) == x.at;
                if bought {
                    prop_assert_eq!([part_of(&after, r), part_of(&after, own)], [part_of(&s, own), part_of(&s, r)]);
                    if x.known {
                        prop_assert_eq!(money(&after), money(&s) - word(&s, COSTS) as i32 + word(&s, GIVES) as i32);
                    }
                }
            } else if matches!(half(&after, WAY), 0 | 5) && x.way == 0 && keys & 2 == 0 {
                prop_assert_eq!((word(&after, SHOP_ASKS), half(&after, SLIDE_WAY)), (1, 1));
            }
        }
        if kind == 1 && keys & 3 == 1 && x.droid_asks && x.slide != -300.0 && x.left > 0 {
            // A droid, for 1000.
            let bought = byte(&after, PLAYERS) != x.droids;
            prop_assert_eq!(money(&s) - money(&after), if bought { 1000 } else { 0 });
            prop_assert_eq!(word(&after, DROIDS_LEFT), x.left - u32::from(bought));
            if bought {
                prop_assert!(byte(&after, PLAYERS) == x.droids + 1 && x.money >= 1000);
            } else {
                prop_assert!(x.money < 1000 || x.choice == 1 || keys & 0xC000 != 0);
            }
        }
    }

    /// The junkyard.
    #[test]
    fn func_80024070(c in choice(), mut x in sale(), last in prop_oneof![6 => Just(4u32), 1 => 0u32..20], (loaded, on) in (prop_oneof![4 => Just(1u32), 1 => 0u32..3], prop::bool::weighted(0.8)), view in prop_oneof![1 => Just(3u32), 5 => 3u32..0x13, 1 => 0u32..20]) {
        let _d = doubles(c.seed);
        let mut s = put_sale(&c, &mut x, (last, loaded, on));
        (wr(&mut s, MENU + 0x10, (c.seed >> 6) as u32 & 1), wr(&mut s, MENU + 0x34, view));
        if x.known {
            let at = u32::from(byte(&s, VIEW_PARTS + 3 * view));
            wr(&mut s, PART_AT, at);
        }
        if c.begins {
            wh(&mut s, WAY, c.seed as u16);
            if c.seed >> 35 & 1 != 0 {
                // The camera is where the view has it already.
                let at = 0x800A_4C00 + 0x20 * view;
                for (to, from) in [(0x8011_8E50, at + 0xC), (0x8011_8ED0, at + 0xC), (0x8011_8E10, at)] {
                    let there = v3(&s, from);
                    put3(&mut s, to, there);
                }
            }
        }
        let after = run("func_80024070", misc::func_80024070, &s)?;
        let page = page_now(&after);
        prop_assert!([last, 3].contains(&page));
        let on = on && x.next != Some(false);
        let still = last == 4 && x.slides == 0 && !c.begins && c.players == 1 && !x.moves && !x.back;
        if !still {
            return Ok(());
        }
        let keys = c.pressed[0];
        if keys & 1 != 0 && view != 3 && !x.near {
            // The camera goes to the part.
            prop_assert_eq!([word(&after, YARD_MOVES), word(&after, WAY) >> 16], [1, 1]);
        }
        if keys & 1 != 0 && view == 3 && !x.near {
            prop_assert_eq!([word(&after, PAGE_NEXT), word(&after, KEEPS)], [7, u32::MAX]);
        }
        if x.near && keys & 1 != 0 && word(&after, YARD_ANSWERED) != 0 {
            prop_assert_eq!([word(&after, SHOP_ASKS), word(&after, 0x800A_4BEC)], [0, 1]);
            prop_assert_eq!(half(&after, SLIDE_WAY), -1);
        }
        if keys & 3 == 2 && !x.near && !x.asks {
            prop_assert_eq!(page, if on { 3 } else { last });
        }
        // The part offered is the view's, if that is another.
        let view_after = word(&after, MENU + 0x34);
        if view_after != view {
            prop_assert_eq!(word(&after, PART_AT), u32::from(byte(&after, VIEW_PARTS + 3 * view_after)));
        }
    }

    /// Before each picture: the hangar, if it is to be shown.
    #[test]
    fn func_8004AF60(c in choice(), page in prop_oneof![3 => Just(3u32), 2 => Just(8u32), 1 => 0u32..20], (loaded, on) in (0u32..3, prop::bool::weighted(0.8)), shown in prop::bool::weighted(0.7), droids in 0u8..5) {
        let _d = doubles(c.seed);
        let mut c = c;
        (c.c.none, c.c.bare, c.c.many) = (0, 0, MANY);
        let mut s = put_choice(&c, (page, 3, loaded, 0, on));
        put_hangar(&mut s, c.seed);
        (wb(&mut s, MENU + 0x60, u8::from(shown)), wb(&mut s, PLAYERS, droids));
        for (a, v) in [(MENU + 0x10, c.seed as u32 % 3), (MENU + 0x34, 0x14), (0x800A_2190, 1), (0x800A_2194, 2), (0x800A_2538, u32::MAX), (0x800A_253C, 0), (0x800A_2534, 1), (0x800A_4BF4, 1.0f32.to_bits()), (0x800A_2544, 0), (0x800A_2540, 0), (0x800A_2550, 0), (0x800A_4BE8, 3), (0x800A_254C, 1), (0x800A_2180, 0), (0x800A_2184, 0)] {
            wr(&mut s, a, v);
        }
        wh(&mut s, 0x800D_6980, (c.seed >> 40) as u16 & 0xFF);
        let after = run("func_8004AF60", misc::func_8004AF60, &s)?;
        prop_assert_eq!(half(&after, 0x800D_6980) & 0xFF, half(&s, 0x800D_6980) | if on { 2 } else { 0 });
        if on && shown && page == 3 {
            prop_assert_eq!(byte(&after, MENU + 0x60), 1);
        }
    }
}
