//! Text lines of the HUD (game::misc): the timed message line
//! (func_8003E2B0), the two queued string lists (func_8003E870,
//! func_8003E920), and the framebuffer swap with its counters
//! (func_80084CC4). Recompiled C vs Rust with the callees as C (osGetCount
//! as the hw double). The models replay the callees' C on a copy of the
//! state in the same order with the same arguments (and the s registers
//! the port holds), adding the functions' own loads and stores; whole
//! RDRAM (and the registers `compare` checks) is compared.

// Tests are named after the functions (func_8003E2B0), capitals included.
#![allow(non_snake_case)]

use difftest::rom::baserom;
use difftest::{compare, hw, Rng, State};
use game::imports;
use game::misc;
use game::misc::{POINTER_COUNT, POINTER_TABLE_6940};
use game::recomp::{fpu, reg::*, RecompFn};
use game::render::DL_HEAD;
use proptest::prelude::*;

const SP_AT: u32 = 0x803F_0000;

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

fn wh(s: &mut State, a: u32, v: u16) {
    s.rdram.mem().write_u16(a, v);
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
    load_data(&mut s);
    s.randomise_memory(seed ^ 0x5717, SP_AT - 0x400, 0x420);
    s
}

fn sext16(v: u16) -> u64 {
    v as i16 as i64 as u64
}

fn rf(s: &State, a: u32) -> f32 {
    f32::from_bits(word(s, a))
}

fn wf(s: &mut State, a: u32, v: f32) {
    wr(s, a, v.to_bits());
}

fn double(s: &State, a: u32) -> f64 {
    f64::from_bits((u64::from(word(s, a)) << 32) | u64::from(word(s, a + 4)))
}

fn wd(s: &mut State, a: u32, v: f64) {
    let b = v.to_bits();
    wr(s, a, (b >> 32) as u32);
    wr(s, a + 4, b as u32);
}

/// `(s16)trunc(v)`, sign-extended, as the port passes it.
fn short(v: f32) -> u64 {
    sext16(fpu::trunc_w_s(v) as u16)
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

// ---- func_8003E2B0: the message line ----

const MESSAGE: u32 = 0x800A_498C;
const PROMPT_ON: u32 = 0x800A_4A8C;
const TIME: u32 = 0x800A_4A90;
const FLASH: u32 = 0x800A_4A94;
const BLINK: u32 = 0x800A_4A98;
const PROMPT: u32 = 0x800A_AB28;
const BLINK_SCALE: u32 = 0x800A_AB88;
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

#[derive(Default, Debug)]
struct Seen {
    idle: u32,
    empty: u32,
    capped: u32,
    sliding: u32,
    flash: u32,
    random: u32,
    prompt: u32,
    restart: u32,
}

fn message_model(s: &State, seen: &mut Seen) -> State {
    let mut w = s.clone();
    let fr = SP_AT - 0x38;
    saves(&mut w, s, 0x38, &[(0x14, RA)]);
    let time = rf(&w, TIME);
    if !(0.0 < time) {
        seen.idle += 1;
        return w;
    }
    if byte(&w, MESSAGE) == 0 {
        seen.empty += 1;
    } else {
        let mut u = (f64::from(time) * 4.0) as f32;
        if 1.0 < u {
            seen.capped += 1;
            u = 1.0;
        } else {
            seen.sliding += 1;
        }
        let r = (1.0 - f64::from(u)) as f32;
        let flash = rf(&w, FLASH);
        wf(&mut w, fr + 0x34, r);
        if 0.0 < flash {
            seen.flash += 1;
            let c = short(flash * 255.0);
            call_c(&mut w, 0x38, &[(A0, c), (A1, 0xFF), (A2, c), (A3, 0xFF)], imports::func_80011F04);
        } else {
            seen.random += 1;
            let n = call_c(&mut w, 0x38, &[], imports::func_80082BE0);
            let green = short(n as u32 as i32 as f32 / 2_147_483_648.0 * 55.0 + 200.0);
            call_c(&mut w, 0x38, &[(A0, 0), (A1, green), (A2, 0), (A3, 0xFF)], imports::func_80011F04);
        }
        let y = short(20.0 * rf(&w, fr + 0x34) + 215.0);
        call_c(&mut w, 0x38, &[(A0, 26), (A1, y)], imports::func_80011ECC);
        call_c(&mut w, 0x38, &[(A0, sext(MESSAGE))], imports::func_80013DC0);
        if word(&w, PROMPT_ON) != 0 {
            seen.prompt += 1;
            let v = f64::from(rf(&w, BLINK)) * double(&w, BLINK_SCALE);
            let green = sext16(fpu::trunc_w_d(v) as u16);
            call_c(&mut w, 0x38, &[(A0, 0), (A1, green), (A2, 0), (A3, 0xFF)], imports::func_80011F04);
            call_c(&mut w, 0x38, &[(A0, sext(fr + 0x32)), (A1, sext(fr + 0x30))], imports::func_80011EE8);
            let (x, y) = (sext16(half(&w, fr + 0x32)), sext16(half(&w, fr + 0x30).wrapping_add(5)));
            call_c(&mut w, 0x38, &[(A0, x), (A1, y)], imports::func_80011ECC);
            call_c(&mut w, 0x38, &[(A0, sext(PROMPT))], imports::func_80013DC0);
        }
        let step = double(&w, DT) * 2.0;
        let v = (f64::from(rf(&w, FLASH)) - step) as f32;
        wf(&mut w, FLASH, v);
        let v = (f64::from(rf(&w, BLINK)) - step) as f32;
        wf(&mut w, BLINK, v);
        if v < 0.0 {
            seen.restart += 1;
            wf(&mut w, BLINK, 1.0);
        }
    }
    let v = (f64::from(rf(&w, TIME)) - double(&w, DT)) as f32;
    wf(&mut w, TIME, v);
    w
}

fn message_case(p: &Message, seen: &mut Seen) -> Result<State, TestCaseError> {
    message_check(&put_message(p), p.count, seen)
}

fn message_check(s: &State, count: u32, seen: &mut Seen) -> Result<State, TestCaseError> {
    let _count = hw::install_count(vec![count]);
    let want = message_model(s, seen);
    let after = run("func_8003E2B0", misc::func_8003E2B0, s)?;
    same_memory(&after, &want)?;
    Ok(after)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    /// Times around zero and the quarter second, flashes above and below
    /// zero (up to where the s16 wraps), the prompt on and off, frame times
    /// that restart the blink, the generator seeded or not.
    #[test]
    fn func_8003E2B0(p in message()) {
        message_case(&p, &mut Seen::default())?;
    }
}

fn base_message() -> Message {
    Message {
        world: World { seed: 5, formats: [0, 2, 1], pages: [2, 3, 1], dl: DL },
        text: b"AB\0".to_vec(),
        time: 2.0,
        flash: 0.0,
        blink: 0.5,
        prompt: 1,
        dt: 0.0625,
        draw: Some(1),
        count: 77,
    }
}

/// Every branch, and its ties: `T`, `B` and the stepped `P` exactly zero
/// (positive and negative).
#[test]
fn func_8003E2B0_ties() {
    let mut seen = Seen::default();
    let b = base_message();
    for z in [0.0f32, -0.0] {
        message_case(&Message { time: z, ..b.clone() }, &mut seen).unwrap();
        message_case(&Message { flash: z, ..b.clone() }, &mut seen).unwrap();
        assert_eq!((seen.flash, seen.restart), (0, 0));
    }
    assert_eq!((seen.idle, seen.random), (2, 2));
    // P - 2 dt = 0 stays 0, one step below restarts.
    let after = message_case(&Message { blink: 0.125, ..b.clone() }, &mut seen).unwrap();
    assert_eq!((word(&after, BLINK), seen.restart), (0, 0));
    let after = message_case(&Message { blink: f32::from_bits(0.125f32.to_bits() - 1), ..b.clone() }, &mut seen).unwrap();
    assert_eq!((rf(&after, BLINK), seen.restart), (1.0, 1));
    message_case(&Message { time: 0.25, ..b.clone() }, &mut seen).unwrap();
    message_case(&Message { time: 0.125, flash: 0.5, ..b.clone() }, &mut seen).unwrap();
    message_case(&Message { text: vec![0], ..b.clone() }, &mut seen).unwrap();
    message_case(&Message { draw: None, prompt: 0, ..b }, &mut seen).unwrap();
    assert!(seen.sliding == 2 && seen.flash == 1 && seen.empty == 1 && seen.capped > 0 && seen.prompt > 0, "{seen:?}");
}

/// Inputs where a fused multiply-add would change the truncated value: the
/// random green `u * 55 + 200` and the position `20 r + 215`.
#[test]
fn func_8003E2B0_separators() {
    let b = base_message();
    let mut seen = Seen::default();
    let mut rng = Rng::new(0x5E9A);
    let mut greens = 0;
    for _ in 0..4_000_000 {
        let n = rng.next_u32() & 0x7FFF_FFFF;
        let u = n as i32 as f32 / 2_147_483_648.0;
        if (u * 55.0 + 200.0).trunc() != u.mul_add(55.0, 200.0).trunc() {
            message_case(&Message { draw: Some(n), ..b.clone() }, &mut seen).unwrap();
            greens += 1;
            if greens == 4 {
                break;
            }
        }
    }
    let mut places = 0;
    for _ in 0..4_000_000 {
        let time = rng.next_u32() as f32 / 4_294_967_296.0 * 0.25;
        let r = (1.0 - f64::from((f64::from(time) * 4.0) as f32)) as f32;
        if (20.0 * r + 215.0).trunc() != 20.0f32.mul_add(r, 215.0).trunc() {
            message_case(&Message { time, ..b.clone() }, &mut seen).unwrap();
            places += 1;
            if places == 4 {
                break;
            }
        }
    }
    assert!(greens > 0 && places > 0, "separators: {greens} greens, {places} places");
}

/// The display list over the function's own variables: the text's commands
/// overwrite `T`, `B` and `P` (re-read after the drawing), or put 0 into the
/// prompt switch (read after the drawing).
#[test]
fn func_8003E2B0_aliased() {
    let mut seen = Seen::default();
    for flash in [0.25f32, -1.0] {
        let mut p = Message { flash, prompt: 0, ..base_message() };
        p.world.dl = TIME;
        let after = message_case(&p, &mut seen).unwrap();
        // FA000000 as T: the stepped time is that huge negative number.
        assert_eq!(word(&after, TIME), 0xFA00_0000);
        assert_eq!(seen.prompt, 0);
        // The fifth command's second word (format 0: E8000000 0) at the switch.
        let mut p = Message { flash, prompt: 1, ..base_message() };
        p.world.dl = PROMPT_ON - 4 - 4 * 8;
        let after = message_case(&p, &mut seen).unwrap();
        assert_eq!((word(&after, PROMPT_ON), seen.prompt), (0, 0));
    }
}

/// The prompt's row where the s16 matters: a font line height that leaves
/// the text's end above the screen (negative), and one that leaves it where
/// `+ 5` wraps. The position call's argument slot keeps the word.
#[test]
fn func_8003E2B0_rows() {
    let mut seen = Seen::default();
    for (line, row) in [(-300i16, -80i32), (32_549, -32_767)] {
        let mut s = put_message(&Message { text: b"A~n\0".to_vec(), ..base_message() });
        wh(&mut s, FONTS[0] + 0x4C, line as u16);
        let after = message_check(&s, 0, &mut seen).unwrap();
        assert_eq!(word(&after, SP_AT - 0x38 + 4) as i32, row, "line {line}");
    }
    assert_eq!(seen.prompt, 2);
}

// ---- func_8003E870, func_8003E920: the queued string lists ----

struct List {
    name: &'static str,
    port: RecompFn,
    count: u32,
    texts: u32,
    places: u32,
    colours: u32,
}

const LISTS: [List; 2] = [
    List { name: "func_8003E870", port: misc::func_8003E870, count: 0x800A_4970, texts: 0x8011_4550, places: 0x8011_6550, colours: 0x8011_6650 },
    List { name: "func_8003E920", port: misc::func_8003E920, count: 0x800A_4978, texts: 0x8011_6750, places: 0x8011_8750, colours: 0x8011_8850 },
];

#[derive(Clone, Debug)]
struct Strings {
    world: World,
    count: i32,
    texts: Vec<Vec<u8>>,
}

fn put_strings(l: &List, p: &Strings) -> State {
    let mut s = put_world(&p.world);
    s.randomise_memory(p.world.seed ^ 0x9A9A, l.places, 0x200);
    for (k, t) in p.texts.iter().enumerate() {
        put_bytes(&mut s, l.texts + 0x80 * k as u32, t);
    }
    wr(&mut s, l.count, p.count as u32);
    s
}

/// The model, and how many strings it drew.
fn strings_model(l: &List, s: &State) -> (State, u32) {
    let mut w = s.clone();
    saves(&mut w, s, 0x30, &[(0x2C, RA), (0x28, S4), (0x24, S3), (0x20, S2), (0x1C, S1), (0x18, S0)]);
    let mut i = 0u32;
    while (i as i32) < word(&w, l.count) as i32 {
        let (c, p, t) = (l.colours + 4 * i, l.places + 4 * i, l.texts + 0x80 * i);
        for (r, v) in [(S0, sext(c)), (S1, sext(p)), (S2, sext(t)), (S3, u64::from(i)), (S4, sext(l.count))] {
            w.ctx.gpr[r] = v;
        }
        let rgba = [0, 1, 2, 3].map(|k| u64::from(byte(&w, c + k)));
        call_c(&mut w, 0x30, &[(A0, rgba[0]), (A1, rgba[1]), (A2, rgba[2]), (A3, rgba[3])], imports::func_80011F04);
        let (x, y) = (sext16(half(&w, p)), sext16(half(&w, p + 2)));
        call_c(&mut w, 0x30, &[(A0, x), (A1, y)], imports::func_80011ECC);
        call_c(&mut w, 0x30, &[(A0, sext(t))], imports::func_80013DC0);
        i += 1;
    }
    wr(&mut w, l.count, 0);
    (w, i)
}

fn strings_case(l: &List, p: &Strings) -> Result<u32, TestCaseError> {
    let s = put_strings(l, p);
    let (want, drawn) = strings_model(l, &s);
    let after = run(l.name, l.port, &s)?;
    same_memory(&after, &want)?;
    Ok(drawn)
}

fn strings() -> BoxedStrategy<Strings> {
    (world(), prop_oneof![1 => Just(0i32), 1 => Just(-1i32), 1 => Just(i32::MIN), 6 => 1i32..5], prop::collection::vec(text(), 4))
        .prop_map(|(world, count, texts)| Strings { world, count, texts })
        .boxed()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(128))]

    /// Empty, negative and short lists of any strings, any positions
    /// (halfwords of both signs) and colours.
    #[test]
    fn func_8003E870(p in strings()) {
        strings_case(&LISTS[0], &p)?;
    }

    #[test]
    fn func_8003E920(p in strings()) {
        strings_case(&LISTS[1], &p)?;
    }
}

/// A full list of 64, and the count re-read after each string: the first
/// string's display list puts a command word (negative) or 0 into it.
#[test]
fn string_lists_count() {
    for l in &LISTS {
        let texts: Vec<Vec<u8>> = (0..64u8).map(|k| vec![b'A' + k % 26, 0]).collect();
        let world = World { seed: 9, formats: [0, 2, 1], pages: [1, 1, 1], dl: DL };
        assert_eq!(strings_case(l, &Strings { world: world.clone(), count: 64, texts: texts.clone() }).unwrap(), 64);
        for k in 0..3 {
            let world = World { dl: l.count - 8 * k, ..world.clone() };
            assert_eq!(strings_case(l, &Strings { world, count: 4, texts: texts.clone() }).unwrap(), 1);
        }
    }
}

// ---- func_80084CC4: the framebuffer swap ----

const FRAME: u32 = 0x800A_68AC;
const VI_NEXT: u32 = 0x800A_7F54;
const THIRDS: u32 = 0x800D_9DB0;
const TOGGLE: u32 = 0x800D_9DB1;
const REQUEST: u32 = 0x800A_40F0;
const SAVED: u32 = 0x8011_4488;

fn swap_case(seed: u64, status: u32, next: u32, frame: u32, bytes: (u8, u8), request: u32) -> Result<(), TestCaseError> {
    let mut s = state(seed);
    s.ctx.status_reg = status;
    s.randomise_memory(seed ^ 0x71, 0x8032_0000, 0x40);
    s.randomise_memory(seed ^ 0x72, SAVED, 0x100);
    wb(&mut s, THIRDS, bytes.0);
    wb(&mut s, TOGGLE, bytes.1);
    wr(&mut s, REQUEST, request);
    wr(&mut s, FRAME, frame);
    wr(&mut s, VI_NEXT, next);
    let mut w = s.clone();
    saves(&mut w, &s, 0x18, &[(0x14, RA)]);
    call_c(&mut w, 0x18, &[(A0, sext(frame))], imports::func_8008A360);
    let v = byte(&w, THIRDS).wrapping_add(1);
    wb(&mut w, THIRDS, if v < 3 { v } else { 0 });
    let v = 1u8.wrapping_sub(byte(&w, TOGGLE));
    wb(&mut w, TOGGLE, v);
    if word(&w, REQUEST) != 0 {
        call_c(&mut w, 0x18, &[(A0, 0)], imports::func_80039CD8);
        wr(&mut w, REQUEST, 0);
    }
    let after = run("func_80084CC4", misc::func_80084CC4, &s)?;
    same_memory(&after, &w)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// Any counters, with and without a request; the VI record apart, over
    /// the counters (its state halfword's bit 4 lands in the toggle) and
    /// over the request (the framebuffer lands in it).
    #[test]
    fn func_80084CC4(
        seed: u64,
        status in prop_oneof![Just(0x2000_FF01u32), Just(0x2000_FF00u32)],
        next in prop_oneof![2 => Just(0x8032_0000u32), 1 => Just(THIRDS), 1 => Just(REQUEST - 4)],
        frame in prop_oneof![1 => Just(0u32), 3 => any::<u32>()],
        bytes in (prop_oneof![3 => 0u8..4, 1 => any::<u8>()], prop_oneof![3 => 0u8..2, 1 => any::<u8>()]),
        request in prop_oneof![1 => Just(0u32), 1 => Just(1u32), 1 => any::<u32>()],
    ) {
        swap_case(seed, status, next, frame, bytes, request)?;
    }
}

/// Every counter value.
#[test]
fn func_80084CC4_counters() {
    for v in 0..=255u8 {
        swap_case(u64::from(v), 0x2000_FF01, 0x8032_0000, 0x803D_A800, (v, !v), 0).unwrap();
    }
}
