//! A frame of sound, and how it shares the RSP with the picture: func_800073A4,
//! func_8002E124, func_8002E548 and func_8002E6E0, which call each other, and what they
//! are made of (func_80007488, func_80008090, func_8002E0B4, func_8002E2FC,
//! func_8002E5D4, func_8002E644). Recompiled C vs Rust, one of them the port and the others
//! the C. The device registers, the message queues, the clock and the interrupt mask are
//! the doubles of `difftest::hw` and `difftest::mq`; the RSP says it is done as soon as it
//! is started or asked to give way (`Devices::rsp_says`). Models of the flags beside.

// Tests are named after the functions (func_800073A4), capitals included.
#![allow(non_snake_case)]

use difftest::rom::baserom;
use difftest::{compare, hw, mq, State};
use game::misc;
use game::recomp::{reg::*, RecompFn};
use oracle::doubles;
use proptest::prelude::*;

fn word(s: &State, a: u32) -> u32 {
    s.rdram.as_words()[((a - 0x8000_0000) / 4) as usize]
}

fn double(s: &State, a: u32) -> u64 {
    u64::from(word(s, a)) << 32 | u64::from(word(s, a + 4))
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

fn wf(s: &mut State, a: u32, v: f32) {
    wr(s, a, v.to_bits());
}

fn wd(s: &mut State, a: u32, v: f64) {
    s.rdram.mem().write_u64(a, v.to_bits());
}

const SP_AT: u32 = 0x803F_0000;
const TAIL: u32 = 0x800A_7BB0;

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
    s.randomise_memory(seed ^ 0x73A4, SP_AT - 0x400, 0x440);
    wr(&mut s, TAIL, 0);
    s
}

fn put_queue(s: &mut State, q: u32, of: u32, messages: &[u32], buffer: u32) {
    for (off, v) in [(0, TAIL), (4, TAIL), (8, messages.len() as u32), (0xC, 0), (0x10, of), (0x14, buffer)] {
        wr(s, q + off, v);
    }
    for (k, &x) in (0..).zip(messages) {
        wr(s, buffer + 4 * k, x);
    }
}

// ---- the world ----

/// The flags: the picture is done, runs, was asked to give way, gave way; the sound's task
/// runs, is done; the RSP was given; the game's task waits; and two more.
const PICTURE_DONE: u32 = 0x800A_2670;
const PICTURE_RUNS: u32 = 0x800A_2674;
const ASKED: u32 = 0x800A_2678;
const GAVE_WAY: u32 = 0x800A_267C;
const SOUND_RUNS: u32 = 0x800A_2680;
const SOUND_DONE: u32 = 0x800A_2684;
const GIVEN: u32 = 0x800A_2688;
const FRAME_WAITS: u32 = 0x800A_268C;
const RDP_WAITS: u32 = 0x800A_2690;
const STARTED: u32 = 0x800A_2694;
const FLAGS: [u32; 9] = [PICTURE_DONE, PICTURE_RUNS, ASKED, GAVE_WAY, SOUND_RUNS, SOUND_DONE, GIVEN, FRAME_WAITS, RDP_WAITS];

const RSP_QUEUE: u32 = 0x800D_7420;
const RSP_OF: u32 = 8;
const PAD_QUEUE: u32 = 0x800D_9C28;
const PAD_OF: u32 = 64;
const ACCESS: u32 = 0x8014_C3B8;
const PADS: u32 = 0x800D_74C0;
const PICTURE_TASK: u32 = 0x8030_0100;
const SOUND_TASK: u32 = 0x8030_0180;
const AUDIO: u32 = 0x800A_FA60;
const BUFFERS: u32 = 0x8030_0200;
const COMMANDS: u32 = 0x8031_0000;
const TURN: u32 = AUDIO + 0x5C;
const LIST: u32 = 0x8009_A2CC;
const DRIVER: u32 = 0x8030_0400;
const OUTPUT: u32 = 0x8030_0500;
const ANY: u32 = 0x8008_27C0;
const PAUSED: u32 = 0x8009_A2C0;
const TIME: u32 = 0x800A_26A0;
const NEXT: u32 = 0x800A_26B0;
const LATE: u32 = 0x800A_26BC;
const PADS_READ: u32 = 0x800A_26B8;

#[derive(Clone, Debug)]
struct World {
    seed: u64,
    flags: [bool; 9],
    /// What is on the RSP's queue, and what it says when it is spoken to.
    messages: Vec<u32>,
    says: Vec<Vec<u32>>,
    /// The device registers.
    status: Vec<u32>,
    ai_status: Vec<u32>,
    ai_length: Vec<u32>,
    /// The clock, and how far it goes on with each look.
    count: u32,
    step: u32,
    /// How often the counter has gone round.
    round: u32,
    time: i32,
    next: Option<i32>,
    task_flags: [u32; 2],
    turn: u16,
    list: u32,
    wants: i32,
    least: i32,
    most: u32,
    client: bool,
    pads: bool,
    pads_read: bool,
    paused: bool,
}

fn world() -> BoxedStrategy<World> {
    let done = || prop_oneof![3 => Just(1u32), 1 => Just(4u32)];
    let says = (prop::collection::vec(prop_oneof![2 => Just(2u32), 1 => 0u32..7], 0..2), done(), prop::collection::vec(1u32..5, 0..2)).prop_map(|(mut a, b, c)| {
        a.push(b);
        a.extend(c);
        a
    });
    let status = (prop::collection::vec(prop_oneof![0u32..0x200, any::<u32>()], 0..2), any::<u32>()).prop_map(|(mut v, x)| {
        v.push(x & !0x1C | 1);
        v
    });
    let ai = (prop::collection::vec(any::<u32>(), 0..2), any::<u32>()).prop_map(|(mut v, x)| {
        v.push(x >> 1);
        v
    });
    (
        (any::<u64>(), prop::array::uniform9(any::<bool>()), prop::collection::vec(prop_oneof![2 => Just(1u32), 1 => 0u32..7], 0..4), prop::collection::vec(says, 1..3)),
        (status, ai, prop::collection::vec(0u32..0x3000, 1..3)),
        (0u32..0x4000_0000, 2_000_000u32..4_000_000, prop_oneof![4 => -5000i32..0, 1 => 0i32..5000], prop_oneof![1 => Just(None), 4 => (-60_000i32..60_000).prop_map(Some)]),
        ([0u32..0x400, 0u32..0x400], 0u16..3, 0u32..2),
        (prop_oneof![4 => 0i32..1500, 1 => -200i32..100], prop_oneof![1 => Just(0i32), 3 => 0i32..600], 100u32..600, any::<bool>()),
        (any::<bool>(), any::<bool>(), prop::bool::weighted(0.1)),
    )
        .prop_map(|((seed, flags, messages, says), (status, ai_status, ai_length), (count, step, time, next), (task_flags, turn, list), (wants, least, most, client), (pads, pads_read, paused))| {
            let mut w = World { seed, flags, messages, says, status, ai_status, ai_length, count, step, round: 0, time, next, task_flags: task_flags.map(|f| f & !4), turn, list, wants, least, most, client, pads, pads_read, paused };
            // (There is one list; the words after it are the buffers', so a second one, 1, is
            // the first buffer's record, which can't be used any more: func_800073A4's test.)
            w.list = 0;
            // The sound has the RSP: the picture hasn't.
            w.flags[1] &= !w.flags[4];
            w
        })
        .boxed()
}

/// The clock's units of 64/3000 counts.
fn units(w: &World) -> u64 {
    (u64::from(w.round) << 32 | u64::from(w.count)) * 64 / 3000
}

fn put(w: &World) -> State {
    let mut s = state(w.seed);
    for (a, &on) in FLAGS.into_iter().zip(&w.flags) {
        wr(&mut s, a, u32::from(on));
    }
    wr(&mut s, STARTED, (w.seed >> 3) as u32 & 1);
    put_queue(&mut s, RSP_QUEUE, RSP_OF, &w.messages, 0x8030_0000);
    put_queue(&mut s, PAD_QUEUE, PAD_OF, &[7; 60], 0x8030_1000);
    put_queue(&mut s, ACCESS, 1, &[0], 0x8014_C3B0);
    put_queue(&mut s, 0x800B_0498, 8, &[1, 2, 3], 0x8030_1200);
    wr(&mut s, 0x800A_7EC0, 1);
    for (k, (at, pointer)) in [(PICTURE_TASK, 0x8014_88C0), (SOUND_TASK, 0x8009_A310)].into_iter().enumerate() {
        for i in 0..16 {
            wr(&mut s, at + 4 * i, 0x8020_0000 + 0x100 * i + (w.seed as u32 >> 8 & 0xF8));
        }
        wr(&mut s, at + 4, w.task_flags[k]);
        wr(&mut s, pointer, at);
    }
    // The sound's block: its lists and buffers.
    wr(&mut s, AUDIO, COMMANDS);
    for k in 0..3 {
        let b = BUFFERS + 0x20 * k;
        wr(&mut s, AUDIO + 4 + 4 * k, b);
        wr(&mut s, b, 0x8022_0000 + 0x4000 * k + (w.seed as u32 >> 16 & 0x1FF0));
        wh(&mut s, b + 4, w.seed as u16 & 0x3FF0);
    }
    s.randomise_memory(w.seed ^ 0x7488, COMMANDS, 0x200);
    wh(&mut s, TURN, w.turn);
    wr(&mut s, LIST, w.list);
    wr(&mut s, 0x800A_FE90, w.wants as u32);
    wr(&mut s, 0x800A_FE8C, w.least as u32);
    wr(&mut s, 0x800A_FAC0, 0);
    wr(&mut s, 0x800A_FAC4, 0);
    wr(&mut s, 0x8009_A2C8, w.seed as u32 & 3);
    wr(&mut s, PAUSED, u32::from(w.paused));
    // The driver: one client that is never due, or none.
    s.randomise_memory(w.seed ^ 0x7489, DRIVER, 0x200);
    wr(&mut s, 0x800A_6990, DRIVER);
    for (off, v) in [(0, if w.client { DRIVER + 0x80 } else { 0 }), (4, 0), (0x14, 0), (0x20, 1000), (0x38, OUTPUT), (0x44, 22050), (0x48, w.most), (0x80, 0), (0x88, ANY), (0x90, 0x1000_0000)] {
        wr(&mut s, DRIVER + off, v);
    }
    (wr(&mut s, OUTPUT + 4, ANY), wr(&mut s, OUTPUT + 8, ANY));
    // Nothing is asked for and nothing played.
    for k in 0..8 {
        for base in [WANTED, PLAYED] {
            (wr(&mut s, base + 0x20 * k, u32::MAX), wr(&mut s, base + 0x20 * k + 4, u32::MAX), wr(&mut s, base + 0x20 * k + 8, 0));
        }
    }
    wd(&mut s, FRAME_TIME, 1.0 / 60.0);
    // The clock.
    let now = units(w) as i64;
    s.rdram.mem().write_u64(TIME, (now + i64::from(w.time)).max(0) as u64);
    s.rdram.mem().write_u64(NEXT, w.next.map_or(0, |d| (now + i64::from(d)).max(1) as u64));
    (wr(&mut s, 0x800A_675C, w.round), wr(&mut s, 0x800A_6760, w.count));
    // The controllers.
    wb(&mut s, 0x800A_26D0, w.seed as u8 & 0xFE | u8::from(w.pads));
    wr(&mut s, PADS_READ, u32::from(w.pads_read));
    s.randomise_memory(w.seed ^ 0xE0B4, PADS, 0x20);
    s.randomise_memory(w.seed ^ 0xE0B5, 0x8014_9C70, 0x40);
    wb(&mut s, 0x8014_9CB0, 1);
    wb(&mut s, 0x8014_9CB1, 4);
    for k in 0..4 {
        s.randomise_memory(w.seed ^ 0x16A8, game::channels::CHANNELS + 0x1C * k, 0x1C);
        wr(&mut s, game::channels::CHANNELS + 0x1C * k + 0x10, 0);
        wr(&mut s, 0x800D_B910 + 4 * k, 0);
    }
    s
}

/// The words the devices were given.
type Written = Vec<(u32, u32)>;

fn run(name: &str, port: RecompFn, w: &World, s: &State) -> Result<(State, Written), TestCaseError> {
    let _q = mq::install();
    let (_d, model) = hw::install_devices(&[(hw::SP_STATUS, w.status.clone()), (hw::AI_STATUS, w.ai_status.clone()), (hw::SI_STATUS, vec![0])]);
    model.borrow_mut().rsp_says(RSP_QUEUE, w.says.clone());
    let _l = hw::install_ai_length(w.ai_length.clone());
    let _c = hw::install_count((0..12).map(|k| w.count + k * w.step).collect());
    let (_i, _) = hw::install_int_mask(0x3F);
    let _any = doubles::install("func_800827C0", move |m, ctx| {
        let g = &ctx.gpr;
        // (The output's commands: two of them.)
        let answer = if g[A0] == sext(OUTPUT) && g[A1] != 6 { Some(m.read_u32(g[SP] as u32 + 0x10) + 16) } else { None };
        doubles::clobber_caller_saved(ctx, &[]);
        if let Some(x) = answer {
            ctx.gpr[V0] = sext(x);
        }
    });
    let after = compare(name, port, s).map_err(|d| TestCaseError::fail(d.to_string()))?;
    let written = model.borrow().writes.clone();
    Ok((after, written))
}

fn flag(s: &State, a: u32) -> u32 {
    word(s, a)
}

/// The words written to the RSP's status, in order.
fn told(written: &Written) -> Vec<u32> {
    written.iter().filter(|x| x.0 == hw::SP_STATUS && [hw::SP_STARTS, hw::SP_YIELDS].contains(&x.1)).map(|x| x.1).collect()
}

/// What the messages on the queue do to the [`FLAGS`] (func_8002E2FC).
fn noted(flags: &[u32; 9], messages: &[u32], status: &[u32]) -> [u32; 9] {
    let mut f = *flags;
    let mut looks = status.iter().cycle();
    for &x in messages {
        if x == 2 {
            f[8] = 0;
        }
        if x != 1 && x != 4 {
            continue;
        }
        if f[4] != 0 {
            f[5] = 1;
        } else if f[2] != 0 {
            f[2] = 0;
            if looks.next().unwrap() & 0x100 != 0 {
                (f[3], f[1]) = (1, 0);
            }
            f[6] = 1;
        } else if f[1] != 0 {
            (f[0], f[1], f[7]) = (1, 0, 0);
        }
    }
    f
}

fn flags(s: &State) -> [u32; 9] {
    FLAGS.map(|a| flag(s, a))
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2048))]

    #[test]
    fn func_8002E2FC(w in world(), more in prop::collection::vec(0u32..6, 0..5)) {
        let mut w = w;
        w.messages.extend(more);
        let s = put(&w);
        let (after, written) = run("func_8002E2FC", misc::func_8002E2FC, &w, &s)?;
        prop_assert!(written.is_empty());
        prop_assert_eq!(word(&after, RSP_QUEUE + 8), 0);
        prop_assert_eq!(flags(&after), noted(&flags(&s), &w.messages, &w.status));
    }

    #[test]
    fn func_8002E5D4(w in world()) {
        let mut w = w;
        w.flags[4] |= !w.flags[5];
        w.flags[1] &= !w.flags[4];
        let (after, written) = run("func_8002E5D4", misc::func_8002E5D4, &w, &put(&w))?;
        prop_assert_eq!([flag(&after, SOUND_DONE), flag(&after, STARTED)], [1, 0]);
        prop_assert_eq!(told(&written), vec![hw::SP_STARTS]);
    }

    #[test]
    fn func_8002E644(w in world()) {
        let s = put(&w);
        let (after, written) = run("func_8002E644", misc::func_8002E644, &w, &s)?;
        prop_assert_eq!([flag(&after, SOUND_RUNS), flag(&after, SOUND_DONE)], [1, 0]);
        if w.flags[1] {
            prop_assert_eq!(told(&written), vec![hw::SP_YIELDS]);
            prop_assert_eq!([flag(&after, GIVEN), flag(&after, ASKED), word(&after, RSP_QUEUE + 8)], [0, 0, 0]);
        } else {
            prop_assert!(written.is_empty());
            prop_assert_eq!(flags(&after)[..4].to_vec(), flags(&s)[..4].to_vec());
        }
    }

    #[test]
    fn func_8002E6E0(w in world()) {
        let s = put(&w);
        let (after, written) = run("func_8002E6E0", misc::func_8002E6E0, &w, &s)?;
        let was = flags(&s);
        prop_assert_eq!([flag(&after, SOUND_RUNS), flag(&after, GAVE_WAY)], [0, 0]);
        if was[3] != 0 {
            prop_assert_eq!(told(&written), vec![hw::SP_STARTS]);
            prop_assert_eq!([flag(&after, PICTURE_RUNS), flag(&after, PICTURE_DONE)], [1, 0]);
        } else {
            prop_assert!(written.is_empty());
            prop_assert_eq!([flag(&after, PICTURE_RUNS), flag(&after, PICTURE_DONE), flag(&after, FRAME_WAITS)], if was[0] != 0 { [was[1], 1, was[7]] } else { [0, 1, 0] });
        }
    }

    /// While the sound has the RSP the picture waits for its frame to be made: the sound
    /// isn't paused then, or it would for ever.
    #[test]
    fn func_8002E548(w in world()) {
        let mut w = w;
        w.paused &= !w.flags[4];
        let (after, written) = run("func_8002E548", misc::func_8002E548, &w, &put(&w))?;
        prop_assert_eq!([flag(&after, SOUND_RUNS), flag(&after, PICTURE_RUNS), flag(&after, PICTURE_DONE)], [0, 1, 0]);
        let told = told(&written);
        prop_assert_eq!(told.last(), Some(&hw::SP_STARTS));
        prop_assert_eq!(told.len() > 1, w.flags[4]);
    }

    #[test]
    fn func_80007488(w in world(), k in 0u32..3) {
        let mut w = w;
        w.flags[4] |= !w.flags[5];
        w.flags[1] &= !w.flags[4];
        w.list = (w.seed >> 40) as u32 & 1;
        // (Its second list is where the first buffer's pointer is.)
        let mut s = put(&w);
        if w.list == 1 {
            wr(&mut s, AUDIO + 4, COMMANDS + 0x1000);
        }
        let buffer = BUFFERS + 0x20 * k;
        s.ctx.gpr[A0] = sext(buffer);
        let (after, written) = run("func_80007488", misc::func_80007488, &w, &s)?;
        let asked = (w.wants as u32).wrapping_sub(w.ai_length[0] / 4).wrapping_add(96) & 0xFFF0;
        let samples = i32::from(asked as u16 as i16).max(w.least);
        prop_assert_eq!(half(&after, buffer + 4), samples as u16);
        let list = COMMANDS + 0x1000 * w.list;
        let rounds = if w.client { (samples.max(0) as u32).div_ceil(w.most) } else { 0 };
        // (Each round: a command, and the output's two.)
        prop_assert_eq!([word(&after, SOUND_TASK + 0x30), word(&after, SOUND_TASK + 0x34)], [list, 24 * rounds]);
        prop_assert_eq!(told(&written), vec![hw::SP_STARTS]);
    }

    #[test]
    fn func_800073A4(w in world()) {
        let mut w = w;
        if w.turn != 0 {
            w.list = (w.seed >> 40) as u32 & 1;
        }
        let s = put(&w);
        let (after, written) = run("func_800073A4", misc::func_800073A4, &w, &s)?;
        prop_assert_eq!(word(&after, 0x800B_05B0), word(&s, 0x800B_05B0).wrapping_add(1));
        if w.paused {
            prop_assert!(written.is_empty());
            prop_assert_eq!(half(&after, TURN), w.turn);
            return Ok(());
        }
        prop_assert_eq!([u32::from(half(&after, TURN)), word(&after, LIST), word(&after, 0x8009_A2C8)], [u32::from(w.turn + 1) % 3, 0, 0]);
        prop_assert_eq!([flag(&after, SOUND_RUNS), flag(&after, SOUND_DONE)], [0, 1]);
        // The buffer is played, unless the hardware is full.
        let buffer = BUFFERS + 0x20 * u32::from(w.turn);
        let ai: Vec<_> = written.iter().filter(|x| x.0 >> 16 == 0xA450).collect();
        if w.ai_status[0] & 0x8000_0000 == 0 {
            let bytes = (i32::from(half(&after, buffer + 4) as i16) * 4) as u32;
            prop_assert_eq!(ai.len(), 2);
            prop_assert_eq!(*ai[1], (hw::AI_DRAM_ADDR + 4, bytes));
        } else {
            prop_assert!(ai.is_empty());
        }
    }

    #[test]
    fn func_8002E0B4(w in world()) {
        let s = put(&w);
        let (after, _) = run("func_8002E0B4", misc::func_8002E0B4, &w, &s)?;
        let took = u32::from(w.pads && !w.pads_read);
        prop_assert_eq!(word(&after, PAD_QUEUE + 8), 60 - took);
        prop_assert_eq!(word(&after, PADS_READ), if w.pads { 0 } else { u32::from(w.pads_read) });
        if took == 0 {
            prop_assert!((0..24).all(|k| byte(&after, PADS + k) == byte(&s, PADS + k)));
        }
    }

    #[test]
    fn func_8002E124(w in world(), long in prop_oneof![2 => Just(None), 1 => (1u32..100_000, 0u32..0x4000_0000).prop_map(Some), 2 => (prop::sample::select(vec![(93u32, 0xC000_0000u32), (375, 0)]), -1_500_000i32..1_500_000).prop_map(|((round, count), by)| Some((round, count.saturating_add_signed(by))))]) {
        let mut w = w;
        // (The game has run for hours; or its time is about to need, or has just needed, another high word: 0xC000_0000 counts after 93 rounds are 2 * 2^32 units.)
        if let Some((round, count)) = long {
            (w.round, w.count) = (round, count);
        }
        let s = put(&w);
        let (after, written) = run("func_8002E124", misc::func_8002E124, &w, &s)?;
        let (now, was, next) = (units(&w), double(&s, TIME), double(&s, NEXT));
        prop_assert_eq!(double(&after, 0x800A_26A8), was);
        let now = now.max(was);
        prop_assert_eq!(double(&after, TIME), now);
        let begun = if next == 0 { now + 0xBEB6 } else { next };
        let due = now > begun;
        let room = w.ai_status[0] & 0x8000_0000 == 0;
        let full = u64::from(due) * if room { 0xBEB6 } else { 0x5F5B };
        // (The next is from the one before, not from now.)
        prop_assert_eq!(double(&after, NEXT), begun + full);
        prop_assert_eq!(word(&after, LATE), word(&s, LATE) + u32::from(due && now - begun > 0xBEB6));
        prop_assert_eq!(word(&after, 0x800B_05B0) != word(&s, 0x800B_05B0), due && room);
        prop_assert_eq!(written.is_empty(), !(due && room) || w.paused && !w.pads);
    }
}

// ---- waits, and what is done only if ----

/// Whether there is sound.
const SOUND_ON: u32 = 0x8009_A2B8;

/// A world in which the message waited for comes: it is there, or it comes when the
/// picture goes on after a frame of sound, which is due.
fn awaited() -> BoxedStrategy<(World, bool, bool)> {
    (world(), any::<bool>(), prop::bool::weighted(0.8))
        .prop_map(|(mut w, late, waits)| {
            // The picture runs, nothing else does.
            (w.flags[1], w.flags[2], w.flags[4]) = (true, false, false);
            if late {
                w.messages.retain(|x| ![1, 2, 4].contains(x));
                w.next = Some(-1 - w.next.unwrap_or(7).abs());
                w.paused = false;
                w.ai_status[0] &= 0x7FFF_FFFF;
                // (Enough of each, whoever has the RSP meanwhile.)
                w.says.iter_mut().for_each(|x| x.extend([2, 1, 1]));
            } else {
                w.messages.extend([1, 2]);
            }
            (w, late, waits)
        })
        .boxed()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2048))]

    #[test]
    fn func_8002DFBC((w, late, waits) in awaited()) {
        let mut w = w;
        w.flags[7] = waits;
        let s = put(&w);
        let (after, written) = run("func_8002DFBC", misc::func_8002DFBC, &w, &s)?;
        prop_assert_eq!(word(&after, FRAME_WAITS), 1);
        if !waits {
            prop_assert!(written.is_empty());
            prop_assert_eq!(word(&after, RSP_QUEUE + 8), w.messages.len() as u32);
        } else if late {
            prop_assert_ne!(word(&after, 0x800B_05B0), word(&s, 0x800B_05B0));
        }
    }

    #[test]
    fn func_8002E034((w, late, waits) in awaited()) {
        let mut w = w;
        w.flags[8] = waits;
        let mut s = put(&w);
        wr(&mut s, 0x800A_2698, w.seed as u32);
        let (after, written) = run("func_8002E034", misc::func_8002E034, &w, &s)?;
        prop_assert_eq!([word(&after, RDP_WAITS), word(&after, 0x800A_2698)], [1, 0]);
        if !waits {
            prop_assert!(written.is_empty());
            prop_assert_eq!(word(&after, RSP_QUEUE + 8), w.messages.len() as u32);
        } else if late {
            prop_assert_ne!(word(&after, 0x800B_05B0), word(&s, 0x800B_05B0));
        }
    }

    #[test]
    fn func_80008F28(w in world(), on in prop_oneof![1 => Just(0u32), 2 => Just(1u32), 1 => any::<u32>()]) {
        let mut s = put(&w);
        wr(&mut s, SOUND_ON, on);
        let (after, _) = run("func_80008F28", misc::func_80008F28, &w, &s)?;
        prop_assert_eq!(double(&after, 0x800A_26A8), double(&s, if on != 0 { TIME } else { 0x800A_26A8 }));
    }

    /// Whether the picture is still at it, and each wait once for a picture.
    #[test]
    fn func_80085E20((w, late, waits) in awaited(), rdp: bool, had: [bool; 2]) {
        let mut w = w;
        (w.flags[7], w.flags[8]) = (waits, rdp);
        let mut s = put(&w);
        for (a, v) in [(0x800A_6780, had[0]), (0x800A_68A0, had[1])] {
            wr(&mut s, a, u32::from(v));
        }
        let (after, _) = run("func_80085E20", misc::func_80085E20, &w, &s)?;
        prop_assert_eq!([0x8011_8950, 0x800A_6780, 0x800A_68A0].map(|a| word(&after, a)), [u32::from(waits || rdp), 1, 1]);
        // (The RSP's message may come while the RDP is waited for: then the frame doesn't wait again.)
        prop_assert!(had[0] || word(&after, FRAME_WAITS) == 1 || rdp && !had[1]);
        prop_assert!(had[1] || word(&after, RDP_WAITS) == 1);
        prop_assert!(!late || !waits || had[0] || word(&after, 0x800B_05B0) != word(&s, 0x800B_05B0));
    }

    /// Five frames of sound pass if any sound was in use.
    #[test]
    fn func_80007E80(w in world(), used in prop::collection::vec(prop_oneof![3 => Just(0u32), 1 => any::<u32>()], 31), none: bool, a0: u32) {
        let used = if none { vec![0; 31] } else { used };
        let any = used.iter().any(|&x| x != 0);
        let mut s = put(&w);
        // (Else it has no end.)
        wr(&mut s, SOUND_ON, u32::from(any));
        for (k, &x) in (0..).zip(&used) {
            wr(&mut s, 0x8009_A32C + 4 * k, x);
        }
        s.ctx.gpr[A0] = sext(a0);
        let (after, _) = run("func_80007E80", misc::func_80007E80, &w, &s)?;
        prop_assert!((0..31).all(|k| word(&after, 0x8009_A32C + 4 * k) == 0));
        prop_assert_eq!(word(&after, 0x800B_05B0), if any { 5 } else { word(&s, 0x800B_05B0) });
    }

    /// The heap's level, and what goes with what was above it.
    #[test]
    fn func_8002FA00((w, _, waits) in awaited(), used in prop::collection::vec(prop_oneof![5 => Just(0u32), 1 => any::<u32>()], 31), [level, to] in [0u32..10, 0u32..10], waited: bool, ends in prop::array::uniform11(0x8030_0000u32..0x8032_0000)) {
        let any = used.iter().any(|&x| x != 0);
        let mut w = w;
        w.flags[8] = waits;
        let mut s = put(&w);
        wr(&mut s, SOUND_ON, u32::from(any));
        for (k, &x) in (0..).zip(&used) {
            wr(&mut s, 0x8009_A32C + 4 * k, x);
        }
        let (cache, many) = (game::loader::TEXTURE_CACHE, 1700);
        for k in 0..many {
            wr(&mut s, cache + 4 * k, if k % 5 == 0 { 0 } else { 0x8030_0000 + (k.wrapping_mul(0x9E37_79B1) >> 15) });
        }
        // (With the word before the first, which a level 0 reads.)
        let cursors = game::heap::CURSORS;
        for (k, &x) in (0..).zip(&ends) {
            wr(&mut s, cursors - 4 + 4 * k, x);
        }
        wr(&mut s, game::heap::LEVEL, level);
        (wr(&mut s, 0x800A_68A0, u32::from(waited)), wr(&mut s, 0x800A_2864, w.seed as u32));
        s.ctx.gpr[A0] = sext(to);
        let (after, _) = run("func_8002FA00", misc::func_8002FA00, &w, &s)?;
        let from = ends[to as usize];
        prop_assert_eq!([word(&after, game::heap::LEVEL), word(&after, 0x800A_2864)], [to, 0]);
        for k in 0..10u32 {
            let want = if k == to { from } else if k > to { 0 } else { ends[k as usize + 1] };
            prop_assert_eq!(word(&after, cursors + 4 * k), want, "{}", k);
        }
        for k in 0..many {
            let x = word(&s, cache + 4 * k);
            prop_assert_eq!(word(&after, cache + 4 * k), if x > from { 0 } else { x });
        }
        prop_assert!((0..31).all(|k| word(&after, 0x8009_A32C + 4 * k) == 0));
        prop_assert_eq!(word(&after, 0x800A_68A0), u32::from(waited || level >= to));
        // (Waited for, and nothing that comes while the sounds go says it is there again.)
        prop_assert!(waited || level < to || any || word(&after, RDP_WAITS) == 1);
    }

    /// A new saved block, there or anywhere.
    #[test]
    fn func_80039478(w in world(), own: bool, on: bool) {
        const BLOCK: u32 = 0x8011_3680;
        let mut s = put(&w);
        wr(&mut s, SOUND_ON, u32::from(on));
        wr(&mut s, 0x800A_497C, w.seed as u32);
        let p = if own { BLOCK } else { 0x8034_0000 };
        for a in [BLOCK, p] {
            s.randomise_memory(w.seed ^ 0x9478, a, 0x400);
        }
        s.ctx.gpr[A0] = sext(p);
        let (after, _) = run("func_80039478", misc::func_80039478, &w, &s)?;
        let time = word(&s, 0x800A_AAF8);
        prop_assert_eq!([word(&after, p + 4), word(&after, p + 8), word(&after, p + 0xC), word(&after, p + 0x10)], [0x01E1_C800, 0x13, 0x0703_0100, 0x2_2E01]);
        for k in 0..25u32 {
            let own = byte(&s, 0x800A_21B8 + 12 * k + 0xA);
            for j in 0..2 {
                prop_assert_eq!([word(&after, p + 0xC4 + 8 * k + 4 * j), word(&after, p + 0x18C + 8 * k + 4 * j)], [time; 2]);
                prop_assert_eq!([byte(&after, p + 0x380 + 2 * k + j), byte(&after, p + 0x3B2 + 2 * k + j)], [own; 2]);
            }
            prop_assert!((0..6).all(|i| [0x254, 0x2EA].iter().all(|off| byte(&after, p + off + 6 * k + i) == b'A')));
        }
        // The checksum and the players are the game's own block's.
        prop_assert_eq!(word(&after, p), if own { word(&after, BLOCK) } else { 0 });
        prop_assert!((0..4).all(|k| word(&after, BLOCK + 0x14 + 0x2C * k + 0x14) == 0x2_2E01));
        prop_assert_eq!(word(&after, p + 0x3EC), if own { word(&after, BLOCK + 0x3EC) } else { word(&after, p + 0x3EC) });
        prop_assert_eq!(word(&after, 0x800A_497C), 0);
    }

    #[test]
    fn func_800392A4(w in world()) {
        let s = put(&w);
        let (after, _) = run("func_800392A4", misc::func_800392A4, &w, &s)?;
        prop_assert_eq!([word(&after, PAD_QUEUE + 8), word(&after, PADS_READ)], [60 - u32::from(!w.pads_read), u32::from(w.pads_read)]);
        if w.pads_read {
            prop_assert!((0..24).all(|k| byte(&after, PADS + k) == byte(&s, PADS + k)));
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    /// The three pictures, black: small ones, or large ones with the two rows before them.
    #[test]
    fn func_80039B70(w in world(), size in prop::sample::select(vec![0x60_0000u32, 0x70_0000, 0x7F_FFF0, 0x80_0000]), on: bool) {
        let mut s = put(&w);
        wr(&mut s, SOUND_ON, u32::from(on));
        wr(&mut s, 0x8000_0318, size);
        let (long, before) = if size < 0x80_0000 { (0x2_5800, 0) } else { (0x9_6000, 0x1400) };
        let first = 0x8000_0000 + size - 3 * (long + before);
        for a in (first - 0x40..0x8000_0000 + size).step_by(0x40) {
            wr(&mut s, a, 0xA5A5_0000 | a >> 4 & 0xFFFF);
        }
        let (after, _) = run("func_80039B70", misc::func_80039B70, &w, &s)?;
        prop_assert_eq!([0, 1, 2].map(|k| word(&after, 0x8011_4530 + 4 * k)), [1, 2, 3].map(|k| 0x8000_0000 + size - k * (long + before) + before));
        prop_assert_eq!(word(&after, first - 0x40), word(&s, first - 0x40));
        prop_assert!((first..0x8000_0000 + size).step_by(0x40).all(|a| word(&after, a) == 0));
    }

    /// Any number of bytes, about the 64 KB of a piece too.
    #[test]
    fn func_8003140C(w in world(), off in 0u32..8, n in prop_oneof![1 => Just(0u32), 2 => 0u32..100, 3 => 0xFFF0u32..0x1_0010, 1 => Just(0x1_0000u32), 2 => 0x1_FFF0u32..0x2_0010, 1 => 0u32..0x2_8000], b: u32, on: bool) {
        let mut s = put(&w);
        wr(&mut s, SOUND_ON, u32::from(on));
        let p = 0x8034_0000 + off;
        for (r, v) in [(A0, p), (A1, b), (A2, n)] {
            s.ctx.gpr[r] = sext(v);
        }
        let (after, _) = run("func_8003140C", misc::func_8003140C, &w, &s)?;
        prop_assert_eq!(after.ctx.gpr[V0], sext(p));
        for k in [0, 1, 0xFFFF, 0x1_0000, 0x1_FFFF, 0x2_0000, n.wrapping_sub(1), n] {
            if k < 0x2_8000 {
                prop_assert_eq!(byte(&after, p + k), if k < n { b as u8 } else { byte(&s, p + k) }, "{:#X}", k);
            }
        }
    }
}

// ---- func_80008090: the eight channels ----

const WANTED: u32 = 0x800D_2038;
const PLAYED: u32 = 0x800D_1F38;
const FRAME_TIME: u32 = 0x8012_0BF0;
const FRAME: u32 = 0x8012_0BE8;
const ECHO: u32 = 0x8009_A320;
const ECHO_TO: u32 = 0x8009_A324;
const LOUDEST: u32 = 0x8009_A328;

const BANK: u32 = 0x8030_2000;
const INSTRUMENT: u32 = 0x8030_2100;
const SOUNDS: u32 = 0x8030_2200;
const PLAYER: u32 = 0x8030_2400;
const RECORDS: u32 = 0x8030_2800;
const VOICES: u32 = 0x8030_3000;
const TABLES: u32 = 0x8030_3800;
const EVENTS: u32 = 0x8030_4000;

#[derive(Clone, Debug)]
struct Channel {
    /// The handles and sounds: -1 none.
    wanted: [i32; 2],
    played: [i32; 2],
    place: bool,
    /// How many frames ago it was asked for.
    ago: i32,
    priority: [u32; 2],
    pitch: [f32; 2],
    volume: [i32; 2],
    side: [u16; 2],
}

fn pair<T: std::fmt::Debug + 'static>(a: impl Strategy<Value = T> + 'static, b: impl Strategy<Value = T> + 'static) -> BoxedStrategy<[T; 2]> {
    (a, b).prop_map(|(a, b)| [a, b]).boxed()
}

fn channel() -> BoxedStrategy<Channel> {
    let handle = || prop_oneof![2 => Just(-1i32), 3 => 0i32..8];
    // (What a request leaves, func_80008760: -2, to begin.)
    let asked = prop_oneof![3 => handle(), 2 => Just(-2i32)];
    let sound = || prop_oneof![1 => Just(-1i32), 3 => 0i32..7, 1 => Just(0x1_8002i32)];
    let volume = prop_oneof![3 => 0i32..0x8000, 1 => -5i32..5, 1 => 0i32..600];
    let pitch = prop_oneof![1 => Just(1.0f32), 3 => 0.0f32..3.0, 1 => -1.0f32..0.6];
    (
        (pair(asked, sound()), pair(handle(), sound()), prop::bool::weighted(0.4), any::<bool>()),
        (prop_oneof![1 => 0i32..4, 1 => Just(5i32)], pair(prop_oneof![1 => Just(0u32), 2 => any::<u32>()], prop_oneof![1 => Just(0u32), 2 => 1u32..300])),
        ([pitch.clone(), pitch], [volume.clone(), volume], [any::<u16>(), any::<u16>()], prop::array::uniform3(prop::bool::weighted(0.4))),
    )
        .prop_map(|((wanted, played, same, place), (ago, priority), (mut pitch, mut volume, mut side, alike))| {
            if alike[0] {
                pitch[1] = pitch[0];
            }
            if alike[1] {
                volume[1] = volume[0];
            }
            if alike[2] {
                side[1] = side[0];
            }
            Channel { wanted, played: if same && wanted[0] != -2 { [wanted[0], played[1]] } else { played }, place, ago, priority, pitch, volume, side }
        })
        .boxed()
}

#[derive(Clone, Debug)]
struct Channels {
    seed: u64,
    all: Vec<Channel>,
    /// Each record: its state, whether it is in use, whether its voice is there, and
    /// where that is against its end.
    records: Vec<(u32, bool, bool, i32)>,
    events: u32,
    echo: [u8; 2],
    loudest: i32,
    frame: u32,
    time: f64,
}

fn channels() -> BoxedStrategy<Channels> {
    let byte = || prop_oneof![1 => any::<u8>(), 1 => 0u8..20, 1 => 240u8..=255];
    (
        (any::<u64>(), prop::collection::vec(channel(), 8), prop::collection::vec((prop_oneof![1 => Just(0u32), 1 => Just(2u32), 3 => 0u32..5], any::<bool>(), prop::bool::weighted(0.7), -2i32..3), 8)),
        (prop_oneof![5 => Just(80u32), 1 => 0u32..12], prop_oneof![1 => byte().prop_map(|b| [b, b]), 3 => [byte(), byte()], 1 => (any::<u8>(), 0u8..18).prop_map(|(a, d)| [a, a.saturating_add(d)]), 1 => (any::<u8>(), 0u8..18).prop_map(|(a, d)| [a, a.saturating_sub(d)])]),
        (prop_oneof![2 => Just(32000i32), 1 => 31_998i32..32_002, 2 => 0i32..32_000], any::<u32>(), 0.001f64..0.1),
    )
        .prop_map(|((seed, all, records), (events, echo), (loudest, frame, time))| Channels { seed, all, records, events, echo, loudest, frame, time })
        .boxed()
}

fn put_channels(c: &Channels) -> State {
    let mut s = state(c.seed);
    s.randomise_memory(c.seed ^ 0x8090, BANK, 0x2000);
    wb(&mut s, ECHO, c.echo[0]);
    wb(&mut s, ECHO_TO, c.echo[1]);
    wr(&mut s, LOUDEST, c.loudest as u32);
    wr(&mut s, FRAME, c.frame);
    wd(&mut s, FRAME_TIME, c.time);
    for (k, x) in (0u32..).zip(&c.all) {
        for (base, i) in [(WANTED, 0), (PLAYED, 1)] {
            let at = base + 0x20 * k;
            let [handle, sound] = if i == 0 { x.wanted } else { x.played };
            let words = [handle as u32, sound as u32, u32::from(x.place), c.frame.wrapping_sub(x.ago as u32), x.priority[i], x.pitch[i].to_bits(), x.volume[i] as u32, u32::from(x.side[i]) << 16 | 0x5A5A];
            for (off, v) in (0..).zip(words) {
                wr(&mut s, at + 4 * off, v);
            }
        }
    }
    // The sounds: one bank, seven sounds in its first instrument.
    wr(&mut s, 0x800A_FA54, BANK);
    wr(&mut s, 0x8009_A330, BANK);
    wr(&mut s, BANK + 0xC, INSTRUMENT);
    wh(&mut s, INSTRUMENT + 0xE, 6);
    for k in 0..6 {
        wr(&mut s, INSTRUMENT + 0x10 + 4 * k, SOUNDS + 0x10 * k);
    }
    // The player, its records and its free events.
    wr(&mut s, 0x8009_A2BC, PLAYER);
    wr(&mut s, PLAYER + 0x40, RECORDS);
    wr(&mut s, PLAYER + 0x44, 8);
    for (k, &(kind, used, there, end)) in (0u32..).zip(&c.records) {
        let (r, v, t) = (RECORDS + 0x30 * k, VOICES + 0x80 * k, TABLES + 0x20 * k);
        wr(&mut s, r + 8, if there { v } else { 0 });
        wr(&mut s, r + 0x1C, u32::from(used));
        wr(&mut s, r + 0x28, kind);
        wr(&mut s, v + 0x38, t);
        let (from, long) = (0x0040_0000, 0x1230 + 0x10 * k);
        (wr(&mut s, t, from), wr(&mut s, t + 4, long));
        wr(&mut s, v + 0x54, (from + long).wrapping_add(end as u32));
    }
    let q = PLAYER + 0x14;
    for (off, v) in [(0, if c.events == 0 { 0 } else { EVENTS }), (4, 0), (8, 0), (0xC, 0)] {
        wr(&mut s, q + off, v);
    }
    for k in 0..c.events {
        let at = EVENTS + 0x20 * k;
        wr(&mut s, at, if k + 1 < c.events { at + 0x20 } else { 0 });
        wr(&mut s, at + 4, if k == 0 { q } else { at - 0x20 });
    }
    s
}

/// How many events wait for the player.
fn waiting(s: &State) -> u32 {
    let (mut at, mut n) = (word(s, PLAYER + 0x1C), 0);
    while at != 0 {
        (at, n) = (word(s, at), n + 1);
    }
    n
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(8192))]

    #[test]
    fn func_80008090(c in channels()) {
        let (_i, _) = hw::install_int_mask(0x3F);
        let s = put_channels(&c);
        let after = compare("func_80008090", misc::func_80008090, &s).map_err(|d| TestCaseError::fail(d.to_string()))?;
        let [now, to] = c.echo.map(i32::from);
        // (15 more than 241 to 249 is more than a byte holds, which only 250 and on is looked
        // at for: it begins again from 0.)
        let more = if now < 250 { now + 15 & 0xFF } else { 255 };
        prop_assert_eq!(i32::from(byte(&after, ECHO)), if now < to { more.min(to) } else { (now - 15).max(to) });
        for (k, x) in (0u32..).zip(&c.all) {
            let wanted = WANTED + 0x20 * k;
            // Heard from a place and not asked for lately: quieter.
            let fades = x.place && x.ago > 1;
            let less = f64::from_bits(double(&s, 0x800A_81D8)) * c.time;
            let volume = if fades { ((f64::from(x.volume[0]) - less).trunc() as i32).max(0) } else { x.volume[0] };
            prop_assert_eq!(word(&after, wanted + 0x18) as i32, volume);
            if fades && volume == 0 {
                prop_assert_eq!([word(&after, wanted + 8), word(&after, wanted + 0xC)], [0, u32::MAX]);
            }
        }
        // Nothing wanted, nothing played: no event.
        if c.all.iter().all(|x| x.wanted == [-1, -1] && x.played[0] == -1) {
            prop_assert_eq!(waiting(&after), 0);
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2048))]

    #[test]
    fn func_80007818(c in channels(), k in 0u32..8, on in prop_oneof![1 => Just(0u32), 4 => Just(1u32), 1 => any::<u32>()]) {
        let (_i, _) = hw::install_int_mask(0x3F);
        let mut s = put_channels(&c);
        wr(&mut s, SOUND_ON, on);
        s.ctx.gpr[A0] = u64::from(k);
        let after = compare("func_80007818", misc::func_80007818, &s).map_err(|d| TestCaseError::fail(d.to_string()))?;
        for (j, x) in (0u32..).zip(&c.all) {
            prop_assert_eq!(word(&after, WANTED + 0x20 * j + 0x18), if j == k && on != 0 { 0 } else { x.volume[0] as u32 });
        }
        let stops = on != 0 && c.all[k as usize].wanted[0] >= 0 && c.events > 0;
        prop_assert_eq!(waiting(&after), u32::from(stops));
    }

    #[test]
    fn func_80007A80(c in channels(), on in prop_oneof![1 => Just(0u32), 4 => Just(1u32), 1 => any::<u32>()]) {
        let (_i, _) = hw::install_int_mask(0x3F);
        let mut s = put_channels(&c);
        wr(&mut s, SOUND_ON, on);
        let after = compare("func_80007A80", misc::func_80007A80, &s).map_err(|d| TestCaseError::fail(d.to_string()))?;
        for (j, x) in (0u32..).zip(&c.all) {
            prop_assert_eq!(word(&after, WANTED + 0x20 * j + 0x18), if on != 0 { 0 } else { x.volume[0] as u32 });
        }
        let stops = c.all.iter().filter(|x| on != 0 && !x.place && x.wanted[0] >= 0).count() as u32;
        prop_assert_eq!(waiting(&after), stops.min(c.events));
    }
}

const POOL_LIST: u32 = 0x8030_6000;
const POOL_ELEMS: u32 = 0x8030_7000;
/// func_8005F31C, a verified callback: `[elem + 0x14] += 1`, `[elem + 0x18] = arg`.
const MARK: u32 = 0x8005_F31C;

/// What the pause and its button look at.
#[derive(Clone, Debug)]
struct Pause {
    channels: Channels,
    held: u32,
    /// How many elements the pools have; the first is the judge's, unless there is none.
    counts: Vec<u32>,
    judge: bool,
    flagged: u32,
    /// The judge's halfword's bit 12, its flags.
    asks: bool,
    kind: u32,
    /// Paused already, 1 as it begins.
    on: u32,
    menu: u32,
    pads: [u32; 2],
    held_down: u32,
    /// The menu's: who has it, whether it is shut, the players.
    menus: [u32; 4],
}

fn pause() -> BoxedStrategy<Pause> {
    let buttons = || prop_oneof![1 => Just(0u32), 2 => Just(0x200u32), 1 => any::<u32>()];
    (
        (channels(), prop_oneof![4 => Just(0u32), 1 => any::<u32>()], prop::collection::vec(1u32..5, 1..4), prop::bool::weighted(0.9), any::<u32>()),
        (any::<bool>(), prop_oneof![4 => 0u32..0x10, 1 => any::<u32>()], prop_oneof![5 => Just(0u32), 1 => 1u32..4, 1 => any::<u32>()], prop_oneof![1 => Just(0u32), 3 => Just(1u32), 1 => any::<u32>()]),
        ([buttons(), buttons()], prop_oneof![1 => Just(0u32), 2 => Just(0x400u32), 1 => any::<u32>()]),
        (prop_oneof![4 => Just(0u32), 1 => Just(1u32)], 0u32..2, 0u32..4, 0u32..2).prop_map(<[u32; 4]>::from),
    )
        .prop_map(|((channels, held, counts, judge, flagged), (asks, kind, on, menu), (pads, held_down), menus)| Pause { channels, held, counts, judge, flagged, asks, kind, on, menu, pads, held_down, menus })
        .boxed()
}

/// That world, and the elements that are told.
fn put_pause(c: &Pause) -> (State, Vec<u32>) {
    let seed = c.channels.seed;
    let mut s = put_channels(&c.channels);
    wr(&mut s, SOUND_ON, 1);
    wr(&mut s, 0x800A_26F8, c.held);
    s.randomise_memory(seed ^ 0xF06C, POOL_LIST, 0x1800);
    s.randomise_memory(seed ^ 0xF06D, 0x8011_3680, 0x10);
    wr(&mut s, game::pools::POOLS, POOL_LIST);
    let mut there = vec![];
    for (k, &count) in (0u32..).zip(&c.counts) {
        let d = POOL_LIST + 0x100 + 0x40 * k;
        // (The first is the one func_8000D9A8 asks.)
        for (a, v) in [(POOL_LIST + 4 * k, d), (d, if k == 0 && c.judge { 0x4A64_6765 } else { k }), (d + 8, count), (d + 0xC, 0x68), (d + 0x10, POOL_ELEMS + 0x200 * k), (d + 0x24, MARK)] {
            wr(&mut s, a, v);
        }
        for i in 0..count {
            let (e, gone) = (POOL_ELEMS + 0x200 * k + 0x68 * i, c.flagged >> (4 * k + i) & 1 != 0);
            let asks = if c.asks && k == 0 && i == 0 { 0x1000 } else { 0 };
            wh(&mut s, e + 6, if gone { 0x100 } else { 0 } | asks);
            if !gone {
                there.push(e);
            }
        }
    }
    wr(&mut s, POOL_LIST + 4 * c.counts.len() as u32, 0);
    wr(&mut s, POOL_ELEMS + 8, c.kind);
    for (a, v) in [(0x800A_26F4, c.on), (0x8009_B7D8, c.menu), (0x800D_7700, c.pads[0]), (0x800D_7704, c.pads[1]), (0x800D_76F0, c.held_down)] {
        wr(&mut s, a, v);
    }
    for (a, v) in [0x800A_5998, 0x800A_59A0, 0x800A_52BC, 0x800A_59A8].into_iter().zip(c.menus) {
        wr(&mut s, a, v);
    }
    (s, there)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1024))]

    /// The pause: the sounds from nowhere silent, one asked for, every pool told.
    #[test]
    fn func_8002F06C(c in pause()) {
        // (Without a judge it looks at address 6.)
        let c = Pause { judge: c.judge || c.held == 0, ..c };
        let (_i, _) = hw::install_int_mask(0x3F);
        let (s, there) = put_pause(&c);
        let after = compare("func_8002F06C", misc::func_8002F06C, &s).map_err(|d| TestCaseError::fail(d.to_string()))?;
        let message = SP_AT - 0x38 + 0x28;
        if c.held != 0 {
            prop_assert!(there.iter().all(|&e| word(&after, e + 0x14) == word(&s, e + 0x14)));
            prop_assert_eq!(waiting(&after), 0);
            return Ok(());
        }
        prop_assert_eq!([word(&after, 0x800A_26F4), word(&after, message), word(&after, message + 4)], [2, 0x5061_7773, 1]);
        for &e in &there {
            prop_assert_eq!([word(&after, e + 0x14), word(&after, e + 0x18)], [word(&s, e + 0x14).wrapping_add(1), message]);
        }
        let loud = (0..8).filter(|k| word(&after, WANTED + 0x20 * k + 0x18) != 0).count();
        prop_assert!(loud <= 1);
    }

    /// The button: paused, or no longer.
    #[test]
    fn func_8002F18C(c in pause()) {
        let c = Pause { judge: c.judge || c.held == 0, ..c };
        let (_i, _) = hw::install_int_mask(0x3F);
        let (s, _) = put_pause(&c);
        let after = compare("func_8002F18C", misc::func_8002F18C, &s).map_err(|d| TestCaseError::fail(d.to_string()))?;
        prop_assert_eq!(word(&after, 0x800A_26F4), if c.held != 0 { c.on } else if c.on != 0 { 3 } else { 2 });
    }

    /// Whether the buttons say so; not asked when it can't be.
    #[test]
    fn func_8002F1EC(c in pause(), outer: bool) {
        let (_i, _) = hw::install_int_mask(0x3F);
        let (s, _) = put_pause(&c);
        let (name, port): (_, RecompFn) = if outer { ("func_8002F024", misc::func_8002F024) } else { ("func_8002F1EC", misc::func_8002F1EC) };
        let after = compare(name, port, &s).map_err(|d| TestCaseError::fail(d.to_string()))?;
        let pressed = [c.pads[0] & 0x200 != 0, c.pads[1] & 0x200 != 0];
        let wanted = if !c.judge {
            false
        } else if c.asks {
            c.menu & 1 != 0 && (pressed[0] || pressed[1]) && c.held_down & 0x400 != 0
        } else {
            let shut = c.menus[0] != 0 && c.menus[1] == 0;
            // (With two or more there who has the menu is asked for: the C alone says.)
            if c.menus[2] >= 2 && !shut {
                word(&after, 0x800A_26F4) == 2
            } else {
                !shut && pressed[0] && c.kind & 0x20 == 0 && ![2, 4, 5, 6].contains(&(c.kind & 0xF))
            }
        };
        prop_assert_eq!(word(&after, 0x800A_26F4), if c.on == 0 && wanted && c.held == 0 { 2 } else { c.on });
    }
}

/// One channel, the others quiet.
fn one(x: Channel, records: (u32, bool, bool, i32)) -> (State, State) {
    let quiet = Channel { wanted: [-1, -1], played: [-1, -1], place: false, ago: 0, priority: [0, 0], pitch: [1.0; 2], volume: [0; 2], side: [0; 2] };
    let mut all = vec![quiet; 8];
    all[3] = x;
    let c = Channels { seed: 11, all, records: vec![records; 8], events: 80, echo: [9, 9], loudest: 32000, frame: 100, time: 1.0 / 60.0 };
    let (_i, _) = hw::install_int_mask(0x3F);
    let s = put_channels(&c);
    let after = compare("func_80008090", misc::func_80008090, &s).unwrap_or_else(|d| panic!("{d}"));
    (s, after)
}

/// A sound that begins, one that goes on, one that is stopped, one that is over.
#[test]
fn func_80008090_cases() {
    let x = Channel { wanted: [-2, 2], played: [-1, -1], place: false, ago: 0, priority: [7, 7], pitch: [1.5; 2], volume: [20_000; 2], side: [0x40; 2] };
    let (wanted, played) = (WANTED + 0x60, PLAYED + 0x60);
    // Begins: pitch, volume, side, echo, play; what is wanted is what is played.
    let (_, after) = one(x.clone(), (0, false, true, 0));
    assert_eq!(waiting(&after), 5);
    assert_eq!((0..8).map(|k| word(&after, wanted + 4 * k)).collect::<Vec<_>>(), (0..8).map(|k| word(&after, played + 4 * k)).collect::<Vec<_>>());
    assert_ne!(word(&after, wanted), u32::MAX);
    // Goes on with nothing new: no event; with another side: one.
    let on = Channel { wanted: [4, 2], played: [4, 2], ..x.clone() };
    let plays = (1, true, false, 0);
    assert_eq!(waiting(&one(on.clone(), plays).1), 0);
    assert_eq!(waiting(&one(Channel { side: [0x41, 0x40], ..on.clone() }, plays).1), 1);
    assert_eq!(waiting(&one(Channel { pitch: [1.25, 1.5], volume: [1, 2], ..on.clone() }, plays).1), 2);
    // Another is wanted: the one played is stopped, once.
    let other = Channel { wanted: [-2, 3], played: [4, 2], ..x.clone() };
    let (_, after) = one(other.clone(), plays);
    assert_eq!((waiting(&after), word(&after, played + 0x10), word(&after, played)), (1, 0, 4));
    assert_eq!(waiting(&one(Channel { priority: [7, 0], ..other.clone() }, plays).1), 0);
    // Stopping: no longer the channel's, its record still in use.
    let (_, after) = one(Channel { wanted: [-1, -1], ..other.clone() }, (2, true, false, 0));
    assert_eq!((waiting(&after), word(&after, played), word(&after, RECORDS + 0x30 * 4 + 0x1C)), (0, u32::MAX, 1));
    // Over: it is given back, and the other begins.
    let (_, after) = one(other, (0, true, false, 0));
    assert_eq!((waiting(&after), word(&after, played + 4)), (5, 3));
}

// ---- the picture, and what is cleared for it ----

const TELEVISION: u32 = 0x8000_0300;
const MEMORY: u32 = 0x8000_0318;
/// The game's video mode, libultra's as set and as made, the video interface's queue.
const SCREEN: u32 = 0x8011_4470;
const VI_MODE: u32 = 0x8011_4488;
const VI_MADE: u32 = 0x8011_44D8;
const VI_QUEUE: u32 = 0x800D_9C10;
const SIZES: [u32; 3] = [0x60_0000, 0x7F_FFF0, 0x80_0000];

/// The world of [`put_pause`], and what makes room for a scene: the cameras, the records, the last
/// pool, a scene's or not.
fn put_over(c: &Pause, records: u32, size: u32, scenes: bool) -> (State, Vec<u32>) {
    let (mut s, there) = put_pause(c);
    (wr(&mut s, SOUND_ON, 0), wr(&mut s, MEMORY, size));
    for i in 0..4u32 {
        // The cameras: numbers everywhere.
        for off in (0x20..0x170).step_by(4) {
            wf(&mut s, 0x8012_0DF0 + 0x170 * i + off, 1.0 + (off + i) as f32);
        }
    }
    s.randomise_memory(c.channels.seed ^ 0x4370, 0x800A_F4C0, 0x4B0);
    wr(&mut s, 0x8009_B770, records);
    for k in 0..records {
        let r = 0x8030_9000 + 0x40 * k;
        s.randomise_memory(c.channels.seed ^ 0x4371 ^ u64::from(k), r, 0x40);
        wr(&mut s, misc::RECORDS + 4 * k, r);
    }
    let pools = c.counts.len() as u32;
    if scenes {
        wr(&mut s, POOL_LIST + 0x100 + 0x40 * (pools - 1), 0x5363_656E);
    }
    (s, there)
}

/// The clock's seconds as the game counts them.
fn seconds(s: &State, count: u64) -> f64 {
    f64::from((count * 64 / 3000) as f32 / f32::from_bits(word(s, 0x800A_DC80)))
}

fn doubles_at(s: &State, places: &[u32]) -> Vec<f64> {
    places.iter().map(|&a| f64::from_bits(double(s, a))).collect()
}

/// What sets the picture's size looks at: the television, the memory, the mode it is, no pools.
fn put_screen(s: &mut State, w: &World, television: u32, size: u32, was: u32) {
    s.randomise_memory(w.seed ^ 0x9EC0, SCREEN, 0xC0);
    wh(s, SCREEN + 0x14, (w.seed >> 32) as u16 % 14);
    for (a, v) in [(TELEVISION, television), (MEMORY, size), (SOUND_ON, 0), (0x8011_3688, w.seed as u32), (0x800A_40F0, 7), (0x800A_40F4, was)] {
        wr(s, a, v);
    }
    put_queue(s, VI_QUEUE, 8, &[0; 5], 0x8030_1000);
    wr(s, game::pools::POOLS, POOL_LIST);
    wr(s, POOL_LIST, 0);
}

/// What the video interface is told next.
fn vi_next(s: &State, off: u32) -> u32 {
    word(s, word(s, 0x800A_7F54) + off)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    #[test]
    fn func_8008126C(w in world(), high in 0u32..0x100, last: u32) {
        let mut s = put(&w);
        (wr(&mut s, 0x800A_675C, high), wr(&mut s, 0x800A_6760, last));
        let (after, _) = run("func_8008126C", misc::func_8008126C, &w, &s)?;
        let count = u64::from(high + u32::from(w.count < last)) << 32 | u64::from(w.count);
        prop_assert_eq!(double(&after, 0x8012_0BE0), count);
        let seconds = (count * 64 / 3000) as f32 / f32::from_bits(word(&s, 0x800A_DC80));
        prop_assert_eq!(f64::from_bits(double(&after, 0x8012_0C08)), f64::from(seconds));
    }

    #[test]
    fn func_80039D34(w in world(), television in prop_oneof![6 => 0u32..3, 1 => any::<u32>()], size in prop::sample::select(SIZES.to_vec()), kept in prop::option::of(any::<u32>())) {
        let mut s = put(&w);
        s.randomise_memory(w.seed ^ 0x9D34, VI_MODE, 0xA0);
        (wr(&mut s, TELEVISION, television), wr(&mut s, MEMORY, size), wr(&mut s, SOUND_ON, 0));
        wr(&mut s, VI_MODE + 0x1C, kept.unwrap_or(0));
        let (after, _) = run("func_80039D34", misc::func_80039D34, &w, &s)?;
        let from = match television {
            0 => 0x800A_6EC0,
            1 => 0x800A_6A60,
            2 => 0x800A_7320,
            _ => VI_MODE,
        };
        for off in (0..0x50).step_by(4) {
            let want = if from == VI_MODE && off == 0x1C { 0 } else { word(&s, from + off) };
            prop_assert_eq!([word(&after, VI_MODE + off), word(&after, VI_MADE + off)], [want; 2], "{:#X}", off);
        }
        prop_assert_eq!([vi_next(&after, 8), vi_next(&after, 0) >> 16 & 0x21], [VI_MODE, 0x21]);
        prop_assert_eq!(word(&after, 0x8011_4530), 0x8000_0000 + size - if size == 0x80_0000 { 0x9_6000 } else { 0x2_5800 });
    }

    /// The picture's size, by number or again.
    #[test]
    fn func_80039EC0(w in world(), (mode, was) in (prop_oneof![5 => 0i32..16, 2 => Just(0i32), 1 => -5i32..0, 1 => Just(-1i32)], 0u32..16), television in prop_oneof![1 => Just(0u32), 3 => Just(1u32), 2 => Just(2u32)], size in prop::sample::select(SIZES.to_vec()), settings: u32, (of, held) in prop_oneof![Just((1u32, 4u32)), Just((2, 4)), Just((8, 2)), Just((8, 8)), Just((8, 5))], hang: bool, features in prop::option::of(any::<u32>())) {
        let mut s = put(&w);
        s.randomise_memory(w.seed ^ 0x9EC0, SCREEN, 0xC0);
        // (Which of libultra's modes: one there is.)
        wh(&mut s, SCREEN + 0x14, (w.seed >> 32) as u16 % 14);
        s.randomise_memory(w.seed ^ 0x9EC1, 0x800A_68B8, 0x10);
        for (a, v) in [(TELEVISION, television), (MEMORY, size), (SOUND_ON, 1), (0x8011_3688, settings), (0x800A_40F0, 7), (0x800A_40F4, was)] {
            wr(&mut s, a, v);
        }
        // (The lists have few features: any.)
        if let Some(x) = features {
            for a in [0x800A_4128u32, 0x800A_4140, 0x800A_42C0, 0x800A_4440, 0x800A_45C0] {
                for k in 0..16 {
                    if a != 0x800A_4128 || k == 0 {
                        wr(&mut s, a + 0x18 * k + 8, x);
                    }
                }
            }
        }
        // 16 bits or 32.
        if w.seed & 3 == 0 {
            for k in 0..64u32 {
                wh(&mut s, 0x800A_4140 + 0x18 * k + 4, 0x20);
            }
        }
        put_queue(&mut s, VI_QUEUE, of, &vec![0; held as usize], 0x8030_1000);
        wr(&mut s, game::pools::POOLS, POOL_LIST);
        for (a, v) in [(0, POOL_LIST + 0x100), (4, 0), (0x100, if hang { 0x4861_6E67 } else { 1 }), (0x108, 2), (0x10C, 0x40), (0x110, POOL_ELEMS)] {
            wr(&mut s, POOL_LIST + a, v);
        }
        s.ctx.gpr[A0] = sext(mode as u32);
        let (after, _) = run("func_80039EC0", misc::func_80039EC0, &w, &s)?;
        prop_assert_eq!(word(&after, 0x800A_40F0), 1);
        if mode == was as i32 {
            prop_assert_eq!([word(&after, 0x800A_40F4), word(&after, VI_QUEUE + 8)], [was, held]);
            return Ok(());
        }
        let now = if television == 0 { 0 } else if mode < 0 { was } else { mode as u32 };
        prop_assert_eq!(word(&after, 0x800A_40F4), now);
        let large = size >= 0x80_0000 && (settings & 0x10 != 0 || mode >= 0 && mode < 8);
        let list = match television {
            0 => 0x800A_4128,
            1 => if large { 0x800A_42C0 } else { 0x800A_4140 },
            _ => if large { 0x800A_45C0 } else { 0x800A_4440 },
        };
        // (Once more, and it stays what it is but on PAL.)
        let screen = if television == 0 || mode >= 0 { list + 0x18 * now } else { SCREEN };
        let [wide, high, depth] = [0, 2, 4].map(|off| i32::from(half(&s, screen + off) as i16));
        let whole = word(&s, screen + 0x10) != 0;
        prop_assert_eq!([0, 4, 8].map(|off| word(&after, SCREEN + off)), [0, 4, 8].map(|off| word(&s, screen + off)));
        prop_assert_eq!(word(&after, SCREEN + 0x10) != 0, whole && !(television != 0 && high != 480 && depth == 32));
        prop_assert_eq!(word(&after, VI_MADE + 0x20) as i32, wide.wrapping_shl(10) / 640);
        if television != 0 {
            prop_assert_eq!(word(&after, VI_MADE + 8) as i32, if high == 480 { 2 * wide } else { wide });
        }
        prop_assert_eq!([half(&after, 0x800A_68B8), half(&after, 0x800A_68BA), half(&after, 0x800A_68C0)], [2 * wide, 2 * high, 2 * wide].map(|x| x as u16));
        prop_assert_eq!([word(&after, 0x800A_68BC), word(&after, 0x800A_68C4)], [0x01FF_0000; 2]);
        prop_assert_eq!([vi_next(&after, 8), vi_next(&after, 0x10), vi_next(&after, 0x14)], [VI_MODE, VI_QUEUE, 3]);
    }

    /// The heap's level, and of the menu's elements what goes with it.
    #[test]
    fn func_80051898((w, _, _) in awaited(), [level, to] in [0u32..10, 0u32..10], end in 0x8030_0000u32..0x8030_1000, elements in prop::collection::vec((0x8030_0000u32..0x8030_1000, 0x8030_0000u32..0x8030_1000, any::<u16>()), 0..70)) {
        let mut s = put(&w);
        (wr(&mut s, SOUND_ON, 0), wr(&mut s, 0x800A_68A0, 1), wr(&mut s, game::heap::LEVEL, level));
        wr(&mut s, game::heap::CURSORS - 4 + 4 * to, end);
        for k in 0..31 {
            wr(&mut s, 0x8009_A32C + 4 * k, 0);
        }
        wr(&mut s, game::pools::POOLS, POOL_LIST);
        for (a, v) in [(0, POOL_LIST + 0x100), (4, 0), (0x100, 0x456C_6D6F), (0x108, elements.len() as u32), (0x10C, 0x40), (0x110, POOL_ELEMS)] {
            wr(&mut s, POOL_LIST + a, v);
        }
        for (k, &(a, b, h)) in (0u32..).zip(&elements) {
            let e = POOL_ELEMS + 0x40 * k;
            (wr(&mut s, e + 0x30, a), wr(&mut s, e + 0x34, b), wh(&mut s, e + 6, h));
        }
        s.ctx.gpr[A0] = sext(to);
        let (after, _) = run("func_80051898", misc::func_80051898, &w, &s)?;
        prop_assert_eq!([word(&after, game::heap::LEVEL), word(&after, game::heap::CURSORS + 4 * to)], [to, end]);
        for (k, &(a, b, h)) in (0u32..).zip(&elements) {
            let stays = a < end && b < end || k >= 60;
            prop_assert_eq!(half(&after, POOL_ELEMS + 0x40 * k + 6), if stays { h } else { h | 0x100 });
        }
    }

    /// Everything makes room for a scene.
    #[test]
    fn func_80044370(c in pause(), what: u32, records in 0u32..5, size in prop::sample::select(SIZES.to_vec()), scenes: bool) {
        let (_i, _) = hw::install_int_mask(0x3F);
        let (mut s, there) = put_over(&c, records, size, scenes);
        let pools = c.counts.len() as u32;
        (s.ctx.gpr[A0], s.ctx.gpr[A1]) = (sext(POOL_ELEMS), sext(what));
        let after = compare("func_80044370", misc::func_80044370, &s).map_err(|d| TestCaseError::fail(d.to_string()))?;
        prop_assert_eq!(half(&after, POOL_ELEMS + 6), half(&s, POOL_ELEMS + 6) | 0x1000);
        prop_assert_eq!([byte(&after, ECHO_TO), byte(&after, 0x8009_B77F)], [0, 0xFF]);
        prop_assert_eq!([word(&after, 0x8009_B770), word(&after, 0x8009_A2A0), word(&after, 0x800A_F4C0)], [0; 3]);
        prop_assert!((0..4).all(|i| word(&after, 0x8012_0DF0 + 0x170 * i + 0x168) == 0));
        // (The pools are told before the scenes go.)
        let message = SP_AT - 0x60 + 0x20;
        prop_assert_eq!(word(&after, message), what);
        for &e in &there {
            prop_assert_eq!([word(&after, e + 0x14), word(&after, e + 0x18)], [word(&s, e + 0x14).wrapping_add(1), message]);
        }
        let last = POOL_LIST + 0x100 + 0x40 * (pools - 1);
        prop_assert_eq!(word(&after, last + 8), if scenes { 0 } else { word(&s, last + 8) });
    }
}

// ---- the frames' clock, a wait, the picture for the menus, a race left ----

const LENGTH_GIVEN: u32 = 0x800A_6750;
const JUMPS: u32 = 0x800A_6758;
/// The length of a frame, the same as a float, the last frame's time, now.
const LENGTH: u32 = 0x8012_0BF0;
const LENGTH_FLOAT: u32 = 0x8012_0BF8;
const LAST: u32 = 0x8012_0C00;
const NOW: u32 = 0x8012_0C20;

fn given() -> BoxedStrategy<f64> {
    prop_oneof![2 => Just(0.0f64), 1 => -1.0f64..0.0, 1 => Just(-0.0f64), 3 => 0.001f64..1.0].boxed()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    #[test]
    fn func_800812E8(w in world(), given in given()) {
        let mut s = put(&w);
        (wd(&mut s, LENGTH_GIVEN, given), wr(&mut s, FRAME, 77));
        s.randomise_memory(w.seed ^ 0x12E8, LENGTH, 0x38);
        let (after, _) = run("func_800812E8", misc::func_800812E8, &w, &s)?;
        prop_assert_eq!(word(&after, FRAME), 0);
        if given > 0.0 {
            prop_assert_eq!([double(&after, LENGTH), double(&after, LAST), double(&after, NOW)], [given.to_bits(), double(&s, LAST), double(&s, NOW)]);
        } else {
            let (now, length) = (seconds(&s, w.count.into()), f64::from_bits(double(&s, 0x800A_DC88)));
            prop_assert_eq!(doubles_at(&after, &[LENGTH, LAST, NOW]), [length, now - length, now]);
        }
    }

    /// After a jump, by a length given, or by the clock: a frame too short, too long, or as it is.
    #[test]
    fn func_80081360(w in world(), given in given(), jumped in prop_oneof![3 => Just(0u32), 1 => Just(1u32), 1 => any::<u32>()], frames: u32, ago in prop_oneof![1 => -0.1f64..0.0, 3 => 0.0f64..0.1, 1 => 0.1f64..10.0]) {
        let mut s = put(&w);
        s.randomise_memory(w.seed ^ 0x1360, LENGTH, 0x38);
        let here = seconds(&s, w.count.into());
        let before = if given > 0.0 { 0.25 } else { 0.0 };
        for (a, x) in [(LENGTH_GIVEN, given), (LAST, here - ago - before), (NOW, here - ago)] {
            wd(&mut s, a, x);
        }
        s.randomise_memory(w.seed ^ 0x26A0, 0x800A_26A0, 0x18);
        (wr(&mut s, JUMPS, jumped), wr(&mut s, FRAME, frames));
        let (after, _) = run("func_80081360", misc::func_80081360, &w, &s)?;
        prop_assert_eq!([word(&after, FRAME), word(&after, JUMPS)], [frames.wrapping_add(1), 0]);
        let times = doubles_at(&after, &[LENGTH, LAST, NOW]);
        let float = f32::from_bits(word(&after, LENGTH_FLOAT));
        if jumped != 0 {
            let (now, length) = (seconds(&s, (w.count + w.step).into()), f64::from_bits(double(&s, 0x800A_DC90)));
            prop_assert_eq!(times, [length, now, now]);
            prop_assert_eq!([TIME, TIME + 8, NEXT].map(|a| double(&after, a)), [units(&w); 3]);
        } else if given > 0.0 {
            prop_assert_eq!(times, [given, here - ago, here - ago + given]);
        } else {
            let long = here - (here - ago);
            prop_assert_eq!(times, [long, here, here]);
            let [least, short, most, much] = [0, 4, 8, 12].map(|off| f32::from_bits(word(&s, 0x800A_DC98 + off)));
            let as_float = long as f32;
            let held = if as_float < least { short } else { as_float };
            prop_assert_eq!(float, if held > most { much } else { held });
            return Ok(());
        }
        prop_assert_eq!(word(&after, LENGTH_FLOAT), word(&s, LENGTH_FLOAT));
    }

    /// (The clock begins again after twelve looks: 91 seconds pass.)
    #[test]
    fn func_800391F4(w in world(), (on, n) in prop_oneof![2 => (Just(1u32), -2i16..6), 3 => (Just(0u32), -20i16..200), 1 => (Just(0u32), -300i16..10_000)], more: u16) {
        let mut s = put(&w);
        wr(&mut s, SOUND_ON, on);
        s.ctx.gpr[A0] = sext(u32::from(more) << 16 | u32::from(n as u16));
        let (after, _) = run("func_800391F4", misc::func_800391F4, &w, &s)?;
        let waits = f64::from(n) * f64::from_bits(double(&s, 0x800A_AAF0));
        prop_assert!(f64::from_bits(double(&after, 0x800A_40E8)) >= seconds(&s, w.count.into()) + waits);
    }

    /// (As the 391F4's with 5 frames.)
    #[test]
    fn func_800392E8(w in world(), on in prop_oneof![1 => Just(1u32), 3 => Just(0u32)], was: u32) {
        let mut s = put(&w);
        (wr(&mut s, SOUND_ON, on), wr(&mut s, 0x800A_26B8, was));
        let (after, _) = run("func_800392E8", misc::func_800392E8, &w, &s)?;
        prop_assert_eq!(word(&after, 0x800A_26B8), 0);
        let waits = 5.0 * f64::from_bits(double(&s, 0x800A_AAF0));
        prop_assert!(f64::from_bits(double(&after, 0x800A_40E8)) >= seconds(&s, w.count.into()) + waits);
    }

    #[test]
    fn func_8003A440(w in world(), television in 0u32..3, size in prop::sample::select(SIZES.to_vec()), was in 0u32..16, kept in prop::option::of(any::<u32>())) {
        let mut s = put(&w);
        put_screen(&mut s, &w, television, size, was);
        wr(&mut s, VI_MODE + 0x1C, kept.unwrap_or(0));
        let (after, _) = run("func_8003A440", misc::func_8003A440, &w, &s)?;
        prop_assert_eq!([word(&after, 0x800A_40F0), word(&after, 0x800A_40F4), word(&after, VI_MODE + 0x1C)], [0; 3]);
        let first = 0x8000_0000 + size - 0x2_5800;
        prop_assert!(size == 0x80_0000 || (first..0x8000_0000 + size).step_by(0x1000).all(|a| word(&after, a) == 0));
    }

    #[test]
    fn func_8003A478(w in world(), television in 0u32..3, size in prop::sample::select(SIZES.to_vec()), was in 0u32..16) {
        let mut s = put(&w);
        put_screen(&mut s, &w, television, size, was);
        let (after, _) = run("func_8003A478", misc::func_8003A478, &w, &s)?;
        prop_assert_eq!([word(&after, 0x800A_40F0), word(&after, 0x800A_40F4)], [1, if television == 0 { 0 } else { was }]);
        prop_assert_eq!([vi_next(&after, 8), vi_next(&after, 0x14)], [VI_MODE, 3]);
    }

    /// The race over, soon over, or not yet.
    #[test]
    fn func_80044414(c in pause(), flags in prop_oneof![3 => Just(0u32), 1 => Just(1u32), 1 => Just(0x200u32), 2 => any::<u32>()], left in prop_oneof![1 => Just(0.0f32), 1 => -1.0f32..0.0, 1 => Just(0.5f32), 3 => 0.0f32..2.0], both in prop::array::uniform2(prop_oneof![1 => Just(0u32), 2 => any::<u32>()]), records in 0u32..5, scenes: bool) {
        let (_i, _) = hw::install_int_mask(0x3F);
        let (mut s, there) = put_over(&c, records, 0x60_0000, scenes);
        // (Beyond the pool's own elements: it has a size of its own.)
        let judge = 0x8031_0000;
        s.randomise_memory(c.channels.seed ^ 0x4414, judge, 0xC00);
        (wf(&mut s, judge + 0xB68, left), wr(&mut s, 0x800D_7700, flags));
        (wr(&mut s, judge + 0x50, both[0]), wr(&mut s, judge + 0x74, both[1]));
        s.ctx.gpr[A0] = sext(judge);
        let after = compare("func_80044414", misc::func_80044414, &s).map_err(|d| TestCaseError::fail(d.to_string()))?;
        let soon = flags & 0x201 != 0;
        let over = !soon && (left <= 0.0 || both[0] != 0 && both[1] != 0);
        prop_assert_eq!(word(&after, 0x800A_4B10), if soon { u32::from_be_bytes(*b"Abrt") } else { word(&s, 0x800A_4B10) });
        prop_assert_eq!(f32::from_bits(word(&after, judge + 0xB68)), if soon { left.min(0.5) } else { left });
        prop_assert_eq!(half(&after, judge + 6), if over { half(&s, judge + 6) | 0x1000 } else { half(&s, judge + 6) });
        for &e in &there {
            prop_assert_eq!(word(&after, e + 0x14), word(&s, e + 0x14).wrapping_add(u32::from(over)));
        }
    }
}
