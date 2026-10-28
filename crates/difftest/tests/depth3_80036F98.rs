//! Depth 3 at 0x80036F98..0x8003B02C (game::render, spline): a model's
//! parts into a display list and a spline walker's frame as a matrix.
//! Recompiled C vs Rust with the callees as C.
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

fn same_memory(after: &State, want: &State) -> Result<(), TestCaseError> {
    let (a, w) = (after.rdram.as_words(), want.rdram.as_words());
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
