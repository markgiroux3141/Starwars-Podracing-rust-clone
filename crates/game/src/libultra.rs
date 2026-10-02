//! Pure libultra functions (NOTES.md, "The OS boundary"): `sinf` and
//! `cosf` (single precision in and out, double precision inside, with the
//! constants read from their tables in the data segment; the game's own
//! maths, so ports never substitute `std`, SPEC §5.4), the 64-bit helpers
//! of `ll.c`, and `__osDisableInt`/`__osRestoreInt`, which reach CP0 Status
//! only through the runtime's hooks (NOTES.md, "CP0 Status"). Also parts of
//! libaudio: the heap, list links, and the event queue's flushes, which
//! mask interrupts through `osSetIntMask` (a contract double in the tests,
//! NOTES.md "Hardware doubles").

// Ports keep N64Recomp's names (func_8008A8C0), capitals included.
#![allow(non_snake_case)]

use crate::imports;
use crate::recomp::{addu, call, ddiv, ddivu, div, dmultu, enter, fpu, lb, lbu, ld, lh, lhu, li, lw, lwl, lwr, multu, reg::*, s32, sb, sd, sh, sll, sllv, slt, sltu, sra, srl, subu, sw, swl, swr, RecompContext};
use n64mem::Mem;

/// `func_80087CB0(x)`: `sqrtf`: `f0 = sqrt(f12)`, the single-precision
/// square root (`sqrt.s`; the host's is the same correctly rounded
/// operation). Domain: `x` not NaN (guarded).
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80087CB0(rdram: *mut u8, ctx: *mut RecompContext) {
    let (_mem, ctx) = enter(rdram, ctx);
    ctx.fpr[0].set_fl(ctx.fpr[12].fl().sqrt());
}

/// `func_80087FC0(file, line, heap, num, size)` (libultra's
/// `alHeapDBAlloc`; `size` the stack argument `sp + 0x10`): with the heap
/// record `{base, cur, len}` at `heap` and `n = (num * size + 15) & ~15`
/// (32-bit, the low word of `multu`), if `cur + n <= base + len` (unsigned)
/// returns `cur` in `v0` and advances `cur` by `n`; otherwise returns 0.
/// `file` and `line` (a debug build's caller) are only spilled to their
/// home slots `sp + 0`, `sp + 4`.
///
/// Leaves `t6 = size`, `t8 = base`, `t9 = len`, `a0 = cur`, `at` = the
/// compare, `t0 = base + len`, `t7 = n`, `t1 = t2 = cur + n`, `v1` = the
/// result.
///
/// Domain: canonical `heap` and `sp` with their words in RDRAM.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80087FC0(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[T6] = lw(m, g[SP], 0x10);
    sw(m, g[SP], 0, g[A0]);
    sw(m, g[SP], 4, g[A1]);
    let (lo, _) = multu(g[A3], g[T6]);
    g[T9] = lw(m, g[A2], 8);
    g[T8] = lw(m, g[A2], 0);
    g[A0] = lw(m, g[A2], 4);
    g[AT] = (-0x10i64) as u64;
    g[T0] = addu(g[T8], g[T9]);
    g[V1] = 0;
    g[V0] = lo;
    g[V0] = addu(g[V0], 0xF);
    g[T7] = g[V0] & g[AT];
    g[T1] = addu(g[A0], g[T7]);
    g[AT] = sltu(g[T0], g[T1]);
    g[T2] = addu(g[A0], g[T7]);
    if g[AT] == 0 {
        g[V1] = g[A0];
        sw(m, g[A2], 4, g[T2]);
    }
    g[V0] = g[V1];
}

/// `func_80088020(ln)` (libultra's `alUnlink`): unlink the doubly linked
/// node `{next, prev}` at `ln`: `next->prev = ln->prev` if `next` is set,
/// then `prev->next = ln->next` if `prev` is set (each field re-read from
/// `ln` when it is stored). `ln` itself keeps its links.
///
/// Leaves `v0` = `prev` (re-read), `t6`, `t7` the words copied.
///
/// Domain: canonical pointers with the words in RDRAM.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80088020(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[V0] = lw(m, g[A0], 0);
    if g[V0] != 0 {
        g[T6] = lw(m, g[A0], 4);
        sw(m, g[V0], 4, g[T6]);
    }
    g[V0] = lw(m, g[A0], 4);
    if g[V0] != 0 {
        g[T7] = lw(m, g[A0], 0);
        sw(m, g[V0], 0, g[T7]);
    }
}

/// `func_80088050(ln, to)` (libultra's `alLink`): insert the node `ln`
/// after `to` in a doubly linked list of `{next, prev}`: `ln->prev = to`,
/// `ln->next = to->next`, `to->next->prev = ln` if `to->next` (re-read) is
/// set, then `to->next = ln`, in that order.
///
/// Leaves `t6` = the old `to->next`, `v0` = it re-read.
///
/// Domain: canonical pointers with the words in RDRAM.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80088050(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[T6] = lw(m, g[A1], 0);
    sw(m, g[A0], 4, g[A1]);
    sw(m, g[A0], 0, g[T6]);
    g[V0] = lw(m, g[A1], 0);
    if g[V0] != 0 {
        sw(m, g[V0], 4, g[A0]);
    }
    sw(m, g[A1], 0, g[A0]);
}

/// `func_800880E0(mq, msg, count)` (libultra's `osCreateMesgQueue`): the
/// `OSMesgQueue` at `mq` gets `mtqueue` (`+0`) and `fullqueue` (`+4`) =
/// `&__osThreadTail` (`0x800A7BB0`), `validCount` (`+8`) and `first`
/// (`+0xC`) 0, `msgCount` (`+0x10`) = `count` and `msg` (`+0x14`) = `msg`
/// (the low words), stored in that order.
///
/// Leaves `t6 = t7 = 0x800A7BB0`.
///
/// Domain: `mq` in RDRAM.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_800880E0(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[T6] = li(0x800A_7BB0);
    g[T7] = li(0x800A_7BB0);
    sw(m, g[A0], 0, g[T6]);
    sw(m, g[A0], 4, g[T7]);
    sw(m, g[A0], 8, 0);
    sw(m, g[A0], 0xC, 0);
    sw(m, g[A0], 0x10, g[A2]);
    sw(m, g[A0], 0x14, g[A1]);
}

/// `func_80088110(heap, base, len)` (libultra's `alHeapInit`): the heap
/// record at `heap` becomes `{b, b, len, 0}` (`+0` base, `+4` cur, `+8`
/// len, `+0xC` count), `b` = `base` rounded up to 16 (`base + 16 - (base &
/// 15)` unless it is aligned). Stored base, len, count, then cur (re-read
/// from `+0`).
///
/// Leaves `v1 = 16`, `t6 = base & 15`, `v0 = 16 - t6`, `t7 = base + v0`,
/// `t8 = b`.
///
/// Domain: canonical `heap` with 16 bytes in RDRAM.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80088110(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[V1] = 0x10;
    g[T6] = g[A1] & 0xF;
    g[V0] = subu(g[V1], g[T6]);
    g[T7] = addu(g[A1], g[V0]);
    if g[V1] == g[V0] {
        sw(m, g[A0], 0, g[A1]);
    } else {
        sw(m, g[A0], 0, g[T7]);
    }
    g[T8] = lw(m, g[A0], 0);
    sw(m, g[A0], 8, g[A2]);
    sw(m, g[A0], 0xC, 0);
    sw(m, g[A0], 4, g[T8]);
}

/// `func_800883F0()`: returns at once (an empty libultra function; nothing
/// changes).
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_800883F0(_rdram: *mut u8, _ctx: *mut RecompContext) {}

/// `func_800883F8(o, t)` (**guess**: microseconds to samples at the rate
/// `[o + 0x44]`): `v0 = trunc(f32(f64(f32(t) * f32(rate)) / [0x800ADD80] +
/// 0.5)) & ~15` with `t` and the rate converted from words (round to
/// nearest), the constant a double (1e6 in the ROM), the product widened
/// exactly and the sum narrowed to nearest; so the samples rounded to the
/// nearest whole number and then down to a multiple of 16.
///
/// Leaves `t6` = the rate, `at = -16`, `f4`/`f5` = the constant, `f6`/`f7`
/// = 0.5, `f8` = the quotient, `f10` = the sum, `f16` = the conversion,
/// `f18` = the product as a double, `f0` = the narrowed sum, `t8 = v0`.
///
/// Domain: canonical `o`; any `t` and rate (the product of two converted
/// words is finite).
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_800883F8(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mem, ctx) = enter(rdram, ctx);
    let m = &mem;
    let g = &mut ctx.gpr;
    let f = &mut ctx.fpr;
    g[T6] = lw(m, g[A0], 0x44);
    f[4].set_u32l(g[A1] as u32);
    g[AT] = li(0x800B_0000);
    f[8].set_u32l(g[T6] as u32);
    f[6].set_fl(fpu::cvt_s_w(f[4].u32l(), fpu::NEAREST));
    f[4].u64 = ld(m, g[AT], -0x2280);
    g[AT] = li(0x3FE0_0000);
    f[6].set_u32h(g[AT] as u32);
    g[AT] = (-0x10i64) as u64;
    f[10].set_fl(fpu::cvt_s_w(f[8].u32l(), fpu::NEAREST));
    f[16].set_fl(f[6].fl() * f[10].fl());
    f[6].set_u32l(0);
    f[18].set_d(f64::from(f[16].fl()));
    f[8].set_d(f[18].d() / f[4].d());
    f[10].set_d(f[8].d() + f[6].d());
    f[0].set_fl(fpu::cvt_s_d(f[10].d(), fpu::NEAREST));
    f[16].set_u32l(fpu::trunc_w_s(f[0].fl()));
    g[V0] = s32(f[16].u32l());
    g[T8] = g[V0] & g[AT];
    g[V0] = g[T8];
}

/// `func_80088450(drvr, pv)` (by shape libaudio's `_freePVoice`): moves the
/// physical voice `pv` onto the synthesizer's lame list:
/// [`func_80088020`]`(pv)` (`alUnlink`), [`func_80088050`]`(pv, drvr +
/// 0x14)` (`alLink`).
///
/// Frame (`sp - 0x18`): `ra` at `+0x14` (restored sign-extended); `drvr`,
/// `pv` spilled to their home slots `+0x18`, `+0x1C` and re-read. Leaves the
/// callees' registers.
///
/// Domain: the callees'.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80088450(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x18i64) as u64);
    sw(m, g[SP], 0x14, g[RA]);
    sw(m, g[SP], 0x18, g[A0]);
    sw(m, g[SP], 0x1C, g[A1]);
    g[A0] = g[A1];
    call(imports::func_80088020, m, ctx);
    let g = &mut ctx.gpr;
    g[A1] = lw(m, g[SP], 0x18);
    g[A0] = lw(m, g[SP], 0x1C);
    g[A1] = addu(g[A1], 0x14);
    call(imports::func_80088050, m, ctx);
    let g = &mut ctx.gpr;
    g[RA] = lw(m, g[SP], 0x14);
    g[SP] = addu(g[SP], 0x18);
}

/// `func_80088488(drvr)` (by shape libaudio's `_collectPVoices`): while the
/// lame list `[drvr + 0x14]` has a first voice, it is unlinked
/// ([`func_80088020`]) and linked onto the free list at `drvr + 4`
/// ([`func_80088050`]).
///
/// Frame (`sp - 0x28`): `ra`, `s2`, `s1`, `s0` at `+0x24..+0x18`, restored
/// sign-extended (`s1 = drvr`, `s2 = drvr + 4`, `s0` the voice). Leaves
/// the callees' registers.
///
/// Domain: a finite lame list, the callees' domains.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80088488(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x28i64) as u64);
    sw(m, g[SP], 0x24, g[RA]);
    sw(m, g[SP], 0x20, g[S2]);
    sw(m, g[SP], 0x1C, g[S1]);
    sw(m, g[SP], 0x18, g[S0]);
    g[S0] = lw(m, g[A0], 0x14);
    g[S1] = g[A0];
    g[S2] = addu(g[A0], 4);
    if g[S0] == 0 {
        g[RA] = lw(m, g[SP], 0x24);
    } else {
        loop {
            let g = &mut ctx.gpr;
            g[A0] = g[S0];
            call(imports::func_80088020, m, ctx);
            let g = &mut ctx.gpr;
            g[A0] = g[S0];
            g[A1] = g[S2];
            call(imports::func_80088050, m, ctx);
            let g = &mut ctx.gpr;
            g[S0] = lw(m, g[S1], 0x14);
            if g[S0] == 0 {
                break;
            }
        }
        let g = &mut ctx.gpr;
        g[RA] = lw(m, g[SP], 0x24);
    }
    let g = &mut ctx.gpr;
    g[S0] = lw(m, g[SP], 0x18);
    g[S1] = lw(m, g[SP], 0x1C);
    g[S2] = lw(m, g[SP], 0x20);
    g[SP] = addu(g[SP], 0x28);
}

/// `func_800884E8(p)` (**guess**: return a parameter record to the audio
/// free list): with `G = [0x800A6990]`, `[p] = [G + 0x2C]`, then `[G +
/// 0x2C] = p` (the reverse of [`func_80088500`]).
///
/// Leaves `v0 = G`, `t6` = the old head.
///
/// Domain: `G` and `p` canonical with the words in RDRAM.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_800884E8(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[V0] = li(0x800A_0000);
    g[V0] = lw(m, g[V0], 0x6990);
    g[T6] = lw(m, g[V0], 0x2C);
    sw(m, g[A0], 0, g[T6]);
    sw(m, g[V0], 0x2C, g[A0]);
}

/// `func_80088500()` (**guess**: take a parameter record from the audio
/// free list): with `G = [0x800A6990]` and the head `p = [G + 0x2C]`,
/// returns `p` in `v0` and, if it is set, unlinks it (`[G + 0x2C] = [p]`,
/// `[p] = 0`); 0 for an empty list.
///
/// Leaves `a0 = p`, `t6` = its successor, `v1 = p`.
///
/// Domain: `G` (and a set `p`) canonical with the words in RDRAM.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80088500(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[V0] = li(0x800A_0000);
    g[V0] = lw(m, g[V0], 0x6990);
    g[V1] = 0;
    g[A0] = lw(m, g[V0], 0x2C);
    if g[A0] != 0 {
        g[T6] = lw(m, g[A0], 0);
        g[V1] = g[A0];
        sw(m, g[V0], 0x2C, g[T6]);
        sw(m, g[A0], 0, 0);
    }
    g[V0] = g[V1];
}

/// `func_80088530()`: returns at once (an empty libultra function).
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80088530(_rdram: *mut u8, _ctx: *mut RecompContext) {}

/// `func_80088B00(o, v)`: `[o + 0x3C] = s16(v)` (the low halfword,
/// sign-extended to a word); `v` is spilled to its home slot `sp + 4`.
///
/// Leaves `t6 = v << 16`, `t7 = s16(v)`.
///
/// Domain: canonical `o` and `sp` with the words in RDRAM.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80088B00(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[T6] = sll(g[A1], 16);
    g[T7] = sra(g[T6], 16);
    sw(m, g[SP], 4, g[A1]);
    sw(m, g[A0], 0x3C, g[T7]);
}

/// `func_80088B70` (by shape a static libaudio helper: flush the events of
/// one key, **guess**: a voice): compiled with IDO's interprocedural
/// register allocation (-O3), it takes its arguments in callee-saved
/// registers, the event queue `q = s2` and the key `s3`, and uses `s0`,
/// `s1`, `s4` without saving them (its caller, `func_80088BFC`, expects
/// that). With interrupts masked (`osSetIntMask(1)`, the old mask kept in
/// `s4` and restored at the end by a second call), for each event item
/// `n` of the list from `[q + 8]` (the allocation list), `next = [n]` read
/// first: if the word `[n + 0x10]` equals `s3` (as a whole register), the
/// next item's delta `[next + 8] += [n + 8]` (if `next` is nonzero),
/// [`func_80088020`]`(n)` (`alUnlink`) and [`func_80088050`]`(n, q)`
/// (`alLink` onto the free list at `q`).
///
/// Frame (`sp - 0x18`): `ra` at `+0x14`. Leaves `s0 = 0`, `s1 = 0` (as it
/// came for an empty list), `s4` the old mask, `t6` the last key word,
/// `t7`..`t9` from the
/// last delta, `a0`, `a1` and the callees' registers (the double's).
///
/// Domain: [`crate::imports::func_80090500`]'s (a double); a finite list
/// in RDRAM, the callees' domains.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80088B70(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x18i64) as u64);
    sw(m, g[SP], 0x14, g[RA]);
    g[A0] = 1;
    call(imports::func_80090500, m, ctx);
    let g = &mut ctx.gpr;
    g[S0] = lw(m, g[S2], 8);
    g[S4] = g[V0];
    loop {
        let g = &mut ctx.gpr;
        if g[S0] == 0 {
            break;
        }
        g[T6] = lw(m, g[S0], 0x10);
        g[S1] = lw(m, g[S0], 0);
        if g[S3] == g[T6] {
            if g[S1] != 0 {
                g[T7] = lw(m, g[S1], 8);
                g[T8] = lw(m, g[S0], 8);
                g[T9] = addu(g[T7], g[T8]);
                sw(m, g[S1], 8, g[T9]);
            }
            g[A0] = g[S0];
            call(imports::func_80088020, m, ctx);
            let g = &mut ctx.gpr;
            g[A0] = g[S0];
            g[A1] = g[S2];
            call(imports::func_80088050, m, ctx);
        }
        let g = &mut ctx.gpr;
        g[S0] = g[S1];
    }
    let g = &mut ctx.gpr;
    g[A0] = g[S4];
    call(imports::func_80090500, m, ctx);
    let g = &mut ctx.gpr;
    g[RA] = lw(m, g[SP], 0x14);
    g[SP] = addu(g[SP], 0x18);
}

/// `func_80088BEC()`: returns at once (an empty libultra function).
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80088BEC(_rdram: *mut u8, _ctx: *mut RecompContext) {}

/// `func_80088BF4()`: returns at once (an empty libultra function).
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80088BF4(_rdram: *mut u8, _ctx: *mut RecompContext) {}

/// `func_80089280()`: returns at once (an empty libultra function).
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80089280(_rdram: *mut u8, _ctx: *mut RecompContext) {}

/// `func_80089288()`: returns at once (an empty libultra function).
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80089288(_rdram: *mut u8, _ctx: *mut RecompContext) {}

/// `func_80089290(b, base, _, tbl)` (by shape libaudio's bank patching,
/// `alBnkfNew`'s helpers inlined: offsets in a bank file become pointers
/// once): nothing if the byte `[b + 3]` is set; otherwise it is set to 1,
/// and for each `i` below the halfword `h[b + 0xE]` (signed, re-read after
/// each): `s = [b + 0x10 + 4i] += base`; unless the byte `[s + 0xE]` is set,
/// it is set to 1 and `[s] += base`, `[s + 4] += base`, `[s + 8] += base`
/// (re-read); then with `w = [s + 8]`, unless the byte `[w + 9]` is set, it
/// is set to 1, `[w] += tbl`, and by the type byte `[w + 8]`: 0 gives
/// `[w + 0x10] += base` and `[w + 0xC] += base` if nonzero; 1 gives `[w +
/// 0xC] += base` if nonzero; any other type nothing more. All additions
/// 32-bit wrapping.
///
/// Leaves `t1 = t2 = 1`, `v0` = the count reached, `v1 = b + 4 v0`, `a2`, `t0`
/// and `t6`..`t9` from the last entry.
///
/// Domain: the bank, its sounds and waves in RDRAM.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80089290(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[T6] = lbu(m, g[A0], 3);
    if g[T6] == 0 {
        g[T7] = lh(m, g[A0], 0xE);
        g[T1] = 1;
        sb(m, g[A0], 3, g[T1]);
        g[V0] = 0;
        if (g[T7] as i64) > 0 {
            g[V1] = g[A0];
            g[T2] = 1;
            g[T8] = lw(m, g[V1], 0x10);
            loop {
                'b_80089360: {
                    g[T9] = addu(g[T8], g[A1]);
                    sw(m, g[V1], 0x10, g[T9]);
                    g[T6] = lbu(m, g[T9], 0xE);
                    g[A2] = g[T9];
                    if g[T6] != 0 {
                        g[T8] = lh(m, g[A0], 0xE);
                    } else {
                        g[T7] = lw(m, g[T9], 0);
                        sb(m, g[T9], 0xE, g[T1]);
                        g[T8] = addu(g[T7], g[A1]);
                        sw(m, g[T9], 0, g[T8]);
                        g[T9] = lw(m, g[T9], 4);
                        g[T7] = lw(m, g[A2], 8);
                        g[T6] = addu(g[T9], g[A1]);
                        g[T8] = addu(g[T7], g[A1]);
                        sw(m, g[A2], 4, g[T6]);
                        sw(m, g[A2], 8, g[T8]);
                        g[T9] = lbu(m, g[T8], 9);
                        g[T0] = g[T8];
                        if g[T9] != 0 {
                            g[T8] = lh(m, g[A0], 0xE);
                        } else {
                            g[T6] = lw(m, g[T8], 0);
                            g[A2] = lbu(m, g[T8], 8);
                            sb(m, g[T8], 9, g[T1]);
                            g[T7] = addu(g[T6], g[A3]);
                            sw(m, g[T8], 0, g[T7]);
                            if g[A2] != 0 {
                                if g[T2] != g[A2] {
                                    g[T8] = lh(m, g[A0], 0xE);
                                    break 'b_80089360;
                                }
                                g[A2] = lw(m, g[T0], 0xC);
                                g[T7] = addu(g[A2], g[A1]);
                                if g[A2] != 0 {
                                    sw(m, g[T0], 0xC, g[T7]);
                                }
                            } else {
                                g[T8] = lw(m, g[T8], 0x10);
                                g[A2] = lw(m, g[T0], 0xC);
                                g[T9] = addu(g[T8], g[A1]);
                                sw(m, g[T0], 0x10, g[T9]);
                                if g[A2] != 0 {
                                    g[T6] = addu(g[A2], g[A1]);
                                    sw(m, g[T0], 0xC, g[T6]);
                                }
                            }
                            g[T8] = lh(m, g[A0], 0xE);
                        }
                    }
                }
                g[V0] = addu(g[V0], 1);
                g[V1] = addu(g[V1], 4);
                g[AT] = slt(g[V0], g[T8]);
                if g[AT] == 0 {
                    break;
                }
                g[T8] = lw(m, g[V1], 0x10);
            }
        }
    }
}

/// `func_8008937C()`: returns at once (an empty libultra function).
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8008937C(_rdram: *mut u8, _ctx: *mut RecompContext) {}

/// `func_80089384(file, table)` (libultra's `alBnkfNew`): if the halfword
/// `[file]` is `0x4231` (`'B1'`), for each `i` below the halfword `h[file +
/// 2]` (signed, re-read after each) the bank offset `[file + 4 + 4i]` becomes
/// `+= file` (a pointer); for a nonzero bank whose byte `+2` (the patched
/// flag) is 0: the flag is set to 1, its percussion offset `[bank + 8]`,
/// if nonzero, becomes a pointer and is patched by [`func_80089290`]`(inst,
/// file, _, table)`, then each of its `h[bank]` (signed, re-read)
/// instrument offsets `[bank + 0xC + 4j]` becomes a pointer (`+= file`) and,
/// if nonzero, is patched the same way.
///
/// Frame (`sp - 0x30`): `ra`, `s4`..`s0` at `+0x2C..+0x18`, restored
/// sign-extended. Leaves `t3`, `t4`, `t5`, `t7`..`t9`, `at`, `a0`, `a1`,
/// `a3`, `v0` from the walk and the callee's registers.
///
/// QUIRK (as libultra's source): a zero bank offset becomes `file` itself,
/// which is then patched as a bank (its count's high byte is the "patched"
/// flag); a zero instrument offset likewise becomes `file`.
///
/// Domain: nonzero bank and instrument offsets leading into RDRAM, the
/// callee's domain.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80089384(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x30i64) as u64);
    sw(m, g[SP], 0x2C, g[RA]);
    sw(m, g[SP], 0x28, g[S4]);
    sw(m, g[SP], 0x24, g[S3]);
    sw(m, g[SP], 0x20, g[S2]);
    sw(m, g[SP], 0x1C, g[S1]);
    sw(m, g[SP], 0x18, g[S0]);
    g[T6] = lh(m, g[A0], 0);
    g[AT] = 0x4231;
    g[S0] = g[A0];
    g[S1] = g[A1];
    if g[T6] == g[AT] {
        g[T7] = lh(m, g[A0], 2);
        g[S3] = 0;
        g[S2] = g[A0];
        g[S4] = 1;
        if (g[T7] as i64) > 0 {
            g[T8] = lw(m, g[S2], 4);
            loop {
                let g = &mut ctx.gpr;
                'b_80089454: {
                    g[T9] = addu(g[T8], g[S0]);
                    sw(m, g[S2], 4, g[T9]);
                    if g[T9] != 0 {
                        g[T6] = lbu(m, g[T9], 2);
                        g[T5] = g[T9];
                        if g[T6] != 0 {
                            g[T8] = lh(m, g[S0], 2);
                            break 'b_80089454;
                        }
                        g[V0] = lw(m, g[T9], 8);
                        sb(m, g[T9], 2, g[S4]);
                        g[T4] = 0;
                        g[A0] = addu(g[V0], g[S0]);
                        if g[V0] != 0 {
                            sw(m, g[T9], 8, g[A0]);
                            g[A1] = g[S0];
                            g[A3] = g[S1];
                            call(imports::func_80089290, m, ctx);
                        }
                        let g = &mut ctx.gpr;
                        g[T8] = lh(m, g[T5], 0);
                        g[T3] = g[T5];
                        if (g[T8] as i64) <= 0 {
                            g[T8] = lh(m, g[S0], 2);
                            break 'b_80089454;
                        }
                        g[T9] = lw(m, g[T3], 0xC);
                        loop {
                            let g = &mut ctx.gpr;
                            g[A1] = g[S0];
                            g[A0] = addu(g[T9], g[S0]);
                            sw(m, g[T3], 0xC, g[A0]);
                            if g[A0] != 0 {
                                g[A3] = g[S1];
                                call(imports::func_80089290, m, ctx);
                            }
                            let g = &mut ctx.gpr;
                            g[T7] = lh(m, g[T5], 0);
                            g[T4] = addu(g[T4], 1);
                            g[T3] = addu(g[T3], 4);
                            g[AT] = slt(g[T4], g[T7]);
                            if g[AT] == 0 {
                                break;
                            }
                            g[T9] = lw(m, g[T3], 0xC);
                        }
                    }
                    let g = &mut ctx.gpr;
                    g[T8] = lh(m, g[S0], 2);
                }
                let g = &mut ctx.gpr;
                g[S3] = addu(g[S3], 1);
                g[S2] = addu(g[S2], 4);
                g[AT] = slt(g[S3], g[T8]);
                if g[AT] == 0 {
                    break;
                }
                g[T8] = lw(m, g[S2], 4);
            }
        }
    }
    let g = &mut ctx.gpr;
    g[RA] = lw(m, g[SP], 0x2C);
    g[S0] = lw(m, g[SP], 0x18);
    g[S1] = lw(m, g[SP], 0x1C);
    g[S2] = lw(m, g[SP], 0x20);
    g[S3] = lw(m, g[SP], 0x24);
    g[S4] = lw(m, g[SP], 0x28);
    g[SP] = addu(g[SP], 0x30);
}

/// `func_80089488(t, base)` (by shape a table's offsets made pointers):
/// for each `i` below the halfword `h[t + 2]` (signed, re-read after each),
/// the word `[t + 4 + 8i] += base` (32-bit wrapping).
///
/// Leaves `v0` = the count reached, `v1 = t + 8 v0`, `t7`..`t9` from the
/// last entry and the loop test.
///
/// Domain: the entries in RDRAM.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80089488(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[T6] = lh(m, g[A0], 2);
    g[V0] = 0;
    g[V1] = g[A0];
    if (g[T6] as i64) > 0 {
        g[T7] = lw(m, g[V1], 4);
        loop {
            g[V0] = addu(g[V0], 1);
            g[V1] = addu(g[V1], 8);
            g[T8] = addu(g[T7], g[A1]);
            sw(m, g[V1], -4, g[T8]);
            g[T9] = lh(m, g[A0], 2);
            g[AT] = slt(g[V0], g[T9]);
            if g[AT] == 0 {
                break;
            }
            g[T7] = lw(m, g[V1], 4);
        }
    }
}

/// `func_800894D0(p, snd)` (by shape libaudio's `alSndpAllocate`): the
/// first of the `[p + 0x44]` records of 48 bytes at `[p + 0x40]` (the index
/// kept as an s16) whose word `+0x1C` is 0 gets `+0x1C = snd`, the halfword
/// `+0x20 = 5`, `+0x28 = 0`, the bytes `+0x2E = 0x40`, `+0x2F = 0`, `+0x24 =
/// 1.0`, and the halfword `+0x2C = (v * 0x7FFF) / 0x7F` with `v` the byte
/// `[snd + 0xD]` (a signed division); `v0` = its index. `v0 = -1` if none is
/// free (or the count is not positive).
///
/// Leaves `a3 = 0x30`, `v1` the index, `a2` the count, `t6` its offset, `a0`
/// the record, `t7` its word, `at` the last test (`0x7F` and the division's
/// operands `t0`, `t1`, `t2` and `f4 = 1.0` on a hit; `t3` on a miss).
///
/// Domain: the records and `snd`'s byte in RDRAM.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_800894D0(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    let f = &mut ctx.fpr;
    g[A2] = lw(m, g[A0], 0x44);
    g[V0] = lw(m, g[A0], 0x40);
    g[V1] = 0;
    g[A3] = 0x30;
    if (g[A2] as i64) > 0 {
        loop {
            let (lo, _) = multu(g[V1], g[A3]);
            g[T6] = lo;
            g[A0] = addu(g[V0], g[T6]);
            g[T7] = lw(m, g[A0], 0x1C);
            g[AT] = li(0x3F80_0000);
            if g[T7] == 0 {
                f[4].set_u32l(g[AT] as u32);
                g[T8] = 5;
                g[T9] = 0x40;
                sw(m, g[A0], 0x1C, g[A1]);
                sh(m, g[A0], 0x20, g[T8]);
                sw(m, g[A0], 0x28, 0);
                sb(m, g[A0], 0x2E, g[T9]);
                sb(m, g[A0], 0x2F, 0);
                sw(m, g[A0], 0x24, u64::from(f[4].u32l()));
                g[T0] = lbu(m, g[A1], 0xD);
                g[AT] = 0x7F;
                g[V0] = g[V1];
                g[T1] = sll(g[T0], 15);
                g[T1] = subu(g[T1], g[T0]);
                let (lo, _) = div(g[T1], g[AT]);
                g[T2] = lo;
                sh(m, g[A0], 0x2C, g[T2]);
                return;
            }
            g[V1] = addu(g[V1], 1);
            g[T3] = sll(g[V1], 16);
            g[V1] = sra(g[T3], 16);
            g[AT] = slt(g[V1], g[A2]);
            if g[AT] == 0 {
                break;
            }
        }
    }
    g[V0] = u64::MAX;
}

/// `func_80089570(p)`: the word `+0x28` of the current record, `[p + 0x40]
/// + 48 [p + 0x3C]` (32-bit wrapping), in `v0`.
///
/// Leaves `t6` the index, `v1` the records, `t7 = 48 t6`, `t8` the record.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80089570(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mem, ctx) = enter(rdram, ctx);
    let m = &mem;
    let g = &mut ctx.gpr;
    g[T6] = lw(m, g[A0], 0x3C);
    g[V1] = lw(m, g[A0], 0x40);
    g[T7] = sll(g[T6], 2);
    g[T7] = subu(g[T7], g[T6]);
    g[T7] = sll(g[T7], 4);
    g[T8] = addu(g[T7], g[V1]);
    g[V0] = lw(m, g[T8], 0x28);
}

/// `func_80089590(p, k)` (by shape libaudio's `alSndpDeallocate`): with
/// `r` = record `k` (the low halfword of `a1`, signed) at `[p + 0x40] + 48k`:
/// if its word `+0x28` is 0, `+0x1C = 0`, and if `k` is the current index
/// `[p + 0x3C]` (compared as whole registers), that becomes -1.
///
/// `a1` is spilled to its home slot `sp + 4`. Leaves `t6 = a1 << 16`, `t7 =
/// k`, `v0` the records, `v1 = 48k`, `t8`, `t0` the record, `t9` its word,
/// and on a free `t1` the index, `t2 = -1`.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80089590(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[T6] = sll(g[A1], 16);
    g[T7] = sra(g[T6], 16);
    sw(m, g[SP], 4, g[A1]);
    g[V0] = lw(m, g[A0], 0x40);
    g[V1] = sll(g[T7], 2);
    g[V1] = subu(g[V1], g[T7]);
    g[V1] = sll(g[V1], 4);
    g[T8] = addu(g[V1], g[V0]);
    g[T9] = lw(m, g[T8], 0x28);
    g[T0] = addu(g[V0], g[V1]);
    if g[T9] == 0 {
        sw(m, g[T0], 0x1C, 0);
        g[T1] = lw(m, g[A0], 0x3C);
        g[T2] = u64::MAX;
        if g[T7] == g[T1] {
            sw(m, g[A0], 0x3C, g[T2]);
        }
    }
}

/// `func_800895E0(p, k, v)`: the halfword `+0x20` of record `k` (the low
/// halfword of `a1`, signed; `[p + 0x40] + 48k`) = `v & 0xFF`.
///
/// `a1`, `a2` are spilled to their home slots `sp + 4`, `sp + 8`. Leaves
/// `t6`, `t7 = k`, `v0` the records, `t9 = 48k`, `t8 = v & 0xFF`, `t0` the
/// record.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_800895E0(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[T6] = sll(g[A1], 16);
    g[T7] = sra(g[T6], 16);
    sw(m, g[SP], 4, g[A1]);
    sw(m, g[SP], 8, g[A2]);
    g[V0] = lw(m, g[A0], 0x40);
    g[T9] = sll(g[T7], 2);
    g[T9] = subu(g[T9], g[T7]);
    g[T9] = sll(g[T9], 4);
    g[T8] = g[A2] & 0xFF;
    g[T0] = addu(g[V0], g[T9]);
    sh(m, g[T0], 0x20, g[T8]);
}

/// `func_800899E0(pattern, data)` (by shape libultra's
/// `__osContGetInitData`): for each `i` below the byte `[0x80149CB1]`
/// (`__osMaxControllers`, re-read after each), the 8-byte request record
/// `[0x80149C70 + 8i]` (`__osContPifRam`) is copied to the frame (`lwl`/`lwr`
/// pairs) and `data[i]` (4 bytes at `data + 4i`) gets `errno = (rxsize &
/// 0xC0) >> 4` at `+3` (rxsize the record's byte 2); if the stored errno
/// (re-read) is 0, also the halfword `+0 = (byte 5 << 8) | byte 4` (type)
/// and the byte `+2` = byte 6 (status), and bit `i` of the pattern byte is
/// set (`1 << (i & 31)` truncated to a byte). Finally `[pattern]` = the
/// pattern byte.
///
/// Frame (`sp - 0x18`): the pattern byte at `+7`, `i` at `+8`, the record
/// at `+0xC..+0x13`, the record pointer at `+0x14`. Leaves `a1 = data + 4n`,
/// `t3` the pattern, `at` the last loop test (and the copy's second word
/// before), `t1`, `t2`, `t4`, `t5` from the last record (or its errno), and
/// the loop's `t0`, `t6`..`t9`; for a zero count `t6 = 0x80149C70`, `t7 =
/// 0`.
///
/// Domain: canonical `pattern`, `data` and `sp` in RDRAM.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_800899E0(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[T7] = li(0x8015_0000);
    g[T7] = lbu(m, g[T7], -0x634F);
    g[SP] = addu(g[SP], (-0x18i64) as u64);
    g[T6] = li(0x8014_9C70);
    sb(m, g[SP], 7, 0);
    sw(m, g[SP], 0x14, g[T6]);
    sw(m, g[SP], 8, 0);
    if (g[T7] as i64) > 0 {
        loop {
            g[T9] = lw(m, g[SP], 0x14);
            g[T8] = addu(g[SP], 0xC);
            g[AT] = lwl(m, g[AT], g[T9], 0);
            g[AT] = lwr(m, g[AT], g[T9], 3);
            sw(m, g[T8], 0, g[AT]);
            g[T1] = lwl(m, g[T1], g[T9], 4);
            g[T1] = lwr(m, g[T1], g[T9], 7);
            sw(m, g[T8], 4, g[T1]);
            g[T2] = lbu(m, g[SP], 0xE);
            g[T3] = g[T2] & 0xC0;
            g[T4] = sra(g[T3], 4);
            sb(m, g[A1], 3, g[T4]);
            g[T5] = lbu(m, g[A1], 3);
            if g[T5] == 0 {
                g[T6] = lbu(m, g[SP], 0x11);
                g[T0] = lbu(m, g[SP], 0x10);
                g[T3] = 1;
                g[T7] = sll(g[T6], 8);
                g[T8] = g[T7] | g[T0];
                sh(m, g[A1], 0, g[T8]);
                g[T9] = lbu(m, g[SP], 0x12);
                sb(m, g[A1], 2, g[T9]);
                g[T2] = lw(m, g[SP], 8);
                g[T1] = lbu(m, g[SP], 7);
                g[T4] = sllv(g[T3], g[T2]);
                g[T5] = g[T1] | g[T4];
                sb(m, g[SP], 7, g[T5]);
            }
            g[T6] = lw(m, g[SP], 8);
            g[T9] = li(0x8015_0000);
            g[T9] = lbu(m, g[T9], -0x634F);
            g[T0] = lw(m, g[SP], 0x14);
            g[T7] = addu(g[T6], 1);
            g[AT] = slt(g[T7], g[T9]);
            g[T8] = addu(g[T0], 8);
            sw(m, g[SP], 0x14, g[T8]);
            sw(m, g[SP], 8, g[T7]);
            g[A1] = addu(g[A1], 4);
            if g[AT] == 0 {
                break;
            }
        }
    }
    g[T3] = lbu(m, g[SP], 7);
    g[SP] = addu(g[SP], 0x18);
    sb(m, g[A0], 0, g[T3]);
}

/// `func_80089AB0(cmd)` (by shape libultra's `__osPackRequestData`): clears
/// the 15 words of `__osContPifRam` at `0x80149C70` (the index kept in the
/// frame), sets its status word `[0x80149CAC] = 1` (`CONT_CMD_EXE`), builds
/// the request record `FF 01 03 cmd FF FF FF FF` in the frame, copies it
/// (`swl`/`swr` pairs) to `0x80149C70 + 8i` for each `i` below the byte
/// `[0x80149CB1]` (`__osMaxControllers`, re-read after each), and ends with
/// the byte `0xFE` (`CONT_CMD_END`) after the last.
///
/// QUIRK: with a count above 7 the records run over the status word and
/// the count byte itself (`+0x41`, the next record's `txsize = 1`), which
/// ends the loop.
///
/// Frame (`sp - 0x10`): the index at `+0`, the record at `+4..+0xB`, the
/// pointer at `+0xC`. Leaves `a0 = cmd & 0xFF`, `t9 = 0xFE`, `t2` the end
/// pointer, `at` the last test, the record bytes' constants in `t0`..`t8`
/// (for a zero count), or the loop's `t0`, `t1`, `t3`..`t8`.
///
/// Domain: canonical `sp` in RDRAM.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80089AB0(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x10i64) as u64);
    g[A0] &= 0xFF;
    sw(m, g[SP], 0, 0);
    loop {
        g[T6] = lw(m, g[SP], 0);
        g[T8] = lw(m, g[SP], 0);
        g[AT] = li(0x8015_0000);
        g[T7] = sll(g[T6], 2);
        g[AT] = addu(g[AT], g[T7]);
        sw(m, g[AT], -0x6390, 0);
        g[T9] = addu(g[T8], 1);
        g[AT] = slt(g[T9], 0xF);
        sw(m, g[SP], 0, g[T9]);
        if g[AT] == 0 {
            break;
        }
    }
    g[T9] = li(0x8015_0000);
    g[T9] = lbu(m, g[T9], -0x634F);
    g[T1] = li(0x8015_0000);
    g[T0] = 1;
    g[AT] = li(0x8015_0000);
    g[T1] = addu(g[T1], (-0x6390i64) as u64);
    g[T2] = 0xFF;
    g[T3] = 1;
    g[T4] = 3;
    g[T5] = 0xFF;
    g[T6] = 0xFF;
    g[T7] = 0xFF;
    g[T8] = 0xFF;
    sw(m, g[AT], -0x6354, g[T0]);
    sw(m, g[SP], 0xC, g[T1]);
    sb(m, g[SP], 4, g[T2]);
    sb(m, g[SP], 5, g[T3]);
    sb(m, g[SP], 6, g[T4]);
    sb(m, g[SP], 7, g[A0]);
    sb(m, g[SP], 8, g[T5]);
    sb(m, g[SP], 9, g[T6]);
    sb(m, g[SP], 0xA, g[T7]);
    sb(m, g[SP], 0xB, g[T8]);
    sw(m, g[SP], 0, 0);
    if (g[T9] as i64) > 0 {
        loop {
            g[T1] = addu(g[SP], 4);
            g[AT] = lw(m, g[T1], 0);
            g[T0] = lw(m, g[SP], 0xC);
            g[T8] = li(0x8015_0000);
            swl(m, g[T0], 0, g[AT]);
            swr(m, g[T0], 3, g[AT]);
            g[T3] = lw(m, g[T1], 4);
            swl(m, g[T0], 4, g[T3]);
            swr(m, g[T0], 7, g[T3]);
            g[T6] = lw(m, g[SP], 0);
            g[T8] = lbu(m, g[T8], -0x634F);
            g[T4] = lw(m, g[SP], 0xC);
            g[T7] = addu(g[T6], 1);
            g[AT] = slt(g[T7], g[T8]);
            g[T5] = addu(g[T4], 8);
            sw(m, g[SP], 0, g[T7]);
            sw(m, g[SP], 0xC, g[T5]);
            if g[AT] == 0 {
                break;
            }
        }
    }
    g[T2] = lw(m, g[SP], 0xC);
    g[T9] = 0xFE;
    g[SP] = addu(g[SP], 0x10);
    sb(m, g[T2], 0, g[T9]);
}

/// `func_80089CC0()` (by shape libultra's `__osPackReadData`): clears the
/// 15 words of `__osContPifRam` at `0x80149C70` (a pointer loop), sets its
/// status word `[0x80149CAC] = 1`, builds the read record `FF 01 04 01`,
/// `FFFF`, `FF FF` in the frame, copies it (`swl`/`swr` pairs) to
/// `0x80149C70 + 8i` for each `i` below the byte `[0x80149CB1]` (re-read
/// after each), and ends with the byte `0xFE` after the last.
///
/// QUIRK: as [`func_80089AB0`], a count above 7 runs over the status word
/// and the count byte (`+0x41` becomes 1, which ends the loop).
///
/// Frame (`sp - 0x18`): the record at `+0xC..+0x13`. Leaves `a0 =
/// 0x80149CB1`, `v0` the end pointer, `v1` the count copied, `t8 = 0xFE`,
/// `t0`..`t4` the record's constants and the count, and `a1 = sp + 0xC`,
/// `at`, `t6`, `t7` from the loop (or `a1 = 0x80149C70`, `at = 0`, `t6 =
/// 1`, `t7 = 0xFF` for a zero count).
///
/// Domain: canonical `sp` in RDRAM.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80089CC0(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[A1] = li(0x8014_9C70);
    g[A0] = li(0x8015_0000);
    g[V1] = li(0x8015_0000);
    g[SP] = addu(g[SP], (-0x18i64) as u64);
    g[V0] = g[A1];
    g[V1] = addu(g[V1], (-0x6354i64) as u64);
    g[A0] = addu(g[A0], (-0x6390i64) as u64);
    loop {
        g[A0] = addu(g[A0], 4);
        g[AT] = sltu(g[A0], g[V1]);
        sw(m, g[A0], -4, 0);
        if g[AT] == 0 {
            break;
        }
    }
    g[A0] = li(0x8014_9CB1);
    g[T4] = lbu(m, g[A0], 0);
    g[T6] = 1;
    g[T7] = 0xFF;
    g[T8] = 1;
    g[T9] = 4;
    g[T0] = 1;
    g[T1] = 0xFFFF;
    g[T2] = u64::MAX;
    g[T3] = u64::MAX;
    sw(m, g[A1], 0x3C, g[T6]);
    sb(m, g[SP], 0xC, g[T7]);
    sb(m, g[SP], 0xD, g[T8]);
    sb(m, g[SP], 0xE, g[T9]);
    sb(m, g[SP], 0xF, g[T0]);
    sh(m, g[SP], 0x10, g[T1]);
    sb(m, g[SP], 0x12, g[T2]);
    sb(m, g[SP], 0x13, g[T3]);
    g[V1] = 0;
    if (g[T4] as i64) > 0 {
        g[A1] = addu(g[SP], 0xC);
        g[AT] = lw(m, g[A1], 0);
        loop {
            g[V1] = addu(g[V1], 1);
            g[V0] = addu(g[V0], 8);
            swl(m, g[V0], -8, g[AT]);
            swr(m, g[V0], -5, g[AT]);
            g[T6] = lw(m, g[A1], 4);
            swl(m, g[V0], -4, g[T6]);
            swr(m, g[V0], -1, g[T6]);
            g[T7] = lbu(m, g[A0], 0);
            g[AT] = slt(g[V1], g[T7]);
            if g[AT] == 0 {
                break;
            }
            g[AT] = lw(m, g[A1], 0);
        }
    }
    g[T8] = 0xFE;
    sb(m, g[V0], 0, g[T8]);
    g[SP] = addu(g[SP], 0x18);
}

/// `func_8008A2F0(mode)` (by shape libultra's `osViSetMode`): with
/// interrupts disabled ([`func_8008CA80`] (`__osDisableInt`) ... [`func_8008CAA0`]
/// (`__osRestoreInt`) with the saved mask), `__osViNext`
/// (`[0x800A7F54]`, re-read for each store) gets `modep` (`+8`) `= mode`,
/// the state halfword (`+0`) `= 1` (`VI_STATE_MODE_UPDATED`) and the control
/// word `+0xC = [mode + 4]` (`comRegs.ctrl`, through the re-read `modep`).
///
/// Frame (`sp - 0x28`): `ra`, `s0` at `+0x1C`, `+0x18` (`s0` the mask);
/// `mode` spilled to its home slot `+0x28`. Leaves `t6`..`t9`, `t0`..`t2`
/// and the callees' registers.
///
/// Domain: `__osViNext` and the mode in RDRAM.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8008A2F0(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x28i64) as u64);
    sw(m, g[SP], 0x1C, g[RA]);
    sw(m, g[SP], 0x28, g[A0]);
    sw(m, g[SP], 0x18, g[S0]);
    call(imports::func_8008CA80, m, ctx);
    let g = &mut ctx.gpr;
    g[T7] = li(0x800A_0000);
    g[T7] = lw(m, g[T7], 0x7F54);
    g[T6] = lw(m, g[SP], 0x28);
    g[T9] = li(0x800A_0000);
    g[T8] = 1;
    sw(m, g[T7], 8, g[T6]);
    g[T9] = lw(m, g[T9], 0x7F54);
    g[T0] = li(0x800A_0000);
    g[S0] = g[V0];
    sh(m, g[T9], 0, g[T8]);
    g[T0] = lw(m, g[T0], 0x7F54);
    g[A0] = g[S0];
    g[T1] = lw(m, g[T0], 8);
    g[T2] = lw(m, g[T1], 4);
    sw(m, g[T0], 0xC, g[T2]);
    call(imports::func_8008CAA0, m, ctx);
    let g = &mut ctx.gpr;
    g[RA] = lw(m, g[SP], 0x1C);
    g[S0] = lw(m, g[SP], 0x18);
    g[SP] = addu(g[SP], 0x28);
}

/// `func_8008A360(fb)` (by shape libultra's `osViSwapBuffer`): with
/// interrupts disabled ([`func_8008CA80`] (`__osDisableInt`) ... [`func_8008CAA0`]
/// (`__osRestoreInt`) with the saved mask), `__osViNext->framep`
/// (`[[0x800A7F54] + 4]`) `= fb` and its state halfword `|= 0x10`
/// (`VI_STATE_BUFFER_UPDATED`).
///
/// Frame (`sp - 0x20`): `ra` at `+0x14`, the mask at `+0x1C`; `fb` spilled
/// to its home slot `+0x20`. Leaves `t6`..`t9`, `t0` and the callees'
/// registers.
///
/// Domain: `__osViNext` in RDRAM.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8008A360(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x20i64) as u64);
    sw(m, g[SP], 0x14, g[RA]);
    sw(m, g[SP], 0x20, g[A0]);
    call(imports::func_8008CA80, m, ctx);
    let g = &mut ctx.gpr;
    g[T7] = li(0x800A_0000);
    g[T7] = lw(m, g[T7], 0x7F54);
    g[T6] = lw(m, g[SP], 0x20);
    sw(m, g[SP], 0x1C, g[V0]);
    g[T8] = li(0x800A_0000);
    sw(m, g[T7], 4, g[T6]);
    g[T8] = lw(m, g[T8], 0x7F54);
    g[T9] = lhu(m, g[T8], 0);
    g[T0] = g[T9] | 0x10;
    sh(m, g[T8], 0, g[T0]);
    g[A0] = lw(m, g[SP], 0x1C);
    call(imports::func_8008CAA0, m, ctx);
    let g = &mut ctx.gpr;
    g[RA] = lw(m, g[SP], 0x14);
    g[SP] = addu(g[SP], 0x20);
}

/// `func_8008A3B0(active)` (by shape libultra's `osViBlack`): with
/// interrupts disabled ([`func_8008CA80`] (`__osDisableInt`) ... [`func_8008CAA0`]
/// (`__osRestoreInt`) with the saved mask), `__osViNext`'s state
/// halfword gets bit `0x20` (`VI_STATE_BLACK`) set if the low byte of
/// `active` (from its home slot) is nonzero, else cleared.
///
/// Frame (`sp - 0x28`): `ra`, `s0` at `+0x1C`, `+0x18`; `active` spilled to
/// `+0x28`. Leaves `t6` and the path's `t7`..`t9` or `t0`..`t2`, `at`.
///
/// Domain: `__osViNext` in RDRAM.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8008A3B0(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x28i64) as u64);
    sw(m, g[SP], 0x1C, g[RA]);
    sw(m, g[SP], 0x28, g[A0]);
    sw(m, g[SP], 0x18, g[S0]);
    call(imports::func_8008CA80, m, ctx);
    let g = &mut ctx.gpr;
    g[T6] = lbu(m, g[SP], 0x2B);
    g[S0] = g[V0];
    if g[T6] == 0 {
        g[T0] = li(0x800A_0000);
        g[T0] = lw(m, g[T0], 0x7F54);
        g[AT] = (-0x21i64) as u64;
        g[T1] = lhu(m, g[T0], 0);
        g[T2] = g[T1] & g[AT];
        sh(m, g[T0], 0, g[T2]);
    } else {
        g[T7] = li(0x800A_0000);
        g[T7] = lw(m, g[T7], 0x7F54);
        g[T8] = lhu(m, g[T7], 0);
        g[T9] = g[T8] | 0x20;
        sh(m, g[T7], 0, g[T9]);
    }
    g[A0] = g[S0];
    call(imports::func_8008CAA0, m, ctx);
    let g = &mut ctx.gpr;
    g[RA] = lw(m, g[SP], 0x1C);
    g[S0] = lw(m, g[SP], 0x18);
    g[SP] = addu(g[SP], 0x28);
}

/// `func_8008A5F8(pfs, inode, page, bank, final)` (by shape libultra's
/// `__osPfsReleasePages`; `final` the stack argument `sp + 0x10`): walks a
/// Controller Pak inode chain from the unit `next = (bank << 8) + page`
/// (low bytes of the arguments, a halfword in the frame): `prev = next`,
/// `next` = the halfword `inode[next & 0xFF]` (at `inode + 2 * page`), and
/// `inode[prev & 0xFF] = 3` (`PFS_PAGE_NOT_USED`), again while `next`
/// (unsigned) is not below the word `[pfs + 0x60]` (`inode_start_page`,
/// signed) and its high byte equals `bank`. Then the halfword `[final] =
/// next`; returns `v0 = 0`.
///
/// Frame (`sp - 0x10`): `prev` at `+8`, `next` at `+0xC`; `page` and `bank`
/// spilled to their home slots `+0x18`, `+0x1C`. Leaves `a3 = 3`, `a2 = sp
/// + 0xC`, `v1 = sp + 8`, `at = next`, `t7 = final`, and `t0`..`t5`, `t9`
/// from the last step (`t6 = page`, `t8 = bank << 8`).
///
/// Domain: canonical pointers in RDRAM, `inode` away from the frame; the
/// walk ends.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8008A5F8(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x10i64) as u64);
    g[V0] = g[A3] & 0xFF;
    g[T6] = g[A2] & 0xFF;
    g[T8] = sll(g[V0], 8);
    sw(m, g[SP], 0x18, g[A2]);
    sw(m, g[SP], 0x1C, g[A3]);
    g[T9] = addu(g[T8], g[T6]);
    sh(m, g[SP], 0xC, g[T9]);
    g[A3] = 3;
    g[A2] = addu(g[SP], 0xC);
    g[V1] = addu(g[SP], 8);
    g[AT] = lhu(m, g[A2], 0);
    loop {
        sh(m, g[V1], 0, g[AT]);
        g[T3] = lbu(m, g[SP], 0xD);
        g[T4] = sll(g[T3], 1);
        g[T5] = addu(g[A1], g[T4]);
        g[AT] = lhu(m, g[T5], 0);
        sh(m, g[A2], 0, g[AT]);
        g[T9] = lbu(m, g[SP], 9);
        g[T1] = sll(g[T9], 1);
        g[T0] = addu(g[A1], g[T1]);
        sh(m, g[T0], 0, g[A3]);
        g[T3] = lw(m, g[A0], 0x60);
        g[T2] = lhu(m, g[SP], 0xC);
        g[T4] = lbu(m, g[SP], 0xC);
        g[AT] = slt(g[T2], g[T3]);
        if g[AT] != 0 || g[V0] != g[T4] {
            break;
        }
        g[AT] = lhu(m, g[A2], 0);
    }
    g[T7] = lw(m, g[SP], 0x20);
    g[AT] = lhu(m, g[A2], 0);
    g[SP] = addu(g[SP], 0x10);
    g[V0] = 0;
    sh(m, g[T7], 0, g[AT]);
}

/// `func_8008A8C0(x)` = `sinf`: for `xpt = (bits(x) >> 22) & 0x1FF`:
/// - `xpt < 230` (tiny): `x` itself.
/// - `xpt < 255`: `dx + (dx * xsq) * poly(xsq)` in double, `xsq = dx * dx`.
/// - `xpt < 310`: reduce by `n = round(dx * rpi)` (away from zero: `dn +/-
///   0.5`, truncated), `dx -= n * pihi`, `dx -= n * pilo`, the same
///   polynomial, negated if `n` is odd.
/// - otherwise: the word at `0x800AE110` (a quiet NaN) for NaN, else the
///   word at `0x800ADE60` (zero).
///
/// The polynomial is `((P4 xsq + P3) xsq + P2) xsq + P1` with `P1..P4` the
/// doubles at `0x800ADE28..0x800ADE40`; `rpi`, `pihi`, `pilo` at
/// `0x800ADE48..0x800ADE58`. `x` goes through its stack slot `[sp]` (the
/// word read back into `v0` and `f4`). The result's float is rounded to
/// nearest (`cvt.s.d`).
///
/// Domain: any `x`; NaN takes the branch without arithmetic. Leaves `v0` =
/// the bits (or `n`), `v1 = xpt` (or the table), `t6`, `t9` = `n & 1`,
/// `at`, and the double temporaries in `f2`..`f18` as the C leaves them.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8008A8C0(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    sw(m, g[SP], 0, u64::from(ctx.fpr[12].u32l()));
    g[V0] = lw(m, g[SP], 0);
    ctx.fpr[4].set_u32l(lw(m, g[SP], 0) as u32);
    g[V1] = sra(g[V0], 22);
    g[T6] = g[V1] & 0x1FF;
    g[AT] = slt(g[T6], 0xFF);
    g[V1] = g[T6];
    if g[AT] != 0 {
        g[AT] = slt(g[T6], 0xE6);
        ctx.fpr[2].set_d(f64::from(ctx.fpr[4].fl()));
        if g[AT] != 0 {
            // Tiny: x itself.
            ctx.fpr[0].set_u32l(lw(m, g[SP], 0) as u32);
            return;
        }
        let f = &mut ctx.fpr;
        f[12].set_d(f[2].d() * f[2].d()); // xsq
        g[V1] = li(0x800A_DE20);
        f[6].u64 = ld(m, g[V1], 0x20);
        f[10].u64 = ld(m, g[V1], 0x18);
        f[4].u64 = ld(m, g[V1], 0x10);
        f[8].set_d(f[6].d() * f[12].d());
        f[16].set_d(f[8].d() + f[10].d());
        f[10].u64 = ld(m, g[V1], 8);
        f[18].set_d(f[16].d() * f[12].d());
        f[6].set_d(f[18].d() + f[4].d());
        f[8].set_d(f[6].d() * f[12].d());
        f[14].set_d(f[10].d() + f[8].d()); // poly
        f[16].set_d(f[2].d() * f[12].d());
        f[18].set_d(f[16].d() * f[14].d());
        f[4].set_d(f[18].d() + f[2].d());
        f[0].set_fl(fpu::cvt_s_d(f[4].d(), fpu::NEAREST));
        return;
    }
    g[AT] = slt(g[V1], 0x136);
    ctx.fpr[4].set_u32l(lw(m, g[SP], 0) as u32);
    if g[AT] == 0 {
        // NaN or huge: a constant. (`c.eq.s x, x` isn't NaN-checked.)
        let nan = ctx.fpr[4].fl() != ctx.fpr[4].fl();
        g[AT] = li(0x800B_0000);
        let at = if nan { -0x1EF0 } else { -0x21A0 };
        ctx.fpr[0].set_u32l(lw(m, g[AT], at) as u32);
        return;
    }
    // Reduce by n = round(x / pi).
    let f = &mut ctx.fpr;
    f[6].set_u32l(lw(m, g[SP], 0) as u32);
    g[AT] = li(0x800B_0000);
    f[10].u64 = ld(m, g[AT], -0x21B8); // rpi
    f[2].set_d(f64::from(f[6].fl())); // dx
    f[8].set_u32h(0); // f9
    f[0].set_d(f[2].d() * f[10].d()); // dn
    f[8].set_u32l(0);
    g[AT] = li(0x3FE0_0000); // 0.5, high word
    if f[8].d() <= f[0].d() {
        f[16].set_u32h(g[AT] as u32); // f17
        f[16].set_u32l(0);
        f[18].set_d(f[0].d() + f[16].d());
        f[4].set_u32l(fpu::trunc_w_d(f[18].d()));
        g[V0] = s32(f[4].u32l());
    } else {
        f[6].set_u32h(g[AT] as u32); // f7
        f[6].set_u32l(0);
        f[10].set_d(f[0].d() - f[6].d());
        f[8].set_u32l(fpu::trunc_w_d(f[10].d()));
        g[V0] = s32(f[8].u32l());
    }
    f[16].set_u32l(g[V0] as u32);
    g[AT] = li(0x800B_0000);
    f[18].u64 = ld(m, g[AT], -0x21B0); // pihi
    f[0].set_d(f64::from(f[16].u32l() as i32)); // dn = n
    f[6].u64 = ld(m, g[AT], -0x21A8); // pilo
    g[V1] = li(0x800A_DE20);
    f[4].set_d(f[0].d() * f[18].d());
    f[8].u64 = ld(m, g[V1], 0x20);
    f[18].u64 = ld(m, g[V1], 0x18);
    g[T9] = g[V0] & 1;
    f[10].set_d(f[0].d() * f[6].d());
    f[2].set_d(f[2].d() - f[4].d());
    f[2].set_d(f[2].d() - f[10].d());
    f[10].u64 = ld(m, g[V1], 0x10);
    f[12].set_d(f[2].d() * f[2].d()); // xsq
    f[16].set_d(f[8].d() * f[12].d());
    f[4].set_d(f[16].d() + f[18].d());
    f[18].u64 = ld(m, g[V1], 8);
    f[6].set_d(f[4].d() * f[12].d());
    f[8].set_d(f[6].d() + f[10].d());
    f[16].set_d(f[8].d() * f[12].d());
    f[14].set_d(f[18].d() + f[16].d()); // poly
    if g[T9] != 0 {
        f[8].set_d(f[2].d() * f[12].d());
        f[18].set_d(f[8].d() * f[14].d());
        f[16].set_d(f[18].d() + f[2].d());
        f[0].set_fl(fpu::cvt_s_d(f[16].d(), fpu::NEAREST));
        f[0].set_fl(-f[0].fl());
    } else {
        f[4].set_d(f[2].d() * f[12].d());
        f[6].set_d(f[4].d() * f[14].d());
        f[10].set_d(f[6].d() + f[2].d());
        f[0].set_fl(fpu::cvt_s_d(f[10].d(), fpu::NEAREST));
    }
}

/// `func_8008A750(x)` = `cosf`: for `xpt = (bits(x) >> 22) & 0x1FF < 310`:
/// `dx = |x|` (as `0 < x ? x : -x`, so -0.0 for 0), `dn = dx * rpi + 0.5`,
/// `n = round(dn)` (`dn +/- 0.5`, truncated), `dx -= (n - 0.5) * pihi`, `dx
/// -= (n - 0.5) * pilo`, then `dx + (dx * xsq) * poly(xsq)` like
/// [`func_8008A8C0`], negated if `n` is odd. Otherwise the word at
/// `0x800AE110` (a quiet NaN) for NaN, else the word at `0x800ADE10`
/// (zero).
///
/// Its own copy of the constants: `P1..P4` at `0x800ADDD8..0x800ADDF0`,
/// `rpi`, `pihi`, `pilo` at `0x800ADDF8..0x800ADE08`. Domain: any `x`.
/// Leaves `v0` = the bits (or `n`), `t6`/`t7` = `xpt`'s steps, `t0` = `n &
/// 1`, `at`, `v1` = the table, and the double temporaries in `f2`..`f18`.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8008A750(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    sw(m, g[SP], 0, u64::from(ctx.fpr[12].u32l()));
    g[V0] = lw(m, g[SP], 0);
    ctx.fpr[6].set_u32l(lw(m, g[SP], 0) as u32);
    ctx.fpr[10].set_u32l(lw(m, g[SP], 0) as u32);
    g[T6] = sra(g[V0], 22);
    g[T7] = g[T6] & 0x1FF;
    g[AT] = slt(g[T7], 0x136);
    if g[AT] == 0 {
        // NaN or huge: a constant. (`c.eq.s x, x` isn't NaN-checked.)
        let nan = ctx.fpr[10].fl() != ctx.fpr[10].fl();
        g[AT] = li(0x800B_0000);
        let at = if nan { -0x1EF0 } else { -0x21F0 };
        ctx.fpr[0].set_u32l(lw(m, g[AT], at) as u32);
        return;
    }
    let f = &mut ctx.fpr;
    f[4].set_u32l(0);
    g[AT] = li(0x3FE0_0000); // 0.5, high word
    f[18].set_u32h(g[AT] as u32); // f19
    let positive = f[4].fl() < f[6].fl();
    f[0].set_u32l(lw(m, g[SP], 0) as u32);
    g[AT] = li(0x800B_0000);
    if positive {
        f[0].set_u32l(f[6].u32l());
    } else {
        f[0].set_fl(-f[0].fl());
    }
    f[8].u64 = ld(m, g[AT], -0x2208); // rpi
    f[12].set_d(f64::from(f[0].fl())); // dx = |x|
    f[18].set_u32l(0); // f18 = 0.5
    f[10].set_d(f[12].d() * f[8].d());
    f[4].set_u32h(0); // f5
    f[4].set_u32l(0);
    f[14].set_d(f[10].d() + f[18].d()); // dn
    if f[4].d() <= f[14].d() {
        f[6].set_d(f[14].d() + f[18].d());
        f[8].set_u32l(fpu::trunc_w_d(f[6].d()));
        g[V0] = s32(f[8].u32l());
    } else {
        f[10].set_d(f[14].d() - f[18].d());
        f[4].set_u32l(fpu::trunc_w_d(f[10].d()));
        g[V0] = s32(f[4].u32l());
    }
    f[6].set_u32l(g[V0] as u32);
    g[AT] = li(0x800B_0000);
    f[10].u64 = ld(m, g[AT], -0x2200); // pihi
    f[8].set_d(f64::from(f[6].u32l() as i32));
    f[6].u64 = ld(m, g[AT], -0x21F8); // pilo
    g[V1] = li(0x800A_DDD0);
    f[0].set_d(f[8].d() - f[18].d()); // n - 0.5
    g[T0] = g[V0] & 1;
    f[4].set_d(f[0].d() * f[10].d());
    f[10].u64 = ld(m, g[V1], 0x20);
    f[8].set_d(f[0].d() * f[6].d());
    f[6].u64 = ld(m, g[V1], 0x18);
    f[2].set_d(f[12].d() - f[4].d());
    f[2].set_d(f[2].d() - f[8].d());
    f[14].set_d(f[2].d() * f[2].d()); // xsq
    f[4].set_d(f[10].d() * f[14].d());
    f[8].set_d(f[4].d() + f[6].d());
    f[4].u64 = ld(m, g[V1], 0x10);
    f[10].set_d(f[8].d() * f[14].d());
    f[6].set_d(f[10].d() + f[4].d());
    f[10].u64 = ld(m, g[V1], 8);
    f[8].set_d(f[6].d() * f[14].d());
    f[16].set_d(f[10].d() + f[8].d()); // poly
    if g[T0] != 0 {
        f[8].set_d(f[2].d() * f[14].d());
        f[4].set_d(f[8].d() * f[16].d());
        f[6].set_d(f[4].d() + f[2].d());
        f[0].set_fl(fpu::cvt_s_d(f[6].d(), fpu::NEAREST));
        f[0].set_fl(-f[0].fl());
    } else {
        f[4].set_d(f[2].d() * f[14].d());
        f[6].set_d(f[4].d() * f[16].d());
        f[10].set_d(f[6].d() + f[2].d());
        f[0].set_fl(fpu::cvt_s_d(f[10].d(), fpu::NEAREST));
    }
}

/// The argument handling of libultra's `ll.c` helpers ([`func_8008AAE0`]
/// .. [`func_8008AD74`]): the two 64-bit arguments arrive as register
/// pairs, `a0:a1` and `a2:a3` (high word first), are spilled to their slots
/// `[sp]..[sp + 0xC]` and read back as doublewords, `t6` = the first and
/// `t7` = the second (`t7` loaded first).
///
/// Domain (all of them): canonical `sp` with the slots in RDRAM.
fn ll_args(m: &mut Mem, g: &mut [u64; 32], base: i32) {
    for (k, r) in [A0, A1, A2, A3].into_iter().enumerate() {
        sw(m, g[SP], base + 4 * k as i32, g[r]);
    }
    g[T7] = ld(m, g[SP], base + 8);
    g[T6] = ld(m, g[SP], base);
}

/// The 64-bit result in `v0` returned as the pair `v0:v1` (high, low),
/// each sign-extended.
fn ll_result(g: &mut [u64; 32]) {
    g[V1] = g[V0] << 32;
    g[V1] = ((g[V1] as i64) >> 32) as u64;
    g[V0] = ((g[V0] as i64) >> 32) as u64;
}

/// IDO's check after a 64-bit divide: `break 7` for a zero divisor (never
/// reached: the host's divide faults first in the C, and [`ddivu`]
/// asserts). With `signed`, also `break 6` for `INT64_MIN / -1`, which
/// recomp.h's `DDIV` computes without a fault, so the C reaches it and the
/// runtime traps. Leaves `at = 1` (or `1 << 63` if the divisor is -1).
unsafe fn ll_divide_checks(g: &mut [u64; 32], zero: u32, overflow: Option<u32>) {
    if g[T7] == 0 {
        imports::runtime::do_break(zero);
    }
    let Some(overflow) = overflow else { return };
    g[AT] = u64::MAX;
    let minus_one = g[T7] == g[AT];
    g[AT] = 1;
    if minus_one {
        g[AT] <<= 63;
        if g[T6] == g[AT] {
            imports::runtime::do_break(overflow);
        }
    }
}

/// `func_8008AAE0(a, n)` = `__ull_rshift`: `a >> (n & 63)`, logical.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8008AAE0(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let g = &mut ctx.gpr;
    ll_args(&mut mem, g, 0);
    g[V0] = g[T6] >> (g[T7] & 63);
    ll_result(g);
}

/// `func_8008AB0C(a, b)` = `__ull_rem`: `a % b`, unsigned. Domain: `b !=
/// 0` (see [`ll_divide_checks`]).
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8008AB0C(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let g = &mut ctx.gpr;
    ll_args(&mut mem, g, 0);
    let (_, hi) = ddivu(g[T6], g[T7]);
    ll_divide_checks(g, 0x8008_AB30, None);
    g[V0] = hi;
    ll_result(g);
}

/// `func_8008AB48(a, b)` = `__ull_div`: `a / b`, unsigned. Domain: `b !=
/// 0`.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8008AB48(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let g = &mut ctx.gpr;
    ll_args(&mut mem, g, 0);
    let (lo, _) = ddivu(g[T6], g[T7]);
    ll_divide_checks(g, 0x8008_AB6C, None);
    g[V0] = lo;
    ll_result(g);
}

/// `func_8008AB84(a, n)` = `__ll_lshift`: `a << (n & 63)`.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8008AB84(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let g = &mut ctx.gpr;
    ll_args(&mut mem, g, 0);
    g[V0] = g[T6] << (g[T7] & 63);
    ll_result(g);
}

/// `func_8008ABB0(a, b)` = `__ll_rem`: `a % b` computed **unsigned**, as
/// libultra's `unsigned long long % long long` does (QUIRK of the source,
/// not of the port: `-7 % 2` is not -1). Domain: `b != 0`.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8008ABB0(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let g = &mut ctx.gpr;
    ll_args(&mut mem, g, 0);
    let (_, hi) = ddivu(g[T6], g[T7]);
    ll_divide_checks(g, 0x8008_ABD4, None);
    g[V0] = hi;
    ll_result(g);
}

/// `func_8008ABEC(a, b)` = `__ll_div`: `a / b`, signed, truncating. Domain:
/// `b != 0`; `INT64_MIN / -1` reaches `do_break` ([`ll_divide_checks`]).
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8008ABEC(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let g = &mut ctx.gpr;
    ll_args(&mut mem, g, 0);
    let (lo, _) = ddiv(g[T6], g[T7]);
    ll_divide_checks(g, 0x8008_AC14, Some(0x8008_AC30));
    g[V0] = lo;
    ll_result(g);
}

/// `func_8008AC48(a, b)` = `__ll_mul`: the low 64 bits of `a * b`.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8008AC48(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let g = &mut ctx.gpr;
    ll_args(&mut mem, g, 0);
    let (lo, _) = dmultu(g[T6], g[T7]);
    g[V0] = lo;
    ll_result(g);
}

/// `func_8008AC78(&quot, &rem, a, d)` = `__ull_divremi`: `*quot = a / d`
/// and `*rem = a % d`, unsigned 64-bit, with `a` in `a2:a3` and `d` the
/// fifth argument's low halfword (`[sp + 0x12]`). QUIRK: the halfword is
/// loaded with `lh`, so a divisor with bit 15 set becomes a huge 64-bit
/// one. The dividend and divisor are read again for the remainder.
/// Domain: `d != 0`. Leaves `t6`..`t9`, `t0`..`t5` as the C.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8008AC78(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[T7] = lh(m, g[SP], 0x12);
    sw(m, g[SP], 8, g[A2]);
    sw(m, g[SP], 0xC, g[A3]);
    g[T6] = ld(m, g[SP], 8);
    g[T8] = g[T7];
    g[T9] = g[T8];
    let (lo, _) = ddivu(g[T6], g[T9]);
    if g[T9] == 0 {
        imports::runtime::do_break(0x8008_AC9C);
    }
    g[T0] = lo;
    sd(m, g[A0], 0, g[T0]);
    g[T2] = lh(m, g[SP], 0x12);
    g[T1] = ld(m, g[SP], 8);
    g[T3] = g[T2];
    g[T4] = g[T3];
    let (_, hi) = ddivu(g[T1], g[T4]);
    if g[T4] == 0 {
        imports::runtime::do_break(0x8008_ACC4);
    }
    g[T5] = hi;
    sd(m, g[A1], 0, g[T5]);
}

/// `func_8008ACD8(a, b)` = `__ll_mod`: the signed remainder moved to the
/// divisor's sign (`rem + b` when `rem` and `b` have opposite signs), so
/// `-7 mod 2 = 1`. It works in an 8-byte frame, the remainder stored and
/// re-read there, and returns it from the frame's two words. Domain: `b !=
/// 0`; `INT64_MIN mod -1` reaches `do_break`.
///
/// Leaves `t6`/`t7` = the arguments, `t8` = the remainder, `t9`..`t3` as
/// the path read them, `at` from the checks, `sp` back sign-extended.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8008ACD8(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-8i64) as u64);
    ll_args(m, g, 8);
    let (_, hi) = ddiv(g[T6], g[T7]);
    ll_divide_checks(g, 0x8008_AD04, Some(0x8008_AD20));
    g[T8] = hi;
    sd(m, g[SP], 0, g[T8]);
    let adjust = if (g[T8] as i64) < 0 && (g[T7] as i64) > 0 {
        true
    } else {
        g[T9] = ld(m, g[SP], 0);
        if (g[T9] as i64) > 0 {
            g[T0] = ld(m, g[SP], 0x10);
            (g[T0] as i64) < 0
        } else {
            false
        }
    };
    if adjust {
        g[T1] = ld(m, g[SP], 0);
        g[T2] = ld(m, g[SP], 0x10);
        g[T3] = g[T1].wrapping_add(g[T2]);
        sd(m, g[SP], 0, g[T3]);
    }
    g[V0] = lw(m, g[SP], 0);
    g[V1] = lw(m, g[SP], 4);
    g[SP] = addu(g[SP], 8);
}

/// `func_8008AD74(a, n)` = `__ll_rshift`: `a >> (n & 63)`, arithmetic.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8008AD74(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let g = &mut ctx.gpr;
    ll_args(&mut mem, g, 0);
    g[V0] = ((g[T6] as i64) >> (g[T7] & 63)) as u64;
    ll_result(g);
}

/// `func_8008AE30(event, mq, msg)` (by shape libultra's `osSetEventMesg`):
/// with interrupts disabled ([`func_8008CA80`] (`__osDisableInt`) ... [`func_8008CAA0`]
/// (`__osRestoreInt`) with the saved mask), the entry
/// `0x80149D00 + 8 event` (`__osEventStateTab`) gets `{mq, msg}` (the
/// entry's address kept in the frame).
///
/// Frame (`sp - 0x28`): `ra`, `s0` at `+0x1C`, `+0x18`, the entry at
/// `+0x20`; the arguments spilled to their home slots `+0x28..+0x30`.
///
/// Domain: canonical `sp`, the entry in RDRAM.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8008AE30(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x28i64) as u64);
    sw(m, g[SP], 0x1C, g[RA]);
    sw(m, g[SP], 0x28, g[A0]);
    sw(m, g[SP], 0x2C, g[A1]);
    sw(m, g[SP], 0x30, g[A2]);
    sw(m, g[SP], 0x18, g[S0]);
    call(imports::func_8008CA80, m, ctx);
    let g = &mut ctx.gpr;
    g[T6] = lw(m, g[SP], 0x28);
    g[T8] = li(0x8015_0000);
    g[T0] = lw(m, g[SP], 0x2C);
    g[T8] = addu(g[T8], (-0x6300i64) as u64);
    g[T7] = sll(g[T6], 3);
    g[T9] = addu(g[T7], g[T8]);
    sw(m, g[SP], 0x20, g[T9]);
    sw(m, g[T9], 0, g[T0]);
    g[T2] = lw(m, g[SP], 0x20);
    g[T1] = lw(m, g[SP], 0x30);
    g[S0] = g[V0];
    g[A0] = g[S0];
    sw(m, g[T2], 4, g[T1]);
    call(imports::func_8008CAA0, m, ctx);
    let g = &mut ctx.gpr;
    g[RA] = lw(m, g[SP], 0x1C);
    g[S0] = lw(m, g[SP], 0x18);
    g[SP] = addu(g[SP], 0x28);
}

/// `func_8008B810(t, id, entry, arg, sp, pri)` (by shape libultra's
/// `osCreateThread`; `sp` and `pri` the stack arguments `+0x10`, `+0x14`):
/// sets `t->id` (`+0x14`), `t->priority` (`+4`), `next = queue = 0`, the
/// context's `pc` (`+0x11C`) `= entry`, `a0` (`+0x38`, 64-bit) `= (s64)
/// arg`, `sp` (`+0xF0`, 64-bit) `= (s64) sp - 16` (the high word with the
/// borrow), `ra` (`+0x100`) `= (s64) 0x8008D400` (`__osCleanupThread`),
/// `sr` (`+0x118`) `= 0xFF03`, `rcp` (`+0x128`) `= 0x3F`, `fpcsr`
/// (`+0x12C`) `= 0x01000800`, `fp` (`+0x18`) `= 0`, the halfwords `state`
/// (`+0x10`) `= 1` (stopped) and `flags` (`+0x12`) `= 0`, in that order;
/// then with interrupts disabled ([`func_8008CA80`] (`__osDisableInt`) ... [`func_8008CAA0`]
/// (`__osRestoreInt`) with the saved mask) pushes `t` on
/// the active queue: `t->tlnext` (`+0xC`) `= [0x800A7BBC]`, `[0x800A7BBC] =
/// t`.
///
/// Frame (`sp - 0x28`): `ra`, `s0` at `+0x1C`, `+0x18`, the mask constant
/// `0x3FFF01` at `+0x20`; `t`, `id`, `entry`, `arg` spilled to their home
/// slots `+0x28..+0x34` and re-read for each store.
///
/// Domain: `t` (0x130 bytes) in RDRAM.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8008B810(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x28i64) as u64);
    sw(m, g[SP], 0x28, g[A0]);
    sw(m, g[SP], 0x2C, g[A1]);
    g[T6] = lw(m, g[SP], 0x2C);
    g[T7] = lw(m, g[SP], 0x28);
    sw(m, g[SP], 0x1C, g[RA]);
    sw(m, g[SP], 0x30, g[A2]);
    sw(m, g[SP], 0x34, g[A3]);
    sw(m, g[SP], 0x18, g[S0]);
    sw(m, g[T7], 0x14, g[T6]);
    g[T9] = lw(m, g[SP], 0x28);
    g[T8] = lw(m, g[SP], 0x3C);
    sw(m, g[T9], 4, g[T8]);
    g[T0] = lw(m, g[SP], 0x28);
    sw(m, g[T0], 0, 0);
    g[T1] = lw(m, g[SP], 0x28);
    sw(m, g[T1], 8, 0);
    g[T3] = lw(m, g[SP], 0x28);
    g[T2] = lw(m, g[SP], 0x30);
    sw(m, g[T3], 0x11C, g[T2]);
    g[T4] = lw(m, g[SP], 0x34);
    g[T5] = lw(m, g[SP], 0x28);
    g[T7] = g[T4];
    g[T6] = sra(g[T4], 31);
    sw(m, g[T5], 0x38, g[T6]);
    sw(m, g[T5], 0x3C, g[T7]);
    g[T8] = lw(m, g[SP], 0x38);
    g[T9] = lw(m, g[SP], 0x28);
    g[T4] = li(0x8009_0000);
    g[T1] = g[T8];
    g[AT] = sltu(g[T1], 0x10);
    g[T0] = sra(g[T8], 31);
    g[T2] = subu(g[T0], g[AT]);
    g[T3] = addu(g[T1], (-0x10i64) as u64);
    sw(m, g[T9], 0xF4, g[T3]);
    sw(m, g[T9], 0xF0, g[T2]);
    g[T5] = lw(m, g[SP], 0x28);
    g[T4] = addu(g[T4], (-0x2C00i64) as u64);
    g[T7] = g[T4];
    g[T6] = sra(g[T4], 31);
    sw(m, g[T5], 0x100, g[T6]);
    sw(m, g[T5], 0x104, g[T7]);
    g[T1] = lw(m, g[SP], 0x28);
    g[T8] = li(0x3F_FF01);
    sw(m, g[SP], 0x20, g[T8]);
    g[T0] = 0xFF03;
    sw(m, g[T1], 0x118, g[T0]);
    g[T2] = lw(m, g[SP], 0x20);
    g[T4] = lw(m, g[SP], 0x28);
    g[AT] = li(0x3F_0000);
    g[T3] = g[T2] & g[AT];
    g[T9] = srl(g[T3], 16);
    sw(m, g[T4], 0x128, g[T9]);
    g[T7] = lw(m, g[SP], 0x28);
    g[T6] = li(0x100_0800);
    sw(m, g[T7], 0x12C, g[T6]);
    g[T5] = lw(m, g[SP], 0x28);
    g[T8] = 1;
    sw(m, g[T5], 0x18, 0);
    g[T0] = lw(m, g[SP], 0x28);
    sh(m, g[T0], 0x10, g[T8]);
    g[T1] = lw(m, g[SP], 0x28);
    sh(m, g[T1], 0x12, 0);
    call(imports::func_8008CA80, m, ctx);
    let g = &mut ctx.gpr;
    g[T2] = li(0x800A_0000);
    g[T2] = lw(m, g[T2], 0x7BBC);
    g[T3] = lw(m, g[SP], 0x28);
    g[S0] = g[V0];
    g[AT] = li(0x800A_0000);
    sw(m, g[T3], 0xC, g[T2]);
    g[T9] = lw(m, g[SP], 0x28);
    g[A0] = g[S0];
    sw(m, g[AT], 0x7BBC, g[T9]);
    call(imports::func_8008CAA0, m, ctx);
    let g = &mut ctx.gpr;
    g[RA] = lw(m, g[SP], 0x1C);
    g[S0] = lw(m, g[SP], 0x18);
    g[SP] = addu(g[SP], 0x28);
}

/// `func_8008BD90()`: a function epilogue on its own (**guess**: the tail
/// of `func_8008BC30`, a thread loop that never returns, split off by the
/// function boundaries): `ra = [sp + 0x34]`, `s0`..`s7 = [sp + 0x14]` ..
/// `[sp + 0x30]` (sign-extended), then `sp += 0x50`.
///
/// Domain: canonical `sp` with its frame in RDRAM.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8008BD90(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mem, ctx) = enter(rdram, ctx);
    let m = &mem;
    let g = &mut ctx.gpr;
    g[RA] = lw(m, g[SP], 0x34);
    g[S0] = lw(m, g[SP], 0x14);
    g[S1] = lw(m, g[SP], 0x18);
    g[S2] = lw(m, g[SP], 0x1C);
    g[S3] = lw(m, g[SP], 0x20);
    g[S4] = lw(m, g[SP], 0x24);
    g[S5] = lw(m, g[SP], 0x28);
    g[S6] = lw(m, g[SP], 0x2C);
    g[S7] = lw(m, g[SP], 0x30);
    g[SP] = addu(g[SP], 0x50);
}

/// `func_8008C090(mq, msg, count)` (by shape libultra's `osViSetEvent`):
/// with interrupts disabled ([`func_8008CA80`] (`__osDisableInt`) ... [`func_8008CAA0`]
/// (`__osRestoreInt`) with the saved mask), `__osViNext`
/// (`[0x800A7F54]`, re-read) gets `msgq` (`+0x10`) `= mq`, `msg` (`+0x14`)
/// `= msg` and the halfword `retraceCount` (`+2`) `= count`.
///
/// Frame (`sp - 0x28`): `ra`, `s0` at `+0x1C`, `+0x18`; the arguments
/// spilled to their home slots `+0x28..+0x30` and re-read.
///
/// Domain: `__osViNext` in RDRAM.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8008C090(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x28i64) as u64);
    sw(m, g[SP], 0x1C, g[RA]);
    sw(m, g[SP], 0x28, g[A0]);
    sw(m, g[SP], 0x2C, g[A1]);
    sw(m, g[SP], 0x30, g[A2]);
    sw(m, g[SP], 0x18, g[S0]);
    call(imports::func_8008CA80, m, ctx);
    let g = &mut ctx.gpr;
    g[T7] = li(0x800A_0000);
    g[T7] = lw(m, g[T7], 0x7F54);
    g[T6] = lw(m, g[SP], 0x28);
    g[T9] = li(0x800A_0000);
    g[T1] = li(0x800A_0000);
    sw(m, g[T7], 0x10, g[T6]);
    g[T9] = lw(m, g[T9], 0x7F54);
    g[T8] = lw(m, g[SP], 0x2C);
    g[S0] = g[V0];
    g[A0] = g[S0];
    sw(m, g[T9], 0x14, g[T8]);
    g[T1] = lw(m, g[T1], 0x7F54);
    g[T0] = lw(m, g[SP], 0x30);
    sh(m, g[T1], 2, g[T0]);
    call(imports::func_8008CAA0, m, ctx);
    let g = &mut ctx.gpr;
    g[RA] = lw(m, g[SP], 0x1C);
    g[S0] = lw(m, g[SP], 0x18);
    g[SP] = addu(g[SP], 0x28);
}

/// `func_8008C2F0(dst, src, n)` (libultra's `memcpy`): copies `n` bytes
/// from `src` to `dst` one at a time, forwards (each byte read just before
/// its write, so an overlapping `dst` above `src` repeats a pattern);
/// returns `v0 = dst`.
///
/// Leaves `a2 = 0`, `v1 = src + n`, `t6` the last byte (for `n > 0`).
///
/// Domain: canonical `dst`, `src` and `n` (64-bit compares), the bytes in
/// RDRAM.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8008C2F0(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[V0] = g[A0];
    g[V1] = g[A1];
    if g[A2] != 0 {
        loop {
            g[T6] = lbu(m, g[V1], 0);
            g[A2] = addu(g[A2], u64::MAX);
            g[V0] = addu(g[V0], 1);
            g[V1] = addu(g[V1], 1);
            sb(m, g[V0], -1, g[T6]);
            if g[A2] == 0 {
                break;
            }
        }
    }
    g[V0] = g[A0];
}

/// `func_8008C31C(s)` (libultra's `strlen`): `v0` = the number of bytes
/// before the first zero byte from `s`.
///
/// Leaves `v1` the terminator's address, `t6` the first byte, `t7 = 0` (if
/// the string isn't empty).
///
/// Domain: canonical `s`, a terminated string in RDRAM.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8008C31C(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mem, ctx) = enter(rdram, ctx);
    let m = &mem;
    let g = &mut ctx.gpr;
    g[T6] = lbu(m, g[A0], 0);
    g[V1] = g[A0];
    if g[T6] != 0 {
        g[T7] = lbu(m, g[V1], 1);
        loop {
            g[V1] = addu(g[V1], 1);
            if g[T7] == 0 {
                break;
            }
            g[T7] = lbu(m, g[V1], 1);
        }
    }
    g[V0] = subu(g[V1], g[A0]);
}

/// `func_8008C344(s, c)` (libultra's `strchr`): `v0` = the address of the
/// first byte from `s` equal to `c & 0xFF`, or 0 if a zero byte comes first
/// (`c & 0xFF = 0` finds the terminator).
///
/// Leaves `a0` the last byte's address, `v1` the last byte read, `t6 = c &
/// 0xFF`.
///
/// Domain: canonical `s`, a terminated string in RDRAM.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8008C344(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mem, ctx) = enter(rdram, ctx);
    let m = &mem;
    let g = &mut ctx.gpr;
    g[V1] = lbu(m, g[A0], 0);
    g[T6] = g[A1] & 0xFF;
    g[V0] = g[A1] & 0xFF;
    if g[T6] != g[V1] {
        loop {
            if g[V1] == 0 {
                g[V0] = 0;
                return;
            }
            g[V1] = lbu(m, g[A0], 1);
            g[A0] = addu(g[A0], 1);
            if g[V0] == g[V1] {
                break;
            }
        }
    }
    g[V0] = g[A0];
}

/// `func_8008C390(func)` (by shape libultra's `osViSetSpecialFeatures`):
/// with interrupts disabled ([`func_8008CA80`] (`__osDisableInt`) ... [`func_8008CAA0`]
/// (`__osRestoreInt`) with the saved mask), updates the control
/// word `+0xC` of `__osViNext` (`[0x800A7F54]`, re-read for each step) by
/// the bits of `func` (re-read from its home slot): 1 sets 8 (gamma on), 2
/// clears it; 4 sets 4 (gamma dither on), 8 clears it; 0x10 sets 0x10
/// (divot on), 0x20 clears it; 0x40 sets 0x10000 (dither filter) and clears
/// 0x300 (the AA mode); 0x80 clears 0x10000 and puts back the mode's AA
/// bits (`[[next + 8] + 4] & 0x300`). Then the state halfword `|= 8`
/// (`VI_STATE_CTRL_UPDATED`).
///
/// Frame (`sp - 0x28`): `ra`, `s0` at `+0x1C`, `+0x18`; `func` spilled to
/// its home slot `+0x28`. Leaves `t0`..`t9`, `at` from the last steps.
///
/// Domain: `__osViNext` (and its mode for bit 0x80) in RDRAM.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8008C390(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x28i64) as u64);
    sw(m, g[SP], 0x1C, g[RA]);
    sw(m, g[SP], 0x28, g[A0]);
    sw(m, g[SP], 0x18, g[S0]);
    call(imports::func_8008CA80, m, ctx);
    let g = &mut ctx.gpr;
    g[T6] = lw(m, g[SP], 0x28);
    g[S0] = g[V0];
    g[T7] = g[T6] & 1;
    if g[T7] != 0 {
        g[T8] = li(0x800A_0000);
        g[T8] = lw(m, g[T8], 0x7F54);
        g[T9] = lw(m, g[T8], 0xC);
        g[T0] = g[T9] | 8;
        sw(m, g[T8], 0xC, g[T0]);
    }
    g[T1] = lw(m, g[SP], 0x28);
    g[T2] = g[T1] & 2;
    if g[T2] != 0 {
        g[T3] = li(0x800A_0000);
        g[T3] = lw(m, g[T3], 0x7F54);
        g[AT] = (-9i64) as u64;
        g[T4] = lw(m, g[T3], 0xC);
        g[T5] = g[T4] & g[AT];
        sw(m, g[T3], 0xC, g[T5]);
    }
    g[T6] = lw(m, g[SP], 0x28);
    g[T7] = g[T6] & 4;
    if g[T7] != 0 {
        g[T9] = li(0x800A_0000);
        g[T9] = lw(m, g[T9], 0x7F54);
        g[T0] = lw(m, g[T9], 0xC);
        g[T8] = g[T0] | 4;
        sw(m, g[T9], 0xC, g[T8]);
    }
    g[T1] = lw(m, g[SP], 0x28);
    g[T2] = g[T1] & 8;
    if g[T2] != 0 {
        g[T4] = li(0x800A_0000);
        g[T4] = lw(m, g[T4], 0x7F54);
        g[AT] = (-5i64) as u64;
        g[T5] = lw(m, g[T4], 0xC);
        g[T3] = g[T5] & g[AT];
        sw(m, g[T4], 0xC, g[T3]);
    }
    g[T6] = lw(m, g[SP], 0x28);
    g[T7] = g[T6] & 0x10;
    if g[T7] != 0 {
        g[T0] = li(0x800A_0000);
        g[T0] = lw(m, g[T0], 0x7F54);
        g[T8] = lw(m, g[T0], 0xC);
        g[T9] = g[T8] | 0x10;
        sw(m, g[T0], 0xC, g[T9]);
    }
    g[T1] = lw(m, g[SP], 0x28);
    g[T2] = g[T1] & 0x20;
    if g[T2] != 0 {
        g[T5] = li(0x800A_0000);
        g[T5] = lw(m, g[T5], 0x7F54);
        g[AT] = (-0x11i64) as u64;
        g[T3] = lw(m, g[T5], 0xC);
        g[T4] = g[T3] & g[AT];
        sw(m, g[T5], 0xC, g[T4]);
    }
    g[T6] = lw(m, g[SP], 0x28);
    g[T7] = g[T6] & 0x40;
    if g[T7] != 0 {
        g[T8] = li(0x800A_0000);
        g[T8] = lw(m, g[T8], 0x7F54);
        g[AT] = li(0x1_0000);
        g[T1] = li(0x800A_0000);
        g[T9] = lw(m, g[T8], 0xC);
        g[T0] = g[T9] | g[AT];
        sw(m, g[T8], 0xC, g[T0]);
        g[T1] = lw(m, g[T1], 0x7F54);
        g[AT] = (-0x301i64) as u64;
        g[T2] = lw(m, g[T1], 0xC);
        g[T3] = g[T2] & g[AT];
        sw(m, g[T1], 0xC, g[T3]);
    }
    g[T4] = lw(m, g[SP], 0x28);
    g[T5] = g[T4] & 0x80;
    if g[T5] != 0 {
        g[T6] = li(0x800A_0000);
        g[T6] = lw(m, g[T6], 0x7F54);
        g[AT] = li(0xFFFE_FFFF);
        g[T7] = lw(m, g[T6], 0xC);
        g[T0] = li(0x800A_0000);
        g[T9] = g[T7] & g[AT];
        sw(m, g[T6], 0xC, g[T9]);
        g[T0] = lw(m, g[T0], 0x7F54);
        g[T2] = lw(m, g[T0], 8);
        g[T8] = lw(m, g[T0], 0xC);
        g[T3] = lw(m, g[T2], 4);
        g[T1] = g[T3] & 0x300;
        g[T4] = g[T8] | g[T1];
        sw(m, g[T0], 0xC, g[T4]);
    }
    g[T5] = li(0x800A_0000);
    g[T5] = lw(m, g[T5], 0x7F54);
    g[A0] = g[S0];
    g[T7] = lhu(m, g[T5], 0);
    g[T9] = g[T7] | 8;
    sh(m, g[T5], 0, g[T9]);
    call(imports::func_8008CAA0, m, ctx);
    let g = &mut ctx.gpr;
    g[RA] = lw(m, g[SP], 0x1C);
    g[S0] = lw(m, g[SP], 0x18);
    g[SP] = addu(g[SP], 0x28);
}

/// `func_8008C770()` (by shape libultra's `osViGetCurrentFramebuffer`):
/// returns `__osViCurr->framep` (`[[0x800A7F50] + 4]`), read with
/// interrupts disabled ([`func_8008CA80`] (`__osDisableInt`) ... [`func_8008CAA0`]
/// (`__osRestoreInt`) with the saved mask) and kept in the frame.
///
/// Frame (`sp - 0x28`): `ra`, `s0` at `+0x1C`, `+0x18`, the result at
/// `+0x20`. Leaves `t6`, `t7` and the callees' registers.
///
/// Domain: `__osViCurr` in RDRAM.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8008C770(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x28i64) as u64);
    sw(m, g[SP], 0x1C, g[RA]);
    sw(m, g[SP], 0x18, g[S0]);
    call(imports::func_8008CA80, m, ctx);
    let g = &mut ctx.gpr;
    g[T6] = li(0x800A_0000);
    g[T6] = lw(m, g[T6], 0x7F50);
    g[S0] = g[V0];
    g[A0] = g[S0];
    g[T7] = lw(m, g[T6], 4);
    sw(m, g[SP], 0x20, g[T7]);
    call(imports::func_8008CAA0, m, ctx);
    let g = &mut ctx.gpr;
    g[RA] = lw(m, g[SP], 0x1C);
    g[V0] = lw(m, g[SP], 0x20);
    g[S0] = lw(m, g[SP], 0x18);
    g[SP] = addu(g[SP], 0x28);
}

/// `__osDisableInt` (`func_8008CA80`): clear the interrupt-enable bit (IE,
/// bit 0) of CP0 Status and return its old value (0 or 1) in `v0`. Status
/// is read and written through the runtime
/// ([`imports::runtime::cop0_status_read`] and `cop0_status_write`, as the
/// C does; NOTES.md, "CP0 Status").
///
/// Leaves `t0` = the old Status (sign-extended), `at = -2`, `t1 = t0 & -2`
/// (the value written).
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8008CA80(rdram: *mut u8, ctx: *mut RecompContext) {
    let (_mem, ctx) = enter(rdram, ctx);
    let status = imports::runtime::cop0_status_read(ctx);
    let g = &mut ctx.gpr;
    g[T0] = status;
    g[AT] = (-2i64) as u64;
    g[T1] = g[T0] & g[AT];
    let disabled = g[T1];
    imports::runtime::cop0_status_write(ctx, disabled);
    let g = &mut ctx.gpr;
    g[V0] = g[T0] & 1;
}

/// `__osRestoreInt` (`func_8008CAA0`): `Status |= a0` (the 64-bit OR of the
/// sign-extended Status and `a0`, of which the runtime keeps the low word),
/// so passing [`func_8008CA80`]'s result puts IE back as it was.
///
/// Leaves `t0` = the value written.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8008CAA0(rdram: *mut u8, ctx: *mut RecompContext) {
    let (_mem, ctx) = enter(rdram, ctx);
    let status = imports::runtime::cop0_status_read(ctx);
    let g = &mut ctx.gpr;
    g[T0] = status | g[A0];
    let value = g[T0];
    imports::runtime::cop0_status_write(ctx, value);
}

/// `func_8008CAC0(queue, t)` (libultra's `__osDequeueThread`): walks the
/// thread list whose `next` words are at `+0`, from the word at `queue`,
/// and unlinks the first node equal to `t` (a whole-register compare):
/// its predecessor's `next = [t]`. Nothing if `t` isn't on the list.
///
/// Leaves `a2` the predecessor (or the last node), `a3` the node found (or
/// 0), `t6 = [t]` on a hit; `sp` back where it was.
///
/// Domain: canonical pointers, a finite list (or one reaching `t`) in
/// RDRAM.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8008CAC0(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[A2] = g[A0];
    g[A3] = lw(m, g[A2], 0);
    g[SP] = addu(g[SP], (-8i64) as u64);
    while g[A3] != 0 {
        if g[A3] == g[A1] {
            g[T6] = lw(m, g[A1], 0);
            sw(m, g[A2], 0, g[T6]);
            break;
        }
        g[A2] = g[A3];
        g[A3] = lw(m, g[A2], 0);
    }
    g[SP] = addu(g[SP], 8);
}

/// `func_8008D22C(queue, t)` (by shape libultra's `__osEnqueueThread`):
/// inserts the thread `t` into the list whose `next` words are at `+0`,
/// from the word at `queue`, after every node whose priority (the word
/// `+4`, signed) is not below `t`'s: `t->next = pred->next` (re-read),
/// `pred->next = t`, then `t->queue` (`+8`) `= queue`, in that order.
///
/// Leaves `t7` = `t`'s priority, `t9` the predecessor, `t8` its old next,
/// `t6` the priority that stopped the walk, `at = 1`.
///
/// Domain: canonical pointers in RDRAM, the walk reaching a node of lower
/// priority than `t` (libultra's `__osThreadTail` has priority -1).
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8008D22C(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[T8] = lw(m, g[A0], 0);
    g[T7] = lw(m, g[A1], 4);
    g[T9] = g[A0];
    g[T6] = lw(m, g[T8], 4);
    g[AT] = slt(g[T6], g[T7]);
    while g[AT] == 0 {
        g[T9] = g[T8];
        g[T8] = lw(m, g[T8], 0);
        g[T6] = lw(m, g[T8], 4);
        g[AT] = slt(g[T6], g[T7]);
    }
    g[T8] = lw(m, g[T9], 0);
    sw(m, g[A1], 0, g[T8]);
    sw(m, g[T9], 0, g[A1]);
    sw(m, g[A1], 8, g[A0]);
}

/// `func_8008D274(queue)` (by shape libultra's `__osPopThread`): returns
/// `v0` = the first node `[queue]` and unlinks it: `[queue] = [v0]`.
///
/// Leaves `t9` the new first node.
///
/// Domain: canonical `queue` and a nonzero first node in RDRAM.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8008D274(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[V0] = lw(m, g[A0], 0);
    g[T9] = lw(m, g[V0], 0);
    sw(m, g[A0], 0, g[T9]);
}

/// `func_8008D410(p)`: `[p] = 0` (**guess**: libaudio's `alSynDelete`,
/// `drvr->head = 0`; its caller `func_80088074` has `alClose`'s shape).
///
/// Domain: canonical `p` in RDRAM.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8008D410(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    sw(m, g[A0], 0, 0);
}

/// `func_8008D510(f)` (by shape libaudio's `alSaveNew`): [`func_80095AA0`]`(f,
/// 0x8008FA94, 0x8008FA60, 3)` (`alFilterNew` with the save filter's
/// handler, its `setParam` [`func_8008FA60`] and type 3), then `[f + 0x14]
/// = 0` (`dramout`) and `[f + 0x18] = 1` (`first`).
///
/// Frame (`sp - 0x18`): `ra` at `+0x14`; `f` spilled to its home slot
/// `+0x18` and re-read. Leaves `t6 = 1`, `a1`..`a3` as the call left them.
///
/// Domain: `f` in RDRAM.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8008D510(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x18i64) as u64);
    sw(m, g[SP], 0x14, g[RA]);
    g[A1] = li(0x8009_0000);
    g[A2] = li(0x8008_FA60);
    g[A1] = addu(g[A1], (-0x56Ci64) as u64);
    sw(m, g[SP], 0x18, g[A0]);
    g[A3] = 3;
    call(imports::func_80095AA0, m, ctx);
    let g = &mut ctx.gpr;
    g[A0] = lw(m, g[SP], 0x18);
    g[T6] = 1;
    sw(m, g[A0], 0x14, 0);
    sw(m, g[A0], 0x18, g[T6]);
    g[RA] = lw(m, g[SP], 0x14);
    g[SP] = addu(g[SP], 0x18);
}

/// `func_8008D554(m, sources, max)` (by shape libaudio's `alMainBusNew`):
/// [`func_80095AA0`]`(m, 0x8008DD80, 0x8008DD50, 7)` (`alFilterNew` with the
/// main bus's handler and `setParam` [`func_8008DD50`]), then `sourceCount`
/// (`+0x14`) `= 0`, `maxSources` (`+0x18`) `= max`, `sources` (`+0x1C`) `=
/// sources` (re-read from their home slots).
///
/// Frame (`sp - 0x18`): `ra` at `+0x14`; the arguments spilled to their
/// home slots `+0x18..+0x20`. Leaves `t6`, `t7`.
///
/// Domain: `m` in RDRAM.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8008D554(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x18i64) as u64);
    sw(m, g[SP], 0x1C, g[A1]);
    sw(m, g[SP], 0x20, g[A2]);
    sw(m, g[SP], 0x14, g[RA]);
    g[A2] = li(0x8009_0000);
    g[A1] = li(0x8008_DD80);
    g[A2] = addu(g[A2], (-0x22B0i64) as u64);
    sw(m, g[SP], 0x18, g[A0]);
    g[A3] = 7;
    call(imports::func_80095AA0, m, ctx);
    let g = &mut ctx.gpr;
    g[A0] = lw(m, g[SP], 0x18);
    sw(m, g[A0], 0x14, 0);
    g[T6] = lw(m, g[SP], 0x20);
    sw(m, g[A0], 0x18, g[T6]);
    g[T7] = lw(m, g[SP], 0x1C);
    sw(m, g[A0], 0x1C, g[T7]);
    g[RA] = lw(m, g[SP], 0x14);
    g[SP] = addu(g[SP], 0x18);
}

/// `func_8008D5A8(m, sources, max)` (by shape libaudio's `alAuxBusNew`):
/// as [`func_8008D554`] with the aux bus's handler `0x8008F980`, `setParam`
/// [`func_8008F950`] and type 6.
///
/// Frame (`sp - 0x18`): `ra` at `+0x14`; the arguments spilled to their
/// home slots `+0x18..+0x20`. Leaves `t6`, `t7`.
///
/// Domain: `m` in RDRAM.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8008D5A8(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x18i64) as u64);
    sw(m, g[SP], 0x1C, g[A1]);
    sw(m, g[SP], 0x20, g[A2]);
    sw(m, g[SP], 0x14, g[RA]);
    g[A2] = li(0x8009_0000);
    g[A1] = li(0x8008_F980);
    g[A2] = addu(g[A2], (-0x6B0i64) as u64);
    sw(m, g[SP], 0x18, g[A0]);
    g[A3] = 6;
    call(imports::func_80095AA0, m, ctx);
    let g = &mut ctx.gpr;
    g[A0] = lw(m, g[SP], 0x18);
    sw(m, g[A0], 0x14, 0);
    g[T6] = lw(m, g[SP], 0x20);
    sw(m, g[A0], 0x18, g[T6]);
    g[T7] = lw(m, g[SP], 0x1C);
    sw(m, g[A0], 0x1C, g[T7]);
    g[RA] = lw(m, g[SP], 0x14);
    g[SP] = addu(g[SP], 0x18);
}

/// `func_8008D72C(e, hp)` (by shape libaudio's `alEnvmixerNew`):
/// [`func_80095AA0`]`(e, 0x8008F3FC, 0x8008EE04, 4)` (`alFilterNew`), then
/// the state `[e + 0x14]` = [`func_80087FC0`]`(0, 0, hp, 1, 0x50)`
/// (`alHeapDBAlloc`), and the envelope mixer's fields: `first` (`+0x38`) `=
/// 1`, `+0x48 = 0`, the halfwords `+0x1A`, `+0x28`, `+0x2E`, `+0x1C`, `+0x1E`
/// `= 1`, `+0x20`, `+0x22 = 0`, `+0x26 = 1`, `+0x24 = 0`, the words `+0x30`,
/// `+0x34 = 0`, the halfword `+0x18 = 0`, the words `+0x3C`, `+0x40`,
/// `+0x44 = 0`, in that order.
///
/// Frame (`sp - 0x20`): `ra` at `+0x1C`, the size `0x50` at `+0x10` (the
/// callee's stack argument); `e`, `hp` spilled to their home slots `+0x20`,
/// `+0x24`. Leaves `t0 = e`, `v1 = 1`, `t6 = 0x50` and the callees'
/// registers.
///
/// Domain: `e` in RDRAM, the callees' domains.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8008D72C(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x20i64) as u64);
    sw(m, g[SP], 0x24, g[A1]);
    sw(m, g[SP], 0x1C, g[RA]);
    g[A1] = li(0x8009_0000);
    g[A2] = li(0x8008_EE04);
    g[A1] = addu(g[A1], (-0xC04i64) as u64);
    sw(m, g[SP], 0x20, g[A0]);
    g[A3] = 4;
    call(imports::func_80095AA0, m, ctx);
    let g = &mut ctx.gpr;
    g[T6] = 0x50;
    sw(m, g[SP], 0x10, g[T6]);
    g[A0] = 0;
    g[A1] = 0;
    g[A2] = lw(m, g[SP], 0x24);
    g[A3] = 1;
    call(imports::func_80087FC0, m, ctx);
    let g = &mut ctx.gpr;
    g[T0] = lw(m, g[SP], 0x20);
    g[V1] = 1;
    sw(m, g[T0], 0x14, g[V0]);
    sw(m, g[T0], 0x38, g[V1]);
    sw(m, g[T0], 0x48, 0);
    sh(m, g[T0], 0x1A, g[V1]);
    sh(m, g[T0], 0x28, g[V1]);
    sh(m, g[T0], 0x2E, g[V1]);
    sh(m, g[T0], 0x1C, g[V1]);
    sh(m, g[T0], 0x1E, g[V1]);
    sh(m, g[T0], 0x20, 0);
    sh(m, g[T0], 0x22, 0);
    sh(m, g[T0], 0x26, g[V1]);
    sh(m, g[T0], 0x24, 0);
    sw(m, g[T0], 0x30, 0);
    sw(m, g[T0], 0x34, 0);
    sh(m, g[T0], 0x18, 0);
    sw(m, g[T0], 0x3C, 0);
    sw(m, g[T0], 0x40, 0);
    sw(m, g[T0], 0x44, 0);
    g[RA] = lw(m, g[SP], 0x1C);
    g[SP] = addu(g[SP], 0x20);
}

/// `func_8008DD50(bus, id, param)` (by shape libaudio's `alAuxBusParam` or
/// `alMainBusParam`, whose code is the same as [`func_8008F950`]'s; which
/// is which is a **guess**): if `id` is 2 (`AL_FILTER_ADD_SOURCE`, a
/// whole-register compare), `sources[count] = param` with `sources = [bus +
/// 0x1C]` and `count = [bus + 0x14]`, then `count` (re-read) `+= 1`.
/// Returns `v0 = 0`.
///
/// Leaves `at = 2`, and `t6`..`t9`, `t0` on an add.
///
/// Domain: canonical `bus` (and the source array on an add) in RDRAM.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8008DD50(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[AT] = 2;
    g[V0] = lw(m, g[A0], 0x1C);
    if g[A1] == g[AT] {
        g[T6] = lw(m, g[A0], 0x14);
        g[T7] = sll(g[T6], 2);
        g[T8] = addu(g[V0], g[T7]);
        sw(m, g[T8], 0, g[A2]);
        g[T9] = lw(m, g[A0], 0x14);
        g[T0] = addu(g[T9], 1);
        sw(m, g[A0], 0x14, g[T0]);
    }
    g[V0] = 0;
}

/// `func_8008F950(bus, id, param)`: the same code as [`func_8008DD50`]
/// (the other of libaudio's `alAuxBusParam` / `alMainBusParam`, a
/// **guess**): on `id == 2` appends `param` to the array `[bus + 0x1C]` at
/// the count `[bus + 0x14]` (re-read and incremented). Returns `v0 = 0`.
///
/// Leaves `at = 2`, and `t6`..`t9`, `t0` on an add.
///
/// Domain: canonical `bus` (and the source array on an add) in RDRAM.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8008F950(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[AT] = 2;
    g[V0] = lw(m, g[A0], 0x1C);
    if g[A1] == g[AT] {
        g[T6] = lw(m, g[A0], 0x14);
        g[T7] = sll(g[T6], 2);
        g[T8] = addu(g[V0], g[T7]);
        sw(m, g[T8], 0, g[A2]);
        g[T9] = lw(m, g[A0], 0x14);
        g[T0] = addu(g[T9], 1);
        sw(m, g[A0], 0x14, g[T0]);
    }
    g[V0] = 0;
}

/// `func_8008FA60(f, id, param)` (**guess**: libaudio's `alSaveParam`):
/// `id == 1` (`AL_FILTER_SET_SOURCE`) stores `[f] = param`; `id == 6` stores
/// `[f + 0x14] = param` (the output buffer, by shape); anything else
/// nothing (whole-register compares). Returns `v0 = 0`.
///
/// Leaves `at` = the last constant compared (1 or 6).
///
/// Domain: canonical `f` in RDRAM.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8008FA60(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[AT] = 1;
    g[V0] = 0;
    if g[A1] == g[AT] {
        sw(m, g[A0], 0, g[A2]);
        return;
    }
    g[AT] = 6;
    if g[A1] == g[AT] {
        sw(m, g[A0], 0x14, g[A2]);
    }
    g[V0] = 0;
}

/// `func_8008FB20(q, type)` (by shape libaudio's `alEvtqFlushType`): with
/// interrupts masked (`osSetIntMask(1)`, the old mask saved in the frame
/// and restored at the end), for each event item `n` of the allocation
/// list from `[q + 8]`, `next = [n]` read first: if the halfword `h[n +
/// 0xC]` (the event type, signed) equals `type` (the low halfword of `a1`,
/// sign-extended), the next item's delta `[next + 8] += [n + 8]` (if `next`
/// is nonzero), [`func_80088020`]`(n)` (`alUnlink`) and
/// [`func_80088050`]`(n, q)` (`alLink` onto the free list at `q`).
///
/// Frame (`sp - 0x40`): `ra`, `s3`, `s2`, `s1`, `s0` at `+0x24..+0x14`,
/// restored sign-extended (`s2 = q`, `s3 = type`, `s0`/`s1` the walk); `a1`
/// spilled to its home slot `+0x44`, the old mask to `+0x2C`. Leaves `t6 =
/// type`, `t7` the last type read, `t8`..`t0` from the last delta, `a0` the
/// mask, and the callees' registers.
///
/// Domain: [`crate::imports::func_80090500`]'s (a double); a finite list
/// in RDRAM, the callees' domains.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8008FB20(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x40i64) as u64);
    sw(m, g[SP], 0x20, g[S3]);
    g[S3] = sll(g[A1], 16);
    sw(m, g[SP], 0x1C, g[S2]);
    g[S2] = g[A0];
    g[T6] = sra(g[S3], 16);
    sw(m, g[SP], 0x24, g[RA]);
    g[S3] = g[T6];
    sw(m, g[SP], 0x18, g[S1]);
    sw(m, g[SP], 0x14, g[S0]);
    sw(m, g[SP], 0x44, g[A1]);
    g[A0] = 1;
    call(imports::func_80090500, m, ctx);
    let g = &mut ctx.gpr;
    sw(m, g[SP], 0x2C, g[V0]);
    g[S0] = lw(m, g[S2], 8);
    loop {
        let g = &mut ctx.gpr;
        if g[S0] == 0 {
            break;
        }
        g[T7] = lh(m, g[S0], 0xC);
        g[S1] = lw(m, g[S0], 0);
        if g[S3] == g[T7] {
            if g[S1] != 0 {
                g[T8] = lw(m, g[S1], 8);
                g[T9] = lw(m, g[S0], 8);
                g[T0] = addu(g[T8], g[T9]);
                sw(m, g[S1], 8, g[T0]);
            }
            g[A0] = g[S0];
            call(imports::func_80088020, m, ctx);
            let g = &mut ctx.gpr;
            g[A0] = g[S0];
            g[A1] = g[S2];
            call(imports::func_80088050, m, ctx);
        }
        let g = &mut ctx.gpr;
        g[S0] = g[S1];
    }
    let g = &mut ctx.gpr;
    g[A0] = lw(m, g[SP], 0x2C);
    call(imports::func_80090500, m, ctx);
    let g = &mut ctx.gpr;
    g[RA] = lw(m, g[SP], 0x24);
    g[S0] = lw(m, g[SP], 0x14);
    g[S1] = lw(m, g[SP], 0x18);
    g[S2] = lw(m, g[SP], 0x1C);
    g[S3] = lw(m, g[SP], 0x20);
    g[SP] = addu(g[SP], 0x40);
}

/// `func_8008FBCC(q)` (by shape libaudio's `alEvtqFlush`): with interrupts
/// masked (`osSetIntMask(1)`, the old mask saved in the frame and restored
/// at the end), every event item `n` of the allocation list from `[q + 8]`
/// (`next = [n]` read first) goes back to the free list:
/// [`func_80088020`]`(n)` (`alUnlink`), [`func_80088050`]`(n, q)`
/// (`alLink`). The deltas are left as they are.
///
/// Frame (`sp - 0x38`): `ra`, `s2`, `s1`, `s0` at `+0x24..+0x18`, restored
/// sign-extended (`s2 = q`, `s0`/`s1` the walk); the old mask at `+0x2C`.
/// Leaves `a0` the mask and the callees' registers.
///
/// Domain: [`crate::imports::func_80090500`]'s (a double); a finite list
/// in RDRAM, the callees' domains.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8008FBCC(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x38i64) as u64);
    sw(m, g[SP], 0x20, g[S2]);
    g[S2] = g[A0];
    sw(m, g[SP], 0x24, g[RA]);
    sw(m, g[SP], 0x1C, g[S1]);
    sw(m, g[SP], 0x18, g[S0]);
    g[A0] = 1;
    call(imports::func_80090500, m, ctx);
    let g = &mut ctx.gpr;
    sw(m, g[SP], 0x2C, g[V0]);
    g[S0] = lw(m, g[S2], 8);
    loop {
        let g = &mut ctx.gpr;
        if g[S0] == 0 {
            break;
        }
        g[S1] = lw(m, g[S0], 0);
        g[A0] = g[S0];
        call(imports::func_80088020, m, ctx);
        let g = &mut ctx.gpr;
        g[A0] = g[S0];
        g[A1] = g[S2];
        call(imports::func_80088050, m, ctx);
        let g = &mut ctx.gpr;
        g[S0] = g[S1];
    }
    let g = &mut ctx.gpr;
    g[A0] = lw(m, g[SP], 0x2C);
    call(imports::func_80090500, m, ctx);
    let g = &mut ctx.gpr;
    g[RA] = lw(m, g[SP], 0x24);
    g[S0] = lw(m, g[SP], 0x18);
    g[S1] = lw(m, g[SP], 0x1C);
    g[S2] = lw(m, g[SP], 0x20);
    g[SP] = addu(g[SP], 0x38);
}

/// `func_8008FC3C(q, evt, delta)` (by shape libaudio's `alEvtqPostEvent`):
/// with interrupts masked (`osSetIntMask(1)`, the old mask restored at the
/// end), takes the first item of the free list `[q]`; with none, only the
/// mask is restored. Otherwise [`func_80088020`]`(item)` (`alUnlink`),
/// [`func_80096710`]`(evt, item + 0xC, 16)` (`alCopy` of the event), and
/// the item goes into the allocation list at `q + 8`, whose items keep
/// their time as deltas: walking `node` from `q + 8` with `d = delta`, if
/// `node`'s next is 0 the item's delta `[item + 8]` becomes `d`, or 0 if
/// `delta` was `0x7FFFFFFF` (`AL_EVTQ_END`), and it is linked after `node`;
/// if `d < [next + 8]` (signed) it gets `d`, the next item's delta drops by
/// `d`, and it is linked after `node` ([`func_80088050`], `alLink`);
/// otherwise `d -= [next + 8]` (wrapping) and the walk moves to `next`.
///
/// Frame (`sp - 0x30`): `ra` at `+0x14` (restored sign-extended), the old
/// mask at `+0x1C`, the end flag (0, or -1 for `AL_EVTQ_END`) at `+0x20`,
/// the item at `+0x2C`; `q`, `evt` and `delta` spilled to their home slots
/// `+0x30`, `+0x34`, `+0x38`. Leaves `t0` the item, `t8` the flag, `a3` the
/// delta left, `v0`, `v1`, `a2`, `at`, `t1`, `t9`, `t7` from the walk, `t6 =
/// q`, and the callees' registers.
///
/// Domain: [`crate::imports::func_80090500`]'s (a double); `q` canonical
/// and not -8 (the walk's null test on `q + 8`), finite lists in RDRAM, the
/// callees' domains.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8008FC3C(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x30i64) as u64);
    sw(m, g[SP], 0x14, g[RA]);
    sw(m, g[SP], 0x30, g[A0]);
    sw(m, g[SP], 0x34, g[A1]);
    sw(m, g[SP], 0x20, 0);
    g[A0] = 1;
    sw(m, g[SP], 0x38, g[A2]);
    call(imports::func_80090500, m, ctx);
    let g = &mut ctx.gpr;
    g[T6] = lw(m, g[SP], 0x30);
    g[A3] = lw(m, g[SP], 0x38);
    g[A1] = g[V0];
    g[T0] = lw(m, g[T6], 0);
    g[A0] = g[T0];
    if g[T0] == 0 {
        g[A0] = g[V0];
        call(imports::func_80090500, m, ctx);
    } else {
        sw(m, g[SP], 0x1C, g[A1]);
        sw(m, g[SP], 0x38, g[A3]);
        sw(m, g[SP], 0x2C, g[T0]);
        call(imports::func_80088020, m, ctx);
        let g = &mut ctx.gpr;
        g[T0] = lw(m, g[SP], 0x2C);
        g[A0] = lw(m, g[SP], 0x34);
        g[A2] = 0x10;
        g[A1] = addu(g[T0], 0xC);
        call(imports::func_80096710, m, ctx);
        let g = &mut ctx.gpr;
        g[A3] = lw(m, g[SP], 0x38);
        g[AT] = li(0x7FFF_FFFF);
        g[T0] = lw(m, g[SP], 0x2C);
        if g[A3] == g[AT] {
            g[T7] = u64::MAX;
            sw(m, g[SP], 0x20, g[T7]);
        }
        g[V0] = lw(m, g[SP], 0x30);
        g[AT] = (-8i64) as u64;
        g[T8] = lw(m, g[SP], 0x20);
        g[A1] = addu(g[V0], 8);
        if g[V0] != g[AT] {
            loop {
                let g = &mut ctx.gpr;
                g[V0] = lw(m, g[A1], 0);
                if g[V0] == 0 {
                    if g[T8] == 0 {
                        sw(m, g[T0], 8, g[A3]);
                    } else {
                        sw(m, g[T0], 8, 0);
                    }
                    g[A0] = g[T0];
                    call(imports::func_80088050, m, ctx);
                    break;
                }
                g[V1] = lw(m, g[V0], 8);
                g[A2] = g[V0];
                g[AT] = slt(g[A3], g[V1]);
                if g[AT] != 0 {
                    sw(m, g[T0], 8, g[A3]);
                    g[T9] = lw(m, g[A2], 8);
                    g[A0] = g[T0];
                    g[T1] = subu(g[T9], g[A3]);
                    sw(m, g[A2], 8, g[T1]);
                    call(imports::func_80088050, m, ctx);
                    break;
                }
                g[A1] = g[V0];
                g[A3] = subu(g[A3], g[V1]);
                if g[V0] == 0 {
                    break;
                }
            }
        }
        let g = &mut ctx.gpr;
        g[A0] = lw(m, g[SP], 0x1C);
        call(imports::func_80090500, m, ctx);
    }
    let g = &mut ctx.gpr;
    g[RA] = lw(m, g[SP], 0x14);
    g[SP] = addu(g[SP], 0x30);
}

/// `func_8008FD60(q, evt)` (by shape libaudio's `alEvtqNextEvent`): with
/// interrupts masked (`osSetIntMask(1)`, the old mask restored at the end),
/// takes the first item of the allocation list `[q + 8]`:
/// [`func_80088020`]`(item)` (`alUnlink`), [`func_80096710`]`(item + 0xC,
/// evt, 16)` (`alCopy` of its event), [`func_80088050`]`(item, q)` (`alLink`
/// onto the free list), and returns its delta `[item + 8]` (read after the
/// link). With none, the halfword `[evt] = -1` (the event type) and it
/// returns 0.
///
/// Frame (`sp - 0x30`): `ra`, `s0` at `+0x1C`, `+0x18` (restored
/// sign-extended; `s0` is the item), the old mask at `+0x24`, the result at
/// `+0x28`; `q` and `evt` spilled to their home slots `+0x30`, `+0x34`.
/// Leaves `v1` the result, `a0` the old mask, `t6 = q`, `t8 = evt`, `t7 =
/// -1` on an empty list, and the callees' registers.
///
/// Domain: [`crate::imports::func_80090500`]'s (a double); canonical `q`
/// and `evt` in RDRAM, the callees' domains.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8008FD60(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x30i64) as u64);
    sw(m, g[SP], 0x1C, g[RA]);
    sw(m, g[SP], 0x30, g[A0]);
    sw(m, g[SP], 0x18, g[S0]);
    sw(m, g[SP], 0x34, g[A1]);
    g[A0] = 1;
    call(imports::func_80090500, m, ctx);
    let g = &mut ctx.gpr;
    g[T6] = lw(m, g[SP], 0x30);
    sw(m, g[SP], 0x24, g[V0]);
    g[T8] = lw(m, g[SP], 0x34);
    g[S0] = lw(m, g[T6], 8);
    g[V1] = 0;
    if g[S0] == 0 {
        g[T7] = u64::MAX;
        sh(m, g[T8], 0, g[T7]);
    } else {
        g[A0] = g[S0];
        call(imports::func_80088020, m, ctx);
        let g = &mut ctx.gpr;
        g[A0] = addu(g[S0], 0xC);
        g[A1] = lw(m, g[SP], 0x34);
        g[A2] = 0x10;
        call(imports::func_80096710, m, ctx);
        let g = &mut ctx.gpr;
        g[A0] = g[S0];
        g[A1] = lw(m, g[SP], 0x30);
        call(imports::func_80088050, m, ctx);
        let g = &mut ctx.gpr;
        g[V1] = lw(m, g[S0], 8);
    }
    let g = &mut ctx.gpr;
    g[A0] = lw(m, g[SP], 0x24);
    sw(m, g[SP], 0x28, g[V1]);
    call(imports::func_80090500, m, ctx);
    let g = &mut ctx.gpr;
    g[RA] = lw(m, g[SP], 0x1C);
    g[V0] = lw(m, g[SP], 0x28);
    g[S0] = lw(m, g[SP], 0x18);
    g[SP] = addu(g[SP], 0x30);
}

/// `func_8008FDEC(q, items, n)` (by shape libaudio's `alEvtqNew`): the
/// event queue's words `+0x10` (`eventCount`), `+8`, `+0xC` (the
/// allocation list), `+0`, `+4` (the free list) become 0, in that order,
/// then each of the `n` (signed) items of 0x1C bytes from `items` is linked
/// onto the free list ([`func_80088050`]`(item, q)`).
///
/// Frame (`sp - 0x28`): `ra`, `s3`..`s0` at `+0x24..+0x14`, restored
/// sign-extended (`s2 = q`, `s3 = n`, `s1` the item, `s0` the count).
///
/// Domain: canonical `n`, the items in RDRAM, the callee's domain.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8008FDEC(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x28i64) as u64);
    sw(m, g[SP], 0x20, g[S3]);
    sw(m, g[SP], 0x1C, g[S2]);
    sw(m, g[SP], 0x14, g[S0]);
    sw(m, g[SP], 0x24, g[RA]);
    sw(m, g[SP], 0x18, g[S1]);
    g[S2] = g[A0];
    g[S3] = g[A2];
    sw(m, g[A0], 0x10, 0);
    sw(m, g[A0], 8, 0);
    sw(m, g[A0], 0xC, 0);
    sw(m, g[A0], 0, 0);
    sw(m, g[A0], 4, 0);
    g[S0] = 0;
    if (g[A2] as i64) > 0 {
        g[S1] = g[A1];
        loop {
            let g = &mut ctx.gpr;
            g[A0] = g[S1];
            g[A1] = g[S2];
            call(imports::func_80088050, m, ctx);
            let g = &mut ctx.gpr;
            g[S0] = addu(g[S0], 1);
            g[S1] = addu(g[S1], 0x1C);
            if g[S0] == g[S3] {
                break;
            }
        }
    }
    let g = &mut ctx.gpr;
    g[RA] = lw(m, g[SP], 0x24);
    g[S0] = lw(m, g[SP], 0x14);
    g[S1] = lw(m, g[SP], 0x18);
    g[S2] = lw(m, g[SP], 0x1C);
    g[S3] = lw(m, g[SP], 0x20);
    g[SP] = addu(g[SP], 0x28);
}

/// `func_8008FE60(s, p)` (by shape libaudio's `alSynAddPlayer`): with
/// interrupts masked (`osSetIntMask(1)`, restored after), the player `p` is
/// pushed on the synthesizer's list: `[p + 0x10] = [s + 0x20]` (its samples
/// left from the current samples), `[p] = [s]`, `[s] = p`, in that order.
///
/// Frame (`sp - 0x18`): `ra` at `+0x14`; `s` and `p` spilled to their home
/// slots `+0x18`, `+0x1C` and re-read sign-extended. Leaves `a2 = s`, `a1 =
/// p`, `a0` the old mask, `t6`, `t7` the words copied, and the double's
/// registers.
///
/// Domain: [`crate::imports::func_80090500`]'s (a double); `s` and `p` in
/// RDRAM.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8008FE60(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x18i64) as u64);
    sw(m, g[SP], 0x14, g[RA]);
    g[A2] = g[A0];
    sw(m, g[SP], 0x18, g[A2]);
    g[A0] = 1;
    sw(m, g[SP], 0x1C, g[A1]);
    call(imports::func_80090500, m, ctx);
    let g = &mut ctx.gpr;
    g[A2] = lw(m, g[SP], 0x18);
    g[A1] = lw(m, g[SP], 0x1C);
    g[A0] = g[V0];
    g[T6] = lw(m, g[A2], 0x20);
    sw(m, g[A1], 0x10, g[T6]);
    g[T7] = lw(m, g[A2], 0);
    sw(m, g[A1], 0, g[T7]);
    sw(m, g[A2], 0, g[A1]);
    call(imports::func_80090500, m, ctx);
    let g = &mut ctx.gpr;
    g[RA] = lw(m, g[SP], 0x14);
    g[SP] = addu(g[SP], 0x18);
}

/// `func_8008FEB0(drvr, out, pri)` (by shape libaudio's `_allocPVoice`;
/// `pri` the low halfword of `a2`, signed): takes the first voice of the
/// lame list `[drvr + 0x14]`, else of the free list `[drvr + 4]`, stores it
/// to `[out]`, unlinks it ([`func_80088020`]) and links it onto the
/// allocation list at `drvr + 0xC` ([`func_80088050`]); returns `v0 = 0`.
/// With both empty, it walks the allocation list from `[drvr + 0xC]`: each
/// voice `pv` whose virtual voice's priority (`h[[pv + 8] + 0x16]`) is not
/// above `pri` and whose `offset` (`[pv + 0xD8]`) is 0 is stored to `[out]`
/// and lowers `pri` to that priority; returns `v0 = 1` if any was (a voice
/// to steal), else 0.
///
/// Frame (`sp - 0x28`): `ra` at `+0x14`; `a2` spilled to its home slot
/// `+0x30`; `drvr`, the voice and the result kept at `+0x28`, `+0x24`,
/// `+0x1C` across the calls. Leaves `v1` the result, `a2`, `a3`, `t0`, `t6`,
/// `t8`..`t2`, `at` from the walk and the callees' registers.
///
/// Domain: finite lists in RDRAM, the callees' domains.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8008FEB0(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    'b_8008FF84: {
        g[SP] = addu(g[SP], (-0x28i64) as u64);
        sw(m, g[SP], 0x14, g[RA]);
        sw(m, g[SP], 0x30, g[A2]);
        g[A3] = lw(m, g[A0], 0x14);
        g[T6] = sll(g[A2], 16);
        g[A2] = sra(g[T6], 16);
        g[T0] = g[A0];
        g[V1] = 0;
        if g[A3] == 0 {
            g[A3] = lw(m, g[T0], 4);
            g[A0] = g[A3];
            if g[A3] == 0 {
                g[A3] = lw(m, g[T0], 0xC);
                if g[A3] == 0 {
                    break 'b_8008FF84;
                }
                g[T8] = lw(m, g[A3], 8);
                loop {
                    g[T9] = lh(m, g[T8], 0x16);
                    g[AT] = slt(g[A2], g[T9]);
                    if g[AT] != 0 {
                        g[A3] = lw(m, g[A3], 0);
                    } else {
                        g[T1] = lw(m, g[A3], 0xD8);
                        if g[T1] != 0 {
                            g[A3] = lw(m, g[A3], 0);
                        } else {
                            sw(m, g[A1], 0, g[A3]);
                            g[T2] = lw(m, g[A3], 8);
                            g[V1] = 1;
                            g[A2] = lh(m, g[T2], 0x16);
                            g[A3] = lw(m, g[A3], 0);
                        }
                    }
                    if g[A3] == 0 {
                        break;
                    }
                    g[T8] = lw(m, g[A3], 8);
                }
                break 'b_8008FF84;
            }
            sw(m, g[A1], 0, g[A3]);
            sw(m, g[SP], 0x28, g[T0]);
            sw(m, g[SP], 0x24, g[A3]);
            sw(m, g[SP], 0x1C, g[V1]);
            call(imports::func_80088020, m, ctx);
            let g = &mut ctx.gpr;
            g[T0] = lw(m, g[SP], 0x28);
            g[A0] = lw(m, g[SP], 0x24);
            g[A1] = addu(g[T0], 0xC);
            call(imports::func_80088050, m, ctx);
            let g = &mut ctx.gpr;
            g[V1] = lw(m, g[SP], 0x1C);
        } else {
            sw(m, g[A1], 0, g[A3]);
            sw(m, g[SP], 0x28, g[T0]);
            sw(m, g[SP], 0x24, g[A3]);
            sw(m, g[SP], 0x1C, 0);
            g[A0] = g[A3];
            call(imports::func_80088020, m, ctx);
            let g = &mut ctx.gpr;
            g[T0] = lw(m, g[SP], 0x28);
            g[A0] = lw(m, g[SP], 0x24);
            g[A1] = addu(g[T0], 0xC);
            call(imports::func_80088050, m, ctx);
            let g = &mut ctx.gpr;
            g[V1] = lw(m, g[SP], 0x1C);
        }
    }
    let g = &mut ctx.gpr;
    g[RA] = lw(m, g[SP], 0x14);
    g[SP] = addu(g[SP], 0x28);
    g[V0] = g[V1];
}

/// `func_8009094C(channel)` (by shape libultra's
/// `__osPfsRequestOneChannel`): `__osContLastCmd` (the byte `0x80149CB0`)
/// `= 0`, the status word of `__osPfsPifRam` (`0x8014D720 + 0x3C`) `= 1`,
/// then from `0x8014D720`: `channel` zero bytes (`CONT_CMD_SKIP_CHNL`;
/// signed, none unless positive; `channel & 3` one at a time, then four per
/// step), the 6-byte request `01 03 00 FF FF FF` (built in the frame, its
/// first word stored with `swl`/`swr`, so at any alignment) and `0xFE`.
///
/// QUIRK: for `channel` 1..3 (only the single-byte loop) `v1` ends at
/// `channel + 4` (a delay slot on the taken exit), otherwise `channel` (0
/// if not positive).
///
/// Frame (`sp - 0x18`): the request at `+0xC..+0x11`. Leaves `a1 = a2 =
/// channel & 3` (if positive), `v0` the `0xFE` byte's address, `at` the
/// request's byte 4, `t2 = sp + 0xC`, `t4`, `t5 = 0xFE`, and `t6`..`t9`,
/// `t0`, `t1` the record's constants.
///
/// Domain: canonical `sp` and `channel`, the bytes written in RDRAM.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8009094C(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[A1] = li(0x8015_0000);
    g[AT] = li(0x8015_0000);
    g[V0] = addu(g[A1], (-0x28E0i64) as u64);
    sb(m, g[AT], -0x6350, 0);
    g[T6] = 1;
    g[SP] = addu(g[SP], (-0x18i64) as u64);
    sw(m, g[V0], 0x3C, g[T6]);
    g[T7] = 1;
    g[T8] = 3;
    g[T9] = 0xFF;
    g[T0] = 0xFF;
    g[T1] = 0xFF;
    sb(m, g[SP], 0xC, g[T7]);
    sb(m, g[SP], 0xD, g[T8]);
    sb(m, g[SP], 0xE, 0);
    sb(m, g[SP], 0xF, g[T9]);
    sb(m, g[SP], 0x10, g[T0]);
    sb(m, g[SP], 0x11, g[T1]);
    g[V1] = 0;
    'b_800909D8: {
        if (g[A0] as i64) > 0 {
            g[A2] = g[A0] & 3;
            g[A1] = g[A2];
            if g[A2] != 0 {
                loop {
                    g[V1] = addu(g[V1], 1);
                    sb(m, g[V0], 0, 0);
                    g[V0] = addu(g[V0], 1);
                    if g[A1] == g[V1] {
                        break;
                    }
                }
                if g[V1] == g[A0] {
                    g[V1] = addu(g[V1], 4);
                    break 'b_800909D8;
                }
            }
            loop {
                g[V1] = addu(g[V1], 4);
                sb(m, g[V0], 1, 0);
                sb(m, g[V0], 2, 0);
                sb(m, g[V0], 3, 0);
                g[V0] = addu(g[V0], 4);
                sb(m, g[V0], -4, 0);
                if g[V1] == g[A0] {
                    break;
                }
            }
        }
    }
    g[T2] = addu(g[SP], 0xC);
    g[AT] = lw(m, g[T2], 0);
    g[T5] = 0xFE;
    g[V0] = addu(g[V0], 6);
    swl(m, g[V0], -6, g[AT]);
    swr(m, g[V0], -3, g[AT]);
    g[AT] = lbu(m, g[T2], 4);
    sb(m, g[V0], -2, g[AT]);
    g[T4] = lbu(m, g[T2], 5);
    sb(m, g[V0], 0, g[T5]);
    g[SP] = addu(g[SP], 0x18);
    sb(m, g[V0], -1, g[T4]);
}

/// `func_80090A0C(channel, data)` (by shape libultra's
/// `__osPfsGetOneChannelData`): reads the 6-byte status reply at
/// `0x8014D720 + channel` (`__osPfsPifRam`, `channel` signed, 0 unless
/// positive; the pointer stepped like [`func_8009094C`]'s) into the frame
/// (`lwl`/`lwr` and two bytes, so at any alignment); `data->errno` (the
/// byte `+3`) `= (rxsize & 0xC0) >> 4` with `rxsize` the reply's byte 1;
/// if that is 0 also the halfword `+0 = (byte 4 << 8) | byte 3` (type) and
/// the byte `+2` = byte 5 (status).
///
/// QUIRK: as [`func_8009094C`], `v1` ends at `channel + 4` for `channel`
/// 1..3.
///
/// Frame (`sp - 0x18`): the reply at `+0xC..+0x11`. Leaves `v0` the reply's
/// address, `a2 = a3 = channel & 3` (if positive), `at` the reply's byte 4,
/// `t6`, `t8`..`t2` (and `t3`..`t5`, `t7` with a zero errno).
///
/// Domain: canonical `sp`, `data` and `channel`, the bytes in RDRAM.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80090A0C(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[V0] = li(0x8015_0000);
    g[SP] = addu(g[SP], (-0x18i64) as u64);
    g[V0] = addu(g[V0], (-0x28E0i64) as u64);
    g[V1] = 0;
    'b_80090A48: {
        if (g[A0] as i64) > 0 {
            g[A3] = g[A0] & 3;
            g[A2] = g[A3];
            if g[A3] != 0 {
                loop {
                    g[V1] = addu(g[V1], 1);
                    g[V0] = addu(g[V0], 1);
                    if g[A2] == g[V1] {
                        break;
                    }
                }
                if g[V1] == g[A0] {
                    g[V1] = addu(g[V1], 4);
                    break 'b_80090A48;
                }
            }
            loop {
                g[V1] = addu(g[V1], 4);
                g[V0] = addu(g[V0], 4);
                if g[V1] == g[A0] {
                    break;
                }
            }
        }
    }
    g[AT] = lwl(m, g[AT], g[V0], 0);
    g[AT] = lwr(m, g[AT], g[V0], 3);
    g[T6] = addu(g[SP], 0xC);
    sw(m, g[T6], 0, g[AT]);
    g[AT] = lbu(m, g[V0], 4);
    sb(m, g[T6], 4, g[AT]);
    g[T8] = lbu(m, g[V0], 5);
    sb(m, g[T6], 5, g[T8]);
    g[T9] = lbu(m, g[SP], 0xD);
    g[T0] = g[T9] & 0xC0;
    g[T1] = sra(g[T0], 4);
    g[T2] = g[T1] & 0xFF;
    sb(m, g[A1], 3, g[T1]);
    if g[T2] == 0 {
        g[T3] = lbu(m, g[SP], 0x10);
        g[T5] = lbu(m, g[SP], 0xF);
        g[T4] = sll(g[T3], 8);
        g[T7] = g[T4] | g[T5];
        sh(m, g[A1], 0, g[T7]);
        g[T6] = lbu(m, g[SP], 0x11);
        sb(m, g[A1], 2, g[T6]);
    }
    g[SP] = addu(g[SP], 0x18);
}

/// `func_80090AB0(p, n)` (by shape libultra's `__osSumcalc`): `v0` = the
/// sum of the `n` bytes from `p` (`n` signed, 0 unless positive; `n & 3`
/// one at a time, then four per step), 32-bit wrapping, masked to 16 bits.
///
/// Leaves `v1` the whole sum, `t1` the result, `a2 = n` (0 if not
/// positive), `a0 = a3 = n & 3` (if positive), the last bytes in `t6`..`t0`.
///
/// Domain: canonical `p` and `n` (the loops end on whole-register
/// compares), the bytes in RDRAM.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80090AB0(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mem, ctx) = enter(rdram, ctx);
    let m = &mem;
    let g = &mut ctx.gpr;
    g[V1] = 0;
    g[V0] = g[A0];
    g[A2] = 0;
    'b_80090B18: {
        if (g[A1] as i64) > 0 {
            g[A3] = g[A1] & 3;
            g[A0] = g[A3];
            if g[A3] != 0 {
                loop {
                    g[T6] = lbu(m, g[V0], 0);
                    g[A2] = addu(g[A2], 1);
                    g[V0] = addu(g[V0], 1);
                    g[V1] = addu(g[V1], g[T6]);
                    if g[A0] == g[A2] {
                        break;
                    }
                }
                if g[A2] == g[A1] {
                    g[V0] = g[V1];
                    break 'b_80090B18;
                }
            }
            loop {
                g[T7] = lbu(m, g[V0], 0);
                g[T8] = lbu(m, g[V0], 1);
                g[T9] = lbu(m, g[V0], 2);
                g[V1] = addu(g[V1], g[T7]);
                g[T0] = lbu(m, g[V0], 3);
                g[V1] = addu(g[V1], g[T8]);
                g[A2] = addu(g[A2], 4);
                g[V1] = addu(g[V1], g[T9]);
                g[V0] = addu(g[V0], 4);
                g[V1] = addu(g[V1], g[T0]);
                if g[A2] == g[A1] {
                    break;
                }
            }
        }
        g[V0] = g[V1];
    }
    g[T1] = g[V0] & 0xFFFF;
    g[V0] = g[T1];
}

/// `func_80090B24(p, csum, icsum)` (by shape libultra's `__osIdCheckSum`):
/// the halfwords `[icsum] = 0`, `[csum] = 0`, then for each of the 14
/// halfwords `d` from `p`: `[csum] += d`, `[icsum] += !d` (each re-read and
/// stored in that order, 16-bit wrapping; the first `[csum]` is `0 + d`
/// without a re-read). Returns `v0 = 0`.
///
/// Leaves `a0 = 0x1C`, `v1 = 0x1C`, `a3 = p + 0x1C`, `t1`..`t3` the other
/// cursors, `t5 = !d` (64-bit), `t6`..`t9` from the last step.
///
/// Domain: canonical, 2-aligned pointers, the halfwords in RDRAM.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80090B24(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    sh(m, g[A2], 0, 0);
    sh(m, g[A1], 0, 0);
    g[V0] = lhu(m, g[A0], 0);
    g[A3] = addu(g[A0], 4);
    g[T1] = addu(g[A3], 2);
    g[T8] = addu(0, g[V0]);
    sh(m, g[A1], 0, g[T8]);
    g[T9] = lhu(m, g[A2], 0);
    g[T5] = !g[V0];
    g[T2] = addu(g[A3], 4);
    g[T6] = addu(g[T9], g[T5]);
    sh(m, g[A2], 0, g[T6]);
    g[T7] = lhu(m, g[A1], 0);
    g[V0] = lhu(m, g[A0], 2);
    g[A0] = 0x1C;
    g[T3] = addu(g[A3], 6);
    g[T8] = addu(g[T7], g[V0]);
    sh(m, g[A1], 0, g[T8]);
    g[T9] = lhu(m, g[A2], 0);
    g[T5] = !g[V0];
    g[V1] = 4;
    g[T6] = addu(g[T9], g[T5]);
    sh(m, g[A2], 0, g[T6]);
    loop {
        g[V0] = lhu(m, g[A3], 0);
        g[T7] = lhu(m, g[A1], 0);
        g[V1] = addu(g[V1], 8);
        g[T5] = !g[V0];
        g[T8] = addu(g[T7], g[V0]);
        sh(m, g[A1], 0, g[T8]);
        g[T9] = lhu(m, g[A2], 0);
        g[A3] = addu(g[A3], 8);
        g[T1] = addu(g[T1], 8);
        g[T6] = addu(g[T9], g[T5]);
        sh(m, g[A2], 0, g[T6]);
        g[T7] = lhu(m, g[A1], 0);
        g[V0] = lhu(m, g[T1], -8);
        g[T2] = addu(g[T2], 8);
        g[T3] = addu(g[T3], 8);
        g[T8] = addu(g[T7], g[V0]);
        sh(m, g[A1], 0, g[T8]);
        g[T9] = lhu(m, g[A2], 0);
        g[T5] = !g[V0];
        g[T6] = addu(g[T9], g[T5]);
        sh(m, g[A2], 0, g[T6]);
        g[T7] = lhu(m, g[A1], 0);
        g[V0] = lhu(m, g[T2], -8);
        g[T8] = addu(g[T7], g[V0]);
        sh(m, g[A1], 0, g[T8]);
        g[T9] = lhu(m, g[A2], 0);
        g[T5] = !g[V0];
        g[T6] = addu(g[T9], g[T5]);
        sh(m, g[A2], 0, g[T6]);
        g[T7] = lhu(m, g[A1], 0);
        g[V0] = lhu(m, g[T3], -8);
        g[T8] = addu(g[T7], g[V0]);
        sh(m, g[A1], 0, g[T8]);
        g[T9] = lhu(m, g[A2], 0);
        g[T5] = !g[V0];
        g[T6] = addu(g[T9], g[T5]);
        sh(m, g[A2], 0, g[T6]);
        if g[V1] == g[A0] {
            break;
        }
    }
    g[V0] = 0;
}

/// `func_80092250(src, dst, n)` (libultra's `bcopy`, by shape): copies `n`
/// bytes from `src` to `dst` and returns `v0 = dst`; nothing if `n` is 0
/// or `src == dst`. Forwards when `dst < src` or the ranges don't overlap,
/// backwards (from the ends) when `dst` lies inside `[src, src + n)`; the
/// address tests are signed (`slt`), as the source has them. With 16 bytes
/// or more and `src`, `dst` equally aligned mod 4: the bytes up to
/// alignment (`lb`/`lh`), then 32-byte, 16-byte and word blocks (all loads
/// of a block before its stores), then single bytes; otherwise single
/// bytes only.
///
/// Leaves `a3 = dst`, `a0`/`a1` past the copy (or at its start, going
/// backwards), `a2` what the block loops left for the byte loop (0 if
/// none), `at`, `v1` and the block registers `t0`..`t5` from the last
/// block or the loop's end.
///
/// Domain: canonical pointers (all KSEG0, so the signed tests order them),
/// `n` canonical, the bytes in RDRAM.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80092250(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    'b_800922C0: {
        g[A3] = g[A1];
        if g[A2] != 0 {
            g[AT] = slt(g[A1], g[A0]);
            if g[A0] != g[A1] {
                if g[AT] != 0 {
                    g[AT] = slt(g[A2], 0x10);
                } else {
                    g[V0] = addu(g[A0], g[A2]);
                    g[AT] = slt(g[A1], g[V0]);
                    if g[AT] != 0 {
                        g[AT] = slt(g[A2], 0x10);
                        g[A0] = addu(g[A0], g[A2]);
                        g[A1] = addu(g[A1], g[A2]);
                        if g[AT] == 0 {
                            g[V0] = g[A0] & 3;
                            g[V1] = g[A1] & 3;
                            if g[V0] == g[V1] {
                                g[AT] = 3;
                                if g[V0] != 0 {
                                    let c1 = g[V0] == g[AT];
                                    g[AT] = 2;
                                    if c1 {
                                        g[V0] = lb(m, g[A0], -1);
                                        g[V1] = lh(m, g[A0], -3);
                                        g[A0] = addu(g[A0], (-3i64) as u64);
                                        g[A1] = addu(g[A1], (-3i64) as u64);
                                        g[A2] = addu(g[A2], (-3i64) as u64);
                                        sb(m, g[A1], 2, g[V0]);
                                        sh(m, g[A1], 0, g[V1]);
                                    } else if g[V0] == g[AT] {
                                        g[V0] = lh(m, g[A0], -2);
                                        g[A0] = addu(g[A0], (-2i64) as u64);
                                        g[A1] = addu(g[A1], (-2i64) as u64);
                                        g[A2] = addu(g[A2], (-2i64) as u64);
                                        sh(m, g[A1], 0, g[V0]);
                                    } else {
                                        g[V0] = lb(m, g[A0], -1);
                                        g[A0] = addu(g[A0], u64::MAX);
                                        g[A1] = addu(g[A1], u64::MAX);
                                        g[A2] = addu(g[A2], u64::MAX);
                                        sb(m, g[A1], 0, g[V0]);
                                    }
                                }
                                loop {
                                    g[AT] = slt(g[A2], 0x20);
                                    if g[AT] != 0 {
                                        break;
                                    }
                                    g[V0] = lw(m, g[A0], -4);
                                    g[V1] = lw(m, g[A0], -8);
                                    g[T0] = lw(m, g[A0], -0xC);
                                    g[T1] = lw(m, g[A0], -0x10);
                                    g[T2] = lw(m, g[A0], -0x14);
                                    g[T3] = lw(m, g[A0], -0x18);
                                    g[T4] = lw(m, g[A0], -0x1C);
                                    g[T5] = lw(m, g[A0], -0x20);
                                    g[A0] = addu(g[A0], (-0x20i64) as u64);
                                    g[A1] = addu(g[A1], (-0x20i64) as u64);
                                    g[A2] = addu(g[A2], (-0x20i64) as u64);
                                    sw(m, g[A1], 0x1C, g[V0]);
                                    sw(m, g[A1], 0x18, g[V1]);
                                    sw(m, g[A1], 0x14, g[T0]);
                                    sw(m, g[A1], 0x10, g[T1]);
                                    sw(m, g[A1], 0xC, g[T2]);
                                    sw(m, g[A1], 8, g[T3]);
                                    sw(m, g[A1], 4, g[T4]);
                                    sw(m, g[A1], 0, g[T5]);
                                }
                                g[AT] = slt(g[A2], 0x10);
                                loop {
                                    if g[AT] != 0 {
                                        break;
                                    }
                                    g[V0] = lw(m, g[A0], -4);
                                    g[V1] = lw(m, g[A0], -8);
                                    g[T0] = lw(m, g[A0], -0xC);
                                    g[T1] = lw(m, g[A0], -0x10);
                                    g[A0] = addu(g[A0], (-0x10i64) as u64);
                                    g[A1] = addu(g[A1], (-0x10i64) as u64);
                                    g[A2] = addu(g[A2], (-0x10i64) as u64);
                                    sw(m, g[A1], 0xC, g[V0]);
                                    sw(m, g[A1], 8, g[V1]);
                                    sw(m, g[A1], 4, g[T0]);
                                    sw(m, g[A1], 0, g[T1]);
                                    g[AT] = slt(g[A2], 0x10);
                                }
                                g[AT] = slt(g[A2], 4);
                                loop {
                                    if g[AT] != 0 {
                                        break;
                                    }
                                    g[V0] = lw(m, g[A0], -4);
                                    g[A0] = addu(g[A0], (-4i64) as u64);
                                    g[A1] = addu(g[A1], (-4i64) as u64);
                                    g[A2] = addu(g[A2], (-4i64) as u64);
                                    sw(m, g[A1], 0, g[V0]);
                                    g[AT] = slt(g[A2], 4);
                                }
                            }
                        }
                        if g[A2] == 0 {
                            break 'b_800922C0;
                        }
                        g[A0] = addu(g[A0], u64::MAX);
                        g[A1] = addu(g[A1], u64::MAX);
                        g[V1] = subu(g[A0], g[A2]);
                        loop {
                            g[V0] = lb(m, g[A0], 0);
                            g[A0] = addu(g[A0], u64::MAX);
                            g[A1] = addu(g[A1], u64::MAX);
                            sb(m, g[A1], 1, g[V0]);
                            if g[A0] == g[V1] {
                                break;
                            }
                        }
                        g[V0] = g[A3];
                        return;
                    }
                    g[AT] = slt(g[A2], 0x10);
                }
                if g[AT] == 0 {
                    g[V0] = g[A0] & 3;
                    g[V1] = g[A1] & 3;
                    if g[V0] == g[V1] {
                        g[AT] = 1;
                        if g[V0] != 0 {
                            let c0 = g[V0] == g[AT];
                            g[AT] = 2;
                            if c0 {
                                g[V0] = lb(m, g[A0], 0);
                                g[V1] = lh(m, g[A0], 1);
                                g[A0] = addu(g[A0], 3);
                                g[A1] = addu(g[A1], 3);
                                g[A2] = addu(g[A2], (-3i64) as u64);
                                sb(m, g[A1], -3, g[V0]);
                                sh(m, g[A1], -2, g[V1]);
                            } else if g[V0] == g[AT] {
                                g[V0] = lh(m, g[A0], 0);
                                g[A0] = addu(g[A0], 2);
                                g[A1] = addu(g[A1], 2);
                                g[A2] = addu(g[A2], (-2i64) as u64);
                                sh(m, g[A1], -2, g[V0]);
                            } else {
                                g[V0] = lb(m, g[A0], 0);
                                g[A0] = addu(g[A0], 1);
                                g[A1] = addu(g[A1], 1);
                                g[A2] = addu(g[A2], u64::MAX);
                                sb(m, g[A1], -1, g[V0]);
                            }
                        }
                        loop {
                            g[AT] = slt(g[A2], 0x20);
                            if g[AT] != 0 {
                                break;
                            }
                            g[V0] = lw(m, g[A0], 0);
                            g[V1] = lw(m, g[A0], 4);
                            g[T0] = lw(m, g[A0], 8);
                            g[T1] = lw(m, g[A0], 0xC);
                            g[T2] = lw(m, g[A0], 0x10);
                            g[T3] = lw(m, g[A0], 0x14);
                            g[T4] = lw(m, g[A0], 0x18);
                            g[T5] = lw(m, g[A0], 0x1C);
                            g[A0] = addu(g[A0], 0x20);
                            g[A1] = addu(g[A1], 0x20);
                            g[A2] = addu(g[A2], (-0x20i64) as u64);
                            sw(m, g[A1], -0x20, g[V0]);
                            sw(m, g[A1], -0x1C, g[V1]);
                            sw(m, g[A1], -0x18, g[T0]);
                            sw(m, g[A1], -0x14, g[T1]);
                            sw(m, g[A1], -0x10, g[T2]);
                            sw(m, g[A1], -0xC, g[T3]);
                            sw(m, g[A1], -8, g[T4]);
                            sw(m, g[A1], -4, g[T5]);
                        }
                        g[AT] = slt(g[A2], 0x10);
                        loop {
                            if g[AT] != 0 {
                                break;
                            }
                            g[V0] = lw(m, g[A0], 0);
                            g[V1] = lw(m, g[A0], 4);
                            g[T0] = lw(m, g[A0], 8);
                            g[T1] = lw(m, g[A0], 0xC);
                            g[A0] = addu(g[A0], 0x10);
                            g[A1] = addu(g[A1], 0x10);
                            g[A2] = addu(g[A2], (-0x10i64) as u64);
                            sw(m, g[A1], -0x10, g[V0]);
                            sw(m, g[A1], -0xC, g[V1]);
                            sw(m, g[A1], -8, g[T0]);
                            sw(m, g[A1], -4, g[T1]);
                            g[AT] = slt(g[A2], 0x10);
                        }
                        g[AT] = slt(g[A2], 4);
                        loop {
                            if g[AT] != 0 {
                                break;
                            }
                            g[V0] = lw(m, g[A0], 0);
                            g[A0] = addu(g[A0], 4);
                            g[A1] = addu(g[A1], 4);
                            g[A2] = addu(g[A2], (-4i64) as u64);
                            sw(m, g[A1], -4, g[V0]);
                            g[AT] = slt(g[A2], 4);
                        }
                    }
                }
                if g[A2] != 0 {
                    g[V1] = addu(g[A0], g[A2]);
                    loop {
                        g[V0] = lb(m, g[A0], 0);
                        g[A0] = addu(g[A0], 1);
                        g[A1] = addu(g[A1], 1);
                        sb(m, g[A1], -1, g[V0]);
                        if g[A0] == g[V1] {
                            break;
                        }
                    }
                }
            }
        }
    }
    g[V0] = g[A3];
}

/// `func_80092850(p, n)` (libultra's `bzero`, by shape): clears `n` bytes
/// from `p`. Below 12 bytes (signed) a byte loop; otherwise a `swl` of zero
/// up to word alignment, 32-byte blocks of `sw`, words, then the bytes left.
///
/// Leaves `a0` past the cleared bytes, `a1` its end (or what is left),
/// `v1 = -p` (masked to the head's length on the block path), `a3`, `at`.
///
/// Domain: canonical `p` and `n`, the bytes in RDRAM.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80092850(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[AT] = slt(g[A1], 0xC);
    g[V1] = subu(0, g[A0]);
    if g[AT] == 0 {
        g[V1] = g[V1] & 3;
        g[A1] = subu(g[A1], g[V1]);
        if g[V1] != 0 {
            swl(m, g[A0], 0, 0);
            g[A0] = addu(g[A0], g[V1]);
        }
        g[AT] = (-0x20i64) as u64;
        g[A3] = g[A1] & g[AT];
        g[A1] = subu(g[A1], g[A3]);
        if g[A3] != 0 {
            g[A3] = addu(g[A3], g[A0]);
            loop {
                g[A0] = addu(g[A0], 0x20);
                sw(m, g[A0], -0x20, 0);
                sw(m, g[A0], -0x1C, 0);
                sw(m, g[A0], -0x18, 0);
                sw(m, g[A0], -0x14, 0);
                sw(m, g[A0], -0x10, 0);
                sw(m, g[A0], -0xC, 0);
                sw(m, g[A0], -8, 0);
                sw(m, g[A0], -4, 0);
                if g[A0] == g[A3] {
                    break;
                }
            }
        }
        g[AT] = (-4i64) as u64;
        g[A3] = g[A1] & g[AT];
        g[A1] = subu(g[A1], g[A3]);
        if g[A3] != 0 {
            g[A3] = addu(g[A3], g[A0]);
            loop {
                g[A0] = addu(g[A0], 4);
                sw(m, g[A0], -4, 0);
                if g[A0] == g[A3] {
                    break;
                }
            }
        }
    }
    if (g[A1] as i64) > 0 {
        g[A1] = addu(g[A1], g[A0]);
        loop {
            g[A0] = addu(g[A0], 1);
            sb(m, g[A0], -1, 0);
            if g[A0] == g[A1] {
                break;
            }
        }
    }
}

/// `func_80093A90(addr)` (libultra's `__osContAddressCrc`, by shape): the
/// 5-bit CRC of the low 11 bits of `addr` (Controller Pak addresses):
/// for each bit from 0x400 down, `crc <<= 1`, plus the bit, XOR 0x15 when
/// bit 5 comes out set; then five more zero bits; `v0 = crc & 0x1F`.
/// `addr` (the whole register) is spilled to its home slot `sp + 0`.
///
/// Leaves `a0 = addr & 0xFFFF`, `v1` the CRC before the mask, `v0`, and
/// `t0`..`t9` from the steps.
///
/// Domain: canonical `sp` in RDRAM.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80093A90(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    sw(m, g[SP], 0, g[A0]);
    g[T6] = g[A0] & 0xFFFF;
    g[A0] = g[T6];
    g[V1] = 0;
    g[V0] = 0x400;
    loop {
        g[T7] = sll(g[V1], 1);
        g[T8] = g[A0] & g[V0];
        g[V1] = g[T7];
        if g[T8] == 0 {
            g[T1] = g[V1] & 0x20;
            g[T2] = g[V1] ^ 0x15;
            if g[T1] != 0 {
                g[V1] = g[T2];
            }
        } else {
            g[T9] = g[T7] & 0x20;
            if g[T9] == 0 {
                g[V1] = addu(g[V1], 1);
            } else {
                g[V1] = g[T7] ^ 0x14;
            }
        }
        g[T3] = srl(g[V0], 1);
        g[V0] = g[T3];
        if g[T3] == 0 {
            break;
        }
    }
    g[T4] = sll(g[V1], 1);
    g[T5] = g[T4] & 0x20;
    g[V1] = g[T4];
    if g[T5] != 0 {
        g[V1] = g[T4] ^ 0x15;
    }
    g[T7] = sll(g[V1], 1);
    g[T8] = g[T7] & 0x20;
    g[V1] = g[T7];
    if g[T8] != 0 {
        g[V1] = g[T7] ^ 0x15;
    }
    g[T0] = sll(g[V1], 1);
    g[T1] = g[T0] & 0x20;
    g[V1] = g[T0];
    if g[T1] != 0 {
        g[V1] = g[T0] ^ 0x15;
    }
    g[T3] = sll(g[V1], 1);
    g[T4] = g[T3] & 0x20;
    g[V1] = g[T3];
    if g[T4] != 0 {
        g[V1] = g[T3] ^ 0x15;
    }
    g[T6] = sll(g[V1], 1);
    g[T7] = g[T6] & 0x20;
    g[V1] = g[T6];
    if g[T7] != 0 {
        g[V1] = g[T6] ^ 0x15;
    }
    g[V0] = g[V1];
    g[T9] = g[V0] & 0x1F;
    g[V0] = g[T9];
}

/// `func_80093B60(data)` (libultra's `__osContDataCrc`, by shape): the
/// 8-bit CRC of the 32 bytes at `data`, MSB first: `crc <<= 1`, plus the
/// bit, XOR 0x85 when bit 8 comes out set; then eight zero bits; `v0 = crc
/// & 0xFF`.
///
/// Leaves `a1 = data + 32`, `a0 = 0`, `a2` the last byte, `v1` the CRC
/// before the mask, `at = 0`, and `t0`..`t4`, `t6`..`t8` from the steps.
///
/// Domain: canonical `data` with 32 bytes in RDRAM.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80093B60(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mem, ctx) = enter(rdram, ctx);
    let m = &mem;
    let g = &mut ctx.gpr;
    g[A1] = g[A0];
    g[V1] = 0;
    g[V0] = 0x20;
    loop {
        g[A0] = 0x80;
        g[A2] = lbu(m, g[A1], 0);
        loop {
            g[T6] = sll(g[V1], 1);
            g[T7] = g[A2] & g[A0];
            g[V1] = g[T6];
            if g[T7] == 0 {
                g[T0] = g[V1] & 0x100;
                g[T1] = g[V1] ^ 0x85;
                if g[T0] != 0 {
                    g[V1] = g[T1];
                }
            } else {
                g[T8] = g[T6] & 0x100;
                if g[T8] == 0 {
                    g[V1] = addu(g[V1], 1);
                } else {
                    g[V1] = g[T6] ^ 0x84;
                }
            }
            g[T2] = srl(g[A0], 1);
            g[A0] = g[T2];
            if g[T2] == 0 {
                break;
            }
        }
        g[V0] = addu(g[V0], u64::MAX);
        g[A1] = addu(g[A1], 1);
        if g[V0] == 0 {
            break;
        }
    }
    g[T3] = sll(g[V1], 1);
    loop {
        g[T4] = g[T3] & 0x100;
        g[V1] = g[T3];
        if g[T4] != 0 {
            g[V1] = g[T3] ^ 0x85;
        }
        g[V0] = addu(g[V0], 1);
        g[AT] = sltu(g[V0], 8);
        if g[AT] == 0 {
            break;
        }
        g[T3] = sll(g[V1], 1);
    }
    g[V0] = g[V1] & 0xFF;
}

/// `func_80093C00(sr)` (libultra's `__osSetSR`): `Status = sr` through
/// the runtime hook (NOTES.md, "CP0 Status"; the low word is kept).
///
/// Domain: `sr` leaving the FR bit as it is (a change traps).
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80093C00(rdram: *mut u8, ctx: *mut RecompContext) {
    let (_mem, ctx) = enter(rdram, ctx);
    let sr = ctx.gpr[A0];
    imports::runtime::cop0_status_write(ctx, sr);
}

/// `func_80093C10()` (libultra's `__osGetSR`): `v0 = Status`, read through
/// the runtime hook (sign-extended).
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80093C10(rdram: *mut u8, ctx: *mut RecompContext) {
    let (_mem, ctx) = enter(rdram, ctx);
    ctx.gpr[V0] = imports::runtime::cop0_status_read(ctx);
}

/// `func_80093DB0()` (libultra's `__osTimerServicesInit`, by shape): the
/// 64-bit `__osCurrentTime` (`0x8014C510`, low word first), the words
/// `0x8014C518` and `0x8014C51C` (`__osBaseCounter`, `__osViIntrCount`)
/// become 0, and the timer list head `t = [0x800A7FC0]` (`__osTimerList`,
/// re-read before each group) becomes an empty circular list: `t->prev =
/// t`, `t->next = t->prev` (re-read), `t->value` (`+0x10`) `= 0`, then
/// `t->interval` (`+8`) `= t->value` (re-read), `t->mq = t->msg = 0`
/// (`+0x18`, `+0x1C`).
///
/// Leaves `at = 0x80150000`, `t0` the head's prev, `t1`, `t4`, `t5`, `t8`,
/// `t9` the head, `t2 = t3 = 0`, `t6`, `t7` the value's words.
///
/// Domain: the head pointer and the record in RDRAM.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80093DB0(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[AT] = li(0x8015_0000);
    g[T6] = 0;
    g[T7] = 0;
    sw(m, g[AT], -0x3AEC, g[T7]);
    sw(m, g[AT], -0x3AF0, g[T6]);
    g[AT] = li(0x8015_0000);
    g[T8] = li(0x800A_0000);
    g[T8] = lw(m, g[T8], 0x7FC0);
    sw(m, g[AT], -0x3AE8, 0);
    g[AT] = li(0x8015_0000);
    sw(m, g[AT], -0x3AE4, 0);
    g[T9] = li(0x800A_0000);
    sw(m, g[T8], 4, g[T8]);
    g[T9] = lw(m, g[T9], 0x7FC0);
    g[T1] = li(0x800A_0000);
    g[T2] = 0;
    g[T0] = lw(m, g[T9], 4);
    g[T3] = 0;
    g[T4] = li(0x800A_0000);
    sw(m, g[T9], 0, g[T0]);
    g[T1] = lw(m, g[T1], 0x7FC0);
    g[T5] = li(0x800A_0000);
    g[T8] = li(0x800A_0000);
    sw(m, g[T1], 0x10, g[T2]);
    sw(m, g[T1], 0x14, g[T3]);
    g[T4] = lw(m, g[T4], 0x7FC0);
    g[T6] = lw(m, g[T4], 0x10);
    g[T7] = lw(m, g[T4], 0x14);
    sw(m, g[T4], 8, g[T6]);
    sw(m, g[T4], 0xC, g[T7]);
    g[T5] = lw(m, g[T5], 0x7FC0);
    sw(m, g[T5], 0x18, 0);
    g[T8] = lw(m, g[T8], 0x7FC0);
    sw(m, g[T8], 0x1C, 0);
}

/// `func_80094028(t)` (by shape libultra's `__osInsertTimer`): with
/// interrupts disabled ([`func_8008CA80`] (`__osDisableInt`) ... [`func_8008CAA0`]
/// (`__osRestoreInt`) with the saved mask), inserts the timer `t` into
/// the circular list whose head is `[0x800A7FC0]` (`__osTimerList`,
/// re-read): starting at the head's next with `tim = t->value` (the
/// 64-bit `+0x10`), while the node isn't the head and `tim >` its value
/// (unsigned 64-bit, compared word by word), `tim -=` it and the walk
/// moves on. Then `t->value = tim`, the node's value `-= tim` unless it is
/// the head, and `t` is linked before the node (`t->next`, `t->prev`,
/// `prev->next`, `node->prev`, each through the frame). Returns `tim` in
/// `v0:v1` (high word first).
///
/// Frame (`sp - 0x38`): `ra` at `+0x14`, `&tim` at `+0x20`, the value's
/// address at `+0x1C`, the mask at `+0x24`, `tim` at `+0x28`, the node at
/// `+0x34`; `t` spilled to its home slot `+0x38`. Leaves `t0`..`t9`, `at`
/// from the last steps and the callees' registers.
///
/// Domain: a well-formed circular list in RDRAM.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80094028(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    'b_80094104: {
        g[SP] = addu(g[SP], (-0x38i64) as u64);
        sw(m, g[SP], 0x14, g[RA]);
        sw(m, g[SP], 0x38, g[A0]);
        call(imports::func_8008CA80, m, ctx);
        let g = &mut ctx.gpr;
        g[T6] = li(0x800A_0000);
        g[T6] = lw(m, g[T6], 0x7FC0);
        sw(m, g[SP], 0x24, g[V0]);
        g[T8] = lw(m, g[SP], 0x38);
        g[T7] = lw(m, g[T6], 0);
        sw(m, g[SP], 0x34, g[T7]);
        g[T1] = lw(m, g[T8], 0x14);
        g[T0] = lw(m, g[T8], 0x10);
        sw(m, g[SP], 0x2C, g[T1]);
        sw(m, g[SP], 0x28, g[T0]);
        if g[T7] != g[T6] {
            g[T2] = lw(m, g[T7], 0x10);
            g[T3] = lw(m, g[T7], 0x14);
            g[AT] = sltu(g[T0], g[T2]);
            let c0 = g[AT] == 0;
            g[AT] = sltu(g[T2], g[T0]);
            if c0 {
                let c1 = g[AT] == 0;
                g[AT] = sltu(g[T3], g[T1]);
                if c1 && g[AT] == 0 {
                    break 'b_80094104;
                }
                loop {
                    g[T9] = addu(g[SP], 0x28);
                    g[T8] = lw(m, g[SP], 0x34);
                    sw(m, g[SP], 0x20, g[T9]);
                    g[T5] = lw(m, g[T9], 4);
                    g[T4] = lw(m, g[T9], 0);
                    g[T7] = lw(m, g[T8], 0x14);
                    g[T6] = lw(m, g[T8], 0x10);
                    g[T8] = li(0x800A_0000);
                    g[AT] = sltu(g[T5], g[T7]);
                    g[T0] = subu(g[T4], g[T6]);
                    g[T0] = subu(g[T0], g[AT]);
                    g[T1] = subu(g[T5], g[T7]);
                    sw(m, g[T9], 4, g[T1]);
                    sw(m, g[T9], 0, g[T0]);
                    g[T2] = lw(m, g[SP], 0x34);
                    g[T8] = lw(m, g[T8], 0x7FC0);
                    g[T3] = lw(m, g[T2], 0);
                    sw(m, g[SP], 0x34, g[T3]);
                    if g[T3] == g[T8] {
                        break;
                    }
                    g[T4] = lw(m, g[SP], 0x28);
                    g[T6] = lw(m, g[T3], 0x10);
                    g[T5] = lw(m, g[SP], 0x2C);
                    g[T7] = lw(m, g[T3], 0x14);
                    g[AT] = sltu(g[T6], g[T4]);
                    if g[AT] == 0 {
                        g[AT] = sltu(g[T4], g[T6]);
                        let c2 = g[AT] != 0;
                        g[AT] = sltu(g[T7], g[T5]);
                        if c2 {
                            break 'b_80094104;
                        }
                        if g[AT] == 0 {
                            break 'b_80094104;
                        }
                    }
                }
            }
        }
    }
    let g = &mut ctx.gpr;
    g[T9] = lw(m, g[SP], 0x38);
    g[T0] = lw(m, g[SP], 0x28);
    g[T1] = lw(m, g[SP], 0x2C);
    g[T8] = li(0x800A_0000);
    sw(m, g[T9], 0x10, g[T0]);
    sw(m, g[T9], 0x14, g[T1]);
    g[T8] = lw(m, g[T8], 0x7FC0);
    g[T2] = lw(m, g[SP], 0x34);
    if g[T2] != g[T8] {
        g[T3] = addu(g[T2], 0x10);
        sw(m, g[SP], 0x1C, g[T3]);
        g[T5] = lw(m, g[T2], 0x14);
        g[T4] = lw(m, g[T2], 0x10);
        g[T6] = lw(m, g[SP], 0x28);
        g[T7] = lw(m, g[SP], 0x2C);
        g[T0] = subu(g[T4], g[T6]);
        g[AT] = sltu(g[T5], g[T7]);
        g[T0] = subu(g[T0], g[AT]);
        g[T1] = subu(g[T5], g[T7]);
        sw(m, g[T2], 0x14, g[T1]);
        sw(m, g[T2], 0x10, g[T0]);
    }
    g[T9] = lw(m, g[SP], 0x34);
    g[T8] = lw(m, g[SP], 0x38);
    sw(m, g[T8], 0, g[T9]);
    g[T3] = lw(m, g[SP], 0x34);
    g[T5] = lw(m, g[SP], 0x38);
    g[T4] = lw(m, g[T3], 4);
    sw(m, g[T5], 4, g[T4]);
    g[T7] = lw(m, g[SP], 0x34);
    g[T6] = lw(m, g[SP], 0x38);
    g[T0] = lw(m, g[T7], 4);
    sw(m, g[T0], 0, g[T6]);
    g[T2] = lw(m, g[SP], 0x34);
    g[T1] = lw(m, g[SP], 0x38);
    sw(m, g[T2], 4, g[T1]);
    g[A0] = lw(m, g[SP], 0x24);
    call(imports::func_8008CAA0, m, ctx);
    let g = &mut ctx.gpr;
    g[RA] = lw(m, g[SP], 0x14);
    g[V0] = lw(m, g[SP], 0x28);
    g[V1] = lw(m, g[SP], 0x2C);
    g[SP] = addu(g[SP], 0x38);
}

/// `func_800941B0(t)` (libultra's `osGetThreadPri`, by shape): `v0` = the
/// priority (`+4`) of `t`, or of the running thread `[0x800A7BC0]`
/// (`__osRunningThread`) if `t` is 0 (then `a0` holds it).
///
/// Domain: the thread in RDRAM.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_800941B0(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mem, ctx) = enter(rdram, ctx);
    let m = &mem;
    let g = &mut ctx.gpr;
    if g[A0] == 0 {
        g[A0] = li(0x800A_0000);
        g[A0] = lw(m, g[A0], 0x7BC0);
    }
    g[V0] = lw(m, g[A0], 4);
}

/// `func_800941D0()`: returns the word `[0x800A7F50]` (**guess**: libultra's
/// `__osViGetCurrentContext`, returning `__osViCurr`; the address lies among
/// libultra's data near `__osTimerList`).
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_800941D0(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mem, ctx) = enter(rdram, ctx);
    let m = &mem;
    let g = &mut ctx.gpr;
    g[V0] = li(0x800A_0000);
    g[V0] = lw(m, g[V0], 0x7F50);
}

/// `func_80094C70()`: a function epilogue on its own: `ra = [sp + 0x1C]`
/// (sign-extended), `sp += 0x48`.
///
/// Domain: canonical `sp` with its frame in RDRAM.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80094C70(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mem, ctx) = enter(rdram, ctx);
    let m = &mem;
    let g = &mut ctx.gpr;
    g[RA] = lw(m, g[SP], 0x1C);
    g[SP] = addu(g[SP], 0x48);
}

/// `func_80094E44(address)` (libultra's `__osPackEepReadData`, by shape):
/// sets `__osEepPifRam`'s status word (`0x8014C530 + 0x3C`) to 1, clears its
/// first four bytes (the skipped channels; `+0`, then `+3`, `+2`, `+1`),
/// writes the 12-byte EEPROM read request `02 08 04 address` plus 8 data
/// bytes at `+4` (copied from the frame with `swl`/`swr`) and `0xFE` at
/// `+0x10`.
///
/// QUIRK: the request's 8 data bytes are never set (frame `sp + 0xC..0x13`,
/// below the caller's `sp`): whatever the stack held is sent.
///
/// Frame (`sp - 0x18`): the request at `+8`; `address` spilled to its home
/// slot `+0x18`. Leaves `v1 = 0x8014C530`, `v0 = 0x8014C540`, `t1 = sp + 8`,
/// `at` and `t3` the request's last two words, `t4 = 0xFE`, `t7`..`t0` its
/// constants.
///
/// Domain: canonical `sp` in RDRAM.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80094E44(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x18i64) as u64);
    g[V1] = li(0x8014_C530);
    g[T7] = 1;
    sw(m, g[V1], 0x3C, g[T7]);
    g[T8] = 2;
    g[T9] = 8;
    g[T0] = 4;
    g[AT] = li(0x8015_0000);
    g[V0] = li(0x8015_0000);
    sw(m, g[SP], 0x18, g[A0]);
    sb(m, g[SP], 8, g[T8]);
    sb(m, g[SP], 9, g[T9]);
    sb(m, g[SP], 0xA, g[T0]);
    sb(m, g[SP], 0xB, g[A0]);
    g[V0] = addu(g[V0], (-0x3ACFi64) as u64);
    sb(m, g[AT], -0x3AD0, 0);
    sb(m, g[V0], 2, 0);
    sb(m, g[V0], 1, 0);
    sb(m, g[V0], 0, 0);
    g[T1] = addu(g[SP], 8);
    g[AT] = lw(m, g[T1], 0);
    g[T4] = 0xFE;
    g[V0] = addu(g[V0], 0xF);
    swl(m, g[V0], -0xC, g[AT]);
    swr(m, g[V0], -9, g[AT]);
    g[T3] = lw(m, g[T1], 4);
    swl(m, g[V0], -8, g[T3]);
    swr(m, g[V0], -5, g[T3]);
    g[AT] = lw(m, g[T1], 8);
    sb(m, g[V0], 0, g[T4]);
    g[SP] = addu(g[SP], 0x18);
    swl(m, g[V0], -4, g[AT]);
    swr(m, g[V0], -1, g[AT]);
}

/// `func_80095048(address, buffer)` (libultra's `__osPackEepWriteData`, by
/// shape): as [`func_80094E44`] with the write request `0A 01 05 address`
/// and the 8 bytes from `buffer` (copied into the frame one at a time).
///
/// Frame (`sp - 0x18`): the request at `+8`; `address` spilled to its home
/// slot `+0x18`. Leaves `a1 = buffer + 8`, `a2 = sp + 0x10`, `a3 =
/// 0x8014C530`, `v0 = 0x8014C540`, `t1` the last byte, `t2 = sp + 8`, `at`
/// and `t4` the request's last two words, `t5 = 0xFE`, `t7`..`t0` its
/// constants.
///
/// Domain: canonical `sp` and `buffer` in RDRAM.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80095048(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x18i64) as u64);
    g[A3] = li(0x8014_C530);
    g[T7] = 1;
    g[T8] = 0xA;
    g[T9] = 1;
    g[T0] = 5;
    sw(m, g[SP], 0x18, g[A0]);
    sw(m, g[A3], 0x3C, g[T7]);
    sb(m, g[SP], 8, g[T8]);
    sb(m, g[SP], 9, g[T9]);
    sb(m, g[SP], 0xA, g[T0]);
    sb(m, g[SP], 0xB, g[A0]);
    g[A2] = addu(g[SP], 8);
    g[V0] = addu(g[SP], 0x10);
    loop {
        g[T1] = lbu(m, g[A1], 0);
        g[A2] = addu(g[A2], 1);
        g[AT] = sltu(g[A2], g[V0]);
        g[A1] = addu(g[A1], 1);
        sb(m, g[A2], 3, g[T1]);
        if g[AT] == 0 {
            break;
        }
    }
    g[AT] = li(0x8015_0000);
    g[V0] = li(0x8014_C531);
    sb(m, g[AT], -0x3AD0, 0);
    sb(m, g[V0], 2, 0);
    sb(m, g[V0], 1, 0);
    sb(m, g[V0], 0, 0);
    g[T2] = addu(g[SP], 8);
    g[AT] = lw(m, g[T2], 0);
    g[T5] = 0xFE;
    g[V0] = addu(g[V0], 0xF);
    swl(m, g[V0], -0xC, g[AT]);
    swr(m, g[V0], -9, g[AT]);
    g[T4] = lw(m, g[T2], 4);
    swl(m, g[V0], -8, g[T4]);
    swr(m, g[V0], -5, g[T4]);
    g[AT] = lw(m, g[T2], 8);
    sb(m, g[V0], 0, g[T5]);
    g[SP] = addu(g[SP], 0x18);
    swl(m, g[V0], -4, g[AT]);
    swr(m, g[V0], -1, g[AT]);
}

/// `func_80095AA0(e, a, b, c)` (**guess**: initialise a 0x14-byte event or
/// list record): `[e] = 0`, `[e + 4] = a`, `[e + 8] = b`, the halfwords
/// `[e + 0xC] = [e + 0xE] = 0`, `[e + 0x10] = c` (low words), in that
/// order.
///
/// Domain: canonical `e` with 0x14 bytes in RDRAM.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80095AA0(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    sw(m, g[A0], 0, 0);
    sw(m, g[A0], 4, g[A1]);
    sw(m, g[A0], 8, g[A2]);
    sh(m, g[A0], 0xC, 0);
    sh(m, g[A0], 0xE, 0);
    sw(m, g[A0], 0x10, g[A3]);
}

/// `func_800963B4(f, id, param)` (**guess**: a libaudio filter's `setParam`
/// that only handles `AL_FILTER_SET_SOURCE`): `id == 1` (a whole-register
/// compare) stores `[f] = param`. Returns `v0 = 0`.
///
/// Leaves `at = 1`.
///
/// Domain: canonical `f` in RDRAM.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_800963B4(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[AT] = 1;
    if g[A1] == g[AT] {
        sw(m, g[A0], 0, g[A2]);
    }
    g[V0] = 0;
}

/// `func_80096710(src, dst, n)` (by shape libaudio's `alCopy`): copies `n`
/// bytes (signed; nothing unless positive) from `src` to `dst` forwards,
/// first `n & 3` one at a time, then four per step; each byte is read just
/// before its write, so an overlap comes out as a byte loop's.
///
/// Leaves `v0 = src + n`, `v1 = dst + n`, `a3 = n`, `a0 = a1 = n & 3`, the
/// last bytes in `t6`..`t9`, `t0`; for `n <= 0`, `v0 = src`, `v1 = dst`, `a3
/// = 0`.
///
/// Domain: canonical pointers and `n` (the loops end on whole-register
/// compares), the bytes in RDRAM.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80096710(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[V0] = g[A0];
    g[V1] = g[A1];
    g[A3] = 0;
    if (g[A2] as i64) <= 0 {
        return;
    }
    g[A1] = g[A2] & 3;
    g[A0] = g[A1];
    if g[A1] != 0 {
        loop {
            g[T6] = lbu(m, g[V0], 0);
            g[A3] = addu(g[A3], 1);
            g[V1] = addu(g[V1], 1);
            g[V0] = addu(g[V0], 1);
            sb(m, g[V1], -1, g[T6]);
            if g[A0] == g[A3] {
                break;
            }
        }
        if g[A3] == g[A2] {
            return;
        }
    }
    loop {
        g[T7] = lbu(m, g[V0], 0);
        g[A3] = addu(g[A3], 4);
        g[V1] = addu(g[V1], 4);
        sb(m, g[V1], -4, g[T7]);
        g[T8] = lbu(m, g[V0], 1);
        g[V0] = addu(g[V0], 4);
        sb(m, g[V1], -3, g[T8]);
        g[T9] = lbu(m, g[V0], -2);
        sb(m, g[V1], -2, g[T9]);
        g[T0] = lbu(m, g[V0], -1);
        sb(m, g[V1], -1, g[T0]);
        if g[A3] == g[A2] {
            break;
        }
    }
}

/// `func_80097990(mask)` (by shape libultra's `__osResetGlobalIntMask`):
/// with interrupts disabled ([`func_8008CA80`] (`__osDisableInt`) ... [`func_8008CAA0`]
/// (`__osRestoreInt`) with the saved mask), `__OSGlobalIntMask`
/// (`[0x800A7B50]`) `&= !(mask & !0x401)`.
///
/// Frame (`sp - 0x28`): `ra`, `s0` at `+0x1C`, `+0x18`; `mask` spilled to
/// its home slot `+0x28` and re-read. Leaves `t6`..`t9`, `t0`, `at`.
///
/// Domain: canonical `sp` in RDRAM.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80097990(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x28i64) as u64);
    sw(m, g[SP], 0x1C, g[RA]);
    sw(m, g[SP], 0x28, g[A0]);
    sw(m, g[SP], 0x18, g[S0]);
    call(imports::func_8008CA80, m, ctx);
    let g = &mut ctx.gpr;
    g[T7] = lw(m, g[SP], 0x28);
    g[T6] = li(0x800A_0000);
    g[T6] = lw(m, g[T6], 0x7B50);
    g[AT] = (-0x402i64) as u64;
    g[T8] = g[T7] & g[AT];
    g[T9] = !g[T8];
    g[S0] = g[V0];
    g[AT] = li(0x800A_0000);
    g[T0] = g[T6] & g[T9];
    sw(m, g[AT], 0x7B50, g[T0]);
    g[A0] = g[S0];
    call(imports::func_8008CAA0, m, ctx);
    let g = &mut ctx.gpr;
    g[RA] = lw(m, g[SP], 0x1C);
    g[S0] = lw(m, g[SP], 0x18);
    g[SP] = addu(g[SP], 0x28);
}

/// `func_80097D20(mask)` (by shape libultra's `__osSetGlobalIntMask`):
/// with interrupts disabled ([`func_8008CA80`] (`__osDisableInt`) ... [`func_8008CAA0`]
/// (`__osRestoreInt`) with the saved mask), `__OSGlobalIntMask`
/// (`[0x800A7B50]`) `|= mask` (re-read from its home slot).
///
/// Frame (`sp - 0x28`): `ra`, `s0` at `+0x1C`, `+0x18`; `mask` spilled to
/// `+0x28`. Leaves `t6`..`t8`, `at`.
///
/// Domain: canonical `sp` in RDRAM.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80097D20(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x28i64) as u64);
    sw(m, g[SP], 0x1C, g[RA]);
    sw(m, g[SP], 0x28, g[A0]);
    sw(m, g[SP], 0x18, g[S0]);
    call(imports::func_8008CA80, m, ctx);
    let g = &mut ctx.gpr;
    g[T6] = li(0x800A_0000);
    g[T6] = lw(m, g[T6], 0x7B50);
    g[T7] = lw(m, g[SP], 0x28);
    g[S0] = g[V0];
    g[AT] = li(0x800A_0000);
    g[T8] = g[T6] | g[T7];
    sw(m, g[AT], 0x7B50, g[T8]);
    g[A0] = g[S0];
    call(imports::func_8008CAA0, m, ctx);
    let g = &mut ctx.gpr;
    g[RA] = lw(m, g[SP], 0x1C);
    g[S0] = lw(m, g[SP], 0x18);
    g[SP] = addu(g[SP], 0x28);
}

/// `func_80097E60(ret, _, num, denom)` (by shape libultra's `lldiv`; `ret`
/// the hidden result pointer, `num` in `a2:a3`, `denom` the stack argument
/// pair `+0x10`, `+0x14`): `quot = num / denom` ([`func_8008ABEC`],
/// `__ll_div`), `rem = num - denom * quot` ([`func_8008AC48`], `__ll_mul`,
/// then a 64-bit subtraction in words); if `quot < 0` and `rem > 0`, `quot
/// += 1` and `rem -= denom`. The 16 bytes `{quot, rem}` are copied from the
/// frame to `ret`; `v0 = ret`.
///
/// Frame (`sp - 0x30`): `ra` at `+0x14`, `quot` at `+0x20`, `rem` at
/// `+0x28`; `ret`, `num` spilled to their home slots `+0x30`, `+0x38`.
/// Leaves `t0 = sp + 0x20`, `at`, `t3` the last words copied, `t1`, `t6`..`t9`
/// (and `t2`..`t7` on the adjustment), the callees' registers.
///
/// Domain: `denom` nonzero and not `-1` with `num = i64::MIN` (the callee
/// traps), `ret` in RDRAM.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80097E60(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x30i64) as u64);
    sw(m, g[SP], 0x30, g[A0]);
    sw(m, g[SP], 0x14, g[RA]);
    sw(m, g[SP], 0x38, g[A2]);
    sw(m, g[SP], 0x3C, g[A3]);
    g[A0] = g[A2];
    g[A1] = g[A3];
    g[A3] = lw(m, g[SP], 0x44);
    g[A2] = lw(m, g[SP], 0x40);
    call(imports::func_8008ABEC, m, ctx);
    let g = &mut ctx.gpr;
    sw(m, g[SP], 0x20, g[V0]);
    sw(m, g[SP], 0x24, g[V1]);
    g[A0] = lw(m, g[SP], 0x40);
    g[A1] = lw(m, g[SP], 0x44);
    g[A2] = g[V0];
    g[A3] = g[V1];
    call(imports::func_8008AC48, m, ctx);
    let g = &mut ctx.gpr;
    g[T6] = lw(m, g[SP], 0x38);
    g[T7] = lw(m, g[SP], 0x3C);
    g[T0] = lw(m, g[SP], 0x20);
    g[T8] = subu(g[T6], g[V0]);
    g[AT] = sltu(g[T7], g[V1]);
    g[T8] = subu(g[T8], g[AT]);
    g[T9] = subu(g[T7], g[V1]);
    sw(m, g[SP], 0x2C, g[T9]);
    sw(m, g[SP], 0x28, g[T8]);
    g[T1] = lw(m, g[SP], 0x24);
    if (g[T0] as i64) < 0 && (g[T8] as i64) >= 0 {
        g[T3] = addu(g[T1], 1);
        if (g[T8] as i64) > 0 || g[T9] != 0 {
            g[T4] = lw(m, g[SP], 0x40);
            g[T5] = lw(m, g[SP], 0x44);
            g[AT] = sltu(g[T3], 1);
            g[T2] = addu(g[T0], g[AT]);
            g[T6] = subu(g[T8], g[T4]);
            g[AT] = sltu(g[T9], g[T5]);
            g[T6] = subu(g[T6], g[AT]);
            g[T7] = subu(g[T9], g[T5]);
            sw(m, g[SP], 0x20, g[T2]);
            sw(m, g[SP], 0x24, g[T3]);
            sw(m, g[SP], 0x2C, g[T7]);
            sw(m, g[SP], 0x28, g[T6]);
        }
    }
    g[T0] = addu(g[SP], 0x20);
    g[V0] = lw(m, g[SP], 0x30);
    g[AT] = lw(m, g[T0], 0);
    sw(m, g[V0], 0, g[AT]);
    g[T3] = lw(m, g[T0], 4);
    sw(m, g[V0], 4, g[T3]);
    g[AT] = lw(m, g[T0], 8);
    sw(m, g[V0], 8, g[AT]);
    g[T3] = lw(m, g[T0], 0xC);
    sw(m, g[V0], 0xC, g[T3]);
    g[RA] = lw(m, g[SP], 0x14);
    g[SP] = addu(g[SP], 0x30);
}
