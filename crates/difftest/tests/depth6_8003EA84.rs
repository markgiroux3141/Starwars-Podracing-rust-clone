//! Depths 6 to 7, game::misc: what is written with `sprintf`: a message (func_8003E1EC), the texts
//! for the screen (func_8003EA84 and its eight short forms), the lines of the debug menu (func_8000D130,
//! func_8000C77C, func_8000D4E8, func_8000D89C), all of it (func_8000DA78), and the heap told of (func_8002FB90). Recompiled C vs Rust
//! with the callees as C, and what is written stated beside, by formats read from baserom.z64 (at test time).

// Tests are named after the functions (func_8003EA84), capitals included.
#![allow(non_snake_case)]

use difftest::rom::baserom;
use difftest::{compare, State};
use game::misc;
use game::recomp::{reg::*, RecompFn};
use proptest::prelude::*;

fn run(name: &str, port: RecompFn, s: &State) -> Result<State, TestCaseError> {
    compare(name, port, s).map_err(|d| TestCaseError::fail(d.to_string()))
}

fn word(s: &State, a: u32) -> u32 {
    s.rdram.as_words()[((a - 0x8000_0000) / 4) as usize]
}

fn byte(s: &State, a: u32) -> u8 {
    (word(s, a & !3) >> (24 - 8 * (a & 3))) as u8
}

fn sext(v: u32) -> u64 {
    v as i32 as i64 as u64
}

fn wr(s: &mut State, a: u32, v: u32) {
    s.rdram.mem().write_u32(a, v);
}

fn wb(s: &mut State, a: u32, v: u8) {
    s.rdram.mem().write_u8(a, v);
}

const SP_AT: u32 = 0x803F_0000;
const TEXT: u32 = 0x8030_0000;

fn state(seed: u64) -> State {
    let mut s = State::new();
    s.randomise_registers(seed);
    s.ctx.gpr[SP] = sext(SP_AT);
    let rom = baserom();
    for va in (0x8009_8000u32..0x800A_E8B0).step_by(4) {
        let o = (va - 0x8000_0400 + 0x1000) as usize;
        wr(&mut s, va, u32::from_be_bytes(rom[o..o + 4].try_into().unwrap()));
    }
    s.randomise_memory(seed ^ 0xEA84, SP_AT - 0x200, 0x240);
    s
}

fn put_text(s: &mut State, at: u32, text: &[u8]) {
    for (k, &b) in (0..).zip(text.iter().chain(&[0])) {
        wb(s, at + k, b);
    }
}

/// The text at `at`, up to its end.
fn text_at(s: &State, at: u32) -> Vec<u8> {
    (at..).map(|a| byte(s, a)).take_while(|&b| b != 0).collect()
}

fn letters(most: usize) -> impl Strategy<Value = Vec<u8>> {
    prop_oneof![4 => prop::collection::vec(1u8..=255, 0..most), 1 => Just(b"~_".to_vec()), 1 => prop::collection::vec(prop::sample::select(b"~_%sd".to_vec()), 0..6)]
}

// ---- func_8003E1EC: a message ----

const MESSAGE: u32 = 0x800A_498C;

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1024))]

    #[test]
    fn func_8003E1EC(seed: u64, text in letters(0x130), none in prop::bool::weighted(0.1), seconds in prop_oneof![4 => 0.0f32..10.0, 1 => -1.0f32..0.0, 1 => prop::sample::select(vec![0.0f32, -0.0, f32::MIN_POSITIVE, 1.0e-45, f32::INFINITY])], marked: bool) {
        let mut s = state(seed);
        s.randomise_memory(seed ^ 0xE1EC, MESSAGE, 0x140);
        let text = if marked { [b"~_", &text[..]].concat() } else { text };
        put_text(&mut s, TEXT, &text);
        (s.ctx.gpr[A0], s.ctx.gpr[A1]) = (if none { 0 } else { sext(TEXT) }, sext(seconds.to_bits()));
        let after = run("func_8003E1EC", misc::func_8003E1EC, &s)?;
        if none || seconds <= 0.0 {
            prop_assert!((0..0x50).all(|k| word(&after, MESSAGE + 4 * k) == word(&s, MESSAGE + 4 * k)));
            return Ok(());
        }
        let mark = text.starts_with(b"~_");
        prop_assert_eq!([word(&after, 0x800A_4A90), word(&after, 0x800A_4A94)], [seconds.to_bits(), 1.0f32.to_bits()]);
        let said = &text[if mark { 2 } else { 0 }..];
        // (256 letters and more go on into the words after them.)
        if said.len() < 0x100 {
            prop_assert_eq!(text_at(&after, MESSAGE), said);
            prop_assert_eq!(word(&after, 0x800A_4A8C), u32::from(mark));
        }
    }
}

// ---- func_8003EA84: a text for the screen ----

/// The two lists: the count, the most, texts, places, colours.
const LISTS: [(u32, u32, u32, u32, u32); 2] = [(0x800A_4970, 0x40, 0x8011_4550, 0x8011_6550, 0x8011_6650), (0x800A_4978, 0x20, 0x8011_6750, 0x8011_8750, 0x8011_8850)];

#[derive(Clone, Debug)]
struct Text {
    seed: u64,
    counts: [u32; 2],
    place: [u32; 2],
    colour: [u32; 4],
    text: Vec<u8>,
    font: i32,
}

fn texts() -> BoxedStrategy<Text> {
    let count = |most: u32| prop_oneof![4 => 0..most, 1 => most - 1..most + 2, 1 => Just(0u32), 1 => any::<i32>().prop_map(|x| x.max(0) as u32)];
    (any::<u64>(), (count(0x40), count(0x20)), any::<[u32; 2]>(), any::<[u32; 4]>(), letters(0x60), prop_oneof![2 => 0i32..10, 1 => Just(-1i32), 1 => any::<i32>()])
        .prop_map(|(seed, counts, place, colour, text, font)| Text { seed, counts: [counts.0, counts.1], place, colour, text, font })
        .boxed()
}

/// The state with that text at [`TEXT`], the arguments `words` in registers and on the stack.
fn put_texts(c: &Text, words: &[u32]) -> State {
    let mut s = state(c.seed);
    s.randomise_memory(c.seed ^ 0xEA85, 0x8011_4550, 0x4400);
    for (l, n) in LISTS.iter().zip(c.counts) {
        wr(&mut s, l.0, n);
    }
    put_text(&mut s, TEXT, &c.text);
    for (k, &w) in words.iter().enumerate() {
        if k < 4 {
            s.ctx.gpr[A0 + k] = sext(w);
        } else {
            wr(&mut s, SP_AT + 4 * k as u32, w);
        }
    }
    s
}

/// One text more in the list, or none if it is full.
fn listed(s: &State, after: &State, c: &Text, over: bool, font: i32, colour: [u32; 4]) -> Result<(), TestCaseError> {
    let (count, most, texts, places, colours) = LISTS[usize::from(over)];
    let n = word(s, count);
    let other = LISTS[usize::from(!over)].0;
    prop_assert_eq!(word(after, other), word(s, other));
    if n >= most {
        prop_assert_eq!(word(after, count), n);
        prop_assert!((0x8011_4550..0x8011_8950).step_by(4).all(|a| word(after, a) == word(s, a)));
        return Ok(());
    }
    prop_assert_eq!(word(after, count), n + 1);
    let mark = if font >= 0 { format!("~f{font}").into_bytes() } else { vec![] };
    prop_assert_eq!(text_at(after, texts + 0x80 * n), [mark, c.text.clone()].concat());
    prop_assert_eq!(word(after, places + 4 * n), c.place[0] << 16 | c.place[1] & 0xFFFF);
    prop_assert_eq!(word(after, colours + 4 * n), u32::from_be_bytes(colour.map(|x| x as u8)));
    Ok(())
}

/// The formats write a font's number as the test does.
#[test]
fn func_8003EA84_formats() {
    let s = state(0);
    assert_eq!([0x800A_AB2C, 0x800A_AB34, 0x800A_AB38, 0x800A_AB40].map(|a| String::from_utf8(text_at(&s, a)).unwrap()), ["~f%d%s", "%s", "~f%d%s", "%s"]);
}

const WHITE: [u32; 4] = [255; 4];

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    #[test]
    fn func_8003EA84(c in texts(), over in prop_oneof![1 => Just(0u32), 1 => any::<u32>()]) {
        let s = put_texts(&c, &[&c.place[..], &c.colour, &[TEXT, c.font as u32, over]].concat());
        let after = run("func_8003EA84", misc::func_8003EA84, &s)?;
        listed(&s, &after, &c, over != 0, c.font, c.colour)?;
    }

    #[test]
    fn func_8003EC40(c in texts(), over: bool) {
        let s = put_texts(&c, &[&c.place[..], &c.colour, &[TEXT]].concat());
        let after = if over { run("func_8003EDD4", misc::func_8003EDD4, &s)? } else { run("func_8003EC40", misc::func_8003EC40, &s)? };
        listed(&s, &after, &c, over, -1, c.colour)?;
    }

    #[test]
    fn func_8003ECB0(c in texts(), over: bool) {
        let s = put_texts(&c, &[c.place[0], c.place[1], TEXT]);
        let after = if over { run("func_8003EE48", misc::func_8003EE48, &s)? } else { run("func_8003ECB0", misc::func_8003ECB0, &s)? };
        listed(&s, &after, &c, over, -1, WHITE)?;
    }

    #[test]
    fn func_8003ED14(c in texts(), over: bool) {
        let s = put_texts(&c, &[&[c.font as u32][..], &c.place, &c.colour, &[TEXT]].concat());
        let after = if over { run("func_8003EEB0", misc::func_8003EEB0, &s)? } else { run("func_8003ED14", misc::func_8003ED14, &s)? };
        listed(&s, &after, &c, over, c.font, c.colour)?;
    }

    #[test]
    fn func_8003ED74(c in texts(), over: bool) {
        let s = put_texts(&c, &[c.font as u32, c.place[0], c.place[1], TEXT]);
        let after = if over { run("func_8003EF14", misc::func_8003EF14, &s)? } else { run("func_8003ED74", misc::func_8003ED74, &s)? };
        listed(&s, &after, &c, over, c.font, WHITE)?;
    }
}

// ---- func_8000D130, func_8000C77C, func_8000D4E8, func_8000D89C: the debug menu's lines ----

const PAGE: u32 = 0x8009_B800;
const LINE: u32 = 0x8030_1000;
const VALUE: u32 = 0x8030_1100;
const NUMBER: u32 = 0x8030_1104;
const FLOAT: u32 = 0x8030_1108;
const POOL_LIST: u32 = 0x8030_2000;
const PODS: u32 = 0x8030_3000;
const PILOT: u32 = 0x8030_4000;

#[derive(Clone, Debug)]
struct Menu {
    seed: u64,
    line: u32,
    switches: u32,
    /// Three words that say on or off.
    on: [u32; 3],
    /// The test object's number; which of the pool's have it, and their flags.
    tag: u16,
    pods: [(bool, u16); 3],
    floats: [f32; 4],
}

fn menu() -> BoxedStrategy<Menu> {
    let on = || prop_oneof![1 => Just(0u32), 1 => any::<u32>()];
    (any::<u64>(), prop_oneof![6 => 0u32..18, 1 => any::<u32>()], any::<u32>(), (on(), on(), any::<u32>()).prop_map(|(a, b, c)| [a, b, c]), any::<u16>(), prop::array::uniform3((prop::bool::weighted(0.6), any::<u16>())), prop::array::uniform4(-1.0e5f32..1.0e5))
        .prop_map(|(seed, line, switches, on, tag, pods, floats)| Menu { seed, line, switches, on, tag, pods, floats })
        .boxed()
}

/// The menu's words, the pods, and which pod is the one under test.
fn put_menu(c: &Menu) -> (State, Option<u32>) {
    let mut s = state(c.seed);
    s.randomise_memory(c.seed ^ 0xD130, LINE, 0x110);
    s.randomise_memory(c.seed ^ 0xD131, PODS, 0x600);
    s.randomise_memory(c.seed ^ 0xD132, POOL_LIST, 0x100);
    for (a, v) in [(0x8009_B7D8, c.switches), (0x800A_52D4, c.on[0]), (0x800A_52D0, c.on[1]), (0x800D_697C, c.on[2]), (0x8009_B7D4, c.on[2]), (0x8009_B7D0, c.seed as u32), (0x8009_B7E0, sext(u32::from(c.tag)) as u16 as i16 as i32 as u32)] {
        wr(&mut s, a, v);
    }
    for (a, x) in [0x800A_5B64, 0x800A_5B68, 0x800A_5B54, 0x800A_5B58].into_iter().zip(c.floats) {
        wr(&mut s, a, x.to_bits());
    }
    let d = POOL_LIST + 0x40;
    for (a, v) in [(0x800A_2170, POOL_LIST), (POOL_LIST, d), (POOL_LIST + 4, 0), (d, u32::from_be_bytes(*b"Test")), (d + 8, 3), (d + 0xC, 0x200), (d + 0x10, PODS)] {
        wr(&mut s, a, v);
    }
    for (k, (own, flags)) in (0..).zip(c.pods) {
        let e = PODS + 0x200 * k;
        wr(&mut s, e + 4, u32::from(if own { c.tag } else { c.tag ^ 1 }) << 16 | u32::from(flags));
        let square = word(&s, e + 0x108) & 0x7FFF_FFFF;
        wr(&mut s, e + 0x108, if square >= 0x7F80_0000 { 2.25f32.to_bits() } else { square });
    }
    // The pilot of every one that may be it: `+0x1E70` is past the pool's small elements here.
    for k in 0..3 {
        wr(&mut s, PODS + 0x200 * k + 0x1E70, PILOT + 0x40 * k);
        wr(&mut s, PILOT + 0x40 * k + 0x18, PILOT + 0x100 + 0x40 * k);
        (wr(&mut s, PILOT + 0x114 + 0x40 * k, TEXT), wr(&mut s, PILOT + 0x118 + 0x40 * k, TEXT + 0x20));
    }
    (put_text(&mut s, TEXT, b"Anakin"), put_text(&mut s, TEXT + 0x20, b"Skywalker"));
    for (k, v) in [c.line, LINE, VALUE, NUMBER].into_iter().enumerate() {
        s.ctx.gpr[A0 + k] = sext(v);
    }
    wr(&mut s, SP_AT + 0x10, FLOAT);
    let test = (0..3u32).zip(c.pods).find(|(_, (own, flags))| *own && flags & 0x100 == 0).map(|(k, _)| PODS + 0x200 * k);
    (s, test)
}

/// What every line begins with, and its own number and float.
fn line_check(s: &State, after: &State, name: &str, chosen: u64, number: Option<u32>, float: f32) -> Result<(), TestCaseError> {
    prop_assert_eq!(after.ctx.gpr[V0], chosen);
    prop_assert_eq!((byte(after, VALUE), word(after, NUMBER)), (0, number.unwrap_or(-10_000i32 as u32)));
    prop_assert_eq!(word(after, FLOAT), float.to_bits(), "{}", f32::from_bits(word(after, FLOAT)));
    prop_assert_eq!(String::from_utf8(text_at(after, LINE)).unwrap(), name);
    let _ = s;
    Ok(())
}

fn name_at(s: &State, a: u32) -> String {
    String::from_utf8(text_at(s, a)).unwrap()
}

fn rf(s: &State, a: u32) -> f32 {
    f32::from_bits(word(s, a))
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1024))]

    #[test]
    fn func_8000D130(c in menu()) {
        let c = Menu { line: if c.line < 18 { c.line % 11 } else { c.line }, ..c };
        let (s, test) = put_menu(&c);
        let after = run("func_8000D130", misc::func_8000D130, &s)?;
        let none = rf(&s, 0x800A_8608);
        let set = |bit: u32| c.switches >> bit & 1 != 0;
        let (name, float) = match c.line {
            0 => (0x800A_83B0, none),
            1 => (if !set(2) { 0x800A_83BC } else if c.on[0] == 0 { 0x800A_83D8 } else { 0x800A_83C4 }, none),
            2 if set(3) => (0x800A_83F4, c.floats[0] * 10.0),
            2 => (0x800A_83EC, none),
            3 if set(3) => (0x800A_840C, c.floats[1]),
            3 => (0x800A_8404, none),
            4 if set(3) => (0x800A_8420, c.floats[2]),
            4 => (0x800A_8418, none),
            5 if set(3) => (0x800A_8438, c.floats[3]),
            5 => (0x800A_8430, none),
            6 if set(4) => (if c.on[1] == 0 { 0x800A_8464 } else { 0x800A_8450 }, rf(&s, 0x800A_8630)),
            6 => (0x800A_8448, none),
            7 if set(5) => (if c.on[2] & 0x4000 == 0 { 0x800A_8494 } else { 0x800A_8480 }, rf(&s, 0x800A_8634)),
            7 => (0x800A_8478, none),
            8 if !set(1) => (0x800A_84A8, none),
            8 => (if test.is_some() { 0x800A_84B0 } else { LINE }, none),
            _ => (0x800A_84C4, none),
        };
        let chosen = u64::from(c.line < 9 && name != LINE);
        if name == LINE {
            // Nothing said.
            prop_assert_eq!([after.ctx.gpr[V0], word(&after, LINE).into()], [0, word(&s, LINE).into()]);
            return Ok(());
        }
        line_check(&s, &after, &name_at(&s, name), chosen, (c.line == 0).then_some(c.seed as u32), float)?;
    }

    #[test]
    fn func_8000C77C(c in menu()) {
        let (s, test) = put_menu(&c);
        let after = run("func_8000C77C", misc::func_8000C77C, &s)?;
        let Some(pod) = test else {
            prop_assert_eq!((after.ctx.gpr[V0], byte(&after, VALUE)), (0, 0));
            prop_assert_eq!([NUMBER, FLOAT, LINE].map(|a| word(&after, a)), [NUMBER, FLOAT, LINE].map(|a| word(&s, a)));
            return Ok(());
        };
        let names = [0x800A_82BC, 0x800A_82C8, 0x800A_82D8, 0x800A_82E8, 0x800A_82F8, 0x800A_8304, 0x800A_8314, 0x800A_8320, 0x800A_8330, 0x800A_833C, 0x800A_8348, 0x800A_8358, 0x800A_8364, 0x800A_8370, 0x800A_8380, 0x800A_8390];
        let (name, float) = match c.line {
            0 => (name_at(&s, 0x800A_82B0).replacen("%s", "Anakin", 1).replacen("%s", "Skywalker", 1), rf(&s, 0x800A_85A8)),
            16 => (name_at(&s, names[15]), rf(&s, pod + 0x108).sqrt()),
            15 => (name_at(&s, names[14]), rf(&s, pod + 0xA8)),
            k @ 1..=14 => (name_at(&s, names[k as usize - 1]), rf(&s, pod + 0x68 + 4 * k)),
            _ => (name_at(&s, 0x800A_83A0), -0.0),
        };
        line_check(&s, &after, &name, u64::from(c.line <= 16), None, float)?;
    }

    #[test]
    fn func_8000D4E8(c in menu()) {
        let c = Menu { line: if c.line < 18 { c.line % 6 } else { c.line }, ..c };
        let (s, _) = put_menu(&c);
        let after = run("func_8000D4E8", misc::func_8000D4E8, &s)?;
        let (name, chosen) = match c.line {
            0 => (0x800A_84D4, 1),
            1 => (0x800A_84E8, 1),
            2 => (0x800A_84E0, 1),
            3 if c.on[2] as i32 > 0 => (0x800A_84F8, 1),
            3 => (0x800A_8508, 0),
            _ => (0x800A_8518, 0),
        };
        line_check(&s, &after, &name_at(&s, name), chosen, None, rf(&s, 0x800A_8638))?;
    }

    /// The page's own, or on no page what the stack holds.
    #[test]
    fn func_8000D89C(c in menu(), page in prop_oneof![5 => 0u32..4, 1 => any::<u32>()]) {
        let (mut s, _) = put_menu(&c);
        wr(&mut s, PAGE, page);
        let after = run("func_8000D89C", misc::func_8000D89C, &s)?;
        if page > 2 {
            prop_assert_eq!(after.ctx.gpr[V0], sext(word(&s, SP_AT - 4)));
            prop_assert_eq!(word(&after, LINE), word(&s, LINE));
            return Ok(());
        }
        let own: (&str, RecompFn) = [("func_8000D130", misc::func_8000D130 as RecompFn), ("func_8000C77C", misc::func_8000C77C), ("func_8000D4E8", misc::func_8000D4E8)][page as usize];
        let alone = run(own.0, own.1, &s)?;
        prop_assert_eq!(after.ctx.gpr[V0], alone.ctx.gpr[V0]);
        prop_assert!((LINE..LINE + 0x110).step_by(4).all(|a| word(&after, a) == word(&alone, a)));
    }
}

// ---- func_8000DA78: the debug menu, all of it ----

const CHOSEN: u32 = 0x8009_B7DC;
const KEYS: u32 = 0x800D_7700;
const CODE: u32 = 0x8009_B7D4;
const KEPT: u32 = 0x8009_B7F4;
const HOLD: u32 = 0x8009_B7E8;
const TIMES: u32 = 0x800D_5710;
const FADE: u32 = 0x800D_7740;

#[derive(Clone, Debug)]
struct Shown {
    menu: Menu,
    page: u32,
    line: u32,
    keys: u32,
    code: i32,
    counts: [u32; 2],
    fade: f32,
    hold: Option<[i32; 2]>,
    tuned: [u32; 2],
    depth: u32,
    players: u32,
}

fn shown_menu() -> BoxedStrategy<Shown> {
    let keys = prop_oneof![3 => Just(0u32), 12 => prop::sample::select(vec![4u32, 0x4000, 8, 0x8000, 0x20, 0x2000, 1, 0x10, 0x1000, 0x400, 0x800, 0x200, 2]), 2 => any::<u32>()];
    let count = |most: u32| prop_oneof![5 => 0u32..4, 1 => 0..most + 2];
    let fade = prop_oneof![5 => Just(1.0f32), 1 => 1.0f32..3.0, 2 => 0.0f32..1.0, 1 => Just(0.0f32), 1 => -1.0f32..0.0];
    (
        (menu(), 0u32..3, prop_oneof![6 => 0u32..12, 1 => 0u32..30], keys, prop_oneof![1 => Just(0i32), 3 => -4i32..2, 1 => any::<i32>()]),
        ([count(0x40), count(0x20)], fade, prop::option::weighted(0.1, prop::array::uniform2(-1i32..12)), [prop_oneof![1 => Just(0u32), 1 => any::<u32>()], prop_oneof![1 => Just(0u32), 1 => any::<u32>()]], 0u32..3, 0u32..3),
    )
        .prop_map(|((menu, page, line, keys, code), (counts, fade, hold, tuned, depth, players))| Shown { menu, page, line, keys, code, counts, fade, hold, tuned, depth, players })
        .boxed()
}

fn put_shown(c: &Shown) -> State {
    let (mut s, _) = put_menu(&c.menu);
    s.randomise_memory(c.menu.seed ^ 0xDA78, 0x8011_4550, 0x4400);
    s.randomise_memory(c.menu.seed ^ 0x2BE0, 0x8012_0C30, 0x10);
    for (a, v) in [
        (PAGE, c.page),
        (CHOSEN, c.line),
        (KEYS, c.keys),
        (KEYS + 4, c.keys.rotate_left(7)),
        (CODE, c.code as u32),
        (LISTS[0].0, c.counts[0]),
        (LISTS[1].0, c.counts[1]),
        (FADE, c.fade.to_bits()),
        (HOLD, u32::from(c.hold.is_some())),
        (TIMES, c.hold.map_or(0, |h| h[0] as u32)),
        (TIMES + 4, c.hold.map_or(0, |h| h[1] as u32)),
        (0x8009_B808, c.tuned[0]),
        (0x8009_B80C, c.tuned[1]),
        (0x800D_578C, c.depth),
        (0x800D_5718, 0),
        (0x800D_571C, 1),
        (0x800D_5720, 2),
        (KEPT, 1),
        (KEPT + 4, 3),
        (KEPT + 8, 2),
        (0x800A_52BC, c.players),
        (0x800A_26F4, 0),
        // (The random numbers have been begun: a byte.)
        (0x800A_6770, 0x100_0000),
    ] {
        wr(&mut s, a, v);
    }
    // (Numbers to be written, not NaN.)
    for a in (0..3).flat_map(|k| (0x60..0x110).step_by(4).map(move |off| PODS + 0x200 * k + off)) {
        let v = word(&s, a);
        wr(&mut s, a, if v & 0x7F80_0000 == 0x7F80_0000 { v ^ 0x4000_0000 } else { v });
    }
    // (An end for the values the frame held.)
    s.randomise_memory(c.menu.seed ^ 0xDA79, SP_AT - 0x400, 0x400);
    s
}

/// The menu's line `k`, by its own function's C, if there is one.
fn line_of(s: &State, k: u32) -> Option<(Vec<u8>, Vec<u8>)> {
    let mut w = s.clone();
    w.ctx.gpr[SP] = sext(SP_AT - 0x1000);
    for (r, v) in [(A0, k), (A1, LINE), (A2, VALUE), (A3, NUMBER)] {
        w.ctx.gpr[r] = sext(v);
    }
    wr(&mut w, SP_AT - 0x1000 + 0x10, FLOAT);
    w.run(game::imports::func_8000D89C);
    if w.ctx.gpr[V0] == 0 {
        return None;
    }
    let name = text_at(&w, LINE);
    let (number, float) = (word(&w, NUMBER) as i32, f64::from(rf(&w, FLOAT)));
    let more = if float > -9999.99 {
        // (Written by the game.)
        wr(&mut w, SP_AT - 0x1000 + 0x10, (float.to_bits() >> 32) as u32);
        wr(&mut w, SP_AT - 0x1000 + 0x14, float.to_bits() as u32);
        put_text(&mut w, TEXT + 0x100, b"");
        for (r, v) in [(A0, TEXT + 0x200), (A1, 0x800A_8530), (A2, TEXT + 0x100)] {
            w.ctx.gpr[r] = sext(v);
        }
        w.run(game::imports::func_8008A6B4);
        text_at(&w, TEXT + 0x200)[2..].to_vec()
    } else if number >= -9999 {
        format!(": {number}\n").into_bytes()
    } else {
        b"\n".to_vec()
    };
    Some(([b"~s", &name[..], &more].concat(), text_at(&w, VALUE)))
}

fn lines_from(s: &State, after: &State, over: bool) -> Vec<(Vec<u8>, [i16; 2], u32)> {
    let (count, _, texts, places, colours) = LISTS[usize::from(over)];
    (word(s, count)..word(after, count)).map(|n| (text_at(after, texts + 0x80 * n), [(word(after, places + 4 * n) >> 16) as i16, word(after, places + 4 * n) as i16], word(after, colours + 4 * n))).collect()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2048))]

    #[test]
    fn func_8000DA78(c in shown_menu()) {
        let s = put_shown(&c);
        let after = run("func_8000DA78", misc::func_8000DA78, &s)?;
        if let Some([times, left]) = c.hold {
            let over = left <= 1;
            prop_assert_eq!([TIMES, TIMES + 4, HOLD].map(|a| word(&after, a) as i32), [times + i32::from(over), if over { 10 } else { left - 1 }, i32::from(!over || times < 3)]);
            prop_assert_eq!((lines_from(&s, &after, false), lines_from(&s, &after, true)), (vec![], vec![]));
            prop_assert_eq!(word(&after, CHOSEN), c.line);
            return Ok(());
        }
        prop_assert_eq!(word(&after, 0x8009_B808), if c.page != 2 && c.tuned[1] == 0 { 1 } else { c.tuned[0] });
        // The code.
        let steps = [0x1000u32, 0x800, 0x2000, 0x400];
        let code = if c.menu.switches & 1 == 0 || c.code > 0 || c.keys == 0 {
            c.code
        } else if (-3..=0).contains(&c.code) && c.keys == steps[-c.code as usize] {
            if c.code == -3 { 1 } else { c.code - 1 }
        } else {
            0
        };
        // Which line, and page.
        let (now, page) = (word(&after, CHOSEN), word(&after, PAGE));
        prop_assert_eq!(word(&after, KEPT + 4 * page), now);
        let mut w = s.clone();
        wr(&mut w, CODE, code as u32);
        let lines = |s: &State| (0..24).take_while(|&k| line_of(s, k).is_some()).count() as u32;
        let want = match c.keys {
            _ if c.fade < 1.0 => Some(c.line),
            0 => Some(c.line),
            4 | 0x4000 if c.page != 2 => Some(if c.line > 0 { c.line - 1 } else { lines(&w).wrapping_sub(1) }),
            8 | 0x8000 if c.page != 2 => Some(if line_of(&w, c.line + 1).is_some() { c.line + 1 } else { 0 }),
            0x4000 if c.players < 2 => Some(c.line.saturating_sub(1)),
            0x8000 if c.players < 2 => Some(if line_of(&w, c.line + 1).is_some() { c.line + 1 } else { c.line }),
            0x20 | 0x10 | 0x1000 | 0x2000 | 0x400 | 0x800 => Some(c.line).filter(|_| c.page != 2),
            _ => None,
        };
        if let Some(line) = want {
            prop_assert_eq!((now, page), (line, c.page));
        }
        if c.keys == 0x200 && c.page != 2 && c.fade >= 1.0 && word(&s, 0x800A_26F8) == 0 {
            prop_assert_eq!(word(&after, 0x800A_26F4), 3);
        }
        prop_assert_eq!(word(&after, CODE), code as u32);
        // What is drawn.
        let mut r = s.clone();
        r.ctx.gpr[SP] = sext(SP_AT - 0x1000);
        r.run(game::imports::func_80082BE0);
        let flicker = (f64::from(r.ctx.gpr[V0] as i32 as f32 / 2_147_483_648.0) * 0.25 + 0.75) as f32;
        let (mut first, mut over) = (vec![], vec![]);
        for k in 0..24u32 {
            let Some((text, value)) = line_of(&after, k) else { continue };
            let j = k as i16;
            let (x, y) = if page != 2 { if k < 12 { (25, 14 * j + 20) } else { (165, 14 * j - 120) } } else { (160, 66 + if code <= 0 { 17 } else { 12 } * j) };
            if page != 2 {
                let by = if k == now { [0, 255, 55, 255] } else { [255; 4] };
                first.push(([b"~f4", &text[..]].concat(), [x, y], u32::from_be_bytes(by)));
            } else if c.fade > 0.0 {
                let by = if k == now { [255.0f32, 250.0, 50.0].map(|x| x * flicker) } else { [170.0, 160.0, 0.0] };
                let by = [by[0], by[1], by[2], 255.0 * c.fade].map(|x| x as u32 as u8);
                over.push((text, [x, y], u32::from_be_bytes(by)));
            }
            if k == now && !value.is_empty() {
                for _ in 0..if page != 2 { 2 } else { 1 } {
                    first.push(([b"~s", &value[..], b"\n"].concat(), [x + 130, y - 30], 0x00FF_80FF));
                }
            }
        }
        first.truncate(0x40u32.saturating_sub(c.counts[0]) as usize);
        over.truncate(0x20u32.saturating_sub(c.counts[1]) as usize);
        prop_assert_eq!((lines_from(&s, &after, false), lines_from(&s, &after, true)), (first, over));
    }
}

// ---- func_8002FB90: the heap told of ----

const CURSORS: u32 = 0x800D_9DD8;

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// The last text stays on the stack; the last cursor is below the end.
    #[test]
    fn func_8002FB90(seed: u64, levels in 0u32..9, on in prop_oneof![1 => Just(0u32), 2 => any::<u32>()], end in prop_oneof![1 => 0x8030_0000u32..0x8080_0000, 1 => any::<u32>()], below in 1u32..0x1000) {
        let mut s = state(seed);
        s.randomise_memory(seed ^ 0xFB90, CURSORS, 0x30);
        let end = end.max(below);
        for k in 0..=levels {
            let x = word(&s, CURSORS + 4 * k) | 1;
            wr(&mut s, CURSORS + 4 * k, x);
        }
        (wr(&mut s, CURSORS + 4 * levels, end - below), wr(&mut s, CURSORS + 4 * levels + 4, 0));
        // (A last cursor of 0 but for the first is none.)
        prop_assume!(levels == 0 || end != below);
        (wr(&mut s, 0x800D_9DBC, end), wr(&mut s, 0x800A_285C, on));
        let after = run("func_8002FB90", misc::func_8002FB90, &s)?;
        if on != 0 && levels > 0 {
            let format = name_at(&s, 0x800A_9FD0);
            prop_assert_eq!(name_at(&after, SP_AT - 0x80 + 0x34), format.replacen("%d", &levels.to_string(), 1));
        }
    }
}
