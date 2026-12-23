//! Vector maths (single precision), register-exact ports.
//!
//! Vectors are consecutive `f32`s in RDRAM. Float arithmetic follows
//! N64Recomp's C: IEEE single precision on the host, round to nearest, with
//! subnormals (the hardware flushes them: FCR31.FS is set at boot). NaN
//! operands are outside every port's domain here: the oracle asserts on them
//! (`NAN_CHECK`), and the hardware would trap (FCR31.EV). NOTES.md, "Floats".

// Ports keep N64Recomp's names (func_8001514C), capitals included.
#![allow(non_snake_case)]

use crate::imports;
use crate::recomp::{addu, call, enter, fpu, lbu, ld, li, lw, multu, reg::*, s32, sb, sd, sll, slt, sltu, subu, sw, Fpr, RecompContext};
use n64mem::Mem;

/// `func_800005B4(p, a, b, c, u, v, w)` (point in triangle, **guess**: an
/// edge-cross test with `u`, `v`, `w` the edges): all vec3 pointers, the
/// last three on the stack. It returns 0 if `u x v` is zero (each component
/// equal to 0.0, so -0.0 counts). Otherwise, with `c1 = (a - p) x u`, `c2 =
/// (b - p) x v`, `c3 = (c - p) x w` ([`func_80015538`] on frame copies),
/// `|x|` the absolute value as `-x` only when `x < 0` (so -0.0 stays), `s(c)
/// = (|c.x| + |c.y|) + |c.z|` and `dom(c)` the axis of `c`'s largest
/// absolute component (if `|x| < |y|`: 2 if `|y| < |z|`, else 1; otherwise
/// 2 if `|x| < |z|`, else 0):
/// - if `K1 < s(c1)` (`K1` the float at `0x800A80F0`), with `i = dom(c1)`:
///   1 if `c1[i] < 0` (compared in double), `c2[i] <= 0` and `c3[i] <= 0`,
///   or if `c1[i]` is not below 0, `0 <= c2[i]` and `0 <= c3[i]`; else 0.
/// - else if `s(c2) < K2` (`0x800A80F4`): 1.
/// - else, with `i = dom(c2)`: `c3[i] <= 0` if `c2[i] < 0` (in double),
///   else `0 <= c3[i]`, as 1 or 0.
///
/// Frame (`sp - 0x78`): `ra` at `+0x14`; `a - p`, `b - p`, `c - p` at
/// `+0x6C`, `+0x60`, `+0x54` (component by component, each stored after
/// its subtraction), `u x v` then `c1` at `+0x48`, `c2` at `+0x3C`, `c3`
/// at `+0x30`. `p`, `a`, `b` are spilled to their home slots `sp + 0..8`.
/// Leaves `a0 = sp - 0x78 + 0x48` on the zero path and `sp - 0x78 + 0x30`
/// otherwise, `a1`, `a2` and the temporaries from the last cross product,
/// `v1` the axis and `t*`/`at` from the tests, and `f0`..`f18` as the path
/// used them (`f16 = 0.0`, `f14` a third component, `f12`/`f2` absolute
/// values, `f8`/`f18` `K1`/`K2`, `f10:f11` the double 0.0).
///
/// Domain: canonical pointers to 12 bytes in RDRAM, not overlapping the
/// frame; no NaN operand of a subtraction, a negation, a sum, a `cvt.d.s`,
/// or [`func_80015538`]'s arithmetic (the compares may see NaN).
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_800005B4(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    'b_8000096C: {
        // The three differences to the frame, then u x v.
        g[SP] = addu(g[SP], (-0x78i64) as u64);
        sw(m, g[SP], 0x14, g[RA]);
        sw(m, g[SP], 0x78, g[A0]);
        sw(m, g[SP], 0x7C, g[A1]);
        sw(m, g[SP], 0x80, g[A2]);
        ctx.fpr[6].set_u32l(lw(m, g[A0], 0) as u32);
        ctx.fpr[4].set_u32l(lw(m, g[A1], 0) as u32);
        ctx.fpr[8].set_fl(ctx.fpr[4].fl() - ctx.fpr[6].fl());
        sw(m, g[SP], 0x6C, u64::from(ctx.fpr[8].u32l()));
        ctx.fpr[18].set_u32l(lw(m, g[A0], 4) as u32);
        ctx.fpr[10].set_u32l(lw(m, g[A1], 4) as u32);
        ctx.fpr[4].set_fl(ctx.fpr[10].fl() - ctx.fpr[18].fl());
        sw(m, g[SP], 0x70, u64::from(ctx.fpr[4].u32l()));
        ctx.fpr[8].set_u32l(lw(m, g[A0], 8) as u32);
        ctx.fpr[6].set_u32l(lw(m, g[A1], 8) as u32);
        g[A1] = lw(m, g[SP], 0x88);
        ctx.fpr[10].set_fl(ctx.fpr[6].fl() - ctx.fpr[8].fl());
        sw(m, g[SP], 0x74, u64::from(ctx.fpr[10].u32l()));
        ctx.fpr[4].set_u32l(lw(m, g[A0], 0) as u32);
        ctx.fpr[18].set_u32l(lw(m, g[A2], 0) as u32);
        ctx.fpr[6].set_fl(ctx.fpr[18].fl() - ctx.fpr[4].fl());
        sw(m, g[SP], 0x60, u64::from(ctx.fpr[6].u32l()));
        ctx.fpr[10].set_u32l(lw(m, g[A0], 4) as u32);
        ctx.fpr[8].set_u32l(lw(m, g[A2], 4) as u32);
        ctx.fpr[18].set_fl(ctx.fpr[8].fl() - ctx.fpr[10].fl());
        sw(m, g[SP], 0x64, u64::from(ctx.fpr[18].u32l()));
        ctx.fpr[6].set_u32l(lw(m, g[A0], 8) as u32);
        ctx.fpr[4].set_u32l(lw(m, g[A2], 8) as u32);
        g[A2] = lw(m, g[SP], 0x8C);
        ctx.fpr[8].set_fl(ctx.fpr[4].fl() - ctx.fpr[6].fl());
        sw(m, g[SP], 0x68, u64::from(ctx.fpr[8].u32l()));
        ctx.fpr[18].set_u32l(lw(m, g[A0], 0) as u32);
        ctx.fpr[10].set_u32l(lw(m, g[A3], 0) as u32);
        ctx.fpr[4].set_fl(ctx.fpr[10].fl() - ctx.fpr[18].fl());
        sw(m, g[SP], 0x54, u64::from(ctx.fpr[4].u32l()));
        ctx.fpr[8].set_u32l(lw(m, g[A0], 4) as u32);
        ctx.fpr[6].set_u32l(lw(m, g[A3], 4) as u32);
        ctx.fpr[10].set_fl(ctx.fpr[6].fl() - ctx.fpr[8].fl());
        sw(m, g[SP], 0x58, u64::from(ctx.fpr[10].u32l()));
        ctx.fpr[4].set_u32l(lw(m, g[A0], 8) as u32);
        ctx.fpr[18].set_u32l(lw(m, g[A3], 8) as u32);
        g[A0] = addu(g[SP], 0x48);
        ctx.fpr[6].set_fl(ctx.fpr[18].fl() - ctx.fpr[4].fl());
        sw(m, g[SP], 0x5C, u64::from(ctx.fpr[6].u32l()));
        call(imports::func_80015538, m, ctx);
        let g = &mut ctx.gpr;
        // u x v == 0: return 0 (each load in the previous compare's slot).
        ctx.fpr[0].set_u32l(lw(m, g[SP], 0x48) as u32);
        ctx.fpr[2].set_u32l(0);
        g[A0] = addu(g[SP], 0x48);
        g[A1] = addu(g[SP], 0x6C);
        let zero_x = ctx.fpr[2].fl() == ctx.fpr[0].fl();
        ctx.fpr[0].set_u32l(lw(m, g[SP], 0x4C) as u32);
        if zero_x {
            let zero_y = ctx.fpr[2].fl() == ctx.fpr[0].fl();
            ctx.fpr[14].set_u32l(lw(m, g[SP], 0x50) as u32);
            if zero_y && ctx.fpr[2].fl() == ctx.fpr[14].fl() {
                g[V0] = 0;
                break 'b_8000096C;
            }
        }
        // c1, c2, c3; then f12, f2, f0 = |c1| and f18 = s(c1).
        g[A2] = lw(m, g[SP], 0x88);
        call(imports::func_80015538, m, ctx);
        let g = &mut ctx.gpr;
        g[A0] = addu(g[SP], 0x3C);
        g[A1] = addu(g[SP], 0x60);
        g[A2] = lw(m, g[SP], 0x8C);
        call(imports::func_80015538, m, ctx);
        let g = &mut ctx.gpr;
        g[A0] = addu(g[SP], 0x30);
        g[A1] = addu(g[SP], 0x54);
        g[A2] = lw(m, g[SP], 0x90);
        call(imports::func_80015538, m, ctx);
        let g = &mut ctx.gpr;
        ctx.fpr[0].set_u32l(lw(m, g[SP], 0x48) as u32);
        ctx.fpr[16].set_u32l(0);
        g[A0] = addu(g[SP], 0x30);
        ctx.fpr[14].set_u32l(lw(m, g[SP], 0x50) as u32);
        if !(ctx.fpr[0].fl() < ctx.fpr[16].fl()) {
            ctx.fpr[12].set_u32l(ctx.fpr[0].u32l());
        } else {
            ctx.fpr[12].set_fl(-ctx.fpr[0].fl());
        }
        ctx.fpr[0].set_u32l(lw(m, g[SP], 0x4C) as u32);
        if !(ctx.fpr[0].fl() < ctx.fpr[16].fl()) {
            ctx.fpr[2].set_u32l(ctx.fpr[0].u32l());
        } else {
            ctx.fpr[2].set_fl(-ctx.fpr[0].fl());
        }
        let z_neg = ctx.fpr[14].fl() < ctx.fpr[16].fl();
        ctx.fpr[10].set_fl(ctx.fpr[12].fl() + ctx.fpr[2].fl());
        if !z_neg {
            ctx.fpr[0].set_u32l(ctx.fpr[14].u32l());
        } else {
            ctx.fpr[0].set_fl(-ctx.fpr[14].fl());
        }
        ctx.fpr[18].set_fl(ctx.fpr[10].fl() + ctx.fpr[0].fl());
        g[AT] = li(0x800B_0000);
        ctx.fpr[8].set_u32l(lw(m, g[AT], -0x7F10) as u32);
        ctx.fpr[14].set_u32l(lw(m, g[SP], 0x44) as u32);
        if !(ctx.fpr[8].fl() < ctx.fpr[18].fl()) {
            // c1 too small: f12, f2, f0 = |c2| and f8 = s(c2).
            ctx.fpr[0].set_u32l(lw(m, g[SP], 0x3C) as u32);
            if !(ctx.fpr[0].fl() < ctx.fpr[16].fl()) {
                ctx.fpr[12].set_u32l(ctx.fpr[0].u32l());
            } else {
                ctx.fpr[12].set_fl(-ctx.fpr[0].fl());
            }
            ctx.fpr[0].set_u32l(lw(m, g[SP], 0x40) as u32);
            if !(ctx.fpr[0].fl() < ctx.fpr[16].fl()) {
                ctx.fpr[2].set_u32l(ctx.fpr[0].u32l());
            } else {
                ctx.fpr[2].set_fl(-ctx.fpr[0].fl());
            }
            let z_neg = ctx.fpr[14].fl() < ctx.fpr[16].fl();
            g[AT] = li(0x800B_0000);
            ctx.fpr[10].set_fl(ctx.fpr[12].fl() + ctx.fpr[2].fl());
            if !z_neg {
                ctx.fpr[0].set_u32l(ctx.fpr[14].u32l());
            } else {
                ctx.fpr[0].set_fl(-ctx.fpr[14].fl());
            }
            ctx.fpr[8].set_fl(ctx.fpr[10].fl() + ctx.fpr[0].fl());
            ctx.fpr[18].set_u32l(lw(m, g[AT], -0x7F0C) as u32);
            if !(ctx.fpr[8].fl() < ctx.fpr[18].fl()) {
                // v1 = dom(c2); c2[i]'s sign picks c3[i]'s test.
                if !(ctx.fpr[12].fl() < ctx.fpr[2].fl()) {
                    let z = ctx.fpr[12].fl() < ctx.fpr[0].fl();
                    g[V1] = 0;
                    if z {
                        g[V1] = 2;
                    }
                } else if !(ctx.fpr[2].fl() < ctx.fpr[0].fl()) {
                    g[V1] = 1;
                } else {
                    g[V1] = 2;
                }
                g[V0] = sll(g[V1], 2);
                g[T4] = addu(g[SP], g[V0]);
                ctx.fpr[4].set_u32l(lw(m, g[T4], 0x3C) as u32);
                ctx.fpr[10].set_u32h(0); // f11
                ctx.fpr[10].set_u32l(0);
                ctx.fpr[6].set_d(f64::from(ctx.fpr[4].fl()));
                g[T5] = addu(g[A0], g[V0]);
                let neg = ctx.fpr[6].d() < ctx.fpr[10].d();
                g[T6] = addu(g[A0], g[V0]);
                if !neg {
                    ctx.fpr[18].set_u32l(lw(m, g[T6], 0) as u32);
                    g[V0] = u64::from(ctx.fpr[16].fl() <= ctx.fpr[18].fl());
                } else {
                    ctx.fpr[8].set_u32l(lw(m, g[T5], 0) as u32);
                    g[V0] = u64::from(ctx.fpr[8].fl() <= ctx.fpr[16].fl());
                }
            } else {
                g[V0] = 1;
            }
        } else {
            // v1 = dom(c1); c1[i]'s sign picks c2[i]'s and c3[i]'s tests.
            if !(ctx.fpr[12].fl() < ctx.fpr[2].fl()) {
                let z = ctx.fpr[12].fl() < ctx.fpr[0].fl();
                g[V1] = 0;
                if z {
                    g[V1] = 2;
                }
            } else if !(ctx.fpr[2].fl() < ctx.fpr[0].fl()) {
                g[V1] = 1;
            } else {
                g[V1] = 2;
            }
            g[V0] = sll(g[V1], 2);
            g[T9] = addu(g[SP], g[V0]);
            ctx.fpr[4].set_u32l(lw(m, g[T9], 0x48) as u32);
            ctx.fpr[10].set_u32h(0); // f11
            ctx.fpr[10].set_u32l(0);
            ctx.fpr[6].set_d(f64::from(ctx.fpr[4].fl()));
            g[T0] = addu(g[SP], g[V0]);
            let neg = ctx.fpr[6].d() < ctx.fpr[10].d();
            g[T2] = addu(g[SP], g[V0]);
            if !neg {
                ctx.fpr[4].set_u32l(lw(m, g[T2], 0x3C) as u32);
                g[T3] = addu(g[A0], g[V0]);
                if !(ctx.fpr[16].fl() <= ctx.fpr[4].fl()) {
                    g[V0] = 0;
                } else {
                    ctx.fpr[6].set_u32l(lw(m, g[T3], 0) as u32);
                    g[V0] = u64::from(ctx.fpr[16].fl() <= ctx.fpr[6].fl());
                }
            } else {
                ctx.fpr[8].set_u32l(lw(m, g[T0], 0x3C) as u32);
                g[T1] = addu(g[A0], g[V0]);
                if !(ctx.fpr[8].fl() <= ctx.fpr[16].fl()) {
                    g[V0] = 0;
                } else {
                    ctx.fpr[18].set_u32l(lw(m, g[T1], 0) as u32);
                    g[V0] = u64::from(ctx.fpr[18].fl() <= ctx.fpr[16].fl());
                }
            }
        }
    }
    let g = &mut ctx.gpr;
    g[RA] = lw(m, g[SP], 0x14);
    g[SP] = addu(g[SP], 0x78);
}

/// `func_80000D80(out, o, p, n, w)` (line through two points meets a plane,
/// **guess**): `w` is a float on the stack. With the direction `d = p - o`
/// (component by component into a frame copy) normalised by
/// [`func_800154D0`], `no = n.z*o.z + (o.x*n.x + o.y*n.y)` and `dn = n.z*d.z
/// + (d.x*n.x + d.y*n.y)` (sums in that order, nothing fused), `t = (w -
/// no) / dn`, and `out = d * t` (each component stored), then `out += o`
/// (component by component: `out` re-read, `o` re-read after the earlier
/// stores). No test for `dn = 0`.
///
/// Frame (`sp - 0x38`): `ra` at `+0x1C`, `s0` (`= out`) at `+0x18`,
/// restored; `d` at `+0x20..+0x28`; `o` and `n` spilled to their home slots
/// `sp + 0x3C`, `+0x44` and re-read sign-extended. Leaves `a0 = sp - 0x38 +
/// 0x20` as the callee left it, `a1 = o`, `a3 = n`, `f12`, `f14`, `f2` =
/// `n`, `f0 = t`, `f16 = no`, `f18 = dn`, and `f4`..`f10` from the last
/// steps.
///
/// Domain: canonical pointers to 12 bytes, not overlapping the frame;
/// [`func_800154D0`]'s domain; no NaN operand of the differences, products,
/// sums, the division or the scaling (`w` included; a zero `d` normalises
/// to NaN).
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80000D80(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    let f = &mut ctx.fpr;
    g[SP] = addu(g[SP], (-0x38i64) as u64);
    sw(m, g[SP], 0x1C, g[RA]);
    sw(m, g[SP], 0x18, g[S0]);
    f[6].set_u32l(lw(m, g[A1], 0) as u32);
    f[4].set_u32l(lw(m, g[A2], 0) as u32);
    g[S0] = g[A0];
    g[A0] = addu(g[SP], 0x20);
    f[8].set_fl(f[4].fl() - f[6].fl());
    sw(m, g[SP], 0x20, u64::from(f[8].u32l()));
    f[4].set_u32l(lw(m, g[A1], 4) as u32);
    f[10].set_u32l(lw(m, g[A2], 4) as u32);
    f[6].set_fl(f[10].fl() - f[4].fl());
    sw(m, g[SP], 0x24, u64::from(f[6].u32l()));
    f[10].set_u32l(lw(m, g[A1], 8) as u32);
    f[8].set_u32l(lw(m, g[A2], 8) as u32);
    sw(m, g[SP], 0x44, g[A3]);
    sw(m, g[SP], 0x3C, g[A1]);
    f[4].set_fl(f[8].fl() - f[10].fl());
    sw(m, g[SP], 0x28, u64::from(f[4].u32l()));
    call(imports::func_800154D0, m, ctx);
    let g = &mut ctx.gpr;
    let f = &mut ctx.fpr;
    g[A1] = lw(m, g[SP], 0x3C);
    g[A3] = lw(m, g[SP], 0x44);
    // no = n.z*o.z + (o.x*n.x + o.y*n.y)
    f[6].set_u32l(lw(m, g[A1], 0) as u32);
    f[12].set_u32l(lw(m, g[A3], 0) as u32);
    f[10].set_u32l(lw(m, g[A1], 4) as u32);
    f[14].set_u32l(lw(m, g[A3], 4) as u32);
    f[8].set_fl(f[6].fl() * f[12].fl());
    f[2].set_u32l(lw(m, g[A3], 8) as u32);
    f[4].set_fl(f[10].fl() * f[14].fl());
    f[10].set_u32l(lw(m, g[A1], 8) as u32);
    f[6].set_fl(f[8].fl() + f[4].fl());
    f[8].set_fl(f[2].fl() * f[10].fl());
    // dn = n.z*d.z + (d.x*n.x + d.y*n.y)
    f[4].set_u32l(lw(m, g[SP], 0x20) as u32);
    f[10].set_fl(f[4].fl() * f[12].fl());
    f[16].set_fl(f[8].fl() + f[6].fl());
    f[8].set_u32l(lw(m, g[SP], 0x24) as u32);
    f[6].set_fl(f[8].fl() * f[14].fl());
    f[8].set_fl(f[10].fl() + f[6].fl());
    f[10].set_u32l(lw(m, g[SP], 0x28) as u32);
    f[6].set_fl(f[2].fl() * f[10].fl());
    f[10].set_u32l(lw(m, g[SP], 0x48) as u32);
    f[18].set_fl(f[6].fl() + f[8].fl());
    f[6].set_fl(f[10].fl() - f[16].fl());
    f[0].set_fl(f[6].fl() / f[18].fl());
    // out = d * t, then out += o
    f[8].set_fl(f[4].fl() * f[0].fl());
    sw(m, g[S0], 0, u64::from(f[8].u32l()));
    f[10].set_u32l(lw(m, g[SP], 0x24) as u32);
    f[6].set_fl(f[10].fl() * f[0].fl());
    f[10].set_u32l(lw(m, g[S0], 0) as u32);
    sw(m, g[S0], 4, u64::from(f[6].u32l()));
    f[4].set_u32l(lw(m, g[SP], 0x28) as u32);
    f[8].set_fl(f[4].fl() * f[0].fl());
    sw(m, g[S0], 8, u64::from(f[8].u32l()));
    f[6].set_u32l(lw(m, g[A1], 0) as u32);
    f[8].set_u32l(lw(m, g[S0], 4) as u32);
    f[4].set_fl(f[10].fl() + f[6].fl());
    sw(m, g[S0], 0, u64::from(f[4].u32l()));
    f[10].set_u32l(lw(m, g[A1], 4) as u32);
    f[4].set_u32l(lw(m, g[S0], 8) as u32);
    f[6].set_fl(f[8].fl() + f[10].fl());
    sw(m, g[S0], 4, u64::from(f[6].u32l()));
    f[8].set_u32l(lw(m, g[A1], 8) as u32);
    f[10].set_fl(f[4].fl() + f[8].fl());
    sw(m, g[S0], 8, u64::from(f[10].u32l()));
    g[RA] = lw(m, g[SP], 0x1C);
    g[S0] = lw(m, g[SP], 0x18);
    g[SP] = addu(g[SP], 0x38);
}

/// `func_80001D34(plane, ray, out)` (ray_plane, **guess** at the name):
/// where the ray `o + t v` meets the plane `n . x = d`, returning `t` in
/// `f0`, or -1.0 for no hit. `plane` is `n` then `d` (4 floats); `ray` is
/// `o`, `v` and a length `L` (7 floats).
///
/// With `no = n2*o2 + (o0*n0 + o1*n1)` and `nv = n2*v2 + (v0*n0 + v1*n1)`
/// (sums in that order): -1.0 if `K1 <= nv <= K2` in double (the doubles
/// at `0x800A8128`/`0x800A8130`, -1e-4 and 1e-4 in the ROM). Otherwise `t =
/// (d - no) / nv`; -1.0 if `t < 0` or `L < t`. Otherwise `out = v * t`,
/// then `out += o`, component by component (stored, then read back and
/// added), and it returns `t`.
///
/// Saves `f20` (both halves) at `sp - 8` and restores it. Leaves `f16 =
/// nv`, `f20 = f64(nv)` until the restore, `at = 0xBF800000` past the
/// first compare, and `f2`..`f18` as the path left them (`f2 = t` from the
/// division on).
///
/// Domain: canonical pointers (16, 28 and 12 bytes); `n`, `o`, `v`, `d` and
/// every intermediate reaching another operation not NaN (`nv` included:
/// `cvt.d.s` is guarded); on the hit path `t` and each `v_i * t` not NaN.
/// The constants and `L` are only compared (any value). `out` must not
/// overlap `ray` for the statement above (it is re-read after the stores).
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80001D34(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    let f = &mut ctx.fpr;
    g[SP] = addu(g[SP], (-0x10i64) as u64);
    sd(m, g[SP], 8, f[20].u64);
    // no = n . o and nv = n . v, interleaved.
    f[4].set_u32l(lw(m, g[A1], 0) as u32);
    f[12].set_u32l(lw(m, g[A0], 0) as u32);
    f[8].set_u32l(lw(m, g[A1], 4) as u32);
    f[14].set_u32l(lw(m, g[A0], 4) as u32);
    f[6].set_fl(f[4].fl() * f[12].fl());
    f[2].set_u32l(lw(m, g[A0], 8) as u32);
    f[18].set_u32l(lw(m, g[A1], 0xC) as u32);
    f[10].set_fl(f[8].fl() * f[14].fl());
    f[8].set_u32l(lw(m, g[A1], 8) as u32);
    g[AT] = li(0x800B_0000);
    f[4].set_fl(f[6].fl() + f[10].fl());
    f[6].set_fl(f[2].fl() * f[8].fl());
    f[8].set_u32l(lw(m, g[A1], 0x10) as u32);
    f[10].set_fl(f[18].fl() * f[12].fl());
    f[0].set_fl(f[6].fl() + f[4].fl());
    f[6].set_fl(f[8].fl() * f[14].fl());
    f[8].set_u32l(lw(m, g[A1], 0x14) as u32);
    f[4].set_fl(f[10].fl() + f[6].fl());
    f[10].set_fl(f[2].fl() * f[8].fl());
    f[6].u64 = ld(m, g[AT], -0x7ED8);
    g[AT] = li(0x800B_0000);
    f[16].set_fl(f[10].fl() + f[4].fl());
    f[20].set_d(f64::from(f[16].fl()));
    'done: {
        if f[6].d() <= f[20].d() {
            f[8].u64 = ld(m, g[AT], -0x7ED0);
            g[AT] = li(0xBF80_0000);
            if f[20].d() <= f[8].d() {
                // Parallel to the plane.
                f[0].set_u32l(g[AT] as u32);
                break 'done;
            }
        }
        f[10].set_u32l(lw(m, g[A0], 0xC) as u32);
        f[6].set_u32l(0);
        g[AT] = li(0xBF80_0000);
        f[4].set_fl(f[10].fl() - f[0].fl());
        f[2].set_fl(f[4].fl() / f[16].fl());
        if f[2].fl() < f[6].fl() {
            f[0].set_u32l(g[AT] as u32);
            break 'done;
        }
        f[8].set_u32l(lw(m, g[A1], 0x18) as u32);
        g[AT] = li(0xBF80_0000);
        if f[8].fl() < f[2].fl() {
            f[0].set_u32l(g[AT] as u32);
            break 'done;
        }
        // out = v * t, then out += o.
        f[10].set_fl(f[18].fl() * f[2].fl());
        f[0].set_u32l(f[2].u32l());
        sw(m, g[A2], 0, u64::from(f[10].u32l()));
        f[4].set_u32l(lw(m, g[A1], 0x10) as u32);
        f[6].set_fl(f[4].fl() * f[2].fl());
        f[4].set_u32l(lw(m, g[A2], 0) as u32);
        sw(m, g[A2], 4, u64::from(f[6].u32l()));
        f[8].set_u32l(lw(m, g[A1], 0x14) as u32);
        f[10].set_fl(f[8].fl() * f[2].fl());
        sw(m, g[A2], 8, u64::from(f[10].u32l()));
        f[6].set_u32l(lw(m, g[A1], 0) as u32);
        f[10].set_u32l(lw(m, g[A2], 4) as u32);
        f[8].set_fl(f[4].fl() + f[6].fl());
        sw(m, g[A2], 0, u64::from(f[8].u32l()));
        f[4].set_u32l(lw(m, g[A1], 4) as u32);
        f[8].set_u32l(lw(m, g[A2], 8) as u32);
        f[6].set_fl(f[10].fl() + f[4].fl());
        sw(m, g[A2], 4, u64::from(f[6].u32l()));
        f[10].set_u32l(lw(m, g[A1], 8) as u32);
        f[4].set_fl(f[8].fl() + f[10].fl());
        sw(m, g[A2], 8, u64::from(f[4].u32l()));
    }
    f[20].u64 = ld(m, g[SP], 8);
    g[SP] = addu(g[SP], 0x10);
}

/// `func_80014CC0(deg, s, c)` (sine and cosine in degrees): with the float
/// `deg` in `f12`, `r = f32((f64(deg) * P) / D)` (`P`, `D` the doubles at
/// `0x800A8780`/`88`: pi and 180 in the ROM), `*c = cosf(r)` and `*s =
/// sinf(r)` ([`func_8008A750`](crate::libultra::func_8008A750),
/// [`func_8008A8C0`](crate::libultra::func_8008A8C0)), in that order.
///
/// Frame (`sp - 0x20`): `ra` at `+0x14`, `r` at `+0x18` (reloaded into
/// `f12` for the second call); `s`, `c` spilled to their home slots `sp +
/// 4`, `sp + 8`. Leaves `f4`..`f16` from the conversion (`f4 = f64(deg)`,
/// `f8` the product, `f16` the quotient) and the callees' registers.
///
/// Domain: `deg` not NaN (it is widened), and the callees' domains.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80014CC0(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[AT] = li(0x800B_0000);
    ctx.fpr[6].u64 = ld(m, g[AT], -0x7880);
    ctx.fpr[4].set_d(f64::from(ctx.fpr[12].fl()));
    g[AT] = li(0x800B_0000);
    ctx.fpr[8].set_d(ctx.fpr[4].d() * ctx.fpr[6].d());
    ctx.fpr[10].u64 = ld(m, g[AT], -0x7878);
    g[SP] = addu(g[SP], (-0x20i64) as u64);
    sw(m, g[SP], 0x14, g[RA]);
    sw(m, g[SP], 0x24, g[A1]);
    sw(m, g[SP], 0x28, g[A2]);
    ctx.fpr[16].set_d(ctx.fpr[8].d() / ctx.fpr[10].d());
    ctx.fpr[12].set_fl(fpu::cvt_s_d(ctx.fpr[16].d(), fpu::NEAREST));
    sw(m, g[SP], 0x18, u64::from(ctx.fpr[12].u32l()));
    call(imports::func_8008A750, m, ctx);
    let g = &mut ctx.gpr;
    g[T6] = lw(m, g[SP], 0x28);
    ctx.fpr[12].set_u32l(lw(m, g[SP], 0x18) as u32);
    sw(m, g[T6], 0, u64::from(ctx.fpr[0].u32l()));
    call(imports::func_8008A8C0, m, ctx);
    let g = &mut ctx.gpr;
    g[T7] = lw(m, g[SP], 0x24);
    sw(m, g[T7], 0, u64::from(ctx.fpr[0].u32l()));
    g[RA] = lw(m, g[SP], 0x14);
    g[SP] = addu(g[SP], 0x20);
}

/// `func_80014D20(deg)` (tangent in degrees): with the float `deg` in
/// `f12`, [`func_80014CC0`]`(deg, &s, &c)` (sine and cosine in degrees,
/// into the frame) and `f0 = s / c`. No test for `c = 0`.
///
/// Frame (`sp - 0x28`): `ra` at `+0x14`, `s` at `+0x20`, `c` at `+0x1C`.
/// Leaves `a1`, `a2` as the callee left them, `f4 = s`, `f6 = c`, and the
/// callee's registers.
///
/// Domain: the callee's; `s` and `c` not NaN.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80014D20(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x28i64) as u64);
    sw(m, g[SP], 0x14, g[RA]);
    g[A1] = addu(g[SP], 0x20);
    g[A2] = addu(g[SP], 0x1C);
    call(imports::func_80014CC0, m, ctx);
    let g = &mut ctx.gpr;
    let f = &mut ctx.fpr;
    g[RA] = lw(m, g[SP], 0x14);
    f[4].set_u32l(lw(m, g[SP], 0x20) as u32);
    f[6].set_u32l(lw(m, g[SP], 0x1C) as u32);
    g[SP] = addu(g[SP], 0x28);
    f[0].set_fl(f[4].fl() / f[6].fl());
}

/// `func_80014D4C(x)` (arcsine in degrees, **guess** at the name): `asin(x)`
/// in degrees in `f0`, by the game's own series. With the floats `C0..C5`
/// at `0x800A8790` (0.999999, -0.999999, 0.7071068, -0.7071068, 0.001,
/// -0.001 in the ROM), `P1..P4` at `0x800A87A8` (1/6, 3/40, 15/336,
/// 0.047446) and the double `D` at `0x800A87B8` (pi):
///
/// - `C0 < x`: 90.0; `x < C1`: -90.0.
/// - Unless `C3 < x < C2`, it spills `x` to `[sp - 8]` and works on `y =
///   sqrt(1 - x*x)` (negated for `x < 0`) instead, flagging `v0 = 1`;
///   otherwise `y = x`, `v0 = 0`.
/// - `r = y` if `C5 < y < C4`, else `r = (((y^3*P1 + y) + y^5*P2) + y^7*P3)
///   + y^9*P4` with `y^3 = y*y^2`, `y^5 = y^3*y^2`, `y^7 = y^5*y^2`, `y^9 =
///   y^7*y^2` (all f32, not fused).
/// - `d = f32(f64(r * 180.0) / D)` (the multiply in f32, the division in
///   double, rounded to nearest).
/// - With `v0 = 1`: `-90 - d` if the spilled `x < 0`, else `90 - d`.
///
/// Leaves `at` = the last constant's upper half, and the FPRs of the path
/// (`f4`..`f18`, `f2` = the result before the move to `f0`).
///
/// Domain: `x` not NaN (every non-NaN `x` is fine with the ROM's
/// constants: the square root's operand stays positive).
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80014D4C(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    let f = &mut ctx.fpr;
    g[AT] = li(0x800B_0000);
    f[4].set_u32l(lw(m, g[AT], -0x7870) as u32);
    g[SP] = addu(g[SP], (-8i64) as u64);
    'done: {
        if f[4].fl() < f[12].fl() {
            g[AT] = li(0x42B4_0000);
            f[0].set_u32l(g[AT] as u32);
            break 'done;
        }
        f[6].set_u32l(lw(m, g[AT], -0x786C) as u32);
        if f[12].fl() < f[6].fl() {
            g[AT] = li(0xC2B4_0000);
            f[0].set_u32l(g[AT] as u32);
            break 'done;
        }
        'reduced: {
            f[8].set_u32l(lw(m, g[AT], -0x7868) as u32);
            if f[12].fl() < f[8].fl() {
                f[10].set_u32l(lw(m, g[AT], -0x7864) as u32);
                if f[10].fl() < f[12].fl() {
                    // Near 0: the series on x itself.
                    g[V0] = 0;
                    break 'reduced;
                }
            }
            // Near +-1: y = +-sqrt(1 - x*x).
            f[4].set_u32l(0);
            g[V0] = 1;
            sw(m, g[SP], 0, u64::from(f[12].u32l()));
            g[AT] = li(0x3F80_0000);
            if f[12].fl() < f[4].fl() {
                f[8].set_fl(f[12].fl() * f[12].fl());
                f[6].set_u32l(g[AT] as u32);
                f[0].set_fl(f[6].fl() - f[8].fl());
                f[0].set_fl(f[0].fl().sqrt());
                f[12].set_fl(-f[0].fl());
            } else {
                f[4].set_fl(f[12].fl() * f[12].fl());
                f[10].set_u32l(g[AT] as u32);
                f[0].set_fl(f[10].fl() - f[4].fl());
                f[12].set_fl(f[0].fl().sqrt());
            }
        }
        g[AT] = li(0x800B_0000);
        'series: {
            f[6].set_u32l(lw(m, g[AT], -0x7860) as u32);
            if f[12].fl() < f[6].fl() {
                f[8].set_u32l(lw(m, g[AT], -0x785C) as u32);
                if f[8].fl() < f[12].fl() {
                    f[2].set_u32l(f[12].u32l());
                    break 'series;
                }
            }
            f[0].set_fl(f[12].fl() * f[12].fl());
            f[10].set_u32l(lw(m, g[AT], -0x7858) as u32);
            f[8].set_u32l(lw(m, g[AT], -0x7854) as u32);
            f[14].set_fl(f[12].fl() * f[0].fl());
            f[16].set_fl(f[14].fl() * f[0].fl());
            f[18].set_fl(f[16].fl() * f[0].fl());
            f[4].set_fl(f[14].fl() * f[10].fl());
            f[6].set_fl(f[4].fl() + f[12].fl());
            f[10].set_fl(f[16].fl() * f[8].fl());
            f[8].set_u32l(lw(m, g[AT], -0x7850) as u32);
            f[4].set_fl(f[6].fl() + f[10].fl());
            f[6].set_fl(f[18].fl() * f[8].fl());
            f[10].set_fl(f[4].fl() + f[6].fl());
            f[8].set_fl(f[18].fl() * f[0].fl());
            f[4].set_u32l(lw(m, g[AT], -0x784C) as u32);
            f[6].set_fl(f[8].fl() * f[4].fl());
            f[2].set_fl(f[10].fl() + f[6].fl());
        }
        // Degrees: r * 180 / pi, the division in double.
        g[AT] = li(0x4334_0000);
        f[8].set_u32l(g[AT] as u32);
        g[AT] = li(0x800B_0000);
        f[6].u64 = ld(m, g[AT], -0x7848);
        f[4].set_fl(f[2].fl() * f[8].fl());
        f[10].set_d(f64::from(f[4].fl()));
        f[4].set_u32l(lw(m, g[SP], 0) as u32);
        f[8].set_d(f[10].d() / f[6].d());
        f[2].set_fl(fpu::cvt_s_d(f[8].d(), fpu::NEAREST));
        if g[V0] != 0 {
            f[10].set_u32l(0);
            g[AT] = li(0x42B4_0000);
            if f[4].fl() < f[10].fl() {
                g[AT] = li(0xC2B4_0000);
                f[6].set_u32l(g[AT] as u32);
                f[2].set_fl(f[6].fl() - f[2].fl());
            } else {
                f[8].set_u32l(g[AT] as u32);
                f[2].set_fl(f[8].fl() - f[2].fl());
            }
        }
        f[0].set_u32l(f[2].u32l());
    }
    g[SP] = addu(g[SP], 8);
}

/// `func_80014F2C(x)` (acos in degrees): `90.0 - asin_deg(x)`
/// ([`func_80014D4C`]), in `f0`, with `f4 = 90.0` and `at = 0x42B40000`.
///
/// Frame (`sp - 0x18`): `ra` at `+0x14`. Leaves the callee's registers.
///
/// Domain: the callee's; its result not NaN.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80014F2C(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x18i64) as u64);
    sw(m, g[SP], 0x14, g[RA]);
    call(imports::func_80014D4C, m, ctx);
    let g = &mut ctx.gpr;
    g[RA] = lw(m, g[SP], 0x14);
    g[AT] = li(0x42B4_0000);
    ctx.fpr[4].set_u32l(g[AT] as u32);
    g[SP] = addu(g[SP], 0x18);
    ctx.fpr[0].set_fl(ctx.fpr[4].fl() - ctx.fpr[0].fl());
}

/// `func_80014F54(y, x)` (atan2 in degrees, **guess** at the name) with
/// the floats in `f12`/`f14`: the angle of `(x, y)` in degrees in `f0`, by
/// the game's own series. With the floats `K0..K3` at `0x800A87C0` (1e-4,
/// then -1e-4 three times in the ROM), `Q1..Q4` at `0x800A87D0` (1/3, 1/5,
/// 1/7, 0.063235), the double `D` at `0x800A87E0` (pi) and `K8`, `K9` at
/// `0x800A87E8` (-1e-4 twice):
///
/// - `K1 <= x < K0`: `a = 90`. Else `K2 <= y < K0`: `a = 0`.
/// - Else with `ay = |y|`, `ax = |x|` (negated when `< 0`): `t = ay / ax`,
///   or `t = ax / ay` with `v0 = 1` if `ax < ay`. `y` and `x` are spilled
///   to `[sp]`/`[sp + 4]` (the caller's argument slots). `a = 0` if `K3 <= t
///   < K0`, else `a = f32(f64(p * 180.0) / D)` with `p = (((t - t^3*Q1) +
///   t^5*Q2) - t^7*Q3) + t^9*Q4` (powers by repeated `* t^2`, f32, not
///   fused; `y`, `x` reloaded from the slots). Then `a = 90 - a` if `v0`.
/// - Finally `a = 180 - a` if `x < K8`, then `a = -a` if `y < K9`.
///
/// Leaves `v0` as above (0 on the early paths), `f18` = `a` (also in `f0`),
/// `at` = the last constant's upper half, and the path's FPRs.
///
/// Domain: `x`, `y` not NaN, and not both infinite (`t` would be NaN and
/// reach the series).
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80014F54(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    let f = &mut ctx.fpr;
    'quadrant: {
        g[AT] = li(0x800B_0000);
        f[18].set_u32l(lw(m, g[AT], -0x7840) as u32);
        // `y < K0`, computed in one of two delay slots.
        let y_small;
        if f[14].fl() < f[18].fl() {
            f[4].set_u32l(lw(m, g[AT], -0x783C) as u32);
            g[AT] = li(0x42B4_0000);
            if f[4].fl() <= f[14].fl() {
                f[18].set_u32l(g[AT] as u32);
                break 'quadrant;
            }
        }
        y_small = f[12].fl() < f[18].fl();
        g[AT] = li(0x800B_0000);
        if y_small {
            f[6].set_u32l(lw(m, g[AT], -0x7838) as u32);
            if f[6].fl() <= f[12].fl() {
                f[18].set_u32l(0);
                break 'quadrant;
            }
        }
        f[2].set_u32l(0);
        g[V0] = 0;
        if f[12].fl() < f[2].fl() {
            f[0].set_fl(-f[12].fl());
        } else {
            f[0].set_u32l(f[12].u32l());
        }
        if f[14].fl() < f[2].fl() {
            f[16].set_fl(-f[14].fl());
        } else {
            f[16].set_u32l(f[14].u32l());
        }
        if f[16].fl() < f[0].fl() {
            g[V0] = 1;
            f[2].set_fl(f[16].fl() / f[0].fl());
        } else {
            f[2].set_fl(f[0].fl() / f[16].fl());
        }
        'series: {
            let t_small = f[2].fl() < f[18].fl();
            sw(m, g[SP], 0, u64::from(f[12].u32l()));
            sw(m, g[SP], 4, u64::from(f[14].u32l()));
            if t_small {
                f[8].set_u32l(lw(m, g[AT], -0x7834) as u32);
                sw(m, g[SP], 0, u64::from(f[12].u32l()));
                sw(m, g[SP], 4, u64::from(f[14].u32l()));
                if f[8].fl() <= f[2].fl() {
                    f[18].set_u32l(0);
                    break 'series;
                }
            }
            f[0].set_fl(f[2].fl() * f[2].fl());
            f[10].set_u32l(lw(m, g[AT], -0x7830) as u32);
            f[8].set_u32l(lw(m, g[AT], -0x782C) as u32);
            f[12].set_fl(f[2].fl() * f[0].fl());
            f[14].set_fl(f[12].fl() * f[0].fl());
            f[16].set_fl(f[14].fl() * f[0].fl());
            f[4].set_fl(f[12].fl() * f[10].fl());
            f[12].set_u32l(lw(m, g[SP], 0) as u32);
            f[10].set_fl(f[14].fl() * f[8].fl());
            f[8].set_u32l(lw(m, g[AT], -0x7828) as u32);
            f[14].set_u32l(lw(m, g[SP], 4) as u32);
            f[6].set_fl(f[2].fl() - f[4].fl());
            f[4].set_fl(f[6].fl() + f[10].fl());
            f[6].set_fl(f[16].fl() * f[8].fl());
            f[10].set_fl(f[4].fl() - f[6].fl());
            f[8].set_fl(f[16].fl() * f[0].fl());
            f[4].set_u32l(lw(m, g[AT], -0x7824) as u32);
            g[AT] = li(0x4334_0000);
            f[6].set_fl(f[8].fl() * f[4].fl());
            f[4].set_u32l(g[AT] as u32);
            g[AT] = li(0x800B_0000);
            f[8].set_fl(f[10].fl() + f[6].fl());
            f[10].set_fl(f[8].fl() * f[4].fl());
            f[8].u64 = ld(m, g[AT], -0x7820);
            f[6].set_d(f64::from(f[10].fl()));
            f[4].set_d(f[6].d() / f[8].d());
            f[18].set_fl(fpu::cvt_s_d(f[4].d(), fpu::NEAREST));
        }
        g[AT] = li(0x42B4_0000);
        if g[V0] != 0 {
            f[10].set_u32l(g[AT] as u32);
            f[18].set_fl(f[10].fl() - f[18].fl());
        }
    }
    g[AT] = li(0x800B_0000);
    f[6].set_u32l(lw(m, g[AT], -0x7818) as u32);
    g[AT] = li(0x4334_0000);
    if f[14].fl() < f[6].fl() {
        f[8].set_u32l(g[AT] as u32);
        f[18].set_fl(f[8].fl() - f[18].fl());
    }
    g[AT] = li(0x800B_0000);
    f[4].set_u32l(lw(m, g[AT], -0x7814) as u32);
    if f[12].fl() < f[4].fl() {
        f[18].set_fl(-f[18].fl());
    }
    f[0].set_u32l(f[18].u32l());
}

/// `func_8001514C(out, a, b)` (vec2_add): `out = b + a`, two floats. Each
/// component is loaded, added and stored before the next, so `out` may alias
/// `a` or `b`. (It adds `b`'s component to `a`'s in that operand order,
/// which only matters for NaN payloads.)
///
/// Leaves `f4`, `f6`, `f8` (x) and `f16`, `f10`, `f18` (y): `b`'s and `a`'s
/// components and the sums.
///
/// Domain: canonical `out`, `a`, `b` with 8 bytes each in RDRAM; no NaN
/// components.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8001514C(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    let f = &mut ctx.fpr;
    f[4].set_u32l(lw(m, g[A2], 0) as u32);
    f[6].set_u32l(lw(m, g[A1], 0) as u32);
    f[8].set_fl(f[4].fl() + f[6].fl());
    sw(m, g[A0], 0, u64::from(f[8].u32l()));
    f[16].set_u32l(lw(m, g[A1], 4) as u32);
    f[10].set_u32l(lw(m, g[A2], 4) as u32);
    f[18].set_fl(f[10].fl() + f[16].fl());
    sw(m, g[A0], 4, u64::from(f[18].u32l()));
}

/// `func_80015170(out, s, v)` (vec2_scale): `out = v * s`, with the float
/// `s` passed in `a1` (the o32 convention for a float after a pointer).
/// Component by component, so `out` may alias `v`.
///
/// Leaves `f12 = s`, `f4`/`f6` (x: `v`'s component and the product) and
/// `f8`/`f10` (y).
///
/// Domain: canonical `out`, `v` with 8 bytes each in RDRAM; `s` and the
/// components not NaN.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80015170(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    let f = &mut ctx.fpr;
    f[12].set_u32l(g[A1] as u32);
    f[4].set_u32l(lw(m, g[A2], 0) as u32);
    f[6].set_fl(f[4].fl() * f[12].fl());
    sw(m, g[A0], 0, u64::from(f[6].u32l()));
    f[8].set_u32l(lw(m, g[A2], 4) as u32);
    f[10].set_fl(f[8].fl() * f[12].fl());
    sw(m, g[A0], 4, u64::from(f[10].u32l()));
}

/// `func_80015190(out, p, s, q)` (vec2 multiply-add): `out = q * s + p`
/// with the float `s` in `a2`, component by component (`(q.x * s) + p.x`,
/// not fused), each stored before the next is loaded, so `out` may alias
/// `p` or `q`.
///
/// Leaves `f12 = s`, `f4`/`f16` = `q`'s components, `f8`/`f4` = `p`'s
/// (the second overwrites the first), `f6`/`f18` the products, `f10`/`f6`
/// the sums.
///
/// Domain: canonical pointers to 8 bytes; `s`, the components and the
/// products not NaN.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80015190(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    let f = &mut ctx.fpr;
    f[12].set_u32l(g[A2] as u32);
    f[4].set_u32l(lw(m, g[A3], 0) as u32);
    f[8].set_u32l(lw(m, g[A1], 0) as u32);
    f[6].set_fl(f[4].fl() * f[12].fl());
    f[10].set_fl(f[6].fl() + f[8].fl());
    sw(m, g[A0], 0, u64::from(f[10].u32l()));
    f[16].set_u32l(lw(m, g[A3], 4) as u32);
    f[4].set_u32l(lw(m, g[A1], 4) as u32);
    f[18].set_fl(f[16].fl() * f[12].fl());
    f[6].set_fl(f[18].fl() + f[4].fl());
    sw(m, g[A0], 4, u64::from(f[6].u32l()));
}

/// `func_800151C0(v)` (vec2_length): returns `sqrt(y*y + x*x)` in `f0`, the
/// squares added in that order. `sqrt.s` is IEEE (correctly rounded), which
/// Rust's `f32::sqrt` also is; no game table is involved.
///
/// Leaves `f2 = y`, `f12 = x`, `f4 = y*y`, `f6 = x*x`.
///
/// Domain: canonical `v` with 8 bytes in RDRAM; no NaN components.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_800151C0(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mem, ctx) = enter(rdram, ctx);
    let g = &ctx.gpr;
    let f = &mut ctx.fpr;
    f[2].set_u32l(lw(&mem, g[A0], 4) as u32);
    f[12].set_u32l(lw(&mem, g[A0], 0) as u32);
    f[4].set_fl(f[2].fl() * f[2].fl());
    f[6].set_fl(f[12].fl() * f[12].fl());
    f[0].set_fl(f[4].fl() + f[6].fl());
    f[0].set_fl(f[0].fl().sqrt());
}

/// `func_800151E0(v)` (vec2 normalise): with `n` = the length
/// ([`func_800151C0`]), `v /= n` component by component (both quotients
/// computed before the stores) if `K <= n` (`K` the float at `0x800A87F0`);
/// returns `n` in `f0` (and `f2`).
///
/// Frame (`sp - 0x18`): `ra` at `+0x14`; `v` spilled to its home slot `sp
/// + 0`. Leaves `f4 = K`, `at = 0x800B0000`, `a0 = v`, on the normalising
/// path `f6`, `f10` = the components and `f8`, `f16` the quotients, and
/// the callee's registers.
///
/// Domain: the callee's; `K` any (only compared).
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_800151E0(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x18i64) as u64);
    sw(m, g[SP], 0x14, g[RA]);
    sw(m, g[SP], 0x18, g[A0]);
    call(imports::func_800151C0, m, ctx);
    let g = &mut ctx.gpr;
    g[AT] = li(0x800B_0000);
    ctx.fpr[4].set_u32l(lw(m, g[AT], -0x7810) as u32);
    g[A0] = lw(m, g[SP], 0x18);
    ctx.fpr[2].set_u32l(ctx.fpr[0].u32l());
    if !(ctx.fpr[4].fl() <= ctx.fpr[0].fl()) {
        g[RA] = lw(m, g[SP], 0x14);
    } else {
        ctx.fpr[6].set_u32l(lw(m, g[A0], 0) as u32);
        ctx.fpr[10].set_u32l(lw(m, g[A0], 4) as u32);
        ctx.fpr[8].set_fl(ctx.fpr[6].fl() / ctx.fpr[0].fl());
        ctx.fpr[16].set_fl(ctx.fpr[10].fl() / ctx.fpr[0].fl());
        sw(m, g[A0], 0, u64::from(ctx.fpr[8].u32l()));
        sw(m, g[A0], 4, u64::from(ctx.fpr[16].u32l()));
        g[RA] = lw(m, g[SP], 0x14);
    }
    g[SP] = addu(g[SP], 0x18);
    ctx.fpr[0].set_u32l(ctx.fpr[2].u32l());
}

/// `func_8001523C(a, b)` (vec2_dist_sq): returns `(a.x - b.x)^2 + (a.y -
/// b.y)^2` in `f0`.
///
/// Leaves `f4`, `f6`, `f8`, `f10` (the components), `f2`/`f12` (the
/// differences) and `f16`/`f18` (their squares).
///
/// Domain: canonical `a`, `b` with 8 bytes each in RDRAM; no NaN components.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8001523C(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mem, ctx) = enter(rdram, ctx);
    let g = &ctx.gpr;
    let f = &mut ctx.fpr;
    f[4].set_u32l(lw(&mem, g[A0], 0) as u32);
    f[6].set_u32l(lw(&mem, g[A1], 0) as u32);
    f[8].set_u32l(lw(&mem, g[A0], 4) as u32);
    f[10].set_u32l(lw(&mem, g[A1], 4) as u32);
    f[2].set_fl(f[4].fl() - f[6].fl());
    f[12].set_fl(f[8].fl() - f[10].fl());
    f[16].set_fl(f[2].fl() * f[2].fl());
    f[18].set_fl(f[12].fl() * f[12].fl());
    f[0].set_fl(f[16].fl() + f[18].fl());
}

/// `func_80015268(out, x, y, z)` (vec3 set): `out = (x, y, z)` with the
/// floats in `a1`, `a2`, `a3`; `z` goes through its spill slot `[sp +
/// 0xC]`. Bits are copied, NaNs included.
///
/// Leaves `f12 = x`, `f14 = y`, `f4 = z`.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80015268(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    let f = &mut ctx.fpr;
    f[12].set_u32l(g[A1] as u32);
    f[14].set_u32l(g[A2] as u32);
    sw(m, g[SP], 0xC, g[A3]);
    sw(m, g[A0], 0, u64::from(f[12].u32l()));
    sw(m, g[A0], 4, u64::from(f[14].u32l()));
    f[4].set_u32l(lw(m, g[SP], 0xC) as u32);
    sw(m, g[A0], 8, u64::from(f[4].u32l()));
}

/// `func_80015288(out, v)` (vec3 copy): `out = v`, word by word (each
/// loaded just before its store). Leaves `f4`, `f6`, `f8` = the words.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80015288(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    let f = &mut ctx.fpr;
    f[4].set_u32l(lw(m, g[A1], 0) as u32);
    sw(m, g[A0], 0, u64::from(f[4].u32l()));
    f[6].set_u32l(lw(m, g[A1], 4) as u32);
    sw(m, g[A0], 4, u64::from(f[6].u32l()));
    f[8].set_u32l(lw(m, g[A1], 8) as u32);
    sw(m, g[A0], 8, u64::from(f[8].u32l()));
}

/// `func_800152A4(out, v)` (vec3 negate): `out = -v`, component by
/// component. `neg.s` flips the sign bit (and is NaN-checked in the C).
///
/// Leaves `f4`/`f8`/`f16` = `v`'s components, `f6`/`f10`/`f18` = the
/// negations.
///
/// Domain: canonical pointers to 12 bytes; no NaN components.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_800152A4(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    let f = &mut ctx.fpr;
    f[4].set_u32l(lw(m, g[A1], 0) as u32);
    f[6].set_fl(-f[4].fl());
    sw(m, g[A0], 0, u64::from(f[6].u32l()));
    f[8].set_u32l(lw(m, g[A1], 4) as u32);
    f[10].set_fl(-f[8].fl());
    sw(m, g[A0], 4, u64::from(f[10].u32l()));
    f[16].set_u32l(lw(m, g[A1], 8) as u32);
    f[18].set_fl(-f[16].fl());
    sw(m, g[A0], 8, u64::from(f[18].u32l()));
}

/// `func_800152CC(a, b)` (vec3 equal): 1 if `a.x == b.x`, `a.y == b.y` and
/// `a.z == b.z` (IEEE equality: `0.0 == -0.0`, NaN never equal), else 0;
/// it stops loading at the first unequal component. Compares only, so any
/// bits are in the domain.
///
/// Leaves `f4`/`f6`, `f8`/`f10`, `f16`/`f18` = the components it loaded.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_800152CC(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mem, ctx) = enter(rdram, ctx);
    let m = &mem;
    let g = &mut ctx.gpr;
    let f = &mut ctx.fpr;
    g[V0] = 0;
    for (off, a, b) in [(0, 4, 6), (4, 8, 10), (8, 16, 18)] {
        f[a].set_u32l(lw(m, g[A0], off) as u32);
        f[b].set_u32l(lw(m, g[A1], off) as u32);
        if f[a].fl() != f[b].fl() {
            return;
        }
    }
    g[V0] = 1;
}

/// `func_80015328(out, a, b)` (vec3 add): `out = b + a`, component by
/// component, each stored before the next is loaded (so `out` may alias
/// either input).
///
/// Leaves `f4`/`f10`/`f4` = `b`'s components, `f6`/`f16`/`f6` = `a`'s, and
/// `f8`/`f18`/`f8` the sums (later ones overwrite earlier ones).
///
/// Domain: canonical pointers to 12 bytes; no NaN components.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80015328(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    let f = &mut ctx.fpr;
    f[4].set_u32l(lw(m, g[A2], 0) as u32);
    f[6].set_u32l(lw(m, g[A1], 0) as u32);
    f[8].set_fl(f[4].fl() + f[6].fl());
    sw(m, g[A0], 0, u64::from(f[8].u32l()));
    f[16].set_u32l(lw(m, g[A1], 4) as u32);
    f[10].set_u32l(lw(m, g[A2], 4) as u32);
    f[18].set_fl(f[10].fl() + f[16].fl());
    sw(m, g[A0], 4, u64::from(f[18].u32l()));
    f[6].set_u32l(lw(m, g[A1], 8) as u32);
    f[4].set_u32l(lw(m, g[A2], 8) as u32);
    f[8].set_fl(f[4].fl() + f[6].fl());
    sw(m, g[A0], 8, u64::from(f[8].u32l()));
}

/// `func_8001535C(out, a, b)` (vec3 subtract): `out = a - b`, component by
/// component, each stored before the next is loaded.
///
/// Leaves `f4`/`f10`/`f4` = `a`'s components, `f6`/`f16`/`f6` = `b`'s, and
/// `f8`/`f18`/`f8` the differences.
///
/// Domain: canonical pointers to 12 bytes; no NaN components.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8001535C(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    let f = &mut ctx.fpr;
    f[4].set_u32l(lw(m, g[A1], 0) as u32);
    f[6].set_u32l(lw(m, g[A2], 0) as u32);
    f[8].set_fl(f[4].fl() - f[6].fl());
    sw(m, g[A0], 0, u64::from(f[8].u32l()));
    f[16].set_u32l(lw(m, g[A2], 4) as u32);
    f[10].set_u32l(lw(m, g[A1], 4) as u32);
    f[18].set_fl(f[10].fl() - f[16].fl());
    sw(m, g[A0], 4, u64::from(f[18].u32l()));
    f[6].set_u32l(lw(m, g[A2], 8) as u32);
    f[4].set_u32l(lw(m, g[A1], 8) as u32);
    f[8].set_fl(f[4].fl() - f[6].fl());
    sw(m, g[A0], 8, u64::from(f[8].u32l()));
}

/// `func_80015390(a, b)` (vec3 dot): `b.z * a.z + (a.x * b.x + a.y * b.y)`
/// in `f0`, summed in that order.
///
/// Leaves `f4`, `f10` = `a.x`, `a.z`; `f6` = `b.z`; `f8`, `f18`, `f16` =
/// the products; `f4` = the partial sum.
///
/// Domain: canonical pointers to 12 bytes; no NaN components, products or
/// partial sum (the result may be NaN).
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80015390(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mem, ctx) = enter(rdram, ctx);
    let m = &mem;
    let g = &mut ctx.gpr;
    let f = &mut ctx.fpr;
    f[4].set_u32l(lw(m, g[A0], 0) as u32);
    f[6].set_u32l(lw(m, g[A1], 0) as u32);
    f[10].set_u32l(lw(m, g[A0], 4) as u32);
    f[16].set_u32l(lw(m, g[A1], 4) as u32);
    f[8].set_fl(f[4].fl() * f[6].fl());
    f[6].set_u32l(lw(m, g[A1], 8) as u32);
    f[18].set_fl(f[10].fl() * f[16].fl());
    f[10].set_u32l(lw(m, g[A0], 8) as u32);
    f[16].set_fl(f[6].fl() * f[10].fl());
    f[4].set_fl(f[8].fl() + f[18].fl());
    f[0].set_fl(f[16].fl() + f[4].fl());
}

/// `func_800153C0(v)` (vec3 length): `sqrt(z*z + (x*x + y*y))` in `f0`.
/// `sqrt.s` is IEEE (correctly rounded), as is Rust's `f32::sqrt`.
///
/// Leaves `f12`, `f14`, `f2` = the components, `f4`, `f6`, `f10` = their
/// squares, `f8` = the partial sum.
///
/// Domain: canonical `v` with 12 bytes; no NaN components or partial sum.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_800153C0(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mem, ctx) = enter(rdram, ctx);
    let m = &mem;
    let g = &mut ctx.gpr;
    let f = &mut ctx.fpr;
    f[12].set_u32l(lw(m, g[A0], 0) as u32);
    f[14].set_u32l(lw(m, g[A0], 4) as u32);
    f[2].set_u32l(lw(m, g[A0], 8) as u32);
    f[4].set_fl(f[12].fl() * f[12].fl());
    f[6].set_fl(f[14].fl() * f[14].fl());
    f[8].set_fl(f[4].fl() + f[6].fl());
    f[10].set_fl(f[2].fl() * f[2].fl());
    f[0].set_fl(f[10].fl() + f[8].fl());
    f[0].set_fl(f[0].fl().sqrt());
}

/// `func_800153EC(a, b)` (vec3 squared distance): with `d = a - b`,
/// `(d.x*d.x + d.y*d.y) + d.z*d.z` in `f0`.
///
/// Leaves `f2`, `f12`, `f14` = `d`; `f4`, `f6`, `f10` = the squares; `f8`
/// = the partial sum; `f16`/`f18` = the z components.
///
/// Domain: canonical pointers to 12 bytes; no NaN components, differences
/// or partial sum.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_800153EC(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mem, ctx) = enter(rdram, ctx);
    let m = &mem;
    let g = &mut ctx.gpr;
    let f = &mut ctx.fpr;
    f[4].set_u32l(lw(m, g[A0], 0) as u32);
    f[6].set_u32l(lw(m, g[A1], 0) as u32);
    f[8].set_u32l(lw(m, g[A0], 4) as u32);
    f[10].set_u32l(lw(m, g[A1], 4) as u32);
    f[2].set_fl(f[4].fl() - f[6].fl());
    f[16].set_u32l(lw(m, g[A0], 8) as u32);
    f[18].set_u32l(lw(m, g[A1], 8) as u32);
    f[12].set_fl(f[8].fl() - f[10].fl());
    f[4].set_fl(f[2].fl() * f[2].fl());
    f[14].set_fl(f[16].fl() - f[18].fl());
    f[6].set_fl(f[12].fl() * f[12].fl());
    f[8].set_fl(f[4].fl() + f[6].fl());
    f[10].set_fl(f[14].fl() * f[14].fl());
    f[0].set_fl(f[8].fl() + f[10].fl());
}

/// `func_80015428(a, b)` (vec2 distance): with `d = b - a` spilled to a
/// frame (`sp - 8`), `sqrt(d.y*d.y + d.x*d.x)` in `f0`.
///
/// Leaves `f8`, `f4` = `d.x`, `d.y` (reloaded from the frame), `f6`,
/// `f10` = their squares, and `f16`, `f10`/`f18` from the loads.
///
/// Domain: canonical pointers to 8 bytes; no NaN components, differences
/// or sum of squares' operands.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80015428(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    let f = &mut ctx.fpr;
    f[4].set_u32l(lw(m, g[A1], 0) as u32);
    f[6].set_u32l(lw(m, g[A0], 0) as u32);
    g[SP] = addu(g[SP], (-8i64) as u64);
    f[8].set_fl(f[4].fl() - f[6].fl());
    sw(m, g[SP], 0, u64::from(f[8].u32l()));
    f[16].set_u32l(lw(m, g[A0], 4) as u32);
    f[10].set_u32l(lw(m, g[A1], 4) as u32);
    f[8].set_u32l(lw(m, g[SP], 0) as u32);
    f[18].set_fl(f[10].fl() - f[16].fl());
    sw(m, g[SP], 4, u64::from(f[18].u32l()));
    f[4].set_u32l(lw(m, g[SP], 4) as u32);
    g[SP] = addu(g[SP], 8);
    f[6].set_fl(f[4].fl() * f[4].fl());
    f[10].set_fl(f[8].fl() * f[8].fl());
    f[0].set_fl(f[6].fl() + f[10].fl());
    f[0].set_fl(f[0].fl().sqrt());
}

/// `func_80015470(a, b)` (vec3 distance): with `d = b - a` spilled to a
/// frame (`sp - 0x10 + 4..`), `sqrt(d.z*d.z + (d.x*d.x + d.y*d.y))` in
/// `f0`.
///
/// Leaves `f10`, `f18`, `f8` = the components of `d`, `f16`, `f4`, `f10` =
/// their squares, `f6` = the partial sum.
///
/// Domain: canonical pointers to 12 bytes; no NaN components, differences
/// or partial sum.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80015470(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    let f = &mut ctx.fpr;
    f[4].set_u32l(lw(m, g[A1], 0) as u32);
    f[6].set_u32l(lw(m, g[A0], 0) as u32);
    g[SP] = addu(g[SP], (-0x10i64) as u64);
    f[8].set_fl(f[4].fl() - f[6].fl());
    sw(m, g[SP], 4, u64::from(f[8].u32l()));
    f[16].set_u32l(lw(m, g[A0], 4) as u32);
    f[10].set_u32l(lw(m, g[A1], 4) as u32);
    f[18].set_fl(f[10].fl() - f[16].fl());
    f[10].set_u32l(lw(m, g[SP], 4) as u32);
    sw(m, g[SP], 8, u64::from(f[18].u32l()));
    f[6].set_u32l(lw(m, g[A0], 8) as u32);
    f[4].set_u32l(lw(m, g[A1], 8) as u32);
    f[16].set_fl(f[10].fl() * f[10].fl());
    f[18].set_u32l(lw(m, g[SP], 8) as u32);
    f[8].set_fl(f[4].fl() - f[6].fl());
    f[4].set_fl(f[18].fl() * f[18].fl());
    sw(m, g[SP], 0xC, u64::from(f[8].u32l()));
    f[8].set_u32l(lw(m, g[SP], 0xC) as u32);
    g[SP] = addu(g[SP], 0x10);
    f[10].set_fl(f[8].fl() * f[8].fl());
    f[6].set_fl(f[16].fl() + f[4].fl());
    f[0].set_fl(f[10].fl() + f[6].fl());
    f[0].set_fl(f[0].fl().sqrt());
}

/// `func_800154D0(v)` (vec3 normalise): as [`func_800151E0`] with the
/// length [`func_800153C0`] and `K` at `0x800A87F4`; the z quotient is
/// computed after x is stored.
///
/// Leaves `f18` = the z component and `f4` its quotient on the normalising
/// path.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_800154D0(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x18i64) as u64);
    sw(m, g[SP], 0x14, g[RA]);
    sw(m, g[SP], 0x18, g[A0]);
    call(imports::func_800153C0, m, ctx);
    let g = &mut ctx.gpr;
    g[AT] = li(0x800B_0000);
    ctx.fpr[4].set_u32l(lw(m, g[AT], -0x780C) as u32);
    g[A0] = lw(m, g[SP], 0x18);
    ctx.fpr[2].set_u32l(ctx.fpr[0].u32l());
    if !(ctx.fpr[4].fl() <= ctx.fpr[0].fl()) {
        g[RA] = lw(m, g[SP], 0x14);
    } else {
        ctx.fpr[6].set_u32l(lw(m, g[A0], 0) as u32);
        ctx.fpr[10].set_u32l(lw(m, g[A0], 4) as u32);
        ctx.fpr[18].set_u32l(lw(m, g[A0], 8) as u32);
        ctx.fpr[8].set_fl(ctx.fpr[6].fl() / ctx.fpr[0].fl());
        ctx.fpr[16].set_fl(ctx.fpr[10].fl() / ctx.fpr[0].fl());
        sw(m, g[A0], 0, u64::from(ctx.fpr[8].u32l()));
        ctx.fpr[4].set_fl(ctx.fpr[18].fl() / ctx.fpr[0].fl());
        sw(m, g[A0], 4, u64::from(ctx.fpr[16].u32l()));
        sw(m, g[A0], 8, u64::from(ctx.fpr[4].u32l()));
        g[RA] = lw(m, g[SP], 0x14);
    }
    g[SP] = addu(g[SP], 0x18);
    ctx.fpr[0].set_u32l(ctx.fpr[2].u32l());
}

/// `func_80015538(out, a, b)` (vec3 cross): `out = a x b`, i.e. `(a.y*b.z
/// - b.y*a.z, a.z*b.x - b.z*a.x, a.x*b.y - b.x*a.y)` with each operand pair
/// in that order. All three are computed (into a frame at `sp - 0x10`)
/// before `out` is written, so `out` may alias `a` or `b`.
///
/// Leaves `f4` = the first component, `f6`/`f10` = the other two reloaded,
/// and `f8`, `f16`, `f18` from the last products.
///
/// Domain: canonical pointers to 12 bytes; no NaN components or products.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80015538(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    let f = &mut ctx.fpr;
    f[4].set_u32l(lw(m, g[A1], 4) as u32);
    f[6].set_u32l(lw(m, g[A2], 8) as u32);
    f[10].set_u32l(lw(m, g[A2], 4) as u32);
    f[16].set_u32l(lw(m, g[A1], 8) as u32);
    f[8].set_fl(f[4].fl() * f[6].fl());
    g[SP] = addu(g[SP], (-0x10i64) as u64);
    f[18].set_fl(f[10].fl() * f[16].fl());
    f[4].set_fl(f[8].fl() - f[18].fl());
    sw(m, g[SP], 4, u64::from(f[4].u32l()));
    f[10].set_u32l(lw(m, g[A2], 0) as u32);
    f[6].set_u32l(lw(m, g[A1], 8) as u32);
    f[18].set_u32l(lw(m, g[A1], 0) as u32);
    f[8].set_u32l(lw(m, g[A2], 8) as u32);
    f[16].set_fl(f[6].fl() * f[10].fl());
    f[6].set_fl(f[8].fl() * f[18].fl());
    f[10].set_fl(f[16].fl() - f[6].fl());
    sw(m, g[SP], 8, u64::from(f[10].u32l()));
    f[18].set_u32l(lw(m, g[A2], 4) as u32);
    f[8].set_u32l(lw(m, g[A1], 0) as u32);
    f[10].set_u32l(lw(m, g[A1], 4) as u32);
    f[6].set_u32l(lw(m, g[A2], 0) as u32);
    f[16].set_fl(f[8].fl() * f[18].fl());
    f[8].set_fl(f[6].fl() * f[10].fl());
    f[18].set_fl(f[16].fl() - f[8].fl());
    sw(m, g[SP], 0xC, u64::from(f[18].u32l()));
    sw(m, g[A0], 0, u64::from(f[4].u32l()));
    f[6].set_u32l(lw(m, g[SP], 8) as u32);
    sw(m, g[A0], 4, u64::from(f[6].u32l()));
    f[10].set_u32l(lw(m, g[SP], 0xC) as u32);
    g[SP] = addu(g[SP], 0x10);
    sw(m, g[A0], 8, u64::from(f[10].u32l()));
}

/// `func_800155C0(out, s, v)` (vec3 scale): `out = v * s`, with the float
/// `s` in `a1`, component by component (so `out` may alias `v`).
///
/// Leaves `f12 = s`, `f4`/`f8`/`f16` = `v`'s components, `f6`/`f10`/`f18`
/// = the products.
///
/// Domain: canonical pointers to 12 bytes; `s` and the components not NaN.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_800155C0(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    let f = &mut ctx.fpr;
    f[12].set_u32l(g[A1] as u32);
    f[4].set_u32l(lw(m, g[A2], 0) as u32);
    f[6].set_fl(f[4].fl() * f[12].fl());
    sw(m, g[A0], 0, u64::from(f[6].u32l()));
    f[8].set_u32l(lw(m, g[A2], 4) as u32);
    f[10].set_fl(f[8].fl() * f[12].fl());
    sw(m, g[A0], 4, u64::from(f[10].u32l()));
    f[16].set_u32l(lw(m, g[A2], 8) as u32);
    f[18].set_fl(f[16].fl() * f[12].fl());
    sw(m, g[A0], 8, u64::from(f[18].u32l()));
}

/// `func_800155EC(out, p, s, q)` (vec3 multiply-add): `out = q * s + p`
/// with the float `s` in `a2`, component by component (`(q.x * s) + p.x`,
/// not fused), each stored before the next is loaded.
///
/// Leaves `f12 = s`, and `f4`..`f18` from the three components.
///
/// Domain: canonical pointers to 12 bytes; `s`, the components and the
/// products not NaN.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_800155EC(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    let f = &mut ctx.fpr;
    f[12].set_u32l(g[A2] as u32);
    f[4].set_u32l(lw(m, g[A3], 0) as u32);
    f[8].set_u32l(lw(m, g[A1], 0) as u32);
    f[6].set_fl(f[4].fl() * f[12].fl());
    f[10].set_fl(f[6].fl() + f[8].fl());
    sw(m, g[A0], 0, u64::from(f[10].u32l()));
    f[16].set_u32l(lw(m, g[A3], 4) as u32);
    f[4].set_u32l(lw(m, g[A1], 4) as u32);
    f[18].set_fl(f[16].fl() * f[12].fl());
    f[6].set_fl(f[18].fl() + f[4].fl());
    sw(m, g[A0], 4, u64::from(f[6].u32l()));
    f[8].set_u32l(lw(m, g[A3], 8) as u32);
    f[16].set_u32l(lw(m, g[A1], 8) as u32);
    f[10].set_fl(f[8].fl() * f[12].fl());
    f[18].set_fl(f[10].fl() + f[16].fl());
    sw(m, g[A0], 8, u64::from(f[18].u32l()));
}

/// `func_80015630(out, u, q, t, p)` (vec3 linear combination): `out = p *
/// t + q * u`, with the floats `u` in `a1` and `t` in `a3`, and `p` the
/// fifth argument (stack, `sp + 0x10`, loaded into `a1`); component by
/// component, products in that order, each stored before the next is
/// loaded.
///
/// Leaves `a1 = p`, `f14 = u`, `f12 = t`, and `f4`..`f18` from the three
/// components.
///
/// Domain: canonical pointers to 12 bytes; `t`, `u`, the components and the
/// products not NaN.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80015630(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    let f = &mut ctx.fpr;
    f[14].set_u32l(g[A1] as u32);
    g[A1] = lw(m, g[SP], 0x10);
    f[12].set_u32l(g[A3] as u32);
    f[8].set_u32l(lw(m, g[A2], 0) as u32);
    f[4].set_u32l(lw(m, g[A1], 0) as u32);
    f[6].set_fl(f[4].fl() * f[12].fl());
    f[10].set_fl(f[8].fl() * f[14].fl());
    f[16].set_fl(f[6].fl() + f[10].fl());
    sw(m, g[A0], 0, u64::from(f[16].u32l()));
    f[18].set_u32l(lw(m, g[A1], 4) as u32);
    f[8].set_u32l(lw(m, g[A2], 4) as u32);
    f[4].set_fl(f[18].fl() * f[12].fl());
    f[6].set_fl(f[8].fl() * f[14].fl());
    f[10].set_fl(f[4].fl() + f[6].fl());
    sw(m, g[A0], 4, u64::from(f[10].u32l()));
    f[16].set_u32l(lw(m, g[A1], 8) as u32);
    f[8].set_u32l(lw(m, g[A2], 8) as u32);
    f[18].set_fl(f[16].fl() * f[12].fl());
    f[4].set_fl(f[8].fl() * f[14].fl());
    f[6].set_fl(f[18].fl() + f[4].fl());
    sw(m, g[A0], 8, u64::from(f[6].u32l()));
}

/// `func_80015694(m, k, v)`: row `k` of a matrix of 16-byte rows gets the
/// float triple `v`: `m + 16k` (32-bit address arithmetic, unbounded) =
/// `v`, word by word. Returns the row's address.
///
/// Leaves `t6 = 16k`, `f4`, `f6`, `f8` = the words.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80015694(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    let f = &mut ctx.fpr;
    f[4].set_u32l(lw(m, g[A2], 0) as u32);
    g[T6] = sll(g[A1], 4);
    g[V0] = addu(g[A0], g[T6]);
    sw(m, g[V0], 0, u64::from(f[4].u32l()));
    f[6].set_u32l(lw(m, g[A2], 4) as u32);
    sw(m, g[V0], 4, u64::from(f[6].u32l()));
    f[8].set_u32l(lw(m, g[A2], 8) as u32);
    sw(m, g[V0], 8, u64::from(f[8].u32l()));
}

/// `func_800156B8(m, k, out)`: the reverse of [`func_80015694`]: `out` =
/// the float triple at row `k` (`m + 16k`), word by word. Returns the row's
/// address.
///
/// Leaves `t6 = 16k`, `f4`, `f6`, `f8` = the words.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_800156B8(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    let f = &mut ctx.fpr;
    g[T6] = sll(g[A1], 4);
    g[V0] = addu(g[A0], g[T6]);
    f[4].set_u32l(lw(m, g[V0], 0) as u32);
    sw(m, g[A2], 0, u64::from(f[4].u32l()));
    f[6].set_u32l(lw(m, g[V0], 4) as u32);
    sw(m, g[A2], 4, u64::from(f[6].u32l()));
    f[8].set_u32l(lw(m, g[V0], 8) as u32);
    sw(m, g[A2], 8, u64::from(f[8].u32l()));
}

/// `func_800156DC(out, m)` (4x4 matrix copy): copy the 16 words, a row per
/// iteration, each word loaded just before its store (so overlapping
/// copies propagate).
///
/// Leaves `v0 = a0 = 4`, `v1 = out + 64`, `a2 = m + 64`, `f4`..`f10` = the
/// last row.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_800156DC(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    let f = &mut ctx.fpr;
    g[V1] = g[A0];
    g[A0] = 4;
    g[V0] = 0;
    g[A2] = g[A1];
    loop {
        // L_800156EC
        f[4].set_u32l(lw(m, g[A2], 0) as u32);
        g[V0] = addu(g[V0], 1);
        g[V1] = addu(g[V1], 0x10);
        sw(m, g[V1], -0x10, u64::from(f[4].u32l()));
        f[6].set_u32l(lw(m, g[A2], 4) as u32);
        g[A2] = addu(g[A2], 0x10);
        sw(m, g[V1], -0xC, u64::from(f[6].u32l()));
        f[8].set_u32l(lw(m, g[A2], -8) as u32);
        sw(m, g[V1], -8, u64::from(f[8].u32l()));
        f[10].set_u32l(lw(m, g[A2], -4) as u32);
        sw(m, g[V1], -4, u64::from(f[10].u32l()));
        if g[V0] == g[A0] {
            break;
        }
    }
}

/// `func_80015724(out, a, b)` (4x4 matrix product, row-major): `out = a *
/// b`, `out[i][j] = a[i][3] * b[3][j] + ((b[0][j] * a[i][0] + b[1][j] *
/// a[i][1]) + b[2][j] * a[i][2])` (sums in that order, nothing fused).
/// Both inputs are first copied to a 0x80-byte frame (`a` at `sp - 0x40`,
/// `b` at `sp - 0x80`) and the product is computed from the copies, so
/// `out` may alias either input. The compiler starts entry `[0][0]` inside
/// the copy of `b` and rotates its registers entry by entry; the port keeps
/// its instruction order (straight-line, like the C).
///
/// Leaves the frame holding the copies and `f4`..`f18` from the last
/// entries.
///
/// Domain: canonical pointers to 64 bytes; the entries, products and
/// partial sums not NaN (the entries of `out` may be).
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80015724(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    let f = &mut ctx.fpr;
    f[4].set_u32l(lw(m, g[A1], 0) as u32);
    g[SP] = addu(g[SP], (-0x80i64) as u64);
    sw(m, g[SP], 0x40, u64::from(f[4].u32l()));
    f[6].set_u32l(lw(m, g[A1], 4) as u32);
    sw(m, g[SP], 0x44, u64::from(f[6].u32l()));
    f[8].set_u32l(lw(m, g[A1], 8) as u32);
    sw(m, g[SP], 0x48, u64::from(f[8].u32l()));
    f[10].set_u32l(lw(m, g[A1], 0xC) as u32);
    sw(m, g[SP], 0x4C, u64::from(f[10].u32l()));
    f[16].set_u32l(lw(m, g[A1], 0x10) as u32);
    sw(m, g[SP], 0x50, u64::from(f[16].u32l()));
    f[18].set_u32l(lw(m, g[A1], 0x14) as u32);
    sw(m, g[SP], 0x54, u64::from(f[18].u32l()));
    f[4].set_u32l(lw(m, g[A1], 0x18) as u32);
    sw(m, g[SP], 0x58, u64::from(f[4].u32l()));
    f[6].set_u32l(lw(m, g[A1], 0x1C) as u32);
    sw(m, g[SP], 0x5C, u64::from(f[6].u32l()));
    f[8].set_u32l(lw(m, g[A1], 0x20) as u32);
    sw(m, g[SP], 0x60, u64::from(f[8].u32l()));
    f[10].set_u32l(lw(m, g[A1], 0x24) as u32);
    sw(m, g[SP], 0x64, u64::from(f[10].u32l()));
    f[16].set_u32l(lw(m, g[A1], 0x28) as u32);
    sw(m, g[SP], 0x68, u64::from(f[16].u32l()));
    f[18].set_u32l(lw(m, g[A1], 0x2C) as u32);
    sw(m, g[SP], 0x6C, u64::from(f[18].u32l()));
    f[4].set_u32l(lw(m, g[A1], 0x30) as u32);
    sw(m, g[SP], 0x70, u64::from(f[4].u32l()));
    f[6].set_u32l(lw(m, g[A1], 0x34) as u32);
    sw(m, g[SP], 0x74, u64::from(f[6].u32l()));
    f[8].set_u32l(lw(m, g[A1], 0x38) as u32);
    sw(m, g[SP], 0x78, u64::from(f[8].u32l()));
    f[10].set_u32l(lw(m, g[A1], 0x3C) as u32);
    sw(m, g[SP], 0x7C, u64::from(f[10].u32l()));
    f[16].set_u32l(lw(m, g[A2], 0) as u32);
    sw(m, g[SP], 0, u64::from(f[16].u32l()));
    f[18].set_u32l(lw(m, g[A2], 4) as u32);
    sw(m, g[SP], 4, u64::from(f[18].u32l()));
    f[4].set_u32l(lw(m, g[A2], 8) as u32);
    sw(m, g[SP], 8, u64::from(f[4].u32l()));
    f[6].set_u32l(lw(m, g[A2], 0xC) as u32);
    sw(m, g[SP], 0xC, u64::from(f[6].u32l()));
    f[8].set_u32l(lw(m, g[A2], 0x10) as u32);
    sw(m, g[SP], 0x10, u64::from(f[8].u32l()));
    f[10].set_u32l(lw(m, g[A2], 0x14) as u32);
    sw(m, g[SP], 0x14, u64::from(f[10].u32l()));
    f[16].set_u32l(lw(m, g[A2], 0x18) as u32);
    sw(m, g[SP], 0x18, u64::from(f[16].u32l()));
    f[18].set_u32l(lw(m, g[A2], 0x1C) as u32);
    sw(m, g[SP], 0x1C, u64::from(f[18].u32l()));
    f[4].set_u32l(lw(m, g[A2], 0x20) as u32);
    sw(m, g[SP], 0x20, u64::from(f[4].u32l()));
    f[6].set_u32l(lw(m, g[A2], 0x24) as u32);
    sw(m, g[SP], 0x24, u64::from(f[6].u32l()));
    f[8].set_u32l(lw(m, g[A2], 0x28) as u32);
    sw(m, g[SP], 0x28, u64::from(f[8].u32l()));
    f[10].set_u32l(lw(m, g[A2], 0x2C) as u32);
    f[8].set_u32l(lw(m, g[SP], 0) as u32);
    sw(m, g[SP], 0x2C, u64::from(f[10].u32l()));
    f[16].set_u32l(lw(m, g[A2], 0x30) as u32);
    f[10].set_u32l(lw(m, g[SP], 0x40) as u32);
    sw(m, g[SP], 0x30, u64::from(f[16].u32l()));
    f[18].set_u32l(lw(m, g[A2], 0x34) as u32);
    f[16].set_fl(f[8].fl() * f[10].fl());
    f[10].set_u32l(lw(m, g[SP], 0x20) as u32);
    sw(m, g[SP], 0x34, u64::from(f[18].u32l()));
    f[4].set_u32l(lw(m, g[A2], 0x38) as u32);
    f[18].set_u32l(lw(m, g[SP], 0x10) as u32);
    sw(m, g[SP], 0x38, u64::from(f[4].u32l()));
    f[6].set_u32l(lw(m, g[A2], 0x3C) as u32);
    f[4].set_u32l(lw(m, g[SP], 0x44) as u32);
    sw(m, g[SP], 0x3C, u64::from(f[6].u32l()));
    f[6].set_fl(f[18].fl() * f[4].fl());
    f[18].set_u32l(lw(m, g[SP], 0x48) as u32);
    f[4].set_fl(f[10].fl() * f[18].fl());
    f[10].set_u32l(lw(m, g[SP], 0x30) as u32);
    f[8].set_fl(f[16].fl() + f[6].fl());
    f[6].set_u32l(lw(m, g[SP], 0x4C) as u32);
    f[18].set_fl(f[6].fl() * f[10].fl());
    f[16].set_fl(f[8].fl() + f[4].fl());
    f[8].set_fl(f[18].fl() + f[16].fl());
    sw(m, g[A0], 0, u64::from(f[8].u32l()));
    f[4].set_u32l(lw(m, g[SP], 4) as u32);
    f[6].set_u32l(lw(m, g[SP], 0x40) as u32);
    f[18].set_u32l(lw(m, g[SP], 0x14) as u32);
    f[16].set_u32l(lw(m, g[SP], 0x44) as u32);
    f[10].set_fl(f[4].fl() * f[6].fl());
    f[6].set_u32l(lw(m, g[SP], 0x24) as u32);
    f[8].set_fl(f[18].fl() * f[16].fl());
    f[18].set_u32l(lw(m, g[SP], 0x48) as u32);
    f[16].set_fl(f[6].fl() * f[18].fl());
    f[6].set_u32l(lw(m, g[SP], 0x34) as u32);
    f[4].set_fl(f[10].fl() + f[8].fl());
    f[8].set_u32l(lw(m, g[SP], 0x4C) as u32);
    f[18].set_fl(f[8].fl() * f[6].fl());
    f[10].set_fl(f[4].fl() + f[16].fl());
    f[4].set_fl(f[18].fl() + f[10].fl());
    sw(m, g[A0], 4, u64::from(f[4].u32l()));
    f[16].set_u32l(lw(m, g[SP], 8) as u32);
    f[8].set_u32l(lw(m, g[SP], 0x40) as u32);
    f[18].set_u32l(lw(m, g[SP], 0x18) as u32);
    f[10].set_u32l(lw(m, g[SP], 0x44) as u32);
    f[6].set_fl(f[16].fl() * f[8].fl());
    f[8].set_u32l(lw(m, g[SP], 0x28) as u32);
    f[4].set_fl(f[18].fl() * f[10].fl());
    f[18].set_u32l(lw(m, g[SP], 0x48) as u32);
    f[10].set_fl(f[8].fl() * f[18].fl());
    f[8].set_u32l(lw(m, g[SP], 0x38) as u32);
    f[16].set_fl(f[6].fl() + f[4].fl());
    f[4].set_u32l(lw(m, g[SP], 0x4C) as u32);
    f[18].set_fl(f[4].fl() * f[8].fl());
    f[6].set_fl(f[16].fl() + f[10].fl());
    f[16].set_fl(f[18].fl() + f[6].fl());
    sw(m, g[A0], 8, u64::from(f[16].u32l()));
    f[10].set_u32l(lw(m, g[SP], 0xC) as u32);
    f[4].set_u32l(lw(m, g[SP], 0x40) as u32);
    f[18].set_u32l(lw(m, g[SP], 0x1C) as u32);
    f[6].set_u32l(lw(m, g[SP], 0x44) as u32);
    f[8].set_fl(f[10].fl() * f[4].fl());
    f[4].set_u32l(lw(m, g[SP], 0x2C) as u32);
    f[16].set_fl(f[18].fl() * f[6].fl());
    f[18].set_u32l(lw(m, g[SP], 0x48) as u32);
    f[6].set_fl(f[4].fl() * f[18].fl());
    f[4].set_u32l(lw(m, g[SP], 0x3C) as u32);
    f[10].set_fl(f[8].fl() + f[16].fl());
    f[16].set_u32l(lw(m, g[SP], 0x4C) as u32);
    f[18].set_fl(f[16].fl() * f[4].fl());
    f[8].set_fl(f[10].fl() + f[6].fl());
    f[10].set_fl(f[18].fl() + f[8].fl());
    sw(m, g[A0], 0xC, u64::from(f[10].u32l()));
    f[6].set_u32l(lw(m, g[SP], 0) as u32);
    f[16].set_u32l(lw(m, g[SP], 0x50) as u32);
    f[18].set_u32l(lw(m, g[SP], 0x10) as u32);
    f[8].set_u32l(lw(m, g[SP], 0x54) as u32);
    f[4].set_fl(f[6].fl() * f[16].fl());
    f[16].set_u32l(lw(m, g[SP], 0x20) as u32);
    f[10].set_fl(f[18].fl() * f[8].fl());
    f[18].set_u32l(lw(m, g[SP], 0x58) as u32);
    f[8].set_fl(f[16].fl() * f[18].fl());
    f[16].set_u32l(lw(m, g[SP], 0x30) as u32);
    f[6].set_fl(f[4].fl() + f[10].fl());
    f[10].set_u32l(lw(m, g[SP], 0x5C) as u32);
    f[18].set_fl(f[10].fl() * f[16].fl());
    f[4].set_fl(f[6].fl() + f[8].fl());
    f[6].set_fl(f[18].fl() + f[4].fl());
    sw(m, g[A0], 0x10, u64::from(f[6].u32l()));
    f[8].set_u32l(lw(m, g[SP], 4) as u32);
    f[10].set_u32l(lw(m, g[SP], 0x50) as u32);
    f[18].set_u32l(lw(m, g[SP], 0x14) as u32);
    f[4].set_u32l(lw(m, g[SP], 0x54) as u32);
    f[16].set_fl(f[8].fl() * f[10].fl());
    f[10].set_u32l(lw(m, g[SP], 0x24) as u32);
    f[6].set_fl(f[18].fl() * f[4].fl());
    f[18].set_u32l(lw(m, g[SP], 0x58) as u32);
    f[4].set_fl(f[10].fl() * f[18].fl());
    f[10].set_u32l(lw(m, g[SP], 0x34) as u32);
    f[8].set_fl(f[16].fl() + f[6].fl());
    f[6].set_u32l(lw(m, g[SP], 0x5C) as u32);
    f[18].set_fl(f[6].fl() * f[10].fl());
    f[16].set_fl(f[8].fl() + f[4].fl());
    f[8].set_fl(f[18].fl() + f[16].fl());
    sw(m, g[A0], 0x14, u64::from(f[8].u32l()));
    f[4].set_u32l(lw(m, g[SP], 8) as u32);
    f[6].set_u32l(lw(m, g[SP], 0x50) as u32);
    f[18].set_u32l(lw(m, g[SP], 0x18) as u32);
    f[16].set_u32l(lw(m, g[SP], 0x54) as u32);
    f[10].set_fl(f[4].fl() * f[6].fl());
    f[6].set_u32l(lw(m, g[SP], 0x28) as u32);
    f[8].set_fl(f[18].fl() * f[16].fl());
    f[18].set_u32l(lw(m, g[SP], 0x58) as u32);
    f[16].set_fl(f[6].fl() * f[18].fl());
    f[6].set_u32l(lw(m, g[SP], 0x38) as u32);
    f[4].set_fl(f[10].fl() + f[8].fl());
    f[8].set_u32l(lw(m, g[SP], 0x5C) as u32);
    f[18].set_fl(f[8].fl() * f[6].fl());
    f[10].set_fl(f[4].fl() + f[16].fl());
    f[4].set_fl(f[18].fl() + f[10].fl());
    sw(m, g[A0], 0x18, u64::from(f[4].u32l()));
    f[16].set_u32l(lw(m, g[SP], 0xC) as u32);
    f[8].set_u32l(lw(m, g[SP], 0x50) as u32);
    f[18].set_u32l(lw(m, g[SP], 0x1C) as u32);
    f[10].set_u32l(lw(m, g[SP], 0x54) as u32);
    f[6].set_fl(f[16].fl() * f[8].fl());
    f[8].set_u32l(lw(m, g[SP], 0x2C) as u32);
    f[4].set_fl(f[18].fl() * f[10].fl());
    f[18].set_u32l(lw(m, g[SP], 0x58) as u32);
    f[10].set_fl(f[8].fl() * f[18].fl());
    f[8].set_u32l(lw(m, g[SP], 0x3C) as u32);
    f[16].set_fl(f[6].fl() + f[4].fl());
    f[4].set_u32l(lw(m, g[SP], 0x5C) as u32);
    f[18].set_fl(f[4].fl() * f[8].fl());
    f[6].set_fl(f[16].fl() + f[10].fl());
    f[16].set_fl(f[18].fl() + f[6].fl());
    sw(m, g[A0], 0x1C, u64::from(f[16].u32l()));
    f[10].set_u32l(lw(m, g[SP], 0) as u32);
    f[4].set_u32l(lw(m, g[SP], 0x60) as u32);
    f[18].set_u32l(lw(m, g[SP], 0x10) as u32);
    f[6].set_u32l(lw(m, g[SP], 0x64) as u32);
    f[8].set_fl(f[10].fl() * f[4].fl());
    f[4].set_u32l(lw(m, g[SP], 0x20) as u32);
    f[16].set_fl(f[18].fl() * f[6].fl());
    f[18].set_u32l(lw(m, g[SP], 0x68) as u32);
    f[6].set_fl(f[4].fl() * f[18].fl());
    f[4].set_u32l(lw(m, g[SP], 0x30) as u32);
    f[10].set_fl(f[8].fl() + f[16].fl());
    f[16].set_u32l(lw(m, g[SP], 0x6C) as u32);
    f[18].set_fl(f[16].fl() * f[4].fl());
    f[8].set_fl(f[10].fl() + f[6].fl());
    f[10].set_fl(f[18].fl() + f[8].fl());
    sw(m, g[A0], 0x20, u64::from(f[10].u32l()));
    f[6].set_u32l(lw(m, g[SP], 4) as u32);
    f[16].set_u32l(lw(m, g[SP], 0x60) as u32);
    f[18].set_u32l(lw(m, g[SP], 0x14) as u32);
    f[8].set_u32l(lw(m, g[SP], 0x64) as u32);
    f[4].set_fl(f[6].fl() * f[16].fl());
    f[16].set_u32l(lw(m, g[SP], 0x24) as u32);
    f[10].set_fl(f[18].fl() * f[8].fl());
    f[18].set_u32l(lw(m, g[SP], 0x68) as u32);
    f[8].set_fl(f[16].fl() * f[18].fl());
    f[16].set_u32l(lw(m, g[SP], 0x34) as u32);
    f[6].set_fl(f[4].fl() + f[10].fl());
    f[10].set_u32l(lw(m, g[SP], 0x6C) as u32);
    f[18].set_fl(f[10].fl() * f[16].fl());
    f[4].set_fl(f[6].fl() + f[8].fl());
    f[6].set_fl(f[18].fl() + f[4].fl());
    sw(m, g[A0], 0x24, u64::from(f[6].u32l()));
    f[10].set_u32l(lw(m, g[SP], 0x60) as u32);
    f[8].set_u32l(lw(m, g[SP], 8) as u32);
    f[4].set_u32l(lw(m, g[SP], 0x64) as u32);
    f[18].set_u32l(lw(m, g[SP], 0x18) as u32);
    f[16].set_fl(f[8].fl() * f[10].fl());
    f[10].set_u32l(lw(m, g[SP], 0x28) as u32);
    f[6].set_fl(f[18].fl() * f[4].fl());
    f[18].set_u32l(lw(m, g[SP], 0x68) as u32);
    f[4].set_fl(f[10].fl() * f[18].fl());
    f[10].set_u32l(lw(m, g[SP], 0x38) as u32);
    f[8].set_fl(f[16].fl() + f[6].fl());
    f[6].set_u32l(lw(m, g[SP], 0x6C) as u32);
    f[18].set_fl(f[6].fl() * f[10].fl());
    f[16].set_fl(f[8].fl() + f[4].fl());
    f[8].set_fl(f[18].fl() + f[16].fl());
    sw(m, g[A0], 0x28, u64::from(f[8].u32l()));
    f[6].set_u32l(lw(m, g[SP], 0x60) as u32);
    f[4].set_u32l(lw(m, g[SP], 0xC) as u32);
    f[16].set_u32l(lw(m, g[SP], 0x64) as u32);
    f[18].set_u32l(lw(m, g[SP], 0x1C) as u32);
    f[10].set_fl(f[4].fl() * f[6].fl());
    f[6].set_u32l(lw(m, g[SP], 0x2C) as u32);
    f[8].set_fl(f[18].fl() * f[16].fl());
    f[18].set_u32l(lw(m, g[SP], 0x68) as u32);
    f[16].set_fl(f[6].fl() * f[18].fl());
    f[6].set_u32l(lw(m, g[SP], 0x3C) as u32);
    f[4].set_fl(f[10].fl() + f[8].fl());
    f[8].set_u32l(lw(m, g[SP], 0x6C) as u32);
    f[18].set_fl(f[8].fl() * f[6].fl());
    f[10].set_fl(f[4].fl() + f[16].fl());
    f[4].set_fl(f[18].fl() + f[10].fl());
    sw(m, g[A0], 0x2C, u64::from(f[4].u32l()));
    f[8].set_u32l(lw(m, g[SP], 0x70) as u32);
    f[16].set_u32l(lw(m, g[SP], 0) as u32);
    f[10].set_u32l(lw(m, g[SP], 0x74) as u32);
    f[18].set_u32l(lw(m, g[SP], 0x10) as u32);
    f[6].set_fl(f[16].fl() * f[8].fl());
    f[8].set_u32l(lw(m, g[SP], 0x20) as u32);
    f[4].set_fl(f[18].fl() * f[10].fl());
    f[18].set_u32l(lw(m, g[SP], 0x78) as u32);
    f[10].set_fl(f[8].fl() * f[18].fl());
    f[8].set_u32l(lw(m, g[SP], 0x30) as u32);
    f[16].set_fl(f[6].fl() + f[4].fl());
    f[4].set_u32l(lw(m, g[SP], 0x7C) as u32);
    f[18].set_fl(f[4].fl() * f[8].fl());
    f[6].set_fl(f[16].fl() + f[10].fl());
    f[16].set_fl(f[18].fl() + f[6].fl());
    sw(m, g[A0], 0x30, u64::from(f[16].u32l()));
    f[4].set_u32l(lw(m, g[SP], 0x70) as u32);
    f[10].set_u32l(lw(m, g[SP], 4) as u32);
    f[6].set_u32l(lw(m, g[SP], 0x74) as u32);
    f[18].set_u32l(lw(m, g[SP], 0x14) as u32);
    f[8].set_fl(f[10].fl() * f[4].fl());
    f[4].set_u32l(lw(m, g[SP], 0x24) as u32);
    f[16].set_fl(f[18].fl() * f[6].fl());
    f[18].set_u32l(lw(m, g[SP], 0x78) as u32);
    f[10].set_fl(f[8].fl() + f[16].fl());
    f[6].set_fl(f[4].fl() * f[18].fl());
    f[4].set_u32l(lw(m, g[SP], 0x34) as u32);
    f[16].set_u32l(lw(m, g[SP], 0x7C) as u32);
    f[18].set_fl(f[16].fl() * f[4].fl());
    f[8].set_fl(f[10].fl() + f[6].fl());
    f[10].set_fl(f[18].fl() + f[8].fl());
    sw(m, g[A0], 0x34, u64::from(f[10].u32l()));
    f[16].set_u32l(lw(m, g[SP], 0x70) as u32);
    f[6].set_u32l(lw(m, g[SP], 8) as u32);
    f[8].set_u32l(lw(m, g[SP], 0x74) as u32);
    f[18].set_u32l(lw(m, g[SP], 0x18) as u32);
    f[4].set_fl(f[6].fl() * f[16].fl());
    f[16].set_u32l(lw(m, g[SP], 0x28) as u32);
    f[10].set_fl(f[18].fl() * f[8].fl());
    f[18].set_u32l(lw(m, g[SP], 0x78) as u32);
    f[8].set_fl(f[16].fl() * f[18].fl());
    f[16].set_u32l(lw(m, g[SP], 0x38) as u32);
    f[6].set_fl(f[4].fl() + f[10].fl());
    f[10].set_u32l(lw(m, g[SP], 0x7C) as u32);
    f[18].set_fl(f[10].fl() * f[16].fl());
    f[4].set_fl(f[6].fl() + f[8].fl());
    f[6].set_fl(f[18].fl() + f[4].fl());
    sw(m, g[A0], 0x38, u64::from(f[6].u32l()));
    f[10].set_u32l(lw(m, g[SP], 0x70) as u32);
    f[8].set_u32l(lw(m, g[SP], 0xC) as u32);
    f[4].set_u32l(lw(m, g[SP], 0x74) as u32);
    f[18].set_u32l(lw(m, g[SP], 0x1C) as u32);
    f[16].set_fl(f[8].fl() * f[10].fl());
    f[10].set_u32l(lw(m, g[SP], 0x2C) as u32);
    f[6].set_fl(f[18].fl() * f[4].fl());
    f[18].set_u32l(lw(m, g[SP], 0x78) as u32);
    f[4].set_fl(f[10].fl() * f[18].fl());
    f[10].set_u32l(lw(m, g[SP], 0x3C) as u32);
    f[8].set_fl(f[16].fl() + f[6].fl());
    f[6].set_u32l(lw(m, g[SP], 0x7C) as u32);
    g[SP] = addu(g[SP], 0x80);
    f[18].set_fl(f[6].fl() * f[10].fl());
    f[16].set_fl(f[8].fl() + f[4].fl());
    f[8].set_fl(f[18].fl() + f[16].fl());
    sw(m, g[A0], 0x3C, u64::from(f[8].u32l()));
}

/// `func_80015C30(m, n)` (4x4 matrix product in place): `m = n * m`,
/// `m[i][j] = n[i][3] * m0[3][j] + ((m0[0][j] * n[i][0] + m0[1][j] *
/// n[i][1]) + m0[2][j] * n[i][2])` with `m0` = `m`'s copy in a 0x40-byte
/// frame (`sp - 0x40`, made first). `n` is read in place, so it must not
/// be `m`: it would see the rows already written. Straight-line, in the
/// C's order.
///
/// Leaves the frame holding the copy and `f4`..`f18` from the last
/// entries.
///
/// Domain: canonical pointers to 64 bytes, not overlapping; the entries,
/// products and partial sums not NaN.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80015C30(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    let f = &mut ctx.fpr;
    f[4].set_u32l(lw(m, g[A0], 0) as u32);
    g[SP] = addu(g[SP], (-0x40i64) as u64);
    sw(m, g[SP], 0, u64::from(f[4].u32l()));
    f[6].set_u32l(lw(m, g[A0], 4) as u32);
    sw(m, g[SP], 4, u64::from(f[6].u32l()));
    f[8].set_u32l(lw(m, g[A0], 8) as u32);
    sw(m, g[SP], 8, u64::from(f[8].u32l()));
    f[10].set_u32l(lw(m, g[A0], 0xC) as u32);
    sw(m, g[SP], 0xC, u64::from(f[10].u32l()));
    f[16].set_u32l(lw(m, g[A0], 0x10) as u32);
    sw(m, g[SP], 0x10, u64::from(f[16].u32l()));
    f[18].set_u32l(lw(m, g[A0], 0x14) as u32);
    sw(m, g[SP], 0x14, u64::from(f[18].u32l()));
    f[4].set_u32l(lw(m, g[A0], 0x18) as u32);
    sw(m, g[SP], 0x18, u64::from(f[4].u32l()));
    f[6].set_u32l(lw(m, g[A0], 0x1C) as u32);
    sw(m, g[SP], 0x1C, u64::from(f[6].u32l()));
    f[8].set_u32l(lw(m, g[A0], 0x20) as u32);
    sw(m, g[SP], 0x20, u64::from(f[8].u32l()));
    f[10].set_u32l(lw(m, g[A0], 0x24) as u32);
    sw(m, g[SP], 0x24, u64::from(f[10].u32l()));
    f[16].set_u32l(lw(m, g[A0], 0x28) as u32);
    sw(m, g[SP], 0x28, u64::from(f[16].u32l()));
    f[18].set_u32l(lw(m, g[A0], 0x2C) as u32);
    f[16].set_u32l(lw(m, g[SP], 0) as u32);
    sw(m, g[SP], 0x2C, u64::from(f[18].u32l()));
    f[4].set_u32l(lw(m, g[A0], 0x30) as u32);
    sw(m, g[SP], 0x30, u64::from(f[4].u32l()));
    f[6].set_u32l(lw(m, g[A0], 0x34) as u32);
    sw(m, g[SP], 0x34, u64::from(f[6].u32l()));
    f[8].set_u32l(lw(m, g[A0], 0x38) as u32);
    f[6].set_u32l(lw(m, g[SP], 0x10) as u32);
    sw(m, g[SP], 0x38, u64::from(f[8].u32l()));
    f[10].set_u32l(lw(m, g[A0], 0x3C) as u32);
    sw(m, g[SP], 0x3C, u64::from(f[10].u32l()));
    f[18].set_u32l(lw(m, g[A1], 0) as u32);
    f[8].set_u32l(lw(m, g[A1], 4) as u32);
    f[4].set_fl(f[16].fl() * f[18].fl());
    f[18].set_u32l(lw(m, g[SP], 0x20) as u32);
    f[10].set_fl(f[6].fl() * f[8].fl());
    f[6].set_u32l(lw(m, g[A1], 8) as u32);
    f[8].set_fl(f[18].fl() * f[6].fl());
    f[18].set_u32l(lw(m, g[SP], 0x30) as u32);
    f[16].set_fl(f[4].fl() + f[10].fl());
    f[10].set_u32l(lw(m, g[A1], 0xC) as u32);
    f[6].set_fl(f[10].fl() * f[18].fl());
    f[4].set_fl(f[16].fl() + f[8].fl());
    f[16].set_fl(f[6].fl() + f[4].fl());
    sw(m, g[A0], 0, u64::from(f[16].u32l()));
    f[8].set_u32l(lw(m, g[SP], 4) as u32);
    f[10].set_u32l(lw(m, g[A1], 0) as u32);
    f[6].set_u32l(lw(m, g[SP], 0x14) as u32);
    f[4].set_u32l(lw(m, g[A1], 4) as u32);
    f[18].set_fl(f[8].fl() * f[10].fl());
    f[10].set_u32l(lw(m, g[SP], 0x24) as u32);
    f[16].set_fl(f[6].fl() * f[4].fl());
    f[6].set_u32l(lw(m, g[A1], 8) as u32);
    f[4].set_fl(f[10].fl() * f[6].fl());
    f[10].set_u32l(lw(m, g[SP], 0x34) as u32);
    f[8].set_fl(f[18].fl() + f[16].fl());
    f[16].set_u32l(lw(m, g[A1], 0xC) as u32);
    f[6].set_fl(f[16].fl() * f[10].fl());
    f[18].set_fl(f[8].fl() + f[4].fl());
    f[8].set_fl(f[6].fl() + f[18].fl());
    sw(m, g[A0], 4, u64::from(f[8].u32l()));
    f[4].set_u32l(lw(m, g[SP], 8) as u32);
    f[16].set_u32l(lw(m, g[A1], 0) as u32);
    f[6].set_u32l(lw(m, g[SP], 0x18) as u32);
    f[18].set_u32l(lw(m, g[A1], 4) as u32);
    f[10].set_fl(f[4].fl() * f[16].fl());
    f[16].set_u32l(lw(m, g[SP], 0x28) as u32);
    f[8].set_fl(f[6].fl() * f[18].fl());
    f[6].set_u32l(lw(m, g[A1], 8) as u32);
    f[18].set_fl(f[16].fl() * f[6].fl());
    f[16].set_u32l(lw(m, g[SP], 0x38) as u32);
    f[4].set_fl(f[10].fl() + f[8].fl());
    f[8].set_u32l(lw(m, g[A1], 0xC) as u32);
    f[6].set_fl(f[8].fl() * f[16].fl());
    f[10].set_fl(f[4].fl() + f[18].fl());
    f[4].set_fl(f[6].fl() + f[10].fl());
    sw(m, g[A0], 8, u64::from(f[4].u32l()));
    f[18].set_u32l(lw(m, g[SP], 0xC) as u32);
    f[8].set_u32l(lw(m, g[A1], 0) as u32);
    f[6].set_u32l(lw(m, g[SP], 0x1C) as u32);
    f[10].set_u32l(lw(m, g[A1], 4) as u32);
    f[16].set_fl(f[18].fl() * f[8].fl());
    f[8].set_u32l(lw(m, g[SP], 0x2C) as u32);
    f[4].set_fl(f[6].fl() * f[10].fl());
    f[6].set_u32l(lw(m, g[A1], 8) as u32);
    f[10].set_fl(f[8].fl() * f[6].fl());
    f[8].set_u32l(lw(m, g[SP], 0x3C) as u32);
    f[18].set_fl(f[16].fl() + f[4].fl());
    f[4].set_u32l(lw(m, g[A1], 0xC) as u32);
    f[6].set_fl(f[4].fl() * f[8].fl());
    f[16].set_fl(f[18].fl() + f[10].fl());
    f[18].set_fl(f[6].fl() + f[16].fl());
    sw(m, g[A0], 0xC, u64::from(f[18].u32l()));
    f[10].set_u32l(lw(m, g[SP], 0) as u32);
    f[4].set_u32l(lw(m, g[A1], 0x10) as u32);
    f[6].set_u32l(lw(m, g[SP], 0x10) as u32);
    f[16].set_u32l(lw(m, g[A1], 0x14) as u32);
    f[8].set_fl(f[10].fl() * f[4].fl());
    f[4].set_u32l(lw(m, g[SP], 0x20) as u32);
    f[18].set_fl(f[6].fl() * f[16].fl());
    f[6].set_u32l(lw(m, g[A1], 0x18) as u32);
    f[16].set_fl(f[4].fl() * f[6].fl());
    f[4].set_u32l(lw(m, g[SP], 0x30) as u32);
    f[10].set_fl(f[8].fl() + f[18].fl());
    f[18].set_u32l(lw(m, g[A1], 0x1C) as u32);
    f[6].set_fl(f[18].fl() * f[4].fl());
    f[8].set_fl(f[10].fl() + f[16].fl());
    f[10].set_fl(f[6].fl() + f[8].fl());
    sw(m, g[A0], 0x10, u64::from(f[10].u32l()));
    f[16].set_u32l(lw(m, g[SP], 4) as u32);
    f[18].set_u32l(lw(m, g[A1], 0x10) as u32);
    f[6].set_u32l(lw(m, g[SP], 0x14) as u32);
    f[8].set_u32l(lw(m, g[A1], 0x14) as u32);
    f[4].set_fl(f[16].fl() * f[18].fl());
    f[18].set_u32l(lw(m, g[SP], 0x24) as u32);
    f[10].set_fl(f[6].fl() * f[8].fl());
    f[6].set_u32l(lw(m, g[A1], 0x18) as u32);
    f[8].set_fl(f[18].fl() * f[6].fl());
    f[18].set_u32l(lw(m, g[SP], 0x34) as u32);
    f[16].set_fl(f[4].fl() + f[10].fl());
    f[10].set_u32l(lw(m, g[A1], 0x1C) as u32);
    f[6].set_fl(f[10].fl() * f[18].fl());
    f[4].set_fl(f[16].fl() + f[8].fl());
    f[16].set_fl(f[6].fl() + f[4].fl());
    sw(m, g[A0], 0x14, u64::from(f[16].u32l()));
    f[8].set_u32l(lw(m, g[SP], 8) as u32);
    f[10].set_u32l(lw(m, g[A1], 0x10) as u32);
    f[6].set_u32l(lw(m, g[SP], 0x18) as u32);
    f[4].set_u32l(lw(m, g[A1], 0x14) as u32);
    f[18].set_fl(f[8].fl() * f[10].fl());
    f[10].set_u32l(lw(m, g[SP], 0x28) as u32);
    f[16].set_fl(f[6].fl() * f[4].fl());
    f[6].set_u32l(lw(m, g[A1], 0x18) as u32);
    f[4].set_fl(f[10].fl() * f[6].fl());
    f[10].set_u32l(lw(m, g[SP], 0x38) as u32);
    f[8].set_fl(f[18].fl() + f[16].fl());
    f[16].set_u32l(lw(m, g[A1], 0x1C) as u32);
    f[6].set_fl(f[16].fl() * f[10].fl());
    f[18].set_fl(f[8].fl() + f[4].fl());
    f[8].set_fl(f[6].fl() + f[18].fl());
    sw(m, g[A0], 0x18, u64::from(f[8].u32l()));
    f[4].set_u32l(lw(m, g[SP], 0xC) as u32);
    f[16].set_u32l(lw(m, g[A1], 0x10) as u32);
    f[6].set_u32l(lw(m, g[SP], 0x1C) as u32);
    f[18].set_u32l(lw(m, g[A1], 0x14) as u32);
    f[10].set_fl(f[4].fl() * f[16].fl());
    f[16].set_u32l(lw(m, g[SP], 0x2C) as u32);
    f[8].set_fl(f[6].fl() * f[18].fl());
    f[6].set_u32l(lw(m, g[A1], 0x18) as u32);
    f[18].set_fl(f[16].fl() * f[6].fl());
    f[16].set_u32l(lw(m, g[SP], 0x3C) as u32);
    f[4].set_fl(f[10].fl() + f[8].fl());
    f[8].set_u32l(lw(m, g[A1], 0x1C) as u32);
    f[6].set_fl(f[8].fl() * f[16].fl());
    f[10].set_fl(f[4].fl() + f[18].fl());
    f[4].set_fl(f[6].fl() + f[10].fl());
    sw(m, g[A0], 0x1C, u64::from(f[4].u32l()));
    f[18].set_u32l(lw(m, g[SP], 0) as u32);
    f[8].set_u32l(lw(m, g[A1], 0x20) as u32);
    f[6].set_u32l(lw(m, g[SP], 0x10) as u32);
    f[10].set_u32l(lw(m, g[A1], 0x24) as u32);
    f[16].set_fl(f[18].fl() * f[8].fl());
    f[8].set_u32l(lw(m, g[SP], 0x20) as u32);
    f[4].set_fl(f[6].fl() * f[10].fl());
    f[6].set_u32l(lw(m, g[A1], 0x28) as u32);
    f[10].set_fl(f[8].fl() * f[6].fl());
    f[8].set_u32l(lw(m, g[SP], 0x30) as u32);
    f[18].set_fl(f[16].fl() + f[4].fl());
    f[4].set_u32l(lw(m, g[A1], 0x2C) as u32);
    f[6].set_fl(f[4].fl() * f[8].fl());
    f[16].set_fl(f[18].fl() + f[10].fl());
    f[18].set_fl(f[6].fl() + f[16].fl());
    sw(m, g[A0], 0x20, u64::from(f[18].u32l()));
    f[10].set_u32l(lw(m, g[SP], 4) as u32);
    f[4].set_u32l(lw(m, g[A1], 0x20) as u32);
    f[6].set_u32l(lw(m, g[SP], 0x14) as u32);
    f[16].set_u32l(lw(m, g[A1], 0x24) as u32);
    f[8].set_fl(f[10].fl() * f[4].fl());
    f[4].set_u32l(lw(m, g[SP], 0x24) as u32);
    f[18].set_fl(f[6].fl() * f[16].fl());
    f[6].set_u32l(lw(m, g[A1], 0x28) as u32);
    f[16].set_fl(f[4].fl() * f[6].fl());
    f[4].set_u32l(lw(m, g[SP], 0x34) as u32);
    f[10].set_fl(f[8].fl() + f[18].fl());
    f[18].set_u32l(lw(m, g[A1], 0x2C) as u32);
    f[6].set_fl(f[18].fl() * f[4].fl());
    f[8].set_fl(f[10].fl() + f[16].fl());
    f[10].set_fl(f[6].fl() + f[8].fl());
    sw(m, g[A0], 0x24, u64::from(f[10].u32l()));
    f[16].set_u32l(lw(m, g[SP], 8) as u32);
    f[18].set_u32l(lw(m, g[A1], 0x20) as u32);
    f[6].set_u32l(lw(m, g[SP], 0x18) as u32);
    f[8].set_u32l(lw(m, g[A1], 0x24) as u32);
    f[4].set_fl(f[16].fl() * f[18].fl());
    f[18].set_u32l(lw(m, g[SP], 0x28) as u32);
    f[10].set_fl(f[6].fl() * f[8].fl());
    f[6].set_u32l(lw(m, g[A1], 0x28) as u32);
    f[8].set_fl(f[18].fl() * f[6].fl());
    f[18].set_u32l(lw(m, g[SP], 0x38) as u32);
    f[16].set_fl(f[4].fl() + f[10].fl());
    f[10].set_u32l(lw(m, g[A1], 0x2C) as u32);
    f[6].set_fl(f[10].fl() * f[18].fl());
    f[4].set_fl(f[16].fl() + f[8].fl());
    f[16].set_fl(f[6].fl() + f[4].fl());
    sw(m, g[A0], 0x28, u64::from(f[16].u32l()));
    f[8].set_u32l(lw(m, g[SP], 0xC) as u32);
    f[10].set_u32l(lw(m, g[A1], 0x20) as u32);
    f[6].set_u32l(lw(m, g[SP], 0x1C) as u32);
    f[4].set_u32l(lw(m, g[A1], 0x24) as u32);
    f[18].set_fl(f[8].fl() * f[10].fl());
    f[10].set_u32l(lw(m, g[SP], 0x2C) as u32);
    f[16].set_fl(f[6].fl() * f[4].fl());
    f[6].set_u32l(lw(m, g[A1], 0x28) as u32);
    f[4].set_fl(f[10].fl() * f[6].fl());
    f[10].set_u32l(lw(m, g[SP], 0x3C) as u32);
    f[8].set_fl(f[18].fl() + f[16].fl());
    f[16].set_u32l(lw(m, g[A1], 0x2C) as u32);
    f[6].set_fl(f[16].fl() * f[10].fl());
    f[18].set_fl(f[8].fl() + f[4].fl());
    f[8].set_fl(f[6].fl() + f[18].fl());
    sw(m, g[A0], 0x2C, u64::from(f[8].u32l()));
    f[16].set_u32l(lw(m, g[A1], 0x30) as u32);
    f[4].set_u32l(lw(m, g[SP], 0) as u32);
    f[18].set_u32l(lw(m, g[A1], 0x34) as u32);
    f[6].set_u32l(lw(m, g[SP], 0x10) as u32);
    f[10].set_fl(f[4].fl() * f[16].fl());
    f[16].set_u32l(lw(m, g[SP], 0x20) as u32);
    f[8].set_fl(f[6].fl() * f[18].fl());
    f[6].set_u32l(lw(m, g[A1], 0x38) as u32);
    f[18].set_fl(f[16].fl() * f[6].fl());
    f[16].set_u32l(lw(m, g[SP], 0x30) as u32);
    f[4].set_fl(f[10].fl() + f[8].fl());
    f[8].set_u32l(lw(m, g[A1], 0x3C) as u32);
    f[6].set_fl(f[8].fl() * f[16].fl());
    f[10].set_fl(f[4].fl() + f[18].fl());
    f[4].set_fl(f[6].fl() + f[10].fl());
    sw(m, g[A0], 0x30, u64::from(f[4].u32l()));
    f[8].set_u32l(lw(m, g[A1], 0x30) as u32);
    f[18].set_u32l(lw(m, g[SP], 4) as u32);
    f[10].set_u32l(lw(m, g[A1], 0x34) as u32);
    f[6].set_u32l(lw(m, g[SP], 0x14) as u32);
    f[16].set_fl(f[18].fl() * f[8].fl());
    f[8].set_u32l(lw(m, g[SP], 0x24) as u32);
    f[4].set_fl(f[6].fl() * f[10].fl());
    f[6].set_u32l(lw(m, g[A1], 0x38) as u32);
    f[10].set_fl(f[8].fl() * f[6].fl());
    f[8].set_u32l(lw(m, g[SP], 0x34) as u32);
    f[18].set_fl(f[16].fl() + f[4].fl());
    f[4].set_u32l(lw(m, g[A1], 0x3C) as u32);
    f[6].set_fl(f[4].fl() * f[8].fl());
    f[16].set_fl(f[18].fl() + f[10].fl());
    f[18].set_fl(f[6].fl() + f[16].fl());
    sw(m, g[A0], 0x34, u64::from(f[18].u32l()));
    f[4].set_u32l(lw(m, g[A1], 0x30) as u32);
    f[10].set_u32l(lw(m, g[SP], 8) as u32);
    f[16].set_u32l(lw(m, g[A1], 0x34) as u32);
    f[6].set_u32l(lw(m, g[SP], 0x18) as u32);
    f[8].set_fl(f[10].fl() * f[4].fl());
    f[4].set_u32l(lw(m, g[SP], 0x28) as u32);
    f[18].set_fl(f[6].fl() * f[16].fl());
    f[6].set_u32l(lw(m, g[A1], 0x38) as u32);
    f[16].set_fl(f[4].fl() * f[6].fl());
    f[4].set_u32l(lw(m, g[SP], 0x38) as u32);
    f[10].set_fl(f[8].fl() + f[18].fl());
    f[18].set_u32l(lw(m, g[A1], 0x3C) as u32);
    f[6].set_fl(f[18].fl() * f[4].fl());
    f[8].set_fl(f[10].fl() + f[16].fl());
    f[10].set_fl(f[6].fl() + f[8].fl());
    sw(m, g[A0], 0x38, u64::from(f[10].u32l()));
    f[18].set_u32l(lw(m, g[A1], 0x30) as u32);
    f[16].set_u32l(lw(m, g[SP], 0xC) as u32);
    f[8].set_u32l(lw(m, g[A1], 0x34) as u32);
    f[6].set_u32l(lw(m, g[SP], 0x1C) as u32);
    f[4].set_fl(f[16].fl() * f[18].fl());
    f[18].set_u32l(lw(m, g[SP], 0x2C) as u32);
    f[10].set_fl(f[6].fl() * f[8].fl());
    f[16].set_fl(f[4].fl() + f[10].fl());
    f[6].set_u32l(lw(m, g[A1], 0x38) as u32);
    f[10].set_u32l(lw(m, g[A1], 0x3C) as u32);
    f[8].set_fl(f[18].fl() * f[6].fl());
    f[18].set_u32l(lw(m, g[SP], 0x3C) as u32);
    g[SP] = addu(g[SP], 0x40);
    f[6].set_fl(f[10].fl() * f[18].fl());
    f[4].set_fl(f[16].fl() + f[8].fl());
    f[16].set_fl(f[6].fl() + f[4].fl());
    sw(m, g[A0], 0x3C, u64::from(f[16].u32l()));
}

/// `func_800160BC(out, m)` (inverse of a scaled rotation plus translation,
/// **guess** at the use: a camera or node transform): with `s_i` the
/// squared length of row `i` of `m` (`s_i = m[i][2]^2 + (m[i][0]^2 +
/// m[i][1]^2)`, rows 1 and 2 through a frame at `sp - 0x20`), `out[j][i] =
/// m[i][j] / s_i` for the 3x3 part (stored in the order `[0][1] [0][2]
/// [1][2] [1][0] [2][0] [2][1] [0][0] [1][1]`, then the zero column `+0xC,
/// +0x1C, +0x2C`, `1.0` at `+0x3C`, then `[2][2]`), and the translation row
/// `out[3][j] = -(out[2][j] * t.z + (t.x * out[0][j] + t.y * out[1][j]))`
/// with `t` = `m`'s row 3, reading `out` back. So `out` must not overlap
/// `m` for the statement (the C and the port agree either way).
///
/// Leaves `f0`, `f2`, `f12` = `t`, `f14 = 0.0`, `f4`..`f10` from the last
/// column, `at = 0x3F800000`.
///
/// Domain: canonical pointers to 64 bytes; the rows, `t`, every square,
/// sum and quotient, and every product and sum of the translation not NaN
/// (the negations are guarded too).
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_800160BC(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    let f = &mut ctx.fpr;
    f[16].set_u32l(lw(m, g[A1], 0) as u32);
    f[18].set_u32l(lw(m, g[A1], 4) as u32);
    f[14].set_u32l(lw(m, g[A1], 8) as u32);
    f[4].set_fl(f[16].fl() * f[16].fl());
    g[SP] = addu(g[SP], (-0x20i64) as u64);
    g[AT] = li(0x3F80_0000);
    f[6].set_fl(f[18].fl() * f[18].fl());
    f[8].set_fl(f[4].fl() + f[6].fl());
    f[10].set_fl(f[14].fl() * f[14].fl());
    f[4].set_u32l(lw(m, g[A1], 0x18) as u32);
    f[14].set_u32l(0 as u32);
    sw(m, g[SP], 0x10, u64::from(f[4].u32l()));
    f[6].set_u32l(lw(m, g[A1], 0x10) as u32);
    f[0].set_fl(f[10].fl() + f[8].fl());
    sw(m, g[SP], 0xC, u64::from(f[6].u32l()));
    f[10].set_u32l(lw(m, g[A1], 0x14) as u32);
    f[8].set_u32l(lw(m, g[SP], 0xC) as u32);
    sw(m, g[SP], 8, u64::from(f[10].u32l()));
    f[4].set_fl(f[8].fl() * f[8].fl());
    f[6].set_u32l(lw(m, g[SP], 8) as u32);
    f[10].set_fl(f[6].fl() * f[6].fl());
    f[6].set_fl(f[4].fl() + f[10].fl());
    f[4].set_u32l(lw(m, g[SP], 0x10) as u32);
    f[10].set_fl(f[4].fl() * f[4].fl());
    f[4].set_u32l(lw(m, g[A1], 0x28) as u32);
    sw(m, g[SP], 0x10, u64::from(f[4].u32l()));
    f[2].set_fl(f[10].fl() + f[6].fl());
    f[10].set_u32l(lw(m, g[A1], 0x20) as u32);
    sw(m, g[SP], 8, u64::from(f[10].u32l()));
    f[6].set_u32l(lw(m, g[A1], 0x24) as u32);
    f[4].set_u32l(lw(m, g[SP], 8) as u32);
    sw(m, g[SP], 4, u64::from(f[6].u32l()));
    f[10].set_fl(f[4].fl() * f[4].fl());
    f[6].set_u32l(lw(m, g[SP], 4) as u32);
    f[4].set_fl(f[6].fl() * f[6].fl());
    f[6].set_fl(f[10].fl() + f[4].fl());
    f[10].set_u32l(lw(m, g[SP], 0x10) as u32);
    f[4].set_fl(f[10].fl() * f[10].fl());
    f[10].set_fl(f[8].fl() / f[2].fl());
    f[12].set_fl(f[4].fl() + f[6].fl());
    sw(m, g[A0], 4, u64::from(f[10].u32l()));
    f[4].set_u32l(lw(m, g[A1], 0x20) as u32);
    f[6].set_fl(f[4].fl() / f[12].fl());
    sw(m, g[A0], 8, u64::from(f[6].u32l()));
    f[8].set_u32l(lw(m, g[A1], 0x24) as u32);
    f[10].set_fl(f[8].fl() / f[12].fl());
    sw(m, g[A0], 0x18, u64::from(f[10].u32l()));
    f[4].set_u32l(lw(m, g[A1], 4) as u32);
    f[6].set_fl(f[4].fl() / f[0].fl());
    sw(m, g[A0], 0x10, u64::from(f[6].u32l()));
    f[8].set_u32l(lw(m, g[A1], 8) as u32);
    f[10].set_fl(f[8].fl() / f[0].fl());
    sw(m, g[A0], 0x20, u64::from(f[10].u32l()));
    f[4].set_u32l(lw(m, g[A1], 0x18) as u32);
    f[6].set_fl(f[4].fl() / f[2].fl());
    sw(m, g[A0], 0x24, u64::from(f[6].u32l()));
    f[8].set_u32l(lw(m, g[A1], 0) as u32);
    f[10].set_fl(f[8].fl() / f[0].fl());
    sw(m, g[A0], 0, u64::from(f[10].u32l()));
    f[4].set_u32l(lw(m, g[A1], 0x14) as u32);
    f[6].set_fl(f[4].fl() / f[2].fl());
    f[4].set_u32l(g[AT] as u32);
    sw(m, g[A0], 0x14, u64::from(f[6].u32l()));
    f[8].set_u32l(lw(m, g[A1], 0x28) as u32);
    sw(m, g[A0], 0xC, u64::from(f[14].u32l()));
    sw(m, g[A0], 0x1C, u64::from(f[14].u32l()));
    f[10].set_fl(f[8].fl() / f[12].fl());
    sw(m, g[A0], 0x2C, u64::from(f[14].u32l()));
    sw(m, g[A0], 0x3C, u64::from(f[4].u32l()));
    f[6].set_u32l(lw(m, g[A0], 0) as u32);
    sw(m, g[A0], 0x28, u64::from(f[10].u32l()));
    f[0].set_u32l(lw(m, g[A1], 0x30) as u32);
    f[2].set_u32l(lw(m, g[A1], 0x34) as u32);
    f[10].set_u32l(lw(m, g[A0], 0x10) as u32);
    f[8].set_fl(f[0].fl() * f[6].fl());
    f[12].set_u32l(lw(m, g[A1], 0x38) as u32);
    f[4].set_fl(f[2].fl() * f[10].fl());
    f[10].set_u32l(lw(m, g[A0], 0x20) as u32);
    f[6].set_fl(f[8].fl() + f[4].fl());
    f[8].set_fl(f[10].fl() * f[12].fl());
    f[4].set_fl(f[8].fl() + f[6].fl());
    f[8].set_u32l(lw(m, g[A0], 4) as u32);
    f[10].set_fl(-f[4].fl());
    f[6].set_fl(f[0].fl() * f[8].fl());
    f[4].set_u32l(lw(m, g[A0], 0x14) as u32);
    sw(m, g[A0], 0x30, u64::from(f[10].u32l()));
    f[10].set_fl(f[2].fl() * f[4].fl());
    f[4].set_u32l(lw(m, g[A0], 0x24) as u32);
    f[8].set_fl(f[6].fl() + f[10].fl());
    f[6].set_fl(f[4].fl() * f[12].fl());
    f[10].set_fl(f[6].fl() + f[8].fl());
    f[6].set_u32l(lw(m, g[A0], 8) as u32);
    f[4].set_fl(-f[10].fl());
    f[8].set_fl(f[0].fl() * f[6].fl());
    f[10].set_u32l(lw(m, g[A0], 0x18) as u32);
    sw(m, g[A0], 0x34, u64::from(f[4].u32l()));
    f[4].set_fl(f[2].fl() * f[10].fl());
    f[10].set_u32l(lw(m, g[A0], 0x28) as u32);
    g[SP] = addu(g[SP], 0x20);
    f[6].set_fl(f[8].fl() + f[4].fl());
    f[8].set_fl(f[10].fl() * f[12].fl());
    f[4].set_fl(f[8].fl() + f[6].fl());
    f[10].set_fl(-f[4].fl());
    sw(m, g[A0], 0x38, u64::from(f[10].u32l()));
}

/// `func_80016260(lu, a, indx)` (ludcmp, **guess** at the name: the shape
/// of Numerical Recipes' Crout LU decomposition with implicit partial
/// pivoting, for n = 3): copies the 3x3 matrix `a` to `lu` and decomposes
/// it in place, writing the pivot row of each column to `indx` (3 words).
/// Returns 1, or 0 for a zero pivot. Rows are 16 bytes apart (the upper
/// 3x3 of a 4x4 matrix); the fourth float of each row is not touched. No
/// parity is computed. Only caller: `func_80016A20` (a 3x3 inverse).
///
/// With `|x|` = `-x` if `x < 0`, else `x`, and every sum subtracting its
/// products in increasing `k`:
/// 1. **Scaling**, row by row: for j = 0..2, `lu[i][j] = a[i][j]`; then
///    `t = |a[i][j]|` (re-read from `a`); if `big < t` (big = 0 at the row's
///    start), `big = t` and `vv[i] = 1 / t`. `vv` is the frame
///    (`sp - 0x28 + 4i`). QUIRK: a row with no nonzero element leaves `vv[i]`
///    as the stale stack word, which step 2 then multiplies. The machine
///    code's singular test (`t == 0`: return 0) sits inside the update,
///    where `t > big >= 0`, so it can never fire; the port leaves it out.
/// 2. For each column j = 0..2:
///    - for i < j: `lu[i][j] = lu[i][j] - lu[i][0] * lu[0][j] - ...` (k < i);
///    - `big = 0`; for i = j..2: `sum = lu[i][j] - lu[i][k] * lu[k][j]...`
///      (k < j), stored; `dum = |sum| * vv[i]`; if `big <= dum`, `big = dum`
///      and `imax = i`. `imax` carries over from column to column. QUIRK: at
///      j = 0 it is the stale frame word `sp - 0x10`, kept if no `dum` passes
///      (all NaN, e.g. `0 * inf` from a subnormal row maximum, or a stale
///      negative `vv`), and then used as a row index, even outside 0..2;
///    - if `imax != j`, rows j and imax swap (all three words, as bits) and
///      `vv[imax] = vv[j]`;
///    - `indx[j] = imax`; if `lu[j][j] == 0` (either sign), return 0;
///    - if j != 2: `r = 1 / lu[j][j]` and `lu[i][j] = lu[i][j] * r` for i > j.
/// 3. `imax` goes back to its frame word and it returns 1.
///
/// IDO unrolled every `k` loop by four after a remainder loop; with n = 3
/// no loop has more than two terms, so only the remainder loops run and
/// the port leaves the unrolled parts out, as it does the remainder loop's
/// repeat above the diagonal (`i <= 1` there: one term at most).
/// `debug_assert`s mark where the C would branch to them.
///
/// Frame (`sp - 0x88`): `f20` saved at `+8`, `s0`..`s5` at `+0x10..+0x24`,
/// `vv` at `+0x60`, `imax` at `+0x78`, all restored or left as written.
/// Leaves `f20` restored, `f16`/`f18` = 0.0, `f0` the last pivot (or `big`
/// if the scaling ended it), `f2`..`f14` and `t0`..`t9`, `v1`, `a0`..`a3`,
/// `at` from the last steps taken (a zero pivot returns early with them as
/// they were).
///
/// Domain: canonical pointers to three 12-byte rows each, and `indx`; `lu`
/// either equal to `a` or disjoint from it. Every value reaching an
/// arithmetic operation not NaN: the elements, the stale `vv` words of zero
/// rows, the sums and pivots (the absolute values, compares and swaps take
/// anything). A stale `imax` must address memory: rows `lu + 16 * imax` and
/// frame word `vv[imax]`.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80016260(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    let f = &mut ctx.fpr;
    g[SP] = addu(g[SP], (-0x88i64) as u64);
    sw(m, g[SP], 0x14, g[S1]);
    sd(m, g[SP], 8, f[20].u64);
    g[AT] = li(0x3F80_0000);
    g[S1] = g[A2];
    sw(m, g[SP], 0x10, g[S0]);
    f[20].set_u32l(g[AT] as u32); // 1.0
    f[18].set_u32l(0);
    f[16].set_u32l(0);
    g[S0] = g[A0];
    sw(m, g[SP], 0x24, g[S5]);
    sw(m, g[SP], 0x20, g[S4]);
    sw(m, g[SP], 0x1C, g[S3]);
    sw(m, g[SP], 0x18, g[S2]);
    g[A2] = 3; // n
    g[T2] = addu(g[SP], 0x60); // vv
    // 1. Copy and scale: a3 = i, t0 = &lu[i][0], v0 = &a[i][0].
    g[A3] = 0;
    g[T0] = g[A0];
    g[V0] = g[A1];
    loop {
        f[0].set_u32l(f[16].u32l()); // big = 0
        g[A1] = 0; // 4j
        g[V1] = g[T0];
        g[T1] = g[V0];
        loop {
            f[4].set_u32l(lw(m, g[T1], 0) as u32);
            g[A1] = addu(g[A1], 4);
            g[AT] = slt(g[A1], 0xC);
            sw(m, g[V1], 0, u64::from(f[4].u32l()));
            f[2].set_u32l(lw(m, g[T1], 0) as u32);
            g[V1] = addu(g[V1], 4);
            if f[2].fl() < f[18].fl() {
                f[12].set_fl(-f[2].fl());
            } else {
                f[12].set_u32l(f[2].u32l());
            }
            if f[0].fl() < f[12].fl() {
                f[0].set_u32l(f[12].u32l());
                f[6].set_fl(f[20].fl() / f[12].fl());
                g[T6] = sll(g[A3], 2);
                g[T7] = addu(g[T2], g[T6]);
                sw(m, g[T7], 0, u64::from(f[6].u32l()));
            }
            g[T1] = addu(g[T1], 4);
            if g[AT] == 0 {
                break;
            }
        }
        g[A3] = addu(g[A3], 1);
        g[T0] = addu(g[T0], 0x10);
        g[V0] = addu(g[V0], 0x10);
        if g[A3] == g[A2] {
            break;
        }
    }
    'done: {
        // 2. Column by column: a0 = j, a1 = 4j, t2 = &lu[j][0], t3 = &indx[j],
        // t4 = &lu[j][j], t1 = imax.
        g[A0] = 0;
        g[A1] = 0;
        g[T2] = g[S0];
        g[T3] = g[S1];
        g[T4] = g[S0];
        g[T5] = 2; // n - 1
        g[T1] = lw(m, g[SP], 0x78); // QUIRK: stale at j = 0
        loop {
            g[A3] = 0; // i
            f[0].set_u32l(f[18].u32l()); // big = 0
            // Above the diagonal (i < j): t0 = &lu[i][0], v1 = &lu[i][j].
            if (g[A0] as i64) > 0 {
                g[T0] = g[S0];
                g[V1] = addu(g[S0], g[A1]);
                loop {
                    f[2].set_u32l(lw(m, g[V1], 0) as u32); // sum
                    g[V0] = 0; // k
                    if (g[A3] as i64) > 0 {
                        // s2 = &lu[i][k], s3 = &lu[k][j], s1 = the remainder count.
                        g[S4] = g[A3] & 3;
                        g[S1] = g[S4];
                        g[T9] = sll(0, 4);
                        g[T6] = addu(g[S0], g[T9]);
                        g[T8] = sll(0, 2);
                        g[S2] = addu(g[T0], g[T8]);
                        g[S3] = addu(g[T6], g[A1]);
                        g[V0] = addu(g[V0], 1);
                        f[14].set_u32l(lw(m, g[S2], 0) as u32);
                        f[12].set_u32l(lw(m, g[S3], 0) as u32);
                        // i <= 1: the C's loop over further terms never runs.
                        debug_assert_eq!(g[S1], g[V0], "i < j <= 2: one term");
                        f[10].set_fl(f[14].fl() * f[12].fl());
                        g[S2] = addu(g[S2], 4);
                        g[S3] = addu(g[S3], 0x10);
                        f[2].set_fl(f[2].fl() - f[10].fl());
                        debug_assert_eq!(g[V0], g[A3], "unrolled part (i >= 4)");
                        g[T8] = sll(g[V0], 4);
                    }
                    g[A3] = addu(g[A3], 1);
                    g[T0] = addu(g[T0], 0x10);
                    g[V1] = addu(g[V1], 0x10);
                    sw(m, g[V1], -0x10, u64::from(f[2].u32l()));
                    if g[A3] == g[A0] {
                        break;
                    }
                }
            }
            // On and below (i = j..2): t0 = &lu[i][0], s1 = &vv[i], v1 = &lu[i][j].
            g[AT] = slt(g[A0], 3);
            g[A3] = g[A0];
            debug_assert!(g[AT] != 0);
            g[T6] = sll(g[A3], 4);
            g[T0] = addu(g[S0], g[T6]);
            g[T7] = sll(g[A3], 2);
            g[T8] = addu(g[SP], 0x60);
            g[S1] = addu(g[T7], g[T8]);
            g[V1] = addu(g[T0], g[A1]);
            loop {
                f[2].set_u32l(lw(m, g[V1], 0) as u32); // sum
                g[V0] = 0; // k
                if (g[A0] as i64) > 0 {
                    // s2 = &lu[i][k], s3 = &lu[k][j], s4 = the remainder count.
                    g[S5] = g[A0] & 3;
                    g[S4] = g[S5];
                    g[T6] = sll(0, 4);
                    g[T7] = addu(g[S0], g[T6]);
                    g[T9] = sll(0, 2);
                    g[S2] = addu(g[T0], g[T9]);
                    g[S3] = addu(g[T7], g[A1]);
                    g[V0] = addu(g[V0], 1);
                    f[14].set_u32l(lw(m, g[S2], 0) as u32);
                    f[12].set_u32l(lw(m, g[S3], 0) as u32);
                    while g[S4] != g[V0] {
                        f[10].set_fl(f[14].fl() * f[12].fl());
                        f[14].set_u32l(lw(m, g[S2], 4) as u32);
                        f[12].set_u32l(lw(m, g[S3], 0x10) as u32);
                        g[V0] = addu(g[V0], 1);
                        g[S2] = addu(g[S2], 4);
                        g[S3] = addu(g[S3], 0x10);
                        f[2].set_fl(f[2].fl() - f[10].fl());
                    }
                    f[10].set_fl(f[14].fl() * f[12].fl());
                    g[S2] = addu(g[S2], 4);
                    g[S3] = addu(g[S3], 0x10);
                    f[2].set_fl(f[2].fl() - f[10].fl());
                    debug_assert_eq!(g[V0], g[A0], "unrolled part (j >= 4)");
                    g[T9] = sll(g[V0], 4);
                }
                g[T0] = addu(g[T0], 0x10);
                g[V1] = addu(g[V1], 0x10);
                sw(m, g[V1], -0x10, u64::from(f[2].u32l()));
                if f[2].fl() < f[18].fl() {
                    f[14].set_fl(-f[2].fl());
                } else {
                    f[14].set_u32l(f[2].u32l());
                }
                f[4].set_u32l(lw(m, g[S1], 0) as u32);
                f[12].set_fl(f[14].fl() * f[4].fl()); // dum
                if f[0].fl() <= f[12].fl() {
                    f[0].set_u32l(f[12].u32l());
                    g[T1] = g[A3];
                }
                g[A3] = addu(g[A3], 1);
                g[S1] = addu(g[S1], 4);
                if g[A3] == g[A2] {
                    break;
                }
            }
            // Swap rows j and imax: t0 = &vv[imax], v1 = &lu[imax][k], a3 = &lu[j][k].
            g[V0] = 0;
            if g[A0] != g[T1] {
                g[T9] = addu(g[SP], 0x60);
                g[T7] = sll(g[T1], 4);
                g[T8] = sll(g[T1], 2);
                g[T0] = addu(g[T8], g[T9]);
                g[V1] = addu(g[S0], g[T7]);
                g[S1] = addu(g[A1], g[T9]);
                g[A3] = g[T2];
                loop {
                    f[6].set_u32l(lw(m, g[A3], 0) as u32);
                    f[12].set_u32l(lw(m, g[V1], 0) as u32);
                    g[V0] = addu(g[V0], 1);
                    sw(m, g[V1], 0, u64::from(f[6].u32l()));
                    g[V1] = addu(g[V1], 4);
                    g[A3] = addu(g[A3], 4);
                    sw(m, g[A3], -4, u64::from(f[12].u32l()));
                    if g[V0] == g[A2] {
                        break;
                    }
                }
                f[8].set_u32l(lw(m, g[S1], 0) as u32);
                sw(m, g[T0], 0, u64::from(f[8].u32l()));
            }
            sw(m, g[T3], 0, g[T1]); // indx[j] = imax
            f[0].set_u32l(lw(m, g[T4], 0) as u32); // the pivot
            g[V0] = addu(g[A0], 1);
            g[A3] = g[V0];
            g[AT] = slt(g[V0], 3);
            if f[16].fl() == f[0].fl() {
                g[V0] = 0;
                break 'done;
            }
            if g[A0] == g[T5] {
                g[A0] = addu(g[A0], 1);
            } else {
                // Divide the column below by the pivot: a3 = i, v1 = &lu[i][j],
                // t0 = the remainder loop's end (n).
                f[12].set_fl(f[20].fl() / f[0].fl());
                debug_assert!(g[AT] != 0);
                g[S1] = subu(g[A2], g[V0]);
                g[T6] = g[S1] & 3;
                g[T0] = addu(g[T6], g[V0]);
                debug_assert!(g[T6] != 0);
                g[T7] = sll(g[V0], 4);
                g[T8] = addu(g[S0], g[T7]);
                g[V1] = addu(g[T8], g[A1]);
                f[10].set_u32l(lw(m, g[V1], 0) as u32);
                g[A3] = addu(g[A3], 1);
                f[14].set_fl(f[10].fl() * f[12].fl());
                while g[T0] != g[A3] {
                    f[10].set_u32l(lw(m, g[V1], 0x10) as u32);
                    g[A3] = addu(g[A3], 1);
                    sw(m, g[V1], 0, u64::from(f[14].u32l()));
                    f[14].set_fl(f[10].fl() * f[12].fl());
                    g[V1] = addu(g[V1], 0x10);
                }
                sw(m, g[V1], 0, u64::from(f[14].u32l()));
                g[V1] = addu(g[V1], 0x10);
                debug_assert_eq!(g[A3], g[A2], "unrolled part");
                g[T9] = sll(g[A3], 4);
                g[A0] = addu(g[A0], 1);
            }
            g[A1] = addu(g[A1], 4);
            g[T2] = addu(g[T2], 0x10);
            g[T3] = addu(g[T3], 4);
            g[T4] = addu(g[T4], 0x14);
            if g[A0] == g[A2] {
                break;
            }
        }
        sw(m, g[SP], 0x78, g[T1]);
        g[V0] = 1;
    }
    f[20].u64 = ld(m, g[SP], 8);
    g[S0] = lw(m, g[SP], 0x10);
    g[S1] = lw(m, g[SP], 0x14);
    g[S2] = lw(m, g[SP], 0x18);
    g[S3] = lw(m, g[SP], 0x1C);
    g[S4] = lw(m, g[SP], 0x20);
    g[S5] = lw(m, g[SP], 0x24);
    g[SP] = addu(g[SP], 0x88);
}

/// `func_800167E4(lu, indx, b)` (lubksb, **guess** at the name: Numerical
/// Recipes' LU back-substitution, n = 3): solves `LU x = P b` in place,
/// with `lu` and `indx` as `func_80016260` leaves them (rows 16 bytes
/// apart). Only caller: `func_80016A20`, once per column of the inverse.
///
/// Forward, with `ii` = -1 at the start: for i = 0..2, `ip = indx[i]`,
/// `sum = b[ip]`, `b[ip] = b[i]` (as bits; `b[i]` read first); if `ii >= 0`,
/// `sum = sum - lu[i][ii] * b[ii] - ... - lu[i][i-1] * b[i-1]`; otherwise if
/// `sum != 0` (so not ±0), `ii = i`; then `b[i] = sum`. Backward: for
/// i = 2..0, `sum = b[i] - lu[i][i+1] * b[i+1] - ...` (j < 3) and
/// `b[i] = sum / lu[i][i]`. Subtractions go in increasing index order.
///
/// As in `func_80016260`, IDO unrolled the loops by four after a remainder
/// loop that does all of the (at most two) terms; the unrolled parts, and
/// the forward loop's skip for `ii > i - 1` (impossible once `ii` is set),
/// are left out. No return value: `v0` is left at `lu - 0x10`.
///
/// Saves `s0` at `sp - 4` and restores it. Leaves `f2` = 0.0, `f0` the
/// last sum, `f8` the last quotient (`b[0]`), `f6` = `lu[0][0]`, `f14`,
/// `f16`, `f18` the last product and factors, `v1` = -1, `a3` = `lu - 0x14`,
/// `t0` = `b - 4`, and `a0`, `a1`, `t1`..`t9`, `at` from the last steps.
///
/// Domain: canonical pointers (`lu` three 12-byte rows, `indx` and `b` 12
/// bytes); `indx` entries addressing memory (`b + 4 * ip`, sign-extended
/// words). Values reaching arithmetic not NaN (the forward loop's zero test
/// takes anything).
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_800167E4(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    let f = &mut ctx.fpr;
    g[SP] = addu(g[SP], (-8i64) as u64);
    sw(m, g[SP], 4, g[S0]);
    f[2].set_u32l(0);
    g[S0] = g[A0];
    // Forward: v0 = ii, v1 = i, a3 = &indx[i], t0 = &b[i].
    g[V0] = u64::MAX;
    g[V1] = 0;
    g[A3] = g[A1];
    g[T0] = g[A2];
    loop {
        g[A0] = lw(m, g[A3], 0); // ip
        f[4].set_u32l(lw(m, g[T0], 0) as u32);
        g[T6] = sll(g[A0], 2);
        g[A1] = addu(g[A2], g[T6]);
        f[0].set_u32l(lw(m, g[A1], 0) as u32); // sum
        sw(m, g[A1], 0, u64::from(f[4].u32l()));
        if (g[V0] as i64) < 0 {
            if f[0].fl() != f[2].fl() {
                g[V0] = g[V1];
            }
        } else {
            // t2 = &lu[i][j], t3 = &b[j + 1], t4 = &b[i - 1].
            g[A1] = addu(g[V1], u64::MAX);
            g[AT] = slt(g[A1], g[V0]);
            g[A0] = g[V0];
            debug_assert!(g[AT] == 0, "ii > i - 1");
            g[T1] = sll(g[A0], 2);
            g[T7] = sll(g[V1], 4);
            g[T8] = addu(g[S0], g[T7]);
            g[T9] = sll(g[A1], 2);
            g[T4] = addu(g[T9], g[A2]);
            g[T2] = addu(g[T8], g[T1]);
            g[T3] = addu(g[A2], g[T1]);
            g[T3] = addu(g[T3], 4);
            g[AT] = sltu(g[T4], g[T3]);
            f[18].set_u32l(lw(m, g[T2], 0) as u32);
            f[16].set_u32l(lw(m, g[T3], -4) as u32);
            while g[AT] == 0 {
                f[14].set_fl(f[18].fl() * f[16].fl());
                f[18].set_u32l(lw(m, g[T2], 4) as u32);
                f[16].set_u32l(lw(m, g[T3], 0) as u32);
                g[T3] = addu(g[T3], 4);
                g[AT] = sltu(g[T4], g[T3]);
                g[T2] = addu(g[T2], 4);
                f[0].set_fl(f[0].fl() - f[14].fl());
            }
            f[14].set_fl(f[18].fl() * f[16].fl());
            g[T2] = addu(g[T2], 4);
            f[0].set_fl(f[0].fl() - f[14].fl());
        }
        g[V1] = addu(g[V1], 1);
        g[AT] = slt(g[V1], 3);
        g[A3] = addu(g[A3], 4);
        g[T0] = addu(g[T0], 4);
        sw(m, g[T0], -4, u64::from(f[0].u32l()));
        if g[AT] == 0 {
            break;
        }
    }
    // Backward: v1 = i, v0 = &lu[i][0], a3 = &lu[i][i], t0 = &b[i],
    // s0 = n.
    g[V0] = addu(g[S0], 0x20);
    g[A3] = addu(g[V0], 8);
    g[S0] = 3;
    g[V1] = 2;
    g[T0] = addu(g[A2], 8);
    loop {
        g[A1] = addu(g[V1], 1);
        g[AT] = slt(g[A1], 3);
        f[0].set_u32l(lw(m, g[T0], 0) as u32); // sum
        g[A0] = g[A1]; // j
        if g[AT] != 0 {
            // t2 = &lu[i][j], t3 = &b[j], t4 = the remainder loop's end (n).
            g[T5] = subu(g[S0], g[A1]);
            g[T6] = g[T5] & 3;
            g[T4] = addu(g[T6], g[A1]);
            debug_assert!(g[T6] != 0);
            g[T1] = sll(g[A1], 2);
            g[T2] = addu(g[V0], g[T1]);
            g[T3] = addu(g[A2], g[T1]);
            g[A0] = addu(g[A0], 1);
            f[18].set_u32l(lw(m, g[T2], 0) as u32);
            f[16].set_u32l(lw(m, g[T3], 0) as u32);
            while g[T4] != g[A0] {
                f[14].set_fl(f[18].fl() * f[16].fl());
                f[18].set_u32l(lw(m, g[T2], 4) as u32);
                f[16].set_u32l(lw(m, g[T3], 4) as u32);
                g[A0] = addu(g[A0], 1);
                g[T2] = addu(g[T2], 4);
                g[T3] = addu(g[T3], 4);
                f[0].set_fl(f[0].fl() - f[14].fl());
            }
            f[14].set_fl(f[18].fl() * f[16].fl());
            g[T2] = addu(g[T2], 4);
            g[T3] = addu(g[T3], 4);
            f[0].set_fl(f[0].fl() - f[14].fl());
            debug_assert_eq!(g[A0], g[S0], "unrolled part");
            g[T1] = sll(g[A0], 2);
        }
        f[6].set_u32l(lw(m, g[A3], 0) as u32);
        g[V1] = addu(g[V1], u64::MAX);
        g[T0] = addu(g[T0], (-4i64) as u64);
        f[8].set_fl(f[0].fl() / f[6].fl());
        g[V0] = addu(g[V0], (-0x10i64) as u64);
        g[A3] = addu(g[A3], (-0x14i64) as u64);
        sw(m, g[T0], 4, u64::from(f[8].u32l()));
        if (g[V1] as i64) < 0 {
            break;
        }
    }
    g[S0] = lw(m, g[SP], 4);
    g[SP] = addu(g[SP], 8);
}

/// `func_80016A20(out, m)` (inverse of a 4x4 matrix's 3x3 part plus
/// translation, **guess**: a general node inverse): decomposes `m`'s 3x3
/// part into `out` ([`func_80016260`], `indx` at `sp - 0xC8 + 0xB4`); if
/// that fails (returns 0) nothing else happens. Otherwise for each column
/// `j` it solves for the unit vector `e_j` ([`func_800167E4`] on a frame
/// vector at `+0xA8`, zeroed then with 1.0 at `j`) and stores the solution
/// as column `j` of a 3x4 frame array at `+0x68`; then `out`'s 3x3 part =
/// that inverse (row by row), the zero column `+0xC, +0x1C, +0x2C`, `1.0`
/// at `+0x3C`, and the translation row `out[3][j] = -(out[2][j] * t.z +
/// (t.x * out[0][j] + t.y * out[1][j]))` with `t` = `m`'s row 3 (`out`
/// read back).
///
/// Frame (`sp - 0xC8`): `ra`, `s7`..`s0` at `+0x44..+0x24`, `f22`, `f20`
/// (64-bit) at `+0x18`, `+0x10`, restored; `m` spilled to its home slot
/// `sp + 4`. Leaves `f0`, `f2`, `f12` = `t`, `f20 = 0.0`, `f22 = 1.0` until
/// restored, `f4`..`f18` from the last column, and the callees' registers.
///
/// Domain: the callees'; no NaN operand of the translation's products,
/// sums and negations.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80016A20(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0xC8i64) as u64);
    sw(m, g[SP], 0x40, g[S7]);
    g[S7] = addu(g[SP], 0xB4);
    sw(m, g[SP], 0x44, g[RA]);
    sw(m, g[SP], 0x34, g[S4]);
    g[S4] = g[A0];
    sw(m, g[SP], 0x3C, g[S6]);
    sw(m, g[SP], 0x38, g[S5]);
    sw(m, g[SP], 0x30, g[S3]);
    sw(m, g[SP], 0x2C, g[S2]);
    sw(m, g[SP], 0x28, g[S1]);
    sw(m, g[SP], 0x24, g[S0]);
    sd(m, g[SP], 0x18, ctx.fpr[22].u64);
    sd(m, g[SP], 0x10, ctx.fpr[20].u64);
    sw(m, g[SP], 0xCC, g[A1]);
    g[A2] = g[S7];
    call(imports::func_80016260, m, ctx);
    let g = &mut ctx.gpr;
    g[S3] = 0;
    if g[V0] != 0 {
        g[AT] = li(0x3F80_0000);
        g[S0] = addu(g[SP], 0xB4);
        ctx.fpr[22].set_u32l(g[AT] as u32);
        ctx.fpr[20].set_u32l(0);
        g[S6] = g[S0];
        g[S1] = g[S0];
        g[S2] = addu(g[SP], 0xA8);
        g[S5] = addu(g[SP], 0xA8);
        loop {
            let g = &mut ctx.gpr;
            g[V0] = addu(g[SP], 0xA8);
            loop {
                g[V0] = addu(g[V0], 4);
                g[AT] = sltu(g[V0], g[S0]);
                sw(m, g[V0], -4, u64::from(ctx.fpr[20].u32l()));
                if g[AT] == 0 {
                    break;
                }
            }
            sw(m, g[S2], 0, u64::from(ctx.fpr[22].u32l()));
            g[A0] = g[S4];
            g[A1] = g[S7];
            g[A2] = g[S5];
            call(imports::func_800167E4, m, ctx);
            let g = &mut ctx.gpr;
            g[T7] = addu(g[SP], 0x68);
            g[V1] = addu(g[S3], g[T7]);
            g[V0] = addu(g[SP], 0xA8);
            loop {
                ctx.fpr[4].set_u32l(lw(m, g[V0], 0) as u32);
                g[V0] = addu(g[V0], 4);
                g[V1] = addu(g[V1], 0x10);
                sw(m, g[V1], -0x10, u64::from(ctx.fpr[4].u32l()));
                if g[V0] == g[S1] {
                    break;
                }
            }
            g[S2] = addu(g[S2], 4);
            g[S3] = addu(g[S3], 4);
            if g[S2] == g[S6] {
                break;
            }
        }
        let g = &mut ctx.gpr;
        ctx.fpr[6].set_u32l(lw(m, g[SP], 0x68) as u32);
        g[V0] = lw(m, g[SP], 0xCC);
        sw(m, g[S4], 0, u64::from(ctx.fpr[6].u32l()));
        ctx.fpr[8].set_u32l(lw(m, g[SP], 0x6C) as u32);
        sw(m, g[S4], 4, u64::from(ctx.fpr[8].u32l()));
        ctx.fpr[10].set_u32l(lw(m, g[SP], 0x70) as u32);
        sw(m, g[S4], 8, u64::from(ctx.fpr[10].u32l()));
        ctx.fpr[16].set_u32l(lw(m, g[SP], 0x78) as u32);
        sw(m, g[S4], 0x10, u64::from(ctx.fpr[16].u32l()));
        ctx.fpr[18].set_u32l(lw(m, g[SP], 0x7C) as u32);
        ctx.fpr[16].set_u32l(lw(m, g[S4], 0) as u32);
        sw(m, g[S4], 0x14, u64::from(ctx.fpr[18].u32l()));
        ctx.fpr[4].set_u32l(lw(m, g[SP], 0x80) as u32);
        sw(m, g[S4], 0x18, u64::from(ctx.fpr[4].u32l()));
        ctx.fpr[6].set_u32l(lw(m, g[SP], 0x88) as u32);
        ctx.fpr[4].set_u32l(lw(m, g[S4], 0x10) as u32);
        sw(m, g[S4], 0x20, u64::from(ctx.fpr[6].u32l()));
        ctx.fpr[8].set_u32l(lw(m, g[SP], 0x8C) as u32);
        sw(m, g[S4], 0x24, u64::from(ctx.fpr[8].u32l()));
        ctx.fpr[10].set_u32l(lw(m, g[SP], 0x90) as u32);
        sw(m, g[S4], 0xC, u64::from(ctx.fpr[20].u32l()));
        sw(m, g[S4], 0x1C, u64::from(ctx.fpr[20].u32l()));
        sw(m, g[S4], 0x2C, u64::from(ctx.fpr[20].u32l()));
        sw(m, g[S4], 0x3C, u64::from(ctx.fpr[22].u32l()));
        sw(m, g[S4], 0x28, u64::from(ctx.fpr[10].u32l()));
        ctx.fpr[0].set_u32l(lw(m, g[V0], 0x30) as u32);
        ctx.fpr[2].set_u32l(lw(m, g[V0], 0x34) as u32);
        ctx.fpr[10].set_u32l(lw(m, g[S4], 0x20) as u32);
        ctx.fpr[18].set_fl(ctx.fpr[0].fl() * ctx.fpr[16].fl());
        ctx.fpr[12].set_u32l(lw(m, g[V0], 0x38) as u32);
        ctx.fpr[6].set_fl(ctx.fpr[2].fl() * ctx.fpr[4].fl());
        ctx.fpr[8].set_fl(ctx.fpr[18].fl() + ctx.fpr[6].fl());
        ctx.fpr[16].set_fl(ctx.fpr[10].fl() * ctx.fpr[12].fl());
        ctx.fpr[6].set_u32l(lw(m, g[S4], 4) as u32);
        ctx.fpr[10].set_fl(ctx.fpr[0].fl() * ctx.fpr[6].fl());
        ctx.fpr[4].set_fl(ctx.fpr[16].fl() + ctx.fpr[8].fl());
        ctx.fpr[16].set_u32l(lw(m, g[S4], 0x14) as u32);
        ctx.fpr[18].set_fl(-ctx.fpr[4].fl());
        ctx.fpr[8].set_fl(ctx.fpr[2].fl() * ctx.fpr[16].fl());
        sw(m, g[S4], 0x30, u64::from(ctx.fpr[18].u32l()));
        ctx.fpr[18].set_u32l(lw(m, g[S4], 0x24) as u32);
        ctx.fpr[6].set_fl(ctx.fpr[18].fl() * ctx.fpr[12].fl());
        ctx.fpr[4].set_fl(ctx.fpr[10].fl() + ctx.fpr[8].fl());
        ctx.fpr[8].set_u32l(lw(m, g[S4], 8) as u32);
        ctx.fpr[18].set_fl(ctx.fpr[0].fl() * ctx.fpr[8].fl());
        ctx.fpr[16].set_fl(ctx.fpr[6].fl() + ctx.fpr[4].fl());
        ctx.fpr[6].set_u32l(lw(m, g[S4], 0x18) as u32);
        ctx.fpr[4].set_fl(ctx.fpr[2].fl() * ctx.fpr[6].fl());
        ctx.fpr[10].set_fl(-ctx.fpr[16].fl());
        sw(m, g[S4], 0x34, u64::from(ctx.fpr[10].u32l()));
        ctx.fpr[10].set_u32l(lw(m, g[S4], 0x28) as u32);
        ctx.fpr[8].set_fl(ctx.fpr[10].fl() * ctx.fpr[12].fl());
        ctx.fpr[16].set_fl(ctx.fpr[18].fl() + ctx.fpr[4].fl());
        ctx.fpr[6].set_fl(ctx.fpr[8].fl() + ctx.fpr[16].fl());
        ctx.fpr[18].set_fl(-ctx.fpr[6].fl());
        sw(m, g[S4], 0x38, u64::from(ctx.fpr[18].u32l()));
    }
    let g = &mut ctx.gpr;
    g[RA] = lw(m, g[SP], 0x44);
    ctx.fpr[20].u64 = ld(m, g[SP], 0x10);
    ctx.fpr[22].u64 = ld(m, g[SP], 0x18);
    g[S0] = lw(m, g[SP], 0x24);
    g[S1] = lw(m, g[SP], 0x28);
    g[S2] = lw(m, g[SP], 0x2C);
    g[S3] = lw(m, g[SP], 0x30);
    g[S4] = lw(m, g[SP], 0x34);
    g[S5] = lw(m, g[SP], 0x38);
    g[S6] = lw(m, g[SP], 0x3C);
    g[S7] = lw(m, g[SP], 0x40);
    g[SP] = addu(g[SP], 0xC8);
}

/// `func_80016BF4(out, v, m)` (vec3 times the 3x3 part of a 4x4 matrix,
/// row vector): `out[j] = v.z * m[2][j] + (m[0][j] * v.x + m[1][j] * v.y)`,
/// all three computed into a frame (`sp - 0x10 + 4..`) before `out` is
/// written, so `out` may alias `v`.
///
/// Leaves `f8` = `out.x`, `f6`/`f18` = `out.y`/`out.z` reloaded, and
/// `f4`..`f16` from the last component.
///
/// Domain: canonical pointers (12 and 64 bytes); the inputs, products and
/// partial sums not NaN.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80016BF4(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    let f = &mut ctx.fpr;
    f[4].set_u32l(lw(m, g[A2], 0) as u32);
    f[6].set_u32l(lw(m, g[A1], 0) as u32);
    f[10].set_u32l(lw(m, g[A2], 0x10) as u32);
    f[16].set_u32l(lw(m, g[A1], 4) as u32);
    f[8].set_fl(f[4].fl() * f[6].fl());
    f[6].set_u32l(lw(m, g[A1], 8) as u32);
    g[SP] = addu(g[SP], (-0x10i64) as u64);
    f[18].set_fl(f[10].fl() * f[16].fl());
    f[10].set_u32l(lw(m, g[A2], 0x20) as u32);
    f[16].set_fl(f[6].fl() * f[10].fl());
    f[4].set_fl(f[8].fl() + f[18].fl());
    f[8].set_fl(f[16].fl() + f[4].fl());
    sw(m, g[SP], 4, u64::from(f[8].u32l()));
    f[6].set_u32l(lw(m, g[A1], 0) as u32);
    f[18].set_u32l(lw(m, g[A2], 4) as u32);
    f[4].set_u32l(lw(m, g[A1], 4) as u32);
    f[16].set_u32l(lw(m, g[A2], 0x14) as u32);
    f[10].set_fl(f[18].fl() * f[6].fl());
    f[18].set_fl(f[16].fl() * f[4].fl());
    f[4].set_u32l(lw(m, g[A2], 0x24) as u32);
    f[16].set_u32l(lw(m, g[A1], 8) as u32);
    f[6].set_fl(f[10].fl() + f[18].fl());
    f[10].set_fl(f[16].fl() * f[4].fl());
    f[18].set_fl(f[10].fl() + f[6].fl());
    sw(m, g[SP], 8, u64::from(f[18].u32l()));
    f[4].set_u32l(lw(m, g[A1], 0) as u32);
    f[16].set_u32l(lw(m, g[A2], 8) as u32);
    f[18].set_u32l(lw(m, g[A1], 4) as u32);
    f[6].set_u32l(lw(m, g[A2], 0x18) as u32);
    f[10].set_fl(f[16].fl() * f[4].fl());
    f[16].set_fl(f[6].fl() * f[18].fl());
    f[18].set_u32l(lw(m, g[A2], 0x28) as u32);
    f[6].set_u32l(lw(m, g[A1], 8) as u32);
    f[4].set_fl(f[10].fl() + f[16].fl());
    f[10].set_fl(f[6].fl() * f[18].fl());
    f[16].set_fl(f[10].fl() + f[4].fl());
    sw(m, g[SP], 0xC, u64::from(f[16].u32l()));
    sw(m, g[A0], 0, u64::from(f[8].u32l()));
    f[6].set_u32l(lw(m, g[SP], 8) as u32);
    sw(m, g[A0], 4, u64::from(f[6].u32l()));
    f[18].set_u32l(lw(m, g[SP], 0xC) as u32);
    g[SP] = addu(g[SP], 0x10);
    sw(m, g[A0], 8, u64::from(f[18].u32l()));
}

/// `func_80016CAC(out, v, m)` (vec3 point times a 4x4 matrix, row vector):
/// `out[j] = m[3][j] + ((m[0][j] * v.x + m[1][j] * v.y) + m[2][j] * v.z)`,
/// computed into a frame before `out` is written (so `out` may alias `v`).
///
/// Leaves `f6` = `out.x`, `f18`/`f16` = `out.y`/`out.z` reloaded, and
/// `f4`..`f10` from the last component.
///
/// Domain: as for [`func_80016BF4`].
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80016CAC(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    let f = &mut ctx.fpr;
    f[4].set_u32l(lw(m, g[A2], 0) as u32);
    f[6].set_u32l(lw(m, g[A1], 0) as u32);
    f[10].set_u32l(lw(m, g[A2], 0x10) as u32);
    f[16].set_u32l(lw(m, g[A1], 4) as u32);
    f[8].set_fl(f[4].fl() * f[6].fl());
    f[6].set_u32l(lw(m, g[A2], 0x20) as u32);
    g[SP] = addu(g[SP], (-0x10i64) as u64);
    f[18].set_fl(f[10].fl() * f[16].fl());
    f[10].set_u32l(lw(m, g[A1], 8) as u32);
    f[16].set_fl(f[6].fl() * f[10].fl());
    f[4].set_fl(f[8].fl() + f[18].fl());
    f[18].set_u32l(lw(m, g[A2], 0x30) as u32);
    f[8].set_fl(f[4].fl() + f[16].fl());
    f[6].set_fl(f[18].fl() + f[8].fl());
    sw(m, g[SP], 4, u64::from(f[6].u32l()));
    f[4].set_u32l(lw(m, g[A1], 0) as u32);
    f[10].set_u32l(lw(m, g[A2], 4) as u32);
    f[8].set_u32l(lw(m, g[A1], 4) as u32);
    f[18].set_u32l(lw(m, g[A2], 0x14) as u32);
    f[16].set_fl(f[10].fl() * f[4].fl());
    f[4].set_u32l(lw(m, g[A2], 0x24) as u32);
    f[6].set_fl(f[18].fl() * f[8].fl());
    f[18].set_u32l(lw(m, g[A1], 8) as u32);
    f[8].set_fl(f[4].fl() * f[18].fl());
    f[10].set_fl(f[16].fl() + f[6].fl());
    f[6].set_u32l(lw(m, g[A2], 0x34) as u32);
    f[16].set_fl(f[10].fl() + f[8].fl());
    f[4].set_fl(f[6].fl() + f[16].fl());
    sw(m, g[SP], 8, u64::from(f[4].u32l()));
    f[10].set_u32l(lw(m, g[A1], 0) as u32);
    f[18].set_u32l(lw(m, g[A2], 8) as u32);
    f[16].set_u32l(lw(m, g[A1], 4) as u32);
    f[6].set_u32l(lw(m, g[A2], 0x18) as u32);
    f[8].set_fl(f[18].fl() * f[10].fl());
    f[10].set_u32l(lw(m, g[A2], 0x28) as u32);
    f[4].set_fl(f[6].fl() * f[16].fl());
    f[6].set_u32l(lw(m, g[A1], 8) as u32);
    f[16].set_fl(f[10].fl() * f[6].fl());
    f[6].set_u32l(lw(m, g[SP], 4) as u32);
    f[18].set_fl(f[8].fl() + f[4].fl());
    f[4].set_u32l(lw(m, g[A2], 0x38) as u32);
    f[8].set_fl(f[18].fl() + f[16].fl());
    f[10].set_fl(f[4].fl() + f[8].fl());
    sw(m, g[SP], 0xC, u64::from(f[10].u32l()));
    sw(m, g[A0], 0, u64::from(f[6].u32l()));
    f[18].set_u32l(lw(m, g[SP], 8) as u32);
    sw(m, g[A0], 4, u64::from(f[18].u32l()));
    f[16].set_u32l(lw(m, g[SP], 0xC) as u32);
    g[SP] = addu(g[SP], 0x10);
    sw(m, g[A0], 8, u64::from(f[16].u32l()));
}

/// `func_80016D78(out, x, y, z, w)` (vec4 set): `out = (x, y, z, w)` with
/// the floats in `a1`, `a2`, `a3` (through its spill `[sp + 0xC]`) and the
/// stack argument at `sp + 0x10`. Bits are copied.
///
/// Leaves `f12 = x`, `f14 = y`, `f4 = z`, `f6 = w`.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80016D78(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    let f = &mut ctx.fpr;
    f[12].set_u32l(g[A1] as u32);
    f[14].set_u32l(g[A2] as u32);
    sw(m, g[SP], 0xC, g[A3]);
    sw(m, g[A0], 0, u64::from(f[12].u32l()));
    sw(m, g[A0], 4, u64::from(f[14].u32l()));
    f[4].set_u32l(lw(m, g[SP], 0xC) as u32);
    sw(m, g[A0], 8, u64::from(f[4].u32l()));
    f[6].set_u32l(lw(m, g[SP], 0x10) as u32);
    sw(m, g[A0], 0xC, u64::from(f[6].u32l()));
}

/// `func_80016DA0(out, s, v)` (vec4 scale): `out = v * s`, with the float
/// `s` in `a1`, component by component (so `out` may alias `v`).
///
/// Leaves `f12 = s`, `f4`/`f6` = the last component and product, and
/// `f8`..`f18` from the others.
///
/// Domain: canonical pointers to 16 bytes; `s` and the components not NaN.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80016DA0(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    let f = &mut ctx.fpr;
    f[12].set_u32l(g[A1] as u32);
    f[4].set_u32l(lw(m, g[A2], 0) as u32);
    f[6].set_fl(f[4].fl() * f[12].fl());
    sw(m, g[A0], 0, u64::from(f[6].u32l()));
    f[8].set_u32l(lw(m, g[A2], 4) as u32);
    f[10].set_fl(f[8].fl() * f[12].fl());
    sw(m, g[A0], 4, u64::from(f[10].u32l()));
    f[16].set_u32l(lw(m, g[A2], 8) as u32);
    f[18].set_fl(f[16].fl() * f[12].fl());
    sw(m, g[A0], 8, u64::from(f[18].u32l()));
    f[4].set_u32l(lw(m, g[A2], 0xC) as u32);
    f[6].set_fl(f[4].fl() * f[12].fl());
    sw(m, g[A0], 0xC, u64::from(f[6].u32l()));
}

/// `func_80016DD8(out, v, m)` (vec4 times a 4x4 matrix, row vector):
/// `out[j] = v.w * m[3][j] + ((m[0][j] * v.x + m[1][j] * v.y) + m[2][j] *
/// v.z)`, all four computed into a frame (`sp - 0x10`) before `out` is
/// written (so `out` may alias `v`).
///
/// Leaves `f4` = `out.x`, `f10`/`f18`/`f6` = the others reloaded, and
/// `f8`, `f16` from the last component.
///
/// Domain: canonical pointers (16 and 64 bytes); the inputs, products and
/// partial sums not NaN.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80016DD8(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    let f = &mut ctx.fpr;
    f[4].set_u32l(lw(m, g[A2], 0) as u32);
    f[6].set_u32l(lw(m, g[A1], 0) as u32);
    f[10].set_u32l(lw(m, g[A2], 0x10) as u32);
    f[16].set_u32l(lw(m, g[A1], 4) as u32);
    f[8].set_fl(f[4].fl() * f[6].fl());
    f[6].set_u32l(lw(m, g[A2], 0x20) as u32);
    g[SP] = addu(g[SP], (-0x10i64) as u64);
    f[18].set_fl(f[10].fl() * f[16].fl());
    f[10].set_u32l(lw(m, g[A1], 8) as u32);
    f[16].set_fl(f[6].fl() * f[10].fl());
    f[6].set_u32l(lw(m, g[A2], 0x30) as u32);
    f[4].set_fl(f[8].fl() + f[18].fl());
    f[18].set_u32l(lw(m, g[A1], 0xC) as u32);
    f[10].set_fl(f[18].fl() * f[6].fl());
    f[8].set_fl(f[4].fl() + f[16].fl());
    f[4].set_fl(f[10].fl() + f[8].fl());
    sw(m, g[SP], 0, u64::from(f[4].u32l()));
    f[18].set_u32l(lw(m, g[A1], 0) as u32);
    f[16].set_u32l(lw(m, g[A2], 4) as u32);
    f[8].set_u32l(lw(m, g[A1], 4) as u32);
    f[10].set_u32l(lw(m, g[A2], 0x14) as u32);
    f[6].set_fl(f[16].fl() * f[18].fl());
    f[16].set_fl(f[10].fl() * f[8].fl());
    f[8].set_u32l(lw(m, g[A1], 8) as u32);
    f[10].set_u32l(lw(m, g[A2], 0x24) as u32);
    f[18].set_fl(f[6].fl() + f[16].fl());
    f[6].set_fl(f[10].fl() * f[8].fl());
    f[8].set_u32l(lw(m, g[A2], 0x34) as u32);
    f[10].set_u32l(lw(m, g[A1], 0xC) as u32);
    f[16].set_fl(f[18].fl() + f[6].fl());
    f[18].set_fl(f[10].fl() * f[8].fl());
    f[6].set_fl(f[18].fl() + f[16].fl());
    sw(m, g[SP], 4, u64::from(f[6].u32l()));
    f[8].set_u32l(lw(m, g[A1], 0) as u32);
    f[10].set_u32l(lw(m, g[A2], 8) as u32);
    f[6].set_u32l(lw(m, g[A1], 4) as u32);
    f[16].set_u32l(lw(m, g[A2], 0x18) as u32);
    f[18].set_fl(f[10].fl() * f[8].fl());
    f[10].set_fl(f[16].fl() * f[6].fl());
    f[6].set_u32l(lw(m, g[A1], 8) as u32);
    f[16].set_u32l(lw(m, g[A2], 0x28) as u32);
    f[8].set_fl(f[18].fl() + f[10].fl());
    f[18].set_fl(f[16].fl() * f[6].fl());
    f[6].set_u32l(lw(m, g[A2], 0x38) as u32);
    f[16].set_u32l(lw(m, g[A1], 0xC) as u32);
    f[10].set_fl(f[8].fl() + f[18].fl());
    f[8].set_fl(f[16].fl() * f[6].fl());
    f[18].set_fl(f[8].fl() + f[10].fl());
    sw(m, g[SP], 8, u64::from(f[18].u32l()));
    f[6].set_u32l(lw(m, g[A1], 0) as u32);
    f[16].set_u32l(lw(m, g[A2], 0xC) as u32);
    f[18].set_u32l(lw(m, g[A1], 4) as u32);
    f[10].set_u32l(lw(m, g[A2], 0x1C) as u32);
    f[8].set_fl(f[16].fl() * f[6].fl());
    f[16].set_fl(f[10].fl() * f[18].fl());
    f[18].set_u32l(lw(m, g[A1], 8) as u32);
    f[10].set_u32l(lw(m, g[A2], 0x2C) as u32);
    f[6].set_fl(f[8].fl() + f[16].fl());
    f[8].set_fl(f[10].fl() * f[18].fl());
    f[18].set_u32l(lw(m, g[A2], 0x3C) as u32);
    f[10].set_u32l(lw(m, g[A1], 0xC) as u32);
    f[16].set_fl(f[6].fl() + f[8].fl());
    f[6].set_fl(f[10].fl() * f[18].fl());
    f[8].set_fl(f[6].fl() + f[16].fl());
    sw(m, g[SP], 0xC, u64::from(f[8].u32l()));
    sw(m, g[A0], 0, u64::from(f[4].u32l()));
    f[10].set_u32l(lw(m, g[SP], 4) as u32);
    sw(m, g[A0], 4, u64::from(f[10].u32l()));
    f[18].set_u32l(lw(m, g[SP], 8) as u32);
    sw(m, g[A0], 8, u64::from(f[18].u32l()));
    f[6].set_u32l(lw(m, g[SP], 0xC) as u32);
    g[SP] = addu(g[SP], 0x10);
    sw(m, g[A0], 0xC, u64::from(f[6].u32l()));
}

/// `func_80016F0C(m, out)` (a 4x4's translation and three angles in
/// degrees, **guess**: the inverse of a rotation builder): `out[0..3]` =
/// the translation row `m + 0x30` (word by word). With `r1` = row 1 (`m +
/// 0x10`, copied to the frame), `N = -row 0` (each component negated), `V =
/// (r1.x, r1.y, 0)`, `l = |V|` ([`func_800153C0`](crate::math::func_800153C0))
/// and `acos` = [`func_80014F2C`](crate::math::func_80014F2C) (in degrees):
/// - `out[3]`: if `f64(l) < K1` (`K1` the double at `0x800A87F8`), 0, and
///   `out[5] = a` or `-a` for `a = acos(m[0][0])` (`-N.x`, negated back): `a`
///   if `0 < N.y` and `0 < r1.z` differ, else `-a`. Otherwise `out[3] = 0`
///   if `1 < r1.y / l`, else `acos(r1.y / l)`, negated if `0 < r1.x`.
/// - `out[4]`: 90.0 if `f64(l) < K2` (`0x800A8800`); else with `q = (r1.z*0
///   + (r1.x*r1.x + r1.y*r1.y)) / l` (the dot of `V` and `r1`, in that
///   order, nothing fused), 0 if `1 <= q`, else `acos(q)`. Then negated (re-
///   read) if `r1.z < 0`.
/// - `out[5]`, only if `K3 <= f64(l)` (`0x800A8808`): with `W = (-r1.y,
///   r1.x, 0)`, `l2 = |W|` and `q2 = (N.z*0 + (W.x*N.x + W.y*N.y)) / l2`: 0
///   if `1 <= q2`, 180.0 if `q2 <= -1`, else `acos(q2)`; then negated (re-
///   read) if `N.z < 0`.
///
/// Frame (`sp - 0x80`): `f20` (64-bit, 0.0 meanwhile) at `+0x10`, `ra` at
/// `+0x1C`, restored; `out` spilled to its home slot `+0x84` around each
/// call and re-read; `r1` at `+0x74`, row 2 at `+0x68` (copied, unused),
/// `N` at `+0x5C`, `V` at `+0x50`, `W` at `+0x44`, `l` at `+0x40` around
/// an `acos`, `f64(l)` at `+0x28` around the later calls. Leaves `a0 = sp
/// - 0x80 + 0x44`, `a1 = out`, `at` from the last test, `f0` = `l2` or the
/// last `acos`, `f2`, `f12`, `f14` as the path left them, `t6`, `t7` the
/// flags of the `l < K1` path, and the callees' registers.
///
/// Domain: the callees' (an `acos` argument may be any float the C
/// computes, within their domain); no NaN entry of `m` reaching an
/// operation (`cvt.d.s` of `l` included).
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80016F0C(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    let f = &mut ctx.fpr;
    g[SP] = addu(g[SP], (-0x80i64) as u64);
    sw(m, g[SP], 0x1C, g[RA]);
    sd(m, g[SP], 0x10, f[20].u64);
    // The translation, the rows, N and V.
    f[4].set_u32l(lw(m, g[A0], 0x30) as u32);
    f[20].set_u32l(0);
    sw(m, g[A1], 0, u64::from(f[4].u32l()));
    f[6].set_u32l(lw(m, g[A0], 0x34) as u32);
    sw(m, g[A1], 4, u64::from(f[6].u32l()));
    f[8].set_u32l(lw(m, g[A0], 0x38) as u32);
    sw(m, g[A1], 8, u64::from(f[8].u32l()));
    f[10].set_u32l(lw(m, g[A0], 0x10) as u32);
    sw(m, g[SP], 0x74, u64::from(f[10].u32l()));
    f[16].set_u32l(lw(m, g[A0], 0x14) as u32);
    sw(m, g[SP], 0x78, u64::from(f[16].u32l()));
    f[18].set_u32l(lw(m, g[A0], 0x18) as u32);
    sw(m, g[SP], 0x7C, u64::from(f[18].u32l()));
    f[4].set_u32l(lw(m, g[A0], 0x20) as u32);
    sw(m, g[SP], 0x68, u64::from(f[4].u32l()));
    f[6].set_u32l(lw(m, g[A0], 0x24) as u32);
    sw(m, g[SP], 0x6C, u64::from(f[6].u32l()));
    f[8].set_u32l(lw(m, g[A0], 0x28) as u32);
    sw(m, g[SP], 0x70, u64::from(f[8].u32l()));
    f[10].set_u32l(lw(m, g[A0], 0) as u32);
    f[16].set_fl(-f[10].fl());
    f[10].set_u32l(lw(m, g[SP], 0x74) as u32);
    sw(m, g[SP], 0x5C, u64::from(f[16].u32l()));
    f[18].set_u32l(lw(m, g[A0], 4) as u32);
    f[16].set_u32l(lw(m, g[SP], 0x78) as u32);
    f[4].set_fl(-f[18].fl());
    sw(m, g[SP], 0x60, u64::from(f[4].u32l()));
    f[6].set_u32l(lw(m, g[A0], 8) as u32);
    sw(m, g[SP], 0x84, g[A1]);
    g[A0] = addu(g[SP], 0x50);
    f[8].set_fl(-f[6].fl());
    sw(m, g[SP], 0x58, u64::from(f[20].u32l()));
    sw(m, g[SP], 0x64, u64::from(f[8].u32l()));
    sw(m, g[SP], 0x50, u64::from(f[10].u32l()));
    sw(m, g[SP], 0x54, u64::from(f[16].u32l()));
    call(imports::func_800153C0, m, ctx);
    // out[3] (and out[5] when l < K1).
    let g = &mut ctx.gpr;
    let f = &mut ctx.fpr;
    g[AT] = li(0x800B_0000);
    f[4].u64 = ld(m, g[AT], -0x7808);
    f[18].set_d(f64::from(f[0].fl()));
    g[A1] = lw(m, g[SP], 0x84);
    let short = f[18].d() < f[4].d();
    f[14].set_u32l(f[0].u32l());
    f[12].set_u32l(lw(m, g[SP], 0x5C) as u32);
    f[10].set_u32l(lw(m, g[SP], 0x54) as u32);
    if !short {
        f[2].set_fl(f[10].fl() / f[0].fl());
        g[AT] = li(0x3F80_0000);
        f[16].set_u32l(g[AT] as u32);
        f[18].set_u32l(lw(m, g[SP], 0x54) as u32);
        if !(f[16].fl() < f[2].fl()) {
            f[12].set_fl(f[18].fl() / f[14].fl());
            sw(m, g[SP], 0x84, g[A1]);
            sw(m, g[SP], 0x40, u64::from(f[14].u32l()));
            call(imports::func_80014F2C, m, ctx);
            let g = &mut ctx.gpr;
            let f = &mut ctx.fpr;
            f[4].set_u32l(lw(m, g[SP], 0x74) as u32);
            g[A1] = lw(m, g[SP], 0x84);
            f[14].set_u32l(lw(m, g[SP], 0x40) as u32);
            let right = f[20].fl() < f[4].fl();
            f[12].set_u32l(f[0].u32l());
            if right {
                f[12].set_fl(-f[0].fl());
            }
        } else {
            f[12].set_u32l(f[20].u32l());
        }
        let g = &mut ctx.gpr;
        sw(m, g[A1], 0xC, u64::from(ctx.fpr[12].u32l()));
    } else {
        f[12].set_fl(-f[12].fl());
        sw(m, g[SP], 0x84, g[A1]);
        sw(m, g[SP], 0x40, u64::from(f[14].u32l()));
        call(imports::func_80014F2C, m, ctx);
        let g = &mut ctx.gpr;
        let f = &mut ctx.fpr;
        f[6].set_u32l(lw(m, g[SP], 0x60) as u32);
        g[A1] = lw(m, g[SP], 0x84);
        f[14].set_u32l(lw(m, g[SP], 0x40) as u32);
        let ny = f[20].fl() < f[6].fl();
        f[12].set_u32l(f[0].u32l());
        g[T6] = 0;
        f[8].set_u32l(lw(m, g[SP], 0x7C) as u32);
        if ny {
            g[T6] = 1;
        }
        let rz = f[20].fl() < f[8].fl();
        g[T7] = 0;
        if rz {
            g[T7] = 1;
        }
        if g[T6] == g[T7] {
            f[12].set_fl(-f[0].fl());
        }
        sw(m, g[A1], 0x14, u64::from(f[12].u32l()));
        sw(m, g[A1], 0xC, u64::from(f[20].u32l()));
    }
    // out[4].
    let g = &mut ctx.gpr;
    let f = &mut ctx.fpr;
    g[AT] = li(0x800B_0000);
    f[6].u64 = ld(m, g[AT], -0x7800);
    f[2].set_d(f64::from(f[14].fl()));
    g[AT] = li(0x42B4_0000);
    let narrow = f[2].d() < f[6].d();
    f[6].set_u32l(lw(m, g[SP], 0x78) as u32);
    f[10].set_u32l(lw(m, g[SP], 0x50) as u32);
    f[16].set_u32l(lw(m, g[SP], 0x74) as u32);
    f[4].set_u32l(lw(m, g[SP], 0x54) as u32);
    if !narrow {
        f[18].set_fl(f[10].fl() * f[16].fl());
        f[16].set_u32l(lw(m, g[SP], 0x7C) as u32);
        g[AT] = li(0x3F80_0000);
        f[8].set_fl(f[4].fl() * f[6].fl());
        f[4].set_u32l(lw(m, g[SP], 0x58) as u32);
        f[6].set_fl(f[16].fl() * f[4].fl());
        f[10].set_fl(f[18].fl() + f[8].fl());
        f[8].set_u32l(g[AT] as u32);
        f[18].set_fl(f[6].fl() + f[10].fl());
        f[12].set_fl(f[18].fl() / f[14].fl());
        if !(f[8].fl() <= f[12].fl()) {
            sw(m, g[SP], 0x84, g[A1]);
            sd(m, g[SP], 0x28, f[2].u64);
            call(imports::func_80014F2C, m, ctx);
            let g = &mut ctx.gpr;
            let f = &mut ctx.fpr;
            g[A1] = lw(m, g[SP], 0x84);
            f[2].u64 = ld(m, g[SP], 0x28);
            sw(m, g[A1], 0x10, u64::from(f[0].u32l()));
        } else {
            sw(m, g[A1], 0x10, u64::from(f[20].u32l()));
        }
    } else {
        f[8].set_u32l(g[AT] as u32);
        sw(m, g[A1], 0x10, u64::from(f[8].u32l()));
    }
    let g = &mut ctx.gpr;
    let f = &mut ctx.fpr;
    f[16].set_u32l(lw(m, g[SP], 0x7C) as u32);
    g[A0] = addu(g[SP], 0x44);
    if f[16].fl() < f[20].fl() {
        f[4].set_u32l(lw(m, g[A1], 0x10) as u32);
        f[6].set_fl(-f[4].fl());
        sw(m, g[A1], 0x10, u64::from(f[6].u32l()));
    }
    f[10].set_u32l(lw(m, g[SP], 0x54) as u32);
    // out[5] (when K3 <= l): W and its length.
    f[8].set_u32l(lw(m, g[SP], 0x50) as u32);
    sw(m, g[SP], 0x4C, u64::from(f[20].u32l()));
    f[18].set_fl(-f[10].fl());
    sw(m, g[SP], 0x84, g[A1]);
    sw(m, g[SP], 0x44, u64::from(f[18].u32l()));
    sd(m, g[SP], 0x28, f[2].u64);
    sw(m, g[SP], 0x48, u64::from(f[8].u32l()));
    call(imports::func_800153C0, m, ctx);
    let g = &mut ctx.gpr;
    let f = &mut ctx.fpr;
    g[AT] = li(0x800B_0000);
    f[2].u64 = ld(m, g[SP], 0x28);
    f[16].u64 = ld(m, g[AT], -0x77F8);
    g[A1] = lw(m, g[SP], 0x84);
    f[4].set_u32l(lw(m, g[SP], 0x44) as u32);
    let wide = f[16].d() <= f[2].d();
    f[6].set_u32l(lw(m, g[SP], 0x5C) as u32);
    f[18].set_u32l(lw(m, g[SP], 0x48) as u32);
    f[8].set_u32l(lw(m, g[SP], 0x60) as u32);
    if wide {
        f[10].set_fl(f[4].fl() * f[6].fl());
        f[6].set_u32l(lw(m, g[SP], 0x64) as u32);
        g[AT] = li(0x3F80_0000);
        f[16].set_fl(f[18].fl() * f[8].fl());
        f[18].set_u32l(lw(m, g[SP], 0x4C) as u32);
        f[8].set_fl(f[6].fl() * f[18].fl());
        f[4].set_fl(f[10].fl() + f[16].fl());
        f[16].set_u32l(g[AT] as u32);
        g[AT] = li(0xBF80_0000);
        f[10].set_fl(f[8].fl() + f[4].fl());
        f[2].set_fl(f[10].fl() / f[0].fl());
        let one = f[16].fl() <= f[2].fl();
        f[12].set_u32l(f[2].u32l());
        if !one {
            f[6].set_u32l(g[AT] as u32);
            g[AT] = li(0x4334_0000);
            if !(f[2].fl() <= f[6].fl()) {
                sw(m, g[SP], 0x84, g[A1]);
                call(imports::func_80014F2C, m, ctx);
                let g = &mut ctx.gpr;
                g[A1] = lw(m, g[SP], 0x84);
                sw(m, g[A1], 0x14, u64::from(ctx.fpr[0].u32l()));
            } else {
                f[18].set_u32l(g[AT] as u32);
                sw(m, g[A1], 0x14, u64::from(f[18].u32l()));
            }
        } else {
            sw(m, g[A1], 0x14, u64::from(f[20].u32l()));
        }
        let g = &mut ctx.gpr;
        let f = &mut ctx.fpr;
        f[8].set_u32l(lw(m, g[SP], 0x64) as u32);
        if f[8].fl() < f[20].fl() {
            f[4].set_u32l(lw(m, g[A1], 0x14) as u32);
            f[10].set_fl(-f[4].fl());
            sw(m, g[A1], 0x14, u64::from(f[10].u32l()));
        }
    }
    let g = &mut ctx.gpr;
    g[RA] = lw(m, g[SP], 0x1C);
    ctx.fpr[20].u64 = ld(m, g[SP], 0x10);
    g[SP] = addu(g[SP], 0x80);
}

/// `func_8001723C(m, a, b, c)` (a rotation from three angles in degrees,
/// **guess**: Euler angles, into a 4x4's upper 3x3): with the floats `a`,
/// `b`, `c` in `a1`..`a3` and `(s1, c1)`, `(s2, c2)`, `(s3, c3)` their sines
/// and cosines ([`func_80014CC0`](crate::math::func_80014CC0), into the
/// frame, re-read for each use), the rows at `m + 0x10 i`:
/// - `m[0][0] = c1*c3 - (s1*s3)*s2`, `m[0][1] = (c1*s3)*s2 + s1*c3`,
///   `m[0][2] = (-s3)*c2`;
/// - `m[1][0] = (-s1)*c2`, `m[1][1] = c1*c2`, `m[1][2] = s2`;
/// - `m[2][0] = (s1*c3)*s2 + c1*s3`, `m[2][1] = s1*s3 - (c1*c3)*s2`,
///   `m[2][2] = c3*c2`;
///
/// stored in that order (`[2][2]` last), nothing fused. The fourth column
/// and row are left as they are.
///
/// Frame (`sp - 0x40`): `ra` at `+0x14`; `m` spilled to its home slot
/// `+0x40` and re-read, `b`, `c` to `+0x48`, `+0x4C` (each passed in `f12`
/// from there); `(s1, c1)` at `+0x3C`/`+0x38`, `(s2, c2)` at `+0x34`/`+0x30`,
/// `(s3, c3)` at `+0x2C`/`+0x28`. Leaves `a0 = m`, `a1`, `a2` the last
/// callee's pointers, `f0 = c1*c3`, `f2 = s1*s3`, `f12 = c1*s3`, `f14 =
/// s1*c3`, `f4`..`f10` from the last entries, and the callees' registers.
///
/// Domain: the callees' (finite angles); `m` not overlapping the frame.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8001723C(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    let f = &mut ctx.fpr;
    g[SP] = addu(g[SP], (-0x40i64) as u64);
    sw(m, g[SP], 0x14, g[RA]);
    sw(m, g[SP], 0x48, g[A2]);
    f[12].set_u32l(g[A1] as u32);
    sw(m, g[SP], 0x4C, g[A3]);
    g[A1] = addu(g[SP], 0x3C);
    g[A2] = addu(g[SP], 0x38);
    sw(m, g[SP], 0x40, g[A0]);
    call(imports::func_80014CC0, m, ctx);
    let g = &mut ctx.gpr;
    let f = &mut ctx.fpr;
    f[12].set_u32l(lw(m, g[SP], 0x48) as u32);
    g[A1] = addu(g[SP], 0x34);
    g[A2] = addu(g[SP], 0x30);
    call(imports::func_80014CC0, m, ctx);
    let g = &mut ctx.gpr;
    let f = &mut ctx.fpr;
    f[12].set_u32l(lw(m, g[SP], 0x4C) as u32);
    g[A1] = addu(g[SP], 0x2C);
    g[A2] = addu(g[SP], 0x28);
    call(imports::func_80014CC0, m, ctx);
    let g = &mut ctx.gpr;
    let f = &mut ctx.fpr;
    f[4].set_u32l(lw(m, g[SP], 0x38) as u32);
    f[6].set_u32l(lw(m, g[SP], 0x28) as u32);
    f[8].set_u32l(lw(m, g[SP], 0x2C) as u32);
    f[10].set_u32l(lw(m, g[SP], 0x3C) as u32);
    f[0].set_fl(f[4].fl() * f[6].fl());
    g[A0] = lw(m, g[SP], 0x40);
    f[12].set_fl(f[4].fl() * f[8].fl());
    f[4].set_u32l(lw(m, g[SP], 0x34) as u32);
    f[14].set_fl(f[10].fl() * f[6].fl());
    f[2].set_fl(f[10].fl() * f[8].fl());
    f[6].set_fl(f[2].fl() * f[4].fl());
    f[10].set_fl(f[0].fl() - f[6].fl());
    sw(m, g[A0], 0, u64::from(f[10].u32l()));
    f[8].set_u32l(lw(m, g[SP], 0x34) as u32);
    f[4].set_fl(f[12].fl() * f[8].fl());
    f[6].set_fl(f[4].fl() + f[14].fl());
    sw(m, g[A0], 4, u64::from(f[6].u32l()));
    f[10].set_u32l(lw(m, g[SP], 0x2C) as u32);
    f[4].set_u32l(lw(m, g[SP], 0x30) as u32);
    f[8].set_fl(-f[10].fl());
    f[6].set_fl(f[8].fl() * f[4].fl());
    sw(m, g[A0], 8, u64::from(f[6].u32l()));
    f[10].set_u32l(lw(m, g[SP], 0x3C) as u32);
    f[4].set_u32l(lw(m, g[SP], 0x30) as u32);
    f[8].set_fl(-f[10].fl());
    f[6].set_fl(f[8].fl() * f[4].fl());
    sw(m, g[A0], 0x10, u64::from(f[6].u32l()));
    f[8].set_u32l(lw(m, g[SP], 0x30) as u32);
    f[10].set_u32l(lw(m, g[SP], 0x38) as u32);
    f[4].set_fl(f[10].fl() * f[8].fl());
    sw(m, g[A0], 0x14, u64::from(f[4].u32l()));
    f[6].set_u32l(lw(m, g[SP], 0x34) as u32);
    sw(m, g[A0], 0x18, u64::from(f[6].u32l()));
    f[10].set_u32l(lw(m, g[SP], 0x34) as u32);
    f[8].set_fl(f[14].fl() * f[10].fl());
    f[4].set_fl(f[8].fl() + f[12].fl());
    sw(m, g[A0], 0x20, u64::from(f[4].u32l()));
    f[6].set_u32l(lw(m, g[SP], 0x34) as u32);
    f[10].set_fl(f[0].fl() * f[6].fl());
    f[8].set_fl(f[2].fl() - f[10].fl());
    sw(m, g[A0], 0x24, u64::from(f[8].u32l()));
    f[6].set_u32l(lw(m, g[SP], 0x30) as u32);
    f[4].set_u32l(lw(m, g[SP], 0x28) as u32);
    f[10].set_fl(f[4].fl() * f[6].fl());
    sw(m, g[A0], 0x28, u64::from(f[10].u32l()));
    g[RA] = lw(m, g[SP], 0x14);
    g[SP] = addu(g[SP], 0x40);
}

/// `func_8001734C(m, a, b, c)` (the same rotation as [`func_8001723C`],
/// into a packed 3x3): the nine entries at `m + 0xC i + 4 j` instead of `m
/// + 0x10 i + 4 j`, computed and stored in the same order.
///
/// Frame and leftovers as [`func_8001723C`]'s.
///
/// Domain: the callees' (finite angles); `m` not overlapping the frame.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8001734C(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    let f = &mut ctx.fpr;
    g[SP] = addu(g[SP], (-0x40i64) as u64);
    sw(m, g[SP], 0x14, g[RA]);
    sw(m, g[SP], 0x48, g[A2]);
    f[12].set_u32l(g[A1] as u32);
    sw(m, g[SP], 0x4C, g[A3]);
    g[A1] = addu(g[SP], 0x3C);
    g[A2] = addu(g[SP], 0x38);
    sw(m, g[SP], 0x40, g[A0]);
    call(imports::func_80014CC0, m, ctx);
    let g = &mut ctx.gpr;
    let f = &mut ctx.fpr;
    f[12].set_u32l(lw(m, g[SP], 0x48) as u32);
    g[A1] = addu(g[SP], 0x34);
    g[A2] = addu(g[SP], 0x30);
    call(imports::func_80014CC0, m, ctx);
    let g = &mut ctx.gpr;
    let f = &mut ctx.fpr;
    f[12].set_u32l(lw(m, g[SP], 0x4C) as u32);
    g[A1] = addu(g[SP], 0x2C);
    g[A2] = addu(g[SP], 0x28);
    call(imports::func_80014CC0, m, ctx);
    let g = &mut ctx.gpr;
    let f = &mut ctx.fpr;
    f[4].set_u32l(lw(m, g[SP], 0x38) as u32);
    f[6].set_u32l(lw(m, g[SP], 0x28) as u32);
    f[8].set_u32l(lw(m, g[SP], 0x2C) as u32);
    f[10].set_u32l(lw(m, g[SP], 0x3C) as u32);
    f[0].set_fl(f[4].fl() * f[6].fl());
    g[A0] = lw(m, g[SP], 0x40);
    f[12].set_fl(f[4].fl() * f[8].fl());
    f[4].set_u32l(lw(m, g[SP], 0x34) as u32);
    f[14].set_fl(f[10].fl() * f[6].fl());
    f[2].set_fl(f[10].fl() * f[8].fl());
    f[6].set_fl(f[2].fl() * f[4].fl());
    f[10].set_fl(f[0].fl() - f[6].fl());
    sw(m, g[A0], 0, u64::from(f[10].u32l()));
    f[8].set_u32l(lw(m, g[SP], 0x34) as u32);
    f[4].set_fl(f[12].fl() * f[8].fl());
    f[6].set_fl(f[4].fl() + f[14].fl());
    sw(m, g[A0], 4, u64::from(f[6].u32l()));
    f[10].set_u32l(lw(m, g[SP], 0x2C) as u32);
    f[4].set_u32l(lw(m, g[SP], 0x30) as u32);
    f[8].set_fl(-f[10].fl());
    f[6].set_fl(f[8].fl() * f[4].fl());
    sw(m, g[A0], 8, u64::from(f[6].u32l()));
    f[10].set_u32l(lw(m, g[SP], 0x3C) as u32);
    f[4].set_u32l(lw(m, g[SP], 0x30) as u32);
    f[8].set_fl(-f[10].fl());
    f[6].set_fl(f[8].fl() * f[4].fl());
    sw(m, g[A0], 0xC, u64::from(f[6].u32l()));
    f[8].set_u32l(lw(m, g[SP], 0x30) as u32);
    f[10].set_u32l(lw(m, g[SP], 0x38) as u32);
    f[4].set_fl(f[10].fl() * f[8].fl());
    sw(m, g[A0], 0x10, u64::from(f[4].u32l()));
    f[6].set_u32l(lw(m, g[SP], 0x34) as u32);
    sw(m, g[A0], 0x14, u64::from(f[6].u32l()));
    f[10].set_u32l(lw(m, g[SP], 0x34) as u32);
    f[8].set_fl(f[14].fl() * f[10].fl());
    f[4].set_fl(f[8].fl() + f[12].fl());
    sw(m, g[A0], 0x18, u64::from(f[4].u32l()));
    f[6].set_u32l(lw(m, g[SP], 0x34) as u32);
    f[10].set_fl(f[0].fl() * f[6].fl());
    f[8].set_fl(f[2].fl() - f[10].fl());
    sw(m, g[A0], 0x1C, u64::from(f[8].u32l()));
    f[6].set_u32l(lw(m, g[SP], 0x30) as u32);
    f[4].set_u32l(lw(m, g[SP], 0x28) as u32);
    f[10].set_fl(f[4].fl() * f[6].fl());
    sw(m, g[A0], 0x20, u64::from(f[10].u32l()));
    g[RA] = lw(m, g[SP], 0x14);
    g[SP] = addu(g[SP], 0x40);
}

/// `func_8001745C(m, a, b, c)` (a 4x4 rotation from three angles): the
/// translation row `m + 0x30..0x38` and the fourth column (`+0xC`, `+0x1C`,
/// `+0x2C`) set to 0.0 and `[3][3]` (`+0x3C`) to 1.0, in that order, then
/// the upper 3x3 by [`func_8001723C`]`(m, a, b, c)` (the floats in
/// `a1`..`a3`, passed on as they came).
///
/// Frame (`sp - 0x18`): `ra` at `+0x14`; `c` spilled to its home slot
/// `+0x24` and re-read into `a3` for the call. Leaves `a1`, `a2`
/// sign-extended from their low words (through `f12`, `f14`), and the
/// callee's registers.
///
/// Domain: the callee's (finite angles); `m` not overlapping the frames.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8001745C(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    let f = &mut ctx.fpr;
    g[SP] = addu(g[SP], (-0x18i64) as u64);
    f[0].set_u32l(0);
    sw(m, g[SP], 0x14, g[RA]);
    sw(m, g[SP], 0x24, g[A3]);
    g[AT] = li(0x3F80_0000);
    f[12].set_u32l(g[A1] as u32);
    f[14].set_u32l(g[A2] as u32);
    f[4].set_u32l(g[AT] as u32);
    for off in [0x30, 0x34, 0x38, 0xC, 0x1C, 0x2C] {
        sw(m, g[A0], off, u64::from(f[0].u32l()));
    }
    g[A1] = s32(f[12].u32l());
    g[A2] = s32(f[14].u32l());
    sw(m, g[A0], 0x3C, u64::from(f[4].u32l()));
    g[A3] = lw(m, g[SP], 0x24);
    call(imports::func_8001723C, m, ctx);
    let g = &mut ctx.gpr;
    g[RA] = lw(m, g[SP], 0x14);
    g[SP] = addu(g[SP], 0x18);
}

/// `func_800174B8(m, v)` (a 4x4 from a position and three angles): `v`
/// holds six floats, the translation `v[0..3]` and the angles `v[3..6]`.
/// Each of `v[0]`, `v[1]` is loaded just before its store to `m + 0x30`,
/// `+0x34`; then `v[2]` is loaded, the fourth column (`+0xC`, `+0x1C`,
/// `+0x2C`) set to 0.0, `[3][3]` (`+0x3C`) to 1.0 and `v[2]` stored at
/// `+0x38`; then the angle words `v[5]`, `v[4]`, `v[3]` are read (in that
/// order, after the stores) into `a3`, `a2`, `a1` for [`func_8001723C`]`(m,
/// v[3], v[4], v[5])`, the upper 3x3. Bits are copied; `v` may overlap `m`.
///
/// Frame (`sp - 0x20`): `ra` at `+0x1C`, `s0` at `+0x18` (`s0 = v` across
/// the call, then restored sign-extended from its low word). Leaves the
/// callee's registers.
///
/// Domain: the callee's (finite angles); `m` and `v` not overlapping the
/// frames.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_800174B8(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    let f = &mut ctx.fpr;
    g[SP] = addu(g[SP], (-0x20i64) as u64);
    sw(m, g[SP], 0x1C, g[RA]);
    sw(m, g[SP], 0x18, g[S0]);
    f[4].set_u32l(lw(m, g[A1], 0) as u32);
    f[0].set_u32l(0);
    g[AT] = li(0x3F80_0000);
    sw(m, g[A0], 0x30, u64::from(f[4].u32l()));
    f[6].set_u32l(lw(m, g[A1], 4) as u32);
    f[10].set_u32l(g[AT] as u32);
    g[S0] = g[A1];
    sw(m, g[A0], 0x34, u64::from(f[6].u32l()));
    f[8].set_u32l(lw(m, g[A1], 8) as u32);
    sw(m, g[A0], 0xC, u64::from(f[0].u32l()));
    sw(m, g[A0], 0x1C, u64::from(f[0].u32l()));
    sw(m, g[A0], 0x2C, u64::from(f[0].u32l()));
    sw(m, g[A0], 0x3C, u64::from(f[10].u32l()));
    sw(m, g[A0], 0x38, u64::from(f[8].u32l()));
    g[A3] = lw(m, g[S0], 0x14);
    g[A2] = lw(m, g[S0], 0x10);
    g[A1] = lw(m, g[A1], 0xC);
    call(imports::func_8001723C, m, ctx);
    let g = &mut ctx.gpr;
    g[RA] = lw(m, g[SP], 0x1C);
    g[S0] = lw(m, g[SP], 0x18);
    g[SP] = addu(g[SP], 0x20);
}

/// `func_80017520(m, x, y, z)` (4x4 scale matrix): `m` = diag(`x`, `y`, `z`,
/// 1) with the floats in `a1`, `a2`, `a3` (`z` through its spill `[sp +
/// 0xC]`), row-major. Stores zeros at `+4..+0x24` (off the diagonal), `x`,
/// `y`, the zeros at `+0x2C..+0x38`, `z`, then 1.0 at `+0x3C`. Bits are
/// copied, NaNs included.
///
/// Leaves `f0 = 0.0`, `f12 = x`, `f14 = y`, `f4 = z`, `f6 = 1.0`, `at =
/// 0x3F800000`.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80017520(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    let f = &mut ctx.fpr;
    f[0].set_u32l(0 as u32);
    sw(m, g[SP], 0xC, g[A3]);
    f[12].set_u32l(g[A1] as u32);
    f[14].set_u32l(g[A2] as u32);
    sw(m, g[A0], 4, u64::from(f[0].u32l()));
    sw(m, g[A0], 8, u64::from(f[0].u32l()));
    sw(m, g[A0], 0xC, u64::from(f[0].u32l()));
    sw(m, g[A0], 0x10, u64::from(f[0].u32l()));
    sw(m, g[A0], 0x18, u64::from(f[0].u32l()));
    sw(m, g[A0], 0x1C, u64::from(f[0].u32l()));
    sw(m, g[A0], 0x20, u64::from(f[0].u32l()));
    sw(m, g[A0], 0x24, u64::from(f[0].u32l()));
    sw(m, g[A0], 0, u64::from(f[12].u32l()));
    sw(m, g[A0], 0x14, u64::from(f[14].u32l()));
    f[4].set_u32l(lw(m, g[SP], 0xC) as u32);
    g[AT] = li(0x3F80_0000);
    f[6].set_u32l(g[AT] as u32);
    sw(m, g[A0], 0x2C, u64::from(f[0].u32l()));
    sw(m, g[A0], 0x30, u64::from(f[0].u32l()));
    sw(m, g[A0], 0x34, u64::from(f[0].u32l()));
    sw(m, g[A0], 0x38, u64::from(f[0].u32l()));
    sw(m, g[A0], 0x28, u64::from(f[4].u32l()));
    sw(m, g[A0], 0x3C, u64::from(f[6].u32l()));
}

/// `func_80017580(m, x, y, z)` (4x4 translation matrix): `m` = identity
/// with the translation row `+0x30..+0x38 = (x, y, z)` (floats in `a1`,
/// `a2`, `a3`, `z` through its spill). Zeros first, then the diagonal ones,
/// `x`, `y`, 1.0 at `+0x3C` and `z` last.
///
/// Leaves `f2 = 0.0`, `f0 = 1.0`, `f12 = x`, `f14 = y`, `f4 = z`, `at =
/// 0x3F800000`.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80017580(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    let f = &mut ctx.fpr;
    sw(m, g[SP], 0xC, g[A3]);
    f[2].set_u32l(0 as u32);
    g[AT] = li(0x3F80_0000);
    f[0].set_u32l(g[AT] as u32);
    f[12].set_u32l(g[A1] as u32);
    f[14].set_u32l(g[A2] as u32);
    sw(m, g[A0], 4, u64::from(f[2].u32l()));
    sw(m, g[A0], 8, u64::from(f[2].u32l()));
    sw(m, g[A0], 0xC, u64::from(f[2].u32l()));
    sw(m, g[A0], 0x10, u64::from(f[2].u32l()));
    sw(m, g[A0], 0x18, u64::from(f[2].u32l()));
    sw(m, g[A0], 0x1C, u64::from(f[2].u32l()));
    sw(m, g[A0], 0x20, u64::from(f[2].u32l()));
    sw(m, g[A0], 0x24, u64::from(f[2].u32l()));
    sw(m, g[A0], 0x2C, u64::from(f[2].u32l()));
    sw(m, g[A0], 0, u64::from(f[0].u32l()));
    sw(m, g[A0], 0x14, u64::from(f[0].u32l()));
    sw(m, g[A0], 0x28, u64::from(f[0].u32l()));
    sw(m, g[A0], 0x30, u64::from(f[12].u32l()));
    sw(m, g[A0], 0x34, u64::from(f[14].u32l()));
    f[4].set_u32l(lw(m, g[SP], 0xC) as u32);
    sw(m, g[A0], 0x3C, u64::from(f[0].u32l()));
    sw(m, g[A0], 0x38, u64::from(f[4].u32l()));
}

/// `func_800175E0(m, a, x, y, z)` (a rotation by `a` degrees about the
/// axis `(x, y, z)`, **guess**: assumed of unit length): the floats `a`,
/// `x`, `y` in `a1`..`a3`, `z` on the stack. With `(s, c)` =
/// [`func_80014CC0`](crate::math::func_80014CC0)`(a)` (into the frame, re-read
/// for each use), into the 4x4 at `m` (rows at `m + 0x10 i`):
/// - if `K1 <= z` (`K1` the float at `0x800A8810`): the rotation about +z,
///   `[0] = (c, s, 0)`, `[1] = (-s, c, 0)`, `[2] = (0, 0, 1.0)`;
/// - else if `z <= K2` (`0x800A8814`): about -z, `[0] = (c, -s, 0)`, `[1] =
///   (s, c, 0)`, `[2] = (0, 0, 1.0)`;
/// - otherwise, with `t = 1 - c`, `xx = x*x`, `yy = y*y` and `q = (1 - xx) -
///   yy` (z squared, from the unit length): `[0][0] = ((c*xx)*q + c*yy) / (1
///   - q) + xx`, `[1][1] = ((c*yy)*q + c*xx) / (1 - q) + yy`, `[2][2] = (q +
///   c*xx) + c*yy`, and with `sx = s*x`, `sy = s*y`, `sz
///   = s*z`: `[0][1] = t*(x*y) + sz`, `[1][0] = t*(x*y) - sz`, `[0][2] =
///   t*(z*x) - sy`, `[2][0] = t*(z*x) + sy`, `[1][2] = t*(z*y) + sx`, `[2][1]
///   = t*(z*y) - sx` (sums in the order written, nothing fused);
///
/// then in every case the fourth column `[i][3] = 0` (`i < 3`), the
/// translation row `(0, 0, 0)` and `[3][3] = 1.0`.
///
/// Frame (`sp - 0x70`): `f20` (64-bit, `= y` meanwhile) at `+0x10`, `ra`
/// at `+0x1C`, restored; `m` spilled to its home slot `+0x70` and re-read,
/// `x` to `+0x78`; `s`, `c` at `+0x68`, `+0x6C`; on the general path `t` at
/// `+0x64`, `sx`, `sy`, `sz` at `+0x54`, `+0x50`, `+0x4C`, `yy` at `+0x30`,
/// `c*yy` at `+0x38`, `c*xx` at `+0x34`, `1 - q` at `+0x28`. Leaves `a0 =
/// m`, `at = 1.0`, `f0 = 0.0`, `f8 = 1.0`, `f12`, `f14`, `f18` the path's
/// (`t`, `x`, `z` on the general path), `f2`..`f16` its temporaries, and the
/// callee's registers.
///
/// Domain: the callee's (a finite angle); `z` any on the special paths (only
/// compared), otherwise `x`, `y`, `z` and every intermediate not NaN as an
/// operand.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_800175E0(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    let f = &mut ctx.fpr;
    g[SP] = addu(g[SP], (-0x70i64) as u64);
    f[14].set_u32l(g[A2] as u32);
    sd(m, g[SP], 0x10, f[20].u64);
    f[20].set_u32l(g[A3] as u32);
    sw(m, g[SP], 0x1C, g[RA]);
    f[12].set_u32l(g[A1] as u32);
    g[A1] = addu(g[SP], 0x68);
    g[A2] = addu(g[SP], 0x6C);
    sw(m, g[SP], 0x70, g[A0]);
    sw(m, g[SP], 0x78, u64::from(f[14].u32l()));
    call(imports::func_80014CC0, m, ctx);
    let g = &mut ctx.gpr;
    let f = &mut ctx.fpr;
    g[AT] = li(0x800B_0000);
    f[18].set_u32l(lw(m, g[SP], 0x80) as u32);
    f[4].set_u32l(lw(m, g[AT], -0x77F0) as u32);
    g[A0] = lw(m, g[SP], 0x70);
    f[14].set_u32l(lw(m, g[SP], 0x78) as u32);
    let up = f[4].fl() <= f[18].fl();
    f[6].set_u32l(lw(m, g[SP], 0x6C) as u32);
    g[AT] = li(0x800B_0000);
    if up {
        // About +z.
        sw(m, g[A0], 0, u64::from(f[6].u32l()));
        f[8].set_u32l(lw(m, g[SP], 0x6C) as u32);
        f[0].set_u32l(0);
        g[AT] = li(0x3F80_0000);
        sw(m, g[A0], 0x14, u64::from(f[8].u32l()));
        f[10].set_u32l(lw(m, g[SP], 0x68) as u32);
        f[8].set_u32l(g[AT] as u32);
        sw(m, g[A0], 4, u64::from(f[10].u32l()));
        f[4].set_u32l(lw(m, g[SP], 0x68) as u32);
        sw(m, g[A0], 8, u64::from(f[0].u32l()));
        sw(m, g[A0], 0x18, u64::from(f[0].u32l()));
        f[6].set_fl(-f[4].fl());
        sw(m, g[A0], 0x20, u64::from(f[0].u32l()));
        sw(m, g[A0], 0x10, u64::from(f[6].u32l()));
        sw(m, g[A0], 0x24, u64::from(f[0].u32l()));
        sw(m, g[A0], 0x28, u64::from(f[8].u32l()));
    } else {
        f[10].set_u32l(lw(m, g[AT], -0x77EC) as u32);
        f[4].set_u32l(lw(m, g[SP], 0x6C) as u32);
        g[AT] = li(0x3F80_0000);
        let down = f[18].fl() <= f[10].fl();
        f[10].set_u32l(lw(m, g[SP], 0x6C) as u32);
        if down {
            // About -z.
            sw(m, g[A0], 0, u64::from(f[4].u32l()));
            f[6].set_u32l(lw(m, g[SP], 0x6C) as u32);
            f[0].set_u32l(0);
            g[AT] = li(0x3F80_0000);
            sw(m, g[A0], 0x14, u64::from(f[6].u32l()));
            f[8].set_u32l(lw(m, g[SP], 0x68) as u32);
            f[6].set_u32l(g[AT] as u32);
            f[10].set_fl(-f[8].fl());
            sw(m, g[A0], 4, u64::from(f[10].u32l()));
            f[4].set_u32l(lw(m, g[SP], 0x68) as u32);
            sw(m, g[A0], 8, u64::from(f[0].u32l()));
            sw(m, g[A0], 0x18, u64::from(f[0].u32l()));
            sw(m, g[A0], 0x20, u64::from(f[0].u32l()));
            sw(m, g[A0], 0x24, u64::from(f[0].u32l()));
            sw(m, g[A0], 0x28, u64::from(f[6].u32l()));
            sw(m, g[A0], 0x10, u64::from(f[4].u32l()));
        } else {
            // A general axis.
            f[8].set_u32l(g[AT] as u32);
            f[6].set_u32l(lw(m, g[SP], 0x68) as u32);
            f[4].set_fl(f[8].fl() - f[10].fl());
            f[8].set_fl(f[6].fl() * f[14].fl());
            sw(m, g[SP], 0x64, u64::from(f[4].u32l()));
            f[4].set_fl(f[6].fl() * f[20].fl());
            sw(m, g[SP], 0x54, u64::from(f[8].u32l()));
            f[8].set_fl(f[6].fl() * f[18].fl());
            sw(m, g[SP], 0x50, u64::from(f[4].u32l()));
            f[4].set_fl(f[20].fl() * f[20].fl());
            sw(m, g[SP], 0x4C, u64::from(f[8].u32l()));
            f[8].set_u32l(g[AT] as u32);
            sw(m, g[SP], 0x30, u64::from(f[4].u32l()));
            f[6].set_u32l(lw(m, g[SP], 0x30) as u32);
            f[2].set_fl(f[10].fl() * f[6].fl());
            f[0].set_fl(f[14].fl() * f[14].fl());
            sw(m, g[SP], 0x38, u64::from(f[2].u32l()));
            f[4].set_fl(f[8].fl() - f[0].fl());
            f[12].set_fl(f[10].fl() * f[0].fl());
            f[10].set_u32l(g[AT] as u32);
            f[16].set_fl(f[4].fl() - f[6].fl());
            sw(m, g[SP], 0x34, u64::from(f[12].u32l()));
            f[4].set_fl(f[12].fl() * f[16].fl());
            f[8].set_fl(f[10].fl() - f[16].fl());
            sw(m, g[SP], 0x28, u64::from(f[8].u32l()));
            f[6].set_fl(f[4].fl() + f[2].fl());
            f[10].set_fl(f[6].fl() / f[8].fl());
            f[4].set_fl(f[10].fl() + f[0].fl());
            sw(m, g[A0], 0, u64::from(f[4].u32l()));
            f[6].set_u32l(lw(m, g[SP], 0x38) as u32);
            f[10].set_u32l(lw(m, g[SP], 0x34) as u32);
            f[12].set_u32l(lw(m, g[SP], 0x64) as u32);
            f[8].set_fl(f[6].fl() * f[16].fl());
            f[6].set_u32l(lw(m, g[SP], 0x28) as u32);
            f[4].set_fl(f[8].fl() + f[10].fl());
            f[10].set_u32l(lw(m, g[SP], 0x30) as u32);
            f[8].set_fl(f[4].fl() / f[6].fl());
            f[4].set_fl(f[8].fl() + f[10].fl());
            sw(m, g[A0], 0x14, u64::from(f[4].u32l()));
            f[6].set_u32l(lw(m, g[SP], 0x34) as u32);
            f[10].set_u32l(lw(m, g[SP], 0x38) as u32);
            f[8].set_fl(f[16].fl() + f[6].fl());
            f[6].set_fl(f[14].fl() * f[20].fl());
            f[4].set_fl(f[8].fl() + f[10].fl());
            f[0].set_fl(f[12].fl() * f[6].fl());
            sw(m, g[A0], 0x28, u64::from(f[4].u32l()));
            f[8].set_u32l(lw(m, g[SP], 0x4C) as u32);
            f[10].set_fl(f[0].fl() + f[8].fl());
            f[8].set_fl(f[18].fl() * f[14].fl());
            sw(m, g[A0], 4, u64::from(f[10].u32l()));
            f[4].set_u32l(lw(m, g[SP], 0x4C) as u32);
            f[6].set_fl(f[0].fl() - f[4].fl());
            f[2].set_fl(f[12].fl() * f[8].fl());
            sw(m, g[A0], 0x10, u64::from(f[6].u32l()));
            f[6].set_fl(f[18].fl() * f[20].fl());
            f[10].set_u32l(lw(m, g[SP], 0x50) as u32);
            f[4].set_fl(f[2].fl() - f[10].fl());
            f[0].set_fl(f[12].fl() * f[6].fl());
            sw(m, g[A0], 8, u64::from(f[4].u32l()));
            f[14].set_u32l(lw(m, g[SP], 0x54) as u32);
            f[8].set_fl(f[0].fl() + f[14].fl());
            f[6].set_fl(f[0].fl() - f[14].fl());
            sw(m, g[A0], 0x18, u64::from(f[8].u32l()));
            f[10].set_u32l(lw(m, g[SP], 0x50) as u32);
            f[0].set_u32l(0);
            sw(m, g[A0], 0x24, u64::from(f[6].u32l()));
            f[4].set_fl(f[2].fl() + f[10].fl());
            sw(m, g[A0], 0x20, u64::from(f[4].u32l()));
        }
    }
    g[AT] = li(0x3F80_0000);
    f[8].set_u32l(g[AT] as u32);
    sw(m, g[A0], 0x30, u64::from(f[0].u32l()));
    sw(m, g[A0], 0x34, u64::from(f[0].u32l()));
    sw(m, g[A0], 0x38, u64::from(f[0].u32l()));
    sw(m, g[A0], 0xC, u64::from(f[0].u32l()));
    sw(m, g[A0], 0x1C, u64::from(f[0].u32l()));
    sw(m, g[A0], 0x2C, u64::from(f[0].u32l()));
    sw(m, g[A0], 0x3C, u64::from(f[8].u32l()));
    g[RA] = lw(m, g[SP], 0x1C);
    f[20].u64 = ld(m, g[SP], 0x10);
    g[SP] = addu(g[SP], 0x70);
}

/// `func_80017824(out, a, x, y, z, b)` (a matrix rotated about an axis,
/// rotation first): `R` = [`func_800175E0`]`(R, a, x, y, z)` in the frame,
/// then `out = R * b` ([`func_80015724`]`(out, R, b)`). The floats `a`,
/// `x`, `y` are in `a1`..`a3` (passed on as they came), `z` and the matrix
/// `b` are the stack arguments `sp + 0x10`, `+0x14`.
///
/// Frame (`sp - 0x60`): `ra` at `+0x1C`; `R` at `+0x20..+0x5F`; `z` copied
/// to `+0x10` as the callee's stack argument; `out` spilled to its home
/// slot `+0x60` and re-read, `y` to `+0x6C`. Leaves `a1`, `a2`
/// sign-extended from their low words before the first call, then the
/// callees' registers.
///
/// Domain: the callees' (a finite angle, a usable axis, products and sums
/// not NaN); `out` and `b` not overlapping the frames (`out` may be `b`).
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80017824(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    let f = &mut ctx.fpr;
    g[SP] = addu(g[SP], (-0x60i64) as u64);
    f[12].set_u32l(g[A1] as u32);
    f[14].set_u32l(g[A2] as u32);
    f[4].set_u32l(lw(m, g[SP], 0x70) as u32);
    sw(m, g[SP], 0x1C, g[RA]);
    sw(m, g[SP], 0x60, g[A0]);
    g[A1] = s32(f[12].u32l());
    g[A2] = s32(f[14].u32l());
    sw(m, g[SP], 0x6C, g[A3]);
    g[A0] = addu(g[SP], 0x20);
    sw(m, g[SP], 0x10, u64::from(f[4].u32l()));
    call(imports::func_800175E0, m, ctx);
    let g = &mut ctx.gpr;
    g[A0] = lw(m, g[SP], 0x60);
    g[A1] = addu(g[SP], 0x20);
    g[A2] = lw(m, g[SP], 0x74);
    call(imports::func_80015724, m, ctx);
    let g = &mut ctx.gpr;
    g[RA] = lw(m, g[SP], 0x1C);
    g[SP] = addu(g[SP], 0x60);
}

/// `func_80017874(m)` (4x4 identity): the twelve off-diagonal words = 0.0,
/// then the four diagonal ones = 1.0.
///
/// Leaves `f2 = 0.0`, `f0 = 1.0`, `at = 0x3F800000`.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80017874(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    let f = &mut ctx.fpr;
    f[2].set_u32l(0 as u32);
    g[AT] = li(0x3F80_0000);
    f[0].set_u32l(g[AT] as u32);
    sw(m, g[A0], 4, u64::from(f[2].u32l()));
    sw(m, g[A0], 8, u64::from(f[2].u32l()));
    sw(m, g[A0], 0xC, u64::from(f[2].u32l()));
    sw(m, g[A0], 0x10, u64::from(f[2].u32l()));
    sw(m, g[A0], 0x18, u64::from(f[2].u32l()));
    sw(m, g[A0], 0x1C, u64::from(f[2].u32l()));
    sw(m, g[A0], 0x20, u64::from(f[2].u32l()));
    sw(m, g[A0], 0x24, u64::from(f[2].u32l()));
    sw(m, g[A0], 0x2C, u64::from(f[2].u32l()));
    sw(m, g[A0], 0x30, u64::from(f[2].u32l()));
    sw(m, g[A0], 0x34, u64::from(f[2].u32l()));
    sw(m, g[A0], 0x38, u64::from(f[2].u32l()));
    sw(m, g[A0], 0, u64::from(f[0].u32l()));
    sw(m, g[A0], 0x14, u64::from(f[0].u32l()));
    sw(m, g[A0], 0x28, u64::from(f[0].u32l()));
    sw(m, g[A0], 0x3C, u64::from(f[0].u32l()));
}

/// `func_800178C4(out, b, a, x, y, z)` (a matrix rotated about an axis,
/// rotation last): `R` = [`func_800175E0`]`(R, a, x, y, z)` in the frame,
/// then `out = b * R` ([`func_80015724`]`(out, b, R)`). The floats `a`, `x`
/// are in `a2`, `a3`, and `y`, `z` are the stack arguments `sp + 0x10`,
/// `+0x14`.
///
/// Frame (`sp - 0x60`): `ra` at `+0x1C`; `R` at `+0x20..+0x5F`; `z` copied
/// to `+0x10` as the callee's stack argument (`y` goes in `a3`); `out` and
/// `b` spilled to their home slots `+0x60`, `+0x64` and re-read. Leaves
/// `a1`, `a2` (`a`, `x`) sign-extended from their low words before the
/// first call, then the callees' registers.
///
/// Domain: the callees' (a finite angle, a usable axis, products and sums
/// not NaN); `out` and `b` not overlapping the frames (`out` may be `b`).
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_800178C4(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    let f = &mut ctx.fpr;
    g[SP] = addu(g[SP], (-0x60i64) as u64);
    f[12].set_u32l(g[A2] as u32);
    f[14].set_u32l(g[A3] as u32);
    f[4].set_u32l(lw(m, g[SP], 0x74) as u32);
    sw(m, g[SP], 0x64, g[A1]);
    sw(m, g[SP], 0x1C, g[RA]);
    sw(m, g[SP], 0x60, g[A0]);
    g[A1] = s32(f[12].u32l());
    g[A2] = s32(f[14].u32l());
    g[A0] = addu(g[SP], 0x20);
    g[A3] = lw(m, g[SP], 0x70);
    sw(m, g[SP], 0x10, u64::from(f[4].u32l()));
    call(imports::func_800175E0, m, ctx);
    let g = &mut ctx.gpr;
    g[A0] = lw(m, g[SP], 0x60);
    g[A1] = lw(m, g[SP], 0x64);
    g[A2] = addu(g[SP], 0x20);
    call(imports::func_80015724, m, ctx);
    let g = &mut ctx.gpr;
    g[RA] = lw(m, g[SP], 0x1C);
    g[SP] = addu(g[SP], 0x60);
}

/// `func_80017918(out, sx, sy, sz, m)` (row-scaled 4x4 matrix): `out` = `m`
/// (the fifth argument, `sp + 0x10`, loaded into `a1`) with row 0 times
/// `sx`, row 1 times `sy`, row 2 times `sz` (floats in `a1`..`a3`; `sz`
/// re-read from its spill `[sp + 0xC]` for each element), row 3 copied.
/// Element by element, each stored before the next is loaded.
///
/// Leaves `a1 = m`, `f12 = sx`, `f14 = sy`, and `f4`..`f18` from the last
/// elements.
///
/// Domain: canonical pointers to 64 bytes; the scales and the first three
/// rows not NaN (row 3 is copied bit for bit).
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80017918(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    let f = &mut ctx.fpr;
    f[12].set_u32l(g[A1] as u32);
    g[A1] = lw(m, g[SP], 0x10);
    sw(m, g[SP], 0xC, g[A3]);
    f[14].set_u32l(g[A2] as u32);
    f[4].set_u32l(lw(m, g[A1], 0) as u32);
    f[6].set_fl(f[4].fl() * f[12].fl());
    sw(m, g[A0], 0, u64::from(f[6].u32l()));
    f[8].set_u32l(lw(m, g[A1], 4) as u32);
    f[10].set_fl(f[8].fl() * f[12].fl());
    sw(m, g[A0], 4, u64::from(f[10].u32l()));
    f[16].set_u32l(lw(m, g[A1], 8) as u32);
    f[18].set_fl(f[16].fl() * f[12].fl());
    sw(m, g[A0], 8, u64::from(f[18].u32l()));
    f[4].set_u32l(lw(m, g[A1], 0xC) as u32);
    f[6].set_fl(f[4].fl() * f[12].fl());
    sw(m, g[A0], 0xC, u64::from(f[6].u32l()));
    f[8].set_u32l(lw(m, g[A1], 0x10) as u32);
    f[10].set_fl(f[8].fl() * f[14].fl());
    sw(m, g[A0], 0x10, u64::from(f[10].u32l()));
    f[16].set_u32l(lw(m, g[A1], 0x14) as u32);
    f[18].set_fl(f[16].fl() * f[14].fl());
    sw(m, g[A0], 0x14, u64::from(f[18].u32l()));
    f[4].set_u32l(lw(m, g[A1], 0x18) as u32);
    f[6].set_fl(f[4].fl() * f[14].fl());
    sw(m, g[A0], 0x18, u64::from(f[6].u32l()));
    f[8].set_u32l(lw(m, g[A1], 0x1C) as u32);
    f[10].set_fl(f[8].fl() * f[14].fl());
    sw(m, g[A0], 0x1C, u64::from(f[10].u32l()));
    f[18].set_u32l(lw(m, g[SP], 0xC) as u32);
    f[16].set_u32l(lw(m, g[A1], 0x20) as u32);
    f[4].set_fl(f[16].fl() * f[18].fl());
    sw(m, g[A0], 0x20, u64::from(f[4].u32l()));
    f[8].set_u32l(lw(m, g[SP], 0xC) as u32);
    f[6].set_u32l(lw(m, g[A1], 0x24) as u32);
    f[10].set_fl(f[6].fl() * f[8].fl());
    sw(m, g[A0], 0x24, u64::from(f[10].u32l()));
    f[18].set_u32l(lw(m, g[SP], 0xC) as u32);
    f[16].set_u32l(lw(m, g[A1], 0x28) as u32);
    f[4].set_fl(f[16].fl() * f[18].fl());
    sw(m, g[A0], 0x28, u64::from(f[4].u32l()));
    f[8].set_u32l(lw(m, g[SP], 0xC) as u32);
    f[6].set_u32l(lw(m, g[A1], 0x2C) as u32);
    f[10].set_fl(f[6].fl() * f[8].fl());
    sw(m, g[A0], 0x2C, u64::from(f[10].u32l()));
    f[16].set_u32l(lw(m, g[A1], 0x30) as u32);
    sw(m, g[A0], 0x30, u64::from(f[16].u32l()));
    f[18].set_u32l(lw(m, g[A1], 0x34) as u32);
    sw(m, g[A0], 0x34, u64::from(f[18].u32l()));
    f[4].set_u32l(lw(m, g[A1], 0x38) as u32);
    sw(m, g[A0], 0x38, u64::from(f[4].u32l()));
    f[6].set_u32l(lw(m, g[A1], 0x3C) as u32);
    sw(m, g[A0], 0x3C, u64::from(f[6].u32l()));
}

/// `func_800179EC(out, a, b, c)` (a triangle's plane, **guess**): with the
/// edges `u = b - a`, `v = c - b` (component by component into the
/// frame), `out` = `u x v` ([`func_80015538`](crate::math::func_80015538))
/// normalised ([`func_800154D0`](crate::math::func_800154D0)), then
/// `[out + 0xC] = a.z*n.z + (n.x*a.x + n.y*a.y)` with `n` = `out` re-read (in
/// that order, not fused): the plane `n . x = d` through `a`.
///
/// Frame (`sp - 0x48`): `ra`, `s1` (`= a`), `s0` (unchanged) at `+0x1C`,
/// `+0x18`, `+0x14`, restored sign-extended; `out` spilled to its home
/// slot `+0x48` and re-read; `u` at `+0x3C`, `v` at `+0x30`. Leaves `a0 =
/// out`, `f4`..`f18` from the sum and the callees' registers.
///
/// Domain: canonical pointers to 12 bytes (16 for `out`) not overlapping the
/// frame; the callees' domains; no NaN operand of the differences, the
/// products and the sums.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_800179EC(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    let f = &mut ctx.fpr;
    g[SP] = addu(g[SP], (-0x48i64) as u64);
    sw(m, g[SP], 0x1C, g[RA]);
    sw(m, g[SP], 0x18, g[S1]);
    sw(m, g[SP], 0x14, g[S0]);
    f[4].set_u32l(lw(m, g[A2], 0) as u32);
    f[6].set_u32l(lw(m, g[A1], 0) as u32);
    g[S1] = g[A1];
    f[8].set_fl(f[4].fl() - f[6].fl());
    sw(m, g[SP], 0x3C, u64::from(f[8].u32l()));
    f[10].set_u32l(lw(m, g[A2], 4) as u32);
    f[16].set_u32l(lw(m, g[A1], 4) as u32);
    f[18].set_fl(f[10].fl() - f[16].fl());
    sw(m, g[SP], 0x40, u64::from(f[18].u32l()));
    f[4].set_u32l(lw(m, g[A2], 8) as u32);
    f[6].set_u32l(lw(m, g[A1], 8) as u32);
    g[A1] = addu(g[SP], 0x3C);
    f[8].set_fl(f[4].fl() - f[6].fl());
    sw(m, g[SP], 0x44, u64::from(f[8].u32l()));
    f[16].set_u32l(lw(m, g[A2], 0) as u32);
    f[10].set_u32l(lw(m, g[A3], 0) as u32);
    f[18].set_fl(f[10].fl() - f[16].fl());
    sw(m, g[SP], 0x30, u64::from(f[18].u32l()));
    f[6].set_u32l(lw(m, g[A2], 4) as u32);
    f[4].set_u32l(lw(m, g[A3], 4) as u32);
    f[8].set_fl(f[4].fl() - f[6].fl());
    sw(m, g[SP], 0x34, u64::from(f[8].u32l()));
    f[16].set_u32l(lw(m, g[A2], 8) as u32);
    f[10].set_u32l(lw(m, g[A3], 8) as u32);
    sw(m, g[SP], 0x48, g[A0]);
    g[A2] = addu(g[SP], 0x30);
    f[18].set_fl(f[10].fl() - f[16].fl());
    sw(m, g[SP], 0x38, u64::from(f[18].u32l()));
    call(imports::func_80015538, m, ctx);
    let g = &mut ctx.gpr;
    g[A0] = lw(m, g[SP], 0x48);
    call(imports::func_800154D0, m, ctx);
    let g = &mut ctx.gpr;
    let f = &mut ctx.fpr;
    g[A0] = lw(m, g[SP], 0x48);
    f[6].set_u32l(lw(m, g[S1], 0) as u32);
    f[16].set_u32l(lw(m, g[S1], 4) as u32);
    f[4].set_u32l(lw(m, g[A0], 0) as u32);
    f[10].set_u32l(lw(m, g[A0], 4) as u32);
    f[8].set_fl(f[4].fl() * f[6].fl());
    f[6].set_u32l(lw(m, g[S1], 8) as u32);
    f[18].set_fl(f[10].fl() * f[16].fl());
    f[10].set_u32l(lw(m, g[A0], 8) as u32);
    f[16].set_fl(f[6].fl() * f[10].fl());
    f[4].set_fl(f[8].fl() + f[18].fl());
    f[8].set_fl(f[16].fl() + f[4].fl());
    sw(m, g[A0], 0xC, u64::from(f[8].u32l()));
    g[RA] = lw(m, g[SP], 0x1C);
    g[S1] = lw(m, g[SP], 0x18);
    g[S0] = lw(m, g[SP], 0x14);
    g[SP] = addu(g[SP], 0x48);
}

/// `func_80017AC0(out, n, p)` (a plane from a normal and a point,
/// **guess**): `out` = `n` (word by word), normalised
/// ([`func_800154D0`](crate::math::func_800154D0)), then `[out + 0xC] =
/// p.z*o.z + (o.x*p.x + o.y*p.y)` with `o` = `out` re-read (in that order,
/// not fused).
///
/// Frame (`sp - 0x18`): `ra` at `+0x14`; `out`, `p` spilled to their home
/// slots `+0x18`, `+0x20` and re-read. Leaves `a0 = out`, `a2 = p`, `f4`..`f18`
/// from the sum and the callee's registers.
///
/// Domain: canonical pointers (16 bytes for `out`, 12 for `n`, `p`); the
/// callee's domain; no NaN operand of the products and sums. `out` may
/// equal `n`; `p` is read after the normalisation (so an `out` over `p`
/// changes it first).
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80017AC0(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    let f = &mut ctx.fpr;
    g[SP] = addu(g[SP], (-0x18i64) as u64);
    sw(m, g[SP], 0x14, g[RA]);
    f[4].set_u32l(lw(m, g[A1], 0) as u32);
    sw(m, g[A0], 0, u64::from(f[4].u32l()));
    f[6].set_u32l(lw(m, g[A1], 4) as u32);
    sw(m, g[A0], 4, u64::from(f[6].u32l()));
    f[8].set_u32l(lw(m, g[A1], 8) as u32);
    sw(m, g[A0], 8, u64::from(f[8].u32l()));
    sw(m, g[SP], 0x20, g[A2]);
    sw(m, g[SP], 0x18, g[A0]);
    call(imports::func_800154D0, m, ctx);
    let g = &mut ctx.gpr;
    let f = &mut ctx.fpr;
    g[A0] = lw(m, g[SP], 0x18);
    g[A2] = lw(m, g[SP], 0x20);
    f[10].set_u32l(lw(m, g[A0], 0) as u32);
    f[16].set_u32l(lw(m, g[A2], 0) as u32);
    f[4].set_u32l(lw(m, g[A0], 4) as u32);
    f[6].set_u32l(lw(m, g[A2], 4) as u32);
    f[18].set_fl(f[10].fl() * f[16].fl());
    f[16].set_u32l(lw(m, g[A2], 8) as u32);
    f[8].set_fl(f[4].fl() * f[6].fl());
    f[4].set_u32l(lw(m, g[A0], 8) as u32);
    f[6].set_fl(f[16].fl() * f[4].fl());
    f[10].set_fl(f[18].fl() + f[8].fl());
    f[18].set_fl(f[6].fl() + f[10].fl());
    sw(m, g[A0], 0xC, u64::from(f[18].u32l()));
    g[RA] = lw(m, g[SP], 0x14);
    g[SP] = addu(g[SP], 0x18);
}

/// `func_800811C0(x)`: stores the double register pair `f12`/`f13` (all
/// 64 bits, as `sdc1`) at `0x800A6750`. Leaves `at = 0x800A0000`.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_800811C0(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[AT] = li(0x800A_0000);
    sd(m, g[AT], 0x6750, ctx.fpr[12].u64);
}

/// `func_80081680(x, n, scale, max)` (a shaped response, **guess**): all
/// floats but the int `n` (`x` in `f12`, `scale` in `a2`, `max` in `a3`,
/// spilled to its home slot `sp + 0xC` and read back). With `a = x` if `0
/// < x`, else `-x` (so `+0` counts as negative): `p = a` multiplied by `a`
/// another `n - 1` times (none for `n < 2`), then by `scale`, clamped to
/// at most `max` (a `<` compare); returns `f0 = p`, negated when `x` was
/// not positive.
///
/// Leaves `f12 = a`, `f14 = scale`, `f2 = p`, `f4 = 0.0`, `f6 = max`, `v0`
/// = 1 for a negated result, else 0, `at = (n < 2)` (or 1 after the loop),
/// `a1` = 1 after the loop (else `n`).
///
/// Domain: no NaN operands: `x` (negated when not positive), and the
/// products (e.g. `0 * inf`, whose NaN the negation would meet); `max`
/// is only compared.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80081680(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    let f = &mut ctx.fpr;
    f[4].set_u32l(0);
    f[14].set_u32l(g[A2] as u32);
    sw(m, g[SP], 0xC, g[A3]);
    let positive = f[4].fl() < f[12].fl();
    g[V0] = 1;
    g[AT] = slt(g[A1], 2);
    if positive {
        g[V0] = 0;
    } else {
        f[12].set_fl(-f[12].fl());
    }
    f[2].set_u32l(f[12].u32l());
    if g[AT] == 0 {
        g[A1] = addu(g[A1], u64::MAX);
        loop {
            f[2].set_fl(f[2].fl() * f[12].fl());
            g[AT] = slt(g[A1], 2);
            if g[AT] != 0 {
                break;
            }
            g[A1] = addu(g[A1], u64::MAX);
        }
    }
    f[2].set_fl(f[2].fl() * f[14].fl());
    f[6].set_u32l(lw(m, g[SP], 0xC) as u32);
    if f[6].fl() < f[2].fl() {
        f[2].set_u32l(f[6].u32l());
    }
    if g[V0] == 0 {
        f[0].set_u32l(f[2].u32l());
    } else {
        f[0].set_fl(-f[2].fl());
    }
}

/// `func_80081700(a, b)`: `f0 = 1 - r / (r + a)` with `r = b / K` (floats
/// `a`, `b` in `f12`, `f14`; `K` the float at `0x800ADCB0`).
///
/// Leaves `at = 0x3F800000`, `f2 = r`, `f4 = K`, `f6 = 1.0`, `f8 = r + a`,
/// `f10` the quotient.
///
/// Domain: no NaN operands (`a`, `b`, `K`, and the intermediates).
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80081700(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mem, ctx) = enter(rdram, ctx);
    let m = &mem;
    let g = &mut ctx.gpr;
    let f = &mut ctx.fpr;
    g[AT] = li(0x800B_0000);
    f[4].set_u32l(lw(m, g[AT], -0x2350) as u32);
    g[AT] = li(0x3F80_0000);
    f[6].set_u32l(g[AT] as u32);
    f[2].set_fl(f[14].fl() / f[4].fl());
    f[8].set_fl(f[2].fl() + f[12].fl());
    f[10].set_fl(f[2].fl() / f[8].fl());
    f[0].set_fl(f[6].fl() - f[10].fl());
}

/// `func_80081730(out, v, m)` (point times a 4x4 matrix, row vector, w =
/// 1): `out[j] = m[3][j] + ((m[0][j] * v.x + m[1][j] * v.y) + m[2][j] *
/// v.z)` for j = 0..3 (four outputs), each stored before the next is
/// computed, with `v` re-read for each (so `out == v` feeds the first
/// results into the later ones).
///
/// Leaves `f4`..`f18` from the last component.
///
/// Domain: canonical pointers (16, 12 and 64 bytes); `out` equal to `v` or
/// disjoint from it, and disjoint from `m`; no NaN operands.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80081730(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    let f = &mut ctx.fpr;
    // out[0]
    f[4].set_u32l(lw(m, g[A2], 0) as u32);
    f[6].set_u32l(lw(m, g[A1], 0) as u32);
    f[10].set_u32l(lw(m, g[A2], 0x10) as u32);
    f[16].set_u32l(lw(m, g[A1], 4) as u32);
    f[8].set_fl(f[4].fl() * f[6].fl());
    f[6].set_u32l(lw(m, g[A2], 0x20) as u32);
    f[18].set_fl(f[10].fl() * f[16].fl());
    f[10].set_u32l(lw(m, g[A1], 8) as u32);
    f[16].set_fl(f[6].fl() * f[10].fl());
    f[4].set_fl(f[8].fl() + f[18].fl());
    f[18].set_u32l(lw(m, g[A2], 0x30) as u32);
    f[8].set_fl(f[4].fl() + f[16].fl());
    f[6].set_fl(f[18].fl() + f[8].fl());
    sw(m, g[A0], 0, u64::from(f[6].u32l()));
    // out[1]
    f[4].set_u32l(lw(m, g[A1], 0) as u32);
    f[10].set_u32l(lw(m, g[A2], 4) as u32);
    f[8].set_u32l(lw(m, g[A1], 4) as u32);
    f[18].set_u32l(lw(m, g[A2], 0x14) as u32);
    f[16].set_fl(f[10].fl() * f[4].fl());
    f[4].set_u32l(lw(m, g[A2], 0x24) as u32);
    f[6].set_fl(f[18].fl() * f[8].fl());
    f[18].set_u32l(lw(m, g[A1], 8) as u32);
    f[8].set_fl(f[4].fl() * f[18].fl());
    f[10].set_fl(f[16].fl() + f[6].fl());
    f[6].set_u32l(lw(m, g[A2], 0x34) as u32);
    f[16].set_fl(f[10].fl() + f[8].fl());
    f[4].set_fl(f[6].fl() + f[16].fl());
    sw(m, g[A0], 4, u64::from(f[4].u32l()));
    // out[2]
    f[10].set_u32l(lw(m, g[A1], 0) as u32);
    f[18].set_u32l(lw(m, g[A2], 8) as u32);
    f[16].set_u32l(lw(m, g[A1], 4) as u32);
    f[6].set_u32l(lw(m, g[A2], 0x18) as u32);
    f[8].set_fl(f[18].fl() * f[10].fl());
    f[10].set_u32l(lw(m, g[A2], 0x28) as u32);
    f[4].set_fl(f[6].fl() * f[16].fl());
    f[6].set_u32l(lw(m, g[A1], 8) as u32);
    f[16].set_fl(f[10].fl() * f[6].fl());
    f[18].set_fl(f[8].fl() + f[4].fl());
    f[4].set_u32l(lw(m, g[A2], 0x38) as u32);
    f[8].set_fl(f[18].fl() + f[16].fl());
    f[10].set_fl(f[4].fl() + f[8].fl());
    sw(m, g[A0], 8, u64::from(f[10].u32l()));
    // out[3]
    f[18].set_u32l(lw(m, g[A1], 0) as u32);
    f[6].set_u32l(lw(m, g[A2], 0xC) as u32);
    f[8].set_u32l(lw(m, g[A1], 4) as u32);
    f[4].set_u32l(lw(m, g[A2], 0x1C) as u32);
    f[16].set_fl(f[6].fl() * f[18].fl());
    f[18].set_u32l(lw(m, g[A2], 0x2C) as u32);
    f[10].set_fl(f[4].fl() * f[8].fl());
    f[4].set_u32l(lw(m, g[A1], 8) as u32);
    f[8].set_fl(f[18].fl() * f[4].fl());
    f[6].set_fl(f[16].fl() + f[10].fl());
    f[10].set_u32l(lw(m, g[A2], 0x3C) as u32);
    f[16].set_fl(f[6].fl() + f[8].fl());
    f[18].set_fl(f[10].fl() + f[16].fl());
    sw(m, g[A0], 0xC, u64::from(f[18].u32l()));
}

/// `func_80081814(m, t, r, s)` (split a 4x4 into translation, rotation and
/// scale, **guess**): for each row `i < 3` of `m`, its length `l_i` =
/// [`func_800153C0`]`(m + 0x10 i)` goes to `s[i]`, and row `i` of `r` is
/// `m`'s row times `1 / l_i` (`r[i][3] = 0` stored before `r[i][2]`); then
/// `t` = `m`'s translation (the three floats at `m + 0x30`) and `r`'s row 3
/// = `(0, 0, 0, 1)`, `r[3][3]` stored first. Every element is loaded just
/// before its store, so the outputs may alias `m`.
///
/// Frame (`sp - 0x20`): `ra`, `s1 = m`, `s0 = r` saved at `+0x1C`, `+0x18`,
/// `+0x14`; `t`, `s` spilled to `+0x24`, `+0x2C` (`s` re-read sign-extended
/// after each call into `t6`, `t7`, `t8`). Leaves `v0 = t`, `a0 = m +
/// 0x20`, `at` and `f14` = 1.0, `f12 = 0`, `f2 = 1 / l_2`, `f8`..`f18` from
/// the last elements, and the callee's registers.
///
/// Domain: canonical pointers to 64 (`m`, `r`) and 12 (`t`, `s`) bytes;
/// rows 0..2 of `m` not NaN when read (`l_i = 0` gives an infinite factor,
/// and `0 * inf` a NaN element, which is stored as it is).
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80081814(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x20i64) as u64);
    sw(m, g[SP], 0x1C, g[RA]);
    sw(m, g[SP], 0x18, g[S1]);
    sw(m, g[SP], 0x14, g[S0]);
    g[S0] = g[A2];
    g[S1] = g[A0];
    sw(m, g[SP], 0x24, g[A1]);
    sw(m, g[SP], 0x2C, g[A3]);
    call(imports::func_800153C0, m, ctx);
    let g = &mut ctx.gpr;
    let f = &mut ctx.fpr;
    g[AT] = li(0x3F80_0000);
    f[4].set_u32l(g[AT] as u32);
    g[T6] = lw(m, g[SP], 0x2C);
    f[12].set_u32l(0);
    f[2].set_fl(f[4].fl() / f[0].fl());
    sw(m, g[T6], 0, u64::from(f[0].u32l()));
    f[6].set_u32l(lw(m, g[S1], 0) as u32);
    g[A0] = addu(g[S1], 0x10);
    f[8].set_fl(f[6].fl() * f[2].fl());
    sw(m, g[S0], 0, u64::from(f[8].u32l()));
    f[10].set_u32l(lw(m, g[S1], 4) as u32);
    f[16].set_fl(f[10].fl() * f[2].fl());
    sw(m, g[S0], 4, u64::from(f[16].u32l()));
    f[18].set_u32l(lw(m, g[S1], 8) as u32);
    sw(m, g[S0], 0xC, u64::from(f[12].u32l()));
    f[4].set_fl(f[18].fl() * f[2].fl());
    sw(m, g[S0], 8, u64::from(f[4].u32l()));
    call(imports::func_800153C0, m, ctx);
    let g = &mut ctx.gpr;
    let f = &mut ctx.fpr;
    g[AT] = li(0x3F80_0000);
    f[6].set_u32l(g[AT] as u32);
    g[T7] = lw(m, g[SP], 0x2C);
    f[12].set_u32l(0);
    f[2].set_fl(f[6].fl() / f[0].fl());
    sw(m, g[T7], 4, u64::from(f[0].u32l()));
    f[8].set_u32l(lw(m, g[S1], 0x10) as u32);
    g[A0] = addu(g[S1], 0x20);
    f[10].set_fl(f[8].fl() * f[2].fl());
    sw(m, g[S0], 0x10, u64::from(f[10].u32l()));
    f[16].set_u32l(lw(m, g[S1], 0x14) as u32);
    f[18].set_fl(f[16].fl() * f[2].fl());
    sw(m, g[S0], 0x14, u64::from(f[18].u32l()));
    f[4].set_u32l(lw(m, g[S1], 0x18) as u32);
    sw(m, g[S0], 0x1C, u64::from(f[12].u32l()));
    f[6].set_fl(f[4].fl() * f[2].fl());
    sw(m, g[S0], 0x18, u64::from(f[6].u32l()));
    call(imports::func_800153C0, m, ctx);
    let g = &mut ctx.gpr;
    let f = &mut ctx.fpr;
    g[AT] = li(0x3F80_0000);
    f[14].set_u32l(g[AT] as u32);
    g[T8] = lw(m, g[SP], 0x2C);
    g[V0] = lw(m, g[SP], 0x24);
    f[2].set_fl(f[14].fl() / f[0].fl());
    sw(m, g[T8], 8, u64::from(f[0].u32l()));
    f[8].set_u32l(lw(m, g[S1], 0x20) as u32);
    f[12].set_u32l(0);
    f[10].set_fl(f[8].fl() * f[2].fl());
    sw(m, g[S0], 0x20, u64::from(f[10].u32l()));
    f[16].set_u32l(lw(m, g[S1], 0x24) as u32);
    f[18].set_fl(f[16].fl() * f[2].fl());
    sw(m, g[S0], 0x24, u64::from(f[18].u32l()));
    f[4].set_u32l(lw(m, g[S1], 0x28) as u32);
    sw(m, g[S0], 0x2C, u64::from(f[12].u32l()));
    f[6].set_fl(f[4].fl() * f[2].fl());
    sw(m, g[S0], 0x28, u64::from(f[6].u32l()));
    f[8].set_u32l(lw(m, g[S1], 0x30) as u32);
    sw(m, g[V0], 0, u64::from(f[8].u32l()));
    f[10].set_u32l(lw(m, g[S1], 0x34) as u32);
    sw(m, g[V0], 4, u64::from(f[10].u32l()));
    f[16].set_u32l(lw(m, g[S1], 0x38) as u32);
    sw(m, g[V0], 8, u64::from(f[16].u32l()));
    sw(m, g[S0], 0x3C, u64::from(f[14].u32l()));
    sw(m, g[S0], 0x30, u64::from(f[12].u32l()));
    sw(m, g[S0], 0x34, u64::from(f[12].u32l()));
    sw(m, g[S0], 0x38, u64::from(f[12].u32l()));
    g[RA] = lw(m, g[SP], 0x1C);
    g[S1] = lw(m, g[SP], 0x18);
    g[S0] = lw(m, g[SP], 0x14);
    g[SP] = addu(g[SP], 0x20);
}

/// `func_80081948(out, a, b, c)` (compose a 4x4, **guess**: from a
/// position, a rotation and a scale): `out` = the 4x4 `b`
/// ([`func_800156DC`]), its translation plus `a` ([`func_80015328`]`(out +
/// 0x30, out + 0x30, a)`), then rows 0..2 scaled by the floats `c[0..3]`
/// ([`func_80017918`]`(out, c[0], c[1], c[2], out)`).
///
/// Frame (`sp - 0x20`): `ra` at `+0x1C`; `out`, `a`, `c` spilled to `+0x20`,
/// `+0x24`, `+0x2C` and re-read sign-extended; `out` is also the last
/// callee's stack argument (`+0x10`). Leaves `v0 = c`, `a1`..`a3` = `c`'s
/// words as passed, and the callees' registers.
///
/// Domain: canonical pointers; the callees' (no NaN operand in the sums and
/// products).
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80081948(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x20i64) as u64);
    sw(m, g[SP], 0x1C, g[RA]);
    sw(m, g[SP], 0x24, g[A1]);
    sw(m, g[SP], 0x20, g[A0]);
    sw(m, g[SP], 0x2C, g[A3]);
    g[A1] = g[A2];
    call(imports::func_800156DC, m, ctx);
    let g = &mut ctx.gpr;
    g[A0] = lw(m, g[SP], 0x20);
    g[A2] = lw(m, g[SP], 0x24);
    g[A0] = addu(g[A0], 0x30);
    g[A1] = g[A0];
    call(imports::func_80015328, m, ctx);
    let g = &mut ctx.gpr;
    g[V0] = lw(m, g[SP], 0x2C);
    g[A0] = lw(m, g[SP], 0x20);
    g[A1] = lw(m, g[V0], 0);
    g[A2] = lw(m, g[V0], 4);
    g[A3] = lw(m, g[V0], 8);
    sw(m, g[SP], 0x10, g[A0]);
    call(imports::func_80017918, m, ctx);
    let g = &mut ctx.gpr;
    g[RA] = lw(m, g[SP], 0x1C);
    g[SP] = addu(g[SP], 0x20);
}

/// `func_800819A4(n, p, out)` (projection onto a plane): with the plane
/// `n` (`n.xyz`, then `d` at `+0xC`) and `t = d - (n.z * p.z + (p.x * n.x
/// + p.y * n.y))`: `out = n.xyz * t` (component by component, each
/// stored), then `out += p`, each read back from `out` (so `p = n t + p`
/// for a unit `n`: `p`'s foot on the plane).
///
/// Leaves `f2 = n.x`, `f0` = the dot, `f12 = t`, and `f4`..`f18` the last
/// loads and sums.
///
/// Domain: canonical pointers; `out` disjoint from `n`, equal to `p` or
/// disjoint from it (it is re-read after the stores); no NaN operands.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_800819A4(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    let f = &mut ctx.fpr;
    // f12 = t.
    f[4].set_u32l(lw(m, g[A0], 8) as u32);
    f[6].set_u32l(lw(m, g[A1], 8) as u32);
    f[10].set_u32l(lw(m, g[A1], 4) as u32);
    f[16].set_u32l(lw(m, g[A0], 4) as u32);
    f[8].set_fl(f[4].fl() * f[6].fl());
    f[4].set_u32l(lw(m, g[A1], 0) as u32);
    f[2].set_u32l(lw(m, g[A0], 0) as u32);
    f[18].set_fl(f[10].fl() * f[16].fl());
    f[16].set_u32l(lw(m, g[A0], 0xC) as u32);
    f[6].set_fl(f[4].fl() * f[2].fl());
    f[10].set_fl(f[6].fl() + f[18].fl());
    f[0].set_fl(f[8].fl() + f[10].fl());
    f[12].set_fl(f[16].fl() - f[0].fl());
    // out = n t, then out += p.
    f[4].set_fl(f[2].fl() * f[12].fl());
    sw(m, g[A2], 0, u64::from(f[4].u32l()));
    f[6].set_u32l(lw(m, g[A0], 4) as u32);
    f[16].set_u32l(lw(m, g[A2], 0) as u32);
    f[18].set_fl(f[6].fl() * f[12].fl());
    sw(m, g[A2], 4, u64::from(f[18].u32l()));
    f[8].set_u32l(lw(m, g[A0], 8) as u32);
    f[18].set_u32l(lw(m, g[A2], 4) as u32);
    f[10].set_fl(f[8].fl() * f[12].fl());
    sw(m, g[A2], 8, u64::from(f[10].u32l()));
    f[4].set_u32l(lw(m, g[A1], 0) as u32);
    f[6].set_fl(f[16].fl() + f[4].fl());
    f[16].set_u32l(lw(m, g[A2], 8) as u32);
    sw(m, g[A2], 0, u64::from(f[6].u32l()));
    f[8].set_u32l(lw(m, g[A1], 4) as u32);
    f[10].set_fl(f[18].fl() + f[8].fl());
    sw(m, g[A2], 4, u64::from(f[10].u32l()));
    f[4].set_u32l(lw(m, g[A1], 8) as u32);
    f[6].set_fl(f[16].fl() + f[4].fl());
    sw(m, g[A2], 8, u64::from(f[6].u32l()));
}

/// `func_80081A2C(p, a, b, out)` (closest point on a segment): with `d = b
/// - a` (spilled to `sp - 0x10..-0x8`), `pd = p.z d.z + (p.x d.x + p.y
/// d.y)`, `ad = d.z a.z + (a.x d.x + a.y d.y)` and `dd = d.z d.z + (d.x d.x
/// + d.y d.y)`:
/// - if `f64(dd) <= E` (the double at `0x800ADCC0`): `out = a`;
/// - else with `u = pd - ad` and `t = u / dd` (spilled, read back): `out =
///   a` if `t <= 0`, `b` if `1 <= t`, else `out = d * (u / dd)` (the
///   quotient recomputed) stored, then `out += a` read back.
///
/// Copies are word moves (`a.x` from its register, loaded before the
/// test). The frame (`sp - 0x38`) also holds `d.x` and `d.z` at `+0`, `+4`
/// (then `d.z * a.z` at `+0`), and `t` at `+0xC`.
///
/// Leaves `f0 = a.x` (or the quotient), `f2 = pd`, `f12 = ad`, `f14 =
/// f16 = dd`, `f8 = f64(dd)` and `f10 = E` on the first test's way, and
/// `f4`..`f18` from the path taken.
///
/// Domain: canonical pointers; `out` disjoint from `a`, `b`, `p` (it is
/// re-read); no NaN operands (`dd` included: it is widened).
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80081A2C(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    let f = &mut ctx.fpr;
    // d = b - a at sp + 0x28..
    f[6].set_u32l(lw(m, g[A2], 0) as u32);
    f[8].set_u32l(lw(m, g[A1], 0) as u32);
    g[SP] = addu(g[SP], (-0x38i64) as u64);
    g[AT] = li(0x800B_0000);
    f[4].set_fl(f[6].fl() - f[8].fl());
    sw(m, g[SP], 0x28, u64::from(f[4].u32l()));
    f[6].set_u32l(lw(m, g[A1], 4) as u32);
    f[10].set_u32l(lw(m, g[A2], 4) as u32);
    f[8].set_fl(f[10].fl() - f[6].fl());
    sw(m, g[SP], 0x2C, u64::from(f[8].u32l()));
    f[10].set_u32l(lw(m, g[A1], 8) as u32);
    f[4].set_u32l(lw(m, g[A2], 8) as u32);
    f[6].set_fl(f[4].fl() - f[10].fl());
    f[4].set_u32l(lw(m, g[SP], 0x28) as u32);
    sw(m, g[SP], 0x30, u64::from(f[6].u32l()));
    // f2 = pd, f12 = ad, f16 = dd.
    f[8].set_u32l(lw(m, g[A0], 0) as u32);
    f[6].set_u32l(lw(m, g[A0], 4) as u32);
    sw(m, g[SP], 0, u64::from(f[4].u32l()));
    f[10].set_fl(f[8].fl() * f[4].fl());
    f[8].set_u32l(lw(m, g[SP], 0x2C) as u32);
    f[4].set_u32l(lw(m, g[A0], 8) as u32);
    f[0].set_u32l(lw(m, g[A1], 0) as u32);
    f[6].set_fl(f[6].fl() * f[8].fl());
    f[10].set_fl(f[10].fl() + f[6].fl());
    f[6].set_u32l(lw(m, g[SP], 0x30) as u32);
    f[4].set_fl(f[6].fl() * f[4].fl());
    f[2].set_fl(f[4].fl() + f[10].fl());
    f[4].set_u32l(lw(m, g[A1], 8) as u32);
    f[10].set_fl(f[6].fl() * f[4].fl());
    f[4].set_u32l(lw(m, g[A1], 4) as u32);
    sw(m, g[SP], 4, u64::from(f[6].u32l()));
    f[6].set_u32l(lw(m, g[SP], 0) as u32);
    f[4].set_fl(f[4].fl() * f[8].fl());
    sw(m, g[SP], 0, u64::from(f[10].u32l()));
    f[10].set_fl(f[0].fl() * f[6].fl());
    f[10].set_fl(f[10].fl() + f[4].fl());
    f[4].set_u32l(lw(m, g[SP], 0) as u32);
    f[12].set_fl(f[4].fl() + f[10].fl());
    f[4].set_fl(f[6].fl() * f[6].fl());
    f[10].set_fl(f[8].fl() * f[8].fl());
    f[8].set_u32l(lw(m, g[SP], 4) as u32);
    f[6].set_fl(f[4].fl() + f[10].fl());
    f[4].set_fl(f[8].fl() * f[8].fl());
    f[10].u64 = ld(m, g[AT], -0x2340);
    f[16].set_fl(f[4].fl() + f[6].fl());
    f[8].set_d(f64::from(f[16].fl()));
    f[14].set_u32l(f[16].u32l());
    'done: {
        if !(f[8].d() <= f[10].d()) {
            // t = (pd - ad) / dd, spilled at sp + 0xC and read back.
            f[18].set_fl(f[2].fl() - f[12].fl());
            f[8].set_u32l(0);
            g[AT] = li(0x3F80_0000);
            f[10].set_fl(f[18].fl() / f[16].fl());
            sw(m, g[SP], 0xC, u64::from(f[10].u32l()));
            f[4].set_u32l(lw(m, g[SP], 0xC) as u32);
            let nonpositive = f[4].fl() <= f[8].fl();
            f[8].set_u32l(lw(m, g[SP], 0xC) as u32);
            if !nonpositive {
                f[4].set_u32l(g[AT] as u32);
                if f[4].fl() <= f[8].fl() {
                    // Past b.
                    f[6].set_u32l(lw(m, g[A2], 0) as u32);
                    sw(m, g[A3], 0, u64::from(f[6].u32l()));
                    f[10].set_u32l(lw(m, g[A2], 4) as u32);
                    sw(m, g[A3], 4, u64::from(f[10].u32l()));
                    f[8].set_u32l(lw(m, g[A2], 8) as u32);
                    sw(m, g[A3], 8, u64::from(f[8].u32l()));
                    break 'done;
                }
                // Between: out = d * t, then out += a.
                f[0].set_fl(f[18].fl() / f[14].fl());
                f[4].set_u32l(lw(m, g[SP], 0x28) as u32);
                f[6].set_fl(f[4].fl() * f[0].fl());
                sw(m, g[A3], 0, u64::from(f[6].u32l()));
                f[10].set_u32l(lw(m, g[SP], 0x2C) as u32);
                f[8].set_fl(f[10].fl() * f[0].fl());
                sw(m, g[A3], 4, u64::from(f[8].u32l()));
                f[4].set_u32l(lw(m, g[SP], 0x30) as u32);
                f[8].set_u32l(lw(m, g[A3], 0) as u32);
                f[6].set_fl(f[4].fl() * f[0].fl());
                sw(m, g[A3], 8, u64::from(f[6].u32l()));
                f[10].set_u32l(lw(m, g[A1], 0) as u32);
                f[4].set_fl(f[10].fl() + f[8].fl());
                f[10].set_u32l(lw(m, g[A3], 4) as u32);
                sw(m, g[A3], 0, u64::from(f[4].u32l()));
                f[6].set_u32l(lw(m, g[A1], 4) as u32);
                f[8].set_fl(f[6].fl() + f[10].fl());
                f[6].set_u32l(lw(m, g[A3], 8) as u32);
                sw(m, g[A3], 4, u64::from(f[8].u32l()));
                f[4].set_u32l(lw(m, g[A1], 8) as u32);
                f[10].set_fl(f[4].fl() + f[6].fl());
                sw(m, g[A3], 8, u64::from(f[10].u32l()));
                break 'done;
            }
            // Before a.
            sw(m, g[A3], 0, u64::from(f[0].u32l()));
            f[6].set_u32l(lw(m, g[A1], 4) as u32);
            sw(m, g[A3], 4, u64::from(f[6].u32l()));
            f[10].set_u32l(lw(m, g[A1], 8) as u32);
            sw(m, g[A3], 8, u64::from(f[10].u32l()));
            break 'done;
        }
        // A degenerate segment.
        sw(m, g[A3], 0, u64::from(f[0].u32l()));
        f[4].set_u32l(lw(m, g[A1], 4) as u32);
        sw(m, g[A3], 4, u64::from(f[4].u32l()));
        f[6].set_u32l(lw(m, g[A1], 8) as u32);
        sw(m, g[A3], 8, u64::from(f[6].u32l()));
    }
    g[SP] = addu(g[SP], 0x38);
}

/// [`func_80081BE8`]'s absolute value: `f[d] = -f[s]` if `f[s] < f[16]`
/// (0.0 there), else a move.
fn abs_below_f16(f: &mut [crate::recomp::Fpr; 32], d: usize, s: usize) {
    if f[s].fl() < f[16].fl() {
        f[d].set_fl(-f[s].fl());
    } else {
        f[d].set_u32l(f[s].u32l());
    }
}

/// [`func_80081BE8`]'s dominant axis of the magnitudes `(f12, f2, f0)`: 1
/// if `f12 < f2` (then 2 if `f2 < f0`), else 2 if `f12 < f0`, else 0.
fn dominant_axis(f: &[crate::recomp::Fpr; 32]) -> u64 {
    if f[12].fl() < f[2].fl() {
        if f[2].fl() < f[0].fl() { 2 } else { 1 }
    } else if f[12].fl() < f[0].fl() {
        2
    } else {
        0
    }
}

/// `func_80081BE8(p0, p1, p2, p3, n1, n2, n3)` (a side test of three cross
/// products, **guess** at the use; `n1`..`n3` the stack arguments `sp +
/// 0x10..0x18`): with `e_k = p_k - p0` (in the frame), returns 0 in `v0`
/// if `n1 x n2` ([`func_80015538`], all crosses) is exactly zero. Else,
/// with `c = e1 x n1`, `d = e2 x n2`, `e = e3 x n3` and `|v|` the sum of
/// absolute values (`(|x| + |y|) + |z|`):
/// - `|c| > [0x800ADCC8]` (1e-4 in the ROM): on `c`'s dominant axis `k`
///   (the largest magnitude, the first of equal ones), 1 if `c_k >= 0` and
///   `d_k >= 0` and `e_k >= 0`, or if
///   `c_k < 0` and `d_k <= 0` and `e_k <= 0`; else 0.
/// - otherwise, `|d| < [0x800ADCCC]` (1e-3 in the ROM): 1;
/// - otherwise, on `d`'s dominant axis `k`: `e_k >= 0` if `d_k >= 0`, else
///   `e_k <= 0`.
///
/// Frame (`sp - 0x78`): `ra` at `+0x14`; `p0`, `p1`, `p2` spilled to
/// `+0x78`..`+0x80`; `e1`, `e2`, `e3` at `+0x6C`, `+0x60`, `+0x54`; `n1 x
/// n2`, then `c`, at `+0x48`; `d` at `+0x3C`, `e` at `+0x30`. Leaves `a0 =
/// sp + 0x48` (zero test) or `sp + 0x30`, `a1`/`a2` from the last call,
/// `f2 = 0` or the magnitudes in `f12`, `f2`, `f0` with their sums in
/// `f10` and `f18`/`f8`, `f16 = 0`, the compared constant, `v1 = k`, the
/// component addresses in `t0`..`t6`, `f10`/`f11` = 0.0 (double), and
/// the callees' registers.
///
/// Domain: canonical pointers to 12 bytes; no NaN operand in the
/// differences and crosses (the callee's products), nor in the sums that
/// run.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80081BE8(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    let f = &mut ctx.fpr;
    g[SP] = addu(g[SP], (-0x78i64) as u64);
    sw(m, g[SP], 0x14, g[RA]);
    sw(m, g[SP], 0x78, g[A0]);
    sw(m, g[SP], 0x7C, g[A1]);
    sw(m, g[SP], 0x80, g[A2]);
    f[6].set_u32l(lw(m, g[A0], 0) as u32);
    f[4].set_u32l(lw(m, g[A1], 0) as u32);
    f[8].set_fl(f[4].fl() - f[6].fl());
    sw(m, g[SP], 0x6C, u64::from(f[8].u32l()));
    f[18].set_u32l(lw(m, g[A0], 4) as u32);
    f[10].set_u32l(lw(m, g[A1], 4) as u32);
    f[4].set_fl(f[10].fl() - f[18].fl());
    sw(m, g[SP], 0x70, u64::from(f[4].u32l()));
    f[8].set_u32l(lw(m, g[A0], 8) as u32);
    f[6].set_u32l(lw(m, g[A1], 8) as u32);
    g[A1] = lw(m, g[SP], 0x88);
    f[10].set_fl(f[6].fl() - f[8].fl());
    sw(m, g[SP], 0x74, u64::from(f[10].u32l()));
    f[4].set_u32l(lw(m, g[A0], 0) as u32);
    f[18].set_u32l(lw(m, g[A2], 0) as u32);
    f[6].set_fl(f[18].fl() - f[4].fl());
    sw(m, g[SP], 0x60, u64::from(f[6].u32l()));
    f[10].set_u32l(lw(m, g[A0], 4) as u32);
    f[8].set_u32l(lw(m, g[A2], 4) as u32);
    f[18].set_fl(f[8].fl() - f[10].fl());
    sw(m, g[SP], 0x64, u64::from(f[18].u32l()));
    f[6].set_u32l(lw(m, g[A0], 8) as u32);
    f[4].set_u32l(lw(m, g[A2], 8) as u32);
    g[A2] = lw(m, g[SP], 0x8C);
    f[8].set_fl(f[4].fl() - f[6].fl());
    sw(m, g[SP], 0x68, u64::from(f[8].u32l()));
    f[18].set_u32l(lw(m, g[A0], 0) as u32);
    f[10].set_u32l(lw(m, g[A3], 0) as u32);
    f[4].set_fl(f[10].fl() - f[18].fl());
    sw(m, g[SP], 0x54, u64::from(f[4].u32l()));
    f[8].set_u32l(lw(m, g[A0], 4) as u32);
    f[6].set_u32l(lw(m, g[A3], 4) as u32);
    f[10].set_fl(f[6].fl() - f[8].fl());
    sw(m, g[SP], 0x58, u64::from(f[10].u32l()));
    f[4].set_u32l(lw(m, g[A0], 8) as u32);
    f[18].set_u32l(lw(m, g[A3], 8) as u32);
    g[A0] = addu(g[SP], 0x48);
    f[6].set_fl(f[18].fl() - f[4].fl());
    sw(m, g[SP], 0x5C, u64::from(f[6].u32l()));
    call(imports::func_80015538, m, ctx);
    call(imports::func_80015538, m, ctx);
    let g = &mut ctx.gpr;
    let f = &mut ctx.fpr;
    f[0].set_u32l(lw(m, g[SP], 0x48) as u32);
    f[2].set_u32l(0);
    g[A0] = addu(g[SP], 0x48);
    g[A1] = addu(g[SP], 0x6C);
    let x_zero = f[2].fl() == f[0].fl();
    f[0].set_u32l(lw(m, g[SP], 0x4C) as u32);
    let zero = x_zero && {
        let y_zero = f[2].fl() == f[0].fl();
        f[14].set_u32l(lw(m, g[SP], 0x50) as u32);
        y_zero && f[2].fl() == f[14].fl()
    };
    if zero {
        g[V0] = 0;
    } else {
        g[A2] = lw(m, g[SP], 0x88);
        call(imports::func_80015538, m, ctx);
        let g = &mut ctx.gpr;
        g[A0] = addu(g[SP], 0x3C);
        g[A1] = addu(g[SP], 0x60);
        g[A2] = lw(m, g[SP], 0x8C);
        call(imports::func_80015538, m, ctx);
        let g = &mut ctx.gpr;
        g[A0] = addu(g[SP], 0x30);
        g[A1] = addu(g[SP], 0x54);
        g[A2] = lw(m, g[SP], 0x90);
        call(imports::func_80015538, m, ctx);
        let g = &mut ctx.gpr;
        let f = &mut ctx.fpr;
        f[0].set_u32l(lw(m, g[SP], 0x48) as u32);
        f[16].set_u32l(0);
        g[A0] = addu(g[SP], 0x30);
        f[14].set_u32l(lw(m, g[SP], 0x50) as u32);
        abs_below_f16(f, 12, 0);
        f[0].set_u32l(lw(m, g[SP], 0x4C) as u32);
        abs_below_f16(f, 2, 0);
        f[10].set_fl(f[12].fl() + f[2].fl());
        abs_below_f16(f, 0, 14);
        f[18].set_fl(f[10].fl() + f[0].fl());
        g[AT] = li(0x800B_0000);
        f[8].set_u32l(lw(m, g[AT], -0x2338) as u32);
        f[14].set_u32l(lw(m, g[SP], 0x44) as u32);
        if f[8].fl() < f[18].fl() {
            g[V1] = dominant_axis(f);
            g[V0] = sll(g[V1], 2);
            g[T9] = addu(g[SP], g[V0]);
            f[4].set_u32l(lw(m, g[T9], 0x48) as u32);
            f[10].set_u32h(0);
            f[10].set_u32l(0);
            f[6].set_d(f64::from(f[4].fl()));
            g[T0] = addu(g[SP], g[V0]);
            g[T2] = addu(g[SP], g[V0]);
            if f[6].d() < f[10].d() {
                f[8].set_u32l(lw(m, g[T0], 0x3C) as u32);
                g[T1] = addu(g[A0], g[V0]);
                g[V0] = if f[8].fl() <= f[16].fl() {
                    f[18].set_u32l(lw(m, g[T1], 0) as u32);
                    u64::from(f[18].fl() <= f[16].fl())
                } else {
                    0
                };
            } else {
                f[4].set_u32l(lw(m, g[T2], 0x3C) as u32);
                g[T3] = addu(g[A0], g[V0]);
                g[V0] = if f[16].fl() <= f[4].fl() {
                    f[6].set_u32l(lw(m, g[T3], 0) as u32);
                    u64::from(f[16].fl() <= f[6].fl())
                } else {
                    0
                };
            }
        } else {
            f[0].set_u32l(lw(m, g[SP], 0x3C) as u32);
            abs_below_f16(f, 12, 0);
            f[0].set_u32l(lw(m, g[SP], 0x40) as u32);
            abs_below_f16(f, 2, 0);
            g[AT] = li(0x800B_0000);
            f[10].set_fl(f[12].fl() + f[2].fl());
            abs_below_f16(f, 0, 14);
            f[8].set_fl(f[10].fl() + f[0].fl());
            f[18].set_u32l(lw(m, g[AT], -0x2334) as u32);
            if f[8].fl() < f[18].fl() {
                g[V0] = 1;
            } else {
                g[V1] = dominant_axis(f);
                g[V0] = sll(g[V1], 2);
                g[T4] = addu(g[SP], g[V0]);
                f[4].set_u32l(lw(m, g[T4], 0x3C) as u32);
                f[10].set_u32h(0);
                f[10].set_u32l(0);
                f[6].set_d(f64::from(f[4].fl()));
                g[T5] = addu(g[A0], g[V0]);
                g[T6] = addu(g[A0], g[V0]);
                if f[6].d() < f[10].d() {
                    f[8].set_u32l(lw(m, g[T5], 0) as u32);
                    g[V0] = u64::from(f[8].fl() <= f[16].fl());
                } else {
                    f[18].set_u32l(lw(m, g[T6], 0) as u32);
                    g[V0] = u64::from(f[16].fl() <= f[18].fl());
                }
            }
        }
    }
    let g = &mut ctx.gpr;
    g[RA] = lw(m, g[SP], 0x14);
    g[SP] = addu(g[SP], 0x78);
}

/// `func_80081FB0(p, a, b, c, R, out, n)` (closest point on a triangle,
/// with `R`, `out`, `n` the stack arguments `sp + 0x10..0x18`): the point of
/// the triangle `a b c` nearest to `p` in `out`, a unit normal on `p`'s side
/// in `n`, and the squared distance in `f0`; or -1.0, with `out` the foot on
/// the plane and `n` untouched, if `R > 0` and `R` is less than the squared
/// distance to the plane (so `R` is a squared radius).
///
/// 1. The plane `N` of the triangle ([`func_800179EC`]); behind if `(p -
///    a).z*N.z + ((p - a).x*N.x + (p - a).y*N.y) < 0`.
/// 2. `out` = `p`'s foot on it ([`func_800819A4`]), `D = |p - out|^2`; the
///    test of `R`.
/// 3. The edges `u = b - a`, `v = c - b`, `w = a - c`; if the foot is
///    outside ([`func_80081BE8`]`(out, a, b, c, u, v, w)` gives 0), `u`, `v`,
///    `w` become the closest points of the three edges to the foot
///    ([`func_80081A2C`]), and `out`, `D` the one nearest to `p` (the first
///    of equals).
/// 4. `n = N`, or `-N` if behind.
///
/// Squares are summed as `z^2 + (x^2 + y^2)`.
///
/// Frame (`sp - 0xB8`): `ra`, `s4`..`s0`, `f20` at `+0x44`..`+0x28`,
/// restored; `u`, `v`, `w` at `+0xAC`, `+0xA0`, `+0x94`, `p - a` at `+0x88`,
/// `N` at `+0x6C`, the behind flag at `+0x60`, `p` at `+0x54`..`+0x5C` (z
/// first) and `(p - v).y` at `+0x48`; the last callee's three stack
/// arguments at `+0x10`..`+0x18`. Meanwhile `s0 = out`, `s1`..`s4` = `a`,
/// `p`, `b`, `c`, `f20 = D`. Leaves `v0 = n`, `t0` the flag and the callees'
/// registers.
///
/// Domain: canonical pointers, apart from the frame; the callees' domains;
/// no NaN operands.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80081FB0(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    let f = &mut ctx.fpr;
    g[SP] = addu(g[SP], (-0xB8i64) as u64);
    sw(m, g[SP], 0x38, g[S2]);
    g[S2] = g[A0];
    sw(m, g[SP], 0x44, g[RA]);
    sw(m, g[SP], 0x40, g[S4]);
    sw(m, g[SP], 0x3C, g[S3]);
    sw(m, g[SP], 0x34, g[S1]);
    g[S1] = g[A1];
    g[S3] = g[A2];
    g[S4] = g[A3];
    sw(m, g[SP], 0x30, g[S0]);
    sd(m, g[SP], 0x28, f[20].u64);
    g[A0] = addu(g[SP], 0x6C);
    call(imports::func_800179EC, m, ctx);
    let g = &mut ctx.gpr;
    let f = &mut ctx.fpr;
    f[4].set_u32l(lw(m, g[S2], 0) as u32);
    f[6].set_u32l(lw(m, g[S1], 0) as u32);
    g[T6] = 1;
    g[A0] = addu(g[SP], 0x6C);
    f[8].set_fl(f[4].fl() - f[6].fl());
    sw(m, g[SP], 0x88, u64::from(f[8].u32l()));
    f[4].set_u32l(lw(m, g[S1], 4) as u32);
    f[10].set_u32l(lw(m, g[S2], 4) as u32);
    f[6].set_fl(f[10].fl() - f[4].fl());
    sw(m, g[SP], 0x8C, u64::from(f[6].u32l()));
    f[10].set_u32l(lw(m, g[S1], 8) as u32);
    f[8].set_u32l(lw(m, g[S2], 8) as u32);
    f[6].set_u32l(lw(m, g[SP], 0x88) as u32);
    f[4].set_fl(f[8].fl() - f[10].fl());
    f[8].set_u32l(lw(m, g[SP], 0x6C) as u32);
    f[10].set_fl(f[6].fl() * f[8].fl());
    sw(m, g[SP], 0x90, u64::from(f[4].u32l()));
    f[4].set_u32l(lw(m, g[SP], 0x8C) as u32);
    f[6].set_u32l(lw(m, g[SP], 0x70) as u32);
    f[8].set_fl(f[4].fl() * f[6].fl());
    f[6].set_u32l(lw(m, g[SP], 0x74) as u32);
    f[4].set_fl(f[10].fl() + f[8].fl());
    f[10].set_u32l(lw(m, g[SP], 0x90) as u32);
    f[8].set_fl(f[6].fl() * f[10].fl());
    f[10].set_u32l(0);
    f[6].set_fl(f[8].fl() + f[4].fl());
    sw(m, g[SP], 0x60, if f[6].fl() < f[10].fl() { g[T6] } else { 0 });
    'done: {
        g[S0] = lw(m, g[SP], 0xCC);
        g[A1] = g[S2];
        g[A2] = g[S0];
        call(imports::func_800819A4, m, ctx);
        let g = &mut ctx.gpr;
        let f = &mut ctx.fpr;
        f[8].set_u32l(lw(m, g[S2], 8) as u32);
        f[4].set_u32l(lw(m, g[S0], 8) as u32);
        f[6].set_u32l(lw(m, g[S2], 0) as u32);
        f[10].set_u32l(lw(m, g[S0], 0) as u32);
        f[0].set_fl(f[8].fl() - f[4].fl());
        f[4].set_u32l(lw(m, g[S0], 4) as u32);
        f[8].set_u32l(lw(m, g[S2], 4) as u32);
        f[2].set_fl(f[6].fl() - f[10].fl());
        f[14].set_u32l(lw(m, g[SP], 0xC8) as u32);
        f[12].set_fl(f[8].fl() - f[4].fl());
        f[6].set_fl(f[2].fl() * f[2].fl());
        f[10].set_fl(f[12].fl() * f[12].fl());
        f[8].set_fl(f[6].fl() + f[10].fl());
        f[6].set_u32l(0);
        f[4].set_fl(f[0].fl() * f[0].fl());
        let limited = f[6].fl() < f[14].fl();
        f[20].set_fl(f[4].fl() + f[8].fl());
        if !limited {
            f[10].set_u32l(lw(m, g[S3], 0) as u32);
        } else {
            let past = f[14].fl() < f[20].fl();
            g[AT] = li(0xBF80_0000);
            if past {
                f[0].set_u32l(g[AT] as u32);
                g[RA] = lw(m, g[SP], 0x44);
                break 'done;
            }
            f[10].set_u32l(lw(m, g[S3], 0) as u32);
        }
        f[4].set_u32l(lw(m, g[S1], 0) as u32);
        g[T7] = addu(g[SP], 0xAC);
        g[T8] = addu(g[SP], 0xA0);
        f[8].set_fl(f[10].fl() - f[4].fl());
        g[T9] = addu(g[SP], 0x94);
        g[A0] = g[S0];
        g[A1] = g[S1];
        sw(m, g[SP], 0xAC, u64::from(f[8].u32l()));
        f[10].set_u32l(lw(m, g[S1], 4) as u32);
        f[6].set_u32l(lw(m, g[S3], 4) as u32);
        g[A2] = g[S3];
        g[A3] = g[S4];
        f[4].set_fl(f[6].fl() - f[10].fl());
        sw(m, g[SP], 0xB0, u64::from(f[4].u32l()));
        f[6].set_u32l(lw(m, g[S1], 8) as u32);
        f[8].set_u32l(lw(m, g[S3], 8) as u32);
        f[10].set_fl(f[8].fl() - f[6].fl());
        sw(m, g[SP], 0xB4, u64::from(f[10].u32l()));
        f[4].set_u32l(lw(m, g[S4], 0) as u32);
        f[8].set_u32l(lw(m, g[S3], 0) as u32);
        f[6].set_fl(f[4].fl() - f[8].fl());
        sw(m, g[SP], 0xA0, u64::from(f[6].u32l()));
        f[10].set_u32l(lw(m, g[S4], 4) as u32);
        f[4].set_u32l(lw(m, g[S3], 4) as u32);
        f[8].set_fl(f[10].fl() - f[4].fl());
        sw(m, g[SP], 0xA4, u64::from(f[8].u32l()));
        f[6].set_u32l(lw(m, g[S4], 8) as u32);
        f[10].set_u32l(lw(m, g[S3], 8) as u32);
        f[4].set_fl(f[6].fl() - f[10].fl());
        sw(m, g[SP], 0xA8, u64::from(f[4].u32l()));
        f[6].set_u32l(lw(m, g[S4], 0) as u32);
        f[8].set_u32l(lw(m, g[S1], 0) as u32);
        f[10].set_fl(f[8].fl() - f[6].fl());
        sw(m, g[SP], 0x94, u64::from(f[10].u32l()));
        f[8].set_u32l(lw(m, g[S4], 4) as u32);
        f[4].set_u32l(lw(m, g[S1], 4) as u32);
        f[6].set_fl(f[4].fl() - f[8].fl());
        sw(m, g[SP], 0x98, u64::from(f[6].u32l()));
        f[4].set_u32l(lw(m, g[S4], 8) as u32);
        f[10].set_u32l(lw(m, g[S1], 8) as u32);
        sw(m, g[SP], 0x18, g[T9]);
        sw(m, g[SP], 0x14, g[T8]);
        f[8].set_fl(f[10].fl() - f[4].fl());
        sw(m, g[SP], 0x10, g[T7]);
        sw(m, g[SP], 0x9C, u64::from(f[8].u32l()));
        call(imports::func_80081BE8, m, ctx);
        let g = &mut ctx.gpr;
        g[A0] = g[S0];
        if g[V0] == 0 {
            g[A1] = g[S1];
            g[A2] = g[S3];
            g[A3] = addu(g[SP], 0xAC);
            call(imports::func_80081A2C, m, ctx);
            let g = &mut ctx.gpr;
            g[A0] = g[S0];
            g[A1] = g[S3];
            g[A2] = g[S4];
            g[A3] = addu(g[SP], 0xA0);
            call(imports::func_80081A2C, m, ctx);
            let g = &mut ctx.gpr;
            g[A0] = g[S0];
            g[A1] = g[S4];
            g[A2] = g[S1];
            g[A3] = addu(g[SP], 0x94);
            call(imports::func_80081A2C, m, ctx);
            let g = &mut ctx.gpr;
            let f = &mut ctx.fpr;
            f[6].set_u32l(lw(m, g[S2], 8) as u32);
            f[10].set_u32l(lw(m, g[SP], 0xB4) as u32);
            f[4].set_u32l(lw(m, g[S2], 0) as u32);
            f[8].set_u32l(lw(m, g[SP], 0xAC) as u32);
            f[0].set_fl(f[6].fl() - f[10].fl());
            f[10].set_u32l(lw(m, g[SP], 0xB0) as u32);
            f[6].set_u32l(lw(m, g[S2], 4) as u32);
            f[2].set_fl(f[4].fl() - f[8].fl());
            sw(m, g[S0], 0, u64::from(f[8].u32l()));
            f[12].set_fl(f[6].fl() - f[10].fl());
            f[4].set_fl(f[2].fl() * f[2].fl());
            f[6].set_fl(f[12].fl() * f[12].fl());
            f[10].set_fl(f[4].fl() + f[6].fl());
            f[4].set_fl(f[0].fl() * f[0].fl());
            f[6].set_u32l(lw(m, g[SP], 0xB0) as u32);
            sw(m, g[S0], 4, u64::from(f[6].u32l()));
            f[20].set_fl(f[4].fl() + f[10].fl());
            f[4].set_u32l(lw(m, g[SP], 0xB4) as u32);
            sw(m, g[S0], 8, u64::from(f[4].u32l()));
            f[10].set_u32l(lw(m, g[S2], 8) as u32);
            f[6].set_u32l(lw(m, g[SP], 0xA8) as u32);
            sw(m, g[SP], 0x54, u64::from(f[10].u32l()));
            f[4].set_u32l(lw(m, g[S2], 0) as u32);
            f[8].set_u32l(lw(m, g[SP], 0x54) as u32);
            sw(m, g[SP], 0x5C, u64::from(f[4].u32l()));
            f[16].set_fl(f[8].fl() - f[6].fl());
            f[6].set_u32l(lw(m, g[S2], 4) as u32);
            f[8].set_u32l(lw(m, g[SP], 0xA0) as u32);
            f[10].set_u32l(lw(m, g[SP], 0x5C) as u32);
            sw(m, g[SP], 0x58, u64::from(f[6].u32l()));
            f[4].set_u32l(lw(m, g[SP], 0x58) as u32);
            f[18].set_fl(f[10].fl() - f[8].fl());
            f[10].set_u32l(lw(m, g[SP], 0xA4) as u32);
            f[6].set_fl(f[4].fl() - f[10].fl());
            f[4].set_fl(f[6].fl() * f[6].fl());
            sw(m, g[SP], 0x48, u64::from(f[6].u32l()));
            f[10].set_fl(f[18].fl() * f[18].fl());
            f[6].set_fl(f[10].fl() + f[4].fl());
            f[10].set_fl(f[16].fl() * f[16].fl());
            f[14].set_fl(f[10].fl() + f[6].fl());
            if f[14].fl() < f[20].fl() {
                sw(m, g[S0], 0, u64::from(f[8].u32l()));
                f[4].set_u32l(lw(m, g[SP], 0xA4) as u32);
                f[20].set_u32l(f[14].u32l());
                sw(m, g[S0], 4, u64::from(f[4].u32l()));
                f[10].set_u32l(lw(m, g[SP], 0xA8) as u32);
                sw(m, g[S0], 8, u64::from(f[10].u32l()));
                f[6].set_u32l(lw(m, g[S2], 0) as u32);
                sw(m, g[SP], 0x5C, u64::from(f[6].u32l()));
                f[8].set_u32l(lw(m, g[S2], 4) as u32);
                sw(m, g[SP], 0x58, u64::from(f[8].u32l()));
                f[4].set_u32l(lw(m, g[S2], 8) as u32);
                sw(m, g[SP], 0x54, u64::from(f[4].u32l()));
            }
            f[10].set_u32l(lw(m, g[SP], 0x54) as u32);
            f[6].set_u32l(lw(m, g[SP], 0x9C) as u32);
            f[8].set_u32l(lw(m, g[SP], 0x5C) as u32);
            f[4].set_u32l(lw(m, g[SP], 0x94) as u32);
            f[0].set_fl(f[10].fl() - f[6].fl());
            f[6].set_u32l(lw(m, g[SP], 0x98) as u32);
            f[10].set_u32l(lw(m, g[SP], 0x58) as u32);
            f[2].set_fl(f[8].fl() - f[4].fl());
            f[12].set_fl(f[10].fl() - f[6].fl());
            f[8].set_fl(f[2].fl() * f[2].fl());
            f[10].set_fl(f[12].fl() * f[12].fl());
            f[6].set_fl(f[8].fl() + f[10].fl());
            f[8].set_fl(f[0].fl() * f[0].fl());
            f[14].set_fl(f[8].fl() + f[6].fl());
            if f[14].fl() < f[20].fl() {
                sw(m, g[S0], 0, u64::from(f[4].u32l()));
                f[10].set_u32l(lw(m, g[SP], 0x98) as u32);
                f[20].set_u32l(f[14].u32l());
                sw(m, g[S0], 4, u64::from(f[10].u32l()));
                f[8].set_u32l(lw(m, g[SP], 0x9C) as u32);
                sw(m, g[S0], 8, u64::from(f[8].u32l()));
            }
        }
        let g = &mut ctx.gpr;
        let f = &mut ctx.fpr;
        g[T0] = lw(m, g[SP], 0x60);
        g[V0] = lw(m, g[SP], 0xD0);
        f[10].set_u32l(lw(m, g[SP], 0x6C) as u32);
        f[0].set_u32l(f[20].u32l());
        if g[T0] == 0 {
            sw(m, g[V0], 0, u64::from(f[10].u32l()));
            f[8].set_u32l(lw(m, g[SP], 0x70) as u32);
            sw(m, g[V0], 4, u64::from(f[8].u32l()));
            f[6].set_u32l(lw(m, g[SP], 0x74) as u32);
            sw(m, g[V0], 8, u64::from(f[6].u32l()));
        } else {
            f[6].set_u32l(lw(m, g[SP], 0x6C) as u32);
            g[V0] = lw(m, g[SP], 0xD0);
            f[4].set_fl(-f[6].fl());
            sw(m, g[V0], 0, u64::from(f[4].u32l()));
            f[10].set_u32l(lw(m, g[SP], 0x70) as u32);
            f[8].set_fl(-f[10].fl());
            sw(m, g[V0], 4, u64::from(f[8].u32l()));
            f[6].set_u32l(lw(m, g[SP], 0x74) as u32);
            f[4].set_fl(-f[6].fl());
            sw(m, g[V0], 8, u64::from(f[4].u32l()));
        }
        g[RA] = lw(m, g[SP], 0x44);
    }
    let g = &mut ctx.gpr;
    let f = &mut ctx.fpr;
    f[20].u64 = ld(m, g[SP], 0x28);
    g[S0] = lw(m, g[SP], 0x30);
    g[S1] = lw(m, g[SP], 0x34);
    g[S2] = lw(m, g[SP], 0x38);
    g[S3] = lw(m, g[SP], 0x3C);
    g[S4] = lw(m, g[SP], 0x40);
    g[SP] = addu(g[SP], 0xB8);
}

/// `func_800823A4(n, p)`: the plane's value at `p`, `f0 = d - (n.z p.z +
/// (p.x n.x + p.y n.y))` (`n.xyz`, then `d` at `+0xC`).
///
/// Leaves `f2` = the dot, `f4` the partial sum, `f8 = d`, and the products
/// and loads in `f6`..`f18`.
///
/// Domain: canonical pointers; no NaN operands.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_800823A4(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mem, ctx) = enter(rdram, ctx);
    let m = &mem;
    let g = &mut ctx.gpr;
    let f = &mut ctx.fpr;
    f[4].set_u32l(lw(m, g[A1], 0) as u32);
    f[6].set_u32l(lw(m, g[A0], 0) as u32);
    f[10].set_u32l(lw(m, g[A1], 4) as u32);
    f[16].set_u32l(lw(m, g[A0], 4) as u32);
    f[8].set_fl(f[4].fl() * f[6].fl());
    f[6].set_u32l(lw(m, g[A0], 8) as u32);
    f[18].set_fl(f[10].fl() * f[16].fl());
    f[10].set_u32l(lw(m, g[A1], 8) as u32);
    f[16].set_fl(f[6].fl() * f[10].fl());
    f[4].set_fl(f[8].fl() + f[18].fl());
    f[8].set_u32l(lw(m, g[A0], 0xC) as u32);
    f[2].set_fl(f[16].fl() + f[4].fl());
    f[0].set_fl(f[8].fl() - f[2].fl());
}

/// `func_800823DC(n, p)`: the plane's height over `p`'s x, y: `f0 = p.z +
/// (d - (n.z p.z + (p.x n.x + p.y n.y))) / n.z`.
///
/// Leaves `f12 = n.z`, `f14 = p.z`, `f18 = d`, `f2` the dot, `f8` the
/// difference, `f16` the quotient, `f4`..`f10` the products and sums.
///
/// Domain: canonical pointers; no NaN operands (`n.z = 0` gives an
/// infinity, or a NaN result from `0 / 0`, which is added: outside).
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_800823DC(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mem, ctx) = enter(rdram, ctx);
    let m = &mem;
    let g = &mut ctx.gpr;
    let f = &mut ctx.fpr;
    f[4].set_u32l(lw(m, g[A1], 0) as u32);
    f[6].set_u32l(lw(m, g[A0], 0) as u32);
    f[10].set_u32l(lw(m, g[A1], 4) as u32);
    f[18].set_u32l(lw(m, g[A0], 4) as u32);
    f[8].set_fl(f[4].fl() * f[6].fl());
    f[12].set_u32l(lw(m, g[A0], 8) as u32);
    f[14].set_u32l(lw(m, g[A1], 8) as u32);
    f[4].set_fl(f[10].fl() * f[18].fl());
    f[18].set_u32l(lw(m, g[A0], 0xC) as u32);
    f[10].set_fl(f[12].fl() * f[14].fl());
    f[6].set_fl(f[8].fl() + f[4].fl());
    f[2].set_fl(f[10].fl() + f[6].fl());
    f[8].set_fl(f[18].fl() - f[2].fl());
    f[16].set_fl(f[8].fl() / f[12].fl());
    f[0].set_fl(f[14].fl() + f[16].fl());
}

/// `func_8008241C(a, b)`: the 2D cross product `f0 = a.x b.y - b.x a.y`.
///
/// Leaves `f4 = a.x`, `f6 = b.y`, `f10 = b.x`, `f16 = a.y`, `f8`/`f18` the
/// products.
///
/// Domain: canonical pointers; no NaN operands.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8008241C(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mem, ctx) = enter(rdram, ctx);
    let m = &mem;
    let g = &mut ctx.gpr;
    let f = &mut ctx.fpr;
    f[4].set_u32l(lw(m, g[A0], 0) as u32);
    f[6].set_u32l(lw(m, g[A1], 4) as u32);
    f[10].set_u32l(lw(m, g[A1], 0) as u32);
    f[16].set_u32l(lw(m, g[A0], 4) as u32);
    f[8].set_fl(f[4].fl() * f[6].fl());
    f[18].set_fl(f[10].fl() * f[16].fl());
    f[0].set_fl(f[8].fl() - f[18].fl());
}

/// `func_80082440(m, p, d, up, k)` (a look-at matrix, **guess**), `k` the
/// float stack argument `[sp + 0x10]`: `m[3][3] = 1.0` and the translation
/// row `m[3] = d * k + p` (component by component, `d.i * k` then `+ p.i`,
/// not fused; the fourth word 1.0 was stored first). The fourth words of
/// rows 0 to 2 (`m + 0xC`, `+0x1C`, `+0x2C`) are not written: they keep
/// whatever the caller left there (session 16, agentJ). With `c = up.z * d.z + (d.x * up.x + d.y * up.y)` (in
/// that order, nothing fused) and the floats `K1 = [0x800ADCD0]`, `K2 =
/// [0x800ADCD4]`: `m[1] = -d` (each `d.i * -1.0`); `m[0] = up`, or `(0, 0,
/// 1)` when `K1 <= c` or `c <= K2` (`up` nearly along `d`); then `m[2] =
/// m[0] x m[1]` and `m[0] = m[1] x m[2]` ([`func_80015538`]), and `m[0]`,
/// `m[2]` normalised ([`func_800154D0`]). The rows are 16 bytes apart.
///
/// Frame (`sp - 0x28`): `s0` (`m`), `s1` (`d`), `s2` (`m + 0x10`), `s3` (`m
/// + 0x20`) at `+0x14..+0x20`, `ra` at `+0x24`, restored sign-extended.
/// Leaves `at = 0xBF800000`, `f0 = 0.0`, `f16 = 1.0`, `f12 = k`, `f2 =
/// -1.0`, `f14 = d.x`, the products and loads in `f4`..`f18`, `a3 = up`,
/// and the callees' registers.
///
/// Domain: the callees'; no NaN in `d`, `up`, `p`, `k` or the products and
/// sums.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80082440(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    let f = &mut ctx.fpr;
    g[SP] = addu(g[SP], (-0x28i64) as u64);
    f[0].set_u32l(0);
    f[12].set_u32l(lw(m, g[SP], 0x38) as u32);
    sw(m, g[SP], 0x24, g[RA]);
    sw(m, g[SP], 0x20, g[S3]);
    sw(m, g[SP], 0x1C, g[S2]);
    sw(m, g[SP], 0x18, g[S1]);
    sw(m, g[SP], 0x14, g[S0]);
    g[AT] = li(0x3F80_0000);
    f[16].set_u32l(g[AT] as u32);
    sw(m, g[A0], 0x30, u64::from(f[0].u32l()));
    sw(m, g[A0], 0x34, u64::from(f[0].u32l()));
    sw(m, g[A0], 0x38, u64::from(f[0].u32l()));
    sw(m, g[A0], 0x3C, u64::from(f[16].u32l()));
    // m[3] = d * k + p.
    f[4].set_u32l(lw(m, g[A2], 0) as u32);
    f[8].set_u32l(lw(m, g[A1], 0) as u32);
    g[AT] = li(0x800B_0000);
    f[6].set_fl(f[4].fl() * f[12].fl());
    g[S0] = g[A0];
    g[S1] = g[A2];
    f[10].set_fl(f[6].fl() + f[8].fl());
    sw(m, g[A0], 0x30, u64::from(f[10].u32l()));
    f[18].set_u32l(lw(m, g[A2], 4) as u32);
    f[6].set_u32l(lw(m, g[A1], 4) as u32);
    f[4].set_fl(f[18].fl() * f[12].fl());
    f[8].set_fl(f[4].fl() + f[6].fl());
    sw(m, g[A0], 0x34, u64::from(f[8].u32l()));
    f[10].set_u32l(lw(m, g[A2], 8) as u32);
    f[4].set_u32l(lw(m, g[A1], 8) as u32);
    f[18].set_fl(f[10].fl() * f[12].fl());
    f[6].set_fl(f[18].fl() + f[4].fl());
    sw(m, g[A0], 0x38, u64::from(f[6].u32l()));
    // c = up . d.
    f[10].set_u32l(lw(m, g[A2], 8) as u32);
    f[8].set_u32l(lw(m, g[A3], 8) as u32);
    f[6].set_u32l(lw(m, g[A3], 4) as u32);
    f[4].set_u32l(lw(m, g[A2], 4) as u32);
    f[18].set_fl(f[8].fl() * f[10].fl());
    f[10].set_u32l(lw(m, g[A3], 0) as u32);
    f[14].set_u32l(lw(m, g[A2], 0) as u32);
    f[8].set_fl(f[4].fl() * f[6].fl());
    f[4].set_fl(f[14].fl() * f[10].fl());
    f[10].set_u32l(lw(m, g[AT], -0x2330) as u32);
    g[AT] = li(0x800B_0000);
    f[6].set_fl(f[4].fl() + f[8].fl());
    f[2].set_fl(f[18].fl() + f[6].fl());
    let parallel = f[10].fl() <= f[2].fl() || {
        f[4].set_u32l(lw(m, g[AT], -0x232C) as u32);
        g[AT] = li(0xBF80_0000);
        f[2].fl() <= f[4].fl()
    };
    g[AT] = li(0xBF80_0000);
    f[2].set_u32l(g[AT] as u32);
    g[S3] = addu(g[S0], 0x20);
    g[S2] = addu(g[S0], 0x10);
    // m[1] = -d (each times -1.0), m[0] = up or (0, 0, 1).
    f[8].set_fl(f[14].fl() * f[2].fl());
    g[A2] = g[S2];
    g[A0] = g[S3];
    g[A1] = g[S0];
    sw(m, g[S0], 0x10, u64::from(f[8].u32l()));
    f[18].set_u32l(lw(m, g[S1], 4) as u32);
    f[6].set_fl(f[18].fl() * f[2].fl());
    sw(m, g[S0], 0x14, u64::from(f[6].u32l()));
    f[10].set_u32l(lw(m, g[S1], 8) as u32);
    if parallel {
        sw(m, g[S0], 8, u64::from(f[16].u32l()));
        sw(m, g[S0], 4, u64::from(f[0].u32l()));
        f[4].set_fl(f[10].fl() * f[2].fl());
        sw(m, g[S0], 0, u64::from(f[0].u32l()));
        sw(m, g[S0], 0x18, u64::from(f[4].u32l()));
    } else {
        f[4].set_fl(f[10].fl() * f[2].fl());
        sw(m, g[S0], 0x18, u64::from(f[4].u32l()));
        f[8].set_u32l(lw(m, g[A3], 0) as u32);
        sw(m, g[S0], 0, u64::from(f[8].u32l()));
        f[18].set_u32l(lw(m, g[A3], 4) as u32);
        sw(m, g[S0], 4, u64::from(f[18].u32l()));
        f[6].set_u32l(lw(m, g[A3], 8) as u32);
        sw(m, g[S0], 8, u64::from(f[6].u32l()));
    }
    call(imports::func_80015538, m, ctx);
    let g = &mut ctx.gpr;
    g[A0] = g[S0];
    g[A1] = g[S2];
    g[A2] = g[S3];
    call(imports::func_80015538, m, ctx);
    let g = &mut ctx.gpr;
    g[A0] = g[S0];
    call(imports::func_800154D0, m, ctx);
    let g = &mut ctx.gpr;
    g[A0] = g[S3];
    call(imports::func_800154D0, m, ctx);
    let g = &mut ctx.gpr;
    g[RA] = lw(m, g[SP], 0x24);
    g[S0] = lw(m, g[SP], 0x14);
    g[S1] = lw(m, g[SP], 0x18);
    g[S2] = lw(m, g[SP], 0x1C);
    g[S3] = lw(m, g[SP], 0x20);
    g[SP] = addu(g[SP], 0x28);
}

/// `func_800827E0(a, b, t, out)` (quaternion slerp in degrees, **guess**),
/// `t` the float in `a2`: with `c = b.w * a.w + ((a.x * b.x + a.y * b.y) +
/// a.z * b.z)` (in that order, nothing fused):
/// - `c < 0`: the result is `func_800827E0(-a, b, t, out)` (the negated
///   quaternion in the frame at `+0x28`; the recursion goes through the C);
/// - otherwise `c` is capped at 1.0 and `h` = [`func_80014F2C`]`(c)` (acos
///   in degrees). If `f64(h) <= [0x800ADCF0]` (a double): `k0 = 1 - t`,
///   `k1 = t`; else, with `s = sin_deg(h)` ([`func_80014CC0`], the cosines
///   unused): `k0 = sin_deg((1 - t) * h) / s`, `k1 = sin_deg(t * h) / s`.
///   Then `out.i = b.i * k1 + k0 * a.i` for `x, y, z, w` (each product in
///   that order, then the sum; not fused), each component stored before
///   the next is loaded.
///
/// Frame (`sp - 0x58`): `s0` (`a`), `s1` (`b`) at `+0x14`, `+0x18`, `ra` at
/// `+0x1C`, restored sign-extended; `out` spilled to its slot `+0x64` and
/// `t` to `+0x60` around the calls; the sines at `+0x40` (cosines `+0x3C`),
/// `s` at `+0x44`, `h` at `+0x4C`, `k0` at `+0x54`. Leaves `f16 = 1.0`,
/// `at`, the last component's products and sum in `f4`..`f18`, `f0 = k0`,
/// `f2 = k1`, `f14 = t`, `a3 = out`, and the callees' registers.
///
/// Domain: the callees'; no NaN in the components, `t` or the products.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_800827E0(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    let f = &mut ctx.fpr;
    g[SP] = addu(g[SP], (-0x58i64) as u64);
    sw(m, g[SP], 0x1C, g[RA]);
    sw(m, g[SP], 0x18, g[S1]);
    sw(m, g[SP], 0x14, g[S0]);
    f[6].set_u32l(lw(m, g[A1], 4) as u32);
    f[4].set_u32l(lw(m, g[A0], 4) as u32);
    f[10].set_u32l(lw(m, g[A1], 0) as u32);
    f[0].set_u32l(lw(m, g[A0], 0) as u32);
    f[8].set_fl(f[4].fl() * f[6].fl());
    f[6].set_u32l(lw(m, g[A0], 8) as u32);
    f[14].set_u32l(g[A2] as u32);
    f[18].set_fl(f[0].fl() * f[10].fl());
    f[10].set_u32l(lw(m, g[A1], 8) as u32);
    g[S0] = g[A0];
    g[S1] = g[A1];
    g[AT] = li(0x3F80_0000);
    f[4].set_fl(f[18].fl() + f[8].fl());
    f[18].set_fl(f[6].fl() * f[10].fl());
    f[10].set_u32l(lw(m, g[A0], 0xC) as u32);
    f[6].set_u32l(lw(m, g[A1], 0xC) as u32);
    f[8].set_fl(f[4].fl() + f[18].fl());
    f[4].set_fl(f[6].fl() * f[10].fl());
    f[18].set_u32l(0);
    f[12].set_fl(f[4].fl() + f[8].fl());
    if f[12].fl() < f[18].fl() {
        // c < 0: slerp from -a (through the C).
        f[6].set_fl(-f[0].fl());
        g[A2] = s32(f[14].u32l());
        sw(m, g[SP], 0x28, u64::from(f[6].u32l()));
        f[10].set_u32l(lw(m, g[A0], 4) as u32);
        f[4].set_fl(-f[10].fl());
        sw(m, g[SP], 0x2C, u64::from(f[4].u32l()));
        f[8].set_u32l(lw(m, g[A0], 8) as u32);
        f[18].set_fl(-f[8].fl());
        sw(m, g[SP], 0x30, u64::from(f[18].u32l()));
        f[6].set_u32l(lw(m, g[A0], 0xC) as u32);
        g[A0] = addu(g[SP], 0x28);
        f[10].set_fl(-f[6].fl());
        sw(m, g[SP], 0x34, u64::from(f[10].u32l()));
        call(imports::func_800827E0, m, ctx);
    } else {
        f[16].set_u32l(g[AT] as u32);
        if f[16].fl() < f[12].fl() {
            f[12].set_u32l(f[16].u32l());
        }
        sw(m, g[SP], 0x64, g[A3]);
        sw(m, g[SP], 0x60, u64::from(f[14].u32l()));
        call(imports::func_80014F2C, m, ctx);
        let g = &mut ctx.gpr;
        let f = &mut ctx.fpr;
        g[AT] = li(0x3F80_0000);
        f[16].set_u32l(g[AT] as u32);
        g[AT] = li(0x800B_0000);
        f[4].u64 = ld(m, g[AT], -0x2310);
        f[8].set_d(f64::from(f[0].fl()));
        g[A3] = lw(m, g[SP], 0x64);
        let tiny = f[8].d() <= f[4].d();
        f[14].set_u32l(lw(m, g[SP], 0x60) as u32);
        f[12].set_u32l(f[0].u32l());
        g[A1] = addu(g[SP], 0x40);
        g[A2] = addu(g[SP], 0x3C);
        if tiny {
            f[0].set_fl(f[16].fl() - f[14].fl());
            f[2].set_u32l(f[14].u32l());
        } else {
            // s = sin(h).
            sw(m, g[SP], 0x64, g[A3]);
            sw(m, g[SP], 0x4C, u64::from(f[12].u32l()));
            sw(m, g[SP], 0x60, u64::from(f[14].u32l()));
            call(imports::func_80014CC0, m, ctx);
            let g = &mut ctx.gpr;
            let f = &mut ctx.fpr;
            // k0 = sin((1 - t) h) / s.
            g[AT] = li(0x3F80_0000);
            f[16].set_u32l(g[AT] as u32);
            f[14].set_u32l(lw(m, g[SP], 0x60) as u32);
            f[10].set_u32l(lw(m, g[SP], 0x4C) as u32);
            f[18].set_u32l(lw(m, g[SP], 0x40) as u32);
            f[6].set_fl(f[16].fl() - f[14].fl());
            g[A1] = addu(g[SP], 0x40);
            g[A2] = addu(g[SP], 0x3C);
            sw(m, g[SP], 0x44, u64::from(f[18].u32l()));
            f[12].set_fl(f[6].fl() * f[10].fl());
            call(imports::func_80014CC0, m, ctx);
            let g = &mut ctx.gpr;
            let f = &mut ctx.fpr;
            // k1 = sin(t h) / s.
            f[4].set_u32l(lw(m, g[SP], 0x40) as u32);
            f[8].set_u32l(lw(m, g[SP], 0x44) as u32);
            f[14].set_u32l(lw(m, g[SP], 0x60) as u32);
            f[18].set_u32l(lw(m, g[SP], 0x4C) as u32);
            f[0].set_fl(f[4].fl() / f[8].fl());
            g[A1] = addu(g[SP], 0x40);
            g[A2] = addu(g[SP], 0x3C);
            f[12].set_fl(f[14].fl() * f[18].fl());
            sw(m, g[SP], 0x54, u64::from(f[0].u32l()));
            call(imports::func_80014CC0, m, ctx);
            let g = &mut ctx.gpr;
            let f = &mut ctx.fpr;
            f[6].set_u32l(lw(m, g[SP], 0x40) as u32);
            f[10].set_u32l(lw(m, g[SP], 0x44) as u32);
            g[A3] = lw(m, g[SP], 0x64);
            f[0].set_u32l(lw(m, g[SP], 0x54) as u32);
            f[2].set_fl(f[6].fl() / f[10].fl());
        }
        // out = b * k1 + k0 * a, component by component.
        let g = &mut ctx.gpr;
        let f = &mut ctx.fpr;
        for i in 0..4 {
            // a.i alternates between f18 and f8, b.i * k1 the other way.
            let (a, p) = if i % 2 == 0 { (18, 8) } else { (8, 18) };
            let off = 4 * i;
            f[4].set_u32l(lw(m, g[S1], off) as u32);
            f[a].set_u32l(lw(m, g[S0], off) as u32);
            f[p].set_fl(f[4].fl() * f[2].fl());
            f[6].set_fl(f[0].fl() * f[a].fl());
            f[10].set_fl(f[p].fl() + f[6].fl());
            sw(m, g[A3], off, u64::from(f[10].u32l()));
        }
    }
    let g = &mut ctx.gpr;
    g[RA] = lw(m, g[SP], 0x1C);
    g[S0] = lw(m, g[SP], 0x14);
    g[S1] = lw(m, g[SP], 0x18);
    g[SP] = addu(g[SP], 0x58);
}

/// `func_800829F4(out, q)` (a quaternion's axis and angle in degrees,
/// **guess**): with `L = z * z + (x * x + y * y)` of `q`'s first three
/// components (nothing fused) and `K = [0x800ADCF8]`: if `L < K` and `-L <
/// K`, `out = (0, 0, 1, 0)` (the words `+0`, `+4`, `+0xC` 0.0, then `+8` 1.0).
/// Otherwise `h` = [`func_80014F2C`]`(q.w)` (acos in degrees) and `s =
/// sin_deg(h)` ([`func_80014CC0`]); if `[0x800ADCFC] < s < [0x800ADD00]`
/// the same `(0, 0, 1, 0)`, else `out.w = h + h`, `out.xyz = q.xyz / s`
/// (each `s` re-read), normalised ([`func_800154D0`]).
///
/// Frame (`sp - 0x38`): `ra` at `+0x14`; `out`, `q` spilled to their slots
/// `+0x38`, `+0x3C` around the calls; the sine at `+0x30` (cosine `+0x2C`),
/// `h` at `+0x34`. Leaves `at`, `a3 = q`, `f0`/`f4`/`f8` 0.0 or 1.0 on the
/// degenerate paths, `f2`, `f12` = `L`'s parts or `h`, the quotients in
/// `f4`..`f18`, and the callees' registers.
///
/// Domain: the callees'; no NaN in `q`'s components (the products) or `h`.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_800829F4(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    let f = &mut ctx.fpr;
    'out: {
        g[SP] = addu(g[SP], (-0x38i64) as u64);
        sw(m, g[SP], 0x14, g[RA]);
        f[2].set_u32l(lw(m, g[A1], 0) as u32);
        f[12].set_u32l(lw(m, g[A1], 4) as u32);
        f[0].set_u32l(lw(m, g[A1], 8) as u32);
        f[4].set_fl(f[2].fl() * f[2].fl());
        g[AT] = li(0x800B_0000);
        f[16].set_u32l(lw(m, g[AT], -0x2308) as u32);
        f[6].set_fl(f[12].fl() * f[12].fl());
        g[A3] = g[A1];
        f[10].set_fl(f[0].fl() * f[0].fl());
        f[8].set_fl(f[4].fl() + f[6].fl());
        f[14].set_fl(f[10].fl() + f[8].fl());
        if f[14].fl() < f[16].fl() {
            f[18].set_fl(-f[14].fl());
            if f[18].fl() < f[16].fl() {
                f[4].set_u32l(li(0x3F80_0000) as u32);
                no_axis(m, g, f, 4);
                break 'out;
            }
        }
        f[12].set_u32l(lw(m, g[A3], 0xC) as u32);
        sw(m, g[SP], 0x3C, g[A3]);
        sw(m, g[SP], 0x38, g[A0]);
        call(imports::func_80014F2C, m, ctx);
        let g = &mut ctx.gpr;
        let f = &mut ctx.fpr;
        f[12].set_u32l(f[0].u32l());
        g[A1] = addu(g[SP], 0x30);
        g[A2] = addu(g[SP], 0x2C);
        sw(m, g[SP], 0x34, u64::from(f[0].u32l()));
        call(imports::func_80014CC0, m, ctx);
        let g = &mut ctx.gpr;
        let f = &mut ctx.fpr;
        g[AT] = li(0x800B_0000);
        f[0].set_u32l(lw(m, g[SP], 0x30) as u32);
        f[6].set_u32l(lw(m, g[AT], -0x2304) as u32);
        g[A0] = lw(m, g[SP], 0x38);
        g[A3] = lw(m, g[SP], 0x3C);
        let above = f[6].fl() < f[0].fl();
        f[2].set_u32l(lw(m, g[SP], 0x34) as u32);
        g[AT] = li(0x800B_0000);
        if above {
            f[10].set_u32l(lw(m, g[AT], -0x2300) as u32);
            if f[0].fl() < f[10].fl() {
                f[8].set_u32l(li(0x3F80_0000) as u32);
                no_axis(m, g, f, 8);
                break 'out;
            }
        }
        f[18].set_fl(f[2].fl() + f[2].fl());
        sw(m, g[A0], 0xC, u64::from(f[18].u32l()));
        for (k, (q, s, d)) in [(4, 6, 10), (8, 18, 4), (6, 10, 8)].into_iter().enumerate() {
            let off = 4 * k as i32;
            f[s].set_u32l(lw(m, g[SP], 0x30) as u32);
            f[q].set_u32l(lw(m, g[A3], off) as u32);
            f[d].set_fl(f[q].fl() / f[s].fl());
            sw(m, g[A0], off, u64::from(f[d].u32l()));
        }
        call(imports::func_800154D0, m, ctx);
    }
    let g = &mut ctx.gpr;
    g[RA] = lw(m, g[SP], 0x14);
    g[SP] = addu(g[SP], 0x38);
}

/// [`func_800829F4`]'s degenerate result: `out = (0, 0, 1, 0)` from `f0 =
/// 0.0` and `f[one] = 1.0` (already loaded, with `at` as the C leaves it),
/// stored `+0`, `+4`, `+0xC`, then `+8`.
fn no_axis(m: &mut Mem, g: &mut [u64; 32], f: &mut [Fpr; 32], one: usize) {
    f[0].set_u32l(0);
    g[AT] = li(0x3F80_0000);
    sw(m, g[A0], 0, u64::from(f[0].u32l()));
    sw(m, g[A0], 4, u64::from(f[0].u32l()));
    sw(m, g[A0], 0xC, u64::from(f[0].u32l()));
    sw(m, g[A0], 8, u64::from(f[one].u32l()));
}

/// `func_80082B38(q, aa)` (a quaternion from an axis and an angle in
/// degrees, **guess**): with `aa = (x, y, z, angle)`,
/// [`func_80014CC0`]`(angle * 0.5)` gives `s` and `c` (into the frame), the
/// axis is copied into the frame and normalised ([`func_800154D0`]) to `n`,
/// and `q = (n.x * s, n.y * s, n.z * s, c)` (each product in that order,
/// stored before the next).
///
/// Frame (`sp - 0x30`): `ra` at `+0x14`; `q`, `aa` spilled to their slots
/// `+0x30`, `+0x34`; `n` at `+0x18`, `c` at `+0x24`, `s` at `+0x28`. Leaves
/// `v0 = q`, `f8 = c`, the last product in `f6`, and the callees'
/// registers.
///
/// Domain: the callees'; no NaN in `angle`, the axis or the products.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80082B38(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    let f = &mut ctx.fpr;
    g[SP] = addu(g[SP], (-0x30i64) as u64);
    sw(m, g[SP], 0x14, g[RA]);
    sw(m, g[SP], 0x30, g[A0]);
    g[AT] = li(0x3F00_0000);
    f[6].set_u32l(g[AT] as u32);
    f[4].set_u32l(lw(m, g[A1], 0xC) as u32);
    g[A3] = g[A1];
    sw(m, g[SP], 0x34, g[A3]);
    f[12].set_fl(f[4].fl() * f[6].fl());
    g[A1] = addu(g[SP], 0x28);
    g[A2] = addu(g[SP], 0x24);
    call(imports::func_80014CC0, m, ctx);
    let g = &mut ctx.gpr;
    let f = &mut ctx.fpr;
    g[A3] = lw(m, g[SP], 0x34);
    g[A0] = addu(g[SP], 0x18);
    f[8].set_u32l(lw(m, g[A3], 0) as u32);
    sw(m, g[SP], 0x18, u64::from(f[8].u32l()));
    f[10].set_u32l(lw(m, g[A3], 4) as u32);
    sw(m, g[SP], 0x1C, u64::from(f[10].u32l()));
    f[16].set_u32l(lw(m, g[A3], 8) as u32);
    sw(m, g[SP], 0x20, u64::from(f[16].u32l()));
    call(imports::func_800154D0, m, ctx);
    let g = &mut ctx.gpr;
    let f = &mut ctx.fpr;
    f[18].set_u32l(lw(m, g[SP], 0x18) as u32);
    f[4].set_u32l(lw(m, g[SP], 0x28) as u32);
    g[V0] = lw(m, g[SP], 0x30);
    f[6].set_fl(f[18].fl() * f[4].fl());
    sw(m, g[V0], 0, u64::from(f[6].u32l()));
    f[10].set_u32l(lw(m, g[SP], 0x28) as u32);
    f[8].set_u32l(lw(m, g[SP], 0x1C) as u32);
    f[16].set_fl(f[8].fl() * f[10].fl());
    sw(m, g[V0], 4, u64::from(f[16].u32l()));
    f[4].set_u32l(lw(m, g[SP], 0x28) as u32);
    f[18].set_u32l(lw(m, g[SP], 0x20) as u32);
    f[6].set_fl(f[18].fl() * f[4].fl());
    sw(m, g[V0], 8, u64::from(f[6].u32l()));
    f[8].set_u32l(lw(m, g[SP], 0x24) as u32);
    sw(m, g[V0], 0xC, u64::from(f[8].u32l()));
    g[RA] = lw(m, g[SP], 0x14);
    g[SP] = addu(g[SP], 0x30);
}

/// `func_80082BE0()` (the game's random number generator, **guess**: a
/// `rand()`): on the first call (the byte `[0x800A6770]` clear) the state
/// `[0x80120C30]` is seeded with the low word of the 64-bit tick count
/// ([`func_800811DC`]'s `v1`) and the byte set to 1. Then `x = x *
/// 0x41C64E6D + 0x3039` (32-bit wrapping, the product's low word) is stored
/// and the result is `|x|` (32-bit), or 0 for `x = 0x80000000`.
///
/// Frame (`sp - 0x18`): `ra` at `+0x14`. Leaves `a0 = x`, `t8 = x -
/// 0x3039`, `at = 0x80120000`, `t6` the flag byte (and `t7 = 1` with the
/// seeding call's registers on the first call).
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80082BE0(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[T6] = li(0x800A_0000);
    g[T6] = lbu(m, g[T6], 0x6770);
    g[SP] = addu(g[SP], (-0x18i64) as u64);
    sw(m, g[SP], 0x14, g[RA]);
    if g[T6] == 0 {
        call(imports::func_800811DC, m, ctx);
        let g = &mut ctx.gpr;
        g[T7] = 1;
        g[AT] = li(0x800A_0000);
        sb(m, g[AT], 0x6770, g[T7]);
        g[AT] = li(0x8012_0000);
        sw(m, g[AT], 0xC30, g[V1]);
    }
    let g = &mut ctx.gpr;
    g[A0] = li(0x8012_0000);
    g[A0] = lw(m, g[A0], 0xC30);
    g[AT] = li(0x41C6_4E6D);
    let (lo, _) = multu(g[A0], g[AT]);
    g[AT] = li(0x8000_0000);
    g[V0] = 0;
    g[T8] = lo;
    g[A0] = addu(g[T8], 0x3039);
    let min = g[A0] == g[AT];
    g[AT] = li(0x8012_0000);
    sw(m, g[AT], 0xC30, g[A0]);
    if !min {
        g[V0] = if (g[A0] as i64) < 0 { subu(0, g[A0]) } else { g[A0] };
    }
    g[RA] = lw(m, g[SP], 0x14);
    g[SP] = addu(g[SP], 0x18);
}

/// `func_8008681C(out, m)` (inverse of a rotation plus translation, with
/// y and z swapped, **guess**): 4x4 row-major. `out`'s 3x3 is `m`'s
/// transposed with its second row negated into the third column and its
/// third row into the second: `out[i][0] = m[0][i]`, `out[i][2] =
/// -m[1][i]`, `out[i][1] = m[2][i]`; then `out[3][j] = -(out[2][j] t.z +
/// (t.x out[0][j] + t.y out[1][j]))` with `t = m[3]` (reading `out` back),
/// and the fourth column copied from `m`. Stores in the C's order.
///
/// Leaves `f4`..`f18` from the last steps.
///
/// Domain: canonical pointers, `out` disjoint from `m`; no NaN operands
/// (the negated entries included).
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8008681C(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    let f = &mut ctx.fpr;
    f[4].set_u32l(lw(m, g[A1], 0) as u32);
    sw(m, g[A0], 0, u64::from(f[4].u32l()));
    f[6].set_u32l(lw(m, g[A1], 4) as u32);
    sw(m, g[A0], 0x10, u64::from(f[6].u32l()));
    f[8].set_u32l(lw(m, g[A1], 8) as u32);
    sw(m, g[A0], 0x20, u64::from(f[8].u32l()));
    f[10].set_u32l(lw(m, g[A1], 0x10) as u32);
    f[16].set_fl(-f[10].fl());
    sw(m, g[A0], 8, u64::from(f[16].u32l()));
    f[18].set_u32l(lw(m, g[A1], 0x14) as u32);
    f[4].set_fl(-f[18].fl());
    sw(m, g[A0], 0x18, u64::from(f[4].u32l()));
    f[6].set_u32l(lw(m, g[A1], 0x18) as u32);
    f[8].set_fl(-f[6].fl());
    f[6].set_u32l(lw(m, g[A0], 0) as u32);
    sw(m, g[A0], 0x28, u64::from(f[8].u32l()));
    f[10].set_u32l(lw(m, g[A1], 0x20) as u32);
    sw(m, g[A0], 4, u64::from(f[10].u32l()));
    f[16].set_u32l(lw(m, g[A1], 0x24) as u32);
    sw(m, g[A0], 0x14, u64::from(f[16].u32l()));
    f[18].set_u32l(lw(m, g[A1], 0x28) as u32);
    f[16].set_u32l(lw(m, g[A0], 0x10) as u32);
    sw(m, g[A0], 0x24, u64::from(f[18].u32l()));
    f[4].set_u32l(lw(m, g[A1], 0x30) as u32);
    f[10].set_u32l(lw(m, g[A1], 0x34) as u32);
    f[8].set_fl(f[4].fl() * f[6].fl());
    f[6].set_u32l(lw(m, g[A0], 0x20) as u32);
    f[18].set_fl(f[10].fl() * f[16].fl());
    f[10].set_u32l(lw(m, g[A1], 0x38) as u32);
    f[16].set_fl(f[6].fl() * f[10].fl());
    f[10].set_u32l(lw(m, g[A0], 4) as u32);
    f[4].set_fl(f[8].fl() + f[18].fl());
    f[8].set_fl(f[16].fl() + f[4].fl());
    f[18].set_fl(-f[8].fl());
    f[8].set_u32l(lw(m, g[A0], 0x14) as u32);
    sw(m, g[A0], 0x30, u64::from(f[18].u32l()));
    f[6].set_u32l(lw(m, g[A1], 0x30) as u32);
    f[4].set_u32l(lw(m, g[A1], 0x34) as u32);
    f[16].set_fl(f[6].fl() * f[10].fl());
    f[10].set_u32l(lw(m, g[A0], 0x24) as u32);
    f[18].set_fl(f[4].fl() * f[8].fl());
    f[4].set_u32l(lw(m, g[A1], 0x38) as u32);
    f[8].set_fl(f[10].fl() * f[4].fl());
    f[4].set_u32l(lw(m, g[A0], 8) as u32);
    f[6].set_fl(f[16].fl() + f[18].fl());
    f[16].set_fl(f[8].fl() + f[6].fl());
    f[18].set_fl(-f[16].fl());
    f[16].set_u32l(lw(m, g[A0], 0x18) as u32);
    sw(m, g[A0], 0x34, u64::from(f[18].u32l()));
    f[10].set_u32l(lw(m, g[A1], 0x30) as u32);
    f[6].set_u32l(lw(m, g[A1], 0x34) as u32);
    f[8].set_fl(f[10].fl() * f[4].fl());
    f[4].set_u32l(lw(m, g[A0], 0x28) as u32);
    f[18].set_fl(f[6].fl() * f[16].fl());
    f[6].set_u32l(lw(m, g[A1], 0x38) as u32);
    f[16].set_fl(f[4].fl() * f[6].fl());
    f[10].set_fl(f[8].fl() + f[18].fl());
    f[8].set_fl(f[16].fl() + f[10].fl());
    f[18].set_fl(-f[8].fl());
    sw(m, g[A0], 0x38, u64::from(f[18].u32l()));
    f[4].set_u32l(lw(m, g[A1], 0xC) as u32);
    sw(m, g[A0], 0xC, u64::from(f[4].u32l()));
    f[6].set_u32l(lw(m, g[A1], 0x1C) as u32);
    sw(m, g[A0], 0x1C, u64::from(f[6].u32l()));
    f[16].set_u32l(lw(m, g[A1], 0x2C) as u32);
    sw(m, g[A0], 0x2C, u64::from(f[16].u32l()));
    f[10].set_u32l(lw(m, g[A1], 0x3C) as u32);
    sw(m, g[A0], 0x3C, u64::from(f[10].u32l()));
}
