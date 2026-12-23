//! Depths 20 to 22, game::misc: what is said and heard in a race and after
//! it (func_8001F48C, func_80060D70, func_80053C08, func_80070764,
//! func_80031C04) and the winners on the podium (func_80027150). Recompiled C
//! vs Rust with the callees as C, the voices' banks from baserom.z64 (read at
//! test time; nothing ROM-derived is stored in the repository): registers and
//! whole RDRAM (`compare`), and facts asserted beside.

// Tests are named after the functions (func_80027150), capitals included.
#![allow(non_snake_case)]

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

/// Which of the things func_800093B0 says with the random number `x`.
fn drawn(s: &State, who: (u32, u32), things: &[u32], x: f32) -> Option<u64> {
    let there: Vec<u64> = things.iter().map(|&t| handle(s, who, t)).filter(|&h| h != u64::MAX).collect();
    (!there.is_empty()).then(|| there[(x * (there.len() + 1) as f32) as usize % there.len()])
}

/// What was said from the state of [`quiet`]: the last things, the oldest first.
fn said(after: &State) -> Vec<i16> {
    (0..3).map(|k| half(after, misc::RECENT + 2 * k)).filter(|h| !(0x7000..0x7003).contains(h)).collect()
}

// ---- func_8001F48C, func_80060D70: a menu's keeper ----

const MENU: u32 = 0x8014_0000;

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    /// Any flags; both menus, any random number.
    #[test]
    fn func_8001F48C(seed: u64, cursor in heap(), flags in prop_oneof![4 => any::<u32>().prop_map(|x| x | 0x30), 1 => any::<u32>()], state in prop_oneof![1 => Just(0u32), 1 => any::<u32>()], random: u32) {
        let _rom = install_rom_doubles();
        let mut s = quiet(seed, cursor, |_| -0.25);
        put_random(&mut s, random);
        wr(&mut s, FLAG_WORDS, flags);
        wr(&mut s, MENU + 0x10, state);
        s.ctx.gpr[A0] = sext(MENU);
        let after = run("func_8001F48C", misc::func_8001F48C, &s)?;
        let (bit, first, later) = if state == 0 { (2, 1, [0x16, 0x17, 0x1E, 0x1F, 0x38]) } else { (8, 0xF, [0x29, 0x2E, 0x2F, 0x30, 0xC]) };
        let speaks = flags & 0x30 == 0x30;
        prop_assert_eq!(word(&after, FLAG_WORDS), if speaks { flags & !0x20 | bit } else { flags });
        let want = if !speaks {
            None
        } else if flags & bit == 0 {
            Some(handle(&s, (2, 0), first)).filter(|&h| h != u64::MAX)
        } else {
            drawn(&s, (2, 0), &later, randoms(&s, 1)[0])
        };
        prop_assert_eq!(said(&after), want.map(|h| h as i16).into_iter().collect::<Vec<_>>());
    }

    #[test]
    fn func_80060D70(seed: u64, cursor in heap(), flags in prop_oneof![4 => any::<u32>().prop_map(|x| x & !0x20 | 0x10), 1 => any::<u32>()], x in prop::array::uniform5(prop_oneof![4 => 1u32..0x40, 1 => any::<u32>()]), random: u32) {
        let _rom = install_rom_doubles();
        let mut s = quiet(seed, cursor, |_| -0.25);
        put_random(&mut s, random);
        wr(&mut s, FLAG_WORDS, flags);
        for (r, v) in [A0, A1, A2, A3].into_iter().zip(x) {
            s.ctx.gpr[r] = sext(v);
        }
        wr(&mut s, SP_AT + 0x10, x[4]);
        let after = run("func_80060D70", misc::func_80060D70, &s)?;
        let want = if flags & 0x30 == 0x10 { drawn(&s, (2, 0), &x, randoms(&s, 1)[0]) } else { None };
        prop_assert_eq!(said(&after), want.map(|h| h as i16).into_iter().collect::<Vec<_>>());
    }
}

// ---- func_80053C08: the pilots jeer ----

const RACE: u32 = 0x8014_0000;
const RACERS: u32 = 0x8014_5000;
const PODS: u32 = 0x8014_6000;
/// The pods' records are spread over each other: only their words `+0x60`, `+0x64`,
/// `+0x1998` are read.
const POD_SIZE: u32 = 0x10;
const PILOTS: u32 = 0x8014_8800;
const LAST: u32 = 0x8011_C7E8;
const MANY: u32 = 0x800A_CEA0;

#[derive(Clone, Debug)]
struct Racer {
    place: i16,
    last: i16,
    player: bool,
    out: bool,
    count: i32,
    pilot: u32,
}

fn racers() -> BoxedStrategy<Vec<Racer>> {
    let count = prop_oneof![3 => 0i32..400, 1 => 480i32..520, 1 => any::<i32>()];
    let one = (0usize..6, prop_oneof![1 => Just(0i16), 2 => Just(1), 2 => Just(-1), 1 => -3i16..4], prop::bool::weighted(0.5), prop::bool::weighted(0.15), count, prop_oneof![4 => 0u32..23, 2 => Just(14u32)], prop::bool::weighted(0.1));
    prop::collection::vec(one, 0..6)
        .prop_map(|v| {
            // The places 1, 2, .. in some order, some racers without one.
            let mut order: Vec<usize> = (0..v.len()).collect();
            for (i, r) in v.iter().enumerate() {
                order.swap(i, r.0 % v.len());
            }
            v.into_iter().zip(order).map(|((_, by, player, out, count, pilot, none), k)| {
                let place = if none { -(k as i16 % 2) } else { k as i16 + 1 };
                Racer { place, last: place + by, player, out, count, pilot }
            }).collect()
        })
        .boxed()
}

fn put_race(seed: u64, cursor: u32, v: &[Racer], random: u32) -> State {
    let mut s = quiet(seed, cursor, |_| -0.25);
    put_random(&mut s, random);
    s.randomise_memory(seed ^ 0x3C08, SP_AT - 0x88, 0x88);
    s.randomise_memory(seed ^ 0x3C09, LAST, 0x18);
    s.randomise_memory(seed ^ 0x3C0A, RACERS, 0x88 * 6);
    wr(&mut s, 0x8011_B1B8, RACERS);
    wr(&mut s, RACE + 0x1BC, v.len() as u32);
    for (i, r) in (0..).zip(v) {
        let (record, pod, seat) = (RACERS + 0x88 * i, PODS + POD_SIZE * i, PILOTS + 0x40 * i);
        s.rdram.mem().write_u16(record + 0x5C, r.place as u16);
        s.rdram.mem().write_u16(LAST + 2 * i, r.last as u16);
        // (No flag at all, too.)
        let noise = if seed >> 40 & 3 == 0 { 0 } else { (seed as u32).rotate_left(i) };
        for (a, x) in [
            (record + 0x84, pod),
            (record + 0x18, seat),
            (seat, r.pilot),
            (pod + 0x60, noise & !0x20 | u32::from(r.player) << 5),
            (pod + 0x64, noise & !0x400_0000 | u32::from(r.out) << 26),
            (pod + 0x1998, r.count as u32),
        ] {
            wr(&mut s, a, x);
        }
    }
    s.ctx.gpr[A0] = sext(RACE);
    s
}

/// Who says which of the things (none: nobody), and the random numbers used.
fn jeers(s: &State, v: &[Racer], i: usize, random: &mut std::slice::Iter<f32>) -> Option<(u32, [u32; 5])> {
    let r = &v[i];
    if !r.player || r.place <= 0 || r.place == r.last {
        return None;
    }
    let lost = r.last < r.place;
    if r.place != if lost { 2 } else { 1 } && random.next().unwrap() >= &0.25 {
        return None;
    }
    let other = r.place + if lost { -1 } else { 1 };
    let other = v.iter().enumerate().find(|&(k, x)| k != i && x.place == other && x.place > 0)?.1;
    let many = f64::from_bits(u64::from(word(s, MANY)) << 32 | u64::from(word(s, MANY + 4)));
    if other.player || other.out || f64::from(other.count) >= many {
        return None;
    }
    if !lost {
        return Some((other.pilot, [0x15, 1, 0x17, 3, 0x14]));
    }
    let proud = random.next().unwrap() < &0.5;
    Some((other.pilot, if !proud { [0x17, 0x17, 0x18, 0x19, 3] } else { [if other.pilot == 14 { 0x12 } else { 0x11 }, 0x12, 0x13, 0x14, 0x15] }))
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1024))]

    #[test]
    fn func_80053C08(seed: u64, cursor in heap(), v in racers(), random: u32) {
        let _rom = install_rom_doubles();
        let s = put_race(seed, cursor, &v, random);
        let after = run("func_80053C08", misc::func_80053C08, &s)?;
        for (i, r) in (0..).zip(&v) {
            prop_assert_eq!(half(&after, LAST + 2 * i), r.place);
        }
        prop_assert_eq!(half(&after, LAST + 2 * v.len() as u32), half(&s, LAST + 2 * v.len() as u32));
        let numbers = randoms(&s, 24);
        let mut random = numbers.iter();
        // (A pilot speaking says nothing more.)
        let (mut want, mut busy) = (vec![], vec![]);
        for i in 0..v.len() {
            if let Some((pilot, things)) = jeers(&s, &v, i, &mut random) {
                let Some(h) = drawn(&s, (1, pilot), &things, *random.next().unwrap()) else { continue };
                if !busy.contains(&pilot) {
                    busy.push(pilot);
                    want.push(h as i16);
                }
            }
        }
        if want.len() <= 3 {
            let mut said = said(&after);
            said.sort();
            want.sort();
            prop_assert_eq!(said, want);
        }
    }
}

// ---- func_80070764: a pod comes to grief ----

const POD: u32 = 0x8014_5000;
const SEAT: u32 = 0x8014_7000;
const SMOK: u32 = 0x536D_6F6B;
/// func_8005F31C, a verified callback: `[elem + 0x14] += 1`, `[elem + 0x18]
/// = arg` (see indirect.rs).
const MARK: u32 = 0x8005_F31C;
const MEMORY: u32 = 0x8000_0318;
const FLASH: u32 = 0x8014_7400;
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

/// A pod whose engine may be lost, and its flags.
#[allow(clippy::too_many_arguments)]
fn put_lost(seed: u64, cursor: u32, can: u32, noise: [u32; 2], pak: bool, pilot: u32, places: [[f32; 3]; 2], flash: bool, free: [bool; 4], random: u32) -> (State, [u32; 2]) {
    let mut s = quiet(seed, cursor, |_| -0.25);
    put_pools(&mut s, seed, &[(TEST, 0, 0x40), (SMOK, 4, 0x100)]);
    s.randomise_memory(seed ^ 0x767, PUFFS, 0x400);
    wr(&mut s, POOL_LIST + 0x80 + 0x24, MARK);
    for (k, free) in (0..).zip(free) {
        let e = PUFFS + 0x100 * k;
        wr(&mut s, e, SMOK);
        let h = word(&s, e + 4);
        wr(&mut s, e + 4, if free { h | 0x100 } else { h & !0x100 });
    }
    put_random(&mut s, random);
    // Clear of what stops it but for the bits of `can`.
    let flags = [
        noise[0] & !0x7000 & !0x20 | (can >> 1 & 7) << 12 | if noise[0] & 1 != 0 || noise[1] & 1 == 0 { 0x20 } else { 0 },
        noise[1] & !0x4000 & !0x400_0000 | (can & 1) << 14 | if noise[1] & 1 != 0 { 0x400_0000 } else { 0 },
    ];
    let flags = if can >> 4 & 1 != 0 { [flags[0] & !0x20, flags[1] & !0x400_0000] } else { flags };
    let flags = if can == 0x10 { [flags[0], 0] } else { flags };
    put_pod(&mut s, seed, flags, pak, pilot);
    for (at, p) in [0x3C0, 0x400].into_iter().zip(places) {
        for (k, x) in (0..).zip(p) {
            wf(&mut s, POD + at + 4 * k, x);
        }
    }
    // The flash: a node without children, one animation at its end.
    s.randomise_memory(seed ^ 0x768, FLASH, 0x300);
    for (a, v) in [(0x8011_C7A0, if flash { FLASH } else { 0 }), (0x8011_C7A4, FLASH + 0x100), (FLASH, 0xD065), (FLASH + 0x14, 0), (FLASH + 0x100, FLASH + 0x110), (FLASH + 0x104, 0), (FLASH + 0x110 + 0x100, seed as u32 & !0x1000_0000), (FLASH + 0x110 + 0x104, 2), (FLASH + 0x110 + 0x11C, FLASH + 0x280), (0x8011_C8D8, 7), (0x8011_C8DC, 5), (POD + 0x344, 0), (POD + 0x348, FLASH)] {
        wr(&mut s, a, v);
    }
    for (a, x) in [(FLASH + 0x110 + 0x108, 2.0), (FLASH + 0x110 + 0x114, 0.5), (FLASH + 0x280, 0.0), (FLASH + 0x284, 2.0)] {
        wf(&mut s, a, x);
    }
    (s, flags)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// Pods that can and can't, with any engine; a flash there or not, room for
    /// the smoke or not.
    #[test]
    fn func_80070764(seed: u64, cursor in heap(), can in prop_oneof![6 => Just(0u32), 1 => Just(0x10u32), 1 => 1u32..64], noise: [u32; 2], engines in prop_oneof![6 => 0u32..4, 1 => any::<u32>()], pak: bool, pilot in 0u32..23, places in prop::array::uniform2(prop::array::uniform3(-900.0f32..900.0)), flash: bool, free: [bool; 4], random: u32) {
        let _rom = install_rom_doubles();
        let (mut s, flags) = put_lost(seed, cursor, can, noise, pak, pilot, places, flash, free, random);
        (s.ctx.gpr[A0], s.ctx.gpr[A1]) = (sext(POD), sext(engines));
        let after = run("func_80070764", misc::func_80070764, &s)?;
        let happens = (flags[0] & 0x20 != 0 || flags[1] & 0x400_0000 != 0) && flags[1] & 0x4000 == 0 && flags[0] & 0x7000 == 0;
        if !happens {
            prop_assert_eq!([0x60, 0x64, 0x310].map(|k| word(&after, POD + k)), [flags[0], flags[1], word(&s, POD + 0x310)]);
            prop_assert_eq!(word(&after, RANDOM), random);
            return Ok(());
        }
        let engine = if engines & 2 != 0 { Some(0) } else { (engines & 1 != 0).then_some(1) };
        let lost = [0x8000, 0x1_0000];
        prop_assert_eq!(word(&after, POD + 0x60), flags[0] & !0xA0_0000);
        prop_assert_eq!(word(&after, POD + 0x64), flags[1] | 0x4000 | engine.map_or(0, |k: usize| lost[k]));
        prop_assert_eq!(f32::from_bits(word(&after, POD + 0x310)), randoms(&s, 1)[0] + 2.0);
        let part = word(&after, POD + 0x324);
        prop_assert_eq!(part, if flash { engine.map(|k| k as u32 + 1) } else { None }.unwrap_or(word(&s, POD + 0x324)));
        // Two puffs in the first free elements, where the engine was.
        let mut puffs = [(2.0f32, 1.0f32), (2.2, 3.0)].into_iter();
        for k in 0..4 {
            let e = PUFFS + 0x100 * k;
            let Some((size, by)) = (free[k as usize] && engine.is_some()).then(|| puffs.next()).flatten() else {
                prop_assert!((0..0x100).step_by(4).all(|off| word(&after, e + off) == word(&s, e + off)));
                continue;
            };
            prop_assert_eq!([0x68, 0x20].map(|off| f32::from_bits(word(&after, e + off))), [size, by]);
            prop_assert_eq!([0, 4, 8].map(|off| f32::from_bits(word(&after, e + 0x50 + off))), places[engine.unwrap()]);
        }
        let who = speaker(flags[0], pak, pilot);
        let things: &[u32] = if engine.is_some() { &[9; 5] } else { &[0xD, 0xE, 0xD, 0xE, 0xD] };
        // (The flash draws a number of random numbers of its own.)
        if engine.is_some() {
            let h = handle(&s, who, 9);
            prop_assert_eq!(said(&after), if h == u64::MAX { vec![] } else { vec![h as i16] });
        } else {
            let want = drawn(&s, who, things, randoms(&s, 2)[1]);
            prop_assert_eq!(said(&after), want.map(|h| h as i16).into_iter().collect::<Vec<_>>());
        }
    }
}

// ---- func_80031C04: a pod's sounds in its player's channel ----

const GROUND: u32 = 0x8014_7200;

#[derive(Clone, Debug)]
struct Heard {
    flags: [u32; 2],
    /// The parts' heats and whether they burn.
    parts: Vec<(f32, bool)>,
    speed: f32,
    /// The ground's flags, if there is a ground.
    ground: Option<u32>,
    channel: u32,
    current: i32,
    stopped: bool,
    said: u32,
}

fn heard() -> BoxedStrategy<Heard> {
    // Every other flag at random, these few rarely.
    let few = |bits: Vec<(u32, f64)>| (any::<u32>(), bits.into_iter().map(|(b, p)| prop::bool::weighted(p).prop_map(move |on| (b, on))).collect::<Vec<_>>()).prop_map(|(x, v)| v.into_iter().fold(x, |x, (b, on)| x & !b | if on { b } else { 0 }));
    (
        (prop_oneof![9 => few(vec![(0x1000, 0.05), (0x4000, 0.05), (0x80_0000, 0.3)]), 1 => Just(0u32)], prop_oneof![9 => few(vec![(0x400_0000, 0.1), (0x4000, 0.1), (0x200, 0.1), (0x2000, 0.4)]), 1 => Just(0u32)]),
        prop::collection::vec((prop_oneof![2 => Just(0.0f32), 3 => 0.0f32..1.2, 1 => -1.5f32..0.0], prop::bool::weighted(0.15)), 6),
        prop_oneof![1 => 0.0f32..50.0, 4 => 50.0f32..900.0, 1 => Just(50.0f32), 1 => Just(800.0f32)],
        prop::option::weighted(0.8, few(vec![(1, 0.1), (8, 0.5), (0x10, 0.5), (0x200, 0.5), (0x400, 0.5)])),
        (0u32..4, -1i32..13, any::<bool>(), few(vec![(0x4_0000, 0.5), (0x8_0000, 0.5)])),
    )
        .prop_map(|((a, b), parts, speed, ground, (channel, current, stopped, said))| Heard { flags: [a, b], parts, speed, ground, channel, current, stopped, said })
        .boxed()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2048))]

    #[test]
    fn func_80031C04(seed: u64, cursor in heap(), c in heard(), pak: bool, pilot in 0u32..23, random: u32) {
        let _rom = install_rom_doubles();
        let mut s = quiet(seed, cursor, |_| -0.25);
        put_random(&mut s, random);
        put_pod(&mut s, seed, c.flags, pak, pilot);
        s.randomise_memory(seed ^ 0x1C04, SEAT, 0x14);
        s.randomise_memory(seed ^ 0x1C05, GROUND, 0x40);
        wb(&mut s, SEAT + 0x10, c.channel as u8);
        for (k, &(heat, burns)) in (0..).zip(&c.parts) {
            wf(&mut s, POD + 0x288 + 4 * k, heat);
            wr(&mut s, POD + 0x2A0 + 4 * k, seed as u32 & !8 | u32::from(burns) << 3);
        }
        wf(&mut s, POD + 0x1A0, c.speed);
        // (A ground with nothing said of it.)
        let bare = seed >> 41 & 7 == 0;
        for (a, v) in [(POD + 0x140, c.ground.map_or(0, |_| GROUND)), (GROUND + 4, if bare { 0 } else { GROUND + 8 }), (GROUND + 8 + 0x2C, c.ground.unwrap_or(0)), (channels::CURRENT + 4 * c.channel, c.current as u32), (FLAG_WORDS + 4 * c.channel, c.said)] {
            wr(&mut s, a, v);
        }
        let record = CHANNELS + 28 * c.channel;
        s.rdram.mem().write_u16(record + 8, if c.stopped { 0 } else { 1 });
        s.ctx.gpr[A0] = sext(POD);
        let after = run("func_80031C04", misc::func_80031C04, &s)?;
        // The entries that one after the other want to sound, the last with
        // its own value; none: stopped.
        let mut hottest = -1.0;
        let mut burns = false;
        for &(heat, b) in &c.parts {
            if hottest < heat {
                hottest = heat;
                burns |= b;
            }
        }
        let silent = c.flags[0] & 0x5000 != 0;
        let mut value = None;
        let mut says = None;
        let mut flag = c.said;
        let mut stop = false;
        let mut wants = vec![];
        if c.flags[1] & 0x400_0000 != 0 {
            stop = true;
        } else if silent {
        } else if c.flags[1] & 0x4000 != 0 {
            wants.push(11);
        } else if burns {
            wants.push(9);
            value = Some((hottest * 248.0) as i32 as u16);
            says = (flag & 0x4_0000 == 0).then_some(0xC);
            flag |= 0x4_0000;
        } else {
            flag &= !0x4_0000;
            let boosts = c.flags[1] & 0x2000 != 0;
            if c.flags[1] & 0x200 != 0 {
                stop = true;
            } else if !boosts && c.flags[0] & 0x80_0000 != 0 {
                wants.push(3);
                value = Some((0xFAFAu32 >> ((1.0 - (c.speed / 800.0).min(1.0)) * 16.0) as u32) as u16);
            } else {
                if boosts {
                    wants.push(4);
                    says = (flag & 0x8_0000 == 0).then_some(2);
                    flag |= 0x8_0000;
                }
                if let Some(ground) = c.ground.filter(|_| c.speed > 50.0 && !bare) {
                    if ground & 1 != 0 {
                        stop = true;
                    } else if ground & 0x618 != 0 {
                        wants.push(0);
                    }
                }
            }
        }
        prop_assert_eq!(word(&after, FLAG_WORDS + 4 * c.channel), flag);
        let now = word(&after, channels::CURRENT + 4 * c.channel) as i32;
        let entry = |k: i32| channels::ENTRIES + 12 * k as u32;
        let mut current = c.current;
        let mut set = None;
        let mut stopped = c.stopped;
        for k in wants {
            if k > current || k == current && word(&s, entry(k) + 4) == 0 && stopped {
                current = k;
                set = Some(value.unwrap_or(half(&s, entry(k)) as u16));
                stopped = false;
            }
        }
        prop_assert_eq!(now, if stop { -1 } else { current });
        if let Some(value) = set.filter(|_| !stop) {
            prop_assert_eq!(half(&after, record + 4) as u16, value);
        }
        let want = says.map(|x| handle(&s, speaker(c.flags[0], pak, pilot), x)).filter(|&h| h != u64::MAX);
        prop_assert_eq!(said(&after), want.map(|h| h as i16).into_iter().collect::<Vec<_>>());
    }
}

// ---- func_80027150: the winners on the podium ----

const ELMO: u32 = 0x456C_6D6F;
/// The pilots' elements (from the 0x1Cth on, the second pool).
const FIGURES: u32 = 0x8014_3000 + 0xC8 * 0x1C;
const BEGIN: u32 = 0x800A_4BBC;
const TIME: u32 = 0x800D_7124;
const SPEEDS: u32 = 0x800D_7128;
const ANGLES: u32 = 0x800D_7138;
const SHOT: u32 = 0x800D_7144;
const FROM: u32 = 0x8011_8E10;
const AT: u32 = 0x8011_8ED0;
const SCENES: u32 = 0x8011_A508;
const MODELS: u32 = 0x8014_5000;
const CELLS: u32 = 0x8014_6000;

/// The podium's node, then each pilot's two.
fn node(k: u32) -> u32 {
    MODELS + 0x80 * k
}

#[derive(Clone, Debug)]
struct Podium {
    begin: bool,
    time: f32,
    shot: u8,
    dt: f32,
    speeds: [f32; 3],
    angles: [f32; 3],
    there: [bool; 7],
    pilots: [u8; 3],
    track: u8,
    winner: u8,
    /// Whether the voices 3 and 5 speak.
    busy: [bool; 2],
    /// Whether the winner has spoken.
    said: bool,
    buttons: u32,
    may: i32,
    name: bool,
    cheats: bool,
    stay: u32,
}

fn podium() -> BoxedStrategy<Podium> {
    let time = prop_oneof![4 => 0.0f32..37.5, 2 => prop::sample::select(vec![36.0f32, 34.0, 27.0, 24.0, 18.0, 13.0]), 2 => -0.1f32..0.1];
    (
        (prop::bool::weighted(0.25), time, prop_oneof![7 => 0u8..7, 1 => any::<u8>()], prop_oneof![4 => 0.01f32..0.06, 1 => Just(0.0f32)]),
        (prop::array::uniform3(-200.0f32..200.0), prop::array::uniform3(0.0f32..370.0), prop::array::uniform7(prop::bool::weighted(0.85)), prop::array::uniform3(0u8..23)),
        (0u8..25, 0u8..23, prop::array::uniform2(prop::bool::weighted(0.25)), any::<bool>()),
        (prop_oneof![2 => Just(0u32), 3 => 0u32..4, 1 => any::<u32>()], prop_oneof![4 => Just(1i32), 1 => Just(0), 1 => any::<i32>()], prop::bool::weighted(0.7), prop::bool::weighted(0.8), prop_oneof![2 => Just(0u32), 1 => any::<u32>()]),
    )
        .prop_map(|((begin, time, shot, dt), (speeds, angles, there, pilots), (track, winner, busy, said), (buttons, may, name, cheats, stay))| Podium { begin, time, shot, dt, speeds, angles, there, pilots, track, winner, busy, said, buttons, may, name, cheats, stay })
        .boxed()
}

fn put_podium(seed: u64, cursor: u32, c: &Podium, random: u32) -> State {
    let mut s = quiet(seed, cursor, |k| if k == 3 && c.busy[0] || k == 5 && c.busy[1] { 1.5 } else { -0.25 });
    put_pools(&mut s, seed, &[(TEST, 0, 0x40), (ELMO, 0x20, 0xC8)]);
    put_random(&mut s, random);
    s.randomise_memory(seed ^ 0x7150, SP_AT - 0x100, 0x100);
    s.randomise_memory(seed ^ 0x7151, FIGURES, 0xC8 * 3);
    s.randomise_memory(seed ^ 0x7152, MODELS, 0x80 * 16);
    s.randomise_memory(seed ^ 0x7153, MENU, 0x100);
    // The camera's matrices: numbers.
    for k in 0..0x60 {
        wf(&mut s, 0x8011_8D60 + 4 * k, (seed.rotate_left(k) as i16 / 32).into());
    }
    let floats = [(TIME, c.time), (0x8012_0BF8, c.dt)];
    for (a, x) in floats.into_iter().chain((0..3).flat_map(|k| [(SPEEDS + 4 * k, c.speeds[k as usize]), (ANGLES + 4 * k, c.angles[k as usize])])) {
        wf(&mut s, a, x);
    }
    wr(&mut s, BEGIN, u32::from(c.begin));
    wb(&mut s, SHOT, c.shot);
    for k in 0..3 {
        wb(&mut s, MENU + 0x72 + k, c.pilots[k as usize]);
        // The figure's node, no second one.
        let e = FIGURES + 0xC8 * k;
        wr(&mut s, e + 0x30, CELLS + 0x100 + 8 * k);
        wr(&mut s, CELLS + 0x100 + 8 * k, node(8 + k));
        wr(&mut s, CELLS + 0x104 + 8 * k, 0);
        for off in (0..0x30).step_by(4) {
            wf(&mut s, node(8 + k) + 0x1C + off, (seed.rotate_right(off) as i16 / 64).into());
        }
        wf(&mut s, e + 0x44, 5.0 * k as f32);
        wf(&mut s, e + 0x48, -3.0);
    }
    for k in 0..7 {
        wr(&mut s, SCENES + 4 * (0x4C + k), CELLS + 4 * k);
        wr(&mut s, CELLS + 4 * k, if c.there[k as usize] { node(k) } else { 0 });
    }
    wb(&mut s, MENU + 0x5E, c.track);
    wb(&mut s, MENU + 0xCC, c.winner);
    let flags = (seed >> 16) as u32 & !0x100_0000 | u32::from(c.said) << 24;
    let cheats = word(&s, 0x8009_B7D8) & !0x4000 | u32::from(c.cheats) << 14;
    for (a, v) in [(FLAG_WORDS, flags), (0x800A_4BA4, c.buttons), (0x8009_B7D0, c.may as u32), (0x8009_B7D8, cheats), (0x800A_5998, c.stay)] {
        wr(&mut s, a, v);
    }
    let name = word(&s, 0x800A_9698);
    wr(&mut s, 0x8011_3E60, if c.name { name ^ 0x55 } else { name ^ 0x100 << (8 * (seed % 3)) });
    s.ctx.gpr[A0] = sext(MENU);
    s
}

fn podium_check(s: &State, c: &Podium) -> Result<State, TestCaseError> {
    let after = run("func_80027150", misc::func_80027150, s)?;
    let float = |s: &State, a: u32| f32::from_bits(word(s, a));
    let row = |a: u32| [0, 4, 8].map(|k| float(&after, a + k));
    prop_assert_eq!(word(&after, BEGIN), 0);
    let (time, shot) = if c.begin { (37.0, 0) } else { (c.time, c.shot) };
    let next = shot < 6 && time < [36.0, 34.0, 27.0, 24.0, 18.0, 13.0][shot as usize];
    prop_assert_eq!(byte(&after, SHOT), shot.wrapping_add(u8::from(next)));
    if c.begin {
        prop_assert_eq!([row(AT), row(FROM)], [[0.0, 0.0, -100.0], [300.0, 0.0, -100.0]]);
        prop_assert_eq!([4, 8, 0].map(|k| word(&after, SAID_NEXT + k)), [5, 0, half(s, 0x800A_52DC + 2 * u32::from(c.winner)) as i32 as u32]);
    } else if next && shot > 0 {
        let from = [[-500.0, 250.0, 150.0], [-500.0, -200.0, 50.0], [800.0, -400.0, 0.0], [100.0, 300.0, -25.0], [-5000.0, -2000.0, 1000.0]][shot as usize - 1];
        prop_assert_eq!(row(FROM), from);
        if shot != 2 {
            let z = [25.0, 0.0, -25.0, -50.0, 25.0][shot as usize - 1];
            prop_assert_eq!(row(AT)[2], z);
        }
    }
    let left = if time >= 0.0 { time - c.dt } else { time };
    let over = time >= 0.0 && left <= 0.0;
    prop_assert_eq!(word(&after, 0x800A_4BDC), if over { u32::MAX } else { word(s, 0x800A_4BDC) });
    prop_assert_eq!(word(&after, 0x800A_2198), if over && c.stay == 0 { 12 } else { word(s, 0x800A_2198) });
    let ended = c.buttons & 3 != 0 && c.may > 0 && c.cheats && c.name;
    prop_assert_eq!(float(&after, TIME), if ended { 0.0 } else { left });
    // The three pilots, turned on.
    let random = randoms(s, 3);
    let scale = float(s, 0x800A_9DBC);
    for k in 0..3u32 {
        let i = k as usize;
        let (speed, angle) = if c.begin { (float(s, 0x800A_31E0 + 0x34 * u32::from(c.pilots[i]) + 0x20), random[i] * 360.0) } else { (c.speeds[i], c.angles[i]) };
        prop_assert_eq!(float(&after, SPEEDS + 4 * k), speed);
        let mut turned = angle + speed * c.dt * 0.5;
        if turned > 360.0 {
            turned -= 360.0;
        }
        prop_assert_eq!(float(&after, ANGLES + 4 * k), turned);
        let high = float(&after, FIGURES + 0xC8 * k + 0x4C);
        let want = -50.0 * k as f32 + 150.0 * turned.to_radians().sin() * scale;
        prop_assert!((high - want).abs() < 1.0e-2, "{} {}", high, want);
        prop_assert_eq!(float(&after, node(8 + k) + 0x1C + 0x2C), high);
    }
    for k in 0..7 {
        let n = node(k);
        if c.there[k as usize] {
            prop_assert_eq!(word(&after, n + 4), word(s, n + 4) & !3 | 3);
            // The first straight, the others turned by 75 degrees.
            let (size, turn) = if k == 0 { (float(s, 0x800A_9DB8), 0.0) } else { (scale, 75f32.to_radians()) };
            let [x, y] = [0x1C, 0x20].map(|off| float(&after, n + off));
            prop_assert!((x - size * turn.cos()).abs() < 1.0e-3 && (y.abs() - size * turn.sin()).abs() < 1.0e-3, "{} {} {}", k, x, y);
        } else {
            prop_assert_eq!(word(&after, n + 4), word(s, n + 4));
        }
    }
    // The announcer names the track; else, once that is over, the winner
    // speaks.
    let speaks = !c.begin && c.busy == [false; 2] && !c.said;
    let line = if c.begin && !c.busy[0] {
        handle(s, (3, 0), word(s, 0x800A_25E4 + 4 * u32::from(c.track)))
    } else if speaks {
        handle(s, (1, u32::from(c.winner)), 0xF)
    } else {
        u64::MAX
    };
    if !c.begin || line != u64::MAX {
        prop_assert_eq!(said(&after), if line == u64::MAX { vec![] } else { vec![line as i16] });
        let flags = word(s, FLAG_WORDS);
        prop_assert_eq!(word(&after, FLAG_WORDS), if c.begin { flags & !0x100_0000 } else if speaks { flags | 0x100_0000 } else { flags });
    }
    Ok(after)
}

fn byte(s: &State, a: u32) -> u8 {
    word(s, a & !3).to_be_bytes()[(a & 3) as usize]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1024))]

    #[test]
    fn func_80027150(seed: u64, cursor in heap(), c in podium(), random: u32) {
        let _rom = install_rom_doubles();
        let _count = hw::install_count(vec![seed as u32]);
        podium_check(&put_podium(seed, cursor, &c, random), &c)?;
    }
}

// ---- func_8007CD50: a trigger's event that takes an engine (its others are in depth5_80050F88.rs) ----

const TRIGGER: u32 = 0x8037_8000;
const DESCRIPTOR: u32 = 0x8037_8100;

proptest! {
    #![proptest_config(ProptestConfig::with_cases(384))]

    /// One or the other engine, by a random number.
    #[test]
    fn func_8007CD50(seed: u64, cursor in heap(), can in prop_oneof![6 => Just(0u32), 1 => Just(0x10u32), 1 => 1u32..64], noise: [u32; 2], pak: bool, pilot in 0u32..23, places in prop::array::uniform2(prop::array::uniform3(-900.0f32..900.0)), flash: bool, free: [bool; 4], random: u32) {
        let _rom = install_rom_doubles();
        let (mut s, flags) = put_lost(seed, cursor, can, noise, pak, pilot, places, flash, free, random);
        s.randomise_memory(seed ^ 0xCD50, SP_AT - 0x400, 0x400);
        s.randomise_memory(seed ^ 0xCD51, TRIGGER, 0x200);
        wr(&mut s, TRIGGER + 0x4C, DESCRIPTOR);
        let last = word(&s, DESCRIPTOR + 0x24) & 0xFFFF;
        wr(&mut s, DESCRIPTOR + 0x24, 104 << 16 | last);
        (s.ctx.gpr[A0], s.ctx.gpr[A1]) = (sext(TRIGGER), sext(POD));
        let after = run("func_8007CD50", misc::func_8007CD50, &s)?;
        let happens = (flags[0] & 0x20 != 0 || flags[1] & 0x400_0000 != 0) && flags[1] & 0x4000 == 0 && flags[0] & 0x7000 == 0;
        let engine = if randoms(&s, 1)[0] < 0.5 { 0x1_0000 } else { 0x8000 };
        prop_assert_eq!(word(&after, POD + 0x64), if happens { flags[1] | 0x4000 | engine } else { flags[1] });
        prop_assert_eq!([word(&after, TRIGGER + 0xC), word(&after, TRIGGER + 0x14)], [word(&s, TRIGGER + 0xC), 0]);
    }
}
