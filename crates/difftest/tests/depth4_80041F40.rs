//! A view's camera behind its pod (func_80041F40), game::misc. Recompiled C
//! vs Rust with the callees as C. The model replays the callees' C on a copy
//! of the state in the same order with the same arguments (and the s
//! registers the port holds), adding the function's own loads and stores;
//! whole RDRAM (and the registers `compare` checks) is compared.

// Tests are named after the functions (func_80041F40), capitals included.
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

fn double(s: &State, a: u32) -> f64 {
    f64::from_bits(u64::from(word(s, a)) << 32 | u64::from(word(s, a + 4)))
}

// ---- func_80041F40: a view's camera behind its pod ----

const VIEW: u32 = 0x8036_0000;
const POD: u32 = 0x8036_1000;
const INFO: u32 = 0x8036_4000;
const KIND: u32 = 0x8036_4100;
/// The pods' records, 0x6C bytes each.
const RECORDS: u32 = 0x800A_5CA0;
/// The speed's range and rate (doubles), and the floats after them: with two
/// players, by the side (four), up when looking back (two).
const RANGE: [u32; 2] = [0x800A_AC68, 0x800A_AC70];
const K: [u32; 7] = [0x800A_AC78, 0x800A_AC7C, 0x800A_AC80, 0x800A_AC84, 0x800A_AC88, 0x800A_AC8C, 0x800A_AC90];
const PLAYERS: u32 = 0x8011_B1BC;
const SIDE: u32 = 0x800A_4ADC;
const F: u32 = 0x150;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Chased {
    /// Along the way, up, the point's height.
    reach: [f32; 3],
    /// The rise when heading down.
    rise: f32,
    roll: f32,
    turned: f32,
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[2] * b[2] + (a[0] * b[0] + a[1] * b[1])
}

fn chase_model(s: &State) -> (State, Chased) {
    let fr = SP_AT - F;
    let at = |k: u32| sext(fr + k);
    let mut w = s.clone();
    let mut seen = Chased::default();
    saves(&mut w, s, F, &[(0x1C, RA), (0x18, S0)]);
    let v = s.ctx.gpr[A0] as u32;
    let p = word(s, v + 0xF4);
    if p == 0 {
        return (w, seen);
    }
    w.ctx.gpr[S0] = sext(v);
    let copy = |w: &mut State, to: u32, from: u32| call_c(w, F, &[(A0, sext(to)), (A1, sext(from))], imports::func_800156DC);
    let copy3 = |w: &mut State, to: u32, from: u32| call_c(w, F, &[(A0, sext(to)), (A1, sext(from))], imports::func_80015288);
    let along = |w: &mut State, a: u32, by: f32, way: u32| call_c(w, F, &[(A0, sext(a)), (A1, sext(a)), (A2, bits(by)), (A3, sext(way))], imports::func_800155EC);
    let flags = word(s, p + 0x60);
    let wreck = flags & 0x20 != 0;
    let loose = flags & 0x600_0000 != 0;
    let eye = v + 0x254;
    wr(&mut w, fr + 0x140, u32::from(!wreck));
    let speed = rf(s, p + 0x1A0);
    if wreck && speed < 50.0 {
        wr(&mut w, fr + 0x14C, p);
        wr(&mut w, fr + 0x5C, 0);
        along(&mut w, eye, (-20.0 * double(s, misc::FRAME_TIME)) as f32, p + 0x30);
    }
    wr(&mut w, fr + 0x28, eye);
    wr(&mut w, fr + 0x144, u32::from(loose));
    wf(&mut w, v + 0x2B0, 100.0);
    let kind = word(s, word(s, word(s, p + 0x1E70) + 0x18));
    let rec = RECORDS.wrapping_add(kind.wrapping_mul(0x6C));
    let mut d = rf(s, rec + 0x4C);
    let mut h = (f64::from(rf(s, rec + 0x50)) + f64::from(rf(s, p + 0x19B4)) * 0.75) as f32;
    if loose {
        wf(&mut w, v + 0x148, d);
        wf(&mut w, v + 0x14C, h);
    }
    let mut a = h;
    if word(s, v + 0x7C) == 2 {
        d = if d * 2.0 > 30.0 { 30.0 } else { d * 2.0 };
        h = if h * 2.0 > 15.0 { 15.0 } else { h * 2.0 };
        a = 8.0;
    }
    let c = (f64::from(speed - 200.0) / double(s, RANGE[0])) as f32;
    let c = if c < 0.0 { 0.0 } else if c > 1.0 { 1.0 } else { c };
    let by = (f64::from(c) * double(s, RANGE[1]) + 0.75) as f32;
    (d, h, a) = (d * by, h * by, a * by);
    wf(&mut w, fr + 0xA0, a);
    wr(&mut w, fr + 0x14C, p);
    wr(&mut w, fr + 0x5C, u32::from(!loose));
    call_c(&mut w, F, &[], imports::func_80051FF4);
    if w.ctx.gpr[V0] == 2 {
        d *= rf(s, K[0]);
    }
    let (q, e) = (row(&w, v + 0x294), row(&w, eye));
    put3(&mut w, fr + 0x48, [q[0] - e[0], q[1] - e[1], q[2] - e[2]]);
    call_c(&mut w, F, &[(A0, at(0x48))], imports::func_800154D0);
    d *= (1.0 - dot(row(&w, p + 0x30), row(&w, fr + 0x48))) * 0.5 + 1.0;
    if !loose {
        d = (rf(&w, v + 0x148) + d) * 0.5;
        h = (rf(&w, v + 0x14C) + h) * 0.5;
        wf(&mut w, v + 0x148, d);
        wf(&mut w, v + 0x14C, h);
    }
    seen.reach = [d, h, a];
    wf(&mut w, fr + 0xA8, d);
    wf(&mut w, fr + 0xA4, h);
    copy(&mut w, fr + 0xC0, p + 0x20);
    let z = rf(&w, fr + 0xF8) + rf(s, p + 0x250);
    wf(&mut w, fr + 0xF8, z);
    copy(&mut w, fr + 0x100, fr + 0xC0);
    call_c(&mut w, F, &[(A0, at(0xB4)), (A1, sext(eye)), (A2, at(0x130))], imports::func_8001535C);
    if loose {
        let up = dot(row(&w, fr + 0xB4), row(&w, fr + 0xE0));
        along(&mut w, fr + 0xB4, -up, fr + 0xE0);
        call_c(&mut w, F, &[(A0, at(0xB4))], imports::func_800153C0);
        call_c(&mut w, F, &[(A0, at(0xB4))], imports::func_800154D0);
        along(&mut w, fr + 0x130, d, fr + 0xB4);
        along(&mut w, fr + 0x130, h, fr + 0xE0);
        copy3(&mut w, fr + 0x90, fr + 0x130);
        let q = row(&w, fr + 0xF0);
        put3(&mut w, fr + 0x84, q);
        along(&mut w, fr + 0x84, a, fr + 0xE0);
    } else {
        wf(&mut w, fr + 0xBC, 0.0);
        call_c(&mut w, F, &[(A0, at(0xB4))], imports::func_800153C0);
        call_c(&mut w, F, &[(A0, at(0xB4))], imports::func_800154D0);
        if wreck {
            along(&mut w, fr + 0x130, d, fr + 0xB4);
        } else {
            let side = word(s, SIDE);
            let (off, k, sign) = match side {
                0 => (0, 1, 1.0),
                1 => (4, 2, 1.0),
                2 => (0, 3, -1.0),
                _ => (4, 4, -1.0),
            };
            let x = rf(&w, fr + 0x130 + off) + d * rf(s, K[k]) * sign;
            wf(&mut w, fr + 0x130 + off, x);
        }
        let z = rf(&w, fr + 0x138) + h;
        wf(&mut w, fr + 0x138, z);
        copy3(&mut w, fr + 0x90, fr + 0x130);
        let q = row(&w, fr + 0xF0);
        put3(&mut w, fr + 0x84, [q[0], q[1], q[2] + a]);
        along(&mut w, fr + 0x84, (f64::from(rf(s, p + 0x1E8)) * 20.0) as f32, fr + 0xD0);
        let z = rf(&w, fr + 0xD8);
        if z < 0.0 {
            let up = z * (30.0 * z);
            seen.rise = if up > 20.0 { 20.0 } else { up };
            let z = rf(&w, fr + 0x98) + seen.rise;
            wf(&mut w, fr + 0x98, z);
        }
    }
    call_c(&mut w, F, &[(A0, sext(p + 0x20)), (A1, at(0x60))], imports::func_80016F0C);
    let turned = rf(&w, fr + 0x74);
    let r = turned / 180.0;
    let roll = if loose {
        r * 180.0
    } else {
        let cube = r * r * r * 180.0;
        let part = f64::from(turned) * 0.25;
        if f64::from(cube).abs() <= part.abs() { part as f32 } else { cube }
    };
    (seen.roll, seen.turned) = (roll, turned);
    call_c(&mut w, F, &[(A0, at(0x100)), (A1, 0), (A2, 0), (A3, bits(roll))], imports::func_8001745C);
    copy3(&mut w, fr + 0x130, fr + 0x90);
    copy(&mut w, v + 0x224, fr + 0x100);
    copy(&mut w, fr + 0x100, p + 0x20);
    copy3(&mut w, fr + 0x130, fr + 0x84);
    copy(&mut w, v + 0x264, fr + 0x100);
    for (from, to) in [(0x224, 0x20), (0x264, 0x108)] {
        for k in 0..16 {
            let x = word(&w, v + from + 4 * k);
            wr(&mut w, v + to + 4 * k, x);
        }
    }
    if flags & 0x10_0000 != 0 {
        copy(&mut w, fr + 0xC0, p + 0x20);
        let z = rf(&w, fr + 0xF8) + rf(s, p + 0x250);
        wf(&mut w, fr + 0xF8, z);
        copy(&mut w, v + 0x20, fr + 0xC0);
        copy(&mut w, v + 0x108, fr + 0xC0);
        for row in [0x30, 0x20] {
            call_c(&mut w, F, &[(A0, sext(v + row)), (A1, bits(-1.0)), (A2, sext(v + row))], imports::func_800155C0);
        }
        wr(&mut w, fr + 0x30, v + 0x138);
        wr(&mut w, fr + 0x2C, v + 0x50);
        let size = rf(s, p + 0xA8);
        along(&mut w, v + 0x138, -1.0, fr + 0xD0);
        along(&mut w, v + 0x50, size + size, fr + 0xD0);
        along(&mut w, v + 0x138, size * rf(s, K[5]), fr + 0xE0);
        // The C has the place in s0 by now.
        w.ctx.gpr[S0] = sext(v + 0x50);
        along(&mut w, v + 0x50, size * rf(s, K[6]), fr + 0xE0);
    }
    (w, seen)
}

#[derive(Clone, Debug)]
struct Chase {
    seed: u64,
    /// Bits 5, 20, 25, 26 of the pod's flags.
    flags: [bool; 4],
    mode: u32,
    speed: f32,
    angles: [f32; 3],
    place: [f32; 3],
    /// From the pod to the camera, from the camera to the last point.
    eye: [f32; 3],
    look: [f32; 3],
    /// `[p + 0x250]`, `+0x19B4`, `+0x1E8`, `+0xA8`, `[v + 0x148]`, `+0x14C`.
    x: [f32; 6],
    kind: u32,
    players: u32,
    side: u32,
    dt: f64,
    k: Option<([f64; 2], [f32; 7])>,
}

fn chase() -> BoxedStrategy<Chase> {
    let angle = || prop_oneof![5 => -180.0f32..180.0, 1 => prop::sample::select(vec![0.0f32, 90.0, -90.0, 180.0, 45.0]), 2 => -10.0f32..10.0];
    let speed = prop_oneof![2 => 0.0f32..100.0, 2 => 100.0f32..900.0, 1 => prop::sample::select(vec![0.0f32, 50.0, 200.0])];
    (
        (any::<u64>(), (prop::bool::weighted(0.4), prop::bool::weighted(0.3), prop::bool::weighted(0.2), prop::bool::weighted(0.2)).prop_map(|(a, b, c, d)| [a, b, c, d]), prop_oneof![1 => Just(2u32), 2 => 0u32..5]),
        (speed, prop::array::uniform3(angle()), prop::array::uniform3(-5000.0f32..5000.0), prop::array::uniform3(-40.0f32..40.0), prop::array::uniform3(-60.0f32..60.0)),
        (prop::array::uniform6(-10.0f32..10.0), 0u32..23, 0u32..5, 0u32..5, prop_oneof![3 => 0.0f64..0.1, 1 => Just(0.0f64)]),
        prop::option::weighted(0.3, (prop::array::uniform2(0.5f64..800.0), prop::array::uniform7(-2.0f32..2.0))),
    )
        .prop_map(|((seed, flags, mode), (speed, angles, place, eye, look), (x, kind, players, side, dt), k)| Chase { seed, flags, mode, speed, angles, place, eye, look, x, kind, players, side, dt, k })
        .boxed()
}

fn chase_state(c: &Chase) -> State {
    let mut s = state(c.seed);
    s.randomise_memory(c.seed ^ 0x1F40, VIEW, 0x300);
    s.randomise_memory(c.seed ^ 0x1F41, POD, 0x1E80);
    s.randomise_memory(c.seed ^ 0x1F42, SP_AT - 0x400, 0x400);
    s.randomise_memory(c.seed ^ 0x1F43, INFO, 0x200);
    // The pod's matrix, as the game makes it.
    let mut t = s.clone();
    let [a, b, r] = c.angles.map(bits);
    call_c(&mut t, 0x100, &[(A0, sext(POD + 0x20)), (A1, a), (A2, b), (A3, r)], imports::func_8001745C);
    for k in 0..16 {
        wr(&mut s, POD + 0x20 + 4 * k, word(&t, POD + 0x20 + 4 * k));
    }
    put3(&mut s, POD + 0x50, c.place);
    let eye = [0, 1, 2].map(|k| c.place[k] + c.eye[k]);
    put3(&mut s, VIEW + 0x254, eye);
    put3(&mut s, VIEW + 0x294, [0, 1, 2].map(|k| eye[k] + c.look[k]));
    let mut flags = word(&s, POD + 0x60);
    for (on, bit) in c.flags.into_iter().zip([5, 20, 25, 26]) {
        flags = flags & !(1 << bit) | u32::from(on) << bit;
    }
    wr(&mut s, POD + 0x60, flags);
    for (a, x) in [(POD + 0x250, c.x[0]), (POD + 0x19B4, c.x[1]), (POD + 0x1E8, c.x[2]), (POD + 0xA8, c.x[3]), (VIEW + 0x148, c.x[4]), (VIEW + 0x14C, c.x[5]), (POD + 0x1A0, c.speed)] {
        wf(&mut s, a, x);
    }
    for (a, v) in [(VIEW + 0xF4, POD), (VIEW + 0x7C, c.mode), (POD + 0x1E70, INFO), (INFO + 0x18, KIND), (KIND, c.kind), (SIDE, c.side)] {
        wr(&mut s, a, v);
    }
    for k in 0..4 {
        wr(&mut s, PLAYERS + 4 * k, u32::from(k < c.players));
    }
    s.rdram.mem().write_f64(misc::FRAME_TIME, c.dt);
    if let Some((range, k)) = c.k {
        for (a, x) in RANGE.into_iter().zip(range) {
            s.rdram.mem().write_f64(a, x);
        }
        for (a, x) in K.into_iter().zip(k) {
            wf(&mut s, a, x);
        }
    }
    s.ctx.gpr[A0] = sext(VIEW);
    s
}

fn chase_check(c: &Chase) -> Result<(State, Chased), TestCaseError> {
    let s = chase_state(c);
    let (want, seen) = chase_model(&s);
    let after = run("func_80041F40", misc::func_80041F40, &s)?;
    same_memory(&after, &want)?;
    Ok((after, seen))
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1024))]

    /// Any pose of the pod, the camera and the last point near it, wrecked,
    /// loose, looking back or none, each kind of pod, number of players and
    /// side; the ROM's constants or others.
    #[test]
    fn func_80041F40(c in chase()) {
        chase_check(&c)?;
    }
}

fn still() -> Chase {
    Chase {
        seed: 6,
        flags: [false; 4],
        mode: 0,
        speed: 0.0,
        angles: [0.0; 3],
        place: [100.0, 200.0, 300.0],
        eye: [0.0, -20.0, 5.0],
        look: [0.0, 20.0, 0.0],
        x: [2.0, 4.0, 0.5, 3.0, 10.0, 6.0],
        kind: 0,
        players: 1,
        side: 1,
        dt: 0.05,
        k: Some(([400.0, 0.5], [0.5, 1.0, -1.0, 2.0, 0.25, 0.75, 1.25])),
    }
}

/// The distance and heights by hand: the speed's range, the doubling and its
/// limits, two players, the way looked.
#[test]
fn func_80041F40_reach() {
    let base = still();
    let reach = |c: &Chase, rec: [f32; 2]| {
        let mut s = chase_state(c);
        wf(&mut s, RECORDS + 0x4C, rec[0]);
        wf(&mut s, RECORDS + 0x50, rec[1]);
        let (want, seen) = chase_model(&s);
        same_memory(&run("func_80041F40", misc::func_80041F40, &s).unwrap(), &want).unwrap();
        seen.reach
    };
    // 0.75 of 16 and 5 + 3, then the means with 10 and 6.
    assert_eq!(reach(&base, [16.0, 5.0]), [11.0, 6.0, 6.0]);
    for (speed, by) in [(200.0f32, 0.75f32), (400.0, 1.0), (600.0, 1.25), (700.0, 1.25), (100.0, 0.75)] {
        assert_eq!(reach(&Chase { speed, ..base.clone() }, [16.0, 5.0]), [(16.0 * by + 10.0) / 2.0, (8.0 * by + 6.0) / 2.0, 8.0 * by], "{speed}");
    }
    let two = Chase { mode: 2, speed: 400.0, flags: [false, false, true, false], ..base.clone() };
    assert_eq!(reach(&two, [12.0, 4.0]), [24.0, 14.0, 8.0]);
    assert_eq!(reach(&two, [15.0, 4.5]), [30.0, 15.0, 8.0]);
    assert_eq!(reach(&two, [15.5, 5.0]), [30.0, 15.0, 8.0]);
    assert_eq!(reach(&Chase { players: 2, ..two.clone() }, [12.0, 4.0]), [12.0, 14.0, 8.0]);
    assert_eq!(reach(&Chase { players: 3, ..two.clone() }, [12.0, 4.0]), [24.0, 14.0, 8.0]);
    // Looking the other way: twice as far.
    assert_eq!(reach(&Chase { look: [0.0, -20.0, 0.0], ..two }, [12.0, 4.0]), [48.0, 14.0, 8.0]);
}

/// The rolls and rises by hand, and each side's place.
#[test]
fn func_80041F40_ways() {
    let base = still();
    // Up to half a turn the quarter is larger than the cube.
    for (roll, by) in [(40.0f32, 10.0f32), (-40.0, -10.0), (80.0, 20.0), (120.0, 120.0 * 4.0 / 9.0), (-120.0, -120.0 * 4.0 / 9.0)] {
        let (_, seen) = chase_check(&Chase { angles: [0.0, 0.0, roll], ..base.clone() }).unwrap();
        assert!((seen.roll - by).abs() < 0.1, "{roll}: {seen:?}");
        let (_, seen) = chase_check(&Chase { angles: [0.0, 0.0, roll], flags: [false, false, false, true], ..base.clone() }).unwrap();
        assert!((seen.roll - roll).abs() < 0.1, "{roll}: {seen:?}");
    }
    for (pitch, some) in [(10.0f32, false), (-10.0, true), (-60.0, true)] {
        let (_, seen) = chase_check(&Chase { angles: [0.0, pitch, 0.0], ..base.clone() }).unwrap();
        assert_eq!(seen.rise > 0.0, some, "{pitch}: {seen:?}");
    }
    let (_, seen) = chase_check(&Chase { angles: [0.0, -60.0, 0.0], ..base.clone() }).unwrap();
    assert_eq!(seen.rise, 20.0);
    for (side, x, y) in [(0u32, 1.0f32, 0.0f32), (1, 0.0, -1.0), (2, -2.0, 0.0), (3, 0.0, -0.25), (4, 0.0, -0.25), (u32::MAX, 0.0, -0.25)] {
        let (after, seen) = chase_check(&Chase { side, ..base.clone() }).unwrap();
        let d = seen.reach[0];
        assert_eq!(row(&after, VIEW + 0x254), [100.0 + d * x, 200.0 + d * y, 302.0 + seen.reach[1]], "{side}");
    }
}

/// No pod: nothing.
#[test]
fn func_80041F40_none() {
    // (Odd and even seeds: a return address that is canonical and one that isn't.)
    for seed in [8, 9] {
        let mut s = chase_state(&Chase { seed, ..still() });
        let check = |s: &State| same_memory(&run("func_80041F40", misc::func_80041F40, s).unwrap(), &chase_model(s).0).unwrap();
        // A pod with no flag at all, then no pod.
        wr(&mut s, POD + 0x60, 0);
        check(&s);
        wr(&mut s, VIEW + 0xF4, 0);
        check(&s);
    }
}
