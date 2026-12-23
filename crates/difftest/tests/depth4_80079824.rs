//! A pod's flaps and spinning parts (func_80079824), game::misc. Recompiled C
//! vs Rust with the callees as C. The model replays the callees' C on a copy
//! of the state in the same order with the same arguments, adding the
//! function's own loads and stores; whole RDRAM (and the registers `compare`
//! checks) is compared.

// Tests are named after the functions (func_80079824), capitals included.
#![allow(non_snake_case)]

use difftest::rom::baserom;
use difftest::{compare, State};
use game::imports;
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

fn saves(w: &mut State, s: &State, frame: u32, regs: &[(u32, usize)]) {
    for &(off, r) in regs {
        wr(w, SP_AT - frame + off, s.ctx.gpr[r] as u32);
    }
}

fn bits(x: f32) -> u64 {
    sext(x.to_bits())
}

/// The C of func_800181BC as the ports call it: a node shown or hidden.
fn shown(w: &mut State, frame: u32, n: u32, on: bool) {
    wr(w, SP_AT - frame + 0x10, if on { 2 } else { 3 });
    let v = if on { 3 } else { (-4i64) as u64 };
    call_c(w, frame, &[(A0, sext(n)), (A1, 2), (A2, v), (A3, 0x10)], imports::func_800181BC);
}

fn double(s: &State, a: u32) -> f64 {
    f64::from_bits(u64::from(word(s, a)) << 32 | u64::from(word(s, a + 4)))
}

// ---- func_80079824: a pod's flaps and spinning parts ----

const POD: u32 = 0x8030_0000;
const LIST: u32 = 0x8031_0000;
const INFO: u32 = 0x8031_1000;
const KIND: u32 = 0x8031_1100;
const NODES: u32 = 0x8032_0000;
const DT: u32 = 0x8012_0BF0;
/// The function's doubles from `0x800ADAC8`: the sides' factor, the fastest
/// spin, then the wrap's edges and steps (-180, 360, 180, 360).
const K: u32 = 0x800A_DAC8;
/// The sticks the function reads and doesn't use.
const STICKS: u32 = 0x800D_7720;
/// The list's places: 0xEC, then 0x48..=0xDC.
const PLACES: u32 = 39;

fn place(k: u32) -> u32 {
    if k == 0 { 0xEC } else { 0x44 + 4 * k }
}

/// Each kind's groups: the axis, the angle's name and the nodes. The angles:
/// `s` the spin, `t` 0x2E's, `b` 0x2F's, `l`, `r` 0x20's and 0x12's, `u`, `v`
/// 0x23's and 0x15's.
fn groups(kind: u32) -> &'static str {
    match kind {
        0 => "y l 80 84 88|y r 48 4C 50|x -u 8C|x u 58 BC|x -v 54 B8|x v 90",
        1 => "z s 80 48|y -l 84 88|y -r 4C 50|x t B8 BC",
        2 => "y -l 80 84|y -r 48 4C",
        3 => "z s 80 48|y l B8|y r BC|x t C0 C4 C8 CC",
        4 => "x -l 80 84|y -l 88 8C|x -r 48 4C|y -r 50 54|z -t B8 CC",
        5 => "z s 80 88 8C 90 48 50 54 58|y -r 4C 58 64|y -l 84 90 9C",
        6 => "x t C8 D0|z -t CC D4",
        7 => "y l 80|y r 48",
        8 => "z s 80 48|y -2r 4C 50 54|y -2l 84 88 8C",
        10 => "x -l 80|x l 4C|x -r 48|x r 84|x b C8 CC",
        12 => "y b D0 D8|y t/2 C8 D4|y -t/2 CC DC",
        13 => "z s 80 88 48 50|y r 4C 54|y l 84 8C",
        14 => "y -l 90 94 98 9C A0 A4|y -r 58 5C 60 64 68 6C",
        15 => "y -l 80 84 88 8C|y -r 48 4C 50 54",
        22 => "x t C0 C4",
        _ => "",
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
struct Seen {
    sides: [f32; 2],
    /// The spin, `t`, `b`, `l`, `r`, `u`, `v`.
    angles: [f32; 7],
    given: usize,
}

fn flaps_model(s: &State) -> (State, Seen) {
    const F: u32 = 0x150;
    let fr = SP_AT - F;
    let mut w = s.clone();
    let mut seen = Seen::default();
    let o = s.ctx.gpr[A0] as u32;
    saves(&mut w, s, F, &[(0x34, RA), (0x30, S1), (0x2C, S0)]);
    let f20 = s.ctx.fpr[20].u64;
    wr(&mut w, fr + 0x20, (f20 >> 32) as u32);
    wr(&mut w, fr + 0x24, f20 as u32);
    let list = word(s, o + 0x344);
    if list == 0 {
        return (w, seen);
    }
    let kind = word(s, word(s, word(s, o + 0x1E70) + 0x18));
    (w.ctx.gpr[S0], w.ctx.gpr[S1]) = (sext(kind), sext(o));
    if word(s, list + 0xEC) != 0 {
        shown(&mut w, F, word(s, list + 0xEC), true);
    }
    call_c(&mut w, F, &[(A0, sext(fr + 0xAC)), (A1, sext(o + 0x20))], imports::func_800156DC);
    let x = ((f64::from(rf(s, o + 0x1F0)) * double(s, K)) as f32).clamp(-1.0, 1.0);
    let [l, r] = [-(1.0 + x) / 2.0, -(1.0 - x) / 2.0];
    seen.sides = [l, r];
    wf(&mut w, fr + 0xF4, l);
    wf(&mut w, fr + 0xF8, r);
    if word(s, o + 0x1998) as i32 >= 76 {
        return (w, seen);
    }
    w.ctx.fpr[20].set_u32l(0);
    let calls = [
        (0x2Eu32, 0x114, (r - l) * 40.0, 0.0f32, 75.0, 75.0, -40.0, 40.0),
        (0x2F, 0x10C, 0.0, 45.0, 20.0, 50.0, 0.0, 30.0),
        (0x20, 0x120, (r - l) * 30.0, 45.0, 20.0, 50.0, 0.0, 30.0),
        (0x12, 0x124, (l - r) * 30.0, 45.0, 20.0, 50.0, 0.0, 30.0),
        (0x23, 0x118, (r - l) * 30.0, 45.0, 80.0, 80.0, 0.0, 30.0),
        (0x15, 0x11C, (l - r) * 30.0, 45.0, 80.0, 80.0, 0.0, 30.0),
    ];
    for (j, (channel, out, to, brake, down, up, low, high)) in calls.into_iter().enumerate() {
        for (off, v) in [(0x10, down), (0x14, up), (0x18, low), (0x1C, high)] {
            wf(&mut w, fr + off, v);
        }
        call_c(&mut w, F, &[(A0, sext(o)), (A1, u64::from(channel)), (A2, bits(to)), (A3, bits(brake))], imports::func_80079714);
        let v = w.ctx.fpr[0].u32l();
        wr(&mut w, fr + out, v);
        seen.angles[1 + j] = f32::from_bits(v);
    }
    let mut v = 2.0 * rf(s, o + 0x1A0);
    if v < 100.0 {
        v = 100.0;
    }
    if f64::from(v) > double(s, K + 8) {
        v = 700.0;
    }
    let mut a = double(s, DT) as f32 * v + rf(s, o + 0x17A0);
    if f64::from(a) < double(s, K + 0x10) {
        a = (f64::from(a) + double(s, K + 0x18)) as f32;
    }
    if f64::from(a) > double(s, K + 0x20) {
        a = (f64::from(a) - double(s, K + 0x28)) as f32;
    }
    wf(&mut w, o + 0x17A0, a);
    seen.angles[0] = a;
    let [spin, t, b, l, r, u, v] = seen.angles;
    w.ctx.gpr[S0] = sext(fr + 0x6C);
    for group in groups(kind).split('|').filter(|g| !g.is_empty()) {
        let mut it = group.split(' ');
        let axis = it.next().unwrap();
        let angle = match it.next().unwrap() {
            "s" => spin,
            "t" => t,
            "-t" => -t,
            "t/2" => t / 2.0,
            "-t/2" => -t / 2.0,
            "b" => b,
            "l" => l,
            "-l" => -l,
            "-2l" => -2.0 * l,
            "r" => r,
            "-r" => -r,
            "-2r" => -2.0 * r,
            "u" => u,
            "-u" => -u,
            "v" => v,
            "-v" => -v,
            x => panic!("{x}"),
        };
        let mut args = [(A0, sext(fr + 0x6C)), (A1, 0), (A2, 0), (A3, 0)];
        args["xyz".find(axis).unwrap() + 1].1 = bits(angle);
        if kind == 4 && axis == "x" {
            wf(&mut w, fr + 0x3C, angle);
        }
        call_c(&mut w, F, &args, imports::func_8001745C);
        for n in it {
            let n = word(s, list + u32::from_str_radix(n, 16).unwrap());
            if n != 0 {
                seen.given += 1;
                call_c(&mut w, F, &[(A0, sext(n)), (A1, sext(fr + 0x6C))], imports::func_80017BA8);
            }
        }
    }
    (w, seen)
}

#[derive(Clone, Debug)]
struct Craft {
    seed: u64,
    own: bool,
    kind: u32,
    /// `[o + 0x1F0]`, the speed, the spin before.
    pace: [f32; 3],
    dt: f64,
    /// Bits 23, 9 and 5 of `[o + 0x60]`, bit 25 of `[o + 0x64]`.
    flags: [bool; 4],
    ports: [u8; 2],
    far: i32,
    /// Which places of the list have a node: a bit each.
    nodes: u64,
    /// The six angles before.
    before: [f32; 6],
    k: Option<[f64; 6]>,
}

const CHANNELS: [u32; 6] = [0x2E, 0x2F, 0x20, 0x12, 0x23, 0x15];

fn craft() -> BoxedStrategy<Craft> {
    let turn = prop_oneof![4 => -25.0f32..25.0, 1 => -40.0f32..40.0, 1 => prop::sample::select(vec![0.0f32, 20.0, -20.0])];
    let speed = prop_oneof![3 => 0.0f32..500.0, 1 => 0.0f32..60.0, 1 => prop::sample::select(vec![0.0f32, 50.0, 350.0])];
    let far = prop_oneof![8 => 0i32..76, 1 => 76i32..200, 1 => prop::sample::select(vec![75i32, 76, -1])];
    let nodes = prop_oneof![2 => Just(u64::MAX), 1 => Just(0u64), 4 => any::<u64>(), 2 => (any::<u64>(), any::<u64>()).prop_map(|(a, b)| a & b)];
    let flags = (prop::bool::weighted(0.15), prop::bool::weighted(0.25), any::<bool>(), prop::bool::weighted(0.25));
    (
        (any::<u64>(), prop::bool::weighted(0.98), prop_oneof![30 => 0u32..23, 1 => 23u32..40, 1 => any::<u32>()]),
        (turn, speed, -200.0f32..200.0, prop_oneof![6 => 0.0f64..0.1, 1 => Just(0.0f64), 1 => 0.1f64..1.0]),
        (flags, 0u8..4, 0u8..4, far, nodes),
        prop::array::uniform6(prop_oneof![3 => 0.0f32..30.0, 1 => -40.0f32..40.0, 1 => Just(0.0f32)]),
        prop::option::weighted(0.3, (-0.2f64..0.2, 100.0f64..900.0, -200.0f64..0.0, 0.0f64..400.0, 0.0f64..200.0, 0.0f64..400.0)),
    )
        .prop_map(|((seed, own, kind), (a, b, c, dt), ((f0, f1, f2, f3), p0, p1, far, nodes), before, k)| Craft {
            seed,
            own,
            kind,
            pace: [a, b, c],
            dt,
            flags: [f0, f1, f2, f3],
            ports: [p0, p1],
            far,
            nodes,
            before,
            k: k.map(|(a, b, c, d, e, f)| [a, b, c, d, e, f]),
        })
        .boxed()
}

fn craft_check(c: &Craft) -> Result<(State, Seen), TestCaseError> {
    let mut s = state(c.seed);
    s.randomise_memory(c.seed ^ 0x9824, POD, 0x2000);
    s.randomise_memory(c.seed ^ 0x9825, LIST, 0x1200);
    s.randomise_memory(c.seed ^ 0x9826, NODES, 0x100 * PLACES);
    s.randomise_memory(c.seed ^ 0x9827, SP_AT - 0x300, 0x300);
    for k in 0..8 {
        let v = word(&s, POD + 4 * k) as i32 as f32 / 2_147_483_648.0;
        wf(&mut s, STICKS + 4 * k, v);
    }
    let bit = |s: &mut State, a: u32, bit: u32, on: bool| {
        let v = word(s, a) & !(1 << bit) | u32::from(on) << bit;
        wr(s, a, v);
    };
    for (a, b, on) in [(POD + 0x60, 23, c.flags[0]), (POD + 0x60, 9, c.flags[1]), (POD + 0x60, 5, c.flags[2]), (POD + 0x64, 25, c.flags[3])] {
        bit(&mut s, a, b, on);
    }
    for (off, x) in [0x1F0, 0x1A0, 0x17A0].into_iter().zip(c.pace) {
        wf(&mut s, POD + off, x);
    }
    for (channel, x) in CHANNELS.into_iter().zip(c.before) {
        wf(&mut s, POD + 0x1614 + 12 * channel, x);
    }
    for (a, v) in [
        (POD + 0x344, if c.own { LIST } else { 0 }),
        (POD + 0x1E70, INFO),
        (POD + 0x1998, c.far as u32),
        (INFO + 0x18, KIND),
        (KIND, c.kind),
    ] {
        wr(&mut s, a, v);
    }
    for (k, p) in c.ports.into_iter().enumerate() {
        s.rdram.mem().write_u8(INFO + 0x10 + k as u32, p);
    }
    for k in 0..PLACES {
        let n = NODES + 0x100 * k;
        // (Not types the walk of func_800181BC goes down from.)
        wr(&mut s, n, 0x3064);
        wr(&mut s, n + 0x14, 0);
        wr(&mut s, LIST + place(k), if c.nodes >> k & 1 != 0 { n } else { 0 });
    }
    s.rdram.mem().write_f64(DT, c.dt);
    if let Some(k) = c.k {
        for (j, x) in k.into_iter().enumerate() {
            s.rdram.mem().write_f64(K + 8 * j as u32, x);
        }
    }
    s.ctx.gpr[A0] = sext(POD);
    let (want, seen) = flaps_model(&s);
    let after = run("func_80079824", misc::func_80079824, &s)?;
    same_memory(&after, &want)?;
    Ok((after, seen))
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1024))]

    /// Any kind and those outside, any sides, speeds, flags and distances, any
    /// nodes there or not; the ROM's doubles or others.
    #[test]
    fn func_80079824(c in craft()) {
        craft_check(&c)?;
    }
}

fn plain() -> Craft {
    Craft {
        seed: 5,
        own: true,
        kind: 0,
        pace: [0.0, 200.0, 0.0],
        dt: 0.125,
        flags: [false; 4],
        ports: [0, 1],
        far: 0,
        nodes: u64::MAX,
        before: [0.0; 6],
        k: None,
    }
}

/// Every kind with all its nodes, none and only one.
#[test]
fn func_80079824_kinds() {
    let count = [12, 8, 4, 8, 10, 14, 4, 2, 8, 0, 6, 0, 6, 8, 12, 8, 0, 0, 0, 0, 0, 0, 2, 0];
    for kind in 0..24u32 {
        // (The brakes and six different angles before: six different angles.)
        let c = Craft { kind, pace: [7.0, 200.0, 10.0], flags: [false, true, false, false], before: [5.0, 6.0, 7.0, 8.0, 9.0, 10.0], ..plain() };
        let given = |nodes: u64| craft_check(&Craft { nodes, ..c.clone() }).unwrap().1.given;
        assert_eq!(given(u64::MAX), count[kind as usize], "{kind}");
        assert_eq!(given(0), 0);
        // Each place alone: they add up (a node may be given twice).
        if count[kind as usize] != 0 {
            assert_eq!((0..PLACES).map(|k| given(1 << k)).sum::<usize>(), count[kind as usize], "{kind}");
        }
    }
}

/// The sides, the angles and the spin by hand.
#[test]
fn func_80079824_angles() {
    let seen = |c: Craft| craft_check(&c).unwrap().1;
    let turned = |x: f32| seen(Craft { pace: [x, 200.0, 0.0], ..plain() });
    assert_eq!(turned(0.0).sides, [-0.5, -0.5]);
    assert_eq!(turned(-20.0).sides, [-1.0, 0.0]);
    assert_eq!(turned(-50.0).sides, [-1.0, 0.0]);
    assert_eq!(turned(20.0).sides, [0.0, -1.0]);
    assert_eq!(turned(50.0).sides, [0.0, -1.0]);
    // Spin (0.125 * 400), then 75, 20, 50, 80 a second for 0.125 s.
    assert_eq!(turned(-20.0).angles[0], 50.0);
    let spin = |speed: f32, from: f32| seen(Craft { pace: [0.0, speed, from], ..plain() }).angles[0];
    assert_eq!(spin(0.0, 0.0), 12.5);
    assert_eq!(spin(50.0, 0.0), 12.5);
    assert_eq!(spin(350.0, 0.0), 87.5);
    assert_eq!(spin(1000.0, 0.0), 87.5);
    assert_eq!(spin(200.0, 130.0), 180.0);
    assert_eq!(spin(200.0, 131.0), -179.0);
    assert_eq!(spin(200.0, -230.0), -180.0);
    assert_eq!(spin(200.0, -231.0), 179.0);
    // Nothing without a list; only the sides from 76 on.
    assert_eq!(seen(Craft { own: false, ..plain() }), Seen::default());
    for far in [-1, 75, 76] {
        assert_eq!(seen(Craft { far, ..plain() }).given, if far < 76 { 12 } else { 0 });
    }
}
