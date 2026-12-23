//! Depth 3 at 0x8000F0DC..0x80013DC0 (game::misc): a HUD marker fading
//! with a counter and with the distance from the screen centre, with
//! eight satellite records (func_8000F0DC); falling particles drawn as
//! streaks (func_80010EA0); a string drawn with every page of the selected
//! font (func_80013DC0, depth 2). Recompiled C vs Rust with the
//! callees as C. The models replay the callees' C on a copy of the state
//! in the same order with the same arguments (stack arguments stored
//! first), adding the functions' own stores; whole RDRAM is compared.

// Tests are named after the functions (func_8000F0DC), capitals included.
#![allow(non_snake_case)]

use difftest::rom::baserom;
use difftest::{compare, hw, Rng, State};
use game::imports;
use game::misc;
use game::misc::{HANDLE_SEGMENTS, POINTER_COUNT, POINTER_SELECTED, POINTER_TABLE_6940, RECORDS};
use game::render::DL_HEAD;
use game::recomp::{fpu, reg::*, RecompFn};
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

fn sext(v: u32) -> u64 {
    v as i32 as i64 as u64
}

fn sext16(v: u32) -> u64 {
    v as u16 as i16 as i64 as u64
}

const SP_AT: u32 = 0x803F_0000;

fn state(seed: u64) -> State {
    let mut s = State::new();
    s.randomise_registers(seed);
    s.ctx.gpr[SP] = sext(SP_AT);
    load_data(&mut s);
    s.randomise_memory(seed ^ 0x2EC0, RECORDS, 64 * 32);
    s
}

/// The game's data segment (`0x80098000..0x800AE8B0`) as the ROM image has
/// it: the functions and callees read constants from there.
fn load_data(s: &mut State) {
    let rom = baserom();
    let mut m = s.rdram.mem();
    for va in (0x8009_8000u32..0x800A_E8B0).step_by(4) {
        let o = rom_offset(va);
        m.write_u32(va, u32::from_be_bytes(rom[o..o + 4].try_into().unwrap()));
    }
}

fn rom_offset(va: u32) -> usize {
    (va - 0x8000_0400 + 0x1000) as usize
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

fn rf(s: &State, a: u32) -> f32 {
    f32::from_bits(word(s, a))
}

/// Runs a callee's C on `w` with `sp` at `SP_AT - frame` and `args` set.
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

fn ok(x: f32) -> Option<f32> {
    (!x.is_nan()).then_some(x)
}
fn mul(a: f32, b: f32) -> Option<f32> {
    Some(ok(a)? * ok(b)?)
}
fn add(a: f32, b: f32) -> Option<f32> {
    Some(ok(a)? + ok(b)?)
}
fn sub(a: f32, b: f32) -> Option<f32> {
    Some(ok(a)? - ok(b)?)
}
fn div(a: f32, b: f32) -> Option<f32> {
    Some(ok(a)? / ok(b)?)
}
fn sqrt(a: f32) -> Option<f32> {
    Some(ok(a)?.sqrt())
}

/// The C cast (`trunc.w.s`): 0x80000000 out of range and for NaN.
fn trunc(x: f32) -> u32 {
    fpu::trunc_w_s(x)
}

fn f32w(v: i32) -> f32 {
    fpu::cvt_s_w(v as u32, fpu::NEAREST)
}

fn rom_f(va: u32) -> f32 {
    let rom = baserom();
    let o = rom_offset(va);
    f32::from_bits(u32::from_be_bytes(rom[o..o + 4].try_into().unwrap()))
}

fn fin() -> BoxedStrategy<f32> {
    prop_oneof![
        4 => -1.0e3f32..1.0e3f32,
        2 => -1.0f32..1.0,
        2 => (-4i32..=4).prop_map(|n| n as f32),
        1 => Just(-0.0f32),
        1 => (1u32..0x0080_0000).prop_map(f32::from_bits),
        1 => (-64i32..64).prop_map(|n| n as f32 + 0.5),
    ]
    .boxed()
}

const SCREEN: u32 = 0x8011_4470;

/// A record id word: none (-1), a record, a special id, or anything whose
/// low halfword is negative.
fn record_word() -> BoxedStrategy<u32> {
    prop_oneof![
        2 => Just(u32::MAX),
        4 => 0u32..64,
        1 => prop_oneof![Just(-103i32), Just(-104), Just(-201)].prop_map(|v| v as u32),
        1 => (any::<u16>(), 0x8000u16..).prop_map(|(h, l)| u32::from(h) << 16 | u32::from(l)),
    ]
    .boxed()
}

fn screen() -> BoxedStrategy<(i16, i16)> {
    prop_oneof![4 => Just((320i16, 240i16)), 1 => (prop_oneof![1i16..400, -400i16..0], prop_oneof![1i16..300, -300i16..0])].boxed()
}

/// `func_8000E680(id, x, y)`'s float operations not NaN as operands
/// (`f32(x) / f32(W) * 320`, the same for `y`).
fn e680_ok(w: &State, x: u64, y: u64) -> Option<()> {
    let (big_w, big_h) = (f32w(i32::from(half(w, SCREEN) as i16)), f32w(i32::from(half(w, SCREEN + 2) as i16)));
    mul(div(f32w(x as u16 as i16 as i32), big_w)?, 320.0)?;
    mul(div(f32w(y as u16 as i16 as i32), big_h)?, 240.0)?;
    Some(())
}

/// `func_8000EEE0(id, x, y, scale, k, t, ..)`'s float operations not NaN as
/// operands (its doc's statement), `k` and `t` read from the stack
/// arguments at `sp + 0x10`/`0x14` of the caller's frame `fr`.
fn eee0_ok(w: &State, fr: u32, x: u32, y: u32, scale: f32) -> Option<()> {
    let (big_w, big_h) = (i32::from(half(w, SCREEN) as i16), i32::from(half(w, SCREEN + 2) as i16));
    let (k, t) = (rf(w, fr + 0x10), rf(w, fr + 0x14));
    let xa = trunc(add(f32w(big_w / 2), mul(f32w((x as i32).wrapping_sub(big_w / 2)), k)?)?);
    let ya = trunc(add(f32w(big_h / 2), mul(f32w((y as i32).wrapping_sub(big_h / 2)), k)?)?);
    e680_ok(w, u64::from(xa), u64::from(ya))?;
    mul(t, 130.0)?;
    let size = add(mul(sub(1.0, t)?, rf(w, 0x800A_8688))?, rf(w, 0x800A_868C))?;
    mul(scale, size)?;
    Some(())
}

// ---- func_8000F0DC: a HUD marker with eight satellites ----

const COUNT: u32 = 0x800D_57C0;
const MAX: u32 = 0x800D_57C8;
const MAIN: u32 = 0x8009_B814;
const SIZE: u32 = 0x8009_B81C;
const COLOUR: u32 = 0x8009_B824;
const SATS: u32 = 0x8009_B82C;
const SCALES: u32 = 0x800D_57E8;
const KS: u32 = 0x800D_5828;
const BYTES: u32 = 0x800D_5868;
const FADE_ON: u32 = 0x800A_26F4;
const FADE: u32 = 0x800D_7740;
const FLAGS: u32 = 0x8011_3688;
const K: u32 = 0x800A_8690;

#[derive(Clone, Debug)]
struct Ring {
    i: u64,
    x: u64,
    y: u64,
    n: i32,
    size: f32,
    main: u32,
    colour: u32,
    sats: Vec<u32>,
    scales: Vec<f32>,
    ks: Vec<f32>,
    bytes: Vec<u8>,
    wh: (i16, i16),
    fade_on: u32,
    fade: f32,
    flags: u32,
    max: u32,
    k: Option<f32>,
    consts: Option<(f32, f32)>,
}

/// Points near the screen centre (where `d <= 2`) mostly, far ones, and
/// any word (squares that wrap).
fn coord() -> BoxedStrategy<i32> {
    prop_oneof![4 => -200i32..520, 2 => -2000i32..2000, 1 => -40000i32..40000, 1 => any::<i32>()].boxed()
}

fn ring() -> BoxedStrategy<Ring> {
    (
        (prop_oneof![8 => 0u64..2, 1 => 2u64..4], any::<u32>(), (coord(), any::<u32>()), (coord(), any::<u32>())),
        (prop_oneof![Just(50i32), Just(49), Just(0), -100i32..60, any::<i32>()], fin(), record_word(), any::<u32>()),
        (prop::collection::vec(record_word(), 8), prop::collection::vec(fin(), 8), prop::collection::vec(fin(), 8), prop::collection::vec(any::<u8>(), 24)),
        (screen(), prop_oneof![Just(0u32), any::<u32>()], fin(), prop_oneof![Just(0u32), Just(2u32), any::<u32>()]),
        (prop_oneof![-2i32..300, any::<i32>()], prop_oneof![3 => Just(None), 1 => fin().prop_map(Some)], prop_oneof![3 => Just(None), 1 => (fin(), fin()).prop_map(Some)]),
    )
        .prop_map(|((i, ihi, (x, xhi), (y, yhi)), (n, size, main, colour), (sats, scales, ks, bytes), (wh, fade_on, fade, flags), (max, k, consts))| Ring {
            i: u64::from(ihi) << 32 | i,
            x: u64::from(xhi) << 32 | u64::from(x as u32),
            y: u64::from(yhi) << 32 | u64::from(y as u32),
            n,
            size,
            main,
            colour,
            sats,
            scales,
            ks,
            bytes,
            wh,
            fade_on,
            fade,
            flags,
            max: max as u32,
            k,
            consts,
        })
        .boxed()
}

/// Writes the inputs: the satellite tables, then the counter, size, main
/// word and colour of slot `i` (slots 2 and 3 overlap other tables; what
/// is written last wins, and the model reads memory).
fn put_ring(s: &mut State, r: &Ring) {
    let i = r.i as u32;
    s.randomise_memory(r.x ^ 0x57C0, 0x800D_57C0, 0xE0);
    wh(s, SCREEN, r.wh.0 as u16);
    wh(s, SCREEN + 2, r.wh.1 as u16);
    wr(s, FADE_ON, r.fade_on);
    wf(s, FADE, r.fade);
    wr(s, FLAGS, r.flags);
    if let Some(k) = r.k {
        wf(s, K, k);
    }
    if let Some((k1, k2)) = r.consts {
        wf(s, 0x800A_8688, k1);
        wf(s, 0x800A_868C, k2);
    }
    wr(s, MAX, r.max);
    for k in 0..8u32 {
        wr(s, SATS + 32 * i + 4 * k, r.sats[k as usize]);
        wf(s, SCALES + 32 * i + 4 * k, r.scales[k as usize]);
        wf(s, KS + 32 * i + 4 * k, r.ks[k as usize]);
    }
    for (j, b) in r.bytes.iter().enumerate() {
        wb(s, BYTES + 24 * i + j as u32, *b);
    }
    wr(s, COUNT + 4 * i, r.n as u32);
    wf(s, SIZE + 4 * i, r.size);
    wr(s, MAIN + 4 * i, r.main);
    wr(s, COLOUR + 4 * i, r.colour);
    (s.ctx.gpr[A0], s.ctx.gpr[A1], s.ctx.gpr[A2]) = (r.x, r.y, r.i);
}

/// `func_8000A920(r, on)` for each satellite word that isn't -1.
fn satellites_off(w: &mut State, i: u32) {
    for k in 0..8 {
        let v = word(w, SATS + 32 * i + 4 * k);
        if v != u32::MAX {
            call_c(w, 0x60, &[(A0, sext16(v)), (A1, 0)], imports::func_8000A920);
        }
    }
}

/// `d = sqrt(f32((x - W/2)^2 + (y - H/2)^2)) / 80` from the words `x`, `y`.
fn centre_distance(w: &State, x: u32, y: u32) -> Option<f32> {
    let (big_w, big_h) = (i32::from(half(w, SCREEN) as i16), i32::from(half(w, SCREEN + 2) as i16));
    let dx = x.wrapping_sub((big_w / 2) as u32);
    let dy = y.wrapping_sub((big_h / 2) as u32);
    let sum = dx.wrapping_mul(dx).wrapping_add(dy.wrapping_mul(dy));
    div(sqrt(f32w(sum as i32))?, 80.0)
}

fn ring_model(s: &State) -> Option<State> {
    let mut w = s.clone();
    let fr = SP_AT - 0x60;
    saves(&mut w, s, 0x60, &[(0x48, S7), (0x60, A0), (0x4C, RA), (0x44, S6), (0x40, S5), (0x3C, S4), (0x38, S3), (0x34, S2), (0x30, S1), (0x2C, S0), (0x64, A1)]);
    let i = s.ctx.gpr[A2] as u32;
    let n = word(&w, COUNT + 4 * i) as i32;
    if n >= 50 {
        let r = sext16(u32::from(half(&w, MAIN + 4 * i + 2)));
        call_c(&mut w, 0x60, &[(A0, r), (A1, 0)], imports::func_8000A920);
        satellites_off(&mut w, i);
        return Some(w);
    }
    let size = rf(&w, SIZE + 4 * i);
    let c = sub(1.0, div(f32w(n), 50.0)?)?;
    let v = mul(size, c)?;
    let (x, y) = (word(&w, fr + 0x60), word(&w, fr + 0x64));
    let d = centre_distance(&w, x, y)?;
    wf(&mut w, fr + 0x54, d);
    let a = if 1.0 < d { 0 } else { trunc(sub(255.0, mul(d, 255.0)?)?) };
    let a = a.wrapping_mul(trunc(div(v, size)?));
    let alpha = byte(&w, COLOUR + 4 * i + 3);
    let m = trunc(mul(f32w(a as i32), div(f32w(i32::from(alpha)), 255.0)?)?);
    if (word(&w, MAX) as i32) < m as i32 {
        wr(&mut w, MAX, m);
    }
    wf(&mut w, fr + 0x5C, v);
    wf(&mut w, fr + 0x58, c);
    let id = |w: &State| sext16(u32::from(half(w, MAIN + 4 * i + 2)));
    let r = id(&w);
    call_c(&mut w, 0x60, &[(A0, r), (A1, 1)], imports::func_8000A920);
    let (xh, yh) = (sext16(u32::from(half(&w, fr + 0x62))), sext16(u32::from(half(&w, fr + 0x66))));
    e680_ok(&w, xh, yh)?;
    let r = id(&w);
    call_c(&mut w, 0x60, &[(A0, r), (A1, xh), (A2, yh)], imports::func_8000E680);
    let vb = sext(word(&w, fr + 0x5C));
    let r = id(&w);
    call_c(&mut w, 0x60, &[(A0, r), (A1, vb), (A2, vb)], imports::func_8000AAC0);
    call_c(&mut w, 0x60, &[], imports::func_8002F054);
    let e = if w.ctx.gpr[V0] == 0 {
        0xFF
    } else {
        call_c(&mut w, 0x60, &[], imports::func_8002F060);
        trunc(sub(255.0, mul(w.ctx.fpr[0].fl(), 150.0)?)?)
    };
    let alpha = u32::from(byte(&w, COLOUR + 4 * i + 3));
    wr(&mut w, fr + 0x10, (alpha.wrapping_mul(e) as i32 / 255) as u32);
    let rgb = [0, 1, 2].map(|j| u64::from(byte(&w, COLOUR + 4 * i + j)));
    let r = id(&w);
    call_c(&mut w, 0x60, &[(A0, r), (A1, rgb[0]), (A2, rgb[1]), (A3, rgb[2])], imports::func_8000AB24);
    let d = rf(&w, fr + 0x54);
    let mut place = false;
    if !(2.0 < d) {
        call_c(&mut w, 0x60, &[], imports::func_8001F464);
        place = w.ctx.gpr[V0] != 0;
    }
    if !place {
        satellites_off(&mut w, i);
        return Some(w);
    }
    call_c(&mut w, 0x60, &[], imports::func_8002F060);
    let fade = w.ctx.fpr[0].fl();
    let alpha = byte(&w, COLOUR + 4 * i + 3);
    let q = mul(sub(2.0, d)?, 0.5)?;
    let p = mul(rf(&w, fr + 0x58), q)?;
    let t = mul(mul(sub(1.0, mul(fade, rf(&w, K))?)?, p)?, div(f32w(i32::from(alpha)), 255.0)?)?;
    wf(&mut w, fr + 0x50, t);
    for k in 0..8u32 {
        let sat = SATS + 32 * i + 4 * k;
        let v = word(&w, sat);
        if v == u32::MAX {
            continue;
        }
        call_c(&mut w, 0x60, &[(A0, sext16(v)), (A1, 1)], imports::func_8000A920);
        let b = BYTES + 24 * i + 3 * k;
        let (kk, t) = (word(&w, KS + 32 * i + 4 * k), word(&w, fr + 0x50));
        let rgb = [0, 1, 2].map(|j| u32::from(byte(&w, b + j)));
        let (a0, a1, a2, a3) = (word(&w, sat), word(&w, fr + 0x60), word(&w, fr + 0x64), word(&w, SCALES + 32 * i + 4 * k));
        for (j, v) in [kk, t, rgb[0], rgb[1], rgb[2]].iter().enumerate() {
            wr(&mut w, fr + 0x10 + 4 * j as u32, *v);
        }
        eee0_ok(&w, fr, a1, a2, f32::from_bits(a3))?;
        w.ctx.gpr[S0] = u64::from(4 * k);
        call_c(&mut w, 0x60, &[(A0, sext(a0)), (A1, sext(a1)), (A2, sext(a2)), (A3, sext(a3))], imports::func_8000EEE0);
    }
    Some(w)
}

fn ring_case(seed: u64, r: &Ring) -> Result<(), TestCaseError> {
    let mut s = state(seed);
    put_ring(&mut s, r);
    let want = ring_model(&s);
    prop_assume!(want.is_some());
    let after = run("func_8000F0DC", misc::func_8000F0DC, &s)?;
    same_memory(&after, &want.unwrap())?;
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// Counters on both sides of 50, points near and far (squares that
    /// wrap), slots 0..3 (2 and 3 overlap other tables), satellites of
    /// every kind, the fade on and off, the satellite flag bit, the ROM
    /// constants perturbed.
    #[test]
    fn func_8000F0DC(seed: u64, r in ring()) {
        ring_case(seed, &r)?;
    }
}

/// A ring at the screen centre with satellites 0..8 and the fade off (`c =
/// 1`, so `a` is kept).
fn base_ring() -> Ring {
    Ring {
        i: 0,
        x: 160,
        y: 120,
        n: 0,
        size: 1.5,
        main: 40,
        colour: 0x1020_30C8,
        sats: (0..8).collect(),
        scales: vec![1.0; 8],
        ks: vec![1.25; 8],
        bytes: (0..24).collect(),
        wh: (320, 240),
        fade_on: 0,
        fade: 0.0,
        flags: 2,
        max: 0,
        k: None,
        consts: None,
    }
}

/// `m` as the model computes it (to place the maximum on it).
fn ring_m(r: &Ring) -> u32 {
    let mut s = state(1);
    put_ring(&mut s, r);
    let i = r.i as u32;
    let size = rf(&s, SIZE + 4 * i);
    let v = size * (1.0 - f32w(r.n) / 50.0);
    let d = centre_distance(&s, r.x as u32, r.y as u32).unwrap();
    let a = if 1.0 < d { 0 } else { trunc(255.0 - d * 255.0) };
    let a = a.wrapping_mul(trunc(v / size));
    trunc(f32w(a as i32) * (f32w(i32::from(byte(&s, COLOUR + 4 * i + 3))) / 255.0))
}

/// Ties and separators: `d` exactly 1 and 2 (`|x - W/2|` = 80, 160) and
/// their neighbours; `n` = 49, 50; the maximum equal to `m` and next to
/// it; the fused `255 - d * 255` (`d` only takes values from integer sums:
/// all sums up to 6400 are searched here) and `255 - F * 150` (the floats
/// around `(255 - j) / 150`) separated before their truncations; a zero
/// size (`v / S = 0 / 0`); no satellites (the registers the loop leaves);
/// satellites of slot 1.
#[test]
fn func_8000F0DC_cases() {
    let mut cases = Vec::new();
    for dx in [79i32, 80, 81, 159, 160, 161, -80, -160] {
        let mut r = base_ring();
        r.x = (160 + dx) as u32 as u64;
        cases.push(r.clone());
        r.flags = 0;
        cases.push(r);
    }
    for (dx, dy) in [(48, 64), (0, 80), (96, 128), (128, 96)] {
        let mut r = base_ring();
        r.x = 160 + dx;
        r.y = 120 + dy;
        cases.push(r);
    }
    for n in [49, 50, 51, -1, i32::MIN, 48] {
        let mut r = base_ring();
        r.n = n;
        cases.push(r);
    }
    for dm in [-1i32, 0, 1] {
        let mut r = base_ring();
        r.x = 180;
        let m = ring_m(&r);
        r.max = (m as i32).wrapping_add(dm) as u32;
        cases.push(r);
    }
    // 255 - d * 255: every integer sum with d <= 1.
    let mut found = 0;
    for sum in 0u32..=6400 {
        let d = (f32w(sum as i32).sqrt()) / 80.0;
        let unfused = 255.0 - d * 255.0;
        let fused = (255.0 - f64::from(d) * 255.0) as f32;
        let alpha = f32w(0xC8) / 255.0;
        let m = |a: f32| trunc(f32w(trunc(a) as i32) * alpha);
        if m(unfused) != m(fused) {
            // A point at that squared distance: search a split dx^2 + dy^2.
            if let Some(dx) = (0..=80u32).find(|dx| {
                let rest = sum - (dx * dx).min(sum);
                dx * dx <= sum && ((rest as f64).sqrt() as u32).pow(2) == rest
            }) {
                let dy = ((sum - dx * dx) as f64).sqrt() as u32;
                let mut r = base_ring();
                r.x = u64::from(160 + dx);
                r.y = u64::from(120 + dy);
                cases.push(r);
                found += 1;
            }
        }
    }
    assert!(found > 0, "no separator for 255 - d * 255");
    // 255 - F * 150 with the fade on.
    let mut found = 0;
    'j: for j in 1..255i32 {
        let near = (255 - j) as f32 / 150.0;
        for u in -100i32..100 {
            let f = f32::from_bits((near.to_bits() as i32 + u) as u32);
            let unfused = 255.0 - f * 150.0;
            let fused = (255.0 - f64::from(f) * 150.0) as f32;
            if trunc(unfused) != trunc(fused) {
                let mut r = base_ring();
                r.colour = 0x1020_30FF;
                r.fade_on = 1;
                r.fade = f;
                cases.push(r);
                found += 1;
                if found == 4 {
                    break 'j;
                }
                continue 'j;
            }
        }
    }
    assert!(found > 0, "no separator for 255 - F * 150");
    let mut r = base_ring();
    r.size = 0.0;
    cases.push(r);
    let mut r = base_ring();
    r.size = -0.0;
    r.n = 50 - 1;
    cases.push(r);
    for on in [0, 2] {
        let mut r = base_ring();
        r.sats = vec![u32::MAX; 8];
        r.flags = on;
        cases.push(r);
    }
    let mut r = base_ring();
    r.i = 1;
    r.fade_on = 1;
    r.fade = 0.25;
    r.k = Some(rom_f(K) * 1.5);
    cases.push(r);
    for (k, r) in cases.iter().enumerate() {
        ring_case(0xF0DC + k as u64, r).unwrap_or_else(|e| panic!("{k}: {e}"));
    }
}

// ---- func_80010EA0: falling particles drawn as streaks ----

const ON: u32 = 0x8009_B870;
const RGBA: u32 = 0x8009_B874;
const VEL: u32 = 0x8009_B878;
const BLEND: u32 = 0x8009_B880;
const NPART: u32 = 0x8009_B884;
const LIST: u32 = 0x800D_6140;
const PSTATE: u32 = 0x800D_68C0;
const PPOS: u32 = 0x800D_6280;
const PPREV: u32 = 0x800D_6640;
const DT: u32 = 0x8012_0BF0;
const MATRIX: u32 = 0x8011_2E20;
const CAMERA: u32 = 0x800A_3FDC;
const MIRROR: u32 = 0x800D_697C;
const VP: u32 = 0x8030_0000;
const DEPTH_AT: u32 = 0x8011_4528;
const DEPTH: u32 = 0x8034_0000;
const SEEDED: u32 = 0x800A_6770;
const RSTATE: u32 = 0x8012_0C30;
const MUL: u32 = 0x41C6_4E6D;
/// The thresholds `K0`..`K9` at `0x800A86B4`..`0x800A86D8`.
const KS0: u32 = 0x800A_86B4;

fn inverse(a: u32) -> u32 {
    // Newton's iteration for the inverse of an odd number mod 2^32.
    let mut x = a;
    for _ in 0..5 {
        x = x.wrapping_mul(2u32.wrapping_sub(a.wrapping_mul(x)));
    }
    x
}

/// The generator state whose next value is `n` (nonnegative).
fn state_before(n: u32) -> u32 {
    n.wrapping_sub(0x3039).wrapping_mul(inverse(MUL))
}

#[derive(Clone, Debug)]
struct Rain {
    on: u32,
    count: u32,
    wh: (i16, i16),
    vp: [i16; 4],
    h14: i16,
    h1c: i16,
    axes: [f32; 12],
    m: [f32; 16],
    cam: [f32; 3],
    mirror: u32,
    list: Vec<u32>,
    states: Vec<u8>,
    pos: Vec<[f32; 3]>,
    prev: Vec<[f32; 2]>,
    dt: f64,
    vel: [f32; 2],
    blend: f32,
    rgba: u32,
    rng: u32,
    seeded: u8,
    segs: [u32; 16],
    depth: Option<u16>,
    ks: Option<[f32; 10]>,
    fade: u32,
    stale_w: u32,
}

/// `(x, y, z, w) = p * M` with `w = p.z` (a perspective), `w = 1` (affine)
/// or a random matrix.
fn matrix() -> BoxedStrategy<[f32; 16]> {
    prop_oneof![
        3 => (0.5f32..2.0, 0.5f32..2.0, prop::array::uniform4(-0.05f32..0.05)).prop_map(|(ax, ay, n)| {
            [ax, n[0], 0.0, 0.0, n[1], ay, 0.0, 0.0, n[2], n[3], 1.0, 1.0, 0.0, 0.0, 0.0, 0.0]
        }),
        2 => (0.5f32..2.0, 0.5f32..2.0, -2.0f32..2.0).prop_map(|(ax, ay, c)| {
            [ax, 0.0, 0.0, 0.0, 0.0, ay, 0.0, 0.0, 0.0, 0.0, c, 0.0, 0.0, 0.0, 0.0, 1.0]
        }),
        1 => prop::array::uniform16(prop_oneof![-3.0f32..3.0, Just(0.0f32)]),
    ]
    .boxed()
}

fn point() -> BoxedStrategy<[f32; 3]> {
    prop_oneof![
        3 => (0.3f32..30.0, -1.3f32..1.3, -1.3f32..1.3).prop_map(|(z, a, b)| [a * z, b * z, z]),
        2 => (-1.3f32..1.3, -1.3f32..1.3, -2.0f32..2.0).prop_map(|(a, b, z)| [a, b, z]),
        1 => prop::array::uniform3(-50.0f32..50.0),
    ]
    .boxed()
}

/// A previous screen point: none (-1), on the screen, near it, or any
/// finite pair.
fn prev() -> BoxedStrategy<[f32; 2]> {
    prop_oneof![
        2 => Just([-1.0f32, -1.0]),
        3 => prop::array::uniform2(-20.0f32..340.0),
        1 => prop::array::uniform2(fin()),
        1 => Just([0.0f32, 5.0]),
        1 => Just([-0.0f32, 5.0]),
    ]
    .boxed()
}

/// A record word for the particles: as [`record_word`], but negative ids
/// no lower than -0x6800: `func_8000AC34`/`AC60` don't check the id, and
/// `RECORDS[id]` must stay in RDRAM.
fn rain_record() -> BoxedStrategy<u32> {
    prop_oneof![
        2 => Just(u32::MAX),
        4 => 0u32..64,
        1 => prop_oneof![Just(-103i32), Just(-104), Just(-201)].prop_map(|v| v as u32),
        1 => (any::<u16>(), 0x9800u16..).prop_map(|(h, l)| u32::from(h) << 16 | u32::from(l)),
    ]
    .boxed()
}

fn rain() -> BoxedStrategy<Rain> {
    (
        (prop_oneof![1 => Just(0u32), 6 => any::<u32>().prop_map(|v| v | 0x0100_0000)], prop_oneof![8 => 0u32..14, 1 => Just(0u32), 1 => any::<u32>().prop_map(|v| v | 0x8000_0000)], screen(),
         prop_oneof![3 => Just([640i16, 480, 640, 480]), 1 => Just([256i16, 256, 256, 256]), 1 => prop::array::uniform4(1i16..800)], -4i16..8, -4i16..8),
        (prop::array::uniform12(-2.0f32..2.0), matrix(), prop_oneof![3 => Just([0.0f32; 3]), 1 => prop::array::uniform3(-2.0f32..2.0)], prop_oneof![Just(0u32), Just(0x4000u32), any::<u32>()]),
        (prop::collection::vec(rain_record(), 14), prop::collection::vec(prop_oneof![2 => Just(0u8), 2 => Just(1u8), 2 => Just(2u8), 1 => any::<u8>()], 14),
         prop::collection::vec(point(), 14), prop::collection::vec(prev(), 14)),
        (prop_oneof![Just(0.0f64), 0.0f64..0.1, -1.0f64..1.0], prop::array::uniform2(prop_oneof![fin(), Just(100.0f32), 0.0f32..400.0]), prop_oneof![fin(), 0.0f32..1.0, Just(1.0f32), Just(0.0f32)], any::<u32>()),
        (any::<u32>(), prop_oneof![4 => Just(1u8), 1 => Just(0u8)],
         prop::array::uniform16(prop_oneof![0u32..8, 0u32..3000, any::<u32>()]).prop_map(|mut a| { for k in 0..8 { a[2 * k] &= 31; } a }),
         prop_oneof![3 => Just(None), 1 => any::<u16>().prop_map(Some)]),
        (prop_oneof![2 => Just(None), 1 => prop::array::uniform10(prop_oneof![fin(), -1.0f32..1.0, 0.5f32..5.0]).prop_map(Some)], prop_oneof![Just(0u32), any::<u32>()],
         prop_oneof![fin().prop_map(f32::to_bits), any::<u32>()]),
    )
        .prop_map(|((on, count, wh, vp, h14, h1c), (axes, m, cam, mirror), (list, states, pos, prev), (dt, vel, blend, rgba), (rng, seeded, segs, depth), (ks, fade, stale_w))| Rain {
            on, count, wh, vp, h14, h1c, axes, m, cam, mirror, list, states, pos, prev, dt, vel, blend, rgba, rng, seeded, segs, depth, ks, fade, stale_w,
        })
        .boxed()
}

fn put_rain(s: &mut State, r: &Rain) {
    wr(s, ON, r.on);
    wr(s, NPART, r.count);
    wh(s, SCREEN, r.wh.0 as u16);
    wh(s, SCREEN + 2, r.wh.1 as u16);
    for (k, v) in r.vp.iter().enumerate() {
        wh(s, VP + [0x10, 0x12, 0x18, 0x1A][k], *v as u16);
    }
    wh(s, VP + 0x14, r.h14 as u16);
    wh(s, VP + 0x1C, r.h1c as u16);
    for k in 0..3u32 {
        for j in 0..3u32 {
            wf(s, VP + 0x70 + 0x10 * k + 4 * j, r.axes[(3 * k + j) as usize]);
        }
    }
    for (k, v) in r.m.iter().enumerate() {
        wf(s, MATRIX + 4 * k as u32, *v);
    }
    for (k, v) in r.cam.iter().enumerate() {
        wf(s, CAMERA + 4 * k as u32, *v);
    }
    wr(s, MIRROR, r.mirror);
    for i in 0..r.list.len() as u32 {
        let iu = i as usize;
        wr(s, LIST + 4 * i, r.list[iu]);
        wb(s, PSTATE + i, r.states[iu]);
        for k in 0..3 {
            wf(s, PPOS + 12 * i + 4 * k, r.pos[iu][k as usize]);
        }
        wf(s, PPREV + 8 * i, r.prev[iu][0]);
        wf(s, PPREV + 8 * i + 4, r.prev[iu][1]);
    }
    let d = r.dt.to_bits();
    wr(s, DT, (d >> 32) as u32);
    wr(s, DT + 4, d as u32);
    wf(s, VEL, r.vel[0]);
    wf(s, VEL + 4, r.vel[1]);
    wf(s, BLEND, r.blend);
    wr(s, RGBA, r.rgba);
    wr(s, RSTATE, r.rng);
    wb(s, SEEDED, r.seeded);
    for (k, v) in r.segs.iter().enumerate() {
        wr(s, HANDLE_SEGMENTS + 4 * k as u32, *v);
    }
    wr(s, DEPTH_AT, DEPTH);
    if let Some(z) = r.depth {
        for a in (DEPTH..DEPTH + 0x8_0000).step_by(4) {
            wr(s, a, u32::from(z) << 16 | u32::from(z));
        }
    }
    if let Some(ks) = r.ks {
        for (k, v) in ks.iter().enumerate() {
            wf(s, KS0 + 4 * k as u32, *v);
        }
    }
    wr(s, FADE_ON, r.fade);
    wr(s, SP_AT - 0xF8 + 0xB8, r.stale_w);
    s.ctx.gpr[A0] = sext(VP);
}

/// `sd` of the FPRs `f20`..`f30` from `at` down (`f30` at `at`): high word
/// first.
fn save_fprs(w: &mut State, s: &State, frame: u32, at: u32) {
    for (k, r) in [30usize, 28, 26, 24, 22, 20].iter().enumerate() {
        let a = SP_AT - frame + at - 8 * k as u32;
        let v = s.ctx.fpr[*r].u64;
        wr(w, a, (v >> 32) as u32);
        wr(w, a + 4, v as u32);
    }
}

/// `f32(rand()) / 2^31`.
fn uniform(w: &mut State) -> Option<f32> {
    call_c(w, 0xF8, &[], imports::func_80082BE0);
    div(f32w(w.ctx.gpr[V0] as i32), 2147483648.0)
}

fn ks(w: &State, k: u32) -> f32 {
    rf(w, KS0 + 4 * k)
}

/// `|f32(v) - x|` truncated, as the C's two branches compute it.
fn dist(v: u32, x: f32) -> Option<i32> {
    let fv = f32w(v as i32);
    let d = sub(fv, x)?;
    Some(trunc(if !(fv < x) { d } else { -d }) as i32)
}

fn rain_model(s: &State) -> Option<State> {
    let mut w = s.clone();
    let fr = SP_AT - 0xF8;
    saves(&mut w, s, 0xF8, &[(0x60, S2), (0x7C, RA), (0x78, FP), (0x74, S7), (0x70, S6), (0x6C, S5), (0x68, S4), (0x64, S3), (0x5C, S1), (0x58, S0)]);
    save_fprs(&mut w, s, 0xF8, 0x50);
    if byte(&w, ON) == 0 || word(&w, NPART) as i32 <= 0 {
        return Some(w);
    }
    let o = s.ctx.gpr[A0] as u32;
    let mut i = 0u32;
    loop {
        let rec = LIST + 4 * i;
        if word(&w, rec) != u32::MAX {
            let st = PSTATE + i;
            let p = PPOS + 12 * i;
            let q = PPREV + 8 * i;
            let id = |w: &State| sext16(u32::from(half(w, rec + 2)));
            if byte(&w, st) != 0 {
                let d = f64::from_bits(u64::from(word(&w, DT)) << 32 | u64::from(word(&w, DT + 4)));
                if d.is_nan() {
                    return None;
                }
                let dt = fpu::cvt_s_d(d, fpu::NEAREST);
                let z = sub(rf(&w, p + 8), mul(rf(&w, VEL + 4), dt)?)?;
                let x = rf(&w, p);
                wf(&mut w, p + 8, z);
                let x = sub(x, mul(rf(&w, VEL), dt)?)?;
                wf(&mut w, p, x);
            } else {
                let r = id(&w);
                call_c(&mut w, 0xF8, &[(A0, r), (A1, 0)], imports::func_8000A920);
                let u = uniform(&mut w)?;
                if ks(&w, 0) < u {
                    let cam = [0, 1, 2].map(|k| word(&w, CAMERA + 4 * k));
                    wb(&mut w, st, 1);
                    for k in 0..3 {
                        wr(&mut w, p + 4 * k, cam[k as usize]);
                    }
                    for k in 0..3 {
                        let u = uniform(&mut w)?;
                        let v = add(mul(rf(&w, o + 0x70 + 4 * k), add(-400.0, mul(800.0, u)?)?)?, rf(&w, p + 4 * k))?;
                        wf(&mut w, p + 4 * k, v);
                    }
                    let e = add(mul(uniform(&mut w)?, 340.0)?, 10.0)?;
                    for k in 0..3 {
                        let v = add(mul(rf(&w, o + 0x80 + 4 * k), e)?, rf(&w, p + 4 * k))?;
                        wf(&mut w, p + 4 * k, v);
                    }
                    for k in 0..3 {
                        let u = uniform(&mut w)?;
                        let v = add(mul(rf(&w, o + 0x90 + 4 * k), add(10.0, mul(190.0, u)?)?)?, rf(&w, p + 4 * k))?;
                        if k == 2 {
                            wf(&mut w, q, -1.0);
                        }
                        wf(&mut w, p + 4 * k, v);
                    }
                    wf(&mut w, q + 4, -1.0);
                }
            }
            let sv = byte(&w, st);
            if sv != 0 {
                if sv == 2 {
                    wb(&mut w, st, 0);
                }
                wr(&mut w, fr + 0x14, fr + 0xB8);
                wr(&mut w, fr + 0x10, fr + 0xBC);
                wr(&mut w, fr + 0x18, 0);
                call_c(&mut w, 0xF8, &[(A0, sext(o)), (A1, sext(p)), (A2, sext(fr + 0xD4)), (A3, sext(fr + 0xD0))], imports::func_8000EBE8);
                let (sx, sy) = (rf(&w, fr + 0xD4), rf(&w, fr + 0xD0));
                let big_w = i32::from(half(&w, SCREEN) as i16);
                let big_h = i32::from(half(&w, SCREEN + 2) as i16);
                if 0.0 < sx && 0.0 < sy && sx < f32w(big_w) && sy < f32w(big_h) {
                    let h14 = f32w(i32::from(half(&w, o + 0x14) as i16));
                    let h1c = f32w(i32::from(half(&w, o + 0x1C) as i16));
                    let j = trunc(mul(add(h1c, mul(rf(&w, fr + 0xBC), h14)?)?, 256.0)?) as i32;
                    let idx = trunc(sy).wrapping_mul(big_w as u32).wrapping_add(trunc(sx));
                    let a = word(&w, DEPTH_AT).wrapping_add(idx << 1);
                    let sample = u64::from(half(&w, a));
                    call_c(&mut w, 0xF8, &[(A0, sample)], imports::func_8001004C);
                    if j > 0 && (w.ctx.gpr[V0] as i64) < i64::from(j) {
                        wb(&mut w, st, 2);
                    }
                } else if sx < f32w(big_w.wrapping_neg()) || f32w(big_w << 1) < sx || f32w(big_h << 1) < sy {
                    wb(&mut w, st, 0);
                }
                let wv = rf(&w, fr + 0xB8);
                let mut k = if !(wv <= ks(&w, 1)) { div(100.0, wv)? } else { 100.0 };
                if k < ks(&w, 2) {
                    k = ks(&w, 2);
                }
                k = mul(k, ks(&w, 3))?;
                let vy = rf(&w, VEL + 4);
                if 100.0 < vy {
                    if ks(&w, 4) < k {
                        k = ks(&w, 5);
                    }
                } else if 300.0 < vy {
                    unreachable!();
                } else if ks(&w, 8) < k {
                    k = ks(&w, 9);
                }
                let alpha = byte(&w, RGBA + 3);
                let r = id(&w);
                call_c(&mut w, 0xF8, &[(A0, r), (A1, 1)], imports::func_8000A920);
                let (xs, ys) = (sext16(trunc(sx)), sext16(trunc(sy)));
                e680_ok(&w, xs, ys)?;
                let r = id(&w);
                call_c(&mut w, 0xF8, &[(A0, r), (A1, xs), (A2, ys)], imports::func_8000E680);
                let qx = rf(&w, q);
                if !(qx < 0.0) {
                    let b = rf(&w, BLEND);
                    let c = sub(1.0, b)?;
                    let bx = trunc(add(mul(qx, b)?, mul(c, sx)?)?);
                    let by = trunc(add(mul(rf(&w, q + 4), b)?, mul(c, sy)?)?);
                    let (dx, dy) = (dist(bx, sx)?, dist(by, sy)?);
                    if dx < 3 && dy < 3 {
                        let r = id(&w);
                        call_c(&mut w, 0xF8, &[(A0, r), (A1, 0x4000)], imports::func_8000AC60);
                    } else {
                        let (xs, ys) = (sext16(bx), sext16(by));
                        e680_ok(&w, xs, ys)?;
                        let r = id(&w);
                        call_c(&mut w, 0xF8, &[(A0, r), (A1, xs), (A2, ys)], imports::func_8000E738);
                        let r = id(&w);
                        call_c(&mut w, 0xF8, &[(A0, r), (A1, 0x4000)], imports::func_8000AC34);
                    }
                } else {
                    let r = id(&w);
                    call_c(&mut w, 0xF8, &[(A0, r), (A1, 0)], imports::func_8000A920);
                }
                let r = id(&w);
                let kb = sext(k.to_bits());
                call_c(&mut w, 0xF8, &[(A0, r), (A1, kb), (A2, kb)], imports::func_8000AAC0);
                call_c(&mut w, 0xF8, &[], imports::func_8002F054);
                let a = if w.ctx.gpr[V0] != 0 { sext16(trunc(f32w(i32::from(alpha)) * 0.5)) as u32 } else { u32::from(alpha) };
                wr(&mut w, fr + 0x10, a);
                let rgb = [0, 1, 2].map(|j| u64::from(byte(&w, RGBA + j)));
                let r = id(&w);
                call_c(&mut w, 0xF8, &[(A0, r), (A1, rgb[0]), (A2, rgb[1]), (A3, rgb[2])], imports::func_8000AB24);
                let (sxw, syw) = (word(&w, fr + 0xD4), word(&w, fr + 0xD0));
                wr(&mut w, q, sxw);
                wr(&mut w, q + 4, syw);
            }
        }
        i += 1;
        if !((i as i32) < word(&w, NPART) as i32) {
            break;
        }
    }
    Some(w)
}

fn rain_case(seed: u64, r: &Rain) -> Result<(), TestCaseError> {
    let _count = hw::install_count(vec![0x1234_5678]);
    let mut s = state(seed);
    put_rain(&mut s, r);
    let want = rain_model(&s);
    prop_assume!(want.is_some());
    let after = run("func_80010EA0", misc::func_80010EA0, &s)?;
    same_memory(&after, &want.unwrap())?;
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    /// Particles in every state (falling, idle, hidden, any byte), spawns
    /// with the thresholds perturbed (so they happen often), the projection
    /// of the markers' tests, depth samples of any value or one value,
    /// previous points none, on and off the screen, speeds about the
    /// bands, the stale `w` word of any bits.
    #[test]
    fn func_80010EA0(seed: u64, r in rain()) {
        rain_case(seed, &r)?;
    }
}

/// An affine scene (`w = 1`, `zw = p.z`, `X = (x + 1) * 64`, `Y = (1 - y) *
/// 64`) on a 256 x 256 viewport and a 120 x 100 screen; `count` falling
/// particles at `(0, 0, 0.5)` (screen point (64, 64)) standing still, no
/// previous points, depth samples 0 decoding to `base`, the thresholds as
/// in the ROM.
fn affine_rain(count: usize, base: u32) -> Rain {
    Rain {
        on: 0x0100_0000,
        count: count as u32,
        wh: (120, 100),
        vp: [256, 256, 256, 256],
        h14: 3,
        h1c: 1,
        axes: [1.0; 12],
        m: [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0],
        cam: [0.0; 3],
        mirror: 0,
        list: (0..count as u32).collect(),
        states: vec![1; count],
        pos: vec![[0.0, 0.0, 0.5]; count],
        prev: vec![[-1.0, -1.0]; count],
        dt: 0.0,
        vel: [0.0, 0.0],
        blend: 0.5,
        rgba: 0x1122_33C9,
        rng: 7,
        seeded: 1,
        segs: [0, base, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
        depth: Some(0),
        ks: None,
        fade: 0,
        stale_w: 1.0f32.to_bits(),
    }
}

fn rom_ks() -> [f32; 10] {
    std::array::from_fn(|k| rom_f(KS0 + 4 * k as u32))
}

/// Ties and separators: screen edges on each side (on-screen and the
/// off-screen limits `-W`, `2W`, `2H` on a 4 x 4 screen), `j` equal to the
/// decoded depth and `j = 0`, `w` equal to `K1`, `k` equal to `K2`, `K4`,
/// `K8`, the fall speed 100, the spawn threshold equal to the generator's
/// next value, `dx`, `dy` = 2, 3 on both sides, `q.x = +-0`, and fused
/// sums separated before their truncations (`j`; each product of the
/// blended `X` and `Y`), searched here.
fn rain_cases() -> Vec<Rain> {
    let mut out = Vec::new();
    // Screen edges: X = (x + 1) * 64, Y = (1 - y) * 64 on the 120 x 100
    // screen: X = 0 at x = -1, 120 at 0.875; Y = 0 at y = 1, 100 at
    // -0.5625.
    // Depth samples decoding to 0 (hidden whenever on the screen).
    let mut r = affine_rain(6, 0);
    r.pos = vec![[-1.0, 0.0, 0.5], [0.875, 0.0, 0.5], [0.0, 1.0, 0.5], [0.0, -0.5625, 0.5], [-0.984375, 0.0, 0.5], [0.0, 0.984375, 0.5]];
    out.push(r);
    // A 4 x 4 screen: X = -4 (x = -1.0625), 8 (x = -0.875), Y = 8 (y =
    // 0.875), with the other coordinate inside.
    for (x, y) in [(-1.0625f32, 0.96875f32), (-0.875, 0.96875), (-0.96875, 0.875), (-1.078125, 0.96875), (-0.859375, 0.96875), (-0.96875, 0.859375)] {
        let mut r = affine_rain(1, 0x10_0000);
        r.wh = (4, 4);
        r.pos = vec![[x, y, 0.5]];
        out.push(r);
    }
    // j = 256 (h1C = 1, h14 = 0) against z = 255, 256, 257; j = 0.
    for base in [255u32, 256, 257] {
        let mut r = affine_rain(2, base);
        r.h14 = 0;
        out.push(r);
    }
    let mut r = affine_rain(1, 0);
    r.h14 = 0;
    r.h1c = 0;
    out.push(r);
    // The size thresholds: w = 4 against K1 = 4 (and its neighbours); k =
    // +0 (w = inf, the stale word) against K2 = -0; k = 100 K3 against K4
    // (fast) and K8 (slow).
    let rom = rom_ks();
    for k1 in [4.0f32, f32::from_bits(4.0f32.to_bits() - 1), f32::from_bits(4.0f32.to_bits() + 1)] {
        let mut r = affine_rain(1, 0x10_0000);
        r.m[15] = 4.0;
        let mut ks = rom;
        (ks[2], ks[3], ks[8]) = (0.0, 1.0, 1000.0);
        ks[1] = k1;
        r.ks = Some(ks);
        out.push(r);
    }
    let mut r = affine_rain(1, 0x10_0000);
    r.m[15] = 0.0;
    r.stale_w = f32::INFINITY.to_bits();
    let mut ks = rom;
    (ks[1], ks[2], ks[3], ks[4], ks[8]) = (1.0, -0.0, 1.5, 1000.0, 1000.0);
    r.ks = Some(ks);
    out.push(r);
    for (vy, at) in [(150.0f32, 4usize), (100.0, 8), (50.0, 8), (f32::from_bits(100.0f32.to_bits() + 1), 4)] {
        let mut ks = rom;
        ks[1] = -1.0;
        ks[2] = 100.0;
        ks[3] = 1.5;
        ks[at] = 150.0;
        let mut r = affine_rain(1, 0x10_0000);
        r.vel = [0.0, vy];
        r.ks = Some(ks);
        out.push(r);
    }
    // The spawn threshold equal to the next value (and one ulp below).
    for d in [0u32, 1] {
        let mut r = affine_rain(2, 0x10_0000);
        r.states = vec![0, 0];
        let n = 0x6000_0000u32;
        r.rng = state_before(n);
        let mut ks = rom;
        ks[0] = f32::from_bits((f32w(n as i32) / 2147483648.0).to_bits() - d);
        r.ks = Some(ks);
        out.push(r);
    }
    // dx, dy = 2 and 3 on both sides (b = 1: X = trunc(q.x)); q.x = +-0.
    for (qx, qy) in [(66.0f32, 64.0f32), (67.0, 64.0), (62.0, 64.0), (61.0, 64.0), (64.0, 66.0), (64.0, 67.0), (64.0, 62.0), (64.0, 61.0), (0.0, 64.0), (-0.0, 64.0)] {
        let mut r = affine_rain(1, 0x10_0000);
        r.blend = 1.0;
        r.prev = vec![[qx, qy]];
        out.push(r);
    }
    // Separators for the fused j sum: z = the smaller of the two j's (hidden
    // when z < j).
    for (h14, h1c) in [(3i16, 1i16), (7, -2), (5, 3)] {
        let mut found = 0;
        'n: for n in 1..3000i32 {
            let near = ((n as f32 / 256.0) - f32::from(h1c)) / f32::from(h14);
            for u in -100i32..100 {
                let z = f32::from_bits((near.to_bits() as i32 + u) as u32);
                if !(z > 0.0 && z < 1000.0) {
                    continue;
                }
                let unfused = trunc((f32::from(h1c) + z * f32::from(h14)) * 256.0) as i32;
                let fused = trunc(f32::from(h14).mul_add(z, f32::from(h1c)) * 256.0) as i32;
                if unfused != fused && unfused > 0 && fused > 0 {
                    let mut r = affine_rain(1, unfused.min(fused) as u32);
                    r.h14 = h14;
                    r.h1c = h1c;
                    r.pos = vec![[0.0, 0.0, z]];
                    out.push(r);
                    found += 1;
                    if found == 2 {
                        break 'n;
                    }
                    break;
                }
            }
        }
        assert!(found > 0, "no j separator for h14 = {h14}, h1C = {h1c}");
    }
    // Separators for the blended X = trunc(q.x b + (1 - b) sx), fusing
    // either product, and the same for Y; the other coordinate far away so
    // the streak's end is placed. The point is at sx = sy = 70 (x = 3/32,
    // y = -3/32): at 64 the product (1 - b) * 64 would be exact and its
    // fused form equal.
    for axis in 0..2 {
        for fuse_first in [true, false] {
            let mut found = 0;
            'b: for b in [0.3f32, 0.7, 0.123, 0.9, 0.55] {
                let c = 1.0 - b;
                let cs = c * 70.0;
                for n in 70..400i32 {
                    let near = (n as f32 - cs) / b;
                    for u in -60i32..60 {
                        let q = f32::from_bits((near.to_bits() as i32 + u) as u32);
                        let unfused = trunc(q * b + cs);
                        let fused = if fuse_first { trunc(q.mul_add(b, cs)) } else { trunc(c.mul_add(70.0, q * b)) };
                        if unfused != fused {
                            let mut r = affine_rain(1, 0x10_0000);
                            r.blend = b;
                            r.pos = vec![[0.09375, -0.09375, 0.5]];
                            r.prev = vec![if axis == 0 { [q, 400.0] } else { [400.0, q] }];
                            out.push(r);
                            found += 1;
                            if found == 3 {
                                break 'b;
                            }
                            continue 'b;
                        }
                    }
                }
            }
            assert!(found > 0, "no blend separator for axis {axis}, first {fuse_first}");
        }
    }
    // The fused e = 340 u + 10 separated: the fifth value of the spawn set
    // so the two sums differ (A = C = 0, B = 1 and the camera at 0 make p =
    // e exactly). They differ only where the sum leaves the product's
    // binade (searched here).
    let mut found = 0;
    for n in (0x3000_0000u32..0x7FFF_FFFF).step_by(0x3_0001) {
        let u = f32w(n as i32) / 2147483648.0;
        if u * 340.0 + 10.0 != u.mul_add(340.0, 10.0) {
            let mut r = affine_rain(1, 0x10_0000);
            r.states = vec![0];
            r.axes = [0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0];
            let mut x = n;
            for _ in 0..5 {
                x = state_before(x);
            }
            r.rng = x;
            let mut ks = rom;
            ks[0] = -1.0;
            r.ks = Some(ks);
            out.push(r);
            found += 1;
            if found == 4 {
                break;
            }
        }
    }
    assert!(found > 0, "no separator for 340 u + 10");
    // The same for 10 + 190 u, the sixth to eighth draws (C's components:
    // that component of C = 1, everything else 0).
    for k in 0..3usize {
        let mut found = 0;
        for n in (0x0100_0000u32..0x7FFF_FFFF).step_by(0x1_0003) {
            let u = f32w(n as i32) / 2147483648.0;
            if 10.0 + 190.0 * u != 190.0f32.mul_add(u, 10.0) {
                let mut r = affine_rain(1, 0x10_0000);
                r.states = vec![0];
                r.axes = [0.0; 12];
                r.axes[6 + k] = 1.0;
                let mut x = n;
                for _ in 0..6 + k {
                    x = state_before(x);
                }
                r.rng = x;
                let mut ks = rom;
                ks[0] = -1.0;
                r.ks = Some(ks);
                out.push(r);
                found += 1;
                if found == 3 {
                    break;
                }
            }
        }
        assert!(found > 0, "no separator for 10 + 190 u");
    }
    // Unseeded generator (the tick count's low word), spawning.
    let mut r = affine_rain(3, 0x10_0000);
    r.states = vec![0, 0, 2];
    r.seeded = 0;
    let mut ks = rom;
    ks[0] = -1.0;
    r.ks = Some(ks);
    out.push(r);
    // The projection failing (behind, w' = 0): w is the stale frame word.
    let mut r = affine_rain(2, 0x10_0000);
    r.m[15] = 0.0;
    r.stale_w = 4.0f32.to_bits();
    out.push(r);
    out
}

#[test]
fn func_80010EA0_cases() {
    for (k, r) in rain_cases().iter().enumerate() {
        rain_case(0x10EA + k as u64, r).unwrap_or_else(|e| panic!("{k}: {e}"));
    }
}

// ---- func_80013DC0: draw a string, every page of the selected font ----

const STR: u32 = 0x8030_0000;
const FONTS: [u32; 3] = [0x8030_1000, 0x8030_1100, 0x8030_1200];
const GLYPHS: u32 = 0x8030_2000;
const EXT: u32 = 0x8030_3000;
const DL: u32 = 0x8031_0000;
const SEG_K: u32 = 0x800A_1CA4;
const ONLY: u32 = 0x800D_6910;
const TCOLOUR: u32 = 0x800A_1CCC;
const CURSOR: u32 = 0x800A_1CD0;
const END: u32 = 0x800A_1CD4;
const BOX: u32 = 0x800D_6914;
const RECTS: u32 = 0x800A_6978;

#[derive(Clone, Debug)]
struct Font {
    format: u32,
    pages: i32,
    line: i16,
    first: u8,
    last: u8,
    table: bool,
    ext: bool,
    tex: u32,
}

#[derive(Clone, Debug)]
struct Text {
    seed: u64,
    text: Vec<u8>,
    fonts: Vec<Font>,
    table: [u8; 9],
    count: u32,
    k: i32,
    cursor: (i16, i16),
    colour: u32,
    screen: (i16, i16),
    ybox: (i16, i16),
    rects: u16,
    /// Every glyph record with `oy = 0` and `h = 0`: one-line strings then
    /// leave `ymin = ymax`.
    flat: bool,
}

/// String tokens: plain characters (no `~`), lowercase, high characters,
/// the escapes (`~b` included), and `~` with any other byte.
fn token() -> BoxedStrategy<Vec<u8>> {
    prop_oneof![
        4 => (0x20u8..0x7E).prop_filter("no ~", |c| *c != b'~').prop_map(|c| vec![c]),
        2 => (b'a'..=b'z').prop_map(|c| vec![c]),
        2 => (0x97u8..=0xFF).prop_map(|c| vec![c]),
        5 => prop::sample::select(b"0123456789bcknoprst~f".to_vec()).prop_map(|e| vec![b'~', e]),
        1 => (1u8..=0xFF).prop_map(|e| vec![b'~', e]),
    ]
    .boxed()
}

/// A string, sometimes after a `~f` prefix with a digit or any byte, and
/// sometimes with the drawer's QUIRK `~` before a NUL and a tail.
fn text() -> BoxedStrategy<Vec<u8>> {
    (
        prop_oneof![2 => Just(None), 2 => (b'0'..=b'9').prop_map(Some), 1 => any::<u8>().prop_map(Some)],
        prop::collection::vec(token(), 0..16),
        prop_oneof![4 => Just(None), 1 => prop::collection::vec(token(), 0..4).prop_map(Some)],
    )
        .prop_map(|(prefix, t, tail)| {
            let mut v = Vec::new();
            if let Some(d) = prefix {
                v.extend_from_slice(&[b'~', b'f', d]);
            }
            v.extend(t.concat());
            if let Some(tail) = tail {
                v.extend_from_slice(b"~\0");
                v.extend(tail.concat());
            }
            v.push(0);
            v
        })
        .boxed()
}

fn font() -> BoxedStrategy<Font> {
    (
        prop_oneof![3 => Just(0u32), 3 => Just(2u32), 1 => Just(1u32), 1 => any::<u32>()],
        prop_oneof![4 => 0i32..4, 1 => -2i32..0, 1 => Just(i32::MIN)],
        prop_oneof![3 => 0i16..24, 1 => any::<i16>()],
        prop_oneof![Just(0u8), 0x20u8..0x41],
        prop_oneof![0x5Au8..=0x62, 0x7Au8..=0xFF],
        prop_oneof![4 => Just(true), 1 => Just(false)],
        prop_oneof![3 => Just(true), 1 => Just(false)],
        any::<u32>(),
    )
        .prop_map(|(format, pages, line, first, last, table, ext, tex)| Font { format, pages, line, first, last, table, ext, tex })
        .boxed()
}

fn text_input() -> BoxedStrategy<Text> {
    (
        (any::<u64>(), text(), prop::collection::vec(font(), 3), prop::array::uniform9(0u8..3), prop_oneof![3 => Just(7u32), 1 => 0u32..10]),
        (prop_oneof![4 => 0i32..3, 1 => Just(-1i32), 1 => any::<i32>()], any::<(i16, i16)>(), any::<u32>()),
        (prop_oneof![3 => Just((320i16, 240i16)), 1 => any::<(i16, i16)>()], prop_oneof![Just((i16::MAX, i16::MIN)), any::<(i16, i16)>(), Just((0i16, 100i16))], prop_oneof![Just(0u16), 0u16..40, any::<u16>()]),
    )
        .prop_map(|((seed, text, fonts, table, count), (k, cursor, colour), (screen, ybox, rects))| Text { seed, text, fonts, table, count, k, cursor, colour, screen, ybox, rects, flat: false })
        .boxed()
}

fn put_text(t: &Text) -> State {
    let mut s = state(t.seed);
    s.randomise_memory(t.seed ^ 0x5EED, DL, 0x1_0000);
    s.randomise_memory(t.seed ^ 0xF4A3, SP_AT - 0x400, 0x400);
    s.randomise_memory(t.seed ^ 0xF0, FONTS[0], 0x300);
    s.randomise_memory(t.seed ^ 0x6170, GLYPHS, 0x2000);
    let mut rng = Rng::new(t.seed ^ 0x7E7E);
    let mut m = s.rdram.mem();
    m.write_bytes(STR, &t.text);
    for (f, at) in t.fonts.iter().zip(FONTS) {
        m.write_u32(at, f.format);
        m.write_u32(at + 4, f.pages as u32);
        m.write_u32(at + 0x48, f.tex);
        m.write_u16(at + 0x4C, f.line as u16);
        m.write_u8(at + 0x5A, f.first);
        m.write_u8(at + 0x5B, f.last);
        m.write_u32(at + 0x5C, if f.table { GLYPHS } else { 0 });
        m.write_u32(at + 0x60, if f.ext { EXT } else { 0 });
    }
    // Glyph records on pages 0..3, some missing (s = -1).
    for at in [GLYPHS, EXT] {
        for r in 0..256u32 {
            let v = rng.next_u32();
            m.write_u8(at + 16 * r, (v % 5) as u8);
            if v % 7 == 0 {
                m.write_u16(at + 16 * r + 8, 0xFFFF);
            }
            if t.flat {
                m.write_u16(at + 16 * r + 4, 0);
                m.write_u16(at + 16 * r + 0xE, 0);
            }
        }
    }
    for (k, f) in t.table.iter().enumerate() {
        m.write_u32(POINTER_TABLE_6940 + 4 * k as u32, FONTS[*f as usize]);
    }
    m.write_u32(POINTER_COUNT, t.count);
    m.write_u32(DL_HEAD, DL);
    m.write_u32(SEG_K, t.k as u32);
    m.write_u16(CURSOR, t.cursor.0 as u16);
    m.write_u16(CURSOR + 2, t.cursor.1 as u16);
    m.write_u32(TCOLOUR, t.colour);
    m.write_u16(SCREEN, t.screen.0 as u16);
    m.write_u16(SCREEN + 2, t.screen.1 as u16);
    m.write_u16(BOX, t.ybox.0 as u16);
    m.write_u16(BOX + 2, t.ybox.1 as u16);
    m.write_u16(RECTS, t.rects);
    drop(m);
    s.ctx.gpr[A0] = sext(STR);
    s
}

/// Two words at the display-list head (the head advanced first), the
/// second stored first if `second_first`.
fn append(w: &mut State, a: u32, b: u32, second_first: bool) {
    let head = word(w, DL_HEAD);
    wr(w, DL_HEAD, head.wrapping_add(8));
    if second_first {
        wr(w, head.wrapping_add(4), b);
        wr(w, head, a);
    } else {
        wr(w, head, a);
        wr(w, head.wrapping_add(4), b);
    }
}

fn text_model(s: &State) -> State {
    let mut w = s.clone();
    let fr = SP_AT - 0x48;
    saves(&mut w, s, 0x48, &[(0x2C, RA), (0x48, A0), (0x28, S5), (0x24, S4), (0x20, S3), (0x1C, S2), (0x18, S1), (0x14, S0)]);
    call_c(&mut w, 0x48, &[(A0, 0)], imports::func_80011E54);
    wh(&mut w, BOX + 4, 1000);
    let str0 = word(&w, fr + 0x48);
    wh(&mut w, BOX + 6, (-1000i16) as u16);
    wr(&mut w, ONLY, 0);
    // The "~b" scan.
    let mut v0 = u32::from(byte(&w, str0));
    if v0 != 0 {
        let mut p = str0;
        loop {
            if v0 == 0x7E && byte(&w, p.wrapping_add(1)) == b'b' {
                wr(&mut w, ONLY, 1);
            }
            v0 = u32::from(byte(&w, p.wrapping_add(1)));
            p = p.wrapping_add(1);
            if v0 == 0 || word(&w, ONLY) != 0 {
                break;
            }
        }
    }
    let mut str1 = str0;
    let mut skip = 0;
    if byte(&w, str0) == b'~' && byte(&w, str0.wrapping_add(1)) == b'f' {
        let k = sext16(u32::from(byte(&w, str0.wrapping_add(2))).wrapping_sub(0x30));
        call_c(&mut w, 0x48, &[(A0, k)], imports::func_80011E54);
        str1 = word(&w, fr + 0x48);
        skip = 3;
    }
    let (x, y) = (half(&w, CURSOR), half(&w, CURSOR + 2));
    let head = word(&w, DL_HEAD);
    wr(&mut w, DL_HEAD, head.wrapping_add(8));
    wh(&mut w, fr + 0x30, x);
    wh(&mut w, fr + 0x32, y);
    wr(&mut w, head, 0xFA00_0000);
    let colour = word(&w, TCOLOUR);
    wr(&mut w, head.wrapping_add(4), colour);
    append(&mut w, 0xFCFF_97FF, 0xFF2D_FEFF, true);
    let mut font = word(&w, POINTER_SELECTED);
    let mut format = word(&w, font);
    if format == 0 {
        append(&mut w, 0xE300_1001, 0xC000, true);
        append(&mut w, 0xFD10_0000, 0x800A_1DD0, false);
        for (a, b) in [(0xE800_0000, 0), (0xF500_0100, 0x0700_0000), (0xE600_0000, 0), (0xF000_0000, 0x073F_C000), (0xE700_0000, 0)] {
            append(&mut w, a, b, true);
        }
        font = word(&w, POINTER_SELECTED);
        format = word(&w, font);
    }
    if format == 2 {
        append(&mut w, 0xE300_1001, 0x8000, true);
        let head = word(&w, DL_HEAD);
        wr(&mut w, DL_HEAD, head.wrapping_add(8));
        wr(&mut w, head, 0xFD10_0000);
        let tex = word(&w, word(&w, POINTER_SELECTED).wrapping_add(0x48));
        wr(&mut w, head.wrapping_add(4), tex);
        for (a, b) in [(0xE800_0000, 0), (0xF500_0100, 0x0700_0000), (0xE600_0000, 0), (0xF000_0000, 0x0703_C000), (0xE700_0000, 0), (0xE600_0000, 0)] {
            append(&mut w, a, b, true);
        }
        font = word(&w, POINTER_SELECTED);
    }
    let text = str1.wrapping_add(skip);
    if (word(&w, font.wrapping_add(4)) as i32) > 0 {
        let mut i = 0u32;
        loop {
            let (cx, cy) = (half(&w, fr + 0x30), half(&w, fr + 0x32));
            wh(&mut w, CURSOR, cx);
            wh(&mut w, CURSOR + 2, cy);
            let regs = [(S0, sext(font)), (S1, u64::from(i)), (S2, sext(DL_HEAD)), (S3, sext(text)), (S4, sext(CURSOR)), (S5, sext(POINTER_SELECTED))];
            for (r, v) in regs {
                w.ctx.gpr[r] = v;
            }
            call_c(&mut w, 0x48, &[(A0, sext(text)), (A1, sext(font)), (A2, sext16(i))], imports::func_80012BF0);
            font = word(&w, POINTER_SELECTED);
            i += 1;
            if !((i as i32) < word(&w, font.wrapping_add(4)) as i32) {
                break;
            }
        }
    }
    append(&mut w, 0xE700_0000, 0, true);
    let (x0, x1) = (sext16(u32::from(half(&w, BOX + 4))), sext16(u32::from(half(&w, BOX + 6))));
    if (x0 as i64) < (x1 as i64) {
        let (y0, y1) = (sext16(u32::from(half(&w, BOX))), sext16(u32::from(half(&w, BOX + 2))));
        if (y0 as i64) < (y1 as i64) {
            call_c(&mut w, 0x48, &[(A0, x0), (A1, y0), (A2, x1), (A3, y1)], imports::func_80087814);
        }
    }
    let (ex, ey) = (half(&w, END), half(&w, END + 2));
    wh(&mut w, CURSOR, ex);
    wh(&mut w, CURSOR + 2, ey);
    w
}

fn text_case(t: &Text) -> Result<(), TestCaseError> {
    let s = put_text(t);
    let want = text_model(&s);
    let after = run("func_80013DC0", misc::func_80013DC0, &s)?;
    same_memory(&after, &want)?;
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    /// Strings with and without `~b` and a `~f` prefix (digits and any
    /// byte, clamped by any count), fonts of formats 0, 2 and others with
    /// up to three pages (none, negative), glyphs on every page, the
    /// segment selection, the text box's y bounds as an earlier string
    /// left them (empty, inverted, any).
    #[test]
    fn func_80013DC0(t in text_input()) {
        text_case(&t)?;
    }
}

fn base_text(text: &[u8]) -> Text {
    let f = Font { format: 0, pages: 2, line: 12, first: 0x20, last: 0x7E, table: true, ext: true, tex: 0x8012_3450 };
    Text {
        seed: 3,
        text: text.to_vec(),
        fonts: vec![f.clone(), Font { format: 2, pages: 3, ..f.clone() }, Font { format: 1, pages: 1, ..f }],
        table: [0, 1, 2, 0, 1, 2, 0, 1, 2],
        count: 7,
        k: 1,
        cursor: (40, 50),
        colour: 0x1122_3344,
        screen: (320, 240),
        ybox: (0, 100),
        rects: 0,
        flat: false,
    }
}

/// Constructed cases: `~b` first, last, after a `~` and alone; `~f` with
/// each font, past the count and negative; one page; flat glyphs (`ymin =
/// ymax` after drawing: the first glyph sets all four bounds, the x reset
/// having made the box empty) and ordinary ones; an empty string (the x
/// bounds stay 1000 and -1000, nothing queued).
#[test]
fn func_80013DC0_cases() {
    let mut cases = vec![
        base_text(b"~bAB\0"),
        base_text(b"AB~b\0"),
        base_text(b"A~~b\0"),
        base_text(b"~\0"),
        base_text(b"\0"),
        base_text(b"A~b~bC~bD\0"),
        base_text(b"~f1AB~b\0"),
        base_text(b"~f2AB\0"),
        base_text(b"~f9AB\0"),
        base_text(b"~f/AB\0"),
        base_text(b"~fAB\0"),
        base_text(b"~~fAB\0"),
        base_text(b"f~AB\0"),
    ];
    let boxes = cases.len();
    for flat in [true, false, true] {
        let mut t = base_text(b"ABCDEFGHIJKLMNOPQRSTUVWXYZ\0");
        t.flat = flat;
        cases.push(t);
    }
    let mut t = base_text(b"ABC\0");
    t.count = 0;
    cases.push(t);
    let mut t = base_text(b"~f1ABC\0");
    t.fonts[1].pages = 1;
    cases.push(t);
    for (i, t) in cases.iter().enumerate() {
        for seed in 0..3 {
            let mut t = t.clone();
            t.seed = seed * 0x1_0001 + i as u64;
            text_case(&t).unwrap_or_else(|e| panic!("case {i} seed {seed}: {e}"));
            if (boxes..boxes + 3).contains(&i) {
                // The y tie only shows if glyphs were drawn (x bounds
                // grown), with flat glyphs ymin = ymax.
                let after = text_model(&put_text(&t));
                assert!((half(&after, BOX + 4) as i16) < (half(&after, BOX + 6) as i16), "case {i}: no glyph drawn");
                assert_eq!(t.flat, half(&after, BOX) == half(&after, BOX + 2), "case {i}: y bounds");
            }
        }
    }
}
