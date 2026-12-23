//! A view's settings from the surface its pod is on (func_80040CE8,
//! game::misc). Recompiled C vs Rust with the callees as C
//! (osGetCount as the hw double).
//! The models replay the callees' C on a copy of the state in the same
//! order with the same arguments (and the s registers the port holds),
//! adding the functions' own loads and stores; whole RDRAM (and the
//! registers `compare` checks) is compared.

// Tests are named after the functions (func_80040CE8), capitals included.
#![allow(non_snake_case)]

use difftest::rom::baserom;
use difftest::{compare, hw, State};
use game::imports;
use game::misc;
use game::recomp::{fpu, reg::*, RecompFn};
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

fn fl(s: &State, a: u32) -> f32 {
    f32::from_bits(word(s, a))
}

fn sext(v: u32) -> u64 {
    v as i32 as i64 as u64
}

const SP_AT: u32 = 0x803F_0000;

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

// ---- func_800401FC's light (depth3_8003E59C.rs), for its domain ----

const K1: u32 = 0x800A_AC38;
const K3: u32 = 0x800A_AC40;

fn light_hold(w: &mut State, s: &State) {
    w.ctx.gpr[S0] = s.ctx.gpr[A0];
    w.ctx.gpr[S1] = s.ctx.gpr[A1];
}

fn copy3(w: &mut State, from: u32, to: u32) {
    for c in 0..3 {
        let v = word(w, from + 4 * c);
        wr(w, to + 4 * c, v);
    }
}

fn not_nan3(w: &State, a: u32) -> Option<()> {
    (0..3).all(|c| !fl(w, a + 4 * c).is_nan()).then_some(())
}

/// None where the C meets a NaN operand (the state after isn't needed here).
fn light_model(s: &State) -> Option<()> {
    let mut w = s.clone();
    let fr = SP_AT - 0x90;
    saves(&mut w, s, 0x90, &[(0x1C, RA), (0x18, S1), (0x14, S0)]);
    wr(&mut w, fr + 0x84, 0);
    let (o, b) = (s.ctx.gpr[A0] as u32, s.ctx.gpr[A1] as u32);
    if (word(&w, b + 0x300) as i32) < 0 {
        return Some(());
    }
    copy3(&mut w, o + 0x2F4, fr + 0x78);
    let mut f = word(&w, o + 0x2E4);
    if f & 0x40 != 0 {
        wr(&mut w, o + 0x2E4, f & !0x40);
        wr(&mut w, fr + 0x84, 1);
        f = word(&w, o + 0x2E4);
    }
    if f & 1 != 0 {
        if f & 0x8000_0000 != 0 {
            copy3(&mut w, o + 0x334, o + 0x2E8);
            wr(&mut w, o + 0x2E4, f & 0x7FFF_FFFF);
            wr(&mut w, o + 0x2E4, f & 0x7FFF_FFFE);
            wr(&mut w, o + 0x2E4, f & 0x7FFF_FFFC);
            copy3(&mut w, o + 0x34C, o + 0x300);
            copy3(&mut w, o + 0x340, o + 0x2F4);
            wr(&mut w, fr + 0x84, 1);
            not_nan3(&w, o + 0x2F4)?;
            light_hold(&mut w, s);
            call_c(&mut w, 0x90, &[(A0, sext(o + 0x2F4))], imports::func_800154D0);
        } else {
            if f & 2 != 0 {
                copy3(&mut w, o + 0x2F4, o + 0x318);
                copy3(&mut w, o + 0x300, o + 0x324);
                copy3(&mut w, o + 0x2E8, o + 0x30C);
                wr(&mut w, o + 0x2E4, f & !2);
            }
            copy3(&mut w, o + 0x340, o + 0x2F4);
            copy3(&mut w, o + 0x34C, o + 0x300);
            copy3(&mut w, o + 0x334, o + 0x2E8);
        }
        f = word(&w, o + 0x2E4);
    }
    let (px, py, pz) = (fl(&w, b + 0x50), fl(&w, b + 0x54), fl(&w, b + 0x58));
    if f & 8 != 0 {
        for c in 0..3 {
            let v = sub(fl(&w, b + 0x50 + 4 * c), fl(&w, o + 0x340 + 4 * c))?;
            wf(&mut w, o + 0x2F4 + 4 * c, v);
        }
        wr(&mut w, fr + 0x84, 1);
        not_nan3(&w, o + 0x2F4)?;
        light_hold(&mut w, s);
        call_c(&mut w, 0x90, &[(A0, sext(o + 0x2F4))], imports::func_800154D0);
        f = word(&w, o + 0x2E4);
    }
    if f & 4 != 0 {
        let (dx, dy, dz) = (fl(&w, o + 0x358), fl(&w, o + 0x35C), fl(&w, o + 0x360));
        let d = add(mul(dz, pz)?, add(mul(px, dx)?, mul(py, dy)?)?)?;
        wr(&mut w, fr + 0x84, 1);
        let bx = fl(&w, o + 0x34C);
        let by = word(&w, o + 0x350);
        wr(&mut w, fr + 0x2C, by);
        let bz = word(&w, o + 0x354);
        wr(&mut w, fr + 0x28, bz);
        let q = div(d, 100.0)?;
        let k1 = fl(&w, K1);
        let n = if !(q < 0.0) { fpu::trunc_w_s(q) } else { fpu::trunc_w_s(sub(q, k1)?) };
        let r = sub(d, mul(n as i32 as f32, 100.0)?)?;
        let mut t = sub(50.0, r)?;
        if 50.0 < r {
            t = -t;
        }
        let t0 = div(t, 50.0)?;
        f = word(&w, o + 0x2E4);
        wf(&mut w, o + 0x300, mul(bx, t0)?);
        let v = mul(fl(&w, fr + 0x2C), t0)?;
        wf(&mut w, o + 0x304, v);
        let v = mul(fl(&w, fr + 0x28), t0)?;
        wf(&mut w, o + 0x308, v);
    }
    if f & 1 != 0 {
        let dt = f64::from_bits(u64::from(word(&w, FRAME_TIME)) << 32 | u64::from(word(&w, FRAME_TIME + 4)));
        if dt.is_nan() {
            return None;
        }
        let s1 = (f64::from(ok(fl(&w, o + 0x398))?) - dt / 0.5) as f32;
        wf(&mut w, o + 0x398, s1);
        wr(&mut w, fr + 0x84, 1);
        let mut sv = fl(&w, o + 0x398);
        if sv < 0.0 {
            let f2 = word(&w, o + 0x2E4);
            wf(&mut w, o + 0x398, 0.0);
            sv = fl(&w, o + 0x398);
            wr(&mut w, o + 0x2E4, f2 & !1);
        }
        let u = sub(1.0, sv)?;
        for (from, cur) in [(0x30C, 0x2E8), (0x310, 0x2EC), (0x314, 0x2F0), (0x324, 0x300), (0x328, 0x304), (0x32C, 0x308), (0x318, 0x2F4), (0x31C, 0x2F8), (0x320, 0x2FC)] {
            let v = add(mul(fl(&w, o + from), sv)?, mul(u, fl(&w, o + cur))?)?;
            wf(&mut w, o + cur, v);
        }
        let (x, y, z) = (fl(&w, o + 0x2F4), fl(&w, o + 0x2F8), fl(&w, o + 0x2FC));
        let xy = add(mul(x, x)?, mul(y, y)?)?;
        let l = add(mul(z, z)?, xy)?;
        if l < fl(&w, K3) {
            copy3(&mut w, o + 0x2F4, fr + 0x78);
        }
        f = word(&w, o + 0x2E4);
    }
    if f & 0x10 != 0 {
        light_hold(&mut w, s);
        let r = call_c(&mut w, 0x90, &[], imports::func_80082BE0);
        let k = (r as u32 as i32) as f32 / 2_147_483_648.0 * 0.5 + 0.5;
        wf(&mut w, fr + 0x6C, 200.0 * k);
        wf(&mut w, fr + 0x70, 200.0 * k);
        wf(&mut w, fr + 0x74, 255.0 * k);
        for c in 0..3 {
            let v = sub(fl(&w, b + 0x50 + 4 * c), fl(&w, b + 0x13C0 + 4 * c))?;
            wf(&mut w, fr + 0x60 + 4 * c, v);
        }
        light_hold(&mut w, s);
        call_c(&mut w, 0x90, &[(A0, sext(fr + 0x60))], imports::func_800154D0);
        not_nan3(&w, fr + 0x60)?;
        let f2 = word(&w, o + 0x2E4);
        wr(&mut w, o + 0x2E4, f2 | 0x20);
        light_hold(&mut w, s);
        let i = sext(word(&w, b + 0x300));
        call_c(&mut w, 0x90, &[(A0, i), (A1, 1), (A2, sext(fr + 0x6C)), (A3, sext(fr + 0x60))], imports::func_80086B8C);
    } else if f & 0x20 != 0 {
        wr(&mut w, o + 0x2E4, f & !0x20);
        light_hold(&mut w, s);
        let i = sext(word(&w, b + 0x300));
        call_c(&mut w, 0x90, &[(A0, i), (A1, 0), (A2, sext(fr + 0x6C)), (A3, sext(fr + 0x60))], imports::func_80086B8C);
    }
    if word(&w, fr + 0x84) != 0 {
        not_nan3(&w, o + 0x2F4)?;
        light_hold(&mut w, s);
        if word(&w, b + 0x304) == 0 {
            let i = sext(word(&w, b + 0x300));
            call_c(&mut w, 0x90, &[(A0, i), (A1, sext(o + 0x2E8)), (A2, sext(o + 0x300)), (A3, sext(o + 0x2F4))], imports::func_80086A20);
        } else {
            copy3(&mut w, o + 0x2E8, fr + 0x54);
            copy3(&mut w, o + 0x300, fr + 0x48);
            if word(&w, b + 0x304) == 1 {
                wf(&mut w, fr + 0x54, 0.0);
                wf(&mut w, fr + 0x58, 0.0);
            } else {
                wf(&mut w, fr + 0x58, 0.0);
                wf(&mut w, fr + 0x5C, 0.0);
            }
            let i = sext(word(&w, b + 0x300));
            call_c(&mut w, 0x90, &[(A0, i), (A1, sext(fr + 0x54)), (A2, sext(fr + 0x48)), (A3, sext(o + 0x2F4))], imports::func_80086A20);
        }
    }
    Some(())
}

fn ok(x: f32) -> Option<f32> {
    (!x.is_nan()).then_some(x)
}

fn mul(a: f32, b: f32) -> Option<f32> {
    Some(ok(a)? * ok(b)?)
}

fn add(a: f32, b: f32) -> Option<f32> {
    Some(ok(a)? + ok(b)?)
}

fn sub(a: f32, b: f32) -> Option<f32> {
    Some(ok(a)? - ok(b)?)
}

fn div(a: f32, b: f32) -> Option<f32> {
    Some(ok(a)? / ok(b)?)
}

// ---- func_80040CE8: a view's settings from its surface ----

const VIEW: u32 = 0x8030_0000;
const POD: u32 = 0x8030_1000;
const SURFACE: u32 = 0x8030_3000;
const RECORD: [u32; 2] = [0x8030_3100, 0x8030_3200];
const FRAME_TIME: u32 = 0x8012_0BF0;
/// The four players' views (words, zero if unused).
const VIEWS: u32 = 0x8011_B1BC;
const FRESH: u32 = 1 << 21;
/// `TRIPLES` of the light in the view (depth3_8003E59C.rs).
const TRIPLES: [u32; 10] = [0x2E8, 0x2F4, 0x300, 0x30C, 0x318, 0x324, 0x334, 0x340, 0x34C, 0x358];

#[derive(Clone, Debug)]
struct Look {
    seed: u64,
    pod: bool,
    surface: bool,
    /// The surface's record and the view's last one: none or one of two.
    record: Option<usize>,
    last: Option<usize>,
    flags: [u32; 5],
    /// The record's halfword `+0`, bytes `+2..+6`, halfwords `+6`, `+8`, `+0xA`.
    heads: u16,
    bytes: [u8; 4],
    shorts: [i16; 3],
    views: u32,
    floats: Vec<f32>,
    part: f32,
    light: (i32, u32),
    dt: f64,
    count: u32,
}

fn look() -> BoxedStrategy<Look> {
    let which = || prop_oneof![1 => Just(None), 3 => (0usize..2).prop_map(Some)];
    let x = prop_oneof![-100.0f32..-0.1, 0.1f32..100.0];
    (
        (any::<u64>(), prop::bool::weighted(0.95), prop::bool::weighted(0.85), which(), which()),
        // `[o + 0x2A8]`, `[o + 0x2E4]` (mostly few bits), `[p + 0x60]`, `[p + 0x64]`, `[r + 0x2C]`.
        (any::<u32>(), prop_oneof![1 => Just(0u32), 2 => 0u32..0x80, 1 => any::<u32>()], any::<u32>(), any::<u32>(), any::<u32>()),
        (any::<u16>(), any::<[u8; 4]>(), prop::array::uniform3(prop_oneof![2 => any::<i16>(), 2 => 900i16..1300, 1 => Just(0i16)])),
        0u32..16,
        prop::collection::vec(x, 42),
        (0.0f32..1.5, (prop_oneof![4 => 0i32..12, 1 => Just(-1i32)], 0u32..3), 0.0f64..0.2, any::<u32>()),
    )
        .prop_map(|((seed, pod, surface, record, last), (a, b, c, d, e), (heads, bytes, shorts), views, floats, (part, light, dt, count))| Look {
            seed,
            pod,
            surface,
            record,
            last,
            flags: [a, b, c, d, e],
            heads,
            bytes,
            shorts,
            views,
            floats,
            part,
            light,
            dt,
            count,
        })
        .boxed()
}

fn put_look(c: &Look) -> State {
    let mut s = state(c.seed);
    s.randomise_memory(c.seed ^ 0x40C, VIEW, 0x400);
    s.randomise_memory(c.seed ^ 0x40D, POD, 0x400);
    s.randomise_memory(c.seed ^ 0x40E, SURFACE, 0x300);
    s.randomise_memory(c.seed ^ 0x3DC8, 0x800A_3DB0, 0x300);
    let record = |k: Option<usize>| k.map_or(0, |k| RECORD[k]);
    for (a, v) in [
        (VIEW + 0xF4, if c.pod { POD } else { 0 }),
        (VIEW + 0x2A4, record(c.last)),
        (VIEW + 0x2A8, c.flags[0]),
        (VIEW + 0x2E4, c.flags[1]),
        (POD + 0x60, c.flags[2]),
        (POD + 0x64, c.flags[3]),
        (POD + 0x140, if c.surface { SURFACE } else { 0 }),
        (POD + 0x300, c.light.0 as u32),
        (POD + 0x304, c.light.1),
        (SURFACE + 4, record(c.record)),
    ] {
        wr(&mut s, a, v);
    }
    for k in 0..4 {
        wr(&mut s, VIEWS + 4 * k, c.views >> k & 1);
    }
    let x = &c.floats;
    for (t, &off) in TRIPLES.iter().enumerate() {
        for k in 0..3 {
            wf(&mut s, VIEW + off + 4 * k as u32, x[3 * t + k]);
        }
    }
    // The light's second slot past its flags, copied without a record.
    for k in 0..12 {
        wf(&mut s, VIEW + 0x368 + 4 * k as u32, x[41 - k]);
    }
    for k in 0..3 {
        wf(&mut s, POD + 0x50 + 4 * k as u32, x[30 + k]);
        wf(&mut s, POD + 0x13C0 + 4 * k as u32, x[33 + k]);
    }
    wf(&mut s, VIEW + 0x398, c.part);
    for (i, r) in RECORD.into_iter().enumerate() {
        wh(&mut s, r, c.heads);
        for (k, &b) in c.bytes.iter().enumerate() {
            s.rdram.mem().write_u8(r + 2 + k as u32, b);
        }
        for (k, &h) in c.shorts.iter().enumerate() {
            wh(&mut s, r + 6 + 2 * k as u32, h as u16);
        }
        wr(&mut s, r + 0x2C, c.flags[4]);
        for k in 0..6 {
            wf(&mut s, r + 0x14 + 4 * k as u32, x[36 + k] * (i + 1) as f32);
        }
    }
    s.rdram.mem().write_f64(FRAME_TIME, c.dt);
    s.ctx.gpr[A0] = sext(VIEW);
    s
}

#[derive(Clone, Copy, Default, Debug, PartialEq)]
struct Looked {
    surface: bool,
    fresh: bool,
    record: bool,
    far: bool,
    copied: bool,
    fog: bool,
    light: bool,
}

/// None where the light's C can't run (a NaN operand).
fn look_model(s: &State) -> Option<(State, Looked)> {
    let fr = SP_AT - 0x28;
    let mut w = s.clone();
    let mut seen = Looked::default();
    saves(&mut w, s, 0x28, &[(0x14, RA)]);
    let o = s.ctx.gpr[A0] as u32;
    let change = |w: &mut State, a: u32, and: u32, or: u32| {
        let v = word(w, a) & and | or;
        wr(w, a, v);
    };
    change(&mut w, o + 0x2A8, !8, 0);
    let p = word(&w, o + 0xF4);
    if p == 0 {
        return Some((w, seen));
    }
    let surface = word(&w, p + 0x140);
    if surface != 0 || word(&w, p + 0x64) & FRESH != 0 {
        seen.surface = true;
        let r = if surface != 0 {
            wr(&mut w, fr + 0x24, p);
            wr(&mut w, fr + 0x28, o);
            word(&w, surface + 4)
        } else {
            word(&w, o + 0x2A4)
        };
        if r != 0 && word(&w, r + 0x2C) & 0x800 != 0 {
            change(&mut w, o + 0x2A8, !0, 8);
        }
        if r != word(&w, o + 0x2A4) || word(&w, p + 0x64) & FRESH != 0 {
            seen.fresh = true;
            change(&mut w, p + 0x64, !FRESH, 0);
            wr(&mut w, o + 0x2A4, r);
            for (off, v) in [(0x1C, r), (0x24, p), (0x28, o)] {
                wr(&mut w, fr + off, v);
            }
            call_c(&mut w, 0x28, &[(A0, sext(o)), (A1, sext(p)), (A2, sext(r))], imports::func_800408D0);
            if call_c(&mut w, 0x28, &[], imports::func_80051FF4) < 2 {
                let echo = if r != 0 && half(&w, r + 0x30) & 1 != 0 { 0x7F } else { 0 };
                call_c(&mut w, 0x28, &[(A0, echo)], imports::func_80008750);
            }
            if r != 0 {
                seen.record = true;
                record_model(&mut w, o, p, r, &mut seen);
            }
        }
    }
    let wide = word(&w, p + 0x60) & 0x3000_0000 != 0;
    change(&mut w, o + 0x2E4, !0x10, if wide { 0x10 } else { 0 });
    if word(&w, p + 0x64) & FRESH != 0 {
        change(&mut w, o + 0x2E4, !0, 0x40);
    }
    if word(&w, o + 0x2E4) != 0 {
        seen.light = true;
        wr(&mut w, fr + 0x24, p);
        let mut inside = w.clone();
        (inside.ctx.gpr[A0], inside.ctx.gpr[A1], inside.ctx.gpr[SP]) = (sext(o), sext(p), sext(SP_AT));
        light_model(&inside)?;
        call_c(&mut w, 0x28, &[(A0, sext(o)), (A1, sext(p))], imports::func_800401FC);
    }
    change(&mut w, p + 0x64, !FRESH, 0);
    Some((w, seen))
}

fn record_model(w: &mut State, o: u32, p: u32, r: u32, seen: &mut Looked) {
    let change = |w: &mut State, a: u32, and: u32, or: u32| {
        let v = word(w, a) & and | or;
        wr(w, a, v);
    };
    let heads = half(w, r);
    if heads & 2 != 0 {
        change(w, o + 0x2A8, !0, 4);
    }
    if heads & 4 != 0 {
        change(w, o + 0x2A8, !4, 0);
    }
    let short = |w: &State, a: u32| f32::from(half(w, a) as i16);
    if byte(w, r + 2) & 2 != 0 {
        change(w, o + 0x2A8, !0, 1);
        let far = short(w, r + 8);
        wf(w, o + 0x2D8, far);
        if call_c(w, 0x28, &[], imports::func_80051FF4) >= 2 && byte(w, r + 2) & 1 != 0 {
            seen.far = true;
            wf(w, o + 0x2D8, far.min(1200.0));
            if word(w, p + 0x60) & 0xF != 2 {
                seen.copied = true;
                wf(w, o + 0x2D4, far.min(1200.0));
            }
        }
    }
    if byte(w, r + 2) & 1 != 0 {
        seen.fog = true;
        let fog = short(w, r + 6);
        change(w, o + 0x2A8, !2, if fog > 0.0 { 2 } else { 0 });
        wf(w, o + 0x2E0, fog.min(996.0));
        for k in 0..3 {
            let v = byte(w, r + 3 + k);
            wr(w, o + 0x2C8 + 4 * k, u32::from(v));
        }
    }
    let (off, on) = (word(w, r + 0x34), word(w, r + 0x38));
    change(w, o + 0x2AC, !off, on);
    change(w, o + 0x2AC, !0xFF, 0);
}

fn look_check(c: &Look) -> Result<Option<(State, Looked)>, TestCaseError> {
    let s = put_look(c);
    let _count = hw::install_count(vec![c.count]);
    let Some((want, seen)) = look_model(&s) else { return Ok(None) };
    let after = run("func_80040CE8", misc::func_80040CE8, &s)?;
    same_memory(&after, &want)?;
    Ok(Some((after, seen)))
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1024))]

    /// Surfaces and records there or not, new or the last one, refreshed or
    /// not, with any flags; none to four views; any light in progress.
    #[test]
    fn func_80040CE8(c in look()) {
        prop_assume!(look_check(&c)?.is_some());
    }
}

fn fresh() -> Look {
    Look {
        seed: 6,
        pod: true,
        surface: true,
        record: Some(0),
        last: None,
        flags: [0, 0, 0, 0, 0],
        heads: 0,
        bytes: [3, 10, 20, 30],
        shorts: [500, 800, 0],
        views: 3,
        floats: (0..42).map(|k| 1.0 + k as f32).collect(),
        part: 0.5,
        light: (2, 0),
        dt: 0.1,
        count: 1,
    }
}

/// The distances around their limits, and when the far one is copied.
#[test]
fn func_80040CE8_limits() {
    for (views, kind, far, want) in [(3u32, 0u32, 1199i16, Some(1199.0f32)), (3, 0, 1200, Some(1200.0)), (3, 0, 1201, Some(1200.0)), (3, 2, 1201, None), (1, 0, 1201, None), (0, 0, 5, None), (15, 1, -5, Some(-5.0))] {
        let mut c = Look { views, shorts: [500, far, 0], ..fresh() };
        c.flags[2] = kind;
        let (after, seen) = look_check(&c).unwrap().expect("in the domain");
        assert_eq!(seen.copied, want.is_some());
        if let Some(x) = want {
            assert_eq!(fl(&after, VIEW + 0x2D4), x);
        }
    }
    for (fog, want, on) in [(995i16, 995.0f32, 2), (996, 996.0, 2), (997, 996.0, 2), (0, 0.0, 0), (1, 1.0, 2), (-1, -1.0, 0)] {
        for old in [0, 2] {
            let mut c = Look { shorts: [fog, 5, 0], ..fresh() };
            c.flags[0] = old;
            let (after, _) = look_check(&c).unwrap().expect("in the domain");
            assert_eq!((fl(&after, VIEW + 0x2E0), word(&after, VIEW + 0x2A8) & 2), (want, on));
        }
    }
}

/// When the record is taken up: a new one, the last one only when refreshed,
/// the last one without a surface; and nothing without either.
#[test]
fn func_80040CE8_refresh() {
    for (surface, last, bit, want) in [
        (true, None, 0, (true, true, true)),
        (true, Some(0), 0, (true, false, false)),
        (true, Some(0), FRESH, (true, true, true)),
        (true, Some(1), 0, (true, true, true)),
        (false, Some(1), FRESH, (true, true, true)),
        (false, None, FRESH, (true, true, false)),
        (false, Some(1), 0, (false, false, false)),
    ] {
        let mut c = Look { surface, last, ..fresh() };
        c.flags[3] = bit;
        let (after, seen) = look_check(&c).unwrap().expect("in the domain");
        assert_eq!((seen.surface, seen.fresh, seen.record), want);
        assert_eq!(word(&after, POD + 0x64) & FRESH, 0);
    }
}

// ---- func_800410D4: the settings' step ----

proptest! {
    #![proptest_config(ProptestConfig::with_cases(384))]

    /// The state zero or not, the clock of either sign.
    #[test]
    fn func_800410D4(c in look(), kind in prop_oneof![1 => Just(0u32), 3 => 1u32..7], clock in prop_oneof![1 => Just(0u32), 2 => 0u32..1000, 1 => any::<u32>()]) {
        let mut s = put_look(&c);
        let _count = hw::install_count(vec![c.count]);
        prop_assume!(look_model(&s).is_some());
        wr(&mut s, VIEW + 0x7C, kind);
        wr(&mut s, VIEW + 0x74, clock);
        let mut w = s.clone();
        saves(&mut w, &s, 0x18, &[(0x14, RA)]);
        if kind != 0 && clock as i32 >= 0 {
            call_c(&mut w, 0x18, &[], imports::func_80040CE8);
        }
        let after = run("func_800410D4", misc::func_800410D4, &s)?;
        same_memory(&after, &w)?;
    }
}
