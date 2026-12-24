//! The scene's tree drawn (func_80037C8C, func_80037E9C, func_80038388, which call each
//! other). Recompiled C vs Rust, one of them the port and the others the C, over small
//! trees of nodes of every kind; the messages the sound looks after meanwhile are the
//! doubles of `difftest::mq` and `difftest::hw`. For trees of groups and models a model
//! of the display list beside.

// Tests are named after the functions (func_80037C8C), capitals included.
#![allow(non_snake_case)]

use difftest::rom::baserom;
use difftest::{compare, hw, mq, State};
use game::misc::{self, MTX43_DEPTH, MTX43_STACK};
use game::recomp::{reg::*, RecompFn};
use game::render::DL2_HEAD;
use proptest::prelude::*;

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

fn sext(v: u32) -> u64 {
    v as i32 as i64 as u64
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

const SP_AT: u32 = 0x803F_0000;
const NODES: u32 = 0x8031_0000;
const CHILDREN: u32 = 0x8031_8000;
const CAMERA: u32 = 0x8032_0000;
const OUT_LIST: u32 = 0x8035_0000;
const KEPT_LISTS: u32 = 0x8036_0000;

const OWN_STACK: u32 = 0x800A_3FE8;
const DEPTH: u32 = 0x800A_3FD8;
const KEPT: u32 = 0x800A_3D3C;
const COUNT: u32 = 0x800A_4008;
const MESSAGES: u32 = 0x800D_7420;

const MODEL: u32 = 0x3064;
const KINDS: [u32; 7] = [MODEL, 0x5064, 0x5065, 0x5066, 0xD064, 0xD065, 0xD066];

/// The data segment as the ROM has it.
fn load_data(s: &mut State) {
    let rom = baserom();
    let mut m = s.rdram.mem();
    for va in (0x8009_8000u32..0x800A_E8B0).step_by(4) {
        let o = (va - 0x8000_0400 + 0x1000) as usize;
        m.write_u32(va, u32::from_be_bytes(rom[o..o + 4].try_into().unwrap()));
    }
}

#[derive(Clone, Debug)]
struct Node {
    kind: u32,
    /// Whose child it is: this modulo its own number.
    parent: usize,
    bits: u32,
    flags: u16,
    lights: u16,
    features: u32,
    /// The words from `+0x1C` as floats, and what kinds 0x5065 and 0xD066 have there.
    values: [f32; 15],
    pick: i32,
    how: [i16; 2],
    /// Children too few or many: a null one after them.
    null: bool,
}

#[derive(Clone, Debug)]
struct Scene {
    seed: u64,
    nodes: Vec<Node>,
    camera: [u32; 2],
    at: [f32; 6],
    own_stack: u32,
    depth: u16,
    matrices: u32,
    top: [f32; 12],
    count: u32,
    messages: Vec<u32>,
    status: u32,
    byte: u8,
    kept: u32,
}

fn small() -> BoxedStrategy<f32> {
    prop_oneof![6 => -3.0f32..3.0, 1 => Just(0.0f32), 1 => Just(1.0f32)].boxed()
}

fn node() -> BoxedStrategy<Node> {
    (
        (prop_oneof![2 => Just(MODEL), 7 => prop::sample::select(KINDS.to_vec()), 1 => any::<u32>()], any::<usize>(), prop_oneof![5 => Just(0xFFu32), 1 => 0u32..0x100]),
        (any::<u16>(), 0u16..4, prop_oneof![4 => Just(0u32), 1 => Just(0x60u32), 1 => prop::sample::select(vec![1u32, 4, 8, 0x10, 0x100]), 1 => 0u32..0x200]),
        (prop::array::uniform15(small()), prop_oneof![1 => Just(-1i32), 1 => Just(-2i32), 3 => 0i32..4, 1 => -4i32..8]),
        (prop::array::uniform2(prop_oneof![5 => 0i16..4, 1 => any::<i16>()]), any::<bool>()),
    )
        .prop_map(|((kind, parent, bits), (flags, lights, features), (values, pick), (how, null))| Node { kind, parent, bits, flags, lights, features, values, pick, how, null })
        .boxed()
}

fn scene() -> BoxedStrategy<Scene> {
    (
        (any::<u64>(), prop::collection::vec(node(), 1..9), [prop_oneof![2 => Just(0u32), 2 => 0u32..0x100], prop_oneof![4 => Just(0xFFu32), 1 => 0u32..0x100]]),
        (prop::array::uniform6(small()), prop_oneof![1 => Just(0u32), 1 => Just(1u32)], prop_oneof![5 => 0u16..8, 1 => 28u16..34], prop_oneof![5 => 0u32..8, 1 => 28u32..33]),
        (prop::array::uniform12(small()), prop_oneof![1 => 0u32..12, 1 => Just(10u32)], prop::collection::vec(0u32..6, 0..5), any::<u32>()),
        (0u8..2, prop_oneof![1 => Just(0u32), 1 => Just(1u32)]),
    )
        .prop_map(|((seed, nodes, camera), (at, own_stack, depth, matrices), (top, count, messages, status), (byte, kept))| Scene { seed, nodes, camera, at, own_stack, depth, matrices, top, count, messages, status, byte, kept })
        .boxed()
}

fn at(k: usize) -> u32 {
    NODES + 0x100 * k as u32
}

/// Is node `k` drawn before any beside it? (What another way of turning, not 1 to 3, reads by QUIRK is what the stack
/// held: numbers only until something was drawn below.)
fn drawn_first(c: &Scene, k: usize) -> bool {
    k == 0 || (0..k).any(|p| children(c, p).first() == Some(&k) && drawn_first(c, p))
}

/// The numbers of node `k`'s children.
fn children(c: &Scene, k: usize) -> Vec<usize> {
    (k + 1..c.nodes.len()).filter(|&j| c.nodes[j].parent % j == k).collect()
}

fn put(c: &Scene) -> State {
    let mut s = State::new();
    s.randomise_registers(c.seed);
    // (What a frame keeps of them is on the stack too: no numbers too large there.)
    for r in 1..32 {
        s.ctx.gpr[r] = sext(s.ctx.gpr[r] as u32 & !0x4000_0000);
    }
    s.ctx.gpr[SP] = sext(SP_AT);
    s.ctx.status_reg = 0x2000_FF01;
    load_data(&mut s);
    s.randomise_memory(c.seed ^ 0x7C8C, OUT_LIST, 0x1000);
    // What the stack held is read by QUIRK: numbers there.
    for k in 0..0x800u32 {
        wf(&mut s, SP_AT - 0x2000 + 4 * k, (k % 37) as f32 * 0.125 - 2.0);
    }
    for (k, n) in c.nodes.iter().enumerate() {
        let (a, list) = (at(k), CHILDREN + 0x40 * k as u32);
        s.randomise_memory(c.seed ^ k as u64, a, 0x10);
        for (i, &x) in (0..).zip(&n.values) {
            wf(&mut s, a + 0x1C + 4 * i, x);
        }
        let own = children(c, k);
        let null = u32::from(n.null);
        for (i, &j) in (0..).zip(&own) {
            wr(&mut s, list + 4 * i, at(j));
        }
        wr(&mut s, list + 4 * own.len() as u32, 0);
        for (off, v) in [(0, n.kind), (4, n.bits), (0x10, n.features), (0x14, own.len() as u32 + null), (0x18, list)] {
            wr(&mut s, a + off, v);
        }
        wh(&mut s, a + 0xC, n.flags);
        wh(&mut s, a + 0xE, n.lights);
        match n.kind {
            MODEL => {
                // No parts; its box, and its lists.
                wr(&mut s, a + 0x14, 0);
                wr(&mut s, a + 0x34, KEPT_LISTS + 0x100 * k as u32);
                wr(&mut s, a + 0x38, KEPT_LISTS + 0x100 * k as u32 + 0x80);
                if n.features & 0x80 != 0 {
                    // (Its place among the few that mirror something.)
                    wr(&mut s, a + 0x1C, n.pick as u32 & 7);
                    wr(&mut s, a + 0x20, n.how[0] as u32 & 7);
                }
            }
            0x5065 => wr(&mut s, a + 0x1C, n.pick as u32),
            0xD066 => {
                wh(&mut s, a + 0x1C, n.how[0] as u16);
                wh(&mut s, a + 0x1E, if drawn_first(c, k) { n.how[1] } else { 1 + n.how[1].rem_euclid(3) } as u16);
            }
            _ => {}
        }
    }
    s.randomise_memory(c.seed ^ 0x8388, CAMERA, 0x90);
    for (k, &x) in (0..).zip(&c.at) {
        wf(&mut s, CAMERA + 0x90 + 4 * k + 4 * (k / 3), x);
    }
    wr(&mut s, CAMERA + 0x158, c.camera[0]);
    wr(&mut s, CAMERA + 0x15C, c.camera[1]);
    wr(&mut s, 0x8011_2C94, CAMERA);
    wr(&mut s, DL2_HEAD, OUT_LIST);
    wr(&mut s, 0x800A_3D30, KEPT_LISTS + 0x4000);
    wr(&mut s, OWN_STACK, c.own_stack);
    wh(&mut s, DEPTH, c.depth);
    wr(&mut s, MTX43_DEPTH, c.matrices);
    for d in 0..34 {
        for (k, &x) in (0..).zip(&c.top) {
            wf(&mut s, MTX43_STACK + 0x30 * d + 4 * k, x);
        }
    }
    // The view, for the models' matrices.
    for a in [0x8011_2E20u32, 0x8011_2E60] {
        for k in 0..16 {
            wf(&mut s, a + 4 * k, if k == 15 { 50.0 } else if k % 5 == 0 { 1.0 } else { 0.0625 });
        }
    }
    for k in 0..3 {
        wf(&mut s, 0x800A_3FDC + 4 * k, 0.5);
    }
    wr(&mut s, 0x800A_3FEC, 0);
    wr(&mut s, COUNT, c.count);
    wr(&mut s, KEPT, c.kept);
    s.rdram.mem().write_u8(0x800D_9DB1, c.byte);
    wr(&mut s, 0x800A_7BB0, 0);
    for (off, v) in [(0, 0x800A_7BB0), (4, 0x800A_7BB0), (8, c.messages.len() as u32), (0xC, 0), (0x10, 8), (0x14, 0x8030_0000)] {
        wr(&mut s, MESSAGES + off, v);
    }
    for (k, &x) in (0..).zip(&c.messages) {
        wr(&mut s, 0x8030_0000 + 4 * k, x);
    }
    wr(&mut s, 0x8014_88C0, 0x8030_0100);
    s
}

/// What is the same for all three: the depth is as before, but the matrix stack only while
/// it isn't too deep.
fn check(name: &str, port: RecompFn, c: &Scene, s: &State) -> Result<State, TestCaseError> {
    let _q = mq::install();
    let (_d, _) = hw::install_devices(&[(hw::SP_STATUS, vec![c.status])]);
    let after = run(name, port, s)?;
    prop_assert_eq!(half(&after, DEPTH), c.depth);
    if u32::from(c.depth) + 9 < 32 && c.matrices + 9 < 32 {
        prop_assert_eq!(word(&after, MTX43_DEPTH), c.matrices);
    }
    Ok(after)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(4096))]

    #[test]
    fn func_80038388(c in scene(), none in prop::bool::weighted(0.03)) {
        let mut s = put(&c);
        s.ctx.gpr[A0] = if none { 0 } else { sext(at(0)) };
        check("func_80038388", misc::func_80038388, &c, &s)?;
    }

    #[test]
    fn func_80037C8C(c in scene(), how: u32) {
        let mut c = c;
        c.nodes[0].kind = 0xD064;
        let mut s = put(&c);
        for (r, v) in [(A0, how), (A1, at(0) + 0x1C), (A2, at(0))] {
            s.ctx.gpr[r] = sext(v);
        }
        check("func_80037C8C", misc::func_80037C8C, &c, &s)?;
    }

    #[test]
    fn func_80037E9C(c in scene()) {
        let mut c = c;
        c.nodes[0].kind = 0xD066;
        let mut s = put(&c);
        s.ctx.gpr[A0] = sext(at(0));
        check("func_80037E9C", misc::func_80037E9C, &c, &s)?;
    }

    /// A scene from its start: the depth and the matrices begin anew, the counters too.
    #[test]
    fn func_800387F8(c in scene(), none in prop::bool::weighted(0.05), settings: u32) {
        let mut s = put(&c);
        let cell = 0x8030_0200;
        wr(&mut s, cell, OUT_LIST);
        wr(&mut s, CAMERA + 0x168, if none { 0 } else { at(0) });
        wr(&mut s, 0x800D_697C, settings);
        s.randomise_memory(c.seed ^ 0x87F8, 0x8011_2C50, 0x48);
        wr(&mut s, 0x800A_3D28, c.seed as u32);
        (s.ctx.gpr[A0], s.ctx.gpr[A1]) = (sext(cell), sext(CAMERA));
        let _q = mq::install();
        let (_d, _) = hw::install_devices(&[(hw::SP_STATUS, vec![c.status])]);
        let after = run("func_800387F8", misc::func_800387F8, &s)?;
        prop_assert_eq!(word(&after, cell), word(&after, DL2_HEAD));
        prop_assert_eq!([u32::from(half(&after, DEPTH)), word(&after, 0x800A_3D60)], [0, settings >> 14 & 1]);
        prop_assert_eq!(word(&after, 0x800A_3D2C), word(&s, 0x800A_3D2C).wrapping_add(1));
        let rest = (1..16).fold(0u32, |sum, k| sum.wrapping_add(word(&after, 0x8011_2C50 + 4 * k)));
        prop_assert!(word(&after, 0x8011_2C50) >= rest);
        if none {
            prop_assert_eq!([word(&after, cell), word(&after, 0x8011_2C50)], [OUT_LIST, 0]);
        }
    }

    /// A view's scene: what only one player sees shown or hidden before.
    #[test]
    fn func_80086CE0(c in scene(), k in prop_oneof![2 => Just(1u32), 2 => Just(0u32), 1 => 2u32..4], split in prop_oneof![1 => Just(0u32), 4 => Just(1u32), 1 => any::<u32>()], there: [bool; 4], settings: u32) {
        let mut s = put(&c);
        let camera = misc::RECORDS_170 + 0x170 * k;
        wr(&mut s, CAMERA + 0x168, at(0));
        for off in (0..0x170).step_by(4) {
            let v = word(&s, CAMERA + off);
            wr(&mut s, camera + off, v);
        }
        wr(&mut s, 0x800D_697C, settings);
        wr(&mut s, game::render::DL_HEAD, OUT_LIST);
        wr(&mut s, 0x800A_6950, split);
        let own = |i: u32| 0x8032_1000 + 0x20 * i;
        s.randomise_memory(c.seed ^ 0x6CE0, own(0), 0x80);
        for (i, &x) in (0..).zip(&there) {
            wr(&mut s, 0x800A_6954 + 4 * i, if x { own(i) } else { 0 });
        }
        s.randomise_memory(c.seed ^ 0x87F8, 0x8011_2C50, 0x40);
        s.ctx.gpr[A0] = sext(k);
        let _q = mq::install();
        let (_d, _) = hw::install_devices(&[(hw::SP_STATUS, vec![c.status])]);
        let after = run("func_80086CE0", misc::func_80086CE0, &s)?;
        prop_assert_eq!(word(&after, 0x8011_2C94), camera);
        prop_assert_eq!(word(&after, game::render::DL_HEAD), word(&after, DL2_HEAD));
        for i in 0..4 {
            let was = word(&s, own(i) + 4);
            let shown = (i % 2 == 1) == (k == 1);
            let want = if split == 0 || !there[i as usize] { was } else if shown { was | 3 } else { was & !3 };
            prop_assert_eq!(word(&after, own(i) + 4), want);
        }
    }

    /// The display list of a scene without the game's own matrix stack, its models kept
    /// lists: every matrix before and popped after what is below it, every model's list,
    /// for the nodes the camera sees.
    #[test]
    fn func_80038388_list(c in scene()) {
        let mut c = c;
        (c.own_stack, c.kept) = (0, 1);
        for n in &mut c.nodes {
            n.features = 0x60 * u32::from(n.kind == MODEL);
            n.values = n.values.map(f32::abs);
        }
        let mut s = put(&c);
        s.ctx.gpr[A0] = sext(at(0));
        let after = check("func_80038388", misc::func_80038388, &c, &s)?;
        let mut want = vec![];
        listed(&c, 0, i32::from(c.depth as i16), &mut want);
        let head = word(&after, DL2_HEAD);
        prop_assert_eq!(head, OUT_LIST + 8 * want.len() as u32);
        for (k, w) in (0..).zip(&want) {
            let (a, b) = (word(&after, OUT_LIST + 8 * k), word(&after, OUT_LIST + 8 * k + 4));
            prop_assert_eq!(a, w.0);
            if let Some(x) = w.1 {
                prop_assert_eq!(b, x);
            }
        }
    }
}

/// The commands for node `k` (a matrix's address isn't told).
fn listed(c: &Scene, k: usize, depth: i32, out: &mut Vec<(u32, Option<u32>)>) {
    let n = &c.nodes[k];
    if n.bits & c.camera[0] != c.camera[0] || n.bits & c.camera[1] == 0 {
        return;
    }
    let own = children(c, k);
    let all = |depth: i32, out: &mut Vec<_>| own.iter().for_each(|&j| listed(c, j, depth, out));
    match n.kind {
        MODEL => out.push((0xDE00_0000, Some(KEPT_LISTS + 0x100 * k as u32))),
        0x5064 => all(depth, out),
        0x5065 if n.pick == -1 => all(depth, out),
        0x5065 => {
            if let Some(&j) = usize::try_from(n.pick).ok().and_then(|p| own.get(p)) {
                listed(c, j, depth, out);
            }
        }
        // (Without the game's own matrices always the first.)
        0x5066 => {
            if let Some(&j) = own.first() {
                listed(c, j, depth, out);
            }
        }
        0xD066 => all(depth + 1, out),
        0xD064 | 0xD065 if n.kind == 0xD064 || !own.is_empty() || n.null => {
            let shown = depth < 32;
            if shown {
                out.push((0xDA38_0000, None));
            }
            all(depth + 1, out);
            if shown {
                out.push((0xD838_0002, Some(0x40)));
            }
        }
        _ => {}
    }
}

// ---- func_80087198: a frame ----

#[derive(Clone, Debug)]
struct Frame {
    /// Which cameras there are, what each follows.
    there: [bool; 4],
    follows: [u32; 4],
    /// Two players' pictures; the fog's halves from `0x80148B48` on; a node both share.
    split: u32,
    fog: [i16; 24],
    shared: bool,
    unseen: u32,
    /// The display list looked at: bit 9, how much is told, the buttons.
    looked: (u32, i32, u32),
    pictures: [u32; 3],
    which: [u8; 2],
    many: u32,
    keeps: u16,
    air: u32,
}

fn frame() -> BoxedStrategy<Frame> {
    let picture = || prop_oneof![1 => Just(0u32), 3 => any::<u32>().prop_map(|x| 0x8000_0008 | x & 0x003F_FFF8)];
    let half = || prop_oneof![1 => Just(0i16), 2 => 0i16..256, 1 => 256i16..1000];
    (
        (prop_oneof![1 => Just([true; 4]), 2 => prop::array::uniform4(any::<bool>())], prop::array::uniform4(0u32..16), prop_oneof![1 => Just(0u32), 2 => 1u32..3, 1 => any::<u32>()], prop::array::uniform24(half())),
        (any::<bool>(), prop_oneof![4 => Just(0u32), 1 => any::<u32>()]),
        (prop_oneof![1 => any::<u32>(), 2 => any::<u32>().prop_map(|x| x | 0x200)], prop_oneof![1 => Just(0i32), 1 => Just(1i32), 2 => 2i32..5, 1 => -3i32..0], prop_oneof![1 => Just(0u32), 1 => Just(0x1000u32), 1 => Just(0x100u32), 2 => any::<u32>().prop_map(|x| x | 0x1100)]),
        ([picture(), picture(), picture()], [0u8..4, 0u8..2], prop_oneof![4 => Just(0u32), 1 => any::<u32>()], any::<u16>(), prop_oneof![1 => Just(0u32), 1 => Just(1u32)]),
    )
        .prop_map(|((there, follows, split, fog), (shared, unseen), looked, (pictures, which, many, keeps, air))| Frame { there, follows, split, fog, shared, unseen, looked, pictures, which, many, keeps, air })
        .boxed()
}

const FOLLOWED: u32 = 0x8033_0000;
const PICTURES: u32 = 0x8011_4530;
const ANIMATED: u32 = 0x8033_4000;
const POOL_LIST: u32 = 0x8033_8000;

fn put_frame(c: &Scene, t: &Frame) -> State {
    // (Much is drawn before some of the views.)
    let mut c = c.clone();
    for n in &mut c.nodes {
        n.how[1] = 1 + n.how[1].rem_euclid(3);
    }
    let mut s = put(&c);
    let seed = c.seed;
    wr(&mut s, CAMERA + 0x168, at(0));
    for (off, x) in [(0x134, 60.0), (0x138, 1.3), (0x13C, 1.0), (0x140, 10.0), (0x144, 900.0), (0x148, 2.0), (0x14C, 1.0), (0x150, 0.5), (0x154, 1.0)] {
        wf(&mut s, CAMERA + off, x);
    }
    // (Its two matrices: numbers.)
    for k in 0..32 {
        wf(&mut s, CAMERA + 0x30 + 4 * k, if k % 5 == 0 { 1.0 } else { f32::from(seed.rotate_left(k) as i8) / 256.0 });
    }
    for k in 0..4 {
        let camera = misc::RECORDS_170 + 0x170 * k;
        for off in (0..0x170).step_by(4) {
            let v = word(&s, CAMERA + off);
            wr(&mut s, camera + off, v);
        }
        let i = k as usize;
        (wr(&mut s, camera, (seed.rotate_right(8 * k) as u32) & !1 | u32::from(t.there[i])), wr(&mut s, camera + 4, t.follows[i]));
        for (j, v) in (0..).zip([[8u32, 8, 312, 232], [8, 8, 312, 119], [8, 121, 312, 232], [0, 0, 320, 240]][i]) {
            wr(&mut s, camera + 0x20 + 4 * j, v);
        }
    }
    s.randomise_memory(seed ^ 0x7198, FOLLOWED, 0x7C * 16);
    s.randomise_memory(seed ^ 0x7199, 0x8014_89C8, 12 * 32);
    s.randomise_memory(seed ^ 0x719A, PICTURES - 8, 0x18);
    for k in 0..4 {
        wr(&mut s, PICTURES + 4 * k, 0x8000_0008 | seed.rotate_left(13 * k) as u32 & 0x003F_FFF8);
    }
    s.randomise_memory(seed ^ 0x719B, 0x800A_6968, 12);
    for (k, x) in (0..).zip(t.fog) {
        wh(&mut s, 0x8014_8B48 + 2 * k, x as u16);
    }
    let node = 0x8032_1000;
    s.randomise_memory(seed ^ 0x719C, node, 0x80);
    for (a, v) in [
        (misc::ENTRIES, FOLLOWED),
        (0x800A_6950, t.split),
        (0x800A_6964, if t.shared { node } else { 0 }),
        (0x8009_B808, t.unseen),
        (0x8009_B7D8, t.looked.0),
        (0x8009_B7D0, t.looked.1 as u32),
        (0x800D_76F0, t.looked.2),
        (0x800D_9DB4, t.pictures[0]),
        (0x800A_68AC, t.pictures[1]),
        (0x800A_68B0, t.pictures[2]),
        (0x800A_694C, t.many),
        (0x800A_6974, seed as u32),
        (0x8009_B810, t.air),
        (0x8011_4470, 320 << 16 | 240),
        (0x8011_4528, 0x8034_0000),
        // No race to tell of.
        (0x800A_2170, POOL_LIST),
        (POOL_LIST, 0),
        (POOL_LIST + 4, 0),
    ] {
        wr(&mut s, a, v);
    }
    for k in 0..4 {
        wr(&mut s, 0x800A_6954 + 4 * k, 0);
    }
    for k in 0..20 {
        wr(&mut s, 0x800D_5AA8 + 4 * k, -9999i32 as u32);
    }
    (wh(&mut s, 0x800D_6980, t.keeps), s.rdram.mem().write_u8(0x800D_9DB0, t.which[0]), s.rdram.mem().write_u8(0x800D_9DB1, t.which[1]));
    // A few plain pictures over it, two of them listed too.
    for k in 0..4 {
        let rec = 0x800D_2190 + 0x20 * k;
        for off in 0..4 {
            wh(&mut s, rec + 2 * off, seed.rotate_left(9 * k + off) as u16 % 320);
        }
        for (off, x) in [(8, 1.0), (0xC, 0.5), (0x10, 0.0)] {
            wf(&mut s, rec + off, x);
        }
        (wr(&mut s, rec + 0x14, (seed.rotate_right(11 * k) as u32) | 0x20), wr(&mut s, rec + 0x1C, 0), wr(&mut s, 0x800D_3A90 + 4 * k, rec));
    }
    (wr(&mut s, 0x8009_B770, seed as u32 >> 7 & 3), wr(&mut s, 0x8009_B774, seed as u32 >> 9 & 3), wr(&mut s, 0x8009_B7E8, 0));
    // Four fonts without a page to draw, their characters 0x20..'z'.
    for i in 0..4 {
        let font = 0x8072_0000 + 0x1000 * i;
        for (a, v) in [(0x800D_6940 + 4 * i, font), (font, (seed >> (30 + 2 * i)) as u32 & 3), (font + 4, 0), (font + 0x5C, font + 0x100), (font + 0x60, 0)] {
            wr(&mut s, a, v);
        }
        (s.rdram.mem().write_u8(font + 0x5A, 0x20), s.rdram.mem().write_u8(font + 0x5B, b'z'));
        for c in 0..0x60 {
            wh(&mut s, font + 0x102 + 16 * c, (c % 7 + i) as u16);
        }
    }
    // The rain: none, or two drops somewhere.
    wr(&mut s, 0x8009_B884, if seed & 0x3000 == 0 { 2 } else { 0 });
    for k in 0..6 {
        wf(&mut s, 0x800D_6280 + 4 * k, f32::from(seed.rotate_left(9 * k + 1) as i8) + 0.5);
        wf(&mut s, 0x800D_6640 + 4 * k, f32::from(seed.rotate_right(9 * k + 1) as u8));
    }
    for (a, x) in [(0x8009_B878, 3.0), (0x8009_B87C, 100.0), (0x8009_B880, 0.5)] {
        wf(&mut s, a, x);
    }
    for k in 0..2 {
        (wr(&mut s, 0x800D_6140 + 4 * k, k), s.rdram.mem().write_u8(0x800D_68C0 + k, (seed >> (20 + 2 * k)) as u8 & 3));
    }
    // The colours that go round.
    s.rdram.mem().write_f64(0x8012_0BF0, 0.02);
    for (off, v) in [(4, ANIMATED + 0x1000), (8, ANIMATED + 0x2000), (0x10, 0.05f32.to_bits()), (0x14, 0.01f32.to_bits()), (0x1C, ANIMATED + 0x3000), (0x20, ANIMATED + 0x3100)] {
        wr(&mut s, ANIMATED + off, v);
    }
    (wh(&mut s, ANIMATED + 0xC, 7), wh(&mut s, ANIMATED + 0x18, 16), wr(&mut s, 0x800A_2DD4, ANIMATED));
    s.randomise_memory(seed ^ 0x719D, ANIMATED + 0x3000, 0x20);
    s
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1024))]

    /// Any cameras, one player's picture or two.
    #[test]
    fn func_80087198(c in scene(), t in frame()) {
        let s = put_frame(&c, &t);
        let _q = mq::install();
        let (_d, _) = hw::install_devices(&[(hw::SP_STATUS, vec![c.status])]);
        let _count = hw::install_count(vec![0x1234_5678, 0x2345_6789, 0x3456_789A]);
        let after = run("func_80087198", misc::func_80087198, &s)?;
        let w = |a: u32| word(&after, a);
        // The pictures move on; where there was none it is the new one.
        let now = word(&s, PICTURES + 4 * u32::from(t.which[0]));
        let or = |x: u32| if x == 0 { now } else { x };
        prop_assert_eq!([w(0x800D_9DB4), w(0x800A_68AC), w(0x800A_68B0), w(0x800A_6974)], [now, or(t.pictures[0]), or(t.pictures[1]), (c.seed as u32).wrapping_add(1)]);
        prop_assert_eq!(w(0x8009_B808), 0);
        // The list: its place, what it begins with.
        let list = 0x8012_17B8 + 0x1_3880 * u32::from(t.which[1]);
        prop_assert_eq!([w(0x8012_17B4), w(list), w(list + 4), w(list + 8)], [list, 0xDB06_0000, 0, 0xFE00_0000]);
        prop_assert!(w(game::render::DL_HEAD) > list + 16);
        // What each camera there follows, one place after the other.
        let there: Vec<u32> = (0..4).filter(|&k| t.there[k as usize]).collect();
        prop_assert_eq!(w(0x800A_694C), there.len() as u32);
        for (i, &k) in (0..).zip(&there) {
            for j in 0..3 {
                prop_assert_eq!(w(0x8014_89C8 + 12 * i + 4 * j), word(&s, FOLLOWED + 0x7C * t.follows[k as usize] + 0x44 + 4 * j));
            }
        }
        // The colour of the back black if nothing else is seen.
        let split = t.split != 0 && t.there[2];
        let back = [0, 1, 2].map(|k| half(&after, 0x8014_88B8 + 2 * k));
        if t.unseen != 0 && !split {
            prop_assert_eq!(back, [0; 3]);
        } else {
            prop_assert_eq!(back, [0, 1, 2].map(|k| half(&s, 0x8014_88B8 + 2 * k)));
        }
        // Two players: the node both share as the last of their fogs says.
        if t.shared && t.split != 0 && t.there[2] {
            let last = *there.last().unwrap() as usize;
            prop_assert_eq!(w(0x8032_1004) & 3, if t.fog[6 * last - 1] != 0 { 3 } else { 0 });
        }
    }
}
