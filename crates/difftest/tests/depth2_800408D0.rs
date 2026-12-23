//! Depth 2 at 0x800408D0..0x800479A4 (game::misc, render, anim): a light
//! slot from a record, a pulsing marker, stretched links and bars between
//! node pairs, fog and light by mode, starting every block's animations,
//! two lights. Recompiled C vs Rust with the callees as C. The models
//! replay the callees' C on a copy of the state in the same order with the
//! same arguments (and the s registers and callee-saved FPRs the port
//! holds at each call), adding the functions' own stores; whole RDRAM is
//! compared.

// Tests are named after the functions (func_800408D0), capitals included.
#![allow(non_snake_case)]

use difftest::rom::baserom;
use difftest::{compare, State};
use game::imports;
use game::recomp::{reg::*, RecompFn};
use game::{anim, misc, render};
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

fn byte(s: &State, a: u32) -> u8 {
    (word(s, a & !3) >> (8 * (3 - (a & 3)))) as u8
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
/// it: the functions and their callees read constants from there.
fn load_data(s: &mut State) {
    let rom = baserom();
    let mut m = s.rdram.mem();
    for va in (0x8009_8000u32..0x800A_E8B0).step_by(4) {
        let o = (va - 0x8000_0400 + 0x1000) as usize;
        m.write_u32(va, u32::from_be_bytes(rom[o..o + 4].try_into().unwrap()));
    }
}

/// A word of the data segment as the ROM image has it.
fn rom_word(va: u32) -> u32 {
    let o = (va - 0x8000_0400 + 0x1000) as usize;
    u32::from_be_bytes(baserom()[o..o + 4].try_into().unwrap())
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

fn wd(s: &mut State, a: u32, v: f64) {
    wr(s, a, (v.to_bits() >> 32) as u32);
    wr(s, a + 4, v.to_bits() as u32);
}

fn rd(s: &State, a: u32) -> f64 {
    f64::from_bits(u64::from(word(s, a)) << 32 | u64::from(word(s, a + 4)))
}

fn v3(s: &State, a: u32) -> [f32; 3] {
    [0, 1, 2].map(|k| rf(s, a + 4 * k))
}

fn put3(s: &mut State, a: u32, v: [f32; 3]) {
    for (k, x) in v.iter().enumerate() {
        wf(s, a + 4 * k as u32, *x);
    }
}

fn bits(x: f32) -> u64 {
    sext(x.to_bits())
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

fn ok(x: f32) -> Option<f32> {
    (!x.is_nan()).then_some(x)
}
fn sub(a: f32, b: f32) -> Option<f32> {
    Some(ok(a)? - ok(b)?)
}
fn neg(a: f32) -> Option<f32> {
    Some(-ok(a)?)
}
fn div(a: f32, b: f32) -> Option<f32> {
    Some(ok(a)? / ok(b)?)
}

/// Finite values in the game's range.
fn fin() -> BoxedStrategy<f32> {
    prop_oneof![
        4 => -100.0f32..100.0,
        2 => -1.0f32..1.0,
        2 => (-4i32..=4).prop_map(|n| n as f32),
        1 => Just(-0.0f32),
        1 => (1u32..0x0080_0000).prop_map(f32::from_bits),
    ]
    .boxed()
}

// ---- func_800467F8: start every block's animations ----

const TABLE: u32 = 0x8011_A508;
const TABLE_END: u32 = 0x8011_A764;
const RESULTS: u32 = 0x8011_A768;
const BLOCKS: u32 = 0x8032_0000;
const OBJS: u32 = 0x8033_0000;
const TARGETS: u32 = 0x8034_0000;
const DATA: u32 = 0x4461_7461;
const ANIM: u32 = 0x416E_696D;

#[derive(Clone, Debug)]
struct Block {
    lead: Vec<u32>,
    data: Option<(i32, Vec<u32>)>,
    anim: Option<Vec<usize>>,
    other: u32,
}

fn block() -> impl Strategy<Value = Block> {
    let word = any::<u32>().prop_filter("not -1", |&w| w != u32::MAX);
    (
        proptest::collection::vec(word.clone(), 0..4),
        prop::option::of((prop_oneof![3 => 0i32..4, 1 => -2i32..0], proptest::collection::vec(word, 4))),
        prop_oneof![3 => proptest::collection::vec(0usize..6, 0..4).prop_map(Some), 1 => Just(None)],
        any::<u32>(),
    )
        .prop_map(|(lead, data, anim, other)| Block { lead, data, anim, other })
}

/// Lays a block out at `at`: the lead words, -1, the optional "Data"
/// chunk, then "Anim" and its 0-terminated object list, or another word.
fn write_block(s: &mut State, at: u32, b: &Block) {
    let mut words = b.lead.clone();
    words.push(u32::MAX);
    if let Some((n, body)) = &b.data {
        words.push(DATA);
        words.push(*n as u32);
        words.extend(&body[..(*n).max(0) as usize]);
    }
    match &b.anim {
        Some(list) => {
            words.push(ANIM);
            words.extend(list.iter().map(|&k| OBJS + 0x200 * k as u32));
            words.push(0);
        }
        None => words.push(if b.other == ANIM { 0 } else { b.other }),
    }
    for (k, &x) in words.iter().enumerate() {
        wr(s, at + 4 * k as u32, x);
    }
}

fn blocks_model(s: &State) -> State {
    let mut w = s.clone();
    saves(&mut w, s, 0x28, &[(0x24, RA), (0x20, S3), (0x1C, S2), (0x18, S1), (0x14, S0)]);
    call_c(&mut w, 0x28, &[], imports::func_80005B80);
    for i in 0..151u32 {
        let p = word(&w, TABLE + 4 * i);
        if p != 0 {
            let held = [(A0, sext(p)), (S0, sext(TABLE + 4 * i)), (S1, u64::from(4 * i)), (S2, sext(RESULTS + 4 * i)), (S3, sext(TABLE_END))];
            let v = call_c(&mut w, 0x28, &held, imports::func_80030964);
            wr(&mut w, RESULTS + 4 * i, v as u32);
        }
    }
    w
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(128))]

    /// A table of mostly null pointers with up to six blocks (the first and
    /// last slots among the places), the results area randomised.
    #[test]
    fn func_800467F8(seed: u64, blocks in proptest::collection::vec((0u32..151, block()), 0..6),
                     ends in (any::<bool>(), any::<bool>()),
                     flags in prop::array::uniform6(prop_oneof![Just(8u32), Just(0x28u32), any::<u32>()]), targets: [bool; 6]) {
        let mut s = state(seed);
        s.randomise_memory(seed ^ 0x67F8, RESULTS, 4 * 151);
        for i in 0..151 {
            wr(&mut s, TABLE + 4 * i, 0);
        }
        let mut blocks = blocks;
        if ends.0 {
            blocks.push((0, Block { lead: vec![], data: None, anim: Some(vec![0]), other: 0 }));
        }
        if ends.1 {
            blocks.push((150, Block { lead: vec![7], data: None, anim: None, other: 0 }));
        }
        for (k, (slot, b)) in blocks.iter().enumerate() {
            let at = BLOCKS + 0x100 * k as u32;
            write_block(&mut s, at, b);
            wr(&mut s, TABLE + 4 * slot, at);
        }
        for k in 0..6u32 {
            let o = OBJS + 0x200 * k;
            wr(&mut s, o + 0x100, flags[k as usize]);
            wr(&mut s, o + 0x124, if targets[k as usize] { TARGETS + 0x20 * k } else { 0 });
        }
        let want = blocks_model(&s);
        let after = run("func_800467F8", anim::func_800467F8, &s)?;
        same_memory(&after, &want)?;
    }
}

// ---- func_80046330 and func_800479A4: fog and lights ----

/// The three triples and the default light, as [`func_80046330`]'s C does
/// them (frame 0x48).
fn default_light(w: &mut State) {
    let fr = SP_AT - 0x48;
    for (off, v) in [(0x30, [225.0f32, 250.0, 247.0]), (0x24, [140.0, -420.0, -300.0]), (0x3C, [88.0, 77.0, 58.0])] {
        call_c(w, 0x48, &[(A0, sext(fr + off)), (A1, bits(v[0])), (A2, bits(v[1])), (A3, bits(v[2]))], imports::func_80015268);
    }
    call_c(w, 0x48, &[(A0, u64::MAX), (A1, sext(fr + 0x3C)), (A2, sext(fr + 0x30)), (A3, sext(fr + 0x24))], imports::func_80086A20);
}

fn mode_model(s: &State) -> State {
    let mut w = s.clone();
    let fr = SP_AT - 0x48;
    saves(&mut w, s, 0x48, &[(0x1C, RA), (0x48, A0)]);
    let mode = s.ctx.gpr[A1] as i64;
    if (9..=0x12).contains(&mode) {
        call_c(&mut w, 0x48, &[(A0, 1)], imports::func_80038DBC);
        wr(&mut w, fr + 0x14, 0xFF);
        wr(&mut w, fr + 0x10, 0xE5);
        call_c(&mut w, 0x48, &[(A0, 0x3E4), (A1, 0x3E8), (A2, 0xC8), (A3, 0xEA)], imports::func_80038DF8);
        default_light(&mut w);
    } else if mode == 0x13 {
        call_c(&mut w, 0x48, &[(A0, 0)], imports::func_80038DBC);
        default_light(&mut w);
    }
    w
}

fn mode() -> BoxedStrategy<u64> {
    prop_oneof![
        6 => (0i64..0x16).prop_map(|m| m as u64),
        1 => (-3i64..0).prop_map(|m| m as u64),
        1 => prop_oneof![Just(0x1_0000_0011u64), Just(0x1_0000_0013), Just(0xFFFF_FFFF_0000_0012), Just(0x8000_0000_0000_0010)],
        1 => any::<u64>(),
    ]
    .boxed()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    /// Every mode around the tested ones, negative and non-canonical
    /// values (the tests are 64-bit), the settings word randomised.
    #[test]
    fn func_80046330(seed: u64, mode in mode(), settings: u32) {
        let mut s = state(seed);
        wr(&mut s, 0x800D_697C, settings);
        s.ctx.gpr[A1] = mode;
        let want = mode_model(&s);
        let after = run("func_80046330", render::func_80046330, &s)?;
        same_memory(&after, &want)?;
    }

    /// Two lights; the light threshold perturbed in some cases.
    #[test]
    fn func_800479A4(seed: u64, threshold in prop::option::of(prop_oneof![Just(120.0f32), Just(120.5), 0.0f32..200.0])) {
        let mut s = state(seed);
        if let Some(t) = threshold {
            wf(&mut s, 0x800A_DD6C, t);
        }
        let mut w = s.clone();
        let fr = SP_AT - 0x40;
        saves(&mut w, &s, 0x40, &[(0x14, RA)]);
        let set = |w: &mut State, off: u32, v: [f32; 3]| {
            call_c(w, 0x40, &[(A0, sext(fr + off)), (A1, bits(v[0])), (A2, bits(v[1])), (A3, bits(v[2]))], imports::func_80015268);
        };
        let light = |w: &mut State, i: u64| {
            call_c(w, 0x40, &[(A0, i), (A1, sext(fr + 0x34)), (A2, sext(fr + 0x28)), (A3, sext(fr + 0x1C))], imports::func_80086A20);
        };
        set(&mut w, 0x34, [255.0; 3]);
        set(&mut w, 0x28, [255.0; 3]);
        set(&mut w, 0x1C, [0.0, 120.0, 0.0]);
        light(&mut w, 0);
        set(&mut w, 0x34, [0.0; 3]);
        set(&mut w, 0x28, [128.0; 3]);
        light(&mut w, 1);
        let after = run("func_800479A4", render::func_800479A4, &s)?;
        same_memory(&after, &w)?;
    }
}

// ---- func_800408D0: a light slot from a record ----

const OBJ: u32 = 0x8030_0000;
const REC: u32 = 0x8030_1000;
const FRAME_TIME: u32 = 0x8012_0BF0;

/// The statement, reading and writing `w` in the function's order.
fn slot_model(s: &State) -> Option<State> {
    let mut w = s.clone();
    let fr = SP_AT - 0x20;
    saves(&mut w, s, 0x20, &[(0x18, S0), (0x1C, RA), (0x24, A1)]);
    let (o, r) = (s.ctx.gpr[A0] as u32, s.ctx.gpr[A2] as u32);
    let copy = |w: &mut State| {
        for k in 0..13 {
            let v = word(w, o + 0x364 + 4 * k);
            wr(w, o + 0x330 + 4 * k, v);
        }
    };
    let flags = if s.ctx.gpr[A2] == 0 { 0 } else { half(&w, r + 0xA) };
    if flags == 0 {
        copy(&mut w);
    } else {
        let slot = if flags & 0x10 != 0 { o + 0x364 } else { o + 0x330 };
        for (k, dst) in [4, 8, 0xC, 0x1C, 0x20, 0x24].into_iter().enumerate() {
            let b = byte(&w, r + 0xC + k as u32);
            wf(&mut w, slot + dst, f32::from(b));
        }
        for (src, dst) in [(0x14, 0x10), (0x18, 0x14), (0x1C, 0x18), (0x20, 0x28), (0x24, 0x2C), (0x28, 0x30)] {
            let v = word(&w, r + src);
            wr(&mut w, slot + dst, v);
        }
        wr(&mut w, fr + 0x28, r);
        let held = [(S0, sext(o))];
        if v3(&w, slot + 0x28).iter().any(|x| x.is_nan()) {
            return None;
        }
        call_c(&mut w, 0x20, &[held[0], (A0, sext(slot + 0x28))], imports::func_800154D0);
        if half(&w, r + 0xA) & 4 == 0 {
            let f = word(&w, slot) & !8;
            wr(&mut w, slot, f);
            wr(&mut w, fr + 0x28, r);
            if v3(&w, slot + 0x10).iter().any(|x| x.is_nan()) {
                return None;
            }
            call_c(&mut w, 0x20, &[held[0], (A0, sext(slot + 0x10))], imports::func_800154D0);
        } else {
            let f = word(&w, slot) | 8;
            wr(&mut w, slot, f);
        }
        let f = if half(&w, r + 0xA) & 8 == 0 { word(&w, slot) & !4 } else { word(&w, slot) | 4 };
        wr(&mut w, slot, f);
        if flags & 0x10 != 0 {
            copy(&mut w);
        }
    }
    let x = (word(&w, o + 0x2E4) & !0xC) | word(&w, o + 0x330) | 3;
    wr(&mut w, o + 0x2E4, x);
    let dt = rd(&w, FRAME_TIME);
    if dt.is_nan() {
        return None;
    }
    wf(&mut w, o + 0x398, (dt / 0.5 + 1.0) as f32);
    Some(w)
}

#[derive(Clone, Debug)]
struct SlotCase {
    seed: u64,
    flags: u16,
    colours: [u8; 6],
    v: [f32; 3],
    d: [f32; 3],
    /// 0: a separate record; 1: none; 2: overlapping the slot being written.
    place: u8,
    dt: f64,
}

fn slot_case(c: &SlotCase) -> Result<(), TestCaseError> {
    let mut s = state(c.seed);
    s.randomise_memory(c.seed ^ 0x08D0, OBJ, 0x400);
    s.randomise_memory(c.seed ^ 0x08D1, REC, 0x40);
    wd(&mut s, FRAME_TIME, c.dt);
    let r = match c.place {
        0 => REC,
        1 => 0,
        _ if c.flags & 0x10 != 0 => OBJ + 0x35C,
        _ => OBJ + 0x328,
    };
    if r != 0 {
        for (k, b) in c.colours.iter().enumerate() {
            s.rdram.mem().write_u8(r + 0xC + k as u32, *b);
        }
        put3(&mut s, r + 0x14, c.v);
        put3(&mut s, r + 0x20, c.d);
        wh(&mut s, r + 0xA, c.flags);
    }
    // The second slot's vectors, copied on the null and zero-flag paths.
    s.ctx.gpr[A0] = sext(OBJ);
    s.ctx.gpr[A2] = sext(r);
    let want = slot_model(&s);
    prop_assume!(want.is_some());
    let after = run("func_800408D0", misc::func_800408D0, &s)?;
    same_memory(&after, &want.unwrap())?;
    Ok(())
}

fn slot_strategy() -> BoxedStrategy<SlotCase> {
    let flags = prop_oneof![
        1 => Just(0u16),
        4 => (0u16..0x20).prop_map(|f| f | 1),
        2 => any::<u16>(),
        1 => (0u16..0x20).prop_map(|f| f | 0x8000),
    ];
    let dt = prop_oneof![
        4 => 0.0f64..0.1,
        1 => -1.0e3f64..1.0e3,
        1 => any::<u64>().prop_map(f64::from_bits).prop_filter("not NaN", |x| !x.is_nan()),
        1 => prop_oneof![Just(0.0f64), Just(-0.0), Just(f64::INFINITY), Just(f64::MAX), Just(-0.5)],
    ];
    let v = prop_oneof![3 => prop::array::uniform3(fin()), 1 => Just([0.0f32; 3]), 1 => prop::array::uniform3(any::<u32>().prop_map(f32::from_bits))];
    (any::<u64>(), flags, any::<[u8; 6]>(), v, prop::array::uniform3(fin()), prop_oneof![6 => Just(0u8), 1 => Just(1u8), 2 => Just(2u8)], dt)
        .prop_map(|(seed, flags, colours, v, d, place, dt)| SlotCase { seed, flags, colours, v, d, place, dt })
        .boxed()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(768))]

    /// Records with random and structured flags (bits 2, 3, 4; bit 15 for
    /// the sign of `lh`), NaN payloads in `V` (copied when bit 2 is set),
    /// no record, and records overlapping the slot they fill.
    #[test]
    fn func_800408D0(c in slot_strategy()) {
        slot_case(&c)?;
    }
}

/// Ties and edges: a zero `D` and `V`, frame times whose `2 dt + 1` rounds
/// to f32 at a tie (`1 + 2^-24` and its neighbours: the double sum first,
/// then the narrowing), and the largest and smallest doubles.
#[test]
fn func_800408D0_cases() {
    let tie = 2f64.powi(-25);
    let dts = [tie, f64::from_bits(tie.to_bits() + 1), f64::from_bits(tie.to_bits() - 1), 3.0 * tie, f64::MIN_POSITIVE, -f64::MAX, 5.0e-324];
    for (i, dt) in dts.into_iter().enumerate() {
        for flags in [0u16, 0x11, 0x1D, 0x05] {
            let c = SlotCase { seed: 0x8D0 + i as u64, flags, colours: [0, 255, 128, 1, 254, 7], v: [0.0; 3], d: [0.0; 3], place: 0, dt };
            slot_case(&c).unwrap_or_else(|e| panic!("{i} {flags:#x}: {e}"));
        }
    }
}

// ---- func_80042BB8: a pulsing marker ----

const PHASE: u32 = 0x800A_4AF0;
const SLOTS: u32 = 0x8011_B1BC;
const MO: u32 = 0x8030_0000;
const MQ: u32 = 0x8030_0400;
const ND: u32 = 0x8030_0800;
const KIDS: u32 = 0x8030_0900;

/// `trunc.w.s` as the host C does it (`cvttss2si`).
fn trunc(x: f32) -> u32 {
    if x > -2147483904.0 && x < 2147483648.0 { x as i32 as u32 } else { 0x8000_0000 }
}

fn marker_model(s: &State) -> Option<State> {
    let mut w = s.clone();
    let fr = SP_AT - 0xD0;
    saves(&mut w, s, 0xD0, &[(0x24, RA), (0xD0, A0)]);
    let o = s.ctx.gpr[A0] as u32;
    let n = call_c(&mut w, 0xD0, &[], imports::func_80051FF4);
    let (v, dt) = (rf(&w, PHASE), rd(&w, FRAME_TIME));
    if v.is_nan() || dt.is_nan() {
        return None;
    }
    let (k, rate) = if n == 1 {
        (2.0f32, 3.0f64)
    } else {
        wf(&mut w, fr + 0x38, 1.5);
        let n = call_c(&mut w, 0xD0, &[], imports::func_80051FF4);
        (1.5, f64::from(3.0f32 / n as i32 as f32))
    };
    wf(&mut w, fr + 0x38, k);
    let p = dt * rate;
    let sum = f64::from(v) + p;
    if p.is_nan() || sum.is_nan() {
        return None;
    }
    let mut v = sum as f32;
    wf(&mut w, PHASE, v);
    if 1.0 < v {
        v = -1.0;
        wf(&mut w, PHASE, v);
    }
    let q = word(&w, o + 0xF4);
    if q == 0 || word(&w, q + 0x60) & (1 << 27) == 0 || word(&w, q + 0x254) == 0 {
        return Some(w);
    }
    if !((f64::from(v) * 100.0) as f32).is_finite() {
        return None;
    }
    wr(&mut w, fr + 0x3C, q);
    let a = |off: u32| sext(fr + off);
    call_c(&mut w, 0xD0, &[(A0, a(0x50))], imports::func_80017874);
    wr(&mut w, fr + 0x28, o + 0x50);
    call_c(&mut w, 0xD0, &[(A0, a(0x60)), (A1, sext(o + 0x138)), (A2, sext(o + 0x50))], imports::func_8001535C);
    call_c(&mut w, 0xD0, &[(A0, a(0x70)), (A1, sext(o + 0x40))], imports::func_80015288);
    call_c(&mut w, 0xD0, &[(A0, a(0x50)), (A1, a(0x60)), (A2, a(0x70))], imports::func_80015538);
    call_c(&mut w, 0xD0, &[(A0, a(0x70)), (A1, a(0x50)), (A2, a(0x60))], imports::func_80015538);
    for off in [0x50, 0x60, 0x70] {
        call_c(&mut w, 0xD0, &[(A0, a(off))], imports::func_800154D0);
    }
    call_c(&mut w, 0xD0, &[(A0, a(0x80)), (A1, sext(o + 0x50))], imports::func_80015288);
    let mut nd = word(&w, q + 0x254);
    if nd != 0 {
        wr(&mut w, fr + 0x10, 2);
        call_c(&mut w, 0xD0, &[(A0, sext(nd)), (A1, 2), (A2, 3), (A3, 0x10)], imports::func_800181BC);
        nd = word(&w, q + 0x254);
    }
    let v = rf(&w, PHASE);
    wf(&mut w, PHASE, v);
    let mag = if v < 0.0 { -v } else { v };
    let t = trunc(255.0 * (1.0 - mag));
    wr(&mut w, fr + 0x14, 0x36);
    wr(&mut w, fr + 0x10, 0x8C);
    wr(&mut w, fr + 0x18, t);
    call_c(&mut w, 0xD0, &[(A0, sext(nd)), (A1, 0), (A2, 0), (A3, 0x59)], imports::func_8000EA4C);
    call_c(&mut w, 0xD0, &[(A0, a(0x90))], imports::func_80017874);
    call_c(&mut w, 0xD0, &[(A0, a(0xA0)), (A1, sext(q + 0x258)), (A2, sext(q + 0x50))], imports::func_8001535C);
    wf(&mut w, fr + 0xA8, 0.0);
    call_c(&mut w, 0xD0, &[(A0, a(0xA0))], imports::func_800154D0);
    call_c(&mut w, 0xD0, &[(A0, a(0x90)), (A1, a(0xA0)), (A2, a(0xB0))], imports::func_80015538);
    call_c(&mut w, 0xD0, &[(A0, a(0xB0)), (A1, a(0x90)), (A2, a(0xA0))], imports::func_80015538);
    call_c(&mut w, 0xD0, &[(A0, a(0x90))], imports::func_800154D0);
    call_c(&mut w, 0xD0, &[(A0, a(0xB0))], imports::func_800154D0);
    wr(&mut w, fr + 0x10, fr + 0x90);
    call_c(&mut w, 0xD0, &[(A0, a(0x90)), (A1, bits(-0.015)), (A2, bits(0.015)), (A3, bits(-0.0075))], imports::func_80017918);
    call_c(&mut w, 0xD0, &[(A0, a(0xC0)), (A1, a(0x80))], imports::func_80015288);
    let scale = sext(word(&w, fr + 0x38));
    for (sc, row) in [(bits(5.0), 0x60), (scale, 0x70), (0, 0x50)] {
        call_c(&mut w, 0xD0, &[(A0, a(0xC0)), (A1, a(0xC0)), (A2, sc), (A3, a(row))], imports::func_800155EC);
    }
    let v = rf(&w, PHASE);
    let s100 = (f64::from(v) * 100.0) as f32;
    call_c(&mut w, 0xD0, &[(A0, a(0xC0)), (A1, a(0xC0)), (A2, bits(s100)), (A3, a(0xA0))], imports::func_800155EC);
    let nd = word(&w, q + 0x254);
    call_c(&mut w, 0xD0, &[(A0, sext(nd)), (A1, a(0x90))], imports::func_80017BA8);
    Some(w)
}

#[derive(Clone, Debug)]
struct MarkerCase {
    seed: u64,
    /// The four words at 0x8011B1BC: which are zero.
    zero: [bool; 4],
    v: f32,
    dt: f64,
    /// 0: no `q`; 1: bit 27 clear; 2: no node; 3: the whole path.
    stop: u8,
    vecs: [[f32; 3]; 5],
    /// The node: type 0x3064 with two children, or another type.
    colour_node: bool,
}

fn marker_state(c: &MarkerCase) -> State {
    let mut s = state(c.seed);
    s.randomise_memory(c.seed ^ 0x2BB8, MO, 0xC00);
    for (k, z) in c.zero.iter().enumerate() {
        let x = word(&s, SLOTS + 4 * k as u32);
        wr(&mut s, SLOTS + 4 * k as u32, if *z { 0 } else { x | 1 });
    }
    wf(&mut s, PHASE, c.v);
    wd(&mut s, FRAME_TIME, c.dt);
    wr(&mut s, MO + 0xF4, if c.stop == 0 { 0 } else { MQ });
    let f60 = word(&s, MQ + 0x60);
    wr(&mut s, MQ + 0x60, if c.stop == 1 { f60 & !(1 << 27) } else { f60 | 1 << 27 });
    wr(&mut s, MQ + 0x254, if c.stop == 2 { 0 } else { ND });
    for (a, v) in [MO + 0x138, MO + 0x50, MO + 0x40, MQ + 0x258, MQ + 0x50].into_iter().zip(c.vecs) {
        put3(&mut s, a, v);
    }
    if c.colour_node {
        wr(&mut s, ND, 0x3064);
        wr(&mut s, ND + 0x14, 2);
        wr(&mut s, ND + 0x18, KIDS);
        // Child `c` = [KIDS + 4k], `p = [c]`, `q = [p + 0xC]`; the bytes
        // go to `q + 0x20..`.
        for k in 0..2 {
            let (c, p, q) = (KIDS + 0x10 + 0x10 * k, KIDS + 0x40 + 0x20 * k, KIDS + 0x100 + 0x40 * k);
            wr(&mut s, KIDS + 4 * k, c);
            wr(&mut s, c, p);
            wr(&mut s, p + 0xC, q);
        }
    } else {
        let t = word(&s, ND) & !0x4000;
        wr(&mut s, ND, if t == 0x3064 { 0 } else { t });
    }
    s.ctx.gpr[A0] = sext(MO);
    s
}

fn marker_case(c: &MarkerCase) -> Result<(), TestCaseError> {
    let s = marker_state(c);
    let want = marker_model(&s);
    prop_assume!(want.is_some());
    let after = run("func_80042BB8", misc::func_80042BB8, &s)?;
    same_memory(&after, &want.unwrap())?;
    Ok(())
}

fn marker_strategy() -> BoxedStrategy<MarkerCase> {
    let v = prop_oneof![4 => -1.0f32..1.0, 1 => Just(1.0f32), 1 => Just(-0.0f32), 1 => Just(0.0f32), 1 => -1.0e3f32..1.0e3];
    let dt = prop_oneof![4 => 0.0f64..0.1, 1 => -0.1f64..0.0, 1 => Just(0.0f64), 1 => (1u64..1 << 52).prop_map(f64::from_bits), 1 => -10.0f64..10.0];
    (any::<u64>(), any::<[bool; 4]>(), v, dt, prop_oneof![1 => Just(0u8), 1 => Just(1u8), 1 => Just(2u8), 5 => Just(3u8)], prop::array::uniform5(prop::array::uniform3(fin())), any::<bool>())
        .prop_map(|(seed, zero, v, dt, stop, vecs, colour_node)| MarkerCase { seed, zero, v, dt, stop, vecs, colour_node })
        .boxed()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// Every count of busy slots (`n` 0..4), phases and frame times, each
    /// early stop, both node kinds.
    #[test]
    fn func_80042BB8(c in marker_strategy()) {
        marker_case(&c)?;
    }
}

/// Searches a frame time whose double product `dt * rate` (rounded) plus
/// `v` is an f32 midpoint `m` exactly, while the fused sum isn't and
/// narrows to the other neighbour. Midpoints `m` from `base` upward (even
/// mantissas, so the unfused tie rounds down to `a`), `dt` near `(m - v) /
/// rate`. Returns `dt` and the two results.
fn fma_separator(v: f32, base: f32, rate: f64) -> Option<(f64, f32, f32)> {
    for j in 0..256u32 {
        let a = f32::from_bits((base.to_bits() & !1) + 2 * j);
        let m = (f64::from(a) + f64::from(f32::from_bits(a.to_bits() + 1))) / 2.0;
        let dt0 = (m - f64::from(v)) / rate;
        for k in -16i64..=16 {
            let dt = f64::from_bits((dt0.to_bits() as i64 + k) as u64);
            let unfused = (f64::from(v) + dt * rate) as f32;
            let fused = dt.mul_add(rate, f64::from(v)) as f32;
            if f64::from(v) + dt * rate == m && unfused != fused {
                return Some((dt, unfused, fused));
            }
        }
    }
    None
}

/// Separators for the two double multiply-adds (`n == 1`: `dt * 3.0`;
/// `n == 2`, `4`: `dt * 1.5`, `dt * 0.75`): the unfused sum exactly an
/// f32 midpoint `m` with `v = -4` (so the product lies in a higher binade
/// than `m` and its rounding error can exceed half an ulp of `m` in
/// double); the tie rounds to even, the fused sum off it (searched,
/// [`fma_separator`]). Also `v`
/// exactly 1.0 after the step (`dt = 0`, the cap's tie), and the trunc of
/// `255 (1 - |v|)` at integers.
#[test]
fn func_80042BB8_cases() {
    let mut cases = Vec::new();
    for (zero, rate) in [([false, true, false, false], 3.0f64), ([false, false, true, false], 1.5), ([false, false, false, false], 0.75)] {
        for base in [0.375f32, 0.75, -0.5] {
            let v = -4.0f32;
            let (dt, unfused, fused) = fma_separator(v, base, rate).unwrap_or_else(|| panic!("no separator for {rate} {base}"));
            assert_ne!(unfused, fused);
            for stop in [0u8, 3] {
                cases.push(MarkerCase { seed: cases.len() as u64, zero, v, dt, stop, vecs: [[1.0, 2.0, 3.0], [0.5, -1.0, 2.0], [0.0, 0.0, 1.0], [3.0, 1.0, 0.0], [1.0, 1.0, 1.0]], colour_node: true });
            }
        }
    }
    for (v, dt) in [(1.0f32, 0.0f64), (f32::from_bits(1.0f32.to_bits() - 1), 0.0), (f32::from_bits(1.0f32.to_bits() + 1), 0.0), (0.0, 0.0), (-0.0, 0.0), (-1.0, 0.0), (0.2, 0.0), (-0.6, 0.0)] {
        for zero in [[false, true, false, false], [false, false, true, false]] {
            cases.push(MarkerCase { seed: cases.len() as u64, zero, v, dt, stop: 3, vecs: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0], [0.0; 3]], colour_node: true });
        }
    }
    for (i, c) in cases.iter().enumerate() {
        marker_case(c).unwrap_or_else(|e| panic!("{i}: {e}"));
    }
}

// ---- func_80044A7C / func_80044CD8: links and bars between node pairs ----

const PO: u32 = 0x8030_0000;
const NODES: u32 = 0x8030_4000;

#[derive(Clone, Debug)]
struct Node {
    kind: u8,
    pivot: bool,
    m: [f32; 12],
    p: [f32; 3],
}

fn node() -> BoxedStrategy<Node> {
    let entry = prop_oneof![3 => -1.0f32..1.0, 1 => (-2i32..=2).prop_map(|n| n as f32)];
    (0u8..4, any::<bool>(), prop::array::uniform12(entry), prop::array::uniform3(fin()))
        .prop_map(|(kind, pivot, mut m, p)| {
            for t in &mut m[9..] {
                *t *= 50.0;
            }
            Node { kind, pivot, m, p }
        })
        .boxed()
}

/// Eight nodes at NODES (0x60 apart): types 0xD064, 0xD065 (transforms),
/// 0x5064 (skipped), 0x3064; bit 4 of the halfword only on 0xD065 nodes,
/// which are their own pivot (so [`func_80083190`]'s uninitialised first
/// pivot is never read).
fn write_nodes(s: &mut State, nodes: &[Node]) {
    for (k, n) in nodes.iter().enumerate() {
        let a = NODES + 0x60 * k as u32;
        let t = [0xD064u32, 0xD065, 0x5064, 0x3064][n.kind as usize];
        wr(s, a, t);
        let h = half(s, a + 0xC) & !0x10;
        wh(s, a + 0xC, if t == 0xD065 && n.pivot { h | 0x10 } else { h });
        for (j, x) in n.m.iter().enumerate() {
            wf(s, a + 0x1C + 4 * j as u32, *x);
        }
        put3(s, a + 0x4C, n.p);
    }
}

/// Lists of up to three nodes (indices into the eight), the first word
/// sometimes 0.
fn write_list(s: &mut State, at: u32, list: &[u8]) {
    for (k, &i) in list.iter().enumerate() {
        wr(s, at + 4 * k as u32, NODES + 0x60 * u32::from(i));
    }
    wr(s, at + 4 * list.len() as u32, 0);
}

fn lists() -> BoxedStrategy<Vec<u8>> {
    prop_oneof![1 => Just(vec![]), 4 => proptest::collection::vec(0u8..8, 1..4)].boxed()
}

/// What the port holds in the callee-saved registers at its calls.
struct Held {
    g: Vec<(usize, u64)>,
    f: Vec<(usize, u64)>,
}

fn call_held(w: &mut State, frame: u32, h: &Held, args: &[(usize, u64)], f: RecompFn) -> u64 {
    for &(r, v) in &h.f {
        w.ctx.fpr[r].u64 = v;
    }
    let regs: Vec<(usize, u64)> = h.g.iter().chain(args).copied().collect();
    call_c(w, frame, &regs, f)
}

fn low(s: &State, r: usize, v: u32) -> u64 {
    (s.ctx.fpr[r].u64 & !0xFFFF_FFFF) | u64::from(v)
}

fn links_model(s: &State) -> Option<State> {
    let mut w = s.clone();
    let fr = SP_AT - 0x140;
    for (off, r) in [(0x40, 30), (0x38, 28), (0x30, 26), (0x28, 24), (0x20, 22), (0x18, 20)] {
        save_fpr(&mut w, s, fr + off, r);
    }
    saves(&mut w, s, 0x140, &[(0x60, S6), (0x5C, S5), (0x58, S4), (0x54, S3), (0x50, S2), (0x4C, S1), (0x6C, RA), (0x68, FP), (0x64, S7), (0x48, S0), (0x140, A0)]);
    let o = s.ctx.gpr[A0] as u32;
    let k = word(&w, 0x800A_AD08);
    let mut l = s.ctx.fpr[20].u64;
    let a = |off: u32| sext(fr + off);
    for i in 0..6u32 {
        let b = o + 0x584 + 0x30 * i;
        let q = o + 0x464 + 0x30 * i;
        if word(&w, o + 0xEC + 4 * i) == 0 || word(&w, b) == 0 || word(&w, q) == 0 {
            continue;
        }
        let (s7, fp) = (sext(o + 0xC2C + 0x58 * i), sext(o + 0xE3C + 0x58 * i));
        let held = |l: u64| Held {
            g: vec![(S0, sext(q)), (S1, u64::from(i)), (S2, a(0xD0)), (S3, a(0x11C)), (S4, a(0x110)), (S5, a(0x100)), (S6, sext(o + 4 * i)), (S7, s7), (FP, fp)],
            f: vec![(20, l), (22, low(s, 22, 0)), (24, low(s, 24, 0x3F00_0000)), (26, low(s, 26, 0)), (28, low(s, 28, 0x3F80_0000)), (30, low(s, 30, k))],
        };
        call_held(&mut w, 0x140, &held(l), &[(A0, sext(b)), (A1, a(0x8C))], imports::func_80083190);
        let p = v3(&w, fr + 0xBC);
        put3(&mut w, fr + 0x134, p);
        call_held(&mut w, 0x140, &held(l), &[(A0, sext(q)), (A1, a(0x8C))], imports::func_80083190);
        let qv = v3(&w, fr + 0xBC);
        let d = [sub(p[0], qv[0])?, sub(p[1], qv[1])?, sub(p[2], qv[2])?];
        put3(&mut w, fr + 0x128, qv);
        put3(&mut w, fr + 0x11C, d);
        call_held(&mut w, 0x140, &held(l), &[(A0, a(0x11C))], imports::func_800154D0);
        let len = w.ctx.fpr[0].fl();
        l = low(s, 20, len.to_bits());
        let dn = v3(&w, fr + 0x11C);
        wf(&mut w, fr + 0x118, 0.0);
        wf(&mut w, fr + 0x114, neg(dn[0])?);
        wf(&mut w, fr + 0x110, dn[1]);
        call_held(&mut w, 0x140, &held(l), &[(A0, a(0x110))], imports::func_800154D0);
        call_held(&mut w, 0x140, &held(l), &[(A0, a(0xD0)), (A1, a(0x11C)), (A2, a(0x110))], imports::func_80015538);
        call_held(&mut w, 0x140, &held(l), &[(A0, a(0xF0)), (A1, a(0x11C))], imports::func_80015288);
        call_held(&mut w, 0x140, &held(l), &[(A0, a(0xE0)), (A1, a(0x110))], imports::func_80015288);
        for off in [0xDC, 0xEC, 0xFC] {
            wf(&mut w, fr + off, 0.0);
        }
        wf(&mut w, fr + 0x10C, 1.0);
        call_held(&mut w, 0x140, &held(l), &[(A0, a(0x100)), (A1, bits(0.5)), (A2, a(0x134))], imports::func_800155C0);
        call_held(&mut w, 0x140, &held(l), &[(A0, a(0x100)), (A1, a(0x100)), (A2, bits(0.5)), (A3, a(0x128))], imports::func_800155EC);
        call_held(&mut w, 0x140, &held(l), &[(A0, s7), (A1, a(0xD0))], imports::func_80017BA8);
        let z = div(len, 20.0)?;
        call_held(&mut w, 0x140, &held(l), &[(A0, a(0xD0)), (A1, sext(k)), (A2, bits(1.0)), (A3, bits(z))], imports::func_80017520);
        call_held(&mut w, 0x140, &held(l), &[(A0, fp), (A1, a(0xD0))], imports::func_80017BA8);
    }
    Some(w)
}

fn bars_model(s: &State) -> Option<State> {
    let mut w = s.clone();
    let fr = SP_AT - 0x130;
    for (off, r) in [(0x40, 28), (0x38, 26), (0x28, 22), (0x30, 24), (0x20, 20)] {
        save_fpr(&mut w, s, fr + off, r);
    }
    saves(&mut w, s, 0x130, &[(0x68, FP), (0x60, S6), (0x5C, S5), (0x58, S4), (0x54, S3), (0x4C, S1), (0x6C, RA), (0x64, S7), (0x50, S2), (0x48, S0), (0x130, A0)]);
    let o = s.ctx.gpr[A0] as u32;
    let k = word(&w, 0x800A_AD0C);
    let mut l = s.ctx.fpr[20].u64;
    let a = |off: u32| sext(fr + off);
    for i in 0..6u32 {
        wr(&mut w, fr + 0x80, o + 4 * i);
        if word(&w, o + 0xEC + 4 * i) == 0 {
            continue;
        }
        let s0 = o + 0x30 * i;
        for (b, q, node) in [(s0 + 0xA04, s0 + 0x7C4, o + 0x1768 + 0xB0 * i), (s0 + 0x8E4, s0 + 0x6A4, o + 0x1710 + 0xB0 * i)] {
            if word(&w, b) == 0 {
                if node == o + 0x1768 + 0xB0 * i {
                    continue;
                }
                break;
            }
            let s2 = sext(q);
            if word(&w, q) == 0 {
                continue;
            }
            let s7 = sext(node);
            let held = |l: u64| Held {
                g: vec![(S0, sext(s0)), (S1, a(0xCC)), (S2, s2), (S3, u64::from(i)), (S4, a(0x10C)), (S5, a(0xDC)), (S6, a(0xEC)), (S7, s7), (FP, a(0x88))],
                f: vec![(20, l), (22, low(s, 22, 0)), (24, low(s, 24, k)), (26, low(s, 26, 0x3F80_0000)), (28, low(s, 28, 0x42C8_0000))],
            };
            call_held(&mut w, 0x130, &held(l), &[(A0, sext(b)), (A1, a(0x88))], imports::func_80083190);
            let p = v3(&w, fr + 0xB8);
            put3(&mut w, fr + 0x124, p);
            call_held(&mut w, 0x130, &held(l), &[(A0, sext(q)), (A1, a(0x88))], imports::func_80083190);
            let qv = v3(&w, fr + 0xB8);
            put3(&mut w, fr + 0x118, qv);
            if p.iter().chain(&qv).any(|x| x.is_nan()) {
                return None;
            }
            call_held(&mut w, 0x130, &held(l), &[(A0, a(0x10C)), (A1, a(0x124)), (A2, a(0x118))], imports::func_8001535C);
            call_held(&mut w, 0x130, &held(l), &[(A0, a(0x10C))], imports::func_800154D0);
            let len = w.ctx.fpr[0].fl();
            l = low(s, 20, len.to_bits());
            let pw = [0, 4, 8].map(|j| sext(word(&w, fr + 0x124 + j)));
            call_held(&mut w, 0x130, &held(l), &[(A0, a(0xCC)), (A1, pw[0]), (A2, pw[1]), (A3, pw[2])], imports::func_80017580);
            call_held(&mut w, 0x130, &held(l), &[(A0, a(0xDC)), (A1, a(0x10C))], imports::func_80015288);
            call_held(&mut w, 0x130, &held(l), &[(A0, a(0xEC)), (A1, 0), (A2, 0), (A3, bits(1.0))], imports::func_80015268);
            call_held(&mut w, 0x130, &held(l), &[(A0, a(0xCC)), (A1, a(0xDC)), (A2, a(0xEC))], imports::func_80015538);
            call_held(&mut w, 0x130, &held(l), &[(A0, a(0xEC)), (A1, a(0xCC)), (A2, a(0xDC))], imports::func_80015538);
            let y = div(len, 100.0)?;
            wr(&mut w, fr + 0x10, fr + 0xCC);
            call_held(&mut w, 0x130, &held(l), &[(A0, a(0xCC)), (A1, sext(k)), (A2, bits(y)), (A3, sext(k))], imports::func_80017918);
            call_held(&mut w, 0x130, &held(l), &[(A0, s7), (A1, a(0xCC))], imports::func_80017BA8);
        }
    }
    wr(&mut w, fr + 0x80, o + 0x18);
    Some(w)
}

#[derive(Clone, Debug)]
struct PairCase {
    seed: u64,
    flags: [bool; 6],
    nodes: Vec<Node>,
    lists: Vec<Vec<u8>>,
    k: Option<f32>,
}

fn pair_strategy() -> BoxedStrategy<PairCase> {
    (
        any::<u64>(),
        prop::array::uniform6(prop_oneof![3 => Just(true), 1 => Just(false)]),
        proptest::collection::vec(node(), 8),
        proptest::collection::vec(lists(), 24),
        prop::option::of(prop_oneof![fin(), Just(0.0f32), any::<u32>().prop_map(f32::from_bits).prop_filter("finite", |x| x.is_finite())]),
    )
        .prop_map(|(seed, flags, nodes, lists, k)| PairCase { seed, flags, nodes, lists, k })
        .boxed()
}

/// The object at PO with the flags, the nodes and the lists at `bases`
/// (four blocks of six lists, 0x30 apart), `K` perturbed at `k_at`.
fn pair_state(c: &PairCase, bases: &[u32], k_at: u32) -> State {
    let mut s = state(c.seed);
    s.randomise_memory(c.seed ^ 0x4A7C, PO, 0x2000);
    for (i, f) in c.flags.iter().enumerate() {
        let x = word(&s, PO + 0xEC + 4 * i as u32);
        wr(&mut s, PO + 0xEC + 4 * i as u32, if *f { x | 1 } else { 0 });
    }
    write_nodes(&mut s, &c.nodes);
    for (j, base) in bases.iter().enumerate() {
        for i in 0..6 {
            write_list(&mut s, PO + base + 0x30 * i as u32, &c.lists[6 * j + i]);
        }
    }
    if let Some(k) = c.k {
        wf(&mut s, k_at, k);
    }
    s.ctx.gpr[A0] = sext(PO);
    s
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(192))]

    /// Six entries with random flags and lists (empty ones among them),
    /// nodes of every kind, `K` perturbed.
    #[test]
    fn func_80044A7C(c in pair_strategy()) {
        let s = pair_state(&c, &[0x464, 0x584], 0x800A_AD08);
        let want = links_model(&s);
        prop_assume!(want.is_some());
        let after = run("func_80044A7C", misc::func_80044A7C, &s)?;
        same_memory(&after, &want.unwrap())?;
    }

    /// Six entries, two parts each, every combination of empty lists.
    #[test]
    fn func_80044CD8(c in pair_strategy()) {
        let s = pair_state(&c, &[0x6A4, 0x7C4, 0x8E4, 0xA04], 0x800A_AD0C);
        let want = bars_model(&s);
        prop_assume!(want.is_some());
        let after = run("func_80044CD8", misc::func_80044CD8, &s)?;
        same_memory(&after, &want.unwrap())?;
    }
}

/// The ROM's `K`s are used unperturbed in about half the random cases;
/// check here that they are what the tests think they are (finite).
#[test]
fn func_80044A7C_rom_constants() {
    for va in [0x800A_AD08, 0x800A_AD0C] {
        assert!(f32::from_bits(rom_word(va)).is_finite());
    }
}
