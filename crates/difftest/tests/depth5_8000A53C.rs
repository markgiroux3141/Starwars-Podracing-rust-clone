//! The sprites of a class drawn over the picture (func_8000A53C) and a menu's
//! cameras set up (func_80052A08), game::misc. Recompiled C vs Rust with the
//! callees as C, whole RDRAM and the registers `compare` checks; then what the
//! functions leave, by hand.

// Tests are named after the functions (func_8000A53C), capitals included.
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
        // A non-canonical `ra` (garbage in the high half): the frame's
        // `sw`/`lw` gives back the sign-extended low word.
        s.ctx.gpr[RA] ^= 0x5A5A_0000_0000_0000;
    }
    load_data(&mut s);
    s
}

/// The game's data segment (`0x80098000..0x800AE8B0`) as the ROM image has
/// it.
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

// ---- func_8000A53C: the sprites of a class drawn ----

const SPRITES_N: u32 = 0x8009_B774;
const SPRITES: u32 = 0x800D_3A90;
const HIDDEN: u32 = 0x8009_B7E8;
const LIST: u32 = 0x8037_0000;
const SPR: u32 = 0x8036_0000;
const TILES: u32 = 0x8036_0100;
const REC: u32 = 0x8036_1000;

#[derive(Clone, Debug)]
struct Sprite {
    flags: u32,
    at: [i16; 4],
    size: (f32, f32),
    angle: f32,
    rgba: [u8; 4],
    sprite: bool,
}

fn sprite() -> BoxedStrategy<Sprite> {
    let short = || prop_oneof![4 => -40i16..340, 1 => any::<i16>()];
    let size = || prop_oneof![3 => Just(1.0f32), 3 => 0.25f32..4.0, 1 => Just(0.0f32)];
    (prop_oneof![9 => any::<u32>().prop_map(|v| v | 0x20), 1 => any::<u32>()], prop::array::uniform4(short()), (size(), size()), -360.0f32..360.0, prop::array::uniform4(any::<u8>()), prop::bool::weighted(0.7))
        .prop_map(|(flags, at, size, angle, rgba, sprite)| Sprite { flags, at, size, angle, rgba, sprite })
        .boxed()
}

/// The list `picks` of the records; `slot` the mask word in the frame of the
/// listed sprites' drawer.
fn put_sprites(seed: u64, rs: &[Sprite], picks: &[usize], count: u32, slot: u32) -> State {
    let mut s = state(seed);
    s.randomise_memory(seed ^ 0x10, LIST, 0x4000);
    s.randomise_memory(seed ^ 0x11, SPR, 0x2000);
    let mut m = s.rdram.mem();
    for (i, r) in rs.iter().enumerate() {
        let a = REC + 0x20 * i as u32;
        for (k, v) in r.at.into_iter().enumerate() {
            m.write_u16(a + 2 * k as u32, v as u16);
        }
        for (off, v) in [(8, r.size.0), (0xC, r.size.1), (0x10, r.angle)] {
            m.write_f32(a + off, v);
        }
        m.write_u32(a + 0x14, r.flags);
        m.write_bytes(a + 0x18, &r.rgba);
        m.write_u32(a + 0x1C, if r.sprite { SPR } else { 0 });
    }
    for (k, &i) in picks.iter().enumerate() {
        m.write_u32(SPRITES + 4 * k as u32, REC + 0x20 * (i % rs.len()) as u32);
    }
    m.write_u32(SPRITES_N, count);
    m.write_u32(HIDDEN, 0);
    // A sprite of two 16 by 8 tiles.
    m.write_u16(SPR, 32);
    m.write_u16(SPR + 2, 8);
    m.write_u8(SPR + 4, (seed % 3) as u8);
    m.write_u16(SPR + 0xC, 2);
    m.write_u16(SPR + 0xE, 8);
    m.write_u32(SPR + 0x10, TILES);
    for k in 0..2u32 {
        m.write_u16(TILES + 8 * k, 16);
        m.write_u16(TILES + 8 * k + 2, 0);
        m.write_u32(TILES + 8 * k + 4, 0x8012_3450 + k);
    }
    m.write_u32(game::render::DL_HEAD, LIST);
    m.write_u32(SP_AT - 0x70 - 0x38 + 0x30, slot);
    drop(m);
    s
}

/// The sprite records, their number, and the screen's size.
const RECORDS: u32 = 0x800D_2190;
const RECORDS_N: u32 = 0x8009_B770;
const SCREEN: u32 = 0x8011_4470;
/// The colours after and before class 3's records; its two bars.
const AFTER: u32 = 0x8009_B77C;
const BEFORE: u32 = 0x8009_B780;
const BARS_ON: u32 = 0x8009_B778;
const BARS: [u32; 2] = [0x8009_B784, 0x8009_B788];

#[derive(Clone, Debug)]
struct Class {
    k: u64,
    /// The numbers of records and listed ones.
    count: u32,
    listed: u32,
    slots: [u32; 2],
    screen: [u16; 2],
    colours: [[u8; 4]; 2],
    bars: Option<[f32; 2]>,
}

fn class() -> BoxedStrategy<Class> {
    let alpha = || prop_oneof![1 => Just(0u8), 1 => Just(255u8), 2 => any::<u8>()];
    let colour = || (any::<[u8; 3]>(), alpha()).prop_map(|(c, a)| [c[0], c[1], c[2], a]);
    (
        (prop_oneof![3 => Just(3u64), 2 => 1u64..3, 1 => Just(0u64), 1 => (1u64..4).prop_map(|k| k | 1 << 32), 1 => any::<u32>().prop_map(sext)], prop_oneof![6 => 0u32..5, 1 => Just(u32::MAX)], prop_oneof![6 => 0u32..5, 1 => Just(u32::MAX)]),
        (prop::array::uniform2(prop_oneof![1 => Just(u32::MAX), 1 => any::<u32>()]), prop_oneof![2 => Just([320u16, 240]), 1 => (1u16..1000, 1u16..1000).prop_map(|(w, h)| [w, h])]),
        (prop::array::uniform2(colour()), prop::option::weighted(0.6, prop::array::uniform2(0.0f32..240.0))),
    )
        .prop_map(|((k, count, listed), (slots, screen), (colours, bars))| Class { k, count, listed, slots, screen, colours, bars })
        .boxed()
}

fn put_class(seed: u64, c: &Class, rs: &[Sprite], picks: &[usize]) -> State {
    let mut s = put_sprites(seed, rs, picks, c.listed, c.slots[1]);
    let mut m = s.rdram.mem();
    for i in 0..4 {
        for off in (0..0x20).step_by(4) {
            let v = m.read_u32(REC + 0x20 * (i % rs.len() as u32) + off);
            m.write_u32(RECORDS + 0x20 * i + off, v);
        }
    }
    m.write_u32(RECORDS_N, c.count);
    m.write_u16(SCREEN, c.screen[0]);
    m.write_u16(SCREEN + 2, c.screen[1]);
    m.write_bytes(BEFORE, &c.colours[0]);
    m.write_bytes(AFTER, &c.colours[1]);
    m.write_u32(BARS_ON, u32::from(c.bars.is_some()));
    for (a, x) in BARS.into_iter().zip(c.bars.unwrap_or([30.0, 200.0])) {
        m.write_f32(a, x);
    }
    m.write_u32(SP_AT - 0x70 + 0x5C, c.slots[0]);
    drop(m);
    s.ctx.gpr[A0] = c.k;
    s
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(768))]

    /// Every class, others (the frame's words as the masks); any colours,
    /// bars or none, any screen.
    #[test]
    fn func_8000A53C(seed: u64, c in class(), rs in prop::collection::vec(sprite(), 1..4), picks in prop::collection::vec(0usize..4, 5)) {
        run("func_8000A53C", misc::func_8000A53C, &put_class(seed, &c, &rs, &picks))?;
    }
}

/// How many rectangles class 3 fills by its colours and bars, and that the
/// others don't.
#[test]
fn func_8000A53C_fills() {
    // The rectangles' and the colours' commands (texture rectangles, 0xE4;
    // the primitive colour, 0xFA) in the list.
    let drawn = |c: &Class| {
        let s = put_class(4, c, &[Sprite { flags: 0, at: [0; 4], size: (1.0, 1.0), angle: 0.0, rgba: [255; 4], sprite: false }], &[0]);
        let after = run("func_8000A53C", misc::func_8000A53C, &s).unwrap();
        let end = word(&after, game::render::DL_HEAD);
        (LIST..end).step_by(8).filter(|&a| word(&after, a) >> 24 == 0xFA).map(|a| word(&after, a + 4)).collect::<Vec<_>>()
    };
    let c = Class { k: 3, count: 1, listed: 1, slots: [0; 2], screen: [320, 240], colours: [[1, 2, 3, 0]; 2], bars: None };
    let base = drawn(&c).len();
    for (before, after, bars, want) in [(9, 0, None, 1), (0, 9, None, 1), (255, 7, None, 2), (0, 0, Some([10.0, 220.0]), 2), (8, 9, Some([10.0, 220.0]), 4)] {
        let c = Class { colours: [[1, 2, 3, before], [4, 5, 6, after]], bars, ..c.clone() };
        assert_eq!(drawn(&c).len() - base, want, "{c:?}");
        assert_eq!(drawn(&Class { k: 1, ..c.clone() }).len(), base);
    }
    let all = drawn(&Class { colours: [[1, 2, 3, 8], [4, 5, 6, 9]], bars: Some([10.0, 220.0]), ..c });
    assert!([0x0102_0308, 0x0405_0609, 0xFF].iter().all(|x| all.contains(x)), "{all:X?}");
}

// ---- func_80052A08: a menu's cameras set up ----

const CAMERAS: u32 = 0x8012_0DF0;
const MENU: u32 = 0x8030_0000;
/// The players' words (the first 0 ends them), and the word that widens two.
const PLAYERS: u32 = 0x8011_B1BC;
const WIDER: u32 = 0x800A_52B8;

fn camera(i: u32) -> u32 {
    CAMERAS + 0x170 * i
}

#[derive(Clone, Debug)]
struct Setup {
    state: u32,
    what: u64,
    flags: u32,
    players: u32,
    wider: u32,
    hidden: u32,
}

fn setup() -> BoxedStrategy<Setup> {
    (
        prop_oneof![6 => 0u32..7, 1 => any::<u32>()],
        prop_oneof![2 => Just(0u64), 3 => 1u64..7, 1 => any::<u32>().prop_map(sext)],
        prop_oneof![3 => any::<u32>().prop_map(|x| x & !0x60), 1 => any::<u32>()],
        0u32..5,
        prop_oneof![1 => Just(0u32), 1 => any::<u32>()],
        prop_oneof![3 => Just(0u32), 1 => any::<u32>()],
    )
        .prop_map(|(state, what, flags, players, wider, hidden)| Setup { state, what, flags, players, wider, hidden })
        .boxed()
}

fn put_setup(seed: u64, c: &Setup) -> State {
    let mut s = state(seed);
    s.randomise_memory(seed ^ 0x2A08, MENU, 0x200);
    s.randomise_memory(seed ^ 0x2A09, CAMERAS, 4 * 0x170);
    s.randomise_memory(seed ^ 0x2A0A, SP_AT - 0x100, 0x100);
    for i in 0..4 {
        for (off, v) in [(0x134, 60.0), (0x138, 1.0), (0x13C, 0.0), (0x140, 1.0), (0x144, 9000.0), (0x148, 2.0), (0x150, 0.5)] {
            wf(&mut s, camera(i) + off, v);
        }
        for (k, v) in [0u32, 0, 320, 240].into_iter().enumerate() {
            wr(&mut s, camera(i) + 0x20 + 4 * k as u32, v);
        }
        wr(&mut s, PLAYERS + 4 * i, u32::from(i < c.players));
    }
    wr(&mut s, MENU + 0x1E0, c.state);
    wr(&mut s, MENU + 8, c.flags);
    wr(&mut s, WIDER, c.wider);
    wr(&mut s, HIDDEN, c.hidden);
    wr(&mut s, 0x8011_4470, 320 << 16 | 240);
    (s.ctx.gpr[A0], s.ctx.gpr[A1]) = (sext(MENU), c.what);
    s
}

/// The rectangle and the mode of a camera, and how wide it sees.
fn seen(s: &State, i: u32) -> ([u32; 4], i32, f32) {
    let c = camera(i);
    ([0x20, 0x24, 0x28, 0x2C].map(|off| word(s, c + off)), word(s, c + 4) as i32, rf(s, c + 0x134))
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1024))]

    /// Any state kept or new, up to four players.
    #[test]
    fn func_80052A08(seed: u64, c in setup()) {
        let after = run("func_80052A08", misc::func_80052A08, &put_setup(seed, &c))?;
        let state = if c.what != 0 { c.what as u32 } else { c.state };
        let want = match state {
            4 => 5,
            1 if c.flags & 0x60 == 0 => 0,
            x => x,
        };
        prop_assert_eq!(word(&after, MENU + 0x1E0), want);
    }
}

/// Each state's cameras.
#[test]
fn func_80052A08_states() {
    let go = |c: &Setup| run("func_80052A08", misc::func_80052A08, &put_setup(2, c)).unwrap();
    let c = Setup { state: 0, what: 0, flags: 0, players: 1, wider: 0, hidden: 0 };
    const FULL: [u32; 4] = [8, 8, 312, 232];
    for state in [0, 5] {
        let c = Setup { state, ..c.clone() };
        let s = put_setup(2, &c);
        assert_eq!(seen(&go(&c), 1), seen(&s, 1));
    }
    let after = go(&Setup { what: 1, ..c.clone() });
    assert_eq!((seen(&after, 1), seen(&after, 0).0, seen(&after, 2).1, rf(&after, MENU + 0x1E4)), ((FULL, 5, 100.0), FULL, -1, 0.0));
    let after = go(&Setup { state: 2, ..c.clone() });
    assert_eq!((seen(&after, 1), seen(&after, 0).0), (([8, 48, 312, 192], 5, 45.0), [8, 48, 312, 192]));
    for (state, clock) in [(3, None), (4, Some(1.0))] {
        for players in 0..4 {
            let after = go(&Setup { state, players, ..c.clone() });
            let one = seen(&after, 1);
            match players {
                2 => assert_eq!((one, seen(&after, 2)), (([8, 8, 312, 119], 7, 100.0), ([8, 121, 312, 232], 8, 100.0))),
                3 => assert_eq!((one.0, one.1), ([0, 0, 320, 240], 7)),
                _ => assert_eq!(one, (FULL, 7, 100.0)),
            }
            if let Some(x) = clock {
                assert_eq!(rf(&after, MENU + 0x1E4), x);
            }
        }
    }
    let after = go(&Setup { state: 3, players: 2, wider: 1, ..c.clone() });
    assert_eq!([1, 2].map(|i| seen(&after, i).2), [120.0; 2]);
    let after = go(&Setup { state: 2, flags: 0x20, ..c });
    assert_eq!(seen(&after, 1), (FULL, 7, 100.0));
}

// ---- func_800530CC: a race's start ----

const POD_TABLE: u32 = 0x8011_B1B8;
const TABLE_AT: u32 = 0x8031_0000;
const PODS: u32 = 0x8031_4000;
const START_TIMES: [u32; 2] = [0x800A_CE64, 0x800A_CE68];
const START_AT: u32 = 0x8009_B8C8;

#[derive(Clone, Debug)]
struct Start {
    setup: Setup,
    count: i32,
    there: Vec<bool>,
    flags: Vec<[u32; 2]>,
    cameras: bool,
}

/// The pool of the cameras' elements, and what takes their messages.
const CAMERA_POOL: u32 = 0x8030_3000;
const TOLD: u32 = 0x8005_F31C;

fn start() -> BoxedStrategy<Start> {
    (setup(), prop_oneof![1 => -2i32..1, 5 => 1i32..13], prop::collection::vec(prop::bool::weighted(0.8), 12), prop::collection::vec(prop::array::uniform2(any::<u32>()), 12), any::<bool>()).prop_map(|(setup, count, there, flags, cameras)| Start { setup, count, there, flags, cameras }).boxed()
}

fn put_start(seed: u64, c: &Start) -> State {
    let mut s = put_setup(seed, &c.setup);
    s.randomise_memory(seed ^ 0x30CC, TABLE_AT, 0x88 * 13);
    s.randomise_memory(seed ^ 0x30CD, RECORDS - 0x10, 0x40);
    wr(&mut s, POD_TABLE, TABLE_AT);
    for (k, (&there, f)) in c.there.iter().zip(&c.flags).enumerate() {
        let k = k as u32;
        wr(&mut s, TABLE_AT + 0x88 * k + 0x84, if there { PODS + 0x100 * k } else { 0 });
        wr(&mut s, PODS + 0x100 * k + 0x60, f[0]);
        wr(&mut s, PODS + 0x100 * k + 0x64, f[1]);
    }
    wr(&mut s, MENU + 0x1BC, c.count as u32);
    let d = CAMERA_POOL + 0x40;
    for (a, v) in [(0x800A_2170, CAMERA_POOL), (CAMERA_POOL, if c.cameras { d } else { 0 }), (CAMERA_POOL + 4, 0), (d, u32::from_be_bytes(*b"cMan")), (d + 8, 1), (d + 0xC, 0x68), (d + 0x10, d + 0x40), (d + 0x24, TOLD), (d + 0x40, u32::from_be_bytes(*b"cMan")), (d + 0x44, 0), (START_AT, 0)] {
        wr(&mut s, a, v);
    }
    s
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(768))]

    /// Any flags; up to twelve pods, some missing.
    #[test]
    fn func_800530CC(seed: u64, c in start()) {
        let s = put_start(seed, &c);
        let after = run("func_800530CC", misc::func_800530CC, &s)?;
        let on = c.setup.flags & 0x20 != 0;
        prop_assert_eq!(word(&after, MENU + 8), if on { c.setup.flags & !0xF0F } else { c.setup.flags & !0xF | 0xF00 });
        prop_assert_eq!(word(&after, MENU + 0xC), if on { (-1.0f32).to_bits() } else { word(&s, START_TIMES[1]) });
        prop_assert_eq!(word(&after, START_AT), word(&s, START_TIMES[0]));
        // The camera is told (a bit of its element, and the message).
        let e = CAMERA_POOL + 0x80;
        prop_assert_eq!([word(&after, e + 0x14), word(&after, e + 0x18)], if c.cameras { [word(&s, e + 0x14) | 1, SP_AT - 0x40] } else { [word(&s, e + 0x14), word(&s, e + 0x18)] });
        for (k, f) in c.flags.iter().enumerate() {
            let a = PODS + 0x100 * k as u32;
            let want = if c.there[k] && (k as i32) < c.count { [f[0] & !0xF | 1, f[1] & !0x1000] } else { *f };
            prop_assert_eq!([word(&after, a + 0x60), word(&after, a + 0x64)], want);
        }
        // The picture's last colour is cleared.
        prop_assert_eq!(word(&after, AFTER), if on { word(&s, AFTER) } else { 0 });
    }
}
