//! Depth 3 at 0x8003E59C..0x80042EEC (game::misc): the listed marks drawn
//! (func_8003E59C), a lap timer with a warning sound (func_80040050), a
//! light slot blended toward its target (func_800401FC), and the camera
//! and fog parameters eased toward their targets (func_80042EEC).
//! Recompiled C vs Rust with the callees as C (osGetCount as the hw
//! double). The models replay the callees' C on a copy of the state in
//! the same order with the same arguments (stack arguments stored first,
//! and the s registers the port holds), adding the functions' own loads
//! and stores; whole RDRAM (and the registers `compare` checks) is
//! compared.

// Tests are named after the functions (func_8003E59C), capitals included.
#![allow(non_snake_case)]

use difftest::rom::baserom;
use difftest::{compare, hw, Rng, State};
use game::imports;
use game::misc;
use game::misc::{POINTER_COUNT, POINTER_TABLE_6940};
use game::recomp::{fpu, reg::*, RecompFn};
use game::render::{DL_HEAD, TEXT_BOX};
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
    (word(s, a & !3) >> (8 * (3 - (a & 3)))) as u8
}

fn fl(s: &State, a: u32) -> f32 {
    f32::from_bits(word(s, a))
}

fn sext(v: u32) -> u64 {
    v as i32 as i64 as u64
}

fn sext16(v: u16) -> u64 {
    v as i16 as i64 as u64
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

/// The ROM's word at `va` (data segment), read from baserom.z64.
fn rom_word(va: u32) -> u32 {
    let rom = baserom();
    let o = (va - 0x8000_0400 + 0x1000) as usize;
    u32::from_be_bytes(rom[o..o + 4].try_into().unwrap())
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

fn wh(s: &mut State, a: u32, v: u16) {
    s.rdram.mem().write_u16(a, v);
}

fn wb(s: &mut State, a: u32, v: u8) {
    s.rdram.mem().write_u8(a, v);
}

fn wf(s: &mut State, a: u32, v: f32) {
    wr(s, a, v.to_bits());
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

fn ok(x: f32) -> Option<f32> {
    (!x.is_nan()).then_some(x)
}

fn mul(a: f32, b: f32) -> Option<f32> {
    Some(ok(a)? * ok(b)?)
}

/// Any float but NaN, with the edges.
fn float() -> BoxedStrategy<f32> {
    prop_oneof![
        Just(0.0f32),
        Just(-0.0f32),
        Just(f32::INFINITY),
        Just(f32::NEG_INFINITY),
        (1u32..0x0080_0000).prop_map(f32::from_bits),
        Just(1.0f32),
        -1.0e4f32..1.0e4f32,
        -2.0f32..2.0,
        any::<u32>().prop_map(f32::from_bits).prop_filter("not NaN", |x| !x.is_nan()),
    ]
    .boxed()
}

// ---- func_8003E59C: the listed marks ----

const MARKS_N: u32 = 0x800A_4984;
const MARKS_XY: u32 = 0x8011_8958;
const MARKS_K: u32 = 0x8011_8C50;
const FADE: u32 = 0x800A_59B0;
const FADE_ON: u32 = 0x800A_26F4;
const ROM_A: u32 = 0x800A_AB90;
const SEEDED: u32 = 0x800A_6770;
const RSTATE: u32 = 0x8012_0C30;
const FONT: u32 = 0x8030_1000;
const GLYPHS: u32 = 0x8030_2000;
const DL: u32 = 0x8031_0000;
const SCREEN: u32 = 0x8011_4470;

#[derive(Clone, Debug)]
struct Marks {
    seed: u64,
    fade_on: u32,
    /// `a`, `b` written over the ROM's (else the ROM's).
    ab: Option<(f32, f32)>,
    fade: f32,
    /// The count as stored (re-read after every entry).
    n: u32,
    kinds: Vec<u8>,
    seeded: bool,
    state0: u32,
    count0: u32,
    /// Font format, the pointer count, the font's first and last character.
    font: (u32, u32, u8, u8),
    screen: (i16, i16),
    /// The display list placed so that its appends land on the count
    /// (`Some(0, j)`: first words, all negative; `Some(2, j)`: second
    /// words, some 0 or positive) or on the fade factor (`Some(1, j)`), `j`
    /// commands before it (an aliasing placement only the re-reads see).
    over: Option<(u8, u32)>,
}

fn kind() -> BoxedStrategy<u8> {
    prop_oneof![3 => Just(0u8), 3 => Just(1u8), 3 => Just(2u8), 3 => Just(3u8), 2 => Just(4u8), 1 => Just(5u8), 1 => Just(0x80u8), 1 => Just(0xFFu8), 1 => any::<u8>()].boxed()
}

fn marks() -> BoxedStrategy<Marks> {
    (
        (any::<u64>(), prop_oneof![2 => Just(0u32), 1 => Just(1u32), 1 => any::<u32>()], prop_oneof![1 => Just(None), 1 => (float(), float()).prop_map(Some)]),
        (prop_oneof![3 => 0.0f32..1.0, 1 => float()], prop_oneof![1 => Just(0u32), 6 => 1u32..12, 1 => 12u32..24, 1 => 0x8000_0000u32..=0xFFFF_FFFF]),
        prop::collection::vec(kind(), 24),
        (prop_oneof![3 => Just(true), 1 => Just(false)], any::<u32>(), any::<u32>()),
        (prop_oneof![2 => Just(0u32), 2 => Just(2u32), 1 => any::<u32>()], prop_oneof![Just(0u32), Just(1u32), Just(3u32)], prop_oneof![Just(0x20u8), any::<u8>()], prop_oneof![Just(0x7Fu8), any::<u8>()]),
        (prop_oneof![3 => Just((320i16, 240i16)), 1 => any::<(i16, i16)>()], prop_oneof![6 => Just(None), 2 => (0u8..3, 0u32..64).prop_map(Some), 1 => (Just(2u8), 0u32..12).prop_map(Some)]),
    )
        .prop_map(|((seed, fade_on, ab), (fade, n), kinds, (seeded, state0, count0), font, (screen, over))| Marks { seed, fade_on, ab, fade, n, kinds, seeded, state0, count0, font, screen, over })
        .boxed()
}

fn marks_state(p: &Marks) -> State {
    let mut s = state(p.seed);
    s.randomise_memory(p.seed ^ 0x8958, MARKS_XY, 0x400);
    s.randomise_memory(p.seed ^ 0xD1, DL, 0x2000);
    s.randomise_memory(p.seed ^ 0xF0, FONT, 0x100);
    s.randomise_memory(p.seed ^ 0x6170, GLYPHS, 0x1000);
    s.randomise_memory(p.seed ^ 0x6900, 0x800D_6900, 0x40);
    s.randomise_memory(p.seed ^ 0x1CC0, 0x800A_1CC0, 0x10);
    let mut rng = Rng::new(p.seed ^ 0x7E7E);
    wr(&mut s, FADE_ON, p.fade_on);
    if let Some((a, b)) = p.ab {
        wf(&mut s, ROM_A, a);
        wf(&mut s, ROM_A + 4, b);
    }
    wf(&mut s, FADE, p.fade);
    wr(&mut s, MARKS_N, p.n);
    for (i, &k) in p.kinds.iter().enumerate() {
        wb(&mut s, MARKS_K + i as u32, k);
    }
    wb(&mut s, SEEDED, u8::from(p.seeded));
    wr(&mut s, RSTATE, p.state0);
    // One font, selected through entry 0 of the pointer table.
    let (format, count, first, last) = p.font;
    wr(&mut s, POINTER_TABLE_6940, FONT);
    wr(&mut s, POINTER_COUNT, count);
    wr(&mut s, FONT, format);
    wr(&mut s, FONT + 4, rng.next_u32() % 4);
    wb(&mut s, FONT + 0x5A, first);
    wb(&mut s, FONT + 0x5B, last);
    wr(&mut s, FONT + 0x5C, GLYPHS);
    for r in 0..256u32 {
        let v = rng.next_u32();
        wb(&mut s, GLYPHS + 16 * r, (v % 5) as u8);
        if v % 7 == 0 {
            wh(&mut s, GLYPHS + 16 * r + 8, 0xFFFF);
        }
    }
    wh(&mut s, SCREEN, p.screen.0 as u16);
    wh(&mut s, SCREEN + 2, p.screen.1 as u16);
    // The text box empty or not.
    if rng.next_u32() % 2 == 0 {
        wh(&mut s, TEXT_BOX, 0x7FFF);
        wh(&mut s, TEXT_BOX + 4, 0x8000);
    }
    let head = match p.over {
        None => DL,
        Some((0, j)) => MARKS_N - 8 * j,
        Some((1, j)) => FADE - 8 * j - 4 * (j % 2),
        Some((_, j)) => MARKS_N - 4 - 8 * j,
    };
    wr(&mut s, DL_HEAD, head);
    s
}

/// The s registers the port holds at its calls (`None`: as they came).
#[derive(Clone, Copy)]
struct Hold {
    s2_s5: Option<(u64, u64)>,
    lp: Option<(u64, u64, u64)>,
}

fn hold(w: &mut State, s: &State, h: Hold) {
    let g = &mut w.ctx.gpr;
    for r in [S0, S1, S2, S3, S4, S5, S6, S7, FP] {
        g[r] = s.ctx.gpr[r];
    }
    if let Some((s2, s5)) = h.s2_s5 {
        g[S2] = s2;
        g[S5] = s5;
    }
    if let Some((s0, i, s5)) = h.lp {
        g[S0] = s0;
        g[S1] = sext(MARKS_XY.wrapping_add(4 * i as u32));
        g[S3] = sext(MARKS_K.wrapping_add(i as u32));
        g[S4] = i;
        g[S5] = s5;
        (g[S6], g[S7], g[FP]) = (1, 2, 0x58);
    }
}

/// `s16(trunc(x))` as the C's `trunc.w.s`, `sll 16`, `sra 16`.
fn alpha(x: f32) -> u64 {
    sext16(fpu::trunc_w_s(x) as u16)
}

/// What a case of [`marks_model`] went through.
#[derive(Default, Debug)]
struct MarksSeen {
    drawn: usize,
    colours: [usize; 5],
    switched: usize,
    /// The count was 0 when the loop was entered (overwritten).
    zero: bool,
}

fn marks_model(s: &State) -> Option<(State, MarksSeen)> {
    let mut w = s.clone();
    let fr = SP_AT - 0x60;
    let mut seen = MarksSeen::default();
    saves(&mut w, s, 0x60, &[(0x4C, RA), (0x48, FP), (0x44, S7), (0x40, S6), (0x3C, S5), (0x38, S4), (0x34, S3), (0x30, S2), (0x2C, S1), (0x28, S0)]);
    save_fpr(&mut w, s, fr + 0x20, 22);
    save_fpr(&mut w, s, fr + 0x18, 20);
    let none = Hold { s2_s5: None, lp: None };
    hold(&mut w, s, none);
    let (a, b) = if call_c(&mut w, 0x60, &[], imports::func_8002F054) != 0 {
        (fl(&w, ROM_A), fl(&w, ROM_A + 4))
    } else {
        let r1 = call_c(&mut w, 0x60, &[], imports::func_80082BE0);
        let a = (r1 as u32 as i32) as f32 / 2_147_483_648.0 * 0.5 + 0.5;
        hold(&mut w, s, none);
        let r2 = call_c(&mut w, 0x60, &[], imports::func_80082BE0);
        let b = (r2 as u32 as i32) as f32 / 2_147_483_648.0 * 0.5 + 0.5;
        (a, b)
    };
    wf(&mut w, fr + 0x54, a);
    if word(&w, MARKS_N) == 0 {
        return Some((w, seen));
    }
    hold(&mut w, s, none);
    call_c(&mut w, 0x60, &[(A0, 0)], imports::func_80011EA4);
    hold(&mut w, s, none);
    call_c(&mut w, 0x60, &[(A0, 0x2E)], imports::func_800141EC);
    let first = mul(mul(255.0, a)?, fl(&w, FADE))?;
    hold(&mut w, s, Hold { s2_s5: Some((sext(FADE), 0x2E)), lp: None });
    call_c(&mut w, 0x60, &[(A0, 0), (A1, 0xFF), (A2, 0), (A3, alpha(first))], imports::func_80011F04);
    let (mut prev, mut glyph, mut i) = (0u64, 0x2Eu64, 0u64);
    seen.zero = word(&w, MARKS_N) == 0;
    loop {
        // A count the display list overwrote with a large word: outside the
        // domain (the loop would run past the list for minutes).
        let n = word(&w, MARKS_N) as i32;
        if n > 64 {
            return None;
        }
        if i as i64 >= i64::from(n) {
            break;
        }
        let k = u64::from(byte(&w, MARKS_K.wrapping_add(i as u32)));
        if k != prev {
            prev = k;
            let f = fl(&w, FADE);
            let (rgb, x) = match k {
                1 => ((0, 0xFF, 0xFF), mul(255.0, f)?),
                2 => ((0xFF, 0xFF, 0), mul(mul(255.0, b)?, f)?),
                _ => {
                    if glyph != 0x58 {
                        glyph = 0x58;
                        seen.switched += 1;
                        hold(&mut w, s, Hold { s2_s5: Some((sext(FADE), glyph)), lp: Some((prev, i, glyph)) });
                        call_c(&mut w, 0x60, &[(A0, 0x58)], imports::func_800141EC);
                    }
                    // The fade factor is read after the glyph's set-up.
                    let f = fl(&w, FADE);
                    if k == 3 {
                        ((0, 0, 0xFF), mul(255.0, f)?)
                    } else {
                        ((0x64, 0xFF, 0x64), mul(mul(255.0, f)?, b)?)
                    }
                }
            };
            seen.colours[(k as usize).min(4)] += 1;
            hold(&mut w, s, Hold { s2_s5: Some((sext(FADE), glyph)), lp: Some((prev, i, glyph)) });
            call_c(&mut w, 0x60, &[(A0, rgb.0), (A1, rgb.1), (A2, rgb.2), (A3, alpha(x))], imports::func_80011F04);
        }
        let x = sext16(half(&w, MARKS_XY.wrapping_add(4 * i as u32)));
        let y = sext16(half(&w, MARKS_XY.wrapping_add(4 * i as u32 + 2)));
        hold(&mut w, s, Hold { s2_s5: Some((sext(FADE), glyph)), lp: Some((prev, i, glyph)) });
        call_c(&mut w, 0x60, &[(A0, x), (A1, y), (A2, 0x70)], imports::func_80014568);
        seen.drawn += 1;
        i += 1;
    }
    hold(&mut w, s, Hold { s2_s5: Some((sext(FADE), glyph)), lp: None });
    call_c(&mut w, 0x60, &[], imports::func_80014C98);
    wr(&mut w, MARKS_N, 0);
    Some((w, seen))
}

fn marks_case(p: &Marks) -> Result<Option<MarksSeen>, TestCaseError> {
    let _count = hw::install_count(vec![p.count0]);
    let s = marks_state(p);
    let Some((want, seen)) = marks_model(&s) else { return Ok(None) };
    let after = run("func_8003E59C", misc::func_8003E59C, &s)?;
    same_memory(&after, &want)?;
    Ok(Some(seen))
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    /// Both sources of the factors (ROM floats, perturbed, or two draws of
    /// the generator, seeded or not), counts 0, small, up to 23 and
    /// negative, kinds 0..5 repeated and changing (and bytes from 0x80),
    /// fade factors in [0, 1) and any float, fonts of each format, and the
    /// display list placed over the count or the fade factor.
    #[test]
    fn func_8003E59C(p in marks()) {
        let r = marks_case(&p)?;
        prop_assume!(r.is_some());
    }
}

/// The strategy reaches what it should, by the model alone: every colour,
/// the glyph switch, and cases ended early by an overwritten count.
#[test]
fn func_8003E59C_coverage() {
    use proptest::strategy::ValueTree;
    use proptest::test_runner::TestRunner;
    let mut runner = TestRunner::deterministic();
    let (mut ran, mut total, mut switched) = (0, [0usize; 5], 0);
    let (mut short, mut zero) = (0, 0);
    for _ in 0..300 {
        let p = marks().new_tree(&mut runner).unwrap().current();
        let _count = hw::install_count(vec![p.count0]);
        if let Some((_, seen)) = marks_model(&marks_state(&p)) {
            ran += 1;
            for k in 0..5 {
                total[k] += seen.colours[k];
            }
            switched += seen.switched;
            zero += usize::from(seen.zero);
            if matches!(p.over, Some((0, _))) && (p.n as i32) > 0 && seen.drawn < p.n as usize {
                short += 1;
            }
        }
    }
    println!("{ran} of 300 ran: colours {total:?}, {switched} switches, {short} ended early, {zero} zeroed before the loop");
    assert!(ran > 240);
    assert!(total.iter().all(|&c| c > 30) && switched > 50 && short > 3 && zero > 3);
}

/// The ROM's factors are what the strategy perturbs: read them, and run a
/// case with them as they are.
#[test]
fn func_8003E59C_rom_factors() {
    let (a, b) = (f32::from_bits(rom_word(ROM_A)), f32::from_bits(rom_word(ROM_A + 4)));
    assert!(!a.is_nan() && !b.is_nan());
    let p = Marks {
        seed: 7,
        fade_on: 1,
        ab: None,
        fade: 0.75,
        n: 8,
        kinds: vec![0, 1, 2, 2, 3, 4, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
        seeded: true,
        state0: 1,
        count0: 0,
        font: (0, 1, 0x20, 0x7F),
        screen: (320, 240),
        over: None,
    };
    assert!(marks_case(&p).unwrap().is_some());
}

// ---- func_80040050: a timer with a warning sound ----

const TIMER: u32 = 0x800A_4AD4;
const ACC: u32 = 0x800A_6664;
const DT: u32 = 0x8012_0BF0;
const TO: u32 = 0x8030_4000;
const TP: u32 = 0x8030_0000;
const TQ: u32 = 0x8030_3000;
const TR: u32 = 0x8030_3100;

fn wd(s: &mut State, a: u32, v: f64) {
    let b = v.to_bits();
    wr(s, a, (b >> 32) as u32);
    wr(s, a + 4, b as u32);
}

fn dbl(s: &State, a: u32) -> f64 {
    f64::from_bits(u64::from(word(s, a)) << 32 | u64::from(word(s, a + 4)))
}

#[derive(Clone, Debug)]
struct Timer {
    seed: u64,
    x: f32,
    t: f32,
    acc: f32,
    dt: f64,
    /// `p` null, and the word `[[[p + 0x1E70] + 0x18]]` 14 or not.
    p: (bool, bool),
    p60: u32,
}

/// Near the thresholds: -1, -2, 6, 100, and their neighbours.
fn near_marks() -> BoxedStrategy<f32> {
    prop_oneof![
        Just(-1.0f32),
        Just(-2.0f32),
        Just(6.0f32),
        Just(100.0f32),
        prop::sample::select(vec![-1.0f32, -2.0, 6.0, 100.0]).prop_map(|v| v.next_up()),
        prop::sample::select(vec![-1.0f32, -2.0, 6.0, 100.0]).prop_map(|v| v.next_down()),
    ]
    .boxed()
}

fn timer() -> BoxedStrategy<Timer> {
    let val = || prop_oneof![3 => near_marks(), 3 => -3.0f32..12.0, 2 => -10.0f32..120.0, 1 => float(), 1 => Just(f32::NAN)];
    (
        any::<u64>(),
        val(),
        val(),
        prop_oneof![3 => -10.0f32..10.0, 1 => float()],
        prop_oneof![Just(0.0f64), Just(1.0 / 60.0), Just(0.5), 0.0f64..0.2, -1.0f64..10.0, any::<f64>().prop_filter("not NaN", |d| !d.is_nan())],
        (prop_oneof![1 => Just(true), 4 => Just(false)], any::<bool>()),
        any::<u32>(),
    )
        .prop_map(|(seed, x, t, acc, dt, p, p60)| Timer { seed, x, t, acc, dt, p, p60 })
        .boxed()
}

fn timer_state(p: &Timer) -> State {
    let mut s = state(p.seed);
    s.randomise_memory(p.seed ^ 0x4000, TO, 0x100);
    s.randomise_memory(p.seed ^ 0x2038, 0x800D_2038, 0x100);
    s.randomise_memory(p.seed ^ 0x3680, 0x8011_3680, 0x10);
    s.randomise_memory(p.seed ^ 0xB77C, 0x8009_B77C, 4);
    s.randomise_memory(p.seed ^ 0x0BE8, 0x8012_0BE8, 8);
    wf(&mut s, TIMER, p.t);
    wf(&mut s, ACC, p.acc);
    wd(&mut s, DT, p.dt);
    let (null, fourteen) = p.p;
    wr(&mut s, TO + 0xF4, if null { 0 } else { TP });
    wr(&mut s, TP + 0x60, p.p60);
    wr(&mut s, TP + 0x1E70, TQ);
    wr(&mut s, TQ + 0x18, TR);
    let r = s.rdram.as_words()[((TR - 0x8000_0000) / 4) as usize];
    wr(&mut s, TR, if fourteen { 14 } else { r });
    s.ctx.gpr[A0] = sext(TO);
    s.ctx.gpr[A1] = sext(p.x.to_bits());
    s
}

#[derive(Default, Debug)]
struct TimerSeen {
    sound: bool,
    zeroed: bool,
    advanced: bool,
}

fn timer_model(s: &State) -> Option<(State, TimerSeen)> {
    let mut w = s.clone();
    let fr = SP_AT - 0x38;
    let mut seen = TimerSeen::default();
    saves(&mut w, s, 0x38, &[(0x1C, RA)]);
    let x = f32::from_bits(s.ctx.gpr[A1] as u32);
    let o = s.ctx.gpr[A0] as u32;
    let mut pp = word(&w, o + 0xF4);
    let t0 = fl(&w, TIMER);
    let mut t = t0;
    if x == -1.0 {
        wf(&mut w, TIMER, x);
        t = fl(&w, TIMER);
    }
    let dt = dbl(&w, DT);
    if x == -2.0 {
        if t != -1.0 {
            let v = (f64::from(ok(t)?) + dt) as f32;
            wf(&mut w, TIMER, v);
            t = fl(&w, TIMER);
        }
    } else if t < x {
        wf(&mut w, TIMER, x);
        t = fl(&w, TIMER);
    }
    if t == -1.0 {
        return Some((w, seen));
    }
    if 6.0 <= t && t0 < 6.0 && x < 100.0 && pp != 0 && word(&w, word(&w, word(&w, pp + 0x1E70) + 0x18)) != 14 {
        seen.sound = true;
        wr(&mut w, fr + 0x10, 0);
        wr(&mut w, fr + 0x24, pp);
        call_c(&mut w, 0x38, &[(A0, 0x74), (A1, 6), (A2, sext(0x3E80_0000)), (A3, sext(0x3F00_0000))], imports::func_80008B14);
        t = fl(&w, TIMER);
        pp = word(&w, fr + 0x24);
    }
    if t < 6.0 {
        seen.zeroed = true;
        wf(&mut w, ACC, 0.0);
    } else if pp != 0 && word(&w, pp + 0x60) & 0x20 != 0 {
        seen.advanced = true;
        let a = ok(fl(&w, ACC))?;
        wf(&mut w, ACC, (f64::from(a) + dt) as f32);
    }
    Some((w, seen))
}

fn timer_case(p: &Timer) -> Result<Option<TimerSeen>, TestCaseError> {
    let s = timer_state(p);
    let Some((want, seen)) = timer_model(&s) else { return Ok(None) };
    let after = run("func_80040050", misc::func_80040050, &s)?;
    same_memory(&after, &want)?;
    Ok(Some(seen))
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1024))]

    /// `x` and `T` at -1, -2, 6, 100 and their neighbours, in ranges around
    /// them, any float and NaN; the accumulator, frame times from 0 to any;
    /// `p` null or not, the word 14 or not.
    #[test]
    fn func_80040050(p in timer()) {
        let r = timer_case(&p)?;
        prop_assume!(r.is_some());
    }
}

/// Exact landings: `T + dt` equal to -1.0 (the advance stops), 6.0 (the
/// sound and the accumulator), `T == x` (no raise), `T0 = 6.0` (no sound),
/// `x = 100.0` (no sound); `T` and `x` zeros of opposite signs (equal, so
/// not raised: only the stored sign shows a `<=`).
#[test]
fn func_80040050_ties() {
    let base = Timer { seed: 3, x: -2.0, t: -1.5, acc: 1.25, dt: 0.5, p: (false, false), p60: 0x20 };
    let cases = [
        base.clone(),
        Timer { t: 5.5, ..base.clone() },
        Timer { x: 6.0, t: 6.0, ..base.clone() },
        Timer { x: 7.0, t: 6.0, ..base.clone() },
        Timer { x: 100.0, t: 5.0, ..base.clone() },
        Timer { x: 100.0f32.next_down(), t: 5.0, ..base.clone() },
        Timer { x: 6.0, t: 6.0f32.next_down(), ..base.clone() },
        Timer { x: -1.0, t: 7.0, ..base.clone() },
        Timer { x: -2.0, t: -1.0, ..base.clone() },
        Timer { x: 0.0, t: -0.0, ..base.clone() },
        Timer { x: -0.0, t: 0.0, ..base.clone() },
    ];
    let mut sounds = 0;
    for (k, p) in cases.iter().enumerate() {
        let seen = timer_case(p).unwrap_or_else(|e| panic!("case {k}: {e}")).expect("in the domain");
        sounds += usize::from(seen.sound);
    }
    assert_eq!(sounds, 3);
}

/// The strategy reaches every path, by the model alone.
#[test]
fn func_80040050_coverage() {
    use proptest::strategy::ValueTree;
    use proptest::test_runner::TestRunner;
    let mut runner = TestRunner::deterministic();
    let (mut ran, mut sound, mut zeroed, mut advanced) = (0, 0, 0, 0);
    for _ in 0..1000 {
        let p = timer().new_tree(&mut runner).unwrap().current();
        if let Some((_, seen)) = timer_model(&timer_state(&p)) {
            ran += 1;
            sound += usize::from(seen.sound);
            zeroed += usize::from(seen.zeroed);
            advanced += usize::from(seen.advanced);
        }
    }
    println!("{ran} ran: {sound} sounds, {zeroed} zeroed, {advanced} advanced");
    assert!(ran > 900 && sound > 20 && zeroed > 100 && advanced > 100);
}

// ---- func_800401FC: a light blended toward its target slot ----

const LO: u32 = 0x8030_5000;
const LB: u32 = 0x8030_6000;
const K1: u32 = 0x800A_AC38;
const K3: u32 = 0x800A_AC40;

fn add(a: f32, b: f32) -> Option<f32> {
    Some(ok(a)? + ok(b)?)
}

fn sub(a: f32, b: f32) -> Option<f32> {
    Some(ok(a)? - ok(b)?)
}

fn div(a: f32, b: f32) -> Option<f32> {
    Some(ok(a)? / ok(b)?)
}

/// Moderate finite floats with full mantissas, and the edges that stay
/// finite through a few products.
fn fin() -> BoxedStrategy<f32> {
    prop_oneof![
        4 => -100.0f32..100.0,
        2 => -2.0f32..2.0,
        1 => -1.0e4f32..1.0e4,
        1 => (-4i32..=4).prop_map(|n| n as f32),
        1 => Just(-0.0f32),
        1 => (1u32..0x0080_0000).prop_map(f32::from_bits),
    ]
    .boxed()
}

#[derive(Clone, Debug)]
struct Light {
    seed: u64,
    flags: u32,
    i: i32,
    mode: u32,
    /// The ten triples of [`TRIPLES`], 30 floats.
    vals: Vec<f32>,
    p: [f32; 3],
    q: [f32; 3],
    s: f32,
    dt: f64,
    /// `K1` written, and `K2` as `K1 + 0.5` (else the ROM's).
    k1: Option<f32>,
    /// `K3` written equal to the unfused `|V|^2` (0), to the larger of it
    /// and the variant with product `j` fused (1 + j), or just above it
    /// (4); else random or the ROM's.
    k3: Option<u8>,
    k3_any: f32,
    count0: u32,
    seeded: bool,
    state0: u32,
}

fn light() -> BoxedStrategy<Light> {
    (
        (
            any::<u64>(),
            prop_oneof![2 => any::<u32>(), 2 => any::<u32>().prop_map(|f| f & 0x7F), 1 => any::<u32>().prop_map(|f| f | 1), 1 => any::<u32>().prop_map(|f| f & 0x8000_007F)],
            prop_oneof![4 => 0i32..12, 1 => -3i32..0, 1 => 12i32..16, 1 => any::<i32>()],
            prop_oneof![2 => Just(0u32), 2 => Just(1u32), 1 => Just(2u32), 1 => any::<u32>()],
        ),
        prop::collection::vec(fin(), 30),
        (prop::array::uniform3(fin()), prop::array::uniform3(fin())),
        (prop_oneof![2 => -0.5f32..1.5, 1 => fin(), 1 => Just(0.0f32), 1 => Just(-0.0f32), 1 => Just(1.0f32)], prop_oneof![Just(0.0f64), Just(1.0 / 60.0), 0.0f64..0.5, -0.5f64..2.0]),
        (prop_oneof![3 => Just(None), 1 => fin().prop_map(Some), 1 => prop::sample::select(vec![1.0f32, 0.5, 1.5, 0.0]).prop_map(Some)], prop_oneof![2 => Just(None), 3 => (0u8..5).prop_map(Some)], fin()),
        (any::<u32>(), any::<bool>(), any::<u32>()),
    )
        .prop_map(|((seed, flags, i, mode), vals, (p, q), (s, dt), (k1, k3, k3_any), (count0, seeded, state0))| Light { seed, flags, i, mode, vals, p, q, s, dt, k1, k3, k3_any, count0, seeded, state0 })
        .boxed()
}

/// Offsets in `o` of the ten triples in `Light::vals`: `A`, `V`, `B`, `A'`,
/// `V'`, `B'`, `A*`, `V*`, `B*`, `D`.
const TRIPLES: [u32; 10] = [0x2E8, 0x2F4, 0x300, 0x30C, 0x318, 0x324, 0x334, 0x340, 0x34C, 0x358];

fn light_state(p: &Light) -> State {
    let mut s = state(p.seed);
    s.randomise_memory(p.seed ^ 0x5000, LO, 0x400);
    s.randomise_memory(p.seed ^ 0x6000, LB, 0x400);
    s.randomise_memory(p.seed ^ 0x73C0, LB + 0x13C0, 0x10);
    s.randomise_memory(p.seed ^ 0x3DC8, 0x800A_3DB0, 0x300);
    wr(&mut s, LO + 0x2E4, p.flags);
    for (k, &off) in TRIPLES.iter().enumerate() {
        for c in 0..3 {
            wf(&mut s, LO + off + 4 * c, p.vals[3 * k + c as usize]);
        }
    }
    wf(&mut s, LO + 0x398, p.s);
    wd(&mut s, DT, p.dt);
    wr(&mut s, LB + 0x300, p.i as u32);
    wr(&mut s, LB + 0x304, p.mode);
    for c in 0..3 {
        wf(&mut s, LB + 0x50 + 4 * c, p.p[c as usize]);
        wf(&mut s, LB + 0x13C0 + 4 * c, p.q[c as usize]);
    }
    if let Some(k) = p.k1 {
        // `K2` (the next word) is loaded on the `0 <= q` side, where only
        // the repeated computation's other branch could use it.
        wf(&mut s, K1, k);
        wf(&mut s, K1 + 4, k + 0.5);
    }
    wb(&mut s, SEEDED, u8::from(p.seeded));
    wr(&mut s, RSTATE, p.state0);
    s.ctx.gpr[A0] = sext(LO);
    s.ctx.gpr[A1] = sext(LB);
    // K3 against the blended |V|^2 (the model alone; K3 doesn't change
    // what it computes before the test).
    if let Some(j) = p.k3 {
        let _count = hw::install_count(vec![p.count0]);
        if let Some((_, seen)) = light_model(&s) {
            if let Some((l, fused)) = seen.len2 {
                let k = match j {
                    0 => l,
                    4 => l.next_up(),
                    _ => {
                        let v = fused[j as usize - 1];
                        if v.is_nan() { l } else { l.max(v) }
                    }
                };
                wf(&mut s, K3, k);
            }
        }
    } else if p.k3_any.to_bits() & 1 == 0 {
        wf(&mut s, K3, p.k3_any);
    }
    s
}

#[derive(Default, Debug)]
struct LightSeen {
    snap: bool,
    copied: bool,
    toward: bool,
    pulse: bool,
    above: bool,
    blend: bool,
    clamped: bool,
    saved: bool,
    flicker: bool,
    off: bool,
    lit: bool,
    /// The unfused `|V|^2` and its three fused variants.
    len2: Option<(f32, [f32; 3])>,
}

fn light_hold(w: &mut State, s: &State) {
    w.ctx.gpr[S0] = s.ctx.gpr[A0];
    w.ctx.gpr[S1] = s.ctx.gpr[A1];
}

fn copy3(w: &mut State, from: u32, to: u32) {
    for c in 0..3 {
        let v = word(w, from + 4 * c);
        wr(w, to + 4 * c, v);
    }
}

fn not_nan3(w: &State, a: u32) -> Option<()> {
    (0..3).all(|c| !fl(w, a + 4 * c).is_nan()).then_some(())
}

fn light_model(s: &State) -> Option<(State, LightSeen)> {
    let mut w = s.clone();
    let fr = SP_AT - 0x90;
    let mut seen = LightSeen::default();
    saves(&mut w, s, 0x90, &[(0x1C, RA), (0x18, S1), (0x14, S0)]);
    wr(&mut w, fr + 0x84, 0);
    let (o, b) = (s.ctx.gpr[A0] as u32, s.ctx.gpr[A1] as u32);
    if (word(&w, b + 0x300) as i32) < 0 {
        return Some((w, seen));
    }
    copy3(&mut w, o + 0x2F4, fr + 0x78);
    let mut f = word(&w, o + 0x2E4);
    if f & 0x40 != 0 {
        wr(&mut w, o + 0x2E4, f & !0x40);
        wr(&mut w, fr + 0x84, 1);
        f = word(&w, o + 0x2E4);
    }
    if f & 1 != 0 {
        if f & 0x8000_0000 != 0 {
            seen.snap = true;
            copy3(&mut w, o + 0x334, o + 0x2E8);
            wr(&mut w, o + 0x2E4, f & 0x7FFF_FFFF);
            wr(&mut w, o + 0x2E4, f & 0x7FFF_FFFE);
            wr(&mut w, o + 0x2E4, f & 0x7FFF_FFFC);
            copy3(&mut w, o + 0x34C, o + 0x300);
            copy3(&mut w, o + 0x340, o + 0x2F4);
            wr(&mut w, fr + 0x84, 1);
            not_nan3(&w, o + 0x2F4)?;
            light_hold(&mut w, s);
            call_c(&mut w, 0x90, &[(A0, sext(o + 0x2F4))], imports::func_800154D0);
        } else {
            if f & 2 != 0 {
                seen.copied = true;
                copy3(&mut w, o + 0x2F4, o + 0x318);
                copy3(&mut w, o + 0x300, o + 0x324);
                copy3(&mut w, o + 0x2E8, o + 0x30C);
                wr(&mut w, o + 0x2E4, f & !2);
            }
            copy3(&mut w, o + 0x340, o + 0x2F4);
            copy3(&mut w, o + 0x34C, o + 0x300);
            copy3(&mut w, o + 0x334, o + 0x2E8);
        }
        f = word(&w, o + 0x2E4);
    }
    let (px, py, pz) = (fl(&w, b + 0x50), fl(&w, b + 0x54), fl(&w, b + 0x58));
    if f & 8 != 0 {
        seen.toward = true;
        for c in 0..3 {
            let v = sub(fl(&w, b + 0x50 + 4 * c), fl(&w, o + 0x340 + 4 * c))?;
            wf(&mut w, o + 0x2F4 + 4 * c, v);
        }
        wr(&mut w, fr + 0x84, 1);
        not_nan3(&w, o + 0x2F4)?;
        light_hold(&mut w, s);
        call_c(&mut w, 0x90, &[(A0, sext(o + 0x2F4))], imports::func_800154D0);
        f = word(&w, o + 0x2E4);
    }
    if f & 4 != 0 {
        seen.pulse = true;
        let (dx, dy, dz) = (fl(&w, o + 0x358), fl(&w, o + 0x35C), fl(&w, o + 0x360));
        let d = add(mul(dz, pz)?, add(mul(px, dx)?, mul(py, dy)?)?)?;
        wr(&mut w, fr + 0x84, 1);
        let bx = fl(&w, o + 0x34C);
        let by = word(&w, o + 0x350);
        wr(&mut w, fr + 0x2C, by);
        let bz = word(&w, o + 0x354);
        wr(&mut w, fr + 0x28, bz);
        let q = div(d, 100.0)?;
        let k1 = fl(&w, K1);
        let n = if !(q < 0.0) { fpu::trunc_w_s(q) } else { fpu::trunc_w_s(sub(q, k1)?) };
        let r = sub(d, mul(n as i32 as f32, 100.0)?)?;
        let mut t = sub(50.0, r)?;
        if 50.0 < r {
            seen.above = true;
            t = -t;
        }
        let t0 = div(t, 50.0)?;
        f = word(&w, o + 0x2E4);
        wf(&mut w, o + 0x300, mul(bx, t0)?);
        let v = mul(fl(&w, fr + 0x2C), t0)?;
        wf(&mut w, o + 0x304, v);
        let v = mul(fl(&w, fr + 0x28), t0)?;
        wf(&mut w, o + 0x308, v);
    }
    if f & 1 != 0 {
        seen.blend = true;
        let dt = dbl(&w, DT);
        if dt.is_nan() {
            return None;
        }
        let s1 = (f64::from(ok(fl(&w, o + 0x398))?) - dt / 0.5) as f32;
        wf(&mut w, o + 0x398, s1);
        wr(&mut w, fr + 0x84, 1);
        let mut sv = fl(&w, o + 0x398);
        if sv < 0.0 {
            seen.clamped = true;
            let f2 = word(&w, o + 0x2E4);
            wf(&mut w, o + 0x398, 0.0);
            sv = fl(&w, o + 0x398);
            wr(&mut w, o + 0x2E4, f2 & !1);
        }
        let u = sub(1.0, sv)?;
        for (from, cur) in [(0x30C, 0x2E8), (0x310, 0x2EC), (0x314, 0x2F0), (0x324, 0x300), (0x328, 0x304), (0x32C, 0x308), (0x318, 0x2F4), (0x31C, 0x2F8), (0x320, 0x2FC)] {
            let v = add(mul(fl(&w, o + from), sv)?, mul(u, fl(&w, o + cur))?)?;
            wf(&mut w, o + cur, v);
        }
        let (x, y, z) = (fl(&w, o + 0x2F4), fl(&w, o + 0x2F8), fl(&w, o + 0x2FC));
        let xy = add(mul(x, x)?, mul(y, y)?)?;
        let l = add(mul(z, z)?, xy)?;
        let fused = [z.mul_add(z, x.mul_add(x, y * y)), z.mul_add(z, y.mul_add(y, x * x)), z.mul_add(z, xy)];
        seen.len2 = Some((l, fused));
        if l < fl(&w, K3) {
            seen.saved = true;
            copy3(&mut w, o + 0x2F4, fr + 0x78);
        }
        f = word(&w, o + 0x2E4);
    }
    if f & 0x10 != 0 {
        seen.flicker = true;
        light_hold(&mut w, s);
        let r = call_c(&mut w, 0x90, &[], imports::func_80082BE0);
        let k = (r as u32 as i32) as f32 / 2_147_483_648.0 * 0.5 + 0.5;
        wf(&mut w, fr + 0x6C, 200.0 * k);
        wf(&mut w, fr + 0x70, 200.0 * k);
        wf(&mut w, fr + 0x74, 255.0 * k);
        for c in 0..3 {
            let v = sub(fl(&w, b + 0x50 + 4 * c), fl(&w, b + 0x13C0 + 4 * c))?;
            wf(&mut w, fr + 0x60 + 4 * c, v);
        }
        light_hold(&mut w, s);
        call_c(&mut w, 0x90, &[(A0, sext(fr + 0x60))], imports::func_800154D0);
        not_nan3(&w, fr + 0x60)?;
        let f2 = word(&w, o + 0x2E4);
        wr(&mut w, o + 0x2E4, f2 | 0x20);
        light_hold(&mut w, s);
        let i = sext(word(&w, b + 0x300));
        call_c(&mut w, 0x90, &[(A0, i), (A1, 1), (A2, sext(fr + 0x6C)), (A3, sext(fr + 0x60))], imports::func_80086B8C);
    } else if f & 0x20 != 0 {
        seen.off = true;
        wr(&mut w, o + 0x2E4, f & !0x20);
        light_hold(&mut w, s);
        let i = sext(word(&w, b + 0x300));
        call_c(&mut w, 0x90, &[(A0, i), (A1, 0), (A2, sext(fr + 0x6C)), (A3, sext(fr + 0x60))], imports::func_80086B8C);
    }
    if word(&w, fr + 0x84) != 0 {
        seen.lit = true;
        not_nan3(&w, o + 0x2F4)?;
        light_hold(&mut w, s);
        if word(&w, b + 0x304) == 0 {
            let i = sext(word(&w, b + 0x300));
            call_c(&mut w, 0x90, &[(A0, i), (A1, sext(o + 0x2E8)), (A2, sext(o + 0x300)), (A3, sext(o + 0x2F4))], imports::func_80086A20);
        } else {
            copy3(&mut w, o + 0x2E8, fr + 0x54);
            copy3(&mut w, o + 0x300, fr + 0x48);
            if word(&w, b + 0x304) == 1 {
                wf(&mut w, fr + 0x54, 0.0);
                wf(&mut w, fr + 0x58, 0.0);
            } else {
                wf(&mut w, fr + 0x58, 0.0);
                wf(&mut w, fr + 0x5C, 0.0);
            }
            let i = sext(word(&w, b + 0x300));
            call_c(&mut w, 0x90, &[(A0, i), (A1, sext(fr + 0x54)), (A2, sext(fr + 0x48)), (A3, sext(o + 0x2F4))], imports::func_80086A20);
        }
    }
    Some((w, seen))
}

fn light_case(p: &Light) -> Result<Option<LightSeen>, TestCaseError> {
    let _count = hw::install_count(vec![p.count0]);
    let s = light_state(p);
    let Some((want, seen)) = light_model(&s) else { return Ok(None) };
    let after = run("func_800401FC", misc::func_800401FC, &s)?;
    same_memory(&after, &want)?;
    Ok(Some(seen))
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1024))]

    /// Any flags (and the low seven with bit 31), light indices in and
    /// outside 0..12 and negative, modes 0, 1 and others, moderate floats
    /// with full mantissas and signed zeros, fractions around [0, 1] and
    /// frame times, `K1` perturbed, `K3` at the blended `|V|^2` or split
    /// between it and a fused variant.
    #[test]
    fn func_800401FC(p in light()) {
        let r = light_case(&p)?;
        prop_assume!(r.is_some());
    }
}

/// The strategy reaches every step, by the model alone.
#[test]
fn func_800401FC_coverage() {
    use proptest::strategy::ValueTree;
    use proptest::test_runner::TestRunner;
    let mut runner = TestRunner::deterministic();
    let mut ran = 0;
    let mut n = [0usize; 11];
    for _ in 0..1000 {
        let p = light().new_tree(&mut runner).unwrap().current();
        let _count = hw::install_count(vec![p.count0]);
        if let Some((_, e)) = light_model(&light_state(&p)) {
            ran += 1;
            for (k, b) in [e.snap, e.copied, e.toward, e.pulse, e.above, e.blend, e.clamped, e.saved, e.flicker, e.off, e.lit].into_iter().enumerate() {
                n[k] += usize::from(b);
            }
        }
    }
    println!("{ran} ran: snap, copied, toward, pulse, above, blend, clamped, saved, flicker, off, lit = {n:?}");
    assert!(ran > 900 && n.iter().all(|&c| c > 40));
}

// ---- func_80042EEC: camera and fog parameters eased toward targets ----

const VO: u32 = 0x8030_7000;
const VNODE: u32 = 0x8030_7800;
const FROZEN_V: u32 = 0x800A_4AB8;
const FROZEN_U: u32 = 0x800A_4ABC;
const FROZEN_FOG: u32 = 0x800A_4AB4;
const SAVED: u32 = 0x800A_4AC0;
const KS_FOV: [u32; 2] = [0x800A_ACA8, 0x800A_ACB0];
const KS_RGB: [u32; 3] = [0x800A_ACB8, 0x800A_ACC0, 0x800A_ACC8];
const CAMS: u32 = 0x8012_0DF0;
const RECS: u32 = 0x8014_8B3C;

#[derive(Clone, Debug)]
struct View {
    seed: u64,
    /// `[0x800A4AB8]`, `[0x800A4ABC]`, `[0x800A4AB4]` nonzero.
    frozen: (bool, bool, bool),
    /// The saved `u`, `v`, `w` and the saved fog words.
    saved: ([f32; 3], u32, u32),
    flags: u32,
    /// `C`, `T` (the field of view) and `N`, `E` (the fog).
    fov: (f32, f32),
    fog: (f32, f32),
    /// `u` (`+0x2B0`), `w` (`+0x2B4`), `z` (`+0x2B8`).
    uwz: [f32; 3],
    /// Current and target colour words.
    rgb: [i32; 3],
    target: [i32; 3],
    dt: f64,
    /// The five ROM doubles written (else the ROM's).
    ks: Option<[f64; 5]>,
    k: i32,
    /// `[0x800A52B8]` nonzero, bit 0 of `[0x801210D0]`, `[0x800A6950]`
    /// nonzero, the node present.
    gates: (bool, bool, bool, bool),
    /// The camera record's `+0x134`, `+0x148`, `+0x150`.
    cam: [f32; 3],
}

/// Values around the 0.0 and -1.0 the function compares with.
fn eased() -> BoxedStrategy<f32> {
    prop_oneof![4 => -10.0f32..100.0, 1 => Just(0.0f32), 1 => Just(-0.0f32), 1 => Just(-1.0f32), 1 => float(), 1 => (0u32..64).prop_map(|n| n as f32 * 0.25)].boxed()
}

fn colour() -> BoxedStrategy<i32> {
    prop_oneof![4 => 0i32..256, 1 => -300i32..300, 1 => Just(0i32), 1 => any::<i32>(), 1 => Just(i32::MIN), 1 => Just(i32::MAX)].boxed()
}

fn view() -> BoxedStrategy<View> {
    (
        (any::<u64>(), (prop_oneof![3 => Just(false), 1 => Just(true)], prop_oneof![3 => Just(false), 1 => Just(true)], prop_oneof![3 => Just(false), 1 => Just(true)]), (prop::array::uniform3(eased()), any::<u32>(), colour().prop_map(|c| c as u32))),
        (any::<u32>(), (eased(), eased()), (eased(), eased()), prop_oneof![3 => prop::array::uniform3(eased()), 1 => prop::array::uniform3(-10.0f32..-0.001)]),
        (prop::array::uniform3(colour()), prop::array::uniform3(colour()), prop_oneof![Just(0.0f64), Just(1.0 / 60.0), 0.0f64..0.1, -0.1f64..1.0, 0.0f64..2.0e4]),
        (prop_oneof![3 => Just(None), 1 => prop::array::uniform5(prop_oneof![-3.0e3f64..3.0e3, Just(0.0f64), Just(-1.0f64)]).prop_map(Some)], prop_oneof![4 => 0i32..4, 1 => -2i32..8], any::<(bool, bool, bool, bool)>(), prop::array::uniform3(prop_oneof![0.5f32..200.0, -100.0f32..-0.5])),
    )
        .prop_map(|((seed, frozen, saved), (flags, fov, fog, uwz), (rgb, target, dt), (ks, k, gates, cam))| View { seed, frozen, saved, flags, fov, fog, uwz, rgb, target, dt, ks, k, gates, cam })
        .boxed()
}

fn view_state(p: &View) -> State {
    let mut s = state(p.seed);
    s.randomise_memory(p.seed ^ 0x7000, VO, 0x300);
    s.randomise_memory(p.seed ^ 0x7800, VNODE, 0x10);
    s.randomise_memory(p.seed ^ 0x8B30, RECS - 0x20, 0x100);
    s.randomise_memory(p.seed ^ 0x3D44, 0x800A_3D40, 0x14);
    s.randomise_memory(p.seed ^ 0x88B8, 0x8014_88B8, 8);
    s.randomise_memory(p.seed ^ 0x6980, 0x800D_6978, 0x10);
    s.randomise_memory(p.seed ^ 0xB7D0, 0x8009_B7D0, 0x10);
    s.randomise_memory(p.seed ^ 0x76F0, 0x800D_76F0, 4);
    let (fv, fu, ff) = p.frozen;
    wr(&mut s, FROZEN_V, u32::from(fv));
    wr(&mut s, FROZEN_U, u32::from(fu) << 8);
    wr(&mut s, FROZEN_FOG, if ff { 0x8000_0000 } else { 0 });
    let (uvw, on, near) = p.saved;
    wf(&mut s, SAVED, uvw[0]);
    wf(&mut s, SAVED + 4, uvw[1]);
    wf(&mut s, SAVED + 8, uvw[2]);
    wr(&mut s, SAVED + 0xC, on);
    wr(&mut s, SAVED + 0x10, near);
    wr(&mut s, VO + 0x74, p.k as u32);
    wr(&mut s, VO + 0x2A8, p.flags);
    wf(&mut s, VO + 0x2D4, p.fov.0);
    wf(&mut s, VO + 0x2D8, p.fov.1);
    wf(&mut s, VO + 0x2DC, p.fog.0);
    wf(&mut s, VO + 0x2E0, p.fog.1);
    for c in 0..3 {
        wf(&mut s, VO + 0x2B0 + 4 * c, p.uwz[c as usize]);
        wr(&mut s, VO + 0x2BC + 4 * c, p.rgb[c as usize] as u32);
        wr(&mut s, VO + 0x2C8 + 4 * c, p.target[c as usize] as u32);
    }
    wd(&mut s, DT, p.dt);
    if let Some(ks) = p.ks {
        for (a, k) in KS_FOV.iter().chain(KS_RGB.iter()).zip(ks) {
            wd(&mut s, *a, k);
        }
    }
    let (fixed, bit, recs, node) = p.gates;
    let w = word(&s, 0x800A_52B8);
    wr(&mut s, 0x800A_52B8, if fixed { w | 1 } else { 0 });
    let w = word(&s, 0x8012_10D0);
    wr(&mut s, 0x8012_10D0, if bit { w | 1 } else { w & !1 });
    wr(&mut s, 0x800A_6950, u32::from(recs));
    wr(&mut s, 0x8011_AC80, if node { VNODE } else { 0 });
    let cam = CAMS.wrapping_add(0x170u32.wrapping_mul(p.k as u32));
    wf(&mut s, cam + 0x134, p.cam[0]);
    wf(&mut s, cam + 0x148, p.cam[1]);
    wf(&mut s, cam + 0x150, p.cam[2]);
    s.ctx.gpr[A0] = sext(VO);
    s
}

#[derive(Default, Debug)]
struct ViewSeen {
    fov_moved: bool,
    fov_snap: bool,
    fog_moved: bool,
    fog_snap: bool,
    called: bool,
    fixed: bool,
    moved: [usize; 3],
    snapped: [usize; 3],
}

/// `f32(f64(c) - K dt)` (`up`: `+`), with the guarded operands checked.
fn ease_f(c: f32, k: f64, dt: f64, up: bool) -> Option<f32> {
    let c = f64::from(ok(c)?);
    let p = k * dt;
    if k.is_nan() || dt.is_nan() || p.is_nan() {
        return None;
    }
    Some((if up { c + p } else { c - p }) as f32)
}

/// `trunc(f64(c) -+ K dt)` as `trunc.w.d`.
fn ease_i(c: i32, k: f64, dt: f64, up: bool) -> Option<u32> {
    let p = k * dt;
    if k.is_nan() || dt.is_nan() || p.is_nan() {
        return None;
    }
    let v = if up { f64::from(c) + p } else { f64::from(c) - p };
    Some(fpu::trunc_w_d(v))
}

fn view_model(s: &State) -> Option<(State, ViewSeen)> {
    let mut w = s.clone();
    let fr = SP_AT - 0x40;
    let mut seen = ViewSeen::default();
    saves(&mut w, s, 0x40, &[(0x20, S0), (0x24, RA)]);
    let o = s.ctx.gpr[A0] as u32;
    let dt = dbl(&w, DT);
    let (wv, v);
    if word(&w, FROZEN_V) != 0 {
        wv = fl(&w, SAVED + 8);
        v = fl(&w, SAVED + 4);
    } else {
        if word(&w, o + 0x2A8) & 1 == 0 {
            v = -1.0;
        } else {
            let t = fl(&w, o + 0x2D8);
            if 0.0 < t {
                seen.fov_moved = true;
                let c = fl(&w, o + 0x2D4);
                let up = !(t < c);
                let k = dbl(&w, KS_FOV[usize::from(up)]);
                wf(&mut w, o + 0x2D4, ease_f(c, k, dt, up)?);
                let c2 = fl(&w, o + 0x2D4);
                if (!up && c2 < t) || (up && t < c2) {
                    seen.fov_snap = true;
                    wf(&mut w, o + 0x2D4, t);
                    wf(&mut w, o + 0x2D8, -1.0);
                }
            }
            v = fl(&w, o + 0x2D4);
        }
        wv = fl(&w, o + 0x2B4);
        wf(&mut w, SAVED + 8, wv);
        wf(&mut w, SAVED + 4, v);
    }
    let u = if word(&w, FROZEN_U) != 0 {
        fl(&w, SAVED)
    } else {
        let u = fl(&w, o + 0x2B0);
        wf(&mut w, SAVED, u);
        u
    };
    let z = fl(&w, o + 0x2B8);
    if word(&w, FROZEN_FOG) != 0 {
        let (on, near) = (word(&w, SAVED + 0xC), word(&w, SAVED + 0x10));
        wr(&mut w, fr + 0x2C, on);
        wr(&mut w, fr + 0x28, near);
    } else {
        let on = word(&w, o + 0x2A8) & 2;
        wr(&mut w, fr + 0x2C, on);
        if on != 0 {
            let e = fl(&w, o + 0x2E0);
            if 0.0 <= e {
                seen.fog_moved = true;
                let n = fl(&w, o + 0x2DC);
                let up = !(e < n);
                wf(&mut w, o + 0x2DC, ease_f(n, 5.0, dt, up)?);
                let n2 = fl(&w, o + 0x2DC);
                if (!up && n2 < e) || (up && e < n2) {
                    seen.fog_snap = true;
                    wf(&mut w, o + 0x2DC, e);
                    wf(&mut w, o + 0x2E0, -1.0);
                }
            }
        }
        let near = fpu::trunc_w_s(fl(&w, o + 0x2DC));
        wr(&mut w, SAVED + 0xC, on);
        wr(&mut w, fr + 0x28, near);
        wr(&mut w, SAVED + 0x10, near);
    }
    // The tests convert to double in turn (guarded), stopping at the first
    // nonnegative value.
    let mut any = false;
    for x in [u, z, wv, v] {
        if 0.0 <= f64::from(ok(x)?) {
            any = true;
            break;
        }
    }
    if any {
        seen.called = true;
        let fixed = word(&w, 0x800A_52B8) != 0 && word(&w, 0x8012_10D0) & 1 != 0;
        seen.fixed = fixed;
        let a = if fixed { 120.0 } else { u };
        // The callee converts all five and computes the record's +0x154.
        for x in [a, wv, v, z] {
            ok(x)?;
        }
        let k = word(&w, o + 0x74);
        let cam = CAMS.wrapping_add(0x170u32.wrapping_mul(k));
        let p134 = if 0.0 < a { a } else { fl(&w, cam + 0x134) };
        let p150 = fl(&w, cam + 0x150);
        let q = sub(div(45.0, p134)?, 1.0)?;
        add(1.0, mul(p150, q)?)?;
        mul(fl(&w, cam + 0x148), 1.0)?;
        wf(&mut w, fr + 0x10, v);
        wf(&mut w, fr + 0x14, z);
        w.ctx.gpr[S0] = s.ctx.gpr[A0];
        call_c(&mut w, 0x40, &[(A0, sext(k)), (A1, sext(a.to_bits())), (A2, sext(0xBF80_0000)), (A3, sext(wv.to_bits()))], imports::func_80086730);
    }
    if word(&w, o + 0x2A8) & 0x10 != 0 {
        for c in 0..3 {
            let t = word(&w, o + 0x2C8 + 4 * c);
            wr(&mut w, o + 0x2BC + 4 * c, t);
        }
    } else {
        for c in 0..3u32 {
            let (t, cur) = (word(&w, o + 0x2C8 + 4 * c) as i32, word(&w, o + 0x2BC + 4 * c) as i32);
            let at = o + 0x2BC + 4 * c;
            if t < cur {
                seen.moved[c as usize] += 1;
                let k = dbl(&w, KS_RGB[if c == 0 { 0 } else { 2 }]);
                wr(&mut w, at, ease_i(cur, k, dt, false)?);
                if (word(&w, at) as i32) < t {
                    seen.snapped[c as usize] += 1;
                    wr(&mut w, at, t as u32);
                }
            } else if cur < t {
                seen.moved[c as usize] += 1;
                let k = dbl(&w, KS_RGB[if c == 0 { 1 } else { 2 }]);
                wr(&mut w, at, ease_i(cur, k, dt, true)?);
                if t < word(&w, at) as i32 {
                    seen.snapped[c as usize] += 1;
                    wr(&mut w, at, t as u32);
                }
            }
        }
    }
    w.ctx.gpr[S0] = s.ctx.gpr[A0];
    if word(&w, fr + 0x2C) == 0 {
        call_c(&mut w, 0x40, &[(A0, 0)], imports::func_80038DBC);
    } else {
        let f = word(&w, o + 0x2A8);
        wr(&mut w, o + 0x2A8, f & !0x10);
        call_c(&mut w, 0x40, &[(A0, 1)], imports::func_80038DBC);
        wr(&mut w, fr + 0x14, 0xFF);
        let b = word(&w, o + 0x2C4);
        wr(&mut w, fr + 0x10, b);
        let args = [(A0, sext(word(&w, fr + 0x28))), (A1, 0x3E8), (A2, sext(word(&w, o + 0x2BC))), (A3, sext(word(&w, o + 0x2C0)))];
        call_c(&mut w, 0x40, &args, imports::func_80038DF8);
        let args = [(A0, sext(word(&w, o + 0x2BC))), (A1, sext(word(&w, o + 0x2C0))), (A2, sext(word(&w, o + 0x2C4)))];
        call_c(&mut w, 0x40, &args, imports::func_80086CC8);
    }
    let f = word(&w, o + 0x2A8);
    call_c(&mut w, 0x40, &[(A0, sext(o + 0x50)), (A1, sext(f))], imports::func_80060C6C);
    if word(&w, 0x800A_6950) != 0 {
        let rec = |w: &State| RECS.wrapping_add(word(w, o + 0x74).wrapping_mul(12));
        let f = word(&w, o + 0x2A8);
        let r = rec(&w);
        wh(&mut w, r + 0xA, u16::from(f & 4 == 0));
        if word(&w, fr + 0x2C) == 0 {
            let r = rec(&w);
            wh(&mut w, r, 0);
        } else {
            let r = rec(&w);
            wh(&mut w, r, 1);
            for (off, a) in [(2, fr + 0x28), (4, o + 0x2BC), (6, o + 0x2C0), (8, o + 0x2C4)] {
                let v = word(&w, a) as u16;
                let r = rec(&w);
                wh(&mut w, r + off, v);
            }
        }
    }
    Some((w, seen))
}

fn view_case(p: &View) -> Result<Option<ViewSeen>, TestCaseError> {
    let s = view_state(p);
    let Some((want, seen)) = view_model(&s) else { return Ok(None) };
    let after = run("func_80042EEC", misc::func_80042EEC, &s)?;
    same_memory(&after, &want)?;
    Ok(Some(seen))
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1024))]

    /// Each saved value frozen or not, any flags, eased values around 0.0
    /// and -1.0 (signed zeros, quarter steps, any float), colours around
    /// 0..255 and at the integer limits, frame times from 0 to 2e4, the
    /// ROM doubles perturbed, camera indices -2..8, and every gate.
    #[test]
    fn func_80042EEC(p in view()) {
        let r = view_case(&p)?;
        prop_assume!(r.is_some());
    }
}

/// The strategy reaches every step, by the model alone.
#[test]
fn func_80042EEC_coverage() {
    use proptest::strategy::ValueTree;
    use proptest::test_runner::TestRunner;
    let mut runner = TestRunner::deterministic();
    let (mut ran, mut n) = (0, [0usize; 6]);
    let (mut moved, mut snapped) = ([0usize; 3], [0usize; 3]);
    for _ in 0..1000 {
        let p = view().new_tree(&mut runner).unwrap().current();
        if let Some((_, e)) = view_model(&view_state(&p)) {
            ran += 1;
            for (k, b) in [e.fov_moved, e.fov_snap, e.fog_moved, e.fog_snap, e.called, e.fixed].into_iter().enumerate() {
                n[k] += usize::from(b);
            }
            for c in 0..3 {
                moved[c] += e.moved[c];
                snapped[c] += e.snapped[c];
            }
        }
    }
    println!("{ran} ran: fov moved/snapped, fog moved/snapped, called, fixed = {n:?}; colours moved {moved:?}, snapped {snapped:?}");
    assert!(ran > 800 && n.iter().all(|&c| c > 30) && moved.iter().chain(snapped.iter()).all(|&c| c > 30));
}

/// Exact ties: the pulse's `r` landing on 50 (from `d` = 50, 150 and -50:
/// `t = 0`, whose sign the negation flips), `q = 0` with `K1` above 1 (the
/// floor's branch changes `n`), and the fraction landing on `+0` (`s =
/// 2 dt`) or staying `-0` (`dt = 0`), where only `s < 0` keeps bit 0.
#[test]
fn func_800401FC_ties() {
    let mut vals = vec![1.5f32; 30];
    // B* negative in x, positive in y and z.
    vals[24] = -3.0;
    let base = Light {
        seed: 5,
        flags: 4,
        i: 2,
        mode: 0,
        vals,
        p: [50.0, 0.0, 0.0],
        q: [0.0, 1.0, 2.0],
        s: 0.5,
        dt: 0.25,
        k1: None,
        k3: None,
        k3_any: 1.0,
        count0: 0,
        seeded: true,
        state0: 9,
    };
    let mut d = base.vals.clone();
    // D = (1, 0, 0).
    d[27..30].copy_from_slice(&[1.0, 0.0, 0.0]);
    let pulse = Light { vals: d, ..base.clone() };
    for x in [50.0f32, 150.0, -50.0] {
        let p = Light { p: [x, 0.0, 0.0], ..pulse.clone() };
        let seen = light_case(&p).unwrap().expect("in the domain");
        assert!(seen.pulse && !seen.above);
    }
    // `q = d / 100` rounding to a whole number where `d * fl(1 / 100)`
    // truncates to another (a reciprocal would change `n`), searched near
    // multiples of 100 around 100 * 2^20 (a brute force over multiples
    // up to 2e8 and 16 floats either side found them only there).
    let whole: Vec<f32> = (1_048_000..1_049_000u32)
        .flat_map(|k| (0..32).map(move |i| f32::from_bits(((100 * k) as f32).to_bits() + i - 16)))
        .filter(|&d| (d * (1.0f32 / 100.0)).trunc() != (d / 100.0).trunc())
        .take(3)
        .collect();
    assert_eq!(whole.len(), 3);
    // `r` near 50 with `100 n` inexact, where `d - 100 n` fused lands on the
    // other side of 50 (only the first computation's test sees it).
    let near: Vec<f32> = (1_048_000..1_049_000u32)
        .flat_map(|k| (0..32).map(move |i| f32::from_bits(((100 * k + 50) as f32).to_bits() + i - 16)))
        .filter(|&d| {
            let n = (d / 100.0).trunc();
            (50.0 < d - n * 100.0) != (50.0 < (-n).mul_add(100.0, d))
        })
        .take(2)
        .collect();
    assert_eq!(near.len(), 2);
    for x in whole.into_iter().chain(near) {
        let p = Light { p: [x, 0.0, 0.0], ..pulse.clone() };
        assert!(light_case(&p).unwrap().expect("in the domain").pulse);
    }
    let p = Light { p: [0.0, 0.0, 0.0], k1: Some(1.5), ..pulse.clone() };
    assert!(light_case(&p).unwrap().expect("in the domain").pulse);
    for (s, dt) in [(0.5f32, 0.25f64), (-0.0, 0.0), (0.0, 0.0)] {
        let p = Light { flags: 1, s, dt, ..base.clone() };
        let seen = light_case(&p).unwrap().expect("in the domain");
        assert!(seen.blend && !seen.clamped);
    }
}

/// The ROM's double at `va` (data segment), read from baserom.z64.
fn rom_double(va: u32) -> f64 {
    f64::from_bits(u64::from(rom_word(va)) << 32 | u64::from(rom_word(va + 4)))
}

/// A start value `c` and a frame time `dt` for the step `f32(c -+ K dt)`
/// (`up`: `+`) whose unfused double sum `m` is an f32 midpoint (rounded to
/// even) while the fused one keeps the product's error and rounds the
/// other way. `m` lies in [1/16, 1/8), far below `p = fl(K dt) ~ 0.75`
/// (cancellation), so the error survives in double; searched over `p`.
fn midpoint_dt(k: f64, up: bool) -> Option<(f32, f64)> {
    let c = if up { -0.6875f32 } else { 0.8125 };
    (0..4096u32).find_map(|i| {
        let d = f64::from(2 * i + 1) * 2f64.powi(-28);
        let p = if up { 0.75 + d } else { 0.75 - d };
        let dt = p / k;
        if k * dt != p || k.mul_add(dt, -p) == 0.0 {
            return None;
        }
        let c64 = f64::from(c);
        let (unfused, fused) = if up { ((c64 + p) as f32, k.mul_add(dt, c64) as f32) } else { ((c64 - p) as f32, (-k).mul_add(dt, c64) as f32) };
        (unfused != fused).then_some((c, dt))
    })
}

/// A start colour `c` and a frame time with `p = fl(K dt)` a whole number
/// near 1000 and `c -+ p = 1` exactly, the product's error of the sign
/// that puts the fused sum just below 1 (it truncates to 0).
fn integer_dt(k: f64, up: bool) -> Option<(i32, f64)> {
    (1000..1200u32).find_map(|p| {
        let p = f64::from(p);
        let mut dt = (p / k).next_down().next_down().next_down();
        for _ in 0..7 {
            let e = k.mul_add(dt, -p);
            if k * dt == p && ((up && e < 0.0) || (!up && e > 0.0)) {
                return Some((if up { 1 - p as i32 } else { p as i32 + 1 }, dt));
            }
            dt = dt.next_up();
        }
        None
    })
}

/// Fused multiply-adds of the frame-time steps, separated: the field of
/// view and the fog moved onto an f32 midpoint by cancellation (the
/// unfused sum is the tie, the fused one rounds the other way), and each
/// colour channel moved onto 1 by a whole step whose product is inexact
/// (the fused sum truncates to 0). Each pair is checked to differ before the case
/// runs; the constants are the ROM's.
#[test]
fn func_80042EEC_separators() {
    let base = View {
        seed: 11,
        frozen: (false, false, false),
        saved: ([1.0, 1.0, 1.0], 0, 0),
        flags: 0,
        fov: (12.0, 1.0),
        fog: (12.0, 1.0),
        uwz: [-1.0, -1.0, -1.0],
        rgb: [100, 100, 100],
        target: [100, 100, 100],
        dt: 0.0,
        ks: None,
        k: 1,
        gates: (false, false, true, false),
        cam: [1.0, 1.0, 1.0],
    };
    let mut ran = 0;
    for up in [false, true] {
        // Field of view: `T` below (down) or above (up), never passed.
        let k = rom_double(KS_FOV[usize::from(up)]);
        let (c, dt) = midpoint_dt(k, up).expect("a field-of-view separator");
        let p = View { flags: 1, fov: (c, if up { 1.0 } else { 0.01 }), dt, ..base.clone() };
        let seen = view_case(&p).unwrap().expect("in the domain");
        assert!(seen.fov_moved && !seen.fov_snap);
        ran += 1;
        // Fog: `E` below or above `N`.
        let (c, dt) = midpoint_dt(5.0, up).expect("a fog separator");
        let p = View { flags: 2, fog: (c, if up { 1.0 } else { 0.01 }), dt, ..base.clone() };
        let seen = view_case(&p).unwrap().expect("in the domain");
        assert!(seen.fog_moved && !seen.fog_snap);
        ran += 1;
        // Colours: one channel at a time, never passing its target.
        for ch in 0..3 {
            let kk = rom_double(KS_RGB[if ch == 0 { usize::from(up) } else { 2 }]);
            let (c, dt) = integer_dt(kk, up).expect("a colour separator");
            let fused = if up { kk.mul_add(dt, f64::from(c)) } else { (-kk).mul_add(dt, f64::from(c)) };
            assert!(fused < 1.0 && fused > 0.0);
            let (mut rgb, mut target) = ([100; 3], [100; 3]);
            rgb[ch] = c;
            target[ch] = if up { 250 } else { -5 };
            let p = View { flags: 0, rgb, target, dt, ..base.clone() };
            let seen = view_case(&p).unwrap().expect("in the domain");
            assert!(seen.moved[ch] == 1 && seen.snapped[ch] == 0);
            ran += 1;
        }
    }
    assert_eq!(ran, 10);
}

/// Exact landings: the field of view and the fog stepped (by a frame time
/// of 2^-10 or 2^-4, whose products are exact) exactly onto their targets,
/// where only `<` leaves the target alone; and `T == C` with a negative
/// frame time, where the two directions step to different values.
#[test]
fn func_80042EEC_ties() {
    let base = View {
        seed: 12,
        frozen: (false, false, false),
        saved: ([1.0, 1.0, 1.0], 0, 0),
        flags: 0,
        fov: (12.0, 1.0),
        fog: (12.0, 1.0),
        uwz: [-1.0, -1.0, -1.0],
        rgb: [100, 100, 100],
        target: [100, 100, 100],
        dt: 0.0,
        ks: None,
        k: 1,
        gates: (false, false, true, false),
        cam: [1.0, 1.0, 1.0],
    };
    for up in [false, true] {
        let k = rom_double(KS_FOV[usize::from(up)]);
        let dt = 2f64.powi(-10);
        let t = if up { 12.0 + k * dt } else { 12.0 - k * dt };
        assert_eq!(f64::from(t as f32), t);
        let p = View { flags: 1, fov: (12.0, t as f32), dt, ..base.clone() };
        let seen = view_case(&p).unwrap().expect("in the domain");
        assert!(seen.fov_moved && !seen.fov_snap);
        let dt = 2f64.powi(-4);
        let e = if up { 12.0 + 5.0 * dt } else { 12.0 - 5.0 * dt };
        let p = View { flags: 2, fog: (12.0, e as f32), dt, ..base.clone() };
        let seen = view_case(&p).unwrap().expect("in the domain");
        assert!(seen.fog_moved && !seen.fog_snap);
    }
    let p = View { flags: 1, fov: (5.0, 5.0), dt: -0.01, ..base.clone() };
    assert!(view_case(&p).unwrap().expect("in the domain").fov_moved);
}



