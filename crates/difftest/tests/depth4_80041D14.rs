//! A view's camera in the cockpit (func_80041D14) and a menu's camera at a
//! place or on its way (func_800511B0), game::misc. Recompiled C
//! vs Rust with the callees as C. The models replay the callees' C on a copy
//! of the state in the same order with the same arguments (and the s
//! registers the port holds), adding the functions' own loads and stores;
//! whole RDRAM (and the registers `compare` checks) is compared.

// Tests are named after the functions (func_80041D14), capitals included.
#![allow(non_snake_case)]

use difftest::rom::baserom;
use difftest::{compare, hw, State};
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

fn sext(v: u32) -> u64 {
    v as i32 as i64 as u64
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
    s
}

/// The game's data segment (`0x80098000..0x800AE8B0`) as the ROM image has
/// it: the callees read constants and tables from there.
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

fn row(s: &State, a: u32) -> [f32; 3] {
    [rf(s, a), rf(s, a + 4), rf(s, a + 8)]
}

fn put3(s: &mut State, a: u32, v: [f32; 3]) {
    for (k, x) in v.into_iter().enumerate() {
        wf(s, a + 4 * k as u32, x);
    }
}

fn bits(x: f32) -> u64 {
    sext(x.to_bits())
}

const SEEDED: u32 = 0x800A_6770;
const RSTATE: u32 = 0x8012_0C30;

fn random(w: &mut State, frame: u32) -> f32 {
    call_c(w, frame, &[], imports::func_80082BE0);
    w.ctx.gpr[V0] as u32 as i32 as f32 / 2_147_483_648.0
}

/// The random number generator's state from which the `n`th number is `v`.
fn state_before(v: u32, n: u32) -> u32 {
    const BY: u32 = 0x41C6_4E6D;
    let inverse = (0..5).fold(BY, |x, _| x.wrapping_mul(2u32.wrapping_sub(BY.wrapping_mul(x))));
    (0..n).fold(v, |x, _| x.wrapping_sub(0x3039).wrapping_mul(inverse))
}

// ---- func_80041D14: the cockpit's camera ----

const VIEW: u32 = 0x8036_0000;
const POD: u32 = 0x8036_1000;
const INFO: u32 = 0x8036_4000;
const KIND: u32 = 0x8036_4100;
const K: [u32; 2] = [0x800A_AC5C, 0x800A_AC60];

fn cockpit_model(s: &State) -> State {
    let fr = SP_AT - 0xA0;
    let at = |off: u32| sext(fr + off);
    let o = s.ctx.gpr[A0] as u32;
    let p = word(s, o + 0xF4);
    let mut w = s.clone();
    saves(&mut w, s, 0xA0, &[(0x24, RA), (0x20, S1), (0x1C, S0)]);
    if p == 0 {
        return w;
    }
    (w.ctx.gpr[S0], w.ctx.gpr[S1]) = (sext(p), sext(o));
    let muladd = |w: &mut State, to: u64, k: f32, q: u32| {
        // From M's position.
        call_c(w, 0xA0, &[(A0, to), (A1, at(0x80)), (A2, bits(k)), (A3, at(q))], imports::func_800155EC)
    };
    let inside = word(s, o + 0x7C) == 5;
    wf(&mut w, o + 0x2B0, if inside { 120.0 } else { 100.0 });
    let level = word(s, p + 0x60) & 0x600_0000 != 0;
    wr(&mut w, fr + 0x98, u32::from(level));
    call_c(&mut w, 0xA0, &[(A0, at(0x50)), (A1, sext(p + 0x20))], imports::func_800156DC);
    let mut z = rf(&w, fr + 0x88) + rf(s, p + 0x250);
    let kind = word(s, word(s, word(s, p + 0x1E70) + 0x18));
    let mut h = (rf(s, p + 0xA8) - 3.0) * 0.5;
    if !inside {
        h *= rf(s, K[0]);
        if kind == 14 {
            h *= rf(s, K[1]);
        }
    }
    if kind != 14 && !level {
        z += h * rf(s, p + 0x48);
    }
    wf(&mut w, fr + 0x88, z);
    if kind == 14 {
        muladd(&mut w, at(0x80), h, 0x70);
    }
    if kind == 10 {
        muladd(&mut w, at(0x80), 3.0, 0x60);
    }
    if word(s, p + 0x64) & 0x1_8000 != 0 {
        call_c(&mut w, 0xA0, &[(A0, sext(p + 0x490)), (A1, at(0x38))], imports::func_80016F0C);
        let turn = word(&w, fr + 0x4C);
        wr(&mut w, fr + 0x14, fr + 0x50);
        wr(&mut w, fr + 0x10, 0);
        call_c(&mut w, 0xA0, &[(A0, at(0x50)), (A1, sext(turn)), (A2, 0), (A3, bits(1.0))], imports::func_80017824);
    }
    wr(&mut w, fr + 0x30, o + 0x20);
    for to in [o + 0x20, o + 0x108] {
        call_c(&mut w, 0xA0, &[(A0, sext(to)), (A1, at(0x50))], imports::func_800156DC);
    }
    let back = word(s, p + 0x60) & 1 << 20 != 0;
    muladd(&mut w, sext(o + 0x138), if back { -1.0 } else { 1.0 }, 0x60);
    if back {
        for r in [o + 0x30, o + 0x20] {
            call_c(&mut w, 0xA0, &[(A0, sext(r)), (A1, bits(-1.0)), (A2, sext(r))], imports::func_800155C0);
        }
    }
    w
}

#[derive(Clone, Debug)]
struct Cockpit {
    seed: u64,
    pod: bool,
    state: u32,
    kind: u32,
    flags: [u32; 2],
    /// The pod's matrix, its rise and height, the second matrix.
    floats: Vec<f32>,
    k: Option<[f32; 2]>,
}

fn cockpit() -> BoxedStrategy<Cockpit> {
    let x = prop_oneof![5 => -60.0f32..60.0, 1 => (-2i32..=2).prop_map(|n| n as f32)];
    let few = |mask: u32| prop_oneof![2 => any::<u32>().prop_map(move |v| v & !mask), 2 => any::<u32>()];
    (
        (any::<u64>(), prop::bool::weighted(0.97), prop_oneof![2 => Just(5u32), 3 => 0u32..9, 1 => any::<u32>()]),
        prop_oneof![2 => 0u32..23, 1 => Just(10u32), 2 => Just(14u32)],
        (few(0x600_0000), few(0x1_8000)).prop_map(|(a, b)| [a, b]),
        prop::collection::vec(x, 34),
        prop_oneof![2 => Just(None), 1 => prop::array::uniform2(-3.0f32..3.0).prop_map(Some)],
    )
        .prop_map(|((seed, pod, state), kind, flags, floats, k)| Cockpit { seed, pod, state, kind, flags, floats, k })
        .boxed()
}

fn put_cockpit(c: &Cockpit) -> State {
    let mut s = state(c.seed);
    s.randomise_memory(c.seed ^ 0x1D14, VIEW, 0x400);
    s.randomise_memory(c.seed ^ 0x1D15, SP_AT - 0x300, 0x400);
    for k in 0..16 {
        wf(&mut s, POD + 0x20 + 4 * k, c.floats[k as usize]);
        wf(&mut s, POD + 0x490 + 4 * k, c.floats[18 + k as usize]);
    }
    wf(&mut s, POD + 0x250, c.floats[16]);
    wf(&mut s, POD + 0xA8, c.floats[17]);
    for (a, v) in [(POD + 0x60, c.flags[0]), (POD + 0x64, c.flags[1]), (POD + 0x1E70, INFO), (INFO + 0x18, KIND), (KIND, c.kind), (VIEW + 0x7C, c.state), (VIEW + 0xF4, if c.pod { POD } else { 0 })] {
        wr(&mut s, a, v);
    }
    if let Some(k) = c.k {
        wf(&mut s, K[0], k[0]);
        wf(&mut s, K[1], k[1]);
    }
    s.ctx.gpr[A0] = sext(VIEW);
    s
}

fn cockpit_check(c: &Cockpit) -> Result<State, TestCaseError> {
    let s = put_cockpit(c);
    let after = run("func_80041D14", misc::func_80041D14, &s)?;
    same_memory(&after, &cockpit_model(&s))?;
    Ok(after)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(768))]

    /// Every kind of pod and view state, level or not, turned or not,
    /// looking back or not; no pod.
    #[test]
    fn func_80041D14(c in cockpit()) {
        cockpit_check(&c)?;
    }
}

/// Where the camera is and looks, with the pod's matrix the identity (its
/// rows named by where they point).
#[test]
fn func_80041D14_places() {
    let mut floats = vec![0.0f32; 34];
    for k in 0..4 {
        floats[5 * k] = 1.0;
        floats[18 + 5 * k] = 1.0;
    }
    (floats[12], floats[13], floats[14]) = (100.0, 200.0, 300.0);
    (floats[16], floats[17]) = (10.0, 7.0);
    // h = 2, by 3 but in state 5, and by 5 for the kind 14.
    for (state, kind, flags, eye, look, fov) in [
        (1u32, 3u32, 0u32, [100.0f32, 200.0, 316.0], [100.0f32, 201.0, 316.0], 100.0f32),
        (5, 3, 0, [100.0, 200.0, 312.0], [100.0, 201.0, 312.0], 120.0),
        (1, 3, 1 << 25, [100.0, 200.0, 310.0], [100.0, 201.0, 310.0], 100.0),
        (1, 3, 1 << 26, [100.0, 200.0, 310.0], [100.0, 201.0, 310.0], 100.0),
        (1, 14, 1 << 26, [100.0, 200.0, 340.0], [100.0, 201.0, 340.0], 100.0),
        (5, 14, 0, [100.0, 200.0, 312.0], [100.0, 201.0, 312.0], 120.0),
        (1, 10, 0, [100.0, 203.0, 316.0], [100.0, 204.0, 316.0], 100.0),
        (1, 10, 1 << 25, [100.0, 203.0, 310.0], [100.0, 204.0, 310.0], 100.0),
        (1, 3, 1 << 20, [100.0, 200.0, 316.0], [100.0, 199.0, 316.0], 100.0),
    ] {
        let c = Cockpit { seed: 2, pod: true, state, kind, flags: [flags, 0], floats: floats.clone(), k: Some([3.0, 5.0]) };
        let after = cockpit_check(&c).unwrap();
        assert_eq!((row(&after, VIEW + 0x50), row(&after, VIEW + 0x138), rf(&after, VIEW + 0x2B0)), (eye, look, fov), "{state} {kind} {flags:#x}");
        let turned = if flags == 1 << 20 { -1.0 } else { 1.0 };
        assert_eq!((rf(&after, VIEW + 0x20), rf(&after, VIEW + 0x34), rf(&after, VIEW + 0x48)), (turned, turned, 1.0));
        assert_eq!((rf(&after, VIEW + 0x108), rf(&after, VIEW + 0x11C)), (1.0, 1.0));
    }
}

// ---- func_800511B0: a menu's camera at a place or on its way ----

const MENU: u32 = 0x8036_5000;
const CAMERA: u32 = 0x8011_8E10;
const TARGET: u32 = 0x8011_8ED0;
const PLACES: u32 = 0x800A_4C00;
const CENTRE: u32 = 0x800A_5148;
const STILL: u32 = 0x800A_2198;
const LOW: u32 = 0x800A_B364;

fn way_model(s: &State) -> State {
    let fr = SP_AT - 0x40;
    let mut w = s.clone();
    saves(&mut w, s, 0x40, &[(0x1C, RA), (0x40, A0)]);
    let place = word(s, s.ctx.gpr[A0] as u32 + 0x34);
    let copy = |w: &mut State, to: u32, from: u32| call_c(w, 0x40, &[(A0, sext(to)), (A1, sext(from))], imports::func_80015288);
    if s.ctx.gpr[A1] == 0 {
        let r = PLACES + 32 * place;
        copy(&mut w, TARGET, r + 0xC);
        copy(&mut w, CAMERA, r);
    } else {
        let (t, c) = (sext(TARGET), sext(CAMERA));
        if word(s, STILL) != u32::MAX {
            call_c(&mut w, 0x40, &[(A0, sext(fr + 0x28)), (A1, t), (A2, c)], imports::func_8001535C);
            call_c(&mut w, 0x40, &[(A0, t), (A1, t), (A2, bits(10.0)), (A3, sext(fr + 0x28))], imports::func_800155EC);
        }
        wr(&mut w, fr + 0x10, TARGET);
        call_c(&mut w, 0x40, &[(A0, c), (A1, 0x3EAA_A64C), (A2, c), (A3, 0x3F2A_ACDA)], imports::func_80015630);
        if place == 1 {
            copy(&mut w, CAMERA, CENTRE);
            call_c(&mut w, 0x40, &[], imports::func_80051934);
            let sign = w.ctx.fpr[0].fl();
            wf(&mut w, fr + 0x20, sign);
            let r = random(&mut w, 0x40);
            let x = rf(&w, CAMERA) + (180.0 + 10.0 * r) * sign;
            wf(&mut w, CAMERA, x);
            let r = random(&mut w, 0x40);
            let y = rf(&w, CAMERA + 4) + (rf(&w, LOW) + 125.0 * r);
            wf(&mut w, CAMERA + 4, y);
            let r = random(&mut w, 0x40);
            wf(&mut w, CAMERA + 8, r * 30.0 + 40.0);
            copy(&mut w, TARGET, CENTRE);
            call_c(&mut w, 0x40, &[(A0, sext(fr + 0x34)), (A1, t), (A2, c)], imports::func_8001535C);
            call_c(&mut w, 0x40, &[(A0, t), (A1, t), (A2, sext(fr + 0x34))], imports::func_80015328);
        }
    }
    w.rdram.mem().write_u16(0x800A_4BC0, 1);
    wr(&mut w, 0x800A_4BD0, 1);
    w
}

#[derive(Clone, Debug)]
struct Way {
    seed: u64,
    place: u32,
    moving: u64,
    still: u32,
    floats: [f32; 12],
    own: bool,
    random: (bool, u32),
}

fn way_check(c: &Way) -> Result<State, TestCaseError> {
    let mut s = state(c.seed);
    s.randomise_memory(c.seed ^ 0x11B0, 0x8011_8D60, 0x200);
    s.randomise_memory(c.seed ^ 0x11B1, MENU, 0x40);
    s.randomise_memory(c.seed ^ 0x11B2, 0x800A_4BC0, 0x14);
    put3(&mut s, CAMERA, [c.floats[0], c.floats[1], c.floats[2]]);
    put3(&mut s, TARGET, [c.floats[3], c.floats[4], c.floats[5]]);
    if c.own {
        put3(&mut s, CENTRE, [c.floats[6], c.floats[7], c.floats[8]]);
        wf(&mut s, LOW, c.floats[9]);
        // The places' records (the ROM's elsewhere).
        for k in 0..6 * 8 {
            wf(&mut s, PLACES + 4 * k, c.floats[k as usize % 12] + k as f32);
        }
    }
    wr(&mut s, MENU + 0x34, c.place);
    wr(&mut s, STILL, c.still);
    s.rdram.mem().write_u8(SEEDED, u8::from(c.random.0));
    wr(&mut s, RSTATE, c.random.1);
    (s.ctx.gpr[A0], s.ctx.gpr[A1]) = (sext(MENU), c.moving);
    let _count = hw::install_count(vec![c.random.1 ^ 0x77]);
    let want = way_model(&s);
    let after = run("func_800511B0", misc::func_800511B0, &s)?;
    same_memory(&after, &want)?;
    Ok(after)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(768))]

    /// At a place or on the way to it, still or not, with the ROM's table or
    /// another.
    #[test]
    fn func_800511B0(seed: u64, place in prop_oneof![1 => 0u32..6, 1 => Just(1u32)], moving in prop_oneof![1 => Just(0u64), 2 => Just(1u64), 1 => Just(1u64 << 32), 1 => any::<u64>()],
                     still in prop_oneof![Just(u32::MAX), Just(0u32), any::<u32>()], floats in prop::array::uniform12(-500.0f32..500.0), own: bool, random: (bool, u32)) {
        way_check(&Way { seed, place, moving, still, floats, own, random })?;
    }
}

/// The random spot, with the "random sign" -1, 1 and 3.0 (which the highest
/// random numbers give).
#[test]
fn func_800511B0_signs() {
    let mut floats = [0.0f32; 12];
    (floats[6], floats[7], floats[8]) = (1000.0, 2000.0, 70.0);
    for (v, sign) in [(5u32, -1.0f32), (0x5000_0000, 1.0), (0x7FFF_FF00, 1.0), (0x7FFF_FFC0, 3.0), (0x7FFF_FFFF, 3.0)] {
        let after = way_check(&Way { seed: 8, place: 1, moving: 1, still: 0, floats, own: true, random: (true, state_before(v, 1)) }).unwrap();
        let ([x, y, z], [tx, ty, tz]) = (row(&after, CAMERA), row(&after, TARGET));
        assert!((180.0..=190.0).contains(&((x - 1000.0) / sign)), "{x}");
        assert!((40.0..=70.0).contains(&z) && (2000.0..=2125.0).contains(&y), "{y} {z}");
        assert!((x + tx - 2000.0).abs() < 1e-3 && (y + ty - 4000.0).abs() < 1e-3 && (z + tz - 140.0).abs() < 1e-3);
    }
}

/// All the numbers that give the sign 3.0, from a few centres: the products
/// `3 (180 + 10 r)` are rounded before they are added.
#[test]
fn func_800511B0_threes() {
    for v in 0x7FFF_FFC0..=0x7FFF_FFFFu32 {
        for x in [0.1f32, -333.3, 777.7] {
            let mut floats = [1.0f32; 12];
            floats[6] = x;
            way_check(&Way { seed: 6, place: 1, moving: 1, still: 0, floats, own: true, random: (true, state_before(v, 1)) }).unwrap();
        }
    }
}
