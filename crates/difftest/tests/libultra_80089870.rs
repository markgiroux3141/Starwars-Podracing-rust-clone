//! libultra's timers (func_800906F0, func_80093E3C, func_80093FB4), the cartridge's EEPROM
//! (func_8008C100, func_8008C190, func_8008C280, func_80094C80, func_80094ED0, func_800950F4), the start of the
//! controllers (func_80089870) and which of them have a pack (func_80096790): game::libultra.
//! Recompiled C vs Rust; the serial interface, the message queues, Count and Compare are the
//! doubles of `difftest::hw` and `difftest::mq` in both, with an EEPROM that keeps what it is sent, or
//! made-up answers; a model of what the caller learns beside.

// Tests are named after the functions (func_80094C80), capitals included.
#![allow(non_snake_case)]

use difftest::rom::baserom;
use difftest::{compare, hw, mq, State};
use game::libultra;
use game::recomp::{reg::*, RecompFn};
use proptest::prelude::*;

fn run(name: &str, port: RecompFn, s: &State) -> Result<State, TestCaseError> {
    compare(name, port, s).map_err(|d| TestCaseError::fail(d.to_string()))
}

fn word(s: &State, a: u32) -> u32 {
    s.rdram.as_words()[((a - 0x8000_0000) / 4) as usize]
}

fn byte(s: &State, a: u32) -> u8 {
    (word(s, a & !3) >> (24 - 8 * (a & 3))) as u8
}

fn bytes(s: &State, a: u32, n: u32) -> Vec<u8> {
    (0..n).map(|k| byte(s, a + k)).collect()
}

fn long(s: &State, a: u32) -> u64 {
    u64::from(word(s, a)) << 32 | u64::from(word(s, a + 4))
}

fn sext(v: u32) -> u64 {
    v as i32 as i64 as u64
}

fn wr(s: &mut State, a: u32, v: u32) {
    s.rdram.mem().write_u32(a, v);
}

fn wl(s: &mut State, a: u32, v: u64) {
    wr(s, a, (v >> 32) as u32);
    wr(s, a + 4, v as u32);
}

fn wb(s: &mut State, a: u32, v: u8) {
    s.rdram.mem().write_u8(a, v);
}

const SP_AT: u32 = 0x803F_0000;
/// The empty list of threads that wait.
const TAIL: u32 = 0x800A_7BB0;
const QUEUE: u32 = 0x8030_0000;
const MESSAGES: u32 = 0x8000;
const MESSAGE_LIST: u32 = 0x8038_0000;
/// Who has the serial interface, and whether that queue is made.
const ACCESS: u32 = 0x8014_C3B8;
const ACCESS_MADE: u32 = 0x800A_7EC0;
const EEPROM_QUEUE: u32 = 0x8014_9CD8;
const EEPROM_TIMER: u32 = 0x8014_9CB8;
const EEPROM_RAM: u32 = 0x8014_C530;
const LAST: u32 = 0x8014_9CB0;
const PADS: u32 = 0x8014_9CB1;
const PAD_RAM: u32 = 0x8014_9C70;
const PACK_RAM: u32 = 0x8014_D720;
const LIST: u32 = 0x800A_7FC0;
const COUNTED: u32 = 0x8014_C520;
/// The timers' list's head, timers, a queue they send to.
const HEAD: u32 = 0x8030_1000;
const TIMERS: u32 = 0x8030_1100;
const HEARS: u32 = 0x8030_1800;
const DATA: u32 = 0x8030_2000;

fn put_queue(s: &mut State, q: u32, buffer: u32, of: u32, held: u32) {
    for (off, v) in [(0, TAIL), (4, TAIL), (8, held), (0xC, 0), (0x10, of), (0x14, buffer)] {
        wr(s, q + off, v);
    }
}

fn state(seed: u64) -> State {
    let mut s = State::new();
    s.randomise_registers(seed);
    s.ctx.gpr[SP] = sext(SP_AT);
    // (What is put by and taken back is 32 bits.)
    s.ctx.gpr[RA] ^= if seed & 1 != 0 { 0x5A5A_0000_0000_0000 } else { 0 };
    s.ctx.status_reg = 0x2000_FF01;
    let places = [(SP_AT - 0x400, 0x480), (PAD_RAM, 0x90), (EEPROM_RAM - 0x20, 0x60), (PACK_RAM, 0x40), (HEAD, 0x1000), (DATA, 0x1000)];
    for (k, (at, n)) in places.into_iter().enumerate() {
        s.randomise_memory(seed ^ 0x9870 ^ (k as u64) << 20, at, n);
    }
    wr(&mut s, TAIL, 0);
    put_queue(&mut s, QUEUE, MESSAGE_LIST, MESSAGES, MESSAGES);
    put_queue(&mut s, ACCESS, 0x8014_C3B0, 1, 1);
    put_queue(&mut s, EEPROM_QUEUE, 0x8014_9CF0, 1, 0);
    wr(&mut s, ACCESS_MADE, seed as u32 & 1);
    put_timers(&mut s, &[]);
    s
}

/// A timer: after how many counts it runs out, again after how many, how much room its queue has
/// (none: no queue), its message.
#[derive(Clone, Copy, Debug)]
struct Timer {
    left: u64,
    again: u64,
    room: Option<u32>,
    message: u32,
}

fn timer_at(k: usize) -> u32 {
    TIMERS + 0x20 * k as u32
}

/// The timers go round from the head, each with a queue of 4 places of its own.
fn put_timers(s: &mut State, timers: &[Timer]) {
    wr(s, LIST, HEAD);
    let ring: Vec<u32> = std::iter::once(HEAD).chain((0..timers.len()).map(timer_at)).collect();
    for (k, &t) in ring.iter().enumerate() {
        wr(s, t, ring[(k + 1) % ring.len()]);
        wr(s, t + 4, ring[(k + ring.len() - 1) % ring.len()]);
    }
    for (k, t) in timers.iter().enumerate() {
        put_timer(s, k, t);
    }
}

fn put_timer(s: &mut State, k: usize, t: &Timer) {
    let (at, queue) = (timer_at(k), HEARS + 0x40 * k as u32);
    wl(s, at + 8, t.again);
    wl(s, at + 0x10, t.left);
    wr(s, at + 0x18, if t.room.is_some() { queue } else { 0 });
    wr(s, at + 0x1C, t.message);
    put_queue(s, queue, queue + 0x20, 4, 4 - t.room.unwrap_or(4));
}

/// The list as it is: which timers, and after how many counts each runs out after the one before.
fn list(s: &State) -> Vec<(u32, u64)> {
    let mut out = vec![];
    let (mut t, mut last) = (word(s, HEAD), HEAD);
    while t != HEAD {
        assert_eq!(word(s, t + 4), last);
        out.push((t, long(s, t + 0x10)));
        assert!(out.len() < 20);
        (last, t) = (t, word(s, t));
    }
    assert_eq!(word(s, HEAD + 4), last);
    out
}

/// Where a timer goes: after all that run out no later than it... but one at the same time, before it.
fn put_in(list: &mut Vec<(u32, u64)>, t: u32, mut left: u64) {
    let mut k = 0;
    while k < list.len() && left > list[k].1 {
        left -= list[k].1;
        k += 1;
    }
    if let Some(next) = list.get_mut(k) {
        next.1 -= left;
    }
    list.insert(k, (t, left));
}

fn time() -> BoxedStrategy<u64> {
    prop_oneof![4 => 1u64..5000, 1 => Just(0u64), 1 => 0xFFFF_F000u64..0x1_0000_1000, 1 => any::<u64>()].boxed()
}

fn timer() -> BoxedStrategy<Timer> {
    (time(), prop_oneof![2 => Just(0u64), 1 => 2000u64..9000, 1 => (1u64..9).prop_map(|x| x << 32)], prop_oneof![1 => Just(None), 4 => (0u32..5).prop_map(Some)], any::<u32>())
        .prop_map(|(left, again, room, message)| Timer { left, again, room, message })
        .boxed()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2048))]

    #[test]
    fn func_80093FB4(seed: u64, count: u32, status: u32, counts in prop_oneof![time(), any::<u64>()]) {
        let (_c, _w) = (hw::install_count(vec![count]), 0);
        let (_d, compared) = hw::install_compare(false);
        let mut s = state(seed);
        s.ctx.status_reg = status & !0x0400_0000;
        (s.ctx.gpr[A0], s.ctx.gpr[A1]) = (sext((counts >> 32) as u32), sext(counts as u32));
        let after = run("func_80093FB4", libultra::func_80093FB4, &s)?;
        prop_assert_eq!(&*compared.borrow(), &vec![count.wrapping_add(counts as u32)]);
        prop_assert_eq!(word(&after, COUNTED), count);
    }

    /// A timer goes into the list where its time is.
    #[test]
    fn func_800906F0(seed: u64, count: u32, timers in prop::collection::vec(timer(), 0..5), new in timer(), start in prop_oneof![1 => Just(0u64), 3 => time()]) {
        let _c = hw::install_count(vec![count]);
        let (_d, compared) = hw::install_compare(false);
        let mut s = state(seed);
        put_timers(&mut s, &timers);
        let t = timer_at(9);
        (s.ctx.gpr[A0], s.ctx.gpr[A2], s.ctx.gpr[A3]) = (sext(t), sext((start >> 32) as u32), sext(start as u32));
        wl(&mut s, SP_AT + 0x10, new.again);
        wr(&mut s, SP_AT + 0x18, new.message ^ 0x55);
        wr(&mut s, SP_AT + 0x1C, new.message);
        let after = run("func_800906F0", libultra::func_800906F0, &s)?;
        let mut want: Vec<(u32, u64)> = timers.iter().enumerate().map(|(k, x)| (timer_at(k), x.left)).collect();
        let first = if start == 0 { new.again } else { start };
        put_in(&mut want, t, first);
        prop_assert_eq!(list(&after), want.clone());
        prop_assert_eq!([long(&after, t + 8), long(&after, t + 0x18)], [new.again, u64::from(new.message ^ 0x55) << 32 | u64::from(new.message)]);
        prop_assert_eq!(after.ctx.gpr[V0], 0);
        let asked = if want[0].0 == t { vec![count.wrapping_add(first as u32)] } else { vec![] };
        prop_assert_eq!(&*compared.borrow(), &asked);
    }

    /// Time goes by: who has run out, and who is next.
    #[test]
    fn func_80093E3C(seed: u64, mut timers in prop::collection::vec(timer(), 0..6), was: u32, by in prop_oneof![3 => 0u32..12_000, 1 => any::<u32>()], steps in prop::collection::vec(prop_oneof![1 => 0u32..500, 1 => 0u32..6], 1..40)) {
        // The first looks at the counter are close together, then no time goes by.
        let mut counts = vec![was.wrapping_add(by)];
        for x in steps {
            counts.push(counts.last().unwrap().wrapping_add(x));
        }
        let end = *counts.last().unwrap();
        counts.resize(300, end);
        for t in &mut timers {
            t.left = t.left.max(u64::from(t.again != 0));
        }
        let _c = hw::install_count(counts.clone());
        let (_d, compared) = hw::install_compare(false);
        let _q = mq::install();
        let mut s = state(seed);
        put_timers(&mut s, &timers);
        wr(&mut s, COUNTED, was);
        let after = run("func_80093E3C", libultra::func_80093E3C, &s)?;
        let mut want: Vec<(u32, u64)> = timers.iter().enumerate().map(|(k, x)| (timer_at(k), x.left)).collect();
        let (mut looked, mut kept) = (counts.iter(), was);
        let mut sent = vec![0u32; timers.len()];
        let mut asked = vec![];
        while !timers.is_empty() {
            if want.is_empty() {
                (kept, asked) = (0, vec![0]);
                break;
            }
            let now = *looked.next().unwrap();
            let gone = u64::from(now.wrapping_sub(kept));
            kept = now;
            if gone < want[0].1 {
                want[0].1 -= gone;
                kept = *looked.next().unwrap();
                asked = vec![kept.wrapping_add(want[0].1 as u32)];
                break;
            }
            let (t, _) = want.remove(0);
            let k = ((t - TIMERS) / 0x20) as usize;
            sent[k] += 1;
            if timers[k].again != 0 {
                put_in(&mut want, t, timers[k].again);
            }
        }
        prop_assert_eq!(list(&after), want);
        prop_assert_eq!((word(&after, COUNTED), &*compared.borrow()), (kept, &asked));
        for (k, t) in timers.iter().enumerate() {
            let queue = HEARS + 0x40 * k as u32;
            let (room, held) = (t.room.unwrap_or(4), 4 - t.room.unwrap_or(4));
            let got = if t.room.is_some() { sent[k].min(room) } else { 0 };
            prop_assert_eq!(word(&after, queue + 8), held + got);
            prop_assert!((held..held + got).all(|i| word(&after, queue + 0x20 + 4 * i) == t.message));
        }
    }
}

/// `mtc0 a0, Compare; jr ra; nop`: what the double of the function without C stands for.
#[test]
fn compare_is_only_written() {
    let at = 0x8009_7980usize - 0x8000_0400 + 0x1000;
    let words: Vec<u32> = baserom()[at..at + 12].chunks(4).map(|b| u32::from_be_bytes(b.try_into().unwrap())).collect();
    // COP0 (0x10), MT (4), a0 (4), Compare (11).
    assert_eq!(words, [0x10 << 26 | 4 << 21 | 4 << 16 | 11 << 11, 31 << 21 | 8, 0]);
}

/// The PIF's answers, any bytes but for what matters made likely, and an interface now and then
/// busy.
#[derive(Clone, Debug)]
struct Answers {
    bytes: Vec<[u8; 64]>,
    busy: Vec<u32>,
}

/// Answers of the EEPROM: the errors, the kind and whether it writes; the last says it doesn't.
fn eeprom_answers() -> BoxedStrategy<Answers> {
    let one = (prop::array::uniform32(any::<[u8; 2]>()), prop_oneof![6 => 0u8..0x40, 1 => any::<u8>()], prop_oneof![6 => 0u8..0x40, 1 => any::<u8>()], prop_oneof![3 => 0x80u8..0xC0, 3 => 0xC0u8..=0xFF, 1 => any::<u8>()], prop_oneof![2 => 0u8..0x80, 1 => any::<u8>()]).prop_map(|(b, wrong, said, kind, state)| {
        let mut b: [u8; 64] = b.as_flattened().try_into().unwrap();
        (b[5], b[6], b[9], b[10]) = (said, wrong, kind, state);
        b
    });
    (prop::collection::vec(one, 1..5), prop_oneof![6 => Just(vec![0u32]), 1 => prop::collection::vec(prop_oneof![3 => Just(0u32), 1 => 0u32..8], 1..6)])
        .prop_map(|(mut bytes, busy)| {
            bytes.last_mut().unwrap()[10] &= 0x7F;
            Answers { bytes, busy }
        })
        .boxed()
}

impl Answers {
    /// The k-th status the EEPROM gives: the error, its kind, its state.
    fn status(&self, k: usize) -> (u8, u16, u8) {
        let b = self.bytes[k % self.bytes.len()];
        ((b[6] & 0xC0) >> 4, u16::from(b[9]) << 8 | u16::from(b[8]), b[10])
    }

    /// The last transfer's answer, and the error it shows; or the error without it. Only with an
    /// interface that is never busy.
    fn block(&self, block: u8) -> Result<[u8; 64], u64> {
        let (error, kind, mut state) = self.status(0);
        match (error, kind >> 14, block) {
            (0, 2, 64..) => return Err(u64::MAX),
            (0, 2 | 3, _) => {}
            (0, _, _) => return Err(8),
            (e, _, _) => return Err(e.into()),
        }
        let mut k = 1;
        while state & 0x80 != 0 {
            state = self.status(k).2;
            k += 1;
        }
        let b = self.bytes[k % self.bytes.len()];
        if b[5] & 0xC0 == 0 { Ok(b) } else { Err((b[5] & 0xC0).into()).map_err(|e: u64| e >> 4) }
    }
}

/// An EEPROM, how long it writes, and whether something goes wrong.
#[derive(Clone, Debug)]
struct Chip {
    big: bool,
    fill: u64,
    busy: usize,
    fault: Option<(usize, u8)>,
}

fn chip() -> BoxedStrategy<Chip> {
    (any::<bool>(), any::<u64>(), 0usize..3, prop_oneof![5 => Just(None), 1 => (0usize..12, prop::sample::select(vec![0x40u8, 0x80])).prop_map(Some)])
        .prop_map(|(big, fill, busy, fault)| Chip { big, fill, busy, fault })
        .boxed()
}

fn made(c: &Chip) -> hw::Eeprom {
    let mut rng = difftest::Rng::new(c.fill);
    let mut e = hw::Eeprom::new((0..if c.big { 0x800 } else { 0x200 }).map(|_| rng.next_u64() as u8).collect());
    (e.busy, e.fault) = (c.busy, c.fault);
    // (It may still be writing from before.)
    e.still = c.busy;
    e
}

fn put_args(s: &mut State, args: &[u32]) {
    for (r, &v) in [A0, A1, A2, A3].into_iter().zip(args) {
        s.ctx.gpr[r] = sext(v);
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2048))]

    #[test]
    fn func_800950F4(seed: u64, a in eeprom_answers()) {
        let _q = mq::install();
        let (_d, model) = hw::install_devices_answering(&[(hw::SI_STATUS, a.busy.clone())], &a.bytes);
        let mut s = state(seed);
        put_args(&mut s, &[QUEUE, DATA]);
        let after = run("func_800950F4", libultra::func_800950F4, &s)?;
        prop_assert_eq!((word(&after, QUEUE + 8), byte(&after, LAST)), (MESSAGES - 2, 0xFE));
        let started = a.busy[1 % a.busy.len()] & 3 == 0;
        let (error, kind, state) = a.status(0);
        prop_assert_eq!(after.ctx.gpr[V0], if started { u64::from(error) } else { u64::MAX });
        prop_assert_eq!(word(&after, DATA), if started { u32::from(kind) << 16 | u32::from(state) << 8 | u32::from(error) } else { word(&s, DATA) });
        if a.busy == [0] {
            let (si, ram) = (hw::SI_DRAM_ADDR, EEPROM_RAM & 0xFF_FFFF);
            prop_assert_eq!(&model.borrow().writes, &vec![(si, ram), (si + 0x10, 0x1FC0_07C0), (si, ram), (si + 4, 0x1FC0_07C0)]);
        }
    }

    #[test]
    fn func_8008C280(seed: u64, a in eeprom_answers(), c in prop_oneof![1 => Just(None), 1 => chip().prop_map(Some)]) {
        let _q = mq::install();
        let answers = if c.is_some() { &[][..] } else { &a.bytes[..] };
        let (_d, model) = hw::install_devices_answering(&[(hw::SI_STATUS, if c.is_some() { vec![0] } else { a.busy.clone() })], answers);
        if let Some(c) = &c {
            model.borrow_mut().has_eeprom(made(c));
        }
        let mut s = state(seed);
        put_args(&mut s, &[QUEUE]);
        let after = run("func_8008C280", libultra::func_8008C280, &s)?;
        prop_assert_eq!(word(&after, ACCESS + 8), 1);
        let want = match &c {
            Some(Chip { fault: Some((0, _)), .. }) => 0,
            Some(c) => 1 + u64::from(c.big),
            None if a.busy != [0] => return Ok(()),
            None => match a.status(0) {
                (0, 0x8000..=0xBFFF, _) => 1,
                (0, 0xC000.., _) => 2,
                _ => 0,
            },
        };
        prop_assert_eq!(after.ctx.gpr[V0], want);
    }

    #[test]
    fn func_80094C80(seed: u64, a in eeprom_answers(), block in prop_oneof![2 => 0u32..0x40, 1 => 0x3Eu32..0x42, 1 => any::<u32>()], odd in 0u32..4) {
        let _q = mq::install();
        let (_d, _) = hw::install_devices_answering(&[(hw::SI_STATUS, a.busy.clone())], &a.bytes);
        let mut s = state(seed);
        put_args(&mut s, &[QUEUE, block, DATA + odd]);
        let after = run("func_80094C80", libultra::func_80094C80, &s)?;
        prop_assert_eq!(word(&after, ACCESS + 8), 1);
        if a.busy == [0] {
            let got = a.block(block as u8);
            prop_assert_eq!(after.ctx.gpr[V0], got.err().unwrap_or(0));
            prop_assert_eq!(bytes(&after, DATA + odd, 8), got.map_or(bytes(&s, DATA + odd, 8), |b| b[8..16].to_vec()));
        }
    }

    #[test]
    fn func_80094ED0(seed: u64, a in eeprom_answers(), block in prop_oneof![2 => 0u32..0x40, 1 => 0x3Eu32..0x42, 1 => any::<u32>()], odd in 0u32..4) {
        let _q = mq::install();
        let (_d, _) = hw::install_devices_answering(&[(hw::SI_STATUS, a.busy.clone())], &a.bytes);
        let mut s = state(seed);
        put_args(&mut s, &[QUEUE, block, DATA + odd]);
        let after = run("func_80094ED0", libultra::func_80094ED0, &s)?;
        prop_assert_eq!(word(&after, ACCESS + 8), 1);
        if a.busy == [0] {
            prop_assert_eq!(after.ctx.gpr[V0], a.block(block as u8).err().unwrap_or(0));
        }
    }

    /// Blocks after each other, from an EEPROM.
    #[test]
    fn func_8008C100(seed: u64, c in chip(), block in prop_oneof![1 => 0u32..0x40, 1 => 0x3Cu32..0x44, 1 => any::<u32>()], many in prop_oneof![5 => 0i32..0x50, 1 => -9i32..1]) {
        let _q = mq::install();
        let (_d, model) = hw::install_devices(&[(hw::SI_STATUS, vec![0])]);
        let e = made(&c);
        model.borrow_mut().has_eeprom(e.clone());
        let mut s = state(seed);
        put_args(&mut s, &[QUEUE, block, DATA, many as u32]);
        let after = run("func_8008C100", libultra::func_8008C100, &s)?;
        let blocks = (many.max(0) as u32).div_ceil(8);
        let all = (0..blocks).map(|k| (block + k) as u8 as usize);
        let within = |b: &usize| c.big || *b < 0x40;
        if c.fault.is_none() {
            let good: Vec<usize> = all.clone().take_while(within).collect();
            let want: Vec<u8> = good.iter().flat_map(|b| e.bytes[8 * b..8 * b + 8].to_vec()).collect();
            prop_assert_eq!(after.ctx.gpr[V0], if good.len() < all.count() { u64::MAX } else { 0 });
            prop_assert_eq!(bytes(&after, DATA, want.len() as u32), want.clone());
            prop_assert_eq!(bytes(&after, DATA + want.len() as u32, 16), bytes(&s, DATA + want.len() as u32, 16));
        } else {
            prop_assert!([0, 4, 8, u64::MAX].contains(&after.ctx.gpr[V0]));
        }
        prop_assert_eq!(model.borrow().eeprom.as_ref().map_or(e.bytes.clone(), |x| x.bytes.clone()), e.bytes);
    }

    /// Blocks after each other, to an EEPROM, each with its time.
    #[test]
    fn func_8008C190(seed: u64, c in chip(), count: u32, block in prop_oneof![1 => 0u32..0x40, 1 => 0x3Cu32..0x44, 1 => any::<u32>()], many in prop_oneof![5 => 0i32..0x50, 1 => -9i32..1], later in prop::option::of(0x9_0000u64..0x90_0000)) {
        let _q = mq::install();
        let _c = hw::install_count(vec![count, count.wrapping_add(0x9_0000)]);
        let (_f, compared) = hw::install_compare(true);
        let (_d, model) = hw::install_devices(&[(hw::SI_STATUS, vec![0])]);
        let e = made(&c);
        model.borrow_mut().has_eeprom(e.clone());
        let mut s = state(seed);
        // (Another timer may be waiting, for later than this one.)
        let blocks = (many.max(0) as u32).div_ceil(8);
        let later = later.map(|x| Timer { left: x + 0x9_0000 * u64::from(blocks), again: 0, room: Some(4), message: 1 });
        put_timers(&mut s, later.as_slice());
        put_args(&mut s, &[QUEUE, block, DATA, many as u32]);
        let after = run("func_8008C190", libultra::func_8008C190, &s)?;
        let left = model.borrow().eeprom.clone().unwrap_or(e.clone());
        if c.fault.is_none() {
            let all: Vec<u8> = (0..blocks).map(|k| (block + k) as u8).collect();
            let good: Vec<u8> = all.iter().copied().take_while(|&b| c.big || b < 0x40).collect();
            prop_assert_eq!(after.ctx.gpr[V0], if good.len() < all.len() { u64::MAX } else { 0 });
            prop_assert_eq!(&left.written, &good);
            for (k, &b) in (0..).zip(&good) {
                prop_assert_eq!(&left.bytes[8 * usize::from(b)..][..8], &bytes(&s, DATA + 8 * k, 8)[..]);
            }
        }
        // Each block's 12 ms.
        prop_assert_eq!(compared.borrow().len(), left.written.len());
        prop_assert_eq!(compared.borrow().first().copied(), left.written.first().map(|_| count.wrapping_add(0x8_9544)));
        prop_assert_eq!(list(&after).len(), usize::from(later.is_some()));
        prop_assert_eq!(word(&after, EEPROM_QUEUE + 8), 0);
        if !left.written.is_empty() {
            prop_assert_eq!(word(&after, EEPROM_TIMER + 0x18), EEPROM_QUEUE);
        }
    }
}

/// The controllers' answers: 8 bytes each, of these the error, the kind and the state; and an interface now
/// and then busy.
fn pad_answers() -> BoxedStrategy<Answers> {
    let state = prop_oneof![2 => prop::array::uniform7(prop_oneof![Just(4u8), Just(5u8)]), 2 => prop::array::uniform7(0u8..8), 1 => prop::array::uniform7(any::<u8>())];
    let one = (prop::array::uniform32(any::<[u8; 2]>()), prop::array::uniform7(prop_oneof![4 => 0u8..0x40, 1 => any::<u8>()]), state).prop_map(|(b, wrong, state)| {
        let mut b: [u8; 64] = b.as_flattened().try_into().unwrap();
        for k in 0..7 {
            (b[8 * k + 2], b[8 * k + 6]) = (wrong[k], state[k]);
        }
        b
    });
    (prop::collection::vec(one, 1..5), prop_oneof![6 => Just(vec![0u32]), 1 => prop::collection::vec(0u32..4, 1..6)]).prop_map(|(bytes, busy)| Answers { bytes, busy }).boxed()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2048))]

    #[test]
    fn func_80096790(seed: u64, a in pad_answers(), many in 0u8..5) {
        let _q = mq::install();
        let (_d, model) = hw::install_devices_answering(&[(hw::SI_STATUS, a.busy.clone())], &a.bytes);
        let mut s = state(seed);
        wb(&mut s, PADS, many);
        put_args(&mut s, &[QUEUE, DATA]);
        let after = run("func_80096790", libultra::func_80096790, &s)?;
        prop_assert_eq!(word(&after, ACCESS + 8), 1);
        if a.busy == [0] {
            // A pad's error and state; one that isn't well heard keeps what the stack held, or was heard before.
            let pad = |b: &[u8; 64], k: usize| (b[8 * k + 2] & 0xC0, b[8 * k + 6]);
            let mut heard: Vec<u8> = (0..4).map(|k| byte(&s, SP_AT - 0x40 + 0x26 + 4 * k)).collect();
            let mut times = 0;
            let bits = loop {
                let b = &a.bytes[times % a.bytes.len()];
                times += 1;
                for k in 0..usize::from(many) {
                    if pad(b, k).0 == 0 {
                        heard[k] = pad(b, k).1;
                    }
                }
                if times == 3 || heard[..many.into()].iter().all(|x| x & 4 != 0) {
                    break (0..usize::from(many)).filter(|&k| pad(b, k).0 == 0 && heard[k] & 1 != 0).map(|k| 1u8 << k).sum::<u8>();
                }
            };
            prop_assert_eq!((byte(&after, DATA), after.ctx.gpr[V0]), (bits, 0));
            prop_assert_eq!(model.borrow().writes.len(), 4 * times);
        }
    }

    /// The controllers are looked for, once, half a second after the start.
    #[test]
    fn func_80089870(seed: u64, a in pad_answers(), before in prop_oneof![1 => Just(1u32), 1 => any::<u32>(), 6 => Just(0u32)], (time, since, count) in (prop_oneof![3 => 0u64..0x180_0000, 1 => 0x165_9000u64..0x166_0000, 1 => 0xFFFF_0000u64..0x1_0165_0000, 1 => any::<u64>()], any::<u32>(), prop_oneof![1 => 0u32..0x200, 1 => 0u32..0x180_0000, 1 => any::<u32>()]), later in prop::option::of(0x166_0000u64..0x200_0000)) {
        let _q = mq::install();
        let count = since.wrapping_add(count);
        let _c = hw::install_count(vec![count, count.wrapping_add(0x40)]);
        let (_f, compared) = hw::install_compare(true);
        let (_d, model) = hw::install_devices_answering(&[(hw::SI_STATUS, a.busy.clone())], &a.bytes);
        let mut s = state(seed);
        wr(&mut s, 0x800A_69B0, before);
        wl(&mut s, 0x8014_C510, time);
        wr(&mut s, 0x8014_C518, since);
        let later = later.map(|left| Timer { left, again: 0, room: Some(4), message: 1 });
        put_timers(&mut s, later.as_slice());
        put_args(&mut s, &[QUEUE, DATA, DATA + 4]);
        let after = run("func_80089870", libultra::func_80089870, &s)?;
        if before != 0 {
            prop_assert_eq!((after.ctx.gpr[V0], word(&after, QUEUE + 8)), (0, MESSAGES));
            prop_assert!(model.borrow().writes.is_empty());
            return Ok(());
        }
        let now = time.wrapping_add(u64::from(count.wrapping_sub(since)));
        // (The first asks for the counter's interrupt with what is left.)
        let asked = if now < 0x165_A0BC { vec![count.wrapping_add(0x40).wrapping_add(0x165_A0BC - now as u32)] } else { vec![] };
        prop_assert_eq!(&*compared.borrow(), &asked);
        prop_assert_eq!([word(&after, 0x800A_69B0), u32::from(byte(&after, PADS)), u32::from(byte(&after, LAST)), word(&after, ACCESS_MADE)], [1, 4, 0, 1]);
        for (queue, held, buffer) in [(ACCESS, 1, 0x8014_C3B0), (EEPROM_QUEUE, 0, 0x8014_9CF0)] {
            prop_assert_eq!([8, 0xC, 0x10, 0x14].map(|off| word(&after, queue + off)), [held, 0, 1, buffer]);
        }
        prop_assert_eq!(list(&after).len(), usize::from(later.is_some()));
        if a.busy == [0] {
            let b = &a.bytes[0];
            let there: u8 = (0..4).filter(|k| b[8 * k + 2] & 0xC0 == 0).map(|k| 1 << k).sum();
            prop_assert_eq!((byte(&after, DATA), after.ctx.gpr[V0]), (there, 0));
            for k in 0..4 {
                let (at, b) = (DATA + 4 + 4 * k as u32, &b[8 * k..8 * k + 8]);
                prop_assert_eq!(byte(&after, at + 3), (b[2] & 0xC0) >> 4);
                if b[2] & 0xC0 == 0 {
                    prop_assert_eq!(bytes(&after, at, 3), vec![b[5], b[4], b[6]]);
                }
            }
        }
    }
}
