//! Pure libultra at 0x80092250..0x800963B4 (game::libultra), by shape:
//! `bcopy` and `bzero`, the Controller Pak's address and data CRCs, the
//! CP0 Status accessors `__osSetSR`/`__osGetSR`, `__osTimerServicesInit`,
//! `osGetThreadPri`, a global's getter, an epilogue on its own, the EEPROM
//! request packers and a filter's `setParam`. Recompiled C vs Rust; the
//! models state each function's stores (in order where they can alias)
//! and results, and whole RDRAM is compared.

// Tests are named after the functions (func_80092250), capitals included.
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

const BUF: u32 = 0x8035_0000;

// ---- bcopy, bzero ----

/// Lengths: 0, short (bytes only), around the 16- and 32-byte blocks,
/// longer.
fn len() -> BoxedStrategy<u32> {
    prop_oneof![1 => Just(0u32), 2 => 1u32..16, 2 => 16u32..72, 2 => 0u32..0x180].boxed()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// Every alignment pair, overlaps both ways (the backward copy when
    /// `dst` is inside the source), `dst` at the source's end, `src ==
    /// dst`, far apart. The result is
    /// `memmove`'s: forward blocks load before they store and never reach
    /// bytes still to be read when `dst < src`.
    #[test]
    fn func_80092250(seed: u64, so in 0u32..0x100, dd in 0u32..0x100, far: bool, same in prop::bool::weighted(0.05), n in len(),
                     near in prop::option::weighted(0.15, 0u32..4)) {
        let mut s = state(seed);
        s.randomise_memory(seed ^ 0xBC0, BUF, 0x800);
        let src = BUF + so;
        // `near`: `dst` at or just below the source's end (the overlap test's
        // boundary).
        let dst = match near {
            Some(k) => src + n.saturating_sub(k),
            None if same => src,
            None if far => BUF + 0x400 + dd,
            None => BUF + dd,
        };
        (s.ctx.gpr[A0], s.ctx.gpr[A1], s.ctx.gpr[A2]) = (sext(src), sext(dst), u64::from(n));
        let mut w = s.clone();
        {
            let mut m = w.rdram.mem();
            let mut bytes = vec![0u8; n as usize];
            m.read_bytes(src, &mut bytes);
            m.write_bytes(dst, &bytes);
        }
        let after = run("func_80092250", libultra::func_80092250, &s)?;
        same_memory(&after, &w)?;
        prop_assert_eq!(after.ctx.gpr[V0], sext(dst));
    }

    /// Every alignment, lengths around 12 (the byte loop's limit), the
    /// blocks, and negative.
    #[test]
    fn func_80092850(seed: u64, off in 0u32..8, n in prop_oneof![-4i32..=0, Just(i32::MIN), 1i32..16, 10i32..14, 0i32..0x120]) {
        let mut s = state(seed);
        s.randomise_memory(seed ^ 0xB2E, BUF, 0x200);
        let p = BUF + off;
        (s.ctx.gpr[A0], s.ctx.gpr[A1]) = (sext(p), sext(n as u32));
        let mut w = s.clone();
        {
            let mut m = w.rdram.mem();
            for k in 0..n.max(0) as u32 {
                m.write_u8(p + k, 0);
            }
        }
        let after = run("func_80092850", libultra::func_80092850, &s)?;
        same_memory(&after, &w)?;
    }
}

// ---- the Controller Pak CRCs ----

fn address_crc(addr: u32) -> u32 {
    let mut t = 0u32;
    let mut i = 0x400u32;
    while i != 0 {
        t <<= 1;
        if addr & i != 0 {
            if t & 0x20 != 0 {
                t ^= 0x14;
            } else {
                t += 1;
            }
        } else if t & 0x20 != 0 {
            t ^= 0x15;
        }
        i >>= 1;
    }
    for _ in 0..5 {
        t <<= 1;
        if t & 0x20 != 0 {
            t ^= 0x15;
        }
    }
    t & 0x1F
}

fn data_crc(data: &[u8]) -> u32 {
    let mut t = 0u32;
    for &b in data {
        let mut j = 0x80u8;
        while j != 0 {
            t = t.wrapping_shl(1);
            if b & j != 0 {
                if t & 0x100 != 0 {
                    t ^= 0x84;
                } else {
                    t = t.wrapping_add(1);
                }
            } else if t & 0x100 != 0 {
                t ^= 0x85;
            }
            j >>= 1;
        }
    }
    for _ in 0..8 {
        t = t.wrapping_shl(1);
        if t & 0x100 != 0 {
            t ^= 0x85;
        }
    }
    t & 0xFF
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// Any register (only the low 11 bits count; the whole register is
    /// spilled to the home slot), and every 11-bit address.
    #[test]
    fn func_80093A90(seed: u64, a in prop_oneof![(0u32..0x800).prop_map(u64::from), any::<u64>()]) {
        let mut s = state(seed);
        s.ctx.gpr[A0] = a;
        let mut w = s.clone();
        w.rdram.mem().write_u32(SP_AT, a as u32);
        let after = run("func_80093A90", libultra::func_80093A90, &s)?;
        same_memory(&after, &w)?;
        prop_assert_eq!(after.ctx.gpr[V0], u64::from(address_crc(a as u32 & 0xFFFF)));
    }

    /// Random blocks, all-zero and all-0xFF ones, a single bit.
    #[test]
    fn func_80093B60(seed: u64, off in 0u32..8, kind in 0u8..4, bit in 0u32..256) {
        let mut s = state(seed);
        s.randomise_memory(seed ^ 0xDC, BUF, 0x40);
        let p = BUF + off;
        {
            let mut m = s.rdram.mem();
            match kind {
                1 => m.write_bytes(p, &[0; 32]),
                2 => m.write_bytes(p, &[0xFF; 32]),
                3 => {
                    m.write_bytes(p, &[0; 32]);
                    m.write_u8(p + bit / 8, 0x80 >> (bit % 8));
                }
                _ => {}
            }
        }
        s.ctx.gpr[A0] = sext(p);
        let mut data = [0u8; 32];
        s.rdram.mem().read_bytes(p, &mut data);
        let after = run("func_80093B60", libultra::func_80093B60, &s)?;
        same_memory(&after, &s)?;
        prop_assert_eq!(after.ctx.gpr[V0], u64::from(data_crc(&data)));
    }
}

// ---- CP0 Status ----

const FR: u32 = 1 << 26;

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    /// Any value that leaves FR as it is (a change of FR traps).
    #[test]
    fn func_80093C00(seed: u64, st: u32, a0: u64) {
        let mut s = state(seed);
        s.ctx.status_reg = st;
        let a0 = a0 & !u64::from(FR) | u64::from(st & FR);
        s.ctx.gpr[A0] = a0;
        let after = run("func_80093C00", libultra::func_80093C00, &s)?;
        same_memory(&after, &s)?;
        prop_assert_eq!(after.ctx.status_reg, a0 as u32);
    }

    #[test]
    fn func_80093C10(seed: u64, st: u32) {
        let mut s = state(seed);
        s.ctx.status_reg = st;
        let after = run("func_80093C10", libultra::func_80093C10, &s)?;
        same_memory(&after, &s)?;
        prop_assert_eq!(after.ctx.gpr[V0], sext(st));
        prop_assert_eq!(after.ctx.status_reg, st);
    }
}

// ---- timers and threads ----

const TIMER_LIST: u32 = 0x800A_7FC0;
const TIME: u32 = 0x8014_C510;
const RUNNING: u32 = 0x800A_7BC0;

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    /// The list head apart, or over the time words it clears itself (its
    /// `+0x10..+0x1C` on `0x8014C510..0x8014C51C`, written after them).
    #[test]
    fn func_80093DB0(seed: u64, at in 0u32..16, over: bool) {
        let mut s = state(seed);
        s.randomise_memory(seed ^ 0x713, 0x8014_C500, 0x40);
        s.randomise_memory(seed ^ 0x714, BUF, 0x100);
        let t = if over { TIME - 0x10 } else { BUF + 8 * at };
        s.rdram.mem().write_u32(TIMER_LIST, t);
        let mut w = s.clone();
        {
            let mut m = w.rdram.mem();
            m.write_u32(TIME + 4, 0);
            m.write_u32(TIME, 0);
            m.write_u32(TIME + 8, 0);
            m.write_u32(TIME + 0xC, 0);
            let t = m.read_u32(TIMER_LIST);
            m.write_u32(t + 4, t);
            let t = m.read_u32(TIMER_LIST);
            let p = m.read_u32(t + 4);
            m.write_u32(t, p);
            let t = m.read_u32(TIMER_LIST);
            m.write_u32(t + 0x10, 0);
            m.write_u32(t + 0x14, 0);
            let t = m.read_u32(TIMER_LIST);
            let (v0, v1) = (m.read_u32(t + 0x10), m.read_u32(t + 0x14));
            m.write_u32(t + 8, v0);
            m.write_u32(t + 0xC, v1);
            let t = m.read_u32(TIMER_LIST);
            m.write_u32(t + 0x18, 0);
            let t = m.read_u32(TIMER_LIST);
            m.write_u32(t + 0x1C, 0);
        }
        let after = run("func_80093DB0", libultra::func_80093DB0, &s)?;
        same_memory(&after, &w)?;
    }

    /// `t` given, or 0 (the running thread's).
    #[test]
    fn func_800941B0(seed: u64, k in 0u32..8, zero: bool, prio: u32) {
        let mut s = state(seed);
        let t = BUF + 0x40 * k;
        s.randomise_memory(seed ^ 0x9A1, BUF, 0x200);
        {
            let mut m = s.rdram.mem();
            m.write_u32(t + 4, prio);
            m.write_u32(RUNNING, if zero { t } else { BUF + 0x400 });
        }
        s.ctx.gpr[A0] = if zero { 0 } else { sext(t) };
        let after = run("func_800941B0", libultra::func_800941B0, &s)?;
        same_memory(&after, &s)?;
        prop_assert_eq!(after.ctx.gpr[V0], sext(prio));
    }

    #[test]
    fn func_800941D0(seed: u64, v: u32) {
        let mut s = state(seed);
        s.rdram.mem().write_u32(0x800A_7F50, v);
        let after = run("func_800941D0", libultra::func_800941D0, &s)?;
        same_memory(&after, &s)?;
        prop_assert_eq!(after.ctx.gpr[V0], sext(v));
    }

    #[test]
    fn func_80094C70(seed: u64, at in 0u32..64) {
        let mut s = state(seed);
        let sp = 0x8034_0000 + 8 * at;
        s.randomise_memory(seed ^ 0xC70, 0x8034_0000, 0x400);
        s.ctx.gpr[SP] = sext(sp);
        let after = run("func_80094C70", libultra::func_80094C70, &s)?;
        same_memory(&after, &s)?;
        prop_assert_eq!(after.ctx.gpr[RA], sext(word(&s, sp + 0x1C)));
        prop_assert_eq!(after.ctx.gpr[SP], sext(sp + 0x48));
    }
}

// ---- EEPROM requests ----

const EEP: u32 = 0x8014_C530;

/// The request in the frame copied to `EEP + 4..+0x10`, the channel bytes
/// cleared, the status word and the end byte.
fn eep_model(w: &mut State, head: [u8; 4], data: Option<&[u8]>, a0: u64) {
    let sp = SP_AT - 0x18;
    let mut m = w.rdram.mem();
    m.write_u32(SP_AT, a0 as u32);
    m.write_u32(EEP + 0x3C, 1);
    m.write_bytes(sp + 8, &head);
    if let Some(d) = data {
        m.write_bytes(sp + 0xC, d);
    }
    m.write_bytes(EEP, &[0; 4]);
    let mut req = [0u8; 12];
    m.read_bytes(sp + 8, &mut req);
    m.write_bytes(EEP + 4, &req);
    m.write_u8(EEP + 0x10, 0xFE);
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    /// The data bytes are the frame's leftovers (random here).
    #[test]
    fn func_80094E44(seed: u64, a0: u64) {
        let mut s = state(seed);
        s.randomise_memory(seed ^ 0xEE9, SP_AT - 0x20, 0x40);
        s.randomise_memory(seed ^ 0xEEA, EEP, 0x40);
        s.ctx.gpr[A0] = a0;
        let mut w = s.clone();
        eep_model(&mut w, [2, 8, 4, a0 as u8], None, a0);
        let after = run("func_80094E44", libultra::func_80094E44, &s)?;
        same_memory(&after, &w)?;
    }

    #[test]
    fn func_80095048(seed: u64, a0: u64, off in 0u32..8) {
        let mut s = state(seed);
        s.randomise_memory(seed ^ 0xEE9, SP_AT - 0x20, 0x40);
        s.randomise_memory(seed ^ 0xEEA, EEP, 0x40);
        s.randomise_memory(seed ^ 0xEEB, BUF, 0x20);
        let buf = BUF + off;
        (s.ctx.gpr[A0], s.ctx.gpr[A1]) = (a0, sext(buf));
        let mut data = [0u8; 8];
        s.rdram.mem().read_bytes(buf, &mut data);
        let mut w = s.clone();
        eep_model(&mut w, [0xA, 1, 5, a0 as u8], Some(&data), a0);
        let after = run("func_80095048", libultra::func_80095048, &s)?;
        same_memory(&after, &w)?;
    }

    /// `id` 1, others, and 1 with a non-canonical high half (never equal).
    #[test]
    fn func_800963B4(seed: u64, id in prop_oneof![Just(1u64), 0u64..8, any::<u64>(), (1u64..).prop_map(|h| h << 32 | 1)], param: u64) {
        let mut s = state(seed);
        (s.ctx.gpr[A0], s.ctx.gpr[A1], s.ctx.gpr[A2]) = (sext(BUF), id, param);
        let mut w = s.clone();
        if id == 1 {
            w.rdram.mem().write_u32(BUF, param as u32);
        }
        let after = run("func_800963B4", libultra::func_800963B4, &s)?;
        same_memory(&after, &w)?;
        prop_assert_eq!(after.ctx.gpr[V0], 0);
    }
}
