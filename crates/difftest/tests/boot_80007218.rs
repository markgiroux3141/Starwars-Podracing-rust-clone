//! The sound's start and what comes from the cartridge (game::misc, game::libultra):
//! transfers asked of the bus's thread (func_80087D70, func_8008C900) and waited for
//! (func_80006F60, func_80011B18), words read without one (func_8008A710, func_80011BDC),
//! libaudio's samples (func_80007594), the banks of sounds (func_80007B10) and the
//! sound's memory (func_80007218, func_80008610). Recompiled C vs Rust, and what they do
//! stated beside; the bus's thread is simulated (`mq::install_with_bus`) and gives baserom.z64's
//! bytes, read at test time.

// Tests are named after the functions (func_80007218), capitals included.
#![allow(non_snake_case)]

use difftest::rom::baserom;
use difftest::{compare, hw, mq, State};
use game::recomp::{reg::*, RecompFn};
use game::{libultra, misc};
use proptest::prelude::*;

fn run(name: &str, port: RecompFn, s: &State) -> Result<State, TestCaseError> {
    compare(name, port, s).map_err(|d| TestCaseError::fail(d.to_string()))
}

fn word(s: &State, a: u32) -> u32 {
    s.rdram.as_words()[((a - 0x8000_0000) / 4) as usize]
}

fn byte(s: &State, a: u32) -> u8 {
    (word(s, a & !3) >> (24 - 8 * (a & 3))) as u8
}

fn sext(v: u32) -> u64 {
    v as i32 as i64 as u64
}

fn wr(s: &mut State, a: u32, v: u32) {
    s.rdram.mem().write_u32(a, v);
}

const SP_AT: u32 = 0x803F_0000;
const TAIL: u32 = 0x800A_7BB0;
const BUS: u32 = 0x8030_0000;
const FROM_CARTRIDGE: u32 = 0x800D_9BF8;
const FROM_SOUND: u32 = 0x800B_0498;
const TO: u32 = 0x8032_0000;
/// The queue of who may use the bus.
const ACCESS: u32 = 0x8014_C4D8;

/// The data segment as the ROM has it.
fn load_data(s: &mut State) {
    let rom = baserom();
    let mut m = s.rdram.mem();
    for va in (0x8009_8000u32..0x800A_E8B0).step_by(4) {
        let o = (va - 0x8000_0400 + 0x1000) as usize;
        m.write_u32(va, u32::from_be_bytes(rom[o..o + 4].try_into().unwrap()));
    }
}

fn put_queue(s: &mut State, q: u32, of: u32, first: u32, messages: &[u32], buffer: u32) {
    for (off, v) in [(0, TAIL), (4, TAIL), (8, messages.len() as u32), (0xC, first), (0x10, of), (0x14, buffer)] {
        wr(s, q + off, v);
    }
    for (k, &x) in (0..).zip(messages) {
        wr(s, buffer + 4 * ((first + k) % of), x);
    }
}

/// The bus's thread there with `held` of its 8 messages, the two queues that hear of transfers empty.
fn state(seed: u64, there: bool) -> State {
    let mut s = State::new();
    s.randomise_registers(seed);
    s.ctx.gpr[SP] = sext(SP_AT);
    s.ctx.status_reg = 0x2000_FF01;
    load_data(&mut s);
    s.randomise_memory(seed ^ 0x7218, SP_AT - 0x400, 0x440);
    wr(&mut s, TAIL, 0);
    wr(&mut s, mq::BUS_THERE, u32::from(there));
    wr(&mut s, mq::BUS_QUEUE, BUS);
    put_queue(&mut s, BUS, 8, seed as u32 % 8, &[], BUS + 0x20);
    put_queue(&mut s, FROM_CARTRIDGE, 1, 0, &[], 0x800D_9BF0);
    put_queue(&mut s, FROM_SOUND, 0x40, seed as u32 % 64, &[], 0x800B_04B0);
    put_queue(&mut s, ACCESS, 1, 0, &[0], 0x8014_C4D0);
    wr(&mut s, 0x800A_7FB0, 1);
    s
}

fn args(s: &mut State, words: &[u32]) {
    for (r, &v) in (A0..).zip(words) {
        s.ctx.gpr[r] = sext(v);
    }
}

fn same(s: &State, at: u32, bytes: &[u8]) -> bool {
    (at..).zip(bytes).all(|(a, &b)| byte(s, a) == b)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    #[test]
    fn func_8008C900(seed: u64, there: bool) {
        let mut s = state(seed, there);
        wr(&mut s, mq::BUS_THERE, if there { seed as u32 | 1 } else { 0 });
        let after = run("func_8008C900", libultra::func_8008C900, &s)?;
        prop_assert_eq!(after.ctx.gpr[V0], if there { sext(BUS) } else { 0 });
    }

    /// The message filled in and on the queue, first or last.
    #[test]
    fn func_80087D70(seed: u64, there in prop::bool::weighted(0.8), urgent in prop_oneof![2 => Just(0u32), 2 => Just(1u32), 1 => any::<u32>()], way in prop_oneof![2 => Just(0u32), 1 => Just(1u32), 1 => any::<u32>()], words: [u32; 4], held in 0u32..=8) {
        let mut s = state(seed, there);
        let old: Vec<u32> = (0..held).map(|k| 0x100 + k).collect();
        put_queue(&mut s, BUS, 8, seed as u32 % 8, &old, BUS + 0x20);
        s.randomise_memory(seed ^ 1, BUS + 0x100, 0x20);
        args(&mut s, &[BUS + 0x100, urgent, way, words[0]]);
        for (k, &v) in (0..).zip(&words[1..]) {
            wr(&mut s, SP_AT + 0x10 + 4 * k, v);
        }
        let _q = mq::install();
        let after = run("func_80087D70", libultra::func_80087D70, &s)?;
        let now: Vec<u32> = (0..word(&after, BUS + 8)).map(|k| word(&after, BUS + 0x20 + 4 * ((word(&after, BUS + 0xC) + k) % 8))).collect();
        if !there {
            prop_assert_eq!((after.ctx.gpr[V0], now), (u64::MAX, old));
            return Ok(());
        }
        let message = |off: u32| word(&after, BUS + 0x100 + off);
        prop_assert_eq!(message(0) >> 8, (if way == 0 { 0xB } else { 0xC }) << 8 | urgent & 0xFF);
        prop_assert_eq!([4, 8, 0xC, 0x10, 0x14].map(message), [words[3], words[1], words[0], words[2], 0]);
        let mut want = old;
        if held < 8 {
            want.insert(if urgent == 1 { 0 } else { want.len() }, BUS + 0x100);
        }
        prop_assert_eq!((after.ctx.gpr[V0], now), (if held < 8 { 0 } else { u64::MAX }, want));
    }

    /// The word, and the bus free again. The bus may be busy at first.
    #[test]
    fn func_8008A710(seed: u64, base in prop_oneof![2 => Just(0u32), 1 => Just(0x1000_0000u32)], at in 0u32..0x40_0000, busy in prop::collection::vec(1u32..4, 0..3), x: u32, made: bool) {
        let mut s = state(seed, true);
        wr(&mut s, 0x8000_0308, base);
        wr(&mut s, 0x800A_7FB0, u32::from(made));
        args(&mut s, &[0x1000_0000 | 4 * at, TO]);
        let mut status: Vec<u32> = busy.iter().map(|b| seed as u32 & !3 | b).collect();
        status.push(seed as u32 & !3);
        let _q = mq::install();
        let (_d, model) = hw::install_devices(&[(hw::PI_STATUS, status), (0xB000_0000 | 4 * at, vec![x])]);
        let after = run("func_8008A710", libultra::func_8008A710, &s)?;
        prop_assert_eq!((after.ctx.gpr[V0], word(&after, TO), word(&after, ACCESS + 8)), (0, x, 1));
        prop_assert!(model.borrow().writes.is_empty());
        prop_assert_eq!(model.borrow().reads.len(), busy.len() + 2);
    }

    #[test]
    fn func_80006F60(seed: u64, from in 0u32..0x100_0000, to in 0u32..0x800, bytes in 0u32..0x400) {
        let mut s = state(seed, true);
        s.randomise_memory(seed ^ 2, TO, 0xC00);
        args(&mut s, &[from, TO + 2 * to, bytes]);
        let _q = mq::install_with_bus(baserom(), 0);
        let _d = hw::install_devices(&[]);
        let after = run("func_80006F60", misc::func_80006F60, &s)?;
        prop_assert!(same(&after, TO + 2 * to, &baserom()[from as usize..][..bytes as usize]));
        prop_assert_eq!([BUS, FROM_CARTRIDGE].map(|q| word(&after, q + 8)), [0, 0]);
    }

    /// (The sound is off: it is what is done while the bytes don't come. loop_800073A4's worlds have it.)
    #[test]
    fn func_80011B18(seed: u64, from in 0u32..0x100_0000, to in 0u32..0x800, bytes in 0u32..0x400, late in 0usize..4) {
        let mut s = state(seed, true);
        s.randomise_memory(seed ^ 2, TO, 0xC00);
        args(&mut s, &[from, TO + 2 * to, bytes]);
        put_frame_waits(&mut s, seed);
        wr(&mut s, 0x8009_A2B8, 0);
        let _q = mq::install_with_bus(baserom(), late);
        let _d = hw::install_devices(&[(hw::AI_STATUS, vec![0x8000_0000])]);
        let _c = hw::install_count(vec![seed as u32 >> 1]);
        let after = run("func_80011B18", misc::func_80011B18, &s)?;
        prop_assert!(same(&after, TO + 2 * to, &baserom()[from as usize..][..bytes as usize]));
        prop_assert_eq!([BUS, FROM_CARTRIDGE].map(|q| word(&after, q + 8)), [0, 0]);
        prop_assert_eq!(word(&after, 0x800A_68A0), 1);
    }

    /// Words, then bytes; nothing past the end is touched.
    #[test]
    fn func_80011BDC(seed: u64, from in 0u32..0x1000, bytes in prop_oneof![3 => 0u32..40, 1 => 380u32..840]) {
        let mut s = state(seed, true);
        s.randomise_memory(seed ^ 2, TO, 0x400);
        let from = 0x1000_0000 | 4 * from;
        args(&mut s, &[from, TO, bytes]);
        put_frame_waits(&mut s, seed);
        wr(&mut s, 0x8000_0308, 0x1000_0000);
        wr(&mut s, 0x8009_A2B8, 0);
        let mut rng = difftest::Rng::new(seed);
        let words: Vec<u32> = (0..bytes.div_ceil(4)).map(|_| rng.next_u32()).collect();
        let mut values = vec![(hw::PI_STATUS, vec![0]), (hw::AI_STATUS, vec![0x8000_0000])];
        values.extend((0..).zip(&words).map(|(k, &x)| (0xA000_0000 | from + 4 * k, vec![x])));
        let _q = mq::install();
        let _d = hw::install_devices(&values);
        let _c = hw::install_count(vec![seed as u32 >> 1]);
        let after = run("func_80011BDC", misc::func_80011BDC, &s)?;
        let there: Vec<u8> = words.iter().flat_map(|x| x.to_be_bytes()).take(bytes as usize).collect();
        prop_assert!(same(&after, TO, &there));
        prop_assert!((bytes..0x400).all(|k| byte(&after, TO + k) == byte(&s, TO + k)));
        prop_assert_eq!(word(&after, 0x800A_68A0), 1);
    }
}

/// No picture is waited for: the RDP's last is done. No frame of sound is due.
fn put_frame_waits(s: &mut State, seed: u64) {
    wr(s, 0x800A_68A0, seed as u32 >> 8 & 1);
    wr(s, 0x800A_2690, 0);
    s.rdram.mem().write_u64(0x800A_26A0, 0);
    s.rdram.mem().write_u64(0x800A_26B0, 0x7FFF_FFFF_FFFF);
    (wr(s, 0x800A_675C, 0), wr(s, 0x800A_6760, 0));
}

// ---- libaudio's samples ----

const PIECES: u32 = 0x800A_FAC8;
const USED: u32 = 0x800A_FAC0;
const FRAME: u32 = 0x800A_FE88;
const ASKED: u32 = 0x8009_A2C8;

/// Which pieces are in use, by their places, and the frame of each.
fn put_pieces(s: &mut State, starts: &[u32], frame: u32) {
    let piece = |k: u32| PIECES + 0x14 * k;
    let used = starts.len() as u32;
    for k in 0..48 {
        let next = if k + 1 == used || k == 47 { 0 } else { piece(k + 1) };
        let before = if k == 0 || k == used { 0 } else { piece(k - 1) };
        for (off, v) in [(0, next), (4, before), (8, starts.get(k as usize).copied().unwrap_or(7)), (0xC, frame.wrapping_sub(k % 3)), (0x10, 0x8022_0000 + 0x400 * k)] {
            wr(s, piece(k) + off, v);
        }
    }
    (wr(s, USED, if used == 0 { 0 } else { piece(0) }), wr(s, USED + 4, piece(used)));
    wr(s, FRAME, frame);
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2048))]

    #[test]
    fn func_80007594(seed: u64, gaps in prop::collection::vec(prop_oneof![1 => 0u32..0x200, 1 => 0x200u32..0x900], 0..12), near in prop::option::weighted(0.8, any::<prop::sample::Index>()), off in -0x20i32..0x440, bytes in 0u32..0x200, frame: u32, asked in 0u32..30) {
        let mut s = state(seed, true);
        let mut at = 0xB_8960u32;
        let starts: Vec<u32> = gaps.iter().map(|g| { at += 2 * g; at }).collect();
        put_pieces(&mut s, &starts, frame);
        wr(&mut s, ASKED, asked);
        let address = match near {
            Some(k) if !starts.is_empty() => starts[k.index(starts.len())].wrapping_add_signed(off),
            _ => 0xB_8960 + (seed as u32 >> 8) % 0x4000,
        };
        args(&mut s, &[address, bytes, seed as u32]);
        let _q = mq::install();
        let after = run("func_80007594", misc::func_80007594, &s)?;
        let list = |s: &State, from: u32| {
            let (mut at, mut all) = (word(s, from), vec![]);
            while at != 0 && all.len() < 60 {
                all.push((at - PIECES) / 0x14);
                at = word(s, at);
            }
            all
        };
        let field = |k: u32, off: u32| word(&after, PIECES + 0x14 * k + off);
        let (before, now) = (list(&s, USED), list(&after, USED));
        // The first that has them all, unless one that begins later comes first.
        let sorted = starts.iter().position(|&x| x > address).unwrap_or(starts.len());
        let found = starts[..sorted].iter().position(|&x| x + 0x400 >= address + bytes);
        prop_assert_eq!(word(&after, 0x8009_A2C8), asked + u32::from(found.is_none()));
        if let Some(k) = found {
            prop_assert_eq!(before, now);
            prop_assert_eq!(field(k as u32, 0xC), frame);
            prop_assert_eq!(after.ctx.gpr[V0] as u32, 0x22_0000 + 0x400 * k as u32 + address - starts[k]);
        } else {
            let new = starts.len() as u32;
            let mut want = before;
            want.insert(sorted, new);
            prop_assert_eq!(&want, &now);
            prop_assert_eq!([field(new, 8), field(new, 0xC)], [address & !1, frame]);
            prop_assert_eq!(after.ctx.gpr[V0] as u32, 0x22_0000 + 0x400 * new + (address & 1));
            prop_assert_eq!(word(&after, USED + 4), PIECES + 0x14 * (new + 1));
            let message = 0x800A_FE98 + 0x18 * asked;
            prop_assert_eq!([4, 8, 0xC, 0x10].map(|o| word(&after, message + o)), [FROM_SOUND, 0x8022_0000 + 0x400 * new, address & !1, 0x400]);
            prop_assert_eq!(word(&after, BUS + 8), 1);
        }
    }
}

// ---- the banks and the sound's memory ----

const HEAP: u32 = 0x800D_1D28;
const BANK: u32 = 0xA_F4B0;
const DRIVER: u32 = 0x8033_0000;

/// The channels nothing is asked for on, and nothing played.
fn quiet(s: &State) -> bool {
    (0..16).all(|k| [0, 4, 8, 0xC, 0x10, 0x14].map(|o| word(s, 0x800D_1F38 + 0x20 * k + o)) == [u32::MAX, u32::MAX, 0, u32::MAX, 0, 1.0f32.to_bits()] && word(s, 0x800D_1F54 + 0x20 * k) >> 16 == 0x40)
}

/// The bank there with its addresses made real.
fn bank_there(s: &State) -> Result<(), TestCaseError> {
    let at = word(s, 0x800A_FA58);
    let first = u32::from_be_bytes(baserom()[BANK as usize + 4..][..4].try_into().unwrap());
    prop_assert_eq!([word(s, 0x800A_FA54), word(s, at + 4)], [at + first; 2]);
    prop_assert_eq!(word(s, at) >> 16, 0x4231);
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    #[test]
    fn func_80007B10(seed: u64, used in 0u32..0x100, mask in 0u32..64) {
        let mut s = state(seed, true);
        s.randomise_memory(seed ^ 3, 0x800D_1F00, 0x300);
        for (off, v) in [(0, 0x8020_0000), (4, 0x8020_0000 + 0x10 * used), (8, 0x2_1728), (0xC, used)] {
            wr(&mut s, HEAP + off, v);
        }
        s.randomise_memory(seed ^ 4, DRIVER, 0x60);
        wr(&mut s, 0x800A_6990, DRIVER);
        let _q = mq::install_with_bus(baserom(), 0);
        let _d = hw::install_devices(&[]);
        let (_i, _) = hw::install_int_mask(mask);
        let after = run("func_80007B10", misc::func_80007B10, &s)?;
        prop_assert!(quiet(&after));
        bank_there(&after)?;
    }

    /// From nothing, libaudio already set up or not.
    #[test]
    fn func_80007218(seed: u64, before: bool, outer: bool, mask in 0u32..64) {
        let mut s = state(seed, true);
        s.randomise_memory(seed ^ 3, 0x800A_FA40, 0x2_2800);
        s.randomise_memory(seed ^ 4, DRIVER, 0x60);
        wr(&mut s, 0x800A_6990, if before { DRIVER } else { 0 });
        wr(&mut s, 0x800A_7B48, 48_681_812);
        let _q = mq::install_with_bus(baserom(), 0);
        let (_d, model) = hw::install_devices(&[]);
        let (_i, _) = hw::install_int_mask(mask);
        let (name, port): (_, RecompFn) = if outer { ("func_80008610", misc::func_80008610) } else { ("func_80007218", misc::func_80007218) };
        let after = run(name, port, &s)?;
        prop_assert!(quiet(&after));
        bank_there(&after)?;
        prop_assert_eq!(word(&after, 0x8009_A2B8), 1);
        prop_assert_eq!(model.borrow().writes.len(), 3);
        // The pieces in one list, each with its place.
        let (mut at, mut places) = (word(&after, USED + 4), vec![]);
        while at != 0 {
            places.push(word(&after, at + 0x10));
            at = word(&after, at);
        }
        prop_assert_eq!((places.len(), word(&after, USED)), (48, 0));
        prop_assert!(places.windows(2).all(|x| x[1] == x[0] + 0x400) && places[0] >= 0x800B_05B8);
    }
}
