//! From the console's start to the game's main loop (NOTES.md, "The runtime"): the entry point's second
//! half, the first thread, and the main thread, which is the game.

#![allow(non_snake_case)]

use crate::imports;
use crate::os::{any_lw, any_sw};
use crate::recomp::{addu, call, enter, fpu, ld, lh, li, lw, reg::*, sd, slt, sltu, sra, subu, sw, RecompContext};

/// `recomp_entrypoint` (`0x80000400`), where the console starts: a stack (`sp = 0x800A2830`, below the data segment's end) and on to [`func_80000450`].
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn recomp_entrypoint(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let g = &mut ctx.gpr;
    g[T2] = li(0x8000_0450);
    g[SP] = li(0x800A_2830);
    call(imports::func_80000450, &mut mem, ctx);
}

/// `func_80000450()`, the entry point's second half: `VI_ORIGIN`'s neighbour `VI_V_START` (`0xA4400024`) = 0, a picture without lines;
/// the data segment copied from where the loader put it to where it belongs, which is the same place (`0x80000520` to `0x800AE8B0`);
/// the rest of the first 4 MB cleared; then `func_8002F4D0`, which doesn't return on the console (here it does, once the
/// first thread is on its way).
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_80000450(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[A1] = li(0x1120);
    g[T7] = li(0xA_F4B0);
    g[V1] = addu(g[A1], (-0xC00i64) as u64);
    g[AT] = li(0x8000_0000);
    g[A2] = subu(g[T7], g[A1]);
    g[T8] = g[V1] | g[AT];
    g[SP] = addu(g[SP], (-0x18i64) as u64);
    any_sw(m, g[SP], 0x14, g[RA]);
    g[T6] = li(0xA440_0000);
    g[V0] = li(0x8000_0000);
    any_sw(m, g[T6], 0x24, 0);
    g[A3] = g[A2];
    g[V1] = g[T8];
    g[V0] = addu(g[V0], 0x520);
    g[A0] = 0;
    g[T9] = sra(g[A2], 2);
    if (g[A2] as i64) < 0 {
        g[AT] = addu(g[A2], 3);
        g[T9] = sra(g[AT], 2);
    }
    if (g[T9] as i64) <= 0 {
        g[V1] = li(0x8040_0000);
    } else {
        g[A1] = sra(g[A3], 2);
        if (g[A3] as i64) < 0 {
            g[AT] = addu(g[A3], 3);
            g[A1] = sra(g[AT], 2);
        }
        loop {
            g[T0] = any_lw(m, g[V1], 0);
            g[A0] = addu(g[A0], 1);
            g[AT] = slt(g[A0], g[A1]);
            g[V1] = addu(g[V1], 4);
            g[V0] = addu(g[V0], 4);
            any_sw(m, g[V0], -4, g[T0]);
            if g[AT] == 0 {
                break;
            }
        }
        g[V1] = li(0x8040_0000);
    }
    g[AT] = sltu(g[V0], g[V1]);
    if g[AT] == 0 {
        g[V0] = addu(g[V0], 4);
    } else {
        loop {
            g[V0] = addu(g[V0], 4);
            g[AT] = sltu(g[V0], g[V1]);
            any_sw(m, g[V0], -4, 0);
            if g[AT] == 0 {
                break;
            }
        }
    }
    call(imports::func_8002F4D0, m, ctx);
    let g = &mut ctx.gpr;
    g[RA] = any_lw(m, g[SP], 0x14);
    g[SP] = addu(g[SP], 0x18);
}

/// `func_8002F550(arg)`, the first thread's body (`0x800D7750`): starts the VI manager (`func_8008BAB0`), chooses the picture's
/// settings by the console's standard (`[0x80000300]`: 1 NTSC, 2 MPAL, 0 PAL; any other leaves what `0x801144D8` held, a `// QUIRK:`
/// nobody meets), 0x50 bytes copied to `0x801144D8` and from there to `0x80114488`, gives them to the VI and has it black; starts the PI
/// manager; makes the main thread (`0x800D7A00`, [`func_8002F750`], priority 10) and starts it, unless the halfword `0x800A2830`
/// isn't 0. Then it becomes the idle thread: priority 0, and a branch to itself (`pause_self`).
///
/// Frame (`sp - 0x20`): `ra` at `+0x1C`, the argument at `+0x20`.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8002F550(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x20i64) as u64);
    sw(m, g[SP], 0x1C, g[RA]);
    sw(m, g[SP], 0x20, g[A0]);
    g[A0] = 0xFE;
    call(imports::func_8008BAB0, m, ctx);
    let g = &mut ctx.gpr;
    g[V0] = li(0x8000_0000);
    g[V0] = lw(m, g[V0], 0x300);
    g[A0] = li(0x8011_0000);
    g[T4] = li(0x8011_0000);
    g[A0] = addu(g[A0], 0x4488);
    if g[V0] == 0 {
        g[T5] = li(0x800A_6EC0);
        g[T9] = addu(g[T5], 0x48);
        g[T4] = addu(g[T4], 0x44D8);
        loop {
            g[AT] = lw(m, g[T5], 0);
            g[T5] = addu(g[T5], 0xC);
            g[T4] = addu(g[T4], 0xC);
            sw(m, g[T4], -0xC, g[AT]);
            g[AT] = lw(m, g[T5], -8);
            sw(m, g[T4], -8, g[AT]);
            g[AT] = lw(m, g[T5], -4);
            sw(m, g[T4], -4, g[AT]);
            if g[T5] == g[T9] {
                break;
            }
        }
        g[AT] = lw(m, g[T5], 0);
        g[T9] = lw(m, g[T5], 4);
        sw(m, g[T4], 0, g[AT]);
        sw(m, g[T4], 4, g[T9]);
    } else {
        g[AT] = 1;
        g[T6] = li(0x8011_0000);
        if g[V0] == g[AT] {
            g[T7] = li(0x800A_6A60);
            g[T9] = addu(g[T7], 0x48);
            g[T6] = addu(g[T6], 0x44D8);
            loop {
                g[AT] = lw(m, g[T7], 0);
                g[T7] = addu(g[T7], 0xC);
                g[T6] = addu(g[T6], 0xC);
                sw(m, g[T6], -0xC, g[AT]);
                g[AT] = lw(m, g[T7], -8);
                sw(m, g[T6], -8, g[AT]);
                g[AT] = lw(m, g[T7], -4);
                sw(m, g[T6], -4, g[AT]);
                if g[T7] == g[T9] {
                    break;
                }
            }
            g[AT] = lw(m, g[T7], 0);
            g[T9] = lw(m, g[T7], 4);
            sw(m, g[T6], 0, g[AT]);
            sw(m, g[T6], 4, g[T9]);
        } else {
            g[AT] = 2;
            g[T0] = li(0x8011_0000);
            if g[V0] == g[AT] {
                g[T1] = li(0x800A_7320);
                g[T3] = addu(g[T1], 0x48);
                g[T0] = addu(g[T0], 0x44D8);
                loop {
                    g[AT] = lw(m, g[T1], 0);
                    g[T1] = addu(g[T1], 0xC);
                    g[T0] = addu(g[T0], 0xC);
                    sw(m, g[T0], -0xC, g[AT]);
                    g[AT] = lw(m, g[T1], -8);
                    sw(m, g[T0], -8, g[AT]);
                    g[AT] = lw(m, g[T1], -4);
                    sw(m, g[T0], -4, g[AT]);
                    if g[T1] == g[T3] {
                        break;
                    }
                }
                g[AT] = lw(m, g[T1], 0);
                g[T3] = lw(m, g[T1], 4);
                sw(m, g[T0], 0, g[AT]);
                sw(m, g[T0], 4, g[T3]);
            }
        }
    }
    g[T7] = li(0x8011_44D8);
    g[T2] = addu(g[T7], 0x48);
    g[T3] = g[A0];
    loop {
        g[AT] = lw(m, g[T7], 0);
        g[T7] = addu(g[T7], 0xC);
        g[T3] = addu(g[T3], 0xC);
        sw(m, g[T3], -0xC, g[AT]);
        g[AT] = lw(m, g[T7], -8);
        sw(m, g[T3], -8, g[AT]);
        g[AT] = lw(m, g[T7], -4);
        sw(m, g[T3], -4, g[AT]);
        if g[T7] == g[T2] {
            break;
        }
    }
    g[AT] = lw(m, g[T7], 0);
    sw(m, g[T3], 0, g[AT]);
    g[T2] = lw(m, g[T7], 4);
    sw(m, g[T3], 4, g[T2]);
    call(imports::func_8008A2F0, m, ctx);
    let g = &mut ctx.gpr;
    g[A0] = 1;
    call(imports::func_8008A3B0, m, ctx);
    let g = &mut ctx.gpr;
    g[A1] = li(0x800E_0000);
    g[A2] = li(0x800D_9BB0);
    g[A1] = addu(g[A1], (-0x6430i64) as u64);
    g[A0] = 0x96;
    g[A3] = 8;
    call(imports::func_8008BDC0, m, ctx);
    let g = &mut ctx.gpr;
    g[T1] = li(0x800D_9BB0);
    g[A0] = li(0x800D_0000);
    g[A2] = li(0x8003_0000);
    g[T0] = 0xA;
    sw(m, g[SP], 0x14, g[T0]);
    g[A2] = addu(g[A2], (-0x8B0i64) as u64);
    g[A0] = addu(g[A0], 0x7A00);
    sw(m, g[SP], 0x10, g[T1]);
    g[A1] = 3;
    g[A3] = lw(m, g[SP], 0x20);
    call(imports::func_8008B810, m, ctx);
    let g = &mut ctx.gpr;
    g[T8] = li(0x800A_0000);
    g[T8] = lh(m, g[T8], 0x2830);
    g[A0] = li(0x800D_0000);
    if g[T8] != 0 {
        g[A0] = 0;
    } else {
        g[A0] = addu(g[A0], 0x7A00);
        call(imports::func_8008B960, m, ctx);
        let g = &mut ctx.gpr;
        g[A0] = 0;
    }
    let g = &mut ctx.gpr;
    g[A1] = 0;
    call(imports::func_8008BFB0, m, ctx);
    imports::runtime::pause_self(m.as_mut_ptr());
}

/// `func_8002F750(arg)`, the main thread's body: the game. Sets up its parts, in order, then goes round once a picture:
/// controllers, the music, the objects, the picture or (`func_8002F054` not 0) `func_8002F2D0` in its place, drawing. After each part of the
/// set-up and each round it looks whether the reset button was pressed (`func_8002FDBC`); then it leaves the loop, switches off what can
/// be (rumble, sound), and waits in a loop of its own for the end, which never returns either.
///
/// `[0x8009A294]` is 1 during a round if bit 1 of `[0x800D7700]` and bit 8 of `[0x800D76F0]` are set. The first round leaves out
/// `func_80085E20` and `func_80084CC4` (nothing is drawn yet that they could wait for).
///
/// Frame (`sp - 0x38`): `f20`, `f22`, `s0`..`s2`, `ra`, never restored.
///
/// # Safety
/// N64Recomp entry point: see [`crate::recomp::enter`].
pub unsafe extern "C" fn func_8002F750(rdram: *mut u8, ctx: *mut RecompContext) {
    let (mut mem, ctx) = enter(rdram, ctx);
    let m = &mut mem;
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x38i64) as u64);
    sw(m, g[SP], 0x34, g[RA]);
    sw(m, g[SP], 0x30, g[S2]);
    sw(m, g[SP], 0x2C, g[S1]);
    sw(m, g[SP], 0x28, g[S0]);
    sd(m, g[SP], 0x20, ctx.fpr[22].u64);
    sd(m, g[SP], 0x18, ctx.fpr[20].u64);
    sw(m, g[SP], 0x38, g[A0]);
    g[S2] = 0;
    call(imports::func_8002FCD8, m, ctx);
    call(imports::func_8002FDBC, m, ctx);
    let g = &mut ctx.gpr;
    if g[V0] != 0 {
        g[S2] = 1;
    }
    call(imports::func_8002E8E8, m, ctx);
    call(imports::func_80018448, m, ctx);
    call(imports::func_8002FDBC, m, ctx);
    let g = &mut ctx.gpr;
    if g[V0] != 0 {
        g[S2] = 1;
    }
    call(imports::func_800865E8, m, ctx);
    call(imports::func_8002E4B4, m, ctx);
    call(imports::func_80008610, m, ctx);
    call(imports::func_8002FDBC, m, ctx);
    let g = &mut ctx.gpr;
    g[A0] = 0;
    if g[V0] != 0 {
        g[S2] = 1;
    }
    g[A1] = li(0x800A_0000);
    g[A1] = lh(m, g[A1], 0x2836);
    call(imports::func_80031324, m, ctx);
    call(imports::func_8002FDBC, m, ctx);
    let g = &mut ctx.gpr;
    g[S1] = li(0x800A_0000);
    if g[V0] != 0 {
        g[S2] = 1;
    }
    g[S0] = 1;
    if g[S2] == 0 {
        g[S1] = addu(g[S1], (-0x5D6Ci64) as u64);
        loop {
            call(imports::func_80008548, m, ctx);
            call(imports::func_80008F28, m, ctx);
            call(imports::func_80018440, m, ctx);
            call(imports::func_8002ECA0, m, ctx);
            call(imports::func_8000C530, m, ctx);
            let g = &mut ctx.gpr;
            g[T6] = li(0x800D_0000);
            g[T6] = lw(m, g[T6], 0x7700);
            g[T8] = li(0x800D_0000);
            g[T7] = g[T6] & 2;
            if g[T7] != 0 {
                g[T8] = lw(m, g[T8], 0x76F0);
                g[T0] = 1;
                g[T9] = g[T8] & 0x100;
                if g[T9] != 0 {
                    sw(m, g[S1], 0, g[T0]);
                }
            }
            call(imports::func_80081360, m, ctx);
            call(imports::func_80008F28, m, ctx);
            call(imports::func_80009580, m, ctx);
            call(imports::func_80009820, m, ctx);
            call(imports::func_8002F024, m, ctx);
            call(imports::func_8002F054, m, ctx);
            let g = &mut ctx.gpr;
            if g[V0] != 0 {
                call(imports::func_8002F2D0, m, ctx);
            } else {
                call(imports::func_80006C00, m, ctx);
                call(imports::func_8003F388, m, ctx);
                call(imports::func_80008F28, m, ctx);
                call(imports::func_8003F474, m, ctx);
                call(imports::func_8003F560, m, ctx);
                call(imports::func_80008F28, m, ctx);
                call(imports::func_8003F64C, m, ctx);
            }
            call(imports::func_8000BC10, m, ctx);
            let g = &mut ctx.gpr;
            sw(m, g[S1], 0, 0);
            call(imports::func_80008F28, m, ctx);
            call(imports::func_80087198, m, ctx);
            let g = &mut ctx.gpr;
            if g[S0] == 0 {
                call(imports::func_80085E20, m, ctx);
                call(imports::func_80084CC4, m, ctx);
            }
            let g = &mut ctx.gpr;
            g[S0] = 0;
            call(imports::func_80085D44, m, ctx);
            call(imports::func_80008F28, m, ctx);
            call(imports::func_8002FDBC, m, ctx);
            let g = &mut ctx.gpr;
            if g[V0] != 0 {
                g[S2] = 1;
            }
            if g[S2] != 0 {
                break;
            }
        }
    }
    call(imports::func_80039D34, m, ctx);
    let g = &mut ctx.gpr;
    g[AT] = li(0x800B_0000);
    ctx.fpr[20].set_u32l(lw(m, g[AT], -0x6040) as u32);
    call(imports::func_800086F8, m, ctx);
    let g = &mut ctx.gpr;
    g[A0] = u64::MAX;
    call(imports::func_8002E82C, m, ctx);
    ctx.fpr[22].set_u32l(0);
    loop {
        let g = &mut ctx.gpr;
        g[A0] = u64::MAX;
        call(imports::func_80031640, m, ctx);
        call(imports::func_80081360, m, ctx);
        let g = &mut ctx.gpr;
        let more = ctx.fpr[22].fl() < ctx.fpr[20].fl();
        g[AT] = li(0x8012_0000);
        if !more {
            ctx.fpr[20].set_u32l(ctx.fpr[22].u32l());
        } else {
            ctx.fpr[6].u64 = ld(m, g[AT], 0xBF0);
            ctx.fpr[4].set_d(f64::from(ctx.fpr[20].fl()));
            ctx.fpr[8].set_d(ctx.fpr[4].d() - ctx.fpr[6].d());
            ctx.fpr[20].set_fl(fpu::cvt_s_d(ctx.fpr[8].d(), fpu::NEAREST));
            call(imports::func_80008F28, m, ctx);
        }
    }
}
