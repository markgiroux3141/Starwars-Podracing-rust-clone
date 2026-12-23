//! The spline walker and point helpers, over splines as `spline_load`
//! (`crate::loader::func_80030174`) leaves them in RDRAM (NOTES.md, "Splines"
//! and "Depth-0 leaves ported in session 7"; `assets::Spline` decodes the
//! same format from the ROM).

// Ports keep N64Recomp's names (func_80005AFC), capitals included.
#![allow(non_snake_case)]

use crate::imports;
use crate::recomp::{addu, call, div, enter, fpu, ld, lh, li, lw, multu, reg::*, s32, sd, sll, slt, sra, srav, sw, RecompContext};

/// `func_8003A4A0(spline, i, out)`: the position (the float triple `+0x10`)
/// of point `i` (`84 * i`, 32-bit, unbounded) of the spline's points
/// (`[spline + 0xC]`, re-read before each word) copied to `out`.
///
/// Leaves `v0 = 84 i`, `t6`..`t1` = the points pointer and addresses,
/// `f4`/`f6`/`f8` = the words.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8003A4A0(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    let f = &mut ctx.fpr;
    g[V0] = sll(g[A1], 2);
    g[V0] = addu(g[V0], g[A1]);
    g[T6] = lw(m, g[A0], 0xC);
    g[V0] = sll(g[V0], 2);
    g[V0] = addu(g[V0], g[A1]);
    g[V0] = sll(g[V0], 2);
    g[T7] = addu(g[T6], g[V0]);
    f[4].set_u32l(lw(m, g[T7], 0x10) as u32);
    sw(m, g[A2], 0, u64::from(f[4].u32l()));
    g[T8] = lw(m, g[A0], 0xC);
    g[T9] = addu(g[T8], g[V0]);
    f[6].set_u32l(lw(m, g[T9], 0x14) as u32);
    sw(m, g[A2], 4, u64::from(f[6].u32l()));
    g[T0] = lw(m, g[A0], 0xC);
    g[T1] = addu(g[T0], g[V0]);
    f[8].set_u32l(lw(m, g[T1], 0x18) as u32);
    sw(m, g[A2], 8, u64::from(f[8].u32l()));
}

/// `84 * i` (0x54, a spline point) as the code computes it into `t`: `((i
/// << 2) + i) << 2`, `+ i`, `<< 2`.
fn point_offset(g: &mut [u64; 32], i: usize, t: usize) {
    g[t] = sll(g[i], 2);
    g[t] = addu(g[t], g[i]);
    g[t] = sll(g[t], 2);
    g[t] = addu(g[t], g[i]);
    g[t] = sll(g[t], 2);
}

/// `func_8003A4E8(spline, i)`: the first of point `i`'s ten halfwords at
/// `+0x40` (usually the point's own index; NOTES.md, "Splines"), signed.
/// Leaves `t6` = the points, `t7 = 84 * i`, `t8` = the point.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8003A4E8(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mem, ctx) = enter(rdram, ctx);
    let g = &mut ctx.gpr;
    point_offset(g, A1, T7);
    g[T6] = lw(&mem, g[A0], 0xC);
    g[T8] = addu(g[T6], g[T7]);
    g[V0] = lh(&mem, g[T8], 0x40);
}

/// `func_8003A50C(spline, id, from)`: the first point `i` in `from..count`
/// (signed; `count = [spline + 4]`) whose halfword `+0x40` equals `id`
/// (full 64-bit compare with the sign-extended halfword), else -1. Leaves
/// `v1` = the last index tried, `a2` = its point (or `from` if none was
/// tried), `t6` = the points, `t7 = 84 * from` (`5 * from` if none), `t8`
/// = the last halfword, `at` = the last bound test.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8003A50C(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mem, ctx) = enter(rdram, ctx);
    let m = &mem;
    let g = &mut ctx.gpr;
    g[V0] = lw(m, g[A0], 4);
    g[T7] = sll(g[A2], 2);
    g[T7] = addu(g[T7], g[A2]);
    g[AT] = slt(g[A2], g[V0]);
    g[V1] = g[A2];
    if g[AT] != 0 {
        g[T6] = lw(m, g[A0], 0xC);
        g[T7] = sll(g[T7], 2);
        g[T7] = addu(g[T7], g[A2]);
        g[T7] = sll(g[T7], 2);
        g[A2] = addu(g[T6], g[T7]);
        loop {
            g[T8] = lh(m, g[A2], 0x40);
            if g[A1] == g[T8] {
                g[V0] = g[V1];
                return;
            }
            g[V1] = addu(g[V1], 1);
            g[AT] = slt(g[V1], g[V0]);
            g[A2] = addu(g[A2], 0x54);
            if g[AT] == 0 {
                break;
            }
        }
    }
    g[V0] = u64::MAX;
}

/// `func_8003A568(w, k)`: for the spline walker `w` ([`func_8003ABA0`]):
/// with no path bits (`+0x2C == 0`), the point index `w[+0x10 + 4k]`;
/// otherwise the halfword `+0x42 + 2 * j` of that point (of spline `[w]`),
/// where `j` = the path bits shifted right (arithmetic) by `k` (low 5
/// bits), or the bits themselves for `k == 0`.
///
/// QUIRK: `j` is the whole shifted bit field, not one bit, so it can reach
/// far past the point's ten halfwords. Domain: that halfword in RDRAM.
/// Leaves `t6 = t8 = 4k`, `t9 = w + 4k`, and on the bits path `v1` = the
/// point index, `a2 = j`, `t0` = the spline, `t1` = its points, `t2 = 84 *
/// index`, `t3` = the point, `t4 = 2j`, `t5` = the address; `t7 = t9`
/// otherwise.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8003A568(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mem, ctx) = enter(rdram, ctx);
    let m = &mem;
    let g = &mut ctx.gpr;
    g[V0] = lw(m, g[A0], 0x2C);
    g[T8] = sll(g[A1], 2);
    g[T6] = sll(g[A1], 2);
    g[T9] = addu(g[A0], g[T8]);
    if g[V0] == 0 {
        g[T7] = addu(g[A0], g[T6]);
        g[V0] = lw(m, g[T7], 0x10);
        return;
    }
    g[V1] = lw(m, g[T9], 0x10);
    g[A2] = if g[A1] != 0 { srav(g[V0], g[A1]) } else { g[V0] };
    g[T0] = lw(m, g[A0], 0);
    g[T1] = lw(m, g[T0], 0xC);
    point_offset(g, V1, T2);
    g[T4] = sll(g[A2], 1);
    g[T3] = addu(g[T1], g[T2]);
    g[T5] = addu(g[T3], g[T4]);
    g[V0] = lh(m, g[T5], 0x42);
}

/// `func_8003A5D0(spline, flags, t, idx, out)` with the float `t` in `a2`
/// and `out` the stack argument `[sp + 0x10]` (evaluate a spline segment,
/// **guess**): with `T = (t^3, t^2, t, 1)` (in the frame, `1 * t` first),
/// weights `w = T × B` ([`func_80016DD8`]) for a basis `B` chosen by the
/// s16 type `[spline]`, and the records `r_k = [spline + 0xC] + 0x54 *
/// idx[k]` (`idx` four words), the control points are `P = (r_0 + 0x10,
/// r_1 + 0x10, r_2 + 0x10, r_3 + 0x10)` for type 0, else `(r_0 + 0x10, r_0
/// + 0x34, r_1 + 0x28, r_1 + 0x10)` (a point, its handles, the next
/// point). Each output is `s(Q) = w3 * Q_3 + ((Q_0 * w0 + Q_1 * w1) + Q_2 *
/// w2)` per component, not fused:
/// - always: the weights for `B` = `0x800A4750` (type 0), else
///   `0x800A4810`; with bit 0 of `flags`, `out[0..3] = s(P)`;
/// - bit 3: `out + 0x24 = (0, 0, 1)` for type 1, else `s(r_k + 0x1C)` (all
///   four records, with those weights);
/// - bit 1: `out + 0xC = s(P)` with the weights for `0x800A4790` /
///   `0x800A4850` (the tangent, **guess**);
/// - bit 2: `out + 0x18 = s(P)` with `0x800A47D0` / `0x800A4890`.
///
/// Frame (`sp - 0x68`): `s0` (`idx`) at `+0x14`, `s1` (`spline`) at
/// `+0x18`, `ra` at `+0x1C`, restored sign-extended; `flags` spilled to
/// its slot `+0x6C`; `w` at `+0x48`, `T` at `+0x58`, the control points'
/// addresses at `+0x38..+0x44` around the later calls. Leaves `t0 = out`,
/// `t1`..`t4` = `P`, `t5 = flags`, `a3 = 0x54`, the last output's FPRs,
/// and the callees' registers.
///
/// Domain: `t`, the weights, the points' components and every product and
/// partial sum of an output that runs not NaN (and the callee's).
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8003A5D0(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    let f = &mut ctx.fpr;
    g[AT] = li(0x3F80_0000);
    f[12].set_u32l(g[A2] as u32);
    f[4].set_u32l(g[AT] as u32);
    g[SP] = addu(g[SP], (-0x68i64) as u64);
    sw(m, g[SP], 0x1C, g[RA]);
    f[6].set_fl(f[4].fl() * f[12].fl());
    sw(m, g[SP], 0x18, g[S1]);
    sw(m, g[SP], 0x14, g[S0]);
    sw(m, g[SP], 0x6C, g[A1]);
    sw(m, g[SP], 0x64, u64::from(f[4].u32l()));
    g[S1] = g[A0];
    g[S0] = g[A3];
    f[8].set_fl(f[6].fl() * f[12].fl());
    sw(m, g[SP], 0x60, u64::from(f[6].u32l()));
    g[A1] = addu(g[SP], 0x58);
    g[A2] = li(0x800A_0000);
    f[10].set_fl(f[8].fl() * f[12].fl());
    sw(m, g[SP], 0x5C, u64::from(f[8].u32l()));
    sw(m, g[SP], 0x58, u64::from(f[10].u32l()));
    g[T6] = lh(m, g[A0], 0);
    g[A0] = addu(g[SP], 0x48);
    if g[T6] != 0 {
        g[A2] = addu(g[A2], 0x4810);
        call(imports::func_80016DD8, m, ctx);
        let g = &mut ctx.gpr;
        g[T7] = lw(m, g[S0], 0);
        g[A3] = 0x54;
        g[T9] = lw(m, g[S0], 4);
        let (lo, _) = multu(g[T7], g[A3]);
        g[V0] = lw(m, g[S1], 0xC);
        g[T8] = lo;
        g[V1] = addu(g[T8], g[V0]);
        g[T1] = addu(g[V1], 0x10);
        let (lo, _) = multu(g[T9], g[A3]);
        g[T2] = addu(g[V1], 0x34);
        g[T6] = lo;
        g[A0] = addu(g[T6], g[V0]);
        g[T3] = addu(g[A0], 0x28);
        g[T4] = addu(g[A0], 0x10);
    } else {
        g[A2] = li(0x800A_4750);
        g[A0] = addu(g[SP], 0x48);
        g[A1] = addu(g[SP], 0x58);
        call(imports::func_80016DD8, m, ctx);
        let g = &mut ctx.gpr;
        g[T7] = lw(m, g[S0], 0);
        g[A3] = 0x54;
        g[T9] = lw(m, g[S0], 4);
        let (lo, _) = multu(g[T7], g[A3]);
        g[T7] = lw(m, g[S0], 8);
        g[V0] = lw(m, g[S1], 0xC);
        g[T8] = lo;
        g[T1] = addu(g[T8], g[V0]);
        g[T1] = addu(g[T1], 0x10);
        let (lo, _) = multu(g[T9], g[A3]);
        g[T9] = lw(m, g[S0], 0xC);
        g[T6] = lo;
        g[T2] = addu(g[T6], g[V0]);
        g[T2] = addu(g[T2], 0x10);
        let (lo, _) = multu(g[T7], g[A3]);
        g[T8] = lo;
        g[T3] = addu(g[T8], g[V0]);
        g[T3] = addu(g[T3], 0x10);
        let (lo, _) = multu(g[T9], g[A3]);
        g[T6] = lo;
        g[T4] = addu(g[T6], g[V0]);
        g[T4] = addu(g[T4], 0x10);
    }
    let g = &mut ctx.gpr;
    let f = &mut ctx.fpr;
    g[T5] = lw(m, g[SP], 0x6C);
    f[18].set_u32l(lw(m, g[SP], 0x48) as u32);
    g[T7] = g[T5] & 1;
    g[T8] = g[T5] & 8;
    if g[T7] != 0 {
        f[16].set_u32l(lw(m, g[T1], 0) as u32);
        f[6].set_u32l(lw(m, g[T2], 0) as u32);
        f[8].set_u32l(lw(m, g[SP], 0x4C) as u32);
        f[4].set_fl(f[16].fl() * f[18].fl());
        f[18].set_u32l(lw(m, g[T3], 0) as u32);
        g[T0] = lw(m, g[SP], 0x78);
        f[10].set_fl(f[6].fl() * f[8].fl());
        f[6].set_u32l(lw(m, g[SP], 0x50) as u32);
        f[8].set_fl(f[18].fl() * f[6].fl());
        f[18].set_u32l(lw(m, g[T4], 0) as u32);
        f[16].set_fl(f[4].fl() + f[10].fl());
        f[10].set_u32l(lw(m, g[SP], 0x54) as u32);
        f[6].set_fl(f[10].fl() * f[18].fl());
        f[4].set_fl(f[16].fl() + f[8].fl());
        f[16].set_fl(f[6].fl() + f[4].fl());
        sw(m, g[T0], 0, u64::from(f[16].u32l()));
        f[10].set_u32l(lw(m, g[SP], 0x48) as u32);
        f[8].set_u32l(lw(m, g[T1], 4) as u32);
        f[4].set_u32l(lw(m, g[SP], 0x4C) as u32);
        f[6].set_u32l(lw(m, g[T2], 4) as u32);
        f[18].set_fl(f[8].fl() * f[10].fl());
        f[10].set_u32l(lw(m, g[T3], 4) as u32);
        f[16].set_fl(f[6].fl() * f[4].fl());
        f[6].set_u32l(lw(m, g[SP], 0x50) as u32);
        f[4].set_fl(f[10].fl() * f[6].fl());
        f[10].set_u32l(lw(m, g[T4], 4) as u32);
        f[8].set_fl(f[18].fl() + f[16].fl());
        f[16].set_u32l(lw(m, g[SP], 0x54) as u32);
        f[6].set_fl(f[16].fl() * f[10].fl());
        f[18].set_fl(f[8].fl() + f[4].fl());
        f[8].set_fl(f[6].fl() + f[18].fl());
        sw(m, g[T0], 4, u64::from(f[8].u32l()));
        f[16].set_u32l(lw(m, g[SP], 0x48) as u32);
        f[4].set_u32l(lw(m, g[T1], 8) as u32);
        f[18].set_u32l(lw(m, g[SP], 0x4C) as u32);
        f[6].set_u32l(lw(m, g[T2], 8) as u32);
        f[10].set_fl(f[4].fl() * f[16].fl());
        f[16].set_u32l(lw(m, g[T3], 8) as u32);
        f[8].set_fl(f[6].fl() * f[18].fl());
        f[6].set_u32l(lw(m, g[SP], 0x50) as u32);
        f[18].set_fl(f[16].fl() * f[6].fl());
        f[16].set_u32l(lw(m, g[T4], 8) as u32);
        f[4].set_fl(f[10].fl() + f[8].fl());
        f[8].set_u32l(lw(m, g[SP], 0x54) as u32);
        f[6].set_fl(f[8].fl() * f[16].fl());
        f[10].set_fl(f[4].fl() + f[18].fl());
        f[4].set_fl(f[6].fl() + f[10].fl());
        sw(m, g[T0], 8, u64::from(f[4].u32l()));
    }
    g[T0] = lw(m, g[SP], 0x78);
    if g[T8] != 0 {
        g[T9] = lh(m, g[S1], 0);
        g[AT] = 1;
        if g[T9] != g[AT] {
            g[T6] = lw(m, g[S0], 0);
            g[T8] = lw(m, g[S0], 4);
            g[V0] = lw(m, g[S1], 0xC);
            let (lo, _) = multu(g[T6], g[A3]);
            g[T6] = lw(m, g[S0], 8);
            f[16].set_u32l(lw(m, g[SP], 0x48) as u32);
            f[4].set_u32l(lw(m, g[SP], 0x4C) as u32);
            g[T7] = lo;
            g[V1] = addu(g[T7], g[V0]);
            f[8].set_u32l(lw(m, g[V1], 0x1C) as u32);
            let (lo, _) = multu(g[T8], g[A3]);
            g[T8] = lw(m, g[S0], 0xC);
            f[6].set_fl(f[8].fl() * f[16].fl());
            g[V1] = addu(g[V1], 0x1C);
            g[T9] = lo;
            g[A0] = addu(g[T9], g[V0]);
            f[10].set_u32l(lw(m, g[A0], 0x1C) as u32);
            let (lo, _) = multu(g[T6], g[A3]);
            g[A0] = addu(g[A0], 0x1C);
            f[18].set_fl(f[10].fl() * f[4].fl());
            f[10].set_u32l(lw(m, g[SP], 0x50) as u32);
            f[8].set_fl(f[6].fl() + f[18].fl());
            g[T7] = lo;
            g[A1] = addu(g[T7], g[V0]);
            f[16].set_u32l(lw(m, g[A1], 0x1C) as u32);
            let (lo, _) = multu(g[T8], g[A3]);
            f[18].set_u32l(lw(m, g[SP], 0x54) as u32);
            f[4].set_fl(f[16].fl() * f[10].fl());
            g[A1] = addu(g[A1], 0x1C);
            f[6].set_fl(f[8].fl() + f[4].fl());
            g[T9] = lo;
            g[A2] = addu(g[T9], g[V0]);
            f[16].set_u32l(lw(m, g[A2], 0x1C) as u32);
            g[A2] = addu(g[A2], 0x1C);
            f[10].set_fl(f[18].fl() * f[16].fl());
            f[8].set_fl(f[10].fl() + f[6].fl());
            sw(m, g[T0], 0x24, u64::from(f[8].u32l()));
            f[18].set_u32l(lw(m, g[SP], 0x48) as u32);
            f[4].set_u32l(lw(m, g[V1], 4) as u32);
            f[6].set_u32l(lw(m, g[SP], 0x4C) as u32);
            f[10].set_u32l(lw(m, g[A0], 4) as u32);
            f[16].set_fl(f[4].fl() * f[18].fl());
            f[18].set_u32l(lw(m, g[A1], 4) as u32);
            f[8].set_fl(f[10].fl() * f[6].fl());
            f[10].set_u32l(lw(m, g[SP], 0x50) as u32);
            f[6].set_fl(f[18].fl() * f[10].fl());
            f[18].set_u32l(lw(m, g[A2], 4) as u32);
            f[4].set_fl(f[16].fl() + f[8].fl());
            f[8].set_u32l(lw(m, g[SP], 0x54) as u32);
            f[10].set_fl(f[8].fl() * f[18].fl());
            f[16].set_fl(f[4].fl() + f[6].fl());
            f[4].set_fl(f[10].fl() + f[16].fl());
            sw(m, g[T0], 0x28, u64::from(f[4].u32l()));
            f[8].set_u32l(lw(m, g[SP], 0x48) as u32);
            f[6].set_u32l(lw(m, g[V1], 8) as u32);
            f[16].set_u32l(lw(m, g[SP], 0x4C) as u32);
            f[10].set_u32l(lw(m, g[A0], 8) as u32);
            f[18].set_fl(f[6].fl() * f[8].fl());
            f[8].set_u32l(lw(m, g[A1], 8) as u32);
            f[4].set_fl(f[10].fl() * f[16].fl());
            f[10].set_u32l(lw(m, g[SP], 0x50) as u32);
            f[16].set_fl(f[8].fl() * f[10].fl());
            f[8].set_u32l(lw(m, g[A2], 8) as u32);
            f[6].set_fl(f[18].fl() + f[4].fl());
            f[4].set_u32l(lw(m, g[SP], 0x54) as u32);
            f[10].set_fl(f[4].fl() * f[8].fl());
            f[18].set_fl(f[6].fl() + f[16].fl());
            f[6].set_fl(f[10].fl() + f[18].fl());
            sw(m, g[T0], 0x2C, u64::from(f[6].u32l()));
        } else {
            f[0].set_u32l(0);
            g[AT] = li(0x3F80_0000);
            f[18].set_u32l(g[AT] as u32);
            sw(m, g[T0], 0x24, u64::from(f[0].u32l()));
            sw(m, g[T0], 0x28, u64::from(f[0].u32l()));
            sw(m, g[T0], 0x2C, u64::from(f[18].u32l()));
        }
    }
    g[T6] = g[T5] & 2;
    if g[T6] == 0 {
        g[T8] = g[T5] & 4;
    } else {
        g[T7] = lh(m, g[S1], 0);
        g[A0] = addu(g[SP], 0x48);
        g[A1] = addu(g[SP], 0x58);
        g[A2] = li(0x800A_0000);
        if g[T7] != 0 {
            g[A2] = addu(g[A2], 0x4850);
            sw(m, g[SP], 0x44, g[T1]);
            sw(m, g[SP], 0x40, g[T2]);
            sw(m, g[SP], 0x3C, g[T3]);
            sw(m, g[SP], 0x38, g[T4]);
            call(imports::func_80016DD8, m, ctx);
            let g = &mut ctx.gpr;
            g[T0] = lw(m, g[SP], 0x78);
            g[T1] = lw(m, g[SP], 0x44);
            g[T2] = lw(m, g[SP], 0x40);
            g[T3] = lw(m, g[SP], 0x3C);
            g[T4] = lw(m, g[SP], 0x38);
        } else {
            g[A2] = li(0x800A_4790);
            g[A0] = addu(g[SP], 0x48);
            g[A1] = addu(g[SP], 0x58);
            sw(m, g[SP], 0x44, g[T1]);
            sw(m, g[SP], 0x40, g[T2]);
            sw(m, g[SP], 0x3C, g[T3]);
            sw(m, g[SP], 0x38, g[T4]);
            call(imports::func_80016DD8, m, ctx);
            let g = &mut ctx.gpr;
            g[T0] = lw(m, g[SP], 0x78);
            g[T1] = lw(m, g[SP], 0x44);
            g[T2] = lw(m, g[SP], 0x40);
            g[T3] = lw(m, g[SP], 0x3C);
            g[T4] = lw(m, g[SP], 0x38);
        }
        let g = &mut ctx.gpr;
        let f = &mut ctx.fpr;
        f[16].set_u32l(lw(m, g[T1], 0) as u32);
        f[4].set_u32l(lw(m, g[SP], 0x48) as u32);
        f[10].set_u32l(lw(m, g[T2], 0) as u32);
        f[18].set_u32l(lw(m, g[SP], 0x4C) as u32);
        f[8].set_fl(f[16].fl() * f[4].fl());
        f[4].set_u32l(lw(m, g[T3], 0) as u32);
        f[6].set_fl(f[10].fl() * f[18].fl());
        f[10].set_u32l(lw(m, g[SP], 0x50) as u32);
        f[18].set_fl(f[4].fl() * f[10].fl());
        f[4].set_u32l(lw(m, g[T4], 0) as u32);
        f[16].set_fl(f[8].fl() + f[6].fl());
        f[6].set_u32l(lw(m, g[SP], 0x54) as u32);
        f[10].set_fl(f[6].fl() * f[4].fl());
        f[8].set_fl(f[16].fl() + f[18].fl());
        f[16].set_fl(f[10].fl() + f[8].fl());
        sw(m, g[T0], 0xC, u64::from(f[16].u32l()));
        f[6].set_u32l(lw(m, g[SP], 0x48) as u32);
        f[18].set_u32l(lw(m, g[T1], 4) as u32);
        f[8].set_u32l(lw(m, g[SP], 0x4C) as u32);
        f[10].set_u32l(lw(m, g[T2], 4) as u32);
        f[4].set_fl(f[18].fl() * f[6].fl());
        f[6].set_u32l(lw(m, g[T3], 4) as u32);
        f[16].set_fl(f[10].fl() * f[8].fl());
        f[10].set_u32l(lw(m, g[SP], 0x50) as u32);
        f[8].set_fl(f[6].fl() * f[10].fl());
        f[6].set_u32l(lw(m, g[T4], 4) as u32);
        f[18].set_fl(f[4].fl() + f[16].fl());
        f[16].set_u32l(lw(m, g[SP], 0x54) as u32);
        f[10].set_fl(f[16].fl() * f[6].fl());
        f[4].set_fl(f[18].fl() + f[8].fl());
        f[18].set_fl(f[10].fl() + f[4].fl());
        sw(m, g[T0], 0x10, u64::from(f[18].u32l()));
        f[16].set_u32l(lw(m, g[SP], 0x48) as u32);
        f[8].set_u32l(lw(m, g[T1], 8) as u32);
        f[4].set_u32l(lw(m, g[SP], 0x4C) as u32);
        f[10].set_u32l(lw(m, g[T2], 8) as u32);
        f[6].set_fl(f[8].fl() * f[16].fl());
        f[16].set_u32l(lw(m, g[T3], 8) as u32);
        f[18].set_fl(f[10].fl() * f[4].fl());
        f[10].set_u32l(lw(m, g[SP], 0x50) as u32);
        f[4].set_fl(f[16].fl() * f[10].fl());
        f[16].set_u32l(lw(m, g[T4], 8) as u32);
        f[8].set_fl(f[6].fl() + f[18].fl());
        f[18].set_u32l(lw(m, g[SP], 0x54) as u32);
        f[10].set_fl(f[18].fl() * f[16].fl());
        f[6].set_fl(f[8].fl() + f[4].fl());
        f[8].set_fl(f[10].fl() + f[6].fl());
        sw(m, g[T0], 0x14, u64::from(f[8].u32l()));
        g[T5] = lw(m, g[SP], 0x6C);
        g[T8] = g[T5] & 4;
    }
    let g = &mut ctx.gpr;
    if g[T8] == 0 {
        g[RA] = lw(m, g[SP], 0x1C);
    } else {
        g[T9] = lh(m, g[S1], 0);
        g[A0] = addu(g[SP], 0x48);
        g[A1] = addu(g[SP], 0x58);
        g[A2] = li(0x800A_0000);
        if g[T9] != 0 {
            g[A2] = addu(g[A2], 0x4890);
            sw(m, g[SP], 0x44, g[T1]);
            sw(m, g[SP], 0x40, g[T2]);
            sw(m, g[SP], 0x3C, g[T3]);
            sw(m, g[SP], 0x38, g[T4]);
            call(imports::func_80016DD8, m, ctx);
            let g = &mut ctx.gpr;
            g[T0] = lw(m, g[SP], 0x78);
            g[T1] = lw(m, g[SP], 0x44);
            g[T2] = lw(m, g[SP], 0x40);
            g[T3] = lw(m, g[SP], 0x3C);
            g[T4] = lw(m, g[SP], 0x38);
        } else {
            g[A2] = li(0x800A_47D0);
            g[A0] = addu(g[SP], 0x48);
            g[A1] = addu(g[SP], 0x58);
            sw(m, g[SP], 0x44, g[T1]);
            sw(m, g[SP], 0x40, g[T2]);
            sw(m, g[SP], 0x3C, g[T3]);
            sw(m, g[SP], 0x38, g[T4]);
            call(imports::func_80016DD8, m, ctx);
            let g = &mut ctx.gpr;
            g[T0] = lw(m, g[SP], 0x78);
            g[T1] = lw(m, g[SP], 0x44);
            g[T2] = lw(m, g[SP], 0x40);
            g[T3] = lw(m, g[SP], 0x3C);
            g[T4] = lw(m, g[SP], 0x38);
        }
        let g = &mut ctx.gpr;
        let f = &mut ctx.fpr;
        f[4].set_u32l(lw(m, g[T1], 0) as u32);
        f[18].set_u32l(lw(m, g[SP], 0x48) as u32);
        f[10].set_u32l(lw(m, g[T2], 0) as u32);
        f[6].set_u32l(lw(m, g[SP], 0x4C) as u32);
        f[16].set_fl(f[4].fl() * f[18].fl());
        f[18].set_u32l(lw(m, g[T3], 0) as u32);
        f[8].set_fl(f[10].fl() * f[6].fl());
        f[10].set_u32l(lw(m, g[SP], 0x50) as u32);
        f[6].set_fl(f[18].fl() * f[10].fl());
        f[18].set_u32l(lw(m, g[T4], 0) as u32);
        f[4].set_fl(f[16].fl() + f[8].fl());
        f[8].set_u32l(lw(m, g[SP], 0x54) as u32);
        f[10].set_fl(f[8].fl() * f[18].fl());
        f[16].set_fl(f[4].fl() + f[6].fl());
        f[4].set_fl(f[10].fl() + f[16].fl());
        sw(m, g[T0], 0x18, u64::from(f[4].u32l()));
        f[8].set_u32l(lw(m, g[SP], 0x48) as u32);
        f[6].set_u32l(lw(m, g[T1], 4) as u32);
        f[16].set_u32l(lw(m, g[SP], 0x4C) as u32);
        f[10].set_u32l(lw(m, g[T2], 4) as u32);
        f[18].set_fl(f[6].fl() * f[8].fl());
        f[8].set_u32l(lw(m, g[T3], 4) as u32);
        f[4].set_fl(f[10].fl() * f[16].fl());
        f[10].set_u32l(lw(m, g[SP], 0x50) as u32);
        f[16].set_fl(f[8].fl() * f[10].fl());
        f[8].set_u32l(lw(m, g[T4], 4) as u32);
        f[6].set_fl(f[18].fl() + f[4].fl());
        f[4].set_u32l(lw(m, g[SP], 0x54) as u32);
        f[10].set_fl(f[4].fl() * f[8].fl());
        f[18].set_fl(f[6].fl() + f[16].fl());
        f[6].set_fl(f[10].fl() + f[18].fl());
        sw(m, g[T0], 0x1C, u64::from(f[6].u32l()));
        f[4].set_u32l(lw(m, g[SP], 0x48) as u32);
        f[16].set_u32l(lw(m, g[T1], 8) as u32);
        f[18].set_u32l(lw(m, g[SP], 0x4C) as u32);
        f[10].set_u32l(lw(m, g[T2], 8) as u32);
        f[8].set_fl(f[16].fl() * f[4].fl());
        f[4].set_u32l(lw(m, g[T3], 8) as u32);
        f[6].set_fl(f[10].fl() * f[18].fl());
        f[10].set_u32l(lw(m, g[SP], 0x50) as u32);
        f[18].set_fl(f[4].fl() * f[10].fl());
        f[4].set_u32l(lw(m, g[T4], 8) as u32);
        f[16].set_fl(f[8].fl() + f[6].fl());
        f[6].set_u32l(lw(m, g[SP], 0x54) as u32);
        f[10].set_fl(f[6].fl() * f[4].fl());
        f[8].set_fl(f[16].fl() + f[18].fl());
        f[16].set_fl(f[10].fl() + f[8].fl());
        sw(m, g[T0], 0x20, u64::from(f[16].u32l()));
        g[RA] = lw(m, g[SP], 0x1C);
    }
    let g = &mut ctx.gpr;
    g[S0] = lw(m, g[SP], 0x14);
    g[S1] = lw(m, g[SP], 0x18);
    g[SP] = addu(g[SP], 0x68);
}

/// `func_8003ABA0(spline, dir, w)`: step the spline walker `w` one point,
/// forward if `(s16) dir == 1`, otherwise backward. `spline` is a loaded
/// spline header (`+0` the flag halfword F, `+0xC` the points; NOTES.md,
/// "Splines"). The walker holds point indices `+0x10` (current), `+0x14`,
/// `+0x18`, `+0x1C`, end flags `+0x20` (forward) and `+0x24` (backward),
/// a choice `+0x28` for forks, path bits `+0x2C`, and a float `+8`.
///
/// Forward: clear `+0x24`. Unless `+0x20` is already set, take point `p =
/// +0x14` (F != 0) or `+0x1C` (F == 0). With no successors: `+0x20 = 1`,
/// `+8 = 1.0`, the result -1. Otherwise successor `k = choice` if `choice
/// < count`, else `choice % count` (signed, truncated to s16 either way),
/// and the path bits become `(bits >> 1) | k` (F != 0) or `(bits >> 1) | (k
/// << 2)` (arithmetic shift). Then, if `+0x20` is (still) clear:
/// `+0x10 = +0x14`, and with F != 0 `+0x14` = the successor; with F == 0
/// `+0x14, +0x18, +0x1C = +0x18, +0x1C, successor`.
///
/// Backward: clear `+0x20`. Unless `+0x24` is already set, take point `p =
/// +0x10`. With no predecessors: `+0x24 = 1`, `+8 = 0.0`. Otherwise the
/// predecessor `choice < count ? pred[choice] : pred[choice % count]` (not
/// truncated), the path bits become `(bits << 1) & 1` (F != 0; QUIRK: that
/// is always 0) or `(bits << 1) & 7`, and gain bit 0 unless the
/// predecessor's first successor is the current point. Then, if `+0x24` is
/// clear: with F == 0, `+0x1C, +0x18 = +0x18, +0x14`; and `+0x14 = +0x10`,
/// `+0x10` = the predecessor.
///
/// `dir` is spilled to its slot `[sp + 4]`, and the chosen point (or -1)
/// is kept in the frame at `[sp - 8]`. QUIRK: when the end flag was already
/// set, `a1` is loaded from that frame word without it being written, an
/// uninitialised stack read (it only reaches `a1`). Point indices go
/// through `multu` by 0x54, so only their low 32 bits count.
///
/// Domain: a nonzero count before each `%` (so neither IDO divide check,
/// `do_break`, is reached: `choice % count` runs only when `choice >=
/// count`, which excludes `count == -1` with `choice = INT_MIN`), and the
/// points in RDRAM. Leaves `a3` = 1 or the choice, `v0`, `v1` = the point,
/// `t0 = 0x54` or `k`, `at`, the loads in `t1`..`t9`, and `f4 = 1.0` or `f6
/// = 0.0` at an end.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8003ABA0(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-8i64) as u64);
    g[T6] = sll(g[A1], 16);
    g[T7] = sra(g[T6], 16);
    sw(m, g[SP], 0xC, g[A1]);
    g[A3] = 1;
    g[A1] = g[T7];
    if g[T7] == g[A3] {
        // Forward.
        g[V0] = lw(m, g[A2], 0x20);
        sw(m, g[A2], 0x24, 0);
        if g[V0] == 0 {
            g[V0] = lh(m, g[A0], 0);
            g[AT] = li(0x3F80_0000); // 1.0
            let (p, pt, points) = if g[V0] != 0 { (T2, T3, T4) } else { (T8, T9, T1) };
            g[p] = lw(m, g[A2], if g[V0] != 0 { 0x14 } else { 0x1C });
            g[T0] = 0x54;
            g[points] = lw(m, g[A0], 0xC);
            g[pt] = multu(g[p], g[T0]).0;
            g[V1] = addu(g[pt], g[points]);
            g[A1] = lh(m, g[V1], 0);
            if g[A1] == 0 {
                ctx.fpr[4].set_u32l(g[AT] as u32);
                g[A1] = u64::MAX;
                sw(m, g[A2], 0x20, g[A3]);
                sw(m, g[A2], 8, u64::from(ctx.fpr[4].u32l()));
                sw(m, g[SP], 0, g[A1]);
                g[V0] = g[A3];
            } else {
                g[A3] = lw(m, g[A2], 0x28);
                g[AT] = slt(g[A3], g[A1]);
                if g[AT] == 0 {
                    g[T0] = div(g[A3], g[A1]).1;
                    g[T6] = sll(g[T0], 16);
                    g[T7] = sra(g[T6], 16);
                    g[T0] = g[T7];
                    if g[A1] == 0 {
                        imports::runtime::do_break(0x8003_AC7C);
                    }
                    g[AT] = u64::MAX;
                    let minus_one = g[A1] == g[AT];
                    g[AT] = li(0x8000_0000);
                    if minus_one && g[A3] == g[AT] {
                        imports::runtime::do_break(0x8003_AC94);
                    }
                } else {
                    g[T0] = sll(g[A3], 16);
                    g[T5] = sra(g[T0], 16);
                    g[T0] = g[T5];
                }
                g[T8] = sll(g[T0], 1);
                g[T9] = addu(g[V1], g[T8]);
                g[A1] = lh(m, g[T9], 4);
                if g[V0] != 0 {
                    g[T5] = lw(m, g[A2], 0x2C);
                    g[V0] = lw(m, g[A2], 0x20);
                    g[T6] = sra(g[T5], 1);
                    g[T7] = g[T6] | g[T0];
                    sw(m, g[A2], 0x2C, g[T7]);
                } else {
                    g[T1] = lw(m, g[A2], 0x2C);
                    g[T3] = sll(g[T0], 2);
                    g[V0] = lw(m, g[A2], 0x20);
                    g[T2] = sra(g[T1], 1);
                    g[T4] = g[T2] | g[T3];
                    sw(m, g[A2], 0x2C, g[T4]);
                }
                sw(m, g[SP], 0, g[A1]);
            }
        }
        g[A1] = lw(m, g[SP], 0); // QUIRK: never written if the end flag was set
        if g[V0] == 0 {
            g[T8] = lw(m, g[A2], 0x14);
            sw(m, g[A2], 0x10, g[T8]);
            g[T9] = lh(m, g[A0], 0);
            if g[T9] != 0 {
                sw(m, g[A2], 0x14, g[A1]);
            } else {
                g[T1] = lw(m, g[A2], 0x18);
                g[T2] = lw(m, g[A2], 0x1C);
                sw(m, g[A2], 0x1C, g[A1]);
                sw(m, g[A2], 0x14, g[T1]);
                sw(m, g[A2], 0x18, g[T2]);
            }
        }
    } else {
        // Backward.
        g[T3] = lw(m, g[A2], 0x24);
        sw(m, g[A2], 0x20, 0);
        if g[T3] == 0 {
            g[T4] = lw(m, g[A2], 0x10);
            g[T0] = 0x54;
            g[T6] = lw(m, g[A0], 0xC);
            g[T5] = multu(g[T4], g[T0]).0;
            g[V1] = addu(g[T5], g[T6]);
            g[V0] = lh(m, g[V1], 2);
            if g[V0] == 0 {
                ctx.fpr[6].set_u32l(0);
                g[A1] = u64::MAX;
                sw(m, g[A2], 0x24, g[A3]);
                sw(m, g[A2], 8, u64::from(ctx.fpr[6].u32l()));
                sw(m, g[SP], 0, g[A1]);
            } else {
                g[A3] = lw(m, g[A2], 0x28);
                g[AT] = slt(g[A3], g[V0]);
                if g[AT] == 0 {
                    g[T9] = div(g[A3], g[V0]).1;
                    g[T1] = sll(g[T9], 1);
                    g[T2] = addu(g[V1], g[T1]);
                    g[A1] = lh(m, g[T2], 8);
                    if g[V0] == 0 {
                        imports::runtime::do_break(0x8003_ADA4);
                    }
                    g[AT] = u64::MAX;
                    let minus_one = g[V0] == g[AT];
                    g[AT] = li(0x8000_0000);
                    if minus_one && g[A3] == g[AT] {
                        imports::runtime::do_break(0x8003_ADBC);
                    }
                } else {
                    g[T7] = sll(g[A3], 1);
                    g[T8] = addu(g[V1], g[T7]);
                    g[A1] = lh(m, g[T8], 8);
                }
                g[T3] = lh(m, g[A0], 0);
                if g[T3] != 0 {
                    g[T7] = lw(m, g[A2], 0x2C);
                    g[T8] = sll(g[T7], 1);
                    g[T9] = g[T8] & 1; // QUIRK: always 0
                    sw(m, g[A2], 0x2C, g[T9]);
                } else {
                    g[T4] = lw(m, g[A2], 0x2C);
                    g[T5] = sll(g[T4], 1);
                    g[T6] = g[T5] & 7;
                    sw(m, g[A2], 0x2C, g[T6]);
                }
                // Bit 0 unless we came from the predecessor's first successor.
                let lo = multu(g[A1], g[T0]).0;
                sw(m, g[SP], 0, g[A1]);
                g[T2] = lw(m, g[A0], 0xC);
                g[T1] = lw(m, g[A2], 0x10);
                g[T3] = lo;
                g[T4] = addu(g[T2], g[T3]);
                g[T5] = lh(m, g[T4], 4);
                if g[T1] != g[T5] {
                    g[T6] = lw(m, g[A2], 0x2C);
                    g[T7] = g[T6] | 1;
                    sw(m, g[A2], 0x2C, g[T7]);
                    sw(m, g[SP], 0, g[A1]);
                }
            }
        }
        g[T8] = lw(m, g[A2], 0x24);
        g[A1] = lw(m, g[SP], 0); // QUIRK: never written if the end flag was set
        if g[T8] == 0 {
            g[T9] = lh(m, g[A0], 0);
            if g[T9] == 0 {
                g[T2] = lw(m, g[A2], 0x18);
                g[T3] = lw(m, g[A2], 0x14);
                sw(m, g[A2], 0x1C, g[T2]);
                sw(m, g[A2], 0x18, g[T3]);
            }
            g[T4] = lw(m, g[A2], 0x10);
            sw(m, g[A2], 0x10, g[A1]);
            sw(m, g[A2], 0x14, g[T4]);
        }
    }
    g[SP] = addu(g[SP], 8);
}

/// `func_8003AE64(w, out)` (advance a spline walker by its speed and
/// evaluate it, **guess**): `w` is a walker as [`func_8003ABA0`] steps it
/// (`+0` the spline, `+4` the speed `s`, `+8` the position `t` in the
/// segment, `+0xC` a length, `+0x10..+0x1C` the four point indices, `+0x20`
/// / `+0x24` the forward / backward end flags).
/// 1. If `0 < s` with `+0x20` clear, or `s < 0` with `+0x24` clear: `d =
///    f32(f64(s) * [FRAME_TIME])` (a double product narrowed to nearest),
///    `t = t + d` stored, and `+0x20 = 0` if `d < 0`, else `+0x24 = 0` if `0
///    < d` (neither for a zero `d`).
/// 2. While `1.0 <= t` with `+0x20` clear: `t = t - 1.0` stored and
///    [`func_8003ABA0`]`([w], 1, w)` steps forward; `t` re-read. (The flag
///    is tested before the first step and after each.)
/// 3. While `t < 0.0` with `+0x24` clear: `t = t + 1.0` stored,
///    [`func_8003ABA0`]`([w], 2, w)` steps backward; `t` re-read.
/// 4. `t < 0.0` stores `+8 = 0.0`, then `1.0 < t` stores `+8 = 1.0` (each
///    re-read).
/// 5. [`func_8003A5D0`]`([w], 0xB, t, w + 0x10, out)` (position, tangent and
///    up vector into `out`), and `+0xC` = the tangent's length
///    ([`func_800153C0`]`(out + 0xC)`).
///
/// Frame (`sp - 0x40`): `f20`, `f22`, `f24` (64-bit) at `+0x20`, `+0x28`,
/// `+0x30`, `s0` (holding `w`) at `+0x38`, `ra` at `+0x3C`, restored
/// (`s0`, `ra` sign-extended); `out` spilled to its slot `+0x44` and passed
/// at `+0x10`. Leaves `a1 = 0xB` (until the callees), `a3 = w + 0x10`, `t2
/// = out`, `t6`..`t9`, `t0`, `t1` the flags read, `f4`, `f18` the last
/// sums of the loops, `at`, `f0`/`f2`/`f6`..`f16` of step 1, and the
/// callees' registers.
///
/// Domain: the callees'; `s` and the frame time with a non-NaN product
/// where step 1 runs; `t` (and `t + d`) not NaN and small enough that the
/// loops end (each step changes `t` by 1.0 until a callee sets an end
/// flag).
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8003AE64(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    let f = &mut ctx.fpr;
    g[SP] = addu(g[SP], (-0x40i64) as u64);
    sd(m, g[SP], 0x30, f[24].u64);
    sw(m, g[SP], 0x3C, g[RA]);
    sw(m, g[SP], 0x38, g[S0]);
    sd(m, g[SP], 0x28, f[22].u64);
    sd(m, g[SP], 0x20, f[20].u64);
    sw(m, g[SP], 0x44, g[A1]);
    f[24].set_u32l(0);
    f[2].set_u32l(lw(m, g[A0], 4) as u32);
    g[S0] = g[A0];
    // Step 1: the flag of the direction of `s` must be clear.
    let mut advance = false;
    if f[24].fl() < f[2].fl() {
        g[T6] = lw(m, g[A0], 0x20);
        advance = g[T6] == 0;
    } else if f[2].fl() < f[24].fl() {
        g[T7] = lw(m, g[S0], 0x24);
        advance = g[T7] == 0;
    }
    if advance {
        g[AT] = li(0x8012_0000);
        f[6].u64 = ld(m, g[AT], 0xBF0);
        f[4].set_d(f64::from(f[2].fl()));
        f[10].set_u32l(lw(m, g[S0], 8) as u32);
        f[8].set_d(f[4].d() * f[6].d());
        f[0].set_fl(fpu::cvt_s_d(f[8].d(), fpu::NEAREST));
        let back = f[0].fl() < f[24].fl();
        f[16].set_fl(f[10].fl() + f[0].fl());
        sw(m, g[S0], 8, u64::from(f[16].u32l()));
        if back {
            sw(m, g[S0], 0x20, 0);
        } else if f[24].fl() < f[0].fl() {
            sw(m, g[S0], 0x24, 0);
        }
    }
    g[AT] = li(0x3F80_0000);
    f[22].set_u32l(g[AT] as u32);
    // Step 2: forward.
    f[20].set_u32l(lw(m, g[S0], 8) as u32);
    if f[22].fl() <= f[20].fl() {
        g[T8] = lw(m, g[S0], 0x20);
        if g[T8] == 0 {
            f[18].set_fl(f[20].fl() - f[22].fl());
            loop {
                let g = &mut ctx.gpr;
                let f = &mut ctx.fpr;
                g[A0] = lw(m, g[S0], 0);
                g[A1] = 1;
                g[A2] = g[S0];
                sw(m, g[S0], 8, u64::from(f[18].u32l()));
                call(imports::func_8003ABA0, m, ctx);
                let g = &mut ctx.gpr;
                let f = &mut ctx.fpr;
                f[20].set_u32l(lw(m, g[S0], 8) as u32);
                if !(f[22].fl() <= f[20].fl()) {
                    break;
                }
                g[T9] = lw(m, g[S0], 0x20);
                if g[T9] != 0 {
                    break;
                }
                f[18].set_fl(f[20].fl() - f[22].fl());
            }
        }
    }
    // Step 3: backward.
    let g = &mut ctx.gpr;
    let f = &mut ctx.fpr;
    if f[20].fl() < f[24].fl() {
        g[T0] = lw(m, g[S0], 0x24);
        if g[T0] == 0 {
            f[4].set_fl(f[20].fl() + f[22].fl());
            loop {
                let g = &mut ctx.gpr;
                let f = &mut ctx.fpr;
                g[A0] = lw(m, g[S0], 0);
                g[A1] = 2;
                g[A2] = g[S0];
                sw(m, g[S0], 8, u64::from(f[4].u32l()));
                call(imports::func_8003ABA0, m, ctx);
                let g = &mut ctx.gpr;
                let f = &mut ctx.fpr;
                f[20].set_u32l(lw(m, g[S0], 8) as u32);
                if !(f[20].fl() < f[24].fl()) {
                    break;
                }
                g[T1] = lw(m, g[S0], 0x24);
                if g[T1] != 0 {
                    break;
                }
                f[4].set_fl(f[20].fl() + f[22].fl());
            }
        }
    }
    // Step 4: clamp into [0, 1].
    let g = &mut ctx.gpr;
    let f = &mut ctx.fpr;
    g[A1] = 0xB;
    g[A3] = addu(g[S0], 0x10);
    if f[20].fl() < f[24].fl() {
        sw(m, g[S0], 8, u64::from(f[24].u32l()));
        f[20].set_u32l(lw(m, g[S0], 8) as u32);
    }
    if f[22].fl() < f[20].fl() {
        sw(m, g[S0], 8, u64::from(f[22].u32l()));
        f[20].set_u32l(lw(m, g[S0], 8) as u32);
    }
    // Step 5.
    g[T2] = lw(m, g[SP], 0x44);
    g[A0] = lw(m, g[S0], 0);
    g[A2] = s32(f[20].u32l());
    sw(m, g[SP], 0x10, g[T2]);
    call(imports::func_8003A5D0, m, ctx);
    let g = &mut ctx.gpr;
    g[A0] = lw(m, g[SP], 0x44);
    g[A0] = addu(g[A0], 0xC);
    call(imports::func_800153C0, m, ctx);
    let g = &mut ctx.gpr;
    let f = &mut ctx.fpr;
    sw(m, g[S0], 0xC, u64::from(f[0].u32l()));
    g[RA] = lw(m, g[SP], 0x3C);
    g[S0] = lw(m, g[SP], 0x38);
    f[24].u64 = ld(m, g[SP], 0x30);
    f[22].u64 = ld(m, g[SP], 0x28);
    f[20].u64 = ld(m, g[SP], 0x20);
    g[SP] = addu(g[SP], 0x40);
}

/// `func_8003B02C(w, mat)` (a spline walker's frame as a matrix,
/// **guess**: an object riding the spline): [`func_8003AE64`]`(w, o)`
/// advances `w` and evaluates the position `P` (`o`), tangent `T` (`o +
/// 0xC`) and up vector `U` (`o + 0x24`), with `o` in the frame. If
/// `f64(|T|) < K` ([`func_800153C0`]; `K` the double at `0x800AAB00`), the
/// tangent alone is evaluated again a little inside the segment:
/// [`func_8003A5D0`]`([w], 2, t, w + 0x10, o)` with `t = 0.001` (`0x3A83126F`)
/// if `[w + 8] < 0.5`, else `0.999` (`0x3F7FBE77`), passed as bits in `a2`.
/// Then `S = T x U`, `V = S x T` ([`func_80015538`]), `S`, `V`, `T`
/// normalised ([`func_800154D0`], in that order), and `mat` (16-byte rows)
/// gets `0.0` at `+0xC`, `+0x1C`, `+0x2C` and `1.0` at `+0x3C`, rows 0, 1,
/// 2 = `S`, `T`, `V` ([`func_80015694`]); row 3 is read into the frame
/// ([`func_800156B8`], **guess**: a slip for a store, nothing uses it) and
/// then set to `P`.
///
/// Frame (`sp - 0x80`): `s0` at `+0x1C`, `s1` (holding `mat`) at `+0x20`,
/// `ra` at `+0x24`, restored sign-extended; `o` at `+0x28` (`P`), `+0x34`
/// (`T`), `+0x4C` (`U`), the read row 3 at `+0x5C`, `S` at `+0x68`, `V` at
/// `+0x74`; `o` passed on the stack at `+0x10` for the second evaluation.
/// Holds `s0 = w`, then `S`'s address. Leaves `a0 = mat`, `a1 = 3`, `a2` =
/// `P`'s address, `f2 = 0.0`, `f16 = 1.0`, `at = 0x3F800000`, and the
/// callees' registers.
///
/// Domain: the callees' (no NaN in the walker's evaluation, the cross
/// products or the normalisations); `|T|` not NaN (`cvt.d.s` is guarded);
/// `[w + 8]` any (only compared); `mat` and `w` not overlapping the frame.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8003B02C(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x80i64) as u64);
    sw(m, g[SP], 0x20, g[S1]);
    g[S1] = g[A1];
    sw(m, g[SP], 0x24, g[RA]);
    sw(m, g[SP], 0x1C, g[S0]);
    g[S0] = g[A0];
    g[A1] = addu(g[SP], 0x28);
    call(imports::func_8003AE64, m, ctx);
    let g = &mut ctx.gpr;
    g[A0] = addu(g[SP], 0x34);
    call(imports::func_800153C0, m, ctx);
    let g = &mut ctx.gpr;
    let f = &mut ctx.fpr;
    // A tangent too short: evaluate it again just inside the segment.
    g[AT] = li(0x800B_0000);
    f[6].u64 = ld(m, g[AT], -0x5500);
    f[4].set_d(f64::from(f[0].fl()));
    let short = f[4].d() < f[6].d();
    g[AT] = li(0x3F00_0000);
    if short {
        f[10].set_u32l(g[AT] as u32);
        f[8].set_u32l(lw(m, g[S0], 8) as u32);
        g[A2] = li(0x3F7F_0000);
        g[T6] = addu(g[SP], 0x28);
        let first_half = f[8].fl() < f[10].fl();
        g[A2] = g[A2] | 0xBE77;
        g[A1] = 2;
        g[A3] = addu(g[S0], 0x10);
        g[T7] = addu(g[SP], 0x28);
        if first_half {
            g[A0] = lw(m, g[S0], 0);
            g[A2] = li(0x3A83_126F);
            sw(m, g[SP], 0x10, g[T6]);
            g[A1] = 2;
            g[A3] = addu(g[S0], 0x10);
        } else {
            g[A0] = lw(m, g[S0], 0);
            sw(m, g[SP], 0x10, g[T7]);
        }
        call(imports::func_8003A5D0, m, ctx);
    }
    let g = &mut ctx.gpr;
    // S = T x U, V = S x T, all three normalised.
    g[S0] = addu(g[SP], 0x68);
    g[A0] = g[S0];
    g[A1] = addu(g[SP], 0x34);
    g[A2] = addu(g[SP], 0x4C);
    call(imports::func_80015538, m, ctx);
    let g = &mut ctx.gpr;
    g[A0] = addu(g[SP], 0x74);
    g[A1] = g[S0];
    g[A2] = addu(g[SP], 0x34);
    call(imports::func_80015538, m, ctx);
    let g = &mut ctx.gpr;
    g[A0] = g[S0];
    call(imports::func_800154D0, m, ctx);
    let g = &mut ctx.gpr;
    g[A0] = addu(g[SP], 0x74);
    call(imports::func_800154D0, m, ctx);
    let g = &mut ctx.gpr;
    g[A0] = addu(g[SP], 0x34);
    call(imports::func_800154D0, m, ctx);
    let g = &mut ctx.gpr;
    let f = &mut ctx.fpr;
    // The matrix: column 3 = (0, 0, 0, 1), rows S, T, V, then P.
    f[2].set_u32l(0);
    g[AT] = li(0x3F80_0000);
    f[16].set_u32l(g[AT] as u32);
    g[A0] = g[S1];
    g[A1] = 0;
    g[A2] = g[S0];
    sw(m, g[S1], 0xC, u64::from(f[2].u32l()));
    sw(m, g[S1], 0x1C, u64::from(f[2].u32l()));
    sw(m, g[S1], 0x2C, u64::from(f[2].u32l()));
    sw(m, g[S1], 0x3C, u64::from(f[16].u32l()));
    call(imports::func_80015694, m, ctx);
    let g = &mut ctx.gpr;
    g[A0] = g[S1];
    g[A1] = 1;
    g[A2] = addu(g[SP], 0x34);
    call(imports::func_80015694, m, ctx);
    let g = &mut ctx.gpr;
    g[A0] = g[S1];
    g[A1] = 2;
    g[A2] = addu(g[SP], 0x74);
    call(imports::func_80015694, m, ctx);
    let g = &mut ctx.gpr;
    g[A0] = g[S1];
    g[A1] = 3;
    g[A2] = addu(g[SP], 0x5C);
    call(imports::func_800156B8, m, ctx);
    let g = &mut ctx.gpr;
    g[A0] = g[S1];
    g[A1] = 3;
    g[A2] = addu(g[SP], 0x28);
    call(imports::func_80015694, m, ctx);
    let g = &mut ctx.gpr;
    g[RA] = lw(m, g[SP], 0x24);
    g[S0] = lw(m, g[SP], 0x1C);
    g[S1] = lw(m, g[SP], 0x20);
    g[SP] = addu(g[SP], 0x80);
}

/// `func_8003B184(w, mat, d)` (the frame a little further along the spline,
/// **guess**): [`func_8003B02C`]`(c, mat)` for a copy `c` of the walker `w`
/// (0x30 bytes) with `[c + 4] = 0.0` and `[c + 8] = [w + 8] + d` (`d` the
/// float in `a2`), so `w` itself doesn't advance.
///
/// Frame (`sp - 0x48`): `ra` at `+0x14`, `c` at `+0x18`; `w` spilled to its
/// home slot `+0x48`. Leaves the callee's registers under `t9 = t8 = w +
/// 0x30`, `t0 = c + 0x30`, `f4` = `[w + 8]`, `f6` the sum, `f8 = 0.0`,
/// `f12 = d`.
///
/// Domain: the callee's; `[w + 8]` and `d` not NaN; `w` not overlapping the
/// frame.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8003B184(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    let f = &mut ctx.fpr;
    g[SP] = addu(g[SP], (-0x48i64) as u64);
    sw(m, g[SP], 0x48, g[A0]);
    g[T9] = lw(m, g[SP], 0x48);
    g[A0] = addu(g[SP], 0x18);
    f[12].set_u32l(g[A2] as u32);
    sw(m, g[SP], 0x14, g[RA]);
    g[T0] = g[A0];
    for off in (0..0x30).step_by(4) {
        g[AT] = lw(m, g[T9], off);
        sw(m, g[T0], off, g[AT]);
    }
    g[T9] = addu(g[T9], 0x30);
    g[T8] = g[T9];
    g[T0] = addu(g[T0], 0x30);
    f[4].set_u32l(lw(m, g[SP], 0x20) as u32);
    f[8].set_u32l(0);
    f[6].set_fl(f[4].fl() + f[12].fl());
    sw(m, g[SP], 0x1C, u64::from(f[8].u32l()));
    sw(m, g[SP], 0x20, u64::from(f[6].u32l()));
    call(imports::func_8003B02C, m, ctx);
    let g = &mut ctx.gpr;
    g[RA] = lw(m, g[SP], 0x14);
    g[SP] = addu(g[SP], 0x48);
}

/// `func_8003B1F0(s, mat, a, b, c, d, t)` (the frame at a point of a spline,
/// **guess**): [`func_8003B02C`]`(w, mat)` for a walker `w` made here: the
/// spline `[w + 0] = s`, no step (`[w + 4] = 0.0`), the place `[w + 8] = t`
/// (a float), `[w + 0xC] = 0.0`, the four control points `[w + 0x10..0x1C] =
/// a, b, c, d` and `[w + 0x20..0x28] = 0`. The word `[w + 0x2C]` is left
/// uninitialised.
///
/// Frame (`sp - 0x48`): `ra` at `+0x14`, `w` at `+0x18`; `s` spilled to its
/// home slot `+0x48`. Leaves the callee's registers under `f0 = 0.0`, `f4 =
/// t`, `t7 = c`, `t8 = d`.
///
/// Domain: the callee's.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8003B1F0(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    let f = &mut ctx.fpr;
    g[SP] = addu(g[SP], (-0x48i64) as u64);
    f[0].set_u32l(0);
    f[4].set_u32l(lw(m, g[SP], 0x60) as u32);
    g[T7] = lw(m, g[SP], 0x58);
    g[T8] = lw(m, g[SP], 0x5C);
    sw(m, g[SP], 0x14, g[RA]);
    sw(m, g[SP], 0x48, g[A0]);
    let zero = u64::from(f[0].u32l());
    let t = u64::from(f[4].u32l());
    let walker = [g[A0], zero, t, zero, g[A2], g[A3], g[T7], g[T8], 0, 0, 0];
    for (k, v) in walker.into_iter().enumerate() {
        sw(m, g[SP], 0x18 + 4 * k as i32, v);
    }
    g[A0] = addu(g[SP], 0x18);
    call(imports::func_8003B02C, m, ctx);
    let g = &mut ctx.gpr;
    g[RA] = lw(m, g[SP], 0x14);
    g[SP] = addu(g[SP], 0x48);
}

/// `func_8003B250(w, p)`: start the spline walker `w` ([`func_8003ABA0`]) at
/// point `p`: all four indices `+0x10..+0x1C = p`, then `+0x14` = `p`'s
/// first successor if it has any. With the spline flag (`[spline]`, `spline
/// = [w]`) clear, `+0x18` and `+0x1C` follow the first successors two and
/// three steps on, as far as they exist. The points are re-read from
/// `[spline + 0xC]` at each step; the multiplies keep the low 32 bits.
///
/// Leaves `a2 = 0x54`, `v0` = the spline, `v1` = the points or the second
/// point, `a1` = `p` or the third point, and the loads in `t0`..`t9`.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8003B250(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[A2] = 0x54;
    g[T6] = multu(g[A1], g[A2]).0;
    g[V0] = lw(m, g[A0], 0);
    for off in [0x10, 0x14, 0x18, 0x1C] {
        sw(m, g[A0], off, g[A1]);
    }
    g[V1] = lw(m, g[V0], 0xC);
    g[T7] = addu(g[V1], g[T6]);
    g[T8] = lh(m, g[T7], 0);
    if g[T8] == 0 {
        return;
    }
    g[T0] = multu(g[A1], g[A2]).0;
    g[T1] = addu(g[V1], g[T0]);
    g[T2] = lh(m, g[T1], 4);
    sw(m, g[A0], 0x14, g[T2]);
    g[T3] = lh(m, g[V0], 0);
    if g[T3] != 0 {
        return;
    }
    g[T6] = multu(g[T2], g[A2]).0;
    g[T4] = lw(m, g[V0], 0xC);
    g[V1] = addu(g[T4], g[T6]);
    g[T7] = lh(m, g[V1], 0);
    if g[T7] == 0 {
        return;
    }
    g[T8] = lh(m, g[V1], 4);
    g[T1] = multu(g[T8], g[A2]).0;
    sw(m, g[A0], 0x18, g[T8]);
    g[T9] = lw(m, g[V0], 0xC);
    g[A1] = addu(g[T9], g[T1]);
    g[T2] = lh(m, g[A1], 0);
    if g[T2] != 0 {
        g[T3] = lh(m, g[A1], 4);
        sw(m, g[A0], 0x1C, g[T3]);
    }
}

/// `func_8007EE98(w, v)` (walker placement, **guess** at the name): puts
/// the spline walker `w` (NOTES.md, "Depth-0 leaves ported in session 7")
/// at segment `v / 10` (signed `div`), with the remainder as the fraction
/// `w+8 = (f32(v) - f32(v / 10) * 10) / 10`. With `s = [w]`, `n = [s + 4]`
/// the point count, `pts = [s + 0xC]` (0x54 bytes each) and `F = (s16)
/// [s + 0]`:
/// - a segment `k = v / 10 < n` is a point: `w+0x10 = k`, `w+0x14 = pts[k]
///   .next[0]` (the halfword `+4`), and if `F != 1`, `w+0x18 = pts[w+0x14]
///   .next[0]`, `w+0x1C = pts[w+0x18].next[0]`; `w+0x2C = 0`, then the
///   fraction;
/// - otherwise it looks for `k` among the points' extra segment ids (the
///   halfwords `+0x42 + 2j`, j = 0..7, point by point): at the first match
///   (point `a`, slot `j`), `w+0x2C = j`, `w+0x10 = a`, the fraction, then
///   the path through the forks: `w+0x14 = pts[a].next[j & 1]`, and if `F
///   != 1`, `w+0x18 = pts[w+0x14].next[(j >> 1) & 1]`, `w+0x1C =
///   pts[w+0x18].next[(j >> 2) & 1]`. Nothing is written without a match.
///
/// The search stops by setting both indices to 99999; QUIRK: with `n`
/// above 100000 it would carry on from point 100000. Indices are signed
/// halfwords used as they are (not bounded).
///
/// Leaves `v0 = k`, `v1 = s`, `a1 = v`, and (the paths differ) the loop
/// registers `a2`, `a3`, `t0`..`t9`, `f0 = 10.0` and the conversions in
/// `f4`..`f18`.
///
/// Domain: canonical pointers; the points and the ones they name in RDRAM.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8007EE98(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    let f = &mut ctx.fpr;
    g[AT] = 0xA;
    let (lo, _) = div(g[A1], g[AT]);
    g[V1] = lw(m, g[A0], 0);
    g[V0] = lo;
    g[A2] = lw(m, g[V1], 4);
    g[AT] = slt(g[V0], g[A2]);
    if g[AT] != 0 {
        // A point: its successors, 0x54-byte points (a2).
        g[A2] = 0x54;
        let (lo, _) = multu(g[V0], g[A2]);
        sw(m, g[A0], 0x10, g[V0]);
        g[T4] = lw(m, g[V1], 0xC);
        g[T0] = 1;
        g[T8] = lo;
        g[T6] = addu(g[T4], g[T8]);
        g[T2] = lh(m, g[T6], 4);
        sw(m, g[A0], 0x14, g[T2]);
        g[T9] = lh(m, g[V1], 0);
        if g[T0] != g[T9] {
            let (lo, _) = multu(g[T2], g[A2]);
            g[T3] = lw(m, g[V1], 0xC);
            g[T7] = lo;
            g[T4] = addu(g[T3], g[T7]);
            g[T8] = lh(m, g[T4], 4);
            let (lo, _) = multu(g[T8], g[A2]);
            sw(m, g[A0], 0x18, g[T8]);
            g[T6] = lw(m, g[V1], 0xC);
            g[T9] = lo;
            g[T5] = addu(g[T6], g[T9]);
            g[T3] = lh(m, g[T5], 4);
            sw(m, g[A0], 0x1C, g[T3]);
        }
        f[6].set_u32l(g[V0] as u32);
        g[AT] = li(0x4120_0000); // 10.0
        f[0].set_u32l(g[AT] as u32);
        f[16].set_fl(fpu::cvt_s_w(f[6].u32l(), fpu::NEAREST));
        f[8].set_u32l(g[A1] as u32);
        sw(m, g[A0], 0x2C, 0);
        f[10].set_fl(fpu::cvt_s_w(f[8].u32l(), fpu::NEAREST));
        f[18].set_fl(f[16].fl() * f[0].fl());
        f[4].set_fl(f[10].fl() - f[18].fl());
        f[8].set_fl(f[4].fl() / f[0].fl());
        sw(m, g[A0], 8, u64::from(f[8].u32l()));
        return;
    }
    // A fork's segment: a3 = the point, a2 = the slot, t1 = 99999.
    g[A3] = 0;
    if (g[A2] as i64) <= 0 {
        return;
    }
    g[AT] = li(0x4120_0000);
    g[T1] = li(0x1_0000);
    f[0].set_u32l(g[AT] as u32);
    g[T1] = g[T1] | 0x869F;
    g[T0] = 1;
    g[A2] = 0;
    loop {
        loop {
            // t2 = &pts[a3] + 2 a2 (a3 * 0x54 as ((a3*5)*4 + a3)*4).
            g[T7] = sll(g[A3], 2);
            g[T7] = addu(g[T7], g[A3]);
            g[T6] = lw(m, g[V1], 0xC);
            g[T7] = sll(g[T7], 2);
            g[T7] = addu(g[T7], g[A3]);
            g[T7] = sll(g[T7], 2);
            g[T9] = sll(g[A2], 1);
            g[T8] = addu(g[T6], g[T7]);
            g[T2] = addu(g[T8], g[T9]);
            g[T3] = lh(m, g[T2], 0x42);
            if g[V0] != g[T3] {
                g[A2] = addu(g[A2], 1);
            } else {
                f[8].set_u32l(g[V0] as u32);
                f[4].set_u32l(g[A1] as u32);
                g[T5] = sll(g[A3], 2);
                f[10].set_fl(fpu::cvt_s_w(f[8].u32l(), fpu::NEAREST));
                sw(m, g[A0], 0x2C, g[A2]);
                sw(m, g[A0], 0x10, g[A3]);
                g[T5] = addu(g[T5], g[A3]);
                g[T5] = sll(g[T5], 2);
                f[6].set_fl(fpu::cvt_s_w(f[4].u32l(), fpu::NEAREST));
                f[16].set_fl(f[10].fl() * f[0].fl());
                g[T5] = addu(g[T5], g[A3]);
                g[T5] = sll(g[T5], 2);
                g[T7] = g[A2] & 1;
                g[T8] = sll(g[T7], 1);
                g[A3] = g[T1];
                f[18].set_fl(f[6].fl() - f[16].fl());
                f[4].set_fl(f[18].fl() / f[0].fl());
                sw(m, g[A0], 8, u64::from(f[4].u32l()));
                g[T4] = lw(m, g[V1], 0xC);
                g[T6] = addu(g[T4], g[T5]);
                g[T9] = addu(g[T6], g[T8]);
                g[T2] = lh(m, g[T9], 4);
                g[T8] = sra(g[A2], 1);
                g[T9] = g[T8] & 1;
                sw(m, g[A0], 0x14, g[T2]);
                g[T3] = lh(m, g[V1], 0);
                g[T7] = sll(g[T2], 2);
                g[T7] = addu(g[T7], g[T2]);
                g[T7] = sll(g[T7], 2);
                if g[T0] != g[T3] {
                    g[T4] = lw(m, g[V1], 0xC);
                    g[T7] = addu(g[T7], g[T2]);
                    g[T7] = sll(g[T7], 2);
                    g[T2] = sll(g[T9], 1);
                    g[T6] = addu(g[T4], g[T7]);
                    g[T3] = addu(g[T6], g[T2]);
                    g[T5] = lh(m, g[T3], 4);
                    g[T6] = sra(g[A2], 2);
                    g[T2] = g[T6] & 1;
                    g[T8] = sll(g[T5], 2);
                    sw(m, g[A0], 0x18, g[T5]);
                    g[T8] = addu(g[T8], g[T5]);
                    g[T4] = lw(m, g[V1], 0xC);
                    g[T8] = sll(g[T8], 2);
                    g[T8] = addu(g[T8], g[T5]);
                    g[T8] = sll(g[T8], 2);
                    g[T3] = sll(g[T2], 1);
                    g[T9] = addu(g[T4], g[T8]);
                    g[T5] = addu(g[T9], g[T3]);
                    g[T7] = lh(m, g[T5], 4);
                    sw(m, g[A0], 0x1C, g[T7]);
                }
                // Stop both loops.
                g[A2] = g[T1];
                g[A2] = addu(g[A2], 1);
            }
            g[AT] = slt(g[A2], 8);
            if g[AT] == 0 {
                break;
            }
        }
        g[A2] = lw(m, g[V1], 4);
        g[A3] = addu(g[A3], 1);
        g[AT] = slt(g[A3], g[A2]);
        if g[AT] == 0 {
            return;
        }
        g[A2] = 0;
    }
}
