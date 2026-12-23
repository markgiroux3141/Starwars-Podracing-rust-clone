//! A pod's step (func_8006B568, func_8006907C, func_8006C0D4, func_8006A49C,
//! func_8006A9D4), its state each frame (func_8006FEE8) and how it starts again
//! once it is wrecked (func_80070BBC, func_80070E98, func_8007134C,
//! func_8006FDE4), game::misc. Recompiled C vs Rust with the callees as C, the
//! voices' banks from baserom.z64 (read at test time; nothing ROM-derived is
//! stored in the repository): registers and whole RDRAM (`compare`) on pods
//! over a small track, and facts asserted beside.

// Tests are named after the functions (func_80070BBC), capitals included.
#![allow(non_snake_case)]

use difftest::rom::{baserom, install_rom_doubles};
use difftest::world::{world, Heap, HEAP_8MB};
use difftest::{compare, State};
use game::channels::{self, CHANNELS};
use game::heap::{CURSORS, HEAP_END, LEVEL};
use game::misc::{self, ENTRIES, RECORDS, RECORDS_170};
use game::pools::POOLS;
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

fn wr(s: &mut State, a: u32, v: u32) {
    s.rdram.mem().write_u32(a, v);
}

fn wf(s: &mut State, a: u32, v: f32) {
    wr(s, a, v.to_bits());
}

fn wh(s: &mut State, a: u32, v: u16) {
    s.rdram.mem().write_u16(a, v);
}

fn wb(s: &mut State, a: u32, v: u8) {
    s.rdram.mem().write_u8(a, v);
}

fn rf(s: &State, a: u32) -> f32 {
    f32::from_bits(word(s, a))
}

fn row(s: &State, a: u32) -> [f32; 3] {
    [rf(s, a), rf(s, a + 4), rf(s, a + 8)]
}

fn put3(s: &mut State, a: u32, v: [f32; 3]) {
    for (k, x) in (0..).zip(v) {
        wf(s, a + 4 * k, x);
    }
}

/// Below the loader's buffers, above the game's own words.
const SP_AT: u32 = 0x8014_D000;

/// The heap at `cursor`, the data segment as the ROM has it but for the heap's
/// words, the records and the stack random.
fn state(seed: u64, cursor: u32) -> State {
    let mut s = world(seed, Heap { cursor, ..HEAP_8MB });
    s.ctx.gpr[SP] = sext(SP_AT);
    if seed & 1 != 0 {
        s.ctx.gpr[RA] ^= 0x5A5A_0000_0000_0000;
    }
    let keep: Vec<(u32, u32)> = [LEVEL, CURSORS, HEAP_END].iter().flat_map(|&a| (0..10).map(move |k| a + 4 * k)).map(|a| (a, word(&s, a))).collect();
    let rom = baserom();
    for va in (0x8009_8000u32..0x800A_E8B0).step_by(4) {
        let o = (va - 0x8000_0400 + 0x1000) as usize;
        wr(&mut s, va, u32::from_be_bytes(rom[o..o + 4].try_into().unwrap()));
    }
    for (a, v) in keep {
        wr(&mut s, a, v);
    }
    s.randomise_memory(seed ^ 0xAFD4, RECORDS, 0x20 * 200);
    s.randomise_memory(seed ^ 0xAFD5, SP_AT - 0x400, 0x440);
    s
}

// ---- numbers from a seed ----

#[derive(Clone)]
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    fn word(&mut self) -> u32 {
        self.next() as u32
    }
    fn below(&mut self, n: u32) -> u32 {
        (self.next() >> 33) as u32 % n
    }
    fn f(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * ((self.next() >> 40) as f32 / 16_777_216.0)
    }
    /// `true` with the chance `p`.
    fn is(&mut self, p: f32) -> bool {
        self.f(0.0, 1.0) < p
    }
    fn of<T: Copy>(&mut self, x: &[T]) -> T {
        x[self.below(x.len() as u32) as usize]
    }
    /// `x` with the bits `b` on with the chance `p`, else off.
    fn bit(&mut self, x: u32, b: u32, p: f32) -> u32 {
        if self.is(p) { x | b } else { x & !b }
    }
}

// ---- pools, voices, sounds ----

const POOL_LIST: u32 = 0x8014_1000;
const TEST: u32 = 0x5465_7374;
const SMOK: u32 = 0x536D_6F6B;
const CMAN: u32 = 0x634D_616E;
const PUFFS: u32 = 0x8014_3000;
const CAMERA: u32 = 0x8014_4000;
/// func_8005F31C, a verified callback: `[elem + 0x14] += 1`, `[elem + 0x18]
/// = arg` (see indirect.rs).
const MARK: u32 = 0x8005_F31C;
const MEMORY: u32 = 0x8000_0318;
const RANDOM: u32 = 0x8012_0C30;
const SEEDED: u32 = 0x800A_6770;
/// The voices' times: 8, then 23.
const TIMES: u32 = 0x8009_AD10;
/// The time of a frame, a double and a float.
const TIME: u32 = 0x8012_0BF0;
const NOW: u32 = 0x8012_0C00;

/// The pool `k` (`"Test"`, `"Smok"`, `"cMan"`).
fn pool(k: u32) -> u32 {
    POOL_LIST + 0x40 + 0x40 * k
}

fn put_pools(s: &mut State, seed: u64, pods: u32, callbacks: [u32; 3]) {
    s.randomise_memory(seed ^ 0x9001, POOL_LIST, 0x200);
    s.randomise_memory(seed ^ 0x767, PUFFS, 0x400);
    s.randomise_memory(seed ^ 0xE6F8, CAMERA, 0x40);
    wr(s, POOLS, POOL_LIST);
    for (k, (id, count, size, at)) in (0..).zip([(TEST, pods, 0x2000, pod(0)), (SMOK, 4, 0x100, PUFFS), (CMAN, 1, 0x40, CAMERA)]) {
        wr(s, POOL_LIST + 4 * k, pool(k));
        for (off, v) in [(0, id), (4, 1), (8, count), (0xC, size), (0x10, at), (0x24, callbacks[k as usize])] {
            wr(s, pool(k) + off, v);
        }
        for i in 0..count {
            wr(s, at + size * i, id);
            wr(s, at + size * i + 4, if id == SMOK { 0x100 } else { 0 });
        }
    }
    wr(s, POOL_LIST + 12, 0);
}

/// The voices without a bank yet, a listener at the origin.
fn put_sounds(s: &mut State, seed: u64, r: &mut Rng) {
    s.randomise_memory(seed ^ 0x9704, 0x800D_2038, 0x100);
    for k in 0..31 {
        wr(s, 0x8009_A32C + 4 * k, 0);
        wf(s, TIMES + 4 * k, -0.25);
    }
    for k in 0..3 {
        wh(s, misc::RECENT + 2 * k, 0x7000 + k as u16);
    }
    wh(s, misc::RECENT_NEXT, 0);
    let entries = 0x8014_7800;
    s.randomise_memory(seed ^ 0x766, entries, 0x100);
    wr(s, ENTRIES, entries);
    for i in 0..16 {
        wf(s, entries + 0x14 + 4 * i, if i % 5 == 0 { 1.0 } else { 0.0 });
    }
    for off in [0x170, 0x174, 0x2E0] {
        wr(s, RECORDS_170 + off, 0);
    }
    wr(s, 0x800D_697C, 8 | (r.word() & 0x4000));
    wr(s, 0x8011_3688, 1);
    for c in 0..4 {
        wh(s, CHANNELS + 28 * c + 8, 1);
        wr(s, channels::CURRENT + 4 * c, u32::MAX);
    }
    wr(s, RANDOM, r.word());
    wb(s, SEEDED, 1);
}

/// What a flash is shown with: a node without children and one thing that
/// moves, stopped or not; mostly there.
const FLASH: u32 = 0x8011_C7A0;
const FLASH_NODE: u32 = 0x8071_9000;
const FLASH_LIST: u32 = 0x8071_9100;
const FLASH_MOVES: u32 = 0x8071_9200;

fn put_flash(s: &mut State, seed: u64, r: &mut Rng) {
    s.randomise_memory(seed ^ 0xF1A5, FLASH_NODE, 0x600);
    let there = r.is(0.8);
    let (o, keys) = (FLASH_MOVES, FLASH_MOVES + 0x200);
    for (a, v) in [(FLASH, if there { FLASH_NODE } else { 0 }), (FLASH + 4, if there { FLASH_LIST } else { 0 }), (FLASH_NODE, 0xD064), (FLASH_NODE + 0x14, 0), (FLASH_NODE + 0x18, 0), (FLASH_LIST, o), (FLASH_LIST + 4, 0), (o + 0x104, 2), (o + 0x11C, keys)] {
        wr(s, a, v);
    }
    let on = r.word();
    wr(s, o + 0x100, r.bit(on, 0x1000_0000, 0.2));
    for (a, x) in [(o + 0x108, 1.0), (o + 0x114, 0.5), (keys, 0.0), (keys + 4, 1.0)] {
        wf(s, a, x);
    }
}

// ---- the track ----

/// Far up in the heap: the track, the pods, the ground.
const SPLINE: u32 = 0x8070_0000;
const POINTS: u32 = 0x8070_1000;
const PODS: u32 = 0x8070_4000;
const PIECE: u32 = 0x8071_0000;
const MESHES: u32 = 0x8071_0100;
const MATERIALS: u32 = 0x8071_1000;
const GROUNDS: u32 = 0x8071_2000;
const CORNERS: u32 = 0x8071_4000;
/// Room for what the functions are given pointers to.
const HERE: u32 = 0x8071_8000;
const N: u32 = 12;
/// From one point of the track to the next.
const STEP: f32 = 40.0;
/// The way's ground, ten a segment.
const TABLE: u32 = 0x8011_DCF8;

fn pod(i: u32) -> u32 {
    PODS + 0x2000 * i
}

const POD: u32 = PODS;

fn seat(i: u32) -> u32 {
    0x8014_7000 + 0x100 * i
}

fn mesh(k: u32) -> u32 {
    MESHES + 0x40 * k
}

fn ground(k: u32) -> u32 {
    GROUNDS + 0x80 * k
}

/// Where the track's point `i` is.
fn point(s: &State, i: u32) -> [f32; 3] {
    row(s, POINTS + 0x54 * i + 0x10)
}

/// Twelve points about along x.
fn put_track(s: &mut State, r: &mut Rng) {
    wh(s, SPLINE, 1);
    wr(s, SPLINE + 4, N);
    wr(s, SPLINE + 0xC, POINTS);
    for i in 0..N {
        let p = POINTS + 0x54 * i;
        for off in (0..0x54).step_by(4) {
            wr(s, p + off, 0);
        }
        wh(s, p, u16::from(i < N - 1));
        wh(s, p + 2, u16::from(i > 0));
        for k in 0..2 {
            wh(s, p + 4 + 2 * k, (i + 1).min(N - 1) as u16);
            wh(s, p + 8 + 2 * k, i.saturating_sub(1) as u16);
        }
        let at = [STEP * i as f32, r.f(-4.0, 4.0), r.f(-1.0, 1.0)];
        let up = [r.f(-0.2, 0.2), r.f(-0.2, 0.2), 1.0];
        put3(s, p + 0x10, at);
        put3(s, p + 0x1C, up);
        put3(s, p + 0x28, [at[0] - STEP / 3.0, at[1], at[2]]);
        put3(s, p + 0x34, [at[0] + STEP / 3.0, at[1], at[2]]);
    }
}

fn put_walker(s: &mut State, a: u32, i: u32, t: f32, speed: f32) {
    for (off, v) in [(0, SPLINE), (0x10, i), (0x20, 0), (0x24, 0), (0x28, 0), (0x2C, 0)] {
        wr(s, a + off, v);
    }
    for k in 1..4 {
        wr(s, a + 0x10 + 4 * k, (i + k).min(N - 1));
    }
    wf(s, a + 4, speed);
    wf(s, a + 8, t);
}

/// The triangles `t` as the mesh `k`, on the ground `on`.
fn put_mesh(s: &mut State, k: u32, on: u32, material: u32, t: &[[[i16; 3]; 3]]) {
    let (m, at) = (mesh(k), CORNERS + 0x200 * k);
    for off in (0..0x40).step_by(4) {
        wr(s, m + off, 0);
    }
    let all: Vec<[i16; 3]> = t.iter().flatten().copied().collect();
    for (i, x) in (0..).zip(all.iter().flatten()) {
        wh(s, at + 2 * i, *x as u16);
    }
    for j in 0..3 {
        let x = || all.iter().map(|v| f32::from(v[j as usize]));
        wf(s, m + 8 + 4 * j, x().fold(f32::MAX, f32::min));
        wf(s, m + 0x14 + 4 * j, x().fold(f32::MIN, f32::max));
    }
    for (off, v) in [(0, material), (4, on), (0x2C, at)] {
        wr(s, m + off, v);
    }
    (wh(s, m + 0x20, t.len() as u16), wh(s, m + 0x22, 3));
}

/// How far the ground's strips go, the walls' numbers after them.
const STRIPS: u32 = 7;
const WALLS: u32 = STRIPS;

/// The ground in strips of 100 along x from -100 on, each its own kind (some none), a
/// wall on each side; the track's table.
fn put_ground(s: &mut State, seed: u64, r: &mut Rng) {
    s.randomise_memory(seed ^ 0x6D0, GROUNDS, 0x800);
    wr(s, ground(WALLS) + 0x3C, 0);
    wr(s, 0x800A_66D4, 0);
    for k in 0..4 {
        wr(s, MATERIALS + 0x20 * k, [0, 8, 0x40, 0x48][k as usize]);
    }
    let material = |r: &mut Rng| if r.is(0.4) { 0 } else { MATERIALS + 0x20 * r.below(4) };
    let mut there = vec![];
    let high: Vec<i16> = (0..=STRIPS).map(|_| -2 - (r.below(8) as i16)).collect();
    for k in 0..STRIPS {
        // (Good and there from the track's end on.)
        let end = k >= 4;
        let kinds = if end { r.word() & !0x1_6002 } else { r.word() & r.word() & r.word() };
        for (off, v) in [(0x2C, kinds), (0x34, r.word() & r.word()), (0x38, r.word() & r.word()), (0x3C, 0)] {
            wr(s, ground(k) + off, v);
        }
        let x = 100 * k as i16 - 100;
        let [a, b] = [high[k as usize], high[k as usize + 1]];
        let [p, q, u, v] = [[x, -200, a], [x + 100, -200, b], [x + 100, 200, b], [x, 200, a]];
        let on = if end || r.is(0.9) { ground(k) } else { 0 };
        let m = if end { 0 } else { material(r) };
        put_mesh(s, k, on, m, &[[p, q, u], [p, u, v]]);
        if end || r.is(0.85) {
            there.push(mesh(k));
        }
    }
    for (k, side) in [(0, -1), (1, 1)] {
        let y = side * r.of(&[25i16, 40, 60, 90]);
        let [p, q, u, v] = [[-200, y, -100], [700, y, -100], [700, y, 100], [-200, y, 100]];
        let m = material(r);
        put_mesh(s, WALLS + k, ground(7), m, &[[p, q, u], [p, u, v], [u, q, p], [v, u, p]]);
        if r.is(0.8) {
            there.push(mesh(WALLS + k));
        }
    }
    for off in (0..0x100).step_by(4) {
        wr(s, PIECE + off, 0);
    }
    for (off, v) in [(0, 0x3064), (4, u32::MAX), (8, u32::MAX), (0x14, there.len() as u32), (0x18, PIECE + 0x80)] {
        wr(s, PIECE + off, v);
    }
    put3(s, PIECE + 0x1C, [-1000.0; 3]);
    put3(s, PIECE + 0x28, [1000.0; 3]);
    for (k, m) in (0..).zip(&there) {
        wr(s, PIECE + 0x80 + 4 * k, *m);
    }
    for k in 0..400 {
        // (Good at the end.)
        let v = if k < 100 && r.is(0.15) { 0 } else if k < 100 { mesh(r.below(STRIPS)) } else { mesh(4 + r.below(3)) };
        wr(s, TABLE + 4 * k, v);
    }
    for k in 1..=10 {
        wr(s, TABLE - 4 * k, mesh(0));
    }
}

// ---- a pod ----

/// Bounds of the forks' places.
const BOUNDS: u32 = 0x800A_D644;
const HELD: u32 = 0x800D_76F0;
const PRESSED: u32 = 0x800D_7700;
const LET_GO: u32 = 0x800D_7710;
const SIDES: u32 = 0x800D_7720;
const UPS: u32 = 0x800D_7730;
/// The points of [`game::misc::func_80085EB0`].
const NEAR_COUNT: u32 = 0x800A_694C;
const NEAR: u32 = 0x8014_89C8;

/// What a pod is made with, `(offset, least, most)`; the rest is small numbers.
const MADE: [(u32, f32, f32); 58] = [
    (0x6C, 0.1, 1.0),
    (0x70, 50.0, 400.0),
    (0x74, 30.0, 120.0),
    (0x78, 0.5, 4.0),
    (0x7C, 100.0, 600.0),
    (0x80, 10.0, 60.0),
    (0x84, 10.0, 60.0),
    (0x88, 100.0, 400.0),
    (0x8C, 5.0, 20.0),
    (0x90, 5.0, 20.0),
    (0x94, 4.0, 7.0),
    (0x98, 0.1, 0.8),
    (0x9C, 20.0, 80.0),
    (0xA0, 0.1, 1.0),
    (0xA4, 0.5, 3.0),
    (0xA8, 0.1, 2.0),
    (0x104, 0.0, 2.0),
    (0x108, 0.0, 400.0),
    (0x12C, 0.5, 3.0),
    (0x130, -2.0, 10.0),
    (0x134, 0.5, 3.0),
    (0x154, -1.0, 1.0),
    (0x158, -1.0, 1.0),
    (0x15C, -1.0, 1.0),
    (0x188, -7.0, 0.0),
    (0x18C, -0.2, 1.2),
    (0x190, 0.5, 2.0),
    (0x1A4, -5.0, 100.0),
    (0x1A8, -10.0, 100.0),
    (0x1AC, 0.5, 2.0),
    (0x1B4, -2.0, 2.0),
    (0x1C4, -2.0, 2.0),
    (0x1C8, -2.0, 2.0),
    (0x1CC, -2.0, 2.0),
    (0x1EC, -50.0, 50.0),
    (0x1F0, -50.0, 50.0),
    (0x1F4, -20.0, 20.0),
    (0x1F8, -20.0, 20.0),
    (0x1FC, -20.0, 20.0),
    (0x208, -1.0, 1.0),
    (0x218, 0.0, 100.0),
    (0x220, 0.0, 10.0),
    (0x224, 0.0, 10.0),
    (0x22C, 0.5, 2.0),
    (0x234, 0.5, 2.0),
    (0x240, 0.0, 200.0),
    (0x244, 0.0, 1.0),
    (0x248, 0.1, 1.0),
    (0x24C, 0.1, 1.0),
    (0x268, -1.0, 6.0),
    (0x2BC, 0.0, 0.3),
    (0x2C0, 0.0, 9.0),
    (0x2C8, 0.0, 3.0),
    (0x2E4, -30.0, 30.0),
    (0x2E8, -30.0, 30.0),
    (0x2EC, -30.0, 30.0),
    (0x214, 0.0, 1.2),
    (0x1ED4, 0.0, 3.0),
];

/// The pod `i` somewhere on the track, under way in any state.
fn put_pod(s: &mut State, r: &mut Rng, i: u32) {
    let o = pod(i);
    for off in (8..0x1F80).step_by(4) {
        let x = r.f(-2.0, 2.0);
        wf(s, o + off, x);
    }
    for (off, lo, hi) in MADE {
        let x = r.f(lo, hi);
        wf(s, o + off, x);
    }
    // Whose it is and what it does.
    let mut a = r.word();
    a = a & !0xF | if r.is(0.8) { 2 } else { r.below(16) };
    a = a & !0xE0 | r.of(&[0x20, 0x20, 0x20, 0x80, 0x80, 0x80, 0xA0, 0, 0x40]);
    for (b, p) in [(0x100, 0.3), (0x800, 0.1), (0x1000, 0.15), (0x2000, 0.1), (0x4000, 0.15), (0x2_0000, 0.1), (0x4_0000, 0.3), (0x80_0000, 0.3), (0x200_0000, 0.25), (0x400_0000, 0.25)] {
        a = r.bit(a, b, p);
    }
    let mut b = r.word();
    for (k, p) in [(2, 0.4), (0x400, 0.2), (0x4000, 0.25), (0x2_0000, 0.1), (0x4_0000, 0.2), (0x40_0000, 0.4), (0x80_0000, 0.3), (0x200_0000, 0.05), (0x400_0000, 0.25)] {
        b = r.bit(b, k, p);
    }
    let (at, t) = (r.below(9), r.f(0.0, 1.0));
    let speed = r.f(-0.5, 0.5);
    let t = if r.is(0.2) { r.of(&[0.0, 0.1, 0.5, 0.9, 0.95, 1.0]) } else { t };
    put_walker(s, o + 0xAC, at, t, speed);
    let p = point(s, at);
    let place = [p[0] + STEP * t + r.f(-3.0, 3.0), p[1] + r.f(-22.0, 22.0), r.f(-3.0, 8.0)];
    let (sin, cos) = r.f(-0.6, 0.6).sin_cos();
    let step = if r.is(0.1) { 0.0 } else { r.f(-3.0, 15.0) };
    // (Never quite level: no edge of the ground is parallel to its planes, see func_80000E94.)
    let tilt = r.f(0.002, 0.3) * r.of(&[-1.0f32, 1.0]);
    let (st, ct) = tilt.sin_cos();
    for (off, v) in [(0x20, [sin, -cos, 0.0]), (0x30, [cos * ct, sin * ct, st]), (0x40, [-cos * st, -sin * st, ct]), (0x50, place)] {
        put3(s, o + off, v);
        wf(s, o + off + 0xC, if off == 0x50 { 1.0 } else { 0.0 });
    }
    put3(s, o + 0x16C, [place[0] - step * cos, place[1] - step * sin, place[2]]);
    let next = [place[0] + r.f(-3.0, 9.0), place[1] + r.f(-9.0, 9.0), place[2] + r.f(-1.0, 1.0)];
    put3(s, o + 0x2CC, next);
    let lean = [r.f(-0.3, 0.3), r.f(-0.3, 0.3)];
    for off in [0x194, 0x160] {
        let up = if off == 0x160 { 1.0 } else { -1.0 };
        put3(s, o + off, [lean[0], lean[1], up]);
    }
    let speed = if r.is(0.3) { r.f(-20.0, 200.0) } else { r.f(100.0, 700.0) };
    wf(s, o + 0x1A0, speed);
    put3(s, o + 0x1B8, [speed * cos, speed * sin, r.f(-60.0, 60.0)]);
    for off in [0x264, 0x308, 0x30C, 0x310, 0x110] {
        let x = if r.is(0.3) { 0.0 } else { r.f(-1.0, 6.0) };
        let x = if r.is(0.2) { r.of(&[0.01, 5.0, 2.0]) } else { x };
        wf(s, o + off, x);
    }
    for k in 0..6 {
        wf(s, o + 0x270 + 4 * k, r.f(0.1, 1.5));
        wf(s, o + 0x288 + 4 * k, r.f(0.0, 1.2));
        let flags = r.word() & !0x1C | if r.is(0.1) { 4 } else { 0 } | if r.is(0.25) { 8 } else { 0 } | if r.is(0.05) { 0x10 } else { 0 };
        wr(s, o + 0x2A0 + 4 * k, flags);
    }
    // A stretch of the track where the way may fork.
    let near = rf(s, BOUNDS + 4 * r.below(15)) + r.f(-0.01, 0.01);
    wf(s, o + 0xE0, near);
    wf(s, o + 0xE8, near + 0.02);
    let far = match r.below(6) {
        0 => 998 + r.below(5),
        1 => 398 + r.below(5),
        2 | 3 => r.below(110),
        _ => r.below(2500),
    };
    let on = |r: &mut Rng| if r.is(0.1) { 0 } else { mesh(r.below(STRIPS)) };
    let (g, h) = (on(r), on(r));
    for (off, v) in [(0x60, a), (0x64, b), (0xD0, 0), (0xD4, 0), (0xD8, 0), (0xEC, g), (0x13C, PIECE), (0x140, h), (0x210, r.below(4)), (0x26C, r.word()), (0x31C, if i == 0 && r.is(0.3) { PUFFS } else { 0 }), (0x344, 0), (0x348, 0), (0x1998, far), (0x1E6C, r.below(9)), (0x1E70, seat(i))] {
        wr(s, o + off, v);
    }
    if r.is(0.4) {
        wr(s, o + 0x344, HERE + 0x800);
        wr(s, HERE + 0x804, 0);
    }
    // Who sits in it.
    let q = seat(i);
    for (off, v) in [(8, r.word()), (0xC, if a & 0x20 != 0 && r.is(0.9) { q + 0x80 } else { 0 }), (0x18, q + 0x40), (0x40, if r.is(0.3) { 2 } else { r.below(23) }), (0x78, r.below(4)), (0x80, r.word()), (0x84, r.word())] {
        wr(s, q + off, v);
    }
    (wb(s, q + 0x10, i as u8), wf(s, q + 0x74, r.f(0.0, 30.0)), wf(s, q + 0x2C, r.f(300.0, 700.0)));
    wb(s, q + 0x86, if r.is(0.5) { 1 } else { r.below(9) as u8 });
}

/// Up to three pods on a track, the controllers in use, a camera listening.
fn put_race(seed: u64) -> (State, Rng) {
    let mut r = Rng(seed);
    let cursor = if r.is(0.7) { HEAP_8MB.cursor } else { 0x8019_8820 + (r.below(0x6_0000) & !3) };
    let mut s = state(seed, cursor);
    let r = &mut r;
    let callbacks = std::array::from_fn(|_| if r.is(0.8) { MARK } else { 0 });
    let many = 1 + r.below(3);
    put_track(&mut s, r);
    put_ground(&mut s, seed, r);
    for i in 0..3 {
        put_pod(&mut s, r, i);
    }
    for i in 1..3 {
        // (Another close by.)
        if r.is(0.6) {
            for from in [0x50, 0x16C, 0x2CC] {
                let v = row(&s, pod(0) + from).map(|x| x + r.f(-9.0, 9.0));
                put3(&mut s, pod(i) + from, v);
            }
        }
    }
    put_pools(&mut s, seed, many, callbacks);
    put_sounds(&mut s, seed, r);
    let dt = if r.is(0.3) { 1.0 / 60.0 } else { f64::from(r.f(0.002, 0.06)) };
    s.rdram.mem().write_f64(TIME, dt);
    wf(&mut s, TIME + 8, dt as f32);
    s.rdram.mem().write_f64(NOW, f64::from(r.f(10.0, 500.0)));
    wr(&mut s, MEMORY, r.of(&[0x40_0000, 0x80_0000]));
    let players = r.below(4);
    for k in 0..4 {
        for a in [HELD, PRESSED, LET_GO] {
            let v = r.word() & r.word();
            wr(&mut s, a + 4 * k, v);
        }
        (wf(&mut s, SIDES + 4 * k, r.f(-1.0, 1.0)), wf(&mut s, UPS + 4 * k, r.f(-1.0, 1.0)));
        wr(&mut s, 0x8011_B1BC + 4 * k, if k < players { seat(k) } else { 0 });
        wr(&mut s, 0x8011_C8A0 + 4 * k, r.below(4));
        wf(&mut s, 0x800A_6670 + 4 * k, r.f(0.0, 1.0));
    }
    // What the last look at the ground found.
    let last = if r.is(0.3) { 0 } else { mesh(r.below(STRIPS)) };
    wr(&mut s, 0x800A_E8D8, last);
    // Which track; the switches of the tests; a pod's cells.
    wr(&mut s, 0x800A_5B6C, r.below(8));
    for a in [0x8009_B7D0, 0x8009_B7D8, 0x800A_5998, 0x800A_5B5C] {
        let v = if r.is(0.6) { 0 } else { r.word() & !0x400 };
        wr(&mut s, a, v);
    }
    for k in 0..15 {
        wf(&mut s, 0x8011_C858 + 4 * k, r.f(-100.0, 300.0));
    }
    wr(&mut s, NEAR_COUNT, r.below(3));
    for k in 0..2 {
        let away = if r.is(0.3) { r.f(990.0, 1010.0) } else { r.f(0.0, 2500.0) };
        let p = row(&s, POD + 0x50);
        put3(&mut s, NEAR + 0xC * k, [p[0], p[1] + away, p[2]]);
    }
    s.randomise_memory(seed ^ 0x4E7E, HERE, 0x200);
    // (The pod's frame, and up.)
    for k in 0..16 {
        let v = word(&s, POD + 0x20 + 4 * k);
        wr(&mut s, HERE + 4 * k, v);
    }
    put3(&mut s, HERE + 0x40, [r.f(-0.5, 0.5), r.f(-0.5, 0.5), 0.9]);
    put_flash(&mut s, seed, r);
    s.ctx.gpr[A0] = sext(POD);
    (s, r.clone())
}

/// The arguments of func_8006A49C: the pod's next place at [`HERE`], its last one, a normal,
/// its angles.
fn put_over(s: &mut State) {
    let next = row(s, POD + 0x2CC);
    put3(s, HERE, next);
    (s.ctx.gpr[A1], s.ctx.gpr[A2], s.ctx.gpr[A3]) = (sext(HERE), sext(POD + 0x16C), sext(HERE + 0x40));
    wr(s, SP_AT + 0x10, POD + 0x2E4);
}

/// What seldom comes by itself, for func_8006FEE8: limits met exactly, another pod at the
/// same place or just out of reach, the pod left out of the search, a frame that leans.
fn put_limits(s: &mut State, r: &mut Rng) {
    if r.is(0.3) {
        let index = r.word() as u16;
        wh(s, POD + 4, index);
    }
    if r.is(0.1) {
        wh(s, POD + 6, 0x100);
    }
    wf(s, POD + 0x28, r.f(-0.3, 0.3));
    let q = seat(0);
    if r.is(0.4) {
        // (A computer's of the kind that burns in a crowd.)
        let a = word(s, FLAGS) & !0x7060 | 0x80;
        (wr(s, FLAGS, a), wr(s, q + 0x40, 2), wr(s, q + 0x78, 2 + r.below(3)));
        let speed = r.of(&[200.0f32, 200.5, 300.0, 300.0]);
        wf(s, POD + 0x1A0, speed);
        let away = r.of(&[0.0f32, 0.0, 98.0, 102.0, 104.0]);
        let p = row(s, POD + 0x50);
        put3(s, pod(1) + 0x50, [p[0], p[1] + away, p[2]]);
    }
    if r.is(0.1) {
        wf(s, q + 0x74, 10.0);
    }
    if r.is(0.3) {
        // (As fast as it can be, or three quarters of that.)
        let speed = r.of(&[300.0f32, 400.0]);
        (wf(s, POD + 0x7C, 400.0), wf(s, POD + 0x1A0, speed));
        let a = word(s, FLAGS) & !0x7000 | 0x80_0000;
        wr(s, FLAGS, a);
    }
}

/// A computer's that races far away, just at a point of the track.
fn put_far(s: &mut State, r: &mut Rng) {
    if r.is(0.15) {
        let (a, b) = (word(s, FLAGS) & !0x2F | 2, word(s, MORE) & !0x400_0000);
        (wr(s, FLAGS, a), wr(s, MORE, b), wr(s, POD + 0x1998, 2000), wr(s, POD + 0xB4, 0));
    }
}

/// None of the lower bits of the flags or of the second word of them, now and then.
fn put_few(s: &mut State, r: &mut Rng) {
    for (a, keep) in [(FLAGS, 0xF800_0000), (MORE, 0xF800_0000)] {
        if r.is(0.15) {
            let v = word(s, a) & (keep | if a == FLAGS { r.word() & 0xA0 } else { 0 });
            wr(s, a, v);
        }
    }
}

/// What a mesh must have to be looked at: every bit of the first word, one of the second.
const ALL_OF: u32 = 0x8009_A28C;
const ONE_OF: u32 = 0x8009_A290;

/// A group (a node of the type 0x5064) of the one track.
const GROUP: u32 = 0x8071_0800;

/// Those, and the track in a group that hasn't every bit itself (its words `+4` and `+8`):
/// they are only asked of what is in a group.
fn put_masks(s: &mut State, r: &mut Rng) {
    let (all, one) = (r.word() & r.word() & !4, r.word() | 1);
    (wr(s, ALL_OF, all), wr(s, ONE_OF, one));
    let has = if r.is(0.4) { all } else { all | 4 };
    let of = if r.is(0.4) { 1 << r.below(32) } else { u32::MAX };
    (wr(s, PIECE + 4, has), wr(s, PIECE + 8, of));
    for off in (0..0x40).step_by(4) {
        let v = word(s, PIECE + off);
        wr(s, GROUP + off, v);
    }
    for (off, v) in [(0, 0x5064), (4, u32::MAX), (8, u32::MAX), (0x14, 1), (0x18, GROUP + 0x80), (0x80, PIECE)] {
        wr(s, GROUP + off, v);
    }
    wr(s, POD + 0x13C, GROUP);
    if r.is(0.15) {
        wf(s, POD + 0x1A0, r.of(&[150.0f32, 150.5]));
    }
}

/// The throttle at the limit `at` of [`game::misc`]'s `not_starting`, either way, as it is
/// looked at once the pod's flags allow it.
fn put_throttle(s: &mut State, r: &mut Rng, at: u32) {
    if r.is(0.15) {
        let x = rf(s, at) * r.of(&[1.0f32, -1.0]);
        wf(s, POD + 0x18C, x);
        let a = word(s, FLAGS) & !0x5000 | 0x2000;
        wr(s, FLAGS, a);
    }
}

/// A pod that hardly moves, or a slope that pulls by exactly 1.0; two walls close together
/// around where it is.
fn put_slow(s: &mut State, r: &mut Rng) {
    if r.is(0.3) {
        // (Its speed is what [o + 0x240] adds, func_80068410; it goes up a little.)
        let speed = r.of(&[1.0f32, 1.5, 0.0, 0.5, 3.0]);
        for (off, x) in [(0x240, speed), (0x18C, 0.0), (0x1A4, 0.0), (0x1A8, 0.0), (0x1DC, 0.0), (0x1E0, 0.0), (0x1E4, 0.0), (0x2FC, 0.0)] {
            wf(s, POD + off, x);
        }
        wf(s, POD + 0x38, r.f(-0.2, 0.9));
        let a = word(s, FLAGS) & !0x0480_7200;
        wr(s, FLAGS, a);
        let q = word(s, seat(0) + 8) & !8;
        wr(s, seat(0) + 8, q);
    }
    if r.is(0.2) {
        let mut pull = [0.0; 3];
        pull[r.below(3) as usize] = r.of(&[1.0f32, -1.0]);
        put3(s, POD + 0x1C4, pull);
        let a = word(s, FLAGS) & !0x7000;
        wr(s, FLAGS, a);
    }
    if r.is(0.2) {
        let y = rf(s, POD + 0x170).floor() as i16;
        for (k, y) in [(0, y - r.below(3) as i16), (1, y + 1 + r.below(3) as i16)] {
            let [p, q, u, v] = [[-200, y, -100], [700, y, -100], [700, y, 100], [-200, y, 100]];
            put_mesh(s, WALLS + k, ground(7), 0, &[[p, q, u], [p, u, v], [u, q, p], [v, u, p]]);
        }
    }
}

/// The ground left as it was (both bits of the second word), the last normal's height at its
/// limit, the pod just at the height 0.0 or 12.0.
fn put_height(s: &mut State, r: &mut Rng, high: f32) {
    if r.is(0.25) {
        let b = word(s, MORE) | 0xC0_0400;
        (wr(s, MORE, b), wr(s, POD + 0x1998, 200 + r.below(600)));
        let a = word(s, FLAGS) & !0x200_0000 | 0x400_0000;
        wr(s, FLAGS, a);
        let least = rf(s, 0x800A_D5AC);
        wf(s, POD + 0x168, if r.is(0.5) { least } else { 1.0 });
        (wf(s, POD + 0x2D4, 8.0), wf(s, POD + 0x188, 8.0 - high));
    }
}

/// How much it turns such that 0.5 of it is left, or -0.5 ([`game::math::func_80081700`]).
fn put_bias(s: &mut State, r: &mut Rng) {
    if r.is(0.2) {
        let dt = s.rdram.mem().read_f64(TIME) as f32;
        let mut t = s.clone();
        (t.ctx.fpr[12].set_fl(1.5), t.ctx.fpr[14].set_fl(dt));
        t.run(game::math::func_80081700);
        let left = t.ctx.fpr[0].fl();
        let x = (0.5 / left).to_bits();
        if let Some(x) = (x - 4..x + 4).map(f32::from_bits).find(|x| x * left == 0.5) {
            wf(s, POD + 0x1F4, x * r.of(&[1.0f32, -1.0]));
        }
    }
}

/// A step of exactly 200.0, 200.5, 0.5 or 0.0 a second, clocks that end in this frame, the
/// speed the most it can be, nothing given.
fn put_step(s: &mut State, r: &mut Rng) {
    if r.is(0.4) {
        let dt = 0.0625;
        s.rdram.mem().write_f64(TIME, dt);
        wf(s, TIME + 8, dt as f32);
        let speed = r.of(&[200.0f32, 200.0, 200.5, 0.5, 0.0]);
        let next = row(s, POD + 0x2CC).map(|x| (x * 8.0).round() / 8.0);
        put3(s, POD + 0x2CC, next);
        put3(s, POD + 0x16C, [next[0] - speed * dt as f32, next[1], next[2]]);
        wf(s, POD + 0x7C, r.of(&[200.0f32, 200.0, 100.0, 400.0]));
        wf(s, POD + 0x1A4, r.of(&[0.0f32, 0.5, 5.0]));
        wf(s, POD + 0x310, r.of(&[0.0625f32, 0.0625, 3.0]));
        let (a, b) = (word(s, FLAGS) & !0x5000 | 0x4_0000, word(s, MORE) | 0x4000);
        (wr(s, FLAGS, a), wr(s, MORE, b));
    }
}

/// The pod's flags, the second word of them.
const FLAGS: u32 = POD + 0x60;
const MORE: u32 = POD + 0x64;

/// Whether the pod is stepped as a near one: near, a player's, or with the bit 26.
fn stepped(s: &State) -> bool {
    word(s, POD + 0x1998) < 1000 || word(s, FLAGS) & 0x20 != 0 || word(s, MORE) & 0x400_0000 != 0
}

/// What a pod that starts again has: how long until it goes on, its parts mended.
fn again(s: &State, after: &State, wait: f32, most: u32) -> Result<(), TestCaseError> {
    if word(s, FLAGS) & 0x4000 != 0 {
        prop_assert_eq!([0x50, 0x54, 0x60, 0x64, 0x288, 0x30C].map(|off| word(after, POD + off)), [0x50, 0x54, 0x60, 0x64, 0x288, 0x30C].map(|off| word(s, POD + off)));
        return Ok(());
    }
    prop_assert_eq!(word(after, FLAGS) & 0x4000, 0x4000);
    prop_assert_eq!(rf(after, POD + 0x30C), wait);
    for k in 0..6 {
        let [part, flags] = [0x288, 0x2A0].map(|off| POD + off + 4 * k);
        prop_assert_eq!(rf(after, part), rf(s, part).min(rf(s, most)));
        prop_assert_eq!(word(after, flags), word(s, flags) & !8);
    }
    // (The place is looked at on the way as it is walked, the pod put there where it is.)
    alone(after, POD + 0x50, 25.0)
}

/// Nobody that can be found is within `least` of the place at `at`.
fn alone(s: &State, at: u32, least: f32) -> Result<(), TestCaseError> {
    let here = row(s, at);
    for i in 1..word(s, pool(0) + 8) {
        let there = row(s, pod(i) + 0x50);
        let far: f32 = (0..3).map(|k| (here[k] - there[k]) * (here[k] - there[k])).sum();
        prop_assert!(far > least * least || word(s, pool(0) + 0x24) == 0, "{} {:?} {:?}", i, here, there);
    }
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1024))]

    #[test]
    fn func_80070BBC(seed: u64) {
        let _rom = install_rom_doubles();
        let (mut s, mut r) = put_race(seed);
        let seen = r.is(0.5);
        (s.ctx.gpr[A1], s.ctx.gpr[A2]) = (sext(HERE), if seen { u64::from(r.word() | 1) } else { 0 });
        let after = run("func_80070BBC", misc::func_80070BBC, &s)?;
        alone(&after, HERE + 0x30, 29.99)?;
    }

    #[test]
    fn func_80070E98(seed: u64) {
        let _rom = install_rom_doubles();
        let (s, _) = put_race(seed);
        let after = run("func_80070E98", misc::func_80070E98, &s)?;
        again(&s, &after, if word(&s, FLAGS) & 0x100 != 0 { 1.0 } else { 5.0 }, 0x800A_D880)?;
    }

    #[test]
    fn func_8007134C(seed: u64) {
        let _rom = install_rom_doubles();
        let (mut s, mut r) = put_race(seed);
        put_few(&mut s, &mut r);
        let after = run("func_8007134C", misc::func_8007134C, &s)?;
        let computer = word(&s, FLAGS) & 0x80 != 0 && word(&s, MORE) & 0x400_0000 == 0;
        let (wait, most) = match (computer, word(&s, FLAGS) & 0x100 != 0) {
            (true, true) => (1.0, 0x800A_D880),
            (true, false) => (5.0, 0x800A_D880),
            _ => (10.0, 0x800A_D8B8),
        };
        again(&s, &after, wait, most)?;
    }

    #[test]
    fn func_8006FDE4(seed: u64) {
        let _rom = install_rom_doubles();
        let (mut s, mut r) = put_race(seed);
        if r.is(0.8) {
            let a = word(&s, POD + 0x60);
            wr(&mut s, POD + 0x60, a | 0x1000);
        }
        let after = run("func_8006FDE4", misc::func_8006FDE4, &s)?;
        let was = word(&s, FLAGS);
        prop_assert_eq!(word(&after, FLAGS) & 0x1000, 0);
        if was & 0x1000 == 0 || was & 0xF != 2 {
            prop_assert_eq!(word(&after, FLAGS), was & !0x1000);
            prop_assert_eq!(row(&after, POD + 0x50), row(&s, POD + 0x50));
        } else {
            prop_assert_eq!(word(&after, FLAGS) & 0x4000, 0x4000);
        }
    }

    #[test]
    fn func_8006FEE8(seed: u64) {
        let _rom = install_rom_doubles();
        let (mut s, mut r) = put_race(seed);
        put_limits(&mut s, &mut r);
        put_few(&mut s, &mut r);
        let after = run("func_8006FEE8", misc::func_8006FEE8, &s)?;
        // (Whatever was to be wrecked is.)
        prop_assert_eq!(word(&after, FLAGS) & 0x1000, 0);
        if word(&after, POD + 0x31C) != 0 {
            prop_assert!(rf(&after, POD + 0x268) >= 5.0);
        }
    }

    #[test]
    fn func_8006907C(seed: u64) {
        let _rom = install_rom_doubles();
        let (mut s, mut r) = put_race(seed);
        put_slow(&mut s, &mut r);
        put_throttle(&mut s, &mut r, 0x800A_D538);
        put_few(&mut s, &mut r);
        (s.ctx.gpr[A1], s.ctx.gpr[A2], s.ctx.gpr[A3]) = (sext(POD + 0x16C), sext(HERE), sext(POD + 0x30));
        let after = run("func_8006907C", misc::func_8006907C, &s)?;
        if !stepped(&s) || word(&s, MORE) & 0x80_0000 != 0 {
            prop_assert_eq!(row(&after, POD + 0x154), [0.0; 3]);
        }
    }

    #[test]
    fn func_8006A49C(seed: u64) {
        let _rom = install_rom_doubles();
        let (mut s, mut r) = put_race(seed);
        put_height(&mut s, &mut r, 0.0);
        put_throttle(&mut s, &mut r, 0x800A_D5B0);
        put_few(&mut s, &mut r);
        put_far(&mut s, &mut r);
        put_over(&mut s);
        let after = run("func_8006A49C", misc::func_8006A49C, &s)?;
        prop_assert_eq!(word(&after, POD + 0x184), after.ctx.fpr[0].u32l());
        if !stepped(&s) {
            prop_assert_eq!((rf(&after, POD + 0x184), row(&after, HERE + 0x40)), (2.0, [0.0, 0.0, 1.0]));
            prop_assert_eq!(word(&after, POD + 0x140), word(&s, POD + 0xEC));
        }
    }

    #[test]
    fn func_8006A9D4(seed: u64) {
        let _rom = install_rom_doubles();
        let (mut s, mut r) = put_race(seed);
        put_few(&mut s, &mut r);
        put_far(&mut s, &mut r);
        put_over(&mut s);
        let after = run("func_8006A9D4", misc::func_8006A9D4, &s)?;
        prop_assert_eq!(after.ctx.fpr[0].fl(), if stepped(&s) { 0.0 } else { 2.0 });
        prop_assert_eq!(word(&after, MORE) & 0x200, 0);
    }

    #[test]
    fn func_8006B568(seed: u64) {
        let _rom = install_rom_doubles();
        let (mut s, mut r) = put_race(seed);
        put_masks(&mut s, &mut r);
        put_bias(&mut s, &mut r);
        put_few(&mut s, &mut r);
        let after = run("func_8006B568", misc::func_8006B568, &s)?;
        prop_assert_eq!(row(&after, POD + 0x16C), row(&s, POD + 0x50));
        prop_assert_eq!(word(&after, 0x8011_C850), word(&s, POD + 0x1F8));
        prop_assert_eq!(row(&after, POD + 0x50), row(&after, POD + 0x2CC));
        if word(&s, FLAGS) & 0x200_0000 != 0 {
            prop_assert_eq!([word(&after, POD + 0x140), word(&after, MORE) & 0x2000_0000], [word(&s, POD + 0xEC), 0x2000_0000]);
        }
    }

    #[test]
    fn func_8006C0D4(seed: u64) {
        let _rom = install_rom_doubles();
        let (mut s, mut r) = put_race(seed);
        put_masks(&mut s, &mut r);
        put_step(&mut s, &mut r);
        put_height(&mut s, &mut r, 12.0);
        put_few(&mut s, &mut r);
        let after = run("func_8006C0D4", misc::func_8006C0D4, &s)?;
        prop_assert_eq!(word(&after, POD + 0x1ED8), 0);
        let [was, now] = [&s, &after].map(|s| rf(s, POD + 0x308));
        prop_assert!(now == was || was > 0.0 && now < was && now > was - 0.07, "{} {}", was, now);
    }
}
