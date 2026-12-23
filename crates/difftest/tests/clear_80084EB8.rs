//! The screen and a view cleared (func_80084EB8, func_8008528C, func_800857B0).
//! Recompiled C vs Rust, and a model of the display list beside.

// Tests are named after the functions (func_80084EB8), capitals included.
#![allow(non_snake_case)]

use difftest::{compare, State};
use game::misc::{self, RECORDS_170};
use game::recomp::{reg::*, RecompFn};
use game::render::DL_HEAD;
use proptest::prelude::*;

fn word(s: &State, a: u32) -> u32 {
    s.rdram.as_words()[((a - 0x8000_0000) / 4) as usize]
}

fn sext(v: u32) -> u64 {
    v as i32 as i64 as u64
}

fn wr(s: &mut State, a: u32, v: u32) {
    s.rdram.mem().write_u32(a, v);
}

fn wh(s: &mut State, a: u32, v: u16) {
    s.rdram.mem().write_u16(a, v);
}

const SP_AT: u32 = 0x803F_0000;
const LIST: u32 = 0x8030_0000;
/// The image's width, height and bits a pixel; where it is, where its depths are, whether
/// they are cleared too; the screen's colour.
const SIZE: u32 = 0x8011_4470;
const IMAGE: u32 = 0x800D_9DB4;
const DEPTHS: u32 = 0x8011_4528;
const WITH_DEPTHS: u32 = 0x800A_4740;
const COLOUR: u32 = 0x8014_88B8;

#[derive(Clone, Debug)]
struct Case {
    seed: u64,
    size: [i16; 3],
    view: [i32; 4],
    k: u32,
    depths: u32,
    images: [u32; 2],
    skip: [u32; 3],
    colours: [u32; 6],
}

fn case() -> BoxedStrategy<Case> {
    let part = || prop_oneof![6 => -20i32..330, 1 => -2000i32..2000, 1 => -10_000_000i32..10_000_000];
    let colour = || prop_oneof![6 => 0u32..256, 2 => 248u32..256, 1 => any::<u32>()];
    let flag = || prop_oneof![2 => Just(0u32), 1 => Just(1u32), 1 => any::<u32>()];
    let image = || (0x20_0000u32..0x30_0000, any::<bool>()).prop_map(|(a, plain)| a & !7 | if plain { 0x8000_0000 } else { 0xA000_0000 });
    (
        (any::<u64>(), (prop_oneof![2 => Just(320i16), 1 => Just(640i16), 1 => any::<i16>()], prop_oneof![2 => Just(240i16), 1 => Just(480i16), 1 => any::<i16>()], prop_oneof![5 => Just(16i16), 3 => Just(32i16), 1 => any::<i16>()])),
        (prop_oneof![2 => Just([0i32, 0, 320, 240]), 3 => [part(), part(), part(), part()]], 0u32..5, flag(), [image(), image()]),
        ([flag(), flag(), flag()], [colour(), colour(), colour(), colour(), colour(), colour()]),
    )
        .prop_map(|((seed, size), (view, k, depths, images), (skip, colours))| Case { seed, size: size.into(), view, k, depths, images, skip, colours })
        .boxed()
}

fn put(c: &Case, k: u32) -> State {
    let mut s = State::new();
    s.randomise_registers(c.seed);
    s.ctx.gpr[SP] = sext(SP_AT);
    if c.seed & 1 != 0 {
        s.ctx.gpr[RA] ^= 0x5A5A_0000_0000_0000;
    }
    s.randomise_memory(c.seed ^ 0x4EB8, SP_AT - 0x100, 0x140);
    s.randomise_memory(c.seed ^ 0x4EB9, LIST, 0x100);
    for (i, &x) in (0..).zip(&c.size) {
        wh(&mut s, SIZE + 2 * i, x as u16);
    }
    for (i, &x) in (0..).zip(&c.view) {
        wr(&mut s, RECORDS_170 + 0x170 * k + 0x20 + 4 * i, x as u32);
    }
    wr(&mut s, WITH_DEPTHS, c.depths);
    wr(&mut s, IMAGE, c.images[0]);
    wr(&mut s, DEPTHS, c.images[1]);
    wr(&mut s, DL_HEAD, LIST);
    s
}

type Commands = Vec<(u32, u32)>;

const WAIT: (u32, u32) = (0xE700_0000, 0);
const FILLS: (u32, u32) = (0xE300_0A01, 0x0030_0000);
const DRAWS: (u32, u32) = (0xE300_0A01, 0);

/// The view's box on the image.
fn on_image(c: &Case) -> [i32; 4] {
    let scale = [f64::from(c.size[0]) / 320.0, f64::from(c.size[1]) / 240.0];
    [0, 1, 2, 3].map(|i| (f64::from(c.view[i]) * scale[i % 2]).trunc() as i32)
}

/// A box filled, its last column and row left out.
fn filled(out: &mut Commands, colour: u32, [x0, y0, x1, y1]: [i32; 4]) {
    let corner = |x: i32, y: i32| (x as u32 & 0x3FF) << 14 | (y as u32 & 0x3FF) << 2;
    out.push((0xF700_0000, colour));
    out.push((0xF600_0000 | corner(x1.wrapping_sub(1), y1.wrapping_sub(1)), corner(x0, y0)));
}

/// The image to draw to: `how` its bits a pixel (2 for 16, 3 for 32).
fn drawn_to(c: &Case, how: u32, at: u32) -> (u32, u32) {
    (0xFF00_0000 | how << 19 | c.size[0].wrapping_sub(1) as u32 & 0xFFF, at & 0x1FFF_FFFF)
}

/// What the two clears of the whole screen begin with.
fn begun(c: &Case) -> Commands {
    let mut out = vec![];
    if c.depths != 0 {
        out.extend([WAIT, FILLS, drawn_to(c, 2, c.images[1])]);
        filled(&mut out, 0xFFFC_FFFC, on_image(c));
    }
    out.extend([WAIT, drawn_to(c, if c.size[2] == 32 { 3 } else { 2 }, c.images[0])]);
    out
}

/// The colour to fill with, for three bytes.
fn shade(c: &Case, rgb: &[u32]) -> u32 {
    if c.size[2] != 16 {
        return 0xFF;
    }
    let [r, g, b] = [0, 1, 2].map(|k| (rgb[k] as i16).wrapping_add(4).min(255) as u32);
    let pixel = (r >> 3 & 31) << 11 | (g >> 3 & 31) << 6 | (b >> 3 & 31) << 1 | 1;
    pixel << 16 | pixel
}

fn check(name: &str, port: RecompFn, s: &State, want: &Commands) -> Result<(), TestCaseError> {
    let after = compare(name, port, s).map_err(|d| TestCaseError::fail(d.to_string()))?;
    let many = (word(&after, DL_HEAD) - LIST) / 8;
    let list: Commands = (0..many).map(|k| (word(&after, LIST + 8 * k), word(&after, LIST + 8 * k + 4))).collect();
    prop_assert_eq!(&list, want);
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2048))]

    #[test]
    fn func_80084EB8(c in case()) {
        let mut s = put(&c, 0);
        for k in 0..3 {
            wh(&mut s, COLOUR + 2 * k, c.colours[k as usize] as u16);
        }
        s.ctx.gpr[A0] = sext(c.skip[0]);
        let mut want = begun(&c);
        if c.skip[0] == 0 {
            filled(&mut want, shade(&c, &c.colours), on_image(&c));
            want.push(WAIT);
        }
        want.push(DRAWS);
        check("func_80084EB8", misc::func_80084EB8, &s, &want)?;
    }

    #[test]
    fn func_8008528C(c in case()) {
        let mut s = put(&c, 0);
        for (r, v) in [(A0, c.skip[0]), (A1, c.skip[1]), (A2, c.skip[2]), (A3, c.colours[0])] {
            s.ctx.gpr[r] = sext(v);
        }
        for k in 1..6 {
            wr(&mut s, SP_AT + 0xC + 4 * k, c.colours[k as usize]);
        }
        let mut want = begun(&c);
        let [x0, y0, x1, y1] = on_image(&c);
        let middle = y0.wrapping_add(y1) / 2;
        if c.skip[0] == 0 && c.skip[1] == 0 {
            filled(&mut want, shade(&c, &c.colours[..3]), [x0, y0, x1, middle]);
        }
        if c.skip[0] == 0 && c.skip[2] == 0 {
            filled(&mut want, shade(&c, &c.colours[3..]), [x0, middle, x1, y1]);
        }
        want.push(DRAWS);
        check("func_8008528C", misc::func_8008528C, &s, &want)?;
    }

    #[test]
    fn func_800857B0(c in case()) {
        let mut s = put(&c, c.k);
        for (r, v) in [(A0, c.k), (A1, c.colours[0]), (A2, c.colours[1]), (A3, c.colours[2])] {
            s.ctx.gpr[r] = sext(v);
        }
        let mut want = vec![WAIT, FILLS, drawn_to(&c, if c.size[2] == 32 { 3 } else { 2 }, c.images[0])];
        filled(&mut want, shade(&c, &c.colours), on_image(&c));
        want.extend([WAIT, DRAWS, WAIT]);
        check("func_800857B0", misc::func_800857B0, &s, &want)?;
    }
}
