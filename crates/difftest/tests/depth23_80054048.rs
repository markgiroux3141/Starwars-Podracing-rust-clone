//! Depths 21 to 23, game::misc: a race's step (func_80054048), what happens to
//! a pod's engines (func_8006BB50, func_8006CA2C) and a figure's moods
//! (func_80060DE4). Recompiled C vs Rust with the callees as C, the voices'
//! banks from baserom.z64 (read at test time; nothing ROM-derived is stored in
//! the repository): registers and whole RDRAM (`compare`), and facts asserted
//! beside.

// Tests are named after the functions (func_80054048), capitals included.
#![allow(non_snake_case)]

use std::sync::OnceLock;

use difftest::hw;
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
/// What is said next: index, kind, voice.
const SAID_NEXT: u32 = 0x8009_ADE8;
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

/// The handle of a sound, -1 if there is none.
fn handle(s: &State, (kind, i): (u32, u32), index: u32) -> u64 {
    let mut w = s.clone();
    (w.ctx.gpr[A0], w.ctx.gpr[A1], w.ctx.gpr[A2], w.ctx.gpr[SP]) = (sext(kind), sext(i), sext(index), sext(SP_AT - 0x200));
    w.run(game::imports::func_80008F6C);
    w.ctx.gpr[V0]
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

/// What was said from the state of [`quiet`]: the last things, the oldest first.
fn said(after: &State) -> Vec<i16> {
    (0..3).map(|k| half(after, misc::RECENT + 2 * k)).filter(|h| !(0x7000..0x7003).contains(h)).collect()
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

/// Who speaks for the pod: its pilot, or without the memory pak and the flags
/// 0x120 nobody.
fn speaker(flags: u32, pak: bool, pilot: u32) -> (u32, u32) {
    (1, if pak || flags & 0x120 != 0 { pilot } else { u32::MAX })
}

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

// ---- func_8006BB50: a pod has hit something ----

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

/// The pod's flags after func_80070764 with these `engines`.
fn grief(flags: [u32; 2], engines: u32) -> [u32; 2] {
    let happens = (flags[0] & 0x20 != 0 || flags[1] & 0x400_0000 != 0) && flags[1] & 0x4000 == 0 && flags[0] & 0x7000 == 0;
    if !happens {
        return flags;
    }
    let lost = if engines & 2 != 0 { 0x8000 } else { (engines & 1) << 16 };
    [flags[0] & !0xA0_0000, flags[1] | 0x4000 | lost]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(768))]

    #[test]
    fn func_8006BB50(seed: u64, cursor in heap(), noise: [u32; 2], stop in prop_oneof![7 => Just(0u32), 1 => 1u32..8], passes in prop::array::uniform2(prop::bool::weighted(0.1)), fast in prop::bool::weighted(0.7),
                     hit in (prop_oneof![1 => Just(325.0f32), 1 => 0.0f32..325.0, 6 => 325.0f32..900.0], prop_oneof![1 => Just(140.0f32), 1 => 0.0f32..140.0, 6 => 140.0f32..900.0]), quiet_race in prop::bool::weighted(0.1),
                     speed in prop_oneof![1 => Just(200.0f32), 1 => -50.0f32..200.0, 3 => 200.0f32..900.0], side in prop_oneof![1 => Just(0.0f32), 4 => -50.0f32..50.0], pak: bool, pilot in 0u32..23, random: u32) {
        let _rom = install_rom_doubles();
        let mut s = quiet(seed, cursor, |_| -0.25);
        put_random(&mut s, random);
        let bit = |on: bool, b: u32| if on { b } else { 0 };
        let flags = [
            noise[0] & !0x7000 & !0x80 | stop << 12 | bit(!fast, 0x80),
            noise[1] & !0x1200_0000 | bit(passes[0], 0x200_0000) | bit(passes[1], 0x1000_0000),
        ];
        put_pod(&mut s, seed, flags, pak, pilot);
        put_smoke(&mut s, seed, [[1.0, 2.0, 3.0], [-4.0, 5.0, -6.0]]);
        wf(&mut s, POD + 0x1A0, speed);
        wf(&mut s, POD + 0x1F4, side);
        wr(&mut s, 0x800A_52D4, bit(quiet_race, 0x101));
        (s.ctx.gpr[A0], s.ctx.gpr[A1], s.ctx.gpr[A2]) = (sext(POD), sext(hit.0.to_bits()), sext(hit.1.to_bits()));
        let after = run("func_8006BB50", misc::func_8006BB50, &s)?;
        let hard = hit.0 > rf(&s, 0x800A_5B54) && hit.1 > rf(&s, 0x800A_5B58) && !quiet_race;
        let mut want = (flags, word(&s, POD + 0x18C));
        if stop != 0 || passes[0] {
        } else if passes[1] {
            want.0[1] &= !0x1000_0000;
        } else if hard && (speed < 200.0 || !fast) {
            want.0[0] |= 0x1000;
        } else if hard {
            want = (grief(flags, if side < 0.0 { 1 } else { 2 }), 5.0f32.to_bits());
            want.0[0] |= 0x80_0000;
        }
        prop_assert_eq!(([0x60, 0x64].map(|k| word(&after, POD + k)), word(&after, POD + 0x18C)), want);
    }
}

// ---- func_8006CA2C: a pod's engine parts burn and are repaired ----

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

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2048))]

    #[test]
    fn func_8006CA2C(seed: u64, cursor in heap(), c in engines(), pak: bool, pilot in 0u32..23, random: u32) {
        let _rom = install_rom_doubles();
        let mut s = quiet(seed, cursor, |_| -0.25);
        put_random(&mut s, random);
        put_engines(&mut s, seed, &c, pak, pilot);
        let after = run("func_8006CA2C", misc::func_8006CA2C, &s)?;
        let numbers = randoms(&s, 24);
        let mut random = numbers.iter().copied();
        let dt = c.dt as f32;
        // Which part is repaired, which fires may go out.
        let timer = if c.flags[0] & 0x400 != 0 { rf(&s, 0x800A_D618) } else { c.timer - dt };
        prop_assert_eq!(rf(&after, POD + 0x2BC), timer);
        let mut parts = c.parts.clone();
        let mut one = parts.iter().rposition(|p| p.2 & 4 != 0);
        parts.iter_mut().for_each(|p| p.2 &= !0x14);
        if timer > 0.0 {
            if one.is_none() {
                let mut worst = 0.5;
                for (i, p) in parts.iter().enumerate() {
                    if p.1 > worst {
                        (one, worst) = (Some(i), p.1);
                    }
                }
            }
            if let Some(i) = one {
                if f64::from(parts[i].1) > f64::from(parts[i].0) * 0.5 {
                    parts[i].2 |= 4;
                }
            }
            if c.flags[1] & 0x4_0000 == 0 {
                parts.iter_mut().filter(|p| p.2 & 8 != 0).for_each(|p| p.2 |= 0x10);
            }
        }
        for p in &mut parts {
            if p.2 & 4 != 0 {
                p.1 += (p.0 * 0.5 - p.0) * (0.5 * c.rate) * dt;
            }
            if p.2 & 0x10 != 0 && f64::from(random.next().unwrap()) < double(&s, 0x800A_D628) {
                p.2 &= !8;
            }
        }
        for (k, p) in (0..).zip(&parts) {
            prop_assert_eq!((rf(&after, POD + 0x288 + 4 * k), word(&after, POD + 0x2A0 + 4 * k)), (p.1, p.2));
        }
        // The pilot of them.
        let who = speaker(c.flags[0], pak, pilot);
        let repairs = parts.iter().any(|p| p.2 & 4 != 0);
        let mut talks = None;
        if c.flags[0] & 0x20 != 0 {
            if !repairs {
                talks = c.said.then_some(0xB);
            } else if random.next().unwrap() < rf(&s, 0x800A_D630) {
                talks = (!c.said).then_some(0xA);
            }
        }
        let flag = word(&s, FLAG_WORDS + 4 * c.channel);
        prop_assert_eq!(word(&after, FLAG_WORDS + 4 * c.channel), if talks.is_some() { flag ^ REPAIRS } else { flag });
        let mut want: Vec<i16> = vec![];
        if let Some(thing) = talks {
            let h = handle(&s, who, thing);
            if h != u64::MAX {
                random.next();
                want.push(h as i16);
            }
        }
        // The engines.
        let burst = [0, 3].map(|k| parts[k..k + 3].iter().any(|p| p.1 >= 1.0));
        let until = if burst == [false; 2] { random.next().unwrap() * 4.0 + 6.0 } else if c.flags[0] >> 30 & 1 != 0 { 0.0 } else { c.until - dt };
        prop_assert_eq!(rf(&after, POD + 0x2C0), until);
        let mut flags = c.flags;
        if until <= 0.0 {
            let engines = match burst {
                [true, true] => if random.next().unwrap() < 0.5 { 1 } else { 2 },
                [first, _] => if first { 1 } else { 2 },
            };
            flags = grief(flags, engines);
        }
        prop_assert_eq!([0x60, 0x64].map(|k| word(&after, POD + k)), flags);
        if flags == c.flags {
            prop_assert_eq!(said(&after), want);
        }
    }
}

// ---- func_80060DE4: a figure's new mood ----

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

/// The figure with a kind that has what the mood may play.
fn fitted(mut c: Figure, mood: u32) -> Figure {
    // The moods 25 and 26 change the other one's.
    let other = match (mood, c.other) {
        (25, 0x20) => 0x25,
        (25, 0x1D) => 0x23,
        (26, 0x20) => 0x26,
        (26, 0x1D) => 0x24,
        _ => mood,
    };
    let has = |c: &Figure| [mood, other].iter().all(|&mood| clips(c, mood, false).iter().chain(&clips(c, mood, true)).all(|&clip| has_clip(c.kind, clip)));
    if !has(&c) {
        c.clip = 1;
    }
    let kinds = [c.kind, 1, 2, 3];
    c.kind = *kinds.iter().find(|&&kind| has(&Figure { kind, ..c.clone() })).unwrap_or_else(|| panic!("no kind for {mood}"));
    c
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

fn figure_check(s: &State, c: &Figure, mood: u32) -> Result<State, TestCaseError> {
    let after = run("func_80060DE4", misc::func_80060DE4, s)?;
    let o = |s: &State, k: u32| word(s, FIGURE + k);
    let animation = |k: u32| ANIMATIONS + 0x200 * k;
    if c.none {
        prop_assert!((0..0xC8).step_by(4).all(|k| o(&after, k) == o(s, k)));
        return Ok(after);
    }
    prop_assert_eq!([0x14, 0x18].map(|k| o(&after, k)), [mood, 0]);
    if c.kind == 6 {
        prop_assert!((0x1C..0xC8).step_by(4).all(|k| o(&after, k) == o(s, k)));
        return Ok(after);
    }
    let there = c.place.is_some_and(|p| p == [c.to[0], c.to[1]]);
    let clip = o(&after, 0x88);
    prop_assert!(clips(c, mood, there).contains(&clip), "{:#X}", clip);
    let stopped = mood == 0;
    let backwards = mood == 20 && clip == 0xB && f32::from_bits(o(&after, 0x78)) < 0.0;
    let speed = if stopped { None } else { Some(if mood == 46 { 0.5 } else if backwards { -1.0 } else { c.speed.abs() }) };
    if let Some(speed) = speed {
        prop_assert_eq!(f32::from_bits(o(&after, 0x78)), speed);
    }
    for k in 0..c.animations {
        let flags = word(&after, animation(k) + 0x100);
        // (What plays it can set and clear others.)
        prop_assert_eq!(flags >> 28 & 1, u32::from(!stopped));
    }
    if mood == 18 {
        let k = o(&after, 0xA4);
        let many = if there { 2 } else { 5 };
        prop_assert!(k < many);
        prop_assert_ne!(k, c.last);
    } else {
        prop_assert_eq!(o(&after, 0xA4), c.last);
    }
    let time = f32::from_bits(o(&after, 0x1C));
    match mood {
        14 => prop_assert!((8.0..=12.0).contains(&time)),
        29 | 32 => prop_assert!((3.0..=5.0).contains(&time)),
        _ => prop_assert_eq!(o(&after, 0x1C), o(s, 0x1C)),
    }
    // The other one goes with it.
    let other = |s: &State| word(s, OTHER + 0x14);
    let then = match (mood, c.other) {
        (25, 0x20) => 0x25,
        (25, 0x1D) => 0x23,
        (26, 0x20) => 0x26,
        (26, 0x1D) => 0x24,
        _ => c.other,
    };
    prop_assert_eq!(other(&after), then);
    if !matches!(mood, 17 | 25 | 26 | 29 | 35..=39) {
        prop_assert_eq!(said(&after), Vec::<i16>::new());
    }
    Ok(after)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(4096))]

    #[test]
    fn func_80060DE4(seed: u64, cursor in heap(), c in figure(), mood in prop_oneof![1 => prop::sample::select(vec![1u32, 6, 8, 14, 18, 19, 25, 26, 39]), 1 => prop_oneof![Just(17u32), Just(20), Just(29)], 3 => 0u32..67, 1 => prop_oneof![Just(67u32), any::<u32>()]], random: u32) {
        let _rom = install_rom_doubles();
        let c = fitted(c, mood);
        let s = put_figure(seed, cursor, &c, mood, random);
        figure_check(&s, &c, mood)?;
    }
}

/// The ways a figure turns, by hand; it arrives by the angle kept.
#[test]
fn func_80060DE4_turns() {
    let _rom = install_rom_doubles();
    let base = Figure { kind: 1, none: false, before: 0, clip: 7, last: 0, speed: 1.0, at: [1.0; 3], to: [1.0; 3], place: None, angles: [0.0; 2], animations: 1, other: 0, menu: 0, pilot: 0, flags: 0 };
    let go = |from: f32, to: f32, before: u32| {
        let c = Figure { angles: [from, to], before, ..base.clone() };
        let after = figure_check(&put_figure(3, HEAP_8MB.cursor, &c, 20, 1), &c, 20).unwrap();
        (word(&after, FIGURE + 0x88), rf(&after, FIGURE + 0x78))
    };
    for (to, want) in [(0.0, (1, 1.0)), (5.0, (1, 1.0)), (84.0, (1, 1.0)), (86.0, (0xB, 1.0)), (-86.0, (0xB, -1.0)), (174.0, (0xB, 1.0)), (176.0, (0xC, 1.0)), (-176.0, (0xC, 1.0))] {
        assert_eq!(go(0.0, to, 0), want, "{to}");
        assert_eq!(go(170.0, to - 190.0, 0x13), want, "{to}");
    }
}

// ---- func_80054048: a race's step ----

const RACE: u32 = 0x8014_0000;
const RACERS: u32 = 0x8014_5000;
const PILOTS: u32 = 0x8014_8800;
const LAST: u32 = 0x8011_C7E8;
/// The records' list, then the four players'.
const RECORD_LIST: u32 = 0x8011_B1B8;
/// Far up in the heap: the track and the pods.
const SPLINE: u32 = 0x8070_0000;
const POINTS: u32 = 0x8070_1000;
const MARKERS: u32 = 0x8070_2000;
const PODS: u32 = 0x8070_4000;
const N: u32 = 12;
/// What the pods' progress is worked out from: a pair for each part.
const PROGRESS: u32 = 0x8012_0408;
/// The track's parts.
const TABLE: u32 = 0x8011_DCF8;
const LAPS: u32 = 0x800A_6704;
const BEST_SAID: u32 = 0x10_0000;

fn pod(i: u32) -> u32 {
    PODS + 0x2000 * i
}

fn record(i: u32) -> u32 {
    RACERS + 0x88 * i
}

/// Twelve points along x, 10 a segment, and the walkers' steps larger than the
/// ROM's.
fn put_track(s: &mut State) {
    let wh = |s: &mut State, a: u32, v: u16| s.rdram.mem().write_u16(a, v);
    wh(s, SPLINE, 1);
    wr(s, SPLINE + 4, N);
    wr(s, SPLINE + 0xC, POINTS);
    for i in 0..N {
        let p = POINTS + 0x54 * i;
        for off in (0..0x54).step_by(4) {
            wr(s, p + off, 0);
        }
        wh(s, p, u16::from(i < N - 1));
        wh(s, p + 2, u16::from(i > 0));
        for k in 0..2 {
            wh(s, p + 4 + 2 * k, (i + 1).min(N - 1) as u16);
            wh(s, p + 8 + 2 * k, i.saturating_sub(1) as u16);
        }
        let x = 10.0 * i as f32;
        for (off, x) in [(0x10, x), (0x24, 1.0), (0x28, x - 10.0 / 3.0), (0x34, x + 10.0 / 3.0)] {
            wf(s, p + off, x);
        }
    }
    for a in [0x800A_DC54, 0x800A_DC58, 0x800A_DC64, 0x800A_DC68] {
        wf(s, a, 0.125);
    }
    for k in 0..0x200 {
        wr(s, TABLE - 0x400 + 4 * k, 0);
    }
}

fn put_walker(s: &mut State, a: u32, i: u32, t: f32, speed: f32) {
    for (off, v) in [(0, SPLINE), (0x10, i), (0x20, 0), (0x24, 0), (0x28, 0), (0x2C, 0)] {
        wr(s, a + off, v);
    }
    for k in 1..4 {
        wr(s, a + 0x10 + 4 * k, (i + k).min(N - 1));
    }
    wf(s, a + 4, speed);
    wf(s, a + 8, t);
}

#[derive(Clone, Debug)]
struct Runner {
    /// Bits 0 and 1: under way, finished.
    state: u32,
    player: bool,
    /// The point it is at: 2 (behind its walker), 7 (a lap done) or past the
    /// end (a lap done, some time ago).
    at: (u32, f32),
    moved: f32,
    lap: u32,
    whole: f32,
    laps: Vec<f32>,
    place: i16,
    last: i16,
    pilot: u32,
    out: bool,
    count: i32,
    said: bool,
    channel: u8,
}

fn runner() -> BoxedStrategy<Runner> {
    let time = || prop_oneof![6 => 0.0f32..400.0, 1 => 2999.9f32..3000.5];
    (
        (prop_oneof![5 => Just(1u32), 1 => 0u32..4], prop::bool::weighted(0.6), prop_oneof![1 => Just((2u32, 0.0f32)), 2 => Just((7, 0.0)), 3 => (Just(11u32), 0.0f32..4.0)], 0.5f32..9.0),
        (0u32..4, time(), prop::collection::vec(time(), 6)),
        (prop_oneof![2 => Just(1i16), 3 => 0i16..8], 0i16..4, prop_oneof![4 => 0u32..23, 1 => Just(14u32)], prop::bool::weighted(0.1), 0i32..600, prop::bool::weighted(0.3), 0u8..4),
    )
        .prop_map(|((state, player, at, moved), (lap, whole, laps), (place, last, pilot, out, count, said, channel))| Runner { state, player, at, moved, lap, whole, laps, place, last, pilot, out, count, said, channel })
        .boxed()
}

#[derive(Clone, Debug)]
struct Race {
    state: u32,
    /// What falls, on a track where something does.
    weather: Option<u32>,
    laps: u32,
    best: f32,
    markers: bool,
    walker: bool,
    /// Which of the records are players' (from 4 on: none).
    players: [u32; 4],
    dt: f64,
}

fn race() -> BoxedStrategy<Race> {
    (
        prop_oneof![8 => Just(1u32), 2 => 0u32..16],
        prop::option::weighted(0.7, 0u32..4),
        1u32..5,
        prop_oneof![2 => 0.0f32..400.0, 1 => Just(3000.0f32)],
        prop::bool::weighted(0.3),
        any::<bool>(),
        prop_oneof![1 => Just([9u32; 4]), 3 => prop::array::uniform4(0u32..6)],
        0.001f64..0.05,
    )
        .prop_map(|(state, weather, laps, best, markers, walker, players, dt)| Race { state, weather, laps, best, markers, walker, players, dt })
        .boxed()
}

fn put_race(seed: u64, cursor: u32, c: &Race, v: &[Runner], random: u32) -> State {
    let mut s = quiet(seed, cursor, |_| -0.25);
    put_random(&mut s, random);
    put_track(&mut s);
    put_time(&mut s, c.dt);
    s.randomise_memory(seed ^ 0x4048, SP_AT - 0x400, 0x400);
    s.randomise_memory(seed ^ 0x4049, LAST, 0x18);
    s.randomise_memory(seed ^ 0x404A, RACERS, 0x88 * 6);
    s.randomise_memory(seed ^ 0x404B, RACE, 0x200);
    s.randomise_memory(seed ^ 0x404C, MARKERS, 0x800);
    put_walker(&mut s, RACE + 0x34, 4, 0.5, 1.0);
    put_walker(&mut s, RACE + 0x134, 6, 0.25, 0.5);
    for k in 0..6 {
        let n = MARKERS + 0x80 * k;
        wr(&mut s, RACE + 0x10 + 4 * k, n);
        wr(&mut s, n, 0xD065);
        wr(&mut s, n + 0x14, 0);
    }
    for k in 0..24 {
        wf(&mut s, PROGRESS + 8 * k, 1.0);
        wf(&mut s, PROGRESS + 8 * k + 4, 0.0);
    }
    let track = if c.weather.is_some() { 1 } else { seed as u32 | 2 };
    for (a, x) in [(8, word(&s, RACE + 8) & !0xF | c.state), (0x130, u32::from(c.walker)), (0x1AC, track), (0x1BC, v.len() as u32), (0x1C0, c.weather.unwrap_or(0)), (0x1C8, c.laps), (0x1D0, c.best.to_bits())] {
        wr(&mut s, RACE + a, x);
    }
    wr(&mut s, 0x800A_52D0, u32::from(c.markers));
    wr(&mut s, LAPS, 0);
    wr(&mut s, RECORD_LIST, RACERS);
    for (k, &i) in (0..).zip(&c.players) {
        wr(&mut s, RECORD_LIST + 4 + 4 * k, if (i as usize) < v.len() { record(i) } else { 0 });
    }
    for (i, r) in (0..).zip(v) {
        let (e, o, seat) = (record(i), pod(i), PILOTS + 0x40 * i);
        s.randomise_memory(seed ^ 0x404D ^ u64::from(o), o, 0x200);
        s.rdram.mem().write_u16(e + 0x5C, r.place as u16);
        s.rdram.mem().write_u16(LAST + 2 * i, r.last as u16);
        wb(&mut s, e + 0x10, r.channel);
        let noise = (seed as u32).rotate_left(i);
        for (a, x) in [
            (e + 8, noise & !3 | r.state),
            (e + 0x18, seat),
            (e + 0x78, r.lap),
            (e + 0x84, o),
            (seat, r.pilot),
            (o + 0x60, noise & !0x20 & !0x4000 | u32::from(r.player) << 5),
            (o + 0x64, noise & !0x400_0000 & !(1 << 29) | u32::from(r.out) << 26),
            (o + 0x1998, r.count as u32),
            (o + 0x140, 0),
            (o + 0xEC, 0),
            (o + 0x114, 5),
        ] {
            wr(&mut s, a, x);
        }
        wf(&mut s, e + 0x74, r.whole);
        for (k, &x) in (0..).zip(&r.laps) {
            wf(&mut s, e + 0x60 + 4 * k, x);
        }
        // (The words `+0x74` on are the whole time and the lap.)
        wf(&mut s, e + 0x74, r.whole);
        wr(&mut s, e + 0x78, r.lap);
        put_walker(&mut s, o + 0xAC, if r.at.0 == 2 { 4 } else { r.at.0.min(10) - 1 }, 0.5, 0.0);
        let x = 10.0 * r.at.0 as f32 + r.at.1;
        for (k, p) in [x, 0.0, 0.0].into_iter().enumerate() {
            wf(&mut s, o + 0x50 + 4 * k as u32, p);
            wf(&mut s, o + 0x16C + 4 * k as u32, if k == 0 { p - r.moved } else { p });
        }
        for (off, x) in [(0xE0, 1.0), (0xE4, 1.0), (0xE8, 0.9999), (0x110, 0.0)] {
            wf(&mut s, o + off, x);
        }
        let channel = u32::from(r.channel);
        let flag = word(&s, FLAG_WORDS + 4 * channel) & !BEST_SAID | if r.said { BEST_SAID } else { 0 };
        wr(&mut s, FLAG_WORDS + 4 * channel, flag);
    }
    s.ctx.gpr[A0] = sext(RACE);
    s
}

/// Whether the racer completes a lap, and the frame's part since then, by the C
/// of func_80080BEC.
fn lap(s: &State, i: u32) -> (bool, f32) {
    let mut w = s.clone();
    let part = SP_AT - 0x300;
    (w.ctx.gpr[A0], w.ctx.gpr[A1], w.ctx.gpr[SP]) = (sext(pod(i)), sext(part), sext(SP_AT - 0x400));
    w.run(game::imports::func_80080BEC);
    let done = w.ctx.gpr[V0] == 1;
    (done, if done { rf(&w, part) } else { 0.0 })
}

/// What is said by a player's last lap, and what comes after it.
fn finish(s: &State, r: &Runner, best: bool) -> (Option<(u32, u32, u32)>, bool) {
    let pilot = (1, r.pilot, if r.place == 1 { 0xF } else { 0x10 });
    let first_or_late = r.place == 1 || r.place >= 5;
    if best && word(s, FLAG_WORDS + 4 * u32::from(r.channel)) & BEST_SAID != 0 {
        (None, false)
    } else if best && !first_or_late {
        (Some((6, 0, 0x27)), false)
    } else {
        (first_or_late.then_some(pilot), best)
    }
}

fn race_check(s: &State, c: &Race, v: &[Runner]) -> Result<State, TestCaseError> {
    let after = run("func_80054048", misc::func_80054048, s)?;
    let n = v.len() as u32;
    if c.state != 1 {
        prop_assert_eq!(word(&after, RACE + 8), word(s, RACE + 8));
        for i in 0..n {
            prop_assert!((0..0x88).step_by(4).all(|k| word(&after, record(i) + k) == word(s, record(i) + k)));
            let placed = word(&after, pod(i) + 0xF0) == word(s, pod(i) + 0xEC);
            prop_assert!(placed || c.state == 6);
        }
        return Ok(after);
    }
    let limit = rf(s, 0x800A_CEA8);
    let mut going = vec![];
    let mut times = vec![];
    let mut best = c.best;
    for (i, r) in (0..).zip(v) {
        let mut laps: Vec<f32> = (0..6).map(|k| rf(s, record(i) + 0x60 + 4 * k)).collect();
        let (mut whole, mut lap_now) = (r.whole, r.lap);
        let mut finished = r.state & 2 != 0;
        if r.state == 1 {
            let (done, part) = lap(s, i);
            if done {
                whole += part;
                laps[lap_now as usize] += part;
                if r.player {
                    best = best.min(laps[lap_now as usize]);
                }
                lap_now += 1;
                finished = lap_now == c.laps;
                if !finished {
                    laps[lap_now as usize] = 0.0;
                }
            }
            if finished {
                if n == 1 && r.player && lap_now < 5 {
                    let last = laps[lap_now as usize - 1];
                    let (says, later) = finish(s, r, last <= best);
                    let want = says.map(|(kind, i, thing)| handle(s, (kind, i), thing)).filter(|&h| h != u64::MAX);
                    prop_assert_eq!(said(&after), want.map(|h| h as i16).into_iter().collect::<Vec<_>>());
                    prop_assert_eq!([4, 8, 0].map(|k| word(&after, SAID_NEXT + k)), if later { [6, 0, 0x27] } else { [4, 8, 0].map(|k| word(s, SAID_NEXT + k)) });
                }
            } else {
                let on = |t: f32| ((f64::from(t) + (c.dt - f64::from(part))) as f32).min(limit);
                whole = on(whole);
                laps[lap_now as usize] = on(laps[lap_now as usize]);
                going.push(i);
            }
        }
        times.push((whole, laps, lap_now, finished));
    }
    let players: Vec<u32> = (1..5).map(|k| word(s, RECORD_LIST + 4 * k)).collect();
    let goes_on = going.iter().any(|&i| players[0] == 0 || players.contains(&record(i)));
    prop_assert_eq!(word(&after, RACE + 8), word(s, RACE + 8) & !0xF | if goes_on { 1 } else { 2 });
    prop_assert_eq!(rf(&after, RACE + 0x1D0), best);
    prop_assert_eq!(word(&after, RACE + 0xC), if goes_on { word(s, RACE + 0xC) } else { 0 });
    for (i, (r, (whole, laps, lap_now, finished))) in (0..).zip(v.iter().zip(times)) {
        let e = record(i);
        let flags = word(s, e + 8);
        prop_assert_eq!(word(&after, e + 8), if finished { flags | 2 } else { flags });
        if lap_now < 5 {
            prop_assert_eq!(word(&after, e + 0x78), lap_now);
            for k in 0..5 {
                prop_assert_eq!(rf(&after, e + 0x60 + 4 * k), laps[k as usize]);
            }
            let now = rf(&after, e + 0x74);
            if goes_on || finished {
                prop_assert_eq!(now, whole);
            } else {
                prop_assert!(now >= whole - 1.0 || now == whole, "{} {}", now, whole);
            }
        }
        // Just finished: slowed down, no player's any more.
        if finished && r.state == 1 {
            let o = pod(i);
            prop_assert_eq!([word(&after, o + 0x60) & 0xA0_00A0, word(&after, o + 0x64) >> 25 & 1], [0x80, 1]);
            if r.player {
                prop_assert_eq!(word(&after, o + 0x64) >> 26 & 1, 1);
            }
        }
    }
    Ok(after)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1536))]

    #[test]
    fn func_80054048(seed: u64, cursor in heap(), c in race(), v in prop_oneof![2 => prop::collection::vec(runner(), 1..2), 3 => prop::collection::vec(runner(), 0..5)], random: u32) {
        let _rom = install_rom_doubles();
        let _count = hw::install_count(vec![seed as u32; 8]);
        let s = put_race(seed, cursor, &c, &v, random);
        race_check(&s, &c, &v)?;
    }
}

/// What falls, by the lap and the weather: how many, the sizes, one more, the
/// alpha; and no lap, or another track.
#[test]
fn func_80054048_weather() {
    let _rom = install_rom_doubles();
    let runner = |lap: u32, at: (u32, f32)| Runner { state: 1, player: false, at, moved: 5.0, lap, whole: 0.0, laps: vec![1.0; 6], place: 1, last: 1, pilot: 0, out: false, count: 0, said: false, channel: 0 };
    let words = [0x8009_B884, 0x8009_B878, 0x8009_B87C, 0x8009_B880];
    let go = |weather: Option<u32>, lap: u32, at: u32| {
        let c = Race { state: 1, weather, laps: 4, best: 0.0, markers: false, walker: false, players: [9; 4], dt: 0.01 };
        let mut s = put_race(3, HEAP_8MB.cursor, &c, &[runner(lap, (at, 1.0))], 1);
        words.into_iter().for_each(|a| wr(&mut s, a, 0));
        wb(&mut s, 0x8009_B827, 0);
        let after = race_check(&s, &c, &[runner(lap, (at, 1.0))]).unwrap();
        (word(&after, words[0]), [1, 2, 3].map(|k| rf(&after, words[k])), word(&after, 0x8009_B824) & 0xFF)
    };
    let nothing = (0, [0.0; 3], 0);
    assert_eq!([go(None, 0, 7), go(Some(3), 1, 7), go(Some(0), 0, 2)], [nothing; 3]);
    assert_eq!(go(Some(0), 0, 7), (0x14, [25.0, 45.0, 0.0], 0));
    assert_eq!(go(Some(0), 1, 7), (0x3C, [20.0, 60.0, 0.0], 0x80));
    assert_eq!(go(Some(1), 0, 7), (0x3C, [20.0, 60.0, 0.0], 0x80));
    assert_eq!(go(Some(1), 2, 7), (0x50, [10.0, 90.0, 1.0], 0x14));
    assert_eq!(go(Some(2), 0, 7), (0x50, [10.0, 60.0, 0.0], 0x40));
    assert_eq!(go(Some(2), 1, 7), (0x50, [10.0, 90.0, 1.0], 0x14));
}

// ---- func_80063AA0, func_80063E4C, func_80063084: a figure's place ----

/// The sixteen places, 12 bytes each.
const PLACES: u32 = 0x800A_5100;

fn figure_at(k: u32) -> u32 {
    0x8014_2000 + 0xC8 * k
}

/// What the figure at `o` of a pool is: what [`put_figure`]'s is.
fn move_figure(s: &mut State, o: u32) {
    for off in (0..0xC8).step_by(4) {
        let v = word(s, FIGURE + off);
        wr(s, o + off, v);
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// The other one's mood is begun like the one by itself; no such element.
    #[test]
    fn func_80063AA0(seed: u64, cursor in heap(), c in figure(), k in prop_oneof![5 => 0u32..22, 1 => Just(22u32), 1 => 22u32..0x8000_0000], mood in 0u32..70, random: u32) {
        let _rom = install_rom_doubles();
        let c = fitted(c, mood);
        let mut s = put_figure(seed, cursor, &c, mood, random);
        if k < 22 && k != 0x15 {
            move_figure(&mut s, figure_at(k));
        }
        s.ctx.gpr[A0] = sext(k);
        let after = run("func_80063AA0", misc::func_80063AA0, &s)?;
        if k >= 22 {
            prop_assert!((0..22 * 0xC8).step_by(4).all(|off| word(&after, figure_at(0) + off) == word(&s, figure_at(0) + off)));
            prop_assert_eq!(after.ctx.gpr[A0], 0);
        } else if k != 0x15 {
            prop_assert_eq!(word(&after, figure_at(k) + 0x14), if c.none { c.before } else { mood });
        }
    }

    #[test]
    fn func_80063E4C(seed: u64, cursor in heap(), c in figure(), place in prop_oneof![4 => 0u32..4, 2 => 0u32..16, 1 => Just(16u32)], random: u32) {
        let _rom = install_rom_doubles();
        let c = fitted(c, 0);
        let mut s = put_figure(seed, cursor, &c, 0, random);
        if place < 16 {
            for off in [0, 4] {
                let v = word(&s, PLACES + 12 * place + off);
                wr(&mut s, FIGURE + 0x50 + off, v);
            }
        } else {
            wf(&mut s, FIGURE + 0x50, 12345.0);
        }
        let after = run("func_80063E4C", misc::func_80063E4C, &s)?;
        // The first of those at the same place.
        let xy = |a: u32| [rf(&s, a), rf(&s, a + 4)];
        let first = (0..16).find(|&k| xy(PLACES + 12 * k) == xy(FIGURE + 0x50));
        let goes = first.filter(|&k| k < 3);
        prop_assert_eq!(after.ctx.gpr[V0], u64::from(goes.is_some()));
        prop_assert_eq!(word(&after, FIGURE + 0xB8), goes.unwrap_or(word(&s, FIGURE + 0xB8)));
        let to = [0, 4, 8].map(|off| word(&after, FIGURE + 0x50 + off));
        match goes {
            Some(k @ 0..2) => {
                prop_assert_eq!(to, [0, 4, 8].map(|off| word(&s, PLACES + 12 * (k + 1) + off)));
                prop_assert_eq!(word(&after, FIGURE + 0xA0), 0);
            }
            // (The kind 2 may get the height it is at.)
            _ => prop_assert!(to[..2] == [0, 4].map(|off| word(&s, FIGURE + 0x50 + off)) && (c.kind == 2 || to[2] == word(&s, FIGURE + 0x58))),
        }
        if goes == Some(2) && !c.none {
            prop_assert_eq!(word(&after, FIGURE + 0x14), 0);
        }
    }

    /// Every kind, in every mood; both nodes, the first, none.
    #[test]
    fn func_80063084(seed: u64, cursor in heap(), c in figure(), many in prop_oneof![1 => Just(22u32), 1 => Just(60u32)], k in prop_oneof![5 => 0u32..60, 1 => Just(54u32), 1 => Just(55u32), 1 => Just(60u32)], mood in prop_oneof![1 => Just(0x1Bu32), 1 => Just(0x1Cu32), 3 => 0u32..67], nodes in 0u32..3,
                     at in prop::array::uniform3(-500.0f32..500.0), to in prop::array::uniform3(-500.0f32..500.0), angles in prop::array::uniform2(-180.0f32..180.0), random: u32) {
        let _rom = install_rom_doubles();
        let c = fitted(c, mood);
        let mut s = put_figure(seed, cursor, &c, mood, random);
        wr(&mut s, POOL_LIST + 0x40 + 8, many);
        let o = figure_at(k);
        s.randomise_memory(seed ^ 0x3084, 0x8014_7000, 0x300);
        let (pair, n) = (0x8014_7000u32, |i: u32| 0x8014_7100 + 0x80 * i);
        if k < many && o != OTHER {
            move_figure(&mut s, o);
            wr(&mut s, o + 0x30, pair);
        }
        for (a, v) in [(OTHER + 0x30, pair), (pair, if nodes > 0 { n(0) } else { 0 }), (pair + 4, if nodes > 1 { n(1) } else { 0 })] {
            wr(&mut s, a, v);
        }
        for i in 0..2 {
            wr(&mut s, n(i), 0xD065);
            wr(&mut s, n(i) + 0x14, 0);
            for off in 0..12 {
                wf(&mut s, n(i) + 0x1C + 4 * off, (seed.rotate_left(off + i) as i16 / 128).into());
            }
        }
        for i in 0..3 {
            wf(&mut s, 0x8014_7300 + 4 * i, at[i as usize]);
            wf(&mut s, 0x8014_7310 + 4 * i, to[i as usize]);
        }
        wf(&mut s, SP_AT + 0x10, angles[0]);
        wf(&mut s, SP_AT + 0x14, angles[1]);
        for (r, v) in [(A0, k), (A1, mood), (A2, 0x8014_7300), (A3, 0x8014_7310)] {
            s.ctx.gpr[r] = sext(v);
        }
        let after = run("func_80063084", misc::func_80063084, &s)?;
        if k >= many {
            return Ok(());
        }
        let v3 = |a: u32| [0, 4, 8].map(|off| rf(&after, a + off));
        // (The kind 2 may go to the height it is at.)
        let to = if c.kind == 2 { [to[0], to[1], rf(&after, o + 0x58)] } else { to };
        prop_assert_eq!([v3(o + 0x44), v3(o + 0x50), v3(o + 0x5C)], [at, to, at]);
        prop_assert_eq!([rf(&after, o + 0x68), rf(&after, o + 0x6C)], angles);
        // (The other one is there anyway.)
        let c = Figure { none: c.none && o != OTHER, ..c };
        let table = |i: u32| rf(&s, 0x800A_D390 + 4 * i);
        let size = match c.kind {
            1 => table(0),
            2 => table(match mood { 0x1B => 1, 0x1C => 2, _ => 3 }),
            3 => table(4),
            4 => 2.5,
            5 => table(5),
            6 => table(6),
            7 => table(7),
            8 => table(9),
            9 => table(10),
            10 => 1.5,
            11 => 2.0,
            12 => table(8),
            _ => rf(&s, o + 0x94),
        };
        prop_assert_eq!(rf(&after, o + 0x94).to_bits(), size.to_bits());
        if c.kind == 1 && k < 0x37 && !c.none && mood != 0 && mood != 20 && mood != 46 {
            let want = (f64::from(randoms(&s, 1)[0]) * 0.4 + 0.8) as f32;
            prop_assert!((rf(&after, o + 0x78) - want).abs() < 1.0e-5);
        }
        if nodes > 0 {
            // Hidden.
            prop_assert_eq!(word(&after, n(0) + 4) & 3, 0);
        }
        prop_assert_eq!(word(&after, o + 0x14), if c.none { word(&s, o + 0x14) } else { mood });
    }
}

// ---- func_8006373C: a figure turns ----

const WAIT: u32 = 0x800A_5B34;

#[derive(Clone, Debug)]
struct Turn {
    wait: i32,
    dt: f64,
    /// The height, the way's length and its angle; there already.
    height: f32,
    far: f32,
    way: f32,
    there: bool,
    fourth: bool,
}

fn turn() -> BoxedStrategy<Turn> {
    let angle = prop_oneof![4 => -180.0f32..180.0, 1 => prop::sample::select(vec![0.0f32, 90.0, 180.0])];
    (prop_oneof![6 => -2i32..1, 1 => 1i32..5], 0.0f64..0.1, prop_oneof![2 => Just(-60.0f32), 2 => Just(-145.0f32), 2 => -200.0f32..200.0], prop_oneof![1 => Just(0.0f32), 1 => 0.0f32..12.0, 2 => 30.0f32..40.0, 2 => 40.0f32..300.0], angle, prop::bool::weighted(0.4), prop::bool::weighted(0.5))
        .prop_map(|(wait, dt, height, far, way, there, fourth)| Turn { wait, dt, height, far, way, there, fourth })
        .boxed()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2048))]

    /// The angle it has near the one it turns to, half of the time.
    #[test]
    fn func_8006373C(seed: u64, cursor in heap(), mut c in figure(), t in turn(), kind in prop_oneof![4 => 1u32..4, 1 => 0u32..14], near in prop::option::of(-7.0f32..7.0), random: u32) {
        let _rom = install_rom_doubles();
        c.kind = kind;
        let (sin, cos) = t.way.to_radians().sin_cos();
        c.to = [if t.fourth { rf(&state(seed, cursor), PLACES + 0x24) } else { 7.0 }, 11.0, t.height];
        c.at = [c.to[0] + t.far * sin, c.to[1] - t.far * cos, t.height];
        if let Some(by) = near {
            c.angles[0] = if t.there || t.far < 11.0 || t.height == -145.0 && t.far < 34.0 { c.angles[1] } else { t.way } + by;
        }
        let mut s = put_figure(seed, cursor, &c, 0, random);
        put_time(&mut s, t.dt);
        wr(&mut s, WAIT, t.wait as u32);
        wr(&mut s, FIGURE + 0xA0, u32::from(t.there));
        let after = run("func_8006373C", misc::func_8006373C, &s)?;
        let v = |k: u32| rf(&after, FIGURE + k);
        if t.wait > 0 {
            prop_assert_eq!(word(&after, WAIT) as i32, t.wait - 1);
            prop_assert!((0..0xC8).step_by(4).all(|k| word(&after, FIGURE + k) == word(&s, FIGURE + k)));
            return Ok(());
        }
        prop_assert_eq!(word(&after, WAIT) as i32, t.wait);
        // (The mood after it may find it elsewhere: the word is no fact then.)
        let kept = t.there || t.height == -145.0 && t.far < 34.9;
        let there = kept || t.far < 10.0;
        let goal = if kept {
            c.angles[1]
        } else if t.far < 1.0 || (9.9..10.1).contains(&t.far) || (34.9..35.1).contains(&t.far) {
            return Ok(());
        } else {
            t.way
        };
        let whole = |x: f32| if x < -180.0 { x + 360.0 } else if x > 180.0 { x - 360.0 } else { x };
        let turn = whole(goal - c.angles[0]);
        // (The game's angle is a few hundredths off.)
        if (turn.abs() - 5.0).abs() < 0.2 || (turn.abs() - 180.0).abs() < 0.2 {
            return Ok(());
        }
        let mood = word(&after, FIGURE + 0x14);
        if turn.abs() < 5.0 {
            prop_assert!((v(0x68) - goal).abs() < 0.1, "{} {}", v(0x68), goal);
            let want = match (kind, there) {
                (1, _) => 0xA,
                (2, false) => 0x13,
                (2, true) => 0x11,
                (3, false) => 0x1E,
                (3, true) => if t.fourth { 0x1F } else { 0x1D },
                _ => c.before,
            };
            prop_assert_eq!(mood, if c.none { c.before } else { want });
        } else {
            prop_assert_eq!(mood, c.before);
            let rate = if t.height == -60.0 { 45.0 } else { 90.0 };
            let step = (rate * t.dt as f32).min(turn.abs());
            let want = whole(c.angles[0] + step.copysign(turn));
            prop_assert!(whole(v(0x68) - want).abs() < 0.1, "{} {}", v(0x68), want);
            prop_assert!((v(0x98) - turn.abs() / rate).abs() < 0.01);
        }
    }
}

// ---- func_8006BC74: two pods bump into each other ----

/// The size of a pod in the pool, and three of them far up in the heap.
const STRIDE: u32 = 0x2000;

#[derive(Clone, Debug)]
struct Bump {
    /// Bits 13, 14 of `+0x60` and 25 of `+0x64`, for both.
    out: [u32; 2],
    from: [[f32; 3]; 2],
    to: [[f32; 3]; 2],
    /// The other's place from the pod's, a third pod nearer or not.
    third: bool,
    alone: bool,
    mass: [f32; 2],
    speed: [f32; 2],
    dt: f64,
}

fn bump() -> BoxedStrategy<Bump> {
    let small = |r: f32| prop::array::uniform3(-r..r);
    let out = || prop_oneof![9 => Just(0u32), 1 => 1u32..8];
    (
        (out(), out(), small(300.0), small(12.0), prop_oneof![3 => small(6.0), 1 => small(25.0), 1 => Just([0.0f32; 3])], prop_oneof![3 => small(6.0), 1 => small(25.0), 1 => Just([0.0f32; 3])]),
        (prop::bool::weighted(0.1), prop::bool::weighted(0.05), prop::array::uniform2(0.2f32..3.0), prop::array::uniform2(prop_oneof![1 => 0.0f32..200.0, 3 => 200.0f32..900.0]), 0.005f64..0.05),
    )
        .prop_map(|((a, b, at, by, way, other), (third, alone, mass, speed, dt))| {
            let from = [at, [at[0] + by[0], at[1] + by[1], at[2] + by[2]]];
            let to = [[0, 1, 2].map(|k| from[0][k] + way[k]), [0, 1, 2].map(|k| from[1][k] + other[k])];
            Bump { out: [a, b], from, to, third, alone, mass, speed, dt }
        })
        .boxed()
}

fn put_bump(seed: u64, cursor: u32, c: &Bump, random: u32) -> State {
    let mut s = quiet(seed, cursor, |_| -0.25);
    put_random(&mut s, random);
    put_pod(&mut s, seed, [0; 2], seed & 1 != 0, (seed % 23) as u32);
    put_smoke(&mut s, seed, [[0.0; 3]; 2]);
    // The pods' pool: two or three, or this one alone; one that hears.
    let d = POOL_LIST + 0x40;
    for (off, v) in [(4, 1), (8, if c.alone { 1 } else if c.third { 3 } else { 2 }), (0xC, STRIDE), (0x10, PODS), (0x24, MARK)] {
        wr(&mut s, d + off, v);
    }
    put_time(&mut s, c.dt);
    s.randomise_memory(seed ^ 0xBC74, SP_AT - 0x400, 0x400);
    for i in 0..3u32 {
        let o = pod(i);
        let k = if i == 1 { 1 } else { 0 };
        s.randomise_memory(seed ^ 0xBC75 ^ u64::from(i), o, 0x500);
        let noise = (seed as u32).rotate_left(7 * i) & !0x7000 & !0x20;
        let more = (seed as u32).rotate_right(5 * i) & !0x400_0000 & !0x200_0000 & !0x1000_0000;
        for (off, v) in [(0, TEST), (4, 0), (0x14, 0), (0x60, noise | (c.out[k] & 3) << 13), (0x64, more | (c.out[k] >> 2) << 25), (0x1E70, SEAT)] {
            wr(&mut s, o + off, v);
        }
        for j in 0..3 {
            let away = if i == 2 { 0.01 } else { 0.0 };
            wf(&mut s, o + 0x50 + 4 * j, c.to[k][j as usize] + away);
            wf(&mut s, o + 0x2CC + 4 * j, c.to[k][j as usize] + away);
            wf(&mut s, o + 0x16C + 4 * j, c.from[k][j as usize] + away);
            wf(&mut s, o + 0x30 + 4 * j, if j == 2 { 1.0 } else { 0.1 });
            for off in [0x3C0, 0x400, 0x1DC] {
                wf(&mut s, o + off + 4 * j, j as f32 - 1.5);
            }
        }
        for (off, x) in [(0x9C, c.mass[k]), (0x1A0, c.speed[k]), (0x1F4, k as f32 - 0.5)] {
            wf(&mut s, o + off, x);
        }
        for j in 0..3 {
            wf(&mut s, o + 0x13D0 + 0x10 * j + 0xC, 0.5);
        }
    }
    s.ctx.gpr[A0] = sext(pod(0));
    s
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2048))]

    #[test]
    fn func_8006BC74(seed: u64, cursor in heap(), c in bump(), random: u32) {
        let _rom = install_rom_doubles();
        let s = put_bump(seed, cursor, &c, random);
        let after = run("func_8006BC74", misc::func_8006BC74, &s)?;
        let same = |i: u32| (0..0x500).step_by(4).all(|k| k == 0x150 || word(&after, pod(i) + k) == word(&s, pod(i) + k));
        let far: f32 = (0..3).map(|k| (c.to[1][k] - c.to[0][k]).powi(2)).sum();
        if c.out != [0; 2] || c.alone || far > 2500.0 {
            prop_assert!(same(0) && same(1) && same(2));
            return Ok(());
        }
        if c.third {
            // The third is a hundredth away, and goes the same way: they are
            // as close all the time, never hit.
            return Ok(());
        }
        // The closest approach in x and y.
        let d = |t: f64, k: usize| f64::from(c.from[0][k] - c.from[1][k]) * (1.0 - t) + f64::from(c.to[0][k] - c.to[1][k]) * t;
        let e = [0, 1].map(|k| d(1.0, k) - d(0.0, k));
        let n = e[0] * e[0] + e[1] * e[1];
        if n < 1.0e-3 {
            return Ok(());
        }
        let t = (-(d(0.0, 0) * e[0] + d(0.0, 1) * e[1]) / n).clamp(0.0, 1.0);
        let near = d(t, 0).hypot(d(t, 1));
        if (near - 10.0).abs() < 0.01 || (t - 0.01).abs() < 0.001 {
            return Ok(());
        }
        let hits = [0, 1].map(|i| word(&after, pod(i) + 0x14));
        if near > 10.0 || t < 0.01 {
            prop_assert!(same(0) && same(1));
            prop_assert_eq!(hits, [0; 2]);
            return Ok(());
        }
        prop_assert_eq!(hits, [1; 2]);
        let v = |i: u32, k: u32| f64::from(rf(&after, pod(i) + k));
        // They are 10 apart, about the middle, moved on.
        prop_assert!(((v(0, 0x50) - v(1, 0x50)).hypot(v(0, 0x54) - v(1, 0x54)) - 10.0).abs() < 0.01);
        for k in 0..2 {
            let off = 4 * k as u32;
            let on = |i: usize| f64::from(c.from[i][k]) + f64::from(c.to[i][k] - c.from[i][k]) * t;
            let way = |i: usize| f64::from(c.to[i][k] - c.from[i][k]) * f64::from(c.mass[i]);
            let want = (on(0) + on(1)) / 2.0 + (way(0) + way(1)) / f64::from(c.mass[0] + c.mass[1]) * (1.0 - t);
            let middle = (v(0, 0x50 + off) + v(1, 0x50 + off)) / 2.0;
            prop_assert!((middle - want).abs() < 0.02, "{} {}", middle, want);
            for i in 0..2 {
                prop_assert_eq!(rf(&after, pod(i) + 0x2CC + off), rf(&after, pod(i) + 0x50 + off));
                let moved = v(i, 0x50 + off) - f64::from(c.to[i as usize][k]);
                let was = f64::from(rf(&s, pod(i) + 0x1DC + off));
                prop_assert!((v(i, 0x1DC + off) - was - moved / 2.0).abs() < 0.001);
            }
            // Pushed apart: the directions are opposite.
            prop_assert_eq!(v(0, 0x144 + off), -v(1, 0x144 + off));
        }
        // How hard, and who comes to grief of it.
        for i in 0..2 {
            let k = i as usize;
            let hard = (v(i, 0x50) - f64::from(c.to[k][0])).hypot(v(i, 0x54) - f64::from(c.to[k][1])) / c.dt;
            prop_assert!((v(i, 0x150) - hard).abs() < 0.01 * hard + 1.0, "{} {}", v(i, 0x150), hard);
            let fast = c.speed[0].max(c.speed[1]) > rf(&s, 0x800A_5B54);
            let out = fast && rf(&after, pod(i) + 0x150) > rf(&s, 0x800A_5B58) && word(&s, 0x800A_52D4) == 0;
            let low = c.speed[k] < 200.0 || word(&s, pod(i) + 0x60) & 0x80 != 0;
            prop_assert_eq!(word(&after, pod(i) + 0x60) >> 12 & 1 != 0, out && low);
            prop_assert!(!(out && !low) || rf(&after, pod(i) + 0x18C) == 5.0);
        }
    }
}

// ---- func_8004FFA8: the hall where the menu is ----

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    #[test]
    fn func_8004FFA8(seed: u64, cursor in heap(), size in prop_oneof![1 => Just(1.0f32), 3 => 0.01f32..4.0], again: bool, random: u32) {
        const MENU: u32 = 0x8014_5000;
        const NODES: u32 = 0x8011_A2A8;
        let _rom = install_rom_doubles();
        let _count = hw::install_count(vec![seed as u32]);
        let mut s = quiet(seed, cursor, |_| -0.25);
        put_pools(&mut s, seed, &[(ELMO, 0, 0xC8), (TEST, 0, 0x40)]);
        put_random(&mut s, random);
        s.randomise_memory(seed ^ 0xFFA8, MENU, 0x100);
        s.randomise_memory(seed ^ 0xFFA9, SP_AT - 0x200, 0x200);
        // Nothing to wait for and no sound; the level 1 begins at the cursor.
        for (a, v) in [(MENU + 8, if again { seed as u32 | 1 } else { 0 }), (0x800A_68A0, 1), (0x8009_A2B8, 0), (CURSORS, cursor), (CURSORS + 4, cursor), (LEVEL, 1)] {
            wr(&mut s, a, v);
        }
        (s.ctx.gpr[A0], s.ctx.gpr[A1]) = (sext(MENU), sext(size.to_bits()));
        let after = run("func_8004FFA8", misc::func_8004FFA8, &s)?;
        prop_assert_eq!([word(&after, MENU + 0x14), word(&after, LEVEL)], [word(&s, MENU + 0x14) | 2, 2]);
        let hall = [0, 4, 8].map(|off| word(&s, 0x800A_5248 + off));
        for (k, off) in [(2, 0x20), (0, 0x24), (1, 0x2C), (3, 0x28), (4, 0x30)] {
            let node = word(&after, MENU + off);
            prop_assert_eq!(node, word(&after, NODES + 4 * k), "{:#X}", off);
            if k == 4 {
                continue;
            }
            prop_assert_eq!([0x40, 0x44, 0x48].map(|a| word(&after, node + a)), hall);
            for row in 0..3 {
                let long: f32 = (0..3).map(|c| rf(&after, node + 0x1C + 12 * row + 4 * c).powi(2)).sum::<f32>().sqrt();
                prop_assert!((long - size).abs() < 0.001 * size, "{} {}", long, size);
            }
        }
        let figure = word(&after, 0x8011_A9C8 + 16);
        prop_assert_eq!([word(&after, figure + 8), word(&after, figure + 0x14)], [6, 0x43]);
        let stands = [rf(&s, 0x800A_508C), rf(&s, 0x800A_5090), -60.0];
        prop_assert_eq!([0x44, 0x50].map(|off| [0, 4, 8].map(|a| rf(&after, figure + off + a))), [stands; 2]);
        // It looks that way.
        let to = [rf(&s, 0x800A_5080) - stands[0], rf(&s, 0x800A_5084) - stands[1]];
        let angle = (f64::from(rf(&after, figure + 0x68)) - 90.0).to_radians();
        let long = f64::from(to[0]).hypot(f64::from(to[1]));
        prop_assert!((f64::from(to[0]) - long * angle.cos()).abs() < 0.01 * long && (f64::from(to[1]) - long * angle.sin()).abs() < 0.01 * long, "{:?} {}", to, rf(&after, figure + 0x68));
    }
}
