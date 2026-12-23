//! Depth 9, game::misc: a page of the junkyard (func_8002A7D4), the parts of a pod (func_80047DB0), one of the shop
//! (func_80029D38), the best time on a page of the menus (func_8002D048), a time
//! in white (func_8003EF78). Recompiled C vs Rust with the callees as C, and which pictures are on, where and in which
//! colours, and what the list of texts gets, stated beside. What the ROM holds is read from baserom.z64 (at test time).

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

/// The text at `at`, up to its end.
fn text_at(s: &State, at: u32) -> Vec<u8> {
    (at..).map(|a| byte(s, a)).take_while(|&b| b != 0).collect()
}


fn half(s: &State, a: u32) -> i16 {
    (word(s, a & !3) >> (16 - 8 * (a & 2))) as i16
}

/// The list of the texts: how many, texts, places, colours.
const COUNT: u32 = 0x800A_4970;
const TEXTS: u32 = 0x8011_4550;
const PLACES: u32 = 0x8011_6550;
const COLOURS: u32 = 0x8011_6650;

/// A state with `count` texts already, and the arguments `words` in registers and on the stack.
fn put(seed: u64, count: u32, words: &[u32]) -> State {
    let mut s = state(seed);
    wr(&mut s, COUNT, count);
    // (The random numbers have been begun.)
    wb(&mut s, 0x800A_6770, 1);
    s.randomise_memory(seed ^ 0x2BE0, 0x8012_0C30, 0x10);
    for (k, &w) in words.iter().enumerate() {
        if k < 4 {
            s.ctx.gpr[A0 + k] = sext(w);
        } else {
            wr(&mut s, SP_AT + 4 * k as u32, w);
        }
    }
    s
}

/// What was added to the list: text, place, colour.
type Shown = (Vec<u8>, [i16; 2], u32);

fn shown(s: &State, after: &State) -> Vec<Shown> {
    (word(s, COUNT)..word(after, COUNT)).map(|n| (text_at(after, TEXTS + 0x80 * n), [0, 2].map(|k| half(after, PLACES + 4 * n + k)), word(after, COLOURS + 4 * n))).collect()
}

fn colour(c: [u32; 4]) -> u32 {
    u32::from_be_bytes(c.map(|x| x as u8))
}

fn float(s: &State, a: u32) -> f32 {
    f32::from_bits(word(s, a))
}

fn wh(s: &mut State, a: u32, v: u16) {
    s.rdram.mem().write_u16(a, v);
}

/// The pictures: 0x20 bytes each.
const RECORDS: u32 = 0x800D_2190;

fn put_pictures(s: &mut State, seed: u64) {
    s.randomise_memory(seed ^ 0xA920, RECORDS, 0x20 * 0x180);
    for id in 0..0x180 {
        wr(s, RECORDS + 0x20 * id + 0x1C, 0);
    }
}

/// Whether a picture is on, its place, its colour.
type Picture = (bool, [i16; 2], u32);

fn picture(s: &State, id: u32) -> Picture {
    let r = RECORDS + 0x20 * id;
    (word(s, r + 0x14) & 0x20 != 0, [half(s, r), half(s, r + 2)], word(s, r + 0x18))
}

const MENU: u32 = 0x8030_1000;

/// A text of the ROM with `%d` or `%s` filled in.
fn filled(s: &State, at: u32, by: &str) -> Vec<u8> {
    let t = String::from_utf8(text_at(s, at)).unwrap();
    t.replace("%d", by).replace("%s", by).into_bytes()
}

/// The texts of a time, by its own function's C.
fn time_shown(s: &State, [x, y]: [i16; 2], time: f32, [r, g, b, a]: [u32; 4], right: u32) -> Vec<Shown> {
    let mut w = s.clone();
    let sp = SP_AT - 0x400;
    for (reg, v) in [(SP, sp), (A0, x as i32 as u32), (A1, y as i32 as u32), (A2, time.to_bits()), (A3, r)] {
        w.ctx.gpr[reg] = sext(v);
    }
    for (k, v) in (0..).zip([g, b, a, right]) {
        wr(&mut w, sp + 0x10 + 4 * k, v);
    }
    w.run(game::imports::func_8003EFDC);
    shown(s, &w)
}

fn time() -> impl Strategy<Value = f32> {
    prop_oneof![3 => 20.0f32..70.0, 2 => 0.0f32..700.0, 1 => 3500.0f32..3700.0, 1 => prop::sample::select(vec![0.0f32, 60.0, 600.0, 3599.0, 3599.99, 3600.0])]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1024))]

    #[test]
    fn func_8003EF78(seed: u64, n in 0u32..66, at: [u32; 2], time in time(), right in prop_oneof![3 => 0u32..3, 1 => any::<u32>()]) {
        let s = put(seed, n, &[at[0], at[1], time.to_bits(), right]);
        let after = run("func_8003EF78", misc::func_8003EF78, &s)?;
        prop_assert_eq!(shown(&s, &after), time_shown(&s, at.map(|x| x as i16), time, [0xFF; 4], right));
    }

    #[test]
    fn func_8002D048(
        (seed, n) in (any::<u64>(), prop_oneof![6 => Just(3u32), 1 => 0u32..66]),
        at in prop::array::uniform2(prop_oneof![4 => -100i16..400, 1 => any::<i16>()]),
        light in prop_oneof![4 => 0.0f32..256.0, 1 => 0.0f32..2000.0],
        which in prop_oneof![2 => Just(0u8), 2 => Just(3u8), 1 => any::<u8>()],
        (track, mirrored) in (prop_oneof![5 => 0u8..25, 1 => Just(0xFFu8)], 0u8..2),
        times in [time(), time()],
    ) {
        let mut s = put(seed, n, &[MENU, at[0] as i32 as u32, at[1] as i32 as u32, light.to_bits(), seed as u32, (seed >> 32) as u32 & !0xFF | u32::from(which)]);
        s.randomise_memory(seed ^ 0xD048, MENU, 0x80);
        s.randomise_memory(seed ^ 0xD049, 0x8011_3680, 0x800);
        (wb(&mut s, MENU + 0x5D, track), wb(&mut s, MENU + 0x6E, mirrored));
        let of = 2u32.wrapping_mul(track as i8 as i32 as u32).wrapping_add(u32::from(mirrored));
        let lap = which == 3;
        (wr(&mut s, 0x8011_3744u32.wrapping_add(of.wrapping_mul(4)), times[0].to_bits()), wr(&mut s, 0x8011_380Cu32.wrapping_add(of.wrapping_mul(4)), times[1].to_bits()));
        let name = (if lap { 0x8011_396Au32 } else { 0x8011_38D4 }).wrapping_add(of.wrapping_mul(3));
        for k in 0..3 {
            wb(&mut s, name + k, b'A' + (seed >> (8 * k)) as u8 % 26);
        }
        let after = run("func_8002D048", misc::func_8002D048, &s)?;
        let by = [0x32, 0xFF, 0xFF, light as u32 & 0xFF];
        let [x, y] = at;
        let mut said = vec![];
        if let Some(a) = match which { 0 => Some(0x800A_9898), 3 => Some(0x800A_98AC), _ => None } {
            said.push((text_at(&s, a), at, colour(by)));
        }
        let y = y.wrapping_add(7);
        let time = times[usize::from(lap)];
        // (The list is empty for the time's own C.)
        let mut empty = s.clone();
        wr(&mut empty, COUNT, 0);
        if time < float(&s, if lap { 0x800A_9EEC } else { 0x800A_9EE8 }) {
            said.extend(time_shown(&empty, [x, y], time, by, 1));
            let mut w = empty.clone();
            w.ctx.gpr[SP] = sext(SP_AT - 0x400);
            w.ctx.fpr[12].set_fl((i32::from(x) + 0x13) as f32);
            w.ctx.fpr[14].set_fl((i32::from(at[1]) + 7) as f32);
            (w.ctx.gpr[A2], w.ctx.gpr[A3]) = (sext(light.to_bits()), sext(name));
            w.run(game::imports::func_80022798);
            said.extend(shown(&empty, &w));
        } else {
            said.push((text_at(&s, if lap { 0x800A_98D0 } else { 0x800A_98BC }), [x, y], colour(by)));
        }
        said.truncate(0x40u32.saturating_sub(n) as usize);
        prop_assert_eq!(shown(&s, &after), said);
    }
}

/// The figure 0 that turns before the camera (func_8004A36C), there or not, and the camera.
fn put_turning(s: &mut State, seed: u64) {
    const CAMERA: u32 = 0x8011_8D60;
    const LIST: u32 = 0x8030_2000;
    s.randomise_memory(seed ^ 0xA36D, LIST, 0x200);
    s.randomise_memory(seed ^ 0xA36E, CAMERA, 0x40);
    (wr(s, 0x8011_A654, LIST), wr(s, LIST, if seed & 3 != 0 { LIST + 0x100 } else { 0 }));
    let by = |k: u32| f32::from((seed >> (7 * k)) as u8) - 128.0;
    for k in 0..3 {
        (wr(s, CAMERA + 0x30 + 4 * k, by(k).to_bits()), wr(s, 0x8011_8E50 + 4 * k, by(k + 3).to_bits()));
    }
    wr(s, 0x800A_4B50, by(6).to_bits());
}

// ---- func_8002A7D4: a droid is offered ----

const SLIDES: u32 = 0x800D_6CC0;
const CHOICE: u32 = 0x800D_6CC4;
const MONEY: u32 = 0x8011_3E78;
const PRESSED: u32 = 0x800A_4BA4;

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1024))]

    #[test]
    fn func_8002A7D4(
        (seed, n) in (any::<u64>(), prop_oneof![6 => Just(3u32), 1 => 0u32..66]),
        slides in prop_oneof![3 => -300.0f32..20.0, 2 => Just(20.0f32), 1 => 19.0f32..21.0],
        frame in prop_oneof![2 => Just(1u16), 1 => Just(0u16), 1 => any::<u16>()],
        choice in prop_oneof![4 => 0u16..2, 1 => any::<u16>()],
        money in prop_oneof![2 => 0i32..1000, 2 => 1000i32..100_000, 1 => 999i32..1001, 1 => any::<i32>()],
        (players, keys) in (0u8..5, prop::array::uniform4(prop_oneof![2 => Just(0u32), 1 => Just(0x4000u32), 1 => Just(0x8000u32), 1 => any::<u32>()])),
    ) {
        let mut s = put(seed, n, &[MENU]);
        // (The random numbers have been begun; no sound is on.)
        (wb(&mut s, 0x800A_6770, 1), wr(&mut s, 0x8009_A2B8, 0));
        put_pictures(&mut s, seed);
        s.randomise_memory(seed ^ 0xA7D4, MENU, 0x80);
        (wr(&mut s, MENU + 8, seed as u32 % 12), wr(&mut s, MENU + 0x10, (seed >> 8) as u32 % 4), wb(&mut s, MENU + 0x70, players));
        for (a, v) in [(SLIDES, slides.to_bits()), (MONEY, money as u32), (0x800A_4B54, 0.3f32.to_bits())] {
            wr(&mut s, a, v);
        }
        (wh(&mut s, 0x800A_4BC0, frame), wh(&mut s, CHOICE, choice));
        for (k, v) in (0..).zip(keys) {
            wr(&mut s, PRESSED + 4 * k, v);
        }
        put_turning(&mut s, seed);
        let after = run("func_8002A7D4", misc::func_8002A7D4, &s)?;
        let down = (slides - 5.0) as i32 as i16;
        let (blue, green) = ([0x32, 0xFF, 0xFF], [0xA3, 0xBE, 0x11]);
        let by = |c: [u32; 3], a: u32| colour([c[0], c[1], c[2], a]);
        for id in 0x6F..0x81 {
            let want = match id {
                0x7C => (true, [0xAE, down], by(green, 0xFE)),
                0x7E => (true, [0xB2, down + 0x14], by(blue, 0xFE)),
                0x79 => (true, [0xBE, down + 0x17], by(blue, 0xFE)),
                0x73 => (true, [0xC2, down + 0x68], by(blue, 0xFE)),
                0x71 => (true, [0xDB, down + 0x7C], by(blue, 0xFE)),
                0x72 => (true, [0xDB, down + 0x89], by(blue, 0xFE)),
                _ => picture(&s, id),
            };
            let got = picture(&after, id);
            // (The pictures 0x7F and 0x80 get the colour of a line chosen in a menu of the kind 3.)
            let want = if matches!(id, 0x7F | 0x80) { (want.0, want.1, got.2) } else { want };
            prop_assert_eq!(got, want, "{:#X}", id);
        }
        // The texts; the two lines have their own function's colours.
        let price = filled(&s, 0x800A_97DC, &String::from_utf8(filled(&s, 0x800A_97D4, "1000")).unwrap());
        let cost = filled(&s, 0x800A_97E4, &String::from_utf8(text_at(&s, 0x800A_97EC)).unwrap());
        let mut said = vec![(text_at(&s, 0x800A_975C), [0xC1, down + 0x1A], Some(by(blue, 0xFE)))];
        for (a, dy) in [(0x800A_9770, 0x1E), (0x800A_9790, 0x26), (0x800A_97B0, 0x2E)] {
            said.push((text_at(&s, a), [0x63, down + dy], Some(by(blue, 0xFF))));
        }
        said.push((price, [0x114, down + 0x6B], Some(by(blue, 0xFE))));
        said.push((cost, [0xC4, down + 0x6B], Some(by(blue, 0xFE))));
        said.push((text_at(&s, 0x800A_97F4), [0xFC, down + 0x7E], None));
        said.push((text_at(&s, 0x800A_97FC), [0xFC, down + 0x7E + 0xD], None));
        said.push((text_at(&s, 0x800A_9808), [0xFE, down + 0xA5], Some(by(green, 0xFE))));
        let has = filled(&s, 0x800A_9814, &money.to_string());
        said.push((has.clone(), [0x122, down + 0xB4], Some(by(blue, 0xFE))));
        if money < 1000 {
            said.push((has, [0x122, down + 0xB4], Some(by([0xFF, 0, 0], 0xFE))));
        }
        said.truncate(0x40u32.saturating_sub(n) as usize);
        let got = shown(&s, &after);
        prop_assert_eq!(got.len(), said.len());
        for (g, w) in got.iter().zip(&said) {
            prop_assert_eq!((&g.0, g.1), (&w.0, w.1));
            prop_assert!(w.2.is_none_or(|c| c == g.2));
        }
        // The choice: with too little money it stays with no.
        let turns = keys.iter().take(usize::from(players)).filter(|&&k| k & 0xC000 != 0).count();
        let want = if money < 1000 { 1 } else { (0..turns).fold(choice, |c, _| u16::from(c == 0)) };
        prop_assert_eq!(half(&after, CHOICE) as u16, want);
    }
}

// ---- func_80029D38: a part is offered ----

const OFFERED: u32 = 0x8011_98A8;
const OWN: u32 = 0x8011_A050;
const KINDS: u32 = 0x800A_2DE0;
const COST: u32 = 0x800D_6CCC;
const GIVEN: u32 = 0x800D_6CC8;

/// The pictures of a gauge, by its own function's C.
fn gauge(s: &State, words: [u32; 7]) -> State {
    let mut w = s.clone();
    w.ctx.gpr[SP] = sext(SP_AT - 0x400);
    for (k, &v) in words.iter().enumerate() {
        if k < 4 {
            w.ctx.gpr[A0 + k] = sext(v);
        } else {
            wr(&mut w, SP_AT - 0x400 + 4 * k as u32, v);
        }
    }
    w.run(game::imports::func_80047A78);
    w
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1024))]

    #[test]
    fn func_80029D38(
        (seed, n) in (any::<u64>(), prop_oneof![6 => Just(3u32), 1 => 0u32..66]),
        slides in prop_oneof![3 => -300.0f32..20.0, 2 => Just(20.0f32), 1 => 19.0f32..21.0],
        [there, comes, shown_yet] in prop::array::uniform3(prop::bool::weighted(0.8)),
        choice in prop_oneof![4 => 0u16..2, 1 => any::<u16>()],
        (money, cost, given) in prop_oneof![2 => (0i32..1000, 0i32..2000, 0i32..500), 1 => (0i32..2000, 0i32..1000).prop_map(|(cost, given)| (cost - given, cost, given)), 1 => any::<(i32, i32, i32)>()],
        keys in prop_oneof![2 => Just(0u32), 2 => Just(0x4000u32), 2 => Just(0x8000u32), 1 => any::<u32>()],
        (at, new, own) in (0u32..12, 0u32..35, 0u32..35),
    ) {
        let mut s = put(seed, n, &[MENU]);
        (wb(&mut s, 0x800A_6770, 1), wr(&mut s, 0x8009_A2B8, 0));
        put_pictures(&mut s, seed);
        s.randomise_memory(seed ^ 0x9D38, MENU, 0x80);
        (wr(&mut s, MENU + 8, seed as u32 % 12), wr(&mut s, MENU + 0x10, (seed >> 8) as u32 % 4));
        s.randomise_memory(seed ^ 0x9D39, OFFERED, 0x38 * 16);
        s.randomise_memory(seed ^ 0x9D3A, OWN, 0x38 * 8);
        s.randomise_memory(seed ^ 0x9D3B, 0x8011_3E60, 0x40);
        wb(&mut s, OFFERED + 0x38 * at, new as u8);
        let kind = u32::from(byte(&s, KINDS + 16 * new + 3));
        wb(&mut s, OWN + 0x38 * kind, own as u8);
        let switch = |on: bool| if on { seed as u32 | 1 } else { 0 };
        for (a, v) in [(SLIDES, slides.to_bits()), (MONEY, money as u32), (COST, cost as u32), (GIVEN, given as u32), (0x8011_A270, at), (0x800A_4B54, 0.3f32.to_bits()), (0x800A_21A4, switch(there)), (0x800A_4BEC, switch(comes)), (0x800A_4BC4, switch(shown_yet)), (PRESSED, keys)] {
            wr(&mut s, a, v);
        }
        wh(&mut s, CHOICE, choice);
        put_turning(&mut s, seed);
        let after = run("func_80029D38", misc::func_80029D38, &s)?;
        let on = (there || comes) && shown_yet;
        let [first, down] = [3.0, 5.0].map(|by| (slides - by) as i32 as i16);
        let (blue, green) = ([0x32, 0xFF, 0xFF], [0xA3, 0xBE, 0x11]);
        let by = |c: [u32; 3], a: u32| colour([c[0], c[1], c[2], a]);
        let paid = cost.wrapping_sub(given);
        let dear = money < paid;
        let pressed = on && there && keys & 0xC000 != 0;
        let begun = if on && dear { 1 } else { choice };
        prop_assert_eq!(half(&after, CHOICE) as u16, if pressed && !dear { u16::from(begun == 0) } else { begun });
        if !on {
            prop_assert_eq!(shown(&s, &after), vec![]);
        }
        let bar = |x: u32, y: i32, whole: u8, k: u32, w: f32, h: f32| [MENU, x, y as u32, (f32::from(whole) * float(&s, k)).to_bits(), 254.0f32.to_bits(), w.to_bits(), h.to_bits()];
        let bars = [
            bar(0x88, i32::from(first) + 0x11, byte(&s, OFFERED + 0x38 * at + 1), 0x800A_9E0C, 10.0, 41.0),
            bar(0xFF, i32::from(down) + 0x30, byte(&s, 0x8011_3E84 + kind), 0x800A_9E10, 7.0, 26.0),
        ];
        let w = if on { gauge(&gauge(&s, bars[0]), bars[1]) } else { s.clone() };
        let places = [
            (0x78, 0x1E, first, green), (0x75, 0x22, first + 4, blue), (0x7D, 0x21, first + 0x13, blue), (0x76, 0x2A, first + 0x10, blue), (0x77, 0x29, first + 0x1B, blue),
            (0x7C, 0xAE, down, green), (0x7A, 0xB3, down + 5, blue), (0x7E, 0xB2, down + 0x14, blue), (0x79, 0xBE, down + 0x17, blue), (0x7B, 0xD6, down + 0x28, blue),
            (0x73, 0xC2, down + 0x5D, blue), (0x74, 0xC2, down + 0x68, blue), (0x71, 0xDB, down + 0x7C, blue), (0x72, 0xDB, down + 0x89, blue),
        ];
        for id in 0x6F..0xA0 {
            let want = places.iter().find(|p| on && p.0 == id).map_or(picture(&w, id), |p| (true, [p.1, p.2], by(p.3, 0xFE)));
            let got = picture(&after, id);
            // (The pictures 0x7F and 0x80 get the colour of a line chosen in a menu of the kind 3.)
            let want = if matches!(id, 0x7F | 0x80) { (want.0, want.1, got.2) } else { want };
            prop_assert_eq!(got, want, "{:#X}", id);
        }
        if !on {
            return Ok(());
        }
        // The texts; the two lines have their own function's colours.
        let name = |k: u32| String::from_utf8(text_at(&s, word(&s, KINDS + 16 * k + 0xC))).unwrap();
        let text = |a: u32| String::from_utf8(text_at(&s, a)).unwrap();
        let number = |a: u32, x: i32| String::from_utf8(filled(&s, a, &x.to_string())).unwrap();
        let mut said = vec![
            (filled(&s, 0x800A_96BC, &name(new)), [0x56, first + 6], Some(by(blue, 0xFE))),
            (text_at(&s, 0x800A_96C8), [0x2C, first + 0x12], Some(by(blue, 0xFE))),
            (filled(&s, 0x800A_96D0, &cost.to_string()), [0x87, first + 0x12], Some(by(blue, 0xFE))),
            (text_at(&s, 0x800A_96D8), [0xB6, down + 6], Some(by(blue, 0xFE))),
            (filled(&s, 0x800A_96E4, &name(own)), [0xEE, down + 0x1A], Some(by(blue, 0xFE))),
            (filled(&s, 0x800A_96F0, &text(0x800A_96F8)), [0xC4, down + 0x60], Some(by(blue, 0xFE))),
            (filled(&s, 0x800A_9700, &text(0x800A_9708)), [0xC4, down + 0x6B], Some(by(blue, 0xFE))),
            (filled(&s, 0x800A_9718, &number(0x800A_9710, given)), [0x114, down + 0x60], Some(by(blue, 0xFE))),
            (filled(&s, 0x800A_9728, &number(0x800A_9720, paid)), [0x114, down + 0x6B], Some(by(blue, 0xFE))),
            (text_at(&s, 0x800A_9730), [0xFC, down + 0x7E], None),
            (text_at(&s, 0x800A_9738), [0xFC, down + 0x7E + 0xD], None),
            (text_at(&s, 0x800A_9744), [0xFE, down + 0xA5], Some(by(green, 0xFE))),
            (filled(&s, 0x800A_9750, &money.to_string()), [0x122, down + 0xB4], Some(by(blue, 0xFE))),
        ];
        if dear {
            said.push((filled(&s, 0x800A_9750, &money.to_string()), [0x122, down + 0xB4], Some(by([0xFF, 0, 0], 0xFE))));
        }
        said.truncate(0x40u32.saturating_sub(n) as usize);
        let got = shown(&s, &after);
        prop_assert_eq!(got.len(), said.len());
        for (g, w) in got.iter().zip(&said) {
            prop_assert_eq!((&g.0, g.1), (&w.0, w.1));
            prop_assert!(w.2.is_none_or(|c| c == g.2));
        }
    }
}

// ---- func_80047DB0: the parts of a pod ----

const LAST: u32 = 0x8011_A26C;
const CHOSEN: u32 = 0x800A_4BE8;
const TAKEN: u32 = 0x800A_4BB4;
const DIMS: u32 = 0x800A_4BF0;
const EYE: u32 = 0x8011_8D60;
/// The lists of the models, 0x10 bytes each, and the models.
const LISTS: u32 = 0x8030_2000;
const NODES: u32 = 0x8030_3000;

struct Parts {
    seed: u64,
    n: u32,
    kind: u32,
    dim: f32,
    taken: u32,
    last: i32,
    chosen: i32,
    there: u32,
    abilities: [(f32, Option<f32>); 7],
    turn: f32,
    places: [[f32; 3]; 8],
}

fn put_parts(&Parts { seed, n, kind, dim, taken, last, chosen, there, abilities, turn, places }: &Parts) -> State {
    let mut s = put(seed, n, &[MENU]);
    put_pictures(&mut s, seed);
    s.randomise_memory(seed ^ 0x7DB0, MENU, 0x80);
    s.randomise_memory(seed ^ 0x7DB1, 0x8011_3E60, 0x40);
    s.randomise_memory(seed ^ 0x7DB2, OWN, 0x38 * 8);
    put_turning(&mut s, seed);
    s.randomise_memory(seed ^ 0x7DB3, NODES, 0x1100);
    for (a, v) in [(MENU + 8, kind), (DIMS, dim.to_bits()), (TAKEN, taken), (LAST, last as u32), (CHOSEN, chosen as u32), (0x800A_4B50, turn.to_bits())] {
        wr(&mut s, a, v);
    }
    for (k, (now, then)) in (0..).zip(abilities) {
        (wr(&mut s, 0x8011_9858 + 4 * k, now.to_bits()), wr(&mut s, 0x8011_9878 + 4 * k, then.unwrap_or(now).to_bits()), wh(&mut s, 0x8011_9898 + 2 * k, 0));
    }
    for i in 0..8 {
        let list = LISTS + 0x400 + 0x10 * i;
        wr(&mut s, 0x8011_A740 + 4 * i, list);
        wr(&mut s, list, if there >> i & 1 != 0 { NODES + 0x200 * i } else { 0 });
        wr(&mut s, list + 0xC, if seed >> i & 1 != 0 { NODES + 0x200 * i + 0x100 } else { 0 });
        for (k, x) in (0..).zip(places[i as usize]) {
            wr(&mut s, OWN + 0x38 * i + 4 + 4 * k, x.to_bits());
        }
    }
    s
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1024))]

    #[test]
    fn func_80047DB0(
        (seed, n) in (any::<u64>(), prop_oneof![6 => Just(3u32), 1 => 0u32..66]),
        kind in prop_oneof![3 => Just(8u32), 1 => 0u32..20],
        dim in prop_oneof![5 => 0.0f32..0.5, 1 => Just(0.0f32), 1 => 0.38f32..0.41],
        taken in 0u32..20,
        (last, chosen) in (prop_oneof![4 => Just(7i32), 4 => 0i32..8, 1 => -2i32..0], prop_oneof![5 => 0i32..8, 1 => any::<i32>()]),
        there in 0u32..0x100,
        abilities in prop::array::uniform7((0.0f32..=1.0, prop_oneof![1 => Just(None), 2 => (0.0f32..=1.0).prop_map(Some)])),
        turn in -400.0f32..400.0,
        places in prop::array::uniform8([-50.0f32..50.0, -50.0f32..50.0, -50.0f32..50.0]),
    ) {
        let s = put_parts(&Parts { seed, n, kind, dim, taken, last, chosen, there, abilities, turn, places });
        let after = run("func_80047DB0", misc::func_80047DB0, &s)?;
        // The panel, by its own function's C.
        let mut w = s.clone();
        for (r, v) in [(SP, SP_AT - 0x400), (A0, MENU), (A1, 20.0f32.to_bits()), (A2, 135.0f32.to_bits())] {
            w.ctx.gpr[r] = sext(v);
        }
        w.run(game::imports::func_80046DC4);
        prop_assert_eq!(shown(&s, &after), shown(&s, &w));
        // The pictures and the bars.
        let light = (dim * 2.5 * 255.0).min(254.0);
        let by = |c: [u32; 3]| colour([c[0], c[1], c[2], light as u32]);
        let (blue, green) = (by([0x32, 0xFF, 0xFF]), by([0xA3, 0xBE, 0x11]));
        let mut want = vec![];
        for i in 0..=last {
            let (x, y) = (210 + 40 * (i as i16 & 1), 20 + 35 * (i as i16 >> 1));
            let end = i == last;
            want.push((0x5F + i as u32, (true, [x + 2, y + if end { 2 } else { 1 }], blue)));
            want.push((0x67 + i as u32, (true, [x, y], green)));
            if i == chosen {
                want.push(if end { (0x70, (true, [x - 5, y - 4], blue)) } else { (0x6F, (true, [x - 5, y - 7], blue)) });
            }
            if !end {
                let long = f32::from(byte(&s, 0x8011_3E84 + i as u32)) * float(&s, 0x800A_AF9C);
                w = gauge(&w, [MENU, x as u32 + 36, y as u32 + 2, long.to_bits(), light.to_bits(), 3.0f32.to_bits(), 30.0f32.to_bits()]);
            }
        }
        for id in 0x52..0xC0 {
            let had = want.iter().find(|p| p.0 == id).map_or(picture(&w, id), |p| p.1);
            prop_assert_eq!(picture(&after, id), had, "{:#X}", id);
        }
        // The models: where they are, and that they are seen.
        for i in 0..8u32 {
            let node = NODES + 0x200 * i;
            if there >> i & 1 == 0 || i as i32 > last {
                prop_assert!((0..0x80).all(|k| word(&after, node + 4 * k) == word(&s, node + 4 * k)));
                continue;
            }
            prop_assert_eq!(word(&after, node + 4) & 3, 3);
            let other = i as i32 == last && seed >> i & 1 != 0;
            prop_assert_eq!(word(&after, node + 0x104), if other { word(&s, node + 0x104) & !3 } else { word(&s, node + 0x104) });
            for k in 0..3 {
                let x = (0..3).fold(float(&after, EYE + 0x30 + 4 * k), |x, r| float(&after, EYE + 0x10 * r + 4 * k) * places[i as usize][r as usize] + x);
                prop_assert_eq!(float(&after, node + 0x40 + 4 * k), x);
            }
        }
    }
}

// ---- func_8004AE74: what lies over a page ----

/// Two nodes a place is taken from, and where such pairs are listed.
const PAIR: u32 = 0x8030_5000;
const MODELS: u32 = 0x8011_A508;

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1024))]

    #[test]
    fn func_8004AE74(
        (seed, n) in (any::<u64>(), prop_oneof![6 => Just(3u32), 1 => 0u32..66]),
        (on, kind, way) in (prop::bool::weighted(0.9), prop_oneof![5 => Just(8u32), 1 => 0u32..20], prop_oneof![2 => Just(1u32), 1 => 0u32..4]),
        (dim, since) in (prop_oneof![5 => 0.0f32..0.5, 1 => Just(0.0f32), 1 => -0.1f32..0.0], prop_oneof![2 => 5.0f32..9.0, 1 => Just(5.0f32), 1 => 0.0f32..5.0]),
        (last, chosen, there) in (prop_oneof![1 => Just(7i32), 1 => 0i32..8], 0i32..8, 0u32..0x100),
        (turn, places) in (-400.0f32..400.0, prop::array::uniform8([-50.0f32..50.0, -50.0f32..50.0, -50.0f32..50.0])),
        model in prop_oneof![1 => Just(None), 3 => (0u32..0x18).prop_map(Some)],
        (k, wait, clock, dt) in (0x14u32..0x20, prop_oneof![1 => Just(-1.0f32), 2 => 3.0f32..7.0], prop_oneof![1 => 0.0f32..7.0, 1 => Just(6.99f32)], 0.0f32..0.1),
        moves in prop_oneof![3 => Just(0u16), 1 => Just(1u16), 1 => 0u16..6],
        points in prop::array::uniform32(-500.0f32..500.0),
    ) {
        let mut s = put_parts(&Parts { seed, n, kind, dim, taken: 0, last, chosen, there, abilities: [(0.25, Some(0.5)); 7], turn, places });
        // The camera's matrices, the stack below, the nodes: points.
        let point = |i: u32| points[(i * 7 + i / 32) as usize % 32].to_bits();
        for i in 0..96 {
            (wr(&mut s, EYE + 4 * i, point(i)), wr(&mut s, SP_AT - 0x180 + 4 * i, point(i + 5)));
        }
        s.randomise_memory(seed ^ 0xAE74, PAIR, 0x300);
        for k in 0..8 {
            wr(&mut s, PAIR + 4 * k, PAIR + 0x100 + 0x100 * (seed >> (2 + k) & 1) as u32);
        }
        for i in 0..12 {
            (wr(&mut s, PAIR + 0x11C + 4 * i, point(i)), wr(&mut s, PAIR + 0x21C + 4 * i, point(i + 13)));
        }
        for i in 0..0x40 {
            wr(&mut s, MODELS + 4 * i, PAIR);
        }
        for (a, v) in [
            (MENU + 0x14, seed as u32 & !1 | u32::from(on)),
            (MENU + 0x10, way),
            (MENU + 0x34, k),
            (MENU + 0x40, model.unwrap_or(u32::MAX)),
            (0x800A_4BF4, since.to_bits()),
            (0x800A_2614, wait.to_bits()),
            (0x800A_2610, clock.to_bits()),
            (0x8012_0BF8, dt.to_bits()),
        ] {
            wr(&mut s, a, v);
        }
        (wb(&mut s, MENU + 0x72, (seed >> 20) as u8 % 23), wh(&mut s, 0x800A_4BC0, moves), wb(&mut s, 0x8011_3E7C, (seed >> 30) as u8 % 6));
        let after = run("func_8004AE74", misc::func_8004AE74, &s)?;
        let mut w = s.clone();
        let mut go = |f: RecompFn, args: &[u32]| {
            for (r, &v) in args.iter().enumerate() {
                w.ctx.gpr[A0 + r] = sext(v);
            }
            w.ctx.gpr[SP] = sext(SP_AT - 0x20);
            w.run(f);
            word(&w, MENU + 0x34)
        };
        if on {
            let mut k = k;
            if since >= 5.0 && kind == 8 {
                k = go(game::imports::func_8002AD70, &[MENU]);
            }
            if dim > 0.0 && kind == 8 {
                go(game::imports::func_8002B3C8, &[MENU, k]);
                if way == 1 {
                    go(game::imports::func_80047DB0, &[MENU]);
                }
            }
            if model.is_some() {
                go(game::imports::func_80033590, &[PAIR, MENU + 0x44]);
            }
        }
        let differs = (0x8000_0000..0x8080_0000u32).step_by(4).find(|&a| word(&after, a) != word(&w, a) && !(SP_AT - 0x800..SP_AT).contains(&a));
        prop_assert_eq!(differs.map(|a| (a, word(&after, a), word(&w, a))), None);
    }
}
