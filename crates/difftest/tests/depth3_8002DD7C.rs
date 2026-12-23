//! Depth 3 at 0x8002DD7C..0x80035598 (game::misc, channels, render): five
//! random tracks, the graphics queue's start, a pause sound, a queue poll,
//! a channel switched on or off, a channel stopped twice, and render
//! features switched on and back. Recompiled C vs Rust with the callees as
//! C (osRecvMesg as the difftest::mq double, osGetCount as the hw double).
//! The models replay the callees' C on a copy of the state in the same
//! order with the same arguments (and the s registers and callee-saved
//! FPRs the port holds), adding the functions' own loads and stores; whole
//! RDRAM (and `v0` where there is a result) is compared.

// Tests are named after the functions (func_8002DD7C), capitals included.
#![allow(non_snake_case)]

use difftest::rom::baserom;
use difftest::{compare, hw, mq, State};
use game::imports;
use game::recomp::{reg::*, RecompFn};
use game::render::DL2_HEAD;
use game::{channels, misc, render};
use proptest::prelude::*;

fn run(name: &str, port: RecompFn, s: &State) -> Result<State, TestCaseError> {
    compare(name, port, s).map_err(|d| TestCaseError::fail(d.to_string()))
}

fn word(s: &State, a: u32) -> u32 {
    s.rdram.as_words()[((a - 0x8000_0000) / 4) as usize]
}

fn byte(s: &State, a: u32) -> u8 {
    (word(s, a & !3) >> (8 * (3 - (a & 3)))) as u8
}

fn sext(v: u32) -> u64 {
    v as i32 as i64 as u64
}

const SP_AT: u32 = 0x803F_0000;

fn state(seed: u64) -> State {
    let mut s = State::new();
    s.randomise_registers(seed);
    s.ctx.gpr[SP] = sext(SP_AT);
    load_data(&mut s);
    s.randomise_memory(seed ^ 0x5717, SP_AT - 0x400, 0x420);
    s
}

/// The game's data segment (`0x80098000..0x800AE8B0`) as the ROM image has
/// it: the functions and their callees read constants from there.
fn load_data(s: &mut State) {
    let rom = baserom();
    let mut m = s.rdram.mem();
    for va in (0x8009_8000u32..0x800A_E8B0).step_by(4) {
        let o = (va - 0x8000_0400 + 0x1000) as usize;
        m.write_u32(va, u32::from_be_bytes(rom[o..o + 4].try_into().unwrap()));
    }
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

fn wr(s: &mut State, a: u32, v: u32) {
    s.rdram.mem().write_u32(a, v);
}

fn wb(s: &mut State, a: u32, v: u8) {
    s.rdram.mem().write_u8(a, v);
}

/// Runs a callee's C on `w` with `sp` at `SP_AT - frame` and `args` set;
/// returns `v0`.
fn call_c(w: &mut State, frame: u32, args: &[(usize, u64)], f: RecompFn) -> u64 {
    for &(r, v) in args {
        w.ctx.gpr[r] = v;
    }
    w.ctx.gpr[SP] = sext(SP_AT - frame);
    w.run(f);
    w.ctx.gpr[V0]
}

fn saves(w: &mut State, s: &State, frame: u32, regs: &[(u32, usize)]) {
    for &(off, r) in regs {
        wr(w, SP_AT - frame + off, s.ctx.gpr[r] as u32);
    }
}

fn save_fpr(w: &mut State, s: &State, a: u32, r: usize) {
    let v = s.ctx.fpr[r].u64;
    wr(w, a, (v >> 32) as u32);
    wr(w, a + 4, v as u32);
}

// ---- func_8002DD7C: five random tracks ----

const SLOTS: u32 = 0x8011_9668;
const COUNTS: u32 = 0x800A_21B4;
const ROWS: u32 = 0x800A_22E8;
const BITS: u32 = 0x8011_3E68;
const BITS_ALT: u32 = 0x8011_368C;
const SEEDED: u32 = 0x800A_6770;
const RSTATE: u32 = 0x8012_0C30;
const MUL: u32 = 0x41C6_4E6D;
const O: u32 = 0x8030_0000;
/// Picks the model allows before it gives up on a case (the C would loop
/// on until five slots fill).
const PICKS: usize = 300;

fn inverse(a: u32) -> u32 {
    let mut x = a;
    for _ in 0..5 {
        x = x.wrapping_mul(2u32.wrapping_sub(a.wrapping_mul(x)));
    }
    x
}

/// The state before `x` (the generator's step backwards).
fn before(x: u32) -> u32 {
    x.wrapping_sub(0x3039).wrapping_mul(inverse(MUL))
}

/// `trunc(f32(v) / 2^31 * k)` as the C computes it (round to nearest
/// conversion, f32 arithmetic, truncation).
fn scaled(v: u64, k: f32) -> i32 {
    let r = (v as u32 as i32) as f32 / 2_147_483_648.0f32;
    (r * k) as i32
}

#[derive(Clone, Debug)]
struct Pick {
    /// Bit 14 of `[0x8009B7D8]`, the three bytes (0 equal, 1 one differs,
    /// 2 random), which byte differs, bit 2 of `[0x800A4B94]`, the byte
    /// `[o + 0x5D]`.
    gate: (bool, u8, usize, bool, u8),
    counts: Vec<u8>,
    bits: Vec<u8>,
    alt_bits: Vec<u8>,
    /// Per row word: 0 a distinct id, 1 a small value, 2 any word, 3 a word
    /// `0xFFFFFFxx`, with the value.
    rows: Vec<(u8, u32)>,
    seeded: bool,
    state0: u32,
    /// Forces the generator's first (0) or second (1) output to a value.
    force: Option<(u8, u32)>,
    counts0: u32,
}

fn pick() -> BoxedStrategy<Pick> {
    let small = || prop_oneof![3 => 1u8..=7, 1 => Just(0u8), 2 => any::<u8>()];
    let bit = || prop_oneof![2 => Just(0xFFu8), 3 => any::<u8>()];
    (
        (prop_oneof![3 => Just(true), 1 => Just(false)], prop_oneof![2 => Just(0u8), 1 => Just(1u8), 1 => Just(2u8)], 0usize..3, prop_oneof![3 => Just(true), 1 => Just(false)], any::<u8>()),
        (prop::collection::vec(small(), 6), prop::collection::vec(bit(), 6), prop::collection::vec(bit(), 6)),
        prop::collection::vec((prop_oneof![6 => Just(0u8), 2 => Just(1u8), 1 => Just(2u8), 1 => Just(3u8)], any::<u32>()), 6 * 8),
        (prop_oneof![4 => Just(true), 1 => Just(false)], any::<u32>(), any::<u32>()),
        prop_oneof![
            4 => Just(None),
            1 => (0u8..2, prop_oneof![Just(0x7FFF_FFFFu32), Just(0x8000_0001u32), Just(0x8000_0040u32), Just(0x8000_0041u32), Just(0x7FFF_FFC0u32), Just(0x7FFF_FFBFu32), Just(0u32), Just(0x8000_0000u32), Just(0x6666_6666u32), Just(0x9999_999Au32)]).prop_map(Some),
        ],
    )
        .prop_map(|(gate, (counts, bits, alt_bits), rows, (seeded, state0, counts0), force)| Pick { gate, counts, bits, alt_bits, rows, seeded, state0, force, counts0 })
        .boxed()
}

fn pick_state(seed: u64, p: &Pick) -> State {
    let mut s = state(seed);
    s.randomise_memory(seed ^ 0xDD7C, O, 0x100);
    s.randomise_memory(seed ^ 0x9668, SLOTS, 8);
    s.randomise_memory(seed ^ 0x22E8, ROWS, 28 * 6 + 4 * 260);
    s.randomise_memory(seed ^ 0x3680, 0x8011_3680, 0x80);
    s.randomise_memory(seed ^ 0x3E60, 0x8011_3E60, 0x20);
    let (bit14, eq, which, bit2, own) = p.gate;
    let w = word(&s, 0x8009_B7D8);
    wr(&mut s, 0x8009_B7D8, if bit14 { w | 0x4000 } else { w & !0x4000 });
    for k in 0..3 {
        let b = byte(&s, 0x800A_9ACC + k);
        match eq {
            0 => wb(&mut s, 0x8011_3E60 + k, b),
            1 => wb(&mut s, 0x8011_3E60 + k, if k as usize == which { b ^ 0x10 } else { b }),
            _ => {}
        }
    }
    let w = word(&s, 0x800A_4B94);
    wr(&mut s, 0x800A_4B94, if bit2 { w | 4 } else { w & !4 });
    wb(&mut s, O + 0x5D, own);
    for c in 0..6u32 {
        wb(&mut s, COUNTS + c, p.counts[c as usize]);
        wb(&mut s, BITS + c, p.bits[c as usize]);
        wb(&mut s, BITS_ALT + c, p.alt_bits[c as usize]);
    }
    for (i, &(kind, v)) in p.rows.iter().enumerate() {
        let (c, j) = ((i / 8) as u32, (i % 8) as u32);
        let t = match kind {
            0 => (8 * c + j).wrapping_sub(20),
            1 => (v as i8) as i32 as u32,
            2 => v,
            _ => 0xFFFF_FF00 | (v & 0xFF),
        };
        wr(&mut s, ROWS + 28 * c + 4 * j, t);
    }
    wb(&mut s, SEEDED, if p.seeded { 1 } else { 0 });
    let x0 = match (p.seeded, p.force) {
        (true, Some((0, x))) => before(x),
        (true, Some((_, x))) => before(before(x)),
        _ => p.state0,
    };
    wr(&mut s, RSTATE, x0);
    s.ctx.gpr[A0] = sext(O);
    s
}

/// The s registers and FPRs the port holds at its calls.
fn hold(w: &mut State, k: u64, c: Option<u64>, alt: u64, loop_regs: bool) {
    let g = &mut w.ctx.gpr;
    (g[S2], g[S3], g[S7], g[FP]) = (k, alt, sext(0x8011_3680), sext(0x8011_3E60));
    if loop_regs {
        g[S0] = k;
        (g[S4], g[S5], g[S6]) = (sext(COUNTS), sext(SLOTS), sext(ROWS));
        if let Some(c) = c {
            g[S1] = c;
        }
        w.ctx.fpr[20].set_u32l(0x4F00_0000);
        w.ctx.fpr[22].set_u32l(0x40A0_0000);
    }
}

/// What a case of [`pick_model`] went through.
#[derive(Default, Debug)]
struct Seen {
    picks: usize,
    bit_clear: usize,
    duplicate: usize,
    c5: usize,
    j_past: usize,
    alt: bool,
    negative_match: usize,
}

fn pick_model(s: &State) -> Option<(State, Seen)> {
    let mut w = s.clone();
    let fr = SP_AT - 0x50;
    saves(&mut w, s, 0x50, &[(0x44, S7), (0x4C, RA), (0x48, FP), (0x40, S6), (0x3C, S5), (0x38, S4), (0x34, S3), (0x30, S2), (0x2C, S1), (0x28, S0)]);
    save_fpr(&mut w, s, fr + 0x20, 22);
    save_fpr(&mut w, s, fr + 0x18, 20);
    wr(&mut w, 0x800A_5998, 1);
    let x = word(&w, 0x8011_3688);
    wr(&mut w, 0x8011_3688, x | 0x40);
    let o = s.ctx.gpr[A0] as u32;
    let x = word(&w, o + 0x14);
    wr(&mut w, o + 0x14, x | 8);
    w.ctx.gpr[S0] = s.ctx.gpr[A0];
    hold(&mut w, 0, None, 0, false);
    let eq = call_c(&mut w, 0x50, &[(A0, sext(0x8011_3E60)), (A1, sext(0x800A_9ACC))], imports::func_8002D968);
    let mut k = 0usize;
    if eq != 0 && word(&w, 0x800A_4B94) & 4 != 0 {
        let b = byte(&w, o + 0x5D);
        wb(&mut w, SLOTS, b);
        k = 1;
    }
    let alt = k as u64;
    let mut c = None;
    let mut seen = Seen { alt: alt != 0, ..Seen::default() };
    while k < 5 {
        seen.picks += 1;
        if seen.picks > PICKS {
            return None;
        }
        hold(&mut w, k as u64, c, alt, true);
        let r1 = call_c(&mut w, 0x50, &[], imports::func_80082BE0);
        let ci = scaled(r1, 5.0);
        c = Some(sext(ci as u32));
        hold(&mut w, k as u64, c, alt, true);
        let r2 = call_c(&mut w, 0x50, &[], imports::func_80082BE0);
        let cu = ci as u32;
        let n = byte(&w, COUNTS.wrapping_add(cu));
        let j = scaled(r2, f32::from(n));
        seen.c5 += usize::from(ci == 5);
        seen.j_past += usize::from(j == i32::from(n) && n != 0);
        let table = if alt != 0 { BITS_ALT } else { BITS };
        let bits = byte(&w, table.wrapping_add(cu));
        if u32::from(bits) & (1u32 << (j as u32 & 31)) != 0 {
            let t = word(&w, ROWS.wrapping_add(28u32.wrapping_mul(cu)).wrapping_add(4u32.wrapping_mul(j as u32)));
            let dup = (0..k as u32).any(|i| byte(&w, SLOTS + i) as i8 as i32 == t as i32);
            if !dup {
                wb(&mut w, SLOTS + k as u32, t as u8);
                k += 1;
            } else {
                seen.duplicate += 1;
                seen.negative_match += usize::from((t as i32) < 0);
            }
        } else {
            seen.bit_clear += 1;
        }
    }
    Some((w, seen))
}

fn pick_case(seed: u64, p: &Pick) -> Result<Option<Seen>, TestCaseError> {
    let _count = hw::install_count(vec![p.counts0]);
    let s = pick_state(seed, p);
    let Some((want, seen)) = pick_model(&s) else { return Ok(None) };
    let after = run("func_8002DD7C", misc::func_8002DD7C, &s)?;
    same_memory(&after, &want)?;
    Ok(Some(seen))
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(384))]

    /// The gate (bit 14, the three bytes, bit 2) both ways, both bit
    /// tables, counts from 0 to 255, rows of distinct ids, duplicates,
    /// words outside a byte and `0xFFFFFFxx` words, the generator seeded or
    /// not, and forced outputs at the conversion's edges (`2^31 - 64` and
    /// up convert to `2^31`).
    #[test]
    fn func_8002DD7C(seed: u64, p in pick()) {
        let r = pick_case(seed, &p)?;
        prop_assume!(r.is_some());
    }
}

/// Cases with the generator steered: a first output of `0x7FFFFFFF` or
/// `0x7FFFFFC0` (`c = 5`, the sixth count byte and row), a second output
/// of `0x7FFFFFFF` or `0x7FFFFFC0` (`j = n`, past the row), and
/// `0x7FFFFFBF` (`j = n - 1`); each without and with slot 0 preset.
#[test]
fn func_8002DD7C_edges() {
    let base = Pick {
        gate: (false, 2, 0, false, 0),
        counts: vec![3, 4, 5, 6, 7, 2],
        bits: vec![0xFF; 6],
        alt_bits: vec![0xFF; 6],
        rows: (0..48).map(|_| (0u8, 0u32)).collect(),
        seeded: true,
        state0: 0,
        force: None,
        counts0: 1,
    };
    let mut ran = 0;
    for force in [(0u8, 0x7FFF_FFFFu32), (1, 0x7FFF_FFFF), (1, 0x8000_0040), (1, 0x7FFF_FFBF), (0, 0x8000_0040), (0, 0x8000_0000)] {
        for gate in [(false, 2, 0, false, 0u8), (true, 0, 0, true, 0x85)] {
            let p = Pick { force: Some(force), gate, ..base.clone() };
            if pick_case(u64::from(force.1), &p).unwrap_or_else(|e| panic!("{force:x?}: {e}")).is_some() {
                ran += 1;
            }
        }
    }
    assert_eq!(ran, 12);
}

/// The strategy reaches what it should, by the model alone: most cases
/// end, and over them every kind of rejected pick, both tables, and the
/// QUIRK indices happen.
#[test]
fn func_8002DD7C_coverage() {
    use proptest::strategy::ValueTree;
    use proptest::test_runner::TestRunner;
    let mut runner = TestRunner::deterministic();
    let (mut ended, mut total) = (0, Seen::default());
    let mut alt = 0;
    for n in 0..400u64 {
        let p = pick().new_tree(&mut runner).unwrap().current();
        let _count = hw::install_count(vec![p.counts0]);
        if let Some((_, seen)) = pick_model(&pick_state(n, &p)) {
            ended += 1;
            alt += usize::from(seen.alt);
            total.picks += seen.picks;
            total.bit_clear += seen.bit_clear;
            total.duplicate += seen.duplicate;
            total.negative_match += seen.negative_match;
            total.c5 += seen.c5;
            total.j_past += seen.j_past;
        }
    }
    println!("{ended} of 400 ended, {alt} with the second table: {total:?}");
    assert!(ended > 300 && alt > 20 && alt < ended - 20);
    assert!(total.bit_clear > 50 && total.duplicate > 50 && total.negative_match > 5 && total.c5 > 3 && total.j_past > 3);
}

/// The forced outputs reach the QUIRK indices: `c = 5` from `0x7FFFFFFF`,
/// `j = n` from `0x7FFFFFC0` (both convert to `2^31`), and `0x7FFFFFBF`
/// stays below.
#[test]
fn func_8002DD7C_conversion_edges() {
    assert_eq!(scaled(0x7FFF_FFFF, 5.0), 5);
    assert_eq!(scaled(0x7FFF_FFC0, 7.0), 7);
    assert_eq!(scaled(0x7FFF_FFBF, 7.0), 6);
    assert_eq!(scaled(0, 7.0), 0);
}

// ---- func_8002E4B4: the graphics queue's start ----

const GFX_MQ: u32 = 0x800D_7420;
const EVENTS: u32 = 0x8014_9D00;

fn ticks_model(s: &State) -> State {
    let mut w = s.clone();
    saves(&mut w, s, 0x18, &[(0x14, RA)]);
    call_c(&mut w, 0x18, &[], imports::func_800811DC);
    let (hi, lo) = (w.ctx.gpr[V0], w.ctx.gpr[V1]);
    call_c(&mut w, 0x18, &[(A0, hi), (A1, lo), (A2, 0), (A3, 0x40)], imports::func_8008AC48);
    let (hi, lo) = (w.ctx.gpr[V0], w.ctx.gpr[V1]);
    call_c(&mut w, 0x18, &[(A0, hi), (A1, lo), (A2, 0), (A3, 0xBB8)], imports::func_8008AB48);
    let (hi, lo) = (w.ctx.gpr[V0], w.ctx.gpr[V1]);
    wr(&mut w, 0x800A_26A0, hi as u32);
    wr(&mut w, 0x800A_26A4, lo as u32);
    call_c(&mut w, 0x18, &[(A0, sext(GFX_MQ)), (A1, sext(0x800D_7438)), (A2, 0x14)], imports::func_800880E0);
    call_c(&mut w, 0x18, &[(A0, 4), (A1, sext(GFX_MQ)), (A2, 1)], imports::func_8008AE30);
    call_c(&mut w, 0x18, &[(A0, 9), (A1, sext(GFX_MQ)), (A2, 2)], imports::func_8008AE30);
    w
}

fn count() -> BoxedStrategy<u32> {
    prop_oneof![Just(0u32), Just(u32::MAX), Just(0x8000_0000u32), any::<u32>()].boxed()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    /// Counts and last values either side of a wrap, high words up to the
    /// 64-bit product's overflow, any Status. Also checks the statement:
    /// the microseconds are `t * 64 / 3000` of the 64-bit tick count.
    #[test]
    fn func_8002E4B4(seed: u64, c in count(), last in count(), hi in prop_oneof![Just(0u32), Just(u32::MAX), 0u32..4, any::<u32>()], status: u32) {
        let _count = hw::install_count(vec![c]);
        let mut s = state(seed);
        s.randomise_memory(seed ^ 0xE4B4, GFX_MQ, 0x18 + 0x50);
        s.randomise_memory(seed ^ 0x9D00, EVENTS, 0x60);
        s.randomise_memory(seed ^ 0x26A0, 0x800A_26A0, 8);
        wr(&mut s, 0x800A_675C, hi);
        wr(&mut s, 0x800A_6760, last);
        s.ctx.status_reg = status & !(1 << 26);
        let want = ticks_model(&s);
        let after = run("func_8002E4B4", misc::func_8002E4B4, &s)?;
        same_memory(&after, &want)?;
        let t = (u64::from(hi.wrapping_add(u32::from(c < last))) << 32) + u64::from(c);
        let us = (u64::from(word(&after, 0x800A_26A0)) << 32) | u64::from(word(&after, 0x800A_26A4));
        prop_assert_eq!(us, t.wrapping_mul(64) / 3000);
        prop_assert_eq!(word(&after, GFX_MQ + 0x10), 20);
        prop_assert_eq!(word(&after, EVENTS + 8 * 4), GFX_MQ);
        prop_assert_eq!(word(&after, EVENTS + 8 * 9 + 4), 2);
    }
}

// ---- func_8002F144: a pause sound ----

const PAUSED: u32 = 0x800A_26F8;
const SOUND_K: u32 = 0x800A_81E0;

fn pause_model(s: &State) -> State {
    let mut w = s.clone();
    saves(&mut w, s, 0x20, &[(0x1C, RA)]);
    if word(&w, PAUSED) == 0 {
        wr(&mut w, SP_AT - 0x20 + 0x10, 0);
        call_c(&mut w, 0x20, &[(A0, 0x4D), (A1, 6), (A2, sext(0x3E80_0000)), (A3, sext(0x3F80_0000))], imports::func_80008B14);
        wr(&mut w, 0x800A_26F4, 3);
    }
    w
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    /// The flag zero, one, nonzero only above its low byte, or anything; the sound slots as they come, the
    /// volume scale (a ROM float) as the ROM has it or perturbed, the
    /// frame counter as it comes or any.
    #[test]
    fn func_8002F144(seed: u64, flag in prop_oneof![2 => Just(0u32), 1 => Just(1u32), 1 => Just(0x100u32), 1 => Just(0x8000_0000u32), 1 => any::<u32>()],
                     k in prop_oneof![2 => Just(None), 1 => prop_oneof![-1.0e4f32..1.0e4, Just(0.0f32), Just(-0.0f32)].prop_map(Some)],
                     frame in prop_oneof![Just(None), any::<u32>().prop_map(Some)]) {
        let mut s = state(seed);
        s.randomise_memory(seed ^ 0xF144, 0x800D_2038, 0x100);
        wr(&mut s, PAUSED, flag);
        if let Some(k) = k {
            wr(&mut s, SOUND_K, k.to_bits());
        }
        if let Some(f) = frame {
            wr(&mut s, 0x8012_0BE8, f);
        }
        let want = pause_model(&s);
        let after = run("func_8002F144", misc::func_8002F144, &s)?;
        same_memory(&after, &want)?;
    }
}

// ---- func_8002FDBC: a queue poll ----

const POLL_MQ: u32 = 0x800D_9C70;
/// `__osThreadTail` (`{ next = 0, priority = -1 }` in the data segment).
const TAIL: u32 = 0x800A_7BB0;
/// A thread structure whose `next` is 0: nobody waits.
const IDLE: u32 = 0x8030_0300;

fn poll_model(s: &State) -> (State, u64) {
    let mut w = s.clone();
    saves(&mut w, s, 0x18, &[(0x14, RA)]);
    let r = call_c(&mut w, 0x18, &[(A0, sext(POLL_MQ)), (A1, 0), (A2, 0)], imports::func_80087E80);
    (w, if r == u64::MAX { 0 } else { 1 })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    /// Empty and nonempty queues (message counts from 0 up, negative ones
    /// too: only zero is empty), `first` anywhere, odd and large
    /// capacities, either head the tail or an idle thread, any Status. Also
    /// checks the statement.
    #[test]
    fn func_8002FDBC(seed: u64, valid in prop_oneof![2 => Just(0i32), 3 => 1i32..9, 1 => any::<i32>()],
                     first in prop_oneof![0i32..10, any::<i32>().prop_map(|x| x & 0x3FFF_FFFF)],
                     cap in prop_oneof![4 => 1i32..9, 1 => Just(i32::MAX), 1 => 1i32..i32::MAX],
                     heads in (prop_oneof![Just(TAIL), Just(IDLE)], prop_oneof![Just(TAIL), Just(IDLE)]), status: u32) {
        let _mq = mq::install();
        let mut s = state(seed);
        s.randomise_memory(seed ^ 0x9C70, POLL_MQ, 0x18);
        wr(&mut s, IDLE, 0);
        wr(&mut s, POLL_MQ, heads.0);
        wr(&mut s, POLL_MQ + 4, heads.1);
        wr(&mut s, POLL_MQ + 8, valid as u32);
        wr(&mut s, POLL_MQ + 0xC, first as u32);
        wr(&mut s, POLL_MQ + 0x10, cap as u32);
        s.ctx.status_reg = status & !(1 << 26);
        let (want, v0) = poll_model(&s);
        let after = run("func_8002FDBC", misc::func_8002FDBC, &s)?;
        same_memory(&after, &want)?;
        prop_assert_eq!(after.ctx.gpr[V0], v0);
        prop_assert_eq!(v0, u64::from(valid != 0));
        if valid != 0 {
            prop_assert_eq!(word(&after, POLL_MQ + 8), valid.wrapping_sub(1) as u32);
            prop_assert_eq!(word(&after, POLL_MQ + 0xC), (first.wrapping_add(1) % cap) as u32);
        }
    }
}

// ---- func_80031944 / func_800319CC: a channel switched on or off, stopped ----

const CHANNELS: u32 = 0x800D_B8A0;

fn channel_index() -> BoxedStrategy<u64> {
    prop_oneof![
        4 => (-1i64..4).prop_map(|i| i as u64),
        2 => (-40i64..40).prop_map(|i| i as u64),
        1 => (any::<u32>(), -1i32..4).prop_map(|(h, i)| u64::from(h) << 32 | u64::from(i as u32)),
    ]
    .boxed()
}

fn switch_model(s: &State) -> State {
    let mut w = s.clone();
    let (i, on) = (s.ctx.gpr[A0], s.ctx.gpr[A1]);
    let rec = CHANNELS.wrapping_add(28u32.wrapping_mul(i as u32));
    saves(&mut w, s, 0x18, &[(0x14, RA)]);
    wr(&mut w, rec + 0x18, on as u32);
    if on != 0 {
        let mut m = w.rdram.mem();
        m.write_u32(rec + 0x10, 1);
        m.write_u32(rec, 0);
        m.write_u16(rec + 4, 0);
        m.write_u16(rec + 6, 0x8000);
        m.write_u16(rec + 8, 0);
        m.write_u16(rec + 0xA, 0);
        m.write_u32(rec + 0xC, 0);
        m.write_u16(rec + 0x14, 0);
        m.write_u16(rec + 0x16, 0);
    } else {
        wr(&mut w, rec + 0x10, 0);
    }
    wr(&mut w, SP_AT, i as u32);
    call_c(&mut w, 0x18, &[(A0, i)], imports::func_80031924);
    let i2 = word(&w, SP_AT);
    wr(&mut w, 0x800D_B910u32.wrapping_add(i2.wrapping_mul(4)), 0);
    w
}

fn stop_model(s: &State) -> State {
    let mut w = s.clone();
    let i = s.ctx.gpr[A0];
    saves(&mut w, s, 0x18, &[(0x14, RA)]);
    wr(&mut w, SP_AT, i as u32);
    call_c(&mut w, 0x18, &[(A0, i)], imports::func_80031BBC);
    let i2 = sext(word(&w, SP_AT));
    call_c(&mut w, 0x18, &[(A0, i2)], imports::func_80031924);
    w
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(384))]

    /// Channels -1 (all four in the callee) to 3 and beyond (the records
    /// unchecked, overlapping the word array after them for i = 4), indices
    /// with high halves that aren't the sign extension, `on` zero, small,
    /// or nonzero only in its high half.
    #[test]
    fn func_80031944(seed: u64, i in channel_index(), on in prop_oneof![Just(0u64), Just(1u64), Just(1u64 << 32), any::<u64>()]) {
        let mut s = state(seed);
        s.randomise_memory(seed ^ 0x1944, CHANNELS - 28 * 40, 28 * 90);
        s.randomise_memory(seed ^ 0x290C, 0x800A_2870 - 0x100, 0x200);
        (s.ctx.gpr[A0], s.ctx.gpr[A1]) = (i, on);
        let want = switch_model(&s);
        let after = run("func_80031944", channels::func_80031944, &s)?;
        same_memory(&after, &want)?;
        prop_assert_eq!(after.ctx.gpr[V0], 0);
    }

    #[test]
    fn func_800319CC(seed: u64, i in channel_index()) {
        let mut s = state(seed);
        s.randomise_memory(seed ^ 0x19CC, CHANNELS - 28 * 40, 28 * 90);
        s.randomise_memory(seed ^ 0x290C, 0x800A_2870 - 0x100, 0x200);
        s.ctx.gpr[A0] = i;
        let want = stop_model(&s);
        let after = run("func_800319CC", channels::func_800319CC, &s)?;
        same_memory(&after, &want)?;
    }
}

// ---- func_80035354 / func_80035598: render features on and back ----

const FEATURES: [u32; 5] = [0x800A_3D3C, 0x800A_3D40, 0x800A_3D60, 0x800A_3D64, 0x800A_4004];
const LIGHT_COUNTS: u32 = 0x800A_3FA8;
const SLOTS40: u32 = 0x800A_3DC8;

/// Appends a command as the functions do: read the head, store it advanced
/// by 8, then the two words in the given order.
fn cmd(w: &mut State, hi: u32, lo: u32, lo_first: bool) {
    let h = word(w, DL2_HEAD);
    wr(w, DL2_HEAD, h.wrapping_add(8));
    if lo_first {
        wr(w, h + 4, lo);
        wr(w, h, hi);
    } else {
        wr(w, h, hi);
        wr(w, h + 4, lo);
    }
}

fn on_model(s: &State) -> (State, u64) {
    let mut w = s.clone();
    let fr = SP_AT - 0x20;
    let (flags, i) = (s.ctx.gpr[A0], s.ctx.gpr[A1]);
    saves(&mut w, s, 0x20, &[(0x14, RA)]);
    wr(&mut w, SP_AT + 4, i as u32);
    let mut r = 0u32;
    if flags & 8 != 0 && word(&w, 0x800A_3D64) != 0 {
        wr(&mut w, 0x800A_3D64, 0);
        r = 8;
    }
    if flags & 0x10 != 0 && word(&w, 0x800A_3D3C) == 0 {
        wr(&mut w, 0x800A_3D3C, 1);
        wr(&mut w, 0x800A_3D40, 1);
        r |= 0x10;
    }
    if flags & 0x100 != 0 && word(&w, 0x800A_3D3C) != 0 {
        wr(&mut w, fr + 0x20, flags as u32);
        wr(&mut w, fr + 0x1C, r);
        call_c(&mut w, 0x20, &[], imports::func_80038C3C);
        r = word(&w, fr + 0x1C) | 0x100;
        wr(&mut w, 0x800A_3D3C, 0);
    }
    if flags & 1 != 0 {
        let x = word(&w, 0x800A_3D60);
        wr(&mut w, 0x800A_3D60, u32::from(x == 0));
        r |= 1;
    }
    if flags & 4 != 0 && word(&w, 0x800A_4004) == 0 {
        wr(&mut w, 0x800A_4004, 1);
        let k = i32::from(i as u16 as i16) as u32;
        let slot = SLOTS40.wrapping_add(40u32.wrapping_mul(k));
        if word(&w, LIGHT_COUNTS.wrapping_add(4u32.wrapping_mul(k))) == 1 {
            cmd(&mut w, 0xDB02_0000, 0x18, true);
            cmd(&mut w, 0xDC08_060A, slot + 8, false);
            cmd(&mut w, 0xDC08_090A, slot, true);
        } else {
            cmd(&mut w, 0xDB02_0000, 0x30, true);
            cmd(&mut w, 0xDC08_060A, slot + 8, false);
            cmd(&mut w, 0xDC08_090A, slot + 0x18, true);
            cmd(&mut w, 0xDC08_0C0A, slot, true);
        }
        r |= 4;
    }
    (w, sext(r))
}

fn off_model(s: &State) -> State {
    let mut w = s.clone();
    let flags = s.ctx.gpr[A0];
    saves(&mut w, s, 0x18, &[(0x14, RA)]);
    if flags & 1 != 0 {
        let x = word(&w, 0x800A_3D60);
        wr(&mut w, 0x800A_3D60, u32::from(x == 0));
    }
    if flags & 8 != 0 {
        wr(&mut w, 0x800A_3D64, 1);
    }
    if flags & 0x10 != 0 {
        wr(&mut w, 0x800A_3D3C, 0);
        wr(&mut w, SP_AT, flags as u32);
        call_c(&mut w, 0x18, &[], imports::func_80038C3C);
    }
    if flags & 0x100 != 0 {
        wr(&mut w, 0x800A_3D3C, 1);
        wr(&mut w, 0x800A_3D40, 1);
    }
    if flags & 4 != 0 {
        wr(&mut w, 0x800A_4004, 0);
        cmd(&mut w, 0xDB02_0000, 0x18, true);
        cmd(&mut w, 0xDC08_060A, 0x800A_3DB8, false);
        cmd(&mut w, 0xDC08_090A, 0x800A_3DB0, false);
    }
    w
}

fn flags() -> BoxedStrategy<u64> {
    prop_oneof![
        3 => prop::collection::vec(prop_oneof![Just(1u64), Just(4), Just(8), Just(0x10), Just(0x100)], 0..6).prop_map(|v| v.iter().fold(0, |a, b| a | b)),
        1 => Just(0x11Du64),
        1 => any::<u64>(),
    ]
    .boxed()
}

fn feature_state(seed: u64, words: &[u32; 5], head: u32) -> State {
    let mut s = state(seed);
    s.randomise_memory(seed ^ 0x2DD0, 0x8011_2DD0, 0x60);
    s.randomise_memory(seed ^ 0x3D68, 0x800A_3D68, 0x34);
    s.randomise_memory(seed ^ 0x4000, head, 0x100);
    for (a, v) in FEATURES.iter().zip(words) {
        wr(&mut s, *a, *v);
    }
    wr(&mut s, DL2_HEAD, head);
    s
}

fn feature_word() -> BoxedStrategy<u32> {
    prop_oneof![2 => Just(0u32), 2 => Just(1u32), 1 => any::<u32>()].boxed()
}

fn head() -> BoxedStrategy<u32> {
    (0x8030_4000u32..0x8030_5000).prop_map(|h| h & !7).boxed()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// Every combination of the five flag bits (and any word), each
    /// feature word 0, 1 or anything; slots 0..11 and beyond, slot 23
    /// (its light count is the word `[0x800A4004]` the function sets to 1
    /// just before reading it) and slots whose count is a feature word;
    /// counts 1, 2 or anything.
    #[test]
    fn func_80035354(seed: u64, f in flags(), words in prop::array::uniform5(feature_word()), head in head(),
                     i in prop_oneof![3 => 0u64..12, 1 => prop_oneof![Just(23u64), Just((-155i64) as u64), Just((-146i64) as u64), Just((-145i64) as u64)], 1 => any::<u64>()],
                     count in prop_oneof![2 => Just(1u32), 1 => Just(2u32), 1 => any::<u32>()]) {
        let mut s = feature_state(seed, &words, head);
        let k = i32::from(i as u16 as i16) as u32;
        let ca = LIGHT_COUNTS.wrapping_add(4u32.wrapping_mul(k));
        if !FEATURES.contains(&ca) {
            wr(&mut s, ca, count);
        }
        (s.ctx.gpr[A0], s.ctx.gpr[A1]) = (f, i);
        let (want, v0) = on_model(&s);
        let after = run("func_80035354", render::func_80035354, &s)?;
        same_memory(&after, &want)?;
        prop_assert_eq!(after.ctx.gpr[V0], v0);
    }

    #[test]
    fn func_80035598(seed: u64, f in flags(), words in prop::array::uniform5(feature_word()), head in head()) {
        let mut s = feature_state(seed, &words, head);
        s.ctx.gpr[A0] = f;
        let want = off_model(&s);
        let after = run("func_80035598", render::func_80035598, &s)?;
        same_memory(&after, &want)?;
    }
}
