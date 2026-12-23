//! Depth 2: `func_800834F0` (game::render), a tapered tube's vertices and
//! display list under a node tree, with its sine table built once.
//! Recompiled C vs Rust with the callees as C (the self-calls on a group's
//! children included). The model replays the callees' C on a copy of the
//! state in the same order with the same arguments (and the s registers
//! and callee-saved FPRs the port holds at each call), adding the
//! function's own stores; whole RDRAM is compared.

// Tests are named after the functions (func_800834F0), capitals included.
#![allow(non_snake_case)]

use difftest::rom::baserom;
use difftest::{compare, State};
use game::imports;
use game::recomp::{reg::*, RecompFn};
use game::render;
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

const SP_AT: u32 = 0x803F_0000;

fn state(seed: u64) -> State {
    let mut s = State::new();
    s.randomise_registers(seed);
    s.ctx.gpr[SP] = sext(SP_AT);
    load_data(&mut s);
    s
}

/// The game's data segment (`0x80098000..0x800AE8B0`) as the ROM image has
/// it: the templates, the thresholds and the table's flag are there.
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

fn wf(s: &mut State, a: u32, v: f32) {
    wr(s, a, v.to_bits());
}

fn rf(s: &State, a: u32) -> f32 {
    f32::from_bits(word(s, a))
}

fn rd(s: &State, a: u32) -> f64 {
    f64::from_bits((u64::from(word(s, a)) << 32) | u64::from(word(s, a + 4)))
}

fn wd(s: &mut State, a: u32, v: f64) {
    s.rdram.mem().write_f64(a, v);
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

fn ok(x: f32) -> Option<f32> {
    (!x.is_nan()).then_some(x)
}
fn mul(a: f32, b: f32) -> Option<f32> {
    Some(ok(a)? * ok(b)?)
}
fn sub(a: f32, b: f32) -> Option<f32> {
    Some(ok(a)? - ok(b)?)
}
fn div(a: f32, b: f32) -> Option<f32> {
    Some(ok(a)? / ok(b)?)
}

/// `trunc.w.d` as N64Recomp's C does it (`cvttsd2si`): out of range or NaN
/// gives `0x80000000`.
fn trunc_d(x: f64) -> u32 {
    let t = x.trunc();
    if t.is_nan() || t < -2_147_483_648.0 || t > 2_147_483_647.0 {
        0x8000_0000
    } else {
        t as i32 as u32
    }
}

fn fin() -> BoxedStrategy<f32> {
    prop_oneof![
        4 => -100.0f32..100.0,
        2 => -1.0f32..1.0,
        2 => (-4i32..=4).prop_map(|n| n as f32),
        1 => Just(-0.0f32),
        1 => (1u32..0x0080_0000).prop_map(f32::from_bits),
    ]
    .boxed()
}

const FRAME: u32 = 0x138;
const FLAG: u32 = 0x800A_6890;
const TABLE: u32 = 0x8012_0C40;
const TEMPLATES: u32 = 0x800A_6808;
const K_THIN: u32 = 0x800A_DD10;
const D18: u32 = 0x800A_DD18;
const D20: u32 = 0x800A_DD20;
const D28: u32 = 0x800A_DD28;
const D30: u32 = 0x800A_DD30;
const NODES: u32 = 0x8031_0000;
const DLS: u32 = 0x8033_0000;
const VTXS: u32 = 0x8034_0000;

fn node(i: u32) -> u32 {
    NODES + 0x100 * i
}

/// A tree of up to six nodes. Node 0 is the root; `kind` 0 is a tube node
/// (type 0x3064, its first child a record `p` with `D = [p + 0x30]`, `V =
/// [p + 0x34]` of its own), 1 a group (bit 14; children only later nodes),
/// 2 neither.
#[derive(Clone, Debug)]
struct Node {
    kind: u8,
    ty: u32,
    count: i32,
    kids: Vec<u8>,
}

fn write_tree(s: &mut State, seed: u64, nodes: &[Node]) {
    let len = nodes.len() as u32;
    for (i, nd) in nodes.iter().enumerate() {
        let i = i as u32;
        let n = node(i);
        let ty = match nd.kind {
            0 => 0x3064,
            1 => nd.ty | 0x4000,
            _ => {
                let t = nd.ty & !0x4000;
                if t == 0x3064 { 0x3065 } else { t }
            }
        };
        wr(s, n, ty);
        wr(s, n + 0x18, n + 0x80);
        if nd.kind == 0 {
            let p = n + 0xC0;
            wr(s, n + 0x80, p);
            wr(s, p + 0x30, DLS + 0x100 * i);
            wr(s, p + 0x34, VTXS + 0x200 * i);
            s.randomise_memory(seed ^ (0xD1 + u64::from(i)), DLS + 0x100 * i, 0xD0);
            s.randomise_memory(seed ^ (0x7E + u64::from(i)), VTXS + 0x200 * i, 0x1B0);
        } else if nd.kind == 1 {
            let later: Vec<u32> = (i + 1..len).collect();
            let kids: Vec<u32> = if later.is_empty() { vec![] } else { nd.kids.iter().map(|&k| later[k as usize % later.len()]).collect() };
            let count = if nd.count < 0 { nd.count } else { kids.len() as i32 };
            wr(s, n + 0x14, count as u32);
            for (j, k) in kids.iter().enumerate() {
                wr(s, n + 0x80 + 4 * j as u32, node(*k));
            }
        }
    }
}

fn tree() -> BoxedStrategy<Vec<Node>> {
    let nd = (prop_oneof![3 => Just(0u8), 2 => Just(1u8), 1 => Just(2u8)], any::<u32>(), prop_oneof![5 => Just(0i32), 1 => -2i32..0], prop::collection::vec(any::<u8>(), 0..4))
        .prop_map(|(kind, ty, count, kids)| Node { kind, ty, count, kids });
    prop::collection::vec(nd, 1..6).boxed()
}

/// The thresholds: the ROM's doubles, or written ones (random, or exactly
/// a ring's `u = i / 8`).
#[derive(Clone, Debug)]
enum Thr {
    Rom,
    Set([f64; 4]),
}

#[derive(Clone, Debug)]
struct Case {
    flag: u32,
    table: Vec<f32>,
    nodes: Vec<Node>,
    r: f32,
    x: u32,
    y: f32,
    z: f32,
    w: u32,
    a1: u32,
    a2: u32,
    k: Option<f32>,
    k_tie: bool,
    thr: Thr,
    templates: bool,
}

fn case() -> BoxedStrategy<Case> {
    let thr_val = prop_oneof![(0u32..=8).prop_map(|k| f64::from(k) / 8.0), 0.0f64..1.0];
    let thr = prop_oneof![2 => Just(Thr::Rom), 1 => prop::array::uniform4(thr_val).prop_map(Thr::Set)];
    let r = prop_oneof![fin(), 1.0e5f32..2.0e7, -2.0e7f32..-1.0e5];
    // y and z: z positive with y a fraction of it (the tube), equal, or any.
    let yz = prop_oneof![
        3 => (0.1f32..100.0, -1.2f32..1.2).prop_map(|(z, q)| (z * q, z)),
        1 => fin().prop_map(|v| (v, v)),
        1 => (fin(), fin()),
        1 => Just((0.0f32, -0.0f32)),
    ];
    (
        (prop_oneof![Just(0u32), any::<u32>().prop_map(|v| v | 1)], prop::collection::vec(fin(), 64), tree()),
        (r, any::<u32>(), yz, any::<u32>(), any::<u32>(), any::<u32>()),
        (prop::option::of(fin()), prop_oneof![4 => Just(false), 1 => Just(true)], thr, any::<bool>()),
    )
        .prop_map(|((flag, table, nodes), (r, x, (y, z), w, a1, a2), (k, k_tie, thr, templates))| Case { flag, table, nodes, r, x, y, z, w, a1, a2, k, k_tie, thr, templates })
        .boxed()
}

/// `t` as the function computes it (None where it divides a NaN).
fn tube_t(y: f32, z: f32) -> Option<f32> {
    if z <= y {
        Some(0.0)
    } else {
        let q = div(y, z)?;
        sub(1.0, mul(q, q)?)
    }
}

fn model(s: &State) -> Option<State> {
    let mut w = s.clone();
    let fr = SP_AT - FRAME;
    saves(&mut w, s, FRAME, &[(0x6C, RA), (0x68, S4), (0x64, S3), (0x60, S2), (0x5C, S1), (0x58, S0), (0x13C, A1), (0x140, A2)]);
    for (off, r) in [(0x50, 30), (0x48, 28), (0x40, 26), (0x38, 24), (0x30, 22), (0x28, 20)] {
        save_fpr(&mut w, s, fr + off, r);
    }
    let n = s.ctx.gpr[A0] as u32;
    let rbits = s.ctx.gpr[A3] as u32;
    // Every tube node of the tree (the C runs a group's) computes the same
    // `t` and `r t`: out of the domain if either reaches a guarded operand.
    let t = tube_t(rf(s, SP_AT + 0x14), rf(s, SP_AT + 0x18))?;
    if !(t < rf(s, K_THIN)) {
        ok(mul(f32::from_bits(rbits), t)?)?;
    }
    w.ctx.fpr[20].set_u32l(rbits);
    w.ctx.gpr[S4] = sext(n);
    if word(&w, FLAG) == 0 {
        w.ctx.fpr[22].set_fl(64.0);
        (w.ctx.gpr[S2], w.ctx.gpr[S3]) = (sext(fr + 0x108), 0x40);
        for i in 0..64u32 {
            (w.ctx.gpr[S0], w.ctx.gpr[S1]) = (u64::from(i), sext(TABLE + 4 * i));
            w.ctx.fpr[12].set_fl(i as f32 * 360.0 / 64.0);
            call_c(&mut w, FRAME, &[(A1, sext(TABLE + 4 * i)), (A2, sext(fr + 0x108))], imports::func_80014CC0);
        }
        (w.ctx.gpr[S0], w.ctx.gpr[S1]) = (0x40, sext(TABLE + 0x100));
        wr(&mut w, FLAG, 1);
    }
    let ty = call_c(&mut w, FRAME, &[(A0, sext(n))], imports::func_80017DA4) as u32;
    if ty & 0x4000 != 0 {
        let count = call_c(&mut w, FRAME, &[(A0, sext(n))], imports::func_80017DAC) as u32 as i32;
        w.ctx.gpr[S0] = 0;
        if count <= 0 {
            return Some(w);
        }
        let ww = word(&w, SP_AT + 0x1C);
        (w.ctx.gpr[S2], w.ctx.gpr[S3]) = (sext(4 * count as u32), sext(ww));
        for j in 0..count as u32 {
            w.ctx.gpr[S0] = u64::from(4 * j);
            let child = word(&w, word(&w, n + 0x18) + 4 * j);
            for k in 0..3 {
                let v = word(&w, SP_AT + 0x10 + 4 * k);
                wr(&mut w, fr + 0x10 + 4 * k, v);
            }
            wr(&mut w, fr + 0x1C, ww);
            let (a1, a2) = (word(&w, SP_AT + 4), word(&w, SP_AT + 8));
            call_c(&mut w, FRAME, &[(A0, sext(child)), (A1, sext(a1)), (A2, sext(a2)), (A3, sext(rbits))], imports::func_800834F0);
        }
        return Some(w);
    }
    if ty != 0x3064 {
        return Some(w);
    }
    let p = word(&w, word(&w, n + 0x18));
    let (v, d) = (word(&w, p + 0x34), word(&w, p + 0x30));
    let copy = |w: &mut State, src: u32, dst: u32, words: u32| {
        for k in 0..words {
            let x = word(w, src + 4 * k);
            wr(w, dst + 4 * k, x);
        }
    };
    if t < rf(&w, K_THIN) {
        copy(&mut w, TEMPLATES, v, 0x18);
        wr(&mut w, d, 0x0100_600C);
        wr(&mut w, d + 4, v);
        copy(&mut w, TEMPLATES + 0x68, d + 8, 10);
        return Some(w);
    }
    for c in 0..8 {
        copy(&mut w, TEMPLATES, v + 0x30 * c, 12);
    }
    copy(&mut w, TEMPLATES + 0x30, v + 0x180, 12);
    wf(&mut w, fr + 0xA8, 8.0);
    let rt = mul(f32::from_bits(rbits), t)?;
    let scale = f64::from(rt) * -100.0;
    let (d1, d2, d3, d4) = (rd(&w, D30), rd(&w, D28), rd(&w, D20), rd(&w, D18));
    for i in 1..8u32 {
        let u = i as f32 / 8.0;
        let ud = f64::from(u);
        let vv = if d1 < ud && ud < d2 {
            (u - 0.25) * 0.75 + 0.25
        } else if d3 < ud && ud < d4 {
            (u - 0.75) * 0.75 + 0.75
        } else {
            u
        };
        let k = trunc_d(f64::from(vv * 64.0) + 0.5);
        let sv = ok(rf(&w, TABLE.wrapping_add(k << 2)))?;
        let dz = trunc_d(f64::from(sv) * scale);
        let dy = trunc_d(f64::from(vv) * -100.0);
        for j in 0..3 {
            let a = v + 0x30 * i + 0x10 * j;
            let h4 = half(&w, a + 4);
            wh(&mut w, a + 2, dy as u16);
            wh(&mut w, a + 4, h4.wrapping_add(dz as u16));
        }
    }
    wr(&mut w, d, 0x0101_B036);
    wr(&mut w, d + 4, v);
    let mut q = d + 8;
    for ring in 0..8u32 {
        let o = 6 * ring;
        let (a, b, c, dd, e, f) = ((10 + o) & 0xFF, o & 0xFF, (4 + o) & 0xFF, (6 + o) & 0xFF, (2 + o) & 0xFF, (8 + o) & 0xFF);
        let cmds = [
            0x0600_0000 | a << 16 | b << 8 | c,
            b << 16 | a << 8 | dd,
            0x0600_0000 | e << 16 | dd << 8 | f,
            dd << 16 | e << 8 | b,
            0x0600_0000 | f << 16 | c << 8 | e,
            c << 16 | f << 8 | a,
        ];
        for (k, x) in cmds.iter().enumerate() {
            wr(&mut w, q + 4 * k as u32, *x);
        }
        q += 0x18;
    }
    wr(&mut w, q, 0xDF00_0000);
    wr(&mut w, q + 4, 0);
    Some(w)
}

fn setup(seed: u64, c: &Case) -> State {
    let mut s = state(seed);
    wr(&mut s, FLAG, c.flag);
    if c.flag != 0 {
        for (i, x) in c.table.iter().enumerate() {
            wf(&mut s, TABLE + 4 * i as u32, *x);
        }
    }
    write_tree(&mut s, seed, &c.nodes);
    if let Some(k) = c.k {
        wf(&mut s, K_THIN, k);
    }
    if c.k_tie {
        if let Some(t) = tube_t(c.y, c.z) {
            wf(&mut s, K_THIN, t);
        }
    }
    if let Thr::Set(d) = &c.thr {
        for (a, x) in [D30, D28, D20, D18].iter().zip(d) {
            wd(&mut s, *a, *x);
        }
    }
    if c.templates {
        s.randomise_memory(seed ^ 0x6808, TEMPLATES, 0xA8);
    }
    wr(&mut s, SP_AT + 0x10, c.x);
    wf(&mut s, SP_AT + 0x14, c.y);
    wf(&mut s, SP_AT + 0x18, c.z);
    wr(&mut s, SP_AT + 0x1C, c.w);
    (s.ctx.gpr[A0], s.ctx.gpr[A1], s.ctx.gpr[A2], s.ctx.gpr[A3]) = (sext(node(0)), sext(c.a1), sext(c.a2), sext(c.r.to_bits()));
    s
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// Trees with a tube, group or other root (groups' children run as
    /// C), the table built or given, thin and full tubes, the threshold at
    /// `t` itself, the ring thresholds at the rings' `u`, large radii (so
    /// the truncated `z` offsets show every bit of `t`).
    #[test]
    fn func_800834F0(seed: u64, c in case()) {
        let s = setup(seed, &c);
        let w = model(&s);
        prop_assume!(w.is_some());
        let after = run("func_800834F0", render::func_800834F0, &s)?;
        same_memory(&after, &w.unwrap())?;
    }
}
