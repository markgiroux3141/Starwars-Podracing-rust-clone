//! An indexed triangle or quad of a model against a sphere (func_80002FFC)
//! and one with its own points (func_80003348), the hangar's camera that looks
//! elsewhere now and then (func_8002AD70), the players' figures in a menu
//! (func_8004850C) and one turning before the camera (func_8004A36C),
//! game::misc. Recompiled C vs Rust with the callees
//! as C: whole RDRAM and the registers (`compare`), models that replay the
//! callees' C on a copy of the state in the same order, and cases worked out by
//! hand.

// Tests are named after the functions (func_8002AD70), capitals included.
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

fn wh(s: &mut State, a: u32, v: u16) {
    s.rdram.mem().write_u16(a, v);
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

// ---- func_8002AD70: the hangar's camera looks elsewhere ----

const NODE_LIST: u32 = 0x8011_A544;
const PAIRS: u32 = 0x8011_A570;
const HEIGHTS: u32 = 0x800A_3200;
const LISTED: u32 = 0x8030_0000;
/// The nodes: six of the list, then the pair's two.
const NODES: [u32; 8] = [0x8030_1000, 0x8030_1100, 0x8030_1200, 0x8030_1300, 0x8030_1400, 0x8030_1500, 0x8030_1600, 0x8030_1700];
const PAIR: u32 = 0x8030_0100;
const RACER: u32 = 0x8030_0200;
const SEEDED: u32 = 0x800A_6770;
const RSTATE: u32 = 0x8012_0C30;
/// `func_8002AFFC`'s frame.
const CAM_FRAME: u32 = 0x90;
const CAMERA: u32 = 0x8011_8D60;

fn row(s: &State, a: u32) -> [f32; 3] {
    [rf(s, a), rf(s, a + 4), rf(s, a + 8)]
}

fn random(w: &mut State) -> u32 {
    call_c(w, IDLE_FRAME, &[], imports::func_80082BE0);
    w.ctx.gpr[V0] as u32
}

/// A random number as a part of the largest one.
fn part(r: u32) -> f32 {
    r as i32 as f32 / 2_147_483_648.0
}

#[derive(Clone, Debug)]
struct Place {
    seed: u64,
    k: u32,
    cut: u32,
    floats: Vec<f32>,
    /// The pair's first translation z.
    z: f32,
    pair: (bool, bool),
    id: i8,
    random: (bool, u32),
}

fn place() -> BoxedStrategy<Place> {
    let x = prop_oneof![4 => -500.0f32..500.0, 1 => (-3i32..=3).prop_map(|n| n as f32)];
    (
        (any::<u64>(), prop_oneof![8 => 0x12u32..0x22, 1 => any::<u32>()], prop_oneof![2 => Just(0u32), 1 => any::<u32>()]),
        prop::collection::vec(x, 96 + 24),
        prop_oneof![2 => Just(-157.0f32), 2 => Just(-127.0f32), 3 => -300.0f32..300.0],
        (prop::bool::weighted(0.9), any::<bool>()),
        (any::<i8>(), any::<bool>(), any::<u32>()),
    )
        .prop_map(|((seed, k, cut), floats, z, pair, (id, seeded, r))| Place { seed, k, cut, floats, z, pair, id, random: (seeded, r) })
        .boxed()
}

fn put_place(c: &Place) -> State {
    let mut s = state(c.seed);
    s.randomise_memory(c.seed ^ 0xAFFC, LISTED, 0x1800);
    s.randomise_memory(c.seed ^ 0xAFFD, SP_AT - 0x100, 0x100);
    for k in 0..3 {
        wf(&mut s, SP_AT - IDLE_FRAME - CAM_FRAME + 0x84 + 4 * k, c.floats[110 + k as usize]);
    }
    // The camera's matrices (their translations are summed).
    for k in 0..96 {
        wf(&mut s, CAMERA + 4 * k, c.floats[k as usize]);
    }
    for (i, n) in NODES.into_iter().enumerate() {
        for k in 0..12 {
            wf(&mut s, n + 0x1C + 4 * k, c.floats[(7 * i as u32 + 5 * k) as usize % 120]);
        }
    }
    for i in 0..6 {
        wr(&mut s, LISTED + 4 * i, NODES[i as usize]);
    }
    wr(&mut s, NODE_LIST, LISTED);
    wf(&mut s, NODES[6] + 0x48, c.z);
    wr(&mut s, PAIR, NODES[6]);
    wr(&mut s, PAIR + 4, if c.pair.1 { NODES[7] } else { 0 });
    for k in 0..0x1F {
        wr(&mut s, PAIRS + 4 * k, 0xDEAD_0000 + k);
    }
    let pair = if c.pair.0 { PAIR } else { 0 };
    let at = if c.k == 0x1E { 0x8011_A578 } else { PAIRS + 4 * (c.k % 0x20) };
    wr(&mut s, at, pair);
    s.rdram.mem().write_u8(RACER + 0x72, c.id as u8);
    wf(&mut s, HEIGHTS.wrapping_add((0x34 * i32::from(c.id)) as u32), c.floats[100]);
    s.rdram.mem().write_u8(SEEDED, u8::from(c.random.0));
    wr(&mut s, RSTATE, c.random.1);
    (s.ctx.gpr[A0], s.ctx.gpr[A1], s.ctx.gpr[A2]) = (sext(RACER), sext(c.k), sext(c.cut));
    s
}

/// The random number generator's state from which the `n`th number is `v`.
fn state_before(v: u32, n: u32) -> u32 {
    const BY: u32 = 0x41C6_4E6D;
    let inverse = (0..5).fold(BY, |x, _| x.wrapping_mul(2u32.wrapping_sub(BY.wrapping_mul(x))));
    (0..n).fold(v, |x, _| x.wrapping_sub(0x3039).wrapping_mul(inverse))
}

const IDLE_FRAME: u32 = 0x48;
const WAIT: u32 = 0x800A_2614;
const CLOCK: u32 = 0x800A_2610;
const IDLE_MODE: u32 = 0x800A_4BC0;
const DT: u32 = 0x8012_0BF8;
const TABLE: u32 = 0x800A_31E0;
const COUNT: u32 = 0x8011_3E7C;

fn half(s: &State, a: u32) -> u16 {
    let w = word(s, a & !3);
    (if a & 2 == 0 { w >> 16 } else { w }) as u16
}

/// The state the C should leave and the new places drawn.
fn idle_model(s: &State) -> (State, Vec<u32>) {
    const F: u32 = IDLE_FRAME;
    let fr = SP_AT - F;
    let mut w = s.clone();
    let mut drawn = vec![];
    saves(&mut w, s, F, &[(0x24, S0), (0x28, S1), (0x2C, S2), (0x30, S3), (0x34, S4), (0x38, S5), (0x3C, RA)]);
    for (off, r) in [(0x10, 20), (0x18, 22)] {
        let v = s.ctx.fpr[r].u64;
        wr(&mut w, fr + off, (v >> 32) as u32);
        wr(&mut w, fr + off + 4, v as u32);
    }
    let o = s.ctx.gpr[A0] as u32;
    let shown = word(s, o + 0x34);
    w.ctx.gpr[S0] = sext(o);
    w.ctx.fpr[22].set_fl(2_147_483_648.0);
    let wait = |w: &mut State| {
        let r = random(w);
        wf(w, WAIT, (f64::from(part(r)) * 4.0 + 3.0) as f32);
    };
    wr(&mut w, fr + 0x44, shown);
    if rf(s, WAIT) == -1.0 {
        wait(&mut w);
    }
    call_c(&mut w, F, &[(A0, sext(o)), (A1, sext(shown))], imports::func_8002B3C8);
    let mut k = shown;
    if half(&w, IDLE_MODE) != 1 {
        let t = rf(&w, CLOCK) + rf(&w, DT);
        wf(&mut w, CLOCK, t);
        if t >= rf(&w, WAIT) {
            wf(&mut w, CLOCK, 0.0);
            wait(&mut w);
            for (r, v) in [(S1, TABLE), (S2, 0x34), (S3, 0x1E), (S4, 0x28), (S5, 0x8011_3E60)] {
                w.ctx.gpr[r] = sext(v);
            }
            w.ctx.fpr[20].set_fl(10.0);
            let id = (word(s, o + 0x70) >> 8) as u8 as i8;
            let what = word(s, TABLE.wrapping_add((0x34 * i32::from(id)) as u32) + 4);
            let count = word(s, COUNT) >> 24;
            while k == shown {
                k = (part(random(&mut w)) * 10.0) as u32 + 0x15;
                drawn.push(k);
                let ok = match k {
                    0x16 | 0x17 => what != 0x1E,
                    0x18 | 0x19 => what == 0x28,
                    0x1A..=0x1D => k - 0x19 <= count,
                    _ => true,
                };
                if !ok {
                    k = shown;
                }
            }
            wh(&mut w, IDLE_MODE, 1);
        }
    }
    if k != shown {
        wr(&mut w, fr + 0x44, k);
        call_c(&mut w, F, &[(A0, sext(o)), (A1, sext(k)), (A2, 0)], imports::func_8002AFFC);
        wr(&mut w, o + 0x34, k);
    }
    (w, drawn)
}

fn idle_check(s: &State) -> Result<(State, Vec<u32>), TestCaseError> {
    let (want, drawn) = idle_model(s);
    let after = run("func_8002AD70", misc::func_8002AD70, s)?;
    same_memory(&after, &want)?;
    Ok((after, drawn))
}

#[derive(Clone, Debug)]
struct Idle {
    wait: f32,
    clock: f32,
    dt: f32,
    mode: u16,
    what: u32,
    count: u8,
}

fn idle() -> BoxedStrategy<Idle> {
    (
        prop_oneof![2 => Just(-1.0f32), 3 => 3.0f32..7.0, 1 => Just(5.0f32)],
        prop_oneof![1 => 0.0f32..7.0, 2 => Just(6.99f32), 1 => Just(4.75f32)],
        prop_oneof![1 => 0.0f32..0.1, 1 => Just(0.25f32)],
        prop_oneof![1 => Just(1u16), 3 => Just(0u16), 1 => 2u16..5, 1 => any::<u16>()],
        prop_oneof![Just(0x1Eu32), Just(0x28u32), any::<u32>()],
        prop_oneof![0u8..6, any::<u8>()],
    )
        .prop_map(|(wait, clock, dt, mode, what, count)| Idle { wait, clock, dt, mode, what, count })
        .boxed()
}

/// [`put_place`] with the shown place `c.k`; every pair there.
fn put_idle(c: &Place, d: &Idle) -> State {
    let mut s = put_place(&Place { random: (true, c.random.1), ..c.clone() });
    s.randomise_memory(c.seed ^ 0xAD70, SP_AT - 0x100, 0x100);
    s.randomise_memory(c.seed ^ 0xAD71, RACER, 0x70);
    // (What an unknown place leaves on the stack is a point.)
    for k in 0..24 {
        wf(&mut s, SP_AT - 0x100 + 4 * k, c.floats[k as usize]);
    }
    wf(&mut s, SP_AT - 0x4C, c.floats[50]);
    s.ctx.gpr[RA] = sext(0x8002_5000);
    for k in [0x1A, 0x1B, 0x1C, 0x1D, 2] {
        wr(&mut s, PAIRS + 4 * k, PAIR);
    }
    let entry = TABLE.wrapping_add((0x34 * i32::from(c.id)) as u32);
    wr(&mut s, entry + 4, d.what);
    s.rdram.mem().write_u8(COUNT, d.count);
    wr(&mut s, RACER + 0x34, c.k);
    for (a, x) in [(WAIT, d.wait), (CLOCK, d.clock), (DT, d.dt)] {
        wf(&mut s, a, x);
    }
    wh(&mut s, IDLE_MODE, d.mode);
    s
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1536))]

    /// Any place shown, the clock before or past the wait, any racer.
    #[test]
    fn func_8002AD70(c in place(), k in 0x14u32..0x20, d in idle()) {
        idle_check(&put_idle(&Place { k, ..c }, &d))?;
    }
}

/// From every place, every place that can come next, by the racer's entry and
/// the count; the largest random number gives none of the camera's places.
#[test]
fn func_8002AD70_next() {
    let floats: Vec<f32> = (0..120).map(|k| k as f32 * 0.37 - 20.0).collect();
    let place = |k, r| Place { seed: 4, k, cut: 0, floats: floats.clone(), z: 1.0, pair: (true, true), id: 4, random: (true, r) };
    let by = Idle { wait: 3.0, clock: 2.875, dt: 0.125, mode: 0, what: 0, count: 0 };
    for (what, count, can) in [(0x1E, 0, vec![0x15, 0x1E]), (0x28, 2, vec![0x15, 0x16, 0x17, 0x18, 0x19, 0x1A, 0x1B, 0x1E]), (7, 4, vec![0x15, 0x16, 0x17, 0x1A, 0x1B, 0x1C, 0x1D, 0x1E])] {
        for shown in [0x15, 0x17, 0x19, 0x1B, 0x1E] {
            let mut next = std::collections::BTreeSet::new();
            for i in 0..100u32 {
                let s = put_idle(&place(shown, i.wrapping_mul(0x9E37_79B9)), &Idle { what, count, ..by.clone() });
                let (after, drawn) = idle_check(&s).unwrap();
                next.insert(word(&after, RACER + 0x34));
                assert!(!drawn.is_empty() && half(&after, IDLE_MODE) == 1 && rf(&after, CLOCK) == 0.0);
                assert!((3.0..=7.0).contains(&rf(&after, WAIT)));
            }
            let want: Vec<u32> = can.iter().copied().filter(|&k| k != shown).collect();
            assert_eq!(next.into_iter().collect::<Vec<_>>(), want);
        }
    }
    let (after, drawn) = idle_check(&put_idle(&place(0x15, state_before(0x7FFF_FFFF, 2)), &by)).unwrap();
    assert_eq!((drawn, word(&after, RACER + 0x34)), (vec![0x1F], 0x1F));
    // Before the wait is over, or with the camera on its way: nothing new.
    for d in [Idle { clock: 2.75, ..by.clone() }, Idle { mode: 1, ..by.clone() }] {
        let (after, drawn) = idle_check(&put_idle(&place(0x15, 5), &d)).unwrap();
        assert!(drawn.is_empty() && word(&after, RACER + 0x34) == 0x15);
        assert_eq!(rf(&after, CLOCK), 2.875);
    }
}

// ---- func_8004A36C: a menu's figure turning before the camera ----

const FIGURES: u32 = 0x8011_A654;
const FIGURE_SLOTS: u32 = 0x8030_2000;
const FIGURE: u32 = 0x8030_2100;
const TARGET: u32 = 0x8011_8E50;
const TURN: u32 = 0x800A_4B50;
const SIZE: u32 = 0x800A_B0D0;

fn bits(x: f32) -> u64 {
    sext(x.to_bits())
}

fn put3(s: &mut State, a: u32, v: [f32; 3]) {
    for (k, x) in v.into_iter().enumerate() {
        wf(s, a + 4 * k as u32, x);
    }
}

fn figure_check(s: &State) -> Result<State, TestCaseError> {
    const F: u32 = 0xE0;
    let fr = SP_AT - F;
    let at = |k: u32| sext(fr + k);
    let mut w = s.clone();
    saves(&mut w, s, F, &[(0x2C, RA), (0x28, S2), (0x24, S1), (0x20, S0), (0xE0, A0), (0xE4, A1), (0xE8, A2), (0xEC, A3)]);
    let i = s.ctx.gpr[A0] as i32;
    let [side, up, scale] = [A1, A2, A3].map(|r| f32::from_bits(s.ctx.gpr[r] as u32));
    let n = word(s, word(s, FIGURES.wrapping_add((4 * i) as u32)));
    if n != 0 {
        w.ctx.gpr[S2] = sext(n);
        let flags = |w: &mut State, v: i64, op: u32| {
            wr(w, fr + 0x10, op);
            call_c(w, F, &[(A0, sext(n)), (A1, 2), (A2, v as u64), (A3, 0x10)], imports::func_800181BC);
        };
        flags(&mut w, -4, 3);
        call_c(&mut w, F, &[], imports::func_80028D60);
        w.ctx.gpr[S0] = sext(CAMERA);
        call_c(&mut w, F, &[(A0, at(0x54)), (A1, sext(CAMERA))], imports::func_800156DC);
        w.ctx.gpr[S1] = at(0xD4);
        call_c(&mut w, F, &[(A0, at(0xD4)), (A1, sext(CAMERA + 0x30))], imports::func_80015288);
        for (k, by) in [side, 30.0, up].into_iter().enumerate() {
            call_c(&mut w, F, &[(A0, at(0xD4)), (A1, at(0xD4)), (A2, bits(by)), (A3, sext(CAMERA + 0x10 * k as u32))], imports::func_800155EC);
        }
        call_c(&mut w, F, &[(A0, at(0x34)), (A1, at(0xD4))], imports::func_80015288);
        call_c(&mut w, F, &[(A0, at(0x40)), (A1, 0), (A2, 0), (A3, 0)], imports::func_80015268);
        w.ctx.gpr[S0] = at(0x94);
        call_c(&mut w, F, &[(A0, at(0x94)), (A1, at(0x34))], imports::func_800174B8);
        let base = (15 * i) as f32;
        wf(&mut w, fr + 0x30, base);
        let a = base + rf(s, TURN);
        for (off, a) in [(0x74, 4.0 * a), (0x64, 45.0), (0x74, -a)] {
            let v = row(&w, fr + off);
            wf(&mut w, fr + 0x10, v[1]);
            wf(&mut w, fr + 0x14, v[2]);
            call_c(&mut w, F, &[(A0, at(0x94)), (A1, at(0x94)), (A2, bits(a)), (A3, bits(v[0]))], imports::func_800178C4);
        }
        let size = bits(rf(s, SIZE) * scale);
        wr(&mut w, fr + 0x10, fr + 0x94);
        call_c(&mut w, F, &[(A0, at(0x94)), (A1, size), (A2, size), (A3, size)], imports::func_80017918);
        call_c(&mut w, F, &[(A0, at(0xC4)), (A1, at(0xD4))], imports::func_80015288);
        call_c(&mut w, F, &[(A0, sext(n)), (A1, at(0x94))], imports::func_80017BA8);
        flags(&mut w, 3, 2);
    }
    let after = run("func_8004A36C", misc::func_8004A36C, s)?;
    same_memory(&after, &w)?;
    Ok(after)
}

fn put_turning(seed: u64, i: i32, there: bool, eye: [f32; 3], target: [f32; 3], turn: f32, args: [f32; 3]) -> State {
    let mut s = state(seed);
    s.randomise_memory(seed ^ 0xA36C, SP_AT - 0x200, 0x210);
    s.randomise_memory(seed ^ 0xA36D, FIGURE, 0x100);
    s.randomise_memory(seed ^ 0xA36E, CAMERA, 0x40);
    for k in 0..12 {
        wr(&mut s, FIGURES + 4 * k, FIGURE_SLOTS + 0x10 * k);
        wr(&mut s, FIGURE_SLOTS + 0x10 * k, 0);
    }
    wr(&mut s, FIGURE_SLOTS + 0x10 * i as u32, if there { FIGURE } else { 0 });
    put3(&mut s, CAMERA + 0x30, eye);
    // (The matrix's last corner is multiplied as well: a number.)
    wf(&mut s, CAMERA + 0x3C, (seed as i16) as f32 / 256.0);
    put3(&mut s, TARGET, target);
    wf(&mut s, TURN, turn);
    s.ctx.gpr[A0] = sext(i as u32);
    for (r, x) in [A1, A2, A3].into_iter().zip(args) {
        s.ctx.gpr[r] = bits(x);
    }
    s
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// Any figure, place and turn; there or not.
    #[test]
    fn func_8004A36C(seed: u64, i in 0i32..12, there in prop::bool::weighted(0.9), eye in prop::array::uniform3(-100.0f32..100.0), target in prop::array::uniform3(-100.0f32..100.0), turn in -400.0f32..400.0,
                     args in prop::array::uniform3(-50.0f32..50.0), size in prop_oneof![1 => Just(None), 1 => (0.0f32..3.0).prop_map(Some)]) {
        let mut s = put_turning(seed, i, there, eye, target, turn, args);
        if let Some(x) = size {
            wf(&mut s, SIZE, x);
        }
        figure_check(&s)?;
    }
}

/// Before a camera at the origin that looks along y: 30 before it, by the
/// side and the height; its third row turned 45 degrees from the camera's.
#[test]
fn func_8004A36C_before() {
    for (i, turn) in [(0, 0.0), (0, 30.0), (3, 0.0), (5, 100.0)] {
        let mut s = put_turning(2, i, true, [0.0; 3], [0.0, 10.0, 0.0], turn, [7.0, -3.0, 2.0]);
        wf(&mut s, SIZE, 0.5);
        let after = figure_check(&s).unwrap();
        let near = |a: [f32; 3], b: [f32; 3]| assert!(a.iter().zip(b).all(|(x, y)| (x - y).abs() < 0.01), "{a:?} {b:?}");
        near(row(&after, FIGURE + 0x40), [7.0, 30.0, -3.0]);
        // Turned back by `a` about z, the third row is 45 degrees from z about y.
        let r = row(&after, FIGURE + 0x34);
        let a = (15.0 * i as f32 + turn).to_radians();
        assert!((r[2] - 0.5f32.sqrt()).abs() < 0.01 && (r[0].hypot(r[1]) - 0.5f32.sqrt()).abs() < 0.01, "{r:?}");
        assert!((r[1].abs() - 0.5f32.sqrt() * a.sin().abs()).abs() < 0.02, "{r:?} {a}");
        assert_eq!(word(&after, FIGURE + 4) & 3, 3);
    }
}

// ---- func_80003348: a model's triangle or quad against a sphere ----

const SHAPE: u32 = 0x8030_4000;
const CENTRE: u32 = 0x800A_E908;
const BOX: u32 = 0x800A_E8E0;
const REACH: u32 = 0x800A_E8DC;
const TRACKED: u32 = 0x800A_E8B0;
const BACK_FACES: u32 = 0x8009_A27C;
const LIST_ON: u32 = 0x8009_A288;
const LIST_N: u32 = 0x8009_A284;
const FACE_MODE: u32 = 0x800A_E934;
const FOUND: u32 = 0x800A_EC7C;

/// The state the C should leave, whether the box is reached.
fn shape_model(s: &State) -> (State, bool) {
    const F: u32 = 0x70;
    let fr = SP_AT - F;
    let mut w = s.clone();
    saves(&mut w, s, F, &[(0x2C, RA), (0x28, S3), (0x24, S2), (0x20, S1), (0x1C, S0), (0x74, A1)]);
    let (t, how) = (s.ctx.gpr[A0] as u32, s.ctx.gpr[A1] as i16);
    let points = if how == 2 { 4 } else { 3 };
    for k in 0..3 * points {
        wf(&mut w, fr + 0x30 + 4 * k, f32::from(half(s, t + 2 * k) as i16));
    }
    let p = [0x30, 0x3C, 0x48, 0x54].map(|off| fr + off);
    for (r, k) in [(S2, 0), (S1, 1), (S3, 2)] {
        w.ctx.gpr[r] = sext(p[k]);
    }
    let args = [(A0, sext(p[0])), (A1, sext(p[1])), (A2, sext(p[2]))];
    if how == 2 {
        call_c(&mut w, F, &[args[0], args[1], args[2], (A3, sext(p[3]))], imports::func_80002BD4);
    } else {
        wh(&mut w, fr + 0x76, how as u16);
        call_c(&mut w, F, &args, imports::func_80002E2C);
    }
    if w.ctx.gpr[V0] == 0 {
        return (w, false);
    }
    w.ctx.gpr[S0] = sext(fr + 0x60);
    let faces: &[[usize; 3]] = match how {
        2 => &[[0, 1, 3], [1, 2, 3]],
        1 => &[[0, 2, 1]],
        _ => &[[0, 1, 2]],
    };
    for f in faces {
        let args = [(A0, sext(fr + 0x60)), (A1, sext(p[f[0]])), (A2, sext(p[f[1]])), (A3, sext(p[f[2]]))];
        call_c(&mut w, F, &args, imports::func_800179EC);
        wr(&mut w, fr + 0x10, CENTRE);
        call_c(&mut w, F, &args, imports::func_80001864);
    }
    (w, true)
}

fn shape_check(s: &State) -> Result<(State, bool), TestCaseError> {
    let (want, reached) = shape_model(s);
    let after = run("func_80003348", misc::func_80003348, s)?;
    same_memory(&after, &want)?;
    Ok((after, reached))
}

/// The four points, not three on a line.
fn shape() -> BoxedStrategy<[[i16; 3]; 4]> {
    let p = || prop::array::uniform3(prop_oneof![4 => -100i16..100, 1 => any::<i16>()]);
    prop::array::uniform4(p())
        .prop_filter("a triangle", |p| {
            [[0, 1, 2], [0, 1, 3], [1, 2, 3]].iter().all(|f| {
                let v = |i: usize, j: usize| [0, 1, 2].map(|k| f64::from(p[f[j]][k]) - f64::from(p[f[i]][k]));
                let (u, v) = (v(0, 1), v(1, 2));
                let n = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
                n.iter().map(|x| x * x).sum::<f64>() > 0.0
            })
        })
        .boxed()
}

fn put_shape(seed: u64, p: &[[i16; 3]; 4], how: u64, centre: [f32; 3], half: f32, tracked: f32) -> State {
    let mut s = state(seed);
    s.randomise_memory(seed ^ 0x3348, SP_AT - 0x200, 0x210);
    s.randomise_memory(seed ^ 0x3349, 0x800A_E8B0, 0x400);
    for (k, x) in p.iter().flatten().enumerate() {
        wh(&mut s, SHAPE + 2 * k as u32, *x as u16);
    }
    put3(&mut s, CENTRE, centre);
    wf(&mut s, BOX, half);
    wf(&mut s, REACH, half * half);
    wf(&mut s, TRACKED, tracked);
    // (Not the clipping mode 3, whose domain is its own.)
    wr(&mut s, FACE_MODE, seed as u32 % 3);
    wr(&mut s, FOUND, 0);
    wr(&mut s, LIST_ON, 0);
    wr(&mut s, BACK_FACES, 0);
    (s.ctx.gpr[A0], s.ctx.gpr[A1]) = (sext(SHAPE), how);
    s
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1024))]

    /// Any triangles and quads, seen from either side, near and far; the kind
    /// a halfword.
    #[test]
    fn func_80003348(seed: u64, p in shape(), how in prop_oneof![4 => 0u64..4, 1 => (0u64..4, any::<u64>()).prop_map(|(k, x)| x & !0xFFFF | k), 1 => any::<u64>()],
                     centre in prop::array::uniform3(-150.0f32..150.0), size in prop_oneof![3 => 20.0f32..300.0, 1 => 1.0f32..30.0], tracked in prop_oneof![3 => 1.0e4f32..1.0e6, 1 => 0.0f32..100.0],
                     (back, list, n) in (any::<bool>(), any::<bool>(), 0u16..70)) {
        let mut s = put_shape(seed, &p, how, centre, size, tracked);
        wr(&mut s, BACK_FACES, u32::from(back));
        wr(&mut s, LIST_ON, u32::from(list));
        wh(&mut s, LIST_N, n);
        shape_check(&s)?;
    }
}

/// A square in the plane z = 0 seen from above and below: each kind takes
/// its own side, the quad both its halves.
#[test]
fn func_80003348_sides() {
    let p = [[0, 0, 0], [40, 0, 0], [40, 40, 0], [0, 40, 0]];
    for (at, z, how, found) in [([30.0, 10.0], 5.0, 0u64, true), ([30.0, 10.0], -5.0, 0, false), ([30.0, 10.0], 5.0, 1, false), ([30.0, 10.0], -5.0, 1, true), ([10.0, 5.0], 5.0, 2, true), ([35.0, 30.0], 5.0, 2, true), ([30.0, 10.0], -5.0, 2, false), ([30.0, 10.0], 50.0, 0, false)] {
        let s = put_shape(1, &p, how, [at[0], at[1], z], 20.0, 1.0e6);
        let (after, reached) = shape_check(&s).unwrap();
        assert_eq!((word(&after, FOUND) == 1, reached), (found, z != 50.0), "{at:?} {z} {how}");
        if found {
            assert_eq!(row(&after, 0x800A_E8B8), [at[0], at[1], 0.0]);
        }
    }
}

// ---- func_80002FFC: the same with the points by their numbers ----

const POINT_LIST: u32 = 0x8030_5000;
const NUMBERS: u32 = 0x8030_4100;

/// [`put_shape`], the points in a list at the numbers `at`.
fn put_numbered(s: &mut State, seed: u64, p: &[[i16; 3]; 4], at: [u16; 4]) {
    s.randomise_memory(seed ^ 0x2FFC, POINT_LIST, 0x600);
    for (k, (p, i)) in p.iter().zip(at).enumerate() {
        wh(s, NUMBERS + 2 * k as u32, i);
        for (j, x) in p.iter().enumerate() {
            wh(s, POINT_LIST + 6 * u32::from(i) + 2 * j as u32, *x as u16);
        }
    }
    (s.ctx.gpr[A0], s.ctx.gpr[A2]) = (sext(POINT_LIST), sext(NUMBERS));
}

/// What [`func_80003348`]'s C finds with the points one after another.
fn numbered_check(s: &State) -> Result<State, TestCaseError> {
    let mut w = s.clone();
    (w.ctx.gpr[A0], w.ctx.gpr[A2]) = (sext(SHAPE), 0);
    w.run(oracle::recomp::by_name("func_80003348").unwrap());
    let after = run("func_80002FFC", misc::func_80002FFC, s)?;
    for a in (0x800A_E8B0u32..0x800A_ECB0).step_by(4) {
        prop_assert_eq!(word(&after, a), word(&w, a), "{:#X}", a);
    }
    Ok(after)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1024))]

    /// As above; the points anywhere in the list.
    #[test]
    fn func_80002FFC(seed: u64, p in shape(), at in prop::sample::subsequence((0u16..250).collect::<Vec<_>>(), 4).prop_shuffle(), how in prop_oneof![4 => 0u64..4, 1 => (0u64..4, any::<u64>()).prop_map(|(k, x)| x & !0xFFFF | k), 1 => any::<u64>()],
                     centre in prop::array::uniform3(-150.0f32..150.0), size in prop_oneof![3 => 20.0f32..300.0, 1 => 1.0f32..30.0], tracked in prop_oneof![3 => 1.0e4f32..1.0e6, 1 => 0.0f32..100.0],
                     (back, list, n) in (any::<bool>(), any::<bool>(), 0u16..70)) {
        let mut s = put_shape(seed, &p, how, centre, size, tracked);
        wr(&mut s, BACK_FACES, u32::from(back));
        wr(&mut s, LIST_ON, u32::from(list));
        wh(&mut s, LIST_N, n);
        put_numbered(&mut s, seed, &p, [at[0], at[1], at[2], at[3]]);
        numbered_check(&s)?;
    }
}

/// The square again, its points by numbers.
#[test]
fn func_80002FFC_sides() {
    let p = [[0, 0, 0], [40, 0, 0], [40, 40, 0], [0, 40, 0]];
    for (at, z, how, found) in [([30.0, 10.0], 5.0, 0u64, true), ([30.0, 10.0], -5.0, 0, false), ([30.0, 10.0], -5.0, 1, true), ([10.0, 5.0], 5.0, 2, true), ([35.0, 30.0], 5.0, 2, true), ([30.0, 10.0], 50.0, 2, false)] {
        let mut s = put_shape(1, &p, how, [at[0], at[1], z], 20.0, 1.0e6);
        put_numbered(&mut s, 9, &p, [200, 3, 7, 0]);
        let after = numbered_check(&s).unwrap();
        assert_eq!(word(&after, FOUND) == 1, found, "{at:?} {z} {how}");
    }
}

// ---- func_8004850C: the players' figures in a menu ----

const PLAYERS: u32 = 0x8011_A26C;
const CHOSEN: u32 = 0x8011_A270;
const PLAYER: u32 = 0x8011_98A8;
const PLAYER_NODES: u32 = 0x8011_A690;
const PART_NODES: u32 = 0x8011_A740;
/// The words that make the chosen one turn, hold it, and show its part; the
/// halfword that hides that.
const TURNING: u32 = 0x800A_21A4;
const HELD: u32 = 0x800A_4BEC;
const PARTED: u32 = 0x800A_4BC4;
const UNPARTED: u32 = 0x800A_219C;
const PART_OF: u32 = 0x800A_2DE0;
const SIZES: [u32; 4] = [0x800A_AFA8, 0x800A_AFAC, 0x800A_AFB0, 0x800A_AFB4];
/// The nodes: the players' (six), then the parts'.
const NODE_AT: u32 = 0x8030_6000;

#[derive(Clone, Debug)]
struct Players {
    count: i32,
    chosen: u32,
    /// Each one's node there; the part's.
    there: [bool; 6],
    part: bool,
    at: [[f32; 5]; 6],
    pods: [u8; 6],
    words: [u32; 3],
    half: u16,
    eye: [f32; 3],
    target: [f32; 3],
    turn: f32,
}

fn players() -> BoxedStrategy<Players> {
    let on = || prop_oneof![2 => Just(1u32), 2 => Just(0u32), 1 => any::<u32>()];
    (
        (-1i32..7, 0u32..7, prop::array::uniform6(prop::bool::weighted(0.8)), prop::bool::weighted(0.8)),
        (prop::array::uniform6(prop::array::uniform5(-180.0f32..180.0)), prop::array::uniform6(0u8..23), [on(), on(), on()], prop_oneof![3 => Just(0u16), 1 => any::<u16>()]),
        (prop::array::uniform3(-100.0f32..100.0), prop::array::uniform3(101.0f32..200.0), -400.0f32..400.0),
    )
        .prop_map(|((count, chosen, there, part), (at, pods, words, half), (eye, target, turn))| Players { count, chosen, there, part, at, pods, words, half, eye, target, turn })
        .boxed()
}

fn put_players(seed: u64, c: &Players) -> State {
    let mut s = put_turning(seed, 0, true, c.eye, c.target, c.turn, [0.0; 3]);
    s.randomise_memory(seed ^ 0x850C, NODE_AT, 0x3000);
    s.randomise_memory(seed ^ 0x850D, PLAYER, 7 * 0x38);
    for k in 0..3 {
        // A camera's matrix that turns nothing NaN.
        put3(&mut s, CAMERA + 0x10 * k, std::array::from_fn(|j| if j as u32 == k { 1.0 } else { 0.25 * j as f32 }));
        wf(&mut s, CAMERA + 0x10 * k + 0xC, 0.0);
    }
    for i in 0..7 {
        let e = PLAYER + 0x38 * i;
        let k = i.min(5) as usize;
        s.rdram.mem().write_u8(e, c.pods[k]);
        put3(&mut s, e + 4, [c.at[k][0], c.at[k][1], c.at[k][2]]);
        wf(&mut s, e + 0x28, c.at[k][3]);
        wf(&mut s, e + 0x2C, c.at[k][4]);
        wr(&mut s, PLAYER_NODES + 4 * i, FIGURE_SLOTS + 0x100 + 4 * i);
        wr(&mut s, FIGURE_SLOTS + 0x100 + 4 * i, if i < 6 && c.there[k] { NODE_AT + 0x100 * i } else { 0 });
    }
    for b in 0..0x40 {
        wr(&mut s, PART_NODES + 4 * b, FIGURE_SLOTS + 0x200 + 4 * b);
        wr(&mut s, FIGURE_SLOTS + 0x200 + 4 * b, if c.part { part_node(b) } else { 0 });
    }
    wr(&mut s, PLAYERS, c.count as u32);
    wr(&mut s, CHOSEN, c.chosen);
    for (a, x) in [TURNING, HELD, PARTED].into_iter().zip(c.words) {
        wr(&mut s, a, x);
    }
    wh(&mut s, UNPARTED, c.half);
    s
}

fn part_node(b: u32) -> u32 {
    NODE_AT + 0x800 + 0x80 * (b & 0xF)
}

fn players_check(s: &State, c: &Players) -> Result<State, TestCaseError> {
    let after = run("func_8004850C", misc::func_8004850C, s)?;
    for i in 0..6u32 {
        let k = i as usize;
        if c.there[k] && (i as i32) < c.count {
            let n = NODE_AT + 0x100 * i;
            prop_assert_eq!((word(&after, n + 4) & 3, row(&after, n + 0x40)), (3, [c.at[k][0], c.at[k][1], c.at[k][2]]));
        }
    }
    Ok(after)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1024))]

    /// Any number of players, one chosen or none; turning, held and with its
    /// part or not.
    #[test]
    fn func_8004850C(seed: u64, c in players(), sizes in prop_oneof![1 => Just(None), 1 => prop::array::uniform4(0.0f32..3.0).prop_map(Some)]) {
        let mut s = put_players(seed, &c);
        for (a, x) in SIZES.into_iter().zip(sizes.iter().flatten()) {
            wf(&mut s, a, *x);
        }
        players_check(&s, &c)?;
    }
}

/// The size of each: the chosen one's its own when it turns or is held; its
/// part stands 30 before the camera.
#[test]
fn func_8004850C_sizes() {
    let c = Players { count: 3, chosen: 1, there: [true; 6], part: true, at: [[4.0, 5.0, 6.0, 0.0, 0.0]; 6], pods: [2; 6], words: [0; 3], half: 0, eye: [0.0; 3], target: [0.0, 10.0, 0.0], turn: 20.0 };
    let long = |s: &State, a: u32| row(s, a).iter().map(|x| x * x).sum::<f32>().sqrt();
    for (words, own, part) in [([0, 0, 0], false, false), ([1, 0, 0], true, false), ([0, 1, 0], true, false), ([1, 0, 1], true, true), ([0, 0, 1], false, false)] {
        let c = Players { words, ..c.clone() };
        let mut s = put_players(6, &c);
        for (a, x) in SIZES.into_iter().zip([2.0, 3.0, 0.5, 0.25]) {
            wf(&mut s, a, x);
        }
        for k in 0..3 {
            put3(&mut s, CAMERA + 0x10 * k, std::array::from_fn(|j| f32::from(u8::from(j as u32 == k))));
        }
        let after = players_check(&s, &c).unwrap();
        for (i, size) in [(0, 2.0), (1, if own { 1.5 } else { 2.0 }), (2, 2.0)] {
            for off in [0x1C, 0x28, 0x34] {
                let l = long(&after, NODE_AT + 0x100 * i + off);
                assert!((l - size).abs() < 1.0e-3, "{words:?} {i} {l}");
            }
        }
        let b = word(&s, PART_OF + 0x20) & 0xFF;
        let n = part_node(b);
        if part {
            let at = row(&after, n + 0x40);
            assert!(at.iter().zip([6.0, 30.0, 3.5]).all(|(x, y)| (x - y).abs() < 1.0e-2), "{at:?}");
            assert!((long(&after, n + 0x1C) - 0.25).abs() < 1.0e-3);
        } else {
            assert_eq!(word(&after, n + 4), word(&s, n + 4));
        }
    }
}
