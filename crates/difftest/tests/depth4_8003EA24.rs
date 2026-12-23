//! The message line and the second list of strings drawn (func_8003EA24,
//! game::misc). Recompiled C vs Rust with the callees as C
//! (osGetCount as the hw double).
//! The models replay the callees' C on a copy of the state in the same
//! order with the same arguments (and the s registers the port holds),
//! adding the functions' own loads and stores; whole RDRAM (and the
//! registers `compare` checks) is compared.

// Tests are named after the functions (func_8003EA24), capitals included.
#![allow(non_snake_case)]

use difftest::rom::baserom;
use difftest::{compare, hw, Rng, State};
use game::imports;
use game::misc;
use game::misc::{POINTER_COUNT, POINTER_TABLE_6940};
use game::recomp::{reg::*, RecompFn};
use game::render::DL_HEAD;
use proptest::prelude::*;

const SP_AT: u32 = 0x803F_0000;

fn run(name: &str, port: RecompFn, s: &State) -> Result<State, TestCaseError> {
    compare(name, port, s).map_err(|d| TestCaseError::fail(d.to_string()))
}

fn word(s: &State, a: u32) -> u32 {
    s.rdram.as_words()[((a - 0x8000_0000) / 4) as usize]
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

fn wb(s: &mut State, a: u32, v: u8) {
    s.rdram.mem().write_u8(a, v);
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
    if seed & 1 != 0 {
        // A non-canonical `ra`: the frame's `sw`/`lw` gives back the
        // sign-extended low word.
        s.ctx.gpr[RA] ^= 0x5A5A_0000_0000_0000;
    }
    load_data(&mut s);
    s.randomise_memory(seed ^ 0x5717, SP_AT - 0x400, 0x420);
    s
}

fn wf(s: &mut State, a: u32, v: f32) {
    wr(s, a, v.to_bits());
}

fn wd(s: &mut State, a: u32, v: f64) {
    let b = v.to_bits();
    wr(s, a, (b >> 32) as u32);
    wr(s, a + 4, b as u32);
}

// ---- Text the drawer can draw: fonts, glyphs, strings ----

const FONTS: [u32; 3] = [0x8030_1000, 0x8030_1100, 0x8030_1200];
const GLYPHS: u32 = 0x8030_2000;
const EXT: u32 = 0x8030_3000;
const DL: u32 = 0x8031_0000;
const SEG_K: u32 = 0x800A_1CA4;

/// String tokens: plain characters (no `~`), lowercase, high characters,
/// the escapes (`~b` included), and `~` with any other byte.
fn token() -> BoxedStrategy<Vec<u8>> {
    prop_oneof![
        4 => (0x20u8..0x7E).prop_filter("no ~", |c| *c != b'~').prop_map(|c| vec![c]),
        2 => (b'a'..=b'z').prop_map(|c| vec![c]),
        2 => (0x97u8..=0xFF).prop_map(|c| vec![c]),
        5 => prop::sample::select(b"0123456789bcknoprst~f".to_vec()).prop_map(|e| vec![b'~', e]),
        1 => (1u8..=0xFF).prop_map(|e| vec![b'~', e]),
    ]
    .boxed()
}

/// A string, sometimes after a `~f` prefix with a digit or any byte, and
/// sometimes with the drawer's QUIRK `~` before a NUL and a tail.
fn text() -> BoxedStrategy<Vec<u8>> {
    (
        prop_oneof![2 => Just(None), 2 => (b'0'..=b'9').prop_map(Some), 1 => any::<u8>().prop_map(Some)],
        prop::collection::vec(token(), 0..16),
        prop_oneof![4 => Just(None), 1 => prop::collection::vec(token(), 0..4).prop_map(Some)],
    )
        .prop_map(|(prefix, t, tail)| {
            let mut v = Vec::new();
            if let Some(d) = prefix {
                v.extend_from_slice(&[b'~', b'f', d]);
            }
            v.extend(t.concat());
            if let Some(tail) = tail {
                v.extend_from_slice(b"~\0");
                v.extend(tail.concat());
            }
            v.push(0);
            v
        })
        .boxed()
}

/// The drawer's world: three fonts (formats `formats`, one to three pages),
/// glyph records on pages 0..3 with some missing, the display list at `dl`.
#[derive(Clone, Debug)]
struct World {
    seed: u64,
    formats: [u32; 3],
    pages: [i32; 3],
    dl: u32,
}

fn world() -> BoxedStrategy<World> {
    (any::<u64>(), prop::array::uniform3(prop_oneof![Just(0u32), Just(2u32), Just(1u32)]), prop::array::uniform3(1i32..4))
        .prop_map(|(seed, formats, pages)| World { seed, formats, pages, dl: DL })
        .boxed()
}

fn put_world(p: &World) -> State {
    let mut s = state(p.seed);
    s.randomise_memory(p.seed ^ 0x5EED, DL, 0x4000);
    s.randomise_memory(p.seed ^ 0xF4A3, SP_AT - 0x600, 0x640);
    s.randomise_memory(p.seed ^ 0xF0, FONTS[0], 0x300);
    s.randomise_memory(p.seed ^ 0x6170, GLYPHS, 0x2000);
    let mut rng = Rng::new(p.seed ^ 0x7E7E);
    let mut m = s.rdram.mem();
    for (k, at) in FONTS.into_iter().enumerate() {
        m.write_u32(at, p.formats[k]);
        m.write_u32(at + 4, p.pages[k] as u32);
        m.write_u16(at + 0x4C, 12);
        m.write_u8(at + 0x5A, 0x20);
        m.write_u8(at + 0x5B, 0x7E);
        m.write_u32(at + 0x5C, GLYPHS);
        m.write_u32(at + 0x60, EXT);
    }
    for at in [GLYPHS, EXT] {
        for r in 0..256u32 {
            let v = rng.next_u32();
            m.write_u8(at + 16 * r, (v % 5) as u8);
            if v % 7 == 0 {
                m.write_u16(at + 16 * r + 8, 0xFFFF);
            }
        }
    }
    for k in 0..9u32 {
        m.write_u32(POINTER_TABLE_6940 + 4 * k, FONTS[(k % 3) as usize]);
    }
    m.write_u32(POINTER_COUNT, 7);
    m.write_u32(DL_HEAD, p.dl);
    m.write_u32(SEG_K, 1);
    drop(m);
    s
}

fn put_bytes(s: &mut State, a: u32, b: &[u8]) {
    s.rdram.mem().write_bytes(a, b);
}

// ---- the message line (func_8003E2B0's) ----

const MESSAGE: u32 = 0x800A_498C;
const PROMPT_ON: u32 = 0x800A_4A8C;
const TIME: u32 = 0x800A_4A90;
const FLASH: u32 = 0x800A_4A94;
const BLINK: u32 = 0x800A_4A98;
const DT: u32 = 0x8012_0BF0;
const SEEDED: u32 = 0x800A_6770;
const RANDOM: u32 = 0x8012_0C30;

#[derive(Clone, Debug)]
struct Message {
    world: World,
    text: Vec<u8>,
    time: f32,
    flash: f32,
    blink: f32,
    prompt: u32,
    dt: f64,
    /// The next random number's state (`x` with `|x|` the draw), or none:
    /// the generator seeds itself from the tick count.
    draw: Option<u32>,
    count: u32,
}

/// The generator state whose next step gives `x`.
fn before(x: u32) -> u32 {
    let mut inv = 1u32;
    for _ in 0..5 {
        inv = inv.wrapping_mul(2u32.wrapping_sub(0x41C6_4E6Du32.wrapping_mul(inv)));
    }
    let r = x.wrapping_sub(0x3039).wrapping_mul(inv);
    assert_eq!(r.wrapping_mul(0x41C6_4E6D).wrapping_add(0x3039), x);
    r
}

fn message() -> BoxedStrategy<Message> {
    let time = prop_oneof![
        1 => prop::sample::select(vec![0.0f32, -0.0, -1.0, f32::MIN_POSITIVE, 0.25, f32::INFINITY]),
        1 => Just(f32::from_bits(0.25f32.to_bits() - 1)),
        4 => 0.0f32..0.3,
        2 => 0.0f32..10.0,
    ];
    let flash = prop_oneof![
        1 => prop::sample::select(vec![0.0f32, -0.0, -1.0, 1.0, f32::MIN_POSITIVE]),
        3 => 0.0f32..1.0,
        1 => 0.0f32..8.0e6,
        3 => -2.0f32..0.0,
    ];
    let blink = prop_oneof![1 => Just(0.0f32), 4 => 0.0f32..1.0, 1 => -1000.0f32..1000.0];
    let dt = prop_oneof![1 => Just(0.0f64), 4 => 0.0f64..0.1, 1 => 0.0f64..2.0, 1 => -0.1f64..0.0];
    let draw = prop_oneof![
        1 => Just(None),
        1 => prop::sample::select(vec![0u32, 0x7FFF_FFFF, 0x8000_0000, 0x8000_0001, u32::MAX]).prop_map(Some),
        4 => any::<u32>().prop_map(Some),
    ];
    let words = prop_oneof![1 => Just(vec![0u8]), 6 => text()];
    (world(), words, (time, flash, blink), prop_oneof![1 => Just(0u32), 1 => Just(1u32), 1 => any::<u32>()], dt, draw, any::<u32>())
        .prop_map(|(world, text, (time, flash, blink), prompt, dt, draw, count)| Message { world, text, time, flash, blink, prompt, dt, draw, count })
        .boxed()
}

fn put_message(p: &Message) -> State {
    let mut s = put_world(&p.world);
    put_bytes(&mut s, MESSAGE, &[0; 0x100]);
    put_bytes(&mut s, MESSAGE, &p.text);
    wr(&mut s, PROMPT_ON, p.prompt);
    wf(&mut s, TIME, p.time);
    wf(&mut s, FLASH, p.flash);
    wf(&mut s, BLINK, p.blink);
    wd(&mut s, DT, p.dt);
    wb(&mut s, SEEDED, u8::from(p.draw.is_some()));
    wr(&mut s, RANDOM, p.draw.map_or(0x1234_5678, before));
    s
}

// ---- func_8003EA24: both drawn ----

const STRINGS_N: u32 = 0x800A_4978;
const TEXTS: u32 = 0x8011_6750;
const PLACES: u32 = 0x8011_8750;

/// The message, the list's count and strings.
fn lines_check(p: &Message, count: i32, texts: &[Vec<u8>], settings: u32) -> Result<bool, TestCaseError> {
    let mut s = put_message(p);
    s.randomise_memory(p.world.seed ^ 0x9A9A, PLACES, 0x200);
    for (k, t) in texts.iter().enumerate() {
        put_bytes(&mut s, TEXTS + 0x80 * k as u32, t);
    }
    wr(&mut s, STRINGS_N, count as u32);
    wr(&mut s, 0x800D_697C, settings);
    let _count = hw::install_count(vec![p.count]);
    let mut w = s.clone();
    saves(&mut w, &s, 0x18, &[(0x14, RA)]);
    let any = 0.0 < p.time || count > 0;
    if any {
        for f in [imports::func_8003D110, imports::func_8003E2B0, imports::func_8003E920, imports::func_8003D370] {
            call_c(&mut w, 0x18, &[], f);
        }
    }
    let after = run("func_8003EA24", misc::func_8003EA24, &s)?;
    same_memory(&after, &w)?;
    prop_assert_eq!(word(&after, DL_HEAD) != DL, any);
    Ok(any)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(192))]

    /// The message running or not; the count zero, negative or a few.
    #[test]
    fn func_8003EA24(p in message(), count in prop_oneof![2 => Just(0i32), 1 => Just(-1i32), 1 => Just(i32::MIN), 4 => 1i32..5], texts in prop::collection::vec(text(), 4), settings: u32) {
        lines_check(&p, count, &texts, settings)?;
    }
}

/// Every pair of signs, and the least time above 0; a NaN time isn't.
#[test]
fn func_8003EA24_either() {
    let world = World { seed: 5, formats: [0, 2, 1], pages: [1, 2, 3], dl: DL };
    let p = Message { world, text: b"GO\0".to_vec(), time: 0.0, flash: 0.0, blink: 0.5, prompt: 0, dt: 0.1, draw: Some(3), count: 9 };
    let texts = vec![b"AB\0".to_vec(); 4];
    for time in [-1.0, 0.0, -0.0, f32::from_bits(1), 1.0] {
        for count in [-1, 0, 1] {
            assert_eq!(lines_check(&Message { time, ..p.clone() }, count, &texts, 0).unwrap(), time > 0.0 || count > 0);
        }
    }
    assert!(!lines_check(&Message { time: f32::NAN, ..p }, 0, &texts, 0).unwrap());
}
