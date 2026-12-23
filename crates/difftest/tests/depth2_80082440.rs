//! Depth 2 at 0x80082440..0x80082BE0 (game::math): a look-at matrix,
//! quaternion slerp, a quaternion's axis and angle and back, and the
//! game's random number generator. Recompiled C vs Rust with the callees
//! as C (and the osGetCount contract double under the tick count). The
//! models replay the callees' C on a copy of the state in the same order
//! with the same arguments, adding the functions' own stores; whole RDRAM
//! (and `v0` where there is a result) is compared.
//!
//! Threshold ties and fused-multiply-add separators are built by writing
//! the ROM's threshold floats (perturbed constants in the data segment)
//! equal to a value computed here: the unfused one, or the larger of the
//! unfused and a fused variant when they differ.

// Tests are named after the functions (func_80082440), capitals included.
#![allow(non_snake_case)]

use difftest::rom::baserom;
use difftest::{compare, hw, State};
use game::imports;
use game::math;
use game::recomp::{reg::*, RecompFn};
use proptest::prelude::*;

fn run(name: &str, port: RecompFn, s: &State) -> Result<State, TestCaseError> {
    compare(name, port, s).map_err(|d| TestCaseError::fail(d.to_string()))
}

fn word(s: &State, a: u32) -> u32 {
    s.rdram.as_words()[((a - 0x8000_0000) / 4) as usize]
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
/// it.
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

fn wf(s: &mut State, a: u32, v: f32) {
    wr(s, a, v.to_bits());
}

fn rf(s: &State, a: u32) -> f32 {
    f32::from_bits(word(s, a))
}

fn call_c(w: &mut State, frame: u32, args: &[(usize, u64)], f: RecompFn) -> u64 {
    for &(r, v) in args {
        w.ctx.gpr[r] = v;
    }
    w.ctx.gpr[SP] = sext(SP_AT - frame);
    w.run(f);
    w.ctx.gpr[V0]
}

/// A callee taking its float argument in `f12`.
fn call_f(w: &mut State, frame: u32, x: f32, args: &[(usize, u64)], f: RecompFn) {
    w.ctx.fpr[12].set_fl(x);
    call_c(w, frame, args, f);
}

fn saves(w: &mut State, s: &State, frame: u32, regs: &[(u32, usize)]) {
    for &(off, r) in regs {
        wr(w, SP_AT - frame + off, s.ctx.gpr[r] as u32);
    }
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

fn fin() -> BoxedStrategy<f32> {
    prop_oneof![
        4 => -10.0f32..10.0,
        3 => -1.0f32..1.0,
        2 => (-2i32..=2).prop_map(|n| n as f32),
        1 => Just(-0.0f32),
        1 => (1u32..0x0080_0000).prop_map(f32::from_bits),
    ]
    .boxed()
}

const M_AT: u32 = 0x8030_0000;
const P_AT: u32 = 0x8030_0100;
const D_AT: u32 = 0x8030_0200;
const U_AT: u32 = 0x8030_0300;

// ---- func_80082440: the look-at matrix ----

const K1: u32 = 0x800A_DCD0;
const K2: u32 = 0x800A_DCD4;

/// `up . d` as the C sums it, or with product `fused` (1: `d.x up.x`, 2:
/// `d.y up.y`, 3: `up.z d.z`) fused into its sum.
fn dot_ud(d: [f32; 3], u: [f32; 3], fused: u8) -> f32 {
    let (px, py, pz) = (d[0] * u[0], d[1] * u[1], u[2] * d[2]);
    let s = match fused {
        1 => d[0].mul_add(u[0], py),
        2 => d[1].mul_add(u[1], px),
        _ => px + py,
    };
    if fused == 3 {
        u[2].mul_add(d[2], s)
    } else {
        pz + s
    }
}

fn lookat_model(s: &State) -> Option<State> {
    let mut w = s.clone();
    let fr = SP_AT - 0x28;
    saves(&mut w, s, 0x28, &[(0x24, RA), (0x20, S3), (0x1C, S2), (0x18, S1), (0x14, S0)]);
    let (m, p, d, u) = (s.ctx.gpr[A0] as u32, s.ctx.gpr[A1] as u32, s.ctx.gpr[A2] as u32, s.ctx.gpr[A3] as u32);
    let k = rf(&w, SP_AT + 0x10);
    for i in 0..3 {
        wf(&mut w, m + 0x30 + 4 * i, 0.0);
    }
    wf(&mut w, m + 0x3C, 1.0);
    for i in 0..3 {
        let v = add(mul(rf(&w, d + 4 * i), k)?, rf(&w, p + 4 * i))?;
        wf(&mut w, m + 0x30 + 4 * i, v);
    }
    let dv = [0, 1, 2].map(|i| rf(&w, d + 4 * i));
    let uv = [0, 1, 2].map(|i| rf(&w, u + 4 * i));
    let c = add(mul(uv[2], dv[2])?, add(mul(dv[0], uv[0])?, mul(dv[1], uv[1])?)?)?;
    let parallel = rf(&w, K1) <= c || c <= rf(&w, K2);
    for i in 0..3 {
        let v = mul(rf(&w, d + 4 * i), -1.0)?;
        wf(&mut w, m + 0x10 + 4 * i, v);
    }
    let row0 = if parallel { [0.0, 0.0, 1.0] } else { [0, 1, 2].map(|i| rf(&w, u + 4 * i)) };
    for i in 0..3 {
        wf(&mut w, m + 4 * i, row0[i as usize]);
    }
    (w.ctx.gpr[S0], w.ctx.gpr[S1], w.ctx.gpr[S2], w.ctx.gpr[S3]) = (sext(m), sext(d), sext(m + 0x10), sext(m + 0x20));
    call_c(&mut w, 0x28, &[(A0, sext(m + 0x20)), (A1, sext(m)), (A2, sext(m + 0x10))], imports::func_80015538);
    call_c(&mut w, 0x28, &[(A0, sext(m)), (A1, sext(m + 0x10)), (A2, sext(m + 0x20))], imports::func_80015538);
    call_c(&mut w, 0x28, &[(A0, sext(m))], imports::func_800154D0);
    call_c(&mut w, 0x28, &[(A0, sext(m + 0x20))], imports::func_800154D0);
    let _ = fr;
    Some(w)
}

#[derive(Clone, Debug)]
struct Look {
    p: [f32; 3],
    d: [f32; 3],
    u: [f32; 3],
    k: f32,
    /// 0: ROM thresholds; 1: K1 written as the dot product (a tie); 2: K2
    /// as it; 3..5: K1 as the larger of the dot and its fused variant 1..3;
    /// 6..8: K2 as the smaller of them; 9: both random.
    mode: u8,
    rand: (f32, f32),
    /// Make `up` nearly parallel to `d`.
    _near: Option<f32>,
}

fn look() -> BoxedStrategy<Look> {
    (
        (prop::array::uniform3(fin()), prop::array::uniform3(fin()), prop::array::uniform3(fin()), fin()),
        (prop_oneof![4 => Just(0u8), 6 => 1u8..9, 1 => Just(9u8)], (fin(), fin()), prop::option::weighted(0.3, -0.05f32..0.05)),
    )
        .prop_map(|((p, d, mut u, k), (mode, rand, near))| {
            if let Some(e) = near {
                let sgn = if e < 0.0 { -1.0 } else { 1.0 };
                u = [d[0] * sgn + e, d[1] * sgn - e, d[2] * sgn];
            }
            Look { p, d, u, k, mode, rand, _near: near }
        })
        .boxed()
}

fn lookat_state(seed: u64, lk: &Look) -> State {
    let mut s = state(seed);
    s.randomise_memory(seed ^ 0x440, M_AT, 0x40);
    for i in 0..3 {
        wf(&mut s, P_AT + 4 * i, lk.p[i as usize]);
        wf(&mut s, D_AT + 4 * i, lk.d[i as usize]);
        wf(&mut s, U_AT + 4 * i, lk.u[i as usize]);
    }
    wf(&mut s, SP_AT + 0x10, lk.k);
    let c = dot_ud(lk.d, lk.u, 0);
    match lk.mode {
        1 => wf(&mut s, K1, c),
        2 => wf(&mut s, K2, c),
        3..=5 => wf(&mut s, K1, c.max(dot_ud(lk.d, lk.u, lk.mode - 2))),
        6..=8 => wf(&mut s, K2, c.min(dot_ud(lk.d, lk.u, lk.mode - 5))),
        9 => {
            wf(&mut s, K1, lk.rand.0);
            wf(&mut s, K2, lk.rand.1);
        }
        _ => {}
    }
    (s.ctx.gpr[A0], s.ctx.gpr[A1], s.ctx.gpr[A2], s.ctx.gpr[A3]) = (sext(M_AT), sext(P_AT), sext(D_AT), sext(U_AT));
    s
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(768))]

    /// Directions and up vectors (some nearly parallel either way), the
    /// ROM's thresholds, ties written at the dot product, the fused
    /// variants' separators, and random thresholds.
    #[test]
    fn func_80082440(seed: u64, lk in look()) {
        let s = lookat_state(seed, &lk);
        let want = lookat_model(&s);
        prop_assume!(want.is_some());
        let after = run("func_80082440", math::func_80082440, &s)?;
        same_memory(&after, &want.unwrap())?;
    }
}

/// The separators exist: for each fused variant some case of the
/// strategy's kind has a fused dot product different from the unfused
/// one (so the thresholds written at the larger split them).
#[test]
fn func_80082440_separators_exist() {
    let mut rng = difftest::Rng::new(0x2440);
    let f = |r: &mut difftest::Rng| (r.next_u32() >> 8) as f32 / (1u32 << 24) as f32 * 4.0 - 2.0;
    for fused in 1..=3u8 {
        let mut found = 0;
        for _ in 0..10_000 {
            let d = [f(&mut rng), f(&mut rng), f(&mut rng)];
            let u = [f(&mut rng), f(&mut rng), f(&mut rng)];
            if dot_ud(d, u, 0) != dot_ud(d, u, fused) {
                found += 1;
                let lk = Look { p: [0.5; 3], d, u, k: 1.5, mode: 2 + fused, rand: (0.0, 0.0), _near: None };
                let s = lookat_state(found, &lk);
                let after = compare("func_80082440", math::func_80082440, &s).unwrap_or_else(|e| panic!("{e}"));
                assert!(after.rdram.as_words() == lookat_model(&s).unwrap().rdram.as_words());
                if found == 8 {
                    break;
                }
            }
        }
        assert!(found >= 8, "variant {fused}: {found}");
    }
}

// ---- func_800827E0: slerp ----

const QA: u32 = 0x8030_0400;
const QB: u32 = 0x8030_0420;
const QOUT: u32 = 0x8030_0440;
const KD: u32 = 0x800A_DCF0;

fn read_d(s: &State, a: u32) -> f64 {
    f64::from_bits(u64::from(word(s, a)) << 32 | u64::from(word(s, a + 4)))
}

fn slerp_model(s: &State) -> Option<State> {
    let mut w = s.clone();
    let fr = SP_AT - 0x58;
    saves(&mut w, s, 0x58, &[(0x1C, RA), (0x18, S1), (0x14, S0)]);
    let (a, b, out) = (s.ctx.gpr[A0] as u32, s.ctx.gpr[A1] as u32, s.ctx.gpr[A3] as u32);
    let t = f32::from_bits(s.ctx.gpr[A2] as u32);
    let av = [0, 1, 2, 3].map(|i| rf(&w, a + 4 * i));
    let bv = [0, 1, 2, 3].map(|i| rf(&w, b + 4 * i));
    let c = add(mul(bv[3], av[3])?, add(add(mul(av[0], bv[0])?, mul(av[1], bv[1])?)?, mul(av[2], bv[2])?)?)?;
    (w.ctx.gpr[S0], w.ctx.gpr[S1]) = (sext(a), sext(b));
    if c < 0.0 {
        for i in 0..4 {
            let v = -rf(&w, a + 4 * i);
            wf(&mut w, fr + 0x28 + 4 * i, v);
        }
        // The recursion is the C: its own NaN checks hold for the same
        // components negated.
        call_c(&mut w, 0x58, &[(A0, sext(fr + 0x28)), (A1, sext(b)), (A2, sext(t.to_bits())), (A3, sext(out))], imports::func_800827E0);
        return Some(w);
    }
    let c = if 1.0 < c { 1.0 } else { c };
    wr(&mut w, SP_AT + 0xC, out);
    wf(&mut w, SP_AT + 8, t);
    call_f(&mut w, 0x58, c, &[], imports::func_80014F2C);
    let h = w.ctx.fpr[0].fl();
    ok(h)?;
    let (k0, k1) = if f64::from(h) <= read_d(&w, KD) {
        (sub(1.0, t)?, t)
    } else {
        wr(&mut w, SP_AT + 0xC, out);
        wf(&mut w, fr + 0x4C, h);
        wf(&mut w, SP_AT + 8, t);
        call_f(&mut w, 0x58, h, &[(A1, sext(fr + 0x40)), (A2, sext(fr + 0x3C))], imports::func_80014CC0);
        let sh = rf(&w, fr + 0x40);
        wf(&mut w, fr + 0x44, sh);
        let x = mul(sub(1.0, t)?, h)?;
        call_f(&mut w, 0x58, x, &[(A1, sext(fr + 0x40)), (A2, sext(fr + 0x3C))], imports::func_80014CC0);
        let k0 = div(rf(&w, fr + 0x40), sh)?;
        wf(&mut w, fr + 0x54, k0);
        let y = mul(t, h)?;
        call_f(&mut w, 0x58, y, &[(A1, sext(fr + 0x40)), (A2, sext(fr + 0x3C))], imports::func_80014CC0);
        (k0, div(rf(&w, fr + 0x40), sh)?)
    };
    for i in 0..4 {
        let v = add(mul(rf(&w, b + 4 * i), k1)?, mul(k0, rf(&w, a + 4 * i))?)?;
        wf(&mut w, out + 4 * i, v);
    }
    Some(w)
}

#[derive(Clone, Debug)]
struct Slerp {
    a: [f32; 4],
    b: [f32; 4],
    t: f32,
    /// 0: as drawn; 1: b = a (c = |a|^2, h tiny); 2: b orthogonal to a
    /// (c = 0 exactly, either zero); 3: b = -a (negative c); 4: b = a up to
    /// a small error (h near the threshold).
    _shape: u8,
    _e: f32,
    /// Write the threshold double as f64(h) (a tie).
    tie: bool,
}

fn unit4() -> BoxedStrategy<[f32; 4]> {
    prop::array::uniform4(-1.0f32..1.0)
        .prop_map(|q| {
            let n = (q.iter().map(|x| x * x).sum::<f32>()).sqrt().max(1e-3);
            q.map(|x| x / n)
        })
        .boxed()
}

fn slerp() -> BoxedStrategy<Slerp> {
    (unit4(), unit4(), prop_oneof![3 => 0.0f32..=1.0, 1 => Just(0.0f32), 1 => Just(1.0f32), 1 => -0.5f32..1.5], 0u8..5, -1e-3f32..1e-3, prop::bool::weighted(0.2))
        .prop_map(|(a, b0, t, shape, e, tie)| {
            let b = match shape {
                1 => a,
                2 => [-a[1], a[0], -a[3], a[2]],
                3 => a.map(|x| -x),
                4 => [a[0] + e, a[1], a[2] - e, a[3]],
                _ => b0,
            };
            Slerp { a, b, t, _shape: shape, _e: e, tie }
        })
        .boxed()
}

fn slerp_state(seed: u64, sl: &Slerp) -> State {
    let mut s = state(seed);
    s.randomise_memory(seed ^ 0x7E0, QOUT, 0x10);
    for i in 0..4 {
        wf(&mut s, QA + 4 * i, sl.a[i as usize]);
        wf(&mut s, QB + 4 * i, sl.b[i as usize]);
    }
    (s.ctx.gpr[A0], s.ctx.gpr[A1], s.ctx.gpr[A2], s.ctx.gpr[A3]) = (sext(QA), sext(QB), sext(sl.t.to_bits()), sext(QOUT));
    if sl.tie {
        // h as the C computes it for this pair (or the negated one).
        let (a, b) = (sl.a, sl.b);
        let c = b[3] * a[3] + ((a[0] * b[0] + a[1] * b[1]) + a[2] * b[2]);
        let mut w = s.clone();
        let x = if c < 0.0 { -c } else { c }.min(1.0);
        call_f(&mut w, 0x58, x, &[], imports::func_80014F2C);
        let h = f64::from(w.ctx.fpr[0].fl());
        s.rdram.mem().write_f64(KD, h);
    }
    s
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(768))]

    /// Unit quaternions, equal, orthogonal (an exact zero dot product),
    /// opposite and nearly equal pairs, weights in and outside [0, 1], and
    /// the threshold written at h.
    #[test]
    fn func_800827E0(seed: u64, sl in slerp()) {
        let s = slerp_state(seed, &sl);
        let want = slerp_model(&s);
        prop_assume!(want.is_some());
        let after = run("func_800827E0", math::func_800827E0, &s)?;
        same_memory(&after, &want.unwrap())?;
    }
}

// ---- func_800829F4: a quaternion's axis and angle ----

const KL: u32 = 0x800A_DCF8;
const KS0: u32 = 0x800A_DCFC;
const KS1: u32 = 0x800A_DD00;

/// `z z + (x x + y y)`, or with product `fused` (1: x, 2: y, 3: z) fused.
fn len2(q: [f32; 4], fused: u8) -> f32 {
    let (px, py, pz) = (q[0] * q[0], q[1] * q[1], q[2] * q[2]);
    let s = match fused {
        1 => q[0].mul_add(q[0], py),
        2 => q[1].mul_add(q[1], px),
        _ => px + py,
    };
    if fused == 3 {
        q[2].mul_add(q[2], s)
    } else {
        pz + s
    }
}

fn axis_model(s: &State) -> Option<State> {
    let mut w = s.clone();
    let fr = SP_AT - 0x38;
    saves(&mut w, s, 0x38, &[(0x14, RA)]);
    let (out, q) = (s.ctx.gpr[A0] as u32, s.ctx.gpr[A1] as u32);
    let qv = [0, 1, 2, 3].map(|i| rf(&w, q + 4 * i));
    let l = add(mul(qv[2], qv[2])?, add(mul(qv[0], qv[0])?, mul(qv[1], qv[1])?)?)?;
    let none = |w: &mut State| {
        for (off, v) in [(0, 0.0f32), (4, 0.0), (0xC, 0.0), (8, 1.0)] {
            wf(w, out + off, v);
        }
    };
    let k = rf(&w, KL);
    if l < k && -l < k {
        none(&mut w);
        return Some(w);
    }
    wr(&mut w, SP_AT + 4, q);
    wr(&mut w, SP_AT, out);
    call_f(&mut w, 0x38, qv[3], &[], imports::func_80014F2C);
    let h = ok(w.ctx.fpr[0].fl())?;
    wf(&mut w, fr + 0x34, h);
    call_f(&mut w, 0x38, h, &[(A1, sext(fr + 0x30)), (A2, sext(fr + 0x2C))], imports::func_80014CC0);
    let sh = rf(&w, fr + 0x30);
    if rf(&w, KS0) < sh && sh < rf(&w, KS1) {
        none(&mut w);
        return Some(w);
    }
    wf(&mut w, out + 0xC, add(h, h)?);
    for i in 0..3 {
        let v = div(rf(&w, q + 4 * i), sh)?;
        wf(&mut w, out + 4 * i, v);
    }
    // The normalise's operands.
    for i in 0..3 {
        ok(rf(&w, out + 4 * i))?;
    }
    call_c(&mut w, 0x38, &[(A0, sext(out))], imports::func_800154D0);
    Some(w)
}

#[derive(Clone, Debug)]
struct Axis {
    q: [f32; 4],
    /// 0: ROM thresholds; 1: KL written as `L` (a tie); 2..4: KL as the
    /// larger of `L` and its fused variant 1..3; 5: KS0 written as the sine;
    /// 6: KS1 as it; 7: all three random.
    mode: u8,
    rand: [f32; 3],
}

fn axis() -> BoxedStrategy<Axis> {
    let q = prop_oneof![
        4 => unit4(),
        1 => (prop::array::uniform3(-1e-3f32..1e-3), -1.0f32..1.0).prop_map(|(v, w)| [v[0], v[1], v[2], w]),
        1 => prop::array::uniform4(fin()).prop_map(|q| [q[0], q[1], q[2], q[3].clamp(-1.0, 1.0)]),
        1 => (prop::array::uniform3(-0.1f32..0.1), prop_oneof![Just(1.0f32), Just(-1.0f32), Just(f32::from_bits(0x3F7F_FFFF)), Just(f32::from_bits(0xBF7F_FFFF))]).prop_map(|(v, w)| [v[0], v[1], v[2], w]),
    ];
    (q, prop_oneof![4 => Just(0u8), 6 => 1u8..7, 1 => Just(7u8)], prop::array::uniform3(-1e-3f32..1e-3))
        .prop_map(|(q, mode, rand)| Axis { q, mode, rand })
        .boxed()
}

const QQ: u32 = 0x8030_0500;
const AOUT: u32 = 0x8030_0520;

fn axis_state(seed: u64, ax: &Axis) -> State {
    let mut s = state(seed);
    s.randomise_memory(seed ^ 0x9F4, AOUT, 0x10);
    for i in 0..4 {
        wf(&mut s, QQ + 4 * i, ax.q[i as usize]);
    }
    (s.ctx.gpr[A0], s.ctx.gpr[A1]) = (sext(AOUT), sext(QQ));
    let l = len2(ax.q, 0);
    match ax.mode {
        1 => wf(&mut s, KL, l),
        2..=4 => wf(&mut s, KL, l.max(len2(ax.q, ax.mode - 1))),
        5 | 6 => {
            // The sine as the C computes it.
            let mut w = s.clone();
            call_f(&mut w, 0x38, ax.q[3], &[], imports::func_80014F2C);
            let h = w.ctx.fpr[0].fl();
            call_f(&mut w, 0x38, h, &[(A1, sext(SP_AT - 8)), (A2, sext(SP_AT - 0xC))], imports::func_80014CC0);
            let sh = rf(&w, SP_AT - 8);
            wf(&mut s, if ax.mode == 5 { KS0 } else { KS1 }, sh);
        }
        7 => {
            wf(&mut s, KL, ax.rand[0].abs());
            wf(&mut s, KS0, ax.rand[1]);
            wf(&mut s, KS1, ax.rand[2]);
        }
        _ => {}
    }
    s
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(768))]

    /// Unit quaternions, tiny vector parts, angles near 0 and 360 degrees
    /// (w near +-1), the thresholds written at `L` (ties and the fused
    /// variants' separators) and at the sine, and random thresholds.
    #[test]
    fn func_800829F4(seed: u64, ax in axis()) {
        let s = axis_state(seed, &ax);
        let want = axis_model(&s);
        prop_assume!(want.is_some());
        let after = run("func_800829F4", math::func_800829F4, &s)?;
        same_memory(&after, &want.unwrap())?;
    }
}

// ---- func_80082B38: a quaternion from an axis and an angle ----

const AA: u32 = 0x8030_0600;
const QO: u32 = 0x8030_0620;

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// Any axis (zero and short ones too, which the normalise leaves) and
    /// angles over several turns.
    #[test]
    fn func_80082B38(seed: u64, axis in prop::array::uniform3(fin()), angle in prop_oneof![-720.0f32..720.0, Just(0.0f32), Just(180.0f32), Just(-0.0f32), fin()]) {
        let mut s = state(seed);
        s.randomise_memory(seed ^ 0xB38, QO, 0x10);
        for i in 0..3 {
            wf(&mut s, AA + 4 * i, axis[i as usize]);
        }
        wf(&mut s, AA + 0xC, angle);
        (s.ctx.gpr[A0], s.ctx.gpr[A1]) = (sext(QO), sext(AA));
        let mut w = s.clone();
        let fr = SP_AT - 0x30;
        saves(&mut w, &s, 0x30, &[(0x14, RA)]);
        wr(&mut w, SP_AT, QO);
        wr(&mut w, SP_AT + 4, AA);
        call_f(&mut w, 0x30, angle * 0.5, &[(A1, sext(fr + 0x28)), (A2, sext(fr + 0x24))], imports::func_80014CC0);
        for i in 0..3 {
            wf(&mut w, fr + 0x18 + 4 * i, axis[i as usize]);
        }
        call_c(&mut w, 0x30, &[(A0, sext(fr + 0x18))], imports::func_800154D0);
        let sn = rf(&w, fr + 0x28);
        for i in 0..3 {
            let v = rf(&w, fr + 0x18 + 4 * i) * sn;
            wf(&mut w, QO + 4 * i, v);
        }
        let c = rf(&w, fr + 0x24);
        wf(&mut w, QO + 0xC, c);
        let after = run("func_80082B38", math::func_80082B38, &s)?;
        same_memory(&after, &w)?;
    }
}

// ---- func_80082BE0: the random number generator ----

const SEEDED: u32 = 0x800A_6770;
const RSTATE: u32 = 0x8012_0C30;
const MUL: u32 = 0x41C6_4E6D;

fn inverse(a: u32) -> u32 {
    // Newton's iteration for the inverse of an odd number mod 2^32.
    let mut x = a;
    for _ in 0..5 {
        x = x.wrapping_mul(2u32.wrapping_sub(a.wrapping_mul(x)));
    }
    x
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// Seeded or not (the tick count's low word from the osGetCount double),
    /// states giving each sign, zero and 0x80000000 next.
    #[test]
    fn func_80082BE0(seed: u64, seeded in prop_oneof![Just(0u8), Just(1u8), any::<u8>()], state0: u32,
                     next in prop_oneof![3 => Just(None), 1 => prop_oneof![Just(0x8000_0000u32), Just(0u32), Just(0x7FFF_FFFFu32), Just(0xFFFF_FFFFu32), Just(0x8000_0001u32)].prop_map(Some)],
                     counts in prop::collection::vec(any::<u32>(), 1..3)) {
        let _count = hw::install_count(counts);
        let mut s = state(seed);
        s.rdram.mem().write_u8(SEEDED, seeded);
        // A state whose next value is `next` (seeded: the state is used as
        // is).
        let x0 = match next {
            Some(n) => n.wrapping_sub(0x3039).wrapping_mul(inverse(MUL)),
            None => state0,
        };
        wr(&mut s, RSTATE, x0);
        let mut w = s.clone();
        wr(&mut w, SP_AT - 0x18 + 0x14, s.ctx.gpr[RA] as u32);
        if seeded == 0 {
            call_c(&mut w, 0x18, &[], imports::func_800811DC);
            let lo = w.ctx.gpr[V1] as u32;
            w.rdram.mem().write_u8(SEEDED, 1);
            wr(&mut w, RSTATE, lo);
        }
        let x = word(&w, RSTATE).wrapping_mul(MUL).wrapping_add(0x3039);
        wr(&mut w, RSTATE, x);
        let v0 = if x == 0x8000_0000 { 0 } else { sext((x as i32).wrapping_abs() as u32) };
        let after = run("func_80082BE0", math::func_80082BE0, &s)?;
        same_memory(&after, &w)?;
        prop_assert_eq!(after.ctx.gpr[V0], v0);
    }
}

/// The sequence over many calls (each call a fresh run on the previous
/// state, as the game calls it): the C and the port agree, and the
/// statement's recurrence holds.
#[test]
fn func_80082BE0_sequence() {
    let _count = hw::install_count(vec![0x1234_5678]);
    let mut s = state(1);
    s.rdram.mem().write_u8(SEEDED, 0);
    let mut x = 0u32;
    for k in 0..200 {
        let after = compare("func_80082BE0", math::func_80082BE0, &s).unwrap_or_else(|e| panic!("{e}"));
        if k == 0 {
            x = word(&after, RSTATE).wrapping_sub(0x3039).wrapping_mul(inverse(MUL));
        }
        x = x.wrapping_mul(MUL).wrapping_add(0x3039);
        assert_eq!(word(&after, RSTATE), x);
        s = after;
        s.ctx.gpr[SP] = sext(SP_AT);
    }
}
