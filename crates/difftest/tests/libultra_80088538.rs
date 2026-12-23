//! libaudio (game::libultra): a frame's commands (func_80088538, `alAudioFrame` by
//! shape) and the sound player's events (func_80088B20, func_80089610..func_80089790).
//! Recompiled C vs Rust. The functions alAudioFrame reaches through pointers are one
//! double (func_800827C0, a stand-in listed in doubles.txt), told apart by its
//! arguments; `osSetIntMask` is the contract double of `difftest::hw`. A model of the
//! clients' times, the commands and the event queue beside.

// Tests are named after the functions (func_80088538), capitals included.
#![allow(non_snake_case)]

use difftest::rom::baserom;
use difftest::{compare, hw, State};
use game::libultra;
use game::recomp::{lw, reg::*, RecompFn};
use oracle::doubles;
use proptest::prelude::*;

fn run(name: &str, port: RecompFn, s: &State) -> Result<State, TestCaseError> {
    compare(name, port, s).map_err(|d| TestCaseError::fail(d.to_string()))
}

fn word(s: &State, a: u32) -> u32 {
    s.rdram.as_words()[((a - 0x8000_0000) / 4) as usize]
}

fn sext(v: u32) -> u64 {
    v as i32 as i64 as u64
}

fn wr(s: &mut State, a: u32, v: u32) {
    s.rdram.mem().write_u32(a, v);
}

const SP_AT: u32 = 0x803F_0000;

/// The data segment as the ROM has it.
fn load_data(s: &mut State) {
    let rom = baserom();
    let mut m = s.rdram.mem();
    for va in (0x8009_8000u32..0x800A_E8B0).step_by(4) {
        let o = (va - 0x8000_0400 + 0x1000) as usize;
        m.write_u32(va, u32::from_be_bytes(rom[o..o + 4].try_into().unwrap()));
    }
}

fn state(seed: u64) -> State {
    let mut s = State::new();
    s.randomise_registers(seed);
    s.ctx.gpr[SP] = sext(SP_AT);
    s.ctx.status_reg = 0x2000_FF01;
    load_data(&mut s);
    s.randomise_memory(seed ^ 0x8538, SP_AT - 0x200, 0x240);
    s
}

// ---- func_80088538 ----

const DRIVER: u32 = 0x8030_0000;
const OUTPUT: u32 = 0x8030_0100;
const CLIENTS: u32 = 0x8030_0200;
const VOICES: u32 = 0x8030_0400;
const COMMANDS: u32 = 0x8031_0000;
const COUNT: u32 = 0x8030_0800;
const BUFFER: u32 = 0x0012_3450;
const ANY: u32 = 0x8008_27C0;

#[derive(Clone, Debug)]
struct Sound {
    seed: u64,
    /// The samples made so far; the clients' times from there.
    now: u32,
    clients: Vec<i32>,
    /// The microseconds the clients' functions return, one after the other.
    later: Vec<u32>,
    samples: i32,
    most: u32,
    rate: u32,
    /// How many commands the output makes, one after the other.
    commands: Vec<u32>,
    lame: usize,
}

fn sound() -> BoxedStrategy<Sound> {
    (
        (any::<u64>(), prop_oneof![1 => Just(0u32), 2 => 0u32..1_000_000, 1 => 0x7FFF_FF00u32..0x8000_0100]),
        prop::collection::vec(prop_oneof![4 => 0i32..2000, 1 => -50i32..50, 1 => 0i32..100_000], 0..5),
        prop::collection::vec(1000u32..60_000, 1..5),
        (prop_oneof![4 => 1i32..2000, 1 => (1i32..9).prop_map(|k| 160 * k), 1 => -3i32..2], prop_oneof![1 => Just(160u32), 2 => 100u32..500], 8000u32..44_100),
        (prop::collection::vec(0u32..6, 1..4), 0usize..4),
    )
        .prop_map(|((seed, now), clients, later, (samples, most, rate), (commands, lame))| Sound { seed, now, clients, later, samples, most, rate, commands, lame })
        .boxed()
}

fn put_sound(c: &Sound) -> State {
    let mut s = state(c.seed);
    s.randomise_memory(c.seed ^ 0x8539, DRIVER, 0x900);
    wr(&mut s, 0x800A_6990, DRIVER);
    wr(&mut s, DRIVER, if c.clients.is_empty() { 0 } else { CLIENTS });
    for (off, v) in [(0x20, c.now), (0x38, OUTPUT), (0x44, c.rate), (0x48, c.most)] {
        wr(&mut s, DRIVER + off, v);
    }
    for (k, &t) in (0..).zip(&c.clients) {
        let at = CLIENTS + 0x20 * k;
        wr(&mut s, at, if k + 1 < c.clients.len() as u32 { at + 0x20 } else { 0 });
        wr(&mut s, at + 8, ANY);
        wr(&mut s, at + 0x10, c.now.wrapping_add(t as u32));
    }
    (wr(&mut s, OUTPUT + 4, ANY), wr(&mut s, OUTPUT + 8, ANY));
    // The voices that ended, and the free ones.
    let (lame, free) = (DRIVER + 0x14, DRIVER + 4);
    wr(&mut s, lame, if c.lame == 0 { 0 } else { VOICES });
    for k in 0..c.lame as u32 {
        let at = VOICES + 0x40 * k;
        wr(&mut s, at, if k + 1 < c.lame as u32 { at + 0x40 } else { 0 });
        wr(&mut s, at + 4, if k == 0 { lame } else { at - 0x40 });
    }
    wr(&mut s, free, 0);
    for (r, v) in [(A0, COMMANDS), (A1, COUNT), (A2, BUFFER), (A3, c.samples as u32)] {
        s.ctx.gpr[r] = sext(v);
    }
    s
}

/// What a call through a pointer was: a client's function, the output's two.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Call {
    /// The client, the driver's time then.
    Client(u32, u32),
    To(u32),
    /// How many samples, from when, where the commands go.
    Make(u32, u32, u32),
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(4096))]

    #[test]
    fn func_80088538(c in sound()) {
        let calls = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let (log, later, commands) = (calls.clone(), c.later.clone(), c.commands.clone());
        let _any = doubles::install("func_800827C0", move |m, ctx| {
            let mut log = log.borrow_mut();
            if doubles::calls_in_run("func_800827C0") == 1 {
                log.clear();
            }
            let g = &ctx.gpr;
            let (what, answer) = if g[A0] != sext(OUTPUT) {
                let k = log.iter().filter(|c| matches!(c, Call::Client(..))).count();
                (Call::Client(g[A0] as u32, m.read_u32(DRIVER + 0x1C)), Some(later[k % later.len()]))
            } else if g[A1] == 6 {
                (Call::To(g[A2] as u32), None)
            } else {
                let k = log.iter().filter(|c| matches!(c, Call::Make(..))).count();
                let from = lw(m, g[SP], 0x10) as u32;
                (Call::Make(g[A2] as u32, g[A3] as u32, from), Some(from + 8 * commands[k % commands.len()]))
            };
            log.push(what);
            doubles::clobber_caller_saved(ctx, &[]);
            if let Some(x) = answer {
                ctx.gpr[V0] = sext(x);
            }
        });
        let s = put_sound(&c);
        let after = run("func_80088538", libultra::func_80088538, &s)?;
        if c.clients.is_empty() {
            prop_assert_eq!((after.ctx.gpr[V0], word(&after, COUNT)), (sext(COMMANDS), 0));
            prop_assert!(calls.borrow().is_empty());
            return Ok(());
        }
        // The clients whose time comes, the soonest first (the first of two).
        let mut want = vec![];
        let mut times: Vec<i32> = c.clients.clone();
        let mut calls_made = 0;
        loop {
            let (k, &t) = times.iter().enumerate().min_by_key(|(_, t)| **t).unwrap();
            if t >= c.samples {
                prop_assert_eq!(word(&after, DRIVER + 0x1C), c.now.wrapping_add(t as u32) & !0xF);
                break;
            }
            want.push(Call::Client(CLIENTS + 0x20 * k as u32, c.now.wrapping_add(t as u32) & !0xF));
            let micros = c.later[calls_made % c.later.len()];
            calls_made += 1;
            times[k] += (f64::from(micros as f32 * c.rate as f32) / 1_000_000.0 + 0.5) as f32 as i32;
        }
        for (k, &t) in (0..).zip(&times) {
            prop_assert_eq!(word(&after, CLIENTS + 0x20 * k + 0x10), c.now.wrapping_add(t as u32));
        }
        let (mut left, mut to, mut now, mut buffer, mut made) = (c.samples, COMMANDS, c.now, BUFFER, 0);
        while left > 0 {
            let many = left.min(c.most as i32);
            want.extend([Call::To(buffer), Call::Make(many as u32, now, to + 8)]);
            prop_assert_eq!([word(&after, to), word(&after, to + 4)], [0x0700_0000, 0]);
            to += 8 + 8 * c.commands[made % c.commands.len()];
            made += 1;
            left -= many;
            now = now.wrapping_add(many as u32);
            buffer += 4 * many as u32;
        }
        prop_assert_eq!(&*calls.borrow(), &want);
        prop_assert_eq!((after.ctx.gpr[V0], word(&after, COUNT)), (sext(to), (to - COMMANDS) / 8));
        prop_assert_eq!([word(&after, DRIVER + 0x20), word(&after, DRIVER + 0x14)], [now, 0]);
    }
}

// ---- the sound player's events ----

const PLAYER: u32 = 0x8030_0000;
const RECORDS: u32 = 0x8030_1000;
const FREE: u32 = 0x8030_2000;
const ITEMS: u32 = 0x8030_3000;

#[derive(Clone, Debug)]
struct Event {
    seed: u64,
    sound: u32,
    state: u32,
    value: u32,
    free: bool,
    waiting: usize,
}

fn event() -> BoxedStrategy<Event> {
    (any::<u64>(), prop_oneof![5 => 0u32..12, 1 => (-3i32..0).prop_map(|x| x as u32)], prop_oneof![1 => Just(0u32), 1 => 0u32..4], any::<u32>(), prop::bool::weighted(0.9), 0usize..4)
        .prop_map(|(seed, sound, state, value, free, waiting)| Event { seed, sound, state, value, free, waiting })
        .boxed()
}

/// The event `kind` of `port`: what the queue's first item (12 bytes from its `+0xC`) has;
/// `value`: a word and the bits of it that count.
fn sent(name: &str, port: RecompFn, c: &Event, kind: u16, value: (u32, u32), sends: bool) -> Result<(), TestCaseError> {
    let (_d, _) = hw::install_int_mask(0x3F);
    let mut s = state(c.seed);
    s.randomise_memory(c.seed ^ 0x9610, PLAYER, 0x80);
    s.randomise_memory(c.seed ^ 0x9611, FREE, 0x20);
    let q = PLAYER + 0x14;
    wr(&mut s, PLAYER + 0x3C, c.sound);
    wr(&mut s, PLAYER + 0x40, RECORDS);
    let record = RECORDS.wrapping_add(c.sound.wrapping_mul(0x30));
    wr(&mut s, record + 0x28, c.state);
    for (off, v) in [(0, if c.free { FREE } else { 0 }), (4, 0), (8, if c.waiting == 0 { 0 } else { ITEMS }), (0xC, 0)] {
        wr(&mut s, q + off, v);
    }
    (wr(&mut s, FREE, 0), wr(&mut s, FREE + 4, q));
    for k in 0..c.waiting as u32 {
        let at = ITEMS + 0x20 * k;
        wr(&mut s, at, if k + 1 < c.waiting as u32 { at + 0x20 } else { 0 });
        wr(&mut s, at + 4, if k == 0 { q + 8 } else { at - 0x20 });
        wr(&mut s, at + 8, 1 + k);
    }
    (s.ctx.gpr[A0], s.ctx.gpr[A1]) = (sext(PLAYER), sext(c.value));
    let after = run(name, port, &s)?;
    if !sends || !c.free {
        prop_assert_eq!(word(&after, q + 8), word(&s, q + 8));
        prop_assert_eq!(word(&after, q), word(&s, q));
        return Ok(());
    }
    // (At once: before all that waits.)
    prop_assert_eq!([word(&after, q), word(&after, q + 8), word(&after, FREE + 8)], [0, FREE, 0]);
    prop_assert_eq!([word(&after, FREE + 0xC) >> 16, word(&after, FREE + 0x10)], [u32::from(kind), record]);
    prop_assert_eq!(word(&after, FREE + 0x14) & value.1, value.0 & value.1);
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1024))]

    #[test]
    fn func_80088B20(c in event()) {
        sent("func_80088B20", libultra::func_80088B20, &c, 1, (0, 0), true)?;
    }

    #[test]
    fn func_80089610(c in event()) {
        sent("func_80089610", libultra::func_80089610, &c, 8, (c.value << 24, 0xFF << 24), true)?;
    }

    #[test]
    fn func_80089670(c in event()) {
        sent("func_80089670", libultra::func_80089670, &c, 3, (c.value << 16, 0xFFFF << 16), true)?;
    }

    #[test]
    fn func_800896D0(c in event()) {
        sent("func_800896D0", libultra::func_800896D0, &c, 4, (c.value, u32::MAX), true)?;
    }

    #[test]
    fn func_80089730(c in event()) {
        sent("func_80089730", libultra::func_80089730, &c, 2, (c.value << 24, 0xFF << 24), true)?;
    }

    #[test]
    fn func_80089790(c in event()) {
        sent("func_80089790", libultra::func_80089790, &c, 0, (0, 0), c.state == 0)?;
    }
}
