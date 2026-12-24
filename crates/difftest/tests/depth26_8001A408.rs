//! The menus' pages, game::misc: the title and its lines (func_8001A408), a player's initials (func_8001D05C), whether a
//! saved game is to be deleted (func_8001CCC4), the settings (func_8001E6C0) and what chooses between those and the main menu
//! (func_8001DD48). Recompiled C vs Rust with the callees as C, what the ROM holds from baserom.z64 (read at test time;
//! nothing ROM-derived is stored in the repository): registers and whole RDRAM (`compare`), and facts asserted beside.

// Tests are named after the functions (func_8001A408), capitals included.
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

// ---- the pages ----

/// The saved players, and those who play: 0x2C bytes each; a file's initials are at `+0x14`.
const RECORD: u32 = 0x2C;
/// Which player is at the page.
const WHO: u32 = MENU + 0x6F;
/// The controllers' messages: what is left of them, and the lock on the serial interface.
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

/// What saves: the queue the controllers' messages come on has some, the serial interface is free and has nothing in its place for the game's memory.
fn put_saving(s: &mut State, read: bool) {
    put_queue(s, PAD_QUEUE, 400, &[7; 390], 0x8014_1400);
    put_queue(s, ACCESS, 1, &[0], 0x8014_1F00);
    wr(s, 0x800A_7EC0, 1);
    wr(s, PADS_READ, u32::from(!read));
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

/// The texts put on the screen since: where, and what.
fn texts(s: &State, after: &State) -> Vec<([i16; 2], String)> {
    (word(s, 0x800A_4970)..word(after, 0x800A_4970))
        .map(|k| ([half(after, 0x8011_6550 + 4 * k), half(after, 0x8011_6552 + 4 * k)], text_at(after, 0x8011_4550 + 0x80 * k)))
        .collect()
}

fn text_at(s: &State, a: u32) -> String {
    (0..0x80).map(|k| byte(s, a + k)).take_while(|&b| b != 0).map(char::from).collect()
}

/// Which player is there, and what they press and hold.
fn put_keys(s: &mut State, who: u8, pressed: u32, held: u32) {
    wb(s, WHO, who);
    (wr(s, PRESSED + 4 * u32::from(who), pressed), wr(s, HELD + 4 * u32::from(who), held));
}

fn keys(some: &'static [u32]) -> BoxedStrategy<u32> {
    prop_oneof![2 => Just(0u32), 5 => prop::sample::select(some), 1 => any::<u32>()].boxed()
}

const DELETE_LINE: u32 = 0x800A_23BC;
const DELETE_AGAIN: u32 = 0x800A_23C0;

const TYPED: u32 = 0x800A_2508;
const TYPED_LAST: u32 = 0x800A_2514;
const SECRET: u32 = 0x800A_23C4;
const SECRETS_SO_FAR: u32 = 0x800A_23C8;
const SECRET_TABLE: u32 = 0x800A_23CC;
const SPINS: u32 = 0x8011_A544;

proptest! {
    #![proptest_config(ProptestConfig::with_cases(768))]

    /// `DELETE` or `CANCEL`, twice.
    #[test]
    fn func_8001CCC4(mut c in choice(), file in 0u32..5, (line, again) in (any::<bool>(), any::<bool>()), who in 0u8..4, (pressed, held) in (keys(&[1, 2, 1, 3]), keys(&[0x4000, 0x8000, 0xC000])), read in prop::bool::weighted(0.8), initials in prop::array::uniform3(b'A'..=b'Z')) {
        let _d = doubles(c.seed);
        c.texts %= 40;
        let mut s = put_choice(&c, (9, 9, 3, 0, true));
        put_saving(&mut s, read);
        put_keys(&mut s, who, pressed, held);
        wr(&mut s, DELETE_LINE, u32::from(line));
        wb(&mut s, DELETE_AGAIN, u8::from(again));
        wr(&mut s, MENU + 0x10, 3);
        for (k, &b) in (0..).zip(&initials) {
            wb(&mut s, SAVED + RECORD * file + 0x14 + k, b);
        }
        s.ctx.gpr[A1] = u64::from(file);
        put_saved(&mut s);
        let after = run("func_8001CCC4", misc::func_8001CCC4, &s)?;
        let said = texts(&s, &after);
        prop_assert_eq!(said.len(), if again { 6 } else { 3 });
        let name: String = initials.iter().copied().map(char::from).collect();
        prop_assert_eq!(said[0].1.contains(&name), file < 4 || said[0].1.contains(&name));
        let [now, asked, page] = [word(&after, DELETE_LINE), u32::from(byte(&after, DELETE_AGAIN)), word(&after, MENU + 0x10)];
        let deletes = pressed & 1 != 0 && line && again;
        prop_assert_eq!(after.ctx.gpr[V0], u64::from(deletes));
        let want = match pressed & 3 {
            1 | 3 => if again || !line { [u32::from(line && !again), 0, 0] } else { [0, 1, 3] },
            2 => [0, 0, 0],
            _ => [u32::from((line || held & 0x4000 != 0) && held & 0x8000 == 0), u32::from(again), 3],
        };
        prop_assert_eq!([now, asked, page], want);
        for k in 0..4 {
            let pilot = SAVED + RECORD * k + 0x1B;
            if deletes && k == file {
                prop_assert_eq!(byte(&after, pilot), 0xFF);
            } else if !(deletes && file == 4) {
                prop_assert_eq!(byte(&after, pilot), byte(&s, pilot));
            }
        }
    }

    /// Bytes no saved game has: a player that is negative, a byte for the second question that is neither 0
    /// nor 1, initials past 0x7F.
    #[test]
    fn func_8001CCC4_bytes(mut c in choice(), file in 0u32..5, line: bool, again in prop_oneof![2 => Just(1u8), 1 => 2u8..128, 3 => 128u8..=255], who in prop_oneof![1 => 0u8..4, 2 => 0x80u8..=0xFF], (pressed, held) in (keys(&[1, 1, 2, 3]), keys(&[0x4000, 0x8000, 0xC000])), initials: [u8; 3]) {
        let _d = doubles(c.seed);
        c.texts %= 40;
        let mut s = put_choice(&c, (9, 9, 3, 0, true));
        put_saving(&mut s, true);
        wb(&mut s, WHO, who);
        let at = (4 * i32::from(who as i8)) as u32;
        (wr(&mut s, PRESSED.wrapping_add(at), pressed), wr(&mut s, HELD.wrapping_add(at), held));
        (wr(&mut s, DELETE_LINE, u32::from(line)), wb(&mut s, DELETE_AGAIN, again), wr(&mut s, MENU + 0x10, 3));
        for (k, &b) in (0..).zip(&initials) {
            wb(&mut s, SAVED + RECORD * file + 0x14 + k, b);
        }
        s.ctx.gpr[A1] = u64::from(file);
        put_saved(&mut s);
        let after = run("func_8001CCC4", misc::func_8001CCC4, &s)?;
        prop_assert_eq!(after.ctx.gpr[V0], u64::from(pressed & 1 != 0 && line));
    }

    /// A player's initials.
    #[test]
    fn func_8001D05C(mut c in choice(), from in prop_oneof![3 => Just(9u32), 2 => Just(5u32), 1 => prop::sample::select(vec![1u32, 12, 13])], on in prop::bool::weighted(0.8), (typed, letters) in (prop_oneof![2 => Just(-1i32), 3 => 0i32..2, 3 => Just(2i32)], prop::array::uniform3(b'A'..=b'Z')), at in prop_oneof![1 => Just(26u32), 1 => Just(53u32), 4 => 0u32..54],
                     (who, pressed) in (0u8..4, keys(&[1, 1, 2, 3])), (bits, debug, secret, far) in (any::<u32>(), prop::option::weighted(0.4, any::<bool>()), prop::option::weighted(0.8, any::<prop::sample::Index>()), 0u32..40), (keeps, spins, rich, kept) in (prop::bool::weighted(0.3), prop::bool::weighted(0.4), any::<bool>(), prop::option::weighted(0.6, 0u8..4)),
                     deaf in prop::bool::weighted(0.2)) {
        let _d = doubles(c.seed);
        c.texts %= 50;
        let mut s = put_choice(&c, (2, from, 3, 0, on));
        put_hangar(&mut s, c.seed);
        put_stack(&mut s, c.seed);
        // The camera behind them: a turn, a place.
        for k in 0..16 {
            let x = f32::from(c.seed.rotate_left(7 * k + 1) as i16) / 32768.0;
            wf(&mut s, 0x8011_8D20 + 4 * k, if k < 12 { x } else { 300.0 * x });
        }
        put_saving(&mut s, true);
        put_keys(&mut s, who, pressed, 0);
        if !spins {
            wr(&mut s, SPINS, 0);
        }
        for (a, v) in [(MENU + 0xC, from), (TYPED_LAST, typed as u32), (0x8011_A26C, 54), (0x8011_A270, at), (SECRETS_SO_FAR, far), (KEEPS, if keeps { u32::MAX } else { 0 }), (0x8009_B7D0, u32::from(rich)), (CHEATS, bits)] {
            wr(&mut s, a, v);
        }
        // Where along the table of the secret words it is: as a line of it says, whose letter is chosen then.
        let line = secret.map_or(0, |k| 3 * k.index(0x68) as u32);
        let [along, letter, next] = [0, 1, 2].map(|k| u32::from(byte(&s, SECRET_TABLE + line + k)));
        let mut at = at;
        if along != 0xFF && letter < 26 {
            wr(&mut s, SECRET, if secret.is_some() { along } else { bits >> 20 & 0x7F });
            if let (Some(true), true) = (debug, secret.is_some()) {
                at = letter + 27 * (c.seed as u32 & 1);
                wr(&mut s, 0x8011_A270, at);
            }
        }
        wr(&mut s, 0x800D_76F0, if debug.is_some() { bits | 0x100 } else { bits & !0x100 });
        // (The button for the letters isn't pressed, whatever else is.)
        let debug = debug.filter(|_| !deaf);
        wr(&mut s, 0x800D_7700, if debug.is_some() { bits | 0x40 } else if deaf { bits & !0x40 | 5 } else { bits });
        for k in 0..3 {
            let there = k <= typed;
            wb(&mut s, TYPED + k as u32, if there { letters[k as usize] } else { 0 });
            let record = NAME + RECORD * u32::from(who);
            wb(&mut s, record + k as u32, letters[2 - k as usize]);
            (wb(&mut s, record + 4, u8::from(kept.is_some())), wb(&mut s, record + 5, kept.unwrap_or(4)));
        }
        if rich && c.seed & 6 == 0 {
            for (k, b) in (0..).zip(*b"QAQ") {
                wb(&mut s, TYPED + k, b);
            }
        }
        put_saved(&mut s);
        let after = run("func_8001D05C", misc::func_8001D05C, &s)?;
        prop_assert!(word(&after, BEGINS) == 0 || pressed & 3 != 0 && on);
        if c.begins {
            return Ok(());
        }
        if debug == Some(true) && secret.is_some() && along != 0xFF && letter < 26 && along != 0x68 {
            // The letter goes to what was said, and the word goes on (from the first line that has both).
            let first = (0..0x68).map(|k| SECRET_TABLE + 3 * k).find(|&a| u32::from(byte(&s, a)) == along && u32::from(byte(&s, a + 1)) == letter);
            prop_assert!(first.is_some());
            if pressed & 1 == 0 && pressed & 2 == 0 {
                prop_assert_eq!(word(&after, SECRET), u32::from(byte(&s, first.unwrap() + 2)));
                prop_assert!(next <= 0xFF);
                prop_assert_eq!(word(&after, SECRETS_SO_FAR), if far < 30 { far + 1 } else { far });
            }
        }
        let last = word(&after, TYPED_LAST) as i32;
        let slid = word(&after, 0x8011_A270);
        match pressed & 3 {
            0 => prop_assert_eq!((last, page_now(&after)), (typed, 2)),
            2 if typed >= 0 => prop_assert_eq!((last, byte(&after, TYPED + typed as u32)), (typed - 1, 0)),
            2 => prop_assert_eq!((last, page_now(&after)), (-1, if from == 9 && on { 9 } else { 2 })),
            1 if slid % 27 == at % 27 && at % 27 < 26 && typed < 2 => {
                prop_assert_eq!((last, byte(&after, TYPED + (typed + 1) as u32)), (typed + 1, b'A' + (at % 27) as u8));
            }
            _ => {}
        }
        if pressed & 1 != 0 && typed == 2 {
            // Whole: to the player's record, and on.
            prop_assert_eq!((last, page_now(&after)), (-1, if on { from } else { 2 }));
            let record = NAME + RECORD * u32::from(who);
            prop_assert!((0..3).all(|k| byte(&after, record + k) == byte(&s, TYPED + k)));
        }
    }

    /// What the initials' page is seldom or never in: a secret word whole, a player that is negative and letters past
    /// 0x7F, a letter chosen outside of the row, no row, less typed than nothing, a pod about to have turned once.
    #[test]
    fn func_8001D05C_odd(mut c in choice(), (kind, x) in (prop_oneof![3 => Just(0u8), 5 => 1u8..6], any::<u32>()), typed in -1i32..3, letters: [u8; 3], at in 0u32..54, (who, pressed) in (0u8..4, keys(&[1, 1, 2, 3])), (keeps, turn, still) in (any::<bool>(), prop_oneof![1 => Just(-360.0f32), 1 => -360.0f32..-359.0, 1 => -400.0f32..0.0], any::<bool>())) {
        let _d = doubles(c.seed);
        c.texts %= 50;
        let mut s = put_choice(&c, (2, 9, 3, 0, true));
        put_hangar(&mut s, c.seed);
        put_stack(&mut s, c.seed);
        for k in 0..16 {
            let x = f32::from(c.seed.rotate_left(7 * k + 1) as i16) / 32768.0;
            wf(&mut s, 0x8011_8D20 + 4 * k, if k < 12 { x } else { 300.0 * x });
        }
        put_saving(&mut s, true);
        // (Not one whose record would be a saved player's.)
        let who = if kind == 1 { 0x80 | x as u8 % 80 } else { who };
        let [record, at_keys] = [RECORD, 4].map(|size| (size as i32 * i32::from(who as i8)) as u32);
        wb(&mut s, WHO, who);
        (wr(&mut s, PRESSED.wrapping_add(at_keys), pressed), wr(&mut s, HELD.wrapping_add(at_keys), 0));
        for (a, v) in [(MENU + 0xC, 9), (TYPED_LAST, typed as u32), (0x8011_A26C, 54), (0x8011_A270, at), (SECRETS_SO_FAR, x >> 8 & 31), (KEEPS, if keeps || kind == 1 { u32::MAX } else { 0 }), (0x8009_B7D0, 1), (0x800A_4BBC, 0)] {
            wr(&mut s, a, v);
        }
        let listens = kind == 0 || kind == 4;
        (wr(&mut s, 0x800D_76F0, if listens { 0x100 } else { 0 }), wr(&mut s, 0x800D_7700, 0x40));
        for (k, &b) in (0..).zip(&letters) {
            (wb(&mut s, TYPED + k, b), wb(&mut s, NAME.wrapping_add(record) + k, b.rotate_left(3)));
        }
        (wb(&mut s, NAME.wrapping_add(record) + 4, 0), wb(&mut s, NAME.wrapping_add(record) + 5, 4));
        match kind {
            0 => {
                // The end of the row says that the word is whole; any of those in the table, or none.
                let word = u32::from(byte(&s, SECRET_TABLE + 3 * (x >> 8) % 0x138 / 3 * 3 + 2));
                let word = [word, 0x50, 0x68, x >> 16 & 0x7F][[0, 0, 0, 0, 0, 1, 2, 3][x as usize & 7]];
                (wr(&mut s, 0x8011_A270, 26 + 27 * (x >> 3 & 1)), wr(&mut s, SECRET, word), wr(&mut s, CHEATS, if x & 0x30 == 0 { u32::MAX } else { x & x >> 7 }));
            }
            1 => {
                wb(&mut s, MENU + 0x70, if x & 0x100 != 0 { 0x80 | x as u8 } else { 2 });
                // (The file it goes to; the initials that are a secret themselves.)
                wb(&mut s, NAME.wrapping_add(record) + 4, (x >> 9) as u8 & 1);
                wb(&mut s, NAME.wrapping_add(record) + 5, (x >> 10) as u8 & 3);
                if x >> 12 & 3 == 0 {
                    wr(&mut s, TYPED_LAST, 2);
                    for (k, b) in (0..).zip(*b"QAQ") {
                        wb(&mut s, TYPED + k, b);
                    }
                }
            }
            2 => wr(&mut s, 0x8011_A270, (x % 0xC0).wrapping_sub(0x40)),
            3 => wr(&mut s, 0x8011_A26C, [0, 1, u32::MAX][x as usize % 3]),
            4 => (wr(&mut s, TYPED_LAST, -2i32 as u32 - (x & 1)), wr(&mut s, SECRETS_SO_FAR, -1i32 as u32 - (x >> 1 & 7))).0,
            _ => {
                wf(&mut s, 0x800A_2518, turn);
                if still {
                    wf(&mut s, TIME + 8, 0.0);
                }
            }
        }
        if kind != 5 {
            wr(&mut s, SPINS, 0);
        }
        put_saved(&mut s);
        let before = word(&s, CHEATS);
        let after = run("func_8001D05C", misc::func_8001D05C, &s)?;
        if kind == 0 && word(&after, CHEATS) != before {
            prop_assert_eq!([word(&after, SECRET), word(&after, SECRETS_SO_FAR)], [0; 2]);
        }
        if kind == 5 {
            let by = turn - (30.0 * f64::from(rf(&s, TIME + 8))) as f32;
            let now = rf(&after, 0x800A_2518);
            prop_assert!((now - by).abs() < 1e-3 && now >= -360.0 || (now - by - 360.0).abs() < 1e-3, "{} {} {}", turn, by, now);
        }
    }

    /// The settings.
    #[test]
    fn func_8001E6C0(mut c in choice(), line in 0u32..6, (music, sound) in (prop_oneof![1 => Just(0u8), 1 => Just(255u8), 1 => 0u8..6, 1 => 250u8..255, 2 => any::<u8>()], prop_oneof![1 => Just(0u8), 1 => Just(255u8), 1 => 0u8..6, 1 => 250u8..255, 2 => any::<u8>()]), (bits, whole) in (any::<u32>(), prop::bool::weighted(0.6)),
                     (pressed, held) in (prop::array::uniform4(prop_oneof![2 => Just(0u32), 1 => prop::sample::select(vec![0x4000u32, 0x8000, 0x1_0000, 0x2_0000, 0x1_4000, 0x2_8000]), 1 => any::<u32>().prop_map(|x| x & !3)]), prop::array::uniform4(prop_oneof![1 => Just(0u32), 3 => prop::sample::select(vec![0x1_0000u32, 0x2_0000, 0x3_0000]), 1 => any::<u32>()])), leaves in prop::option::weighted(0.15, (0usize..4, 1u32..4)), used in 0u32..12,
                     (odd, second, size) in (prop::option::weighted(0.05, -128i8..=0), prop::bool::weighted(0.1), prop_oneof![3 => Just(0x80_0000u32), 1 => 0x80_0000u32..=u32::MAX])) {
        let _d = doubles(c.seed);
        c.texts %= 40;
        (c.pressed, c.held) = (pressed, held);
        if let Some((k, by)) = leaves {
            c.pressed[k] |= by;
        }
        let mut s = put_choice(&c, (3, 3, 3, 0, true));
        put_saving(&mut s, true);
        // (No players, or fewer: nobody's buttons count. A frame of a second: a volume gets just as far as it can.)
        let players = odd.unwrap_or(c.players as i8);
        if second {
            wf(&mut s, TIME + 8, 1.0);
        }
        (wb(&mut s, SAVED + 6, music), wb(&mut s, SAVED + 5, sound), wb(&mut s, MENU + 0x70, players as u8));
        for (a, v) in [(SAVED + 8, bits), (0x800A_2520, line), (0x800A_4BB4, used), (MENU + 0x10, 1), (0x8000_0318, if whole { size } else { 0x40_0000 })] {
            wr(&mut s, a, v);
        }
        put_saved(&mut s);
        let after = run("func_8001E6C0", misc::func_8001E6C0, &s)?;
        // What is written: the volumes by a bar unless they are off.
        let said = texts(&s, &after);
        let off = usize::from(music == 0) + usize::from(sound == 0);
        prop_assert_eq!(said.len(), 9 + off);
        prop_assert_eq!(word(&after, 0x800A_4BB4), used + 2);
        let mut line = line as i32;
        let (mut bits, mut volumes) = (bits, [f64::from(music), f64::from(sound)]);
        let far = 255.0 * f64::from(rf(&s, TIME + 8));
        let mut left = false;
        for p in 0..players.max(0) as usize {
            let (pressed, held) = (c.pressed[p], c.held[p]);
            if pressed & 3 != 0 {
                left = true;
                break;
            }
            if pressed & 0x8000 != 0 {
                line = (line + 1) % 6;
            }
            if pressed & 0x4000 != 0 {
                line = (line - 1).rem_euclid(6);
            }
            if pressed & 0x3_0000 != 0 {
                bits ^= match line {
                    2 => 1,
                    3 => 2,
                    4 if whole => 0x10,
                    _ => 0,
                };
            }
            if let 0 | 1 = line {
                let v = &mut volumes[line as usize];
                if held & 0x2_0000 != 0 && *v < 255.0 {
                    *v = (*v + far).min(255.0).trunc();
                }
                if held & 0x1_0000 != 0 && *v > 0.0 {
                    *v = (*v - far).max(0.0).trunc();
                }
            }
        }
        prop_assert_eq!(word(&after, 0x800A_2520), line as u32);
        prop_assert_eq!(word(&after, SAVED + 8), bits);
        prop_assert_eq!([byte(&after, SAVED + 6), byte(&after, SAVED + 5)].map(f64::from), volumes);
        prop_assert_eq!(word(&after, MENU + 0x10), u32::from(!left));
    }

    /// Those or the main menu.
    #[test]
    fn func_8001DD48(mut c in choice(), (kind, next) in (0u32..2, prop_oneof![2 => Just(u32::MAX), 1 => Just(9u32)]), many in 1u8..9) {
        let _d = doubles(c.seed);
        c.texts %= 40;
        let mut s = put_choice(&c, (3, 9, 3, 0, true));
        put_saving(&mut s, true);
        for (a, v) in [(MENU + 0x10, kind), (PAGE_NEXT, next), (0x800A_2520, c.seed as u32 % 6), (0x800A_4BB4, 3)] {
            wr(&mut s, a, v);
        }
        wb(&mut s, 0x800A_251C, many);
        for k in 0..12 {
            wb(&mut s, 0x800D_70B8 + k, (c.seed >> (4 * k)) as u8 & 7);
        }
        wb(&mut s, MENU + 0x5F, (c.seed >> 41) as u8 % many);
        let settings = kind == 1 && next == u32::MAX && !c.begins;
        put_saved(&mut s);
        let after = run("func_8001DD48", misc::func_8001DD48, &s)?;
        prop_assert_eq!(word(&after, 0x800A_4BB4), 3 + 2 * u32::from(settings));
        if c.begins && c.pressed == [0; 4] {
            prop_assert_eq!(word(&after, MENU + 0x10), 0);
        }
    }
}

const TITLE_LINES: u32 = 0x800D_7390;
const TITLE_MANY: u32 = 0x800A_2390;
const TITLE_LINE: u32 = 0x800A_238C;
const TITLE_IDLE: u32 = 0x800A_22E4;
const TITLE_WAY: u32 = 0x800D_7278;
const LANGUAGE: u32 = 0x800A_497C;
/// Which controllers there are, a bit each.
const PLUGGED: u32 = 0x800A_26D0;

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1024))]

    /// The title.
    #[test]
    fn func_8001A408(mut c in choice(), (lines, line, tongue) in (prop::collection::vec(prop_oneof![6 => 0u8..5, 1 => 5u8..9], 1..6), any::<prop::sample::Index>(), prop_oneof![6 => 0u32..3, 1 => Just(3u32)]), (way, idle, keeps) in (prop::array::uniform3(prop_oneof![1 => Just(0.0f32), 1 => 0.0f32..0.05, 2 => 0.0f32..2.0]), prop_oneof![1 => 0.0f32..0.05, 1 => 0.0f32..30.0], prop_oneof![4 => Just(0u32), 1 => Just(1u32), 1 => Just(u32::MAX)]),
                     (pressed, plugged) in ([keys(&[1, 0x200, 0x4000, 0x8000, 0x1_0000, 0x2_0000, 0x20, 0x201]), keys(&[1, 0x200, 0x4000, 0x8000, 0x1_0000, 0x2_0000, 0x20])], any::<u8>()), (wide, hidden, bits, known, ticks) in (prop::bool::weighted(0.2), prop::bool::weighted(0.1), any::<u32>(), any::<bool>(), 27u32..32), (first, second, odd) in (prop::bool::weighted(0.05), prop::bool::weighted(0.6), prop::option::weighted(0.25, (0u8..8, any::<u8>())))) {
        let _d = doubles(c.seed);
        c.texts %= 40;
        // (Its scene is made only once; who is in it is another test's.)
        (c.c.none, c.c.bare, c.c.many) = (0, 0, MANY);
        let mut s = put_choice(&c, (1, 1, 3, 0, true));
        put_saving(&mut s, true);
        (wr(&mut s, PRESSED, pressed[0]), wr(&mut s, PRESSED + 4, pressed[1]));
        let (mut lines, mut line) = (lines, line.index(12));
        if let Some((6, _)) = odd {
            (lines[0], line) = (4, 0);
        }
        let many = lines.len();
        for k in 0..12 {
            wb(&mut s, TITLE_LINES + k, lines.get(k as usize).copied().unwrap_or(0xFF));
        }
        let line = (line % many) as u8;
        (wb(&mut s, TITLE_MANY, many as u8), wb(&mut s, TITLE_LINE, line), wb(&mut s, MENU + 0x51, u8::from(wide)), wb(&mut s, PLUGGED, plugged));
        for (k, x) in (0..).zip(way) {
            wf(&mut s, TITLE_WAY + 4 * k, x);
        }
        // Seldom or never so: a count of frames below nothing; no lines, or more than there is room for (none is drawn
        // then) and any line chosen; the last frame it waits; half shown; times that are hundredths; a language that is
        // none; pods there.
        let (mut ticks, mut tongue, mut idle, mut keeps, mut hidden, mut line) = (ticks, tongue, idle, keeps, hidden, line);
        let time = rf(&s, TIME + 8);
        let (kind, x) = odd.unwrap_or((u8::MAX, 0));
        match kind {
            0 => ticks = -1i32 as u32 - u32::from(x),
            1 | 2 => {
                line = x;
                hidden |= kind == 1;
                (wb(&mut s, TITLE_LINE, line), wb(&mut s, TITLE_MANY, if kind == 1 { 0x80 | x.rotate_left(3) } else { 0 }));
            }
            3 => (idle, keeps) = (time, 0),
            4 => (wf(&mut s, TITLE_WAY, 1.5), wf(&mut s, TITLE_WAY + 4, 0.5)).0,
            5 => {
                wf(&mut s, TIME + 8, 0.0);
                for (k, by) in [(0, 100.0), (8, 320.0)] {
                    wf(&mut s, TITLE_WAY + k, f32::from(x) / by);
                }
            }
            6 => tongue = -2i32 as u32 - u32::from(x & 3),
            7 => {
                let list = word(&s, POOLS);
                let test = (0..).map(|k| word(&s, list + 4 * k)).take_while(|&p| p != 0).find(|&p| word(&s, p) == TEST);
                wr(&mut s, test.unwrap() + 8, 1);
            }
            _ => {}
        }
        wr(&mut s, 0x800D_749C, u32::from(second));
        for (a, v) in [(0x800A_2388, u32::from(!first)), (0x800A_2394, ticks), (KEEPS, keeps), (LANGUAGE, tongue), (TITLE_IDLE, idle.to_bits()), (0x800D_697C, bits & !0x1000 | u32::from(hidden) << 12), (0x800A_25F4, u32::from(known)), (CHEATS, bits), (PAGE_NEXT, u32::MAX)] {
            wr(&mut s, a, v);
        }
        put_saved(&mut s);
        let after = run("func_8001A408", misc::func_8001A408, &s)?;
        prop_assert_eq!([word(&after, 0x800A_2394), word(&after, 0x800A_2388)], [if (ticks as i32) < 30 { ticks.wrapping_add(1) } else { 0 }, 1]);
        if kind == 1 || kind == 2 {
            return Ok(());
        }
        let lines: Vec<u8> = if c.begins { (0..3 + u8::from(second)).collect() } else { lines };
        prop_assert_eq!(usize::from(byte(&after, TITLE_MANY)), lines.len());
        prop_assert!((0..).zip(&lines).all(|(k, &l)| byte(&after, TITLE_LINES + k) == l));
        let said = texts(&s, &after).len();
        // (The two signs are there once the title is.)
        let marks = usize::from(!wide) * (usize::from(rf(&after, TITLE_WAY) <= 0.0) + usize::from(rf(&after, TITLE_WAY + 8) <= 0.0));
        let more = usize::from(pressed[0] & 0x221 == 0x20 && bits & 0x40 != 0 && pressed[1] & 0x201 == 0);
        prop_assert!((0..=more).contains(&(said - marks - if hidden { 0 } else { lines.len() })), "{} {} {}", said, marks, more);
        if pressed[0] & 0x201 != 0 && line < 3 {
            let (who, cup, clock) = [(1, 1, 0), (1, 0, 0), (1, 0, 1)][line as usize];
            prop_assert_eq!([0x70, 0x6C, 0x6D].map(|off| byte(&after, MENU + off)), [who, cup, clock]);
            prop_assert_eq!([word(&after, PAGE_NEXT), word(&after, KEEPS)], [0x12, u32::MAX]);
        }
        if pressed[0] & 0x201 != 0 && line == 3 {
            prop_assert_eq!(word(&after, PAGE_NEXT), if second { 0x12 } else { u32::MAX });
        }
        if pressed == [0; 2] {
            prop_assert_eq!(byte(&after, TITLE_LINE), line);
            let left = if c.begins { 30.0 } else { idle } - rf(&s, TIME + 8);
            let goes = keeps == 0 && !c.begins && left <= 0.0;
            prop_assert_eq!(word(&after, KEEPS), if goes { u32::MAX } else if c.begins { 1 } else { keeps });
            prop_assert!(!goes || word(&after, MENU + 0x64) == 2);
        }
    }
}
