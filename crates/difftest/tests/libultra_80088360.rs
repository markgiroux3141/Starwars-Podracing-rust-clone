//! libultra over the devices' registers (game::libultra): the physical address
//! (func_80088360), the RSP's tasks (func_8008ADB0..func_8008B190), whose turn it is
//! with the serial interface (func_800905A0..func_80090634) and the controllers'
//! buttons (func_80089BB0, func_80089C34). Recompiled C vs Rust; the registers and the
//! message queues are the doubles of `difftest::hw` and `difftest::mq` in both, and
//! what was written to the registers is checked against the statement.

// Tests are named after the functions (func_8008AFBC), capitals included.
#![allow(non_snake_case)]

use difftest::{compare, hw, mq, State};
use game::libultra;
use game::recomp::{reg::*, RecompFn};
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

fn wb(s: &mut State, a: u32, v: u8) {
    s.rdram.mem().write_u8(a, v);
}

const SP_AT: u32 = 0x803F_0000;
const TAIL: u32 = 0x800A_7BB0;
const QUEUE: u32 = 0x8030_0000;
const ACCESS: u32 = 0x8014_C3B8;
const MADE: u32 = 0x800A_7EC0;

fn state(seed: u64) -> State {
    let mut s = State::new();
    s.randomise_registers(seed);
    s.randomise_memory(seed ^ 0x8360, SP_AT - 0x100, 0x140);
    s.ctx.gpr[SP] = sext(SP_AT);
    s.ctx.status_reg = 0x2000_FF01;
    wr(&mut s, TAIL, 0);
    s
}

/// A queue for `of` messages at `q`, `held` in it.
fn put_queue(s: &mut State, q: u32, of: u32, held: u32) {
    for (off, v) in [(0, TAIL), (4, TAIL), (8, held), (0xC, 0), (0x10, of), (0x14, q + 0x20)] {
        wr(s, q + off, v);
    }
}

/// The serial interface's queue: not made yet, or its one message there.
fn put_access(s: &mut State, made: bool) {
    wr(s, MADE, u32::from(made));
    if made {
        put_queue(s, ACCESS, 1, 1);
        wr(s, ACCESS + 0x14, 0x8014_C3B0);
    }
}

fn address() -> BoxedStrategy<u32> {
    prop_oneof![3 => 0x8000_0000u32..0x8080_0000, 1 => 0x8000_0000u32..0xC000_0000, 1 => prop::sample::select(vec![0x8000_0000, 0x9FFF_FFFF, 0xA000_0000, 0xBFFF_FFFF])].boxed()
}

/// The words the RSP's status gives, one after the other: in the end one that is halted
/// and not busy.
fn statuses() -> BoxedStrategy<Vec<u32>> {
    let any_of = prop_oneof![1 => any::<u32>(), 2 => 0u32..0x20, 1 => Just(1u32)];
    (prop::collection::vec(any_of, 0..5), any::<u32>()).prop_map(|(mut v, x)| {
        v.push(x & !0x1C | 1);
        v
    }).boxed()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2048))]

    #[test]
    fn func_80088360(seed: u64, a in address()) {
        let mut s = state(seed);
        s.ctx.gpr[A0] = sext(a);
        let after = run("func_80088360", libultra::func_80088360, &s)?;
        prop_assert_eq!(after.ctx.gpr[V0], u64::from(a & 0x1FFF_FFFF));
    }

    #[test]
    fn func_8008ADB0(seed: u64, status in prop_oneof![any::<u32>(), (0u32..4).prop_map(|k| k << 7)], flags: u32) {
        const TASK: u32 = 0x8030_0100;
        let (_d, _) = hw::install_devices(&[(hw::SP_STATUS, vec![status])]);
        let mut s = state(seed);
        wr(&mut s, TASK + 4, flags);
        s.ctx.gpr[A0] = sext(TASK);
        let after = run("func_8008ADB0", libultra::func_8008ADB0, &s)?;
        let gave_way = status >> 8 & 1;
        prop_assert_eq!(after.ctx.gpr[V0], u64::from(gave_way));
        prop_assert_eq!(word(&after, TASK + 4), if status & 0x80 != 0 { (flags | gave_way) & !2 } else { flags });
    }

    #[test]
    fn func_8008AEA0(seed: u64, words in prop::collection::vec(prop_oneof![1 => Just(0u32), 3 => address()], 16)) {
        const TASK: u32 = 0x8030_0100;
        let (_d, _) = hw::install_devices(&[]);
        let mut s = state(seed);
        for (k, &w) in (0..).zip(&words) {
            wr(&mut s, TASK + 4 * k, w);
        }
        s.ctx.gpr[A0] = sext(TASK);
        let after = run("func_8008AEA0", libultra::func_8008AEA0, &s)?;
        prop_assert_eq!(after.ctx.gpr[V0], sext(0x8014_9D80));
        for (k, &w) in (0u32..).zip(&words) {
            let physical = matches!(4 * k, 0x10 | 0x18 | 0x20 | 0x28 | 0x2C | 0x30 | 0x38);
            prop_assert_eq!(word(&after, 0x8014_9D80 + 4 * k), if physical { w & 0x1FFF_FFFF } else { w });
        }
    }

    /// (A task that gave way with bit 2 set reads past the cache, where there is no
    /// RDRAM here.)
    #[test]
    fn func_8008AFBC(seed: u64, words in prop::collection::vec(prop_oneof![1 => Just(0u32), 3 => address()], 16), flags: u32, status in statuses()) {
        const TASK: u32 = 0x8030_0100;
        let flags = if flags & 5 == 5 { flags & !4 } else { flags };
        let (_d, model) = hw::install_devices(&[(hw::SP_STATUS, status)]);
        let mut s = state(seed);
        for (k, &w) in (0..).zip(&words) {
            wr(&mut s, TASK + 4 * k, w);
        }
        let boot = words[2].max(0x8000_0000);
        wr(&mut s, TASK + 8, boot);
        wr(&mut s, TASK + 4, flags);
        s.ctx.gpr[A0] = sext(TASK);
        let after = run("func_8008AFBC", libultra::func_8008AFBC, &s)?;
        let sp = hw::SP_MEM_ADDR;
        prop_assert_eq!(&model.borrow().writes, &vec![
            (hw::SP_STATUS, 0x2B00),
            (hw::SP_PC, 0x0400_1000),
            (sp, 0x0400_0FC0), (sp + 4, 0x0014_9D80), (sp + 8, 0x3F),
            (sp, 0x0400_1000), (sp + 4, boot & 0x1FFF_FFFF), (sp + 8, words[3].wrapping_sub(1)),
        ]);
        prop_assert_eq!(word(&after, TASK + 4), flags & !1);
        let copy = |off: u32| word(&after, 0x8014_9D80 + off);
        if flags & 1 != 0 {
            prop_assert_eq!([copy(0x18), copy(0x1C)], [words[14] & 0x1FFF_FFFF, words[15]]);
        } else {
            prop_assert_eq!([copy(0x18), copy(0x1C)], [words[6] & 0x1FFF_FFFF, words[7]]);
        }
    }

    #[test]
    fn func_8008B14C(seed: u64, status in statuses()) {
        let (_d, model) = hw::install_devices(&[(hw::SP_STATUS, status.clone())]);
        run("func_8008B14C", libultra::func_8008B14C, &state(seed))?;
        prop_assert_eq!(&model.borrow().writes, &vec![(hw::SP_STATUS, 0x125)]);
        prop_assert_eq!(model.borrow().reads.len(), 1 + status.iter().position(|s| s & 0x1C == 0).unwrap());
    }

    #[test]
    fn func_8008B190(seed: u64) {
        let (_d, model) = hw::install_devices(&[]);
        run("func_8008B190", libultra::func_8008B190, &state(seed))?;
        prop_assert_eq!(&model.borrow().writes, &vec![(hw::SP_STATUS, 0x400)]);
    }

    #[test]
    fn func_800905A0(seed: u64) {
        let _d = mq::install();
        let after = run("func_800905A0", libultra::func_800905A0, &state(seed))?;
        prop_assert_eq!(word(&after, MADE), 1);
        prop_assert_eq!([word(&after, ACCESS + 8), word(&after, ACCESS + 0x10), word(&after, ACCESS + 0x14)], [1, 1, 0x8014_C3B0]);
    }

    #[test]
    fn func_800905F0(seed: u64, made: bool) {
        let _d = mq::install();
        let mut s = state(seed);
        put_access(&mut s, made);
        let after = run("func_800905F0", libultra::func_800905F0, &s)?;
        prop_assert_eq!([word(&after, MADE), word(&after, ACCESS + 8)], [1, 0]);
    }

    #[test]
    fn func_80090634(seed: u64, there: bool) {
        let _d = mq::install();
        let mut s = state(seed);
        put_access(&mut s, true);
        wr(&mut s, ACCESS + 8, u32::from(there));
        let after = run("func_80090634", libultra::func_80090634, &s)?;
        prop_assert_eq!(word(&after, ACCESS + 8), 1);
    }

    #[test]
    fn func_80089BB0(seed: u64, last in prop_oneof![1 => Just(1u8), 1 => any::<u8>()], many in 0u8..8, busy in prop::collection::vec(prop_oneof![3 => any::<u32>().prop_map(|x| x & !3), 1 => 0u32..4], 1..3),
                     answers in prop::collection::vec(prop::array::uniform32(any::<[u8; 2]>()), 1..3), made: bool) {
        let answers: Vec<[u8; 64]> = answers.iter().map(|a| a.as_flattened().try_into().unwrap()).collect();
        let _q = mq::install();
        let (_d, model) = hw::install_devices_answering(&[(hw::SI_STATUS, busy.clone())], &answers);
        let mut s = state(seed);
        put_access(&mut s, made);
        put_queue(&mut s, QUEUE, 8, 2);
        wb(&mut s, 0x8014_9CB0, last);
        wb(&mut s, 0x8014_9CB1, many);
        s.ctx.gpr[A0] = sext(QUEUE);
        let after = run("func_80089BB0", libultra::func_80089BB0, &s)?;
        let sends = last != 1;
        let mut free = (0..).map(|k: usize| busy[k % busy.len()] & 3 == 0);
        let (ram, si) = (0x0014_9C70, hw::SI_DRAM_ADDR);
        let mut want = vec![];
        if sends && free.next().unwrap() {
            want.extend([(si, ram), (si + 0x10, 0x1FC0_07C0)]);
        }
        let read = free.next().unwrap();
        if read {
            want.extend([(si, ram), (si + 4, 0x1FC0_07C0)]);
        }
        prop_assert_eq!(&model.borrow().writes, &want);
        prop_assert_eq!(after.ctx.gpr[V0], if read { 0 } else { u64::MAX });
        prop_assert_eq!([word(&after, QUEUE + 8), word(&after, ACCESS + 8)], [2 - u32::from(sends), 1]);
        // (The answer has the bytes of the last command and how many controllers next to it.)
        prop_assert_eq!(byte(&after, 0x8014_9CB0), 1);
        if read {
            prop_assert!((0..64).all(|k| byte(&after, 0x8014_9C70 + k) == answers[0][k as usize]));
        }
    }

    #[test]
    fn func_80089C34(seed: u64, many in prop_oneof![4 => 0u8..5, 1 => any::<u8>()], errors in prop::array::uniform4(prop_oneof![2 => Just(0u8), 1 => any::<u8>()]), odd in 0u32..4) {
        const PADS: u32 = 0x8030_0200;
        let mut s = state(seed);
        s.randomise_memory(seed ^ 0x9C34, 0x8014_9C70, 0x40);
        s.randomise_memory(seed ^ 0x9C35, PADS, 0x800);
        for (k, e) in (0..).zip(errors) {
            wb(&mut s, 0x8014_9C72 + 8 * k, e);
        }
        wb(&mut s, 0x8014_9CB1, many);
        // (The buttons are a halfword: an even address.)
        let pads = PADS + 2 * odd;
        s.ctx.gpr[A0] = sext(pads);
        let after = run("func_80089C34", libultra::func_80089C34, &s)?;
        for k in 0..u32::from(many) {
            let from = |i: u32| byte(&s, 0x8014_9C70 + 8 * k + i);
            let to: Vec<u8> = (0..6).map(|i| byte(&after, pads + 6 * k + i)).collect();
            let old: Vec<u8> = (0..6).map(|i| byte(&s, pads + 6 * k + i)).collect();
            let error = from(2) >> 4 & 0xC;
            let want = if error == 0 { [from(4), from(5), from(6), from(7), 0, old[5]] } else { [old[0], old[1], old[2], old[3], error, old[5]] };
            prop_assert_eq!(to, want);
        }
    }
}
