//! What is done with everything there is, once a frame (func_8003F388, func_8003F474,
//! func_8003F560, func_8003F64C), a picture's end (func_80084D44, func_80085D44) and the sound's
//! driver (func_80007034), game::misc. Recompiled C vs Rust with the callees as C, the devices,
//! message queues, clock and interrupt mask as the doubles of `difftest::hw` and `difftest::mq`,
//! the RSP done as soon as it is started: registers and whole RDRAM (`compare`), and facts
//! asserted beside.

// Tests are named after the functions (func_8003F388), capitals included.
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

fn half(s: &State, a: u32) -> u16 {
    let w = word(s, a & !3);
    (if a & 2 == 0 { w >> 16 } else { w }) as u16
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
            let mut w = World { seed, flags, messages, says, status, ai_status, ai_length, count, step, time, next, task_flags: task_flags.map(|f| f & !4), turn, list, wants, least, most, client, pads, pads_read, paused };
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
fn units(count: u32) -> u64 {
    u64::from(count) * 64 / 3000
}

fn put(w: &World) -> State {
    let mut s = state(w.seed);
    for (a, &on) in FLAGS.into_iter().zip(&w.flags) {
        wr(&mut s, a, u32::from(on));
    }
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
    let now = units(w.count) as i64;
    s.rdram.mem().write_u64(TIME, (now + i64::from(w.time)).max(0) as u64);
    s.rdram.mem().write_u64(NEXT, w.next.map_or(0, |d| (now + i64::from(d)).max(1) as u64));
    (wr(&mut s, 0x800A_675C, 0), wr(&mut s, 0x800A_6760, w.count));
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
    run_with(name, port, w, s, false)
}

/// `late`: the RDP is only done (2, on an empty queue) by the time somebody looks at the clock,
/// as an interrupt would bring it.
fn run_with(name: &str, port: RecompFn, w: &World, s: &State, late: bool) -> Result<(State, Written), TestCaseError> {
    let _q = mq::install();
    let (_d, model) = hw::install_devices(&[(hw::SP_STATUS, w.status.clone()), (hw::AI_STATUS, w.ai_status.clone()), (hw::SI_STATUS, vec![0])]);
    model.borrow_mut().rsp_says(RSP_QUEUE, w.says.clone());
    let _l = hw::install_ai_length(w.ai_length.clone());
    let (count, step) = (w.count, w.step);
    let _c = if late {
        doubles::install("func_8008C550", move |m, ctx| {
            let k = (doubles::calls_in_run("func_8008C550") - 1) as u32 % 12;
            ctx.gpr[V0] = sext(count + k * step);
            if m.read_u32(RSP_QUEUE + 8) == 0 {
                let [first, of, buffer] = [0xC, 0x10, 0x14].map(|off| m.read_u32(RSP_QUEUE + off));
                m.write_u32(buffer + 4 * (first % of), 2);
                m.write_u32(RSP_QUEUE + 8, 1);
            }
        })
    } else {
        hw::install_count((0..12).map(|k| count + k * step).collect())
    };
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

const WANTED: u32 = 0x800D_2038;
const PLAYED: u32 = 0x800D_1F38;
const FRAME_TIME: u32 = 0x8012_0BF0;

// ---- func_8003F388, func_8003F474, func_8003F560, func_8003F64C: everything there is ----

const POOL_LIST: u32 = 0x8032_0000;
const ELEMENTS: u32 = 0x8032_1000;
const LEFT_OUT: u32 = 0x800A_4AA0;
const SOUND_ON: u32 = 0x8009_A2B8;
/// func_8005F31C, a verified callback: `[elem + 0x14] += 1`, `[elem + 0x18] = a1` (see
/// indirect.rs).
const MARK: u32 = 0x8005_F31C;

/// A pool: whether it has the function, its word `+4`, its elements' flags (`+6`), their size.
#[derive(Clone, Debug)]
struct Pool {
    calls: bool,
    kind: u32,
    flags: Vec<u16>,
    size: u32,
}

#[derive(Clone, Debug)]
struct Everything {
    pools: Vec<Pool>,
    left_out: u16,
    sound: bool,
    /// The first pool's first element is its own descriptor: the function makes it one more
    /// (its count is at `+0x14` of that), of the size `a1`.
    grows: bool,
    /// It has as many elements as a word can count, so one more is a negative number of them.
    most: bool,
}

fn everything() -> BoxedStrategy<Everything> {
    let flags = prop_oneof![3 => any::<u16>().prop_map(|x| x & !0x1100), 1 => any::<u16>(), 1 => prop::sample::select(vec![0x100u16, 0x1000, 0x1100, 0xEEFF, 0])];
    let kind = prop_oneof![2 => Just(0u32), 1 => 0u32..16, 1 => any::<u32>()];
    let pool = (prop::bool::weighted(0.75), kind, prop::collection::vec(flags, 0..5), (8u32..32).prop_map(|k| 4 * k)).prop_map(|(calls, kind, flags, size)| Pool { calls, kind, flags, size });
    (prop::collection::vec(pool, 0..5), prop_oneof![1 => Just(0u16), 2 => 0u16..16, 1 => any::<u16>()], prop::bool::weighted(0.4), prop::bool::weighted(0.2), any::<bool>())
        .prop_map(|(pools, left_out, sound, grows, most)| Everything { grows: grows && pools.first().is_some_and(|p| !p.flags.is_empty()), pools, left_out, sound, most })
        .boxed()
}

fn pool(k: u32) -> u32 {
    POOL_LIST + 0x40 + 0x40 * k
}

fn element(e: &Everything, k: u32, i: u32) -> u32 {
    if e.grows && k == 0 { pool(0) - 0xC + 0x600 * i } else { ELEMENTS + 0x800 * k + e.pools[k as usize].size * i }
}

/// The pools, with the function at `what` of their descriptors.
fn put_pools(s: &mut State, seed: u64, e: &Everything, what: u32) {
    s.randomise_memory(seed ^ 0xF388, POOL_LIST, 0x3800);
    wr(s, game::pools::POOLS, POOL_LIST);
    wh(s, LEFT_OUT, e.left_out);
    wr(s, SOUND_ON, u32::from(e.sound));
    for (k, p) in (0..).zip(&e.pools) {
        let d = pool(k);
        wr(s, POOL_LIST + 4 * k, d);
        for (off, v) in [(4, p.kind), (8, p.flags.len() as u32), (0xC, p.size), (0x10, element(e, k, 0)), (what, if p.calls { MARK } else { 0 })] {
            wr(s, d + off, v);
        }
        if e.grows && k == 0 {
            // (Its flags are the list's halfword before it: this one, and there is only one.)
            // (Only if it is called: that many would never end.)
            let called = p.calls && p.flags[0] & 0x1100 == 0 && (what == 0x20 || p.kind & i32::from(e.left_out as i16) as u32 == 0);
            wr(s, d + 8, if e.most && called { 0x7FFF_FFFF } else { 1 });
            wh(s, d - 0xC + 6, p.flags[0]);
            wr(s, d - 0xC + 0x600 + 4, 0);
            wr(s, d - 0xC + 0x600 + 0x14, 0);
        } else {
            for (i, &f) in (0..).zip(&p.flags) {
                wh(s, element(e, k, i) + 6, f);
            }
        }
    }
    wr(s, POOL_LIST + 4 * e.pools.len() as u32, 0);
    s.ctx.gpr[A1] = 0x600;
}

/// Each element was called once, or none of it.
fn called(s: &State, after: &State, e: &Everything, pauses: bool) -> Result<(), TestCaseError> {
    for (k, p) in (0..).zip(&e.pools) {
        if e.grows && k == 0 {
            continue;
        }
        let on = p.calls && !(pauses && p.kind & i32::from(e.left_out as i16) as u32 != 0);
        for (i, &f) in (0..).zip(&p.flags) {
            let at = element(e, k, i) + 0x14;
            prop_assert_eq!(word(after, at), word(s, at).wrapping_add(u32::from(on && f & 0x1100 == 0)), "{} {}", k, i);
        }
    }
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(384))]

    #[test]
    fn func_8003F388(w in world(), e in everything()) {
        let mut s = put(&w);
        put_pools(&mut s, w.seed, &e, 0x14);
        let (after, _) = run("func_8003F388", misc::func_8003F388, &w, &s)?;
        called(&s, &after, &e, true)?;
    }

    #[test]
    fn func_8003F474(w in world(), e in everything()) {
        let mut s = put(&w);
        put_pools(&mut s, w.seed, &e, 0x18);
        let (after, _) = run("func_8003F474", misc::func_8003F474, &w, &s)?;
        called(&s, &after, &e, true)?;
    }

    #[test]
    fn func_8003F560(w in world(), e in everything()) {
        let mut s = put(&w);
        put_pools(&mut s, w.seed, &e, 0x1C);
        let (after, _) = run("func_8003F560", misc::func_8003F560, &w, &s)?;
        called(&s, &after, &e, true)?;
    }

    #[test]
    fn func_8003F64C(w in world(), e in everything()) {
        let mut s = put(&w);
        put_pools(&mut s, w.seed, &e, 0x20);
        let (after, _) = run("func_8003F64C", misc::func_8003F64C, &w, &s)?;
        called(&s, &after, &e, false)?;
    }
}

// ---- func_80084D44, func_80085D44: a picture is over ----

const HEAD: u32 = 0x8012_17B0;
const COMMANDS_AT: u32 = 0x8033_0000;
const NOTES: [u32; 4] = [0x8013_5030, 0x8013_5034, 0x8014_88B0, 0x8014_88B4];

/// A picture's list of `many` commands, the four words that are cleared if one is on.
fn put_list(s: &mut State, seed: u64, many: u32, notes: [bool; 4]) {
    s.randomise_memory(seed ^ 0x4D44, COMMANDS_AT, 0x400);
    (wr(s, HEAD, COMMANDS_AT + 8 * many), wr(s, HEAD + 4, COMMANDS_AT));
    // (Where the RDP's commands go, from here to there.)
    (wr(s, 0x800D_B894, 0x8033_1000), wr(s, 0x800D_B898, 0x8033_2000));
    for (a, on) in NOTES.into_iter().zip(notes) {
        wr(s, a, if on { seed as u32 | 1 } else { 0 });
    }
}

/// What the RSP says when it is started, with the messages a wait for a picture needs.
fn answers(w: &mut World) {
    w.messages.truncate(1);
    for x in &mut w.says {
        x.truncate(1);
        // (Enough of each, whoever has the RSP meanwhile.)
        x.extend([2, 1, 1]);
    }
    w.paused &= !w.flags[4];
}

fn ended(s: &State, after: &State, many: u32, notes: [bool; 4]) -> Result<(), TestCaseError> {
    let end = COMMANDS_AT + 8 * many;
    prop_assert_eq!([0, 4, 8, 12].map(|k| word(after, end + k)), [0xE900_0000, 0, 0xDF00_0000, 0]);
    prop_assert_eq!([word(after, HEAD), word(after, HEAD + 4)], [end + 16, COMMANDS_AT]);
    prop_assert_eq!(word(after, PICTURE_TASK + 0x34), 8 * many + 16);
    prop_assert_eq!(NOTES.map(|a| word(after, a)), [0; 4]);
    let _ = (s, notes);
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1024))]

    #[test]
    fn func_80084D44(w in world(), kind in prop_oneof![3 => Just(5u32), 1 => any::<u32>()], waits in prop_oneof![1 => Just(0u32), 1 => Just(1u32), 1 => any::<u32>()], many in 0u32..60, notes in prop::array::uniform4(prop::bool::weighted(0.3)), late: bool) {
        let mut w = w;
        answers(&mut w);
        if late {
            for x in w.says.iter_mut().chain([&mut w.messages]) {
                x.retain(|&x| x != 2);
            }
        }
        // (One asked to give way before it was there would, and wait for a sound.)
        w.flags[2] &= waits == 0;
        let mut s = put(&w);
        put_list(&mut s, w.seed, many, notes);
        (s.ctx.gpr[A0], s.ctx.gpr[A1]) = (sext(kind), sext(waits));
        let (after, _) = run_with("func_80084D44", misc::func_80084D44, &w, &s, late)?;
        ended(&s, &after, many, notes)?;
        if waits != 0 {
            prop_assert_eq!([word(&after, FRAME_WAITS), word(&after, RDP_WAITS)], [1, 1]);
        }
    }
}

/// The one drawn into (never the one shown, func_8008C770: that is waited for), as it is
/// looked at for the tests, its size.
const IMAGE: u32 = 0x800D_9DB4;
const LOOKED_AT: u32 = 0x800A_68B0;
const PICTURE: u32 = 0x8036_0000;
const SCREEN: u32 = 0x8011_4470;
const KIND: u32 = 0x800A_68A4;
const DONE: u32 = 0x800A_6948;
const TESTS: u32 = 0x8009_B7D8;
const TESTED: u32 = 0x8009_B7D0;
const HELD: u32 = 0x800D_76F0;

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    #[test]
    fn func_80085D44(w in world(), many in 0u32..60, notes in prop::array::uniform4(prop::bool::weighted(0.3)), size in [1i16..24, 1i16..24], done in prop_oneof![1 => Just(0u32), 1 => any::<u32>()], kind: u32, tests in prop::array::uniform3(prop::bool::weighted(0.8)), held in prop_oneof![3 => Just(0x1100u32), 1 => Just(0x1000u32), 1 => Just(0x100u32)], ats in prop::array::uniform4(0i32..60)) {
        let mut w = w;
        answers(&mut w);
        let mut s = put(&w);
        put_list(&mut s, w.seed, many, notes);
        s.randomise_memory(w.seed ^ 0x5D44, PICTURE, 0x800);
        (wr(&mut s, IMAGE, PICTURE), wr(&mut s, LOOKED_AT, PICTURE), wh(&mut s, SCREEN, size[0] as u16), wh(&mut s, SCREEN + 2, size[1] as u16));
        let more = w.seed as u32;
        for (a, v) in [(KIND, kind), (DONE, done), (TESTS, more & !0x200 | if tests[0] { 0x200 } else { 0 }), (TESTED, if tests[1] { if ats[0] & 1 == 0 { 1 } else { more >> 1 | 1 } } else { more & 0x8000_0000 }), (HELD, more & !0x1100 | if tests[2] { held } else { 0 })] {
            wr(&mut s, a, v);
        }
        // What func_8000F5A0 needs: a small depth buffer, its lists empty.
        wr(&mut s, 0x8011_4528, 0x8034_0000);
        for k in 0..2 {
            wr(&mut s, 0x8009_B814 + 4 * k, if ats[k as usize + 2] & 1 == 0 { u32::MAX } else { 0 });
            (wr(&mut s, 0x800D_57A0 + 4 * k, ats[k as usize] as u32), wr(&mut s, 0x800D_57A8 + 4 * k, 8));
        }
        for i in 0..20 {
            (wr(&mut s, 0x800D_5AF8 + 4 * i, u32::MAX), wr(&mut s, 0x800D_5B98 + 4 * i, u32::MAX));
        }
        for j in 0..40 {
            wb(&mut s, 0x800D_5C38 + j, 0);
        }
        wr(&mut s, 0x8009_B86C, 0);
        let (after, _) = run("func_80085D44", misc::func_80085D44, &w, &s)?;
        prop_assert_eq!([DONE, 0x800A_6780, 0x800A_68A0].map(|a| word(&after, a)), [0; 3]);
        prop_assert_eq!(word(&after, PICTURE_TASK + 0x34), word(&after, HEAD) - COMMANDS_AT);
        prop_assert_eq!(NOTES.map(|a| word(&after, a)), [0; 4]);
    }
}

// ---- func_80007034: the sound's driver ----

const SETTINGS: u32 = 0x8030_2000;
const HEAP: u32 = 0x8030_2100;
const ROOM: u32 = 0x8038_0000;

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// Any rate, the driver there already or made, of up to three voices, with effects or not.
    #[test]
    fn func_80007034(seed: u64, rate in prop_oneof![2 => 4000i32..48000, 1 => (0i32..400).prop_map(|k| 320 * k), 1 => 0i32..100, 1 => -50_000i32..0], there: bool, voices in 0u32..4, updates in 0u32..5, effects in prop_oneof![1 => Just(0u8), 1 => 1u8..6], turn: u16) {
        let mut s = state(seed);
        s.randomise_memory(seed ^ 0x7034, SETTINGS, 0x200);
        s.randomise_memory(seed ^ 0x7035, 0x800A_FA60, 0x500);
        for (off, v) in [(0, voices), (4, voices), (8, updates), (0xC, 1), (0x10, ANY), (0x14, HEAP), (0x18, rate as u32), (0x20, 0)] {
            wr(&mut s, SETTINGS + off, v);
        }
        wb(&mut s, SETTINGS + 0x1C, effects);
        for (off, v) in [(0, ROOM), (4, ROOM + 8 * (seed as u32 >> 28)), (8, 0x6_0000), (0xC, 0)] {
            wr(&mut s, HEAP + off, v);
        }
        wr(&mut s, 0x800A_6990, if there { DRIVER } else { 0 });
        wh(&mut s, TURN, turn);
        s.ctx.gpr[A0] = sext(SETTINGS);
        let _any = doubles::install("func_800827C0", move |_, ctx| {
            doubles::clobber_caller_saved(ctx, &[]);
            ctx.gpr[V0] = sext(ANY);
        });
        let after = compare("func_80007034", misc::func_80007034, &s).map_err(|d| TestCaseError::fail(d.to_string()))?;
        let samples = (f64::from(rate) * 3.0 / 60.0).ceil() as i32;
        let samples = (samples + 15) & !15;
        prop_assert_eq!([0x800A_FE8C, 0x800A_FE90, 0x800A_FE94].map(|a| word(&after, a) as i32), [samples - 16, samples, samples + 96]);
        prop_assert_eq!([word(&after, 0x8009_A2DC), u32::from(half(&after, TURN))], [0xD0, 0]);
        if rate >= 0 {
            let buffers = [0, 1, 2].map(|k| word(&after, AUDIO + 4 + 4 * k));
            for (k, b) in buffers.into_iter().enumerate() {
                prop_assert_eq!(half(&after, b + 4), 0);
                let next = buffers.get(k + 1).copied().unwrap_or(word(&after, HEAP + 4));
                prop_assert_eq!([word(&after, b) - b, next - word(&after, b)], [16, 4 * (samples as u32 + 96)]);
            }
        }
    }
}
