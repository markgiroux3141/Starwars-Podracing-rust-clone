//! Depth 3 at 0x80036F98..0x8003D4F4 (game::render, spline): a model's
//! parts into a display list, a spline walker's frame as a matrix, and
//! (depth 2) a sprite made of tiles. Recompiled C vs Rust with the callees
//! as C.
//! The models replay the callees' C on a copy of the state in the same
//! order with the same arguments (and the s registers the port holds),
//! adding the functions' own stores; whole RDRAM is compared.

// Tests are named after the functions (func_80036F98), capitals included.
#![allow(non_snake_case)]

use difftest::rom::baserom;
use difftest::{compare, State};
use game::imports;
use game::misc::{MTX43_DEPTH, MTX43_STACK};
use game::recomp::{reg::*, RecompFn};
use game::render;
use game::render::DL2_HEAD;
use proptest::prelude::*;

fn run(name: &str, port: RecompFn, s: &State) -> Result<State, TestCaseError> {
    compare(name, port, s).map_err(|d| TestCaseError::fail(d.to_string()))
}

fn word(s: &State, a: u32) -> u32 {
    s.rdram.as_words()[((a - 0x8000_0000) / 4) as usize]
}

fn half(s: &State, a: u32) -> u16 {
    let w = word(s, a & !3);
    (if a & 2 == 0 { w >> 16 } else { w }) as u16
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

/// The ROM image's float at `va` (data segment).
fn rom_f(va: u32) -> f32 {
    let o = (va - 0x8000_0400 + 0x1000) as usize;
    f32::from_be_bytes(baserom()[o..o + 4].try_into().unwrap())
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

/// Appends a command to the list at [`DL2_HEAD`] (head read, stored
/// advanced, then the words).
fn append(w: &mut State, words: [u32; 2]) {
    let head = word(w, DL2_HEAD);
    wr(w, DL2_HEAD, head.wrapping_add(8));
    wr(w, head, words[0]);
    wr(w, head + 4, words[1]);
}

// ---- func_80036F98: a model's parts into a display list ----

const LIST_PTR: u32 = 0x800A_3D30;
const SECOND: u32 = 0x800A_3D60;
const FORCE: u32 = 0x800A_3D40;
const SLOT: u32 = 0x800A_3D38;
const DEFAULT_MAT: u32 = 0x800A_3D68;
const GEOM: u32 = 0x8011_2DD8;
const SENT: u32 = 0x8011_2DE0;
const MODE: u32 = 0x8011_2E14;
const TEX: u32 = 0x8011_2E18;
const SETTINGS: u32 = 0x800D_697C;
const LOOKAT_FLAG: u32 = 0x800A_3FE8;
const CAMP: u32 = 0x8011_2C94;

const MODEL: u32 = 0x8031_0000;
const ARRAY: u32 = 0x8031_1000;
const PARTS: u32 = 0x8031_2000;
const MATS: u32 = 0x8031_4000;
const SRCS: u32 = 0x8031_6000;
const TEXS: u32 = 0x8031_8000;
const TILES: u32 = 0x8031_C000;
const CAM: u32 = 0x8032_0000;
const LIST: u32 = 0x8034_0000;

/// The geometry mode bits by material flag bit, in the code's order.
const GEOM_BITS: [(u32, u32); 7] = [(1, 0x1_0000), (0, 0x2_0000), (2, 0x20_0000), (3, 0x400), (6, 0x200), (4, 0x4_0000), (5, 0x8_0000)];

/// The registers [`render::func_80036F98`] holds across its calls.
#[derive(Clone, Copy)]
struct Held {
    s0: u64,
    e: u32,
    model: u64,
    i: u32,
}

fn hold(w: &mut State, h: Held) {
    let g = &mut w.ctx.gpr;
    g[S0] = h.s0;
    g[S1] = sext(DL2_HEAD);
    g[S2] = sext(h.e);
    g[S3] = h.model;
    g[S4] = sext(SP_AT - 0xC8 + 0x7C);
    g[S5] = sext(TEX);
    g[S6] = sext(SLOT);
    g[S7] = u64::from(h.i);
    g[FP] = u64::from(4 * h.i);
}

fn copy13(w: &mut State, from: u32, to: u32) {
    for k in 0..13 {
        let v = word(w, from + 4 * k);
        wr(w, to + 4 * k, v);
    }
}

fn parts_model(s: &State) -> State {
    let mut w = s.clone();
    let fr = SP_AT - 0xC8;
    let model = s.ctx.gpr[A0] as u32;
    let l = word(&w, LIST_PTR);
    let old = word(&w, DL2_HEAD);
    wr(&mut w, DL2_HEAD, l);
    saves(&mut w, s, 0xC8, &[(0x18, S0), (0x1C, S1), (0x20, S2), (0x24, S3), (0x28, S4), (0x2C, S5), (0x30, S6), (0x34, S7), (0x38, FP), (0x3C, RA)]);
    wr(&mut w, fr + 0x70, old);
    let second = word(&w, SECOND) != 0;
    wr(&mut w, model + if second { 0x38 } else { 0x34 }, l);
    let mut i = 0u32;
    while (i as i32) < word(&w, model + 0x14) as i32 {
        let e = word(&w, word(&w, model + 0x18) + 4 * i);
        let dl = word(&w, e + 0x30);
        append(&mut w, [0xE700_0000, 0]);
        wr(&mut w, fr + 0xB8, dl);
        let mat = word(&w, e);
        let mut g = word(&w, GEOM);
        if mat != 0 {
            let f = word(&w, mat);
            for (bit, mask) in GEOM_BITS {
                if f >> bit & 1 != 0 {
                    g |= mask;
                } else {
                    g &= !mask;
                }
            }
        }
        let mut h = Held { s0: sext(g), e, model: s.ctx.gpr[A0], i };
        hold(&mut w, h);
        call_c(&mut w, 0xC8, &[(A0, sext(g))], imports::func_800358A0);
        let gv = w.ctx.gpr[V0];
        h.s0 = gv;
        if !(word(&w, FORCE) == 0 && gv == sext(word(&w, GEOM))) {
            const MASK: u64 = 0x2F_0605;
            append(&mut w, [0xD9FF_FFFF, (gv & MASK) as u32]);
            append(&mut w, [0xD900_0000 | (!(!gv & MASK) & 0xFF_FFFF) as u32, 0]);
        }
        if gv & 0xC_0000 != 0 {
            let k = word(&w, SLOT);
            if (k as i32) < 10 {
                let second = word(&w, SECOND) != 0;
                wr(&mut w, model + if second { 0x20 } else { 0x1C }, k);
                let la = 0x8011_2C98u32.wrapping_add(word(&w, SLOT) << 5);
                hold(&mut w, h);
                call_c(&mut w, 0xC8, &[(A0, sext(la))], imports::func_800366DC);
                let f = word(&w, model + 0x10);
                wr(&mut w, model + 0x10, f | 0x80);
                let k = word(&w, SLOT);
                wr(&mut w, SLOT, k.wrapping_add(1));
            }
        }
        wr(&mut w, GEOM, gv as u32);
        let mat = word(&w, e);
        let src = if mat != 0 && word(&w, mat + 0xC) != 0 { word(&w, mat + 0xC) } else { DEFAULT_MAT };
        copy13(&mut w, src, fr + 0x7C);
        hold(&mut w, h);
        let q = word(&w, e);
        call_c(&mut w, 0xC8, &[(A0, sext(fr + 0x7C)), (A1, sext(q))], imports::func_8003594C);
        hold(&mut w, h);
        let force = word(&w, FORCE);
        call_c(&mut w, 0xC8, &[(A0, sext(fr + 0x7C)), (A1, sext(force))], imports::func_80035BF0);
        copy13(&mut w, fr + 0x7C, SENT);
        if word(&w, FORCE) != 0 {
            wr(&mut w, TEX, u32::MAX);
            wr(&mut w, MODE, 0xFF);
        }
        let mat = word(&w, e);
        let t = if mat != 0 { word(&w, mat + 8) } else { 0 };
        if word(&w, SETTINGS) & 0x10 == 0 && mat != 0 && t != 0 {
            if t != word(&w, TEX) || word(&w, mat) & 0x4000 != 0 {
                wr(&mut w, TEX, t);
                append(&mut w, [0xE700_0000, 0]);
                let mat = word(&w, e);
                let (ss, tt) = (half(&w, mat + 4) as i16 as i64 as u64, half(&w, mat + 6) as i16 as i64 as u64);
                hold(&mut w, h);
                let a0 = sext(word(&w, TEX));
                call_c(&mut w, 0xC8, &[(A0, a0), (A1, ss), (A2, tt)], imports::func_80036314);
            } else {
                append(&mut w, [0xE700_0000, 0]);
            }
        } else {
            wr(&mut w, TEX, u32::MAX);
            append(&mut w, [0xD700_0000, 0]);
        }
        let dl = word(&w, fr + 0xB8);
        if dl != 0 {
            append(&mut w, [0xDE00_0000, dl]);
        }
        i += 1;
    }
    let head = word(&w, DL2_HEAD);
    wr(&mut w, LIST_PTR, head.wrapping_add(8));
    wr(&mut w, head, 0xDF00_0000);
    wr(&mut w, head + 4, 0);
    let old = word(&w, fr + 0x70);
    wr(&mut w, DL2_HEAD, old);
    wr(&mut w, FORCE, 0);
    w
}

#[derive(Clone, Debug)]
struct Mat {
    flags: u32,
    st: (u16, u16),
    /// 0: no texture, 1: the cached one, 2: its own record.
    tex: u8,
    own_src: bool,
}

#[derive(Clone, Debug)]
struct Scene {
    n: i32,
    /// Per part: the material (None: null) and whether it has a display list.
    parts: Vec<(Option<usize>, u32)>,
    mats: Vec<Mat>,
    geom: u32,
    tex_cache: u8,
    slot: i32,
    second: u32,
    force: u32,
    settings: u32,
    flags: [u32; 5],
    lookat: u32,
    default_mat: Option<u64>,
    top: [f32; 12],
    cam: [f32; 3],
    depth: u32,
}

fn small() -> BoxedStrategy<f32> {
    prop_oneof![3 => -100.0f32..100.0, 1 => (-3i32..=3).prop_map(|n| n as f32), 1 => -1.0f32..1.0].boxed()
}

fn scene() -> BoxedStrategy<Scene> {
    let mat = (
        prop_oneof![any::<u32>(), any::<u32>().prop_map(|f| f & !0x4000), any::<u32>().prop_map(|f| f | 0x4000)],
        (any::<u16>(), any::<u16>()),
        prop_oneof![1 => Just(0u8), 2 => Just(1u8), 2 => Just(2u8)],
        any::<bool>(),
    )
        .prop_map(|(flags, st, tex, own_src)| Mat { flags, st, tex, own_src });
    (
        (
            prop_oneof![1 => Just(0i32), 1 => Just(-1i32), 1 => Just(i32::MIN), 8 => 1i32..=5],
            prop::collection::vec((prop_oneof![1 => Just(None), 4 => (0usize..3).prop_map(Some)], prop_oneof![Just(0u32), any::<u32>()]), 5),
            prop::collection::vec(mat, 3),
            prop_oneof![any::<u32>(), Just(0u32), any::<u32>().prop_map(|g| g | 0xC_0000)],
            0u8..3,
            prop_oneof![Just(-100i32), 0i32..=12, Just(9i32), Just(10i32)],
            prop_oneof![Just(0u32), Just(1u32), any::<u32>()],
            prop_oneof![2 => Just(0u32), 1 => Just(1u32), 1 => any::<u32>()],
        ),
        (
            any::<u32>(),
            prop::array::uniform5(prop_oneof![Just(0u32), Just(1u32), any::<u32>()]),
            prop_oneof![Just(0u32), Just(1u32)],
            prop::option::weighted(0.25, any::<u64>()),
            prop::array::uniform12(small()),
            prop::array::uniform3(small()),
            0u32..6,
        ),
    )
        .prop_map(|((n, parts, mats, geom, tex_cache, slot, second, force), (settings, flags, lookat, default_mat, top, cam, depth))| Scene {
            n,
            parts,
            mats,
            geom,
            tex_cache,
            slot,
            second,
            force,
            settings,
            flags,
            lookat,
            default_mat,
            top,
            cam,
            depth,
        })
        .boxed()
}

/// Globals read by the callees, by `Scene::flags`: `[0x800A4740]`,
/// `[0x800A4744]`, `[0x800A3D9C]`, `[0x800A3DA8]`, and the settings word's
/// low byte replaced (bits 4..6 matter here and in the callees).
const CALLEE_FLAGS: [u32; 4] = [0x800A_4740, 0x800A_4744, 0x800A_3D9C, 0x800A_3DA8];

fn parts_state(seed: u64, sc: &Scene) -> State {
    let mut s = state(seed);
    s.randomise_memory(seed ^ 1, MODEL, 0x40);
    s.randomise_memory(seed ^ 2, PARTS, 0x40 * 5);
    s.randomise_memory(seed ^ 3, MATS, 0x100 * 3);
    s.randomise_memory(seed ^ 4, SRCS, 0x40 * 3);
    s.randomise_memory(seed ^ 5, TEXS, 0x100 * 3);
    s.randomise_memory(seed ^ 6, TILES, 0x400);
    s.randomise_memory(seed ^ 7, LIST, 0x4000);
    s.randomise_memory(seed ^ 8, 0x8011_2C98, 0x140);
    s.randomise_memory(seed ^ 10, 0x8011_2018, 0xA0);
    s.randomise_memory(seed ^ 9, SENT, 0x40);
    let list = LIST + ((seed as u32 >> 4) & 0x3F8);
    wr(&mut s, LIST_PTR, list);
    wr(&mut s, MODEL + 0x14, sc.n as u32);
    wr(&mut s, MODEL + 0x18, ARRAY);
    for (i, &(mat, dl)) in sc.parts.iter().enumerate() {
        let e = PARTS + 0x40 * i as u32;
        wr(&mut s, ARRAY + 4 * i as u32, e);
        wr(&mut s, e, mat.map_or(0, |j| MATS + 0x100 * j as u32));
        wr(&mut s, e + 0x30, dl);
    }
    // The cached texture: none (-1) or one of the records; every texture
    // a material names is a record (a material "naming the cache" with no
    // cache names its own record).
    let cached = match sc.tex_cache {
        0 => u32::MAX,
        k => TEXS + 0x100 * (2 * u32::from(k) - 2),
    };
    wr(&mut s, TEX, cached);
    for (j, m) in sc.mats.iter().enumerate() {
        let a = MATS + 0x100 * j as u32;
        let rec = TEXS + 0x100 * j as u32;
        wr(&mut s, a, m.flags);
        wh(&mut s, a + 4, m.st.0);
        wh(&mut s, a + 6, m.st.1);
        wr(&mut s, a + 8, match m.tex { 0 => 0, 1 if cached != u32::MAX => cached, _ => rec });
        wr(&mut s, a + 0xC, if m.own_src { SRCS + 0x40 * j as u32 } else { 0 });
        // The texture record's tiles: null or 16-byte records.
        for k in 0..7u32 {
            let t = word(&s, rec + 0x1C + 4 * k);
            wr(&mut s, rec + 0x1C + 4 * k, if t & 1 == 0 { 0 } else { TILES + 0x20 * (3 * j as u32 + k % 3) });
        }
    }
    wr(&mut s, GEOM, sc.geom);
    wr(&mut s, SLOT, sc.slot as u32);
    wr(&mut s, SECOND, sc.second);
    wr(&mut s, FORCE, sc.force);
    wr(&mut s, SETTINGS, sc.settings);
    for (k, a) in CALLEE_FLAGS.iter().enumerate() {
        wr(&mut s, *a, sc.flags[k]);
    }
    wr(&mut s, MODE, sc.flags[4]);
    if let Some(r) = sc.default_mat {
        s.randomise_memory(r, DEFAULT_MAT, 0x34);
    }
    // func_800366DC's inputs: its flag, the matrix stack top, the camera.
    wr(&mut s, LOOKAT_FLAG, sc.lookat);
    wr(&mut s, MTX43_DEPTH, sc.depth);
    for (k, x) in sc.top.iter().enumerate() {
        wf(&mut s, MTX43_STACK + 48 * sc.depth + 4 * k as u32, *x);
    }
    wr(&mut s, CAMP, CAM);
    for (k, x) in sc.cam.iter().enumerate() {
        wf(&mut s, CAM + 0xA0 + 4 * k as u32, *x);
    }
    s.ctx.gpr[A0] = sext(MODEL);
    s
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// Up to five parts with or without materials, display lists and
    /// copy sources; textures null, the cached one (kept or reloaded by
    /// bit 14) or a record; LookAt slots around 10 and negative; forced or
    /// not; the second list's offsets; the default material perturbed.
    #[test]
    fn func_80036F98(seed: u64, sc in scene()) {
        let s = parts_state(seed, &sc);
        let want = parts_model(&s);
        let after = run("func_80036F98", render::func_80036F98, &s)?;
        same_memory(&after, &want)?;
    }
}

/// Each path at least once (a check of the strategy's reach, by the
/// statement): the texture paths, the geometry mode skipped and sent, a
/// LookAt taken and refused.
#[test]
fn func_80036F98_paths() {
    let mut runner = proptest::test_runner::TestRunner::deterministic();
    let mut seen = [0u32; 7];
    for _ in 0..400 {
        let sc = scene().new_tree(&mut runner).unwrap().current();
        let s = parts_state(runner.rng().next_u64(), &sc);
        for i in 0..sc.n.clamp(0, 5) as u32 {
            let e = word(&s, ARRAY + 4 * i);
            let mat = word(&s, e);
            if mat != 0 && sc.settings & 0x10 == 0 && word(&s, mat + 8) != 0 {
                if word(&s, mat + 8) == word(&s, TEX) {
                    seen[if word(&s, mat) & 0x4000 != 0 { 0 } else { 1 }] += 1;
                } else {
                    seen[2] += 1;
                }
            } else {
                seen[3] += 1;
            }
        }
        if sc.n > 0 {
            seen[if sc.force == 0 { 4 } else { 5 }] += 1;
            if sc.slot < 10 && sc.geom & 0xC_0000 != 0 {
                seen[6] += 1;
            }
        }
        compare("func_80036F98", render::func_80036F98, &s).unwrap();
    }
    assert!(seen.iter().all(|&c| c >= 10), "{seen:?}");
}

// ---- func_8003B02C: a spline walker's frame as a matrix ----

const SPLINE: u32 = 0x8035_0000;
const POINTS: u32 = 0x8035_1000;
const WALKER: u32 = 0x8035_4000;
const MAT: u32 = 0x8035_5000;
const N: u32 = 12;
/// The short-tangent threshold (a double).
const SHORT: u32 = 0x800A_AB00;

fn pt(i: u32) -> u32 {
    POINTS + i * 0x54
}

fn ok(x: f32) -> Option<f32> {
    (!x.is_nan()).then_some(x)
}

#[derive(Clone, Debug)]
struct Point {
    succ: Vec<u16>,
    pred: Vec<u16>,
    floats: [f32; 12],
}

#[derive(Clone, Debug)]
struct Walk {
    kind: i16,
    points: Vec<Point>,
    /// All points the same (tangents zero or rounding noise).
    flat: bool,
    speed: f32,
    t: f32,
    dt: f64,
    idx: [u32; 4],
    ends: (u32, u32),
    choice: u32,
    /// None: the ROM's threshold; Some: written.
    k: Option<f64>,
    /// 1: the threshold written equal to `f64(|T|)`, 2: to the next double
    /// above it.
    tie: u8,
}

fn walk() -> BoxedStrategy<Walk> {
    let point = (
        prop::collection::vec(0u16..N as u16, 0..=2),
        prop::collection::vec(0u16..N as u16, 0..=3),
        prop::array::uniform12(prop_oneof![3 => -100.0f32..100.0, 1 => (-2i32..=2).prop_map(|n| n as f32), 1 => -0.01f32..0.01]),
    )
        .prop_map(|(succ, pred, floats)| Point { succ, pred, floats });
    let t = prop_oneof![
        4 => -1.5f32..2.5,
        1 => Just(0.5f32),
        1 => prop_oneof![Just(f32::from_bits(0x3EFF_FFFF)), Just(f32::from_bits(0x3F00_0001)), Just(0.0f32), Just(-0.0f32), Just(1.0f32)],
    ];
    let dt = prop_oneof![3 => 0.0f64..0.05, 2 => Just(0.0f64)];
    let speed = prop_oneof![2 => -40.0f32..40.0, 1 => Just(0.0f32)];
    let k = prop_oneof![
        3 => Just(None),
        1 => (1.0f64..2.0, -30i32..12).prop_map(|(m, e)| Some(m * 2f64.powi(e))),
        1 => Just(Some(0.0f64)),
        1 => Just(Some(-0.0f64)),
    ];
    (
        (prop_oneof![Just(0i16), Just(1i16), any::<i16>()], prop::collection::vec(point, N as usize), prop::bool::weighted(0.3)),
        (speed, t, dt),
        (prop::array::uniform4(0u32..N), (prop_oneof![Just(0u32), any::<u32>()], prop_oneof![Just(0u32), any::<u32>()])),
        // A negative choice indexes before the successor list (outside
        // the domain of func_8003ABA0).
        (0u32..4, k, prop_oneof![3 => Just(0u8), 1 => 1u8..3]),
    )
        .prop_map(|((kind, points, flat), (speed, t, dt), (idx, ends), (choice, k, tie))| Walk { kind, points, flat, speed, t, dt, idx, ends, choice, k, tie })
        .boxed()
}

fn walk_state(seed: u64, wk: &Walk) -> State {
    let mut s = state(seed);
    s.randomise_memory(seed ^ 0xB02C, SPLINE, 0x6000);
    s.randomise_memory(seed ^ 0xB02D, MAT, 0x40);
    wh(&mut s, SPLINE, wk.kind as u16);
    wr(&mut s, SPLINE + 4, N);
    wr(&mut s, SPLINE + 0xC, POINTS);
    for (i, p) in wk.points.iter().enumerate() {
        let a = pt(i as u32);
        wh(&mut s, a, p.succ.len() as u16);
        wh(&mut s, a + 2, p.pred.len() as u16);
        for (k, &v) in p.succ.iter().enumerate() {
            wh(&mut s, a + 4 + 2 * k as u32, v);
        }
        for (k, &v) in p.pred.iter().enumerate() {
            wh(&mut s, a + 8 + 2 * k as u32, v);
        }
        let floats = if wk.flat { &wk.points[0].floats } else { &p.floats };
        for (k, &x) in floats.iter().enumerate() {
            wf(&mut s, a + 0x10 + 4 * k as u32, x);
        }
    }
    wr(&mut s, WALKER, SPLINE);
    wf(&mut s, WALKER + 4, wk.speed);
    wf(&mut s, WALKER + 8, wk.t);
    for (k, &i) in wk.idx.iter().enumerate() {
        wr(&mut s, WALKER + 0x10 + 4 * k as u32, i);
    }
    wr(&mut s, WALKER + 0x20, wk.ends.0);
    wr(&mut s, WALKER + 0x24, wk.ends.1);
    wr(&mut s, WALKER + 0x28, wk.choice);
    s.rdram.mem().write_f64(game::misc::FRAME_TIME, wk.dt);
    if let Some(k) = wk.k {
        s.rdram.mem().write_f64(SHORT, k);
    }
    (s.ctx.gpr[A0], s.ctx.gpr[A1]) = (sext(WALKER), sext(MAT));
    if wk.tie != 0 {
        let l = f64::from(tangent_length(&s));
        s.rdram.mem().write_f64(SHORT, if wk.tie == 1 { l } else { f64::from_bits(l.to_bits() + 1) });
    }
    s
}

/// `|T|` as the C computes it after the advance of the walker.
fn tangent_length(s: &State) -> f32 {
    let mut w = s.clone();
    let fr = SP_AT - 0x80;
    w.ctx.gpr[S0] = s.ctx.gpr[A0];
    w.ctx.gpr[S1] = s.ctx.gpr[A1];
    call_c(&mut w, 0x80, &[(A0, s.ctx.gpr[A0]), (A1, sext(fr + 0x28))], imports::func_8003AE64);
    call_c(&mut w, 0x80, &[(A0, sext(fr + 0x34))], imports::func_800153C0);
    w.ctx.fpr[0].fl()
}

fn frame_model(s: &State) -> Option<State> {
    let mut w = s.clone();
    let fr = SP_AT - 0x80;
    let wa = s.ctx.gpr[A0] as u32;
    let mat = s.ctx.gpr[A1] as u32;
    saves(&mut w, s, 0x80, &[(0x1C, S0), (0x20, S1), (0x24, RA)]);
    w.ctx.gpr[S0] = s.ctx.gpr[A0];
    w.ctx.gpr[S1] = s.ctx.gpr[A1];
    call_c(&mut w, 0x80, &[(A0, s.ctx.gpr[A0]), (A1, sext(fr + 0x28))], imports::func_8003AE64);
    call_c(&mut w, 0x80, &[(A0, sext(fr + 0x34))], imports::func_800153C0);
    let l = ok(w.ctx.fpr[0].fl())?;
    if f64::from(l) < rd64(&w, SHORT) {
        let t: u32 = if rf(&w, wa + 8) < 0.5 { 0x3A83_126F } else { 0x3F7F_BE77 };
        wr(&mut w, fr + 0x10, fr + 0x28);
        let spl = word(&w, wa);
        call_c(&mut w, 0x80, &[(A0, sext(spl)), (A1, 2), (A2, sext(t)), (A3, sext(wa + 0x10))], imports::func_8003A5D0);
    }
    w.ctx.gpr[S0] = sext(fr + 0x68);
    let (p, t, u, sv, v) = (fr + 0x28, fr + 0x34, fr + 0x4C, fr + 0x68, fr + 0x74);
    call_c(&mut w, 0x80, &[(A0, sext(sv)), (A1, sext(t)), (A2, sext(u))], imports::func_80015538);
    call_c(&mut w, 0x80, &[(A0, sext(v)), (A1, sext(sv)), (A2, sext(t))], imports::func_80015538);
    for x in [sv, v, t] {
        call_c(&mut w, 0x80, &[(A0, sext(x))], imports::func_800154D0);
    }
    for r in 0..3 {
        wr(&mut w, mat + 0xC + 0x10 * r, 0);
    }
    wf(&mut w, mat + 0x3C, 1.0);
    for (r, x) in [sv, t, v].into_iter().enumerate() {
        copy3(&mut w, x, mat + 0x10 * r as u32);
    }
    copy3(&mut w, mat + 0x30, fr + 0x5C);
    copy3(&mut w, p, mat + 0x30);
    Some(w)
}

/// A double in RDRAM (high word first).
fn rd64(s: &State, a: u32) -> f64 {
    f64::from_bits(u64::from(word(s, a)) << 32 | u64::from(word(s, a + 4)))
}

fn copy3(w: &mut State, from: u32, to: u32) {
    for k in 0..3 {
        let v = word(w, from + 4 * k);
        wr(w, to + 4 * k, v);
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// Random and flat splines (zero or noise tangents), positions around
    /// [0, 1] with 0.5 and its neighbours, advancing or not; the threshold
    /// of the ROM, written ones (zeros, scale-free) and ties with `f64(|T|)`.
    #[test]
    fn func_8003B02C(seed: u64, wk in walk()) {
        let s = walk_state(seed, &wk);
        let want = frame_model(&s);
        prop_assume!(want.is_some());
        let after = run("func_8003B02C", game::spline::func_8003B02C, &s)?;
        same_memory(&after, &want.unwrap())?;
    }
}

/// The short-tangent evaluation at both ends with `[w + 8] = 0.5` exactly
/// and its neighbours (no advance), the threshold forcing it; and the
/// strategy reaching the short branch with the threshold of the ROM.
#[test]
fn func_8003B02C_half() {
    let mut runner = proptest::test_runner::TestRunner::deterministic();
    for t in [0.5f32, f32::from_bits(0x3EFF_FFFF), f32::from_bits(0x3F00_0001), 0.0, 1.0] {
        let mut wk = walk().new_tree(&mut runner).unwrap().current();
        (wk.t, wk.speed, wk.k, wk.tie, wk.flat) = (t, 0.0, Some(1.0e30), 0, false);
        let s = walk_state(t.to_bits() as u64, &wk);
        let want = frame_model(&s).unwrap();
        let after = compare("func_8003B02C", game::spline::func_8003B02C, &s).unwrap_or_else(|d| panic!("{d}"));
        assert!(after.rdram.as_words() == want.rdram.as_words(), "t = {t}");
    }
    let mut short = 0;
    for i in 0..300 {
        let mut wk = walk().new_tree(&mut runner).unwrap().current();
        (wk.k, wk.tie) = (None, 0);
        let s = walk_state(i, &wk);
        if f64::from(tangent_length(&s)) < rd64(&s, SHORT) {
            short += 1;
        }
    }
    assert!(short >= 20, "{short}");
}

// ---- func_8003D4F4 (depth 2): a sprite made of tiles ----

const DL_HEAD: u32 = 0x8012_17B0;
const SPR: u32 = 0x8036_0000;
const SPR_DEFAULT: u32 = 0x800A_4908;
const SHEET_TILES: u32 = 0x8036_0100;
const LIST2: u32 = 0x8037_0000;
const LAST_FLAGS: u32 = 0x800A_4960;
const PRIM_DEPTH: u32 = 0x800A_48D4;
const CLIP: u32 = 0x8011_4540;
const LAST_IMAGE: u32 = 0x800A_48D0;
const SCREEN: u32 = 0x8011_4470;
/// The scale threshold `K` and the two `K2` words.
const KS: u32 = 0x800A_AB14;
const K2A: u32 = 0x800A_AB18;
const K2B: u32 = 0x800A_AB1C;

/// `trunc.w.s` as the host C does it (`cvttss2si`).
fn trunc(x: f32) -> i32 {
    if x > -2147483904.0 && x < 2147483648.0 { x as i32 } else { i32::MIN }
}

fn byte(s: &State, a: u32) -> u8 {
    (word(s, a & !3) >> (8 * (3 - (a & 3)))) as u8
}

fn h16(s: &State, a: u32) -> i32 {
    half(s, a) as i16 as i32
}

/// Appends a command at the frame cursor `sp + 0x11C`.
fn emit(w: &mut State, fr: u32, w0: u32, w1: u32) {
    let c = word(w, fr + 0x11C);
    wr(w, fr + 0x11C, c.wrapping_add(8));
    wr(w, c, w0);
    wr(w, c + 4, w1);
}

fn mulf(a: f32, b: f32) -> Option<f32> {
    Some(ok(a)? * ok(b)?)
}
fn addf(a: f32, b: f32) -> Option<f32> {
    Some(ok(a)? + ok(b)?)
}
fn subf(a: f32, b: f32) -> Option<f32> {
    Some(ok(a)? - ok(b)?)
}
fn divf(a: f32, b: f32) -> Option<f32> {
    Some(ok(a)? / ok(b)?)
}

/// `(base + f32(i) * k)`, the code's screen coordinate (not fused).
fn place(base: f32, i: i32, k: f32) -> Option<f32> {
    addf(base, mulf(i as f32, k)?)
}

/// The subpixel texture offset: `trunc(f32(trunc(1024 / k + 0.5)) *
/// (f32(trunc(v + k2)) - v))`.
fn subpixel(v: f32, k: f32, k2: f32) -> Option<i32> {
    let d = trunc(addf(divf(1024.0, k)?, 0.5)?);
    let r = trunc(addf(v, k2)?);
    Some(trunc(mulf(d as f32, subf(r as f32, v)?)?))
}

fn render_modes(w: &mut State, fr: u32, flags: u32) {
    let l = word(w, LAST_FLAGS);
    if flags == l {
        wr(w, LAST_FLAGS, flags);
        return;
    }
    let (mut a1, mut a2, mut send) = if flags & 2 != 0 {
        (0x0040_4340u32, 0x0010_4340u32, l & 2 == 0)
    } else if flags & 1 != 0 {
        (0x0040_4240, 0x0010_4240, l & 2 != 0 || l & 1 == 0)
    } else {
        (0x0C08_7008, 0x0302_7008, l & 2 != 0 || l & 1 == 0)
    };
    if flags & 0x10 == 0 {
        if l & 0x10 != 0 {
            emit(w, fr, 0xEE00_0000, 0);
            emit(w, fr, 0xE200_1D00, 0);
            send = true;
        }
    } else {
        a1 |= 0x10;
        a2 |= 0x10;
        if l & 0x10 == 0 {
            let z = word(w, PRIM_DEPTH) << 16;
            emit(w, fr, 0xEE00_0000, z);
            emit(w, fr, 0xE200_1D00, 4);
            send = true;
        }
    }
    if send {
        emit(w, fr, 0xE200_001C, a1 | a2);
    }
    if flags & 4 != 0 {
        if word(w, LAST_FLAGS) & 4 == 0 {
            emit(w, fr, 0xF900_0000, 0xFFFF_FF01);
            emit(w, fr, 0xE200_1E01, 1);
        }
    } else if word(w, LAST_FLAGS) & 4 != 0 {
        emit(w, fr, 0xE200_1E01, 0);
    }
    if flags & 0x100 != 0 && word(w, LAST_FLAGS) & 0x100 == 0 {
        emit(w, fr, 0xE300_1201, 0x3000);
    } else if flags & 0x20 != 0 && word(w, LAST_FLAGS) & 0x20 == 0 {
        emit(w, fr, 0xE300_1201, 0x3000);
    } else if flags & 0x120 == 0 && word(w, LAST_FLAGS) & 0x120 != 0 {
        emit(w, fr, 0xE300_1201, 0);
    }
    wr(w, LAST_FLAGS, flags);
}

fn sprite_model(s: &State) -> Option<State> {
    let mut w = s.clone();
    let fr = SP_AT - 0x188;
    saves(&mut w, s, 0x188, &[(0x58, S2), (0x5C, RA), (0x54, S1), (0x50, S0), (0x18C, A1), (0x190, A2)]);
    let head = word(&w, DL_HEAD);
    wr(&mut w, fr + 0x11C, head);
    let mut flags = word(&w, SP_AT + 0x20);
    if flags & 8 != 0 {
        return Some(w);
    }
    let sx = f32::from_bits(s.ctx.gpr[A3] as u32);
    let sy = rf(&w, SP_AT + 0x10);
    let k = rf(&w, KS);
    if sx <= k || sy <= k {
        return Some(w);
    }
    if sx == 1.0 && sy == 1.0 {
        flags |= 0x20;
    } else {
        flags &= !0x20;
    }
    let s0 = if s.ctx.gpr[A0] != 0 { s.ctx.gpr[A0] } else { sext(SPR_DEFAULT) };
    let spr = s0 as u32;
    let first = word(&w, spr + 0x10);
    w.ctx.gpr[S0] = s0;
    w.ctx.gpr[S1] = sext(first);
    w.ctx.gpr[S2] = sext(flags);
    if flags & 1 << 23 != 0 {
        wr(&mut w, fr + 0x194, sx.to_bits());
        let angle = ok(rf(&w, SP_AT + 0x14))?;
        w.ctx.fpr[12].set_u32l(angle.to_bits());
        call_c(&mut w, 0x188, &[(A1, sext(fr + 0x170)), (A2, sext(fr + 0x16C))], imports::func_80014CC0);
    } else {
        wf(&mut w, fr + 0x16C, 1.0);
        wf(&mut w, fr + 0x170, 0.0);
    }
    let (cx, cy) = if flags & 1 << 17 != 0 {
        (mulf(mulf(h16(&w, spr) as f32, 0.5)?, sx)?, mulf(mulf(h16(&w, spr + 2) as f32, 0.5)?, rf(&w, SP_AT + 0x10))?)
    } else {
        (0.0, 0.0)
    };
    wf(&mut w, fr + 0x12C, cx);
    wf(&mut w, fr + 0x128, cy);
    emit(&mut w, fr, 0xE700_0000, 0);
    render_modes(&mut w, fr, flags);
    // QUIRK: the primitive colour goes through the global head, which
    // still points at the pipe sync.
    let g = word(&w, DL_HEAD);
    wr(&mut w, DL_HEAD, g.wrapping_add(8));
    wr(&mut w, g, 0xFA00_0000);
    let rgba = u32::from(byte(&w, SP_AT + 0x27)) << 24 | u32::from(byte(&w, SP_AT + 0x2B)) << 16 | u32::from(byte(&w, SP_AT + 0x2F)) << 8 | u32::from(byte(&w, SP_AT + 0x33));
    wr(&mut w, g + 4, rgba);
    if flags & 1 << 16 != 0 {
        emit(&mut w, fr, 0xFC11_FE23, 0xFFFF_F7FB);
    } else if flags & 1 << 28 != 0 {
        emit(&mut w, fr, 0xFCFF_97FF, 0xFF2D_FEFF);
    } else {
        emit(&mut w, fr, 0xFC11_9623, 0xFF2F_FFFF);
    }
    if byte(&w, spr + 4) == 2 {
        emit(&mut w, fr, 0xE300_1001, 0x8000);
        let pal = word(&w, spr + 8);
        emit(&mut w, fr, 0xFD10_0000, pal);
        emit(&mut w, fr, 0xE800_0000, 0);
        emit(&mut w, fr, 0xF500_0100, 0x0700_0000);
        emit(&mut w, fr, 0xE600_0000, 0);
        let n = if byte(&w, spr + 5) != 0 { 0x073F_C000 } else { 0x0703_C000 };
        emit(&mut w, fr, 0xF000_0000, n);
        emit(&mut w, fr, 0xE700_0000, 0);
        emit(&mut w, fr, 0xE600_0000, 0);
    }
    let fixed_s = flags & 0x500_0000;
    wr(&mut w, fr + 0x80, fixed_s);
    let dsdx = if fixed_s != 0 { 0x400 } else { trunc(addf(divf(1024.0, sx)?, 0.5)?) };
    wr(&mut w, fr + 0x15C, dsdx as u32);
    let fixed_t = flags & 0xA00_0000;
    let dtdy = if fixed_t != 0 { 0x400 } else { trunc(addf(divf(1024.0, rf(&w, SP_AT + 0x10))?, 0.5)?) };
    wr(&mut w, fr + 0x158, dtdy as u32);
    if first != 0 {
        tiles_model(&mut w, fr, spr, first, flags, sx, fixed_t)?;
    }
    if byte(&w, spr + 4) == 2 {
        emit(&mut w, fr, 0xE300_1001, 0);
    }
    let c = word(&w, fr + 0x11C);
    wr(&mut w, DL_HEAD, c);
    Some(w)
}

fn tiles_model(w: &mut State, fr: u32, spr: u32, first: u32, flags: u32, sx: f32, fixed_t: u32) -> Option<()> {
    let mut n = h16(w, spr + 0xC);
    if n <= 0 {
        return Some(());
    }
    let mut tile = first;
    let mut tw = h16(w, tile);
    if tw <= 0 {
        return Some(());
    }
    let xflip = flags & 0x2000 != 0;
    let yflip = flags & 0x4000 != 0;
    let mut k2 = rf(w, K2A);
    wr(w, fr + 0x7C, fixed_t);
    // QUIRK: uninitialised until a new row or a drawn tile sets it.
    let mut t = word(w, fr + 0x150) as i32;
    let (mut x0, mut x1, mut y0, mut y1) = (-1i32, 9000i32, -1i32, 9000i32);
    let mut count = 0i32;
    loop {
        if !xflip {
            x1 = tw.wrapping_add(x0);
        } else {
            x0 = x1.wrapping_sub(tw);
        }
        let fits = x0 >= 0 && !(h16(w, spr) < x1);
        if !fits {
            let th = h16(w, tile + 2);
            let th = if th == 0 { h16(w, spr + 0xE) } else { th };
            if y0 != -1 {
                if !yflip {
                    y0 = y1;
                    y1 = y1.wrapping_add(th);
                } else {
                    y1 = y0;
                    y0 = y0.wrapping_sub(th);
                }
            } else if !yflip {
                y0 = 0;
                y1 = th;
            } else {
                y1 = h16(w, spr + 2);
                y0 = y1.wrapping_sub(th);
            }
            if y0 < 0 {
                return Some(());
            }
            x0 = 0;
            x1 = tw;
            if h16(w, spr + 2) < y1 {
                return Some(());
            }
            t = y1.wrapping_sub(y0).wrapping_sub(1) << 5;
            let base = subf(h16(w, fr + 0x192) as f32, rf(w, fr + 0x128))?;
            if xflip {
                x1 = h16(w, spr);
                x0 = x1.wrapping_sub(tw);
            }
            let sy = rf(w, SP_AT + 0x10);
            let ya = place(base, y0, sy)?;
            wf(w, fr + 0x17C, ya);
            let yb = place(base, y1, sy)?;
            wf(w, fr + 0x174, yb);
            if yflip {
                t = subpixel(ya, rf(w, SP_AT + 0x10), k2)?.wrapping_add(0x10) >> 5;
                if flags & 0x100 != 0 {
                    t = t.wrapping_add(0x10);
                }
                if word(w, fr + 0x7C) != 0 {
                    t = t.wrapping_sub(trunc(mulf(32.0, subf(yb, ya)?)?));
                }
            }
        }
        let base = subf(h16(w, fr + 0x18E) as f32, rf(w, fr + 0x12C))?;
        let sv;
        if !xflip {
            let xa = place(base, x0, sx)?;
            let mut v = subpixel(xa, sx, k2)?.wrapping_add(0x10) >> 5;
            if flags & 0x100 != 0 {
                v = v.wrapping_add(0x10);
            }
            sv = v;
        } else {
            let mut v = x1.wrapping_sub(x0).wrapping_sub(1) << 5;
            if word(w, fr + 0x80) != 0 {
                let d = subf(place(base, x1, sx)?, place(base, x0, sx)?)?;
                v = v.wrapping_add(trunc(mulf(32.0, d)?));
            }
            sv = v;
        }
        if word(w, tile + 4) != 0 {
            let xa = place(base, x0, sx)?;
            let xb = place(base, x1, sx)?;
            let h = |w: &State, a: u32| h16(w, a) as u32;
            let args: [(u32, u32); 15] = [
                (0x10, word(w, fr + 0x17C)),
                (0x14, xb.to_bits()),
                (0x18, word(w, fr + 0x174)),
                (0x1C, h(w, fr + 0x1A2)),
                (0x20, h(w, fr + 0x1A6)),
                (0x24, sv as u32),
                (0x28, t as u32),
                (0x2C, word(w, fr + 0x15C)),
                (0x30, word(w, fr + 0x158)),
                (0x34, if xflip { 0x2000 } else { 0 }),
                (0x38, u32::from(!yflip)),
                (0x3C, word(w, fr + 0x170)),
                (0x40, word(w, fr + 0x16C)),
                (0x44, flags),
                (0x184, count as u32),
            ];
            for (o, v) in args {
                wr(w, fr + o, v);
            }
            for (o, v) in [(0x138, x0), (0x13C, x1), (0x130, y0), (0x134, y1), (0x150, t), (0x64, if xflip { 0x2000 } else { 0 })] {
                wr(w, fr + o, v as u32);
            }
            wr(w, fr + 0x194, sx.to_bits());
            w.ctx.gpr[RA] = count as u64;
            w.ctx.gpr[S1] = sext(tile);
            let s0 = w.ctx.gpr[S0];
            call_c(w, 0x188, &[(A0, sext(fr + 0x11C)), (A1, s0), (A2, sext(tile)), (A3, sext(xa.to_bits()))], imports::func_8003BAB0);
            k2 = rf(w, K2B);
            n = h16(w, spr + 0xC);
            tw = h16(w, tile);
        }
        count += 1;
        if !xflip {
            x0 = x0.wrapping_add(tw);
        } else {
            x1 = x1.wrapping_sub(tw);
        }
        tile = tile.wrapping_add(8);
        if count >= n {
            return Some(());
        }
        tw = h16(w, tile);
        if tw <= 0 {
            wr(w, fr + 0x150, t as u32);
            return Some(());
        }
    }
}

#[derive(Clone, Debug)]
struct Sheet {
    seed: u64,
    /// `a0 = 0`: the header written over the default at `0x800A4908`.
    null_spr: bool,
    size: (i16, i16),
    fmt: u8,
    siz: u8,
    count: i16,
    default_h: i16,
    /// Tiles: width, height, image (0: none).
    tiles: Vec<(i16, i16, u32)>,
    xy: (i16, i16, u32, u32),
    scale: (f32, f32),
    angle: f32,
    p: (i16, i16),
    flags: u32,
    rgba: [u32; 4],
    last: u32,
    /// The scale threshold written (None: the ROM's) and the two `K2`.
    k: Option<f32>,
    k2: Option<(f32, f32)>,
    clip: [i32; 4],
}

/// The flag bits the function and its callee test.
const SPRITE_BITS: [u32; 18] = [0, 1, 2, 3, 4, 5, 8, 13, 14, 16, 17, 22, 23, 24, 25, 26, 27, 28];

fn scale() -> BoxedStrategy<f32> {
    prop_oneof![
        3 => (1.0f32..2.0, -3i32..3).prop_map(|(m, e)| m * 2f32.powi(e)),
        2 => Just(1.0f32),
        1 => prop_oneof![Just(0.5f32), Just(2.0f32), Just(1.0f32.next_up()), Just(1.0f32.next_down())],
        1 => 0.05f32..20.0,
    ]
    .boxed()
}

fn sheet() -> BoxedStrategy<Sheet> {
    let tile = (prop_oneof![6 => 1i16..48, 1 => -3i16..=0], prop_oneof![2 => Just(0i16), 4 => 1i16..40, 1 => -3i16..0], prop_oneof![1 => Just(0u32), 4 => any::<u32>().prop_map(|v| v | 1)]);
    let flags = (prop::collection::vec(prop::sample::select(SPRITE_BITS.to_vec()), 0..7), any::<u32>(), prop::bool::weighted(0.3)).prop_map(|(bits, noise, noisy)| {
        let base = bits.iter().fold(0u32, |a, b| a | 1 << b);
        (if noisy { base | noise } else { base }) & !(if noisy { 0 } else { 8 })
    });
    (
        (
            any::<u64>(),
            prop::bool::weighted(0.15),
            prop_oneof![4 => (1i16..160, 1i16..120), 1 => (-5i16..5, -5i16..5), 1 => (9000i16..9100, 1i16..60)],
            prop_oneof![Just(2u8), any::<u8>()],
            prop_oneof![Just(0u8), Just(1u8), any::<u8>()],
            prop_oneof![4 => 1i16..9, 1 => -2i16..=0, 1 => Just(20i16)],
            prop_oneof![1i16..40, Just(0i16), -3i16..0],
            prop::collection::vec(tile, 9),
        ),
        (
            (prop_oneof![-60i16..400, any::<i16>()], prop_oneof![-60i16..300, any::<i16>()], any::<u32>(), any::<u32>()),
            (scale(), scale()),
            -720.0f32..720.0,
            (any::<i16>(), any::<i16>()),
            flags,
            prop::array::uniform4(any::<u32>()),
            any::<u32>(),
            prop::option::weighted(0.2, prop_oneof![-1.0f32..0.0, Just(0.0f32), 0.0f32..3.0]),
            prop::option::weighted(0.3, (0.0f32..1.0, 0.0f32..1.0)),
            prop_oneof![3 => Just([320i32, 240, 0, 0]), 1 => (100i32..400, 80i32..300, -10i32..60, -10i32..60).prop_map(|(a, b, c, d)| [a, b, c, d])],
        ),
    )
        .prop_map(|((seed, null_spr, size, fmt, siz, count, default_h, tiles), (xy, scale, angle, p, flags, rgba, last, k, k2, clip))| Sheet {
            seed,
            null_spr,
            size,
            fmt,
            siz,
            count,
            default_h,
            tiles,
            xy,
            scale,
            angle,
            p,
            flags,
            rgba,
            last,
            k,
            k2,
            clip,
        })
        .boxed()
}

fn sheet_state(sh: &Sheet) -> State {
    let mut s = state(sh.seed);
    s.randomise_memory(sh.seed ^ 0xD4F4, SPR, 0x200);
    s.randomise_memory(sh.seed ^ 0xD4F5, LIST2, 0x4000);
    // The frame words a first tile that fits its row reads uninitialised
    // (`Y0`, `Y1`): finite here, or the callee would take NaN operands.
    let fr = SP_AT - 0x188;
    wf(&mut s, fr + 0x17C, f32::from(sh.seed as u16) * 0.01);
    wf(&mut s, fr + 0x174, f32::from((sh.seed >> 16) as u16) * 0.01);
    let spr = if sh.null_spr { SPR_DEFAULT } else { SPR };
    wh(&mut s, spr, sh.size.0 as u16);
    wh(&mut s, spr + 2, sh.size.1 as u16);
    s.rdram.mem().write_u8(spr + 4, sh.fmt);
    s.rdram.mem().write_u8(spr + 5, sh.siz);
    wh(&mut s, spr + 0xC, sh.count as u16);
    wh(&mut s, spr + 0xE, sh.default_h as u16);
    wr(&mut s, spr + 0x10, SHEET_TILES);
    for (i, &(tw, th, img)) in sh.tiles.iter().enumerate() {
        let t = SHEET_TILES + 8 * i as u32;
        wh(&mut s, t, tw as u16);
        wh(&mut s, t + 2, th as u16);
        wr(&mut s, t + 4, img);
    }
    // The list after a small random offset; the last flags equal to the
    // flags (with bit 5 as the scale makes it) a fraction of the time.
    wr(&mut s, DL_HEAD, LIST2 + 8 * (sh.seed as u32 >> 3 & 0x3F));
    let unscaled = sh.scale.0 == 1.0 && sh.scale.1 == 1.0;
    let same = if unscaled { sh.flags | 0x20 } else { sh.flags & !0x20 };
    wr(&mut s, LAST_FLAGS, if sh.last & 7 == 0 { same } else if sh.last & 7 == 1 { same ^ 1 << (sh.last >> 3 & 31) } else { sh.last });
    wr(&mut s, PRIM_DEPTH, sh.rgba[0] ^ sh.rgba[3]);
    if let Some(k) = sh.k {
        wf(&mut s, KS, k);
    }
    if let Some((a, b)) = sh.k2 {
        wf(&mut s, K2A, a);
        wf(&mut s, K2B, b);
    }
    for (k, v) in sh.clip.iter().enumerate() {
        wr(&mut s, CLIP + 4 * k as u32, *v as u32);
    }
    wh(&mut s, SCREEN, 320);
    wh(&mut s, SCREEN + 2, 240);
    wr(&mut s, LAST_IMAGE, if sh.seed & 1 == 0 { sh.tiles[0].2 } else { 0 });
    s.ctx.gpr[A0] = if sh.null_spr { 0 } else { sext(SPR) };
    s.ctx.gpr[A1] = sext(sh.xy.2 & 0xFFFF_0000 | u32::from(sh.xy.0 as u16));
    s.ctx.gpr[A2] = sext(sh.xy.3 & 0xFFFF_0000 | u32::from(sh.xy.1 as u16));
    s.ctx.gpr[A3] = sext(sh.scale.0.to_bits());
    wf(&mut s, SP_AT + 0x10, sh.scale.1);
    wf(&mut s, SP_AT + 0x14, sh.angle);
    let noise = sh.seed as u32;
    wr(&mut s, SP_AT + 0x18, noise & 0xFFFF_0000 | u32::from(sh.p.0 as u16));
    wr(&mut s, SP_AT + 0x1C, noise << 16 | u32::from(sh.p.1 as u16));
    wr(&mut s, SP_AT + 0x20, sh.flags);
    for (k, v) in sh.rgba.iter().enumerate() {
        wr(&mut s, SP_AT + 0x24 + 4 * k as u32, *v);
    }
    s
}

fn sheet_case(sh: &Sheet) -> Result<(), TestCaseError> {
    let s = sheet_state(sh);
    let want = sprite_model(&s);
    prop_assume!(want.is_some());
    let after = run("func_8003D4F4", render::func_8003D4F4, &s)?;
    same_memory(&after, &want.unwrap())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(768))]

    /// Sprites of up to nine tiles (widths, heights and images of every
    /// kind, the default sprite too), every flag bit tested (with noise),
    /// the last flags equal, one bit off or random, scales around 1 and
    /// over a few binades, thresholds written, clip boxes.
    #[test]
    fn func_8003D4F4(sh in sheet()) {
        sheet_case(&sh)?;
    }
}

/// A plain sheet for the pinned cases: tiles of the given widths with
/// images, one row high, at `(x, 0)`, scale `(sx, 1)`, no other flags.
fn plain_sheet(widths: &[i16], w: i16, x: i16, sx: f32, flags: u32) -> Sheet {
    let mut tiles: Vec<(i16, i16, u32)> = widths.iter().map(|&tw| (tw, 0, 0x8040_0001)).collect();
    tiles.resize(9, (0, 0, 0));
    Sheet {
        seed: 0xD4F4,
        null_spr: false,
        size: (w, 16),
        fmt: 0,
        siz: 2,
        count: widths.len() as i16,
        default_h: 16,
        tiles,
        xy: (x, 0, 0, 0),
        scale: (sx, 1.0),
        angle: 0.0,
        p: (0, 0),
        flags,
        rgba: [1, 2, 3, 4],
        last: 2,
        k: None,
        k2: None,
        clip: [320, 240, -400, -400],
    }
}

/// `base + f32(i) * k` unfused and fused (the exact sum rounded once).
fn placed(base: f32, i: i32, k: f32) -> (f32, f32) {
    (base + i as f32 * k, (f64::from(base) + f64::from(i) * f64::from(k)) as f32)
}

/// Fused multiply-adds of the column placement, by construction and
/// search:
/// - no flip, second tile at `x0 = 10`, `x = -n`: `sx` with `fl(10 sx) =
///   n + 0.25` and the exact product below it, so the unfused `X0` is
///   exactly 0.25 and the fused one just under it (`trunc(4 X0)` differs in
///   the rectangle; with `K2 = 0.75` written, `trunc(X0 + K2)` differs in
///   `s`);
/// - right to left with a fixed `dsdx` (bit 24), the tile at `x0 = 24`,
///   `x1 = 37`: `x`, `sx` searched until `trunc(32 (X1 - X0))` differs with
///   `X0` fused, and with `X1` fused.
#[test]
fn func_8003D4F4_fused() {
    // No flip: cancellation onto a quarter (`x = -n`, `fl(10 sx) = n + 0.25`
    // with the exact product below it).
    let mut found = 0;
    for n in 20..300 {
        let c = (n as f32 + 0.25) / 10.0;
        for d in -4i32..=4 {
            let sx = f32::from_bits(c.to_bits().wrapping_add(d as u32));
            let (u, f) = placed(-(n as f32), 10, sx);
            if u != 0.25 || !(f < 0.25) || found >= 8 {
                continue;
            }
            let mut sh = plain_sheet(&[10, 13], 23, -n as i16, sx, 0);
            sh.k2 = Some((0.75, 0.75));
            sheet_case(&sh).unwrap_or_else(|e| panic!("sx {sx}: {e}"));
            found += 1;
        }
    }
    assert!(found >= 8, "{found}");
    // Right to left, fixed dsdx: both products.
    let mut rng = difftest::Rng::new(0xD4F4);
    let (mut by_x0, mut by_x1) = (0, 0);
    for _ in 0..2_000_000 {
        if by_x0 >= 6 && by_x1 >= 6 {
            break;
        }
        let x = (rng.next_u32() % 400) as i32 - 200;
        let sx = 0.5 + (rng.next_u32() >> 8) as f32 / (1u32 << 24) as f32 * 3.5;
        let s = |x0: (f32, f32), x1: (f32, f32), fx0: bool, fx1: bool| {
            let a = if fx0 { x0.1 } else { x0.0 };
            let b = if fx1 { x1.1 } else { x1.0 };
            trunc(32.0 * (b - a))
        };
        let (p0, p1) = (placed(x as f32, 24, sx), placed(x as f32, 37, sx));
        let plain = s(p0, p1, false, false);
        let hit0 = s(p0, p1, true, false) != plain && by_x0 < 6;
        let hit1 = s(p0, p1, false, true) != plain && by_x1 < 6;
        if hit0 || hit1 {
            let sh = plain_sheet(&[13], 37, x as i16, sx, 1 << 24 | 0x2000);
            sheet_case(&sh).unwrap_or_else(|e| panic!("x {x} sx {sx}: {e}"));
            by_x0 += usize::from(hit0);
            by_x1 += usize::from(hit1);
        }
    }
    assert!(by_x0 >= 6 && by_x1 >= 6, "{by_x0} {by_x1}");
}

/// The render mode step for every combination of the six bits it reads,
/// in the flags and in the last flags (4096 pairs, one small tile each).
#[test]
fn func_8003D4F4_modes() {
    let bits = [0u32, 1, 2, 4, 5, 8];
    let spread = |k: u32| bits.iter().enumerate().fold(0u32, |a, (i, b)| a | (k >> i & 1) << b);
    for f in 0..64u32 {
        for l in 0..64u32 {
            let mut sh = plain_sheet(&[8], 8, 10, 2.0, spread(f));
            sh.last = 2;
            let mut s = sheet_state(&sh);
            wr(&mut s, LAST_FLAGS, spread(l));
            let want = sprite_model(&s).unwrap();
            let after = compare("func_8003D4F4", render::func_8003D4F4, &s).unwrap_or_else(|d| panic!("{f:#x} {l:#x}: {d}"));
            assert!(after.rdram.as_words() == want.rdram.as_words(), "{f:#x} {l:#x}");
        }
    }
}

/// Ties and edges: the scale threshold written equal to `sx` and to `sy`;
/// a first tile that fits its row (right to left, width 9000: the
/// uninitialised `t`, `Y0`, `Y1`); rows up and down ending on `y0 = 0`,
/// `y1 = h` exactly and one past; both palette sizes.
#[test]
fn func_8003D4F4_cases() {
    let mut cases = Vec::new();
    for (sx, sy) in [(0.5f32, 0.75f32), (0.75, 0.5), (1.0, 1.0)] {
        for tie in [sx, sy, sx.next_down(), sy.next_up()] {
            let mut sh = plain_sheet(&[8], 8, 10, sx, 0);
            sh.scale.1 = sy;
            sh.k = Some(tie);
            cases.push(sh);
        }
    }
    for flags in [0x2000u32, 0x6000, 0x2000 | 1 << 24, 0x2000 | 1 << 25 | 0x100] {
        let mut sh = plain_sheet(&[13, 7, 9000], 9000, 4, 1.5, flags);
        sh.size.1 = 16;
        cases.push(sh);
    }
    for flags in [0u32, 0x4000, 0x4000 | 0x100, 0x4000 | 1 << 27, 0x2000 | 0x4000] {
        for (h, th) in [(32i16, 16i16), (33, 16), (31, 16), (16, 16), (48, 0)] {
            let mut sh = plain_sheet(&[8, 8, 8, 8, 8, 8], 16, 10, 1.25, flags);
            sh.size.1 = h;
            for t in sh.tiles.iter_mut().take(6) {
                t.1 = th;
            }
            cases.push(sh);
        }
    }
    for siz in [0u8, 1, 0x80] {
        let mut sh = plain_sheet(&[8], 8, 10, 1.0, 0);
        (sh.fmt, sh.siz) = (2, siz);
        cases.push(sh);
    }
    for (i, sh) in cases.iter().enumerate() {
        sheet_case(sh).unwrap_or_else(|e| panic!("{i}: {e}"));
    }
}

/// The rounding of `D = trunc(1024 / sy + 0.5)` in the bottom-up texture
/// row: `sy`, `y` searched (centred, so `Y0` has a fraction) until `t`
/// differs from the one with `trunc(1024 / sy)`.
#[test]
fn func_8003D4F4_row_rounding() {
    let mut rng = difftest::Rng::new(0x8003_D4F4);
    let k2 = rom_f(K2A);
    let mut found = 0;
    for _ in 0..2_000_000 {
        if found >= 6 {
            break;
        }
        let y = (rng.next_u32() % 300) as i32 - 50;
        let sy = 0.3 + (rng.next_u32() >> 8) as f32 / (1u32 << 24) as f32 * 2.7;
        let (h, th) = (37i32, 37i32);
        let cy = (h as f32 * 0.5) * sy;
        let y0 = (y as f32 - cy) + (h - th) as f32 * sy;
        let r = trunc(y0 + k2) as f32 - y0;
        let q = 1024.0 / sy;
        let t = |d: i32| (trunc(d as f32 * r).wrapping_add(16)) >> 5;
        if t(trunc(q + 0.5)) == t(trunc(q)) {
            continue;
        }
        let mut sh = plain_sheet(&[8], 8, 10, 1.5, 0x4000 | 1 << 17);
        (sh.size.1, sh.default_h, sh.xy.1, sh.scale.1, sh.k2) = (h as i16, th as i16, y as i16, sy, Some((k2, k2)));
        sheet_case(&sh).unwrap_or_else(|e| panic!("y {y} sy {sy}: {e}"));
        found += 1;
    }
    assert!(found >= 6, "{found}");
}
