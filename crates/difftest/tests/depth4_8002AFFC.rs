//! The menu's camera sent to a place (func_8002AFFC, game::misc). Recompiled C vs
//! Rust with the callees as C (osGetCount as
//! the hw double). The models replay the callees' C on a copy
//! of the state in the same order with the same arguments (and the s registers
//! the port holds), adding the functions' own loads and stores; whole RDRAM
//! (and the registers `compare` checks) is compared.

// Tests are named after the functions (func_8002AFFC), capitals included.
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

// ---- func_8002AFFC: the menu's camera to a place ----

const CAM_FRAME: u32 = 0x90;
const NODE_LIST: u32 = 0x8011_A544;
const PAIRS: u32 = 0x8011_A570;
const HEIGHTS: u32 = 0x800A_3200;
const HEIGHT_K: [u32; 2] = [0x800A_9E58, 0x800A_9E60];
const LISTED: u32 = 0x8030_0000;
/// The nodes: six of the list, then the pair's two.
const NODES: [u32; 8] = [0x8030_1000, 0x8030_1100, 0x8030_1200, 0x8030_1300, 0x8030_1400, 0x8030_1500, 0x8030_1600, 0x8030_1700];
const PAIR: u32 = 0x8030_0100;
const RACER: u32 = 0x8030_0200;
const SEEDED: u32 = 0x800A_6770;
const RSTATE: u32 = 0x8012_0C30;
const CAMERA: u32 = 0x8011_8D60;

fn double(s: &State, a: u32) -> f64 {
    f64::from_bits(u64::from(word(s, a)) << 32 | u64::from(word(s, a + 4)))
}

fn row(s: &State, a: u32) -> [f32; 3] {
    [rf(s, a), rf(s, a + 4), rf(s, a + 8)]
}

fn random(w: &mut State) -> u32 {
    call_c(w, CAM_FRAME, &[], imports::func_80082BE0);
    w.ctx.gpr[V0] as u32
}

fn sign(w: &mut State) -> f32 {
    call_c(w, CAM_FRAME, &[], imports::func_80051934);
    w.ctx.fpr[0].fl()
}

/// A random number over 2^31.
fn part(v: u32) -> f32 {
    v as i32 as f32 / 2_147_483_648.0
}

/// The state after; `Q` and, without `cut`, `P`.
fn camera_model(s: &State) -> (State, [f32; 3], Option<[f32; 3]>) {
    let fr = SP_AT - CAM_FRAME;
    let (k, cut) = (s.ctx.gpr[A1] as u32, s.ctx.gpr[A2] as u32);
    let mut w = s.clone();
    saves(&mut w, s, CAM_FRAME, &[(0x1C, RA), (0x90, A0), (0x98, A2), (0x20, A1)]);
    let (p, q) = (fr + 0x78, fr + 0x84);
    let set = |w: &mut State, at: u32, v: [f32; 3]| {
        let [x, y, z] = v.map(|x| sext(x.to_bits()));
        call_c(w, CAM_FRAME, &[(A0, sext(at)), (A1, x), (A2, y), (A3, z)], imports::func_80015268);
    };
    match k {
        0x15..=0x19 => {
            let i = [5, 1, 2, 3, 4][(k - 0x15) as usize];
            let node = word(&w, word(s, NODE_LIST) + 4 * i);
            call_c(&mut w, CAM_FRAME, &[(A0, sext(node)), (A1, sext(fr + 0x38))], imports::func_80017C18);
            call_c(&mut w, CAM_FRAME, &[(A0, sext(q)), (A1, sext(fr + 0x68))], imports::func_80015288);
        }
        0x1A..=0x1E => {
            let at = if k == 0x1E { 0x8011_A578 } else { PAIRS + 4 * k };
            let pair = word(s, at);
            call_c(&mut w, CAM_FRAME, &[(A0, sext(pair)), (A1, sext(q))], imports::func_80033590);
            let z = rf(&w, q + 8);
            let z = if k == 0x1E {
                let id = (word(s, RACER + 0x70) >> 8) as u8 as i8;
                let h = rf(s, HEIGHTS.wrapping_add((0x34 * i32::from(id)) as u32));
                (f64::from(h) * double(s, HEIGHT_K[0]) + double(s, HEIGHT_K[1])) as f32
            } else if z == -157.0 {
                z + 60.0
            } else {
                z + 30.0
            };
            wf(&mut w, q + 8, z);
        }
        0x14 => set(&mut w, q, [0.0; 3]),
        // QUIRK: what was on the stack.
        _ => {}
    }
    let target = row(&w, q);
    if cut != 0 {
        wr(&mut w, fr + 0x10, 0);
        call_c(&mut w, CAM_FRAME, &[(A0, sext(0x8011_8D90)), (A1, sext(q)), (A2, 3), (A3, 1)], imports::func_8005058C);
        return (w, target, None);
    }
    let r = random(&mut w);
    wr(&mut w, fr + 0x2C, r);
    let r2 = random(&mut w);
    let from = [part(r) * 500.0 + -250.0 + target[0], part(r2) * 500.0 + -250.0 + target[1], target[2] + 400.0];
    set(&mut w, p, from);
    if (0x1A..0x1F).contains(&(k as i32)) {
        let a = sign(&mut w);
        wf(&mut w, fr + 0x24, a);
        let r = random(&mut w);
        wr(&mut w, fr + 0x2C, r);
        let b = sign(&mut w);
        wf(&mut w, fr + 0x28, b);
        let r2 = random(&mut w);
        let from = [(part(r) * 150.0 + 200.0) * a + target[0], (part(r2) * 150.0 + 200.0) * b + target[1], target[2]];
        set(&mut w, p, from);
        wf(&mut w, p + 8, if target[2] == -97.0 { target[2] - 30.0 } else { target[2] + 400.0 });
    }
    let from = row(&w, p);
    wr(&mut w, fr + 0x10, 0);
    call_c(&mut w, CAM_FRAME, &[(A0, sext(p)), (A1, sext(q)), (A2, 1), (A3, 0)], imports::func_8005058C);
    (w, target, Some(from))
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
        wf(&mut s, SP_AT - CAM_FRAME + 0x84 + 4 * k, c.floats[110 + k as usize]);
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

fn place_check(c: &Place) -> Result<([f32; 3], Option<[f32; 3]>), TestCaseError> {
    let s = put_place(c);
    let _count = hw::install_count(vec![c.random.1 ^ 0x1234]);
    let (want, q, p) = camera_model(&s);
    let after = run("func_8002AFFC", misc::func_8002AFFC, &s)?;
    same_memory(&after, &want)?;
    Ok((q, p))
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1024))]

    /// Every place (and numbers around and far from them), cut to or not.
    #[test]
    fn func_8002AFFC(c in place()) {
        place_check(&c)?;
    }
}

/// The heights with their own rules: the target's -157, and a target at -97
/// (which -157 always gives, and so does -127).
#[test]
fn func_8002AFFC_heights() {
    let floats: Vec<f32> = (0..120).map(|k| k as f32 * 0.5 - 20.0).collect();
    for k in 0x14..=0x20 {
        for (z, q, p) in [(-157.0, -97.0, -127.0), (-127.0, -97.0, -127.0), (-156.0, -126.0, 274.0), (0.0, 30.0, 430.0)] {
            let c = Place { seed: 3, k, cut: 0, floats: floats.clone(), z, pair: (true, false), id: 4, random: (true, 77) };
            let (target, from) = place_check(&c).unwrap();
            let from = from.unwrap();
            if (0x1A..=0x1D).contains(&k) {
                assert_eq!((target[2], from[2]), (q, p));
            } else {
                assert_eq!(from[2], target[2] + 400.0);
            }
            if k == 0x14 {
                assert_eq!(target, [0.0; 3]);
            } else if k > 0x1E {
                assert_eq!(target[..], floats[110..113]);
            }
        }
    }
}

/// The random number generator's state from which the `n`th number is `v`.
fn state_before(v: u32, n: u32) -> u32 {
    const BY: u32 = 0x41C6_4E6D;
    let inverse = (0..5).fold(BY, |x, _| x.wrapping_mul(2u32.wrapping_sub(BY.wrapping_mul(x))));
    (0..n).fold(v, |x, _| x.wrapping_sub(0x3039).wrapping_mul(inverse))
}

/// The "random sign" 3.0, which the highest random numbers give: the first
/// sign is the third number, the second the fifth.
#[test]
fn func_8002AFFC_threes() {
    let floats: Vec<f32> = (0..120).map(|k| k as f32 * 0.37 - 20.0).collect();
    for k in 0x1A..=0x1E {
        for (n, v) in [(3, 0x7FFF_FFFFu32), (5, 0x7FFF_FFFF), (3, 0x7FFF_FFC0), (5, 0x8000_0001), (3, 0x7FFF_FF00), (5, 0x7FFF_FF00)] {
            let c = Place { seed: 4, k, cut: 0, floats: floats.clone(), z: 1.0, pair: (true, true), id: 4, random: (true, state_before(v, n)) };
            let (q, p) = place_check(&c).unwrap();
            let far = (p.unwrap()[if n == 3 { 0 } else { 1 }] - q[if n == 3 { 0 } else { 1 }]).abs();
            assert_eq!(far >= 600.0, v != 0x7FFF_FF00, "{far}");
        }
    }
    // Every number that gives it, for the sums' rounding.
    for v in 0x7FFF_FFC0u32..=0x7FFF_FFFF {
        for n in [3, 5] {
            place_check(&Place { seed: 4, k: 0x1B, cut: 0, floats: floats.clone(), z: 1.0, pair: (true, true), id: 4, random: (true, state_before(v, n)) }).unwrap();
        }
    }
}
