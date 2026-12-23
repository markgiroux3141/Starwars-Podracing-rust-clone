//! The track's triggers set up by kind (func_8007D3CC, game::misc).
//! Recompiled C vs Rust with the callees as C (osGetCount as the hw
//! double). The model replays the callees' C on a copy of the state in the
//! same order with the same arguments (and the s registers and f20..f24 the
//! port holds), adding the function's own loads and stores; whole RDRAM
//! (and the registers `compare` checks) is compared.

// Tests are named after the functions (func_8007D3CC), capitals included.
#![allow(non_snake_case)]

use difftest::rom::baserom;
use difftest::{compare, hw, State};
use game::anim::OBJECTS;
use game::imports;
use game::misc;
use game::recomp::{reg::*, RecompFn};
use proptest::prelude::*;

const SP_AT: u32 = 0x803F_0000;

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

/// The game's data segment (`0x80098000..0x800AE8B0`) as the ROM image has
/// it: the functions and their callees read constants from there.
fn load_data(s: &mut State) {
    let rom = baserom();
    let mut m = s.rdram.mem();
    for va in (0x8009_8000u32..0x800A_E8B0).step_by(4) {
        let o = (va - 0x8000_0400 + 0x1000) as usize;
        m.write_u32(va, u32::from_be_bytes(rom[o..o + 4].try_into().unwrap()));
    }
}

fn same_memory(after: &State, want: &State) -> Result<(), TestCaseError> {
    let (a, w) = (after.rdram.as_words(), want.rdram.as_words());
    if a == w {
        return Ok(());
    }
    if let Some(i) = (0..a.len()).find(|&i| a[i] != w[i]) {
        return Err(TestCaseError::fail(format!("word {:#010X}: {:#010X}, model {:#010X}", 0x8000_0000 + 4 * i as u32, a[i], w[i])));
    }
    Ok(())
}

fn wr(s: &mut State, a: u32, v: u32) {
    s.rdram.mem().write_u32(a, v);
}

fn wb(s: &mut State, a: u32, v: u8) {
    s.rdram.mem().write_u8(a, v);
}

/// Runs a callee's C on `w` with `sp` at `SP_AT - frame` and `args` set;
/// returns `v0`.
fn call_c(w: &mut State, frame: u32, args: &[(usize, u64)], f: RecompFn) -> u64 {
    for &(r, v) in args {
        w.ctx.gpr[r] = v;
    }
    w.ctx.gpr[SP] = sext(SP_AT - frame);
    w.run(f);
    w.ctx.gpr[V0]
}

fn saves(w: &mut State, s: &State, frame: u32, regs: &[(u32, usize)]) {
    for &(off, r) in regs {
        wr(w, SP_AT - frame + off, s.ctx.gpr[r] as u32);
    }
}

fn state(seed: u64) -> State {
    let mut s = State::new();
    s.randomise_registers(seed);
    s.ctx.gpr[SP] = sext(SP_AT);
    load_data(&mut s);
    s.randomise_memory(seed ^ 0x5717, SP_AT - 0x400, 0x420);
    s
}

fn rf(s: &State, a: u32) -> f32 {
    f32::from_bits(word(s, a))
}

fn wf(s: &mut State, a: u32, v: f32) {
    wr(s, a, v.to_bits());
}

/// The generator state whose next step gives `x`.
fn before(x: u32) -> u32 {
    let mut inv = 1u32;
    for _ in 0..5 {
        inv = inv.wrapping_mul(2u32.wrapping_sub(0x41C6_4E6Du32.wrapping_mul(inv)));
    }
    let r = x.wrapping_sub(0x3039).wrapping_mul(inv);
    assert_eq!(r.wrapping_mul(0x41C6_4E6D).wrapping_add(0x3039), x);
    r
}

fn wh(s: &mut State, a: u32, v: u16) {
    s.rdram.mem().write_u16(a, v);
}

// ---- the world: pools, a node tree, animation objects (as in depth2_8007C3C4.rs) ----

const TRIG: u32 = 0x5472_6967;
const TOSS: u32 = 0x546F_7373;
const POOL_LIST: u32 = 0x8030_A000;
const POOL_DESCS: u32 = 0x8030_A100;
const POOL_ELEMS: u32 = 0x8030_B000;
const MARK: u32 = 0x8005_F31C;
const HANDLER: u32 = 0x8007_C3C4;
const SIZE: u32 = 0x100;
const ELEMS: u32 = 6;
const ANIM: u32 = 0x8031_0000;
const KEYS: u32 = 0x8031_2000;
const ROOT_WORD: u32 = 0x8011_AC8C;
const OBJECT_COUNT: u32 = 0x8009_A2A0;
const NODES: u32 = 0x8032_0000;
const LEAF: u32 = NODES + 0x100 * 8;
const TYPES: [u32; 6] = [0x5064, 0xD064, 0xD065, 0x3064, 0x8001, 0x5066];

fn bounded() -> BoxedStrategy<f32> {
    prop_oneof![
        4 => -100.0f32..100.0,
        2 => -1.0f32..1.0,
        2 => (-3i32..=3).prop_map(|n| n as f32),
        1 => Just(-0.0f32),
        1 => (1u32..0x0080_0000).prop_map(f32::from_bits),
    ]
    .boxed()
}

/// Element `i` of pool `k` (0: Trig, 1: Toss).
fn elem(k: u32, i: u32) -> u32 {
    POOL_ELEMS + 0x800 * k + SIZE * i
}

/// The two pools of `ELEMS` elements; element `i` of pool `k` free (bit 8
/// of `+6`) by `free[k][i]`; the elements' `+0x50`/`+0x54` finite (a pivot
/// may read them).
fn registry(s: &mut State, seed: u64, callbacks: [u32; 2], free: [[bool; 6]; 2], counts: [u32; 2]) {
    s.randomise_memory(seed ^ 2, POOL_LIST, 0x200);
    s.randomise_memory(seed ^ 3, POOL_ELEMS, 0x1000);
    let mut m = s.rdram.mem();
    m.write_u32(0x800A_2170, POOL_LIST);
    for (k, id) in [TRIG, TOSS].into_iter().enumerate() {
        let d = POOL_DESCS + 0x40 * k as u32;
        m.write_u32(POOL_LIST + 4 * k as u32, d);
        m.write_u32(d, id);
        m.write_u32(d + 8, counts[k]);
        m.write_u32(d + 0xC, SIZE);
        m.write_u32(d + 0x10, elem(k as u32, 0));
        m.write_u32(d + 0x24, callbacks[k]);
        for i in 0..ELEMS {
            let e = elem(k as u32, i);
            m.write_u32(e, id);
            let h = m.read_u16(e + 6);
            m.write_u16(e + 6, if free[k][i as usize] { h | 0x100 } else { h & !0x100 });
            m.write_f32(e + 0x50, (i as f32) * 1.5 - 2.0);
            m.write_f32(e + 0x54, 0.25 * k as f32 + 3.0);
        }
    }
    m.write_u32(POOL_LIST + 8, 0);
}

#[derive(Clone, Debug)]
struct Node {
    ty: u8,
    flags: u16,
    kids: Vec<(bool, u32)>,
    m: [f32; 12],
    p: [f32; 3],
}

fn node() -> BoxedStrategy<Node> {
    (0u8..6, any::<u16>(), prop::collection::vec((prop::bool::weighted(0.2), 0u32..64), 0..4), prop::array::uniform12(bounded()), prop::array::uniform3(bounded()))
        .prop_map(|(ty, flags, kids, m, p)| Node { ty, flags, kids, m, p })
        .boxed()
}

fn node_at(i: u32) -> u32 {
    NODES + 0x100 * i
}

/// Node `i` at `NODES + 0x100 i` (type word, flags `+0xC`, children `+0x14`
/// / `+0x18`, the 3x4 at `+0x1C`, the pivot at `+0x4C`); children null or
/// later nodes (the last node's a childless leaf). Below the root a 0xD064
/// has bit 4 clear (its pivot would come from near address 0).
fn tree(s: &mut State, nodes: &[Node]) {
    wr(s, LEAF, 0x3064);
    wr(s, LEAF + 0x14, 0);
    let len = nodes.len() as u32;
    for (i, nd) in nodes.iter().enumerate() {
        let i = i as u32;
        let n = node_at(i);
        let ty = TYPES[nd.ty as usize];
        wr(s, n, ty);
        wh(s, n + 0xC, if i > 0 && ty == 0xD064 { nd.flags & !0x10 } else { nd.flags });
        wr(s, n + 0x14, nd.kids.len() as u32);
        wr(s, n + 0x18, n + 0xC0);
        for (k, &x) in nd.m.iter().chain(&nd.p).enumerate() {
            wf(s, n + 0x1C + 4 * k as u32, x);
        }
        for (j, &(null, pick)) in nd.kids.iter().enumerate() {
            let c = if null {
                0
            } else if i + 1 < len {
                node_at(i + 1 + pick % (len - i - 1))
            } else {
                LEAF
            };
            wr(s, n + 0xC0 + 4 * j as u32, c);
        }
    }
}

/// An animation object: kind, id match, bit 31, two to five keys.
#[derive(Clone, Debug)]
struct Anim {
    kind: u32,
    same_id: bool,
    off: bool,
    keys: Vec<f32>,
}

fn anim() -> BoxedStrategy<Anim> {
    (prop_oneof![2 => Just(8u32), 2 => Just(9u32), 1 => 0u32..16], prop::bool::weighted(0.8), prop::bool::weighted(0.1), prop::collection::vec(-3.0f32..3.0, 2..6))
        .prop_map(|(kind, same_id, off, keys)| Anim { kind, same_id, off, keys })
        .boxed()
}

/// The object table: `anims` entries (`None` null) and the count.
fn objects(s: &mut State, seed: u64, anims: &[Option<Anim>], id: u32) {
    s.randomise_memory(seed ^ 0xA1, ANIM, 0x200 * anims.len() as u32 + 0x200);
    wr(s, OBJECT_COUNT, anims.len() as u32);
    for (j, a) in anims.iter().enumerate() {
        let j = j as u32;
        let Some(a) = a else {
            wr(s, OBJECTS + 4 * j, 0);
            continue;
        };
        let o = ANIM + 0x200 * j;
        wr(s, OBJECTS + 4 * j, o);
        let flags = word(s, o + 0x100) & !0x8000_000F;
        wr(s, o + 0x100, flags | a.kind | if a.off { 0x8000_0000 } else { 0 });
        wr(s, o + 0x124, if a.same_id { id } else { id ^ 0x40 });
        wr(s, o + 0x104, a.keys.len() as u32);
        wr(s, o + 0x11C, KEYS + 0x40 * j);
        for (k, &x) in a.keys.iter().enumerate() {
            wf(s, KEYS + 0x40 * j + 4 * k as u32, x);
        }
    }
}

// ---- func_8007D3CC: the triggers ----

const OBJ: u32 = 0x8030_9000;
/// The transform node pool: its owners, its nodes, and the list of those
/// handed out (count at `+0x14`, entries at `+0x20`).
const OWNERS: u32 = 0x8011_CA58;
const POOL: u32 = 0x8011_CB20;
const LISTED: u32 = 0x8011_C950;
const CURRENT: u32 = 0x800A_66D4;
const CURRENT_MODE: u32 = 0x800A_66D8;
const SEEDED: u32 = 0x800A_6770;
const RANDOM: u32 = 0x8012_0C30;

const KINDS: [u16; 17] = [0x6C, 0x64, 0x69, 0x68, 0xC9, 0xCA, 0xCB, 0xD0, 0xD4, 0xD3, 0xD5, 0x132, 0x133, 0x134, 0x136, 0x138, 0x13A];
const LAST_KIND: u16 = 0x1F5;

#[derive(Clone, Debug)]
struct Trigger {
    kind: u16,
    flags: u16,
    /// 0: none; else node `n - 1` of the tree, past them the leaf.
    node: u8,
    at: [f32; 3],
    dir: [f32; 3],
    height: f32,
}

#[derive(Clone, Debug)]
struct Track {
    seed: u64,
    list: Vec<Trigger>,
    flags: u32,
    nodes: Vec<Node>,
    anims: Vec<Option<Anim>>,
    /// Transform nodes already handed out (50: none left).
    used: u32,
    mode: u32,
    draw: Option<u32>,
    count: u32,
}

fn object(i: u32) -> u32 {
    OBJ + 0x40 * i
}

fn put_track(t: &Track) -> State {
    let mut s = state(t.seed);
    registry(&mut s, t.seed, [HANDLER, MARK], [[true; 6]; 2], [ELEMS, ELEMS]);
    s.randomise_memory(t.seed ^ 0x5EED, SP_AT - 0x300, 0x300);
    s.randomise_memory(t.seed ^ 0x77, LISTED, 0x108);
    for i in 0..50 {
        wr(&mut s, OWNERS + 4 * i, if i < t.used { 1 + i } else { 0 });
    }
    s.randomise_memory(t.seed ^ 0x78, POOL, 0x58 * 51);
    wr(&mut s, LISTED + 0x14, t.seed as u32 % 8);
    tree(&mut s, &t.nodes);
    wr(&mut s, ROOT_WORD, NODES);
    let id = node_at(0);
    objects(&mut s, t.seed, &t.anims, id);
    s.randomise_memory(t.seed ^ 0x0B, OBJ, 0x200);
    for (i, g) in t.list.iter().enumerate() {
        put_trigger(&mut s, object(i as u32), g, t.nodes.len());
        wr(&mut s, object(i as u32) + 0x28, if i + 1 < t.list.len() { object(i as u32 + 1) } else { 0 });
    }
    wr(&mut s, CURRENT_MODE, t.mode);
    wb(&mut s, SEEDED, u8::from(t.draw.is_some()));
    wr(&mut s, RANDOM, t.draw.map_or(5, before));
    s.ctx.gpr[A0] = if t.list.is_empty() { 0 } else { sext(OBJ) };
    s.ctx.gpr[A1] = sext(t.flags);
    s
}

fn put_trigger(s: &mut State, o: u32, g: &Trigger, nodes: usize) {
    for k in 0..3 {
        wf(s, o + 4 * k as u32, g.at[k]);
        wf(s, o + 0xC + 4 * k as u32, g.dir[k]);
    }
    wf(s, o + 0x1C, g.height);
    let n = match g.node {
        0 => 0,
        k if usize::from(k) <= nodes => node_at(u32::from(k) - 1),
        _ => LEAF,
    };
    wr(s, o + 0x20, n);
    wh(s, o + 0x24, g.kind);
    wh(s, o + 0x26, g.flags);
}

const FR: u32 = SP_AT - 0xA0;
const M: u32 = FR + 0x58;

fn call(w: &mut State, args: &[(usize, u64)], f: RecompFn) -> u32 {
    call_c(w, 0xA0, args, f) as u32
}

/// `func_800181BC(n, which, v, 0x10, op)`: 2 ORs, 3 ANDs.
fn flag_word(w: &mut State, n: u32, which: u64, v: i32, op: u32) {
    wr(w, FR + 0x10, op);
    call(w, &[(A0, sext(n)), (A1, which), (A2, v as i64 as u64), (A3, 0x10)], imports::func_800181BC);
}

/// A 4x4 from node `n` to the transform node `t`, and `t`'s low two bits.
fn give_matrix(w: &mut State, n: u32, t: impl Fn(&State) -> u32) {
    call(w, &[(A0, sext(n)), (A1, sext(M))], imports::func_80017C18);
    let to = t(w);
    w.ctx.gpr[S0] = sext(to);
    if to != 0 {
        flag_word(w, to, 2, 3, 2);
        let to = t(w);
        w.ctx.gpr[S0] = sext(to);
        call(w, &[(A0, sext(to)), (A1, sext(M))], imports::func_80017BA8);
    }
}

/// None if a Trig element was needed and there was none (outside the
/// domain). `seen` counts the kinds handled.
fn track_model(s: &State, seen: &mut Vec<u16>) -> Option<State> {
    let mut w = s.clone();
    saves(&mut w, s, 0xA0, &[(0x48, S4), (0x3C, S1), (0x4C, RA), (0x44, S3), (0x40, S2), (0x38, S0)]);
    for (off, r) in [(0x30, 24), (0x28, 22), (0x20, 20)] {
        let v = s.ctx.fpr[r].u64;
        wr(&mut w, FR + off, (v >> 32) as u32);
        wr(&mut w, FR + off + 4, v as u32);
    }
    let mut o = s.ctx.gpr[A0] as u32;
    let flags = s.ctx.gpr[A1];
    if o == 0 {
        return Some(w);
    }
    for (r, v) in [(20, 0.0), (22, 1.0), (24, 1.0)] {
        w.ctx.fpr[r].set_fl(v);
    }
    w.ctx.gpr[S3] = sext(M);
    w.ctx.gpr[S4] = flags;
    while o != 0 {
        w.ctx.gpr[S1] = sext(o);
        for kind in KINDS.into_iter().chain([LAST_KIND]) {
            if half(&w, o + 0x24) != kind {
                continue;
            }
            seen.push(kind);
            let set = |w: &mut State, bits: u16| {
                let v = half(w, o + 0x26) | bits;
                wh(w, o + 0x26, v);
            };
            let node = |w: &State| word(w, o + 0x20);
            let transform = |w: &mut State, k: u64| call(w, &[(A0, sext(o)), (A1, flags), (A2, k)], imports::func_8007D310);
            let animate = |w: &mut State, clear: u32, rate: f32| {
                let n = node(w);
                call(w, &[(A0, sext(n)), (A1, sext(clear)), (A2, 0), (A3, sext(rate.to_bits()))], imports::func_8007B544);
            };
            match kind {
                0x6C => {
                    let t = transform(&mut w, 3);
                    if t != 0 {
                        let (x, y, z) = (rf(&w, o) + 8.0, rf(&w, o + 4), rf(&w, o + 8) - 24.0);
                        call(&mut w, &[(A0, sext(t)), (A1, sext(x.to_bits())), (A2, sext(y.to_bits())), (A3, sext(z.to_bits()))], imports::func_80017B7C);
                    }
                }
                0x64 => set(&mut w, 2),
                0x69 => {
                    set(&mut w, 0x20);
                    animate(&mut w, 0x1000_0010, 0.6);
                }
                0x68 => wr(&mut w, CURRENT, o),
                0xC9 => {
                    let n = node(&w);
                    flag_word(&mut w, n, 0, -3, 3);
                }
                0xCA | 0xD4 => {
                    let n = node(&w);
                    flag_word(&mut w, n, 0, -5, 3);
                    set(&mut w, 2);
                    if kind == 0xCA && word(&w, CURRENT_MODE) == 1 {
                        wr(&mut w, CURRENT, o);
                    }
                }
                0xCB => set(&mut w, 0x20),
                0xD0 | 0x134 => {
                    let t = transform(&mut w, if kind == 0xD0 { 2 } else { 0 });
                    w.ctx.gpr[S0] = sext(t);
                    let e = call(&mut w, &[(A0, sext(o))], imports::func_8007C4C8);
                    if e == 0 {
                        return None;
                    }
                    w.ctx.gpr[S2] = sext(e);
                    let v = word(&w, e + 0xC) | 1;
                    wr(&mut w, e + 0xC, v);
                    wr(&mut w, e + 0x48, t);
                    for off in [0x44, 0x40] {
                        let a = word(&w, e + off);
                        if a != 0 {
                            call(&mut w, &[(A0, sext(a)), (A1, sext(1.0f32.to_bits()))], imports::func_80006EB4);
                        }
                    }
                    if t != 0 && node(&w) != 0 {
                        let owner = word(&w, e + 0x4C);
                        let n = word(&w, owner + 0x20);
                        give_matrix(&mut w, n, |w| word(w, e + 0x48));
                    }
                }
                0xD3 => {
                    let t = transform(&mut w, 2);
                    w.ctx.gpr[S0] = sext(t);
                    if t != 0 {
                        let (x, y, z) = (M, M + 0x10, M + 0x20);
                        for k in 0..16 {
                            wf(&mut w, M + 4 * k, if k % 5 == 0 { 1.0 } else { 0.0 });
                        }
                        for k in 0..3 {
                            let v = word(&w, o + 0xC + 4 * k);
                            wr(&mut w, y + 4 * k, v);
                        }
                        call(&mut w, &[(A0, sext(x)), (A1, sext(y)), (A2, sext(z))], imports::func_80015538);
                        call(&mut w, &[(A0, sext(z)), (A1, sext(x)), (A2, sext(y))], imports::func_80015538);
                        call(&mut w, &[(A0, sext(x))], imports::func_800154D0);
                        call(&mut w, &[(A0, sext(y))], imports::func_800154D0);
                        let at = [rf(&w, o), rf(&w, o + 4), rf(&w, o + 8) - rf(&w, o + 0x1C) * 0.5];
                        for k in 0..3 {
                            wf(&mut w, M + 0x30 + 4 * k as u32, at[k]);
                        }
                        call(&mut w, &[(A0, sext(t)), (A1, sext(M))], imports::func_80017BA8);
                        let n = node(&w);
                        if n != 0 {
                            flag_word(&mut w, n, 2, -4, 3);
                        }
                    }
                    set(&mut w, 1);
                }
                0xD5 => set(&mut w, 0x24),
                0x132 => {
                    set(&mut w, 0x24);
                    let r = call(&mut w, &[], imports::func_80082BE0);
                    if 0.5 < r as i32 as f32 / 2_147_483_648.0 {
                        set(&mut w, 8);
                    }
                }
                0x133 => animate(&mut w, 0x10, 1.0),
                0x136 => {
                    let t = transform(&mut w, 0);
                    w.ctx.gpr[S0] = sext(t);
                    let n = node(&w);
                    if t != 0 && n != 0 {
                        give_matrix(&mut w, n, |_| t);
                    }
                    set(&mut w, 1);
                }
                0x138 => {
                    set(&mut w, 0x20);
                    animate(&mut w, 0x1000_0010, 1.0);
                }
                _ => {
                    if kind == 0x13A {
                        set(&mut w, 0x20);
                    }
                    let n = node(&w);
                    if n != 0 {
                        flag_word(&mut w, n, 2, -4, 3);
                    }
                }
            }
        }
        o = word(&w, o + 0x28);
    }
    Some(w)
}

/// The kinds handled, or None outside the domain.
fn track_check(s: &State, count: u32) -> Result<Option<(State, Vec<u16>)>, TestCaseError> {
    let _count = hw::install_count(vec![count]);
    let mut seen = Vec::new();
    let Some(want) = track_model(s, &mut seen) else {
        return Ok(None);
    };
    let after = run("func_8007D3CC", misc::func_8007D3CC, s)?;
    same_memory(&after, &want)?;
    Ok(Some((after, seen)))
}

fn trigger() -> BoxedStrategy<Trigger> {
    let kind = prop_oneof![
        12 => prop::sample::select(KINDS.to_vec()),
        1 => Just(LAST_KIND),
        1 => (prop::sample::select(KINDS.to_vec()), 0u32..16).prop_map(|(k, b)| k ^ 1 << b),
        1 => any::<u16>(),
    ];
    let v = || prop::array::uniform3(bounded());
    (kind, any::<u16>(), prop_oneof![1 => Just(0u8), 5 => 1u8..7], v(), v(), bounded())
        .prop_map(|(kind, flags, node, at, dir, height)| Trigger { kind, flags, node, at, dir, height })
        .boxed()
}

fn track() -> BoxedStrategy<Track> {
    (
        (any::<u64>(), prop_oneof![1 => Just(Vec::new()), 12 => prop::collection::vec(trigger(), 1..5)], any::<u32>()),
        prop::collection::vec(node(), 1..6),
        prop::collection::vec(prop::option::weighted(0.8, anim()), 0..6),
        prop_oneof![5 => 0u32..46, 1 => 46u32..=50],
        prop_oneof![1 => Just(1u32), 1 => 0u32..3],
        prop_oneof![1 => Just(None), 6 => any::<u32>().prop_map(Some)],
        any::<u32>(),
    )
        .prop_map(|((seed, list, flags), nodes, anims, used, mode, draw, count)| Track { seed, list, flags, nodes, anims, used, mode, draw, count })
        .boxed()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(768))]

    /// Lists of up to four triggers of every kind (and near and random
    /// ones), with and without nodes; transform nodes left, running out and
    /// gone; animated trees; the generator seeded or not.
    #[test]
    fn func_8007D3CC(t in track()) {
        let checked = track_check(&put_track(&t), t.count)?;
        prop_assume!(checked.is_some());
    }
}

fn one(kind: u16, node: u8) -> Track {
    let nd = |ty, kids| Node { ty, flags: 0, kids, m: [0.5, 1.0, -2.0, 3.0, 4.0, 5.5, 6.0, 7.0, 8.0, 9.0, 10.0, 11.0], p: [0.0; 3] };
    let key = |kind| Some(Anim { kind, same_id: true, off: false, keys: vec![0.0, 1.0] });
    Track {
        seed: u64::from(kind) * 31 + u64::from(node),
        list: vec![Trigger { kind, flags: 0, node, at: [1.0, 2.0, 3.0], dir: [0.6, 0.8, 0.25], height: 5.0 }],
        flags: 0x120,
        nodes: vec![nd(2, vec![(false, 0)]), nd(1, vec![])],
        anims: vec![key(8), key(9)],
        used: 2,
        mode: 1,
        draw: Some(1),
        count: 3,
    }
}

/// Every kind alone, with a node (animated, transformed), without one, and
/// with no transform node left; the mode word around 1; a random number on
/// each side of one half and exactly there.
#[test]
fn func_8007D3CC_kinds() {
    for kind in KINDS.into_iter().chain([LAST_KIND]) {
        for node in [0, 1, 2, 3] {
            for used in [2, 50] {
                let t = Track { used, ..one(kind, node) };
                let (_, seen) = track_check(&put_track(&t), 0).unwrap().expect("a Trig element");
                assert_eq!(seen, [kind]);
            }
        }
    }
    for mode in 0..3 {
        let t = Track { mode, ..one(0xCA, 1) };
        let (after, _) = track_check(&put_track(&t), 0).unwrap().unwrap();
        assert_eq!(word(&after, CURRENT) == OBJ, mode == 1);
    }
    // 2^30 / 2^31 is exactly 0.5: not above.
    for (draw, bits) in [(1 << 30, 0x24), ((1 << 30) + 128, 0x2C), (0x7FFF_FFFF, 0x2C), (0, 0x24)] {
        let t = Track { draw: Some(draw), ..one(0x132, 1) };
        let (after, _) = track_check(&put_track(&t), 0).unwrap().unwrap();
        assert_eq!(half(&after, OBJ + 0x26), bits, "{draw:#x}");
    }
}

/// Objects over memory the callees write, so that the kind re-read after a
/// match is a later one: over the random state (`0x132`), and over the
/// transform node handed out, whose child list pointer then passes for the
/// object's node (`0xD0`, `0x134`, `0x136`).
#[test]
fn func_8007D3CC_aliased() {
    for later in [0x133u16, 0x134, 0x136, 0x138, 0x13A, LAST_KIND] {
        let mut s = put_track(&one(0x132, 1));
        let o = RANDOM - 0x24;
        for off in (0..0x24).step_by(4) {
            let v = word(&s, OBJ + off);
            wr(&mut s, o + off, v);
        }
        wr(&mut s, o + 0x28, 0);
        wr(&mut s, RANDOM, 0x132 << 16);
        // Not seeded yet: the seed is the count, whose next state has `later`.
        wb(&mut s, SEEDED, 0);
        let count = before(u32::from(later) << 16 | 0x40);
        s.ctx.gpr[A0] = sext(o);
        let (_, seen) = track_check(&s, count).unwrap().unwrap();
        assert_eq!(seen, [0x132, later]);
    }
    // 0x8001 is no kind: only the register left at the end shows it.
    for (kind, later) in [(0xD0u16, 0xD3u16), (0xD0, 0xD4), (0xD0, 0xD5), (0x136, 0x8001), (0xD0, 0x1F5), (0x134, 0x136), (0x134, 0x138), (0x136, 0x138), (0x136, 0x13A), (0x136, LAST_KIND)] {
        let t = one(kind, 1);
        let mut s = put_track(&t);
        let node = POOL + 0x58 * t.used;
        let o = node - 8;
        for off in (0..0x2C).step_by(4) {
            let v = word(&s, OBJ + off);
            wr(&mut s, o + off, v);
        }
        // The object's node is the pointer 0x8011C930 + 4k; the matrix read
        // from there starts at + 0x1C.
        let k = if kind == 0xD0 { 2 } else { 0 };
        wr(&mut s, LISTED - 0x20 + 4 * k + 0x1C, u32::from(later) << 16);
        wr(&mut s, LISTED - 0x20 + 4 * k + 0x20, 0);
        wr(&mut s, LISTED + 0x14, 0);
        s.ctx.gpr[A0] = sext(o);
        let (_, seen) = track_check(&s, 0).unwrap().unwrap();
        if later == 0x8001 {
            assert_eq!(seen, [kind]);
        } else {
            assert_eq!(seen[..2], [kind, later], "{seen:x?}");
        }
    }
}

/// Over an animation object: its rate, the kind and flags read as a
/// positive float, becomes -1.0, and the kind re-read is negative.
#[test]
fn func_8007D3CC_over_rate() {
    let mut s = put_track(&one(0x138, 1));
    let o = ANIM + 0x110 - 0x24;
    wr(&mut s, o + 0x20, node_at(0));
    wr(&mut s, o + 0x24, 0x138 << 16);
    wr(&mut s, o + 0x28, 0);
    s.ctx.gpr[A0] = sext(o);
    let (after, seen) = track_check(&s, 0).unwrap().unwrap();
    assert_eq!((word(&after, o + 0x24), seen), ((-1.0f32).to_bits(), vec![0x138]));
}

/// The flags halfword equal to every later kind: it isn't taken for one.
#[test]
fn func_8007D3CC_flags() {
    let kinds: Vec<u16> = KINDS.into_iter().chain([LAST_KIND]).collect();
    for (i, &kind) in kinds.iter().enumerate() {
        for &flags in &kinds[i + 1..] {
            let mut t = one(kind, 1);
            t.list[0].flags = flags;
            let (_, seen) = track_check(&put_track(&t), 0).unwrap().unwrap();
            assert_eq!(seen, [kind], "{flags:#x}");
        }
    }
}

/// A Trig element the object already has (not a fresh one, whose words are
/// known), with and without its two animation objects.
#[test]
fn func_8007D3CC_found_element() {
    for kind in [0xD0, 0x134] {
        for anims in 0..4u32 {
            let mut s = put_track(&one(kind, 1));
            let e = elem(0, 2);
            let h = half(&s, e + 6) & !0x100;
            wh(&mut s, e + 6, h);
            for (off, v) in [(0x4C, OBJ), (0xC, 0x100), (0x10, 0x40), (0x40, (anims & 1) * ANIM), (0x44, (anims >> 1) * (ANIM + 0x200))] {
                wr(&mut s, e + off, v);
            }
            let (after, _) = track_check(&s, 0).unwrap().unwrap();
            assert_eq!(word(&after, e + 0xC), 0x101);
        }
    }
}

/// Half of the least denormal height rounds to 0 before the subtraction.
#[test]
fn func_8007D3CC_least_height() {
    let mut t = one(0xD3, 1);
    let least = f32::from_bits(1);
    t.list[0].at[2] = least;
    t.list[0].height = least;
    let (after, _) = track_check(&put_track(&t), 0).unwrap().unwrap();
    assert_eq!(word(&after, POOL + 0x58 * t.used + 0x48), 1);
}
