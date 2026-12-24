//! Contract doubles for libultra's message queues (NOTES.md, "The OS
//! boundary and message-queue doubles", plan item 4, and "Message-queue
//! doubles"): `osRecvMesg` (`func_80087E80`), `osSendMesg`
//! (`func_8008C930`) and `osJamMesg` (`func_8008C7B0`) for a single-threaded
//! test world.
//!
//! Each double is the port in [`game::os`]. That calls two functions a single-threaded
//! world can't run, and the doubles refuse (abort the test) beforehand where it would:
//! - `__osEnqueueAndYield` (`func_8008D12C`): a receive from an empty
//!   queue with a blocking flag (`flag != 0`), or a send or jam to a full
//!   queue with `flag == 1` (`OS_MESG_BLOCK`). The C first marks the
//!   running thread waiting (`[[0x800A7BC0] + 0x10] = 8`, a halfword).
//! - `osStartThread` (`func_8008B960`) after `__osPopThread`: when a thread
//!   waits on the other side (`[[mq + 4]]` after a receive, `[[mq]]` after a
//!   send or jam, nonzero: not `__osThreadTail`).
//!
//! The ports are checked against the generated C (`oracle::probes`), the waiting and
//! waking paths included, in `tests/mq_doubles.rs`; the refusals in a child process there.

use game::recomp::{call, reg::*, RecompContext};
use n64mem::Mem;
use oracle::doubles::{self, Installed};

fn refuse(what: &str) -> ! {
    eprintln!("message-queue double, in {}: {what} (another thread would have to run: refused)\n{}", std::thread::current().name().unwrap_or("?"), std::backtrace::Backtrace::force_capture());
    std::process::abort();
}

/// Whether a thread waits in the list at `list` (its end is a record whose first word is 0).
fn waits(m: &Mem, list: u32) -> bool {
    m.read_u32(m.read_u32(list)) != 0
}

/// [`func_80087E80`](game::os::func_80087E80), where nobody has to wait or wake.
fn recv(m: &mut Mem, ctx: &mut RecompContext) {
    let (q, blocks) = (ctx.gpr[A0] as u32, ctx.gpr[A2] as u32 != 0);
    if m.read_u32(q + 8) == 0 {
        if blocks {
            refuse("osRecvMesg on an empty queue with OS_MESG_BLOCK");
        }
    } else if waits(m, q + 4) {
        refuse("osRecvMesg with a thread waiting to send (osStartThread)");
    }
    call(crate::hw::port("func_80087E80"), m, ctx);
}

/// Why [`send`] and [`jam`] would need another thread.
fn check_room(m: &Mem, ctx: &RecompContext, name: &str) {
    let (q, blocks) = (ctx.gpr[A0] as u32, ctx.gpr[A2] as u32 == 1);
    if m.read_u32(q + 8) as i32 >= m.read_u32(q + 0x10) as i32 {
        if blocks {
            refuse(&format!("{name} to a full queue with OS_MESG_BLOCK"));
        }
    } else if waits(m, q) {
        refuse(&format!("{name} with a thread waiting to receive (osStartThread)"));
    }
}

/// [`func_8008C930`](game::os::func_8008C930), where nobody has to wait or wake.
fn send(m: &mut Mem, ctx: &mut RecompContext) {
    check_room(m, ctx, "osSendMesg");
    call(crate::hw::port("func_8008C930"), m, ctx);
}

/// [`func_8008C7B0`](game::os::func_8008C7B0), the same.
fn jam(m: &mut Mem, ctx: &mut RecompContext) {
    check_room(m, ctx, "osJamMesg");
    call(crate::hw::port("func_8008C7B0"), m, ctx);
}

/// [`install`], with `message` brought to the queue at `queue` each time the caller would wait there (a blocking receive on it
/// while it is empty): what an interrupt or another thread does meanwhile, for a caller that makes that queue
/// itself. The registers and the frame are as if the message had been there already.
pub fn install_waking(queue: u32, message: u32) -> [Installed; 3] {
    let [_, send, jam] = install();
    let recv = doubles::install("func_80087E80", move |m: &mut Mem, ctx: &mut RecompContext| {
        let (q, waits) = (ctx.gpr[A0] as u32, ctx.gpr[A2] != 0);
        if q == queue && waits && m.read_u32(q + 8) == 0 {
            crate::hw::put_message(m, queue, message);
        }
        recv(m, ctx)
    });
    [recv, send, jam]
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

/// Whether there is the cartridge's bus's thread, its queue ([`func_8008C900`](game::libultra::func_8008C900)).
pub const BUS_THERE: u32 = 0x800A_7B80;
pub const BUS_QUEUE: u32 = 0x800A_7B88;

/// As [`install`], with the thread of the cartridge's bus: what `osPiStartDma` put on its queue
/// (`[BUS_QUEUE]`) is done with the bytes of `rom` (beyond its end: 0), all of it at once, the first first,
/// and each message goes to the queue it names if there is room. When: before a receive that would
/// wait, and before every `late + 1`th that wouldn't. No register changes, as when another
/// thread runs in between.
pub fn install_with_bus(rom: &'static [u8], late: usize) -> Vec<Installed> {
    let receive = move |m: &mut Mem, ctx: &mut RecompContext| {
        if ctx.gpr[A2] != 0 || doubles::calls_in_run("func_80087E80") % (late + 1) == 0 {
            bus(m, rom);
        }
        recv(m, ctx);
    };
    vec![
        doubles::install("func_80087E80", receive),
        doubles::install("func_8008C930", |m: &mut Mem, ctx: &mut RecompContext| send(m, ctx)),
        doubles::install("func_8008C7B0", |m: &mut Mem, ctx: &mut RecompContext| jam(m, ctx)),
    ]
}

fn bus(m: &mut Mem, rom: &[u8]) {
    if m.read_u32(BUS_THERE) == 0 {
        return;
    }
    let queue = m.read_u32(BUS_QUEUE);
    let [held, first, of, buffer] = [8, 0xC, 0x10, 0x14].map(|off| m.read_u32(queue + off));
    for k in 0..held {
        let message = m.read_u32(buffer + 4 * ((first + k) % of));
        let [answer, to, from, bytes] = [4, 8, 0xC, 0x10].map(|off| m.read_u32(message + off));
        assert_eq!(m.read_u16(message), 0xB, "only transfers from the cartridge are modelled");
        for i in 0..bytes {
            m.write_u8(to + i, rom.get((from + i) as usize).copied().unwrap_or(0));
        }
        let [held, first, of, buffer] = [8, 0xC, 0x10, 0x14].map(|off| m.read_u32(answer + off));
        if held < of {
            m.write_u32(buffer + 4 * ((first + held) % of), message);
            m.write_u32(answer + 8, held + 1);
        }
    }
    if held != 0 {
        m.write_u32(queue + 8, 0);
        m.write_u32(queue + 0xC, (first + held) % of);
    }
}
