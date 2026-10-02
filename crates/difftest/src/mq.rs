//! Contract doubles for libultra's message queues (NOTES.md, "The OS
//! boundary and message-queue doubles", plan item 4, and "Message-queue
//! doubles"): `osRecvMesg` (`func_80087E80`), `osSendMesg`
//! (`func_8008C930`) and `osJamMesg` (`func_8008C7B0`) for a single-threaded
//! test world.
//!
//! Each double is its function's generated C, step by step: the frame
//! (`ra`, `s0`/`s1` (and `s2` for `osSendMesg`), the three arguments in
//! their slots), `__osDisableInt` / `__osRestoreInt` through their C (the
//! oracle's, so CP0 Status goes through the runtime hooks), every load and
//! store of the queue in the C's order, the registers the C leaves (`hi` and
//! `lo` are the C's locals), and IDO's divide checks (`do_break`). The C
//! calls two functions a single-threaded world can't run, and the doubles
//! refuse (abort the test) exactly where the C would call them:
//! - `__osEnqueueAndYield` (`func_8008D12C`): a receive from an empty
//!   queue with a blocking flag (`flag != 0`), or a send or jam to a full
//!   queue with `flag == 1` (`OS_MESG_BLOCK`). The C first marks the
//!   running thread waiting (`[[0x800A7BC0] + 0x10] = 8`, a halfword); the
//!   refusal comes before that store.
//! - `osStartThread` (`func_8008B960`) after `__osPopThread`: when a thread
//!   waits on the other side (`[[mq + 4]]` after a receive, `[[mq]]` after a
//!   send or jam, nonzero: not `__osThreadTail`).
//!
//! The non-refused paths of the doubles are checked against the generated
//! C (`oracle::probes`) in `tests/mq_doubles.rs`; the refusals in a child
//! process there.

use game::recomp::{addu, call, div, li, lw, reg::*, sll, slt, sw, RecompContext, RecompFn};
use n64mem::Mem;
use oracle::doubles::{self, Installed};

fn c(name: &str) -> RecompFn {
    oracle::recomp::by_name(name).unwrap_or_else(|| panic!("{name} is not compiled into the oracle"))
}

fn refuse(what: &str) -> ! {
    eprintln!("message-queue double: {what} (another thread would have to run: refused)");
    std::process::abort();
}

/// IDO's divide checks after `div rs, rt` (`break 7` for a zero divisor is
/// never reached: the C's `div` faults first; `break 6` for `INT_MIN / -1`).
fn divide_checks(divisor: u64, dividend: u64, b7: u32, b6: u32) {
    if divisor == 0 {
        // SAFETY: the oracle's runtime hook.
        unsafe { oracle::runtime::do_break(b7) };
    }
    if divisor == u64::MAX && dividend == li(0x8000_0000) {
        // SAFETY: as above.
        unsafe { oracle::runtime::do_break(b6) };
    }
}

/// `osRecvMesg(mq, msg, flag)`: with a message, `*msg = mq->msg[first]` if
/// `msg` is nonzero, `first = (first + 1) % msgCount`, `validCount -= 1`,
/// returns 0; empty with `flag == 0` returns -1 (`__osRestoreInt` first).
/// Leaves what the C leaves: `t0`..`t9`, `at`, `s0` = the old IE (restored
/// from the frame), `a0` = the old IE, `v0` and `__osRestoreInt`'s
/// registers.
fn recv(m: &mut Mem, ctx: &mut RecompContext) {
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x28i64) as u64);
    sw(m, g[SP], 0x1C, g[RA]);
    sw(m, g[SP], 0x28, g[A0]);
    sw(m, g[SP], 0x2C, g[A1]);
    sw(m, g[SP], 0x30, g[A2]);
    sw(m, g[SP], 0x18, g[S1]);
    sw(m, g[SP], 0x14, g[S0]);
    call(c("func_8008CA80"), m, ctx);
    let g = &mut ctx.gpr;
    'out: {
        g[T6] = lw(m, g[SP], 0x28);
        g[S0] = g[V0];
        g[T7] = lw(m, g[T6], 8);
        if g[T7] == 0 {
            g[T8] = lw(m, g[SP], 0x30);
            if g[T8] == 0 {
                g[A0] = g[S0];
                call(c("func_8008CAA0"), m, ctx);
                ctx.gpr[V0] = u64::MAX;
                break 'out;
            }
            refuse("osRecvMesg on an empty queue with OS_MESG_BLOCK");
        }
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
        divide_checks(g[T4], g[T2], 0x8008_7F48, 0x8008_7F60);
        g[AT] = li(0x8000_0000);
        g[T7] = lw(m, g[T5], 8);
        g[T8] = addu(g[T7], u64::MAX);
        sw(m, g[T5], 8, g[T8]);
        g[T9] = lw(m, g[SP], 0x28);
        g[T3] = lw(m, g[T9], 4);
        g[T1] = lw(m, g[T3], 0);
        if g[T1] != 0 {
            refuse("osRecvMesg with a thread waiting to send (osStartThread)");
        }
        g[A0] = g[S0];
        call(c("func_8008CAA0"), m, ctx);
        ctx.gpr[V0] = 0;
    }
    let g = &mut ctx.gpr;
    g[RA] = lw(m, g[SP], 0x1C);
    g[S0] = lw(m, g[SP], 0x14);
    g[S1] = lw(m, g[SP], 0x18);
    g[SP] = addu(g[SP], 0x28);
}

/// `osSendMesg(mq, msg, flag)`: with room (`validCount < msgCount`,
/// signed), `mq->msg[(first + validCount) % msgCount] = msg`, `validCount +=
/// 1`, returns 0; full with `flag != 1` returns -1. Leaves `s1` = the
/// index (restored from the frame), `t0`..`t9`, `at`, `a0`, `v0` and
/// `__osRestoreInt`'s registers.
fn send(m: &mut Mem, ctx: &mut RecompContext) {
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x38i64) as u64);
    sw(m, g[SP], 0x24, g[RA]);
    sw(m, g[SP], 0x38, g[A0]);
    sw(m, g[SP], 0x3C, g[A1]);
    sw(m, g[SP], 0x40, g[A2]);
    sw(m, g[SP], 0x20, g[S2]);
    sw(m, g[SP], 0x1C, g[S1]);
    sw(m, g[SP], 0x18, g[S0]);
    call(c("func_8008CA80"), m, ctx);
    let g = &mut ctx.gpr;
    'out: {
        g[T6] = lw(m, g[SP], 0x38);
        g[S0] = g[V0];
        g[T7] = lw(m, g[T6], 8);
        g[T8] = lw(m, g[T6], 0x10);
        g[AT] = slt(g[T7], g[T8]);
        if g[AT] == 0 {
            g[T9] = lw(m, g[SP], 0x40);
            g[AT] = 1;
            if g[T9] != g[AT] {
                g[A0] = g[S0];
                call(c("func_8008CAA0"), m, ctx);
                ctx.gpr[V0] = u64::MAX;
                break 'out;
            }
            refuse("osSendMesg to a full queue with OS_MESG_BLOCK");
        }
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
        divide_checks(g[T9], g[T8], 0x8008_CA08, 0x8008_CA20);
        g[AT] = li(0x8000_0000);
        g[T6] = lw(m, g[T4], 8);
        g[T7] = addu(g[T6], 1);
        sw(m, g[T4], 8, g[T7]);
        g[T8] = lw(m, g[SP], 0x38);
        g[T9] = lw(m, g[T8], 0);
        g[T5] = lw(m, g[T9], 0);
        if g[T5] != 0 {
            refuse("osSendMesg with a thread waiting to receive (osStartThread)");
        }
        g[A0] = g[S0];
        call(c("func_8008CAA0"), m, ctx);
        ctx.gpr[V0] = 0;
    }
    let g = &mut ctx.gpr;
    g[RA] = lw(m, g[SP], 0x24);
    g[S0] = lw(m, g[SP], 0x18);
    g[S1] = lw(m, g[SP], 0x1C);
    g[S2] = lw(m, g[SP], 0x20);
    g[SP] = addu(g[SP], 0x38);
}

/// `osJamMesg(mq, msg, flag)`: as [`send`], but `first = (first + msgCount -
/// 1) % msgCount` and the message goes at the new `first`.
fn jam(m: &mut Mem, ctx: &mut RecompContext) {
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x28i64) as u64);
    sw(m, g[SP], 0x1C, g[RA]);
    sw(m, g[SP], 0x28, g[A0]);
    sw(m, g[SP], 0x2C, g[A1]);
    sw(m, g[SP], 0x30, g[A2]);
    sw(m, g[SP], 0x18, g[S1]);
    sw(m, g[SP], 0x14, g[S0]);
    call(c("func_8008CA80"), m, ctx);
    let g = &mut ctx.gpr;
    'out: {
        g[T6] = lw(m, g[SP], 0x28);
        g[S0] = g[V0];
        g[T7] = lw(m, g[T6], 8);
        g[T8] = lw(m, g[T6], 0x10);
        g[AT] = slt(g[T7], g[T8]);
        if g[AT] == 0 {
            g[T9] = lw(m, g[SP], 0x30);
            g[AT] = 1;
            if g[T9] != g[AT] {
                g[A0] = g[S0];
                call(c("func_8008CAA0"), m, ctx);
                ctx.gpr[V0] = u64::MAX;
                break 'out;
            }
            refuse("osJamMesg to a full queue with OS_MESG_BLOCK");
        }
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
        divide_checks(g[T7], g[T9], 0x8008_C878, 0x8008_C890);
        g[AT] = li(0x8000_0000);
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
            refuse("osJamMesg with a thread waiting to receive (osStartThread)");
        }
        g[A0] = g[S0];
        call(c("func_8008CAA0"), m, ctx);
        ctx.gpr[V0] = 0;
    }
    let g = &mut ctx.gpr;
    g[RA] = lw(m, g[SP], 0x1C);
    g[S0] = lw(m, g[SP], 0x14);
    g[S1] = lw(m, g[SP], 0x18);
    g[SP] = addu(g[SP], 0x28);
}

/// Installs the three doubles (osRecvMesg, osSendMesg, osJamMesg) for the
/// current thread; they stay installed while the handles live.
pub fn install() -> [Installed; 3] {
    [
        doubles::install("func_80087E80", |m: &mut Mem, ctx: &mut RecompContext| recv(m, ctx)),
        doubles::install("func_8008C930", |m: &mut Mem, ctx: &mut RecompContext| send(m, ctx)),
        doubles::install("func_8008C7B0", |m: &mut Mem, ctx: &mut RecompContext| jam(m, ctx)),
    ]
}
