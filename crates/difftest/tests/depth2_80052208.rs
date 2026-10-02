//! Depth 2 at 0x80052208 (game::misc): race positions and gaps. The racer
//! records are ranked by their progress figures (`func_800521C0`, and
//! `func_80052134` for finished racers), gaps to the leader, the players and
//! a reference racer are stored in the pods, and the racers nearest the
//! players are flagged. Recompiled C vs Rust with the callees as C; the
//! model replays the callees' C on a copy of the state in the same order
//! and writes the function's own frame and pod stores; whole RDRAM is
//! compared (and the whole state between C and port).

// Tests are named after the functions (func_80052208), capitals included.
#![allow(non_snake_case)]

use difftest::rom::baserom;
use difftest::{compare, State};
use game::imports;
use game::misc;
use game::recomp::{reg::*, RecompFn};
use proptest::prelude::*;

fn word(s: &State, a: u32) -> u32 {
    s.rdram.as_words()[((a - 0x8000_0000) / 4) as usize]
}

fn fl(s: &State, a: u32) -> f32 {
    f32::from_bits(word(s, a))
}

fn sext(v: u32) -> u64 {
    v as i32 as i64 as u64
}

fn wr(s: &mut State, a: u32, v: u32) {
    s.rdram.mem().write_u32(a, v);
}

fn wf(s: &mut State, a: u32, v: f32) {
    wr(s, a, v.to_bits());
}

fn wh(s: &mut State, a: u32, v: u16) {
    s.rdram.mem().write_u16(a, v);
}

const SP_AT: u32 = 0x803F_0000;
const FRAME: u32 = SP_AT - 0xE8;
const OBJ: u32 = 0x8030_9000;
const RACERS: u32 = 0x8031_0000;
const PODS: u32 = 0x8031_1000;
const R_PTR: u32 = 0x8011_B1B8;
const P1: u32 = 0x8011_B1BC;
const P2: u32 = 0x8011_B1C0;
/// The progress constant of func_800521C0, then K1..K4.
const KS: u32 = 0x800A_CE38;
const MAX: u32 = 12;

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

fn call_c(w: &mut State, a0: u32, f: RecompFn) -> u32 {
    w.ctx.gpr[A0] = sext(a0);
    w.ctx.gpr[SP] = sext(FRAME);
    w.run(f);
    w.ctx.fpr[0].u32l()
}

fn score(i: u32) -> u32 {
    FRAME + 0xAC + 4 * i
}

fn record(w: &State, k: u32) -> u32 {
    word(w, R_PTR).wrapping_add(k.wrapping_mul(0x88))
}

fn pod(w: &State, k: u32) -> u32 {
    word(w, record(w, k) + 0x84)
}

fn abs(d: f32) -> f32 {
    if d < 0.0 {
        -d
    } else {
        d
    }
}

/// A top-3 table at `v` (values) and `i` (indices): insert `(x, k)` before
/// the first entry it is below.
fn insert(w: &mut State, v: u32, i: u32, x: f32, k: u32) {
    let (a, b, c) = (fl(w, v), fl(w, v + 4), fl(w, v + 8));
    let (i0, i1) = (word(w, i), word(w, i + 4));
    if x < a {
        wr(w, i + 8, i1);
        wf(w, v + 4, a);
        wr(w, i, k);
        wf(w, v, x);
        wf(w, v + 8, b);
        wr(w, i + 4, i0);
    } else if x < b {
        wr(w, i + 8, i1);
        wf(w, v + 8, b);
        wr(w, i + 4, k);
        wf(w, v + 4, x);
    } else if x < c {
        wr(w, i + 8, k);
        wf(w, v + 8, x);
    }
}

/// The statement.
fn model(s: &State) -> State {
    let mut w = s.clone();
    let o = s.ctx.gpr[A0] as u32;
    for (off, r) in [(0x34, RA), (0x30, S3), (0x2C, S2), (0x28, S1), (0x24, S0)] {
        wr(&mut w, FRAME + off, s.ctx.gpr[r] as u32);
    }
    for (off, r) in [(0x18, 22), (0x10, 20)] {
        let v = s.ctx.fpr[r].u64;
        wr(&mut w, FRAME + off, (v >> 32) as u32);
        wr(&mut w, FRAME + off + 4, v as u32);
    }
    let mut f18 = (-1.0f32).to_bits();
    // Pass 1.
    if (word(&w, o + 0x1BC) as i32) > 0 {
        let (mut f20, mut f22) = (word(&w, FRAME + 0x98), word(&w, FRAME + 0x94));
        let mut i = 0u32;
        loop {
            let r = record(&w, i);
            wh(&mut w, r + 0x5C, 0xFFFF);
            for mask in [0xFFFF_7FFF, 0xFFFE_FFFF] {
                let q = pod(&w, i);
                let v = word(&w, q + 0x60) & mask;
                wr(&mut w, q + 0x60, v);
            }
            wr(&mut w, FRAME + 0x90, f18);
            wr(&mut w, FRAME + 0xE4, i);
            wr(&mut w, FRAME + 0x3C, score(i));
            let v = call_c(&mut w, r, imports::func_800521C0);
            wr(&mut w, score(i), v);
            let r = record(&w, i);
            if word(&w, P1) == r {
                wr(&mut w, FRAME + 0x8C, i);
                f20 = word(&w, score(i));
            }
            if word(&w, P2) == r {
                wr(&mut w, FRAME + 0x88, i);
                f22 = word(&w, score(i));
            }
            if word(&w, word(&w, r + 0x84) + 0x60) & 0x100 != 0 {
                if word(&w, r + 8) & 2 == 0 {
                    f18 = word(&w, score(i));
                } else {
                    wr(&mut w, FRAME + 0x3C, score(i));
                    wr(&mut w, FRAME + 0xE4, i);
                    f18 = call_c(&mut w, r, imports::func_80052134);
                }
            }
            i += 1;
            if (i as i32) >= word(&w, o + 0x1BC) as i32 {
                break;
            }
        }
        wr(&mut w, FRAME + 0x98, f20);
        wr(&mut w, FRAME + 0x94, f22);
    }
    // Pass 2.
    let (mut f20, mut f22) = (fl(&w, FRAME + 0x98), fl(&w, FRAME + 0x94));
    let k1 = word(&w, KS + 4);
    for j in 0..3 {
        wr(&mut w, FRAME + 0x7C + 4 * j, u32::MAX);
        wr(&mut w, FRAME + 0x70 + 4 * j, k1);
        wr(&mut w, FRAME + 0x64 + 4 * j, u32::MAX);
        wr(&mut w, FRAME + 0x58 + 4 * j, k1);
    }
    if word(&w, P2) != 0 {
        let (j1, j2) = (word(&w, FRAME + 0x8C), word(&w, FRAME + 0x88));
        if !(f22 < f20) {
            (f20, f22) = (f22, f20);
            wr(&mut w, FRAME + 0x8C, j2);
            wr(&mut w, FRAME + 0x88, j1);
        }
    }
    // Pass 3.
    let mut n = word(&w, o + 0x1BC) as i32;
    let mut rank = 1u32;
    let mut it = 0;
    while it < n {
        it += 1;
        let (mut best, mut top) = (None, 0.0f32);
        for j in 0..n.max(0) as u32 {
            let v = fl(&w, score(j));
            if top < v {
                (best, top) = (Some(j), v);
            }
        }
        let Some(k) = best else { continue };
        if word(&w, record(&w, k) + 8) & 2 != 0 {
            wr(&mut w, FRAME + 0xA4, k);
            wr(&mut w, FRAME + 0xDC, (it - 1) as u32);
            wr(&mut w, FRAME + 0xA8, rank);
            wr(&mut w, FRAME + 0x90, f18);
            let r = record(&w, k);
            let v = call_c(&mut w, r, imports::func_80052134);
            wr(&mut w, score(k), v);
        }
        if rank == 1 {
            let v = word(&w, score(k));
            wr(&mut w, FRAME + 0x9C, v);
        }
        let x = fl(&w, score(k));
        let q = pod(&w, k);
        let lead = fl(&w, FRAME + 0x9C);
        wf(&mut w, q + 0x128, lead - x);
        if word(&w, P1) == 0 {
            wf(&mut w, q + 0x130, -100.0);
        } else if word(&w, P2) == 0 {
            if word(&w, FRAME + 0x8C) == k {
                wf(&mut w, q + 0x130, 0.0);
            } else {
                let d = f20 - x;
                wf(&mut w, q + 0x130, d);
                insert(&mut w, FRAME + 0x70, FRAME + 0x7C, abs(d), k);
            }
        } else if word(&w, FRAME + 0x8C) == k {
            wf(&mut w, q + 0x130, 0.0);
            wf(&mut w, q + 0x134, f22 - f20);
        } else if word(&w, FRAME + 0x88) == k {
            wf(&mut w, q + 0x134, 0.0);
            wf(&mut w, q + 0x130, f20 - f22);
        } else {
            let (d1, d2) = (f20 - x, f22 - x);
            wf(&mut w, q + 0x130, d1);
            wf(&mut w, q + 0x134, d2);
            insert(&mut w, FRAME + 0x70, FRAME + 0x7C, abs(d1), k);
            insert(&mut w, FRAME + 0x58, FRAME + 0x64, abs(d2), k);
        }
        let x = fl(&w, score(k));
        wf(&mut w, q + 0x12C, f32::from_bits(f18) - x);
        wr(&mut w, score(k), 0);
        let r = record(&w, k);
        wh(&mut w, r + 0x5C, rank as u16);
        n = word(&w, o + 0x1BC) as i32;
        rank += 1;
    }
    // Pass 4.
    let laps = |w: &State| word(w, o + 0x1C8) as i32 as f32;
    if word(&w, P2) != 0 {
        for (slot, kk) in [(0x64, 8), (0x68, 0xC)] {
            let k = word(&w, FRAME + slot);
            if k != u32::MAX && fl(&w, score(k)) < laps(&w) - fl(&w, KS + kk) {
                let q = pod(&w, k);
                let v = word(&w, q + 0x60) | 0x1_0000;
                wr(&mut w, q + 0x60, v);
            }
        }
    }
    for slot in [0x7C, 0x80] {
        let k = word(&w, FRAME + slot);
        if k != u32::MAX && fl(&w, score(k)) < laps(&w) - fl(&w, KS + 0x10) {
            let q = pod(&w, k);
            let v = word(&w, q + 0x60) | 0x8000;
            wr(&mut w, q + 0x60, v);
            let k2 = word(&w, FRAME + slot);
            let q = pod(&w, k2);
            let v = word(&w, q + 0x60) & !0x1_0000;
            wr(&mut w, q + 0x60, v);
        }
    }
    w
}

#[derive(Clone, Debug)]
struct Racer {
    finished: bool,
    left: f32,
    laps: u32,
    a: f32,
    b: f32,
    reference: bool,
    flags: u32,
    pod_flags: u32,
}

/// Figures on a coarse grid (ties between racers and with the players'
/// and the tables' values), or any finite value.
fn grid() -> BoxedStrategy<f32> {
    prop_oneof![3 => (0u32..8).prop_map(|k| k as f32 * 0.25), 1 => 0.0f32..1.0].boxed()
}

fn racer() -> BoxedStrategy<Racer> {
    (
        prop::bool::weighted(0.25),
        prop_oneof![3 => (0i32..40).prop_map(|k| 9990.0 + k as f32 * 0.5), 1 => -20000.0f32..20000.0, 1 => Just(f32::INFINITY), 1 => Just(f32::NEG_INFINITY)],
        prop_oneof![4 => 0u32..4, 1 => any::<u32>()],
        grid(),
        grid(),
        prop::bool::weighted(0.2),
        any::<u32>(),
        any::<u32>(),
    )
        .prop_map(|(finished, left, laps, a, b, reference, flags, pod_flags)| Racer { finished, left, laps, a, b, reference, flags, pod_flags })
        .boxed()
}

#[derive(Clone, Debug)]
struct Case {
    seed: u64,
    n: i32,
    racers: Vec<Racer>,
    /// The players: `Some(k)` record `k` (perhaps past `n`), `None` 0, or
    /// an address no record has.
    p1: Option<u32>,
    p2: Option<u32>,
    stray: [bool; 2],
    /// The uninitialised slots: f20, f22 (finite), j1, j2.
    f: [f32; 2],
    j: [u32; 2],
    laps: i32,
    /// K1..K4: the ROM's, or written (a K2..K4 equal to f32(laps) ties).
    ks: Option<[f32; 4]>,
}

fn case() -> BoxedStrategy<Case> {
    let ks = prop_oneof![
        2 => Just(None),
        1 => prop::array::uniform4(prop_oneof![grid(), Just(10000.0f32), -2.0f32..2.0]).prop_map(Some),
        1 => Just(Some([f32::NAN; 4])),
    ];
    (
        any::<u64>(),
        prop_oneof![6 => 0i32..=MAX as i32, 1 => -3i32..0],
        prop::collection::vec(racer(), MAX as usize),
        prop::option::weighted(0.85, 0u32..MAX),
        prop::option::weighted(0.6, 0u32..MAX),
        prop::array::uniform2(prop::bool::weighted(0.1)),
        prop::array::uniform2(prop_oneof![grid(), (0i32..40).prop_map(|k| 9990.0 + k as f32 * 0.5), -100.0f32..100.0]),
        prop::array::uniform2(prop_oneof![2 => 0u32..MAX, 1 => any::<u32>()]),
        prop_oneof![3 => -2i32..4, 1 => prop::sample::select(vec![16_777_217, 16_777_219, -16_777_219]), 1 => any::<i32>()],
        ks,
    )
        .prop_map(|(seed, n, racers, p1, p2, stray, f, j, laps, ks)| Case { seed, n, racers, p1, p2, stray, f, j, laps, ks })
        .boxed()
}

fn setup(c: &Case) -> State {
    let mut s = State::new();
    s.randomise_registers(c.seed);
    s.ctx.gpr[SP] = sext(SP_AT);
    load_data(&mut s);
    s.randomise_memory(c.seed ^ 0x51, SP_AT - 0x200, 0x200);
    s.randomise_memory(c.seed ^ 0x52, RACERS, 0x88 * MAX);
    s.randomise_memory(c.seed ^ 0x53, PODS, 0x200 * MAX);
    s.randomise_memory(c.seed ^ 0x54, OBJ, 0x200);
    wr(&mut s, R_PTR, RACERS);
    for (i, r) in c.racers.iter().enumerate() {
        let i = i as u32;
        let (rec, q) = (RACERS + 0x88 * i, PODS + 0x200 * i);
        wr(&mut s, rec + 8, (r.flags & !2) | if r.finished { 2 } else { 0 });
        wf(&mut s, rec + 0x74, r.left);
        wr(&mut s, rec + 0x78, r.laps);
        wr(&mut s, rec + 0x84, q);
        wr(&mut s, q + 0x60, (r.pod_flags & !0x100) | if r.reference { 0x100 } else { 0 });
        wf(&mut s, q + 0xE8, r.a);
        wf(&mut s, q + 0xE0, r.b);
    }
    for (k, (p, at)) in [(c.p1, P1), (c.p2, P2)].into_iter().enumerate() {
        let v = match p {
            Some(i) if c.stray[k] => RACERS + 0x88 * i + 4,
            Some(i) => RACERS + 0x88 * i,
            None => 0,
        };
        wr(&mut s, at, v);
    }
    wf(&mut s, FRAME + 0x98, c.f[0]);
    wf(&mut s, FRAME + 0x94, c.f[1]);
    wr(&mut s, FRAME + 0x8C, c.j[0]);
    wr(&mut s, FRAME + 0x88, c.j[1]);
    wr(&mut s, OBJ + 0x1BC, c.n as u32);
    wr(&mut s, OBJ + 0x1C8, c.laps as u32);
    if let Some(ks) = c.ks {
        for (k, &x) in ks.iter().enumerate() {
            // NaN: K2..K4 equal to f32(laps) (the threshold tie).
            let x = if x.is_nan() && k > 0 { c.laps as f32 } else if x.is_nan() { 1.0 } else { x };
            wf(&mut s, KS + 4 + 4 * k as u32, x);
        }
    }
    s.ctx.gpr[A0] = sext(OBJ);
    s
}

fn check(c: &Case) -> Result<(), TestCaseError> {
    let s = setup(c);
    let want = model(&s);
    let after = compare("func_80052208", misc::func_80052208, &s).map_err(|d| TestCaseError::fail(d.to_string()))?;
    let (a, w) = (after.rdram.as_words(), want.rdram.as_words());
    if let Some(i) = (0..a.len()).find(|&i| a[i] != w[i]) {
        return Err(TestCaseError::fail(format!("word {:#010X}: {:#010X}, model {:#010X}", 0x8000_0000 + 4 * i as u32, a[i], w[i])));
    }
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// Up to 12 racers with tied figures, finished racers, references;
    /// players among the racers, past `n`, not records, or none (the
    /// uninitialised slots, their indices naming racers or not); laps
    /// around 0 and past 2^24; the ROM's constants or written ones
    /// (including K = f32(laps)).
    #[test]
    fn func_80052208(c in case()) {
        check(&c)?;
    }
}

/// Constructed cases: all racers tied; both players present with equal
/// figures (the swap at a tie); one player; a player's uninitialised index
/// naming a racer; the thresholds tied.
#[test]
fn func_80052208_cases() {
    let r = |left: f32, finished: bool| Racer { finished, left, laps: 1, a: 0.5, b: 0.25, reference: false, flags: 0, pod_flags: 0 };
    let base = Case {
        seed: 1,
        n: 6,
        racers: (0..MAX).map(|k| r(9995.0 - (k % 3) as f32, k % 4 == 1)).collect(),
        p1: Some(0),
        p2: Some(3),
        stray: [false; 2],
        f: [1.0, 2.0],
        j: [0, 1],
        laps: 2,
        ks: None,
    };
    let mut cases = vec![base.clone()];
    cases.push(Case { racers: (0..MAX).map(|_| r(9995.0, false)).collect(), ..base.clone() });
    cases.push(Case { p2: Some(0), ..base.clone() });
    cases.push(Case { p2: None, ..base.clone() });
    cases.push(Case { p1: None, ..base.clone() });
    cases.push(Case { p1: Some(9), p2: Some(10), j: [2, 4], ..base.clone() });
    cases.push(Case { n: 0, ..base.clone() });
    cases.push(Case { ks: Some([0.5, f32::NAN, f32::NAN, f32::NAN]), ..base.clone() });
    cases.push(Case { racers: base.racers.iter().map(|x| Racer { reference: true, ..x.clone() }).collect(), ..base.clone() });
    for (i, mut c) in cases.into_iter().enumerate() {
        for seed in 0..4 {
            c.seed = seed + 16 * i as u64;
            check(&c).unwrap_or_else(|e| panic!("case {i} seed {seed}: {e}"));
        }
    }
}
