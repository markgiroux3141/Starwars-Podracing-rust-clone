//! A frame of the menus (func_8004A880) that ends in a race, game::misc: the page that begins one, and the end
//! of the way out of a page with a race to follow.
//! Recompiled C vs Rust with the callees as C, what the ROM holds from baserom.z64 (read at test time; nothing
//! ROM-derived is stored in the repository): registers and whole RDRAM (`compare`), and facts asserted beside.
//! (The other pages: depth28_8004A880.rs.)

// Tests are named after the functions (func_8004A880), capitals included.
#![allow(non_snake_case)]

use difftest::rom::{baserom, install_rom_doubles};
use difftest::{compare, hw, mq, State};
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

fn byte(s: &State, a: u32) -> u8 {
    (word(s, a & !3) >> (8 * (3 - (a & 3)))) as u8
}

/// A byte loaded with `lb`.
fn sb8(s: &State, a: u32) -> i32 {
    i32::from(byte(s, a) as i8)
}

fn sext(v: u32) -> u64 {
    v as i32 as i64 as u64
}

const SP_AT: u32 = 0x803F_0000;

fn state(seed: u64) -> State {
    let mut s = State::new();
    s.randomise_registers(seed);
    s.ctx.gpr[SP] = sext(SP_AT);
    load_data(&mut s);
    s.randomise_memory(seed ^ 0x5004, SP_AT - 0x600, 0x640);
    s
}

/// The game's data segment (`0x80098000..0x800AE8B0`) as the ROM image has
/// it: the functions and their callees read constants from there.
fn load_data(s: &mut State) {
    let rom = baserom();
    let mut m = s.rdram.mem();
    for va in (0x8009_8000u32..0x800A_E8B0).step_by(4) {
        let o = (va - 0x8000_0400 + 0x1000) as usize;
        m.write_u32(va, u32::from_be_bytes(rom[o..o + 4].try_into().unwrap()));
    }
}

fn wr(s: &mut State, a: u32, v: u32) {
    s.rdram.mem().write_u32(a, v);
}

fn wh(s: &mut State, a: u32, v: u16) {
    s.rdram.mem().write_u16(a, v);
}

fn wb(s: &mut State, a: u32, v: u8) {
    s.rdram.mem().write_u8(a, v);
}

/// Runs a callee's C on `w` with `sp` at `SP_AT - frame` and `regs` set
/// (arguments, and the registers the port holds at the call); returns
/// `v0`.
fn call_c(w: &mut State, frame: u32, regs: &[(usize, u64)], f: RecompFn) -> u64 {
    for &(r, v) in regs {
        w.ctx.gpr[r] = v;
    }
    w.ctx.gpr[SP] = sext(SP_AT - frame);
    w.run(f);
    w.ctx.gpr[V0]
}

fn saves(w: &mut State, s: &State, frame: u32, regs: &[(u32, usize)]) {
    for &(off, r) in regs {
        wr(w, SP_AT - frame + off, s.ctx.gpr[r] as u32);
    }
}

fn save_fpr(w: &mut State, s: &State, a: u32, r: usize) {
    let v = s.ctx.fpr[r].u64;
    wr(w, a, (v >> 32) as u32);
    wr(w, a + 4, v as u32);
}

/// FPR `r` with its low word set to `v` and its high word as in `s` (the
/// port sets single-precision constants with `mtc1`).
fn low(s: &State, r: usize, v: u32) -> u64 {
    (s.ctx.fpr[r].u64 & !0xFFFF_FFFF) | u64::from(v)
}

fn set_fprs(w: &mut State, f: &[(usize, u64)]) {
    for &(r, v) in f {
        w.ctx.fpr[r].u64 = v;
    }
}

const SEEDED: u32 = 0x800A_6770;

const RSTATE: u32 = 0x8012_0C30;

const MUL: u32 = 0x41C6_4E6D;

fn inverse(a: u32) -> u32 {
    let mut x = a;
    for _ in 0..5 {
        x = x.wrapping_mul(2u32.wrapping_sub(a.wrapping_mul(x)));
    }
    x
}

/// The state before `x` (the generator's step backwards).
fn before(x: u32) -> u32 {
    x.wrapping_sub(0x3039).wrapping_mul(inverse(MUL))
}

/// The generator's next state and output from state `x` (seeded).
fn step(x: u32) -> (u32, u32) {
    let x = x.wrapping_mul(MUL).wrapping_add(0x3039);
    (x, if x == 0x8000_0000 { 0 } else { (x as i32).wrapping_abs() as u32 })
}

/// `trunc(f32(v) / 2^31 * k)` as the C computes it (round to nearest
/// conversion, f32 arithmetic, truncation).
fn scaled(v: u64, k: f32) -> i32 {
    let r = (v as u32 as i32) as f32 / 2_147_483_648.0f32;
    (r * k) as i32
}

/// Seeds the generator so that output `nth` (0-based, when seeded) is
/// `x`, or sets the state as given.
fn seed_rng(s: &mut State, seeded: bool, state0: u32, force: Option<(u32, u32)>) {
    wb(s, SEEDED, u8::from(seeded));
    let x0 = match (seeded, force) {
        (true, Some((nth, x))) => {
            // The state whose (nth + 1)-th step outputs x: x is the state
            // after that step (outputs are |state|).
            let mut st = x;
            for _ in 0..=nth {
                st = before(st);
            }
            st
        }
        _ => state0,
    };
    wr(s, RSTATE, x0);
}

const RO: u32 = 0x8030_0000;

const SLOT0: u32 = 0x8011_8F90;

const SAVES: u32 = 0x8011_3E60;

const DEFAULTS: u32 = 0x800A_3BF0;

const STATS: u32 = 0x800A_368C;

const ROWS: u32 = 0x800A_31E0;

const KEYS: u32 = 0x800A_21B8;

const AAII: u32 = 0x4141_4949;

const LOCL: u32 = 0x4C6F_636C;

/// Draws the model allows before it gives up on a case (the C would draw
/// on until every slot has a distinct racer).
const DRAWS: usize = 400;

/// Words of a stats row that no float code reads (the callees use `+0`,
/// `+4`, `+0xC`, `+0x10`, `+0x14`, `+0x24`, `+0x2C`): perturbed freely.
const FREE: [u32; 8] = [0x8, 0x18, 0x1C, 0x20, 0x28, 0x30, 0x34, 0x38];

#[derive(Clone, Debug)]
struct Roster {
    seed: u64,
    go: u64,
    p: i8,
    n: i8,
    mode: u32,
    /// The bytes at `o + 0x72` (the players' reduced to 0..=23 in mode 0).
    picks: Vec<u8>,
    b5d: u8,
    /// The key byte for `[o + 0x5D]`: 0 the ROM's, 1 equal to `c_0`, 2
    /// `key_byte`.
    key: u8,
    key_byte: u8,
    seeded: bool,
    state0: u32,
    force: Option<(u32, u32)>,
    count0: u32,
    perturb: bool,
}

fn edge() -> BoxedStrategy<u32> {
    prop_oneof![Just(0x7FFF_FFFFu32), Just(0x8000_0001u32), Just(0x7FFF_FFC0u32), Just(0x7FFF_FFBFu32), Just(0u32), Just(0x8000_0000u32)].boxed()
}

fn roster_strategy() -> BoxedStrategy<Roster> {
    (
        (
            any::<u64>(),
            prop_oneof![1 => Just(0u64), 1 => Just(1u64 << 40), 8 => any::<u64>().prop_map(|v| v | 1)],
            prop_oneof![6 => 0i8..=4, 1 => -3i8..0, 1 => 5i8..=8],
            prop_oneof![6 => 0i8..=12, 1 => -2i8..0, 1 => 13i8..=17],
        ),
        (
            prop_oneof![2 => Just(0u32), 1 => Just(1u32), 2 => Just(2u32), 1 => any::<u32>()],
            prop::collection::vec(prop_oneof![3 => 0u8..=23, 1 => any::<u8>()], 24),
            prop_oneof![2 => 0u8..8, 1 => any::<u8>()],
        ),
        (0u8..3, any::<u8>(), prop::bool::weighted(0.8), any::<u32>(), prop::option::weighted(0.2, (0u32..3, edge())), any::<u32>(), any::<bool>()),
    )
        .prop_map(|((seed, go, p, n), (mode, picks, b5d), (key, key_byte, seeded, state0, force, count0, perturb))| Roster {
            seed,
            go,
            p,
            n,
            mode,
            picks,
            b5d,
            key,
            key_byte,
            seeded,
            state0,
            force,
            count0,
            perturb,
        })
        .boxed()
}

fn roster_state(r: &Roster) -> State {
    let mut s = state(r.seed);
    s.randomise_memory(r.seed ^ 0xF790, RO, 0x100);
    s.randomise_memory(r.seed ^ 0x8F90, SLOT0, 0x88 * 18);
    s.randomise_memory(r.seed ^ 0x9838, 0x8011_9838, 0x40);
    s.randomise_memory(r.seed ^ 0x3E60, SAVES, 0x2C * 9);
    wb(&mut s, RO + 0x70, r.p as u8);
    wb(&mut s, RO + 0x71, r.n as u8);
    wr(&mut s, RO + 0x64, r.mode);
    wb(&mut s, RO + 0x5D, r.b5d);
    for (j, &c) in r.picks.iter().enumerate() {
        // Only "Locl" slots (players in mode 0) need racers in 0..=23.
        let local = (j as i32) < i32::from(r.p) && r.mode == 0;
        wb(&mut s, RO + 0x72 + j as u32, if local { c % 24 } else { c });
    }
    seed_rng(&mut s, r.seeded, r.state0, r.force);
    let c0 = if r.mode == 2 && r.seeded {
        let (_, v) = step(word(&s, RSTATE));
        scaled(u64::from(v), 23.0) as u8
    } else {
        byte(&s, RO + 0x72)
    };
    let key_at = KEYS.wrapping_add(12u32.wrapping_mul(i32::from(r.b5d as i8) as u32)) + 0xA;
    match r.key {
        1 => wb(&mut s, key_at, c0),
        2 => wb(&mut s, key_at, r.key_byte),
        _ => {}
    }
    if r.perturb {
        let mut x = r.seed as u32 | 1;
        for c in 0..24 {
            for off in FREE {
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                wr(&mut s, STATS + 0x3C * c + off, x);
            }
        }
    }
    (s.ctx.gpr[A0], s.ctx.gpr[A1]) = (sext(RO), r.go);
    s
}

/// What a case of [`roster_model`] went through.
#[derive(Default, Debug)]
struct Seen {
    draws: usize,
    again: usize,
    forced: usize,
    tie: usize,
    c23: usize,
    ai: usize,
    local: usize,
    local_saved: usize,
    chosen: usize,
    wide: bool,
}

fn roster_model(s: &State) -> Option<(State, Seen)> {
    let mut w = s.clone();
    let fr = SP_AT - 0xD0;
    saves(&mut w, s, 0xD0, &[(0x30, S2), (0x38, S4), (0x4C, RA), (0x48, FP), (0x44, S7), (0x40, S6), (0x3C, S5), (0x34, S3), (0x2C, S1), (0x28, S0)]);
    save_fpr(&mut w, s, fr + 0x20, 22);
    save_fpr(&mut w, s, fr + 0x18, 20);
    let mut seen = Seen::default();
    if s.ctx.gpr[A1] == 0 {
        return Some((w, seen));
    }
    let o = s.ctx.gpr[A0] as u32;
    let g = &s.ctx.gpr;
    let p = sb8(&w, o + 0x70);
    let mut m = 0x0FFF_FFFFu64;
    for j in 0..p.max(0) as u32 {
        m |= sext(word(&w, SAVES + 0x2C * j + 0x14));
    }
    if word(&w, o + 0x64) == 2 {
        let v = call_c(&mut w, 0xD0, &[(S2, m), (S4, sext(o))], imports::func_80082BE0);
        let c = scaled(v, 23.0);
        seen.c23 += usize::from(c == 23);
        wb(&mut w, o + 0x72, c as u8);
    }
    let fl = [(20, low(s, 20, 0x4F00_0000)), (22, low(s, 22, 0x41B8_0000))];
    // What the port holds in s0, s2, s3, s5, s6, fp after step 3.
    let mut held = (g[S0], m, g[S3], g[S5], g[S6], g[FP]);
    let mut i = p;
    if i < sb8(&w, o + 0x71) {
        loop {
            seen.draws += 1;
            if seen.draws > DRAWS {
                return None;
            }
            set_fprs(&mut w, &fl);
            let regs = [(S0, 0), (S1, sext(i as u32)), (S2, m), (S3, sext(o.wrapping_add(i as u32))), (S4, sext(o)), (S5, 1), (S6, sext(KEYS)), (S7, 12)];
            let v = call_c(&mut w, 0xD0, &regs, imports::func_80082BE0);
            let c = scaled(v, 23.0);
            seen.c23 += usize::from(c == 23);
            let at = o.wrapping_add(0x72).wrapping_add(i as u32);
            wb(&mut w, at, c as u8);
            let mut forced = false;
            if i == 1 {
                let b = sb8(&w, o + 0x5D);
                let key = sb8(&w, KEYS.wrapping_add(12u32.wrapping_mul(b as u32)) + 0xA);
                if sb8(&w, o + 0x72) != key {
                    wb(&mut w, at, key as u8);
                    forced = true;
                    seen.forced += 1;
                } else {
                    seen.tie += 1;
                }
            }
            let mut again = false;
            if !forced && i > 0 {
                let cur = sb8(&w, at);
                let bit = (1u32 << (cur as u32 & 31)) & m as u32;
                for j in 0..i as u32 {
                    if sb8(&w, o + 0x72 + j) == cur || bit == 0 {
                        again = true;
                    }
                }
            }
            if again {
                seen.again += 1;
                continue;
            }
            i += 1;
            if i >= sb8(&w, o + 0x71) {
                break;
            }
        }
        held = (0, m, sext(o.wrapping_add(i as u32)), 1, sext(KEYS), g[FP]);
    }
    let mut k: i16 = 0;
    if sb8(&w, o + 0x71) > 0 {
        let mut i = 0u32;
        loop {
            let slot = SLOT0 + 0x88 * i;
            let cursor = fr + 0x94 + 4 * i;
            seen.wide |= i >= 15;
            wr(&mut w, cursor, i);
            wr(&mut w, slot + 0xC, if i < 2 { SAVES + 0x2C * i } else { 0 });
            wr(&mut w, slot, i);
            if (i as i32) < sb8(&w, o + 0x70) {
                wr(&mut w, slot + 4, LOCL);
                if word(&w, o + 0x64) != 0 {
                    wr(&mut w, slot + 4, AAII);
                }
            } else {
                wr(&mut w, slot + 4, AAII);
            }
            let x = word(&w, slot + 8) & !1;
            wr(&mut w, slot + 8, x);
            if (i as i32) < sb8(&w, o + 0x70) {
                wb(&mut w, slot + 0x10, k as u8);
                wb(&mut w, slot + 0x11, k as u8);
                k = k.wrapping_add(1);
            }
            let wi = word(&w, cursor);
            wr(&mut w, slot + 0x14, wi);
            let c = sb8(&w, o + 0x72 + i);
            wr(&mut w, slot + 0x18, ROWS.wrapping_add(52u32.wrapping_mul(c as u32)));
            if word(&w, slot + 4) == AAII {
                seen.ai += 1;
                for j in 0..15 {
                    let v = word(&w, DEFAULTS + 4 * j);
                    wr(&mut w, slot + 0x1C + 4 * j, v);
                }
                for off in [0x28, 0x30, 0x38] {
                    let c = sb8(&w, o + 0x72 + i);
                    let v = word(&w, STATS.wrapping_add(0x3Cu32.wrapping_mul(c as u32)) + off);
                    wr(&mut w, slot + 0x1C + off, v);
                }
            } else {
                seen.local += 1;
                let rec = word(&w, slot + 0xC);
                seen.local_saved += usize::from(rec != 0);
                for j in 0..7 {
                    let (l, cn) = if rec == 0 { (0, 0xFF) } else { (byte(&w, rec + 0x1D + j), byte(&w, rec + 0x24 + j)) };
                    wb(&mut w, fr + 0x70 + j, l);
                    wb(&mut w, fr + 0x68 + j, cn);
                }
                let c = sb8(&w, o + 0x72 + i);
                if !(0..=23).contains(&c) {
                    return None;
                }
                seen.c23 += usize::from(c == 23);
                let r = STATS + 0x3C * c as u32;
                wr(&mut w, fr + 0x7C, r);
                wr(&mut w, fr + 0x5C, cursor);
                set_fprs(&mut w, &fl);
                let regs = [
                    (S0, sext(slot)),
                    (FP, sext(slot + 0x1C)),
                    (S1, u64::from(i)),
                    (S2, 0xFF),
                    (S3, sext(o + i)),
                    (S4, sext(o)),
                    (S5, sext(fr + 0x70)),
                    (S6, sext(fr + 0x68)),
                    (S7, k as i64 as u64),
                ];
                call_c(&mut w, 0xD0, &[&regs[..], &[(A0, sext(slot + 0x1C)), (A1, sext(r)), (A2, sext(fr + 0x70)), (A3, sext(fr + 0x68))][..]].concat(), imports::func_80032F2C);
                call_c(&mut w, 0xD0, &[&regs[..], &[(A0, sext(0x8011_9838)), (A1, sext(r))][..]].concat(), imports::func_800320E0);
                call_c(&mut w, 0xD0, &[&regs[..], &[(A0, sext(0x8011_9858)), (A1, sext(slot + 0x1C))][..]].concat(), imports::func_800320E0);
            }
            i += 1;
            if (i as i32) >= sb8(&w, o + 0x71) {
                break;
            }
        }
        held = (sext(SLOT0 + 0x88 * i), 0xFF, sext(o + i), sext(fr + 0x70), sext(fr + 0x68), sext(SLOT0 + 0x1C + 0x88 * i));
    }
    set_fprs(&mut w, &fl);
    let (h0, h2, h3, h5, h6, hfp) = held;
    let regs = [(S0, h0), (S1, 0), (S2, h2), (S3, h3), (S4, sext(o)), (S5, h5), (S6, h6), (S7, k as i64 as u64), (FP, hfp), (A0, sext(o))];
    let v = call_c(&mut w, 0xD0, &regs, imports::func_8004FE30);
    if sb8(&w, o + 0x71) > 0 {
        let mut i = 0u32;
        loop {
            let a = SLOT0 + 0x88 * i;
            let x = word(&w, a + 8);
            if v == u64::from(i) {
                seen.chosen += 1;
                wr(&mut w, a + 8, x | 0x20);
            } else {
                wr(&mut w, a + 8, x & !0x20);
            }
            i += 1;
            if (i as i32) >= sb8(&w, o + 0x71) {
                break;
            }
        }
    }
    Some((w, seen))
}

const SAVED: u32 = 0x8011_3680;

const LIST_OF_POOLS: u32 = 0x8031_0000;

/// func_8005F31C, a verified callback: `[elem + 0x14] += 1`, `[elem + 0x18] = arg`.
const TOLD: u32 = 0x8005_F31C;

fn letters(w: &[u8; 4]) -> u32 {
    u32::from_be_bytes(*w)
}

/// What the menu has chosen.
#[derive(Clone, Debug)]
struct Race {
    r: Roster,
    own: u32,
    player: u8,
    track: u8,
    /// Whether the track has no model, no splines, or neither.
    lacks: u32,
    scene: i32,
    three: u8,
    mirrored: u8,
    modes: [u8; 2],
}

fn race() -> BoxedStrategy<Race> {
    (roster_strategy(), prop_oneof![2 => Just(0u32), 1 => any::<u32>()], (0u8..5, 0u8..25), 0u32..6, prop_oneof![1 => Just(-1i32), 1 => any::<i32>()], (prop_oneof![2 => Just(0u8), 1 => any::<u8>()], 0u8..2), prop::array::uniform2(0u8..8))
        .prop_map(|(r, own, (player, track), lacks, scene, (three, mirrored), modes)| Race { r, own, player, track, lacks, scene, three, mirrored, modes })
        .boxed()
}

/// The menu `RO`, the pools, the heap.
fn put_race(c: &Race) -> State {
    let r = &c.r;
    let demonstration = r.mode == 2;
    let r = Roster { p: r.p.clamp(0, 4), n: r.n.clamp(1, 12), ..r.clone() };
    // (Each of its pods has another racer: that may take the C forever.)
    let mut s = roster_state(&r);
    s.randomise_memory(r.seed ^ 0xF358, SAVED, 0x400);
    s.randomise_memory(r.seed ^ 0xF359, LIST_OF_POOLS, 0x1000);
    for (at, x) in [(0x5D, c.track), (0x6C, c.three), (0x6E, c.mirrored)] {
        wb(&mut s, RO + at, x);
    }
    (wr(&mut s, 0x800A_5998, c.own), wb(&mut s, 0x800A_4BFC, c.player), wb(&mut s, 0x8011_9668 + u32::from(c.player), c.track));
    let known = |k: u32| KEYS + 12 * k;
    let at = known(c.track.into());
    match c.lacks {
        0 | 1 => wr(&mut s, at + 4 * c.lacks, u32::MAX),
        2 => (wr(&mut s, at, u32::MAX), wr(&mut s, at + 4, u32::MAX)).1,
        _ => {}
    }
    // (With what comes after the last, which the demonstration can take.)
    for k in 0..26 {
        wb(&mut s, known(k) + 9, c.modes[usize::from(k == 16 && !demonstration)]);
    }
    // The picture has that mode already.
    let mode = c.modes[usize::from(c.track == 16 && !demonstration)];
    (wr(&mut s, 0x800A_40F4, u32::from(mode) + 8), wr(&mut s, 0x800A_40F0, 0));
    wr(&mut s, RO + 0x68, c.scene as u32);
    // The heap at its level 1 or beyond; nothing to wait for and no sound.
    for (a, v) in [(game::heap::LEVEL, 1 + r.seed as u32 % 4), (game::heap::CURSORS, 0x8032_0000), (0x800A_68A0, 1), (0x8009_A2B8, 0), (game::heap::HEAP_END, 0x8060_0000)] {
        wr(&mut s, a, v);
    }
    for k in 0..31 {
        wr(&mut s, 0x8009_A32C + 4 * k, 0);
    }
    wr(&mut s, 0x800A_2170, LIST_OF_POOLS);
    for (k, (id, count)) in (0u32..).zip([(b"cMan", 4), (b"Jdge", 1), (b"Scen", 0)]) {
        let d = LIST_OF_POOLS + 0x40 + 0x40 * k;
        for (a, v) in [(LIST_OF_POOLS + 4 * k, d), (d, letters(id)), (d + 8, count), (d + 0xC, 0x68), (d + 0x10, LIST_OF_POOLS + 0x400 + 0x200 * k), (d + 0x24, TOLD)] {
            wr(&mut s, a, v);
        }
        for i in 0..count {
            let e = LIST_OF_POOLS + 0x400 + 0x200 * k + 0x68 * i;
            (wr(&mut s, e, letters(id)), wh(&mut s, e + 4, i as u16), wh(&mut s, e + 6, 0));
        }
    }
    wr(&mut s, LIST_OF_POOLS + 0xC, 0);
    s.ctx.gpr[A1] |= 1;
    s
}

/// Whether the C ends, by the roster's model. (The demonstration's track is random too: far fewer
/// draws than it takes.)
fn race_ends(s: &State, c: &Race) -> bool {
    c.r.mode == 2 || roster_model(s).is_some()
}

/// [`put_race`]'s with the menu's figures and the hangar there too.
fn put_begins(c: &Race) -> State {
    let mut s = put_race(c);
    for (k, (id, count)) in (3u32..).zip([(b"Hang", 1), (b"Elmo", 2)]) {
        let d = LIST_OF_POOLS + 0x40 + 0x40 * k;
        for (a, v) in [(LIST_OF_POOLS + 4 * k, d), (d, letters(id)), (d + 8, count), (d + 0xC, 0x68), (d + 0x10, LIST_OF_POOLS + 0x400 + 0x200 * k), (d + 0x24, TOLD)] {
            wr(&mut s, a, v);
        }
        for i in 0..count {
            let e = LIST_OF_POOLS + 0x400 + 0x200 * k + 0x68 * i;
            (wr(&mut s, e, letters(id)), wh(&mut s, e + 4, i as u16), wh(&mut s, e + 6, 0));
        }
    }
    wr(&mut s, LIST_OF_POOLS + 0x14, 0);
    s
}

/// The figures gone, the hangar stopped, the race told to begin and to wake.
fn begins_check(s: &State, after: &State, c: &Race, sp: u32) -> Result<(), TestCaseError> {
    let count = |s: &State, k: u32| word(s, LIST_OF_POOLS + 0x400 + 0x200 * k + 0x14);
    let message = sp - 0x20;
    prop_assert_eq!([word(after, RO + 0x38), word(after, LIST_OF_POOLS + 0x40 + 0x100 + 8), byte(after, 0x8009_B77F).into()], [u32::MAX, 0, 0]);
    prop_assert_eq!(word(after, message), letters(b"Wake"));
    prop_assert_eq!([count(after, 3), word(after, LIST_OF_POOLS + 0x400 + 0x600 + 0x18)], [count(s, 3).wrapping_add(1), message]);
    prop_assert_eq!(count(after, 1), count(s, 1).wrapping_add(if c.scene < 0 { 2 } else { 0 }));
    if c.scene >= 0 {
        let e = word(after, LIST_OF_POOLS + 0xC0 + 0x10);
        prop_assert_eq!(word(after, e + 0x18), if word(after, e + 4) & 0x100 == 0 { message } else { word(s, e + 0x18) });
    }
    Ok(())
}

#[derive(Clone, Debug)]
struct Scene {
    state: u32,
    before: u32,
    /// `+0x38`, `+0x3C`, `+0x6C`, `+0x70`.
    which: [u32; 2],
    one: u8,
    players: i8,
    /// The players' byte, `[0x800A21B0]`, one of the two names or none.
    seats: u8,
    side: u32,
    name: Option<u32>,
    named: bool,
}

fn scene() -> BoxedStrategy<Scene> {
    (
        (prop_oneof![4 => prop::sample::select(vec![4u32, 7, 7, 18]), 4 => prop::sample::select(vec![8u32, 9, 12, 13, 15, 16, 17]), 1 => 0u32..20, 1 => any::<u32>()], prop_oneof![2 => Just(4u32), 1 => Just(12u32), 1 => Just(13u32), 1 => 0u32..19]),
        ([prop_oneof![2 => Just(3u32), 1 => 0u32..5], prop_oneof![1 => Just(3u32), 2 => 0u32..5]], prop_oneof![1 => Just(0u8), 1 => any::<u8>()], prop_oneof![5 => 0i8..5, 1 => any::<i8>().prop_map(|x| x.min(0))]),
        (prop_oneof![5 => 0u8..6, 1 => any::<u8>()], 0u32..4, prop::option::weighted(0.7, 0u32..2), prop::bool::weighted(0.8)),
    )
        .prop_map(|((state, before), (which, one, players), (seats, side, name, named))| Scene { state, before, which, one, players, seats, side, name, named })
        .boxed()
}

const PAGE_NEXT: u32 = 0x800A_2198;

const WAY: u32 = 0x800A_4BC0;

const KEEPS: u32 = 0x800A_4BDC;

const PAD_QUEUE: u32 = 0x800D_9C28;

const ACCESS: u32 = 0x8014_C3B8;

const PADS_READ: u32 = 0x800A_26B8;

fn put_queue(s: &mut State, q: u32, of: u32, messages: &[u32], buffer: u32) {
    for (off, v) in [(0, 0x800A_7BB0), (4, 0x800A_7BB0), (8, messages.len() as u32), (0xC, 0), (0x10, of), (0x14, buffer)] {
        wr(s, q + off, v);
    }
    for (k, &x) in (0..).zip(messages) {
        wr(s, buffer + 4 * k, x);
    }
}

/// What saves: the queue the controllers' messages come on has some, the serial interface is free.
fn put_saving(s: &mut State) {
    put_queue(s, PAD_QUEUE, 400, &[7; 390], 0x8014_1400);
    put_queue(s, ACCESS, 1, &[0], 0x8014_1F00);
    (wr(s, 0x800A_7EC0, 1), wr(s, PADS_READ, 0));
}

/// The doubles of these pages: a clock that goes on, nothing where the game would save.
fn doubles(seed: u64) -> impl Sized {
    let from = seed as u32 & 0xFFF_FFFF;
    let clock = hw::install_count((0..32).map(|k| from + k * 3_000_000).collect());
    (install_rom_doubles(), mq::install(), clock, hw::install_int_mask(0x3F), hw::install_devices_answering(&[(hw::SI_STATUS, vec![0])], &[[0; 64]]))
}

/// What is saved is as it is now, so that only what changes is saved.
fn put_saved(s: &mut State) {
    for k in 0..0xFC {
        let x = word(s, SAVED + 4 * k);
        wr(s, SAVED + 0x3F0 + 4 * k, x);
    }
}

const SLIDE_WAY: u32 = 0x800A_219C;

/// The angle and the fraction that go on with the frames.
const TURNS: u32 = 0x800A_4B50;

const FRACTION: u32 = 0x800A_4B54;

/// How dark it is on the way out, and how light still on the way in.
const DARK: u32 = 0x800A_25FC;

const DAWN: u32 = 0x800A_2604;

/// How a race comes to begin.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Ending {
    /// The page that does nothing else.
    Page,
    /// It is dark after the last page, and no page follows (or not yet dark enough).
    Dark,
    NotYet,
}

fn put_frame(c: &Race, ending: Ending, dt: f32) -> State {
    let mut s = put_begins(c);
    put_saving(&mut s);
    let page = if ending == Ending::Page { 14 } else { 10 };
    for (a, v) in [
        (RO + 8, page), (RO + 0x38, 0), (RO + 0x14, (c.r.seed as u32) << 3 | 1), (KEEPS, if ending == Ending::Page { 0 } else { u32::MAX }),
        (PAGE_NEXT, u32::MAX), (DARK, if ending == Ending::NotYet { 254.0f32 } else { 255.0 }.to_bits()), (WAY, 0), (DAWN, 0),
        (0x800A_26A0, 0), (0x800A_26A4, 0), (0x800A_26B0, 0x7FFF), (0x800A_26B4, 0), (0x8012_0BF8, dt.to_bits()),
        (TURNS, 10.0f32.to_bits()), (FRACTION, 0.5f32.to_bits()),
    ] {
        wr(&mut s, a, v);
    }
    (wh(&mut s, 0x800A_2600, if c.r.seed & 8 == 0 { 1 } else { 0 }), wh(&mut s, SLIDE_WAY, 0));
    // No models.
    for k in 0..151 {
        wr(&mut s, 0x8011_A508 + 4 * k, 0);
    }
    // (The three pictures of the screen are cleared on the way out: past the heap.)
    wr(&mut s, 0x8000_0318, 0x80_0000);
    // The pads: nothing pressed.
    for k in 0..0x30 {
        wr(&mut s, 0x800D_76F0 + 4 * k, 0);
    }
    put_saved(&mut s);
    s
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    #[test]
    fn func_8004A880_race(mut c in race(), none in prop::bool::weighted(0.4), ending in prop_oneof![3 => Just(Ending::Page), 3 => Just(Ending::Dark), 1 => Just(Ending::NotYet)], dt in 0.0f32..0.001) {
        c.scene = if none { 0 } else { c.scene };
        // (The clock goes on: a first random number from it is another one each time.)
        c.r.seeded = true;
        let _d = doubles(c.r.seed);
        let s = put_frame(&c, ending, dt);
        let mut w = s.clone();
        w.ctx.gpr[A1] = u64::from(c.scene != 0 || ending != Ending::Page);
        prop_assume!(race_ends(&w, &c));
        let after = run("func_8004A880", misc::func_8004A880, &s)?;
        prop_assert_eq!(word(&after, TURNS), (10.0 + dt * 40.0).to_bits());
        match ending {
            Ending::Page => begins_check(&s, &after, &c, SP_AT - 0x78 - 0x18)?,
            Ending::Dark => {
                begins_check(&s, &after, &c, SP_AT - 0x78)?;
                prop_assert_eq!([word(&after, KEEPS), word(&after, DARK), word(&after, 0x800A_4BD8)], [0, 0, 1]);
            }
            Ending::NotYet => {
                let begun = |s: &State| word(s, LIST_OF_POOLS + 0x400 + 0x600 + 0x14);
                prop_assert_eq!(begun(&after), begun(&s));
                prop_assert_eq!(word(&after, KEEPS), u32::MAX);
                prop_assert_eq!(word(&after, RO + 8), 10);
            }
        }
    }
}
