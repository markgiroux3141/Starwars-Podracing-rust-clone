//! The parts of libultra that touch the machine: device registers, the caches, the message queues that
//! make a thread wait, the start of the system and the two managers' threads (NOTES.md, "The runtime").
//!
//! Registers are reached through two hooks of whoever links this crate, [`imports::runtime::io_read`] and
//! [`imports::runtime::io_write`]: injected values in the tests (`difftest::hw`), modelled devices in the
//! `runtime` crate. What libultra keeps in RDRAM (threads, queues, the managers' records) stays there.
//!
//! These have their own list, [`PORTED`], as their C can't run on 8 MB of RDRAM alone: the oracle compiles
//! it as a probe for a buffer that covers the registers (`tests/hw_doubles.rs`, `tests/mq_doubles.rs`).
//! Cache instructions have no C at all: `hw_doubles.rs` runs the ROM's instructions one by one instead.

#![allow(non_snake_case)]

use crate::boot;
use crate::imports;
use crate::recomp::{addu, call, div, divu, enter, fpu, lbu, lhu, li, lw, reg::*, s32, sb, sd, sh, sll, slt, sltu, srl, subu, sw, RecompContext};
use crate::Ported;
use n64mem::Mem;

/// `SP_MEM_ADDR`; `SP_DRAM_ADDR`, `SP_RD_LEN`, `SP_WR_LEN`, `SP_STATUS` follow.
pub const SP_MEM_ADDR: u32 = 0xA404_0000;
pub const SP_STATUS: u32 = 0xA404_0010;
pub const SP_PC: u32 = 0xA408_0000;
/// `MI_INTR_MASK`: six bits read; written, two bits an interrupt (clear, set).
pub const MI_INTR_MASK: u32 = 0xA430_000C;
/// `VI_STATUS` (the control word); the thirteen others follow, `VI_CURRENT` (the line) at `+0x10`.
pub const VI_CONTROL: u32 = 0xA440_0000;
/// `AI_DRAM_ADDR`; `AI_LEN` follows.
pub const AI_DRAM_ADDR: u32 = 0xA450_0000;
pub const AI_STATUS: u32 = 0xA450_000C;
/// `PI_STATUS`; `PI_BSD_DOM1_LAT` and the seven after it from `+4` on.
pub const PI_STATUS: u32 = 0xA460_0010;
/// `SI_DRAM_ADDR`; `SI_PIF_ADDR_RD64B` is at `+4`, `SI_PIF_ADDR_WR64B` at `+0x10`.
pub const SI_DRAM_ADDR: u32 = 0xA480_0000;
pub const SI_STATUS: u32 = 0xA480_0018;

/// The first address that is a device's, not RDRAM's (KSEG1's `0xA0000000`..`0xA0800000` isn't used here).
pub const DEVICES: u32 = 0xA400_0000;

/// `lw` of a device's register.
fn io_lw(a: u32) -> u64 {
    // SAFETY: the hook has no requirement beyond being called on a thread of the game.
    s32(unsafe { imports::runtime::io_read(a) })
}

/// `sw` to a device's register.
fn io_sw(m: &mut Mem, a: u32, v: u64) {
    // SAFETY: `m` is the whole of RDRAM, exclusive while the hook runs.
    unsafe { imports::runtime::io_write(m.as_mut_ptr(), a, v as u32) }
}

/// `lw` where the address may be RDRAM's or a device's.
pub(crate) fn any_lw(m: &Mem, base: u64, off: i32) -> u64 {
    let a = (base as u32).wrapping_add(off as u32);
    if a >= DEVICES { io_lw(a) } else { lw(m, base, off) }
}

/// `sw` where the address may be RDRAM's or a device's.
pub(crate) fn any_sw(m: &mut Mem, base: u64, off: i32, v: u64) {
    let a = (base as u32).wrapping_add(off as u32);
    if a >= DEVICES { io_sw(m, a, v) } else { sw(m, base, off, v) }
}

/// The ports here, in address order.
pub const PORTED: &[Ported] = &[
    Ported { vram: 0x8000_0400, name: "recomp_entrypoint", func: boot::recomp_entrypoint },
    Ported { vram: 0x8000_0450, name: "func_80000450", func: boot::func_80000450 },
    Ported { vram: 0x8001_1CDC, name: "func_80011CDC", func: func_80011CDC },
    Ported { vram: 0x8001_1D60, name: "func_80011D60", func: func_80011D60 },
    Ported { vram: 0x8008_27C0, name: "func_800827C0", func: func_800827C0 },
    Ported { vram: 0x8008_7CC0, name: "func_80087CC0", func: func_80087CC0 },
    Ported { vram: 0x8008_7E80, name: "func_80087E80", func: func_80087E80 },
    Ported { vram: 0x8008_8150, name: "func_80088150", func: func_80088150 },
    Ported { vram: 0x8008_82B0, name: "func_800882B0", func: func_800882B0 },
    Ported { vram: 0x8008_83E0, name: "func_800883E0", func: func_800883E0 },
    Ported { vram: 0x8008_8AD0, name: "func_80088AD0", func: func_80088AD0 },
    Ported { vram: 0x8008_ADA0, name: "func_8008ADA0", func: func_8008ADA0 },
    Ported { vram: 0x8008_B580, name: "func_8008B580", func: func_8008B580 },
    Ported { vram: 0x8008_BC30, name: "func_8008BC30", func: func_8008BC30 },
    Ported { vram: 0x8008_BF3C, name: "func_8008BF3C", func: func_8008BF3C },
    Ported { vram: 0x8008_C7B0, name: "func_8008C7B0", func: func_8008C7B0 },
    Ported { vram: 0x8008_C930, name: "func_8008C930", func: func_8008C930 },
    Ported { vram: 0x8008_D12C, name: "func_8008D12C", func: func_8008D12C },
    Ported { vram: 0x8008_D420, name: "func_8008D420", func: func_8008D420 },
    Ported { vram: 0x8009_0500, name: "func_80090500", func: func_80090500 },
    Ported { vram: 0x8009_07D0, name: "func_800907D0", func: func_800907D0 },
    Ported { vram: 0x8009_2560, name: "func_80092560", func: func_80092560 },
    Ported { vram: 0x8009_3890, name: "func_80093890", func: func_80093890 },
    Ported { vram: 0x8009_38F0, name: "func_800938F0", func: func_800938F0 },
    Ported { vram: 0x8009_3900, name: "func_80093900", func: func_80093900 },
    Ported { vram: 0x8009_3980, name: "func_80093980", func: func_80093980 },
    Ported { vram: 0x8009_3990, name: "func_80093990", func: func_80093990 },
    Ported { vram: 0x8009_39D0, name: "func_800939D0", func: func_800939D0 },
    Ported { vram: 0x8009_3A60, name: "func_80093A60", func: func_80093A60 },
    Ported { vram: 0x8009_3C30, name: "func_80093C30", func: func_80093C30 },
    Ported { vram: 0x8009_3C80, name: "func_80093C80", func: func_80093C80 },
    Ported { vram: 0x8009_3CD0, name: "func_80093CD0", func: func_80093CD0 },
    Ported { vram: 0x8009_3D50, name: "func_80093D50", func: func_80093D50 },
    Ported { vram: 0x8009_41E0, name: "func_800941E0", func: func_800941E0 },
    Ported { vram: 0x8009_44E0, name: "func_800944E0", func: func_800944E0 },
    Ported { vram: 0x8009_47F0, name: "func_800947F0", func: func_800947F0 },
    Ported { vram: 0x8009_7950, name: "func_80097950", func: func_80097950 },
];

/// The registers a loop over the cache's lines leaves: from `t0`, 16 bytes
/// at a time, the last step the one that starts at or after `t1`.
fn lines(g: &mut [u64; 32]) {
    loop {
        g[AT] = u64::from(g[T0] < g[T1]);
        let more = g[AT] != 0;
        g[T0] = addu(g[T0], 16);
        if !more {
            break;
        }
    }
}

/// The whole data cache, line by line: `t0`, `t1` are addresses of KSEG0
/// used as line numbers; `size` holds its bytes.
fn every_line(g: &mut [u64; 32], size: usize) {
    g[T0] = li(0x8000_0000);
    g[T1] = addu(g[T0], g[size]);
    g[T1] = addu(g[T1], (-16i64) as u64);
    lines(g);
}

/// The start `osWritebackDCache` and `osInvalDCache` share: false if there
/// is nothing left to do (no bytes, a range that wraps, or the whole cache
/// done because there are 8 KB or more).
fn range(g: &mut [u64; 32]) -> bool {
    if g[A1] as i64 <= 0 {
        return false;
    }
    g[T3] = 0x2000;
    g[AT] = u64::from(g[A1] < g[T3]);
    if g[AT] == 0 {
        every_line(g, T3);
        return false;
    }
    g[T0] = g[A0];
    g[T1] = addu(g[A0], g[A1]);
    g[AT] = u64::from(g[T0] < g[T1]);
    if g[AT] == 0 {
        return false;
    }
    g[T2] = g[T0] & 0xF;
    g[T1] = addu(g[T1], (-16i64) as u64);
    true
}

/// `func_800938F0()`: `v0 = SP_STATUS`.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_800938F0(rdram: *mut u8, ctx: *mut RecompContext) {
    let (_mem, ctx) = enter(rdram, ctx);
    ctx.gpr[T6] = li(SP_MEM_ADDR);
    ctx.gpr[V0] = io_lw(SP_STATUS);
}

/// `func_80093980(v)`: `SP_STATUS = v`.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80093980(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    ctx.gpr[T6] = li(SP_MEM_ADDR);
    io_sw(m, SP_STATUS, ctx.gpr[A0]);
}

/// `func_80093990(pc)`: if the SP is halted (bit 0 of `SP_STATUS`) `SP_PC =
/// pc` and `v0 = 0`, else `v0 = -1`.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80093990(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[T6] = li(SP_MEM_ADDR);
    g[A1] = io_lw(SP_STATUS);
    g[SP] = addu(g[SP], (-8i64) as u64);
    g[T7] = g[A1] & 1;
    if g[T7] == 0 {
        g[V0] = u64::MAX;
    } else {
        g[T8] = li(SP_PC);
        io_sw(m, SP_PC, g[A0]);
        g[V0] = 0;
    }
    g[SP] = addu(g[SP], 8);
}

/// `func_80093A60()`: 1 if `SP_STATUS` has one of the bits `0x1C` (a DMA or
/// I/O under way), else 0.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80093A60(rdram: *mut u8, ctx: *mut RecompContext) {
    let (_mem, ctx) = enter(rdram, ctx);
    let g = &mut ctx.gpr;
    g[T6] = li(SP_MEM_ADDR);
    g[A0] = io_lw(SP_STATUS);
    g[SP] = addu(g[SP], (-8i64) as u64);
    g[T7] = g[A0] & 0x1C;
    g[V0] = u64::from(g[T7] != 0);
    g[SP] = addu(g[SP], 8);
}

/// `func_800939D0(direction, sp_address, address, bytes)`: -1 if the SP is
/// busy, else the two addresses and `bytes - 1` go to its registers
/// (`SP_WR_LEN` for direction 0, else `SP_RD_LEN`), and 0.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_800939D0(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x18i64) as u64);
    sw(m, g[SP], 0x14, g[RA]);
    sw(m, g[SP], 0x18, g[A0]);
    sw(m, g[SP], 0x1C, g[A1]);
    sw(m, g[SP], 0x20, g[A2]);
    sw(m, g[SP], 0x24, g[A3]);
    call(imports::func_80093A60, m, ctx);
    let g = &mut ctx.gpr;
    if g[V0] != 0 {
        g[V0] = u64::MAX;
    } else {
        g[T6] = lw(m, g[SP], 0x1C);
        g[T7] = li(SP_MEM_ADDR);
        io_sw(m, SP_MEM_ADDR, g[T6]);
        g[A0] = lw(m, g[SP], 0x20);
        call(imports::func_80088360, m, ctx);
        let g = &mut ctx.gpr;
        g[T8] = li(SP_MEM_ADDR);
        io_sw(m, SP_MEM_ADDR + 4, g[V0]);
        g[T9] = lw(m, g[SP], 0x18);
        let (bytes, less, at, off) = if g[T9] == 0 { (T0, T1, T2, 0xC) } else { (T3, T4, T5, 8) };
        g[bytes] = lw(m, g[SP], 0x24);
        g[at] = li(SP_MEM_ADDR);
        g[less] = addu(g[bytes], u64::MAX);
        io_sw(m, SP_MEM_ADDR + off, g[less]);
        g[V0] = 0;
    }
    let g = &mut ctx.gpr;
    g[RA] = lw(m, g[SP], 0x14);
    g[SP] = addu(g[SP], 0x18);
}

/// `func_8008ADA0()`: `v0 = AI_STATUS`.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8008ADA0(rdram: *mut u8, ctx: *mut RecompContext) {
    let (_mem, ctx) = enter(rdram, ctx);
    ctx.gpr[T6] = li(AI_DRAM_ADDR);
    ctx.gpr[V0] = io_lw(AI_STATUS);
}

/// `func_8008D420()`: 1 if `AI_STATUS` has its top bit (full), else 0.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8008D420(rdram: *mut u8, ctx: *mut RecompContext) {
    let (_mem, ctx) = enter(rdram, ctx);
    let g = &mut ctx.gpr;
    g[T6] = li(AI_DRAM_ADDR);
    g[A0] = io_lw(AI_STATUS);
    g[AT] = li(0x8000_0000);
    g[SP] = addu(g[SP], (-8i64) as u64);
    g[T7] = g[A0] & g[AT];
    g[V0] = u64::from(g[T7] != 0);
    g[SP] = addu(g[SP], 8);
}

/// `func_800882B0(buffer, bytes)`: -1 if the AI is full, else the buffer
/// (`0x2000` earlier if the last one ended on a multiple of that, the byte
/// `0x800A69A0`) and its size go to the AI, and 0.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_800882B0(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let ended = li(0x800A_69A0);
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x20i64) as u64);
    g[T7] = lbu(m, ended, 0);
    sw(m, g[SP], 0x20, g[A0]);
    g[T6] = lw(m, g[SP], 0x20);
    sw(m, g[SP], 0x14, g[RA]);
    sw(m, g[SP], 0x24, g[A1]);
    sw(m, g[SP], 0x1C, g[T6]);
    if g[T7] != 0 {
        g[T8] = addu(g[T6], (-0x2000i64) as u64);
        sw(m, g[SP], 0x1C, g[T8]);
    }
    g[T9] = lw(m, g[SP], 0x20);
    g[T0] = lw(m, g[SP], 0x24);
    g[T1] = addu(g[T9], g[T0]);
    g[T2] = g[T1] & 0x1FFF;
    if g[T2] == 0 {
        g[T3] = 1;
        sb(m, ended, 0, 1);
    } else {
        sb(m, ended, 0, 0);
    }
    call(imports::func_8008D420, m, ctx);
    let g = &mut ctx.gpr;
    if g[V0] != 0 {
        g[V0] = u64::MAX;
    } else {
        g[A0] = lw(m, g[SP], 0x1C);
        call(imports::func_80088360, m, ctx);
        let g = &mut ctx.gpr;
        g[T4] = li(AI_DRAM_ADDR);
        io_sw(m, AI_DRAM_ADDR, g[V0]);
        g[T5] = lw(m, g[SP], 0x24);
        g[T7] = li(AI_DRAM_ADDR);
        g[V0] = 0;
        io_sw(m, AI_DRAM_ADDR + 4, g[T5]);
    }
    let g = &mut ctx.gpr;
    g[RA] = lw(m, g[SP], 0x14);
    g[SP] = addu(g[SP], 0x20);
}

/// `func_800907D0(direction, address)`: -1 if the SI is busy (the lowest two
/// bits of `SI_STATUS`), else a transfer of the PIF's 64 bytes from (0) or to
/// `address` is started, and 0.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_800907D0(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x18i64) as u64);
    sw(m, g[SP], 0x14, g[RA]);
    sw(m, g[SP], 0x1C, g[A1]);
    g[T6] = li(SI_DRAM_ADDR);
    g[T7] = io_lw(SI_STATUS);
    g[A2] = g[A0];
    g[AT] = 1;
    g[T8] = g[T7] & 3;
    if g[T8] != 0 {
        g[V0] = u64::MAX;
    } else {
        g[A0] = lw(m, g[SP], 0x1C);
        if g[A2] == g[AT] {
            g[A1] = 0x40;
            sw(m, g[SP], 0x18, g[A2]);
            call(imports::func_80093900, m, ctx);
            ctx.gpr[A2] = lw(m, ctx.gpr[SP], 0x18);
        }
        let g = &mut ctx.gpr;
        g[A0] = lw(m, g[SP], 0x1C);
        sw(m, g[SP], 0x18, g[A2]);
        call(imports::func_80088360, m, ctx);
        let g = &mut ctx.gpr;
        g[A2] = lw(m, g[SP], 0x18);
        g[T9] = li(SI_DRAM_ADDR);
        io_sw(m, SI_DRAM_ADDR, g[V0]);
        let pif = 0x1FC0_07C0;
        g[T2] = li(0x1FC0_0000);
        if g[A2] == 0 {
            (g[T0], g[T1]) = (pif, li(SI_DRAM_ADDR));
            io_sw(m, SI_DRAM_ADDR + 4, pif);
        } else {
            (g[T2], g[T3]) = (pif, li(SI_DRAM_ADDR));
            io_sw(m, SI_DRAM_ADDR + 0x10, pif);
        }
        g[A0] = lw(m, g[SP], 0x1C);
        if g[A2] == 0 {
            g[A1] = 0x40;
            call(imports::func_80087CC0, m, ctx);
        }
        ctx.gpr[V0] = 0;
    }
    let g = &mut ctx.gpr;
    g[RA] = lw(m, g[SP], 0x14);
    g[SP] = addu(g[SP], 0x18);
}

/// `func_8008D12C(queue)` (libultra's `__osEnqueueAndYield`, by shape): the running thread's saved
/// registers, the interrupts it has (`MI_INTR_MASK` read) and Status go to its record, it goes on
/// `queue` (unless 0) and the next one runs (`func_8008D284`). Here no other thread is there to
/// run: it goes on at once ([`dispatch`]).
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8008D12C(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    let fcr31 = fpu::NEAREST;
    g[A1] = li(0x800A_0000);
    g[A1] = any_lw(m, g[A1], 0x7BC0);
    ctx.gpr[T0] = imports::runtime::cop0_status_read(ctx);
    let g = &mut ctx.gpr;
    g[K1] = any_lw(m, g[A1], 0x18);
    g[T0] = g[T0] | 2;
    any_sw(m, g[A1], 0x118, g[T0]);
    sd(m, g[A1], 0x98, g[S0]);
    sd(m, g[A1], 0xA0, g[S1]);
    sd(m, g[A1], 0xA8, g[S2]);
    sd(m, g[A1], 0xB0, g[S3]);
    sd(m, g[A1], 0xB8, g[S4]);
    sd(m, g[A1], 0xC0, g[S5]);
    sd(m, g[A1], 0xC8, g[S6]);
    sd(m, g[A1], 0xD0, g[S7]);
    sd(m, g[A1], 0xE8, g[GP]);
    sd(m, g[A1], 0xF0, g[SP]);
    sd(m, g[A1], 0xF8, g[FP]);
    sd(m, g[A1], 0x100, g[RA]);
    any_sw(m, g[A1], 0x11C, g[RA]);
    if g[K1] != 0 {
        g[K1] = u64::from(fcr31);
        sd(m, g[A1], 0x180, ctx.fpr[20].u64);
        sd(m, g[A1], 0x188, ctx.fpr[22].u64);
        sd(m, g[A1], 0x190, ctx.fpr[24].u64);
        sd(m, g[A1], 0x198, ctx.fpr[26].u64);
        sd(m, g[A1], 0x1A0, ctx.fpr[28].u64);
        sd(m, g[A1], 0x1A8, ctx.fpr[30].u64);
        any_sw(m, g[A1], 0x12C, g[K1]);
    }
    g[K1] = any_lw(m, g[A1], 0x118);
    g[T1] = g[K1] & 0xFF00;
    if g[T1] != 0 {
        g[T0] = li(0x800A_7B50);
        g[T0] = any_lw(m, g[T0], 0);
        g[AT] = u64::MAX;
        g[T0] = g[T0] ^ g[AT];
        g[AT] = li(0xFFFF_0000);
        g[T0] = g[T0] & 0xFF00;
        g[AT] = g[AT] | 0xFF;
        g[T1] = g[T1] | g[T0];
        g[K1] = g[K1] & g[AT];
        g[K1] = g[K1] | g[T1];
        any_sw(m, g[A1], 0x118, g[K1]);
    }
    g[K1] = li(0xA430_0000);
    g[K1] = any_lw(m, g[K1], 0xC);
    if g[K1] != 0 {
        g[K0] = li(0x800A_7B50);
        g[K0] = any_lw(m, g[K0], 0);
        g[T0] = any_lw(m, g[A1], 0x128);
        g[AT] = u64::MAX;
        g[K0] = srl(g[K0], 16);
        g[K0] = g[K0] ^ g[AT];
        g[K0] = g[K0] & 0x3F;
        g[K0] = g[K0] & g[T0];
        g[K1] = g[K1] | g[K0];
    }
    any_sw(m, g[A1], 0x128, g[K1]);
    if g[A0] != 0 {
        call(imports::func_8008D22C, m, ctx);
    }
    call(imports::func_8008D284, m, ctx);
}

/// `func_80092560()` (libultra's `__osViInit`, by shape): the two records of the VI's settings
/// (`0x800A7EF0`) cleared, the next one's mode that of the picture's standard (`[0x80000300]`), the VI
/// waited for (`VI_CURRENT` below 11), stopped, and the settings given ([`vi_swap_context`]).
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80092560(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x18i64) as u64);
    sw(m, g[SP], 0x14, g[RA]);
    g[A0] = li(0x800A_7EF0);
    g[A1] = 0x60;
    call(imports::func_80092850, m, ctx);
    let g = &mut ctx.gpr;
    g[T6] = li(0x800A_7EF0);
    g[AT] = li(0x800A_0000);
    any_sw(m, g[AT], 0x7F50, g[T6]);
    g[AT] = li(0x800A_0000);
    g[T7] = addu(g[T6], 0x30);
    any_sw(m, g[AT], 0x7F54, g[T7]);
    g[T8] = 1;
    sh(m, g[T6], 0x32, g[T8]);
    g[T0] = li(0x800A_0000);
    g[T0] = any_lw(m, g[T0], 0x7F50);
    g[T9] = 1;
    g[T2] = li(0x800A_0000);
    sh(m, g[T0], 2, g[T9]);
    g[T2] = any_lw(m, g[T2], 0x7F54);
    g[T1] = li(0x8000_0000);
    g[T4] = li(0x800A_0000);
    any_sw(m, g[T2], 4, g[T1]);
    g[T4] = any_lw(m, g[T4], 0x7F50);
    g[T3] = li(0x8000_0000);
    g[T5] = li(0x8000_0000);
    any_sw(m, g[T4], 4, g[T3]);
    g[T5] = any_lw(m, g[T5], 0x300);
    if g[T5] != 0 {
        g[T6] = li(0x8000_0000);
        g[T6] = any_lw(m, g[T6], 0x300);
        g[AT] = 2;
        if g[T6] != g[AT] {
            g[T2] = li(0x800A_0000);
            g[T2] = any_lw(m, g[T2], 0x7F54);
            g[T1] = li(0x800A_8070);
            any_sw(m, g[T2], 8, g[T1]);
        } else {
            g[T0] = li(0x800A_0000);
            g[T0] = any_lw(m, g[T0], 0x7F54);
            g[T9] = li(0x800A_8020);
            any_sw(m, g[T0], 8, g[T9]);
        }
    } else {
        g[T8] = li(0x800A_0000);
        g[T8] = any_lw(m, g[T8], 0x7F54);
        g[T7] = li(0x800A_7FD0);
        any_sw(m, g[T8], 8, g[T7]);
    }
    g[T4] = li(0x800A_0000);
    g[T4] = any_lw(m, g[T4], 0x7F54);
    g[T3] = 0x20;
    g[T5] = li(0x800A_0000);
    sh(m, g[T4], 0, g[T3]);
    g[T5] = any_lw(m, g[T5], 0x7F54);
    g[T6] = li(0xA440_0000);
    g[T7] = any_lw(m, g[T5], 8);
    g[T8] = any_lw(m, g[T7], 4);
    any_sw(m, g[T5], 0xC, g[T8]);
    g[T9] = any_lw(m, g[T6], 0x10);
    g[AT] = sltu(g[T9], 0xB);
    if g[AT] == 0 {
        loop {
            g[T0] = li(0xA440_0000);
            g[T1] = any_lw(m, g[T0], 0x10);
            g[AT] = sltu(g[T1], 0xB);
            if g[AT] != 0 {
                break;
            }
        }
    }
    g[T2] = li(0xA440_0000);
    any_sw(m, g[T2], 0, 0);
    call(imports::func_800941E0, m, ctx);
    let g = &mut ctx.gpr;
    g[RA] = lw(m, g[SP], 0x14);
    g[SP] = addu(g[SP], 0x18);
}

/// `func_80088150(rate)` (by shape: `osAiSetFrequency`): how many ticks of the picture's clock
/// (`[0x800A7B48]`) a sample takes, rounded, goes to the AI (`AI_DACRATE` that less 1, `AI_BITRATE`
/// a 66th of it, at most 16, less 1, `AI_CONTROL` 1), and what rate that is; -1 if fewer than 132.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80088150(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    let mut fcr31 = fpu::NEAREST;
    g[T6] = li(0x800A_0000);
    g[T6] = any_lw(m, g[T6], 0x7B48);
    ctx.fpr[8].set_u32l(g[A0] as u32);
    g[SP] = addu(g[SP], (-0x10i64) as u64);
    ctx.fpr[4].set_u32l(g[T6] as u32);
    ctx.fpr[10].set_fl(fpu::cvt_s_w(ctx.fpr[8].u32l(), fcr31));
    ctx.fpr[6].set_fl(fpu::cvt_s_w(ctx.fpr[4].u32l(), fcr31));
    if (g[A0] as i64) < 0 {
        g[AT] = li(0x4F80_0000);
        ctx.fpr[16].set_u32l(g[AT] as u32);
        ctx.fpr[10].set_fl(ctx.fpr[10].fl() + ctx.fpr[16].fl());
    }
    'b_80088214: {
        ctx.fpr[18].set_fl(ctx.fpr[6].fl() / ctx.fpr[10].fl());
        g[AT] = li(0x3F00_0000);
        ctx.fpr[4].set_u32l(g[AT] as u32);
        g[A1] = 1;
        ctx.fpr[12].set_fl(ctx.fpr[18].fl() + ctx.fpr[4].fl());
        g[T7] = u64::from(fcr31);
        fcr31 = (g[A1] as u32) & 3;
        ctx.fpr[8].set_u32l(fpu::cvt_w_s(ctx.fpr[12].fl(), fcr31));
        g[A1] = u64::from(fcr31);
        g[AT] = g[A1] & 4;
        g[A1] = g[A1] & 0x78;
        g[AT] = li(0x4F00_0000);
        if g[A1] == 0 {
            g[A1] = s32(ctx.fpr[8].u32l());
            if (g[A1] as i64) >= 0 {
                break 'b_80088214;
            }
        } else {
            ctx.fpr[8].set_u32l(g[AT] as u32);
            g[A1] = 1;
            ctx.fpr[8].set_fl(ctx.fpr[12].fl() - ctx.fpr[8].fl());
            fcr31 = (g[A1] as u32) & 3;
            ctx.fpr[8].set_u32l(fpu::cvt_w_s(ctx.fpr[8].fl(), fcr31));
            g[A1] = u64::from(fcr31);
            g[AT] = g[A1] & 4;
            g[A1] = g[A1] & 0x78;
            if g[A1] == 0 {
                g[A1] = s32(ctx.fpr[8].u32l());
                g[AT] = li(0x8000_0000);
                g[A1] = g[A1] | g[AT];
                break 'b_80088214;
            }
        }
        g[A1] = u64::MAX;
    }
    g[AT] = sltu(g[A1], 0x84);
    if g[AT] == 0 {
        g[AT] = 0x42;
        g[A2] = divu(g[A1], g[AT]).0;
        g[T8] = g[A2] & 0xFF;
        g[A2] = g[T8];
        g[AT] = slt(g[A2], 0x11);
        if g[AT] == 0 {
            g[A2] = 0x10;
        }
        g[T9] = addu(g[A1], u64::MAX);
        g[T0] = li(0xA450_0000);
        any_sw(m, g[T0], 0x10, g[T9]);
        g[T1] = addu(g[A2], u64::MAX);
        g[T2] = li(0xA450_0000);
        any_sw(m, g[T2], 0x14, g[T1]);
        g[T3] = 1;
        g[T4] = li(0xA450_0000);
        any_sw(m, g[T4], 8, g[T3]);
        g[T5] = li(0x800A_0000);
        g[T5] = any_lw(m, g[T5], 0x7B48);
        g[V0] = div(g[T5], g[A1]).0;
        if g[A1] == 0 {
            imports::runtime::do_break(0x8008_828C);
        }
        g[AT] = u64::MAX;
        let c0 = g[A1] == g[AT];
        g[AT] = li(0x8000_0000);
        if c0 && g[T5] == g[AT] {
            imports::runtime::do_break(0x8008_82A4);
        }
    } else {
        g[V0] = u64::MAX;
    }
    g[SP] = addu(g[SP], 0x10);
}

/// `func_8008BF3C()` (by shape: the PI manager's start): how the PI's two domains are set (latency, page,
/// release, pulse width: `PI_BSD_DOM1_LAT` and the seven after it) goes to the two records at 0x8014B0F0
/// and 0x8014B168, whose bytes `+9` are 0 and 1.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8008BF3C(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[T6] = li(0xA460_0000);
    g[T7] = any_lw(m, g[T6], 0x14);
    g[V0] = li(0x8014_B0F0);
    g[T8] = li(0xA460_0000);
    sb(m, g[V0], 5, g[T7]);
    g[T9] = any_lw(m, g[T8], 0x18);
    g[T0] = li(0xA460_0000);
    g[T2] = li(0xA460_0000);
    sb(m, g[V0], 8, g[T9]);
    g[T1] = any_lw(m, g[T0], 0x1C);
    g[T4] = li(0xA460_0000);
    g[V1] = li(0x8015_0000);
    sb(m, g[V0], 6, g[T1]);
    g[T3] = any_lw(m, g[T2], 0x20);
    sb(m, g[V0], 9, 0);
    g[V1] = addu(g[V1], (-0x4E98i64) as u64);
    sb(m, g[V0], 7, g[T3]);
    g[T5] = any_lw(m, g[T4], 0x24);
    g[T2] = 1;
    sb(m, g[V1], 5, g[T5]);
    g[T7] = any_lw(m, g[T6], 0x28);
    sb(m, g[V1], 8, g[T7]);
    g[T9] = any_lw(m, g[T8], 0x2C);
    sb(m, g[V1], 6, g[T9]);
    g[T1] = any_lw(m, g[T0], 0x30);
    sb(m, g[V1], 9, g[T2]);
    sb(m, g[V1], 7, g[T1]);
}

/// `func_80093890(address, out)` (by shape: `osPiRawReadIo`): once the PI is free (the lowest two bits of
/// `PI_STATUS`) the cartridge's word at `address` goes to `[out]`; 0.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80093890(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[T6] = li(0xA460_0000);
    g[A2] = any_lw(m, g[T6], 0x10);
    g[SP] = addu(g[SP], (-8i64) as u64);
    g[T7] = g[A2] & 3;
    if g[T7] != 0 {
        loop {
            g[T8] = li(0xA460_0000);
            g[A2] = any_lw(m, g[T8], 0x10);
            g[T9] = g[A2] & 3;
            if g[T9] == 0 {
                break;
            }
        }
    }
    g[T0] = li(0x8000_0000);
    g[T0] = any_lw(m, g[T0], 0x308);
    g[AT] = li(0xA000_0000);
    g[V0] = 0;
    g[T1] = g[T0] | g[A0];
    g[T2] = g[T1] | g[AT];
    g[T3] = any_lw(m, g[T2], 0);
    g[SP] = addu(g[SP], 8);
    any_sw(m, g[A1], 0, g[T3]);
}

/// `func_800941E0()` (by shape: `__osViSwapContext`): the picture's next settings (`[0x800A7F54]`) go to the
/// VI's registers, for the half picture that comes, and become the current ones (`[0x800A7F50]`), the
/// others the next, a copy of them.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_800941E0(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    let mut fcr31 = fpu::NEAREST;
    g[SP] = addu(g[SP], (-0x48i64) as u64);
    any_sw(m, g[SP], 0x18, g[S0]);
    any_sw(m, g[SP], 0x1C, g[RA]);
    g[S0] = li(0x800A_0000);
    g[T6] = li(0xA440_0000);
    g[S0] = any_lw(m, g[S0], 0x7F54);
    g[T7] = any_lw(m, g[T6], 0x10);
    g[A1] = any_lw(m, g[S0], 8);
    g[T8] = g[T7] & 1;
    any_sw(m, g[SP], 0x2C, g[T8]);
    g[A0] = any_lw(m, g[S0], 4);
    any_sw(m, g[SP], 0x44, g[A1]);
    call(imports::func_80088360, m, ctx);
    let g = &mut ctx.gpr;
    g[T9] = any_lw(m, g[SP], 0x2C);
    g[A1] = any_lw(m, g[SP], 0x44);
    g[T2] = lhu(m, g[S0], 0);
    g[T0] = sll(g[T9], 2);
    g[T0] = addu(g[T0], g[T9]);
    g[T0] = sll(g[T0], 2);
    g[A2] = addu(g[A1], g[T0]);
    g[T1] = any_lw(m, g[A2], 0x28);
    g[T3] = g[T2] & 2;
    g[A0] = addu(g[T1], g[V0]);
    if g[T3] == 0 {
        g[T8] = any_lw(m, g[A1], 0x20);
        any_sw(m, g[S0], 0x20, g[T8]);
    } else {
        g[T5] = any_lw(m, g[A1], 0x20);
        g[T4] = any_lw(m, g[S0], 0x20);
        g[AT] = (-0x1000i64) as u64;
        g[T6] = g[T5] & g[AT];
        g[T7] = g[T4] | g[T6];
        any_sw(m, g[S0], 0x20, g[T7]);
    }
    g[T9] = lhu(m, g[S0], 0);
    g[T0] = g[T9] & 4;
    if g[T0] == 0 {
        g[T6] = any_lw(m, g[A2], 0x2C);
        any_sw(m, g[S0], 0x2C, g[T6]);
    } else {
        g[V1] = any_lw(m, g[A2], 0x2C);
        ctx.fpr[4].set_u32l(any_lw(m, g[S0], 0x24) as u32);
        g[AT] = li(0x4F80_0000);
        g[T1] = g[V1] & 0xFFF;
        ctx.fpr[6].set_u32l(g[T1] as u32);
        ctx.fpr[8].set_fl(fpu::cvt_s_w(ctx.fpr[6].u32l(), fcr31));
        if (g[T1] as i64) < 0 {
            ctx.fpr[10].set_u32l(g[AT] as u32);
            ctx.fpr[8].set_fl(ctx.fpr[8].fl() + ctx.fpr[10].fl());
        }
        'b_80094320: {
            ctx.fpr[16].set_fl(ctx.fpr[4].fl() * ctx.fpr[8].fl());
            g[V0] = 1;
            g[AT] = li(0x4F00_0000);
            g[T2] = u64::from(fcr31);
            fcr31 = (g[V0] as u32) & 3;
            ctx.fpr[18].set_u32l(fpu::cvt_w_s(ctx.fpr[16].fl(), fcr31));
            g[V0] = u64::from(fcr31);
            g[V0] = g[V0] & 0x78;
            if g[V0] == 0 {
                g[V0] = s32(ctx.fpr[18].u32l());
                if (g[V0] as i64) >= 0 {
                    break 'b_80094320;
                }
            } else {
                ctx.fpr[18].set_u32l(g[AT] as u32);
                g[V0] = 1;
                ctx.fpr[18].set_fl(ctx.fpr[16].fl() - ctx.fpr[18].fl());
                fcr31 = (g[V0] as u32) & 3;
                ctx.fpr[18].set_u32l(fpu::cvt_w_s(ctx.fpr[18].fl(), fcr31));
                g[V0] = u64::from(fcr31);
                g[V0] = g[V0] & 0x78;
                if g[V0] == 0 {
                    g[V0] = s32(ctx.fpr[18].u32l());
                    g[AT] = li(0x8000_0000);
                    g[V0] = g[V0] | g[AT];
                    break 'b_80094320;
                }
            }
            g[V0] = u64::MAX;
        }
        any_sw(m, g[S0], 0x2C, g[V0]);
        g[T3] = any_lw(m, g[A2], 0x2C);
        g[AT] = (-0x1000i64) as u64;
        g[T5] = g[T3] & g[AT];
        g[T4] = g[V0] | g[T5];
        any_sw(m, g[S0], 0x2C, g[T4]);
    }
    g[V0] = li(0x800A_0000);
    g[V0] = any_lw(m, g[V0], 0x7B7C);
    g[T7] = any_lw(m, g[A2], 0x30);
    g[T8] = sll(g[V0], 16);
    g[T9] = subu(g[T7], g[T8]);
    g[T0] = addu(g[T9], g[V0]);
    any_sw(m, g[SP], 0x34, g[T0]);
    g[V1] = lhu(m, g[S0], 0);
    g[A3] = any_lw(m, g[A1], 0x1C);
    g[T1] = g[V1] & 0x20;
    g[T2] = g[V1] & 0x40;
    if g[T1] != 0 {
        g[A3] = 0;
    }
    if g[T2] == 0 {
        g[T3] = g[V1] & 0x80;
    } else {
        any_sw(m, g[S0], 0x2C, 0);
        g[A0] = any_lw(m, g[S0], 4);
        any_sw(m, g[SP], 0x38, g[A3]);
        any_sw(m, g[SP], 0x24, g[A2]);
        any_sw(m, g[SP], 0x44, g[A1]);
        call(imports::func_80088360, m, ctx);
        let g = &mut ctx.gpr;
        g[A1] = any_lw(m, g[SP], 0x44);
        g[A2] = any_lw(m, g[SP], 0x24);
        g[A3] = any_lw(m, g[SP], 0x38);
        g[A0] = g[V0];
        g[V1] = lhu(m, g[S0], 0);
        g[T3] = g[V1] & 0x80;
    }
    let g = &mut ctx.gpr;
    if g[T3] == 0 {
        g[T7] = li(0xA440_0000);
    } else {
        g[T5] = lhu(m, g[S0], 0x28);
        g[AT] = li(0x3FF_0000);
        g[A0] = any_lw(m, g[S0], 4);
        g[T4] = sll(g[T5], 16);
        g[T6] = g[T4] & g[AT];
        any_sw(m, g[S0], 0x2C, g[T6]);
        any_sw(m, g[SP], 0x38, g[A3]);
        any_sw(m, g[SP], 0x24, g[A2]);
        any_sw(m, g[SP], 0x44, g[A1]);
        call(imports::func_80088360, m, ctx);
        let g = &mut ctx.gpr;
        g[A1] = any_lw(m, g[SP], 0x44);
        g[A2] = any_lw(m, g[SP], 0x24);
        g[A3] = any_lw(m, g[SP], 0x38);
        g[A0] = g[V0];
        g[T7] = li(0xA440_0000);
    }
    let g = &mut ctx.gpr;
    any_sw(m, g[T7], 4, g[A0]);
    g[T8] = any_lw(m, g[A1], 8);
    g[T9] = li(0xA440_0000);
    g[T1] = li(0xA440_0000);
    any_sw(m, g[T9], 8, g[T8]);
    g[T0] = any_lw(m, g[A1], 0xC);
    g[T3] = li(0xA440_0000);
    g[T4] = li(0xA440_0000);
    any_sw(m, g[T1], 0x14, g[T0]);
    g[T2] = any_lw(m, g[A1], 0x10);
    g[T8] = li(0xA440_0000);
    g[T0] = li(0xA440_0000);
    any_sw(m, g[T3], 0x18, g[T2]);
    g[T5] = any_lw(m, g[A1], 0x14);
    g[T2] = li(0xA440_0000);
    g[V0] = li(0x800A_0000);
    any_sw(m, g[T4], 0x1C, g[T5]);
    g[T6] = any_lw(m, g[A1], 0x18);
    g[T5] = li(0xA440_0000);
    g[V0] = addu(g[V0], 0x7F50);
    any_sw(m, g[T7], 0x20, g[T6]);
    any_sw(m, g[T8], 0x24, g[A3]);
    g[T9] = any_lw(m, g[SP], 0x34);
    g[T6] = li(0xA440_0000);
    g[V1] = li(0x800A_0000);
    any_sw(m, g[T0], 0x28, g[T9]);
    g[T1] = any_lw(m, g[A2], 0x34);
    g[V1] = addu(g[V1], 0x7F54);
    any_sw(m, g[T2], 0x2C, g[T1]);
    g[T3] = any_lw(m, g[A2], 0x38);
    any_sw(m, g[T5], 0xC, g[T3]);
    g[T4] = any_lw(m, g[S0], 0x20);
    g[T3] = g[S0];
    any_sw(m, g[T6], 0x30, g[T4]);
    g[T7] = any_lw(m, g[S0], 0x2C);
    g[T4] = addu(g[S0], 0x30);
    any_sw(m, g[T8], 0x34, g[T7]);
    g[T9] = any_lw(m, g[S0], 0xC);
    any_sw(m, g[T0], 0, g[T9]);
    g[T2] = any_lw(m, g[V0], 0);
    any_sw(m, g[V0], 0, g[S0]);
    any_sw(m, g[V1], 0, g[T2]);
    loop {
        g[AT] = any_lw(m, g[T3], 0);
        g[T3] = addu(g[T3], 0xC);
        g[T2] = addu(g[T2], 0xC);
        any_sw(m, g[T2], -0xC, g[AT]);
        g[AT] = any_lw(m, g[T3], -8);
        any_sw(m, g[T2], -8, g[AT]);
        g[AT] = any_lw(m, g[T3], -4);
        any_sw(m, g[T2], -4, g[AT]);
        if g[T3] == g[T4] {
            break;
        }
    }
    g[RA] = any_lw(m, g[SP], 0x1C);
    g[S0] = any_lw(m, g[SP], 0x18);
    g[SP] = addu(g[SP], 0x48);
}

/// `func_80088AD0()`: the whole data cache is written back.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80088AD0(rdram: *mut u8, ctx: *mut RecompContext) {
    let (_mem, ctx) = enter(rdram, ctx);
    ctx.gpr[T2] = 0x2000;
    every_line(&mut ctx.gpr, T2);
}

/// `func_80093900(address, bytes)`: the lines of a range are written back.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80093900(rdram: *mut u8, ctx: *mut RecompContext) {
    let (_mem, ctx) = enter(rdram, ctx);
    let g = &mut ctx.gpr;
    if range(g) {
        g[T0] = subu(g[T0], g[T2]);
        lines(g);
    }
}

/// `func_80087CC0(address, bytes)`: the lines of a range are dropped, the
/// first and the last written back too if the range only has a part of them.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80087CC0(rdram: *mut u8, ctx: *mut RecompContext) {
    let (_mem, ctx) = enter(rdram, ctx);
    let g = &mut ctx.gpr;
    if !range(g) {
        return;
    }
    if g[T2] != 0 {
        g[T0] = subu(g[T0], g[T2]);
        g[AT] = u64::from(g[T0] < g[T1]);
        if g[AT] == 0 {
            return;
        }
        g[T0] = addu(g[T0], 16);
    }
    g[T2] = g[T1] & 0xF;
    if g[T2] != 0 {
        g[T1] = subu(g[T1], g[T2]);
        g[AT] = u64::from(g[T1] < g[T0]);
        if g[AT] != 0 {
            return;
        }
    }
    lines(g);
}

/// `func_80093CD0(address, bytes)` (libultra's `osInvalICache`, by shape): the instruction cache's lines of a
/// range are dropped (all of them from 16 KB on). RDRAM is all there is here: it only leaves its registers, as
/// [`func_80093900`] but with lines of 32 bytes.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80093CD0(rdram: *mut u8, ctx: *mut RecompContext) {
    let (_mem, ctx) = enter(rdram, ctx);
    let g = &mut ctx.gpr;
    if g[A1] as i64 <= 0 {
        return;
    }
    g[T3] = 0x4000;
    g[AT] = sltu(g[A1], g[T3]);
    if g[AT] == 0 {
        g[T0] = li(0x8000_0000);
        g[T1] = addu(g[T0], g[T3]);
        g[T1] = addu(g[T1], (-0x20i64) as u64);
    } else {
        g[T0] = g[A0];
        g[T1] = addu(g[A0], g[A1]);
        g[AT] = sltu(g[T0], g[T1]);
        if g[AT] == 0 {
            return;
        }
        g[T2] = g[T0] & 0x1F;
        g[T1] = addu(g[T1], (-0x20i64) as u64);
        g[T0] = subu(g[T0], g[T2]);
    }
    loop {
        g[AT] = sltu(g[T0], g[T1]);
        g[T0] = addu(g[T0], 0x20);
        if g[AT] == 0 {
            break;
        }
    }
}

/// `func_80093D50()` (libultra's `__osMapTLBRdb`, by shape): entry 31 of the TLB maps `0xC0000000` for a
/// debugging port the console doesn't have. Nothing here goes through the TLB, so it only leaves its registers
/// (`t0`, `EntryHi` as it was: 0, nothing has written it).
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80093D50(rdram: *mut u8, ctx: *mut RecompContext) {
    let (_mem, ctx) = enter(rdram, ctx);
    let g = &mut ctx.gpr;
    (g[T0], g[T1], g[T2], g[T3]) = (0, 1, 0x17, 0x0200_0017);
}

/// `func_800827C0(a)` (guess: an error report compiled out): `[sp] = a`.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_800827C0(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    sw(&mut mem, ctx.gpr[SP], 0, ctx.gpr[A0]);
}

/// `func_800883E0()` (`osAiGetLength`): `v0 = AI_LEN`, the bytes still to play.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_800883E0(rdram: *mut u8, ctx: *mut RecompContext) {
    let (_mem, ctx) = enter(rdram, ctx);
    ctx.gpr[T6] = li(AI_DRAM_ADDR);
    ctx.gpr[V0] = io_lw(AI_DRAM_ADDR + 4);
}

/// `func_80090500(mask)` (`osSetIntMask`): the interrupts allowed become `mask`'s, as far as
/// `__OSGlobalIntMask` (`[0x800A7B50]`) has them: Status' bits (`0xFF01`) through the runtime's hook, the
/// RCP's six (bits 16 to 21) through [`MI_INTR_MASK`], whose word for them comes from `__osRcpImTable` (halfwords
/// at `0x800ADF90`). Returns the old mask, those the global mask lacks shown as allowed.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80090500(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let status = imports::runtime::cop0_status_read(ctx);
    let g = &mut ctx.gpr;
    g[T4] = status;
    g[V0] = g[T4] & 0xFF01;
    g[T0] = li(0x800A_7B50);
    g[T3] = lw(m, g[T0], 0);
    g[AT] = u64::MAX;
    g[T0] = g[T3] ^ g[AT];
    g[T0] &= 0xFF00;
    g[V0] |= g[T0];
    g[T2] = io_lw(MI_INTR_MASK);
    g[T1] = srl(g[T3], 16);
    if g[T2] != 0 {
        g[AT] = u64::MAX;
        g[T1] ^= g[AT];
        g[T1] &= 0x3F;
        g[T2] |= g[T1];
    }
    g[T2] = sll(g[T2], 16);
    g[V0] |= g[T2];
    g[AT] = li(0x003F_0000);
    g[T0] = g[A0] & g[AT];
    g[T0] &= g[T3];
    g[T0] = srl(g[T0], 15);
    g[T2] = li(0x800B_0000);
    g[T2] = addu(g[T2], g[T0]);
    g[T2] = lhu(m, g[T2], -0x2070);
    g[AT] = li(0xA430_0000);
    io_sw(m, MI_INTR_MASK, g[T2]);
    g[T0] = g[A0] & 0xFF01;
    g[T1] = g[T3] & 0xFF00;
    g[T0] &= g[T1];
    g[AT] = li(0xFFFF_0000) | 0xFF;
    g[T4] &= g[AT];
    g[T4] |= g[T0];
    let status = g[T4];
    imports::runtime::cop0_status_write(ctx, status);
}

/// `func_80087E80(queue, out, wait)` (`osRecvMesg`): the oldest message of `queue` goes to `[out]` (unless `out` is 0)
/// and 0 is returned; if there is none, -1, or with `wait` the running thread gives way until there is one
/// ([`func_8008D12C`], its state 8 first). A thread that waits to send there runs again (`osStartThread`).
///
/// The queue: `+0` those waiting to receive, `+4` to send, `+8` how many it holds, `+0xC` the first, `+0x10` how many fit, `+0x14` where.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80087E80(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    'b_80087FA4: {
        g[SP] = addu(g[SP], (-0x28i64) as u64);
        sw(m, g[SP], 0x1C, g[RA]);
        sw(m, g[SP], 0x28, g[A0]);
        sw(m, g[SP], 0x2C, g[A1]);
        sw(m, g[SP], 0x30, g[A2]);
        sw(m, g[SP], 0x18, g[S1]);
        sw(m, g[SP], 0x14, g[S0]);
        call(imports::func_8008CA80, m, ctx);
        let g = &mut ctx.gpr;
        g[T6] = lw(m, g[SP], 0x28);
        g[S0] = g[V0];
        g[T7] = lw(m, g[T6], 8);
        if g[T7] == 0 {
            loop {
                let g = &mut ctx.gpr;
                g[T8] = lw(m, g[SP], 0x30);
                if g[T8] == 0 {
                    g[A0] = g[S0];
                    call(imports::func_8008CAA0, m, ctx);
                    let g = &mut ctx.gpr;
                    g[V0] = u64::MAX;
                    break 'b_80087FA4;
                }
                let g = &mut ctx.gpr;
                g[T0] = li(0x800A_0000);
                g[T0] = lw(m, g[T0], 0x7BC0);
                g[T9] = 8;
                sh(m, g[T0], 0x10, g[T9]);
                g[A0] = lw(m, g[SP], 0x28);
                call(imports::func_8008D12C, m, ctx);
                let g = &mut ctx.gpr;
                g[T1] = lw(m, g[SP], 0x28);
                g[T2] = lw(m, g[T1], 8);
                if g[T2] != 0 {
                    break;
                }
            }
        }
        let g = &mut ctx.gpr;
        g[T3] = lw(m, g[SP], 0x2C);
        if g[T3] != 0 {
            g[T4] = lw(m, g[SP], 0x28);
            g[T6] = lw(m, g[T4], 0xC);
            g[T5] = lw(m, g[T4], 0x14);
            g[T7] = sll(g[T6], 2);
            g[T8] = addu(g[T5], g[T7]);
            g[T9] = lw(m, g[T8], 0);
            sw(m, g[T3], 0, g[T9]);
        }
        g[T0] = lw(m, g[SP], 0x28);
        g[T1] = lw(m, g[T0], 0xC);
        g[T4] = lw(m, g[T0], 0x10);
        g[T2] = addu(g[T1], 1);
        let (_, hi) = div(g[T2], g[T4]);
        g[T6] = hi;
        sw(m, g[T0], 0xC, g[T6]);
        g[T5] = lw(m, g[SP], 0x28);
        if g[T4] == 0 {
            imports::runtime::do_break(0x8008_7F48);
        }
        g[AT] = u64::MAX;
        let c0 = g[T4] == g[AT];
        g[AT] = li(0x8000_0000);
        if c0 && g[T2] == g[AT] {
            imports::runtime::do_break(0x8008_7F60);
        }
        g[T7] = lw(m, g[T5], 8);
        g[T8] = addu(g[T7], u64::MAX);
        sw(m, g[T5], 8, g[T8]);
        g[T9] = lw(m, g[SP], 0x28);
        g[T3] = lw(m, g[T9], 4);
        g[T1] = lw(m, g[T3], 0);
        if g[T1] != 0 {
            g[A0] = addu(g[T9], 4);
            call(imports::func_8008D274, m, ctx);
            let g = &mut ctx.gpr;
            g[S1] = g[V0];
            g[A0] = g[S1];
            call(imports::func_8008B960, m, ctx);
        }
        let g = &mut ctx.gpr;
        g[A0] = g[S0];
        call(imports::func_8008CAA0, m, ctx);
        let g = &mut ctx.gpr;
        g[V0] = 0;
    }
    let g = &mut ctx.gpr;
    g[RA] = lw(m, g[SP], 0x1C);
    g[S0] = lw(m, g[SP], 0x14);
    g[S1] = lw(m, g[SP], 0x18);
    g[SP] = addu(g[SP], 0x28);
}

/// `func_8008C930(queue, message, wait)` (`osSendMesg`): `message` goes behind the others and 0 is returned; if the queue is
/// full, -1, or with `wait` 1 the running thread gives way until it isn't. A thread that waits to receive runs again.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8008C930(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    'b_8008CA64: {
        g[SP] = addu(g[SP], (-0x38i64) as u64);
        sw(m, g[SP], 0x24, g[RA]);
        sw(m, g[SP], 0x38, g[A0]);
        sw(m, g[SP], 0x3C, g[A1]);
        sw(m, g[SP], 0x40, g[A2]);
        sw(m, g[SP], 0x20, g[S2]);
        sw(m, g[SP], 0x1C, g[S1]);
        sw(m, g[SP], 0x18, g[S0]);
        call(imports::func_8008CA80, m, ctx);
        let g = &mut ctx.gpr;
        g[T6] = lw(m, g[SP], 0x38);
        g[S0] = g[V0];
        g[T7] = lw(m, g[T6], 8);
        g[T8] = lw(m, g[T6], 0x10);
        g[AT] = slt(g[T7], g[T8]);
        if g[AT] == 0 {
            loop {
                let g = &mut ctx.gpr;
                g[T9] = lw(m, g[SP], 0x40);
                g[AT] = 1;
                if g[T9] != g[AT] {
                    g[A0] = g[S0];
                    call(imports::func_8008CAA0, m, ctx);
                    let g = &mut ctx.gpr;
                    g[V0] = u64::MAX;
                    break 'b_8008CA64;
                }
                let g = &mut ctx.gpr;
                g[T1] = li(0x800A_0000);
                g[T1] = lw(m, g[T1], 0x7BC0);
                g[T0] = 8;
                sh(m, g[T1], 0x10, g[T0]);
                g[A0] = lw(m, g[SP], 0x38);
                g[A0] = addu(g[A0], 4);
                call(imports::func_8008D12C, m, ctx);
                let g = &mut ctx.gpr;
                g[T2] = lw(m, g[SP], 0x38);
                g[T3] = lw(m, g[T2], 8);
                g[T4] = lw(m, g[T2], 0x10);
                g[AT] = slt(g[T3], g[T4]);
                if g[AT] != 0 {
                    break;
                }
            }
        }
        let g = &mut ctx.gpr;
        g[T5] = lw(m, g[SP], 0x38);
        g[T0] = lw(m, g[SP], 0x3C);
        g[T6] = lw(m, g[T5], 0xC);
        g[T7] = lw(m, g[T5], 8);
        g[T9] = lw(m, g[T5], 0x10);
        g[T1] = lw(m, g[T5], 0x14);
        g[T8] = addu(g[T6], g[T7]);
        let (_, hi) = div(g[T8], g[T9]);
        g[S1] = hi;
        g[T2] = sll(g[S1], 2);
        g[T3] = addu(g[T1], g[T2]);
        sw(m, g[T3], 0, g[T0]);
        g[T4] = lw(m, g[SP], 0x38);
        if g[T9] == 0 {
            imports::runtime::do_break(0x8008_CA08);
        }
        g[AT] = u64::MAX;
        let c0 = g[T9] == g[AT];
        g[AT] = li(0x8000_0000);
        if c0 && g[T8] == g[AT] {
            imports::runtime::do_break(0x8008_CA20);
        }
        g[T6] = lw(m, g[T4], 8);
        g[T7] = addu(g[T6], 1);
        sw(m, g[T4], 8, g[T7]);
        g[T8] = lw(m, g[SP], 0x38);
        g[T9] = lw(m, g[T8], 0);
        g[T5] = lw(m, g[T9], 0);
        if g[T5] != 0 {
            g[A0] = g[T8];
            call(imports::func_8008D274, m, ctx);
            let g = &mut ctx.gpr;
            g[S2] = g[V0];
            g[A0] = g[S2];
            call(imports::func_8008B960, m, ctx);
        }
        let g = &mut ctx.gpr;
        g[A0] = g[S0];
        call(imports::func_8008CAA0, m, ctx);
        let g = &mut ctx.gpr;
        g[V0] = 0;
    }
    let g = &mut ctx.gpr;
    g[RA] = lw(m, g[SP], 0x24);
    g[S0] = lw(m, g[SP], 0x18);
    g[S1] = lw(m, g[SP], 0x1C);
    g[S2] = lw(m, g[SP], 0x20);
    g[SP] = addu(g[SP], 0x38);
}

/// `func_8008C7B0(queue, message, wait)` (`osJamMesg`): as [`func_8008C930`], but `message` goes before the others.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8008C7B0(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    'b_8008C8EC: {
        g[SP] = addu(g[SP], (-0x28i64) as u64);
        sw(m, g[SP], 0x1C, g[RA]);
        sw(m, g[SP], 0x28, g[A0]);
        sw(m, g[SP], 0x2C, g[A1]);
        sw(m, g[SP], 0x30, g[A2]);
        sw(m, g[SP], 0x18, g[S1]);
        sw(m, g[SP], 0x14, g[S0]);
        call(imports::func_8008CA80, m, ctx);
        let g = &mut ctx.gpr;
        g[T6] = lw(m, g[SP], 0x28);
        g[S0] = g[V0];
        g[T7] = lw(m, g[T6], 8);
        g[T8] = lw(m, g[T6], 0x10);
        g[AT] = slt(g[T7], g[T8]);
        if g[AT] == 0 {
            loop {
                let g = &mut ctx.gpr;
                g[T9] = lw(m, g[SP], 0x30);
                g[AT] = 1;
                if g[T9] != g[AT] {
                    g[A0] = g[S0];
                    call(imports::func_8008CAA0, m, ctx);
                    let g = &mut ctx.gpr;
                    g[V0] = u64::MAX;
                    break 'b_8008C8EC;
                }
                let g = &mut ctx.gpr;
                g[T1] = li(0x800A_0000);
                g[T1] = lw(m, g[T1], 0x7BC0);
                g[T0] = 8;
                sh(m, g[T1], 0x10, g[T0]);
                g[A0] = lw(m, g[SP], 0x28);
                g[A0] = addu(g[A0], 4);
                call(imports::func_8008D12C, m, ctx);
                let g = &mut ctx.gpr;
                g[T2] = lw(m, g[SP], 0x28);
                g[T3] = lw(m, g[T2], 8);
                g[T4] = lw(m, g[T2], 0x10);
                g[AT] = slt(g[T3], g[T4]);
                if g[AT] != 0 {
                    break;
                }
            }
        }
        let g = &mut ctx.gpr;
        g[T5] = lw(m, g[SP], 0x28);
        g[T6] = lw(m, g[T5], 0xC);
        g[T7] = lw(m, g[T5], 0x10);
        g[T8] = addu(g[T6], g[T7]);
        g[T9] = addu(g[T8], u64::MAX);
        let (_, hi) = div(g[T9], g[T7]);
        g[T0] = hi;
        sw(m, g[T5], 0xC, g[T0]);
        g[T2] = lw(m, g[SP], 0x28);
        g[T1] = lw(m, g[SP], 0x2C);
        if g[T7] == 0 {
            imports::runtime::do_break(0x8008_C878);
        }
        g[AT] = u64::MAX;
        let c0 = g[T7] == g[AT];
        g[AT] = li(0x8000_0000);
        if c0 && g[T9] == g[AT] {
            imports::runtime::do_break(0x8008_C890);
        }
        g[T4] = lw(m, g[T2], 0xC);
        g[T3] = lw(m, g[T2], 0x14);
        g[T6] = sll(g[T4], 2);
        g[T8] = addu(g[T3], g[T6]);
        sw(m, g[T8], 0, g[T1]);
        g[T9] = lw(m, g[SP], 0x28);
        g[T7] = lw(m, g[T9], 8);
        g[T0] = addu(g[T7], 1);
        sw(m, g[T9], 8, g[T0]);
        g[T5] = lw(m, g[SP], 0x28);
        g[T2] = lw(m, g[T5], 0);
        g[T4] = lw(m, g[T2], 0);
        if g[T4] != 0 {
            g[A0] = g[T5];
            call(imports::func_8008D274, m, ctx);
            let g = &mut ctx.gpr;
            g[S1] = g[V0];
            g[A0] = g[S1];
            call(imports::func_8008B960, m, ctx);
        }
        let g = &mut ctx.gpr;
        g[A0] = g[S0];
        call(imports::func_8008CAA0, m, ctx);
        let g = &mut ctx.gpr;
        g[V0] = 0;
    }
    let g = &mut ctx.gpr;
    g[RA] = lw(m, g[SP], 0x1C);
    g[S0] = lw(m, g[SP], 0x14);
    g[S1] = lw(m, g[SP], 0x18);
    g[SP] = addu(g[SP], 0x28);
}

/// `func_80097950()` (`__osSiDeviceBusy`, by shape): 1 if the SI is busy (the lowest two bits of `SI_STATUS`), else 0.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80097950(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mem, ctx) = enter(rdram, ctx);
    let m = &mem;
    let g = &mut ctx.gpr;
    g[T6] = li(0xA480_0000);
    g[A0] = any_lw(m, g[T6], 0x18);
    g[SP] = addu(g[SP], (-8i64) as u64);
    g[T7] = g[A0] & 3;
    if g[T7] == 0 {
        g[V0] = 0;
    } else {
        g[V0] = 1;
    }
    g[SP] = addu(g[SP], 8);
}

/// `func_80093C30(address, out)` (`__osSiRawReadIo`, by shape): `[out]` = the word at `address`, past the cache (`0xA0000000` set);
/// 0, or -1 if the SI is busy.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80093C30(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x18i64) as u64);
    any_sw(m, g[SP], 0x14, g[RA]);
    any_sw(m, g[SP], 0x18, g[A0]);
    any_sw(m, g[SP], 0x1C, g[A1]);
    call(imports::func_80097950, m, ctx);
    let g = &mut ctx.gpr;
    if g[V0] == 0 {
        g[T6] = any_lw(m, g[SP], 0x18);
        g[AT] = li(0xA000_0000);
        g[T9] = any_lw(m, g[SP], 0x1C);
        g[T7] = g[T6] | g[AT];
        g[T8] = any_lw(m, g[T7], 0);
        g[V0] = 0;
        any_sw(m, g[T9], 0, g[T8]);
    } else {
        g[V0] = u64::MAX;
    }
    g[RA] = any_lw(m, g[SP], 0x14);
    g[SP] = addu(g[SP], 0x18);
}

/// `func_80093C80(address, word)` (`__osSiRawWriteIo`, by shape): the other way round.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80093C80(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x18i64) as u64);
    any_sw(m, g[SP], 0x14, g[RA]);
    any_sw(m, g[SP], 0x18, g[A0]);
    any_sw(m, g[SP], 0x1C, g[A1]);
    call(imports::func_80097950, m, ctx);
    let g = &mut ctx.gpr;
    if g[V0] == 0 {
        g[T7] = any_lw(m, g[SP], 0x18);
        g[T6] = any_lw(m, g[SP], 0x1C);
        g[AT] = li(0xA000_0000);
        g[T8] = g[T7] | g[AT];
        g[V0] = 0;
        any_sw(m, g[T8], 0, g[T6]);
    } else {
        g[V0] = u64::MAX;
    }
    g[RA] = any_lw(m, g[SP], 0x14);
    g[SP] = addu(g[SP], 0x18);
}

/// `func_800944E0(direction, cartridge, rdram, bytes)` (`osPiRawStartDma`): waits for the PI, then starts a transfer: the two
/// addresses and `bytes - 1` go to its registers (`PI_WR_LEN` for `direction` 0, from the cartridge; `PI_RD_LEN` for 1),
/// and 0; for any other `direction` -1, the addresses written all the same.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_800944E0(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x28i64) as u64);
    any_sw(m, g[SP], 0x1C, g[RA]);
    any_sw(m, g[SP], 0x28, g[A0]);
    any_sw(m, g[SP], 0x2C, g[A1]);
    any_sw(m, g[SP], 0x30, g[A2]);
    any_sw(m, g[SP], 0x34, g[A3]);
    any_sw(m, g[SP], 0x18, g[S1]);
    any_sw(m, g[SP], 0x14, g[S0]);
    g[T6] = li(0xA460_0000);
    g[S0] = any_lw(m, g[T6], 0x10);
    g[T7] = g[S0] & 3;
    if g[T7] != 0 {
        loop {
            g[T8] = li(0xA460_0000);
            g[S0] = any_lw(m, g[T8], 0x10);
            g[T9] = g[S0] & 3;
            if g[T9] == 0 {
                break;
            }
        }
    }
    'b_800945AC: {
        g[A0] = any_lw(m, g[SP], 0x30);
        call(imports::func_80088360, m, ctx);
        let g = &mut ctx.gpr;
        g[T0] = li(0xA460_0000);
        any_sw(m, g[T0], 0, g[V0]);
        g[T1] = li(0x8000_0000);
        g[T1] = any_lw(m, g[T1], 0x308);
        g[T2] = any_lw(m, g[SP], 0x2C);
        g[AT] = li(0x1FFF_FFFF);
        g[T3] = g[T1] | g[T2];
        g[T4] = g[T3] & g[AT];
        g[T5] = li(0xA460_0000);
        any_sw(m, g[T5], 4, g[T4]);
        g[S1] = any_lw(m, g[SP], 0x28);
        g[AT] = 1;
        if g[S1] == 0 {
            g[T6] = any_lw(m, g[SP], 0x34);
            g[T8] = li(0xA460_0000);
            g[T7] = addu(g[T6], u64::MAX);
            any_sw(m, g[T8], 0xC, g[T7]);
        } else {
            if g[S1] != g[AT] {
                g[V0] = u64::MAX;
                break 'b_800945AC;
            }
            g[T9] = any_lw(m, g[SP], 0x34);
            g[T1] = li(0xA460_0000);
            g[T0] = addu(g[T9], u64::MAX);
            any_sw(m, g[T1], 8, g[T0]);
        }
        g[V0] = 0;
    }
    let g = &mut ctx.gpr;
    g[RA] = any_lw(m, g[SP], 0x1C);
    g[S0] = any_lw(m, g[SP], 0x14);
    g[S1] = any_lw(m, g[SP], 0x18);
    g[SP] = addu(g[SP], 0x28);
}

/// `func_8008B580()` (`__osInitialize_common`): the machine's start. The FPU is on, FCR31 is `0x01000800` (the oracle and we
/// only keep its rounding: to nearest), the PIF is told that the start went well (bit 3 of its last word, or it stops the console), the
/// four exception vectors get the code of `func_8008CB00`, the caches are cleared; the clock's rate (`[0x800A7B40]`, 64 bits) is
/// three quarters of the ROM header's word, if that isn't 0; after a cold start (`[0x8000030C]` 0) the 64 bytes at `0x8000031C`
/// are cleared; the VI's clock (`[0x800A7B48]`) is the picture standard's (`[0x80000300]`).
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8008B580(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x38i64) as u64);
    sw(m, g[SP], 0x1C, g[RA]);
    g[T6] = 1;
    g[AT] = li(0x8015_0000);
    sw(m, g[SP], 0x18, g[S0]);
    sw(m, g[SP], 0x30, 0);
    sw(m, g[AT], -0x6140, g[T6]);
    call(imports::func_80093C10, m, ctx);
    let g = &mut ctx.gpr;
    g[S0] = g[V0];
    g[AT] = li(0x2000_0000);
    g[A0] = g[S0] | g[AT];
    call(imports::func_80093C00, m, ctx);
    let g = &mut ctx.gpr;
    g[A0] = li(0x100_0800);
    call(imports::func_80093C20, m, ctx);
    let g = &mut ctx.gpr;
    g[A0] = li(0x1FC0_07FC);
    g[A1] = addu(g[SP], 0x34);
    call(imports::func_80093C30, m, ctx);
    let g = &mut ctx.gpr;
    if g[V0] != 0 {
        loop {
            let g = &mut ctx.gpr;
            g[A0] = li(0x1FC0_07FC);
            g[A1] = addu(g[SP], 0x34);
            call(imports::func_80093C30, m, ctx);
            let g = &mut ctx.gpr;
            if g[V0] == 0 {
                break;
            }
        }
    }
    let g = &mut ctx.gpr;
    g[A1] = lw(m, g[SP], 0x34);
    g[A0] = li(0x1FC0_07FC);
    g[T7] = g[A1] | 8;
    g[A1] = g[T7];
    call(imports::func_80093C80, m, ctx);
    let g = &mut ctx.gpr;
    if g[V0] != 0 {
        loop {
            let g = &mut ctx.gpr;
            g[A1] = lw(m, g[SP], 0x34);
            g[A0] = li(0x1FC0_07FC);
            g[T8] = g[A1] | 8;
            g[A1] = g[T8];
            call(imports::func_80093C80, m, ctx);
            let g = &mut ctx.gpr;
            if g[V0] == 0 {
                break;
            }
        }
    }
    let g = &mut ctx.gpr;
    g[T0] = li(0x8008_CB00);
    g[AT] = lw(m, g[T0], 0);
    g[T9] = li(0x8000_0000);
    g[T5] = li(0x8009_0000);
    sw(m, g[T9], 0, g[AT]);
    g[T3] = lw(m, g[T0], 4);
    g[T5] = addu(g[T5], (-0x3500i64) as u64);
    g[T4] = li(0x8000_0000);
    sw(m, g[T9], 4, g[T3]);
    g[AT] = lw(m, g[T0], 8);
    g[T4] = g[T4] | 0x80;
    g[T1] = li(0x8009_0000);
    sw(m, g[T9], 8, g[AT]);
    g[T3] = lw(m, g[T0], 0xC);
    g[T1] = addu(g[T1], (-0x3500i64) as u64);
    g[T2] = li(0x8000_0000);
    sw(m, g[T9], 0xC, g[T3]);
    g[AT] = lw(m, g[T5], 0);
    g[T2] = g[T2] | 0x100;
    g[T6] = li(0x8009_0000);
    sw(m, g[T4], 0, g[AT]);
    g[T8] = lw(m, g[T5], 4);
    g[T6] = addu(g[T6], (-0x3500i64) as u64);
    g[T7] = li(0x8000_0000);
    sw(m, g[T4], 4, g[T8]);
    g[AT] = lw(m, g[T5], 8);
    g[T7] = g[T7] | 0x180;
    g[A0] = li(0x8000_0000);
    sw(m, g[T4], 8, g[AT]);
    g[T8] = lw(m, g[T5], 0xC);
    g[A1] = 0x190;
    sw(m, g[T4], 0xC, g[T8]);
    g[AT] = lw(m, g[T1], 0);
    sw(m, g[T2], 0, g[AT]);
    g[T3] = lw(m, g[T1], 4);
    sw(m, g[T2], 4, g[T3]);
    g[AT] = lw(m, g[T1], 8);
    sw(m, g[T2], 8, g[AT]);
    g[T3] = lw(m, g[T1], 0xC);
    sw(m, g[T2], 0xC, g[T3]);
    g[AT] = lw(m, g[T6], 0);
    sw(m, g[T7], 0, g[AT]);
    g[T8] = lw(m, g[T6], 4);
    sw(m, g[T7], 4, g[T8]);
    g[AT] = lw(m, g[T6], 8);
    sw(m, g[T7], 8, g[AT]);
    g[T8] = lw(m, g[T6], 0xC);
    sw(m, g[T7], 0xC, g[T8]);
    call(imports::func_80093900, m, ctx);
    let g = &mut ctx.gpr;
    g[A0] = li(0x8000_0000);
    g[A1] = 0x190;
    call(imports::func_80093CD0, m, ctx);
    call(imports::func_80093D50, m, ctx);
    let g = &mut ctx.gpr;
    g[A0] = 4;
    g[A1] = addu(g[SP], 0x30);
    call(imports::func_80093890, m, ctx);
    let g = &mut ctx.gpr;
    g[T0] = lw(m, g[SP], 0x30);
    g[AT] = (-0x10i64) as u64;
    g[T9] = g[T0] & g[AT];
    sw(m, g[SP], 0x30, g[T9]);
    if g[T9] != 0 {
        g[AT] = li(0x800A_0000);
        g[T3] = g[T9];
        g[T2] = 0;
        sw(m, g[AT], 0x7B40, g[T2]);
        sw(m, g[AT], 0x7B44, g[T3]);
    }
    g[A0] = li(0x800A_0000);
    g[A1] = li(0x800A_0000);
    g[A1] = lw(m, g[A1], 0x7B44);
    g[A0] = lw(m, g[A0], 0x7B40);
    g[A2] = 0;
    g[A3] = 3;
    call(imports::func_8008AC48, m, ctx);
    let g = &mut ctx.gpr;
    sw(m, g[SP], 0x20, g[V0]);
    sw(m, g[SP], 0x24, g[V1]);
    g[A1] = lw(m, g[SP], 0x24);
    g[A0] = lw(m, g[SP], 0x20);
    g[A2] = 0;
    g[A3] = 4;
    call(imports::func_8008AB48, m, ctx);
    let g = &mut ctx.gpr;
    g[T1] = li(0x8000_0000);
    g[T1] = lw(m, g[T1], 0x30C);
    g[AT] = li(0x800A_0000);
    sw(m, g[AT], 0x7B40, g[V0]);
    sw(m, g[AT], 0x7B44, g[V1]);
    if g[T1] == 0 {
        g[A0] = li(0x8000_031C);
        g[A1] = 0x40;
        call(imports::func_80092850, m, ctx);
    }
    let g = &mut ctx.gpr;
    g[T5] = li(0x8000_0000);
    g[T5] = lw(m, g[T5], 0x300);
    if g[T5] != 0 {
        g[T7] = li(0x8000_0000);
        g[T7] = lw(m, g[T7], 0x300);
        g[AT] = 2;
        if g[T7] != g[AT] {
            g[T8] = li(0x2E6_D354);
            g[AT] = li(0x800A_0000);
            sw(m, g[AT], 0x7B48, g[T8]);
        } else {
            g[T6] = li(0x2E6_025C);
            g[AT] = li(0x800A_0000);
            sw(m, g[AT], 0x7B48, g[T6]);
        }
    } else {
        g[T4] = li(0x2F5_B2D2);
        g[AT] = li(0x800A_0000);
        sw(m, g[AT], 0x7B48, g[T4]);
    }
    g[RA] = lw(m, g[SP], 0x1C);
    g[S0] = lw(m, g[SP], 0x18);
    g[SP] = addu(g[SP], 0x38);
}

/// `func_8008BC30(record)`, a thread's body (the VI manager's, by shape: `viMgrMain`): takes messages from `[record + 0xC]` for ever.
/// 0xD, a new half picture: the next picture's settings go to the VI ([`func_800941E0`]); every so many (`[context + 2]`, at least 1)
/// the game's own message for it is sent; the count of half pictures (`[0x8014C51C]`) and the 64-bit time (`[0x8014C510]`, by
/// `osGetCount`) go on. 0xE: a timer ran out (`func_80093E3C`). It doesn't return.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8008BC30(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x50i64) as u64);
    sw(m, g[SP], 0x34, g[RA]);
    sw(m, g[SP], 0x30, g[S7]);
    g[S7] = g[A0];
    sw(m, g[SP], 0x2C, g[S6]);
    sw(m, g[SP], 0x28, g[S5]);
    sw(m, g[SP], 0x24, g[S4]);
    sw(m, g[SP], 0x20, g[S3]);
    sw(m, g[SP], 0x1C, g[S2]);
    sw(m, g[SP], 0x18, g[S1]);
    sw(m, g[SP], 0x14, g[S0]);
    sw(m, g[SP], 0x44, 0);
    call(imports::func_800941D0, m, ctx);
    let g = &mut ctx.gpr;
    g[V1] = lhu(m, g[V0], 2);
    g[AT] = li(0x8015_0000);
    g[S6] = 0xE;
    sh(m, g[AT], -0x4F20, g[V1]);
    if g[V1] == 0 {
        g[V1] = 1;
        g[AT] = li(0x8015_0000);
        sh(m, g[AT], -0x4F20, g[V1]);
    }
    g[S3] = li(0x8015_0000);
    g[S2] = li(0x8015_0000);
    g[S1] = li(0x8014_C510);
    g[S2] = addu(g[S2], (-0x3AE8i64) as u64);
    g[S3] = addu(g[S3], (-0x3AE4i64) as u64);
    g[S5] = 0xD;
    g[S4] = addu(g[SP], 0x44);
    loop {
        let g = &mut ctx.gpr;
        g[A0] = lw(m, g[S7], 0xC);
        loop {
            let g = &mut ctx.gpr;
            g[A1] = g[S4];
            g[A2] = 1;
            call(imports::func_80087E80, m, ctx);
            let g = &mut ctx.gpr;
            g[T6] = lw(m, g[SP], 0x44);
            g[V1] = lhu(m, g[T6], 0);
            if g[V1] == g[S5] {
                break;
            }
            if g[V1] == g[S6] {
                call(imports::func_80093E3C, m, ctx);
                let g = &mut ctx.gpr;
                g[A0] = lw(m, g[S7], 0xC);
            } else {
                g[A0] = lw(m, g[S7], 0xC);
            }
        }
        call(imports::func_800941E0, m, ctx);
        let g = &mut ctx.gpr;
        g[V1] = li(0x8015_0000);
        g[V1] = lhu(m, g[V1], -0x4F20);
        g[AT] = li(0x8015_0000);
        g[V1] = addu(g[V1], u64::MAX);
        g[T7] = g[V1] & 0xFFFF;
        sh(m, g[AT], -0x4F20, g[T7]);
        if g[T7] == 0 {
            call(imports::func_800941D0, m, ctx);
            let g = &mut ctx.gpr;
            g[T8] = lw(m, g[V0], 0x10);
            g[S0] = g[V0];
            g[A2] = 0;
            if g[T8] == 0 {
                g[V1] = lhu(m, g[S0], 2);
            } else {
                g[A0] = lw(m, g[V0], 0x10);
                g[A1] = lw(m, g[V0], 0x14);
                call(imports::func_8008C930, m, ctx);
                let g = &mut ctx.gpr;
                g[V1] = lhu(m, g[S0], 2);
            }
            let g = &mut ctx.gpr;
            g[AT] = li(0x8015_0000);
            sh(m, g[AT], -0x4F20, g[V1]);
        }
        let g = &mut ctx.gpr;
        g[T9] = lw(m, g[S3], 0);
        g[S0] = lw(m, g[S2], 0);
        g[T0] = addu(g[T9], 1);
        sw(m, g[S3], 0, g[T0]);
        call(imports::func_8008C550, m, ctx);
        let g = &mut ctx.gpr;
        g[T5] = lw(m, g[S1], 4);
        g[S0] = subu(g[V0], g[S0]);
        g[T4] = lw(m, g[S1], 0);
        g[T7] = addu(g[S0], g[T5]);
        g[T2] = 0;
        g[AT] = sltu(g[T7], g[T5]);
        g[T6] = addu(g[AT], g[T2]);
        g[T6] = addu(g[T6], g[T4]);
        sw(m, g[S2], 0, g[V0]);
        sw(m, g[S1], 0, g[T6]);
        sw(m, g[S1], 4, g[T7]);
    }
}

/// `func_800947F0(record)`, a thread's body (the PI manager's, by shape: `__osDevMgrMain`): takes requests from `[record + 8]` for ever,
/// one transfer at a time (the token on `[record + 0x10]`). 0xB, 0xC: a transfer from or to the cartridge (by the function at `[record + 0x14]`),
/// 0xF, 0x10: the same by a handle (`[record + 0x18]`); once its end is told (`[record + 0xC]`) the request goes back to the
/// queue it names. 0xA: goes back at once. The first part (a handle of kind 2) is the disk drive's. It doesn't return.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_800947F0(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x48i64) as u64);
    any_sw(m, g[SP], 0x48, g[A0]);
    g[T6] = any_lw(m, g[SP], 0x48);
    any_sw(m, g[SP], 0x1C, g[RA]);
    any_sw(m, g[SP], 0x30, 0);
    any_sw(m, g[SP], 0x44, 0);
    any_sw(m, g[SP], 0x38, 0);
    any_sw(m, g[SP], 0x34, g[T6]);
    'l_80094810: loop {
        let g = &mut ctx.gpr;
        'b_80094AB4: {
            g[T7] = any_lw(m, g[SP], 0x34);
            g[A1] = addu(g[SP], 0x44);
            g[A2] = 1;
            g[A0] = any_lw(m, g[T7], 8);
            call(imports::func_80087E80, m, ctx);
            let g = &mut ctx.gpr;
            g[T8] = any_lw(m, g[SP], 0x44);
            g[T9] = any_lw(m, g[T8], 0x14);
            if g[T9] != 0 {
                g[T0] = lbu(m, g[T9], 4);
                g[AT] = 2;
                if g[T0] == g[AT] {
                    g[T1] = any_lw(m, g[T9], 0x14);
                    g[AT] = 1;
                    if g[T1] != 0 && g[T1] != g[AT] {
                        break 'b_80094AB4;
                    }
                    g[T2] = any_lw(m, g[SP], 0x44);
                    g[T0] = u64::MAX;
                    g[AT] = 3;
                    g[T3] = any_lw(m, g[T2], 0x14);
                    g[T4] = addu(g[T3], 0x14);
                    any_sw(m, g[SP], 0x28, g[T4]);
                    g[T5] = lhu(m, g[T4], 6);
                    g[T6] = sll(g[T5], 3);
                    g[T6] = addu(g[T6], g[T5]);
                    g[T6] = sll(g[T6], 2);
                    g[T7] = addu(g[T4], g[T6]);
                    g[T8] = addu(g[T7], 0x18);
                    any_sw(m, g[SP], 0x2C, g[T8]);
                    any_sw(m, g[T4], 8, g[T0]);
                    g[T9] = any_lw(m, g[SP], 0x28);
                    g[T1] = lhu(m, g[T9], 4);
                    if g[T1] != g[AT] {
                        g[T2] = any_lw(m, g[SP], 0x2C);
                        g[T3] = any_lw(m, g[T2], 4);
                        g[T5] = any_lw(m, g[T2], 0xC);
                        g[T6] = subu(g[T3], g[T5]);
                        any_sw(m, g[T2], 4, g[T6]);
                    }
                    'b_800948EC: {
                        g[T7] = any_lw(m, g[SP], 0x28);
                        g[AT] = 2;
                        g[T8] = lhu(m, g[T7], 4);
                        if g[T8] == g[AT] {
                            g[T0] = any_lw(m, g[SP], 0x44);
                            g[T4] = any_lw(m, g[T0], 0x14);
                            g[T9] = any_lw(m, g[T4], 0x14);
                            if g[T9] == 0 {
                                g[T1] = 1;
                                any_sw(m, g[SP], 0x30, g[T1]);
                                break 'b_800948EC;
                            }
                        }
                        any_sw(m, g[SP], 0x30, 0);
                    }
                    g[T3] = any_lw(m, g[SP], 0x34);
                    g[A1] = addu(g[SP], 0x3C);
                    g[A2] = 1;
                    g[A0] = any_lw(m, g[T3], 0x10);
                    call(imports::func_80087E80, m, ctx);
                    let g = &mut ctx.gpr;
                    g[A0] = li(0x10_0401);
                    call(imports::func_80097990, m, ctx);
                    let g = &mut ctx.gpr;
                    g[T6] = any_lw(m, g[SP], 0x28);
                    g[T5] = any_lw(m, g[SP], 0x44);
                    g[AT] = li(0x8000_0000);
                    g[A2] = any_lw(m, g[T6], 0x10);
                    g[A1] = li(0x500_0510);
                    g[T2] = g[A2] | g[AT];
                    g[A2] = g[T2];
                    g[A0] = any_lw(m, g[T5], 0x14);
                    call(imports::func_800979F0, m, ctx);
                    loop {
                        let g = &mut ctx.gpr;
                        g[T7] = any_lw(m, g[SP], 0x34);
                        g[A1] = addu(g[SP], 0x40);
                        g[A2] = 1;
                        g[A0] = any_lw(m, g[T7], 0xC);
                        call(imports::func_80087E80, m, ctx);
                        let g = &mut ctx.gpr;
                        g[T8] = any_lw(m, g[SP], 0x44);
                        g[AT] = 0x1D;
                        g[T0] = any_lw(m, g[T8], 0x14);
                        g[T4] = addu(g[T0], 0x14);
                        any_sw(m, g[SP], 0x28, g[T4]);
                        g[T9] = lhu(m, g[T4], 6);
                        g[T1] = sll(g[T9], 3);
                        g[T1] = addu(g[T1], g[T9]);
                        g[T1] = sll(g[T1], 2);
                        g[T3] = addu(g[T4], g[T1]);
                        g[T5] = addu(g[T3], 0x18);
                        any_sw(m, g[SP], 0x2C, g[T5]);
                        g[T6] = any_lw(m, g[T3], 0x18);
                        if g[T6] == g[AT] {
                            g[A2] = any_lw(m, g[T4], 0x10);
                            g[AT] = li(0x1000_0000);
                            g[A1] = li(0x500_0000);
                            g[T2] = g[A2] | g[AT];
                            g[A2] = g[T2];
                            g[A1] = g[A1] | 0x510;
                            g[A0] = any_lw(m, g[T8], 0x14);
                            call(imports::func_800979F0, m, ctx);
                            let g = &mut ctx.gpr;
                            g[T7] = any_lw(m, g[SP], 0x44);
                            g[T0] = any_lw(m, g[SP], 0x28);
                            g[A1] = li(0x500_0510);
                            g[A0] = any_lw(m, g[T7], 0x14);
                            g[A2] = any_lw(m, g[T0], 0x10);
                            call(imports::func_800979F0, m, ctx);
                            let g = &mut ctx.gpr;
                            g[T9] = any_lw(m, g[SP], 0x44);
                            g[A1] = li(0x500_0508);
                            g[A2] = addu(g[SP], 0x24);
                            g[A0] = any_lw(m, g[T9], 0x14);
                            call(imports::func_80097B80, m, ctx);
                            let g = &mut ctx.gpr;
                            g[T1] = any_lw(m, g[SP], 0x24);
                            g[AT] = li(0x200_0000);
                            g[T5] = g[T1] & g[AT];
                            if g[T5] != 0 {
                                g[T6] = any_lw(m, g[SP], 0x28);
                                g[T3] = any_lw(m, g[SP], 0x44);
                                g[AT] = li(0x100_0000);
                                g[A2] = any_lw(m, g[T6], 0x10);
                                g[A1] = li(0x500_0510);
                                g[T8] = g[A2] | g[AT];
                                g[A2] = g[T8];
                                g[A0] = any_lw(m, g[T3], 0x14);
                                call(imports::func_800979F0, m, ctx);
                            }
                            let g = &mut ctx.gpr;
                            g[T2] = any_lw(m, g[SP], 0x2C);
                            g[T4] = 4;
                            g[T7] = 2;
                            g[T0] = li(0xA460_0000);
                            g[A0] = li(0x10_0000);
                            any_sw(m, g[T2], 0, g[T4]);
                            any_sw(m, g[T0], 0x10, g[T7]);
                            g[A0] = g[A0] | 0xC01;
                            call(imports::func_80097D20, m, ctx);
                        }
                        let g = &mut ctx.gpr;
                        g[T9] = any_lw(m, g[SP], 0x44);
                        g[A2] = 0;
                        g[A0] = any_lw(m, g[T9], 4);
                        g[A1] = g[T9];
                        call(imports::func_8008C930, m, ctx);
                        let g = &mut ctx.gpr;
                        g[T1] = any_lw(m, g[SP], 0x30);
                        g[AT] = 1;
                        if g[T1] == g[AT] {
                            g[T5] = any_lw(m, g[SP], 0x44);
                            g[T3] = any_lw(m, g[T5], 0x14);
                            g[T6] = any_lw(m, g[T3], 0x2C);
                            if g[T6] == 0 {
                                any_sw(m, g[SP], 0x30, 0);
                                continue;
                            }
                        }
                        g[T8] = any_lw(m, g[SP], 0x34);
                        g[A1] = 0;
                        g[A2] = 0;
                        g[A0] = any_lw(m, g[T8], 0x10);
                        call(imports::func_8008C930, m, ctx);
                        let g = &mut ctx.gpr;
                        g[T4] = any_lw(m, g[SP], 0x44);
                        g[AT] = 1;
                        g[T2] = any_lw(m, g[T4], 0x14);
                        g[T7] = lhu(m, g[T2], 0x1A);
                        if g[T7] != g[AT] {
                            break;
                        }
                        call(imports::func_80097D70, m, ctx);
                        continue 'l_80094810;
                    }
                    continue 'l_80094810;
                }
            }
        }
        let g = &mut ctx.gpr;
        'b_80094C14: {
            'b_80094C0C: {
                g[T0] = any_lw(m, g[SP], 0x44);
                g[T9] = lhu(m, g[T0], 0);
                g[T1] = addu(g[T9], (-0xAi64) as u64);
                g[AT] = sltu(g[T1], 7);
                if g[AT] != 0 {
                    g[T1] = sll(g[T1], 2);
                    g[AT] = li(0x800B_0000);
                    let jr_addend_80094ADC = g[T1];
                    g[AT] = addu(g[AT], g[T1]);
                    g[T1] = addu(g[AT], (-0x1EE0i64) as u64);
                    match jr_addend_80094ADC >> 2 {
                        0 => {
                            g[T2] = any_lw(m, g[SP], 0x44);
                            g[A2] = 0;
                            g[A0] = any_lw(m, g[T2], 4);
                            g[A1] = g[T2];
                            call(imports::func_8008C930, m, ctx);
                            let g = &mut ctx.gpr;
                            g[T7] = u64::MAX;
                            any_sw(m, g[SP], 0x38, g[T7]);
                            break 'b_80094C14;
                        }
                        1 => {}
                        2 => {
                            g[T8] = any_lw(m, g[SP], 0x34);
                            g[A1] = addu(g[SP], 0x3C);
                            g[A2] = 1;
                            g[A0] = any_lw(m, g[T8], 0x10);
                            call(imports::func_80087E80, m, ctx);
                            let g = &mut ctx.gpr;
                            g[T2] = any_lw(m, g[SP], 0x34);
                            g[T4] = any_lw(m, g[SP], 0x44);
                            g[A0] = 1;
                            g[T9] = any_lw(m, g[T2], 0x14);
                            g[A1] = any_lw(m, g[T4], 0xC);
                            g[A2] = any_lw(m, g[T4], 8);
                            g[A3] = any_lw(m, g[T4], 0x10);
                            call(imports::runtime::get_function(g[T9] as i32).expect("LOOKUP_FUNC"), m, ctx);
                            let g = &mut ctx.gpr;
                            any_sw(m, g[SP], 0x38, g[V0]);
                            break 'b_80094C14;
                        }
                        3 | 4 => {
                            break 'b_80094C0C;
                        }
                        5 => {
                            g[T7] = any_lw(m, g[SP], 0x34);
                            g[A1] = addu(g[SP], 0x3C);
                            g[A2] = 1;
                            g[A0] = any_lw(m, g[T7], 0x10);
                            call(imports::func_80087E80, m, ctx);
                            let g = &mut ctx.gpr;
                            g[T0] = any_lw(m, g[SP], 0x44);
                            g[T5] = any_lw(m, g[SP], 0x34);
                            g[A1] = 0;
                            g[T1] = any_lw(m, g[T0], 0x10);
                            g[A0] = any_lw(m, g[T0], 0x14);
                            g[A2] = any_lw(m, g[T0], 0xC);
                            g[A3] = any_lw(m, g[T0], 8);
                            any_sw(m, g[SP], 0x10, g[T1]);
                            g[T9] = any_lw(m, g[T5], 0x18);
                            call(imports::runtime::get_function(g[T9] as i32).expect("LOOKUP_FUNC"), m, ctx);
                            let g = &mut ctx.gpr;
                            any_sw(m, g[SP], 0x38, g[V0]);
                            break 'b_80094C14;
                        }
                        6 => {
                            g[T3] = any_lw(m, g[SP], 0x34);
                            g[A1] = addu(g[SP], 0x3C);
                            g[A2] = 1;
                            g[A0] = any_lw(m, g[T3], 0x10);
                            call(imports::func_80087E80, m, ctx);
                            let g = &mut ctx.gpr;
                            g[T6] = any_lw(m, g[SP], 0x44);
                            g[T4] = any_lw(m, g[SP], 0x34);
                            g[A1] = 1;
                            g[T8] = any_lw(m, g[T6], 0x10);
                            g[A0] = any_lw(m, g[T6], 0x14);
                            g[A2] = any_lw(m, g[T6], 0xC);
                            g[A3] = any_lw(m, g[T6], 8);
                            any_sw(m, g[SP], 0x10, g[T8]);
                            g[T9] = any_lw(m, g[T4], 0x18);
                            call(imports::runtime::get_function(g[T9] as i32).expect("LOOKUP_FUNC"), m, ctx);
                            let g = &mut ctx.gpr;
                            any_sw(m, g[SP], 0x38, g[V0]);
                            break 'b_80094C14;
                        }
                        _ => {
                            imports::runtime::switch_error(c"func_800947F0".as_ptr(), 0x8009_4ADC, 0x800A_E120);
                        }
                    }
                    let g = &mut ctx.gpr;
                    g[T5] = any_lw(m, g[SP], 0x34);
                    g[A1] = addu(g[SP], 0x3C);
                    g[A2] = 1;
                    g[A0] = any_lw(m, g[T5], 0x10);
                    call(imports::func_80087E80, m, ctx);
                    let g = &mut ctx.gpr;
                    g[T6] = any_lw(m, g[SP], 0x34);
                    g[T3] = any_lw(m, g[SP], 0x44);
                    g[A0] = 0;
                    g[T9] = any_lw(m, g[T6], 0x14);
                    g[A1] = any_lw(m, g[T3], 0xC);
                    g[A2] = any_lw(m, g[T3], 8);
                    g[A3] = any_lw(m, g[T3], 0x10);
                    call(imports::runtime::get_function(g[T9] as i32).expect("LOOKUP_FUNC"), m, ctx);
                    let g = &mut ctx.gpr;
                    any_sw(m, g[SP], 0x38, g[V0]);
                    break 'b_80094C14;
                }
            }
            let g = &mut ctx.gpr;
            g[T0] = u64::MAX;
            any_sw(m, g[SP], 0x38, g[T0]);
        }
        let g = &mut ctx.gpr;
        g[T1] = any_lw(m, g[SP], 0x38);
        if g[T1] == 0 {
            g[T5] = any_lw(m, g[SP], 0x34);
            g[A1] = addu(g[SP], 0x40);
            g[A2] = 1;
            g[A0] = any_lw(m, g[T5], 0xC);
            call(imports::func_80087E80, m, ctx);
            let g = &mut ctx.gpr;
            g[T3] = any_lw(m, g[SP], 0x44);
            g[A2] = 0;
            g[A0] = any_lw(m, g[T3], 4);
            g[A1] = g[T3];
            call(imports::func_8008C930, m, ctx);
            let g = &mut ctx.gpr;
            g[T6] = any_lw(m, g[SP], 0x34);
            g[A1] = 0;
            g[A2] = 0;
            g[A0] = any_lw(m, g[T6], 0x10);
            call(imports::func_8008C930, m, ctx);
        }
    }
}

/// `func_80011CDC(cartridge, to, bytes)` (`rom_read`): `bytes` of the cartridge to RDRAM, 0x800 at a time (`func_80011B18`), the sound
/// looked after before and after each (`func_80008F28`).
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80011CDC(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x28i64) as u64);
    sw(m, g[SP], 0x24, g[RA]);
    sw(m, g[SP], 0x20, g[S3]);
    sw(m, g[SP], 0x1C, g[S2]);
    sw(m, g[SP], 0x18, g[S1]);
    g[S1] = g[A2];
    g[S2] = g[A0];
    g[S3] = g[A1];
    sw(m, g[SP], 0x14, g[S0]);
    call(imports::func_80008F28, m, ctx);
    let g = &mut ctx.gpr;
    g[AT] = slt(g[S1], 0x801);
    if (g[S1] as i64) > 0 {
        loop {
            let g = &mut ctx.gpr;
            g[A0] = g[S2];
            if g[AT] != 0 {
                g[S0] = g[S1];
            } else {
                g[S0] = 0x800;
            }
            g[A1] = g[S3];
            g[A2] = g[S0];
            call(imports::func_80011B18, m, ctx);
            let g = &mut ctx.gpr;
            g[S1] = subu(g[S1], g[S0]);
            g[S2] = addu(g[S2], g[S0]);
            g[S3] = addu(g[S3], g[S0]);
            call(imports::func_80008F28, m, ctx);
            let g = &mut ctx.gpr;
            if (g[S1] as i64) <= 0 {
                break;
            }
            g[AT] = slt(g[S1], 0x801);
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

/// `func_80011D60(cartridge, to, bytes)` (`rom_read_small`): as [`func_80011CDC`], by `func_80011BDC`.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80011D60(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x28i64) as u64);
    sw(m, g[SP], 0x24, g[RA]);
    sw(m, g[SP], 0x20, g[S3]);
    sw(m, g[SP], 0x1C, g[S2]);
    sw(m, g[SP], 0x18, g[S1]);
    g[S1] = g[A2];
    g[S2] = g[A0];
    g[S3] = g[A1];
    sw(m, g[SP], 0x14, g[S0]);
    call(imports::func_80008F28, m, ctx);
    let g = &mut ctx.gpr;
    g[AT] = slt(g[S1], 0x801);
    if (g[S1] as i64) > 0 {
        loop {
            let g = &mut ctx.gpr;
            g[A0] = g[S2];
            if g[AT] != 0 {
                g[S0] = g[S1];
            } else {
                g[S0] = 0x800;
            }
            g[A1] = g[S3];
            g[A2] = g[S0];
            call(imports::func_80011BDC, m, ctx);
            let g = &mut ctx.gpr;
            g[S1] = subu(g[S1], g[S0]);
            g[S2] = addu(g[S2], g[S0]);
            g[S3] = addu(g[S3], g[S0]);
            call(imports::func_80008F28, m, ctx);
            let g = &mut ctx.gpr;
            if (g[S1] as i64) <= 0 {
                break;
            }
            g[AT] = slt(g[S1], 0x801);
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
