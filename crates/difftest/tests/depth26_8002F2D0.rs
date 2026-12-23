//! The pause's menu once a frame (func_8002F2D0) and a new scene (func_80030FF8,
//! func_80031324), game::misc. Recompiled C vs Rust with the callees as C, what is loaded from
//! baserom.z64 (read at test time; nothing ROM-derived is stored in the repository), the caches,
//! the clock and the interrupt mask as the doubles of `difftest::hw`: registers and whole RDRAM
//! (`compare`), and facts asserted beside.

// Tests are named after the functions (func_8002F2D0), capitals included.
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

fn float(s: &State, a: u32) -> f32 {
    f32::from_bits(word(s, a))
}

fn wh(s: &mut State, a: u32, v: u16) {
    s.rdram.mem().write_u16(a, v);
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

/// func_80008B14's C.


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
    points: [f32; 32],
    walked: f32,
    slow: bool,
    late: u16,
    time: f32,
}

fn over() -> BoxedStrategy<Over> {
    (
        (any::<bool>(), prop::bool::weighted(0.3), prop::bool::weighted(0.8)),
        (prop::array::uniform32(-100.0f32..100.0), 0.0f32..1.0, prop::bool::weighted(0.7), any::<u16>(), prop_oneof![1 => 0.0f32..8.5, 1 => 8.5f32..100.0]),
    )
        .prop_map(|((marks, ends, there), (points, walked, slow, late, time))| Over { marks, ends, there, points, walked, slow, late, time })
        .boxed()
}

fn put_over(n: &Numbers, c: &Whole, o: &Over) -> State {
    let &Over { marks, ends, there, points, walked, slow, late, time } = o;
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

// ---- func_8005C36C: what is over a race's picture ----

const DRIVERS: u32 = 0x8011_B1B8;
const PILOTS: u32 = 0x8014_0800;
const CAMERAS: u32 = 0x8012_0DF0;
/// The credits are on; the byte that is every other frame; how many racers there was memory for.
const CREDITS: u32 = 0x800A_5998;
const TURN: u32 = 0x800A_52C4;
const FEW: u32 = 0x800A_52D8;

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

// ---- func_8002F2D0: the pause's menu ----

const FADE: u32 = 0x800D_7740;
const SWITCHES: u32 = 0x8009_B7D8;
const JUDGE: u32 = 0x4A64_6765;

/// How it comes and goes: the state, how much is there, the frame's length.
fn fading() -> BoxedStrategy<(u32, f32, f64)> {
    let there = prop_oneof![4 => 0.0f32..1.0, 2 => 0.0f32..0.1, 2 => 0.9f32..1.0, 1 => Just(0.0f32), 1 => Just(1.0f32), 1 => -1.0f32..0.0, 1 => 1.0f32..2.0];
    let length = prop_oneof![3 => 0.0f64..0.05, 2 => 0.0f64..0.3, 1 => Just(0.0f64)];
    (prop_oneof![3 => Just(3u32), 3 => Just(2u32), 1 => Just(1u32), 1 => Just(0u32), 1 => any::<u32>()], there, length).boxed()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1024))]

    #[test]
    fn func_8002F2D0(n in numbers(), c in whole(), o in over(), t in frame(), (state, there, length) in fading(), text: bool, alone in prop::bool::weighted(0.4), kept in prop::bool::weighted(0.3), (page, line, code) in (0u32..3, 0u32..14, -4i32..2), keys in prop_oneof![1 => Just(0u32), 2 => prop::sample::select(vec![4u32, 0x4000, 8, 0x8000, 0x20, 0x2000, 1, 0x10, 0x1000, 0x400, 0x800, 0x200, 2])]) {
        let _rom = install_rom_doubles();
        let _count = hw::install_count(vec![n.seed as u32]);
        let mut s = put_race(&n, &c, &o, &t);
        // The judge is the only element of its pool.
        let judges = POOL_LIST + 0x80;
        for (a, v) in [
            (POOL_LIST, judges),
            (POOL_LIST + 4, 0),
            (judges, JUDGE),
            (judges + 8, 1),
            (judges + 0xC, 0x200),
            (judges + 0x10, VIEW),
            (judges + 0x24, 0),
            (VIEW + 4, n.seed as u32 & !0x1000 | if alone { 0x1000 } else { 0 }),
            (WAITS, state),
            (0x800A_26F8, u32::from(kept)),
            (FADE, there.to_bits()),
            (SWITCHES, c.seed as u32 & !1 | u32::from(text)),
            // What the menu needs.
            (0x8009_B800, page),
            (0x8009_B7DC, line),
            (0x8009_B7D4, code as u32),
            (0x8009_B7E8, 0),
            (0x800D_578C, t.few % 3),
            (0x800D_5718, 0),
            (0x800D_571C, 1),
            (0x800D_5720, 2),
            (0x8009_B7F4, 1),
            (0x8009_B7F8, 3),
            (0x8009_B7FC, 2),
            (0x8009_B808, t.bits),
            (0x8009_B80C, t.few),
            (0x800D_7700, keys),
            (0x800D_7704, keys.rotate_left(7)),
        ] {
            wr(&mut s, a, v);
        }
        s.rdram.mem().write_bytes(0x8000_0510, b"What it was made of\0");
        s.rdram.mem().write_f64(0x8012_0BF0, length);
        s.randomise_memory(n.seed ^ 0xF2D0, SP_AT - 0x200, 0x200);
        let after = run("func_8002F2D0", misc::func_8002F2D0, &s)?;
        let step = 4.0 * length;
        let (want, now) = match state {
            3 if there <= 0.0 => (there, if kept { 3 } else { 0 }),
            3 => (((f64::from(there) - step) as f32).max(0.0), 3),
            2 => {
                let x = (f64::from(there) + step) as f32;
                if x > 1.0 { (1.0, 1) } else { (x, 2) }
            }
            _ => (there, state),
        };
        prop_assert_eq!(float(&after, FADE), want);
        // (A key of the menu's may end it.)
        if keys == 0 {
            prop_assert_eq!(word(&after, WAITS), now);
        }
        if text && word(&s, COUNT) < 0x40 {
            let first = shown(&s, &after).swap_remove(0);
            prop_assert!(String::from_utf8_lossy(&first.0).contains("What it was made of"));
            prop_assert_eq!((first.1, first.2), ([0x1E, 0xD2], u32::MAX));
        }
    }
}

// ---- func_80030FF8, func_80031324: a new scene ----

const CMAN: u32 = 0x634D_616E;
const MEMORY: u32 = 0x8000_0318;
const PICTURES: u32 = 0x8011_4538;
const IMAGE: u32 = 0x800D_9DB4;
const HEAP_BEGIN: u32 = 0x800D_9DB8;
const BEGUN: u32 = 0x800A_2844;
const TRACK_MODEL: u32 = 0x800A_284C;

#[derive(Clone, Debug)]
struct Scene {
    seed: u64,
    memory: u32,
    begun: u16,
    track: Option<u32>,
    sky: Option<u32>,
    cameras: u32,
    sizes: [u32; 3],
    count: u32,
}

fn scene() -> BoxedStrategy<Scene> {
    let model = || 0..difftest::world::blocks().models.count as u32;
    (
        (any::<u64>(), prop_oneof![2 => Just(0x80_0000u32), 2 => Just(0x40_0000u32), 1 => 0x40_0000u32..0x90_0000], prop_oneof![1 => Just(0u16), 1 => any::<u16>()]),
        (prop::option::weighted(0.5, model()), prop::option::of(model()), 0u32..4, prop::array::uniform3((0x50u32..0x80).prop_map(|k| 4 * k)), 0u32..0x4000_0000),
    )
        .prop_map(|((seed, memory, begun), (track, sky, cameras, sizes, count))| Scene { seed, memory, begun, track, sky, cameras, sizes, count })
        .boxed()
}

fn put_scene(c: &Scene) -> State {
    let mut s = state(c.seed, HEAP_8MB.cursor);
    s.randomise_memory(c.seed ^ 0x1324, 0x8014_2000, 0x2000);
    s.randomise_memory(c.seed ^ 0x1325, SP_AT - 0x400, 0x400);
    put_pools(&mut s, c.seed, &[(CMAN, c.cameras, c.sizes[0]), (JUDGE, 0, c.sizes[1]), (0x4861_6E67, 0, c.sizes[2])]);
    for k in 0..3 {
        // (What the elements' flags become: none left out.)
        wr(&mut s, POOL_LIST + 0x40 + 0x40 * k + 4, 0x31);
    }
    for k in 0..c.cameras {
        wr(&mut s, 0x8014_2000 + c.sizes[0] * k + 4, k << 16);
    }
    for (a, v) in [(TRACK_MODEL, c.track), (0x800A_2850, None), (0x800A_2854, c.sky)] {
        wr(&mut s, a, v.unwrap_or(u32::MAX));
    }
    for (a, v) in [(MEMORY, c.memory), (PICTURES, if c.memory >= 0x80_0000 { 0x8063_B800 } else { 0x8038_F800 }), (0x8009_B790, 0x8070_0000), (HEAP_BEGIN, c.seed as u32), (0x800A_675C, 0), (0x800A_6760, c.count)] {
        wr(&mut s, a, v);
    }
    wh(&mut s, BEGUN, c.begun);
    s
}

/// Where the heap begins and ends, and what is shown.
fn begins(s: &State, after: &State, c: &Scene) -> Result<(), TestCaseError> {
    let shown = word(s, PICTURES);
    let end = if c.memory >= 0x80_0000 { shown - 2 * 4 * 640 } else { shown };
    prop_assert_eq!([word(after, HEAP_BEGIN), word(after, HEAP_BEGIN + 4)], [0x8014_D7E0, end]);
    prop_assert_eq!(half(after, BEGUN), 1);
    if c.begun == 0 {
        prop_assert_eq!(word(after, IMAGE), shown);
    } else {
        prop_assert_eq!((word(after, IMAGE), half(after, 0x800D_6996)), (word(s, IMAGE), 2));
    }
    prop_assert!((1..10).all(|k| word(after, CURSORS + 4 * k) == 0));
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    #[test]
    fn func_80030FF8(c in scene(), a: u32, b: u32) {
        let _rom = install_rom_doubles();
        let (_devices, _) = hw::install_devices(&[]);
        let mut s = put_scene(&c);
        (s.ctx.gpr[A0], s.ctx.gpr[A1]) = (sext(a), sext(b));
        let after = run("func_80030FF8", misc::func_80030FF8, &s)?;
        begins(&s, &after, &c)?;
    }

    #[test]
    fn func_80031324(c in scene(), a: u32, b: u32, given in prop_oneof![1 => Just(0u32), 1 => any::<u32>()]) {
        let _rom = install_rom_doubles();
        let (_devices, _) = hw::install_devices(&[]);
        let _count = hw::install_count(vec![c.count, c.count + 5000]);
        let (_mask, _) = hw::install_int_mask(0x3F);
        let mut s = put_scene(&c);
        (s.ctx.gpr[A0], s.ctx.gpr[A1]) = (sext(a), sext(b));
        wr(&mut s, 0x800D_697C, given);
        let after = run("func_80031324", misc::func_80031324, &s)?;
        begins(&s, &after, &c)?;
        prop_assert_eq!(word(&after, 0x800D_698C), if given & 0x200 == 0 { a as i16 as i32 as u32 } else { word(&s, 0x800D_698C) });
        prop_assert_eq!([word(&after, 0x8009_B778), word(&after, 0x8012_0BE8)], [0, 0]);
    }
}
