//! Depth 3 at 0x80005F54..0x80009C0C (game::anim, misc): a rotation
//! track's value (slerp between axis-angle keys), freeing old audio DMA
//! buffers, a looping sound's request, a sound at a point (gain by
//! distance, pan by direction), the per-frame music and ambience step and
//! ambient sounds along a track. Recompiled C vs Rust with the callees as C
//! (the message-queue doubles under `osRecvMesg`, the osGetCount double
//! under the random number generator's seeding). The models replay the
//! callees' C on a copy of the state in the same order with the same
//! arguments (and the s registers and callee-saved FPRs the port holds),
//! adding the functions' own stores; whole RDRAM is compared.
//!
//! Thresholds that are ROM data constants are read from baserom.z64 at
//! test time (the data segment is loaded), perturbed in some cases, and
//! written equal to computed values for ties. Fused-multiply-add
//! separators are searched at test time.

// Tests are named after the functions (func_80005F54), capitals included.
#![allow(non_snake_case)]

use difftest::rom::baserom;
use difftest::{compare, hw, mq, State};
use game::imports;
use game::misc::{ENTRIES, RECORDS_170};
use game::recomp::{fpu, reg::*, RecompFn};
use game::{anim, misc};
use proptest::prelude::*;
use std::sync::atomic::{AtomicU32, Ordering};

/// Paths the models took (per model, by slot), for the coverage tests.
static HITS: [AtomicU32; 24] = [const { AtomicU32::new(0) }; 24];

fn hit(k: usize) {
    HITS[k].fetch_add(1, Ordering::Relaxed);
}

fn run(name: &str, port: RecompFn, s: &State) -> Result<State, TestCaseError> {
    compare(name, port, s).map_err(|d| TestCaseError::fail(d.to_string()))
}

fn word(s: &State, a: u32) -> u32 {
    s.rdram.as_words()[((a - 0x8000_0000) / 4) as usize]
}

fn half(s: &State, a: u32) -> u16 {
    let w = word(s, a & !3);
    if a & 2 == 0 {
        (w >> 16) as u16
    } else {
        w as u16
    }
}

fn byte(s: &State, a: u32) -> u8 {
    (word(s, a & !3) >> (8 * (3 - (a & 3)))) as u8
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
        // A non-canonical `ra` (garbage in the high half): the frame's
        // `sw`/`lw` gives back the sign-extended low word.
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

/// A data-segment word as the ROM has it.
fn rom_word(va: u32) -> u32 {
    let o = (va - 0x8000_0400 + 0x1000) as usize;
    u32::from_be_bytes(baserom()[o..o + 4].try_into().unwrap())
}

fn rom_f(va: u32) -> f32 {
    f32::from_bits(rom_word(va))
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

fn wd(s: &mut State, a: u32, v: f64) {
    s.rdram.mem().write_f64(a, v);
}

fn rf(s: &State, a: u32) -> f32 {
    f32::from_bits(word(s, a))
}

fn rd(s: &State, a: u32) -> f64 {
    f64::from_bits(u64::from(word(s, a)) << 32 | u64::from(word(s, a + 4)))
}

fn v3(s: &State, a: u32) -> [f32; 3] {
    [rf(s, a), rf(s, a + 4), rf(s, a + 8)]
}

fn put3(s: &mut State, a: u32, v: [f32; 3]) {
    for (k, x) in v.iter().enumerate() {
        wf(s, a + 4 * k as u32, *x);
    }
}

fn call_c(w: &mut State, frame: u32, args: &[(usize, u64)], f: RecompFn) -> u64 {
    for &(r, v) in args {
        w.ctx.gpr[r] = v;
    }
    w.ctx.gpr[SP] = sext(SP_AT - frame);
    w.run(f);
    w.ctx.gpr[V0]
}

/// A callee taking its float argument in `f12`.
fn call_f(w: &mut State, frame: u32, x: f32, args: &[(usize, u64)], f: RecompFn) {
    w.ctx.fpr[12].set_fl(x);
    call_c(w, frame, args, f);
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

fn ok(x: f32) -> Option<f32> {
    (!x.is_nan()).then_some(x)
}
fn mul(a: f32, b: f32) -> Option<f32> {
    Some(ok(a)? * ok(b)?)
}
fn add(a: f32, b: f32) -> Option<f32> {
    Some(ok(a)? + ok(b)?)
}
fn sub(a: f32, b: f32) -> Option<f32> {
    Some(ok(a)? - ok(b)?)
}
fn div(a: f32, b: f32) -> Option<f32> {
    Some(ok(a)? / ok(b)?)
}
fn okd(x: f64) -> Option<f64> {
    (!x.is_nan()).then_some(x)
}
/// Finite and small enough that the callees' products stay finite.
fn tame(x: f32) -> Option<f32> {
    (x.abs() <= 1.0e6).then_some(x)
}

fn fin() -> BoxedStrategy<f32> {
    prop_oneof![
        4 => -100.0f32..100.0,
        3 => -1.0f32..1.0,
        2 => (-4i32..=4).prop_map(|n| n as f32),
        1 => Just(-0.0f32),
        1 => (1u32..0x0080_0000).prop_map(f32::from_bits),
    ]
    .boxed()
}

fn bits(x: f32) -> u64 {
    sext(x.to_bits())
}

// ---- func_80005F54: a rotation track's value ----

const OBJ: u32 = 0x8030_0000;
const KEYS: u32 = 0x8030_0200;
const VALS: u32 = 0x8030_0400;
const VALS2: u32 = 0x8030_0600;
const TOUT: u32 = 0x8030_0800;

#[derive(Clone, Debug)]
struct Track {
    keys: Vec<f32>,
    vals: Vec<[u32; 4]>,
    i: usize,
    x: f32,
}

fn record() -> BoxedStrategy<[u32; 4]> {
    prop_oneof![
        6 => (prop::array::uniform3(fin()), prop_oneof![-720.0f32..720.0, Just(0.0f32), Just(180.0f32), Just(-0.0f32), fin()])
            .prop_map(|(a, g)| [a[0].to_bits(), a[1].to_bits(), a[2].to_bits(), g.to_bits()]),
        1 => any::<[u32; 4]>(),
    ]
    .boxed()
}

fn track() -> BoxedStrategy<Track> {
    (prop::collection::vec(prop_oneof![4 => 0.0f32..100.0, 1 => (0i32..8).prop_map(|n| n as f32)], 2..6), prop::collection::vec(record(), 6), any::<prop::sample::Index>(), 0u8..12, 0.0f32..1.0, fin())
        .prop_map(|(mut keys, vals, idx, mode, u, r)| {
            keys.sort_by(|p, q| p.partial_cmp(q).unwrap());
            let i = idx.index(keys.len() - 1);
            let (a, b) = (keys[i], keys[i + 1]);
            let x = match mode {
                0 => a,
                1 => b,
                2 | 3 | 4 => a + (b - a) * u,
                5 => a - 1.0 - u,
                6 => b + 1.0 + u,
                7 => f32::from_bits(b.to_bits() + 1),
                8 => {
                    keys[i] = f32::NAN;
                    b + 1.0
                }
                9 => {
                    keys[i + 1] = f32::NAN;
                    a - u
                }
                10 => {
                    keys[i] = -0.0;
                    0.0
                }
                _ => r,
            };
            Track { keys, vals, i, x }
        })
        .boxed()
}

fn put_track(s: &mut State, t: &Track, out: u32) {
    wr(s, OBJ + 0x11C, KEYS);
    wr(s, OBJ + 0x120, VALS);
    for (k, x) in t.keys.iter().enumerate() {
        wf(s, KEYS + 4 * k as u32, *x);
    }
    for (k, v) in t.vals.iter().enumerate() {
        for j in 0..4 {
            wr(s, VALS + 16 * k as u32 + 4 * j as u32, v[j]);
        }
    }
    (s.ctx.gpr[A0], s.ctx.gpr[A1], s.ctx.gpr[A2], s.ctx.gpr[A3]) = (sext(out), sext(OBJ), bits(t.x), t.i as u64);
}

/// The C's stores for func_80005F54 on a copy of `s`, None outside the
/// domain.
fn track_model(s: &State) -> Option<State> {
    let mut w = s.clone();
    let fr = SP_AT - 0x78;
    saves(&mut w, s, 0x78, &[(0x1C, RA), (0x18, S1), (0x14, S0)]);
    let (out, o) = (s.ctx.gpr[A0] as u32, s.ctx.gpr[A1] as u32);
    let x = f32::from_bits(s.ctx.gpr[A2] as u32);
    let i = s.ctx.gpr[A3] as u32;
    let k = word(&w, o + 0x11C);
    let ki1 = rf(&w, k.wrapping_add(4 * i + 4));
    // Word j of a record copy: `[o + 0x120]` re-read each time.
    let copy = |w: &mut State, off: u32, dst: u32| {
        for j in 0..4 {
            let v = word(w, o + 0x120);
            let src = v.wrapping_add(16 * i).wrapping_add(off + 4 * j);
            let x = word(w, src);
            wr(w, dst + 4 * j, x);
        }
    };
    if ki1 < x {
        hit(0);
        copy(&mut w, 0x10, out);
        return Some(w);
    }
    let ki = rf(&w, k.wrapping_add(4 * i));
    if x <= ki {
        hit(1);
        copy(&mut w, 0, out);
        return Some(w);
    }
    sub(x, ki)?;
    sub(ki1, ki)?;
    (w.ctx.gpr[S0], w.ctx.gpr[S1]) = (sext(o), sext(out));
    wr(&mut w, fr + 0x84, i);
    call_c(&mut w, 0x78, &[(A0, sext(o)), (A1, bits(x)), (A2, s.ctx.gpr[A3])], imports::func_80005CAC);
    let t = ok(w.ctx.fpr[0].fl())?;
    wf(&mut w, fr + 0x54, t);
    copy(&mut w, 0, fr + 0x68);
    copy(&mut w, 0x10, fr + 0x58);
    for a in [fr + 0x68, fr + 0x58] {
        for j in 0..4 {
            tame(ok(rf(&w, a + 4 * j))?)?;
        }
    }
    call_c(&mut w, 0x78, &[(A0, sext(fr + 0x44)), (A1, sext(fr + 0x68))], imports::func_80082B38);
    w.ctx.gpr[S0] = sext(fr + 0x34);
    call_c(&mut w, 0x78, &[(A0, sext(fr + 0x34)), (A1, sext(fr + 0x58))], imports::func_80082B38);
    call_c(&mut w, 0x78, &[(A0, sext(fr + 0x44)), (A1, sext(fr + 0x34)), (A2, sext(t.to_bits())), (A3, sext(fr + 0x24))], imports::func_800827E0);
    for j in 0..4 {
        ok(rf(&w, fr + 0x24 + 4 * j))?;
    }
    call_c(&mut w, 0x78, &[(A0, sext(out)), (A1, sext(fr + 0x24))], imports::func_800829F4);
    hit(2);
    Some(w)
}

fn track_case(seed: u64, t: &Track) -> Result<(), TestCaseError> {
    let mut s = state(seed);
    s.randomise_memory(seed ^ 0x5F54, TOUT, 0x10);
    put_track(&mut s, t, TOUT);
    let want = track_model(&s);
    prop_assume!(want.is_some());
    let after = run("func_80005F54", anim::func_80005F54, &s)?;
    same_memory(&after, &want.unwrap())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(768))]

    /// Keys around `x` (equal to either key, between, outside, one ulp
    /// past), NaN keys on the copy paths, `-0.0` against `+0.0`; records of
    /// any bits on the copy paths.
    #[test]
    fn func_80005F54(seed: u64, t in track()) {
        track_case(seed, &t)?;
    }
}

/// `out` over the values pointer `[o + 0x120]` (word `j` of the copy lands
/// on it): the following words come from the record's word `j` as a new
/// values array, since the pointer is re-read for each word.
#[test]
fn func_80005F54_aliased() {
    for (n, j) in (0..4u32).flat_map(|j| [(0usize, j), (1, j)]) {
        let t = Track { keys: vec![1.0, 2.0, 3.0], vals: vec![[0; 4]; 3], i: 1, x: if n == 0 { 5.0 } else { 0.5 } };
        let mut s = state(0xA1 + u64::from(j));
        let out = OBJ + 0x120 - 4 * j;
        put_track(&mut s, &t, out);
        // The record copied: v[2] for x past the keys, v[1] below them.
        let rec = VALS + 16 * if n == 0 { 2 } else { 1 };
        wr(&mut s, rec + 4 * j, VALS2);
        for k in 0..0x40 {
            wr(&mut s, VALS2 + 4 * k, 0x1000 + k);
        }
        let want = track_model(&s).unwrap();
        let after = compare("func_80005F54", anim::func_80005F54, &s).unwrap_or_else(|e| panic!("{e}"));
        same_memory(&after, &want).unwrap();
        if j < 3 {
            // The words after j come from VALS2.
            assert_eq!(word(&after, out + 4 * j + 4) & 0xFFFF_F000, 0x1000);
        }
    }
}

// ---- func_80007728: old audio DMA buffers freed ----

const DMA_Q: u32 = 0x800B_0498;
const TAIL: u32 = 0x800A_7BB0;
const MSGS: u32 = 0x8030_1000;
const USED: u32 = 0x800A_FAC0;
const FREE: u32 = 0x800A_FAC4;
const FRAMES: u32 = 0x800A_FE88;
const NODES: u32 = 0x8030_2000;
const DUMMY: u32 = 0x8030_2400;

#[derive(Clone, Debug)]
struct Dma {
    n: i64,
    count: u32,
    valid: u32,
    first: u32,
    msgs: [u32; 8],
    /// The used list's nodes (indices into NODES) in order, each with its
    /// last-frame choice.
    used: Vec<(usize, u8, u32)>,
    free: usize,
    frame: u32,
    head_prev: bool,
    status: u32,
}

fn dma() -> BoxedStrategy<Dma> {
    (
        (prop_oneof![Just(0i64), Just(-1i64), Just(-3i64), 1i64..6, 6i64..12], 1u32..9, any::<(u32, u32)>(), any::<[u32; 8]>()),
        (Just((0..8usize).collect::<Vec<_>>()).prop_shuffle(), 0usize..8, prop::collection::vec((0u8..6, any::<u32>()), 8)),
        (0usize..3, prop_oneof![Just(0u32), Just(1u32), Just(u32::MAX), any::<u32>()], any::<bool>(), any::<u32>()),
    )
        .prop_map(|((n, count, (v, f), msgs), (order, k, lasts), (free, frame, head_prev, status))| Dma {
            n,
            count,
            valid: v % (count + 1),
            first: f % count,
            msgs,
            used: order[..k].iter().zip(lasts).map(|(&i, (c, r))| (i, c, r)).collect(),
            free,
            frame,
            head_prev,
            status,
        })
        .boxed()
}

fn node(k: usize) -> u32 {
    NODES + 0x20 * k as u32
}

fn dma_state(seed: u64, d: &Dma) -> State {
    let mut s = state(seed);
    s.randomise_memory(seed ^ 0x7728, NODES, 0x500);
    wr(&mut s, DMA_Q, TAIL);
    wr(&mut s, DMA_Q + 4, TAIL);
    wr(&mut s, DMA_Q + 8, d.valid);
    wr(&mut s, DMA_Q + 0xC, d.first);
    wr(&mut s, DMA_Q + 0x10, d.count);
    wr(&mut s, DMA_Q + 0x14, MSGS);
    for (k, m) in d.msgs.iter().enumerate() {
        wr(&mut s, MSGS + 4 * k as u32, *m);
    }
    wr(&mut s, TAIL, 0);
    s.ctx.status_reg = d.status;
    wr(&mut s, FRAMES, d.frame);
    // The used list, doubly linked.
    let n = d.used.len();
    wr(&mut s, USED, if n == 0 { 0 } else { node(d.used[0].0) });
    for (j, &(k, c, r)) in d.used.iter().enumerate() {
        let next = if j + 1 < n { node(d.used[j + 1].0) } else { 0 };
        let prev = if j > 0 { node(d.used[j - 1].0) } else if d.head_prev { DUMMY } else { 0 };
        wr(&mut s, node(k), next);
        wr(&mut s, node(k) + 4, prev);
        // last + 1 against the frame count: equal, one below, two below,
        // the wrap at 0xFFFFFFFF, above, any.
        let last = match c {
            0 => d.frame.wrapping_sub(1),
            1 => d.frame.wrapping_sub(2),
            2 => d.frame.wrapping_sub(3),
            3 => u32::MAX,
            4 => d.frame,
            _ => r,
        };
        wr(&mut s, node(k) + 0xC, last);
    }
    // The free list: none, or one or two nodes of their own.
    wr(&mut s, FREE, if d.free == 0 { 0 } else { node(8) });
    if d.free > 0 {
        wr(&mut s, node(8), if d.free == 2 { node(9) } else { 0 });
        wr(&mut s, node(8) + 4, 0);
        wr(&mut s, node(9), 0);
        wr(&mut s, node(9) + 4, node(8));
    }
    s.ctx.gpr[A0] = d.n as u64;
    s
}

fn dma_model(s: &State) -> State {
    let mut w = s.clone();
    let fr = SP_AT - 0x48;
    saves(&mut w, s, 0x48, &[(0x28, S4), (0x18, S0), (0x2C, RA), (0x24, S3), (0x20, S2), (0x1C, S1)]);
    let n = s.ctx.gpr[A0];
    w.ctx.gpr[S4] = n;
    if (n as i64) > 0 {
        (w.ctx.gpr[S1], w.ctx.gpr[S2]) = (sext(DMA_Q), sext(fr + 0x40));
        let mut k = 0u64;
        loop {
            w.ctx.gpr[S0] = k;
            call_c(&mut w, 0x48, &[(A0, sext(DMA_Q)), (A1, sext(fr + 0x40)), (A2, 0)], imports::func_80087E80);
            k = sext((k as u32).wrapping_add(1));
            if k == n {
                break;
            }
        }
    }
    (w.ctx.gpr[S2], w.ctx.gpr[S3]) = (sext(USED), sext(FRAMES));
    let mut cur = word(&w, USED);
    while cur != 0 {
        let next = word(&w, cur);
        (w.ctx.gpr[S0], w.ctx.gpr[S1]) = (sext(cur), sext(next));
        if word(&w, cur + 0xC).wrapping_add(1) < word(&w, FRAMES) {
            if word(&w, USED) == cur {
                wr(&mut w, USED, next);
            }
            call_c(&mut w, 0x48, &[(A0, sext(cur))], imports::func_80088020);
            let free = word(&w, FREE);
            if free == 0 {
                wr(&mut w, FREE, cur);
                wr(&mut w, cur, 0);
                wr(&mut w, cur + 4, 0);
            } else {
                call_c(&mut w, 0x48, &[(A0, sext(cur)), (A1, sext(free))], imports::func_80088050);
            }
        }
        cur = next;
    }
    w
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// Receive counts around 0 (negative: none), queues empty, partial and
    /// full; used lists of 0 to 7 nodes with last frames equal, one and two
    /// below the count (unsigned, and the wrap at 0xFFFFFFFF), an empty or
    /// non-empty free list, a head with or without a `prev`.
    #[test]
    fn func_80007728(seed: u64, d in dma()) {
        let _mq = mq::install();
        let s = dma_state(seed, &d);
        let want = dma_model(&s);
        let after = run("func_80007728", misc::func_80007728, &s)?;
        same_memory(&after, &want)?;
    }
}

// ---- func_80008548: a looping sound's request ----

const LOOP_OFF: u32 = 0x8009_A2C4;
const LOOP_ID: u32 = 0x8009_AC7C;
const LOOP_V: u32 = 0x8009_AC80;
const LOOP_K: u32 = 0x8009_AC84;
const F054: u32 = 0x800A_26F4;
const F060: u32 = 0x800D_7740;

#[derive(Clone, Debug)]
struct Loop {
    off: u32,
    id: u32,
    v: u32,
    k: f32,
    on: u32,
    f: f32,
}

fn looping() -> BoxedStrategy<Loop> {
    (
        prop_oneof![3 => Just(0u32), 1 => any::<u32>()],
        prop_oneof![2 => 0u32..0x40, 1 => Just(0x8000_0000u32), 1 => Just(u32::MAX), 1 => any::<u32>()],
        prop_oneof![2 => 0u32..200, 1 => 0x0100_0000u32..0x0100_0100, 1 => Just(0x7FFF_FFFFu32), 1 => any::<u32>()],
        prop_oneof![3 => fin(), 1 => Just(f32::INFINITY), 1 => Just(0.0f32), 1 => 1e3f32..1e9],
        prop_oneof![Just(0u32), any::<u32>()],
        prop_oneof![3 => fin(), 1 => Just(-1.0f32), 1 => Just(0.0f32), 1 => Just(f32::INFINITY)],
    )
        .prop_map(|(off, id, v, k, on, f)| Loop { off, id, v, k, on, f })
        .boxed()
}

fn loop_model(s: &State) -> Option<State> {
    let mut w = s.clone();
    let fr = SP_AT - 0x28;
    saves(&mut w, s, 0x28, &[(0x1C, RA)]);
    if word(&w, LOOP_OFF) != 0 || (word(&w, LOOP_ID) as i32) < 0 {
        return Some(w);
    }
    let x = mul(fpu::cvt_s_w(word(&w, LOOP_V), fpu::NEAREST), rf(&w, LOOP_K))?;
    let mut v = fpu::trunc_w_s(x);
    wr(&mut w, fr + 0x20, v);
    if word(&w, F054) != 0 {
        let q = div(fpu::cvt_s_w(v, fpu::NEAREST), add(rf(&w, F060), 1.0)?)?;
        v = fpu::trunc_w_s(q);
    }
    wr(&mut w, fr + 0x10, 1);
    let vol = fpu::cvt_s_w(v, fpu::NEAREST);
    let id = sext(word(&w, LOOP_ID));
    call_c(&mut w, 0x28, &[(A0, id), (A1, 7), (A2, sext(0x3E80_0000)), (A3, bits(vol))], imports::func_80008B68);
    Some(w)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// Off or on, ids of each sign, counts past 2^24 (rounded conversions),
    /// scales of 0 and infinity (the product truncated to 0x80000000), the
    /// divisor `f + 1` at 0 (an infinite or NaN quotient, truncated).
    #[test]
    fn func_80008548(seed: u64, l in looping()) {
        let mut s = state(seed);
        wr(&mut s, LOOP_OFF, l.off);
        wr(&mut s, LOOP_ID, l.id);
        wr(&mut s, LOOP_V, l.v);
        wf(&mut s, LOOP_K, l.k);
        wr(&mut s, F054, l.on);
        wf(&mut s, F060, l.f);
        let want = loop_model(&s);
        prop_assume!(want.is_some());
        let after = run("func_80008548", misc::func_80008548, &s)?;
        same_memory(&after, &want.unwrap())?;
    }
}

// ---- func_80008C58: a sound at a point ----

const K_R: u32 = 0x8009_AD0C;
const K_RN: u32 = 0x8009_AD08;
const K_D0: u32 = 0x800A_81E8;
const K_E: u32 = 0x800A_81F0;
const K_D1: u32 = 0x800A_81F8;
const PAN_FLAGS: u32 = 0x800D_697C;
const ENTRY_BASE: u32 = 0x8030_6000;
const PT: u32 = 0x8030_5100;
/// func_80008760's stereo flag: with bit 0 clear it overwrites the pan
/// halfword in the caller's frame with 0x40 (its QUIRK), hiding the pan.
const STEREO: u32 = 0x8011_3688;

#[derive(Clone, Debug)]
struct Point {
    m: [f32; 16],
    dir: [f32; 3],
    u: f32,
    sel: bool,
    vol: f32,
    pitch: f32,
    id: u64,
    a1: u64,
    keep: u32,
    flags: u32,
    cmode: u8,
    rand: [f32; 4],
}

fn point() -> BoxedStrategy<Point> {
    (
        (prop::array::uniform16(fin()), prop::array::uniform3(fin()), prop_oneof![3 => 0.0f32..1.6, 1 => Just(0.0f32), 1 => 0.9f32..1.1], prop::bool::weighted(0.85)),
        (prop_oneof![3 => fin(), 1 => Just(0.0f32), 1 => Just(-0.0f32), 1 => 0.0f32..2.0], fin(), prop_oneof![0u64..0x40, any::<u32>().prop_map(sext)], any::<u64>(), prop_oneof![Just(0u32), Just(1u32), any::<u32>()]),
        (prop_oneof![Just(8u32), Just(0u32), any::<u32>()], 0u8..9, prop::array::uniform4(fin())),
    )
        .prop_map(|((m, dir, u, sel), (vol, pitch, id, a1, keep), (flags, cmode, rand))| Point { m, dir, u, sel, vol, pitch, id, a1, keep, flags, cmode, rand })
        .boxed()
}

fn point_state(seed: u64, pt: &Point) -> State {
    let mut s = state(seed);
    s.randomise_memory(seed ^ 0x8C58, ENTRY_BASE, 0x100);
    wr(&mut s, ENTRIES, ENTRY_BASE);
    for (i, x) in pt.m.iter().enumerate() {
        wf(&mut s, ENTRY_BASE + 0x14 + 4 * i as u32, *x);
    }
    wr(&mut s, RECORDS_170 + 0x170, u32::from(pt.sel));
    wr(&mut s, RECORDS_170 + 0x170 + 4, 0);
    wr(&mut s, RECORDS_170 + 0x2E0, 0);
    let r = pt.rand;
    match pt.cmode {
        3 => {
            // Both radii random (positive), r below R.
            let (a, b) = (r[0].abs() * 10.0 + 1.0, r[1].abs() * 10.0);
            wf(&mut s, K_R, a.max(b));
            wf(&mut s, K_RN, a.min(b));
        }
        4 => {
            // A negative R: `R * R` still bounds L, the gain exceeds 1.
            wf(&mut s, K_R, -(r[0].abs() * 10.0 + 20.0));
            wf(&mut s, K_RN, r[1].abs());
        }
        5 => wd(&mut s, K_D0, f64::from(r[2]) / 50.0),
        6 => wf(&mut s, K_E, r[3] / 10.0),
        7 => wd(&mut s, K_D1, f64::from(r[3]) / 10.0),
        8 => {
            wf(&mut s, K_E, 1.0e6);
            wd(&mut s, K_D1, 1.0e6);
        }
        _ => {}
    }
    wr(&mut s, PAN_FLAGS, pt.flags);
    // Stereo in most cases (the pan stays visible), mono in some.
    wr(&mut s, STEREO, if pt.keep % 4 == 3 { 0 } else { 1 });
    // p around the listener, at `u` times the outer radius along `dir`.
    let c = if pt.sel { [pt.m[12], pt.m[13], pt.m[14]] } else { [0.0; 3] };
    let big = rf(&s, K_R).abs().max(rf(&s, K_RN).abs());
    let p = [0, 1, 2].map(|k| c[k] + pt.dir[k] / 100.0 * big * pt.u);
    put3(&mut s, PT, p);
    wr(&mut s, SP_AT + 0x10, PT);
    wr(&mut s, SP_AT + 0x14, pt.keep);
    (s.ctx.gpr[A0], s.ctx.gpr[A1], s.ctx.gpr[A2], s.ctx.gpr[A3]) = (pt.id, pt.a1, bits(pt.pitch), bits(pt.vol));
    s
}

/// What the model saw: the gain, `q` before normalising, the cross
/// product, the sign test's sum and the pan offset.
#[derive(Clone, Debug, Default)]
struct Seen {
    g: Option<f32>,
    q: Option<[f32; 3]>,
    x: Option<[f32; 3]>,
    s: Option<f32>,
    a: Option<f32>,
    v: Option<f32>,
}

/// `x.z*n.z + (x.x*n.x + x.y*n.y)`, or with product `fused` (1: x, 2: y,
/// 3: z) fused into its add.
fn side(x: [f32; 3], n: [f32; 3], fused: u8) -> f32 {
    let (px, py, pz) = (x[0] * n[0], x[1] * n[1], n[2] * x[2]);
    let h = match fused {
        1 => x[0].mul_add(n[0], py),
        2 => x[1].mul_add(n[1], px),
        _ => px + py,
    };
    if fused == 3 {
        n[2].mul_add(x[2], h)
    } else {
        pz + h
    }
}

fn point_model(s: &State) -> Option<(State, Seen)> {
    let mut w = s.clone();
    let mut seen = Seen::default();
    let fr = SP_AT - 0xC0;
    saves(&mut w, s, 0xC0, &[(0x1C, RA), (0xC0, A0), (0xC4, A1), (0xC8, A2), (0xCC, A3)]);
    let p = word(&w, SP_AT + 0x10);
    let pv = v3(&w, p);
    // The callee's distance (record 1 only).
    if word(&w, RECORDS_170 + 0x170) & 1 != 0 {
        let e = word(&w, ENTRIES) + 0x7C * word(&w, RECORDS_170 + 0x170 + 4);
        let q = v3(&w, e + 0x44);
        let d = [sub(pv[0], q[0])?, sub(pv[1], q[1])?, sub(pv[2], q[2])?];
        add(mul(d[2], d[2])?, add(mul(d[0], d[0])?, mul(d[1], d[1])?)?)?;
    }
    call_c(&mut w, 0xC0, &[(A0, sext(fr + 0x80)), (A1, sext(p))], imports::func_8000B98C);
    for k in 0..16 {
        tame(ok(rf(&w, fr + 0x80 + 4 * k))?)?;
    }
    call_c(&mut w, 0xC0, &[(A0, sext(fr + 0x70)), (A1, sext(fr + 0xA0)), (A2, sext(fr + 0xB0))], imports::func_80017AC0);
    let c = v3(&w, fr + 0xB0);
    let d = [sub(pv[0], c[0])?, sub(pv[1], c[1])?, sub(pv[2], c[2])?];
    put3(&mut w, fr + 0x64, d);
    let l = add(mul(d[2], d[2])?, add(mul(d[0], d[0])?, mul(d[1], d[1])?)?)?;
    let big = rf(&w, K_R);
    if mul(big, big)? <= l {
        return Some((w, seen));
    }
    let small = rf(&w, K_RN);
    let g = if l <= mul(small, small)? {
        1.0
    } else {
        let q = ok(div(sub(l.sqrt(), small)?, sub(big, small)?)?)?;
        let g = (1.0 - f64::from(q)) as f32;
        wf(&mut w, fr + 0x40, g);
        seen.g = Some(g);
        if f64::from(g) < rd(&w, K_D0) {
            return Some((w, seen));
        }
        if 1.0 < f64::from(g) {
            1.0
        } else {
            g
        }
    };
    wf(&mut w, fr + 0x40, g);
    let a = if word(&w, PAN_FLAGS) & 8 == 0 {
        0.0
    } else {
        for k in 0..4 {
            ok(rf(&w, fr + 0x70 + 4 * k))?;
        }
        call_c(&mut w, 0xC0, &[(A0, sext(fr + 0x70)), (A1, sext(p)), (A2, sext(fr + 0x58))], imports::func_800819A4);
        let o = v3(&w, fr + 0x58);
        let q = [sub(o[0], c[0])?, sub(o[1], c[1])?, sub(o[2], c[2])?];
        put3(&mut w, fr + 0x58, q);
        seen.q = Some(q);
        let (e, d1) = (rf(&w, K_E), rd(&w, K_D1));
        if q[0] < e && -q[0] < e && f64::from(q[1]) < d1 && f64::from(-q[1]) < d1 {
            0.0
        } else {
            call_c(&mut w, 0xC0, &[(A0, sext(fr + 0x58))], imports::func_800154D0);
            call_c(&mut w, 0xC0, &[(A0, sext(fr + 0x4C)), (A1, sext(fr + 0x58)), (A2, sext(fr + 0x90))], imports::func_80015538);
            let x = v3(&w, fr + 0x4C);
            for v in x {
                tame(ok(v)?)?;
            }
            call_c(&mut w, 0xC0, &[(A0, sext(fr + 0x4C))], imports::func_800153C0);
            let len = w.ctx.fpr[0].fl();
            let n = v3(&w, fr + 0xA0);
            let sd = add(mul(n[2], x[2])?, add(mul(x[0], n[0])?, mul(x[1], n[1])?)?)?;
            seen.x = Some(x);
            seen.s = Some(sd);
            if sd < 0.0 {
                -ok(len)?
            } else {
                len
            }
        }
    };
    seen.a = Some(a);
    let v = mul(g, f32::from_bits(word(&w, fr + 0xCC)))?;
    seen.v = Some(v);
    if !(0.0 < v) {
        return Some((w, seen));
    }
    let pan = fpu::trunc_w_s(add(mul(a, 45.0)?, 64.0)?);
    let keep = word(&w, SP_AT + 0x14);
    wr(&mut w, fr + 0x14, keep);
    wr(&mut w, fr + 0x10, pan);
    // func_80008760's domain: the volume chain and the pitch finite.
    tame(f32::from_bits(word(&w, fr + 0xC8)))?;
    tame(v)?;
    let a1 = half(&w, fr + 0xC6) as i16 as i64 as u64;
    let (a0, a2) = (sext(word(&w, fr + 0xC0)), sext(word(&w, fr + 0xC8)));
    call_c(&mut w, 0xC0, &[(A0, a0), (A1, a1), (A2, a2), (A3, bits(v))], imports::func_80008760);
    Some((w, seen))
}

fn point_check(s: &State) -> Result<Option<Seen>, TestCaseError> {
    let Some((want, seen)) = point_model(s) else { return Ok(None) };
    let after = run("func_80008C58", misc::func_80008C58, s)?;
    same_memory(&after, &want)?;
    Ok(Some(seen))
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1024))]

    /// The point inside, between and outside the two radii (ROM radii,
    /// random ones, a negative outer radius for gains above 1), the
    /// identity matrix (nothing selected), the pan flag on and off, random
    /// gain floors and centring thresholds.
    #[test]
    fn func_80008C58(seed: u64, pt in point()) {
        let s = point_state(seed, &pt);
        let seen = point_check(&s)?;
        prop_assume!(seen.is_some());
    }
}

/// A listener with rows `r1`, `r2` at `c` (row 0 `(1, 0, 0)`, `[3][3] = 1`),
/// the point `p`, the pan flag on, volume and pitch 1, ROM constants.
fn geo(seed: u64, c: [f32; 3], r1: [f32; 3], r2: [f32; 3], p: [f32; 3]) -> State {
    let mut m = [0.0f32; 16];
    m[0] = 1.0;
    m[4..7].copy_from_slice(&r1);
    m[8..11].copy_from_slice(&r2);
    m[12..15].copy_from_slice(&c);
    m[15] = 1.0;
    let pt = Point { m, dir: [0.0; 3], u: 0.0, sel: true, vol: 1.0, pitch: 1.0, id: 3, a1: 5, keep: 1, flags: 8, cmode: 0, rand: [0.0; 4] };
    let mut s = point_state(seed, &pt);
    put3(&mut s, PT, p);
    s
}

fn must(s: &State) -> Seen {
    match point_check(s) {
        Ok(Some(seen)) => seen,
        Ok(None) => panic!("outside the domain"),
        Err(e) => panic!("{e}"),
    }
}

/// The midpoint of the two radii (a gain strictly between 0 and 1).
fn mid_radius() -> f32 {
    (rom_f(K_R) + rom_f(K_RN)) / 2.0
}

/// Every path of func_80008C58 is reached by the random cases.
#[test]
fn func_80008C58_coverage() {
    use proptest::strategy::ValueTree;
    let mut runner = proptest::test_runner::TestRunner::deterministic();
    let mut hits = [0u32; 8];
    for k in 0..1500u64 {
        let pt = point().new_tree(&mut runner).unwrap().current();
        let s = point_state(k, &pt);
        let Some((_, seen)) = point_model(&s) else { continue };
        hits[0] += u32::from(seen.g.is_none() && seen.a.is_none());
        hits[1] += u32::from(seen.g.is_some());
        hits[2] += u32::from(seen.g.is_some_and(|g| g > 1.0));
        hits[3] += u32::from(seen.q.is_some() && seen.x.is_none());
        hits[4] += u32::from(seen.s.is_some_and(|x| x < 0.0));
        hits[5] += u32::from(seen.s.is_some_and(|x| x >= 0.0));
        hits[6] += u32::from(seen.a.is_some() && seen.q.is_none());
        hits[7] += u32::from(seen.v.is_some_and(|v| v > 0.0));
    }
    eprintln!("func_80008C58 paths: {hits:?}");
    assert!(hits.iter().all(|&h| h > 5), "{hits:?}");
}

/// Ties: `R*R <= L` and `L <= r*r` at equality (`d = (R, 0, 0)`, `(r, 0,
/// 0)`), the gain floor written as `f64(g)`, the centring thresholds as
/// `|q.x|` and `f64(|q.y|)`, and the side test at `s = +-0` with a nonzero
/// length (`r1 = r2 = (1, 0, 0)`).
#[test]
fn func_80008C58_cases() {
    let (big, small) = (rom_f(K_R), rom_f(K_RN));
    let (c, r1, r2) = ([0.0, 5.0, -3.0], [0.3, 0.8, 0.1], [0.6, -0.2, 0.7]);
    for (k, x) in [big, small, f32::from_bits(big.to_bits() - 1), f32::from_bits(small.to_bits() + 1)].into_iter().enumerate() {
        let s = geo(k as u64, c, r1, r2, [x, 5.0, -3.0]);
        must(&s);
    }
    // The gain floor at g and one ulp either side.
    let s = geo(10, c, r1, r2, [mid_radius(), 5.5, -2.0]);
    let g = must(&s).g.expect("sqrt path");
    for d in [f64::from(g), f64::from_bits(f64::from(g).to_bits() + 1), f64::from_bits(f64::from(g).to_bits() - 1)] {
        let mut t = s.clone();
        wd(&mut t, K_D0, d);
        must(&t);
    }
    // Centring: e = |q.x| (D1 huge), D1 = f64(|q.y|) (e huge).
    for (k, p) in [[mid_radius(), 7.0, -1.0], [-mid_radius(), 3.0, -4.0], [1.0, 5.0 + mid_radius(), -3.0], [1.0, 5.0 - mid_radius(), -3.0]].into_iter().enumerate() {
        let s = geo(20 + k as u64, c, r1, [0.0, 0.0, 1.0], p);
        let q = must(&s).q.expect("pan path");
        for e in [q[0], -q[0]] {
            let mut t = s.clone();
            wf(&mut t, K_E, e);
            wd(&mut t, K_D1, 1.0e30);
            must(&t);
        }
        for d in [f64::from(q[1]), f64::from(-q[1])] {
            let mut t = s.clone();
            wf(&mut t, K_E, 1.0e30);
            wd(&mut t, K_D1, d);
            must(&t);
        }
    }
    // The side test at zero: q = (0, +-1, 0), r1 = r2 = (1, 0, 0).
    for (k, dy) in [mid_radius(), -mid_radius()].into_iter().enumerate() {
        let s = geo(30 + k as u64, [0.0; 3], [1.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, dy, 0.0]);
        let seen = must(&s);
        assert_eq!(seen.s.expect("side test"), 0.0);
        assert_eq!(seen.a.unwrap().abs(), 1.0);
    }
}

/// `trunc(a * 45 + 64)` against its fused form: with `r2 = (1, 0, 0)`, `p
/// - c = (0, dy, 0)` and `r1 = (0, 1, z)`, `q = (0, 1, 0)` exactly and the
/// pan offset is `a = z`, so `z` is searched (exactly, in f64) where the two
/// truncations differ. Then the side test's three fused variants: `r1`
/// near `r2` makes `s` tiny, and random such listeners are searched until
/// each variant's sign differs from the unfused one.
#[test]
fn func_80008C58_separators() {
    let mut found = 0;
    'k: for k in [20i32, 33, 47, 63, 70, 86, 101, 108] {
        let z0 = (k - 64) as f32 / 45.0;
        for d in 0..3000u32 {
            for z in [f32::from_bits(z0.to_bits() + d), f32::from_bits(z0.to_bits() - d)] {
                let unfused = fpu::trunc_w_s(z * 45.0 + 64.0);
                let fused = fpu::trunc_w_s((f64::from(z) * 45.0 + 64.0) as f32);
                if unfused != fused {
                    let s = geo(40 + found, [0.0; 3], [0.0, 1.0, z], [1.0, 0.0, 0.0], [0.0, mid_radius(), 0.0]);
                    let seen = must(&s);
                    assert_eq!(seen.a, Some(z));
                    found += 1;
                    continue 'k;
                }
            }
        }
    }
    assert!(found >= 4, "pan separators: {found}");
    let mut rng = difftest::Rng::new(0x8C58);
    let mut f = |lo: f32, hi: f32| lo + (hi - lo) * (rng.next_u32() >> 8) as f32 / (1 << 24) as f32;
    let mut need = [true; 3];
    for t in 0..40000u64 {
        if !need.iter().any(|&n| n) {
            break;
        }
        let r2 = [f(-1.0, 1.0), f(-1.0, 1.0), f(-1.0, 1.0)];
        let eps = f(-1.0, 1.0) * 1.0e-6;
        let r1 = [r2[0] + eps * f(-1.0, 1.0), r2[1] + eps * f(-1.0, 1.0), r2[2] + eps * f(-1.0, 1.0)];
        let c = [f(-50.0, 50.0), f(-50.0, 50.0), f(-50.0, 50.0)];
        let dir = [f(-1.0, 1.0), f(-1.0, 1.0), f(-1.0, 1.0)];
        let p = [0, 1, 2].map(|k| c[k] + dir[k] * mid_radius());
        let s = geo(1000 + t, c, r1, r2, p);
        let Some((_, seen)) = point_model(&s) else { continue };
        let (Some(x), Some(sd)) = (seen.x, seen.s) else { continue };
        for v in 1..=3u8 {
            if need[v as usize - 1] && (side(x, r2, v) < 0.0) != (sd < 0.0) && seen.a.unwrap().abs() > 0.1 {
                assert_eq!(side(x, r2, 0), sd);
                must(&s);
                need[v as usize - 1] = false;
            }
        }
    }
    assert!(!need.iter().any(|&n| n), "side separators missing: {need:?}");
}

// ---- func_80009820: the music and ambience step ----

const FADE: u32 = 0x8009_B77F;
const RUNNING: u32 = 0x8009_A2B8;
const C1: u32 = 0x800A_8224;
const C2: u32 = 0x800A_8228;
const MVOL: u32 = 0x8009_AEE4;
const CNT: u32 = 0x8009_AEF8;
const TMR: u32 = 0x8009_AF24;
const DELAY: u32 = 0x8009_AF20;
const MID: u32 = 0x8009_AEF0;
const MODE: u32 = 0x8009_AEE0;
const JID: u32 = 0x8009_AEEC;
const RATE: u32 = 0x8009_AEE8;
const DT: u32 = 0x8012_0BF0;

#[derive(Clone, Debug)]
struct Music {
    fade: u8,
    running: u32,
    f: f32,
    consts: Option<[f32; 2]>,
    vol: f32,
    cnt: u32,
    tmr: f32,
    dmode: u8,
    delay: f32,
    id: u32,
    mode: u32,
    j: u32,
    rate: f32,
    dt: f64,
    vtie: bool,
}

fn music() -> BoxedStrategy<Music> {
    (
        (any::<u8>(), prop_oneof![Just(0u32), any::<u32>()], prop_oneof![2 => fin(), 1 => Just(0.0f32), 1 => Just(-0.0f32), 1 => 0.0f32..2.0], prop_oneof![3 => Just(None), 1 => prop::array::uniform2(fin()).prop_map(Some)]),
        (prop_oneof![2 => fin(), 1 => 0.0f32..1.0], prop_oneof![2 => (-1000i32..1000).prop_map(|v| v as u32), 1 => Just(0x7FFF_FFFFu32), 1 => any::<u32>()], prop_oneof![2 => 0.0f32..12.0, 1 => Just(9.0f32), 1 => Just(7.0f32), 1 => Just(f32::from_bits(0x40DF_FFFF)), 1 => Just(f32::from_bits(0x410F_FFFF)), 1 => fin()]),
        (0u8..6, fin(), prop_oneof![2 => Just(0x22u32), 1 => 0u32..0x40, 1 => any::<u32>()], prop_oneof![2 => 0u32..4, 1 => Just(4u32), 1 => any::<u32>()], prop_oneof![1 => Just(u32::MAX), 1 => Just(0u32), 2 => 0u32..0x40, 1 => any::<u32>()]),
        (prop_oneof![2 => fin(), 1 => -2.0f32..2.0], prop_oneof![Just(1.0f64 / 60.0), Just(0.015625f64), Just(0.0f64), 0.0f64..0.1, Just(0.5f64)], prop::bool::weighted(0.1)),
    )
        .prop_map(|((fade, running, f, consts), (vol, cnt, tmr), (dmode, delay, id, mode, j), (rate, dt, vtie))| Music { fade, running, f, consts, vol, cnt, tmr, dmode, delay, id, mode, j, rate, dt, vtie })
        .boxed()
}

fn music_state(seed: u64, mu: &Music) -> State {
    let mut s = state(seed);
    wb(&mut s, FADE, mu.fade);
    wr(&mut s, RUNNING, mu.running);
    wf(&mut s, F060, mu.f);
    if let Some(c) = mu.consts {
        wf(&mut s, C1, c[0]);
        wf(&mut s, C2, c[1]);
    }
    let (mut dt, mut rate) = (mu.dt, mu.rate);
    if mu.vtie {
        // The faded volume lands exactly on 0.
        (dt, rate) = (0.5, -2.0 * mu.vol);
    }
    wf(&mut s, MVOL, mu.vol);
    wr(&mut s, CNT, mu.cnt);
    wf(&mut s, TMR, mu.tmr);
    // The delay: random, equal to the frame time (it reaches 0 exactly),
    // both zeros, above and below the frame time.
    let delay = match mu.dmode {
        0 => mu.delay,
        1 => dt as f32,
        2 => 0.0,
        3 => -0.0,
        4 => (dt as f32) * 1.5 + 0.001,
        _ => (dt as f32) * 0.5,
    };
    wf(&mut s, DELAY, delay);
    wr(&mut s, MID, mu.id);
    wr(&mut s, MODE, mu.mode);
    wr(&mut s, JID, mu.j);
    wf(&mut s, RATE, rate);
    wd(&mut s, DT, dt);
    s
}

fn music_model(s: &State) -> Option<State> {
    let mut w = s.clone();
    let fr = SP_AT - 0x50;
    saves(&mut w, s, 0x50, &[(0x1C, RA)]);
    let quarter = sext(0x3E80_0000);
    let x = sub(1.0, div(f32::from(byte(&w, FADE)), 255.0)?)?;
    call_f(&mut w, 0x50, x, &[], imports::func_8000787C);
    let f = rf(&w, F060);
    let f2 = sub(1.0, mul(f, rf(&w, C1))?)?;
    wf(&mut w, fr + 0x44, f2);
    let f2 = if 0.0 < f { rf(&w, C2) } else { f2 };
    let dt = okd(rd(&w, DT))?;
    let cnt = word(&w, CNT) as i32;
    wr(&mut w, CNT, fpu::trunc_w_d(f64::from(cnt) + dt));
    let mut u = mul(f2, rf(&w, MVOL))?;
    let t = ok(rf(&w, TMR))?;
    wf(&mut w, TMR, okd(f64::from(t) + dt)? as f32);
    let id = word(&w, MID);
    let is22 = id == 0x22;
    let dl = rf(&w, DELAY);
    if 0.0 < dl {
        let nd = okd(f64::from(dl) - dt)? as f32;
        wf(&mut w, DELAY, nd);
        if nd <= 0.0 && !is22 {
            hit(4);
            u = 1.0;
            wf(&mut w, DELAY, 0.0);
            wr(&mut w, fr + 0x10, 0);
            wr(&mut w, fr + 0x48, 0);
            wf(&mut w, fr + 0x40, 1.0);
            call_c(&mut w, 0x50, &[(A0, sext(id)), (A1, 7), (A2, quarter), (A3, bits(1.0))], imports::func_80008B14);
        }
    }
    if is22 && rf(&w, DELAY) <= 0.0 {
        wf(&mut w, fr + 0x40, u);
        if rf(&w, F060) == 0.0 {
            let t = rf(&w, TMR);
            if t < 9.0 {
                let mut u2 = mul(sub(9.0, t)?, 0.5)?;
                if 1.0 < u2 {
                    u2 = 1.0;
                }
                wr(&mut w, fr + 0x10, 1);
                wf(&mut w, fr + 0x40, u2);
                if 0.0 < u2 {
                    tame(u2)?;
                }
                let i = sext(word(&w, MID));
                call_c(&mut w, 0x50, &[(A0, i), (A1, 7), (A2, quarter), (A3, bits(u2))], imports::func_80008B14);
                u = u2;
                hit(5);
            } else {
                hit(6);
                wr(&mut w, MID, u32::MAX);
            }
        }
    }
    let request = |w: &mut State, j: u32, u: f32| -> Option<()> {
        wr(w, fr + 0x10, 1);
        if 0.0 < u {
            tame(u)?;
        }
        call_c(w, 0x50, &[(A0, sext(j)), (A1, 7), (A2, quarter), (A3, bits(u))], imports::func_80008B14);
        Some(())
    };
    match word(&w, MODE) as i32 {
        1 => {
            hit(7);
            wf(&mut w, MVOL, 1.0);
            let j = word(&w, JID);
            wr(&mut w, fr + 0x24, j);
            if (j as i32) >= 0 {
                request(&mut w, j, u)?;
                let j = word(&w, JID);
                wr(&mut w, fr + 0x24, j);
            }
            let j = word(&w, fr + 0x24);
            call_c(&mut w, 0x50, &[(A0, 3), (A1, sext(j))], imports::func_80009744);
        }
        2 | 3 => {
            let nv = okd(f64::from(ok(rf(&w, MVOL))?) + f64::from(ok(rf(&w, RATE))?) * dt)? as f32;
            wf(&mut w, MVOL, nv);
            if rf(&w, MVOL) <= 0.0 {
                hit(8);
                wr(&mut w, fr + 0x4C, 0);
                wf(&mut w, fr + 0x40, u);
                call_c(&mut w, 0x50, &[(A0, 0), (A1, u64::MAX)], imports::func_80009744);
            } else {
                let j = word(&w, JID);
                if (j as i32) >= 0 {
                    hit(9);
                    request(&mut w, j, u)?;
                }
            }
        }
        _ => {}
    }
    Some(w)
}

fn music_check(s: &State) -> Result<bool, TestCaseError> {
    let Some(want) = music_model(s) else { return Ok(false) };
    let after = run("func_80009820", misc::func_80009820, s)?;
    same_memory(&after, &want)?;
    Ok(true)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1024))]

    /// Fades of every byte, the factor `f` at both zeros and around them,
    /// counters past the i32 range, the 9.0 limit and the cap at 7.0, a
    /// delay reaching 0 exactly, both zeros, id 0x22 and others, every mode,
    /// sound ids of each sign, a faded volume landing on 0.
    #[test]
    fn func_80009820(seed: u64, mu in music()) {
        let s = music_state(seed, &mu);
        prop_assume!(music_check(&s)?);
    }
}

/// The faded volume `f32(f64(v) + f64(rate) * D)` against its fused form,
/// by cancellation: `D` is chosen so that `fl(rate * D) = A + m` exactly,
/// with `v = -A` and `m` an f32 midpoint in a lower binade; the unfused sum
/// is then the tie `m` (rounded to even), the fused one `m` plus the
/// product's error (rounded away from `m`). Searched until the two round
/// to different floats.
#[test]
fn func_80009820_separators() {
    let mut rng = difftest::Rng::new(0x9820);
    let mut found = 0;
    for _ in 0..20000 {
        if found == 6 {
            break;
        }
        let a = f32::from_bits(0x3E80_0000 | (rng.next_u32() & 0x007F_FFFF));
        let m = f64::from(a) + f64::from(f32::from_bits(a.to_bits() + 1) - a) / 2.0;
        let big = f32::from_bits(0x4080_0000 | (rng.next_u32() & 0x007F_FFFF));
        let rate = f32::from_bits(0x3F80_0000 | (rng.next_u32() & 0x007F_FFFF));
        let target = f64::from(big) + m;
        let d0 = target / f64::from(rate);
        for dt in [d0, f64::from_bits(d0.to_bits() + 1), f64::from_bits(d0.to_bits() - 1)] {
            if f64::from(rate) * dt != target {
                continue;
            }
            let unfused = (f64::from(-big) + f64::from(rate) * dt) as f32;
            let fused = f64::from(rate).mul_add(dt, f64::from(-big)) as f32;
            if unfused == fused {
                continue;
            }
            let mu = Music { fade: 0, running: 0, f: 0.5, consts: None, vol: -big, cnt: 0, tmr: 1.0, dmode: 2, delay: 0.0, id: 1, mode: 2, j: 3, rate, dt, vtie: false };
            let s = music_state(found, &mu);
            assert!(music_check(&s).unwrap_or_else(|e| panic!("{e}")));
            found += 1;
            break;
        }
    }
    assert_eq!(found, 6);
}

// ---- func_80009C0C: ambient sounds along a track ----

const TMR_A: u32 = 0x8009_AF28;
const TMR_B: u32 = 0x8009_AF2C;
const LIST_1: u32 = 0x8009_B0B8;
const LIST_4: u32 = 0x8009_B43C;
const K5: u32 = 0x800A_8230;
const SEEDED: u32 = 0x800A_6770;
const RSTATE: u32 = 0x8012_0C30;
const ALIST: u32 = 0x8030_4000;

#[derive(Clone, Debug)]
struct Amb {
    a: u32,
    b: u32,
    x: f32,
    /// (start, end, id, flags).
    entries: Vec<(f32, f32, u16, u16)>,
    term: f32,
    tm: [f32; 2],
    dt: f64,
    seeded: u8,
    rstate: u32,
    counts: Vec<u32>,
    frame54: bool,
    /// Keep the ROM's table and lists (no entries written).
    real: bool,
    k5: Option<f32>,
}

fn entry() -> BoxedStrategy<(f32, f32, u16, u16)> {
    (
        prop_oneof![4 => 0.0f32..1.0, 1 => Just(0.0f32), 1 => Just(-0.0f32), 1 => Just(0.5f32), 1 => Just(1.0f32)],
        prop_oneof![4 => 0.0f32..1.0, 1 => Just(1.0f32), 1 => Just(0.0f32), 1 => Just(f32::NAN)],
        prop_oneof![2 => 0u16..0x40, 1 => Just(5u16), 1 => Just(0x24u16), 1 => any::<u16>()],
        any::<u16>(),
    )
        .boxed()
}

fn amb() -> BoxedStrategy<Amb> {
    (
        (prop_oneof![2 => Just(4u32), 2 => Just(1u32), 2 => 0u32..6], prop_oneof![2 => 0u32..3, 2 => Just(3u32), 1 => Just(u32::MAX), 1 => Just(0xFFFF_FFFEu32)], 0.0f32..1.0, 0u8..8, any::<prop::sample::Index>()),
        (prop::collection::vec(entry(), 0..6), prop_oneof![Just(-1.0f32), Just(f32::NAN), Just(-1.0e-30f32)]),
        (prop::array::uniform2(prop_oneof![2 => fin(), 1 => Just(0.0f32), 1 => Just(-0.0f32), 1 => Just(0.015625f32), 1 => Just(f32::from_bits(1)), 1 => 0.0f32..0.05]), prop_oneof![Just(1.0f64 / 60.0), Just(0.015625f64), Just(0.0f64), 0.0f64..0.1]),
        (any::<u8>(), any::<u32>(), prop::collection::vec(any::<u32>(), 1..2), any::<bool>(), prop::bool::weighted(0.15), prop_oneof![3 => Just(None), 1 => fin().prop_map(Some)]),
    )
        .prop_map(|((a, b, x, xmode, idx), (mut entries, term), (tm, dt), (seeded, rstate, counts, frame54, real, mut k5))| {
            let x = match xmode {
                1 if !entries.is_empty() => entries[idx.index(entries.len())].0,
                2 if !entries.is_empty() => entries[idx.index(entries.len())].1,
                3 | 4 => {
                    // t = 0.25 or 0.75 exactly on the range [0, 1].
                    // Half the time id 5 with a factor of -0.0: no request
                    // follows, so the two equal volumes' paths show in the
                    // registers they leave.
                    let quiet = idx.index(2) == 0;
                    entries.insert(0, (0.0, 1.0, if quiet { 5 } else { 7 }, 0));
                    if quiet {
                        k5 = Some(-0.0);
                    }
                    if xmode == 3 { 0.25 } else { 0.75 }
                }
                5 => 0.0,
                6 => -0.0,
                _ => x,
            };
            let x = if x.is_nan() { 0.5 } else { x };
            Amb { a, b, x, entries, term, tm, dt, seeded, rstate, counts, frame54, real, k5 }
        })
        .boxed()
}

/// The list func_80009C0C reads for `(a, b)`, as the table and frame are
/// set up (the frame word for b == 3 and other `a`).
fn list_of(s: &State, a: u32, b: u32) -> u32 {
    if b == 3 {
        match a {
            1 => LIST_1,
            4 => LIST_4,
            _ => word(s, SP_AT - 4),
        }
    } else {
        word(s, table_at(a, b))
    }
}

fn table_at(a: u32, b: u32) -> u32 {
    0x800A_0000u32.wrapping_add(a.wrapping_mul(12)).wrapping_add(b.wrapping_mul(4)).wrapping_sub(0x48F4)
}

fn amb_state(seed: u64, am: &Amb) -> Option<State> {
    let mut s = state(seed);
    wf(&mut s, TMR_A, am.tm[0]);
    wf(&mut s, TMR_B, am.tm[1]);
    wd(&mut s, DT, am.dt);
    wb(&mut s, SEEDED, am.seeded);
    wr(&mut s, RSTATE, am.rstate);
    if let Some(k) = am.k5 {
        wf(&mut s, K5, k);
    }
    wr(&mut s, SP_AT - 4, if am.frame54 { ALIST } else { 0 });
    if am.real {
        // The ROM's list for (a, b): only canonical ones in the data
        // segment.
        let l = list_of(&s, am.a, am.b);
        if l != 0 && !(0x8009_8000..0x800A_E000).contains(&l) {
            return None;
        }
    } else {
        let at = match (am.a, am.b) {
            (1, 3) => LIST_1,
            (4, 3) => LIST_4,
            (_, 3) => ALIST,
            (a, b) => {
                wr(&mut s, table_at(a, b), ALIST);
                ALIST
            }
        };
        for (k, &(st, en, id, fl)) in am.entries.iter().enumerate() {
            let e = at + 12 * k as u32;
            wf(&mut s, e, st);
            wf(&mut s, e + 4, en);
            wh(&mut s, e + 8, id);
            wh(&mut s, e + 0xA, fl);
        }
        wf(&mut s, at + 12 * am.entries.len() as u32, am.term);
    }
    (s.ctx.gpr[A0], s.ctx.gpr[A1], s.ctx.gpr[A2]) = (sext(am.a), sext(am.b), bits(am.x));
    Some(s)
}

fn amb_model(s: &State) -> Option<State> {
    let mut w = s.clone();
    let fr = SP_AT - 0x58;
    saves(&mut w, s, 0x58, &[(0x48, S2), (0x44, S1), (0x4C, RA), (0x40, S0), (0x64, A3)]);
    for (off, r) in [(0x38, 26), (0x30, 24), (0x28, 22), (0x20, 20)] {
        save_fpr(&mut w, s, fr + off, r);
    }
    let (a, b) = (s.ctx.gpr[A0], s.ctx.gpr[A1]);
    let x = f32::from_bits(s.ctx.gpr[A2] as u32);
    let quarter = sext(0x3E80_0000);
    w.ctx.fpr[26].set_u32l(x.to_bits());
    // A random number in [0, 1) scaled: `(f32(r) / 2^31) * k + c`.
    let random = |w: &mut State, k: f32, c: f32| -> f32 {
        let r = call_c(w, 0x58, &[], imports::func_80082BE0) as u32;
        fpu::cvt_s_w(r, fpu::NEAREST) / 2147483648.0 * k + c
    };
    let set_fprs = |w: &mut State| {
        w.ctx.fpr[20].set_u32l(1.0f32.to_bits());
        w.ctx.fpr[22].set_u32l(0.25f32.to_bits());
        w.ctx.fpr[24].set_u32l(0);
    };
    if a == 4 && (b as i64) < 3 {
        let dt = okd(rd(&w, DT))?;
        let t = okd(f64::from(ok(rf(&w, TMR_A))?) - dt)? as f32;
        wf(&mut w, TMR_A, t);
        w.ctx.fpr[24].set_u32l(0);
        if rf(&w, TMR_A) <= 0.0 {
            hit(12);
            (w.ctx.gpr[S0], w.ctx.gpr[S1], w.ctx.gpr[S2]) = (sext(TMR_A), a, b);
            let v = random(&mut w, 20.0, 10.0);
            wf(&mut w, TMR_A, v);
            wr(&mut w, fr + 0x10, 0);
            set_fprs(&mut w);
            call_c(&mut w, 0x58, &[(A0, 0x24), (A1, 6), (A2, quarter), (A3, bits(1.0))], imports::func_80008B14);
        }
    }
    set_fprs(&mut w);
    if b == 3 && (a == 1 || a == 4) {
        wr(&mut w, fr + 0x54, if a == 1 { LIST_1 } else { LIST_4 });
    }
    let mut e = list_of(&w, a as u32, b as u32);
    if e == 0 {
        return Some(w);
    }
    let mut st = rf(&w, e);
    let mut played = false;
    while 0.0 <= st && !played {
        let mut en = rf(&w, e + 4);
        let mut xx = x;
        if en < st {
            hit(17);
            en = add(en, 1.0)?;
            if x < st {
                xx = add(x, 1.0)?;
            }
        }
        if st < en {
            let t = div(sub(xx, st)?, sub(en, st)?)?;
            if 0.0 < t && t < 1.0 {
                played = true;
                (w.ctx.gpr[S0], w.ctx.gpr[S1], w.ctx.gpr[S2]) = (sext(e), sext(TMR_B), 1);
                let id = half(&w, e + 8) as i16 as i64 as u64;
                if half(&w, e + 0xA) & 1 == 0 {
                    let mut v = if t < 0.25 {
                        mul(4.0, t)?
                    } else if 0.75 < t {
                        mul(sub(1.0, t)?, 4.0)?
                    } else {
                        1.0
                    };
                    if id == 5 {
                        v = mul(v, rf(&w, K5))?;
                    }
                    if 0.0 < v {
                        hit(if t < 0.25 { 13 } else if 0.75 < t { 14 } else { 15 });
                        tame(v)?;
                        wr(&mut w, fr + 0x10, 1);
                        call_c(&mut w, 0x58, &[(A0, id), (A1, 6), (A2, quarter), (A3, bits(v))], imports::func_80008B14);
                    }
                } else {
                    let dt = okd(rd(&w, DT))?;
                    let tb = okd(f64::from(ok(rf(&w, TMR_B))?) - dt)? as f32;
                    wf(&mut w, TMR_B, tb);
                    if rf(&w, TMR_B) <= 0.0 {
                        hit(16);
                        let v = random(&mut w, 10.0, 5.0);
                        wf(&mut w, TMR_B, v);
                        wr(&mut w, fr + 0x10, 0);
                        call_c(&mut w, 0x58, &[(A0, id), (A1, 6), (A2, quarter), (A3, bits(1.0))], imports::func_80008B14);
                    }
                }
            }
        }
        st = rf(&w, e + 0xC);
        e += 0xC;
    }
    Some(w)
}

fn amb_check(s: &State) -> Result<bool, TestCaseError> {
    let Some(want) = amb_model(s) else { return Ok(false) };
    let after = run("func_80009C0C", misc::func_80009C0C, s)?;
    same_memory(&after, &want)?;
    Ok(true)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1024))]

    /// Tracks 4 (the timer) and 1, others; sections below 3, 3 (the fixed
    /// lists and the uninitialised frame word, 0 or a list) and negative;
    /// entries that wrap, are empty or have NaN ends, ids 5 and 0x24, both
    /// flag kinds; `x` on a start or an end, `t` exactly 0.25 and 0.75;
    /// timers reaching 0 exactly, both zeros; the generator seeded or not;
    /// the ROM's own lists.
    #[test]
    fn func_80009C0C(seed: u64, am in amb()) {
        let _count = hw::install_count(am.counts.clone());
        let s = amb_state(seed, &am);
        prop_assume!(s.is_some());
        prop_assume!(amb_check(&s.unwrap())?);
    }
}

/// Every path of func_80005F54, func_80009820 and func_80009C0C is reached
/// by the random cases (the models count them).
#[test]
fn depth3_80005F54_coverage() {
    use proptest::strategy::ValueTree;
    let mut runner = proptest::test_runner::TestRunner::deterministic();
    let _count = hw::install_count(vec![7]);
    for k in 0..400u64 {
        let t = track().new_tree(&mut runner).unwrap().current();
        let mut s = state(k);
        put_track(&mut s, &t, TOUT);
        track_model(&s);
        let mu = music().new_tree(&mut runner).unwrap().current();
        music_model(&music_state(k, &mu));
        let am = amb().new_tree(&mut runner).unwrap().current();
        if let Some(s) = amb_state(k, &am) {
            amb_model(&s);
        }
    }
    let h: Vec<u32> = HITS.iter().map(|x| x.load(Ordering::Relaxed)).collect();
    eprintln!("paths: {h:?}");
    for k in [0, 1, 2, 4, 5, 6, 7, 8, 9, 12, 13, 14, 15, 16, 17] {
        assert!(h[k] > 3, "path {k}: {h:?}");
    }
}
