//! A model drawn, from a kept display list or part by part (func_800374C4,
//! game::render). Recompiled C vs
//! Rust with the callees as C. The models replay the callees' C on a copy
//! of the state in the same order with the same arguments (and the s registers
//! the port holds), adding the functions' own loads and stores; whole RDRAM
//! (and the registers `compare` checks) is compared.

// Tests are named after the functions (func_800374C4), capitals included.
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

// ---- a model's parts (func_80036F98's scenes) ----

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

fn copy13(w: &mut State, from: u32, to: u32) {
    for k in 0..13 {
        let v = word(w, from + 4 * k);
        wr(w, to + 4 * k, v);
    }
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

// ---- func_800374C4: a model drawn ----

/// Matrices in use, stale, and to be sent (words).
const MATRICES: u32 = 0x800A_3FE8;
const STALE: u32 = 0x800A_3FF4;
const UNSENT: u32 = 0x800A_3FF8;
const RELATIVE: u32 = 0x800A_3FEC;
const RELATIVE_TO: u32 = 0x800A_3FDC;
/// Drawn from kept lists; boxes tested.
const KEPT: u32 = 0x800A_3D3C;
const BOXES: u32 = 0x800A_3D64;
const MATRIX_PTRS: [u32; 2] = [0x8011_34D0, 0x8011_34D4];
const VIEW: u32 = 0x8011_2E20;
const CULL: u32 = 0x8011_2E60;
/// The last texture's offsets.
const OFFSETS: u32 = 0x8011_2E1C;
const OUT_LIST: u32 = 0x8035_0000;
const OWNERS: u32 = 0x8031_D000;
const DRAW_FRAME: u32 = 0xD0;

#[derive(Clone, Copy, Default, Debug, PartialEq)]
struct Drawn {
    kept: u32,
    made: u32,
    vis: u32,
    culled: u32,
    parts: u32,
    mode: u32,
    lookat: u32,
    /// Texture sent, kept, off.
    tex: [u32; 3],
    /// Vertices with the model's matrix, with another one.
    vertices: [u32; 2],
}

/// `s0`..`s7`, `fp` as the port holds them.
fn held(w: &mut State, h: &[u64; 9]) {
    for (r, v) in [S0, S1, S2, S3, S4, S5, S6, S7, FP].into_iter().zip(h) {
        w.ctx.gpr[r] = *v;
    }
}

fn draw_model(s: &State) -> (State, Drawn) {
    let fr = SP_AT - DRAW_FRAME;
    let mut w = s.clone();
    let mut seen = Drawn::default();
    let model = s.ctx.gpr[A0] as u32;
    saves(&mut w, s, DRAW_FRAME, &[(0x18, S0), (0x1C, S1), (0x20, S2), (0x24, S3), (0x28, S4), (0x2C, S5), (0x30, S6), (0x34, S7), (0x38, FP), (0x3C, RA), (0xD0, A0)]);
    let mut h = [S0, S1, S2, S3, S4, S5, S6, S7, FP].map(|r| s.ctx.gpr[r]);
    let call = |w: &mut State, h: &[u64; 9], args: &[(usize, u64)], f: RecompFn| -> u64 {
        held(w, h);
        call_c(w, DRAW_FRAME, args, f);
        w.ctx.gpr[V0]
    };
    h[0] = sext(MATRICES);
    if word(&w, MATRICES) != 0 && word(&w, STALE) != 0 {
        call(&mut w, &h, &[], imports::func_800349C4);
    }
    h[1] = sext(KEPT);
    let kept = word(&w, KEPT) != 0;
    seen.vis = 2;
    if !kept {
        for (k, a) in MATRIX_PTRS.into_iter().enumerate() {
            let v = word(&w, a);
            wr(&mut w, model + 0x34 + 4 * k as u32, v);
        }
        if word(&w, BOXES) != 0 {
            seen.vis = call(&mut w, &h, &[(A0, sext(model + 0x1C)), (A1, 1)], imports::func_80036A1C) as u32;
        }
    }
    wh(&mut w, fr + 0xBE, seen.vis as u16);
    if seen.vis == 0 {
        return (w, seen);
    }
    if word(&w, MATRICES) != 0 && word(&w, UNSENT) != 0 {
        call(&mut w, &h, &[], imports::func_80034DA8);
    }
    if kept {
        seen.kept = 1;
        let second = word(&w, SECOND) != 0;
        let (bit, slot, list) = if second { (0x40, 0x20, 0x38) } else { (0x20, 0x1C, 0x34) };
        if word(&w, model + 0x10) & bit == 0 {
            seen.made = 1;
            call(&mut w, &h, &[(A0, sext(model))], imports::func_80036F98);
            let f = word(&w, model + 0x10);
            wr(&mut w, model + 0x10, f | bit);
        }
        if word(&w, model + 0x10) & 0x80 != 0 {
            seen.lookat = 1;
            let la = 0x8011_2C98u32.wrapping_add(word(&w, model + slot) << 5);
            call(&mut w, &h, &[(A0, sext(la))], imports::func_800366DC);
        }
        let dl = word(&w, model + list);
        append(&mut w, [0xDE00_0000, dl]);
        return (w, seen);
    }
    (h[1], h[3], h[4], h[5]) = (sext(DL2_HEAD), sext(fr + 0x84), sext(TEX), sext(OFFSETS + 2));
    let mut i = 0;
    while (i as i32) < word(&w, model + 0x14) as i32 {
        let e = word(&w, word(&w, model + 0x18) + 4 * i);
        (h[2], h[7], h[8]) = (sext(e), u64::from(i), u64::from(4 * i));
        i += 1;
        if seen.vis != 2 && call(&mut w, &h, &[(A0, sext(e + 8)), (A1, 0)], imports::func_80036A1C) == 0 {
            seen.culled += 1;
            continue;
        }
        seen.parts += 1;
        part_model(&mut w, &mut h, e, &mut seen);
    }
    (w, seen)
}

fn part_model(w: &mut State, h: &mut [u64; 9], e: u32, seen: &mut Drawn) {
    let fr = SP_AT - DRAW_FRAME;
    let call = |w: &mut State, h: &[u64; 9], args: &[(usize, u64)], f: RecompFn| -> u64 {
        held(w, h);
        call_c(w, DRAW_FRAME, args, f);
        w.ctx.gpr[V0]
    };
    append(w, [0xE700_0000, 0]);
    let dl = word(w, e + 0x30);
    h[6] = sext(dl);
    let mat = word(w, e);
    let mut g = word(w, GEOM);
    if mat != 0 {
        let f = word(w, mat);
        for (bit, mask) in GEOM_BITS {
            g = if f >> bit & 1 != 0 { g | mask } else { g & !mask };
        }
    }
    h[0] = sext(g);
    let g = call(w, h, &[(A0, sext(g))], imports::func_800358A0);
    h[0] = g;
    if g != sext(word(w, GEOM)) {
        seen.mode += 1;
        const MASK: u64 = 0x2F_0605;
        append(w, [0xD9FF_FFFF, (g & MASK) as u32]);
        append(w, [0xD900_0000 | (!(!g & MASK) & 0xFF_FFFF) as u32, 0]);
    }
    if g & 0xC_0000 != 0 {
        seen.lookat += 1;
        call(w, h, &[], imports::func_80034DA8);
        let la = call(w, h, &[], imports::func_80033DD0);
        call(w, h, &[(A0, la)], imports::func_800366DC);
    }
    wr(w, GEOM, g as u32);
    let mat = word(w, e);
    let src = if mat != 0 && word(w, mat + 0xC) != 0 { word(w, mat + 0xC) } else { DEFAULT_MAT };
    copy13(w, src, fr + 0x84);
    call(w, h, &[(A0, sext(fr + 0x84)), (A1, sext(mat))], imports::func_8003594C);
    call(w, h, &[(A0, sext(fr + 0x84)), (A1, 0)], imports::func_80035BF0);
    copy13(w, fr + 0x84, SENT);
    let t = if mat != 0 { word(w, mat + 8) } else { 0 };
    if word(w, SETTINGS) & 0x10 != 0 || t == 0 {
        seen.tex[2] += 1;
        wr(w, TEX, u32::MAX);
        wr(w, OFFSETS, 0);
        append(w, [0xD700_0000, 0]);
    } else {
        let at = word(w, mat + 4);
        // QUIRK: the second offset has only to be 0.
        let same = word(w, TEX) == t && word(w, mat) & 0x4000 == 0 && half(w, OFFSETS) == (at >> 16) as u16 && at & 0xFFFF == 0;
        wr(w, TEX, t);
        wr(w, OFFSETS, at);
        append(w, [0xE700_0000, 0]);
        seen.tex[usize::from(same)] += 1;
        if !same {
            let short = |v: u32| v as u16 as i16 as i64 as u64;
            call(w, h, &[(A0, sext(t)), (A1, short(at >> 16)), (A2, short(at))], imports::func_80036314);
        }
    }
    if dl == 0 {
        return;
    }
    let n = half(w, e + 0x3E);
    if n != 0 {
        let c = word(w, e + 0x28);
        seen.vertices[usize::from(c != 0)] += 1;
        call(w, h, &[(A0, sext(c))], if c == 0 { imports::func_80034E20 } else { imports::func_8003527C });
        let v = word(w, e + 0x34);
        let n = u32::from(n);
        append(w, [0x0100_0000 | (n & 0xFF) << 12 | (n & 0x7F) << 1, v]);
        call(w, h, &[(A0, sext(n))], imports::func_800352E4);
    }
    append(w, [0xDE00_0000, dl]);
}

/// What the drawing adds to a [`Scene`].
#[derive(Clone, Debug)]
struct Draw {
    kept: u32,
    boxes: u32,
    matrices: [u32; 4],
    /// Box centres and half sizes: the model's, then the parts'.
    cubes: Vec<([f32; 3], f32)>,
    view: [f32; 16],
    cull: [f32; 16],
    from: [f32; 3],
    /// The materials' offsets, and the last ones sent.
    offsets: Vec<(u16, u16)>,
    /// Per part: vertices, and whose matrix.
    vertices: Vec<(u16, bool)>,
    /// The model's flags and `LookAt` slots.
    flags: u32,
    slots: [u32; 2],
}

fn draw() -> BoxedStrategy<Draw> {
    let flag = || prop_oneof![1 => Just(0u32), 1 => Just(1u32), 1 => any::<u32>()];
    let matrix = || {
        (prop::array::uniform3(0.2f32..2.0), prop::array::uniform12(-0.1f32..0.1), 20.0f32..100.0).prop_map(|(d, o, w)| {
            let mut m = [0.0; 16];
            let mut o = o.into_iter();
            for (k, x) in m.iter_mut().enumerate() {
                *x = if k == 15 { w } else if k % 5 == 0 { d[k / 5] } else { o.next().unwrap() };
            }
            m
        })
    };
    let half = || prop_oneof![5 => Just(0u16), 1 => Just(5u16), 1 => any::<u16>()];
    (
        (prop_oneof![3 => Just(0u32), 1 => any::<u32>()], flag(), prop::array::uniform4(flag())),
        prop::collection::vec((prop::array::uniform3(-80.0f32..80.0), prop_oneof![4 => 0.0f32..60.0, 1 => Just(-1.0f32)]), 6),
        (matrix(), matrix(), prop::array::uniform3(small())),
        prop::collection::vec((half(), half()), 4),
        prop::collection::vec((prop_oneof![1 => Just(0u16), 2 => 1u16..64, 1 => any::<u16>()], any::<bool>()), 5),
        (any::<u32>(), prop::array::uniform2(0u32..10)),
    )
        .prop_map(|((kept, boxes, matrices), cubes, (view, cull, from), offsets, vertices, (flags, slots))| Draw { kept, boxes, matrices, cubes, view, cull, from, offsets, vertices, flags, slots })
        .boxed()
}

fn draw_state(seed: u64, sc: &Scene, d: &Draw) -> State {
    let mut s = parts_state(seed, &Scene { depth: sc.depth + 1, ..sc.clone() });
    if seed & 1 != 0 {
        // A non-canonical `ra`: the frame's `sw`/`lw` gives back the
        // sign-extended low word.
        s.ctx.gpr[RA] ^= 0x5A5A_0000_0000_0000;
    }
    s.randomise_memory(seed ^ 0x74C4, OUT_LIST, 0x2000);
    s.randomise_memory(seed ^ 0x74C5, OWNERS, 0x200);
    // The matrix below the top as well (the vertices').
    for (k, x) in sc.top.iter().enumerate() {
        wf(&mut s, MTX43_STACK + 48 * sc.depth + 4 * k as u32, x * 0.5 + 1.0);
    }
    wr(&mut s, DL2_HEAD, OUT_LIST);
    wr(&mut s, KEPT, d.kept);
    wr(&mut s, BOXES, d.boxes);
    for (a, v) in [MATRICES, STALE, UNSENT, RELATIVE].into_iter().zip(d.matrices) {
        wr(&mut s, a, v);
    }
    for (a, m) in [(VIEW, &d.view), (CULL, &d.cull)] {
        for (k, &x) in m.iter().enumerate() {
            wf(&mut s, a + 4 * k as u32, x);
        }
    }
    for (k, &x) in d.from.iter().enumerate() {
        wf(&mut s, RELATIVE_TO + 4 * k as u32, x);
    }
    for (j, &(a, b)) in d.offsets.iter().enumerate() {
        let to = if j < 3 { MATS + 0x100 * j as u32 + 4 } else { OFFSETS };
        wh(&mut s, to, a);
        wh(&mut s, to + 2, b);
    }
    wr(&mut s, MODEL + 0x10, d.flags);
    // Textures on more often than not.
    if d.flags & 3 != 0 {
        wr(&mut s, SETTINGS, sc.settings & !0x10);
    }
    if d.kept != 0 {
        wr(&mut s, MODEL + 0x1C, d.slots[0]);
        wr(&mut s, MODEL + 0x20, d.slots[1]);
    }
    let boxes = (d.kept == 0).then_some(MODEL + 0x1C).into_iter().map(|a| (a, 0)).chain((0..5).map(|i| (PARTS + 0x40 * i + 8, i as usize + 1)));
    for (a, i) in boxes {
        let (c, r) = d.cubes[i];
        for k in 0..3 {
            wf(&mut s, a + 4 * k, c[k as usize] - r);
            wf(&mut s, a + 0xC + 4 * k, c[k as usize] + r);
        }
    }
    for (i, &(n, other)) in d.vertices.iter().enumerate() {
        let e = PARTS + 0x40 * i as u32;
        wr(&mut s, e + 0x28, if other { OWNERS + 0x40 * i as u32 } else { 0 });
        wh(&mut s, e + 0x3E, n);
    }
    s
}

fn draw_check(seed: u64, sc: &Scene, d: &Draw) -> Result<Drawn, TestCaseError> {
    let s = draw_state(seed, sc, d);
    let (want, seen) = draw_model(&s);
    let after = run("func_800374C4", render::func_800374C4, &s)?;
    same_memory(&after, &want)?;
    Ok(seen)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(768))]

    /// The scenes of the kept lists, drawn from them or afresh; boxes in,
    /// across and out of view, or inside out; matrices stale, unsent or not
    /// in use; textures and offsets the last ones or not.
    #[test]
    fn func_800374C4(seed: u64, sc in scene(), d in draw()) {
        draw_check(seed, &sc, &d)?;
    }
}

/// Each path often enough (a check of the strategies' reach).
#[test]
fn func_800374C4_paths() {
    let mut runner = proptest::test_runner::TestRunner::deterministic();
    let mut sum = [0u32; 14];
    for _ in 0..400 {
        let (sc, d) = (scene().new_tree(&mut runner).unwrap().current(), draw().new_tree(&mut runner).unwrap().current());
        let x = draw_check(runner.rng().next_u64(), &sc, &d).unwrap();
        let v = [x.kept, x.made, u32::from(x.vis == 0), u32::from(x.vis == 1), u32::from(x.vis == 2), x.culled, x.parts, x.mode, x.lookat, x.tex[0], x.tex[1], x.tex[2], x.vertices[0], x.vertices[1]];
        for (a, b) in sum.iter_mut().zip(v) {
            *a += b;
        }
    }
    assert!(sum.iter().all(|&c| c >= 10), "{sum:?}");
}

/// The texture kept: the last one with the first offset the same and the
/// second 0, whatever the last second one was.
#[test]
fn func_800374C4_offsets() {
    let mut runner = proptest::test_runner::TestRunner::deterministic();
    let mut sc = scene().new_tree(&mut runner).unwrap().current();
    let mut d = draw().new_tree(&mut runner).unwrap().current();
    sc.n = 1;
    sc.parts[0] = (Some(0), 0x8012_3456);
    sc.mats[0] = Mat { flags: 0, st: (0, 0), tex: 1, own_src: true };
    (sc.tex_cache, sc.settings) = (1, 0);
    (d.kept, d.boxes) = (0, 0);
    for (now, last, flags, kept) in [
        ((7, 0), (7, 0), 0, true),
        ((7, 0), (7, 9), 0, true),
        ((7, 9), (7, 9), 0, false),
        ((7, 0), (8, 0), 0, false),
        ((0x8007, 0), (0x8007, 1), 0, true),
        ((7, 0), (7, 0), 0x4000, false),
    ] {
        sc.mats[0].flags = flags;
        d.offsets[0] = now;
        d.offsets[3] = last;
        assert_eq!(draw_check(1, &sc, &d).unwrap().tex, if kept { [0, 1, 0] } else { [1, 0, 0] }, "{now:?} {last:?}");
    }
}
