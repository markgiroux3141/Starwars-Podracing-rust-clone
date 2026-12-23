//! A pose at one point turned to another (func_80082624), the nearest point
//! of a mesh's triangle (func_80083EFC) and a camera's defaults
//! (func_800863C8), game::misc. Recompiled C vs Rust with the callees as C.
//! The models replay the callees' C on a copy of the state in the same
//! order with the same arguments (and the s registers the port holds),
//! adding the functions' own loads and stores; whole RDRAM (and the
//! registers `compare` checks) is compared.

// Tests are named after the functions (func_80082624), capitals included.
#![allow(non_snake_case)]

use difftest::rom::baserom;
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

// ---- func_80082624: a pose turned to a point ----

const FROM: u32 = 0x8030_0000;
const TO: u32 = 0x8030_0020;
const POSE: u32 = 0x8030_0040;
const MATRIX: u32 = 0x8030_0080;
/// The shortest way (a float) and the bounds of a level y (doubles).
const SHORT: u32 = 0x800A_DCD8;
const LEVEL: [u32; 2] = [0x800A_DCE0, 0x800A_DCE8];

fn double(s: &State, a: u32) -> f64 {
    f64::from_bits(u64::from(word(s, a)) << 32 | u64::from(word(s, a + 4)))
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Heading {
    /// Too short: no angles.
    None,
    Level,
    Turned,
}

fn pose_model(s: &State) -> (State, Heading) {
    let fr = SP_AT - 0x50;
    let mut w = s.clone();
    saves(&mut w, s, 0x50, &[(0x1C, RA), (0x18, S1), (0x14, S0), (0x58, A2)]);
    let [from, to, mat, out] = [A0, A1, A2, A3].map(|r| s.ctx.gpr[r] as u32);
    (w.ctx.gpr[S0], w.ctx.gpr[S1]) = (sext(from), sext(out));
    let p = row(s, from);
    put3(&mut w, out, p);
    let q = row(s, to);
    put3(&mut w, fr + 0x40, [q[0] - p[0], q[1] - p[1], q[2] - p[2]]);
    let d = sext(fr + 0x40);
    call_c(&mut w, 0x50, &[(A0, d)], imports::func_800153C0);
    let l = w.ctx.fpr[0].fl();
    if !(rf(s, SHORT) < l) {
        let v = [0, 4, 8].map(|k| sext(word(&w, from + k)));
        call_c(&mut w, 0x50, &[(A0, sext(mat)), (A1, v[0]), (A2, v[1]), (A3, v[2])], imports::func_80017580);
        return (w, Heading::None);
    }
    call_c(&mut w, 0x50, &[(A0, d), (A1, bits(1.0 / l)), (A2, d)], imports::func_800155C0);
    let [x, y, z] = row(&w, fr + 0x40);
    w.ctx.fpr[12].set_fl(z);
    call_c(&mut w, 0x50, &[], imports::func_80014D4C);
    let pitch = w.ctx.fpr[0].fl();
    wf(&mut w, out + 0x10, pitch);
    wr(&mut w, out + 0x14, word(s, SP_AT + 0x10));
    let (high, low) = (double(s, LEVEL[0]), double(s, LEVEL[1]));
    let level = low < f64::from(y) && f64::from(y) < high;
    let heading = if level {
        if f64::from(x) < low {
            90.0
        } else if f64::from(x) > high {
            -90.0
        } else {
            0.0
        }
    } else {
        w.ctx.fpr[12].set_fl(-x);
        w.ctx.fpr[14].set_fl(y);
        call_c(&mut w, 0x50, &[], imports::func_80014F54);
        w.ctx.fpr[0].fl()
    };
    wf(&mut w, out + 0xC, heading);
    call_c(&mut w, 0x50, &[(A0, sext(mat)), (A1, sext(out))], imports::func_800174B8);
    (w, if level { Heading::Level } else { Heading::Turned })
}

fn pose_check(seed: u64, from: [f32; 3], way: [f32; 3], roll: f32, k: Option<(f32, f64, f64)>) -> Result<(State, Heading), TestCaseError> {
    let mut s = state(seed);
    s.randomise_memory(seed ^ 0x2624, FROM, 0x100);
    s.randomise_memory(seed ^ 0x2625, SP_AT - 0x200, 0x240);
    put3(&mut s, FROM, from);
    put3(&mut s, TO, [from[0] + way[0], from[1] + way[1], from[2] + way[2]]);
    wf(&mut s, SP_AT + 0x10, roll);
    if let Some((short, high, low)) = k {
        wf(&mut s, SHORT, short);
        s.rdram.mem().write_f64(LEVEL[0], high);
        s.rdram.mem().write_f64(LEVEL[1], low);
    }
    (s.ctx.gpr[A0], s.ctx.gpr[A1], s.ctx.gpr[A2], s.ctx.gpr[A3]) = (sext(FROM), sext(TO), sext(MATRIX), sext(POSE));
    let (want, heading) = pose_model(&s);
    let after = run("func_80082624", misc::func_80082624, &s)?;
    same_memory(&after, &want)?;
    Ok((after, heading))
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1024))]

    /// Any way, short ones, ways along the axes; the ROM's limits or wider
    /// ones.
    #[test]
    fn func_80082624(seed: u64, from in prop::array::uniform3(-500.0f32..500.0), way in prop::array::uniform3(prop_oneof![3 => -100.0f32..100.0, 1 => Just(0.0f32), 1 => -1.0e-4f32..1.0e-4]), origin in prop::bool::weighted(0.3),
                     roll in -180.0f32..180.0, k in prop_oneof![2 => Just(None), 1 => (0.0f32..50.0, 0.0f64..0.5, -0.5f64..0.0).prop_map(Some)]) {
        pose_check(seed, if origin { [0.0; 3] } else { from }, way, roll, k)?;
    }
}

/// The headings by hand: along each axis, and at the limits (a unit way's
/// parts of 0.5 aren't less than 0.5).
#[test]
fn func_80082624_headings() {
    let k = Some((2.0f32, 0.5f64, -0.5f64));
    for (way, heading, pitch, seen) in [
        ([0.0f32, 5.0f32, 0.0f32], 0.0f32, 0.0f32, Heading::Turned),
        ([5.0, 0.0, 0.0], -90.0, 0.0, Heading::Level),
        ([-5.0, 0.0, 0.0], 90.0, 0.0, Heading::Level),
        ([0.0, 0.0, 5.0], 0.0, 90.0, Heading::Level),
        ([0.0, 0.0, -5.0], 0.0, -90.0, Heading::Level),
        ([0.0, 0.0, 2.0f32.next_up()], 0.0, 90.0, Heading::Level),
    ] {
        let (after, h) = pose_check(3, [0.0; 3], way, 12.0, k).unwrap();
        assert_eq!(h, seen, "{way:?}");
        assert_eq!([0xC, 0x10, 0x14].map(|off| rf(&after, POSE + off)), [heading, pitch, 12.0], "{way:?}");
    }
    // Exactly 2 is still too short.
    assert_eq!(pose_check(3, [0.0; 3], [0.0, 0.0, 2.0], 1.0, k).unwrap().1, Heading::None);
    // Way (3, 4) and its mirror images: 0.6 and 0.8 after the scaling; the
    // bounds set to exactly those.
    let unit = |x: f32| x * (1.0f32 / 5.0);
    for (way, high, low, seen, heading) in [
        ([4.0f32, 3.0f32, 0.0f32], f64::from(unit(3.0)), -1.0f64, Heading::Turned, None),
        ([4.0, 3.0, 0.0], f64::from(unit(3.0)).next_up(), -1.0, Heading::Level, Some(-90.0f32)),
        ([4.0, -3.0, 0.0], 1.0, f64::from(unit(-3.0)), Heading::Turned, None),
        ([-4.0, -3.0, 0.0], 1.0, f64::from(unit(-3.0)).next_down(), Heading::Level, Some(90.0)),
        ([3.0, 0.0, 4.0], f64::from(unit(3.0)), -1.0, Heading::Level, Some(0.0)),
        ([3.0, 0.0, 4.0], f64::from(unit(3.0)).next_down(), -1.0, Heading::Level, Some(-90.0)),
        ([-3.0, 0.0, 4.0], 1.0, f64::from(unit(-3.0)), Heading::Level, Some(0.0)),
        ([-3.0, 0.0, 4.0], 1.0, f64::from(unit(-3.0)).next_up(), Heading::Level, Some(90.0)),
    ] {
        let (after, h) = pose_check(4, [0.0; 3], way, 0.0, Some((0.5, high, low))).unwrap();
        assert_eq!(h, seen, "{way:?} {high} {low}");
        if let Some(x) = heading {
            assert_eq!(rf(&after, POSE + 0xC), x, "{way:?} {high} {low}");
        }
    }
}

// ---- func_80083EFC: the nearest point of a mesh's triangle ----

const CORNERS: [u32; 3] = [0x8030_1000, 0x8030_1008, 0x8030_1010];
const BEST: u32 = 0x8030_1020;
const POINT: u32 = 0x8030_1030;
const NEAR: u32 = 0x8030_1040;
const NORMAL: u32 = 0x8030_1050;
const KEPT: u32 = 0x8030_1100;
/// How many nodes the way has (-1: none kept), the list, the way, the point
/// and the normal in the node's own space.
const COUNT: u32 = 0x800A_6898;
const LIST: u32 = 0x8012_0D9C;
const WAY: u32 = 0x8012_0DA0;
const OWN: [u32; 2] = [0x8012_0D80, 0x8012_0D90];

/// The state after, `D`, and whether it was kept.
fn near_model(s: &State) -> (State, f32, bool) {
    let fr = SP_AT - 0xE0;
    let mut w = s.clone();
    saves(&mut w, s, 0xE0, &[(0x24, RA), (0xE0, A0), (0xE4, A1), (0xE8, A2), (0xEC, A3)]);
    let mat = s.ctx.gpr[A3];
    let at = |k: u32| sext(fr + k);
    for (r, to) in [(A0, 0xD4), (A1, 0xC8), (A2, 0xBC)] {
        let a = s.ctx.gpr[r] as u32;
        let v = [0, 1, 2].map(|k| {
            let x = word(s, a + 2 * k & !3) >> (if (a + 2 * k) & 2 == 0 { 16 } else { 0 });
            f32::from(x as u16 as i16)
        });
        put3(&mut w, fr + to, v);
    }
    for (to, from) in [(0xB0, 0xD4), (0xA4, 0xC8), (0x98, 0xBC)] {
        call_c(&mut w, 0xE0, &[(A0, at(to)), (A1, at(from)), (A2, mat)], imports::func_80016CAC);
    }
    let best = word(s, SP_AT + 0x10);
    let limit = rf(&w, best);
    wf(&mut w, fr + 0x10, limit);
    wr(&mut w, fr + 0x14, fr + 0x88);
    wr(&mut w, fr + 0x18, fr + 0x7C);
    let p = sext(word(s, SP_AT + 0x14));
    call_c(&mut w, 0xE0, &[(A0, p), (A1, at(0xB0)), (A2, at(0xA4)), (A3, at(0x98))], imports::func_80081FB0);
    let d = w.ctx.fpr[0].fl();
    if !(d >= 0.0 && d < limit) {
        return (w, d, false);
    }
    let (near, normal) = (row(&w, fr + 0x88), row(&w, fr + 0x7C));
    put3(&mut w, word(s, SP_AT + 0x18), near);
    put3(&mut w, word(s, SP_AT + 0x1C), normal);
    wf(&mut w, best, d);
    let k = word(&w, COUNT) as i32;
    if k >= 0 {
        let list = word(&w, LIST);
        for j in 0..k as u32 {
            let v = word(&w, WAY + 4 * j);
            wr(&mut w, list + 4 * j, v);
        }
        wr(&mut w, list + 4 * k as u32, 0);
        call_c(&mut w, 0xE0, &[(A0, at(0x38)), (A1, mat)], imports::func_80016A20);
        call_c(&mut w, 0xE0, &[(A0, sext(OWN[0])), (A1, at(0x88)), (A2, at(0x38))], imports::func_80016CAC);
        call_c(&mut w, 0xE0, &[(A0, sext(OWN[1])), (A1, at(0x7C)), (A2, at(0x38))], imports::func_80016BF4);
    }
    (w, d, true)
}

#[derive(Clone, Debug)]
struct Near {
    seed: u64,
    tri: [[i16; 3]; 3],
    /// The 3x3 part and the translation.
    mat: [f32; 12],
    p: [f32; 3],
    best: f32,
    count: i32,
}

fn near_check(c: &Near) -> Result<(State, f32, bool), TestCaseError> {
    let mut s = state(c.seed);
    s.randomise_memory(c.seed ^ 0x3EFC, CORNERS[0], 0x200);
    s.randomise_memory(c.seed ^ 0x3EFD, OWN[0], 0x60);
    s.randomise_memory(c.seed ^ 0x3EFE, SP_AT - 0x300, 0x340);
    // (The inverse, should there be none.)
    for k in 0..16 {
        wf(&mut s, SP_AT - 0xE0 + 0x38 + 4 * k, k as f32);
    }
    for (a, v) in CORNERS.into_iter().zip(c.tri) {
        for (k, x) in v.into_iter().enumerate() {
            s.rdram.mem().write_u16(a + 2 * k as u32, x as u16);
        }
    }
    for k in 0..4u32 {
        put3(&mut s, MATRIX + 0x10 * k, [0, 1, 2].map(|j| c.mat[3 * k as usize + j]));
        wf(&mut s, MATRIX + 0x10 * k + 0xC, if k == 3 { 1.0 } else { 0.0 });
    }
    put3(&mut s, POINT, c.p);
    wf(&mut s, BEST, c.best);
    wr(&mut s, COUNT, c.count as u32);
    wr(&mut s, LIST, KEPT);
    for (r, v) in [(A0, CORNERS[0]), (A1, CORNERS[1]), (A2, CORNERS[2]), (A3, MATRIX)] {
        s.ctx.gpr[r] = sext(v);
    }
    for (off, v) in [(0x10, BEST), (0x14, POINT), (0x18, NEAR), (0x1C, NORMAL)] {
        wr(&mut s, SP_AT + off, v);
    }
    let (want, d, kept) = near_model(&s);
    let after = run("func_80083EFC", misc::func_80083EFC, &s)?;
    same_memory(&after, &want)?;
    Ok((after, d, kept))
}

fn near() -> BoxedStrategy<Near> {
    let coordinate = prop_oneof![3 => -100i16..100, 1 => any::<i16>()];
    let part = prop_oneof![4 => -1.0f32..1.0, 1 => Just(0.0f32), 1 => Just(1.0f32)];
    (
        any::<u64>(),
        prop::array::uniform3(prop::array::uniform3(coordinate)),
        (prop::array::uniform9(part), prop::array::uniform3(-100.0f32..100.0)).prop_map(|(a, t)| std::array::from_fn(|k| if k < 9 { a[k] } else { t[k - 9] })),
        prop::array::uniform3(-200.0f32..200.0),
        prop_oneof![3 => 0.0f32..1.0e5, 2 => Just(1.0e30f32), 1 => Just(0.0f32), 1 => Just(-1.0f32)],
        prop_oneof![4 => 0i32..9, 1 => Just(-1i32), 1 => Just(i32::MIN)],
    )
        .prop_map(|(seed, tri, mat, p, best, count)| Near { seed, tri, mat, p, best, count })
        .boxed()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1024))]

    /// Any triangle through any matrix, nearer or not than the best so far,
    /// ways of up to eight nodes.
    #[test]
    fn func_80083EFC(c in near()) {
        near_check(&c)?;
    }
}

/// A flat triangle 3 below the point: kept if 9 is below the best; the
/// point, the normal, the way and the own space by hand (moved by 10 and
/// doubled).
#[test]
fn func_80083EFC_known() {
    let base = Near {
        seed: 6,
        tri: [[0, 0, 0], [8, 0, 0], [0, 8, 0]],
        mat: [2.0, 0.0, 0.0, 0.0, 2.0, 0.0, 0.0, 0.0, 2.0, 10.0, 0.0, 0.0],
        p: [12.0, 4.0, 3.0],
        best: 10.0,
        count: 2,
    };
    for (best, count, kept) in [(10.0f32, 2i32, true), (9.0f32.next_up(), 0, true), (9.0, 2, false), (8.0, 2, false), (10.0, -1, true), (-1.0, 2, false)] {
        let (after, d, seen) = near_check(&Near { best, count, ..base.clone() }).unwrap();
        assert_eq!(seen, kept, "{best} {count}");
        if kept {
            assert_eq!((d, rf(&after, BEST), row(&after, NEAR), row(&after, NORMAL)), (9.0, 9.0, [12.0, 4.0, 0.0], [0.0, 0.0, 1.0]));
        }
        if kept && count >= 0 {
            assert_eq!(row(&after, OWN[0]), [1.0, 2.0, 0.0]);
            assert_eq!(word(&after, KEPT + 4 * count as u32), 0);
        }
    }
    // The point in the triangle: a distance of 0 counts.
    let (_, d, kept) = near_check(&Near { p: [12.0, 4.0, 0.0], ..base }).unwrap();
    assert_eq!((d, kept), (0.0, true));
}

// ---- func_800863C8: a camera's defaults ----

const CAMERAS: u32 = 0x8012_0DF0;
const FOUR: u32 = 0x800A_68B8;
const DEPTH: u32 = 0x800A_DD68;

proptest! {
    #![proptest_config(ProptestConfig::with_cases(384))]

    /// Cameras 0..5 (and the one before), over any words; the ROM's far plane
    /// or another, any screen.
    #[test]
    fn func_800863C8(seed: u64, i in -1i32..6, far in prop_oneof![1 => Just(None), 1 => (6.0f32..20000.0).prop_map(Some)], own: bool, whole in prop_oneof![Just(0u32), any::<u32>()], screen in prop_oneof![2 => Just((320u16, 240u16)), 1 => any::<(u16, u16)>()]) {
        let mut s = state(seed);
        let c = CAMERAS.wrapping_add_signed(0x170 * i);
        s.randomise_memory(seed ^ 0x63C8, c, 0x170);
        s.randomise_memory(seed ^ 0x63C9, SP_AT - 0x200, 0x200);
        if own {
            s.randomise_memory(seed ^ 0x63CA, FOUR, 0x10);
        }
        if let Some(x) = far {
            wf(&mut s, DEPTH, x);
        }
        wr(&mut s, 0x8011_4470, u32::from(screen.0) << 16 | u32::from(screen.1));
        wr(&mut s, 0x8009_B7E8, whole);
        wr(&mut s, 0x800D_5710, seed as u32);
        s.ctx.gpr[A0] = u64::from(i as u32) | seed << 32;
        let mut w = s.clone();
        saves(&mut w, &s, 0x20, &[(0x14, RA)]);
        wr(&mut w, SP_AT - 8, c);
        let one = 1.0f32.to_bits();
        let v = word(&s, c) & !1;
        wr(&mut w, c, v);
        let mut words = vec![u32::MAX; 3];
        words.extend((0..4).map(|k| word(&s, FOUR + 4 * k)));
        words.extend([0, 0, 320, 240]);
        for _ in 0..4 {
            words.extend((0..16).map(|k| if k % 5 == 0 { one } else { 0 }));
        }
        words.push(16 << 16 | word(&s, c + 0x130) & 0xFFFF);
        words.extend([90.0f32, 1.0, -1.0, 5.0, rf(&s, DEPTH), 1.0, 0.0, 1.0, 1.0].map(f32::to_bits));
        words.extend([6, u32::MAX, 0, u32::MAX, 0]);
        prop_assert_eq!(words.len(), 0x5A);
        for (k, v) in words.into_iter().enumerate() {
            wr(&mut w, c + 4 + 4 * k as u32, v);
        }
        call_c(&mut w, 0x20, &[(A0, sext(c))], imports::func_80086178);
        call_c(&mut w, 0x20, &[(A0, sext(c))], imports::func_80085FB0);
        let after = run("func_800863C8", misc::func_800863C8, &s)?;
        same_memory(&after, &w)?;
    }
}
