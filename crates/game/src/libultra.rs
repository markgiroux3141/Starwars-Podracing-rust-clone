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

/// `func_80087D70(message, urgent, direction, cartridge, rdram, bytes, queue)` (libultra's `osPiStartDma`): a
/// transfer from the cartridge (`direction` 0, the message's kind 0xB) or to it (0xC) is asked of the bus's
/// thread: `message` is filled in (`+2` `urgent`, `+4` the queue that hears of its end, `+8` where in RDRAM, `+0xC` where in the
/// cartridge, `+0x10` how much, `+0x14` 0) and goes to that thread's queue ([`func_8008C900`]), at its front if
/// `urgent` is 1 (`osJamMesg`, else `osSendMesg`); -1 if the queue is full or there is no such thread
/// (`[0x800A7B80]` 0).
///
/// Frame (`sp - 0x28`): `s0`, `s1`, `ra` at `+0x14`..`+0x1C`, restored; the arguments in their home slots, the last three
/// come at `+0x38`..`+0x40`. Leaves the scratch registers as the C does.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80087D70(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x28i64) as u64);
    let sp = g[SP];
    g[T6] = lw(m, li(0x800A_7B80), 0);
    for (off, r) in [(0x1C, RA), (0x28, A0), (0x2C, A1), (0x30, A2), (0x34, A3), (0x18, S1), (0x14, S0)] {
        sw(m, sp, off, g[r]);
    }
    if g[T6] == 0 {
        g[V0] = u64::MAX;
    } else {
        // (The message's address is read again after every write to it.)
        let of = |m: &Mem| lw(m, sp, 0x28);
        if lw(m, sp, 0x30) != 0 {
            sh(m, of(m), 0, 0xC);
        } else {
            sh(m, of(m), 0, 0xB);
        }
        sb(m, of(m), 2, lw(m, sp, 0x2C));
        for (off, from, r) in [(4, 0x40, T4), (8, 0x38, T6), (0xC, 0x34, T8), (0x10, 0x3C, T0)] {
            g[r] = lw(m, sp, from);
            sw(m, of(m), off, g[r]);
        }
        (g[T1], g[T2], g[T5], g[T7], g[T9]) = (of(m), of(m), of(m), of(m), of(m));
        sw(m, of(m), 0x14, 0);
        (g[T3], g[AT]) = (lw(m, sp, 0x2C), 1);
        let urgent = g[T3] == 1;
        call(imports::func_8008C900, m, ctx);
        ctx.gpr[S1] = ctx.gpr[V0];
        let args = [ctx.gpr[S1], lw(m, sp, 0x28), 0];
        call_with(m, ctx, if urgent { imports::func_8008C7B0 } else { imports::func_8008C930 }, &args);
        ctx.gpr[S0] = ctx.gpr[V0];
    }
    let g = &mut ctx.gpr;
    for (off, r) in [(0x1C, RA), (0x14, S0), (0x18, S1)] {
        g[r] = lw(m, sp, off);
    }
    g[SP] = addu(g[SP], 0x28);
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

/// `func_80088074(synthesizer)` (libaudio's `alClose`, by shape): with an audio library there
/// (`[0x800A6990]`) its synthesizer is given up ([`func_8008D410`]) and it is there no more.
///
/// Frame (`sp - 0x18`): `ra` at `+0x14`, restored. Leaves `t6` the library, `at` = `0x800A0000` if so.
///
/// Domain: the callee's.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80088074(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let library = li(0x800A_6990);
    let g = &mut ctx.gpr;
    g[T6] = lw(m, library, 0);
    g[SP] = addu(g[SP], (-0x18i64) as u64);
    let sp = g[SP];
    sw(m, sp, 0x14, g[RA]);
    if g[T6] != 0 {
        call(imports::func_8008D410, m, ctx);
        ctx.gpr[AT] = li(0x800A_0000);
        sw(m, library, 0, 0);
    }
    let g = &mut ctx.gpr;
    g[RA] = lw(m, sp, 0x14);
    g[SP] = addu(sp, 0x18);
}

/// `func_800880AC(synth, config)` (libaudio's `alInit`, by shape): `synth` becomes the audio driver
/// (`[0x800A6990]`) and is made ([`func_800887D0`]), if there is none yet.
///
/// Frame (`sp - 0x18`): `ra` at `+0x14`, restored. Leaves `t6` the driver there was, `v0` where that word is,
/// or [`func_800887D0`]'s registers.
///
/// Domain: [`func_800887D0`]'s.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_800880AC(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[V0] = li(0x800A_6990);
    g[T6] = lw(m, g[V0], 0);
    let sp = subu(g[SP], 0x18);
    g[SP] = sp;
    sw(m, sp, 0x14, g[RA]);
    if g[T6] == 0 {
        sw(m, g[V0], 0, g[A0]);
        call(imports::func_800887D0, m, ctx);
    }
    let g = &mut ctx.gpr;
    g[RA] = lw(m, sp, 0x14);
    g[SP] = addu(sp, 0x18);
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

/// `func_80088360(address)` (libultra's `osVirtualToPhysical`, by shape): the physical
/// address in `v0`: the low 29 bits of one in KSEG0 or KSEG1 (`0x80000000` to
/// `0xC0000000`), else what the TLB maps it to (`func_8008D450`, `__osProbeTLB`).
///
/// Frame (`sp - 0x18`): `ra` at `+0x14`, restored; `address` in its home slot. Leaves `t6 =
/// address`, `t7` too from KSEG1 on, `at` the mask or the last bound.
///
/// Domain: the tests' `func_8008D450` refuses; canonical `sp` in RDRAM.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80088360(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x18i64) as u64);
    let sp = g[SP];
    sw(m, sp, 0x18, g[A0]);
    sw(m, sp, 0x14, g[RA]);
    let address = lw(m, sp, 0x18);
    g[T6] = address;
    let mask = li(0x1FFF_FFFF);
    if li(0x8000_0000) <= address && address < li(0xA000_0000) {
        (g[AT], g[V0]) = (mask, address & mask);
    } else {
        g[T7] = address;
        if li(0xA000_0000) <= address && address < li(0xC000_0000) {
            (g[AT], g[V0]) = (mask, address & mask);
        } else {
            g[AT] = if address < li(0xA000_0000) { li(0xC000_0000) } else { li(0x1FFF_0000) };
            g[A0] = address;
            call(imports::func_8008D450, m, ctx);
        }
    }
    let g = &mut ctx.gpr;
    g[RA] = lw(m, sp, 0x14);
    g[SP] = addu(sp, 0x18);
}

/// Calls `f` with the arguments given, in `a0` and on.
unsafe fn call_with(m: &mut Mem, ctx: &mut RecompContext, f: crate::recomp::RecompFn, args: &[u64]) {
    for (r, v) in [A0, A1, A2, A3].into_iter().zip(args) {
        ctx.gpr[r] = *v;
    }
    call(f, m, ctx);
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

/// `func_80088538(commands, count, buffer, samples)` (libaudio's `alAudioFrame`, by shape): the
/// commands for the RSP that make the next `samples` samples, for the audio driver
/// `[0x800A6990]`; the end of them in `v0`, how many (8 bytes each) at `count`. Without a
/// client (`[driver]`) there are none.
/// - Every client whose time (`+0x10`, in samples) comes within the frame is called
///   (`[client + 8]`, a function that returns the microseconds until it is to be called again),
///   the soonest first ([`soonest`]); the time it has is the driver's `+0x1C`, a multiple of
///   16, meanwhile. The microseconds are samples by the driver's rate `+0x44` over
///   `[0x800ADD88]` (a million), 0.5 added.
/// - The output `[driver + 0x38]` makes the commands, at most `[driver + 0x48]` samples at a
///   time: its function `+8` is given where they go (6, the buffer), that at `+4` makes them;
///   each time a segment command (`0x07000000`, 0) comes before.
/// - Voices that ended are collected ([`func_80088488`]).
///
/// Frame (`sp - 0xB8`): `f20`, `f22` (64-bit) at `+0x18`, `+0x20`, `s0`..`s7`, `ra` at `+0x2C`..`+0x4C`,
/// restored; a halfword 0 at `+0xAA`; the client at `+0xB4`; `commands` and `count` in their home
/// slots. Leaves the scratch registers as the C does.
///
/// QUIRK: a time further off than `0x7FFFFFFF` samples counts as negative, soonest.
///
/// Domain: the driver, its clients and the output's functions there; the clients'
/// functions return more than nothing in the end (else it doesn't).
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80088538(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    const SAVED: [(i32, usize); 9] = [(0x30, S1), (0x4C, RA), (0x48, S7), (0x44, S6), (0x40, S5), (0x3C, S4), (0x38, S3), (0x34, S2), (0x2C, S0)];
    let (g, f) = (&mut ctx.gpr, &mut ctx.fpr);
    g[SP] = addu(g[SP], (-0xB8i64) as u64);
    let sp = g[SP];
    for (off, r) in SAVED {
        sw(m, sp, off, g[r]);
    }
    g[S1] = lw(m, li(0x800A_6990), 0);
    let driver = g[S1];
    sd(m, sp, 0x20, f[22].u64);
    sd(m, sp, 0x18, f[20].u64);
    sw(m, sp, 0xB8, g[A0]);
    sw(m, sp, 0xBC, g[A1]);
    sh(m, sp, 0xAA, 0);
    g[T7] = lw(m, driver, 0);
    (g[S3], g[S4], g[S5]) = (g[A3], g[A0], g[A2]);
    if g[T7] != 0 {
        clients_on(m, ctx);
        let g = &mut ctx.gpr;
        g[T8] = lw(m, driver, 0x1C);
        g[S2] = (-0x10i64) as u64;
        g[S7] = addu(sp, 0xAA);
        g[T6] = g[T8] & g[S2];
        sw(m, driver, 0x1C, g[T6]);
        if (g[S3] as i64) > 0 {
            g[S6] = li(0x0700_0000);
            output_made(m, ctx);
        }
        let g = &mut ctx.gpr;
        g[T5] = lw(m, sp, 0xB8);
        g[T6] = lw(m, sp, 0xBC);
        g[A0] = driver;
        g[T7] = subu(g[S4], g[T5]);
        g[T8] = sra(g[T7], 3);
        sw(m, g[T6], 0, g[T8]);
        call(imports::func_80088488, m, ctx);
        ctx.gpr[V0] = ctx.gpr[S4];
    } else {
        sw(m, g[A1], 0, 0);
        g[V0] = g[A0];
    }
    let (g, f) = (&mut ctx.gpr, &mut ctx.fpr);
    f[20].u64 = ld(m, sp, 0x18);
    f[22].u64 = ld(m, sp, 0x20);
    for (off, r) in SAVED {
        g[r] = lw(m, sp, off);
    }
    g[SP] = addu(sp, 0xB8);
}

/// The client of [`func_80088538`]'s driver `s1` whose time comes first, kept at `sp + 0xB4`,
/// from the one in the register `client` on; how soon in `best` (what it must be below at
/// first). The other registers: its time, how soon, its time again.
fn soonest(m: &mut Mem, g: &mut [u64; 32], [client, best, time, soon, again]: [usize; 5]) {
    let (sp, driver) = (g[SP], g[S1]);
    g[A0] = lw(m, driver, 0x20);
    while g[client] != 0 {
        g[time] = lw(m, g[client], 0x10);
        g[soon] = subu(g[time], g[A0]);
        g[AT] = slt(g[soon], g[best]);
        if g[AT] != 0 {
            sw(m, sp, 0xB4, g[client]);
            g[again] = lw(m, g[client], 0x10);
            g[A0] = lw(m, driver, 0x20);
            g[best] = subu(g[again], g[A0]);
        }
        g[client] = lw(m, g[client], 0);
    }
}

/// The clients of [`func_80088538`]'s driver `s1` whose time comes within its `s3` samples.
unsafe fn clients_on(m: &mut Mem, ctx: &mut RecompContext) {
    let g = &mut ctx.gpr;
    let (sp, driver) = (g[SP], g[S1]);
    sw(m, sp, 0xB4, 0);
    g[V0] = lw(m, driver, 0);
    g[V1] = li(0x7FFF_FFFF);
    g[S2] = (-0x10i64) as u64;
    soonest(m, g, [V0, V1, T9, T0, T1]);
    g[T2] = lw(m, sp, 0xB4);
    g[A0] = lw(m, driver, 0x20);
    g[V0] = lw(m, g[T2], 0x10);
    g[T3] = subu(g[V0], g[A0]);
    g[AT] = slt(g[T3], g[S3]);
    sw(m, driver, 0x1C, g[V0]);
    if g[AT] == 0 {
        return;
    }
    ctx.fpr[22].set_d(0.5);
    ctx.fpr[20].u64 = ld(m, li(0x800A_DD88), 0);
    ctx.gpr[AT] = li(0x800B_0000);
    loop {
        let g = &mut ctx.gpr;
        g[T4] = lw(m, driver, 0x1C);
        g[S0] = li(0x7FFF_FFFF);
        g[T5] = g[T4] & g[S2];
        sw(m, driver, 0x1C, g[T5]);
        g[A0] = lw(m, sp, 0xB4);
        g[T9] = lw(m, g[A0], 8);
        let handler = imports::runtime::get_function(g[T9] as i32).expect("LOOKUP_FUNC");
        call(handler, m, ctx);
        let (g, f) = (&mut ctx.gpr, &mut ctx.fpr);
        g[T8] = lw(m, driver, 0x44);
        f[4].set_u32l(g[V0] as u32);
        g[T0] = lw(m, sp, 0xB4);
        f[8].set_u32l(g[T8] as u32);
        f[6].set_fl(fpu::cvt_s_w(f[4].u32l(), fpu::NEAREST));
        g[T1] = lw(m, g[T0], 0x10);
        f[10].set_fl(fpu::cvt_s_w(f[8].u32l(), fpu::NEAREST));
        f[16].set_fl(f[6].fl() * f[10].fl());
        f[18].set_d(f64::from(f[16].fl()));
        f[4].set_d(f[18].d() / f[20].d());
        f[8].set_d(f[4].d() + f[22].d());
        f[0].set_fl(fpu::cvt_s_d(f[8].d(), fpu::NEAREST));
        f[6].set_u32l(fpu::trunc_w_s(f[0].fl()));
        g[V0] = s32(f[6].u32l());
        g[T2] = addu(g[T1], g[V0]);
        sw(m, g[T0], 0x10, g[T2]);
        sw(m, sp, 0xB4, 0);
        g[V1] = lw(m, driver, 0);
        soonest(m, g, [V1, S0, T3, T4, T5]);
        g[T7] = lw(m, sp, 0xB4);
        g[A0] = lw(m, driver, 0x20);
        g[V0] = lw(m, g[T7], 0x10);
        g[T9] = subu(g[V0], g[A0]);
        g[AT] = slt(g[T9], g[S3]);
        sw(m, driver, 0x1C, g[V0]);
        if g[AT] == 0 {
            return;
        }
    }
}

/// The commands of [`func_80088538`] for the `s3` samples of its driver `s1`, from `s4` on, the
/// buffer `s5`; `s6` is the segment command, `s7` the halfword on the frame.
unsafe fn output_made(m: &mut Mem, ctx: &mut RecompContext) {
    let (sp, driver) = (ctx.gpr[SP], ctx.gpr[S1]);
    loop {
        let g = &mut ctx.gpr;
        g[V0] = lw(m, driver, 0x48);
        g[AT] = slt(g[V0], g[S3]);
        g[S0] = if g[AT] != 0 { g[V0] } else { g[S3] };
        sw(m, g[S4], 0, g[S6]);
        sw(m, g[S4], 4, 0);
        g[S2] = lw(m, driver, 0x38);
        let out = g[S2];
        g[T9] = lw(m, out, 8);
        let set = imports::runtime::get_function(g[T9] as i32).expect("LOOKUP_FUNC");
        let buffer = g[S5];
        call_with(m, ctx, set, &[out, 6, buffer]);
        let g = &mut ctx.gpr;
        let now = lw(m, driver, 0x20);
        g[T1] = addu(g[S4], 8);
        sw(m, sp, 0x10, g[T1]);
        g[T9] = lw(m, out, 4);
        let make = imports::runtime::get_function(g[T9] as i32).expect("LOOKUP_FUNC");
        let (word, many) = (g[S7], g[S0]);
        call_with(m, ctx, make, &[out, word, many, now]);
        let g = &mut ctx.gpr;
        g[T3] = lw(m, driver, 0x20);
        g[S3] = subu(g[S3], g[S0]);
        g[T0] = sll(g[S0], 2);
        g[T4] = addu(g[T3], g[S0]);
        g[S4] = g[V0];
        g[S5] = addu(g[S5], g[T0]);
        sw(m, driver, 0x20, g[T4]);
        if (g[S3] as i64) <= 0 {
            return;
        }
    }
}

/// `func_800887D0(synth, config)` (libaudio's `alSynNew`, by shape): the synthesizer made, from the config's
/// heap (`+0x14`), which it keeps at `+0x28`:
/// - no clients, no time (`+0`, `+0x1C`, `+0x20`), the most samples at a time (`+0x48`) 0xA0; the config's
///   real voices, rate and maker of loaders kept at `+0x3C`, `+0x44`, `+0x24`;
/// - its filters: the output (`+0x38`, [`func_8008D510`]), the bus of the effects (`+0x34`, [`func_8008D5A8`],
///   one, `+0x40`) and the main bus (`+0x30`, [`func_8008D554`]), each bus with room for every voice; the output's
///   source is the main bus. The effect bus goes to an effect of the config's kind (byte `+0x1C`,
///   [`func_8008DCB0`]) or, without one, right to the main bus ([`func_8008DD50`]);
/// - the lists of real voices, `[config + 4]` of them (0xDC bytes each) in the free one (`+4`): a loader
///   (`+0x10`), a resampler (`+0x58`) and a mixer (`+0x8C`), each the next one's source, the mixer one of the
///   effect bus's;
/// - `[config + 8]` changes (0x1C bytes each) in the list `+0x2C`, the last first.
///
/// Frame (`sp - 0x78`): `s0`..`s7`, `fp`, `ra` at `+0x20`..`+0x44`, restored; the free list at `+0x48`, the output at `+0x5C`.
/// Leaves `v0` the changes, `v1` their end, and the last callee's registers.
///
/// Domain: `synth` and `config` in RDRAM, room for all in the heap; one voice at least (the buses have room for as many
/// sources).
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_800887D0(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    let (sp, synth, config) = (subu(g[SP], 0x78), g[A0], g[A1]);
    g[SP] = sp;
    for (off, r) in SYNTH_KEPT {
        sw(m, sp, off, g[r]);
    }
    g[S7] = lw(m, config, 0x14);
    sw(m, synth, 0, 0);
    g[T6] = lw(m, config, 4);
    sw(m, synth, 0x20, 0);
    sw(m, synth, 0x1C, 0);
    sw(m, synth, 0x3C, g[T6]);
    g[T7] = lw(m, config, 0x18);
    g[T8] = 0xA0;
    sw(m, synth, 0x48, g[T8]);
    sw(m, synth, 0x44, g[T7]);
    g[T9] = lw(m, config, 0x10);
    sw(m, synth, 0x24, g[T9]);
    (g[S6], g[FP]) = (synth, config);
    // The filters every voice goes through.
    heap_room(m, ctx, T0, 1, 0x1C);
    sw(m, sp, 0x5C, ctx.gpr[V0]);
    let output = ctx.gpr[V0];
    call_with(m, ctx, imports::func_8008D510, &[output]);
    ctx.gpr[T1] = lw(m, sp, 0x5C);
    sw(m, synth, 0x38, ctx.gpr[T1]);
    heap_room(m, ctx, T2, 1, 0x4C);
    let g = &mut ctx.gpr;
    g[T3] = 1;
    sw(m, synth, 0x34, g[V0]);
    sw(m, synth, 0x40, g[T3]);
    bus_made(m, ctx, imports::func_8008D5A8, T4, 0x34);
    heap_room(m, ctx, T5, 1, 0x20);
    sw(m, synth, 0x30, ctx.gpr[V0]);
    bus_made(m, ctx, imports::func_8008D554, T6, 0x30);
    let g = &mut ctx.gpr;
    g[T7] = lbu(m, config, 0x1C);
    if g[T7] == 0 {
        let (main, effects) = (lw(m, synth, 0x30), lw(m, synth, 0x34));
        call_with(m, ctx, imports::func_8008DD50, &[main, 2, effects]);
    } else {
        let heap = g[S7];
        call_with(m, ctx, imports::func_8008DCB0, &[synth, 0, config, heap]);
    }
    for off in [4, 8, 0x14, 0x18, 0xC, 0x10] {
        sw(m, synth, off, 0);
    }
    let voices = lw(m, config, 4);
    heap_room(m, ctx, T8, voices, 0xDC);
    let g = &mut ctx.gpr;
    g[T9] = lw(m, config, 4);
    (g[S4], g[S0]) = (0, g[V0]);
    g[A1] = addu(synth, 4);
    if (g[T9] as i64) > 0 {
        (g[S1], g[S2], g[S3]) = (addu(g[V0], 0x8C), addu(g[V0], 0x58), addu(g[V0], 0x10));
        sw(m, sp, 0x48, g[A1]);
        loop {
            real_voice_made(m, ctx);
            let g = &mut ctx.gpr;
            g[T1] = lw(m, config, 4);
            g[S4] = addu(g[S4], 1);
            g[AT] = slt(g[S4], g[T1]);
            for r in [S0, S1, S2, S3] {
                g[r] = addu(g[r], 0xDC);
            }
            if g[AT] == 0 {
                break;
            }
        }
        ctx.gpr[S4] = 0;
    }
    let (output, main) = (lw(m, sp, 0x5C), lw(m, synth, 0x30));
    call_with(m, ctx, imports::func_8008FA60, &[output, 1, main]);
    // The changes.
    let changes = lw(m, config, 8);
    heap_room(m, ctx, T2, changes, 0x1C);
    let g = &mut ctx.gpr;
    sw(m, synth, 0x2C, 0);
    g[T3] = lw(m, config, 8);
    g[V1] = g[V0];
    if (g[T3] as i64) > 0 {
        loop {
            g[T4] = lw(m, synth, 0x2C);
            g[S4] = addu(g[S4], 1);
            sw(m, g[V1], 0, g[T4]);
            sw(m, synth, 0x2C, g[V1]);
            g[T5] = lw(m, config, 8);
            g[V1] = addu(g[V1], 0x1C);
            g[AT] = slt(g[S4], g[T5]);
            if g[AT] == 0 {
                break;
            }
        }
    }
    sw(m, synth, 0x28, g[S7]);
    for (off, r) in SYNTH_KEPT {
        g[r] = lw(m, sp, off);
    }
    g[SP] = addu(sp, 0x78);
}

/// Where [`func_800887D0`]'s frame has the caller's registers.
const SYNTH_KEPT: [(i32, usize); 10] = [(0x44, RA), (0x40, FP), (0x3C, S7), (0x38, S6), (0x34, S5), (0x30, S4), (0x2C, S3), (0x28, S2), (0x24, S1), (0x20, S0)];

/// `v0` = room for `count` things of `size` bytes from the heap `s7` ([`func_80087FC0`]); `size` by way of `r`.
unsafe fn heap_room(m: &mut Mem, ctx: &mut RecompContext, r: usize, count: u64, size: u64) {
    ctx.gpr[r] = size;
    sw(m, ctx.gpr[SP], 0x10, size);
    let heap = ctx.gpr[S7];
    call_with(m, ctx, imports::func_80087FC0, &[0, 0, heap, count]);
}

/// The bus `[synth + at]` made by `make`, with room for a source for each real voice.
unsafe fn bus_made(m: &mut Mem, ctx: &mut RecompContext, make: crate::recomp::RecompFn, r: usize, at: i32) {
    let (synth, config) = (ctx.gpr[S6], ctx.gpr[FP]);
    let voices = lw(m, config, 4);
    heap_room(m, ctx, r, voices, 4);
    let (bus, sources, voices) = (lw(m, synth, at), ctx.gpr[V0], lw(m, config, 4));
    call_with(m, ctx, make, &[bus, sources, voices]);
}

/// The real voice at `s0` made (its mixer at `s1`, resampler `s2`, loader `s3`) and put in the free list `[sp + 0x48]`.
unsafe fn real_voice_made(m: &mut Mem, ctx: &mut RecompContext) {
    let g = &mut ctx.gpr;
    let (sp, synth, heap) = (g[SP], g[S6], g[S7]);
    let (voice, mixer, resampler, loader) = (g[S0], g[S1], g[S2], g[S3]);
    let free = lw(m, sp, 0x48);
    g[S5] = voice;
    call_with(m, ctx, imports::func_80088050, &[voice, free]);
    sw(m, voice, 8, 0);
    let maker = lw(m, synth, 0x24);
    call_with(m, ctx, imports::func_8008D684, &[loader, maker, heap]);
    call_with(m, ctx, imports::func_8008DEA0, &[loader, 1, 0]);
    call_with(m, ctx, imports::func_8008D5FC, &[resampler, heap]);
    call_with(m, ctx, imports::func_8008E9F0, &[resampler, 1, loader]);
    call_with(m, ctx, imports::func_8008D72C, &[mixer, heap]);
    call_with(m, ctx, imports::func_8008EE04, &[mixer, 1, resampler]);
    let effects = lw(m, synth, 0x34);
    call_with(m, ctx, imports::func_8008F950, &[effects, 2, mixer]);
    let g = &mut ctx.gpr;
    g[T0] = addu(g[S5], 0x8C);
    sw(m, g[S5], 0xC, g[T0]);
}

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

/// `func_80088B20(player)` (libaudio's `alSndpStop`, by shape): the event 1 (stop) for the
/// player's sound now ([`sound_event`]).
///
/// Frame (`sp - 0x30`): `ra` at `+0x14`, restored; the event at `+0x20`. Leaves the callee's
/// registers.
///
/// Domain: the callee's (`func_8008FC3C`); the player in RDRAM.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80088B20(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    sound_event(&mut mem, ctx, 1, [T6, T7, T8, T9], |_, _, _| {});
}

/// The event `kind` (a halfword) for the sound the player `a0` is at (its number `[player +
/// 0x3C]`, one of 0x30 bytes each from `[player + 0x40]`) is put in the player's queue
/// (`+0x14`), at once ([`func_8008FC3C`]). The event's words: the kind, the sound, what `value`
/// puts at `+0x28` of the frame. The registers: the kind, the sound's number, its offset, the
/// sound.
unsafe fn sound_event(m: &mut Mem, ctx: &mut RecompContext, kind: u64, [what, number, offset, sound]: [usize; 4], value: fn(&mut Mem, &mut RecompContext, u64)) {
    ctx.gpr[SP] = addu(ctx.gpr[SP], (-0x30i64) as u64);
    let sp = ctx.gpr[SP];
    sw(m, sp, 0x14, ctx.gpr[RA]);
    value(m, ctx, sp);
    let g = &mut ctx.gpr;
    let player = g[A0];
    g[V0] = lw(m, player, 0x40);
    g[what] = kind;
    sh(m, sp, 0x20, kind);
    g[number] = lw(m, player, 0x3C);
    g[offset] = s32((g[number] as u32).wrapping_mul(0x30));
    g[sound] = addu(g[offset], g[V0]);
    sw(m, sp, 0x24, g[sound]);
    call_with(m, ctx, imports::func_8008FC3C, &[addu(player, 0x14), addu(sp, 0x20), 0]);
    let g = &mut ctx.gpr;
    g[RA] = lw(m, sp, 0x14);
    g[SP] = addu(sp, 0x30);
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

/// `func_80088BFC(player)` (libaudio's `_sndpVoiceHandler`, by shape): the player of sounds is called by the
/// synthesizer (`[player + 0x38]`) at the time of its next event (at `+0x28`: a halfword kind, a sound, a word):
/// does it, and takes the next from its queue (`+0x14`, [`func_8008FD60`]) until one is later; that long, in
/// microseconds (`+0x4C`), is returned, and the player's time `+0x50` goes on by it. By the kind, `sound` (0x30 bytes)
/// being the event's and `[sound + 0x1C]` what it plays (envelope `+0`, volume `+0xC`, pan and
/// key `+0xC` ...):
/// - 0, play: a stopped sound (`+0x28` = 0) gets a voice ([`func_8008FF98`]), its wave ([`func_800900E0`]), pan,
///   attack volume within the attack's time, pitch and mix, and is playing (1); an event 6 for the decay after that time;
/// - 1, stop: a playing one goes down to 0 in the release's time and is stopping (2), an event 7 for the
///   end after it; at once if that is 0;
/// - 2, pan (`+0x2E`); 3, volume (`+0x2C`); 4, pitch (`+0x24`, at least the double `[0x800ADDC0]`, then the
///   float `[0x800ADDC8]`); 8, mix (`+0x2F`): kept, and done to a playing one;
/// - 5, the player's own: again in `+0x48` microseconds;
/// - 6, decay: down to the decay volume in the decay's time (none if -1), an event 1 for the stop after it;
/// - 7, end: the voice stopped and given back, the sound's other events gone, stopped (0).
///
/// Times are divided by the pitch and are at most 0x7FFFFFFF (if more than the double `[0x800ADD90]`).
///
/// QUIRK: a sound that gets no voice is playing all the same.
///
/// Frame (`sp - 0x108`): `f20` (64-bit) at `+0x18`, `s0`..`s7`, `fp`, `ra` at `+0x20`..`+0x44`, restored; the events it makes at
/// `+0xC0`, `+0xF4`, the voice's config at `+0xE0`. Leaves `v0`, `v1` the time, `t7`, `t8` the player's times, and
/// [`func_8008FD60`]'s registers.
///
/// Domain: the player, its queue with free events, its sounds and theirs, the synthesizer in RDRAM; pitches
/// not 0/0; a sound of an event 6 that plays something (the C doesn't look); an event later than now in the queue that
/// is no sound's (with none it goes on for ever). `osSetIntMask` is a double in the tests.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80088BFC(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    const KEPT: [(i32, usize); 10] = [(0x44, RA), (0x40, FP), (0x3C, S7), (0x38, S6), (0x34, S5), (0x30, S4), (0x2C, S3), (0x28, S2), (0x24, S1), (0x20, S0)];
    let g = &mut ctx.gpr;
    let (sp, player) = (subu(g[SP], 0x108), g[A0]);
    g[SP] = sp;
    for (off, r) in KEPT {
        sw(m, sp, off, g[r]);
    }
    sd(m, sp, 0x18, ctx.fpr[20].u64);
    ctx.fpr[20].u64 = ld(m, li(0x800A_DD90), 0);
    (g[S6], g[S4], g[S7], g[FP]) = (player, addu(player, 0x28), addu(player, 0x14), 1);
    loop {
        let g = &mut ctx.gpr;
        g[V0] = lh(m, player, 0x28);
        (g[AT], g[T6], g[A0]) = (5, 5, g[S7]);
        if g[V0] == 5 {
            sh(m, sp, 0xF4, 5);
            let later = lw(m, player, 0x48);
            event_later(m, ctx, addu(sp, 0xF4), later);
        } else {
            sound_does(m, ctx);
        }
        let (queue, event) = (ctx.gpr[S7], ctx.gpr[S4]);
        call_with(m, ctx, imports::func_8008FD60, &[queue, event]);
        sw(m, player, 0x4C, ctx.gpr[V0]);
        if ctx.gpr[V0] != 0 {
            break;
        }
    }
    let g = &mut ctx.gpr;
    g[T7] = lw(m, player, 0x50);
    g[T8] = addu(g[T7], g[V0]);
    sw(m, player, 0x50, g[T8]);
    for (off, r) in KEPT {
        g[r] = lw(m, sp, off);
    }
    ctx.fpr[20].u64 = ld(m, sp, 0x18);
    ctx.gpr[SP] = addu(sp, 0x108);
}

/// The event at `event` comes in the player's queue `s7`, `later` microseconds on.
unsafe fn event_later(m: &mut Mem, ctx: &mut RecompContext, event: u64, later: u64) {
    let queue = ctx.gpr[S7];
    call_with(m, ctx, imports::func_8008FC3C, &[queue, event, later]);
}

/// An event of the kind `t`'s value for the sound `s5`, at `[sp + 0xC0]`, `later` microseconds on.
unsafe fn sound_later(m: &mut Mem, ctx: &mut RecompContext, kind: u64, later: u64) {
    let (sp, sound) = (ctx.gpr[SP], ctx.gpr[S5]);
    sh(m, sp, 0xC0, kind);
    sw(m, sp, 0xC4, sound);
    event_later(m, ctx, addu(sp, 0xC0), later);
}

/// The microseconds `time` last at the sound `s5`'s pitch, to `r`; by way of `f[whole]`, `f[long]`, `f[at]`, `f[cut]`.
unsafe fn at_pitch(m: &mut Mem, ctx: &mut RecompContext, time: u64, r: usize, [whole, long, at, cut]: [usize; 4]) {
    let (g, f) = (&mut ctx.gpr, &mut ctx.fpr);
    f[2].set_u32l(lw(m, g[S5], 0x24) as u32);
    f[whole].set_u32l(time as u32);
    let micros = fpu::cvt_s_w(f[whole].u32l(), fpu::NEAREST);
    f[long].set_fl(micros);
    f[at].set_fl(micros / f[2].fl());
    f[0].set_d(f64::from(f[at].fl()));
    if f[20].d() < f[0].d() {
        g[r] = 0x7FFF_FFFF;
    } else {
        f[cut].set_u32l(fpu::trunc_w_d(f[0].d()));
        g[r] = s32(f[cut].u32l());
    }
}

/// `v1`, a pan less 0x40, within 0 and 0x7F, to `t0`; by way of `r`.
unsafe fn pan_within(g: &mut [u64; 32], r: usize) {
    g[T0] = 0x7F;
    g[V1] = subu(g[V1], 0x40);
    g[r] = sll(g[V1], 16);
    g[V1] = sra(g[r], 16);
    if (g[V1] as i64) <= 0 {
        g[V1] = 0;
    }
    g[AT] = slt(g[V1], 0x7F);
    if g[AT] != 0 {
        g[T0] = g[V1] & 0xFF;
    }
}

/// The sound `s5` ends: its voice is stopped and given back, its events are gone.
unsafe fn sound_ended(m: &mut Mem, ctx: &mut RecompContext) {
    let g = &mut ctx.gpr;
    let (sp, player, sound) = (g[SP], g[S6], g[S5]);
    for change in [imports::func_800903D0, imports::func_80090450] {
        let synth = lw(m, player, 0x38);
        call_with(m, ctx, change, &[synth, sound]);
    }
    let g = &mut ctx.gpr;
    (g[S2], g[S3]) = (g[S7], sound);
    sw(m, sp, 0x4C, g[S4]);
    call(imports::func_80088B70, m, ctx);
    ctx.gpr[S4] = lw(m, sp, 0x4C);
    sw(m, sound, 0x28, 0);
}

/// Does the event `s4` of the kind `v0`, of a sound ([`func_80088BFC`]).
unsafe fn sound_does(m: &mut Mem, ctx: &mut RecompContext) {
    let g = &mut ctx.gpr;
    let (player, event, kind) = (g[S6], g[S4], g[V0]);
    g[S5] = lw(m, player, 0x2C);
    let sound = g[S5];
    g[AT] = sltu(kind, 9);
    g[S1] = lw(m, sound, 0x1C);
    let plays = g[S1];
    if g[AT] == 0 {
        return;
    }
    g[T7] = sll(kind, 2);
    g[AT] = addu(li(0x800B_0000), g[T7]);
    g[T7] = subu(g[AT], 0x2268);
    match kind {
        0 => {
            g[T8] = lw(m, sound, 0x28);
            if g[T8] == 0 {
                if plays != 0 {
                    sound_starts(m, ctx);
                }
            }
        }
        1 => {
            g[T9] = lw(m, sound, 0x28);
            if g[T9] != 1 {
                return;
            }
            if plays == 0 {
                return;
            }
            g[T6] = lw(m, plays, 0);
            g[V0] = lw(m, g[T6], 8);
            let release = g[V0];
            at_pitch(m, ctx, release, A3, [6, 8, 10, 4]);
            let g = &mut ctx.gpr;
            g[S0] = g[A3];
            let (synth, time) = (lw(m, player, 0x38), g[A3]);
            call_with(m, ctx, imports::func_80090200, &[synth, sound, 0, time]);
            if ctx.gpr[S0] == 0 {
                sound_ended(m, ctx);
            } else {
                ctx.gpr[T8] = 7;
                sound_later(m, ctx, 7, time);
                ctx.gpr[T9] = 2;
                sw(m, sound, 0x28, 2);
            }
        }
        2 => {
            g[T7] = lw(m, sound, 0x28);
            g[T6] = lbu(m, event, 8);
            sb(m, sound, 0x2E, g[T6]);
            if g[T7] != 1 {
                return;
            }
            if plays == 0 {
                return;
            }
            g[T9] = lbu(m, plays, 0xC);
            g[T8] = g[T6];
            g[V1] = addu(g[T8], g[T9]);
            pan_within(g, T6);
            let (synth, pan) = (lw(m, player, 0x38), g[T0] & 0xFF);
            call_with(m, ctx, imports::func_80090170, &[synth, sound, pan]);
        }
        3 => {
            g[T8] = lw(m, sound, 0x28);
            g[T7] = lh(m, event, 8);
            sh(m, sound, 0x2C, g[T7]);
            if g[T8] != 1 || plays == 0 {
                return;
            }
            g[T9] = lw(m, plays, 0);
            g[T7] = lh(m, sound, 0x2C);
            g[AT] = 0x7F;
            g[T6] = lbu(m, g[T9], 0xD);
            g[T0] = multu(g[T6], g[T7]).0;
            g[T8] = div(g[T0], 0x7F).0;
            g[T9] = sra(sll(g[T8], 16), 16);
            let (synth, volume) = (lw(m, player, 0x38), g[T9]);
            call_with(m, ctx, imports::func_80090200, &[synth, sound, volume, 0x3E8]);
        }
        4 => sound_pitched(m, ctx),
        6 => sound_decays(m, ctx),
        7 => sound_ended(m, ctx),
        8 => {
            g[T6] = lw(m, sound, 0x28);
            g[T9] = lbu(m, event, 8);
            sb(m, sound, 0x2F, g[T9]);
            if g[T6] == 1 {
                let (synth, mix) = (lw(m, player, 0x38), g[T9]);
                call_with(m, ctx, imports::func_80090330, &[synth, sound, mix]);
            }
        }
        _ => {}
    }
}

/// The stopped sound `s5` starts what it plays, `s1`.
unsafe fn sound_starts(m: &mut Mem, ctx: &mut RecompContext) {
    let g = &mut ctx.gpr;
    let (sp, player, sound, plays) = (g[SP], g[S6], g[S5], g[S1]);
    sh(m, sp, 0xE2, 0);
    g[T9] = lh(m, sound, 0x20);
    sb(m, sp, 0xE4, 0);
    sh(m, sp, 0xE0, g[T9]);
    let synth = lw(m, player, 0x38);
    call_with(m, ctx, imports::func_8008FF98, &[synth, sound, addu(sp, 0xE0)]);
    let g = &mut ctx.gpr;
    // The attack's volume by the sound's, the pan of both.
    g[A3] = lw(m, plays, 0);
    g[T7] = lh(m, sound, 0x2C);
    g[T6] = lbu(m, g[A3], 0xC);
    g[T8] = multu(g[T6], g[T7]).0;
    g[T9] = div(g[T8], 0x7F).0;
    sh(m, sp, 0xBA, g[T9]);
    g[T7] = lbu(m, plays, 0xC);
    g[T6] = lbu(m, sound, 0x2E);
    g[V1] = addu(g[T6], g[T7]);
    pan_within(g, T8);
    ctx.fpr[4].set_u32l(lw(m, sound, 0x24) as u32);
    sw(m, sp, 0xD0, u64::from(ctx.fpr[4].u32l()));
    g[S0] = lw(m, g[A3], 0);
    let (synth, wave) = (lw(m, player, 0x38), lw(m, plays, 8));
    sb(m, sp, 0xD7, g[T0]);
    call_with(m, ctx, imports::func_800900E0, &[synth, sound, wave]);
    let pan = lbu(m, sp, 0xD7);
    sw(m, sound, 0x28, ctx.gpr[FP]);
    let synth = lw(m, player, 0x38);
    call_with(m, ctx, imports::func_80090170, &[synth, sound, pan]);
    let (synth, volume, attack) = (lw(m, player, 0x38), lh(m, sp, 0xBA), ctx.gpr[S0]);
    call_with(m, ctx, imports::func_80090200, &[synth, sound, volume, attack]);
    let (synth, pitch) = (lw(m, player, 0x38), lw(m, sp, 0xD0));
    call_with(m, ctx, imports::func_800902A0, &[synth, sound, pitch]);
    let (synth, mix) = (lw(m, player, 0x38), lbu(m, sound, 0x2F));
    call_with(m, ctx, imports::func_80090330, &[synth, sound, mix]);
    // The decay after the attack.
    let g = &mut ctx.gpr;
    g[T6] = 6;
    g[T7] = lw(m, plays, 0);
    g[V0] = lw(m, g[T7], 0);
    let attack = g[V0];
    at_pitch(m, ctx, attack, A2, [6, 8, 10, 4]);
    let later = ctx.gpr[A2];
    sound_later(m, ctx, 6, later);
}

/// The sound `s5` gets the pitch of the event `s4`, 1e-4 at least (a double and a float).
unsafe fn sound_pitched(m: &mut Mem, ctx: &mut RecompContext) {
    let (g, f) = (&mut ctx.gpr, &mut ctx.fpr);
    let (player, sound) = (g[S6], g[S5]);
    f[0].set_u32l(lw(m, g[S4], 8) as u32);
    sw(m, sound, 0x24, u64::from(f[0].u32l()));
    f[8].u64 = ld(m, li(0x800A_DDC0), 0);
    f[6].set_d(f64::from(f[0].fl()));
    g[AT] = li(0x800B_0000);
    if f[6].d() < f[8].d() {
        f[10].set_u32l(lw(m, li(0x800A_DDC8), 0) as u32);
        sw(m, sound, 0x24, u64::from(f[10].u32l()));
    }
    g[T8] = lw(m, sound, 0x28);
    if g[T8] == 1 {
        let (synth, pitch) = (lw(m, player, 0x38), lw(m, sound, 0x24));
        call_with(m, ctx, imports::func_800902A0, &[synth, sound, pitch]);
    }
}

/// The sound `s5` goes on from its attack: down in the decay's time, if that has an end.
unsafe fn sound_decays(m: &mut Mem, ctx: &mut RecompContext) {
    let g = &mut ctx.gpr;
    let (player, sound) = (g[S6], g[S5]);
    g[A3] = lw(m, g[S1], 0);
    g[AT] = u64::MAX;
    g[V1] = lw(m, g[A3], 4);
    if g[V1] == u64::MAX {
        return;
    }
    let decay = g[V1];
    g[T6] = lbu(m, g[A3], 0xD);
    g[T7] = lh(m, sound, 0x2C);
    g[AT] = 0x7F;
    g[T0] = div(multu(g[T6], g[T7]).0, 0x7F).0;
    g[T6] = sra(sll(g[T0], 16), 16);
    let volume = g[T6];
    at_pitch(m, ctx, decay, A3, [4, 6, 8, 10]);
    let g = &mut ctx.gpr;
    g[S0] = g[A3];
    let (synth, time) = (lw(m, player, 0x38), g[A3]);
    call_with(m, ctx, imports::func_80090200, &[synth, sound, volume, time]);
    sound_later(m, ctx, 1, time);
}

/// `func_80089144(player, config)` (libaudio's `alSndpNew`, by shape): a player of sounds: `[config]` of
/// them, 0x30 bytes each at `[player + 0x40]`, their word `+0x1C` cleared; none is the target
/// (`+0x3C` = -1); `[config + 4]` events for its queue `+0x14` ([`func_8008FDEC`]), 0x1C bytes each, all from the heap
/// `[config + 8]` ([`func_80087FC0`]); a frame every 16000 (`+0x48`). It is a client of the driver
/// ([`func_8008FE60`]) with the handler `0x80088BFC`, and its first event is of the kind 5, a
/// frame from now ([`func_8008FC3C`]), made its next at once ([`func_8008FD60`]).
///
/// Frame (`sp - 0x48`): `s0`, `ra` at `+0x20`, `+0x24`, restored; the queue at `+0x28`, the event at `+0x34`;
/// `config` in its home slot. Leaves the callees' registers.
///
/// Domain: the callees'; the heap with enough room (no check).
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80089144(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x48i64) as u64);
    let (sp, player, config) = (g[SP], g[A0], g[A1]);
    sw(m, sp, 0x24, g[RA]);
    sw(m, sp, 0x20, g[S0]);
    (g[S0], g[T0]) = (player, config);
    let sounds = lw(m, config, 0);
    sw(m, player, 0x3C, u64::MAX);
    sw(m, player, 0x48, 0x3E80);
    sw(m, player, 0x44, sounds);
    let bytes = sll(lw(m, config, 0).wrapping_mul(3), 4);
    let heap = lw(m, config, 8);
    sw(m, sp, 0x10, bytes);
    sw(m, sp, 0x4C, config);
    call_with(m, ctx, imports::func_80087FC0, &[0, 0, heap, 1]);
    let first = ctx.gpr[V0];
    sw(m, player, 0x40, first);
    let mut k = 0;
    let mut sound = first;
    if lw(m, config, 0) != 0 {
        loop {
            sw(m, sound, 0x1C, 0);
            k = addu(k, 1);
            sound = addu(sound, 0x30);
            if k >= lw(m, config, 0) {
                break;
            }
        }
    }
    let g = &mut ctx.gpr;
    g[V1] = k;
    if k != 0 {
        g[T3] = lw(m, config, 0);
    }
    (g[T4], g[T5]) = (lw(m, config, 4), sll(lw(m, config, 4).wrapping_mul(7), 2));
    let heap = lw(m, config, 8);
    sw(m, sp, 0x4C, config);
    sw(m, sp, 0x10, g[T5]);
    call_with(m, ctx, imports::func_80087FC0, &[0, 0, heap, 1]);
    ctx.gpr[T0] = config;
    let (queue, items) = (addu(player, 0x14), ctx.gpr[V0]);
    let events = lw(m, config, 4);
    sw(m, sp, 0x28, queue);
    call_with(m, ctx, imports::func_8008FDEC, &[queue, items, events]);
    (ctx.gpr[T6], ctx.gpr[T7]) = (li(0x800A_0000), li(0x8008_8BFC));
    let driver = lw(m, li(0x800A_6990), 0);
    sw(m, player, 0, 0);
    sw(m, player, 8, li(0x8008_8BFC));
    sw(m, player, 4, player);
    sw(m, player, 0x38, driver);
    call_with(m, ctx, imports::func_8008FE60, &[driver, player]);
    ctx.gpr[T8] = 5;
    sh(m, sp, 0x34, 5);
    let later = lw(m, player, 0x48);
    call_with(m, ctx, imports::func_8008FC3C, &[queue, addu(sp, 0x34), later]);
    call_with(m, ctx, imports::func_8008FD60, &[queue, addu(player, 0x28)]);
    let g = &mut ctx.gpr;
    sw(m, player, 0x4C, g[V0]);
    g[RA] = lw(m, sp, 0x24);
    g[S0] = lw(m, sp, 0x20);
    g[SP] = addu(sp, 0x48);
}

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

/// `func_80089610(player, x)` (libaudio's `alSndpSetFXMix`, by shape): the event 8
/// with the byte `x` for the player's sound ([`sound_event`]).
///
/// Frame, domain: [`func_80088B20`]'s; `x` in its home slot.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80089610(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    sound_event(&mut mem, ctx, 8, [T6, T7, T8, T9], byte_value);
}

/// The byte `a1` (`t0`) of a [`sound_event`].
fn byte_value(m: &mut Mem, ctx: &mut RecompContext, sp: u64) {
    let g = &mut ctx.gpr;
    sw(m, sp, 0x34, g[A1]);
    g[T0] = g[A1];
    sb(m, sp, 0x28, g[T0]);
}

/// `func_80089670(player, x)` (libaudio's `alSndpSetVol`, by shape): the event 3 with the
/// halfword `x` for the player's sound ([`sound_event`]).
///
/// Frame, domain: [`func_80088B20`]'s; `x` in its home slot.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80089670(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    sound_event(&mut mem, ctx, 3, [T7, T8, T9, T1], |m, ctx, sp| {
        let g = &mut ctx.gpr;
        sw(m, sp, 0x34, g[A1]);
        g[T6] = g[A1];
        sh(m, sp, 0x28, g[T6]);
    });
}

/// `func_800896D0(player, x)` (libaudio's `alSndpSetPitch`, by shape): the event 4 with the
/// float `x` (in `a1`, then `f12`) for the player's sound ([`sound_event`]).
///
/// Frame, domain: [`func_80088B20`]'s.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_800896D0(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    sound_event(&mut mem, ctx, 4, [T6, T7, T8, T9], |m, ctx, sp| {
        ctx.fpr[12].set_u32l(ctx.gpr[A1] as u32);
        sw(m, sp, 0x28, u64::from(ctx.fpr[12].u32l()));
    });
}

/// `func_80089730(player, x)` (libaudio's `alSndpSetPan`, by shape): the event 2 with the byte
/// `x` for the player's sound ([`sound_event`]).
///
/// Frame, domain: [`func_80088B20`]'s; `x` in its home slot.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80089730(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    sound_event(&mut mem, ctx, 2, [T6, T7, T8, T9], byte_value);
}

/// `func_80089790(player)` (libaudio's `alSndpPlay`, by shape): the event 0 (play) for the
/// player's sound, if its state (the word `+0x28`) is 0, stopped.
///
/// Frame (`sp - 0x30`): `ra` at `+0x14`, restored; the event at `+0x20`. Leaves `v1 = 0x30`
/// and the sound (`t8`), its word (`t9`) without the event, else the callee's registers.
///
/// Domain: [`func_80088B20`]'s.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80089790(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x30i64) as u64);
    let (sp, player) = (g[SP], g[A0]);
    let offset = |g: &[u64; 32], r: usize| s32((g[r] as u32).wrapping_mul(0x30));
    sw(m, sp, 0x14, g[RA]);
    g[T6] = lw(m, player, 0x3C);
    g[V1] = 0x30;
    g[V0] = lw(m, player, 0x40);
    g[T7] = offset(g, T6);
    g[T8] = addu(g[T7], g[V0]);
    g[T9] = lw(m, g[T8], 0x28);
    if g[T9] == 0 {
        sh(m, sp, 0x20, 0);
        g[T0] = lw(m, player, 0x3C);
        g[T1] = offset(g, T0);
        g[T2] = addu(g[T1], g[V0]);
        sw(m, sp, 0x24, g[T2]);
        call_with(m, ctx, imports::func_8008FC3C, &[addu(player, 0x14), addu(sp, 0x20), 0]);
    }
    let g = &mut ctx.gpr;
    g[RA] = lw(m, sp, 0x14);
    g[SP] = addu(sp, 0x30);
}

/// `func_80089800(many)` (libultra's `osContSetCh`, by shape): from now on `many` controllers are asked
/// (its low byte, at most 4, at `0x80149CB1`), and whatever was asked last is forgotten (0xFE at
/// `0x80149CB0`), the serial interface held meanwhile ([`func_800905F0`], [`func_80090634`]). Returns 0.
///
/// Frame (`sp - 0x20`): `ra` at `+0x14`, restored; the 0 at `+0x1C`; `many` in its home slot. Leaves the
/// callees' registers.
///
/// Domain: the callees'.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80089800(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x20i64) as u64);
    let sp = g[SP];
    sw(m, sp, 0x14, g[RA]);
    sw(m, sp, 0x20, g[A0]);
    sw(m, sp, 0x1C, 0);
    call(imports::func_800905F0, m, ctx);
    let g = &mut ctx.gpr;
    g[T6] = lbu(m, sp, 0x23);
    let many = if g[T6] < 5 { T8 } else { T7 };
    g[many] = g[T6].min(4);
    sb(m, li(PADS_ASKED), 0, g[many]);
    (g[T9], g[AT]) = (0xFE, li(0x8015_0000));
    sb(m, li(PAD_COMMAND), 0, 0xFE);
    call(imports::func_80090634, m, ctx);
    let g = &mut ctx.gpr;
    g[RA] = lw(m, sp, 0x14);
    g[V0] = lw(m, sp, 0x1C);
    g[SP] = addu(sp, 0x20);
}

/// `func_80089870(mq, there, status)` (libultra's `osContInit`, by shape): once only (`[0x800A69B0]`), the
/// controllers are looked for. If the machine has run for less than half a second (`0x165A0BC` counts,
/// [`func_80090660`]) the rest of that is waited for, with a timer of its own ([`func_800906F0`]). Then up to 4
/// controllers (the byte `0x80149CB1`) are asked for their status ([`func_80089AB0`], a transfer each way, each
/// waited for on `mq`) and the answer goes to `there` and `status` ([`func_800899E0`]); the last command is 0;
/// the serial interface's queue is made ([`func_800905A0`]) and that of the EEPROM's timer (`0x80149CD8`, one
/// message). Returns what the second transfer's start returned, 0 if it was done before.
///
/// Frame (`sp - 0x70`): `ra` at `+0x24`, restored; the timer's queue at `+0x28`, the timer at `+0x40`, the time at
/// `+0x60`, the result at `+0x68`, a message at `+0x6C`; the arguments in their home slots. Leaves the callees'
/// registers.
///
/// Domain: the callees'; `mq` gets the two messages, the timer its own.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80089870(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x70i64) as u64);
    let sp = g[SP];
    g[T6] = lw(m, li(0x800A_69B0), 0);
    for (off, r) in [(0x24, RA), (0x70, A0), (0x74, A1), (0x78, A2)] {
        sw(m, sp, off, g[r]);
    }
    sw(m, sp, 0x68, 0);
    if g[T6] != 0 {
        g[V0] = 0;
    } else {
        g[T7] = 1;
        g[AT] = li(0x800A_0000);
        sw(m, li(0x800A_69B0), 0, 1);
        call(imports::func_80090660, m, ctx);
        let g = &mut ctx.gpr;
        sw(m, sp, 0x60, g[V0]);
        sw(m, sp, 0x64, g[V1]);
        (g[T8], g[T9]) = (lw(m, sp, 0x60), lw(m, sp, 0x64));
        g[AT] = li(0x165_0000);
        if g[T8] == 0 {
            g[AT] = sltu(g[T9], HALF_A_SECOND);
            if g[AT] != 0 {
                rest_of_start(m, ctx, sp);
            }
        }
        g_set(ctx, &[(T8, 4), (AT, li(0x8015_0000))]);
        sb(m, li(0x8014_9CB1), 0, 4);
        call_with(m, ctx, imports::func_80089AB0, &[0]);
        for way in [1, 0] {
            call_with(m, ctx, imports::func_800907D0, &[way, li(CONTROLLER_RAM)]);
            sw(m, sp, 0x68, ctx.gpr[V0]);
            let mq = lw(m, sp, 0x70);
            call_with(m, ctx, imports::func_80087E80, &[mq, addu(sp, 0x6C), 1]);
        }
        let to = [lw(m, sp, 0x74), lw(m, sp, 0x78)];
        call_with(m, ctx, imports::func_800899E0, &to);
        ctx.gpr[AT] = li(0x8015_0000);
        sb(m, li(LAST_COMMAND), 0, 0);
        call(imports::func_800905A0, m, ctx);
        call_with(m, ctx, imports::func_800880E0, &[li(EEPROM_QUEUE), li(0x8014_9CF0), 1]);
        ctx.gpr[V0] = lw(m, sp, 0x68);
    }
    let g = &mut ctx.gpr;
    g[RA] = lw(m, sp, 0x24);
    g[SP] = addu(sp, 0x70);
}

/// The queue of the timer [`func_8008C190`] waits for after each block, and the timer.
const EEPROM_QUEUE: u32 = 0x8014_9CD8;
const EEPROM_TIMER: u32 = 0x8014_9CB8;

/// Half a second in counts, for [`func_80089870`].
const HALF_A_SECOND: u64 = 0x165_A0BC;

fn g_set(ctx: &mut RecompContext, to: &[(usize, u64)]) {
    for &(r, v) in to {
        ctx.gpr[r] = v;
    }
}

/// [`func_80089870`] waits until half a second has passed since the start: a timer
/// (`sp + 0x40`) for the rest, its queue (`sp + 0x28`), the message.
unsafe fn rest_of_start(m: &mut Mem, ctx: &mut RecompContext, sp: u64) {
    let (queue, message) = (addu(sp, 0x28), addu(sp, 0x6C));
    call_with(m, ctx, imports::func_800880E0, &[queue, message, 1]);
    let g = &mut ctx.gpr;
    (g[T0], g[T1]) = (lw(m, sp, 0x60), lw(m, sp, 0x64));
    (g[T2], g[T3], g[T4], g[T5], g[T6], g[T7]) = (0, HALF_A_SECOND, 0, 0, queue, message);
    g[AT] = sltu(g[T3], g[T1]);
    let rest = [subu(subu(0, g[T0]), g[AT]), subu(g[T3], g[T1])];
    for (off, v) in [(0x1C, message), (0x18, queue), (0x14, 0), (0x10, 0)] {
        sw(m, sp, off, v);
    }
    // (The second argument is a hole before the 64-bit one: `a1` is what the callee left.)
    (g[A0], g[A2], g[A3]) = (addu(sp, 0x40), rest[0], rest[1]);
    call(imports::func_800906F0, m, ctx);
    call_with(m, ctx, imports::func_80087E80, &[queue, message, 1]);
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

/// `func_80089BB0(mq)` (libultra's `osContStartReadData`, by shape): the controllers' buttons
/// are asked for. With the serial interface to itself ([`func_800905F0`]), unless the last
/// command `[0x80149CB0]` was the same (1) the read record is packed ([`func_80089CC0`]) and
/// sent to the PIF (`func_800907D0`), and the message that it is there taken from `mq`; then
/// the PIF's answer is fetched to `0x80149C70`. Returns what that start did (0, or -1 if
/// busy); its message is for the caller.
///
/// Frame (`sp - 0x20`): `ra` at `+0x14`, restored; the result at `+0x1C`; `mq` in its home slot.
/// Leaves the callees' registers.
///
/// Domain: the callees' (`mq` holds a message already, for a first command).
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80089BB0(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x20i64) as u64);
    let sp = g[SP];
    sw(m, sp, 0x14, g[RA]);
    sw(m, sp, 0x20, g[A0]);
    call(imports::func_800905F0, m, ctx);
    let g = &mut ctx.gpr;
    g[T6] = lbu(m, li(LAST_COMMAND), 0);
    g[AT] = 1;
    if g[T6] != g[AT] {
        call(imports::func_80089CC0, m, ctx);
        call_with(m, ctx, imports::func_800907D0, &[1, li(CONTROLLER_RAM)]);
        let mq = lw(m, sp, 0x20);
        call_with(m, ctx, imports::func_80087E80, &[mq, 0, 1]);
    }
    call_with(m, ctx, imports::func_800907D0, &[0, li(CONTROLLER_RAM)]);
    let g = &mut ctx.gpr;
    g[T7] = 1;
    g[AT] = li(0x8015_0000);
    sw(m, sp, 0x1C, g[V0]);
    sb(m, li(LAST_COMMAND), 0, g[T7]);
    call(imports::func_80090634, m, ctx);
    let g = &mut ctx.gpr;
    g[RA] = lw(m, sp, 0x14);
    g[V0] = lw(m, sp, 0x1C);
    g[SP] = addu(sp, 0x20);
}

/// `__osContPifRam`: the PIF's 64 bytes for the controllers.
const CONTROLLER_RAM: u32 = 0x8014_9C70;
/// `__osContLastCmd`, a byte.
const LAST_COMMAND: u32 = 0x8014_9CB0;
/// The PIF's 64 bytes for the packs.
const PACK_RAM: u32 = 0x8014_D720;
/// The serial interface's access queue.
const ACCESS_QUEUE: u32 = 0x8014_C3B8;

/// `func_80089C34(pads)` (libultra's `osContGetReadData`, by shape): what the PIF answered
/// ([`func_80089BB0`]) for each controller, as many as the byte `[0x80149CB1]` (read again
/// after each): 6 bytes at `pads`, the buttons (a halfword), the stick's x and y, the error
/// (`+4`, bits 6 and 7 of the answer's third byte, shifted by 4); with an error only that.
///
/// Frame (`sp - 0x10`): the answer's 8 bytes at `+4`. Leaves the scratch registers as the C does.
///
/// Domain: `pads` in RDRAM.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80089C34(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[A1] = li(0x8014_9CB1);
    g[T6] = lbu(m, g[A1], 0);
    g[V0] = li(CONTROLLER_RAM);
    g[V1] = 0;
    g[SP] = addu(g[SP], (-0x10i64) as u64);
    let sp = g[SP];
    if g[T6] != 0 {
        g[A2] = addu(sp, 4);
        loop {
            g[AT] = lwl(m, g[AT], g[V0], 0);
            g[AT] = lwr(m, g[AT], g[V0], 3);
            sw(m, sp, 4, g[AT]);
            g[T8] = lwl(m, g[T8], g[V0], 4);
            g[T8] = lwr(m, g[T8], g[V0], 7);
            sw(m, sp, 8, g[T8]);
            g[T9] = lbu(m, sp, 6);
            g[T0] = g[T9] & 0xC0;
            g[T1] = sra(g[T0], 4);
            g[T2] = g[T1] & 0xFF;
            sb(m, g[A0], 4, g[T1]);
            if g[T2] == 0 {
                g[T3] = lhu(m, sp, 8);
                sh(m, g[A0], 0, g[T3]);
                g[T4] = lb(m, sp, 0xA);
                sb(m, g[A0], 2, g[T4]);
                g[T5] = lb(m, sp, 0xB);
                sb(m, g[A0], 3, g[T5]);
            }
            g[T6] = lbu(m, g[A1], 0);
            g[V1] = addu(g[V1], 1);
            g[V0] = addu(g[V0], 8);
            g[AT] = slt(g[V1], g[T6]);
            g[A0] = addu(g[A0], 6);
            if g[AT] == 0 {
                break;
            }
        }
    }
    g[SP] = addu(sp, 0x10);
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

/// `func_80089D90(queue, pack, channel)` (libultra's `osPfsInitPak`, by shape): the pack of controller `channel`
/// is found: asked for ([`func_80090880`], between [`func_800905F0`] and [`func_80090634`]), its queue, channel
/// and bank (0xFF, none chosen) set in `pack`, known ([`func_800910D4`]) and made whole ([`func_80091630`]), its
/// flag 1 (known) set. Returns 0 or the error.
///
/// Frame (`sp - 0x20`): `ra` at `+0x14`, restored; the result at `+0x1C`; the arguments in their home slots.
/// Leaves the callees' registers.
///
/// Domain: the callees'.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80089D90(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x20i64) as u64);
    let (sp, channel) = (g[SP], g[A2]);
    for (off, r) in [(0x14, RA), (0x20, A0), (0x24, A1), (0x28, A2)] {
        sw(m, sp, off, g[r]);
    }
    sw(m, sp, 0x1C, 0);
    call(imports::func_800905F0, m, ctx);
    let queue = lw(m, sp, 0x20);
    call_with(m, ctx, imports::func_80090880, &[queue, s32(channel as u32)]);
    sw(m, sp, 0x1C, ctx.gpr[V0]);
    call(imports::func_80090634, m, ctx);
    let g = &mut ctx.gpr;
    g[T6] = lw(m, sp, 0x1C);
    g[V0] = g[T6];
    if g[T6] == 0 {
        let pack = lw(m, sp, 0x24);
        g[T7] = lw(m, sp, 0x20);
        g[T8] = pack;
        g[T2] = 0xFF;
        sw(m, pack, 4, g[T7]);
        (g[T0], g[T1], g[T3]) = (pack, pack, pack);
        g[T9] = lw(m, sp, 0x28);
        sw(m, pack, 8, g[T9]);
        sw(m, pack, 0, 0);
        sb(m, pack, 0x65, g[T2]);
        call_with(m, ctx, imports::func_800910D4, &[pack]);
        let g = &mut ctx.gpr;
        sw(m, sp, 0x1C, g[V0]);
        g[T4] = lw(m, sp, 0x1C);
        g[V0] = g[T4];
        if g[T4] == 0 {
            call_with(m, ctx, imports::func_80091630, &[pack]);
            let g = &mut ctx.gpr;
            g[T5] = pack;
            sw(m, sp, 0x1C, g[V0]);
            g[T6] = lw(m, pack, 0);
            g[T7] = g[T6] | 1;
            sw(m, pack, 0, g[T7]);
            g[V0] = lw(m, sp, 0x1C);
        }
    }
    let g = &mut ctx.gpr;
    g[RA] = lw(m, sp, 0x14);
    g[SP] = addu(sp, 0x20);
}

/// `func_80089E50(pack, most, used)` (libultra's `osPfsNumFiles`, by shape): how many files a pack may
/// have (`[pack + 0x50]`) goes to `most`, how many there are, those of its directory whose game (`+0`) and
/// company (`+4`) aren't 0, to `used`. 0, 5 without a pack ready (bit 0 of `[pack]`), or what went wrong with
/// it.
///
/// Frame (`sp - 0x58`): `s0`..`s3`, `ra` at `+0x14`..`+0x24`, restored; an entry of the directory at `+0x30`;
/// `most`, `used` in their home slots. Leaves the callees' registers.
///
/// Domain: the callees'.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80089E50(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    const SAVED: [(i32, usize); 5] = [(0x24, RA), (0x20, S3), (0x1C, S2), (0x18, S1), (0x14, S0)];
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x58i64) as u64);
    let sp = g[SP];
    for (off, r) in SAVED.into_iter().chain([(0x5C, A1), (0x60, A2)]) {
        sw(m, sp, off, g[r]);
    }
    files_counted(m, ctx);
    let g = &mut ctx.gpr;
    for (off, r) in SAVED {
        g[r] = lw(m, sp, off);
    }
    g[SP] = addu(sp, 0x58);
}

/// What [`func_80089E50`] is about.
unsafe fn files_counted(m: &mut Mem, ctx: &mut RecompContext) {
    let g = &mut ctx.gpr;
    let (sp, pack) = (g[SP], g[A0]);
    let entry = addu(sp, 0x30);
    g[T6] = lw(m, pack, 0);
    g[T7] = g[T6] & 1;
    (g[S1], g[S2]) = (pack, 0);
    if g[T7] == 0 {
        g[V0] = 5;
        return;
    }
    if !pack_ready(m, ctx, pack, T8) {
        return;
    }
    let g = &mut ctx.gpr;
    g[T9] = lw(m, pack, 0x50);
    (g[S0], g[S3]) = (0, entry);
    if g[T9] as i64 > 0 {
        loop {
            let g = &mut ctx.gpr;
            g[T0] = lw(m, pack, 0x5C);
            let [first, k] = [g[T0], g[S0]];
            let wrong = entry_read(m, ctx, pack, first, k, entry, T1);
            let g = &mut ctx.gpr;
            g[T2] = lhu(m, sp, 0x34);
            if wrong {
                return;
            }
            g[T3] = lw(m, sp, 0x30);
            if g[T2] != 0 && g[T3] != 0 {
                g[S2] = addu(g[S2], 1);
            }
            g[T4] = lw(m, pack, 0x50);
            g[S0] = addu(g[S0], 1);
            g[AT] = slt(g[S0], g[T4]);
            if g[AT] == 0 {
                break;
            }
        }
    }
    let g = &mut ctx.gpr;
    (g[T5], g[V0]) = (lw(m, sp, 0x60), 0);
    sw(m, g[T5], 0, g[S2]);
    g[T7] = lw(m, sp, 0x5C);
    g[T6] = lw(m, pack, 0x50);
    sw(m, g[T7], 0, g[T6]);
}

/// `func_80089F70(pack, file, state)` (libultra's `osPfsFileState`, by shape): what a pack's file is, to
/// `state`: `+0` its bytes (0x100 a page), `+4` its game, `+8` its company, `+0xA` its extension (4), `+0xE` its
/// name (16). The pages, from the one in its entry, are followed through the tables of pages
/// ([`func_80091354`]) to one below the first there may be (`[pack + 0x60]`), 1 at the end of a file. 0; 5
/// without a pack ready, such a number or such a file; 3 if it ends otherwise; or what went wrong with
/// the pack.
///
/// Frame (`sp - 0x160`): `s0`..`s4`, `ra` at `+0x18`..`+0x2C`, restored; the page at `+0x34`, the file's entry at
/// `+0x38`, a table at `+0x58`; `state` in its home slot. Leaves the callees' registers.
///
/// Domain: pages that come to an end (else it doesn't return); the callees'.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80089F70(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    const SAVED: [(i32, usize); 6] = [(0x2C, RA), (0x28, S4), (0x24, S3), (0x20, S2), (0x1C, S1), (0x18, S0)];
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x160i64) as u64);
    let sp = g[SP];
    for (off, r) in SAVED.into_iter().chain([(0x168, A2)]) {
        sw(m, sp, off, g[r]);
    }
    file_told(m, ctx);
    let g = &mut ctx.gpr;
    for (off, r) in SAVED {
        g[r] = lw(m, sp, off);
    }
    g[SP] = addu(sp, 0x160);
}

/// What [`func_80089F70`] is about.
unsafe fn file_told(m: &mut Mem, ctx: &mut RecompContext) {
    let g = &mut ctx.gpr;
    let (sp, pack, file) = (g[SP], g[A0], g[A1]);
    let (page, table) = (addu(sp, 0x34), addu(sp, 0x58));
    g[T6] = lw(m, pack, 0x50);
    (g[S0], g[S3]) = (file, pack);
    g[AT] = slt(file, g[T6]);
    if g[AT] != 0 && file as i64 >= 0 {
        g[T7] = lw(m, pack, 0);
        g[T8] = g[T7] & 1;
    } else {
        g[V0] = 5;
        return;
    }
    if g[T8] == 0 {
        g[V0] = 5;
        return;
    }
    if !pack_ready(m, ctx, pack, T9) {
        return;
    }
    ctx.gpr[T0] = lw(m, pack, 0x5C);
    let first = ctx.gpr[T0];
    let wrong = entry_read(m, ctx, pack, first, file, addu(sp, 0x38), T1);
    let g = &mut ctx.gpr;
    g[T2] = lhu(m, sp, 0x3C);
    if wrong {
        return;
    }
    g[T3] = lw(m, sp, 0x38);
    if g[T2] == 0 || g[T3] == 0 {
        g[V0] = 5;
        return;
    }
    g[T4] = addu(sp, 0x3E);
    g[AT] = lhu(m, sp, 0x3E);
    (g[S0], g[S1], g[S2], g[S4]) = (0xFF, table, 0, page);
    sh(m, page, 0, g[AT]);
    loop {
        let g = &mut ctx.gpr;
        (g[T7], g[T8], g[T9]) = (lhu(m, page, 0), lw(m, pack, 0x60), lbu(m, page, 0));
        g[AT] = slt(g[T7], g[T8]);
        (g[A0], g[A1]) = (pack, table);
        if g[AT] != 0 {
            break;
        }
        g[A2] = 0;
        if g[S0] != g[T9] {
            g[S0] = g[T9];
            let bank = g[T9];
            call_with(m, ctx, imports::func_80091354, &[pack, table, 0, bank]);
            if ctx.gpr[V0] != 0 {
                return;
            }
        }
        let g = &mut ctx.gpr;
        g[T0] = lbu(m, sp, 0x35);
        g[S2] = addu(g[S2], 1);
        g[T1] = sll(g[T0], 1);
        g[T2] = addu(table, g[T1]);
        g[AT] = lhu(m, g[T2], 0);
        sh(m, page, 0, g[AT]);
    }
    let g = &mut ctx.gpr;
    g[T4] = lhu(m, page, 0);
    let state = lw(m, sp, 0x168);
    (g[AT], g[V0]) = (1, state);
    g[T6] = sll(g[S2], 8);
    if g[T4] != 1 {
        g[V0] = 3;
        return;
    }
    sw(m, state, 0, g[T6]);
    g[T7] = lhu(m, sp, 0x3C);
    sh(m, state, 8, g[T7]);
    g[T8] = lw(m, sp, 0x38);
    sw(m, state, 4, g[T8]);
    call_with(m, ctx, imports::func_80092250, &[addu(sp, 0x48), addu(state, 0xE), 0x10]);
    let state = lw(m, sp, 0x168);
    call_with(m, ctx, imports::func_80092250, &[addu(sp, 0x44), addu(state, 0xA), 4]);
    ctx.gpr[V0] = 0;
}

/// `func_8008A150(pack, left)` (libultra's `osPfsFreeBlocks`, by shape): the bytes free on a pack, 0x100 for
/// each page that is 3 in the tables of its banks (`[pack + 0x64]`, [`func_80091354`]; the first from
/// `[pack + 0x60]`, the others from 1), to `left`. 0, 5 without a pack ready, or what went wrong with it.
///
/// Frame (`sp - 0x150`): `s0`..`s5`, `ra` at `+0x14`..`+0x2C`, restored; a table at `+0x48`; `left` in its home
/// slot. Leaves the callees' registers.
///
/// Domain: the callees'; a first page that isn't negative.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8008A150(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    const SAVED: [(i32, usize); 7] = [(0x2C, RA), (0x28, S5), (0x24, S4), (0x20, S3), (0x1C, S2), (0x18, S1), (0x14, S0)];
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x150i64) as u64);
    let sp = g[SP];
    for (off, r) in SAVED.into_iter().chain([(0x154, A1)]) {
        sw(m, sp, off, g[r]);
    }
    free_counted(m, ctx);
    let g = &mut ctx.gpr;
    for (off, r) in SAVED {
        g[r] = lw(m, sp, off);
    }
    g[SP] = addu(sp, 0x150);
}

/// What [`func_8008A150`] is about.
unsafe fn free_counted(m: &mut Mem, ctx: &mut RecompContext) {
    let g = &mut ctx.gpr;
    let (sp, pack) = (g[SP], g[A0]);
    let (table, end) = (addu(sp, 0x48), addu(sp, 0x148));
    g[T6] = lw(m, pack, 0);
    g[T7] = g[T6] & 1;
    (g[S0], g[S4]) = (0, pack);
    if g[T7] == 0 {
        g[V0] = 5;
        return;
    }
    call_with(m, ctx, imports::func_80091280, &[pack]);
    if ctx.gpr[V0] != 0 {
        return;
    }
    let g = &mut ctx.gpr;
    g[T8] = lbu(m, pack, 0x64);
    (g[S2], g[S3], g[S5]) = (end, 0, 0x80);
    if g[T8] != 0 {
        g[S1] = 3;
        loop {
            let bank = ctx.gpr[S3];
            call_with(m, ctx, imports::func_80091354, &[pack, table, 0, bank]);
            let g = &mut ctx.gpr;
            if g[V0] != 0 {
                return;
            }
            g[A1] = if bank == 0 { lw(m, pack, 0x60) } else { 1 };
            free_of_table(m, g, table, end);
            g[T0] = lbu(m, pack, 0x64);
            g[T9] = addu(bank, 1) & 0xFF;
            g[AT] = slt(g[T9], g[T0]);
            g[S3] = g[T9];
            if g[AT] == 0 {
                break;
            }
        }
    }
    let g = &mut ctx.gpr;
    g[T2] = lw(m, sp, 0x154);
    g[T1] = sll(g[S0], 8);
    g[V0] = 0;
    sw(m, g[T2], 0, g[T1]);
}

/// The pages of the table that are 3 from the one in `a1` on, added to `s0`: up to three, then four at a
/// time.
fn free_of_table(m: &Mem, g: &mut [u64; 32], table: u64, end: u64) {
    (g[AT], g[V1]) = (slt(g[A1], 0x80), g[A1]);
    if g[AT] == 0 {
        return;
    }
    let count = |g: &mut [u64; 32], r: usize, at: u64, off: i32| {
        g[r] = lhu(m, at, off);
        if g[r] == 3 {
            g[S0] = addu(g[S0], 1);
        }
    };
    g[A2] = subu(0x80, g[A1]);
    g[T9] = g[A2] & 3;
    g[A0] = addu(g[T9], g[A1]);
    if g[T9] != 0 {
        g[T0] = sll(g[A1], 1);
        g[T1] = table;
        g[V0] = addu(g[T0], g[T1]);
        while g[V1] != g[A0] {
            let at = g[V0];
            count(g, T2, at, 0);
            g[V1] = addu(g[V1], 1);
            g[V0] = addu(at, 2);
        }
    }
    g[T3] = sll(g[V1], 1);
    if g[V1] == 0x80 {
        return;
    }
    g[T4] = table;
    g[V0] = addu(g[T3], g[T4]);
    while g[V0] != end {
        let at = g[V0];
        for (k, r) in (0..).zip([T5, T6, T7, T8]) {
            count(g, r, at, 2 * k);
        }
        g[V0] = addu(at, 8);
    }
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

/// `func_8008A420(pack, company, game, name, extension)` (libultra's `osPfsDeleteFile`, by shape): the file of
/// that game, name and extension ([`func_800926A0`]) is taken off the pack `pack`: the pages of every bank it
/// goes through are given back ([`func_8008A5F8`]) and written ([`func_80091354`]), and its entry in the
/// directory is cleared. Returns 0 or the error; 5 without a company or a game; 3 if its pages go on past the
/// last bank.
///
/// Frame (`sp - 0x170`): `s0`..`s5`, `ra` at `+0x1C`..`+0x34`, restored; the page after the last given back at
/// `+0x44`, the entry at `+0x48`, the bank's table from `+0x68`, the file's number `+0x16C`; `company` in its
/// home slot. Leaves the callees' registers.
///
/// QUIRK: a damaged pack can keep it busy for ever: a page already given back says 3, which is taken for page 3
/// of the first bank, and that one, given back, leads to itself.
///
/// Domain: the callees'; the chain of pages ends.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8008A420(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x170i64) as u64);
    let sp = g[SP];
    const KEPT: [(i32, usize); 7] = [(0x34, RA), (0x1C, S0), (0x20, S1), (0x24, S2), (0x28, S3), (0x2C, S4), (0x30, S5)];
    for (off, r) in KEPT {
        sw(m, sp, off, g[r]);
    }
    sw(m, sp, 0x174, g[A1]);
    g[T6] = g[A1] & 0xFFFF;
    g[A1] = g[T6];
    g[S2] = g[A0];
    if g[T6] != 0 && g[A2] != 0 {
        file_deleted(m, ctx);
    } else {
        g[V0] = 5;
    }
    let g = &mut ctx.gpr;
    for (off, r) in KEPT {
        g[r] = lw(m, sp, off);
    }
    g[SP] = addu(sp, 0x170);
}

unsafe fn file_deleted(m: &mut Mem, ctx: &mut RecompContext) {
    let g = &mut ctx.gpr;
    let (sp, pack) = (g[SP], g[S2]);
    g[T7] = lw(m, sp, 0x180);
    g[T8] = addu(sp, 0x16C);
    sw(m, sp, 0x14, g[T8]);
    sw(m, sp, 0x10, g[T7]);
    call(imports::func_800926A0, m, ctx);
    if ctx.gpr[V0] != 0 {
        return;
    }
    ctx.gpr[T9] = lbu(m, pack, 0x65);
    if ctx.gpr[T9] != 0 && bank_chosen(m, ctx, pack, 0) {
        return;
    }
    let g = &mut ctx.gpr;
    g[A0] = pack;
    entry_block(m, g, [T0, T1, T2]);
    g[A3] = addu(sp, 0x48);
    call(imports::func_80092050, m, ctx);
    let g = &mut ctx.gpr;
    g[S0] = lbu(m, sp, 0x4E);
    if g[V0] != 0 {
        return;
    }
    // Bank after bank.
    g[V0] = lbu(m, pack, 0x64);
    g[S3] = lbu(m, sp, 0x4F);
    g[S5] = 1;
    g[S4] = addu(sp, 0x44);
    g[AT] = slt(g[S0], g[V0]);
    if g[AT] != 0 {
        g[S1] = addu(sp, 0x68);
        loop {
            let (table, bank, first) = (addu(sp, 0x68), ctx.gpr[S0] & 0xFF, ctx.gpr[S3] & 0xFF);
            call_with(m, ctx, imports::func_80091354, &[pack, table, 0, bank]);
            ctx.gpr[A0] = pack;
            if ctx.gpr[V0] != 0 {
                return;
            }
            sw(m, sp, 0x10, ctx.gpr[S4]);
            call_with(m, ctx, imports::func_8008A5F8, &[pack, table, first, bank]);
            ctx.gpr[A0] = pack;
            if ctx.gpr[V0] != 0 {
                return;
            }
            call_with(m, ctx, imports::func_80091354, &[pack, table, 1, bank]);
            let g = &mut ctx.gpr;
            g[T4] = lhu(m, sp, 0x44);
            if g[V0] != 0 {
                return;
            }
            g[V0] = lbu(m, pack, 0x64);
            if g[T4] == g[S5] {
                break;
            }
            g[S0] = lbu(m, sp, 0x44);
            g[S3] = lbu(m, sp, 0x45);
            g[AT] = slt(g[S0], g[V0]);
            if g[AT] == 0 {
                break;
            }
        }
    }
    let g = &mut ctx.gpr;
    g[AT] = slt(g[S0], g[V0]);
    g[A0] = addu(sp, 0x48);
    if g[AT] == 0 {
        g[V0] = 3;
        return;
    }
    call_with(m, ctx, imports::func_80092850, &[addu(sp, 0x48), 0x20]);
    entry_block(m, &mut ctx.gpr, [T5, T6, T7]);
    sw(m, sp, 0x10, 0);
    ctx.gpr[A3] = addu(sp, 0x48);
    call(imports::func_800928F0, m, ctx);
}

/// The channel's queue, its number and the block of the file's entry (`[sp + 0x16C]` after the directory's
/// first) as arguments.
fn entry_block(m: &Mem, g: &mut [u64; 32], [first, file, block]: [usize; 3]) {
    let pack = g[S2];
    g[first] = lw(m, pack, 0x5C);
    g[file] = lw(m, g[SP], 0x16C);
    g[A0] = lw(m, pack, 4);
    g[A1] = lw(m, pack, 8);
    g[A2] = addu(g[first], g[file]);
    g[block] = g[A2] & 0xFFFF;
    g[A2] = g[block];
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

/// `func_8008A690(to, from, count)` (libultra's `proutSprintf`, by shape: `sprintf`'s output): copies
/// ([`func_8008C2F0`]) and returns the end of the copy in `v0`.
///
/// Frame (`sp - 0x18`): `ra` at `+0x14`, restored; `count` in its home slot. Leaves `t6 = count` and the
/// callee's registers.
///
/// Domain: the callee's.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8008A690(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x18i64) as u64);
    let sp = g[SP];
    sw(m, sp, 0x14, g[RA]);
    sw(m, sp, 0x20, g[A2]);
    call(imports::func_8008C2F0, m, ctx);
    let g = &mut ctx.gpr;
    g[RA] = lw(m, sp, 0x14);
    g[T6] = lw(m, sp, 0x20);
    g[SP] = addu(sp, 0x18);
    g[V0] = addu(g[V0], g[T6]);
}

/// `func_8008A6B4(to, format, ...)` (libultra's `sprintf`, by shape): `format` is written with the arguments
/// after it to `to` ([`func_80093180`], putting with `func_8008A690`), a zero after it. Returns the letters.
///
/// Frame (`sp - 0x20`): `ra` at `+0x14`, restored; the arguments in their home slots, as a `va_list` wants them.
/// Leaves `v1` the letters, `t6` `to`, `t7` the zero's place, and the callee's registers.
///
/// Domain: the callee's.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8008A6B4(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x20i64) as u64);
    let sp = g[SP];
    for (off, r) in [(0x20, A0), (0x14, RA), (0x24, A1), (0x28, A2), (0x2C, A3)] {
        sw(m, sp, off, g[r]);
    }
    let args = [li(0x8008_A690), lw(m, sp, 0x20), lw(m, sp, 0x24), addu(sp, 0x28)];
    call_with(m, ctx, imports::func_80093180, &args);
    let g = &mut ctx.gpr;
    g[V1] = g[V0];
    if g[V0] as i64 >= 0 {
        g[T6] = lw(m, sp, 0x20);
        g[T7] = addu(g[T6], g[V0]);
        sb(m, g[T7], 0, 0);
    }
    g[RA] = lw(m, sp, 0x14);
    g[SP] = addu(sp, 0x20);
    g[V0] = g[V1];
}

/// `func_8008A710(address, out)` (libultra's `osPiReadIo`, by shape): the word of the cartridge at `address` to
/// `[out]` (`func_80093890`), nobody else at the bus meanwhile ([`func_80093820`], [`func_80093864`]); 0.
///
/// Frame (`sp - 0x28`): `s0`, `ra` at `+0x18`, `+0x1C`, restored; the arguments in their home slots. Leaves
/// `v0` and the callees' registers.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8008A710(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x28i64) as u64);
    let sp = g[SP];
    for (off, r) in [(0x1C, RA), (0x28, A0), (0x2C, A1), (0x18, S0)] {
        sw(m, sp, off, g[r]);
    }
    call(imports::func_80093820, m, ctx);
    let args = [lw(m, sp, 0x28), lw(m, sp, 0x2C)];
    call_with(m, ctx, imports::func_80093890, &args);
    ctx.gpr[S0] = ctx.gpr[V0];
    call(imports::func_80093864, m, ctx);
    let g = &mut ctx.gpr;
    g[V0] = g[S0];
    (g[RA], g[S0]) = (lw(m, sp, 0x1C), lw(m, sp, 0x18));
    g[SP] = addu(g[SP], 0x28);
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

/// `func_8008ADB0(task)` (libultra's `osSpTaskYielded`, by shape): 1 if the RSP's task gave way
/// (bit 8 of its status, `func_800938F0`), else 0; with bit 7 (it was asked to) the task's
/// flags (`+4`) get that 1, and lose bit 1.
///
/// Frame (`sp - 0x20`): `ra` at `+0x14`, restored; the result at `+0x18`, the status at `+0x1C`;
/// `task` in its home slot. Leaves the scratch registers as the C does.
///
/// Domain: `task` in RDRAM.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8008ADB0(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x20i64) as u64);
    let sp = g[SP];
    sw(m, sp, 0x14, g[RA]);
    sw(m, sp, 0x20, g[A0]);
    call(imports::func_800938F0, m, ctx);
    let g = &mut ctx.gpr;
    sw(m, sp, 0x1C, g[V0]);
    g[T6] = lw(m, sp, 0x1C);
    g[T7] = g[T6] & 0x100;
    if g[T7] == 0 {
        sw(m, sp, 0x18, 0);
    } else {
        g[T8] = 1;
        sw(m, sp, 0x18, g[T8]);
    }
    g[T9] = lw(m, sp, 0x1C);
    g[T0] = g[T9] & 0x80;
    if g[T0] != 0 {
        g[T1] = lw(m, sp, 0x20);
        g[T3] = lw(m, sp, 0x18);
        g[AT] = (-3i64) as u64;
        g[T2] = lw(m, g[T1], 4);
        g[T4] = g[T2] | g[T3];
        sw(m, g[T1], 4, g[T4]);
        g[T5] = lw(m, sp, 0x20);
        g[T6] = lw(m, g[T5], 4);
        g[T7] = g[T6] & g[AT];
        sw(m, g[T5], 4, g[T7]);
    }
    g[RA] = lw(m, sp, 0x14);
    g[V0] = lw(m, sp, 0x18);
    g[SP] = addu(sp, 0x20);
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

/// `func_8008AEA0(task)` (libultra's `_VirtualToPhysicalTask`, by shape): a copy of the task's
/// 64 bytes at `0x80149D80`, in `v0`, with the seven addresses the RSP reads (`+0x10`, `+0x18`,
/// `+0x20`, `+0x28`, `+0x2C`, `+0x30`, `+0x38`) as physical ones ([`func_80088360`]), those that
/// aren't 0.
///
/// Frame (`sp - 0x20`): `ra` at `+0x14`, restored; the copy at `+0x1C`; `task` in its home slot.
/// Leaves the callees' registers and the C's `t` registers.
///
/// Domain: the callees'.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8008AEA0(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x20i64) as u64);
    let sp = g[SP];
    g[T6] = li(0x8014_9D80);
    sw(m, sp, 0x14, g[RA]);
    sw(m, sp, 0x20, g[A0]);
    sw(m, sp, 0x1C, g[T6]);
    let (task, copy) = (lw(m, sp, 0x20), g[T6]);
    call_with(m, ctx, imports::func_80092250, &[task, copy, 0x40]);
    const ADDRESSES: [(i32, [usize; 3]); 7] = [(0x10, [T7, T8, T9]), (0x18, [T0, T1, T2]), (0x20, [T3, T4, T5]), (0x28, [T6, T7, T8]), (0x2C, [T9, T0, T1]), (0x30, [T2, T3, T4]), (0x38, [T5, T6, T7])];
    for (off, [from, address, to]) in ADDRESSES {
        let g = &mut ctx.gpr;
        g[from] = lw(m, sp, 0x1C);
        g[address] = lw(m, g[from], off);
        let a = g[address];
        if a != 0 {
            call_with(m, ctx, imports::func_80088360, &[a]);
            let g = &mut ctx.gpr;
            g[to] = lw(m, sp, 0x1C);
            sw(m, g[to], off, g[V0]);
        }
    }
    let g = &mut ctx.gpr;
    g[RA] = lw(m, sp, 0x14);
    g[V0] = lw(m, sp, 0x1C);
    g[SP] = addu(sp, 0x20);
}

/// `func_8008AFBC(task)` (libultra's `osSpTaskLoad`, by shape): the RSP is given a task: a copy
/// with physical addresses ([`func_8008AEA0`]) is written back from the cache
/// (`func_80093900`) and sent to its data memory's end (`0x04000FC0`), the boot program (`+8`,
/// `+0xC` bytes) to its program memory (`0x04001000`), its status set to `0x2B00` and its
/// program counter to the latter. Each step is tried again until the RSP takes it.
///
/// A task that gave way (bit 0 of its flags `+4`) goes on: the boot data are those it saved
/// (`+0x38`, `+0x3C`), the bit goes; with bit 2 the program too is what it saved, the word
/// `0xBFC` further, read past the cache.
///
/// Frame (`sp - 0x20`): `ra` at `+0x14`, restored; the copy at `+0x1C`; `task` in its home slot.
/// Leaves the callees' registers.
///
/// Domain: the callees'. In the tests' RDRAM there is nothing past the cache (KSEG1), so bits
/// 0 and 2 aren't set together there.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8008AFBC(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x20i64) as u64);
    let sp = g[SP];
    sw(m, sp, 0x14, g[RA]);
    sw(m, sp, 0x20, g[A0]);
    g[A0] = lw(m, sp, 0x20);
    call(imports::func_8008AEA0, m, ctx);
    let g = &mut ctx.gpr;
    sw(m, sp, 0x1C, g[V0]);
    g[T6] = lw(m, sp, 0x1C);
    g[T7] = lw(m, g[T6], 4);
    g[T8] = g[T7] & 1;
    if g[T8] != 0 {
        goes_on(m, g);
    }
    let copy = lw(m, sp, 0x1C);
    call_with(m, ctx, imports::func_80093900, &[copy, 0x40]);
    call_with(m, ctx, imports::func_80093980, &[0x2B00]);
    let tried = |ctx: &mut RecompContext| {
        ctx.gpr[AT] = u64::MAX;
        ctx.gpr[V0] != u64::MAX
    };
    loop {
        call_with(m, ctx, imports::func_80093990, &[li(0x0400_1000)]);
        if tried(ctx) {
            break;
        }
    }
    loop {
        let copy = lw(m, sp, 0x1C);
        call_with(m, ctx, imports::func_800939D0, &[1, li(0x0400_0FC0), copy, 0x40]);
        if tried(ctx) {
            break;
        }
    }
    loop {
        call(imports::func_80093A60, m, ctx);
        if ctx.gpr[V0] == 0 {
            break;
        }
    }
    let mut r = T4;
    loop {
        let g = &mut ctx.gpr;
        g[r] = lw(m, sp, 0x1C);
        let [boot, bytes] = [8, 0xC].map(|off| lw(m, g[r], off));
        call_with(m, ctx, imports::func_800939D0, &[1, li(0x0400_1000), boot, bytes]);
        if tried(ctx) {
            break;
        }
        r = T2;
    }
    let g = &mut ctx.gpr;
    g[RA] = lw(m, sp, 0x14);
    g[SP] = addu(sp, 0x20);
}

/// The task of [`func_8008AFBC`] goes on where it gave way.
fn goes_on(m: &mut Mem, g: &mut [u64; 32]) {
    let sp = g[SP];
    g[T9] = lw(m, g[T6], 0x38);
    g[AT] = (-2i64) as u64;
    sw(m, g[T6], 0x18, g[T9]);
    g[T0] = lw(m, sp, 0x1C);
    g[T1] = lw(m, g[T0], 0x3C);
    sw(m, g[T0], 0x1C, g[T1]);
    g[T2] = lw(m, sp, 0x20);
    g[T3] = lw(m, g[T2], 4);
    g[T4] = g[T3] & g[AT];
    sw(m, g[T2], 4, g[T4]);
    g[T5] = lw(m, sp, 0x1C);
    g[T7] = lw(m, g[T5], 4);
    g[T8] = g[T7] & 4;
    if g[T8] != 0 {
        g[T9] = lw(m, sp, 0x20);
        g[AT] = li(0xA000_0000);
        g[T6] = lw(m, g[T9], 0x38);
        g[T1] = addu(g[T6], 0xBFC);
        g[T0] = g[T1] | g[AT];
        g[T3] = lw(m, g[T0], 0);
        sw(m, g[T5], 0x10, g[T3]);
    }
}

/// `func_8008B14C(task)` (libultra's `osSpTaskStartGo`, by shape): once the RSP isn't busy
/// (`func_80093A60`) its status is set to `0x125`: it starts.
///
/// Frame (`sp - 0x18`): `ra` at `+0x14`, restored; `task` in its home slot. Leaves the callees'
/// registers.
///
/// Domain: canonical `sp` in RDRAM.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8008B14C(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x18i64) as u64);
    let sp = g[SP];
    sw(m, sp, 0x14, g[RA]);
    sw(m, sp, 0x18, g[A0]);
    loop {
        call(imports::func_80093A60, m, ctx);
        if ctx.gpr[V0] == 0 {
            break;
        }
    }
    call_with(m, ctx, imports::func_80093980, &[0x125]);
    let g = &mut ctx.gpr;
    g[RA] = lw(m, sp, 0x14);
    g[SP] = addu(sp, 0x18);
}

/// `func_8008B190()` (libultra's `osSpTaskYield`, by shape): the RSP's status is set to `0x400`:
/// its task is asked to give way.
///
/// Frame (`sp - 0x18`): `ra` at `+0x14`, restored. Leaves the callee's registers.
///
/// Domain: canonical `sp` in RDRAM.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8008B190(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x18i64) as u64);
    let sp = g[SP];
    sw(m, sp, 0x14, g[RA]);
    call_with(m, ctx, imports::func_80093980, &[0x400]);
    let g = &mut ctx.gpr;
    g[RA] = lw(m, sp, 0x14);
    g[SP] = addu(sp, 0x18);
}

/// `func_8008B1B0(pack, on)` (libultra's `__osMotorAccess`, by shape): a rumble pack's motor is
/// switched on (1) or off (0). `pack` is `{+0 status, +4 queue, +8 channel}`; without bit 3 of
/// the status 5 is returned. With the serial interface to itself: the channel's 64 bytes at
/// `0x80149DC0` ([`func_8008B318`]) get 32 bytes `on` from `+7 + channel`, are sent to the PIF,
/// its answer fetched, each waited for on the queue; the byte `[0x80149CB0]` is `0xFE`.
/// Returns bits 6 and 7 of the answer's status (`channel + 2`), else 4 if its checksum (`channel
/// + 0x26`) isn't `0xEB` (on) or 0 (off), else 0.
///
/// Frame (`sp - 0x30`): `s0`, `ra` at `+0x18`, `+0x1C`, restored; the 64 bytes at `+0x24`; `on` in
/// its home slot. Leaves the callees' registers.
///
/// Domain: the callees' (the queue holds two messages); the channel within the packs.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8008B1B0(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x30i64) as u64);
    let (sp, pack) = (g[SP], g[A0]);
    sw(m, sp, 0x1C, g[RA]);
    sw(m, sp, 0x18, g[S0]);
    g[T6] = lw(m, pack, 8);
    g[T9] = lw(m, pack, 0);
    g[T8] = li(MOTOR_RAM);
    g[T7] = sll(g[T6], 6);
    g[T1] = g[T9] & 8;
    g[S0] = pack;
    g[A3] = g[A1];
    g[T0] = addu(g[T7], g[T8]);
    if g[T1] == 0 {
        g[V0] = 5;
    } else {
        sw(m, sp, 0x34, g[A3]);
        sw(m, sp, 0x24, g[T0]);
        call(imports::func_800905F0, m, ctx);
        motor_switched(m, ctx);
        ctx.gpr[V0] = ctx.gpr[S0];
    }
    let g = &mut ctx.gpr;
    g[RA] = lw(m, sp, 0x1C);
    g[S0] = lw(m, sp, 0x18);
    g[SP] = addu(sp, 0x30);
}

/// The PIF's 64 bytes for each of the four rumble packs.
const MOTOR_RAM: u32 = 0x8014_9DC0;

/// [`func_8008B1B0`] with the serial interface its own (given back in the end); the result in
/// `s0`.
unsafe fn motor_switched(m: &mut Mem, ctx: &mut RecompContext) {
    let g = &mut ctx.gpr;
    let (sp, pack) = (g[SP], g[S0]);
    g[T3] = lw(m, pack, 8);
    g[A2] = li(MOTOR_RAM);
    g[T4] = sll(g[T3], 6);
    g[T5] = addu(g[A2], g[T4]);
    g[T2] = 1;
    sw(m, g[T5], 0x3C, g[T2]);
    g[T0] = lw(m, sp, 0x24);
    g[T6] = lw(m, pack, 8);
    g[A3] = lw(m, sp, 0x34);
    g[T0] = addu(g[T0], g[T6]);
    for k in 0..0x20 {
        sb(m, g[T0], 6 + k, g[A3]);
    }
    (g[V0], g[V1]) = (addu(g[T0], 0x20), 0x20);
    g[T7] = 0xFE;
    g[AT] = li(0x8015_0000);
    sb(m, li(LAST_COMMAND), 0, g[T7]);
    g[T8] = lw(m, pack, 8);
    sw(m, sp, 0x24, g[T0]);
    sw(m, sp, 0x34, g[A3]);
    g[T9] = sll(g[T8], 6);
    let out = addu(g[A2], g[T9]);
    call_with(m, ctx, imports::func_800907D0, &[1, out]);
    let mq = lw(m, pack, 4);
    call_with(m, ctx, imports::func_80087E80, &[mq, 0, 1]);
    let g = &mut ctx.gpr;
    g[T1] = lw(m, pack, 8);
    g[T4] = li(MOTOR_RAM);
    g[T3] = sll(g[T1], 6);
    let back = addu(g[T3], g[T4]);
    call_with(m, ctx, imports::func_800907D0, &[0, back]);
    let mq = lw(m, pack, 4);
    call_with(m, ctx, imports::func_80087E80, &[mq, 0, 1]);
    let g = &mut ctx.gpr;
    g[T0] = lw(m, sp, 0x24);
    g[A3] = lw(m, sp, 0x34);
    g[S0] = lbu(m, g[T0], 2);
    g[T2] = g[S0] & 0xC0;
    g[S0] = g[T2];
    if g[T2] == 0 {
        let (r, want) = if g[A3] != 0 { (T6, 0xEB) } else { (T5, 0) };
        g[r] = lbu(m, g[T0], 0x26);
        if g[A3] != 0 {
            g[AT] = want;
        }
        if g[r] != want {
            g[S0] = 4;
        }
    }
    call(imports::func_80090634, m, ctx);
}

/// `func_8008B318(channel, to)` (libultra's `_MakeMotorData`, by shape): the PIF's record that
/// writes 32 bytes to a rumble pack's motor (address `0xC000`), at `to` after `channel` zero
/// bytes, 39 bytes and `0xFE`: `FF 23 01 03`, the address with its checksum ([`func_80093A90`]),
/// and what the frame held.
///
/// Frame (`sp - 0x50`): `ra` at `+0x14`, restored; the record at `+0x24`; where it goes at `+0x4C`;
/// `channel` in its home slot. Leaves `t5` past its first 36 bytes, `v1` at its end, `t6 = 0xFE`,
/// the zero loop's registers ([`zero_bytes`]).
///
/// QUIRK: the 32 bytes and the checksum's are whatever the stack held.
///
/// Domain: `to` in RDRAM.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8008B318(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x50i64) as u64);
    let (sp, channel) = (g[SP], g[A0]);
    sw(m, sp, 0x14, g[RA]);
    g[A2] = channel;
    for (k, (r, x)) in (0x24..).zip([(T6, 0xFF), (T7, 0x23), (T8, 1), (T9, 3), (T0, 0xC0)]) {
        g[r] = x;
        sb(m, sp, k, x);
    }
    sw(m, sp, 0x50, channel);
    sw(m, sp, 0x4C, g[A1]);
    call_with(m, ctx, imports::func_80093A90, &[0x600]);
    let g = &mut ctx.gpr;
    g[A2] = lw(m, sp, 0x50);
    g[T1] = g[V0] | 0xC000;
    sb(m, sp, 0x29, g[T1]);
    g[V1] = lw(m, sp, 0x4C);
    if g[A2] != 0 {
        zero_bytes(m, g, A2, [A1, A0], V1);
    }
    g[T2] = addu(sp, 0x24);
    g[T4] = addu(g[T2], 0x24);
    g[T5] = g[V1];
    while g[T2] != g[T4] {
        for off in [0, 4, 8] {
            g[AT] = lw(m, g[T2], off);
            swl(m, g[T5], off, g[AT]);
            swr(m, g[T5], off + 3, g[AT]);
        }
        g[T2] = addu(g[T2], 0xC);
        g[T5] = addu(g[T5], 0xC);
    }
    for (off, r) in [(0, AT), (1, T4), (2, AT)] {
        g[r] = lbu(m, g[T2], off);
        sb(m, g[T5], off, g[r]);
    }
    g[T6] = 0xFE;
    g[V1] = addu(g[V1], 0x27);
    sb(m, g[V1], 0, g[T6]);
    g[RA] = lw(m, sp, 0x14);
    g[SP] = addu(sp, 0x50);
}

/// As many zero bytes as the register `n` has, from the address in the register `at` on, which
/// ends past them: the odd ones first (how many in both registers of `odd`), then four at a
/// time, counted in `v0`; none for 0 or less.
///
/// QUIRK: without four at a time `v0` ends 4 more than counted.
fn zero_bytes(m: &mut Mem, g: &mut [u64; 32], n: usize, odd: [usize; 2], at: usize) {
    g[V0] = 0;
    if g[n] as i64 <= 0 {
        return;
    }
    for r in odd {
        g[r] = g[n] & 3;
    }
    while g[V0] != g[odd[0]] {
        g[V0] = addu(g[V0], 1);
        sb(m, g[at], 0, 0);
        g[at] = addu(g[at], 1);
    }
    if g[V0] == g[n] {
        g[V0] = addu(g[V0], 4);
    }
    while (g[V0] as i64) < g[n] as i64 {
        g[V0] = addu(g[V0], 4);
        for off in 0..4 {
            sb(m, g[at], off, 0);
        }
        g[at] = addu(g[at], 4);
    }
}

/// `func_8008B424(mq, pack, channel)` (libultra's `osMotorInit`, by shape): is there a rumble
/// pack in a controller? Its record `pack` is begun (status 0, the queue, the channel, no bank);
/// the bank `0xFE` is chosen ([`func_80091FD0`]; with the answer 2, a pack just put in, bank
/// `0x80` then) and block `0x400` read ([`func_80092050`]): if its last byte is `0xFE` it is no
/// rumble pack (11). Then the same with bank `0x80`, which must come back as `0x80` (else 11).
/// Unless the status has bit 3 already, the motor's bytes are made ([`func_8008B318`]); then it
/// has just that, and 0 is returned. An answer other than 0 ends it: 2 as 4 (except the first
/// bank's), others as they are.
///
/// Frame (`sp - 0x48`): `s0`, `ra` at `+0x18`, `+0x1C`, restored; the block at `+0x24`; `mq` and
/// `channel` in their home slots. Leaves the callees' registers.
///
/// Domain: the callees'.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8008B424(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x48i64) as u64);
    let (sp, pack) = (g[SP], g[A1]);
    sw(m, sp, 0x1C, g[RA]);
    sw(m, sp, 0x18, g[S0]);
    sw(m, sp, 0x48, g[A0]);
    sw(m, sp, 0x50, g[A2]);
    sw(m, pack, 4, g[A0]);
    g[T7] = lw(m, sp, 0x50);
    g[T8] = 0xFF;
    g[S0] = pack;
    sb(m, pack, 0x65, g[T8]);
    sw(m, pack, 0, 0);
    sw(m, pack, 8, g[T7]);
    motor_found(m, ctx);
    let g = &mut ctx.gpr;
    g[RA] = lw(m, sp, 0x1C);
    g[S0] = lw(m, sp, 0x18);
    g[SP] = addu(sp, 0x48);
}

/// The answer of [`func_8008B424`] for the pack `s0`, in `v0`.
unsafe fn motor_found(m: &mut Mem, ctx: &mut RecompContext) {
    let (sp, pack) = (ctx.gpr[SP], ctx.gpr[S0]);
    call_with(m, ctx, imports::func_80091FD0, &[pack, 0xFE]);
    ctx.gpr[AT] = 2;
    ctx.gpr[V1] = ctx.gpr[V0];
    if ctx.gpr[V0] == 2 {
        call_with(m, ctx, imports::func_80091FD0, &[pack, 0x80]);
        ctx.gpr[V1] = ctx.gpr[V0];
    }
    ctx.gpr[A0] = lw(m, sp, 0x48);
    if ctx.gpr[V0] != 0 {
        return;
    }
    // (4 for the answer 2.)
    let answer = |g: &mut [u64; 32]| {
        g[AT] = 2;
        g[V1] = if g[V0] == 2 { 4 } else { g[V0] };
        g[V1] == 0
    };
    let block = |m: &mut Mem, ctx: &mut RecompContext, last: usize| {
        let (mq, channel) = (lw(m, sp, 0x48), lw(m, sp, 0x50));
        call_with(m, ctx, imports::func_80092050, &[mq, channel, 0x400, addu(sp, 0x24)]);
        let good = answer(&mut ctx.gpr);
        ctx.gpr[last] = lbu(m, sp, 0x43);
        good
    };
    if !block(m, ctx, T9) {
        ctx.gpr[V0] = ctx.gpr[V1];
        return;
    }
    (ctx.gpr[AT], ctx.gpr[A0]) = (0xFE, pack);
    if ctx.gpr[T9] == 0xFE {
        ctx.gpr[V0] = 0xB;
        return;
    }
    call_with(m, ctx, imports::func_80091FD0, &[pack, 0x80]);
    let good = answer(&mut ctx.gpr);
    ctx.gpr[A0] = lw(m, sp, 0x48);
    if !good || !block(m, ctx, T0) {
        ctx.gpr[V0] = ctx.gpr[V1];
        return;
    }
    let g = &mut ctx.gpr;
    g[AT] = 0x80;
    if g[T0] != 0x80 {
        g[V0] = 0xB;
        return;
    }
    g[T1] = lw(m, pack, 0);
    g[A0] = lw(m, sp, 0x50);
    g[T5] = li(0x8015_0000);
    g[T2] = g[T1] & 8;
    g[T4] = sll(g[A0], 6);
    if g[T2] == 0 {
        g[T5] = li(MOTOR_RAM);
        g[A1] = addu(g[T4], g[T5]);
        call(imports::func_8008B318, m, ctx);
    }
    let g = &mut ctx.gpr;
    g[T6] = 8;
    sw(m, pack, 0, g[T6]);
    g[V0] = 0;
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

/// `func_8008B960(t)` (libultra's `osStartThread`, by shape): with interrupts off, a stopped thread
/// (`t->state`, `+0x10`, is 1) becomes runnable (2) and goes on the run queue `0x800A7BB8`
/// ([`func_8008D22C`]) if it waits on no queue (`t->queue`, `+8`, is 0) or on that one; else its state is
/// 8 (waiting), it goes on its queue, and that queue's first goes on the run queue. A waiting thread
/// (state 8) becomes runnable and goes on the run queue. Then, if a thread of a higher priority than the
/// running one (`0x800A7BC0`) is on the run queue, the running one becomes runnable and waits there
/// (`func_8008D12C`, `__osEnqueueAndYield`); if no thread runs, the first one is started
/// (`func_8008D284`, `__osDispatchThread`).
///
/// Frame (`sp - 0x28`): `s0` (the interrupts' old state), `s1` (`t`'s old state), `ra` at `+0x14`,
/// `+0x18`, `+0x1C`, restored; `t` in its home slot, reloaded for each use. Leaves the callees'
/// registers.
///
/// Domain: `t` and the queues in RDRAM. A thread switch needs a runtime: the harness has doubles
/// (`difftest::hw::install_threads`) for the two functions that do it.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8008B960(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    let sp = addu(g[SP], (-0x28i64) as u64);
    g[SP] = sp;
    sw(m, sp, 0x1C, g[RA]);
    sw(m, sp, 0x28, g[A0]);
    sw(m, sp, 0x18, g[S1]);
    sw(m, sp, 0x14, g[S0]);
    call(imports::func_8008CA80, m, ctx);
    let g = &mut ctx.gpr;
    g[T6] = lw(m, sp, 0x28);
    g[S0] = g[V0];
    g[S1] = lhu(m, g[T6], 0x10);
    g[AT] = 8;
    if g[S1] == 1 {
        g[T9] = lw(m, sp, 0x28);
        g[T0] = lw(m, g[T9], 8);
        let mut own_queue = false;
        if g[T0] != 0 {
            g[T1] = li(RUN_QUEUE);
            own_queue = g[T0] != g[T1];
        }
        if own_queue {
            g[T5] = lw(m, sp, 0x28);
            g[T4] = 8;
            sh(m, g[T5], 0x10, g[T4]);
            g[T6] = lw(m, sp, 0x28);
            let args = [lw(m, g[T6], 8), g[T6]];
            call_with(m, ctx, imports::func_8008D22C, &args);
            let g = &mut ctx.gpr;
            g[T7] = lw(m, sp, 0x28);
            g[A0] = lw(m, g[T7], 8);
            call(imports::func_8008D274, m, ctx);
            let g = &mut ctx.gpr;
            g[S1] = g[V0];
            let args = [li(RUN_QUEUE), g[S1]];
            call_with(m, ctx, imports::func_8008D22C, &args);
        } else {
            g[T3] = lw(m, sp, 0x28);
            g[T2] = 2;
            sh(m, g[T3], 0x10, g[T2]);
            let args = [li(RUN_QUEUE), lw(m, sp, 0x28)];
            call_with(m, ctx, imports::func_8008D22C, &args);
        }
    } else if g[S1] == g[AT] {
        g[T8] = lw(m, sp, 0x28);
        g[T7] = 2;
        sh(m, g[T8], 0x10, g[T7]);
        let args = [li(RUN_QUEUE), lw(m, sp, 0x28)];
        call_with(m, ctx, imports::func_8008D22C, &args);
    }
    let g = &mut ctx.gpr;
    g[T8] = lw(m, li(RUNNING_THREAD), 0);
    if g[T8] != 0 {
        g[T1] = lw(m, li(RUN_QUEUE), 0);
        g[T9] = lw(m, li(RUNNING_THREAD), 0);
        g[T2] = lw(m, g[T1], 4);
        g[T0] = lw(m, g[T9], 4);
        g[AT] = slt(g[T0], g[T2]);
        if g[AT] != 0 {
            g[T3] = 2;
            sh(m, g[T9], 0x10, g[T3]);
            g[A0] = li(RUN_QUEUE);
            call(imports::func_8008D12C, m, ctx);
        }
    } else {
        call(imports::func_8008D284, m, ctx);
    }
    ctx.gpr[A0] = ctx.gpr[S0];
    call(imports::func_8008CAA0, m, ctx);
    let g = &mut ctx.gpr;
    g[RA] = lw(m, sp, 0x1C);
    g[S0] = lw(m, sp, 0x14);
    g[S1] = lw(m, sp, 0x18);
    g[SP] = addu(sp, 0x28);
}

/// `func_8008BAB0(priority)` (libultra's `osCreateViManager`, by shape): once (while the word
/// `0x800A7B60` is 0) the thread is made that answers the picture's interrupts: its timers
/// ([`func_80093DB0`]), its queue of 5 messages (`0x8014B080`, at `0x8014B098`), the two messages kept
/// for it (types 13 and 14) sent there by the VI's event 7 and the counter's 3 ([`func_8008AE30`]), its
/// record at `0x800A7B60` (made, thread, queues), the thread (id 0, `0x80149ED0`, running
/// `func_8008BC30`) at `priority`, the VI's own setup (`func_80092560`), the start
/// ([`func_8008B960`]). Meanwhile the caller has at least that priority.
///
/// Frame (`sp - 0x30`): the thread's stack and priority as its fifth and sixth arguments at `+0x10`,
/// `+0x14`; `s0`, `ra` at `+0x20`, `+0x24`, restored; the caller's own priority (-1 if it stays) at
/// `+0x28`, the interrupts' old state at `+0x2C`; the argument in its home slot. Leaves the callees'
/// registers.
///
/// Domain: a thread runs. The VI's registers and thread switches: doubles in the harness.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8008BAB0(rdram: *mut u8, ctx: *mut RecompContext) {
    const QUEUE: u32 = 0x8014_B080;
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    let sp = addu(g[SP], (-0x30i64) as u64);
    g[SP] = sp;
    sw(m, sp, 0x20, g[S0]);
    g[S0] = li(0x800A_7B60);
    g[T6] = lw(m, g[S0], 0);
    sw(m, sp, 0x24, g[RA]);
    sw(m, sp, 0x30, g[A0]);
    if g[T6] == 0 {
        call(imports::func_80093DB0, m, ctx);
        ctx.gpr[AT] = li(0x800A_0000);
        sw(m, li(0x800A_7B7C), 0, 0);
        call_with(m, ctx, imports::func_800880E0, &[li(QUEUE), li(QUEUE + 0x18), 5]);
        let g = &mut ctx.gpr;
        (g[T7], g[T8]) = (13, 14);
        let (redraw, count) = (li(0x8014_B0B0), li(0x8014_B0C8));
        sh(m, redraw, 0, g[T7]);
        sb(m, redraw, 2, 0);
        sw(m, redraw, 4, 0);
        sh(m, count, 0, g[T8]);
        sb(m, count, 2, 0);
        sw(m, count, 4, 0);
        call_with(m, ctx, imports::func_8008AE30, &[7, li(QUEUE), redraw, count]);
        ctx.gpr[A3] = li(0x8015_0000);
        call_with(m, ctx, imports::func_8008AE30, &[3, li(QUEUE), count]);
        ctx.gpr[T9] = u64::MAX;
        sw(m, sp, 0x28, ctx.gpr[T9]);
        call_with(m, ctx, imports::func_800941B0, &[0]);
        let g = &mut ctx.gpr;
        g[T0] = lw(m, sp, 0x30);
        g[A0] = 0;
        g[AT] = slt(g[V0], g[T0]);
        g[A1] = g[T0];
        if g[AT] != 0 {
            sw(m, sp, 0x28, g[V0]);
            call(imports::func_8008BFB0, m, ctx);
        }
        call(imports::func_8008CA80, m, ctx);
        let g = &mut ctx.gpr;
        g[T3] = lw(m, sp, 0x30);
        (g[V1], g[T2]) = (li(QUEUE), li(QUEUE));
        g[T1] = 1;
        sw(m, sp, 0x2C, g[V0]);
        let (record, thread) = (g[S0], li(0x8014_9ED0));
        sw(m, record, 0, g[T1]);
        sw(m, record, 4, thread);
        sw(m, record, 8, g[V1]);
        sw(m, record, 0xC, g[V1]);
        sw(m, record, 0x10, 0);
        sw(m, record, 0x14, 0);
        sw(m, record, 0x18, 0);
        sw(m, sp, 0x10, g[T2]);
        sw(m, sp, 0x14, g[T3]);
        call_with(m, ctx, imports::func_8008B810, &[thread, 0, li(0x8008_BC30), record]);
        call(imports::func_80092560, m, ctx);
        call_with(m, ctx, imports::func_8008B960, &[thread]);
        ctx.gpr[A0] = lw(m, sp, 0x2C);
        call(imports::func_8008CAA0, m, ctx);
        let g = &mut ctx.gpr;
        g[T4] = lw(m, sp, 0x28);
        g[AT] = u64::MAX;
        g[A0] = 0;
        if g[T4] != g[AT] {
            g[A1] = g[T4];
            call(imports::func_8008BFB0, m, ctx);
        }
    }
    let g = &mut ctx.gpr;
    g[RA] = lw(m, sp, 0x24);
    g[S0] = lw(m, sp, 0x20);
    g[SP] = addu(sp, 0x30);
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

/// `func_8008BDC0(priority, queue, messages, count)` (libultra's `osCreatePiManager`, by shape): once
/// (while the word `0x800A7B80` is 0) the thread is made that does the transfers from the cartridge: the
/// PI's domains (`func_8008BF3C`), the queue of its orders (`queue`, `count` `messages`) and of its
/// interrupt (`0x8014C390`, one message, event 8), the PI's own queue if there is none (`0x800A7FB0`,
/// [`func_800937D0`]), its record at `0x800A7B80` (made, thread, the orders' queue, the interrupt's, the
/// PI's, `func_800944E0`, `func_800945C0`), the thread (id 0, `0x8014B1E0`, running `func_800947F0`) at
/// `priority`, the start ([`func_8008B960`]). Meanwhile the caller has at least that priority.
///
/// Frame (`sp - 0x30`): as [`func_8008BAB0`]'s, the four arguments in their home slots. Leaves the
/// callees' registers.
///
/// Domain: a thread runs. The PI's registers and thread switches: doubles in the harness.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8008BDC0(rdram: *mut u8, ctx: *mut RecompContext) {
    const DONE: u32 = 0x8014_C390;
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    let sp = addu(g[SP], (-0x30i64) as u64);
    g[SP] = sp;
    sw(m, sp, 0x20, g[S0]);
    g[S0] = li(0x800A_7B80);
    g[T6] = lw(m, g[S0], 0);
    sw(m, sp, 0x24, g[RA]);
    for (r, at) in [(A0, 0x30), (A1, 0x34), (A2, 0x38), (A3, 0x3C)] {
        sw(m, sp, at, g[r]);
    }
    if g[T6] == 0 {
        call(imports::func_8008BF3C, m, ctx);
        let args = [lw(m, sp, 0x34), lw(m, sp, 0x38), lw(m, sp, 0x3C)];
        call_with(m, ctx, imports::func_800880E0, &args);
        call_with(m, ctx, imports::func_800880E0, &[li(DONE), li(0x8014_C3A8), 1]);
        ctx.gpr[T7] = lw(m, li(0x800A_7FB0), 0);
        if ctx.gpr[T7] == 0 {
            call(imports::func_800937D0, m, ctx);
        }
        call_with(m, ctx, imports::func_8008AE30, &[8, li(DONE), li(0x2222_2222)]);
        ctx.gpr[T8] = u64::MAX;
        sw(m, sp, 0x28, ctx.gpr[T8]);
        call_with(m, ctx, imports::func_800941B0, &[0]);
        let g = &mut ctx.gpr;
        g[T9] = lw(m, sp, 0x30);
        g[A0] = 0;
        g[AT] = slt(g[V0], g[T9]);
        g[A1] = g[T9];
        if g[AT] != 0 {
            sw(m, sp, 0x28, g[V0]);
            call(imports::func_8008BFB0, m, ctx);
        }
        call(imports::func_8008CA80, m, ctx);
        let g = &mut ctx.gpr;
        g[T1] = lw(m, sp, 0x34);
        g[T7] = lw(m, sp, 0x30);
        g[T0] = 1;
        (g[T2], g[T3]) = (li(DONE), li(0x8014_C4D8));
        (g[T4], g[T5], g[T6]) = (li(0x8009_44E0), li(0x8009_45C0), li(DONE));
        sw(m, sp, 0x2C, g[V0]);
        let (record, thread) = (g[S0], li(0x8014_B1E0));
        sw(m, record, 0, g[T0]);
        sw(m, record, 4, thread);
        sw(m, record, 0xC, g[T2]);
        sw(m, record, 0x10, g[T3]);
        sw(m, record, 0x14, g[T4]);
        sw(m, record, 0x18, g[T5]);
        sw(m, sp, 0x10, g[T6]);
        sw(m, record, 8, g[T1]);
        sw(m, sp, 0x14, g[T7]);
        call_with(m, ctx, imports::func_8008B810, &[thread, 0, li(0x8009_47F0), record]);
        call_with(m, ctx, imports::func_8008B960, &[thread]);
        ctx.gpr[A0] = lw(m, sp, 0x2C);
        call(imports::func_8008CAA0, m, ctx);
        let g = &mut ctx.gpr;
        g[T8] = lw(m, sp, 0x28);
        g[AT] = u64::MAX;
        g[A0] = 0;
        if g[T8] != g[AT] {
            g[A1] = g[T8];
            call(imports::func_8008BFB0, m, ctx);
        }
    }
    let g = &mut ctx.gpr;
    g[RA] = lw(m, sp, 0x24);
    g[S0] = lw(m, sp, 0x20);
    g[SP] = addu(sp, 0x30);
}

/// `func_8008BFB0(t, priority)` (libultra's `osSetThreadPri`, by shape): with interrupts off, thread `t`
/// (the running one, `0x800A7BC0`, if 0) gets the priority (`+4`) if it had another; if it doesn't run
/// and isn't stopped (state 1) it is taken off its queue (`+8`, [`func_8008CAC0`]) and put on it again
/// ([`func_8008D22C`]) at its new place. Then, if the run queue's first has a higher priority than the
/// running thread, that one becomes runnable and waits there (`func_8008D12C`).
///
/// Frame (`sp - 0x28`): `s0` (the interrupts' old state), `ra` at `+0x18`, `+0x1C`, restored; the
/// arguments in their home slots, `t` replaced there. Leaves the callees' registers.
///
/// Domain: a thread runs; `t` and the queues in RDRAM. The thread switch as for [`func_8008B960`].
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8008BFB0(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    let sp = addu(g[SP], (-0x28i64) as u64);
    g[SP] = sp;
    sw(m, sp, 0x1C, g[RA]);
    sw(m, sp, 0x28, g[A0]);
    sw(m, sp, 0x2C, g[A1]);
    sw(m, sp, 0x18, g[S0]);
    call(imports::func_8008CA80, m, ctx);
    let g = &mut ctx.gpr;
    g[T6] = lw(m, sp, 0x28);
    g[S0] = g[V0];
    if g[T6] == 0 {
        g[T7] = lw(m, li(RUNNING_THREAD), 0);
        sw(m, sp, 0x28, g[T7]);
    }
    g[T8] = lw(m, sp, 0x28);
    g[T0] = lw(m, sp, 0x2C);
    g[T9] = lw(m, g[T8], 4);
    if g[T9] != g[T0] {
        sw(m, g[T8], 4, g[T0]);
        g[T2] = lw(m, li(RUNNING_THREAD), 0);
        g[T1] = lw(m, sp, 0x28);
        if g[T1] != g[T2] {
            g[T3] = lhu(m, g[T1], 0x10);
            g[AT] = 1;
            if g[T3] != g[AT] {
                let args = [lw(m, g[T1], 8), g[T1]];
                call_with(m, ctx, imports::func_8008CAC0, &args);
                ctx.gpr[T4] = lw(m, sp, 0x28);
                let args = [lw(m, ctx.gpr[T4], 8), ctx.gpr[T4]];
                call_with(m, ctx, imports::func_8008D22C, &args);
            }
        }
        let g = &mut ctx.gpr;
        g[T7] = lw(m, li(RUN_QUEUE), 0);
        g[T5] = lw(m, li(RUNNING_THREAD), 0);
        g[T9] = lw(m, g[T7], 4);
        g[T6] = lw(m, g[T5], 4);
        g[AT] = slt(g[T6], g[T9]);
        if g[AT] != 0 {
            g[T0] = 2;
            sh(m, g[T5], 0x10, g[T0]);
            g[A0] = li(RUN_QUEUE);
            call(imports::func_8008D12C, m, ctx);
        }
    }
    ctx.gpr[A0] = ctx.gpr[S0];
    call(imports::func_8008CAA0, m, ctx);
    let g = &mut ctx.gpr;
    g[RA] = lw(m, sp, 0x1C);
    g[S0] = lw(m, sp, 0x18);
    g[SP] = addu(sp, 0x28);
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

/// `func_8008C100(mq, block, to, bytes)` (libultra's `osEepromLongRead`, by shape): the EEPROM's
/// blocks from `block` on (a byte: 255 is followed by 0), 8 bytes each, until there are `bytes` or more
/// ([`func_80094C80`]). Returns 0, or at once what a block's read returned other than that.
///
/// Frame (`sp - 0x20`): `ra` at `+0x14`, restored; the result at `+0x1C`; the arguments in their home slots, where they
/// go on. Leaves the callee's registers and `t8`..`t4` of the last block.
///
/// Domain: the callee's.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8008C100(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x20i64) as u64);
    let sp = g[SP];
    sw(m, sp, 0x2C, g[A3]);
    g[T6] = lw(m, sp, 0x2C);
    for (off, r) in [(0x14, RA), (0x20, A0), (0x24, A1), (0x28, A2)] {
        sw(m, sp, off, g[r]);
    }
    sw(m, sp, 0x1C, 0);
    let mut left = g[T6];
    while (left as i64) > 0 {
        let block = [lw(m, sp, 0x20), lbu(m, sp, 0x27), lw(m, sp, 0x28)];
        call_with(m, ctx, imports::func_80094C80, &block);
        let g = &mut ctx.gpr;
        sw(m, sp, 0x1C, g[V0]);
        g[T7] = lw(m, sp, 0x1C);
        if g[T7] != 0 {
            break;
        }
        (g[T8], g[T0], g[T2]) = (lw(m, sp, 0x2C), lbu(m, sp, 0x27), lw(m, sp, 0x28));
        g[T9] = addu(g[T8], (-8i64) as u64);
        sw(m, sp, 0x2C, g[T9]);
        (g[T4], g[T1], g[T3]) = (lw(m, sp, 0x2C), addu(g[T0], 1), addu(g[T2], 8));
        sb(m, sp, 0x27, g[T1]);
        sw(m, sp, 0x28, g[T3]);
        left = g[T4];
    }
    let g = &mut ctx.gpr;
    g[V0] = lw(m, sp, 0x1C);
    g[RA] = lw(m, sp, 0x14);
    g[SP] = addu(sp, 0x20);
}

/// `func_8008C190(mq, block, from, bytes)` (libultra's `osEepromLongWrite`, by shape): as
/// [`func_8008C100`], the blocks are written ([`func_80094ED0`]), and after each some 12 ms (`0x89544` counts)
/// are waited for: a timer (`0x80149CB8`, [`func_800906F0`]) and its message (the queue `0x80149CD8`, made by
/// [`func_80089870`]).
///
/// Frame (`sp - 0x30`): `ra` at `+0x24`, restored; the timer's arguments from `+0x10`; the result at `+0x2C`; the
/// arguments in their home slots, where they go on. Leaves the callees' registers and `t8` how many are left.
///
/// Domain: the callees'; the timer gets its message.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8008C190(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x30i64) as u64);
    let sp = g[SP];
    sw(m, sp, 0x3C, g[A3]);
    g[T6] = lw(m, sp, 0x3C);
    for (off, r) in [(0x24, RA), (0x30, A0), (0x34, A1), (0x38, A2)] {
        sw(m, sp, off, g[r]);
    }
    sw(m, sp, 0x2C, 0);
    let mut left = g[T6];
    while (left as i64) > 0 {
        let block = [lw(m, sp, 0x30), lbu(m, sp, 0x37), lw(m, sp, 0x38)];
        call_with(m, ctx, imports::func_80094ED0, &block);
        let g = &mut ctx.gpr;
        sw(m, sp, 0x2C, g[V0]);
        g[T7] = lw(m, sp, 0x2C);
        if g[T7] != 0 {
            break;
        }
        (g[T8], g[T0], g[T2]) = (lw(m, sp, 0x3C), lbu(m, sp, 0x37), lw(m, sp, 0x38));
        (g[T6], g[T7], g[T4], g[T5]) = (li(EEPROM_QUEUE), li(0x8014_9CF0), 0, 0);
        (g[T9], g[T1], g[T3]) = (addu(g[T8], (-8i64) as u64), addu(g[T0], 1), addu(g[T2], 8));
        sw(m, sp, 0x3C, g[T9]);
        sb(m, sp, 0x37, g[T1]);
        sw(m, sp, 0x38, g[T3]);
        for (off, r) in [(0x14, T5), (0x10, T4), (0x18, T6), (0x1C, T7)] {
            sw(m, sp, off, g[r]);
        }
        (g[A0], g[A2], g[A3]) = (li(EEPROM_TIMER), 0, 0x8_9544);
        call(imports::func_800906F0, m, ctx);
        call_with(m, ctx, imports::func_80087E80, &[li(EEPROM_QUEUE), 0, 1]);
        ctx.gpr[T8] = lw(m, sp, 0x3C);
        left = ctx.gpr[T8];
    }
    let g = &mut ctx.gpr;
    g[V0] = lw(m, sp, 0x2C);
    g[RA] = lw(m, sp, 0x24);
    g[SP] = addu(sp, 0x30);
}

/// `func_8008C280(mq)` (libultra's `osEepromProbe`, by shape): with the serial interface to itself
/// ([`func_800905F0`]) the EEPROM is asked what it is ([`func_800950F4`]): 1 for 4 Kbit, 2 for 16 Kbit, 0 for none.
///
/// Frame (`sp - 0x30`): `ra` at `+0x14`, restored; the status at `+0x24`, the result at `+0x2C`; `mq` in its home slot.
/// Leaves the callees' registers.
///
/// Domain: the callees'.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8008C280(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x30i64) as u64);
    let sp = g[SP];
    sw(m, sp, 0x14, g[RA]);
    sw(m, sp, 0x30, g[A0]);
    call(imports::func_800905F0, m, ctx);
    let mq = lw(m, sp, 0x30);
    call_with(m, ctx, imports::func_800950F4, &[mq, addu(sp, 0x24)]);
    let g = &mut ctx.gpr;
    g[T6] = lhu(m, sp, 0x24);
    g[V1] = 0;
    if g[V0] == 0 {
        g[T7] = g[T6] & 0xC000;
        g[AT] = 0xC000;
        g[V1] = match g[T7] {
            0x8000 => 1,
            0xC000 => 2,
            _ => 0,
        };
    }
    sw(m, sp, 0x2C, g[V1]);
    call(imports::func_80090634, m, ctx);
    let g = &mut ctx.gpr;
    g[RA] = lw(m, sp, 0x14);
    g[V0] = lw(m, sp, 0x2C);
    g[SP] = addu(sp, 0x30);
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

/// `func_8008C598(x)` (`__d_to_ull`): the double in `f12` cut to an unsigned 64-bit whole, in `v0`
/// (its high word) and `v1` (its low).
///
/// Leaves `f4` the bits converted, `t6` FCR31 as it was, `at` = `0x43E00000`. Frameless.
///
/// The C's `get_cop1_cs` gives the rounding bits alone, so its second path (2^63 and more, by the
/// flags) never runs under the oracle (NOTES.md, "FPU control register"): there a value that is no
/// `i64`, or a negative one, gives all ones or, by the host's `llrint`, 0.
///
/// Domain: `x` not NaN (the C stops).
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8008C598(rdram: *mut u8, ctx: *mut RecompContext) {
    let (_mem, ctx) = enter(rdram, ctx);
    let bits = fpu::cvt_l_d(ctx.fpr[12].d(), fpu::TO_ZERO);
    ctx.gpr[AT] = li(0x43E0_0000);
    unsigned_long(ctx, bits);
}

/// The end of [`func_8008C598`] and [`func_8008C638`]: the bits converted, all ones if negative, in
/// two registers.
fn unsigned_long(ctx: &mut RecompContext, bits: u64) {
    let g = &mut ctx.gpr;
    ctx.fpr[4].u64 = bits;
    g[T6] = 0; // FCR31: the rounding mode, to nearest.
    let v = if (bits as i64) < 0 { u64::MAX } else { bits };
    (g[V0], g[V1]) = (s32((v >> 32) as u32), s32(v as u32));
}

/// `func_8008C638(x)` (`__f_to_ull`): the same as [`func_8008C598`] for the float in `f12`; `at` =
/// `0x5F000000`.
///
/// Domain: `x` not NaN (the C stops).
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8008C638(rdram: *mut u8, ctx: *mut RecompContext) {
    let (_mem, ctx) = enter(rdram, ctx);
    let bits = fpu::cvt_l_s(ctx.fpr[12].fl(), fpu::TO_ZERO);
    ctx.gpr[AT] = li(0x5F00_0000);
    unsigned_long(ctx, bits);
}

/// The 64-bit argument of the next four, `a0` its high word and `a1` its low, put in their home
/// slots, `t6` and `f4`.
fn long_argument(m: &mut Mem, ctx: &mut RecompContext) -> u64 {
    let g = &mut ctx.gpr;
    sw(m, g[SP], 0, g[A0]);
    sw(m, g[SP], 4, g[A1]);
    g[T6] = ld(m, g[SP], 0);
    ctx.fpr[4].u64 = g[T6];
    g[T6]
}

/// `func_8008C6D4(v)` (`__ll_to_d`): the signed 64-bit `v` as the double nearest, in `f0`.
/// Frameless; `v` in its home slots, `t6` and `f4`.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8008C6D4(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let v = long_argument(&mut mem, ctx);
    ctx.fpr[0].set_d(v as i64 as f64);
}

/// `func_8008C6EC(v)` (`__ll_to_f`): the signed 64-bit `v` as the float nearest, in `f0`.
/// Frameless; `v` in its home slots, `t6` and `f4`.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8008C6EC(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let v = long_argument(&mut mem, ctx);
    ctx.fpr[0].set_fl(v as i64 as f32);
}

/// `func_8008C704(v)` (`__ull_to_d`): the unsigned 64-bit `v` as a double, in `f0`: as if signed, and
/// from 2^63 on 2^32 more.
///
/// QUIRK: that ought to be 2^64 more: the constant's high word is `0x41F00000`, 2^32. So such a `v`
/// gives a negative number, as in libultra itself.
///
/// Frameless; `v` in its home slots, `t6` and `f4`; from 2^63 on `f6` = 2^32 and `at` its high word.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8008C704(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let v = long_argument(&mut mem, ctx) as i64;
    let f = &mut ctx.fpr;
    f[0].set_d(v as f64);
    if v < 0 {
        const MORE: f64 = 4_294_967_296.0;
        ctx.gpr[AT] = li(0x41F0_0000);
        f[6].set_d(MORE);
        f[0].set_d(f[0].d() + MORE);
    }
}

/// `func_8008C738(v)` (`__ull_to_f`): the same as [`func_8008C704`] as a float, 2^32 more from 2^63 on
/// (QUIRK, the same).
///
/// Frameless; `v` in its home slots, `t6` and `f4`; from 2^63 on `f6` = 2^32 and `at` its bits.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8008C738(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let v = long_argument(&mut mem, ctx) as i64;
    let f = &mut ctx.fpr;
    f[0].set_fl(v as f32);
    if v < 0 {
        const MORE: f32 = 4_294_967_296.0;
        ctx.gpr[AT] = li(0x4F80_0000);
        f[6].set_fl(MORE);
        f[0].set_fl(f[0].fl() + MORE);
    }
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

/// `func_8008C900()` (libultra's `osPiGetCmdQueue`): the queue of the bus's thread, `[0x800A7B88]`; 0 if there
/// is none (`[0x800A7B80]` 0). Leaves `t6` that.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8008C900(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mem, ctx) = enter(rdram, ctx);
    let g = &mut ctx.gpr;
    g[T6] = lw(&mem, li(0x800A_7B80), 0);
    g[V0] = if g[T6] != 0 { lw(&mem, li(0x800A_7B88), 0) } else { 0 };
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

/// `func_8008CB00()` (`__osExceptionPreamble`, by shape): on to `0x8008CB10`, the exceptions' handler
/// (`__osException`; it has no generated C), by way of `k0`. The game never calls it: it is what
/// is copied to the exceptions' addresses.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8008CB00(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    ctx.gpr[K0] = li(0x8008_CB10);
    let handler = imports::runtime::get_function(ctx.gpr[K0] as i32).expect("LOOKUP_FUNC");
    call(handler, m, ctx);
}

/// `func_8008D044(event)` (the exceptions' `send_mesg`, by shape): the message of an event (`event` its
/// place in the table at `0x80149D00`: the queue and the message) goes to the end of its queue, if there is one and it
/// isn't full; the first thread that waits for one becomes runnable (from the queue's list, [`func_8008D274`],
/// to `0x800A7BB8`'s, [`func_8008D22C`]).
///
/// It returns by `jr s2`, `ra` as it came (its callers are the exceptions' own code, which has no
/// generated C): N64Recomp makes that a call of the function at that address, and so does this.
///
/// Frameless. Leaves `s2` = `ra`, `t1` the queue, `t2`..`t5` and `at` what the place was made of, or the
/// callees' registers.
///
/// Domain: `ra` a function's address; the queue in RDRAM, its size not 0 if it isn't full (a break in the C).
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8008D044(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[T2] = addu(li(0x8014_9D00), g[A0]);
    g[T1] = lw(m, g[T2], 0);
    g[S2] = g[RA];
    if g[T1] != 0 {
        let queue = g[T1];
        g[T3] = lw(m, queue, 8);
        g[T4] = lw(m, queue, 0x10);
        g[AT] = slt(g[T3], g[T4]);
        if g[AT] != 0 {
            g[T5] = lw(m, queue, 0xC);
            g[T5] = addu(g[T5], g[T3]);
            let (_, place) = div(g[T5], g[T4]);
            if g[T4] == 0 {
                imports::runtime::do_break(0x8008_D088);
            }
            g[AT] = li(0x8000_0000);
            if g[T4] == u64::MAX && g[T5] == g[AT] {
                imports::runtime::do_break(0x8008_D0A0);
            }
            g[T4] = lw(m, queue, 0x14);
            g[T5] = sll(place, 2);
            g[T4] = addu(g[T4], g[T5]);
            g[T5] = lw(m, g[T2], 4);
            g[T2] = addu(g[T3], 1);
            sw(m, g[T4], 0, g[T5]);
            sw(m, queue, 8, g[T2]);
            g[T2] = lw(m, queue, 0);
            g[T3] = lw(m, g[T2], 0);
            if g[T3] != 0 {
                call_with(m, ctx, imports::func_8008D274, &[queue]);
                let thread = ctx.gpr[V0];
                ctx.gpr[T2] = thread;
                call_with(m, ctx, imports::func_8008D22C, &[li(0x800A_7BB8), thread]);
            }
        }
    }
    let back = imports::runtime::get_function(ctx.gpr[S2] as i32).expect("LOOKUP_FUNC");
    call(back, m, ctx);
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

/// `func_8008D5FC(resampler, heap)` (libaudio's `alResampleNew`, by shape): a new filter that changes
/// the pitch ([`func_80095AA0`]: its functions `func_8008EADC` and `func_8008E9F0`, kind 1), with 0x20 bytes
/// of state from `heap` ([`func_80087FC0`]) at `+0x14`; the ratio `+0x18` = 1.0, `+0x24` = 1 (the first time),
/// `+0x1C`, `+0x20`, `+0x28`..`+0x30` = 0.
///
/// Frame (`sp - 0x20`): `ra` at `+0x1C`, restored; the size asked for at `+0x10`; the arguments in their
/// home slots. Leaves `t0` = `resampler`, `t7` = 1, `f4` = 0, `f6` = 1.0 and the callees' registers.
///
/// Domain: the callees'.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8008D5FC(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x20i64) as u64);
    let (sp, resampler, heap) = (g[SP], g[A0], g[A1]);
    sw(m, sp, 0x1C, g[RA]);
    sw(m, sp, 0x20, resampler);
    sw(m, sp, 0x24, heap);
    call_with(m, ctx, imports::func_80095AA0, &[resampler, li(0x8008_EADC), li(0x8008_E9F0), 1]);
    ctx.gpr[T6] = 0x20;
    sw(m, sp, 0x10, 0x20);
    let heap = lw(m, sp, 0x24);
    call_with(m, ctx, imports::func_80087FC0, &[0, 0, heap, 1]);
    let (g, f) = (&mut ctx.gpr, &mut ctx.fpr);
    g[T0] = lw(m, sp, 0x20);
    let one = li(0x3F80_0000);
    (g[AT], g[T7]) = (one, 1);
    f[4].set_u32l(0);
    f[6].set_u32l(one as u32);
    for (off, v) in [(0x14, g[V0]), (0x24, 1), (0x30, 0), (0x1C, 0), (0x28, 0), (0x2C, 0), (0x20, 0), (0x18, one)] {
        sw(m, g[T0], off, v);
    }
    g[RA] = lw(m, sp, 0x1C);
    g[SP] = addu(sp, 0x20);
}

/// `func_8008D684(loader, maker, heap)` (libaudio's `alLoadNew`, by shape): the filter that brings a voice's
/// samples: its function `func_8008E54C` (ADPCM until it has a wave) and its parameters' [`func_8008DEA0`]
/// ([`func_80095AA0`]); two states of 0x20 bytes from the heap (`+0x14`, `+0x18`); what brings the bytes,
/// `+0x30`, is what `maker(loader + 0x34)` returns; at the start (`+0x3C`, `+0x44` = 0, `+0x40` = 1).
///
/// Frame (`sp - 0x28`): `s0`, `ra` at `+0x20`, `+0x24`, restored; two arguments in their home slots. Leaves
/// `t8` = 1, `t9` the maker, and its registers.
///
/// Domain: `loader` and the heap in RDRAM.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8008D684(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    let (sp, loader) = (subu(g[SP], 0x28), g[A0]);
    g[SP] = sp;
    sw(m, sp, 0x2C, g[A1]);
    sw(m, sp, 0x30, g[A2]);
    sw(m, sp, 0x24, g[RA]);
    sw(m, sp, 0x20, g[S0]);
    g[S0] = loader;
    call_with(m, ctx, imports::func_80095AA0, &[loader, li(0x8008_E54C), li(0x8008_DEA0), 0]);
    for off in [0x14, 0x18] {
        sw(m, sp, 0x10, 0x20);
        let heap = lw(m, sp, 0x30);
        call_with(m, ctx, imports::func_80087FC0, &[0, 0, heap, 1]);
        sw(m, loader, off, ctx.gpr[V0]);
    }
    let g = &mut ctx.gpr;
    g[T9] = lw(m, sp, 0x2C);
    g[A0] = addu(loader, 0x34);
    call_t9(m, ctx);
    let g = &mut ctx.gpr;
    g[T8] = 1;
    sw(m, g[S0], 0x30, g[V0]);
    sw(m, g[S0], 0x3C, 0);
    sw(m, g[S0], 0x40, g[T8]);
    sw(m, g[S0], 0x44, 0);
    g[RA] = lw(m, sp, 0x24);
    g[S0] = lw(m, sp, 0x20);
    g[SP] = addu(sp, 0x28);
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

/// `func_8008D7D0(filter)` (libaudio's `_init_lpfilter`, by shape): the coefficients of a low-pass
/// filter from its strength, the halfword `+0`, halved to `c`: `+2` = 0x4000 - `c`, `+8`..`+0x17` eight
/// halfwords 0, from `+0x18` eight that are the powers of `c / 0x4000` by 0x4000, cut; the word `+0x2C`,
/// "first time", 1.
///
/// Leaves the scratch registers as the C does. Frameless. Domain: `filter`'s 0x30 bytes in RDRAM.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8008D7D0(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let (g, f) = (&mut ctx.gpr, &mut ctx.fpr);
    const ONE: f64 = 16384.0;
    let filter = g[A0];
    g[V0] = lh(m, filter, 0);
    g[T6] = sll(g[V0], 14);
    // (Cut to a halfword, which it is.)
    g[V1] = sra(g[T6], 15);
    g[T7] = sll(g[V1], 16);
    (g[T9], g[T1]) = (0x4000, 1);
    g[T0] = subu(0x4000, g[V1]);
    sh(m, filter, 2, g[T0]);
    sw(m, filter, 0x2C, 1);
    for k in 0..8 {
        sh(m, addu(filter, 2 * k), 8, 0);
    }
    sh(m, filter, 0x18, g[V1]);
    f[4].set_u32l(g[V1] as u32);
    f[6].set_d(f64::from(g[V1] as i32));
    f[12].set_d(ONE);
    f[2].set_d(f[6].d() / ONE);
    f[0].u64 = f[2].u64;
    for k in 1..8 {
        f[0].set_d(f[0].d() * f[2].d());
        f[8].set_d(f[0].d() * ONE);
        f[10].set_u32l(fpu::trunc_w_d(f[8].d()));
        g[T3] = s32(f[10].u32l());
        sh(m, addu(filter, 2 * k), 0x18, g[T3]);
    }
    (g[A1], g[A2], g[AT]) = (0x10, addu(filter, 0x20), 0);
}

/// `func_8008D870(effect, config, heap)` (libaudio's `alFxNew`, by shape): an echo or the like: a filter
/// ([`func_80095AA0`], its handler `0x800963B4`, kind 5) with two more handlers (`+4` = `0x800963CC`,
/// `+0x28` = [`func_80096158`]) by the table of its kind, the byte `[config + 0x1C]`: 1 to 5 at
/// `0x800A7BF0`, `7C58`, `7D08`, `7D30`, `7CE0`, 6 at `[config + 0x20]`, else at `0x800A7D58`. The
/// table's words: how many delay lines (a byte, `+0x24`), 0x28 bytes each at `+0x20`; how many samples its
/// ring has (`+0x1C`, cleared at `+0x14`, `+0x18`); then for each line 8 words:
/// - its input and output `+0`, `+4`, the halfwords `+0xA`, `+8`, `+0xC`;
/// - how fast it wavers, `x`: 0 and nothing at `+0x24`; else `+0x10` = `x / 1000 * 2 /` the rate
///   `[config + 0x18]`, `+0x14` = 1.0, `+0x18` = 0, `+0x1C` = how far, the next word, by the double at
///   `0x800ADEE8` of its delay, and at `+0x24` a resampler of 0x34 bytes, its state at `+0x14`, `+0x20` = 0.0,
///   `+0x24` = 1;
/// - a filter's strength: 0 and nothing at `+0x20`; else a filter of 0x30 bytes there, its state at `+0x28`, its
///   coefficients made ([`func_8008D7D0`]).
///
/// All of it from the heap ([`func_80087FC0`]).
///
/// Frame (`sp - 0x68`): `f20`..`f26` at `+0x20`..`+0x38`, `s0`..`s7`, `fp`, `ra` at `+0x40`..`+0x64`, restored;
/// `config` in its home slot. Leaves the scratch registers as the C does.
///
/// Domain: the heap with room for it (no check); no NaN by a rate of 0; the callees'.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8008D870(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    const SAVED: [(i32, usize); 10] = [(0x58, S6), (0x64, RA), (0x54, S5), (0x60, FP), (0x5C, S7), (0x50, S4), (0x4C, S3), (0x48, S2), (0x44, S1), (0x40, S0)];
    const SAVED_F: [(i32, usize); 4] = [(0x38, 26), (0x30, 24), (0x28, 22), (0x20, 20)];
    const TABLES: [u32; 6] = [0x800A_7D58, 0x800A_7BF0, 0x800A_7C58, 0x800A_7D08, 0x800A_7D30, 0x800A_7CE0];
    let (g, f) = (&mut ctx.gpr, &mut ctx.fpr);
    g[SP] = addu(g[SP], (-0x68i64) as u64);
    let (sp, effect, config, heap) = (g[SP], g[A0], g[A1], g[A2]);
    for (off, r) in SAVED {
        sw(m, sp, off, g[r]);
    }
    for (off, r) in SAVED_F {
        sd(m, sp, off, f[r].u64);
    }
    sw(m, sp, 0x6C, config);
    (g[S6], g[S5]) = (heap, effect);
    call_with(m, ctx, imports::func_80095AA0, &[effect, 0, li(0x8009_63B4), 5]);
    sw(m, effect, 4, li(0x8009_63CC));
    sw(m, effect, 0x28, li(0x8009_6158));
    let kind = lbu(m, config, 0x1C);
    ctx.gpr[S3] = match kind {
        6 => lw(m, config, 0x20),
        k => li(TABLES.get(k as usize).copied().unwrap_or(TABLES[0])),
    };
    let table = ctx.gpr[S3];
    let lines = lw(m, table, 0);
    ctx.gpr[S1] = 2;
    sb(m, effect, 0x24, lines);
    let samples = lw(m, table, 4);
    sw(m, effect, 0x1C, samples);
    let own = fx_heap(m, ctx, lines & 0xFF, 0x28);
    sw(m, effect, 0x20, own);
    let samples = lw(m, effect, 0x1C);
    ctx.gpr[T3] = 2;
    let ring = fx_heap(m, ctx, samples, 2);
    let g = &mut ctx.gpr;
    g[T4] = lw(m, effect, 0x1C);
    sw(m, effect, 0x14, ring);
    sw(m, effect, 0x18, ring);
    g[V1] = 0;
    if g[T4] != 0 {
        loop {
            // (A halfword counts them: more than 0xFFFF never end.)
            (g[T5], g[T6]) = (lw(m, effect, 0x14), sll(g[V1], 1));
            g[T7] = addu(g[T5], g[T6]);
            sh(m, g[T7], 0, 0);
            g[V1] = addu(g[V1], 1) & 0xFFFF;
            (g[T9], g[T8]) = (lw(m, effect, 0x1C), g[V1]);
            g[AT] = sltu(g[T8], g[T9]);
            if g[AT] == 0 {
                break;
            }
        }
    }
    g[T0] = lbu(m, effect, 0x24);
    (g[S4], g[AT], g[FP]) = (0, li(0x3F80_0000), 1);
    if g[T0] != 0 {
        let f = &mut ctx.fpr;
        f[24].set_fl(1.0);
        f[22].set_fl(1000.0);
        f[26].set_u32l(0);
        f[20].u64 = ld(m, li(0x800A_DEE8), 0);
        g[S7] = 0x28;
        loop {
            fx_line(m, ctx);
            let g = &mut ctx.gpr;
            g[S4] = addu(g[S4], 1) & 0xFFFF;
            g[T1] = g[S4];
            g[AT] = slt(g[T1], g[T2]);
            if g[AT] == 0 {
                break;
            }
        }
    }
    let (g, f) = (&mut ctx.gpr, &mut ctx.fpr);
    for (off, r) in SAVED_F {
        f[r].u64 = ld(m, sp, off);
    }
    for (off, r) in SAVED {
        g[r] = lw(m, sp, off);
    }
    g[SP] = addu(sp, 0x68);
}

/// `many` of `size` bytes from the heap `s6` ([`func_80087FC0`]).
unsafe fn fx_heap(m: &mut Mem, ctx: &mut RecompContext, many: u64, size: u64) -> u64 {
    let heap = ctx.gpr[S6];
    sw(m, ctx.gpr[SP], 0x10, size);
    call_with(m, ctx, imports::func_80087FC0, &[0, 0, heap, many]);
    ctx.gpr[V0]
}

/// The delay line `s4` of [`func_8008D870`], by the table's words from `s1` on, which goes to the next's; how
/// many lines there are in `t2`.
unsafe fn fx_line(m: &mut Mem, ctx: &mut RecompContext) {
    let (g, f) = (&mut ctx.gpr, &mut ctx.fpr);
    let (effect, table, first) = (g[S5], g[S3], g[S1]);
    let at = |k: u64| addu(table, sll(addu(first, k) & 0xFFFF, 2));
    let line = addu(lw(m, effect, 0x20), g[S4].wrapping_mul(0x28));
    g[S0] = line;
    for (k, off) in [(0, 0), (1, 4)] {
        let x = lw(m, at(k), 0);
        sw(m, line, off, x);
    }
    for (k, off) in [(2, 0xA), (3, 8), (4, 0xC)] {
        g[T1] = lw(m, at(k), 0);
        sh(m, line, off, g[T1]);
    }
    (g[T5], g[T6]) = (sll(addu(first, 3) & 0xFFFF, 2), at(3));
    g[T7] = lw(m, at(3), 0);
    g[T8] = addu(first, 4) & 0xFFFF;
    g[T9] = sll(g[T8], 2);
    g[T0] = addu(first, 5) & 0xFFFF;
    g[T2] = g[T0];
    (g[T3], g[T4]) = (sll(g[T0], 2), at(5));
    g[V0] = lw(m, at(5), 0);
    if g[V0] == 0 {
        sw(m, line, 0x24, 0);
        g[S1] = addu(first, 7) & 0xFFFF;
        g[T1] = g[S1];
    } else {
        // It wavers.
        let config = lw(m, g[SP], 0x6C);
        (g[T5], g[T8], g[T9]) = (config, lw(m, line, 4), lw(m, line, 0));
        f[4].set_u32l(g[V0] as u32);
        f[6].set_fl(fpu::cvt_s_w(g[V0] as u32, fpu::NEAREST));
        g[T6] = lw(m, config, 0x18);
        g[T7] = addu(first, 6) & 0xFFFF;
        f[8].set_fl(f[6].fl() / f[22].fl());
        g[T0] = subu(g[T8], g[T9]);
        g[T1] = sll(g[T7], 2);
        f[18].set_d(f64::from(g[T6] as i32));
        g[T2] = addu(table, g[T1]);
        g[AT] = li(0x41F0_0000);
        f[0].set_d(f64::from(f[8].fl()));
        f[10].set_d(f[0].d() + f[0].d());
        f[16].set_d(f64::from(g[T0] as i32));
        f[4].set_d(f[10].d() / f[18].d());
        f[6].set_fl(fpu::cvt_s_d(f[4].d(), fpu::NEAREST));
        sw(m, line, 0x10, u64::from(f[6].u32l()));
        if (g[T0] as i64) < 0 {
            f[10].set_d(4_294_967_296.0);
            f[16].set_d(f[16].d() + f[10].d());
        }
        g[T3] = lw(m, g[T2], 0);
        g[S1] = addu(first, 7) & 0xFFFF;
        g[T4] = g[S1];
        sw(m, line, 0x14, u64::from(f[24].u32l()));
        sw(m, line, 0x18, 0);
        f[4].set_fl(fpu::cvt_s_w(g[T3] as u32, fpu::NEAREST));
        f[6].set_d(f64::from(f[4].fl()));
        f[8].set_d(f[6].d() / f[20].d());
        f[10].set_d(f[8].d() * f[16].d());
        f[18].set_fl(fpu::cvt_s_d(f[10].d(), fpu::NEAREST));
        sw(m, line, 0x1C, u64::from(f[18].u32l()));
        ctx.gpr[T5] = 0x34;
        let resampler = fx_heap(m, ctx, 1, 0x34);
        sw(m, line, 0x24, resampler);
        let state = fx_heap(m, ctx, 1, 0x20);
        let resampler = lw(m, line, 0x24);
        sw(m, resampler, 0x14, state);
        let resampler = lw(m, line, 0x24);
        sw(m, resampler, 0x20, u64::from(ctx.fpr[26].u32l()));
        let resampler = lw(m, line, 0x24);
        sw(m, resampler, 0x24, 1);
        for r in [T7, T8, T9] {
            ctx.gpr[r] = resampler;
        }
    }
    let g = &mut ctx.gpr;
    g[S2] = addu(table, sll(g[S1], 2));
    g[T3] = lw(m, g[S2], 0);
    (g[A0], g[A1], g[A2]) = (0, 0, g[S6]);
    if g[T3] == 0 {
        g[S1] = addu(g[S1], 1) & 0xFFFF;
        g[T0] = g[S1];
        sw(m, line, 0x20, 0);
    } else {
        let filter = fx_heap(m, ctx, 1, 0x30);
        sw(m, line, 0x20, filter);
        let state = fx_heap(m, ctx, 1, 8);
        let g = &mut ctx.gpr;
        (g[T4], g[T5], g[T6]) = (0x30, 8, lw(m, line, 0x20));
        g[S1] = addu(g[S1], 1) & 0xFFFF;
        g[T9] = g[S1];
        sw(m, g[T6], 0x28, state);
        (g[T8], g[T7]) = (lw(m, line, 0x20), lw(m, g[S2], 0));
        sh(m, g[T8], 0, g[T7]);
        let filter = lw(m, line, 0x20);
        call_with(m, ctx, imports::func_8008D7D0, &[filter]);
    }
    ctx.gpr[T2] = lbu(m, effect, 0x24);
}

/// `func_8008DCB0(synth, bus, config, heap)` (libaudio's `alSynAllocFX`, by shape): the effect of the
/// auxiliary bus `bus` (a halfword; 0x4C bytes each from `[synth + 0x34]`, the effect at `+0x20`) is made
/// ([`func_8008D870`]) and stands between that bus, its source ([`func_800963B4`]`(effect, 1, bus)`), and the
/// main one `[synth + 0x30]` ([`func_8008DD50`]`(main, 2, effect)`). Returns the effect.
///
/// Frame (`sp - 0x20`): `s0`, `s1`, `ra` at `+0x14`..`+0x1C`, restored; `bus` in its home slot. Leaves the
/// callees' registers, `t2` the buses.
///
/// Domain: the callees'.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8008DCB0(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x20i64) as u64);
    let (sp, synth) = (g[SP], g[A0]);
    for (off, r) in [(0x18, S1), (0x1C, RA), (0x14, S0), (0x24, A1)] {
        sw(m, sp, off, g[r]);
    }
    g[T0] = sll(g[A1], 16);
    g[T6] = sra(g[T0], 16);
    let off = multu(g[T6], 0x4C).0;
    (g[S0], g[S1]) = (synth, off);
    g[T7] = lw(m, synth, 0x34);
    let args = [addu(addu(g[T7], off), 0x20), g[A2], g[A3]];
    call_with(m, ctx, imports::func_8008D870, &args);
    ctx.gpr[T8] = lw(m, synth, 0x34);
    let bus = addu(ctx.gpr[T8], off);
    call_with(m, ctx, imports::func_800963B4, &[addu(bus, 0x20), 1, bus]);
    ctx.gpr[T9] = lw(m, synth, 0x34);
    let (main, effect) = (lw(m, synth, 0x30), addu(addu(ctx.gpr[T9], off), 0x20));
    call_with(m, ctx, imports::func_8008DD50, &[main, 2, effect]);
    let g = &mut ctx.gpr;
    g[T2] = lw(m, synth, 0x34);
    g[V0] = addu(addu(g[T2], off), 0x20);
    for (off, r) in [(0x1C, RA), (0x14, S0), (0x18, S1)] {
        g[r] = lw(m, sp, off);
    }
    g[SP] = addu(sp, 0x20);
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

/// `func_8008DD80(bus, out, count, offset, commands)` (libaudio's `alMainBusPull`, by shape; `commands` on the
/// stack): the RSP's commands that clear its two buffers of `count` samples at `0x440` and `0x580` and mix each of
/// the bus's `[bus + 0x14]` sources (`[[bus + 0x1C]]`; its function `+4` makes them, with the same `out`,
/// `count`, `offset`) from `0x6C0` and `0x800` into them. The end of the commands.
///
/// Frame (`sp - 0x48`): the commands for a source at `+0x10`; `s0`..`s7`, `fp`, `ra` at `+0x20`..`+0x44`, restored. Leaves `t0`
/// `commands`, `t8` how many sources there are, or the last source's registers and what its mixing is made of.
///
/// Domain: `bus`, the sources and commands in RDRAM.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8008DD80(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    const KEPT: [(i32, usize); 10] = [(0x44, RA), (0x40, FP), (0x3C, S7), (0x38, S6), (0x34, S5), (0x30, S4), (0x2C, S3), (0x28, S2), (0x24, S1), (0x20, S0)];
    let g = &mut ctx.gpr;
    let sp = subu(g[SP], 0x48);
    g[SP] = sp;
    g[T0] = lw(m, sp, 0x58);
    for (off, r) in KEPT {
        sw(m, sp, off, g[r]);
    }
    let bus = g[A0];
    g[V1] = lw(m, bus, 0x1C);
    g[V0] = sll(g[A2], 1);
    (g[T6], g[T7]) = (0x0200_0440, 0x0200_0580);
    for (off, r) in [(0, T6), (4, V0), (8, T7), (0xC, V0)] {
        sw(m, g[T0], off, g[r]);
    }
    g[T8] = lw(m, bus, 0x14);
    (g[S5], g[S7], g[FP], g[S4], g[S0]) = (g[A2], g[A1], g[A3], bus, 0);
    g[S3] = addu(g[T0], 0x10);
    if (g[T8] as i64) > 0 {
        (g[S2], g[S1], g[S6]) = (0x0C00_7FFF, g[V1], g[V0] & 0xFFFF);
        loop {
            source_pulled(m, ctx, S1, S3, [S7, S5, FP]);
            let g = &mut ctx.gpr;
            (g[T1], g[T2], g[T3]) = (0x0800_0000, 0x06C0_0440, 0x0800_0580);
            for (off, r) in [(0, T1), (4, S6), (0xC, T2), (8, S2), (0x14, T3), (0x10, S2)] {
                sw(m, g[V0], off, g[r]);
            }
            g[T4] = lw(m, g[S4], 0x14);
            g[S0] = addu(g[S0], 1);
            g[S1] = addu(g[S1], 4);
            g[AT] = slt(g[S0], g[T4]);
            g[S3] = addu(g[V0], 0x18);
            if g[AT] == 0 {
                break;
            }
        }
    }
    let g = &mut ctx.gpr;
    g[V0] = g[S3];
    for (off, r) in KEPT {
        g[r] = lw(m, sp, off);
    }
    g[SP] = addu(sp, 0x48);
}

/// The source `[[list]]` of a bus makes its commands at `[commands]` (registers), through its function `+4`,
/// with the arguments the bus got.
unsafe fn source_pulled(m: &mut Mem, ctx: &mut RecompContext, list: usize, commands: usize, given: [usize; 3]) {
    let g = &mut ctx.gpr;
    let source = lw(m, g[list], 0);
    sw(m, g[SP], 0x10, g[commands]);
    let [out, count, offset] = given.map(|r| g[r]);
    (g[A0], g[A1], g[A2], g[A3]) = (source, out, count, offset);
    g[T9] = lw(m, source, 4);
    call_t9(m, ctx);
}

/// `func_8008DEA0(sound, what, value)` (libaudio's `alLoadParam`, by shape): `what` 4: back to the
/// start: words `+0x38`, `+0x3C` = 0, `+0x40` = 1 and, with a wave (`+0x28`), `+0x44` = its base and, looping
/// (kinds 0 and 1), `+0x24` = the loop's count. `what` 5: the wave is `value`: its base `+0x44`, `+0x38` = 0
/// and by its kind, the byte `+8`:
/// - 0, ADPCM: the function `+4` is `func_8008E54C`, the wave's length is cut to a multiple of 9,
///   `+0x2C` = its book's size (order by predictors by 16), and its loop's start, end and count
///   `+0x1C`..`+0x24`, 0 without one, the loop's state copied to `[+0x18]` ([`func_80096710`], 0x20 bytes);
/// - 1, 16-bit: the function is `func_8008E074`, and the loop the same without a state.
///
/// Anything else does nothing.
///
/// Frame (`sp - 0x18`): `ra` at `+0x14`, restored. Leaves the scratch registers as the C does.
///
/// Domain: `sound`, the wave, its loop, book and the state in RDRAM.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8008DEA0(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x18i64) as u64);
    let sp = g[SP];
    sw(m, sp, 0x14, g[RA]);
    g[A3] = g[A0];
    match g[A1] {
        4 => sound_restarts(m, g),
        5 => sound_wave(m, ctx),
        _ => g[AT] = 5,
    }
    let g = &mut ctx.gpr;
    g[RA] = lw(m, sp, 0x14);
    g[SP] = addu(sp, 0x18);
}

/// [`func_8008DEA0`]'s 4: the sound `a3` from its start.
fn sound_restarts(m: &mut Mem, g: &mut [u64; 32]) {
    let sound = g[A3];
    (g[AT], g[A0]) = (4, 1);
    sw(m, sound, 0x3C, 0);
    sw(m, sound, 0x40, 1);
    sw(m, sound, 0x38, 0);
    g[V0] = lw(m, sound, 0x28);
    if g[V0] == 0 {
        return;
    }
    g[T6] = lw(m, g[V0], 0);
    sw(m, sound, 0x44, g[T6]);
    g[V1] = lbu(m, g[V0], 8);
    let count = match g[V1] {
        0 => T7,
        1 => T8,
        _ => return,
    };
    g[V1] = lw(m, g[V0], 0xC);
    if g[V1] != 0 {
        g[count] = lw(m, g[V1], 8);
        sw(m, sound, 0x24, g[count]);
    }
}

/// [`func_8008DEA0`]'s 5: the sound `a3`'s wave is `a2`.
unsafe fn sound_wave(m: &mut Mem, ctx: &mut RecompContext) {
    let g = &mut ctx.gpr;
    let (sound, wave) = (g[A3], g[A2]);
    sw(m, sound, 0x28, wave);
    (g[AT], g[T7]) = (5, li(0x8009_0000));
    g[T6] = lw(m, wave, 0);
    sw(m, sound, 0x38, 0);
    sw(m, sound, 0x44, g[T6]);
    g[V0] = lbu(m, wave, 8);
    match g[V0] {
        0 => {
            (g[V0], g[T7], g[A1], g[AT]) = (wave, li(0x8008_E54C), 9, li(0x8000_0000));
            sw(m, sound, 4, g[T7]);
            g[T8] = lw(m, wave, 4);
            (g[T9], _) = div(g[T8], 9);
            (g[T0], _) = multu(g[T9], 9);
            sw(m, wave, 4, g[T0]);
            g[A0] = lw(m, wave, 0x10);
            (g[T1], g[T3]) = (lw(m, g[A0], 0), lw(m, g[A0], 4));
            g[T2] = sll(g[T1], 4);
            (g[T4], _) = multu(g[T2], g[T3]);
            sw(m, sound, 0x2C, g[T4]);
            if sound_loop(m, g, [T5, T6, T7, T8, T9]) {
                let (state, to) = (addu(g[T8], 0xC), lw(m, sound, 0x18));
                call_with(m, ctx, imports::func_80096710, &[state, to, 0x20]);
            }
        }
        1 => {
            (g[A0], g[V0], g[T0]) = (1, wave, li(0x8008_E074));
            sw(m, sound, 4, g[T0]);
            sound_loop(m, g, [T1, T2, T3, T4, T5]);
        }
        _ => (g[A0], g[T0]) = (1, li(0x8009_0000)),
    }
}

/// The start, end and count of the loop of the sound `a3`'s wave `v0`, 0 without a loop; whether
/// there is one. The registers of the three and, before the last two, of the loop.
fn sound_loop(m: &mut Mem, g: &mut [u64; 32], [start, at_end, end, at_count, count]: [usize; 5]) -> bool {
    let sound = g[A3];
    g[V1] = lw(m, g[V0], 0xC);
    if g[V1] == 0 {
        for off in [0x24, 0x20, 0x1C] {
            sw(m, sound, off, 0);
        }
        return false;
    }
    g[start] = lw(m, g[V1], 0);
    sw(m, sound, 0x1C, g[start]);
    g[at_end] = lw(m, g[V0], 0xC);
    g[end] = lw(m, g[at_end], 4);
    sw(m, sound, 0x20, g[end]);
    g[at_count] = lw(m, g[V0], 0xC);
    g[count] = lw(m, g[at_count], 8);
    sw(m, sound, 0x24, g[count]);
    true
}

/// `func_8008E074(loader, out, count, offset, commands)` (libaudio's `alRaw16Pull`, by shape; `commands` on the
/// stack): the RSP's commands that bring the loader's next `count` samples of 16 bits to its memory at
/// the halfword `[out]`, which goes on by the bytes a multiple of 8 begins before the first; what
/// brings them is the loader's function `+0x30` (address, bytes, `+0x34`; it returns where in physical memory
/// they are). `+0x38` is the sample it is at, `+0x44` its address.
/// - Where the loop's end (`+0x20`) is less than `count` on and there are rounds left (`+0x24`, -1: for ever): the
///   samples up to it, then from its start (`+0x1C`) on, round after round, each moved to follow the one before.
/// - Else, past the wave's end (its base and length, `[+0x28]`, `+4`), silence for the rest.
///
/// All rounds of a pull are gone, though none are left on the way (`+0x24` stays 0 then). Where a pull has nothing of the wave
/// left to bring, `+0x38` doesn't go on.
///
/// Frame (`sp - 0x50`): `s0`..`s3`, `ra` at `+0x14`..`+0x24`, restored; `+0x2C`, `+0x48`, `+0x4C`, `+0x54` what is kept over the
/// function; `offset` in its home slot. Leaves the scratch registers as the C does.
///
/// Domain: `loader`, its wave, `out` and the commands in RDRAM; a loop longer than nothing.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8008E074(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    let (sp, loader) = (subu(g[SP], 0x50), g[A0]);
    g[SP] = sp;
    g[T0] = lw(m, sp, 0x60);
    for (off, r) in [(0x20, S3), (0x14, S0), (0x24, RA), (0x1C, S2), (0x18, S1), (0x5C, A3)] {
        sw(m, sp, off, g[r]);
    }
    (g[S0], g[S3]) = (loader, g[A2]);
    (g[T2], g[T1]) = (g[A1], g[T0]);
    if g[A2] != 0 {
        g[V0] = lw(m, loader, 0x38);
        g[V1] = lw(m, loader, 0x20);
        g[T6] = addu(g[V0], g[S3]);
        g[AT] = sltu(g[V1], g[T6]);
        let mut rounds = g[AT] != 0;
        if rounds {
            g[T7] = lw(m, loader, 0x24);
            g[S2] = subu(g[V1], g[V0]);
            rounds = g[T7] != 0;
        }
        if rounds {
            raw_rounds(m, ctx);
        } else {
            raw_rest(m, ctx);
        }
    }
    let g = &mut ctx.gpr;
    g[V0] = g[T1];
    for (off, r) in [(0x24, RA), (0x14, S0), (0x18, S1), (0x1C, S2), (0x20, S3)] {
        g[r] = lw(m, sp, off);
    }
    g[SP] = addu(sp, 0x50);
}

/// The first samples a pull of 16-bit ones brings, `bytes` of them, to `[t2]`: two commands at `[sp + 0x60]`.
/// Leaves in `a2` how far past a multiple of 8 they begin.
unsafe fn raw_brought(m: &mut Mem, ctx: &mut RecompContext, bytes: u64, temps: [usize; 5]) {
    let g = &mut ctx.gpr;
    let (sp, loader) = (g[SP], g[S0]);
    let (at, state) = (lw(m, loader, 0x44), lw(m, loader, 0x34));
    sw(m, sp, 0x54, g[T2]);
    g[T9] = lw(m, loader, 0x30);
    (g[A0], g[A1], g[A2]) = (at, bytes, state);
    call_t9(m, ctx);
    let g = &mut ctx.gpr;
    let [out, low, cut, more, to] = temps;
    g[T2] = lw(m, sp, 0x54);
    g[A2] = g[V0] & 7;
    g[T0] = lw(m, sp, 0x60);
    g[out] = lh(m, g[T2], 0);
    g[A3] = addu(bytes, g[A2]);
    g[low] = g[A3] & 7;
    g[cut] = subu(g[A3], g[low]);
    g[AT] = 0x0800_0000;
    g[more] = addu(g[cut], 8);
    g[to] = g[out] & 0xFFFF | 0x0800_0000;
    g[A0] = addu(g[T0], 8);
    g[T9] = g[more] & 0xFFFF;
    sw(m, g[T0], 4, g[T9]);
    sw(m, g[T0], 0, g[to]);
    g[T1] = addu(g[T0], 0x10);
}

/// A pull of 16-bit samples past the loop's end: `s2` samples up to it, then rounds of the loop.
unsafe fn raw_rounds(m: &mut Mem, ctx: &mut RecompContext) {
    let g = &mut ctx.gpr;
    let (sp, loader) = (g[SP], g[S0]);
    g[S1] = sll(g[S2], 1);
    if (g[S2] as i64) <= 0 {
        g[A2] = 0;
    } else {
        let bytes = g[S1];
        raw_brought(m, ctx, bytes, [T8, T5, T6, T7, T4]);
        let g = &mut ctx.gpr;
        g[T3] = subu(g[V0], g[A2]);
        g[T8] = 0x0400_0000;
        sw(m, g[A0], 4, g[T3]);
        sw(m, g[A0], 0, g[T8]);
    }
    let g = &mut ctx.gpr;
    g[T4] = lh(m, g[T2], 0);
    g[AT] = slt(g[S2], g[S3]);
    g[T5] = addu(g[T4], g[A2]);
    sh(m, g[T2], 0, g[T5]);
    // Back to the loop's start.
    g[T6] = lw(m, loader, 0x28);
    g[V0] = lw(m, loader, 0x1C);
    g[T7] = lw(m, g[T6], 0);
    g[T9] = sll(g[V0], 1);
    sw(m, loader, 0x38, g[V0]);
    g[T8] = addu(g[T7], g[T9]);
    sw(m, loader, 0x44, g[T8]);
    g[T0] = lh(m, g[T2], 0);
    while ctx.gpr[AT] != 0 {
        raw_round(m, ctx);
        let g = &mut ctx.gpr;
        g[AT] = slt(g[S2], g[S3]);
    }
    let g = &mut ctx.gpr;
    g[T4] = lw(m, loader, 0x38);
    g[T9] = lw(m, loader, 0x44);
    g[T6] = sll(g[S3], 1);
    g[T5] = addu(g[T4], g[S3]);
    g[T7] = addu(g[T9], g[T6]);
    sw(m, loader, 0x38, g[T5]);
    sw(m, loader, 0x44, g[T7]);
    debug_assert_eq!(g[SP], sp);
}

/// One round of the loop, or what is left of the samples: `s2` of the `s3` left, `t0` where the last ones began.
unsafe fn raw_round(m: &mut Mem, ctx: &mut RecompContext) {
    let g = &mut ctx.gpr;
    let (sp, loader) = (g[SP], g[S0]);
    g[V0] = lw(m, loader, 0x24);
    g[T0] = addu(g[T0], g[S1]);
    g[S3] = subu(g[S3], g[S2]);
    g[AT] = u64::MAX;
    if g[V0] != g[AT] {
        g[T3] = addu(g[V0], u64::MAX);
        if g[V0] != 0 {
            sw(m, loader, 0x24, g[T3]);
        }
    }
    g[T4] = lw(m, loader, 0x20);
    g[T5] = lw(m, loader, 0x1C);
    g[V0] = subu(g[T4], g[T5]);
    g[AT] = sltu(g[S3], g[V0]);
    g[S2] = if g[AT] != 0 { g[S3] } else { g[V0] };
    let (at, state) = (lw(m, loader, 0x44), lw(m, loader, 0x34));
    sw(m, sp, 0x4C, g[T1]);
    sw(m, sp, 0x2C, g[T0]);
    g[T9] = lw(m, loader, 0x30);
    g[S1] = sll(g[S2], 1);
    (g[A0], g[A1], g[A2]) = (at, g[S1], state);
    call_t9(m, ctx);
    let g = &mut ctx.gpr;
    g[T0] = lw(m, sp, 0x2C);
    g[A1] = g[V0] & 7;
    g[T1] = lw(m, sp, 0x4C);
    g[V1] = g[T0] & 7;
    g[A3] = addu(g[S1], g[A1]);
    if g[V1] == 0 {
        g[A2] = 0;
    } else {
        g[A2] = subu(8, g[V1]);
    }
    g[T7] = addu(g[T0], g[A2]);
    g[T4] = g[A3] & 7;
    g[T5] = subu(g[A3], g[T4]);
    g[T3] = g[T7] & 0xFFFF | 0x0800_0000;
    (g[V1], g[A0]) = (g[T1], addu(g[T1], 8));
    g[T9] = addu(g[T5], 8);
    g[T6] = g[T9] & 0xFFFF;
    sw(m, g[V1], 4, g[T6]);
    sw(m, g[V1], 0, g[T3]);
    g[T8] = subu(g[V0], g[A1]);
    g[T7] = 0x0400_0000;
    sw(m, g[A0], 0, g[T7]);
    sw(m, g[A0], 4, g[T8]);
    g[T1] = addu(g[A0], 8);
    g[T3] = addu(g[T0], g[A1]);
    if g[A1] != 0 || g[A2] != 0 {
        // Moved to follow the last ones.
        g[T4] = addu(g[T3], g[A2]);
        g[T5] = g[T4] & 0xFF_FFFF;
        g[V0] = g[T1];
        g[T7] = sll(g[T0], 16);
        g[T8] = g[S1] & 0xFFFF;
        g[T3] = g[T7] | g[T8];
        g[T9] = g[T5] | 0x0A00_0000;
        sw(m, g[V0], 0, g[T9]);
        sw(m, g[V0], 4, g[T3]);
        g[T1] = addu(g[T1], 8);
    }
}

/// A pull of `s3` 16-bit samples without a loop's end in them: silence for those past the wave's.
unsafe fn raw_rest(m: &mut Mem, ctx: &mut RecompContext) {
    let g = &mut ctx.gpr;
    let (sp, loader) = (g[SP], g[S0]);
    g[V0] = lw(m, loader, 0x28);
    g[A0] = lw(m, loader, 0x44);
    g[S1] = sll(g[S3], 1);
    g[T8] = lw(m, g[V0], 0);
    g[T4] = lw(m, g[V0], 4);
    g[V1] = addu(g[A0], g[S1]);
    g[T3] = subu(g[V1], g[T8]);
    g[S2] = subu(g[T3], g[T4]);
    if (g[S2] as i64) < 0 {
        g[S2] = 0;
    }
    if slt(g[S1], g[S2]) != 0 {
        g[S2] = g[S1];
    }
    g[AT] = slt(g[S2], g[S1]);
    if g[AT] == 0 {
        sw(m, loader, 0x44, g[V1]);
    } else {
        g[A2] = 0;
        if (g[S3] as i64) > 0 {
            let bytes = subu(g[S1], g[S2]);
            sw(m, sp, 0x48, bytes);
            raw_brought(m, ctx, bytes, [T5, T8, T3, T4, T7]);
            let g = &mut ctx.gpr;
            g[T6] = subu(g[V0], g[A2]);
            g[T5] = 0x0400_0000;
            sw(m, g[A0], 4, g[T6]);
            sw(m, g[A0], 0, g[T5]);
        }
        let g = &mut ctx.gpr;
        g[T7] = lh(m, g[T2], 0);
        g[T8] = addu(g[T7], g[A2]);
        sh(m, g[T2], 0, g[T8]);
        g[T3] = lw(m, loader, 0x38);
        g[T9] = lw(m, loader, 0x44);
        g[T4] = addu(g[T3], g[S3]);
        g[T5] = addu(g[T9], g[S1]);
        sw(m, loader, 0x38, g[T4]);
        sw(m, loader, 0x44, g[T5]);
    }
    let g = &mut ctx.gpr;
    g[V1] = subu(g[S1], g[S2]);
    if g[S2] != 0 {
        if (g[V1] as i64) < 0 {
            g[V1] = 0;
        }
        g[T6] = lh(m, g[T2], 0);
        g[T7] = addu(g[T6], g[V1]);
        g[T8] = g[T7] & 0xFF_FFFF;
        g[AT] = 0x0200_0000;
        g[T3] = g[T8] | 0x0200_0000;
        sw(m, g[T1], 0, g[T3]);
        sw(m, g[T1], 4, g[S2]);
        g[T1] = addu(g[T1], 8);
    }
}

/// `func_8008E420` (libaudio's `_decodeChunk`, by shape; compiled with IDO's interprocedural register
/// allocation, its arguments in callee-saved registers): the RSP's commands at `s0` that bring the
/// loader `s2`'s next `s1` bytes of ADPCM, by its function `+0x30` (address `+0x44`, `+0x34`; it returns where in
/// physical memory they are), to the RSP's memory at `s3` (none if `s1` isn't positive); with flag 2 in `s4` set
/// the loop's state (`+0x18`); then decode them into the `s6` samples at `s5` by the flags `s4` and the state `+0x14`. The
/// first time (`+0x40`) is over. The end of the commands in `v0` and `s0`.
///
/// Frame (`sp - 0x18`): `ra` at `+0x14`, restored; `s3`, `s5` in the caller's `+0x14`, `+0x10`, not restored:
/// they are left cut to halfwords, and `s1` with what `s1`'s bytes lie past a multiple of 8. Leaves the
/// scratch registers as the C does.
///
/// Domain: `s2`, the commands in RDRAM.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8008E420(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    let (sp, loader) = (subu(g[SP], 0x18), g[S2]);
    g[SP] = sp;
    sw(m, sp, 0x2C, g[S3]);
    sw(m, sp, 0x28, g[S5]);
    g[T6] = sll(g[S3], 16);
    g[T8] = sll(g[S5], 16);
    g[S5] = sra(g[T8], 16);
    g[S3] = sra(g[T6], 16);
    sw(m, sp, 0x14, g[RA]);
    if (g[S1] as i64) <= 0 {
        g[A2] = 0;
    } else {
        let (at, bytes, state) = (lw(m, loader, 0x44), g[S1], lw(m, loader, 0x34));
        g[T9] = lw(m, loader, 0x30);
        (g[A0], g[A1], g[A2]) = (at, bytes, state);
        call_t9(m, ctx);
        let g = &mut ctx.gpr;
        g[A2] = g[V0] & 7;
        g[S1] = addu(g[S1], g[A2]);
        (g[A0], g[A1]) = (g[S0], addu(g[S0], 8));
        g[T7] = g[S3] & 0xFFFF | 0x0800_0000;
        sw(m, g[A0], 0, g[T7]);
        g[T8] = g[S1] & 7;
        g[T6] = addu(subu(g[S1], g[T8]), 8);
        g[T7] = g[T6] & 0xFFFF;
        sw(m, g[A0], 4, g[T7]);
        g[T9] = subu(g[V0], g[A2]);
        g[T8] = 0x0400_0000;
        sw(m, g[A1], 0, g[T8]);
        sw(m, g[A1], 4, g[T9]);
        g[S0] = addu(g[A1], 8);
    }
    let g = &mut ctx.gpr;
    if g[S4] & 2 != 0 {
        sw(m, g[S0], 0, 0x0F00_0000);
        let state = lw(m, loader, 0x18);
        g[T9] = state & 0x1FFF_FFFF;
        sw(m, g[S0], 4, g[T9]);
        g[S0] = addu(g[S0], 8);
    }
    // From where, to where and how many; and the decoding.
    g[V1] = g[S0];
    g[T6] = addu(g[S3], g[A2]);
    g[T8] = g[T6] & 0xFFFF | 0x0800_0000;
    sw(m, g[V1], 0, g[T8]);
    g[T8] = sll(g[S6], 1) & 0xFFFF;
    g[T9] = sll(g[S5], 16) | g[T8];
    sw(m, g[V1], 4, g[T9]);
    g[A0] = addu(g[S0], 8);
    g[T6] = sll(g[S4] & 0xFF, 16);
    g[T8] = g[T6] | 0x0100_0000;
    sw(m, g[A0], 0, g[T8]);
    g[T9] = lw(m, loader, 0x14);
    g[AT] = 0x1FFF_FFFF;
    g[T7] = g[T9] & g[AT];
    sw(m, g[A0], 4, g[T7]);
    sw(m, loader, 0x40, 0);
    g[RA] = lw(m, sp, 0x14);
    g[S0] = addu(g[A0], 8);
    g[V0] = g[S0];
    g[SP] = addu(sp, 0x18);
}

/// `func_8008E54C(loader, out, count, offset, commands)` (libaudio's `alAdpcmPull`, by shape; `commands` on
/// the stack): the RSP's commands that bring the loader's next `count` samples from ADPCM (9 bytes for
/// 16 samples) to its memory at the halfword `[out]`, which goes on to where they begin: past the 16 of the
/// state before them, by how far into its 16 the loader is (`+0x3C`). First the wave's book is loaded; then
/// each part is brought and decoded by [`func_8008E420`]. As with [`func_8008E074`], the loop is gone round if its end
/// (`+0x20`) is less than `count` on and rounds are left, each round moved to follow the one before;
/// else what is past the wave's end is silence.
///
/// QUIRK: a round is decoded past the blocks of the one before, but that began anywhere within 32 bytes: its last
/// samples may be lost to it (up to 15, by where the loop's ends are in their blocks). And a pull that has as many samples
/// in whole blocks past the wave's end as it asks for is all silence, though up to 15 of the last block were left.
///
/// Frame (`sp - 0xB0`): `s0`..`s7`, `fp`, `ra` at `+0x28`..`+0x4C`, restored; `+0x50`..`+0x90` what is kept over the callee; `out`,
/// `count`, `offset` in their home slots. Leaves the scratch registers as the C does.
///
/// Domain: `loader`, its wave and book, `out` and the commands in RDRAM; a loop longer than nothing.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8008E54C(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    const KEPT: [(i32, usize); 10] = [(0x4C, RA), (0x48, FP), (0x44, S7), (0x40, S6), (0x3C, S5), (0x38, S4), (0x34, S3), (0x30, S2), (0x2C, S1), (0x28, S0)];
    let g = &mut ctx.gpr;
    let (sp, loader) = (subu(g[SP], 0xB0), g[A0]);
    g[SP] = sp;
    for (off, r) in KEPT {
        sw(m, sp, off, g[r]);
    }
    sw(m, sp, 0xBC, g[A3]);
    sw(m, sp, 0xB4, g[A1]);
    (g[A3], g[S7], g[T0], g[T5]) = (g[A1], loader, g[A2], 0);
    if g[A2] == 0 {
        g[V0] = lw(m, sp, 0xC0);
    } else {
        // The book.
        g[A1] = lw(m, sp, 0xC0);
        g[T7] = lw(m, loader, 0x2C) & 0xFF_FFFF;
        sw(m, g[A1], 0, g[T7] | 0x0B00_0000);
        g[T9] = lw(m, loader, 0x28);
        g[T6] = lw(m, g[T9], 0x10);
        g[T8] = addu(g[T6], 8) & 0x1FFF_FFFF;
        sw(m, g[A1], 4, g[T8]);
        g[T2] = addu(g[A1], 8);
        // How many samples up to the loop's end, and how many of those are still to decode.
        g[A2] = 0;
        g[V1] = lw(m, loader, 0x38);
        g[A0] = lw(m, loader, 0x20);
        g[A1] = g[T0];
        g[T9] = addu(g[V1], g[T0]);
        g[T1] = sltu(g[A0], g[T9]);
        g[T7] = 0x10;
        if g[T1] != 0 {
            g[T6] = sltu(0, lw(m, loader, 0x24));
            g[T1] = g[T6];
        }
        g[AT] = 9;
        if g[T1] != 0 {
            g[A1] = subu(g[A0], g[V1]);
        }
        g[V1] = lw(m, loader, 0x3C);
        (g[S0], g[S2], g[S3]) = (g[T2], loader, 0);
        if g[V1] != 0 {
            g[A2] = subu(0x10, g[V1]);
        }
        g[A0] = subu(g[A1], g[A2]);
        if (g[A0] as i64) < 0 {
            g[A0] = 0;
        }
        if g[T1] == 0 {
            adpcm_rest(m, ctx);
        } else {
            adpcm_rounds(m, ctx);
        }
        ctx.gpr[V0] = ctx.gpr[T2];
    }
    let g = &mut ctx.gpr;
    for (off, r) in KEPT {
        g[r] = lw(m, sp, off);
    }
    g[SP] = addu(sp, 0xB0);
}

/// `[a3]` goes on past the state's 16 samples, or as far as the loader was into them.
unsafe fn adpcm_begun(m: &mut Mem, g: &mut [u64; 32], temps: [usize; 3]) {
    let [was, by, now] = temps;
    g[V1] = lw(m, g[S7], 0x3C);
    if g[V1] == 0 {
        g[was] = lh(m, g[A3], 0);
        g[by] = addu(g[was], 0x20);
        sh(m, g[A3], 0, g[by]);
    } else {
        g[by] = lh(m, g[A3], 0);
        g[T6] = sll(g[V1], 1);
        g[now] = addu(g[by], g[T6]);
        sh(m, g[A3], 0, g[now]);
    }
}

/// The loader goes on by `t0` samples: `+0x3C` within its 16, `+0x38` in all, `+0x44` by `t1` bytes.
unsafe fn adpcm_on(m: &mut Mem, g: &mut [u64; 32]) {
    let loader = g[S7];
    g[T9] = lw(m, loader, 0x3C);
    g[T7] = lw(m, loader, 0x38);
    g[T8] = addu(g[T9], g[T0]);
    g[T6] = g[T8] & 0xF;
    g[T8] = lw(m, loader, 0x44);
    sw(m, loader, 0x3C, g[T6]);
    g[T9] = addu(g[T7], g[T0]);
    g[T6] = addu(g[T8], g[T1]);
    sw(m, loader, 0x38, g[T9]);
    sw(m, loader, 0x44, g[T6]);
}

/// `fp` = how many blocks the `a0` samples to decode are, `t1` = their bytes.
unsafe fn adpcm_blocks(g: &mut [u64; 32], r: usize) {
    g[FP] = addu(g[A0], 0xF);
    g[r] = sra(g[FP], 4);
    g[T1] = addu(sll(g[r], 3), g[r]);
    g[FP] = g[r];
}

/// A pull of `t0` ADPCM samples past the loop's end, `a1` up to it.
unsafe fn adpcm_rounds(m: &mut Mem, ctx: &mut RecompContext) {
    let g = &mut ctx.gpr;
    let (sp, loader) = (g[SP], g[S7]);
    adpcm_blocks(g, T8);
    g[S5] = lh(m, g[A3], 0);
    g[S4] = lw(m, loader, 0x40);
    (g[S1], g[S6]) = (g[T1], g[A0]);
    for (off, r) in [(0x5C, T1), (0xB8, T0), (0xB4, A3), (0x8C, A1)] {
        sw(m, sp, off, g[r]);
    }
    call(imports::func_8008E420, m, ctx);
    let g = &mut ctx.gpr;
    for (off, r) in [(0x8C, A1), (0xB4, A3), (0xB8, T0), (0x5C, T1)] {
        g[r] = lw(m, sp, off);
    }
    g[T2] = g[V0];
    adpcm_begun(m, g, [T8, T9, T7]);
    // Back to the loop's start, its block already in the state.
    g[V0] = lw(m, loader, 0x1C);
    g[T7] = lw(m, loader, 0x28);
    g[AT] = slt(g[A1], g[T0]);
    sw(m, loader, 0x3C, g[V0] & 0xF);
    g[T8] = lw(m, g[T7], 0);
    g[T9] = srl(g[V0], 4);
    g[T6] = addu(sll(g[T9], 3), g[T9]);
    g[T7] = addu(g[T8], g[T6]);
    g[T9] = addu(g[T7], 9);
    sw(m, loader, 0x44, g[T9]);
    sw(m, loader, 0x38, g[V0]);
    g[A2] = lh(m, g[A3], 0);
    if g[AT] != 0 {
        g[V1] = sll(g[A1], 1);
        loop {
            adpcm_round(m, ctx);
            if ctx.gpr[AT] == 0 {
                break;
            }
        }
    }
    let g = &mut ctx.gpr;
    adpcm_on(m, g);
}

/// One round of the loop: `a1` samples of the `t0` left, those before `v1` bytes from `a2`, `fp` blocks.
unsafe fn adpcm_round(m: &mut Mem, ctx: &mut RecompContext) {
    let g = &mut ctx.gpr;
    let (sp, loader) = (g[SP], g[S7]);
    g[T6] = sll(addu(g[FP], 1), 5);
    g[V0] = lw(m, loader, 0x24);
    g[A3] = addu(g[T6], g[A2]) & (-0x20i64) as u64;
    g[T0] = subu(g[T0], g[A1]);
    g[A2] = addu(g[A2], g[V1]);
    if g[V0] != u64::MAX {
        g[T9] = addu(g[V0], u64::MAX);
        if g[V0] != 0 {
            sw(m, loader, 0x24, g[T9]);
        }
    }
    g[T8] = lw(m, loader, 0x20);
    g[T6] = lw(m, loader, 0x1C);
    (g[S0], g[S2]) = (g[T2], loader);
    g[V0] = subu(g[T8], g[T6]);
    g[AT] = sltu(g[T0], g[V0]);
    g[A1] = if g[AT] == 0 { g[V0] } else { g[T0] };
    g[S5] = sra(sll(g[A3], 16), 16);
    g[T7] = lw(m, loader, 0x3C);
    g[A0] = subu(addu(g[A1], g[T7]), 0x10);
    g[S3] = 0;
    if (g[A0] as i64) < 0 {
        g[A0] = 0;
    }
    adpcm_blocks(g, T9);
    g[S4] = lw(m, loader, 0x40) | 2;
    (g[S1], g[S6]) = (g[T1], g[A0]);
    for (off, r) in [(0x5C, T1), (0xB8, T0), (0x88, A3), (0x80, A2), (0x8C, A1)] {
        sw(m, sp, off, g[r]);
    }
    call(imports::func_8008E420, m, ctx);
    // From where they begin in it to follow the last ones.
    let g = &mut ctx.gpr;
    for (off, r) in [(0x5C, T1), (0xB8, T0), (0x88, A3), (0x80, A2), (0x8C, A1)] {
        g[r] = lw(m, sp, off);
    }
    g[T7] = lw(m, loader, 0x3C);
    g[T9] = sll(g[T7], 1);
    g[T8] = addu(g[T9], g[A3]);
    g[T6] = g[T8] & 0xFF_FFFF;
    g[T7] = g[T6] | 0x0A00_0000;
    g[V1] = sll(g[A1], 1);
    sw(m, g[V0], 0, g[T7]);
    g[T6] = g[V1] & 0xFFFF;
    g[T8] = sll(g[A2], 16);
    g[T7] = g[T8] | g[T6];
    g[AT] = slt(g[A1], g[T0]);
    sw(m, g[V0], 4, g[T7]);
    g[T2] = addu(g[V0], 8);
}

/// A pull of `t0` ADPCM samples without a loop's end in them: silence for those past the wave's.
unsafe fn adpcm_rest(m: &mut Mem, ctx: &mut RecompContext) {
    let g = &mut ctx.gpr;
    let (sp, loader) = (g[SP], g[S7]);
    g[V0] = lw(m, loader, 0x28);
    adpcm_blocks(g, T7);
    g[T9] = lw(m, loader, 0x44);
    g[T8] = lw(m, g[V0], 0);
    g[T7] = lw(m, g[V0], 4);
    g[T3] = addu(g[T9], g[T1]);
    g[T6] = subu(g[T3], g[T8]);
    g[V1] = subu(g[T6], g[T7]);
    g[A1] = sll(g[FP], 4);
    if (g[V1] as i64) < 0 {
        g[V1] = 0;
    }
    (g[V0], _) = div(g[V1], 9);
    g[A0] = sll(g[V0], 4);
    g[T4] = addu(g[A1], g[A2]);
    g[S0] = g[T2];
    if slt(g[T4], g[A0]) != 0 {
        g[A0] = g[T4];
    }
    // `a0` samples are past the end.
    g[T8] = g[A0] & 0xF;
    g[T6] = subu(g[A0], g[T8]);
    g[AT] = slt(g[T6], g[T0]);
    g[A2] = subu(g[T1], g[V1]);
    if g[AT] == 0 {
        sw(m, loader, 0x3C, 0);
        sw(m, loader, 0x44, g[T3]);
    } else {
        g[S5] = lh(m, g[A3], 0);
        g[S4] = lw(m, loader, 0x40);
        g[T5] = 1;
        for (off, r) in [(0x7C, T5), (0x50, T4), (0x5C, T1), (0xB8, T0), (0xB4, A3), (0x90, A0)] {
            sw(m, sp, off, g[r]);
        }
        (g[S2], g[S3], g[S1]) = (loader, 0, g[A2]);
        g[S6] = subu(g[A1], g[A0]);
        call(imports::func_8008E420, m, ctx);
        let g = &mut ctx.gpr;
        for (off, r) in [(0x7C, T5), (0x50, T4), (0x5C, T1), (0xB8, T0), (0xB4, A3), (0x90, A0)] {
            g[r] = lw(m, sp, off);
        }
        g[T2] = g[V0];
        adpcm_begun(m, g, [T6, T7, T8]);
        adpcm_on(m, g);
    }
    let g = &mut ctx.gpr;
    if g[A0] != 0 {
        sw(m, loader, 0x3C, 0);
        if g[T5] == 0 {
            g[V1] = 0;
        } else {
            g[V1] = sll(subu(g[T4], g[A0]), 1);
        }
        let out = lh(m, g[A3], 0);
        g[T8] = addu(out, g[V1]);
        g[T6] = g[T8] & 0xFF_FFFF;
        g[AT] = 0x0200_0000;
        g[T7] = g[T6] | 0x0200_0000;
        g[T9] = sll(g[A0], 1);
        sw(m, g[T2], 4, g[T9]);
        sw(m, g[T2], 0, g[T7]);
        g[T2] = addu(g[T2], 8);
    }
}

/// `func_8008E9F0(resampler, what, value)` (libaudio's `alResampleParam`, by shape): `what` 1: its source is
/// `value`; 4: back to the start (first time `+0x24` = 1, the part of a sample kept `+0x20`, the upsampling
/// `+0x1C` and `+0x30` = 0); 7: its pitch `+0x18` is `value`, a float; 8: no resampling (`+0x1C` = 1); 9:
/// going (`+0x30` = 1). 4, 9 and anything else go on to the source, if it has one, through its function
/// `+8` (4 and 9 with 0, all else with `value`). 0.
///
/// Frame (`sp - 0x28`): `ra` at `+0x14`, restored; the pitch at `+0x1C`. Leaves `a3` the resampler, `t6` what
/// chose (from 1 to 9 the jump table's place), and the scratch registers as the C does.
///
/// Domain: `resampler` and its source in RDRAM.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8008E9F0(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let (g, f) = (&mut ctx.gpr, &mut ctx.fpr);
    let sp = subu(g[SP], 0x28);
    g[T6] = addu(g[A1], u64::MAX);
    g[SP] = sp;
    g[AT] = sltu(g[T6], 9);
    sw(m, sp, 0x14, g[RA]);
    g[A3] = g[A0];
    let filter = g[A3];
    let what = if g[AT] != 0 { g[T6] + 1 } else { 0 };
    if what != 0 {
        g[T6] = sll(g[T6], 2);
        g[AT] = addu(li(0x800B_0000), g[T6]);
        g[T6] = subu(g[AT], 0x2110);
    }
    // Whether the source is told.
    let on = match what {
        1 => {
            sw(m, filter, 0, g[A2]);
            false
        }
        4 => {
            f[4].set_u32l(0);
            g[T7] = 1;
            sw(m, filter, 0x24, 1);
            sw(m, filter, 0x30, 0);
            sw(m, filter, 0x1C, 0);
            sw(m, filter, 0x20, 0);
            true
        }
        7 => {
            sw(m, sp, 0x1C, g[A2]);
            f[6].set_u32l(g[A2] as u32);
            sw(m, filter, 0x18, g[A2]);
            false
        }
        8 => {
            g[T0] = 1;
            sw(m, filter, 0x1C, 1);
            false
        }
        9 => {
            g[T8] = 1;
            sw(m, filter, 0x30, 1);
            true
        }
        _ => true,
    };
    if on {
        g[A0] = lw(m, filter, 0);
        if g[A0] != 0 {
            g[T9] = lw(m, g[A0], 8);
            if what == 4 || what == 9 {
                (g[A1], g[A2]) = (what, 0);
            }
            call_t9(m, ctx);
        }
    }
    let g = &mut ctx.gpr;
    g[RA] = lw(m, sp, 0x14);
    g[SP] = addu(sp, 0x28);
    g[V0] = 0;
}

/// `func_8008EADC(resampler, out, count, offset, commands)` (libaudio's `alResamplePull`, by shape; `commands`
/// on the stack): the RSP's commands for the next `count` samples at another pitch: as many of the
/// source's as that takes (`+0x18` times `count`, and what was left the last time, `+0x20`, of which the
/// part of one is left again), which it puts at `0x140` and on (through its function `+4`), resampled to
/// the halfword `[out]`, by the state `+0x14`, the first time (`+0x24`) or not. The pitch is cut to 1/32768ths, and to
/// `[0x800ADF20]` if it is more than the double `[0x800ADF18]`. Without resampling (`+0x1C`) the source's samples
/// are moved to `[out]`.
///
/// Frame (`sp - 0x50`): the source's commands at `+0x10`, `ra` at `+0x1C`, restored; `+0x46` where the source's begin;
/// `+0x28`, `+0x48`, `+0x50`, `+0x58` what is kept over the callees; `out` in its home slot. Leaves the scratch
/// registers as the C does.
///
/// Domain: `resampler`, its source, state, `out` and the commands in RDRAM; the pitch a number.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8008EADC(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    let (sp, filter) = (subu(g[SP], 0x50), g[A0]);
    g[SP] = sp;
    sw(m, sp, 0x1C, g[RA]);
    sw(m, sp, 0x54, g[A1]);
    g[T1] = lw(m, filter, 0);
    g[T6] = 0x140;
    (g[T0], g[T2]) = (filter, g[A2]);
    sh(m, sp, 0x46, 0x140);
    if g[A2] != 0 {
        g[T7] = lw(m, filter, 0x1C);
        g[T8] = lw(m, sp, 0x60);
        if g[T7] == 0 {
            resampled(m, ctx);
        } else {
            sw(m, sp, 0x10, g[T8]);
            sw(m, sp, 0x58, g[T2]);
            let (source, count) = (g[T1], g[T2]);
            g[T9] = lw(m, source, 4);
            (g[A0], g[A1], g[A2]) = (source, addu(sp, 0x46), count);
            call_t9(m, ctx);
            let g = &mut ctx.gpr;
            g[T3] = lh(m, sp, 0x46);
            g[T4] = g[T3] & 0xFF_FFFF;
            g[AT] = 0x0A00_0000;
            g[T2] = lw(m, sp, 0x58);
            sw(m, g[V0], 0, g[T4] | 0x0A00_0000);
            g[T6] = lw(m, sp, 0x54);
            g[T3] = sll(g[T2], 1);
            g[T4] = g[T3] & 0xFFFF;
            g[T8] = lh(m, g[T6], 0);
            g[A1] = addu(g[V0], 8);
            g[T9] = sll(g[T8], 16);
            g[T5] = g[T9] | g[T4];
            sw(m, g[V0], 4, g[T5]);
        }
        ctx.gpr[V0] = ctx.gpr[A1];
    } else {
        g[V0] = lw(m, sp, 0x60);
    }
    let g = &mut ctx.gpr;
    g[RA] = lw(m, sp, 0x1C);
    g[SP] = addu(sp, 0x50);
}

/// The commands of a resampler (`t0`) with a pitch: its source's (`t1`) and the resampling; their end in `a1`.
unsafe fn resampled(m: &mut Mem, ctx: &mut RecompContext) {
    let (g, f) = (&mut ctx.gpr, &mut ctx.fpr);
    let (sp, filter, count) = (g[SP], g[T0], g[T2]);
    f[2].set_u32l(lw(m, filter, 0x18) as u32);
    f[4].u64 = ld(m, li(0x800A_DF18), 0);
    f[6].set_d(f64::from(f[2].fl()));
    if f[4].d() < f[6].d() {
        f[8].set_u32l(lw(m, li(0x800A_DF20), 0) as u32);
        f[2].set_u32l(f[8].u32l());
    }
    // In 1/32768ths, a whole number of them.
    f[12].set_u32l(0x4700_0000);
    let pitch = f[2].fl() * f[12].fl();
    f[18].set_u32l(fpu::trunc_w_s(pitch));
    g[T7] = s32(f[18].u32l());
    f[16].set_u32l(count as u32);
    f[4].set_fl(fpu::cvt_s_w(f[18].u32l(), fpu::NEAREST));
    f[18].set_fl(fpu::cvt_s_w(f[16].u32l(), fpu::NEAREST));
    f[8].set_fl(f[4].fl() / f[12].fl());
    f[6].set_u32l(lw(m, filter, 0x20) as u32);
    sw(m, filter, 0x18, u64::from(f[8].u32l()));
    f[10].set_u32l(f[8].u32l());
    // The source's samples: whole ones, a part left for the next time.
    f[4].set_fl(f[10].fl() * f[18].fl());
    f[0].set_fl(f[6].fl() + f[4].fl());
    f[8].set_u32l(fpu::trunc_w_s(f[0].fl()));
    g[A2] = s32(f[8].u32l());
    f[16].set_u32l(g[A2] as u32);
    f[10].set_fl(fpu::cvt_s_w(f[16].u32l(), fpu::NEAREST));
    f[18].set_fl(f[0].fl() - f[10].fl());
    sw(m, filter, 0x20, u64::from(f[18].u32l()));
    g[T3] = lw(m, sp, 0x60);
    sw(m, sp, 0x58, count);
    sw(m, sp, 0x50, filter);
    sw(m, sp, 0x10, g[T3]);
    g[AT] = 0x4700_0000;
    g[T9] = lw(m, g[T1], 4);
    (g[A0], g[A1]) = (g[T1], addu(sp, 0x46));
    call_t9(m, ctx);
    let (g, f) = (&mut ctx.gpr, &mut ctx.fpr);
    g[T0] = lw(m, sp, 0x50);
    let from = lh(m, sp, 0x46);
    f[4].set_u32l(0x4700_0000);
    f[6].set_u32l(lw(m, g[T0], 0x18) as u32);
    g[T2] = lw(m, sp, 0x58);
    sw(m, g[V0], 0, from & 0xFFFF | 0x0800_0000);
    f[8].set_fl(f[6].fl() * f[4].fl());
    let out = lw(m, sp, 0x54);
    g[T5] = sll(g[T2], 1);
    let to = lh(m, out, 0);
    g[T6] = g[T5] & 0xFFFF;
    let second = addu(g[V0], 8);
    f[16].set_u32l(fpu::trunc_w_s(f[8].fl()));
    sw(m, g[V0], 4, sll(to, 16) | g[T6]);
    sw(m, sp, 0x28, second);
    g[T3] = lw(m, g[T0], 0x24);
    g[V1] = s32(f[16].u32l());
    g[T9] = g[T3] & 0xFF;
    g[T5] = sll(g[T9], 16);
    g[T4] = g[T5] | 0x0500_0000;
    g[T7] = g[T4] | g[V1] & 0xFFFF;
    sw(m, g[V0], 8, g[T7]);
    g[A1] = addu(g[V0], 0x10);
    sw(m, sp, 0x48, g[A1]);
    let state = lw(m, g[T0], 0x14);
    call_with(m, ctx, imports::func_80088360, &[state]);
    let g = &mut ctx.gpr;
    g[T8] = lw(m, sp, 0x28);
    g[T0] = lw(m, sp, 0x50);
    g[A1] = lw(m, sp, 0x48);
    sw(m, g[T8], 4, g[V0]);
    sw(m, g[T0], 0x24, 0);
}

/// `func_8008ECF0(x, n)` (libaudio's `ldexp`, by shape): `f0` = the double `x` (`f12`) by `1 << n`
/// (`n` in `a2`).
///
/// QUIRK: the shift is of a 32-bit whole, by `n`'s low 5 bits: `n` = 31 gives -2^31 times `x`, 32 `x`
/// itself, and a negative `n` doesn't divide.
///
/// Leaves `t6` = 1 and, with `n` not 0, `t7` the factor, in `f4` a word and in `f6` a double, `f12`
/// the result. Frameless.
///
/// Domain: `x` not NaN (the C stops).
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8008ECF0(rdram: *mut u8, ctx: *mut RecompContext) {
    let (_mem, ctx) = enter(rdram, ctx);
    let (g, f) = (&mut ctx.gpr, &mut ctx.fpr);
    g[T6] = 1;
    if g[A2] != 0 {
        g[T7] = sllv(1, g[A2]);
        f[4].set_u32l(g[T7] as u32);
        f[6].set_d(f64::from(g[T7] as i32));
        f[12].set_d(f[12].d() * f[6].d());
    }
    f[0].u64 = f[12].u64;
}

/// `func_8008ED18(x, exponent)` (libaudio's `frexp`, by shape): the double `x` (`f12`) as a fraction
/// from 0.5 to below 1, or 0, in `f0`, and a power of 2, the word at `exponent` (`a2`).
///
/// Leaves the scratch registers as the C does. Frameless.
///
/// Domain: `x` finite (halving infinity doesn't end; at NaN the C stops); `exponent` in RDRAM.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8008ED18(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let (g, f) = (&mut ctx.gpr, &mut ctx.fpr);
    let x = f[12].d();
    f[2].set_d(0.0);
    sw(m, g[A2], 0, 0);
    if x == 0.0 {
        g[AT] = li(0x3FF0_0000);
        f[0].u64 = f[12].u64;
        return;
    }
    let mut size = if x > 0.0 { x } else { -x };
    f[14].set_d(1.0);
    while size >= 1.0 {
        size *= 0.5;
        g[T6] = lw(m, g[A2], 0);
        g[T7] = addu(g[T6], 1);
        sw(m, g[A2], 0, g[T7]);
    }
    f[16].set_d(0.5);
    g[AT] = li(0x3FE0_0000);
    while size < 0.5 {
        size += size;
        g[T8] = lw(m, g[A2], 0);
        g[T9] = addu(g[T8], u64::MAX);
        sw(m, g[A2], 0, g[T9]);
    }
    let fraction = if x > 0.0 { size } else { -size };
    f[2].set_d(fraction);
    f[0].set_d(fraction);
}

/// `func_8008EE04(mixer, what, value)` (libaudio's `alEnvmixerParam`, by shape): `what` 1: its source is
/// `value`; 3: the change `value` goes to the end of its list (`+0x3C`, the last `+0x40`); 4: back to the
/// start (`+0x38` = 1, stopped, `+0x48` = 0, no volume, `+0x1A` = 1); 9: going (`+0x48` = 1). 4, 9 and anything else
/// go on to the source with `value`, if it has one, through its function `+8`. 0.
///
/// Frame (`sp - 0x18`): `ra` at `+0x14`, restored. Leaves `a3` the mixer, `at` the last kind compared, and
/// the source's registers.
///
/// Domain: `mixer`, its source and changes in RDRAM.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8008EE04(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    let sp = subu(g[SP], 0x18);
    g[SP] = sp;
    g[V0] = 1;
    sw(m, sp, 0x14, g[RA]);
    let filter = g[A0];
    g[A3] = filter;
    let what = g[A1];
    if what == 1 {
        sw(m, filter, 0, g[A2]);
    } else if what == 3 {
        g[AT] = 4;
        g[V0] = lw(m, filter, 0x40);
        if g[V0] == 0 {
            sw(m, filter, 0x3C, g[A2]);
        } else {
            sw(m, g[V0], 0, g[A2]);
        }
        sw(m, filter, 0x40, g[A2]);
    } else {
        g[AT] = 9;
        g[A0] = lw(m, filter, 0);
        if what == 4 {
            sw(m, filter, 0x38, 1);
            sw(m, filter, 0x48, 0);
            sh(m, filter, 0x1A, 1);
        } else if what == 9 {
            sw(m, filter, 0x48, 1);
        }
        if g[A0] != 0 {
            g[T9] = lw(m, g[A0], 8);
            call_t9(m, ctx);
        }
    }
    let g = &mut ctx.gpr;
    g[RA] = lw(m, sp, 0x14);
    g[SP] = addu(sp, 0x18);
    g[V0] = 0;
}

/// `func_8008EEE4(count, to, from)` (libaudio's `_getRate`, by shape: what a volume is multiplied by
/// every 8 samples to go from one to another): `to` and `from` the doubles in `f14`, `f16`, at least 1 and
/// above 0; the rate, `(to / from) ^ (8 / count)` (`count` in samples), its whole in `v0` and its part, by
/// the double `[0x800ADF38]`, a halfword at `s1`. It is `1 + log2(to / from) * [0x800ADF30] / 2^30` (the
/// logarithm's fraction by a table of 8 at `0x800A7E80`) to the power `2^30 / count`, to the 8th.
/// With `count` 0: 0x7FFF and 0xFFFF if `to` isn't less, else 0.
///
/// Frame (`sp - 0xE8`): `ra` at `+0x14`, restored; the table at `+0x68`, the exponent at `+0xB0`. One of
/// libaudio's static functions: it leaves `s0`, `s2`, `f20` and `f22` changed, and the scratch
/// registers as the C does.
///
/// Domain: `to` and `from` finite; the results within a word; `s1` in RDRAM.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8008EEE4(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let (g, f) = (&mut ctx.gpr, &mut ctx.fpr);
    g[SP] = addu(g[SP], (-0xE8i64) as u64);
    let sp = g[SP];
    sw(m, sp, 0x14, g[RA]);
    if g[A0] == 0 {
        (g[T6], g[V0]) = (0xFFFF, 0);
        if f[16].d() <= f[14].d() {
            sh(m, g[S1], 0, 0xFFFF);
            g[V0] = 0x7FFF;
        } else {
            sh(m, g[S1], 0, 0);
        }
    } else {
        f[22].set_d(1.0);
        if f[14].d() < 1.0 {
            f[14].set_d(1.0);
        }
        if f[16].d() <= 0.0 {
            f[16].set_d(1.0);
        }
        let (table, own) = (li(0x800A_7E80), addu(sp, 0x68));
        for off in (0..0x40).step_by(4) {
            let w = lw(m, table, off);
            sw(m, own, off, w);
        }
        (g[S2], g[T9]) = (own, addu(table, 0x3C));
        (g[T7], g[T6], g[T8]) = (addu(table, 0x3C), addu(own, 0x3C), li(0x4000_0000));
        g[A2] = addu(sp, 0xB0);
        f[8].set_u32l(g[A0] as u32);
        f[10].set_d(f64::from(g[A0] as i32));
        f[20].set_d(1_073_741_824.0);
        f[4].set_d(1.0 / f[10].d());
        f[12].set_d(f[14].d() / f[16].d());
        f[2].set_d(f[4].d() * f[20].d());
        f[6].set_u32l(fpu::trunc_w_d(f[2].d()));
        g[S0] = s32(f[6].u32l());
        call(imports::func_8008ED18, m, ctx);
        rate_powers(m, ctx);
    }
    let g = &mut ctx.gpr;
    g[RA] = lw(m, sp, 0x14);
    g[SP] = addu(sp, 0xE8);
}

/// The rate from the fraction `f0` and the exponent of the ratio ([`func_8008EEE4`]).
fn rate_powers(m: &mut Mem, ctx: &mut RecompContext) {
    let (g, f) = (&mut ctx.gpr, &mut ctx.fpr);
    let sp = g[SP];
    g[T6] = lw(m, sp, 0xB0);
    f[10].set_d(16.0);
    f[2].set_d(f[0].d() * f[10].d());
    f[10].set_d(f64::from(g[T6] as i32));
    f[8].u64 = ld(m, li(0x800A_DF30), 0);
    g[T8] = s32(fpu::trunc_w_d(f[2].d()));
    g[T9] = sll(g[T8], 3);
    g[T7] = addu(g[S2], g[T9]);
    f[6].u64 = ld(m, g[T7], -0x40);
    f[4].set_d(f[6].d() + f[10].d());
    f[2].set_d(1.0);
    f[6].set_d(1.0);
    f[12].set_d(f[4].d() * f[8].d());
    f[14].set_d(f[6].d() * f[20].d());
    f[12].set_d(f[12].d() / f[14].d());
    f[0].set_d(f[22].d() + f[12].d());
    while g[S0] != 0 {
        g[T8] = g[S0] & 1;
        g[T9] = sra(g[S0], 1);
        if g[T8] != 0 {
            f[2].set_d(f[2].d() * f[0].d());
        }
        f[0].set_d(f[0].d() * f[0].d());
        g[S0] = g[T9];
    }
    f[0].set_d(f[2].d() * f[2].d());
    f[12].set_d(f[0].d() * f[0].d());
    f[2].set_d(f[12].d() * f[12].d());
    f[10].set_u32l(fpu::trunc_w_d(f[2].d()));
    g[AT] = li(0x800B_0000);
    g[V1] = s32(f[10].u32l());
    g[T6] = sll(g[V1], 16);
    g[V0] = sra(g[T6], 16);
    f[8].set_fl(fpu::cvt_s_w(g[V0] as u32, fpu::NEAREST));
    f[4].u64 = ld(m, li(0x800A_DF38), 0);
    f[6].set_d(f64::from(f[8].fl()));
    f[10].set_d(f[2].d() - f[6].d());
    f[8].set_d(f[10].d() * f[4].d());
    f[6].set_u32l(fpu::trunc_w_d(f[8].d()));
    g[T7] = s32(f[6].u32l());
    sh(m, g[S1], 0, g[T7]);
}

/// `func_8008F0B4` (libaudio's `_pullSubFrame`, by shape; compiled with IDO's interprocedural register allocation,
/// its arguments in callee-saved registers but the offset `a3` and the commands `t0`): the RSP's commands of the
/// mixer `s3` for the next `s5` samples: its source's (its function `+4`), which it has put to the halfword `[s6]`;
/// where they are, and where the dry (`0x440`, `0x580`) and wet (`0x6C0`, `0x800`) buffers of both sides
/// are, the halfword `[s0]` bytes on; and their mixing, by the state `+0x14`. If a volume is new (`+0x38`, once) before that
/// how each side goes from its volume (`+0x1C`, `+0x1E`) to the one the pan (`+0x18`) and the volume `+0x1A`
/// make it (`+0x28`, `+0x2E`), by the table at `0x800A7D80`, within `+0x34` samples (rates `+0x24`, `+0x2A`,
/// [`func_8008EEE4`]), and how much is dry and wet (`+0x20`, `+0x22`). `[s6]` goes on by the samples, and
/// `+0x30` too. Nothing if it stands (`+0x48` not 1) or `s5` is 0. The end of the commands in `v0`.
///
/// Frame (`sp - 0x20`): the commands for the source at `+0x10`, `ra` at `+0x1C`, restored. Leaves `s0`, `s1`, `s4`,
/// `s7` changed (the last command, the last volume's rate, the commands' end, the samples' bytes), the scratch
/// registers as the C does.
///
/// Domain: the mixer, its source and state, the halfwords and the commands in RDRAM; [`func_8008EEE4`]'s.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8008F0B4(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    let (sp, mixer) = (subu(g[SP], 0x20), g[S3]);
    g[SP] = sp;
    sw(m, sp, 0x1C, g[RA]);
    g[T6] = lw(m, mixer, 0x48);
    g[AT] = 1;
    g[A0] = lw(m, mixer, 0);
    if g[T6] == 1 && g[S5] != 0 {
        sw(m, sp, 0x10, g[T0]);
        g[T9] = lw(m, g[A0], 4);
        (g[A1], g[A2]) = (g[S6], g[S5]);
        call_t9(m, ctx);
        // Where all are.
        let g = &mut ctx.gpr;
        let from = lh(m, g[S6], 0);
        g[S7] = sll(g[S5], 1);
        sw(m, g[V0], 0, from & 0xFFFF | 0x0800_0000);
        g[S4] = addu(g[V0], 0x10);
        let at = lh(m, g[S0], 0);
        let first = sll(addu(at, 0x440), 16);
        sw(m, g[V0], 4, first | g[S7] & 0xFFFF);
        let at = lh(m, g[S0], 0);
        g[T7] = addu(at, 0x580) & 0xFFFF | 0x0808_0000;
        sw(m, g[V0], 8, g[T7]);
        g[V1] = lh(m, g[S0], 0);
        g[S0] = g[S4];
        g[T6] = addu(g[V1], 0x800) & 0xFFFF;
        g[T8] = sll(addu(g[V1], 0x6C0), 16);
        g[T9] = g[T6] | g[T8];
        sw(m, g[V0], 0xC, g[T9]);
        g[T7] = lw(m, mixer, 0x38);
        let kind = if g[T7] == 0 {
            g[T7] = 0x0308_0000;
            g[T7]
        } else {
            mixer_volumes(m, ctx);
            let g = &mut ctx.gpr;
            g[S0] = g[S4];
            g[T6] = 0x0309_0000;
            g[T6]
        };
        let g = &mut ctx.gpr;
        sw(m, g[S0], 0, kind);
        g[S4] = addu(g[S4], 8);
        let state = lw(m, mixer, 0x14);
        call_with(m, ctx, imports::func_80088360, &[state]);
        let g = &mut ctx.gpr;
        sw(m, g[S0], 4, g[V0]);
        g[T8] = lh(m, g[S6], 0);
        g[V0] = g[S4];
        g[T9] = addu(g[T8], g[S7]);
        sh(m, g[S6], 0, g[T9]);
        g[T6] = lw(m, mixer, 0x30);
        g[T7] = addu(g[T6], g[S5]);
        sw(m, mixer, 0x30, g[T7]);
    } else {
        g[V0] = g[T0];
    }
    let g = &mut ctx.gpr;
    g[RA] = lw(m, sp, 0x1C);
    g[SP] = addu(sp, 0x20);
}

/// The mixer `s3`'s new volumes, for both sides, and the commands at `s4` that set them.
unsafe fn mixer_volumes(m: &mut Mem, ctx: &mut RecompContext) {
    let (g, f) = (&mut ctx.gpr, &mut ctx.fpr);
    let mixer = g[S3];
    sw(m, mixer, 0x38, 0);
    // The left one by the pan, the right one by the rest of it.
    g[T6] = lh(m, mixer, 0x18);
    g[T7] = lh(m, mixer, 0x1A);
    g[T8] = sll(g[T6], 1);
    g[T9] = lh(m, addu(li(0x800A_7D80), g[T8]), 0);
    g[A0] = lw(m, mixer, 0x34);
    g[S1] = addu(mixer, 0x24);
    g[T6] = multu(g[T9], g[T7]).0;
    g[T9] = lh(m, mixer, 0x1C);
    f[4].set_u32l(g[T9] as u32);
    f[16].set_d(f64::from(f[4].u32l() as i32));
    g[T8] = sra(g[T6], 15);
    sh(m, mixer, 0x28, g[T8]);
    g[T7] = lh(m, mixer, 0x28);
    f[6].set_u32l(g[T7] as u32);
    f[14].set_d(f64::from(f[6].u32l() as i32));
    call(imports::func_8008EEE4, m, ctx);
    let (g, f) = (&mut ctx.gpr, &mut ctx.fpr);
    sh(m, mixer, 0x26, g[V0]);
    g[T6] = lh(m, mixer, 0x18);
    g[T8] = sll(g[T6], 1);
    g[T9] = subu(0, g[T8]);
    g[T7] = lh(m, addu(li(0x800A_7E7E), g[T9]), 0);
    g[T6] = lh(m, mixer, 0x1A);
    g[A0] = lw(m, mixer, 0x34);
    g[S1] = addu(mixer, 0x2A);
    g[T8] = multu(g[T7], g[T6]).0;
    g[T7] = lh(m, mixer, 0x1E);
    f[8].set_u32l(g[T7] as u32);
    f[16].set_d(f64::from(f[8].u32l() as i32));
    g[T9] = sra(g[T8], 15);
    sh(m, mixer, 0x2E, g[T9]);
    g[T6] = lh(m, mixer, 0x2E);
    f[10].set_u32l(g[T6] as u32);
    f[14].set_d(f64::from(f[10].u32l() as i32));
    call(imports::func_8008EEE4, m, ctx);
    let g = &mut ctx.gpr;
    sh(m, mixer, 0x2C, g[V0]);
    let at = g[S4];
    let half = |m: &mut Mem, off: i32| lh(m, mixer, off) & 0xFFFF;
    // The volumes there are, those to come to with their rates, and dry and wet.
    let left = half(m, 0x1C) | 0x0906_0000;
    sw(m, at, 0, left);
    sw(m, at, 4, 0);
    let right = half(m, 0x1E) | 0x0904_0000;
    sw(m, at, 8, right);
    sw(m, at, 0xC, 0);
    (g[V1], g[A1], g[A2]) = (at, addu(at, 0x10), addu(at, 0x18));
    for (to, target, whole, part, command) in [(g[A1], 0x28, 0x26, 0x24, 0x0902_0000), (g[A2], 0x2E, 0x2C, 0x2A, 0x0900_0000)] {
        let target = half(m, target) | command;
        sw(m, to, 0, target);
        g[T8] = lh(m, mixer, whole);
        let part = lhu(m, mixer, part);
        g[T8] = sll(g[T8], 16) | part;
        sw(m, to, 4, g[T8]);
    }
    g[V0] = addu(at, 0x20);
    let dry = half(m, 0x20) | 0x0908_0000;
    sw(m, g[V0], 0, dry);
    g[T8] = lh(m, mixer, 0x22);
    g[T9] = g[T8] & 0xFFFF;
    sw(m, g[V0], 4, g[T9]);
    g[S4] = addu(at, 0x28);
}

/// `func_8008F34C(samples, whole, part)` (libaudio's `_getVol`, by shape): the volume `f12` after
/// `samples` samples: by the rate `whole` + `part` / 65536 (a signed and an unsigned halfword) to the
/// power `samples / 8`, in `f0`; the power by squaring, at most 32 times.
///
/// Leaves `whole` and `part` in their home slots `+8`, `+0xC`, `a1` and `a2` cut to 16 bits, `a0` what is
/// left of the power, `v0` the squares, and the other scratch registers as the C does. Frameless.
///
/// Domain: `f12` not NaN and the power no product of 0 and infinity (the C stops).
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8008F34C(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let (g, f) = (&mut ctx.gpr, &mut ctx.fpr);
    sw(m, g[SP], 8, g[A1]);
    sw(m, g[SP], 0xC, g[A2]);
    g[T6] = sll(g[A1], 16);
    g[A1] = sra(g[T6], 16);
    g[T8] = g[A2] & 0xFFFF;
    g[A2] = g[T8];
    g[T9] = sra(g[A0], 3);
    g[A0] = g[T9];
    if g[A0] == 0 {
        f[0].set_u32l(f[12].u32l());
        return;
    }
    (g[AT], g[V0], g[V1]) = (li(0x3F80_0000), 0, 0x20);
    f[6].set_fl(fpu::cvt_s_w(g[T6] as u32, fpu::NEAREST));
    f[10].set_fl(fpu::cvt_s_w(g[A2] as u32, fpu::NEAREST));
    f[8].set_fl(f[6].fl() + f[10].fl());
    f[4].set_fl(65536.0);
    f[0].set_fl(f[8].fl() / f[4].fl());
    f[2].set_fl(1.0);
    while g[V0] != 0x20 {
        g[T7] = g[A0] & 1;
        if g[T7] != 0 {
            f[2].set_fl(f[2].fl() * f[0].fl());
        }
        g[T8] = sra(g[A0], 1);
        g[A0] = g[T8];
        if g[A0] == 0 {
            break;
        }
        g[V0] += 1;
        f[0].set_fl(f[0].fl() * f[0].fl());
    }
    f[0].set_fl(f[12].fl() * f[2].fl());
}

/// `func_8008F3FC(mixer, out, count, offset, commands)` (libaudio's `alEnvmixerPull`, by shape; `commands` on
/// the stack): the RSP's commands of a voice for the next `count` samples ([`func_8008F0B4`]), in pieces by the
/// changes of its list (`+0x3C`) whose time (`+4`) comes by then: the samples up to each, then what it does by its kind
/// (halfword `+8`):
/// - 0: the real voice (`+0xC`) has no offset any more and is given back ([`func_80088450`]);
/// - 0xB, 0xC, 0x10: a volume (`+0xC`, squared, in `+0x10` samples), a pan or how much is wet: first the
///   volumes there are now, those come to ([`func_8008F34C`] by the rates) or, at the end, by the pan, 1 at least;
/// - 0xD: a start with all (wave `+0x18`, volume, pan, wet, pitch, in `+0x14` samples; at once if 0), 0xE: with a wave
///   alone, both without the source's resampling if so said (`+0xA`): 8, 5 with the wave and 9 to the mixer
///   itself, through its function `+8`; the first gives the pitch to the source (7);
/// - 0xF: a stop (4);
/// - anything else goes to the mixer's function: the kind and `+0xC`.
///
/// Each change is free then ([`func_800884E8`]). At the end the time `+0x30` stops at the volume's (`+0x34`).
///
/// QUIRK: the pieces of 0, 0xD and 0xE make no commands: the samples up to them are skipped.
///
/// Frame (`sp - 0xA8`): `f20`, `f22` (64-bit) at `+0x20`, `+0x28`, `s0`..`s7`, `fp`, `ra` at `+0x30`..`+0x54`, restored; the
/// piece's length `+0x60`, the pitch `+0x74`, where the source's samples are and the bytes made at the halfwords
/// `+0x9E`, `+0x8E`, the time come to `+0x94`, the mixer `+0xA0`, the commands `+0xA4`; the arguments in
/// their home slots, `count` counted down. Leaves the last callee's registers.
///
/// Domain: the mixer, its source, state and changes, and the commands in RDRAM; pans within 0..127; the callees'.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8008F3FC(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    const KEPT: [(i32, usize); 10] = [(0x54, RA), (0x50, FP), (0x4C, S7), (0x48, S6), (0x44, S5), (0x40, S4), (0x3C, S3), (0x38, S2), (0x34, S1), (0x30, S0)];
    let g = &mut ctx.gpr;
    let (sp, mixer) = (subu(g[SP], 0xA8), g[A0]);
    g[SP] = sp;
    g[T6] = lw(m, sp, 0xB8);
    for (off, r) in KEPT {
        sw(m, sp, off, g[r]);
    }
    sd(m, sp, 0x28, ctx.fpr[22].u64);
    sd(m, sp, 0x20, ctx.fpr[20].u64);
    for (off, r) in [(0xAC, A1), (0xB0, A2), (0xB4, A3), (0xA0, A0), (0x94, A3), (0xA4, T6)] {
        sw(m, sp, off, g[r]);
    }
    sh(m, sp, 0x8E, 0);
    sh(m, sp, 0x9E, 0);
    g[T8] = lw(m, mixer, 0x3C);
    (g[FP], g[S1]) = (mixer, 1);
    let mut more = g[T8] != 0;
    while more {
        let g = &mut ctx.gpr;
        g[V1] = lw(m, mixer, 0x3C);
        g[V0] = lw(m, sp, 0x94);
        g[T8] = lw(m, sp, 0xB0);
        g[T9] = lw(m, g[V1], 4);
        g[T7] = subu(g[T9], g[V0]);
        g[AT] = slt(g[T8], g[T7]);
        sw(m, sp, 0x60, g[T7]);
        sw(m, sp, 0x94, g[T9]);
        if g[AT] != 0 {
            break;
        }
        change_made(m, ctx);
        // That many samples less, and the change is free.
        let g = &mut ctx.gpr;
        g[T8] = lw(m, sp, 0x60);
        g[T6] = lh(m, sp, 0x8E);
        g[T7] = sll(g[T8], 1);
        g[T9] = addu(g[T6], g[T7]);
        g[T6] = lw(m, sp, 0xB0);
        sh(m, sp, 0x8E, g[T9]);
        g[T7] = subu(g[T6], g[T8]);
        sw(m, sp, 0xB0, g[T7]);
        g[A0] = lw(m, mixer, 0x3C);
        g[T9] = lw(m, g[A0], 0);
        sw(m, mixer, 0x3C, g[T9]);
        if g[T9] == 0 {
            sw(m, mixer, 0x40, 0);
        }
        call(imports::func_800884E8, m, ctx);
        let g = &mut ctx.gpr;
        g[T8] = lw(m, sp, 0xA0);
        g[T7] = lw(m, g[T8], 0x3C);
        more = g[T7] != 0;
    }
    piece_mixed(m, ctx, 0xB0);
    let (g, f) = (&mut ctx.gpr, &mut ctx.fpr);
    g[T9] = lw(m, mixer, 0x30);
    g[A0] = lw(m, mixer, 0x34);
    g[AT] = slt(g[A0], g[T9]);
    if g[AT] != 0 {
        sw(m, mixer, 0x30, g[A0]);
    }
    g[V0] = lw(m, sp, 0xA4);
    f[20].u64 = ld(m, sp, 0x20);
    f[22].u64 = ld(m, sp, 0x28);
    for (off, r) in KEPT {
        g[r] = lw(m, sp, off);
    }
    g[SP] = addu(sp, 0xA8);
}

/// The mixer `fp`'s next `[sp + count]` samples ([`func_8008F0B4`]).
unsafe fn piece_mixed(m: &mut Mem, ctx: &mut RecompContext, count: i32) {
    let g = &mut ctx.gpr;
    let sp = g[SP];
    (g[S3], g[S6], g[S0]) = (g[FP], addu(sp, 0x9E), addu(sp, 0x8E));
    g[S5] = lw(m, sp, count);
    g[A3] = lw(m, sp, 0xB4);
    g[T0] = lw(m, sp, 0xA4);
    call(imports::func_8008F0B4, m, ctx);
    sw(m, sp, 0xA4, ctx.gpr[V0]);
}

/// The mixer `fp`'s own function `+8` (`t9`, read before): `what` with `value`.
unsafe fn mixer_told(m: &mut Mem, ctx: &mut RecompContext, what: u64, value: u64) {
    let mixer = ctx.gpr[FP];
    ctx.gpr[T9] = lw(m, mixer, 8);
    (ctx.gpr[A0], ctx.gpr[A1], ctx.gpr[A2]) = (mixer, what, value);
    call_t9(m, ctx);
}

/// What the change `v1` of the mixer `fp` does ([`func_8008F3FC`]).
unsafe fn change_made(m: &mut Mem, ctx: &mut RecompContext) {
    let g = &mut ctx.gpr;
    let (mixer, change) = (g[FP], g[V1]);
    let kind = lhu(m, change, 8);
    g[AT] = sltu(kind, 0x11);
    g[T9] = sll(kind, 2);
    if g[AT] != 0 {
        g[AT] = addu(li(0x800B_0000), g[T9]);
        g[T9] = subu(g[AT], 0x20C0);
    }
    match kind {
        0 => {
            g[T7] = lw(m, change, 0xC);
            g[A0] = lw(m, li(0x800A_6990), 0);
            sw(m, g[T7], 0xD8, 0);
            g[A1] = lw(m, change, 0xC);
            call(imports::func_80088450, m, ctx);
        }
        0xB | 0xC | 0x10 => change_of_volumes(m, ctx),
        0xD => change_starts(m, ctx),
        0xE => {
            g[T8] = lh(m, change, 0xA);
            g[S0] = change;
            if g[T8] != 0 {
                mixer_told(m, ctx, 8, 0);
            }
            let wave = lw(m, ctx.gpr[S0], 0xC);
            mixer_told(m, ctx, 5, wave);
            mixer_told(m, ctx, 9, 0);
        }
        0xF => {
            piece_mixed(m, ctx, 0x60);
            ctx.gpr[S1] = 1;
            mixer_told(m, ctx, 4, 0);
        }
        _ => {
            piece_mixed(m, ctx, 0x60);
            let g = &mut ctx.gpr;
            g[V1] = lw(m, mixer, 0x3C);
            g[S1] = 1;
            let (kind, value) = (lh(m, g[V1], 8), lw(m, g[V1], 0xC));
            mixer_told(m, ctx, kind, value);
        }
    }
}

/// The change `v1` that starts the mixer `fp` with all: wave, volume, pan, wet, pitch.
unsafe fn change_starts(m: &mut Mem, ctx: &mut RecompContext) {
    let g = &mut ctx.gpr;
    let (mixer, change) = (g[FP], g[V1]);
    g[T6] = lh(m, change, 0xA);
    g[S0] = change;
    if g[T6] != 0 {
        mixer_told(m, ctx, 8, 0);
    }
    let wave = lw(m, change, 0x18);
    mixer_told(m, ctx, 5, wave);
    mixer_told(m, ctx, 9, 0);
    let (g, f) = (&mut ctx.gpr, &mut ctx.fpr);
    sw(m, mixer, 0x38, g[S1]);
    sw(m, mixer, 0x30, 0);
    g[T8] = lw(m, change, 0x14);
    sw(m, mixer, 0x34, g[T8]);
    g[V1] = lh(m, change, 0x10);
    g[A0] = multu(g[V1], g[V1]).0;
    sh(m, mixer, 0x1A, sra(g[A0], 15));
    let pan = lbu(m, change, 0x12);
    sh(m, mixer, 0x18, pan);
    // Dry and wet.
    g[T9] = lbu(m, change, 0x13);
    g[T8] = sll(g[T9], 1);
    let dry = lh(m, addu(li(0x800A_7D80), g[T8]), 0);
    sh(m, mixer, 0x20, dry);
    g[T9] = sll(lbu(m, change, 0x13), 1);
    g[T8] = subu(0, g[T9]);
    g[T7] = lh(m, addu(li(0x800A_7E7E), g[T8]), 0);
    sh(m, mixer, 0x22, g[T7]);
    g[T6] = lw(m, change, 0x14);
    if g[T6] == 0 {
        // At once.
        g[V0] = lh(m, mixer, 0x18);
        g[V1] = lh(m, mixer, 0x1A);
        let [left, right] = [addu(li(0x800A_7D80), sll(g[V0], 1)), subu(li(0x800A_7E7E), sll(g[V0], 1))];
        let volume = lh(m, left, 0);
        g[T6] = sra(multu(volume, g[V1]).0, 15);
        sh(m, mixer, 0x1C, g[T6]);
        g[T8] = lh(m, right, 0);
        g[T7] = multu(g[T8], g[V1]).0;
        g[T6] = sra(g[T7], 15);
        sh(m, mixer, 0x1E, g[T6]);
    } else {
        sh(m, mixer, 0x1C, g[S1]);
        sh(m, mixer, 0x1E, g[S1]);
    }
    g[T9] = lw(m, mixer, 0);
    if g[T9] != 0 {
        f[4].set_u32l(lw(m, change, 0xC) as u32);
        sw(m, g[SP], 0x74, u64::from(f[4].u32l()));
        g[A1] = 7;
        g[A0] = lw(m, mixer, 0);
        g[A2] = lw(m, g[SP], 0x74);
        g[T9] = lw(m, g[A0], 8);
        call_t9(m, ctx);
    }
}

/// The change `[fp + 0x3C]` of a mixer's volume, pan or wet part, after the samples up to it.
unsafe fn change_of_volumes(m: &mut Mem, ctx: &mut RecompContext) {
    let mixer = ctx.gpr[FP];
    piece_mixed(m, ctx, 0x60);
    let g = &mut ctx.gpr;
    g[A0] = lw(m, mixer, 0x34);
    g[A3] = lw(m, mixer, 0x30);
    g[S1] = 1;
    g[AT] = slt(g[A3], g[A0]);
    if g[AT] != 0 {
        // On the way: by the rates.
        g[T6] = lh(m, mixer, 0x1C);
        let done = g[A3];
        volume_now(m, ctx, done, T6, 6, 0x26);
        let (g, f) = (&mut ctx.gpr, &mut ctx.fpr);
        f[8].set_u32l(fpu::trunc_w_s(f[0].fl()));
        g[T7] = lh(m, mixer, 0x1E);
        let done = lw(m, mixer, 0x30);
        g[T8] = s32(f[8].u32l());
        sh(m, mixer, 0x1C, g[T8]);
        volume_now(m, ctx, done, T7, 10, 0x2C);
        let (g, f) = (&mut ctx.gpr, &mut ctx.fpr);
        f[4].set_u32l(fpu::trunc_w_s(f[0].fl()));
        g[T9] = s32(f[4].u32l());
        sh(m, mixer, 0x1E, g[T9]);
    } else {
        // There.
        g[V0] = lh(m, mixer, 0x18);
        g[V1] = lh(m, mixer, 0x1A);
        let [left, right] = [addu(li(0x800A_7D80), sll(g[V0], 1)), subu(li(0x800A_7E7E), sll(g[V0], 1))];
        let part = lh(m, left, 0);
        let volume = sra(multu(part, g[V1]).0, 15);
        sh(m, mixer, 0x28, volume);
        let part = lh(m, right, 0);
        g[T8] = lh(m, mixer, 0x28);
        sw(m, mixer, 0x30, g[A0]);
        sh(m, mixer, 0x1C, g[T8]);
        g[T6] = multu(part, g[V1]).0;
        g[T9] = sra(g[T6], 15);
        sh(m, mixer, 0x2E, g[T9]);
        g[T7] = lh(m, mixer, 0x2E);
        sh(m, mixer, 0x1E, g[T7]);
    }
    let g = &mut ctx.gpr;
    for off in [0x1C, 0x1E] {
        if lh(m, mixer, off) == 0 {
            sh(m, mixer, off, g[S1]);
        }
    }
    // What is new.
    g[V1] = lw(m, mixer, 0x3C);
    let change = g[V1];
    let mut kind = lh(m, change, 8);
    if kind == 0xC {
        let pan = lw(m, change, 0xC);
        sh(m, mixer, 0x18, pan);
        kind = lh(m, change, 8);
    }
    if kind == 0xB {
        sw(m, mixer, 0x30, 0);
        g[V0] = lw(m, change, 0xC);
        g[V0] = multu(g[V0], g[V0]).0;
        sh(m, mixer, 0x1A, sra(g[V0], 15));
        let samples = lw(m, change, 0x10);
        sw(m, mixer, 0x34, samples);
        kind = lh(m, change, 8);
    }
    if kind == 0x10 {
        let wet = sll(lw(m, change, 0xC), 1);
        let part = lh(m, addu(li(0x800A_7D80), wet), 0);
        sh(m, mixer, 0x20, part);
        let wet = sll(lw(m, change, 0xC), 1);
        let part = lh(m, subu(li(0x800A_7E7E), wet), 0);
        sh(m, mixer, 0x22, part);
    }
    sw(m, mixer, 0x38, g[S1]);
}

/// `f0` = the volume in `r` (a float by way of `f[by]`) after `done` samples by the rate whose
/// whole part is at `rate`, the rest a halfword before.
unsafe fn volume_now(m: &mut Mem, ctx: &mut RecompContext, done: u64, r: usize, by: usize, rate: i32) {
    let (g, f) = (&mut ctx.gpr, &mut ctx.fpr);
    let mixer = g[FP];
    f[by].set_u32l(g[r] as u32);
    let whole = lh(m, mixer, rate);
    let part = lhu(m, mixer, rate - 2);
    let volume = fpu::cvt_s_w(f[by].u32l(), fpu::NEAREST);
    f[12].set_fl(volume);
    call_with(m, ctx, imports::func_8008F34C, &[done, whole, part]);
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

/// `func_8008F980(bus, out, count, offset, commands)` (libaudio's `alAuxBusPull`, by shape): the RSP's
/// commands that clear its two buffers of `count` samples at `0x6C0` and `0x800`, the effects', and those of each of the bus's
/// sources, which mix themselves in ([`func_8008DD80`]'s way). The end of the commands.
///
/// Frame (`sp - 0x40`): the commands for a source at `+0x10`; `s0`..`s6`, `ra` at `+0x20`..`+0x3C`, restored. Leaves `t0`
/// `commands`, `t8` how many sources there are, or the last source's registers with `t1` how many.
///
/// Domain: [`func_8008DD80`]'s.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8008F980(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    const KEPT: [(i32, usize); 8] = [(0x3C, RA), (0x38, S6), (0x34, S5), (0x30, S4), (0x2C, S3), (0x28, S2), (0x24, S1), (0x20, S0)];
    let g = &mut ctx.gpr;
    let sp = subu(g[SP], 0x40);
    g[SP] = sp;
    g[T0] = lw(m, sp, 0x50);
    for (off, r) in KEPT {
        sw(m, sp, off, g[r]);
    }
    let bus = g[A0];
    g[V1] = lw(m, bus, 0x1C);
    g[V0] = sll(g[A2], 1);
    (g[T6], g[T7]) = (0x0200_06C0, 0x0200_0800);
    for (off, r) in [(0, T6), (4, V0), (8, T7), (0xC, V0)] {
        sw(m, g[T0], off, g[r]);
    }
    g[T8] = lw(m, bus, 0x14);
    (g[S4], g[S5], g[S6], g[S3], g[S0]) = (g[A2], g[A1], g[A3], bus, 0);
    g[S2] = addu(g[T0], 0x10);
    if (g[T8] as i64) > 0 {
        g[S1] = g[V1];
        loop {
            source_pulled(m, ctx, S1, S2, [S5, S4, S6]);
            let g = &mut ctx.gpr;
            g[T1] = lw(m, g[S3], 0x14);
            g[S0] = addu(g[S0], 1);
            g[S1] = addu(g[S1], 4);
            g[AT] = slt(g[S0], g[T1]);
            g[S2] = g[V0];
            if g[AT] == 0 {
                break;
            }
        }
    }
    let g = &mut ctx.gpr;
    g[V0] = g[S2];
    for (off, r) in KEPT {
        g[r] = lw(m, sp, off);
    }
    g[SP] = addu(sp, 0x40);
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

/// `func_8008FA94(output, out, count, offset, commands)` (libaudio's `alSavePull`, by shape): the source's
/// commands (`[output]`, its function `+4`), then those that make its two buffers of `count` samples (at `0x440`,
/// `0x580`) one, a pair at a time, and save them to the output's buffer `+0x14`. The end of the commands.
///
/// Frame (`sp - 0x20`): the commands for the source at `+0x10`, `ra` at `+0x1C`, restored; `output`, `count` in their home
/// slots. Leaves `a2` `count`, `v1`, `t0`..`t8` what the commands were made of.
///
/// Domain: `output`, its source and the commands in RDRAM.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8008FA94(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    let sp = subu(g[SP], 0x20);
    g[SP] = sp;
    sw(m, sp, 0x1C, g[RA]);
    sw(m, sp, 0x20, g[A0]);
    g[A0] = lw(m, g[A0], 0);
    g[T7] = lw(m, sp, 0x30);
    sw(m, sp, 0x28, g[A2]);
    sw(m, sp, 0x10, g[T7]);
    g[T9] = lw(m, g[A0], 4);
    call_t9(m, ctx);
    let g = &mut ctx.gpr;
    g[A2] = lw(m, sp, 0x28);
    g[T8] = sll(g[A2], 1);
    g[T3] = sll(g[A2], 2);
    (g[T0], g[T4]) = (g[T8] & 0xFFFF, g[T3] & 0xFFFF);
    (g[V1], g[T1], g[T2], g[T5]) = (0x0800_0000, 0x0D00_0000, 0x0440_0580, 0x0600_0000);
    for (off, r) in [(4, T0), (0, V1), (8, T1), (0xC, T2), (0x14, T4), (0x10, V1), (0x18, T5)] {
        sw(m, g[V0], off, g[r]);
    }
    g[T6] = lw(m, sp, 0x20);
    g[V0] = addu(g[V0], 0x20);
    g[T7] = lw(m, g[T6], 0x14);
    sw(m, g[V0], -4, g[T7]);
    g[RA] = lw(m, sp, 0x1C);
    g[SP] = addu(sp, 0x20);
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

/// `func_8008FF98(synth, voice, config)` (libaudio's `alSynAllocVoice`, by shape): `voice` gets the
/// config's priority (halfword `+0`, at `+0x16`), bus (`+2`, at `+0x18`) and unity pitch (byte `+4`, at `+0x1A`),
/// no state, table or real voice, and then a real voice if there is one ([`func_8008FEB0`]); 1 if so, else 0.
/// A free one starts with no offset (`+0xD8`); from another voice it is taken: that loses it (its `+8` = 0),
/// the offset is 0x200 samples, and its sound is turned down to 0 over 0x1C0 of them and then stopped, by two
/// changes ([`func_80088500`]; events 0xB and 0xF at the synthesizer's time `+0x1C`) given to its
/// last filter (`[real + 0xC]`, through its function `+8`: 3, the change).
///
/// Frame (`sp - 0x30`): `s0`, `ra` at `+0x18`, `+0x1C`, restored; the filter at `+0x28`, the real voice at `+0x2C`;
/// `synth` in its home slot. Leaves `t0` the result, `t9` the real voice or what it was last used for, and the
/// callees' registers.
///
/// Domain: the lists of [`func_8008FEB0`], real voices with their filter, a voice of theirs if taken; a
/// change free for the first (the C doesn't look, and would write it at address 0).
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8008FF98(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    let (sp, voice, config) = (subu(g[SP], 0x30), g[A1], g[A2]);
    g[SP] = sp;
    sw(m, sp, 0x1C, g[RA]);
    sw(m, sp, 0x18, g[S0]);
    sw(m, sp, 0x30, g[A0]);
    sw(m, sp, 0x2C, 0);
    g[S0] = voice;
    g[T6] = lh(m, config, 0);
    sh(m, voice, 0x16, g[T6]);
    g[T7] = lbu(m, config, 4);
    sw(m, voice, 0xC, 0);
    sh(m, voice, 0x1A, g[T7]);
    g[T8] = lh(m, config, 2);
    sh(m, voice, 0x14, 0);
    sw(m, voice, 8, 0);
    sh(m, voice, 0x18, g[T8]);
    let priority = lh(m, config, 0);
    let synth = lw(m, sp, 0x30);
    call_with(m, ctx, imports::func_8008FEB0, &[synth, addu(sp, 0x2C), priority]);
    let g = &mut ctx.gpr;
    g[T9] = lw(m, sp, 0x2C);
    if g[T9] != 0 {
        g[A0] = lw(m, g[T9], 0xC);
        if g[V0] == 0 {
            g[T6] = lw(m, sp, 0x2C);
            sw(m, g[T6], 0xD8, 0);
        } else {
            voice_taken(m, ctx);
        }
        let g = &mut ctx.gpr;
        g[T7] = lw(m, sp, 0x2C);
        sw(m, g[T7], 8, g[S0]);
        g[T8] = lw(m, sp, 0x2C);
        sw(m, g[S0], 8, g[T8]);
    }
    let g = &mut ctx.gpr;
    g[V0] = lw(m, sp, 0x2C);
    g[RA] = lw(m, sp, 0x1C);
    g[S0] = lw(m, sp, 0x18);
    g[T0] = sltu(0, g[V0]);
    g[V0] = g[T0];
    g[SP] = addu(sp, 0x30);
}

/// The real voice `[sp + 0x2C]` (`t9`) is another's: it is turned down and stopped, its filter `a0`.
unsafe fn voice_taken(m: &mut Mem, ctx: &mut RecompContext) {
    let g = &mut ctx.gpr;
    let sp = g[SP];
    g[T0] = 0x200;
    sw(m, g[T9], 0xD8, g[T0]);
    g[T1] = lw(m, sp, 0x2C);
    g[T2] = lw(m, g[T1], 8);
    sw(m, g[T2], 8, 0);
    sw(m, sp, 0x28, g[A0]);
    call(imports::func_80088500, m, ctx);
    let g = &mut ctx.gpr;
    // To no volume.
    g[T3] = lw(m, sp, 0x30);
    g[A0] = lw(m, sp, 0x28);
    g[T5] = 0xB;
    g[T4] = lw(m, g[T3], 0x1C);
    sh(m, g[V0], 8, g[T5]);
    sw(m, g[V0], 0xC, 0);
    sw(m, g[V0], 4, g[T4]);
    g[T6] = lw(m, sp, 0x2C);
    (g[A1], g[A2]) = (3, g[V0]);
    g[T7] = lw(m, g[T6], 0xD8);
    g[T8] = subu(g[T7], 0x40);
    sw(m, g[V0], 0x10, g[T8]);
    g[T9] = lw(m, g[A0], 8);
    call_t9(m, ctx);
    call(imports::func_80088500, m, ctx);
    let g = &mut ctx.gpr;
    g[A0] = lw(m, sp, 0x28);
    g[A2] = g[V0];
    if g[V0] != 0 {
        // And to an end, when the new one begins.
        g[T0] = lw(m, sp, 0x30);
        g[T2] = lw(m, sp, 0x2C);
        g[T5] = 0xF;
        g[T1] = lw(m, g[T0], 0x1C);
        g[T3] = lw(m, g[T2], 0xD8);
        sh(m, g[V0], 8, g[T5]);
        sw(m, g[V0], 0, 0);
        g[T4] = addu(g[T1], g[T3]);
        sw(m, g[V0], 4, g[T4]);
        g[T9] = lw(m, g[A0], 8);
        g[A1] = 3;
        call_t9(m, ctx);
    }
}

/// Calls the function whose address `t9` holds.
unsafe fn call_t9(m: &mut Mem, ctx: &mut RecompContext) {
    let f = imports::runtime::get_function(ctx.gpr[T9] as i32).expect("LOOKUP_FUNC");
    call(f, m, ctx);
}

/// `func_800900E0(synth, voice, table)` (libaudio's `alSynStartVoice`, by shape): a real voice (`[voice +
/// 8]`) is to start the wave `table`, at the voice's unity pitch (halfword `+0x1A`): a change of kind 0xE
/// ([`voice_change`]).
///
/// Frame, leftovers and domain as [`voice_change`]'s.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_800900E0(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    sw(m, ctx.gpr[SP], 8, ctx.gpr[A2]);
    voice_change(m, ctx, 0xE, |m, ctx| {
        let g = &mut ctx.gpr;
        g[T3] = lw(m, g[SP], 0x20);
        sw(m, g[V0], 0, 0);
        sw(m, g[V0], 0xC, g[T3]);
        g[T4] = lh(m, g[A3], 0x1A);
        sh(m, g[V0], 0xA, g[T4]);
        T5
    });
}

/// What a change is made of besides its kind and time ([`voice_change`]); the register the real voice comes to.
type ChangeOf = unsafe fn(&mut Mem, &mut RecompContext) -> usize;

/// What libaudio's functions on a voice (`a1`) of the synthesizer `a0` share: nothing without a real voice
/// (`[voice + 8]`) or a free change ([`func_80088500`]); else the change gets its `kind` (halfword `+8`),
/// its time (`+4`: the synthesizer's `+0x1C` and the real voice's offset `+0xD8`) and by `own` the rest, and
/// goes to the real voice's last filter (`+0xC`), through its function `+8`: 3, the change. `own` says
/// which register the real voice comes to then.
///
/// Frame (`sp - 0x18`): `ra` at `+0x14`, restored; `synth`, `voice` in their home slots. Leaves `t6` the real
/// voice, `a3` the voice, `t0`, `t1`, `t2`, `t7`, `t8` what the change was made of, and the filter's
/// registers.
///
/// Domain: `synth`, the voices, the filter and the change in RDRAM.
unsafe fn voice_change(m: &mut Mem, ctx: &mut RecompContext, kind: u64, own: ChangeOf) {
    let g = &mut ctx.gpr;
    let sp = subu(g[SP], 0x18);
    g[SP] = sp;
    sw(m, sp, 0x14, g[RA]);
    sw(m, sp, 0x18, g[A0]);
    g[T6] = lw(m, g[A1], 8);
    if g[T6] != 0 {
        sw(m, sp, 0x1C, g[A1]);
        call(imports::func_80088500, m, ctx);
        let g = &mut ctx.gpr;
        g[A3] = lw(m, sp, 0x1C);
        g[A2] = g[V0];
        if g[V0] != 0 {
            g[T7] = lw(m, sp, 0x18);
            g[T9] = lw(m, g[A3], 8);
            g[T2] = kind;
            g[T8] = lw(m, g[T7], 0x1C);
            g[T0] = lw(m, g[T9], 0xD8);
            sh(m, g[V0], 8, g[T2]);
            g[A1] = 3;
            g[T1] = addu(g[T8], g[T0]);
            sw(m, g[V0], 4, g[T1]);
            let real = own(m, ctx);
            let g = &mut ctx.gpr;
            g[real] = lw(m, g[A3], 8);
            g[A0] = lw(m, g[real], 0xC);
            g[T9] = lw(m, g[A0], 8);
            call_t9(m, ctx);
        }
    }
    let g = &mut ctx.gpr;
    g[RA] = lw(m, sp, 0x14);
    g[SP] = addu(sp, 0x18);
}

/// `func_80090170(synth, voice, pan)` (libaudio's `alSynSetPan`, by shape): a change of kind 0xC
/// ([`voice_change`]): `pan`, a byte.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80090170(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    sw(m, ctx.gpr[SP], 8, ctx.gpr[A2]);
    voice_change(m, ctx, 0xC, |m, ctx| {
        let g = &mut ctx.gpr;
        g[T3] = lbu(m, g[SP], 0x23);
        sw(m, g[V0], 0, 0);
        sw(m, g[V0], 0xC, g[T3]);
        T4
    });
}

/// `func_80090200(synth, voice, volume, micros)` (libaudio's `alSynSetVol`, by shape): the voice comes to
/// `volume` (a signed halfword) in `micros` microseconds, as samples ([`func_800883F8`]) at the change's
/// `+0x10`: as [`voice_change`]'s others, of kind 0xB.
///
/// Frame (`sp - 0x20`): `ra` at `+0x14`, restored; the change at `+0x1C`; the arguments in their home slots.
/// Leaves `t7` the real voice, the other scratch registers as the C does.
///
/// Domain: [`voice_change`]'s.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80090200(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    let sp = subu(g[SP], 0x20);
    g[SP] = sp;
    sw(m, sp, 0x14, g[RA]);
    sw(m, sp, 0x24, g[A1]);
    sw(m, sp, 0x28, g[A2]);
    sw(m, sp, 0x2C, g[A3]);
    g[T7] = lw(m, g[A1], 8);
    if g[T7] != 0 {
        sw(m, sp, 0x20, g[A0]);
        call(imports::func_80088500, m, ctx);
        let g = &mut ctx.gpr;
        g[A0] = lw(m, sp, 0x20);
        if g[V0] != 0 {
            g[T9] = lw(m, sp, 0x24);
            g[T8] = lw(m, g[A0], 0x1C);
            g[T3] = 0xB;
            g[T0] = lw(m, g[T9], 8);
            g[T1] = lw(m, g[T0], 0xD8);
            sh(m, g[V0], 8, g[T3]);
            g[T2] = addu(g[T8], g[T1]);
            sw(m, g[V0], 4, g[T2]);
            g[T4] = lh(m, sp, 0x2A);
            sw(m, g[V0], 0xC, g[T4]);
            sw(m, sp, 0x1C, g[V0]);
            g[A1] = lw(m, sp, 0x2C);
            call(imports::func_800883F8, m, ctx);
            let g = &mut ctx.gpr;
            g[A2] = lw(m, sp, 0x1C);
            g[A1] = 3;
            sw(m, g[A2], 0x10, g[V0]);
            sw(m, g[A2], 0, 0);
            g[T5] = lw(m, sp, 0x24);
            g[T6] = lw(m, g[T5], 8);
            g[A0] = lw(m, g[T6], 0xC);
            g[T9] = lw(m, g[A0], 8);
            call_t9(m, ctx);
        }
    }
    let g = &mut ctx.gpr;
    g[RA] = lw(m, sp, 0x14);
    g[SP] = addu(sp, 0x20);
}

/// `func_800902A0(synth, voice, pitch)` (libaudio's `alSynSetPitch`, by shape): a change of kind 7
/// ([`voice_change`]): `pitch`, a float (its bits in `a2`).
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_800902A0(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    sw(m, ctx.gpr[SP], 8, ctx.gpr[A2]);
    voice_change(m, ctx, 7, |m, ctx| {
        let (g, f) = (&mut ctx.gpr, &mut ctx.fpr);
        f[4].set_u32l(lw(m, g[SP], 0x20) as u32);
        sw(m, g[V0], 0, 0);
        sw(m, g[V0], 0xC, u64::from(f[4].u32l()));
        T3
    });
}

/// `func_80090330(synth, voice, mix)` (libaudio's `alSynSetFXMix`, by shape): a change of kind 0x10
/// ([`voice_change`]): how much of the voice goes to the effects, a byte. (The C takes its absolute value,
/// which it is already.)
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80090330(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    sw(m, ctx.gpr[SP], 8, ctx.gpr[A2]);
    voice_change(m, ctx, 0x10, |m, ctx| {
        let g = &mut ctx.gpr;
        g[V1] = lbu(m, g[SP], 0x23);
        g[T3] = subu(0, g[V1]);
        sw(m, g[V0], 0xC, g[V1]);
        sw(m, g[A2], 0, 0);
        T4
    });
}

/// `func_800903D0(synth, voice)` (libaudio's `alSynStopVoice`, by shape): a change of kind 0xF
/// ([`voice_change`]).
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_800903D0(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    voice_change(m, ctx, 0xF, |m, ctx| {
        sw(m, ctx.gpr[V0], 0, 0);
        T3
    });
}

/// `func_80090450(synth, voice)` (libaudio's `alSynFreeVoice`, by shape): the voice gives back its real one
/// (`+8`, then 0): at once ([`func_80088450`]) if that has no offset (`+0xD8`), else by a change of kind 0
/// at the end of it, for the filter to do ([`voice_change`]'s way; without a free change it keeps it).
///
/// Frame (`sp - 0x18`): `ra` at `+0x14`, restored; the arguments in their home slots.
/// Leaves `t6` the offset, `a3` the voice, and the callees' registers.
///
/// Domain: [`voice_change`]'s; the lists of [`func_80088450`].
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80090450(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    let sp = subu(g[SP], 0x18);
    g[SP] = sp;
    sw(m, sp, 0x14, g[RA]);
    g[A2] = lw(m, g[A1], 8);
    (g[T0], g[A3]) = (g[A0], g[A1]);
    if g[A2] != 0 {
        g[T6] = lw(m, g[A2], 0xD8);
        sw(m, sp, 0x1C, g[A3]);
        let mut given = true;
        if g[T6] == 0 {
            let (synth, real) = (g[T0], g[A2]);
            call_with(m, ctx, imports::func_80088450, &[synth, real]);
        } else {
            sw(m, sp, 0x18, g[A0]);
            call(imports::func_80088500, m, ctx);
            let g = &mut ctx.gpr;
            g[A3] = lw(m, sp, 0x1C);
            g[T0] = lw(m, sp, 0x18);
            g[A2] = g[V0];
            given = g[V0] != 0;
            if given {
                g[T8] = lw(m, g[A3], 8);
                g[T7] = lw(m, g[T0], 0x1C);
                g[A1] = 3;
                g[T9] = lw(m, g[T8], 0xD8);
                sh(m, g[V0], 8, 0);
                g[T1] = addu(g[T7], g[T9]);
                sw(m, g[V0], 4, g[T1]);
                g[T2] = lw(m, g[A3], 8);
                sw(m, g[V0], 0xC, g[T2]);
                g[T3] = lw(m, g[A3], 8);
                g[A0] = lw(m, g[T3], 0xC);
                g[T9] = lw(m, g[A0], 8);
                call_t9(m, ctx);
            }
        }
        if given {
            let g = &mut ctx.gpr;
            g[A3] = lw(m, sp, 0x1C);
            sw(m, g[A3], 8, 0);
        }
    }
    let g = &mut ctx.gpr;
    g[RA] = lw(m, sp, 0x14);
    g[SP] = addu(sp, 0x18);
}

/// `func_800905A0()` (libultra's `__osSiCreateAccessQueue`, by shape): the queue of whom the
/// serial interface is for is made (`0x8014C3B8`, one message, [`func_800880E0`]) with its
/// message in it; `[0x800A7EC0]` = 1, it is there.
///
/// Frame (`sp - 0x18`): `ra` at `+0x14`, restored. Leaves the callees' registers.
///
/// Domain: canonical `sp` in RDRAM.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_800905A0(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x18i64) as u64);
    let sp = g[SP];
    sw(m, sp, 0x14, g[RA]);
    (g[T6], g[AT]) = (1, li(0x800A_0000));
    sw(m, li(0x800A_7EC0), 0, g[T6]);
    call_with(m, ctx, imports::func_800880E0, &[li(ACCESS_QUEUE), li(0x8014_C3B0), 1]);
    call_with(m, ctx, imports::func_8008C930, &[li(ACCESS_QUEUE), 0, 0]);
    let g = &mut ctx.gpr;
    g[RA] = lw(m, sp, 0x14);
    g[SP] = addu(sp, 0x18);
}

/// `func_800905F0()` (libultra's `__osSiGetAccess`, by shape): waits until the serial interface
/// is free and takes it: the message of its queue ([`func_800905A0`], made now if it isn't
/// there: `[0x800A7EC0]` = 0).
///
/// Frame (`sp - 0x20`): `ra` at `+0x14`, restored; the message at `+0x1C`. Leaves the callees'
/// registers.
///
/// Domain: the callee's (the message is there).
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_800905F0(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[T6] = lw(m, li(0x800A_7EC0), 0);
    g[SP] = addu(g[SP], (-0x20i64) as u64);
    let sp = g[SP];
    sw(m, sp, 0x14, g[RA]);
    if g[T6] == 0 {
        call(imports::func_800905A0, m, ctx);
    }
    call_with(m, ctx, imports::func_80087E80, &[li(ACCESS_QUEUE), addu(sp, 0x1C), 1]);
    let g = &mut ctx.gpr;
    g[RA] = lw(m, sp, 0x14);
    g[SP] = addu(sp, 0x20);
}

/// `func_80090634()` (libultra's `__osSiRelAccess`, by shape): the serial interface is given back:
/// its queue has its message again ([`func_800905F0`]).
///
/// Frame (`sp - 0x18`): `ra` at `+0x14`, restored. Leaves the callee's registers.
///
/// Domain: the callee's.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80090634(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x18i64) as u64);
    let sp = g[SP];
    sw(m, sp, 0x14, g[RA]);
    call_with(m, ctx, imports::func_8008C930, &[li(ACCESS_QUEUE), 0, 0]);
    let g = &mut ctx.gpr;
    g[RA] = lw(m, sp, 0x14);
    g[SP] = addu(sp, 0x18);
}

/// `func_80090660()` (libultra's `osGetTime`, by shape): the 64-bit time in `v0`, `v1`: the word pair
/// `0x8014C510` and what the count (`osGetCount`) has gone on since it was `[0x8014C518]`; interrupts
/// off meanwhile ([`func_8008CA80`], [`func_8008CAA0`]).
///
/// Frame (`sp - 0x38`): `s0`, `ra` at `+0x18`, `+0x1C`, restored; the time kept at `+0x28`, what has gone on
/// at `+0x30`, the count at `+0x34`. Leaves the scratch registers as the C does.
///
/// Domain: canonical `sp` in RDRAM.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80090660(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x38i64) as u64);
    let sp = g[SP];
    sw(m, sp, 0x1C, g[RA]);
    sw(m, sp, 0x18, g[S0]);
    call(imports::func_8008CA80, m, ctx);
    ctx.gpr[S0] = ctx.gpr[V0];
    call(imports::func_8008C550, m, ctx);
    let g = &mut ctx.gpr;
    sw(m, sp, 0x34, g[V0]);
    g[T7] = lw(m, li(0x8014_C518), 0);
    g[T6] = lw(m, sp, 0x34);
    g[T1] = lw(m, li(0x8014_C514), 0);
    g[T0] = lw(m, li(0x8014_C510), 0);
    g[T8] = subu(g[T6], g[T7]);
    sw(m, sp, 0x30, g[T8]);
    sw(m, sp, 0x2C, g[T1]);
    sw(m, sp, 0x28, g[T0]);
    let was = g[S0];
    call_with(m, ctx, imports::func_8008CAA0, &[was]);
    let g = &mut ctx.gpr;
    g[T9] = lw(m, sp, 0x30);
    g[T5] = lw(m, sp, 0x2C);
    g[T4] = lw(m, sp, 0x28);
    (g[T3], g[T2]) = (g[T9], 0);
    g[V1] = addu(g[T3], g[T5]);
    g[AT] = sltu(g[V1], g[T5]);
    g[V0] = addu(g[AT], g[T4]);
    g[RA] = lw(m, sp, 0x1C);
    g[S0] = lw(m, sp, 0x18);
    g[SP] = addu(sp, 0x38);
}

/// The queue of the threads that can run, the highest priority first; every thread there is (linked by
/// `+0xC`); the one that runs. The lists end with a record of priority -1.
const RUN_QUEUE: u32 = 0x800A_7BB8;
const ALL_THREADS: u32 = 0x800A_7BBC;
const RUNNING_THREAD: u32 = 0x800A_7BC0;

/// Who has the cartridge bus (PI): a queue for one message, there when nobody does.
const PI_ACCESS: u32 = 0x8014_C4D8;

/// `func_800906F0(t, start, again, queue, message)` (libultra's `osSetTimer`, by shape; the times are 64 bits,
/// `start` in `a2`, `a3`, `again` at `sp + 0x10`): the timer `t` runs out after `start` counts (after `again` if that is 0)
/// and from then on every `again` if it isn't 0; `message` goes to `queue` each time. It is put in the
/// list ([`func_80094028`]); if it is the first now, the counter's interrupt is asked for
/// ([`func_80093FB4`]). Returns 0.
///
/// Frame (`sp - 0x20`): `ra` at `+0x14`, restored; what is left at `+0x18`; the arguments in their home slots. Leaves the
/// callees' registers, `t2` the list, `t1` the timer, `t3` the first of the list.
///
/// Domain: the callees'; `t` isn't in the list.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_800906F0(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x20i64) as u64);
    let sp = g[SP];
    for (off, r) in [(0x20, A0), (0x14, RA), (0x28, A2), (0x2C, A3)] {
        sw(m, sp, off, g[r]);
    }
    let t = lw(m, sp, 0x20);
    let again = [lw(m, sp, 0x30), lw(m, sp, 0x34)];
    let start = [lw(m, sp, 0x28), lw(m, sp, 0x2C)];
    let first = if start == [0, 0] { again } else { start };
    for (off, v) in [(0, 0), (4, 0), (0xC, again[1]), (8, again[0]), (0x10, first[0]), (0x14, first[1])] {
        sw(m, t, off, v);
    }
    let [queue, message] = [lw(m, sp, 0x38), lw(m, sp, 0x3C)];
    sw(m, t, 0x18, queue);
    sw(m, t, 0x1C, message);
    if start == [0, 0] {
        (g[T4], g[T5]) = (again[0], again[1]);
    } else {
        g[T1] = t;
    }
    (g[T2], g[T3], g[T6], g[T7], g[T8], g[T9], g[T0]) = (start[0], start[1], t, queue, t, message, t);
    call_with(m, ctx, imports::func_80094028, &[t]);
    let g = &mut ctx.gpr;
    sw(m, sp, 0x18, g[V0]);
    sw(m, sp, 0x1C, g[V1]);
    g[T2] = lw(m, li(TIMER_LIST), 0);
    g[T1] = lw(m, sp, 0x20);
    g[T3] = lw(m, g[T2], 0);
    if g[T3] == g[T1] {
        let left = [lw(m, sp, 0x18), lw(m, sp, 0x1C)];
        call_with(m, ctx, imports::func_80093FB4, &left);
    }
    let g = &mut ctx.gpr;
    g[RA] = lw(m, sp, 0x14);
    g[SP] = addu(sp, 0x20);
    g[V0] = 0;
}

/// The address of the timers' list (`__osTimerList`), and the count its first timer's time is from
/// (`__osTimerCounter`).
const TIMER_LIST: u32 = 0x800A_7FC0;
const TIMER_COUNT: u32 = 0x8014_C520;

/// `func_80090880(mq, channel)` (libultra's `__osPfsGetStatus`, by shape): is there a pack in a
/// controller? The PIF is asked for its status ([`func_8009094C`]) and its answer unpacked
/// ([`func_80090A0C`]), each transfer waited for on `mq`; the byte `[0x800A7ED4]` is `0xFA`.
/// Of the answer's status and error: 2 if a pack was just put in (bits 0 and 1), 1 if there is
/// none (or an error), 4 if the checksum was bad (bit 2), else what starting the second transfer
/// returned.
///
/// Frame (`sp - 0x30`): `ra` at `+0x14`, restored; the answer at `+0x24`; the message at `+0x28`; the
/// second start's result at `+0x2C`; `mq` and `channel` in their home slots. Leaves the callees'
/// registers and `v1`, `t7`, `t8`, `t9` the bits.
///
/// Domain: the callees' (`mq` holds two messages).
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80090880(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x30i64) as u64);
    let sp = g[SP];
    sw(m, sp, 0x14, g[RA]);
    sw(m, sp, 0x30, g[A0]);
    sw(m, sp, 0x34, g[A1]);
    (g[T6], g[AT]) = (0xFA, li(0x800A_0000));
    sb(m, li(0x800A_7ED4), 0, g[T6]);
    g[A0] = g[A1];
    call(imports::func_8009094C, m, ctx);
    call_with(m, ctx, imports::func_800907D0, &[1, li(PACK_RAM)]);
    let mq = lw(m, sp, 0x30);
    call_with(m, ctx, imports::func_80087E80, &[mq, addu(sp, 0x28), 1]);
    call_with(m, ctx, imports::func_800907D0, &[0, li(PACK_RAM)]);
    sw(m, sp, 0x2C, ctx.gpr[V0]);
    let mq = lw(m, sp, 0x30);
    call_with(m, ctx, imports::func_80087E80, &[mq, addu(sp, 0x28), 1]);
    let channel = lw(m, sp, 0x34);
    call_with(m, ctx, imports::func_80090A0C, &[channel, addu(sp, 0x24)]);
    let g = &mut ctx.gpr;
    let status = lbu(m, sp, 0x26);
    g[T8] = lbu(m, sp, 0x27);
    g[RA] = lw(m, sp, 0x14);
    g[V1] = status & 1;
    g[T7] = status & 2;
    g[V0] = if g[V1] != 0 && g[T7] != 0 {
        2
    } else {
        if g[T8] == 0 {
            g[T9] = status & 4;
        }
        if g[T8] != 0 || g[V1] == 0 {
            1
        } else if g[T9] != 0 {
            4
        } else {
            lw(m, sp, 0x2C)
        }
    };
    g[SP] = addu(sp, 0x30);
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

/// `func_80090C20(pack, bad, to)` (libultra's `__osRepairPackId`, by shape): a new identity for a pack
/// whose own is `bad`, made at `to`: -1, the time (`osGetCount`), the next four words, the kind
/// `+0x18` and the byte `+0x1B` of the bad one, how many banks the pack has `+0x1A` (as many as, up to 62, keep
/// a block written there, `0x80 |` the bank and the rest the other way round, while the first
/// still keeps its own), `+0x18`'s bit 0 if there is any but the first; its sums ([`func_80090B24`]) at `+0x1C`,
/// `+0x1E`. It is written to the four blocks 1, 3, 4, 6. 0, 10 if the first doesn't read back, or what went
/// wrong with the pack.
///
/// Frame (`sp - 0xA0`): `s0`..`s6`, `ra` at `+0x20`..`+0x3C`, restored; the blocks' numbers at `+0x48`; a block
/// read back at `+0x5C`, one written at `+0x7C`. Leaves the callees' registers.
///
/// Domain: `bad`, `to` 32 bytes in RDRAM; the callees'.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80090C20(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0xA0i64) as u64);
    let sp = g[SP];
    for (off, r) in PACK_SAVED {
        sw(m, sp, off, g[r]);
    }
    identity_made(m, ctx);
    let g = &mut ctx.gpr;
    for (off, r) in PACK_SAVED {
        g[r] = lw(m, sp, off);
    }
    g[SP] = addu(sp, 0xA0);
}

/// What [`func_80090C20`] is about, its arguments as they came.
unsafe fn identity_made(m: &mut Mem, ctx: &mut RecompContext) {
    let g = &mut ctx.gpr;
    let (sp, pack, bad, to) = (g[SP], g[A0], g[A1], g[A2]);
    (g[T6], g[S2], g[S4], g[S6], g[S3]) = (u64::MAX, pack, to, bad, 0);
    sw(m, to, 0, u64::MAX);
    call(imports::func_8008C550, m, ctx);
    let g = &mut ctx.gpr;
    sw(m, to, 4, g[V0]);
    for ([high, low], off) in [([T8, T9], 8), ([T0, T1], 0x10)] {
        (g[low], g[high]) = (lw(m, bad, off + 4), lw(m, bad, off));
        sw(m, to, off + 4, g[low]);
        sw(m, to, off, g[high]);
    }
    g[A0] = pack;
    g[T7] = lbu(m, pack, 0x65);
    if g[T7] != 0 && bank_chosen(m, ctx, pack, 0) {
        return;
    }
    let g = &mut ctx.gpr;
    let block = addu(sp, 0x7C);
    (g[S1], g[S5], g[S0]) = (block, block, addu(sp, 0x9C));
    if banks_counted(m, ctx, [pack, block]) {
        return;
    }
    let g = &mut ctx.gpr;
    g[A0] = pack;
    if g[T1] != 0 && bank_chosen(m, ctx, pack, 0) {
        return;
    }
    let g = &mut ctx.gpr;
    g[V0] = u64::from(g[S3] as i64 > 0);
    g[T7] = lhu(m, bad, 0x18);
    sb(m, to, 0x1A, g[S3]);
    g[T2] = g[T7] & 0xFFFE;
    g[T3] = g[T2] | g[V0];
    sh(m, to, 0x18, g[T3]);
    g[T4] = lbu(m, bad, 0x1B);
    sb(m, to, 0x1B, g[T4]);
    call_with(m, ctx, imports::func_80090B24, &[to, addu(to, 0x1C), addu(to, 0x1E)]);
    let g = &mut ctx.gpr;
    identity_blocks(m, g, 0x48, [T5, T6, T8, T9]);
    (g[S0], g[S1]) = (addu(sp, 0x48), addu(sp, 0x50));
    loop {
        let block = lhu(m, ctx.gpr[S0], 0);
        ctx.gpr[T0] = 1;
        let wrong = pack_write(m, ctx, pack, block, to, 1);
        let g = &mut ctx.gpr;
        g[S0] = addu(g[S0], 2);
        if wrong {
            return;
        }
        g[AT] = sltu(g[S0], g[S1]);
        if g[AT] == 0 {
            break;
        }
    }
    let wrong = pack_read(m, ctx, pack, 1, block);
    ctx.gpr[V1] = to;
    if !wrong {
        read_back(m, &mut ctx.gpr, block);
    }
}

/// The bank of the pack chosen ([`func_80091FD0`]); whether it went wrong.
unsafe fn bank_chosen(m: &mut Mem, ctx: &mut RecompContext, pack: u64, bank: u64) -> bool {
    call_with(m, ctx, imports::func_80091FD0, &[pack, bank]);
    ctx.gpr[V0] != 0
}

/// How many banks the pack has, in `s3`, the bank it is at in `t1`; `block` where one is made. Whether it
/// went wrong.
unsafe fn banks_counted(m: &mut Mem, ctx: &mut RecompContext, [pack, block]: [u64; 2]) -> bool {
    let sp = ctx.gpr[SP];
    let back = addu(sp, 0x5C);
    loop {
        let bank = ctx.gpr[S3] & 0xFF;
        let wrong = bank_chosen(m, ctx, pack, bank);
        ctx.gpr[A2] = 0;
        if wrong {
            return true;
        }
        let wrong = pack_read(m, ctx, pack, 0, block);
        let g = &mut ctx.gpr;
        g[T3] = g[S3] | 0x80;
        if wrong {
            return true;
        }
        sb(m, sp, 0x7C, g[T3]);
        for k in 0x7D..0x9C {
            g[T4] = lbu(m, sp, k);
            g[T5] = !g[T4];
            sb(m, sp, k, g[T5]);
        }
        (g[V0], g[AT]) = (g[S0], 0);
        let wrong = pack_write(m, ctx, pack, 0, block, 0);
        ctx.gpr[A2] = 0;
        if wrong {
            return true;
        }
        let wrong = pack_read(m, ctx, pack, 0, back);
        let g = &mut ctx.gpr;
        g[V1] = back;
        if wrong {
            return true;
        }
        g[V0] = block;
        while g[V1] != block {
            (g[T6], g[T8]) = (lbu(m, g[V1], 0), lbu(m, g[V0], 0));
            if g[T6] != g[T8] {
                break;
            }
            g[V1] = addu(g[V1], 1);
            g[AT] = sltu(g[V1], g[S1]);
            g[V0] = addu(g[V0], 1);
        }
        (g[T9], g[A0]) = (block, pack);
        if g[V1] != block {
            break;
        }
        if g[S3] as i64 > 0 {
            // The first bank still has its own?
            let wrong = bank_chosen(m, ctx, pack, 0);
            ctx.gpr[A2] = 0;
            if wrong {
                return true;
            }
            let wrong = pack_read(m, ctx, pack, 0, block);
            let g = &mut ctx.gpr;
            g[T0] = lbu(m, sp, 0x7C);
            if wrong {
                return true;
            }
            g[AT] = 0x80;
            if g[T0] != 0x80 {
                break;
            }
        }
        let g = &mut ctx.gpr;
        g[S3] = addu(g[S3], 1);
        g[AT] = slt(g[S3], 0x3E);
        if g[AT] == 0 {
            break;
        }
    }
    ctx.gpr[T1] = lbu(m, pack, 0x65);
    false
}

/// Whether the 32 bytes at `block` are those at `v1`: 0 or 10 in `v0`, four at a time.
fn read_back(m: &Mem, g: &mut [u64; 32], block: u64) {
    g[V0] = block;
    g[A0] = addu(block, 0x20);
    while g[V0] != g[A0] {
        for (k, [a, b]) in (0..).zip([[T1, T7], [T2, T3], [T4, T5], [T6, T8]]) {
            (g[a], g[b]) = (lbu(m, g[V0], k), lbu(m, g[V1], k));
            if g[a] != g[b] {
                g[V0] = 0xA;
                return;
            }
        }
        g[V0] = addu(g[V0], 4);
        g[V1] = addu(g[V1], 4);
    }
    g[V0] = 0;
}

/// The table of a pack's pages kept from last time: its 256 bytes, whose (the channel), which bank.
const PAGES_KEPT: u32 = 0x8014_C3D0;
const PAGES_OF: u32 = 0x800A_7ED0;
const PAGES_BANK: u32 = 0x800A_7ED4;

/// `func_80090F70(pack, to)` (libultra's `__osCheckPackId`, by shape): the pack's identity, that in
/// block 1 being wrong, from the first of the blocks 3, 4, 6 whose sums ([`func_80090B24`]) are right, to
/// `to`; the other three of the four are written over with it ([`func_800928F0`]). 0, 10 if none is right,
/// or what went wrong with the pack.
///
/// Frame (`sp - 0x60`): `s0`..`s6`, `ra` at `+0x20`..`+0x3C`, restored; the sums at `+0x52`, `+0x50`; the
/// blocks' numbers at `+0x58`. Leaves the callees' registers.
///
/// Domain: `to` 32 bytes in RDRAM; the callees'.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80090F70(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x60i64) as u64);
    let sp = g[SP];
    for (off, r) in PACK_SAVED {
        sw(m, sp, off, g[r]);
    }
    (g[S2], g[S3]) = (g[A1], g[A0]);
    identity_found(m, ctx);
    let g = &mut ctx.gpr;
    for (off, r) in PACK_SAVED {
        g[r] = lw(m, sp, off);
    }
    g[SP] = addu(sp, 0x60);
}

/// Where [`func_80090F70`] and [`func_80090C20`] keep the registers.
const PACK_SAVED: [(i32, usize); 8] = [(0x3C, RA), (0x38, S6), (0x34, S5), (0x30, S4), (0x2C, S3), (0x28, S2), (0x24, S1), (0x20, S0)];

/// What [`func_80090F70`] is about: the pack in `s3`, where its identity goes in `s2`.
unsafe fn identity_found(m: &mut Mem, ctx: &mut RecompContext) {
    let (sp, pack, to) = (ctx.gpr[SP], ctx.gpr[S3], ctx.gpr[S2]);
    ctx.gpr[T6] = lbu(m, pack, 0x65);
    if ctx.gpr[T6] != 0 {
        call_with(m, ctx, imports::func_80091FD0, &[pack, 0]);
        if ctx.gpr[V0] != 0 {
            return;
        }
    }
    let g = &mut ctx.gpr;
    identity_blocks(m, g, 0x58, [T7, T8, T9, T0]);
    (g[S1], g[S0], g[S6], g[S5], g[S4]) = (1, addu(sp, 0x5A), addu(sp, 0x50), 4, addu(sp, 0x52));
    loop {
        let block = lhu(m, ctx.gpr[S0], 0);
        let wrong = pack_read(m, ctx, pack, block, to);
        ctx.gpr[A0] = to;
        if wrong {
            return;
        }
        call_with(m, ctx, imports::func_80090B24, &[to, addu(sp, 0x52), addu(sp, 0x50)]);
        let g = &mut ctx.gpr;
        (g[T1], g[T2], g[T3]) = (lhu(m, sp, 0x52), lhu(m, to, 0x1C), lhu(m, sp, 0x50));
        if g[T1] == g[T2] {
            g[T4] = lhu(m, to, 0x1E);
            if g[T3] == g[T4] {
                break;
            }
        }
        g[S1] = addu(g[S1], 1);
        g[S0] = addu(g[S0], 2);
        if g[S1] == 4 {
            break;
        }
    }
    let g = &mut ctx.gpr;
    g[S0] = 0;
    if g[S1] == 4 {
        g[V0] = 0xA;
        return;
    }
    g[S4] = addu(sp, 0x58);
    while ctx.gpr[S0] != 4 {
        let g = &mut ctx.gpr;
        g[T5] = sll(g[S0], 1);
        if g[S0] != g[S1] {
            g[T6] = addu(g[S4], g[T5]);
            g[T7] = 1;
            let block = lhu(m, g[T6], 0);
            if pack_write(m, ctx, pack, block, to, 1) {
                return;
            }
        }
        ctx.gpr[S0] = addu(ctx.gpr[S0], 1);
    }
    ctx.gpr[V0] = 0;
}

/// `func_800910D4(pack)` (libultra's `__osGetId`, by shape): what a pack is goes into its record: its
/// identity, the second block or, if its sums ([`func_80090B24`]) aren't right, another copy
/// ([`func_80090F70`]) or a new one ([`func_80090C20`]), to `+0xC`; `+0x4C` its version, `+0x64` its banks, `+0x50`
/// 16 files, `+0x54` 8, where the tables of pages are, and by the banks `+0x58` where they are again, `+0x5C`
/// where the directory is, `+0x60` the first page for files; the label, block 7, at `+0x2C`. 0; 0xB for a kind
/// (`+0x18`, bit 0) of pack that can't be made right; or what went wrong with it.
///
/// Frame (`sp - 0x70`): `s0`, `s1`, `ra` at `+0x14`..`+0x1C`, restored; a new identity at `+0x28`, the one read at
/// `+0x4C`, its sums at `+0x6E`, `+0x6C`. Leaves the callees' registers.
///
/// Domain: the callees'.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_800910D4(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    const SAVED: [(i32, usize); 3] = [(0x1C, RA), (0x18, S1), (0x14, S0)];
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x70i64) as u64);
    let sp = g[SP];
    for (off, r) in SAVED {
        sw(m, sp, off, g[r]);
    }
    pack_told(m, ctx);
    let g = &mut ctx.gpr;
    for (off, r) in SAVED {
        g[r] = lw(m, sp, off);
    }
    g[SP] = addu(sp, 0x70);
}

/// What [`func_800910D4`] is about.
unsafe fn pack_told(m: &mut Mem, ctx: &mut RecompContext) {
    let g = &mut ctx.gpr;
    let (sp, pack) = (g[SP], g[A0]);
    let (new, read) = (addu(sp, 0x28), addu(sp, 0x4C));
    g[T6] = lbu(m, pack, 0x65);
    g[S0] = pack;
    if g[T6] != 0 && bank_chosen(m, ctx, pack, 0) {
        return;
    }
    let wrong = pack_read(m, ctx, pack, 1, read);
    ctx.gpr[A0] = read;
    if wrong {
        return;
    }
    call_with(m, ctx, imports::func_80090B24, &[read, addu(sp, 0x6E), addu(sp, 0x6C)]);
    let g = &mut ctx.gpr;
    (g[T7], g[T8], g[T9]) = (lhu(m, sp, 0x6E), lhu(m, sp, 0x68), lhu(m, sp, 0x6C));
    (g[A1], g[S1]) = (read, read);
    if g[T7] == g[T8] {
        g[T1] = lhu(m, sp, 0x6A);
    }
    if g[T7] != g[T8] || g[T9] != g[T1] {
        call_with(m, ctx, imports::func_80090F70, &[pack, read]);
        let g = &mut ctx.gpr;
        (g[AT], g[V1]) = (0xA, g[V0]);
        if g[V0] == 0xA {
            call_with(m, ctx, imports::func_80090C20, &[pack, read, new]);
            if ctx.gpr[V0] != 0 {
                return;
            }
            ctx.gpr[S1] = new;
        } else if g[V0] != 0 {
            return;
        }
    }
    let g = &mut ctx.gpr;
    let id = g[S1];
    g[T2] = lhu(m, id, 0x18);
    g[T3] = g[T2] & 1;
    if g[T3] == 0 {
        call_with(m, ctx, imports::func_80090C20, &[pack, id, new]);
        let g = &mut ctx.gpr;
        g[T4] = lhu(m, sp, 0x40);
        if g[V0] != 0 {
            return;
        }
        g[T5] = g[T4] & 1;
        g[S1] = new;
        if g[T5] == 0 {
            g[V0] = 0xB;
            return;
        }
    }
    let id = ctx.gpr[S1];
    call_with(m, ctx, imports::func_80092250, &[id, addu(pack, 0xC), 0x20]);
    let g = &mut ctx.gpr;
    g[T6] = lbu(m, id, 0x1B);
    (g[T1], g[T2]) = (0x10, 8);
    sw(m, pack, 0x4C, g[T6]);
    g[T7] = lbu(m, id, 0x1A);
    sw(m, pack, 0x50, 0x10);
    sw(m, pack, 0x54, 8);
    g[V0] = g[T7];
    g[V1] = sll(g[V0], 3);
    g[T8] = sll(g[V0], 1);
    g[T0] = addu(g[V1], 8);
    g[T9] = addu(g[T8], 3);
    g[T3] = addu(g[T0], g[V1]);
    sw(m, pack, 0x60, g[T9]);
    sw(m, pack, 0x58, g[T0]);
    sw(m, pack, 0x5C, g[T3]);
    sb(m, pack, 0x64, g[T7]);
    if !pack_read(m, ctx, pack, 7, addu(pack, 0x2C)) {
        ctx.gpr[V0] = 0;
    }
}

/// `func_80091280(pack)` (libultra's `__osCheckId`, by shape): whether the controller pack is still the
/// one it was: its second block, with the first bank chosen ([`func_80091FD0`]) if another is, read
/// ([`func_80092050`]) and compared to `pack + 0xC` ([`func_80096AD0`]). Each is tried again if it says 2
/// (another pack). 0, or 2 if it is another, or what else went wrong.
///
/// Frame (`sp - 0x48`): `s0`, `ra` at `+0x18`, `+0x1C`, restored; the block at `+0x28`. Leaves the callees'
/// registers.
///
/// Domain: the callees'.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80091280(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x48i64) as u64);
    let sp = g[SP];
    sw(m, sp, 0x1C, g[RA]);
    sw(m, sp, 0x18, g[S0]);
    g[S0] = g[A0];
    same_pack(m, ctx);
    let g = &mut ctx.gpr;
    g[RA] = lw(m, sp, 0x1C);
    g[S0] = lw(m, sp, 0x18);
    g[SP] = addu(sp, 0x48);
}

/// The block `block` of the pack `s*` (its queue and channel at `+4`, `+8`) to `to`; whether it went
/// wrong.
unsafe fn pack_read(m: &mut Mem, ctx: &mut RecompContext, pack: u64, block: u64, to: u64) -> bool {
    let [queue, channel] = [4, 8].map(|k| lw(m, pack, k));
    call_with(m, ctx, imports::func_80092050, &[queue, channel, block, to]);
    ctx.gpr[V0] != 0
}

/// `from` to the block `block` of the pack, `any` 1 if it may be one of the first; whether it went wrong.
unsafe fn pack_write(m: &mut Mem, ctx: &mut RecompContext, pack: u64, block: u64, from: u64, any: u64) -> bool {
    let [queue, channel] = [4, 8].map(|k| lw(m, pack, k));
    sw(m, ctx.gpr[SP], 0x10, any);
    call_with(m, ctx, imports::func_800928F0, &[queue, channel, block, from]);
    ctx.gpr[V0] != 0
}

/// What [`func_80091280`] is about, the pack in `s0`.
unsafe fn same_pack(m: &mut Mem, ctx: &mut RecompContext) {
    let (sp, pack) = (ctx.gpr[SP], ctx.gpr[S0]);
    let block = addu(sp, 0x28);
    ctx.gpr[T6] = lbu(m, pack, 0x65);
    if ctx.gpr[T6] != 0 {
        call_with(m, ctx, imports::func_80091FD0, &[pack, 0]);
        (ctx.gpr[AT], ctx.gpr[V1]) = (2, ctx.gpr[V0]);
        if ctx.gpr[V0] == 2 {
            call_with(m, ctx, imports::func_80091FD0, &[pack, 0]);
            ctx.gpr[V1] = ctx.gpr[V0];
        }
        if ctx.gpr[V0] != 0 {
            return;
        }
    }
    if pack_read(m, ctx, pack, 1, block) {
        (ctx.gpr[AT], ctx.gpr[A2]) = (2, 1);
        if ctx.gpr[V0] != 2 || pack_read(m, ctx, pack, 1, block) {
            return;
        }
    }
    ctx.gpr[AT] = 2;
    call_with(m, ctx, imports::func_80096AD0, &[addu(pack, 0xC), block, 0x20]);
    ctx.gpr[V0] = if ctx.gpr[V0] == 0 { 0 } else { 2 };
}

/// The blocks a pack's identity is in, four times, a halfword each at `sp + at`, in these registers.
fn identity_blocks(m: &mut Mem, g: &mut [u64; 32], at: i32, registers: [usize; 4]) {
    for ((k, r), block) in (0..).zip(registers).zip([1, 3, 4, 6]) {
        g[r] = block;
        sh(m, g[SP], at + 2 * k, block);
    }
}

/// `func_80091354(pack, table, write, bank)` (libultra's `__osPfsRWInode`, by shape): the 256 bytes of a
/// pack's table of pages for a bank, at 8 blocks from `[pack + 0x54]` and once more from
/// `[pack + 0x58]`: read, `write` 0, from those kept if they are this channel's and bank's, else from
/// the first, or, if its sum (byte 1, [`func_80090AB0`] of what follows the first pages) is wrong, from
/// the second, written over the first; or with `write` 1 written to both, the sum made. Kept either
/// way. 0, 3 if neither is right, or what went wrong with the pack.
///
/// QUIRK: another `write` reads the first and never checks it. What goes wrong while the second is
/// read, or the first written over, or while the first copy is written, isn't noticed.
///
/// Frame (`sp - 0x58`): `s0`..`s4`, `ra` at `+0x20`..`+0x34`, restored; what is kept over the callees at
/// `+0x3C`, the first page used at `+0x48`; the arguments but `pack` in their home slots. Leaves the
/// callees' registers.
///
/// Domain: `table` 256 bytes in RDRAM; the callees'.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80091354(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    const SAVED: [(i32, usize); 6] = [(0x34, RA), (0x30, S4), (0x2C, S3), (0x28, S2), (0x24, S1), (0x20, S0)];
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x58i64) as u64);
    let sp = g[SP];
    for (off, r) in SAVED.into_iter().chain([(0x5C, A1), (0x60, A2), (0x64, A3)]) {
        sw(m, sp, off, g[r]);
    }
    (g[S4], g[S2]) = (g[A2] & 0xFF, g[A0]);
    pages_moved(m, ctx);
    let g = &mut ctx.gpr;
    for (off, r) in SAVED {
        g[r] = lw(m, sp, off);
    }
    g[SP] = addu(sp, 0x58);
}

/// What [`func_80091354`] is about: `write` in `s4`, the pack in `s2`, the rest in its frame.
unsafe fn pages_moved(m: &mut Mem, ctx: &mut RecompContext) {
    let g = &mut ctx.gpr;
    let (sp, pack, write) = (g[SP], g[S2], g[S4]);
    if write == 0 {
        (g[T7], g[T8], g[T9]) = (lbu(m, li(PAGES_BANK), 0), lbu(m, sp, 0x67), li(0x800A_0000));
        if g[T7] == g[T8] {
            (g[T9], g[T0], g[A0]) = (lw(m, li(PAGES_OF), 0), lw(m, pack, 8), li(PAGES_KEPT));
            if g[T9] == g[T0] {
                g[A2] = 0x100;
                call(imports::func_80092250, m, ctx);
                ctx.gpr[V0] = 0;
                return;
            }
        }
    }
    g[T1] = lbu(m, pack, 0x65);
    g[A0] = pack;
    if g[T1] != 0 && bank_chosen(m, ctx, pack, 0) {
        return;
    }
    let g = &mut ctx.gpr;
    (g[V1], g[V0], g[T2]) = (lbu(m, sp, 0x67), 1, 1);
    if g[V1] == 0 {
        g[T3] = lw(m, pack, 0x60);
        sw(m, sp, 0x48, g[T3]);
    } else {
        sw(m, sp, 0x48, 1);
    }
    g[T5] = lw(m, sp, 0x48);
    if write == 1 {
        g[T4] = lw(m, sp, 0x5C);
        g[T7] = sll(subu(0, g[T5]), 1);
        g[T6] = sll(g[T5], 1);
        sw(m, sp, 0x3C, g[V1]);
        let (from, bytes) = (addu(g[T4], g[T6]), addu(g[T7], 0x100));
        call_with(m, ctx, imports::func_80090AB0, &[from, bytes]);
        let g = &mut ctx.gpr;
        (g[T8], g[V1]) = (lw(m, sp, 0x5C), lw(m, sp, 0x3C));
        sb(m, g[T8], 1, g[V0]);
    }
    let g = &mut ctx.gpr;
    (g[S0], g[S1], g[S3]) = (0, lw(m, sp, 0x5C), sll(g[V1], 3));
    loop {
        let to = ctx.gpr[S1];
        ctx.gpr[V0] = 1;
        if write != 1 {
            let block = pages_block(m, ctx, 0x54, [T6, T5, T7]);
            pack_read(m, ctx, pack, block, to);
        } else {
            let block = pages_block(m, ctx, 0x54, [T9, T0, T1]);
            pack_write(m, ctx, pack, block, to, 0);
            let block = pages_block(m, ctx, 0x58, [T2, T3, T4]);
            pack_write(m, ctx, pack, block, to, 0);
        }
        let g = &mut ctx.gpr;
        g[V1] = g[V0];
        g[S0] = addu(g[S0], 1);
        if g[V0] != 0 {
            return;
        }
        g[AT] = slt(g[S0], 8);
        g[S1] = addu(g[S1], 0x20);
        if g[AT] == 0 {
            break;
        }
    }
    let g = &mut ctx.gpr;
    g[T9] = lw(m, sp, 0x48);
    if write == 0 && pages_wrong(m, ctx) {
        ctx.gpr[V0] = 3;
        return;
    }
    let g = &mut ctx.gpr;
    g[T3] = lbu(m, sp, 0x67);
    sb(m, li(PAGES_BANK), 0, g[T3]);
    let table = lw(m, sp, 0x5C);
    g[AT] = li(0x800A_0000);
    call_with(m, ctx, imports::func_80092250, &[table, li(PAGES_KEPT), 0x100]);
    let g = &mut ctx.gpr;
    (g[T6], g[AT], g[V0]) = (lw(m, pack, 8), li(0x800A_0000), 0);
    sw(m, li(PAGES_OF), 0, g[T6]);
}

/// The block `s0` of the bank's table (`s3` its first) at `[pack + off]`, a halfword, by the registers
/// given.
fn pages_block(m: &Mem, ctx: &mut RecompContext, off: i32, [first, bank, block]: [usize; 3]) -> u64 {
    let g = &mut ctx.gpr;
    g[first] = lw(m, g[S2], off);
    g[bank] = addu(g[first], g[S3]);
    g[block] = addu(g[bank], g[S0]) & 0xFFFF;
    g[block]
}

/// Whether the table read has the wrong sum, and the second one too; else, if it is the second that is
/// right, it is written over the first.
unsafe fn pages_wrong(m: &mut Mem, ctx: &mut RecompContext) -> bool {
    let g = &mut ctx.gpr;
    let (sp, pack) = (g[SP], g[S2]);
    g[T8] = lw(m, sp, 0x5C);
    g[T1] = sll(subu(0, g[T9]), 1);
    g[T0] = sll(g[T9], 1);
    let bytes = addu(g[T1], 0x100);
    g[S4] = addu(g[T8], g[T0]);
    let from = g[S4];
    sw(m, sp, 0x3C, bytes);
    call_with(m, ctx, imports::func_80090AB0, &[from, bytes]);
    let g = &mut ctx.gpr;
    (g[T3], g[T2], g[S0]) = (lw(m, sp, 0x5C), g[V0] & 0xFF, 0);
    (g[T4], g[S1]) = (lbu(m, g[T3], 1), g[T3]);
    if g[T2] == g[T4] {
        return false;
    }
    while (ctx.gpr[S0] as i64) < 8 {
        let block = pages_block(m, ctx, 0x58, [T6, T5, T7]);
        let to = ctx.gpr[S1];
        pack_read(m, ctx, pack, block, to);
        let g = &mut ctx.gpr;
        g[S0] = addu(g[S0], 1);
        g[AT] = slt(g[S0], 8);
        g[S1] = addu(g[S1], 0x20);
    }
    let bytes = lw(m, sp, 0x3C);
    call_with(m, ctx, imports::func_80090AB0, &[from, bytes]);
    let g = &mut ctx.gpr;
    (g[T0], g[T8], g[S0]) = (lw(m, sp, 0x5C), g[V0] & 0xFF, 0);
    (g[T9], g[S1]) = (lbu(m, g[T0], 1), lw(m, sp, 0x5C));
    if g[T8] != g[T9] {
        return true;
    }
    while ctx.gpr[S0] != 8 {
        let block = pages_block(m, ctx, 0x54, [T1, T2, T4]);
        let to = ctx.gpr[S1];
        pack_write(m, ctx, pack, block, to, 0);
        let g = &mut ctx.gpr;
        g[S0] = addu(g[S0], 1);
        g[AT] = 8;
        g[S1] = addu(g[S1], 0x20);
    }
    false
}

/// `func_80091630(pack)` (libultra's `osPfsChecker`, by shape): the pack's directory and tables of pages are made
/// whole. Every file whose chain of pages does not lead to its end (page 1), or whose pages another also has, is
/// taken off; then every bank's table is written anew with only the pages the files left have, all others free
/// (3). Bit 1 of `[pack]` is set if a file was taken off, cleared if not. Returns 0 or the error.
///
/// A pack changed since ([`func_80091280`] returns 2) is first known again ([`func_800910D4`]).
///
/// Frame (`sp - 0x4C8`): `s0`..`s7`, `fp`, `ra` at `+0x20`..`+0x44`, restored; the files taken off `+0x74`, the
/// pages' counts from `+0x78` ([`func_80091B68`]'s), the files' first pages from `+0x27C`, an entry `+0x29C`, a
/// bank's table from `+0x2BC`, the new one from `+0x3BC`, the page a chain is at `+0x4BC`. Leaves the callees'
/// registers.
///
/// QUIRK: in a chain's check the bank last read is remembered with its error: one of a wrong table (3) is taken
/// for good. A chain that goes back to an earlier bank is cut there: that bank's table is written already, with
/// the pages free.
///
/// Domain: the callees'; at most 16 files (the frame).
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80091630(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x4C8i64) as u64);
    let sp = g[SP];
    const KEPT: [(i32, usize); 10] = [(0x44, RA), (0x20, S0), (0x24, S1), (0x28, S2), (0x2C, S3), (0x30, S4), (0x34, S5), (0x38, S6), (0x3C, S7), (0x40, FP)];
    for (off, r) in KEPT {
        sw(m, sp, off, g[r]);
    }
    g[S3] = g[A0];
    sw(m, sp, 0x74, 0);
    g[FP] = 0xFE;
    call(imports::func_80091280, m, ctx);
    let g = &mut ctx.gpr;
    let pack = g[S3];
    g[AT] = 2;
    g[S7] = g[V0];
    if g[V0] == g[AT] {
        call_with(m, ctx, imports::func_800910D4, &[pack]);
        ctx.gpr[S7] = ctx.gpr[V0];
    }
    let g = &mut ctx.gpr;
    g[A0] = pack;
    if g[V0] == 0 {
        pack_made_whole(m, ctx);
    } else {
        g[V0] = g[S7];
    }
    let g = &mut ctx.gpr;
    for (off, r) in KEPT {
        g[r] = lw(m, sp, off);
    }
    g[SP] = addu(sp, 0x4C8);
}

unsafe fn pack_made_whole(m: &mut Mem, ctx: &mut RecompContext) {
    let g = &mut ctx.gpr;
    let (sp, pack) = (g[SP], g[S3]);
    g[A1] = addu(sp, 0x78);
    call(imports::func_80091B68, m, ctx);
    if ctx.gpr[V0] != 0 || !files_checked(m, ctx) || !firsts_kept(m, ctx) || !tables_made(m, ctx) {
        return;
    }
    let g = &mut ctx.gpr;
    g[T7] = lw(m, sp, 0x74);
    g[V0] = 0;
    if g[T7] == 0 {
        g[T1] = lw(m, pack, 0);
        g[AT] = (-3i64) as u64;
        g[T4] = g[T1] & g[AT];
        sw(m, pack, 0, g[T4]);
    } else {
        g[T9] = lw(m, pack, 0);
        g[T2] = g[T9] | 2;
        sw(m, pack, 0, g[T2]);
    }
}

/// Entry `s4` of the directory is read into `sp + 0x29C`.
unsafe fn entry_checked(m: &mut Mem, ctx: &mut RecompContext, block: usize) {
    let g = &mut ctx.gpr;
    let pack = g[S3];
    // (`a2` from the directory's first block, already in the caller's register.)
    g[A0] = lw(m, pack, 4);
    g[A1] = lw(m, pack, 8);
    g[block] = g[A2] & 0xFFFF;
    g[A2] = g[block];
    g[A3] = addu(g[SP], 0x29C);
    call(imports::func_80092050, m, ctx);
}

/// Every file's chain; those wrong are taken off. False at an error (`v0`).
unsafe fn files_checked(m: &mut Mem, ctx: &mut RecompContext) -> bool {
    let g = &mut ctx.gpr;
    let (sp, pack) = (g[SP], g[S3]);
    g[V0] = lw(m, pack, 0x50);
    g[S4] = 0;
    g[S5] = addu(sp, 0x2BC);
    g[S2] = addu(sp, 0x4BC);
    if g[V0] as i64 <= 0 {
        return true;
    }
    loop {
        let g = &mut ctx.gpr;
        g[T6] = lw(m, pack, 0x5C);
        g[A2] = addu(g[T6], g[S4]);
        entry_checked(m, ctx, T7);
        let g = &mut ctx.gpr;
        g[S7] = g[V0];
        if g[V0] != 0 {
            return false;
        }
        g[V0] = lhu(m, sp, 0x2A0);
        g[T8] = lw(m, sp, 0x29C);
        if (g[V0] != 0 || g[T8] != 0) && (!chain_checked(m, ctx) || !file_kept(m, ctx)) {
            return false;
        }
        let g = &mut ctx.gpr;
        g[V0] = lw(m, pack, 0x50);
        g[S4] = addu(g[S4], 1);
        g[AT] = slt(g[S4], g[V0]);
        if g[AT] == 0 {
            g[S4] = 0;
            return true;
        }
    }
}

/// The file's chain of pages is gone along. `a0` ends 0 if each is had once; the page at the end at
/// `sp + 0x4BC`. False at an error (`v0`).
unsafe fn chain_checked(m: &mut Mem, ctx: &mut RecompContext) -> bool {
    let g = &mut ctx.gpr;
    let (sp, pack, page) = (g[SP], g[S3], g[S2]);
    g[T9] = lw(m, sp, 0x29C);
    if g[V0] != 0 {
        g[T1] = addu(sp, 0x2A2);
    }
    if g[V0] == 0 || g[T9] == 0 {
        g[A0] = u64::MAX;
        return true;
    }
    g[AT] = lhu(m, g[T1], 0);
    (g[A0], g[S0]) = (0, 0);
    sh(m, page, 0, g[AT]);
    g[T5] = lw(m, pack, 0x60);
    g[T4] = lhu(m, sp, 0x4BC);
    g[S6] = 0xFF;
    g[T6] = lbu(m, sp, 0x4BC);
    g[AT] = slt(g[T4], g[T5]);
    if g[AT] != 0 {
        return true;
    }
    g[T7] = lbu(m, pack, 0x64);
    g[T8] = lbu(m, sp, 0x4BD);
    g[AT] = slt(g[T6], g[T7]);
    if g[AT] == 0 {
        return true;
    }
    g[AT] = slt(g[T8], 0x80);
    if g[T8] as i64 <= 0 {
        return true;
    }
    g[S1] = g[S6];
    if g[AT] == 0 {
        return true;
    }
    loop {
        let g = &mut ctx.gpr;
        g[T9] = lbu(m, sp, 0x4BC);
        g[S6] = g[T9];
        if g[T9] != g[S1] {
            g[S1] = g[T9];
            if g[T9] != g[FP] {
                let args = [pack, g[S5], 0, g[T9] & 0xFF];
                call_with(m, ctx, imports::func_80091354, &args);
                let g = &mut ctx.gpr;
                g[S7] = g[V0];
                g[FP] = g[S6] & 0xFF;
            }
            let g = &mut ctx.gpr;
            if g[S7] != 0 && g[S7] != 3 {
                g[AT] = 3;
                g[V0] = g[S7];
                return false;
            }
        }
        let g = &mut ctx.gpr;
        g[AT] = lhu(m, page, 0);
        g[A0] = pack;
        g[A2] = addu(sp, 0x78);
        sh(m, sp, 4, g[AT]);
        g[A1] = lw(m, sp, 4);
        call(imports::func_80091E34, m, ctx);
        let g = &mut ctx.gpr;
        g[A0] = subu(g[V0], g[S0]);
        g[T3] = lbu(m, sp, 0x4BD);
        if g[A0] != 0 {
            return true;
        }
        g[T4] = sll(g[T3], 1);
        g[T5] = addu(g[S5], g[T4]);
        g[AT] = lhu(m, g[T5], 0);
        g[S0] = 1;
        sh(m, page, 0, g[AT]);
        g[T9] = lw(m, pack, 0x60);
        g[T8] = lhu(m, sp, 0x4BC);
        g[T3] = lbu(m, sp, 0x4BD);
        g[T2] = lbu(m, sp, 0x4BC);
        g[AT] = slt(g[T8], g[T9]);
        if g[AT] != 0 {
            return true;
        }
        g[T1] = lbu(m, pack, 0x64);
        g[AT] = slt(g[T2], g[T1]);
        if g[AT] == 0 {
            return true;
        }
        g[AT] = slt(g[T3], 0x80);
        if g[T3] as i64 <= 0 || g[AT] == 0 {
            return true;
        }
    }
}

/// A file whose chain is wrong or does not end with page 1 is taken off: its entry is cleared. False at an error
/// (`v0`).
unsafe fn file_kept(m: &mut Mem, ctx: &mut RecompContext) -> bool {
    let g = &mut ctx.gpr;
    let (sp, pack) = (g[SP], g[S3]);
    g[T4] = lhu(m, sp, 0x4BC);
    let kept = g[A0] == 0 && g[T4] == 1;
    g[A0] = addu(sp, 0x29C);
    if kept {
        return true;
    }
    g[A1] = 0x20;
    call(imports::func_80092850, m, ctx);
    ctx.gpr[T6] = lbu(m, pack, 0x65);
    if ctx.gpr[T6] != 0 && bank_chosen(m, ctx, pack, 0) {
        return false;
    }
    let g = &mut ctx.gpr;
    g[T5] = lw(m, pack, 0x5C);
    g[A0] = lw(m, pack, 4);
    g[A1] = lw(m, pack, 8);
    g[A2] = addu(g[T5], g[S4]);
    g[T7] = g[A2] & 0xFFFF;
    g[A2] = g[T7];
    sw(m, sp, 0x10, 0);
    g[A3] = addu(sp, 0x29C);
    call(imports::func_800928F0, m, ctx);
    let g = &mut ctx.gpr;
    g[T8] = lw(m, sp, 0x74);
    if g[V0] != 0 {
        return false;
    }
    g[T9] = addu(g[T8], 1);
    sw(m, sp, 0x74, g[T9]);
    true
}

/// The first pages of the files left are kept from `sp + 0x27C`; 0 where there is none. False at an error (`v0`).
unsafe fn firsts_kept(m: &mut Mem, ctx: &mut RecompContext) -> bool {
    let g = &mut ctx.gpr;
    let (sp, pack) = (g[SP], g[S3]);
    g[S5] = addu(sp, 0x2BC);
    if g[V0] as i64 <= 0 {
        return true;
    }
    loop {
        let g = &mut ctx.gpr;
        g[T2] = lw(m, pack, 0x5C);
        g[A2] = addu(g[T2], g[S4]);
        entry_checked(m, ctx, T1);
        let g = &mut ctx.gpr;
        g[T6] = lhu(m, sp, 0x2A0);
        if g[V0] != 0 {
            return false;
        }
        g[T3] = sll(g[S4], 1);
        g[T4] = addu(sp, 0x27C);
        g[A0] = addu(g[T3], g[T4]);
        let mut first = 0;
        if g[T6] != 0 {
            g[T5] = lw(m, sp, 0x29C);
            g[T7] = lhu(m, sp, 0x2A2);
            if g[T5] != 0 {
                g[T8] = lhu(m, pack, 0x62);
                if slt(g[T7], g[T8]) == 0 {
                    first = g[T7];
                }
            }
        }
        sh(m, g[A0], 0, first);
        g[T9] = lw(m, pack, 0x50);
        g[S4] = addu(g[S4], 1);
        g[AT] = slt(g[S4], g[T9]);
        if g[AT] == 0 {
            return true;
        }
    }
}

/// Every bank's table is read, made anew and written. False at an error (`v0`).
unsafe fn tables_made(m: &mut Mem, ctx: &mut RecompContext) -> bool {
    let g = &mut ctx.gpr;
    let (sp, pack) = (g[SP], g[S3]);
    g[T2] = lbu(m, pack, 0x64);
    g[S6] = 0;
    g[FP] = 3;
    g[S2] = addu(sp, 0x3BC);
    if g[T2] as i64 <= 0 {
        return true;
    }
    g[S0] = addu(sp, 0x60);
    loop {
        let g = &mut ctx.gpr;
        let args = [pack, g[S5], 0, g[S6] & 0xFF];
        call_with(m, ctx, imports::func_80091354, &args);
        let g = &mut ctx.gpr;
        g[T0] = addu(sp, 0x4BC);
        if g[V0] != 0 && g[V0] != 3 {
            return false;
        }
        g[S1] = g[S6];
        table_begun(m, g);
        // The files' pages in this bank.
        g[A1] = g[S2];
        g[T7] = lw(m, pack, 0x50);
        g[S4] = 0;
        g[A2] = 1;
        g[A3] = g[S6] & 0xFF;
        if g[T7] as i64 > 0 {
            g[A0] = addu(sp, 0x27C);
            loop {
                file_pages(m, g);
                g[T6] = lw(m, pack, 0x50);
                g[S4] = addu(g[S4], 1);
                g[A0] = addu(g[A0], 2);
                g[AT] = slt(g[S4], g[T6]);
                if g[AT] == 0 {
                    break;
                }
            }
        }
        g[A0] = pack;
        call(imports::func_80091354, m, ctx);
        let g = &mut ctx.gpr;
        if g[V0] != 0 {
            return false;
        }
        g[T5] = lbu(m, pack, 0x64);
        g[S6] = addu(g[S6], 1);
        g[T8] = g[S6] & 0xFF;
        g[AT] = slt(g[T8], g[T5]);
        g[S6] = g[T8];
        if g[AT] == 0 {
            return true;
        }
    }
}

/// The new table: the pages before the files' as they were (in a bank after the first only one), all others free.
fn table_begun(m: &mut Mem, g: &mut [u64; 32]) {
    g[S4] = 0;
    g[A1] = if g[S6] as i64 <= 0 { lw(m, g[S3], 0x60) } else { 1 };
    g[A3] = g[A1] & 3;
    if g[A1] as i64 > 0 {
        g[A0] = g[A3];
        g[A2] = 0;
        (g[V1], g[V0]) = (g[S2], g[S5]);
        while g[S4] != g[A3] {
            g[T1] = lhu(m, g[V0], 0);
            g[S4] = addu(g[S4], 1);
            g[V1] = addu(g[V1], 2);
            g[V0] = addu(g[V0], 2);
            sh(m, g[V1], -2, g[T1]);
        }
        g[A2] = sll(g[S4], 1);
        while g[S4] != g[A1] {
            for (r, off) in [(T4, 2), (T6, 4), (T5, 6), (T3, 0)] {
                g[r] = lhu(m, g[V0], off);
            }
            g[S4] = addu(g[S4], 4);
            g[V1] = addu(g[V1], 8);
            g[V0] = addu(g[V0], 8);
            for (r, off) in [(T4, -6), (T6, -4), (T5, -2), (T3, -8)] {
                sh(m, g[V1], off, g[r]);
            }
        }
    }
    g[AT] = slt(g[S4], 0x80);
    if g[AT] != 0 {
        g[T8] = sll(g[S4], 1);
        g[V1] = addu(g[S2], g[T8]);
        loop {
            g[V1] = addu(g[V1], 2);
            g[AT] = sltu(g[V1], g[T0]);
            sh(m, g[V1], -2, g[FP]);
            if g[AT] == 0 {
                break;
            }
        }
    }
}

/// The pages of the file whose next one is at `a0`, as long as they are in the bank `s1`, go into the new table;
/// at `a0` the one after them is left.
fn file_pages(m: &mut Mem, g: &mut [u64; 32]) {
    g[T9] = lbu(m, g[A0], 0);
    if g[S1] != g[T9] {
        return;
    }
    g[T2] = lhu(m, g[A0], 0);
    g[T1] = lhu(m, g[S3], 0x62);
    g[AT] = slt(g[T2], g[T1]);
    while g[AT] == 0 {
        g[V1] = lbu(m, g[A0], 1);
        g[V0] = sll(g[V1], 1);
        g[T3] = addu(g[S5], g[V0]);
        let next = lhu(m, g[T3], 0);
        g[T5] = addu(g[S2], g[V0]);
        sh(m, g[S0], 0, next);
        sh(m, g[T5], 0, next);
        g[AT] = lhu(m, g[S0], 0);
        sh(m, g[A0], 0, g[AT]);
        g[T1] = lbu(m, g[A0], 0);
        if g[S1] != g[T1] {
            return;
        }
        g[T3] = lhu(m, g[S3], 0x62);
        g[T4] = g[AT] & 0xFFFF;
        g[AT] = slt(g[T4], g[T3]);
    }
}

/// `func_80091B68(pack, cache)` (libultra's `corrupted_init`, by shape, of `osPfsChecker`): which banks'
/// pages go on in which: for each of 256 groups of 4 pages (32 to a bank, `cache + 0x101`), a bit for each other
/// bank that has a page followed by one of them. No bank's table is at `cache` yet (`+0x100`, 0xFF). The
/// tables ([`func_80091354`]) are read one after the other; one that is wrong (3) counts as it is. 0, or
/// what else went wrong with the pack.
///
/// Frame (`sp - 0x168`): `s0`..`fp`, `ra` at `+0x18`..`+0x3C`, restored; a table at `+0x58`, a page at `+0x158`.
/// Leaves the callee's registers and the scratch registers as the C does.
///
/// Domain: the callee's; a first page `[pack + 0x60]` that isn't negative.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80091B68(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    const SAVED: [(i32, usize); 10] = [(0x24, S3), (0x28, S4), (0x3C, RA), (0x38, FP), (0x34, S7), (0x30, S6), (0x2C, S5), (0x20, S2), (0x1C, S1), (0x18, S0)];
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x168i64) as u64);
    let sp = g[SP];
    for (off, r) in SAVED {
        sw(m, sp, off, g[r]);
    }
    (g[S3], g[S4]) = (g[A0], g[A1]);
    pages_linked(m, ctx);
    let g = &mut ctx.gpr;
    for (off, r) in SAVED {
        g[r] = lw(m, sp, off);
    }
    g[SP] = addu(sp, 0x168);
}

/// What [`func_80091B68`] is about: the pack in `s3`, the cache in `s4`.
unsafe fn pages_linked(m: &mut Mem, ctx: &mut RecompContext) {
    let g = &mut ctx.gpr;
    let (sp, pack, cache) = (g[SP], g[S3], g[S4]);
    let table = addu(sp, 0x58);
    for k in 0..0x100 {
        sb(m, cache, 0x101 + k, 0);
    }
    (g[A0], g[V0], g[V1]) = (0x100, 0x100, addu(cache, 0x100));
    g[T6] = 0xFF;
    sb(m, cache, 0x100, 0xFF);
    g[T7] = lbu(m, pack, 0x64);
    (g[S0], g[S7], g[FP]) = (0, 0, 0x80);
    if g[T7] != 0 {
        (g[S2], g[S5], g[S6]) = (addu(sp, 0x158), table, addu(sp, 0x15A));
        loop {
            let g = &mut ctx.gpr;
            let bank = g[S0];
            g[S1] = if bank == 0 { lw(m, pack, 0x60) } else { 1 };
            call_with(m, ctx, imports::func_80091354, &[pack, table, 0, bank]);
            let g = &mut ctx.gpr;
            g[AT] = 3;
            if g[V0] != 0 && g[V0] != g[AT] {
                return;
            }
            g[AT] = slt(g[S1], 0x80);
            g[V0] = g[S1];
            if g[AT] != 0 {
                g[V1] = subu(0x80, g[S1]);
                g[T8] = g[V1] & 1;
                g[T9] = sll(g[S1], 1);
                if g[T8] != 0 {
                    g[T0] = addu(table, g[T9]);
                    let next = lhu(m, g[T0], 0);
                    page_linked(m, g, next, [T4, T3, T5, T6, T7, T8, T9, T1, T0, T2]);
                    g[V0] = addu(g[S1], 1);
                }
                g[T6] = sll(g[V0], 1);
                if g[V0] != 0x80 {
                    g[A1] = addu(table, g[T6]);
                    g[A0] = addu(g[A1], 2);
                    loop {
                        let next = lhu(m, g[A1], 0);
                        page_linked(m, g, next, [T9, T7, T2, T0, T1, T3, T4, T6, T5, T8]);
                        let next = lhu(m, g[A0], 0);
                        page_linked(m, g, next, [T1, T3, T4, T8, T5, T6, T7, T9, T0, T2]);
                        g[A0] = addu(g[A0], 4);
                        g[A1] = addu(g[A1], 4);
                        if g[A0] == g[S6] {
                            break;
                        }
                    }
                }
            }
            g[T4] = lbu(m, pack, 0x64);
            g[S0] = addu(bank, 1) & 0xFF;
            g[AT] = slt(g[S0], g[T4]);
            g[S7] = g[S0];
            if g[AT] == 0 {
                break;
            }
        }
    }
    ctx.gpr[V0] = 0;
}

/// The page `next` that follows one of the bank `s0`: if it is one for files and of another bank, its
/// group ([`func_80091B68`]) has the bit of `s0`'s. The C's registers for what it looks at, in its order; the
/// bit goes to the second and the group's bits to the first again.
fn page_linked(m: &mut Mem, g: &mut [u64; 32], next: u64, registers: [usize; 10]) {
    let [first, page, bank, low, quarter, seven, part, had, own, one] = registers;
    let (sp, pack, cache) = (g[SP], g[S3], g[S4]);
    sh(m, sp, 0x158, next);
    (g[first], g[page], g[bank]) = (lw(m, pack, 0x60), lhu(m, sp, 0x158), lbu(m, sp, 0x158));
    if slt(g[page], g[first]) != 0 {
        return;
    }
    g[low] = lbu(m, sp, 0x159);
    if g[S0] == g[bank] {
        return;
    }
    g[quarter] = sra(g[low], 2);
    g[seven] = g[bank] & 7;
    g[part] = sll(g[seven], 5);
    g[V1] = addu(g[quarter], g[part]);
    g[V0] = addu(cache, g[V1]);
    g[had] = lbu(m, g[V0], 0x101);
    g[own] = g[S0] & 7;
    g[one] = 1;
    g[page] = sllv(1, g[own]);
    g[first] = g[had] | g[page];
    sb(m, g[V0], 0x101, g[first]);
}

/// `func_80091E34(pack, page, cache)` (libultra's `corrupted`, by shape, of `osPfsChecker`): how many
/// pages are followed by `page` (a bank and a page, the upper halfword of the argument), 2 if two or more:
/// looked for in the bank's own table and those that go on in its group of pages ([`func_80091B68`]), read
/// to `cache` ([`func_80091354`]) if another is there (`+0x100`), a wrong one (3) as it is. Or what else went
/// wrong with the pack.
///
/// Frame (`sp - 0x38`): `s0`..`s6`, `ra` at `+0x18`..`+0x34`, restored; `page` in its home slot. Leaves the callee's
/// registers and the scratch registers as the C does.
///
/// Domain: the callee's; a first page `[pack + 0x60]` that isn't negative.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80091E34(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    const SAVED: [(i32, usize); 8] = [(0x28, S4), (0x34, RA), (0x30, S6), (0x2C, S5), (0x24, S3), (0x20, S2), (0x1C, S1), (0x18, S0)];
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x38i64) as u64);
    let sp = g[SP];
    for (off, r) in [(0x3C, A1)].into_iter().chain(SAVED) {
        sw(m, sp, off, g[r]);
    }
    followed(m, ctx);
    let g = &mut ctx.gpr;
    for (off, r) in SAVED {
        g[r] = lw(m, sp, off);
    }
    g[SP] = addu(sp, 0x38);
}

/// What [`func_80091E34`] is about.
unsafe fn followed(m: &mut Mem, ctx: &mut RecompContext) {
    let g = &mut ctx.gpr;
    let (sp, pack, cache) = (g[SP], g[A0], g[A2]);
    (g[T8], g[T6], g[T1]) = (lbu(m, sp, 0x3C), lbu(m, sp, 0x3D), lbu(m, pack, 0x64));
    g[T7] = sra(g[T6], 2);
    g[T9] = g[T8] & 7;
    g[T0] = sll(g[T9], 5);
    (g[S0], g[S2], g[S3], g[S4]) = (0, 0, cache, pack);
    g[S6] = addu(g[T7], g[T0]);
    if g[T1] != 0 {
        (g[V0], g[S5]) = (0, 3);
        loop {
            let g = &mut ctx.gpr;
            let bank = g[S2];
            g[T2] = lbu(m, sp, 0x3C);
            g[S1] = if bank == 0 { lw(m, pack, 0x60) } else { 1 };
            g[T3] = addu(cache, g[S6]);
            let mut looks = true;
            if g[T2] != bank {
                g[T4] = lbu(m, g[T3], 0x101);
                g[T5] = bank & 7;
                g[T6] = 1;
                g[T8] = sllv(1, g[T5]);
                g[T9] = g[T4] & g[T8];
                looks = g[T9] != 0;
            }
            if looks {
                g[T7] = lbu(m, cache, 0x100);
                (g[A0], g[A1], g[A2]) = (pack, cache, 0);
                if g[T7] != bank {
                    g[A3] = bank;
                    call(imports::func_80091354, m, ctx);
                    if ctx.gpr[V0] != 0 && ctx.gpr[V0] != 3 {
                        return;
                    }
                    sb(m, cache, 0x100, bank);
                }
                let g = &mut ctx.gpr;
                follows_counted(m, g, cache);
                g[AT] = slt(g[S0], 2);
                if g[AT] == 0 {
                    g[V0] = 2;
                    return;
                }
            }
            let g = &mut ctx.gpr;
            g[T3] = lbu(m, pack, 0x64);
            g[V0] = addu(bank, 1) & 0xFF;
            g[AT] = slt(g[V0], g[T3]);
            g[S2] = g[V0];
            if g[AT] == 0 {
                break;
            }
        }
    }
    ctx.gpr[V0] = ctx.gpr[S0];
}

/// The pages of the table at `cache` from `s1` on that are followed by the page of
/// [`func_80091E34`], counted in `s0` up to 2.
fn follows_counted(m: &Mem, g: &mut [u64; 32], cache: u64) {
    let sp = g[SP];
    // (Two found end it all: less than two are here.)
    g[V0] = sll(g[S1], 1);
    if slt(g[S1], 0x80) == 0 {
        return;
    }
    g[V1] = addu(cache, g[V0]);
    loop {
        g[T0] = lhu(m, sp, 0x3C);
        g[T1] = lhu(m, g[V1], 0);
        (g[V0], g[V1]) = (addu(g[V0], 2), addu(g[V1], 2));
        if g[T0] == g[T1] {
            g[S0] = addu(g[S0], 1);
        }
        if slt(g[S0], 2) == 0 || slt(g[V0], 0x100) == 0 {
            return;
        }
    }
}

/// `func_80091FD0(pack, bank)` (libultra's `__osPfsSelectBank`, by shape): a controller's pack is
/// switched to a bank: 32 bytes of it are written to block `0x400` ([`func_800928F0`]). If that
/// returned 0 the byte `[pack + 0x65]` is the bank. Returns what it did.
///
/// Frame (`sp - 0x58`): a 0 for the callee at `+0x10`; `s0`, `ra` at `+0x20`, `+0x24`, restored; the
/// bytes at `+0x38`; the arguments in their home slots. Leaves the callee's registers, `v1` the
/// result.
///
/// Domain: the callee's.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80091FD0(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x58i64) as u64);
    let sp = g[SP];
    sw(m, sp, 0x20, g[S0]);
    g[S0] = g[A1] & 0xFF;
    sw(m, sp, 0x24, g[RA]);
    sw(m, sp, 0x58, g[A0]);
    sw(m, sp, 0x5C, g[A1]);
    for k in 0..0x20 {
        sb(m, sp, 0x38 + k, g[S0]);
    }
    (g[V0], g[V1]) = (addu(sp, 0x58), addu(sp, 0x58));
    g[T6] = lw(m, sp, 0x58);
    let [mq, channel] = [4, 8].map(|off| lw(m, g[T6], off));
    sw(m, sp, 0x10, 0);
    call_with(m, ctx, imports::func_800928F0, &[mq, channel, 0x400, addu(sp, 0x38)]);
    let g = &mut ctx.gpr;
    g[V1] = g[V0];
    if g[V0] == 0 {
        g[T7] = lw(m, sp, 0x58);
        sb(m, g[T7], 0x65, g[S0]);
    }
    g[RA] = lw(m, sp, 0x24);
    g[S0] = lw(m, sp, 0x20);
    g[SP] = addu(sp, 0x58);
}

/// `func_80092050(mq, channel, block, to)` (libultra's `__osContRamRead`, by shape): 32 bytes of a
/// controller's pack, block `block` (a halfword), are read to `to`. With the serial interface
/// to itself: the record ([`pack_record`], the read command 2) gets the block and its checksum
/// ([`func_80093A90`]), goes to the PIF, and its answer is fetched ([`pack_answered`]) until it
/// is good: its checksum that of the bytes ([`func_80093B60`]). Returns 0, 1 (no answer), 4 (never
/// a good checksum) or what [`func_80090880`] says.
///
/// QUIRK: once a checksum was bad and the status was asked for ([`func_80090880`]) the PIF has that
/// request, not this one, and it is only fetched again: it doesn't get good, but by chance, and
/// the result is 4.
///
/// Frame (`sp - 0x38`): `s0`..`s6`, `ra` at `+0x18`..`+0x34`, restored; `block`, `to` in their home
/// slots. Leaves the callees' registers and the C's own.
///
/// Domain: the callees' (`mq` holds enough messages); a channel within the 64 bytes.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80092050(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    const SAVED: [(i32, usize); 8] = [(0x30, S6), (0x34, RA), (0x2C, S5), (0x28, S4), (0x24, S3), (0x20, S2), (0x18, S0), (0x1C, S1)];
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x38i64) as u64);
    let sp = g[SP];
    for (off, r) in SAVED {
        sw(m, sp, off, g[r]);
    }
    sw(m, sp, 0x40, g[A2]);
    sw(m, sp, 0x44, g[A3]);
    g[S6] = li(PACK_RAM);
    (g[S2], g[S4], g[S5], g[S0], g[S3]) = (g[A2] & 0xFFFF, g[A1], g[A0], g[S6], 2);
    call(imports::func_800905F0, m, ctx);
    let g = &mut ctx.gpr;
    g[S1] = g[S2];
    pack_record(m, g, false);
    sb(m, g[S0], 4, g[T2]);
    g[A0] = g[S2] & 0xFFFF;
    call(imports::func_80093A90, m, ctx);
    let g = &mut ctx.gpr;
    g[T3] = sll(g[S1], 5);
    g[T4] = g[V0] | g[T3];
    sb(m, g[S0], 5, g[T4]);
    let (mq, ram) = (g[S5], g[S6]);
    call_with(m, ctx, imports::func_800907D0, &[1, ram]);
    call_with(m, ctx, imports::func_80087E80, &[mq, 0, 1]);
    pack_answered(m, ctx, false);
    call(imports::func_80090634, m, ctx);
    let g = &mut ctx.gpr;
    g[V0] = g[S2];
    for (off, r) in SAVED {
        g[r] = lw(m, sp, off);
    }
    g[SP] = addu(sp, 0x38);
}

/// The PIF's record of [`func_80092050`] (the command 2) or, if it `writes`, of
/// [`func_800928F0`] (3) is made at `0x8014D720` (`s0`: after `channel` zero bytes), unless the
/// last command was the same for the same channel (`[0x800A7EE0]`): `FF`, how many bytes go and
/// come, the command, 34 bytes for the block and its data, `FF`, `FE`; `+0x3C` is 1. The
/// block's upper byte is left in `t2`.
fn pack_record(m: &mut Mem, g: &mut [u64; 32], writes: bool) {
    let ram = li(PACK_RAM);
    let last_channel = li(0x800A_7EE0);
    let (command, channel, [last, before]) = if writes { (3, S3, [T8, T9]) } else { (2, S4, [T6, T7]) };
    g[V1] = li(LAST_COMMAND);
    g[last] = lbu(m, g[V1], 0);
    g[AT] = command;
    g[T2] = sra(g[S2], 3);
    if g[last] == command {
        g[before] = lw(m, last_channel, 0);
        if g[channel] == g[before] {
            g[A1] = command;
            g[S0] = addu(ram, g[channel]);
            return;
        }
    }
    g[A1] = command;
    sb(m, g[V1], 0, command);
    g[AT] = li(0x800A_0000);
    sw(m, last_channel, 0, g[channel]);
    zero_bytes(m, g, channel, [A0, V1], S0);
    sw(m, ram, 0x3C, 1);
    let [go, come] = if writes {
        (g[V0], g[V1], g[T0]) = (1, 0xFF, 0x23);
        [0x23, 1]
    } else {
        (g[T8], g[V0], g[T9], g[T0]) = (1, 0xFF, 3, 0x21);
        [3, 0x21]
    };
    g[T1] = 0xFE;
    for (off, x) in [(0, 0xFF), (1, go), (2, come), (3, command), (0x26, 0xFF), (0x27, 0xFE)] {
        sb(m, g[S0], off, x);
    }
}

/// The PIF's answer to [`func_80092050`]'s record, or [`func_800928F0`]'s if it `writes`, is
/// fetched and waited for, up to four times while its checksum is bad and
/// [`func_80090880`] finds nothing else wrong. The result, in `s2` or `v1`: 0, 1 with an error
/// (bits 6, 7 of the answer's status), 4, or [`func_80090880`]'s.
unsafe fn pack_answered(m: &mut Mem, ctx: &mut RecompContext, writes: bool) {
    let sp = ctx.gpr[SP];
    let [result, left, mq, channel, ram] = if writes { [V1, S1, S4, S3, S5] } else { [S2, S3, S5, S4, S6] };
    loop {
        let [mq, channel, ram] = [mq, channel, ram].map(|r| ctx.gpr[r]);
        call_with(m, ctx, imports::func_800907D0, &[0, ram]);
        call_with(m, ctx, imports::func_80087E80, &[mq, 0, 1]);
        let g = &mut ctx.gpr;
        g[result] = lbu(m, g[S0], 2);
        if !writes {
            g[S1] = addu(g[S0], 6);
        }
        g[T5] = g[result] & 0xC0;
        g[result] = sra(g[T5], 4);
        if g[result] != 0 {
            g[result] = 1;
        } else {
            let good = if writes {
                g[T7] = lbu(m, g[S0], 0x26);
                g[T7] == g[S2]
            } else {
                let bytes = g[S1];
                call_with(m, ctx, imports::func_80093B60, &[bytes]);
                let g = &mut ctx.gpr;
                g[T7] = lbu(m, g[S0], 0x26);
                let good = g[T7] == g[V0];
                g[A1] = lw(m, sp, 0x44);
                if good {
                    let to = g[A1];
                    call_with(m, ctx, imports::func_80092250, &[bytes, to, 0x20]);
                }
                good
            };
            if !good {
                call_with(m, ctx, imports::func_80090880, &[mq, channel]);
                let g = &mut ctx.gpr;
                g[result] = g[V0];
                if g[V0] != 0 {
                    return;
                }
                g[result] = 4;
            } else if writes {
                ctx.gpr[A0] = mq;
            }
        }
        let g = &mut ctx.gpr;
        g[AT] = 4;
        g[V0] = slt(g[left], 0);
        if g[result] != 4 {
            return;
        }
        g[left] = addu(g[left], u64::MAX);
        if g[V0] != 0 {
            return;
        }
    }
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

/// `func_800926A0(pack, company, game, name, extension, file)` (libultra's `osPfsFindFile`, by shape): the
/// number of the first file of a pack's directory with that company (a halfword), that game, that name (16
/// bytes, or any for 0) and extension (4, or any for 0) goes to `file`; without one -1. 0; 5 without such a
/// file or a pack ready (then `file` stays); or what went wrong with the pack.
///
/// Frame (`sp - 0x78`): `s0`..`fp`, `ra` at `+0x18`..`+0x3C`, restored; an entry of the directory at `+0x50`;
/// `company` in its home slot. Leaves the callees' registers.
///
/// Domain: the first bank chosen, or what [`func_80091280`] does about it; the callees'.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_800926A0(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    const SAVED: [(i32, usize); 10] = [(0x3C, RA), (0x38, FP), (0x34, S7), (0x30, S6), (0x2C, S5), (0x28, S4), (0x24, S3), (0x20, S2), (0x1C, S1), (0x18, S0)];
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x78i64) as u64);
    let sp = g[SP];
    for (off, r) in SAVED.into_iter().chain([(0x7C, A1)]) {
        sw(m, sp, off, g[r]);
    }
    file_found(m, ctx);
    let g = &mut ctx.gpr;
    for (off, r) in SAVED {
        g[r] = lw(m, sp, off);
    }
    g[SP] = addu(sp, 0x78);
}

/// What [`func_800926A0`] is about.
unsafe fn file_found(m: &mut Mem, ctx: &mut RecompContext) {
    let g = &mut ctx.gpr;
    let (sp, pack) = (g[SP], g[A0]);
    let entry = addu(sp, 0x50);
    g[T6] = lw(m, pack, 0);
    g[T7] = g[T6] & 1;
    (g[S2], g[S5], g[S7], g[FP]) = (pack, g[A3], g[A1] & 0xFFFF, g[A2]);
    if g[T7] == 0 {
        g[V0] = 5;
        return;
    }
    call_with(m, ctx, imports::func_80091280, &[pack]);
    if ctx.gpr[V0] != 0 {
        return;
    }
    let g = &mut ctx.gpr;
    g[T8] = lw(m, pack, 0x50);
    (g[S3], g[S6]) = (0, entry);
    g[S4] = lw(m, sp, 0x88);
    if g[T8] as i64 > 0 {
        (g[S0], g[S1]) = (addu(sp, 0x54), addu(sp, 0x60));
        loop {
            let g = &mut ctx.gpr;
            g[T9] = lw(m, pack, 0x5C);
            let [first, k] = [g[T9], g[S3]];
            let wrong = entry_read(m, ctx, pack, first, k, entry, T0);
            let g = &mut ctx.gpr;
            g[A2] = g[V0];
            if wrong {
                return;
            }
            (g[T1], g[T2]) = (lhu(m, sp, 0x54), lw(m, sp, 0x50));
            if g[S7] == g[T1] && g[T2] == g[FP] {
                g[A0] = 0;
                let [name, extension] = [g[S5], g[S4]];
                if name != 0 {
                    letters_differ(m, g, [entry, name], 0x10, S1, [T3, T4]);
                }
                if extension != 0 {
                    g[V0] = entry;
                    if g[A0] == 0 {
                        letters_differ(m, g, [entry, extension], 0xC, S0, [T5, T6]);
                    }
                }
                if g[A0] == 0 {
                    g[T7] = lw(m, sp, 0x8C);
                    g[V0] = g[A2];
                    sw(m, g[T7], 0, g[S3]);
                    return;
                }
            }
            g[T8] = lw(m, pack, 0x50);
            g[S3] = addu(g[S3], 1);
            g[AT] = slt(g[S3], g[T8]);
            if g[AT] == 0 {
                break;
            }
        }
    }
    let g = &mut ctx.gpr;
    (g[T0], g[T9], g[V0]) = (lw(m, sp, 0x8C), u64::MAX, 5);
    sw(m, g[T0], 0, u64::MAX);
}

/// Whether the bytes at `entry + off` and `own` differ, `a0` then 1, up to where the register `end` says
/// `v0` ends.
fn letters_differ(m: &Mem, g: &mut [u64; 32], [entry, own]: [u64; 2], off: i32, end: usize, [a, b]: [usize; 2]) {
    (g[V0], g[V1]) = (entry, own);
    loop {
        (g[a], g[b]) = (lbu(m, g[V0], off), lbu(m, g[V1], 0));
        g[V0] = addu(g[V0], 1);
        if g[a] != g[b] {
            g[A0] = 1;
            return;
        }
        g[V1] = addu(g[V1], 1);
        if g[V0] == g[end] {
            return;
        }
    }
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

/// `func_800928F0(mq, channel, block, from, any)` (libultra's `__osContRamWrite`, by shape): 32
/// bytes from `from` are written to block `block` (a halfword) of a controller's pack; blocks 1
/// to 6 (the pack's own records) only if the word `any` (at `+0x10` of the caller's frame) is 1,
/// else nothing happens and 0 is returned. As [`func_80092050`] with the command 3: the bytes go
/// after the block, and the answer is good if its checksum is theirs.
///
/// Frame (`sp - 0x38`): `s0`..`s5`, `ra` at `+0x14`..`+0x2C`, restored; the result at `+0x34`; `block`,
/// `from` in their home slots. Leaves the callees' registers and the C's own.
///
/// Domain: [`func_80092050`]'s.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_800928F0(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    const SAVED: [(i32, usize); 7] = [(0x28, S5), (0x24, S4), (0x20, S3), (0x18, S1), (0x14, S0), (0x2C, RA), (0x1C, S2)];
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x38i64) as u64);
    let sp = g[SP];
    g[T7] = lw(m, sp, 0x48);
    for (off, r) in SAVED {
        sw(m, sp, off, g[r]);
    }
    sw(m, sp, 0x40, g[A2]);
    sw(m, sp, 0x44, g[A3]);
    g[S5] = li(PACK_RAM);
    g[T6] = g[A2] & 0xFFFF;
    g[AT] = 1;
    g[A2] = g[T6];
    (g[S3], g[S4], g[S0], g[S1]) = (g[A1], g[A0], g[S5], 2);
    if g[T7] != g[AT] {
        g[AT] = slt(g[T6], 7);
    }
    if g[T7] != 1 && g[AT] != 0 && g[T6] != 0 {
        g[V0] = 0;
    } else {
        g[S2] = g[A2];
        sh(m, sp, 0x42, g[A2]);
        call(imports::func_800905F0, m, ctx);
        let g = &mut ctx.gpr;
        g[A2] = lhu(m, sp, 0x42);
        pack_record(m, g, true);
        sb(m, g[S0], 4, g[T2]);
        g[A0] = g[A2] & 0xFFFF;
        call(imports::func_80093A90, m, ctx);
        let g = &mut ctx.gpr;
        g[T3] = sll(g[S2], 5);
        g[T4] = g[V0] | g[T3];
        sb(m, g[S0], 5, g[T4]);
        let (from, to, mq, ram) = (lw(m, sp, 0x44), addu(g[S0], 6), g[S4], g[S5]);
        call_with(m, ctx, imports::func_80092250, &[from, to, 0x20]);
        call_with(m, ctx, imports::func_800907D0, &[1, ram]);
        let from = lw(m, sp, 0x44);
        call_with(m, ctx, imports::func_80093B60, &[from]);
        ctx.gpr[S2] = ctx.gpr[V0] & 0xFF;
        call_with(m, ctx, imports::func_80087E80, &[mq, 0, 1]);
        pack_answered(m, ctx, true);
        sw(m, sp, 0x34, ctx.gpr[V1]);
        call(imports::func_80090634, m, ctx);
        ctx.gpr[V0] = lw(m, sp, 0x34);
    }
    let g = &mut ctx.gpr;
    for (off, r) in SAVED {
        g[r] = lw(m, sp, off);
    }
    g[SP] = addu(sp, 0x38);
}

/// `func_80092B10(record, kind, args, out)` (libultra's `_Putfld`, by shape): one directive of a format is
/// written. `kind` (a byte) says which: `c` one byte; `d`, `i` signed and `o`, `u`, `x`, `X` unsigned numbers
/// ([`func_80096BF0`]); `e`, `f`, `g`, `E`, `G` a double ([`func_80097400`]); `p` an address in hexadecimal;
/// `s` a string's length, at most the precision; `n` the letters so far stored; `%` itself; any other its own
/// letter. The arguments are taken from `[args]`, aligned as a `va_list`'s; `out` gets the letters before the
/// number: the sign, a space or a plus (flags 2 and 1 of `[record + 0x30]`), or `0`, `0x` (flag 8).
///
/// `record`: the value at `+0` (a doubleword), the text at `+8`, the counts of the letters before the number
/// `+0xC`, and those of the number `+0x10`..`+0x20` (all begun at 0); the precision `+0x24`; the letters so
/// far `+0x2C`; the flags `+0x30`; the length letter `+0x34` (`h`, `l`, `L`).
///
/// Frame (`sp - 0x18`): `ra` at `+0x14`; `kind` in its home slot. `record` is `s0`, not `a0`: the function is
/// a part of [`func_80093180`]. Leaves many registers, each case its own.
///
/// QUIRK: a number after `L` is of eight bytes, of `l` of four; an unsigned one with neither is taken as
/// unsigned only then. An unsigned `l` number keeps the sign in its upper word (`%lx` of a negative number is
/// one of eight bytes).
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80092B10(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x18i64) as u64);
    let (sp, r) = (g[SP], g[S0]);
    sw(m, sp, 0x20, g[A1]);
    sw(m, sp, 0x14, g[RA]);
    g[T6] = g[A1] & 0xFF;
    g[AT] = slt(g[T6], 0x26);
    g[A1] = g[T6];
    for off in (0xC..=0x20).step_by(4) {
        sw(m, r, off, 0);
    }
    g[V1] = g[T6];
    if g[AT] == 0 {
        g[T7] = addu(g[T6], (-0x45i64) as u64);
        g[AT] = sltu(g[T7], 0x34);
        g[T7] = sll(g[T7], 2);
        if g[AT] != 0 {
            // (The table of the cases, `0x800AE034`.)
            g[AT] = addu(li(0x800B_0000), g[T7]);
            g[T7] = addu(g[AT], (-0x1FCCi64) as u64);
        }
    } else {
        g[AT] = 0x25;
    }
    match g[V1] as u8 {
        b'c' => {
            next_word(m, g, [T8, T9, T6, T7]);
            g[T6] = lw(m, r, 0xC);
            g[T9] = lw(m, g[T7], -4);
            g[T7] = addu(g[A3], g[T6]);
            sb(m, g[T7], 0, g[T9]);
            g[T8] = lw(m, r, 0xC);
            g[T6] = addu(g[T8], 1);
            sw(m, r, 0xC, g[T6]);
        }
        b'n' => letters_told(m, g),
        b's' => {
            next_word(m, g, [T8, T9, T7, T6]);
            g[A0] = lw(m, g[T6], -4);
            sw(m, r, 8, g[A0]);
            call(imports::func_8008C31C, m, ctx);
            let g = &mut ctx.gpr;
            g[V1] = lw(m, r, 0x24);
            sw(m, r, 0x14, g[V0]);
            g[AT] = slt(g[V1], g[V0]);
            if g[V1] as i64 >= 0 && g[AT] != 0 {
                sw(m, r, 0x14, g[V1]);
            }
        }
        b'p' => {
            next_word(m, g, [T9, T6, T7, T8]);
            g[T6] = lw(m, g[T8], -4);
            g[T7] = lw(m, r, 0xC);
            g[A1] = 0x78;
            sw(m, r, 4, g[T6]);
            g[T8] = sra(g[T6], 31);
            sw(m, r, 0, g[T8]);
            g[T6] = addu(g[T7], g[A3]);
            sw(m, r, 8, g[T6]);
            g[A0] = r;
            call(imports::func_80096BF0, m, ctx);
        }
        b'd' | b'i' => {
            signed_taken(m, g);
            // (`t6`: the value's upper word.)
            if g[T6] as i64 > 0 {
                g[V0] = lw(m, r, 0x30);
                sign_put(m, g);
            } else if (g[T6] as i64) < 0 {
                letter_before(m, g, 0x2D, [T9, T8, T6, T7, T9]);
                g[T9] = lw(m, r, 0xC);
            } else {
                g[V0] = lw(m, r, 0x30);
                sign_put(m, g);
            }
            g[A0] = r;
            g[T7] = addu(g[T9], g[A3]);
            sw(m, r, 8, g[T7]);
            call(imports::func_80096BF0, m, ctx);
        }
        b'o' | b'u' | b'x' | b'X' => {
            unsigned_taken(m, g);
            g[T6] = g[T7] & 8;
            if g[T6] != 0 {
                letter_before(m, g, 0x30, [T9, T8, T7, T6, T9]);
                g[AT] = 0x78;
                if g[V1] != g[AT] {
                    g[AT] = 0x58;
                }
                if g[V1] == g[AT] {
                    letter_before(m, g, g[A1], [T8, A1, T7, T6, T9]);
                }
            }
            g[T8] = lw(m, r, 0xC);
            g[A0] = r;
            g[T7] = addu(g[T8], g[A3]);
            sw(m, r, 8, g[T7]);
            call(imports::func_80096BF0, m, ctx);
        }
        b'e' | b'f' | b'g' | b'E' | b'G' => {
            double_taken(m, ctx);
            let g = &mut ctx.gpr;
            g[T7] = lhu(m, r, 0);
            g[T6] = g[T7] & 0x8000;
            if g[T6] != 0 {
                letter_before(m, g, 0x2D, [T8, T9, T7, T6, T8]);
            } else {
                g[V0] = lw(m, r, 0x30);
                g[T9] = g[V0] & 2;
                g[T7] = g[V0] & 1;
                if g[T9] != 0 {
                    letter_before(m, g, 0x2B, [T6, T7, T8, T9, T6]);
                } else if g[T7] != 0 {
                    letter_before(m, g, 0x20, [T9, T8, T6, T7, T9]);
                }
            }
            g[T8] = lw(m, r, 0xC);
            g[A0] = r;
            g[T6] = addu(g[T8], g[A3]);
            sw(m, r, 8, g[T6]);
            call(imports::func_80097400, m, ctx);
        }
        b'%' => letter_before(m, g, 0x25, [T8, T6, T9, T7, T8]),
        _ => letter_before(m, g, g[A1], [T6, A1, T9, T7, T8]),
    }
    let g = &mut ctx.gpr;
    g[RA] = lw(m, sp, 0x14);
    g[SP] = addu(sp, 0x18);
}

/// The next argument is a word: `[a2]`, a `va_list`, goes on by 4 from the next word's bounds; `last` ends as
/// where it goes on.
fn next_word(m: &mut Mem, g: &mut [u64; 32], registers: [usize; 4]) {
    next_argument(m, g, 4, registers);
}

fn next_argument(m: &mut Mem, g: &mut [u64; 32], size: u64, [at, up, down, on]: [usize; 4]) {
    g[at] = lw(m, g[A2], 0);
    g[AT] = (size as i64).wrapping_neg() as u64;
    g[up] = addu(g[at], size - 1);
    g[down] = g[up] & g[AT];
    g[on] = addu(g[down], size);
    sw(m, g[A2], 0, g[on]);
}

/// A letter goes to the end of those before the number.
fn letter_before(m: &mut Mem, g: &mut [u64; 32], letter: u64, [count, letter_in, at, again, on]: [usize; 5]) {
    g[count] = lw(m, g[S0], 0xC);
    g[letter_in] = letter;
    g[at] = addu(g[A3], g[count]);
    sb(m, g[at], 0, g[letter_in]);
    g[again] = lw(m, g[S0], 0xC);
    g[on] = addu(g[again], 1);
    sw(m, g[S0], 0xC, g[on]);
}

/// `%n`: the letters so far go where the next argument says, as a halfword, a word or a doubleword.
fn letters_told(m: &mut Mem, g: &mut [u64; 32]) {
    let r = g[S0];
    g[V0] = lbu(m, r, 0x34);
    match g[V0] as u8 {
        b'h' => {
            g[AT] = 0x68;
            next_word(m, g, [T7, T9, T8, T6]);
            g[T9] = lw(m, g[T6], -4);
            g[T7] = lw(m, r, 0x2C);
            sh(m, g[T9], 0, g[T7]);
        }
        b'l' => {
            next_word(m, g, [T8, T6, T7, T9]);
            g[T6] = lw(m, g[T9], -4);
            g[T8] = lw(m, r, 0x2C);
            sw(m, g[T6], 0, g[T8]);
        }
        b'L' => {
            next_word(m, g, [T7, T9, T8, T6]);
            g[T6] = lw(m, g[T6], -4);
            g[T7] = lw(m, r, 0x2C);
            g[T8] = 0;
            sw(m, g[T6], 0, g[T8]);
            sw(m, g[T6], 4, g[T7]);
        }
        _ => {
            next_word(m, g, [T7, T8, T9, T6]);
            g[T8] = lw(m, g[T6], -4);
            g[T7] = lw(m, r, 0x2C);
            sw(m, g[T8], 0, g[T7]);
        }
    }
}

/// A signed number is the record's value; `t6` its upper word.
fn signed_taken(m: &mut Mem, g: &mut [u64; 32]) {
    let r = g[S0];
    g[V0] = lbu(m, r, 0x34);
    match g[V0] as u8 {
        b'L' => {
            next_argument(m, g, 8, [T6, T7, T8, T9]);
            g[T8] = lw(m, g[T9], -8);
            g[T9] = lw(m, g[T9], -4);
            sw(m, r, 0, g[T8]);
            sw(m, r, 4, g[T9]);
        }
        b'l' => {
            next_word(m, g, [T9, T7, T8, T6]);
            g[T7] = lw(m, g[T6], -4);
            g[T8] = sra(g[T7], 31);
            sw(m, r, 0, g[T8]);
            sw(m, r, 4, g[T7]);
        }
        _ => {
            next_word(m, g, [T7, T6, T8, T9]);
            g[T6] = lw(m, g[T9], -4);
            g[T8] = sra(g[T6], 31);
            sw(m, r, 0, g[T8]);
            sw(m, r, 4, g[T6]);
        }
    }
    g[T7] = lbu(m, r, 0x34);
    g[AT] = 0x68;
    if g[T7] == g[AT] {
        g[T7] = lw(m, r, 4);
        g[T9] = sll(g[T7], 16);
        g[T6] = sra(g[T9], 16);
        g[T8] = sra(g[T6], 31);
        sw(m, r, 0, g[T8]);
        sw(m, r, 4, g[T6]);
    }
    g[T6] = lw(m, r, 0);
}

/// Before a number not negative a plus (flag 2) or a space (flag 1); `v0` the flags. `t9` ends as the count.
fn sign_put(m: &mut Mem, g: &mut [u64; 32]) {
    g[T8] = g[V0] & 2;
    g[T6] = g[V0] & 1;
    if g[T8] != 0 {
        letter_before(m, g, 0x2B, [T7, T6, T9, T8, T7]);
    } else if g[T6] != 0 {
        letter_before(m, g, 0x20, [T8, T9, T7, T6, T8]);
    }
    g[T9] = lw(m, g[S0], 0xC);
}

/// An unsigned number is the record's value; `t7` ends as the flags.
fn unsigned_taken(m: &mut Mem, g: &mut [u64; 32]) {
    let r = g[S0];
    g[V0] = lbu(m, r, 0x34);
    match g[V0] as u8 {
        b'L' => {
            next_argument(m, g, 8, [T9, T8, T6, T7]);
            g[T9] = lw(m, g[T7], -4);
            g[T8] = lw(m, g[T7], -8);
            sw(m, r, 4, g[T9]);
            sw(m, r, 0, g[T8]);
        }
        b'l' => {
            next_word(m, g, [T6, T8, T9, T7]);
            g[T8] = lw(m, g[T7], -4);
            g[T6] = sra(g[T8], 31);
            sw(m, r, 0, g[T6]);
            sw(m, r, 4, g[T8]);
        }
        _ => {
            next_word(m, g, [T6, T7, T8, T9]);
            g[T7] = lw(m, g[T9], -4);
            g[T8] = sra(g[T7], 31);
            sw(m, r, 0, g[T8]);
            sw(m, r, 4, g[T7]);
        }
    }
    g[V0] = lbu(m, r, 0x34);
    g[AT] = 0x68;
    if g[V0] == g[AT] {
        g[T7] = lw(m, r, 4);
        g[T6] = 0;
        sw(m, r, 0, g[T6]);
        g[T9] = g[T7] & 0xFFFF;
        sw(m, r, 4, g[T9]);
    } else if g[V0] == 0 {
        g[T9] = lw(m, r, 4);
        g[T8] = 0;
        sw(m, r, 0, g[T8]);
        sw(m, r, 4, g[T9]);
    }
    g[T7] = lw(m, r, 0x30);
}

/// A double is the record's value. The `va_list`'s two lowest bits say whether the next one is still one of the
/// first two arguments, in a place of its own (the compiler's `va_arg`).
fn double_taken(m: &mut Mem, ctx: &mut RecompContext) {
    let (g, f) = (&mut ctx.gpr, &mut ctx.fpr);
    let r = g[S0];
    g[T6] = lbu(m, r, 0x34);
    g[AT] = 0x4C;
    let long = g[T6] == g[AT];
    // (The same twice, with registers of their own.)
    let ([odd, second, up, down, on, back], to) = if long { ([T9, T7, T9, T8, T6, T8], 4) } else { ([T6, T8, T6, T9, T7, T9], 6) };
    g[V0] = lw(m, g[A2], 0);
    g[odd] = g[V0] & 1;
    g[V1] = g[V0];
    if g[odd] == 0 {
        g[second] = g[V1] & 2;
        g[up] = addu(g[V0], 7);
        if g[second] == 0 {
            g[AT] = (-8i64) as u64;
            g[down] = g[up] & g[AT];
            g[A0] = addu(g[down], 8);
            sw(m, g[A2], 0, g[A0]);
        } else {
            g[on] = addu(g[V1], 0xA);
            sw(m, g[A2], 0, g[on]);
            g[A0] = addu(g[on], (-0x28i64) as u64);
        }
        g[V0] = g[A0];
    } else {
        g[back] = addu(g[V1], 7);
        sw(m, g[A2], 0, g[back]);
        g[V0] = addu(g[back], (-0x16i64) as u64);
    }
    f[to].u64 = ld(m, g[V0], -8);
    sd(m, r, 0, f[to].u64);
}

/// `func_80093180(put, to, format, args)` (libultra's `_Printf`, by shape): `format` is written with the
/// arguments of the `va_list` `args` through `put(to, text, count)`, which returns where to go on, or null to
/// stop. Returns the letters written.
///
/// Between directives the text goes as it is. A directive is `%`, flags (of `" +-#0"` at `0x800AE014`, their
/// bits at `0x800AE01C`), a width and after a point a precision (numbers, or `*` for an argument; a negative
/// width sets flag 4, left), a length (`h`, `l`, `L`, or `ll` for `L`), and a letter ([`func_80092B10`]). What
/// that gives is put with spaces (`0x800A7F60`) and zeros (`0x800A7F84`), 32 at a time.
///
/// Frame (`sp - 0xD8`): `s0`..`s7`, `fp`, `ra` at `+0x18`..`+0x3C`, restored; the letters before a number from
/// `+0x74`; the record from `+0xA0` ([`func_80092B10`]'s): the precision `+0xC4`, the width `+0xC8`, the
/// letters written `+0xCC`, the flags `+0xD0`, the length `+0xD4`. `format` and `args` in their home slots (the
/// latter goes on). Leaves the callees' registers and those of the last steps.
///
/// QUIRK: a number stops growing past 999 (its further digits are skipped); a precision of `*` is not checked
/// for a sign. The format's end within a directive is itself a directive's letter: the next one is looked for
/// behind it.
///
/// Domain: `put` a function of the game.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80093180(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0xD8i64) as u64);
    let sp = g[SP];
    const KEPT: [(i32, usize); 10] = [(0x3C, RA), (0x18, S0), (0x1C, S1), (0x20, S2), (0x24, S3), (0x28, S4), (0x2C, S5), (0x30, S6), (0x34, S7), (0x38, FP)];
    for (off, r) in KEPT {
        sw(m, sp, off, g[r]);
    }
    sw(m, sp, 0xE4, g[A3]);
    (g[S4], g[S3]) = (g[A0], g[A1]);
    g[A3] = g[A2];
    sw(m, sp, 0xE0, g[A2]);
    sw(m, sp, 0xCC, 0);
    (g[S5], g[S6], g[S7], g[FP]) = (li(0x800A_7F84), li(0x800A_E014), li(0x800A_7F60), 10);
    while directive(m, ctx) {}
    let g = &mut ctx.gpr;
    g[V0] = lw(m, sp, 0xCC);
    for (off, r) in KEPT {
        g[r] = lw(m, sp, off);
    }
    g[SP] = addu(sp, 0xD8);
}

/// [`func_80093180`]'s step: the text from `a3` up to the next `%`, and the directive after it. False at the
/// format's end or if `put` stops.
unsafe fn directive(m: &mut Mem, ctx: &mut RecompContext) -> bool {
    let g = &mut ctx.gpr;
    let sp = g[SP];
    g[V0] = lbu(m, g[A3], 0);
    g[S2] = g[A3];
    g[V1] = 0x25;
    loop {
        g[S0] = g[V0];
        if g[V0] == 0 || g[V0] == g[V1] {
            break;
        }
        g[V0] = lbu(m, g[S2], 1);
        g[S2] = addu(g[S2], 1);
    }
    g[V0] = subu(g[S2], g[A3]);
    g[A0] = g[S3];
    if g[V0] as i64 > 0 {
        g[A1] = g[A3];
        g[S1] = g[V0];
        if !text_put(m, ctx, ctx.gpr[V0]) {
            return false;
        }
        let g = &mut ctx.gpr;
        g[T6] = lw(m, sp, 0xCC);
        g[T7] = addu(g[T6], g[S1]);
        sw(m, sp, 0xCC, g[T7]);
    }
    let g = &mut ctx.gpr;
    g[S2] = addu(g[S2], 1);
    if g[S0] == 0 {
        return false;
    }
    // The flags.
    sw(m, sp, 0xD0, 0);
    loop {
        let g = &mut ctx.gpr;
        g[A1] = lbu(m, g[S2], 0);
        g[A0] = g[S6];
        call(imports::func_8008C344, m, ctx);
        let g = &mut ctx.gpr;
        g[S0] = g[V0];
        if g[V0] == 0 {
            break;
        }
        g[T9] = subu(g[S0], g[S6]);
        g[T6] = sll(g[T9], 2);
        g[T7] = lw(m, addu(li(0x800B_0000), g[T6]), -0x1FE4);
        g[T8] = lw(m, sp, 0xD0);
        g[S2] = addu(g[S2], 1);
        g[T9] = g[T8] | g[T7];
        sw(m, sp, 0xD0, g[T9]);
    }
    sizes_read(m, ctx);
    let g = &mut ctx.gpr;
    g[A0] = addu(g[A0], (-0x1FF0i64) as u64);
    call(imports::func_8008C344, m, ctx);
    let g = &mut ctx.gpr;
    g[S0] = addu(sp, 0xA0);
    if g[V0] == 0 {
        sb(m, sp, 0xD4, 0);
    } else {
        g[T9] = lbu(m, g[S2], 0);
        g[S2] = addu(g[S2], 1);
        sb(m, sp, 0xD4, g[T9]);
    }
    g[T7] = lbu(m, sp, 0xD4);
    g[V0] = 0x6C;
    g[A2] = addu(sp, 0xE4);
    g[A3] = addu(sp, 0x74);
    if g[T7] == g[V0] {
        g[T8] = lbu(m, g[S2], 0);
        g[T6] = 0x4C;
        if g[T8] == g[V0] {
            sb(m, sp, 0xD4, g[T6]);
            g[S2] = addu(g[S2], 1);
        }
    }
    g[A1] = lbu(m, g[S2], 0);
    call(imports::func_80092B10, m, ctx);
    if !field_put(m, ctx) {
        return false;
    }
    let g = &mut ctx.gpr;
    g[A3] = addu(g[S2], 1);
    true
}

/// The width and the precision of a directive. `a1` ends as the letter after them, `a0` as `0x800B0000`.
fn sizes_read(m: &mut Mem, ctx: &mut RecompContext) {
    let g = &mut ctx.gpr;
    let sp = g[SP];
    g[T6] = lbu(m, g[S2], 0);
    g[V0] = 0x2A;
    g[T8] = lw(m, sp, 0xE4);
    g[A0] = li(0x800B_0000);
    if g[T6] != g[V0] {
        digits_read(m, g, 0xC8, [T8, T6, T9]);
    } else {
        g[T7] = addu(g[T8], 3);
        g[AT] = (-4i64) as u64;
        g[T9] = g[T7] & g[AT];
        g[T6] = addu(g[T9], 4);
        sw(m, sp, 0xE4, g[T6]);
        g[T8] = lw(m, g[T9], 0);
        g[S2] = addu(g[S2], 1);
        sw(m, sp, 0xC8, g[T8]);
        if (g[T8] as i64) < 0 {
            g[T6] = lw(m, sp, 0xD0);
            g[T7] = subu(0, g[T8]);
            sw(m, sp, 0xC8, g[T7]);
            g[T9] = g[T6] | 4;
            sw(m, sp, 0xD0, g[T9]);
        }
        g[A1] = lbu(m, g[S2], 0);
    }
    g[AT] = 0x2E;
    g[T8] = u64::MAX;
    if g[A1] != g[AT] {
        sw(m, sp, 0xC4, g[T8]);
        g[A1] = lbu(m, g[S2], 0);
        return;
    }
    g[T7] = lbu(m, g[S2], 1);
    g[T6] = lw(m, sp, 0xE4);
    g[S2] = addu(g[S2], 1);
    g[T9] = addu(g[T6], 3);
    if g[T7] != g[V0] {
        digits_read(m, g, 0xC4, [T9, T8, T6]);
    } else {
        g[AT] = (-4i64) as u64;
        g[T8] = g[T9] & g[AT];
        g[T7] = addu(g[T8], 4);
        sw(m, sp, 0xE4, g[T7]);
        g[T6] = lw(m, g[T8], 0);
        g[S2] = addu(g[S2], 1);
        sw(m, sp, 0xC4, g[T6]);
        g[A1] = lbu(m, g[S2], 0);
    }
}

/// The digits from `s2` on are the number at `sp + off`; `s2` and `a1` go on to the letter after them. Past 999
/// digits are skipped.
fn digits_read(m: &mut Mem, g: &mut [u64; 32], off: i32, [number, sum, on]: [usize; 3]) {
    let sp = g[SP];
    sw(m, sp, off, 0);
    g[A1] = lbu(m, g[S2], 0);
    loop {
        let low = slt(g[A1], 0x30) != 0;
        g[AT] = slt(g[A1], 0x3A);
        if low || g[AT] == 0 {
            return;
        }
        g[number] = lw(m, sp, off);
        g[AT] = slt(g[number], 0x3E7);
        if g[AT] != 0 {
            g[T7] = multu(g[number], g[FP]).0;
            g[sum] = addu(g[A1], g[T7]);
            g[on] = addu(g[sum], (-0x30i64) as u64);
            sw(m, sp, off, g[on]);
        }
        g[A1] = lbu(m, g[S2], 1);
        g[S2] = addu(g[S2], 1);
    }
}

/// `put(s3, a1, count)`: `s3` goes on to what it returns; false if that is null.
unsafe fn text_put(m: &mut Mem, ctx: &mut RecompContext, count: u64) -> bool {
    let g = &mut ctx.gpr;
    g[A0] = g[S3];
    g[A2] = count;
    let put = imports::runtime::get_function(g[S4] as i32).expect("LOOKUP_FUNC");
    call(put, m, ctx);
    let g = &mut ctx.gpr;
    g[S3] = g[V0];
    g[V0] != 0
}

/// `n` letters of `what` (all the same, 32 of them) are put; `left` leaves what is still to go (0).
unsafe fn same_put(m: &mut Mem, ctx: &mut RecompContext, n: u64, what: usize, [so_far, on]: [usize; 2]) -> bool {
    let sp = ctx.gpr[SP];
    ctx.gpr[S1] = n;
    loop {
        let g = &mut ctx.gpr;
        g[AT] = sltu(g[S1], 0x21);
        g[S0] = if g[AT] == 0 { 0x20 } else { g[S1] };
        g[A1] = g[what];
        let count = g[S0];
        if !text_put(m, ctx, count) {
            return false;
        }
        let g = &mut ctx.gpr;
        g[so_far] = lw(m, sp, 0xCC);
        g[on] = addu(g[so_far], g[S0]);
        sw(m, sp, 0xCC, g[on]);
        g[S1] = subu(g[S1], g[S0]);
        if g[S1] as i64 <= 0 {
            return true;
        }
    }
}

/// What [`func_80092B10`] made is put: spaces up to the width (before, or after for flag 4), the letters before
/// the number, zeros, the number, zeros, its part after them, zeros. False if `put` stops.
unsafe fn field_put(m: &mut Mem, ctx: &mut RecompContext) -> bool {
    let g = &mut ctx.gpr;
    let sp = g[SP];
    // The width less all the letters.
    g[T9] = lw(m, sp, 0xC8);
    g[T7] = lw(m, sp, 0xAC);
    g[T6] = lw(m, sp, 0xB0);
    g[T8] = subu(g[T9], g[T7]);
    g[T7] = lw(m, sp, 0xB4);
    g[T9] = subu(g[T8], g[T6]);
    g[T6] = lw(m, sp, 0xB8);
    g[T8] = subu(g[T9], g[T7]);
    g[T7] = lw(m, sp, 0xBC);
    g[T9] = subu(g[T8], g[T6]);
    g[T6] = lw(m, sp, 0xC0);
    g[T8] = subu(g[T9], g[T7]);
    g[T7] = lw(m, sp, 0xD0);
    g[T9] = subu(g[T8], g[T6]);
    sw(m, sp, 0xC8, g[T9]);
    g[T8] = g[T7] & 4;
    g[T6] = slt(0, g[T9]);
    if g[T8] == 0 && g[T6] != 0 && !same_put(m, ctx, ctx.gpr[T9], S7, [T7, T8]) {
        return false;
    }
    // The letters before the number.
    let g = &mut ctx.gpr;
    g[T9] = lw(m, sp, 0xAC);
    g[A0] = g[S3];
    g[A1] = addu(sp, 0x74);
    if g[T9] as i64 > 0 && !part_put(m, ctx, 0xAC) {
        return false;
    }
    if !zeros_put(m, ctx, 0xB0, [T7, T8]) {
        return false;
    }
    let g = &mut ctx.gpr;
    g[T9] = lw(m, sp, 0xB4);
    g[A0] = g[S3];
    g[A1] = lw(m, sp, 0xA8);
    if g[T9] as i64 > 0 && !part_put(m, ctx, 0xB4) {
        return false;
    }
    if !zeros_put(m, ctx, 0xB8, [T7, T8]) {
        return false;
    }
    let g = &mut ctx.gpr;
    g[T9] = lw(m, sp, 0xBC);
    g[A0] = g[S3];
    g[T6] = lw(m, sp, 0xA8);
    g[T7] = lw(m, sp, 0xB4);
    if g[T9] as i64 > 0 {
        g[A1] = addu(g[T6], g[T7]);
        let count = g[T9];
        if !text_put(m, ctx, count) {
            return false;
        }
        let g = &mut ctx.gpr;
        g[T8] = lw(m, sp, 0xCC);
        g[T6] = lw(m, sp, 0xBC);
        g[T7] = addu(g[T8], g[T6]);
        sw(m, sp, 0xCC, g[T7]);
    }
    let g = &mut ctx.gpr;
    g[T9] = lw(m, sp, 0xC0);
    g[T8] = slt(0, g[T9]);
    if g[T8] != 0 && !same_put(m, ctx, ctx.gpr[T9], S5, [T6, T7]) {
        return false;
    }
    let g = &mut ctx.gpr;
    g[T9] = lw(m, sp, 0xD0);
    g[T6] = lw(m, sp, 0xC8);
    g[T8] = g[T9] & 4;
    g[T7] = slt(0, g[T6]);
    g[T8] == 0 || g[T7] == 0 || same_put(m, ctx, ctx.gpr[T6], S7, [T9, T8])
}

/// The text at `a1`, its count (in `t9`) at `sp + count`.
unsafe fn part_put(m: &mut Mem, ctx: &mut RecompContext, count: i32) -> bool {
    let sp = ctx.gpr[SP];
    if !text_put(m, ctx, ctx.gpr[T9]) {
        return false;
    }
    let g = &mut ctx.gpr;
    g[T6] = lw(m, sp, 0xCC);
    g[T7] = lw(m, sp, count);
    g[T8] = addu(g[T6], g[T7]);
    sw(m, sp, 0xCC, g[T8]);
    true
}

/// As many zeros as `[sp + count]`.
unsafe fn zeros_put(m: &mut Mem, ctx: &mut RecompContext, count: i32, registers: [usize; 2]) -> bool {
    let g = &mut ctx.gpr;
    g[T9] = lw(m, g[SP], count);
    g[T6] = slt(0, g[T9]);
    g[T6] == 0 || same_put(m, ctx, ctx.gpr[T9], S5, registers)
}

/// `func_800937D0()` (libultra's `__osPiCreateAccessQueue`, by shape): the queue [`PI_ACCESS`] is made
/// ([`func_800880E0`], its message at `0x8014C4D0`), `[0x800A7FB0]` = 1, and the message put there
/// (`osSendMesg`).
///
/// Frame (`sp - 0x18`): `ra` at `+0x14`, restored. Leaves the callees' registers.
///
/// Domain: canonical `sp` in RDRAM.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_800937D0(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x18i64) as u64);
    let sp = g[SP];
    sw(m, sp, 0x14, g[RA]);
    (g[T6], g[AT]) = (1, li(0x800A_0000));
    sw(m, li(0x800A_7FB0), 0, 1);
    call_with(m, ctx, imports::func_800880E0, &[li(PI_ACCESS), li(0x8014_C4D0), 1]);
    call_with(m, ctx, imports::func_8008C930, &[li(PI_ACCESS), 0, 0]);
    let g = &mut ctx.gpr;
    g[RA] = lw(m, sp, 0x14);
    g[SP] = addu(sp, 0x18);
}

/// `func_80093820()` (libultra's `__osPiGetAccess`, by shape): the cartridge bus is asked for: its queue
/// `0x8014C4D8` made if there is none ([`func_800937D0`], `[0x800A7FB0]`), its message taken, waiting
/// ([`func_80087E80`]).
///
/// Frame (`sp - 0x20`): `ra` at `+0x14`, restored; the message at `+0x1C`. Leaves the callee's registers.
///
/// Domain: the callees' (the message comes).
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80093820(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[T6] = lw(m, li(0x800A_7FB0), 0);
    g[SP] = addu(g[SP], (-0x20i64) as u64);
    let sp = g[SP];
    sw(m, sp, 0x14, g[RA]);
    if g[T6] == 0 {
        call(imports::func_800937D0, m, ctx);
    }
    call_with(m, ctx, imports::func_80087E80, &[li(0x8014_C4D8), addu(sp, 0x1C), 1]);
    let g = &mut ctx.gpr;
    g[RA] = lw(m, sp, 0x14);
    g[SP] = addu(sp, 0x20);
}

/// `func_80093864()` (libultra's `__osPiRelAccess`, by shape): the bus is free again: the message goes
/// back to [`PI_ACCESS`] (`osSendMesg`).
///
/// Frame (`sp - 0x18`): `ra` at `+0x14`, restored. Leaves the callee's registers.
///
/// Domain: the queue made ([`func_800937D0`]).
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80093864(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x18i64) as u64);
    let sp = g[SP];
    sw(m, sp, 0x14, g[RA]);
    call_with(m, ctx, imports::func_8008C930, &[li(PI_ACCESS), 0, 0]);
    let g = &mut ctx.gpr;
    g[RA] = lw(m, sp, 0x14);
    g[SP] = addu(sp, 0x18);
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

/// `func_80093E3C()` (libultra's `__osTimerInterrupt`, by shape): the counter's interrupt has come: what
/// has gone by since the last one is taken off the first timer of the list. If that has time left, the next interrupt
/// is asked for ([`func_80093FB4`]). If not, it leaves the list, its message goes to its queue (if it has one,
/// without waiting for room), it goes back in if it runs again and again ([`func_80094028`]), and the next
/// one is looked at. With an empty list the interrupt is switched off (Compare 0, `func_80097980`)
/// and the time kept is 0; with one that was empty to begin with nothing is done.
///
/// QUIRK: the time that has gone by after a timer ran out isn't taken off the next one: that has only what passed
/// since this look at the counter.
///
/// Frame (`sp - 0x28`): `ra` at `+0x14`, restored; the timer's time's address at `+0x18`, what has gone by at
/// `+0x1C`, the count at `+0x20`, the timer at `+0x24`. Leaves the callees' registers.
///
/// Domain: the callees'; a list of timers that go round.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80093E3C(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x28i64) as u64);
    let sp = g[SP];
    sw(m, sp, 0x14, g[RA]);
    g[T6] = lw(m, li(TIMER_LIST), 0);
    g[T7] = lw(m, g[T6], 0);
    let any = g[T7] != g[T6];
    while any {
        let g = &mut ctx.gpr;
        g[T8] = lw(m, li(TIMER_LIST), 0);
        g[T9] = lw(m, g[T8], 0);
        sw(m, sp, 0x24, g[T9]);
        if g[T9] == g[T8] {
            call_with(m, ctx, imports::func_80097980, &[0]);
            ctx.gpr[AT] = li(0x8015_0000);
            sw(m, li(TIMER_COUNT), 0, 0);
            break;
        }
        call(imports::func_8008C550, m, ctx);
        let g = &mut ctx.gpr;
        sw(m, sp, 0x20, g[V0]);
        g[T1] = lw(m, li(TIMER_COUNT), 0);
        g[T0] = lw(m, sp, 0x20);
        let t = lw(m, sp, 0x24);
        g[T2] = subu(g[T0], g[T1]);
        sw(m, sp, 0x1C, g[T2]);
        sw(m, li(TIMER_COUNT), 0, g[T0]);
        g[T6] = lw(m, t, 0x10);
        (g[T3], g[T4], g[T9]) = (g[T2], 0, t);
        g[T7] = lw(m, t, 0x14);
        g[T5] = g[T3];
        g[AT] = sltu(g[T5], g[T7]);
        if g[T6] != 0 || g[AT] != 0 {
            g[T8] = addu(t, 0x10);
            sw(m, sp, 0x18, g[T8]);
            (g[T3], g[T2]) = (lw(m, t, 0x14), lw(m, t, 0x10));
            g[AT] = sltu(g[T3], g[T5]);
            g[T0] = subu(g[T2], g[AT]);
            g[T1] = subu(g[T3], g[T5]);
            sw(m, t, 0x14, g[T1]);
            sw(m, t, 0x10, g[T0]);
            g[T6] = t;
            let left = [lw(m, t, 0x10), lw(m, t, 0x14)];
            call_with(m, ctx, imports::func_80093FB4, &left);
            break;
        }
        (g[T8], g[T2]) = (lw(m, t, 0), lw(m, t, 4));
        sw(m, g[T2], 0, g[T8]);
        (g[T3], g[T4]) = (t, lw(m, t, 4));
        g[T5] = lw(m, t, 0);
        sw(m, g[T5], 4, g[T4]);
        (g[T0], g[T1], g[T9], g[T7]) = (t, t, t, t);
        sw(m, t, 0, 0);
        sw(m, t, 4, 0);
        g[T6] = lw(m, t, 0x18);
        if g[T6] != 0 {
            let sent = [g[T6], lw(m, t, 0x1C), 0];
            call_with(m, ctx, imports::func_8008C930, &sent);
        }
        let g = &mut ctx.gpr;
        g[T7] = lw(m, sp, 0x24);
        (g[T8], g[T9]) = (lw(m, g[T7], 8), lw(m, g[T7], 0xC));
        if g[T8] != 0 || g[T9] != 0 {
            sw(m, g[T7], 0x10, g[T8]);
            sw(m, g[T7], 0x14, g[T9]);
            let t = lw(m, sp, 0x24);
            call_with(m, ctx, imports::func_80094028, &[t]);
        }
    }
    let g = &mut ctx.gpr;
    g[RA] = lw(m, sp, 0x14);
    g[SP] = addu(sp, 0x28);
}

/// `func_80093FB4(counts)` (libultra's `__osSetTimerIntr`, by shape; 64 bits in `a0`, `a1`): the counter's next
/// interrupt is to come `counts` from now: the count (`osGetCount`) is kept (`[0x8014C520]`) and the low
/// word of the sum goes to Compare (`func_80097980`), interrupts off meanwhile ([`func_8008CA80`],
/// [`func_8008CAA0`]).
///
/// Frame (`sp - 0x28`): `ra` at `+0x14`, restored; the mask at `+0x1C`, the sum at `+0x20`; `counts` in its home slots.
/// Leaves the callees' registers.
///
/// Domain: canonical `sp` in RDRAM.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80093FB4(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x28i64) as u64);
    let sp = g[SP];
    for (off, r) in [(0x14, RA), (0x28, A0), (0x2C, A1)] {
        sw(m, sp, off, g[r]);
    }
    call(imports::func_8008CA80, m, ctx);
    sw(m, sp, 0x1C, ctx.gpr[V0]);
    call(imports::func_8008C550, m, ctx);
    let g = &mut ctx.gpr;
    sw(m, li(TIMER_COUNT), 0, g[V0]);
    g[T6] = lw(m, li(TIMER_COUNT), 0);
    (g[T1], g[T0]) = (lw(m, sp, 0x2C), lw(m, sp, 0x28));
    (g[T9], g[T8]) = (g[T6], 0);
    g[T3] = addu(g[T9], g[T1]);
    g[AT] = sltu(g[T3], g[T1]);
    g[T2] = addu(g[AT], g[T0]);
    sw(m, sp, 0x20, g[T2]);
    sw(m, sp, 0x24, g[T3]);
    let at = g[T3];
    call_with(m, ctx, imports::func_80097980, &[at]);
    let was = lw(m, sp, 0x1C);
    call_with(m, ctx, imports::func_8008CAA0, &[was]);
    let g = &mut ctx.gpr;
    g[RA] = lw(m, sp, 0x14);
    g[SP] = addu(sp, 0x28);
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

/// `func_80094C80(mq, block, to)` (libultra's `osEepromRead`, by shape): the 8 bytes of the EEPROM's block `block`
/// (a byte) go to `to`. With the serial interface to itself ([`func_800905F0`]) the EEPROM is asked what it is
/// ([`func_800950F4`]); if there is none 8 is returned (or the error), -1 for a block past the end of a
/// 4 Kbit one (64). Once it isn't writing any more ([`eeprom_ready`]) the block is asked for ([`func_80094E44`]) and,
/// without an error (else that is returned), its bytes copied one by one.
///
/// Frame (`sp - 0x50`): `s0`..`s2`, `ra` at `+0x18`..`+0x24`, restored; the answer at `+0x30`, the status at `+0x3C`, the
/// result at `+0x4C`; `block` in its home slot. Leaves the callees' registers.
///
/// Domain: the callees'; `to` in RDRAM; an EEPROM that is done some time.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80094C80(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    const SAVED: [(i32, usize); 4] = [(0x1C, S1), (0x24, RA), (0x20, S2), (0x18, S0)];
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x50i64) as u64);
    let sp = g[SP];
    for (off, r) in SAVED {
        sw(m, sp, off, g[r]);
    }
    (g[S1], g[S0], g[S2]) = (li(EEPROM_RAM), g[A2], g[A0]);
    sw(m, sp, 0x54, g[A1]);
    if eeprom_ready(m, ctx, (S2, None), addu(sp, 0x3C), 0x57, A0) {
        let block = lbu(m, sp, 0x57);
        call_with(m, ctx, imports::func_80094E44, &[block]);
        eeprom_asked(m, ctx, S2, 4);
        let g = &mut ctx.gpr;
        g[S1] = li(EEPROM_RAM + 4);
        let answer = addu(sp, 0x30);
        (g[T5], g[T7]) = (answer, lw(m, g[S1], 4));
        g[AT] = lw(m, g[S1], 8);
        eeprom_answer(m, answer);
        g[V0] = lbu(m, sp, 0x31);
        g[T8] = g[V0] & 0xC0;
        g[A0] = sra(g[T8], 4);
        (g[V0], g[V1]) = (answer, addu(answer, 8));
        while g[A0] == 0 && g[V0] != g[V1] {
            for (k, r) in [T0, T1, T2, T3].into_iter().enumerate() {
                g[r] = lbu(m, g[V0], 4 + k as i32);
                sb(m, g[S0], k as i32, g[r]);
            }
            (g[V0], g[S0]) = (addu(g[V0], 4), addu(g[S0], 4));
        }
    }
    sw(m, sp, 0x4C, ctx.gpr[A0]);
    call(imports::func_80090634, m, ctx);
    let g = &mut ctx.gpr;
    g[V0] = lw(m, sp, 0x4C);
    for (off, r) in SAVED {
        g[r] = lw(m, sp, off);
    }
    g[SP] = addu(sp, 0x50);
}

/// Where the EEPROM's records and answers are (`__osEepPifRam`).
const EEPROM_RAM: u32 = 0x8014_C530;

/// The start of [`func_80094C80`] and [`func_80094ED0`]: the serial interface is taken, the EEPROM asked
/// for its status at `status` ([`func_800950F4`], `mq` in a register; another keeps the address), and if there is one and it has the block
/// in the byte `sp + slot`, asked again until it has stopped writing (bit 7 of the status' third byte): true. The error is left in `error`.
unsafe fn eeprom_ready(m: &mut Mem, ctx: &mut RecompContext, (queue, keeps): (usize, Option<usize>), status: u64, slot: i32, error: usize) -> bool {
    let (sp, mq) = (ctx.gpr[SP], ctx.gpr[queue]);
    call(imports::func_800905F0, m, ctx);
    if let Some(r) = keeps {
        ctx.gpr[r] = status;
    }
    call_with(m, ctx, imports::func_800950F4, &[mq, status]);
    let g = &mut ctx.gpr;
    g[error] = g[V0];
    if g[V0] == 0 {
        g[T6] = lhu(m, status, 0);
        g[T8] = lbu(m, sp, slot);
        g[T7] = g[T6] & 0xC000;
        g[AT] = 0xC000;
        if g[T7] == 0x8000 {
            g[AT] = slt(g[T8], 0x40);
            if g[AT] == 0 {
                g[error] = u64::MAX;
            }
        } else {
            g[T9] = g[T8];
            if g[T7] == 0xC000 {
                // (Every byte is a block of the 16 Kbit one.)
                g[AT] = 1;
            } else {
                g[error] = 8;
            }
        }
    }
    g[T0] = lbu(m, status, 2);
    if g[error] != 0 {
        return false;
    }
    g[T1] = g[T0] & 0x80;
    let mut writing = g[T1] != 0;
    while writing {
        call_with(m, ctx, imports::func_800950F4, &[mq, status]);
        let g = &mut ctx.gpr;
        g[T2] = lbu(m, status, 2);
        g[T3] = g[T2] & 0x80;
        writing = g[T3] != 0;
    }
    true
}

/// The EEPROM's record goes to the PIF and its answer is fetched, each waited for on the queue in the register `queue`; the
/// last command is `command`.
unsafe fn eeprom_asked(m: &mut Mem, ctx: &mut RecompContext, queue: usize, command: u64) {
    let mq = ctx.gpr[queue];
    call_with(m, ctx, imports::func_800907D0, &[1, li(EEPROM_RAM)]);
    call_with(m, ctx, imports::func_80087E80, &[mq, 0, 1]);
    call_with(m, ctx, imports::func_800907D0, &[0, li(EEPROM_RAM)]);
    g_set(ctx, &[(T4, command), (AT, li(0x8015_0000))]);
    sb(m, li(LAST_COMMAND), 0, command);
    call_with(m, ctx, imports::func_80087E80, &[mq, 0, 1]);
}

/// The EEPROM's answer, 12 bytes, copied to `to`.
fn eeprom_answer(m: &mut Mem, to: u64) {
    for k in [0, 4, 8] {
        let w = lw(m, li(EEPROM_RAM + 4), k);
        sw(m, to, k, w);
    }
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

/// `func_80094ED0(mq, block, from)` (libultra's `osEepromWrite`, by shape): as [`func_80094C80`], the 8 bytes
/// at `from` are written to the block ([`func_80095048`]). Returns 0 or the error.
///
/// Frame (`sp - 0x48`): `s0`, `s1`, `ra` at `+0x14`..`+0x1C`, restored; the status at `+0x2C`, the answer at `+0x30`, the
/// result at `+0x44`; `block`, `from` in their home slots. Leaves the callees' registers.
///
/// Domain: the callees'; an EEPROM that is done some time.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80094ED0(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x48i64) as u64);
    let sp = g[SP];
    for (off, r) in [(0x1C, RA), (0x18, S1), (0x14, S0), (0x4C, A1), (0x50, A2)] {
        sw(m, sp, off, g[r]);
    }
    g[S1] = g[A0];
    if eeprom_ready(m, ctx, (S1, Some(S0)), addu(sp, 0x2C), 0x4F, V1) {
        let what = [lbu(m, sp, 0x4F), lw(m, sp, 0x50)];
        call_with(m, ctx, imports::func_80095048, &what);
        eeprom_asked(m, ctx, S1, 5);
        let g = &mut ctx.gpr;
        g[A3] = li(EEPROM_RAM + 4);
        (g[T5], g[T8], g[AT]) = (addu(sp, 0x30), lw(m, g[A3], 4), lw(m, g[A3], 8));
        eeprom_answer(m, addu(sp, 0x30));
        g[V1] = lbu(m, sp, 0x31);
        g[T9] = g[V1] & 0xC0;
        g[T0] = sra(g[T9], 4);
        sw(m, sp, 0x44, g[T0]);
    } else {
        sw(m, sp, 0x44, ctx.gpr[V1]);
    }
    call(imports::func_80090634, m, ctx);
    let g = &mut ctx.gpr;
    g[V0] = lw(m, sp, 0x44);
    for (off, r) in [(0x1C, RA), (0x14, S0), (0x18, S1)] {
        g[r] = lw(m, sp, off);
    }
    g[SP] = addu(sp, 0x48);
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

/// `func_800950F4(mq, status)` (libultra's `osEepromStatus`, by shape): the EEPROM is asked what it is: the record
/// `FF 01 03 00` after four channels without one goes to the PIF (`0x8014C530`, cleared) and the
/// answer is fetched, each waited for on `mq`; the last command is 0xFE. At `status` the errors `+3` (the top two bits of
/// the third byte, at bits 2 and 3), its kind, a halfword (the two bytes swapped: bit 15 an EEPROM, bit 14 of 16
/// Kbit) and its state `+2` (bit 7: writing). Returns the errors, or -1 if the second transfer
/// couldn't start (nothing at `status` then).
///
/// Frame (`sp - 0x30`): `ra` at `+0x14`, restored; the 8 bytes at `+0x1C`, what the start returned at `+0x2C`; the
/// arguments in their home slots. Leaves the callees' registers and the C's own.
///
/// Domain: the callees'; `status` in RDRAM.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_800950F4(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x30i64) as u64);
    let (sp, ram) = (g[SP], li(EEPROM_RAM));
    for (off, r) in [(0x14, RA), (0x30, A0), (0x34, A1)] {
        sw(m, sp, off, g[r]);
    }
    for k in 0..16 {
        sw(m, ram, 4 * k, 0);
    }
    sw(m, ram, 0x3C, 1);
    (g[T6], g[T7], g[T8], g[T9], g[T0], g[T1], g[T2], g[T3]) = (1, 0xFF, 1, 3, 0xFF, 0xFF, 0xFF, 0xFF);
    for (off, b) in (0x1C..).zip([0xFF, 1, 3, 0, 0xFF, 0xFF, 0xFF, 0xFF]) {
        sb(m, sp, off, b);
    }
    (g[T4], g[V0], g[V1]) = (addu(sp, 0x1C), addu(ram, 0xC), 4);
    (g[AT], g[T7], g[T8]) = (lw(m, sp, 0x1C), lw(m, sp, 0x20), 0xFE);
    sw(m, ram, 4, g[AT]);
    sw(m, ram, 8, g[T7]);
    sb(m, ram, 0xC, g[T8]);
    let wait = |m: &mut Mem| [lw(m, sp, 0x30), 0, 1];
    call_with(m, ctx, imports::func_800907D0, &[1, ram]);
    let args = wait(m);
    call_with(m, ctx, imports::func_80087E80, &args);
    g_set(ctx, &[(T9, 0xFE), (AT, li(0x8015_0000))]);
    sb(m, li(LAST_COMMAND), 0, 0xFE);
    call_with(m, ctx, imports::func_800907D0, &[0, ram]);
    sw(m, sp, 0x2C, ctx.gpr[V0]);
    let args = wait(m);
    call_with(m, ctx, imports::func_80087E80, &args);
    let g = &mut ctx.gpr;
    g[V1] = lw(m, sp, 0x2C);
    g[AT] = li(0x8015_0000);
    g[V0] = g[V1];
    if g[V1] == 0 {
        sw(m, ram, 0, 0);
        (g[A0], g[T0]) = (lw(m, sp, 0x34), addu(sp, 0x1C));
        (g[AT], g[T2]) = (lw(m, ram, 4), lw(m, ram, 8));
        sw(m, sp, 0x1C, g[AT]);
        sw(m, sp, 0x20, g[T2]);
        g[T3] = lbu(m, sp, 0x1E);
        g[T6] = g[T3] & 0xC0;
        g[T5] = sra(g[T6], 4);
        sb(m, g[A0], 3, g[T5]);
        (g[T4], g[T8]) = (lbu(m, sp, 0x21), lbu(m, sp, 0x20));
        g[V1] = g[T5] & 0xFF;
        g[T7] = sll(g[T4], 8);
        g[T9] = g[T7] | g[T8];
        sh(m, g[A0], 0, g[T9]);
        g[T1] = lbu(m, sp, 0x22);
        sb(m, g[A0], 2, g[T1]);
        g[V0] = g[V1];
    }
    g[RA] = lw(m, sp, 0x14);
    g[SP] = addu(sp, 0x30);
}

/// `func_800958D4()` (a part of libultra's video interrupt or timers, by shape): the message
/// `[0x80149D44]` is put on the queue `[0x80149D40]`, if there is one and it has room, and the first
/// thread waiting for one may run ([`func_8008D274`], [`func_8008D22C`]): `osSendMesg` without its
/// interrupt mask or wait.
///
/// Frame (`sp - 0x18`): `ra` at `+0x14`, restored. Leaves the scratch registers as the C does.
///
/// Domain: the queue as the OS keeps one (a size above 0, else a `break` at 0), the callees'.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_800958D4(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[A0] = lw(m, li(0x8014_9D40), 0);
    g[SP] = addu(g[SP], (-0x18i64) as u64);
    let sp = g[SP];
    sw(m, sp, 0x14, g[RA]);
    let queue = g[A0];
    if queue != 0 {
        g[V1] = lw(m, queue, 8);
        g[A1] = lw(m, queue, 0x10);
        g[AT] = slt(g[V1], g[A1]);
        g[T8] = li(0x8015_0000);
        if g[AT] != 0 {
            g[T6] = lw(m, queue, 0xC);
            g[T9] = lw(m, queue, 0x14);
            g[T8] = lw(m, li(0x8014_9D44), 0);
            g[T7] = addu(g[T6], g[V1]);
            if g[A1] == 0 {
                imports::runtime::do_break(0x8009_5938);
            }
            if g[A1] == u64::MAX && g[T7] == li(0x8000_0000) {
                imports::runtime::do_break(0x8009_5950);
            }
            g[AT] = li(0x8000_0000);
            (_, g[V0]) = div(g[T7], g[A1]);
            g[T0] = sll(g[V0], 2);
            g[T1] = addu(g[T9], g[T0]);
            sw(m, g[T1], 0, g[T8]);
            g[T2] = lw(m, queue, 8);
            g[T3] = addu(g[T2], 1);
            g[T4] = lw(m, queue, 0);
            sw(m, queue, 8, g[T3]);
            g[T5] = lw(m, g[T4], 0);
            if g[T5] != 0 {
                call(imports::func_8008D274, m, ctx);
                let thread = ctx.gpr[V0];
                call_with(m, ctx, imports::func_8008D22C, &[li(0x800A_7BB8), thread]);
            }
        }
    }
    let g = &mut ctx.gpr;
    g[RA] = lw(m, sp, 0x14);
    g[SP] = addu(sp, 0x18);
}

/// `func_80095990(t)` (libultra's `osDestroyThread`, by shape): with interrupts off, thread `t` (the
/// running one if 0) is taken off its queue (`+8`, [`func_8008CAC0`]) unless it is the running one asked
/// for by 0 or is stopped (state 1), then off the list of all threads (`0x800A7BBC`, linked by `+0xC`,
/// its end the one of priority -1). If it was the running one another is started (`func_8008D284`).
///
/// QUIRK: the running thread asked for by its own address, and not stopped, is searched on its queue all
/// the same (`+8` as it was).
///
/// Frame (`sp - 0x38`): `s0`..`s2`, `ra` at `+0x18`..`+0x24`, restored; `t` in its home slot. Leaves the
/// callees' registers.
///
/// Domain: `t` and the lists in RDRAM; the list of all threads ends with a priority of -1.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80095990(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    let sp = addu(g[SP], (-0x38i64) as u64);
    g[SP] = sp;
    sw(m, sp, 0x24, g[RA]);
    sw(m, sp, 0x38, g[A0]);
    sw(m, sp, 0x20, g[S2]);
    sw(m, sp, 0x1C, g[S1]);
    sw(m, sp, 0x18, g[S0]);
    call(imports::func_8008CA80, m, ctx);
    let g = &mut ctx.gpr;
    g[T6] = lw(m, sp, 0x38);
    g[S0] = g[V0];
    if g[T6] != 0 {
        g[T8] = lw(m, sp, 0x38);
        g[AT] = 1;
        g[T9] = lhu(m, g[T8], 0x10);
        if g[T9] != g[AT] {
            let args = [lw(m, g[T8], 8), g[T8]];
            call_with(m, ctx, imports::func_8008CAC0, &args);
        }
    } else {
        g[T7] = lw(m, li(RUNNING_THREAD), 0);
        sw(m, sp, 0x38, g[T7]);
    }
    let g = &mut ctx.gpr;
    g[T0] = lw(m, li(ALL_THREADS), 0);
    g[T1] = lw(m, sp, 0x38);
    if g[T0] == g[T1] {
        g[T2] = lw(m, g[T0], 0xC);
        g[AT] = li(0x800A_0000);
        sw(m, li(ALL_THREADS), 0, g[T2]);
    } else {
        g[S1] = lw(m, li(ALL_THREADS), 0);
        g[AT] = u64::MAX;
        g[T3] = lw(m, g[S1], 4);
        if g[T3] != g[AT] {
            loop {
                g[S2] = lw(m, g[S1], 0xC);
                g[T4] = lw(m, sp, 0x38);
                if g[S2] == g[T4] {
                    g[T5] = lw(m, g[T4], 0xC);
                    sw(m, g[S1], 0xC, g[T5]);
                    break;
                }
                g[S1] = g[S2];
                g[T6] = lw(m, g[S1], 4);
                g[AT] = u64::MAX;
                if g[T6] == g[AT] {
                    break;
                }
            }
        }
    }
    g[T9] = lw(m, li(RUNNING_THREAD), 0);
    g[T7] = lw(m, sp, 0x38);
    if g[T7] == g[T9] {
        call(imports::func_8008D284, m, ctx);
    }
    ctx.gpr[A0] = ctx.gpr[S0];
    call(imports::func_8008CAA0, m, ctx);
    let g = &mut ctx.gpr;
    g[RA] = lw(m, sp, 0x24);
    g[S0] = lw(m, sp, 0x18);
    g[S1] = lw(m, sp, 0x1C);
    g[S2] = lw(m, sp, 0x20);
    g[SP] = addu(sp, 0x38);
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

/// `func_80095AC0(change, samples)` (libaudio's `_doModFunc`, by shape): how far a triangle wave is
/// after `samples` more: its place `+0x14` goes on by `+0x10` a sample, 4 less past 2, and `f0` is
/// (the place without its sign, less 1) by the height `+0x1C`: from -height to height.
///
/// QUIRK: only 4 is taken away, once: a place past 6 stays past 2.
///
/// Leaves `at` and the float registers as the C does. Frameless.
///
/// Domain: `change` in RDRAM, no NaN there or in the results (the C stops).
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80095AC0(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let (g, f) = (&mut ctx.gpr, &mut ctx.fpr);
    let change = g[A0];
    let (step, place) = (f32::from_bits(lw(m, change, 0x10) as u32), f32::from_bits(lw(m, change, 0x14) as u32));
    f[8].set_fl(fpu::cvt_s_w(g[A1] as u32, fpu::NEAREST));
    f[16].set_fl(place);
    f[10].set_fl(step * f[8].fl());
    f[18].set_fl(place + f[10].fl());
    f[0].set_d(f64::from(f[18].fl()));
    if f[0].d() > 2.0 {
        f[16].set_d(f[0].d() - 4.0);
        f[10].set_fl(fpu::cvt_s_d(f[16].d(), fpu::NEAREST));
        f[2].set_fl(f[10].fl());
    } else {
        f[2].set_fl(f[18].fl());
    }
    sw(m, change, 0x14, u64::from(f[2].u32l()));
    f[6].set_fl(0.0);
    if f[2].fl() < 0.0 {
        f[2].set_fl(-f[2].fl());
    }
    f[4].set_d(f64::from(f[2].fl()));
    g[AT] = li(0x3FF0_0000);
    f[8].set_d(1.0);
    f[16].set_d(f[4].d() - 1.0);
    f[10].set_u32l(lw(m, change, 0x1C) as u32);
    f[2].set_fl(fpu::cvt_s_d(f[16].d(), fpu::NEAREST));
    f[0].set_fl(f[10].fl() * f[2].fl());
}

/// How many controllers are asked, a byte, and what is said to them: the controllers' block, whose
/// last word is 1 to have it carried out; the byte of what was asked last.
const PADS_ASKED: u32 = 0x8014_9CB1;
const PAD_BLOCK: u32 = 0x8014_D720;
const PAD_COMMAND: u32 = 0x8014_9CB0;

/// `func_80095B68(filter, buffer, count, commands)` (libaudio's `_filterBuffer`, by shape): the RSP's
/// commands that put the `count` samples of its memory at `buffer` through a low-pass filter
/// ([`func_8008D7D0`]'s): buffer in and out the same; the 0x20 bytes of coefficients at `filter + 8`;
/// the filter itself with the strength `+2` and the state `[+0x28]`, first time or not by `+0x2C`, which
/// is 0 from then on. The end of the commands in `v0`.
///
/// Frame (`sp - 0x28`): `ra` at `+0x14`, restored; `+0x18`, `+0x24` the third command and its end; two
/// arguments in their home slots. Leaves the scratch registers as the C does.
///
/// Domain: `filter`, its state and `commands` in RDRAM ([`func_80088360`]'s).
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80095B68(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x28i64) as u64);
    let (sp, filter, commands) = (g[SP], g[A0], g[A3]);
    sw(m, sp, 0x14, g[RA]);
    g[V0] = g[A1] & 0xFFFF;
    g[T6] = g[V0] | 0x0800_0000;
    g[T7] = sll(g[V0], 16);
    g[T8] = sll(g[A2], 1);
    g[T9] = g[T8] & 0xFFFF;
    g[T1] = g[T7] | g[T9];
    g[T2] = 0x0B00_0020;
    g[T0] = filter;
    g[AT] = 0x0800_0000;
    sw(m, commands, 0, g[T6]);
    sw(m, commands, 4, g[T1]);
    sw(m, commands, 8, g[T2]);
    sw(m, sp, 0x28, filter);
    sw(m, sp, 0x34, commands);
    call_with(m, ctx, imports::func_80088360, &[addu(filter, 8)]);
    let g = &mut ctx.gpr;
    g[A3] = lw(m, sp, 0x34);
    g[T0] = lw(m, sp, 0x28);
    g[V1] = addu(g[A3], 0x10);
    g[T3] = addu(g[V1], 8);
    sw(m, g[A3], 0xC, g[V0]);
    sw(m, sp, 0x24, g[T3]);
    g[AT] = 0x0E00_0000;
    g[T4] = lw(m, g[T0], 0x2C);
    g[T5] = g[T4] & 0xFF;
    g[T6] = g[T5] << 16;
    g[T7] = lh(m, g[T0], 2);
    g[T8] = g[T6] | g[AT];
    g[T9] = g[T7] & 0xFFFF;
    g[T1] = g[T8] | g[T9];
    sw(m, g[V1], 0, g[T1]);
    sw(m, sp, 0x18, g[V1]);
    let state = lw(m, g[T0], 0x28);
    call_with(m, ctx, imports::func_80088360, &[state]);
    let g = &mut ctx.gpr;
    g[A1] = lw(m, sp, 0x18);
    g[T0] = lw(m, sp, 0x28);
    sw(m, g[A1], 4, g[V0]);
    sw(m, g[T0], 0x2C, 0);
    g[RA] = lw(m, sp, 0x14);
    g[V0] = lw(m, sp, 0x24);
    g[SP] = addu(sp, 0x28);
}

/// `func_80095C20(effect, from, buffer, count, commands)` (libaudio's `_saveBuffer`, by shape; `commands`
/// on the stack): the RSP's commands that put the `count` samples of its memory at `buffer` into the
/// effect's ring of `[effect + 0x1C]` samples at `[effect + 0x14]`, at `from` (that much on if it is before the
/// ring): a buffer set and a save, two of each and a buffer of `count` again if it goes past
/// the end. The end of the commands in `v0`.
///
/// Frame (`sp - 0x60`): `s0`, `ra` at `+0x18`, `+0x1C`, restored; what is kept over the callee at `+0x24` to
/// `+0x4C` and in home slots. Leaves the scratch registers as the C does.
///
/// Domain: `effect` and `commands` in RDRAM, the ring there ([`func_80088360`]'s).
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80095C20(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    const SET: u64 = 0x0800_0000;
    const SAVE: u64 = 0x0600_0000;
    let past = ring_place(m, &mut ctx.gpr);
    let g = &mut ctx.gpr;
    let (sp, commands, buffer) = (g[SP], g[T0], g[T5]);
    if !past {
        g[T6] = sll(buffer, 16);
        g[T7] = g[A2] & 0xFFFF;
        g[T8] = g[T6] | g[T7];
        sw(m, commands, 0, SET);
        sw(m, commands, 4, g[T8]);
        (g[V1], g[T9]) = (g[S0], SAVE);
        sw(m, g[V1], 0, SAVE);
        sw(m, sp, 0x30, g[V1]);
        g[S0] = addu(g[S0], 8);
        let from = g[A1];
        call_with(m, ctx, imports::func_80088360, &[from]);
        let g = &mut ctx.gpr;
        g[V1] = lw(m, sp, 0x30);
        sw(m, g[V1], 4, g[V0]);
    } else {
        // Up to the ring's end.
        g[T3] = subu(g[T1], g[A1]);
        g[T8] = sra(g[T3], 1);
        g[T3] = sll(g[T8], 1);
        g[T8] = g[T3] & 0xFFFF;
        g[T7] = sll(buffer, 16);
        g[T9] = g[T7] | g[T8];
        sw(m, commands, 0, SET);
        sw(m, commands, 4, g[T9]);
        (g[T4], g[T6]) = (g[S0], SAVE);
        sw(m, g[T4], 0, SAVE);
        ring_kept(m, g, T3);
        g[S0] = addu(g[S0], 8);
        let from = g[A1];
        call_with(m, ctx, imports::func_80088360, &[from]);
        // The rest from its start.
        let g = &mut ctx.gpr;
        ring_back(m, g, T3);
        g[V1] = g[S0];
        sw(m, g[T4], 4, g[V0]);
        sw(m, g[V1], 0, SET);
        g[T7] = subu(g[A3], g[T1]);
        g[T9] = addu(g[T3], g[T5]);
        g[T6] = sll(g[T9], 16);
        g[T8] = sra(g[T7], 1);
        g[T9] = sll(g[T8], 1);
        g[T7] = g[T9] & 0xFFFF;
        g[T8] = g[T6] | g[T7];
        g[S0] = addu(g[S0], 8);
        sw(m, g[V1], 4, g[T8]);
        (g[A1], g[T9]) = (g[S0], SAVE);
        sw(m, g[A1], 0, SAVE);
        let ring = lw(m, g[T2], 0x14);
        sw(m, sp, 0x3C, g[A1]);
        g[S0] = addu(g[S0], 8);
        call_with(m, ctx, imports::func_80088360, &[ring]);
        let g = &mut ctx.gpr;
        g[A1] = lw(m, sp, 0x3C);
        g[A2] = lw(m, sp, 0x2C);
        (g[V1], g[T6]) = (g[S0], SET);
        sw(m, g[A1], 4, g[V0]);
        g[T7] = g[A2] & 0xFFFF;
        sw(m, g[V1], 4, g[T7]);
        sw(m, g[V1], 0, SET);
        g[S0] = addu(g[S0], 8);
    }
    let g = &mut ctx.gpr;
    g[RA] = lw(m, sp, 0x1C);
    g[V0] = g[S0];
    g[S0] = lw(m, sp, 0x18);
    g[SP] = addu(sp, 0x60);
}

/// The start of [`func_80095C20`] and [`func_80095DA8`]: the frame, the place `a1` within the ring, its end
/// `t1`, how many bytes `a2` and where they end `a3`; whether that is past the ring's end. The
/// effect in `t2`, the buffer in `t5`, the count in `t3`, the commands in `t0`, the next in `s0`.
fn ring_place(m: &mut Mem, g: &mut [u64; 32]) -> bool {
    g[SP] = addu(g[SP], (-0x60i64) as u64);
    let sp = g[SP];
    sw(m, sp, 0x1C, g[RA]);
    sw(m, sp, 0x18, g[S0]);
    g[V1] = lw(m, g[A0], 0x1C);
    g[V0] = lw(m, g[A0], 0x14);
    g[T0] = lw(m, sp, 0x70);
    g[T6] = sll(g[V1], 1);
    (g[T2], g[T5], g[T3]) = (g[A0], g[A2], g[A3]);
    g[T1] = addu(g[V0], g[T6]);
    if g[A1] < g[V0] {
        g[A1] = addu(g[A1], g[T6]);
    }
    g[A2] = sll(g[T3], 1);
    g[A3] = addu(g[A2], g[A1]);
    g[AT] = sltu(g[T1], g[A3]);
    g[S0] = addu(g[T0], 8);
    g[AT] != 0
}

/// What the two keep in the frame over the callee, `first` how many bytes there are up to the
/// ring's end.
const RING_KEPT: [(i32, usize); 6] = [(0x68, T5), (0x44, T4), (0x60, T2), (0x4C, T1), (0x28, A3), (0x2C, A2)];

fn ring_kept(m: &mut Mem, g: &[u64; 32], first: usize) {
    for (off, r) in RING_KEPT {
        sw(m, g[SP], off, g[r]);
    }
    sw(m, g[SP], 0x24, g[first]);
}

/// [`ring_kept`] read again, but for `a2`.
fn ring_back(m: &Mem, g: &mut [u64; 32], first: usize) {
    for (off, r) in &RING_KEPT[..5] {
        g[*r] = lw(m, g[SP], *off);
    }
    g[first] = lw(m, g[SP], 0x24);
}

/// `func_80095DA8(effect, from, buffer, count, commands)` (libaudio's `_loadBuffer`, by shape): the other
/// way of [`func_80095C20`]: `count` samples of the ring, from `from`, to the RSP's memory at `buffer`; a
/// buffer of `count` in the end either way.
///
/// Frame and domain as [`func_80095C20`]'s.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80095DA8(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    const SET: u64 = 0x0800_0000;
    const LOAD: u64 = 0x0400_0000;
    let past = ring_place(m, &mut ctx.gpr);
    let g = &mut ctx.gpr;
    let (sp, commands, buffer) = (g[SP], g[T0], g[T5]);
    if !past {
        g[T9] = buffer & 0xFFFF;
        g[AT] = SET;
        g[T6] = g[T9] | SET;
        g[A3] = g[A2] & 0xFFFF;
        sw(m, commands, 4, g[A3]);
        sw(m, commands, 0, g[T6]);
        (g[V1], g[T7]) = (g[S0], LOAD);
        sw(m, g[V1], 0, LOAD);
        sw(m, sp, 0x28, g[A3]);
        sw(m, sp, 0x34, g[V1]);
        g[S0] = addu(g[S0], 8);
        let from = g[A1];
        call_with(m, ctx, imports::func_80088360, &[from]);
        let g = &mut ctx.gpr;
        g[V1] = lw(m, sp, 0x34);
        g[A3] = lw(m, sp, 0x28);
        sw(m, g[V1], 4, g[V0]);
    } else {
        g[T7] = buffer & 0xFFFF;
        g[AT] = SET;
        g[T3] = subu(g[T1], g[A1]);
        g[T9] = sra(g[T3], 1);
        g[T8] = g[T7] | SET;
        g[T6] = sll(g[T9], 1);
        g[T7] = g[T6] & 0xFFFF;
        sw(m, commands, 0, g[T8]);
        sw(m, commands, 4, g[T7]);
        (g[T4], g[T8]) = (g[S0], LOAD);
        sw(m, g[T4], 0, LOAD);
        ring_kept(m, g, T6);
        g[S0] = addu(g[S0], 8);
        let from = g[A1];
        call_with(m, ctx, imports::func_80088360, &[from]);
        let g = &mut ctx.gpr;
        ring_back(m, g, T3);
        g[T9] = addu(g[T3], g[T5]);
        g[T6] = g[T9] & 0xFFFF;
        g[AT] = SET;
        g[T7] = g[T6] | SET;
        g[T8] = subu(g[A3], g[T1]);
        g[T9] = sra(g[T8], 1);
        g[V1] = g[S0];
        sw(m, g[T4], 4, g[V0]);
        sw(m, g[V1], 0, g[T7]);
        g[T6] = sll(g[T9], 1);
        g[T7] = g[T6] & 0xFFFF;
        g[S0] = addu(g[S0], 8);
        sw(m, g[V1], 4, g[T7]);
        (g[A1], g[T8]) = (g[S0], LOAD);
        sw(m, g[A1], 0, LOAD);
        let ring = lw(m, g[T2], 0x14);
        sw(m, sp, 0x3C, g[A1]);
        g[S0] = addu(g[S0], 8);
        call_with(m, ctx, imports::func_80088360, &[ring]);
        let g = &mut ctx.gpr;
        g[A1] = lw(m, sp, 0x3C);
        g[A2] = lw(m, sp, 0x2C);
        sw(m, g[A1], 4, g[V0]);
        g[A3] = g[A2] & 0xFFFF;
    }
    let g = &mut ctx.gpr;
    (g[V1], g[T8]) = (g[S0], SET);
    sw(m, g[V1], 0, SET);
    sw(m, g[V1], 4, g[A3]);
    g[RA] = lw(m, sp, 0x1C);
    g[V0] = addu(g[S0], 8);
    g[S0] = lw(m, sp, 0x18);
    g[SP] = addu(sp, 0x60);
}

/// `func_80095F34(effect, line, buffer, count, commands)` (libaudio's `_loadOutputBuffer`, by shape): the
/// audio commands that get `count` samples of an echo's line to `buffer` ([`func_80095DA8`]), from
/// `[effect + 0x18]` less the line's output `+4`; the commands' end returned. With a resampler (`[line + 0x24]`)
/// the line's length wavers ([`func_80095AC0`]): `1 - wavers / length` (to a 32768th) times `count` samples are
/// loaded to 0x280, the part of one kept at `+0x20`, and resampled by that rate from there, begun anew if its
/// `+0x24` says so (0 after it), its state at `+0x14` ([`func_80088360`]); `[line + 0x18]` is how many more or
/// fewer were taken than given.
///
/// Frame (`sp - 0x60`): the commands for the callee at `+0x10`; `s0`, `s1`, `ra` at `+0x1C`..`+0x24`, restored;
/// what is kept over the callees at `+0x28`..`+0x5C`; `effect` at `+0x60`, `buffer` in its home slot. Leaves the
/// callees' registers.
///
/// Domain: with a resampler a line that has a length; the callees'.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80095F34(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x60i64) as u64);
    let (sp, effect, line, count) = (g[SP], g[A0], g[A1], g[A3]);
    for (off, r) in [(0x24, RA), (0x20, S1), (0x1C, S0), (0x68, A2)] {
        sw(m, sp, off, g[r]);
    }
    g[T6] = lw(m, line, 0x24);
    (g[S0], g[S1], g[T2]) = (line, count, effect);
    if g[T6] == 0 {
        g[T6] = lw(m, line, 4);
        g[T7] = lw(m, effect, 0x18);
        g[T9] = lw(m, sp, 0x70);
        g[T8] = subu(0, g[T6]);
        g[T4] = sll(g[T8], 1);
        let (at, buffer) = (addu(g[T7], g[T4]), lw(m, sp, 0x68));
        sw(m, sp, 0x10, g[T9]);
        call_with(m, ctx, imports::func_80095DA8, &[effect, at, buffer, count]);
        ctx.gpr[V1] = ctx.gpr[V0];
    } else {
        wavering_loaded(m, ctx);
    }
    let g = &mut ctx.gpr;
    for (off, r) in [(0x24, RA), (0x1C, S0), (0x20, S1)] {
        g[r] = lw(m, sp, off);
    }
    g[SP] = addu(sp, 0x60);
    g[V0] = g[V1];
}

/// [`func_80095F34`] with a resampler: the line in `s0`, the count in `s1`, the effect in `t2`.
unsafe fn wavering_loaded(m: &mut Mem, ctx: &mut RecompContext) {
    let g = &mut ctx.gpr;
    let (sp, effect, line, count) = (g[SP], g[T2], g[S0], g[S1]);
    (g[T7], g[T8]) = (lw(m, line, 4), lw(m, line, 0));
    g[T9] = subu(g[T7], g[T8]);
    sw(m, sp, 0x38, g[T9]);
    sw(m, sp, 0x60, effect);
    call_with(m, ctx, imports::func_80095AC0, &[line, count]);
    let (g, f) = (&mut ctx.gpr, &mut ctx.fpr);
    g[T4] = lw(m, sp, 0x38);
    f[14].set_fl(32768.0);
    g[AT] = li(0x3FF0_0000);
    f[8].set_fl(fpu::cvt_s_w(g[T4] as u32, fpu::NEAREST));
    f[10].set_fl(f[0].fl() / f[8].fl());
    f[16].set_fl(f[10].fl() * f[14].fl());
    g[T6] = s32(fpu::trunc_w_s(f[16].fl()));
    // (In 32768ths.)
    f[6].set_u32l(g[T6] as u32);
    f[8].set_fl(fpu::cvt_s_w(f[6].u32l(), fpu::NEAREST));
    f[10].set_fl(f[8].fl() / f[14].fl());
    f[8].set_u32l(count as u32);
    f[16].set_d(f64::from(f[10].fl()));
    f[10].set_fl(fpu::cvt_s_w(f[8].u32l(), fpu::NEAREST));
    f[4].set_d(1.0);
    f[18].set_d(f[4].d() - f[16].d());
    f[2].set_fl(fpu::cvt_s_d(f[18].d(), fpu::NEAREST));
    f[4].set_fl(f[2].fl() * f[10].fl());
    sw(m, sp, 0x44, u64::from(f[2].u32l()));
    let resampler = lw(m, line, 0x24);
    f[6].set_u32l(lw(m, resampler, 0x20) as u32);
    f[12].set_fl(f[6].fl() + f[4].fl());
    f[16].set_u32l(fpu::trunc_w_s(f[12].fl()));
    let many = s32(f[16].u32l());
    f[18].set_u32l(many as u32);
    f[8].set_fl(fpu::cvt_s_w(f[18].u32l(), fpu::NEAREST));
    f[10].set_fl(f[12].fl() - f[8].fl());
    sw(m, resampler, 0x20, u64::from(f[10].u32l()));
    let [ahead, output] = [lw(m, line, 0x18), lw(m, line, 4)];
    g[T7] = lw(m, effect, 0x18);
    sw(m, sp, 0x2C, many);
    g[T4] = subu(output, ahead);
    g[T5] = subu(0, g[T4]);
    g[T6] = sll(g[T5], 1);
    g[T0] = addu(g[T7], g[T6]);
    g[T9] = lw(m, sp, 0x70);
    // (The samples before it to an address of 8.)
    g[T8] = sra(g[T0] & 7, 1);
    let odd = sll(g[T8], 1);
    sw(m, sp, 0x28, odd);
    (g[V0], g[V1], g[T1], g[T3]) = (resampler, g[T8], many, odd);
    sw(m, sp, 0x10, g[T9]);
    let args = [effect, subu(g[T0], odd), 0x280, addu(many, g[T8])];
    call_with(m, ctx, imports::func_80095DA8, &args);

    let (g, f) = (&mut ctx.gpr, &mut ctx.fpr);
    let command = g[V0];
    g[T3] = lw(m, sp, 0x28);
    g[T4] = addu(g[T3], 0x280);
    g[T5] = g[T4] & 0xFFFF;
    sw(m, command, 0, g[T5] | li(0x0800_0000));
    g[T8] = lw(m, sp, 0x68);
    g[T4] = sll(count, 1);
    g[T5] = g[T4] & 0xFFFF;
    g[T9] = sll(g[T8], 16);
    sw(m, command, 4, g[T9] | g[T5]);
    f[4].set_fl(32768.0);
    f[6].set_u32l(lw(m, sp, 0x44) as u32);
    let next = addu(command, 8);
    sw(m, sp, 0x30, next);
    let resampler = lw(m, line, 0x24);
    f[16].set_fl(f[6].fl() * f[4].fl());
    g[AT] = li(0x0500_0000);
    g[T7] = lw(m, resampler, 0x24);
    g[V1] = addu(command, 0x10);
    g[T6] = g[T7] & 0xFF;
    g[T8] = sll(g[T6], 16);
    f[18].set_u32l(fpu::trunc_w_s(f[16].fl()));
    g[T9] = s32(f[18].u32l()) & 0xFFFF;
    g[T4] = g[T8] | g[AT];
    g[T5] = g[T4] | g[T9];
    sw(m, command, 8, g[T5]);
    g[T7] = lw(m, line, 0x24);
    let kept = lw(m, g[T7], 0x14);
    sw(m, sp, 0x5C, g[V1]);
    call_with(m, ctx, imports::func_80088360, &[kept]);
    let g = &mut ctx.gpr;
    (g[T6], g[T1], g[V1]) = (lw(m, sp, 0x30), lw(m, sp, 0x2C), lw(m, sp, 0x5C));
    sw(m, g[T6], 4, g[V0]);
    g[T8] = lw(m, line, 0x24);
    sw(m, g[T8], 0x24, 0);
    g[T4] = lw(m, line, 0x18);
    g[T9] = addu(g[T4], g[T1]);
    g[T5] = subu(g[T9], count);
    sw(m, line, 0x18, g[T5]);
}

/// The entry `k` of a pack's directory, which begins at the block `first`, to `to`; the block's number in
/// the register `r` too. Whether it went wrong.
unsafe fn entry_read(m: &mut Mem, ctx: &mut RecompContext, pack: u64, first: u64, k: u64, to: u64, r: usize) -> bool {
    ctx.gpr[r] = addu(first, k) & 0xFFFF;
    let block = ctx.gpr[r];
    pack_read(m, ctx, pack, block, to)
}

/// Whether the pack can be asked: it is the one it was ([`func_80091280`]), its first bank is chosen
/// ([`func_80091FD0`]; `r` the one that was). Else what went wrong is in `v0`.
unsafe fn pack_ready(m: &mut Mem, ctx: &mut RecompContext, pack: u64, r: usize) -> bool {
    call_with(m, ctx, imports::func_80091280, &[pack]);
    if ctx.gpr[V0] != 0 {
        return false;
    }
    ctx.gpr[r] = lbu(m, pack, 0x65);
    ctx.gpr[A0] = pack;
    ctx.gpr[r] == 0 || !bank_chosen(m, ctx, pack, 0)
}

/// `func_80096158(effect, number, value)` (libaudio's `alFxParam`, by shape): one of the 8 settings of
/// one of an effect's delay lines (0x28 bytes each at `[effect + 0x20]`), by `number - 2`, the line its
/// eighth; `value` a pointer to a word `x`:
/// - 0, 1: the input `+0` and the output `+4`, `x` cut to a multiple of 8;
/// - 2, 3, 4: the halfwords `+0xA`, `+8`, `+0xC`;
/// - 5: how fast it wavers `+0x10` = `x / 1000 * 2 /` the driver's rate (`[[0x800A6990] + 0x44]`), a float;
/// - 6: how far `+0x1C` = `x / [0x800AE160]` of the delay, output less input as unsigned, a float;
/// - 7: with a filter `[+0x20]` its strength `x`, its coefficients made ([`func_8008D7D0`]).
///
/// Returns 0. Frame (`sp - 0x18`): `ra` at `+0x14`, restored. Leaves the scratch registers as the C does.
///
/// QUIRK: numbers 0 and 1 are the settings 6 and 7 of the first line.
///
/// Domain: the line in RDRAM; no NaN by the driver's rate of 0; the callee's.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80096158(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let (g, f) = (&mut ctx.gpr, &mut ctx.fpr);
    g[V1] = addu(g[A1], (-2i64) as u64);
    g[SP] = addu(g[SP], (-0x18i64) as u64);
    let sp = g[SP];
    sw(m, sp, 0x14, g[RA]);
    g[A3] = g[A0];
    g[T0] = lw(m, g[A2], 0);
    let which = g[V1] & 7;
    // (The jump table's entry's address, as N64Recomp has it.)
    g[AT] = addu(li(0x800B_0000), 4 * which);
    g[T6] = addu(g[AT], (-0x1EC0i64) as u64);
    match which {
        0 => {
            g[AT] = (-8i64) as u64;
            g[T7] = g[T0] & g[AT];
            let line = delay_line(m, g, [T8, T9, T1, T2]);
            sw(m, line, 0, g[T7]);
        }
        1 => {
            g[AT] = (-8i64) as u64;
            g[T3] = g[T0] & g[AT];
            let line = delay_line(m, g, [T4, T5, T6, T9]);
            sw(m, line, 4, g[T3]);
        }
        2 => {
            let line = delay_line(m, g, [T5, T4, T6, T3]);
            sh(m, line, 0xA, g[T0]);
        }
        3 => {
            let line = delay_line(m, g, [T8, T1, T7, T2]);
            sh(m, line, 8, g[T0]);
        }
        4 => {
            let line = delay_line(m, g, [T9, T1, T8, T7]);
            sh(m, line, 0xC, g[T0]);
        }
        5 => {
            g[AT] = li(0x447A_0000);
            f[8].set_fl(1000.0);
            f[6].set_fl(fpu::cvt_s_w(g[T0] as u32, fpu::NEAREST));
            g[T2] = lw(m, li(0x800A_6990), 0);
            g[T4] = lw(m, g[T2], 0x44);
            f[10].set_fl(f[6].fl() / f[8].fl());
            f[18].set_u32l(g[T4] as u32);
            f[4].set_d(f64::from(g[T4] as i32));
            f[0].set_d(f64::from(f[10].fl()));
            f[16].set_d(f[0].d() + f[0].d());
            f[6].set_d(f[16].d() / f[4].d());
            f[8].set_fl(fpu::cvt_s_d(f[6].d(), fpu::NEAREST));
            let line = delay_line(m, g, [T5, T6, T3, T1]);
            sw(m, line, 0x10, u64::from(f[8].u32l()));
        }
        6 => {
            let line = delay_line(m, g, [T9, T8, T7, V0]);
            g[T2] = lw(m, line, 4);
            g[T4] = lw(m, line, 0);
            g[T6] = subu(g[T2], g[T4]);
            f[10].set_u32l(g[T6] as u32);
            f[6].set_fl(fpu::cvt_s_w(g[T0] as u32, fpu::NEAREST));
            f[18].set_d(f64::from(g[T6] as i32));
            if (g[T6] as i64) < 0 {
                f[16].set_d(4_294_967_296.0);
                f[18].set_d(f[18].d() + f[16].d());
            }
            g[AT] = li(0x800B_0000);
            f[10].u64 = ld(m, li(0x800A_E160), 0);
            f[8].set_d(f64::from(f[6].fl()));
            f[16].set_d(f[8].d() / f[10].d());
            f[4].set_d(f[18].d() * f[16].d());
            f[6].set_fl(fpu::cvt_s_d(f[4].d(), fpu::NEAREST));
            sw(m, line, 0x1C, u64::from(f[6].u32l()));
        }
        _ => {
            let line = delay_line(m, g, [T3, V0, T5, T1]);
            g[A1] = lw(m, line, 0x20);
            if g[A1] != 0 {
                sh(m, g[A1], 0, g[T0]);
                g[T8] = lw(m, g[A3], 0x20);
                g[T9] = addu(g[T8], g[T5]);
                let filter = lw(m, g[T9], 0x20);
                call_with(m, ctx, imports::func_8008D7D0, &[filter]);
            }
        }
    }
    let g = &mut ctx.gpr;
    g[RA] = lw(m, sp, 0x14);
    g[SP] = addu(sp, 0x18);
    g[V0] = 0;
}

/// The delay line of the setting `v1` of the effect `a3` ([`func_80096158`]), in the registers the
/// lines, its number (cut toward 0), that by 0x28 and itself.
fn delay_line(m: &Mem, g: &mut [u64; 32], [lines, number, by, line]: [usize; 4]) -> u64 {
    g[lines] = lw(m, g[A3], 0x20);
    g[number] = sra(g[V1], 3);
    if (g[V1] as i64) < 0 {
        g[AT] = addu(g[V1], 7);
        g[number] = sra(g[AT], 3);
    }
    g[by] = sll(g[number].wrapping_mul(5), 3);
    g[line] = addu(g[lines], g[by]);
    g[line]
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

/// `func_800963CC(effect, out, count, offset, commands)` (libaudio's `alFxPull`, by shape; `commands` on the
/// stack): the RSP's commands of the effect bus: its source's (`[effect]`, its function `+4`), the two wet
/// buffers made one (at `0x6C0`, each by its part of the constants `0xDA83`, `0x5A82`), that saved in the effect's
/// ring at `+0x18` ([`func_80095C20`]), the buffer at `0x800` cleared and each of the `[effect + 0x24]` lines
/// (0x28 bytes each at `+0x20`) run: what the ring has from its input (`+0`) and output (`+4`) samples before is
/// loaded, to `0x140` and `0x280` or the one the line before had there ([`func_80095DA8`], [`func_80095F34`]);
/// with a coefficient `+8` the input is mixed to the output and that saved, but if the line has a filter (`+0x20`)
/// or a resampler (`+0x24`); with one at `+0xA` the output to the input, saved; the filter
/// ([`func_80095B68`]) and then the save, unless it is resampled; with a gain `+0xC` the output is mixed into the
/// sum at `0x800`. The ring goes on by `count`, round at its end (`+0x14`, `+0x1C` samples); the sum
/// goes to `0x6C0`, the wet buffer. The end of the commands.
///
/// QUIRK: the buffer of the line before is used if the ring's place as far *ahead* as its output (`+4`) is where
/// this one's input is, as far behind as `+0`: never but for no delay at all (both 0). So every line loads its own.
///
/// Frame (`sp - 0xA8`): the commands for the callees at `+0x10`; `s0`..`s7`, `fp`, `ra` at `+0x20`..`+0x44`, restored; `count`'s
/// bytes, cut to a halfword at `+0x48`, whole at `+0x50`; `+0x80` where the last output was (0). Leaves `v1`
/// the last command, `t`s of the ring and what the callees leave.
///
/// Domain: `effect`, its source, ring, lines and the commands in RDRAM; the callees'.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_800963CC(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    const KEPT: [(i32, usize); 10] = [(0x44, RA), (0x40, FP), (0x3C, S7), (0x38, S6), (0x34, S5), (0x30, S4), (0x2C, S3), (0x28, S2), (0x24, S1), (0x20, S0)];
    let g = &mut ctx.gpr;
    let (sp, effect) = (subu(g[SP], 0xA8), g[A0]);
    g[SP] = sp;
    for (off, r) in KEPT {
        sw(m, sp, off, g[r]);
    }
    g[S3] = effect;
    g[A0] = lw(m, effect, 0);
    g[T6] = lw(m, sp, 0xB8);
    sw(m, sp, 0x80, 0);
    g[S6] = g[A2];
    sw(m, sp, 0x10, g[T6]);
    g[T9] = lw(m, g[A0], 4);
    call_t9(m, ctx);
    // The two buffers made one, and that saved.
    let g = &mut ctx.gpr;
    g[S1] = sll(g[S6], 1);
    g[T1] = g[S1] & 0xFFFF;
    (g[T7], g[T8], g[T2], g[T3], g[T4]) = (0x0800_0000, 0x0C00_DA83, 0x06C0_06C0, 0x0C00_5A82, 0x0800_06C0);
    for (off, r) in [(0, T7), (4, T1), (8, T8), (0xC, T2), (0x10, T3), (0x14, T4)] {
        sw(m, g[V0], off, g[r]);
    }
    g[T5] = addu(g[V0], 0x18);
    (g[S5], g[S2]) = (0, 0x140);
    sw(m, sp, 0x10, g[T5]);
    sw(m, sp, 0x48, g[T1]);
    sw(m, sp, 0x50, g[S1]);
    let (at, count) = (lw(m, effect, 0x18), g[S6]);
    call_with(m, ctx, imports::func_80095C20, &[effect, at, 0x6C0, count]);
    let g = &mut ctx.gpr;
    g[V1] = lw(m, sp, 0x80);
    g[T6] = 0x0200_0800;
    sw(m, g[V0], 0, g[T6]);
    sw(m, g[V0], 4, g[S1]);
    g[T9] = lbu(m, effect, 0x24);
    g[S0] = addu(g[V0], 8);
    g[S7] = 0;
    if g[T9] != 0 {
        g[V0] = lw(m, effect, 0x18);
        loop {
            echo_line(m, ctx);
            let g = &mut ctx.gpr;
            g[T6] = lbu(m, effect, 0x24);
            g[T2] = lw(m, g[S1], 4);
            g[V0] = lw(m, effect, 0x18);
            g[AT] = slt(g[S7], g[T6]);
            g[T3] = sll(g[T2], 1);
            g[V1] = addu(g[V0], g[T3]);
            if g[AT] == 0 {
                break;
            }
        }
    }
    // The ring goes on.
    let g = &mut ctx.gpr;
    g[V1] = lw(m, effect, 0x1C);
    g[T9] = lw(m, effect, 0x18);
    g[T7] = lw(m, sp, 0x50);
    g[T3] = lw(m, effect, 0x14);
    g[T2] = sll(g[V1], 1);
    g[T8] = addu(g[T9], g[T7]);
    g[T4] = addu(g[T3], g[T2]);
    sw(m, effect, 0x18, g[T8]);
    if sltu(g[T4], g[T8]) != 0 {
        g[T5] = subu(g[T8], g[T2]);
        sw(m, effect, 0x18, g[T5]);
    }
    g[T6] = 0x0A00_0800;
    g[V1] = g[S0];
    sw(m, g[V1], 0, g[T6]);
    g[T9] = lw(m, sp, 0x48);
    g[AT] = 0x06C0_0000;
    g[V0] = addu(g[S0], 8);
    g[T7] = g[T9] | g[AT];
    sw(m, g[V1], 4, g[T7]);
    for (off, r) in KEPT {
        g[r] = lw(m, sp, off);
    }
    g[SP] = addu(sp, 0xA8);
}

/// The `s6` samples at `buffer` go to the effect `s3`'s ring at `at`: commands at `s0`, which goes on.
unsafe fn ring_saved(m: &mut Mem, ctx: &mut RecompContext, at: u64, buffer: u64) {
    let g = &mut ctx.gpr;
    let (effect, count) = (g[S3], g[S6]);
    sw(m, g[SP], 0x10, g[S0]);
    call_with(m, ctx, imports::func_80095C20, &[effect, at, buffer, count]);
    ctx.gpr[S0] = ctx.gpr[V0];
}

/// The commands at `s0` mix the buffer `from` into the buffer `to` (its low half) by the halfword `by`.
unsafe fn mixed(m: &mut Mem, g: &mut [u64; 32], by: u64, words: [usize; 4], from: usize, to: u64) {
    let [part, first, high, second] = words;
    g[V0] = g[S0];
    g[part] = by & 0xFFFF;
    g[high] = sll(g[from], 16);
    g[second] = g[high] | to;
    g[first] = g[part] | 0x0C00_0000;
    sw(m, g[V0], 0, g[first]);
    sw(m, g[V0], 4, g[second]);
    g[S0] = addu(g[S0], 8);
}

/// The line `s7` of the effect `s3` ([`func_800963CC`]): `s5`, `s2` the buffers of its input and output; `v0`, `v1` where the
/// ring and the last output are.
unsafe fn echo_line(m: &mut Mem, ctx: &mut RecompContext) {
    let g = &mut ctx.gpr;
    let effect = g[S3];
    g[T7] = lw(m, effect, 0x20);
    g[T8] = addu(sll(g[S7], 2), g[S7]);
    g[T8] = sll(g[T8], 3);
    g[S1] = addu(g[T7], g[T8]);
    let line = g[S1];
    g[T2] = lw(m, line, 0);
    g[T5] = lw(m, line, 4);
    g[T3] = subu(0, g[T2]);
    g[T4] = sll(g[T3], 1);
    g[T6] = subu(0, g[T5]);
    g[S4] = addu(g[V0], g[T4]);
    g[T9] = sll(g[T6], 1);
    g[FP] = addu(g[V0], g[T9]);
    if g[S4] != g[V1] {
        let (at, buffer, count) = (g[S4], g[S5], g[S6]);
        sw(m, g[SP], 0x10, g[S0]);
        call_with(m, ctx, imports::func_80095DA8, &[effect, at, buffer, count]);
        ctx.gpr[S0] = ctx.gpr[V0];
    } else {
        // It is there already, as the last line's output.
        g[T7] = g[S2];
        g[T8] = sra(sll(g[S5], 16), 16);
        g[T2] = sra(sll(g[T7], 16), 16);
        (g[S2], g[S5]) = (g[T8], g[T2]);
    }
    let g = &mut ctx.gpr;
    let (buffer, count) = (g[S2], g[S6]);
    sw(m, g[SP], 0x10, g[S0]);
    call_with(m, ctx, imports::func_80095F34, &[effect, line, buffer, count]);
    let g = &mut ctx.gpr;
    g[A0] = lh(m, line, 8);
    g[S0] = g[V0];
    if g[A0] != 0 {
        let (by, to) = (g[A0], g[S2] & 0xFFFF);
        mixed(m, g, by, [T4, T5, T9, T8], S5, to);
        g[T2] = lw(m, line, 0x24);
        if g[T2] == 0 {
            g[T3] = lw(m, line, 0x20);
            (g[A0], g[A1], g[A2]) = (effect, g[FP], g[S2]);
            if g[T3] == 0 {
                let (at, buffer) = (g[FP], g[S2]);
                ring_saved(m, ctx, at, buffer);
            }
        }
    }
    let g = &mut ctx.gpr;
    g[V1] = lh(m, line, 0xA);
    g[T5] = g[V1] & 0xFFFF;
    if g[V1] != 0 {
        let (by, to) = (g[V1], g[S5] & 0xFFFF);
        mixed(m, g, by, [T5, T6, T7, T2], S2, to);
        let (at, buffer) = (g[S4], g[S5]);
        ring_saved(m, ctx, at, buffer);
    }
    let g = &mut ctx.gpr;
    g[A0] = lw(m, line, 0x20);
    (g[A1], g[A2]) = (g[S2], g[S6]);
    if g[A0] != 0 {
        g[A3] = g[S0];
        call(imports::func_80095B68, m, ctx);
        ctx.gpr[S0] = ctx.gpr[V0];
    }
    let g = &mut ctx.gpr;
    g[T3] = lw(m, line, 0x24);
    (g[A0], g[A1], g[A2]) = (effect, g[FP], g[S2]);
    if g[T3] == 0 {
        let (at, buffer) = (g[FP], g[S2]);
        ring_saved(m, ctx, at, buffer);
    }
    let g = &mut ctx.gpr;
    g[V1] = lh(m, line, 0xC);
    g[S7] = addu(g[S7], 1);
    g[T4] = sll(g[S7], 16);
    g[S7] = sra(g[T4], 16);
    if g[V1] != 0 {
        let by = g[V1];
        mixed(m, g, by, [T5, T6, T7, T8], S2, 0x800);
    }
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

/// `func_80096790(mq, there)` (libultra's `osPfsIsPlug`, by shape): in which controllers is there a pack? With the
/// serial interface to itself ([`func_800905F0`]) all are asked for their status ([`func_80096930`]) and the
/// answer unpacked ([`func_80096A00`]). The byte `there` gets a bit for each without errors that has one (bit 0
/// of its state). Returns what the last transfer's start returned.
///
/// QUIRK: if one without a checksum error (bit 2 of the state) is found the question is asked again, up to three times in
/// all; only if all had one is it enough at once.
///
/// Frame (`sp - 0x40`): `ra` at `+0x14`, restored; how many tries at `+0x18`, the bits at `+0x1F`, how many
/// at `+0x20`, the answers at `+0x24`, a byte at `+0x37`, a message at `+0x38`, the result at `+0x3C`; the arguments in
/// their home slots. Leaves the callees' registers.
///
/// Domain: the callees'; at most 4 controllers (`[0x80149CB1]`: more go past the answers' place).
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80096790(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x40i64) as u64);
    let sp = g[SP];
    g[T6] = 3;
    for (off, r) in [(0x14, RA), (0x40, A0), (0x44, A1), (0x18, T6)] {
        sw(m, sp, off, g[r]);
    }
    sw(m, sp, 0x3C, 0);
    sb(m, sp, 0x1F, 0);
    call(imports::func_800905F0, m, ctx);
    let many = li(PADS_ASKED);
    loop {
        call_with(m, ctx, imports::func_80096930, &[0]);
        for way in [1, 0] {
            call_with(m, ctx, imports::func_800907D0, &[way, li(PAD_BLOCK)]);
            sw(m, sp, 0x3C, ctx.gpr[V0]);
            let mq = lw(m, sp, 0x40);
            call_with(m, ctx, imports::func_80087E80, &[mq, addu(sp, 0x38), 1]);
        }
        call_with(m, ctx, imports::func_80096A00, &[addu(sp, 0x37), addu(sp, 0x24)]);
        let g = &mut ctx.gpr;
        g[T7] = lbu(m, many, 0);
        sw(m, sp, 0x20, 0);
        let mut more = g[T7];
        // (The first without a checksum error ends it.)
        while more != 0 {
            g[T8] = lw(m, sp, 0x20);
            g[T9] = sll(g[T8], 2);
            g[T0] = lbu(m, addu(sp, g[T9]), 0x26);
            g[T1] = g[T0] & 4;
            if g[T1] == 0 {
                g[T2] = lw(m, sp, 0x18);
                g[T3] = addu(g[T2], u64::MAX);
                sw(m, sp, 0x18, g[T3]);
                break;
            }
            next_pad(m, g, sp, [T4, T5, T6]);
            more = g[AT];
        }
        (g[T7], g[T8]) = (lbu(m, many, 0), lw(m, sp, 0x20));
        if g[T7] == g[T8] {
            sw(m, sp, 0x18, 0);
        }
        g[T9] = lw(m, sp, 0x18);
        if (g[T9] as i64) <= 0 {
            break;
        }
    }
    let g = &mut ctx.gpr;
    g[T0] = lbu(m, many, 0);
    sw(m, sp, 0x20, 0);
    let mut more = g[T0];
    while more != 0 {
        g[T1] = lw(m, sp, 0x20);
        (g[T3], g[T2]) = (addu(sp, 0x24), sll(g[T1], 2));
        g[T4] = addu(g[T2], g[T3]);
        g[T5] = lbu(m, g[T4], 3);
        if g[T5] == 0 {
            g[T6] = lbu(m, g[T4], 2);
            g[T7] = g[T6] & 1;
            if g[T7] != 0 {
                (g[T8], g[T9]) = (lbu(m, sp, 0x1F), 1);
                g[T0] = sllv(g[T9], g[T1]);
                g[T2] = g[T8] | g[T0];
                sb(m, sp, 0x1F, g[T2]);
            }
        }
        next_pad(m, g, sp, [T3, T5, T4]);
        more = g[AT];
    }
    call(imports::func_80090634, m, ctx);
    let g = &mut ctx.gpr;
    g[T6] = lbu(m, sp, 0x1F);
    g[T7] = lw(m, sp, 0x44);
    sb(m, g[T7], 0, g[T6]);
    g[RA] = lw(m, sp, 0x14);
    g[V0] = lw(m, sp, 0x3C);
    g[SP] = addu(sp, 0x40);
}

/// [`func_80096790`]'s next controller (`sp + 0x20`): `at` whether there is one.
fn next_pad(m: &mut Mem, g: &mut [u64; 32], sp: u64, [was, now, many]: [usize; 3]) {
    g[was] = lw(m, sp, 0x20);
    g[many] = lbu(m, li(PADS_ASKED), 0);
    g[now] = addu(g[was], 1);
    sw(m, sp, 0x20, g[now]);
    g[AT] = slt(g[now], g[many]);
}

/// `func_80096930(command)` (libultra's `__osPackRequestData`, by shape): the controllers' block
/// asks each of the `[0x80149CB1]` controllers, 8 bytes each, for its status: FF, 1 byte to send, 3
/// to get, `command`'s low byte, FF FF FF FF; FE after them. The last word is 1, and `command` is
/// remembered (`[0x80149CB0]`).
///
/// Frame (`sp - 0x10`): how many, the 8 bytes, where. Leaves the scratch registers as the C does.
///
/// Domain: canonical `sp` in RDRAM.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80096930(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x10i64) as u64);
    let (sp, block) = (g[SP], li(PAD_BLOCK));
    let pads = lbu(m, li(PADS_ASKED), 0);
    g[A0] &= 0xFF;
    sb(m, li(PAD_COMMAND), 0, g[A0]);
    sw(m, block, 0x3C, 1);
    let asked = s32(0xFF01_0300 | g[A0] as u32);
    sw(m, sp, 4, asked);
    sw(m, sp, 8, u64::MAX);
    (g[AT], g[T6], g[T7], g[T9]) = (li(0x8015_0000), block, 1, 1);
    (g[T0], g[T1], g[T2], g[T3], g[T4]) = (3, 0xFF, 0xFF, 0xFF, 0xFF);
    for k in 0..pads {
        let at = addu(block, 8 * k);
        swl(m, at, 0, asked);
        swr(m, at, 3, asked);
        swl(m, at, 4, u64::MAX);
        swr(m, at, 7, u64::MAX);
        (g[AT], g[T0], g[T1], g[T2], g[T3], g[T4]) = (u64::from(k + 1 < pads), at, addu(at, 8), k, k + 1, pads);
        (g[T6], g[T7], g[T9]) = (at, addu(sp, 4), u64::MAX);
    }
    let end = addu(block, 8 * pads);
    sw(m, sp, 0, pads);
    sw(m, sp, 0xC, end);
    (g[T5], g[T8]) = (0xFE, end);
    sb(m, end, 0, 0xFE);
    g[SP] = addu(sp, 0x10);
}

/// `func_80096A00(there, status)` (libultra's `__osContGetInitData`, by shape): what the controllers
/// said to [`func_80096930`]'s question: for each of the `[0x80149CB1]`, 4 bytes at `status`: the
/// errors `+3` (the top two bits of the third byte, at bits 2 and 3) and, without any, its kind, a
/// halfword (the two bytes swapped), and its state `+2`. The byte at `there`: a bit for each without
/// errors.
///
/// Frame (`sp - 0x18`): the bits at `+7`, how many, the 8 bytes at `+0xC`, where at `+0x14`. Leaves the
/// scratch registers as the C does; `a1` after the last.
///
/// Domain: `there`, `status` and `sp` in RDRAM.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80096A00(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x18i64) as u64);
    let sp = g[SP];
    (g[T6], g[T7]) = (li(PAD_BLOCK), lbu(m, li(PADS_ASKED), 0));
    sb(m, sp, 7, 0);
    sw(m, sp, 0x14, g[T6]);
    sw(m, sp, 8, 0);
    if g[T7] != 0 {
        loop {
            g[T9] = lw(m, sp, 0x14);
            g[T8] = addu(sp, 0xC);
            g[AT] = lwl(m, g[AT], g[T9], 0);
            g[AT] = lwr(m, g[AT], g[T9], 3);
            sw(m, sp, 0xC, g[AT]);
            g[T1] = lwl(m, g[T1], g[T9], 4);
            g[T1] = lwr(m, g[T1], g[T9], 7);
            sw(m, sp, 0x10, g[T1]);
            g[T2] = lbu(m, sp, 0xE);
            g[T3] = g[T2] & 0xC0;
            g[T4] = sra(g[T3], 4);
            sb(m, g[A1], 3, g[T4]);
            g[T5] = g[T4];
            if g[T5] == 0 {
                g[T6] = lbu(m, sp, 0x11);
                g[T0] = lbu(m, sp, 0x10);
                g[T7] = sll(g[T6], 8);
                g[T8] = g[T7] | g[T0];
                sh(m, g[A1], 0, g[T8]);
                g[T9] = lbu(m, sp, 0x12);
                sb(m, g[A1], 2, g[T9]);
                g[T2] = lw(m, sp, 8);
                g[T1] = lbu(m, sp, 7);
                g[T3] = 1;
                g[T4] = sllv(1, g[T2]);
                g[T5] = g[T1] | g[T4];
                sb(m, sp, 7, g[T5]);
            }
            g[T6] = lw(m, sp, 8);
            g[T0] = lw(m, sp, 0x14);
            g[T9] = lbu(m, li(PADS_ASKED), 0);
            g[T7] = addu(g[T6], 1);
            g[T8] = addu(g[T0], 8);
            sw(m, sp, 0x14, g[T8]);
            sw(m, sp, 8, g[T7]);
            g[A1] = addu(g[A1], 4);
            g[AT] = slt(g[T7], g[T9]);
            if g[AT] == 0 {
                break;
            }
        }
    }
    g[T3] = lbu(m, sp, 7);
    sb(m, g[A0], 0, g[T3]);
    g[SP] = addu(sp, 0x18);
}

/// `func_80096AD0(a, b, count)` (libultra's `bcmp`): `v0` = 0 if the `count` bytes at `a` and `b` are the
/// same, else 1. By words from 16 bytes on, `a` unaligned if the two differ in alignment.
///
/// Leaves `a0`, `a1` after the last compared, `a2` how many were left, `a3` where that stops, `v1` the
/// last of `b`'s, `t8` and `at` as the C does. Frameless.
///
/// Domain: both in RDRAM; `count` of 0 or less compares nothing.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80096AD0(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mem, ctx) = enter(rdram, ctx);
    let g = &mut ctx.gpr;
    g[V0] = u64::from(!all_same(&mem, g));
}

/// Whether [`func_80096AD0`]'s bytes are the same.
fn all_same(m: &Mem, g: &mut [u64; 32]) -> bool {
    g[AT] = slt(g[A2], 0x10);
    if g[AT] == 0 {
        g[T8] = subu(0, g[A0]);
        let apart = (g[A0] ^ g[A1]) & 3 != 0;
        if apart {
            g[A3] = subu(0, g[A1]) & 3;
            g[A2] = subu(g[A2], g[A3]);
            if g[A3] != 0 {
                g[A3] = addu(g[A3], g[A0]);
                if !bytes_same(m, g) {
                    return false;
                }
            }
        } else {
            // Up to a word's start: what is before is the same in both registers.
            g[T8] &= 3;
            g[A2] = subu(g[A2], g[T8]);
            if g[T8] != 0 {
                g[V0] = lwl(m, g[V1], g[A0], 0);
                g[V1] = lwl(m, g[V1], g[A1], 0);
                g[A0] = addu(g[A0], g[T8]);
                g[A1] = addu(g[A1], g[T8]);
                if g[V0] != g[V1] {
                    g[AT] = (-4i64) as u64;
                    return false;
                }
            }
        }
        g[AT] = (-4i64) as u64;
        g[A3] = g[A2] & g[AT];
        g[A2] = subu(g[A2], g[A3]);
        if g[A3] != 0 {
            g[A3] = addu(g[A3], g[A0]);
            while g[A0] != g[A3] {
                let ours = lwl(m, g[V0], g[A0], 0);
                g[V0] = lwr(m, ours, g[A0], 3);
                g[V1] = lw(m, g[A1], 0);
                g[A0] = addu(g[A0], 4);
                g[A1] = addu(g[A1], 4);
                if g[V0] != g[V1] {
                    return false;
                }
            }
        }
    }
    g[A3] = addu(g[A2], g[A0]);
    (g[A2] as i64) <= 0 || bytes_same(m, g)
}

/// Whether the bytes from `a0` to `a3` (one at least) are those from `a1` on.
fn bytes_same(m: &Mem, g: &mut [u64; 32]) -> bool {
    loop {
        (g[V0], g[V1]) = (lbu(m, g[A0], 0), lbu(m, g[A1], 0));
        g[A0] = addu(g[A0], 1);
        g[A1] = addu(g[A1], 1);
        if g[V0] != g[V1] {
            return false;
        }
        if g[A0] == g[A3] {
            return true;
        }
    }
}

/// `func_80096BF0(p, kind)` (libultra's `_Litob`, by shape: a whole number in letters, for `printf`):
/// the 64-bit `[p]` in the base of the letter `kind`: 8 for `o`, 16 for `x` and `X` (its digits from
/// `0x800A80D4`, else from `0x800A80C0`), else 10; for `d` and `i` it is signed, only its size written. No
/// letters for 0 with the precision `[p + 0x24]` 0. They go to `[p + 8]`, how many to `+0x14`; `+0x10`, the
/// zeros before, makes them up to the precision, or without one (below 0) with the flag 0x10 and
/// not 4 in `+0x30` to the width `+0x28` less `+0xC`. `[p]` is what is left of the number, 0.
///
/// Frame (`sp - 0x90`): `s0`..`s3`, `ra` at `+0x1C`..`+0x2C`, restored; the number at `+0x40`, `+0x60`, a
/// division's results at `+0x50`, the letters up to `+0x90`. Leaves the scratch registers as the C does.
///
/// Domain: `p` and `[p + 8]` in RDRAM.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80096BF0(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    const SAVED: [(i32, usize); 5] = [(0x20, S1), (0x2C, RA), (0x28, S3), (0x24, S2), (0x1C, S0)];
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x90i64) as u64);
    let sp = g[SP];
    for (off, r) in SAVED {
        sw(m, sp, off, g[r]);
    }
    sw(m, sp, 0x94, g[A1]);
    let (p, kind) = (g[A0], g[A1] & 0xFF);
    g[S1] = p;
    (g[V0], g[V1]) = (kind, 0x58);
    g[S3] = li(if kind == u64::from(b'X') { 0x800A_80D4 } else { 0x800A_80C0 });
    g[T1] = match kind as u8 {
        b'o' => 8,
        b'x' | b'X' => 16,
        _ => 10,
    };
    (g[T8], g[T9]) = (lw(m, p, 0), lw(m, p, 4));
    let (mut high, mut low) = (g[T8], g[T9]);
    (sw(m, sp, 0x40, high), sw(m, sp, 0x44, low));
    if (kind == u64::from(b'd') || kind == u64::from(b'i')) && (high as i64) < 0 {
        g[T7] = low;
        g[T6] = high;
        g[AT] = sltu(low, 1);
        high = addu(!high, g[AT]);
        low = subu(0, low);
        (g[T8], g[T9]) = (high, low);
    }
    (sw(m, sp, 0x60, high), sw(m, sp, 0x64, low));
    (g[T2], g[T3], g[T0]) = (high, low, 0x17);
    g[S0] = 0x18;
    if high != 0 || low != 0 || lw(m, p, 0x24) != 0 {
        g[S0] = 0x17;
        letter_first(m, ctx);
    }
    let g = &mut ctx.gpr;
    g[S2] = addu(sp, 0x78);
    let base = g[T1];
    sw(m, sp, 0x70, base);
    call_with(m, ctx, imports::func_8008AB48, &[high, low, sra(base, 31), base]);
    let g = &mut ctx.gpr;
    g[T1] = lw(m, sp, 0x70);
    sw(m, p, 4, g[V1]);
    sw(m, p, 0, g[V0]);
    let left = [g[V0], g[V1]];
    if (left[0] as i64) >= 0 && left != [0, 0] && (g[S0] as i64) > 0 {
        letters_more(m, ctx, left);
    }
    letters_out(m, ctx);
    let g = &mut ctx.gpr;
    for (off, r) in SAVED {
        g[r] = lw(m, sp, off);
    }
    g[SP] = addu(sp, 0x90);
}

/// The last letter of [`func_80096BF0`]'s number.
unsafe fn letter_first(m: &mut Mem, ctx: &mut RecompContext) {
    let g = &mut ctx.gpr;
    let (sp, base) = (g[SP], g[T1]);
    let (high, low) = (lw(m, sp, 0x60), lw(m, sp, 0x64));
    sw(m, sp, 0x4C, g[T0]);
    sw(m, sp, 0x70, base);
    call_with(m, ctx, imports::func_8008AB0C, &[high, low, sra(base, 31), base]);
    let g = &mut ctx.gpr;
    g[T0] = lw(m, sp, 0x4C);
    g[T6] = addu(g[V1], g[S3]);
    g[T7] = lbu(m, g[T6], 0);
    g[T1] = lw(m, sp, 0x70);
    g[T8] = addu(addu(sp, 0x78), g[T0]);
    sb(m, g[T8], 0, g[T7]);
}

/// The other letters, from what is `left` of the number, till nothing is or there is no room.
unsafe fn letters_more(m: &mut Mem, ctx: &mut RecompContext, left: [u64; 2]) {
    let g = &mut ctx.gpr;
    let (sp, p, base) = (g[SP], g[S1], g[T1]);
    let base_high = sra(base, 31);
    (g[T2], g[T3], g[T4]) = (left[0], left[1], base_high);
    for (off, v) in [(0x3C, base), (0x38, base_high), (0x40, left[0]), (0x44, left[1])] {
        sw(m, sp, off, v);
    }
    loop {
        let g = &mut ctx.gpr;
        (g[T6], g[T7]) = (base_high, base);
        let (high, low) = (lw(m, sp, 0x40), lw(m, sp, 0x44));
        sw(m, sp, 0x10, base_high);
        sw(m, sp, 0x14, base);
        // (`a1` as it is.)
        let a1 = g[A1];
        call_with(m, ctx, imports::func_80097E60, &[addu(sp, 0x50), a1, high, low]);
        let g = &mut ctx.gpr;
        (g[T8], g[T9]) = (lw(m, sp, 0x50), lw(m, sp, 0x54));
        sw(m, p, 0, g[T8]);
        sw(m, p, 4, g[T9]);
        g[T3] = lw(m, sp, 0x5C);
        g[A0] = addu(g[S0], u64::MAX);
        g[S0] = g[A0];
        g[T7] = addu(g[S2], g[A0]);
        g[T5] = addu(g[T3], g[S3]);
        g[T6] = lbu(m, g[T5], 0);
        sb(m, g[T7], 0, g[T6]);
        sw(m, sp, 0x40, g[T8]);
        sw(m, sp, 0x44, g[T9]);
        if (g[T8] as i64) < 0 || g[T8] == 0 && g[T9] == 0 || (g[S0] as i64) <= 0 {
            return;
        }
    }
}

/// The letters go where they are wanted, and how many zeros before.
unsafe fn letters_out(m: &mut Mem, ctx: &mut RecompContext) {
    let g = &mut ctx.gpr;
    let p = g[S1];
    g[T4] = 0x18;
    let count = subu(0x18, g[S0]);
    sw(m, p, 0x14, count);
    let (to, from) = (lw(m, p, 8), addu(g[S2], g[S0]));
    call_with(m, ctx, imports::func_8008C2F0, &[to, from, count]);
    let g = &mut ctx.gpr;
    (g[A1], g[A0]) = (lw(m, p, 0x14), lw(m, p, 0x24));
    g[AT] = slt(g[A1], g[A0]);
    g[T5] = subu(g[A0], g[A1]);
    if g[AT] != 0 {
        sw(m, p, 0x10, g[T5]);
    }
    if (g[A0] as i64) < 0 {
        g[T6] = lw(m, p, 0x30);
        g[AT] = 0x10;
        g[T7] = g[T6] & 0x14;
        if g[T7] == 0x10 {
            (g[T8], g[T9], g[V0]) = (lw(m, p, 0x28), lw(m, p, 0xC), lw(m, p, 0x10));
            g[T2] = subu(g[T8], g[T9]);
            g[T3] = subu(g[T2], g[V0]);
            g[S0] = subu(g[T3], g[A1]);
            g[T4] = addu(g[V0], g[S0]);
            if (g[S0] as i64) > 0 {
                sw(m, p, 0x10, g[T4]);
            }
        }
    }
}

/// `func_80096E90(p, kind, digits, many, power)` (libultra's `_Genld`, by shape: a number with a point in
/// letters, for `printf`; its arguments in `s0`, `s4`, `s1`, `s3`, `s2`): the `many` letters `digits`
/// (none: the "0" at `0x800AE1C0`), the first before the point, by ten to the `power`, for the letter `kind`:
/// - `f`, and `g`, `G` with a `power` from -4 to below the precision `[p + 0x24]`: with the point where it
///   belongs ([`letters_plain`]);
/// - else with one digit before the point and the power after an `e` or `E` ([`letters_power`]).
///
/// The letters go to `[p + 8]`, in three parts of `[p + 0x14]`, `+0x18` zeros, `+0x1C`, `+0x20` zeros; the
/// zeros before, `+0x10`, fill up to the width `+0x28` with the flag 0x10 and not 4 in `+0x30`.
///
/// Frame (`sp - 0x18`): `ra` at `+0x14`, restored; `s4`, `s3`, `s2` in home slots, not restored: a static
/// function, it leaves them and `s1` changed. Leaves the scratch registers as the C does.
///
/// Domain: `p`, `digits` and `[p + 8]` in RDRAM.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80096E90(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x18i64) as u64);
    let (sp, p) = (g[SP], g[S0]);
    for (off, r) in [(0x28, S2), (0x24, S3), (0x1C, S4), (0x14, RA)] {
        sw(m, sp, off, g[r]);
    }
    g[T8] = sll(g[S3], 16);
    (g[S2], g[S3], g[S4]) = (half_of(g[S2]), half_of(g[S3]), g[S4] & 0xFF);
    g[T6] = g[S4];
    if g[S3] as i64 <= 0 {
        (g[S1], g[S3]) = (li(0x800A_E1C0), 1);
    }
    (g[V0], g[V1]) = (u64::from(b'f'), g[S4]);
    let mut plain = g[S4] == u64::from(b'f');
    if !plain {
        g[A0] = u64::from(b'g');
        g[AT] = slt(g[S2], (-4i64) as u64);
        if short(g[V1]) && g[AT] == 0 {
            g[T7] = lw(m, p, 0x24);
            g[AT] = slt(g[S2], g[T7]);
            plain = g[AT] != 0;
        }
    }
    if plain {
        letters_plain(m, ctx);
    } else {
        letters_power(m, ctx);
    }
    let g = &mut ctx.gpr;
    g[T8] = lw(m, p, 0x30);
    g[AT] = 0x10;
    g[T6] = g[T8] & 0x14;
    if g[T6] == 0x10 {
        (g[T7], g[T9], g[T6], g[V1]) = (lw(m, p, 0xC), lw(m, p, 0x14), lw(m, p, 0x18), lw(m, p, 0x28));
        g[T8] = addu(g[T7], g[T9]);
        g[T9] = lw(m, p, 0x1C);
        g[T7] = addu(g[T8], g[T6]);
        g[T6] = lw(m, p, 0x20);
        g[T8] = addu(g[T7], g[T9]);
        g[V0] = addu(g[T8], g[T6]);
        g[AT] = slt(g[V0], g[V1]);
        g[T7] = subu(g[V1], g[V0]);
        if g[AT] != 0 {
            sw(m, p, 0x10, g[T7]);
        }
    }
    g[RA] = lw(m, sp, 0x14);
    g[SP] = addu(sp, 0x18);
}

/// The low half of a word as a signed number.
fn half_of(v: u64) -> u64 {
    sra(sll(v, 16), 16)
}

/// Whether the letter asks for the shorter way (`g`, `G`).
fn short(kind: u64) -> bool {
    kind == u64::from(b'g') || kind == u64::from(b'G')
}

/// Whether [`func_80096E90`]'s number has a point: with a precision (`v0`) or the flag 8.
fn has_point(m: &Mem, g: &mut [u64; 32], [flags, bit]: [usize; 2]) -> bool {
    if g[V0] as i64 > 0 {
        return true;
    }
    g[flags] = lw(m, g[S0], 0x30);
    g[bit] = g[flags] & 8;
    g[bit] != 0
}

/// The point after what is there; the count at `off` goes on; the precision in `v0`.
fn point(m: &mut Mem, g: &mut [u64; 32], off: i32, [base, count, dot, at]: [usize; 4]) {
    let p = g[S0];
    (g[base], g[count], g[dot]) = (lw(m, p, 8), lw(m, p, 0x14), u64::from(b'.'));
    g[at] = addu(g[base], g[count]);
    sb(m, g[at], 0, g[dot]);
    (g[base], g[V0]) = (lw(m, p, off), lw(m, p, 0x24));
    g[count] = addu(g[base], 1);
    sw(m, p, off, g[count]);
}

/// `count` of the letters at `from` after what is there ([`func_8008C2F0`]).
unsafe fn letters_put(m: &mut Mem, ctx: &mut RecompContext, from: u64, count: u64) {
    let p = ctx.gpr[S0];
    let to = addu(lw(m, p, 8), lw(m, p, 0x14));
    call_with(m, ctx, imports::func_8008C2F0, &[to, from, count]);
}

/// [`func_80096E90`]'s number with its point where it belongs.
unsafe fn letters_plain(m: &mut Mem, ctx: &mut RecompContext) {
    let g = &mut ctx.gpr;
    let p = g[S0];
    g[S2] = half_of(addu(g[S2], 1));
    if g[V1] != u64::from(b'f') {
        // No more digits than there are, and none of them zeros after the point.
        (g[T6], g[V0]) = (lw(m, p, 0x30), lw(m, p, 0x24));
        g[T7] = g[T6] & 8;
        if g[T7] == 0 && (g[S3] as i64) < g[V0] as i64 {
            sw(m, p, 0x24, g[S3]);
            g[V0] = g[S3];
        }
        let left = subu(g[V0], g[S2]);
        sw(m, p, 0x24, left);
        if (left as i64) < 0 {
            sw(m, p, 0x24, 0);
        }
    }
    let (digits, before) = (g[S1], g[S2]);
    if before as i64 <= 0 {
        // "0.", zeros, the digits.
        (g[T7], g[T8], g[T6]) = (lw(m, p, 8), lw(m, p, 0x14), u64::from(b'0'));
        g[V1] = subu(0, before);
        g[T9] = addu(g[T7], g[T8]);
        sb(m, g[T9], 0, g[T6]);
        (g[T7], g[V0]) = (lw(m, p, 0x14), lw(m, p, 0x24));
        g[T8] = addu(g[T7], 1);
        sw(m, p, 0x14, g[T8]);
        if has_point(m, g, [T6, T9]) {
            point(m, g, 0x14, [T8, T6, T7, T9]);
        }
        if (g[V0] as i64) < g[V1] as i64 {
            g[S2] = half_of(subu(0, g[V0]));
            g[V1] = subu(0, g[S2]);
        }
        g[T8] = addu(g[V0], g[S2]);
        sw(m, p, 0x18, g[V1]);
        sw(m, p, 0x24, g[T8]);
        if (g[T8] as i64) < g[S3] as i64 {
            g[S3] = half_of(g[T8]);
        }
        let count = g[S3];
        (g[T7], g[T9]) = (lw(m, p, 8), lw(m, p, 0x14));
        sw(m, p, 0x1C, count);
        letters_put(m, ctx, digits, count);
        let g = &mut ctx.gpr;
        g[T8] = lw(m, p, 0x24);
        g[T6] = subu(g[T8], g[S3]);
        sw(m, p, 0x20, g[T6]);
    } else if (g[S3] as i64) < before as i64 {
        // The digits, zeros, the point.
        let count = g[S3];
        letters_put(m, ctx, digits, count);
        let g = &mut ctx.gpr;
        (g[T8], g[V0]) = (lw(m, p, 0x14), lw(m, p, 0x24));
        g[T7] = subu(before, count);
        g[T6] = addu(g[T8], count);
        sw(m, p, 0x14, g[T6]);
        sw(m, p, 0x18, g[T7]);
        if has_point(m, g, [T9, T8]) {
            point(m, g, 0x1C, [T7, T9, T6, T8]);
        }
        sw(m, p, 0x20, g[V0]);
    } else {
        // The point among the digits.
        letters_put(m, ctx, digits, before);
        let g = &mut ctx.gpr;
        (g[T7], g[V0]) = (lw(m, p, 0x14), lw(m, p, 0x24));
        g[S3] = half_of(subu(g[S3], before));
        g[T9] = addu(g[T7], before);
        sw(m, p, 0x14, g[T9]);
        if has_point(m, g, [T7, T9]) {
            point(m, g, 0x14, [T8, T7, T6, T9]);
        }
        if (g[V0] as i64) < g[S3] as i64 {
            g[S3] = half_of(g[V0]);
        }
        let count = g[S3];
        letters_put(m, ctx, addu(before, digits), count);
        let g = &mut ctx.gpr;
        (g[T7], g[T9]) = (lw(m, p, 0x14), lw(m, p, 0x24));
        g[T6] = addu(g[T7], count);
        g[T8] = subu(g[T9], count);
        sw(m, p, 0x14, g[T6]);
        sw(m, p, 0x18, g[T8]);
    }
}

/// [`func_80096E90`]'s number with a digit before the point and the power after it, at least two
/// digits of it.
unsafe fn letters_power(m: &mut Mem, ctx: &mut RecompContext) {
    let g = &mut ctx.gpr;
    let p = g[S0];
    if short(g[V1]) {
        g[V0] = lw(m, p, 0x24);
        if (g[S3] as i64) < g[V0] as i64 {
            sw(m, p, 0x24, g[S3]);
            g[V0] = g[S3];
        }
        let left = addu(g[V0], u64::MAX);
        sw(m, p, 0x24, left);
        if (left as i64) < 0 {
            sw(m, p, 0x24, 0);
        }
        g[S4] = u64::from(if g[V1] == u64::from(b'g') { b'e' } else { b'E' });
    }
    (g[T8], g[T7], g[T9]) = (lw(m, p, 8), lw(m, p, 0x14), lbu(m, g[S1], 0));
    g[S1] = addu(g[S1], 1);
    g[T6] = addu(g[T8], g[T7]);
    sb(m, g[T6], 0, g[T9]);
    (g[T8], g[V0]) = (lw(m, p, 0x14), lw(m, p, 0x24));
    g[T7] = addu(g[T8], 1);
    sw(m, p, 0x14, g[T7]);
    if has_point(m, g, [T9, T6]) {
        point(m, g, 0x14, [T7, T9, T8, T6]);
    }
    if g[V0] as i64 > 0 {
        g[S3] = half_of(addu(g[S3], u64::MAX));
        if (g[V0] as i64) < g[S3] as i64 {
            g[S3] = half_of(g[V0]);
        }
        let (from, count) = (g[S1], g[S3]);
        letters_put(m, ctx, from, count);
        let g = &mut ctx.gpr;
        (g[T6], g[T9]) = (lw(m, p, 0x14), lw(m, p, 0x24));
        g[T7] = addu(g[T6], count);
        g[T8] = subu(g[T9], count);
        sw(m, p, 0x14, g[T7]);
        sw(m, p, 0x18, g[T8]);
    }
    let g = &mut ctx.gpr;
    (g[T6], g[T7]) = (lw(m, p, 8), lw(m, p, 0x14));
    g[S1] = addu(addu(g[T6], g[T7]), 1);
    sb(m, g[S1], -1, g[S4]);
    if (g[S2] as i64) < 0 {
        g[S2] = half_of(subu(0, g[S2]));
        sb(m, g[S1], 0, u64::from(b'-'));
    } else {
        sb(m, g[S1], 0, u64::from(b'+'));
    }
    g[S1] = addu(g[S1], 1);
    if g[S2] as i64 >= 100 {
        if g[S2] as i64 >= 1000 {
            power_digit(m, g, 1000);
        }
        power_digit(m, g, 100);
    }
    power_digit(m, g, 10);
    g[T7] = g[S2];
    g[T9] = addu(g[T7], u64::from(b'0'));
    sb(m, g[S1], 0, g[T9]);
    (g[T8], g[T7]) = (lw(m, p, 8), lw(m, p, 0x14));
    g[S1] = addu(g[S1], 1);
    g[T6] = subu(g[S1], g[T8]);
    g[T9] = subu(g[T6], g[T7]);
    sw(m, p, 0x1C, g[T9]);
}

/// How many times `by` goes into the power `s2`, a letter; the rest of it left.
fn power_digit(m: &mut Mem, g: &mut [u64; 32], by: u64) {
    g[V0] = by;
    let (quotient, rest) = div(g[S2], by);
    g[S2] = half_of(rest);
    sb(m, g[S1], 0, addu(quotient, u64::from(b'0')));
    g[S1] = addu(g[S1], 1);
}

/// `func_800973F8()`: nothing. No other function calls it by its address in the code.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_800973F8(_rdram: *mut u8, _ctx: *mut RecompContext) {}

/// `func_80097400(p, letter)` (the C library's `_Ldtob`, by shape): the double at `p` in letters for
/// `printf`'s `f`, `e`, `E`, `g`, `G`: up to 19 digits of it, rounded, and its power of ten, to
/// [`func_80096E90`]. The digits it is to have (`[p + 0x24]`) are 6 if negative, 1 for 0 with `g`, `G`. For infinity or
/// NaN `"Inf"`, `"NaN"` go to `[p + 8]`, 3 letters (`[p + 0x14]`).
///
/// The number is brought to 8 digits before the point by powers of ten (a table of `10^(2^k)` at
/// `0x800AE170`), its power of 2 times `0x7597 / 100000` telling which, and its digits are taken 8 at a time.
///
/// QUIRK: the first halfword at `p` has the exponent 0x3FF afterwards. A number that isn't normal (below 2^-1022)
/// is taken as 0. With `e`, `E` and 2 or 10 digits the last may be cut, not rounded: as many are made as 6 and those
/// asked for, in eights, and up to 5 of them are zeros before the number. With `f` a number below the last digit asked
/// for is 0, however near to 1 of it (0.7 as `%.0f`).
///
/// Frame (`sp - 0xD0`): `f20` at `+0x18`, `s0`..`s5`, `ra` at `+0x24`..`+0x3C`, restored; the letter at `+0x48`, 8 digits
/// and the rest at `+0x74`, the power at `+0x9A`, a 0 and the digits from `+0xB0`; the arguments in their home
/// slots. Leaves the callees' registers.
///
/// Domain: the callees'.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80097400(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    const SAVED: [(i32, usize); 7] = [(0x3C, RA), (0x38, S5), (0x34, S4), (0x30, S3), (0x2C, S2), (0x28, S1), (0x24, S0)];
    let (g, f) = (&mut ctx.gpr, &mut ctx.fpr);
    g[SP] = addu(g[SP], (-0xD0i64) as u64);
    let (sp, p) = (g[SP], g[A0]);
    for (off, r) in SAVED {
        sw(m, sp, off, g[r]);
    }
    sd(m, sp, 0x18, f[20].u64);
    sw(m, sp, 0xD0, p);
    sw(m, sp, 0xD4, g[A1]);
    f[20].u64 = ld(m, p, 0);
    g[S5] = addu(sp, 0xB0);
    let letter = lbu(m, sp, 0xD7);
    let digits = lw(m, p, 0x24);
    if (digits as i64) < 0 {
        sw(m, p, 0x24, 6);
    } else if digits == 0 {
        sw(m, sp, 0x48, letter);
        if letter == u64::from(b'g') || letter == u64::from(b'G') {
            sw(m, p, 0x24, 1);
        }
    }

    // The exponent, 0x3FF in its place; what kind of number it is.
    let high = lhu(m, p, 0);
    let exponent = sra(high & 0x7FF0, 4);
    if exponent == 0x7FF {
        sh(m, sp, 0x9A, 0);
        let none = high & 0xF != 0 || [2, 4, 6].into_iter().any(|off| lhu(m, p, off) != 0);
        g[V1] = if none { 2 } else { 1 };
        g[V0] = g[V1];
        g[T8] = sll(g[V0], 16);
        (g[T6], g[T7], g[T9], g[AT]) = (g[V0], 3, p, 2);
        let word = li(if none { 0x800A_E1B8 } else { 0x800A_E1BC });
        sw(m, p, 0x14, 3);
        let to = lw(m, p, 8);
        call_with(m, ctx, imports::func_8008C2F0, &[to, word, 3]);
    } else {
        (g[A0], g[V1]) = (high, exponent);
        g[S3] = 0;
        if exponent != 0 {
            sh(m, p, 0, high & 0x800F | 0x3FF0);
            sh(m, sp, 0x9A, addu(exponent, (-0x3FEi64) as u64));
            sw(m, sp, 0x48, letter);
            digits_made(m, ctx);
            digits_rounded(m, &mut ctx.gpr);
        } else {
            sh(m, sp, 0x9A, 0);
            g[V0] = 0;
            g[AT] = 0x7FF;
            let one = digits == 0 && (letter == u64::from(b'g') || letter == u64::from(b'G'));
            (g[T6], g[T7], g[T8], g[T9]) = (0, if one { p } else { 6 }, 0, 0);
        }
        let g = &mut ctx.gpr;
        (g[S0], g[S4], g[S1], g[S2]) = (lw(m, sp, 0xD0), lbu(m, sp, 0xD7), g[S5], lh(m, sp, 0x9A));
        call(imports::func_80096E90, m, ctx);
    }
    let (g, f) = (&mut ctx.gpr, &mut ctx.fpr);
    f[20].u64 = ld(m, sp, 0x18);
    for (off, r) in SAVED {
        g[r] = lw(m, sp, off);
    }
    g[SP] = addu(sp, 0xD0);
}

/// The digits of [`func_80097400`]: the number in `f20`, its power of 2 at `sp + 0x9A`, where that of ten
/// goes; from `sp + 0xB1`, `s5` where they end.
unsafe fn digits_made(m: &mut Mem, ctx: &mut RecompContext) {
    let (g, f) = (&mut ctx.gpr, &mut ctx.fpr);
    let (sp, powers) = (g[SP], li(0x800A_E170));
    let p = lw(m, sp, 0xD0);
    f[2].u64 = 0;
    let letter = lw(m, sp, 0x48);
    g[T9] = lh(m, sp, 0x9A);
    g[S5] = addu(sp, 0xB1);
    if f[20].d() < 0.0 {
        f[20].set_d(-f[20].d());
    }
    g[A1] = 6;
    let power = addu(div(multu(g[T9], 0x7597).0, 100_000).0, (-4i64) as u64);
    sh(m, sp, 0x9A, power);
    let power = lh(m, sp, 0x9A);
    let mut k = 0;
    if (power as i64) < 0 {
        let up = subu(3, power) & (-4i64) as u64;
        sh(m, sp, 0x9A, subu(0, up));
        (g[A0], g[V0]) = (powers, up);
        while g[V0] as i64 > 0 {
            if g[V0] & 1 != 0 {
                f[4].u64 = ld(m, powers, 8 * k);
                f[20].set_d(f[20].d() * f[4].d());
            }
            g[V0] = sra(g[V0], 1);
            k += 1;
        }
    } else if power != 0 {
        let down = power & 0xFFFC;
        f[0].set_d(1.0);
        sh(m, sp, 0x9A, down);
        g[V0] = down;
        if down != 0 {
            g[A0] = powers;
        }
        while g[V0] as i64 > 0 {
            if g[V0] & 1 != 0 {
                f[6].u64 = ld(m, powers, 8 * k);
                f[0].set_d(f[0].d() * f[6].d());
            }
            g[V0] = sra(g[V0], 1);
            k += 1;
        }
        f[20].set_d(f[20].d() / f[0].d());
    }
    g[V1] = k as u64;
    let zero = u64::from(b'0');
    if letter == u64::from(b'f') {
        g[A1] = addu(lh(m, sp, 0x9A), 0xA);
    }
    g[T9] = lw(m, p, 0x24);
    g[S4] = addu(g[A1], g[T9]);
    g[AT] = slt(g[S4], 0x14);
    if g[AT] == 0 {
        g[S4] = 0x13;
    }
    (g[T6], g[T7], g[T8]) = (zero, letter, p);
    sb(m, sp, 0xB0, zero);
    if g[S4] as i64 > 0 {
        (g[S2], g[S3]) = (addu(sp, 0x74), zero);
        while ctx.gpr[S4] as i64 > 0 && ctx.fpr[20].d() > 0.0 {
            eight_digits(m, ctx);
        }
    }
}

/// Eight more digits of the number in `f20`, the C's `sprintf("%08d")` by hand: from the last on, by
/// [`func_80097F60`](the division by 10), then zeros.
unsafe fn eight_digits(m: &mut Mem, ctx: &mut RecompContext) {
    let (g, f) = (&mut ctx.gpr, &mut ctx.fpr);
    let (sp, zero) = (g[SP], u64::from(b'0'));
    f[8].set_u32l(fpu::trunc_w_d(f[20].d()));
    g[S4] = addu(g[S4], (-8i64) as u64);
    g[S5] = addu(g[S5], 8);
    g[S1] = s32(f[8].u32l());
    if g[S4] as i64 > 0 {
        f[10].set_u32l(g[S1] as u32);
        g[AT] = li(0x800B_0000);
        f[8].u64 = ld(m, li(0x800A_E1C8), 0);
        f[4].set_d(f64::from(f[10].u32l() as i32));
        f[6].set_d(f[20].d() - f[4].d());
        f[20].set_d(f[6].d() * f[8].d());
    }
    g[S0] = 8;
    while ctx.gpr[S1] as i64 > 0 {
        let g = &mut ctx.gpr;
        g[S0] = addu(g[S0], u64::MAX);
        if (g[S0] as i64) < 0 {
            break;
        }
        let args = [g[S2], g[S1], 0xA];
        call_with(m, ctx, imports::func_80097F60, &args);
        let g = &mut ctx.gpr;
        g[T8] = lw(m, sp, 0x78);
        g[S5] = addu(g[S5], u64::MAX);
        g[T9] = addu(g[T8], zero);
        sb(m, g[S5], 0, g[T9]);
        g[S1] = lw(m, sp, 0x74);
    }
    let (g, f) = (&mut ctx.gpr, &mut ctx.fpr);
    f[2].u64 = 0;
    g[S0] = addu(g[S0], u64::MAX);
    while g[S0] as i64 >= 0 {
        g[S5] = addu(g[S5], u64::MAX);
        sb(m, g[S5], 0, zero);
        g[S0] = addu(g[S0], u64::MAX);
    }
    g[S0] = addu(g[S0], u64::MAX);
    g[S5] = addu(g[S5], 8);
}

/// The digits of [`func_80097400`] from `sp + 0xB1` to `s5`: without the zeros they begin with, and
/// rounded to as many as there are to be: `s5` where they begin, `s3` how many, the power of ten at
/// `sp + 0x9A`.
fn digits_rounded(m: &mut Mem, g: &mut [u64; 32]) {
    let (sp, zero, nine) = (g[SP], u64::from(b'0'), u64::from(b'9'));
    let (p, letter) = (lw(m, sp, 0xD0), lw(m, sp, 0x48));
    let add = |m: &mut Mem, x: i64| {
        let power = addu(lh(m, sp, 0x9A), x as u64);
        sh(m, sp, 0x9A, power);
        power
    };
    g[S4] = addu(subu(g[S5], addu(sp, 0xB0)), u64::MAX);
    g[T9] = add(m, 7);
    g[T8] = p;
    g[S5] = addu(sp, 0xB1);
    while lbu(m, g[S5], 0) == zero {
        g[S5] = addu(g[S5], 1);
        g[S4] = addu(g[S4], u64::MAX);
        add(m, -1);
    }
    g[T7] = letter;
    g[A1] = match letter as u8 {
        b'f' => addu(lh(m, sp, 0x9A), 1),
        b'e' | b'E' => 1,
        _ => 0,
    };
    g[V0] = if letter == u64::from(b'f') { zero } else { g[A1] };
    g[T9] = lw(m, p, 0x24);
    g[T6] = sll(addu(g[A1], g[T9]), 16);
    g[S3] = sra(g[T6], 16);
    if slt(g[S4], g[S3]) != 0 {
        g[T8] = sra(sll(g[S4], 16), 16);
        g[S3] = g[T8];
    }
    g[AT] = slt(g[S3], g[S4]);
    if g[S3] as i64 <= 0 {
        return;
    }
    let mut drops = zero;
    if g[AT] != 0 {
        g[T9] = lbu(m, addu(g[S3], g[S5]), 0);
        if g[T9] >= u64::from(b'5') {
            drops = nine;
        }
    }
    (g[A0], g[A1], g[AT]) = (drops, drops, nine);
    // Those that say nothing at the end: 0, or 9 if one more is to come.
    g[V1] = addu(g[S3], u64::MAX);
    g[T6] = lbu(m, addu(g[V1], g[S5]), 0);
    if g[T6] == drops {
        loop {
            g[T9] = lbu(m, addu(g[V1], g[S5]), -1);
            g[V1] = addu(g[V1], u64::MAX);
            g[T7] = sll(addu(g[S3], u64::MAX), 16);
            g[S3] = sra(g[T7], 16);
            if g[T9] != drops {
                break;
            }
        }
    }
    g[V0] = addu(g[S5], g[V1]);
    if drops == nine {
        g[T7] = addu(lbu(m, g[V0], 0), 1);
        sb(m, g[V0], 0, g[T7]);
    }
    g[T6] = lh(m, sp, 0x9A);
    if (g[V1] as i64) < 0 {
        g[T7] = add(m, 1);
        g[T8] = sll(addu(g[S3], 1), 16);
        g[S3] = sra(g[T8], 16);
        g[S5] = addu(g[S5], u64::MAX);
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

/// `func_80097D70()` (libultra's `osYieldThread`, by shape): with interrupts off, the running thread
/// (`0x800A7BC0`) becomes runnable (state 2) and waits on the run queue (`func_8008D12C`).
///
/// Frame (`sp - 0x28`): `s0` (the interrupts' old state), `ra` at `+0x18`, `+0x1C`, restored. Leaves the
/// callees' registers.
///
/// Domain: a thread runs. The thread switch as for [`func_8008B960`].
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80097D70(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    let sp = addu(g[SP], (-0x28i64) as u64);
    g[SP] = sp;
    sw(m, sp, 0x1C, g[RA]);
    sw(m, sp, 0x18, g[S0]);
    call(imports::func_8008CA80, m, ctx);
    let g = &mut ctx.gpr;
    g[T7] = lw(m, li(RUNNING_THREAD), 0);
    g[T6] = 2;
    g[S0] = g[V0];
    g[A0] = li(RUN_QUEUE);
    sh(m, g[T7], 0x10, g[T6]);
    call(imports::func_8008D12C, m, ctx);
    ctx.gpr[A0] = ctx.gpr[S0];
    call(imports::func_8008CAA0, m, ctx);
    let g = &mut ctx.gpr;
    g[RA] = lw(m, sp, 0x1C);
    g[S0] = lw(m, sp, 0x18);
    g[SP] = addu(sp, 0x28);
}

/// `func_80097DC0()` (libultra's `osLeoDiskInit`, by shape): the handle of the disk drive's part of
/// the cartridge bus, at `0x8014D760`: kind 2, base `0xA5000000`, latency 3, page 6, release 2, pulse 6,
/// domain 1, speed word and the transfer record (0x60 bytes) 0; it goes first on the list of handles
/// `[0x800A7B9C]`, interrupts off meanwhile ([`func_8008CA80`], [`func_8008CAA0`]), and is remembered at
/// `0x8014D7D4`; in `v0`.
///
/// Frame (`sp - 0x20`): `s0`, `ra` at `+0x18`, `+0x1C`, restored. Leaves the callees' registers and the
/// scratch registers as the C does.
///
/// Domain: canonical `sp` in RDRAM; the callees'.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80097DC0(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let (handle, handles) = (li(0x8014_D760), li(0x800A_7B9C));
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x20i64) as u64);
    let sp = g[SP];
    sw(m, sp, 0x18, g[S0]);
    sw(m, sp, 0x1C, g[RA]);
    g[S0] = handle;
    (g[V0], g[V1], g[T6], g[T7], g[T8]) = (2, 6, li(0xA500_0000), 3, 1);
    for (off, v) in [(4, 2), (5, 3), (6, 6), (7, 2), (8, 6), (9, 1)] {
        sb(m, handle, off, v);
    }
    sw(m, handle, 0xC, li(0xA500_0000));
    sw(m, handle, 0x10, 0);
    call_with(m, ctx, imports::func_80092850, &[li(0x8014_D774), 0x60]);
    call(imports::func_8008CA80, m, ctx);
    let g = &mut ctx.gpr;
    (g[V1], g[AT]) = (handles, li(0x8015_0000));
    g[T9] = lw(m, handles, 0);
    sw(m, handles, 0, handle);
    sw(m, handle, 0, g[T9]);
    sw(m, li(0x8014_D7D4), 0, handle);
    let was = g[V0];
    call_with(m, ctx, imports::func_8008CAA0, &[was]);
    let g = &mut ctx.gpr;
    g[RA] = lw(m, sp, 0x1C);
    g[V0] = handle;
    g[S0] = lw(m, sp, 0x18);
    g[SP] = addu(sp, 0x20);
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

/// `func_80097F60(result, a, b)` (libultra's `ldiv`): the quotient of `a` by `b` at `result` and the
/// remainder at `+4`; `result` in `v0`.
///
/// QUIRK: with `a` positive and `b` negative the quotient (cut toward 0, not below) is one more and
/// the remainder `b` less, as if the division went down.
///
/// Leaves `v1`, `at`, `t0` the remainder and the quotient, `t6` the quotient by `b` before that, `t7` where
/// both were kept, 8 bytes below `sp`.
///
/// Domain: `b` not 0 and not `-2^31` by -1 (a `break`); `result` in RDRAM.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80097F60(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    let (a, b) = (g[A1], g[A2]);
    if b == 0 {
        imports::runtime::do_break(0x8009_7F74);
    }
    if b == u64::MAX && a == li(0x8000_0000) {
        imports::runtime::do_break(0x8009_7F8C);
    }
    let (mut quotient, _) = div(a, b);
    let (whole, _) = multu(b, quotient);
    let mut rest = subu(a, whole);
    if (quotient as i64) < 0 && (rest as i64) > 0 {
        (quotient, rest) = (addu(quotient, 1), subu(rest, b));
    }
    let kept = addu(g[SP], (-8i64) as u64);
    sw(m, kept, 0, quotient);
    sw(m, kept, 4, rest);
    sw(m, g[A0], 0, quotient);
    sw(m, g[A0], 4, rest);
    (g[V0], g[V1], g[AT], g[T0]) = (g[A0], rest, quotient, rest);
    (g[T6], g[T7]) = (whole, kept);
}

/// `func_80093C20(value)` (libultra's `__osSetFpcCsr`): FCR31 becomes `value`, and `v0` what it was. N64Recomp keeps only
/// its rounding (the lowest two bits), and the ports start each function in round to nearest, 0: so that is what `v0` gets
/// and all that `value` may ask for.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80093C20(rdram: *mut u8, ctx: *mut RecompContext) {
    let (_mem, ctx) = enter(rdram, ctx);
    assert_eq!(ctx.gpr[A0] as u32 & 3, fpu::NEAREST, "FCR31 = {:#x}: only round to nearest lasts beyond a function", ctx.gpr[A0]);
    ctx.gpr[V0] = u64::from(fpu::NEAREST);
}
