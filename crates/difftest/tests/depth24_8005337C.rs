//! A race's judge: what it does once a frame and the messages it gets (func_8005337C, func_8005CBD8, game::misc), and a pod's
//! messages (func_800718DC). Recompiled C vs Rust with the callees as C: registers and whole RDRAM (`compare`), and facts
//! asserted beside. The state is the boot code's, the pools the game's own with their own functions, the track and the
//! pods made by the C. All that comes from the ROM is read from baserom.z64 at test time (nothing ROM-derived is stored in
//! the repository).

// Tests are named after the functions (func_8005337C), capitals included.
#![allow(non_snake_case)]

use difftest::rom::{baserom, install_rom_doubles};
use difftest::world::{world, Heap, HEAP_8MB};
use difftest::{compare, hw, mq, State};
use game::heap::{CURSORS, HEAP_END, HEAP_TOP, LEVEL};
use game::imports;
use game::loader::{MASK_BUFFER, OUT_OF_HEAP, TEXTURE_COUNT};
use game::misc;
use game::recomp::{reg::*, RecompFn};
use proptest::prelude::*;

fn word(s: &State, a: u32) -> u32 {
    s.rdram.as_words()[((a - 0x8000_0000) / 4) as usize]
}

fn rf(s: &State, a: u32) -> f32 {
    f32::from_bits(word(s, a))
}

fn sext(v: u32) -> u64 {
    v as i32 as i64 as u64
}

fn wr(s: &mut State, a: u32, v: u32) {
    s.rdram.mem().write_u32(a, v);
}

fn wf(s: &mut State, a: u32, v: f32) {
    wr(s, a, v.to_bits());
}

fn name(x: &[u8; 4]) -> u32 {
    u32::from_be_bytes(*x)
}

/// The doubles for what isn't in the oracle: the ROM, the message queues, the counter and the serial interface (no pack
/// answers).
fn doubles() -> impl Sized {
    (install_rom_doubles(), mq::install(), hw::install_count(vec![0x1234_5678, 0x1234_9999]), hw::install_devices_answering(&[(hw::SI_STATUS, vec![0]), (hw::AI_STATUS, vec![0])], &[[0xFF; 64]]))
}

fn run(what: &str, port: RecompFn, s: &State) -> Result<State, TestCaseError> {
    let _d = doubles();
    compare(what, port, s).map_err(|d| TestCaseError::fail(d.to_string()))
}

/// The stack and what the tests make themselves: below where the heap starts ([`HEAP_AT`]).
const SP_AT: u32 = 0x801B_0000;
const HEAP_AT: u32 = 0x8022_0000;
const SEATS_AT: u32 = 0x801B_2000;
const MESSAGE: u32 = 0x801B_3000;

/// A callee's C on `w`, for the state before a test's function: what it returns.
fn on_c(w: &mut State, f: RecompFn, args: &[u32]) -> u32 {
    for (r, &v) in [A0, A1, A2, A3].into_iter().zip(args) {
        w.ctx.gpr[r] = sext(v);
    }
    for (k, &v) in args.iter().enumerate().skip(4) {
        wr(w, SP_AT - 0x100 + 4 * k as u32, v);
    }
    w.ctx.gpr[SP] = sext(SP_AT - 0x100);
    w.run(f);
    w.ctx.gpr[V0] as u32
}

/// The game's own data: `0x80098000` up to its end, and the words it starts with 0 up to [`CLEAR_TO`].
const DATA_TO: u32 = 0x800A_E8B0;
const CLEAR_TO: u32 = 0x8014_D800;
const SEEDED: u32 = 0x800A_6770;
const RANDOM: u32 = 0x8012_0C30;
const CAMERAS: u32 = 0x8012_0DF0;
const PLACED: u32 = 0x800D_9C28;
const TAIL: u32 = 0x800A_7BB0;

/// The machine as the boot code leaves it, but for random registers, stack and random number; no packs, no sound due.
fn boot(seed: u64, heap: Heap) -> State {
    let mut s = world(seed, heap);
    s.ctx.status_reg = 0x2000_FF01;
    let kept = [LEVEL, HEAP_END, HEAP_TOP, MASK_BUFFER, TEXTURE_COUNT, OUT_OF_HEAP].into_iter().chain((0..10).map(|k| CURSORS + 4 * k));
    let keep: Vec<(u32, u32)> = kept.map(|a| (a, word(&s, a))).collect();
    let rom = baserom();
    for va in (0x8009_8000..DATA_TO).step_by(4) {
        let o = (va - 0x8000_0400 + 0x1000) as usize;
        wr(&mut s, va, u32::from_be_bytes(rom[o..o + 4].try_into().unwrap()));
    }
    for va in (DATA_TO..CLEAR_TO).step_by(4) {
        wr(&mut s, va, 0);
    }
    for (a, v) in keep {
        wr(&mut s, a, v);
    }
    s.rdram.mem().write_u8(SEEDED, 1);
    wr(&mut s, RANDOM, seed as u32 ^ 0x5EED);
    wr(&mut s, TAIL, 0);
    for (q, buffer, held) in [(PLACED, 0x801C_0000, 2000), (0x800D_9C10, 0x801C_4000, 2000), (0x8014_C3B8, 0x8014_C3B0, 1)] {
        for (off, v) in [(0, TAIL), (4, TAIL), (8, held), (0xC, 0), (0x10, held), (0x14, buffer)] {
            wr(&mut s, q + off, v);
        }
    }
    for (a, v) in [(0x800A_7EC0, 1), (0x8009_A2B8, 0), (0x8000_0300, 1), (0x8000_0318, 0x80_0000), (0x8011_4470, 320 << 16 | 240)] {
        wr(&mut s, a, v);
    }
    for i in 0..4 {
        for (off, v) in [(0x134, 60.0), (0x138, 1.0), (0x13C, 0.0), (0x140, 1.0), (0x144, 9000.0), (0x148, 2.0), (0x150, 0.5)] {
            wf(&mut s, CAMERAS + 0x170 * i + off, v);
        }
        for (k, v) in [0u32, 0, 320, 240].into_iter().enumerate() {
            wr(&mut s, CAMERAS + 0x170 * i + 0x20 + 4 * k as u32, v);
        }
    }
    s
}

/// What a test's function starts with: random registers, stack and what is below it.
fn ready(s: &mut State, seed: u64, args: &[u32]) {
    s.randomise_registers(seed ^ 0x4EAD);
    s.ctx.gpr[SP] = sext(SP_AT);
    if seed & 1 != 0 {
        s.ctx.gpr[RA] ^= 0x5A5A_0000_0000_0000;
    }
    s.randomise_memory(seed ^ 0x4EAE, SP_AT - 0x1000, 0x1040);
    for (r, &v) in [A0, A1, A2, A3].into_iter().zip(args) {
        s.ctx.gpr[r] = sext(v);
    }
    for (k, &v) in args.iter().enumerate().skip(4) {
        wr(s, SP_AT + 4 * k as u32, v);
    }
}

// ---- a race ----

/// The game's tracks: model, spline, course, planet, ...
const TRACKS: u32 = 0x800A_21B8;
const PILOTS: u32 = 0x800A_31E0;
const NUMBERS: u32 = 0x800A_368C;
/// The descriptors of the pools "Test" (the pods), "Hang", "Jdge", "cMan".
const PODS_POOL: u32 = 0x800A_1FE0;
const HANGAR_POOL: u32 = PODS_POOL + 3 * 0x28;
const JUDGE_POOL: u32 = PODS_POOL + 4 * 0x28;
const SEAT: u32 = 0x88;
/// Where the seats are.
const SEATS: u32 = 0x8011_B1B8;

#[derive(Clone, Debug)]
struct Racer {
    pilot: u32,
    who: [u8; 4],
    seen: bool,
    pads: u8,
    place: i32,
}

#[derive(Clone, Debug)]
struct Race {
    seed: u64,
    track: u32,
    racers: Vec<Racer>,
    /// The flags `+8`: 0x20 a time limit.
    flags: u32,
}

fn racer() -> BoxedStrategy<Racer> {
    (0u32..23, prop_oneof![5 => Just(*b"AAII"), 2 => Just(*b"Locl"), 1 => Just(*b"Remo")], prop::bool::weighted(0.15), 0u8..4, prop_oneof![9 => 0i32..12, 1 => Just(-1)]).prop_map(|(pilot, who, seen, pads, place)| Racer { pilot, who, seen, pads, place }).boxed()
}

fn seat(k: u32) -> u32 {
    SEATS_AT + SEAT * k
}

fn put_seats(s: &mut State, c: &Race) {
    s.randomise_memory(c.seed ^ 0x5EA7, SEATS_AT, SEAT * 12);
    for (k, r) in (0..).zip(&c.racers) {
        let a = seat(k);
        let flags = c.seed as u32 >> k << 6 | u32::from(r.seen) << 5 | c.seed as u32 >> 20 & 0x1F;
        for (off, v) in [(0, k), (4, u32::from_be_bytes(r.who)), (8, flags), (0xC, 0), (0x10, u32::from(r.pads) << 24 | c.seed as u32 >> 8), (0x14, r.place as u32), (0x18, PILOTS + 0x34 * r.pilot)] {
            wr(s, a + off, v);
        }
        for j in 0..15 {
            let v = word(s, NUMBERS + 0x3C * r.pilot + 4 * j);
            wr(s, a + 0x1C + 4 * j, v);
        }
    }
}

/// The judge, the cameras' master and a race's record at the heap's first level: the machine and the record.
fn judged(c: &Race) -> (State, u32) {
    let _d = doubles();
    let mut s = boot(c.seed, Heap { cursor: HEAP_AT, ..HEAP_8MB });
    for (id, many) in [(b"Jdge", 1), (b"cMan", 4)] {
        on_c(&mut s, imports::func_80030298, &[name(id), many]);
        on_c(&mut s, imports::func_8003FC94, &[name(id)]);
        for _ in 0..many {
            on_c(&mut s, imports::func_8003FBD4, &[name(id)]);
        }
    }
    let race = word(&s, JUDGE_POOL + 0x10);
    put_seats(&mut s, c);
    let track = TRACKS + 12 * c.track;
    let bytes = word(&s, track + 8).to_be_bytes();
    for (off, v) in [(0x1AC, u32::from(bytes[1])), (0x1B0, word(&s, track)), (0x1B4, word(&s, track + 4)), (0x1B8, u32::MAX), (0x1BC, c.racers.len() as u32), (0x1C0, u32::from(bytes[0])), (0x1C4, c.seed as u32 % 3), (8, c.flags)] {
        wr(&mut s, race + off, v);
    }
    (s, race)
}

// ---- a race with its pods, loaded by the C once for each kind and test ----

const KINDS: u32 = 5;

fn kind_of(k: u32) -> Race {
    let own = |pilot, who, seen, place| Racer { pilot, who, seen, pads: place as u8 % 4, place };
    let (track, racers) = match k {
        0 => (4, vec![own(0, *b"Locl", true, 0), own(5, *b"AAII", false, 1), own(14, *b"AAII", false, 2)]),
        1 => (16, vec![own(3, *b"Locl", false, 0), own(3, *b"Locl", false, 1), own(20, *b"AAII", true, 2)]),
        2 => (22, vec![own(7, *b"AAII", true, 0), own(8, *b"AAII", false, 1)]),
        3 => (9, vec![own(11, *b"Locl", false, 0)]),
        _ => (19, vec![own(2, *b"Remo", false, 0), own(13, *b"Locl", true, 1), own(22, *b"AAII", false, 2), own(1, *b"AAII", false, 3)]),
    };
    Race { seed: 0x337C + u64::from(k), track, racers, flags: 0 }
}

/// The race of that kind, loaded: the machine and the race's record.
fn loaded(k: u32) -> (State, u32) {
    thread_local! {
        static MADE: std::cell::RefCell<std::collections::HashMap<u32, (State, u32)>> = std::cell::RefCell::default();
    }
    MADE.with_borrow_mut(|made| {
        let (s, race) = made.entry(k).or_insert_with(|| {
            let (mut s, race) = judged(&kind_of(k));
            let _d = doubles();
            on_c(&mut s, imports::func_80060880, &[race, SEATS_AT]);
            (s, race)
        });
        (s.clone(), *race)
    })
}

// ---- func_8005337C: a race once a frame ----

const BUTTONS: u32 = 0x800D_7700;
const CREDITS: u32 = 0x800A_5998;
const MAY_END: u32 = 0x800A_59A0;
const SAYS: u32 = 0x800A_59AC;
const TRACK_NOW: u32 = 0x800A_533C;
/// What the voices have said, a word for each player.
const SAID: u32 = game::misc::FLAG_WORDS;
const HANGAR: u32 = 0x801B_4000;

#[derive(Clone, Debug)]
struct Now {
    seed: u64,
    kind: u32,
    state: u32,
    flags: u32,
    time: f32,
    limit: f32,
    buttons: [u32; 4],
    credits: bool,
    may_end: bool,
    flown: [bool; 2],
    says: f32,
    said: bool,
    track: u32,
    hangar: Vec<i8>,
    /// How the state may be unusual: [`put_now`].
    odd: u32,
}

/// Times near those that something happens at.
fn time() -> BoxedStrategy<f32> {
    prop_oneof![3 => -0.1f32..0.1, 3 => prop::sample::select(vec![0.5f32, 2.0, 3.0, 4.0]).prop_flat_map(|x| x - 0.04..x + 0.04), 2 => 0.0f32..12.0, 1 => Just(0.0f32)].boxed()
}

fn button() -> BoxedStrategy<u32> {
    prop_oneof![7 => Just(0u32), 1 => Just(1u32), 1 => Just(0x200u32), 1 => Just(0x40u32), 1 => any::<u32>()].boxed()
}

fn now() -> BoxedStrategy<Now> {
    (
        (any::<u64>(), 0u32..KINDS, prop_oneof![9 => 0u32..6, 1 => 6u32..16], prop_oneof![5 => Just(0u32), 1 => Just(0x20u32), 1 => Just(0x80u32), 1 => any::<u32>()]),
        (time(), time(), prop::array::uniform4(button()), prop::bool::weighted(0.2), any::<bool>(), prop::array::uniform2(prop::bool::weighted(0.6))),
        (prop_oneof![1 => 0.0f32..0.04, 1 => time()], prop::bool::weighted(0.3), 0u32..25, prop::collection::vec(prop_oneof![3 => 0i8..25, 1 => any::<i8>()], 0..9)),
        prop_oneof![1 => Just(0u32), 1 => any::<u32>()],
    )
        .prop_map(|((seed, kind, state, flags), (time, limit, buttons, credits, may_end, flown), (says, said, track, hangar), odd)| Now { seed, kind, state, flags, time, limit, buttons, credits, may_end, flown, says, said, track, hangar, odd })
        .boxed()
}

/// `x` with `a * x == 1` in 32 bits, `a` odd.
fn inverse(a: u32) -> u32 {
    (0..5).fold(a, |x, _| x.wrapping_mul(2u32.wrapping_sub(a.wrapping_mul(x))))
}

fn put_now(c: &Now) -> (State, u32) {
    let (mut s, race) = loaded(c.kind);
    for (a, v) in [(race + 8, c.flags & !0xF | c.state), (race + 0xC, c.time.to_bits()), (race + 0x1CC, c.limit.to_bits()), (race + 0x130, u32::from(c.flown[0])), (race + 0x154, u32::from(c.flown[1])), (race + 0x128, name(b"RStr")), (CREDITS, u32::from(c.credits)), (MAY_END, u32::from(c.may_end)), (SAYS, c.says.to_bits()), (TRACK_NOW, c.track), (SAID, u32::from(c.said) << 21), (RANDOM, c.seed as u32), (0x800A_5340, 0), (0x800A_59A8, c.seed as u32 >> 9 & 1)] {
        wr(&mut s, a, v);
    }
    for (k, &b) in (0..).zip(&c.buttons) {
        wr(&mut s, BUTTONS + 4 * k, b);
    }
    // No time passes, and it is exactly one that something happens at.
    let still = c.odd & 1 != 0;
    s.rdram.mem().write_f64(misc::FRAME_TIME, if still { 0.0 } else { 1.0 / 30.0 });
    if still && c.odd & 2 != 0 {
        let [least, most] = [0x800A_CE90, 0x800A_CE8C].map(|a| rf(&s, a));
        wf(&mut s, race + 0xC, [0.0, 0.5, 3.0, least, most][(c.odd >> 8) as usize % 5]);
    }
    for k in 0..word(&s, race + 0x1BC) {
        let pod = word(&s, seat(k) + 0x84);
        if pod != 0 {
            let bits = word(&s, pod + 0x64);
            wr(&mut s, pod + 0x64, bits ^ (c.odd >> k & 0x10) << 7);
        }
        if c.odd & 0x4 != 0 && c.odd >> k & 0x1000 != 0 {
            wr(&mut s, seat(k) + 0x84, 0);
        }
    }
    if c.odd & 0x38 == 0x38 && c.state == 0 {
        wr(&mut s, race + 0x1BC, 0);
    }
    if c.odd >> 24 & 7 == 7 {
        // The next random number is half the most.
        wr(&mut s, RANDOM, 0x4000_0000u32.wrapping_sub(0x3039).wrapping_mul(inverse(0x41C6_4E6D)));
    }
    // The things that may fall: some on their way.
    for k in 0..8 {
        wf(&mut s, 0x800A_66E0 + 4 * k, if c.seed >> k & 1 != 0 { 0.79 + 0.02 * k as f32 } else { -1.0 });
    }
    if c.state == 5 {
        s.randomise_memory(c.seed ^ 0x4A46, HANGAR, 0xD0);
        for (a, v) in [(HANGAR_POOL + 8, 1), (HANGAR_POOL + 0x10, HANGAR), (HANGAR, name(b"Hang")), (HANGAR + 4, 0)] {
            wr(&mut s, a, v);
        }
        let mut m = s.rdram.mem();
        m.write_u8(HANGAR + 0x71, if c.odd >> 27 & 7 == 7 { 0x80 | c.seed as u8 } else { c.hangar.len() as u8 });
        for (k, &x) in (0..).zip(&c.hangar) {
            m.write_u8(HANGAR + 0x72 + k, x as u8);
        }
    }
    ready(&mut s, c.seed, &[race]);
    (s, race)
}

fn pods(s: &State, race: u32) -> Vec<u32> {
    (0..word(s, race + 0x1BC)).map(|k| word(s, seat(k) + 0x84)).filter(|&p| p != 0).collect()
}

fn frame(c: &Now) -> Result<(), TestCaseError> {
    let (s, race) = put_now(c);
    let after = run("func_8005337C", misc::func_8005337C, &s)?;
    let (was, is) = (word(&s, race + 8), word(&after, race + 8));
    let (before, time) = (rf(&s, race + 0xC), rf(&after, race + 0xC));
    let step = if c.odd & 1 != 0 { 0.0 } else { 1.0 / 30.0 };
    let near = |a: f32, b: f32| (a - b).abs() < 1e-4;
    match c.state {
        0 if before - step < -1e-6 => {
            prop_assert_eq!((is & 0xF, time), (1, 0.0));
            // Everybody goes.
            prop_assert!(pods(&after, race).iter().all(|&p| word(&after, p + 0x60) & 0xF == 2));
            prop_assert!((0..word(&s, race + 0x1BC)).filter(|&k| word(&s, seat(k) + 0x84) != 0).all(|k| word(&after, seat(k) + 8) & 1 == 1));
        }
        0 if before - step > 1e-6 => {
            prop_assert!(is == was && near(time, before - step));
            let [least, most] = [0x800A_CE90, 0x800A_CE8C].map(|a| rf(&s, a));
            prop_assert!(pods(&after, race).iter().all(|&p| (word(&after, p + 0x64) & 0x800 != 0) == (least < time && time < most)));
        }
        1 => {
            prop_assert!(is & 0xF == 6 || near(time, before + step));
            if c.flags & 0x20 == 0 {
                prop_assert_eq!(is, was);
            } else {
                let ends = (!c.credits || c.may_end) && (rf(&s, race + 0x1CC) - step < 0.0 || c.buttons[0] != 0 || c.buttons[1] != 0);
                prop_assert_eq!(is & 0xF, if ends { 6 } else { 1 });
            }
        }
        3 if is == was => prop_assert!((-0.2..=3.0).contains(&time)),
        7.. => prop_assert_eq!(is, was),
        _ => {}
    }
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// Any state at any time, any buttons.
    #[test]
    fn func_8005337C(c in now()) {
        frame(&c)?;
    }

    /// The flight and what comes after it.
    #[test]
    fn func_8005337C_flight(c in now(), state in 4u32..6, few in prop::bool::weighted(0.7)) {
        let buttons = if few { [0; 4] } else { c.buttons };
        frame(&Now { state, buttons, flags: c.flags & if few { !0x60 } else { u32::MAX }, ..c })?;
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(384))]

    /// No time passes, at the very times that something happens.
    #[test]
    fn func_8005337C_edges(c in now(), state in prop::sample::select(vec![0u32, 1, 3, 4, 5]), odd: u32) {
        let odd = odd & !0x30 | 3;
        // (The time that matters in the state.)
        let at = match state {
            0 => [0u32, 3, 4][(odd >> 16) as usize % 3],
            3 => 2,
            4 => 1,
            _ => 0,
        };
        let (flags, limit, flown) = match state {
            1 => (0x20, 0.0, c.flown),
            4 => (0x80, c.limit, [true; 2]),
            _ => (0, c.limit, c.flown),
        };
        frame(&Now { state, flags, limit, flown, buttons: [0; 4], odd: odd & 0xFFFF_00FF & !4 | at << 8, says: if state == 5 { 0.0 } else { c.says }, credits: false, ..c })?;
    }

    /// The race with a limit: a button of the first or the second player ends it, in the credits only when it may end.
    #[test]
    fn func_8005337C_race(c in now(), press in 0u32..5, credits: bool) {
        let buttons = std::array::from_fn(|k| u32::from(k as u32 == press) * (c.seed as u32 | 1));
        frame(&Now { state: 1, flags: c.flags | 0x20, limit: 5.0, buttons, credits, ..c })?;
    }

    /// The race begins, by the record without anybody, though the seats have pods.
    #[test]
    fn func_8005337C_nobody(c in now()) {
        let (mut s, race) = put_now(&Now { state: 0, time: -0.05, odd: 0, ..c });
        wr(&mut s, race + 0x1BC, 0);
        let after = run("func_8005337C", misc::func_8005337C, &s)?;
        prop_assert_eq!((word(&after, race + 8) & 0xF, word(&after, race + 0xC)), (1, 0));
        prop_assert_eq!(word(&after, seat(0) + 8), word(&s, seat(0) + 8));
    }

    /// Something is said of a track that the hangar's list has: the random number is exactly a half, or any.
    #[test]
    fn func_8005337C_says(c in now(), half in prop::bool::weighted(0.7), last in 0u32..25) {
        let hangar = vec![last as i8, c.track as i8];
        let odd = if half { 7 << 24 } else { 0 };
        let (s, _) = put_now(&Now { state: 5, says: 0.0, said: false, buttons: [0; 4], hangar, odd, ..c });
        run("func_8005337C", misc::func_8005337C, &s)?;
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(96))]

    /// The race's end, or another half a second of it.
    #[test]
    fn func_8005337C_ends(c in now()) {
        frame(&Now { state: 6, ..c })?;
    }
}

// ---- func_8005CBD8: the messages of a race's judge ----

/// A race's record that anything may be in, no race loaded.
fn judge(seed: u64, kind: u32) -> (State, u32) {
    let (mut s, race) = judged(&Race { seed, ..kind_of(kind) });
    let kept: Vec<u32> = (0..2).chain(0x1AC / 4..0x1BC / 4 + 1).map(|k| word(&s, race + 4 * k)).collect();
    s.randomise_memory(seed ^ 0xCBD8, race, 0x1E8);
    for (k, v) in (0..2).chain(0x1AC / 4..0x1BC / 4 + 1).zip(kept) {
        wr(&mut s, race + 4 * k, v);
    }
    s.randomise_memory(seed ^ 0xCBD9, MESSAGE, 0x100);
    wr(&mut s, SEATS, SEATS_AT);
    (s, race)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    /// All but "Begn".
    #[test]
    fn func_8005CBD8(seed: u64, kind in 0u32..KINDS, what in prop_oneof![9 => prop::sample::select(vec![*b"JAsn", *b"Join", *b"Load", *b"Mstr", *b"Paws", *b"RSet", *b"Slep", *b"Wake"]), 1 => any::<[u8; 4]>(), 1 => prop::sample::select(vec![*b"Msts", *b"Mstq", *b"Mstv"])], own in 0u32..5, to_camera: bool, by in prop_oneof![1 => Just(0u32), 3 => Just(u32::MAX), 1 => any::<u32>()], how in 0u32..4, ended in prop::bool::weighted(0.2)) {
        let (mut s, race) = judge(seed, kind);
        let camera = word(&s, JUDGE_POOL + 0x28 * 4 + 0x10);
        for (off, v) in [(0, name(&what)), (4, by), (8, how), (0xC, 0)] {
            wr(&mut s, MESSAGE + off, v);
        }
        wr(&mut s, 0x800A_5340, u32::from(ended));
        if &what == b"JAsn" {
            for (off, v) in [(8, own), (0xC, if to_camera { camera } else { race })] {
                wr(&mut s, MESSAGE + off, v);
            }
            for k in 0..12 {
                wr(&mut s, seat(k) + 0x84, 0);
            }
        }
        // The other bits of what sleeps (0x100, a free one, would get no messages), and perhaps a race without racers.
        let number = word(&s, race + 4) & 0xFFFF_0000;
        wr(&mut s, race + 4, number | (seed >> 32) as u32 & 0xFEFF);
        if &what == b"JAsn" && seed >> 48 & 3 == 0 {
            wr(&mut s, race + 0x1BC, 0);
        }
        ready(&mut s, seed, &[race, MESSAGE, MESSAGE]);
        let after = run("func_8005CBD8", misc::func_8005CBD8, &s)?;
        let known = [b"JAsn", b"Join", b"Load", b"Mstr", b"Paws", b"RSet", b"Slep", b"Wake", b"Begn"].contains(&&what);
        prop_assert_eq!(after.ctx.gpr[V0], u64::from(known));
        let (was, is) = (word(&s, race + 4), word(&after, race + 4));
        match &what {
            b"Slep" | b"RSet" => prop_assert_eq!(is, was | 0x1000),
            b"Wake" => prop_assert_eq!(is, was & !0x1000),
            b"Load" => {
                prop_assert_eq!(is, was | 0x1000);
                for at in [0x64, 0x164] {
                    prop_assert!((0..16).all(|k| rf(&after, race + at + 4 * k) == f32::from(k % 5 == 0)));
                }
                prop_assert_eq!([8, 0xC, 0x2C, 0x30, 0x130, 0x1E4].map(|off| word(&after, race + off)), [0; 6]);
                prop_assert_eq!(word(&after, race + 0x124), 2);
            }
            b"Mstr" => prop_assert_eq!(word(&after, race + 8), word(&s, race + 8) & !0x10),
            b"Paws" => {
                let goes = (by as i32) < 0 && (how == 1 || how == 2) && !ended;
                prop_assert_eq!(word(&after, 0x800A_5340), u32::from(goes || ended));
                if goes {
                    prop_assert_eq!(word(&after, race + 0x128), name(if how == 1 { b"Abrt" } else { b"RStr" }));
                }
            }
            b"JAsn" => {
                let there = own < word(&s, race + 0x1BC);
                prop_assert_eq!([0, 8].map(|off| word(&after, MESSAGE + off)), [name(b"NAsn"), if there { 0 } else { own }]);
            }
            _ => {}
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(36))]

    /// A race begins: on any track, with or without a limit, in the credits or not.
    #[test]
    fn func_8005CBD8_begins(seed: u64, track in prop_oneof![2 => 0u32..25, 1 => 9u32..12, 1 => Just(10u32), 1 => Just(12u32), 1 => Just(13u32)], racers in prop::collection::vec(racer(), 1..4), limit in prop_oneof![2 => Just(0u32), 1 => 1u32..100, 1 => Just(1u32), 1 => Just(u32::MAX)], mirrored in 0u32..3, credits in 0u32..8, apart: bool) {
        let racers: Vec<Racer> = (0..).zip(racers).map(|(k, r)| Racer { place: k, ..r }).collect();
        let c = Race { seed, track, racers, flags: 0 };
        let (mut s, race) = judged(&c);
        let kept: [u32; 5] = std::array::from_fn(|k| word(&s, race + [0x1AC, 0x1B0, 0x1B4, 0x1BC, 0x1C0][k]));
        s.randomise_memory(seed ^ 0xBE61, race + 8, 0x1E0);
        s.randomise_memory(seed ^ 0xBE62, MESSAGE, 0x100);
        let [planet, model, spline, many, course] = kept;
        for (k, v) in (0..).zip([name(b"Begn"), SEATS_AT, many, planet, model, spline, u32::MAX, course, limit, 3]) {
            wr(&mut s, MESSAGE + 4 * k, v);
        }
        for (off, v) in [(0x28, 61.5), (0x2C, 20.25), (0xA8, 71.5), (0xAC, 30.25)] {
            wf(&mut s, MESSAGE + off, v);
        }
        for (a, v) in [(MESSAGE + 0x34, mirrored), (0x800D_697C, seed as u32), (CREDITS, u32::from(credits > 0)), (0x800A_599C, credits), (0x800A_5340, seed as u32), (0x800A_59A4, (seed >> 32) as u32)] {
            wr(&mut s, a, v);
        }
        ready(&mut s, seed, &[race, MESSAGE, if apart { MESSAGE + 0x80 } else { MESSAGE }]);
        let after = run("func_8005CBD8", misc::func_8005CBD8, &s)?;
        prop_assert_eq!(after.ctx.gpr[V0], 1);
        let flags = word(&after, race + 8);
        let players = c.racers.iter().any(|r| &r.who == b"Locl");
        prop_assert_eq!((flags & 0xF, flags & 0x20 != 0, flags & 0x40 != 0, flags & 0x80), (4, limit as i32 > 0, !players, 0));
        prop_assert_eq!((rf(&after, race + 0xC), rf(&after, race + 0x1CC)), (0.5, limit as i32 as f32));
        prop_assert_eq!([0x1D0, 0x1D4].map(|off| rf(&after, race + off)), if apart { [71.5, 30.25] } else { [61.5, 20.25] });
        prop_assert_eq!(word(&after, 0x800D_697C) >> 14 & 1, u32::from(mirrored == 1));
        if credits > 0 {
            prop_assert_eq!((word(&after, 0x800A_599C), word(&after, race + 0x124)), (if credits == 5 { 1 } else { credits + 1 }, 4));
            prop_assert_eq!(word(&after, MAY_END), u32::from(credits == 5));
        }
    }
}

// ---- func_800718DC: a pod's messages ----

/// The last eight hits: how hard, the kind's first letter, how many.
const HARD: u32 = 0x800A_5B70;
const LETTERS: u32 = 0x800A_5B90;
const LAST: u32 = 0x800A_5B98;
const ANSWERS: u32 = 0x801B_5000;

#[derive(Clone, Debug)]
struct Told {
    seed: u64,
    kind: u32,
    which: usize,
    flags: u32,
    /// `+0x1998`, `+0x1A0`, how hard.
    lately: i32,
    fast: f32,
    hard: f32,
    small: bool,
    last: u32,
    meters: [f32; 6],
    /// One of the next random numbers is exactly a limit: which one, which limit.
    aim: Option<(u32, usize)>,
}

fn told() -> BoxedStrategy<Told> {
    (
        (any::<u64>(), 0u32..KINDS, 0usize..4),
        (prop_oneof![3 => Just(0x20u32), 2 => Just(0u32), 1 => Just(0x100), 1 => Just(0x40), 2 => any::<u32>()], prop::bool::weighted(0.2)),
        (prop_oneof![4 => -10i32..500, 2 => 490i32..510, 1 => any::<i32>()], 0.0f32..400.0, prop_oneof![5 => 0.0f32..16000.0, 1 => -100.0f32..1.0, 1 => Just(2000.0f32)], any::<bool>(), 0u32..8, prop::array::uniform6(0.0f32..1.2)),
        prop::option::weighted(0.4, (1u32..9, 0usize..6)),
    )
        .prop_map(|((seed, kind, which), (flags, much), (lately, fast, hard, small, last, meters), aim)| Told { seed, kind, which, flags: flags | u32::from(much) << 30, lately, fast, hard, small, last, meters, aim })
        .boxed()
}

fn put_told(c: &Told, words: &[u32]) -> (State, u32) {
    let (mut s, race) = loaded(c.kind);
    let pods = pods(&s, race);
    let pod = pods[c.which % pods.len()];
    s.randomise_memory(c.seed ^ 0x18DC, MESSAGE, 0x100);
    s.randomise_memory(c.seed ^ 0x18DD, ANSWERS, 0x100);
    s.randomise_memory(c.seed ^ 0x18DE, HARD, 0x2C);
    for (k, &v) in (0..).zip(words) {
        wr(&mut s, MESSAGE + 4 * k, v);
    }
    for k in 0..6 {
        wf(&mut s, MESSAGE + 0x80 + 8 + 4 * k, c.hard + 8.0 * k as f32);
        wf(&mut s, pod + 0x288 + 4 * k, c.meters[k as usize]);
    }
    for (a, v) in [(pod + 0x60, c.flags), (pod + 0x64, 0), (pod + 0x1998, c.lately as u32), (pod + 0x1A0, c.fast.to_bits()), (LAST, c.last), (RANDOM, c.seed as u32), (0x8000_0318, if c.small { 0x40_0000 } else { 0x80_0000 })] {
        wr(&mut s, a, v);
    }
    if let Some((steps, which)) = c.aim {
        // (What is compared with 0.5 and 0.25, and how often the pilot says something.)
        let limit = [0x800A_D8D4, 0x800A_D8EC, 0x800A_D8FC, 0x800A_D914].map(|a| rf(&s, a));
        let limit = if which < 4 { limit[which] } else { 0.25 * (which - 3) as f32 };
        let x = (0..steps).fold((limit * 2_147_483_648.0) as u32, |x, _| x.wrapping_sub(0x3039).wrapping_mul(inverse(0x41C6_4E6D)));
        wr(&mut s, RANDOM, x);
    }
    ready(&mut s, c.seed, &[pod, MESSAGE, MESSAGE + 0x80]);
    (s, pod)
}

/// The kinds of hits, and the parts each may hurt.
const HITS: [([u8; 4], &[u32]); 10] = [(*b"Bits", &[]), (*b"Botm", &[0, 1, 2, 3, 4, 5]), (*b"KPow", &[0, 1, 3, 4]), (*b"LtFt", &[0, 1, 3]), (*b"LtSd", &[0, 1, 2]), (*b"RtFt", &[0, 3, 4]), (*b"RtSd", &[3, 4, 5]), (*b"T201", &[0, 1, 2, 3, 4, 5]), (*b"VhLt", &[0, 1, 2, 3, 4, 5]), (*b"Else", &[])];

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1536))]

    #[test]
    fn func_800718DC_hit(c in told(), (what, parts) in prop::sample::select(HITS.to_vec()), other in prop::option::weighted(0.08, prop_oneof![any::<u32>(), prop::sample::select(vec![*b"LtSe", *b"LtSg", *b"LtSc", *b"LtSk"]).prop_map(|x| name(&x))]), nobody in prop::bool::weighted(0.05)) {
        let (what, parts) = other.filter(|&x| !HITS.iter().any(|h| name(&h.0) == x)).map_or((name(&what), parts), |x| (x, &[]));
        let (mut s, pod) = put_told(&c, &[name(b"Hitt"), what]);
        for k in 0..6 {
            let a = pod + 0x2A0 + 4 * k;
            wr(&mut s, a, (c.seed as u32 >> k) & !1);
        }
        wf(&mut s, pod + 0x2C4, 0.0);
        wr(&mut s, pod + 0x324, c.seed as u32);
        if nobody {
            wr(&mut s, pod + 0x1E70, 0);
        }
        let after = run("func_800718DC", misc::func_800718DC, &s)?;
        prop_assert_eq!(after.ctx.gpr[V0], 1);
        let hard = if c.flags >> 30 & 1 != 0 { c.hard * 4.0 } else { c.hard } / 2000.0;
        let player = !nobody && c.flags & 0x20 != 0;
        prop_assert_eq!(word(&after, LAST), if player { (c.last + 1) % 8 } else { c.last });
        if player {
            prop_assert_eq!(rf(&after, HARD + 4 * c.last), hard);
            prop_assert_eq!(word(&after, LETTERS + (c.last & !3)).to_be_bytes()[(c.last & 3) as usize], what.to_be_bytes()[0]);
        }
        let hurt: Vec<u32> = (0..6).filter(|k| word(&after, pod + 0x2A0 + 4 * k) & 1 != 0).collect();
        // (Nobody is hurt with those bits of its flags.)
        if nobody || parts.is_empty() || c.flags & 0x6000 != 0 {
            prop_assert!(hurt.is_empty());
        } else {
            prop_assert!(!hurt.is_empty() && hurt.iter().all(|k| parts.contains(k)), "{:?} {:?}", hurt, parts);
            prop_assert!((rf(&after, pod + 0x2C4) - hard).abs() <= 1e-4 * hard.abs().max(1.0));
        }
        if !nobody {
            prop_assert_eq!(word(&after, pod + 0x2B8), if parts.is_empty() { word(&s, pod + 0x2B8) } else { 1.0f32.to_bits() });
            if what == name(b"VhLt") {
                prop_assert!((2.0..=8.0).contains(&rf(&after, pod + 0x308)));
            }
            if what == name(b"Bits") {
                prop_assert_eq!(word(&after, pod + 0x324), u32::MAX);
            }
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// The messages without more to them, those from another machine, and none.
    #[test]
    fn func_800718DC(c in told(), what in prop_oneof![9 => prop::sample::select(vec![*b"Aloc", *b"Free", *b"Go!!", *b"Load", *b"RSet", *b"RmCn", *b"RmHi", *b"RmLc", *b"RmTh"]), 1 => any::<[u8; 4]>(), 1 => prop::sample::select(vec![*b"RSeu", *b"RSew", *b"RSes", *b"RSez"])], remote in prop::bool::weighted(0.8), from in prop_oneof![1 => Just(u32::MAX), 2 => 0u32..4], own in prop_oneof![1 => Just(u32::MAX), 2 => 0u32..4], gone: bool) {
        let c = Told { flags: if remote { c.flags | 0x40 } else { c.flags & !0x40 }, ..c };
        let (mut s, pod) = put_told(&c, &[name(&what), from]);
        wr(&mut s, pod + 0x1E74, own);
        let bits = word(&s, pod + 4);
        wr(&mut s, pod + 4, bits & !0x100 | u32::from(gone) << 8);
        let after = run("func_800718DC", misc::func_800718DC, &s)?;
        let is = |off: u32| word(&after, pod + off);
        let known = remote && own == from;
        let want = match &what {
            b"Aloc" | b"Free" | b"Go!!" | b"Load" | b"RSet" | b"RmCn" | b"RmLc" | b"RmTh" => 1,
            b"RmHi" => if remote && (own as i32) < 0 { 2 } else { 1 },
            _ => 0,
        };
        prop_assert_eq!(after.ctx.gpr[V0], want);
        let given = MESSAGE + 0x80;
        match &what {
            b"Go!!" => prop_assert_eq!(is(0x60), c.flags & !0xF | 2),
            b"Load" | b"RSet" => prop_assert_eq!(is(4) & 0x100, 0x100),
            b"RmHi" if want == 2 => {
                prop_assert_eq!(is(0x1E74), from);
                prop_assert!((0..6).all(|k| is(0x1E8C + 4 * k) == word(&s, pod + 8 + 4 * k)));
            }
            b"RmCn" if known => prop_assert_eq!([0x1E78, 0x1E7C, 0x1E80].map(is), [given + 8, given + 0xC, MESSAGE + 0x10].map(|a| word(&s, a))),
            b"RmLc" if known => prop_assert!((0..6).all(|k| is(0x1E8C + 4 * k) == word(&s, given + 8 + 4 * k))),
            b"RmTh" if known => prop_assert_eq!(is(0x1E88), word(&s, given + 0xC)),
            _ => prop_assert!((2..0x7B8).all(|k| is(4 * k) == word(&s, pod + 4 * k))),
        }
    }

    /// Questions, each with its place for the answer.
    #[test]
    fn func_800718DC_asked(c in told(), asked in prop::collection::vec(prop_oneof![9 => prop::sample::select(vec![*b"1st?", *b"2nd?", *b"3rd?", *b"CamP"]), 1 => Just(*b"4th?")], 0..5), place in -1i16..5) {
        let mut words = vec![name(b"Qery")];
        for (k, what) in (0..).zip(&asked) {
            words.extend([name(what), ANSWERS + 0x10 * k]);
        }
        words.push(name(b"Qery"));
        let (mut s, pod) = put_told(&c, &words);
        let of = word(&s, pod + 0x1E70);
        s.rdram.mem().write_u16(of + 0x5C, place as u16);
        let after = run("func_800718DC", misc::func_800718DC, &s)?;
        prop_assert_eq!(after.ctx.gpr[V0], 1);
        for (k, what) in (0..).zip(&asked) {
            let a = ANSWERS + 0x10 * k;
            let its = [b"1st?", b"2nd?", b"3rd?"].iter().position(|x| x == &what).map(|k| k as i16 + 1);
            if what != b"CamP" {
                prop_assert_eq!(word(&after, a), if its == Some(place) { pod } else { word(&s, a) });
            } else {
                prop_assert!((0..3).any(|j| word(&after, a + 4 * j) != word(&s, a + 4 * j)));
            }
        }
    }

    /// Put on its spline again, and how far away its parts change.
    #[test]
    fn func_800718DC_put(c in told(), detail: bool, by in prop_oneof![5 => -1i32..4, 1 => any::<i32>()], row in 0u32..4) {
        let (what, by) = if detail { (b"sLOD", row) } else { (b"Snap", by as u32) };
        let (s, pod) = put_told(&c, &[name(what), by]);
        let after = run("func_800718DC", misc::func_800718DC, &s)?;
        prop_assert_eq!(after.ctx.gpr[V0], 1);
        let parts = word(&s, pod + 0x344);
        if detail && parts != 0 {
            // The first distance is always 0; then the table's from the first or the second on.
            let table = if c.flags & 0x20 != 0 { 0x800A_5B9C } else { 0x800A_5C1C } + 0x20 * row;
            for (off, from) in [(0x14, 0), (4, 4), (8, 4), (0xC, 4), (0x10, 4)] {
                let node = word(&s, parts + off);
                if node != 0 && word(&s, node) == 0x5066 {
                    prop_assert_eq!([word(&after, node + 0x1C), word(&after, node + 0x20)], [0, word(&s, table + from)]);
                }
            }
        }
    }
}
