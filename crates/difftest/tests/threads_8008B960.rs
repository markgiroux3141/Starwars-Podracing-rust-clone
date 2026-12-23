//! Threads (game::libultra): started (func_8008B960), given a priority (func_8008BFB0), destroyed
//! (func_80095990), stepping back (func_80097D70), the two that libultra makes for the picture and the
//! cartridge (func_8008BAB0, func_8008BDC0), and the game's first (func_8002F4D0). Recompiled C
//! vs Rust, and what they do to the queues stated beside, by a model of the lists. A thread switch
//! itself needs a runtime: `hw::install_devices` has doubles for the two functions that make one, the
//! thread that asked going on at once.

// Tests are named after the functions (func_8008B960), capitals included.
#![allow(non_snake_case)]

use difftest::rom::baserom;
use difftest::{compare, hw, mq, State};
use game::recomp::{reg::*, RecompFn};
use game::{libultra, misc};
use oracle::doubles;
use proptest::prelude::*;

fn run(name: &str, port: RecompFn, s: &State) -> Result<State, TestCaseError> {
    compare(name, port, s).map_err(|d| TestCaseError::fail(d.to_string()))
}

fn word(s: &State, a: u32) -> u32 {
    s.rdram.as_words()[((a - 0x8000_0000) / 4) as usize]
}

fn half(s: &State, a: u32) -> u16 {
    (word(s, a & !3) >> (16 - 8 * (a & 3))) as u16
}

fn sext(v: u32) -> u64 {
    v as i32 as i64 as u64
}

fn wr(s: &mut State, a: u32, v: u32) {
    s.rdram.mem().write_u32(a, v);
}

const SP_AT: u32 = 0x803F_0000;
const TAIL: u32 = 0x800A_7BB0;
const RUN_QUEUE: u32 = 0x800A_7BB8;
const ALL: u32 = 0x800A_7BBC;
const RUNNING: u32 = 0x800A_7BC0;
/// Two queues threads wait on.
const WAITING: u32 = 0x8030_0000;
const THREADS: u32 = 0x8031_0000;
const STOPPED: u16 = 1;
const RUNNABLE: u16 = 2;
const RUNS: u16 = 4;
const WAITS: u16 = 8;

/// The data segment as the ROM has it.
fn load_data(s: &mut State) {
    let rom = baserom();
    let mut m = s.rdram.mem();
    for va in (0x8009_8000u32..0x800A_E8B0).step_by(4) {
        let o = (va - 0x8000_0400 + 0x1000) as usize;
        m.write_u32(va, u32::from_be_bytes(rom[o..o + 4].try_into().unwrap()));
    }
}

/// A thread: its priority, its state, the queue it is on (or was, or 0).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Thread {
    priority: i32,
    state: u16,
    queue: u32,
}

/// The first of them runs.
fn threads() -> BoxedStrategy<Vec<Thread>> {
    let one = (0i32..6, 0u32..8).prop_map(|(priority, k)| {
        let (state, queue) = match k {
            0 => (STOPPED, 0),
            1 => (STOPPED, WAITING),
            2 => (STOPPED, RUN_QUEUE),
            3 | 4 => (WAITS, WAITING + 4 * (k & 1)),
            _ => (RUNNABLE, RUN_QUEUE),
        };
        Thread { priority, state, queue }
    });
    (0i32..6, prop::collection::vec(one, 1..7)).prop_map(|(priority, rest)| [Thread { priority, state: RUNS, queue: RUN_QUEUE }].into_iter().chain(rest).collect()).boxed()
}

fn at(k: usize) -> u32 {
    THREADS + 0x1B0 * k as u32
}

/// The numbers of the threads on a list, `next` at `+link`.
fn list(s: &State, from: u32, link: u32) -> Vec<usize> {
    let (mut a, mut out) = (word(s, from), vec![]);
    while a != TAIL {
        out.push(((a - THREADS) / 0x1B0) as usize);
        assert!(out.len() < 20, "{out:?}");
        a = word(s, a + link);
    }
    out
}

/// A list by priority, `k` after those that aren't below it.
fn put(l: &mut Vec<usize>, t: &[Thread], k: usize) {
    let i = l.iter().position(|&j| t[j].priority < t[k].priority).unwrap_or(l.len());
    l.insert(i, k);
}

/// The threads and the lists: those that can run, those that wait on the two queues, all of them.
struct Model {
    t: Vec<Thread>,
    lists: [Vec<usize>; 3],
    all: Vec<usize>,
}

const HEADS: [u32; 3] = [RUN_QUEUE, WAITING, WAITING + 4];

impl Model {
    fn of(t: &[Thread]) -> Model {
        let mut lists: [Vec<usize>; 3] = Default::default();
        for (k, x) in t.iter().enumerate() {
            if x.state == RUNNABLE || x.state == WAITS {
                put(&mut lists[HEADS.iter().position(|&h| h == x.queue).unwrap()], t, k);
            }
        }
        Model { t: t.to_vec(), lists, all: (0..t.len()).rev().collect() }
    }
    /// The running thread steps back if one of a higher priority can run.
    fn step_back(&mut self) -> bool {
        let there = self.lists[0].first().is_some_and(|&j| self.t[j].priority > self.t[0].priority);
        if there {
            self.back();
        }
        there
    }
    fn back(&mut self) {
        (self.t[0].state, self.t[0].queue) = (RUNNABLE, RUN_QUEUE);
        put(&mut self.lists[0], &self.t, 0);
    }
    fn check(&self, s: &State) -> Result<(), TestCaseError> {
        for (k, h) in HEADS.into_iter().enumerate() {
            prop_assert_eq!(&list(s, h, 0), &self.lists[k], "queue {}", k);
        }
        prop_assert_eq!(&list(s, ALL, 0xC), &self.all);
        for (k, t) in self.t.iter().enumerate() {
            prop_assert_eq!(Thread { priority: word(s, at(k) + 4) as i32, state: half(s, at(k) + 0x10), queue: word(s, at(k) + 8) }, *t, "thread {}", k);
        }
        Ok(())
    }
}

fn state(seed: u64, t: &[Thread]) -> State {
    let mut s = State::new();
    s.randomise_registers(seed);
    s.ctx.gpr[SP] = sext(SP_AT);
    s.ctx.status_reg = 0x2000_FF00 | seed as u32 & 1;
    load_data(&mut s);
    s.randomise_memory(seed ^ 0xB960, SP_AT - 0x400, 0x440);
    s.randomise_memory(seed ^ 0xB961, THREADS, 0x1B0 * t.len() as u32);
    let model = Model::of(t);
    for (h, l) in HEADS.into_iter().zip(&model.lists).map(|(h, l)| ((h, 0), l)).chain([((ALL, 0xC), &model.all)]) {
        let mut from = h.0;
        for &k in l {
            wr(&mut s, from, at(k));
            from = at(k) + h.1;
        }
        wr(&mut s, from, TAIL);
    }
    for (k, x) in t.iter().enumerate() {
        wr(&mut s, at(k) + 4, x.priority as u32);
        wr(&mut s, at(k) + 8, x.queue);
        s.rdram.mem().write_u16(at(k) + 0x10, x.state);
        wr(&mut s, at(k) + 0x18, seed as u32 >> k & 1);
    }
    wr(&mut s, RUNNING, THREADS);
    s
}

fn args(s: &mut State, words: &[u32]) {
    for (r, &v) in (A0..).zip(words) {
        s.ctx.gpr[r] = sext(v);
    }
}

/// The interrupts as they were, the registers to keep kept.
fn kept(s: &State, after: &State) -> Result<(), TestCaseError> {
    prop_assert_eq!(after.ctx.status_reg, s.ctx.status_reg);
    for r in (S0..=S7).chain([SP, FP, RA]) {
        prop_assert_eq!(after.ctx.gpr[r] as u32, s.ctx.gpr[r] as u32, "{}", r);
    }
    Ok(())
}

fn devices(mask: u32) -> (Vec<doubles::Installed>, std::rc::Rc<std::cell::RefCell<hw::Devices>>) {
    let mut regs = vec![(0xA430_000Cu32, vec![mask & 0x3F])];
    regs.extend((0..14).map(|k| (hw::VI_CONTROL + 4 * k, vec![if k == 4 { mask % 11 } else { mask.rotate_left(k) }])));
    regs.extend((0..9).map(|k| (hw::PI_STATUS + 4 * k, vec![mask.rotate_right(k) & !3])));
    hw::install_devices(&regs)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1024))]

    #[test]
    fn func_8008B960(seed: u64, t in threads(), k: prop::sample::Index, none in prop::bool::weighted(0.1), mask: u32) {
        let k = k.index(t.len());
        let mut s = state(seed, &t);
        if none {
            wr(&mut s, RUNNING, 0);
        }
        args(&mut s, &[at(k)]);
        let _d = devices(mask);
        let after = run("func_8008B960", libultra::func_8008B960, &s)?;
        let mut m = Model::of(&t);
        match (t[k].state, t[k].queue) {
            (STOPPED, WAITING) => {
                m.t[k].state = WAITS;
                put(&mut m.lists[1], &t, k);
                let first = m.lists[1].remove(0);
                m.t[first].queue = RUN_QUEUE;
                put(&mut m.lists[0], &t, first);
            }
            (STOPPED | WAITS, _) => {
                (m.t[k].state, m.t[k].queue) = (RUNNABLE, RUN_QUEUE);
                if t[k].state == WAITS {
                    // QUIRK of the C: it stays linked from the queue it waited on; `next` is the
                    // run queue's now. Only the run queue is right.
                    put(&mut m.lists[0], &t, k);
                    if !none {
                        m.step_back();
                    }
                    prop_assert_eq!(list(&after, RUN_QUEUE, 0), m.lists[0].clone());
                    return kept(&s, &after);
                }
                put(&mut m.lists[0], &t, k);
            }
            _ => {}
        }
        if !none {
            m.step_back();
        }
        m.check(&after)?;
        kept(&s, &after)?;
    }

    #[test]
    fn func_8008BFB0(seed: u64, t in threads(), k: prop::sample::Index, own in 0u32..4, priority in 0i32..6, mask: u32) {
        let k = if own == 0 { 0 } else { k.index(t.len()) };
        let mut s = state(seed, &t);
        args(&mut s, &[if own == 0 { 0 } else { at(k) }, priority as u32]);
        let _d = devices(mask);
        let after = run("func_8008BFB0", libultra::func_8008BFB0, &s)?;
        let mut m = Model::of(&t);
        if t[k].priority != priority {
            m.t[k].priority = priority;
            if k != 0 && t[k].state != STOPPED {
                let l = m.lists.iter_mut().find(|l| l.contains(&k)).unwrap();
                l.retain(|&j| j != k);
                put(l, &m.t, k);
            }
            m.step_back();
        }
        m.check(&after)?;
        kept(&s, &after)?;
    }

    #[test]
    fn func_80095990(seed: u64, t in threads(), k: prop::sample::Index, own in 0u32..4, listed in prop::bool::weighted(0.9), mask: u32) {
        let k = if own == 0 { 0 } else { k.index(t.len()) };
        let mut s = state(seed, &t);
        let mut m = Model::of(&t);
        if !listed {
            // It isn't on the list of all: nothing is taken off that.
            let i = m.all.iter().position(|&j| j == k).unwrap();
            let next = if i + 1 < m.all.len() { at(m.all[i + 1]) } else { TAIL };
            wr(&mut s, if i == 0 { ALL } else { at(m.all[i - 1]) + 0xC }, next);
        }
        args(&mut s, &[if own == 0 { 0 } else { at(k) }]);
        let _d = devices(mask);
        let after = run("func_80095990", libultra::func_80095990, &s)?;
        m.all.retain(|&j| j != k);
        if own != 0 {
            m.lists.iter_mut().for_each(|l| l.retain(|&j| j != k));
        }
        m.check(&after)?;
        kept(&s, &after)?;
    }

    #[test]
    fn func_80097D70(seed: u64, t in threads(), mask: u32) {
        let s = state(seed, &t);
        let _d = devices(mask);
        let after = run("func_80097D70", libultra::func_80097D70, &s)?;
        let mut m = Model::of(&t);
        m.back();
        m.check(&after)?;
        kept(&s, &after)?;
    }

    /// Once: the thread made and started, its queues, its record; the caller's priority back.
    #[test]
    fn func_8008BAB0(seed: u64, own in 0i32..200, priority in 0i32..255, made in prop::bool::weighted(0.1), mask: u32, standard in 0u32..3) {
        let mut s = state(seed, &[Thread { priority: own, state: RUNS, queue: RUN_QUEUE }]);
        wr(&mut s, 0x8000_0300, standard);
        s.randomise_memory(seed ^ 0xBAB0, 0x800A_7B60, 0x20);
        s.randomise_memory(seed ^ 0xBAB1, 0x8014_B080, 0x60);
        wr(&mut s, 0x800A_7B60, u32::from(made));
        args(&mut s, &[priority as u32]);
        let _q = mq::install();
        let _c = hw::install_count(vec![mask]);
        let _i = hw::install_int_mask(mask & 0x3F);
        let (_d, model) = devices(mask);
        let after = run("func_8008BAB0", libultra::func_8008BAB0, &s)?;
        kept(&s, &after)?;
        prop_assert_eq!(word(&after, at(0) + 4), own as u32);
        if made {
            prop_assert!(s.rdram.as_words()[..0xF_0000] == after.rdram.as_words()[..0xF_0000]);
            return Ok(());
        }
        let (thread, queue) = (0x8014_9ED0u32, 0x8014_B080u32);
        prop_assert_eq!((0..7).map(|k| word(&after, 0x800A_7B60 + 4 * k)).collect::<Vec<_>>(), vec![1, thread, queue, queue, 0, 0, 0]);
        prop_assert_eq!((word(&after, ALL), word(&after, thread + 4), word(&after, thread + 0x11C)), (thread, priority as u32, 0x8008_BC30));
        prop_assert_eq!([0x10, 8].map(|k| word(&after, queue + k)), [5, 0]);
        // The events of the picture (7) and of the counter (3) come there.
        for (event, message, kind) in [(7u32, 0x8014_B0B0u32, 13u16), (3, 0x8014_B0C8, 14)] {
            prop_assert_eq!([0, 4].map(|k| word(&after, 0x8014_9D00 + 8 * event + k)), [queue, message]);
            prop_assert_eq!((half(&after, message), word(&after, message + 4)), (kind, 0));
        }
        prop_assert_eq!(half(&after, thread + 0x10), RUNNABLE);
        prop_assert!(!model.borrow().writes.is_empty());
    }

    #[test]
    fn func_8008BDC0(seed: u64, own in 0i32..200, priority in 0i32..255, made in prop::bool::weighted(0.1), bus: bool, count in 1u32..20, mask: u32) {
        let mut s = state(seed, &[Thread { priority: own, state: RUNS, queue: RUN_QUEUE }]);
        s.randomise_memory(seed ^ 0xBDC0, 0x800A_7B80, 0x1C);
        s.randomise_memory(seed ^ 0xBDC1, 0x8014_C390, 0x1C);
        wr(&mut s, 0x800A_7B80, u32::from(made));
        wr(&mut s, 0x800A_7FB0, u32::from(bus));
        let (queue, messages) = (0x8032_0000, 0x8032_0100);
        args(&mut s, &[priority as u32, queue, messages, count]);
        let _q = mq::install();
        let _i = hw::install_int_mask(mask & 0x3F);
        let _d = devices(mask);
        let after = run("func_8008BDC0", libultra::func_8008BDC0, &s)?;
        kept(&s, &after)?;
        prop_assert_eq!(word(&after, at(0) + 4), own as u32);
        if made {
            prop_assert!(s.rdram.as_words()[..0xF_0000] == after.rdram.as_words()[..0xF_0000]);
            return Ok(());
        }
        let (thread, done) = (0x8014_B1E0u32, 0x8014_C390u32);
        prop_assert_eq!((0..7).map(|k| word(&after, 0x800A_7B80 + 4 * k)).collect::<Vec<_>>(), vec![1, thread, queue, done, 0x8014_C4D8, 0x8009_44E0, 0x8009_45C0]);
        prop_assert_eq!((word(&after, ALL), word(&after, thread + 4), word(&after, thread + 0x11C)), (thread, priority as u32, 0x8009_47F0));
        prop_assert_eq!([0x10, 0x14, 8].map(|k| word(&after, queue + k)), [count, messages, 0]);
        prop_assert_eq!([0x10, 0x14, 8].map(|k| word(&after, done + k)), [1, 0x8014_C3A8, 0]);
        prop_assert_eq!([0, 4].map(|k| word(&after, 0x8014_9D00 + 8 * 8 + k)), [done, 0x2222_2222]);
        prop_assert_eq!(word(&after, 0x800A_7FB0), 1);
    }

    /// The game's first thread, id 1; none runs before it.
    #[test]
    fn func_8002F4D0(seed: u64, mask: u32) {
        let mut s = state(seed, &[]);
        wr(&mut s, RUNNING, 0);
        s.randomise_memory(seed ^ 1, 0x800D_6960, 0x40);
        wr(&mut s, 0x800A_7B48, 48_681_812);
        let _s = doubles::install("func_8008B580", |_, _| {});
        let mut regs: Vec<(u32, Vec<u32>)> = vec![(0xA430_000C, vec![mask & 0x3F])];
        regs.push((hw::AI_STATUS, vec![0]));
        let (_d, model) = hw::install_devices(&regs);
        let after = run("func_8002F4D0", misc::func_8002F4D0, &s)?;
        kept(&s, &after)?;
        let thread = 0x800D_7750u32;
        prop_assert_eq!([4, 8, 0x14, 0x11C, 0xF4, 0x3C].map(|k| word(&after, thread + k)), [10, RUN_QUEUE, 1, 0x8002_F550, 0x800D_7A00 - 0x10, 0]);
        prop_assert_eq!((word(&after, RUN_QUEUE), word(&after, ALL)), (thread, thread));
        prop_assert_eq!(word(&after, 0x800D_697C) & 0x40, 0x40);
        let rate = (48_681_812.0f64 / 22_050.0 + 0.5) as u32;
        prop_assert_eq!(model.borrow().writes[0], (hw::AI_DRAM_ADDR + 0x10, rate - 1));
    }
}
