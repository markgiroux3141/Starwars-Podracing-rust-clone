//! Depth-1 libultra/libaudio at 0x80088450..0x80097E60 (game::libultra),
//! by shape: the synthesizer's voice lists (`_freePVoice`,
//! `_collectPVoices`, `_allocPVoice`), `alBnkfNew`, the VI setters
//! (`osViSetMode`, `osViSwapBuffer`, `osViBlack`, `osViSetEvent`,
//! `osViSetSpecialFeatures`, `osViGetCurrentFramebuffer`),
//! `osSetEventMesg`, `osCreateThread`, the filters' constructors
//! (`alSaveNew`, `alMainBusNew`, `alAuxBusNew`, `alEnvmixerNew`),
//! `alEvtqNew`, `__osInsertTimer`, the global interrupt mask setters and
//! `lldiv`. Callees run as C (`__osDisableInt`/`__osRestoreInt` through the
//! CP0 Status hooks, the list links, `alFilterNew`, `alHeapDBAlloc`, the
//! 64-bit helpers, the bank patcher). Recompiled C vs Rust; the models
//! replay the callees with memory effects on a copy of the state in the
//! same order with the same arguments, adding the functions' own stores;
//! whole RDRAM and Status are compared.

// Tests are named after the functions (func_80088450), capitals included.
#![allow(non_snake_case)]

use difftest::{compare, State};
use game::imports;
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

fn sext(v: u32) -> u64 {
    v as i32 as i64 as u64
}

const SP_AT: u32 = 0x803F_0000;

fn wr(s: &mut State, a: u32, v: u32) {
    s.rdram.mem().write_u32(a, v);
}

fn wh(s: &mut State, a: u32, v: u16) {
    s.rdram.mem().write_u16(a, v);
}

fn same_memory(after: &State, want: &State) -> Result<(), TestCaseError> {
    let (a, w) = (after.rdram.as_words(), want.rdram.as_words());
    if a == w {
        return Ok(());
    }
    if let Some(i) = (0..a.len()).find(|&i| a[i] != w[i]) {
        return Err(TestCaseError::fail(format!("word {:#010X}: {:#010X}, model {:#010X}", 0x8000_0000 + 4 * i as u32, a[i], w[i])));
    }
    prop_assert_eq!(after.ctx.status_reg, want.ctx.status_reg);
    Ok(())
}

/// Status: IE set or clear, the boot value, any (FR is never written).
fn status() -> BoxedStrategy<u32> {
    prop_oneof![Just(0x2000_FF01u32), Just(0x2000_FF00u32), any::<u32>()].boxed()
}

fn state(seed: u64, st: u32) -> State {
    let mut s = State::new();
    s.randomise_registers(seed);
    s.ctx.gpr[SP] = sext(SP_AT);
    s.ctx.status_reg = st;
    s
}

fn call_c(w: &mut State, frame: u32, args: &[(usize, u64)], f: RecompFn) {
    for &(r, v) in args {
        w.ctx.gpr[r] = v;
    }
    w.ctx.gpr[SP] = sext(SP_AT - frame);
    w.run(f);
}

/// Spill registers of `s` (the input) into the frame `SP_AT - frame`.
fn saves(w: &mut State, s: &State, frame: u32, regs: &[(u32, usize)]) {
    for &(off, r) in regs {
        wr(w, SP_AT - frame + off, s.ctx.gpr[r] as u32);
    }
}

/// `{next, prev}` list from `head` through `nodes`, the last `next` 0.
fn link(s: &mut State, head: u32, nodes: &[u32]) {
    wr(s, head, nodes.first().copied().unwrap_or(0));
    for (i, &n) in nodes.iter().enumerate() {
        wr(s, n, nodes.get(i + 1).copied().unwrap_or(0));
        wr(s, n + 4, if i == 0 { head } else { nodes[i - 1] });
    }
}

const DRVR: u32 = 0x8030_0000;
const VOICES: u32 = 0x8030_1000;

fn voice(k: u32) -> u32 {
    VOICES + 0x100 * k
}

/// Up to three lists of voices from a pool of nine (disjoint).
fn lists() -> BoxedStrategy<(usize, usize, usize)> {
    (0usize..4, 0usize..4, 0usize..4).boxed()
}

fn put_lists(s: &mut State, seed: u64, (lame, free, alloc): (usize, usize, usize)) -> [Vec<u32>; 3] {
    s.randomise_memory(seed ^ 0x501CE, VOICES, 0x1000);
    s.randomise_memory(seed ^ 0xD5, DRVR, 0x40);
    let l: Vec<u32> = (0..lame as u32).map(voice).collect();
    let f: Vec<u32> = (lame as u32..(lame + free) as u32).map(voice).collect();
    let a: Vec<u32> = ((lame + free) as u32..(lame + free + alloc) as u32).map(voice).collect();
    link(s, DRVR + 0x14, &l);
    link(s, DRVR + 4, &f);
    link(s, DRVR + 0xC, &a);
    [l, f, a]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    /// `pv` first, inside or last on the allocation list; the lame list
    /// empty or not.
    #[test]
    fn func_80088450(seed: u64, st in status(), ls in lists(), pick in 0usize..4) {
        let mut s = state(seed, st);
        let [_, _, a] = put_lists(&mut s, seed, (ls.0, ls.1, ls.2.max(1)));
        let pv = a[pick % a.len()];
        (s.ctx.gpr[A0], s.ctx.gpr[A1]) = (sext(DRVR), sext(pv));
        let mut w = s.clone();
        saves(&mut w, &s, 0x18, &[(0x14, RA), (0x18, A0), (0x1C, A1)]);
        call_c(&mut w, 0x18, &[(A0, sext(pv))], imports::func_80088020);
        call_c(&mut w, 0x18, &[(A0, sext(pv)), (A1, sext(DRVR + 0x14))], imports::func_80088050);
        let after = run("func_80088450", libultra::func_80088450, &s)?;
        same_memory(&after, &w)?;
    }

    #[test]
    fn func_80088488(seed: u64, st in status(), ls in lists()) {
        let mut s = state(seed, st);
        put_lists(&mut s, seed, ls);
        s.ctx.gpr[A0] = sext(DRVR);
        let mut w = s.clone();
        saves(&mut w, &s, 0x28, &[(0x24, RA), (0x20, S2), (0x1C, S1), (0x18, S0)]);
        loop {
            let n = word(&w, DRVR + 0x14);
            if n == 0 {
                break;
            }
            call_c(&mut w, 0x28, &[(A0, sext(n))], imports::func_80088020);
            call_c(&mut w, 0x28, &[(A0, sext(n)), (A1, sext(DRVR + 4))], imports::func_80088050);
        }
        let after = run("func_80088488", libultra::func_80088488, &s)?;
        same_memory(&after, &w)?;
    }

    /// Lame list first, then the free list, else the steal walk: virtual
    /// voices' priorities around `pri` (ties: `<=`), offsets zero or not;
    /// `pri` the low halfword of `a2` (any high bits).
    #[test]
    fn func_8008FEB0(seed: u64, st in status(), ls in lists(), prios in prop::collection::vec(prop_oneof![-2i16..3, any::<i16>()], 9),
                     offs in prop::collection::vec(prop_oneof![Just(0u32), any::<u32>()], 9), pri in prop_oneof![-2i16..3, any::<i16>()], hi: u32) {
        let mut s = state(seed, st);
        let [l, f, a] = put_lists(&mut s, seed, ls);
        for k in 0..9u32 {
            let v = voice(k);
            let vv = 0x8030_2000 + 0x40 * k;
            wr(&mut s, v + 8, vv);
            wr(&mut s, v + 0xD8, offs[k as usize]);
            wh(&mut s, vv + 0x16, prios[k as usize] as u16);
        }
        let out = 0x8030_3000u32;
        let a2 = u64::from(hi) << 16 | u64::from(pri as u16);
        (s.ctx.gpr[A0], s.ctx.gpr[A1], s.ctx.gpr[A2]) = (sext(DRVR), sext(out), a2);
        let mut w = s.clone();
        saves(&mut w, &s, 0x28, &[(0x14, RA), (0x30, A2)]);
        let take = l.first().or(f.first()).copied();
        let v0 = match take {
            Some(v) => {
                wr(&mut w, out, v);
                wr(&mut w, SP_AT - 0x28 + 0x28, DRVR);
                wr(&mut w, SP_AT - 0x28 + 0x24, v);
                wr(&mut w, SP_AT - 0x28 + 0x1C, 0);
                call_c(&mut w, 0x28, &[(A0, sext(v))], imports::func_80088020);
                call_c(&mut w, 0x28, &[(A0, sext(v)), (A1, sext(DRVR + 0xC))], imports::func_80088050);
                0
            }
            None => {
                let mut p = pri;
                let mut stolen = 0;
                for &v in &a {
                    let vp = half(&w, word(&w, v + 8) + 0x16) as i16;
                    if vp <= p && word(&w, v + 0xD8) == 0 {
                        wr(&mut w, out, v);
                        p = vp;
                        stolen = 1;
                    }
                }
                stolen
            }
        };
        let after = run("func_8008FEB0", libultra::func_8008FEB0, &s)?;
        same_memory(&after, &w)?;
        prop_assert_eq!(after.ctx.gpr[V0], v0);
    }
}

// ---- alBnkfNew ----

const FILE: u32 = 0x8031_0000;

#[derive(Clone, Debug)]
struct BankFile {
    magic: u16,
    banks: Vec<u32>,
    bank_flags: Vec<u8>,
    insts: Vec<Vec<u32>>,
    percs: Vec<Option<u32>>,
    inst_flags: Vec<u8>,
}

/// Banks from a pool of two (shared offsets), each with up to three
/// instrument offsets from a pool of three and maybe a percussion one;
/// banks and instruments patched already or not (an unpatched instrument
/// has no sounds).
fn bank_file() -> BoxedStrategy<BankFile> {
    (
        prop_oneof![4 => Just(0x4231u16), 1 => any::<u16>()],
        prop::collection::vec(0u32..2, 0..4),
        prop::collection::vec(prop_oneof![3 => Just(0u8), 1 => any::<u8>()], 2),
        prop::collection::vec(prop::collection::vec(0u32..3, 0..4), 2),
        prop::collection::vec(prop::option::of(0u32..3), 2),
        prop::collection::vec(prop_oneof![1 => Just(0u8), 1 => any::<u8>()], 3),
    )
        .prop_map(|(magic, banks, bank_flags, insts, percs, inst_flags)| BankFile { magic, banks, bank_flags, insts, percs, inst_flags })
        .boxed()
}

fn bank_off(j: u32) -> u32 {
    0x100 + 0x80 * j
}

fn inst_off(j: u32) -> u32 {
    0x400 + 0x40 * j
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    #[test]
    fn func_80089384(seed: u64, b in bank_file(), table: u32) {
        let mut s = state(seed, 0x2000_FF01);
        s.randomise_memory(seed ^ 0xB4F, FILE, 0x800);
        wh(&mut s, FILE, b.magic);
        wh(&mut s, FILE + 2, b.banks.len() as u16);
        for (i, &j) in b.banks.iter().enumerate() {
            wr(&mut s, FILE + 4 + 4 * i as u32, bank_off(j));
        }
        for j in 0..2u32 {
            let bk = FILE + bank_off(j);
            let ins = &b.insts[j as usize];
            wh(&mut s, bk, ins.len() as u16);
            s.rdram.mem().write_u8(bk + 2, b.bank_flags[j as usize]);
            wr(&mut s, bk + 8, b.percs[j as usize].map_or(0, inst_off));
            for (k, &i) in ins.iter().enumerate() {
                wr(&mut s, bk + 0xC + 4 * k as u32, inst_off(i));
            }
        }
        for i in 0..3u32 {
            let it = FILE + inst_off(i);
            s.rdram.mem().write_u8(it + 3, b.inst_flags[i as usize]);
            wh(&mut s, it + 0xE, 0);
        }
        (s.ctx.gpr[A0], s.ctx.gpr[A1]) = (sext(FILE), sext(table));
        let mut w = s.clone();
        saves(&mut w, &s, 0x30, &[(0x2C, RA), (0x28, S4), (0x24, S3), (0x20, S2), (0x1C, S1), (0x18, S0)]);
        let patch = |w: &mut State, inst: u32| {
            call_c(w, 0x30, &[(A0, sext(inst)), (A1, sext(FILE)), (A3, sext(table))], imports::func_80089290);
        };
        if half(&w, FILE) == 0x4231 {
            let mut i = 0u32;
            while (i as i32) < i32::from(half(&w, FILE + 2) as i16) {
                let bk = word(&w, FILE + 4 + 4 * i).wrapping_add(FILE);
                wr(&mut w, FILE + 4 + 4 * i, bk);
                if bk != 0 && w.rdram.mem().read_u8(bk + 2) == 0 {
                    w.rdram.mem().write_u8(bk + 2, 1);
                    let p = word(&w, bk + 8);
                    if p != 0 {
                        wr(&mut w, bk + 8, p.wrapping_add(FILE));
                        patch(&mut w, p.wrapping_add(FILE));
                    }
                    let mut k = 0u32;
                    while (k as i32) < i32::from(half(&w, bk) as i16) {
                        let it = word(&w, bk + 0xC + 4 * k).wrapping_add(FILE);
                        wr(&mut w, bk + 0xC + 4 * k, it);
                        if it != 0 {
                            patch(&mut w, it);
                        }
                        k += 1;
                    }
                }
                i += 1;
            }
        }
        let after = run("func_80089384", libultra::func_80089384, &s)?;
        same_memory(&after, &w)?;
    }
}

// ---- VI ----

const VI_CURR: u32 = 0x800A_7F50;
const VI_NEXT: u32 = 0x800A_7F54;
const NEXT: u32 = 0x8032_0040;
const CURR: u32 = 0x8032_0100;
const MODE: u32 = 0x8032_0200;

/// `__osViNext` at `NEXT` and `__osViCurr` at `CURR`, random contents.
fn vi_state(seed: u64, st: u32) -> State {
    let mut s = state(seed, st);
    s.randomise_memory(seed ^ 0x71, 0x8032_0000, 0x300);
    wr(&mut s, VI_NEXT, NEXT);
    wr(&mut s, VI_CURR, CURR);
    s
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    /// The mode apart, or at `next - 4` (its control word is the state
    /// halfword just written: the re-read order shows).
    #[test]
    fn func_8008A2F0(seed: u64, st in status(), over: bool) {
        let mut s = vi_state(seed, st);
        let mode = if over { NEXT - 4 } else { MODE };
        s.ctx.gpr[A0] = sext(mode);
        let mut w = s.clone();
        saves(&mut w, &s, 0x28, &[(0x1C, RA), (0x28, A0), (0x18, S0)]);
        wr(&mut w, NEXT + 8, mode);
        wh(&mut w, NEXT, 1);
        let c = word(&w, word(&w, NEXT + 8) + 4);
        wr(&mut w, NEXT + 0xC, c);
        let after = run("func_8008A2F0", libultra::func_8008A2F0, &s)?;
        same_memory(&after, &w)?;
    }

    #[test]
    fn func_8008A360(seed: u64, st in status(), fb: u32) {
        let mut s = vi_state(seed, st);
        s.ctx.gpr[A0] = sext(fb);
        let mut w = s.clone();
        saves(&mut w, &s, 0x20, &[(0x14, RA), (0x20, A0)]);
        wr(&mut w, SP_AT - 0x20 + 0x1C, st & 1);
        wr(&mut w, NEXT + 4, fb);
        let h = half(&w, NEXT) | 0x10;
        wh(&mut w, NEXT, h);
        let after = run("func_8008A360", libultra::func_8008A360, &s)?;
        same_memory(&after, &w)?;
    }

    /// `active`'s low byte zero or not, any high bits.
    #[test]
    fn func_8008A3B0(seed: u64, st in status(), a0 in prop_oneof![Just(0u64), Just(1u64), any::<u64>(), any::<u64>().prop_map(|v| v & !0xFF)]) {
        let mut s = vi_state(seed, st);
        s.ctx.gpr[A0] = a0;
        let mut w = s.clone();
        saves(&mut w, &s, 0x28, &[(0x1C, RA), (0x28, A0), (0x18, S0)]);
        let h = if a0 & 0xFF != 0 { half(&w, NEXT) | 0x20 } else { half(&w, NEXT) & !0x20 };
        wh(&mut w, NEXT, h);
        let after = run("func_8008A3B0", libultra::func_8008A3B0, &s)?;
        same_memory(&after, &w)?;
    }

    #[test]
    fn func_8008C090(seed: u64, st in status(), mq: u32, msg: u32, count: u64) {
        let mut s = vi_state(seed, st);
        (s.ctx.gpr[A0], s.ctx.gpr[A1], s.ctx.gpr[A2]) = (sext(mq), sext(msg), count);
        let mut w = s.clone();
        saves(&mut w, &s, 0x28, &[(0x1C, RA), (0x28, A0), (0x2C, A1), (0x30, A2), (0x18, S0)]);
        wr(&mut w, NEXT + 0x10, mq);
        wr(&mut w, NEXT + 0x14, msg);
        wh(&mut w, NEXT + 2, count as u16);
        let after = run("func_8008C090", libultra::func_8008C090, &s)?;
        same_memory(&after, &w)?;
    }

    /// Every combination of the eight feature bits (set and clear pairs
    /// together too), any high bits.
    #[test]
    fn func_8008C390(seed: u64, st in status(), func in prop_oneof![0u64..0x100, any::<u64>()]) {
        let mut s = vi_state(seed, st);
        wr(&mut s, NEXT + 8, MODE);
        s.ctx.gpr[A0] = func;
        let mut w = s.clone();
        saves(&mut w, &s, 0x28, &[(0x1C, RA), (0x28, A0), (0x18, S0)]);
        let f = func as u32;
        let mut c = word(&w, NEXT + 0xC);
        if f & 1 != 0 { c |= 8; }
        if f & 2 != 0 { c &= !8; }
        if f & 4 != 0 { c |= 4; }
        if f & 8 != 0 { c &= !4; }
        if f & 0x10 != 0 { c |= 0x10; }
        if f & 0x20 != 0 { c &= !0x10; }
        if f & 0x40 != 0 { c |= 0x1_0000; c &= !0x300; }
        if f & 0x80 != 0 { c &= !0x1_0000; c |= word(&w, MODE + 4) & 0x300; }
        wr(&mut w, NEXT + 0xC, c);
        let h = half(&w, NEXT) | 8;
        wh(&mut w, NEXT, h);
        let after = run("func_8008C390", libultra::func_8008C390, &s)?;
        same_memory(&after, &w)?;
    }

    #[test]
    fn func_8008C770(seed: u64, st in status(), fb: u32) {
        let mut s = vi_state(seed, st);
        wr(&mut s, CURR + 4, fb);
        let mut w = s.clone();
        saves(&mut w, &s, 0x28, &[(0x1C, RA), (0x18, S0)]);
        wr(&mut w, SP_AT - 0x28 + 0x20, fb);
        let after = run("func_8008C770", libultra::func_8008C770, &s)?;
        same_memory(&after, &w)?;
        prop_assert_eq!(after.ctx.gpr[V0], sext(fb));
    }
}

// ---- threads, events, interrupt masks ----

const EVENT_TAB: u32 = 0x8014_9D00;
const ACTIVE_QUEUE: u32 = 0x800A_7BBC;
const GLOBAL_INT_MASK: u32 = 0x800A_7B50;
const T: u32 = 0x8033_0000;

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    #[test]
    fn func_8008AE30(seed: u64, st in status(), ev in 0u32..16, mq: u32, msg: u32) {
        let mut s = state(seed, st);
        (s.ctx.gpr[A0], s.ctx.gpr[A1], s.ctx.gpr[A2]) = (u64::from(ev), sext(mq), sext(msg));
        let mut w = s.clone();
        saves(&mut w, &s, 0x28, &[(0x1C, RA), (0x28, A0), (0x2C, A1), (0x30, A2), (0x18, S0)]);
        wr(&mut w, SP_AT - 0x28 + 0x20, EVENT_TAB + 8 * ev);
        wr(&mut w, EVENT_TAB + 8 * ev, mq);
        wr(&mut w, EVENT_TAB + 8 * ev + 4, msg);
        let after = run("func_8008AE30", libultra::func_8008AE30, &s)?;
        same_memory(&after, &w)?;
    }

    /// Stack pointers around the borrow (below 16, and negative words),
    /// arguments of either sign (sign-extended to 64 bits).
    #[test]
    fn func_8008B810(seed: u64, st in status(), id: u32, entry: u32, arg in prop_oneof![any::<u32>(), Just(0x8000_0000u32), Just(0x7FFF_FFFF)],
                     tsp in prop_oneof![0u32..32, any::<u32>(), 0x8000_0000u32..0x8000_0020], pri: u32, active: u32) {
        let mut s = state(seed, st);
        s.randomise_memory(seed ^ 0x7E, T, 0x140);
        wr(&mut s, ACTIVE_QUEUE, active);
        wr(&mut s, SP_AT + 0x10, tsp);
        wr(&mut s, SP_AT + 0x14, pri);
        (s.ctx.gpr[A0], s.ctx.gpr[A1], s.ctx.gpr[A2], s.ctx.gpr[A3]) = (sext(T), sext(id), sext(entry), sext(arg));
        let mut w = s.clone();
        saves(&mut w, &s, 0x28, &[(0x28, A0), (0x2C, A1), (0x1C, RA), (0x30, A2), (0x34, A3), (0x18, S0)]);
        let ssp = i64::from(tsp as i32) - 16;
        for (off, v) in [
            (0x14, id), (4, pri), (0, 0), (8, 0), (0x11C, entry),
            (0x38, (sext(arg) >> 32) as u32), (0x3C, arg),
            (0xF4, ssp as u32), (0xF0, (ssp >> 32) as u32),
            (0x100, u32::MAX), (0x104, 0x8008_D400),
            (0x118, 0xFF03), (0x128, 0x3F), (0x12C, 0x0100_0800), (0x18, 0),
        ] {
            wr(&mut w, T + off, v);
        }
        wr(&mut w, SP_AT - 0x28 + 0x20, 0x3F_FF01);
        wh(&mut w, T + 0x10, 1);
        wh(&mut w, T + 0x12, 0);
        wr(&mut w, T + 0xC, active);
        wr(&mut w, ACTIVE_QUEUE, T);
        let after = run("func_8008B810", libultra::func_8008B810, &s)?;
        same_memory(&after, &w)?;
    }

    /// Masks with bits 0 and 10 (kept) and others, any high bits.
    #[test]
    fn func_80097990(seed: u64, st in status(), mask in prop_oneof![any::<u64>(), Just(0x401u64), Just(u64::MAX)], gim: u32) {
        let mut s = state(seed, st);
        wr(&mut s, GLOBAL_INT_MASK, gim);
        s.ctx.gpr[A0] = mask;
        let mut w = s.clone();
        saves(&mut w, &s, 0x28, &[(0x1C, RA), (0x28, A0), (0x18, S0)]);
        wr(&mut w, GLOBAL_INT_MASK, gim & !(mask as u32 & !0x401));
        let after = run("func_80097990", libultra::func_80097990, &s)?;
        same_memory(&after, &w)?;
    }

    #[test]
    fn func_80097D20(seed: u64, st in status(), mask: u64, gim: u32) {
        let mut s = state(seed, st);
        wr(&mut s, GLOBAL_INT_MASK, gim);
        s.ctx.gpr[A0] = mask;
        let mut w = s.clone();
        saves(&mut w, &s, 0x28, &[(0x1C, RA), (0x28, A0), (0x18, S0)]);
        wr(&mut w, GLOBAL_INT_MASK, gim | mask as u32);
        let after = run("func_80097D20", libultra::func_80097D20, &s)?;
        same_memory(&after, &w)?;
    }
}

// ---- filters and the event queue ----

const FILT: u32 = 0x8034_0000;
const HEAP: u32 = 0x8034_1000;

/// `alFilterNew` as the constructors call it.
fn filter_new(w: &mut State, frame: u32, f: u32, h: u32, p: u32, ty: u32) {
    call_c(w, frame, &[(A0, sext(f)), (A1, sext(h)), (A2, sext(p)), (A3, u64::from(ty))], imports::func_80095AA0);
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    #[test]
    fn func_8008D510(seed: u64) {
        let mut s = state(seed, 0x2000_FF01);
        s.randomise_memory(seed ^ 0xF1, FILT, 0x60);
        s.ctx.gpr[A0] = sext(FILT);
        let mut w = s.clone();
        saves(&mut w, &s, 0x18, &[(0x14, RA), (0x18, A0)]);
        filter_new(&mut w, 0x18, FILT, 0x8008_FA94, 0x8008_FA60, 3);
        wr(&mut w, FILT + 0x14, 0);
        wr(&mut w, FILT + 0x18, 1);
        let after = run("func_8008D510", libultra::func_8008D510, &s)?;
        same_memory(&after, &w)?;
    }

    #[test]
    fn func_8008D554(seed: u64, src: u32, max: u64) {
        let mut s = state(seed, 0x2000_FF01);
        s.randomise_memory(seed ^ 0xF1, FILT, 0x60);
        (s.ctx.gpr[A0], s.ctx.gpr[A1], s.ctx.gpr[A2]) = (sext(FILT), sext(src), max);
        let mut w = s.clone();
        saves(&mut w, &s, 0x18, &[(0x1C, A1), (0x20, A2), (0x14, RA), (0x18, A0)]);
        filter_new(&mut w, 0x18, FILT, 0x8008_DD80, 0x8008_DD50, 7);
        wr(&mut w, FILT + 0x14, 0);
        wr(&mut w, FILT + 0x18, max as u32);
        wr(&mut w, FILT + 0x1C, src);
        let after = run("func_8008D554", libultra::func_8008D554, &s)?;
        same_memory(&after, &w)?;
    }

    #[test]
    fn func_8008D5A8(seed: u64, src: u32, max: u64) {
        let mut s = state(seed, 0x2000_FF01);
        s.randomise_memory(seed ^ 0xF1, FILT, 0x60);
        (s.ctx.gpr[A0], s.ctx.gpr[A1], s.ctx.gpr[A2]) = (sext(FILT), sext(src), max);
        let mut w = s.clone();
        saves(&mut w, &s, 0x18, &[(0x1C, A1), (0x20, A2), (0x14, RA), (0x18, A0)]);
        filter_new(&mut w, 0x18, FILT, 0x8008_F980, 0x8008_F950, 6);
        wr(&mut w, FILT + 0x14, 0);
        wr(&mut w, FILT + 0x18, max as u32);
        wr(&mut w, FILT + 0x1C, src);
        let after = run("func_8008D5A8", libultra::func_8008D5A8, &s)?;
        same_memory(&after, &w)?;
    }

    /// Heaps with room for the state or not (the pointer is then 0).
    #[test]
    fn func_8008D72C(seed: u64, used in 0u32..0x100, len in prop_oneof![Just(0x100u32), 0u32..0x100]) {
        let mut s = state(seed, 0x2000_FF01);
        s.randomise_memory(seed ^ 0xF1, FILT, 0x60);
        wr(&mut s, HEAP, 0x8034_2000);
        wr(&mut s, HEAP + 4, 0x8034_2000 + (used & !0xF));
        wr(&mut s, HEAP + 8, len);
        (s.ctx.gpr[A0], s.ctx.gpr[A1]) = (sext(FILT), sext(HEAP));
        let mut w = s.clone();
        saves(&mut w, &s, 0x20, &[(0x24, A1), (0x1C, RA), (0x20, A0)]);
        filter_new(&mut w, 0x20, FILT, 0x8008_F3FC, 0x8008_EE04, 4);
        wr(&mut w, SP_AT - 0x20 + 0x10, 0x50);
        call_c(&mut w, 0x20, &[(A0, 0), (A1, 0), (A2, sext(HEAP)), (A3, 1)], imports::func_80087FC0);
        let state_ptr = w.ctx.gpr[V0] as u32;
        let e = FILT;
        wr(&mut w, e + 0x14, state_ptr);
        wr(&mut w, e + 0x38, 1);
        wr(&mut w, e + 0x48, 0);
        for (off, v) in [(0x1A, 1u16), (0x28, 1), (0x2E, 1), (0x1C, 1), (0x1E, 1), (0x20, 0), (0x22, 0), (0x26, 1), (0x24, 0)] {
            wh(&mut w, e + off, v);
        }
        wr(&mut w, e + 0x30, 0);
        wr(&mut w, e + 0x34, 0);
        wh(&mut w, e + 0x18, 0);
        wr(&mut w, e + 0x3C, 0);
        wr(&mut w, e + 0x40, 0);
        wr(&mut w, e + 0x44, 0);
        let after = run("func_8008D72C", libultra::func_8008D72C, &s)?;
        same_memory(&after, &w)?;
    }

    /// Item counts 0..6 and negative.
    #[test]
    fn func_8008FDEC(seed: u64, n in prop_oneof![0i32..7, Just(-1i32), Just(i32::MIN)]) {
        let mut s = state(seed, 0x2000_FF01);
        s.randomise_memory(seed ^ 0xE7, FILT, 0x200);
        let items = FILT + 0x40;
        (s.ctx.gpr[A0], s.ctx.gpr[A1], s.ctx.gpr[A2]) = (sext(FILT), sext(items), sext(n as u32));
        let mut w = s.clone();
        saves(&mut w, &s, 0x28, &[(0x20, S3), (0x1C, S2), (0x14, S0), (0x24, RA), (0x18, S1)]);
        for off in [0x10, 8, 0xC, 0, 4] {
            wr(&mut w, FILT + off, 0);
        }
        for k in 0..n.max(0) as u32 {
            call_c(&mut w, 0x28, &[(A0, sext(items + 0x1C * k)), (A1, sext(FILT))], imports::func_80088050);
        }
        let after = run("func_8008FDEC", libultra::func_8008FDEC, &s)?;
        same_memory(&after, &w)?;
    }
}

// ---- __osInsertTimer ----

const TIMER_LIST: u32 = 0x800A_7FC0;
const HEAD: u32 = 0x8035_0000;
const TIMERS: u32 = 0x8035_0100;
const NEW: u32 = 0x8035_0800;

/// Values: small, with equal high words, any.
fn value() -> BoxedStrategy<u64> {
    prop_oneof![0u64..100, (0u64..3, any::<u32>()).prop_map(|(h, l)| h << 32 | u64::from(l)), any::<u64>()].boxed()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// Lists of up to five timers; `t`'s value any, or (modes 1..3) the
    /// sum of the first `k + 1` values minus 1, plus 0 or 1 (`>` meets the
    /// timer `k` exactly at 0).
    #[test]
    fn func_80094028(seed: u64, st in status(), vals in prop::collection::vec(value(), 0..6), tv in value(), mode in 0u8..4, k in 0usize..6) {
        let mut s = state(seed, st);
        s.randomise_memory(seed ^ 0x71E, HEAD, 0x900);
        let nodes: Vec<u32> = (0..vals.len() as u32).map(|i| TIMERS + 0x40 * i).collect();
        wr(&mut s, TIMER_LIST, HEAD);
        // Circular: head -> nodes -> head.
        let ring: Vec<u32> = std::iter::once(HEAD).chain(nodes.iter().copied()).collect();
        for (i, &n) in ring.iter().enumerate() {
            wr(&mut s, n, ring[(i + 1) % ring.len()]);
            wr(&mut s, n + 4, ring[(i + ring.len() - 1) % ring.len()]);
        }
        for (&n, &v) in nodes.iter().zip(&vals) {
            s.rdram.mem().write_u64(n + 0x10, v);
        }
        let tv = if mode == 0 || vals.is_empty() {
            tv
        } else {
            let k = k % vals.len();
            vals[..=k].iter().fold(0u64, |a, &v| a.wrapping_add(v)).wrapping_add(u64::from(mode)).wrapping_sub(2)
        };
        s.rdram.mem().write_u64(NEW + 0x10, tv);
        s.ctx.gpr[A0] = sext(NEW);
        let mut w = s.clone();
        let sp = SP_AT - 0x38;
        saves(&mut w, &s, 0x38, &[(0x14, RA), (0x38, A0)]);
        wr(&mut w, sp + 0x24, st & 1);
        let mut node = word(&w, HEAD);
        let mut tim = tv;
        wr(&mut w, sp + 0x34, node);
        w.rdram.mem().write_u64(sp + 0x28, tim);
        while node != HEAD && tim > w.rdram.mem().read_u64(node + 0x10) {
            wr(&mut w, sp + 0x20, sp + 0x28);
            tim = tim.wrapping_sub(w.rdram.mem().read_u64(node + 0x10));
            w.rdram.mem().write_u64(sp + 0x28, tim);
            node = word(&w, node);
            wr(&mut w, sp + 0x34, node);
        }
        w.rdram.mem().write_u64(NEW + 0x10, tim);
        if node != HEAD {
            wr(&mut w, sp + 0x1C, node + 0x10);
            let v = w.rdram.mem().read_u64(node + 0x10).wrapping_sub(tim);
            w.rdram.mem().write_u64(node + 0x10, v);
        }
        wr(&mut w, NEW, node);
        let prev = word(&w, node + 4);
        wr(&mut w, NEW + 4, prev);
        wr(&mut w, prev, NEW);
        wr(&mut w, node + 4, NEW);
        let after = run("func_80094028", libultra::func_80094028, &s)?;
        same_memory(&after, &w)?;
        prop_assert_eq!(after.ctx.gpr[V0], sext((tim >> 32) as u32));
        prop_assert_eq!(after.ctx.gpr[V1], sext(tim as u32));
    }
}

// ---- lldiv ----

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// Signs of either kind (the adjustment when `quot < 0` and `rem > 0`),
    /// exact divisions, remainders with a zero high word.
    #[test]
    fn func_80097E60(seed: u64, num in prop_oneof![any::<i64>(), -1000i64..1000, Just(i64::MIN), Just(i64::MAX)],
                     den in prop_oneof![any::<i64>(), -20i64..20, (0u64..4).prop_map(|h| (h << 32 | 7) as i64)]) {
        prop_assume!(den != 0 && !(num == i64::MIN && den == -1));
        let mut s = state(seed, 0x2000_FF01);
        let ret = 0x8036_0000u32;
        s.randomise_memory(seed ^ 0x1D1, ret, 0x10);
        wr(&mut s, SP_AT + 0x10, (den >> 32) as u32);
        wr(&mut s, SP_AT + 0x14, den as u32);
        (s.ctx.gpr[A0], s.ctx.gpr[A2], s.ctx.gpr[A3]) = (sext(ret), sext((num >> 32) as u32), sext(num as u32));
        let mut w = s.clone();
        let sp = SP_AT - 0x30;
        saves(&mut w, &s, 0x30, &[(0x30, A0), (0x14, RA), (0x38, A2), (0x3C, A3)]);
        let (dh, dl) = (sext(word(&w, SP_AT + 0x10)), sext(word(&w, SP_AT + 0x14)));
        call_c(&mut w, 0x30, &[(A0, s.ctx.gpr[A2]), (A1, s.ctx.gpr[A3]), (A2, dh), (A3, dl)], imports::func_8008ABEC);
        let (qh, ql) = (w.ctx.gpr[V0], w.ctx.gpr[V1]);
        wr(&mut w, sp + 0x20, qh as u32);
        wr(&mut w, sp + 0x24, ql as u32);
        call_c(&mut w, 0x30, &[(A0, dh), (A1, dl), (A2, qh), (A3, ql)], imports::func_8008AC48);
        let prod = (w.ctx.gpr[V0] << 32) | (w.ctx.gpr[V1] & 0xFFFF_FFFF);
        let mut quot = (qh << 32 | (ql & 0xFFFF_FFFF)) as i64;
        let mut rem = num.wrapping_sub(prod as i64);
        w.rdram.mem().write_u64(sp + 0x28, rem as u64);
        if quot < 0 && rem > 0 {
            quot = quot.wrapping_add(1);
            rem = rem.wrapping_sub(den);
            w.rdram.mem().write_u64(sp + 0x20, quot as u64);
            w.rdram.mem().write_u64(sp + 0x28, rem as u64);
        }
        w.rdram.mem().write_u64(ret, quot as u64);
        w.rdram.mem().write_u64(ret + 8, rem as u64);
        let after = run("func_80097E60", libultra::func_80097E60, &s)?;
        same_memory(&after, &w)?;
        prop_assert_eq!(after.ctx.gpr[V0], sext(ret));
        // The callee's own answer, checked against Rust's i64 division.
        let q0 = num.wrapping_div(den);
        let (q, r) = if q0 < 0 && num.wrapping_sub(den.wrapping_mul(q0)) > 0 {
            (q0 + 1, num.wrapping_sub(den.wrapping_mul(q0)).wrapping_sub(den))
        } else {
            (q0, num.wrapping_sub(den.wrapping_mul(q0)))
        };
        prop_assert_eq!((quot, rem), (q, r));
    }
}
