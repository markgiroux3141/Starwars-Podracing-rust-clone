//! The two target markers of the HUD (func_8000FA2C, game::misc). Recompiled C vs Rust with the callees as C.
//! The models replay the callees' C on a copy of the state in the same
//! order with the same arguments (and the s registers the port holds),
//! adding the functions' own loads and stores; whole RDRAM (and the
//! registers `compare` checks) is compared.
//! The marker's own model (depth3_8000F0DC.rs) says which states its C can
//! run (no NaN operand).

// Tests are named after the functions (func_8000FA2C), capitals included.
#![allow(non_snake_case)]

use difftest::rom::baserom;
use difftest::{compare, State};
use game::imports;
use game::misc;
use game::misc::RECORDS;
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
    if seed & 1 != 0 {
        // A non-canonical `ra`: the frame's `sw`/`lw` gives back the
        // sign-extended low word.
        s.ctx.gpr[RA] ^= 0x5A5A_0000_0000_0000;
    }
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

// ---- a HUD marker with eight satellites (func_8000F0DC's) ----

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

fn ring() -> BoxedStrategy<Ring> {
    (
        (prop_oneof![8 => 0u64..2, 1 => 2u64..4], any::<u32>()),
        (prop_oneof![Just(50i32), Just(49), Just(0), -100i32..60, any::<i32>()], fin(), record_word(), any::<u32>()),
        (prop::collection::vec(record_word(), 8), prop::collection::vec(fin(), 8), prop::collection::vec(fin(), 8), prop::collection::vec(any::<u8>(), 24)),
        (screen(), prop_oneof![Just(0u32), any::<u32>()], fin(), prop_oneof![Just(0u32), Just(2u32), any::<u32>()]),
        (prop_oneof![-2i32..300, any::<i32>()], prop_oneof![3 => Just(None), 1 => fin().prop_map(Some)], prop_oneof![3 => Just(None), 1 => (fin(), fin()).prop_map(Some)]),
    )
        .prop_map(|((i, ihi), (n, size, main, colour), (sats, scales, ks, bytes), (wh, fade_on, fade, flags), (max, k, consts))| Ring {
            i: u64::from(ihi) << 32 | i,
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

// ---- func_8000FA2C: both markers ----

const POINTS: u32 = 0x800D_57D0;
/// The last screen point (x, y tables), the one before, the oldest.
const NOW: [u32; 2] = [0x800D_5790, 0x800D_5798];
const LAST: [u32; 2] = [0x800D_57A0, 0x800D_57A8];
const OLDEST: [u32; 2] = [0x800D_57B0, 0x800D_57B8];
const PRESSED: u32 = 0x8009_B7D8;
const SWITCH: u32 = 0x8009_B7D0;
const HELD: u32 = 0x800D_76F0;
const PROJECTION: u32 = 0x8011_2E20;
const MIRROR: u32 = 0x800D_697C;
const VIEWPORT: u32 = 0x8030_0000;
/// A marker strength's alpha (a double).
const STRENGTH: u32 = 0x800A_8698;

#[derive(Clone, Debug)]
struct Markers {
    seed: u64,
    rings: [Ring; 2],
    points: [[f32; 3]; 2],
    scale: (f32, f32),
    mirror: u32,
    /// The buttons' words and the switch.
    keys: (u32, i32, u32),
}

fn markers() -> BoxedStrategy<Markers> {
    let one = |i: u64| {
        (ring(), prop_oneof![1 => Just(None), 4 => (0u32..64).prop_map(Some)]).prop_map(move |(r, main)| {
            // The counters mostly below 50, the constants the ROM's.
            Ring { i, main: main.unwrap_or(r.main), n: if r.n % 3 == 0 { r.n } else { r.n.rem_euclid(50) }, k: None, consts: None, size: r.size, ..r }
        })
    };
    let point = || (-1.5f32..1.5, -1.5f32..1.5, prop_oneof![4 => 0.5f32..40.0, 1 => -5.0f32..0.5]).prop_map(|(x, y, z)| [x * z, y * z, z]);
    let keys = (prop_oneof![1 => Just(0x200u32), 1 => any::<u32>()], prop_oneof![2 => Just(1i32), 1 => Just(0), 1 => Just(-1)], prop_oneof![1 => Just(0x1100u32), 1 => Just(0x1000), 1 => Just(0x100), 1 => any::<u32>()]);
    (any::<u64>(), (one(0), one(1)), (point(), point()), (0.5f32..2.0, 0.5f32..2.0), prop_oneof![Just(0u32), Just(0x4000), any::<u32>()], keys)
        .prop_map(|(seed, (a, b), (p, q), scale, mirror, keys)| Markers { seed, rings: [a, b], points: [p, q], scale, mirror, keys })
        .boxed()
}

fn put_markers(p: &Markers) -> State {
    let mut s = state(p.seed);
    s.randomise_memory(p.seed ^ 0x5790, NOW[0], 0x110);
    for r in p.rings.iter().rev() {
        put_ring(&mut s, r);
    }
    for (i, v) in p.points.iter().enumerate() {
        for (k, &x) in v.iter().enumerate() {
            wf(&mut s, POINTS + 12 * i as u32 + 4 * k as u32, x);
        }
    }
    let mut m = [0.0f32; 16];
    (m[0], m[5], m[10], m[11], m[14]) = (p.scale.0, p.scale.1, 1.0, 1.0, -1.0);
    for (k, x) in m.into_iter().enumerate() {
        wf(&mut s, PROJECTION + 4 * k as u32, x);
    }
    for (k, v) in [640u16, 480, 0, 0, 640, 480].into_iter().enumerate() {
        wh(&mut s, VIEWPORT + 0x10 + 2 * k as u32, v);
    }
    wr(&mut s, MIRROR, p.mirror);
    wr(&mut s, PRESSED, p.keys.0);
    wr(&mut s, SWITCH, p.keys.1 as u32);
    wr(&mut s, HELD, p.keys.2);
    s.ctx.gpr[A0] = sext(VIEWPORT);
    s
}

/// IDO's double-to-unsigned idiom as the oracle runs it (NOTES, "FPU
/// control register").
fn to_unsigned(x: f64) -> u32 {
    let v = fpu::cvt_w_d(x, fpu::TO_ZERO);
    if (v as i32) < 0 {
        u32::MAX
    } else {
        v
    }
}

/// None outside the markers' domain; else the state and how many were drawn
/// (none: `None` when switched off).
fn markers_model(s: &State) -> Option<(State, Option<u32>)> {
    let fr = SP_AT - 0x80;
    let mut w = s.clone();
    saves(&mut w, s, 0x80, &[(0x80, A0), (0x4C, RA), (0x48, FP), (0x44, S7), (0x40, S6), (0x3C, S5), (0x38, S4), (0x34, S3), (0x30, S2), (0x2C, S1), (0x28, S0)]);
    let rectangle = -104i64 as u64;
    call_c(&mut w, 0x80, &[(A0, rectangle), (A1, 0)], imports::func_8000A920);
    if word(&w, PRESSED) & 0x200 != 0 && word(&w, SWITCH) as i32 > 0 && word(&w, HELD) & 0x1100 == 0x1100 {
        return Some((w, None));
    }
    wr(&mut w, MAX, 0);
    wr(&mut w, fr + 0x78, 0);
    for (r, v) in [(S5, OLDEST[0]), (S6, LAST[0]), (S7, OLDEST[1]), (FP, LAST[1])] {
        w.ctx.gpr[r] = sext(v);
    }
    let mut drawn = 0;
    for i in 0..2u32 {
        if (word(&w, MAIN + 4 * i) as i32) < 0 {
            continue;
        }
        drawn += 1;
        for k in 0..2 {
            let v = word(&w, LAST[k] + 4 * i);
            wr(&mut w, OLDEST[k] + 4 * i, v);
        }
        for k in 0..2 {
            let v = word(&w, NOW[k] + 4 * i);
            wr(&mut w, LAST[k] + 4 * i, v);
        }
        for (off, v) in [(0x78, 1), (0x14, fr + 0x70), (0x10, fr + 0x74), (0x18, 1)] {
            wr(&mut w, fr + off, v);
        }
        for (r, v) in [(S0, 4 * i), (S1, i), (S2, NOW[0] + 4 * i), (S3, NOW[1] + 4 * i), (S4, MAIN + 4 * i)] {
            w.ctx.gpr[r] = sext(v);
        }
        call_c(&mut w, 0x80, &[(A0, s.ctx.gpr[A0]), (A1, sext(POINTS + 12 * i)), (A2, sext(fr + 0x6C)), (A3, sext(fr + 0x68))], imports::func_8000EBE8);
        let at = [0x6C, 0x68].map(|o| trunc(rf(&w, fr + o)));
        for k in 0..2 {
            wr(&mut w, NOW[k] + 4 * i, at[k]);
        }
        let args = [(A0, sext(at[0])), (A1, sext(at[1])), (A2, u64::from(i))];
        let mut inside = w.clone();
        for (r, v) in args {
            inside.ctx.gpr[r] = v;
        }
        ring_model(&inside)?;
        call_c(&mut w, 0x80, &args, imports::func_8000F0DC);
    }
    if drawn > 0 {
        let k = f64::from_bits(u64::from(word(&w, STRENGTH)) << 32 | u64::from(word(&w, STRENGTH + 4)));
        let a = to_unsigned(f64::from(word(&w, MAX) as i32) * k);
        wr(&mut w, fr + 0x10, a);
        call_c(&mut w, 0x80, &[(A0, rectangle), (A1, 255), (A2, 255), (A3, 200)], imports::func_8000AB24);
    }
    Some((w, Some(drawn)))
}

fn markers_check(s: &State) -> Result<Option<(State, Option<u32>)>, TestCaseError> {
    let Some((want, drawn)) = markers_model(s) else {
        return Ok(None);
    };
    let after = run("func_8000FA2C", misc::func_8000FA2C, s)?;
    same_memory(&after, &want)?;
    Ok(Some((after, drawn)))
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// Two markers of any kind (none, coming, gone), points in view, out of
    /// it and behind; the switch's three words.
    #[test]
    fn func_8000FA2C(p in markers()) {
        prop_assume!(markers_check(&put_markers(&p))?.is_some());
    }
}

/// Points straight ahead: every pair of records there or not, and the
/// switch, each of its words alone short of it.
#[test]
fn func_8000FA2C_switch() {
    let ring = |i: u64, main: u32| Ring {
        i,
        n: 0,
        size: 1.0,
        main,
        colour: 0x4080_C0FF,
        sats: vec![u32::MAX, 9, 10, u32::MAX, 11, 12, 13, 14],
        scales: vec![1.0; 8],
        ks: vec![0.5; 8],
        bytes: vec![7; 24],
        wh: (320, 240),
        fade_on: 0,
        fade: 0.0,
        flags: 0,
        max: 5,
        k: None,
        consts: None,
    };
    for (keys, on) in [((0u32, 1i32, 0x1100u32), true), ((0x200, 0, 0x1100), true), ((0x200, 1, 0x1000), true), ((0x200, 1, 0x100), true), ((0x200, 1, 0x1100), false), ((u32::MAX, i32::MAX, u32::MAX), false)] {
        for (a, b) in [(3, 4), (u32::MAX, 4), (3, u32::MAX), (u32::MAX, u32::MAX)] {
            let p = Markers { seed: 2, rings: [ring(0, a), ring(1, b)], points: [[0.0, 0.0, 5.0], [0.5, 0.25, 5.0]], scale: (1.0, 1.0), mirror: 0, keys };
            let (after, drawn) = markers_check(&put_markers(&p)).unwrap().expect("in the domain");
            let n = u32::from(a != u32::MAX) + u32::from(b != u32::MAX);
            assert_eq!(drawn, on.then_some(n));
            if on && a != u32::MAX {
                assert_eq!([word(&after, NOW[0]), word(&after, NOW[1])], [160, 120]);
            }
        }
    }
}
