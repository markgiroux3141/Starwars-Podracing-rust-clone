//! Collision queries (**guess** at the subsystem): a sphere (centre
//! `0x800AE908`, radius `0x800AE8E0`) and a plane pair tested against
//! geometry in model space, the best hit kept in [`TRACKED`] (a squared
//! distance, a point and a direction). [`func_80004000`] sets a query up;
//! the others move it into the space of the matrix stack's top and back,
//! and test triangle edges. The depth-0 box rejects and the record step are
//! still in `misc` ([`crate::misc::func_80002BD4`],
//! [`crate::misc::func_8000097C`]).

// Ports keep N64Recomp's names (func_80000B00), capitals included.
#![allow(non_snake_case)]

use crate::imports;
pub use crate::misc::TRACKED;
use crate::recomp::{addu, call, enter, fpu, ld, lh, lhu, li, lw, multu, reg::*, s32, sd, sh, sll, slt, sltu, sra, subu, sw, Fpr, RecompContext};
use n64mem::Mem;

/// The query's mode (s16): 3 when [`func_80004000`] set up a plane pair, 2
/// when the direction isn't transformed back ([`func_80003B44`]).
pub const MODE: u32 = 0x800A_E934;

/// `func_80000B00(p, a, b, c, q, r)` (nearest point of a triangle's edges,
/// **guess**): `q` and `r` are stack arguments. With `k1`, `k2`, `k3` the
/// points of the edges `a..b`, `b..c`, `c..a` closest to `p`
/// ([`func_80081A2C`](crate::math::func_80081A2C)) and `D(k) = dz*dz +
/// (dx*dx + dy*dy)` for `d = q - k`, it keeps `k1`, then `k2` or `k3` if
/// strictly nearer (`D < best`), and if `D <= T` (`T = [TRACKED]`) calls
/// `func_8000097C(_, q, k, r)` ([`crate::misc::func_8000097C`]) with `t =
/// D` in `f12`, which may record `t`, `k` and `r`.
///
/// Frame (`sp - 0x88`): `ra`, `s2`, `s1`, `s0` at `+0x2C..+0x20`, `f20`
/// (64-bit) at `+0x18`, restored; `p` spilled to its home slot `sp + 0`.
/// `b - a`, `c - b` and `a - c` go to `+0x74`, `+0x68`, `+0x5C` first
/// (dead: `k1`..`k3` overwrite them); the nearest point to `+0x50`, `q`'s
/// components (reloaded from `q` for each winner) to `+0x48` (x), `+0x44`
/// (y), `+0x4C` (z); `k.z` and `d.y` spills at `+0x30`, `+0x38`. Leaves
/// `a1 = q`, `a2` = the nearest point's frame slot, `a3 = r`, and the
/// callees' or the last candidate's registers.
///
/// Domain: canonical pointers to 12 bytes, not overlapping the frame; no NaN
/// operand of the differences, products and sums, nor of the callees'
/// arithmetic (their domains).
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80000B00(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    // The three edge vectors (dead stores), then k1, k2, k3.
    g[SP] = addu(g[SP], (-0x88i64) as u64);
    sw(m, g[SP], 0x2C, g[RA]);
    sw(m, g[SP], 0x28, g[S2]);
    sw(m, g[SP], 0x24, g[S1]);
    sw(m, g[SP], 0x20, g[S0]);
    sd(m, g[SP], 0x18, ctx.fpr[20].u64);
    sw(m, g[SP], 0x88, g[A0]);
    ctx.fpr[4].set_u32l(lw(m, g[A1], 0) as u32);
    ctx.fpr[10].set_u32l(lw(m, g[A2], 0) as u32);
    g[S2] = g[A3];
    g[S0] = g[A2];
    ctx.fpr[8].set_fl(ctx.fpr[10].fl() - ctx.fpr[4].fl());
    g[S1] = g[A1];
    sw(m, g[SP], 0x74, u64::from(ctx.fpr[8].u32l()));
    ctx.fpr[10].set_u32l(lw(m, g[A1], 4) as u32);
    ctx.fpr[6].set_u32l(lw(m, g[A2], 4) as u32);
    ctx.fpr[4].set_fl(ctx.fpr[6].fl() - ctx.fpr[10].fl());
    sw(m, g[SP], 0x78, u64::from(ctx.fpr[4].u32l()));
    ctx.fpr[6].set_u32l(lw(m, g[A1], 8) as u32);
    ctx.fpr[8].set_u32l(lw(m, g[A2], 8) as u32);
    ctx.fpr[10].set_fl(ctx.fpr[8].fl() - ctx.fpr[6].fl());
    sw(m, g[SP], 0x7C, u64::from(ctx.fpr[10].u32l()));
    ctx.fpr[4].set_u32l(lw(m, g[A3], 0) as u32);
    ctx.fpr[8].set_u32l(lw(m, g[A2], 0) as u32);
    ctx.fpr[6].set_fl(ctx.fpr[4].fl() - ctx.fpr[8].fl());
    sw(m, g[SP], 0x68, u64::from(ctx.fpr[6].u32l()));
    ctx.fpr[10].set_u32l(lw(m, g[A3], 4) as u32);
    ctx.fpr[4].set_u32l(lw(m, g[A2], 4) as u32);
    ctx.fpr[8].set_fl(ctx.fpr[10].fl() - ctx.fpr[4].fl());
    sw(m, g[SP], 0x6C, u64::from(ctx.fpr[8].u32l()));
    ctx.fpr[6].set_u32l(lw(m, g[A3], 8) as u32);
    ctx.fpr[10].set_u32l(lw(m, g[A2], 8) as u32);
    ctx.fpr[4].set_fl(ctx.fpr[6].fl() - ctx.fpr[10].fl());
    sw(m, g[SP], 0x70, u64::from(ctx.fpr[4].u32l()));
    ctx.fpr[6].set_u32l(lw(m, g[A3], 0) as u32);
    ctx.fpr[8].set_u32l(lw(m, g[A1], 0) as u32);
    ctx.fpr[10].set_fl(ctx.fpr[8].fl() - ctx.fpr[6].fl());
    sw(m, g[SP], 0x5C, u64::from(ctx.fpr[10].u32l()));
    ctx.fpr[8].set_u32l(lw(m, g[A3], 4) as u32);
    ctx.fpr[4].set_u32l(lw(m, g[A1], 4) as u32);
    ctx.fpr[6].set_fl(ctx.fpr[4].fl() - ctx.fpr[8].fl());
    sw(m, g[SP], 0x60, u64::from(ctx.fpr[6].u32l()));
    ctx.fpr[4].set_u32l(lw(m, g[A3], 8) as u32);
    ctx.fpr[10].set_u32l(lw(m, g[A1], 8) as u32);
    g[A3] = addu(g[SP], 0x74);
    ctx.fpr[8].set_fl(ctx.fpr[10].fl() - ctx.fpr[4].fl());
    sw(m, g[SP], 0x64, u64::from(ctx.fpr[8].u32l()));
    call(imports::func_80081A2C, m, ctx);
    let g = &mut ctx.gpr;
    g[A0] = lw(m, g[SP], 0x88);
    g[A1] = g[S0];
    g[A2] = g[S2];
    g[A3] = addu(g[SP], 0x68);
    call(imports::func_80081A2C, m, ctx);
    let g = &mut ctx.gpr;
    g[A0] = lw(m, g[SP], 0x88);
    g[A1] = g[S2];
    g[A2] = g[S1];
    g[A3] = addu(g[SP], 0x5C);
    call(imports::func_80081A2C, m, ctx);
    let g = &mut ctx.gpr;
    // f20 = D(k1), the nearest so far at +0x50; q's components to the frame.
    g[A1] = lw(m, g[SP], 0x98);
    ctx.fpr[10].set_u32l(lw(m, g[SP], 0x7C) as u32);
    ctx.fpr[8].set_u32l(lw(m, g[SP], 0x74) as u32);
    ctx.fpr[6].set_u32l(lw(m, g[A1], 8) as u32);
    ctx.fpr[4].set_u32l(lw(m, g[A1], 0) as u32);
    g[AT] = li(0x800B_0000);
    ctx.fpr[0].set_fl(ctx.fpr[6].fl() - ctx.fpr[10].fl());
    ctx.fpr[6].set_u32l(lw(m, g[A1], 4) as u32);
    sw(m, g[SP], 0x30, u64::from(ctx.fpr[10].u32l()));
    ctx.fpr[2].set_fl(ctx.fpr[4].fl() - ctx.fpr[8].fl());
    ctx.fpr[4].set_u32l(lw(m, g[SP], 0x78) as u32);
    sw(m, g[SP], 0x50, u64::from(ctx.fpr[8].u32l()));
    g[A2] = addu(g[SP], 0x50);
    ctx.fpr[12].set_fl(ctx.fpr[6].fl() - ctx.fpr[4].fl());
    ctx.fpr[6].set_fl(ctx.fpr[2].fl() * ctx.fpr[2].fl());
    sw(m, g[SP], 0x54, u64::from(ctx.fpr[4].u32l()));
    ctx.fpr[4].set_u32l(lw(m, g[SP], 0x70) as u32);
    ctx.fpr[10].set_fl(ctx.fpr[12].fl() * ctx.fpr[12].fl());
    ctx.fpr[6].set_fl(ctx.fpr[6].fl() + ctx.fpr[10].fl());
    ctx.fpr[10].set_fl(ctx.fpr[0].fl() * ctx.fpr[0].fl());
    ctx.fpr[20].set_fl(ctx.fpr[10].fl() + ctx.fpr[6].fl());
    ctx.fpr[10].set_u32l(lw(m, g[SP], 0x30) as u32);
    sw(m, g[SP], 0x58, u64::from(ctx.fpr[10].u32l()));
    ctx.fpr[6].set_u32l(lw(m, g[A1], 8) as u32);
    sw(m, g[SP], 0x4C, u64::from(ctx.fpr[6].u32l()));
    ctx.fpr[8].set_u32l(lw(m, g[SP], 0x4C) as u32);
    ctx.fpr[10].set_u32l(lw(m, g[A1], 0) as u32);
    ctx.fpr[16].set_fl(ctx.fpr[8].fl() - ctx.fpr[4].fl());
    sw(m, g[SP], 0x48, u64::from(ctx.fpr[10].u32l()));
    ctx.fpr[6].set_u32l(lw(m, g[SP], 0x48) as u32);
    ctx.fpr[8].set_u32l(lw(m, g[SP], 0x68) as u32);
    ctx.fpr[10].set_u32l(lw(m, g[A1], 4) as u32);
    ctx.fpr[18].set_fl(ctx.fpr[6].fl() - ctx.fpr[8].fl());
    sw(m, g[SP], 0x44, u64::from(ctx.fpr[10].u32l()));
    // f14 = D(k2), d.y spilled to +0x38 and squared from two reloads.
    ctx.fpr[6].set_u32l(lw(m, g[SP], 0x44) as u32);
    ctx.fpr[8].set_u32l(lw(m, g[SP], 0x6C) as u32);
    ctx.fpr[10].set_fl(ctx.fpr[6].fl() - ctx.fpr[8].fl());
    sw(m, g[SP], 0x38, u64::from(ctx.fpr[10].u32l()));
    ctx.fpr[6].set_u32l(lw(m, g[SP], 0x38) as u32);
    ctx.fpr[8].set_u32l(lw(m, g[SP], 0x38) as u32);
    ctx.fpr[10].set_fl(ctx.fpr[6].fl() * ctx.fpr[8].fl());
    ctx.fpr[6].set_fl(ctx.fpr[18].fl() * ctx.fpr[18].fl());
    ctx.fpr[8].set_fl(ctx.fpr[6].fl() + ctx.fpr[10].fl());
    ctx.fpr[6].set_fl(ctx.fpr[16].fl() * ctx.fpr[16].fl());
    ctx.fpr[10].set_u32l(lw(m, g[SP], 0x68) as u32);
    ctx.fpr[14].set_fl(ctx.fpr[6].fl() + ctx.fpr[8].fl());
    if ctx.fpr[14].fl() < ctx.fpr[20].fl() {
        ctx.fpr[6].set_u32l(lw(m, g[SP], 0x6C) as u32);
        sw(m, g[SP], 0x50, u64::from(ctx.fpr[10].u32l()));
        sw(m, g[SP], 0x58, u64::from(ctx.fpr[4].u32l()));
        sw(m, g[SP], 0x54, u64::from(ctx.fpr[6].u32l()));
        ctx.fpr[8].set_u32l(lw(m, g[A1], 8) as u32);
        ctx.fpr[20].set_u32l(ctx.fpr[14].u32l());
        sw(m, g[SP], 0x4C, u64::from(ctx.fpr[8].u32l()));
        ctx.fpr[10].set_u32l(lw(m, g[A1], 0) as u32);
        sw(m, g[SP], 0x48, u64::from(ctx.fpr[10].u32l()));
        ctx.fpr[6].set_u32l(lw(m, g[A1], 4) as u32);
        sw(m, g[SP], 0x44, u64::from(ctx.fpr[6].u32l()));
    }
    // f14 = D(k3).
    ctx.fpr[4].set_u32l(lw(m, g[SP], 0x4C) as u32);
    ctx.fpr[8].set_u32l(lw(m, g[SP], 0x64) as u32);
    ctx.fpr[10].set_u32l(lw(m, g[SP], 0x48) as u32);
    ctx.fpr[6].set_u32l(lw(m, g[SP], 0x5C) as u32);
    ctx.fpr[0].set_fl(ctx.fpr[4].fl() - ctx.fpr[8].fl());
    ctx.fpr[4].set_u32l(lw(m, g[SP], 0x44) as u32);
    sw(m, g[SP], 0x30, u64::from(ctx.fpr[8].u32l()));
    ctx.fpr[2].set_fl(ctx.fpr[10].fl() - ctx.fpr[6].fl());
    ctx.fpr[10].set_u32l(lw(m, g[SP], 0x60) as u32);
    ctx.fpr[12].set_fl(ctx.fpr[4].fl() - ctx.fpr[10].fl());
    ctx.fpr[4].set_fl(ctx.fpr[2].fl() * ctx.fpr[2].fl());
    ctx.fpr[8].set_fl(ctx.fpr[12].fl() * ctx.fpr[12].fl());
    ctx.fpr[4].set_fl(ctx.fpr[4].fl() + ctx.fpr[8].fl());
    ctx.fpr[8].set_fl(ctx.fpr[0].fl() * ctx.fpr[0].fl());
    ctx.fpr[14].set_fl(ctx.fpr[8].fl() + ctx.fpr[4].fl());
    if ctx.fpr[14].fl() < ctx.fpr[20].fl() {
        ctx.fpr[8].set_u32l(lw(m, g[SP], 0x30) as u32);
        sw(m, g[SP], 0x50, u64::from(ctx.fpr[6].u32l()));
        sw(m, g[SP], 0x54, u64::from(ctx.fpr[10].u32l()));
        ctx.fpr[20].set_u32l(ctx.fpr[14].u32l());
        sw(m, g[SP], 0x58, u64::from(ctx.fpr[8].u32l()));
    }
    // Offer the nearest to the record step if D <= T.
    ctx.fpr[4].set_u32l(lw(m, g[AT], -0x1750) as u32);
    g[A3] = lw(m, g[SP], 0x9C);
    if ctx.fpr[20].fl() <= ctx.fpr[4].fl() {
        ctx.fpr[12].set_u32l(ctx.fpr[20].u32l());
        call(imports::func_8000097C, m, ctx);
    }
    let g = &mut ctx.gpr;
    g[RA] = lw(m, g[SP], 0x2C);
    ctx.fpr[20].u64 = ld(m, g[SP], 0x18);
    g[S0] = lw(m, g[SP], 0x20);
    g[S1] = lw(m, g[SP], 0x24);
    g[S2] = lw(m, g[SP], 0x28);
    g[SP] = addu(g[SP], 0x88);
}

/// `func_80000E94(p, a, b, c, q, t, r)` (a point against a triangle clipped
/// to the query's slab, **guess**): `q`, the float `t` and `r` are stack
/// arguments. The slab is the plane pair of [`func_80004000`]: `n` at
/// `0x800AE948`, `hi = [0x800AE954]`, `lo = [0x800AE958]`, and a point's
/// height is `n.z*x.z + (x.x*n.x + x.y*n.y)` (in that order, not fused).
/// - If `lo < h(p) < hi`: [`func_8000097C`](crate::misc::func_8000097C)`(_,
///   q, p, r)` with `t`, and nothing else.
/// - Otherwise each corner gets a class, -1 if `h < lo`, else 2 if `hi < h`,
///   else 0, and the sum of the three picks the case (a jump table at
///   `0x800A80FC`, by `sum + 3`). The corners are taken in the cyclic order
///   `a, b, c`; "next" and "previous" below are in that order. `X(u, v, w)`
///   is [`func_80000D80`](crate::math::func_80000D80)`(out, u, v, n, w)`, the
///   line from `u` through `v` meeting `n . x = w`, into a frame point, and
///   `T(x, y, z)` is [`func_80000B00`]`(p, x, y, z, q, r)`.
///   - Sums -3, 6 (all below, all above; 5 can't happen): nothing.
///   - -2, 4 (one corner `i` inside, the others below, resp. above; `w = lo`,
///     resp. `hi`): `T(i, X(i, next, w), X(i, prev, w))`.
///   - -1, 2 (one corner `o` outside, below, resp. above): with `P = X(o,
///     next, w)`, `Q = X(o, prev, w)`: `T(P, next, Q)`, `T(Q, next, prev)`.
///   - 1 (one corner `i` inside, one below, one above): `A = X(next, prev,
///     hi)`, `B = X(next, prev, lo)`, `I` a copy of `i`, and `C = X(i, prev,
///     hi)`, `D = X(i, next, lo)` if `next` is below (else `C = X(i, next,
///     hi)`, `D = X(i, prev, lo)`): `T(A, C, I)`, `T(A, I, B)`, `T(I, D, B)`.
///   - 0, 3 (two corners on one side, the odd one `o` on the other; `o` is
///     `c` if its class differs from both others', else `b` if `b`'s
///     differs from `c`'s, else `a`): `A = X(o, next, hi)`, `B = X(o, prev,
///     hi)`, `C = X(o, prev, lo)`, `D = X(o, next, lo)`: `T(A, B, C)`, `T(A,
///     C, D)`. QUIRK (**guess**: unintended): a triangle wholly inside the
///     slab (classes 0, 0, 0) also sums to 0 and takes this case with `o =
///     a`, so the points are where the lines `a b` and `a c` meet the two
///     planes, outside the triangle in general.
///
/// Frame (`sp - 0xA8`): `ra`, `s3`..`s0` at `+0x2C..+0x1C`, restored
/// sign-extended; `p` to its home slot `+0xA8` (re-read for each `T`), `q`,
/// `r` re-read from `+0xB8`, `+0xC0`; `a.x`, `b.x`, `c.x` at `+0x38`,
/// `+0x34`, `+0x30` (the copy `I` takes its `x` from there), `h(b)`, `h(c)`
/// at `+0xA0`, `+0x9C`; the points `A`.. at `+0x88`, `+0x7C`, `+0x70`,
/// `+0x64`, `+0x58` (`I` at `+0x70`); `w` spilled at `+0x54` around the
/// first `X` of the one-corner cases; for sum 1 the class of `next` at
/// `+0x9A` (`i = c`), `+0x98` (`a`) or `+0x96` (`b`) around two calls,
/// re-read signed; outgoing `w`, or `q` and `r`, at `+0x10`, `+0x14`.
/// `s0` holds `0x800AE948` for the `X`s, then `q`; `s1`..`s3` hold `a`,
/// `b`, `c` (`s3` = `r` for the `T`s of sum 1, and of -1/2 with `o = c`).
///
/// Leaves: in the first case `a1 = q`, `a2 = p`, `a3 = r`, `f12 = t`, `f10
/// = hi` and the callee's registers; with no call `v0`, `t0`, `v1` the
/// classes, `t7`, `t8` the partial sums, `t9` the table entry's address,
/// `at = 0x800B0000 + 4 (sum + 3)`, `f0 = hi`, `f2`, `f12`, `f0`'s `n`
/// overwritten as the heights left them; otherwise the last callee's and
/// the case's registers.
///
/// Domain: canonical pointers to 12 bytes not overlapping the frame or
/// what the callees write; no NaN operand of the heights' products and
/// sums (`n` and the corners; `p` always); the callees' domains: each `X`'s
/// two corners distinct and its line not parallel to the planes (a zero
/// `n . d` divides by zero, and the NaN or infinity reaches a guarded
/// operation), and finite points for the `T`s.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80000E94(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    'done: {
        let g = &mut ctx.gpr;
        let f = &mut ctx.fpr;
        g[SP] = addu(g[SP], (-0xA8i64) as u64);
        sw(m, g[SP], 0x1C, g[S0]);
        g[S0] = li(0x800A_E948);
        sw(m, g[SP], 0x2C, g[RA]);
        sw(m, g[SP], 0x28, g[S3]);
        sw(m, g[SP], 0x24, g[S2]);
        sw(m, g[SP], 0x20, g[S1]);
        sw(m, g[SP], 0xA8, g[A0]);
        // f14 = h(p); f2, f12, f0 = n; f18 = lo.
        f[4].set_u32l(lw(m, g[A0], 0) as u32);
        f[2].set_u32l(lw(m, g[S0], 0) as u32);
        f[8].set_u32l(lw(m, g[A0], 4) as u32);
        f[12].set_u32l(lw(m, g[S0], 4) as u32);
        f[6].set_fl(f[4].fl() * f[2].fl());
        f[0].set_u32l(lw(m, g[S0], 8) as u32);
        g[AT] = li(0x800B_0000);
        f[10].set_fl(f[8].fl() * f[12].fl());
        f[8].set_u32l(lw(m, g[A0], 8) as u32);
        f[18].set_u32l(lw(m, g[AT], -0x16A8) as u32);
        g[S1] = g[A1];
        g[S2] = g[A2];
        g[S3] = g[A3];
        g[AT] = li(0x800B_0000);
        f[4].set_fl(f[6].fl() + f[10].fl());
        f[6].set_fl(f[0].fl() * f[8].fl());
        f[14].set_fl(f[6].fl() + f[4].fl());
        if f[18].fl() < f[14].fl() {
            f[10].set_u32l(lw(m, g[AT], -0x16AC) as u32);
            g[A1] = lw(m, g[SP], 0xB8);
            g[A2] = g[A0];
            g[A3] = lw(m, g[SP], 0xC0);
            if f[14].fl() < f[10].fl() {
                // p inside the slab.
                f[12].set_u32l(lw(m, g[SP], 0xBC) as u32);
                call(imports::func_8000097C, m, ctx);
                break 'done;
            }
        }
        // The corners' heights: f16 = h(a), h(b) at +0xA0 (f8, f10), h(c)
        // at +0x9C (f4, f6); f14 = hi.
        f[8].set_u32l(lw(m, g[S1], 0) as u32);
        g[AT] = li(0x800B_0000);
        g[V0] = 0;
        sw(m, g[SP], 0x38, u64::from(f[8].u32l()));
        f[6].set_u32l(lw(m, g[SP], 0x38) as u32);
        f[10].set_u32l(lw(m, g[S1], 4) as u32);
        g[T0] = 0;
        f[4].set_fl(f[6].fl() * f[2].fl());
        g[V1] = 0;
        f[14].set_u32l(lw(m, g[AT], -0x16AC) as u32);
        f[8].set_fl(f[10].fl() * f[12].fl());
        f[10].set_u32l(lw(m, g[S1], 8) as u32);
        f[6].set_fl(f[4].fl() + f[8].fl());
        f[4].set_fl(f[0].fl() * f[10].fl());
        f[8].set_u32l(lw(m, g[S2], 0) as u32);
        sw(m, g[SP], 0x34, u64::from(f[8].u32l()));
        f[10].set_u32l(lw(m, g[SP], 0x34) as u32);
        f[16].set_fl(f[4].fl() + f[6].fl());
        f[4].set_fl(f[10].fl() * f[2].fl());
        f[6].set_u32l(lw(m, g[S2], 4) as u32);
        f[8].set_fl(f[6].fl() * f[12].fl());
        f[6].set_u32l(lw(m, g[S2], 8) as u32);
        f[10].set_fl(f[4].fl() + f[8].fl());
        f[4].set_fl(f[0].fl() * f[6].fl());
        f[8].set_fl(f[4].fl() + f[10].fl());
        sw(m, g[SP], 0xA0, u64::from(f[8].u32l()));
        f[6].set_u32l(lw(m, g[S3], 0) as u32);
        sw(m, g[SP], 0x30, u64::from(f[6].u32l()));
        f[4].set_u32l(lw(m, g[SP], 0x30) as u32);
        f[8].set_u32l(lw(m, g[S3], 4) as u32);
        f[10].set_fl(f[4].fl() * f[2].fl());
        f[6].set_fl(f[8].fl() * f[12].fl());
        f[8].set_u32l(lw(m, g[S3], 8) as u32);
        f[4].set_fl(f[10].fl() + f[6].fl());
        f[10].set_fl(f[0].fl() * f[8].fl());
        f[8].set_u32l(lw(m, g[SP], 0xA0) as u32);
        f[6].set_fl(f[10].fl() + f[4].fl());
        f[10].set_u32l(lw(m, g[SP], 0xA0) as u32);
        sw(m, g[SP], 0x9C, u64::from(f[6].u32l()));
        f[4].set_u32l(lw(m, g[SP], 0x9C) as u32);
        // The classes v0 (a), t0 (b), v1 (c) and their sum.
        if f[16].fl() < f[18].fl() {
            g[V0] = u64::MAX;
        } else if f[14].fl() < f[16].fl() {
            g[V0] = 2;
        }
        f[6].set_u32l(lw(m, g[SP], 0x9C) as u32);
        if f[8].fl() < f[18].fl() {
            g[T0] = u64::MAX;
        } else if f[14].fl() < f[10].fl() {
            g[T0] = 2;
        }
        g[T7] = addu(g[V0], g[T0]);
        if f[4].fl() < f[18].fl() {
            g[V1] = u64::MAX;
        } else if f[14].fl() < f[6].fl() {
            g[V1] = 2;
        }
        g[T8] = addu(g[T7], g[V1]);
        g[T9] = addu(g[T8], 3);
        g[AT] = sltu(g[T9], 0xA);
        f[0].set_u32l(f[14].u32l());
        if g[AT] == 0 {
            break 'done;
        }
        g[T9] = sll(g[T9], 2);
        g[AT] = li(0x800B_0000);
        let jr_addend_8000107C = g[T9];
        g[AT] = addu(g[AT], g[T9]);
        g[T9] = addu(g[AT], (-0x7F04i64) as u64);
        match jr_addend_8000107C >> 2 {
            0 | 8 | 9 => {}
            1 => {
                f[0].set_u32l(f[18].u32l());
                e94_one_inside(m, ctx);
            }
            7 => e94_one_inside(m, ctx),
            2 => {
                f[0].set_u32l(f[18].u32l());
                e94_one_outside(m, ctx);
            }
            5 => e94_one_outside(m, ctx),
            4 => e94_straddle(m, ctx),
            3 | 6 => e94_two_sides(m, ctx),
            _ => {
                // Unreachable (the sltiu above); the C falls into case 2.
                imports::runtime::switch_error(c"func_80000E94".as_ptr(), 0x8000_107C, 0x800A_80FC);
                ctx.fpr[0].set_u32l(ctx.fpr[18].u32l());
                e94_one_outside(m, ctx);
            }
        }
    }
    let g = &mut ctx.gpr;
    g[RA] = lw(m, g[SP], 0x2C);
    g[S0] = lw(m, g[SP], 0x1C);
    g[S1] = lw(m, g[SP], 0x20);
    g[S2] = lw(m, g[SP], 0x24);
    g[S3] = lw(m, g[SP], 0x28);
    g[SP] = addu(g[SP], 0xA8);
}

/// [`func_80000E94`]'s query words: `hi` and `lo` from `0x800B0000`.
const E94_HI: i32 = -0x16AC;
const E94_LO: i32 = -0x16A8;

/// One of [`func_80000E94`]'s `X`s with `w` loaded from the query (`k` is
/// [`E94_HI`] or [`E94_LO`]) into `f[fr]`: `func_80000D80(sp + out, g[u],
/// g[v], s0, w)`.
fn e94_x(m: &mut Mem, ctx: &mut RecompContext, fr: usize, k: i32, out: u64, u: usize, v: usize) {
    let g = &mut ctx.gpr;
    g[AT] = li(0x800B_0000);
    ctx.fpr[fr].set_u32l(lw(m, g[AT], k) as u32);
    g[A0] = addu(g[SP], out);
    g[A1] = g[u];
    g[A2] = g[v];
    g[A3] = g[S0];
    sw(m, g[SP], 0x10, u64::from(ctx.fpr[fr].u32l()));
    call(imports::func_80000D80, m, ctx);
}

/// The first `X` of a case, `w` from `f[fr]` (spilled to `+0x54` too if
/// `spill`): `func_80000D80(sp + 0x88, g[u], g[v], s0, w)`.
fn e94_x_first(m: &mut Mem, ctx: &mut RecompContext, fr: usize, spill: bool, u: usize, v: usize) {
    let g = &mut ctx.gpr;
    g[A0] = addu(g[SP], 0x88);
    g[A1] = g[u];
    g[A2] = g[v];
    g[A3] = g[S0];
    sw(m, g[SP], 0x10, u64::from(ctx.fpr[fr].u32l()));
    if spill {
        sw(m, g[SP], 0x54, u64::from(ctx.fpr[fr].u32l()));
    }
    call(imports::func_80000D80, m, ctx);
}

/// The one-corner cases' two `X`s with `w` in `f0`: `+0x88` on the line
/// `u v`, `+0x7C` on `u x`.
fn e94_x_pair(m: &mut Mem, ctx: &mut RecompContext, u: usize, v: usize, x: usize) {
    e94_x_first(m, ctx, 0, true, u, v);
    let g = &mut ctx.gpr;
    ctx.fpr[0].set_u32l(lw(m, g[SP], 0x54) as u32);
    g[A0] = addu(g[SP], 0x7C);
    g[A1] = g[u];
    g[A2] = g[x];
    g[A3] = g[S0];
    sw(m, g[SP], 0x10, u64::from(ctx.fpr[0].u32l()));
    call(imports::func_80000D80, m, ctx);
}

/// A `T`: `r` re-read into `g[r]` if `load`, then `func_80000B00(p, x, y,
/// z, s0, g[r])` with `p` re-read.
fn e94_t(m: &mut Mem, ctx: &mut RecompContext, r: usize, load: bool, x: u64, y: u64, z: u64) {
    let g = &mut ctx.gpr;
    if load {
        g[r] = lw(m, g[SP], 0xC0);
    }
    g[A0] = lw(m, g[SP], 0xA8);
    g[A1] = x;
    g[A2] = y;
    g[A3] = z;
    sw(m, g[SP], 0x10, g[S0]);
    sw(m, g[SP], 0x14, g[r]);
    call(imports::func_80000B00, m, ctx);
}

/// Sums -2 and 4 (`L_8000121C`), `w` in `f0`.
fn e94_one_inside(m: &mut Mem, ctx: &mut RecompContext) {
    let g = &mut ctx.gpr;
    // (inside, next, prev, r's register)
    let (i, next, prev, r) = if g[V0] != 0 {
        if g[T0] != 0 {
            (S3, S1, S2, T7)
        } else {
            (S2, S3, S1, T6)
        }
    } else {
        (S1, S2, S3, T5)
    };
    e94_x_pair(m, ctx, i, next, prev);
    let g = &mut ctx.gpr;
    g[S0] = lw(m, g[SP], 0xB8);
    let (sp, gi) = (g[SP], g[i]);
    e94_t(m, ctx, r, true, gi, addu(sp, 0x88), addu(sp, 0x7C));
}

/// Sums -1 and 2 (`L_80001088`), `w` in `f0`.
fn e94_one_outside(m: &mut Mem, ctx: &mut RecompContext) {
    let g = &mut ctx.gpr;
    // (outside, next, prev, r's registers: `None` keeps the first)
    let (o, next, prev, r1, r2) = if g[V0] == 0 {
        if g[T0] == 0 {
            (S3, S1, S2, S3, None)
        } else {
            (S2, S3, S1, T3, Some(T4))
        }
    } else {
        (S1, S2, S3, T1, Some(T2))
    };
    e94_x_pair(m, ctx, o, next, prev);
    let g = &mut ctx.gpr;
    g[S0] = lw(m, g[SP], 0xB8);
    let (sp, gn, gp) = (g[SP], g[next], g[prev]);
    e94_t(m, ctx, r1, true, addu(sp, 0x88), gn, addu(sp, 0x7C));
    e94_t(m, ctx, r2.unwrap_or(r1), r2.is_some(), addu(sp, 0x7C), gn, gp);
}

/// Sum 1 (`L_80001350`): one corner inside, one below, one above.
fn e94_straddle(m: &mut Mem, ctx: &mut RecompContext) {
    let g = &mut ctx.gpr;
    // I's x from the frame copy, then (inside, next, prev, the class of
    // next, its frame slot).
    ctx.fpr[8].set_u32l(lw(m, g[SP], 0x38) as u32);
    let (i, next, prev, cls, slot) = if g[V0] != 0 {
        ctx.fpr[8].set_u32l(lw(m, g[SP], 0x30) as u32);
        if g[T0] != 0 {
            (S3, S1, S2, V0, 0x9A)
        } else {
            ctx.fpr[8].set_u32l(lw(m, g[SP], 0x34) as u32);
            (S2, S3, S1, V1, 0x96)
        }
    } else {
        (S1, S2, S3, T0, 0x98)
    };
    let f = &mut ctx.fpr;
    sw(m, g[SP], 0x70, u64::from(f[8].u32l()));
    f[10].set_u32l(lw(m, g[i], 4) as u32);
    sw(m, g[SP], 0x74, u64::from(f[10].u32l()));
    f[4].set_u32l(lw(m, g[i], 8) as u32);
    sh(m, g[SP], slot, g[cls]);
    // The C stores w (+0x10) between these two; the words are distinct.
    sw(m, g[SP], 0x78, u64::from(f[4].u32l()));
    // A (w = hi from f14), B.
    e94_x_first(m, ctx, 14, false, next, prev);
    e94_x(m, ctx, 6, E94_LO, 0x58, next, prev);
    let g = &mut ctx.gpr;
    g[cls] = lh(m, g[SP], slot);
    g[AT] = 2;
    if g[cls] != g[AT] {
        e94_x(m, ctx, 4, E94_HI, 0x7C, i, prev);
        e94_x(m, ctx, 6, E94_LO, 0x64, i, next);
    } else {
        e94_x(m, ctx, 8, E94_HI, 0x7C, i, next);
        e94_x(m, ctx, 10, E94_LO, 0x64, i, prev);
    }
    let g = &mut ctx.gpr;
    g[S0] = lw(m, g[SP], 0xB8);
    let sp = g[SP];
    e94_t(m, ctx, S3, true, addu(sp, 0x88), addu(sp, 0x7C), addu(sp, 0x70));
    e94_t(m, ctx, S3, false, addu(sp, 0x88), addu(sp, 0x70), addu(sp, 0x58));
    e94_t(m, ctx, S3, false, addu(sp, 0x70), addu(sp, 0x64), addu(sp, 0x58));
}

/// Sums 0 and 3 (`L_80001684`): the odd corner `o` on one side, the others
/// on the other (or all inside).
fn e94_two_sides(m: &mut Mem, ctx: &mut RecompContext) {
    let g = &mut ctx.gpr;
    // (odd, next, prev, the FPRs of the three loaded w's)
    let (o, next, prev, fr) = if g[T0] != g[V1] {
        if g[V1] != g[V0] {
            (S3, S1, S2, [4, 6, 8])
        } else {
            (S2, S3, S1, [6, 8, 10])
        }
    } else {
        (S1, S2, S3, [8, 10, 4])
    };
    e94_x_first(m, ctx, 14, false, o, next);
    e94_x(m, ctx, fr[0], E94_HI, 0x7C, o, prev);
    e94_x(m, ctx, fr[1], E94_LO, 0x70, o, prev);
    e94_x(m, ctx, fr[2], E94_LO, 0x64, o, next);
    let g = &mut ctx.gpr;
    g[S0] = lw(m, g[SP], 0xB8);
    let sp = g[SP];
    e94_t(m, ctx, T8, true, addu(sp, 0x88), addu(sp, 0x7C), addu(sp, 0x70));
    e94_t(m, ctx, T9, true, addu(sp, 0x88), addu(sp, 0x70), addu(sp, 0x64));
}

/// `func_80001864(n, a, b, c, q)` (the query's centre against a triangle in
/// the plane `n`, **guess**; `q` is a stack argument): with `P` the foot of
/// `q` on the plane ([`func_800819A4`](crate::math::func_800819A4)), `D(x) =
/// dz*dz + (dx*dx + dy*dy)` for `d = q - x`:
/// - if `q` is behind (`dy*n.y`.. summed as `n.z*d.z + (d.x*n.x + d.y*n.y) <
///   0` for `d = q - a`): nothing, unless the word `[0x8009A27C]` lets back
///   faces in.
/// - nothing if `P` is too far (not `D(P) <= [0x800AE8DC]`).
/// - `P` outside the triangle ([`func_800005B4`](crate::math::func_800005B4)
///   with the edges `b - a`, `c - b`, `a - c`) is replaced by the closest
///   point of the edges `a b`, `b c`, `c a`
///   ([`func_80081A2C`](crate::math::func_80081A2C)), a later one only if
///   strictly nearer.
/// - With `[0x8009A288]` set, `P` is appended to the list at `0x800AE978`
///   (**guess**: for a debug display), up to 63 by the count `[0x8009A284]`
///   (s16; QUIRK: a negative count writes before the list).
/// - If `D(P) <= T` (`T = [TRACKED]`): in [`MODE`] 3 the triangle is clipped
///   to the plane pair, [`func_80000E94`]`(P, a, b, c, q, D(P), n)`, from
///   behind as `(P, a, c, b, ..)` with `n.xyz` negated in place first.
///   Otherwise `P` is the best point: `[TRACKED] = D(P)`, `[0x800AE8B8] = P`,
///   `[0x800AEC7C] = 1` and `[0x800AE8D8] = [0x800AE938]`.
///
/// Frame (`sp - 0xB0`): `ra`, `s4`..`s0` at `+0x44..+0x30`, `f20` (64-bit) at
/// `+0x28`, restored; "from behind" at `+0x68`, `P` at `+0x74`, `q - a` at
/// `+0x80`, the edges and then their closest points at `+0xA4`, `+0x98`,
/// `+0x8C`; `q`'s components at `+0x5C` (z), `+0x60` (y), `+0x64` (x), `d.y`
/// at `+0x50` and a z at `+0x48`; outgoing arguments at `+0x10..+0x18`.
/// Meanwhile `s0 = q`, `s1 = a`, `s2 = n`, `s3 = b`, `s4 = c`, `f20 = D(P)`.
///
/// Domain: canonical pointers to 12 bytes (16 for `n`), not overlapping the
/// frame; no NaN operand of the differences, products and sums, nor in the
/// callees (their domains).
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80001864(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    const SAVED: [(i32, usize); 6] = [(0x30, S0), (0x44, RA), (0x40, S4), (0x3C, S3), (0x38, S2), (0x34, S1)];
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0xB0i64) as u64);
    for (off, r) in SAVED {
        sw(m, g[SP], off, g[r]);
    }
    sd(m, g[SP], 0x28, ctx.fpr[20].u64);
    triangle_query(m, ctx);
    let g = &mut ctx.gpr;
    ctx.fpr[20].u64 = ld(m, g[SP], 0x28);
    for (off, r) in SAVED {
        g[r] = lw(m, g[SP], off);
    }
    g[SP] = addu(g[SP], 0xB0);
}

/// [`func_80001864`] inside its frame.
unsafe fn triangle_query(m: &mut Mem, ctx: &mut RecompContext) {
    let g = &mut ctx.gpr;
    let f = &mut ctx.fpr;
    g[S0] = lw(m, g[SP], 0xC0);
    sw(m, g[SP], 0x68, 0);
    f[8].set_u32l(lw(m, g[A1], 0) as u32);
    f[10].set_u32l(lw(m, g[S0], 0) as u32);
    g[S1] = g[A1];
    g[S2] = g[A0];
    f[6].set_fl(f[10].fl() - f[8].fl());
    g[S3] = g[A2];
    g[S4] = g[A3];
    g[T9] = li(0x800A_0000);
    sw(m, g[SP], 0x80, u64::from(f[6].u32l()));
    f[10].set_u32l(lw(m, g[A1], 4) as u32);
    f[4].set_u32l(lw(m, g[S0], 4) as u32);
    f[8].set_fl(f[4].fl() - f[10].fl());
    sw(m, g[SP], 0x84, u64::from(f[8].u32l()));
    f[4].set_u32l(lw(m, g[A1], 8) as u32);
    f[6].set_u32l(lw(m, g[S0], 8) as u32);
    f[8].set_u32l(lw(m, g[SP], 0x80) as u32);
    g[A1] = g[S0];
    f[10].set_fl(f[6].fl() - f[4].fl());
    sw(m, g[SP], 0x88, u64::from(f[10].u32l()));
    f[6].set_u32l(lw(m, g[A0], 0) as u32);
    f[10].set_u32l(lw(m, g[SP], 0x84) as u32);
    f[4].set_fl(f[8].fl() * f[6].fl());
    f[8].set_u32l(lw(m, g[A0], 4) as u32);
    f[6].set_fl(f[10].fl() * f[8].fl());
    f[8].set_u32l(lw(m, g[A0], 8) as u32);
    f[10].set_fl(f[4].fl() + f[6].fl());
    f[4].set_u32l(lw(m, g[SP], 0x88) as u32);
    f[6].set_fl(f[8].fl() * f[4].fl());
    f[4].set_u32l(0);
    f[8].set_fl(f[6].fl() + f[10].fl());
    if f[8].fl() < f[4].fl() {
        g[T9] = lw(m, g[T9], -0x5D84);
        g[T0] = 1;
        if g[T9] == 0 {
            return;
        }
        sw(m, g[SP], 0x68, g[T0]);
    }
    g[A2] = addu(g[SP], 0x74);
    call(imports::func_800819A4, m, ctx);
    // D(P), to f20.
    let g = &mut ctx.gpr;
    let f = &mut ctx.fpr;
    f[6].set_u32l(lw(m, g[S0], 8) as u32);
    f[10].set_u32l(lw(m, g[SP], 0x7C) as u32);
    f[8].set_u32l(lw(m, g[S0], 0) as u32);
    f[4].set_u32l(lw(m, g[SP], 0x74) as u32);
    f[0].set_fl(f[6].fl() - f[10].fl());
    f[10].set_u32l(lw(m, g[SP], 0x78) as u32);
    f[6].set_u32l(lw(m, g[S0], 4) as u32);
    f[2].set_fl(f[8].fl() - f[4].fl());
    g[AT] = li(0x800B_0000);
    f[12].set_fl(f[6].fl() - f[10].fl());
    f[8].set_fl(f[2].fl() * f[2].fl());
    f[4].set_fl(f[12].fl() * f[12].fl());
    f[6].set_fl(f[8].fl() + f[4].fl());
    f[10].set_fl(f[0].fl() * f[0].fl());
    f[8].set_u32l(lw(m, g[AT], -0x1724) as u32);
    f[20].set_fl(f[10].fl() + f[6].fl());
    if !(f[20].fl() <= f[8].fl()) {
        return;
    }
    triangle_edges(m, ctx);
    let g = &mut ctx.gpr;
    g[A0] = addu(g[SP], 0x74);
    if g[V0] == 0 {
        triangle_nearest(m, ctx);
    }
    let g = &mut ctx.gpr;
    let f = &mut ctx.fpr;
    g[T4] = lw(m, li(0x800A_0000), -0x5D78);
    g[A0] = li(0x8009_A284);
    g[T8] = li(0x800B_0000);
    if g[T4] != 0 {
        g[V1] = lh(m, g[A0], 0);
        g[T6] = li(0x800A_E978);
        g[AT] = slt(g[V1], 0x3F);
        g[T5] = sll(g[V1], 2);
        if g[AT] != 0 {
            // 12 count.
            g[T5] = subu(g[T5], g[V1]);
            g[T5] = sll(g[T5], 2);
            g[V0] = addu(g[T5], g[T6]);
            g[T7] = addu(g[V1], 1);
            sh(m, g[A0], 0, g[T7]);
            for (r, off) in [(10, 0), (4, 4), (6, 8)] {
                f[r].set_u32l(lw(m, g[SP], 0x74 + off) as u32);
                sw(m, g[V0], off, u64::from(f[r].u32l()));
            }
        }
    }
    g[V1] = li(TRACKED);
    f[8].set_u32l(lw(m, g[V1], 0) as u32);
    if !(f[20].fl() <= f[8].fl()) {
        return;
    }
    g[T8] = lh(m, g[T8], -0x16CC);
    g[AT] = 3;
    g[V0] = li(TRACKED + 8);
    if g[T8] == g[AT] {
        g[T9] = lw(m, g[SP], 0x68);
        g[A0] = addu(g[SP], 0x74);
        g[A1] = g[S1];
        if g[T9] == 0 {
            g[A2] = g[S3];
            g[A3] = g[S4];
        } else {
            f[10].set_u32l(lw(m, g[S2], 0) as u32);
            f[6].set_u32l(lw(m, g[S2], 4) as u32);
            f[4].set_fl(-f[10].fl());
            f[10].set_u32l(lw(m, g[S2], 8) as u32);
            sw(m, g[S2], 0, u64::from(f[4].u32l()));
            f[8].set_fl(-f[6].fl());
            f[4].set_fl(-f[10].fl());
            sw(m, g[S2], 4, u64::from(f[8].u32l()));
            sw(m, g[S2], 8, u64::from(f[4].u32l()));
            g[A2] = g[S4];
            g[A3] = g[S3];
        }
        sw(m, g[SP], 0x10, g[S0]);
        sw(m, g[SP], 0x14, u64::from(f[20].u32l()));
        sw(m, g[SP], 0x18, g[S2]);
        call(imports::func_80000E94, m, ctx);
        return;
    }
    g[T0] = 1;
    g[AT] = li(0x800B_0000);
    sw(m, g[AT], -0x1384, g[T0]);
    sw(m, g[V1], 0, u64::from(f[20].u32l()));
    g[T1] = lw(m, li(0x800B_0000), -0x16C8);
    sw(m, g[AT], -0x1728, g[T1]);
    for (r, off) in [(6, 0), (8, 4), (10, 8)] {
        f[r].set_u32l(lw(m, g[SP], 0x74 + off) as u32);
        sw(m, g[V0], off, u64::from(f[r].u32l()));
    }
}

/// Step 3 of [`func_80001864`]: the edges to the frame, `v0` = whether `P`
/// is inside.
unsafe fn triangle_edges(m: &mut Mem, ctx: &mut RecompContext) {
    let g = &mut ctx.gpr;
    let f = &mut ctx.fpr;
    g[T1] = addu(g[SP], 0xA4);
    g[T2] = addu(g[SP], 0x98);
    g[T3] = addu(g[SP], 0x8C);
    g[A0] = addu(g[SP], 0x74);
    g[A1] = g[S1];
    g[A2] = g[S3];
    g[A3] = g[S4];
    // (to, from, slot), and per component the registers the C used: the
    // minuend, the subtrahend, the difference.
    const EDGES: [(usize, usize, i32, [(usize, usize, usize); 3]); 3] = [
        (S3, S1, 0xA4, [(4, 10, 6), (8, 4, 10), (6, 8, 4)]),
        (S4, S3, 0x98, [(10, 6, 8), (4, 10, 6), (8, 4, 10)]),
        (S1, S4, 0x8C, [(6, 8, 4), (10, 6, 8), (4, 10, 6)]),
    ];
    for (to, from, slot, regs) in EDGES {
        for (k, (x, y, d)) in regs.into_iter().enumerate() {
            let off = 4 * k as i32;
            f[x].set_u32l(lw(m, g[to], off) as u32);
            f[y].set_u32l(lw(m, g[from], off) as u32);
            f[d].set_fl(f[x].fl() - f[y].fl());
            sw(m, g[SP], slot + off, u64::from(f[d].u32l()));
        }
    }
    sw(m, g[SP], 0x18, g[T3]);
    sw(m, g[SP], 0x14, g[T2]);
    sw(m, g[SP], 0x10, g[T1]);
    call(imports::func_800005B4, m, ctx);
}

/// Step 4 of [`func_80001864`] (`a0 = P`): `P` and `f20` from the edges'
/// closest points.
unsafe fn triangle_nearest(m: &mut Mem, ctx: &mut RecompContext) {
    for (from, to, slot) in [(S1, S3, 0xA4), (S3, S4, 0x98), (S4, S1, 0x8C)] {
        let g = &mut ctx.gpr;
        g[A0] = addu(g[SP], 0x74);
        g[A1] = g[from];
        g[A2] = g[to];
        g[A3] = addu(g[SP], slot);
        call(imports::func_80081A2C, m, ctx);
    }
    let g = &mut ctx.gpr;
    let f = &mut ctx.fpr;
    // The first: P = k1, f20 = D(k1).
    f[8].set_u32l(lw(m, g[S0], 8) as u32);
    f[4].set_u32l(lw(m, g[SP], 0xAC) as u32);
    f[10].set_u32l(lw(m, g[S0], 0) as u32);
    f[6].set_u32l(lw(m, g[SP], 0xA4) as u32);
    f[0].set_fl(f[8].fl() - f[4].fl());
    f[8].set_u32l(lw(m, g[S0], 4) as u32);
    sw(m, g[SP], 0x48, u64::from(f[4].u32l()));
    f[2].set_fl(f[10].fl() - f[6].fl());
    f[10].set_u32l(lw(m, g[SP], 0xA8) as u32);
    sw(m, g[SP], 0x74, u64::from(f[6].u32l()));
    f[12].set_fl(f[8].fl() - f[10].fl());
    f[8].set_fl(f[2].fl() * f[2].fl());
    sw(m, g[SP], 0x78, u64::from(f[10].u32l()));
    f[10].set_u32l(lw(m, g[SP], 0xA0) as u32);
    f[4].set_fl(f[12].fl() * f[12].fl());
    f[8].set_fl(f[8].fl() + f[4].fl());
    f[4].set_fl(f[0].fl() * f[0].fl());
    f[20].set_fl(f[4].fl() + f[8].fl());
    f[4].set_u32l(lw(m, g[SP], 0x48) as u32);
    sw(m, g[SP], 0x7C, u64::from(f[4].u32l()));
    // The second, k2 = (f6, [+0x9C], f10).
    f[8].set_u32l(lw(m, g[S0], 8) as u32);
    sw(m, g[SP], 0x5C, u64::from(f[8].u32l()));
    f[4].set_u32l(lw(m, g[S0], 0) as u32);
    f[6].set_u32l(lw(m, g[SP], 0x5C) as u32);
    sw(m, g[SP], 0x64, u64::from(f[4].u32l()));
    f[16].set_fl(f[6].fl() - f[10].fl());
    f[4].set_u32l(lw(m, g[S0], 4) as u32);
    f[6].set_u32l(lw(m, g[SP], 0x98) as u32);
    f[8].set_u32l(lw(m, g[SP], 0x64) as u32);
    sw(m, g[SP], 0x60, u64::from(f[4].u32l()));
    f[4].set_u32l(lw(m, g[SP], 0x9C) as u32);
    f[18].set_fl(f[8].fl() - f[6].fl());
    f[8].set_u32l(lw(m, g[SP], 0x60) as u32);
    f[8].set_fl(f[8].fl() - f[4].fl());
    sw(m, g[SP], 0x50, u64::from(f[8].u32l()));
    f[4].set_fl(f[8].fl() * f[8].fl());
    f[8].set_fl(f[18].fl() * f[18].fl());
    f[8].set_fl(f[8].fl() + f[4].fl());
    f[4].set_fl(f[16].fl() * f[16].fl());
    f[14].set_fl(f[4].fl() + f[8].fl());
    if f[14].fl() < f[20].fl() {
        f[4].set_u32l(lw(m, g[SP], 0x9C) as u32);
        sw(m, g[SP], 0x74, u64::from(f[6].u32l()));
        sw(m, g[SP], 0x7C, u64::from(f[10].u32l()));
        sw(m, g[SP], 0x78, u64::from(f[4].u32l()));
        f[20].set_u32l(f[14].u32l());
        // q's components again (the same words).
        for (r, off, slot) in [(8, 0, 0x64), (6, 4, 0x60), (4, 8, 0x5C)] {
            f[r].set_u32l(lw(m, g[S0], off) as u32);
            sw(m, g[SP], slot, u64::from(f[r].u32l()));
        }
    }
    // The third, k3 = (f4, f6, f8).
    f[10].set_u32l(lw(m, g[SP], 0x5C) as u32);
    f[8].set_u32l(lw(m, g[SP], 0x94) as u32);
    f[6].set_u32l(lw(m, g[SP], 0x64) as u32);
    f[4].set_u32l(lw(m, g[SP], 0x8C) as u32);
    f[0].set_fl(f[10].fl() - f[8].fl());
    f[10].set_u32l(lw(m, g[SP], 0x60) as u32);
    sw(m, g[SP], 0x48, u64::from(f[8].u32l()));
    f[2].set_fl(f[6].fl() - f[4].fl());
    f[6].set_u32l(lw(m, g[SP], 0x90) as u32);
    f[12].set_fl(f[10].fl() - f[6].fl());
    f[10].set_fl(f[2].fl() * f[2].fl());
    f[8].set_fl(f[12].fl() * f[12].fl());
    f[10].set_fl(f[10].fl() + f[8].fl());
    f[8].set_fl(f[0].fl() * f[0].fl());
    f[14].set_fl(f[8].fl() + f[10].fl());
    if f[14].fl() < f[20].fl() {
        f[8].set_u32l(lw(m, g[SP], 0x48) as u32);
        sw(m, g[SP], 0x74, u64::from(f[4].u32l()));
        sw(m, g[SP], 0x78, u64::from(f[6].u32l()));
        f[20].set_u32l(f[14].u32l());
        sw(m, g[SP], 0x7C, u64::from(f[8].u32l()));
    }
}

/// `func_80001E80(plane, a, b, c, ray)` (the query's ray against a
/// triangle, **guess**): `plane` is the triangle's `n` then `d` (4 floats),
/// `a`, `b`, `c` its corners, `ray` (on the stack) is `o`, `v` and a length
/// (7 floats, as [`func_80001D34`](crate::math::func_80001D34) takes them).
/// With `e = n.z*v.z + (v.x*n.x + v.y*n.y)` (in that order, not fused): if
/// `0 < e` it needs the word `[0x8009A278]` nonzero (a back face, `back =
/// 1`), otherwise `[0x8009A274]` (`back = 0`); if that word is 0 nothing
/// happens. Then `t` = [`func_80001D34`](crate::math::func_80001D34)`(plane,
/// ray, h)` (`h` a frame point); nothing more unless `0 <= t` and `t < T`
/// (`T = [TRACKED]`). With the edges `b - a`, `c - b`, `a - c`, if
/// [`func_800005B4`](crate::math::func_800005B4)`(h, a, b, c, ..)` says `h`
/// is inside: `[0x800AEC7C] = 1`, `[TRACKED] = t`, `TRACKED + 8 = h`,
/// `[0x800AE8D8] = [0x800AE938]`, and `TRACKED + 0x18 = n`, or `-n` for a
/// back face (each component loaded just before its store).
///
/// Frame (`sp - 0x78`): `ra`, `s2`, `s1`, `s0` at `+0x34..+0x28`
/// (`s0 = plane`, `s1 = b`, `s2 = a`), restored sign-extended; `back` at
/// `+0x38` around both calls, `c` spilled to its home slot `+0x84` and
/// re-read, `t` at `+0x40` around the second call; `h` at `+0x48`, the
/// edges at `+0x6C`, `+0x60`, `+0x54` (each component stored after its
/// subtraction), and their addresses as [`func_800005B4`]'s stack
/// arguments at `+0x10..+0x18`. Leaves `t6 = ray`, `t7`/`t8` `0x800A0000`
/// or the flag word, `v1 = back`, `a0 = plane`, `a1 = ray`, `a2 = h`, `f8
/// = 0.0`, `f0 = e` when it stops at the flags; after the first call `f2 =
/// t`, `f18 = 0.0`, `at = 0x800B0000`, `f6 = T` past the first compare;
/// the edge temporaries, `t9`, `t0`, `t1` and the second callee's
/// registers after it; on a hit `t2 = 1`, `t3` the copied word, `v0 =
/// 0x800AE8C8` and `f4`..`f18` from the copies.
///
/// Domain: canonical pointers (16, 12, 12, 12 and 28 bytes) not overlapping
/// the frame or [`TRACKED`]; no NaN operand of the products and sums of `e`,
/// of the edge differences or of a negation (back faces); the callees'
/// domains. `T`, `t` and `e` are only compared.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80001E80(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    let f = &mut ctx.fpr;
    'done: {
        g[SP] = addu(g[SP], (-0x78i64) as u64);
        g[T6] = lw(m, g[SP], 0x88);
        sw(m, g[SP], 0x34, g[RA]);
        sw(m, g[SP], 0x30, g[S2]);
        sw(m, g[SP], 0x2C, g[S1]);
        sw(m, g[SP], 0x28, g[S0]);
        // e = n.z*v.z + (v.x*n.x + v.y*n.y)
        f[6].set_u32l(lw(m, g[A0], 0) as u32);
        f[4].set_u32l(lw(m, g[T6], 0xC) as u32);
        f[16].set_u32l(lw(m, g[A0], 4) as u32);
        f[10].set_u32l(lw(m, g[T6], 0x10) as u32);
        f[8].set_fl(f[4].fl() * f[6].fl());
        f[6].set_u32l(lw(m, g[A0], 8) as u32);
        g[S0] = g[A0];
        f[18].set_fl(f[10].fl() * f[16].fl());
        f[10].set_u32l(lw(m, g[T6], 0x14) as u32);
        g[S1] = g[A2];
        g[S2] = g[A1];
        f[16].set_fl(f[6].fl() * f[10].fl());
        g[V1] = 0;
        g[T7] = li(0x800A_0000);
        g[T8] = li(0x800A_0000);
        g[A1] = lw(m, g[SP], 0x88);
        f[4].set_fl(f[8].fl() + f[18].fl());
        f[8].set_u32l(0);
        g[A2] = addu(g[SP], 0x48);
        g[A0] = g[S0];
        f[0].set_fl(f[16].fl() + f[4].fl());
        if f[8].fl() < f[0].fl() {
            g[T7] = lw(m, g[T7], -0x5D88);
            if g[T7] == 0 {
                break 'done;
            }
            g[V1] = 1;
        } else {
            g[T8] = lw(m, g[T8], -0x5D8C);
            if g[T8] == 0 {
                break 'done;
            }
        }
        sw(m, g[SP], 0x38, g[V1]);
        sw(m, g[SP], 0x84, g[A3]);
        call(imports::func_80001D34, m, ctx);
        let g = &mut ctx.gpr;
        let f = &mut ctx.fpr;
        f[18].set_u32l(0);
        g[V1] = lw(m, g[SP], 0x38);
        g[A3] = lw(m, g[SP], 0x84);
        f[2].set_u32l(f[0].u32l());
        g[AT] = li(0x800B_0000);
        if f[0].fl() < f[18].fl() {
            break 'done;
        }
        f[6].set_u32l(lw(m, g[AT], -0x1750) as u32);
        if !(f[0].fl() < f[6].fl()) {
            break 'done;
        }
        // The edges b - a, c - b, a - c.
        f[10].set_u32l(lw(m, g[S1], 0) as u32);
        f[16].set_u32l(lw(m, g[S2], 0) as u32);
        g[T9] = addu(g[SP], 0x6C);
        g[T0] = addu(g[SP], 0x60);
        f[4].set_fl(f[10].fl() - f[16].fl());
        g[T1] = addu(g[SP], 0x54);
        g[A0] = addu(g[SP], 0x48);
        g[A1] = g[S2];
        sw(m, g[SP], 0x6C, u64::from(f[4].u32l()));
        f[18].set_u32l(lw(m, g[S2], 4) as u32);
        f[8].set_u32l(lw(m, g[S1], 4) as u32);
        g[A2] = g[S1];
        f[6].set_fl(f[8].fl() - f[18].fl());
        sw(m, g[SP], 0x70, u64::from(f[6].u32l()));
        f[16].set_u32l(lw(m, g[S2], 8) as u32);
        f[10].set_u32l(lw(m, g[S1], 8) as u32);
        f[4].set_fl(f[10].fl() - f[16].fl());
        sw(m, g[SP], 0x74, u64::from(f[4].u32l()));
        f[8].set_u32l(lw(m, g[A3], 0) as u32);
        f[18].set_u32l(lw(m, g[S1], 0) as u32);
        f[6].set_fl(f[8].fl() - f[18].fl());
        sw(m, g[SP], 0x60, u64::from(f[6].u32l()));
        f[10].set_u32l(lw(m, g[A3], 4) as u32);
        f[16].set_u32l(lw(m, g[S1], 4) as u32);
        f[4].set_fl(f[10].fl() - f[16].fl());
        sw(m, g[SP], 0x64, u64::from(f[4].u32l()));
        f[8].set_u32l(lw(m, g[A3], 8) as u32);
        f[18].set_u32l(lw(m, g[S1], 8) as u32);
        f[6].set_fl(f[8].fl() - f[18].fl());
        sw(m, g[SP], 0x68, u64::from(f[6].u32l()));
        f[16].set_u32l(lw(m, g[A3], 0) as u32);
        f[10].set_u32l(lw(m, g[S2], 0) as u32);
        f[4].set_fl(f[10].fl() - f[16].fl());
        sw(m, g[SP], 0x54, u64::from(f[4].u32l()));
        f[18].set_u32l(lw(m, g[A3], 4) as u32);
        f[8].set_u32l(lw(m, g[S2], 4) as u32);
        f[6].set_fl(f[8].fl() - f[18].fl());
        sw(m, g[SP], 0x58, u64::from(f[6].u32l()));
        f[16].set_u32l(lw(m, g[A3], 8) as u32);
        f[10].set_u32l(lw(m, g[S2], 8) as u32);
        sw(m, g[SP], 0x40, u64::from(f[2].u32l()));
        sw(m, g[SP], 0x38, g[V1]);
        f[4].set_fl(f[10].fl() - f[16].fl());
        sw(m, g[SP], 0x18, g[T1]);
        sw(m, g[SP], 0x14, g[T0]);
        sw(m, g[SP], 0x10, g[T9]);
        sw(m, g[SP], 0x5C, u64::from(f[4].u32l()));
        call(imports::func_800005B4, m, ctx);
        let g = &mut ctx.gpr;
        let f = &mut ctx.fpr;
        g[V1] = lw(m, g[SP], 0x38);
        f[2].set_u32l(lw(m, g[SP], 0x40) as u32);
        if g[V0] == 0 {
            break 'done;
        }
        // Record the hit.
        g[T2] = 1;
        g[AT] = li(0x800B_0000);
        sw(m, g[AT], -0x1384, g[T2]);
        g[V0] = li(0x800B_0000);
        g[AT] = li(0x800B_0000);
        f[8].set_u32l(lw(m, g[SP], 0x48) as u32);
        f[18].set_u32l(lw(m, g[SP], 0x4C) as u32);
        f[6].set_u32l(lw(m, g[SP], 0x50) as u32);
        g[V0] = addu(g[V0], (-0x1748i64) as u64);
        sw(m, g[AT], -0x1750, u64::from(f[2].u32l()));
        g[T3] = li(0x800B_0000);
        sw(m, g[V0], 0, u64::from(f[8].u32l()));
        sw(m, g[V0], 4, u64::from(f[18].u32l()));
        sw(m, g[V0], 8, u64::from(f[6].u32l()));
        g[T3] = lw(m, g[T3], -0x16C8);
        g[AT] = li(0x800B_0000);
        sw(m, g[AT], -0x1728, g[T3]);
        f[10].set_u32l(lw(m, g[S0], 0) as u32);
        g[V0] = li(0x800A_E8C8);
        if g[V1] == 0 {
            sw(m, g[V0], 0, u64::from(f[10].u32l()));
            f[16].set_u32l(lw(m, g[S0], 4) as u32);
            sw(m, g[V0], 4, u64::from(f[16].u32l()));
            f[4].set_u32l(lw(m, g[S0], 8) as u32);
            sw(m, g[V0], 8, u64::from(f[4].u32l()));
        } else {
            f[16].set_fl(-f[10].fl());
            sw(m, g[V0], 0, u64::from(f[16].u32l()));
            f[4].set_u32l(lw(m, g[S0], 4) as u32);
            f[8].set_fl(-f[4].fl());
            sw(m, g[V0], 4, u64::from(f[8].u32l()));
            f[18].set_u32l(lw(m, g[S0], 8) as u32);
            f[6].set_fl(-f[18].fl());
            sw(m, g[V0], 8, u64::from(f[6].u32l()));
        }
    }
    let g = &mut ctx.gpr;
    g[RA] = lw(m, g[SP], 0x34);
    g[S0] = lw(m, g[SP], 0x28);
    g[S1] = lw(m, g[SP], 0x2C);
    g[S2] = lw(m, g[SP], 0x30);
    g[SP] = addu(g[SP], 0x78);
}

/// `func_800020D8(verts, mode, idx)` (an indexed mesh face against the
/// query's box and ray, **guess**): `verts` holds s16 triples (6 bytes
/// each), `idx` u16 indices, `mode` an s16 (from `a1`'s low half). Corner
/// `k` is `verts + 6 idx[k]` (each index re-read, times 6 by `multu`), its
/// halfwords converted to floats at `sp + 0x28 + 12k` (corners 0..2, and 3
/// if `mode == 2`). With the box `min` at `0x800AE928`, `max` at
/// `0x800AE918`, it returns if all corners have `x < min.x`, or all
/// `max.x < x`, then the same for `y`, then `z` (each test stops at the
/// first corner that fails it). Otherwise, with `ray` = `0x800AE8E8`:
/// - `mode == 2` (a quad): [`func_800179EC`](crate::math::func_800179EC)`(pl,
///   c0, c1, c3)`, [`func_80001E80`]`(pl, c0, c1, c3, ray)`, then the same
///   for `(c1, c2, c3)`;
/// - `mode == 1`: the triangle `(c0, c2, c1)`, otherwise `(c0, c1, c2)`.
///
/// `pl` is the frame's `+0x58` (`n`, `d`).
///
/// Frame (`sp - 0x68`): `ra` at `+0x1C`, restored sign-extended; `a1` to
/// its home slot `+0x6C`; the corners at `+0x28..+0x57`; `ray` as the
/// stack argument `+0x10`. Leaves `v0` = max, `v1` = min (the box
/// addresses), `at` = 2 or 1, `t0`..`t9` from the
/// conversions (the last four hold corner 2's z, or corner 3's), `f4`..
/// `f18` the converted values and the box tests' loads, `f0` the last
/// bound loaded, `f2` corner 0's coordinate of the last axis tested; with
/// a call, the callees' registers, `a0`..`a3` the last call's arguments
/// and `t6`..`t9` = `ray` for the calls' stack argument.
///
/// Domain: canonical pointers (the indices any u16, the vertices they
/// reach readable); the box and the corners are only compared (NaN
/// allowed); the callees' domains (the ray against the converted corners'
/// plane).
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_800020D8(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    'done: {
        let g = &mut ctx.gpr;
        g[SP] = addu(g[SP], (-0x68i64) as u64);
        sw(m, g[SP], 0x1C, g[RA]);
        sw(m, g[SP], 0x6C, g[A1]);
        g[V0] = 6;
        g[T6] = sll(g[A1], 16);
        g[A1] = sra(g[T6], 16);
        g[AT] = 2;
        g[V1] = li(0x800A_E928);
        for j in 0..9 {
            idx_corner(m, ctx, j);
        }
        let g = &mut ctx.gpr;
        let f = &mut ctx.fpr;
        let sp = g[SP];
        f[2].set_u32l(lw(m, sp, 0x28) as u32);
        if g[A1] != g[AT] {
            // A triangle; v1 = min, v0 = max.
            f[0].set_u32l(lw(m, g[V1], 0) as u32);
            g[V0] = li(0x800A_E918);
            if beyond(m, f, sp, true, 2, &[(6, 0x34), (8, 0x40)], None) {
                break 'done;
            }
            f[0].set_u32l(lw(m, g[V0], 0) as u32);
            if beyond(m, f, sp, false, 2, &[(10, 0x34), (16, 0x40)], Some(0x2C)) {
                break 'done;
            }
            f[0].set_u32l(lw(m, g[V1], 4) as u32);
            if beyond(m, f, sp, true, 2, &[(18, 0x38), (4, 0x44)], None) {
                break 'done;
            }
            f[0].set_u32l(lw(m, g[V0], 4) as u32);
            if beyond(m, f, sp, false, 2, &[(6, 0x38), (8, 0x44)], Some(0x30)) {
                break 'done;
            }
            f[0].set_u32l(lw(m, g[V1], 8) as u32);
            if beyond(m, f, sp, true, 2, &[(10, 0x3C), (16, 0x48)], None) {
                break 'done;
            }
            f[0].set_u32l(lw(m, g[V0], 8) as u32);
            g[AT] = 1;
            if beyond(m, f, sp, false, 2, &[(18, 0x3C), (4, 0x48)], None) {
                break 'done;
            }
            let (b, c, ray) = if g[A1] != g[AT] { (0x34, 0x40, T9) } else { (0x40, 0x34, T8) };
            face(m, ctx, ray, 0x28, b, c);
        } else {
            // A quad: corner 3, then the tests over four corners.
            for j in 9..12 {
                idx_corner(m, ctx, j);
            }
            let g = &mut ctx.gpr;
            let f = &mut ctx.fpr;
            g[V1] = li(0x800A_E928);
            f[0].set_u32l(lw(m, g[V1], 0) as u32);
            f[2].set_u32l(lw(m, sp, 0x28) as u32);
            f[4].set_u32l(lw(m, sp, 0x28) as u32);
            g[V0] = li(0x800A_E918);
            if beyond(m, f, sp, true, 4, &[(6, 0x34), (8, 0x40), (10, 0x4C)], None) {
                break 'done;
            }
            f[0].set_u32l(lw(m, g[V0], 0) as u32);
            if beyond(m, f, sp, false, 2, &[(16, 0x34), (18, 0x40), (4, 0x4C)], Some(0x2C)) {
                break 'done;
            }
            f[0].set_u32l(lw(m, g[V1], 4) as u32);
            if beyond(m, f, sp, true, 2, &[(6, 0x38), (8, 0x44), (10, 0x50)], None) {
                break 'done;
            }
            f[0].set_u32l(lw(m, g[V0], 4) as u32);
            if beyond(m, f, sp, false, 2, &[(16, 0x38), (18, 0x44), (4, 0x50)], Some(0x30)) {
                break 'done;
            }
            f[0].set_u32l(lw(m, g[V1], 8) as u32);
            if beyond(m, f, sp, true, 2, &[(6, 0x3C), (8, 0x48), (10, 0x54)], None) {
                break 'done;
            }
            f[0].set_u32l(lw(m, g[V0], 8) as u32);
            g[A0] = addu(sp, 0x58);
            g[A1] = addu(sp, 0x28);
            g[A2] = addu(sp, 0x34);
            if beyond(m, f, sp, false, 2, &[(16, 0x3C), (18, 0x48), (4, 0x54)], None) {
                break 'done;
            }
            face(m, ctx, T6, 0x28, 0x34, 0x4C);
            face(m, ctx, T7, 0x34, 0x40, 0x4C);
        }
    }
    let g = &mut ctx.gpr;
    g[RA] = lw(m, g[SP], 0x1C);
    g[SP] = addu(g[SP], 0x68);
}

/// The temporaries the conversions of [`func_800020D8`] and
/// [`func_800026BC`] rotate through, from `t8`.
const MESH_TEMPS: [usize; 10] = [T8, T9, T0, T1, T2, T3, T4, T5, T6, T7];

/// [`func_800020D8`]'s conversion `j` (corner `j / 3`, component `j % 3`):
/// the index re-read and times 6 (`v0`), the halfword converted through
/// the FPR pair `j % 3` picks, to `sp + 0x28 + 4j`.
fn idx_corner(m: &mut Mem, ctx: &mut RecompContext, j: usize) {
    let g = &mut ctx.gpr;
    let f = &mut ctx.fpr;
    let [a, b, c, d] = [0, 1, 2, 3].map(|i| MESH_TEMPS[(4 * j + i) % 10]);
    let (k, comp) = ((j / 3) as i32, (j % 3) as i32);
    let (fi, fo) = [(4, 6), (8, 10), (16, 18)][j % 3];
    g[a] = lhu(m, g[A2], 2 * k);
    let (lo, _) = multu(g[a], g[V0]);
    g[b] = lo;
    g[c] = addu(g[A0], g[b]);
    g[d] = lh(m, g[c], 2 * comp);
    f[fi].set_u32l(g[d] as u32);
    f[fo].set_fl(fpu::cvt_s_w(f[fi].u32l(), fpu::NEAREST));
    sw(m, g[SP], 0x28 + 4 * j as i32, u64::from(f[fo].u32l()));
}

/// One box test of [`func_800020D8`] and [`func_800026BC`], the bound in
/// `f0`: whether every corner is beyond it (`x < f0` if `below`, else `f0
/// < x`). Corner 0 is in `f[c0]`; the others are loaded from `sp + off`
/// into `f[r]` one ahead of their test, as the C interleaves them, and
/// with `reload` `f2` gets the next axis's corner 0 after the first test.
fn beyond(m: &Mem, f: &mut [Fpr; 32], sp: u64, below: bool, c0: usize, cs: &[(usize, i32)], reload: Option<i32>) -> bool {
    let cmp = |x: f32, b: f32| if below { x < b } else { b < x };
    f[cs[0].0].set_u32l(lw(m, sp, cs[0].1) as u32);
    let mut c = cmp(f[c0].fl(), f[0].fl());
    if let Some(o) = reload {
        f[2].set_u32l(lw(m, sp, o) as u32);
    }
    for j in 0..cs.len() {
        if !c {
            return false;
        }
        c = cmp(f[cs[j].0].fl(), f[0].fl());
        if let Some(&(r, o)) = cs.get(j + 1) {
            f[r].set_u32l(lw(m, sp, o) as u32);
        }
    }
    c
}

/// A face of [`func_800020D8`] and [`func_800026BC`]: the plane of the
/// frame corners at `sp + a`, `+ b`, `+ c` into `sp + 0x58`
/// ([`func_800179EC`](crate::math::func_800179EC)), then the ray
/// `0x800AE8E8` (through `g[ray]` to the stack argument) against it
/// ([`func_80001E80`]).
fn face(m: &mut Mem, ctx: &mut RecompContext, ray: usize, a: u64, b: u64, c: u64) {
    let g = &mut ctx.gpr;
    g[A0] = addu(g[SP], 0x58);
    g[A1] = addu(g[SP], a);
    g[A2] = addu(g[SP], b);
    g[A3] = addu(g[SP], c);
    call(imports::func_800179EC, m, ctx);
    let g = &mut ctx.gpr;
    g[ray] = li(0x800A_E8E8);
    sw(m, g[SP], 0x10, g[ray]);
    g[A0] = addu(g[SP], 0x58);
    g[A1] = addu(g[SP], a);
    g[A2] = addu(g[SP], b);
    g[A3] = addu(g[SP], c);
    call(imports::func_80001E80, m, ctx);
}

/// `func_800026BC(verts, mode)` (a mesh face with inline vertices against
/// the query's box and ray, **guess**): [`func_800020D8`] with the corners
/// read in place, 4 s16 triples at `verts` (12 halfwords, corner 3 only
/// for `mode == 2`), each converted to `sp + 0x28 + 4j`. The box tests,
/// the faces, the frame and the domain are the same.
///
/// Leaves `v0` = min (`0x800AE928`), `v1` = max (`0x800AE918`), `at`, the
/// conversion temporaries (one per halfword, `t8`, `t9`, `t0`.. in turn),
/// FPRs as [`func_800020D8`], and with a call the callees' registers and
/// `t0`..`t3` = `ray`.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_800026BC(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    'done: {
        let g = &mut ctx.gpr;
        g[SP] = addu(g[SP], (-0x68i64) as u64);
        sw(m, g[SP], 0x1C, g[RA]);
        sw(m, g[SP], 0x6C, g[A1]);
        g[T6] = sll(g[A1], 16);
        g[A1] = sra(g[T6], 16);
        g[AT] = 2;
        g[V0] = li(0x800B_0000);
        g[V0] = addu(g[V0], (-0x16D8i64) as u64);
        for j in 0..9 {
            inline_corner(m, ctx, j);
        }
        let g = &mut ctx.gpr;
        let f = &mut ctx.fpr;
        let sp = g[SP];
        f[2].set_u32l(lw(m, sp, 0x28) as u32);
        if g[A1] != g[AT] {
            // A triangle; v0 = min, v1 = max.
            f[0].set_u32l(lw(m, g[V0], 0) as u32);
            g[V1] = li(0x800A_E918);
            if beyond(m, f, sp, true, 2, &[(6, 0x34), (8, 0x40)], None) {
                break 'done;
            }
            f[0].set_u32l(lw(m, g[V1], 0) as u32);
            if beyond(m, f, sp, false, 2, &[(10, 0x34), (16, 0x40)], Some(0x2C)) {
                break 'done;
            }
            f[0].set_u32l(lw(m, g[V0], 4) as u32);
            if beyond(m, f, sp, true, 2, &[(18, 0x38), (4, 0x44)], None) {
                break 'done;
            }
            f[0].set_u32l(lw(m, g[V1], 4) as u32);
            if beyond(m, f, sp, false, 2, &[(6, 0x38), (8, 0x44)], Some(0x30)) {
                break 'done;
            }
            f[0].set_u32l(lw(m, g[V0], 8) as u32);
            if beyond(m, f, sp, true, 2, &[(10, 0x3C), (16, 0x48)], None) {
                break 'done;
            }
            f[0].set_u32l(lw(m, g[V1], 8) as u32);
            g[AT] = 1;
            if beyond(m, f, sp, false, 2, &[(18, 0x3C), (4, 0x48)], None) {
                break 'done;
            }
            let (b, c, ray) = if g[A1] != g[AT] { (0x34, 0x40, T3) } else { (0x40, 0x34, T2) };
            face(m, ctx, ray, 0x28, b, c);
        } else {
            // A quad: corner 3, then the tests over four corners.
            for j in 9..12 {
                inline_corner(m, ctx, j);
            }
            let g = &mut ctx.gpr;
            let f = &mut ctx.fpr;
            g[V0] = li(0x800A_E928);
            f[0].set_u32l(lw(m, g[V0], 0) as u32);
            g[V1] = li(0x800B_0000);
            f[4].set_u32l(lw(m, sp, 0x28) as u32);
            g[V1] = addu(g[V1], (-0x16E8i64) as u64);
            f[2].set_u32l(lw(m, sp, 0x28) as u32);
            if beyond(m, f, sp, true, 4, &[(6, 0x34), (8, 0x40), (10, 0x4C)], None) {
                break 'done;
            }
            f[0].set_u32l(lw(m, g[V1], 0) as u32);
            if beyond(m, f, sp, false, 2, &[(16, 0x34), (18, 0x40), (4, 0x4C)], Some(0x2C)) {
                break 'done;
            }
            f[0].set_u32l(lw(m, g[V0], 4) as u32);
            if beyond(m, f, sp, true, 2, &[(6, 0x38), (8, 0x44), (10, 0x50)], None) {
                break 'done;
            }
            f[0].set_u32l(lw(m, g[V1], 4) as u32);
            if beyond(m, f, sp, false, 2, &[(16, 0x38), (18, 0x44), (4, 0x50)], Some(0x30)) {
                break 'done;
            }
            f[0].set_u32l(lw(m, g[V0], 8) as u32);
            if beyond(m, f, sp, true, 2, &[(6, 0x3C), (8, 0x48), (10, 0x54)], None) {
                break 'done;
            }
            f[0].set_u32l(lw(m, g[V1], 8) as u32);
            g[A0] = addu(sp, 0x58);
            g[A1] = addu(sp, 0x28);
            g[A2] = addu(sp, 0x34);
            if beyond(m, f, sp, false, 2, &[(16, 0x3C), (18, 0x48), (4, 0x54)], None) {
                break 'done;
            }
            face(m, ctx, T0, 0x28, 0x34, 0x4C);
            face(m, ctx, T1, 0x34, 0x40, 0x4C);
        }
    }
    let g = &mut ctx.gpr;
    g[RA] = lw(m, g[SP], 0x1C);
    g[SP] = addu(g[SP], 0x68);
}

/// [`func_800026BC`]'s conversion `j`: halfword `j` of `verts` through a
/// temporary and the FPR pair `j % 3` picks, to `sp + 0x28 + 4j`.
fn inline_corner(m: &mut Mem, ctx: &mut RecompContext, j: usize) {
    let g = &mut ctx.gpr;
    let f = &mut ctx.fpr;
    let t = MESH_TEMPS[j % 10];
    let (fi, fo) = [(4, 6), (8, 10), (16, 18)][j % 3];
    g[t] = lh(m, g[A0], 2 * j as i32);
    f[fi].set_u32l(g[t] as u32);
    f[fo].set_fl(fpu::cvt_s_w(f[fi].u32l(), fpu::NEAREST));
    sw(m, g[SP], 0x28 + 4 * j as i32, u64::from(f[fo].u32l()));
}

/// `func_800038E8(flags, pout, p, nout, n)` (query into model space,
/// **guess**): `n` is a stack argument, all are vec3 pointers. With `M` the
/// matrix stack's top ([`func_800059A8`](crate::matrix::func_800059A8),
/// frame copy), `T` its translation row, the plane offsets `d1 =
/// [0x800AE96C]`, `d2 = [0x800AE970]` and results `[0x800AE954]`,
/// `[0x800AE958]`, the plane parts done only when [`MODE`] is 3:
/// - flags bit 0 clear: `pout = p`; `nout = n`, results `d1`, `d2`.
/// - bit 0 set, bit 1 clear: `pout = p - T`; `nout = n`, results `d1 - e`
///   and `d2 - e` with `e = T.z*nout.z + (nout.x*T.x + nout.y*T.y)`
///   (computed twice from `nout` read back).
/// - bits 0 and 1 set: with `I = M^-1`
///   ([`func_800160BC`](crate::math::func_800160BC)) and `U` its
///   translation row: `pout = p * I` as a point
///   ([`func_80016CAC`](crate::math::func_80016CAC)); `nout = n * I`'s 3x3
///   part ([`func_80016BF4`](crate::math::func_80016BF4)), results `e + d1`
///   and `e + d2` with `e = U.z*nout.z + (nout.x*U.x + nout.y*U.y)`
///   (twice, as above).
///
/// Copies and differences go component by component (load, store).
/// Frame (`sp - 0xA8`): `ra`, `s2`, `s1`, `s0` at `+0x24..+0x18`, `M` at
/// `+0x68`, `I` at `+0x28`; `flags` spilled to its home slot `sp + 0`.
/// Leaves `a1 = n` once loaded, `a0`, `a2` the last call's arguments,
/// `t*`/`at` from the tests and `f4`..`f18` from the path.
///
/// Domain: canonical pointers to 12 bytes outside the frame, `pout` and
/// `nout` each disjoint from the inputs or equal to them; no NaN operand in
/// the arithmetic here or in the callees'.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_800038E8(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    'b_80003B30: {
        g[SP] = addu(g[SP], (-0xA8i64) as u64);
        sw(m, g[SP], 0x20, g[S2]);
        sw(m, g[SP], 0x1C, g[S1]);
        sw(m, g[SP], 0x18, g[S0]);
        g[T7] = g[A0] & 1;
        g[S0] = g[A3];
        g[S1] = g[A1];
        g[S2] = g[A2];
        sw(m, g[SP], 0x24, g[RA]);
        sw(m, g[SP], 0xA8, g[A0]);
        if g[T7] == 0 {
            // World space: copies.
            ctx.fpr[4].set_u32l(lw(m, g[S2], 0) as u32);
            g[T2] = li(0x800B_0000);
            g[AT] = 3;
            sw(m, g[S1], 0, u64::from(ctx.fpr[4].u32l()));
            ctx.fpr[8].set_u32l(lw(m, g[S2], 4) as u32);
            sw(m, g[S1], 4, u64::from(ctx.fpr[8].u32l()));
            ctx.fpr[16].set_u32l(lw(m, g[S2], 8) as u32);
            sw(m, g[S1], 8, u64::from(ctx.fpr[16].u32l()));
            g[T2] = lh(m, g[T2], -0x16CC);
            g[A1] = lw(m, g[SP], 0xB8);
            if g[T2] != g[AT] {
                g[RA] = lw(m, g[SP], 0x24);
                break 'b_80003B30;
            }
            ctx.fpr[10].set_u32l(lw(m, g[A1], 0) as u32);
            g[AT] = li(0x800B_0000);
            sw(m, g[S0], 0, u64::from(ctx.fpr[10].u32l()));
            ctx.fpr[6].set_u32l(lw(m, g[A1], 4) as u32);
            sw(m, g[S0], 4, u64::from(ctx.fpr[6].u32l()));
            ctx.fpr[18].set_u32l(lw(m, g[A1], 8) as u32);
            sw(m, g[S0], 8, u64::from(ctx.fpr[18].u32l()));
            ctx.fpr[4].set_u32l(lw(m, g[AT], -0x1694) as u32);
            g[AT] = li(0x800B_0000);
            sw(m, g[AT], -0x16AC, u64::from(ctx.fpr[4].u32l()));
            g[AT] = li(0x800B_0000);
            ctx.fpr[8].set_u32l(lw(m, g[AT], -0x1690) as u32);
            g[AT] = li(0x800B_0000);
            sw(m, g[AT], -0x16A8, u64::from(ctx.fpr[8].u32l()));
        } else {
            g[A0] = addu(g[SP], 0x68);
            call(imports::func_800059A8, m, ctx);
            let g = &mut ctx.gpr;
            g[T8] = lw(m, g[SP], 0xA8);
            g[A0] = addu(g[SP], 0x28);
            ctx.fpr[16].set_u32l(lw(m, g[SP], 0x98) as u32);
            g[T9] = g[T8] & 2;
            if g[T9] == 0 {
                // Translation only: pout = p - T, offsets less nout . T.
                ctx.fpr[4].set_u32l(lw(m, g[S2], 0) as u32);
                g[T1] = li(0x800B_0000);
                g[AT] = 3;
                ctx.fpr[6].set_fl(ctx.fpr[4].fl() - ctx.fpr[16].fl());
                sw(m, g[S1], 0, u64::from(ctx.fpr[6].u32l()));
                ctx.fpr[8].set_u32l(lw(m, g[SP], 0x9C) as u32);
                ctx.fpr[18].set_u32l(lw(m, g[S2], 4) as u32);
                ctx.fpr[10].set_fl(ctx.fpr[18].fl() - ctx.fpr[8].fl());
                sw(m, g[S1], 4, u64::from(ctx.fpr[10].u32l()));
                ctx.fpr[16].set_u32l(lw(m, g[SP], 0xA0) as u32);
                ctx.fpr[4].set_u32l(lw(m, g[S2], 8) as u32);
                ctx.fpr[6].set_fl(ctx.fpr[4].fl() - ctx.fpr[16].fl());
                sw(m, g[S1], 8, u64::from(ctx.fpr[6].u32l()));
                g[T1] = lh(m, g[T1], -0x16CC);
                g[A1] = lw(m, g[SP], 0xB8);
                if g[T1] != g[AT] {
                    g[RA] = lw(m, g[SP], 0x24);
                    break 'b_80003B30;
                }
                ctx.fpr[18].set_u32l(lw(m, g[A1], 0) as u32);
                g[AT] = li(0x800B_0000);
                sw(m, g[S0], 0, u64::from(ctx.fpr[18].u32l()));
                ctx.fpr[8].set_u32l(lw(m, g[A1], 4) as u32);
                ctx.fpr[4].set_u32l(lw(m, g[S0], 0) as u32);
                sw(m, g[S0], 4, u64::from(ctx.fpr[8].u32l()));
                ctx.fpr[10].set_u32l(lw(m, g[A1], 8) as u32);
                ctx.fpr[18].set_u32l(lw(m, g[S0], 4) as u32);
                sw(m, g[S0], 8, u64::from(ctx.fpr[10].u32l()));
                ctx.fpr[16].set_u32l(lw(m, g[SP], 0x98) as u32);
                ctx.fpr[8].set_u32l(lw(m, g[SP], 0x9C) as u32);
                ctx.fpr[6].set_fl(ctx.fpr[4].fl() * ctx.fpr[16].fl());
                ctx.fpr[10].set_fl(ctx.fpr[18].fl() * ctx.fpr[8].fl());
                ctx.fpr[18].set_u32l(lw(m, g[SP], 0xA0) as u32);
                ctx.fpr[4].set_fl(ctx.fpr[6].fl() + ctx.fpr[10].fl());
                ctx.fpr[6].set_u32l(lw(m, g[S0], 8) as u32);
                ctx.fpr[10].set_fl(ctx.fpr[18].fl() * ctx.fpr[6].fl());
                ctx.fpr[6].set_fl(ctx.fpr[10].fl() + ctx.fpr[4].fl());
                ctx.fpr[10].set_u32l(lw(m, g[AT], -0x1694) as u32);
                g[AT] = li(0x800B_0000);
                ctx.fpr[4].set_fl(ctx.fpr[10].fl() - ctx.fpr[6].fl());
                sw(m, g[AT], -0x16AC, u64::from(ctx.fpr[4].u32l()));
                ctx.fpr[10].set_u32l(lw(m, g[S0], 0) as u32);
                ctx.fpr[4].set_u32l(lw(m, g[S0], 4) as u32);
                g[AT] = li(0x800B_0000);
                ctx.fpr[6].set_fl(ctx.fpr[10].fl() * ctx.fpr[16].fl());
                ctx.fpr[10].set_fl(ctx.fpr[4].fl() * ctx.fpr[8].fl());
                ctx.fpr[4].set_u32l(lw(m, g[S0], 8) as u32);
                ctx.fpr[8].set_fl(ctx.fpr[18].fl() * ctx.fpr[4].fl());
                ctx.fpr[16].set_fl(ctx.fpr[6].fl() + ctx.fpr[10].fl());
                ctx.fpr[10].set_u32l(lw(m, g[AT], -0x1690) as u32);
                g[AT] = li(0x800B_0000);
                ctx.fpr[6].set_fl(ctx.fpr[8].fl() + ctx.fpr[16].fl());
                ctx.fpr[18].set_fl(ctx.fpr[10].fl() - ctx.fpr[6].fl());
                sw(m, g[AT], -0x16A8, u64::from(ctx.fpr[18].u32l()));
            } else {
                // Full inverse: pout = p * I, nout = n * I (3x3), offsets
                // plus nout . U.
                g[A1] = addu(g[SP], 0x68);
                call(imports::func_800160BC, m, ctx);
                let g = &mut ctx.gpr;
                g[A0] = g[S1];
                g[A1] = g[S2];
                g[A2] = addu(g[SP], 0x28);
                call(imports::func_80016CAC, m, ctx);
                let g = &mut ctx.gpr;
                g[T0] = li(0x800B_0000);
                g[T0] = lh(m, g[T0], -0x16CC);
                g[AT] = 3;
                g[A1] = lw(m, g[SP], 0xB8);
                g[A0] = g[S0];
                if g[T0] == g[AT] {
                    g[A2] = addu(g[SP], 0x28);
                    call(imports::func_80016BF4, m, ctx);
                    let g = &mut ctx.gpr;
                    ctx.fpr[4].set_u32l(lw(m, g[S0], 0) as u32);
                    ctx.fpr[6].set_u32l(lw(m, g[SP], 0x58) as u32);
                    ctx.fpr[10].set_u32l(lw(m, g[S0], 4) as u32);
                    ctx.fpr[16].set_u32l(lw(m, g[SP], 0x5C) as u32);
                    ctx.fpr[8].set_fl(ctx.fpr[4].fl() * ctx.fpr[6].fl());
                    g[AT] = li(0x800B_0000);
                    ctx.fpr[18].set_fl(ctx.fpr[10].fl() * ctx.fpr[16].fl());
                    ctx.fpr[10].set_u32l(lw(m, g[SP], 0x60) as u32);
                    ctx.fpr[4].set_fl(ctx.fpr[8].fl() + ctx.fpr[18].fl());
                    ctx.fpr[8].set_u32l(lw(m, g[S0], 8) as u32);
                    ctx.fpr[18].set_fl(ctx.fpr[10].fl() * ctx.fpr[8].fl());
                    ctx.fpr[8].set_fl(ctx.fpr[18].fl() + ctx.fpr[4].fl());
                    ctx.fpr[18].set_u32l(lw(m, g[AT], -0x1694) as u32);
                    g[AT] = li(0x800B_0000);
                    ctx.fpr[4].set_fl(ctx.fpr[8].fl() + ctx.fpr[18].fl());
                    sw(m, g[AT], -0x16AC, u64::from(ctx.fpr[4].u32l()));
                    ctx.fpr[8].set_u32l(lw(m, g[S0], 0) as u32);
                    ctx.fpr[4].set_u32l(lw(m, g[S0], 4) as u32);
                    g[AT] = li(0x800B_0000);
                    ctx.fpr[18].set_fl(ctx.fpr[8].fl() * ctx.fpr[6].fl());
                    ctx.fpr[8].set_fl(ctx.fpr[4].fl() * ctx.fpr[16].fl());
                    ctx.fpr[4].set_u32l(lw(m, g[S0], 8) as u32);
                    ctx.fpr[16].set_fl(ctx.fpr[10].fl() * ctx.fpr[4].fl());
                    ctx.fpr[6].set_fl(ctx.fpr[18].fl() + ctx.fpr[8].fl());
                    ctx.fpr[8].set_u32l(lw(m, g[AT], -0x1690) as u32);
                    g[AT] = li(0x800B_0000);
                    ctx.fpr[18].set_fl(ctx.fpr[16].fl() + ctx.fpr[6].fl());
                    ctx.fpr[10].set_fl(ctx.fpr[18].fl() + ctx.fpr[8].fl());
                    sw(m, g[AT], -0x16A8, u64::from(ctx.fpr[10].u32l()));
                }
            }
        }
        let g = &mut ctx.gpr;
        g[RA] = lw(m, g[SP], 0x24);
    }
    let g = &mut ctx.gpr;
    g[S0] = lw(m, g[SP], 0x18);
    g[S1] = lw(m, g[SP], 0x1C);
    g[S2] = lw(m, g[SP], 0x20);
    g[SP] = addu(g[SP], 0xA8);
}

/// `func_80003B44(flags)` (the query's result back to world space,
/// **guess**): if bit 0 is set, with `M` the matrix stack's top
/// ([`func_800059A8`](crate::matrix::func_800059A8), frame copy at `sp -
/// 0x60 + 0x20`) and `P = TRACKED + 8`: bit 1 clear, `P = T + P`
/// componentwise (`T` = `M`'s translation row, the sum in that order; x is
/// stored after y's sum is computed); bit 1 set, `P = P * M` as a point
/// ([`func_80016CAC`](crate::math::func_80016CAC)) and, unless [`MODE`] is
/// 2, `N = N * M`'s 3x3 part ([`func_80016BF4`](crate::math::func_80016BF4),
/// `N = TRACKED + 0x18`).
///
/// Frame (`sp - 0x60`): `ra` at `+0x14`; `flags` spilled to its home slot
/// `sp + 0` around the first call. Leaves `a1 = flags` (or the callees'),
/// `a0 = P` or `N`, `t7`, `t8`, `at` from the tests, and `f4`..`f18` from
/// the sums.
///
/// Domain: no NaN operand of the sums or the callees' arithmetic.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80003B44(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x60i64) as u64);
    g[T6] = g[A0] & 1;
    sw(m, g[SP], 0x14, g[RA]);
    g[A1] = g[A0];
    if g[T6] != 0 {
        g[A0] = addu(g[SP], 0x20);
        sw(m, g[SP], 0x60, g[A1]);
        call(imports::func_800059A8, m, ctx);
        let g = &mut ctx.gpr;
        g[A1] = lw(m, g[SP], 0x60);
        g[A0] = li(0x800A_E8B8);
        g[T7] = g[A1] & 2;
        ctx.fpr[4].set_u32l(lw(m, g[SP], 0x50) as u32);
        if g[T7] == 0 {
            ctx.fpr[6].set_u32l(lw(m, g[A0], 0) as u32);
            ctx.fpr[10].set_u32l(lw(m, g[SP], 0x54) as u32);
            ctx.fpr[16].set_u32l(lw(m, g[A0], 4) as u32);
            ctx.fpr[8].set_fl(ctx.fpr[4].fl() + ctx.fpr[6].fl());
            ctx.fpr[6].set_u32l(lw(m, g[A0], 8) as u32);
            ctx.fpr[4].set_u32l(lw(m, g[SP], 0x58) as u32);
            ctx.fpr[18].set_fl(ctx.fpr[10].fl() + ctx.fpr[16].fl());
            sw(m, g[A0], 0, u64::from(ctx.fpr[8].u32l()));
            ctx.fpr[8].set_fl(ctx.fpr[4].fl() + ctx.fpr[6].fl());
            sw(m, g[A0], 4, u64::from(ctx.fpr[18].u32l()));
            sw(m, g[A0], 8, u64::from(ctx.fpr[8].u32l()));
        } else {
            g[A1] = g[A0];
            g[A2] = addu(g[SP], 0x20);
            call(imports::func_80016CAC, m, ctx);
            let g = &mut ctx.gpr;
            g[T8] = li(0x800B_0000);
            g[T8] = lh(m, g[T8], -0x16CC);
            g[AT] = 2;
            g[A0] = li(0x800A_E8C8);
            if g[T8] != g[AT] {
                g[A1] = g[A0];
                g[A2] = addu(g[SP], 0x20);
                call(imports::func_80016BF4, m, ctx);
            }
        }
    }
    let g = &mut ctx.gpr;
    g[RA] = lw(m, g[SP], 0x14);
    g[SP] = addu(g[SP], 0x60);
}

/// `func_80004000(c, r, n, d1, d2)` (query setup, **guess**: a sphere of
/// radius `r` at `c` against the planes `n . x = e + d1` and `e + d2`): `r`
/// and `d1` are floats in `a1`, `a3`, `d2` on the stack. It stores
/// `[0x800AE8E0] = r`, `[0x800AE8DC] = r * r`, `c` to `0x800AE908`, `n` to
/// `0x800AE948` and again to `0x800AE960` (each component loaded, then
/// stored), then with `e = n.z*c.z + (c.x*n.x + c.y*n.y)` (both re-read):
/// `[0x800AE954] = e + d1`, `[0x800AE958] = e + d2`, both copied (read
/// back) to `0x800AE96C` and `0x800AE970`; `[0x800AE8D8] = 0`, `[TRACKED]
/// = (r * r) * K` (`r * r` read back, `K` the float at `0x800A8138`),
/// [`MODE`] = 3, the callbacks `0x80003348` and `0x80002FFC` at
/// `0x800AE93C`/`40`, `[0x800AEC78] = [0x800AEC7C] = 0`; then it resets the
/// matrix stack ([`func_8000550C`](crate::matrix::func_8000550C)).
///
/// Frame (`sp - 0x18`): `ra` at `+0x14`. Leaves `t6 = 3`, `t7`/`t8` the
/// callbacks, `a1`, `a3`, `v1`, `t0` addresses it used, `f12 = r`, `f14 =
/// d1`, `f0 = e`, and the matrix reset's registers.
///
/// Domain: canonical pointers to 12 bytes, not overlapping what it writes;
/// no NaN operand of the products and sums.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80004000(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    ctx.fpr[12].set_u32l(g[A1] as u32);
    ctx.fpr[14].set_u32l(g[A3] as u32);
    ctx.fpr[4].set_fl(ctx.fpr[12].fl() * ctx.fpr[12].fl());
    g[AT] = li(0x800B_0000);
    g[A3] = li(0x800A_E8DC);
    g[SP] = addu(g[SP], (-0x18i64) as u64);
    sw(m, g[AT], -0x1720, u64::from(ctx.fpr[12].u32l()));
    sw(m, g[SP], 0x14, g[RA]);
    sw(m, g[A3], 0, u64::from(ctx.fpr[4].u32l()));
    // c, then n twice.
    ctx.fpr[6].set_u32l(lw(m, g[A0], 0) as u32);
    g[V0] = li(0x800A_E908);
    sw(m, g[V0], 0, u64::from(ctx.fpr[6].u32l()));
    ctx.fpr[8].set_u32l(lw(m, g[A0], 4) as u32);
    g[V1] = li(0x800A_E948);
    sw(m, g[V0], 4, u64::from(ctx.fpr[8].u32l()));
    ctx.fpr[10].set_u32l(lw(m, g[A0], 8) as u32);
    g[A1] = li(0x800A_E960);
    sw(m, g[V0], 8, u64::from(ctx.fpr[10].u32l()));
    ctx.fpr[16].set_u32l(lw(m, g[A2], 0) as u32);
    g[T0] = li(0x800A_E954);
    sw(m, g[V1], 0, u64::from(ctx.fpr[16].u32l()));
    ctx.fpr[18].set_u32l(lw(m, g[A2], 4) as u32);
    g[V0] = li(0x800A_E958);
    g[AT] = li(0x800B_0000);
    sw(m, g[V1], 4, u64::from(ctx.fpr[18].u32l()));
    ctx.fpr[4].set_u32l(lw(m, g[A2], 8) as u32);
    g[T6] = 3;
    g[T7] = li(0x8000_3348);
    sw(m, g[V1], 8, u64::from(ctx.fpr[4].u32l()));
    ctx.fpr[6].set_u32l(lw(m, g[A2], 0) as u32);
    g[T8] = li(0x8000_2FFC);
    sw(m, g[A1], 0, u64::from(ctx.fpr[6].u32l()));
    ctx.fpr[8].set_u32l(lw(m, g[A2], 4) as u32);
    sw(m, g[A1], 4, u64::from(ctx.fpr[8].u32l()));
    ctx.fpr[10].set_u32l(lw(m, g[A2], 8) as u32);
    sw(m, g[A1], 8, u64::from(ctx.fpr[10].u32l()));
    // e, the two offsets and their copies.
    ctx.fpr[18].set_u32l(lw(m, g[A2], 0) as u32);
    ctx.fpr[16].set_u32l(lw(m, g[A0], 0) as u32);
    ctx.fpr[8].set_u32l(lw(m, g[A2], 4) as u32);
    ctx.fpr[6].set_u32l(lw(m, g[A0], 4) as u32);
    ctx.fpr[4].set_fl(ctx.fpr[16].fl() * ctx.fpr[18].fl());
    ctx.fpr[18].set_u32l(lw(m, g[A2], 8) as u32);
    ctx.fpr[10].set_fl(ctx.fpr[6].fl() * ctx.fpr[8].fl());
    ctx.fpr[6].set_u32l(lw(m, g[A0], 8) as u32);
    ctx.fpr[8].set_fl(ctx.fpr[18].fl() * ctx.fpr[6].fl());
    ctx.fpr[16].set_fl(ctx.fpr[4].fl() + ctx.fpr[10].fl());
    ctx.fpr[10].set_u32l(lw(m, g[SP], 0x28) as u32);
    ctx.fpr[0].set_fl(ctx.fpr[8].fl() + ctx.fpr[16].fl());
    ctx.fpr[4].set_fl(ctx.fpr[0].fl() + ctx.fpr[14].fl());
    ctx.fpr[18].set_fl(ctx.fpr[0].fl() + ctx.fpr[10].fl());
    sw(m, g[T0], 0, u64::from(ctx.fpr[4].u32l()));
    ctx.fpr[6].set_u32l(lw(m, g[T0], 0) as u32);
    sw(m, g[V0], 0, u64::from(ctx.fpr[18].u32l()));
    sw(m, g[AT], -0x1694, u64::from(ctx.fpr[6].u32l()));
    ctx.fpr[8].set_u32l(lw(m, g[V0], 0) as u32);
    g[AT] = li(0x800B_0000);
    sw(m, g[AT], -0x1690, u64::from(ctx.fpr[8].u32l()));
    // The rest of the query state.
    g[AT] = li(0x800B_0000);
    sw(m, g[AT], -0x1728, 0);
    g[AT] = li(0x800B_0000);
    ctx.fpr[4].set_u32l(lw(m, g[AT], -0x7EC8) as u32);
    ctx.fpr[16].set_u32l(lw(m, g[A3], 0) as u32);
    g[AT] = li(0x800B_0000);
    ctx.fpr[10].set_fl(ctx.fpr[16].fl() * ctx.fpr[4].fl());
    sw(m, g[AT], -0x1750, u64::from(ctx.fpr[10].u32l()));
    g[AT] = li(0x800B_0000);
    sh(m, g[AT], -0x16CC, g[T6]);
    g[AT] = li(0x800B_0000);
    sw(m, g[AT], -0x16C4, g[T7]);
    g[AT] = li(0x800B_0000);
    sw(m, g[AT], -0x16C0, g[T8]);
    g[AT] = li(0x800B_0000);
    sw(m, g[AT], -0x1388, 0);
    g[AT] = li(0x800B_0000);
    sw(m, g[AT], -0x1384, 0);
    call(imports::func_8000550C, m, ctx);
    let g = &mut ctx.gpr;
    g[RA] = lw(m, g[SP], 0x14);
    g[SP] = addu(g[SP], 0x18);
}


/// `func_80004160(p, r, s, h, u, N, e, k)` (the query's hit applied to a
/// sphere, **guess**: pushing the centre `p` out along the hit): `r` and `h`
/// are floats in `a1`, `a3`; `u` (a float), `N`, `e`, `k` (vec3 pointers)
/// are on the stack; `p` and `s` are vec3 pointers. With `T = [TRACKED]`
/// (the best squared distance), `R2 = [0x800AE8DC]` (`r * r` from
/// [`func_80004000`]), the hit point `K = TRACKED + 8` and direction `TRACKED
/// + 0x18`:
/// - If not `T < R2`: returns `v0 = 0`, nothing else changes but the frame.
/// - Otherwise `N` = the direction (word by word), `D` = `p - K` normalised
///   ([`func_800154D0`](crate::math::func_800154D0)), `Y = (D x s) x s`
///   ([`func_80015538`](crate::math::func_80015538) twice) and `l = |Y|`
///   ([`func_800153C0`](crate::math::func_800153C0)).
/// - If `l < L0` (`L0` the float at `0x800A813C`, 0.01 in the ROM): with
///   `dd = s.z*D.z + (D.x*s.x + D.y*s.y)`, `D = N * (-u - sqrt(T))` if not
///   `dd < 0`, else `D = N * -(h - sqrt(T))`
///   ([`func_800155C0`](crate::math::func_800155C0)); then `p += D` and `e =
///   -N`, component by component.
/// - Otherwise `Y = Y * (1 / l)`, `A = Y * sqrt(R2 - h*h)`, `B = s * h + A`
///   ([`func_800155EC`](crate::math::func_800155EC)), `C = Y * sqrt(R2 -
///   u*u)`, `E = s * u + C`, `F = B x D`, `G = E x D` and `fg = G.z*F.z +
///   (F.x*G.x + F.y*G.y)`:
///   - if not `fg < 0`: with `sn = N.z*s.z + (s.x*N.x + s.y*N.y)`, `P = E +
///     p` if `0 < sn`, else `B + p` (component by component); `e = E`, then
///     normalised; then `p = N * (kd - td) + p` with `kd = (K.x*N.x +
///     K.y*N.y) + K.z*N.z` and `td = N.z*P.z + (P.x*N.x + P.y*N.y)`.
///   - else `D = D * (r - sqrt(T))`, then `p += D` and `e = -N`.
/// - Then `k = K` (word by word), `[0x8009A280] = [0x800AE8D8]` if that word
///   is nonzero, and `v0 = 1`.
///
/// Sums and differences are in the order written, nothing fused; `sqrt`
/// is IEEE. `T`, `R2`, `l`, `dd`, `fg` and `sn` are only compared, but
/// `T` and the radicands go through `sqrt` on the paths that use them.
///
/// Frame (`sp - 0xC0`): `ra`, `s2`, `s1`, `s0` at `+0x24..+0x18` (`s0 = p`,
/// `s1 = N`, `s2 = s`), restored sign-extended; `r` and `h` spilled to
/// their home slots `+0xC4`, `+0xCC`. `D` at `+0xB4`, `X` at `+0x6C`, `Y`
/// at `+0x90`, `A` at `+0x84`, `B` at `+0x58`, `C` at `+0x78`, `E` at
/// `+0x4C`, `F` at `+0x40`, `G` at `+0x34`, `P` at `+0xA8`. Past the hit
/// test it leaves `v1 = [0x800AE8D8]`, `a0 = 0x800AE8B8`, `at =
/// 0x800A0000`, `f4`, `f10`, `f6` = `K`'s words, and the path's
/// temporaries and callees' registers otherwise (`f0` 0.0 or a square
/// root, `f2`, `f12`, `f14` as the path left them). The early return
/// leaves `at = 0x800B0000`, `f4 = T`, `f6 = R2`.
///
/// Domain: canonical pointers to 12 bytes not overlapping the frame or the
/// query's state; the callees' domains; no NaN operand of the differences,
/// products, sums, negations or `sqrt`s (so `T >= 0` where `sqrt(T)` is
/// taken, and `R2 - h*h`, `R2 - u*u >= 0` on the `l >= L0` path).
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80004160(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    let f = &mut ctx.fpr;
    g[AT] = li(0x800B_0000);
    f[4].set_u32l(lw(m, g[AT], -0x1750) as u32);
    g[AT] = li(0x800B_0000);
    f[6].set_u32l(lw(m, g[AT], -0x1724) as u32);
    g[SP] = addu(g[SP], (-0xC0i64) as u64);
    sw(m, g[SP], 0x20, g[S2]);
    let hit = f[4].fl() < f[6].fl();
    sw(m, g[SP], 0x18, g[S0]);
    g[S0] = g[A0];
    g[S2] = g[A2];
    sw(m, g[SP], 0x24, g[RA]);
    sw(m, g[SP], 0x1C, g[S1]);
    sw(m, g[SP], 0xC4, g[A1]);
    sw(m, g[SP], 0xCC, g[A3]);
    if !hit {
        g[V0] = 0;
        g[RA] = lw(m, g[SP], 0x24);
        g[S0] = lw(m, g[SP], 0x18);
        g[S1] = lw(m, g[SP], 0x1C);
        g[S2] = lw(m, g[SP], 0x20);
        g[SP] = addu(g[SP], 0xC0);
        return;
    }
    // N = the direction; D = p - K, normalised.
    g[V0] = li(0x800A_E8C8);
    g[S1] = lw(m, g[SP], 0xD4);
    f[8].set_u32l(lw(m, g[V0], 0) as u32);
    g[V1] = li(0x800A_E8B8);
    sw(m, g[S1], 0, u64::from(f[8].u32l()));
    f[10].set_u32l(lw(m, g[V0], 4) as u32);
    sw(m, g[S1], 4, u64::from(f[10].u32l()));
    f[18].set_u32l(lw(m, g[V0], 8) as u32);
    sw(m, g[S1], 8, u64::from(f[18].u32l()));
    f[6].set_u32l(lw(m, g[V1], 0) as u32);
    f[4].set_u32l(lw(m, g[A0], 0) as u32);
    f[18].set_u32l(lw(m, g[V1], 4) as u32);
    f[8].set_fl(f[4].fl() - f[6].fl());
    sw(m, g[SP], 0xB4, u64::from(f[8].u32l()));
    f[10].set_u32l(lw(m, g[A0], 4) as u32);
    f[8].set_u32l(lw(m, g[V1], 8) as u32);
    f[4].set_fl(f[10].fl() - f[18].fl());
    sw(m, g[SP], 0xB8, u64::from(f[4].u32l()));
    f[6].set_u32l(lw(m, g[A0], 8) as u32);
    g[A0] = addu(g[SP], 0xB4);
    f[10].set_fl(f[6].fl() - f[8].fl());
    sw(m, g[SP], 0xBC, u64::from(f[10].u32l()));
    call(imports::func_800154D0, m, ctx);
    // Y = (D x s) x s and its length.
    let g = &mut ctx.gpr;
    g[A0] = addu(g[SP], 0x6C);
    g[A1] = addu(g[SP], 0xB4);
    g[A2] = g[S2];
    call(imports::func_80015538, m, ctx);
    let g = &mut ctx.gpr;
    g[A0] = addu(g[SP], 0x90);
    g[A1] = addu(g[SP], 0x6C);
    g[A2] = g[S2];
    call(imports::func_80015538, m, ctx);
    let g = &mut ctx.gpr;
    g[A0] = addu(g[SP], 0x90);
    call(imports::func_800153C0, m, ctx);
    let g = &mut ctx.gpr;
    let f = &mut ctx.fpr;
    g[AT] = li(0x800B_0000);
    f[18].set_u32l(lw(m, g[AT], -0x7EC4) as u32);
    f[2].set_u32l(f[0].u32l());
    f[4].set_u32l(lw(m, g[SP], 0xB4) as u32);
    let parallel = f[0].fl() < f[18].fl();
    g[AT] = li(0x3F80_0000);
    if !parallel {
        f[18].set_u32l(g[AT] as u32);
        // Y /= l; A = Y sqrt(R2 - h h), B = s h + A; C = Y sqrt(R2 - u u),
        // E = s u + C.
        g[A0] = addu(g[SP], 0x90);
        g[A2] = g[A0];
        f[8].set_fl(f[18].fl() / f[2].fl());
        g[A1] = s32(f[8].u32l());
        call(imports::func_800155C0, m, ctx);
        let g = &mut ctx.gpr;
        let f = &mut ctx.fpr;
        f[2].set_u32l(lw(m, g[SP], 0xCC) as u32);
        g[AT] = li(0x800B_0000);
        f[6].set_u32l(lw(m, g[AT], -0x1724) as u32);
        f[4].set_fl(f[2].fl() * f[2].fl());
        g[A0] = addu(g[SP], 0x84);
        g[A2] = addu(g[SP], 0x90);
        f[0].set_fl(f[6].fl() - f[4].fl());
        f[0].set_fl(f[0].fl().sqrt());
        g[A1] = s32(f[0].u32l());
        call(imports::func_800155C0, m, ctx);
        let g = &mut ctx.gpr;
        g[A0] = addu(g[SP], 0x58);
        g[A1] = addu(g[SP], 0x84);
        g[A2] = lw(m, g[SP], 0xCC);
        g[A3] = g[S2];
        call(imports::func_800155EC, m, ctx);
        let g = &mut ctx.gpr;
        let f = &mut ctx.fpr;
        f[2].set_u32l(lw(m, g[SP], 0xD0) as u32);
        g[AT] = li(0x800B_0000);
        f[10].set_u32l(lw(m, g[AT], -0x1724) as u32);
        f[18].set_fl(f[2].fl() * f[2].fl());
        g[A0] = addu(g[SP], 0x78);
        g[A2] = addu(g[SP], 0x90);
        f[0].set_fl(f[10].fl() - f[18].fl());
        f[0].set_fl(f[0].fl().sqrt());
        g[A1] = s32(f[0].u32l());
        call(imports::func_800155C0, m, ctx);
        let g = &mut ctx.gpr;
        g[A0] = addu(g[SP], 0x4C);
        g[A1] = addu(g[SP], 0x78);
        g[A2] = lw(m, g[SP], 0xD0);
        g[A3] = g[S2];
        call(imports::func_800155EC, m, ctx);
        // F = B x D, G = E x D, fg = G.z*F.z + (F.x*G.x + F.y*G.y).
        let g = &mut ctx.gpr;
        g[A0] = addu(g[SP], 0x40);
        g[A1] = addu(g[SP], 0x58);
        g[A2] = addu(g[SP], 0xB4);
        call(imports::func_80015538, m, ctx);
        let g = &mut ctx.gpr;
        g[A0] = addu(g[SP], 0x34);
        g[A1] = addu(g[SP], 0x4C);
        g[A2] = addu(g[SP], 0xB4);
        call(imports::func_80015538, m, ctx);
        let g = &mut ctx.gpr;
        let f = &mut ctx.fpr;
        f[8].set_u32l(lw(m, g[SP], 0x40) as u32);
        f[6].set_u32l(lw(m, g[SP], 0x34) as u32);
        f[10].set_u32l(lw(m, g[SP], 0x44) as u32);
        f[18].set_u32l(lw(m, g[SP], 0x38) as u32);
        f[4].set_fl(f[8].fl() * f[6].fl());
        f[0].set_u32l(0);
        g[AT] = li(0x800B_0000);
        f[8].set_fl(f[10].fl() * f[18].fl());
        f[18].set_u32l(lw(m, g[SP], 0x48) as u32);
        f[10].set_u32l(lw(m, g[SP], 0x3C) as u32);
        f[6].set_fl(f[4].fl() + f[8].fl());
        f[4].set_fl(f[10].fl() * f[18].fl());
        f[8].set_fl(f[4].fl() + f[6].fl());
        if !(f[8].fl() < f[0].fl()) {
            // sn = N.z*s.z + (s.x*N.x + s.y*N.y) picks P = E + p or B + p.
            f[4].set_u32l(lw(m, g[S2], 0) as u32);
            f[6].set_u32l(lw(m, g[S1], 0) as u32);
            f[10].set_u32l(lw(m, g[S2], 4) as u32);
            f[18].set_u32l(lw(m, g[S1], 4) as u32);
            f[8].set_fl(f[4].fl() * f[6].fl());
            f[4].set_fl(f[10].fl() * f[18].fl());
            f[18].set_u32l(lw(m, g[S2], 8) as u32);
            f[10].set_u32l(lw(m, g[S1], 8) as u32);
            f[6].set_fl(f[8].fl() + f[4].fl());
            f[8].set_fl(f[10].fl() * f[18].fl());
            f[10].set_u32l(lw(m, g[SP], 0x4C) as u32);
            f[4].set_fl(f[8].fl() + f[6].fl());
            f[6].set_u32l(lw(m, g[SP], 0x58) as u32);
            if !(f[0].fl() < f[4].fl()) {
                f[4].set_u32l(lw(m, g[S0], 0) as u32);
                f[18].set_u32l(lw(m, g[SP], 0x5C) as u32);
                g[A0] = lw(m, g[SP], 0xD8);
                f[10].set_fl(f[6].fl() + f[4].fl());
                f[4].set_u32l(lw(m, g[SP], 0x60) as u32);
                sw(m, g[SP], 0xA8, u64::from(f[10].u32l()));
                f[8].set_u32l(lw(m, g[S0], 4) as u32);
                f[6].set_fl(f[18].fl() + f[8].fl());
                f[8].set_u32l(lw(m, g[SP], 0x4C) as u32);
                sw(m, g[SP], 0xAC, u64::from(f[6].u32l()));
                f[10].set_u32l(lw(m, g[S0], 8) as u32);
                f[18].set_fl(f[4].fl() + f[10].fl());
                sw(m, g[SP], 0xB0, u64::from(f[18].u32l()));
                sw(m, g[A0], 0, u64::from(f[8].u32l()));
                f[6].set_u32l(lw(m, g[SP], 0x50) as u32);
                sw(m, g[A0], 4, u64::from(f[6].u32l()));
                f[4].set_u32l(lw(m, g[SP], 0x54) as u32);
                sw(m, g[A0], 8, u64::from(f[4].u32l()));
            } else {
                f[18].set_u32l(lw(m, g[S0], 0) as u32);
                f[6].set_u32l(lw(m, g[SP], 0x50) as u32);
                g[A0] = lw(m, g[SP], 0xD8);
                f[8].set_fl(f[10].fl() + f[18].fl());
                sw(m, g[SP], 0xA8, u64::from(f[8].u32l()));
                f[4].set_u32l(lw(m, g[S0], 4) as u32);
                f[8].set_u32l(lw(m, g[SP], 0x54) as u32);
                f[18].set_fl(f[6].fl() + f[4].fl());
                sw(m, g[SP], 0xAC, u64::from(f[18].u32l()));
                f[6].set_u32l(lw(m, g[S0], 8) as u32);
                f[4].set_fl(f[8].fl() + f[6].fl());
                sw(m, g[SP], 0xB0, u64::from(f[4].u32l()));
                sw(m, g[A0], 0, u64::from(f[10].u32l()));
                f[18].set_u32l(lw(m, g[SP], 0x50) as u32);
                sw(m, g[A0], 4, u64::from(f[18].u32l()));
                f[8].set_u32l(lw(m, g[SP], 0x54) as u32);
                sw(m, g[A0], 8, u64::from(f[8].u32l()));
            }
            // e normalised; p = N (kd - td) + p.
            call(imports::func_800154D0, m, ctx);
            let g = &mut ctx.gpr;
            let f = &mut ctx.fpr;
            g[V0] = li(0x800A_E8B8);
            f[10].set_u32l(lw(m, g[V0], 0) as u32);
            f[2].set_u32l(lw(m, g[S1], 0) as u32);
            f[8].set_u32l(lw(m, g[V0], 4) as u32);
            f[12].set_u32l(lw(m, g[S1], 4) as u32);
            f[18].set_fl(f[10].fl() * f[2].fl());
            f[10].set_u32l(lw(m, g[V0], 8) as u32);
            f[14].set_u32l(lw(m, g[S1], 8) as u32);
            f[6].set_fl(f[8].fl() * f[12].fl());
            g[A0] = g[S0];
            g[A1] = g[S0];
            f[8].set_fl(f[10].fl() * f[14].fl());
            g[A3] = g[S1];
            f[4].set_fl(f[18].fl() + f[6].fl());
            f[6].set_u32l(lw(m, g[SP], 0xA8) as u32);
            f[18].set_fl(f[4].fl() + f[8].fl());
            f[10].set_fl(f[6].fl() * f[2].fl());
            f[4].set_u32l(lw(m, g[SP], 0xAC) as u32);
            f[8].set_fl(f[4].fl() * f[12].fl());
            f[4].set_u32l(lw(m, g[SP], 0xB0) as u32);
            f[6].set_fl(f[10].fl() + f[8].fl());
            f[10].set_fl(f[14].fl() * f[4].fl());
            f[8].set_fl(f[10].fl() + f[6].fl());
            f[16].set_fl(f[18].fl() - f[8].fl());
            g[A2] = s32(f[16].u32l());
            call(imports::func_800155EC, m, ctx);
        } else {
            // D *= r - sqrt(T); p += D; e = -N.
            f[0].set_u32l(lw(m, g[AT], -0x1750) as u32);
            f[10].set_u32l(lw(m, g[SP], 0xC4) as u32);
            g[A2] = addu(g[SP], 0xB4);
            f[0].set_fl(f[0].fl().sqrt());
            g[A0] = g[A2];
            f[18].set_fl(f[10].fl() - f[0].fl());
            g[A1] = s32(f[18].u32l());
            call(imports::func_800155C0, m, ctx);
            let g = &mut ctx.gpr;
            let f = &mut ctx.fpr;
            f[4].set_u32l(lw(m, g[S0], 0) as u32);
            f[6].set_u32l(lw(m, g[SP], 0xB4) as u32);
            g[A0] = lw(m, g[SP], 0xD8);
            f[10].set_u32l(lw(m, g[S0], 4) as u32);
            f[8].set_fl(f[4].fl() + f[6].fl());
            f[6].set_u32l(lw(m, g[S0], 8) as u32);
            sw(m, g[S0], 0, u64::from(f[8].u32l()));
            f[18].set_u32l(lw(m, g[SP], 0xB8) as u32);
            f[4].set_fl(f[10].fl() + f[18].fl());
            sw(m, g[S0], 4, u64::from(f[4].u32l()));
            f[8].set_u32l(lw(m, g[SP], 0xBC) as u32);
            f[10].set_fl(f[6].fl() + f[8].fl());
            sw(m, g[S0], 8, u64::from(f[10].u32l()));
            f[18].set_u32l(lw(m, g[S1], 0) as u32);
            f[4].set_fl(-f[18].fl());
            sw(m, g[A0], 0, u64::from(f[4].u32l()));
            f[6].set_u32l(lw(m, g[S1], 4) as u32);
            f[8].set_fl(-f[6].fl());
            sw(m, g[A0], 4, u64::from(f[8].u32l()));
            f[10].set_u32l(lw(m, g[S1], 8) as u32);
            f[18].set_fl(-f[10].fl());
            sw(m, g[A0], 8, u64::from(f[18].u32l()));
        }
    } else {
        // Y too short: dd = s.z*D.z + (D.x*s.x + D.y*s.y) picks the push.
        f[6].set_u32l(lw(m, g[S2], 0) as u32);
        f[10].set_u32l(lw(m, g[SP], 0xB8) as u32);
        f[18].set_u32l(lw(m, g[S2], 4) as u32);
        f[8].set_fl(f[4].fl() * f[6].fl());
        f[0].set_u32l(0);
        g[AT] = li(0x800B_0000);
        f[4].set_fl(f[10].fl() * f[18].fl());
        f[18].set_u32l(lw(m, g[SP], 0xBC) as u32);
        f[10].set_u32l(lw(m, g[S2], 8) as u32);
        f[6].set_fl(f[8].fl() + f[4].fl());
        f[8].set_fl(f[10].fl() * f[18].fl());
        f[4].set_fl(f[8].fl() + f[6].fl());
        f[6].set_u32l(lw(m, g[SP], 0xD0) as u32);
        if !(f[4].fl() < f[0].fl()) {
            f[0].set_u32l(lw(m, g[AT], -0x1750) as u32);
            f[4].set_fl(-f[6].fl());
            g[A0] = addu(g[SP], 0xB4);
            f[0].set_fl(f[0].fl().sqrt());
            g[A2] = g[S1];
            f[10].set_fl(f[4].fl() - f[0].fl());
            g[A1] = s32(f[10].u32l());
            call(imports::func_800155C0, m, ctx);
        } else {
            g[AT] = li(0x800B_0000);
            f[0].set_u32l(lw(m, g[AT], -0x1750) as u32);
            f[10].set_u32l(lw(m, g[SP], 0xCC) as u32);
            g[A0] = addu(g[SP], 0xB4);
            f[0].set_fl(f[0].fl().sqrt());
            g[A2] = g[S1];
            f[18].set_fl(f[10].fl() - f[0].fl());
            f[8].set_fl(-f[18].fl());
            g[A1] = s32(f[8].u32l());
            call(imports::func_800155C0, m, ctx);
        }
        // p += D; e = -N.
        let g = &mut ctx.gpr;
        let f = &mut ctx.fpr;
        f[18].set_u32l(lw(m, g[S0], 0) as u32);
        f[8].set_u32l(lw(m, g[SP], 0xB4) as u32);
        g[A0] = lw(m, g[SP], 0xD8);
        f[4].set_u32l(lw(m, g[S0], 4) as u32);
        f[6].set_fl(f[18].fl() + f[8].fl());
        f[8].set_u32l(lw(m, g[S0], 8) as u32);
        sw(m, g[S0], 0, u64::from(f[6].u32l()));
        f[10].set_u32l(lw(m, g[SP], 0xB8) as u32);
        f[18].set_fl(f[4].fl() + f[10].fl());
        sw(m, g[S0], 4, u64::from(f[18].u32l()));
        f[6].set_u32l(lw(m, g[SP], 0xBC) as u32);
        f[4].set_fl(f[8].fl() + f[6].fl());
        sw(m, g[S0], 8, u64::from(f[4].u32l()));
        f[10].set_u32l(lw(m, g[S1], 0) as u32);
        f[18].set_fl(-f[10].fl());
        sw(m, g[A0], 0, u64::from(f[18].u32l()));
        f[8].set_u32l(lw(m, g[S1], 4) as u32);
        f[6].set_fl(-f[8].fl());
        sw(m, g[A0], 4, u64::from(f[6].u32l()));
        f[4].set_u32l(lw(m, g[S1], 8) as u32);
        f[10].set_fl(-f[4].fl());
        sw(m, g[A0], 8, u64::from(f[10].u32l()));
    }
    // k = K; [0x8009A280] = [0x800AE8D8] if nonzero.
    let g = &mut ctx.gpr;
    let f = &mut ctx.fpr;
    g[A0] = li(0x800A_E8B8);
    g[V0] = lw(m, g[SP], 0xDC);
    f[4].set_u32l(lw(m, g[A0], 0) as u32);
    g[V1] = li(0x800B_0000);
    g[AT] = li(0x800A_0000);
    sw(m, g[V0], 0, u64::from(f[4].u32l()));
    f[10].set_u32l(lw(m, g[A0], 4) as u32);
    sw(m, g[V0], 4, u64::from(f[10].u32l()));
    f[6].set_u32l(lw(m, g[A0], 8) as u32);
    sw(m, g[V0], 8, u64::from(f[6].u32l()));
    g[V1] = lw(m, g[V1], -0x1728);
    if g[V1] != 0 {
        sw(m, g[AT], -0x5D80, g[V1]);
    }
    g[V0] = 1;
    g[RA] = lw(m, g[SP], 0x24);
    g[S0] = lw(m, g[SP], 0x18);
    g[S1] = lw(m, g[SP], 0x1C);
    g[S2] = lw(m, g[SP], 0x20);
    g[SP] = addu(g[SP], 0xC0);
}

/// `func_80004704(flags, n, out, in)` (records into model space, **guess**:
/// a point and a direction per 28-byte record, word 6 untouched): for `n >
/// 0` (a signed 64-bit test; nothing otherwise), record by record:
/// - flags bit 0 clear: words 0..5 copied;
/// - bit 0 set, bit 1 clear: with `T` the translation row of the matrix
///   stack's top `M` ([`func_800059A8`](crate::matrix::func_800059A8),
///   frame copy), `out.p = in.p - T` (T's components reloaded each time) and
///   words 3..5 copied;
/// - bits 0 and 1 set: with `I = M^-1`
///   ([`func_800160BC`](crate::math::func_800160BC)), `out.p = in.p * I` as
///   a point ([`func_80016CAC`](crate::math::func_80016CAC)) and `out.v =
///   in.v * I`'s 3x3 part ([`func_80016BF4`](crate::math::func_80016BF4)).
///
/// The first two go through the records in pairs (an odd `n`'s first record
/// on its own first), each word loaded, then stored; the loops end when the
/// input pointer reaches `in + 28 n` (32-bit arithmetic). So `out == in`
/// works, and so do the callees' frame copies.
///
/// Frame (`sp - 0xD8`): `ra`, `s6`..`s0` at `+0x34..+0x18`, `M` at `+0x98`,
/// `I` at `+0x58`; with bit 0 set `out` and `in` are spilled to their home
/// slots `sp + 8`, `sp + 0xC` around the calls. Leaves `s0`..`s6`
/// restored, `v0`, `v1`, `t8`/`t9` the loop bounds and offsets, and
/// `f4`..`f18` the last record's words (or the callees' registers).
///
/// Domain: canonical `n`, `out` and `in` in RDRAM with `out` equal to `in`
/// or disjoint from it and the frame; no NaN operand of the subtractions or
/// the callees' arithmetic.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80004704(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    'b_800049D8: {
        'b_800049D4: {
            g[SP] = addu(g[SP], (-0xD8i64) as u64);
            sw(m, g[SP], 0x30, g[S6]);
            sw(m, g[SP], 0x18, g[S0]);
            g[T6] = g[A0] & 1;
            g[S0] = g[A0];
            g[S6] = g[A1];
            sw(m, g[SP], 0x34, g[RA]);
            sw(m, g[SP], 0x2C, g[S5]);
            sw(m, g[SP], 0x28, g[S4]);
            sw(m, g[SP], 0x24, g[S3]);
            sw(m, g[SP], 0x20, g[S2]);
            sw(m, g[SP], 0x1C, g[S1]);
            if g[T6] == 0 {
                // L_800048FC
                g[S4] = 0;
                if (g[S6] as i64) > 0 {
                    g[V0] = g[S6] & 1;
                    g[T9] = sll(g[S6], 3);
                    if g[V0] != 0 {
                        ctx.fpr[4].set_u32l(lw(m, g[A3], 0) as u32);
                        g[S4] = 1;
                        sw(m, g[A2], 0, u64::from(ctx.fpr[4].u32l()));
                        ctx.fpr[6].set_u32l(lw(m, g[A3], 4) as u32);
                        sw(m, g[A2], 4, u64::from(ctx.fpr[6].u32l()));
                        ctx.fpr[8].set_u32l(lw(m, g[A3], 8) as u32);
                        sw(m, g[A2], 8, u64::from(ctx.fpr[8].u32l()));
                        ctx.fpr[10].set_u32l(lw(m, g[A3], 0xC) as u32);
                        sw(m, g[A2], 0xC, u64::from(ctx.fpr[10].u32l()));
                        ctx.fpr[16].set_u32l(lw(m, g[A3], 0x10) as u32);
                        sw(m, g[A2], 0x10, u64::from(ctx.fpr[16].u32l()));
                        ctx.fpr[18].set_u32l(lw(m, g[A3], 0x14) as u32);
                        sw(m, g[A2], 0x14, u64::from(ctx.fpr[18].u32l()));
                        if g[S4] == g[S6] {
                            break 'b_800049D4;
                        }
                    }
                    // L_80004948
                    g[V1] = sll(g[S4], 3);
                    g[V1] = subu(g[V1], g[S4]);
                    g[V1] = sll(g[V1], 2);
                    g[T9] = subu(g[T9], g[S6]);
                    g[T9] = sll(g[T9], 2);
                    g[V0] = addu(g[T9], g[A3]);
                    g[S1] = addu(g[A2], g[V1]);
                    g[S0] = addu(g[A3], g[V1]);
                    loop {
                        // L_80004968
                        ctx.fpr[4].set_u32l(lw(m, g[S0], 0) as u32);
                        g[S0] = addu(g[S0], 0x38);
                        g[S1] = addu(g[S1], 0x38);
                        sw(m, g[S1], -0x38, u64::from(ctx.fpr[4].u32l()));
                        ctx.fpr[6].set_u32l(lw(m, g[S0], -0x34) as u32);
                        sw(m, g[S1], -0x34, u64::from(ctx.fpr[6].u32l()));
                        ctx.fpr[8].set_u32l(lw(m, g[S0], -0x30) as u32);
                        sw(m, g[S1], -0x30, u64::from(ctx.fpr[8].u32l()));
                        ctx.fpr[10].set_u32l(lw(m, g[S0], -0x2C) as u32);
                        sw(m, g[S1], -0x2C, u64::from(ctx.fpr[10].u32l()));
                        ctx.fpr[16].set_u32l(lw(m, g[S0], -0x28) as u32);
                        sw(m, g[S1], -0x28, u64::from(ctx.fpr[16].u32l()));
                        ctx.fpr[18].set_u32l(lw(m, g[S0], -0x24) as u32);
                        sw(m, g[S1], -0x24, u64::from(ctx.fpr[18].u32l()));
                        ctx.fpr[4].set_u32l(lw(m, g[S0], -0x1C) as u32);
                        sw(m, g[S1], -0x1C, u64::from(ctx.fpr[4].u32l()));
                        ctx.fpr[6].set_u32l(lw(m, g[S0], -0x18) as u32);
                        sw(m, g[S1], -0x18, u64::from(ctx.fpr[6].u32l()));
                        ctx.fpr[8].set_u32l(lw(m, g[S0], -0x14) as u32);
                        sw(m, g[S1], -0x14, u64::from(ctx.fpr[8].u32l()));
                        ctx.fpr[10].set_u32l(lw(m, g[S0], -0x10) as u32);
                        sw(m, g[S1], -0x10, u64::from(ctx.fpr[10].u32l()));
                        ctx.fpr[16].set_u32l(lw(m, g[S0], -0xC) as u32);
                        sw(m, g[S1], -0xC, u64::from(ctx.fpr[16].u32l()));
                        ctx.fpr[18].set_u32l(lw(m, g[S0], -8) as u32);
                        sw(m, g[S1], -8, u64::from(ctx.fpr[18].u32l()));
                        if g[S0] == g[V0] {
                            break;
                        }
                    }
                }
            } else {
                g[S1] = addu(g[SP], 0x98);
                g[A0] = g[S1];
                sw(m, g[SP], 0xE0, g[A2]);
                sw(m, g[SP], 0xE4, g[A3]);
                call(imports::func_800059A8, m, ctx);
                let g = &mut ctx.gpr;
                g[T7] = g[S0] & 2;
                g[A2] = lw(m, g[SP], 0xE0);
                g[A3] = lw(m, g[SP], 0xE4);
                if g[T7] == 0 {
                    // L_800047D4
                    g[S4] = 0;
                    if (g[S6] as i64) > 0 {
                        g[V0] = g[S6] & 1;
                        ctx.fpr[6].set_u32l(lw(m, g[SP], 0xC8) as u32);
                        if g[V0] != 0 {
                            ctx.fpr[4].set_u32l(lw(m, g[A3], 0) as u32);
                            g[S4] = 1;
                            ctx.fpr[8].set_fl(ctx.fpr[4].fl() - ctx.fpr[6].fl());
                            sw(m, g[A2], 0, u64::from(ctx.fpr[8].u32l()));
                            ctx.fpr[16].set_u32l(lw(m, g[SP], 0xCC) as u32);
                            ctx.fpr[10].set_u32l(lw(m, g[A3], 4) as u32);
                            ctx.fpr[18].set_fl(ctx.fpr[10].fl() - ctx.fpr[16].fl());
                            sw(m, g[A2], 4, u64::from(ctx.fpr[18].u32l()));
                            ctx.fpr[6].set_u32l(lw(m, g[SP], 0xD0) as u32);
                            ctx.fpr[4].set_u32l(lw(m, g[A3], 8) as u32);
                            ctx.fpr[8].set_fl(ctx.fpr[4].fl() - ctx.fpr[6].fl());
                            sw(m, g[A2], 8, u64::from(ctx.fpr[8].u32l()));
                            ctx.fpr[10].set_u32l(lw(m, g[A3], 0xC) as u32);
                            sw(m, g[A2], 0xC, u64::from(ctx.fpr[10].u32l()));
                            ctx.fpr[16].set_u32l(lw(m, g[A3], 0x10) as u32);
                            sw(m, g[A2], 0x10, u64::from(ctx.fpr[16].u32l()));
                            ctx.fpr[18].set_u32l(lw(m, g[A3], 0x14) as u32);
                            sw(m, g[A2], 0x14, u64::from(ctx.fpr[18].u32l()));
                            if g[S4] == g[S6] {
                                break 'b_800049D4;
                            }
                        }
                        // L_80004834
                        g[V1] = sll(g[S4], 3);
                        g[V1] = subu(g[V1], g[S4]);
                        g[T8] = sll(g[S6], 3);
                        g[T8] = subu(g[T8], g[S6]);
                        g[V1] = sll(g[V1], 2);
                        g[T8] = sll(g[T8], 2);
                        g[V0] = addu(g[T8], g[A3]);
                        g[S1] = addu(g[A2], g[V1]);
                        g[S0] = addu(g[A3], g[V1]);
                        loop {
                            // L_80004858
                            ctx.fpr[4].set_u32l(lw(m, g[S0], 0) as u32);
                            ctx.fpr[6].set_u32l(lw(m, g[SP], 0xC8) as u32);
                            g[S0] = addu(g[S0], 0x38);
                            g[S1] = addu(g[S1], 0x38);
                            ctx.fpr[8].set_fl(ctx.fpr[4].fl() - ctx.fpr[6].fl());
                            sw(m, g[S1], -0x38, u64::from(ctx.fpr[8].u32l()));
                            ctx.fpr[16].set_u32l(lw(m, g[SP], 0xCC) as u32);
                            ctx.fpr[10].set_u32l(lw(m, g[S0], -0x34) as u32);
                            ctx.fpr[18].set_fl(ctx.fpr[10].fl() - ctx.fpr[16].fl());
                            sw(m, g[S1], -0x34, u64::from(ctx.fpr[18].u32l()));
                            ctx.fpr[6].set_u32l(lw(m, g[SP], 0xD0) as u32);
                            ctx.fpr[4].set_u32l(lw(m, g[S0], -0x30) as u32);
                            ctx.fpr[8].set_fl(ctx.fpr[4].fl() - ctx.fpr[6].fl());
                            sw(m, g[S1], -0x30, u64::from(ctx.fpr[8].u32l()));
                            ctx.fpr[10].set_u32l(lw(m, g[S0], -0x2C) as u32);
                            sw(m, g[S1], -0x2C, u64::from(ctx.fpr[10].u32l()));
                            ctx.fpr[16].set_u32l(lw(m, g[S0], -0x28) as u32);
                            sw(m, g[S1], -0x28, u64::from(ctx.fpr[16].u32l()));
                            ctx.fpr[18].set_u32l(lw(m, g[S0], -0x24) as u32);
                            sw(m, g[S1], -0x24, u64::from(ctx.fpr[18].u32l()));
                            ctx.fpr[6].set_u32l(lw(m, g[SP], 0xC8) as u32);
                            ctx.fpr[4].set_u32l(lw(m, g[S0], -0x1C) as u32);
                            ctx.fpr[8].set_fl(ctx.fpr[4].fl() - ctx.fpr[6].fl());
                            sw(m, g[S1], -0x1C, u64::from(ctx.fpr[8].u32l()));
                            ctx.fpr[16].set_u32l(lw(m, g[SP], 0xCC) as u32);
                            ctx.fpr[10].set_u32l(lw(m, g[S0], -0x18) as u32);
                            ctx.fpr[18].set_fl(ctx.fpr[10].fl() - ctx.fpr[16].fl());
                            sw(m, g[S1], -0x18, u64::from(ctx.fpr[18].u32l()));
                            ctx.fpr[6].set_u32l(lw(m, g[SP], 0xD0) as u32);
                            ctx.fpr[4].set_u32l(lw(m, g[S0], -0x14) as u32);
                            ctx.fpr[8].set_fl(ctx.fpr[4].fl() - ctx.fpr[6].fl());
                            sw(m, g[S1], -0x14, u64::from(ctx.fpr[8].u32l()));
                            ctx.fpr[10].set_u32l(lw(m, g[S0], -0x10) as u32);
                            sw(m, g[S1], -0x10, u64::from(ctx.fpr[10].u32l()));
                            ctx.fpr[16].set_u32l(lw(m, g[S0], -0xC) as u32);
                            sw(m, g[S1], -0xC, u64::from(ctx.fpr[16].u32l()));
                            ctx.fpr[18].set_u32l(lw(m, g[S0], -8) as u32);
                            sw(m, g[S1], -8, u64::from(ctx.fpr[18].u32l()));
                            if g[S0] == g[V0] {
                                break;
                            }
                        }
                        g[RA] = lw(m, g[SP], 0x34);
                        break 'b_800049D8;
                    }
                } else {
                    g[S5] = addu(g[SP], 0x58);
                    g[A0] = g[S5];
                    g[A1] = g[S1];
                    sw(m, g[SP], 0xE0, g[A2]);
                    sw(m, g[SP], 0xE4, g[A3]);
                    call(imports::func_800160BC, m, ctx);
                    let g = &mut ctx.gpr;
                    g[A2] = lw(m, g[SP], 0xE0);
                    g[A3] = lw(m, g[SP], 0xE4);
                    g[S4] = 0;
                    if (g[S6] as i64) > 0 {
                        g[S1] = g[A2];
                        g[S0] = g[A3];
                        g[S2] = addu(g[A2], 0xC);
                        g[S3] = addu(g[A3], 0xC);
                        loop {
                            let g = &mut ctx.gpr;
                            // L_80004794
                            g[A0] = g[S1];
                            g[A1] = g[S0];
                            g[A2] = g[S5];
                            call(imports::func_80016CAC, m, ctx);
                            let g = &mut ctx.gpr;
                            g[A0] = g[S2];
                            g[A1] = g[S3];
                            g[A2] = g[S5];
                            call(imports::func_80016BF4, m, ctx);
                            let g = &mut ctx.gpr;
                            g[S4] = addu(g[S4], 1);
                            g[S1] = addu(g[S1], 0x1C);
                            g[S0] = addu(g[S0], 0x1C);
                            g[S2] = addu(g[S2], 0x1C);
                            g[S3] = addu(g[S3], 0x1C);
                            if g[S4] == g[S6] {
                                break;
                            }
                        }
                        let g = &mut ctx.gpr;
                        g[RA] = lw(m, g[SP], 0x34);
                        break 'b_800049D8;
                    }
                }
            }
        }
        let g = &mut ctx.gpr;
        // L_800049D4
        g[RA] = lw(m, g[SP], 0x34);
    }
    let g = &mut ctx.gpr;
    // L_800049D8
    g[S0] = lw(m, g[SP], 0x18);
    g[S1] = lw(m, g[SP], 0x1C);
    g[S2] = lw(m, g[SP], 0x20);
    g[S3] = lw(m, g[SP], 0x24);
    g[S4] = lw(m, g[SP], 0x28);
    g[S5] = lw(m, g[SP], 0x2C);
    g[S6] = lw(m, g[SP], 0x30);
    g[SP] = addu(g[SP], 0xD8);
}
