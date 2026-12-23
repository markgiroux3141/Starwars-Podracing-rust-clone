//! A menu's sliding row (func_80064B44) and a stream of puffs along a line
//! (func_80065074), game::misc. Recompiled C vs Rust with the callees as C.
//! The models replay the callees' C on a copy of the state in the same
//! order with the same arguments (and the s registers and callee-saved
//! FPRs the port holds), adding the functions' own loads and stores; whole
//! RDRAM (and the registers `compare` checks) is compared.

// Tests are named after the functions (func_80064B44), capitals included.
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

// ---- func_80064B44: a menu's row slid from item to item ----

const ROW: u32 = 0x8011_A240;
const PRESSED: u32 = 0x800A_4B94;
const HELD: u32 = 0x800A_4BA4;
/// The first and the later delays ahead, those back, the two rates.
const DELAYS: u32 = 0x800A_D434;
const RATES: u32 = 0x800A_D444;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Slid {
    /// The step taken (1, -1 or 0) and the refusals sounded.
    step: i32,
    refused: u32,
}

fn row_model(s: &State) -> (State, Slid) {
    let fr = SP_AT - 0x30;
    let mut w = s.clone();
    saves(&mut w, s, 0x30, &[(0x14, RA), (0x30, A0), (0x38, A2)]);
    let i = s.ctx.gpr[A0] as u32;
    let t = f32::from_bits(s.ctx.gpr[A1] as u32);
    let at = |off: u32| ROW + off;
    let int = |w: &State, off: u32| word(w, ROW + off) as i32;
    let (button, held) = (PRESSED + 4 * i, HELD + 4 * i);
    let mut slid = Slid::default();
    let sound = |w: &mut State, id: u64| {
        wf(w, fr + 0x34, t);
        call_c(w, 0x30, &[(A0, id)], imports::func_8002D4C4);
    };
    let (k, last) = (int(s, 0x30), int(s, 0x2C).wrapping_sub(1));
    for off in [0x10, 0x14] {
        wr(&mut w, at(off), 0);
    }
    wr(&mut w, at(0x18), u32::from(k > 0));
    wr(&mut w, at(0x1C), u32::from(k < last));
    // Ahead, then back.
    for (bit, dir, flag, there, delay) in [(1u32 << 17, 1i32, 0x14u32, k < last, DELAYS), (1 << 16, -1, 0x10, k > 0, DELAYS + 8)] {
        if word(s, button) & bit == 0 {
            continue;
        }
        if !there {
            if rf(&w, ROW) == 1.0 {
                slid.refused += 1;
                if dir > 0 {
                    wr(&mut w, fr + 0x1C, button);
                }
                wr(&mut w, fr + 0x20, 4 * i);
                wr(&mut w, fr + 0x2C, u32::from(slid.step != 0));
                sound(&mut w, 0x4B);
            }
            continue;
        }
        wr(&mut w, at(flag), 1);
        if rf(&w, at(0x38)) == 0.0 || word(&w, held) & bit != 0 {
            wr(&mut w, at(0x40), dir as u32);
            let wait = if int(&w, 0x3C) * dir > 0 { rf(s, delay + 4) / t } else { rf(s, delay) };
            wf(&mut w, at(0x38), wait);
            slid.step = dir;
        }
    }
    let moving = int(&w, 0x10) != 0 || int(&w, 0x14) != 0;
    if moving {
        let v = word(&w, held);
        wr(&mut w, held, v & !3);
    }
    if slid.step != 0 {
        let dir = int(&w, 0x40);
        let run = int(&w, 0x3C);
        let run = if run.wrapping_mul(dir) < 0 { 0 } else { run };
        wr(&mut w, at(0x3C), run.wrapping_add(dir) as u32);
        wr(&mut w, at(0x30), k.wrapping_add(dir) as u32);
        sound(&mut w, 0x57);
    }
    if !moving {
        wr(&mut w, at(0x3C), 0);
    }
    let shown = int(&w, 0x30) == int(&w, 0x34) && !moving;
    if shown && s.ctx.gpr[A2] as u32 == 0 {
        return (w, slid);
    }
    let rate = rf(s, if shown { RATES + 4 } else { RATES });
    w.ctx.fpr[12].set_fl(rate * t);
    call_c(&mut w, 0x30, &[], imports::func_80064A88);
    if !shown && rf(&w, ROW) == 0.0 {
        let v = word(&w, at(0x30));
        wr(&mut w, at(0x34), v);
    }
    (w, slid)
}

#[derive(Clone, Debug)]
struct Slide {
    seed: u64,
    player: u32,
    buttons: [u32; 2],
    there: f32,
    count: i32,
    item: i32,
    shown: i32,
    wait: f32,
    run: i32,
    t: f32,
    keep: u32,
    dt: f32,
    k: Option<[f32; 6]>,
}

fn slide() -> BoxedStrategy<Slide> {
    let buttons = prop::array::uniform2((any::<u32>(), 0u32..4).prop_map(|(v, b)| v & !0x3_0000 | b << 16));
    let there = prop_oneof![2 => Just(1.0f32), 1 => Just(0.0f32), 2 => 0.0f32..1.0];
    let wait = prop_oneof![2 => Just(0.0f32), 1 => Just(-0.0f32), 2 => 0.0f32..1.0];
    (
        (any::<u64>(), 0u32..4, buttons),
        (there, prop_oneof![4 => 0i32..6, 1 => any::<i32>()], prop_oneof![8 => -1i32..6, 1 => any::<i32>()], prop::option::weighted(0.6, -1i32..6)),
        (wait, prop_oneof![4 => -3i32..4, 1 => any::<i32>()], 0.25f32..4.0, prop_oneof![1 => Just(0u32), 1 => any::<u32>()], prop_oneof![3 => 0.0f32..0.1, 1 => Just(0.0f32), 1 => 0.0f32..2.0]),
        prop::option::of(prop::array::uniform6(-3.0f32..3.0)),
    )
        .prop_map(|((seed, player, buttons), (there, count, item, shown), (wait, run, t, keep, dt), k)| Slide { seed, player, buttons, there, count, item, shown: shown.unwrap_or(item), wait, run, t, keep, dt, k })
        .boxed()
}

fn slide_check(c: &Slide) -> Result<(State, Slid), TestCaseError> {
    let mut s = state(c.seed);
    s.randomise_memory(c.seed ^ 0x4B44, ROW, 0x44);
    s.randomise_memory(c.seed ^ 0x4B45, PRESSED, 0x20);
    s.randomise_memory(c.seed ^ 0x4B46, SP_AT - 0x200, 0x240);
    s.randomise_memory(c.seed ^ 0x4B47, 0x800D_2038, 0x100);
    s.rdram.mem().write_u8(0x8011_3685, c.seed as u8);
    wr(&mut s, PRESSED + 4 * c.player, c.buttons[0]);
    wr(&mut s, HELD + 4 * c.player, c.buttons[1]);
    for (off, v) in [(0, c.there.to_bits()), (0x2C, c.count as u32), (0x30, c.item as u32), (0x34, c.shown as u32), (0x38, c.wait.to_bits()), (0x3C, c.run as u32)] {
        wr(&mut s, ROW + off, v);
    }
    wf(&mut s, misc::FRAME_DT, c.dt);
    if let Some(k) = c.k {
        for (j, x) in k.into_iter().enumerate() {
            wf(&mut s, DELAYS + 4 * j as u32, x);
        }
    }
    (s.ctx.gpr[A0], s.ctx.gpr[A1], s.ctx.gpr[A2]) = (u64::from(c.player), bits(c.t), sext(c.keep));
    let (want, slid) = row_model(&s);
    let after = run("func_80064B44", misc::func_80064B44, &s)?;
    same_memory(&after, &want)?;
    Ok((after, slid))
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1536))]

    /// Any buttons and place in the row (or outside it), waiting or not, the
    /// ROM's delays or others.
    #[test]
    fn func_80064B44(c in slide()) {
        slide_check(&c)?;
    }
}

/// The steps by hand: at the row's ends, held down, turned round, both
/// buttons at once.
#[test]
fn func_80064B44_steps() {
    let base = Slide { seed: 2, player: 1, buttons: [0; 2], there: 1.0, count: 3, item: 1, shown: 1, wait: 0.0, run: 0, t: 2.0, keep: 1, dt: 0.0625, k: Some([0.5, 1.0, 0.25, 3.0, -1.0, 1.0]) };
    const AHEAD: u32 = 1 << 17;
    const BACK: u32 = 1 << 16;
    let slid = |step, refused| Slid { step, refused };
    // The buttons, the item, the wait, the run; then the step, the item, the
    // run, the wait, whether it could go back and ahead.
    for (buttons, item, wait, run, want, item2, run2, wait2) in [
        ([AHEAD, 0], 1, 0.0f32, 0, slid(1, 0), 2, 1, 0.5f32),
        ([AHEAD, 0], 1, 0.5, 0, slid(0, 0), 1, 0, 0.5),
        ([AHEAD, AHEAD], 1, 0.5, 2, slid(1, 0), 2, 3, 0.5),
        ([AHEAD, 0], 1, 0.0, -2, slid(1, 0), 2, 1, 0.5),
        ([AHEAD, 0], 2, 0.0, 1, slid(0, 1), 2, 0, 0.0),
        ([BACK, 0], 1, 0.0, 0, slid(-1, 0), 0, -1, 0.25),
        ([BACK, AHEAD], 1, 0.5, 0, slid(0, 0), 1, 0, 0.5),
        ([BACK, BACK], 1, 0.5, -1, slid(-1, 0), 0, -2, 1.5),
        ([BACK, 0], 1, 0.0, 3, slid(-1, 0), 0, -1, 0.25),
        ([BACK, 0], 0, 0.0, 0, slid(0, 1), 0, 0, 0.0),
        ([AHEAD | BACK, 0], 1, 0.0, 0, slid(1, 0), 2, 1, 0.5),
        ([AHEAD | BACK, BACK], 1, 0.0, 0, slid(-1, 0), 0, -1, 0.25),
        ([AHEAD | BACK, 0], 0, 0.0, 0, slid(1, 1), 1, 1, 0.5),
        ([0, 0], 1, 0.75, 5, slid(0, 0), 1, 0, 0.75),
    ] {
        let (after, seen) = slide_check(&Slide { buttons, item, shown: item, wait, run, ..base.clone() }).unwrap();
        let int = |off: u32| word(&after, ROW + off) as i32;
        assert_eq!((seen, int(0x30), int(0x3C), rf(&after, ROW + 0x38)), (want, item2, run2, wait2), "{buttons:X?} {item} {wait} {run}");
        assert_eq!((int(0x18), int(0x1C)), (i32::from(item > 0), i32::from(item < 2)));
    }
    // Only a row that is there sounds the refusal; `keep` 0 leaves it there.
    let (_, seen) = slide_check(&Slide { buttons: [AHEAD, 0], item: 2, shown: 2, there: 0.5, ..base.clone() }).unwrap();
    assert_eq!(seen, slid(0, 0));
    for (shown, there, keep, there2, shown2) in [(1, 0.5f32, 0u32, 0.5f32, 1u32), (1, 0.5, 9, 0.625, 1), (0, 0.5, 0, 0.375, 0), (0, 0.125, 0, 0.0, 1), (0, 0.0625, 7, 0.0, 1)] {
        let (after, _) = slide_check(&Slide { shown, there, keep, ..base.clone() }).unwrap();
        assert_eq!((rf(&after, ROW), word(&after, ROW + 0x34)), (there2, shown2), "{shown} {there} {keep}");
    }
}

// ---- func_80065074: a stream of puffs ----

const STREAM: u32 = 0x8030_0000;
const NODES: u32 = 0x8031_0000;
/// The whole part's bound below 0, the steepest way (a double), the sizes.
const BELOW: u32 = 0x800A_D450;
const STEEP: u32 = 0x800A_D458;
const SIZES: [u32; 2] = [0x800A_D460, 0x800A_D464];

fn double(s: &State, a: u32) -> f64 {
    f64::from_bits(u64::from(word(s, a)) << 32 | u64::from(word(s, a + 4)))
}

fn saves_f(w: &mut State, s: &State, at: u32, regs: &[usize]) {
    for (k, &r) in regs.iter().enumerate() {
        w.rdram.mem().write_f64(at + 8 * k as u32, f64::from_bits(s.ctx.fpr[r].u64));
    }
}

/// The state after, and each puff's `u` and alpha.
fn puffs_model(s: &State) -> (State, Vec<(f32, i32)>) {
    const F: u32 = 0x388;
    let fr = SP_AT - F;
    let at = |k: u32| sext(fr + k);
    let mut w = s.clone();
    saves(&mut w, s, F, &[(0x7C, RA), (0x78, FP), (0x74, S7), (0x70, S6), (0x6C, S5), (0x68, S4), (0x64, S3), (0x60, S2), (0x5C, S1), (0x58, S0)]);
    saves_f(&mut w, s, fr + 0x28, &[20, 22, 24, 26, 28, 30]);
    let o = s.ctx.gpr[A0] as u32;
    let mat = fr + 0x304;
    let mut puffs = vec![];
    let x = |w: &State, off: u32| rf(w, o + off);
    let n = word(s, o + 0x70) as i32;
    (w.ctx.gpr[S2], w.ctx.gpr[FP], w.ctx.gpr[S7]) = (sext(o), at(0x114), sext(mat));
    w.ctx.fpr[24].set_fl(1.0);
    w.ctx.fpr[26].set_fl(0.0);
    let dt = double(s, misc::FRAME_TIME);
    for i in 0..n.max(0) {
        wr(&mut w, fr + 0x384, i as u32);
        let slot = o + 0xF4 + 4 * i as u32;
        w.ctx.gpr[S6] = sext(o + 4 * i as u32);
        if word(&w, slot) == 0 {
            continue;
        }
        let phase = x(s, 0x68) / x(s, 0xA8) + i as f32 / n as f32;
        let whole = if phase < 0.0 { phase - rf(s, BELOW) } else { phase } as i32;
        let u = 1.0 - (phase - whole as f32);
        let u = if u < 0.0 { 0.0 } else if u > 1.0 { 1.0 } else { u };
        let mix = |a: f32, b: f32, u: f32| a + (b - a) * u;
        let wide = mix(x(s, 0x88), x(s, 0x8C), u * u);
        let long = mix(x(s, 0x90), x(s, 0x94), u * u);
        (w.ctx.gpr[S0], w.ctx.gpr[S1]) = (sext(o + 0x50), sext(o + 0x74));
        for (r, v) in [(20, u), (28, wide), (30, long)] {
            w.ctx.fpr[r].set_fl(v);
        }
        let way = row(&w, o + 0x74);
        put3(&mut w, fr + 0x114, way);
        call_c(&mut w, F, &[(A0, at(0x114))], imports::func_800154D0);
        let z = rf(&w, fr + 0x11C);
        let steep = double(s, STEEP) < f64::from(if z < 0.0 { -z } else { z });
        put3(&mut w, fr + 0xFC, if steep { [0.0, 1.0, 0.0] } else { [0.0, 0.0, 1.0] });
        call_c(&mut w, F, &[(A0, at(0x108)), (A1, at(0xFC)), (A2, at(0x114))], imports::func_80015538);
        call_c(&mut w, F, &[(A0, at(0xFC)), (A1, at(0x114)), (A2, at(0x108))], imports::func_80015538);
        call_c(&mut w, F, &[(A0, at(0xFC))], imports::func_800154D0);
        call_c(&mut w, F, &[(A0, at(0x108))], imports::func_800154D0);
        call_c(&mut w, F, &[(A0, sext(mat))], imports::func_80017874);
        let size = wide * rf(s, SIZES[0]);
        w.ctx.fpr[22].set_fl(size);
        for (to, by, from) in [(0, size, 0x108), (0x10, size, 0xFC), (0x20, long * rf(s, SIZES[1]), 0x114)] {
            call_c(&mut w, F, &[(A0, sext(mat + to)), (A1, bits(by)), (A2, at(from))], imports::func_800155C0);
        }
        let turn = o + 0xDC + 4 * i as u32;
        let rate = (x(s, 0x9C) - x(s, 0x98)) * u + x(s, 0x98);
        let angle = (f64::from(rf(&w, turn)) + dt * f64::from(rate)) as f32;
        wf(&mut w, turn, angle);
        wr(&mut w, fr + 0x14, mat);
        wf(&mut w, fr + 0x10, 1.0);
        call_c(&mut w, F, &[(A0, sext(mat)), (A1, bits(angle)), (A2, 0), (A3, 0)], imports::func_80017824);
        call_c(&mut w, F, &[(A0, sext(mat + 0x30)), (A1, sext(o + 0x50)), (A2, bits(u)), (A3, sext(o + 0x74))], imports::func_800155EC);
        let mut colour = [0, 4, 8, 12].map(|k| (mix(x(s, 0xB4 + k), x(s, 0xC4 + k), u) * 255.0) as i32);
        let a = &mut colour[3];
        let rise = x(s, 0x80);
        if u < rise && 0.0 < rise {
            *a = (*a as f32 * (u / rise)) as i32;
        }
        let fall = x(s, 0x84);
        if fall < u && fall < 1.0 {
            let q = f64::from(u - fall) / (1.0 - f64::from(fall));
            *a = (f64::from(-*a) * q + f64::from(*a)) as i32;
        }
        if x(s, 0xD8) < u {
            *a = (*a as f32 * (1.0 - (u - x(s, 0xD8)) * 4.0)) as i32;
        }
        if u < x(s, 0xD8) {
            *a = (*a as f32 * (1.0 - (x(s, 0xD4) - u) * 4.0)) as i32;
        }
        let colour = colour.map(|c| c.clamp(0, 255));
        puffs.push((u, colour[3]));
        for (r, c) in [S3, S4, S5, S1].into_iter().zip(colour) {
            w.ctx.gpr[r] = c as u64;
        }
        let scroll = (f64::from(mix(x(s, 0xA0), x(s, 0xA4), u)) * dt) as f32;
        w.ctx.fpr[22].set_fl(scroll);
        let node = word(&w, slot);
        call_c(&mut w, F, &[(A0, sext(node)), (A1, sext(mat))], imports::func_80017BA8);
        w.ctx.gpr[S0] = sext(node);
        wr(&mut w, fr + 0x10, 2);
        call_c(&mut w, F, &[(A0, sext(node)), (A1, 2), (A2, 3), (A3, 0x10)], imports::func_800181BC);
        if colour[3] < 2 {
            wr(&mut w, fr + 0x10, 3);
            call_c(&mut w, F, &[(A0, sext(node)), (A1, 2), (A2, (-4i64) as u64), (A3, 0x10)], imports::func_800181BC);
        }
        call_c(&mut w, F, &[(A0, sext(node))], imports::func_8000E8C4);
        let mat = w.ctx.gpr[V0];
        w.ctx.gpr[S0] = mat;
        if mat != 0 {
            for (off, c) in [(0x10, 1), (0x14, 2), (0x18, 3)] {
                wr(&mut w, fr + off, colour[c] as u32);
            }
            call_c(&mut w, F, &[(A0, mat), (A1, 0), (A2, 0), (A3, colour[0] as u64)], imports::func_8000E9BC);
            call_c(&mut w, F, &[(A0, mat), (A1, 0), (A2, bits(scroll))], imports::func_8003E0A0);
        }
    }
    (w, puffs)
}

#[derive(Clone, Debug)]
struct Stream {
    seed: u64,
    count: i32,
    /// Each part's node: none, without a material, with one, with one that
    /// has a texture and a colour.
    nodes: [u8; 6],
    place: [f32; 3],
    way: [f32; 3],
    time: f32,
    period: f32,
    /// `[+0x80]`, `[+0x84]`, `[+0xD4]`, `[+0xD8]`.
    fades: [f32; 4],
    /// `[+0x88..=0xA4]`.
    ranges: [f32; 8],
    colours: [f32; 8],
    angles: [f32; 6],
    dt: f64,
    k: Option<([f32; 3], f64)>,
}

fn stream() -> BoxedStrategy<Stream> {
    let unit = || prop_oneof![5 => 0.0f32..1.0, 1 => Just(0.0f32), 1 => Just(1.0f32)];
    let way = prop_oneof![
        3 => prop::array::uniform3(prop_oneof![1.0f32..100.0, -100.0f32..-1.0]),
        1 => prop::sample::select(vec![[0.0f32, 0.0, 9.0], [0.0, 0.0, -9.0], [0.01, 0.0, 9.0], [5.0, 0.0, 0.0], [0.0, 5.0, 0.0]]),
    ];
    (
        (any::<u64>(), prop_oneof![8 => 1i32..5, 1 => Just(0i32), 1 => Just(-3i32)], prop::array::uniform6(prop_oneof![1 => Just(0u8), 1 => Just(1u8), 1 => Just(2u8), 4 => Just(3u8)])),
        (prop::array::uniform3(-500.0f32..500.0), way, prop_oneof![3 => 0.0f32..10.0, 2 => -10.0f32..0.0, 1 => Just(0.0f32)], 0.5f32..4.0),
        ((unit(), unit()), (unit(), unit())).prop_map(|((a, b), (c, d))| [a, b, c, d]),
        prop::array::uniform8(-20.0f32..20.0),
        prop::array::uniform8(prop_oneof![5 => 0.0f32..1.0, 1 => -0.5f32..1.5, 1 => Just(1.0f32)]),
        (prop::array::uniform6(-360.0f32..360.0), prop_oneof![4 => 0.0f64..0.1, 1 => Just(0.0f64)], prop::option::weighted(0.3, (prop::array::uniform3(0.0f32..2.0), 0.0f64..1.0))),
    )
        .prop_map(|((seed, count, nodes), (place, way, time, period), fades, ranges, colours, (angles, dt, k))| Stream { seed, count, nodes, place, way, time, period, fades, ranges, colours, angles, dt, k })
        .boxed()
}

fn stream_check(c: &Stream) -> Result<(State, Vec<(f32, i32)>), TestCaseError> {
    let mut s = state(c.seed);
    s.randomise_memory(c.seed ^ 0x5074, STREAM, 0x200);
    s.randomise_memory(c.seed ^ 0x5075, NODES, 0x1800);
    s.randomise_memory(c.seed ^ 0x5076, SP_AT - 0x600, 0x600);
    put3(&mut s, STREAM + 0x50, c.place);
    put3(&mut s, STREAM + 0x74, c.way);
    wf(&mut s, STREAM + 0x68, c.time);
    wr(&mut s, STREAM + 0x70, c.count as u32);
    wf(&mut s, STREAM + 0xA8, c.period);
    for (off, x) in [0x80, 0x84, 0xD4, 0xD8].into_iter().zip(c.fades) {
        wf(&mut s, STREAM + off, x);
    }
    for k in 0..8usize {
        wf(&mut s, STREAM + 0x88 + 4 * k as u32, c.ranges[k]);
        wf(&mut s, STREAM + 0xB4 + 4 * k as u32, c.colours[k]);
    }
    for k in 0..6u32 {
        wf(&mut s, STREAM + 0xDC + 4 * k, c.angles[k as usize]);
        let node = NODES + 0x400 * k;
        let kind = c.nodes[k as usize];
        wr(&mut s, STREAM + 0xF4 + 4 * k, if kind == 0 { 0 } else { node });
        let (child, mat, texture, colour) = (node + 0x100, node + 0x140, node + 0x180, node + 0x200);
        for (a, v) in [
            (node, 0x3064),
            (node + 0x14, 1),
            (node + 0x18, node + 0x80),
            (node + 0x80, child),
            (child, if kind > 1 { mat } else { 0 }),
            (mat + 8, if kind > 2 { texture } else { 0 }),
            (mat + 0xC, if kind > 2 { colour } else { 0 }),
        ] {
            wr(&mut s, a, v);
        }
    }
    s.rdram.mem().write_f64(misc::FRAME_TIME, c.dt);
    if let Some(([below, a, b], steep)) = c.k {
        for (at, x) in [(BELOW, below), (SIZES[0], a), (SIZES[1], b)] {
            wf(&mut s, at, x);
        }
        s.rdram.mem().write_f64(STEEP, steep);
    }
    s.ctx.gpr[A0] = sext(STREAM);
    let (want, puffs) = puffs_model(&s);
    let after = run("func_80065074", misc::func_80065074, &s)?;
    same_memory(&after, &want)?;
    Ok((after, puffs))
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(768))]

    /// Streams of up to four puffs (or none) at any time, their nodes there
    /// or not, with or without a material; any fades.
    #[test]
    fn func_80065074(c in stream()) {
        stream_check(&c)?;
    }
}

/// One puff by hand: its phase around whole periods, and each fade of its
/// alpha.
#[test]
fn func_80065074_fades() {
    let base = Stream {
        seed: 8,
        count: 1,
        nodes: [3; 6],
        place: [1.0, 2.0, 3.0],
        way: [0.0, 8.0, 0.0],
        time: 0.0,
        period: 1.0,
        fades: [0.0, 1.0, 0.0, 0.0],
        ranges: [1.0; 8],
        colours: [1.0; 8],
        angles: [0.0; 6],
        dt: 0.0,
        k: Some(([0.75, 0.5, 0.5], 0.5)),
    };
    for (time, fades, u, alpha) in [
        // (`[+0xD8]` = `u`, so that neither end fades.)
        (0.0f32, [0.0f32, 1.0f32, 0.0f32, 1.0f32], 1.0f32, 255),
        (0.25, [0.0, 1.0, 0.0, 0.75], 0.75, 255),
        (3.25, [0.0, 1.0, 0.0, 0.75], 0.75, 255),
        // Below 0 the whole part is that of -0.25 - 0.75 = -1.
        (-0.25, [0.0, 1.0, 0.0, 0.25], 0.25, 255),
        (-0.125, [0.0, 1.0, 0.0, 1.0], 1.0, 255),
        (0.75, [0.5, 1.0, 0.0, 0.25], 0.25, 127),
        (0.5, [0.5, 1.0, 0.0, 0.5], 0.5, 255),
        (0.25, [0.0, 0.5, 0.0, 0.75], 0.75, 127),
        (0.25, [0.0, 0.75, 0.0, 0.75], 0.75, 255),
        (0.5, [0.0, 1.0, 0.0, 0.375], 0.5, 127),
        (0.5, [0.0, 1.0, 0.625, 0.625], 0.5, 127),
        (0.5, [0.0, 1.0, 0.75, 0.625], 0.5, 0),
        (0.5, [0.0, 1.0, 0.5, 0.625], 0.5, 255),
        (0.5, [0.0, 1.0, 1.0, 0.625], 0.5, 0),
    ] {
        let (after, puffs) = stream_check(&Stream { time, fades, ..base.clone() }).unwrap();
        assert_eq!(puffs, [(u, alpha)], "{time} {fades:?}");
        // The colour's bytes +0x22..=0x25 as shorts of the call: red first.
        assert_eq!(word(&after, NODES + 0x200 + 0x24) >> 16 & 0xFF, alpha as u32, "{time} {fades:?}");
    }
    // Alpha 1 hides, 2 doesn't: the flags word of the node.
    let shown = |alpha: f32| {
        let mut c = Stream { fades: [0.0, 1.0, 0.0, 1.0], ..base.clone() };
        (c.colours[3], c.colours[7]) = (alpha / 255.0, alpha / 255.0);
        let (after, puffs) = stream_check(&c).unwrap();
        (puffs[0].1, word(&after, NODES + 4) & 3)
    };
    assert_eq!(shown(1.5), (1, 0));
    assert_eq!(shown(2.5), (2, 3));
}

/// The colours' products are rounded before the sums: whole, this one would
/// be 128.
#[test]
fn func_80065074_fused() {
    let u = 0.837_118_6_f32;
    let mut c = Stream {
        seed: 8,
        count: 1,
        nodes: [3; 6],
        place: [1.0, 2.0, 3.0],
        way: [0.0, 8.0, 0.0],
        time: 1.0 - u,
        period: 1.0,
        fades: [0.0, 1.0, u, u],
        ranges: [1.0; 8],
        colours: [1.0; 8],
        angles: [0.0; 6],
        dt: 0.0,
        k: None,
    };
    (c.colours[0], c.colours[4]) = (0.936_440_6, 0.422_107_01);
    let (after, puffs) = stream_check(&c).unwrap();
    assert_eq!(puffs[0].0, u);
    assert_eq!(word(&after, NODES + 0x200 + 0x20) >> 8 & 0xFF, 129);
}
