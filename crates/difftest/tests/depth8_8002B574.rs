//! Depth 8, game::misc: pictures and texts together: hints about buttons (func_8002B574), a pod's engine gauge
//! (func_80055D38), a circuit's tracks (func_8001C404), a line of a menu (func_8002BBA4), the panel of a pod's abilities
//! (func_80046DC4). Recompiled C vs Rust with the callees as C, and which pictures
//! are on, where and in which colours, and what the list of texts gets, stated beside. What the ROM holds is read from
//! baserom.z64 (at test time).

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

/// The text a format of the ROM begins with.
fn start(s: &State, at: u32) -> Vec<u8> {
    text_at(s, at).into_iter().take_while(|&b| b != b'%').collect()
}

// ---- func_8002B574: hints about buttons ----

const MENU: u32 = 0x8030_1000;
const WHICH: u32 = 0x800A_2620;
const FRAME_FLOAT: u32 = 0x8012_0BF8;

fn alpha() -> impl Strategy<Value = f32> {
    prop_oneof![6 => 0.0f32..254.0, 1 => Just(0.0f32), 1 => Just(254.0f32), 1 => 250.0f32..254.0, 1 => 0.0f32..4.0]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(4096))]

    #[test]
    fn func_8002B574(seed: u64, n in prop_oneof![6 => Just(3u32), 1 => 0u32..66], (kind, sub, own) in (prop_oneof![2 => Just(3u32), 5 => Just(8u32), 2 => Just(9u32), 1 => 0u32..20, 1 => any::<u32>()], prop_oneof![6 => Just(0u32), 1 => any::<u32>()], prop_oneof![6 => Just(1u8), 1 => any::<u8>()]), which in prop_oneof![6 => 0u16..3, 1 => 3u16..5], was in alpha(), time in prop_oneof![2 => 0.0f32..3.5, 2 => 0.9f32..1.1, 4 => 2.95f32..4.0, 1 => Just(1.0f32), 1 => Just(3.0f32)], comes in prop_oneof![1 => Just(0u8), 1 => 1u8..=255], dt in prop_oneof![5 => 0.0f32..0.1, 1 => Just(0.0f32)]) {
        let mut s = put(seed, n, &[MENU]);
        put_pictures(&mut s, seed);
        s.randomise_memory(seed ^ 0xB574, MENU, 0x80);
        for (off, v) in [(8, kind), (0x10, sub), (0x54, was.to_bits()), (0x58, time.to_bits())] {
            wr(&mut s, MENU + off, v);
        }
        (wb(&mut s, MENU + 0x5C, comes), wb(&mut s, MENU + 0x70, own));
        (wh(&mut s, WHICH, which), wr(&mut s, FRAME_FLOAT, dt.to_bits()));
        // (An end for what the frame held in the text's place.)
        wb(&mut s, SP_AT - 0xA8 + 0x70 + 0x18, 0);
        let after = run("func_8002B574", misc::func_8002B574, &s)?;
        let held = text_at(&s, SP_AT - 0xA8 + 0x70);
        // The hints' first pictures; this one's second and its text.
        let on = sub == 0;
        let (firsts, second, text) = match (kind, which) {
            (3, _) if on => (vec![0xA1u32], Some(0xA2u32), Some(0x800A_9820u32)),
            (8, 0) if on => (vec![0xA1, 0xA3, 0xA5], None, Some(0x800A_9830)),
            (8, 1) if on => (vec![0xA1, 0xA3, 0xA5], Some(0xA4), Some(0x800A_9840)),
            (8, 2) if on => (vec![0xA1, 0xA3, 0xA5], Some(0xA6), Some(0x800A_9850)),
            (8, _) if on => (vec![0xA1, 0xA3, 0xA5], None, None),
            (9, _) if on && own == 1 => (vec![0xA3], None, Some(0x800A_9864)),
            _ => (vec![], None, None),
        };
        let mut now = time + dt;
        let (mut light, mut comes_yet, mut at) = (was, comes, usize::from(which));
        if now >= 1.0 && comes != 0 {
            light = was + 254.0 * dt;
            if light >= 254.0 {
                (light, comes_yet, now) = (254.0, 0, 0.0);
            }
        } else if now >= 3.0 && comes == 0 {
            light = was - 254.0 * dt;
            if light <= 0.0 {
                (light, comes_yet, now) = (0.0, 1, 0.0);
                at = if at + 1 < firsts.len() { at + 1 } else { 0 };
            }
        }
        prop_assert_eq!((float(&after, MENU + 0x54), float(&after, MENU + 0x58), byte(&after, MENU + 0x5C), half(&after, WHICH)), (light, now, comes_yet, at as i16));
        let mut pictures = vec![];
        let mut said = vec![];
        if let Some(&first) = firsts.get(at) {
            let wide = |id: u32| i16::from(byte(&s, 0x800A_2618 + id - 0x9F));
            let by = colour([255, 255, 255, light as u32]);
            pictures.push((first, (true, [25, 25], by)));
            let mut x = 25;
            if second != Some(0xA4) {
                x += wide(first) + 2;
            }
            let mut y = 26;
            if let Some(id) = second {
                pictures.push((id, (true, [x, match id { 0xA2 => 30, 0xA4 => 35, _ => 25 }], by)));
                x += wide(id);
                if id == 0xA4 {
                    y += 5;
                }
            }
            if first == 0xA1 {
                y += 12;
            }
            let text = [start(&s, 0x800A_9874), text.map_or(held, |a| text_at(&s, a))].concat();
            said.push((text, [x + 5, y], by));
        }
        if n >= 0x40 {
            said.clear();
        }
        prop_assert_eq!(shown(&s, &after), said);
        for id in 0xA0..0xA8 {
            let want = pictures.iter().find(|p| p.0 == id).map_or(picture(&s, id), |p| p.1);
            prop_assert_eq!(picture(&after, id), want, "{:#X}", id);
        }
    }
}

// ---- func_80055D38: a pod's engine gauge ----

const O: u32 = 0x8030_2000;
const POD: u32 = 0x8030_4000;
const TEXTURES: u32 = 0x8031_0000;
const WAITS: u32 = 0x800A_26F4;

#[derive(Clone, Debug)]
struct Gauge {
    seed: u64,
    n: u32,
    at: [i16; 2],
    second: bool,
    players: u32,
    waits: bool,
    flags: u32,
    light: f32,
    dt: f64,
    /// The gauge's kind, the pod's speed and its most, how long the boost was pressed.
    kind: u32,
    speeds: [f32; 2],
    pressed: f32,
    heat: f32,
    others: [bool; 2],
    blinks: u32,
}

fn gauge() -> BoxedStrategy<Gauge> {
    let flags = (any::<u32>(), any::<bool>(), any::<bool>()).prop_map(|(x, a, b)| x & !0xA0_0000 | u32::from(a) << 21 | u32::from(b) << 23);
    (
        (any::<u64>(), prop_oneof![5 => Just(2u32), 1 => 0u32..66], prop::array::uniform2(-300i16..300), any::<bool>()),
        (prop_oneof![4 => Just(1u32), 1 => 0u32..5], prop::bool::weighted(0.2), flags, prop_oneof![5 => 0.0f32..=1.0, 1 => Just(0.0f32), 1 => Just(1.0f32)], prop_oneof![4 => 0.0f64..0.1, 1 => Just(0.0f64)]),
        (prop_oneof![2 => 0u32..2, 3 => Just(2u32), 1 => 3u32..6], [0.0f32..500.0, 100.0f32..700.0], -0.2f32..1.2, prop_oneof![5 => 0.0f32..100.0, 1 => -20.0f32..130.0]),
        (prop::array::uniform2(prop::bool::weighted(0.1)), any::<u32>()),
    )
        .prop_map(|((seed, n, at, second), (players, waits, flags, light, dt), (kind, speeds, pressed, heat), (others, blinks))| Gauge { seed, n, at, second, players, waits, flags, light, dt, kind, speeds, pressed, heat, others, blinks })
        .boxed()
}

/// The next number of the game's, below 1 (func_80082BE0's C).
fn next(s: &mut State) -> f32 {
    s.ctx.gpr[SP] = sext(SP_AT - 0x400);
    s.run(game::imports::func_80082BE0);
    s.ctx.gpr[V0] as i32 as f32 / 2_147_483_648.0
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2048))]

    #[test]
    fn func_80055D38(c in gauge()) {
        let k = u32::from(c.second);
        let mut s = put(c.seed, c.n, &[O, POD, c.at[0] as i32 as u32, c.at[1] as i32 as u32, if c.second { 1 } else { 0 }]);
        put_pictures(&mut s, c.seed);
        s.randomise_memory(c.seed ^ 0x5D38, O, 0x200);
        s.randomise_memory(c.seed ^ 0x5D39, POD, 0x240);
        s.randomise_memory(c.seed ^ 0x5D3A, TEXTURES, 0x1000);
        for (i, id) in (0..).zip([0xFu32, 0x10, 0x13, 0x14]) {
            wr(&mut s, RECORDS + 0x20 * id + 0x1C, TEXTURES + 0x10 * i);
            wr(&mut s, TEXTURES + 0x10 * i + 8, if c.seed >> i & 15 == 0 { 0 } else { TEXTURES + 0x200 * (i + 1) });
        }
        for (a, v) in [
            (O + 0x1D8 + 4 * k, c.light.to_bits()),
            (O + 0x1AC, if c.others[0] { c.seed as u32 | 1 } else { 0 }),
            (O + 0x1C0, if c.others[1] { c.seed as u32 | 1 } else { 0 }),
            (POD + 0x60, c.flags),
            (POD + 0x210, c.kind),
            (POD + 0x1A0, c.speeds[0].to_bits()),
            (POD + 0x7C, c.speeds[1].to_bits()),
            (POD + 0x214, c.pressed.to_bits()),
            (POD + 0x218, c.heat.to_bits()),
            (0x800A_52BC, c.players),
            (WAITS, if c.waits { c.seed as u32 | 4 } else { 0 }),
            (0x800A_59B4, c.blinks),
        ] {
            wr(&mut s, a, v);
        }
        s.rdram.mem().write_f64(0x8012_0BF0, c.dt);
        let after = run("func_80055D38", misc::func_80055D38, &s)?;
        let on = |bit: u32| c.flags >> bit & 1 != 0;
        // The lamp.
        let light = if c.waits { c.light } else if on(21) { ((f64::from(c.light) + c.dt * 4.0) as f32).min(1.0) } else { ((f64::from(c.light) - c.dt * 4.0) as f32).max(0.0) };
        prop_assert_eq!([0, 1].map(|j| word(&after, O + 0x1D8 + 4 * j)), [0, 1].map(|j| if j == k { light.to_bits() } else { word(&s, O + 0x1D8 + 4 * j) }));
        let mut w = s.clone();
        let part = float(&s, if c.waits { 0x800A_CED8 } else { 0x800A_CED4 });
        let light = if c.waits { (light * part * 3.0 + light) * 0.25 } else { next(&mut w) * (light * part - light) + light };
        let mut alpha = (light * 255.0) as i32;
        if c.players as i32 >= 2 {
            alpha = ((alpha as f32 * 2.5) as i32).min(255);
        }
        let (lamp, bar, full) = if on(23) {
            ([255, 0, 0], [0, 255, 0, 0xE6], 1.0)
        } else {
            for (r, v) in [(A0, POD), (A1, TEXT), (A2, TEXT + 4), (A3, TEXT + 8)] {
                w.ctx.gpr[r] = sext(v);
            }
            w.run(game::imports::func_8006E2FC);
            ([0, 1, 2].map(|j| u32::from(byte(&w, TEXT + j))), [4, 5, 6, 7].map(|j| u32::from(byte(&w, TEXT + j))), float(&w, TEXT + 8))
        };
        let place = |x: i16, y: i16| [c.at[0] + x, c.at[1] + y];
        let all = |rgb: [u32; 3], a: u32| colour([rgb[0], rgb[1], rgb[2], a]);
        let ids = if c.second { [0x15u32, 0x16, 0x13, 0x14] } else { [0x11, 0x12, 0xF, 0x10] };
        let off = |id: u32| { let p = picture(&s, id); (false, p.1, p.2) };
        let mut want = vec![
            (ids[0], (true, place(if c.players as i32 >= 2 { 31 } else { 0 }, 0), colour([0x59, 0x8C, 0x36, 0xFE]))),
            (ids[1], (true, place(24, -7), all(lamp, alpha as u32))),
            (ids[2], (true, place(34, 6), colour(bar))),
            (ids[3], if on(23) { (true, place(34, 6), u32::MAX) } else { off(ids[3]) }),
        ];
        // The hint to boost.
        let due = (c.players as i32) < 2 && c.others == [false; 2] && lamp[0] >= 0x79 && lamp[1] >= 0x79 && lamp[2] < 0x78 && !c.waits;
        let blinks = c.blinks.wrapping_add(u32::from(due));
        prop_assert_eq!(word(&after, 0x800A_59B4), blinks);
        let mut said = vec![];
        if due && blinks & 1 != 0 {
            want.push((0xE, (true, [247, 169], all([255; 3], alpha as u32 / 2))));
            let blue = (next(&mut w) * 255.0) as u32;
            let text = [start(&s, 0x800A_CC70), text_at(&s, 0x800A_CC78)].concat();
            said.push((text, [244, 162], all([255, 255, blue], alpha as u32)));
        } else {
            want.push((0xE, off(0xE)));
        }
        if c.n >= 0x40 {
            said.clear();
        }
        prop_assert_eq!(shown(&s, &after), said);
        for id in 0xE..0x17 {
            let want = want.iter().find(|p| p.0 == id).map_or(picture(&s, id), |p| p.1);
            prop_assert_eq!(picture(&after, id), want, "{:#X}", id);
        }
        // The bars, by the colours in their textures.
        for (i, id) in (0..).zip([0xFu32, 0x10, 0x13, 0x14]) {
            let level = if id == ids[2] { full } else if id == ids[3] && on(23) { 1.0 - c.heat / 100.0 } else { f32::NAN };
            for a in (TEXTURES + 0x200 * (i + 1)..).step_by(2).take(0x100) {
                let was = half(&s, a) as u16;
                let [red, blue] = [i32::from(was >> 11) << 3, i32::from(was >> 1 & 31) << 3];
                let lit = red != 0 && red - blue < (-242.0 + level.clamp(0.0, 1.0) * 492.0) as i32;
                let want = if level.is_nan() || word(&s, TEXTURES + 0x10 * i + 8) == 0 { was } else { was & !1 | u16::from(lit) };
                prop_assert_eq!(half(&after, a) as u16, want, "{:#X}", id);
            }
        }
    }
}

// ---- func_8001C404: a circuit's tracks ----

#[derive(Clone, Debug)]
struct Row {
    seed: u64,
    n: u32,
    circuit: u32,
    on: u8,
    cup: bool,
    open: [u8; 2],
    places: u16,
    chosen: u32,
    dim: f32,
    count: u8,
}

fn row_of() -> BoxedStrategy<Row> {
    let open = || prop_oneof![1 => any::<u8>(), 2 => (0u32..8).prop_map(|k| ((1u32 << k) - 1) as u8), 1 => Just(0xFFu8)];
    (
        (any::<u64>(), prop_oneof![5 => Just(0u32), 1 => 0u32..66], prop_oneof![9 => 0u32..4, 1 => Just(4u32)], prop::option::of(0u8..4)),
        (any::<bool>(), [open(), open()], prop_oneof![1 => any::<u16>(), 1 => (any::<u16>(), any::<u16>()).prop_map(|(a, b)| a & b)], prop_oneof![5 => 0u32..7, 1 => any::<u32>()]),
        (0.0f32..=1.0, 0u8..4),
    )
        .prop_map(|((seed, n, circuit, on), (cup, open, places, chosen), (dim, count))| Row { seed, n, circuit, on: on.unwrap_or(circuit as u8), cup, open, places, chosen, dim, count })
        .boxed()
}

const FIRST_X: i16 = 55;

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2048))]

    #[test]
    fn func_8001C404(c in row_of()) {
        // (Only the byte of the circuit counts.)
        let mut s = put(c.seed, c.n, &[MENU, c.circuit | (c.seed as u32) << 8]);
        put_pictures(&mut s, c.seed);
        s.randomise_memory(c.seed ^ 0xC404, MENU, 0x80);
        (wb(&mut s, MENU + 0x5E, c.on), wb(&mut s, MENU + 0x6C, if c.cup { c.seed as u8 | 1 } else { 0 }));
        s.randomise_memory(c.seed ^ 0xC405, 0x8011_3E68, 0x10);
        for k in 0..5 {
            wb(&mut s, 0x8011_3688 + 4 + k, c.open[(k & 1) as usize].rotate_left(k / 2));
        }
        wb(&mut s, 0x8011_368C + c.circuit, c.open[0]);
        wh(&mut s, 0x8011_3E6C + 2 * c.circuit, c.places);
        if c.circuit < 4 {
            wb(&mut s, 0x8011_3E68 + c.circuit, c.open[1]);
        } else {
            wb(&mut s, 0x800A_21B4 + 4, c.count);
        }
        (wr(&mut s, 0x8011_A270, c.chosen), wr(&mut s, 0x8011_A240, c.dim.to_bits()));
        let after = run("func_8001C404", misc::func_8001C404, &s)?;
        let bits = |k: u32| u32::from(byte(&s, if c.cup { 0x8011_3E68 } else { 0x8011_368C } + k));
        let on = u32::from(c.on) == c.circuit;
        let alpha = if on { 254.0 } else { c.dim * 254.0 } as u32;
        let tints = [[0x32, 0xFF, 0xFF], [0x44, 0xFF, 0x3E], [0xA3, 0xBE, 0x11], [0x9D, 0x59, 0x20]];
        let by = |[r, g, b]: [u32; 3]| colour([r, g, b, alpha]);
        let grey = by([0x80; 3]);
        let tint = tints.get(c.circuit as usize).map(|&t| by(t));
        let count = u32::from(byte(&s, 0x800A_21B4 + c.circuit));
        // The one chosen: of those that are open.
        let chosen = (0..count).filter(|t| bits(c.circuit) >> t & 1 != 0).nth(c.chosen as usize).filter(|_| on);
        let size = float(&s, 0x800A_9BD8);
        let mut said = vec![];
        let mut want: Vec<(u32, Picture)> = vec![];
        for t in 0..count {
            let x = FIRST_X + 35 * t as i16;
            let open = bits(c.circuit) >> t & 1 != 0;
            let place = if c.cup { (i32::from(half(&s, 0x8011_3E6C + 2 * c.circuit)) >> (2 * t)) % 4 } else { 0 };
            let first = 0x60 + 7 * c.circuit + t;
            let plain = tint.unwrap_or(picture(&s, first).2);
            want.push((first, (true, [x, 94], if !open { grey } else if place > 0 { by([0xFF; 3]) } else { plain })));
            // func_8002DA0C's answer.
            let last = c.circuit == 3 || t == 6 || c.circuit > 3;
            let named = !c.cup || last && place == 0 || c.circuit < 3 && byte(&s, 0x8011_3E68 + c.circuit) >> (t + 1) & 1 == 0;
            if named {
                if let Some(by) = if open { tint } else { Some(grey) } {
                    let word = if open { 0x800A_8AF4 + 12 * c.circuit } else { 0x800A_8AE8 };
                    said.push(([start(&s, 0x800A_8AE0), (t + 1).to_string().into_bytes()].concat(), [x + 5, 109], by));
                    said.push((text_at(&s, word), [x + 12, 111], by));
                }
            } else if let (0, Some(by)) = (place, tint) {
                said.push((text_at(&s, 0x800A_8B24 + 12 * c.circuit), [x + 3, 111], by));
            }
            let second = 0x7C + 7 * c.circuit + t;
            want.push((second, (chosen != Some(t), [x - 2, 92], if open { by(tints[2]) } else { grey })));
            if chosen == Some(t) {
                want.push((0x5F, (true, [x - 5, 89], by(tints[0]))));
            }
        }
        said.truncate(0x40u32.saturating_sub(c.n) as usize);
        prop_assert_eq!(shown(&s, &after), said);
        for id in 0x5E..0xB0 {
            // (With few circuits a picture is the first of one and the second of another: the last counts.)
            let last = want.iter().rev().find(|p| p.0 == id);
            prop_assert_eq!(picture(&after, id), last.map_or(picture(&s, id), |p| p.1), "{:#X}", id);
            if last.is_some() {
                prop_assert_eq!([8, 12].map(|off| float(&after, RECORDS + 0x20 * id + off)), [size; 2]);
            }
        }
    }
}

// ---- func_8002BBA4: a line of a menu ----

/// A whole number below 1 the game draws.
fn draws<const N: usize>(s: &State) -> [f32; N] {
    let mut w = s.clone();
    [0; N].map(|_| next(&mut w))
}

const SHADES: u32 = 0x800A_2624;

proptest! {
    #![proptest_config(ProptestConfig::with_cases(4096))]

    #[test]
    fn func_8002BBA4(
        (seed, n) in (any::<u64>(), prop_oneof![6 => Just(3u32), 1 => 0u32..66]),
        (kind, sub, own) in (prop_oneof![4 => Just(3u32), 4 => Just(9u32), 1 => 0u32..20, 1 => any::<u32>()], prop_oneof![6 => 0u32..4, 1 => any::<u32>()], prop_oneof![1 => Just(0u8), 1 => any::<u8>()]),
        (at, step) in (any::<[i16; 2]>(), prop_oneof![5 => 0i32..40, 1 => any::<i32>()]),
        (chosen, line) in prop_oneof![3 => (0u32..6).prop_map(|k| (k, k)), 1 => Just((4u32, 4u32)), 3 => (0u32..6, 0u32..6), 1 => any::<(u32, u32)>()],
        turn in prop_oneof![5 => 0.0f32..=1.0, 1 => -3.0f32..3.0],
        shades in prop::option::of(prop::array::uniform12(0.0f32..256.0)),
    ) {
        let mut s = put(seed, n, &[MENU, at[0] as i32 as u32, at[1] as i32 as u32, step as u32, chosen, line, TEXT]);
        put_pictures(&mut s, seed);
        put_text(&mut s, TEXT, b"~f4~sStart Race");
        s.randomise_memory(seed ^ 0xBBA4, MENU, 0x80);
        for (off, v) in [(8, kind), (0x10, sub)] {
            wr(&mut s, MENU + off, v);
        }
        wb(&mut s, MENU + 0x6C, own);
        wr(&mut s, 0x800A_4B54, turn.to_bits());
        for (k, x) in (0..).zip(shades.into_iter().flatten()) {
            wr(&mut s, SHADES + 4 * k, x.to_bits());
        }
        let after = run("func_8002BBA4", misc::func_8002BBA4, &s)?;
        let row = |k: u32| [0, 1, 2].map(|j| float(&s, SHADES + 12 * k + 4 * j));
        let own_line = chosen == line;
        let mut by = row(1);
        if own_line {
            let mut w = s.clone();
            w.ctx.gpr[SP] = sext(SP_AT - 0x400);
            w.ctx.fpr[12].set_fl(turn * 360.0);
            (w.ctx.gpr[A1], w.ctx.gpr[A2]) = (sext(TEXT + 0x80), sext(TEXT + 0x84));
            w.run(game::imports::func_80014CC0);
            let up = (f64::from(float(&w, TEXT + 0x80) + 1.0) * 0.5) as f32;
            let down = (1.0 - f64::from(up)) as f32;
            let (a, b) = (row(2), row(3));
            by = [0, 1, 2].map(|j| b[j] * down + a[j] * up);
        }
        if kind == 9 && sub == 3 {
            by = if own_line { draws(&s).map(|x: f32| ((x * 129.0) as i32 + 64) as f32) } else { [25.0, 128.0, 128.0] };
        }
        let by = |a: u32| colour([by[0] as u32, by[1] as u32, by[2] as u32, a]);
        let mut said = vec![];
        if kind == 9 && sub == 0 && own != 0 && own_line && line == 4 {
            said.push((text_at(&s, 0x800A_987C), [at[0].wrapping_sub(30), (i32::from(at[1]).wrapping_add(step.wrapping_mul(4))) as i16], by(255)));
        }
        said.push((text_at(&s, TEXT), [at[0], i32::from(at[1]).wrapping_add(step.wrapping_mul(line as i32)) as i16], by(255)));
        said.truncate(0x40u32.saturating_sub(n) as usize);
        prop_assert_eq!(shown(&s, &after), said);
        let lit = (kind == 3 && sub == 1 && own_line && line < 2).then_some(0x7F + line);
        for id in 0x7E..0x82 {
            let p = picture(&s, id);
            let want = if lit == Some(id) { (p.0, p.1, by(255)) } else { p };
            prop_assert_eq!(picture(&after, id), want, "{:#X}", id);
        }
    }
}

// ---- func_80046DC4: the panel of a pod's abilities ----

const NOW: u32 = 0x8011_9858;
const THEN: u32 = 0x8011_9878;
const MARKS: u32 = 0x8011_9898;
const TAKEN: u32 = 0x800A_4BB4;
const DIMS: u32 = 0x800A_4BF0;

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2048))]

    #[test]
    fn func_80046DC4(
        (seed, n) in (any::<u64>(), prop_oneof![6 => Just(3u32), 1 => 0u32..66]),
        kind in prop_oneof![3 => Just(8u32), 3 => 0u32..20, 1 => any::<u32>()],
        at in [-100.0f32..300.0, -100.0f32..300.0],
        dim in prop_oneof![5 => 0.0f32..0.5, 1 => Just(0.0f32), 1 => 0.38f32..0.41],
        taken in 0u32..20,
        bars in prop::array::uniform7((0.0f32..=1.0, prop_oneof![1 => Just(None), 2 => (0.0f32..=1.0).prop_map(Some)])),
        marks in prop::array::uniform7(prop_oneof![2 => Just(0u16), 1 => any::<u16>()]),
    ) {
        let mut s = put(seed, n, &[MENU, at[0].to_bits(), at[1].to_bits()]);
        put_pictures(&mut s, seed);
        s.randomise_memory(seed ^ 0x6DC4, MENU, 0x80);
        for (a, v) in [(MENU + 8, kind), (DIMS, dim.to_bits()), (TAKEN, taken)] {
            wr(&mut s, a, v);
        }
        for (k, (now, then)) in (0..).zip(bars) {
            (wr(&mut s, NOW + 4 * k, now.to_bits()), wr(&mut s, THEN + 4 * k, then.unwrap_or(now).to_bits()));
        }
        for (k, v) in (0..).zip(marks) {
            wh(&mut s, MARKS + 2 * k, v);
        }
        let after = run("func_80046DC4", misc::func_80046DC4, &s)?;
        let dim = if kind == 8 { dim * 2.5 } else { 1.0 };
        let alpha = (255.0 * dim).min(254.0) as u32;
        let [x, y] = at;
        let place = |x: f32, y: f32| [x as i32 as i16, y as i32 as i16];
        let (plain, better, worse) = ([0x32, 0xFF, 0xFF], [0xA3, 0xBE, 0x11], [0xFF, 0x64, 0x64]);
        let by = |c: [u32; 3], a: u32| colour([c[0], c[1], c[2], a]);
        // The texts.
        let texts = [0x800A_ADDCu32, 0x800A_ADEC, 0x800A_ADFC, 0x800A_AE08, 0x800A_AE18, 0x800A_AE28, 0x800A_AE38];
        prop_assert_eq!(text_at(&s, texts[0]), b"~f4~sTraction");
        let mut said = vec![(text_at(&s, 0x800A_ADC4), place(x + 5.0, y - 4.0), by(plain, alpha))];
        let line = |k: usize, from: f32| from + 9.5 * k as f32;
        for (k, a) in texts.into_iter().enumerate() {
            said.push((text_at(&s, a), place(x + 5.0, line(k, y + 7.0)), by(plain, alpha)));
        }
        said.truncate(0x40u32.saturating_sub(n) as usize);
        prop_assert_eq!(shown(&s, &after), said);
        // The pictures.
        let mut want = vec![(0x54, (true, place(x, y), by(better, alpha)))];
        for k in 0..7 {
            want.push((0x55 + k as u32, (true, place(x + 5.0, line(k, y + 5.0)), by(plain, alpha))));
        }
        want.push((0x5C, (true, place(x + 65.0, y + 69.0), by(plain, alpha))));
        want.push((0x5D, (true, place(x + 167.0, y + 5.0), by(plain, alpha))));
        if let Some(k) = marks.iter().rposition(|&v| v != 0) {
            want.push((0x5E, (true, place(x - 6.0, line(k, y)), by(plain, alpha))));
        }
        // The bars, and how long.
        let mut w = s.clone();
        let mut long = vec![];
        let mut id = 0x7F + taken;
        for (k, (now, then)) in bars.into_iter().enumerate() {
            let then = then.unwrap_or(now);
            let (low, high) = (now.min(then), now.max(then));
            let y = line(k, 0.0) + (y + 7.0);
            want.push((id, (true, place(x + 67.0, y), by(plain, alpha))));
            long.push((id, low * 96.0 * 0.125));
            id += 1;
            if now != then {
                let light = ((next(&mut w) * 155.0 + 100.0) * dim) as u32;
                let c = if now < then { by(better, light) } else if kind == 8 { by(better, alpha) } else { by(worse, light) };
                want.push((id, (true, place(low * 96.0 + (x + 67.0), y), c)));
                long.push((id, (high - low) * 96.0 * 0.125));
                id += 1;
            }
        }
        prop_assert_eq!(word(&after, TAKEN), id - 0x7F);
        for id in 0x52..0xA8 {
            let had = want.iter().find(|p| p.0 == id).map_or(picture(&s, id), |p| p.1);
            prop_assert_eq!(picture(&after, id), had, "{:#X}", id);
            let r = RECORDS + 0x20 * id;
            let had = long.iter().find(|p| p.0 == id).map_or([word(&s, r + 8), word(&s, r + 0xC)], |p| [p.1.to_bits(), 0.625f32.to_bits()]);
            prop_assert_eq!([word(&after, r + 8), word(&after, r + 0xC)], had, "{:#X}", id);
        }
    }
}
