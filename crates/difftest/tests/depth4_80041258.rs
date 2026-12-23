//! A view's camera swinging round its pod (func_80041258, game::misc).
//! Recompiled C vs Rust with the callees as C. The model replays the
//! callees' C on a copy of the state in the same order with the same
//! arguments (and the s registers the port holds), adding the function's own
//! loads and stores; whole RDRAM (and the registers `compare` checks) is
//! compared.

// Tests are named after the functions (func_80041258), capitals included.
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

const FRAME: u32 = 0x430;
const VIEW: u32 = 0x8036_0000;
const POD: u32 = 0x8036_1000;
const INFO: u32 = 0x8036_4000;
const KIND: u32 = 0x8036_4100;
const RECORDS: u32 = 0x800A_5CA0;
const WIDE: u32 = 0x800A_AC48;

fn double(s: &State, a: u32) -> f64 {
    f64::from_bits(u64::from(word(s, a)) << 32 | u64::from(word(s, a + 4)))
}

fn row(s: &State, a: u32) -> [f32; 3] {
    [rf(s, a), rf(s, a + 4), rf(s, a + 8)]
}

fn put3(s: &mut State, a: u32, v: [f32; 3]) {
    for (k, x) in v.into_iter().enumerate() {
        wf(s, a + 4 * k as u32, x);
    }
}

/// `x + by`, added in double.
fn plus(x: f32, by: f64) -> f32 {
    (f64::from(x) + by) as f32
}

/// The state after; the leg, `e`, the camera's place and what it looks at.
fn swing_model(s: &State) -> (State, Option<(u32, f32, [f32; 3], [f32; 3])>) {
    let fr = SP_AT - FRAME;
    let at = |off: u32| sext(fr + off);
    let o = s.ctx.gpr[A0] as u32;
    let v = word(s, o + 0xF4);
    let mut w = s.clone();
    saves(&mut w, s, FRAME, &[(0x1C, RA), (0x18, S0), (0x430, A0)]);
    wr(&mut w, fr + 0x38, 0);
    wf(&mut w, o + 0x2B0, -1.0);
    if v == 0 {
        return (w, None);
    }
    let copy = |w: &mut State, to: u32, from: u32| call_c(w, FRAME, &[(A0, sext(to)), (A1, sext(from))], imports::func_80015288);
    let place = |w: &mut State, p: u32| call_c(w, FRAME, &[(A0, sext(p)), (A1, sext(p)), (A2, at(0x58))], imports::func_80016CAC);
    let muladd = |w: &mut State, to: u32, p: u32, s: f32, q: u32| {
        call_c(w, FRAME, &[(A0, sext(to)), (A1, sext(p)), (A2, sext(s.to_bits())), (A3, sext(q))], imports::func_800155EC)
    };
    let angle = |w: &mut State, x: f32, y: Option<f32>, f: RecompFn| {
        w.ctx.fpr[12].set_fl(x);
        if let Some(y) = y {
            w.ctx.fpr[14].set_fl(y);
        }
        call_c(w, FRAME, &[], f);
        w.ctx.fpr[0].fl()
    };

    // The pod's matrix, the timer, the record.
    wr(&mut w, fr + 0x42C, v);
    call_c(&mut w, FRAME, &[(A0, at(0x58)), (A1, sext(v + 0x20))], imports::func_800156DC);
    let z = rf(&w, fr + 0x90) + rf(s, v + 0x250);
    wf(&mut w, fr + 0x90, z);
    let t = plus(rf(s, o + 0x70), double(s, misc::FRAME_TIME));
    wf(&mut w, o + 0x70, t);
    let kind = word(s, word(s, word(s, v + 0x1E70) + 0x18));
    let r = RECORDS + 0x6C * kind;
    w.ctx.gpr[S0] = sext(r);

    // A, B, C.
    let (a, b, c) = (fr + 0x420, fr + 0x414, fr + 0x408);
    for (p, from, by) in [(a, r, r + 0x18), (b, r + 0xC, r + 0x3C)] {
        copy(&mut w, p, from);
        call_c(&mut w, FRAME, &[(A0, sext(p)), (A1, sext(p)), (A2, sext(by))], imports::func_80015328);
    }
    let x = (f64::from(rf(&w, b)) * double(s, WIDE)) as f32;
    wf(&mut w, b, x);
    wr(&mut w, fr + 0x24, r + 0x48);
    copy(&mut w, c, r + 0x48);
    let [x, y, z] = row(&w, c);
    put3(&mut w, c, [x, -y, plus(z, f64::from(rf(s, v + 0x19B4)) * 0.75)]);
    w.ctx.gpr[S0] = sext(r + 0x48);
    call_c(&mut w, FRAME, &[(A0, sext(c)), (A1, sext(0.75f32.to_bits())), (A2, sext(c))], imports::func_800155C0);

    // The places and the looked-at points.
    let (places, looks) = (fr + 0x348, fr + 0x288);
    for i in 0..4 {
        let (p, l) = (places + 12 * i, looks + 12 * i);
        match i {
            1 => {
                wr(&mut w, fr + 0x20, p);
                wr(&mut w, fr + 0x34, 12);
            }
            2 | 3 => {
                w.ctx.gpr[S0] = sext(l);
                wr(&mut w, fr + 0x20, p);
            }
            _ => {}
        }
        copy(&mut w, p, [a, a, b, c][i as usize]);
        let [x, y, z] = row(&w, p);
        let mut moved = match i {
            0 => [plus(x, 2.0), plus(y, -2.0), plus(z, -1.0)],
            1 => [plus(x, -0.5), plus(y, 2.5), plus(z, -1.0)],
            2 => [x, y + 5.0, z + 0.5],
            _ => [x, y, z],
        };
        if kind == 14 && i == 0 {
            moved = [plus(moved[0], 2.0), plus(moved[1], -2.0), plus(moved[2], 4.0)];
        }
        if kind == 14 && i == 1 {
            moved = [moved[0], plus(moved[1], 2.0), plus(moved[2], 4.0)];
        }
        put3(&mut w, p, moved);
        place(&mut w, p);
        if i == 1 {
            w.ctx.gpr[S0] = sext(l);
        }
        if i < 3 {
            copy(&mut w, l, a);
            if i < 2 {
                let z = rf(&w, l + 8) - 2.0;
                wf(&mut w, l + 8, z);
            }
        } else {
            let z = word(&w, c + 8);
            call_c(&mut w, FRAME, &[(A0, sext(l)), (A1, 0), (A2, 0), (A3, sext(z))], imports::func_80015268);
        }
        place(&mut w, l);
    }

    // The leg.
    let t = f64::from(t);
    let (i, k) = match t {
        t if t < 3.0 => (0, (t / 3.0) as f32),
        t if t < 6.0 => (1, ((t - 3.0) / 3.0) as f32),
        t if t < 8.0 => (2, ((t - 6.0) * 0.5) as f32),
        _ => (2, 1.0),
    };
    wr(&mut w, fr + 0x38, u32::from(t >= 8.0));
    wr(&mut w, fr + 0x1C0, i);
    w.ctx.fpr[12].set_fl(k.clamp(0.0, 1.0) * 180.0 - 90.0);
    call_c(&mut w, FRAME, &[(A1, at(0x1B4)), (A2, at(0x1B0))], imports::func_80014CC0);
    let e = rf(&w, fr + 0x1B4) * 0.5 + 0.5;
    wf(&mut w, fr + 0x1B8, e);

    // L.
    let l = fr + 0x48;
    call_c(&mut w, FRAME, &[(A0, sext(l)), (A1, 0), (A2, 0), (A3, 0)], imports::func_80015268);
    wr(&mut w, fr + 0x34, 12 * i);
    let look = looks + 12 * i;
    w.ctx.gpr[S0] = sext(look);
    muladd(&mut w, l, l, (1.0 - f64::from(e)) as f32, look);
    muladd(&mut w, l, l, e, look + 12);

    // The directions, lengths, headings, pitches.
    let dir = [fr + 0x1C8, fr + 0x1D4];
    w.ctx.gpr[S0] = sext(dir[0]);
    let from = places + 12 * i;
    wr(&mut w, fr + 0x20, from);
    for k in 0..2 {
        call_c(&mut w, FRAME, &[(A0, sext(dir[k])), (A1, sext(from + 12 * k as u32)), (A2, sext(l))], imports::func_8001535C);
    }
    let len = dir.map(|d| {
        call_c(&mut w, FRAME, &[(A0, sext(d))], imports::func_800154D0);
        w.ctx.fpr[0].fl()
    });
    let d = dir.map(|d| row(&w, d));
    let heading = d.map(|[x, y, _]| angle(&mut w, -x, Some(y), imports::func_80014F54));
    let pitch = d.map(|[_, _, z]| angle(&mut w, z, None, imports::func_80014D4C));
    for (off, v) in [(0x170, len), (0x130, heading), (0xF0, pitch)] {
        wf(&mut w, fr + off, v[0]);
        wf(&mut w, fr + off + 4, v[1]);
    }
    let [h, p, n] = [heading, pitch, len].map(|[a, b]| a + (b - a) * e);
    wf(&mut w, fr + 0xE4, n);
    let mat = fr + 0x98;
    w.ctx.gpr[S0] = sext(mat);
    call_c(&mut w, FRAME, &[(A0, sext(mat)), (A1, sext(h.to_bits())), (A2, sext(p.to_bits())), (A3, 0)], imports::func_8001745C);
    muladd(&mut w, fr + 0x3C, l, n, mat + 0x10);
    for (from, to) in [(fr + 0x3C, o + 0x20), (l, o + 0x108)] {
        call_c(&mut w, FRAME, &[(A0, sext(mat))], imports::func_80017874);
        copy(&mut w, mat + 0x30, from);
        call_c(&mut w, FRAME, &[(A0, sext(to)), (A1, sext(mat))], imports::func_800156DC);
    }
    let out = (i, e, row(&w, fr + 0x3C), row(&w, l));
    if t >= 8.0 {
        call_c(&mut w, FRAME, &[(A0, sext(o)), (A1, 1)], imports::func_8004110C);
    }
    (w, Some(out))
}

#[derive(Clone, Debug)]
struct Swing {
    seed: u64,
    pod: bool,
    kind: u32,
    timer: f32,
    dt: f64,
    /// The pod's matrix, its rise and length, then a record.
    floats: Vec<f32>,
    own_record: bool,
    wide: Option<f64>,
}

fn swing() -> BoxedStrategy<Swing> {
    let x = prop_oneof![5 => -60.0f32..60.0, 1 => (-2i32..=2).prop_map(|n| n as f32)];
    (
        (any::<u64>(), prop::bool::weighted(0.97), prop_oneof![2 => 0u32..23, 1 => Just(14u32)]),
        (prop_oneof![6 => -0.5f32..9.0, 1 => (0u8..=8).prop_map(f32::from), 1 => 8.0f32..100.0], prop_oneof![1 => Just(0.0f64), 1 => 0.0f64..0.05]),
        (prop::collection::vec(x, 48), any::<bool>(), prop_oneof![2 => Just(None), 1 => (-3.0f64..3.0).prop_map(Some)]),
    )
        .prop_map(|((seed, pod, kind), (timer, dt), (floats, own_record, wide))| Swing { seed, pod, kind, timer, dt, floats, own_record, wide })
        .boxed()
}

fn put_swing(c: &Swing) -> State {
    let mut s = state(c.seed);
    s.randomise_memory(c.seed ^ 0x1258, VIEW, 0x400);
    s.randomise_memory(c.seed ^ 0x1259, SP_AT - 0x600, 0x700);
    for k in 0..16 {
        wf(&mut s, POD + 0x20 + 4 * k, c.floats[k as usize]);
    }
    wf(&mut s, POD + 0x250, c.floats[16]);
    wf(&mut s, POD + 0x19B4, c.floats[17]);
    wr(&mut s, POD + 0x1E70, INFO);
    wr(&mut s, INFO + 0x18, KIND);
    wr(&mut s, KIND, c.kind);
    if c.own_record {
        for k in 0..27 {
            wf(&mut s, RECORDS + 0x6C * c.kind + 4 * k, c.floats[18 + k as usize]);
        }
    }
    if let Some(x) = c.wide {
        s.rdram.mem().write_f64(WIDE, x);
    }
    s.rdram.mem().write_f64(misc::FRAME_TIME, c.dt);
    wr(&mut s, VIEW + 0xF4, if c.pod { POD } else { 0 });
    wf(&mut s, VIEW + 0x70, c.timer);
    s.ctx.gpr[A0] = sext(VIEW);
    s
}

type Seen = Option<(u32, f32, [f32; 3], [f32; 3])>;

fn swing_check(c: &Swing) -> Result<(State, Seen), TestCaseError> {
    let s = put_swing(c);
    let (want, seen) = swing_model(&s);
    let after = run("func_80041258", misc::func_80041258, &s)?;
    same_memory(&after, &want)?;
    if let Some((_, _, place, look)) = seen {
        prop_assert_eq!(row(&after, VIEW + 0x50).map(f32::to_bits), place.map(f32::to_bits));
        prop_assert_eq!(row(&after, VIEW + 0x138).map(f32::to_bits), look.map(f32::to_bits));
    }
    Ok((after, seen))
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(768))]

    /// Every leg and past the last, every kind with the ROM's record or
    /// another; no pod.
    #[test]
    fn func_80041258(c in swing()) {
        swing_check(&c)?;
    }
}

/// The legs' limits, with the pod's matrix the identity: which places the
/// camera starts and ends at.
#[test]
fn func_80041258_legs() {
    let mut floats = vec![0.0f32; 48];
    for k in 0..4 {
        floats[5 * k] = 1.0;
    }
    // The record: A = (10, 20, 30), B = (1, 2, 3), C = 0.75 (4, -8, 12).
    for (k, x) in [10.0, 20.0, 30.0, 1.0, 2.0, 3.0].into_iter().enumerate() {
        floats[18 + k] = x;
    }
    for (k, x) in [4.0, 8.0, 12.0].into_iter().enumerate() {
        floats[18 + 18 + k] = x;
    }
    let near = |a: [f32; 3], b: [f32; 3]| (0..3).all(|k| (a[k] - b[k]).abs() < 0.05);
    for kind in [3, 14] {
        let [first, second] = if kind == 14 { [[14.0, 16.0, 33.0], [9.5, 24.5, 33.0]] } else { [[12.0, 18.0, 29.0], [9.5, 22.5, 29.0]] };
        let (third, last) = ([1.0, 7.0, 3.5], [3.0, -6.0, 9.0]);
        let (low, a, axis) = ([10.0, 20.0, 28.0], [10.0, 20.0, 30.0], [0.0, 0.0, 9.0]);
        for (timer, leg, e, place, look) in [
            (-1.0f32, 0, 0.0, first, low),
            (0.0, 0, 0.0, first, low),
            (3.0f32.next_down(), 0, 1.0, second, low),
            (3.0, 1, 0.0, second, low),
            (6.0f32.next_down(), 1, 1.0, third, a),
            (6.0, 2, 0.0, third, a),
            (8.0f32.next_down(), 2, 1.0, last, axis),
            (8.0, 2, 1.0, last, axis),
            (50.0, 2, 1.0, last, axis),
        ] {
            let c = Swing { seed: 5, pod: true, kind, timer, dt: 0.0, floats: floats.clone(), own_record: true, wide: Some(1.0) };
            let (after, seen) = swing_check(&c).unwrap();
            let (i, at, from, to) = seen.unwrap();
            assert!(i == leg && (at - e).abs() < 1e-5, "{timer}: {i} {at}");
            assert!(near(from, place) && near(to, look), "{timer}: {from:?} {to:?}");
            // The pose is kept only from 8 on.
            let kept = row(&after, VIEW + 0x254).map(f32::to_bits) == from.map(f32::to_bits);
            assert_eq!(kept, timer >= 8.0, "{timer}");
        }
    }
    // Looked at exactly at height 0.
    floats[20] = 2.0;
    let c = Swing { seed: 5, pod: true, kind: 3, timer: 1.0, dt: 0.0, floats, own_record: true, wide: Some(1.0) };
    assert_eq!(swing_check(&c).unwrap().1.unwrap().3[2].to_bits(), 0);
}
