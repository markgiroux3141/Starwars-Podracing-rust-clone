//! The cameras' places each frame (func_8000BC10), game::misc. Recompiled C vs
//! Rust with the callees as C: registers and whole RDRAM are compared, with
//! facts about the entries' matrices and the camera records.

// Tests are named after the functions (func_8000BC10), capitals included.
#![allow(non_snake_case)]

use std::cell::RefCell;

use difftest::rom::baserom;
use difftest::{compare, State};
use game::imports;
use game::misc;
use game::misc::{ENTRIES, RECORDS_170, SELECTED};
use game::recomp::{reg::*, RecompFn};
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

const SP_AT: u32 = 0x803F_0000;

fn state(seed: u64) -> State {
    let mut s = State::new();
    s.randomise_registers(seed);
    s.ctx.gpr[SP] = sext(SP_AT);
    if seed & 1 != 0 {
        // A non-canonical `ra`: the frame's `sw`/`lw` gives back the
        // sign-extended low word.
        s.ctx.gpr[RA] ^= 0x5A5A_0000_0000_0000;
    }
    load_data(&mut s);
    s
}

/// The game's data segment (`0x80098000..0x800AE8B0`) as the ROM image has
/// it.
fn load_data(s: &mut State) {
    let rom = baserom();
    let mut m = s.rdram.mem();
    for va in (0x8009_8000u32..0x800A_E8B0).step_by(4) {
        let o = (va - 0x8000_0400 + 0x1000) as usize;
        m.write_u32(va, u32::from_be_bytes(rom[o..o + 4].try_into().unwrap()));
    }
}

fn wr(s: &mut State, a: u32, v: u32) {
    s.rdram.mem().write_u32(a, v);
}

fn wh(s: &mut State, a: u32, v: u16) {
    s.rdram.mem().write_u16(a, v);
}

fn wf(s: &mut State, a: u32, v: f32) {
    wr(s, a, v.to_bits());
}

fn wd(s: &mut State, a: u32, v: f64) {
    wr(s, a, (v.to_bits() >> 32) as u32);
    wr(s, a + 4, v.to_bits() as u32);
}

fn rf(s: &State, a: u32) -> f32 {
    f32::from_bits(word(s, a))
}

fn row(s: &State, a: u32) -> [f32; 3] {
    [rf(s, a), rf(s, a + 4), rf(s, a + 8)]
}

fn put(s: &mut State, a: u32, v: &[f32]) {
    for (k, &x) in v.iter().enumerate() {
        wf(s, a + 4 * k as u32, x);
    }
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

// ---- the entries, their places and targets ----

/// The entry -4; the camera's travel may be at any from there to 40.
const BEFORE: u32 = 0x8034_0000;
const LIST: u32 = BEFORE + 4 * 0x7C;
/// What the entries' `[e + 8]` point to: the entry's own 0x100 bytes.
const PLACES: u32 = 0x8035_0000;
/// The shared targets, 0x100 bytes each: 0..4 a matrix, 4..8 a node.
const TARGETS: u32 = 0x8036_0000;
const SHOWN: u32 = 0x8036_2000;
const WORK: u32 = 0x8036_3000;
const TRAVEL: u32 = 0x800D_4B20;
const PLACED: u32 = 0x8009_B79C;
const FRAME: u32 = 0x8012_0BF0;

fn entry(i: i32) -> u32 {
    LIST.wrapping_add((i * 0x7C) as u32)
}

fn camera(k: u32) -> u32 {
    RECORDS_170 + 0x170 * k
}

fn target(k: u8) -> u32 {
    TARGETS + 0x100 * u32::from(k)
}

type Pose = [f32; 6];

thread_local! {
    /// A memory with the data segment only, for [`matrix`]: a copy of the
    /// state (8 MB) for each matrix would take most of the run.
    static SCRATCH: RefCell<State> = RefCell::new(state(0));
}

/// The matrix of a place and three angles (by the game's own function, which
/// reads nothing but them and the data segment).
fn matrix(v: Pose) -> [f32; 16] {
    SCRATCH.with_borrow_mut(|w| {
        put(w, WORK, &v);
        (w.ctx.gpr[A0], w.ctx.gpr[A1], w.ctx.gpr[SP]) = (sext(WORK + 0x40), sext(WORK), sext(SP_AT - 0x400));
        w.run(imports::func_800174B8);
        core::array::from_fn(|k| rf(w, WORK + 0x40 + 4 * k as u32))
    })
}

/// A node with the matrix `v` as its transform.
fn put_node(s: &mut State, a: u32, ty: u32, v: Pose) {
    let mat = matrix(v);
    wr(s, a, ty);
    for i in 0..4 {
        put(s, a + 0x1C + 12 * i, &mat[4 * i as usize..][..3]);
    }
}

#[derive(Clone, Debug)]
struct Entry {
    flags: u32,
    kind: i16,
    way: i16,
    /// The node's type is the other one (the ways above 3).
    other: bool,
    place: Pose,
    /// The matrix before.
    was: Pose,
    moved: [f32; 3],
    turn: [f32; 3],
    look: i16,
    target: u8,
    off: [f32; 3],
}

#[derive(Clone, Debug)]
struct Cameras {
    entries: Vec<Entry>,
    /// The camera records: flags, entry, pose.
    records: [(u32, i32, Pose); 4],
    targets: [Pose; 8],
    placed: u32,
    selected: i32,
    /// The travel: its two entries, the time, its length, its target.
    ends: [i32; 2],
    time: f32,
    long: f32,
    aim: Option<u16>,
    dt: f64,
}

fn pose() -> BoxedStrategy<Pose> {
    (prop::array::uniform3(-200.0f32..200.0), prop::array::uniform3(prop_oneof![5 => -179.0f32..179.0, 1 => Just(0.0f32)])).prop_map(|(p, a)| [p[0], p[1], p[2], a[0], a[1] * 0.49, a[2]]).boxed()
}

fn some(limit: f32) -> BoxedStrategy<[f32; 3]> {
    let one = move || prop_oneof![1 => Just(0.0f32), 1 => Just(-0.0f32), 2 => -limit..limit];
    prop_oneof![2 => Just([0.0; 3]), 3 => prop::array::uniform3(one())].boxed()
}

fn entry_of() -> BoxedStrategy<Entry> {
    (
        (prop_oneof![1 => 0u32..4, 1 => any::<u32>()], prop_oneof![1 => Just(0i16), 6 => 1i16..=5, 1 => any::<i16>()], prop_oneof![6 => 0i16..4, 1 => any::<i16>()], any::<bool>()),
        (pose(), pose(), some(30.0), some(180.0)),
        (prop_oneof![6 => 0i16..4, 1 => any::<i16>()], 0u8..8, some(20.0)),
    )
        .prop_map(|((flags, kind, way, other), (place, was, moved, turn), (look, target, off))| Entry { flags, kind, way, other, place, was, moved, turn, look, target, off })
        .boxed()
}

fn cameras() -> BoxedStrategy<Cameras> {
    let at = || prop_oneof![1 => Just(-1i32), 5 => 0i32..32, 1 => prop_oneof![Just(31i32), Just(32), Just(40), Just(-2), Just(-4)]];
    let record = move || (any::<u32>(), at(), pose());
    (
        prop::collection::vec(entry_of(), 45),
        prop::array::uniform4(record()),
        prop::array::uniform8(pose()),
        (prop_oneof![Just(0u32), any::<u32>()], -1i32..32, prop::array::uniform2(0i32..32)),
        (0.0f32..4.0, 0.5f32..4.0, prop::option::weighted(0.6, 0u16..4), 0.0f64..0.5),
    )
        .prop_map(|(entries, records, targets, (placed, selected, ends), (time, long, aim, dt))| Cameras { entries, records, targets, placed, selected, ends, time, long, aim, dt })
        .boxed()
}

fn put_cameras(seed: u64, c: &Cameras) -> State {
    let mut s = state(seed);
    s.randomise_memory(seed ^ 0xBC10, SP_AT - 0x300, 0x300);
    s.randomise_memory(seed ^ 0xBC11, RECORDS_170, 4 * 0x170);
    s.randomise_memory(seed ^ 0xBC12, TRAVEL, 0x88);
    s.randomise_memory(seed ^ 0xBC13, 0x800D_6960, 0x18);
    wr(&mut s, ENTRIES, LIST);
    for (k, e) in c.entries.iter().enumerate() {
        let k = k as i32 - 4;
        let (a, p) = (entry(k), PLACES + 0x100 * (k + 4) as u32);
        wr(&mut s, a, e.flags);
        wh(&mut s, a + 4, e.kind as u16);
        wh(&mut s, a + 6, e.way as u16);
        wr(&mut s, a + 8, p);
        wh(&mut s, a + 0xC, e.look as u16);
        wr(&mut s, a + 0x10, if e.look == 0 { target(e.target % 4) } else { target(e.target) });
        // A node is no matrix: its type word would be a tiny number.
        let mat = matrix(e.was);
        put(&mut s, a + 0x14, &mat);
        put(&mut s, a + 0x54, &e.moved);
        put(&mut s, a + 0x60, &e.turn);
        put(&mut s, a + 0x6C, &e.off);
        wr(&mut s, a + 0x78, if e.other { SHOWN + 0x40 * (k as u32 & 7) } else { 0 });
        match e.way {
            0 => {
                let mat = matrix(e.place);
                put(&mut s, p, &mat);
            }
            1 => put(&mut s, p, &e.place),
            _ => put_node(&mut s, p, if e.other { 0x3064 } else { 0xD065 }, e.place),
        }
    }
    for (k, &v) in c.targets.iter().enumerate() {
        if k < 4 {
            let mat = matrix(v);
            put(&mut s, target(k as u8), &mat);
        } else {
            put_node(&mut s, target(k as u8), if k & 1 == 0 { 0xD065 } else { 0x3064 }, v);
        }
        wr(&mut s, SHOWN + 0x40 * k as u32, 0x3064);
        wr(&mut s, SHOWN + 0x40 * k as u32 + 4, seed as u32);
    }
    for (k, &(flags, i, v)) in c.records.iter().enumerate() {
        let r = camera(k as u32);
        wr(&mut s, r, flags);
        wr(&mut s, r + 4, i as u32);
        let mat = matrix(v);
        put(&mut s, r + 0x30, &mat);
        put(&mut s, r + 0xB0, &mat);
    }
    wr(&mut s, PLACED, c.placed);
    wr(&mut s, SELECTED, c.selected as u32);
    wh(&mut s, TRAVEL + 4, c.ends[0] as u16);
    wh(&mut s, TRAVEL + 6, c.ends[1] as u16);
    let mat = matrix(c.targets[0]);
    put(&mut s, TRAVEL + 0x28, &mat);
    put(&mut s, TRAVEL + 8, &c.targets[1]);
    put(&mut s, TRAVEL + 0x20, &[c.time, c.long]);
    wh(&mut s, TRAVEL + 0x80, c.aim.unwrap_or(7));
    wr(&mut s, TRAVEL + 0x84, c.aim.map_or(0, |way| target(if way == 0 { 0 } else { 4 })));
    wd(&mut s, FRAME, c.dt);
    s
}

/// The entry `i` is brought up to date.
fn kept_up(c: &Cameras, i: i32) -> bool {
    let e = &c.entries[(i + 4) as usize];
    let watched = c.records.iter().any(|&(flags, k, _)| flags & 1 != 0 && k == i);
    e.kind != 0 && (e.flags & 1 != 0 || watched)
}

fn camera_check(s: &State, c: &Cameras) -> Result<State, TestCaseError> {
    let after = run("func_8000BC10", misc::func_8000BC10, s)?;
    let travels = c.records.iter().any(|&(flags, k, _)| flags & 1 != 0 && k == -1);
    for i in -4..41 {
        let (a, e) = (entry(i), &c.entries[(i + 4) as usize]);
        let watched = c.records.iter().any(|&(flags, k, _)| flags & 1 != 0 && k == i);
        let listed = (0..32).contains(&i);
        let flags = if listed { e.flags & !2 | u32::from(watched) << 1 } else { e.flags };
        // At the travel's end its places and the one selected have their own
        // flag changed (bit 0).
        let mask = if travels && (c.ends.contains(&i) || i == c.selected) { !1 } else { !0 };
        prop_assert_eq!(word(&after, a) & mask, flags & mask, "flags of {}", i);
        if !listed || !kept_up(c, i) {
            for off in (0x14..0x54).step_by(4) {
                prop_assert_eq!(word(&after, a + off), word(s, a + off), "matrix of {}", i);
            }
        } else if e.moved.iter().chain(&e.turn).all(|&x| x == 0.0) && !(2..=4).contains(&e.kind) && (0..=1).contains(&e.way) {
            let mat = matrix(e.place);
            for k in 0..16 {
                prop_assert_eq!(rf(&after, a + 0x14 + 4 * k), mat[k as usize], "place of {}", i);
            }
        }
        if listed && kept_up(c, i) && e.kind == 3 && e.way == 0 {
            for k in 0..16 {
                prop_assert_eq!(word(&after, PLACES + 0x100 * (i + 4) as u32 + 4 * k), word(&after, a + 0x14 + 4 * k), "given back by {}", i);
            }
        }
    }
    let mut placed = false;
    for (k, &(flags, i, _)) in c.records.iter().enumerate() {
        if flags & 1 != 0 && i != -1 {
            placed = true;
            for n in 0..16 {
                prop_assert_eq!(word(&after, camera(k as u32) + 0xB0 + 4 * n), word(&after, entry(i) + 0x14 + 4 * n));
            }
        }
    }
    // (The travel's end clears it; a record after it sets it again.)
    let over = travels && (word(&after, PLACED) == 0 || placed && word(&after, PLACED) == 1);
    if !over {
        prop_assert_eq!(word(&after, PLACED), if placed && c.placed == 0 { 1 } else { c.placed });
    }
    for k in 0..3 {
        prop_assert_eq!(word(&after, 0x800D_6960 + 4 * k), word(&after, camera(3) + 0xE0 + 4 * k));
    }
    Ok(after)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(768))]

    /// Any entries, records and targets.
    #[test]
    fn func_8000BC10(seed: u64, c in cameras()) {
        camera_check(&put_cameras(seed, &c), &c)?;
    }
}

/// One camera at an entry that looks at a place, a matrix, a node and further
/// along a matrix' way.
#[test]
fn func_8000BC10_looks() {
    let still = Entry { flags: 0, kind: 0, way: 0, other: false, place: [0.0; 6], was: [0.0; 6], moved: [0.0; 3], turn: [0.0; 3], look: 0, target: 0, off: [0.0; 3] };
    let mut targets = [[10.0, 20.0, 30.0, 0.0, 0.0, 0.0]; 8];
    targets[5] = [-40.0, 5.0, 2.0, 0.0, 0.0, 0.0];
    for (kind, look, target, off, at) in [
        (2, 1, 0, [0.0; 3], None),
        (3, 0, 1, [0.0, 0.0, 4.0], Some([10.0, 20.0, 34.0])),
        (3, 3, 5, [1.0, 0.0, 0.0], Some([-39.0, 5.0, 2.0])),
        // The second row is (0, 1, 0): one further along it.
        (4, 0, 2, [0.0; 3], Some([10.0, 21.0, 30.0])),
        (4, 2, 5, [0.0; 3], Some([-40.0, 6.0, 2.0])),
    ] {
        for way in [0, 1, 2] {
            let mut entries = vec![still.clone(); 45];
            entries[4 + 7] = Entry { kind, way, look, target, off, place: [1.0, 2.0, 3.0, 50.0, 10.0, 0.0], moved: [0.0, 2.0, 0.0], ..still.clone() };
            let c = Cameras {
                entries,
                records: [(1, 7, [0.0; 6]), (0, 7, [0.0; 6]), (0, -1, [0.0; 6]), (0, 3, [5.0; 6])],
                targets,
                placed: 0,
                selected: -1,
                ends: [0, 1],
                time: 0.0,
                long: 1.0,
                aim: None,
                dt: 0.0,
            };
            let mut s = put_cameras(3, &c);
            let at = at.unwrap_or([60.0, 1.0, -9.0]);
            if look == 1 {
                put(&mut s, TARGETS, &at);
            }
            let after = camera_check(&s, &c).unwrap();
            let mat = entry(7) + 0x14;
            let forward = matrix(c.entries[11].place);
            let from = row(&after, mat + 0x30);
            for k in 0..3 {
                assert!((from[k] - (c.entries[11].place[k] + 2.0 * forward[4 + k])).abs() < 1.0e-4, "{from:?}");
            }
            let d: [f32; 3] = core::array::from_fn(|k| at[k] - from[k]);
            assert!(dot(row(&after, mat + 0x10), d) > 0.9999 * dot(d, d).sqrt(), "kind {kind} way {way}: {d:?} {:?}", row(&after, mat + 0x10));
            if way == 1 {
                let kept = row(&after, PLACES + 0x100 * 11 + 0xC);
                assert_eq!(kept == [50.0, 10.0, 0.0], kind != 3, "{kept:?}");
            }
        }
    }
}
