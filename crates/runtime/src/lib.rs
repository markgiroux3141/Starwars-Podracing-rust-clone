//! What isn't code in the game (NOTES.md, "The runtime"): the devices, the interrupts, the switch from one of the game's
//! threads to another, and time. The game and its copy of libultra run on it unchanged, keeping their threads, queues and
//! timers in RDRAM themselves.
//!
//! Each of the game's threads has a thread of the computer's, for its stack; only the one that holds the baton runs, so a run
//! goes the same way each time. It changes hands in [`hooks::dispatch`] (libultra's `__osDispatchThread`) and nowhere else, except
//! that whoever drives the machine gets it at the start of a picture ([`Machine::run`]).
//!
//! This crate defines no symbols. Whoever links it leads the ones `game` asks for ([`game::imports`]) here: [`hooks`] has them
//! all. The program does it with the ports, the tests with the oracle's C too.

mod devices;
mod pif;

pub use devices::{Devices, Listener, Mixer, Tasks, SECOND};
pub use pif::{Pad, Pif};

use std::cell::{RefCell, UnsafeCell};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::Duration;

use game::recomp::{reg::*, Fpr, RecompContext, RecompFn};
use n64mem::{Mem, Rdram, RDRAM_SIZE};

/// libultra's own words: the running thread, the list of those that can run, the interrupts allowed to anybody, the words
/// for `MI_INTR_MASK`, the events' queues, where an exception keeps the registers first.
const RUNNING: u32 = 0x800A_7BC0;
const RUN_QUEUE: u32 = 0x800A_7BB8;
const GLOBAL_MASK: u32 = 0x800A_7B50;
const IM_TABLE: u32 = 0x800A_DF90;
const EVENTS: u32 = 0x8014_9D00;
const EXCEPTION_SAVE: u32 = 0x8014_C570;

/// The thread that uses the FPU (`func_8002F750`, which is the game). On the console the first such instruction, its fourth, is an
/// exception that turns the FPU on for it; here it starts that way.
const USES_FPU: u32 = 0x8002_F750;

/// Status: interrupts on, in an exception, the FPU on.
const IE: u32 = 1;
const EXL: u32 = 2;
const CU1: u32 = 1 << 29;
/// The interrupts as Status and Cause have them: the RCP's, the timer's.
const IP_RCP: u32 = 0x400;
const IP_TIMER: u32 = 0x8000;

/// Who has the baton: the driver, or a thread of the game by its record's address (0: the start-up code, which has none).
#[derive(Clone, Copy, Debug, PartialEq)]
enum Holder {
    Driver,
    Thread(u32, u64),
}

struct Baton {
    holder: Holder,
    /// Who goes on when the driver gives it back.
    next: Holder,
    /// Why the run can't go on.
    failed: Option<String>,
}

/// A thread of the game that has begun.
#[derive(Clone, Copy)]
struct Begun {
    /// Which of the computer's threads it is.
    number: u64,
    /// The program counter its record got when it last stopped. Another one there: it was made anew (`osCreateThread`).
    pc: u32,
}

struct Inner {
    rdram: Rdram,
    devices: Devices,
    begun: HashMap<u32, Begun>,
    threads: u64,
    /// The driver gets the baton when so many pictures have started.
    stop_at: u64,
}

/// What runs the game's code: a function by its address, and whatever a thread needs around it.
#[derive(Clone)]
pub struct Code {
    pub function: fn(u32) -> Option<RecompFn>,
    pub around: Arc<dyn Fn(&mut dyn FnMut()) + Send + Sync>,
}

pub struct Machine {
    inner: UnsafeCell<Inner>,
    baton: Mutex<Baton>,
    passed: Condvar,
    code: Code,
    /// Goes on as long as something happens, to tell a thread that spins.
    alive: AtomicU64,
}

// SAFETY: `inner` is only touched by whoever holds the baton; a mutex hands that over.
unsafe impl Sync for Machine {}
// SAFETY: as above; nothing in it belongs to a thread.
unsafe impl Send for Machine {}

struct Me {
    machine: Arc<Machine>,
    holder: Holder,
    ctx: *mut RecompContext,
}

thread_local! {
    static ME: RefCell<Option<Me>> = const { RefCell::new(None) };
}

/// What the cartridge and the console are.
pub struct Setup {
    /// The ROM as the console reads it (z64).
    pub rom: Arc<[u8]>,
    pub eeprom: Vec<u8>,
}

impl Machine {
    /// A console switched on, with what its start-up leaves in RDRAM: the first megabyte of the program, and the words
    /// about the console (`0x80000300`: NTSC, the cartridge's place, a cold start, 8 MB).
    pub fn new(setup: Setup, code: Code) -> Arc<Machine> {
        let mut rdram = Rdram::new();
        rdram.as_words_mut().fill(0);
        let mut m = rdram.mem();
        m.write_bytes(0x8000_0400, &setup.rom[0x1000..0x10_1000]);
        for (a, v) in [(0x8000_0300, 1), (0x8000_0308, 0xB000_0000), (0x8000_0318, 0x0080_0000)] {
            m.write_u32(a, v);
        }
        let devices = Devices::new(setup.rom, false, Pif::new(setup.eeprom));
        let machine = Arc::new(Machine {
            inner: UnsafeCell::new(Inner { rdram, devices, begun: HashMap::new(), threads: 0, stop_at: 0 }),
            baton: Mutex::new(Baton { holder: Holder::Driver, next: Holder::Driver, failed: None }),
            passed: Condvar::new(),
            code,
            alive: AtomicU64::new(0),
        });
        let first = machine.begin(0, 0x8000_0400);
        machine.lock().next = first;
        machine
    }

    /// Runs until so many more pictures have started. The game stands still in between, and can be looked at.
    pub fn run(self: &Arc<Self>, pictures: u64) -> Result<(), String> {
        let mut b = self.lock();
        if let Some(why) = &b.failed {
            return Err(why.clone());
        }
        assert_eq!(b.holder, Holder::Driver, "somebody else runs it");
        {
            // SAFETY: the driver has the baton, and the lock keeps it.
            let inner = unsafe { &mut *self.inner.get() };
            inner.stop_at = inner.devices.pictures + pictures;
        }
        b.holder = b.next;
        self.passed.notify_all();
        let (mut seen, mut still) = (self.alive.load(Ordering::Relaxed), 0);
        while b.holder != Holder::Driver {
            let (back, late) = self.passed.wait_timeout(b, Duration::from_secs(1)).unwrap_or_else(|e| e.into_inner());
            b = back;
            if late.timed_out() {
                let now = self.alive.load(Ordering::Relaxed);
                (still, seen) = (if now == seen { still + 1 } else { 0 }, now);
                if still == 20 {
                    let why = format!("{:x?} has run for 20 seconds without asking the machine for anything", b.holder);
                    b.failed = Some(why.clone());
                    return Err(why);
                }
            }
        }
        b.failed.clone().map_or(Ok(()), Err)
    }

    /// RDRAM and the devices, while the game stands still.
    pub fn look<T>(self: &Arc<Self>, at: impl FnOnce(&mut Rdram, &mut Devices) -> T) -> T {
        let b = self.lock();
        assert_eq!(b.holder, Holder::Driver, "the game is running");
        // SAFETY: the driver has the baton, and the lock keeps it.
        let inner = unsafe { &mut *self.inner.get() };
        at(&mut inner.rdram, &mut inner.devices)
    }

    /// One number for all of RDRAM (FNV-1a over its words), to compare runs of different programs.
    pub fn sum(self: &Arc<Self>) -> u64 {
        self.look(|r, _| r.as_words().iter().fold(0xCBF2_9CE4_8422_2325, |h, &w| (h ^ u64::from(w)).wrapping_mul(0x100_0000_01B3)))
    }

    fn lock(&self) -> MutexGuard<'_, Baton> {
        self.baton.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Hands the baton to `to` and waits until it is `me`'s again.
    fn pass_to(&self, me: Holder, to: Holder) {
        let mut b = self.lock();
        if to == Holder::Driver {
            b.next = me;
        }
        b.holder = to;
        self.passed.notify_all();
        self.wait_in(b, me);
    }

    fn wait_in(&self, mut b: MutexGuard<'_, Baton>, me: Holder) {
        while b.holder != me {
            b = self.passed.wait(b).unwrap_or_else(|e| e.into_inner());
        }
    }

    /// The run is over: the driver is told why, and this thread stops for good.
    fn fail(&self, me: Holder, why: String) -> ! {
        let mut b = self.lock();
        b.failed.get_or_insert(format!("{me:x?}: {why}"));
        b.holder = Holder::Driver;
        self.passed.notify_all();
        drop(b);
        loop {
            std::thread::park();
        }
    }

    /// A thread of the computer's for the game's thread at `thread`, which will start at `pc` once it is given the baton. For who
    /// has it now.
    fn begin(self: &Arc<Self>, thread: u32, pc: u32) -> Holder {
        // SAFETY: the caller has the baton.
        let inner = unsafe { &mut *self.inner.get() };
        inner.threads += 1;
        inner.begun.insert(thread, Begun { number: inner.threads, pc });
        let me = Holder::Thread(thread, inner.threads);
        let machine = Arc::clone(self);
        let body = move || {
            machine.wait_in(machine.lock(), me);
            // SAFETY: this thread has the baton now.
            let rdram = unsafe { (*machine.inner.get()).rdram.as_mut_ptr() };
            let mut ctx = Box::<RecompContext>::default();
            ctx.fix_f_odd();
            ctx.status_reg = CU1;
            if thread != 0 {
                // SAFETY: RDRAM is ours as long as we have the baton.
                load(&unsafe { Mem::from_raw(rdram, RDRAM_SIZE) }, thread, &mut ctx);
            }
            let ctx: *mut RecompContext = &mut *ctx;
            ME.set(Some(Me { machine: Arc::clone(&machine), holder: me, ctx }));
            let Some(f) = (machine.code.function)(pc) else { machine.fail(me, format!("the thread starts at {pc:#x}, where there is no function")) };
            // SAFETY: RDRAM is whole, the context this thread's own; both outlive the call.
            (machine.code.around)(&mut || unsafe { f(rdram, ctx) });
            machine.fail(me, format!("the thread's function {pc:#x} returned"));
        };
        std::thread::Builder::new().name(format!("game {thread:x}")).stack_size(16 << 20).spawn(body).expect("a thread for the game's");
        me
    }
}

/// Where a thread's record keeps each register.
const SAVED: [(usize, u32); 29] = [
    (AT, 0x20),
    (V0, 0x28),
    (V1, 0x30),
    (A0, 0x38),
    (A1, 0x40),
    (A2, 0x48),
    (A3, 0x50),
    (T0, 0x58),
    (T1, 0x60),
    (T2, 0x68),
    (T3, 0x70),
    (T4, 0x78),
    (T5, 0x80),
    (T6, 0x88),
    (T7, 0x90),
    (S0, 0x98),
    (S1, 0xA0),
    (S2, 0xA8),
    (S3, 0xB0),
    (S4, 0xB8),
    (S5, 0xC0),
    (S6, 0xC8),
    (S7, 0xD0),
    (T8, 0xD8),
    (T9, 0xE0),
    (GP, 0xE8),
    (SP, 0xF0),
    (FP, 0xF8),
    (RA, 0x100),
];

/// The end of `__osDispatchThread`: the registers are those of the record at `t`.
fn load(m: &Mem, t: u32, ctx: &mut RecompContext) {
    for (r, off) in SAVED {
        ctx.gpr[r] = m.read_u64(t + off);
    }
    // (On the console these hold what the end of that function worked with.)
    (ctx.gpr[K0], ctx.gpr[K1]) = (0, 0);
    (ctx.lo, ctx.hi) = (m.read_u64(t + 0x108), m.read_u64(t + 0x110));
    if m.read_u32(t + 0x18) != 0 {
        for k in 0..16 {
            ctx.fpr[2 * k] = Fpr { u64: m.read_u64(t + 0x130 + 8 * k as u32) };
        }
    }
    let sr = m.read_u32(t + 0x118);
    ctx.status_reg = (sr & !0xFF00 | sr & 0xFF00 & m.read_u32(GLOBAL_MASK)) & !EXL;
}

/// What the game's imports lead to. Each is called on one of the game's threads, by code that runs.
pub mod hooks {
    use super::*;

    /// The thread that calls: its machine, its name for the baton, its context.
    fn me() -> (Arc<Machine>, Holder, *mut RecompContext) {
        ME.with_borrow(|me| {
            let me = me.as_ref().expect("called by a thread of the game");
            (Arc::clone(&me.machine), me.holder, me.ctx)
        })
    }

    /// RDRAM and the machine's inside. For a moment only: never kept over [`dispatch`].
    fn with<T>(machine: &Machine, run: impl FnOnce(&mut Mem, &mut Inner) -> T) -> T {
        // SAFETY: the calling thread runs, so it has the baton, and nothing it calls here gives it away.
        let inner = unsafe { &mut *machine.inner.get() };
        // SAFETY: the same for RDRAM, which `Inner` only owns.
        let mut m = unsafe { Mem::from_raw(inner.rdram.as_mut_ptr(), RDRAM_SIZE) };
        machine.alive.fetch_add(1, Ordering::Relaxed);
        match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(&mut m, inner))) {
            Ok(x) => x,
            Err(e) => {
                let why = e.downcast_ref::<String>().cloned().or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default();
                machine.fail(me().1, why)
            }
        }
    }

    /// The game can't go on: said to the driver.
    pub fn fail(why: String) -> ! {
        let (machine, holder, _) = me();
        machine.fail(holder, why)
    }

    pub fn io_read(a: u32) -> u32 {
        with(&me().0, |m, i| i.devices.read(m, a))
    }

    pub fn io_write(a: u32, v: u32) {
        with(&me().0, |m, i| i.devices.write(m, a, v));
    }

    /// CP0 Status was written (`status_reg` has it): what waits for that may interrupt now.
    ///
    /// # Safety
    /// `ctx` is the running function's.
    pub unsafe fn status_written(ctx: *mut RecompContext) {
        let machine = me().0;
        with(&machine, |m, i| i.devices.pass(m, devices::STEP));
        interrupts(&machine, ctx);
    }

    /// `osGetCount` (`func_8008C550`).
    ///
    /// # Safety
    /// N64Recomp entry point.
    pub unsafe extern "C" fn count(_rdram: *mut u8, ctx: *mut RecompContext) {
        let machine = me().0;
        (*ctx).gpr[V0] = with(&machine, |m, i| {
            i.devices.pass(m, devices::STEP);
            i.devices.count() as i32 as i64 as u64
        });
        interrupts(&machine, ctx);
    }

    /// `__osSetCompare` (`func_80097980`).
    ///
    /// # Safety
    /// N64Recomp entry point.
    pub unsafe extern "C" fn set_compare(_rdram: *mut u8, ctx: *mut RecompContext) {
        let v = (*ctx).gpr[A0] as u32;
        with(&me().0, |_, i| i.devices.set_compare(v));
    }

    /// `b .`: the idle thread waits for the next interrupt, for ever. Any other thread that does this has given up (the
    /// original's way to stop after an error).
    pub fn pause() -> ! {
        let (machine, holder, ctx) = me();
        let priority = with(&machine, |m, _| {
            let t = m.read_u32(RUNNING);
            m.read_i32(t + 4)
        });
        if priority != 0 {
            machine.fail(holder, format!("the thread, of priority {priority}, stops in a branch to itself"));
        }
        loop {
            with(&machine, |m, i| i.devices.jump(m));
            // SAFETY: the context the thread was given, whose function is the one that waits here.
            unsafe { interrupts(&machine, ctx) };
        }
    }

    /// The interrupts that are on and allowed, one exception each; and the driver's turn, if it is that.
    unsafe fn interrupts(machine: &Arc<Machine>, ctx: *mut RecompContext) {
        loop {
            let status = (*ctx).status_reg;
            if status & (IE | EXL) != IE {
                return;
            }
            if with(machine, |_, i| i.devices.pictures >= i.stop_at) {
                machine.pass_to(me().1, Holder::Driver);
            }
            let pending = with(machine, |_, i| u32::from(i.devices.timer) * IP_TIMER | u32::from(i.devices.interrupts & i.devices.mask != 0) * IP_RCP);
            if pending & status & 0xFF00 == 0 {
                return;
            }
            exception(machine, ctx, pending);
        }
    }

    /// `__osException` (`func_8008CB10`), for interrupts: from its instructions, as N64Recomp can't translate it. The registers go to
    /// the running thread's record, each interrupt is seen to and its event's message sent, and the first of those that can
    /// run now does: the same thread, if none has a higher priority.
    unsafe fn exception(machine: &Arc<Machine>, ctx: *mut RecompContext, cause: u32) {
        with(machine, |m, i| {
            let c = &*ctx;
            let status = c.status_reg;
            for (r, off) in [(AT, 0x20), (T0, 0x58), (T1, 0x60), (T2, 0x68)] {
                m.write_u64(EXCEPTION_SAVE + off, c.gpr[r]);
            }
            m.write_u32(EXCEPTION_SAVE + 0x118, status);
            m.write_u32(EXCEPTION_SAVE + 0x18, 0);
            let t = m.read_u32(RUNNING);
            for (r, off) in SAVED {
                m.write_u64(t + off, c.gpr[r]);
            }
            m.write_u64(t + 0x108, c.lo);
            m.write_u64(t + 0x110, c.hi);
            let global = m.read_u32(GLOBAL_MASK);
            // (What the global mask keeps from everybody is shown as allowed.)
            let allowed = status & 0xFF00;
            m.write_u32(t + 0x118, if allowed != 0 { status | !global & 0xFF00 } else { status });
            let mask = i.devices.mask;
            m.write_u32(t + 0x128, if mask != 0 { mask | !(global >> 16) & 0x3F & m.read_u32(t + 0x128) } else { 0 });
            // (Where it was isn't known here: an address in __osRestoreInt, where most are.)
            m.write_u32(t + 0x11C, 0x8008_CAB0);
            if m.read_u32(t + 0x18) != 0 {
                // (FCR31: its rounding, as `func_8008D12C` saves it here.)
                m.write_u32(t + 0x12C, 0);
                for k in 0..16 {
                    m.write_u64(t + 0x130 + 8 * k as u32, c.fpr[2 * k].u64);
                }
            }
            m.write_u32(t + 0x120, cause);
            m.write_u16(t + 0x10, 2);

            let seen = cause & allowed & global;
            if seen & IP_TIMER != 0 {
                i.devices.timer_seen();
                send(m, 3);
            }
            if seen & IP_RCP != 0 {
                let d = &mut i.devices;
                let on = d.interrupts & global >> 16;
                if on & devices::SP != 0 {
                    // (Bits 8 and 9: it gave way, it is done. Without them another event.)
                    let done = d.read(m, 0xA404_0010) & 0x300 != 0;
                    d.write(m, 0xA404_0010, 0x8008);
                    send(m, if done { 4 } else { 11 });
                }
                for (bit, register, word, event) in [(devices::VI, 0xA440_0010, 0, 7), (devices::AI, 0xA450_000C, 1, 6), (devices::SI, 0xA480_0018, 0, 5), (devices::PI, 0xA460_0010, 2, 8), (devices::DP, 0xA430_0000, 0x800, 9)] {
                    if on & bit != 0 {
                        i.devices.write(m, register, word);
                        send(m, event);
                    }
                }
            }
            let first = m.read_u32(RUN_QUEUE);
            if m.read_i32(t + 4) < m.read_i32(first + 4) {
                enqueue(m, RUN_QUEUE, t);
            } else {
                m.write_u32(t, first);
                m.write_u32(RUN_QUEUE, t);
            }
        });
        dispatch(std::ptr::null_mut(), ctx);
    }

    /// `func_8008D044`: the event's message goes to its queue, if there is one and it has room; a thread that waits there can run.
    fn send(m: &mut Mem, event: u32) {
        let [queue, message] = [0, 4].map(|off| m.read_u32(EVENTS + 8 * event + off));
        if queue == 0 {
            return;
        }
        let [held, first, of, at] = [8, 0xC, 0x10, 0x14].map(|off| m.read_u32(queue + off));
        if (held as i32) >= of as i32 {
            return;
        }
        m.write_u32(at + 4 * ((first + held) % of), message);
        m.write_u32(queue + 8, held + 1);
        let t = m.read_u32(queue);
        let next = m.read_u32(t);
        if next != 0 {
            m.write_u32(queue, next);
            enqueue(m, RUN_QUEUE, t);
        }
    }

    /// `func_8008D22C`: into a list of threads, behind those of its priority.
    fn enqueue(m: &mut Mem, list: u32, t: u32) {
        let priority = m.read_i32(t + 4);
        let (mut before, mut at) = (list, m.read_u32(list));
        while m.read_i32(at + 4) >= priority {
            (before, at) = (at, m.read_u32(at));
        }
        m.write_u32(t, m.read_u32(before));
        m.write_u32(before, t);
        m.write_u32(t + 8, list);
    }

    /// `__osDispatchThread` (`func_8008D284`): the first of the threads that can run goes on. For the one that calls this it
    /// returns when it is its turn again, its registers those of its record.
    ///
    /// # Safety
    /// N64Recomp entry point.
    pub unsafe extern "C" fn dispatch(_rdram: *mut u8, ctx: *mut RecompContext) {
        let (machine, holder, _) = me();
        let Holder::Thread(own, _) = holder else { unreachable!("the driver runs no code of the game") };
        let (t, pc, known) = with(&machine, |m, i| {
            if own != 0 {
                let pc = m.read_u32(own + 0x11C);
                i.begun.get_mut(&own).expect("it runs").pc = pc;
            }
            let t = m.read_u32(RUN_QUEUE);
            let next = m.read_u32(t);
            m.write_u32(RUN_QUEUE, next);
            m.write_u32(RUNNING, t);
            m.write_u16(t + 0x10, 4);
            let word = m.read_u16(IM_TABLE + 2 * (m.read_u32(t + 0x128) & m.read_u32(GLOBAL_MASK) >> 16));
            i.devices.write(m, 0xA430_000C, u32::from(word));
            let pc = m.read_u32(t + 0x11C);
            let known = i.begun.get(&t).filter(|b| b.pc == pc).map(|b| Holder::Thread(t, b.number));
            if known.is_none() && pc == USES_FPU {
                m.write_u32(t + 0x18, 1);
                let status = m.read_u32(t + 0x118);
                m.write_u32(t + 0x118, status | CU1);
            }
            (t, pc, known)
        });
        let next = known.unwrap_or_else(|| machine.begin(t, pc));
        if next != holder {
            machine.pass_to(holder, next);
        }
        with(&machine, |m, _| load(m, own, &mut *ctx));
    }
}
