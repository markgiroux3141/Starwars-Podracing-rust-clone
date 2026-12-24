//! A frame of the menus (func_8004A880), game::misc: whichever page there is, with what is behind it, the fades, the camera.
//! Recompiled C vs Rust with the callees as C, what the ROM holds from baserom.z64 (read at test time; nothing
//! ROM-derived is stored in the repository): registers and whole RDRAM (`compare`), and facts asserted beside.
//! (Where a frame ends in a race: depth28_80019B80.rs.)

// Tests are named after the functions (func_8004A880), capitals included.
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

const FIGURE: u32 = 0x8014_5000;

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
fn clips(clip: u32, mood: u32, there: bool) -> Vec<u32> {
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
        _ => one(clip),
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

/// The page after: another if there was a turn.
fn page_now(s: &State) -> u32 {
    word(s, MENU + 8)
}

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

/// A saved player, or one who plays; a file's record is at `+0x14` of its place.
const RECORD: u32 = 0x2C;

const WHO: u32 = MENU + 0x6F;

const PAD_QUEUE: u32 = 0x800D_9C28;

const ACCESS: u32 = 0x8014_C3B8;

const PADS_READ: u32 = 0x800A_26B8;

fn put_queue(s: &mut State, q: u32, of: u32, messages: &[u32], buffer: u32) {
    for (off, v) in [(0, 0x800A_7BB0), (4, 0x800A_7BB0), (8, messages.len() as u32), (0xC, 0), (0x10, of), (0x14, buffer)] {
        wr(s, q + off, v);
    }
    for (k, &x) in (0..).zip(messages) {
        wr(s, buffer + 4 * k, x);
    }
}

/// What saves: the queue the controllers' messages come on has some, the serial interface is free.
fn put_saving(s: &mut State) {
    put_queue(s, PAD_QUEUE, 400, &[7; 390], 0x8014_1400);
    put_queue(s, ACCESS, 1, &[0], 0x8014_1F00);
    (wr(s, 0x800A_7EC0, 1), wr(s, PADS_READ, 0));
}

/// The doubles of these pages: a clock that goes on, nothing where the game would save.
fn doubles(seed: u64) -> impl Sized {
    let from = seed as u32 & 0xFFF_FFFF;
    let clock = hw::install_count((0..32).map(|k| from + k * 3_000_000).collect());
    (install_rom_doubles(), mq::install(), clock, hw::install_int_mask(0x3F), hw::install_devices_answering(&[(hw::SI_STATUS, vec![0])], &[[0; 64]]))
}

/// What was on the stack: numbers.
fn put_stack(s: &mut State, seed: u64) {
    for k in 0..0x400 {
        wf(s, SP_AT - 0x1000 + 4 * k, f32::from(seed.rotate_left(11 * k + 3) as i16) / 655.36);
    }
}

/// What is saved is as it is now, so that only what changes is saved.
fn put_saved(s: &mut State) {
    for k in 0..0xFC {
        let x = word(s, SAVED + 4 * k);
        wr(s, SAVED + 0x3F0 + 4 * k, x);
    }
}

/// The page: how far it is on its way out, whose pod is there, which file, the last one, how bright; the pilot shown; the angle.
const GOES: u32 = 0x800A_239C;

const BEGUN: u32 = 0x800A_23A0;

const LOADED: u32 = 0x800A_23A4;

const FILE: u32 = 0x800A_23AC;

const LIGHT: u32 = 0x800A_23B0;

const LAST: u32 = 0x800A_23B4;

const NUMBERS: u32 = 0x800A_23B8;

const SHOWN: u32 = 0x800D_73A4;

const PILOTS: u32 = 0x800D_6CD8;

const ANGLE: u32 = 0x800D_6C44;

const SPINS: u32 = 0x8011_A544;

const NOBODY: u8 = 0xFF;

/// A block of a scene ends in −1, then something that is no tag; the others aren't there.
fn put_ends(s: &mut State) {
    for k in 0..151 {
        if word(s, MODELS + 4 * k) >> 20 != 0x807 {
            wr(s, MODELS + 4 * k, 0);
        }
    }
    for k in 0..MANY {
        let d = DATA + 0x400 * k;
        (wr(s, d + 0xC, u32::MAX), wr(s, d + 0x10, 0));
    }
    let groups = (0..4).map(|k| POD_LIST + 0x20C + 0x10 * k);
    for a in groups.chain([POD_LIST + 0x134, GROUP_NODES + 0x74, GROUP_NODES + 0x1A4, GROUP_NODES + 0x1E8]) {
        (wr(s, a, u32::MAX), wr(s, a + 4, 0));
    }
}

#[derive(Clone, Debug)]
struct Pick {
    kind: u32,
    goes: u32,
    begun: bool,
    /// The pilots of the saved players, and the file at which it is.
    saved: [Option<u8>; 4],
    file: u32,
    /// The pilot whose pod is there: that shown, or another; is there a pod.
    same: bool,
    pod: bool,
    angle: f32,
    slide: f32,
    row: f32,
    /// How many pilots there are, where the row is and was.
    many: u32,
    at: [u32; 2],
    who: u8,
    players: u8,
    from: u32,
    next: u32,
    keeps: u32,
    pressed: u32,
    numbers: bool,
    /// What is seldom or never so (`put_odd`), and a number for it.
    odd: Option<(u8, u8)>,
}

fn pick() -> BoxedStrategy<Pick> {
    let pilot = || prop_oneof![2 => (0u8..23).prop_map(Some), 1 => Just(None)];
    (
        (prop_oneof![5 => Just(0u32), 5 => Just(1u32), 1 => Just(3u32), 1 => Just(2u32)], prop_oneof![6 => Just(0u32), 3 => Just(1u32), 1 => 2u32..5, 2 => Just(5u32)], any::<bool>()),
        (prop_oneof![1 => Just([None; 4]), 5 => [pilot(), pilot(), pilot(), pilot()]], 0u32..5, prop::bool::weighted(0.85), prop::bool::weighted(0.9)),
        (prop_oneof![1 => 0.0f32..540.0, 1 => 540.0f32..900.0, 1 => 900.0f32..1440.0, 1 => 1440.0f32..1800.0, 1 => 1790.0f32..1800.0], prop_oneof![3 => Just(0.0f32), 5 => Just(1.0f32), 1 => 0.0f32..0.01, 2 => 0.0f32..1.0], prop_oneof![1 => Just(1.0f32), 1 => 0.9f32..1.0, 1 => 0.0f32..0.1, 1 => 0.0f32..1.0]),
        (prop_oneof![1 => Just(6u32), 3 => 1u32..24], [any::<u32>(), any::<u32>()], 0u8..4, prop_oneof![1 => Just(1u8), 1 => 1u8..5]),
        (prop::sample::select(vec![1u32, 2, 3, 9, 0xC, 0x12, 5]), prop::sample::select(vec![1u32, 2, 3, 9, 0xC]), prop_oneof![2 => Just(0u32), 1 => Just(1u32), 1 => Just(u32::MAX)]),
        (prop_oneof![1 => Just(0u32), 6 => prop::sample::select(vec![1u32, 1, 1, 2, 3, 4, 4, 8, 0x4000, 0x8000]), 1 => any::<u32>()], any::<bool>(), prop::option::weighted(0.4, (0u8..9, any::<u8>()))),
    )
        .prop_map(|((kind, goes, begun), (saved, file, same, pod), (angle, slide, row), (many, at, who, players), (from, next, keeps), (pressed, numbers, odd))| Pick {
            kind, goes, begun, saved, file, same, pod, angle, slide, row, many, at: at.map(|k| k % many), who: who % players, players, from, next, keeps, pressed, numbers, odd,
        })
        .prop_map(narrowed)
        .boxed()
}

/// What each odd case needs of the rest.
fn narrowed(mut p: Pick) -> Pick {
    let Some((kind, x)) = p.odd else { return p };
    let i = usize::from(x);
    match kind {
        // (A negative player chooses, begins anew or comes to the page.)
        0 => match x % 4 {
            0 => (p.kind, p.goes, p.slide, p.pressed, p.same) = (1, 0, 1.0, 1, true),
            1 => (p.kind, p.goes, p.file, p.pressed) = (0, 0, 4, 1),
            2 => p.from = [2, 0xC, 9, 2][i >> 4 & 3],
            _ => {}
        },
        // The pilot is chosen, or another, or none.
        1 => {
            (p.kind, p.goes, p.slide, p.pressed, p.same) = (1, 0, 1.0, [1, 1, 2, 8, 9, 0x20, 1, 2][i & 7], true);
            if p.pressed == 2 && x & 8 != 0 {
                p.from = 3;
            }
        }
        // Is a saved game to be deleted?
        2 => {
            (p.kind, p.goes, p.players, p.who, p.pressed) = (0, 0, 1, 0, [4, 1, 5, 4][i & 3]);
            (p.saved, p.file) = (if x & 4 != 0 { [None; 4] } else { p.saved }, if x & 8 != 0 { 4 } else { p.file });
            (p.slide, p.same) = (if x & 16 != 0 { 1.0 } else { p.slide }, true);
        }
        // It is.
        3 => (p.kind, p.goes, p.pressed) = (3, 0, 1),
        // A frame of no time, at an angle where the pod turns another way.
        4 => (p.kind, p.goes, p.slide, p.angle, p.pod, p.same) = (0, 0, 1.0, [540.0, 900.0, 1440.0, 1800.0, 900.5][i % 5], true, true),
        // It has just begun to turn.
        5 => (p.goes, p.slide, p.angle, p.pod, p.same) = (0, 1.0, f32::from(x) / 85.0, true, true),
        6 => {
            (p.kind, p.goes, p.pressed) = (0, if x & 3 == 0 { 3 } else { 0 }, 1);
            if x & 0x10 != 0 {
                p.from = [1, 0x12][i >> 6 & 1];
            }
        }
        7 if x & 2 != 0 => (p.goes, p.slide, p.pod, p.same) = (0, 1.0, true, true),
        _ => {}
    }
    p
}

/// The odd cases, of the page's own words.
fn put_odd(s: &mut State, p: &Pick, seed: u64) {
    let Some((kind, x)) = p.odd else { return };
    let of = |s: &State, k: u32| word(s, PILOTS + 8 * k);
    let file = SAVED + 0x14 + RECORD * p.file.min(3);
    match kind {
        // A player that is negative: his record and buttons are before the others'; for an odd one, how many there are too.
        0 => {
            // (Not one whose record would be a saved player's.)
            let who = 0x80 | x % 80;
            let [record, buttons] = [RECORD, 4].map(|size| (size as i32 * i32::from(who as i8)) as u32);
            let player = NAME.wrapping_add(record);
            s.randomise_memory(seed ^ 0xADD6, player, RECORD);
            for (off, v) in [(0, x >> 1 & 1), (4, x >> 2 & 1), (5, x >> 3), (7, if x & 0x30 == 0 { NOBODY } else { of(s, seed as u32 % p.many) as u8 })] {
                wb(s, player + off, v);
            }
            (wb(s, WHO, who), wr(s, PRESSED.wrapping_add(buttons), p.pressed));
            if x & 8 != 0 {
                wb(s, MENU + 0x70, 0x80 | x >> 1);
            }
            if x % 4 == 2 {
                wr(s, BEGINS, 1);
            }
            wb(s, MENU + 0x50, x.rotate_left(3));
        }
        // The first initial there or not, whatever the second; the row on its way to the next or not.
        1 => {
            // (Or what is where a file after the last or before the first would be.)
            let at = if x % 3 == 0 { u32::MAX } else { p.file };
            wb(s, MENU + 0x50, x);
            wr(s, FILE, at);
            let file = (SAVED + 0x14).wrapping_add(RECORD.wrapping_mul(at));
            (wb(s, file, if x & 8 != 0 { 0 } else { b'K' }), wb(s, file + 1, if x & 16 != 0 { 0 } else { b'L' }));
            (wr(s, FADE + 0x34, p.at[0]), wr(s, HELD + 4 * u32::from(p.who), if x & 0xC0 == 0xC0 { 0x3_0000 } else { 0 }));
            // (A number that is neither 0 nor 1.)
            if x & 0x20 != 0 {
                wr(s, NUMBERS, u32::MAX);
            }
        }
        3 => (wr(s, 0x800A_23BC, u32::from(x & 7 != 0)), wb(s, 0x800A_23C0, 1)).0,
        4 => wf(s, TIME + 8, 0.0),
        // One pilot or none at all while the row is elsewhere; initials past 0x7F; nobody's file; a row further in than it goes.
        6 => {
            (wr(s, FADE + 0x2C, u32::from(x >> 2 & 1)), wr(s, FADE + 0x30, p.at[1]));
            wr(s, LAST, 9);
            wb(s, NAME + 7, of(s, 0) as u8);
            (wb(s, NAME + RECORD * u32::from(p.who) + 5, NOBODY), wr(s, BEGINS, u32::from(x & 0x10 != 0)));
            for k in 0..3 {
                wb(s, file + k, 0x80 | x.rotate_left(k));
            }
            // (The first of the pilots there are, or there would be.)
            if x & 0x20 != 0 {
                wb(s, file + 7, of(s, 0) as u8);
            }
            wf(s, FADE + 0xC, 1.1);
        }
        // The pod has no figure of its own; what is emptied for another pod isn't.
        7 => {
            let pod = word(s, SPINS);
            if pod != 0 && x & 1 == 0 {
                wr(s, pod + 0xEC, 0);
            }
            wr(s, 0x800A_21AC, 1);
            for a in (0x800A_F4C0..0x800A_F970u32).step_by(4).chain([0x8009_A2A0]) {
                wr(s, a, 0x8014_2000 + (a & 0xFF0));
            }
        }
        // A file before the first.
        8 => (wr(s, FILE, u32::MAX), wb(s, SAVED - RECORD + 0x1B, if x & 1 == 0 { NOBODY } else { x % 23 })).0,
        _ => {}
    }
}

/// The page 9 as it was, a pod with its parts there.
fn put_pick(c: &Choice, p: &Pick, on: bool) -> State {
    let mut c = c.clone();
    (c.c.none, c.c.bare, c.c.many) = (0, 0, MANY);
    c.texts %= 40;
    let seed = c.seed;
    let next = if p.goes == 5 { p.next } else { 2 };
    let mut s = put_choice(&c, (9, next, 3, 0, on));
    put_hangar(&mut s, seed);
    put_ends(&mut s);
    put_stack(&mut s, seed);
    put_saving(&mut s);
    // The heap in the menus: the third level is theirs, a pod above it.
    let cursor = word(&s, CURSORS);
    for (a, v) in [(LEVEL, 3), (CURSORS + 4, cursor), (CURSORS + 8, cursor + 0x1000), (CURSORS + 0xC, cursor + 0x2000), (0x800A_68A0, 1)] {
        wr(&mut s, a, v);
    }
    // What plays by a pilot's number: one animation.
    let animation = DATA + 0x200;
    let list = DATA + 0x3E0;
    (wr(&mut s, 0x8011_A780, list), wr(&mut s, list, animation), wr(&mut s, list + 4, 0));
    // The pilots there are, in order.
    for k in 0..23 {
        let pilot = if k < p.many { (k * 7 + seed as u32 % 23) % 23 } else { u32::MAX };
        (wr(&mut s, PILOTS + 8 * k, pilot), wr(&mut s, PILOTS + 8 * k + 4, 0xFF00_0000));
    }
    let of = |s: &State, k: u32| word(s, PILOTS + 8 * k);
    for (k, &pilot) in (0..).zip(&p.saved) {
        // (A file without a pilot has no initials either.)
        let file = SAVED + 0x14 + RECORD * k;
        s.randomise_memory(seed ^ 0xADD4 ^ u64::from(k), file, RECORD);
        for i in 0..3 {
            wb(&mut s, file + i, if pilot.is_some() || seed >> (50 + k) & 1 != 0 { b'A' + (seed.rotate_left(5 * k + i) as u8 % 26) } else { 0 });
        }
        wb(&mut s, file + 7, pilot.unwrap_or(NOBODY));
        let player = NAME + RECORD * k;
        s.randomise_memory(seed ^ 0xADD5 ^ u64::from(k), player, RECORD);
        (wb(&mut s, player, if seed >> (54 + k) & 1 != 0 { b'B' } else { 0 }), wb(&mut s, player + 4, (seed >> (58 + k)) as u8 & 1), wb(&mut s, player + 5, (seed >> (2 * k)) as u8 % 5));
        // (Nobody yet, or one of those there are.)
        let own = if seed >> (30 + k) & 3 == 0 { NOBODY } else { of(&s, (seed >> (5 * k)) as u32 % p.many) as u8 };
        wb(&mut s, player + 7, own);
        for r in [file, player] {
            for i in 0..7 {
                (wb(&mut s, r + 0x1D + i, seed.rotate_right(7 * k + i) as u8 % 6), wb(&mut s, r + 0x24 + i, seed.rotate_right(9 * k + i) as u8));
            }
        }
    }
    let shown = match p.kind {
        0 => p.saved.get(p.file as usize).copied().flatten().map_or(u32::MAX, u32::from),
        _ => of(&s, p.at[0]),
    };
    let there = if p.same { shown } else { (seed >> 20) as u32 % 23 };
    if !p.pod {
        wr(&mut s, SPINS, 0);
    }
    for (a, v) in [
        (MENU + 0x10, p.kind), (MENU + 0xC, p.from), (GOES, p.goes), (BEGUN, u32::from(p.begun)), (LOADED, there), (FILE, p.file), (LIGHT, (seed as u8 as f32).to_bits()), (LAST, 4), (NUMBERS, u32::from(p.numbers)), (SHOWN, there), (ANGLE, p.angle.to_bits()),
        (FADE, p.slide.to_bits()), (FADE + 0xC, p.row.to_bits()), (FADE + 0x18, 0), (FADE + 0x1C, 0), (FADE + 0x2C, p.many), (FADE + 0x30, p.at[0]), (FADE + 0x34, if seed & 0x300 == 0 { p.at[1] } else { p.at[0] }), (FADE + 0x3C, (seed >> 11) as u32 & 1),
        (PAGE_NEXT, if p.goes == 0 { u32::MAX } else { p.next }), (KEEPS, p.keeps),
    ] {
        wr(&mut s, a, v);
    }
    for (off, v) in [(0x6F, p.who), (0x70, p.players), (0x50, (seed >> 44) as u8 % 5)] {
        wb(&mut s, MENU + off, v);
    }
    wr(&mut s, PRESSED + 4 * u32::from(p.who), p.pressed);
    put_odd(&mut s, p, seed);
    // What the numbers show.
    for k in 0..28 {
        wf(&mut s, 0x8011_9838 + 4 * k, f32::from(seed.rotate_left(3 * k) as u16) / 65536.0);
    }
    for k in 0..7 {
        wh(&mut s, 0x8011_9898 + 2 * k, (seed >> k) as u16 & 1);
    }
    put_saved(&mut s);
    s
}

const TYPED_LAST: u32 = 0x800A_2514;

const SLIDE_WAY: u32 = 0x800A_219C;

const SLIDE: u32 = 0x800D_6CC0;

/// The same memory but for the stack.
fn same(after: &State, want: &State) -> Result<(), TestCaseError> {
    let differs = (0x8000_0000..0x8080_0000u32).step_by(4).find(|&a| word(after, a) != word(want, a) && !(SP_AT - 0x1000..SP_AT + 0x10).contains(&a));
    prop_assert_eq!(differs.map(|a| (a, word(after, a), word(want, a))), None);
    Ok(())
}

const OFFERED: u32 = 0x8011_98A8;

const PARTS_LAST: u32 = 0x8011_A26C;

const PART_AT: u32 = 0x8011_A270;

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
        (prop::bool::weighted(0.3), prop::bool::weighted(0.2), prop::bool::weighted(0.2), [prop_oneof![1 => Just(0.0f32), 2 => 0.0f32..1.5], prop_oneof![1 => Just(0.0f32), 2 => -1.0f32..1.0]]),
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

/// The angle and the fraction that go on with the frames.
const TURNS: u32 = 0x800A_4B50;
const FRACTION: u32 = 0x800A_4B54;
/// How dark it is on the way out, and how light still on the way in.
const DARK: u32 = 0x800A_25FC;
const DAWN: u32 = 0x800A_2604;
/// The page 0x10's: its time, how fast each of the three turns, how far, which shot.
const SHOT_TIME: u32 = 0x800D_7124;
/// The page 0xF's time, the page 0x11's.
const FACES: u32 = 0x800D_70D0;
const FLIGHT: u32 = 0x800D_7148;

#[derive(Clone, Debug)]
struct Whole {
    c: Choice,
    p: Pick,
    x: Sale,
    page: u32,
    scene: u32,
    on: bool,
    flags: u32,
    keeps: u32,
    dark: f32,
    dawn: f32,
    turns: f32,
    fraction: f32,
    way: u16,
    slides: u16,
    figures: [bool; 5],
    typed: i32,
    line: u8,
}

fn whole() -> BoxedStrategy<Whole> {
    (
        (choice(), pick(), sale()),
        (0u32..19, prop_oneof![2 => Just(3u32), 3 => 0u32..4], prop::bool::weighted(0.95), any::<u32>(), prop_oneof![2 => Just(0u32), 1 => Just(1u32), 1 => Just(u32::MAX)]),
        (0.0f32..255.0, prop_oneof![1 => Just(0.0f32), 1 => 0.0f32..255.0], prop_oneof![2 => 0.0f32..360.0, 1 => 355.0f32..360.0], prop_oneof![3 => 0.0f32..1.0, 1 => 1.0f32..4.0]),
        (prop_oneof![2 => Just(0u16), 5 => 1u16..8], prop_oneof![5 => Just(0u16), 1 => Just(1u16), 1 => Just(0xFFFFu16)], prop::array::uniform5(prop::bool::weighted(0.7)), -1i32..3, 0u8..4),
    )
        .prop_map(|((c, p, x), (page, scene, on, flags, keeps), (dark, dawn, turns, fraction), (way, slides, figures, typed, line))| Whole {
            c, p, x, page, scene, on, flags, keeps, dark, dawn, turns, fraction, way, slides, figures, typed, line,
        })
        .boxed()
}

/// What the scene is that a page is over: the pages of the hangar and the shop have their own.
fn scene_of(w: &Whole) -> u32 {
    match w.page {
        3 => w.scene,
        4 => 1,
        7 => 0,
        8 => 2,
        _ => 3,
    }
}

fn put_whole(w: &Whole) -> State {
    let mut w = w.clone();
    let scene = scene_of(&w);
    let seed = w.c.seed;
    // (Nobody goes on to another page: what a page does with its buttons is its own test's.)
    w.c.begins &= !matches!(w.page, 4 | 7 | 8) && scene == 3;
    w.c.pressed = w.c.pressed.map(|k| if scene == 3 && w.keeps == 0 { k } else { 0 });
    w.c.waits = 0;
    (w.x.next, w.x.slides) = (None, 0);
    let mut s = match w.page {
        9 => put_pick(&w.c, &w.p, true),
        3 | 4 | 7 | 8 if scene != 3 => put_sale(&w.c, &mut w.x, (w.page, scene, true)),
        _ => {
            let mut c = w.c.clone();
            (c.c.none, c.c.bare, c.c.many) = (0, 0, MANY);
            let next = match w.page { 1 => 0x12, 2 | 12 => 9, 13 => 12, 3 => 9, _ => 1 };
            put_choice(&c, (w.page, next, 3, 0, true))
        }
    };
    if w.page != 9 {
        put_hangar(&mut s, seed);
        put_ends(&mut s);
        put_stack(&mut s, seed);
    }
    put_saving(&mut s);
    // The camera's matrices: numbers.
    for k in 0..0x70 {
        let x = f32::from(seed.rotate_left(7 * k + 1) as i16) / 32768.0;
        wf(&mut s, 0x8011_8D20 + 4 * k, if k % 16 < 12 { x } else { 300.0 * x });
    }
    // The hall behind the menus: the figure 4's nodes.
    let hall = DATA + 0x7C00;
    for k in 0..12 {
        wr(&mut s, hall + 4 * k, pod_part(40 + k));
        put_part(&mut s, seed, 40 + k, match k { 0 => 0x5064, 5 => 0xD064, _ => 0x3064 }, k % 3);
    }
    // (The first is a group with the first door in it; the pair is the element 0x1C's.)
    (wr(&mut s, pod_part(40) + 0x80, pod_part(45)), wr(&mut s, pod_part(45) + 0xC, 0));
    (wr(&mut s, figure_at(0x1C) + 0x30, hall + 0x24), wf(&mut s, figure_at(0x1C) + 0x94, 1.0 + (seed & 0xFF) as f32 / 256.0));
    for k in 0..16 {
        wf(&mut s, 0x8011_C800 + 4 * k, f32::from(seed.rotate_left(9 * k + 2) as i16) / 546.0);
    }
    for (a, v) in [(0x8011_A240, (60.0 * w.turns / 360.0).to_bits()), (0x8011_A244, seed as u32 >> 3 & 1), (0x8011_A248, seed as u32 >> 4 & 1), (0x8011_A24C, w.dawn.to_bits()), (0x800A_5B40, w.turns.to_bits())] {
        wr(&mut s, a, v);
    }
    (wr(&mut s, hall + 0x30, u32::MAX), wr(&mut s, hall + 0x34, 0));
    wr(&mut s, figure_at(4) + 0x30, hall);
    wr(&mut s, 0x800A_5B3C, u32::from(seed & 1 != 0).wrapping_sub(1));
    // Each page's own things.
    let share = |k: u32| f32::from(seed.rotate_right(9 * k) as u16) / 65536.0;
    for (a, v) in [
        (TYPED_LAST, w.typed as u32), (0x800A_23C4, 0), (0x800A_23C8, 0), (0x800A_2388, 1), (0x800A_497C, seed as u32 % 3), (0x800A_22E4, 9.0f32.to_bits()), (0x800A_2520, seed as u32 % 6), (0x800A_25F4, 1),
        (SHOT_TIME, (20.0 * share(1)).to_bits()), (FACES, (5.0 * share(2)).to_bits()), (FACES + 4, 0), (FACES + 8, 1), (FLIGHT, (12.0 * share(3)).to_bits()), (FLIGHT + 4, seed as u32 >> 7 & 1),
        (0x800A_2378, (3.0 * share(4)).to_bits()), (0x800A_237C, (255.0 * share(5)).to_bits()), (0x800A_2384, 0), (0x800A_256C, 0), (0x800A_4BF4, 1.0f32.to_bits()), (0x800A_4BE8, 3), (0x800A_2190, 1), (0x800A_2194, 2), (0x800A_2538, u32::MAX),
    ] {
        wr(&mut s, a, v);
    }
    for k in 0..0x10 {
        (wf(&mut s, FACES + 0x10 + 4 * k, 90.0 * share(k)), wf(&mut s, FLIGHT + 8 + 4 * k.min(5), 90.0 * share(k + 2)), wf(&mut s, 0x800D_7128 + 4 * k.min(6), 90.0 * share(k + 5)));
    }
    for k in 0..20 {
        wf(&mut s, 0x800D_6C20 + 4 * k, 90.0 * share(k));
    }
    for k in 0..12 {
        (wb(&mut s, 0x800D_7390 + k, if k < 4 { k as u8 } else { 0xFF }), wb(&mut s, 0x800D_70B8 + k, k as u8 & 7));
    }
    for (a, v) in [(0x800A_2390, 4), (0x800A_238C, w.line), (0x800A_251C, 8), (0x800D_7144, seed as u8 % 7), (0x800A_2374, seed as u8 % 3), (0x800A_2380, 0), (0x800D_73E4, w.c.track % 8), (0x800D_73E5, w.c.circuit), (MENU + 0x60, 1), (MENU + 0x5F, w.line)] {
        wb(&mut s, a, v);
    }
    // The pods as they came in, for the page of who won what: times, places, whose.
    if w.page == 5 {
        let pods = 1 + (seed >> 9) as u32 % 12;
        for k in 0..12 {
            let (pod, who) = (0x8011_8F90 + 0x88 * k, DATA + 0x7E00 + 8 * k);
            (wr(&mut s, pod + 0x18, who), wr(&mut s, who, seed.rotate_left(7 * k) as u32 % 23));
            (wh(&mut s, pod + 0x5C, 1 + k as u16), wh(&mut s, pod + 0x5E, 0));
            // (As they are once the page has begun: in order.)
            wr(&mut s, 0x800D_73A8 + 4 * k, 0x8011_8F90 + 0x88 * (k + (seed >> 34) as u32 % pods) % (0x88 * pods));
            for i in 0..6 {
                wf(&mut s, pod + 0x60 + 4 * i, 20.0 + 200.0 * share(k + 3 * i));
            }
        }
        (wb(&mut s, MENU + 0x71, pods as u8), wb(&mut s, MENU + 0x70, pods.min(2) as u8), wr(&mut s, 0x800A_4BE0, 0));
        (wh(&mut s, 0x800A_2558, (seed >> 21) as u16 & 0xF), wb(&mut s, 0x800A_255C, 1 + (seed >> 26) as u8 % 5), wr(&mut s, 0x800A_4BBC, (seed >> 29) as u32 & 1), wb(&mut s, 0x800D_73DC, (seed >> 30) as u8 % 7));
        wf(&mut s, 0x800D_73D8, 0.0);
    }
    // (The page 0x12's: whom it is about (not the hall, the element 4), how long yet, how far it is.)
    if w.page == 18 {
        (wr(&mut s, MENU + 0x40, 5 + (seed as u32 >> 5) % 16), wf(&mut s, 0x800A_2584, 3.0 * share(6) - 0.5), wr(&mut s, 0x800D_6CD0, seed as u32 >> 9 & 7), wb(&mut s, 0x800D_6CD4, (seed >> 14) as u8 & 7), wr(&mut s, 0x800A_4BBC, (seed >> 13) as u32 & 1));
    }
    // (It can go on to the page 9, whose figure 4 is another: the hall is known by then.)
    if w.page == 18 {
        wr(&mut s, 0x800A_5B3C, 0);
        let who = word(&s, MENU + 0x40);
        wf(&mut s, figure_at(who) + 0xBC, 40.0 * share(12));
        for k in 0..3 {
            wf(&mut s, MENU + 0x44 + 4 * k, 100.0 * share(k + 13) - 50.0);
        }
        // (Its model: a node, and another to go before it or none.)
        let model = DATA + 0x7F00;
        for k in 52..54 {
            put_part(&mut s, seed, k, 0x3064, k % 3);
        }
        (wr(&mut s, model, pod_part(52)), wr(&mut s, model + 4, if seed >> 50 & 1 == 0 { pod_part(53) } else { 0 }), wr(&mut s, model + 8, 0), wr(&mut s, model + 0xC, u32::MAX), wr(&mut s, model + 0x10, 0));
        let at = MODELS + 4 * word(&s, MENU + 0x40);
        wr(&mut s, at, model);
    }
    // (The page 0x10's: who won.)
    if w.page == 16 {
        wb(&mut s, MENU + 0xCC, w.c.pilot);
    }
    // The hints: how light, how long.
    (wf(&mut s, MENU + 0x54, 255.0 * share(7)), wf(&mut s, MENU + 0x58, share(8)), wh(&mut s, 0x800A_2620, seed as u16 % 3));
    // The menu's: which page, the figures behind it, what is on.
    let figure = |k: usize| if w.figures[k] { pod_part(56 + k as u32) } else { 0 };
    for k in 0..5 {
        put_part(&mut s, seed, 56 + k, 0x3064, k % 3);
        // (Shown so far or not.)
        wr(&mut s, pod_part(56 + k) + 4, seed.rotate_left(7 * k) as u32);
    }
    let lamp = DATA + 0x7D00;
    (wr(&mut s, lamp + 8, figure(3)), wr(&mut s, 0x8011_A510, lamp));
    (wr(&mut s, lamp, pod_part(60)), wr(&mut s, lamp + 4, 0), wr(&mut s, lamp + 0xC, u32::MAX), wr(&mut s, lamp + 0x10, 0));
    if w.page != 9 {
        wr(&mut s, MENU + 0x10, w.x.known.into());
        wr(&mut s, MENU + 0xC, 9);
    }
    for (a, v) in [
        (MENU + 8, w.page), (MENU + 0x38, scene), (MENU + 0x20, figure(0)), (MENU + 0x24, figure(1)), (MENU + 0x2C, figure(2)), (MENU + 0x28, figure(4)), (MENU + 0x30, figure(0)), (MENU + 0x34, match w.page { 4 => 3 + seed as u32 % 16, 8 | 3 => 0x14, _ => 1 }),
        (MENU + 0x14, w.flags & !1 | u32::from(w.on)), (KEEPS, w.keeps), (DARK, w.dark.to_bits()), (DAWN, w.dawn.to_bits()), (0x800A_2600, 3), (0x800A_2608, 1), (0x800A_260C, 0),
        (TURNS, w.turns.to_bits()), (FRACTION, w.fraction.to_bits()), (0x8009_A2B8, w.flags >> 5 & 1), (0x800A_4BD8, 0),
        // (No frame of sound for long, but the time is seen to.)
        (0x800A_26A0, 0), (0x800A_26A4, 0), (0x800A_26B0, 0x7FFF), (0x800A_26B4, 0),
    ] {
        wr(&mut s, a, v);
    }
    (wh(&mut s, SLIDE_WAY, w.slides), wh(&mut s, WAY, w.way));
    // (A page with nothing of its own, no time gone by, the angle and the fraction just at their ends.)
    if matches!(w.page, 6 | 10 | 11) && w.flags & 0x300 == 0 {
        wf(&mut s, TIME + 8, 0.0);
        (wf(&mut s, TURNS, 360.0), wf(&mut s, FRACTION, 1.0));
    }
    for p in 0..4 {
        wr(&mut s, 0x800D_7710 + 4 * p, 0);
    }
    put_saved(&mut s);
    s
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1536))]

    /// Any page but the one that begins a race.
    #[test]
    fn func_8004A880(mut w in whole()) {
        if w.page == 14 {
            w.page = 10;
        }
        let _d = doubles(w.c.seed);
        let s = put_whole(&w);
        let after = run("func_8004A880", misc::func_8004A880, &s)?;
        if !w.on {
            // (But for the time, where there is sound.)
            return if word(&s, 0x8009_A2B8) == 0 { same(&after, &s) } else { Ok(()) };
        }
        let dt = rf(&s, TIME + 8);
        let turned = rf(&s, TURNS) + dt * 40.0;
        prop_assert_eq!(rf(&after, TURNS), if turned > 360.0 { turned - 360.0 } else { turned });
        let fraction = rf(&s, FRACTION) + dt;
        prop_assert!((rf(&after, FRACTION) - (fraction - (fraction.ceil() - 1.0).max(0.0))).abs() < 1.0e-5);
        prop_assert!(rf(&after, FRACTION) <= 1.0);
        prop_assert_eq!(word(&after, MENU + 0x14) & 2, 0);
        if w.page == page_now(&after) && matches!(w.page, 0 | 6 | 10 | 11) {
            prop_assert_eq!(word(&after, KEEPS), if w.keeps == 1 && w.dawn == 0.0 { 0 } else { w.keeps });
        }
    }
}
