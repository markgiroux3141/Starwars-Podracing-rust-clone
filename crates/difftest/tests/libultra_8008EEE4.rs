//! Libaudio's echoes and envelopes and libultra's numbers in letters (game::libultra): a
//! volume's rate (func_8008EEE4), an echo made, set and kept (func_8008D870, func_80096158,
//! func_80095C20, func_80095DA8), a player of sounds made (func_80089144), `printf`'s
//! numbers (func_80096BF0, func_80096E90), the time and the cartridge bus (func_80090660,
//! func_800937D0). Recompiled C vs Rust, and what they do stated beside; the tables are
//! baserom.z64's (read at test time).

// Tests are named after the functions (func_8008EEE4), capitals included.
#![allow(non_snake_case)]

use difftest::rom::baserom;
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

fn half(s: &State, a: u32) -> u16 {
    let w = word(s, a & !3);
    (if a & 2 == 0 { w >> 16 } else { w }) as u16
}

fn byte(s: &State, a: u32) -> u8 {
    (word(s, a & !3) >> (24 - 8 * (a & 3))) as u8
}

fn float(s: &State, a: u32) -> f32 {
    f32::from_bits(word(s, a))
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

fn wf(s: &mut State, a: u32, v: f32) {
    wr(s, a, v.to_bits());
}

const SP_AT: u32 = 0x803F_0000;
/// Where the records under test are, and two more places.
const HERE: u32 = 0x8030_0000;
const THERE: u32 = 0x8030_1000;
const YONDER: u32 = 0x8030_2000;
const HEAP: u32 = 0x8030_1020;
const TABLE: u32 = 0x8030_1100;
const ROOM: u32 = 0x8031_0000;
const ACCESS: u32 = 0x8014_C4D8;

fn state(seed: u64) -> State {
    let mut s = State::new();
    s.randomise_registers(seed);
    s.randomise_memory(seed ^ 0xC598, SP_AT - 0x100, 0x140);
    s.ctx.gpr[SP] = sext(SP_AT);
    s.ctx.status_reg = 0x2000_FF01;
    s
}

/// The data segment as the ROM has it.
fn load_data(s: &mut State) {
    let rom = baserom();
    let mut m = s.rdram.mem();
    for va in (0x8009_8000u32..0x800A_E8B0).step_by(4) {
        let o = (va - 0x8000_0400 + 0x1000) as usize;
        m.write_u32(va, u32::from_be_bytes(rom[o..o + 4].try_into().unwrap()));
    }
}

fn args(s: &mut State, words: &[u32]) {
    for (r, &v) in (A0..).zip(words) {
        s.ctx.gpr[r] = sext(v);
    }
}

fn near(a: f64, b: f64, by: f64) -> bool {
    (a - b).abs() <= by * b.abs().max(1.0e-9)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2048))]

    #[test]
    fn func_8008EEE4(seed: u64, count in prop_oneof![1 => Just(0u32), 6 => 1u32..200, 1 => 1u32..0x10_0000], to in prop_oneof![5 => 1.0f64..32767.0, 1 => 1.0f64..3.0, 1 => -5.0f64..1.0, 1 => Just(1.0f64)], from in prop_oneof![5 => 1.0f64..32767.0, 1 => 0.001f64..1.0, 1 => -5.0f64..0.0, 1 => Just(0.0f64)], same: bool) {
        let mut s = state(seed);
        load_data(&mut s);
        let from = if same && seed & 7 == 0 { to } else { from };
        let ratio = to.max(1.0) / if from <= 0.0 { 1.0 } else { from };
        // (More than a halfword otherwise.)
        prop_assume!(count == 0 || ratio.powf(8.0 / f64::from(count)) < 30_000.0);
        s.ctx.fpr[14].set_d(to);
        s.ctx.fpr[16].set_d(from);
        args(&mut s, &[count]);
        s.ctx.gpr[S1] = sext(HERE + 2);
        let after = run("func_8008EEE4", libultra::func_8008EEE4, &s)?;
        let (whole, part) = (after.ctx.gpr[V0] as i64, half(&after, HERE + 2));
        if count == 0 {
            prop_assert_eq!((whole, part), if from <= to { (0x7FFF, 0xFFFF) } else { (0, 0) });
        } else {
            let want = ratio.powf(8.0 / f64::from(count));
            let rate = whole as f64 + f64::from(part) / 65536.0;
            prop_assert!((rate - want).abs() <= want * 0.7 / f64::from(count) + 1.0 / 16384.0, "{} {}", rate, want);
        }
    }

    #[test]
    fn func_80096158(seed: u64, line in 0u32..4, what in 0u32..8, low in prop::bool::weighted(0.1), x in prop_oneof![2 => 0u32..0x2000, 1 => any::<u32>()], filter in prop::bool::weighted(0.8), rate in prop::sample::select(vec![22050u32, 32000, 44100]), [from, to] in [0u32..0x2000, 0u32..0x2000]) {
        const LINES: u32 = HERE + 0x100;
        let mut s = state(seed);
        load_data(&mut s);
        s.randomise_memory(seed ^ 0x6158, HERE, 0x40);
        s.randomise_memory(seed ^ 0x6159, LINES, 0xA0);
        s.randomise_memory(seed ^ 0x615A, YONDER, 0x40);
        let at = LINES + 0x28 * line;
        for (a, v) in [(HERE + 0x20, LINES), (at, from), (at + 4, to), (at + 0x20, if filter { YONDER } else { 0 }), (THERE, x), (0x800A_6990, THERE + 0x100), (THERE + 0x144, rate)] {
            wr(&mut s, a, v);
        }
        // (Its two lowest are the first line's 6 and 7: a number less than 2.)
        let number = if low && line == 0 && what >= 6 { what - 6 } else { 2 + 8 * line + what };
        args(&mut s, &[HERE, number, THERE]);
        let after = run("func_80096158", libultra::func_80096158, &s)?;
        prop_assert_eq!(after.ctx.gpr[V0], 0);
        let now = |off: u32| word(&after, at + off);
        match what {
            0 | 1 => prop_assert_eq!(now(4 * what), x & !7),
            2..=4 => prop_assert_eq!(half(&after, at + [0xA, 8, 0xC][what as usize - 2]), x as u16),
            5 => prop_assert!(near(f64::from(float(&after, at + 0x10)), f64::from(x as i32) / 500.0 / f64::from(rate), 1.0e-5)),
            6 => {
                let by = f64::from_bits(u64::from(word(&s, 0x800A_E160)) << 32 | u64::from(word(&s, 0x800A_E164)));
                prop_assert!(near(f64::from(float(&after, at + 0x1C)), f64::from(x as i32) / by * f64::from(to.wrapping_sub(from)), 1.0e-5));
            }
            _ => {
                let was = word(&s, YONDER);
                prop_assert_eq!(half(&after, YONDER), if filter { x as u16 } else { (was >> 16) as u16 });
                prop_assert_eq!(word(&after, YONDER + 0x2C), if filter { 1 } else { word(&s, YONDER + 0x2C) });
            }
        }
        // Nothing else of the line.
        let own: &[u32] = match what { 0 => &[0], 1 => &[4], 2 | 3 => &[8], 4 => &[0xC], 5 => &[0x10], 6 => &[0x1C], _ => &[] };
        for off in (0..0x28).step_by(4).filter(|off| !own.contains(off)) {
            prop_assert_eq!(now(off), word(&s, at + off));
        }
    }

    /// To the ring and from it, over its end or not.
    #[test]
    fn func_80095C20(seed: u64, long in 0x10u32..0x800, from in 0u32..0x800, before: bool, buffer: u32, count in 0u32..0x400, loads: bool) {
        let mut s = state(seed);
        let (ring, end) = (YONDER, YONDER + 2 * long);
        let at = ring + 2 * (from % long);
        let count = count.min(long);
        wr(&mut s, HERE + 0x14, ring);
        wr(&mut s, HERE + 0x1C, long);
        wr(&mut s, SP_AT + 0x10, THERE);
        args(&mut s, &[HERE, if before { at - 2 * long } else { at }, buffer, count]);
        let (name, port): (_, RecompFn) = if loads { ("func_80095DA8", libultra::func_80095DA8) } else { ("func_80095C20", libultra::func_80095C20) };
        let after = run(name, port, &s)?;
        let physical = |a: u32| a & 0x1FFF_FFFF;
        let part = |buffer: u32, bytes: u32, at: u32| {
            if loads {
                [0x0800_0000 | buffer & 0xFFFF, bytes & 0xFFFF, 0x0400_0000, physical(at)]
            } else {
                [0x0800_0000, buffer << 16 | bytes & 0xFFFF, 0x0600_0000, physical(at)]
            }
        };
        let over = at + 2 * count > end;
        let mut want = vec![];
        if over {
            let first = end - at;
            want.extend(part(buffer, first, at));
            want.extend(part(buffer.wrapping_add(first), 2 * count - first, ring));
        } else {
            want.extend(part(buffer, 2 * count, at));
        }
        if over || loads {
            want.extend([0x0800_0000, 2 * count & 0xFFFF]);
        }
        prop_assert_eq!(after.ctx.gpr[V0], sext(THERE + 4 * want.len() as u32));
        prop_assert_eq!((0..want.len() as u32).map(|k| word(&after, THERE + 4 * k)).collect::<Vec<_>>(), want);
    }

    /// A whole number in letters.
    #[test]
    fn func_80096BF0(seed: u64, v in prop_oneof![1 => Just(0i64), 2 => -2000i64..2000, 2 => (any::<i64>(), 0u32..64).prop_map(|(v, by)| v >> by)], kind in prop_oneof![5 => prop::sample::select(b"diouxX".to_vec()), 1 => any::<u8>()], precision in prop_oneof![1 => Just(0i32), 2 => 0i32..30, 2 => Just(-1i32)], [width, before] in [0i32..40, 0i32..3], zeros in 0i32..4, flags in prop_oneof![2 => Just(0x10u32), 1 => Just(0u32), 1 => 0u32..0x40], more: u32) {
        let mut s = state(seed);
        load_data(&mut s);
        s.randomise_memory(seed ^ 0x6BF0, HERE, 0x40);
        s.randomise_memory(seed ^ 0x6BF1, THERE, 0x40);
        for (off, x) in [(0, (v >> 32) as u32), (4, v as u32), (8, THERE), (0xC, before as u32), (0x10, zeros as u32), (0x24, precision as u32), (0x28, width as u32), (0x30, flags)] {
            wr(&mut s, HERE + off, x);
        }
        args(&mut s, &[HERE, more << 8 | u32::from(kind)]);
        let after = run("func_80096BF0", libultra::func_80096BF0, &s)?;
        let mut want = match kind {
            b'd' | b'i' => v.unsigned_abs().to_string(),
            b'o' => format!("{v:o}"),
            b'x' => format!("{v:x}"),
            b'X' => format!("{v:X}"),
            _ => (v as u64).to_string(),
        };
        if v == 0 && precision == 0 {
            want.clear();
        }
        let many = want.len() as i32;
        prop_assert_eq!(word(&after, HERE + 0x14) as i32, many);
        prop_assert_eq!((0..many as u32).map(|k| byte(&after, THERE + k) as char).collect::<String>(), want);
        prop_assert_eq!([word(&after, HERE), word(&after, HERE + 4)], [0, 0]);
        let fill = if many < precision {
            precision - many
        } else if precision < 0 && flags & 0x14 == 0x10 {
            zeros.max(width - before - many)
        } else {
            zeros
        };
        prop_assert_eq!(word(&after, HERE + 0x10) as i32, fill);
    }

    /// A number with a point in letters: its digits and the power of ten of the first.
    #[test]
    fn func_80096E90(seed: u64, digits in prop::collection::vec(b'0'..=b'9', 0..18), power in prop_oneof![4 => -8i32..20, 1 => -320i32..320, 1 => -2000i32..2000], kind in prop::sample::select(b"feEgG".to_vec()), precision in prop_oneof![4 => 0i32..20, 1 => Just(0i32), 1 => Just(6i32)], [width, before] in [0i32..60, 0i32..3], flags in prop_oneof![2 => Just(0x10u32), 1 => Just(0u32), 2 => 0u32..0x40], more: u16) {
        let power = if kind == b'f' { power.clamp(-320, 320) } else { power };
        let mut s = state(seed);
        load_data(&mut s);
        s.randomise_memory(seed ^ 0x6E90, THERE, 0x400);
        for (k, &d) in (0..).zip(&digits) {
            wb(&mut s, YONDER + k, d);
        }
        for (off, x) in [(8, THERE), (0xC, before as u32), (0x10, 0x55), (0x14, 0), (0x18, 0), (0x1C, 0), (0x20, 0), (0x24, precision as u32), (0x28, width as u32), (0x30, flags)] {
            wr(&mut s, HERE + off, x);
        }
        let high = u32::from(more) << 16;
        for (r, v) in [(S0, HERE), (S4, high | u32::from(kind)), (S1, YONDER), (S3, high | digits.len() as u32), (S2, high | power as u32 & 0xFFFF)] {
            s.ctx.gpr[r] = sext(v);
        }
        let after = run("func_80096E90", libultra::func_80096E90, &s)?;
        // As C's `printf`, the digits cut, not rounded.
        let digits = if digits.is_empty() { b"0".to_vec() } else { digits };
        let digit = |k: i32| if k < 0 { '0' } else { digits.get(k as usize).map_or('0', |&d| d as char) };
        let (short, marked) = (kind == b'g' || kind == b'G', flags & 8 != 0);
        let many = digits.len() as i32;
        let plain = kind == b'f' || short && power >= -4 && power < precision;
        let mut want = String::new();
        if plain {
            let after_point = if short { ((if marked { precision } else { precision.min(many) }) - power - 1).max(0) } else { precision };
            want.extend((0..=power.max(0)).map(|k| if power < 0 { '0' } else { digit(k) }));
            if after_point > 0 || marked {
                want.push('.');
            }
            want.extend((1..=after_point).map(|k| digit(power + k)));
        } else {
            let after_point = if short { (precision.min(many) - 1).max(0) } else { precision };
            want.push(digit(0));
            if after_point > 0 || marked {
                want.push('.');
            }
            want.extend((1..=after_point).map(digit));
            want.push(if kind == b'e' || kind == b'g' { 'e' } else { 'E' });
            want += &format!("{}{:02}", if power < 0 { '-' } else { '+' }, power.abs());
        }
        let [n0, z0, n1, z1, n2, z2] = [0xC, 0x10, 0x14, 0x18, 0x1C, 0x20].map(|off| word(&after, HERE + off) as i32);
        let letters = |from: i32, many: i32| (from..from + many).map(|k| byte(&after, THERE + k as u32) as char).collect::<String>();
        let said = letters(0, n1) + &"0".repeat(z1 as usize) + &letters(n1, n2) + &"0".repeat(z2 as usize);
        prop_assert_eq!(&said, &want);
        let long = n0 + n1 + z1 + n2 + z2;
        prop_assert_eq!(z0, if flags & 0x14 == 0x10 && long < width { width - long } else { 0x55 });
    }

    #[test]
    fn func_80090660(seed: u64, count: u32, then: u32, [high, low]: [u32; 2], on: bool) {
        let mut s = state(seed);
        s.ctx.status_reg = 0x2000_FF00 | u32::from(on);
        for (a, v) in [(0x8014_C510, high), (0x8014_C514, low), (0x8014_C518, then)] {
            wr(&mut s, a, v);
        }
        let _c = hw::install_count(vec![count]);
        let after = run("func_80090660", libultra::func_80090660, &s)?;
        let time = (u64::from(high) << 32 | u64::from(low)).wrapping_add(u64::from(count.wrapping_sub(then)));
        prop_assert_eq!([after.ctx.gpr[V0], after.ctx.gpr[V1]], [sext((time >> 32) as u32), sext(time as u32)]);
        prop_assert_eq!(after.ctx.status_reg, s.ctx.status_reg);
    }

    /// The bus is had: its message taken, its queue made first if there is none.
    #[test]
    fn func_80093820(seed: u64, made: bool) {
        let mut s = state(seed);
        load_data(&mut s);
        s.randomise_memory(seed ^ 0x3820, 0x8014_C4D0, 0x20);
        (wr(&mut s, 0x800A_7BB0, 0), wr(&mut s, 0x800A_7FB0, if made { seed as u32 | 1 } else { 0 }));
        if made {
            for (off, v) in [(0, 0x800A_7BB0), (4, 0x800A_7BB0), (8, 1), (0xC, 0), (0x10, 1), (0x14, 0x8014_C4D0)] {
                wr(&mut s, ACCESS + off, v);
            }
        }
        let _q = mq::install();
        let after = run("func_80093820", libultra::func_80093820, &s)?;
        prop_assert_eq!([8, 0x10].map(|off| word(&after, ACCESS + off)), [0, 1]);
        prop_assert_eq!(word(&after, SP_AT - 4), if made { word(&s, 0x8014_C4D0) } else { 0 });
        prop_assert_eq!(after.ctx.gpr[V0], 0);
    }

    /// The bus's queue made with its message, and that given back.
    #[test]
    fn func_800937D0(seed: u64, back: bool) {
        let mut s = state(seed);
        load_data(&mut s);
        s.randomise_memory(seed ^ 0x37D0, 0x8014_C4D0, 0x20);
        wr(&mut s, 0x800A_7BB0, 0);
        let _q = mq::install();
        let (name, port): (_, RecompFn) = if back { ("func_80093864", libultra::func_80093864) } else { ("func_800937D0", libultra::func_800937D0) };
        if back {
            for (off, v) in [(0, 0x800A_7BB0), (4, 0x800A_7BB0), (8, 0), (0xC, 0), (0x10, 1), (0x14, 0x8014_C4D0)] {
                wr(&mut s, ACCESS + off, v);
            }
        }
        let after = run(name, port, &s)?;
        prop_assert_eq!([8, 0x10, 0x14].map(|off| word(&after, ACCESS + off)), [1, 1, 0x8014_C4D0]);
        prop_assert_eq!([word(&after, 0x8014_C4D0), word(&after, 0x800A_7FB0)], [0, if back { word(&s, 0x800A_7FB0) } else { 1 }]);
    }

    /// A player of sounds, its queue's first event at hand.
    #[test]
    fn func_80089144(seed: u64, sounds in 0u32..12, events in 1u32..20, mask in 0u32..64) {
        const DRIVER: u32 = THERE + 0x40;
        let mut s = state(seed);
        load_data(&mut s);
        s.randomise_memory(seed ^ 0x9144, HERE, 0x60);
        s.randomise_memory(seed ^ 0x9145, ROOM, 0x800);
        s.randomise_memory(seed ^ 0x9146, DRIVER, 0x40);
        for (a, v) in [(THERE, sounds), (THERE + 4, events), (THERE + 8, HEAP), (HEAP, ROOM), (HEAP + 4, ROOM), (HEAP + 8, 0x1000), (0x800A_6990, DRIVER)] {
            wr(&mut s, a, v);
        }
        args(&mut s, &[HERE, THERE]);
        let (_i, _) = hw::install_int_mask(mask);
        let after = run("func_80089144", libultra::func_80089144, &s)?;
        let now = |off: u32| word(&after, HERE + off);
        let queue = ROOM + (0x30 * sounds + 15 & !15);
        prop_assert_eq!([now(4), now(8), now(0x38), now(0x3C), now(0x40), now(0x44), now(0x48), now(0x4C)], [HERE, 0x8008_8BFC, DRIVER, u32::MAX, ROOM, sounds, 16000, 16000]);
        prop_assert_eq!(half(&after, HERE + 0x28), 5);
        prop_assert!((0..sounds).all(|k| word(&after, ROOM + 0x30 * k + 0x1C) == 0));
        prop_assert_eq!([word(&after, DRIVER), now(0), now(0x10)], [HERE, word(&s, DRIVER), word(&s, DRIVER + 0x20)]);
        // All the events are free again.
        let (mut at, mut free) = (now(0x14), 0);
        while at != 0 {
            prop_assert!((queue..queue + 0x1C * events).contains(&at) && (at - queue) % 0x1C == 0);
            (at, free) = (word(&after, at), free + 1);
        }
        prop_assert_eq!((free, now(0x1C)), (events, 0));
    }

    /// An echo of each kind there is, and one of its own table.
    #[test]
    fn func_8008D870(seed: u64, kind in prop_oneof![1 => 0u8..8, 1 => Just(6u8), 1 => any::<u8>()], rate in prop::sample::select(vec![22050u32, 32000, 44100]), lines in prop::collection::vec((prop::array::uniform5(any::<u32>()), prop_oneof![1 => Just(0u32), 1 => 1u32..2000, 1 => any::<u32>()], 0u32..5000, prop_oneof![1 => Just(0u32), 1 => 1u32..0x8000]), 0..5), samples in 0u32..0x300, more: u32) {
        let config = YONDER;
        let mut s = state(seed);
        load_data(&mut s);
        s.randomise_memory(seed ^ 0xD870, HERE, 0x60);
        s.randomise_memory(seed ^ 0xD871, ROOM, 0x1000);
        for (a, v) in [(HEAP, ROOM), (HEAP + 4, ROOM), (HEAP + 8, 0x4_0000)] {
            wr(&mut s, a, v);
        }
        s.randomise_memory(seed ^ 0xD872, config, 0x30);
        wr(&mut s, config + 0x18, rate);
        wb(&mut s, config + 0x1C, kind);
        wr(&mut s, config + 0x20, TABLE);
        wr(&mut s, TABLE, lines.len() as u32 | more << 8);
        wr(&mut s, TABLE + 4, samples);
        for (k, (words, wavers, far, strength)) in (0u32..).zip(&lines) {
            for (i, &x) in (0..).zip(words.iter().chain([wavers, far, strength])) {
                wr(&mut s, TABLE + 8 + 0x20 * k + 4 * i, x);
            }
        }
        args(&mut s, &[HERE, config, HEAP]);
        let after = run("func_8008D870", libultra::func_8008D870, &s)?;
        let table = match kind { 1 => 0x800A_7BF0, 2 => 0x800A_7C58, 3 => 0x800A_7D08, 4 => 0x800A_7D30, 5 => 0x800A_7CE0, 6 => TABLE, _ => 0x800A_7D58 };
        let now = |off: u32| word(&after, HERE + off);
        prop_assert_eq!([now(0), now(4), now(8), now(0x10), now(0x28)], [0, 0x8009_63CC, 0x8009_63B4, 5, 0x8009_6158]);
        let (many, samples) = (word(&s, table) & 0xFF, word(&s, table + 4));
        prop_assert_eq!([now(0x24) >> 24, now(0x1C), now(0x18)], [many, samples, now(0x14)]);
        prop_assert!((0..samples).all(|k| half(&after, now(0x14) + 2 * k) == 0));
        let by = f64::from_bits(u64::from(word(&s, 0x800A_DEE8)) << 32 | u64::from(word(&s, 0x800A_DEEC)));
        for k in 0..many {
            let (own, line) = ([0, 1, 2, 3, 4, 5, 6, 7].map(|i| word(&s, table + 8 + 0x20 * k + 4 * i)), now(0x20) + 0x28 * k);
            let set = |off: u32| word(&after, line + off);
            prop_assert_eq!([set(0), set(4), set(8), set(0xC) >> 16], [own[0], own[1], own[3] << 16 | own[2] & 0xFFFF, own[4] & 0xFFFF]);
            if own[5] == 0 {
                prop_assert_eq!(set(0x24), 0);
            } else {
                let far = f64::from(own[6] as i32) / by * f64::from(own[1].wrapping_sub(own[0]));
                prop_assert!(near(f64::from(f32::from_bits(set(0x10))), f64::from(own[5] as i32) / 500.0 / f64::from(rate), 1.0e-5));
                prop_assert!(near(f64::from(f32::from_bits(set(0x1C))), far, 1.0e-5));
                prop_assert_eq!([set(0x14), set(0x18)], [0x3F80_0000, 0]);
                let r = set(0x24);
                prop_assert_eq!([word(&after, r + 0x14), word(&after, r + 0x20), word(&after, r + 0x24)], [r + 0x40, 0, 1]);
            }
            if own[7] == 0 {
                prop_assert_eq!(set(0x20), 0);
            } else {
                let f = set(0x20);
                prop_assert_eq!([u32::from(half(&after, f)), word(&after, f + 0x28)], [own[7] & 0xFFFF, f + 0x30]);
            }
        }
    }
}

/// The commands for `count` samples between the ring of the echo at [`HERE`] and `buffer`, as the C
/// makes them (func_80095DA8's test says what they are).
fn loaded(s: &State, at: u32, buffer: u32, count: u32) -> Vec<u32> {
    let mut w = s.clone();
    w.ctx.gpr[SP] = sext(SP_AT - 0x400);
    wr(&mut w, SP_AT - 0x400 + 0x10, THERE);
    args(&mut w, &[HERE, at, buffer, count]);
    w.run(game::imports::func_80095DA8);
    (THERE..w.ctx.gpr[V0] as u32).step_by(4).map(|a| word(&w, a)).collect()
}

/// What the letters of a number are, `more` of `printf`'s fields made up.
fn spelled(after: &State) -> String {
    let [n1, z1, n2, z2] = [0x14, 0x18, 0x1C, 0x20].map(|off| word(after, HERE + off));
    let letters = |from: u32, many: u32| (from..from + many).map(|k| byte(after, THERE + k) as char).collect::<String>();
    letters(0, n1) + &"0".repeat(z1 as usize) + &letters(n1, n2) + &"0".repeat(z2 as usize)
}

/// Any double: about a power of ten, any bits, small whole ones, none at all.
fn numbers() -> BoxedStrategy<f64> {
    prop_oneof![
        4 => (-1.0f64..1.0, -30i32..30).prop_map(|(x, p)| x * 10f64.powi(p)),
        2 => any::<u64>().prop_map(f64::from_bits),
        2 => (-2000i32..2000).prop_map(f64::from),
        1 => (-2000i32..2000, 0i32..6).prop_map(|(x, p)| f64::from(x) / 10f64.powi(p)),
        1 => (1i32..10, -20i32..20).prop_map(|(x, p)| f64::from(x) * 10f64.powi(p)),
        1 => (-20i32..20, 0i32..18).prop_map(|(p, n)| 10f64.powi(p) * (1.0 - 10f64.powi(-n))),
        1 => prop::sample::select(vec![0.0, -0.0, f64::INFINITY, f64::NEG_INFINITY, f64::NAN, f64::MIN_POSITIVE, f64::MIN_POSITIVE / 3.0, f64::MAX, 5.0e-324]),
    ]
    .boxed()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(4096))]

    #[test]
    fn func_80097400(seed: u64, x in numbers(), letter in prop::sample::select(b"feEgG".to_vec()), digits in prop_oneof![1 => -3i32..0, 1 => Just(0i32), 5 => 0i32..20, 1 => 20i32..60], (width, flags) in (0u32..60, 0u32..0x40), more: u32) {
        let mut s = state(seed);
        load_data(&mut s);
        s.randomise_memory(seed ^ 0x7400, THERE, 0x400);
        s.randomise_memory(seed ^ 0x7401, SP_AT - 0x100, 0x100);
        // (No `#`: what it keeps is func_80096E90's test's.)
        let flags = flags & !8;
        for (off, v) in [(0, (x.to_bits() >> 32) as u32), (4, x.to_bits() as u32), (8, THERE), (0xC, 0), (0x10, 0), (0x14, 0), (0x18, 0), (0x1C, 0), (0x20, 0), (0x24, digits as u32), (0x28, width), (0x30, flags)] {
            wr(&mut s, HERE + off, v);
        }
        args(&mut s, &[HERE, more << 8 | u32::from(letter)]);
        let after = run("func_80097400", libultra::func_80097400, &s)?;
        let said = spelled(&after);
        if !x.is_finite() {
            prop_assert_eq!(said, if x.is_nan() { "NaN" } else { "Inf" });
            return Ok(());
        }
        let short = letter == b'g' || letter == b'G';
        let asked = if digits < 0 { 6 } else if digits == 0 && short { 1 } else { digits };
        // (The short form takes from it, and one without a power for the zeros after the point.)
        prop_assert!(short || letter == b'f' || word(&after, HERE + 0x24) as i32 == asked);
        // As good as so many digits are, and the C's own sums and 19 digits.
        let x = if x.is_normal() { x.abs() } else { 0.0 };
        let read: f64 = said.parse().unwrap();
        // (From its shortest digits: a logarithm just below a power of ten is rounded up to it.)
        let power: i32 = format!("{x:e}").split_once('e').unwrap().1.parse().unwrap();
        let last = match letter {
            b'f' => -asked,
            b'g' | b'G' => power - asked + 1,
            _ => power - asked,
        };
        // (Beyond the smallest number a power of ten is 0.)
        // QUIRK: with 2 or 10 digits the last may be cut.
        let cut = (letter == b'e' || letter == b'E') && (asked == 2 || asked == 10);
        // QUIRK: nor is a number below the last digit asked for rounded up to it.
        let below = letter == b'f' && power < -asked;
        let by = if cut || below { 1.0 } else { 0.51 } * 10f64.powi(last) + 1.0e-13 * x;
        // (The largest numbers with few digits: 2e+308 is too large to be read again.)
        prop_assert!((read - x).abs() <= by || read.is_infinite() && x + by > f64::MAX, "{} {} {}", said, x, by);
        // The form.
        let point = said.split(['e', 'E']).next().unwrap().split_once('.').map_or(0, |p| p.1.len()) as i32;
        if short {
            prop_assert!(point == 0 || !said.split('e').next().unwrap().split('E').next().unwrap().ends_with('.'));
        } else {
            prop_assert_eq!((point, said.contains(letter as char)), (asked, letter != b'f'));
        }
    }

    /// As much of an echo as it is, or with a line that wavers.
    #[test]
    fn func_80095F34(seed: u64, long in 0x400u32..0x1000, at in 0u32..0x1000, [out, input] in [0u32..0x400, 0u32..0x200], wavers in prop::bool::weighted(0.8), [ahead, count] in [0u32..0x20, 0u32..0xA0], buffer: u32, (step, place, height) in (0.0f32..0.01, -2.0f32..2.0, -0.99f32..0.99), left in 0.0f32..1.0, begins in prop_oneof![1 => Just(0u32), 1 => Just(1u32), 1 => any::<u32>()]) {
        const COMMANDS: u32 = THERE;
        let mut s = state(seed);
        load_data(&mut s);
        s.randomise_memory(seed ^ 0x5F34, COMMANDS, 0x80);
        let (line, resampler) = (HERE + 0x100, HERE + 0x200);
        let output = input + 1 + out;
        let now = YONDER + 2 * (at % long);
        // (No more than the line itself: the rate stays above 0.)
        let height = height * (1 + out) as f32;
        for (a, v) in [(HERE + 0x14, YONDER), (HERE + 0x18, now), (HERE + 0x1C, long), (line, input), (line + 4, output), (line + 0x18, ahead), (line + 0x24, if wavers { resampler } else { 0 }), (resampler + 0x14, YONDER + 0x4000), (resampler + 0x24, begins), (SP_AT + 0x10, COMMANDS)] {
            wr(&mut s, a, v);
        }
        for (a, x) in [(line + 0x10, step), (line + 0x14, place), (line + 0x1C, height), (resampler + 0x20, left)] {
            wf(&mut s, a, x);
        }
        args(&mut s, &[HERE, line, buffer, count]);
        let after = run("func_80095F34", libultra::func_80095F34, &s)?;
        let mut want;
        if !wavers {
            want = loaded(&s, now.wrapping_sub(2 * output), buffer, count);
        } else {
            let mut w = s.clone();
            w.ctx.gpr[SP] = sext(SP_AT - 0x400);
            args(&mut w, &[line, count]);
            w.run(game::imports::func_80095AC0);
            let wavers = ((w.ctx.fpr[0].fl() / (1 + out) as f32 * 32768.0) as i32) as f32 / 32768.0;
            let rate = (1.0 - f64::from(wavers)) as f32;
            let whole = left + rate * count as f32;
            let many = whole as i32;
            prop_assert_eq!(float(&after, resampler + 0x20), whole - many as f32);
            let from = now.wrapping_sub(2u32.wrapping_mul(output.wrapping_sub(ahead)));
            let odd = (from & 7) >> 1;
            want = loaded(&s, from - 2 * odd, 0x280, many as u32 + odd);
            want.extend([0x0800_0280 + 2 * odd, buffer << 16 | 2 * count, 0x0500_0000 | (begins & 0xFF) << 16 | (rate * 32768.0) as i32 as u32 & 0xFFFF, (YONDER + 0x4000) & 0x1FFF_FFFF]);
            prop_assert_eq!([word(&after, resampler + 0x24), word(&after, line + 0x18)], [0, ahead.wrapping_add(many as u32).wrapping_sub(count)]);
        }
        prop_assert_eq!(after.ctx.gpr[V0], sext(COMMANDS + 4 * want.len() as u32));
        prop_assert_eq!((0..want.len() as u32).map(|k| word(&after, COMMANDS + 4 * k)).collect::<Vec<_>>(), want);
    }

    /// An effect between a bus and the main one.
    #[test]
    fn func_8008DCB0(seed: u64, bus in 0u32..4, more: u16, kind in 1u8..6, sources in 0u32..4) {
        let mut s = state(seed);
        load_data(&mut s);
        let (synth, buses, main, list) = (HERE, HERE + 0x100, HERE + 0x300, HERE + 0x400);
        s.randomise_memory(seed ^ 0xDCB0, HERE, 0x500);
        s.randomise_memory(seed ^ 0xDCB1, YONDER, 0x40);
        for (a, v) in [(HEAP, ROOM), (HEAP + 4, ROOM), (HEAP + 8, 0x4_0000), (synth + 0x30, main), (synth + 0x34, buses), (main + 0x14, sources), (main + 0x1C, list), (YONDER + 0x18, 22050)] {
            wr(&mut s, a, v);
        }
        wb(&mut s, YONDER + 0x1C, kind);
        args(&mut s, &[synth, u32::from(more) << 16 | bus, YONDER, HEAP]);
        let after = run("func_8008DCB0", libultra::func_8008DCB0, &s)?;
        let effect = buses + 0x4C * bus + 0x20;
        prop_assert_eq!(after.ctx.gpr[V0], sext(effect));
        // The bus is its source, the main one has one source more.
        prop_assert_eq!([word(&after, effect), word(&after, effect + 4)], [buses + 0x4C * bus, 0x8009_63CC]);
        prop_assert_eq!([word(&after, main + 0x14), word(&after, list + 4 * sources)], [sources + 1, effect]);
    }
}

// ---- func_80092B10, func_80093180, func_8008A6B4: sprintf ----

/// Where a format, a string and what is written are.
const FORMAT: u32 = HERE + 0x800;
const STRING: u32 = HERE + 0xC00;
const WRITTEN: u32 = 0x8030_8000;
const TOLD: u32 = HERE + 0xF00;

/// One directive: its flags (space, plus, minus, `#`, `0`), width and precision (as an argument or not), the
/// length and the letter, and the value.
#[derive(Clone, Debug)]
struct Directive {
    flags: u32,
    width: Option<(i32, bool)>,
    precision: Option<(i32, bool)>,
    length: &'static str,
    letter: u8,
    value: u64,
    before: &'static str,
}

fn directive() -> BoxedStrategy<Directive> {
    let wide = |w: std::ops::Range<i32>| prop::option::of((w, prop::bool::weighted(0.3)));
    let value = prop_oneof![3 => any::<u64>(), 1 => Just(0u64), 2 => (-2000i64..2000).prop_map(|x| x as u64), 1 => (-70000i64..70000).prop_map(|x| x as u64), 2 => numbers().prop_map(f64::to_bits)];
    let letter = prop_oneof![8 => prop::sample::select(b"diouxXsc%".to_vec()), 2 => prop::sample::select(b"feEgGpn".to_vec()), 1 => (0x20u8..0x7F).prop_filter("part of a directive", |c| !b"+-#*.hlL 0123456789".contains(c))];
    let before = prop::sample::select(vec!["", "", " ", "a", "time: ", "~f4~s", "%%", "0123456789012345678901234567890123456789"]);
    (prop_oneof![1 => Just(0u32), 1 => 0u32..32], wide(0..80), wide(0..45), prop::sample::select(vec!["", "", "", "h", "l", "ll", "L"]), letter, value, before)
        .prop_map(|(flags, width, precision, length, letter, value, before)| Directive { flags, width, precision, length, letter, value, before })
        .boxed()
}

/// The format's text and its arguments' words, from `at` (an address, for the doubles' bounds) on.
fn format_of(all: &[Directive], at: u32) -> (String, Vec<u32>) {
    let (mut text, mut words) = (String::new(), vec![]);
    for d in all {
        text += d.before;
        text.push('%');
        text.extend(" +-#0".chars().enumerate().filter(|(k, _)| d.flags >> k & 1 != 0).map(|(_, c)| c));
        for (what, dot) in [(d.width, ""), (d.precision, ".")] {
            let Some((n, argument)) = what else { continue };
            text += dot;
            if argument {
                text.push('*');
                words.push(if dot.is_empty() && d.value & 4 != 0 { n.wrapping_neg() } else { n } as u32);
            } else {
                text += &n.to_string();
            }
        }
        text += d.length;
        text.push(d.letter as char);
        let long = matches!(d.length, "L" | "ll");
        match d.letter {
            b's' => words.push(STRING + (d.value & 0x3F) as u32),
            b'n' => words.push(TOLD + 8 * (d.value & 7) as u32),
            b'e' | b'f' | b'g' | b'E' | b'G' => double_word(&mut words, at, d.value),
            b'd' | b'i' | b'o' | b'u' | b'x' | b'X' if long => double_word(&mut words, at, d.value),
            b'd' | b'i' | b'o' | b'u' | b'x' | b'X' | b'c' | b'p' => words.push(d.value as u32),
            _ => {}
        }
    }
    (text, words)
}

fn double_word(words: &mut Vec<u32>, at: u32, v: u64) {
    if (at / 4 + words.len() as u32) & 1 != 0 {
        words.push(0xDEAD_BEEF);
    }
    words.extend([(v >> 32) as u32, v as u32]);
}

fn put_text(s: &mut State, at: u32, text: &[u8]) {
    for (k, &b) in (0..).zip(text.iter().chain(&[0])) {
        wb(s, at + k, b);
    }
}

/// What a directive gives, if it is one of whole numbers, letters or strings.
fn printed(d: &Directive, string: &[u8]) -> Option<Vec<u8>> {
    let (mut width, mut left) = (0i32, d.flags & 4 != 0);
    if let Some((n, argument)) = d.width {
        width = n;
        left |= argument && d.value & 4 != 0 && n != 0;
    }
    let precision = d.precision.map(|p| p.0);
    let upper = d.letter == b'X';
    let mut sign: Vec<u8> = vec![];
    let mut body: Vec<u8>;
    let mut number = true;
    match d.letter {
        b'c' => (number, body) = (false, vec![d.value as u8]),
        b'%' => (number, body) = (false, vec![b'%']),
        b's' => {
            number = false;
            body = string[(d.value & 0x3F) as usize..].to_vec();
            body.truncate(precision.map_or(usize::MAX, |p| p as usize));
        }
        b'd' | b'i' => {
            let x = match d.length {
                "h" => i64::from(d.value as i16),
                "" | "l" => i64::from(d.value as i32),
                _ => d.value as i64,
            };
            sign = if x < 0 { b"-" } else if d.flags & 2 != 0 { b"+" } else if d.flags & 1 != 0 { b" " } else { &b""[..] }.to_vec();
            body = x.unsigned_abs().to_string().into_bytes();
            if x == 0 && precision == Some(0) {
                body.clear();
            }
        }
        b'o' | b'u' | b'x' | b'X' => {
            let x = match d.length {
                "h" => u64::from(d.value as u16),
                "" => u64::from(d.value as u32),
                // (An address's worth, sign and all.)
                "l" => d.value as i32 as i64 as u64,
                _ => d.value,
            };
            body = match d.letter {
                b'o' => format!("{x:o}"),
                b'u' => x.to_string(),
                _ if upper => format!("{x:X}"),
                _ => format!("{x:x}"),
            }
            .into_bytes();
            if x == 0 && precision == Some(0) {
                body.clear();
            }
            if d.flags & 8 != 0 {
                sign = b"0".to_vec();
                if matches!(d.letter, b'x' | b'X') {
                    sign.push(d.letter);
                }
            }
        }
        _ => return None,
    }
    let zeros = if !number {
        0
    } else if let Some(p) = precision {
        (p - body.len() as i32).max(0)
    } else if d.flags & 0x10 != 0 && !left {
        (width - (sign.len() + body.len()) as i32).max(0)
    } else {
        0
    };
    let long = sign.len() as i32 + zeros + body.len() as i32;
    let spaces = vec![b' '; (width - long).max(0) as usize];
    let text = [sign, vec![b'0'; zeros as usize], body].concat();
    Some(if left { [text, spaces].concat() } else { [spaces, text].concat() })
}

/// The string's letters, some zero among them or not.
fn put_string(s: &mut State, seed: u64) -> Vec<u8> {
    let mut rng = difftest::Rng::new(seed ^ 0x5712);
    let string: Vec<u8> = (0..0x40 + rng.next_u32() % 0x40).map(|_| (rng.next_u32() % 255) as u8 + 1).collect();
    put_text(s, STRING, &string);
    string
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(4096))]

    /// Any formats; whole numbers, letters and strings as they should be.
    #[test]
    fn func_8008A6B4(seed: u64, all in prop::collection::vec(directive(), 0..4), after_all in prop::sample::select(vec!["", "x", " done"])) {
        let mut s = state(seed);
        load_data(&mut s);
        s.randomise_memory(seed ^ 0xA6B4, WRITTEN, 0x1000);
        s.randomise_memory(seed ^ 0xA6B5, SP_AT - 0x200, 0x200);
        s.randomise_memory(seed ^ 0xA6B6, TOLD, 0x40);
        let string = put_string(&mut s, seed);
        let (mut text, words) = format_of(&all, SP_AT + 8);
        text += after_all;
        put_text(&mut s, FORMAT, text.as_bytes());
        args(&mut s, &[WRITTEN, FORMAT]);
        for (k, &w) in words.iter().enumerate() {
            if k < 2 {
                s.ctx.gpr[A2 + k] = sext(w);
            } else {
                wr(&mut s, SP_AT + 8 + 4 * k as u32, w);
            }
        }
        let after = run("func_8008A6B4", libultra::func_8008A6B4, &s)?;
        let many = after.ctx.gpr[V0] as u32;
        prop_assert_eq!(byte(&after, WRITTEN + many), 0);
        let mut want = vec![];
        for d in &all {
            want.extend(d.before.replace("%%", "%").bytes());
            let Some(text) = printed(d, &string) else { return Ok(()) };
            want.extend(text);
        }
        want.extend(after_all.bytes());
        prop_assert_eq!((0..many).map(|k| byte(&after, WRITTEN + k)).collect::<Vec<_>>(), want, "{}", text);
    }

    /// With a function that may stop: here the search for a letter, its text's address, in a long string.
    #[test]
    fn func_80093180(seed: u64, all in prop::collection::vec(directive(), 1..4), long in 0u32..0x400, whole: bool) {
        let mut s = state(seed);
        load_data(&mut s);
        s.randomise_memory(seed ^ 0x3180, SP_AT - 0x200, 0x200);
        s.randomise_memory(seed ^ 0x3181, TOLD, 0x40);
        put_string(&mut s, seed);
        for k in 0..long {
            wb(&mut s, WRITTEN + k, (k % 255) as u8 + 1);
        }
        wb(&mut s, WRITTEN + long, 0);
        let (text, words) = format_of(&all, YONDER);
        let from = (seed >> 40) as u32 & 0x7F;
        put_text(&mut s, FORMAT + from, text.as_bytes());
        for (k, &w) in (0..).zip(&words) {
            wr(&mut s, YONDER + 4 * k, w);
        }
        // Or one that never stops: the bytes copied, always to the same place.
        args(&mut s, &[if whole { 0x8008_C2F0 } else { 0x8008_C344 }, WRITTEN, FORMAT + from, YONDER]);
        run("func_80093180", libultra::func_80093180, &s)?;
    }

    /// One directive alone: any letter, the doubles from both kinds of argument lists.
    #[test]
    fn func_80092B10(seed: u64, d in directive(), kind in prop_oneof![1 => Just(0u8), 1 => any::<u8>()], length in prop::sample::select(vec![0u8, 0, b'h', b'l', b'L', b'x']), odd in 0u32..3, before in 0u32..4, high: u32, precision in -2i32..40) {
        let mut s = state(seed);
        load_data(&mut s);
        s.randomise_memory(seed ^ 0x2B10, HERE, 0x40);
        s.randomise_memory(seed ^ 0x2B11, TOLD, 0x40);
        s.randomise_memory(seed ^ 0x2B12, YONDER, 0x80);
        put_string(&mut s, seed);
        let letter = if kind == 0 { d.letter } else { kind };
        let double = matches!(letter, b'e' | b'f' | b'g' | b'E' | b'G');
        // The list's two lowest bits say that a double is where they were kept.
        let list = YONDER + 0x40 + if double { [4 * (seed as u32 & 1), 7, 6][odd as usize] } else { 4 * (seed as u32 & 1) };
        let value = match letter {
            b's' => u64::from(STRING + (d.value & 0x3F) as u32) << 32,
            b'n' => u64::from(TOLD + 8 * (d.value & 7) as u32) << 32,
            _ => d.value,
        };
        let at = if !double { (list + 7) & !7 } else if odd == 1 { list - 0x17 } else if odd == 2 { list - 0x26 } else { (list + 7) & !7 };
        for k in 0..2 {
            wr(&mut s, at + 4 * k, (value >> (32 - 32 * k)) as u32);
        }
        if !double && list & 4 != 0 {
            wr(&mut s, list, (value >> 32) as u32);
        }
        wr(&mut s, THERE, list);
        for (off, v) in [(0x24, precision as u32), (0x28, d.width.map_or(0, |w| w.0) as u32), (0x2C, before), (0x30, d.flags)] {
            wr(&mut s, HERE + off, v);
        }
        wb(&mut s, HERE + 0x34, length);
        s.ctx.gpr[S0] = sext(HERE);
        args(&mut s, &[high, high << 8 | u32::from(letter), THERE, HERE + 0x100]);
        let after = run("func_80092B10", libultra::func_80092B10, &s)?;
        if letter == b'n' {
            let to = (value >> 32) as u32;
            let told = match length {
                b'h' => u32::from(half(&after, to)),
                b'L' => word(&after, to + 4),
                _ => word(&after, to),
            };
            prop_assert_eq!(told, before);
        }
        // (A double is scaled in its place there as it is printed: func_8008A6B4_examples say what comes out.)
    }
}

/// As the C library's own examples have it.
#[test]
fn func_8008A6B4_examples() {
    let mut s = state(3);
    load_data(&mut s);
    let mut said = |text: &str, words: &[u32]| {
        put_text(&mut s, FORMAT, text.as_bytes());
        put_text(&mut s, STRING, b"Anakin");
        args(&mut s, &[WRITTEN, FORMAT]);
        for (k, &w) in words.iter().enumerate() {
            if k < 2 { s.ctx.gpr[A2 + k] = sext(w) } else { wr(&mut s, SP_AT + 8 + 4 * k as u32, w) }
        }
        let after = run("func_8008A6B4", libultra::func_8008A6B4, &s).unwrap();
        (0..after.ctx.gpr[V0] as u32).map(|k| byte(&after, WRITTEN + k) as char).collect::<String>()
    };
    let double = |x: f64| [(x.to_bits() >> 32) as u32, x.to_bits() as u32];
    assert_eq!(said("lap %d of %d", &[2, 3]), "lap 2 of 3");
    assert_eq!(said("%s.", &[STRING]), "Anakin.");
    assert_eq!(said("%10s|%-10s|%.3s", &[STRING, STRING, STRING]), "    Anakin|Anakin    |Ana");
    assert_eq!(said("%05d %+d % d", &[42, 42, 42]), "00042 +42  42");
    assert_eq!(said("%x %X %#x %o", &[255, 255, 255, 8]), "ff FF 0xff 10");
    assert_eq!(said("%f", &double(1.5)), "1.500000");
    assert_eq!(said("%.2f %d", &[double(-0.125), [7, 0]].concat()), "-0.13 7");
    assert_eq!(said("%e", &double(12345.678)), "1.234568e+04");
    assert_eq!(said("%g", &double(0.0001)), "0.0001");
    assert_eq!(said("%02d:%02d.%03d", &[1, 5, 42]), "01:05.042");
    // A width stops growing past 999.
    assert_eq!(said("%99999d", &[1]).len(), 999);
    assert_eq!(said("%*d", &[(-5i32) as u32, 7]), "7    ");
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn func_800973F8(seed: u64) {
        let s = state(seed);
        let after = run("func_800973F8", libultra::func_800973F8, &s)?;
        prop_assert!(after.ctx.gpr == s.ctx.gpr && after.rdram.as_words() == s.rdram.as_words());
    }
}
