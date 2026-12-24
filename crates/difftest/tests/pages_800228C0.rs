//! The page of a race's results (func_800228C0), the picture going dark and the game saved between two pages
//! (func_80028E78), and what the menus hear when they are loaded and when a race was left or finished
//! (func_8004DC0C): game::misc. Recompiled C vs Rust with the callees as C, the voices' banks from baserom.z64 (read
//! at test time; nothing ROM-derived is stored in the repository): registers and whole RDRAM (`compare`), and
//! facts asserted beside. The menus' world is that of depth24_8004CA50.rs.

// Tests are named after the functions (func_800228C0), capitals included.
#![allow(non_snake_case)]

use difftest::rom::{baserom, install_rom_doubles};
use difftest::world::{world, Heap, HEAP_8MB};
use difftest::{compare, hw, mq, State};
use game::heap::{CURSORS, HEAP_END, LEVEL};
use game::misc::{self, ENTRIES, FLAG_WORDS, RECORDS};
use game::pools::POOLS;
use game::recomp::{reg::*, RecompFn};
use proptest::prelude::*;
use std::sync::OnceLock;

/// A figure of the tests' own.
const FIGURE: u32 = 0x8014_5000;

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

fn rf(s: &State, a: u32) -> f32 {
    f32::from_bits(word(s, a))
}

/// The time of a frame, a double and a float.
const TIME: u32 = 0x8012_0BF0;

fn put_time(s: &mut State, dt: f64) {
    s.rdram.mem().write_f64(TIME, dt);
    wf(s, TIME + 8, dt as f32);
}

const ELMO: u32 = 0x456C_6D6F;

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

/// The clips a mood can have; none: as it was.
fn clips(was: u32, mood: u32, there: bool) -> Vec<u32> {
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
        _ => one(was),
    }
}

/// A menu's record.
const MENU: u32 = 0x8014_0000;

/// Each figure's nodes and clips, far up in the heap.
const DATA: u32 = 0x8070_0000;

/// The nodes of each figure's model, a list.
const MODELS: u32 = 0x8011_A508;

const MANY: u32 = 60;

fn figure_at(k: u32) -> u32 {
    0x8014_2000 + 0xC8 * k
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
    [false, true].iter().flat_map(|&there| clips(clip, mood, there)).collect()
}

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

const PAGE_NEXT: u32 = 0x800A_2198;
const WAY: u32 = 0x800A_4BC0;

fn wh(s: &mut State, a: u32, v: u16) {
    s.rdram.mem().write_u16(a, v);
}

const WALK_STATE: u32 = 0x800D_6CD0;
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

const HELD: u32 = 0x800A_4B94;
const BEGINS: u32 = 0x800A_4BBC;
const KEEPS: u32 = 0x800A_4BDC;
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
            // (All the figures: the pages that begin take them to be there.)
            seed, cursor, c: Figures { none: 0, bare: 0, many: MANY, ..c }, e, was, flags, begins, players, pressed, held, sticks, light, track, circuit, pilot, cup, clock, waits, texts,
        })
        .boxed()
}

/// The menu with that turn to come.
fn put_choice(c: &Choice, t: Turn) -> State {
    let seed = c.seed;
    let mut s = put_turn(seed, c.cursor, &c.c, c.e.clone(), t, c.was, c.flags);
    // (Models that aren't loaded: none, as func_8004EA08 leaves them.)
    for k in [60].into_iter().chain(90..151) {
        wr(&mut s, MODELS + 4 * k, 0);
    }
    // The heap at its level 3.
    for (a, v) in [(LEVEL, 3), (CURSORS + 4, c.cursor), (CURSORS + 8, c.cursor + 0x1000), (CURSORS + 0xC, c.cursor + 0x3000), (0x800A_68A0, 1)] {
        wr(&mut s, a, v);
    }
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

/// Whether the controllers' answer was taken already: then nothing is written to the EEPROM (saves_80039340.rs has that).
const PADS_READ: u32 = 0x800A_26B8;
const PROFILE: u32 = 0x8011_3E60;

// ---- func_80028E78: the picture goes dark, and the game is saved ----

const DARK: u32 = 0x800A_25FC;
const DARK_FRAMES: u32 = 0x800A_2600;

proptest! {
    #![proptest_config(ProptestConfig::with_cases(768))]

    #[test]
    fn func_80028E78(c in choice(), last in prop_oneof![1 => Just(18u32), 2 => 0u32..20], loaded in prop_oneof![2 => 0u32..5, 1 => Just(3u32)], on in prop::bool::weighted(0.8),
                     next in prop_oneof![2 => Just(u32::MAX), 2 => Just(1u32), 2 => prop::sample::select(vec![2u32, 5, 9, 12, 13, 14, 3])],
                     (dark, frames) in (prop_oneof![4 => Just(255.0f32), 1 => 240.0f32..255.0, 1 => 0.0f32..255.0, 1 => 255.0f32..300.0], prop_oneof![4 => Just(1i16), 1 => -3i16..5, 1 => any::<i16>()]), figure in prop_oneof![4 => 0u32..60, 1 => 60u32..1 << 31]) {
        let _d = doubles(c.seed);
        let mut s = put_choice(&c, (last, if next == u32::MAX { 5 } else { next }, loaded, c.flags >> 9 & 1, on));
        (wr(&mut s, MENU + 0x40, figure), wr(&mut s, 0x800A_4BD0, c.flags >> 10 & 3));
        (wr(&mut s, PAGE_NEXT, next), wr(&mut s, PADS_READ, 1));
        (wr(&mut s, DARK, dark.to_bits()), wh(&mut s, DARK_FRAMES, frames as u16));
        let after = run("func_80028E78", misc::func_80028E78, &s)?;
        let grown = if dark >= 255.0 { 255.0 } else { dark + rf(&s, 0x800A_9DE8) * rf(&s, TIME + 8) };
        let now = dark >= 255.0 && frames.wrapping_sub(1) <= 0;
        prop_assert_eq!(rf(&after, DARK), if now { 0.0 } else { grown.min(255.0) });
        prop_assert_eq!(half(&after, DARK_FRAMES), if dark >= 255.0 { frames.wrapping_sub(1) } else if grown > 255.0 { 3 } else { frames });
        prop_assert_eq!((after.ctx.gpr[V0], word(&after, 0x800A_4BD8)), if now && next == u32::MAX { (1, 1) } else { (0, 0) });
        prop_assert_eq!(page_now(&after), if now && next != u32::MAX && on { next } else { last });
        prop_assert_eq!(word(&after, KEEPS), if !now { c.flags >> 9 & 1 } else { u32::from(next != u32::MAX) });
    }
}

// ---- func_800228C0: the results ----

const RACERS: u32 = 0x8011_8F90;
const RESULTS: u32 = 0x800D_73A8;
const MOVED: u32 = 0x800D_73D8;
const CIRCUIT_RACE: u32 = 0x800D_73DC;
const WAIT: u32 = 0x800D_73E0;
const WON: u32 = 0x800A_2554;
const DONE: u32 = 0x800A_2558;
const PLACE_ONE: u32 = 0x800A_255C;
const DRIVERS: u32 = 0x8014_4F00;
const MOST: f32 = 3599.99;
/// The time of this turn, to wait for (not a number of seconds).
const TURN: f32 = -77.0;

#[derive(Clone, Debug)]
struct Results {
    racers: u8,
    players: u8,
    laps: u8,
    cup: bool,
    /// The places: in some order, or any.
    places: Vec<i16>,
    /// The time and the laps of each.
    times: Vec<[f32; 6]>,
    drivers: Vec<u32>,
    /// The records of the track.
    records: [f32; 2],
    done: u16,
    /// Whether the players' profiles have names (the byte `+4`).
    named: [u8; 2],
    circuit: u8,
    race: u8,
    /// Whether the track isn't one of the circuit's.
    elsewhere: bool,
    /// The places so far, the circuits won, the droids.
    kept: [u16; 4],
    open: [u8; 4],
    prizes: Vec<i16>,
    money: i32,
    droids: u8,
    owns: u32,
    moved: f32,
    wait: f32,
    won: i32,
    place: [i8; 2],
    bits: u32,
    aim: Aim,
}

/// What seldom comes by itself.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Aim {
    Nothing,
    /// The first of a race of this track, whose driver is to be won.
    Driver(u8),
    /// The first of the only race that was missing: all the others were won (the fourth circuit's as well?).
    AllFirst(bool),
    /// That racer's time, or best lap, is the record; both players' laps are the same.
    SameTime(u8),
    SameLap(u8),
    BothLaps,
    /// Alone, and with a record: at once to the page of the initials.
    Leaves,
}

/// The first lap, or a shorter one after it (up to one that isn't above 0).
fn best(laps: &[f32]) -> f32 {
    laps[1..].iter().map(|&x| taken(x)).take_while(|&x| x > 0.0).fold(taken(laps[0]), f32::min)
}

/// A lap's or a race's time: likely, not there, too long, not one.
fn time(long: f32) -> BoxedStrategy<f32> {
    prop_oneof![6 => (0.5 * long)..long, 1 => Just(0.0f32), 1 => -5.0f32..0.0, 1 => 3590.0f32..3700.0, 1 => Just(MOST), 1 => (0u8..8).prop_map(|k| 30.0 + f32::from(k))].boxed()
}

fn results() -> BoxedStrategy<Results> {
    let races = prop::collection::vec((time(300.0), prop::array::uniform5(time(100.0))), 12).prop_map(|v| v.into_iter().map(|(t, l)| [t, l[0], l[1], l[2], l[3], l[4]]).collect::<Vec<_>>());
    let places = prop_oneof![4 => Just((1i16..13).collect::<Vec<_>>()).prop_shuffle(), 1 => prop::collection::vec(1i16..6, 12), 1 => prop::collection::vec(any::<i16>(), 12)];
    let first = prop_oneof![2 => Just(None), 3 => (1i16..5).prop_map(Some)];
    let kept = || prop_oneof![3 => Just(0x3FFFu16), 2 => any::<u16>(), 1 => Just(0u16)];
    let last = prop_oneof![1 => Just(0xFFu16), 1 => 0u16..0x100, 1 => any::<u16>()];
    let open = || prop_oneof![1 => Just(0xFFu8), 1 => Just(0u8), 2 => any::<u8>()];
    (
        (prop_oneof![1 => 1u8..4, 5 => 4u8..13], prop_oneof![4 => Just(1u8), 2 => Just(2u8), 1 => Just(0u8)], prop_oneof![3 => Just(3u8), 2 => 1u8..6], prop::bool::weighted(0.7)),
        (places, first, races, prop::collection::vec(prop_oneof![3 => 0u32..23, 1 => 0u32..3], 12), [prop_oneof![3 => 100.0f32..350.0, 1 => Just(MOST)], prop_oneof![3 => 20.0f32..110.0, 1 => Just(MOST)]]),
        (prop_oneof![3 => Just(0u16), 4 => 0u16..16, 1 => any::<u16>()], prop::array::uniform2(prop_oneof![1 => Just(0u8), 2 => Just(1u8)]), 0u8..4, prop_oneof![2 => 0u8..7, 1 => Just(6u8)], prop::bool::weighted(0.05)),
        ((kept(), kept(), kept(), last), prop::array::uniform4(open()), prop::collection::vec(prop_oneof![4 => 0i16..5000, 1 => any::<i16>()], 16), any::<i32>(), prop_oneof![1 => Just(0u8), 1 => 7u8..20], any::<u32>()),
        (prop_oneof![2 => Just(0.0f32), 3 => -210.0f32..0.0, 1 => 0.0f32..50.0, 1 => (0u8..12).prop_map(|k| -31.8125 - 30.0 * f32::from(k))], prop_oneof![1 => Just(0.0f32), 1 => -1.0f32..0.0, 2 => 0.0f32..0.05, 1 => 0.05f32..2.0, 1 => Just(TURN)], prop_oneof![1 => Just(0i32), 1 => Just(1i32), 1 => 1i32..9000, 1 => any::<i32>()], [(1i8..13).boxed(), prop_oneof![1 => Just(-1i8), 1 => 1i8..13].boxed()], any::<u32>()),
        prop_oneof![
            8 => Just(Aim::Nothing),
            2 => prop::sample::select(vec![0u8, 1, 16, 24]).prop_map(Aim::Driver),
            2 => any::<bool>().prop_map(Aim::AllFirst),
            1 => (0u8..2).prop_map(Aim::SameTime),
            1 => (0u8..2).prop_map(Aim::SameLap),
            1 => Just(Aim::BothLaps),
            1 => Just(Aim::Leaves)
        ],
    )
        .prop_map(|((racers, players, laps, cup), (mut places, first, mut times, drivers, mut records), (done, named, circuit, race, elsewhere), ((a, b, c, d), open, prizes, money, droids, owns), (moved, wait, won, place, bits), aim)| {
            let (mut racers, mut players, mut laps, mut cup, mut first, mut done, mut named, mut elsewhere) = (racers, players, laps, cup, first, done, named, elsewhere);
            let mut kept = [a, b, c, d];
            match aim {
                Aim::Nothing => {}
                Aim::Driver(_) | Aim::AllFirst(_) => {
                    (racers, players, cup, first, named[0]) = (racers.max(4), 1, true, Some(1), 1);
                    places = (1..13).collect();
                    if let Aim::AllFirst(fourth) = aim {
                        kept = [0x3FFF, 0x3FFF, 0x3FFF, if fourth { 0xFF } else { d }];
                        kept[usize::from(circuit)] &= !(3 << (2 * (race % if circuit == 3 { 4 } else { 7 })));
                        (done, elsewhere) = (done | 8, false);
                    } else {
                        (done, elsewhere) = (done & !0xC, true);
                        // (A time that is a record or not, now and then with no lap that counts.)
                        records[0] = if bits >> 13 & 1 != 0 { MOST } else { records[0] };
                        if bits >> 14 & 3 == 0 {
                            times[0] = [0.5 * MOST, MOST, MOST, MOST, MOST, MOST];
                        }
                    }
                }
                Aim::SameTime(k) | Aim::SameLap(k) => {
                    (players, laps, named, done) = (1 + k, 3, [k, 0], done & !3);
                    let t = times[usize::from(k)];
                    records = [MOST, 0.0];
                    if aim == Aim::SameTime(k) { records[0] = taken(t[0]) } else { records = [0.0, best(&t[1..4])] }
                }
                Aim::Leaves => {
                    (racers, players, cup, named[0], done) = (1, 1, false, 0, done & !1);
                    times[0] = [100.0, 30.0, 31.0, 32.0, 33.0, 34.0];
                    records = [MOST; 2];
                }
                Aim::BothLaps => {
                    (players, laps, named, done) = (2, 3, [done as u8 & 1, 0], done & !3);
                    let laps: [f32; 5] = times[0][1..].try_into().unwrap();
                    times[1][1..].copy_from_slice(&laps);
                    records = [0.0, MOST];
                }
            }
            let [a, b, c, d] = kept;
            if let Some(p) = first {
                // (The first player with a prize.)
                if let Some(k) = places.iter().position(|&x| x == p) {
                    places.swap(0, k);
                }
            }
            // (A racer for each player; without one the C compares the first racer with the second; three to stand on
            // a cup's podium.)
            let racers = racers.max(if cup { 3 } else { 2 - players % 2 });
            // (The last race of the third circuit shows five tracks that are open: there must be so many.)
            let mut open = open;
            open[0] |= if circuit == 2 { 0x1F } else { 0 };
            Results { racers, players, laps, cup, places, times, drivers, records, done, named, circuit, race, elsewhere, kept: [a, b, c, d], open, prizes, money, droids, owns, moved, wait, won, place, bits, aim }
        })
        .boxed()
}

fn put_results(s: &mut State, r: &Results) {
    for (off, v) in [(0x5E, r.circuit), (0x6C, u8::from(r.cup)), (0x70, r.players), (0x71, r.racers), (0x8E, r.laps), (0x90, (r.bits & 1) as u8)] {
        wb(s, MENU + off, v);
    }
    // The track is the circuit's race's.
    let races = u32::from(byte(s, 0x800A_21B4 + u32::from(r.circuit)));
    if !r.elsewhere {
        let track = word(s, 0x800A_22E8 + 28 * u32::from(r.circuit) + 4 * (u32::from(r.race) % races));
        wb(s, MENU + 0x5D, track as u8);
    }
    if let Aim::Driver(track) = r.aim {
        wb(s, MENU + 0x5D, track);
    }
    wb(s, CIRCUIT_RACE, (u32::from(r.race) % races) as u8);
    let (track, way) = (u32::from(byte(s, MENU + 0x5D)), u32::from(byte(s, MENU + 0x6E)));
    for (off, x) in (0..).zip(r.records) {
        wf(s, SAVED + 0xC4 + 0xC8 * off + 8 * track + 4 * way, x);
    }
    s.randomise_memory(u64::from(r.bits) ^ 0x8F90, RACERS, 0x88 * 12);
    for k in 0..12usize {
        let at = RACERS + 0x88 * k as u32;
        let driver = DRIVERS + 4 * k as u32;
        (wr(s, driver, r.drivers[k]), wr(s, at + 0x18, driver), wh(s, at + 0x5C, r.places[k] as u16));
        for (off, x) in [0x74, 0x60, 0x64, 0x68, 0x6C, 0x70].into_iter().zip(r.times[k]) {
            wf(s, at + off, x);
        }
        // (Some times are the same.)
        if r.bits >> k & 1 != 0 && k > 0 && r.bits >> 12 & 1 != 0 {
            wf(s, at + 0x74, r.times[k - 1][0]);
        }
    }
    s.randomise_memory(u64::from(r.bits) ^ 0x3E60, PROFILE, 0x2C * 2);
    s.randomise_memory(u64::from(r.bits) ^ 0x3680, SAVED + 4, 0x10);
    for k in 0..2 {
        (wb(s, PROFILE + 4 + 0x2C * k, r.named[k as usize]), wb(s, PROFILE + 5 + 0x2C * k, k as u8));
    }
    for (k, (&half, &open)) in (0..).zip(r.kept.iter().zip(&r.open)) {
        (wh(s, PROFILE + 0xC + 2 * k, half), wb(s, PROFILE + 8 + k, open));
    }
    for (k, &x) in (0..).zip(&r.prizes) {
        wh(s, MENU + 0x88 + 2 * k, x as u16);
    }
    // (That took the byte of the laps.)
    (wb(s, MENU + 0x8E, r.laps), wb(s, MENU + 0x90, (r.bits & 1) as u8));
    (wr(s, PROFILE + 0x14, r.owns), wr(s, PROFILE + 0x18, r.money as u32));
    // (Without a droid nothing is mended, with seven everything is: the mending comes to an end.)
    wb(s, PROFILE + 0x1C, r.droids);
    wf(s, 0x8011_9010, (r.bits >> 8 & 0xFF) as f32 / 64.0);
    (wh(s, DONE, r.done), wr(s, WON, r.won as u32), wf(s, MOVED, r.moved), wf(s, WAIT, if r.wait == TURN { rf(s, TIME + 8) } else { r.wait }));
    (wb(s, PLACE_ONE, r.place[0] as u8), wb(s, PLACE_ONE + 4, r.place[1] as u8));
    for (k, x) in (0..).zip([0u32, 1, 2, 3]) {
        wr(s, RESULTS + 4 * k, RACERS + 0x88 * x);
    }
    for k in 4..12 {
        wr(s, RESULTS + 4 * k, RACERS + 0x88 * k);
    }
    (wr(s, PADS_READ, 1), wr(s, 0x800A_4BE0, r.bits >> 16 & 1));
}

/// A time as the page takes it.
fn taken(x: f32) -> f32 {
    if !(0.0..=MOST).contains(&x) { MOST } else { x }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1536))]

    #[test]
    fn func_800228C0(mut c in choice(), r in results(), new in prop::bool::weighted(0.7), on in prop::bool::weighted(0.8), switch in prop_oneof![3 => Just(0u32), 1 => Just(1u32)], last in 0u32..20) {
        c.begins = new;
        let _d = doubles(c.seed);
        let page = if r.cup && r.players == 1 { 0x11 } else { 2 };
        let mut s = put_choice(&c, (last, page, 3, switch, on));
        put_results(&mut s, &r);
        let after = run("func_800228C0", misc::func_800228C0, &s)?;
        if !new {
            let pressed = c.pressed[..r.players.into()].iter().any(|k| k & 1 != 0);
            let podium = r.cup && r.place[0] < 4 && byte(&s, CIRCUIT_RACE) == 6;
            prop_assert_eq!(word(&after, PAGE_NEXT), if !pressed { word(&s, PAGE_NEXT) } else if podium { 0x10 } else { 0xC });
            return Ok(());
        }
        prop_assert_eq!(word(&after, BEGINS), u32::from(page_now(&after) != last || on && last == page_now(&after) && word(&after, BEGINS) != 0));
        // The order; whom the results name.
        let order: Vec<u32> = (0..u32::from(r.racers)).map(|k| word(&after, RESULTS + 4 * k)).collect();
        let mut all = order.clone();
        all.sort_unstable();
        prop_assert_eq!(all, (0..u32::from(r.racers)).map(|k| RACERS + 0x88 * k).collect::<Vec<_>>());
        let place = |a: u32| r.places[((a - RACERS) / 0x88) as usize];
        prop_assert!(order.windows(2).all(|w| place(w[0]) <= place(w[1])));
        let laps = if r.cup { 3 } else { r.laps };
        for k in 0..usize::from(r.racers) {
            let at = RACERS + 0x88 * k as u32;
            prop_assert_eq!(rf(&after, at + 0x74).to_bits(), taken(rf(&s, at + 0x74)).to_bits());
            for j in 0..u32::from(laps) {
                prop_assert_eq!(rf(&after, at + 0x60 + 4 * j).to_bits(), taken(rf(&s, at + 0x60 + 4 * j)).to_bits());
            }
        }
    }
}

// ---- func_8004DC0C: what the menus hear ----

const MESSAGE: u32 = 0x8014_4F80;
const SHOW: u32 = 0x800A_5998;
const SHOWN: u32 = 0x800A_4BFC;
const PAD_QUEUE: u32 = 0x800D_9C28;

/// Pools for the scene, the judge, the hangar as well; the race to come has few pods, that another is found for each.
fn put_hears(s: &mut State, seed: u64, race: i32) {
    let [figures, many] = [0x10, 8].map(|off| word(s, POOL_LIST + 0x40 + off));
    let told = 0x8005_F31C;
    for (k, (id, count)) in (1u32..).zip([(b"cMan", 4u32), (b"Jdge", 1), (b"Scen", 0), (b"Hang", 1), (b"Test", 0)]) {
        let (d, elements) = (POOL_LIST + 0x40 + 0x40 * k, 0x8014_1800 + 0x1C0 * k);
        for (a, v) in [(POOL_LIST + 4 * k, d), (d, u32::from_be_bytes(*id)), (d + 8, count), (d + 0xC, 0x68), (d + 0x10, elements), (d + 0x24, told)] {
            wr(s, a, v);
        }
        for i in 0..count {
            let e = elements + 0x68 * i;
            (wr(s, e, u32::from_be_bytes(*id)), wr(s, e + 4, i << 16));
        }
    }
    wr(s, POOL_LIST + 0x18, 0);
    assert!(figures == figure_at(0) && many <= MANY);
    for (off, v) in [(0x70, 1 + (seed >> 3) as u8 % 2), (0x71, 2 + (seed >> 5) as u8 % 4)] {
        wb(s, MENU + off, v);
    }
    (wr(s, MENU + 0x68, race as u32), wr(s, 0x800A_68A0, 1));
    // The tracks the game shows by itself.
    for k in 0..8 {
        wb(s, 0x8011_9668 + k, seed.rotate_right(5 * k) as u8 % 25);
    }
}

/// The EEPROM's queues and timers, for what is loaded.
fn put_saves(s: &mut State) {
    let empty = 0x800A_7BB0;
    for (q, buffer, of, held) in [(PAD_QUEUE, 0x8078_0000u32, 0x8000u32, 0x8000u32), (0x8014_C3B8, 0x8014_C3B0, 1, 1), (0x8014_9CD8, 0x8014_9CF0, 1, 0)] {
        for (off, v) in [(0, empty), (4, empty), (8, held), (0xC, 0), (0x10, of), (0x14, buffer)] {
            wr(s, q + off, v);
        }
    }
    let head = 0x8014_4FC0;
    for (a, v) in [(0x800A_7EC0, 1), (0x800A_7FC0, head), (head, head), (head + 4, head)] {
        wr(s, a, v);
    }
    (wb(s, 0x8014_9CB0, 0), wb(s, 0x8014_9CB1, 1));
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    #[test]
    fn func_8004DC0C(c in choice(), what in prop_oneof![3 => Just(*b"Abrt"), 3 => Just(*b"Fini"), 1 => Just(*b"Load"), 1 => Just(*b"RStr"), 1 => Just(*b"Stop"), 1 => any::<[u8; 4]>()], last in 0u32..20,
                     race in prop_oneof![2 => Just(-1i32), 4 => 0i32..17, 1 => any::<i32>()], (show, shown) in (prop_oneof![2 => Just(0u32), 1 => Just(1u32)], prop_oneof![3 => 0u8..6, 1 => any::<u8>()]), mode in prop_oneof![2 => 0u32..2, 1 => Just(2u32)], on: bool, circuit in 0u8..4) {
        let _r = (install_rom_doubles(), mq::install(), hw::install_int_mask(0x3F), hw::install_count((0..40).map(|k| (c.seed as u32).wrapping_add(k * 3_000_000)).collect()), hw::install_compare(true));
        let (_e, model) = hw::install_devices(&[(hw::SI_STATUS, vec![0])]);
        model.borrow_mut().has_eeprom(hw::Eeprom::new(vec![c.seed as u8; 0x800]));
        let shown = if show == 0 { shown } else { shown % 8 };
        let mut s = put_choice(&c, (last, 3, 3, c.flags >> 9 & 1, on));
        // (How many races the second circuit has: not as many as the third.)
        wb(&mut s, 0x800A_21B5, 4 + c.seed as u8 % 4);
        put_hears(&mut s, c.seed, race);
        put_saves(&mut s);
        (wr(&mut s, MESSAGE, u32::from_be_bytes(what)), wr(&mut s, MENU + 0x64, mode));
        (wr(&mut s, SHOW, show), wb(&mut s, SHOWN, shown), wb(&mut s, MENU + 0x5E, circuit));
        s.ctx.gpr[A1] = sext(MESSAGE);
        let after = run("func_8004DC0C", misc::func_8004DC0C, &s)?;
        let known = [b"Abrt", b"Fini", b"Load", b"RStr", b"Stop"].contains(&&what);
        prop_assert_eq!((after.ctx.gpr[V0], byte(&after, MENU + 0x60)), (u64::from(known), 0));
        let left = &what == b"Abrt";
        if (left || &what == b"Fini") && show == 0 {
            // (After a demonstration nothing is left of what was.)
            let race = if left && mode == 2 { -1 } else { race };
            let page = match (race, left) {
                (..=-1, true) => if mode == 2 { 1 } else { 3 },
                (..=-1, false) => 5,
                (0 | 15, _) | (9..=14, true) => 1,
                (1, _) | (9..=14, false) => 0xE,
                (_, true) => 3,
                (_, false) => 0xC,
            };
            // (The page's first step may turn it at once.)
            prop_assert!(page_now(&after) == page || word(&after, MENU + 0xC) == page, "{} instead of {page}", page_now(&after));
            prop_assert_eq!(word(&after, MENU + 0x68), if !left && (9..=14).contains(&race) { race as u32 + 1 } else { u32::MAX });
        }
        if &what == b"Load" {
            prop_assert_eq!((page_now(&after), word(&after, MENU + 0x14) & 5, word(&after, LEVEL)), (0, 5, 1));
        }
    }
}
