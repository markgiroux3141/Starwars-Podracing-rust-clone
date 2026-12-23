//! Depth 2 at 0x800366DC..0x8003AE64 (game::render, spline): the
//! reflection-mapping LookAt, the render state reset into a caller's
//! display list, and advancing a spline walker. Recompiled C vs Rust with
//! the callees as C. The models replay the callees' C on a copy of the
//! state in the same order with the same arguments (and the s registers
//! and callee-saved FPRs the port holds), adding the functions' own
//! stores; whole RDRAM is compared.

// Tests are named after the functions (func_800366DC), capitals included.
#![allow(non_snake_case)]

use difftest::rom::baserom;
use difftest::{compare, State};
use game::imports;
use game::misc::{FRAME_TIME, MTX43_DEPTH, MTX43_STACK};
use game::recomp::{reg::*, RecompFn};
use game::render::DL2_HEAD;
use game::{render, spline};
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

fn state(seed: u64) -> State {
    let mut s = State::new();
    s.randomise_registers(seed);
    s.ctx.gpr[SP] = sext(SP_AT);
    load_data(&mut s);
    s
}

/// The game's data segment (`0x80098000..0x800AE8B0`) as the ROM image has
/// it.
fn load_data(s: &mut State) {
    let rom = baserom();
    let mut m = s.rdram.mem();
    for va in (0x8009_8000u32..0x800A_E8B0).step_by(4) {
        let o = (va - 0x8000_0400 + 0x1000) as usize;
        m.write_u32(va, u32::from_be_bytes(rom[o..o + 4].try_into().unwrap()));
    }
}

/// A float of the data segment, read from baserom.z64.
fn rom_f(va: u32) -> f32 {
    let o = (va - 0x8000_0400 + 0x1000) as usize;
    f32::from_be_bytes(baserom()[o..o + 4].try_into().unwrap())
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

fn call_c(w: &mut State, frame: u32, args: &[(usize, u64)], f: RecompFn) -> u64 {
    for &(r, v) in args {
        w.ctx.gpr[r] = v;
    }
    w.ctx.gpr[SP] = sext(SP_AT - frame);
    w.run(f);
    w.ctx.gpr[V0]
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
fn add(a: f32, b: f32) -> Option<f32> {
    Some(ok(a)? + ok(b)?)
}
fn sub(a: f32, b: f32) -> Option<f32> {
    Some(ok(a)? - ok(b)?)
}

/// Scale-free: a full mantissa times a power of two over many binades,
/// either sign, and the edge values.
fn scalefree() -> BoxedStrategy<f32> {
    prop_oneof![
        6 => (1.0f32..2.0, -24i32..12, any::<bool>()).prop_map(|(m, e, neg)| {
            let v = m * 2f32.powi(e);
            if neg { -v } else { v }
        }),
        1 => Just(0.0f32),
        1 => Just(-0.0f32),
        1 => (1u32..0x0080_0000).prop_map(f32::from_bits),
    ]
    .boxed()
}

// ---- func_800366DC: the reflection LookAt ----

const FLAG: u32 = 0x800A_3FE8;
const CAMP: u32 = 0x8011_2C94;
const CAM: u32 = 0x8030_4000;
const LA: u32 = 0x8030_5000;
const K: [u32; 3] = [0x800A_AAE0, 0x800A_AAE4, 0x800A_AAE8];

fn byte_of(k: f32) -> Option<u8> {
    let p = mul(k, 128.0)?;
    let c = if p < 127.0 { p } else { 127.0 };
    // In range for the components the tests reach (|c| <= 2^31).
    assert!(c.abs() < 2.0e9);
    Some(c.trunc() as i32 as u8)
}

fn lookat_model(s: &State) -> Option<State> {
    let mut w = s.clone();
    let fr = SP_AT - 0x90;
    wr(&mut w, fr + 0x14, s.ctx.gpr[RA] as u32);
    if word(s, FLAG) == 0 {
        return Some(w);
    }
    let la = s.ctx.gpr[A0] as u32;
    wr(&mut w, SP_AT, la);
    call_c(&mut w, 0x90, &[(A0, sext(fr + 0x50))], imports::func_80034374);
    let cp = word(&w, CAMP);
    for k in 0..3 {
        let v = sub(rf(&w, fr + 0x80 + 4 * k), rf(&w, cp + 0xA0 + 4 * k))?;
        wf(&mut w, fr + 0x44 + 4 * k, v);
    }
    call_c(&mut w, 0x90, &[(A0, sext(fr + 0x44))], imports::func_800154D0);
    let l = w.ctx.fpr[0].fl();
    let vz = rf(&w, fr + 0x4C);
    let k = K.map(|a| rf(&w, a));
    let fixed = |w: &mut State, x: [f32; 3], y: [f32; 3]| {
        for c in 0..3 {
            wf(w, fr + 0x38 + 4 * c, x[c as usize]);
            wf(w, fr + 0x2C + 4 * c, y[c as usize]);
        }
    };
    if l < k[0] {
        fixed(&mut w, [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]);
    } else if k[1] < vz {
        fixed(&mut w, [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
    } else if vz < k[2] {
        fixed(&mut w, [-1.0, 0.0, 0.0], [0.0, -1.0, 0.0]);
    } else {
        let vy = rf(&w, fr + 0x48);
        let vx = ok(rf(&w, fr + 0x44))?;
        wf(&mut w, fr + 0x38, vy);
        wf(&mut w, fr + 0x3C, -vx);
        wf(&mut w, fr + 0x40, 0.0);
        // The normalise and the cross product's operands: no NaN reaches
        // them for the bounded inputs (asserted by the C itself).
        call_c(&mut w, 0x90, &[(A0, sext(fr + 0x38))], imports::func_800154D0);
        call_c(&mut w, 0x90, &[(A0, sext(fr + 0x2C)), (A1, sext(fr + 0x38)), (A2, sext(fr + 0x44))], imports::func_80015538);
    }
    let x: Vec<f32> = (0..3).map(|c| rf(&w, fr + 0x38 + 4 * c)).collect();
    let y: Vec<f32> = (0..3).map(|c| rf(&w, fr + 0x2C + 4 * c)).collect();
    let bx = [byte_of(x[0])?, byte_of(x[1])?, byte_of(x[2])?];
    let by = [byte_of(y[0])?, byte_of(y[1])?, byte_of(y[2])?];
    wb(&mut w, la + 8, bx[0]);
    wb(&mut w, la + 9, bx[1]);
    wb(&mut w, la + 0xA, bx[2]);
    wb(&mut w, la + 0x18, by[0]);
    wb(&mut w, la + 0x19, by[1]);
    for o in 0..8 {
        wb(&mut w, la + o, 0);
    }
    for o in 0x10..0x18 {
        wb(&mut w, la + o, if o == 0x11 || o == 0x15 { 0x80 } else { 0 });
    }
    wb(&mut w, la + 0x1A, by[2]);
    for (hi, lo) in [(0xDC08_000Au32, la), (0xDC08_030A, la.wrapping_add(0x10))] {
        let h = word(&w, DL2_HEAD);
        wr(&mut w, DL2_HEAD, h.wrapping_add(8));
        wr(&mut w, h + 4, lo);
        wr(&mut w, h, hi);
    }
    Some(w)
}

#[derive(Clone, Debug)]
struct Look {
    depth: u32,
    top: [f32; 12],
    cam: [f32; 3],
    flag: u32,
    /// None: the ROM's thresholds; Some(k, v): threshold k written as v.
    perturb: Option<(usize, f32)>,
    /// Make the input meet a threshold exactly: 1 = `l = K0`, 2 = `v.z =
    /// K1`, 3 = `v.z = K2` (the threshold is written to the computed value).
    tie: u8,
}

fn look() -> BoxedStrategy<Look> {
    let small = || prop_oneof![3 => -2.0f32..2.0, 2 => scalefree().prop_map(|x| x.clamp(-500.0, 500.0)), 1 => -0.06f32..0.06].boxed();
    (
        0u32..8,
        prop::array::uniform12(small()),
        prop::array::uniform3(small()),
        prop_oneof![Just(0u32), Just(1u32), any::<u32>()],
        prop::option::weighted(0.2, (0usize..3, scalefree())),
        prop_oneof![4 => Just(0u8), 1 => 1u8..4],
        // Near the z axis: a fraction of the time, move the camera onto
        // the translation's x and y.
        prop_oneof![3 => Just(None), 1 => scalefree().prop_map(Some)],
    )
        .prop_map(|(depth, mut top, mut cam, flag, perturb, tie, nearz)| {
            if let Some(e) = nearz {
                cam[0] = top[9] - e.clamp(-1.0, 1.0) * 0.01;
                cam[1] = top[10];
                if cam[2] == top[11] {
                    cam[2] += 1.0;
                }
            }
            if top[11] == cam[2] && tie == 0 {
                top[11] += 0.5;
            }
            Look { depth, top, cam, flag, perturb, tie }
        })
        .boxed()
}

fn lookat_state(seed: u64, lk: &Look) -> State {
    let mut s = state(seed);
    s.randomise_memory(seed ^ 0x366, LA, 0x20);
    wr(&mut s, MTX43_DEPTH, lk.depth);
    let e = MTX43_STACK + 48 * lk.depth;
    for (k, x) in lk.top.iter().enumerate() {
        wf(&mut s, e + 4 * k as u32, *x);
    }
    wr(&mut s, CAMP, CAM - 0xA0 + 0x100);
    for (k, x) in lk.cam.iter().enumerate() {
        wf(&mut s, CAM + 0x100 + 4 * k as u32, *x);
    }
    wr(&mut s, FLAG, lk.flag);
    let head = 0x8030_6000 + ((seed as u32 >> 8) & 0x7F8);
    wr(&mut s, DL2_HEAD, head);
    if let Some((k, v)) = lk.perturb {
        wf(&mut s, K[k], v);
    }
    s.ctx.gpr[A0] = sext(LA);
    s
}

/// The normalised `v` and its length as the C computes them.
fn normalised(s: &State) -> (f32, f32) {
    let mut w = s.clone();
    let fr = SP_AT - 0x90;
    call_c(&mut w, 0x90, &[(A0, sext(fr + 0x50))], imports::func_80034374);
    let cp = word(&w, CAMP);
    for k in 0..3 {
        let v = rf(&w, fr + 0x80 + 4 * k) - rf(&w, cp + 0xA0 + 4 * k);
        wf(&mut w, fr + 0x44 + 4 * k, v);
    }
    call_c(&mut w, 0x90, &[(A0, sext(fr + 0x44))], imports::func_800154D0);
    (w.ctx.fpr[0].fl(), rf(&w, fr + 0x4C))
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(768))]

    /// Translations near and far from the camera (scale-free), near the z
    /// axis, the ROM's thresholds or written ones, and thresholds written
    /// equal to the computed length or z.
    #[test]
    fn func_800366DC(seed: u64, lk in look()) {
        let mut s = lookat_state(seed, &lk);
        if lk.tie != 0 && lk.flag != 0 {
            let (l, vz) = normalised(&s);
            match lk.tie {
                1 => wf(&mut s, K[0], l),
                2 => { wf(&mut s, K[0], l.min(0.0)); wf(&mut s, K[1], vz) }
                _ => { wf(&mut s, K[0], l.min(0.0)); wf(&mut s, K[1], vz.abs() + 1.0); wf(&mut s, K[2], vz) }
            }
        }
        let want = lookat_model(&s);
        prop_assume!(want.is_some());
        let after = run("func_800366DC", render::func_800366DC, &s)?;
        same_memory(&after, &want.unwrap())?;
    }
}

/// Each branch at least once with the ROM's thresholds (a check of the
/// strategy's reach, by the statement).
#[test]
fn func_800366DC_branches() {
    let k = K.map(rom_f);
    let cases: [([f32; 3], usize); 4] = [([0.01, 0.0, 0.0], 0), ([0.0, 0.0, 3.0], 1), ([0.0, 0.0, -3.0], 2), ([1.0, 2.0, 0.5], 3)];
    for (v, want) in cases {
        let mut top = [0.0f32; 12];
        top[9..12].copy_from_slice(&v);
        let lk = Look { depth: 2, top, cam: [0.0; 3], flag: 1, perturb: None, tie: 0 };
        let s = lookat_state(7, &lk);
        let (l, vz) = normalised(&s);
        let got = if l < k[0] { 0 } else if k[1] < vz { 1 } else if vz < k[2] { 2 } else { 3 };
        assert_eq!(got, want, "{v:?}");
        let want_state = lookat_model(&s).unwrap();
        let after = compare("func_800366DC", render::func_800366DC, &s).unwrap_or_else(|d| panic!("{d}"));
        assert!(after.rdram.as_words() == want_state.rdram.as_words());
    }
}

// ---- func_80038950: the render state reset into a list ----

const DLP: u32 = 0x8030_7000;
const FOGFLAGS: u32 = 0x800D_697C;

fn reset_model(s: &State) -> State {
    let mut w = s.clone();
    let dl = s.ctx.gpr[A0] as u32;
    wr(&mut w, SP_AT - 0x18 + 0x14, s.ctx.gpr[RA] as u32);
    wr(&mut w, SP_AT, dl);
    wr(&mut w, 0x8011_2DD8, 0x0020_0405);
    for k in 0..13 {
        let v = word(&w, 0x800A_3D68 + 4 * k);
        wr(&mut w, 0x8011_2DE0 + 4 * k, v);
    }
    wr(&mut w, 0x8011_2E14, 0);
    wr(&mut w, 0x8011_2E18, u32::MAX);
    wh(&mut w, 0x8011_2E1C, 0);
    wh(&mut w, 0x8011_2E1E, 0);
    let mut p = word(&w, dl);
    let mut put = |w: &mut State, hi: u32, lo: u32, lo_first: bool| {
        if lo_first {
            wr(w, p + 4, lo);
            wr(w, p, hi);
        } else {
            wr(w, p, hi);
            wr(w, p + 4, lo);
        }
        p = p.wrapping_add(8);
    };
    put(&mut w, 0xD9FF_FFFF, 0x0020_0405, false);
    put(&mut w, 0xD9F0_FDFF, 0, false);
    put(&mut w, 0xD700_0000, 0, false);
    put(&mut w, 0xE700_0000, 0, false);
    put(&mut w, 0xDE00_0000, 0x800A_4010, false);
    let h1 = half(&w, 0x8011_447C) as i16 as i32 as u32;
    put(&mut w, 0xE300_1801, h1, false);
    let h2 = half(&w, 0x8011_447E) as i16 as i32 as u32;
    put(&mut w, 0xE300_1A01, h2, false);
    let mut flags = word(&w, FOGFLAGS);
    if flags & 0x40 == 0 {
        let n = half(&w, 0x800A_3D4C) as i16 as i32;
        let x = half(&w, 0x800A_3D50) as i16 as i32;
        let d = x.wrapping_sub(n);
        let q1 = 128000i32.wrapping_div(d);
        let q2 = (n.wrapping_neg().wrapping_shl(8)).wrapping_add(128000).wrapping_div(d);
        put(&mut w, 0xDB08_0000, ((q1 as u32) << 16) | (q2 as u32 & 0xFFFF), false);
        let c = |k: u32| half(&w, 0x800A_3D44 + 2 * k) as i16 as i32 as u32;
        let rgba = (c(0) << 24) | ((c(1) & 0xFF) << 16) | ((c(2) & 0xFF) << 8) | (c(3) & 0xFF);
        put(&mut w, 0xF800_0000, rgba, false);
        flags = word(&w, FOGFLAGS);
    }
    if flags & 0x20 == 0 {
        put(&mut w, 0xDB02_0000, 0x18, true);
        put(&mut w, 0xDC08_060A, 0x800A_3DB8, false);
        put(&mut w, 0xDC08_090A, 0x800A_3DB0, false);
    }
    wr(&mut w, DL2_HEAD, p);
    call_c(&mut w, 0x18, &[(A0, sext(0x800A_3D68)), (A1, 1)], imports::func_80035BF0);
    let h = word(&w, DL2_HEAD);
    wr(&mut w, dl, h);
    w
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// Each combination of the two flag bits; fog limits and colours over
    /// the whole halfword range (both signs), the copied words random.
    #[test]
    fn func_80038950(seed: u64, flags in prop_oneof![Just(0u32), Just(0x20u32), Just(0x40u32), Just(0x60u32), Just(u32::MAX), any::<u32>()],
                     nx in prop_oneof![(any::<i16>(), any::<i16>()), (-1000i16..1000, -1000i16..1000), Just((i16::MIN, i16::MAX)), Just((i16::MAX, i16::MIN))],
                     colour in prop::array::uniform4(any::<i16>()), hs in (any::<i16>(), any::<i16>()), src in prop::collection::vec(any::<u32>(), 13),
                     head in (0x8030_4000u32..0x8030_5000).prop_map(|h| h & !7)) {
        prop_assume!(nx.0 != nx.1);
        let mut s = state(seed);
        s.randomise_memory(seed ^ 0x950, 0x8011_2DD0, 0x60);
        for (k, v) in src.iter().enumerate() {
            wr(&mut s, 0x800A_3D68 + 4 * k as u32, *v);
        }
        wr(&mut s, FOGFLAGS, flags);
        wh(&mut s, 0x800A_3D4C, nx.0 as u16);
        wh(&mut s, 0x800A_3D50, nx.1 as u16);
        for (k, c) in colour.iter().enumerate() {
            wh(&mut s, 0x800A_3D44 + 2 * k as u32, *c as u16);
        }
        wh(&mut s, 0x8011_447C, hs.0 as u16);
        wh(&mut s, 0x8011_447E, hs.1 as u16);
        wr(&mut s, DLP, head);
        s.ctx.gpr[A0] = sext(DLP);
        let want = reset_model(&s);
        let after = run("func_80038950", render::func_80038950, &s)?;
        same_memory(&after, &want)?;
    }
}

/// The fog flags word is re-read after the fog commands: the list there
/// overwrites it (aliasing that only this placement reaches).
#[test]
fn func_80038950_rereads_flags() {
    for (first, second) in [(0u32, 0x20u32), (0x0, 0x0), (0x20, 0x00)] {
        let mut s = state(0x3895);
        wr(&mut s, FOGFLAGS, first);
        wh(&mut s, 0x800A_3D4C, 3);
        wh(&mut s, 0x800A_3D50, 900);
        // The head so that the second word of the colour command (the
        // ninth, after seven fixed ones and the fog) lands on the flags.
        let head = FOGFLAGS - 8 * 8 - 4;
        wr(&mut s, DLP, head);
        // The colour word becomes `second`'s bits: colour halfwords chosen
        // so rgba = second.
        for (k, c) in [(second >> 24) as u16, ((second >> 16) & 0xFF) as u16, ((second >> 8) & 0xFF) as u16, (second & 0xFF) as u16].iter().enumerate() {
            wh(&mut s, 0x800A_3D44 + 2 * k as u32, *c);
        }
        s.ctx.gpr[A0] = sext(DLP);
        let want = reset_model(&s);
        let after = compare("func_80038950", render::func_80038950, &s).unwrap_or_else(|d| panic!("{d}"));
        assert!(after.rdram.as_words() == want.rdram.as_words());
        assert_eq!(word(&after, FOGFLAGS), second);
    }
}

// ---- func_8003AE64: advancing a spline walker ----

const SPLINE: u32 = 0x8031_0000;
const POINTS: u32 = 0x8031_1000;
const W: u32 = 0x8031_4000;
const OUT: u32 = 0x8031_5000;
const N: u32 = 12;

fn pt(i: u32) -> u32 {
    POINTS + i * 0x54
}

#[derive(Clone, Debug)]
struct Point {
    succ: Vec<u16>,
    pred: Vec<u16>,
    floats: [f32; 12],
}

#[derive(Clone, Debug)]
struct Walk {
    kind: i16,
    points: Vec<Point>,
    speed: f32,
    t: f32,
    dt: f64,
    idx: [u32; 4],
    ends: (u32, u32),
    choice: u32,
    bits: u32,
}

fn walk() -> BoxedStrategy<Walk> {
    let point = (
        prop::collection::vec(0u16..N as u16, 0..=2),
        prop::collection::vec(0u16..N as u16, 0..=3),
        prop::array::uniform12(-100.0f32..100.0),
    )
        .prop_map(|(succ, pred, floats)| Point { succ, pred, floats });
    let t = prop_oneof![
        4 => -2.5f32..3.5,
        1 => Just(0.0f32),
        1 => Just(-0.0f32),
        1 => Just(1.0f32),
        1 => prop_oneof![Just(f32::from_bits(0x3F80_0001)), Just(f32::from_bits(0x3F7F_FFFF)), Just(-f32::from_bits(1)), Just(f32::from_bits(1))],
        // A step lands exactly on 1.0 or 0.0.
        1 => prop_oneof![Just(-2.0f32), Just(-1.0f32), Just(2.0f32), Just(3.0f32)],
    ];
    let dt = prop_oneof![
        3 => 0.0f64..0.05,
        1 => Just(0.0f64),
        1 => Just(-0.0f64),
        1 => (1.0f64..2.0, -30i32..-4).prop_map(|(m, e)| m * 2f64.powi(e)),
    ];
    let speed = prop_oneof![4 => scalefree().prop_map(|x| x.clamp(-300.0, 300.0)), 1 => -40.0f32..40.0];
    (
        (prop_oneof![Just(0i16), Just(1i16), any::<i16>()], prop::collection::vec(point, N as usize)),
        (speed, t, dt),
        (prop::array::uniform4(0u32..N), (prop_oneof![Just(0u32), any::<u32>()], prop_oneof![Just(0u32), any::<u32>()])),
        // A negative choice indexes before the successor list (outside
        // func_8003ABA0's domain).
        (prop_oneof![0u32..4, 0u32..=i32::MAX as u32], prop_oneof![0u32..8, any::<u32>()]),
    )
        .prop_map(|((kind, points), (speed, t, dt), (idx, ends), (choice, bits))| Walk { kind, points, speed, t, dt, idx, ends, choice, bits })
        .boxed()
}

fn walk_state(seed: u64, wk: &Walk) -> State {
    let mut s = state(seed);
    s.randomise_memory(seed ^ 0xAE64, SPLINE, 0x6000);
    wh(&mut s, SPLINE, wk.kind as u16);
    wr(&mut s, SPLINE + 4, N);
    wr(&mut s, SPLINE + 0xC, POINTS);
    for (i, p) in wk.points.iter().enumerate() {
        let a = pt(i as u32);
        wh(&mut s, a, p.succ.len() as u16);
        wh(&mut s, a + 2, p.pred.len() as u16);
        for (k, &v) in p.succ.iter().enumerate() {
            wh(&mut s, a + 4 + 2 * k as u32, v);
        }
        for (k, &v) in p.pred.iter().enumerate() {
            wh(&mut s, a + 8 + 2 * k as u32, v);
        }
        for (k, &x) in p.floats.iter().enumerate() {
            wf(&mut s, a + 0x10 + 4 * k as u32, x);
        }
    }
    wr(&mut s, W, SPLINE);
    wf(&mut s, W + 4, wk.speed);
    wf(&mut s, W + 8, wk.t);
    for (k, &i) in wk.idx.iter().enumerate() {
        wr(&mut s, W + 0x10 + 4 * k as u32, i);
    }
    wr(&mut s, W + 0x20, wk.ends.0);
    wr(&mut s, W + 0x24, wk.ends.1);
    wr(&mut s, W + 0x28, wk.choice);
    wr(&mut s, W + 0x2C, wk.bits);
    s.rdram.mem().write_f64(FRAME_TIME, wk.dt);
    (s.ctx.gpr[A0], s.ctx.gpr[A1]) = (sext(W), sext(OUT));
    s
}

fn walk_model(s: &State) -> Option<State> {
    let mut w = s.clone();
    let fr = SP_AT - 0x40;
    let wa = s.ctx.gpr[A0] as u32;
    let out = s.ctx.gpr[A1] as u32;
    save_fpr(&mut w, s, fr + 0x30, 24);
    wr(&mut w, fr + 0x3C, s.ctx.gpr[RA] as u32);
    wr(&mut w, fr + 0x38, s.ctx.gpr[S0] as u32);
    save_fpr(&mut w, s, fr + 0x28, 22);
    save_fpr(&mut w, s, fr + 0x20, 20);
    wr(&mut w, SP_AT + 4, out);
    // The registers the port holds at its calls.
    w.ctx.gpr[S0] = s.ctx.gpr[A0];
    w.ctx.fpr[24].set_u32l(0);
    w.ctx.fpr[22].set_fl(1.0);
    let speed = rf(&w, wa + 4);
    let advance = (0.0 < speed && word(&w, wa + 0x20) == 0) || (speed < 0.0 && word(&w, wa + 0x24) == 0);
    if advance {
        let dt = s.rdram.as_words();
        let i = ((FRAME_TIME - 0x8000_0000) / 4) as usize;
        let k = f64::from_bits((u64::from(dt[i]) << 32) | u64::from(dt[i + 1]));
        if k.is_nan() {
            return None;
        }
        let p = f64::from(speed) * k;
        if p.is_nan() {
            return None;
        }
        let d = p as f32;
        let t = add(rf(&w, wa + 8), d)?;
        wf(&mut w, wa + 8, t);
        if d < 0.0 {
            wr(&mut w, wa + 0x20, 0);
        } else if 0.0 < d {
            wr(&mut w, wa + 0x24, 0);
        }
    }
    let mut t = rf(&w, wa + 8);
    if 1.0 <= t && word(&w, wa + 0x20) == 0 {
        loop {
            wf(&mut w, wa + 8, sub(t, 1.0)?);
            w.ctx.fpr[20].set_fl(t);
            let sp = word(&w, wa);
            call_c(&mut w, 0x40, &[(A0, sext(sp)), (A1, 1), (A2, sext(wa))], imports::func_8003ABA0);
            t = rf(&w, wa + 8);
            if !(1.0 <= t) || word(&w, wa + 0x20) != 0 {
                break;
            }
        }
    }
    if t < 0.0 && word(&w, wa + 0x24) == 0 {
        loop {
            wf(&mut w, wa + 8, add(t, 1.0)?);
            w.ctx.fpr[20].set_fl(t);
            let sp = word(&w, wa);
            call_c(&mut w, 0x40, &[(A0, sext(sp)), (A1, 2), (A2, sext(wa))], imports::func_8003ABA0);
            t = rf(&w, wa + 8);
            if !(t < 0.0) || word(&w, wa + 0x24) != 0 {
                break;
            }
        }
    }
    if t < 0.0 {
        wf(&mut w, wa + 8, 0.0);
        t = 0.0;
    }
    if 1.0 < t {
        wf(&mut w, wa + 8, 1.0);
        t = 1.0;
    }
    ok(t)?;
    w.ctx.fpr[20].set_fl(t);
    wr(&mut w, fr + 0x10, out);
    let sp = word(&w, wa);
    call_c(&mut w, 0x40, &[(A0, sext(sp)), (A1, 0xB), (A2, sext(t.to_bits())), (A3, sext(wa + 0x10))], imports::func_8003A5D0);
    call_c(&mut w, 0x40, &[(A0, sext(out + 0xC))], imports::func_800153C0);
    let len = w.ctx.fpr[0].u32l();
    wr(&mut w, wa + 0xC, len);
    Some(w)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(768))]

    /// Random splines (0-2 successors, 0-3 predecessors, any nonnegative
    /// choice, any path bits), speeds over many binades of either sign, positions
    /// around [0, 1] with the boundaries and their neighbours, frame times
    /// including both zeros, and the end flags set or clear.
    #[test]
    fn func_8003AE64(seed: u64, wk in walk()) {
        let s = walk_state(seed, &wk);
        let want = walk_model(&s);
        prop_assume!(want.is_some());
        let after = run("func_8003AE64", spline::func_8003AE64, &s)?;
        same_memory(&after, &want.unwrap())?;
    }
}

/// `t + f32(s * dt)` against the fused / unrounded forms: inputs where the
/// product's narrowing to f32 changes the sum, found at test time.
#[test]
fn func_8003AE64_narrowed_product() {
    let mut found = 0;
    let mut rng = difftest::Rng::new(0xAE64);
    while found < 24 {
        let t = (rng.next_u32() as f32 / u32::MAX as f32) * 0.9;
        let speed = 1.0 + (rng.next_u32() >> 8) as f32 / (1u32 << 24) as f32 * 200.0;
        let dt = (rng.next_u64() >> 11) as f64 / (1u64 << 53) as f64 * 0.004;
        let p = f64::from(speed) * dt;
        let narrowed = t + p as f32;
        let wide = (f64::from(t) + p) as f32;
        if narrowed == wide || !(narrowed < 1.0) || !(wide < 1.0) {
            continue;
        }
        found += 1;
        let pts: Vec<Point> = (0..N).map(|i| Point { succ: vec![((i + 1) % N) as u16], pred: vec![((i + N - 1) % N) as u16], floats: [1.0; 12] }).collect();
        let wk = Walk { kind: 0, points: pts, speed, t, dt, idx: [0, 1, 2, 3], ends: (0, 0), choice: 0, bits: 0 };
        let s = walk_state(found as u64, &wk);
        let want = walk_model(&s).unwrap();
        assert_eq!(rf(&want, W + 8), narrowed);
        let after = compare("func_8003AE64", spline::func_8003AE64, &s).unwrap_or_else(|d| panic!("{d}"));
        assert!(after.rdram.as_words() == want.rdram.as_words());
    }
}

/// Whole positions with no advance on a ring (no ends): the steps land
/// exactly on 1.0 (forward: `1 <= t` continues) and 0.0 (backward: `t <
/// 0` stops).
#[test]
fn func_8003AE64_whole_steps() {
    for t in [-3.0f32, -2.0, -1.0, 2.0, 3.0, 4.0] {
        let pts: Vec<Point> = (0..N).map(|i| Point { succ: vec![((i + 1) % N) as u16], pred: vec![((i + N - 1) % N) as u16], floats: [0.5; 12] }).collect();
        let wk = Walk { kind: 0, points: pts, speed: 0.0, t, dt: 0.0, idx: [0, 1, 2, 3], ends: (0, 0), choice: 0, bits: 0 };
        let s = walk_state(t.to_bits() as u64, &wk);
        let want = walk_model(&s).unwrap();
        let after = compare("func_8003AE64", spline::func_8003AE64, &s).unwrap_or_else(|d| panic!("{d}"));
        assert!(after.rdram.as_words() == want.rdram.as_words(), "t = {t}");
        // Every whole step is taken, including the one from exactly 1.0
        // (forward) and none from exactly 0.0 (backward): the current point
        // moved by t.
        let first = word(&after, W + 0x10) as i32;
        assert_eq!(first, (t as i32).rem_euclid(N as i32), "t = {t}");
    }
}
