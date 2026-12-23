//! An animation object's rotation on its node (func_8000630C), a camera
//! turned to its target (func_80028D60) and a part turned and scaled in
//! place (func_80033780), game::misc. Recompiled C vs Rust with the callees as C.
//! The models replay the callees' C on a copy of the state in the same
//! order with the same arguments (and the s registers the port holds),
//! adding the functions' own loads and stores; whole RDRAM (and the
//! registers `compare` checks) is compared.

// Tests are named after the functions (func_8000630C), capitals included.
#![allow(non_snake_case)]

use difftest::rom::baserom;
use difftest::{compare, State};
use game::imports;
use game::recomp::{reg::*, RecompFn};
use game::misc;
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
        // A non-canonical `ra` (garbage in the high half): the frame's
        // `sw`/`lw` gives back the sign-extended low word.
        s.ctx.gpr[RA] ^= 0x5A5A_0000_0000_0000;
    }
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

fn wd(s: &mut State, a: u32, v: f64) {
    s.rdram.mem().write_f64(a, v);
}

fn rf(s: &State, a: u32) -> f32 {
    f32::from_bits(word(s, a))
}

fn put3(s: &mut State, a: u32, v: [f32; 3]) {
    for (k, x) in v.iter().enumerate() {
        wf(s, a + 4 * k as u32, *x);
    }
}

fn call_c(w: &mut State, frame: u32, args: &[(usize, u64)], f: RecompFn) -> u64 {
    for &(r, v) in args {
        w.ctx.gpr[r] = v;
    }
    w.ctx.gpr[SP] = sext(SP_AT - frame);
    w.run(f);
    w.ctx.gpr[V0]
}

/// A callee taking its float argument in `f12`.
fn call_f(w: &mut State, frame: u32, x: f32, args: &[(usize, u64)], f: RecompFn) {
    w.ctx.fpr[12].set_fl(x);
    call_c(w, frame, args, f);
}

fn saves(w: &mut State, s: &State, frame: u32, regs: &[(u32, usize)]) {
    for &(off, r) in regs {
        wr(w, SP_AT - frame + off, s.ctx.gpr[r] as u32);
    }
}

fn fin() -> BoxedStrategy<f32> {
    prop_oneof![
        4 => -100.0f32..100.0,
        3 => -1.0f32..1.0,
        2 => (-4i32..=4).prop_map(|n| n as f32),
        1 => Just(-0.0f32),
        1 => (1u32..0x0080_0000).prop_map(f32::from_bits),
    ]
    .boxed()
}

fn bits(x: f32) -> u64 {
    sext(x.to_bits())
}

// ---- func_8000630C: a rotation track applied to a node ----

const OBJ: u32 = 0x8030_0000;
const KEYS: u32 = 0x8030_0200;
const VALS: u32 = 0x8030_0400;
const NODE: u32 = 0x8030_0800;
const FR: u32 = SP_AT - 0x120;
/// The doubles a still angle lies between.
const STILL_ABOVE: u32 = 0x800A_8140;
const STILL_BELOW: u32 = 0x800A_8148;

#[derive(Clone, Debug)]
struct Turn {
    seed: u64,
    keys: Vec<f32>,
    /// Axis and angle.
    vals: Vec<[f32; 4]>,
    /// Time and key, now and before the blend (an integer).
    now: (f32, usize),
    old: (i32, usize),
    blend: bool,
    part: f32,
    node: bool,
    m: [f32; 12],
}

/// An axis the rotation takes: of unit length.
fn axis() -> BoxedStrategy<[f32; 3]> {
    prop_oneof![
        4 => prop::array::uniform3(-1.0f32..1.0).prop_filter_map("a length", |v| {
            let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
            (l > 0.1).then(|| v.map(|x| x / l))
        }),
        1 => prop::sample::select(vec![[1.0f32, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [0.0, 0.0, -1.0]]),
    ]
    .boxed()
}

fn turn() -> BoxedStrategy<Turn> {
    let angle = prop_oneof![6 => -360.0f32..360.0, 2 => Just(0.0f32), 1 => -0.01f32..0.01, 1 => Just(180.0f32)];
    let value = (axis(), angle).prop_map(|(a, g)| [a[0], a[1], a[2], g]);
    (
        (any::<u64>(), prop::collection::vec(0.0f32..40.0, 4), prop::collection::vec(value, 5)),
        (-2.0f32..42.0, 0usize..3, -2i32..42, 0usize..3),
        (any::<bool>(), prop_oneof![4 => 0.0f32..1.0, 1 => Just(0.0f32), 1 => Just(1.0f32)], prop::bool::weighted(0.9)),
        prop::array::uniform12(fin()),
    )
        .prop_map(|((seed, mut keys, vals), (x, i, ox, oi), (blend, part, node), m)| {
            keys.sort_by(f32::total_cmp);
            Turn { seed, keys, vals, now: (x, i), old: (ox, oi), blend, part, node, m }
        })
        .boxed()
}

fn put_turn(t: &Turn) -> State {
    let mut s = state(t.seed);
    s.randomise_memory(t.seed ^ 0x630C, OBJ, 0x200);
    s.randomise_memory(t.seed ^ 0x630D, NODE, 0x80);
    for (k, &x) in t.keys.iter().enumerate() {
        wf(&mut s, KEYS + 4 * k as u32, x);
    }
    for (k, &x) in t.vals.concat().iter().enumerate() {
        wf(&mut s, VALS + 4 * k as u32, x);
    }
    for (k, &x) in t.m.iter().enumerate() {
        wf(&mut s, NODE + 0x1C + 4 * k as u32, x);
    }
    let flags = word(&s, OBJ + 0x100) & !0x2000_0000;
    let words = [
        (0x100, flags | if t.blend { 0x2000_0000 } else { 0 }),
        (0x114, t.now.0.to_bits()),
        (0x118, t.now.1 as u32),
        (0xEC, t.old.0 as u32),
        (0xE8, t.old.1 as u32),
        (0xE4, t.part.to_bits()),
        (0x11C, KEYS),
        (0x120, VALS),
        (0x124, if t.node { NODE } else { 0 }),
    ];
    for (off, v) in words {
        wr(&mut s, OBJ + off, v);
    }
    s.ctx.gpr[A0] = sext(OBJ);
    s
}

#[derive(Clone, Copy, Default, Debug)]
struct Turned {
    blended: u32,
    still: u32,
    turned: u32,
}

fn turn_model(s: &State, seen: &mut Turned) -> State {
    let mut w = s.clone();
    saves(&mut w, s, 0x120, &[(0x24, RA), (0x20, S0)]);
    w.ctx.gpr[S0] = sext(OBJ);
    let at = |off: u32| sext(FR + off);
    let field = |w: &State, off: u32| sext(word(w, OBJ + off));
    let args = [(A0, at(0x110)), (A1, sext(OBJ)), (A2, field(&w, 0x114)), (A3, field(&w, 0x118))];
    call_c(&mut w, 0x120, &args, imports::func_80005F54);
    if word(&w, OBJ + 0x100) & 0x2000_0000 != 0 {
        seen.blended += 1;
        let x = word(&w, OBJ + 0xEC) as i32 as f32;
        let args = [(A0, at(0x100)), (A1, sext(OBJ)), (A2, bits(x)), (A3, field(&w, 0xE8))];
        call_c(&mut w, 0x120, &args, imports::func_80005F54);
        call_c(&mut w, 0x120, &[(A0, at(0xE0)), (A1, at(0x100))], imports::func_80082B38);
        call_c(&mut w, 0x120, &[(A0, at(0xD0)), (A1, at(0x110))], imports::func_80082B38);
        let part = field(&w, 0xE4);
        call_c(&mut w, 0x120, &[(A0, at(0xE0)), (A1, at(0xD0)), (A2, part), (A3, at(0xF0))], imports::func_800827E0);
        call_c(&mut w, 0x120, &[(A0, at(0x110)), (A1, at(0xF0))], imports::func_800829F4);
    }
    let n = word(&w, OBJ + 0x124);
    if n == 0 {
        return w;
    }
    let [x, y, z, a] = [0x110, 0x114, 0x118, 0x11C].map(|o| sext(word(&w, FR + o)));
    let angle = f64::from(rf(&w, FR + 0x11C));
    if angle < double(&w, STILL_ABOVE) && double(&w, STILL_BELOW) < angle {
        seen.still += 1;
        call_c(&mut w, 0x120, &[(A0, sext(n)), (A1, 0), (A2, 0), (A3, 0)], imports::func_80017B34);
        return w;
    }
    seen.turned += 1;
    let parts = [(A0, at(0x90)), (A1, at(0x44)), (A2, at(0x50)), (A3, at(0x38))];
    call_c(&mut w, 0x120, &[(A0, sext(n)), (A1, at(0x90))], imports::func_80017C18);
    call_c(&mut w, 0x120, &parts, imports::func_80081814);
    wr(&mut w, FR + 0x10, z as u32);
    call_c(&mut w, 0x120, &[(A0, at(0x50)), (A1, a), (A2, x), (A3, y)], imports::func_800175E0);
    call_c(&mut w, 0x120, &parts, imports::func_80081948);
    call_c(&mut w, 0x120, &[(A0, sext(n)), (A1, at(0x90))], imports::func_80017BA8);
    w
}

fn double(s: &State, a: u32) -> f64 {
    f64::from_bits(u64::from(word(s, a)) << 32 | u64::from(word(s, a + 4)))
}

fn turn_check(s: &State, seen: &mut Turned) -> Result<State, TestCaseError> {
    let want = turn_model(s, seen);
    let after = run("func_8000630C", misc::func_8000630C, s)?;
    same_memory(&after, &want)?;
    Ok(after)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(768))]

    /// Times before, between and after four keys, now and at a blend's
    /// start; angles 0 and near it; nodes with any scale (0 included), or
    /// none.
    #[test]
    fn func_8000630C(t in turn()) {
        turn_check(&put_turn(&t), &mut Turned::default())?;
    }
}

fn plain_turn(angle: f32) -> Turn {
    Turn {
        seed: 5,
        keys: vec![1.0, 2.0, 3.0, 4.0],
        vals: vec![[0.0, 0.0, 1.0, angle], [0.0, 0.0, 1.0, 90.0], [0.0, 1.0, 0.0, 90.0], [1.0, 0.0, 0.0, 90.0], [1.0, 0.0, 0.0, 90.0]],
        now: (0.5, 0),
        old: (9, 2),
        blend: false,
        part: 0.25,
        node: true,
        m: [2.0, 0.0, 0.0, 0.0, 3.0, 0.0, 0.0, 0.0, 4.0, 5.0, 6.0, 7.0],
    }
}

/// The still angles: both limits themselves and the next doubles, as floats
/// (the limits written equal to the angle); the scale lost at a still
/// angle, kept at others.
#[test]
fn func_8000630C_still() {
    for (angle, above, below, still) in [
        (0.0f32, None, None, true),
        (0.5, Some(0.5f64), None, false),
        (0.5, Some(0.5f64.next_up()), None, true),
        (-0.5, None, Some(-0.5f64), false),
        (-0.5, None, Some((-0.5f64).next_down()), true),
        (90.0, None, None, false),
    ] {
        let mut s = put_turn(&plain_turn(angle));
        for (a, v) in [(STILL_ABOVE, above), (STILL_BELOW, below)] {
            if let Some(v) = v {
                wd(&mut s, a, v);
            }
        }
        let mut seen = Turned::default();
        let after = turn_check(&s, &mut seen).unwrap();
        assert_eq!(seen.still, u32::from(still), "{angle}");
        let l = [0, 4, 8].map(|k| rf(&after, NODE + 0x1C + k)).map(|x| x * x).iter().sum::<f32>().sqrt();
        assert!((l - if still { 1.0 } else { 2.0 }).abs() < 1.0e-3, "{angle}: {l}");
        assert_eq!([0x40, 0x44, 0x48].map(|k| rf(&after, NODE + k)), [5.0, 6.0, 7.0]);
    }
}

/// The flags' bits 0..29 all clear: no blend, whatever the top two are.
#[test]
fn func_8000630C_flags() {
    for flags in [0u32, 0x4000_0000, 0xC000_0000, 0x1FFF_FFFF] {
        let mut s = put_turn(&plain_turn(90.0));
        wr(&mut s, OBJ + 0x100, flags);
        let mut seen = Turned::default();
        turn_check(&s, &mut seen).unwrap();
        assert_eq!((seen.blended, seen.turned), (0, 1));
    }
}

/// A blend's old time is an integer: 9 is past the last key it is with.
#[test]
fn func_8000630C_blend() {
    let mut seen = Turned::default();
    for part in [0.0, 0.5, 1.0] {
        turn_check(&put_turn(&Turn { blend: true, part, ..plain_turn(90.0) }), &mut seen).unwrap();
    }
    assert_eq!((seen.blended, seen.turned), (3, 3));
}

// ---- func_80028D60: a camera turned to its target ----

const CAMERA: u32 = 0x8011_8D60;
const EYE: u32 = CAMERA + 0x30;
const TARGET: u32 = 0x8011_8E50;
/// The divisors of the two angle functions (pi in the ROM).
const ASIN_PI: u32 = 0x800A_87B8;
const ATAN_PI: u32 = 0x800A_87E0;

fn look_model(s: &State) -> (State, [f32; 2]) {
    let fr = SP_AT - 0x38;
    let mut w = s.clone();
    saves(&mut w, s, 0x38, &[(0x14, RA)]);
    call_c(&mut w, 0x38, &[(A0, sext(fr + 0x20)), (A1, sext(EYE))], imports::func_80015288);
    call_c(&mut w, 0x38, &[(A0, sext(fr + 0x2C)), (A1, sext(TARGET)), (A2, sext(EYE))], imports::func_8001535C);
    call_c(&mut w, 0x38, &[(A0, sext(fr + 0x2C))], imports::func_800154D0);
    let d = [0, 4, 8].map(|k| rf(&w, fr + 0x2C + k));
    w.ctx.fpr[14].set_fl(d[1]);
    call_f(&mut w, 0x38, -d[0], &[], imports::func_80014F54);
    let mut h = w.ctx.fpr[0].fl();
    wf(&mut w, fr + 0x1C, h);
    call_f(&mut w, 0x38, d[2], &[], imports::func_80014D4C);
    let p0 = w.ctx.fpr[0].fl();
    if h < 0.0 {
        h += 360.0;
    }
    if 360.0 < h {
        h -= 360.0;
    }
    let mut p = p0;
    if p0 < -90.0 {
        p = p0 + 180.0;
    }
    if 90.0 < p {
        p -= 180.0;
    }
    call_c(&mut w, 0x38, &[(A0, sext(CAMERA)), (A1, bits(h)), (A2, bits(p)), (A3, 0)], imports::func_8001745C);
    call_c(&mut w, 0x38, &[(A0, sext(EYE)), (A1, sext(fr + 0x20))], imports::func_80015288);
    (w, [h, p])
}

fn look_check(seed: u64, eye: [f32; 3], target: [f32; 3], pis: [Option<f64>; 2]) -> Result<[f32; 2], TestCaseError> {
    let mut s = state(seed);
    s.randomise_memory(seed ^ 0x28D6, CAMERA, 0x40);
    put3(&mut s, EYE, eye);
    put3(&mut s, TARGET, target);
    for (a, v) in [ATAN_PI, ASIN_PI].into_iter().zip(pis) {
        if let Some(v) = v {
            wd(&mut s, a, v);
        }
    }
    let (want, angles) = look_model(&s);
    let after = run("func_80028D60", misc::func_80028D60, &s)?;
    same_memory(&after, &want)?;
    prop_assert_eq!([0, 4, 8].map(|k| rf(&after, EYE + k)).map(f32::to_bits), eye.map(f32::to_bits));
    Ok(angles)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// Any directions (axes, none, straight up and down); the angle
    /// functions' divisors as in the ROM or smaller, so that the angles leave
    /// their ranges and every correction is made.
    #[test]
    fn func_80028D60(seed: u64, eye in prop::array::uniform3(fin()), target in prop::array::uniform3(fin()), same in prop::array::uniform3(prop::bool::weighted(0.2)),
                     pis in prop::array::uniform2(prop_oneof![1 => Just(None), 1 => (0.8f64..3.0).prop_map(Some), 1 => (0.2f64..0.8).prop_map(Some)])) {
        let target = core::array::from_fn(|k| if same[k] { eye[k] } else { target[k] });
        look_check(seed, eye, target, pis)?;
    }
}

/// Along the axes (heading, pitch), and the corrections' limits.
#[test]
fn func_80028D60_axes() {
    let go = |d: [f32; 3], pis| look_check(1, [0.0; 3], d, pis).unwrap();
    let close = |a: [f32; 2], b: [f32; 2]| assert!((a[0] - b[0]).abs() < 0.1 && (a[1] - b[1]).abs() < 0.1, "{a:?} {b:?}");
    close(go([0.0, 5.0, 0.0], [None; 2]), [0.0, 0.0]);
    close(go([5.0, 0.0, 0.0], [None; 2]), [270.0, 0.0]);
    close(go([-5.0, 0.0, 0.0], [None; 2]), [90.0, 0.0]);
    close(go([0.0, -5.0, 0.0], [None; 2]), [180.0, 0.0]);
    // A tiny negative heading (by a huge divisor) rounds up to 360, which
    // stays.
    assert_eq!(go([5.0, 5.0, 0.0], [Some(1.0e9), None])[0], 360.0);
    // Past 360 (by a small divisor) it comes back by a turn.
    for (d, div) in [([-5.0, -4.0, 0.0], 0.4), ([-5.0, -4.5, 1.0], 0.3), ([-3.0, -2.9, -1.0], 0.25)] {
        let h = go(d, [Some(div), None])[0];
        let a = (d[1] / d[0]).atan().to_degrees() * (std::f64::consts::PI / div) as f32;
        assert!(90.0 + a > 360.0 && (90.0 + a - 360.0 - h).abs() < 5.0, "{h} {a}");
    }
    assert_eq!(go([0.0, 0.0, 5.0], [None; 2])[1], 90.0);
    assert_eq!(go([0.0, 0.0, -5.0], [None; 2])[1], -90.0);
}

// ---- func_80033780: a part turned and scaled in place ----

const PART: u32 = 0x8030_1000;
const N: u32 = 0x8030_1100;
const Q: u32 = 0x8030_1200;

fn part_model(s: &State) -> State {
    let fr = SP_AT - 0xF0;
    let at = |off: u32| sext(fr + off);
    let mut w = s.clone();
    saves(&mut w, s, 0xF0, &[(0x24, RA), (0x20, S0)]);
    let o = s.ctx.gpr[A0] as u32;
    if o == 0 {
        return w;
    }
    let (n, q) = (word(&w, o), word(&w, o + 4));
    wr(&mut w, fr + 0x28, q);
    if n == 0 {
        return w;
    }
    w.ctx.gpr[S0] = sext(n);
    let (scale, h) = (s.ctx.gpr[A1] as u32, s.ctx.gpr[A2] as u32);
    wr(&mut w, fr + 0xF4, scale);
    call_c(&mut w, 0xF0, &[(A0, at(0xB0)), (A1, sext(h)), (A2, 0), (A3, 0)], imports::func_8001745C);
    wr(&mut w, fr + 0x10, fr + 0xB0);
    call_c(&mut w, 0xF0, &[(A0, at(0xB0)), (A1, sext(scale)), (A2, sext(scale)), (A3, sext(scale))], imports::func_80017918);
    call_c(&mut w, 0xF0, &[(A0, sext(n)), (A1, at(0x70))], imports::func_80017C18);
    call_c(&mut w, 0xF0, &[(A0, at(0xE0)), (A1, at(0xA0))], imports::func_80015288);
    if q != 0 {
        call_c(&mut w, 0xF0, &[(A0, sext(q)), (A1, at(0x30))], imports::func_80017C18);
        let y = rf(&w, fr + 0x64);
        call_c(&mut w, 0xF0, &[(A0, at(0xE0)), (A1, at(0xE0)), (A2, bits(y)), (A3, at(0x80))], imports::func_800155EC);
        call_c(&mut w, 0xF0, &[(A0, at(0xE0)), (A1, at(0xE0)), (A2, bits(-y)), (A3, at(0xC0))], imports::func_800155EC);
    }
    call_c(&mut w, 0xF0, &[(A0, sext(n)), (A1, at(0xB0))], imports::func_80017BA8);
    w
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// Any two nodes, scales and headings; the part, its node or its pivot
    /// null.
    #[test]
    fn func_80033780(seed: u64, a in prop::array::uniform12(fin()), b in prop::array::uniform12(fin()), scale in fin(), h in -720.0f32..720.0,
                     null in prop_oneof![6 => Just(0u8), 1 => 1u8..8]) {
        let mut s = state(seed);
        s.randomise_memory(seed ^ 0x3378, PART, 0x300);
        for k in 0..12 {
            wf(&mut s, N + 0x1C + 4 * k as u32, a[k]);
            wf(&mut s, Q + 0x1C + 4 * k as u32, b[k]);
        }
        let unless = |bit: u8, v: u32| if null & bit == 0 { v } else { 0 };
        wr(&mut s, PART, unless(1, N));
        wr(&mut s, PART + 4, unless(2, Q));
        s.ctx.gpr[A0] = sext(unless(4, PART));
        // The floats' registers with any upper half.
        s.ctx.gpr[A1] = u64::from(scale.to_bits()) | seed << 32;
        s.ctx.gpr[A2] = u64::from(h.to_bits()) | seed << 32;
        let want = part_model(&s);
        let after = run("func_80033780", misc::func_80033780, &s)?;
        same_memory(&after, &want)?;
    }
}
