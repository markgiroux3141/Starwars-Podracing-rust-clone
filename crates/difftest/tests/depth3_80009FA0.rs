//! A sprite record drawn (func_80009FA0, game::misc): its position, size
//! and centre scaled, its flags turned into the sprite drawer's.
//! Recompiled C vs Rust with the callee (func_8003D4F4) as C. The model
//! replays the callee's C with the arguments of the statement; whole RDRAM
//! (and the registers `compare` checks) is compared.

// Tests are named after the functions (func_80009FA0), capitals included.
#![allow(non_snake_case)]

use difftest::rom::baserom;
use difftest::{compare, State};
use game::imports;
use game::misc;
use game::misc::RECORDS;
use game::recomp::{fpu, reg::*, RecompFn};
use game::render::DL_HEAD;
use proptest::prelude::*;

const SP_AT: u32 = 0x803F_0000;

fn run(name: &str, port: RecompFn, s: &State) -> Result<State, TestCaseError> {
    compare(name, port, s).map_err(|d| TestCaseError::fail(d.to_string()))
}

fn sext(v: u32) -> u64 {
    v as i32 as i64 as u64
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

/// Runs a callee's C on `w` with `sp` at `SP_AT - frame` and `args` set;
/// returns `v0`.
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

fn state(seed: u64) -> State {
    let mut s = State::new();
    s.randomise_registers(seed);
    s.ctx.gpr[SP] = sext(SP_AT);
    load_data(&mut s);
    s.randomise_memory(seed ^ 0x5717, SP_AT - 0x400, 0x420);
    s
}

fn sext16(v: u16) -> u64 {
    v as i16 as i64 as u64
}

const HIDDEN: u32 = 0x8009_B7E8;
const REC: u32 = RECORDS + 0x20 * 5;
const SPR: u32 = 0x8036_0000;
const TILES: u32 = 0x8036_0100;
const LIST: u32 = 0x8037_0000;

#[derive(Clone, Debug)]
struct Record {
    seed: u64,
    hidden: u32,
    mask: u32,
    flags: u32,
    /// Position and centre.
    at: [i16; 4],
    size: (f32, f32),
    angle: f32,
    rgba: [u8; 4],
    sprite: bool,
    scale: (f32, f32),
}

fn put_record(r: &Record) -> State {
    let mut s = state(r.seed);
    s.randomise_memory(r.seed ^ 0x10, LIST, 0x4000);
    s.randomise_memory(r.seed ^ 0x11, SPR, 0x200);
    let mut m = s.rdram.mem();
    for (k, v) in r.at.into_iter().enumerate() {
        m.write_u16(REC + 2 * k as u32, v as u16);
    }
    for (off, v) in [(8, r.size.0), (0xC, r.size.1), (0x10, r.angle)] {
        m.write_f32(REC + off, v);
    }
    m.write_u32(REC + 0x14, r.flags);
    m.write_bytes(REC + 0x18, &r.rgba);
    m.write_u32(REC + 0x1C, if r.sprite { SPR } else { 0 });
    m.write_u32(HIDDEN, r.hidden);
    // A sprite of three 16 by 8 tiles, two on its first row.
    m.write_u16(SPR, 32);
    m.write_u16(SPR + 2, 16);
    m.write_u8(SPR + 4, (r.seed % 3) as u8);
    m.write_u16(SPR + 0xC, 3);
    m.write_u16(SPR + 0xE, 8);
    m.write_u32(SPR + 0x10, TILES);
    for k in 0..4u32 {
        m.write_u16(TILES + 8 * k, 16);
        m.write_u16(TILES + 8 * k + 2, 0);
        m.write_u32(TILES + 8 * k + 4, 0x8012_3450 + k);
    }
    m.write_u32(DL_HEAD, LIST);
    drop(m);
    s.ctx.gpr[A0] = sext(REC);
    s.ctx.gpr[A1] = sext(r.mask);
    s.ctx.gpr[A2] = sext(r.scale.0.to_bits());
    s.ctx.gpr[A3] = sext(r.scale.1.to_bits());
    s
}

/// The record's flag bits and what each gives (bit 0 and `0x2000` apart).
const BITS: [(u32, u32); 11] = [
    (0x10, 0x8000),
    (0x1000, 0x2_0000),
    (4, 0x2000),
    (8, 0x4000),
    (0x40, 0x1_0000),
    (0x80, 0x300_0000),
    (0x100, 0x80_0000),
    (0x8000, 0x1000_0000),
    (0x4000, 0x40_0000),
    (0x200, 2),
    (0x1_0000, 0x40),
];

fn drawer_flags(flags: u32, mask: u32, alpha: u8) -> u32 {
    let mut v = BITS.iter().filter(|(b, _)| flags & b != 0).fold(0, |a, (_, d)| a | d);
    if flags & 0x2000 != 0 && mask & 1 != 0 {
        v |= 0x10;
    }
    if alpha != 0xFF || flags & 0x400 != 0 {
        v |= 1;
    }
    v
}

/// The state after, and the flags drawn with, if anything was.
fn record_model(s: &State, r: &Record) -> (State, Option<u32>) {
    let mut w = s.clone();
    saves(&mut w, s, 0x48, &[(0x40, S0), (0x44, RA)]);
    if r.hidden != 0 || r.flags & 0x20 == 0 || r.flags & r.mask == 0 {
        return (w, None);
    }
    w.ctx.gpr[S0] = sext(REC);
    let (sx, sy) = r.scale;
    let whole = |v: i16, k: f32| fpu::trunc_w_s(f32::from(v) * k);
    let (x, y) = (sext16(whole(r.at[0], sx) as u16), sext16(whole(r.at[1], sy) as u16));
    let (width, height) = (r.size.0 * sx, r.size.1 * sy);
    let alpha = r.rgba[3];
    let (spr, width, angle, centre, flags) = if r.sprite {
        (SPR, width, r.angle.to_bits(), [whole(r.at[2], sx), whole(r.at[3], sy)], drawer_flags(r.flags, r.mask, alpha))
    } else {
        (0, width * 0.0625, 0, [0, 0], if alpha == 0xFF { 0x1000_0000 } else { 2 })
    };
    let [red, green, blue, _] = r.rgba.map(u32::from);
    for (k, v) in [height.to_bits(), angle, centre[0], centre[1], flags, red, green, blue, u32::from(alpha)].into_iter().enumerate() {
        wr(&mut w, SP_AT - 0x48 + 0x10 + 4 * k as u32, v);
    }
    call_c(&mut w, 0x48, &[(A0, sext(spr)), (A1, x), (A2, y), (A3, sext(width.to_bits()))], imports::func_8003D4F4);
    (w, Some(flags))
}

fn record_case(r: &Record) -> Result<Option<u32>, TestCaseError> {
    let s = put_record(r);
    let (want, drawn) = record_model(&s, r);
    let after = run("func_80009FA0", misc::func_80009FA0, &s)?;
    same_memory(&after, &want)?;
    Ok(drawn)
}

fn record() -> BoxedStrategy<Record> {
    let scale = || prop_oneof![2 => Just(1.0f32), 4 => 0.25f32..4.0, 1 => prop::sample::select(vec![0.0f32, -0.0, -1.0, 0.5, 2.0])];
    let short = || prop_oneof![4 => -40i16..700, 1 => any::<i16>()];
    (
        (any::<u64>(), prop_oneof![9 => Just(0u32), 1 => any::<u32>()]),
        (prop_oneof![1 => Just(u32::MAX), 3 => any::<u32>(), 1 => (0u32..32).prop_map(|b| 1 << b)], prop_oneof![9 => any::<u32>().prop_map(|v| v | 0x20), 1 => any::<u32>()]),
        prop::array::uniform4(short()),
        (scale(), scale()),
        -360.0f32..360.0,
        (prop::array::uniform4(any::<u8>()), prop::bool::weighted(0.4)),
        prop::bool::weighted(0.7),
        (scale(), scale()),
    )
        .prop_map(|((seed, hidden), (mask, flags), at, size, angle, (mut rgba, opaque), sprite, scale)| {
            if opaque {
                rgba[3] = 0xFF;
            }
            Record { seed, hidden, mask, flags, at, size, angle, rgba, sprite, scale }
        })
        .boxed()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(768))]

    /// Any flags and masks, records with a sprite and without, opaque and
    /// not, scales the drawer refuses (0 and below) and draws, positions
    /// whose scaled value leaves the s16.
    #[test]
    fn func_80009FA0(r in record()) {
        record_case(&r)?;
    }
}

fn plain() -> Record {
    Record {
        seed: 1,
        hidden: 0,
        mask: 0x20,
        flags: 0x20,
        at: [100, -50, 7, -9],
        size: (1.5, 0.75),
        angle: 30.0,
        rgba: [1, 2, 3, 0xFF],
        sprite: true,
        scale: (2.5, 1.25),
    }
}

/// Each flag bit alone, with bit 0 of the mask and without, and alphas on
/// both sides of 255; the gates one at a time.
#[test]
fn func_80009FA0_flags() {
    for (mask, alpha) in [(0x20, 0xFF), (0x21, 0xFF), (0x20, 0xFE), (0x21, 0)] {
        for b in 0..32 {
            let r = Record { mask, flags: 0x20 | 1 << b, rgba: [9, 8, 7, alpha], ..plain() };
            let want = drawer_flags(r.flags, mask, alpha);
            assert_eq!(record_case(&r).unwrap(), Some(want));
        }
        for sprite in [true, false] {
            assert!(record_case(&Record { mask, sprite, rgba: [9, 8, 7, alpha], ..plain() }).unwrap().is_some());
        }
    }
    assert_eq!(record_case(&Record { hidden: 1, ..plain() }).unwrap(), None);
    assert_eq!(record_case(&Record { flags: 0xFFFF_FFDF, mask: u32::MAX, ..plain() }).unwrap(), None);
    assert_eq!(record_case(&Record { mask: 0xFFFF_FFDF, ..plain() }).unwrap(), None);
}
