//! A menu's scene with its lights, doors and moving parts (func_80064034),
//! a pod's engines and cockpit swinging (func_80074CDC), game::misc.
//! Recompiled C vs Rust with the callees as C: registers and whole RDRAM
//! (`compare`) on random states, a few facts asserted beside, and cases
//! worked out by hand.

// Tests are named after the functions (func_8005F948), capitals included.
#![allow(non_snake_case)]

use difftest::rom::baserom;
use difftest::{compare, State};
use game::imports;
use game::misc;
use game::pools::POOLS;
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

/// Runs a callee's C on `w` with `sp` at `SP_AT - frame` and `args` set.
fn call_c(w: &mut State, frame: u32, args: &[(usize, u64)], f: RecompFn) {
    for &(r, v) in args {
        w.ctx.gpr[r] = v;
    }
    w.ctx.gpr[SP] = sext(SP_AT - frame);
    w.run(f);
}

fn row(s: &State, a: u32) -> [f32; 3] {
    [rf(s, a), rf(s, a + 4), rf(s, a + 8)]
}

fn put3(s: &mut State, a: u32, v: [f32; 3]) {
    for (k, x) in v.into_iter().enumerate() {
        wf(s, a + 4 * k as u32, x);
    }
}

const RANDOM: u32 = 0x8012_0C30;
const SEEDED: u32 = 0x800A_6770;

fn put_random(s: &mut State, x: u32) {
    wr(s, RANDOM, x);
    s.rdram.mem().write_u8(SEEDED, 1);
}

/// The next `n` random numbers over 2^31.
fn randoms(s: &State, n: usize) -> Vec<f32> {
    let mut w = s.clone();
    (0..n)
        .map(|_| {
            call_c(&mut w, 0x200, &[], imports::func_80082BE0);
            w.ctx.gpr[V0] as u32 as i32 as f32 / 2_147_483_648.0
        })
        .collect()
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

// ---- func_80074CDC: a pod swinging ----

const POD: u32 = 0x8034_0000;
const NODES: u32 = 0x8030_8000;
const RECORD: u32 = 0x8030_9000;
const KIND: u32 = 0x8030_9100;
const TIME: u32 = 0x8012_0BF0;
const PARTS: u32 = 0x8031_0000;

#[derive(Clone, Debug)]
struct Swing {
    seed: u64,
    there: Option<[bool; 5]>,
    kind: u32,
    dt: f64,
    speed: f32,
    swing: f32,
    drift: [f32; 6],
    flags: [u32; 2],
    /// The cockpit's place from the pod's.
    off: [f32; 3],
    lean: [f32; 4],
}

fn swing() -> BoxedStrategy<Swing> {
    let small = || prop_oneof![1 => Just(0.0f32), 3 => -0.6f32..0.6, 2 => -3.0f32..3.0];
    (
        (any::<u64>(), prop::option::weighted(0.95, prop::array::uniform5(prop::bool::weighted(0.8))), prop_oneof![5 => 0u32..23, 1 => Just(0xEu32)]),
        (prop_oneof![1 => Just(0.0f64), 5 => 0.0f64..0.2], prop_oneof![3 => 0.0f32..500.0, 1 => Just(200.0f32)], prop_oneof![1 => 0.0f32..0.3, 3 => 0.0f32..1.2]),
        (prop::array::uniform6(small()), prop::array::uniform2(any::<u32>())),
        (prop::array::uniform3(-15.0f32..15.0), prop::array::uniform4(-1.0f32..1.0)),
    )
        .prop_map(|((seed, there, kind), (dt, speed, swing), (drift, flags), (off, lean))| Swing { seed, there, kind, dt, speed, swing, drift, flags, off, lean })
        .boxed()
}

fn put_swing(c: &Swing) -> State {
    let mut s = state(c.seed);
    s.randomise_memory(c.seed ^ 0x4CDC, POD, 0x2000);
    let mut x = Stream(c.seed ^ 0x4CDD);
    // The frame's floats: two are read before they are written.
    x.put(&mut s, SP_AT - 0x200, 0x80, 5.0);
    x.put(&mut s, POD + 0x350, 0x80, 2.0);
    x.put(&mut s, POD + 0x199C, 4, 90.0);
    wr(&mut s, POD + 0x344, if c.there.is_some() { NODES } else { 0 });
    wr(&mut s, NODES, 0);
    for (k, there) in c.there.into_iter().flatten().enumerate() {
        let n = PARTS + 0x400 * k as u32;
        node(&mut s, n, 0, &mut x);
        wr(&mut s, NODES + 4 + 4 * k as u32, if there { n } else { 0 });
    }
    wr(&mut s, POD + 0x1E70, RECORD);
    wr(&mut s, RECORD + 0x18, KIND);
    wr(&mut s, KIND, c.kind);
    s.rdram.mem().write_f64(TIME, c.dt);
    wf(&mut s, POD + 0x1A0, c.speed);
    wf(&mut s, POD + 0x19AC, c.swing);
    for (k, v) in c.drift.into_iter().enumerate() {
        wf(&mut s, POD + 0x1D0 + 4 * k as u32, v);
    }
    wr(&mut s, POD + 0x60, c.flags[0]);
    wr(&mut s, POD + 0x64, c.flags[1]);
    let at = [30.0, -40.0, 5.0];
    put3(&mut s, POD + 0x50, at);
    put3(&mut s, POD + 0x4C0, [0, 1, 2].map(|k| at[k] + c.off[k]));
    for (off, v) in [0x2FC, 0x204, 0x19B8, 0x338, 0x33C, 0x340].into_iter().zip([c.lean[0], 90.0 * c.lean[1], 15.0 * c.lean[2], 90.0 * c.lean[3], 45.0 * c.lean[0], c.lean[1].abs()]) {
        wf(&mut s, POD + off, v);
    }
    s.ctx.gpr[A0] = sext(POD);
    s
}

fn swing_check(c: &Swing) -> Result<(State, State), TestCaseError> {
    let s = put_swing(c);
    let after = run("func_80074CDC", misc::func_80074CDC, &s)?;
    let Some(there) = c.there else {
        for k in 0..0x800 {
            prop_assert_eq!(word(&after, POD + 4 * k), word(&s, POD + 4 * k));
        }
        return Ok((s, after));
    };
    let dt = c.dt as f32;
    for k in 0..4 {
        prop_assert_eq!(rf(&after, POD + 0x199C + 4 * k), rf(&s, POD + 0x199C + 4 * k) + dt);
    }
    let from = if c.flags[0] & 0x100_0000 != 0 { 1.0 } else { c.swing };
    let to = if 200.0 < c.speed { from - 0.5 * dt } else { from + 0.5 * dt };
    prop_assert_eq!(rf(&after, POD + 0x19AC), to.min(1.0).max(rf(&s, 0x800A_D998)));
    if there[4] && c.kind != 0xE {
        let (a, b) = (row(&after, POD + 0x4C0), row(&after, POD + 0x50));
        let far = (0..3).map(|k| (a[k] - b[k]).powi(2)).sum::<f32>().sqrt();
        let reach = (1.5 * rf(&s, 0x800A_5CA4 + 0x6C * c.kind)).abs();
        prop_assert!(far <= reach + 1.0e-3, "{} {}", far, reach);
    }
    Ok((s, after))
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2048))]

    /// A pod with any of its parts, at any speed.
    #[test]
    fn func_80074CDC(c in swing()) {
        swing_check(&c)?;
    }
}

/// The parts between the engines go by a third-way mean of the engines'
/// heights; a drift moves the first engine if it is against its first row, else
/// the second.
#[test]
fn func_80074CDC_heights() {
    let base = Swing { seed: 5, there: Some([true; 5]), kind: 0xE, dt: 0.0, speed: 0.0, swing: 1.0, drift: [0.0; 6], flags: [0; 2], off: [0.0; 3], lean: [0.0; 4] };
    let heights = |c: &Swing| {
        let mut s = put_swing(c);
        // All upright, at 0; a quarter turn on for the first engine.
        for k in 0..6 {
            for j in 0..16 {
                wf(&mut s, POD + 0x350 + 0x40 * k + 4 * j, if j % 5 == 0 { 1.0 } else { 0.0 });
            }
        }
        let turns = [rf(&s, 0x800A_D9A0), rf(&s, 0x800A_D9A8) * rf(&s, 0x800A_D9AC)];
        wf(&mut s, POD + 0x199C, 0.25 / turns[0]);
        wf(&mut s, POD + 0x19A0, 0.75 / turns[1]);
        wf(&mut s, POD + 0x19A4, 0.0);
        let after = run("func_80074CDC", misc::func_80074CDC, &s).unwrap();
        ([1, 2, 3, 4, 5].map(|k| rf(&after, POD + 0x388 + 0x40 * k)), rf(&s, 0x800A_D99C), rf(&s, 0x800A_D9A4))
    };
    let near = |a: f32, b: f32| (a - b).abs() < 1.0e-4;
    let ([a, b, c, d, e], _, second) = heights(&base);
    assert!(a > 0.0 && near(b, -second), "{a} {b} {second}");
    assert!(near(c, (2.0 * a + b) / 2.0) && near(d, (2.0 * b + a) / 2.0) && near(e, 0.0), "{c} {d} {e}");
    // 3 along x and 3 up: l = 18, `l / (l + 30)` of a unit drift.
    let by = 0.375 * 0.5f32.sqrt();
    let ([up, down, ..], first, _) = heights(&Swing { drift: [3.0, 0.0, 0.0, 0.0, 0.0, 3.0], ..base.clone() });
    assert!(near(up, first) && near(down, -second + by), "{up} {first} {down}");
    let ([up, down, ..], ..) = heights(&Swing { drift: [-1.0, 0.0, 3.0, -2.0, 0.0, 0.0], ..base });
    assert!(near(up, first + by) && near(down, -second), "{up} {down}");
}

/// On the edges: a drift whose square is just 0.5, one straight across the engines, a swing
/// at its least or free, a cockpit just as far as it may be.
#[test]
fn func_80074CDC_edges() {
    let base = Swing { seed: 9, there: Some([true; 5]), kind: 1, dt: 0.0, speed: 0.0, swing: 0.7, drift: [0.0; 6], flags: [0; 2], off: [0.0; 3], lean: [0.0; 4] };
    let least = rf(&put_swing(&base), 0x800A_D998);
    let across = [0.0, 3.0, 0.0, 0.0, 0.0, 0.0];
    for c in [
        Swing { drift: [0.5, 0.5, 0.0, 0.0, 0.0, 0.0], ..base.clone() },
        Swing { swing: least, ..base.clone() },
        // (Half as long again as the kind's 11.5.)
        Swing { off: [17.25, 0.0, 0.0], ..base.clone() },
        base.clone(),
    ] {
        swing_check(&c).unwrap();
    }
    let mut s = put_swing(&Swing { drift: across, ..base });
    for k in 0..6 {
        for j in 0..16 {
            wf(&mut s, POD + 0x350 + 0x40 * k + 4 * j, if j % 5 == 0 { 1.0 } else { 0.0 });
        }
    }
    run("func_80074CDC", misc::func_80074CDC, &s).unwrap();
}

/// A cockpit just as far from the pod as it may be: right at it, where it may not be anywhere else.
#[test]
fn func_80074CDC_held() {
    let base = Swing { seed: 9, there: Some([true; 5]), kind: 1, dt: 0.0, speed: 0.0, swing: 0.7, drift: [0.0; 6], flags: [0; 2], off: [0.0; 3], lean: [0.0; 4] };
    // Where the swing alone puts it (the kind 0xE isn't held).
    let at = row(&run("func_80074CDC", misc::func_80074CDC, &put_swing(&Swing { kind: 0xE, ..base.clone() })).unwrap(), POD + 0x4C0);
    let mut s = put_swing(&base);
    put3(&mut s, POD + 0x50, at);
    wf(&mut s, 0x800A_5CA4 + 0x6C, 0.0);
    let after = run("func_80074CDC", misc::func_80074CDC, &s).unwrap();
    assert_eq!(row(&after, POD + 0x4C0), at);
}

// ---- func_80064034: a menu's scene ----

const ELMO: u32 = 0x456C_6D6F;
const LIST: u32 = 0x8038_0000;
const DESC: u32 = 0x8038_0100;
const ELEMS: u32 = 0x8038_1000;
const SCENE: u32 = 0x8030_0000;
const SCENE_NODES: u32 = 0x8030_8000;
/// `p`, its two switches and the second door's share.
const SHARE: u32 = 0x8011_A240;
const PLACES: u32 = 0x8011_C800;
const FIRST: u32 = 0x800A_5B3C;
const ANGLE: u32 = 0x800A_5B40;
const DT: u32 = 0x8012_0BF8;
const PAIR: u32 = 0x8038_0200;

fn part(k: u32) -> u32 {
    SCENE + 0x400 * k
}

#[derive(Clone, Debug)]
struct Scene {
    seed: u64,
    /// `N[0..9]` there (0 always).
    there: [bool; 9],
    kinds: [u8; 9],
    second: bool,
    share: f32,
    switches: [u32; 2],
    open: f32,
    first: bool,
    angle: f32,
    dt: f32,
}

fn scene() -> BoxedStrategy<Scene> {
    let share = || prop_oneof![2 => Just(0.0f32), 2 => Just(1.0f32), 4 => 0.0f32..1.0, 1 => Just(0.5f32)];
    let on = || prop_oneof![1 => Just(0u32), 2 => Just(1u32), 1 => any::<u32>()];
    (
        (any::<u64>(), prop::array::uniform9(prop::bool::weighted(0.85)), prop::array::uniform9(0u8..3), any::<bool>()),
        (share(), [on(), on()], share(), any::<bool>()),
        (prop_oneof![4 => 0.0f32..360.0, 1 => 355.0f32..360.0], prop_oneof![1 => Just(0.0f32), 4 => 0.0f32..1.0]),
    )
        .prop_map(|((seed, there, kinds, second), (share, switches, open, first), (angle, dt))| Scene { seed, there, kinds, second, share, switches, open, first, angle, dt })
        .boxed()
}

fn put_scene(c: &Scene) -> State {
    let mut s = state(c.seed);
    let mut x = Stream(c.seed ^ 0x4034);
    s.randomise_memory(c.seed ^ 0x4035, SP_AT - 0x400, 0x400);
    s.randomise_memory(c.seed ^ 0x4036, SCENE, 0x3000);
    s.randomise_memory(c.seed ^ 0x4037, ELEMS, 0x2000);
    for k in 0..9 {
        node(&mut s, part(k), c.kinds[k as usize], &mut x);
        wr(&mut s, SCENE_NODES + 4 * k, if k == 0 || c.there[k as usize] { part(k) } else { 0 });
    }
    // The root: a plain group with the first door in it.
    wr(&mut s, part(0), 0x5064);
    wr(&mut s, part(0) + 0x80, if c.there[5] { part(5) } else { 0 });
    wr(&mut s, part(5), 0xD064);
    wr(&mut s, part(5) + 0xC, 0);
    for k in 9..11 {
        node(&mut s, part(k), 0, &mut x);
    }
    wr(&mut s, PAIR, part(9));
    wr(&mut s, PAIR + 4, if c.second { part(10) } else { 0 });
    wr(&mut s, POOLS, LIST);
    wr(&mut s, LIST, DESC);
    wr(&mut s, LIST + 4, 0);
    for (off, v) in [(0, ELMO), (8, 32), (0xC, 0x100), (0x10, ELEMS)] {
        wr(&mut s, DESC + off, v);
    }
    wr(&mut s, ELEMS + 0x430, SCENE_NODES);
    wr(&mut s, ELEMS + 0x1C30, PAIR);
    let size = 1.0 + x.next();
    wf(&mut s, ELEMS + 0x1C94, size);
    x.put(&mut s, 0x8011_8D90, 3, 100.0);
    x.put(&mut s, 0x8011_8E50, 3, 100.0);
    x.put(&mut s, PLACES, 16, 60.0);
    wf(&mut s, SHARE, c.share);
    wr(&mut s, SHARE + 4, c.switches[0]);
    wr(&mut s, SHARE + 8, c.switches[1]);
    wf(&mut s, SHARE + 0xC, c.open);
    if c.first {
        wr(&mut s, FIRST, u32::MAX);
    } else {
        wr(&mut s, FIRST, c.seed as u32 & 0xFF);
    }
    wf(&mut s, ANGLE, c.angle);
    wf(&mut s, DT, c.dt);
    put_random(&mut s, (c.seed >> 32) as u32);
    s.ctx.gpr[A0] = sext((c.seed >> 16) as u32 & 0xFFFF);
    s
}

fn scene_check(c: &Scene) -> Result<(State, State), TestCaseError> {
    let s = put_scene(c);
    let after = run("func_80064034", misc::func_80064034, &s)?;
    let shown = |k: u32| c.there[k as usize].then(|| word(&after, part(k) + 4) & 3 == 3);
    // Each flame's share: a switch off puts it out, the first's for both.
    let one = c.share > 0.0 && c.switches[0] != 0;
    let two = c.share > 0.0 && c.switches[1] != 0 && (one || !c.there[2]);
    let door = |on: bool, k: usize| c.there[k].then_some(on);
    prop_assert_eq!([shown(2), shown(8)], [c.there[2].then_some(one), c.there[8].then_some(two)]);
    if c.there[5] {
        prop_assert_eq!(shown(6), door(c.share > 0.0 && c.switches[1] != 0, 6));
    }
    if c.there[4] {
        prop_assert_eq!(shown(7), door(c.open > 0.0, 7));
        // The door's place, down by 117 while shut.
        let at = if c.first { row(&s, part(4) + 0x40) } else { row(&s, PLACES + 0x30) };
        prop_assert_eq!(row(&after, part(4) + 0x40), [at[0], at[1], at[2] - 117.0 * (1.0 - c.open)]);
    }
    let mut angle = c.angle + 9.0 * c.dt;
    if angle > 360.0 {
        angle -= 360.0;
    }
    prop_assert_eq!(rf(&after, ANGLE), if c.share == 0.0 { 0.0 } else { angle });
    if c.first {
        prop_assert_eq!(word(&after, FIRST), s.ctx.gpr[A0] as u32);
        for (j, k) in [2, 8, 5, 4].into_iter().enumerate() {
            prop_assert_eq!(row(&after, PLACES + 0x10 * j as u32), row(&s, part(k) + 0x40));
        }
    }
    Ok((s, after))
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1536))]

    /// The scene with any of its parts, but the four whose places are kept
    /// the first time are there then.
    #[test]
    fn func_80064034(mut c in scene()) {
        if c.first {
            for k in [2, 4, 5, 8] {
                c.there[k] = true;
            }
        }
        scene_check(&c)?;
    }
}

/// A flame thin at first, then wide; the lift at the first door, a quarter of
/// the way when it's quite open, and the random numbers taken.
#[test]
fn func_80064034_flames() {
    let base = Scene { seed: 3 << 40, there: [true; 9], kinds: [2; 9], second: false, share: 0.25, switches: [1; 2], open: 0.5, first: false, angle: 0.0, dt: 0.0 };
    let sizes = |share: f32| {
        let (s, after) = scene_check(&Scene { share, ..base.clone() }).unwrap();
        // Two flames and two lights flicker.
        assert_eq!(randoms(&after, 1)[0], randoms(&s, 5)[4]);
        let byte = |k: u32| after.rdram.as_words()[((part(k) + 0x200 + 0x24 - 0x8000_0000) / 4) as usize] >> 16 & 0xFF;
        let r = randoms(&s, 4);
        for (j, k) in [2, 8, 6, 7].into_iter().enumerate() {
            assert_eq!(byte(k), (8.0 + 24.0 * r[j]) as u32, "{k}");
        }
        let at = |k: u32| [0u32, 4, 8].map(|j| rf(&after, part(k) + 0x1C + 4 * j));
        (at(2), at(8), row(&after, part(9) + 0x40), rf(&s, 0x800A_D428), row(&s, PLACES + 0x20), row(&s, 0x800A_5080))
    };
    let near = |a: [f32; 3], b: [f32; 3]| a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1.0e-3);
    let (one, two, lift, thin, place, _) = sizes(0.25);
    assert!(near(one, [1.5 * thin, 1.5 * thin, 0.75]) && near(two, [0.15, 0.15, 0.75]), "{one:?} {two:?}");
    assert!(near(lift, [place[0], place[1], place[2] - 117.0 * 0.75 + 10.0]), "{lift:?} {place:?}");
    let (one, two, lift, _, place, there) = sizes(1.0);
    assert!(near(one, [1.5; 3]) && near(two, [1.5; 3]), "{one:?} {two:?}");
    let door = [place[0], place[1], place[2] + 10.0];
    assert!(near(lift, [0, 1, 2].map(|k| 0.75 * there[k] + 0.25 * door[k])), "{lift:?} {door:?} {there:?}");
}

/// The angle just at a whole turn stays there.
#[test]
fn func_80064034_turn() {
    let c = Scene { seed: 3 << 40, there: [true; 9], kinds: [2; 9], second: false, share: 0.25, switches: [1; 2], open: 0.5, first: false, angle: 360.0, dt: 0.0 };
    let (_, after) = scene_check(&c).unwrap();
    assert_eq!(rf(&after, ANGLE), 360.0);
}
