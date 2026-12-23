//! Depths 7 to 8, game::misc: what is shown in letters: a text at a place of the picture (func_8000E7F0),
//! times (func_8003F084, func_8003F1C0), (func_8003EFDC), a ground's kinds (func_800438BC), the credits (func_80051D2C), the
//! camera's place (func_800870D0), initials (func_80022798), the numbers and all else in the air (func_80010080, func_80011888). Recompiled C vs Rust with the callees as C, and
//! what the list of texts gets stated beside, by strings read from baserom.z64 (at test time).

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

fn some(most: usize) -> impl Strategy<Value = Vec<u8>> {
    prop::collection::vec(1u8..=255, 0..most)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1024))]

    #[test]
    fn func_8000E7F0(seed: u64, n in 0u32..66, place in prop_oneof![3 => [0u32..800, 0u32..600], 1 => any::<[u32; 2]>()], c: [u32; 4], text in some(0x60), size in prop_oneof![3 => prop::sample::select(vec![[320i16, 240], [640, 480], [512, 384], [400, 300]]), 1 => [1i16..2000, 1i16..2000]]) {
        let mut s = put(seed, n, &[&place[..], &c, &[TEXT]].concat());
        put_text(&mut s, TEXT, &text);
        wr(&mut s, 0x8011_4470, (size[0] as u32) << 16 | size[1] as u32);
        let after = run("func_8000E7F0", misc::func_8000E7F0, &s)?;
        let at = [0, 1].map(|k| (f32::from(place[k] as i16) / f32::from(size[k]) * [320.0f32, 240.0][k]) as i32 as i16);
        prop_assert_eq!(shown(&s, &after), if n < 0x40 { vec![(text, at, colour(c))] } else { vec![] });
    }

    /// Minutes only if there are any; as near as the parts are.
    #[test]
    fn func_8003F084(seed: u64, n in 0u32..66, place: [u32; 2], c: [u32; 4], text in prop_oneof![1 => Just(b"~r".to_vec()), 1 => some(0x40)], seconds in prop_oneof![2 => 0.0f32..60.0, 4 => 0.0f32..4000.0, 1 => (0u32..100, 1u32..10).prop_map(|(m, k)| (60 * m) as f32 - k as f32 * 0.001), 1 => (0u32..600_000).prop_map(|k| k as f32 / 100.0), 1 => -100.0f32..0.0], finer: bool) {
        prop_assume!(!text.contains(&b'%') && text.iter().all(|b| !b.is_ascii_digit()));
        let mut s = put(seed, n, &[&place[..], &[seconds.to_bits()], &c, &[TEXT]].concat());
        put_text(&mut s, TEXT, &text);
        let after = if finer { run("func_8003F1C0", misc::func_8003F1C0, &s)? } else { run("func_8003F084", misc::func_8003F084, &s)? };
        let had = shown(&s, &after);
        prop_assert_eq!(had.len(), usize::from(n < 0x40));
        let Some((said, at, by)) = had.first() else { return Ok(()) };
        prop_assert_eq!((*at, *by), (place.map(|x| x as i16), colour(c)));
        prop_assert!(said.starts_with(&text));
        let said = String::from_utf8(said[text.len()..].to_vec()).unwrap();
        if seconds >= 0.0 {
            let (minutes, rest) = said.split_once(':').unwrap_or(("0", &said));
            let (whole, part) = rest.split_once('.').unwrap();
            let digits = if finer { 3 } else { 2 };
            prop_assert_eq!((whole.len(), part.len(), said.contains(':')), (2, digits, minutes != "0"));
            let [m, s, p] = [minutes, whole, part].map(|x| f64::from(x.parse::<u32>().unwrap()));
            let parts = 10f64.powi(digits as i32);
            // QUIRK: where the parts are rounded up to a minute, the 60 seconds stay.
            let over = if s == 60.0 { 60.0 } else { 0.0 };
            let time = 60.0 * m + s + p / parts - over;
            prop_assert!((time - f64::from(seconds)).abs() <= 0.5 / parts + 1.0e-3, "{} {}", said, seconds);
            prop_assert!(s < 60.0 || p == 0.0 && m >= 1.0);
        }
    }

    #[test]
    fn func_800438BC(seed: u64, n in 0u32..66, none in prop::bool::weighted(0.05), bits in prop::collection::vec(0u32..32, 0..10)) {
        const O: u32 = 0x8030_1000;
        let mut s = put(seed, n, &[if none { 0 } else { O }]);
        let kinds = bits.iter().fold(0u32, |a, b| a | 1 << b);
        wr(&mut s, O + 0x2C, kinds);
        let after = run("func_800438BC", misc::func_800438BC, &s)?;
        // (The name of each is its format after the text so far.)
        let names: Vec<u8> = (0u32..19).filter(|&k| kinds >> if k == 18 { 29 } else { k } & 1 != 0).flat_map(|k| text_at(&s, 0x800A_ABA0 + 8 * k)[2..].to_vec()).collect();
        prop_assert_eq!(shown(&s, &after), if none || names.is_empty() || n >= 0x40 { vec![] } else { vec![(names, [20, 200], u32::MAX)] });
    }

    #[test]
    fn func_80022798(seed: u64, n in 0u32..66, [x, y] in [-400.0f32..800.0, -400.0f32..800.0], alpha in prop_oneof![6 => 0.0f32..256.0, 1 => -10.0f32..3.0e9], name in prop::array::uniform3(prop_oneof![9 => 1u8..=255, 1 => Just(0u8)])) {
        let mut s = put(seed, n, &[0, 0, alpha.to_bits(), TEXT]);
        s.ctx.fpr[12].set_fl(x);
        s.ctx.fpr[14].set_fl(y);
        for (k, &b) in (0..).zip(&name) {
            wb(&mut s, TEXT + k, b);
        }
        let after = run("func_80022798", misc::func_80022798, &s)?;
        let said: Vec<u8> = b"~s~c".iter().copied().chain(name).take_while(|&b| b != 0).collect();
        let had = shown(&s, &after);
        prop_assert_eq!(had.len(), usize::from(n < 0x40));
        if let Some((text, at, by)) = had.into_iter().next() {
            prop_assert_eq!((text, at), (said, [x as i16, y as i16]));
            prop_assert_eq!(by >> 8, 0x32_FFFF);
            if (0.0..255.0).contains(&alpha) {
                prop_assert_eq!(by & 0xFF, alpha as u32);
            }
        }
    }
}

// ---- func_80051D2C: the credits ----

const PAGE: u32 = 0x800A_599C;
const TIME: u32 = 0x800A_59A4;
const MENU: u32 = 0x8030_1000;

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// Each page at any time of it, to the end and beyond.
    #[test]
    fn func_80051D2C(seed: u64, page in 1u32..6, begins in prop_oneof![1 => Just(1u32), 6 => Just(0u32), 1 => any::<u32>()], far in 0.0f32..1.1, dt in 0.0f64..0.1, last: bool, done in prop::bool::weighted(0.3)) {
        const LINES: [(u32, u32); 5] = [(0x24, 0x800A_5344), (0x36, 0x800A_53D4), (0x4F, 0x800A_54AC), (0x90, 0x800A_55E8), (0x5B, 0x800A_5828)];
        let mut s = put(seed, 0, &[MENU, begins]);
        s.randomise_memory(seed ^ 0x1D2C, MENU, 0x200);
        let (count, lines) = LINES[page as usize - 1];
        let line = |s: &State, k: u32| text_at(s, word(s, lines + 4 * k));
        let down: Vec<i32> = (1..count).map(|k| match line(&s, k - 1).first() { None => 0x28, Some(b'\\') => 0x18, _ => 0xC }).collect();
        let time = far * (240 + down.iter().sum::<i32>()) as f32 / 24.0;
        for (a, v) in [(PAGE, page), (TIME, time.to_bits()), (0x800A_59A0, u32::from(last)), (0x800A_5340, u32::from(done)), (0x8012_0BF0, (dt.to_bits() >> 32) as u32), (0x8012_0BF4, dt.to_bits() as u32), (0x800A_2170, 0x8030_2000), (0x8030_2000, 0)] {
            wr(&mut s, a, v);
        }
        let after = run("func_80051D2C", misc::func_80051D2C, &s)?;
        let time = if begins != 0 { 0.0 } else { time };
        prop_assert_eq!(word(&after, TIME), ((f64::from(time) + dt) as f32).to_bits());
        let mut y = (240.0 - time * 24.0) as i32;
        let mut want = vec![];
        for (k, by) in (1..).zip(&down) {
            y += by;
            if (-9..0xFA).contains(&y) {
                let (font, white) = if line(&s, k - 1).is_empty() { (&b"~f4~o~c"[..], 0xBEu32) } else { (&b"~k~c"[..], 0xFF) };
                want.push(([font, &line(&s, k)].concat(), [160, y as i16], white * 0x0101_0000 | 0xFFFF));
            }
        }
        prop_assert_eq!(shown(&s, &after), want);
        // (Over the top: told once.)
        let told = y <= 0 && !done;
        let said = u32::from_be_bytes(if page != 5 && !last { *b"Fini" } else { *b"Abrt" });
        prop_assert_eq!(word(&after, MENU + 0x128), if told { said } else { word(&s, MENU + 0x128) });
        prop_assert_eq!(word(&after, 0x800A_5340), u32::from(done || told));
    }

    /// The camera's place, and the first player's progress if there is a race.
    #[test]
    fn func_800870D0(seed: u64, n in 0u32..66, views in prop_oneof![1 => -1i32..2, 5 => 2i32..5], at in prop::array::uniform3(-30000.0f32..30000.0), race: bool, i in 0u32..64, ab in prop::array::uniform3(-2.0f32..2.0)) {
        const LIST: u32 = 0x8030_2000;
        const RECORD: u32 = 0x8030_3000;
        const WALKER: u32 = 0x8030_4000;
        let mut s = put(seed, n, &[views as u32]);
        for (k, x) in (0..).zip(at) {
            wr(&mut s, 0x8012_0DF0 + 0x210 + 4 * k, x.to_bits());
        }
        let test = u32::from_be_bytes(*b"Test");
        for (a, v) in [(0x800A_2170, LIST), (LIST, if race { LIST + 0x40 } else { 0 }), (LIST + 4, 0), (LIST + 0x40, test), (LIST + 0x48, 1), (LIST + 0x4C, 0x68), (LIST + 0x50, LIST + 0x100), (LIST + 0x64, 0), (LIST + 0x100, test)] {
            wr(&mut s, a, v);
        }
        for (a, v) in [(0x8011_B1BC, RECORD), (RECORD + 0x84, WALKER - 0xAC), (WALKER + 0x2C, 0), (WALKER + 0x10, i), (WALKER + 8, ab[2].to_bits()), (0x8012_0408 + 8 * i, ab[0].to_bits()), (0x8012_040C + 8 * i, ab[1].to_bits()), (0x800A_6704, 0)] {
            wr(&mut s, a, v);
        }
        let mut w = s.clone();
        w.ctx.gpr[SP] = sext(SP_AT - 0x200);
        w.run(game::imports::func_80052060);
        let far = w.ctx.fpr[0].fl();
        prop_assert!(race || far == -1.0);
        let after = run("func_800870D0", misc::func_800870D0, &s)?;
        let mut had = shown(&s, &after).into_iter();
        if views < 2 {
            prop_assert!(had.next().is_none());
            return Ok(());
        }
        let [x, y, z] = at.map(|x| x as i32);
        if n < 0x40 {
            prop_assert_eq!(had.next(), Some((format!("~f4~r~spos: {x},{y},{z}").into_bytes(), [285, 214], u32::MAX)));
        }
        if n < 0x3F && far > 0.0 {
            let (text, place, by) = had.next().unwrap();
            prop_assert_eq!((place, by), ([300, 194], u32::MAX));
            let text = String::from_utf8(text).unwrap();
            let number: f64 = text.strip_prefix("~f4~r~scomp: ").unwrap().parse().unwrap();
            prop_assert!((number - f64::from(far)).abs() < 0.51e-5, "{} {}", text, far);
        }
        prop_assert!(had.next().is_none());
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// What func_8003F1C0 writes after one of two texts.
    #[test]
    fn func_8003EFDC(seed: u64, n in 0u32..66, place: [u32; 2], c: [u32; 4], seconds in 0.0f32..4000.0, right in prop_oneof![1 => Just(0u32), 1 => any::<u32>()]) {
        let s = put(seed, n, &[&place[..], &[seconds.to_bits()], &c, &[right]].concat());
        let after = run("func_8003EFDC", misc::func_8003EFDC, &s)?;
        let text = if right != 0 { &b"~r~s"[..] } else { b"~s" };
        let mut w = put(seed, n, &[&place[..], &[seconds.to_bits()], &c, &[TEXT]].concat());
        put_text(&mut w, TEXT, text);
        let as_it_is = w.clone();
        w.run(game::imports::func_8003F1C0);
        prop_assert_eq!(shown(&s, &after), shown(&as_it_is, &w));
        if let Some((said, ..)) = shown(&s, &after).first() {
            prop_assert!(said.starts_with(text));
        }
    }
}

// ---- func_80010080: the numbers in the air ----

const NUMBERS: u32 = 0x800D_5AA8;
const AIR: u32 = 0x800D_59B8;
const DRAWN: [[u32; 3]; 2] = [[0x800D_5AF8, 0x800D_5B48, 0x800D_5FD0], [0x800D_5B98, 0x800D_5BE8, 0x800D_6020]];
const SEES: u32 = 0x800A_3FDC;
const PORT: u32 = 0x8030_5000;

#[derive(Clone, Debug)]
struct Air {
    seed: u64,
    n: u32,
    second: bool,
    /// Each number, how far before the camera, where in the picture (-1 to 1), the depth's handle there.
    all: Vec<(Option<i32>, f32, [f32; 2], u16)>,
    from: [f32; 3],
    lens: [f32; 2],
    large: bool,
    less: bool,
}

fn air() -> BoxedStrategy<Air> {
    let one = (prop::option::weighted(0.8, prop_oneof![2 => 0i32..30, 2 => -30i32..0, 1 => -9998i32..100_000]), prop_oneof![5 => 20.0f32..1000.0, 2 => 380.0f32..420.0, 2 => 1000.0f32..1700.0, 1 => -100.0f32..60.0], prop::array::uniform2(prop_oneof![5 => -1.0f32..1.0, 1 => -1.3f32..1.3]), prop_oneof![1 => Just(0xFFFCu16), 1 => any::<u16>()]);
    ((any::<u64>(), 0u32..70, any::<bool>()), (prop::collection::vec(one, 20), prop::array::uniform3(-500.0f32..500.0)), ([0.5f32..2.0, 0.5f32..2.0], any::<bool>(), prop::bool::weighted(0.3)))
        .prop_map(|((seed, n, second), (all, from), (lens, large, less))| Air { seed, n, second, all, from, lens, large, less })
        .boxed()
}

/// The numbers before the camera, the two arguments.
fn put_air(c: &Air) -> State {
    let mut s = put(c.seed, c.n, &[PORT, if c.second { c.seed as u32 | 1 } else { 0 }]);
    let (size, screen) = (picture_of(c), screen_of(c));
    wr(&mut s, 0x8011_4470, (screen[0] as u32) << 16 | screen[1] as u32);
    // A picture's viewport: quarters of dots, the depth's whole range.
    let port = [2 * size[0], 2 * size[1], 511, 0, 2 * size[0], 2 * size[1], 511, 0];
    for (k, x) in port.chunks(2).enumerate() {
        wr(&mut s, PORT + 0x10 + 4 * k as u32, (x[0] as u16 as u32) << 16 | x[1] as u16 as u32);
    }
    for k in 0..16 {
        let x = match k { 0 => c.lens[0], 5 => c.lens[1], 10 | 11 => 1.0f32, 14 => -10.0, _ => 0.0 };
        wr(&mut s, 0x8011_2E20 + 4 * k, x.to_bits());
    }
    for (k, x) in (0..).zip(c.from) {
        wr(&mut s, SEES + 4 * k, x.to_bits());
    }
    wr(&mut s, 0x800A_26F4, u32::from(c.less));
    s.randomise_memory(c.seed ^ 0x1080, 0x800D_5AF8, 0x140);
    for (i, (number, far, [x, y], handle)) in (0..).zip(&c.all) {
        wr(&mut s, NUMBERS + 4 * i, number.unwrap_or(-9999) as u32);
        for (k, d) in (0..).zip([x * far / c.lens[0], y * far / c.lens[1], *far]) {
            wr(&mut s, AIR + 12 * i + 4 * k, (c.from[k as usize] + d).to_bits());
        }
        for d in DRAWN {
            wr(&mut s, d[2] + 4 * i, u32::from(*handle));
        }
    }
    s
}

fn picture_of(c: &Air) -> [i16; 2] {
    if c.large { [640, 480] } else { [320, 240] }
}

/// The screen is as large, or less high (else nothing in the picture is below it).
fn screen_of(c: &Air) -> [i16; 2] {
    let size = picture_of(c);
    if c.seed >> 8 & 3 == 0 { [size[0], size[1] / 2 + (c.seed >> 16 & 0x7F) as i16] } else { size }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1024))]

    #[test]
    fn func_80010080(c in air()) {
        let s = put_air(&c);
        let size = screen_of(&c);
        let after = run("func_80010080", misc::func_80010080, &s)?;
        let float = |s: &State, a: u32| f32::from_bits(word(s, a));
        let mut want = vec![];
        for (i, (number, _, _, handle)) in (0u32..).zip(&c.all) {
            // Where it is, by the callees' C on its own.
            let mut w = s.clone();
            (w.ctx.gpr[SP], w.ctx.gpr[A0], w.ctx.gpr[A1]) = (sext(SP_AT - 0x400), sext(AIR + 12 * i), sext(SEES));
            w.run(game::imports::func_80015470);
            let far = w.ctx.fpr[0].fl();
            for (r, v) in [(A0, PORT), (A1, AIR + 12 * i), (A2, TEXT), (A3, TEXT + 4)] {
                w.ctx.gpr[r] = sext(v);
            }
            for (k, v) in [TEXT + 8, TEXT + 12, 0].into_iter().enumerate() {
                wr(&mut w, SP_AT - 0x400 + 0x10 + 4 * k as u32, v);
            }
            w.run(game::imports::func_8000EBE8);
            let [x, y, z] = [0, 4, 8].map(|k| float(&w, TEXT + k));
            let minus = number.is_some_and(|n| n < 0);
            let at = if minus { [x - 8.0, y - 20.0] } else { [x - 4.0, y - 13.0] };
            let seen = number.is_some() && 40.0 < far && far < 1500.0 && -4.0 < x && at[0] < f32::from(size[0]) && 0.0 < at[1] && at[1] < f32::from(size[1]);
            let place = DRAWN[usize::from(c.second)];
            prop_assert_eq!([0, 1].map(|k| word(&after, place[k] + 4 * i) as i32), if seen { at.map(|x| x as i32) } else { [-1000; 2] });
            let other = DRAWN[usize::from(!c.second)];
            prop_assert!([0, 1].iter().all(|&k| word(&after, other[k] + 4 * i) == word(&s, other[k] + 4 * i)));
            w.ctx.gpr[A0] = u64::from(*handle);
            w.run(game::imports::func_8001004C);
            let depth = ((511.0 + z * 511.0) * 256.0) as i32;
            if !seen || depth >= 0 && depth >= w.ctx.gpr[V0] as i32 {
                continue;
            }
            let number = number.unwrap();
            let bright = if far < 400.0 { 255.0 } else { (1500.0 - far) * 255.0 / 1100.0 };
            let bright = if c.less { f32::min(bright, 128.0) / 2.0 } else { f32::min(bright, 128.0) } as u32;
            let text = if minus { format!("~f1~s{}", -number) } else { format!("~s{number}") };
            let to = [0, 1].map(|k| (f32::from(at[k] as i16) / f32::from(size[k]) * [320.0f32, 240.0][k]) as i16);
            want.push((text.into_bytes(), to, if minus { colour([255, 255, 0, bright + 40]) } else { colour([255, 255, 255, bright]) }));
        }
        want.truncate(0x40u32.saturating_sub(c.n) as usize);
        prop_assert_eq!(shown(&s, &after), want);
    }
}

// ---- func_80011888: all that hangs in the air in a view ----

const ALL: u32 = 0x8009_B810;
const TRACKED: u32 = 0x8009_B86C;

#[derive(Clone, Debug)]
struct Hangs {
    air: Air,
    on: u32,
    /// The two targets' records and how long since.
    targets: [(Option<u32>, i32); 2],
    /// The points tracked, those with a flag, the drops of rain.
    tracked: u32,
    flagged: Vec<bool>,
    records: Vec<Option<u32>>,
    rain: Option<u32>,
}

fn hangs() -> BoxedStrategy<Hangs> {
    let record = || prop::option::weighted(0.8, 0u32..64);
    (air(), prop_oneof![1 => Just(0u32), 2 => Just(1u32), 1 => any::<u32>()], prop::array::uniform2((record(), 0i32..60)), 0u32..11, prop::collection::vec(any::<bool>(), 40), prop::collection::vec(record(), 20), prop::option::of(0u32..12))
        .prop_map(|(air, on, targets, tracked, flagged, records, rain)| Hangs { air, on, targets, tracked, flagged, records, rain })
        .boxed()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// The state after is that of the callees' C one after the other.
    #[test]
    fn func_80011888(c in hangs()) {
        let mut s = put_air(&c.air);
        s.randomise_memory(c.air.seed ^ 0x1888, 0x800D_2190, 0x20 * 64);
        for (k, x) in (0..).zip([1.0f32, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0]) {
            wr(&mut s, PORT + 0x70 + 4 * k, x.to_bits());
        }
        (wr(&mut s, ALL, c.on), wr(&mut s, TRACKED, c.tracked));
        // The points: those of the numbers.
        let point = |s: &State, i: usize| [0, 1, 2].map(|k| word(s, AIR + 12 * (i % 20) as u32 + 4 * k));
        let mut put_points = |at: u32, count: usize, from: usize| {
            for i in 0..count {
                for (k, x) in (0..).zip(point(&s, i + from)) {
                    wr(&mut s, at + 12 * i as u32 + 4 * k, x);
                }
            }
        };
        put_points(0x800D_57D0, 2, 3);
        put_points(0x800D_5898, 12, 0);
        put_points(0x800D_5C60, 40, 7);
        for (i, (record, since)) in (0..).zip(c.targets) {
            for (a, v) in [(0x8009_B814, record.unwrap_or(u32::MAX)), (0x8009_B81C, 1.0f32.to_bits()), (0x8009_B824, 0xFF80_40FF), (0x800D_57C0, since as u32)] {
                wr(&mut s, a + 4 * i, v);
            }
            for k in 0..8 {
                for (a, v) in [(0x8009_B82C, c.records[k as usize].unwrap_or(u32::MAX)), (0x800D_57E8, 0.5f32.to_bits()), (0x800D_5828, 0.25f32.to_bits())] {
                    wr(&mut s, a + 32 * i + 4 * k, v);
                }
            }
        }
        for (i, &on) in (0..).zip(&c.flagged) {
            (wb(&mut s, 0x800D_5C38 + i, u8::from(on)), wr(&mut s, 0x800D_60A0 + 4 * i, 0xFFFC));
        }
        for (k, r) in (0..).zip(&c.records) {
            wr(&mut s, 0x800D_5F80 + 4 * k, r.unwrap_or(u32::MAX));
        }
        for i in 0..12 {
            wr(&mut s, 0x800D_6070 + 4 * i, 0xFFFC);
        }
        // The rain, standing still. (Its first drop's distance can be what a frame before left there: s6.)
        s.ctx.gpr[S6] = sext((c.air.seed as u8 as f32).to_bits());
        wr(&mut s, 0x8009_B870, if c.rain.is_some() { 0x0100_0000 } else { 0 });
        wr(&mut s, 0x8009_B884, c.rain.unwrap_or(0));
        for i in 0..12 {
            (wr(&mut s, 0x800D_6140 + 4 * i, 40 + i), wb(&mut s, 0x800D_68C0 + i, (c.air.seed >> i & 1) as u8));
            for (k, x) in (0..).zip(point(&s, i as usize + 5)) {
                (wr(&mut s, 0x800D_6280 + 12 * i + 4 * k, x), wr(&mut s, 0x800D_6640 + 8 * i + 4 * (k & 1), (-1.0f32).to_bits()));
            }
        }
        (wb(&mut s, 0x800A_6770, 1), s.rdram.mem().write_f64(0x8012_0BF0, 0.03125), wr(&mut s, 0x8011_4528, 0x8034_0000));
        let after = run("func_80011888", misc::func_80011888, &s)?;
        let mut w = s.clone();
        let mut calls: Vec<RecompFn> = vec![game::imports::func_80010080];
        if c.on == 0 {
            wr(&mut w, TRACKED, 0);
        } else {
            calls.splice(0..0, [game::imports::func_8000FA2C as RecompFn, game::imports::func_800105DC, game::imports::func_80010B34, game::imports::func_80010EA0]);
        }
        for f in calls {
            (w.ctx.gpr[SP], w.ctx.gpr[A0], w.ctx.gpr[A1]) = (sext(SP_AT - 0x20), sext(PORT), s.ctx.gpr[A1]);
            w.run(f);
        }
        let differs = (0x8000_0000..0x8080_0000u32).step_by(4).find(|&a| word(&after, a) != word(&w, a) && !(SP_AT - 0x800..SP_AT + 0x40).contains(&a));
        prop_assert_eq!(differs, None);
        prop_assert_eq!(word(&after, TRACKED), if c.on == 0 { 0 } else { c.tracked });
    }
}
