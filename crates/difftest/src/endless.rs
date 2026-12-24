//! Differential tests of functions that don't return (threads' bodies, the main loop).
//!
//! [`compare_endless`] runs the C and the port each on a thread of its own, with every call they make answered by the
//! test ([`Behave`]: what it leaves in the registers and in RDRAM), the same for both. After so many calls the thread
//! stops for good inside the call (it is parked, never to go on), and the two are compared: every register at every call, all
//! of RDRAM at the end, and the device registers written. A run that returns before that is compared as it is then.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::mpsc;
use std::sync::{Mutex, MutexGuard, OnceLock};

use game::recomp::{reg::*, RecompContext, RecompFn};
use n64mem::{Mem, RDRAM_SIZE};
use oracle::machine::{self, Machine};
use oracle::{doubles, entries};

use crate::{Rng, State};

/// What a call does: the registers it was given (since then those a callee may change have been), its name, and what it may change. The random numbers are the same in both runs.
pub type Behave = fn(&mut Rng, &[u64; 32], &str, &mut Mem, &mut RecompContext);

/// A call, with what the registers held.
#[derive(Clone, PartialEq)]
pub struct Seen {
    pub name: String,
    pub gpr: [u64; 32],
    fpr: [u64; 32],
    status: u32,
}

impl std::fmt::Debug for Seen {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}(", self.name)?;
        for r in 1..32 {
            write!(f, "{} {:#x}, ", crate::GPR_NAMES[r], self.gpr[r])?;
        }
        write!(f, "f20 {:#x}, f22 {:#x})", self.fpr[20], self.fpr[22])
    }
}

/// How a run went.
pub struct Run {
    pub calls: Vec<Seen>,
    pub after: State,
    pub writes: Vec<(u32, u32)>,
    pub returned: bool,
}

struct Told {
    calls: Vec<Seen>,
    writes: Vec<(u32, u32)>,
    returned: bool,
}

struct Script {
    behave: Behave,
    rng: Rng,
    limit: usize,
    calls: Vec<Seen>,
    writes: Vec<(u32, u32)>,
    tell: mpsc::Sender<Told>,
}

impl Script {
    fn told(&mut self, returned: bool) -> Told {
        Told { calls: std::mem::take(&mut self.calls), writes: std::mem::take(&mut self.writes), returned }
    }
}

fn called(script: &RefCell<Script>, name: &str, m: &mut Mem, ctx: &mut RecompContext) {
    let mut s = script.borrow_mut();
    let n = s.calls.len();
    s.calls.push(Seen { name: name.to_string(), gpr: ctx.gpr, fpr: ctx.fpr.map(|f| f.u64), status: ctx.status_reg });
    if n + 1 >= s.limit {
        let told = s.told(false);
        s.tell.send(told).unwrap();
        loop {
            std::thread::park();
        }
    }
    let s = &mut *s;
    let was = ctx.gpr;
    // What the ABI lets a callee change is changed.
    for r in [AT, V0, V1, A0, A1, A2, A3, T0, T1, T2, T3, T4, T5, T6, T7, T8, T9] {
        ctx.gpr[r] = s.rng.next_u32() as i32 as i64 as u64;
    }
    for f in &mut ctx.fpr[..20] {
        f.u64 = s.rng.next_u64();
    }
    (s.behave)(&mut s.rng, &was, name, m, ctx);
}

/// The writes of the device registers are kept; nothing reads any.
struct Registers(Rc<RefCell<Script>>);

impl Machine for Registers {
    fn read(&self, a: u32) -> u32 {
        panic!("{a:#x} read");
    }
    fn write(&self, _m: &mut Mem, a: u32, v: u32) {
        self.0.borrow_mut().writes.push((a, v));
    }
    fn pause(&self, _rdram: *mut u8) {}
}

struct Raw(*mut u8, *mut RecompContext);
// SAFETY: handed to one thread, whose starter waits until that thread is done with them.
unsafe impl Send for Raw {}

/// RDRAM and the device registers up to the SI's, for C that uses some.
const BIG: usize = 0x2480_001C;

/// What a register the C may write holds before.
const UNTOUCHED: u32 = 0x5EED_1E55;

fn big() -> MutexGuard<'static, Vec<u8>> {
    static B: OnceLock<Mutex<Vec<u8>>> = OnceLock::new();
    B.get_or_init(|| Mutex::new(vec![0; BIG])).lock().unwrap_or_else(|e| e.into_inner())
}

/// Runs C that returns on memory that has the device registers `registers`, `words` in them, and gives those after.
pub fn on_registers(f: RecompFn, s: &mut State, registers: &[u32], words: &[u32]) -> Vec<u32> {
    let mut b = big();
    let at = |a: u32| (a - 0x8000_0000) as usize;
    // SAFETY: both have RDRAM's size at least.
    unsafe { std::ptr::copy_nonoverlapping(s.rdram.as_words().as_ptr().cast::<u8>(), b.as_mut_ptr(), RDRAM_SIZE) };
    for (&a, w) in registers.iter().zip(words) {
        b[at(a)..][..4].copy_from_slice(&w.to_ne_bytes());
    }
    s.ctx.fix_f_odd();
    // SAFETY: the memory has RDRAM and the registers; the context is ours.
    unsafe { f(b.as_mut_ptr(), &mut *s.ctx) };
    // SAFETY: as above.
    unsafe { std::ptr::copy_nonoverlapping(b.as_ptr(), s.rdram.as_mut_ptr(), RDRAM_SIZE) };
    registers.iter().map(|&a| u32::from_ne_bytes(b[at(a)..][..4].try_into().unwrap())).collect()
}

/// Runs `f` on `s` for `limit` calls at most; `names`: the functions without C it calls (each has to be in doubles.txt).
/// `registers`: it is C that writes these, so it gets memory that has them.
pub fn run(f: RecompFn, s: &State, seed: u64, limit: usize, names: &'static [&'static str], behave: Behave, registers: &[u32]) -> Run {
    let mut after = s.clone();
    after.ctx.fix_f_odd();
    let mut memory = (!registers.is_empty()).then(big);
    let raw = Raw(
        match &mut memory {
            Some(b) => {
                // SAFETY: both have RDRAM's size at least.
                unsafe { std::ptr::copy_nonoverlapping(after.rdram.as_words().as_ptr().cast::<u8>(), b.as_mut_ptr(), RDRAM_SIZE) };
                for a in registers {
                    b[(a - 0x8000_0000) as usize..][..4].copy_from_slice(&UNTOUCHED.to_ne_bytes());
                }
                b.as_mut_ptr()
            }
            None => after.rdram.as_mut_ptr(),
        },
        &mut *after.ctx,
    );
    let (tell, hear) = mpsc::channel();
    let body = move || {
        let raw = raw;
        let Raw(rdram, ctx) = raw;
        let script = Rc::new(RefCell::new(Script { behave, rng: Rng::new(seed), limit, calls: vec![], writes: vec![], tell: tell.clone() }));
        let _doubles: Vec<_> = names
            .iter()
            .map(|&name| {
                let script = Rc::clone(&script);
                doubles::install(name, move |m, ctx| called(&script, name, m, ctx))
            })
            .collect();
        let hooked = Rc::clone(&script);
        let hook = move |which: usize, rdram: *mut u8, ctx: *mut RecompContext| {
            // SAFETY: the pointers of the running function, which waits for this call.
            let (mut m, ctx) = unsafe { (Mem::from_raw(rdram, RDRAM_SIZE), &mut *ctx) };
            called(&hooked, oracle::recomp::FUNCTIONS[which].0, &mut m, ctx);
        };
        // SAFETY: the starter keeps both until this thread has told it that it is done.
        machine::with(Rc::new(Registers(Rc::clone(&script))), || entries::with_hook(hook, || unsafe { f(rdram, ctx) }));
        let told = script.borrow_mut().told(true);
        tell.send(told).unwrap();
    };
    std::thread::Builder::new().stack_size(256 << 10).spawn(body).unwrap();
    let told = hear.recv().expect("the run told how it went");
    let mut writes = told.writes;
    if let Some(b) = &memory {
        // SAFETY: as above; the thread is parked or gone.
        unsafe { std::ptr::copy_nonoverlapping(b.as_ptr(), after.rdram.as_mut_ptr(), RDRAM_SIZE) };
        writes = registers.iter().map(|&a| (a, u32::from_ne_bytes(b[(a - 0x8000_0000) as usize..][..4].try_into().unwrap()))).filter(|w| w.1 != UNTOUCHED).collect();
    }
    Run { calls: told.calls, after, writes, returned: told.returned }
}

/// The C of `name` against `port`: see the module. `registers`: the device registers it writes.
pub fn compare_endless(name: &str, port: RecompFn, s: &State, seed: u64, limit: usize, names: &'static [&'static str], behave: Behave, registers: &[u32]) -> Result<Run, String> {
    let original = match oracle::recomp::FUNCTIONS.iter().position(|(n, _)| *n == name) {
        Some(k) => entries::original(k),
        None => oracle::probes::by_name(name).unwrap_or_else(|| panic!("{name} has no C in the oracle")),
    };
    let c = run(original, s, seed, limit, names, behave, registers);
    let r = run(port, s, seed, limit, names, behave, &[]);
    if let Some(k) = (0..c.calls.len().max(r.calls.len())).find(|&k| c.calls.get(k) != r.calls.get(k)) {
        return Err(format!("{name}: call {k}: C {:?}\nRust {:?}", c.calls.get(k), r.calls.get(k)));
    }
    // (Of the C's writes only the last word of each register shows.)
    let mut last: Vec<(u32, u32)> = vec![];
    for &(a, v) in &r.writes {
        last.retain(|w| w.0 != a);
        last.push((a, v));
    }
    last.sort_unstable();
    if c.writes != last || c.returned != r.returned {
        return Err(format!("{name}: registers C {:x?} Rust {:x?}, returned {} {}", c.writes, r.writes, c.returned, r.returned));
    }
    let diffs = crate::diff_states(&c.after, &r.after);
    if !diffs.is_empty() {
        return Err(crate::Divergence { name: name.to_string(), diffs }.to_string());
    }
    Ok(r)
}
