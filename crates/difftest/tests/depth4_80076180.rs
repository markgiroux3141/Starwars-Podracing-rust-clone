//! The fire of a pod's two engines (func_80076180), game::misc. Recompiled C
//! vs Rust with the callees as C. The model replays the callees' C on a copy
//! of the state in the same order with the same arguments, adding the
//! function's own loads and stores; whole RDRAM (and the registers `compare`
//! checks) is compared.

// Tests are named after the functions (func_80076180), capitals included.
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

fn double(s: &State, a: u32) -> f64 {
    f64::from_bits(u64::from(word(s, a)) << 32 | u64::from(word(s, a + 4)))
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

// ---- func_80076180: the fire of a pod's engines ----

const POD: u32 = 0x8030_0000;
const LIST: u32 = 0x8031_0000;
const OWN: u32 = 0x8031_0400;
const INFO: u32 = 0x8031_1000;
const KIND: u32 = 0x8031_1100;
const NODES: u32 = 0x8032_0000;
/// The switches for the strengths in a test, and the button.
const TEST: [u32; 2] = [0x8009_B7D8, 0x8009_B7D0];
const PRESSED: u32 = 0x800D_76F4;
const TIME: u32 = 0x8012_0C00;
/// The hurt engines' numbers; each glow's flicker, alpha's range and start;
/// the jets' boost.
const HURT: [u32; 2] = [0x800A_D9D8, 0x800A_D9DC];
const FLICKER: [u32; 2] = [0x800A_D9E0, 0x800A_DA20];
const ALPHA: [u32; 2] = [0x800A_DA18, 0x800A_DA58];
const BOOST: [u32; 2] = [0x800A_DA60, 0x800A_DA64];

#[derive(Clone, Debug, Default, PartialEq)]
struct Fire {
    strength: [f32; 2],
    /// Size, angle, alpha of each glow; the jets' lengths.
    glows: [Option<[f32; 3]>; 2],
    jets: [Option<f32>; 2],
}

fn fire_model(s: &State) -> (State, Fire) {
    const F: u32 = 0xA8;
    let fr = SP_AT - F;
    let at = |k: u32| sext(fr + k);
    let mut w = s.clone();
    let mut seen = Fire::default();
    let [p, mut o] = [A0, A1].map(|r| s.ctx.gpr[r] as u32);
    saves(&mut w, s, F, &[(0x24, RA), (0xA8, A0), (0xAC, A1)]);
    wr(&mut w, fr + 0x40, 0);
    let mut boost = false;
    let mut hurt = [false; 2];
    let kind;
    if p == 0 {
        kind = word(s, o + 0xF0);
    } else {
        o = word(s, p + 0x344);
        if o == 0 {
            return (w, seen);
        }
        wr(&mut w, fr + 0xAC, o);
        kind = word(s, word(s, word(s, p + 0x1E70) + 0x18));
        boost = word(s, p + 0x60) >> 23 & 1 != 0 || word(s, p + 0x64) >> 13 & 1 != 0;
        for k in 0..6 {
            hurt[k as usize / 3] |= word(s, p + 0x2A0 + 4 * k) & 4 != 0;
        }
    }
    wr(&mut w, fr + 0xA0, kind);
    let mut x = [A2, A3].map(|r| f32::from_bits(s.ctx.gpr[r] as u32)).map(|x| if x >= 0.0 { x } else { 0.0 });
    if word(s, TEST[0]) & 0x100 != 0 && word(s, TEST[1]) != 0 && word(s, PRESSED) & 0x1000 != 0 {
        x = [1.0; 2];
        boost = false;
    }
    wr(&mut w, fr + 0x40, u32::from(boost));
    if p != 0 {
        for k in 0..2usize {
            x[k] = rf(s, p + 0x18C);
            if word(s, p + 0x64) & 8 != 0 {
                x[k] *= 0.5;
            }
            if hurt[k] {
                x[k] *= rf(s, HURT[k]);
            }
            let last = p + 0x330 + 4 * k as u32;
            x[k] = (rf(s, last) + x[k]) * 0.5;
            wf(&mut w, last, x[k]);
        }
    }
    wf(&mut w, fr + 0x8C, x[0]);
    wf(&mut w, fr + 0x90, x[1]);
    seen.strength = x;
    let mat = at(0x44);
    let give = |w: &mut State, n: u32, to: u32| {
        if p != 0 {
            call_c(w, F, &[(A0, sext(p + to)), (A1, mat)], imports::func_800156DC);
        }
        call_c(w, F, &[(A0, sext(n)), (A1, mat)], imports::func_80017BA8);
        shown(w, F, n, true);
    };
    let turn = |w: &mut State, angle: f32| call_c(w, F, &[(A0, mat), (A1, 0), (A2, 0), (A3, bits(angle))], imports::func_8001745C);
    let scale = |w: &mut State, row: u32, by: f32| call_c(w, F, &[(A0, at(row)), (A1, bits(by)), (A2, at(row))], imports::func_800155C0);
    for k in 0..2usize {
        let n = word(s, o + [0x70, 0xA8][k]);
        if n == 0 {
            continue;
        }
        if k == 1 {
            wr(&mut w, fr + 0x30, kind);
        }
        wr(&mut w, fr + 0x88, n);
        let mut size = random(&mut w, F) * rf(s, FLICKER[k]) + 1.0;
        random(&mut w, F);
        let mut alpha = 1.0f32;
        let mut angle = double(s, TIME) as f32 * 30.0;
        if x[k] < 0.25 {
            size *= x[k];
            if p == 0 {
                alpha *= x[k];
            }
        }
        match kind {
            4 | 6 | 16 => {
                wf(&mut w, fr + 0x94, 0.0);
                (size, angle) = (1.0, 0.0);
                alpha = random(&mut w, F) * rf(s, ALPHA[k]) + rf(s, ALPHA[k] + 4);
            }
            8 | 10 => angle = 0.0,
            _ => {}
        }
        seen.glows[k] = Some([size, angle, alpha]);
        wf(&mut w, fr + 0x98, alpha);
        wf(&mut w, fr + 0x9C, size);
        turn(&mut w, angle);
        scale(&mut w, 0x44, size);
        scale(&mut w, 0x64, size);
        give(&mut w, n, 0xA50);
        for (off, c) in [(0x10, 0xFF), (0x14, 0xFF), (0x18, (alpha * 255.0) as i32 as u32)] {
            wr(&mut w, fr + off, c);
        }
        call_c(&mut w, F, &[(A0, sext(n)), (A1, 0), (A2, 0), (A3, 0xFF)], imports::func_8000EA4C);
    }
    for k in 0..2usize {
        let n = word(s, o + [0x74, 0xAC][k]);
        if n == 0 {
            continue;
        }
        wr(&mut w, fr + 0x88, n);
        call_c(&mut w, F, &[(A0, sext(n))], imports::func_8000E8C4);
        let material = w.ctx.gpr[V0];
        wr(&mut w, fr + 0x84, material as u32);
        random(&mut w, F);
        let mut long = (random(&mut w, F) * 0.25 + 1.0) * x[k];
        random(&mut w, F);
        if boost {
            long = random(&mut w, F) * rf(s, BOOST[k]) + 3.5;
        }
        random(&mut w, F);
        seen.jets[k] = Some(long);
        wf(&mut w, fr + 0x9C, long);
        turn(&mut w, 0.0);
        scale(&mut w, 0x54, long);
        give(&mut w, n, [0xA90, 0xE10][k]);
        if material != 0 {
            for off in [0x10, 0x14, 0x18] {
                wr(&mut w, fr + off, 0xFF);
            }
            call_c(&mut w, F, &[(A0, material), (A1, 0), (A2, 0), (A3, 0xFF)], imports::func_8000E9BC);
            call_c(&mut w, F, &[(A0, material), (A1, bits(0.11)), (A2, 0)], imports::func_8003E0A0);
        }
    }
    (w, seen)
}

#[derive(Clone, Debug)]
struct Burn {
    seed: u64,
    pod: bool,
    own: bool,
    kind: u32,
    /// Bit 23 of `[p + 0x60]`, bits 13 and 3 of `[p + 0x64]`.
    flags: [bool; 3],
    hurt: [bool; 6],
    /// The switches and the button.
    test: [bool; 3],
    /// The arguments, `[p + 0x18C]`, `+0x330`, `+0x334`.
    x: [f32; 5],
    /// None, or [`node`]'s kinds plus 1.
    nodes: [u8; 4],
    time: f64,
    k: Option<[f32; 10]>,
}

fn burn() -> BoxedStrategy<Burn> {
    let x = || prop_oneof![4 => 0.0f32..1.5, 2 => 0.0f32..0.3, 1 => -1.0f32..0.0, 1 => prop::sample::select(vec![0.0f32, -0.0, 0.25, 1.0])];
    let n = || prop_oneof![1 => Just(0u8), 1 => Just(1u8), 1 => Just(2u8), 2 => Just(3u8)];
    (
        (any::<u64>(), prop::bool::weighted(0.65), prop::bool::weighted(0.95), prop_oneof![8 => 0u32..20, 1 => Just(u32::MAX)]),
        (prop::array::uniform3(prop::bool::weighted(0.3)), prop::array::uniform6(prop::bool::weighted(0.15)), prop::array::uniform3(prop::bool::weighted(0.75))),
        (prop::array::uniform5(x()), prop::array::uniform4(n()), prop_oneof![4 => 0.0f64..500.0, 1 => Just(0.0f64)]),
        prop::option::weighted(0.4, prop::array::uniform10(0.0f32..1.0)),
    )
        .prop_map(|((seed, pod, own, kind), (flags, hurt, test), (x, nodes, time), k)| Burn { seed, pod, own, kind, flags, hurt, test, x, nodes, time, k })
        .boxed()
}

fn burn_check(c: &Burn) -> Result<(State, Fire), TestCaseError> {
    let mut s = state(c.seed);
    s.randomise_memory(c.seed ^ 0x6180, POD, 0x2000);
    s.randomise_memory(c.seed ^ 0x6181, LIST, 0x1200);
    s.randomise_memory(c.seed ^ 0x6182, NODES, 0x1000);
    s.randomise_memory(c.seed ^ 0x6183, SP_AT - 0x300, 0x300);
    wr(&mut s, TEST[0], (c.seed >> 32) as u32);
    let bit = |s: &mut State, a: u32, bit: u32, on: bool| {
        let v = word(s, a) & !(1 << bit) | u32::from(on) << bit;
        wr(s, a, v);
    };
    for (a, b, on) in [(POD + 0x60, 23, c.flags[0]), (POD + 0x64, 13, c.flags[1]), (POD + 0x64, 3, c.flags[2]), (TEST[0], 8, c.test[0]), (PRESSED, 12, c.test[2])] {
        bit(&mut s, a, b, on);
    }
    for k in 0..6 {
        bit(&mut s, POD + 0x2A0 + 4 * k, 2, c.hurt[k as usize]);
    }
    wr(&mut s, TEST[1], u32::from(c.test[1]));
    for (off, x) in [0x18C, 0x330, 0x334].into_iter().zip(&c.x[2..]) {
        wf(&mut s, POD + off, *x);
    }
    for (a, v) in [(POD + 0x344, if c.own { OWN } else { 0 }), (POD + 0x1E70, INFO), (INFO + 0x18, KIND), (KIND, c.kind), (LIST + 0xF0, c.kind)] {
        wr(&mut s, a, v);
    }
    for (k, off) in [0x70, 0xA8, 0x74, 0xAC].into_iter().enumerate() {
        let n = NODES + 0x400 * k as u32;
        node(&mut s, n, c.nodes[k].max(1) - 1);
        // The list not used has other nodes than the one used.
        for (list, used) in [(LIST, !c.pod), (OWN, c.pod)] {
            wr(&mut s, list + off, if c.nodes[k] == 0 || !used { 0 } else { n });
        }
    }
    s.rdram.mem().write_f64(TIME, c.time);
    if let Some(k) = c.k {
        for (a, x) in [HURT[0], HURT[1], FLICKER[0], FLICKER[1], ALPHA[0], ALPHA[1], ALPHA[0] + 4, ALPHA[1] + 4, BOOST[0], BOOST[1]].into_iter().zip(k) {
            wf(&mut s, a, x);
        }
    }
    wr(&mut s, RSTATE, c.seed as u32);
    wb(&mut s, SEEDED, 1);
    (s.ctx.gpr[A0], s.ctx.gpr[A1]) = (if c.pod { sext(POD) } else { 0 }, sext(LIST));
    (s.ctx.gpr[A2], s.ctx.gpr[A3]) = (bits(c.x[0]), bits(c.x[1]));
    let (want, seen) = fire_model(&s);
    let after = run("func_80076180", misc::func_80076180, &s)?;
    same_memory(&after, &want)?;
    Ok((after, seen))
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1536))]

    /// A pod's or a list's fire, each kind and those outside, any flags and
    /// hurt parts, each node there or not; the ROM's constants or others.
    #[test]
    fn func_80076180(c in burn()) {
        burn_check(&c)?;
    }
}

fn plain() -> Burn {
    Burn {
        seed: 9,
        pod: true,
        own: true,
        kind: 0,
        flags: [false; 3],
        hurt: [false; 6],
        test: [false; 3],
        x: [0.5, 0.75, 1.0, 0.0, 0.5],
        nodes: [3; 4],
        time: 2.0,
        k: Some([0.5, 0.25, 0.0, 0.0, 0.0, 0.0, 0.625, 0.375, 0.0, 0.0]),
    }
}

/// The strengths by hand: a pod's, the test's, each hurt part.
#[test]
fn func_80076180_strengths() {
    let strength = |c: &Burn| burn_check(c).unwrap().1.strength;
    let base = plain();
    assert_eq!(strength(&base), [0.5, 0.75]);
    assert_eq!(strength(&Burn { flags: [false, false, true], ..base.clone() }), [0.25, 0.5]);
    for k in 0..6 {
        let mut c = base.clone();
        c.hurt[k] = true;
        assert_eq!(strength(&c), if k < 3 { [0.25, 0.75] } else { [0.5, 0.375] }, "{k}");
    }
    let free = Burn { pod: false, ..base };
    assert_eq!(strength(&free), [0.5, 0.75]);
    assert_eq!(strength(&Burn { x: [-1.0, -0.5, 0.0, 0.0, 0.0], ..free.clone() }), [0.0; 2]);
    for k in 0..8u32 {
        let test = [0, 1, 2].map(|b| k >> b & 1 != 0);
        assert_eq!(strength(&Burn { test, ..free.clone() }), if k == 7 { [1.0; 2] } else { [0.5, 0.75] }, "{test:?}");
    }
}

/// The glows and jets by hand: each kind, a weak fire with and without a
/// pod, the boost and the test without it.
#[test]
fn func_80076180_glows() {
    let seen = |c: &Burn| burn_check(c).unwrap().1;
    let base = plain();
    for kind in (0..20).chain([u32::MAX]) {
        let glow = |alpha: f32| match kind {
            4 | 6 | 16 => [1.0, 0.0, alpha],
            8 | 10 => [1.0, 0.0, 1.0],
            _ => [1.0, 60.0, 1.0],
        };
        assert_eq!(seen(&Burn { kind, ..base.clone() }).glows, [Some(glow(0.625)), Some(glow(0.375))], "{kind}");
    }
    let weak = Burn { x: [0.125, 0.25, 0.125, 0.125, 0.125], ..base.clone() };
    assert_eq!(seen(&weak).glows, [Some([0.125, 60.0, 1.0]); 2]);
    assert_eq!(seen(&Burn { pod: false, ..weak }).glows, [Some([0.125, 60.0, 0.125]), Some([1.0, 60.0, 1.0])]);
    for (flags, test, boost) in [([true, false, false], [false; 3], true), ([false, true, false], [false; 3], true), ([false; 3], [false; 3], false), ([true, true, false], [true; 3], false)] {
        let jets = seen(&Burn { flags, test, ..base.clone() }).jets;
        assert_eq!(jets == [Some(3.5); 2], boost, "{flags:?} {test:?}: {jets:?}");
    }
    assert_eq!(seen(&Burn { own: false, ..base }), Fire::default());
}
