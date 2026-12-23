//! A pod's engines placed and lit (func_800784F8), game::misc. Recompiled C
//! vs Rust with the callees as C. The model replays the callees' C on a copy
//! of the state in the same order with the same arguments, adding the
//! function's own loads and stores; whole RDRAM (and the registers `compare`
//! checks) is compared.

// Tests are named after the functions (func_800784F8), capitals included.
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

fn bits(x: f32) -> u64 {
    sext(x.to_bits())
}

/// A node at `n` (0x400 bytes): type 0x3064 with a child, which has a
/// material (`kind` above 0) with a texture and a colour (above 1).
fn node(s: &mut State, n: u32, kind: u8) {
    let (child, mat, texture, colour) = (n + 0x100, n + 0x140, n + 0x180, n + 0x200);
    for (a, v) in [
        (n, 0x3064),
        (n + 0x14, 1),
        (n + 0x18, n + 0x80),
        (n + 0x80, child),
        (child, if kind > 0 { mat } else { 0 }),
        (mat + 8, if kind > 1 { texture } else { 0 }),
        (mat + 0xC, if kind > 1 { colour } else { 0 }),
    ] {
        wr(s, a, v);
    }
}

/// The C of func_800181BC as the ports call it: a node shown or hidden.
fn shown(w: &mut State, frame: u32, n: u32, on: bool) {
    wr(w, SP_AT - frame + 0x10, if on { 2 } else { 3 });
    let v = if on { 3 } else { (-4i64) as u64 };
    call_c(w, frame, &[(A0, sext(n)), (A1, 2), (A2, v), (A3, 0x10)], imports::func_800181BC);
}


/// A quiet stream of numbers from a seed, `-1.0..1.0`.
struct Stream(u64);

impl Stream {
    fn next(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(0x5851_F42D_4C95_7F2D).wrapping_add(0x1405_7B7E_F767_814F);
        ((self.0 >> 40) as u32 as i32 - 0x80_0000) as f32 / 8_388_608.0
    }
}

// ---- func_800784F8: a pod's engines placed and lit ----

const POD: u32 = 0x8030_0000;
const LIST: u32 = 0x8031_0000;
const INFO: u32 = 0x8031_1000;
const KIND: u32 = 0x8031_1100;
const SURFACE: u32 = 0x8031_1200;
const NODES: u32 = 0x8032_0000;
const GEOMETRY: u32 = 0x8033_0000;
const DT: u32 = 0x8012_0BF0;
const PLANET: u32 = 0x800A_59FC;
/// The function's floats, in order from `0x800ADAA0`: the speed's scale, the
/// sizes', the turn's part, the two dusts', the tubes' width, turn factors and
/// the second's width.
const K: u32 = 0x800A_DAA0;
/// The nodes of the list the function (and the ties' callee) uses.
const PLACES: [u32; 13] = [0xEC, 0x10C, 0x110, 0x114, 0x118, 0x28, 0x2C, 0x30, 0x34, 0x18, 0x1C, 0x20, 0x24];

/// The pool of "Toss" elements the dust's callee takes one from.
const TOSS: u32 = 0x546F_7373;
const POOL_LIST: u32 = 0x8030_A000;
const POOL: u32 = 0x8030_A100;
const ELEMENTS: u32 = 0x8030_B000;
/// func_8005F31C, a verified callback: `[elem + 0x14] += 1`, `[elem + 0x18]
/// = arg` (see indirect.rs).
const MARK: u32 = 0x8005_F31C;

/// Four elements without nodes, free (bit 8 of `+6`) by `free`'s bits.
fn put_toss(s: &mut State, seed: u64, free: u32) {
    s.randomise_memory(seed ^ 0x546F, ELEMENTS, 0x400);
    for (a, v) in [(0x800A_2170, POOL_LIST), (POOL_LIST, POOL), (POOL_LIST + 4, 0), (POOL, TOSS), (POOL + 8, 4), (POOL + 0xC, 0x100), (POOL + 0x10, ELEMENTS), (POOL + 0x24, MARK)] {
        wr(s, a, v);
    }
    for i in 0..4 {
        let e = ELEMENTS + 0x100 * i;
        let v = word(s, e + 4) & !0x100 | (free >> i & 1) << 8;
        for (off, v) in [(0, TOSS), (4, v), (0x78, 0)] {
            wr(s, e + off, v);
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
struct Seen {
    ties: Vec<u32>,
    /// Speed, turn.
    pace: [f32; 2],
    /// The burners' width and length.
    size: [f32; 2],
    /// Each burner's colours and alpha.
    lit: [[f32; 4]; 2],
    scroll: f32,
    dust: u32,
    hidden: usize,
    cables: Vec<u32>,
    tubes: Vec<f32>,
}

fn engines_model(s: &State) -> (State, Seen) {
    const F: u32 = 0x1A8;
    let fr = SP_AT - F;
    let at = |k: u32| sext(fr + k);
    let mut w = s.clone();
    let mut seen = Seen::default();
    let o = s.ctx.gpr[A0] as u32;
    saves(&mut w, s, F, &[(0x2C, RA), (0x28, S0)]);
    wr(&mut w, fr + 0x88, 0);
    wr(&mut w, fr + 0x84, 0);
    let list = word(s, o + 0x344);
    if list == 0 {
        return (w, seen);
    }
    w.ctx.gpr[S0] = sext(o);
    let kind = word(s, word(s, word(s, o + 0x1E70) + 0x18));
    let e = 0x800A_5CA0u32.wrapping_add(kind.wrapping_mul(0x6C));
    let t = |off: u32| word(s, list + off);
    let copy = |w: &mut State, to: u64, from: u64| call_c(w, F, &[(A0, to), (A1, from)], imports::func_800156DC);
    let vector = |w: &mut State, to: u64, from: u32| call_c(w, F, &[(A0, to), (A1, sext(from))], imports::func_80015288);
    let give = |w: &mut State, n: u32, mat: u32| call_c(w, F, &[(A0, sext(n)), (A1, sext(mat))], imports::func_80017BA8);
    if t(0xEC) != 0 {
        shown(&mut w, F, t(0xEC), true);
    }
    copy(&mut w, at(0xE4), sext(o + 0x20));
    let rise = rf(s, o + 0x250);
    if kind == 14 {
        wr(&mut w, fr + 0x88, 1);
    }
    let four = t(0xC) != 0 && t(0x10) != 0;
    if four {
        wr(&mut w, fr + 0x84, 1);
    }
    if kind != 14 {
        let joint = |w: &mut State, out: u32, engine: u32| {
            let mat = o + 0x390 + 0x40 * engine;
            vector(w, at(out), mat + 0x30);
            vector(w, at(0x9C), e + 0x3C);
            if engine % 2 == 0 {
                let x = rf(w, fr + 0x9C);
                wf(w, fr + 0x9C, -x);
            }
            call_c(w, F, &[(A0, at(0x9C)), (A1, at(0x9C)), (A2, sext(mat))], imports::func_80016BF4);
            call_c(w, F, &[(A0, at(out)), (A1, at(0x9C)), (A2, at(out))], imports::func_80015328);
        };
        let mut tie = |w: &mut State, which: u32| {
            for off in [0xB4, 0xA8] {
                let z = rf(w, fr + off + 8) + rise;
                wf(w, fr + off + 8, z);
            }
            seen.ties.push(which);
            call_c(w, F, &[(A0, sext(o)), (A1, u64::from(which)), (A2, at(0xB4)), (A3, at(0xA8))], imports::func_800738D4);
        };
        joint(&mut w, 0xB4, 0);
        if four {
            joint(&mut w, 0xA8, 3);
            tie(&mut w, 2);
            joint(&mut w, 0xB4, 2);
        }
        joint(&mut w, 0xA8, 1);
        tie(&mut w, 1);
    }
    let speed = rf(s, o + 0x1A0);
    let x = (speed * rf(s, K)).clamp(0.0, 1.0);
    let u = (rf(s, o + 0x1EC) / 60.0).clamp(-1.0, 1.0);
    seen.pace = [x, u];
    wr(&mut w, fr + 0x40, o + 0x390);
    wr(&mut w, fr + 0x3C, o + 0x3D0);
    wf(&mut w, fr + 0x70, x);
    wf(&mut w, fr + 0x6C, u);
    let mut material = [0u64; 2];
    for k in 0..2 {
        call_c(&mut w, F, &[(A0, sext(t([0x114, 0x118][k])))], imports::func_8000E8C4);
        material[k] = w.ctx.gpr[V0];
        wr(&mut w, fr + [0x5C, 0x58][k], material[k] as u32);
    }
    for k in 0..2u32 {
        let (mat, out, n) = (o + 0x390 + 0x40 * k, o + 0x1410 + 0x40 * k, t(0x10C + 4 * k));
        copy(&mut w, at(0x124), sext(mat));
        vector(&mut w, at(0x9C), e + 0x54);
        if k == 1 {
            let v = rf(&w, fr + 0x9C);
            wf(&mut w, fr + 0x9C, -v);
        }
        call_c(&mut w, F, &[(A0, at(0x9C)), (A1, at(0x9C)), (A2, at(0x124))], imports::func_80016BF4);
        for j in 0..3 {
            let v = rf(&w, fr + 0x154 + 4 * j) + rf(&w, fr + 0x9C + 4 * j);
            wf(&mut w, fr + 0x154 + 4 * j, v);
            for (to, row) in [(0x134, 0x20), (0x144, 0x10)] {
                let v = word(s, mat + row + 4 * j);
                wr(&mut w, fr + to + 4 * j, v);
            }
        }
        wr(&mut w, fr + 0x44, out);
        copy(&mut w, sext(out), at(0x124));
        if n != 0 {
            shown(&mut w, F, n, true);
            give(&mut w, n, out);
        }
    }
    let c = rf(s, K + 4);
    let wide = rf(s, e + 0x60) * c;
    let long = -((3.0 * x + 9.0) * c);
    seen.size = [wide, long];
    wr(&mut w, fr + 0x34, o + 0x1490);
    wr(&mut w, fr + 0x30, o + 0x14D0);
    wf(&mut w, fr + 0x78, wide);
    wf(&mut w, fr + 0x44, long);
    for mat in [0x1490, 0x14D0] {
        call_c(&mut w, F, &[(A0, sext(o + mat)), (A1, bits(wide)), (A2, bits(wide)), (A3, bits(long))], imports::func_80017520);
    }
    for (n, mat) in [(0x114, 0x1490), (0x118, 0x14D0)] {
        if t(n) != 0 {
            give(&mut w, t(n), o + mat);
        }
    }
    let base = (x * 255.0).clamp(1.0, 50.0);
    let fast = (speed / 50.0).clamp(0.0, 1.0);
    for k in 0..2usize {
        let side = [-u, u][k].max(0.0);
        let mut alpha = ((1.0 - side * rf(s, K + 8)) * base).max(1.0);
        let mut hurt = 1.0 - rf(s, o + 0x218) / 100.0;
        for j in 0..3 {
            hurt = hurt.max(rf(s, o + [0x294, 0x288][k] + 4 * j));
            if word(s, o + [0x2AC, 0x2A0][k] + 4 * j) & 8 != 0 {
                hurt = 1.0;
            }
        }
        // (A bit makes it 1 even when a float is above; a later float above 1
        // wins again; all the same once held to 1.)
        let hurt = ((hurt - 0.5) * 2.0).clamp(0.0, 1.0);
        alpha = ((240.0 - alpha) * hurt + alpha) * fast;
        let white = -255.0 * (hurt * 4.0).min(1.0) + 255.0;
        let dark = word(s, o + 0x64) & 0x4000 != 0;
        let shade = if dark { 0.0 } else { white };
        let alpha = alpha.clamp(1.0, 254.0);
        seen.lit[k] = [shade, shade, shade, alpha];
        let own = if k == 0 { white } else { shade };
        for (off, v) in [0x17C, 0x178, 0x174].into_iter().zip([shade, own, own]) {
            wf(&mut w, fr + off - 0x10 * k as u32, v);
        }
        wf(&mut w, fr + [0x68, 0x64][k], alpha);
    }
    let dt = f64::from_bits(u64::from(word(s, DT)) << 32 | u64::from(word(s, DT + 4))) as f32;
    seen.scroll = (3.5 * x + 0.5) * dt;
    for k in 0..2usize {
        if material[k] == 0 {
            continue;
        }
        let [r, gr, b, a] = seen.lit[k].map(|v| v as i32 as u32);
        for (off, v) in [(0x10, gr), (0x14, b), (0x18, a)] {
            wr(&mut w, fr + off, v);
        }
        if k == 1 {
            wf(&mut w, fr + 0x44, 3.5 * x + 0.5);
        }
        call_c(&mut w, F, &[(A0, material[k]), (A1, 0), (A2, 0), (A3, u64::from(r))], imports::func_8000E9BC);
        call_c(&mut w, F, &[(A0, material[k]), (A1, 0), (A2, bits(seen.scroll))], imports::func_8003E0A0);
    }
    seen.dust = word(s, o + 0x60) >> 7 & 1;
    wr(&mut w, fr + 0x4C, seen.dust);
    for (mat, a, b, c) in [(0x1310, 0.1, rf(s, K + 0xC), rf(s, K + 0xC)), (0x12D0, rf(s, K + 0x10), -0.1, rf(s, K + 0x10))] {
        wf(&mut w, fr + 0x10, c);
        wf(&mut w, fr + 0x14, 10.0);
        wr(&mut w, fr + 0x18, seen.dust);
        w.ctx.gpr[V0] = u64::from(seen.dust);
        call_c(&mut w, F, &[(A0, sext(o)), (A1, sext(o + mat)), (A2, bits(a)), (A3, bits(b))], imports::func_80077C94);
    }
    let far = word(s, o + 0x1998) as i32;
    if kind == 14 || far >= 76 {
        for off in [0x28, 0x2C] {
            if t(off) != 0 {
                seen.hidden += 1;
                shown(&mut w, F, t(off), false);
            }
        }
        return (w, seen);
    }
    for k in 0..4u32 {
        let n = t(0x28 + 4 * k);
        if n == 0 {
            continue;
        }
        seen.cables.push(k);
        let out = o + 0x5D0 + 0x40 * k;
        wr(&mut w, fr + 0x44, out);
        wr(&mut w, fr + 0x14, out);
        wr(&mut w, fr + 0x10, kind);
        let (sx, sy) = ([1.0, -1.0][k as usize % 2], [1.0, -1.0][k as usize / 2]);
        call_c(&mut w, F, &[(A0, sext(o + 0x490)), (A1, sext(o + 0x390 + 0x40 * k)), (A2, bits(sx)), (A3, bits(sy))], imports::func_80075FC4);
        let z = rf(&w, out + 0x38) + rise;
        wf(&mut w, out + 0x38, z);
        give(&mut w, n, out);
    }
    if far >= 51 || word(s, o + 0x64) >> 24 & 1 != 0 {
        return (w, seen);
    }
    wr(&mut w, o + 0x64, word(s, o + 0x64) | 0x100_0000);
    for k in 0..2u32 {
        for off in [0xD8, 0xCC] {
            call_c(&mut w, F, &[(A0, at(off)), (A1, 0), (A2, 0), (A3, 0)], imports::func_80015268);
        }
        let turn = rf(s, o + 0x1EC) * rf(s, K + 0x18 + 4 * k);
        let mut r = rf(s, K + 0x14);
        wf(&mut w, fr + 0x198, r);
        if turn > 1.0 {
            r = rf(s, K + [0x14, 0x20][k as usize]) * turn;
        }
        let r = r.min(1.0);
        seen.tubes.push(r);
        for (off, v) in [(0x10, 1.0f32), (0x14, far as f32), (0x18, 50.0), (0x1C, 0.0)] {
            wf(&mut w, fr + off, v);
        }
        call_c(&mut w, F, &[(A0, sext(t(0x28 + 4 * k))), (A1, at(0xD8)), (A2, at(0xCC)), (A3, bits(r))], imports::func_800834F0);
    }
    (w, seen)
}

#[derive(Clone, Debug)]
struct Craft {
    seed: u64,
    own: bool,
    kind: u32,
    /// `[T + 0xC]`, `[T + 0x10]`.
    more: [bool; 2],
    /// Speed, turn, damage, rise.
    pace: [f32; 4],
    hurt: [f32; 6],
    bits: [bool; 6],
    /// Bits 14 and 24 of `[o + 0x64]`; bit 7 and the low four of `[o + 0x60]`;
    /// a bit that stops the dust.
    flags: [bool; 5],
    far: i32,
    /// 0: none; else [`node`]'s kind plus 1.
    nodes: [u8; 13],
    ground: u8,
    planet: u32,
    k: Option<[f32; 9]>,
}

fn craft() -> BoxedStrategy<Craft> {
    let speed = prop_oneof![3 => 0.0f32..1200.0, 2 => 0.0f32..60.0, 1 => -10.0f32..0.0, 1 => prop::sample::select(vec![0.0f32, 50.0, 1000.0, 200.0])];
    let turn = prop_oneof![4 => -80.0f32..80.0, 1 => prop::sample::select(vec![0.0f32, 60.0, -60.0, 34.0, -34.0])];
    let damage = prop_oneof![2 => 0.0f32..100.0, 2 => 40.0f32..60.0, 1 => 100.0f32..130.0, 1 => Just(0.0f32)];
    let hurt = || prop_oneof![3 => 0.0f32..0.5, 2 => 0.45f32..0.8, 1 => 0.0f32..1.2, 1 => Just(0.0f32)];
    let n = || prop_oneof![2 => Just(0u8), 1 => Just(1u8), 1 => Just(2u8), 4 => Just(3u8)];
    let far = prop_oneof![4 => 0i32..51, 2 => 51i32..76, 1 => 76i32..200, 1 => prop::sample::select(vec![50i32, 51, 75, 76, -1])];
    let small = || -0.05f32..0.05;
    (
        (any::<u64>(), prop::bool::weighted(0.97), prop_oneof![8 => 0u32..23, 1 => Just(14u32)], prop::array::uniform2(prop::bool::weighted(0.7))),
        ((speed, turn, damage, -3.0f32..3.0), prop::array::uniform6(hurt()), prop::array::uniform6(prop::bool::weighted(0.08))),
        (
            prop::bool::weighted(0.15),
            prop::bool::weighted(0.2),
            any::<bool>(),
            any::<bool>(),
            prop::bool::weighted(0.3),
        ),
        (far, [n(), n(), n(), n(), n(), n(), n(), n(), n(), n(), n(), n(), n()], 0u8..5, 0u32..9),
        prop::option::weighted(0.4, (0.0f32..0.01, small(), 0.0f32..2.0, (small(), small()), 0.0f32..1.2, small(), small(), 0.0f32..1.2)),
    )
        .prop_map(|((seed, own, kind, more), ((a, b, c, d), hurt, bits), (f0, f1, f2, f3, f4), (far, nodes, ground, planet), k)| Craft {
            seed,
            own,
            kind,
            more,
            pace: [a, b, c, d],
            hurt,
            bits,
            flags: [f0, f1, f2, f3, f4],
            far,
            nodes,
            ground,
            planet,
            k: k.map(|(a, b, c, (d, e), f, g, h, i)| [a, b, c, d, e, f, g, h, i]),
        })
        .boxed()
}

fn craft_state(c: &Craft) -> State {
    let mut s = state(c.seed);
    s.randomise_memory(c.seed ^ 0x84F8, POD, 0x2000);
    s.randomise_memory(c.seed ^ 0x84F9, LIST, 0x1300);
    s.randomise_memory(c.seed ^ 0x84FA, NODES, 0x3400);
    s.randomise_memory(c.seed ^ 0x84FB, GEOMETRY, 0x3400);
    s.randomise_memory(c.seed ^ 0x84FC, SP_AT - 0x400, 0x400);
    let mut r = Stream(c.seed);
    for mat in [0x20, 0x390, 0x3D0, 0x410, 0x450, 0x490, 0x12D0, 0x1310] {
        for k in 0..16 {
            let v = r.next();
            wf(&mut s, POD + mat + 4 * k, if k < 12 { v } else { v * 200.0 });
        }
    }
    let [dark, once, dust, close, still] = c.flags;
    let v = word(&s, POD + 0x64) & !0x100_4000 | u32::from(dark) << 14 | u32::from(once) << 24;
    wr(&mut s, POD + 0x64, v);
    let v = word(&s, POD + 0x60) & !0x0200_788F | u32::from(dust) << 7 | if close { 2 } else { 1 } | u32::from(still) << 25;
    wr(&mut s, POD + 0x60, v);
    for (off, x) in [0x1A0, 0x1EC, 0x218, 0x250].into_iter().zip(c.pace) {
        wf(&mut s, POD + off, x);
    }
    wf(&mut s, POD + 0x1E8, 0.25);
    for k in 0..6u32 {
        wf(&mut s, POD + 0x288 + 4 * k, c.hurt[k as usize]);
        let v = word(&s, POD + 0x2A0 + 4 * k) & !8 | u32::from(c.bits[k as usize]) << 3;
        wr(&mut s, POD + 0x2A0 + 4 * k, v);
    }
    let v = word(&s, SURFACE + 0x2C) & 0xFFFF_DFFF & !0x4000;
    for (a, v) in [
        (POD + 0x344, if c.own { LIST } else { 0 }),
        (POD + 0x1E70, INFO),
        (POD + 0x1998, c.far as u32),
        (INFO + 0x18, KIND),
        (KIND, c.kind),
        (LIST + 0xC, u32::from(c.more[0])),
        (LIST + 0x10, u32::from(c.more[1])),
        // The ground: none, one without a record, or one with it.
        (POD + 0x140, if c.ground == 0 { 0 } else { SURFACE + 0x40 }),
        (SURFACE + 0x44, if c.ground == 1 { 0 } else { SURFACE }),
        (SURFACE + 0x2C, if c.ground == 2 { v & 0x180 } else { v }),
        (PLANET, c.planet),
    ] {
        wr(&mut s, a, v);
    }
    for (k, off) in PLACES.into_iter().enumerate() {
        let k = k as u32;
        let n = NODES + 0x400 * k;
        node(&mut s, n, c.nodes[k as usize].max(1) - 1);
        wr(&mut s, n + 0x130, GEOMETRY + 0x400 * k);
        wr(&mut s, n + 0x134, GEOMETRY + 0x400 * k + 0x100);
        wr(&mut s, LIST + off, if c.nodes[k as usize] == 0 { 0 } else { n });
    }
    // The tubes' callee reads the first two cables' nodes always.
    if c.far < 51 {
        for k in [5u32, 6] {
            wr(&mut s, LIST + PLACES[k as usize], NODES + 0x400 * k);
        }
    }
    s.rdram.mem().write_f64(DT, f64::from(r.next().abs()) * 0.1);
    if let Some(k) = c.k {
        for (j, x) in k.into_iter().enumerate() {
            wf(&mut s, K + 4 * j as u32, x);
        }
    }
    put_toss(&mut s, c.seed, (c.seed >> 20) as u32 | (c.seed >> 24) as u32);
    s.ctx.gpr[A0] = sext(POD);
    s
}

fn engines_check(s: &State) -> Result<(State, Seen), TestCaseError> {
    let (want, seen) = engines_model(s);
    let after = run("func_800784F8", misc::func_800784F8, s)?;
    same_memory(&after, &want)?;
    Ok((after, seen))
}

fn craft_check(c: &Craft) -> Result<Seen, TestCaseError> {
    Ok(engines_check(&craft_state(c))?.1)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1024))]

    /// Any kind, two or four engines, each node there or not, any speed, turn
    /// and damage, near and far; the ROM's constants or others.
    #[test]
    fn func_800784F8(c in craft()) {
        craft_check(&c)?;
    }
}

fn plain() -> Craft {
    Craft {
        seed: 7,
        own: true,
        kind: 0,
        more: [false; 2],
        pace: [500.0, 0.0, 100.0, 1.0],
        hurt: [0.0; 6],
        bits: [false; 6],
        flags: [false; 5],
        far: 10,
        nodes: [3; 13],
        ground: 0,
        planet: 0,
        k: Some([0.002, 0.01, 0.5, -0.1, 0.1, 0.25, -0.05, 0.05, 0.5]),
    }
}

/// The ways through: the list, four engines, kind 14, the distances.
#[test]
fn func_800784F8_ways() {
    let base = plain();
    let seen = |c: Craft| craft_check(&c).unwrap();
    assert_eq!(seen(Craft { own: false, ..base.clone() }), Seen::default());
    let s = seen(base.clone());
    assert_eq!((s.ties, s.cables, s.tubes, s.hidden), (vec![1], vec![0, 1, 2, 3], vec![0.25, 0.25], 0));
    for (more, ties) in [([true, false], vec![1]), ([false, true], vec![1]), ([true, true], vec![2, 1])] {
        assert_eq!(seen(Craft { more, ..base.clone() }).ties, ties, "{more:?}");
    }
    for kind in [13, 14, 15] {
        let s = seen(Craft { kind, more: [true; 2], ..base.clone() });
        assert_eq!((s.ties.len(), s.cables.len(), s.hidden), if kind == 14 { (0, 0, 2) } else { (2, 4, 0) }, "{kind}");
    }
    for (far, cables, tubes) in [(-1, 4, 2), (50, 4, 2), (51, 4, 0), (75, 4, 0), (76, 0, 0)] {
        let s = seen(Craft { far, ..base.clone() });
        assert_eq!((s.cables.len(), s.tubes.len()), (cables, tubes), "{far}");
    }
    assert_eq!(seen(Craft { flags: [false, true, false, false, false], ..base }).tubes, Vec::<f32>::new());
}

/// The bit the tubes are drawn once by, with the others clear or set.
#[test]
fn func_800784F8_once() {
    for (flags, drawn) in [(0u32, true), (!0x100_0000, true), (0x100_0000, false), (u32::MAX, false)] {
        let mut s = craft_state(&plain());
        wr(&mut s, POD + 0x64, flags);
        let (after, seen) = engines_check(&s).unwrap();
        assert_eq!((seen.tubes.len(), word(&after, POD + 0x64)), (if drawn { 2 } else { 0 }, flags | 0x100_0000), "{flags:#X}");
    }
}

/// Both puffs of dust, over the ground with their sizes: an element each.
#[test]
fn func_800784F8_dust() {
    for (dust, seed) in [(false, 7), (true, 7), (false, 8), (true, 9)] {
        let mut s = craft_state(&Craft { seed, planet: 1, flags: [false, false, dust, false, false], ..plain() });
        put_toss(&mut s, seed, 0xF);
        wf(&mut s, 0x800A_DA90, -0.5);
        for (mat, x) in [(0x1310, 10.0), (0x12D0, 20.0)] {
            for k in 0..16 {
                // The way ahead (the first row), the side and up ones.
                wf(&mut s, POD + mat + 4 * k, if k == 1 || k == 4 || k == 10 { 1.0 } else if k == 12 { x } else { 0.0 });
            }
        }
        let (after, _) = engines_check(&s).unwrap();
        let k = |i: u32| rf(&s, K + 4 * i);
        for (i, a, b, c) in [(0u32, 0.1, k(3), k(3)), (1, k(4), -0.1, k(4))] {
            let at = ELEMENTS + 0x100 * i + 0x20;
            let l = |r: u32| (0..3).map(|j| rf(&after, at + 0x10 * r + 4 * j).powi(2)).sum::<f32>().sqrt();
            for (r, want) in [a, b, c].into_iter().enumerate() {
                assert!((l(r as u32) - f32::abs(want)).abs() < 1e-6, "{i} {r}: {} {want}", l(r as u32));
            }
            // (Without the flag the callee's word is what the frame held.)
            assert!(!dust || word(&after, ELEMENTS + 0x100 * i + 0x64) & 1 == 1, "{i}");
        }
    }
}

/// The pace, sizes, colours and tubes by hand.
#[test]
fn func_800784F8_lit() {
    let base = plain();
    let seen = |pace: [f32; 4], hurt: [f32; 6], bits: [bool; 6], dark: bool| {
        craft_check(&Craft { pace, hurt, bits, flags: [dark, false, false, false, false], ..base.clone() }).unwrap()
    };
    let (none, no) = ([0.0; 6], [false; 6]);
    let s = seen([500.0, 0.0, 100.0, 1.0], none, no, false);
    assert_eq!((s.pace, s.lit), ([1.0, 0.0], [[255.0, 255.0, 255.0, 50.0]; 2]));
    // The turn dims one side: -u the first, u the second.
    let s = seen([500.0, 30.0, 100.0, 1.0], none, no, false);
    assert_eq!((s.pace[1], s.lit[0][3], s.lit[1][3]), (0.5, 50.0, 37.5));
    assert_eq!(s.tubes, vec![0.25, 0.75]);
    let s = seen([500.0, -30.0, 100.0, 1.0], none, no, false);
    assert_eq!((s.pace[1], s.lit[0][3], s.lit[1][3]), (-0.5, 37.5, 50.0));
    assert_eq!(s.tubes, vec![0.375, 0.25]);
    assert_eq!(seen([500.0, 90.0, 100.0, 1.0], none, no, false).pace[1], 1.0);
    assert_eq!(seen([500.0, -90.0, 100.0, 1.0], none, no, false).pace[1], -1.0);
    // Standing still: no alpha but 1; a quarter of the way to 50.
    assert_eq!(seen([0.0, 0.0, 100.0, 1.0], none, no, false).lit, [[255.0, 255.0, 255.0, 1.0]; 2]);
    assert_eq!(seen([25.0, 0.0, 100.0, 1.0], none, no, false).lit[0][3], 25.0f32 * 0.002 * 255.0 * 0.5);
    // Damage to all, then each part's float and bit.
    let red = [0.0, 0.0, 0.0, 240.0];
    let white = [255.0, 255.0, 255.0, 50.0];
    assert_eq!(seen([500.0, 0.0, 0.0, 1.0], none, no, false).lit, [red; 2]);
    assert_eq!(seen([500.0, 0.0, 50.0, 1.0], none, no, false).lit, [white; 2]);
    let some = |k: usize| {
        let mut h = none;
        h[k] = 0.5625;
        h
    };
    for k in 0..6 {
        let part = [127.5, 127.5, 127.5, 50.0 + 190.0 / 8.0];
        assert_eq!(seen([500.0, 0.0, 100.0, 1.0], some(k), no, false).lit, if k < 3 { [white, part] } else { [part, white] }, "{k}");
        let mut b = no;
        b[k] = true;
        assert_eq!(seen([500.0, 0.0, 100.0, 1.0], none, b, false).lit, if k < 3 { [white, red] } else { [red, white] }, "{k}");
    }
    assert_eq!(seen([500.0, 0.0, 100.0, 1.0], none, no, true).lit, [[0.0, 0.0, 0.0, 50.0]; 2]);
}
