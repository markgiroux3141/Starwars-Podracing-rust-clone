//! A pod's parts put in their places (func_80077054) and a pod drawn (func_8007ACEC),
//! each frame, game::misc.
//! Recompiled C vs Rust with the callees as C: registers and whole RDRAM
//! (`compare`) on random states, a few facts asserted beside, and cases
//! worked out by hand.

// Tests are named after the functions (func_80077054), capitals included.
#![allow(non_snake_case)]

use difftest::rom::baserom;
use difftest::{compare, State};
use game::misc;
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
/// it: the callees read constants and tables from there.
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

fn wf(s: &mut State, a: u32, v: f32) {
    wr(s, a, v.to_bits());
}

fn rf(s: &State, a: u32) -> f32 {
    f32::from_bits(word(s, a))
}

/// A quiet stream of numbers from a seed, `-1.0..1.0`.
struct Stream(u64);

impl Stream {
    fn next(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(0x5851_F42D_4C95_7F2D).wrapping_add(0x1405_7B7E_F767_814F);
        ((self.0 >> 40) as u32 as i32 - 0x80_0000) as f32 / 8_388_608.0
    }

    fn put(&mut self, s: &mut State, a: u32, n: u32, by: f32) {
        for k in 0..n {
            let x = self.next() * by;
            wf(s, a + 4 * k, x);
        }
    }
}

/// A node at `n` (0x400 bytes): type 0x3064 with a child, which has a
/// material (`kind` above 0) with a texture and a colour (above 1); a
/// transform of plain numbers.
fn node(s: &mut State, n: u32, kind: u8, x: &mut Stream) {
    let (child, mat, texture, colour) = (n + 0x100, n + 0x140, n + 0x180, n + 0x200);
    x.put(s, n + 0x1C, 12, 20.0);
    for (a, v) in [
        (n, 0x3064),
        (n + 0x14, 1),
        (n + 0x18, n + 0x80),
        (n + 0x80, child),
        (child, if kind > 0 { mat } else { 0 }),
        (mat + 8, if kind > 1 { texture } else { 0 }),
        (mat + 0xC, if kind > 1 { colour } else { 0 }),
    ] {
        wr(s, a, v);
    }
}

// ---- func_80077054 ----

const POD: u32 = 0x8034_0000;
const NODES: u32 = 0x8030_8000;
const RECORD: u32 = 0x8030_9000;
const KIND: u32 = 0x8030_9100;
const TIME: u32 = 0x8012_0BF0;
const PARTS: u32 = 0x8031_0000;
/// The pod's nodes and those from far away.
const OWN: u32 = 0x8032_0000;
const LISTED: u32 = 0x800A_6954;

#[derive(Clone, Debug)]
struct Pod {
    seed: u64,
    /// The five parts, the pod's node, its other node; no model at all.
    there: Option<[bool; 7]>,
    far: [bool; 2],
    kind: u32,
    dt: f64,
    speed: f32,
    swing: f32,
    flags: [u32; 2],
    /// The test's switch, its three buttons.
    tests: [bool; 4],
    /// The list for the players, the place of the pod's among them.
    list: Option<u32>,
    others: bool,
    kept: u32,
    age: u32,
    height: f32,
    lean: [f32; 4],
    /// The cockpit's way and speed from before.
    way: [f32; 6],
}

fn pod() -> BoxedStrategy<Pod> {
    let there = prop::option::weighted(0.8, (prop::array::uniform5(prop::bool::weighted(0.8)), prop::array::uniform2(prop::bool::weighted(0.9))).prop_map(|(a, b)| [a[0], a[1], a[2], a[3], a[4], b[0], b[1]]));
    let flags = prop_oneof![2 => any::<u32>().prop_map(|x| x & !0x8_4000), 2 => any::<u32>().prop_map(|x| x & !0x608_4000), 1 => any::<u32>()];
    let small = || prop_oneof![1 => Just(0.0f32), 5 => -4.0f32..4.0];
    (
        (any::<u64>(), there, prop::array::uniform2(prop::bool::weighted(0.8)), prop_oneof![5 => 0u32..23, 1 => Just(0xEu32)]),
        (prop_oneof![1 => Just(0.0f64), 5 => 0.0f64..0.2], prop_oneof![3 => 0.0f32..500.0, 1 => 0.0f32..4000.0, 1 => -300.0f32..0.0], 0.0f32..1.2, (flags, any::<u32>())),
        (prop::array::uniform4(any::<bool>()), prop::option::of(0u32..5), any::<bool>(), 0u32..18, prop_oneof![3 => 0u32..0x50, 1 => 0x4Au32..0x4E, 1 => 0x63u32..0x68, 1 => any::<u32>()]),
        (-40.0f32..40.0, prop::array::uniform4(-1.0f32..1.0), prop::array::uniform6(small())),
    )
        .prop_map(|((seed, there, far, kind), (dt, speed, swing, (a, b)), (tests, list, others, kept, age), (height, lean, way))| Pod {
            seed,
            there,
            far,
            kind,
            dt,
            speed,
            swing,
            flags: [a, b],
            tests,
            list,
            others,
            kept,
            age,
            height,
            lean,
            way,
        })
        .boxed()
}

fn put_pod(c: &Pod) -> State {
    let mut s = state(c.seed);
    s.randomise_memory(c.seed ^ 0x7054, POD, 0x2000);
    let mut x = Stream(c.seed ^ 0x7055);
    // The frames' floats: func_80074CDC reads two before they are written.
    x.put(&mut s, SP_AT - 0x400, 0x100, 5.0);
    for (off, n, by) in [
        (0x20, 16, 2.0),
        (0x194, 3, 20.0),
        (0x1D0, 6, 2.0),
        (0x350, 0x80, 2.0),
        (0x161C, 6, 3.0),
        (0x164C, 3, 3.0),
        (0x199C, 4, 90.0),
        (0x19BC, 18 * 16, 2.0),
    ] {
        x.put(&mut s, POD + off, n, by);
    }
    wr(&mut s, POD + 0x344, if c.there.is_some() { NODES } else { 0 });
    for (k, there) in c.there.into_iter().flatten().enumerate() {
        let n = PARTS + 0x400 * k as u32;
        node(&mut s, n, 0, &mut x);
        wr(&mut s, NODES + [4, 8, 0xC, 0x10, 0x14, 0, 0xEC][k], if there { n } else { 0 });
    }
    for (k, there) in c.far.into_iter().enumerate() {
        let n = OWN + 0x400 * k as u32;
        node(&mut s, n, 0, &mut x);
        wr(&mut s, POD + 0x348 + 4 * k as u32, if there { n } else { 0 });
    }
    wr(&mut s, POD + 0x1E70, RECORD);
    wr(&mut s, RECORD + 0x18, KIND);
    wr(&mut s, KIND, c.kind);
    for (a, v) in [
        (0x800A_5998, u32::from(c.tests[0])),
        (0x8009_B7D8, 0xFFFF_FEFF | u32::from(c.tests[1]) << 8),
        (0x8009_B7D0, u32::from(c.tests[2])),
        (0x800D_76F0, 0xFFFF_EFFF | u32::from(c.tests[3]) << 12),
        (0x800A_6950, u32::from(c.list.is_some())),
        (POD + 0x60, c.flags[0]),
        (POD + 0x64, c.flags[1]),
        (POD + 0x1E3C, c.kept),
        (POD + 0x1998, c.age),
    ] {
        wr(&mut s, a, v);
    }
    // (What was in the list.)
    s.randomise_memory(c.seed ^ 0x6954, LISTED, 0x20);
    // The players' records: the pod's own at `list`, others or none.
    for k in 0..4 {
        let own = c.list == Some(k);
        wr(&mut s, 0x8011_B1BC + 4 * k, if own { RECORD } else if c.others { RECORD + 0x1000 + k } else { 0 });
    }
    s.rdram.mem().write_f64(TIME, c.dt);
    let up = rf(&s, POD + 0x58);
    let speed = rf(&s, POD + 0x1A0 - 0xC);
    for (off, v) in [
        (0x1A0, c.speed),
        (0x19AC, c.swing),
        (0x12C8, up + c.height),
        (0x1E60, speed),
        (0x2FC, c.lean[0]),
        (0x204, 90.0 * c.lean[1]),
        (0x19B8, 15.0 * c.lean[2]),
        (0x338, 90.0 * c.lean[3]),
        (0x33C, 45.0 * c.lean[0]),
        (0x340, c.lean[1].abs()),
    ] {
        wf(&mut s, POD + off, v);
    }
    for (k, v) in c.way.into_iter().enumerate() {
        wf(&mut s, POD + 0x1E48 + 4 * k as u32, v);
    }
    s.ctx.gpr[A0] = sext(POD);
    s
}

fn pod_check(c: &Pod) -> Result<(State, State), TestCaseError> {
    let s = put_pod(c);
    let after = run("func_80077054", misc::func_80077054, &s)?;
    let flags = c.flags[0] | u32::from(c.tests[0]) << 19;
    prop_assert_eq!(word(&after, POD + 0x60), flags);
    let hidden = flags & 0x8_4000 != 0 || c.tests[1..] == [true; 3];
    let drawn = |n: u32| word(&after, n + 4) & 3;
    // The players' number of the pod.
    let number = c.list.filter(|&k| k < 4 && (c.others || k == 0));
    let listed = flags & 0x8_4000 == 0x8_0000;
    let Some(there) = c.there else {
        let shown = !hidden || flags & 0x5800 == 0;
        for k in 0..2 {
            let n = OWN + 0x400 * k;
            if c.far[k as usize] {
                prop_assert_eq!(drawn(n), if shown { 3 } else { 0 });
            } else {
                prop_assert_eq!(word(&after, n + 4), word(&s, n + 4));
            }
            if let Some(i) = number {
                prop_assert_eq!(word(&after, LISTED + 8 * k + 4 * i), if listed && c.far[k as usize] { n } else { 0 });
            }
        }
        let size = rf(&s, 0x800A_DA68);
        prop_assert_eq!(rf(&after, POD + 0x15D0), size * rf(&s, POD + 0x20));
        prop_assert_eq!(rf(&after, POD + 0x1600), rf(&s, POD + 0x50));
        return Ok((s, after));
    };
    let n = PARTS + 0x400 * 5;
    if there[5] {
        prop_assert_eq!(drawn(n), if hidden { 0 } else { 3 });
        prop_assert_eq!(word(&after, n + 0x1C - 0x1C), word(&s, n));
    }
    if there[6] {
        prop_assert_eq!(drawn(n + 0x400), 3);
    }
    if let Some(i) = number {
        prop_assert_eq!(word(&after, LISTED + 4 * i), if listed && there[5] { n } else { 0 });
    }
    let twice = (c.age as i32) < 0x4C && c.kind != 14;
    let last = (c.kept + 1 + u32::from(twice)) % 18;
    prop_assert_eq!(word(&after, POD + 0x1E3C), last);
    for k in 0..16 {
        prop_assert_eq!(word(&after, POD + 0x19BC + 0x40 * last + 4 * k), word(&s, POD + 0x20 + 4 * k));
    }
    if c.kind != 14 {
        let along = (0..3).map(|k| f64::from(rf(&s, POD + 0x30 + 4 * k)) * f64::from(rf(&s, POD + 0x194 + 4 * k))).sum::<f64>();
        prop_assert!((f64::from(rf(&after, POD + 0x1E60)) - along).abs() < 1.0e-3);
        prop_assert!(rf(&after, POD + 0x19B4).abs() <= 6.0);
    }
    Ok((s, after))
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(3072))]

    /// Any pod near or far, seen or not, with any of its parts.
    #[test]
    fn func_80077054(c in pod()) {
        pod_check(&c)?;
    }
}

// ---- func_8007ACEC: a pod drawn, each frame ----

/// Every node of the pod's model.
const ALL: u32 = 0x8035_0000;
const SIGN: u32 = 0x8032_0800;
const GEOMETRY: u32 = 0x8032_1000;

#[derive(Clone, Debug)]
struct Drawn {
    pod: Pod,
    /// Bit 11: far away.
    far: bool,
    /// The bits 13 and 14, the light (-1: none) and its time.
    burns: [bool; 2],
    light: i32,
    time: f32,
    sign: bool,
    /// The parts of the model that aren't there, by a bit of each.
    holes: u64,
}

fn drawn() -> BoxedStrategy<Drawn> {
    let time = prop_oneof![4 => 0.0f32..20.0, 1 => -20.0f32..0.0, 1 => (0i32..40).prop_map(|k| k as f32 / 8.0), 1 => (-40i32..0).prop_map(|k| k as f32 / 8.0)];
    let holes = prop_oneof![1 => Just(0u64), 2 => (any::<u64>(), any::<u64>()).prop_map(|(a, b)| a & b)];
    ((pod(), prop::bool::weighted(0.3), prop::array::uniform2(prop::bool::weighted(0.4))), (prop_oneof![1 => Just(-1i32), 4 => 0i32..4], time, any::<bool>(), holes))
        .prop_map(|((pod, far, burns), (light, time, sign, holes))| Drawn { pod, far, burns, light, time, sign, holes })
        .boxed()
}

fn put_drawn(c: &Drawn) -> State {
    let mut s = put_pod(&c.pod);
    // Plain numbers for all of the pod's floats [`put_pod`] doesn't set.
    let mut raw = state(c.pod.seed);
    raw.randomise_memory(c.pod.seed ^ 0x7054, POD, 0x2000);
    let mut x = Stream(c.pod.seed ^ 0xACEC);
    for a in (POD..POD + 0x2000).step_by(4) {
        if word(&s, a) == word(&raw, a) {
            wf(&mut s, a, x.next());
        }
    }
    x.put(&mut s, SP_AT - 0x800, 0x200, 5.0);
    let flags = c.pod.flags[0] & !0x3000_6920 | u32::from(c.far) << 11 | u32::from(c.burns[0]) << 13 | u32::from(c.burns[1]) << 14;
    for k in 0..6 {
        let v = word(&s, POD + 0x2A0 + 4 * k) & !8;
        wr(&mut s, POD + 0x2A0 + 4 * k, v);
    }
    for (off, v) in [
        (0x60, flags),
        (0x64, c.pod.flags[1] & !0x0400_0000),
        (0x300, c.light as u32),
        // No smoke, no flame, no marker of a model, no ground.
        (0x314, 0),
        (0x318, 0),
        (0x31C, 0),
        (0x324, u32::MAX),
        (0x140, 0),
        (0x1994, if c.sign { SIGN } else { 0 }),
    ] {
        wr(&mut s, POD + off, v);
    }
    wf(&mut s, POD + 0x30C, c.time);
    node(&mut s, SIGN, 0, &mut x);
    for (a, v) in [(0x8011_C7A0, 0), (0x800A_2170, GEOMETRY), (GEOMETRY, 0), (RECORD + 0x10, 0)] {
        wr(&mut s, a, v);
    }
    // The model's other nodes; the first two cables' are always there.
    for k in 0..0x4C {
        let (off, n) = (4 * k, ALL + 0x400 * k);
        if [0, 4, 8, 0xC, 0x10, 0x14, 0xEC].contains(&off) {
            continue;
        }
        node(&mut s, n, 2, &mut x);
        for (at, g) in [(0x130, 0x100), (0x134, 0x500)] {
            wr(&mut s, n + at, GEOMETRY + g);
        }
        let there = off != 0xF0 && (c.holes >> (k % 64) & 1 == 0 || off == 0x28 || off == 0x2C);
        wr(&mut s, NODES + off, if there { n } else { 0 });
    }
    // What a sound's start reads: a listener at the origin.
    s.randomise_memory(c.pod.seed ^ 0xE036, GEOMETRY + 0x1000, 0x100);
    wr(&mut s, 0x8009_B790, GEOMETRY + 0x1000);
    for i in 0..16 {
        wf(&mut s, GEOMETRY + 0x1014 + 4 * i, if i % 5 == 0 { 1.0 } else { 0.0 });
    }
    for k in 0..4 {
        wr(&mut s, 0x8012_0DF0 + 0x170 * k, 0);
        wr(&mut s, 0x8012_0DF0 + 0x170 * k + 4, 0);
    }
    wr(&mut s, 0x800D_697C, 8);
    wr(&mut s, 0x8011_3688, 1);
    wr(&mut s, 0x8012_0C30, (c.pod.seed >> 32) as u32);
    s.rdram.mem().write_u8(0x800A_6770, 1);
    s
}

fn drawn_check(c: &Drawn) -> Result<(State, State), TestCaseError> {
    let s = put_drawn(c);
    let after = run("func_8007ACEC", misc::func_8007ACEC, &s)?;
    // A node's matrix is the pod's at `off`: three of each row's four.
    let given = |n: u32, off: u32| (0..4).all(|r| (0..3).all(|k| word(&after, n + 0x1C + 0xC * r + 4 * k) == word(&after, POD + off + 0x10 * r + 4 * k)));
    if c.pod.there.is_some() {
        for (at, off) in [(4, 0x390), (8, 0x3D0), (0xC, 0x410), (0x10, 0x450), (0x14, 0x490), (0xF8, 0x12D0), (0xFC, 0x1310), (0x100, 0x1350)] {
            let n = word(&s, NODES + at);
            prop_assert!(n == 0 || given(n, off), "{:#X}", at);
        }
    } else {
        let [near, far] = [0x348, 0x34C].map(|off| word(&s, POD + off));
        prop_assert!(near == 0 || given(near, 0x15D0));
        if far != 0 {
            prop_assert_eq!(word(&after, far + 0x1C), u32::from(c.pod.age as i32 > 100));
        }
    }
    if !c.far && c.pod.kind == 14 && c.pod.there.is_none() {
        for off in (0..0x40).step_by(4) {
            prop_assert_eq!(word(&after, POD + 0x390 + off), word(&s, POD + 0x490 + off));
            prop_assert_eq!(word(&after, POD + 0x3D0 + off), word(&s, POD + 0x490 + off));
        }
    }
    Ok((s, after))
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1536))]

    /// Any pod near or far, whole or in parts, burning or not.
    #[test]
    fn func_8007ACEC(c in drawn()) {
        drawn_check(&c)?;
    }
}
