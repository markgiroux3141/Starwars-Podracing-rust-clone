//! The rumble packs, each frame of sound (func_8002E82C, func_800316A8). Recompiled C vs
//! Rust; the serial interface and the message queues are the doubles of `difftest::hw`
//! and `difftest::mq`, the packs' answers made up. A model of the motors' records beside.

// Tests are named after the functions (func_800316A8), capitals included.
#![allow(non_snake_case)]

use difftest::{compare, hw, mq, State};
use game::misc;
use game::recomp::{reg::*, RecompFn};
use proptest::prelude::*;

fn word(s: &State, a: u32) -> u32 {
    s.rdram.as_words()[((a - 0x8000_0000) / 4) as usize]
}

fn half(s: &State, a: u32) -> u16 {
    let w = word(s, a & !3);
    (if a & 2 == 0 { w >> 16 } else { w }) as u16
}

fn sext(v: u32) -> u64 {
    v as i32 as i64 as u64
}

fn wr(s: &mut State, a: u32, v: u32) {
    s.rdram.mem().write_u32(a, v);
}

fn wh(s: &mut State, a: u32, v: u16) {
    s.rdram.mem().write_u16(a, v);
}

const SP_AT: u32 = 0x803F_0000;
const TAIL: u32 = 0x800A_7BB0;
const QUEUE: u32 = 0x800D_9C28;
const HELD: u32 = 2000;
const ACCESS: u32 = 0x8014_C3B8;
const PACKS: u32 = 0x800D_7540;
const RECORDS: u32 = game::channels::CHANNELS;
const LOOK_FOR: u32 = 0x800D_B910;
const LOOKED: u32 = 0x800A_291C;
const STOPS: u32 = 0x800A_26F4;
const LAST: u32 = 0x800A_290C;

/// A pack: whether it was found, and its record's halfwords from `+4`, words `+0xC`, `+0x10`,
/// halfwords `+0x14`, `+0x16`.
#[derive(Clone, Debug)]
struct Pack {
    found: bool,
    pattern: u16,
    bit: u16,
    how: i16,
    runs: i16,
    on: [bool; 2],
    part: [i16; 2],
    look: bool,
}

fn pack() -> BoxedStrategy<Pack> {
    (
        (prop::bool::weighted(0.7), any::<u16>(), prop_oneof![4 => (0u32..16).prop_map(|k| 1 << k), 1 => any::<u16>()]),
        (prop_oneof![2 => Just(0i16), 2 => Just(1i16), 3 => Just(2i16), 1 => Just(3i16), 1 => any::<i16>()], prop_oneof![6 => -4i16..3, 1 => any::<i16>()], [prop::bool::weighted(0.8), prop::bool::weighted(0.85)]),
        (prop::array::uniform2(prop_oneof![4 => 0i16..1100, 1 => any::<i16>()]), prop::bool::weighted(0.1)),
    )
        .prop_map(|((found, pattern, bit), (how, runs, on), (part, look))| Pack { found, pattern, bit, how, runs, on, part, look })
        .boxed()
}

/// The answers: errors, or what a rumble pack says.
fn answers() -> BoxedStrategy<Vec<[u8; 64]>> {
    let one = (any::<[[u8; 32]; 2]>(), prop_oneof![1 => Just(None), 2 => prop::sample::select(vec![0u8, 0x80, 0xFE]).prop_map(Some)]).prop_map(|(b, block)| {
        let mut b: [u8; 64] = b.as_flattened().try_into().unwrap();
        if let Some(x) = block {
            for (ch, sum) in (0..4).map(|ch| (ch, crc(&[x; 32]))) {
                (b[ch + 1], b[ch + 2]) = (0, 0);
                b[ch + 6..ch + 0x26].fill(x);
                b[ch + 0x26] = sum;
            }
        }
        b
    });
    prop::collection::vec(one, 1..5).boxed()
}

/// The PIF's checksum of 32 bytes.
fn crc(bytes: &[u8]) -> u8 {
    let mut crc = 0u32;
    for &b in bytes.iter().chain(&[0]) {
        for bit in (0..8).rev() {
            crc = crc << 1 | u32::from(b >> bit & 1);
            if crc & 0x100 != 0 {
                crc ^= 0x185;
            }
        }
    }
    crc as u8
}

fn state(seed: u64, found: &[bool]) -> State {
    let mut s = State::new();
    s.randomise_registers(seed);
    s.ctx.gpr[SP] = sext(SP_AT);
    s.ctx.status_reg = 0x2000_FF01;
    for (k, (at, bytes)) in [(SP_AT - 0x300, 0x340), (0x8014_D720, 0x40), (0x8014_9DC0, 0x200), (PACKS, 0x1A0), (RECORDS, 0x80), (0x800A_2900, 0x20)].into_iter().enumerate() {
        s.randomise_memory(seed ^ 0x316A_8000 ^ k as u64, at, bytes);
    }
    wr(&mut s, TAIL, 0);
    for (q, buffer, of) in [(QUEUE, 0x8030_0000, HELD), (ACCESS, 0x8014_C3B0, 1)] {
        for (off, v) in [(0, TAIL), (4, TAIL), (8, of), (0xC, 0), (0x10, of), (0x14, buffer)] {
            wr(&mut s, q + off, v);
        }
    }
    wr(&mut s, 0x800A_7EC0, 1);
    for (k, &found) in (0..).zip(found) {
        for (off, v) in [(0, if found { 8 } else { 0 }), (4, QUEUE), (8, k)] {
            wr(&mut s, PACKS + 0x68 * k + off, v);
        }
    }
    s
}

fn run(name: &str, port: RecompFn, s: &State, answers: &[[u8; 64]]) -> Result<(State, usize), TestCaseError> {
    let _q = mq::install();
    let (_d, model) = hw::install_devices_answering(&[(hw::SI_STATUS, vec![0])], answers);
    let after = compare(name, port, s).map_err(|d| TestCaseError::fail(d.to_string()))?;
    let reads = model.borrow().writes.iter().filter(|w| w.0 == hw::SI_DRAM_ADDR + 4).count();
    Ok((after, reads))
}

/// What a frame does to a record: `+4`.. as [`Pack`] has them, and how often its motor is
/// switched.
fn driven(p: &Pack, stops: bool) -> (Pack, usize) {
    let mut p = p.clone();
    if !p.on[1] {
        return (p, 0);
    }
    if stops || !p.on[0] {
        p.how = 0;
        if p.runs == 0 {
            return (p, 0);
        }
        p.runs = if p.runs <= 0 { p.runs + 1 } else { -2 };
        return (p, 3);
    }
    let wanted = match p.how {
        0 => false,
        2 => {
            p.part[0] = p.part[0].wrapping_add(p.part[1]);
            let over = p.part[0] > 0x400;
            if over {
                p.part[0] -= 0x400;
            }
            over
        }
        _ => {
            let wanted = p.bit & p.pattern != 0;
            p.bit >>= 1;
            if p.bit == 0 {
                if p.how == 1 {
                    p.bit = 0x8000;
                } else {
                    p.how = 0;
                }
            }
            wanted
        }
    };
    if wanted {
        let switched = usize::from(p.runs <= 0);
        if p.runs <= 0 {
            p.runs = 1;
        }
        return (p, switched);
    }
    if p.runs > 0 {
        p.runs = -3;
    }
    if p.runs >= 0 {
        return (p, 0);
    }
    p.runs += 1;
    (p, 3)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2048))]

    #[test]
    fn func_8002E82C(seed: u64, k in prop_oneof![1 => Just(-1i32), 4 => 0i32..4], a in answers()) {
        let mut s = state(seed, &[false; 4]);
        s.ctx.gpr[A0] = sext(k as u32);
        let (after, reads) = run("func_8002E82C", misc::func_8002E82C, &s, &a)?;
        prop_assert!(reads > 0);
        for j in 0..4 {
            let (own, at) = (k == -1 || k == j, PACKS + 0x68 * j as u32);
            if own {
                prop_assert_eq!([word(&after, at + 4), word(&after, at + 8)], [QUEUE, j as u32]);
                prop_assert!([0, 8].contains(&word(&after, at)));
            } else {
                prop_assert!((0..0x68).step_by(4).all(|o| word(&after, at + o) == word(&s, at + o)));
            }
        }
    }

    /// At the start: every pack is looked for, those found are told and their motors
    /// switched off, three times.
    #[test]
    fn func_8002E770(seed: u64, a in answers(), has: [bool; 4]) {
        let s = state(seed, &has);
        let (after, reads) = run("func_8002E770", misc::func_8002E770, &s, &a)?;
        prop_assert!(reads >= 4);
        for k in 0..4u32 {
            let (record, pack) = (RECORDS + 0x1C * k, PACKS + 0x68 * k);
            let there = word(&after, record + 0x10);
            prop_assert_eq!(word(&after, record + 0x18), if there != 0 { pack } else { 0 });
            if !has[k as usize] {
                prop_assert_eq!(word(&after, pack), 8 * there);
            }
        }
    }

    /// The controllers that are there and answer; the first of them.
    #[test]
    fn func_8002E8E8(seed: u64, a in answers(), has: [bool; 4], there in prop_oneof![1 => Just(0u8), 6 => any::<u8>()], status in prop::array::uniform4(prop_oneof![2 => Just(0u8), 1 => Just(8u8), 1 => any::<u8>()])) {
        let mut s = state(seed, &has);
        s.rdram.mem().write_u8(0x800A_26D0, there);
        s.rdram.mem().write_u8(0x800A_26D4, 0x5A);
        for (k, &x) in (0..).zip(&status) {
            s.rdram.mem().write_u8(0x800D_74B3 + 4 * k, x);
        }
        let (after, _) = run("func_8002E8E8", misc::func_8002E8E8, &s, &a)?;
        let answers: Vec<bool> = (0..4).map(|k| there >> k & 1 != 0 && status[k] & 8 == 0).collect();
        prop_assert_eq!((0..4).map(|k| word(&after, 0x800D_7498 + 4 * k) == 1).collect::<Vec<_>>(), answers.clone());
        let first = answers.iter().position(|&x| x).map_or(u32::MAX, |k| k as u32);
        prop_assert_eq!(word(&after, 0x800D_7490), first);
        prop_assert_eq!(word(&after, 0x800A_26D4) >> 24, if first == u32::MAX { 0 } else { 0x5A });
    }

    #[test]
    fn func_800316A8(seed: u64, packs in prop::collection::vec(pack(), 4), stops in prop_oneof![3 => Just(0u32), 1 => Just(1u32), 1 => 2u32..4], looked: bool, a in answers()) {
        let found: Vec<bool> = packs.iter().map(|p| p.found).collect();
        let mut s = state(seed, &found);
        wr(&mut s, STOPS, stops);
        wr(&mut s, LOOKED, u32::from(looked));
        for (k, p) in (0u32..).zip(&packs) {
            let r = RECORDS + 0x1C * k;
            for (off, v) in [(4, p.pattern), (6, p.bit), (8, p.how as u16), (0xA, p.runs as u16), (0x14, p.part[0] as u16), (0x16, p.part[1] as u16)] {
                wh(&mut s, r + off, v);
            }
            for (off, v) in [(0xC, u32::from(p.on[0])), (0x10, u32::from(p.on[1])), (0x18, PACKS + 0x68 * k)] {
                wr(&mut s, r + off, v);
            }
            wr(&mut s, LOOK_FOR + 4 * k, u32::from(p.look));
        }
        let (after, reads) = run("func_800316A8", misc::func_800316A8, &s, &a)?;
        let mut switched = 0;
        for (k, p) in (0u32..).zip(&packs) {
            let r = RECORDS + 0x1C * k;
            let (want, times) = driven(p, stops == 1);
            switched += if p.found { times } else { 0 };
            let now = [4u32, 6, 8, 0xA, 0x14].map(|off| half(&after, r + off));
            prop_assert_eq!(now, [want.pattern, want.bit, want.how as u16, want.runs as u16, want.part[0] as u16]);
            prop_assert_eq!(word(&after, LAST + 4 * k), if times == 3 { u32::MAX } else { word(&s, LAST + 4 * k) });
            prop_assert_eq!(word(&after, LOOK_FOR + 4 * k), 0);
        }
        let any = packs.iter().any(|p| p.on[1]);
        prop_assert_eq!(word(&after, LOOKED), if any { u32::from(stops == 1) } else { u32::from(looked) });
        // (A look at a pack may find it, or lose it.)
        if packs.iter().all(|p| !p.look) && !(any && stops == 1 && !looked) {
            prop_assert_eq!(reads, switched);
        }
    }
}
