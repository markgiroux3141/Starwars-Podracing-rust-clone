//! Depth 1: func_80007FC8 (game::misc), allocating a sound player record
//! for a handle's sound. Recompiled C vs Rust with the callees as C; the
//! model replays them on a copy of the state, and whole RDRAM and `v0`
//! are compared.

// Tests are named after the functions (func_80007FC8), capitals included.
#![allow(non_snake_case)]

use difftest::{compare, State};
use game::imports;
use game::misc;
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
    if a & 2 == 0 {
        (w >> 16) as u16
    } else {
        w as u16
    }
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
    Ok(())
}

fn call_c(w: &mut State, frame: u32, args: &[(usize, u64)], f: RecompFn) -> u64 {
    for &(r, v) in args {
        w.ctx.gpr[r] = v;
    }
    w.ctx.gpr[SP] = sext(SP_AT - frame);
    w.run(f);
    w.ctx.gpr[V0]
}

const BANK: u32 = 0x8030_0000;
const INS: u32 = 0x8030_0100;
const SNDS: u32 = 0x8030_1000;
const PLAYER: u32 = 0x8030_4000;
const RECS: u32 = 0x8030_5000;
/// Sounds with pointers written (the rest of the array is random).
const KNOWN: u32 = 12;

#[derive(Clone, Debug)]
struct Case {
    /// 0: bit 15 clear (`[0x800AFA54]`); 1: table A by `(h >> 16) & 0xFF`
    /// (k 0 or 1); 2: table B by `k = h >> 24` (2..7).
    mode: u8,
    idx: u32,
    k: u32,
    j: u32,
    found: bool,
    count: i16,
    rec_count: i32,
    used: Vec<u32>,
}

fn case() -> BoxedStrategy<Case> {
    (
        (0u8..3, 0u32..23, 0u32..8),
        (prop_oneof![3 => 0u32..KNOWN + 2, 1 => 0u32..0x8000], prop_oneof![4 => Just(true), 1 => Just(false)]),
        prop_oneof![4 => 0i16..=KNOWN as i16, 1 => Just(-1i16), 1 => Just(i16::MIN), 1 => i16::MIN..0],
        (prop_oneof![0i32..9, Just(-1i32)], prop::collection::vec(prop_oneof![Just(0u32), any::<u32>()], 8)),
    )
        .prop_map(|((mode, idx, k), (j, found), count, (rec_count, used))| Case { mode, idx, k, j, found, count, rec_count, used })
        .boxed()
}

fn handle(c: &Case, high: u32) -> u32 {
    match c.mode {
        0 => (high & 0xFFFF_0000) | c.j,
        1 => ((c.k & 1) << 24) | (c.idx << 16) | 0x8000 | c.j,
        _ => ((2 + c.k % 6) << 24) | ((high >> 16) & 0xFF) << 16 | 0x8000 | c.j,
    }
}

fn setup(seed: u64, c: &Case, high: u32) -> State {
    let mut s = State::new();
    s.randomise_registers(seed);
    s.ctx.gpr[SP] = sext(SP_AT);
    s.randomise_memory(seed ^ 1, BANK, 0x6000);
    let o = if c.found { BANK } else { 0 };
    let h = handle(c, high);
    match c.mode {
        0 => wr(&mut s, 0x800A_FA54, o),
        1 => wr(&mut s, 0x8009_A32C + 4 * c.idx, o),
        _ => wr(&mut s, 0x8009_A388 + 4 * (h >> 24), o),
    }
    wr(&mut s, BANK + 0xC, INS);
    wh(&mut s, INS + 0xE, c.count as u16);
    for k in 0..KNOWN {
        wr(&mut s, INS + 0x10 + 4 * k, SNDS + 0x10 * k);
    }
    wr(&mut s, 0x8009_A2BC, PLAYER);
    wr(&mut s, PLAYER + 0x40, RECS);
    wr(&mut s, PLAYER + 0x44, c.rec_count as u32);
    for (k, u) in c.used.iter().enumerate() {
        wr(&mut s, RECS + 48 * k as u32 + 0x1C, *u);
    }
    s.ctx.gpr[A0] = sext(h);
    s
}

fn model(s: &State) -> (State, u64) {
    let mut w = s.clone();
    let fr = SP_AT - 0x28;
    let h = s.ctx.gpr[A0];
    wr(&mut w, fr + 0x14, s.ctx.gpr[RA] as u32);
    wr(&mut w, fr + 0x18, u32::MAX);
    wr(&mut w, SP_AT, h as u32);
    let o = call_c(&mut w, 0x28, &[(A0, h)], imports::func_80007CE4) as u32;
    if o == 0 {
        return (w, u64::MAX);
    }
    let ins = word(&w, o + 0xC);
    let j = h as u32 & 0x7FFF;
    let count = half(&w, ins + 0xE) as i16;
    if (j as i32) < i32::from(count) {
        let player = word(&w, 0x8009_A2BC);
        let snd = word(&w, ins + 0x10 + 4 * j);
        let v0 = call_c(&mut w, 0x28, &[(A0, sext(player)), (A1, sext(snd))], imports::func_800894D0);
        (w, v0)
    } else {
        (w, u64::MAX)
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(768))]

    /// Each lookup path, found or not; sound indices below, at and above
    /// the count (non-positive counts too, and the 15-bit mask); the
    /// player full or with a free record.
    #[test]
    fn func_80007FC8(seed: u64, c in case(), high: u32) {
        let s = setup(seed, &c, high);
        let (want, v0) = model(&s);
        let after = run("func_80007FC8", misc::func_80007FC8, &s)?;
        same_memory(&after, &want)?;
        prop_assert_eq!(after.ctx.gpr[V0], v0);
    }
}

/// `j` exactly the count (the signed comparison's boundary), and a
/// handle whose bit 15 and up would make `j` large without the mask.
#[test]
fn func_80007FC8_cases() {
    for (j, count) in [(3u32, 3i16), (2, 3), (0, 0), (0, 1), (5, -1)] {
        let c = Case { mode: 1, idx: 4, k: 0, j, found: true, count, rec_count: 4, used: vec![0; 8] };
        let s = setup(9, &c, 0);
        let (want, v0) = model(&s);
        let after = compare("func_80007FC8", misc::func_80007FC8, &s).unwrap_or_else(|d| panic!("{d}"));
        assert!(after.rdram.as_words() == want.rdram.as_words());
        assert_eq!(after.ctx.gpr[V0], v0);
        assert_eq!(v0 == u64::MAX, !((j as i32) < i32::from(count)), "{j} {count}");
    }
}
