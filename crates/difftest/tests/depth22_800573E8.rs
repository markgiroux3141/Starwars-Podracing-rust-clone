//! Depth 22, game::misc: the numbers of a race's screen for one player (func_800573E8) and how whole its
//! pod's engine parts are (func_80058058), and all that is over a player's picture (func_8005B3F0). Recompiled C vs Rust with the
//! callees as C, the voice's bank from baserom.z64 (read at test time; nothing ROM-derived is stored in the repository),
//! and which texts there are, where and in which colours, stated beside.

// Tests are named after the functions (func_800573E8), capitals included.
#![allow(non_snake_case)]

use difftest::hw;
use difftest::rom::{baserom, install_rom_doubles};
use difftest::world::{world, Heap, HEAP_8MB};
use difftest::{compare, State};
use game::heap::{CURSORS, HEAP_END, LEVEL};
use game::misc::{self, FLAG_WORDS, RECORDS};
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

fn wf(s: &mut State, a: u32, v: f32) {
    wr(s, a, v.to_bits());
}

fn byte(s: &State, a: u32) -> u8 {
    word(s, a & !3).to_be_bytes()[(a & 3) as usize]
}

fn half(s: &State, a: u32) -> i16 {
    (word(s, a & !3) >> (16 * (1 - (a >> 1 & 1)))) as i16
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

/// The text at `at`, up to its end.
fn text_at(s: &State, at: u32) -> Vec<u8> {
    (at..).map(|a| byte(s, a)).take_while(|&b| b != 0).collect()
}


/// The list of the texts: how many, texts, places, colours.
const COUNT: u32 = 0x800A_4970;
const TEXTS: u32 = 0x8011_4550;
const PLACES: u32 = 0x8011_6550;
const COLOURS: u32 = 0x8011_6650;

/// What was added to the list: text, place, colour.
type Shown = (Vec<u8>, [i16; 2], u32);

fn shown(s: &State, after: &State) -> Vec<Shown> {
    (word(s, COUNT)..word(after, COUNT)).map(|n| (text_at(after, TEXTS + 0x80 * n), [0, 2].map(|k| half(after, PLACES + 4 * n + k)), word(after, COLOURS + 4 * n))).collect()
}

fn colour(c: [u32; 4]) -> u32 {
    u32::from_be_bytes(c.map(|x| x as u8))
}

/// The text a format of the ROM begins with.
fn start(s: &State, at: u32) -> Vec<u8> {
    text_at(s, at).into_iter().take_while(|&b| b != b'%').collect()
}

fn float(s: &State, a: u32) -> f32 {
    f32::from_bits(word(s, a))
}

fn wh(s: &mut State, a: u32, v: u16) {
    s.rdram.mem().write_u16(a, v);
}

/// The next number of the game's, below 1 (func_80082BE0's C).
fn next(s: &mut State) -> f32 {
    s.ctx.gpr[SP] = sext(SP_AT - 0x400);
    s.run(game::imports::func_80082BE0);
    s.ctx.gpr[V0] as i32 as f32 / 2_147_483_648.0
}


const WHO: u32 = 0x8014_0000;
const VIEW: u32 = 0x8014_0200;
const POD: u32 = 0x8014_0400;
const TEXTURES: u32 = 0x8014_4000;
const WAITS: u32 = 0x800A_26F4;
const PLAYERS: u32 = 0x8011_B1BC;
const VOICE: u32 = 0x10_0000;

#[derive(Clone, Debug)]
struct Numbers {
    seed: u64,
    texts: u32,
    /// How many players there are by their records, by the number; whether it is the second.
    players: [u32; 2],
    second: bool,
    waits: bool,
    kind: u32,
    /// Laps done, of how many; the last one's time and this one's, the best.
    laps: [i32; 2],
    times: [f32; 3],
    total: f32,
    speed: f32,
    place: [i32; 2],
    left: f32,
    dt: f64,
    /// Which voice's flags, whether it was said, whether it still speaks.
    voice: (u32, bool, bool),
    zot: [bool; 2],
    gauge: (u32, f32, f32),
}

fn numbers() -> BoxedStrategy<Numbers> {
    let time = || prop_oneof![4 => 20.0f32..70.0, 1 => 0.0f32..700.0];
    (
        (any::<u64>(), prop_oneof![6 => 0u32..10, 1 => 50u32..66], [prop_oneof![2 => Just(1u32), 3 => Just(2u32), 1 => 0u32..5], prop_oneof![2 => Just(1u32), 1 => Just(2u32), 1 => 0u32..5]], any::<bool>(), prop::bool::weighted(0.3)),
        (prop_oneof![1 => Just(0u32), 1 => Just(1u32), 1 => Just(6u32), 1 => Just(7u32), 1 => 2u32..10], prop_oneof![3 => (1i32..5, 1i32..6).prop_map(|(a, b)| [a, b]), 3 => (1i32..5).prop_map(|a| [a, a + 1]), 1 => (-1i32..1, 1i32..6).prop_map(|(a, b)| [a, b])]),
        ((time(), prop_oneof![6 => 0.0f32..4.0, 1 => Just(0.0f32), 1 => 3.8f32..4.2, 1 => 4.0f32..80.0]), prop_oneof![1 => Just(None), 1 => time().prop_map(Some)], time(), prop_oneof![5 => 0.0f32..900.0, 1 => -50.0f32..1.0, 1 => Just(0.0f32)]),
        (prop_oneof![4 => 1i32..21, 1 => -2i32..1], 1i32..21, prop_oneof![1 => 0.0f32..0.1, 1 => 0.0f32..5.0, 1 => -1.0f32..0.0], 0.0f64..0.05),
        ((0u32..5, any::<bool>(), any::<bool>()), [any::<bool>(), any::<bool>()], (any::<u32>(), 0.0f32..500.0, 0.0f32..100.0)),
    )
        .prop_map(|((seed, texts, players, second, waits), (kind, laps), ((last, now), best, total, speed), (place, others, left, dt), (voice, zot, gauge))| Numbers { seed, texts, players, second, waits, kind, laps, times: [last, now, best.unwrap_or(last)], total, speed, place: [place, others], left, dt, voice, zot, gauge })
        .boxed()
}

fn put(c: &Numbers) -> State {
    let mut s = quiet(c.seed, HEAP_8MB.cursor, |k| if c.voice.2 && k == 6 { 1.5 } else { -0.25 });
    for (k, (at, size)) in (0..).zip([(WHO, 0x100), (VIEW, 0x200), (POD, 0x300), (TEXTURES, 0x1000), (SP_AT - 0x900, 0x940), (0x8012_0C30, 0x10)]) {
        s.randomise_memory(c.seed ^ 0x73E8 ^ k << 32, at, size);
    }
    for id in 0..200 {
        wr(&mut s, RECORDS + 0x20 * id + 0x1C, 0);
    }
    for (i, id) in (0..).zip([0xFu32, 0x10, 0x13, 0x14]) {
        wr(&mut s, RECORDS + 0x20 * id + 0x1C, TEXTURES + 0x10 * i);
        wr(&mut s, TEXTURES + 0x10 * i + 8, TEXTURES + 0x200 * (i + 1));
    }
    for k in 0..4 {
        wr(&mut s, PLAYERS + 4 * k, if k < c.players[0] { VIEW + k } else { 0 });
    }
    if c.second {
        wr(&mut s, PLAYERS + 4, WHO);
    }
    let bits = word(&s, FLAG_WORDS + 4 * c.voice.0) & !VOICE | if c.voice.1 { VOICE } else { 0 };
    for (a, v) in [
        (COUNT, c.texts),
        (0x800A_52BC, c.players[1]),
        (WAITS, if c.waits { c.seed as u32 | 1 } else { 0 }),
        (WHO + 0x84, POD),
        (WHO + 0x78, c.laps[0] as u32),
        (WHO + 0x74, c.total.to_bits()),
        (VIEW + 0x124, c.kind),
        (VIEW + 0x1C8, c.laps[1] as u32),
        (VIEW + 0x1D0, c.times[2].to_bits()),
        (VIEW + 0x1BC, c.place[1] as u32),
        (VIEW + 0x1AC, 0),
        (VIEW + 0x1C0, 0),
        (VIEW + 0x1D8, 0.5f32.to_bits()),
        (VIEW + 0x1DC, 0.75f32.to_bits()),
        (POD + 0x1A0, c.speed.to_bits()),
        (POD + 0x2B8, c.left.to_bits()),
        (POD + 0x60, c.gauge.0),
        (POD + 0x210, (c.seed >> 40) as u32 % 4),
        (POD + 0x7C, 600.0f32.to_bits()),
        (POD + 0x214, (c.gauge.1 / 500.0).to_bits()),
        (POD + 0x218, c.gauge.2.to_bits()),
        (0x8009_B7D0, u32::from(c.zot[0])),
        (0x800A_2864, if c.zot[1] { c.seed as u32 | 2 } else { 0 }),
        (FLAG_WORDS + 4 * c.voice.0, bits),
        (0x8009_A2B8, 0),
    ] {
        wr(&mut s, a, v);
    }
    if c.laps[0] > 0 {
        let at = WHO + 4 * c.laps[0] as u32;
        (wf(&mut s, at + 0x5C, c.times[0]), wf(&mut s, at + 0x60, c.times[1]));
    }
    wh(&mut s, WHO + 0x5C, c.place[0] as u16);
    (wb(&mut s, WHO + 0x10, c.voice.0 as u8), wb(&mut s, 0x800A_6770, 1));
    s.rdram.mem().write_f64(0x8012_0BF0, c.dt);
    (s.ctx.gpr[A0], s.ctx.gpr[A1]) = (sext(WHO), sext(VIEW));
    s
}

/// The texts of a time, by its own function's C.
fn time_shown(s: &State, [x, y]: [i16; 2], time: f32, [r, g, b, a]: [u32; 4], format: u32) -> Vec<Shown> {
    let mut w = s.clone();
    let sp = SP_AT - 0x400;
    wr(&mut w, COUNT, 0);
    let empty = w.clone();
    for (reg, v) in [(SP, sp), (A0, x as i32 as u32), (A1, y as i32 as u32), (A2, time.to_bits()), (A3, r)] {
        w.ctx.gpr[reg] = sext(v);
    }
    for (k, v) in (0..).zip([g, b, a, format]) {
        wr(&mut w, sp + 0x10 + 4 * k, v);
    }
    w.run(game::imports::func_8003F084);
    shown(&empty, &w)
}

/// What the C's `%.0f` writes: halves up, and nothing is rounded up to 1 (the library keeps no digit of a number below 1).
fn whole_number(x: f32) -> String {
    format!("{}", if x < 1.0 { 0.0 } else { (f64::from(x) + 0.5).floor() })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(3072))]

    #[test]
    fn func_800573E8(c in numbers()) {
        let _rom = install_rom_doubles();
        let _count = hw::install_count(vec![c.seed as u32]);
        let s = put(&c);
        let after = run("func_800573E8", misc::func_800573E8, &s)?;
        let of = (0..4).find(|k| word(&s, PLAYERS + 4 * k) == 0).unwrap_or(4);
        // The pod's time.
        let left = (f64::from(c.left) - c.dt) as f32;
        prop_assert_eq!(float(&after, POD + 0x2B8), if c.waits { c.left } else if left < 0.0 { 0.0 } else { left });
        let mut w = s.clone();
        let mut said: Vec<Shown> = vec![];
        let by = |c: [u32; 4]| colour(c);
        let white = [0xFFu32, 0xFF, 0xFF, 0xBE];
        let text = |a: u32| text_at(&s, a);
        let filled = |a: u32, x: String| [start(&s, a), x.into_bytes()].concat();
        let two = of == 2;
        let down = 110 * i16::from(c.second);
        said.push((filled(0x800A_CC80, whole_number(c.speed.max(0.0))), if two { [277, down + 0x60] } else { [254, 190] }, by([0, 0xC3, 0xFE, 0xFE])));
        let [x, y] = if c.kind == 1 { [240, 30] } else { [160, if two { down + 0x14 } else { 23 }] };
        // The lap that is over.
        let [laps, most] = c.laps;
        let bits = |s: &State| word(s, FLAG_WORDS + 4 * c.voice.0);
        let (mut over, mut blinks, mut voice) = (false, false, c.voice.1);
        if laps > 0 {
            let at = WHO + 4 * laps as u32;
            let (last, left) = (float(&s, at + 0x5C), 1.0 - float(&s, at + 0x60) * 0.25);
            if 0.0 < left && left < 1.0 {
                over = true;
                let bright = if c.waits { float(&s, 0x800A_CEE4) } else { next(&mut w) * 127.0 + 128.0 } as u32;
                let light = ((left * 255.0) as u32 * 8).min(0xFF);
                let c1 = [bright, (bright as f32 * 0.5) as u32, 0x40, light];
                said.extend(time_shown(&s, [x, y], last, c1, 0x800A_CC8C));
                said.push((text(0x800A_CC94), [x, y + 17], by(c1)));
                if last <= float(&s, VIEW + 0x1D0) && (left * 16.0) as u32 & 1 == 1 {
                    said.push((text(0x800A_CCA4), [x, y + 25], by([0xC8, 0xFF, 0, light])));
                    voice = true;
                }
                let half = left - 0.5;
                if most != laps + 1 {
                } else if c.players[1] >= 2 {
                    blinks = (left * 36.0) as u32 & 1 == 1;
                } else if half > 0.0 {
                    let rgb = [0, 1, 2].map(|k| if c.waits { float(&s, 0x800A_CEE8 + 4 * k) } else { next(&mut w) * 255.0 } as u32);
                    let light = ((2.0 * half * 255.0) as u32 * 4).min(0xFF);
                    said.push((text(0x800A_CCB4), [0xA0, 0x46], by([rgb[0], rgb[1], rgb[2], light])));
                }
            } else if !c.voice.2 {
                voice = false;
            }
        }
        prop_assert_eq!(bits(&after), bits(&s) & !VOICE | if voice { VOICE } else { 0 });
        // The numbers.
        if !over && of < 2 {
            said.extend(time_shown(&s, [x, y], float(&s, WHO + 0x74), white, 0x800A_CCC8));
            said.push((text(0x800A_CCD0), [x, y + 17], by(white)));
        }
        if matches!(c.kind, 6 | 7) {
            said.extend(time_shown(&s, [0x121, y], float(&s, WHO + 0x74), white, 0x800A_CCDC));
        }
        let (x, c1, line) = (if c.kind == 1 { 62 } else { 42 }, if blinks { [0xFF, 0x3F, 0x3F, 0xFF] } else { white }, if blinks { 0x800A_CCF4 } else { 0x800A_CCFC });
        said.push((filled(0x800A_CCE4, format!("{}/{}", most.min(laps + 1), most)), [x, y], by(c1)));
        said.push((text(line), [x, y + 17], by(c1)));
        if !matches!(c.kind, 1 | 6 | 7) {
            if c.place[0] > 0 {
                said.push((filled(0x800A_CD04, format!("{}/{}", c.place[0], c.place[1])), [0x116, y], by(white)));
            }
            said.push((text(0x800A_CD14), [0x116, y + 17], by(white)));
        }
        // The gauge, by its own function's C.
        wr(&mut w, COUNT, 0);
        let mut g = w.clone();
        g.ctx.gpr[SP] = sext(SP_AT - 0x400);
        for (r, v) in [(A0, VIEW), (A1, POD), (A2, 0xE1), (A3, if c.players[1] >= 2 && !c.second { 0x36 } else { 0xA4 })] {
            g.ctx.gpr[r] = sext(v);
        }
        wr(&mut g, SP_AT - 0x400 + 0x10, u32::from(c.second));
        g.run(game::imports::func_80055D38);
        said.extend(shown(&w, &g));
        for a in (RECORDS + 0x20 * 0xE..RECORDS + 0x20 * 0x17).step_by(4) {
            if a & 0x1C == 0 || a & 0x1C == 0x18 {
                prop_assert_eq!(word(&after, a), word(&g, a), "{:#X}", a);
            }
        }
        if c.zot == [true; 2] {
            said.push((text(0x800A_CD1C), [0xA0, 0x14], by([0xFF, 0, 0, 0xFF])));
        }
        said.truncate(0x40u32.saturating_sub(c.texts) as usize);
        prop_assert_eq!(shown(&s, &after), said);
    }
}

// ---- func_80058058: how whole a pod's engine parts are ----

const BLINKS: u32 = 0x800A_59B8;
const COME: u32 = 0x800A_59C0;
const STAYS: u32 = 0x800A_59C8;
const SPEED: u32 = 0x800A_59D0;
const TOLD: u32 = 0x800A_59D8;
/// When the loops of the fire and of the repairs were last heard, and when begun.
const LOOPS: [u32; 2] = [0x800A_59E0, 0x800A_59E8];
/// The sounds asked for.
const SLOTS: u32 = 0x800D_2038;
const MIRRORED: u32 = 0x800D_697C;

#[derive(Clone, Debug)]
struct Whole {
    seed: u64,
    texts: u32,
    second: bool,
    waits: bool,
    mirrored: bool,
    flags: u32,
    burns: bool,
    left: f32,
    heat: f32,
    parts: [(f32, u32); 6],
    /// How it blinks, how far it has come, how long it stays, how fast it comes, how long it is told.
    numbers: [f32; 5],
    dt: f64,
    now: f64,
    /// How long ago the loops were heard, and begun.
    loops: [[f32; 2]; 2],
}

fn whole() -> BoxedStrategy<Whole> {
    let flags = prop_oneof![5 => Just(0u32), 3 => Just(0x400u32), 1 => Just(0x1000u32), 1 => Just(0x4000u32), 2 => Just(0x2000u32), 1 => prop::sample::select(vec![0x2400u32, 0x1400, 0x5000, 0x7400, 0x4400])];
    let damage = || prop_oneof![2 => Just(0.0f32), 3 => 0.0f32..1.0, 1 => 0.79f32..0.81, 1 => 0.59f32..0.61, 1 => Just(1.0f32), 1 => 1.0f32..1.5, 1 => -0.5f32..0.0];
    let part = move || (damage(), prop_oneof![5 => Just(0u32), 2 => 0u32..4, 3 => 0u32..32, 1 => any::<u32>()]);
    let calm = part().prop_map(|(d, _)| (d.min(0.9), 0u32));
    (
        (any::<u64>(), prop_oneof![6 => 0u32..10, 1 => 58u32..66], any::<bool>(), prop::bool::weighted(0.25), any::<bool>()),
        (flags, any::<bool>(), any::<u32>(), prop::bool::weighted(0.1)),
        (prop_oneof![2 => Just(0.0f32), 1 => 0.0f32..0.1, 2 => 0.0f32..2.0], prop_oneof![3 => 50.0f32..100.0, 3 => 20.0f32..50.0, 2 => 0.0f32..20.0, 1 => prop::sample::select(vec![20.0f32, 50.0]), 1 => -20.0f32..0.0]),
        prop_oneof![3 => prop::array::uniform6(part()), 1 => prop::array::uniform6(calm)],
        (0.0f32..1.0, prop_oneof![3 => 0.0f32..1.0, 3 => Just(1.0f32), 1 => Just(0.0f32), 1 => 0.0f32..0.1], prop_oneof![2 => 0.0f32..5.0, 1 => 0.0f32..0.05], prop::sample::select(vec![0.0f32, 4.0, -4.0, -1.0, 0.5]), prop_oneof![1 => Just(0.0f32), 2 => 0.0f32..1.0]),
        (prop_oneof![1 => Just(0.0f64), 4 => 0.0f64..0.05, 1 => 0.0f64..0.3], 0.0f64..200.0),
        [[0.0f32..4.0, 0.0f32..4.0], [0.0f32..4.0, 0.0f32..4.0]],
    )
        .prop_map(|((seed, texts, second, waits, mirrored), (flags, warns, other, burns), (left, heat), parts, (blinks, come, stays, speed, told), (dt, now), loops)| Whole {
            seed,
            texts,
            second,
            waits,
            mirrored,
            flags: flags | other & !0x80_7400 | if warns { 0x80_0000 } else { 0 },
            burns,
            left,
            heat,
            parts,
            numbers: [blinks, come, stays, speed, told],
            dt,
            now,
            loops,
        })
        .boxed()
}

fn put_whole(c: &Whole) -> State {
    let mut s = quiet(c.seed, HEAP_8MB.cursor, |_| -0.25);
    whole_over(&mut s, c);
    (s.ctx.gpr[A0], s.ctx.gpr[A1]) = (sext(WHO), u64::from(c.second));
    s
}

/// The pod's parts and the numbers, on a state that is quiet.
fn whole_over(s: &mut State, c: &Whole) {
    for (k, (at, size)) in (0..).zip([(WHO, 0x100), (POD, 0x300), (SP_AT - 0x900, 0x940), (0x8012_0C30, 0x10), (BLINKS, 0x38), (SLOTS, 0x100), (0x8011_3680, 0x10)]) {
        s.randomise_memory(c.seed ^ 0x8058 ^ k << 32, at, size);
    }
    for id in 0..200 {
        wr(s, RECORDS + 0x20 * id + 0x1C, 0);
    }
    let k = 4 * u32::from(c.second);
    for (a, v) in [
        (COUNT, c.texts),
        (WAITS, if c.waits { c.seed as u32 | 1 } else { 0 }),
        (WHO + 0x84, POD),
        (POD + 0x60, c.flags),
        (POD + 0x64, c.seed as u32 & !0x4000 | if c.burns { 0x4000 } else { 0 }),
        (POD + 0x2B8, c.left.to_bits()),
        (POD + 0x218, c.heat.to_bits()),
        (MIRRORED, (c.seed >> 32) as u32 & !0x4000 | if c.mirrored { 0x4000 } else { 0 }),
        (0x8009_A2B8, 0),
    ] {
        wr(s, a, v);
    }
    for (n, (damage, how)) in (0..).zip(c.parts) {
        (wf(s, POD + 0x288 + 4 * n, damage), wr(s, POD + 0x2A0 + 4 * n, how));
    }
    for (a, v) in [BLINKS, COME, STAYS, SPEED, TOLD].into_iter().zip(c.numbers) {
        wf(s, a + k, v);
    }
    for (a, [heard, begun]) in LOOPS.into_iter().zip(c.loops) {
        (wf(s, a, c.now as f32 - heard), wf(s, a + 4, c.now as f32 - begun));
    }
    for n in 0..8 {
        // (Free, so that each sound asked for has its own.)
        wr(s, SLOTS + 0x20 * n, u32::MAX);
        wr(s, SLOTS + 0x20 * n + 8, 0);
    }
    wb(s, 0x800A_6770, 1);
    s.rdram.mem().write_f64(0x8012_0BF0, c.dt);
    s.rdram.mem().write_f64(0x8012_0C00, c.now);
}

/// A picture: whether it is on, its place, its colour.
fn picture(s: &State, id: u32) -> (bool, [i16; 2], u32) {
    let r = RECORDS + 0x20 * id;
    (word(s, r + 0x14) & 0x20 != 0, [half(s, r), half(s, r + 2)], word(s, r + 0x18))
}

/// func_80008B14's C.
fn sound(w: &mut State, [id, channel]: [u32; 2], [pitch, loud]: [f32; 2], on: u32) {
    w.ctx.gpr[SP] = sext(SP_AT - 0x400);
    for (r, v) in [(A0, id), (A1, channel), (A2, pitch.to_bits()), (A3, loud.to_bits())] {
        w.ctx.gpr[r] = sext(v);
    }
    wr(w, SP_AT - 0x400 + 0x10, on);
    w.run(game::imports::func_80008B14);
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(4096))]

    #[test]
    fn func_80058058(c in whole()) {
        let _rom = install_rom_doubles();
        let _count = hw::install_count(vec![c.seed as u32]);
        let s = put_whole(&c);
        let after = run("func_80058058", misc::func_80058058, &s)?;
        let k = 4 * u32::from(c.second);
        let first = 0x1B + 8 * u32::from(c.second);
        let has = |bit: u32| c.flags & bit != 0;
        let dt = |x: f32, by: f64| (f64::from(x) + by) as f32;
        // How far it has come, and so on.
        let [mut blinks, mut come, mut stays, mut speed, mut told] = c.numbers;
        let mut left = c.left;
        if has(0x1000) {
            (come, speed) = (1.0, 0.0);
        } else if has(0x4000) {
            speed = -1.0;
        } else if has(0x2400) || c.burns || c.left > 0.0 || c.heat < 50.0 || c.parts.iter().any(|p| f64::from(p.0) > 0.6 || p.1 & 0x1C != 0) {
            (speed, stays) = (4.0, 5.0);
        }
        if !c.waits {
            blinks = dt(blinks, -(c.dt * 1.5));
            if blinks <= 0.0 {
                blinks += 1.0;
            }
            left = dt(left, -c.dt).max(0.0);
            come = dt(come, f64::from(speed) * c.dt);
            if come > 1.0 {
                (come, speed) = (1.0, 0.0);
            }
            if come > 0.0 {
                stays = dt(stays, -c.dt);
                if stays <= 0.0 {
                    speed = -4.0;
                }
            }
        }
        let gone = come <= 0.0;
        if gone {
            (come, speed) = (0.0, 0.0);
        }
        for (a, want) in [(BLINKS, blinks), (COME, come), (STAYS, stays), (SPEED, speed)] {
            prop_assert_eq!(float(&after, a + k), want, "{:#X}", a);
        }
        prop_assert_eq!(float(&after, POD + 0x2B8), left);
        if gone {
            for id in first..first + 8 {
                prop_assert_eq!(picture(&after, id), (false, picture(&s, id).1, picture(&s, id).2));
            }
            prop_assert_eq!(shown(&s, &after), vec![]);
            prop_assert!((0..0x40).all(|n| word(&after, SLOTS + 4 * n) == word(&s, SLOTS + 4 * n)));
            return Ok(());
        }
        // Where the squares and the lamps are.
        let line = if c.second { 65.0f32 } else { 175.0 };
        let away = (1.0 - come) * 15.0;
        for n in 0..6 {
            let (row, k) = (n / 3, n % 3);
            let out = if k == 1 { away * 1.5 } else { away };
            let x = if row == 1 { 58.0 + out } else { 34.0 - out };
            let x = if c.mirrored { 92.0 - x } else { x };
            let y = [line + 2.0 - away, line + 16.0, line + 30.0 + away][k as usize];
            let (on, at, by) = picture(&after, first + n);
            prop_assert!(on);
            prop_assert_eq!(at, [x as i16, y as i16]);
            if has(0x7000) || c.burns {
                prop_assert_eq!(by & 0xFF, (come * 255.0) as u32);
            }
            if has(0x2000) && (c.parts[n as usize].1 ^ if c.waits { 0 } else { 2 }) & 2 == 0 {
                prop_assert_eq!(by >> 8, 0xC8_C8C8);
            }
            prop_assert_eq!([8, 0xC].map(|off| float(&after, RECORDS + 0x20 * (first + n) + off)), [0.75; 2]);
        }
        for (n, x) in [(6, if c.mirrored { 54 } else { 30 }), (7, if c.mirrored { 30 } else { 54 })] {
            let (on, at, _) = picture(&after, first + n);
            prop_assert_eq!((on, at), (true, [x, line as i16]));
        }
        // What is told, and heard.
        let bits: Vec<u32> = c.parts.iter().map(|p| p.1).collect();
        let mut said: Vec<(Vec<u8>, i16)> = vec![];
        let mut w = s.clone();
        let mut loops = LOOPS.map(|a| [float(&s, a), float(&s, a + 4)]);
        if !has(0x7000) && !c.burns {
            let any = |bit: u32| bits.iter().any(|b| b & bit != 0);
            let (fire, repairs, warns) = (any(8), any(0x14), has(0x80_0000));
            let mut y = line - 45.0 + 48.0;
            let mut text = |a: u32, y: f32| said.push((text_at(&s, a), y as i16));
            if fire {
                text(0x800A_CD24, y + 15.0);
            }
            if warns && c.heat < 20.0 && !fire {
                text(0x800A_CD38, y + 15.0);
            } else if warns && (20.0..50.0).contains(&c.heat) {
                text(0x800A_CD48, y + 15.0);
            }
            if c.parts.iter().any(|p| p.0 >= 1.0) {
                text(0x800A_CD5C, y);
                y -= 12.0;
            }
            if !has(0x400) || repairs {
                told = 0.0;
            }
            if has(0x400) && repairs {
                text(0x800A_CD68, y);
            } else if has(0x400) {
                if told <= 0.0 {
                    sound(&mut w, [0x46, 7], [0.25, 1.0], 0);
                }
                told = dt(told, c.dt);
                if told < float(&s, 0x800A_CF5C) {
                    text(0x800A_CD74, y);
                }
            }
            if !c.waits {
                for (n, on, [begins, goes]) in [(0, fire, [0x87, 0x86]), (1, has(0x400) && repairs, [0x85, 0x75])] {
                    if n == 1 && warns && c.heat < 50.0 {
                        sound(&mut w, [0x83, 7], if c.heat < 20.0 { [float(&s, 0x800A_CF30), 0.75] } else { [float(&s, 0x800A_CF54), 0.5] }, 1);
                    }
                    if on {
                        if f64::from(loops[n][0]) < c.now - 2.0 {
                            loops[n][1] = c.now as f32;
                            sound(&mut w, [begins, 7], [0.25, 1.0], 0);
                        }
                        if f64::from(loops[n][1]) < c.now - 1.7999999523162842 {
                            sound(&mut w, [goes, 6], [0.25, 1.0], 1);
                        }
                        loops[n][0] = c.now as f32;
                    }
                }
            }
        }
        prop_assert_eq!(float(&after, TOLD + k), told);
        prop_assert_eq!(LOOPS.map(|a| [float(&after, a), float(&after, a + 4)]), loops);
        prop_assert_eq!((0..0x40).find(|n| word(&after, SLOTS + 4 * n) != word(&w, SLOTS + 4 * n)), None);
        said.truncate(0x40u32.saturating_sub(c.texts) as usize);
        prop_assert_eq!(shown(&s, &after).into_iter().map(|t| (t.0, t.1)).collect::<Vec<_>>(), said.into_iter().map(|(t, y)| (t, [54, y])).collect::<Vec<_>>());
    }
}

// ---- func_8005B3F0: all that is over a player's picture ----

const MARKS: u32 = 0x8011_AC80;
const TRACK: u32 = 0x8014_6000;
const NODE: u32 = 0x8014_7000;

/// What else there is over a player's picture.
#[derive(Clone, Debug)]
struct Over {
    marks: bool,
    ends: bool,
    there: bool,
    none: bool,
    points: [f32; 32],
    walked: f32,
    slow: bool,
    late: u16,
    time: f32,
}

fn over() -> BoxedStrategy<Over> {
    (
        (any::<bool>(), prop::bool::weighted(0.3), prop::bool::weighted(0.8), prop::bool::weighted(0.05)),
        (prop::array::uniform32(-100.0f32..100.0), 0.0f32..1.0, prop::bool::weighted(0.7), any::<u16>(), prop_oneof![1 => 0.0f32..8.5, 1 => 8.5f32..100.0]),
    )
        .prop_map(|((marks, ends, there, none), (points, walked, slow, late, time))| Over { marks, ends, there, none, points, walked, slow, late, time })
        .boxed()
}

fn put_over(n: &Numbers, c: &Whole, o: &Over) -> State {
    let &Over { marks, ends, there, points, walked, slow, late, time, .. } = o;
    let mut s = put(n);
    // (Both parts' states: the player's record and the pod's numbers are the first's.)
    let kept: Vec<_> = (WHO..WHO + 0x84).step_by(4).chain([0x7C, 0x1A0, 0x210, 0x214].map(|off| POD + off)).map(|a| (a, word(&s, a))).collect();
    whole_over(&mut s, c);
    for (a, v) in kept {
        wr(&mut s, a, v);
    }
    // (Whichever player it is.)
    for (a, v) in [BLINKS, COME, STAYS, SPEED, TOLD].into_iter().zip(c.numbers) {
        (wf(&mut s, a, v), wf(&mut s, a + 4, v));
    }
    s.rdram.mem().write_f64(0x8012_0BF0, n.dt);
    if !n.second && n.players[0] > 0 {
        wr(&mut s, PLAYERS, WHO);
    }
    // The track before the pod: six points, one after the other.
    s.randomise_memory(n.seed ^ 0xB3F0, TRACK, 0x400);
    s.randomise_memory(n.seed ^ 0xB3F1, NODE, 0x200);
    wh(&mut s, TRACK, 0);
    (wr(&mut s, TRACK + 4, 6), wr(&mut s, TRACK + 0xC, TRACK + 0x100));
    for i in 0..6 {
        let at = TRACK + 0x100 + 0x54 * i;
        for (off, v) in [(0, 1), (2, 1), (4, (i as u16 + 1) % 6), (8, (i as u16 + 5) % 6)] {
            wh(&mut s, at + off, v);
        }
        for k in 0..12 {
            wf(&mut s, at + 0x10 + 4 * k, points[((7 * i + 5 * k) % 32) as usize]);
        }
    }
    for (off, v) in [(0, TRACK), (4, 1.0f32.to_bits()), (8, walked.to_bits()), (0x10, 0), (0x14, 1), (0x18, 2), (0x1C, 3), (0x20, 0), (0x24, 0), (0x28, 0)] {
        wr(&mut s, POD + 0xAC + off, v);
    }
    let flags = word(&s, POD + 0x64) & !0x200_0000 | if ends { 0x200_0000 } else { 0 };
    for (a, v) in [
        (VIEW + 8, n.seed as u32 & !0xF | if marks { 1 } else { (n.seed >> 60) as u32 }),
        (POD + 0x64, flags),
        (POD + 0x140, 0),
        (POD + 0x50, points[30].to_bits()),
        (POD + 0x54, points[31].to_bits()),
        (POD + 0x1A0, if slow { 30.0f32 } else { 200.0 }.to_bits()),
        (MARKS + 4 * 0xD, if there { NODE } else { 0 }),
        (MARKS + 4 * 0xE, if there { NODE + 0x100 } else { 0 }),
        (VIEW + 0xC, time.to_bits()),
        (VIEW + 0x1D4, points[29].abs().to_bits()),
        (0x8012_17B0, 0x8017_0000),
    ] {
        wr(&mut s, a, v);
    }
    wh(&mut s, POD + 0x10C, late % 8);
    if ends {
        for k in 0..5 {
            wf(&mut s, WHO + 0x60 + 4 * k, points[k as usize].abs());
        }
        wf(&mut s, WHO + 0x74, n.total.abs());
    }
    s
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2048))]

    #[test]
    fn func_8005B3F0(n in numbers(), c in whole(), o in over()) {
        use game::imports;
        let _rom = install_rom_doubles();
        let _count = hw::install_count(vec![n.seed as u32]);
        let mut s = put_over(&n, &c, &o);
        let Over { ends, none, .. } = o;
        (s.ctx.gpr[A0], s.ctx.gpr[A1]) = (sext(VIEW), if none { 0 } else { sext(WHO) });
        let marks = word(&s, VIEW + 8) & 0xF == 1;
        let after = run("func_8005B3F0", misc::func_8005B3F0, &s)?;
        // What the C's steps are, one after the other, on a copy.
        let mut w = s.clone();
        let go = |w: &mut State, f: RecompFn, args: &[u32]| {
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
        };
        const SHOWN: u32 = 0x800_0000;
        let mark = if word(&s, PLAYERS) == WHO { 0xD } else { 0xE };
        let seen = |w: &mut State, on: bool| {
            let v = word(w, POD + 0x60);
            wr(w, POD + 0x60, if on { v | SHOWN } else { v & !SHOWN });
            let node = word(w, MARKS + 4 * mark);
            if node != 0 {
                let args = if on { [node, 2, 3, 0x10, 2] } else { [node, 2, -4i32 as u32, 0x10, 3] };
                go(w, imports::func_800181BC, &args);
            }
            node
        };
        if none {
        } else if ends {
            go(&mut w, imports::func_80059E54, &[VIEW, WHO, POD]);
            seen(&mut w, false);
            go(&mut w, imports::func_80057F48, &[WHO]);
        } else {
            if marks {
                if go(&mut w, imports::func_8005B2D0, &[VIEW, POD]) == 0 {
                    seen(&mut w, false);
                } else {
                    let node = seen(&mut w, true);
                    let to = SP_AT - 0xD8;
                    go(&mut w, imports::func_8003B184, &[POD + 0xAC, to, 0.5f32.to_bits()]);
                    for k in 0..3 {
                        let v = word(&w, to + 0x30 + 4 * k);
                        wr(&mut w, POD + 0x258 + 4 * k, v);
                    }
                    wr(&mut w, POD + 0x254, node);
                }
            }
            go(&mut w, imports::func_800573E8, &[WHO, VIEW]);
            let two = go(&mut w, imports::func_80051FF4, &[]) == 2;
            go(&mut w, imports::func_80058058, &[WHO, u32::from(two && word(&s, PLAYERS + 4) != WHO)]);
            if word(&w, POD + 0x60) & 0x800 != 0 {
                let green = if c.waits { float(&s, 0x800A_CFB0) } else { go(&mut w, imports::func_80082BE0, &[]) as i32 as f32 / 2_147_483_648.0 * 255.0 };
                go(&mut w, imports::func_8003EC40, &[0xA0, 0x50, 0xFF, green as u32, 0, 0xFF, 0x800A_CE14]);
            }
        }
        let differs = after.first_difference(&w, SP_AT - 0x1000..SP_AT + 0x10);
        prop_assert_eq!(differs.map(|a| (a, word(&after, a), word(&w, a))), None);
    }
}

// ---- func_8005C36C: what is over a race's picture ----

const DRIVERS: u32 = 0x8011_B1B8;
const PILOTS: u32 = 0x8014_0800;
const PLACES_SEEN: u32 = 0x800D_5AA8;
const CAMERAS: u32 = 0x8012_0DF0;
/// The credits are on; the byte that is every other frame; how many racers there was memory for.
const CREDITS: u32 = 0x800A_5998;
const TURN: u32 = 0x800A_52C4;
const FEW: u32 = 0x800A_52D8;
/// What a race's music counts, and the time its kind waits for.
const MUSIC_COUNTER: u32 = 0x800A_52B4;
const MUSIC_CLOCK: u32 = 0x800D_7740;

/// The records of a race's three drivers' pods.
fn pod_of(i: u32) -> u32 {
    POD + 0x500 * u32::from(i > 0) + 0x300 * i.saturating_sub(1)
}

#[derive(Clone, Debug)]
struct Frame {
    state: u32,
    bits: u32,
    time: f32,
    many: u32,
    players: [bool; 2],
    credits: Option<u32>,
    turn: u8,
    few: u32,
    cameras: u32,
}

fn frame() -> BoxedStrategy<Frame> {
    (
        (prop_oneof![1 => Just(0u32), 6 => 0u32..7], prop::sample::select(vec![0u32, 0x20, 0x40, 0x60]), any::<u32>(), prop_oneof![2 => 0.0f32..0.6, 1 => 0.0f32..3.0, 1 => 8.0f32..9.3, 1 => prop::sample::select(vec![0.0f32, 0.25, 0.5, 8.8, 0.3])]),
        (0u32..4, [prop::bool::weighted(0.8), prop::bool::weighted(0.5)], prop::option::weighted(0.15, 1u32..6)),
        (0u8..2, prop_oneof![1 => Just(0u32), 1 => 1u32..13], 0u32..7),
    )
        .prop_map(|((state, bits, others, time), (many, players, credits), (turn, few, cameras))| Frame { state, bits: bits | others & 0xFFFF_FF10, time, many, players, credits, turn, few, cameras })
        .boxed()
}

fn put_race(n: &Numbers, c: &Whole, o: &Over, t: &Frame) -> State {
    let mut s = put_over(n, c, o);
    let seed = n.seed;
    // The second player's record and pod: as the first's; the third's too.
    s.randomise_memory(seed ^ 0xC36C, PILOTS, 0x20);
    for i in 1..3 {
        for off in (0..0x88).step_by(4) {
            let v = word(&s, WHO + off);
            wr(&mut s, WHO + 0x88 * i + off, v);
        }
        for off in (0..0x300).step_by(4) {
            let v = word(&s, POD + off);
            wr(&mut s, pod_of(i) + off, v);
        }
    }
    for i in 0..3 {
        let (who, pod) = (WHO + 0x88 * i, pod_of(i));
        let x = |k: u32| f32::from(seed.rotate_left(7 * k + 11 * i) as i16) / 32768.0;
        let kind = if seed >> i & 1 != 0 { 0x4C6F_636C } else { 0x4E50_4320 };
        for (a, v) in [(4, kind), (8, seed.rotate_right(9 * i) as u32), (0x18, PILOTS + 4 * i), (0x84, pod)] {
            wr(&mut s, who + a, v);
        }
        wr(&mut s, PILOTS + 4 * i, (seed.rotate_right(5 * i) as u32 % 24).wrapping_sub(1));
        wh(&mut s, who + 0x5C, (seed.rotate_right(13 * i) as u16 % 14).wrapping_sub(1));
        wh(&mut s, pod + 4, i as u16);
        wr(&mut s, pod + 0xAC + 0x2C, 0);
        for (a, v) in [(0xE0, x(1).abs()), (0xE8, x(2).abs()), (0x50, 300.0 * x(3)), (0x54, 300.0 * x(4))] {
            wf(&mut s, pod + a, v);
        }
    }
    for (k, there) in (0..).zip(t.players) {
        wr(&mut s, PLAYERS + 4 * k, if there { WHO + 0x88 * k } else { 0 });
    }
    (wr(&mut s, PLAYERS + 8, 0), wr(&mut s, PLAYERS + 12, 0));
    // The race: its start's line, no lamps.
    for (k, a) in (0..).zip([0xA4u32, 0xA8, 0xD4, 0xD8]) {
        wf(&mut s, VIEW + a, o.points[k] / if k < 2 { 100.0 } else { 1.0 });
    }
    for off in (0x10..0x2C).step_by(4) {
        wr(&mut s, VIEW + off, 0);
    }
    for (a, v) in [(8, t.bits & !0xF | t.state), (0xC, t.time.to_bits()), (0x2C, TRACK), (0x1BC, t.many), (0x1E0, t.cameras), (0x1AC, seed as u32 % 25), (0x1C0, (seed >> 8) as u32 % 4)] {
        wr(&mut s, VIEW + a, v);
    }
    // The parts of the lap.
    for i in 0..6 {
        (wf(&mut s, 0x8012_0408 + 8 * i, i as f32 / 6.0), wf(&mut s, 0x8012_040C + 8 * i, 1.0 / 6.0));
    }
    s.randomise_memory(seed ^ 0xC36D, CAMERAS, 4 * 0x170);
    for i in 0..4 {
        let camera = CAMERAS + 0x170 * i;
        for k in 0..0x4D {
            wf(&mut s, camera + 4 * k, o.points[((5 * k + i) % 32) as usize]);
        }
        for (off, v) in [(0x134, 60.0), (0x138, 1.0), (0x13C, 0.0), (0x140, 1.0), (0x144, 9000.0), (0x148, 2.0), (0x150, 0.5)] {
            wf(&mut s, camera + off, v);
        }
        for (k, v) in (0..).zip([0u32, 0, 320, 240]) {
            wr(&mut s, camera + 0x20 + 4 * k, v);
        }
    }
    wr(&mut s, 0x8011_4470, 320 << 16 | 240);
    for (a, v) in [
        (DRIVERS, WHO),
        (CREDITS, u32::from(t.credits.is_some())),
        (0x800A_599C, t.credits.unwrap_or(1)),
        (0x800A_59A4, (o.time * 10.0).to_bits()),
        (0x800A_5340, seed as u32 >> 5 & 1),
        (FEW, t.few),
        (0x800A_6700, 8000.0f32.to_bits()),
        (0x800A_6704, 0),
        (0x800A_6748, 0),
        (0x800A_4984, 0),
    ] {
        wr(&mut s, a, v);
    }
    wb(&mut s, TURN, t.turn);
    (s.ctx.gpr[A0], s.ctx.gpr[A1]) = (sext(VIEW), seed);
    s
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2048))]

    #[test]
    fn func_8005C36C(n in numbers(), c in whole(), o in over(), t in frame()) {
        let _rom = install_rom_doubles();
        let _count = hw::install_count(vec![n.seed as u32]);
        let mut s = put_race(&n, &c, &o, &t);
        // The music: its counter anything, the clock of its kind run out or not, sounds (the pool `"Test"`) there or not.
        let bits = n.seed.rotate_right(23);
        for (a, v) in [(MUSIC_COUNTER, bits as u32), (MUSIC_CLOCK, if bits & 3 != 0 { 0 } else { 1.5f32.to_bits() }), (VIEW + 0x1B0, (bits >> 8) as u32 % 25), (POOL_LIST + 0x48, (bits >> 3) as u32 % 3)] {
            wr(&mut s, a, v);
        }
        // (The black of the frame before.)
        wb(&mut s, 0x8009_B77F, (bits >> 16) as u8);
        let after = run("func_8005C36C", misc::func_8005C36C, &s)?;
        prop_assert_eq!(word(&after, MUSIC_COUNTER), if t.state == 6 || t.credits.is_some() { word(&s, MUSIC_COUNTER) } else { 0 });
        // How black: the colour over the whole screen.
        let dark = 0x8009_B77C;
        // (The credits' end is the page's end too.)
        let last = word(&after, VIEW + 8) & 0xF == 6;
        prop_assert!(!last || t.state == 6 || t.credits.is_some());
        let time = if last { float(&after, VIEW + 0xC) } else { t.time };
        let alpha = match if last { 6 } else { t.state } {
            4 => Some(if time > 0.0 { time * 510.0 } else { 0.0 }),
            5 => Some(if time > 8.8 { (1.0 - (float(&s, 0x800A_CFFC) - time) / float(&s, 0x800A_CFF8)) * 255.0 } else { 0.0 }),
            1 if t.bits & 0x20 != 0 && time < float(&s, 0x800A_D000) => Some((1.0 - time / float(&s, 0x800A_D000)) * 255.0),
            6 => Some(if time > 0.5 { 0.0 } else if time > 0.25 { (2.0 - 4.0 * time) * 255.0 } else { 255.0 }),
            _ => None,
        };
        if let Some(alpha) = alpha.filter(|a| (0.0..256.0).contains(a)) {
            prop_assert!((f32::from(byte(&after, dark + 3)) - alpha).abs() <= 1.01, "{} {}", byte(&after, dark + 3), alpha);
            prop_assert_eq!([0, 1, 2].map(|k| byte(&after, dark + k)), [0; 3]);
        }
        if last {
            prop_assert_eq!(byte(&after, TURN), t.turn);
            prop_assert_eq!(picture(&after, 0x19), picture(&s, 0x19));
            return Ok(());
        }
        prop_assert_eq!(byte(&after, TURN), 1 - t.turn);
        if t.state != 1 && t.turn == 0 && t.few != 0 && t.credits.is_none() && word(&s, COUNT) < 0x40 {
            // How many racers there was memory for.
            prop_assert!(shown(&s, &after).iter().any(|(text, ..)| text.ends_with(t.few.to_string().as_bytes()) || String::from_utf8_lossy(text).contains(&t.few.to_string())));
        }
        if matches!(t.state, 3..=5) {
            prop_assert!((0x2B..0x44).all(|id| !picture(&after, id).0));
            // (The bar between two players' pictures.)
            prop_assert!(!picture(&after, 0x19).0 || t.state != 4 && n.players[1] >= 2);
            for k in 0..t.many {
                prop_assert_eq!(word(&after, PLACES_SEEN + 4 * k), -9999i32 as u32);
            }
        }
    }

    /// The race's page once a frame: the same with the judge found, and its sound asked for.
    #[test]
    fn func_8005B708(n in numbers(), c in whole(), o in over(), t in frame(), clock in 0.0f64..0.1) {
        let _rom = install_rom_doubles();
        let _count = hw::install_count(vec![n.seed as u32]);
        let mut s = put_race(&n, &c, &o, &t);
        // The judge is the only element of its pool.
        const JUDGES: u32 = POOL_LIST + 0x80;
        wr(&mut s, POOL_LIST, JUDGES);
        wr(&mut s, POOL_LIST + 4, 0);
        for (off, v) in [(0, 0x4A64_6765), (8, 1), (0xC, 0x200), (0x10, VIEW), (0x24, 0x8005_F31C)] {
            wr(&mut s, JUDGES + off, v);
        }
        s.rdram.mem().write_f64(0x8012_0BF0, clock);
        let after = run("func_8005B708", misc::func_8005B708, &s)?;
        let mut w = s.clone();
        w.ctx.gpr[SP] = sext(SP_AT - 0x38);
        (w.ctx.gpr[A0], w.ctx.gpr[A1]) = (sext(0x4A64_6765), 0);
        w.run(game::imports::func_8003F800);
        let judge = w.ctx.gpr[V0];
        prop_assert_eq!(judge, sext(VIEW));
        sound(&mut w, [0x8F, 6], [0.25, 0.2], 1);
        for f in [game::imports::func_80053300 as RecompFn, game::imports::func_8005C36C] {
            (w.ctx.gpr[SP], w.ctx.gpr[A0]) = (sext(SP_AT - 0x38), judge);
            w.run(f);
        }
        let differs = after.first_difference(&w, SP_AT - 0x1000..SP_AT + 0x10);
        prop_assert_eq!(differs.map(|a| (a, word(&after, a), word(&w, a))), None);
    }
}
