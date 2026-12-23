//! More of libultra and libaudio (game::libultra): the 64-bit wholes to and from floats
//! (func_8008C598..func_8008C738), `ldexp`, `frexp`, a volume and a triangle wave after a
//! number of samples, a low-pass filter's coefficients and commands, a wave's settings,
//! `bcmp`, `ldiv`, `sprintf`'s output, the controllers' status asked and read, a message
//! without a mask, the disk drive's handle. Recompiled C vs Rust, and what they do stated
//! beside.

// Tests are named after the functions (func_8008C598), capitals included.
#![allow(non_snake_case)]

use difftest::{compare, State};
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

fn wh(s: &mut State, a: u32, v: u16) {
    s.rdram.mem().write_u16(a, v);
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

fn state(seed: u64) -> State {
    let mut s = State::new();
    s.randomise_registers(seed);
    s.randomise_memory(seed ^ 0xC598, SP_AT - 0x100, 0x140);
    s.ctx.gpr[SP] = sext(SP_AT);
    s.ctx.status_reg = 0x2000_FF01;
    s
}

/// Any double but NaN; often one that is a whole number of up to 64 bits.
fn wide() -> BoxedStrategy<f64> {
    prop_oneof![
        3 => (any::<u64>(), 0u32..64, -1.0f64..1.0).prop_map(|(v, by, x)| (v >> by) as f64 + x),
        2 => (any::<i64>(), 0u32..64).prop_map(|(v, by)| (v >> by) as f64),
        1 => prop::sample::select(vec![0.0, -0.0, 0.5, -0.5, 0.999, -0.999, 9_223_372_036_854_774_784.0, 9_223_372_036_854_775_808.0, 9_223_372_036_854_777_856.0, -9_223_372_036_854_775_808.0]),
        1 => any::<f64>().prop_filter("a number", |x| !x.is_nan()),
    ]
    .boxed()
}

/// A number of 64 bits of any length.
fn long() -> BoxedStrategy<u64> {
    prop_oneof![
        3 => (any::<u64>(), 0u32..64).prop_map(|(v, by)| v >> by),
        2 => (any::<i64>(), 0u32..64).prop_map(|(v, by)| (v >> by) as u64),
        1 => prop::sample::select(vec![0, 1, u64::MAX, i64::MAX as u64, i64::MIN as u64, 1 << 53, (1 << 53) + 1, (1 << 24) + 1, 0x7FFF_FFFF_FFFF_FC00, 0xFFFF_FFFF_FFFF_F800]),
    ]
    .boxed()
}

/// What the conversion to 64 bits gives (by the host out of range).
fn whole(x: f64) -> u64 {
    const END: f64 = 9_223_372_036_854_775_808.0;
    if x > END || x < -END {
        return 0;
    }
    if x == END {
        return u64::MAX;
    }
    let v = x.trunc() as i64;
    if v < 0 { u64::MAX } else { v as u64 }
}

fn long_from(s: &State) -> u64 {
    s.ctx.gpr[V0] << 32 | s.ctx.gpr[V1] & 0xFFFF_FFFF
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2048))]

    #[test]
    fn func_8008C598(seed: u64, x in wide()) {
        let mut s = state(seed);
        s.ctx.fpr[12].set_d(x);
        let after = run("func_8008C598", libultra::func_8008C598, &s)?;
        prop_assert_eq!(long_from(&after), whole(x), "{}", x);
    }

    #[test]
    fn func_8008C638(seed: u64, x in wide()) {
        let x = x as f32;
        let mut s = state(seed);
        s.ctx.fpr[12].set_fl(x);
        let after = run("func_8008C638", libultra::func_8008C638, &s)?;
        prop_assert_eq!(long_from(&after), whole(f64::from(x)), "{}", x);
    }

    /// The other way, as signed or not.
    #[test]
    fn func_8008C6D4(seed: u64, v in long()) {
        let mut s = state(seed);
        (s.ctx.gpr[A0], s.ctx.gpr[A1]) = (sext((v >> 32) as u32), sext(v as u32));
        let after = run("func_8008C6D4", libultra::func_8008C6D4, &s)?;
        prop_assert_eq!(after.ctx.fpr[0].d(), v as i64 as f64);
        let after = run("func_8008C6EC", libultra::func_8008C6EC, &s)?;
        prop_assert_eq!(after.ctx.fpr[0].fl(), v as i64 as f32);
        // (2^32 more where it ought to be 2^64.)
        let more = if v >> 63 != 0 { 4_294_967_296.0 } else { 0.0 };
        let after = run("func_8008C704", libultra::func_8008C704, &s)?;
        prop_assert_eq!(after.ctx.fpr[0].d(), v as i64 as f64 + more);
        let after = run("func_8008C738", libultra::func_8008C738, &s)?;
        prop_assert_eq!(after.ctx.fpr[0].fl(), v as i64 as f32 + more as f32);
    }

    #[test]
    fn func_8008ECF0(seed: u64, x in wide(), n in prop_oneof![1 => Just(0u32), 3 => 0u32..40, 1 => any::<u32>()]) {
        let mut s = state(seed);
        s.ctx.fpr[12].set_d(x);
        s.ctx.gpr[A2] = sext(n);
        let after = run("func_8008ECF0", libultra::func_8008ECF0, &s)?;
        let by = if n == 0 { 1.0 } else { f64::from(1i32.wrapping_shl(n)) };
        prop_assert_eq!(after.ctx.fpr[0].d(), x * by);
    }

    #[test]
    fn func_8008ED18(seed: u64, x in prop_oneof![1 => wide(), 1 => -4.0f64..4.0, 1 => (0i32..40, 0.99f64..1.01).prop_map(|(k, x)| x * 0.5f64.powi(k))]) {
        prop_assume!(x.is_finite());
        let mut s = state(seed);
        s.ctx.fpr[12].set_d(x);
        s.ctx.gpr[A2] = sext(HERE);
        let after = run("func_8008ED18", libultra::func_8008ED18, &s)?;
        let (fraction, power) = (after.ctx.fpr[0].d(), word(&after, HERE) as i32);
        if x == 0.0 {
            prop_assert_eq!((fraction, power), (x, 0));
        } else {
            prop_assert!((0.5..1.0).contains(&fraction.abs()));
            // (In two steps: 2^1024 isn't a double.)
            prop_assert_eq!(fraction * 2.0f64.powi(power / 2) * 2.0f64.powi(power - power / 2), x);
        }
    }

    /// A volume after a number of samples.
    #[test]
    fn func_8008F34C(seed: u64, x in -40_000.0f32..40_000.0, samples in prop_oneof![2 => 0u32..3000, 1 => 0u32..40, 1 => any::<u32>()], whole in prop_oneof![1 => Just(0u32), 1 => Just(1u32), 1 => 0u32..3, 1 => any::<u32>()], part: u32) {
        let rate = (f32::from(whole as u16 as i16) * 65536.0 + f32::from(part as u16)) / 65536.0;
        // (Too long, and it is infinity by 0.)
        let samples = if rate.abs() == 1.0 || rate == 0.0 {
            samples
        } else {
            let most = (40.0 / f64::from(rate).abs().ln().abs()).min(1.0e8) as u32;
            samples % (8 * most.max(1))
        };
        let mut s = state(seed);
        s.ctx.fpr[12].set_fl(x);
        for (r, v) in [(A0, samples), (A1, whole), (A2, part)] {
            s.ctx.gpr[r] = sext(v);
        }
        let after = run("func_8008F34C", libultra::func_8008F34C, &s)?;
        let now = after.ctx.fpr[0].fl();
        if samples as i32 >= 0 {
            let times = samples as i32 >> 3;
            let want = f64::from(x) * f64::from(rate).powi(times);
            // (Each time rounded to a float.)
            prop_assert!((f64::from(now) - want).abs() <= want.abs() * (1.0e-3 + f64::from(times) * 1.2e-7) + 1.0e-20, "{} {}", now, want);
        }
    }

    #[test]
    fn func_8008D7D0(seed: u64, strength in prop_oneof![2 => 0u16..0x8000, 1 => any::<u16>(), 1 => prop::sample::select(vec![0u16, 1, 0x7FFF, 0x8000, 0xFFFF])]) {
        let mut s = state(seed);
        s.randomise_memory(seed ^ 0xD7D0, HERE, 0x30);
        wh(&mut s, HERE, strength);
        s.ctx.gpr[A0] = sext(HERE);
        let after = run("func_8008D7D0", libultra::func_8008D7D0, &s)?;
        let c = strength as i16 >> 1;
        prop_assert_eq!([half(&after, HERE + 2), half(&after, HERE + 0x18)], [0x4000i16.wrapping_sub(c) as u16, c as u16]);
        prop_assert!((0..8).all(|k| half(&after, HERE + 8 + 2 * k) == 0));
        for k in 1..8 {
            let want = (f64::from(c) / 16384.0).powi(k as i32 + 1) * 16384.0;
            prop_assert!((f64::from(half(&after, HERE + 0x18 + 2 * k) as i16) - want).abs() <= 1.0);
        }
        prop_assert_eq!(word(&after, HERE + 0x2C), 1);
    }

    #[test]
    fn func_80095AC0(seed: u64, step in prop_oneof![3 => 0.0f32..0.05, 1 => -1.0f32..1.0], place in prop_oneof![5 => -2.0f32..2.0, 1 => -9.0f32..9.0, 1 => Just(2.0f32)], height in -100.0f32..100.0, samples in prop_oneof![4 => 0u32..200, 1 => Just(0u32), 1 => any::<u32>()]) {
        let mut s = state(seed);
        s.randomise_memory(seed ^ 0x5AC0, HERE, 0x30);
        for (off, x) in [(0x10, step), (0x14, place), (0x1C, height)] {
            wf(&mut s, HERE + off, x);
        }
        (s.ctx.gpr[A0], s.ctx.gpr[A1]) = (sext(HERE), sext(samples));
        let after = run("func_80095AC0", libultra::func_80095AC0, &s)?;
        let on = place + step * samples as i32 as f32;
        let now = if on > 2.0 { (f64::from(on) - 4.0) as f32 } else { on };
        prop_assert_eq!(float(&after, HERE + 0x14), now);
        prop_assert_eq!(after.ctx.fpr[0].fl(), height * ((f64::from(now.abs()) - 1.0) as f32));
    }

    /// Two runs of bytes, the same or not in one, at any alignment.
    #[test]
    fn func_80096AD0(seed: u64, at in [0u32..4, 0u32..4], count in prop_oneof![1 => 0i32..20, 2 => 0i32..100, 1 => -3i32..1], other in prop::option::weighted(0.6, (any::<prop::sample::Index>(), 1u8..=255)), alike: bool) {
        let mut s = state(seed);
        s.randomise_memory(seed ^ 0x6AD0, HERE - 0x10, 0x100);
        s.randomise_memory(seed ^ 0x6AD1, THERE - 0x10, 0x100);
        let (a, b) = (HERE + at[0], THERE + if alike { at[0] } else { at[1] });
        for k in 0..count.max(0) as u32 {
            let x = byte(&s, a + k);
            wb(&mut s, b + k, x);
        }
        let mut same = true;
        if let Some((k, x)) = other {
            if count > 0 {
                let k = b + k.index(count as usize) as u32;
                let was = byte(&s, k);
                wb(&mut s, k, was ^ x);
                same = false;
            }
        }
        for (r, v) in [(A0, a), (A1, b), (A2, count as u32)] {
            s.ctx.gpr[r] = sext(v);
        }
        let after = run("func_80096AD0", libultra::func_80096AD0, &s)?;
        prop_assert_eq!(after.ctx.gpr[V0], u64::from(!same));
    }

    #[test]
    fn func_80097F60(seed: u64, a in prop_oneof![8 => -50i32..50, 8 => any::<i32>(), 1 => Just(i32::MIN)], b in prop_oneof![-9i32..9, any::<i32>()]) {
        prop_assume!(b != 0 && !(a == i32::MIN && b == -1));
        let mut s = state(seed);
        for (r, v) in [(A0, HERE), (A1, a as u32), (A2, b as u32)] {
            s.ctx.gpr[r] = sext(v);
        }
        let after = run("func_80097F60", libultra::func_80097F60, &s)?;
        let (mut quotient, mut rest) = (a / b, a % b);
        if quotient < 0 && rest > 0 {
            (quotient, rest) = (quotient + 1, rest.wrapping_sub(b));
        }
        prop_assert_eq!([word(&after, HERE), word(&after, HERE + 4)], [quotient as u32, rest as u32]);
        prop_assert_eq!(after.ctx.gpr[V0], sext(HERE));
    }

    #[test]
    fn func_80088074(seed: u64, there in prop_oneof![1 => Just(0u32), 2 => any::<u32>()]) {
        let mut s = state(seed);
        s.randomise_memory(seed ^ 0x8074, HERE, 0x10);
        wr(&mut s, 0x800A_6990, there);
        s.ctx.gpr[A0] = sext(HERE);
        let after = run("func_80088074", libultra::func_80088074, &s)?;
        prop_assert_eq!([word(&after, 0x800A_6990), word(&after, HERE)], [0, if there != 0 { 0 } else { word(&s, HERE) }]);
    }

    #[test]
    fn func_8008A690(seed: u64, at in [0u32..8, 0u32..8], count in 0u32..80) {
        let mut s = state(seed);
        s.randomise_memory(seed ^ 0xA690, HERE, 0x80);
        s.randomise_memory(seed ^ 0xA691, THERE, 0x80);
        for (r, v) in [(A0, THERE + at[0]), (A1, HERE + at[1]), (A2, count)] {
            s.ctx.gpr[r] = sext(v);
        }
        let after = run("func_8008A690", libultra::func_8008A690, &s)?;
        prop_assert_eq!(after.ctx.gpr[V0], sext(THERE + at[0] + count));
        prop_assert!((0..count).all(|k| byte(&after, THERE + at[0] + k) == byte(&s, HERE + at[1] + k)));
    }

    /// A sound from its start, or its wave.
    #[test]
    fn func_8008DEA0(seed: u64, what in prop_oneof![2 => Just(4u32), 4 => Just(5u32), 1 => 0u32..9], kind in prop_oneof![3 => 0u8..2, 1 => 0u8..4, 1 => any::<u8>()], wave: bool, looped: bool, long in prop_oneof![3 => 0u32..0x10_0000, 1 => any::<u32>()], book in [1u32..9, 1u32..9]) {
        const LOOP: u32 = YONDER + 0x40;
        const BOOK: u32 = YONDER + 0x80;
        const HELD: u32 = YONDER + 0x100;
        let mut s = state(seed);
        s.randomise_memory(seed ^ 0xDEA0, HERE, 0x50);
        s.randomise_memory(seed ^ 0xDEA1, YONDER, 0x140);
        wb(&mut s, YONDER + 8, kind);
        for (a, v) in [(YONDER + 4, long), (YONDER + 0xC, if looped { LOOP } else { 0 }), (YONDER + 0x10, BOOK), (BOOK, book[0]), (BOOK + 4, book[1]), (HERE + 0x18, HELD), (HERE + 0x28, if wave { YONDER } else { 0 })] {
            wr(&mut s, a, v);
        }
        for (r, v) in [(A0, HERE), (A1, what), (A2, YONDER)] {
            s.ctx.gpr[r] = sext(v);
        }
        let after = run("func_8008DEA0", libultra::func_8008DEA0, &s)?;
        let now = |off: u32| word(&after, HERE + off);
        let was = |off: u32| word(&s, HERE + off);
        let base = word(&s, YONDER);
        let looping = [0, 4, 8].map(|off| if looped { word(&s, LOOP + off) } else { 0 });
        match what {
            4 => {
                prop_assert_eq!([now(0x38), now(0x3C), now(0x40)], [0, 0, 1]);
                prop_assert_eq!(now(0x44), if wave { base } else { was(0x44) });
                prop_assert_eq!(now(0x24), if wave && kind < 2 && looped { looping[2] } else { was(0x24) });
            }
            5 => {
                prop_assert_eq!([now(0x28), now(0x38), now(0x44)], [YONDER, 0, base]);
                if kind < 2 {
                    prop_assert_eq!([now(0x1C), now(0x20), now(0x24)], looping);
                    prop_assert_eq!(now(4), [0x8008_E54C, 0x8008_E074][kind as usize]);
                } else {
                    prop_assert_eq!([now(4), now(0x1C)], [was(4), was(0x1C)]);
                }
                if kind == 0 {
                    prop_assert_eq!(word(&after, YONDER + 4) as i32, long as i32 / 9 * 9);
                    prop_assert_eq!(now(0x2C), 16 * book[0] * book[1]);
                    let from = if looped { LOOP + 0xC } else { HELD };
                    prop_assert!((0..8).all(|k| word(&after, HELD + 4 * k) == word(&s, from + 4 * k)));
                }
            }
            _ => prop_assert!((0..0x14).all(|k| now(4 * k) == was(4 * k))),
        }
    }

    #[test]
    fn func_8008D5FC(seed: u64, room in prop_oneof![1 => Just(0u32), 2 => 0u32..0x100]) {
        let mut s = state(seed);
        s.randomise_memory(seed ^ 0xD5FC, HERE, 0x40);
        for (off, v) in [(0, YONDER), (4, YONDER + 0x100 - (room & !0xF)), (8, 0x100)] {
            wr(&mut s, THERE + off, v);
        }
        (s.ctx.gpr[A0], s.ctx.gpr[A1]) = (sext(HERE), sext(THERE));
        let after = run("func_8008D5FC", libultra::func_8008D5FC, &s)?;
        let fits = room & !0xF >= 0x20;
        let want = if fits { word(&s, THERE + 4) } else { 0 };
        prop_assert_eq!([0x14, 0x18, 0x1C, 0x20, 0x24, 0x28, 0x2C, 0x30].map(|off| word(&after, HERE + off)), [want, 0x3F80_0000, 0, 0, 1, 0, 0, 0]);
        prop_assert_eq!([4, 8].map(|off| word(&after, HERE + off)), [0x8008_EADC, 0x8008_E9F0]);
    }

    /// Three commands: the coefficients read, the buffer, the filter.
    #[test]
    fn func_80095B68(seed: u64, buffer: u32, count: u32) {
        let mut s = state(seed);
        s.randomise_memory(seed ^ 0x5B68, HERE, 0x30);
        wr(&mut s, HERE + 0x28, YONDER);
        for (r, v) in [(A0, HERE), (A1, buffer), (A2, count), (A3, THERE)] {
            s.ctx.gpr[r] = sext(v);
        }
        let after = run("func_80095B68", libultra::func_80095B68, &s)?;
        let first = word(&s, HERE + 0x2C) & 0xFF;
        let at = buffer & 0xFFFF;
        let want = [0x0800_0000 | at, at << 16 | count << 1 & 0xFFFF, 0x0B00_0020, HERE + 8 & 0x1FFF_FFFF, 0x0E00_0000 | first << 16 | u32::from(half(&s, HERE + 2)), YONDER & 0x1FFF_FFFF];
        for (k, x) in (0..).zip(want) {
            prop_assert_eq!(word(&after, THERE + 4 * k), x, "{}", k);
        }
        prop_assert_eq!((after.ctx.gpr[V0], word(&after, HERE + 0x2C)), (sext(THERE + 0x18), 0));
    }

    /// Each controller is asked, and what each says is read.
    #[test]
    fn func_80096930(seed: u64, pads in prop_oneof![4 => 0u8..5, 1 => 0u8..12], command: u32) {
        const BLOCK: u32 = 0x8014_D720;
        let mut s = state(seed);
        s.randomise_memory(seed ^ 0x6930, BLOCK, 0x80);
        wb(&mut s, 0x8014_9CB1, pads);
        s.ctx.gpr[A0] = sext(command);
        let after = run("func_80096930", libultra::func_80096930, &s)?;
        prop_assert_eq!(byte(&after, 0x8014_9CB0), command as u8);
        let pads = u32::from(pads);
        for k in 0..pads {
            prop_assert_eq!([word(&after, BLOCK + 8 * k), word(&after, BLOCK + 8 * k + 4)], [0xFF01_0300 | command & 0xFF, u32::MAX]);
        }
        prop_assert_eq!(byte(&after, BLOCK + 8 * pads), 0xFE);
        prop_assert_eq!(word(&after, BLOCK + 0x3C), if pads < 8 { 1 } else { u32::MAX });
    }

    #[test]
    fn func_80096A00(seed: u64, pads in prop_oneof![4 => 0u8..5, 1 => 0u8..12], fine: u32) {
        const BLOCK: u32 = 0x8014_D720;
        let mut s = state(seed);
        s.randomise_memory(seed ^ 0x6A00, BLOCK, 0x80);
        s.randomise_memory(seed ^ 0x6A01, HERE, 0x40);
        s.randomise_memory(seed ^ 0x6A02, THERE, 4);
        wb(&mut s, 0x8014_9CB1, pads);
        for k in 0..u32::from(pads) {
            if fine >> k & 1 != 0 {
                let was = byte(&s, BLOCK + 8 * k + 2);
                wb(&mut s, BLOCK + 8 * k + 2, was & 0x3F);
            }
        }
        (s.ctx.gpr[A0], s.ctx.gpr[A1]) = (sext(THERE), sext(HERE));
        let after = run("func_80096A00", libultra::func_80096A00, &s)?;
        let mut there = 0u32;
        for k in 0..u32::from(pads) {
            let (at, own) = (BLOCK + 8 * k, HERE + 4 * k);
            let errors = byte(&s, at + 2) >> 6;
            prop_assert_eq!(byte(&after, own + 3), errors << 2);
            if errors == 0 {
                there |= 1 << k;
                prop_assert_eq!(half(&after, own), u16::from_be_bytes([byte(&s, at + 5), byte(&s, at + 4)]));
                prop_assert_eq!(byte(&after, own + 2), byte(&s, at + 6));
            } else {
                prop_assert_eq!(half(&after, own), half(&s, own));
            }
        }
        prop_assert_eq!(byte(&after, THERE), there as u8);
    }

    /// A message on a queue, and who waits for one.
    #[test]
    fn func_800958D4(seed: u64, there in prop::bool::weighted(0.9), size in 1u32..9, held in 0u32..10, first in 0u32..9, waits: bool, priorities in [0i32..200, 0i32..200], message: u32) {
        const QUEUE: u32 = HERE;
        const TAIL: u32 = 0x800A_7BB0;
        const RUNS: u32 = 0x800A_7BB8;
        const THREAD: [u32; 2] = [HERE + 0x100, HERE + 0x200];
        let mut s = state(seed);
        s.randomise_memory(seed ^ 0x58D4, THERE, 0x40);
        // The end of every list, and the list of those that may run: one.
        for (a, v) in [(TAIL, 0), (TAIL + 4, u32::MAX), (RUNS, THREAD[1]), (THREAD[1], TAIL), (THREAD[1] + 4, priorities[1] as u32), (THREAD[0], TAIL), (THREAD[0] + 4, priorities[0] as u32)] {
            wr(&mut s, a, v);
        }
        for (off, v) in [(0, if waits { THREAD[0] } else { TAIL }), (4, TAIL), (8, held), (0xC, first), (0x10, size), (0x14, THERE)] {
            wr(&mut s, QUEUE + off, v);
        }
        wr(&mut s, 0x8014_9D40, if there { QUEUE } else { 0 });
        wr(&mut s, 0x8014_9D44, message);
        let after = run("func_800958D4", libultra::func_800958D4, &s)?;
        if !there || held >= size {
            prop_assert_eq!([word(&after, QUEUE), word(&after, QUEUE + 8)], [word(&s, QUEUE), held]);
            return Ok(());
        }
        prop_assert_eq!([word(&after, QUEUE + 8), word(&after, THERE + 4 * ((first + held) % size))], [held + 1, message]);
        prop_assert_eq!(word(&after, QUEUE), TAIL);
        let ahead = usize::from(!(waits && priorities[0] > priorities[1]));
        prop_assert_eq!(word(&after, RUNS), THREAD[ahead]);
        prop_assert_eq!(word(&after, THREAD[ahead]), if waits { THREAD[1 - ahead] } else { TAIL });
    }

    #[test]
    fn func_80097DC0(seed: u64, first: u32, on: bool) {
        const HANDLE: u32 = 0x8014_D760;
        let mut s = state(seed);
        s.ctx.status_reg = 0x2000_FF00 | u32::from(on);
        s.randomise_memory(seed ^ 0x7DC0, HANDLE, 0x80);
        wr(&mut s, 0x800A_7B9C, first);
        let after = run("func_80097DC0", libultra::func_80097DC0, &s)?;
        prop_assert_eq!(after.ctx.gpr[V0], sext(HANDLE));
        prop_assert_eq!([0, 4, 8, 0xC, 0x10].map(|off| word(&after, HANDLE + off)), [first, 0x0203_0602, 0x0601_0000 | word(&s, HANDLE + 8) & 0xFFFF, 0xA500_0000, 0]);
        prop_assert!((0..0x18).all(|k| word(&after, HANDLE + 0x14 + 4 * k) == 0));
        prop_assert_eq!([word(&after, 0x800A_7B9C), word(&after, 0x8014_D7D4)], [HANDLE, HANDLE]);
        prop_assert_eq!(after.ctx.status_reg, s.ctx.status_reg);
    }
}
