//! Pure libultra/libaudio at 0x8008D22C..0x80090B24 (game::libultra), by
//! shape: the thread queue's insert and pop (`__osEnqueueThread`,
//! `__osPopThread`), a word cleared (`alSynDelete`, a guess), the buses'
//! and the save filter's parameter setters, and the Controller Pak's
//! one-channel request and reply (`__osPfsRequestOneChannel`,
//! `__osPfsGetOneChannelData`) and checksums (`__osSumcalc`,
//! `__osIdCheckSum`). Recompiled C vs Rust; the models follow each
//! function's loads and stores in order on a copy of the state, and whole
//! RDRAM is compared.

// Tests are named after the functions (func_8008D22C), capitals included.
#![allow(non_snake_case)]

use difftest::{compare, State};
use game::libultra;
use game::recomp::{reg::*, RecompFn};
use proptest::prelude::*;

fn run(name: &str, port: RecompFn, s: &State) -> Result<State, TestCaseError> {
    compare(name, port, s).map_err(|d| TestCaseError::fail(d.to_string()))
}

fn sext(v: u32) -> u64 {
    v as i32 as i64 as u64
}

const SP_AT: u32 = 0x803F_0000;

fn state(seed: u64) -> State {
    let mut s = State::new();
    s.randomise_registers(seed);
    s.ctx.gpr[SP] = sext(SP_AT);
    s
}

fn same_memory(after: &State, want: &State) -> Result<(), TestCaseError> {
    let (a, w) = (after.rdram.as_words(), want.rdram.as_words());
    if a == w {
        return Ok(());
    }
    if let Some(i) = (0..a.len()).find(|&i| a[i] != w[i]) {
        return Err(TestCaseError::fail(format!("word {:#010X}: {:#010X}, model {:#010X}", 0x8000_0000 + 4 * i as u32, a[i], w[i])));
    }
    Ok(())
}

/// A register value equal to `v` in its low word, canonical or (with
/// `hi` nonzero) not: whole-register compares see the difference.
fn reg(v: u32, hi: u32) -> u64 {
    if hi == 0 {
        sext(v)
    } else {
        u64::from(hi) << 32 | u64::from(v)
    }
}

// ---- the thread queue ----

const QUEUE: u32 = 0x8036_0000;
const THREADS: u32 = 0x8036_1000;
const TAIL: u32 = 0x8036_2000;
const T: u32 = 0x8036_3000;

/// Priorities from a small set (ties with `t`), either sign, and any.
fn prio() -> BoxedStrategy<i32> {
    prop_oneof![3 => -2i32..4, 1 => any::<i32>()].boxed()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// Lists of up to six threads (priorities in any order, ties with
    /// `t`) ending at a tail of the lowest priority, as libultra's
    /// `__osThreadTail` (-1) ends them; `t`'s priority above the tail's.
    #[test]
    fn func_8008D22C(seed: u64, ps in prop::collection::vec(prio(), 0..7), tp in prio(), tail in prop_oneof![Just(-1i32), Just(i32::MIN)]) {
        prop_assume!(tp > tail);
        let mut s = state(seed);
        s.randomise_memory(seed ^ 0x7EAD, THREADS, 0x200);
        s.randomise_memory(seed ^ 0x7A11, TAIL, 0x10);
        s.randomise_memory(seed ^ 0x7777, T, 0x10);
        let list: Vec<u32> = (0..ps.len() as u32).map(|i| THREADS + 0x40 * i).collect();
        {
            let mut m = s.rdram.mem();
            m.write_u32(QUEUE, list.first().copied().unwrap_or(TAIL));
            for (i, (&n, &p)) in list.iter().zip(&ps).enumerate() {
                m.write_u32(n, list.get(i + 1).copied().unwrap_or(TAIL));
                m.write_u32(n + 4, p as u32);
            }
            m.write_u32(TAIL, 0);
            m.write_u32(TAIL + 4, tail as u32);
            m.write_u32(T + 4, tp as u32);
        }
        (s.ctx.gpr[A0], s.ctx.gpr[A1]) = (sext(QUEUE), sext(T));
        let mut w = s.clone();
        {
            let mut m = w.rdram.mem();
            let mut pred = QUEUE;
            let mut succ = m.read_u32(pred);
            while (m.read_u32(succ + 4) as i32) >= tp {
                pred = succ;
                succ = m.read_u32(succ);
            }
            let next = m.read_u32(pred);
            m.write_u32(T, next);
            m.write_u32(pred, T);
            m.write_u32(T + 8, QUEUE);
        }
        let after = run("func_8008D22C", libultra::func_8008D22C, &s)?;
        same_memory(&after, &w)?;
    }

    #[test]
    fn func_8008D274(seed: u64, first in 0u32..16, next: u32) {
        let mut s = state(seed);
        let n = THREADS + 0x40 * first;
        {
            let mut m = s.rdram.mem();
            m.write_u32(QUEUE, n);
            m.write_u32(n, next);
        }
        s.ctx.gpr[A0] = sext(QUEUE);
        let mut w = s.clone();
        w.rdram.mem().write_u32(QUEUE, next);
        let after = run("func_8008D274", libultra::func_8008D274, &s)?;
        same_memory(&after, &w)?;
        prop_assert_eq!(after.ctx.gpr[V0], sext(n));
    }

    #[test]
    fn func_8008D410(seed: u64, k in 0u32..64) {
        let mut s = state(seed);
        let p = THREADS + 4 * k;
        s.ctx.gpr[A0] = sext(p);
        let mut w = s.clone();
        w.rdram.mem().write_u32(p, 0);
        let after = run("func_8008D410", libultra::func_8008D410, &s)?;
        same_memory(&after, &w)?;
    }
}

// ---- parameter setters ----

const BUS: u32 = 0x8037_0000;
const SOURCES: u32 = 0x8037_1000;

/// `id`: the one that acts (`hit`), its neighbours, any, or `hit` with a
/// non-canonical high half (never equal).
fn param_id(hit: u32) -> BoxedStrategy<u64> {
    prop_oneof![
        3 => Just(u64::from(hit)),
        2 => (0u32..8).prop_map(u64::from),
        1 => any::<u32>().prop_map(sext),
        1 => (1u32..).prop_map(move |h| reg(hit, h)),
    ]
    .boxed()
}

/// Both bus setters: the count small or any, the array apart or placed
/// so the store lands on the count itself (re-read before the increment).
fn bus_case(f: RecompFn, name: &str, seed: u64, id: u64, count: u32, over: bool, param: u64) -> Result<(), TestCaseError> {
    let mut s = state(seed);
    s.randomise_memory(seed ^ 0xB005, BUS, 0x40);
    let arr = if over { (BUS + 0x14).wrapping_sub(count.wrapping_mul(4)) } else { SOURCES };
    {
        let mut m = s.rdram.mem();
        m.write_u32(BUS + 0x14, count);
        m.write_u32(BUS + 0x1C, arr);
    }
    (s.ctx.gpr[A0], s.ctx.gpr[A1], s.ctx.gpr[A2]) = (sext(BUS), id, param);
    let mut w = s.clone();
    if id == 2 {
        let mut m = w.rdram.mem();
        m.write_u32(arr.wrapping_add(count.wrapping_mul(4)), param as u32);
        let c = m.read_u32(BUS + 0x14).wrapping_add(1);
        m.write_u32(BUS + 0x14, c);
    }
    let after = run(name, f, &s)?;
    same_memory(&after, &w)?;
    prop_assert_eq!(after.ctx.gpr[V0], 0);
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    #[test]
    fn func_8008DD50(seed: u64, id in param_id(2), count in prop_oneof![0u32..16, Just(u32::MAX)], over in prop::bool::weighted(0.2), param: u64) {
        bus_case(libultra::func_8008DD50, "func_8008DD50", seed, id, count, over && count < 16, param)?;
    }

    #[test]
    fn func_8008F950(seed: u64, id in param_id(2), count in prop_oneof![0u32..16, Just(u32::MAX)], over in prop::bool::weighted(0.2), param: u64) {
        bus_case(libultra::func_8008F950, "func_8008F950", seed, id, count, over && count < 16, param)?;
    }

    /// `id` 1, 6, others, and 1 or 6 with a non-canonical high half.
    #[test]
    fn func_8008FA60(seed: u64, id in prop_oneof![param_id(1), param_id(6)], param: u64) {
        let mut s = state(seed);
        s.ctx.gpr[A0] = sext(BUS);
        (s.ctx.gpr[A1], s.ctx.gpr[A2]) = (id, param);
        let mut w = s.clone();
        match id {
            1 => w.rdram.mem().write_u32(BUS, param as u32),
            6 => w.rdram.mem().write_u32(BUS + 0x14, param as u32),
            _ => {}
        }
        let after = run("func_8008FA60", libultra::func_8008FA60, &s)?;
        same_memory(&after, &w)?;
        prop_assert_eq!(after.ctx.gpr[V0], 0);
    }
}

// ---- the Controller Pak's one-channel request and reply ----

/// `__osPfsPifRam` and `__osContLastCmd`, the addresses the code uses.
const PFS_PIF: u32 = 0x8014_D720;
const LAST_CMD: u32 = 0x8014_9CB0;

/// Channels: none (non-positive), each residue mod 4 alone (the
/// single-byte loop only, or with the 4-byte loop), past the 0x3C bytes
/// of the buffer (over its status word).
fn channel() -> BoxedStrategy<i32> {
    prop_oneof![1 => -4i32..=0, 1 => Just(i32::MIN), 3 => 1i32..9, 2 => 0i32..64].boxed()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    #[test]
    fn func_8009094C(seed: u64, ch in channel()) {
        let mut s = state(seed);
        s.randomise_memory(seed ^ 0x9F5, PFS_PIF, 0x80);
        s.ctx.gpr[A0] = sext(ch as u32);
        let mut w = s.clone();
        {
            let mut m = w.rdram.mem();
            m.write_u8(LAST_CMD, 0);
            m.write_u32(PFS_PIF + 0x3C, 1);
            let sp = SP_AT - 0x18;
            let rec = [1u8, 3, 0, 0xFF, 0xFF, 0xFF];
            m.write_bytes(sp + 0xC, &rec);
            let n = ch.max(0) as u32;
            for k in 0..n {
                m.write_u8(PFS_PIF + k, 0);
            }
            m.write_bytes(PFS_PIF + n, &rec);
            m.write_u8(PFS_PIF + n + 6, 0xFE);
        }
        let after = run("func_8009094C", libultra::func_8009094C, &s)?;
        same_memory(&after, &w)?;
    }

    /// Replies with every errno (and other `rxsize` bits) at every
    /// alignment; `data` 2-aligned.
    #[test]
    fn func_80090A0C(seed: u64, ch in channel(), rx in prop_oneof![(0u8..0x40, 0u8..4).prop_map(|(l, h)| l | h << 6), any::<u8>()], d in 0u32..8) {
        let mut s = state(seed);
        s.randomise_memory(seed ^ 0xA0C, PFS_PIF, 0x80);
        let n = ch.max(0) as u32;
        s.rdram.mem().write_u8(PFS_PIF + n + 1, rx);
        let data = 0x8037_2000 + 2 * d;
        (s.ctx.gpr[A0], s.ctx.gpr[A1]) = (sext(ch as u32), sext(data));
        let mut w = s.clone();
        {
            let mut m = w.rdram.mem();
            let mut r = [0u8; 6];
            m.read_bytes(PFS_PIF + n, &mut r);
            m.write_bytes(SP_AT - 0x18 + 0xC, &r);
            let errno = (r[1] & 0xC0) >> 4;
            m.write_u8(data + 3, errno);
            if errno == 0 {
                m.write_u16(data, u16::from(r[4]) << 8 | u16::from(r[3]));
                m.write_u8(data + 2, r[5]);
            }
        }
        let after = run("func_80090A0C", libultra::func_80090A0C, &s)?;
        same_memory(&after, &w)?;
    }
}

// ---- checksums ----

const BUF: u32 = 0x8035_0000;

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// Lengths of every residue mod 4 and non-positive ones; bytes of all
    /// 0xFF too (the sum past 16 bits is masked).
    #[test]
    fn func_80090AB0(seed: u64, off in 0u32..8, n in prop_oneof![-4i32..=0, Just(i32::MIN), 1i32..9, 0i32..0x400], ones: bool) {
        let mut s = state(seed);
        s.randomise_memory(seed ^ 0x5C, BUF, 0x420);
        if ones {
            s.rdram.mem().write_bytes(BUF, &[0xFF; 0x408]);
        }
        let p = BUF + off;
        (s.ctx.gpr[A0], s.ctx.gpr[A1]) = (sext(p), sext(n as u32));
        let mut sum = 0u32;
        {
            let m = s.rdram.mem();
            for k in 0..n.max(0) as u32 {
                sum = sum.wrapping_add(u32::from(m.read_u8(p + k)));
            }
        }
        let after = run("func_80090AB0", libultra::func_80090AB0, &s)?;
        same_memory(&after, &s)?;
        prop_assert_eq!(after.ctx.gpr[V0], u64::from(sum & 0xFFFF));
    }

    /// The sums apart, the same halfword (each re-read sees the other's
    /// store), or inside the data (read after the stores).
    #[test]
    fn func_80090B24(seed: u64, k in 0u32..4, cs in prop_oneof![Just(None), (0u32..16).prop_map(Some)], ics in prop_oneof![Just(None), (0u32..16).prop_map(Some)],
                     same in prop::bool::weighted(0.2)) {
        let mut s = state(seed);
        s.randomise_memory(seed ^ 0x1D, BUF, 0x80);
        let p = BUF + 2 * k;
        let at = |o: Option<u32>, apart: u32| o.map_or(apart, |j| p + 2 * j);
        let csum = at(cs, BUF + 0x40);
        let icsum = if same { csum } else { at(ics, BUF + 0x44) };
        (s.ctx.gpr[A0], s.ctx.gpr[A1], s.ctx.gpr[A2]) = (sext(p), sext(csum), sext(icsum));
        let mut w = s.clone();
        {
            let mut m = w.rdram.mem();
            m.write_u16(icsum, 0);
            m.write_u16(csum, 0);
            for i in 0..14 {
                let d = m.read_u16(p + 2 * i);
                let c = if i == 0 { 0 } else { m.read_u16(csum) };
                m.write_u16(csum, c.wrapping_add(d));
                let ic = m.read_u16(icsum);
                m.write_u16(icsum, ic.wrapping_add(!d));
            }
        }
        let after = run("func_80090B24", libultra::func_80090B24, &s)?;
        same_memory(&after, &w)?;
        prop_assert_eq!(after.ctx.gpr[V0], 0);
    }
}
