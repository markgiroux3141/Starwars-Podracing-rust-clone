//! A sound at a point with its own range (func_80008BC4) and the listed
//! sprite records of a class (func_8000A330), game::misc. Recompiled C vs Rust with the callees as C.
//! The models replay the callees' C on a copy of the state in the same
//! order with the same arguments (and the s registers the port holds),
//! adding the functions' own loads and stores; whole RDRAM (and the
//! registers `compare` checks) is compared.

// Tests are named after the functions (func_80008BC4), capitals included.
#![allow(non_snake_case)]

use difftest::rom::baserom;
use difftest::{compare, State};
use game::imports;
use game::misc::{ENTRIES, RECORDS_170};
use game::recomp::{reg::*, RecompFn};
use game::misc;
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
        // A non-canonical `ra` (garbage in the high half): the frame's
        // `sw`/`lw` gives back the sign-extended low word.
        s.ctx.gpr[RA] ^= 0x5A5A_0000_0000_0000;
    }
    load_data(&mut s);
    s
}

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

fn wd(s: &mut State, a: u32, v: f64) {
    s.rdram.mem().write_f64(a, v);
}

fn rf(s: &State, a: u32) -> f32 {
    f32::from_bits(word(s, a))
}

fn put3(s: &mut State, a: u32, v: [f32; 3]) {
    for (k, x) in v.iter().enumerate() {
        wf(s, a + 4 * k as u32, *x);
    }
}

fn call_c(w: &mut State, frame: u32, args: &[(usize, u64)], f: RecompFn) -> u64 {
    for &(r, v) in args {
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

fn fin() -> BoxedStrategy<f32> {
    prop_oneof![
        4 => -100.0f32..100.0,
        3 => -1.0f32..1.0,
        2 => (-4i32..=4).prop_map(|n| n as f32),
        1 => Just(-0.0f32),
        1 => (1u32..0x0080_0000).prop_map(f32::from_bits),
    ]
    .boxed()
}

fn bits(x: f32) -> u64 {
    sext(x.to_bits())
}

// ---- a sound at a point (func_80008C58's state) ----

const K_R: u32 = 0x8009_AD0C;
const K_RN: u32 = 0x8009_AD08;
const K_D0: u32 = 0x800A_81E8;
const K_E: u32 = 0x800A_81F0;
const K_D1: u32 = 0x800A_81F8;
const PAN_FLAGS: u32 = 0x800D_697C;
const ENTRY_BASE: u32 = 0x8030_6000;
const PT: u32 = 0x8030_5100;
/// func_80008760's stereo flag: with bit 0 clear it overwrites the pan
/// halfword in the caller's frame with 0x40 (its QUIRK), hiding the pan.
const STEREO: u32 = 0x8011_3688;

#[derive(Clone, Debug)]
struct Point {
    m: [f32; 16],
    dir: [f32; 3],
    u: f32,
    sel: bool,
    vol: f32,
    pitch: f32,
    id: u64,
    a1: u64,
    keep: u32,
    flags: u32,
    cmode: u8,
    rand: [f32; 4],
}

fn point() -> BoxedStrategy<Point> {
    (
        (prop::array::uniform16(fin()), prop::array::uniform3(fin()), prop_oneof![3 => 0.0f32..1.6, 1 => Just(0.0f32), 1 => 0.9f32..1.1], prop::bool::weighted(0.85)),
        (prop_oneof![3 => fin(), 1 => Just(0.0f32), 1 => Just(-0.0f32), 1 => 0.0f32..2.0], fin(), prop_oneof![0u64..0x40, any::<u32>().prop_map(sext)], any::<u64>(), prop_oneof![Just(0u32), Just(1u32), any::<u32>()]),
        (prop_oneof![Just(8u32), Just(0u32), any::<u32>()], 0u8..9, prop::array::uniform4(fin())),
    )
        .prop_map(|((m, dir, u, sel), (vol, pitch, id, a1, keep), (flags, cmode, rand))| Point { m, dir, u, sel, vol, pitch, id, a1, keep, flags, cmode, rand })
        .boxed()
}

fn point_state(seed: u64, pt: &Point) -> State {
    let mut s = state(seed);
    s.randomise_memory(seed ^ 0x8C58, ENTRY_BASE, 0x100);
    wr(&mut s, ENTRIES, ENTRY_BASE);
    for (i, x) in pt.m.iter().enumerate() {
        wf(&mut s, ENTRY_BASE + 0x14 + 4 * i as u32, *x);
    }
    wr(&mut s, RECORDS_170 + 0x170, u32::from(pt.sel));
    wr(&mut s, RECORDS_170 + 0x170 + 4, 0);
    wr(&mut s, RECORDS_170 + 0x2E0, 0);
    let r = pt.rand;
    match pt.cmode {
        3 => {
            // Both radii random (positive), r below R.
            let (a, b) = (r[0].abs() * 10.0 + 1.0, r[1].abs() * 10.0);
            wf(&mut s, K_R, a.max(b));
            wf(&mut s, K_RN, a.min(b));
        }
        4 => {
            // A negative R: `R * R` still bounds L, the gain exceeds 1.
            wf(&mut s, K_R, -(r[0].abs() * 10.0 + 20.0));
            wf(&mut s, K_RN, r[1].abs());
        }
        5 => wd(&mut s, K_D0, f64::from(r[2]) / 50.0),
        6 => wf(&mut s, K_E, r[3] / 10.0),
        7 => wd(&mut s, K_D1, f64::from(r[3]) / 10.0),
        8 => {
            wf(&mut s, K_E, 1.0e6);
            wd(&mut s, K_D1, 1.0e6);
        }
        _ => {}
    }
    wr(&mut s, PAN_FLAGS, pt.flags);
    // Stereo in most cases (the pan stays visible), mono in some.
    wr(&mut s, STEREO, if pt.keep % 4 == 3 { 0 } else { 1 });
    // p around the listener, at `u` times the outer radius along `dir`.
    let c = if pt.sel { [pt.m[12], pt.m[13], pt.m[14]] } else { [0.0; 3] };
    let big = rf(&s, K_R).abs().max(rf(&s, K_RN).abs());
    let p = [0, 1, 2].map(|k| c[k] + pt.dir[k] / 100.0 * big * pt.u);
    put3(&mut s, PT, p);
    wr(&mut s, SP_AT + 0x10, PT);
    wr(&mut s, SP_AT + 0x14, pt.keep);
    (s.ctx.gpr[A0], s.ctx.gpr[A1], s.ctx.gpr[A2], s.ctx.gpr[A3]) = (pt.id, pt.a1, bits(pt.pitch), bits(pt.vol));
    s
}

// ---- func_80008BC4: the same with its own range ----

/// The range as it was stands again after the call.
fn ranged_check(s: &State) -> Result<(), TestCaseError> {
    let fr = SP_AT - 0x30;
    let mut w = s.clone();
    saves(&mut w, s, 0x30, &[(0x24, RA), (0x34, A1)]);
    let old = [K_RN, K_R].map(|a| word(&w, a));
    wr(&mut w, fr + 0x2C, old[0]);
    wr(&mut w, fr + 0x28, old[1]);
    for (to, off) in [(K_RN, 0x1C), (K_R, 0x20), (fr + 0x10, 0x10), (fr + 0x14, 0x14), (fr + 0x18, 0x18)] {
        let v = word(&w, SP_AT + off);
        wr(&mut w, to, v);
    }
    let g = &s.ctx.gpr;
    let args = [(A0, g[A0]), (A1, g[A1] as i16 as i64 as u64), (A2, sext(g[A2] as u32)), (A3, sext(g[A3] as u32))];
    call_c(&mut w, 0x30, &args, imports::func_80008C58);
    wr(&mut w, K_RN, old[0]);
    wr(&mut w, K_R, old[1]);
    let after = run("func_80008BC4", misc::func_80008BC4, s)?;
    same_memory(&after, &w)?;
    prop_assert_eq!([K_RN, K_R].map(|a| word(&after, a)), old);
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(768))]

    /// The callee's states, its range (as those have it) passed as
    /// arguments and another one, unusable, in its place.
    #[test]
    fn func_80008BC4(seed: u64, pt in point(), c: u32, old in any::<[u32; 2]>()) {
        let mut s = point_state(seed, &pt);
        for (a, off, v) in [(K_RN, 0x1C, old[0]), (K_R, 0x20, old[1])] {
            let r = word(&s, a);
            wr(&mut s, SP_AT + off, r);
            wr(&mut s, a, v);
        }
        wr(&mut s, SP_AT + 0x18, c);
        s.ctx.gpr[A2] ^= seed << 32;
        s.ctx.gpr[A3] ^= seed << 32;
        ranged_check(&s)?;
    }
}

// ---- func_8000A330: the listed sprite records of a class ----

const SPRITES_N: u32 = 0x8009_B774;
const SPRITES: u32 = 0x800D_3A90;
const HIDDEN: u32 = 0x8009_B7E8;
const LIST: u32 = 0x8037_0000;
const SPR: u32 = 0x8036_0000;
const TILES: u32 = 0x8036_0100;
const REC: u32 = 0x8036_1000;

#[derive(Clone, Debug)]
struct Sprite {
    flags: u32,
    at: [i16; 4],
    size: (f32, f32),
    angle: f32,
    rgba: [u8; 4],
    sprite: bool,
}

fn sprite() -> BoxedStrategy<Sprite> {
    let short = || prop_oneof![4 => -40i16..340, 1 => any::<i16>()];
    let size = || prop_oneof![3 => Just(1.0f32), 3 => 0.25f32..4.0, 1 => Just(0.0f32)];
    (prop_oneof![9 => any::<u32>().prop_map(|v| v | 0x20), 1 => any::<u32>()], prop::array::uniform4(short()), (size(), size()), -360.0f32..360.0, prop::array::uniform4(any::<u8>()), prop::bool::weighted(0.7))
        .prop_map(|(flags, at, size, angle, rgba, sprite)| Sprite { flags, at, size, angle, rgba, sprite })
        .boxed()
}

/// The list `picks` of the records; `slot` the frame's mask word.
fn put_sprites(seed: u64, rs: &[Sprite], picks: &[usize], count: u32, slot: u32) -> State {
    let mut s = state(seed);
    s.randomise_memory(seed ^ 0x10, LIST, 0x4000);
    s.randomise_memory(seed ^ 0x11, SPR, 0x2000);
    let mut m = s.rdram.mem();
    for (i, r) in rs.iter().enumerate() {
        let a = REC + 0x20 * i as u32;
        for (k, v) in r.at.into_iter().enumerate() {
            m.write_u16(a + 2 * k as u32, v as u16);
        }
        for (off, v) in [(8, r.size.0), (0xC, r.size.1), (0x10, r.angle)] {
            m.write_f32(a + off, v);
        }
        m.write_u32(a + 0x14, r.flags);
        m.write_bytes(a + 0x18, &r.rgba);
        m.write_u32(a + 0x1C, if r.sprite { SPR } else { 0 });
    }
    for (k, &i) in picks.iter().enumerate() {
        m.write_u32(SPRITES + 4 * k as u32, REC + 0x20 * (i % rs.len()) as u32);
    }
    m.write_u32(SPRITES_N, count);
    m.write_u32(HIDDEN, 0);
    // A sprite of two 16 by 8 tiles.
    m.write_u16(SPR, 32);
    m.write_u16(SPR + 2, 8);
    m.write_u8(SPR + 4, (seed % 3) as u8);
    m.write_u16(SPR + 0xC, 2);
    m.write_u16(SPR + 0xE, 8);
    m.write_u32(SPR + 0x10, TILES);
    for k in 0..2u32 {
        m.write_u16(TILES + 8 * k, 16);
        m.write_u16(TILES + 8 * k + 2, 0);
        m.write_u32(TILES + 8 * k + 4, 0x8012_3450 + k);
    }
    m.write_u32(game::render::DL_HEAD, LIST);
    m.write_u32(SP_AT - 0x38 + 0x30, slot);
    drop(m);
    s
}

/// The state after and how many records drew something.
fn sprites_check(s: &State) -> Result<u32, TestCaseError> {
    let fr = SP_AT - 0x38;
    let k = s.ctx.gpr[A0];
    let mut w = s.clone();
    saves(&mut w, s, 0x38, &[(0x2C, RA), (0x28, S3), (0x24, S2), (0x20, S1), (0x1C, S0), (0x38, A0)]);
    let f20 = s.ctx.fpr[20].u64;
    wr(&mut w, fr + 0x10, (f20 >> 32) as u32);
    wr(&mut w, fr + 0x14, f20 as u32);
    // The first comparison is of 64 bits, the others of the stored word.
    let mask = match k as u32 {
        2 if k == 2 => Some(1),
        1 => Some(2),
        3 => Some(0x800),
        _ => None,
    };
    if let Some(v) = mask {
        wr(&mut w, fr + 0x30, v);
    }
    let mask = word(&w, fr + 0x30);
    let mut drawn = 0;
    let mut i = 0;
    while (i as i32) < word(&w, SPRITES_N) as i32 {
        w.ctx.fpr[20].set_fl(1.0);
        for (r, v) in [(S0, u64::from(i)), (S1, sext(SPRITES + 4 * i)), (S2, sext(SPRITES_N)), (S3, sext(mask))] {
            w.ctx.gpr[r] = v;
        }
        let (head, rec) = (word(&w, game::render::DL_HEAD), word(&w, SPRITES + 4 * i));
        call_c(&mut w, 0x38, &[(A0, sext(rec)), (A1, sext(mask)), (A2, bits(1.0)), (A3, bits(1.0))], imports::func_80009FA0);
        drawn += u32::from(word(&w, game::render::DL_HEAD) != head);
        i += 1;
    }
    if k as u32 == 3 {
        wr(&mut w, SPRITES_N, 0);
    }
    let after = run("func_8000A330", misc::func_8000A330, s)?;
    same_memory(&after, &w)?;
    Ok(drawn)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// Every class, others (the frame's word as the mask) and 64-bit values
    /// whose low word is one; lists empty, short and negative.
    #[test]
    fn func_8000A330(seed: u64, k in prop_oneof![6 => 1u64..4, 1 => Just(0u64), 1 => (1u64..4).prop_map(|k| k | 1 << 32), 1 => any::<u32>().prop_map(sext)],
                     rs in prop::collection::vec(sprite(), 1..4), picks in prop::collection::vec(0usize..4, 5),
                     count in prop_oneof![6 => 1u32..6, 1 => Just(0u32), 1 => Just(u32::MAX)], slot in prop_oneof![1 => Just(u32::MAX), 1 => any::<u32>()]) {
        let mut s = put_sprites(seed, &rs, &picks, count, slot);
        s.ctx.gpr[A0] = k;
        sprites_check(&s)?;
    }
}

/// Each class draws its own records only; class 3 empties the list; class 0
/// draws by the frame's word.
#[test]
fn func_8000A330_classes() {
    let rs = [1u32, 2, 0x800].map(|f| Sprite { flags: 0x20 | f, at: [10, 20, 0, 0], size: (1.0, 1.0), angle: 0.0, rgba: [255; 4], sprite: true });
    for (k, slot, drawn) in [(1u64, 0u32, 2), (2, 0, 1), (3, 0, 3), (0, 0, 0), (0, 0x803, 6)] {
        let mut s = put_sprites(1, &rs, &[0, 1, 1, 2, 2, 2], 6, slot);
        s.ctx.gpr[A0] = k;
        assert_eq!(sprites_check(&s).unwrap(), drawn, "{k}");
    }
}
