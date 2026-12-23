//! Small callers of depth 3 functions (game::misc): the pause switch
//! (func_8000D818), a node's transform from six floats (func_80017D18), the
//! queued marks and strings (func_8003E9D0), a view's timer step
//! (func_80041058) and a camera's rectangle (func_800862D8). Recompiled C vs
//! Rust with the callees as C (osGetCount as the hw double). The models
//! replay the callees' C on a copy of the state in the same order with the
//! same arguments, adding the functions' own loads and stores; whole RDRAM
//! (and the registers `compare` checks) is compared.

// Tests are named after the functions (func_8000D818), capitals included.
#![allow(non_snake_case)]

use difftest::rom::baserom;
use difftest::{compare, hw, Rng, State};
use game::imports;
use game::misc;
use game::misc::{POINTER_COUNT, POINTER_TABLE_6940};
use game::recomp::{reg::*, RecompFn};
use game::render::DL_HEAD;
use proptest::prelude::*;

const SP_AT: u32 = 0x803F_0000;

fn run(name: &str, port: RecompFn, s: &State) -> Result<State, TestCaseError> {
    compare(name, port, s).map_err(|d| TestCaseError::fail(d.to_string()))
}

fn word(s: &State, a: u32) -> u32 {
    s.rdram.as_words()[((a - 0x8000_0000) / 4) as usize]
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

fn wh(s: &mut State, a: u32, v: u16) {
    s.rdram.mem().write_u16(a, v);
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
    if seed & 1 != 0 {
        // A non-canonical `ra`: the frame's `sw`/`lw` gives back the
        // sign-extended low word.
        s.ctx.gpr[RA] ^= 0x5A5A_0000_0000_0000;
    }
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

fn wd(s: &mut State, a: u32, v: f64) {
    let b = v.to_bits();
    wr(s, a, (b >> 32) as u32);
    wr(s, a + 4, b as u32);
}

// ---- Text the drawer can draw: fonts, glyphs, strings ----

const FONTS: [u32; 3] = [0x8030_1000, 0x8030_1100, 0x8030_1200];
const GLYPHS: u32 = 0x8030_2000;
const EXT: u32 = 0x8030_3000;
const DL: u32 = 0x8031_0000;
const SEG_K: u32 = 0x800A_1CA4;

/// String tokens: plain characters (no `~`), lowercase, high characters,
/// the escapes (`~b` included), and `~` with any other byte.
fn token() -> BoxedStrategy<Vec<u8>> {
    prop_oneof![
        4 => (0x20u8..0x7E).prop_filter("no ~", |c| *c != b'~').prop_map(|c| vec![c]),
        2 => (b'a'..=b'z').prop_map(|c| vec![c]),
        2 => (0x97u8..=0xFF).prop_map(|c| vec![c]),
        5 => prop::sample::select(b"0123456789bcknoprst~f".to_vec()).prop_map(|e| vec![b'~', e]),
        1 => (1u8..=0xFF).prop_map(|e| vec![b'~', e]),
    ]
    .boxed()
}

/// A string, sometimes after a `~f` prefix with a digit or any byte, and
/// sometimes with the drawer's QUIRK `~` before a NUL and a tail.
fn text() -> BoxedStrategy<Vec<u8>> {
    (
        prop_oneof![2 => Just(None), 2 => (b'0'..=b'9').prop_map(Some), 1 => any::<u8>().prop_map(Some)],
        prop::collection::vec(token(), 0..16),
        prop_oneof![4 => Just(None), 1 => prop::collection::vec(token(), 0..4).prop_map(Some)],
    )
        .prop_map(|(prefix, t, tail)| {
            let mut v = Vec::new();
            if let Some(d) = prefix {
                v.extend_from_slice(&[b'~', b'f', d]);
            }
            v.extend(t.concat());
            if let Some(tail) = tail {
                v.extend_from_slice(b"~\0");
                v.extend(tail.concat());
            }
            v.push(0);
            v
        })
        .boxed()
}

/// The drawer's world: three fonts (formats `formats`, one to three pages),
/// glyph records on pages 0..3 with some missing, the display list at `dl`.
#[derive(Clone, Debug)]
struct World {
    seed: u64,
    formats: [u32; 3],
    pages: [i32; 3],
    dl: u32,
}

fn world() -> BoxedStrategy<World> {
    (any::<u64>(), prop::array::uniform3(prop_oneof![Just(0u32), Just(2u32), Just(1u32)]), prop::array::uniform3(1i32..4))
        .prop_map(|(seed, formats, pages)| World { seed, formats, pages, dl: DL })
        .boxed()
}

fn put_world(p: &World) -> State {
    let mut s = state(p.seed);
    s.randomise_memory(p.seed ^ 0x5EED, DL, 0x4000);
    s.randomise_memory(p.seed ^ 0xF4A3, SP_AT - 0x600, 0x640);
    s.randomise_memory(p.seed ^ 0xF0, FONTS[0], 0x300);
    s.randomise_memory(p.seed ^ 0x6170, GLYPHS, 0x2000);
    let mut rng = Rng::new(p.seed ^ 0x7E7E);
    let mut m = s.rdram.mem();
    for (k, at) in FONTS.into_iter().enumerate() {
        m.write_u32(at, p.formats[k]);
        m.write_u32(at + 4, p.pages[k] as u32);
        m.write_u16(at + 0x4C, 12);
        m.write_u8(at + 0x5A, 0x20);
        m.write_u8(at + 0x5B, 0x7E);
        m.write_u32(at + 0x5C, GLYPHS);
        m.write_u32(at + 0x60, EXT);
    }
    for at in [GLYPHS, EXT] {
        for r in 0..256u32 {
            let v = rng.next_u32();
            m.write_u8(at + 16 * r, (v % 5) as u8);
            if v % 7 == 0 {
                m.write_u16(at + 16 * r + 8, 0xFFFF);
            }
        }
    }
    for k in 0..9u32 {
        m.write_u32(POINTER_TABLE_6940 + 4 * k, FONTS[(k % 3) as usize]);
    }
    m.write_u32(POINTER_COUNT, 7);
    m.write_u32(DL_HEAD, p.dl);
    m.write_u32(SEG_K, 1);
    drop(m);
    s
}

fn put_bytes(s: &mut State, a: u32, b: &[u8]) {
    s.rdram.mem().write_bytes(a, b);
}

// ---- func_8003E9D0: the queued marks and strings drawn ----

const STRINGS_N: u32 = 0x800A_4970;
const TEXTS: u32 = 0x8011_4550;
const PLACES: u32 = 0x8011_6550;
const MARKS_N: u32 = 0x800A_4984;
const MARKS_XY: u32 = 0x8011_8958;
const MARKS_K: u32 = 0x8011_8C50;

#[derive(Clone, Debug)]
struct Queues {
    world: World,
    strings: i32,
    texts: Vec<Vec<u8>>,
    marks: i32,
    kinds: Vec<u8>,
    settings: u32,
    count: u32,
}

fn queues() -> BoxedStrategy<Queues> {
    let n = || prop_oneof![2 => Just(0i32), 1 => Just(-1i32), 1 => Just(i32::MIN), 4 => 1i32..5];
    (world(), n(), prop::collection::vec(text(), 4), n(), prop::collection::vec(0u8..6, 4), any::<u32>(), any::<u32>())
        .prop_map(|(world, strings, texts, marks, kinds, settings, count)| Queues { world, strings, texts, marks, kinds, settings, count })
        .boxed()
}

fn put_queues(p: &Queues) -> State {
    let mut s = put_world(&p.world);
    s.randomise_memory(p.world.seed ^ 0x9A9A, PLACES, 0x200);
    s.randomise_memory(p.world.seed ^ 0x9A9B, MARKS_XY, 0x40);
    for (k, t) in p.texts.iter().enumerate() {
        put_bytes(&mut s, TEXTS + 0x80 * k as u32, t);
    }
    put_bytes(&mut s, MARKS_K, &p.kinds);
    wr(&mut s, STRINGS_N, p.strings as u32);
    wr(&mut s, MARKS_N, p.marks as u32);
    wr(&mut s, 0x800D_697C, p.settings);
    s
}

/// The state after, and whether anything was drawn.
fn queues_check(p: &Queues) -> Result<bool, TestCaseError> {
    let s = put_queues(p);
    let _count = hw::install_count(vec![p.count]);
    let mut w = s.clone();
    saves(&mut w, &s, 0x18, &[(0x14, RA)]);
    let any = p.marks > 0 || p.strings > 0;
    if any {
        for f in [imports::func_8003D110, imports::func_8003E870, imports::func_8003E59C, imports::func_8003D370] {
            call_c(&mut w, 0x18, &[], f);
        }
    }
    let after = run("func_8003E9D0", misc::func_8003E9D0, &s)?;
    same_memory(&after, &w)?;
    prop_assert_eq!(word(&after, DL_HEAD) != DL, any);
    Ok(any)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(192))]

    /// Each count zero, negative or a few; any strings and marks.
    #[test]
    fn func_8003E9D0(p in queues()) {
        queues_check(&p)?;
    }
}

/// Every pair of signs of the two counts.
#[test]
fn func_8003E9D0_counts() {
    for marks in [-1, 0, 1] {
        for strings in [-1, 0, 1] {
            let world = World { seed: 5, formats: [0, 2, 1], pages: [1, 2, 3], dl: DL };
            let p = Queues { world, strings, texts: vec![b"AB\0".to_vec(); 4], marks, kinds: vec![1; 4], settings: 0, count: 9 };
            assert_eq!(queues_check(&p).unwrap(), marks > 0 || strings > 0);
        }
    }
}

// ---- func_8000D818: the pause switch ----

const PAUSE_KIND: u32 = 0x8009_B7E4;
const PAUSED: u32 = 0x800A_26F8;

/// The id stack (func_8000C5F0's): its depth and the current id.
fn put_ids(s: &mut State, seed: u64, depth: u32, current: u32) {
    s.randomise_memory(seed ^ 0x1D5, misc::ID_STACK, 0x74);
    wr(s, misc::ID_DEPTH, depth);
    wr(s, misc::CURRENT_ID, current);
}

fn pause_check(s: &State) -> Result<State, TestCaseError> {
    let k = s.ctx.gpr[A0];
    let mut w = s.clone();
    saves(&mut w, s, 0x18, &[(0x14, RA)]);
    // As the function compares it: whole, then its low word sign-extended.
    let mut k = k;
    for (case, v) in [(0, 0), (2, 1), (1, 2)] {
        if k == case {
            wr(&mut w, PAUSE_KIND, v);
            wr(&mut w, SP_AT, k as u32);
            call_c(&mut w, 0x18, &[(A0, k)], imports::func_8002F144);
            k = sext(word(&w, SP_AT));
        }
    }
    if k == 3 {
        call_c(&mut w, 0x18, &[(A0, 0)], imports::func_8000C5F0);
    }
    let after = run("func_8000D818", misc::func_8000D818, s)?;
    same_memory(&after, &w)?;
    Ok(after)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(384))]

    /// The four switches, others, and 64-bit values with their low words;
    /// the pause flag set or not, the sound slots as they come, the id stack
    /// at any depth.
    #[test]
    fn func_8000D818(seed: u64, k in prop_oneof![8 => 0u64..5, 1 => (0u64..4).prop_map(|k| k | 1 << 32), 1 => any::<u32>().prop_map(sext)],
                     flag in prop_oneof![2 => Just(0u32), 1 => any::<u32>()], depth in 0u32..20, current in 0u32..3) {
        let mut s = state(seed);
        put_ids(&mut s, seed, depth, current);
        s.randomise_memory(seed ^ 0xF144, 0x800D_2038, 0x100);
        wr(&mut s, PAUSED, flag);
        s.ctx.gpr[A0] = k;
        pause_check(&s)?;
    }
}

#[test]
fn func_8000D818_kinds() {
    for (k, v) in [(0, 0), (1, 2), (2, 1), (3, 77), (4, 77)] {
        let mut s = state(k);
        put_ids(&mut s, k, 2, 1);
        wr(&mut s, PAUSE_KIND, 77);
        s.ctx.gpr[A0] = k;
        assert_eq!(word(&pause_check(&s).unwrap(), PAUSE_KIND), v);
    }
}

// ---- func_80017D18: a node's transform from six floats ----

const NODE: u32 = 0x8030_0000;
const POSE: u32 = 0x8030_0100;

proptest! {
    #![proptest_config(ProptestConfig::with_cases(384))]

    /// Any position, angles of a few turns; the floats apart from the node
    /// or inside it.
    #[test]
    fn func_80017D18(seed: u64, pos in prop::array::uniform3(-1.0e6f32..1.0e6), angles in prop::array::uniform3(prop_oneof![4 => -720.0f32..720.0, 1 => (-8i32..8).prop_map(|k| k as f32 * 45.0)]),
                     inside in prop::option::weighted(0.3, 0u32..0x14)) {
        let mut s = state(seed);
        s.randomise_memory(seed ^ 0x17D, NODE, 0x200);
        let v = inside.map_or(POSE, |k| NODE + 4 * k);
        for (k, x) in pos.into_iter().chain(angles).enumerate() {
            wf(&mut s, v + 4 * k as u32, x);
        }
        (s.ctx.gpr[A0], s.ctx.gpr[A1]) = (sext(NODE), sext(v));
        let mut w = s.clone();
        saves(&mut w, &s, 0x58, &[(0x14, RA), (0x58, A0)]);
        let at = sext(SP_AT - 0x58 + 0x18);
        call_c(&mut w, 0x58, &[(A0, at), (A1, sext(v))], imports::func_800174B8);
        call_c(&mut w, 0x58, &[(A0, sext(NODE)), (A1, at)], imports::func_80017BA8);
        let after = run("func_80017D18", misc::func_80017D18, &s)?;
        same_memory(&after, &w)?;
        prop_assert_eq!([0x40, 0x44, 0x48].map(|o| rf(&after, NODE + o)), pos);
    }
}

// ---- func_80041058: a view's timer step ----

const VIEW: u32 = 0x8030_0000;
const POD: u32 = 0x8030_1000;
const CRAFT: u32 = 0x8030_3000;
const VIEW_TIMER: u32 = 0x800A_4AD4;
const ACCUMULATOR: u32 = 0x800A_6664;
const FRAME_TIME: u32 = 0x8012_0BF0;

/// The timer and its step: `T`, the frame time.
fn view_state(seed: u64, kind: u32, clock: u32, pod: bool, t: f32, dt: f64) -> State {
    let mut s = state(seed);
    s.randomise_memory(seed ^ 0x4000, VIEW, 0x100);
    s.randomise_memory(seed ^ 0x4001, POD, 0x100);
    s.randomise_memory(seed ^ 0x2038, 0x800D_2038, 0x100);
    s.randomise_memory(seed ^ 0x3680, 0x8011_3680, 0x10);
    wr(&mut s, VIEW + 0x7C, kind);
    wr(&mut s, VIEW + 0x74, clock);
    wr(&mut s, VIEW + 0xF4, if pod { POD } else { 0 });
    wr(&mut s, POD + 0x1E70, CRAFT);
    wr(&mut s, CRAFT + 0x18, CRAFT + 0x40);
    wr(&mut s, CRAFT + 0x40, seed as u32 % 16);
    wf(&mut s, VIEW_TIMER, t);
    wf(&mut s, ACCUMULATOR, 1.0);
    wd(&mut s, FRAME_TIME, dt);
    s.ctx.gpr[A0] = sext(VIEW);
    s
}

fn view_check(s: &State) -> Result<State, TestCaseError> {
    let o = s.ctx.gpr[A0] as u32;
    let mut w = s.clone();
    saves(&mut w, s, 0x18, &[(0x14, RA)]);
    if word(&w, o + 0x7C) != 0 && word(&w, o + 0x74) as i32 >= 0 {
        wr(&mut w, SP_AT, o);
        call_c(&mut w, 0x18, &[(A0, sext(o)), (A1, sext((-2.0f32).to_bits()))], imports::func_80040050);
        let p = word(&w, o + 0xF4);
        if word(&w, o + 0x7C) == 5 && p != 0 {
            let v = word(&w, p + 0x60);
            wr(&mut w, p + 0x60, v | 0x8_0000);
        }
    }
    let after = run("func_80041058", misc::func_80041058, s)?;
    same_memory(&after, &w)?;
    Ok(after)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// Every state and any word, clocks of both signs, with and without a
    /// pod, the timer stopped (-1), crossing 6 (the sound) or anywhere.
    #[test]
    fn func_80041058(seed: u64, kind in prop_oneof![6 => 0u32..7, 1 => any::<u32>()], clock in prop_oneof![1 => Just(0u32), 2 => 0u32..1000, 1 => any::<u32>(), 1 => Just(u32::MAX)],
                     pod in prop::bool::weighted(0.8), t in prop_oneof![1 => Just(-1.0f32), 2 => 5.9f32..6.0, 2 => -2.0f32..10.0], dt in 0.0f64..0.2) {
        view_check(&view_state(seed, kind, clock, pod, t, dt))?;
    }
}

/// Bit 19 only for state 5 with a pod, from clock 0 on.
#[test]
fn func_80041058_states() {
    for kind in 0..7 {
        for clock in [0u32, 1, u32::MAX] {
            for pod in [false, true] {
                let mut s = view_state(3, kind, clock, pod, 1.0, 0.1);
                wr(&mut s, POD + 0x60, 0);
                let after = view_check(&s).unwrap();
                let set = kind == 5 && clock != u32::MAX && pod;
                assert_eq!(word(&after, POD + 0x60), if set { 0x8_0000 } else { 0 });
                assert_eq!(rf(&after, VIEW_TIMER) != 1.0, kind != 0 && clock != u32::MAX);
            }
        }
    }
}

// ---- func_800862D8: a camera's rectangle ----

const CAMERAS: u32 = 0x8012_0DF0;
const WHOLE: u32 = 0x8009_B7E8;

fn camera_check(s: &State) -> Result<State, TestCaseError> {
    let mut w = s.clone();
    saves(&mut w, s, 0x20, &[(0x14, RA), (0x20, A0)]);
    let y1 = SP_AT + 0x10;
    let mut rect = [A1, A2, A3].map(|r| s.ctx.gpr[r] as u32);
    if word(&w, WHOLE) != 0 {
        rect = [0, 0, 320];
        wr(&mut w, y1, 240);
    }
    let c = CAMERAS.wrapping_add((s.ctx.gpr[A0] as u32).wrapping_mul(0x170));
    for (k, v) in rect.into_iter().enumerate() {
        wr(&mut w, c + 0x20 + 4 * k as u32, v);
    }
    let v = word(&w, y1);
    wr(&mut w, c + 0x2C, v);
    wr(&mut w, SP_AT - 0x20 + 0x18, c);
    call_c(&mut w, 0x20, &[(A0, sext(c))], imports::func_80086178);
    call_c(&mut w, 0x20, &[(A0, sext(c))], imports::func_80085FB0);
    let after = run("func_800862D8", misc::func_800862D8, s)?;
    same_memory(&after, &w)?;
    Ok(after)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// Cameras 0..5 (and the one before), rectangles of both orientations,
    /// the whole screen forced or not.
    #[test]
    fn func_800862D8(seed: u64, i in -1i32..6, x in prop::array::uniform2(-10i32..650), y in prop::array::uniform2(-10i32..490), whole in prop_oneof![3 => Just(0u32), 1 => Just(1u32), 1 => any::<u32>()],
                     fov in 1.0f32..179.0, aspect in 0.1f32..4.0, near in 0.1f32..100.0, far in 101.0f32..20000.0, screen in prop_oneof![2 => Just((320u16, 240u16)), 1 => any::<(u16, u16)>()]) {
        // The callee's domain: no empty rectangle.
        prop_assume!(x[0] != x[1] && y[0] != y[1]);
        let mut s = state(seed);
        let c = CAMERAS.wrapping_add_signed(0x170 * i);
        s.randomise_memory(seed ^ 0x62D8, c, 0x170);
        for (off, v) in [(0x134, fov), (0x138, aspect), (0x140, near), (0x144, far), (0x148, 2.0), (0x150, 0.5)] {
            wf(&mut s, c + off, v);
        }
        wh(&mut s, 0x8011_4470, screen.0);
        wh(&mut s, 0x8011_4472, screen.1);
        wr(&mut s, WHOLE, whole);
        wr(&mut s, 0x800D_5710, seed as u32);
        let low = |v: i32| u64::from(v as u32) | seed << 32;
        for (r, v) in [(A0, i), (A1, x[0]), (A2, y[0]), (A3, x[1])] {
            s.ctx.gpr[r] = low(v);
        }
        wr(&mut s, SP_AT + 0x10, y[1] as u32);
        let after = camera_check(&s)?;
        let want = if whole != 0 { [0, 0, 320, 240] } else { [x[0], y[0], x[1], y[1]] };
        prop_assert_eq!([0x20, 0x24, 0x28, 0x2C].map(|o| word(&after, c + o) as i32), want);
    }
}

// ---- func_8000D960: act on a debug page's entry ----

const PAGE: u32 = 0x8009_B800;

fn page_check(s: &State) -> Result<State, TestCaseError> {
    let mut w = s.clone();
    saves(&mut w, s, 0x18, &[(0x14, RA)]);
    match word(s, PAGE) {
        0 => _ = call_c(&mut w, 0x18, &[], imports::func_8000D7DC),
        2 => _ = call_c(&mut w, 0x18, &[], imports::func_8000D818),
        _ => {}
    }
    let after = run("func_8000D960", misc::func_8000D960, s)?;
    same_memory(&after, &w)?;
    Ok(after)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(384))]

    /// Every page, the entries of both kinds, the buttons and the pause flag
    /// as they come.
    #[test]
    fn func_8000D960(seed: u64, page in prop_oneof![6 => 0u32..4, 1 => any::<u32>()], k in prop_oneof![6 => 0u64..10, 3 => Just(8u64), 1 => any::<u32>().prop_map(sext)],
                     buttons: u32, flag in prop_oneof![2 => Just(0u32), 1 => any::<u32>()], depth in 0u32..20, current in 0u32..3) {
        let mut s = state(seed);
        put_ids(&mut s, seed, depth, current);
        s.randomise_memory(seed ^ 0xF144, 0x800D_2038, 0x100);
        wr(&mut s, PAUSED, flag);
        wr(&mut s, 0x8009_B7D8, buttons);
        wr(&mut s, PAGE, page);
        s.ctx.gpr[A0] = k;
        page_check(&s)?;
    }
}

/// Which page does what: 0 pushes the id 1 on the entry 8, 2 is the pause
/// switch, the others nothing.
#[test]
fn func_8000D960_pages() {
    for (page, k, depth, kind) in [(0, 8, 3, 77), (0, 2, 2, 77), (1, 8, 2, 77), (1, 2, 2, 77), (2, 2, 2, 1), (2, 3, 3, 77), (3, 2, 2, 77)] {
        let mut s = state(6);
        put_ids(&mut s, 6, 2, 1);
        wr(&mut s, 0x8009_B7D8, 2);
        wr(&mut s, PAUSE_KIND, 77);
        wr(&mut s, PAGE, page);
        s.ctx.gpr[A0] = k;
        let after = page_check(&s).unwrap();
        assert_eq!((word(&after, misc::ID_DEPTH), word(&after, PAUSE_KIND)), (depth, kind), "{page} {k}");
    }
}

// ---- func_80086930: a camera made the current view ----

/// A camera record: what the rectangle's callees and the view read.
fn put_camera(s: &mut State, seed: u64, c: u32, rect: [i32; 4], [fov, aspect, near, far]: [f32; 4], mat: &[f32]) {
    s.randomise_memory(seed ^ 0x62D8, c, 0x170);
    for (k, v) in rect.into_iter().enumerate() {
        wr(s, c + 0x20 + 4 * k as u32, v as u32);
    }
    for (off, v) in [(0x134, fov), (0x138, aspect), (0x140, near), (0x144, far), (0x148, 2.0), (0x150, 0.5)] {
        wf(s, c + off, v);
    }
    for (k, &x) in mat.iter().enumerate() {
        wf(s, c + 0x70 + 4 * k as u32, x);
    }
    wh(s, 0x8011_4470, 320);
    wh(s, 0x8011_4472, 240);
}

fn view_from(s: &State) -> Result<State, TestCaseError> {
    let fr = SP_AT - 0x100;
    let at = |off: u32| sext(fr + off);
    let c = CAMERAS.wrapping_add((s.ctx.gpr[A0] as u32).wrapping_mul(0x170));
    let mut w = s.clone();
    saves(&mut w, s, 0x100, &[(0x1C, RA), (0x18, S0)]);
    w.ctx.gpr[S0] = sext(c);
    call_c(&mut w, 0x100, &[(A0, sext(c))], imports::func_80086178);
    call_c(&mut w, 0x100, &[(A0, sext(c))], imports::func_80085FB0);
    call_c(&mut w, 0x100, &[(A0, at(0xC0)), (A1, sext(c + 0x70))], imports::func_800156DC);
    for k in 0..3 {
        let v = word(&w, fr + 0xF0 + 4 * k);
        wr(&mut w, fr + 0x74 + 4 * k, v);
        wr(&mut w, fr + 0xF0 + 4 * k, 0);
    }
    call_c(&mut w, 0x100, &[(A0, at(0x80)), (A1, at(0xC0))], imports::func_8008681C);
    call_c(&mut w, 0x100, &[(A0, at(0x34)), (A1, at(0x80)), (A2, sext(c + 0xF0))], imports::func_80015724);
    call_c(&mut w, 0x100, &[(A0, at(0x34)), (A1, at(0x74))], imports::func_80033E40);
    let x = rf(&w, c + 0x13C);
    if x > 0.0 {
        wh(&mut w, c + 0x130, (65536.0 / f64::from(x)).trunc() as i32 as u16);
    }
    let after = run("func_80086930", misc::func_80086930, s)?;
    same_memory(&after, &w)?;
    Ok(after)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// Any camera, rectangle and matrix; the last number above, at or below
    /// 0.
    #[test]
    fn func_80086930(seed: u64, i in -1i32..6, x in prop::array::uniform2(-10i32..650), y in prop::array::uniform2(-10i32..490),
                     lens in (1.0f32..179.0, 0.1f32..4.0, 0.1f32..100.0, 101.0f32..20000.0), mat in prop::collection::vec(-1000.0f32..1000.0, 16),
                     norm in prop_oneof![3 => 0.001f32..100.0, 3 => 1.0f32..70000.0, 1 => Just(0.0f32), 1 => Just(-0.0f32), 1 => -100.0f32..0.0]) {
        prop_assume!(x[0] != x[1] && y[0] != y[1]);
        let mut s = state(seed);
        let c = CAMERAS.wrapping_add_signed(0x170 * i);
        put_camera(&mut s, seed, c, [x[0], y[0], x[1], y[1]], [lens.0, lens.1, lens.2, lens.3], &mat);
        wf(&mut s, c + 0x13C, norm);
        s.ctx.gpr[A0] = u64::from(i as u32) | seed << 32;
        // The product's domain: a finite perspective (a rectangle a pixel
        // high under a narrow lens has an angle whose tangent is 0).
        let mut w = s.clone();
        call_c(&mut w, 0x100, &[(A0, sext(c))], imports::func_80085FB0);
        prop_assume!((0..16).all(|k| rf(&w, c + 0xF0 + 4 * k).is_finite()));
        let after = view_from(&s)?;
        prop_assert_eq!([0, 4, 8].map(|k| rf(&after, 0x800A_3FDC + k)), [mat[12], mat[13], mat[14]]);
    }
}

// ---- func_800442E4: two cameras set up ----

#[test]
fn func_800442E4() {
    for seed in 0..64u64 {
        let mut s = state(seed);
        let x = seed as f32;
        for i in 0..2 {
            put_camera(&mut s, seed + i, CAMERAS + 0x170 * i as u32, [1, 2, 3, 4], [30.0 + x, 1.0 + x * 0.01, 1.0 + x, 500.0 + x], &[]);
        }
        wr(&mut s, WHOLE, u32::from(seed % 4 == 3));
        let mut w = s.clone();
        saves(&mut w, &s, 0x20, &[(0x1C, RA)]);
        for i in 0..2 {
            wr(&mut w, SP_AT - 0x20 + 0x10, 232);
            call_c(&mut w, 0x20, &[(A0, i), (A1, 8), (A2, 8), (A3, 312)], imports::func_800862D8);
        }
        call_c(&mut w, 0x20, &[(A0, 1), (A1, 7)], imports::func_8008635C);
        let none = (-1.0f32).to_bits();
        wr(&mut w, SP_AT - 0x20 + 0x10, none);
        wr(&mut w, SP_AT - 0x20 + 0x14, none);
        call_c(&mut w, 0x20, &[(A0, 1), (A1, sext(85.0f32.to_bits())), (A2, sext(none)), (A3, sext(none))], imports::func_80086730);
        call_c(&mut w, 0x20, &[(A0, sext(-201i32 as u32)), (A1, 0)], imports::func_8000A920);
        let after = run("func_800442E4", misc::func_800442E4, &s).unwrap();
        same_memory(&after, &w).unwrap();
        let rect = if seed % 4 == 3 { [0, 0, 320, 240] } else { [8, 8, 312, 232] };
        for i in 0..2 {
            assert_eq!([0x20, 0x24, 0x28, 0x2C].map(|o| word(&after, CAMERAS + 0x170 * i + o)), rect);
        }
        assert_eq!((rf(&after, CAMERAS + 0x134), rf(&after, CAMERAS + 0x170 + 0x134)), (30.0 + x, 85.0));
    }
}
