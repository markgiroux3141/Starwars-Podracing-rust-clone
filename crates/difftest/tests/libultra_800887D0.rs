//! Libaudio's synthesizer (game::libultra): made (func_800887D0, func_800880AC), its voices given, changed and
//! taken back (func_8008FF98 .. func_80090450), the player of sounds that has them (func_80088BFC); and two of
//! the exceptions' pieces, the way in (func_8008CB00) and a message sent (func_8008D044). Recompiled C vs Rust.
//! The functions the filters are given are one double (func_800827C0, a stand-in listed in doubles.txt), as is
//! the exceptions' handler (func_8008CB10, which has no generated C); `osSetIntMask` is its contract double.
//! The tables are baserom.z64's (read at test time).

// Tests are named after the functions (func_800887D0), capitals included.
#![allow(non_snake_case)]

use difftest::rom::baserom;
use difftest::{compare, hw, State};
use game::libultra;
use game::recomp::{reg::*, RecompFn};
use oracle::doubles::{self, Installed};
use proptest::prelude::*;
use std::cell::RefCell;
use std::rc::Rc;

fn run(name: &str, port: RecompFn, s: &State) -> Result<State, TestCaseError> {
    compare(name, port, s).map_err(|d| TestCaseError::fail(d.to_string()))
}

fn word(s: &State, a: u32) -> u32 {
    s.rdram.as_words()[((a - 0x8000_0000) / 4) as usize]
}

fn half(s: &State, a: u32) -> u16 {
    let w = word(s, a & !3);
    (if a & 2 == 0 { w >> 16 } else { w }) as u16
}

fn byte(s: &State, a: u32) -> u8 {
    (word(s, a & !3) >> (24 - 8 * (a & 3))) as u8
}

fn sext(v: u32) -> u64 {
    v as i32 as i64 as u64
}

fn wr(s: &mut State, a: u32, v: u32) {
    s.rdram.mem().write_u32(a, v);
}

fn wh(s: &mut State, a: u32, v: u16) {
    s.rdram.mem().write_u16(a, v);
}

fn wb(s: &mut State, a: u32, v: u8) {
    s.rdram.mem().write_u8(a, v);
}

const ANY: u32 = 0x8008_27C0;
const SP_AT: u32 = 0x803F_0000;
/// The word that says which synthesizer there is.
const THE_SYNTH: u32 = 0x800A_6990;
const SYNTH: u32 = 0x8030_0000;
const CONFIG: u32 = 0x8030_0200;
const HEAP: u32 = 0x8030_0300;
/// The changes, the real voices and their filters, the voices.
const CHANGES: u32 = 0x8030_1000;
const REAL: u32 = 0x8030_2000;
const VOICES: u32 = 0x8030_4000;
const ROOM: u32 = 0x8032_0000;

fn state(seed: u64) -> State {
    let mut s = State::new();
    s.randomise_registers(seed);
    s.randomise_memory(seed ^ 0x87D0, SP_AT - 0x200, 0x240);
    s.ctx.gpr[SP] = sext(SP_AT);
    s.ctx.status_reg = 0x2000_FF01;
    let rom = baserom();
    let mut m = s.rdram.mem();
    for va in (0x8009_8000u32..0x800A_E8B0).step_by(4) {
        let o = (va - 0x8000_0400 + 0x1000) as usize;
        m.write_u32(va, u32::from_be_bytes(rom[o..o + 4].try_into().unwrap()));
    }
    s
}

fn args(s: &mut State, words: &[u32]) {
    for (r, &v) in (A0..).zip(words) {
        s.ctx.gpr[r] = sext(v);
    }
}

/// `{next, prev}` list from `head` through `nodes`, the last `next` 0.
fn link(s: &mut State, head: u32, nodes: &[u32]) {
    wr(s, head, nodes.first().copied().unwrap_or(0));
    for (i, &n) in nodes.iter().enumerate() {
        wr(s, n, nodes.get(i + 1).copied().unwrap_or(0));
        wr(s, n + 4, if i == 0 { head } else { nodes[i - 1] });
    }
}

fn listed(s: &State, head: u32) -> Vec<u32> {
    let mut all = vec![];
    let mut at = word(s, head);
    while at != 0 && all.len() < 100 {
        all.push(at);
        at = word(s, at);
    }
    all
}

/// The double of any function: its first three arguments at each call of the last run; `v0` is `answer`.
fn stand_in(answer: u32) -> (Installed, Rc<RefCell<Vec<[u32; 3]>>>) {
    let calls = Rc::new(RefCell::new(Vec::new()));
    let log = calls.clone();
    let double = doubles::install("func_800827C0", move |_, ctx| {
        let mut log = log.borrow_mut();
        if doubles::calls_in_run("func_800827C0") == 1 {
            log.clear();
        }
        log.push([ctx.gpr[A0], ctx.gpr[A1], ctx.gpr[A2]].map(|x| x as u32));
        doubles::clobber_caller_saved(ctx, &[]);
        ctx.gpr[RA] = 0x1234;
        ctx.gpr[V0] = sext(answer);
    });
    (double, calls)
}

fn real(k: u32) -> u32 {
    REAL + 0x100 * k
}

fn filter(k: u32) -> u32 {
    REAL + 0x1000 + 0x40 * k
}

fn change(k: u32) -> u32 {
    CHANGES + 0x20 * k
}

fn voice(k: u32) -> u32 {
    VOICES + 0x40 * k
}

/// A synthesizer: its time and rate, the changes it has left, the real voices it has given back, that are free
/// and that are taken; how long each still has to go.
#[derive(Clone, Debug)]
struct Synth {
    time: u32,
    rate: u32,
    changes: u32,
    lists: [u32; 3],
    offsets: [u32; 9],
}

fn synth() -> BoxedStrategy<Synth> {
    (any::<u32>(), prop_oneof![4 => Just(22_050u32), 1 => 1u32..100_000], prop_oneof![1 => Just(0u32), 1 => Just(1u32), 6 => 2u32..12], prop::array::uniform3(0u32..4), prop::array::uniform9(prop_oneof![3 => Just(0u32), 1 => Just(0x200u32), 1 => any::<u32>()]))
        .prop_map(|(time, rate, changes, lists, offsets)| Synth { time, rate, changes, lists, offsets })
        .boxed()
}

/// The synthesizer; the `k`th taken real voice is the `k`th voice's.
fn put_synth(s: &mut State, seed: u64, x: &Synth) -> [Vec<u32>; 3] {
    s.randomise_memory(seed ^ 0x5171, SYNTH, 0x80);
    s.randomise_memory(seed ^ 0x5172, CHANGES, 0x800);
    s.randomise_memory(seed ^ 0x5173, REAL, 0x1400);
    s.randomise_memory(seed ^ 0x5174, VOICES, 0x400);
    for k in 0..x.changes {
        wr(s, change(k), if k + 1 < x.changes { change(k + 1) } else { 0 });
    }
    for (a, v) in [(THE_SYNTH, SYNTH), (SYNTH + 0x1C, x.time), (SYNTH + 0x44, x.rate), (SYNTH + 0x2C, if x.changes == 0 { 0 } else { change(0) })] {
        wr(s, a, v);
    }
    let [back, free, taken] = x.lists;
    // The taken ones first, so that their numbers are the voices'.
    let lists = [(taken, back), (taken + back, free), (0, taken)].map(|(from, many)| (from..from + many).map(real).collect::<Vec<_>>());
    for (list, off) in lists.iter().zip([0x14, 4, 0xC]) {
        link(s, SYNTH + off, list);
    }
    for k in 0..9 {
        for (a, v) in [(real(k) + 0xC, filter(k)), (filter(k) + 8, ANY), (real(k) + 0xD8, x.offsets[k as usize]), (real(k) + 8, if k < taken { voice(k) } else { 0 }), (voice(k) + 8, if k < taken { real(k) } else { 0 })] {
            wr(s, a, v);
        }
    }
    lists
}

/// What a voice's function does: a change of the `kind` with `value` at `+0xC` (`None`: as it was), at the time the voice has come to.
fn told(name: &str, port: RecompFn, seed: u64, x: &Synth, has: bool, given: [u32; 2], kind: u16, value: Option<u32>) -> Result<(State, State), TestCaseError> {
    let mut s = state(seed);
    put_synth(&mut s, seed, &Synth { lists: [x.lists[0], x.lists[1], x.lists[2].max(1)], ..x.clone() });
    if !has {
        wr(&mut s, voice(0) + 8, 0);
    }
    args(&mut s, &[SYNTH, voice(0), given[0], given[1]]);
    let (_any, calls) = stand_in(7);
    let after = run(name, port, &s)?;
    if has && x.changes != 0 {
        prop_assert_eq!(calls.borrow().clone(), [[filter(0), 3, change(0)]]);
        prop_assert_eq!([word(&after, change(0)), word(&after, change(0) + 4), u32::from(half(&after, change(0) + 8))], [0, x.time.wrapping_add(x.offsets[0]), u32::from(kind)]);
        prop_assert_eq!(word(&after, change(0) + 0xC), value.unwrap_or(word(&s, change(0) + 0xC)));
        prop_assert_eq!(word(&after, SYNTH + 0x2C), if x.changes == 1 { 0 } else { change(1) });
    } else {
        prop_assert!(calls.borrow().is_empty());
        prop_assert_eq!((0..0x80).map(|k| word(&after, CHANGES + 4 * k)).collect::<Vec<_>>(), (0..0x80).map(|k| word(&s, CHANGES + 4 * k)).collect::<Vec<_>>());
    }
    Ok((s, after))
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1000))]

    #[test]
    fn func_800900E0(seed: u64, x in synth(), has in prop::bool::weighted(0.8), given: [u32; 2]) {
        let (s, after) = told("func_800900E0", libultra::func_800900E0, seed, &x, has, given, 0xE, Some(given[0]))?;
        if has && x.changes != 0 {
            prop_assert_eq!(half(&after, change(0) + 0xA), half(&s, voice(0) + 0x1A));
        }
    }

    #[test]
    fn func_80090170(seed: u64, x in synth(), has in prop::bool::weighted(0.8), given: [u32; 2]) {
        told("func_80090170", libultra::func_80090170, seed, &x, has, given, 0xC, Some(given[0] & 0xFF))?;
    }

    #[test]
    fn func_80090200(seed: u64, x in synth(), has in prop::bool::weighted(0.8), volume: u32, micros in 0u32..50_000_000) {
        let (_, after) = told("func_80090200", libultra::func_80090200, seed, &x, has, [volume, micros], 0xB, Some(volume as i16 as u32))?;
        if has && x.changes != 0 {
            let samples = f64::from(word(&after, change(0) + 0x10));
            let want = f64::from(micros) * f64::from(x.rate) / 1e6;
            prop_assert!(samples % 16.0 == 0.0 && (want - samples - 8.0).abs() < 9.0 + want * 1e-6, "{} {}", samples, want);
        }
    }

    #[test]
    fn func_800902A0(seed: u64, x in synth(), has in prop::bool::weighted(0.8), given: [u32; 2]) {
        told("func_800902A0", libultra::func_800902A0, seed, &x, has, given, 7, Some(given[0]))?;
    }

    #[test]
    fn func_80090330(seed: u64, x in synth(), has in prop::bool::weighted(0.8), given: [u32; 2]) {
        told("func_80090330", libultra::func_80090330, seed, &x, has, given, 0x10, Some(given[0] & 0xFF))?;
    }

    #[test]
    fn func_800903D0(seed: u64, x in synth(), has in prop::bool::weighted(0.8), given: [u32; 2]) {
        told("func_800903D0", libultra::func_800903D0, seed, &x, has, given, 0xF, None)?;
    }

    #[test]
    fn func_80090450(seed: u64, mut x in synth(), has in prop::bool::weighted(0.8), later: bool) {
        x.offsets[0] = if later { x.offsets[0].max(1) } else { 0 };
        if later {
            let (_, after) = told("func_80090450", libultra::func_80090450, seed, &x, has, [0; 2], 0, Some(real(0)))?;
            prop_assert_eq!(word(&after, voice(0) + 8), if has && x.changes == 0 { real(0) } else { 0 });
            return Ok(());
        }
        let mut s = state(seed);
        x.lists[2] = x.lists[2].max(1);
        let [back, _, taken] = put_synth(&mut s, seed, &x);
        if !has {
            wr(&mut s, voice(0) + 8, 0);
        }
        args(&mut s, &[SYNTH, voice(0)]);
        let (_any, calls) = stand_in(7);
        let after = run("func_80090450", libultra::func_80090450, &s)?;
        prop_assert!(calls.borrow().is_empty());
        prop_assert_eq!(word(&after, voice(0) + 8), 0);
        let gone = usize::from(has);
        prop_assert_eq!(listed(&after, SYNTH + 0xC), &taken[gone..]);
        prop_assert_eq!(listed(&after, SYNTH + 0x14), [&taken[..gone], &back[..]].concat());
    }

    #[test]
    fn func_8008FF98(seed: u64, mut x in synth(), full in prop::bool::weighted(0.6), [priority, bus]: [u16; 2], unity: u8, theirs in prop::array::uniform4(prop_oneof![2 => Just(0u16), 1 => any::<u16>()])) {
        let mut s = state(seed);
        // (The first change isn't looked at.)
        x.changes = x.changes.max(1);
        if full {
            (x.lists[0], x.lists[1]) = (0, 0);
        }
        let [back, free, taken] = put_synth(&mut s, seed, &x);
        for (k, p) in (0..).zip(theirs) {
            wh(&mut s, voice(k) + 0x16, p);
        }
        (wh(&mut s, CONFIG, priority), wh(&mut s, CONFIG + 2, bus), wb(&mut s, CONFIG + 4, unity));
        let new = voice(9);
        args(&mut s, &[SYNTH, new, CONFIG]);
        let (_any, calls) = stand_in(7);
        let after = run("func_8008FF98", libultra::func_8008FF98, &s)?;
        let whose = word(&after, new + 8);
        prop_assert_eq!(after.ctx.gpr[V0], u64::from(whose != 0));
        prop_assert_eq!([half(&after, new + 0x14), half(&after, new + 0x16), half(&after, new + 0x18), half(&after, new + 0x1A), word(&after, new + 0xC) as u16], [0, priority, bus, u16::from(unity), 0]);
        // One given back, else a free one, else the least of the taken that isn't more than this.
        let least = (0..taken.len()).rev().filter(|&k| theirs[k] as i16 <= priority as i16 && x.offsets[k] == 0).min_by_key(|&k| theirs[k] as i16);
        if let Some(&first) = back.first().or(free.first()) {
            prop_assert_eq!((whose, word(&after, first + 8), word(&after, first + 0xD8)), (first, new, 0));
            prop_assert!(calls.borrow().is_empty());
        } else if let Some(k) = least {
            let (r, filter) = (real(k as u32), filter(k as u32));
            prop_assert_eq!((whose, word(&after, r + 8), word(&after, r + 0xD8), word(&after, voice(k as u32) + 8)), (r, new, 0x200, 0));
            prop_assert_eq!(&*calls.borrow(), &[[filter, 3, change(0)], [filter, 3, change(1)]][..x.changes.min(2) as usize]);
            prop_assert_eq!((word(&after, change(0) + 4), half(&after, change(0) + 8), word(&after, change(0) + 0xC), word(&after, change(0) + 0x10)), (x.time, 0xB, 0, 0x1C0));
            if x.changes > 1 {
                prop_assert_eq!((word(&after, change(1)), word(&after, change(1) + 4), half(&after, change(1) + 8)), (0, x.time.wrapping_add(0x200), 0xF));
            }
        } else {
            prop_assert_eq!(whose, 0);
        }
    }

    #[test]
    fn func_8008CB00(seed: u64) {
        let s = state(seed);
        let double = doubles::install("func_8008CB10", |_, ctx| ctx.gpr[K0] += 1);
        let after = run("func_8008CB00", libultra::func_8008CB00, &s)?;
        prop_assert_eq!(after.ctx.gpr[K0], sext(0x8008_CB11));
        drop(double);
    }

    /// The way back is the double of any function, which leaves all as it is here. (`odd`: numbers a queue never has.)
    #[test]
    fn func_8008D044(seed: u64, event in 0u32..16, there in prop::bool::weighted(0.9), (count, held) in (0u32..5).prop_flat_map(|n| (Just(n), 0..n + 2)), first: u32, message: u32, odd in prop::option::weighted(0.2, any::<bool>()), waiting in prop::collection::vec(0i32..200, 0..3), ready in prop::collection::vec(0i32..200, 0..3)) {
        let (queue, table, messages, threads, tail, running) = (0x8030_0000, 0x8014_9D00 + 8 * event, 0x8030_0100, 0x8030_0200, 0x800A_7BB0, 0x800A_7BB8);
        let first = if count == 0 { first } else { first % count };
        let (count, held, first) = match odd {
            None => (count, held, first),
            Some(true) => (count.max(1), u32::MAX, first + 1),
            Some(false) => (count.max(2), 1, 0x7FFF_FFFF),
        };
        let mut s = state(seed);
        s.randomise_memory(seed ^ 0xD044, queue, 0x400);
        // Each list by priority, the highest first; the tail's -1.
        let mut put = |head: u32, from: u32, mut them: Vec<i32>| {
            them.sort_by(|a, b| b.cmp(a));
            let nodes: Vec<u32> = (0..them.len() as u32).map(|k| threads + 0x20 * (from + k)).collect();
            wr(&mut s, head, nodes.first().copied().unwrap_or(tail));
            for (k, &n) in nodes.iter().enumerate() {
                (wr(&mut s, n, nodes.get(k + 1).copied().unwrap_or(tail)), wr(&mut s, n + 4, them[k] as u32));
            }
            nodes
        };
        let waiters = put(queue, 0, waiting);
        let runs = put(running, 4, ready);
        for (a, v) in [(tail, 0), (tail + 4, u32::MAX), (table, if there { queue } else { 0 }), (table + 4, message), (queue + 8, held), (queue + 0xC, first), (queue + 0x10, count), (queue + 0x14, messages)] {
            wr(&mut s, a, v);
        }
        args(&mut s, &[8 * event]);
        s.ctx.gpr[RA] = sext(ANY);
        let _back = doubles::install("func_800827C0", |_, _| {});
        let after = run("func_8008D044", libultra::func_8008D044, &s)?;
        prop_assert_eq!(after.ctx.gpr[S2], sext(ANY));
        let sent = there && (held as i32) < count as i32;
        prop_assert_eq!(word(&after, queue + 8), held.wrapping_add(u32::from(sent)));
        if sent {
            prop_assert_eq!(word(&after, messages.wrapping_add_signed(4 * (first.wrapping_add(held) as i32 % count as i32))), message);
        }
        if sent && !waiters.is_empty() {
            prop_assert_eq!([word(&after, queue), word(&after, waiters[0] + 8)], [waiters.get(1).copied().unwrap_or(tail), running]);
            let mut now = listed(&after, running);
            prop_assert_eq!(now.pop(), Some(tail));
            prop_assert_eq!(now.len(), runs.len() + 1);
            prop_assert!(now.contains(&waiters[0]) && now.windows(2).all(|w| word(&after, w[0] + 4) as i32 >= word(&after, w[1] + 4) as i32));
        } else {
            prop_assert_eq!([word(&after, queue), word(&after, running)], [word(&s, queue), word(&s, running)]);
        }
    }
}

/// A synthesizer's config, the heap all zeros (the C's `alHeapInit`) or not.
#[derive(Clone, Debug)]
struct Config {
    seed: u64,
    voices: i32,
    changes: i32,
    effect: u8,
    rate: u32,
    clean: bool,
}

fn config() -> BoxedStrategy<Config> {
    (any::<u64>(), prop_oneof![1 => Just(0i32), 6 => 1i32..5], prop_oneof![1 => -1i32..1, 5 => 1i32..20], 0u8..6, prop_oneof![Just(22_050u32), any::<u32>()], any::<bool>())
        .prop_map(|(seed, voices, changes, effect, rate, clean)| Config { seed, voices, changes, effect, rate, clean })
        .boxed()
}

fn put_config(c: &Config) -> State {
    let mut s = state(c.seed);
    s.randomise_memory(c.seed ^ 0x5171, SYNTH, 0x80);
    s.randomise_memory(c.seed ^ 0x5172, CONFIG, 0x40);
    if !c.clean {
        s.randomise_memory(c.seed ^ 0x5173, ROOM, 0x2000);
    }
    for (a, v) in [(CONFIG + 4, c.voices as u32), (CONFIG + 8, c.changes as u32), (CONFIG + 0x10, ANY), (CONFIG + 0x14, HEAP), (CONFIG + 0x18, c.rate), (HEAP, ROOM), (HEAP + 4, ROOM), (HEAP + 8, 0x4_0000)] {
        wr(&mut s, a, v);
    }
    wb(&mut s, CONFIG + 0x1C, c.effect);
    args(&mut s, &[SYNTH, CONFIG]);
    s
}

/// The synthesizer is whole: its voices' filters one after the other, and the buses.
fn whole(after: &State, c: &Config, makers: &[[u32; 3]]) -> Result<(), TestCaseError> {
    // (Without voices the buses have no room for a source: the main one's is written over the next thing.)
    if c.voices == 0 {
        return Ok(());
    }
    let at = |off: u32| word(after, SYNTH + off);
    prop_assert_eq!([0, 0x1C, 0x20, 0x24, 0x28, 0x3C, 0x40, 0x44, 0x48].map(at), [0, 0, 0, ANY, HEAP, c.voices as u32, 1, c.rate, 0xA0]);
    let [main, effects, output] = [0x30, 0x34, 0x38].map(at);
    prop_assert_eq!([word(after, output), word(after, output + 4)], [main, 0x8008_FA94]);
    prop_assert_eq!([word(after, main + 4), word(after, effects + 4)], [0x8008_DD80, 0x8008_F980]);
    // The main bus has the effect or the bus itself.
    prop_assert_eq!([word(after, main + 0x14), word(after, word(after, main + 0x1C))], [1, if c.effect == 0 { effects } else { effects + 0x20 }]);
    if c.effect != 0 {
        prop_assert_eq!([word(after, effects + 0x20), word(after, effects + 0x24)], [effects, 0x8009_63CC]);
    }
    let voices = listed(after, SYNTH + 4);
    prop_assert_eq!(voices.len() as i32, c.voices.max(0));
    prop_assert_eq!(word(after, effects + 0x14), voices.len() as u32);
    for (k, &v) in voices.iter().rev().enumerate() {
        prop_assert_eq!(v, voices[voices.len() - 1] + 0xDC * k as u32);
        prop_assert_eq!([word(after, v + 8), word(after, v + 0xC)], [0, v + 0x8C]);
        prop_assert_eq!([0x14, 0x5C, 0x90].map(|off| word(after, v + off)), [0x8008_E54C, 0x8008_EADC, 0x8008_F3FC]);
        prop_assert_eq!([word(after, v + 0x58), word(after, v + 0x8C)], [v + 0x10, v + 0x58]);
        prop_assert_eq!(word(after, word(after, effects + 0x1C) + 4 * k as u32), v + 0x8C);
        prop_assert_eq!(makers[k][0], v + 0x44);
    }
    let changes = listed(after, SYNTH + 0x2C);
    prop_assert_eq!(changes.len() as i32, c.changes.max(0));
    prop_assert!(changes.windows(2).all(|w| w[0] == w[1] + 0x1C));
    prop_assert_eq!([8, 0xC, 0x10, 0x14, 0x18].map(at), [0; 5]);
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1000))]

    #[test]
    fn func_800887D0(c in config()) {
        let s = put_config(&c);
        let (_any, calls) = stand_in(0x1234);
        let after = run("func_800887D0", libultra::func_800887D0, &s)?;
        let makers = calls.borrow().clone();
        whole(&after, &c, &makers)?;
    }

    #[test]
    fn func_800880AC(c in config(), there in prop::bool::weighted(0.3)) {
        let mut s = put_config(&c);
        wr(&mut s, THE_SYNTH, if there { 0x8030_0100 } else { 0 });
        let (_any, calls) = stand_in(0x1234);
        let after = run("func_800880AC", libultra::func_800880AC, &s)?;
        prop_assert_eq!(word(&after, THE_SYNTH), if there { 0x8030_0100 } else { SYNTH });
        if there {
            prop_assert!((0..0x20).all(|k| word(&after, SYNTH + 4 * k) == word(&s, SYNTH + 4 * k)));
        } else {
            let makers = calls.borrow().clone();
            whole(&after, &c, &makers)?;
        }
    }
}

const PLAYER: u32 = 0x8031_0000;
const QUEUE: u32 = PLAYER + 0x14;
const ITEMS: u32 = 0x8031_1000;
/// What the sounds play and the envelopes.
const PLAYS: u32 = 0x8031_2000;

/// A sound of the player: a voice (it begins with one), what it plays and how it is.
#[derive(Clone, Debug)]
struct Sound {
    plays: bool,
    times: [u32; 3],
    volumes: [u8; 2],
    pitch: f32,
    state: u32,
    volume: u16,
    pans: [u8; 2],
    mix: u8,
}

fn sound() -> BoxedStrategy<Sound> {
    let time = || prop_oneof![1 => Just(0u32), 6 => 1u32..200_000, 1 => 1u32..0x7FFF_FFFF];
    let decay = prop_oneof![1 => Just(u32::MAX), 4 => time()];
    let pitch = prop_oneof![1 => Just(1.0f32), 6 => 0.03f32..4.0, 1 => 1e-6f32..0.01];
    let pan = || prop::array::uniform2(prop_oneof![4 => 0u8..128, 1 => any::<u8>()]);
    ((prop::bool::weighted(0.9), time(), decay, time(), any::<[u8; 2]>(), pitch), (prop_oneof![2 => Just(0u32), 4 => Just(1u32), 1 => Just(2u32), 1 => 3u32..5], prop_oneof![4 => 0u16..0x8000, 1 => any::<u16>()], pan(), any::<u8>()))
        .prop_map(|((plays, attack, decay, release, volumes, pitch), (state, volume, pans, mix))| Sound { plays, times: [attack, decay, release], volumes, pitch, state, volume, pans, mix })
        .boxed()
}

/// An event: its kind, which sound's, its word, how long after the last.
type Event = (u16, u32, u32, u32);

fn event() -> BoxedStrategy<Event> {
    let kind = prop_oneof![4 => Just(0u16), 2 => 1u16..9, 1 => Just(5u16), 1 => prop_oneof![Just(9u16), Just(10), Just(0xFFFF), Just(0x8000)]];
    let pitch = prop_oneof![6 => (0.01f32..4.0).prop_map(f32::to_bits), 1 => Just(0u32), 1 => (0.9e-4f32..1.1e-4).prop_map(f32::to_bits), 1 => (1u32..0x7F).prop_map(|x| x << 24)];
    (kind, 0u32..3, pitch, any::<u32>(), prop_oneof![2 => Just(0u32), 1 => 1u32..10_000])
        .prop_map(|(kind, sound, pitch, value, later)| (kind, sound, if kind == 4 { pitch } else { value }, later))
        .boxed()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(4000))]

    #[test]
    fn func_80088BFC(seed: u64, x in synth(), many in 0u32..3, sounds in prop::array::uniform3(sound()), first in event(), events in prop::collection::vec(event(), 0..4), last in 1u32..100_000, free in prop_oneof![1 => 0u32..3, 5 => Just(12u32)], own in 1u32..100_000, mask in 0u32..64) {
        let _mask = hw::install_int_mask(mask);
        let mut s = state(seed);
        // Three sounds, the taken real voices theirs.
        // (To take one from another there has to be a change left, so with few there are free ones enough.)
        let x = if x.changes < 6 { Synth { lists: [3, 3, 3], ..x } } else { Synth { changes: 60, lists: [x.lists[0], x.lists[1], 3], ..x } };
        put_synth(&mut s, seed, &x);
        s.randomise_memory(seed ^ 0x8BFC, PLAYER, 0x80);
        s.randomise_memory(seed ^ 0x8BFD, ITEMS, 0x400);
        s.randomise_memory(seed ^ 0x8BFE, PLAYS, 0x200);
        for (k, d) in (0..).zip(&sounds) {
            let (at, plays, envelope) = (voice(k), PLAYS + 0x20 * k, PLAYS + 0x100 + 0x20 * k);
            // (Only some have a voice.)
            if k >= many {
                wr(&mut s, at + 8, 0);
            }
            for (a, v) in [(at + 0x1C, if d.plays { plays } else { 0 }), (at + 0x24, d.pitch.to_bits()), (at + 0x28, d.state), (plays, envelope), (envelope, d.times[0]), (envelope + 4, d.times[1]), (envelope + 8, d.times[2])] {
                wr(&mut s, a, v);
            }
            wh(&mut s, at + 0x2C, d.volume);
            for (a, v) in [(at + 0x2E, d.pans[0]), (plays + 0xC, d.pans[1]), (at + 0x2F, d.mix), (envelope + 0xC, d.volumes[0]), (envelope + 0xD, d.volumes[1])] {
                wb(&mut s, a, v);
            }
        }
        // (A decay is of a sound that plays something: the C doesn't look.)
        let known = |(kind, k, value, later): Event| (if kind == 6 && !sounds[k as usize].plays { 7 } else { kind }, k, value, later);
        let (first, events) = (known(first), events.into_iter().map(known).collect::<Vec<_>>());
        // The first event is at hand, the last is nobody's and later.
        let queued: Vec<Event> = events.iter().copied().chain([(5, 5, 0, last)]).collect();
        let nodes: Vec<u32> = (0..queued.len() as u32).map(|k| ITEMS + 0x20 * k).collect();
        link(&mut s, QUEUE + 8, &nodes);
        let empty: Vec<u32> = (0..free).map(|k| ITEMS + 0x20 * (8 + k)).collect();
        link(&mut s, QUEUE, &empty);
        for (&at, &(_, _, _, later)) in nodes.iter().zip(&queued) {
            wr(&mut s, at + 8, later);
        }
        for (at, (kind, sound, value, _)) in nodes.iter().map(|n| n + 0xC).zip(queued.iter().copied()).chain([(PLAYER + 0x28, first)]) {
            (wh(&mut s, at, kind), wr(&mut s, at + 4, voice(sound)), wr(&mut s, at + 8, value));
        }
        (wr(&mut s, PLAYER + 0x38, SYNTH), wr(&mut s, PLAYER + 0x48, own));
        args(&mut s, &[PLAYER]);
        let (_any, calls) = stand_in(7);
        let after = run("func_80088BFC", libultra::func_80088BFC, &s)?;
        let later = word(&after, PLAYER + 0x4C);
        prop_assert_eq!(after.ctx.gpr[V0], sext(later));
        prop_assert_ne!(later, 0);
        prop_assert_eq!(word(&after, PLAYER + 0x50), word(&s, PLAYER + 0x50).wrapping_add(later));
        // What the first event alone does, when the next is later and nothing else comes at once.
        let (kind, k, value, _) = first;
        let d = &sounds[k as usize];
        let at = voice(k);
        let alone = queued[0].3 != 0;
        let now = |off: u32| word(&after, at + off);
        let playing = d.state == 1;
        let kinds: Vec<u16> = calls.borrow().iter().filter(|c| c[1] == 3).map(|c| half(&after, c[2] + 8)).collect();
        let has = k < many;
        let enough = x.changes >= 6 && free > 2;
        if alone && enough {
            match kind {
                0 if d.plays && d.state == 0 && x.lists[0] + x.lists[1] > 0 && d.times[0] != 0 => {
                    prop_assert_eq!((now(0x28), &kinds[..]), (1, &[0xE, 0xC, 0xB, 7, 0x10][..]));
                    prop_assert_eq!(half(&after, at + 0x16), half(&s, at + 0x20));
                }
                0 if !d.plays || d.state != 0 => prop_assert_eq!((now(0x28), kinds.len()), (d.state, 0)),
                1 if playing && d.plays && (d.times[2] as f32 / d.pitch) >= 1.0 => prop_assert_eq!((now(0x28), kinds), (2, if has { vec![0xB] } else { vec![] })),
                1 if playing && d.plays && d.times[2] == 0 => prop_assert_eq!(now(0x28), 0),
                1 if !playing => prop_assert_eq!((now(0x28), kinds.len()), (d.state, 0)),
                2 => prop_assert_eq!((byte(&after, at + 0x2E), kinds), ((value >> 24) as u8, if playing && d.plays && has { vec![0xC] } else { vec![] })),
                3 => prop_assert_eq!((half(&after, at + 0x2C), kinds), ((value >> 16) as u16, if playing && d.plays && has { vec![0xB] } else { vec![] })),
                4 => {
                    prop_assert_eq!(now(0x24), if f64::from(f32::from_bits(value)) < 1e-4 { 1e-4f32.to_bits() } else { value });
                    prop_assert_eq!(kinds, if playing && has { vec![7] } else { vec![] });
                }
                6 if d.times[1] == u32::MAX => prop_assert!(kinds.is_empty()),
                7 => prop_assert_eq!([now(0x28), now(8)], [0, 0]),
                8 => prop_assert_eq!((byte(&after, at + 0x2F), kinds), ((value >> 24) as u8, if playing && has { vec![0x10] } else { vec![] })),
                _ => {}
            }
        }
    }
}
