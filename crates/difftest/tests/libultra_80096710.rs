//! libaudio's `alCopy` (`func_80096710`, by shape) and the event queue's
//! post and next (`func_8008FC3C`, `func_8008FD60`, by shape
//! `alEvtqPostEvent` and `alEvtqNextEvent`; game::libultra), the last two
//! inside `osSetIntMask(1)` ... `osSetIntMask(old)`. `osSetIntMask` is a
//! contract double here (difftest::hw); `alUnlink`, `alLink` and `alCopy`
//! run as C. Recompiled C vs Rust; the models replay the double's first
//! call and the list callees on a copy of the state in the same order with
//! the same arguments, adding the functions' own stores; whole RDRAM is
//! compared.

// Tests are named after the functions (func_8008FC3C), capitals included.
#![allow(non_snake_case)]

use difftest::rom::baserom;
use difftest::{compare, hw, State};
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

fn sext(v: u32) -> u64 {
    v as i32 as i64 as u64
}

const SP_AT: u32 = 0x803F_0000;

fn wr(s: &mut State, a: u32, v: u32) {
    s.rdram.mem().write_u32(a, v);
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

/// `__OSGlobalIntMask`, which the double reads.
const GLOBAL_INT_MASK: u32 = 0x800A_7B50;

/// The data segment as the ROM has it (`__OSGlobalIntMask` and the MI
/// command table the double reads), `__OSGlobalIntMask` replaced by `gim`
/// if given (the table stays the ROM's: the double refuses entries it
/// doesn't model).
fn load_data(s: &mut State, gim: Option<u32>) {
    let rom = baserom();
    let mut m = s.rdram.mem();
    for va in (0x8009_8000u32..0x800A_E8B0).step_by(4) {
        let o = (va - 0x8000_0400 + 0x1000) as usize;
        m.write_u32(va, u32::from_be_bytes(rom[o..o + 4].try_into().unwrap()));
    }
    if let Some(v) = gim {
        m.write_u32(GLOBAL_INT_MASK, v);
    }
}

fn state(seed: u64, status: u32, gim: Option<u32>) -> State {
    let mut s = State::new();
    s.randomise_registers(seed);
    s.ctx.gpr[SP] = sext(SP_AT);
    s.ctx.status_reg = status;
    load_data(&mut s, gim);
    s
}

fn call_c(w: &mut State, frame: u32, args: &[(usize, u64)], f: RecompFn) {
    for &(r, v) in args {
        w.ctx.gpr[r] = v;
    }
    w.ctx.gpr[SP] = sext(SP_AT - frame);
    w.run(f);
}

fn saves(w: &mut State, s: &State, frame: u32, regs: &[(u32, usize)]) {
    for &(off, r) in regs {
        wr(w, SP_AT - frame + off, s.ctx.gpr[r] as u32);
    }
}

/// The double's first call, as the ports make it (`a0 = 1`); its old mask.
fn mask_off(w: &mut State, frame: u32) -> u64 {
    call_c(w, frame, &[(A0, 1)], imports::func_80090500);
    w.ctx.gpr[V0]
}

fn status() -> BoxedStrategy<u32> {
    prop_oneof![Just(0x2000_FF01u32), Just(0x2000_0000u32), any::<u32>()].boxed()
}

fn gim() -> BoxedStrategy<Option<u32>> {
    prop_oneof![3 => Just(None), 1 => any::<u32>().prop_map(Some)].boxed()
}

// ---- alCopy ----

const BUF: u32 = 0x8035_0000;

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// Lengths of every residue mod 4, non-positive ones, overlaps either
    /// way; a destination 1 to 3 bytes above the source (the copy repeats
    /// a pattern, which shows the order of reads and writes within a step).
    #[test]
    fn func_80096710(seed: u64, d in 0u32..0x80, sr in 0u32..0x80, gap in prop::option::weighted(0.3, 1u32..4),
                     n in prop_oneof![-8i32..=0, 1i32..9, 0i32..0x80, Just(i32::MIN)]) {
        let d = gap.map_or(d, |g| sr + g);
        let mut s = State::new();
        s.randomise_registers(seed);
        s.ctx.gpr[SP] = sext(SP_AT);
        s.randomise_memory(seed ^ 0xA1C0, BUF, 0x200);
        let (src, dst) = (BUF + sr, BUF + d);
        (s.ctx.gpr[A0], s.ctx.gpr[A1], s.ctx.gpr[A2]) = (sext(src), sext(dst), sext(n as u32));
        let mut w = s.clone();
        {
            let mut m = w.rdram.mem();
            for k in 0..n.max(0) as u32 {
                let b = m.read_u8(src + k);
                m.write_u8(dst + k, b);
            }
        }
        let after = run("func_80096710", libultra::func_80096710, &s)?;
        same_memory(&after, &w)?;
        let k = n.max(0) as u32;
        prop_assert_eq!(after.ctx.gpr[V0], sext(src + k));
        prop_assert_eq!(after.ctx.gpr[V1], sext(dst + k));
    }
}

// ---- the event queue ----

const Q: u32 = 0x8030_0000;
const ITEMS: u32 = 0x8030_1000;
const FREE: u32 = 0x8030_2000;
const EVT: u32 = 0x8030_7000;

/// The queue at `Q`: free list `Q + 0` (`free` items of 0x20 bytes from
/// `FREE`), the allocation list `Q + 8` (items from `ITEMS` with the given
/// deltas at `+8`), both `{next, prev}` doubly linked, the last `next` 0.
/// The items' other words random.
fn put_queue(s: &mut State, seed: u64, deltas: &[u32], free: usize) {
    s.randomise_memory(seed ^ 0x17E5, ITEMS, 0x1000);
    s.randomise_memory(seed ^ 0xF5EE, FREE, 0x100);
    s.randomise_memory(seed ^ 0xE7E7, EVT - 0x40, 0x100);
    let link = |s: &mut State, head: u32, nodes: &[u32]| {
        wr(s, head, nodes.first().copied().unwrap_or(0));
        for (i, &n) in nodes.iter().enumerate() {
            wr(s, n, nodes.get(i + 1).copied().unwrap_or(0));
            wr(s, n + 4, if i == 0 { head } else { nodes[i - 1] });
        }
    };
    let alloc: Vec<u32> = (0..deltas.len() as u32).map(|i| ITEMS + 0x20 * i).collect();
    let freed: Vec<u32> = (0..free as u32).map(|i| FREE + 0x20 * i).collect();
    link(s, Q, &freed);
    wr(s, Q + 4, 0);
    link(s, Q + 8, &alloc);
    wr(s, Q + 0xC, 0);
    for (&d, &n) in deltas.iter().zip(&alloc) {
        wr(s, n + 8, d);
    }
}

/// Deltas: small positive (sums stay ordered, so ties can be placed) or
/// any (signed compares, wrapping subtractions).
fn deltas() -> BoxedStrategy<Vec<u32>> {
    prop_oneof![
        2 => prop::collection::vec(0u32..1000, 0..7),
        1 => prop::collection::vec(any::<u32>(), 0..7),
        1 => prop::collection::vec(prop_oneof![Just(0u32), Just(0x7FFF_FFFF), Just(0x8000_0000), Just(u32::MAX), 0u32..4], 0..7),
    ]
    .boxed()
}

/// How `delta` is chosen: any, `AL_EVTQ_END`, small, or (modes 1..3) the
/// sum of the first `k + 1` deltas plus -1, 0 or 1 (the walk's `<` meets
/// item `k` exactly at 0).
fn delta_mode() -> BoxedStrategy<(u8, u32, usize)> {
    prop_oneof![
        2 => (Just(0u8), any::<u32>(), Just(0usize)),
        1 => (Just(0u8), Just(0x7FFF_FFFFu32), Just(0usize)),
        1 => (Just(0u8), 0u32..2000, Just(0usize)),
        3 => (1u8..4, Just(0u32), 0usize..7),
    ]
    .boxed()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// Free lists empty or not, allocation lists empty to six long, deltas
    /// placed on ties with an item, `AL_EVTQ_END`; the event apart or over
    /// the free item it is copied into (overlapping copies).
    #[test]
    fn func_8008FC3C(seed: u64, st in status(), mi in 0u32..64, gm in gim(), ds in deltas(), free in 0usize..3,
                     (mode, any_d, k) in delta_mode(), hi: u32, evt_over in prop::option::weighted(0.2, 0u32..6)) {
        let _d = hw::install_int_mask(mi);
        let mut s = state(seed, st, gm);
        put_queue(&mut s, seed, &ds, free);
        let delta = if mode == 0 || ds.is_empty() {
            any_d
        } else {
            let k = k % ds.len();
            ds[..=k].iter().fold(0u32, |a, &d| a.wrapping_add(d)).wrapping_add(u32::from(mode)).wrapping_sub(2)
        };
        let evt = match evt_over {
            Some(j) => FREE + 4 * j,
            None => EVT,
        };
        // `delta` canonical or not: only its low word is spilled and used.
        (s.ctx.gpr[A0], s.ctx.gpr[A1], s.ctx.gpr[A2]) = (sext(Q), sext(evt), u64::from(hi) << 32 | u64::from(delta));
        let mut w = s.clone();
        let sp = SP_AT - 0x30;
        saves(&mut w, &s, 0x30, &[(0x14, RA), (0x30, A0), (0x34, A1), (0x38, A2)]);
        wr(&mut w, sp + 0x20, 0);
        let old = mask_off(&mut w, 0x30);
        let item = word(&w, Q);
        if item != 0 {
            wr(&mut w, sp + 0x1C, old as u32);
            wr(&mut w, sp + 0x2C, item);
            call_c(&mut w, 0x30, &[(A0, sext(item))], imports::func_80088020);
            call_c(&mut w, 0x30, &[(A0, sext(evt)), (A1, sext(item + 0xC)), (A2, 0x10)], imports::func_80096710);
            let end = delta == 0x7FFF_FFFF;
            if end {
                wr(&mut w, sp + 0x20, u32::MAX);
            }
            let (mut node, mut d) = (Q + 8, delta);
            loop {
                let next = word(&w, node);
                if next == 0 {
                    wr(&mut w, item + 8, if end { 0 } else { d });
                    call_c(&mut w, 0x30, &[(A0, sext(item)), (A1, sext(node))], imports::func_80088050);
                    break;
                }
                let nd = word(&w, next + 8);
                if (d as i32) < (nd as i32) {
                    wr(&mut w, item + 8, d);
                    let nd = word(&w, next + 8).wrapping_sub(d);
                    wr(&mut w, next + 8, nd);
                    call_c(&mut w, 0x30, &[(A0, sext(item)), (A1, sext(node))], imports::func_80088050);
                    break;
                }
                d = d.wrapping_sub(nd);
                node = next;
            }
        }
        let after = run("func_8008FC3C", libultra::func_8008FC3C, &s)?;
        same_memory(&after, &w)?;
    }

    /// Allocation lists empty or not; the event apart, or over the first
    /// item's delta (the delta is read after the copy and the link).
    #[test]
    fn func_8008FD60(seed: u64, st in status(), mi in 0u32..64, gm in gim(), ds in deltas(), free in 0usize..3,
                     evt_over in prop::option::weighted(0.2, 0u32..5)) {
        let _d = hw::install_int_mask(mi);
        let mut s = state(seed, st, gm);
        put_queue(&mut s, seed, &ds, free);
        let evt = match evt_over {
            Some(j) => ITEMS + 8 - 4 * j,
            None => EVT,
        };
        (s.ctx.gpr[A0], s.ctx.gpr[A1]) = (sext(Q), sext(evt));
        let mut w = s.clone();
        let sp = SP_AT - 0x30;
        saves(&mut w, &s, 0x30, &[(0x1C, RA), (0x30, A0), (0x18, S0), (0x34, A1)]);
        let old = mask_off(&mut w, 0x30);
        wr(&mut w, sp + 0x24, old as u32);
        let item = word(&w, Q + 8);
        let v1 = if item == 0 {
            w.rdram.mem().write_u16(evt, 0xFFFF);
            0
        } else {
            w.ctx.gpr[S0] = sext(item);
            call_c(&mut w, 0x30, &[(A0, sext(item))], imports::func_80088020);
            call_c(&mut w, 0x30, &[(A0, sext(item + 0xC)), (A1, sext(evt)), (A2, 0x10)], imports::func_80096710);
            call_c(&mut w, 0x30, &[(A0, sext(item)), (A1, sext(Q))], imports::func_80088050);
            word(&w, item + 8)
        };
        wr(&mut w, sp + 0x28, v1);
        let after = run("func_8008FD60", libultra::func_8008FD60, &s)?;
        same_memory(&after, &w)?;
        prop_assert_eq!(after.ctx.gpr[V0], sext(v1));
    }
}
