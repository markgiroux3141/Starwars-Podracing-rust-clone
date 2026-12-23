//! The hangar's lamps (func_80048A50) and a track's hologram
//! (func_80049C14), game::misc. Recompiled C vs Rust with the callees as C.
//! The models replay the callees' C on a copy of the state in the same
//! order with the same arguments (and the s registers and callee-saved FPRs
//! the ports hold), adding the functions' own loads and stores; whole RDRAM
//! (and the registers `compare` checks) is compared.

// Tests are named after the functions (func_80048A50), capitals included.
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


fn wb(s: &mut State, a: u32, v: u8) {
    s.rdram.mem().write_u8(a, v);
}

const SEEDED: u32 = 0x800A_6770;
const RSTATE: u32 = 0x8012_0C30;

fn random(w: &mut State, frame: u32) -> f32 {
    call_c(w, frame, &[], imports::func_80082BE0);
    w.ctx.gpr[V0] as u32 as i32 as f32 / 2_147_483_648.0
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

// ---- func_80048A50: the hangar's lamps ----

/// How many players (a byte), and the words of the first one.
const COUNT: u32 = 0x8011_3E7C;
const WORDS: u32 = 0x8011_A508;
/// The two places the camera's heading is between.
const EYES: [u32; 2] = [0x8011_8D90, 0x8011_8E50];
/// The first and last key (halfwords) and their rates; the scale; the light's
/// way.
const KEYS: u32 = 0x800A_30E0;
const RATES: [u32; 2] = [0x800A_AFBC, 0x800A_AFC0];
const SCALE: u32 = 0x800A_AFB8;
const LIGHT: u32 = 0x800A_AFC4;
const NODES: u32 = 0x8030_0000;
const PAIRS: u32 = 0x8031_0000;
const SLOTS: u32 = 0x8031_1000;
const POOL: u32 = 0x8032_0000;
const ELEMS: u32 = 0x8032_1000;
const OBJECTS: u32 = 0x8033_0000;

fn saves_f(w: &mut State, s: &State, at: u32, regs: &[usize]) {
    for (k, &r) in regs.iter().enumerate() {
        w.rdram.mem().write_f64(at + 8 * k as u32, f64::from_bits(s.ctx.fpr[r].u64));
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Lamp {
    /// Too low.
    Low,
    /// The function ended.
    Ended,
    /// Lit or not, with a base (1) and one more (2) or none.
    There(bool, u8),
}

fn half(s: &State, a: u32) -> i16 {
    (word(s, a & !3) >> if a & 2 == 0 { 16 } else { 0 }) as i16
}

fn lamps_model(s: &State) -> (State, Vec<Lamp>) {
    const F: u32 = 0x118;
    let fr = SP_AT - F;
    let at = |k: u32| sext(fr + k);
    let mut w = s.clone();
    let mut seen = vec![];
    saves(&mut w, s, F, &[(0x74, RA), (0x70, S7), (0x6C, S6), (0x68, S5), (0x64, S4), (0x60, S3), (0x5C, S2), (0x58, S1), (0x54, S0), (0x118, A0)]);
    saves_f(&mut w, s, fr + 0x20, &[20, 22, 24, 26, 28, 30]);
    w.ctx.fpr[12].set_fl(rf(s, EYES[0]) - rf(s, EYES[1]));
    w.ctx.fpr[14].set_fl(rf(s, EYES[1] + 4) - rf(s, EYES[0] + 4));
    call_c(&mut w, F, &[], imports::func_80014F54);
    let heading = w.ctx.fpr[0].fl();
    wf(&mut w, fr + 0xB4, heading);
    put3(&mut w, fr + 0xA4, [80.0, 75.0, 50.0]);
    let count = word(s, COUNT) >> 24;
    let k = rf(s, SCALE);
    if count > 0 {
        for (r, v) in [(S7, 0x800A_3090), (S6, fr + 0x104), (S5, fr + 0xB8), (S2, fr + 0xD4)] {
            w.ctx.gpr[r] = sext(v);
        }
        w.ctx.fpr[30].set_d(2.0);
        w.ctx.fpr[28].set_d(2.5);
        for (r, x) in [(26, 2_147_483_648.0), (24, k), (22, 0.0)] {
            w.ctx.fpr[r].set_fl(x);
        }
    }
    let mat = sext(fr + 0xD4);
    let lay = |w: &mut State, angles: [f32; 3], by: f32, dx: Option<[f32; 2]>| {
        let [a, b, c] = angles.map(bits);
        call_c(w, F, &[(A0, mat), (A1, a), (A2, b), (A3, c)], imports::func_8001745C);
        call_c(w, F, &[(A0, at(0x104)), (A1, at(0xB8))], imports::func_80015288);
        if let Some([x, z]) = dx {
            let p = row(w, fr + 0x104);
            put3(w, fr + 0x104, [if p[0] < 0.0 { p[0] + x } else { p[0] - x }, p[1], p[2] + z]);
        }
        wr(w, fr + 0x10, mat as u32);
        call_c(w, F, &[(A0, mat), (A1, bits(by)), (A2, bits(by)), (A3, bits(by))], imports::func_80017918);
    };
    let give = |w: &mut State, n: u32| call_c(w, F, &[(A0, sext(n)), (A1, mat)], imports::func_80017BA8);
    for i in 0..count {
        let words = WORDS + 4 * i;
        (w.ctx.gpr[S4], w.ctx.gpr[S3]) = (u64::from(i), sext(words));
        let s_ = (f64::from(random(&mut w, F)) * 2.5 + 2.0) as f32;
        w.ctx.fpr[20].set_fl(s_);
        call_c(&mut w, F, &[(A0, sext(word(s, words + 0xD0))), (A1, at(0xB8))], imports::func_80033590);
        if rf(&w, fr + 0xC0) <= -157.0 {
            seen.push(Lamp::Low);
            continue;
        }
        let slot = word(s, words + 0x174);
        if slot == 0 {
            seen.push(Lamp::Ended);
            return (w, seen);
        }
        let n = word(s, slot);
        let mut lit = false;
        w.ctx.gpr[S0] = sext(n);
        if n != 0 {
            shown(&mut w, F, n, false);
            for (off, c) in [(0x10, 0xC8), (0x14, 0xFF), (0x18, 0xFF)] {
                wr(&mut w, fr + off, c);
            }
            call_c(&mut w, F, &[(A0, sext(n)), (A1, 0), (A2, 0), (A3, 0xC8)], imports::func_8000EA4C);
            call_c(&mut w, F, &[(A0, 0x456C_6D6F), (A1, u64::from(i) + 0x34)], imports::func_8003F800);
            let o = w.ctx.gpr[V0] as u32;
            w.ctx.gpr[S1] = sext(o);
            let time = |w: &mut State| {
                call_c(w, F, &[(A0, sext(word(w, o + 0x34)))], imports::func_80033B94);
                w.ctx.fpr[0].fl()
            };
            let key = |k: u32| f32::from(half(s, KEYS + 2 * k)) * rf(s, RATES[k as usize]);
            lit = key(0) <= time(&mut w) && time(&mut w) <= key(1);
            if lit {
                let up = (f64::from(random(&mut w, F)) * 120.0 - 30.0) as f32 + 50.0;
                put3(&mut w, fr + 0xA4, [80.0, 75.0, up]);
                lay(&mut w, [heading, 0.0, -90.0], s_, Some([30.0, 13.0]));
                give(&mut w, n);
                shown(&mut w, F, n, true);
            }
        }
        let n = word(s, word(s, words + 0x164));
        w.ctx.gpr[S0] = sext(n);
        if n == 0 {
            seen.push(Lamp::There(lit, 0));
            continue;
        }
        let down = 100.0 * k;
        w.ctx.fpr[20].set_fl(down);
        shown(&mut w, F, n, false);
        lay(&mut w, [0.0; 3], k, None);
        let z = rf(&w, fr + 0x10C) - down;
        wf(&mut w, fr + 0x10C, z);
        give(&mut w, n);
        shown(&mut w, F, n, true);
        let n = word(s, word(s, words + 0x2C));
        seen.push(Lamp::There(lit, 1 + u8::from(n != 0)));
        w.ctx.gpr[S0] = sext(n);
        if n != 0 {
            shown(&mut w, F, n, false);
            lay(&mut w, [0.0; 3], k, None);
            wf(&mut w, fr + 0x10C, -157.0);
            give(&mut w, n);
            shown(&mut w, F, n, true);
        }
    }
    put3(&mut w, fr + 0x98, [255.0, 255.0, 200.0]);
    put3(&mut w, fr + 0x8C, [0.0, 0.0, rf(s, LIGHT)]);
    call_c(&mut w, F, &[(A0, u64::MAX), (A1, at(0xA4)), (A2, at(0x98)), (A3, at(0x8C))], imports::func_80086A20);
    (w, seen)
}

#[derive(Clone, Debug)]
struct Lamps {
    seed: u64,
    count: u8,
    eyes: [[f32; 2]; 2],
    /// Each one's slot (null or not) and nodes: none, or the kind plus 1.
    slots: [bool; 4],
    nodes: [[u8; 3]; 4],
    /// Its place and how far along its second axis; both nodes there.
    places: [[f32; 4]; 4],
    both: [bool; 4],
    times: [f32; 4],
    keys: [i16; 2],
    k: Option<[f32; 4]>,
}

fn lamps() -> BoxedStrategy<Lamps> {
    let n = || prop_oneof![1 => Just(0u8), 3 => 1u8..4];
    let z = prop_oneof![4 => -156.0f32..100.0, 1 => -300.0f32..-157.0, 1 => Just(-157.0f32)];
    let place = (prop_oneof![5 => -500.0f32..500.0, 1 => Just(0.0f32), 1 => Just(-0.0f32)], -500.0f32..500.0, z, prop_oneof![1 => Just(0.0f32), 1 => -20.0f32..20.0]).prop_map(|(a, b, c, d)| [a, b, c, d]);
    (
        (any::<u64>(), 0u8..5, prop::array::uniform2(prop::array::uniform2(-300.0f32..300.0))),
        (prop::array::uniform4(prop::bool::weighted(0.93)), prop::array::uniform4(prop::array::uniform3(n())), prop::array::uniform4(place), prop::array::uniform4(any::<bool>())),
        (prop::array::uniform4(prop_oneof![4 => 0.0f32..10.0, 1 => prop::sample::select(vec![2.0f32, 6.0])]), prop::sample::select(vec![[4i16, 12], [0, 20], [-5, 30], [12, 4], [-20, -4]])),
        prop_oneof![1 => Just(None), 2 => (0.1f32..2.0, prop::sample::select(vec![[0.5f32, 0.5], [0.25, 0.5], [0.5, 0.25]]), -1.0f32..1.0).prop_map(|(a, [r, q], b)| Some([a, r, q, b]))],
    )
        .prop_map(|((seed, count, eyes), (slots, nodes, places, both), (times, keys), k)| Lamps { seed, count, eyes, slots, nodes, places, both, times, keys, k })
        .boxed()
}

fn lamps_check(c: &Lamps) -> Result<(State, Vec<Lamp>), TestCaseError> {
    let mut s = state(c.seed);
    s.randomise_memory(c.seed ^ 0x8A50, NODES, 0x8000);
    s.randomise_memory(c.seed ^ 0x8A51, SP_AT - 0x400, 0x440);
    s.randomise_memory(c.seed ^ 0x8A52, WORDS, 0x200);
    s.randomise_memory(c.seed ^ 0x8A53, POOL, 0x3000);
    wb(&mut s, COUNT, c.count);
    for (a, [x, y]) in EYES.into_iter().zip(c.eyes) {
        wf(&mut s, a, x);
        wf(&mut s, a + 4, y);
    }
    // The pool "Elmo", alone.
    for (a, v) in [(0x800A_2170, POOL), (POOL, POOL + 0x100), (POOL + 4, 0), (POOL + 0x100, 0x456C_6D6F), (POOL + 0x108, 0x38), (POOL + 0x10C, 0x40), (POOL + 0x110, ELEMS)] {
        wr(&mut s, a, v);
    }
    for i in 0..4u32 {
        let [x, y, z, out] = c.places[i as usize];
        let (pair, a, b) = (PAIRS + 0x200 * i, PAIRS + 0x200 * i + 0x40, PAIRS + 0x200 * i + 0x100);
        for k in 0..12 {
            for n in [a, b] {
                wf(&mut s, n + 0x1C + 4 * k, if k % 4 == 0 { 1.0 } else { 0.0 });
            }
        }
        put3(&mut s, a + 0x40, [x, y, z]);
        put3(&mut s, b + 0x40, [7.0, out, 9.0]);
        wr(&mut s, pair, a);
        wr(&mut s, pair + 4, if c.both[i as usize] { b } else { 0 });
        let words = WORDS + 4 * i;
        wr(&mut s, words + 0xD0, pair);
        for (j, off) in [0x174, 0x164, 0x2C].into_iter().enumerate() {
            let (n, slot) = (NODES + 0x1000 * i + 0x400 * j as u32, SLOTS + 0x10 * i + 4 * j as u32);
            let kind = c.nodes[i as usize][j];
            node(&mut s, n, kind.max(1) - 1);
            wr(&mut s, slot, if kind == 0 { 0 } else { n });
            wr(&mut s, words + off, if j == 0 && !c.slots[i as usize] { 0 } else { slot });
        }
        let (object, holder) = (OBJECTS + 0x200 * i, OBJECTS + 0x1000 + 4 * i);
        wr(&mut s, ELEMS + 0x40 * (0x34 + i) + 0x34, holder);
        wr(&mut s, holder, object);
        wf(&mut s, object + 0x114, c.times[i as usize]);
    }
    if let Some([k, a, b, z]) = c.k {
        for (at, x) in [(SCALE, k), (RATES[0], a), (RATES[1], b), (LIGHT, z)] {
            wf(&mut s, at, x);
        }
        wr(&mut s, KEYS, u32::from(c.keys[0] as u16) << 16 | u32::from(c.keys[1] as u16));
    }
    wr(&mut s, RSTATE, c.seed as u32);
    wb(&mut s, SEEDED, 1);
    let (want, seen) = lamps_model(&s);
    let after = run("func_80048A50", misc::func_80048A50, &s)?;
    same_memory(&after, &want)?;
    Ok((after, seen))
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(768))]

    /// Up to four lamps, too low or not, with and without their nodes, in and
    /// out of the lit part of the animation.
    #[test]
    fn func_80048A50(c in lamps()) {
        lamps_check(&c)?;
    }
}

/// Each lamp's way by hand: the heights and times at their limits.
#[test]
fn func_80048A50_lit() {
    let base = Lamps {
        seed: 4,
        count: 1,
        eyes: [[10.0, 20.0], [0.0, 5.0]],
        slots: [true; 4],
        nodes: [[2; 3]; 4],
        places: [[50.0, 60.0, 0.0, 5.0]; 4],
        both: [false; 4],
        times: [3.0; 4],
        keys: [4, 12],
        k: Some([0.5, 0.5, 0.5, -1.0]),
    };
    let seen = |c: &Lamps| lamps_check(c).unwrap().1;
    for (time, lit) in [(2.0f32, true), (2.0f32.next_down(), false), (6.0, true), (6.0f32.next_up(), false)] {
        assert_eq!(seen(&Lamps { times: [time; 4], ..base.clone() }), [Lamp::There(lit, 2)], "{time}");
    }
    let low = |z: f32| Lamps { count: 2, places: [[50.0, 60.0, z, 0.0], [50.0, 60.0, 0.0, 0.0], [0.0; 4], [0.0; 4]], ..base.clone() };
    assert_eq!(seen(&low(-157.0)), [Lamp::Low, Lamp::There(true, 2)]);
    assert_eq!(seen(&low((-157.0f32).next_up())), [Lamp::There(true, 2); 2]);
    assert_eq!(seen(&Lamps { count: 3, slots: [true, false, true, true], ..base.clone() }), [Lamp::There(true, 2), Lamp::Ended]);
    assert_eq!(seen(&Lamps { nodes: [[0, 1, 0]; 4], ..base.clone() }), [Lamp::There(false, 1)]);
    assert_eq!(seen(&Lamps { nodes: [[1, 0, 1]; 4], ..base.clone() }), [Lamp::There(true, 0)]);
    assert_eq!(seen(&Lamps { count: 0, ..base.clone() }), []);
    // The first node, 30 nearer the middle and 13 up; the others below.
    for (x, to) in [(50.0f32, 20.0f32), (-50.0, -20.0), (0.0, -30.0)] {
        let (after, _) = lamps_check(&Lamps { places: [[x, 60.0, 0.0, 0.0]; 4], ..base.clone() }).unwrap();
        assert_eq!([0, 0x400, 0x800].map(|n| row(&after, NODES + n + 0x40)), [[to, 60.0, 13.0], [x, 60.0, -50.0], [x, 60.0, -157.0]]);
    }
}

// ---- func_80049C14: a track's hologram ----

const GLOBES: u32 = 0x8011_A690;
const LAST: u32 = 0x800A_5200;
const AGAIN: u32 = 0x800A_4BC0;
const BOX: u32 = 0x8011_AC48;
const AXES: u32 = 0x8011_8D60;
const ENDS: [u32; 2] = [0x8011_8D90, 0x8011_8E50];
const BY: u32 = 0x800A_AFD4;
/// The scales' own constants, in order.
const OWN: u32 = 0x800A_B03C;
const ELSE: u32 = 0x800A_51F4;

/// Each track's scale: a number or one of the constants.
fn size(s: &State, i: u32) -> Option<f32> {
    let own = [2, 4, 5, 8, 11, 13, 14, 15, 17, 18, 19, 22];
    match i {
        3 | 20 | 21 | 25.. => None,
        16 => Some(5.0),
        23 | 24 => Some(2.5),
        _ => Some(own.iter().position(|&k| k == i).map_or(1.5, |k| rf(s, OWN + 4 * k as u32))),
    }
}

const WAYS: [[f32; 2]; 25] = [
    [0.0, 0.0],
    [0.0, 0.0],
    [0.0, 0.0],
    [0.0, 0.0],
    [0.0, 2.0],
    [0.0, 0.0],
    [-4.0, -2.0],
    [-4.0, 0.0],
    [0.0, -1.0],
    [-4.0, 0.0],
    [-2.0, 2.0],
    [-2.0, 4.0],
    [0.0, 0.0],
    [0.0, 0.0],
    [-1.0, 1.0],
    [0.0, -12.0],
    [-4.0, 1.0],
    [0.0, 2.0],
    [0.0, 2.0],
    [-4.0, -2.0],
    [0.0, -5.0],
    [0.0, -6.0],
    [-4.0, -6.0],
    [16.0, 2.0],
    [-6.0, 12.0],
];

fn globe_model(s: &State) -> State {
    const F: u32 = 0x98;
    let fr = SP_AT - F;
    let at = |k: u32| sext(fr + k);
    let mut w = s.clone();
    let i = s.ctx.gpr[A1] as u32;
    saves(&mut w, s, F, &[(0x24, RA), (0x98, A0), (0x9C, A1)]);
    let way = [0, 4, 8].map(|k| word(s, ELSE + k));
    for (k, v) in way.into_iter().enumerate() {
        wr(&mut w, fr + 0x38 + 4 * k as u32, v);
    }
    let n = word(s, word(s, GLOBES.wrapping_add(i.wrapping_mul(4))));
    if n == 0 {
        return w;
    }
    let by = rf(s, BY) * f32::from_bits(s.ctx.gpr[A2] as u32);
    wr(&mut w, fr + 0x48, n);
    wf(&mut w, fr + 0x30, by);
    wr(&mut w, fr + 0x2C, i);
    let mat = at(0x4C);
    call_c(&mut w, F, &[(A0, mat)], imports::func_80017874);
    wr(&mut w, fr + 0x10, ENDS[1]);
    call_c(&mut w, F, &[(A0, at(0x8C)), (A1, 0x3F2A_ACDA), (A2, sext(ENDS[0])), (A3, 0x3EAA_A64C)], imports::func_80015630);
    for (axis, turn) in [(AXES, 90.0f32), (AXES + 0x10, 160.0)] {
        wr(&mut w, fr + 0x10, word(s, axis + 4));
        wr(&mut w, fr + 0x14, word(s, axis + 8));
        call_c(&mut w, F, &[(A0, mat), (A1, mat), (A2, bits(turn)), (A3, sext(word(s, axis)))], imports::func_800178C4);
    }
    let by = size(s, i).map_or(by, |k| by * k);
    wf(&mut w, fr + 0x44, by);
    let alpha = (random(&mut w, F) * 60.0 + 170.0) as i32;
    for (off, v) in [(0x10, 0xFF), (0x14, 0), (0x18, alpha as u32)] {
        wr(&mut w, fr + off, v);
    }
    call_c(&mut w, F, &[(A0, sext(n)), (A1, 0), (A2, 0), (A3, 0)], imports::func_8000EA4C);
    wr(&mut w, fr + 0x10, mat as u32);
    call_c(&mut w, F, &[(A0, mat), (A1, bits(by)), (A2, bits(by)), (A3, bits(by))], imports::func_80017918);
    call_c(&mut w, F, &[(A0, at(0x7C)), (A1, at(0x8C))], imports::func_80015288);
    call_c(&mut w, F, &[(A0, sext(n)), (A1, mat)], imports::func_80017BA8);
    if word(s, LAST) != i || word(s, AGAIN) >> 16 != 0 {
        wr(&mut w, LAST, i);
        call_c(&mut w, F, &[(A0, sext(n)), (A1, sext(BOX)), (A2, 0)], imports::func_80083D80);
        if w.ctx.gpr[V0] == 0 {
            for (a, x) in [(BOX, 0.0f32), (BOX + 0xC, -10.0)] {
                call_c(&mut w, F, &[(A0, sext(a)), (A1, bits(x)), (A2, bits(x)), (A3, bits(x))], imports::func_80015268);
            }
        }
    }
    if let Some(&[x, z]) = WAYS.get(i as usize) {
        call_c(&mut w, F, &[(A0, at(0x38)), (A1, bits(x)), (A2, 0), (A3, bits(z))], imports::func_80015268);
    }
    call_c(&mut w, F, &[(A0, at(0x7C)), (A1, at(0x7C)), (A2, at(0x38))], imports::func_80015328);
    call_c(&mut w, F, &[(A0, sext(n)), (A1, mat)], imports::func_80017BA8);
    shown(&mut w, F, n, true);
    w
}

fn globe_check(s: &State) -> Result<State, TestCaseError> {
    let want = globe_model(s);
    let after = run("func_80049C14", misc::func_80049C14, s)?;
    same_memory(&after, &want)?;
    Ok(after)
}

#[derive(Clone, Debug)]
struct Globe {
    seed: u64,
    i: u32,
    by: f32,
    /// None, one without a box, or [`node`]'s kinds plus 2.
    kind: u8,
    vectors: [[f32; 3]; 4],
    corners: [f32; 6],
    last: Option<u32>,
    again: bool,
    k: Option<([f32; 13], [f32; 3])>,
}

fn globe() -> BoxedStrategy<Globe> {
    let v = || prop::array::uniform3(-100.0f32..100.0);
    (
        (any::<u64>(), prop_oneof![8 => 0u32..25, 1 => 25u32..30, 1 => Just(u32::MAX)], 0.1f32..5.0, prop_oneof![1 => Just(0u8), 2 => Just(1u8), 5 => 2u8..5]),
        (prop::array::uniform4(v()), prop::array::uniform6(-50.0f32..50.0)),
        (prop::option::of(0u32..30), any::<bool>()),
        prop::option::weighted(0.4, ((prop::array::uniform12(0.2f32..4.0), 0.1f32..2.0).prop_map(|(a, b)| std::array::from_fn(|k| if k < 12 { a[k] } else { b })), v())),
    )
        .prop_map(|((seed, i, by, kind), (vectors, corners), (last, again), k)| Globe { seed, i, by, kind, vectors, corners, last, again, k })
        .boxed()
}

fn globe_state(c: &Globe) -> State {
    let mut s = state(c.seed);
    s.randomise_memory(c.seed ^ 0x9C14, NODES, 0x400);
    s.randomise_memory(c.seed ^ 0x9C15, SP_AT - 0x300, 0x340);
    for (a, v) in [AXES, AXES + 0x10, ENDS[0], ENDS[1]].into_iter().zip(c.vectors) {
        // The axes are of length 1.
        let l = if a < ENDS[0] { v.iter().map(|x| x * x).sum::<f32>().sqrt() } else { 1.0 };
        put3(&mut s, a, v.map(|x| x / l));
    }
    node(&mut s, NODES, c.kind.max(2) - 2);
    for (k, x) in c.corners.into_iter().enumerate() {
        wf(&mut s, NODES + 0x108 + 4 * k as u32, x);
    }
    if c.kind == 1 {
        wr(&mut s, NODES, 0x3065);
    }
    wr(&mut s, SLOTS, if c.kind == 0 { 0 } else { NODES });
    wr(&mut s, GLOBES.wrapping_add(c.i.wrapping_mul(4)), SLOTS);
    // The last one: this one or another.
    wr(&mut s, LAST, c.last.unwrap_or(c.i));
    wr(&mut s, AGAIN, u32::from(c.again) << 16 | 7);
    if let Some((own, way)) = c.k {
        for (k, x) in own.into_iter().enumerate() {
            wf(&mut s, if k < 12 { OWN + 4 * k as u32 } else { BY }, x);
        }
        put3(&mut s, ELSE, way);
    }
    wr(&mut s, RSTATE, c.seed as u32);
    wb(&mut s, SEEDED, 1);
    (s.ctx.gpr[A1], s.ctx.gpr[A2]) = (sext(c.i), bits(c.by));
    s
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1024))]

    /// Any track (and numbers outside), with a node or not, new or the last
    /// one; the ROM's constants or others.
    #[test]
    fn func_80049C14(c in globe()) {
        globe_check(&globe_state(&c))?;
    }
}

/// Every track's size and way, once each.
#[test]
fn func_80049C14_tracks() {
    for i in (0..27).chain([u32::MAX]) {
        let c = Globe {
            seed: 2,
            i,
            by: 2.0,
            kind: 2,
            vectors: [[0.0, 0.0, 1.0], [1.0, 0.0, 0.0], [3.0, 6.0, 9.0], [30.0, 60.0, 90.0]],
            corners: [1.0, 2.0, 3.0, 4.0, 5.0, 6.0],
            last: None,
            again: false,
            k: Some((std::array::from_fn(|k| 1.0 + k as f32), [100.0, 200.0, 300.0])),
        };
        globe_check(&globe_state(&c)).unwrap();
    }
}

/// Random numbers for which a fused `60 r + 170` would give another alpha.
#[test]
fn func_80049C14_fused() {
    // The generator's state before `x`: x = 0x41C64E6D state + 0x3039.
    let mut inverse = 1u32;
    for _ in 0..5 {
        inverse = inverse.wrapping_mul(2u32.wrapping_sub(inverse.wrapping_mul(0x41C6_4E6D)));
    }
    let mut found = 0;
    for near in (1..60u64).map(|k| ((k << 31) / 60) as i32) {
        let apart = (near - 4096..near + 4096).find(|&x| {
            let r = x as f32 / 2_147_483_648.0;
            (r * 60.0 + 170.0) as i32 != r.mul_add(60.0, 170.0) as i32
        });
        let Some(x) = apart else { continue };
        found += 1;
        let mut s = globe_state(&Globe { seed: 2, i: 7, by: 1.0, kind: 3, vectors: [[1.0, 2.0, 2.0]; 4], corners: [1.0, 2.0, 3.0, 4.0, 5.0, 6.0], last: None, again: false, k: None });
        wr(&mut s, RSTATE, (x as u32).wrapping_sub(0x3039).wrapping_mul(inverse));
        globe_check(&s).unwrap();
    }
    assert!(found > 0);
}

/// When the box is made anew.
#[test]
fn func_80049C14_box() {
    let base = Globe { seed: 3, i: 7, by: 1.0, kind: 2, vectors: [[1.0, 2.0, 2.0]; 4], corners: [1.0, 2.0, 3.0, 4.0, 5.0, 6.0], last: None, again: false, k: None };
    let made = |c: &Globe| {
        let mut s = globe_state(c);
        put3(&mut s, BOX, [77.0; 3]);
        put3(&mut s, BOX + 0xC, [78.0; 3]);
        let after = globe_check(&s).unwrap();
        assert_eq!(word(&after, LAST), 7);
        [row(&after, BOX), row(&after, BOX + 0xC)]
    };
    let kept = [[77.0; 3], [78.0; 3]];
    let new = [[1.0, 2.0, 3.0], [4.0, 5.0, 6.0]];
    assert_eq!(made(&base), kept);
    assert_eq!(made(&Globe { again: true, ..base.clone() }), new);
    assert_eq!(made(&Globe { last: Some(8), ..base.clone() }), new);
    assert_eq!(made(&Globe { last: Some(8), kind: 1, ..base.clone() }), [[0.0; 3], [-10.0; 3]]);
}
