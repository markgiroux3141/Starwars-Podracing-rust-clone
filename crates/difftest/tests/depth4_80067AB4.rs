//! A pod's lean (func_80067AB4), its hit (func_8006A3EC) and its engine
//! sound's pitch (func_8006FA08), game::misc. Recompiled C
//! vs Rust with the callees as C. The models replay the callees' C on a copy
//! of the state in the same order with the same arguments (and the s
//! registers the port holds), adding the functions' own loads and stores;
//! whole RDRAM (and the registers `compare` checks) is compared.

// Tests are named after the functions (func_80067AB4), capitals included.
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

const POD: u32 = 0x8036_0000;

// ---- func_80067AB4: a pod's lean ----

const NORMAL: u32 = 0x8036_3000;
const ANGLES: u32 = 0x8036_3100;
const OFF: u32 = 0x800A_D4E0;

/// The state after, and the parts done: the steering's, the tilt.
fn lean_model(s: &State) -> (State, [bool; 2]) {
    let fr = SP_AT - 0x48;
    let mut w = s.clone();
    saves(&mut w, s, 0x48, &[(0x34, RA), (0x30, S1), (0x2C, S0)]);
    let [o, n, q, r] = [A0, A1, A2, A3].map(|r| s.ctx.gpr[r] as u32);
    (w.ctx.gpr[S0], w.ctx.gpr[S1]) = (sext(o), sext(r));
    let free = word(s, o + 0x64) & 0x400 == 0;
    let (a, b) = (rf(s, o + 0x94), rf(s, o + 0xA4));
    if free {
        let z = rf(&w, r + 8) - rf(&w, o + 0x200);
        wf(&mut w, r + 8, z);
    }
    wr(&mut w, fr + 0x10, o + 0x194);
    wr(&mut w, fr + 0x14, q);
    wf(&mut w, fr + 0x18, a * 1.5);
    wf(&mut w, fr + 0x1C, (a + 2.0 * b) / 3.0);
    wr(&mut w, fr + 0x20, r);
    call_c(&mut w, 0x48, &[(A0, sext(o)), (A1, sext(n)), (A2, sext(o + 0x30)), (A3, sext(o + 0x20))], imports::func_80065E54);
    let mut done = [false; 2];
    if free {
        done[0] = true;
        let old = rf(&w, o + 0x200);
        let z = rf(&w, r + 8) + old;
        wf(&mut w, r + 8, z);
        wf(&mut w, fr + 0x10, if word(s, o + 0x60) & 0x80 != 0 { 300.0 } else { 70.0 });
        wf(&mut w, fr + 0x3C, old);
        let args = [0x1EC, 0x1F0, 0x74].map(|k| sext(word(&w, o + k)));
        call_c(&mut w, 0x48, &[(A0, sext(o + 0x200)), (A1, args[0]), (A2, args[1]), (A3, args[2])], imports::func_800334F4);
        let z = rf(&w, r + 8) - (rf(&w, o + 0x200) - old) * rf(&w, OFF);
        wf(&mut w, r + 8, z);
        let t = rf(&w, o + 0x208);
        if t != 0.0 {
            done[1] = true;
            let z = rf(&w, r + 8);
            wf(&mut w, r + 8, z + (t * 80.0 - z) * t.abs());
        }
    }
    let z = word(&w, r + 8);
    wr(&mut w, o + 0x204, z);
    (w, done)
}

#[derive(Clone, Debug)]
struct Lean {
    seed: u64,
    flags: [u32; 2],
    /// The pod's first three rows (from `+0x20`), the direction at `+0x194`,
    /// the normal, the angles.
    vectors: Vec<f32>,
    /// `[o + 0x74]`, `+0x94`, `+0xA4`, `+0x1EC`, `+0x200`, `+0x208`, `+0x2FC`,
    /// the argument.
    floats: [f32; 8],
    off: Option<f32>,
    dt: f64,
}

fn lean() -> BoxedStrategy<Lean> {
    let unit = prop_oneof![4 => -1.0f32..1.0, 1 => Just(1.0f32), 1 => Just(-0.5f32)];
    let few = |mask: u32| prop_oneof![3 => any::<u32>().prop_map(move |v| v & !mask), 1 => any::<u32>()];
    let away = prop_oneof![0.5f32..100.0, -100.0f32..-0.5];
    (
        any::<u64>(),
        (few(1 << 26), few(1 << 10)).prop_map(|(a, b)| [a, b]),
        (prop::collection::vec(unit, 18), prop::array::uniform3(-90.0f32..90.0)).prop_map(|(mut v, a)| {
            v.extend(a);
            v
        }),
        (away, -20.0f32..20.0, 20.5f32..60.0, -200.0f32..200.0, -80.0f32..80.0, prop_oneof![1 => Just(0.0f32), 1 => Just(-0.0f32), 4 => -1.0f32..1.0], -5.0f32..5.0, -60.0f32..60.0),
        prop_oneof![2 => Just(None), 1 => (-3.0f32..3.0).prop_map(Some)],
        prop_oneof![3 => 0.0f64..0.1, 1 => Just(0.0f64)],
    )
        .prop_map(|(seed, flags, vectors, (a, b, c, d, e, f, g, h), off, dt)| Lean { seed, flags, vectors, floats: [a, b, c, d, e, f, g, h], off, dt })
        .boxed()
}

fn put_lean(c: &Lean) -> State {
    let mut s = state(c.seed);
    s.randomise_memory(c.seed ^ 0x7AB4, POD, 0x400);
    s.randomise_memory(c.seed ^ 0x7AB5, SP_AT - 0x200, 0x200);
    let v = |k: usize| [c.vectors[3 * k], c.vectors[3 * k + 1], c.vectors[3 * k + 2]];
    for (k, a) in [POD + 0x20, POD + 0x30, POD + 0x40, POD + 0x194, NORMAL].into_iter().enumerate() {
        put3(&mut s, a, v(k));
    }
    // (The angles: x isn't read.)
    put3(&mut s, ANGLES, v(6));
    for (off, x) in [0x74, 0x94, 0xA4, 0x1EC, 0x200, 0x208, 0x2FC].into_iter().zip(c.floats) {
        wf(&mut s, POD + off, x);
    }
    wr(&mut s, POD + 0x60, c.flags[0]);
    wr(&mut s, POD + 0x64, c.flags[1]);
    if let Some(x) = c.off {
        wf(&mut s, OFF, x);
    }
    s.rdram.mem().write_f64(misc::FRAME_TIME, c.dt);
    (s.ctx.gpr[A0], s.ctx.gpr[A1], s.ctx.gpr[A2], s.ctx.gpr[A3]) = (sext(POD), sext(NORMAL), bits(c.floats[7]), sext(ANGLES));
    s
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1024))]

    /// Any attitude and ground, held or free, tilted or not.
    #[test]
    fn func_80067AB4(c in lean()) {
        let s = put_lean(&c);
        let (want, done) = lean_model(&s);
        let after = run("func_80067AB4", misc::func_80067AB4, &s)?;
        same_memory(&after, &want)?;
        prop_assert_eq!(done, [c.flags[1] & 0x400 == 0, c.flags[1] & 0x400 == 0 && c.floats[5] != 0.0]);
    }
}

// ---- func_8006A3EC: a pod hit ----

/// The registry of pools: a list of descriptors.
const REGISTRY: u32 = 0x800A_2170;
const LIST: u32 = 0x8037_0000;
const POOL: u32 = 0x8037_0100;
/// A function a pool can call back (`cb(elem, arg)`).
const CALLBACK: u32 = 0x8005_F31C;

fn hit_model(s: &State) -> State {
    let fr = SP_AT - 0x60;
    let o = s.ctx.gpr[A0] as u32;
    let mut w = s.clone();
    saves(&mut w, s, 0x60, &[(0x24, RA), (0x20, S0)]);
    w.ctx.gpr[S0] = sext(o);
    let v = o + 0x144;
    call_c(&mut w, 0x60, &[(A0, sext(fr + 0x54)), (A1, sext(o + 0x50)), (A2, bits(6.0)), (A3, sext(v))], imports::func_800155EC);
    let away = row(&w, v).map(|x| -x);
    put3(&mut w, fr + 0x48, away);
    wr(&mut w, fr + 0x14, 2);
    wr(&mut w, fr + 0x10, fr + 0x48);
    call_c(&mut w, 0x60, &[(A0, sext(o)), (A1, bits(0.2)), (A2, 0), (A3, sext(fr + 0x54))], imports::func_80067718);
    w.rdram.mem().write_bytes(fr + 0x28, b"HittVhLt");
    let x = word(&w, o + 0x150);
    wr(&mut w, fr + 0x30, x);
    call_c(&mut w, 0x60, &[(A0, sext(o)), (A1, sext(fr + 0x28))], imports::func_8003F99C);
    w
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(384))]

    /// Any hit; the pod's pool registered with a callback, without one, or
    /// not at all.
    #[test]
    fn func_8006A3EC(seed: u64, at in prop::array::uniform3(-500.0f32..500.0), v in prop::array::uniform3(prop_oneof![-20.0f32..-0.1, 0.1f32..20.0]), up in prop::array::uniform3(-1.0f32..1.0),
                     hurt in -10.0f32..10.0, fourth in prop::array::uniform3(-2.0f32..2.0), pool in prop_oneof![2 => Just(Some(CALLBACK)), 1 => Just(Some(0u32)), 1 => Just(None)], random: (bool, u32)) {
        let mut s = state(seed);
        s.randomise_memory(seed ^ 0xA3EC, POD, 0x2000);
        s.randomise_memory(seed ^ 0xA3ED, SP_AT - 0x300, 0x300);
        put3(&mut s, POD + 0x50, at);
        put3(&mut s, POD + 0x144, v);
        put3(&mut s, POD + 0x30, up);
        wf(&mut s, POD + 0x150, hurt);
        for (k, x) in fourth.into_iter().enumerate() {
            wf(&mut s, POD + 0x13D0 + 0x10 * k as u32 + 0xC, x);
        }
        wr(&mut s, POD, 0x5465_7374);
        s.rdram.mem().write_u16(POD + 6, 0);
        wr(&mut s, REGISTRY, LIST);
        wr(&mut s, LIST, if pool.is_some() { POOL } else { 0 });
        wr(&mut s, POOL, 0x5465_7374);
        wr(&mut s, POOL + 0x24, pool.unwrap_or(0));
        s.rdram.mem().write_u8(SEEDED, u8::from(random.0));
        wr(&mut s, RSTATE, random.1);
        s.ctx.gpr[A0] = sext(POD);
        let _count = hw::install_count(vec![random.1 ^ 0x77]);
        let want = hit_model(&s);
        let after = run("func_8006A3EC", misc::func_8006A3EC, &s)?;
        same_memory(&after, &want)?;
        prop_assert_eq!(word(&after, POD + 0x60), word(&s, POD + 0x60) | 0x2000_0000);
    }
}

// ---- func_8006FA08: the engine sound's pitch ----

const INFO: u32 = 0x8036_4000;
const VIEWS: u32 = 0x8011_B1BC;
const TOP: u32 = 0x800A_D7F0;
const SCALE: u32 = 0x800A_6700;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Way {
    Alone,
    Slow,
    Moving,
    Capped,
    Gears,
    Plain,
}

fn pitch_model(s: &State) -> (State, Way) {
    let o = s.ctx.gpr[A0] as u32;
    let mut w = s.clone();
    saves(&mut w, s, 0x20, &[(0x1C, RA), (0x18, S0)]);
    w.ctx.gpr[S0] = sext(o);
    let flags = word(s, o + 0x60);
    let way = if flags & 0x20 != 0 && word(s, word(s, o + 0x1E70) + 0xC) != 0 {
        wf(&mut w, o + 0x22C, 1.0);
        let used = (0..4).take_while(|k| word(s, VIEWS + 4 * k) != 0).count();
        let v = rf(s, o + 0x130);
        if used < 2 {
            Way::Alone
        } else if !(v > 0.0) {
            Way::Slow
        } else {
            let x = v * 100.0 / (rf(s, TOP) / rf(s, SCALE)) + 1.0;
            wf(&mut w, o + 0x22C, if x > 1.25 { 1.25 } else { x });
            if x > 1.25 { Way::Capped } else { Way::Moving }
        }
    } else if flags & 0x80 != 0 {
        call_c(&mut w, 0x20, &[(A0, sext(o))], imports::func_8006DB1C);
        Way::Gears
    } else {
        wf(&mut w, o + 0x22C, 1.0);
        Way::Plain
    };
    let x = word(&w, o + 0x22C);
    wr(&mut w, o + 0x1AC, x);
    (w, way)
}

#[derive(Clone, Debug)]
struct Pitch {
    seed: u64,
    flags: u32,
    views: u32,
    /// `[[o + 0x1E70] + 0xC]`.
    info: u32,
    /// `[o + 0x108]`, `+0x12C`, `+0x130`, `+0x134`, `+0x22C`, `+0x234`.
    x: [f32; 6],
    gear: [u32; 2],
    top: Option<f32>,
    scale: f32,
    dt: f64,
    random: (bool, u32),
}

fn pitch() -> BoxedStrategy<Pitch> {
    let speed = prop_oneof![4 => 0.0f32..10.0, 1 => Just(0.0f32), 1 => Just(-0.0f32), 1 => -10.0f32..0.0, 1 => 10.0f32..1000.0];
    (
        (any::<u64>(), prop_oneof![2 => any::<u32>(), 1 => any::<u32>().prop_map(|v| v | 0x20)], prop_oneof![1 => 0u32..16, 2 => Just(15u32)], prop_oneof![1 => Just(0u32), 3 => any::<u32>()]),
        (prop::array::uniform6(-50.0f32..50.0), speed, prop::array::uniform2(0u32..8)),
        (prop_oneof![2 => Just(None), 1 => (1.0f32..5000.0).prop_map(Some)], prop_oneof![0.1f32..4.0, Just(1.0f32)], 0.0f64..0.1, any::<(bool, u32)>()),
    )
        .prop_map(|((seed, flags, views, info), (mut x, speed, gear), (top, scale, dt, random))| {
            x[2] = speed;
            Pitch { seed, flags, views, info, x, gear, top, scale, dt, random }
        })
        .boxed()
}

fn pitch_check(c: &Pitch) -> Result<(State, Way), TestCaseError> {
    let mut s = state(c.seed);
    s.randomise_memory(c.seed ^ 0xFA08, POD, 0x2000);
    s.randomise_memory(c.seed ^ 0xFA09, INFO, 0x100);
    wr(&mut s, POD + 0x60, c.flags);
    wr(&mut s, POD + 0x1E70, INFO);
    wr(&mut s, INFO + 0xC, c.info);
    for k in 0..4 {
        wr(&mut s, VIEWS + 4 * k, c.views >> k & 1);
    }
    for (off, x) in [0x108, 0x12C, 0x130, 0x134, 0x22C, 0x234].into_iter().zip(c.x) {
        wf(&mut s, POD + off, x);
    }
    wr(&mut s, POD + 0x23C, c.gear[0]);
    wr(&mut s, POD + 0x238, c.gear[1]);
    if let Some(x) = c.top {
        wf(&mut s, TOP, x);
    }
    wf(&mut s, SCALE, c.scale);
    s.rdram.mem().write_f64(misc::FRAME_TIME, c.dt);
    s.rdram.mem().write_u8(SEEDED, u8::from(c.random.0));
    wr(&mut s, RSTATE, c.random.1);
    s.ctx.gpr[A0] = sext(POD);
    let _count = hw::install_count(vec![c.random.1 ^ 0x77]);
    let (want, way) = pitch_model(&s);
    let after = run("func_8006FA08", misc::func_8006FA08, &s)?;
    same_memory(&after, &want)?;
    Ok((after, way))
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1024))]

    /// A player's pod or not, with gears or not, any speed, none to four
    /// views.
    #[test]
    fn func_8006FA08(c in pitch()) {
        pitch_check(&c)?;
    }
}

/// Each way, and the cap's limit.
#[test]
fn func_8006FA08_ways() {
    let base = Pitch { seed: 3, flags: 0x20, views: 3, info: 1, x: [1.0, 1.0, 0.5, 1.0, 7.0, 1.0], gear: [3, 3], top: Some(400.0), scale: 2.0, dt: 0.01, random: (true, 5) };
    let at = |v: f32| [1.0, 1.0, v, 1.0, 7.0, 1.0];
    for (c, way, x) in [
        (Pitch { ..base.clone() }, Way::Moving, Some(1.25)),
        (Pitch { x: at(0.25), ..base.clone() }, Way::Moving, Some(1.125)),
        (Pitch { x: at(0.5f32.next_up()), ..base.clone() }, Way::Moving, Some(1.25)),
        (Pitch { x: at(0.51), ..base.clone() }, Way::Capped, Some(1.25)),
        (Pitch { views: 1, ..base.clone() }, Way::Alone, Some(1.0)),
        (Pitch { views: 13, ..base.clone() }, Way::Alone, Some(1.0)),
        (Pitch { x: at(0.0), ..base.clone() }, Way::Slow, Some(1.0)),
        (Pitch { info: 0, ..base.clone() }, Way::Plain, Some(1.0)),
        (Pitch { info: 0, flags: 0xA0, ..base.clone() }, Way::Gears, None),
        (Pitch { flags: 0x80, ..base.clone() }, Way::Gears, None),
        (Pitch { flags: 0xA0, ..base.clone() }, Way::Moving, Some(1.25)),
        (Pitch { flags: 0xFFFF_FF5F, ..base.clone() }, Way::Plain, Some(1.0)),
    ] {
        let (after, seen) = pitch_check(&c).unwrap();
        assert_eq!(seen, way, "{c:?}");
        assert_eq!(rf(&after, POD + 0x1AC).to_bits(), rf(&after, POD + 0x22C).to_bits());
        if let Some(x) = x {
            assert_eq!(rf(&after, POD + 0x1AC), x);
        }
    }
}
