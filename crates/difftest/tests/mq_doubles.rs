//! The message-queue doubles (difftest::mq) against N64Recomp's generated
//! C of the same functions (oracle::probes): osRecvMesg, osSendMesg and
//! osJamMesg. On their non-refused paths (no blocking, no waiting thread
//! on the other side) the C runs in the oracle like any function (its
//! callees __osDisableInt and __osRestoreInt are compiled in), so the
//! probe runs on the same state as the double, and both must leave the same
//! registers, Status and RDRAM. The refusals abort, so they run in a child
//! process.

// Tests are named after the functions (func_80087E80), capitals included.
#![allow(non_snake_case)]

use difftest::rom::baserom;
use difftest::{mq, State};
use game::imports;
use game::recomp::{reg::*, RecompFn};
use proptest::prelude::*;
use std::process::Command;

const SP_AT: u32 = 0x803F_0000;
/// `__osThreadTail` (`{ next = 0, priority = -1 }` in the data segment).
const TAIL: u32 = 0x800A_7BB0;
const MQ: u32 = 0x8030_0000;
const MSGS: u32 = 0x8030_0100;
const OUT: u32 = 0x8030_0200;
/// A thread structure whose `next` is 0: a queue head pointing here has
/// nobody waiting, like the tail.
const IDLE: u32 = 0x8030_0300;
/// A thread structure whose `next` is nonzero: somebody waits.
const WAITING: u32 = 0x8030_0400;

fn sext(v: u32) -> u64 {
    v as i32 as i64 as u64
}

fn wr(s: &mut State, a: u32, v: u32) {
    s.rdram.mem().write_u32(a, v);
}

fn word(s: &State, a: u32) -> u32 {
    s.rdram.as_words()[((a - 0x8000_0000) / 4) as usize]
}

/// The data segment as the ROM image has it.
fn load_data(s: &mut State) {
    let rom = baserom();
    let mut m = s.rdram.mem();
    for va in (0x8009_8000u32..0x800A_E8B0).step_by(4) {
        let o = (va - 0x8000_0400 + 0x1000) as usize;
        m.write_u32(va, u32::from_be_bytes(rom[o..o + 4].try_into().unwrap()));
    }
}

#[derive(Clone, Debug)]
struct Queue {
    valid: i32,
    first: i32,
    count: i32,
    msgs: Vec<u32>,
    /// mtqueue / fullqueue: the tail, or an idle thread (or a waiting one,
    /// for the refusals).
    heads: (u32, u32),
    flag: u64,
    arg: u64,
    status: u32,
}

fn queue() -> BoxedStrategy<Queue> {
    (
        prop_oneof![8 => 1i32..9, 1 => Just(-1i32), 1 => Just(i32::MIN), 1 => Just(i32::MAX)],
        (0u32..10, 0u32..10),
        prop::collection::vec(any::<u32>(), 8),
        (prop_oneof![Just(TAIL), Just(IDLE)], prop_oneof![Just(TAIL), Just(IDLE)]),
        prop_oneof![Just(0u64), Just(1u64), Just(2u64), any::<u64>()],
        // osRecvMesg's destination: none, or a word in RDRAM (the high half
        // of the register is ignored: the frame keeps the low word).
        prop_oneof![Just(0u64), Just(u64::from(OUT)), any::<u32>().prop_map(|h| u64::from(h) << 32 | u64::from(OUT + 4))],
        any::<u32>(),
    )
        .prop_map(|(count, (v, f), msgs, heads, flag, arg, status)| {
            // validCount in [0, count] for a positive count (full and empty
            // both), first anywhere in the array.
            let valid = if count > 0 { (v % (count as u32 + 1)) as i32 } else { v as i32 % 3 };
            let first = if count > 0 { (f % count as u32) as i32 } else { f as i32 };
            Queue { valid, first, count, msgs, heads, flag, arg, status }
        })
        .boxed()
}

fn queue_state(seed: u64, q: &Queue, a1: u64) -> State {
    let mut s = State::new();
    s.randomise_registers(seed);
    s.ctx.gpr[SP] = sext(SP_AT);
    load_data(&mut s);
    s.randomise_memory(seed ^ 0x3E, MQ, 0x500);
    wr(&mut s, MQ, q.heads.0);
    wr(&mut s, MQ + 4, q.heads.1);
    wr(&mut s, MQ + 8, q.valid as u32);
    wr(&mut s, MQ + 0xC, q.first as u32);
    wr(&mut s, MQ + 0x10, q.count as u32);
    wr(&mut s, MQ + 0x14, MSGS);
    for (k, v) in q.msgs.iter().enumerate() {
        wr(&mut s, MSGS + 4 * k as u32, *v);
    }
    wr(&mut s, IDLE, 0);
    wr(&mut s, WAITING, IDLE);
    s.ctx.status_reg = q.status;
    (s.ctx.gpr[A0], s.ctx.gpr[A1], s.ctx.gpr[A2]) = (sext(MQ), a1, q.flag);
    s
}

/// Whether the C would block or wake a thread (the doubles refuse there).
fn refused(name: &str, q: &Queue) -> bool {
    let waiting = |h: u32| h == WAITING;
    match name {
        "func_80087E80" => (q.valid == 0 && q.flag != 0) || (q.valid != 0 && waiting(q.heads.1)),
        _ => {
            let full = q.valid >= q.count;
            (full && q.flag == 1) || (!full && waiting(q.heads.0))
        }
    }
}

/// `INT_MIN % -1` (IDO's `break 6`) or a zero count: outside the domain.
fn divides(name: &str, q: &Queue) -> bool {
    let full = q.valid >= q.count;
    let empty = q.valid == 0;
    let dividend = match name {
        "func_80087E80" => q.first.wrapping_add(1),
        "func_8008C930" => q.first.wrapping_add(q.valid),
        _ => q.first.wrapping_add(q.count).wrapping_sub(1),
    };
    let runs = if name == "func_80087E80" { !empty } else { !full };
    !runs || (q.count != 0 && !(q.count == -1 && dividend == i32::MIN))
}

fn check(name: &str, double: RecompFn, s: &State) -> Result<(), TestCaseError> {
    let probe = oracle::probes::by_name(name).unwrap_or_else(|| panic!("no probe for {name}"));
    let mut c = s.clone();
    c.run(probe);
    let _d = mq::install();
    let mut d = s.clone();
    d.run(double);
    for r in 0..32 {
        prop_assert_eq!(c.ctx.gpr[r], d.ctx.gpr[r], "${}", difftest::GPR_NAMES[r]);
        prop_assert_eq!(c.ctx.fpr[r].u64, d.ctx.fpr[r].u64, "$f{}", r);
    }
    prop_assert_eq!((c.ctx.hi, c.ctx.lo), (d.ctx.hi, d.ctx.lo));
    prop_assert_eq!(c.ctx.status_reg, d.ctx.status_reg);
    let (cw, dw) = (c.rdram.as_words(), d.rdram.as_words());
    if let Some(i) = (0..cw.len()).find(|&i| cw[i] != dw[i]) {
        return Err(TestCaseError::fail(format!("word {:#010X}: C {:#010X}, double {:#010X}", 0x8000_0000 + 4 * i as u32, cw[i], dw[i])));
    }
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// Empty, partly full and full queues of 1..8 messages (and odd counts),
    /// `first` anywhere, a null or real `msg`, the flags around the
    /// blocking values, any Status.
    #[test]
    fn func_80087E80(seed: u64, q in queue()) {
        prop_assume!(!refused("func_80087E80", &q) && divides("func_80087E80", &q));
        let s = queue_state(seed, &q, q.arg);
        check("func_80087E80", imports::func_80087E80, &s)?;
    }

    #[test]
    fn func_8008C930(seed: u64, q in queue(), m: u64) {
        prop_assume!(!refused("func_8008C930", &q) && divides("func_8008C930", &q));
        let s = queue_state(seed, &q, m);
        check("func_8008C930", imports::func_8008C930, &s)?;
    }

    #[test]
    fn func_8008C7B0(seed: u64, q in queue(), m: u64) {
        prop_assume!(!refused("func_8008C7B0", &q) && divides("func_8008C7B0", &q));
        let s = queue_state(seed, &q, m);
        check("func_8008C7B0", imports::func_8008C7B0, &s)?;
    }
}

/// The statement, by hand, on the doubles: a send, a jam and two receives
/// on a queue of three.
#[test]
fn mq_round_trip() {
    let _d = mq::install();
    let q = Queue { valid: 0, first: 2, count: 3, msgs: vec![0; 8], heads: (TAIL, TAIL), flag: 0, arg: 0, status: 0 };
    let mut s = queue_state(1, &q, 0);
    assert_eq!(word(&s, TAIL), 0, "__osThreadTail's next");
    let call = |s: &mut State, f: RecompFn, a1: u64| {
        s.ctx.gpr[SP] = sext(SP_AT);
        (s.ctx.gpr[A0], s.ctx.gpr[A1], s.ctx.gpr[A2]) = (sext(MQ), a1, 0);
        s.run(f);
        s.ctx.gpr[V0]
    };
    assert_eq!(call(&mut s, imports::func_8008C930, 0x11), 0);
    assert_eq!(call(&mut s, imports::func_8008C7B0, 0x22), 0);
    assert_eq!((word(&s, MQ + 8), word(&s, MQ + 0xC)), (2, 1));
    assert_eq!(word(&s, MSGS + 8), 0x11, "msg[(2 + 0) % 3]");
    assert_eq!(word(&s, MSGS + 4), 0x22, "jammed at (2 + 3 - 1) % 3");
    assert_eq!(call(&mut s, imports::func_80087E80, u64::from(OUT)), 0);
    assert_eq!(word(&s, OUT), 0x22, "the jammed message first");
    assert_eq!(call(&mut s, imports::func_80087E80, u64::from(OUT)), 0);
    assert_eq!(word(&s, OUT), 0x11);
    assert_eq!(call(&mut s, imports::func_80087E80, u64::from(OUT)), u64::MAX, "empty, no block");
    assert_eq!(word(&s, MQ + 8), 0);
}

const CHILD_ENV: &str = "RACER_MQ_REFUSAL";

/// Each refusal in a child process: blocking on an empty or full queue,
/// and a thread waiting on the other side.
#[test]
fn mq_refusal_child() {
    let Ok(which) = std::env::var(CHILD_ENV) else { return };
    let _d = mq::install();
    let base = Queue { valid: 0, first: 0, count: 2, msgs: vec![0; 8], heads: (TAIL, TAIL), flag: 1, arg: 0, status: 0 };
    let (q, f): (Queue, RecompFn) = match which.as_str() {
        "recv-block" => (base, imports::func_80087E80),
        // Any nonzero flag blocks a receive (only 1 blocks a send).
        "recv-block2" => (Queue { flag: 2, ..base }, imports::func_80087E80),
        "recv-wake" => (Queue { valid: 1, heads: (TAIL, WAITING), ..base }, imports::func_80087E80),
        "send-block" => (Queue { valid: 2, ..base }, imports::func_8008C930),
        "send-wake" => (Queue { heads: (WAITING, TAIL), ..base }, imports::func_8008C930),
        "jam-block" => (Queue { valid: 2, ..base }, imports::func_8008C7B0),
        // INT_MIN % -1: IDO's break 6, as the C reaches it (a probe run of
        // the C, then the double; each traps the same way).
        "recv-break-c" | "recv-break" => {
            let q = Queue { valid: 1, first: i32::MAX, count: -1, flag: 0, ..base };
            let mut s = queue_state(3, &q, 0);
            let f = if which == "recv-break-c" { oracle::probes::by_name("func_80087E80").unwrap() } else { imports::func_80087E80 as RecompFn };
            s.run(f);
            return;
        }
        _ => (Queue { heads: (WAITING, TAIL), ..base }, imports::func_8008C7B0),
    };
    let mut s = queue_state(3, &q, 0);
    s.run(f);
}

#[test]
fn mq_refusals() {
    for (which, what) in [
        ("recv-block", "osRecvMesg on an empty queue"),
        ("recv-block2", "osRecvMesg on an empty queue"),
        ("recv-wake", "osRecvMesg with a thread waiting"),
        ("send-block", "osSendMesg to a full queue"),
        ("send-wake", "osSendMesg with a thread waiting"),
        ("jam-block", "osJamMesg to a full queue"),
        ("jam-wake", "osJamMesg with a thread waiting"),
        ("recv-break-c", "break instruction at 0x80087F60"),
        ("recv-break", "break instruction at 0x80087F60"),
    ] {
        let out = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "mq_refusal_child", "--nocapture", "--test-threads=1"])
            .env(CHILD_ENV, which)
            .output()
            .unwrap();
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(!out.status.success(), "{which}: the double should refuse");
        assert!(err.contains(what), "{which}: {err}");
    }
}
