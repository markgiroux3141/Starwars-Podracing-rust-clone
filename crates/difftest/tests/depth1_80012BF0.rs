//! Depth 1 at 0x80012BF0 (game::misc): the text drawer, which walks a
//! string with `~` escapes (colours, effects, centring, newlines, segments)
//! and draws glyphs and accents through `func_80011F38`. Recompiled C vs
//! Rust with the callees as C. The model walks the string by the statement
//! and replays each callee's C on a copy of the state in the same order
//! with the same arguments (and the `s` registers the callees save), adding
//! the function's own appends and frame stores; whole RDRAM is compared.

// Tests are named after the functions (func_80012BF0), capitals included.
#![allow(non_snake_case)]

use difftest::{compare, rom::baserom, Rng, State};
use game::imports;
use game::misc::{self, HALF_PAIR, POINTER_SELECTED};
use game::recomp::reg::*;
use game::render::{DL_HEAD, TEXT_BOX};
use proptest::prelude::*;

fn sext(v: u32) -> u64 {
    v as i32 as i64 as u64
}

/// The s16 value of a word's low half, as a sign-extended word.
fn s16(v: u32) -> u32 {
    v as u16 as i16 as i32 as u32
}

const SP_AT: u32 = 0x803F_0000;
const FRAME: u32 = SP_AT - 0x100;
const STR: u32 = 0x8030_0000;
const FONT: u32 = 0x8030_1000;
/// A second font, for the widths (`POINTER_SELECTED`).
const WFONT: u32 = 0x8030_1100;
const GLYPHS: u32 = 0x8030_2000;
const EXT: u32 = 0x8030_3000;
const WGLYPHS: u32 = 0x8030_4000;
const DL: u32 = 0x8031_0000;
const SCREEN: u32 = 0x8011_4470;
/// The selected segment.
const K: u32 = 0x800A_1CA4;
/// Draw only the selected segment.
const ONLY: u32 = 0x800D_6910;
const COLOUR: u32 = 0x800A_1CCC;
const COLOURS: u32 = 0x800A_1CA8;
const MAP: u32 = 0x800A_1C86;
const PAIRS: u32 = 0x800A_1CD8;
const END: u32 = 0x800A_1CD4;
const FLAG: u32 = 0x800D_6938;

// Frame slots (offsets from the function's sp).
const PTR: u32 = 0x68;
const FOUR: u32 = 0xB0;
const OUTLINE: u32 = 0xB4;
const SHADOW: u32 = 0xB8;
const COUNT: u32 = 0xC4;
const ADV: u32 = 0xE8;
const ACC_PAGE: u32 = 0xD0;
const GT: u32 = 0xEC;
const GS: u32 = 0xEE;
const GH: u32 = 0xF0;
const GW: u32 = 0xF2;
const GOY: u32 = 0xF4;
const Y: u32 = 0xF8;
const X: u32 = 0xFA;
const X0: u32 = 0xFE;

/// The ROM's data segment, so the tables the function reads (colours, the
/// accent map and pairs) are the game's unless a case overwrites them.
fn load_data(s: &mut State) {
    let rom = baserom();
    let mut m = s.rdram.mem();
    for va in (0x8009_8000u32..0x800A_E8B0).step_by(4) {
        let o = (va - 0x8000_0400 + 0x1000) as usize;
        m.write_u32(va, u32::from_be_bytes(rom[o..o + 4].try_into().unwrap()));
    }
}

/// The statement, over a copy of the input state.
struct Model {
    w: State,
    /// `s0`..`s3` (low words), which `func_800129E4` saves in its frame.
    s: [u32; 4],
    fp: u32,
    s7: u32,
    font: u32,
    p: u32,
}

impl Model {
    fn b(&mut self, a: u32) -> u32 {
        u32::from(self.w.rdram.mem().read_u8(a))
    }
    fn h(&mut self, a: u32) -> u32 {
        self.w.rdram.mem().read_i16(a) as i32 as u32
    }
    fn wd(&mut self, a: u32) -> u32 {
        self.w.rdram.mem().read_u32(a)
    }
    fn set_w(&mut self, a: u32, v: u32) {
        self.w.rdram.mem().write_u32(a, v);
    }
    fn set_h(&mut self, a: u32, v: u32) {
        self.w.rdram.mem().write_u16(a, v as u16);
    }
    fn fh(&mut self, off: u32) -> u32 {
        self.h(FRAME + off)
    }
    fn set_fh(&mut self, off: u32, v: u32) {
        self.set_h(FRAME + off, v);
    }

    /// Two words at the display-list head (the head first, advanced by 8);
    /// returns the old head.
    fn append(&mut self, a: u32, b: u32) -> u32 {
        let head = self.wd(DL_HEAD);
        self.set_w(DL_HEAD, head.wrapping_add(8));
        self.set_w(head, a);
        self.set_w(head.wrapping_add(4), b);
        head
    }

    /// `func_80011F38(x, y, ox, oy, w, h, s, t, tile)`'s C.
    fn glyph(&mut self, x: u32, y: u32, g: [u32; 7]) {
        for k in 0..5 {
            self.set_w(FRAME + 0x10 + 4 * k as u32, g[2 + k]);
        }
        let c = &mut self.w.ctx.gpr;
        (c[SP], c[A0], c[A1], c[A2], c[A3]) = (sext(FRAME), sext(x), sext(y), sext(g[0]), sext(g[1]));
        self.w.run(imports::func_80011F38);
    }

    /// The current glyph: `ox, oy, w, h, s, t, tile`.
    fn current(&mut self) -> [u32; 7] {
        [self.fp, self.fh(GOY), self.fh(GW), self.fh(GH), self.fh(GS), self.fh(GT), self.s7]
    }

    /// The outline, shadow or four sides of the current glyph at the cursor.
    fn effect(&mut self, regular: bool) {
        let (x, y) = (self.fh(X), self.fh(Y));
        let at = |d: i32, v: u32| s16(v.wrapping_add(d as u32));
        let (outline, shadow, four) = (self.wd(FRAME + OUTLINE) != 0, self.wd(FRAME + SHADOW) != 0, self.wd(FRAME + FOUR) != 0);
        let offsets: &[(i32, i32)] = if outline {
            &[(-1, -1), (1, 1), (1, -1), (-1, 1), (-1, 0), (1, 0), (0, -1), (0, 1)]
        } else if shadow {
            &[(1, 1)]
        } else if four {
            &[(-1, 0), (1, 0), (0, -1), (0, 1)]
        } else {
            return;
        };
        let alpha = self.b(COLOUR + 3);
        self.s[0] = self.append(0xFA00_0000, alpha);
        for &(dx, dy) in offsets {
            let g = self.current();
            self.glyph(at(dx, x), at(dy, y), g);
        }
        let colour = self.wd(COLOUR);
        self.s[0] = self.append(0xFA00_0000, colour);
        if outline {
            (self.s[3], self.s[1]) = (at(-1, x), at(1, x));
        } else if !shadow && regular {
            self.s[1] = at(1, x);
        }
    }

    /// Make record `r` the current glyph; its page.
    fn load(&mut self, r: u32) -> u32 {
        let format = self.wd(self.font);
        let v = [self.h(r + 4), self.h(r + 0xC), self.h(r + 0xE), self.h(r + 8), self.h(r + 0xA)];
        for (off, v) in [GOY, GW, GH, GS, GT].into_iter().zip(v) {
            self.set_fh(off, v);
        }
        self.fp = self.h(r + 6);
        self.s7 = if format == 0 { self.b(r + 1) } else { 0 };
        self.b(r)
    }

    /// The accent slots `p, tile, t, s, h, w, oy, ox` from the current glyph.
    fn set_aside(&mut self, page: u32) {
        let g = self.current();
        for (off, v) in [(0xDE, g[0]), (0xD2, g[6]), (0xDC, g[1]), (0xDA, g[2]), (0xD8, g[3]), (0xD6, g[4]), (0xD4, g[5])] {
            self.set_fh(off, v);
        }
        self.set_fh(ACC_PAGE, page);
    }

    /// `func_800129E4(s, [POINTER_SELECTED])`'s C.
    fn width(&mut self, s: u32) -> u32 {
        let font = self.wd(POINTER_SELECTED);
        let c = &mut self.w.ctx.gpr;
        (c[SP], c[A0], c[A1]) = (sext(FRAME), sext(s), sext(font));
        for (r, v) in [S0, S1, S2, S3].into_iter().zip(self.s) {
            c[r] = sext(v);
        }
        self.w.run(imports::func_800129E4);
        self.w.ctx.gpr[V0] as u32
    }

    fn draw(&mut self, code: u32) {
        let font = self.font;
        self.set_fh(ADV, 0);
        self.set_fh(ACC_PAGE, (-5i32) as u32);
        let mut c = code;
        let ext = self.wd(font + 0x60);
        if code >= 0x97 && ext != 0 {
            let k = self.b(MAP + code);
            if k != 0xFF {
                let pair = PAIRS + 2 * k;
                self.set_w(FRAME + 0x5C, pair);
                let g = self.b(pair);
                if g == 0xFF {
                    c = self.b(pair + 1);
                    if c == 0xFF {
                        c = 0;
                    }
                } else {
                    let r = ext.wrapping_add(16 * g);
                    self.s[2] = r;
                    let y = self.fh(Y);
                    self.set_fh(0xE0, y);
                    let page = if self.h(r + 8) == u32::MAX { (-2i32) as u32 } else { self.load(r) };
                    self.set_aside(page);
                    let x = self.fh(X);
                    self.set_fh(0xE2, x);
                    self.effect(false);
                    let d = self.b(pair + 1);
                    if d == 0xFF {
                        let a = self.h(r + 2);
                        self.set_fh(ADV, a);
                        c = 0;
                    } else {
                        c = d;
                    }
                }
            }
        }
        let mut page = (-2i32) as u32;
        if c != 0 {
            if (0x61..0x7B).contains(&c) && self.b(font + 0x5B) < 0x61 {
                c -= 0x20;
            }
            let table = self.wd(font + 0x5C);
            let (first, last) = (self.b(font + 0x5A), self.b(font + 0x5B));
            if table != 0 && c >= first {
                let r = table.wrapping_add(16 * (c - first));
                self.s[2] = r;
                if c <= last {
                    if self.h(r + 8) != u32::MAX {
                        page = self.load(r);
                    }
                    let a = self.h(r + 2);
                    self.set_fh(ADV, a);
                } else {
                    self.set_fh(ADV, 0);
                }
            } else {
                self.set_fh(ADV, 0);
            }
        }
        if c != 0 && page == self.p {
            self.effect(true);
            let (x, y) = (self.fh(X), self.fh(Y));
            let g = self.current();
            self.glyph(x, y, g);
        }
        if self.fh(ACC_PAGE) == self.p {
            let v: Vec<u32> = [0xE2, 0xE0, 0xDE, 0xDC, 0xDA, 0xD8, 0xD6, 0xD4, 0xD2].into_iter().map(|o| self.fh(o)).collect();
            self.glyph(v[0], v[1], [v[2], v[3], v[4], v[5], v[6], v[7], v[8]]);
        }
        let x = self.fh(X).wrapping_add(self.fh(ADV));
        self.set_fh(X, x);
    }

    /// One character (or escape) at `[sp + 0x68]`.
    fn step(&mut self) {
        let mut ptr = self.wd(FRAME + PTR);
        let ch = self.b(ptr);
        let code = if ch != 0x7E {
            ch
        } else {
            ptr = ptr.wrapping_add(1);
            self.set_w(FRAME + PTR, ptr);
            let e = self.b(ptr);
            let toggle = |m: &mut Model, off: u32| {
                let f = m.wd(FRAME + off);
                m.set_w(FRAME + off, u32::from(f == 0));
            };
            match e as u8 {
                0x30..=0x39 => {
                    let t = COLOURS + 3 * (e - 0x30);
                    let (r, g, b, a) = (self.b(t), self.b(t + 1), self.b(t + 2), self.b(COLOUR + 3));
                    self.w.rdram.mem().write_u8(FRAME + 0xBF, 0);
                    let c = &mut self.w.ctx.gpr;
                    (c[SP], c[A0], c[A1], c[A2], c[A3]) = (sext(FRAME), r.into(), g.into(), b.into(), a.into());
                    self.w.run(imports::func_80011F04);
                    let colour = self.wd(COLOUR);
                    self.s[0] = self.append(0xFA00_0000, colour);
                    self.b(FRAME + 0xBF)
                }
                b'b' => {
                    let n = self.wd(FRAME + COUNT).wrapping_add(1);
                    self.set_w(FRAME + COUNT, n);
                    0
                }
                b'c' | b'r' => {
                    let w = self.width(ptr.wrapping_add(1));
                    let d = if e == u32::from(b'c') { ((w as i32) / 2) as u32 } else { w };
                    let x = self.fh(X0).wrapping_sub(d);
                    self.set_h(HALF_PAIR, x);
                    self.set_fh(X, x);
                    0
                }
                b'k' => {
                    toggle(self, FOUR);
                    0
                }
                b'o' => {
                    toggle(self, OUTLINE);
                    0
                }
                b's' => {
                    toggle(self, SHADOW);
                    0
                }
                b'p' => {
                    for off in [SHADOW, OUTLINE, FOUR] {
                        self.set_w(FRAME + off, 0);
                    }
                    0
                }
                b'n' => {
                    let x0 = self.fh(X0);
                    self.set_h(HALF_PAIR, x0);
                    self.set_fh(X, x0);
                    let y = self.fh(Y).wrapping_add(self.h(self.font + 0x4C));
                    self.set_fh(Y, y);
                    0
                }
                b't' => 0x7E,
                b'~' => 0,
                _ => e,
            }
        };
        if self.wd(ONLY) == 0 || self.wd(FRAME + COUNT) == self.wd(K) {
            self.draw(code);
        }
    }
}

fn model(s: &State) -> State {
    let g = |r: usize| s.ctx.gpr[r] as u32;
    let mut m = Model { w: s.clone(), s: [0, g(A0), g(S2), g(S3)], fp: 0, s7: 0, font: g(A1), p: s16(g(A2)) };
    for (off, r) in [(0x34, S1), (0x54, RA), (0x30, S0), (0x104, A1), (0x108, A2), (0x50, FP), (0x4C, S7), (0x48, S6), (0x44, S5), (0x40, S4), (0x3C, S3), (0x38, S2)] {
        m.set_w(FRAME + off, g(r));
    }
    for off in [SHADOW, OUTLINE, FOUR] {
        m.set_w(FRAME + off, 0);
    }
    let (x0, y0) = (m.h(HALF_PAIR), m.h(HALF_PAIR + 2));
    m.set_fh(X, x0);
    m.set_fh(X0, x0);
    m.set_fh(Y, y0);
    {
        let c = &mut m.w.ctx.gpr;
        (c[SP], c[A0], c[A1], c[S0]) = (sext(FRAME), sext(g(A1)), sext(m.p), 0);
    }
    m.w.run(imports::func_800125E4);
    m.set_w(FRAME + COUNT, 0);
    let text = g(A0);
    if m.b(text) != 0 && (m.wd(K) as i32) >= 0 {
        m.set_w(FRAME + PTR, text);
        // QUIRK: ox and tile from the uninitialised frame halfwords.
        m.fp = m.fh(0xF6);
        m.s7 = m.fh(0xEA);
        loop {
            m.step();
            let ptr = m.wd(FRAME + PTR).wrapping_add(1);
            m.set_w(FRAME + PTR, ptr);
            if m.b(ptr) == 0 {
                break;
            }
            if (m.wd(K) as i32) < (m.wd(FRAME + COUNT) as i32) {
                let (fp, s7) = (m.fp, m.s7);
                m.set_fh(0xF6, fp);
                m.set_fh(0xEA, s7);
                break;
            }
        }
    }
    let head = m.wd(DL_HEAD);
    m.set_w(DL_HEAD, head.wrapping_add(8));
    let (x, y) = (m.fh(X), m.fh(Y));
    m.set_h(END, x);
    m.set_h(END + 2, y);
    m.set_w(head, 0xE700_0000);
    m.set_w(head.wrapping_add(4), 0);
    m.w
}

/// A font's fields this function and the width read.
#[derive(Debug, Clone)]
struct Font {
    format: u32,
    count: i32,
    line: i16,
    first: u8,
    last: u8,
    table: bool,
    ext: bool,
}

#[derive(Debug, Clone)]
struct Input {
    seed: u64,
    text: Vec<u8>,
    page: i16,
    page_hi: u16,
    font: Font,
    /// The width font: `None` for `font` itself.
    wfont: Option<Font>,
    k: i32,
    only: u32,
    x0: i16,
    y0: i16,
    colour: u32,
    flag: u32,
    /// Random colour, map and pair tables instead of the ROM's.
    random_tables: bool,
    screen: (i16, i16),
    bbox: [i16; 4],
}

fn write_font(m: &mut n64mem::Mem, at: u32, f: &Font, table: u32, ext: u32) {
    m.write_u32(at, f.format);
    m.write_u32(at + 4, f.count as u32);
    m.write_u16(at + 0x4C, f.line as u16);
    m.write_u8(at + 0x5A, f.first);
    m.write_u8(at + 0x5B, f.last);
    m.write_u32(at + 0x5C, if f.table { table } else { 0 });
    m.write_u32(at + 0x60, if f.ext { ext } else { 0 });
}

fn setup(inp: &Input) -> State {
    let mut s = State::new();
    load_data(&mut s);
    let seed = inp.seed;
    s.randomise_registers(seed);
    s.randomise_memory(seed ^ 0x5EED, DL, 0x8000);
    s.randomise_memory(seed ^ 0xF4A3, SP_AT - 0x200, 0x200);
    s.randomise_memory(seed ^ 0xF0, FONT, 0x200);
    for (k, at) in [GLYPHS, EXT, WGLYPHS].into_iter().enumerate() {
        s.randomise_memory(seed ^ (0x6170 + k as u64), at, 0x1000);
    }
    s.ctx.gpr[SP] = sext(SP_AT);
    let mut rng = Rng::new(seed ^ 0x7E7E);
    {
        let mut m = s.rdram.mem();
        m.write_bytes(STR, &inp.text);
        write_font(&mut m, FONT, &inp.font, GLYPHS, EXT);
        // Records: mostly on the drawn page, some missing (s = -1).
        for at in [GLYPHS, EXT, WGLYPHS] {
            for r in 0..256u32 {
                let v = rng.next_u32();
                if v % 4 != 0 {
                    m.write_u8(at + 16 * r, inp.page as u8);
                }
                if v % 7 == 0 {
                    m.write_u16(at + 16 * r + 8, 0xFFFF);
                }
            }
        }
        match &inp.wfont {
            Some(f) => {
                write_font(&mut m, WFONT, f, WGLYPHS, EXT);
                m.write_u32(POINTER_SELECTED, WFONT);
            }
            None => m.write_u32(POINTER_SELECTED, FONT),
        }
        if inp.random_tables {
            for i in 0..30 {
                m.write_u8(COLOURS + i, rng.next_u32() as u8);
            }
            for k in 0..128 {
                let v = rng.next_u32();
                let g = match v % 5 {
                    0 => 0xFF,
                    1 | 2 => (v >> 8) as u8 % 64,
                    _ => (v >> 8) as u8,
                };
                let d = match (v >> 16) % 4 {
                    0 => 0xFF,
                    1 | 2 => 0x20 + (v >> 20) as u8 % 0x60,
                    _ => (v >> 24) as u8,
                };
                m.write_u8(PAIRS + 2 * k, g);
                m.write_u8(PAIRS + 2 * k + 1, d);
            }
            // The map lies inside the pair table's span: written last.
            for c in 0x97..=0xFFu32 {
                let v = rng.next_u32();
                let k = match v % 4 {
                    0 => 0xFF,
                    1 | 2 => (v >> 8) as u8 % 48,
                    _ => (v >> 8) as u8 % 128,
                };
                m.write_u8(MAP + c, k);
            }
            m.write_u32(POINTER_SELECTED, if inp.wfont.is_some() { WFONT } else { FONT });
        }
        m.write_u32(DL_HEAD, DL);
        m.write_u32(K, inp.k as u32);
        m.write_u32(ONLY, inp.only);
        m.write_u16(HALF_PAIR, inp.x0 as u16);
        m.write_u16(HALF_PAIR + 2, inp.y0 as u16);
        m.write_u32(COLOUR, inp.colour);
        m.write_u32(FLAG, inp.flag);
        m.write_u16(SCREEN, inp.screen.0 as u16);
        m.write_u16(SCREEN + 2, inp.screen.1 as u16);
        for (i, v) in inp.bbox.iter().enumerate() {
            m.write_u16(TEXT_BOX + 2 * i as u32, *v as u16);
        }
    }
    s.ctx.gpr[A0] = sext(STR);
    s.ctx.gpr[A1] = sext(FONT);
    s.ctx.gpr[A2] = sext(u32::from(inp.page_hi) << 16 | u32::from(inp.page as u16));
    s
}

fn check(inp: &Input) -> Result<(), TestCaseError> {
    let s = setup(inp);
    let want = model(&s);
    let after = compare("func_80012BF0", misc::func_80012BF0, &s).map_err(|d| TestCaseError::fail(d.to_string()))?;
    let (a, w) = (after.rdram.as_words(), want.rdram.as_words());
    if let Some(i) = (0..a.len()).find(|&i| a[i] != w[i]) {
        return Err(TestCaseError::fail(format!("word {:#010X}: {:#010X}, model {:#010X}", 0x8000_0000 + 4 * i as u32, a[i], w[i])));
    }
    Ok(())
}

/// String tokens: plain characters (no `~`), lowercase, high characters,
/// the escapes, and `~` with any other byte.
fn token() -> BoxedStrategy<Vec<u8>> {
    prop_oneof![
        4 => (0x20u8..0x7E).prop_filter("no ~", |c| *c != b'~').prop_map(|c| vec![c]),
        2 => (b'a'..=b'z').prop_map(|c| vec![c]),
        3 => (0x97u8..=0xFF).prop_map(|c| vec![c]),
        1 => (0x7Fu8..0x97).prop_map(|c| vec![c]),
        5 => prop::sample::select(b"0123456789bcknoprst~".to_vec()).prop_map(|e| vec![b'~', e]),
        1 => (1u8..=0xFF).prop_map(|e| vec![b'~', e]),
    ]
    .boxed()
}

/// A string, sometimes with the QUIRK `~` before a NUL and a tail after it.
fn text() -> BoxedStrategy<Vec<u8>> {
    (prop::collection::vec(token(), 0..24), prop_oneof![4 => Just(None), 1 => prop::collection::vec(token(), 0..6).prop_map(Some)])
        .prop_map(|(t, tail)| {
            let mut v = t.concat();
            if let Some(tail) = tail {
                v.extend_from_slice(b"~\0");
                v.extend(tail.concat());
            }
            v.push(0);
            v
        })
        .boxed()
}

fn font() -> BoxedStrategy<Font> {
    (
        prop_oneof![3 => Just(0u32), 2 => 1u32..4, 1 => any::<u32>()],
        prop_oneof![3 => 0i32..8, 1 => any::<i32>()],
        prop_oneof![3 => 0i16..24, 1 => any::<i16>()],
        prop_oneof![Just(0u8), 0x20u8..0x41],
        prop_oneof![0x5Au8..=0x62, 0x7Au8..=0xFF],
        prop_oneof![4 => Just(true), 1 => Just(false)],
        prop_oneof![3 => Just(true), 1 => Just(false)],
    )
        .prop_map(|(format, count, line, first, last, table, ext)| Font { format, count, line, first, last, table, ext })
        .boxed()
}

fn page() -> BoxedStrategy<i16> {
    prop_oneof![6 => 0i16..4, 1 => Just(-2i16), 1 => Just(-5i16), 1 => any::<i16>()].boxed()
}

fn input() -> BoxedStrategy<Input> {
    let a = (any::<u64>(), text(), page(), any::<u16>(), font(), prop_oneof![1 => Just(None), 1 => font().prop_map(Some)]);
    let b = (
        prop_oneof![4 => 0i32..3, 1 => Just(-1i32), 1 => any::<i32>()],
        prop_oneof![1 => Just(0u32), 1 => Just(1u32), 1 => any::<u32>()],
        any::<i16>(),
        any::<i16>(),
        any::<u32>(),
        any::<u32>(),
        any::<bool>(),
    );
    let c = (
        prop_oneof![
            3 => (prop::sample::select(vec![320i16, 640]), prop::sample::select(vec![240i16, 480])),
            1 => (any::<i16>(), any::<i16>()),
        ],
        prop_oneof![1 => Just([i16::MAX, i16::MIN, i16::MAX, i16::MIN]), 1 => prop::array::uniform4(any::<i16>())],
    );
    (a, b, c)
        .prop_map(|((seed, text, page, page_hi, font, wfont), (k, only, x0, y0, colour, flag, random_tables), (screen, bbox))| Input {
            seed,
            text,
            page,
            page_hi,
            font,
            wfont,
            k,
            only,
            x0,
            y0,
            colour,
            flag,
            random_tables,
            screen,
            bbox,
        })
        .boxed()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    /// Escapes of every kind, effects, accents (ROM and random tables),
    /// lowercase folding, segments, pages including the -2 and -5 QUIRKs,
    /// and the uninitialised frame (randomised per case).
    #[test]
    fn func_80012BF0(inp in input()) {
        check(&inp)?;
    }
}

fn base(text: &[u8], page: i16) -> Input {
    Input {
        seed: 7,
        text: text.to_vec(),
        page,
        page_hi: 0,
        font: Font { format: 0, count: 4, line: 12, first: 0x20, last: 0x7E, table: true, ext: true },
        wfont: None,
        k: 0,
        only: 0,
        x0: 40,
        y0: 50,
        colour: 0x1122_3344,
        flag: 1,
        random_tables: false,
        screen: (320, 240),
        bbox: [i16::MAX, i16::MIN, i16::MAX, i16::MIN],
    }
}

/// Constructed cases for paths random strings reach rarely.
#[test]
fn func_80012BF0_cases() {
    let cases: Vec<Input> = vec![
        // The QUIRK `~` before the NUL: the walk goes on into the tail.
        base(b"AB~\0CD~oEF\0", 0),
        // Effects then widths: s0..s3 as the effects leave them reach the
        // width's frame.
        base(b"~oA~cB~sC~rD~kE~cF~p~1G\0", 0),
        // Accents (the ROM's map: 0xC0.. are accented capitals) with each effect.
        base(b"\xC0\xC1~o\xC9~s\xD1~k\xE0~p\xFF\0", 0),
        // QUIRK: page -2 draws the current glyph for missing ones; -5 the
        // accent slots at every character.
        base(b"\xC0A~o\x01B\xE9~1C\0", -2),
        base(b"\xC0A~o\x01B\xE9~1C\0", -5),
        // Segments: only segment 1 drawn; the walk stops after it.
        Input { only: 1, k: 1, ..base(b"AB~bCD~bEF~bGH\0", 0) },
        Input { only: 0, k: 0, ..base(b"AB~bCD~bEF\0", 0) },
        // Newlines and lowercase with a font without lowercase.
        Input { font: Font { last: 0x5A, ..base(b"", 0).font }, ..base(b"ab~ncd~t~~z\0", 0) },
        // A negative K or an empty string: nothing but the sync.
        Input { k: -1, ..base(b"AB\0", 0) },
        base(b"\0", 0),
    ];
    for (i, mut inp) in cases.into_iter().enumerate() {
        for seed in 0..4 {
            inp.seed = seed * 0x1_0001 + i as u64;
            check(&inp).unwrap_or_else(|e| panic!("case {i} seed {seed}: {e}"));
        }
    }
}
