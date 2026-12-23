//! Libaudio's filters (game::libultra): what brings samples, 16-bit (func_8008E074) or ADPCM
//! (func_8008E420, func_8008E54C), the resampler (func_8008E9F0, func_8008EADC), the mixer of a voice
//! (func_8008EE04, func_8008F0B4, func_8008F3FC), the buses, the output and the effects (func_8008DD80,
//! func_8008F980, func_8008FA94, func_800963CC), and a loader made (func_8008D684). Recompiled C vs Rust;
//! what the commands of the first two do is played out on a model of the RSP's memory. The functions
//! the filters are given are one double (func_800827C0, a stand-in listed in doubles.txt), told apart by its
//! arguments; the tables are baserom.z64's (read at test time).

// Tests are named after the functions (func_8008E074), capitals included.
#![allow(non_snake_case)]

use difftest::rom::baserom;
use difftest::{compare, State};
use game::libultra;
use game::recomp::{lw, reg::*, RecompFn};
use n64mem::Mem;
use oracle::doubles::{self, Installed};
use proptest::prelude::*;
use std::cell::RefCell;
use std::collections::HashMap;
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

fn float(s: &State, a: u32) -> f32 {
    f32::from_bits(word(s, a))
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

fn wf(s: &mut State, a: u32, v: f32) {
    wr(s, a, v.to_bits());
}

const ANY: u32 = 0x8008_27C0;
const SP_AT: u32 = 0x803F_0000;
/// The filter under test, its source, a record each.
const HERE: u32 = 0x8030_0000;
const SOURCE: u32 = 0x8030_1000;
const THERE: u32 = 0x8030_2000;
const OUT: u32 = 0x8030_3002;
const COMMANDS: u32 = 0x8031_0000;
const DRIVER: u32 = 0x8032_0000;
const HEAP: u32 = 0x8032_1020;
const ROOM: u32 = 0x8032_2000;

fn state(seed: u64) -> State {
    let mut s = State::new();
    s.randomise_registers(seed);
    s.randomise_memory(seed ^ 0xE074, SP_AT - 0x200, 0x240);
    s.randomise_memory(seed ^ 0xE075, HERE, 0x100);
    s.ctx.gpr[SP] = sext(SP_AT);
    s
}

/// The data segment as the ROM has it.
fn load_data(s: &mut State) {
    let rom = baserom();
    let mut m = s.rdram.mem();
    for va in (0x8009_8000u32..0x800A_E8B0).step_by(4) {
        let o = (va - 0x8000_0400 + 0x1000) as usize;
        m.write_u32(va, u32::from_be_bytes(rom[o..o + 4].try_into().unwrap()));
    }
}

fn args(s: &mut State, words: &[u32]) {
    for (r, &v) in (A0..).zip(words) {
        s.ctx.gpr[r] = sext(v);
    }
}

/// A call of the double: `a0`..`a3` and the fifth argument.
type Said = [u32; 5];

/// The double of any function a filter calls: what each call of the last run was, and `answer` (the call,
/// how many before it) for `v0`. It leaves no register it may change.
fn stand_in(mut answer: impl FnMut(&mut Mem, Said, usize) -> u32 + 'static) -> (Installed, Rc<RefCell<Vec<Said>>>) {
    let calls = Rc::new(RefCell::new(Vec::new()));
    let log = calls.clone();
    let double = doubles::install("func_800827C0", move |m, ctx| {
        let mut log = log.borrow_mut();
        let n = doubles::calls_in_run("func_800827C0") - 1;
        if n == 0 {
            log.clear();
        }
        let g = &ctx.gpr;
        let said = [g[A0], g[A1], g[A2], g[A3], lw(m, g[SP], 0x10)].map(|x| x as u32);
        log.push(said);
        let v = answer(m, said, n);
        doubles::clobber_caller_saved(ctx, &[]);
        ctx.gpr[RA] = 0x1234;
        ctx.gpr[V0] = sext(v);
    });
    (double, calls)
}

/// The commands from `from` up to `to`.
fn commands(s: &State, from: u32, to: u32) -> Vec<[u32; 2]> {
    (from..to).step_by(8).map(|a| [word(s, a), word(s, a + 4)]).collect()
}

/// What a byte of the RSP's memory is: nothing known, silence, a byte of a wave (its address) or of a decoded
/// sample.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Is {
    Unknown,
    Zero,
    Wave(u32),
    Decoded(i64),
}

/// The RSP's memory and what the audio commands of the loaders do to it (as the known microcode has them).
struct Rsp {
    memory: Vec<Is>,
    buffers: [u32; 3],
    loop_state: u32,
    /// The states in RDRAM: the last 16 decoded samples.
    states: HashMap<u32, Vec<Is>>,
    /// Where the wave is; the book's size and place when it was loaded.
    wave: u32,
    book: Option<[u32; 2]>,
}

impl Rsp {
    fn new(wave: u32) -> Rsp {
        Rsp { memory: vec![Is::Unknown; 0x1000], buffers: [0; 3], loop_state: 0, states: HashMap::new(), wave, book: None }
    }

    fn play(&mut self, list: &[[u32; 2]]) -> Result<(), TestCaseError> {
        for &[a, b] in list {
            let [into, from, count] = self.buffers;
            match a >> 24 {
                2 => (a as u16..).zip(0..b).for_each(|(k, _)| self.memory[usize::from(k)] = Is::Zero),
                4 => {
                    prop_assert!(b % 8 == 0 && into % 8 == 0 && count % 8 == 0, "{:#x} {:#x} {:#x}", b, into, count);
                    (0..count).for_each(|k| self.memory[(into + k) as usize] = Is::Wave(b + k));
                }
                8 => self.buffers = [a & 0xFFFF, b >> 16, b & 0xFFFF],
                0xA => {
                    let bytes: Vec<Is> = (0..b & 0xFFFF).map(|k| self.memory[((a & 0xFFFF) + k) as usize]).collect();
                    (b >> 16..).zip(bytes).for_each(|(k, x)| self.memory[k as usize] = x);
                }
                0xB => self.book = Some([a & 0xFF_FFFF, b]),
                0xF => self.loop_state = b,
                1 => {
                    let flags = a >> 16 & 0xFF;
                    let state = if flags & 1 != 0 { vec![Is::Zero; 32] } else { self.states[&if flags & 2 != 0 { self.loop_state } else { b }].clone() };
                    let mut made = state;
                    for k in 0..count.div_ceil(32) {
                        let bytes: Vec<Is> = (0..9).map(|i| self.memory[(into + 9 * k + i) as usize]).collect();
                        let Is::Wave(at) = bytes[0] else { return Err(TestCaseError::fail(format!("block {k} not there: {bytes:?}"))) };
                        prop_assert!(at >= self.wave && (at - self.wave) % 9 == 0 && (0..9).all(|i| bytes[i as usize] == Is::Wave(at + i)));
                        let block = i64::from((at - self.wave) / 9);
                        made.extend((0..32).map(|i| Is::Decoded(32 * block + i)));
                    }
                    self.states.insert(b, made[made.len() - 32..].to_vec());
                    (from..).zip(made).for_each(|(k, x)| self.memory[k as usize] = x);
                }
                _ => return Err(TestCaseError::fail(format!("command {a:#x}"))),
            }
        }
        Ok(())
    }
}

/// A wave of `long` samples with a loop from `begin` to `end`, `rounds` of it left; at the sample `at`.
#[derive(Clone, Debug)]
struct Wave {
    long: u32,
    looped: [u32; 2],
    rounds: u32,
    at: u32,
    /// Where its bytes are.
    base: u32,
}

/// `blocks`: the length a multiple of 16.
fn wave(blocks: bool) -> BoxedStrategy<Wave> {
    let rounds = prop_oneof![3 => Just(0u32), 2 => Just(u32::MAX), 2 => 1u32..3, 1 => 3u32..20];
    (1u32..60, 0u32..16, any::<[u16; 3]>(), rounds, 0x0010_0000u32..0x0020_0000, prop_oneof![1 => Just(0u32), 1 => 1u32..16, 6 => 16u32..1000], prop::bool::weighted(0.2))
        .prop_map(move |(sixteens, more, [begin, at, near], rounds, base, least, ends)| {
            let long = 16 * sixteens + if blocks { 0 } else { more };
            // (A round of a sample or two takes many commands.)
            let least = least.clamp(1, long);
            // (Or far off, past the sign.)
            let end = if ends && rounds == 1 { 0x9000_0000 } else if ends { long } else { least + u32::from(near) % (long - least + 1) };
            let begin = u32::from(begin) % (end.min(long) - least + 1);
            let upto = if rounds == 0 || end > long { long + 20 } else { end };
            Wave { long, looped: [begin, end], rounds, at: u32::from(at) % (upto + 1), base }
        })
        .boxed()
}

impl Wave {
    /// All the next `count` samples are silence to the ADPCM loader if so many whole blocks past the end are
    /// in them, though it may have a few left of the block it is in.
    fn cut_off(&self, count: u32) -> bool {
        let blocks = count.saturating_sub((16 - self.at % 16) % 16).div_ceil(16);
        16 * blocks.saturating_sub(self.long / 16 - self.at.div_ceil(16)) >= count
    }

    /// Which of the next `count` samples, decoded to `at` bytes, a later round of the loop is decoded over: each is
    /// put past the blocks of the one before, but they began anywhere within 32 bytes.
    fn spoilt(&self, count: u32, at: u32) -> Vec<bool> {
        let ([begin, end], mut spoilt) = (self.looped, vec![false; count as usize]);
        if end >= self.at + count || self.rounds == 0 {
            return spoilt;
        }
        let (mut left, mut many) = (count, end - self.at);
        let mut blocks = many.saturating_sub((16 - self.at % 16) % 16).div_ceil(16);
        let mut here = at;
        while many < left {
            let to = (32 * (blocks + 1) + here) & !31;
            here += 2 * many;
            (to.min(here)..here).step_by(2).for_each(|x| spoilt[((x - at) / 2) as usize] = true);
            left -= many;
            many = left.min(end - begin);
            blocks = (many + begin % 16).saturating_sub(16).div_ceil(16);
        }
        spoilt
    }

    /// The next `count` samples (`None`: silence), as the loaders have them: past the loop's end within
    /// one pull it goes round for as long as that takes, a round less left each time (down to 0).
    fn played(&mut self, count: u32) -> Vec<Option<u32>> {
        let [begin, end] = self.looped;
        let mut out = vec![];
        if end < self.at + count && self.rounds != 0 {
            out.extend((self.at..end).map(Some));
            self.at = begin;
            while (out.len() as u32) < count {
                let many = (end - begin).min(count - out.len() as u32);
                out.extend((begin..begin + many).map(Some));
                self.at = begin + many;
                if self.rounds != u32::MAX && self.rounds != 0 {
                    self.rounds -= 1;
                }
            }
        } else {
            out.extend((self.at..self.at + count).map(|k| (k < self.long).then_some(k)));
            self.at += count;
        }
        out
    }
}

/// Two pulls of a loader, one after the other.
fn pulls() -> BoxedStrategy<[(u32, u16); 2]> {
    prop::array::uniform2((prop_oneof![1 => Just(0u32), 1 => 1u32..16, 6 => 1u32..0x140], prop::sample::select(vec![0x140u16, 0x140, 0x148]))).boxed()
}

const WAVE: u32 = THERE;
const STATES: [u32; 2] = [THERE + 0x100, THERE + 0x140];

/// A loader at a wave, in the middle of it.
fn put_loader(s: &mut State, w: &Wave) {
    for (off, v) in [(0x14, STATES[0]), (0x18, STATES[1]), (0x1C, w.looped[0]), (0x20, w.looped[1]), (0x24, w.rounds), (0x28, WAVE), (0x30, ANY), (0x38, w.at), (0x40, 0)] {
        wr(s, HERE + off, v);
    }
    wr(s, WAVE, 0x8000_0000 | w.base);
}

fn pulled(s: &mut State, seed: u64, count: u32, out: u16, to: u32) {
    s.randomise_memory(seed ^ 0xE076, to, 0x40);
    s.randomise_memory(seed ^ 0xE077, OUT - 2, 4);
    wh(s, OUT, out);
    wr(s, SP_AT + 0x10, to);
    args(s, &[HERE, OUT, count, seed as u32]);
}

/// What brings the bytes was called right: it is at the wave, or past it.
fn brought(calls: &[Said], s: &State, w: &Wave, bytes: u32) -> Result<(), TestCaseError> {
    for &[at, many, state, ..] in calls {
        prop_assert_eq!(state, word(s, HERE + 0x34));
        prop_assert!(at & 0x1FFF_FFFF >= w.base && many as i32 > 0 && (at & 0x1FFF_FFFF) + many <= w.base + bytes, "{:#x} {:#x} {:?}", at, many, w);
    }
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2000))]

    #[test]
    fn func_8008E074(seed: u64, mut w in wave(false), pulls in pulls()) {
        let mut s = state(seed);
        w.base &= !1;
        put_loader(&mut s, &w);
        (wr(&mut s, HERE + 0x44, 0x8000_0000 | (w.base + 2 * w.at)), wr(&mut s, WAVE + 4, 2 * w.long));
        let (_any, calls) = stand_in(|_, [at, ..], _| at & 0x1FFF_FFFF);
        let mut rsp = Rsp::new(w.base);
        for (count, out) in pulls {
            pulled(&mut s, seed, count, out, COMMANDS);
            let after = run("func_8008E074", libultra::func_8008E074, &s)?;
            if after.ctx.gpr[V0] != sext(COMMANDS) {
                brought(&calls.borrow(), &s, &w, 2 * w.long)?;
            }
            rsp.play(&commands(&after, COMMANDS, after.ctx.gpr[V0] as u32))?;
            let was = w.clone();
            let want = w.played(count);
            let at = u32::from(half(&after, OUT));
            // (At the wave's end with nothing left to bring it is only the place that goes on.)
            for (k, x) in (0..).zip(&want) {
                let got = [0, 1].map(|i| rsp.memory[(at + 2 * k + i) as usize]);
                prop_assert_eq!(got, x.map_or([Is::Zero; 2], |x| [0, 1].map(|i| Is::Wave(w.base + 2 * x + i))), "{} of {} from {:?}", k, count, was);
            }
            if count != 0 {
                prop_assert_eq!([word(&after, HERE + 0x44) & 0x1FFF_FFFF, word(&after, HERE + 0x24)], [w.base + 2 * w.at, w.rounds]);
                let on = want.iter().any(Option::is_some) || was.rounds != 0 && was.looped[1] < was.at + count;
                prop_assert_eq!(word(&after, HERE + 0x38), if on { w.at } else { was.at });
                w.at = word(&after, HERE + 0x38).max(w.at);
            }
            s = after;
            // (Sample and place part once it is past the end: one more pull from there.)
            if word(&s, HERE + 0x38) != w.at {
                pulled(&mut s, seed, count, out, COMMANDS);
                run("func_8008E074", libultra::func_8008E074, &s)?;
                break;
            }
        }
    }

    #[test]
    fn func_8008E54C(seed: u64, mut w in wave(true), pulls in pulls(), begins: bool) {
        let mut s = state(seed);
        w.at = w.at.min(w.long);
        if begins {
            w.at = 0;
        }
        put_loader(&mut s, &w);
        let place = w.at % 16;
        for (a, v) in [(HERE + 0x3C, place), (HERE + 0x40, u32::from(begins)), (HERE + 0x44, 0x8000_0000 | (w.base + 9 * w.at.div_ceil(16))), (WAVE + 4, 9 * (w.long / 16)), (WAVE + 0x10, THERE + 0x80), (HERE + 0x2C, 0x80 | (seed as u32) << 24)] {
            wr(&mut s, a, v);
        }
        let (_any, calls) = stand_in(|_, [at, ..], _| at & 0x1FFF_FFFF);
        let mut rsp = Rsp::new(w.base);
        let block = |k: u32| (0..32).map(|i| Is::Decoded(32 * i64::from(k) + i)).collect::<Vec<_>>();
        if !begins {
            rsp.states.insert(STATES[0] & 0x1FFF_FFFF, block(w.at / 16));
        }
        rsp.states.insert(STATES[1] & 0x1FFF_FFFF, block(w.looped[0] / 16));
        for (count, out) in pulls {
            let out = out & !0x1F;
            pulled(&mut s, seed, count, out, COMMANDS);
            let after = run("func_8008E54C", libultra::func_8008E54C, &s)?;
            if count == 0 {
                prop_assert_eq!(after.ctx.gpr[V0], sext(COMMANDS));
                s = after;
                continue;
            }
            if after.ctx.gpr[V0] > sext(COMMANDS + 16) {
                brought(&calls.borrow(), &s, &w, 9 * (w.long / 16))?;
            }
            rsp.play(&commands(&after, COMMANDS, after.ctx.gpr[V0] as u32))?;
            prop_assert_eq!(rsp.book, Some([0x80, (THERE + 0x88) & 0x1FFF_FFFF]));
            let was = w.clone();
            let mut want = w.played(count);
            if want.contains(&None) && was.cut_off(count) {
                want.fill(None);
            }
            let at = u32::from(half(&after, OUT));
            for (k, x) in (0..).zip(&want).filter(|(k, _)| !was.spoilt(count, at)[*k as usize]) {
                let got = [0, 1].map(|i| rsp.memory[(at + 2 * k + i) as usize]);
                prop_assert_eq!(got, x.map_or([Is::Zero; 2], |x| [0, 1].map(|i| Is::Decoded(2 * i64::from(x) + i))), "{} of {} from {:?}", k, count, was);
            }
            prop_assert_eq!(word(&after, HERE + 0x24), w.rounds);
            if want.contains(&None) {
                s = after;
                pulled(&mut s, seed, count, out, COMMANDS);
                run("func_8008E54C", libultra::func_8008E54C, &s)?;
                break;
            }
            prop_assert_eq!([0x38, 0x3C].map(|off| word(&after, HERE + off)), [w.at, w.at % 16]);
            prop_assert_eq!(word(&after, HERE + 0x44) & 0x1FFF_FFFF, w.base + 9 * w.at.div_ceil(16));
            s = after;
        }
    }

    /// Both with what they never get: counts below 0 or by far too many, places anywhere, a loop without a sense.
    #[test]
    fn func_8008E074_func_8008E54C_strange(seed: u64, raw: bool, w in wave(true), far in prop::array::uniform2(prop::option::of(any::<u32>())), bytes in 0u32..0x800, count in prop_oneof![2 => (-0x200i32..0).prop_map(|x| x as u32), 2 => 0x8000_0000u32..=u32::MAX, 1 => 0x7FFF_FF00u32..0x8000_0000, 1 => 0x3FFF_FF00u32..0x4000_0000, 2 => 1u32..0x200], out: u16) {
        let mut s = state(seed);
        // (A loop is not gone round but with a count below 0, or it may take for ever.)
        let looped = [0, 1].map(|k| far[k].unwrap_or(w.looped[k]));
        put_loader(&mut s, &Wave { looped, rounds: if (count as i32) < 0 { w.rounds } else { 0 }, ..w.clone() });
        for (a, v) in [(HERE + 0x3C, w.at % 16), (HERE + 0x40, seed as u32), (HERE + 0x44, 0x8000_0000 | (w.base + bytes)), (WAVE + 4, if raw { 2 * w.long } else { 9 * (w.long / 16) }), (WAVE + 0x10, THERE + 0x80), (HERE + 0x2C, 0x80)] {
            wr(&mut s, a, v);
        }
        let (_any, _) = stand_in(|_, [at, ..], _| at & 0x1FFF_FFFF);
        pulled(&mut s, seed, count, out, COMMANDS);
        if raw {
            run("func_8008E074", libultra::func_8008E074, &s)?;
        } else {
            run("func_8008E54C", libultra::func_8008E54C, &s)?;
        }
    }

    /// A chunk alone, its arguments in registers.
    #[test]
    fn func_8008E420(seed: u64, bytes in prop_oneof![1 => Just(0u32), 1 => any::<i16>().prop_map(|x| x as u32), 6 => 1u32..0x200], [into, out]: [u32; 2], samples: u32, flags: u32, at: u32, to: u32) {
        let mut s = state(seed);
        for (r, v) in [(S0, COMMANDS), (S1, bytes), (S2, HERE), (S3, into), (S4, flags), (S5, out), (S6, samples)] {
            s.ctx.gpr[r] = sext(v);
        }
        (wr(&mut s, HERE + 0x30, ANY), wr(&mut s, HERE + 0x44, at));
        let (_any, calls) = stand_in(move |_, _, _| to);
        let after = run("func_8008E420", libultra::func_8008E420, &s)?;
        let mut want = vec![];
        let odd = if bytes as i32 > 0 {
            prop_assert_eq!(calls.borrow()[0][..3].to_vec(), [at, bytes, word(&s, HERE + 0x34)]);
            want.extend([[0x0800_0000 | into & 0xFFFF, (bytes + (to & 7)) / 8 * 8 + 8 & 0xFFFF], [0x0400_0000, to & !7]]);
            to & 7
        } else {
            0
        };
        let physical = |off: u32| word(&s, HERE + off) & 0x1FFF_FFFF;
        if flags & 2 != 0 {
            want.push([0x0F00_0000, physical(0x18)]);
        }
        want.push([0x0800_0000 | into.wrapping_add(odd) & 0xFFFF, out << 16 | samples << 1 & 0xFFFF]);
        want.push([0x0100_0000 | (flags & 0xFF) << 16, physical(0x14)]);
        prop_assert_eq!(commands(&after, COMMANDS, after.ctx.gpr[V0] as u32), want);
        prop_assert_eq!((word(&after, HERE + 0x40), after.ctx.gpr[S0]), (0, after.ctx.gpr[V0]));
    }

    #[test]
    fn func_8008D684(seed: u64, made: u32) {
        let mut s = state(seed);
        for (a, v) in [(HEAP, ROOM), (HEAP + 4, ROOM), (HEAP + 8, 0x100)] {
            wr(&mut s, a, v);
        }
        args(&mut s, &[HERE, ANY, HEAP]);
        let (_any, calls) = stand_in(move |_, _, _| made);
        let after = run("func_8008D684", libultra::func_8008D684, &s)?;
        prop_assert_eq!(calls.borrow()[0][0], HERE + 0x34);
        prop_assert_eq!([0, 4, 8, 0x14, 0x18, 0x30, 0x3C, 0x40, 0x44].map(|off| word(&after, HERE + off)), [0, 0x8008_E54C, 0x8008_DEA0, ROOM, ROOM + 0x20, made, 0, 1, 0]);
    }

    #[test]
    fn func_8008E9F0(seed: u64, what in prop_oneof![8 => 0u32..12, 1 => any::<u32>()], value: u32, there: bool) {
        let mut s = state(seed);
        (wr(&mut s, HERE, if there { SOURCE } else { 0 }), wr(&mut s, SOURCE + 8, ANY));
        args(&mut s, &[HERE, what, value]);
        let (_any, calls) = stand_in(|_, _, _| 5);
        let after = run("func_8008E9F0", libultra::func_8008E9F0, &s)?;
        prop_assert_eq!(after.ctx.gpr[V0], 0);
        let mut want: Vec<u32> = (0..0x40).map(|k| word(&s, HERE + 4 * k)).collect();
        match what {
            1 => want[0] = value,
            4 => (want[7], want[8], want[9], want[12]) = (0, 0, 1, 0),
            7 => want[6] = value,
            8 => want[7] = 1,
            9 => want[12] = 1,
            _ => {}
        }
        prop_assert_eq!((0..0x40).map(|k| word(&after, HERE + 4 * k)).collect::<Vec<_>>(), want);
        let told = there && !matches!(what, 1 | 7 | 8);
        prop_assert_eq!(calls.borrow().iter().map(|c| [c[0], c[1], c[2]]).collect::<Vec<_>>(), if told { vec![[SOURCE, what, if what == 4 || what == 9 { 0 } else { value }]] } else { vec![] });
    }

    #[test]
    fn func_8008EE04(seed: u64, what in prop_oneof![8 => 0u32..12, 1 => any::<u32>()], value: u32, there: bool, last: bool) {
        let mut s = state(seed);
        (wr(&mut s, HERE, if there { SOURCE } else { 0 }), wr(&mut s, SOURCE + 8, ANY));
        wr(&mut s, HERE + 0x40, if last { THERE } else { 0 });
        args(&mut s, &[HERE, what, value]);
        let (_any, calls) = stand_in(|_, _, _| 5);
        let after = run("func_8008EE04", libultra::func_8008EE04, &s)?;
        prop_assert_eq!(after.ctx.gpr[V0], 0);
        let mut want: Vec<u32> = (0..0x40).map(|k| word(&s, HERE + 4 * k)).collect();
        match what {
            1 => want[0] = value,
            3 => {
                want[if last { 16 } else { 15 }] = value;
                want[16] = value;
                prop_assert_eq!(word(&after, THERE), if last { value } else { word(&s, THERE) });
            }
            4 => (want[14], want[18], want[6]) = (1, 0, want[6] & 0xFFFF_0000 | 1),
            9 => want[18] = 1,
            _ => {}
        }
        prop_assert_eq!((0..0x40).map(|k| word(&after, HERE + 4 * k)).collect::<Vec<_>>(), want);
        let told = there && !matches!(what, 1 | 3);
        prop_assert_eq!(calls.borrow().iter().map(|c| [c[0], c[1], c[2]]).collect::<Vec<_>>(), if told { vec![[SOURCE, what, value]] } else { vec![] });
    }

    /// Both buses.
    #[test]
    fn func_8008DD80(seed: u64, sources in prop_oneof![1 => Just(0u32), 1 => (-3i32..0).prop_map(|x| x as u32), 6 => 1u32..5], [out, count, offset]: [u32; 3], made in prop::array::uniform4(0u32..4), main: bool) {
        let mut s = state(seed);
        for (a, v) in [(HERE + 0x14, sources), (HERE + 0x1C, THERE), (SP_AT + 0x10, COMMANDS)] {
            wr(&mut s, a, v);
        }
        for k in 0..4 {
            (wr(&mut s, THERE + 4 * k, SOURCE + 0x40 * k), wr(&mut s, SOURCE + 0x40 * k + 4, ANY));
        }
        args(&mut s, &[HERE, out, count, offset]);
        let (_any, calls) = stand_in(move |_, [_, _, _, _, at], n| at + 8 * made[n % 4]);
        let (name, port): (_, RecompFn) = if main { ("func_8008DD80", libultra::func_8008DD80) } else { ("func_8008F980", libultra::func_8008F980) };
        let after = run(name, port, &s)?;
        let clear = if main { [0x440, 0x580] } else { [0x6C0, 0x800] };
        prop_assert_eq!(commands(&after, COMMANDS, COMMANDS + 16), clear.map(|b| [0x0200_0000 | b, count << 1]));
        let (mut at, mut want) = (COMMANDS + 16, vec![]);
        for k in 0..(sources as i32).max(0) as u32 {
            want.push([SOURCE + 0x40 * k, out, count, offset, at]);
            at += 8 * made[k as usize];
            if main {
                prop_assert_eq!(commands(&after, at, at + 24), [[0x0800_0000, count << 1 & 0xFFFF], [0x0C00_7FFF, 0x06C0_0440], [0x0C00_7FFF, 0x0800_0580]]);
                at += 24;
            }
        }
        prop_assert_eq!(&*calls.borrow(), &want);
        prop_assert_eq!(after.ctx.gpr[V0], sext(at));
    }

    #[test]
    fn func_8008FA94(seed: u64, [out, count, offset]: [u32; 3], made in 0u32..4) {
        let mut s = state(seed);
        for (a, v) in [(HERE, SOURCE), (SOURCE + 4, ANY), (SP_AT + 0x10, COMMANDS)] {
            wr(&mut s, a, v);
        }
        args(&mut s, &[HERE, out, count, offset]);
        let (_any, calls) = stand_in(move |_, [_, _, _, _, at], _| at + 8 * made);
        let after = run("func_8008FA94", libultra::func_8008FA94, &s)?;
        prop_assert_eq!(calls.borrow().clone(), [[SOURCE, out, count, offset, COMMANDS]]);
        let at = COMMANDS + 8 * made;
        prop_assert_eq!(after.ctx.gpr[V0], sext(at + 32));
        prop_assert_eq!(commands(&after, at, at + 32), [[0x0800_0000, count << 1 & 0xFFFF], [0x0D00_0000, 0x0440_0580], [0x0800_0000, count << 2 & 0xFFFF], [0x0600_0000, word(&s, HERE + 0x14)]]);
    }

    #[test]
    fn func_8008EADC(seed: u64, plain in prop::bool::weighted(0.2), first in prop_oneof![1 => Just(0u32), 1 => Just(1u32), 1 => any::<u32>()], count in prop_oneof![1 => Just(0u32), 6 => 1u32..0x140], (pitch, left) in (prop_oneof![4 => 0.0f32..2.0, 1 => 1.99f32..2.01, 1 => 2.0f32..20.0, 1 => Just(1.0f32), 1 => -1.0f32..0.0], 0.0f32..1.0), out: u16, on in prop_oneof![6 => 0u16..0x20, 1 => any::<u16>()], made in 0u32..4) {
        let mut s = state(seed);
        load_data(&mut s);
        for (a, v) in [(HERE, SOURCE), (SOURCE + 4, ANY), (HERE + 0x14, THERE), (HERE + 0x1C, u32::from(plain)), (HERE + 0x24, first)] {
            wr(&mut s, a, v);
        }
        (wf(&mut s, HERE + 0x18, pitch), wf(&mut s, HERE + 0x20, left));
        pulled(&mut s, seed, count, out, COMMANDS);
        let (_any, calls) = stand_in(move |m, [_, begins, _, _, at], _| {
            let x = m.read_u16(begins);
            assert_eq!(x, 0x140);
            m.write_u16(begins, x.wrapping_add(on));
            at + 8 * made
        });
        let after = run("func_8008EADC", libultra::func_8008EADC, &s)?;
        if count == 0 {
            prop_assert_eq!(after.ctx.gpr[V0], sext(COMMANDS));
            return Ok(());
        }
        let at = COMMANDS + 8 * made;
        let from = 0x140u16.wrapping_add(on);
        let to = u32::from(out) << 16 | 2 * count;
        let [source, _, many, offset, there] = calls.borrow()[0];
        prop_assert_eq!([source, offset, there], [SOURCE, seed as u32, COMMANDS]);
        if plain {
            prop_assert_eq!(many, count);
            prop_assert_eq!(commands(&after, at, after.ctx.gpr[V0] as u32), [[0x0A00_0000 | from as i16 as u32 & 0xFF_FFFF, to]]);
            return Ok(());
        }
        let most = f64::from_bits(u64::from(word(&s, 0x800A_DF18)) << 32 | u64::from(word(&s, 0x800A_DF1C)));
        let pitch = if f64::from(pitch) > most { float(&s, 0x800A_DF20) } else { pitch };
        let rate = (pitch * 32768.0) as i32;
        let pitch = rate as f32 / 32768.0;
        let whole = left + pitch * count as f32;
        prop_assert_eq!(many, whole as i32 as u32);
        prop_assert_eq!([float(&after, HERE + 0x18), float(&after, HERE + 0x20)], [pitch, whole - (whole as i32) as f32]);
        prop_assert_eq!(word(&after, HERE + 0x24), 0);
        prop_assert_eq!(commands(&after, at, after.ctx.gpr[V0] as u32), [[0x0800_0000 | u32::from(from), to], [0x0500_0000 | (first & 0xFF) << 16 | rate as u32 & 0xFFFF, THERE & 0x1FFF_FFFF]]);
    }
}

/// A mixer: volumes there, to come to and their rates, pan, wet; how far it is.
#[derive(Clone, Debug)]
struct Mixer {
    going: u32,
    pan: u16,
    volume: u16,
    now: [u16; 2],
    rates: [(u16, u16); 2],
    parts: [u16; 2],
    done: u32,
    long: u32,
    new: u32,
}

fn volumes() -> BoxedStrategy<u16> {
    prop_oneof![1 => Just(1u16), 1 => Just(0x7FFFu16), 6 => 1u16..0x8000].boxed()
}

fn mixer() -> BoxedStrategy<Mixer> {
    let rate = (prop_oneof![4 => Just(0u16), 4 => Just(1u16), 1 => 2u16..4], any::<u16>());
    (
        (prop_oneof![8 => Just(1u32), 1 => Just(0u32), 1 => 2u32..5], 0u16..128, volumes(), prop::array::uniform2(volumes())),
        (prop::array::uniform2(rate), any::<[u16; 2]>(), 0u32..0x200, prop_oneof![1 => Just(0u32), 6 => (1u32..0x40).prop_map(|k| 16 * k)], prop_oneof![2 => Just(0u32), 1 => Just(1u32), 1 => 2u32..]),
    )
        .prop_map(|((going, pan, volume, now), (rates, parts, done, long, new))| Mixer { going, pan, volume, now, rates, parts, done, long, new })
        .boxed()
}

/// A pan or a part wet far out of the table, either way (but in the data).
fn far_out(x: u32) -> u32 {
    (x as i32 % 0x2000) as u32
}

impl Mixer {
    /// As it never is: volumes below 0, a pan out of the table; all comes at once then (a rate of such volumes is no number).
    fn strange(self, by: [u16; 4]) -> Mixer {
        Mixer { pan: far_out(by[0] as i16 as u32) as u16, volume: by[1], now: [by[2], by[3]], done: self.done | 0x1000, long: 0, ..self }
    }
}

fn put_mixer(s: &mut State, x: &Mixer) {
    for (off, v) in [(0, SOURCE), (8, ANY), (0x14, THERE), (0x30, x.done), (0x34, x.long), (0x38, x.new), (0x48, x.going)] {
        wr(s, HERE + off, v);
    }
    for (off, v) in [(0x18, x.pan), (0x1A, x.volume), (0x1C, x.now[0]), (0x1E, x.now[1]), (0x20, x.parts[0]), (0x22, x.parts[1]), (0x24, x.rates[0].1), (0x26, x.rates[0].0), (0x2A, x.rates[1].1), (0x2C, x.rates[1].0)] {
        wh(s, HERE + off, v);
    }
    (wr(s, SOURCE + 4, ANY), wr(s, SOURCE + 8, ANY));
}

/// The table that gives each side its part, by the pan.
fn part(s: &State, k: u32) -> i32 {
    i32::from(half(s, 0x800A_7D80u32.wrapping_add(2u32.wrapping_mul(k))) as i16)
}

/// The volumes of both sides by a pan and a volume.
fn sides(s: &State, pan: u16, volume: u16) -> [u16; 2] {
    let volume = i32::from(volume as i16);
    let pan = pan as i16 as u32;
    [pan, 127u32.wrapping_sub(pan)].map(|k| (part(s, k).wrapping_mul(volume) >> 15) as u16)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2000))]

    #[test]
    fn func_8008F0B4(seed: u64, mut x in mixer(), strange in prop::option::weighted(0.3, any::<[u16; 4]>()), count in prop_oneof![1 => Just(0u32), 6 => 1u32..0xA0], [at, begins]: [u16; 2], made in 0u32..4, on in 0u16..0x20) {
        let mut s = state(seed);
        load_data(&mut s);
        if let Some(by) = strange {
            x = x.strange(by);
        }
        put_mixer(&mut s, &x);
        wr(&mut s, SOURCE + 8, 0);
        let (to, from) = (THERE + 0x100, THERE + 0x106);
        (wh(&mut s, to, at), wh(&mut s, from, begins));
        for (r, v) in [(S3, HERE), (S5, count), (S6, from), (S0, to), (T0, COMMANDS), (A3, seed as u32)] {
            s.ctx.gpr[r] = sext(v);
        }
        let (_any, calls) = stand_in(move |m, [_, begins, _, _, at], _| {
            let x = m.read_u16(begins);
            m.write_u16(begins, x.wrapping_add(on));
            at + 8 * made
        });
        let after = run("func_8008F0B4", libultra::func_8008F0B4, &s)?;
        if x.going != 1 || count == 0 {
            prop_assert_eq!(after.ctx.gpr[V0], sext(COMMANDS));
            prop_assert!(calls.borrow().is_empty());
            return Ok(());
        }
        prop_assert_eq!(calls.borrow().clone(), [[SOURCE, from, count, seed as u32, COMMANDS]]);
        let begins = begins.wrapping_add(on);
        let buffer = |b: u16| u32::from(at.wrapping_add(b));
        let mut want = vec![[0x0800_0000 | u32::from(begins), buffer(0x440) << 16 | 2 * count], [0x0808_0000 | buffer(0x580), buffer(0x6C0) << 16 | buffer(0x800)]];
        let volumes = [0x28, 0x2E].map(|off| u32::from(half(&after, HERE + off)));
        if x.new != 0 {
            prop_assert_eq!(volumes.map(|v| v as u16), sides(&s, x.pan, x.volume));
            let rate = |off: u32| u32::from(half(&after, HERE + off));
            let [left, right] = x.now.map(u32::from);
            want.extend([[0x0906_0000 | left, 0], [0x0904_0000 | right, 0], [0x0902_0000 | volumes[0], rate(0x26) << 16 | rate(0x24)], [0x0900_0000 | volumes[1], rate(0x2C) << 16 | rate(0x2A)]]);
            want.push([0x0908_0000 | u32::from(x.parts[0]), u32::from(x.parts[1])]);
            // (Each side comes to its volume by its rate: func_8008EEE4's test.)
            if x.long != 0 {
                for (k, off) in [(0, 0x24), (1, 0x2A)] {
                    let ratio = f64::from(volumes[k].max(1)) / f64::from(x.now[k]);
                    let rate = f64::from(rate(off + 2)) + f64::from(rate(off)) / 65536.0;
                    prop_assert!((rate - ratio.powf(8.0 / f64::from(x.long))).abs() < rate.max(1.0) * 0.05, "{} {} {:?}", k, rate, x);
                }
            }
        }
        want.push([0x0308_0000 | if x.new != 0 { 0x1_0000 } else { 0 }, THERE & 0x1FFF_FFFF]);
        let from_now = COMMANDS + 8 * made;
        prop_assert_eq!(commands(&after, from_now, after.ctx.gpr[V0] as u32), want);
        prop_assert_eq!([half(&after, from), half(&after, to)], [begins.wrapping_add(2 * count as u16), at]);
        prop_assert_eq!([word(&after, HERE + 0x30), word(&after, HERE + 0x38)], [x.done + count, 0]);
    }
}

/// A change of a mixer: its kind, how long after the last one, the halfword `+0xA` and its words.
#[derive(Clone, Debug)]
struct Change {
    kind: u16,
    later: u32,
    plain: u16,
    words: [u32; 4],
}

fn change() -> BoxedStrategy<Change> {
    let kind = prop_oneof![4 => Just(0xBu16), 3 => Just(0xCu16), 3 => Just(0x10u16), 3 => Just(0xDu16), 2 => Just(0xEu16), 2 => Just(0xFu16), 1 => Just(0u16), 1 => 1u16..0xB, 1 => 0x11u16..0x20, 1 => 0x8000u16..];
    (kind, prop_oneof![1 => Just(0u32), 4 => 1u32..0x80], prop_oneof![1 => Just(0u16), 1 => any::<u16>()], any::<[u32; 4]>())
        .prop_map(|(kind, later, plain, [a, b, c, d])| {
            let long = 16 * (b % 0x40);
            let words = match kind {
                0xB => [1 + a % 0x7FFF, long, c, d],
                0xC | 0x10 => [a % 128, b, c, d],
                0xD => [a, (1 + b % 0x7FFF) << 16 | (c % 128) << 8 | d % 128, if a & 1 == 0 { 0 } else { long }, c],
                _ => [a, b, c, d],
            };
            Change { kind, later, plain, words }
        })
        .boxed()
}

impl Change {
    /// As it never is, all at once: any volume, pans out of the table.
    fn strange(self) -> Change {
        let [a, b, c, d] = self.words;
        let words = match self.kind {
            0xB => [c, 0, a, d],
            0xC | 0x10 => [far_out(c), b, c, d],
            // (The least volume there is; a pan that finds a part below 0 before the table.)
            0xD => [a, match d % 8 { 0 => 0x8000_0000 | b & 0xFFFF, 1 => b & 0xFFFF_00FF | 0xF800, _ => b ^ d }, 0, c],
            _ => self.words,
        };
        Change { words, ..self }
    }
}

const CHANGES: u32 = 0x8033_0000;
const VOICES: u32 = 0x8033_1000;

proptest! {
    #![proptest_config(ProptestConfig::with_cases(3000))]

    /// A voice with its changes; the mixer's own function and the source's are the double too.
    #[test]
    fn func_8008F3FC(seed: u64, mut x in mixer(), strange in prop::option::weighted(0.3, any::<[u16; 4]>()), count in prop_oneof![1 => Just(0u32), 6 => 1u32..0xA0], mut changes in prop::collection::vec(change(), 0..6), offset in 0x100u32..0x10000, made in 0u32..4, there in prop::bool::weighted(0.8)) {
        let mut s = state(seed);
        load_data(&mut s);
        if let Some(by) = strange {
            x = x.strange(by);
            changes = changes.into_iter().map(Change::strange).collect();
            // (And the first one may be past.)
            if let Some(c) = changes.first_mut().filter(|c| c.later < 0x20) {
                c.later = c.later.wrapping_neg();
            }
        }
        put_mixer(&mut s, &x);
        s.randomise_memory(seed ^ 0xF3FC, DRIVER, 0x40);
        s.randomise_memory(seed ^ 0xF3FD, CHANGES, 0x200);
        wr(&mut s, DRIVER + 0x14, 0);
        // (Without a source nothing may be pulled.)
        let going = if there { x.going } else { 0 };
        (wr(&mut s, HERE, if there { SOURCE } else { 0 }), wr(&mut s, HERE + 0x48, going));
        let mut now = offset;
        let mut voices = vec![];
        for (k, c) in (0..).zip(&changes) {
            let at = CHANGES + 0x40 * k;
            now = now.wrapping_add(c.later);
            wr(&mut s, at, if k + 1 < changes.len() as u32 { at + 0x40 } else { 0 });
            wr(&mut s, at + 4, now);
            (wh(&mut s, at + 8, c.kind), wh(&mut s, at + 0xA, c.plain));
            for (i, v) in (0..).zip(c.words) {
                wr(&mut s, at + 0xC + 4 * i, v);
            }
            if c.kind == 0 {
                wr(&mut s, at + 0xC, VOICES + 0x100 * k);
                voices.push(VOICES + 0x100 * k);
            }
        }
        // The real voices those of kind 0 give back, in the list of the taken ones.
        let taken = DRIVER + 0xC;
        wr(&mut s, taken, voices.first().copied().unwrap_or(0));
        for (k, &v) in voices.iter().enumerate() {
            (wr(&mut s, v, voices.get(k + 1).copied().unwrap_or(0)), wr(&mut s, v + 4, if k == 0 { taken } else { voices[k - 1] }), wr(&mut s, v + 0xD8, 7));
        }
        for (a, v) in [(0x800A_6990, DRIVER), (DRIVER + 0x2C, THERE), (HERE + 0x3C, if changes.is_empty() { 0 } else { CHANGES }), (HERE + 0x40, if changes.is_empty() { 0 } else { CHANGES + 0x40 * (changes.len() as u32 - 1) }), (SP_AT + 0x10, COMMANDS)] {
            wr(&mut s, a, v);
        }
        args(&mut s, &[HERE, seed as u32, count, offset]);
        let (_any, calls) = stand_in(move |_, [who, _, _, _, at], _| if who == SOURCE { at.wrapping_add(8 * made) } else { 5 });
        let after = run("func_8008F3FC", libultra::func_8008F3FC, &s)?;
        // What it asks of whom, and the state it leaves.
        let mut want = vec![];
        let (mut left, mut n) = (count, x.done);
        let (mut long, mut new, mut pan, mut volume, mut parts) = (x.long, x.new != 0, x.pan, x.volume, x.parts);
        // (The volumes on the way are left to func_8008F34C's test.)
        let mut volumes = [None; 2];
        let pull = |want: &mut Vec<[u32; 3]>, many: u32, n: &mut u32, new: &mut bool| {
            if going == 1 && many != 0 {
                want.push([SOURCE, u32::MAX, many]);
                *n = n.wrapping_add(many);
                *new = false;
            }
        };
        let mut gone = 0;
        let mut back = vec![];
        let square = |v: u32| (v.wrapping_mul(v) as i32 >> 15) as u16;
        let sided = |k: u32| [k, 127u32.wrapping_sub(k)].map(|k| part(&s, k) as u16);
        for (k, c) in (0u32..).zip(&changes) {
            if (left as i32) < c.later as i32 {
                break;
            }
            gone += 1;
            left = left.wrapping_sub(c.later);
            let at = CHANGES + 0x40 * k;
            let told = |want: &mut Vec<[u32; 3]>, wave: u32| {
                if c.plain != 0 {
                    want.push([HERE, 8, 0]);
                }
                want.extend([[HERE, 5, wave], [HERE, 9, 0]]);
            };
            match c.kind {
                0 => {
                    // Given back, the last first.
                    prop_assert_eq!(word(&after, VOICES + 0x100 * k + 0xD8), 0);
                    back.insert(0, VOICES + 0x100 * k);
                }
                0xB | 0xC | 0x10 => {
                    pull(&mut want, c.later, &mut n, &mut new);
                    volumes = if n >= long { n = long; sides(&s, pan, volume).map(|v| Some(if v == 0 { 1 } else { v })) } else { [None; 2] };
                    match c.kind {
                        0xB => (n, volume, long) = (0, square(c.words[0]), c.words[1]),
                        0xC => pan = c.words[0] as u16,
                        _ => parts = sided(c.words[0]),
                    }
                    new = true;
                }
                0xD => {
                    told(&mut want, c.words[3]);
                    (new, n, long) = (true, 0, c.words[2]);
                    let v = c.words[1] >> 16;
                    volume = square(v as i16 as u32);
                    pan = (c.words[1] >> 8 & 0xFF) as u16;
                    let wet = c.words[1] & 0xFF;
                    parts = sided(wet);
                    volumes = if long == 0 { sides(&s, pan, volume).map(Some) } else { [Some(1); 2] };
                    if there {
                        want.push([SOURCE, 7, c.words[0]]);
                    }
                }
                0xE => told(&mut want, c.words[0]),
                0xF => {
                    pull(&mut want, c.later, &mut n, &mut new);
                    want.push([HERE, 4, 0]);
                }
                _ => {
                    pull(&mut want, c.later, &mut n, &mut new);
                    want.push([HERE, c.kind as i16 as u32, c.words[0]]);
                }
            }
            // Free, the last first.
            prop_assert_eq!(word(&after, at), if k == 0 { THERE } else { at - 0x40 });
        }
        let mut at = word(&after, DRIVER + 0x14);
        for v in back {
            prop_assert_eq!(at, v);
            at = word(&after, at);
        }
        prop_assert_eq!(at, 0);
        pull(&mut want, left, &mut n, &mut new);
        let said: Vec<[u32; 3]> = calls.borrow().iter().map(|c| [c[0], if c[0] == SOURCE && c[1] != 7 { u32::MAX } else { c[1] }, c[2]]).collect();
        prop_assert_eq!(said, want);
        let free = if gone == 0 { THERE } else { CHANGES + 0x40 * (gone - 1) };
        prop_assert_eq!(word(&after, DRIVER + 0x2C), free);
        prop_assert_eq!([word(&after, HERE + 0x3C), word(&after, HERE + 0x40)], if gone as usize == changes.len() { [0, if changes.is_empty() { word(&s, HERE + 0x40) } else { 0 }] } else { [CHANGES + 0x40 * gone, word(&s, HERE + 0x40)] });
        prop_assert_eq!([word(&after, HERE + 0x30) as i32, word(&after, HERE + 0x34) as i32, i32::from(word(&after, HERE + 0x38) != 0)], [(n as i32).min(long as i32), long as i32, i32::from(new)]);
        prop_assert_eq!([0x18, 0x1A, 0x20, 0x22].map(|off| half(&after, HERE + off)), [pan, volume, parts[0], parts[1]]);
        for (off, v) in [0x1C, 0x1E].into_iter().zip(volumes) {
            if let Some(v) = v {
                prop_assert_eq!(half(&after, HERE + off), v);
            }
        }
    }

    /// An effect of a few lines, each kind of them.
    #[test]
    fn func_800963CC(seed: u64, count in 0u32..0xA0, at in any::<u16>(), long in 0x400u32..0x1000, lines in prop::collection::vec(((prop_oneof![1 => Just(0u32), 6 => 0u32..0x200], 0u32..0x180), prop::array::uniform3(prop_oneof![1 => Just(0u16), 2 => any::<u16>()]), prop::array::uniform2(prop::bool::weighted(0.35)), (prop::bool::weighted(0.4), prop::bool::weighted(0.3)), (0.0f32..0.01, -2.0f32..2.0, -0.99f32..0.99, 0.0f32..1.0)), 0..5), made in 0u32..4, offset: u32, out: u32) {
        let (ring, at) = (0x8034_0000, u32::from(at) % long);
        let mut s = state(seed);
        load_data(&mut s);
        for (a, v) in [(HERE, SOURCE), (SOURCE + 4, ANY), (HERE + 0x14, ring), (HERE + 0x18, ring + 2 * at), (HERE + 0x1C, long), (HERE + 0x20, THERE), (SP_AT + 0x10, COMMANDS)] {
            wr(&mut s, a, v);
        }
        wb(&mut s, HERE + 0x24, lines.len() as u8);
        s.randomise_memory(seed ^ 0x63CC, THERE, 0x400);
        let mut last = None;
        for (k, ((input, more), by, [filter, wavers], (same, now), (step, place, height, left))) in (0u32..).zip(&lines) {
            let line = THERE + 0x28 * k;
            // (Some begin where the last one ended.)
            let input = if *same { last.unwrap_or(*input) } else { *input };
            // (And some have no delay at all.)
            let output = if *now { 0 } else { input + 1 + more };
            let wavers = *wavers && !now;
            last = Some(output);
            let (lowpass, resampler) = (THERE + 0x100 + 0x40 * k, THERE + 0x200 + 0x40 * k);
            for (off, v) in [(0, input), (4, output), (0x18, seed as u32 & 0xF), (0x20, if *filter { lowpass } else { 0 }), (0x24, if wavers { resampler } else { 0 })] {
                wr(&mut s, line + off, v);
            }
            for (off, v) in [8, 0xA, 0xC].into_iter().zip(by) {
                wh(&mut s, line + off, *v);
            }
            for (a, x) in [(line + 0x10, *step), (line + 0x14, *place), (line + 0x1C, height * (1 + more) as f32), (resampler + 0x20, *left)] {
                wf(&mut s, a, x);
            }
            (wr(&mut s, resampler + 0x14, THERE + 0x300), wr(&mut s, resampler + 0x24, seed as u32 >> k & 1), wr(&mut s, lowpass + 0x28, THERE + 0x340));
        }
        args(&mut s, &[HERE, out, count, offset]);
        let (_any, calls) = stand_in(move |_, [_, _, _, _, at], _| at + 8 * made);
        let after = run("func_800963CC", libultra::func_800963CC, &s)?;
        prop_assert_eq!(calls.borrow().clone(), [[SOURCE, out, count, offset, COMMANDS]]);
        let all = commands(&after, COMMANDS + 8 * made, after.ctx.gpr[V0] as u32);
        prop_assert_eq!(&all[..3], [[0x0800_0000, 2 * count], [0x0C00_DA83, 0x06C0_06C0], [0x0C00_5A82, 0x0800_06C0]]);
        prop_assert_eq!(all[all.len() - 1], [0x0A00_0800, 0x06C0_0000 | 2 * count]);
        // The ring goes on, and round.
        let next = at + count;
        prop_assert_eq!(word(&after, HERE + 0x18), ring + 2 * if next > long { next - long } else { next });
        // Each line: in and out, mixed both ways by its two parts, saved, and into the sum by its third.
        prop_assert_eq!(all.iter().filter(|c| c[0] == 0x0200_0800).count(), 1);
        let mixes: Vec<[u32; 2]> = all[3..].iter().filter(|c| c[0] >> 24 == 0xC).copied().collect();
        let mut want = vec![];
        let mut buffers = [0u32, 0x140];
        let mut last = None;
        for (k, (_, by, ..)) in (0u32..).zip(&lines) {
            let line = THERE + 0x28 * k;
            // (It is there already, by the C, if it is as much ahead as this one's behind: no delay.)
            if last == Some(0) && word(&s, line) == 0 {
                buffers.swap(0, 1);
            }
            last = Some(word(&s, line + 4));
            let [input, output] = buffers;
            for (b, words) in by.iter().zip([input << 16 | output, output << 16 | input, output << 16 | 0x800]) {
                if *b != 0 {
                    want.push([0x0C00_0000 | u32::from(*b), words]);
                }
            }
        }
        prop_assert_eq!(mixes, want);
        // (Each filter is run once.)
        prop_assert_eq!(all.iter().filter(|c| c[0] >> 24 == 7 || c[0] >> 24 == 0xE).count(), lines.iter().filter(|l| l.2[0]).count());
    }
}
