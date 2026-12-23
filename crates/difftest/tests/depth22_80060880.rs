//! A race is loaded and ends (func_80072AD0, func_8005F4D8, func_800600A0, func_80060880, func_80052E44, game::misc). Recompiled C
//! vs Rust with the callees as C: registers and whole RDRAM (`compare`), and facts asserted beside. The state is the
//! boot code's, the pools the game's own with their own functions, the track, its spline and what is before the function
//! made by the C. All that comes from the ROM is read from baserom.z64 at test time (nothing ROM-derived is stored in the
//! repository).

// Tests are named after the functions (func_80060880), capitals included.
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

fn half(s: &State, a: u32) -> i16 {
    (word(s, a & !3) >> (16 * (1 - (a >> 1 & 1)))) as i16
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
/// The descriptors of the pools "Test" (the pods), "Jdge", "cMan".
const PODS_POOL: u32 = 0x800A_1FE0;
const JUDGE_POOL: u32 = PODS_POOL + 4 * 0x28;
const SEAT: u32 = 0x88;
/// How many players there are, where the seats are, the race's players, the group the pods hang in.
const PLAYERS: u32 = 0x800A_52BC;
const SEATS: u32 = 0x8011_B1B8;
const FIRST: u32 = 0x8011_B1BC;
const GROUP: u32 = 0x8011_ACC0;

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

/// The race's track, spline, start and shadows by the C, as [`func_80060880`](misc::func_80060880) has them made: all but the pods.
fn on_track(c: &Race) -> (State, u32) {
    let (mut s, race) = judged(c);
    let _d = doubles();
    on_c(&mut s, imports::func_8002FA00, &[1]);
    let players = c.racers.iter().filter(|r| &r.who == b"Locl").count() as u32;
    wr(&mut s, PLAYERS, players);
    wr(&mut s, 0x800A_6950, u32::from(players > 1));
    for f in [imports::func_8005EF08, imports::func_8005F9CC, imports::func_8005FA38, imports::func_80060030, imports::func_80060668] {
        on_c(&mut s, f, &[race]);
    }
    (s, race)
}

/// The race's one racer's pod, taken from the pool, its models loaded by the C: the pod, the whole model, the simple one's two
/// nodes and the second model.
struct Models {
    pod: u32,
    whole: u32,
    simple: u32,
    node: u32,
    second: u32,
}

fn modelled(s: &mut State, race: u32, r: &Racer, whole: bool, second: bool) -> Models {
    let _d = doubles();
    let many = word(s, race + 0x1BC);
    on_c(s, imports::func_80030298, &[name(b"Test"), many]);
    on_c(s, imports::func_8003FC94, &[name(b"Test")]);
    let pod = on_c(s, imports::func_8003FBD4, &[name(b"Test")]);
    let of = PILOTS + 0x34 * r.pilot;
    let mut m = Models { pod, whole: 0, simple: 0, node: 0, second: 0 };
    if whole {
        let which = word(s, of + 4);
        m.whole = on_c(s, imports::func_800305E8, &[which]);
        if second {
            let which = word(s, of + 8);
            m.second = on_c(s, imports::func_800305E8, &[which]);
            on_c(s, imports::func_80030A7C, &[m.whole, m.second]);
        }
    } else {
        let which = word(s, of + 0xC);
        let model = on_c(s, imports::func_800305E8, &[which]);
        (m.simple, m.node) = (word(s, model), word(s, model + 4));
    }
    m
}

fn race(track: BoxedStrategy<u32>, many: core::ops::Range<usize>) -> BoxedStrategy<Race> {
    (any::<u64>(), track, prop::collection::vec(racer(), many), prop_oneof![7 => Just(0u32), 1 => Just(0x20)]).prop_map(|(seed, track, racers, flags)| Race { seed, track, racers, flags }).boxed()
}

fn any_track() -> BoxedStrategy<u32> {
    (0u32..25).boxed()
}

const PARTS_AT: u32 = 0x801B_5000;

/// The parts at `offs` that the whole model lacks: a node without children for each.
fn fill_parts(s: &mut State, whole: u32, offs: &[u32]) {
    let _d = doubles();
    for (k, &off) in (0..).zip(offs) {
        if word(s, whole + off) == 0 {
            let node = PARTS_AT + 0x60 * k;
            on_c(s, imports::func_80018324, &[node, 0xD065]);
            wr(s, whole + off, node);
        }
    }
}

// ---- func_80072AD0: a pod before the race ----

const MATRIX: u32 = 0x801B_4000;

/// The number of a place on the grid as the pod keeps it.
fn grid(place: i32) -> u32 {
    match place {
        ..0 => 0,
        0 | 1 => place as u32 + 1,
        2..=5 => place as u32,
        _ => place as u32 - 1,
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(96))]

    /// A pod with its whole model or none, on any track at any place of the grid.
    #[test]
    fn func_80072AD0(c in race(any_track(), 1..2), whole in prop::bool::weighted(0.8), views in prop_oneof![6 => 0u32..6, 1 => Just(u32::MAX)], two in prop_oneof![4 => 0u32..4, 1 => Just(u32::MAX)], own in 0u32..2, there in prop::bool::weighted(0.9)) {
        let (mut s, race) = on_track(&c);
        let r = c.racers[0].clone();
        let m = modelled(&mut s, race, &r, whole, false);
        let pod = m.pod;
        wr(&mut s, seat(0) + 0x84, pod);
        let _d = doubles();
        let place = r.place.clamp(0, 9) as u32;
        on_c(&mut s, imports::func_8005F33C, &[race, MATRIX, place]);
        // Parts that the game's models lack, or lacking ones that they have.
        if m.whole != 0 && c.seed & 6 == 2 {
            fill_parts(&mut s, m.whole, &[0x38, 0x3C, 0x40, 0xF4]);
        }
        if m.whole != 0 && c.seed & 6 == 4 {
            wr(&mut s, m.whole + [0xF8, 8, 0x10, 0x38][(c.seed >> 8) as usize & 3], 0);
        }
        let element = [0, 4].map(|off| word(&s, pod + off));
        s.randomise_memory(c.seed ^ 0x2AD0, pod, 0x1EE8);
        for (off, v) in [(0, element[0]), (4, element[1]), (0x1E70, seat(0))] {
            wr(&mut s, pod + off, v);
        }
        let way = word(&s, race + 0x2C);
        let ground = word(&s, race + 0x30);
        let id = half(&s, pod + 4) as u32;
        ready(&mut s, c.seed, &[pod, if there { way } else { 0 }, m.whole, ground, id, MATRIX, r.place as u32, two, views, own]);
        let after = run("func_80072AD0", misc::func_80072AD0, &s)?;
        let kind = match &r.who {
            b"Locl" => 0x20,
            b"Remo" => 0x40,
            _ => 0x80,
        };
        prop_assert_eq!(word(&after, pod + 0x60), kind | u32::from(r.seen) << 8);
        prop_assert_eq!(word(&after, pod + 0xAC), if there { way } else { 0 });
        prop_assert_eq!([0x238, 0x23C].map(|off| word(&after, pod + off)), [grid(r.place); 2]);
        prop_assert_eq!([0x344, 0x13C, 0x300].map(|off| word(&after, pod + off)), [m.whole, ground, id]);
        prop_assert_eq!(word(&after, pod + 0x304), if own != 0 && kind == 0x20 && r.pads != 0 { 2 } else { 0 });
        // Its numbers, 2.0 between the last two.
        for j in 0..15 {
            let to = pod + if j == 14 { 0xA8 } else { 0x6C + 4 * j };
            prop_assert_eq!(word(&after, to), word(&s, seat(0) + 0x1C + 4 * j));
        }
        prop_assert_eq!(rf(&after, pod + 0xA4), 2.0);
        // On the grid, but as high as it hovers.
        prop_assert_eq!([0x50, 0x54].map(|off| word(&after, pod + off)), [0x30, 0x34].map(|off| word(&s, MATRIX + off)));
        for k in 0..18 {
            prop_assert!((0..16).all(|j| word(&after, pod + 0x19BC + 0x40 * k + 4 * j) == word(&after, pod + 0x20 + 4 * j)));
        }
        prop_assert!((0..4).all(|k| (0.0..60.0).contains(&rf(&after, pod + 0x199C + 4 * k))));
        if r.pilot == 14 {
            prop_assert_eq!([0x1E64, 0x1E68].map(|off| rf(&after, pod + off)), [3.0, 5.0]);
        } else if !whole {
            prop_assert_eq!([0x1E64, 0x1E68].map(|off| rf(&after, pod + off)), [2.0, 2.0]);
        }
    }
}

// ---- func_8005F4D8: a racer gets its pod ----

proptest! {
    #![proptest_config(ProptestConfig::with_cases(128))]

    /// With the whole model, with its second one or not, with the simple one or none.
    #[test]
    fn func_8005F4D8(c in race(any_track(), 1..2), how in prop_oneof![3 => Just(0u32), 3 => Just(1u32), 2 => Just(2u32), 1 => Just(3u32)], number in prop_oneof![1 => Just(u32::MAX), 2 => 1u32..12], players in 0u32..4, mirrored in 0u32..3, hung in 0u32..4, before in 0u32..3) {
        let c = Race { racers: vec![Racer { place: c.racers[0].place.max(0) % 10, ..c.racers[0].clone() }], ..c };
        let (mut s, race) = on_track(&c);
        // (Not always the pool's first pod.)
        wr(&mut s, race + 0x1BC, 1 + before);
        let mut m = modelled(&mut s, race, &c.racers[0], how < 2, how == 0);
        let first = m.pod;
        m.pod += before * word(&s, PODS_POOL + 0xC);
        wr(&mut s, race + 0x1BC, 1);
        if how == 3 {
            (m.simple, m.node) = (0, 0);
        }
        // (The pod goes back to its pool, those before it are taken.)
        let bits = word(&s, first + 4) & !0x100;
        for k in 0..=before {
            let pod = first + k * word(&s, PODS_POOL + 0xC);
            wr(&mut s, pod + 4, k << 16 | bits & 0xFFFF | u32::from(k == before) << 8);
        }
        // The simple model's nodes are hidden before, or not.
        for node in [m.simple, m.node].into_iter().filter(|&n| n != 0 && c.seed & 2 != 0) {
            let shown = word(&s, node + 4);
            wr(&mut s, node + 4, shown & !3);
        }
        // Parts that the game's models lack: a node without children for each.
        if m.whole != 0 && c.seed & 4 != 0 {
            fill_parts(&mut s, m.whole, &[0xC, 0x10, 0x1C, 0x24, 0x104, 0x108, 0x11C, 0x120, 0x124]);
        }
        for (a, v) in [(PLAYERS, players), (0x8011_AD24, mirrored), (GROUP + 0x14, hung)] {
            wr(&mut s, a, v);
        }
        ready(&mut s, c.seed, &[race, seat(0), number, m.whole, m.second, m.simple, m.node, c.seed as u32 & 1]);
        let after = run("func_8005F4D8", misc::func_8005F4D8, &s)?;
        let of = seat(0);
        prop_assert_eq!([word(&after, of + 0x84), word(&after, m.pod + 0x1E70)], [m.pod, of]);
        prop_assert_eq!([0x64, 0x68, 0x6C, 0x70].map(|off| rf(&after, of + off)), [-1.0; 4]);
        prop_assert_eq!([0x58, 0x74, 0x78, 0x7C, 0x60].map(|off| word(&after, of + off)), [0; 5]);
        prop_assert_eq!((half(&after, of + 0x5C), word(&after, of + 8)), (-1, word(&s, of + 8) & !3));
        prop_assert_eq!([0x348, 0x34C].map(|off| word(&after, m.pod + off)), [m.simple, m.node]);
        let list = word(&after, GROUP + 0x18);
        let last = word(&after, list + 4 * hung);
        let node = 0x8011_AD60 + 0x58 * mirrored;
        match how {
            0 | 1 => {
                prop_assert_eq!([last, word(&after, m.pod + 0x1994), word(&after, 0x8011_AD24)], [word(&s, m.whole), node, mirrored + 1]);
                // The same children, upside down.
                prop_assert_eq!([0, 0x14, 0x18].map(|off| word(&after, node + off)), [0xD065, 1, word(&after, last + 0x18)]);
                prop_assert_eq!([0x1C, 0x2C, 0x3C].map(|off| rf(&after, node + off)), [1.0, 1.0, -1.0]);
            }
            2 => prop_assert_eq!([last, word(&after, m.pod + 0x1994), word(&after, m.simple + 4) & 3], [m.simple, 0, 3]),
            _ => prop_assert_eq!(word(&after, m.pod + 0x1994), word(&s, SP_AT - 0xE8 + 0x84)),
        }
        prop_assert_eq!(word(&after, GROUP + 0x14), hung + u32::from(how != 3));
    }
}

// ---- func_800600A0: the racers get their pods ----

/// How much each racer's models took, the colours, whether two have the same pilot, how many are left if the memory is too small.
const TOOK: u32 = 0x8011_B1F0;
const COLOURS: u32 = 0x8011_B230;
const TWICE: u32 = 0x800A_52C0;
const CUT: u32 = 0x800A_52D8;

fn put_race(c: &Race) -> (State, u32) {
    let c = Race { racers: c.racers.iter().enumerate().map(|(k, r)| Racer { place: k as i32 % 10, ..r.clone() }).collect(), ..c.clone() };
    let (mut s, race) = on_track(&c);
    s.randomise_memory(c.seed ^ 0xA0, TOOK - 8, 0x80);
    // Other bits than the time limit's of the race's flags.
    let flags = word(&s, race + 8);
    wr(&mut s, race + 8, flags | (c.seed >> 40) as u32 & 0xFF07);
    (s, race)
}

/// Room for the pods and `left` bytes of their models in the heap (less than two and a half whole ones').
fn nearly_full(s: &mut State, c: &Race, left: u32) {
    let level = word(s, LEVEL);
    let end = word(s, HEAP_END);
    wr(s, CURSORS + 4 * level, (end - 0x1EE8 * c.racers.len() as u32 - left) & !0xF);
}

fn pods_check(c: &Race, s: &State, after: &State, race: u32) -> Result<(), TestCaseError> {
    let many = word(after, race + 0x1BC);
    let cut = many < c.racers.len() as u32;
    prop_assert_eq!(word(after, CUT), if cut { many } else { word(s, CUT) });
    prop_assert_eq!(word(after, SEATS), SEATS_AT);
    let mut pods: Vec<u32> = (0..many).map(|k| word(after, seat(k) + 0x84)).collect();
    pods.sort_unstable();
    pods.dedup();
    prop_assert_eq!(pods.len() as u32, many);
    let (pool, long) = (word(after, PODS_POOL + 0x10), word(after, PODS_POOL + 0xC));
    prop_assert!(pods.iter().all(|&p| p >= pool && (p - pool) % long == 0 && (p - pool) / long < c.racers.len() as u32));
    for (k, r) in (0..many).zip(&c.racers) {
        let pod = word(after, seat(k) + 0x84);
        prop_assert_eq!(word(after, pod + 0x1E70), seat(k));
        let colour = word(s, PILOTS + 0x34 * r.pilot + 0x14);
        prop_assert_eq!(word(after, COLOURS + 4 * k), word(s, colour) << 16 | word(s, colour + 4) >> 24 << 8);
    }
    let twice = c.racers.iter().enumerate().any(|(k, r)| c.racers[..k].iter().any(|x| x.pilot == r.pilot));
    prop_assert_eq!(word(after, TWICE), u32::from(twice));
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    #[test]
    fn func_800600A0(c in race(any_track(), 0..13), nobody in prop::bool::weighted(0.2), left in prop::option::weighted(0.3, 0u32..0x1_8000)) {
        let (mut s, race) = put_race(&c);
        if nobody {
            // Though there may be a player's seat.
            wr(&mut s, PLAYERS, 0);
        }
        if let Some(left) = left {
            nearly_full(&mut s, &c, left);
        }
        ready(&mut s, c.seed, &[race, SEATS_AT]);
        let after = run("func_800600A0", misc::func_800600A0, &s)?;
        pods_check(&c, &s, &after, race)?;
    }

    /// Everybody whole, with a time limit: the memory is too small for twelve.
    #[test]
    fn func_800600A0_whole(c in race(any_track(), 1..13), left in prop::option::of(0x2_0000u32..0x10_0000), alone in prop::option::weighted(0.3, 0usize..12)) {
        let c = Race { flags: 0x20, ..c };
        let (mut s, race) = put_race(&c);
        if let Some(left) = left {
            nearly_full(&mut s, &c, left);
        }
        // A pilot without a second model (the game's all have one).
        if let Some(r) = alone.and_then(|k| c.racers.get(k)) {
            wr(&mut s, PILOTS + 0x34 * r.pilot + 8, u32::MAX);
        }
        ready(&mut s, c.seed, &[race, SEATS_AT]);
        let after = run("func_800600A0", misc::func_800600A0, &s)?;
        pods_check(&c, &s, &after, race)?;
    }
}

// ---- func_80060880: a race is loaded ----

/// What the voices have said, the sounds that go on, the controllers' answers, the race's bits: words that a race's start and
/// end write, other than what they write.
fn unlike(s: &mut State, seed: u64, race: u32) {
    for (a, long) in [(misc::FLAG_WORDS, 0x30), (0x8009_AEF0, 4), (0x8009_ADE8, 4), (0x800D_74C0, 0x20), (0x8014_9C70, 0x20), (race + 0x130, 4), (0x800A_6950, 0x14)] {
        s.randomise_memory(seed ^ u64::from(a) << 8, a, long);
    }
    // (0x100: a free one.)
    let number = word(s, race + 4) & 0xFFFF_0000;
    for (a, v) in [(race + 4, number | seed as u32 & 0xFEFF), (0x8009_B8C8, 0.75f32.to_bits()), (0x8009_A324, 0x5A5A_5A5A), (0x8014_9CB0, 0x0104_0000)] {
        wr(s, a, v);
    }
}

/// The race's own record and the words that are set for it, random.
fn put_loaded(c: &Race) -> (State, u32) {
    let c = Race { racers: c.racers.iter().enumerate().map(|(k, r)| Racer { place: k as i32 % 10, ..r.clone() }).collect(), ..c.clone() };
    let (mut s, race) = judged(&c);
    unlike(&mut s, c.seed, race);
    for (a, long) in [(0x8011_B1BC, 0x74), (0x8011_C7E8, 0x18), (0x800A_52B8, 8), (0x800A_52D8, 4), (0x800A_6950, 0x14), (0x800A_5B5C, 4)] {
        s.randomise_memory(c.seed ^ u64::from(a), a, long);
    }
    (s, race)
}

fn loaded_check(c: &Race, after: &State, race: u32) -> Result<(), TestCaseError> {
    let locals: Vec<u32> = (0..).zip(&c.racers).filter(|x| &x.1.who == b"Locl").map(|x| seat(x.0)).collect();
    prop_assert_eq!(word(after, PLAYERS), locals.len() as u32);
    for k in 0..4 {
        prop_assert_eq!(word(after, FIRST + 4 * k), locals.get(k as usize).copied().unwrap_or(0));
    }
    prop_assert_eq!((0..12).map(|k| half(after, 0x8011_C7E8 + 2 * k)).collect::<Vec<_>>(), (0..12).collect::<Vec<i16>>());
    let (planet, course) = (word(after, race + 0x1AC), word(after, race + 0x1C0));
    prop_assert_eq!(word(after, 0x800A_5B5C), match (planet, course) { (3, 2) => 1, (1, 0) => 2, _ => 0 });
    let split = locals.len() > 1;
    prop_assert_eq!([word(after, 0x800A_6950), word(after, 0x800A_52B8)], [u32::from(split), u32::from(split && planet == 6)]);
    // What took the memory: all but the last words' sum.
    let all = word(after, 0x8011_B1D0) - word(after, 0x8011_B1CC);
    let parts: u32 = (0..12).map(|k| word(after, TOOK + 4 * k)).chain([0x8011_B1E0, 0x8011_B1E4, 0x8011_B1E8].map(|a| word(after, a))).fold(0, u32::wrapping_add);
    prop_assert_eq!(word(after, 0x8011_B220), all.wrapping_sub(parts));
    prop_assert_eq!(word(after, 0x8011_B228), 0x40_0000u32.wrapping_sub(all).wrapping_sub(word(after, 0x8011_B224)));
    Ok(())
}

fn loads(c: &Race, drawn: bool) -> Result<(), TestCaseError> {
    let (mut s, race) = put_loaded(c);
    wr(&mut s, 0x800A_26B8, if drawn { c.seed as u32 | 1 } else { 0 });
    ready(&mut s, c.seed, &[race, SEATS_AT]);
    let after = run("func_80060880", misc::func_80060880, &s)?;
    loaded_check(c, &after, race)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    #[test]
    fn func_80060880(c in race(any_track(), 0..13), drawn: bool) {
        loads(&c, drawn)?;
    }

    /// The tracks with something of their own.
    #[test]
    fn func_80060880_kinds(c in race(prop::sample::select(vec![2u32, 2, 1, 0, 12, 19, 20, 21, 11, 11]).boxed(), 1..5), drawn: bool) {
        loads(&c, drawn)?;
    }
}

// ---- func_80052E44: a race ends ----

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    /// Any word for everybody, the race again or not, some pods gone. The sound is on but paused (`[0x8009A2C0]`: its frames are
    /// only counted) whenever the race is loaded again: the pilots' voices are given up then, for which the C waits five frames of
    /// sound; with the sound off it would wait for ever.
    #[test]
    fn func_80052E44(c in race(any_track(), 0..7), what in prop_oneof![2 => Just(name(b"Fini")), 1 => Just(name(b"Abrt")), 1 => Just(name(b"RStr"))], again: bool, sound: bool, cut in prop_oneof![3 => Just(0u32), 1 => 1u32..12], gone in 0u32..8) {
        let (mut s, race) = put_loaded(&c);
        {
            let _d = doubles();
            on_c(&mut s, imports::func_80060880, &[race, SEATS_AT]);
        }
        unlike(&mut s, !c.seed, race);
        let many = word(&s, race + 0x1BC);
        for k in 0..many {
            let pod = word(&s, seat(k) + 0x84);
            wf(&mut s, pod + 0x2C4, k as f32 + 0.25);
            if gone >> k & 1 != 0 {
                wr(&mut s, seat(k) + 0x84, 0);
            }
        }
        let bits = (c.seed as u32 & !2) | u32::from(again) << 1;
        for (a, v) in [(0x800A_52B0, bits), (CUT, cut), (0x800D_697C, c.seed as u32), (0x8009_B80C, 5), (0x8009_A2B8, u32::from(sound || again && what == name(b"Fini"))), (0x8009_A2C0, 1)] {
            wr(&mut s, a, v);
        }
        // The next frame of sound is due long since (`0x800A26B0`, a double word), and the channels are empty as at the game's start.
        (wr(&mut s, 0x800A_26B0, 0), wr(&mut s, 0x800A_26B4, 1));
        for channel in (0..8).flat_map(|k| [0x800D_2038 + 0x20 * k, 0x800D_1F38 + 0x20 * k]) {
            (wr(&mut s, channel, u32::MAX), wr(&mut s, channel + 4, u32::MAX));
        }
        ready(&mut s, c.seed, &[race, what]);
        let after = run("func_80052E44", misc::func_80052E44, &s)?;
        for k in 0..many {
            let hurt = if gone >> k & 1 != 0 { word(&s, seat(k) + 0x80) } else { (k as f32 + 0.25).to_bits() };
            prop_assert_eq!(word(&after, seat(k) + 0x80), hurt);
        }
        let again = again && what == name(b"Fini");
        if again {
            prop_assert_eq!(word(&after, race + 8) & 0xF, 3);
            loaded_check(&c, &after, race)?;
        } else {
            prop_assert!((0..many).all(|k| word(&after, seat(k) + 0x84) == 0));
            prop_assert_eq!(word(&after, race + 4) & 0x1000, 0x1000);
            prop_assert_eq!(word(&after, 0x800D_697C) & 0x4000, 0);
        }
    }
}
