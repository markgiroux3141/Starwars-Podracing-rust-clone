//! A view at the end of its swing (func_800419B4), a menu's camera
//! (func_800441E0) and figure (func_8004A5B4), the cameras at a scene's
//! start (func_800865E8), a camera's view begun (func_80087080), the
//! nearest point of a mesh (func_80084148) and those over it: the ground
//! under a point (func_80084324, func_800845A0, func_80084A3C), game::misc. Recompiled C vs Rust
//! with the callees as C. The models replay the callees' C on a copy of the
//! state in the same order with the same arguments (and the s registers the
//! port holds), adding the functions' own loads and stores; whole RDRAM (and
//! the registers `compare` checks) is compared.

// Tests are named after the functions (func_80084148), capitals included.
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

fn wh(s: &mut State, a: u32, v: u16) {
    s.rdram.mem().write_u16(a, v);
}

// ---- camera records ----

const CAMERAS: u32 = 0x8012_0DF0;
const CURRENT: u32 = 0x800A_68B4;
const SCREEN: u32 = 0x8011_4470;
/// Not 0: every rectangle is the whole screen.
const WHOLE: u32 = 0x8009_B7E8;

fn camera(i: u32) -> u32 {
    CAMERAS.wrapping_add(i.wrapping_mul(0x170))
}

#[derive(Clone, Debug)]
struct Lens {
    rect: [i32; 4],
    fov: f32,
    aspect: f32,
    near: f32,
    far: f32,
    scale: f32,
    mat: Vec<f32>,
}

fn lens() -> BoxedStrategy<Lens> {
    let rect = (0i32..300, 0i32..220, 20i32..300, 20i32..200).prop_map(|(x, y, w, h)| [x, y, x + w, y + h]);
    (rect, 10.0f32..150.0, 0.5f32..3.0, 0.5f32..100.0, 101.0f32..20000.0, prop_oneof![4 => 0.5f32..100.0, 1 => Just(0.0f32), 1 => Just(-1.0f32)], prop::collection::vec(-100.0f32..100.0, 16))
        .prop_map(|(rect, fov, aspect, near, far, scale, mat)| Lens { rect, fov, aspect, near, far, scale, mat })
        .boxed()
}

fn put_camera(s: &mut State, seed: u64, c: u32, l: &Lens) {
    s.randomise_memory(seed ^ u64::from(c) << 20, c, 0x170);
    for (k, v) in l.rect.into_iter().enumerate() {
        wr(s, c + 0x20 + 4 * k as u32, v as u32);
    }
    for (off, v) in [(0x134, l.fov), (0x138, l.aspect), (0x13C, l.scale), (0x140, l.near), (0x144, l.far), (0x148, 2.0), (0x150, 0.5)] {
        wf(s, c + off, v);
    }
    for (k, &x) in l.mat.iter().enumerate() {
        wf(s, c + 0x70 + 4 * k as u32, x);
    }
    wh(s, SCREEN, 320);
    wh(s, SCREEN + 2, 240);
}

fn frame_words(s: &mut State, seed: u64) {
    s.randomise_memory(seed ^ 0x5717, SP_AT - 0x600, 0x640);
}

// ---- func_80087080: a camera's view begun ----

const DL_HEAD: u32 = 0x8012_17B0;
const DL: u32 = 0x8030_6000;

fn begin_check(s: &State) -> Result<State, TestCaseError> {
    let i = s.ctx.gpr[A0] as u32;
    let mut w = s.clone();
    saves(&mut w, s, 0x18, &[(0x14, RA), (0x18, A0)]);
    wr(&mut w, CURRENT, camera(i));
    call_c(&mut w, 0x18, &[(A0, s.ctx.gpr[A0])], imports::func_80086930);
    call_c(&mut w, 0x18, &[(A0, sext(i))], imports::func_80086EB4);
    let after = run("func_80087080", misc::func_80087080, s)?;
    same_memory(&after, &w)?;
    Ok(after)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// Cameras 0..5 (and the one before), any lens and matrix.
    #[test]
    fn func_80087080(seed: u64, i in -1i32..6, l in lens(), index in 0u32..3000) {
        let mut s = state(seed);
        frame_words(&mut s, seed);
        put_camera(&mut s, seed, camera(i as u32), &l);
        s.randomise_memory(seed ^ 0x87, DL, 0x40);
        wr(&mut s, DL_HEAD, DL);
        wr(&mut s, 0x800A_3CC4, index);
        wr(&mut s, 0x800D_5710, seed as u32);
        s.ctx.gpr[A0] = u64::from(i as u32) | seed << 32;
        let after = begin_check(&s)?;
        prop_assert_eq!(word(&after, CURRENT), camera(i as u32));
        // The viewport's command first.
        prop_assert_eq!([word(&after, DL), word(&after, DL + 4)], [0xDC08_0008, camera(i as u32) + 0x10]);
    }
}

// ---- func_800441E0: the camera of a menu's picture ----

const FAR: [u32; 2] = [0x800A_AD00, 0x800A_AD04];

fn menu_check(s: &State) -> Result<State, TestCaseError> {
    const F: u32 = 0x40;
    let fr = SP_AT - F;
    let mut w = s.clone();
    saves(&mut w, s, F, &[(0x1C, RA), (0x40, A0)]);
    call_c(&mut w, F, &[(A0, 1), (A1, 5)], imports::func_8008635C);
    wr(&mut w, fr + 0x24, 192);
    wr(&mut w, fr + 0x28, 48);
    for i in [1, 0] {
        wr(&mut w, fr + 0x10, 192);
        call_c(&mut w, F, &[(A0, i), (A1, 8), (A2, 48), (A3, 312)], imports::func_800862D8);
    }
    let fourteen = s.ctx.gpr[A0] as u32 == 14;
    let far = word(s, FAR[usize::from(!fourteen)]);
    wr(&mut w, fr + 0x10, far);
    wf(&mut w, fr + 0x14, 100.0);
    call_c(&mut w, F, &[(A0, 1), (A1, bits(if fourteen { 75.0 } else { 45.0 })), (A2, bits(-1.0)), (A3, bits(5.0))], imports::func_80086730);
    let after = run("func_800441E0", misc::func_800441E0, s)?;
    same_memory(&after, &w)?;
    Ok(after)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(384))]

    /// Every kind, over any lenses; the ROM's far planes or others.
    #[test]
    fn func_800441E0(seed: u64, kind in prop_oneof![2 => Just(14u32), 2 => 0u32..20, 1 => any::<u32>()], l in prop::array::uniform2(lens()), far in prop_oneof![1 => Just(None), 1 => prop::array::uniform2(200.0f32..9000.0).prop_map(Some)], whole in prop_oneof![3 => Just(0u32), 1 => any::<u32>()]) {
        let mut s = state(seed);
        frame_words(&mut s, seed);
        for (i, l) in l.iter().enumerate() {
            put_camera(&mut s, seed, camera(i as u32), l);
        }
        if let Some(v) = far {
            wf(&mut s, FAR[0], v[0]);
            wf(&mut s, FAR[1], v[1]);
        }
        wr(&mut s, WHOLE, whole);
        s.ctx.gpr[A0] = sext(kind);
        let after = menu_check(&s)?;
        let c = camera(1);
        let far = rf(&s, FAR[usize::from(kind != 14)]);
        prop_assert_eq!([0x134, 0x138, 0x13C, 0x140, 0x144].map(|o| rf(&after, c + o)), [if kind == 14 { 75.0 } else { 45.0 }, l[1].aspect, 100.0, 5.0, far]);
        for i in 0..2 {
            let want = if whole != 0 { [0, 0, 320, 240] } else { [8, 48, 312, 192] };
            prop_assert_eq!([0x20, 0x24, 0x28, 0x2C].map(|o| word(&after, camera(i) + o)), want);
        }
    }
}

// ---- func_800865E8: the cameras at a scene's start ----

const SWITCHES: u32 = 0x800D_697C;

fn scene_check(s: &State) -> Result<State, TestCaseError> {
    const F: u32 = 0x28;
    let fr = SP_AT - F;
    let mut w = s.clone();
    saves(&mut w, s, F, &[(0x24, RA), (0x20, S1), (0x1C, S0)]);
    for f in [imports::func_80011838 as RecompFn, imports::func_8000FE1C, imports::func_8000FE78, imports::func_8000FEF0, imports::func_80010040] {
        call_c(&mut w, F, &[], f);
    }
    w.ctx.gpr[S1] = 4;
    for i in 0..4 {
        call_c(&mut w, F, &[(S0, i), (A0, i)], imports::func_800863C8);
    }
    w.ctx.gpr[S0] = 4;
    let mode = |w: &mut State, i: u64, v: u64| call_c(w, F, &[(A0, i), (A1, v)], imports::func_8008635C);
    let rect = |w: &mut State, i: u64, [x0, y0, x1, y1]: [u32; 4]| {
        wr(w, fr + 0x10, y1);
        call_c(w, F, &[(A0, i), (A1, sext(x0)), (A2, sext(y0)), (A3, sext(x1))], imports::func_800862D8);
    };
    mode(&mut w, 0, 1);
    rect(&mut w, 0, [0, 0, 320, 240]);
    rect(&mut w, 1, [8, 8, 312, 232]);
    wr(&mut w, CURRENT, CAMERAS);
    w.ctx.gpr[S0] = sext(CURRENT);
    if word(&w, SWITCHES) >> 10 & 1 != 0 {
        mode(&mut w, 1, 0);
        rect(&mut w, 1, [8, 8, 312, 232]);
    }
    let v = word(&w, CAMERAS) & !1;
    wr(&mut w, CAMERAS, v);
    call_c(&mut w, F, &[], imports::func_8003E1D0);
    wr(&mut w, 0x8014_88C0, 0x800A_6908);
    wh(&mut w, 0x800D_9DB0, 0);
    call_c(&mut w, F, &[(A0, 3), (A1, 2)], imports::func_80005B1C);
    call_c(&mut w, F, &[(A0, 5), (A1, 0)], imports::func_80005B1C);
    let after = run("func_800865E8", misc::func_800865E8, s)?;
    same_memory(&after, &w)?;
    Ok(after)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(192))]

    /// Over any words, the switch on or off.
    #[test]
    fn func_800865E8(seed: u64, switches: u32, whole in prop_oneof![3 => Just(0u32), 1 => any::<u32>()]) {
        let mut s = state(seed);
        frame_words(&mut s, seed);
        s.randomise_memory(seed ^ 1, CAMERAS, 0x5C0);
        s.randomise_memory(seed ^ 2, 0x800D_5A00, 0x1000);
        s.randomise_memory(seed ^ 3, 0x800A_4960, 0x40);
        s.randomise_memory(seed ^ 4, 0x8009_B800, 0x80);
        s.randomise_memory(seed ^ 5, 0x800D_9DA0, 0x20);
        s.randomise_memory(seed ^ 6, 0x8014_88B0, 0x20);
        s.randomise_memory(seed ^ 7, CURRENT, 4);
        s.randomise_memory(seed ^ 8, 0x8009_A280, 0x20);
        wh(&mut s, SCREEN, 320);
        wh(&mut s, SCREEN + 2, 240);
        wr(&mut s, WHOLE, whole);
        wr(&mut s, SWITCHES, switches);
        let after = scene_check(&s)?;
        let rect = |i| [0x20, 0x24, 0x28, 0x2C].map(|o| word(&after, camera(i) + o));
        prop_assert_eq!(word(&after, CURRENT), CAMERAS);
        prop_assert_eq!(rect(0), [0, 0, 320, 240]);
        prop_assert_eq!(rect(1), if whole != 0 { [0, 0, 320, 240] } else { [8, 8, 312, 232] });
        prop_assert_eq!([word(&after, camera(0)) & 1, word(&after, camera(0) + 4)], [0, 1]);
        prop_assert_eq!([word(&after, 0x8009_A290), word(&after, 0x8009_A28C)], [2, 0]);
    }
}

// ---- func_800419B4: a view at the end of its swing ----

const VIEW: u32 = 0x8036_0000;
const POD: u32 = 0x8036_1000;
const INFO: u32 = 0x8036_4000;
const KIND: u32 = 0x8036_4100;

fn swing_check(s: &State) -> Result<State, TestCaseError> {
    const F: u32 = 0x18;
    let o = s.ctx.gpr[A0] as u32;
    let mut w = s.clone();
    saves(&mut w, s, F, &[(0x14, RA), (0x18, A0)]);
    wf(&mut w, o + 0x70, 8.0);
    call_c(&mut w, F, &[(A0, sext(o))], imports::func_80041258);
    call_c(&mut w, F, &[(A0, sext(o)), (A1, bits(1000.0))], imports::func_80040050);
    let after = run("func_800419B4", misc::func_800419B4, s)?;
    same_memory(&after, &w)?;
    Ok(after)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(384))]

    /// Every kind of pod or none, any timers.
    #[test]
    fn func_800419B4(seed: u64, pod in prop::bool::weighted(0.9), kind in 0u32..23, floats in prop::collection::vec(-60.0f32..60.0, 18), dt in 0.0f64..0.05, t in -2.0f32..2000.0, flags: u32) {
        let mut s = state(seed);
        frame_words(&mut s, seed);
        s.randomise_memory(seed ^ 0x19B4, VIEW, 0x400);
        for k in 0..16 {
            wf(&mut s, POD + 0x20 + 4 * k, floats[k as usize]);
        }
        wf(&mut s, POD + 0x250, floats[16]);
        wf(&mut s, POD + 0x19B4, floats[17]);
        wr(&mut s, POD + 0x60, flags);
        wr(&mut s, POD + 0x1E70, INFO);
        wr(&mut s, INFO + 0x18, KIND);
        wr(&mut s, KIND, kind);
        s.rdram.mem().write_f64(misc::FRAME_TIME, dt);
        wf(&mut s, 0x800A_4AD4, t);
        wf(&mut s, 0x800A_6664, 1.0);
        wr(&mut s, VIEW + 0xF4, if pod { POD } else { 0 });
        s.ctx.gpr[A0] = sext(VIEW);
        let after = swing_check(&s)?;
        // At its end from the start, the pose kept.
        prop_assert_eq!(rf(&after, VIEW + 0x70), if pod { (8.0 + dt) as f32 } else { 8.0 });
    }
}

// ---- func_8004A5B4: a menu's figure under its camera ----

const SLOT: u32 = 0x8011_A520;
const SLOTS: u32 = 0x8030_2000;
const FIGURE: u32 = 0x8030_2100;
const CAMERA: u32 = 0x8011_8D60;
const TARGET: u32 = 0x8011_8E50;
/// About 10.08 (an ulp above the nearest float), in the code.
const TILT: u32 = 0x4121_47B0;
const SIZES: [u32; 2] = [0x800A_B0D4, 0x8011_A240];

fn figure_check(s: &State) -> Result<State, TestCaseError> {
    const F: u32 = 0x80;
    let fr = SP_AT - F;
    let at = |k: u32| sext(fr + k);
    let mut w = s.clone();
    saves(&mut w, s, F, &[(0x24, RA), (0x20, S0), (0x80, A0)]);
    let n = word(s, word(s, SLOT));
    if n != 0 {
        w.ctx.gpr[S0] = sext(n);
        let flags = |w: &mut State, v: i64, op: u32| {
            wr(w, fr + 0x10, op);
            call_c(w, F, &[(A0, sext(n)), (A1, 2), (A2, v as u64), (A3, 0x10)], imports::func_800181BC);
        };
        flags(&mut w, -4, 3);
        call_c(&mut w, F, &[], imports::func_80028D60);
        call_c(&mut w, F, &[(A0, at(0x38)), (A1, sext(TILT)), (A2, 0), (A3, bits(180.0))], imports::func_8001745C);
        call_c(&mut w, F, &[(A0, at(0x2C)), (A1, sext(TARGET))], imports::func_80015288);
        call_c(&mut w, F, &[(A0, at(0x68)), (A1, at(0x2C))], imports::func_80015288);
        let size = bits(rf(&w, SIZES[0]) * rf(&w, SIZES[1]));
        wr(&mut w, fr + 0x10, fr + 0x38);
        call_c(&mut w, F, &[(A0, at(0x38)), (A1, size), (A2, size), (A3, size)], imports::func_80017918);
        call_c(&mut w, F, &[(A0, sext(n)), (A1, at(0x38))], imports::func_80017BA8);
        flags(&mut w, 3, 2);
    }
    let after = run("func_8004A5B4", misc::func_8004A5B4, s)?;
    same_memory(&after, &w)?;
    Ok(after)
}

fn put_figure(seed: u64, there: bool, eye: [f32; 3], target: [f32; 3], size: f32, by: Option<f32>) -> State {
    let mut s = state(seed);
    frame_words(&mut s, seed);
    s.randomise_memory(seed ^ 0xA5B4, FIGURE, 0x100);
    s.randomise_memory(seed ^ 0xA5B5, CAMERA, 0x40);
    wr(&mut s, SLOT, SLOTS);
    wr(&mut s, SLOTS, if there { FIGURE } else { 0 });
    put3(&mut s, CAMERA + 0x30, eye);
    put3(&mut s, TARGET, target);
    wf(&mut s, SIZES[1], size);
    if let Some(x) = by {
        wf(&mut s, SIZES[0], x);
    }
    s
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(384))]

    /// A figure or none, any camera, target and sizes.
    #[test]
    fn func_8004A5B4(seed: u64, there in prop::bool::weighted(0.9), eye in prop::array::uniform3(-100.0f32..100.0), target in prop::array::uniform3(-100.0f32..100.0), size in -10.0f32..10.0, by in prop_oneof![Just(None), (0.01f32..10.0).prop_map(Some)]) {
        figure_check(&put_figure(seed, there, eye, target, size, by))?;
    }
}

/// The matrix's size and place, and the flags.
#[test]
fn func_8004A5B4_known() {
    let s = put_figure(4, true, [1.0, -20.0, 3.0], [5.0, 6.0, 7.0], 0.5, Some(6.0));
    let after = figure_check(&s).unwrap();
    let r = |k: u32| row(&after, FIGURE + 0x1C + 12 * k);
    for k in 0..3 {
        let l = r(k).into_iter().map(|x| x * x).sum::<f32>().sqrt();
        assert!((l - 3.0).abs() < 1e-2, "{k}: {l}");
    }
    assert_eq!(r(3), [5.0, 6.0, 7.0]);
    assert_eq!(word(&after, FIGURE + 4) & 3, 3);
    assert_eq!(word(&figure_check(&put_figure(4, false, [1.0; 3], [2.0; 3], 0.5, None)).unwrap(), FIGURE + 4), word(&s, FIGURE + 4));
}

// ---- func_80084148: the nearest point of a mesh ----

const LIST: u32 = 0x8030_0000;
const VERTICES: [u32; 3] = [0x8030_1000, 0x8030_2000, 0x8030_3000];
const MATRIX: u32 = 0x8030_4000;
const BEST: u32 = 0x8030_4100;
const POINT: u32 = 0x8030_4110;
const NEAR: u32 = 0x8030_4120;
const NORMAL: u32 = 0x8030_4130;
const KEPT: u32 = 0x8030_4200;

#[derive(Clone, Debug)]
enum Command {
    /// The vertices at one of the bases.
    Vertices(usize),
    /// One or two triangles: vertex numbers (twice them in the command).
    One([u8; 3]),
    Two([u8; 6]),
    /// A cull command, or any other but those above and the end.
    Cull(u32),
    Other(u32, u32),
}

fn words(c: &Command, low: u32) -> [u32; 2] {
    let b = |v: &[u8]| v.iter().fold(0u32, |a, &x| a << 8 | u32::from(x) * 2);
    match c {
        Command::Vertices(k) => [0x0100_0000 | low, VERTICES[*k]],
        Command::One(v) => [0x0500_0000 | b(v), low],
        Command::Two(v) => [0x0600_0000 | b(&v[..3]), b(&v[3..]) | low & 0xFF00_0000],
        Command::Cull(v) => [0x0300_0000 | low, *v],
        Command::Other(a, v) => [*a, *v],
    }
}

fn command() -> BoxedStrategy<Command> {
    let other = any::<(u32, u32)>().prop_map(|(a, v)| if matches!(a >> 24, 1 | 3 | 5 | 6 | 0xDF) { Command::Other(a & 0x00FF_FFFF | 0xE700_0000, v) } else { Command::Other(a, v) });
    prop_oneof![
        2 => (0usize..3).prop_map(Command::Vertices),
        4 => prop::array::uniform3(0u8..32).prop_map(Command::One),
        4 => prop::array::uniform6(0u8..32).prop_map(Command::Two),
        1 => any::<u32>().prop_map(Command::Cull),
        1 => other,
    ]
    .boxed()
}

/// The state after, and the triangles in order.
fn mesh_model(s: &State) -> (State, Vec<[u32; 3]>) {
    const F: u32 = 0xA0;
    let fr = SP_AT - F;
    let mut w = s.clone();
    let mut seen = vec![];
    saves(&mut w, s, F, &[(0x28, S0), (0x2C, S1), (0x30, S2), (0x34, S3), (0x38, S4), (0x3C, S5), (0x40, S6), (0x44, S7), (0x48, FP), (0x4C, RA), (0xA8, A2), (0xAC, A3)]);
    wr(&mut w, fr + 0x80, 0);
    let list = s.ctx.gpr[A0] as u32;
    let mat = s.ctx.gpr[A1];
    if list == 0 {
        return (w, seen);
    }
    let args = [A2, A3].map(|r| s.ctx.gpr[r] as u32);
    let outs = [0x10, 0x14].map(|k| word(s, SP_AT + k));
    for (r, v) in [(S4, fr + 0x58), (S6, outs[0]), (S7, outs[1])] {
        w.ctx.gpr[r] = sext(v);
    }
    w.ctx.gpr[FP] = mat;
    let mut base = word(s, fr + 0x9C);
    let mut at = list;
    loop {
        let [a, b] = [word(s, at), word(s, at + 4)];
        wr(&mut w, fr + 0x58, a);
        wr(&mut w, fr + 0x5C, b);
        w.ctx.gpr[S3] = sext(base);
        w.ctx.gpr[S5] = sext(at);
        let three = |v: u32| [v >> 16 & 0xFF, v >> 8 & 0xFF, v & 0xFF];
        let mut triangle = |w: &mut State, v: [u32; 3]| {
            let v = v.map(|x| base + 8 * x);
            for (k, x) in [args[0], args[1], outs[0], outs[1]].into_iter().enumerate() {
                wr(w, fr + 0x10 + 4 * k as u32, x);
            }
            call_c(w, F, &[(A0, sext(v[0])), (A1, sext(v[1])), (A2, sext(v[2])), (A3, mat)], imports::func_80083EFC);
            seen.push(v);
        };
        match a >> 24 {
            1 => base = b,
            5 => triangle(&mut w, three(a)),
            6 => {
                // (Held as the bytes times 4.)
                for (r, v) in [S0, S1, S2].into_iter().zip(three(b)) {
                    w.ctx.gpr[r] = u64::from(4 * v);
                }
                triangle(&mut w, three(a));
                triangle(&mut w, three(b));
            }
            0xDF => break,
            _ => {}
        }
        at += 8;
    }
    wr(&mut w, fr + 0x80, 1);
    wr(&mut w, fr + 0x9C, base);
    (w, seen)
}

fn mesh_check(s: &State) -> Result<(State, Vec<[u32; 3]>), TestCaseError> {
    let (want, seen) = mesh_model(s);
    let after = run("func_80084148", misc::func_80084148, s)?;
    same_memory(&after, &want)?;
    Ok((after, seen))
}

fn put_mesh(seed: u64, list: &[Command], mat: [f32; 12], p: [f32; 3], best: f32, count: i32, first: usize) -> State {
    let mut s = state(seed);
    frame_words(&mut s, seed);
    for k in 0..16 {
        // (The callee's inverse, should there be none.)
        wf(&mut s, SP_AT - 0x180 + 0x38 + 4 * k, k as f32);
    }
    for (k, v) in VERTICES.into_iter().enumerate() {
        s.randomise_memory(seed ^ k as u64, v, 0x200);
        // Small coordinates, spread.
        for i in 0..32 {
            for j in 0..3 {
                let x = (word(&s, v + 0x10 * i + 4 * (j / 2)) >> (16 * (j % 2))) as i16 / 128;
                wh(&mut s, v + 0x10 * i + 2 * j, x as u16);
            }
        }
    }
    let mut at = LIST;
    for (k, c) in list.iter().enumerate() {
        for v in words(c, (seed as u32).rotate_left(k as u32) & 0x00FF_FFFF) {
            wr(&mut s, at, v);
            at += 4;
        }
    }
    wr(&mut s, at, 0xDF00_0000 | seed as u32 & 0x00FF_FFFF);
    wr(&mut s, at + 4, seed as u32);
    for k in 0..4u32 {
        put3(&mut s, MATRIX + 0x10 * k, [0, 1, 2].map(|j| mat[3 * k as usize + j]));
        wf(&mut s, MATRIX + 0x10 * k + 0xC, if k == 3 { 1.0 } else { 0.0 });
    }
    put3(&mut s, POINT, p);
    wf(&mut s, BEST, best);
    wr(&mut s, 0x800A_6898, count as u32);
    wr(&mut s, 0x8012_0D9C, KEPT);
    s.randomise_memory(seed ^ 0x4148, 0x8012_0DA0, 0x20);
    for (r, v) in [(A0, LIST), (A1, MATRIX), (A2, BEST), (A3, POINT)] {
        s.ctx.gpr[r] = sext(v);
    }
    wr(&mut s, SP_AT + 0x10, NEAR);
    wr(&mut s, SP_AT + 0x14, NORMAL);
    // What the frame holds before the first vertices.
    wr(&mut s, SP_AT - 0xA0 + 0x9C, VERTICES[first]);
    s
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(768))]

    /// Lists of up to 12 commands of every kind; none.
    #[test]
    fn func_80084148(seed: u64, list in prop::collection::vec(command(), 0..12), none in prop::bool::weighted(0.05), part in prop::array::uniform9(prop_oneof![4 => -1.0f32..1.0, 1 => Just(0.0f32), 1 => Just(1.0f32)]), move_ in prop::array::uniform3(-100.0f32..100.0),
                     p in prop::array::uniform3(-200.0f32..200.0), best in prop_oneof![1 => 0.0f32..1.0e5, 2 => Just(1.0e30f32)], count in prop_oneof![3 => 0i32..8, 1 => Just(-1i32)], first in 0usize..3) {
        let mat = std::array::from_fn(|k| if k < 9 { part[k] } else { move_[k - 9] });
        let mut s = put_mesh(seed, &list, mat, p, best, count, first);
        if none {
            s.ctx.gpr[A0] = 0;
        }
        mesh_check(&s)?;
    }
}

/// The triangles taken, by hand; the first ones from what the frame held.
#[test]
fn func_80084148_order() {
    use Command::*;
    let list = [One([0, 1, 2]), Vertices(1), Cull(7), Two([3, 4, 5, 6, 7, 8]), Other(0xFF00_0000, 1), Vertices(0), One([31, 0, 9])];
    let s = put_mesh(3, &list, [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0], [0.0; 3], 1.0e30, 0, 2);
    let (after, seen) = mesh_check(&s).unwrap();
    let at = |b: usize, v: [u32; 3]| v.map(|k| VERTICES[b] + 0x10 * k);
    assert_eq!(seen, [at(2, [0, 1, 2]), at(1, [3, 4, 5]), at(1, [6, 7, 8]), at(0, [31, 0, 9])]);
    assert!(rf(&after, BEST) < 1.0e30);
}

// ---- func_80084324: the nearest point of a shape ----

const SHAPE: u32 = 0x8030_5000;
const CHILDREN: u32 = 0x8030_5100;
const CHILD_LIST: u32 = 0x8030_5080;

fn child(k: u32) -> u32 {
    CHILDREN + 0x40 * k
}

#[derive(Clone, Debug)]
struct Child {
    list: Option<Vec<Command>>,
    corners: usize,
    count: i16,
}

fn a_child() -> BoxedStrategy<Child> {
    (prop::option::weighted(0.9, prop::collection::vec(command(), 0..8)), 0usize..3, prop_oneof![1 => -2i16..1, 4 => 1i16..12]).prop_map(|(list, corners, count)| Child { list, corners, count }).boxed()
}

/// [`put_mesh`]'s vertices, matrix and point, with the shape's children.
fn put_shape(seed: u64, children: &[Child], corners: u32, mat: [f32; 12], p: [f32; 3], best: f32, count: i32, first: usize) -> State {
    let mut s = put_mesh(seed, &[], mat, p, best, count, first);
    s.randomise_memory(seed ^ 0x4324, SHAPE, 0x300);
    wr(&mut s, SHAPE + 0x14, children.len() as u32);
    wr(&mut s, SHAPE + 0x18, CHILD_LIST);
    for (k, c) in children.iter().enumerate() {
        let k = k as u32;
        let mut at = LIST + 0x100 * (k + 1);
        wr(&mut s, CHILD_LIST + 4 * k, child(k));
        wr(&mut s, child(k) + 0x30, if c.list.is_some() { at } else { 0 });
        wr(&mut s, child(k) + 0x34, VERTICES[c.corners]);
        wh(&mut s, child(k) + 0x3A, c.count as u16);
        for c in c.list.iter().flatten() {
            for v in words(c, seed as u32 & 0x00FF_FFFF) {
                wr(&mut s, at, v);
                at += 4;
            }
        }
        wr(&mut s, at, 0xDF00_0000);
    }
    // What the frames of the mesh's walk and its inverse hold at first.
    wr(&mut s, SP_AT - 0x88 - 0xA0 + 0x9C, VERTICES[first]);
    for k in 0..16 {
        wf(&mut s, SP_AT - 0x88 - 0x180 + 0x38 + 4 * k, k as f32);
    }
    for (r, v) in [(A0, SHAPE), (A1, MATRIX), (A2, corners), (A3, BEST)] {
        s.ctx.gpr[r] = sext(v);
    }
    for (k, v) in [POINT, NEAR, NORMAL].into_iter().enumerate() {
        wr(&mut s, SP_AT + 0x10 + 4 * k as u32, v);
    }
    s
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(768))]

    /// Up to four children by their triangles or their corners.
    #[test]
    fn func_80084324(seed: u64, children in prop::collection::vec(a_child(), 0..5), corners in prop_oneof![1 => Just(0u32), 1 => any::<u32>()], part in prop::array::uniform9(-1.0f32..1.0), move_ in prop::array::uniform3(-100.0f32..100.0),
                     p in prop::array::uniform3(-200.0f32..200.0), best in prop_oneof![1 => 0.0f32..1.0e5, 2 => Just(1.0e30f32)], count in 0i32..8, first in 0usize..3) {
        let mat = std::array::from_fn(|k| if k < 9 { part[k] } else { move_[k - 9] });
        let s = put_shape(seed, &children, corners, mat, p, best, count, first);
        let after = run("func_80084324", misc::func_80084324, &s)?;
        if corners != 0 {
            // The nearest corner of all.
            let mut want = (best, row(&s, NEAR));
            for c in &children {
                for i in 0..c.count.max(0) as u32 {
                    let v = VERTICES[c.corners] + 0x10 * i;
                    let h = |k: u32| f32::from((word(&s, v + 4 * (k / 2)) >> (16 * (1 - k % 2))) as i16);
                    let q = [0, 1, 2].map(|j| h(0) * mat[j] + h(1) * mat[3 + j] + h(2) * mat[6 + j] + mat[9 + j]);
                    let d = [0, 1, 2].map(|j| q[j] - p[j]).into_iter().map(|x| x * x).sum::<f32>();
                    if d < want.0 {
                        want = (d, q);
                    }
                }
            }
            prop_assert!((rf(&after, BEST) - want.0).abs() <= 1.0e-3 * want.0, "{:?} {}", want, rf(&after, BEST));
            prop_assert!(want.0 < best || row(&after, NEAR) == want.1);
        }
    }
}

// ---- func_800845A0: the nearest point of a tree's meshes ----

const TREE: u32 = 0x8031_0000;
const PIVOT: u32 = 0x8030_4300;
const HEIGHT: u32 = 0x800A_6898;
const PLACES: u32 = 0x800A_6894;

fn branch(k: usize) -> u32 {
    TREE + 0x1000 * k as u32
}

#[derive(Clone, Debug)]
struct Branch {
    kind: u32,
    /// The node before it that has it as a child.
    under: usize,
    /// A child 0 before it, and one after its own.
    hole: bool,
    shown: bool,
    turned: bool,
    /// Which children of a switch.
    which: i32,
    mat: [f32; 12],
    about: [f32; 3],
    /// The levels of a node of the type 0x5066.
    levels: [f32; 8],
    corners: Vec<(usize, i16)>,
}

fn a_branch() -> BoxedStrategy<Branch> {
    (
        prop_oneof![5 => Just(0x3064u32), 3 => Just(0x5064u32), 2 => Just(0x5065u32), 2 => Just(0x5066u32), 3 => Just(0xD064u32), 3 => Just(0xD065u32), 1 => Just(0xD066u32), 1 => 0u32..0x1_0000],
        (any::<usize>(), prop::bool::weighted(0.2), prop::bool::weighted(0.9), any::<bool>(), prop_oneof![3 => Just(-1), 1 => Just(-2), 3 => 0i32..3]),
        (prop::array::uniform12(-1.0f32..1.0), prop::array::uniform3(-60.0f32..60.0), prop::array::uniform3(-20.0f32..20.0)),
        prop::array::uniform8(prop_oneof![1 => Just(-1.0f32), 4 => 0.0f32..19.0, 1 => 20.0f32..40.0]),
        prop::collection::vec((0usize..3, -1i16..8), 0..3),
    )
        .prop_map(|(kind, (under, hole, shown, turned, which), (part, move_, about), levels, corners)| {
            let mat = std::array::from_fn(|k| if k < 9 { part[k] } else { move_[k - 9] });
            Branch { kind, under, hole, shown, turned, which, mat, about, levels, corners }
        })
        .boxed()
}

#[derive(Clone, Debug)]
struct Tree {
    seed: u64,
    branches: Vec<Branch>,
    /// The node whose meshes count (beyond the last: another).
    root: usize,
    seen: bool,
    mat: [f32; 12],
    p: [f32; 3],
    best: f32,
    height: i32,
    places: i32,
}

/// The point (`w` 1) or direction (0) through the matrix.
fn times(v: [f32; 3], m: &[f32; 12], w: f32) -> [f32; 3] {
    [0, 1, 2].map(|j| v[0] * m[j] + v[1] * m[3 + j] + v[2] * m[6 + j] + w * m[9 + j])
}

/// `own`, then `above`.
fn before(own: [f32; 12], above: &[f32; 12]) -> [f32; 12] {
    let mut mat = [0.0; 12];
    for r in 0..4 {
        let v = times([own[3 * r], own[3 * r + 1], own[3 * r + 2]], above, if r == 3 { 1.0 } else { 0.0 });
        mat[3 * r..3 * r + 3].copy_from_slice(&v);
    }
    mat
}

impl Tree {
    /// The children of `k`, 0 for a hole.
    fn children(&self, k: usize) -> Vec<Option<usize>> {
        let mut v = vec![];
        if self.branches[k].kind != 0x3064 {
            for (i, b) in self.branches.iter().enumerate().skip(1) {
                if self.parent(i) == k {
                    if b.hole {
                        v.push(None);
                    }
                    v.push(Some(i));
                }
            }
            // One after them, too.
            if self.branches[k].hole {
                v.push(None);
            }
        }
        v
    }

    fn parent(&self, i: usize) -> usize {
        self.branches[i].under % i
    }

    /// Only the first node can turn about the frame's point.
    fn turned(&self, k: usize) -> bool {
        let b = &self.branches[k];
        b.turned && (b.kind != 0xD064 || k == 0)
    }

    /// The matrix of the node `k`.
    fn own(&self, k: usize) -> [f32; 12] {
        let b = &self.branches[k];
        let mut own = b.mat;
        if self.turned(k) {
            let to = times(b.about, &own, 0.0);
            for j in 0..3 {
                own[9 + j] += b.about[j] - to[j];
            }
        }
        own
    }

    fn walk(&self, s: &State, k: usize, above: [f32; 12], seen: bool, best: &mut (f32, [f32; 3]), deep: usize, deepest: &mut usize) {
        let b = &self.branches[k];
        if !b.shown {
            return;
        }
        let seen = seen || k == self.root;
        let mut mat = above;
        if b.kind == 0x3064 && seen {
            for &(list, count) in &b.corners {
                for i in 0..count.max(0) as u32 {
                    let v = VERTICES[list] + 0x10 * i;
                    let h = |k: u32| f32::from((word(s, v + 4 * (k / 2)) >> (16 * (1 - k % 2))) as i16);
                    let q = times([h(0), h(1), h(2)], &mat, 1.0);
                    let d = [0, 1, 2].map(|j| q[j] - self.p[j]).into_iter().map(|x| x * x).sum::<f32>();
                    if d < best.0 {
                        *best = (d, q);
                    }
                }
            }
        }
        let children = self.children(k);
        let level = b.levels.iter().skip(1).position(|&x| x == -1.0 || x >= 20.0).unwrap_or(7);
        let children = match b.kind {
            0x5064 => children,
            0xD064 | 0xD065 => {
                mat = before(self.own(k), &above);
                *deepest = (*deepest).max(deep + 1);
                children
            }
            0x5065 if b.which == -1 => children,
            0x5065 if b.which >= 0 => children.get(b.which as usize).copied().into_iter().collect(),
            0x5066 if b.levels[0] <= 20.0 => children.get(level).copied().into_iter().collect(),
            _ => vec![],
        };
        let deep = deep + usize::from(b.kind & 0x8000 != 0);
        for c in children.into_iter().flatten() {
            self.walk(s, c, mat, seen, best, deep, deepest);
        }
    }
}

fn put_tree(t: &Tree) -> State {
    let mut s = put_mesh(t.seed, &[], t.mat, t.p, t.best, t.height, 0);
    wr(&mut s, PLACES, t.places as u32);
    s.randomise_memory(t.seed ^ 0x45A0, 0x8012_0DA0, 0x40);
    // The frame of the first node has the point to turn about.
    wr(&mut s, SP_AT - 0x110 + 0xFC, PIVOT);
    for (k, b) in t.branches.iter().enumerate() {
        let n = branch(k);
        s.randomise_memory(t.seed ^ k as u64, n, 0x60);
        for i in 0..12 {
            wf(&mut s, n + 0x1C + 4 * i, b.mat[i as usize]);
        }
        put3(&mut s, n + 0x4C, b.about);
        if k == 0 {
            put3(&mut s, if b.kind == 0xD064 { PIVOT + 0x4C } else { n + 0x4C }, b.about);
        }
        let turned = u16::from(t.turned(k)) << 4;
        wh(&mut s, n + 0xC, t.seed as u16 & !0x10 | turned);
        let children: Vec<u32> = if b.kind == 0x3064 {
            for (i, &(list, count)) in (0..).zip(&b.corners) {
                let c = n + 0x200 + 0x40 * i;
                s.randomise_memory(t.seed ^ u64::from(c), c, 0x40);
                wr(&mut s, c + 0x34, VERTICES[list]);
                wh(&mut s, c + 0x3A, count as u16);
            }
            (0..b.corners.len() as u32).map(|i| n + 0x200 + 0x40 * i).collect()
        } else {
            t.children(k).into_iter().map(|c| c.map_or(0, branch)).collect()
        };
        for (a, v) in [(0, b.kind), (4, if b.shown { t.seed as u32 | 1 } else { 0 }), (0x14, children.len() as u32), (0x18, n + 0x100)] {
            wr(&mut s, n + a, v);
        }
        for (i, c) in (0..).zip(children.iter().copied().chain([0; 4])) {
            wr(&mut s, n + 0x100 + 4 * i, c);
        }
        if b.kind == 0x5065 {
            wr(&mut s, n + 0x1C, b.which as u32);
        }
        if b.kind == 0x5066 {
            for i in 0..8 {
                wf(&mut s, n + 0x1C + 4 * i, b.levels[i as usize]);
            }
        }
    }
    let root = if t.root < t.branches.len() { branch(t.root) } else { PIVOT };
    for (r, v) in [(A0, root), (A1, branch(0)), (A2, MATRIX), (A3, if t.seen { t.seed as u32 | 1 } else { 0 })] {
        s.ctx.gpr[r] = sext(v);
    }
    for (k, v) in [t.seed as u32 | 2, BEST, POINT, NEAR, NORMAL].into_iter().enumerate() {
        wr(&mut s, SP_AT + 0x10 + 4 * k as u32, v);
    }
    s
}

fn tree() -> BoxedStrategy<Tree> {
    (
        (any::<u64>(), prop::collection::vec(a_branch(), 1..9), prop_oneof![3 => Just(0usize), 2 => 0usize..9], prop::bool::weighted(0.2)),
        (prop::array::uniform9(-1.0f32..1.0), prop::array::uniform3(-100.0f32..100.0), prop::array::uniform3(-200.0f32..200.0)),
        (prop_oneof![1 => 0.0f32..1.0e5, 3 => Just(1.0e30f32)], prop_oneof![1 => -3i32..0, 4 => 0i32..4], 0i32..8),
    )
        .prop_map(|((seed, branches, root, seen), (part, move_, p), (best, height, places))| {
            let mat = std::array::from_fn(|k| if k < 9 { part[k] } else { move_[k - 9] });
            Tree { seed, branches, root, seen, mat, p, best, height, places }
        })
        .boxed()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(3072))]

    /// Trees of up to eight nodes of all types, the nearest corner by hand.
    #[test]
    fn func_800845A0(t in tree()) {
        let s = put_tree(&t);
        let after = run("func_800845A0", misc::func_800845A0, &s)?;
        let mut best = (t.best, row(&s, NEAR));
        let mut deepest = 0;
        t.walk(&s, 0, t.mat, t.seen, &mut best, 0, &mut deepest);
        let got = rf(&after, BEST);
        prop_assert!((got - best.0).abs() <= 1.0e-2 * best.0.max(1.0), "{:?} {}", best, got);
        if best.0 >= t.best {
            prop_assert_eq!(row(&after, NEAR), row(&s, NEAR));
        }
        // The stack is as high as before, its places used up to the last but one.
        prop_assert_eq!(word(&after, HEIGHT), t.height as u32);
        for k in 0..8 {
            let kept = word(&after, 0x8012_0DA0 + 4 * k) != word(&s, 0x8012_0DA0 + 4 * k);
            let used = t.height >= 0 && (t.height..t.height + deepest as i32).contains(&(k as i32)) && (k as i32) < t.places - 1;
            prop_assert_eq!(kept, used, "{}", k);
        }
    }
}

// ---- func_80084A3C: where a point stands ----

const PLACE_TO: u32 = 0x8030_4140;
const NORMAL_TO: u32 = 0x8030_4150;
const FARTHEST: u32 = 0x800A_DD38;

/// The tree's meshes with display lists: their corners' vertices, one or two
/// triangles for each of the corners.
fn put_ground(t: &Tree, places: u32) -> State {
    let mut s = put_tree(t);
    for k in 0..t.branches.len() {
        for (i, &(list, count)) in (0..).zip(&t.branches[k].corners) {
            let (c, at) = (branch(k) + 0x200 + 0x40 * i, branch(k) + 0x300 + 0x80 * i);
            wr(&mut s, c + 0x30, if count < 0 { 0 } else { at });
            let pick = |n: u32| std::array::from_fn(|j| (t.seed.rotate_left(5 * (j as u32 + 3 * n) + k as u32) & 31) as u8);
            let mut commands = vec![Command::Vertices(list)];
            commands.extend((0..count.max(0) as u32).map(|n| if n % 3 == 2 {
                let [a, b] = [pick(2 * n), pick(2 * n + 1)];
                Command::Two([a[0], a[1], a[2], b[0], b[1], b[2]])
            } else {
                Command::One(pick(2 * n))
            }));
            let all = commands.iter().flat_map(|c| words(c, 0x12_3456)).chain([0xDF00_0000, 0]);
            for (j, v) in (0..).zip(all) {
                wr(&mut s, at + 4 * j, v);
            }
        }
    }
    s.randomise_memory(t.seed ^ 0x4A3C, 0x8012_0D80, 0x60);
    s.randomise_memory(t.seed ^ 0x4A3D, KEPT, 0x80);
    s.randomise_memory(t.seed ^ 0x4A3E, PLACE_TO, 0x20);
    // The frame of the first node has the point to turn about.
    wr(&mut s, SP_AT - 0x90 - 0x110 + 0xFC, PIVOT);
    let root = if t.root < t.branches.len() { branch(t.root) } else { PIVOT };
    for (r, v) in [(A0, branch(0)), (A1, root), (A2, POINT), (A3, places)] {
        s.ctx.gpr[r] = sext(v);
    }
    for (k, v) in [KEPT, PLACE_TO, NORMAL_TO].into_iter().enumerate() {
        wr(&mut s, SP_AT + 0x10 + 4 * k as u32, v);
    }
    s
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(3072))]

    /// Trees as above, with room for any number of nodes on the way.
    #[test]
    fn func_80084A3C(t in tree(), places in prop_oneof![4 => 8u32..40, 2 => 0u32..5, 1 => any::<u32>()]) {
        let s = put_ground(&t, places);
        let after = run("func_80084A3C", misc::func_80084A3C, &s)?;
        prop_assert_eq!((word(&after, HEIGHT), word(&after, PLACES)), (0, (places as i32).min(20) as u32));
        let (place, normal) = (row(&after, PLACE_TO), row(&after, NORMAL_TO));
        prop_assert_eq!([place, normal], [0x8012_0D80, 0x8012_0D90].map(|a| row(&after, a)));
        // Nothing near.
        let best = rf(&after, SP_AT - 0x90 + 0x4C);
        if best == rf(&s, FARTHEST) {
            prop_assert_eq!((place, normal), (t.p, [0.0, 0.0, 1.0]));
            prop_assert_eq!(word(&after, KEPT), word(&s, KEPT));
            return Ok(());
        }
        // Without room for them all the list has words that nothing wrote.
        if (places as i32) <= 9 {
            return Ok(());
        }
        // The nodes with matrices on the way down, then 0.
        let way: Vec<u32> = (0..).map(|i| word(&after, KEPT + 4 * i)).take_while(|&n| n != 0).collect();
        prop_assert!(way.len() <= 8);
        let way: Vec<usize> = way.iter().map(|&n| ((n - TREE) / 0x1000) as usize).collect();
        for (i, &k) in way.iter().enumerate() {
            prop_assert!(matches!(t.branches[k].kind, 0xD064 | 0xD065));
            let mut up = k;
            while i > 0 && up != way[i - 1] {
                prop_assert!(up > 0, "{:?}", way);
                up = t.parent(up);
            }
        }
        // The place is one in the last node's own coordinates: back through the
        // matrices it is as far from the point as kept.
        let mut mat = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0];
        for &k in &way {
            mat = before(t.own(k), &mat);
        }
        let m = |i: usize, j: usize| mat[3 * i + j];
        let det = m(0, 0) * (m(1, 1) * m(2, 2) - m(1, 2) * m(2, 1)) - m(0, 1) * (m(1, 0) * m(2, 2) - m(1, 2) * m(2, 0)) + m(0, 2) * (m(1, 0) * m(2, 1) - m(1, 1) * m(2, 0));
        if det.abs() > 0.1 {
            let q = times(place, &mat, 1.0);
            let far = [0, 1, 2].map(|j| q[j] - t.p[j]).into_iter().map(|x| x * x).sum::<f32>();
            prop_assert!((far - best).abs() <= 1.0e-2 * best.max(10.0), "{} {}", far, best);
        }
    }
}
