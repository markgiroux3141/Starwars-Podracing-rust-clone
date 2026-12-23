//! Depth 1: func_8003BAB0 (game::render), a textured screen rectangle:
//! clip tests, the texture load by size, and a texture rectangle or a quad
//! (func_8003B324 / func_8003B860). Recompiled C vs Rust with the callees
//! as C. The model builds the display list by the statement and replays
//! the callees' C on a copy of the state with the same arguments; whole
//! RDRAM is compared.

// Tests are named after the functions (func_8003BAB0), capitals included.
#![allow(non_snake_case)]

use difftest::rom::baserom;
use difftest::{compare, State};
use game::imports;
use game::recomp::{reg::*, RecompFn};
use game::render;
use proptest::prelude::*;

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

const SP_AT: u32 = 0x803F_0000;

fn state(seed: u64) -> State {
    let mut s = State::new();
    s.randomise_registers(seed);
    s.ctx.gpr[SP] = sext(SP_AT);
    load_data(&mut s);
    s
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

fn wf(s: &mut State, a: u32, v: f32) {
    wr(s, a, v.to_bits());
}

fn rf(s: &State, a: u32) -> f32 {
    f32::from_bits(word(s, a))
}

/// Runs a callee's C on `w` with `sp` at `SP_AT - frame` and `regs` set
/// (arguments, and the registers the port holds at the call); returns
/// `v0`.
fn call_c(w: &mut State, frame: u32, regs: &[(usize, u64)], f: RecompFn) -> u64 {
    for &(r, v) in regs {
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

// ---- func_8003BAB0: a textured screen rectangle ----

const GFX: u32 = 0x8030_0000;
const DL: u32 = 0x8031_0000;
const TEX: u32 = 0x8030_0100;
const IMG: u32 = 0x8030_0200;
const CLIP: u32 = 0x8011_4540;
const LAST_IMAGE: u32 = 0x800A_48D0;
const SCREEN: u32 = 0x8011_4470;

/// `trunc.w.s` as the host C does it (`cvttss2si`).
fn trunc(x: f32) -> i32 {
    if x > -2147483904.0 && x < 2147483648.0 { x as i32 } else { i32::MIN }
}

/// Appends one command at the cursor.
fn emit(w: &mut State, cur: &mut u32, w0: u32, w1: u32) {
    wr(w, *cur, w0);
    wr(w, *cur + 4, w1);
    *cur += 8;
}

#[derive(Clone, Copy)]
struct Modes {
    cmt: u32,
    maskt: u32,
    cms: u32,
    masks: u32,
}

impl Modes {
    fn word(&self) -> u32 {
        (self.cmt & 3) << 18 | (self.maskt & 0xF) << 14 | (self.cms & 3) << 8 | (self.masks & 0xF) << 4
    }
}

/// The wrap mode and mask for one axis: `mirror` (bit 24/25) takes the mask
/// from the halfword `n`, `fixed` (bit 26/27) mask 5, otherwise clamp.
fn mode(mirror: bool, fixed: bool, n: i16) -> (u32, u32) {
    if mirror {
        (0, if n < 8 { 2 } else if n < 16 { 3 } else { 4 })
    } else if fixed {
        (0, 5)
    } else {
        (2, 0)
    }
}

/// The texture load by size (the statement's step 6).
fn load(w: &mut State, cur: &mut u32, siz: u8, fmt: u32, image: u32, wd: i32, h: i32, modes: Modes, no_dxt: bool) {
    let fmt = (fmt & 7) << 21;
    let load_siz = if siz == 3 { 0x18_0000 } else { 0x10_0000 };
    emit(w, cur, 0xFD00_0000 | fmt | load_siz, image);
    emit(w, cur, 0xF500_0000 | fmt | load_siz, 0x0700_0000 | modes.word());
    emit(w, cur, 0xE600_0000, 0);
    let area = (wd as u32).wrapping_mul(h as u32) as i32;
    let texels = match siz {
        0 => (area.wrapping_add(3) >> 2).wrapping_sub(1),
        1 => (area.wrapping_add(1) >> 1).wrapping_sub(1),
        _ => area.wrapping_sub(1),
    };
    let lrs = if texels < 0x7FF { texels } else { 0x7FF };
    let words = match siz {
        0 => wd / 16,
        1 => wd / 8,
        2 => wd.wrapping_shl(1) / 8,
        _ => wd.wrapping_shl(2) / 8,
    };
    let q = if words > 0 { words } else { 1 };
    let dxt = if no_dxt { 0 } else { (q.wrapping_add(0x7FF) / q) as u32 & 0xFFF };
    emit(w, cur, 0xF300_0000, 0x0700_0000 | ((lrs as u32) & 0xFFF) << 12 | dxt);
    emit(w, cur, 0xE700_0000, 0);
    let (tile_siz, line) = match siz {
        0 => (0, ((wd >> 1).wrapping_add(7)) >> 3),
        1 => (0x8_0000, wd.wrapping_add(7) >> 3),
        2 => (0x10_0000, wd.wrapping_shl(1).wrapping_add(7) >> 3),
        _ => (0x18_0000, wd.wrapping_shl(1).wrapping_add(7) >> 3),
    };
    emit(w, cur, 0xF500_0000 | fmt | tile_siz | ((line as u32) & 0x1FF) << 9, modes.word());
    let sz = |v: i32| ((v.wrapping_sub(1).wrapping_shl(2)) as u32) & 0xFFF;
    emit(w, cur, 0xF200_0000, sz(wd) << 12 | sz(h));
}

fn draw_model(s: &State) -> Option<State> {
    let mut w = s.clone();
    let fr = SP_AT - 0x1E0;
    saves(&mut w, s, 0x1E0, &[(0x34, RA), (0x1E0, A0), (0x1E4, A1), (0x1E8, A2)]);
    let (gfx, tex, img) = (s.ctx.gpr[A0] as u32, s.ctx.gpr[A1] as u32, s.ctx.gpr[A2] as u32);
    let x0 = f32::from_bits(s.ctx.gpr[A3] as u32);
    let (y0, x1, y1) = (rf(&w, SP_AT + 0x10), rf(&w, SP_AT + 0x14), rf(&w, SP_AT + 0x18));
    let arg = |k: u32| word(s, SP_AT + 0x1C + 4 * k) as i32;
    let (px, py, s0, t0, dsdx, dtdy) = (arg(0), arg(1), arg(2), arg(3), arg(4), arg(5));
    let (flip_s, flip_t) = (half(s, SP_AT + 0x36), half(s, SP_AT + 0x3A));
    let flags = word(s, SP_AT + 0x44);
    let h = half(&w, tex + 0xE) as i16 as i32;
    wr(&mut w, fr + 0x1AC, h as u32);
    let siz = byte(&w, tex + 5);
    let k = match siz {
        0 => 15,
        1 => 7,
        2 => 3,
        3 => 1,
        _ => word(&w, fr + 0x160) as i32,
    };
    let wd = (half(&w, img) as i16 as i32).wrapping_add(k) & !k;
    wr(&mut w, fr + 0x1B0, wd as u32);
    let mut cur = word(&w, gfx);
    wr(&mut w, fr + 0x1B4, cur);
    let c = |k: u32| word(s, CLIP + 4 * k) as i32;
    let (xmax, ymax, xmin, ymin) = (c(0), c(1), c(2), c(3));
    if xmax as f32 <= x0 || ymax as f32 <= y0 || x1 < xmin as f32 || y1 < ymin as f32 {
        wr(&mut w, gfx, cur);
        return Some(w);
    }
    if [x0, y0, x1, y1].iter().any(|v| v.is_nan()) {
        return None;
    }
    wr(&mut w, fr + 0x3C, flags & 0x40_0000);
    let (mut big_px, mut big_py) = (word(&w, fr + 0x1D4) as i32, word(&w, fr + 0x1D0) as i32);
    if flags & 0x40_0000 != 0 {
        let clamp = |v: i32, lo: i32, hi: i32| {
            let mut v = v;
            if v < lo {
                v = lo.wrapping_shl(2);
            }
            if hi < v {
                v = hi.wrapping_shl(2);
            }
            v.wrapping_shl(2)
        };
        big_px = clamp(px, xmin, xmax);
        big_py = clamp(py, ymin, ymax);
        wr(&mut w, fr + 0x1D0, big_py as u32);
        wr(&mut w, fr + 0x1D4, big_px as u32);
    }
    let shifted = |a: i32, b: i32, d: i32| ((a.wrapping_sub(b) as u32).wrapping_mul(d as u32) as i32) >> 5;
    let (cx0, s1) = if x0 < xmin as f32 { (xmin.wrapping_shl(2), shifted(xmin, trunc(x0), dsdx).wrapping_add(s0)) } else { (trunc(x0 * 4.0), s0) };
    let (cy0, t1) = if y0 < ymin as f32 { (ymin.wrapping_shl(2), t0.wrapping_sub(shifted(ymin, trunc(y0), dtdy))) } else { (trunc(y0 * 4.0), t0) };
    let cx1 = if xmax as f32 <= x1 { xmax.wrapping_shl(2) } else { trunc(x1 * 4.0) };
    let cy1 = if ymax as f32 <= y1 { ymax.wrapping_shl(2) } else { trunc(y1 * 4.0) };
    for (off, v) in [(0x1CC, cx0), (0x1DC, s1), (0x1C8, cy0), (0x1D8, t1), (0x1C4, cx1), (0x1C0, cy1)] {
        wr(&mut w, fr + off, v as u32);
    }
    let (cms, masks) = mode(flags & 1 << 24 != 0, flags & 1 << 26 != 0, half(&w, tex) as i16);
    let (cmt, maskt) = mode(flags & 1 << 25 != 0, flags & 1 << 27 != 0, half(&w, tex + 2) as i16);
    let modes = Modes { cmt, maskt, cms, masks };
    let image = word(&w, img + 4);
    if word(&w, LAST_IMAGE) != image {
        if siz <= 3 {
            let fmt = u32::from(byte(&w, tex + 4));
            load(&mut w, &mut cur, siz, fmt, image, wd, h, modes, flags & 0x400 != 0);
            wr(&mut w, fr + 0x1B4, cur);
        }
        let image = word(&w, img + 4);
        wr(&mut w, LAST_IMAGE, image);
    }
    let dsdx = if flip_s != 0 { 0i32.wrapping_sub(dsdx) } else { dsdx };
    let dtdy = if flip_t != 0 { 0i32.wrapping_sub(dtdy) } else { dtdy };
    let q = |v: i32| (v as u32) & 0xFFF;
    if flags & 0xC0_0000 == 0 {
        emit(&mut w, &mut cur, 0xE400_0000 | q(cx1) << 12 | q(cy1), q(cx0) << 12 | q(cy0));
        emit(&mut w, &mut cur, 0xE100_0000, (s1 as u32) << 16 | (t1 as u32) & 0xFFFF);
        emit(&mut w, &mut cur, 0xF100_0000, (dsdx as u32) << 16 | (dtdy as u32) & 0xFFFF);
        emit(&mut w, &mut cur, 0xE700_0000, 0);
    } else {
        let (sa, sb) = if flip_s == 0 { (0, wd.wrapping_shl(6)) } else { (wd.wrapping_shl(6), 0) };
        let (ta, tb) = if flip_t == 0 { (0, h.wrapping_shl(6)) } else { (h.wrapping_shl(6), 0) };
        let x = |v: i32| v as u32;
        let regs = [(A0, sext(fr + 0x1B4)), (A1, sext(x(cx0))), (A2, sext(x(cx1))), (A3, sext(x(cy0)))];
        if flags & 0x40_0000 == 0 {
            let (sn, cs) = (word(s, SP_AT + 0x3C), word(s, SP_AT + 0x40));
            if f32::from_bits(sn).is_nan() || f32::from_bits(cs).is_nan() {
                return None;
            }
            for (off, v) in [(0x10, x(cy1)), (0x14, x(sa)), (0x18, x(sb)), (0x1C, x(ta)), (0x20, x(tb)), (0x24, sn), (0x28, cs)] {
                wr(&mut w, fr + off, v);
            }
            call_c(&mut w, 0x1E0, &regs, imports::func_8003B324);
        } else {
            for (off, v) in [(0x10, x(cy1)), (0x14, x(big_px)), (0x18, x(big_py)), (0x1C, x(sa)), (0x20, x(sb)), (0x24, x(ta)), (0x28, x(tb))] {
                wr(&mut w, fr + off, v);
            }
            call_c(&mut w, 0x1E0, &regs, imports::func_8003B860);
        }
        cur = word(&w, fr + 0x1B4);
        emit(&mut w, &mut cur, 0xE700_0000, 0);
        wr(&mut w, fr + 0x1B4, cur);
    }
    wr(&mut w, fr + 0x1B4, cur);
    wr(&mut w, gfx, cur);
    Some(w)
}

#[derive(Clone, Debug)]
struct DrawCase {
    seed: u64,
    siz: u8,
    fmt: u8,
    width: i16,
    height: i16,
    mask_src: [i16; 2],
    clip: [i32; 4],
    corners: [f32; 4],
    p: [i32; 2],
    st: [i32; 4],
    flips: [u16; 2],
    rot: [f32; 2],
    flags: u32,
    cached: bool,
    screen: [i16; 2],
}

fn draw_state(c: &DrawCase) -> State {
    let mut s = state(c.seed);
    s.randomise_memory(c.seed ^ 0xBAB0, DL, 0x100);
    s.randomise_memory(c.seed ^ 0xBAB1, TEX, 0x20);
    s.randomise_memory(c.seed ^ 0xBAB2, IMG, 0x10);
    wr(&mut s, GFX, DL + 8 * (c.seed as u32 & 3));
    wh(&mut s, TEX, c.mask_src[0] as u16);
    wh(&mut s, TEX + 2, c.mask_src[1] as u16);
    s.rdram.mem().write_u8(TEX + 4, c.fmt);
    s.rdram.mem().write_u8(TEX + 5, c.siz);
    wh(&mut s, TEX + 0xE, c.height as u16);
    wh(&mut s, IMG, c.width as u16);
    let image = word(&s, IMG + 4);
    wr(&mut s, LAST_IMAGE, if c.cached { image } else { image ^ 0x10 });
    for (k, v) in c.clip.iter().enumerate() {
        wr(&mut s, CLIP + 4 * k as u32, *v as u32);
    }
    wh(&mut s, SCREEN, c.screen[0] as u16);
    wh(&mut s, SCREEN + 2, c.screen[1] as u16);
    s.ctx.gpr[A3] = sext(c.corners[0].to_bits());
    for (k, v) in c.corners[1..].iter().enumerate() {
        wf(&mut s, SP_AT + 0x10 + 4 * k as u32, *v);
    }
    for (k, v) in c.p.iter().chain(&c.st).enumerate() {
        wr(&mut s, SP_AT + 0x1C + 4 * k as u32, *v as u32);
    }
    wh(&mut s, SP_AT + 0x36, c.flips[0]);
    wh(&mut s, SP_AT + 0x3A, c.flips[1]);
    wf(&mut s, SP_AT + 0x3C, c.rot[0]);
    wf(&mut s, SP_AT + 0x40, c.rot[1]);
    wr(&mut s, SP_AT + 0x44, c.flags);
    (s.ctx.gpr[A0], s.ctx.gpr[A1], s.ctx.gpr[A2]) = (sext(GFX), sext(TEX), sext(IMG));
    s
}

fn draw_case(c: &DrawCase) -> Result<(), TestCaseError> {
    let s = draw_state(c);
    let want = draw_model(&s);
    prop_assume!(want.is_some());
    let after = run("func_8003BAB0", render::func_8003BAB0, &s)?;
    same_memory(&after, &want.unwrap())?;
    Ok(())
}

/// Corner coordinates: mostly on the near half of the clip box (the low
/// side for `x0`, `y0`), around its edges (exactly on them too), and
/// anywhere.
fn coord(lo: i32, hi: i32, low_side: bool) -> BoxedStrategy<f32> {
    let mid = lo / 2 + hi / 2;
    let (a, b) = if low_side { (lo - 40, mid) } else { (mid, hi + 40) };
    prop_oneof![
        6 => (a as f32)..(b as f32 + 1.0),
        2 => prop_oneof![Just(lo as f32), Just(hi as f32), Just((lo as f32).next_down()), Just((hi as f32).next_down()), Just((lo as f32).next_up()), Just((hi as f32).next_up())],
        1 => (lo - 3..hi + 3).prop_map(|v| v as f32 + 0.5),
        1 => -1.0e10f32..1.0e10,
    ]
    .boxed()
}

fn draw_strategy() -> BoxedStrategy<DrawCase> {
    let clip = prop_oneof![
        4 => (0i32..24, 0i32..24, 280i32..330, 200i32..250).prop_map(|(x0, y0, x1, y1)| [x1, y1, x0, y0]),
        1 => any::<[i32; 4]>(),
        1 => Just([16777217i32, 16777219, -16777219, -16777217]),
    ];
    let flag_bits = prop::collection::vec(prop_oneof![Just(10u32), Just(22), Just(23), Just(24), Just(25), Just(26), Just(27)], 0..5);
    let flags = (flag_bits, any::<u32>(), any::<bool>()).prop_map(|(bits, noise, noisy)| {
        let base = bits.iter().fold(0u32, |a, b| a | 1 << b);
        if noisy { base | (noise & !0x0FC0_0400) } else { base }
    });
    let size = prop_oneof![8 => 0u8..4, 1 => 4u8..=255];
    let dim = prop_oneof![6 => 1i16..200, 1 => Just(0i16), 1 => -40i16..0, 1 => any::<i16>()];
    let mask_src = prop_oneof![Just(7i16), Just(8), Just(15), Just(16), -3i16..40, any::<i16>()];
    let small = prop_oneof![3 => -2000i32..2000, 1 => any::<i32>()];
    (
        (any::<u64>(), size, any::<u8>(), dim.clone(), dim, prop::array::uniform2(mask_src), clip),
        (
            prop::array::uniform2(small.clone()),
            prop::array::uniform4(small),
            prop::array::uniform2(prop_oneof![Just(0u16), Just(1), Just(0x8000), any::<u16>()]),
            prop::array::uniform2(-1.0f32..1.0),
            flags,
            any::<bool>(),
            prop_oneof![Just([320i16, 240]), Just([640, 480]), (100i16..700, 100i16..500).prop_map(|(a, b)| [a, b])],
        ),
    )
        .prop_flat_map(|((seed, siz, fmt, width, height, mask_src, clip), (p, st, flips, rot, flags, cached, screen)): ((u64, u8, u8, i16, i16, [i16; 2], [i32; 4]), ([i32; 2], [i32; 4], [u16; 2], [f32; 2], u32, bool, [i16; 2]))| {
            let (xmin, xmax, ymin, ymax) = (clip[2], clip[0], clip[3], clip[1]);
            let bx = |a: i32, b: i32| if a <= b { (a, b) } else { (b, a) };
            let (xl, xh) = bx(xmin.clamp(-1 << 20, 1 << 20), xmax.clamp(-1 << 20, 1 << 20));
            let (yl, yh) = bx(ymin.clamp(-1 << 20, 1 << 20), ymax.clamp(-1 << 20, 1 << 20));
            let px = prop_oneof![Just(p[0]), Just(xmin), Just(xmax), Just(xmin.wrapping_sub(1)), Just(xmax.wrapping_add(1))];
            let py = prop_oneof![Just(p[1]), Just(ymin), Just(ymax), Just(ymin.wrapping_sub(1)), Just(ymax.wrapping_add(1))];
            ((coord(xl, xh, true), coord(yl, yh, true), coord(xl, xh, false), coord(yl, yh, false)), px, py).prop_map(move |((a, b, c, d), px, py)| DrawCase {
                seed,
                siz,
                fmt,
                width,
                height,
                mask_src,
                clip,
                corners: [a, b, c, d],
                p: [px, py],
                st,
                flips,
                rot,
                flags,
                cached,
                screen,
            })
        })
        .boxed()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1024))]

    /// Every size (and others: the uninitialised mask), widths and heights
    /// of all signs, clip boxes with corners on and around their edges (ints
    /// past 2^24 too), every flag combination of the bits it tests (with
    /// noise in the others), flips, the image cached or not.
    #[test]
    fn func_8003BAB0(c in draw_strategy()) {
        draw_case(&c)?;
    }
}

/// Ties and edges: every size with and without flag bit 10 and each wrap
/// mode, on all three drawing paths; corners exactly on the clip edges;
/// the `lrs` cap at 0x7FF for each size (texel counts 0x800 and either
/// side); `words` of 0, 1 and negative; `px`, `py` clamped on both sides.
#[test]
fn func_8003BAB0_cases() {
    let base = DrawCase {
        seed: 0xBAB,
        siz: 0,
        fmt: 2,
        width: 32,
        height: 16,
        mask_src: [8, 16],
        clip: [320, 240, 8, 8],
        corners: [10.25, 12.5, 100.75, 90.0],
        p: [4, 300],
        st: [0x40, -0x80, 0x400, 0x400],
        flips: [0, 0],
        rot: [0.6, 0.8],
        flags: 0,
        cached: false,
        screen: [320, 240],
    };
    let mut cases = Vec::new();
    for siz in 0u8..5 {
        for flags in [0u32, 1 << 10, 1 << 24 | 1 << 25, 1 << 26 | 1 << 27, 1 << 23, 1 << 22 | 1 << 23, 1 << 22] {
            cases.push(DrawCase { siz, flags, ..base.clone() });
        }
        // texel counts at the cap: w h = 0x800 and 0x801 texels' worth
        // and each size's own cap: 4b 64 x 128 and 64 x 127/129, 8b 64 x 64
        // and 64 x 65 (the lrs reaches 0x7FF exactly, or just under/over)
        for (width, height) in [(64i16, 32i16), (64, 33), (2048, 1), (8, 256), (16, 128), (1, 1), (0, 5), (7, 3), (64, 128), (64, 127), (64, 129), (64, 64), (64, 63), (64, 65), (-64, 3), (-8, 9)] {
            cases.push(DrawCase { siz, width, height, ..base.clone() });
        }
    }
    for corners in [[8.0f32, 8.0, 320.0, 240.0], [8.0f32.next_down(), 8.0f32.next_down(), 320.0f32.next_down(), 240.0f32.next_down()], [319.75, 239.75, 8.0, 8.0], [320.0, 0.0, 400.0, 300.0]] {
        cases.push(DrawCase { corners, ..base.clone() });
        cases.push(DrawCase { corners, flags: 1 << 22 | 1 << 23, flips: [1, 0x8000], ..base.clone() });
    }
    for p in [[7, 7], [8, 8], [321, 241], [320, 240], [-5, 1000]] {
        cases.push(DrawCase { p, flags: 1 << 22, ..base.clone() });
    }
    for (i, c) in cases.iter().enumerate() {
        draw_case(c).unwrap_or_else(|e| panic!("{i}: {e}"));
    }
}
