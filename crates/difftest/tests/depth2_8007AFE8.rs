//! Depth 2 at 0x8007AFE8..0x8007BDF4 (game::misc, anim): the `"Toss"`
//! elements (frame step, messages, start), a camera shake message, and
//! restarting lists of animation objects with bit 28 set or cleared.
//! Recompiled C vs Rust with the callees as C. The models replay the
//! callees' C on a copy of the state in the same order with the same
//! arguments (and the s registers and callee-saved FPRs the port holds),
//! adding the functions' own stores; whole RDRAM (and `v0` where there is
//! a result) is compared.

// Tests are named after the functions (func_8007AFE8), capitals included.
#![allow(non_snake_case)]

use difftest::rom::baserom;
use difftest::{compare, State};
use game::imports;
use game::misc::FRAME_TIME;
use game::recomp::{reg::*, RecompFn};
use game::{anim, misc};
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

fn wh(s: &mut State, a: u32, v: u16) {
    s.rdram.mem().write_u16(a, v);
}

fn wb(s: &mut State, a: u32, v: u8) {
    s.rdram.mem().write_u8(a, v);
}

fn wf(s: &mut State, a: u32, v: f32) {
    wr(s, a, v.to_bits());
}

fn rf(s: &State, a: u32) -> f32 {
    f32::from_bits(word(s, a))
}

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

fn save_fpr(w: &mut State, s: &State, a: u32, r: usize) {
    let v = s.ctx.fpr[r].u64;
    wr(w, a, (v >> 32) as u32);
    wr(w, a + 4, v as u32);
}

/// Hide: `func_800181BC(n, 2, -4, 0x10, 3)`; show: `(n, 2, 3, 0x10, 2)`;
/// the op is the stack argument at `[sp + 0x10]` of a frame of `frame`.
fn node_op(w: &mut State, frame: u32, n: u32, show: bool) {
    wr(w, SP_AT - frame + 0x10, if show { 2 } else { 3 });
    let v = if show { 3 } else { (-4i64) as u64 };
    call_c(w, frame, &[(A0, sext(n)), (A1, 2), (A2, v), (A3, 0x10)], imports::func_800181BC);
}

// ---- pools: "Toss" (id 0x546F7373) and "cMan" (0x634D616E) ----

const TOSS: u32 = 0x546F_7373;
const CMAN: u32 = 0x634D_616E;
const POOL_LIST: u32 = 0x8030_A000;
const POOL_DESCS: u32 = 0x8030_A100;
const POOL_ELEMS: u32 = 0x8030_B000;
/// func_8005F31C, a verified callback: `[elem + 0x14] += 1`, `[elem + 0x18]
/// = arg` (see indirect.rs).
const MARK: u32 = 0x8005_F31C;
const SIZE: u32 = 0x100;

/// Element `i` (0..4) of pool `k` (0: Toss, 1: cMan).
fn elem(k: u32, i: u32) -> u32 {
    POOL_ELEMS + 0x400 * k + SIZE * i
}

/// The two pools, each of four elements, the callbacks MARK or none;
/// element `i` of pool `k` flagged (bit 8 of `+6`) by `flagged[k][i]`.
fn registry(s: &mut State, seed: u64, callbacks: [u32; 2], flagged: [[bool; 4]; 2]) {
    s.randomise_memory(seed ^ 2, POOL_LIST, 0x200);
    s.randomise_memory(seed ^ 3, POOL_ELEMS, 0x800);
    let mut m = s.rdram.mem();
    m.write_u32(0x800A_2170, POOL_LIST);
    for (k, id) in [TOSS, CMAN].into_iter().enumerate() {
        let d = POOL_DESCS + 0x40 * k as u32;
        m.write_u32(POOL_LIST + 4 * k as u32, d);
        m.write_u32(d, id);
        m.write_u32(d + 8, 4);
        m.write_u32(d + 0xC, SIZE);
        m.write_u32(d + 0x10, elem(k as u32, 0));
        m.write_u32(d + 0x24, callbacks[k]);
        for i in 0..4u32 {
            let e = elem(k as u32, i);
            m.write_u32(e, id);
            let h = m.read_u16(e + 6);
            m.write_u16(e + 6, if flagged[k][i as usize] { h | 0x100 } else { h & !0x100 });
        }
    }
    m.write_u32(POOL_LIST + 8, 0);
}

fn flags() -> BoxedStrategy<[[bool; 4]; 2]> {
    prop::array::uniform2(prop::array::uniform4(any::<bool>())).boxed()
}

fn callbacks() -> BoxedStrategy<[u32; 2]> {
    prop::array::uniform2(prop_oneof![3 => Just(MARK), 1 => Just(0u32)]).boxed()
}

/// Nodes: `[n]` a type (0x3064 with `count` children at `[n + 0x18]`, or a
/// type without bit 14), the flag words `+4`/`+8` random.
const NODES: u32 = 0x8030_8000;

fn node(k: u32) -> u32 {
    NODES + 0x40 * k
}

fn nodes(s: &mut State, seed: u64, kinds: &[(bool, u32)]) {
    s.randomise_memory(seed ^ 5, NODES, 0x40 * kinds.len() as u32 + 0x200);
    for (k, &(tree, count)) in kinds.iter().enumerate() {
        let n = node(k as u32);
        wr(s, n, if tree { 0x3064 } else { 0x1234 });
        wr(s, n + 0x14, count);
        let kids = NODES + 0x1000 + 0x40 * k as u32;
        wr(s, n + 0x18, kids);
        for c in 0..count {
            // Each child points at a word, zero or not.
            wr(s, kids + 4 * c, NODES + 0x2000 + 0x10 * (4 * k as u32 + c));
        }
    }
}

// ---- func_8007AFE8: a Toss element's frame step ----

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// Times around 0 (both zeros, the smallest subnormals, negative), frame
    /// times of both signs, the node present or not, the element flagged or
    /// not.
    #[test]
    fn func_8007AFE8(seed: u64, t in prop_oneof![Just(0.0f32), Just(-0.0f32), Just(f32::from_bits(1)), Just(-f32::from_bits(1)), -2.0f32..2.0, 0.0f32..0.05],
                     dt in prop_oneof![0.0f64..0.05, Just(0.0f64), -0.05f64..0.0, any::<u64>().prop_map(f64::from_bits).prop_filter("not NaN", |x| !x.is_nan())],
                     i in 0u32..4, fl in flags(), cb in callbacks(), present: bool) {
        let mut s = state(seed);
        registry(&mut s, seed, cb, fl);
        nodes(&mut s, seed, &[(false, 0)]);
        let e = elem(0, i);
        wf(&mut s, e + 0x68, t);
        wr(&mut s, e + 0x78, if present { node(0) } else { 0 });
        s.rdram.mem().write_f64(FRAME_TIME, dt);
        s.ctx.gpr[A0] = sext(e);
        let mut w = s.clone();
        saves(&mut w, &s, 0x20, &[(0x1C, RA)]);
        wr(&mut w, SP_AT, e);
        if 0.0 < t {
            wf(&mut w, e + 0x68, (f64::from(t) - dt) as f32);
        } else {
            let n = word(&w, e + 0x78);
            if n != 0 {
                node_op(&mut w, 0x20, n, false);
            }
            call_c(&mut w, 0x20, &[(A0, sext(e))], imports::func_8003FD7C);
        }
        let after = run("func_8007AFE8", misc::func_8007AFE8, &s)?;
        same_memory(&after, &w)?;
    }
}

/// `t - dt` narrowed: a double difference whose f32 rounding differs from
/// subtracting a narrowed `dt` (found here), so a port that narrowed first
/// would differ.
#[test]
fn func_8007AFE8_narrowing() {
    let mut rng = difftest::Rng::new(0xAFE8);
    let mut found = 0;
    while found < 16 {
        let t = 0.5 + (rng.next_u32() >> 9) as f32 / (1u32 << 23) as f32;
        let dt = (rng.next_u64() >> 11) as f64 / (1u64 << 53) as f64 * 0.05;
        if (f64::from(t) - dt) as f32 == t - dt as f32 {
            continue;
        }
        found += 1;
        let mut s = state(found);
        registry(&mut s, found, [MARK, MARK], [[false; 4]; 2]);
        let e = elem(0, 1);
        wf(&mut s, e + 0x68, t);
        s.rdram.mem().write_f64(FRAME_TIME, dt);
        s.ctx.gpr[A0] = sext(e);
        let after = compare("func_8007AFE8", misc::func_8007AFE8, &s).unwrap_or_else(|d| panic!("{d}"));
        assert_eq!(rf(&after, e + 0x68), (f64::from(t) - dt) as f32);
    }
}

// ---- func_8007B25C: the Toss elements' messages ----

const TAGS: [u32; 5] = [0x416C_6F63, 0x4672_6565, 0x4C6F_6164, 0x5253_6574, 0x4D6F_646C];
const TABLE: u32 = 0x8030_9800;

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// Each tag (and "Modl", which this handler doesn't know), near misses,
    /// random words; table indices of both signs (the halfword is signed),
    /// table entries zero or a node.
    #[test]
    fn func_8007B25C(seed: u64, tag in prop_oneof![(0usize..5).prop_map(|k| TAGS[k]), (0usize..5, 1u32..256).prop_map(|(k, d)| TAGS[k] ^ d), any::<u32>()],
                     i in 0u32..4, fl in flags(), cb in callbacks(), h in -4i16..4, present: bool, arg: u32) {
        let mut s = state(seed);
        registry(&mut s, seed, cb, fl);
        nodes(&mut s, seed, &[(false, 0)]);
        let e = elem(0, i);
        wh(&mut s, e + 4, h as u16);
        wr(&mut s, 0x8011_C8E0, TABLE);
        s.randomise_memory(seed ^ 0x25C, TABLE - 0x10, 0x20);
        wr(&mut s, TABLE.wrapping_add((4 * i32::from(h)) as u32), if present { node(0) } else { 0 });
        let msg = 0x8030_9000u32;
        wr(&mut s, msg, tag);
        (s.ctx.gpr[A0], s.ctx.gpr[A1], s.ctx.gpr[A2]) = (sext(e), sext(msg), sext(arg));
        let mut w = s.clone();
        let fr = SP_AT - 0x80;
        saves(&mut w, &s, 0x80, &[(0x1C, RA)]);
        wr(&mut w, SP_AT + 8, arg);
        let v0 = match tag {
            0x416C_6F63 => {
                wr(&mut w, e + 0x60, 0);
                wr(&mut w, e + 0x64, 0);
                wr(&mut w, e + 0x68, 0);
                let n = word(&w, word(&w, 0x8011_C8E0).wrapping_add((4 * i32::from(h)) as u32));
                wr(&mut w, e + 0x78, n);
                wr(&mut w, fr + 0x24, n);
                if n != 0 {
                    node_op(&mut w, 0x80, n, false);
                }
                1
            }
            0x4672_6565 => {
                wr(&mut w, e + 0x78, 0);
                1
            }
            0x4C6F_6164 | 0x5253_6574 => {
                call_c(&mut w, 0x80, &[(A0, sext(e))], imports::func_8003FD7C);
                1
            }
            _ => 0,
        };
        let after = run("func_8007B25C", misc::func_8007B25C, &s)?;
        same_memory(&after, &w)?;
        prop_assert_eq!(after.ctx.gpr[V0], v0);
    }
}

// ---- func_8007B34C: starting a Toss element ----

const MTX: u32 = 0x8030_9400;

#[derive(Clone, Debug)]
struct Start {
    rgb: [u64; 3],
    a: u32,
    t: f32,
    w: u32,
    fl: [[bool; 4]; 2],
    cb: [u32; 2],
    tree: bool,
    count: u32,
    v0: u64,
}

fn start() -> BoxedStrategy<Start> {
    (
        (prop::array::uniform3(any::<u64>()), prop_oneof![Just(0x10u32), Just(0xFu32), 0u32..0x100, any::<u32>()], any::<f32>(), any::<u32>()),
        (flags(), callbacks(), any::<bool>(), 0u32..4, any::<u64>()),
    )
        .prop_map(|((rgb, a, t, w), (fl, cb, tree, count, v0))| Start { rgb, a, t, w, fl, cb, tree, count, v0 })
        .boxed()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// Alphas at and around 0x10 (signed: large words are negative), any
    /// colour registers (only the low bytes reach the element), the pool
    /// with a free element or not (or without a callback), node trees of
    /// either kind.
    #[test]
    fn func_8007B34C(seed: u64, st in start(), mtx in prop::collection::vec(any::<u32>(), 16), present: bool) {
        let mut s = state(seed);
        registry(&mut s, seed, st.cb, st.fl);
        nodes(&mut s, seed, &[(st.tree, st.count)]);
        for i in 0..4 {
            wr(&mut s, elem(0, i) + 0x78, if present { node(0) } else { 0 });
        }
        for (k, v) in mtx.iter().enumerate() {
            wr(&mut s, MTX + 4 * k as u32, *v);
        }
        wr(&mut s, SP_AT + 0x10, st.a);
        wf(&mut s, SP_AT + 0x14, st.t);
        wr(&mut s, SP_AT + 0x18, st.w);
        (s.ctx.gpr[A0], s.ctx.gpr[A1], s.ctx.gpr[A2], s.ctx.gpr[A3]) = (sext(MTX), st.rgb[0], st.rgb[1], st.rgb[2]);
        s.ctx.gpr[V0] = st.v0;
        let mut w = s.clone();
        let fr = SP_AT - 0x28;
        saves(&mut w, &s, 0x28, &[(0x1C, RA), (0x28, A0), (0x2C, A1), (0x30, A2), (0x34, A3)]);
        let mut v0 = st.v0;
        if !((st.a as i32) < 0x10) {
            let e = call_c(&mut w, 0x28, &[(A0, sext(TOSS))], imports::func_8003FBD4) as u32;
            if e == 0 {
                v0 = 0;
            } else {
                let n = word(&w, e + 0x78);
                wf(&mut w, e + 0x6C, st.t);
                wf(&mut w, e + 0x68, st.t);
                wr(&mut w, e + 0x64, st.w);
                for (k, r) in st.rgb.iter().enumerate() {
                    wb(&mut w, e + 0x70 + k as u32, *r as u8);
                }
                wb(&mut w, e + 0x73, st.a as u8);
                wr(&mut w, fr + 0x24, e);
                let first = call_c(&mut w, 0x28, &[(A0, sext(n))], imports::func_8000E8C4);
                wr(&mut w, e + 0x74, first as u32);
                call_c(&mut w, 0x28, &[(A0, sext(e + 0x20)), (A1, sext(MTX))], imports::func_800156DC);
                let n = word(&w, e + 0x78);
                if n != 0 {
                    node_op(&mut w, 0x28, n, true);
                }
                v0 = 1;
            }
        }
        let after = run("func_8007B34C", misc::func_8007B34C, &s)?;
        same_memory(&after, &w)?;
        prop_assert_eq!(after.ctx.gpr[V0], v0);
    }
}

// ---- func_8007B6CC / func_8007B744: object lists restarted ----

const LISTS: u32 = 0x8011_C8F0;
const LIST: u32 = 0x8030_2000;
const OBJS: u32 = 0x8030_0000;
const KEYS: u32 = 0x8030_3000;

fn list_model(s: &State, set: bool) -> State {
    let mut w = s.clone();
    let fr = SP_AT - 0x28;
    saves(&mut w, s, 0x28, &[(0x1C, S0), (0x24, RA), (0x20, S1)]);
    save_fpr(&mut w, s, fr + 0x10, 20);
    let i = s.ctx.gpr[A0] as u32;
    let mut cur = word(&w, LISTS.wrapping_add(i.wrapping_mul(4)));
    if word(&w, cur) == 0 {
        return w;
    }
    w.ctx.fpr[20].set_u32l(0);
    w.ctx.gpr[S1] = sext(0x1000_0000);
    loop {
        w.ctx.gpr[S0] = sext(cur);
        let o = word(&w, cur);
        let f = if set { imports::func_80006E50 } else { imports::func_80006E60 };
        call_c(&mut w, 0x28, &[(A0, sext(o)), (A1, sext(0x1000_0000))], f);
        let o = word(&w, cur);
        call_c(&mut w, 0x28, &[(A0, sext(o)), (A1, 0)], imports::func_80006E74);
        let next = word(&w, cur + 4);
        cur += 4;
        if next == 0 {
            break;
        }
    }
    w
}

fn list_state(seed: u64, i: u32, n: usize, keys: &[f32], flags: &[u32]) -> State {
    let mut s = state(seed);
    s.randomise_memory(seed ^ 0xB6C, OBJS, 0x800);
    wr(&mut s, LISTS + 4 * i, LIST);
    for k in 0..n {
        let o = OBJS + 0x200 * k as u32;
        wr(&mut s, LIST + 4 * k as u32, o);
        wr(&mut s, o + 0x100, flags[k]);
        wr(&mut s, o + 0x104, keys.len() as u32);
        wr(&mut s, o + 0x11C, KEYS);
    }
    wr(&mut s, LIST + 4 * n as u32, 0);
    for (j, k) in keys.iter().enumerate() {
        wf(&mut s, KEYS + 4 * j as u32, *k);
    }
    s.ctx.gpr[A0] = u64::from(i);
    s
}

fn keys() -> BoxedStrategy<Vec<f32>> {
    prop::collection::vec(prop_oneof![0.0f32..60.0, Just(0.0f32)], 2..6)
        .prop_map(|mut k| {
            k.sort_by(|p, q| p.partial_cmp(q).unwrap());
            k
        })
        .boxed()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    /// Lists of 0 to 3 objects with any flags, keys starting at 0 or later.
    #[test]
    fn func_8007B6CC(seed: u64, i in 0u32..6, n in 0usize..4, keys in keys(), flags in prop::collection::vec(any::<u32>(), 4)) {
        let s = list_state(seed, i, n, &keys, &flags);
        let want = list_model(&s, true);
        let after = run("func_8007B6CC", anim::func_8007B6CC, &s)?;
        same_memory(&after, &want)?;
    }

    #[test]
    fn func_8007B744(seed: u64, i in 0u32..6, n in 0usize..4, keys in keys(), flags in prop::collection::vec(any::<u32>(), 4)) {
        let s = list_state(seed, i, n, &keys, &flags);
        let want = list_model(&s, false);
        let after = run("func_8007B744", anim::func_8007B744, &s)?;
        same_memory(&after, &want)?;
    }
}

// ---- func_8007BDF4: the camera shake ----

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// Forces around 4.0 (the ulps beside it, both zeros, negative), the
    /// element flagged or not, the cMan pool with a callback or not.
    #[test]
    fn func_8007BDF4(seed: u64, force in prop_oneof![Just(4.0f32), Just(f32::from_bits(0x4080_0001)), Just(f32::from_bits(0x407F_FFFF)), Just(0.0f32), Just(-0.0f32), -10.0f32..10.0],
                     i in 0u32..4, fl in flags(), cb in callbacks(), word_c: u32) {
        let mut s = state(seed);
        registry(&mut s, seed, cb, fl);
        let e = elem(0, i);
        wf(&mut s, e + 0x10, force);
        wr(&mut s, e + 0xC, word_c);
        s.ctx.gpr[A0] = sext(e);
        let mut w = s.clone();
        let fr = SP_AT - 0x30;
        saves(&mut w, &s, 0x30, &[(0x14, RA)]);
        if 4.0 < force {
            wr(&mut w, fr + 0x20, 0x5368_616B);
            wr(&mut w, SP_AT, e);
            wr(&mut w, fr + 0x24, 0);
            wr(&mut w, fr + 0x28, 0);
            call_c(&mut w, 0x30, &[(A0, sext(CMAN)), (A1, sext(fr + 0x20))], imports::func_8003FA24);
            let c = word(&w, e + 0xC);
            wr(&mut w, e + 0xC, c & !1);
            call_c(&mut w, 0x30, &[(A0, sext(e))], imports::func_8003FD7C);
        }
        let after = run("func_8007BDF4", misc::func_8007BDF4, &s)?;
        same_memory(&after, &w)?;
    }
}
