//! Depths 18 to 21, game::misc: what a menu, a shop, a scene or a voice needs
//! loaded from the ROM (func_8004B084 and others that call the loading
//! functions of depth19_8004AFD4.rs), and what a voice says when
//! (func_800092EC, func_800093B0, func_80009580, func_80009704). Recompiled C vs Rust with the callees as
//! C, the reads from baserom.z64 (read at test time; nothing ROM-derived is
//! stored in the repository): registers and whole RDRAM (`compare`), and facts
//! asserted beside.

// Tests are named after the functions (func_8004B084), capitals included.
#![allow(non_snake_case)]

use difftest::hw;
use difftest::rom::{baserom, install_rom_doubles};
use difftest::world::{blocks, world, Heap, HEAP_8MB};
use difftest::{compare, State};
use game::heap::{CURSORS, HEAP_END, LEVEL};
use game::misc::{self, RECORDS};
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

fn wr(s: &mut State, a: u32, v: u32) {
    s.rdram.mem().write_u32(a, v);
}

/// Below the loader's buffers, above the game's own words.
const SP_AT: u32 = 0x8014_D000;

/// The heap at `cursor`, the data segment as the ROM has it but for the heap's
/// words, the records and the stack random.
fn state(seed: u64, cursor: u32) -> State {
    let mut s = world(seed, Heap { cursor, ..HEAP_8MB });
    s.ctx.gpr[SP] = sext(SP_AT);
    if seed & 1 != 0 {
        s.ctx.gpr[RA] ^= 0x5A5A_0000_0000_0000;
    }
    let keep: Vec<(u32, u32)> = [LEVEL, CURSORS, HEAP_END].iter().flat_map(|&a| (0..10).map(move |k| a + 4 * k)).map(|a| (a, word(&s, a))).collect();
    let rom = baserom();
    for va in (0x8009_8000u32..0x800A_E8B0).step_by(4) {
        let o = (va - 0x8000_0400 + 0x1000) as usize;
        wr(&mut s, va, u32::from_be_bytes(rom[o..o + 4].try_into().unwrap()));
    }
    for (a, v) in keep {
        wr(&mut s, a, v);
    }
    s.randomise_memory(seed ^ 0xAFD4, RECORDS, 0x20 * 200);
    s.randomise_memory(seed ^ 0xAFD5, SP_AT - 0x100, 0x140);
    s
}

fn heap() -> BoxedStrategy<u32> {
    prop_oneof![2 => Just(HEAP_8MB.cursor), 1 => (0x8019_8820u32..0x8020_0000).prop_map(|a| a & !3)].boxed()
}

/// The record `id`'s picture is the ROM's sprite `image` (its first two words:
/// the size and format) and its flags are `flags`.
fn picture(s: &State, id: u32, image: usize, flags: u32) -> Result<(), TestCaseError> {
    let record = RECORDS + 0x20 * id;
    let p = word(s, record + 0x1C);
    let raw = blocks().sprites.entry(image)[0].unwrap();
    for k in 0..2 {
        let at = 4 * k as usize;
        prop_assert_eq!(word(s, p + 4 * k), u32::from_be_bytes(raw[at..at + 4].try_into().unwrap()), "{:#X}: {:#X}", id, image);
    }
    prop_assert_eq!(word(s, record + 0x14), flags, "{:#X}", id);
    Ok(())
}

fn model() -> BoxedStrategy<u32> {
    (0..blocks().models.count as u32).boxed()
}

/// The model by the C, on `w`.
fn load(w: &mut State, model: u32) -> u32 {
    (w.ctx.gpr[A0], w.ctx.gpr[SP]) = (sext(model), sext(SP_AT - 0x200));
    w.run(game::imports::func_800305E8);
    w.ctx.gpr[V0] as u32
}

fn wf(s: &mut State, a: u32, v: f32) {
    wr(s, a, v.to_bits());
}

fn byte(s: &State, a: u32) -> u8 {
    word(s, a & !3).to_be_bytes()[(a & 3) as usize]
}

fn half(s: &State, a: u32) -> i16 {
    (word(s, a & !3) >> (16 * (1 - (a >> 1 & 1)))) as i16
}

const SCENES: u32 = 0x8011_A508;
const NODES: u32 = 0x8011_A2A8;

/// The places `(k, model)` hold the models as the C loads them in this order
/// from `s` on.
fn scenes(s: &State, after: &State, places: &[(u32, u32)]) -> Result<(), TestCaseError> {
    let mut w = s.clone();
    for &(k, model) in places {
        let head = load(&mut w, model);
        prop_assert_eq!(word(after, SCENES + 4 * k), head, "{:#X}: {:#X}", k, model);
        prop_assert_eq!(word(after, NODES + 4 * k), word(after, head), "{:#X}: {:#X}", k, model);
    }
    Ok(())
}

// ---- the menus' models and pictures ----

proptest! {
    #![proptest_config(ProptestConfig::with_cases(16))]

    #[test]
    fn func_8004B084(seed: u64, cursor in heap()) {
        let _rom = install_rom_doubles();
        let s = state(seed, cursor);
        let after = run("func_8004B084", misc::func_8004B084, &s)?;
        scenes(&s, &after, &[(0x3D, 0x4F), (0x3E, 0x75), (0x3F, 0x76), (0x40, 0xF8), (0x41, 0x77), (0x42, 0x74), (0x43, 0x52), (0x44, 0x79), (0x45, 0x4D), (0x46, 0x51), (0x47, 0x51), (0x48, 0x51)])?;
    }

    #[test]
    fn func_8004B18C(seed: u64, cursor in heap()) {
        let _rom = install_rom_doubles();
        let s = state(seed, cursor);
        let after = run("func_8004B18C", misc::func_8004B18C, &s)?;
        scenes(&s, &after, &[(0x62, 0x112), (0x63, 0x113), (0x64, 0xAC), (0x65, 0xAD), (0x66, 0xAE), (0x67, 0x7A)])?;
        prop_assert!((0x62..0x7A).all(|k| word(&after, SCENES + 4 * k) < word(&after, SCENES + 4 * k + 4)));
        prop_assert_eq!(word(&after, SCENES + 4 * 0x7B), word(&s, SCENES + 4 * 0x7B));
    }

    #[test]
    fn func_8004BDFC(seed: u64, cursor in heap()) {
        let _rom = install_rom_doubles();
        let s = state(seed, cursor);
        let after = run("func_8004BDFC", misc::func_8004BDFC, &s)?;
        for (id, image, flags) in [(0x4D, 0x81, 2), (0x53, 0xA8, 1), (0x52, 0xA7, 1), (0x4F, 0xAB, 1)] {
            picture(&after, id, image, flags)?;
        }
        prop_assert!(word(&after, SCENES + 4 * 0x54) > cursor);
    }
}

// ---- func_8002963C: a shop's window ----

const MENU: u32 = 0x8014_0000;
const PARTS: u32 = 0x800A_2DE0;
const FIGURES: u32 = 0x8011_98A8;
const COUNT: u32 = 0x8011_A26C;
const OWN: u32 = 0x8011_A050;

fn wb(s: &mut State, a: u32, v: u8) {
    s.rdram.mem().write_u8(a, v);
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    /// Any parts in the pod and in the junkyard, any races won, and in half
    /// of the cases other numbers of races to look at.
    #[test]
    fn func_8002963C(seed: u64, how in prop_oneof![4 => Just(7u32), 3 => Just(4u32), 2 => 0u32..10], own in prop::array::uniform7((0u8..6, any::<u8>())), junk in prop::array::uniform7((0u8..6, any::<u8>())), won in prop::array::uniform4(any::<u8>()), races in prop::option::of(prop::array::uniform4(0u8..40))) {
        let _rom = install_rom_doubles();
        let mut s = state(seed, HEAP_8MB.cursor);
        s.randomise_memory(seed ^ 0x963C, FIGURES, 0x38 * 43);
        s.randomise_memory(seed ^ 0x963D, OWN, 0x38 * 7);
        wr(&mut s, MENU + 8, how);
        for c in 0..7 {
            let k = c as usize;
            wb(&mut s, 0x8011_3E7D + c, own[k].0);
            wb(&mut s, 0x8011_3E84 + c, own[k].1);
            wb(&mut s, 0x8011_A211 + 3 * c, junk[k].0);
            wb(&mut s, 0x8011_A212 + 3 * c, junk[k].1);
        }
        for k in 0..4 {
            wb(&mut s, 0x8011_3E68 + k, won[k as usize]);
            if let Some(races) = races {
                wb(&mut s, 0x800A_21B4 + k, races[k as usize]);
            }
        }
        s.ctx.gpr[A0] = sext(MENU);
        let after = run("func_8002963C", misc::func_8002963C, &s)?;
        let wins: u32 = (0..4).map(|k| (0..byte(&s, 0x800A_21B4 + k)).filter(|bit| bit % 32 < 8 && won[k as usize] >> (bit % 32) & 1 != 0).count() as u32).sum();
        let mut want = vec![];
        for c in 0..7u32 {
            let k = c as usize;
            match how {
                7 => want.extend((6 * c..6 * c + 6).filter(|&p| p != 6 * c + u32::from(own[k].0) && wins >= u32::from(byte(&s, PARTS + 16 * p + 2)) + 3).map(|p| (p, 0xFF))),
                4 => want.push((6 * c + u32::from(junk[k].0), junk[k].1)),
                _ => {}
            }
            let entry = OWN + 0x38 * c;
            prop_assert_eq!((byte(&after, entry), byte(&after, entry + 1)), (6 * c as u8 + own[k].0, own[k].1));
        }
        prop_assert_eq!(word(&after, COUNT), want.len() as u32);
        for (k, &(p, state)) in want.iter().enumerate() {
            let figure = FIGURES + 0x38 * k as u32;
            prop_assert_eq!((byte(&after, figure), byte(&after, figure + 1)), (p as u8, state));
        }
        let part = |p: u32| word(&s, PARTS + 16 * p + 8);
        let mut places: Vec<_> = want.iter().enumerate().map(|(k, &(p, _))| (0x62 + k as u32, part(p))).collect();
        places.extend((0..7).map(|c| (0x8E + c, part(6 * c + u32::from(own[c as usize].0)))));
        scenes(&s, &after, &places)?;
    }
}

// ---- pools ----

const POOL_LIST: u32 = 0x8014_1000;

/// Pools `(id, count, element size)`, each one's elements placed at `0x80142000 +
/// 0x1000 i`.
fn put_pools(s: &mut State, seed: u64, pools: &[(u32, u32, u32)]) {
    s.randomise_memory(seed ^ 0x9001, POOL_LIST, 0x200);
    wr(s, POOLS, POOL_LIST);
    for (k, &(id, count, size)) in (0..).zip(pools) {
        let d = POOL_LIST + 0x40 + 0x40 * k;
        wr(s, POOL_LIST + 4 * k, d);
        for (off, v) in [(0, id), (8, count), (0xC, size), (0x10, 0x8014_2000 + 0x1000 * k), (0x24, 0)] {
            wr(s, d + off, v);
        }
    }
    wr(s, POOL_LIST + 4 * pools.len() as u32, 0);
}

fn pool(s: &State, k: u32, off: u32) -> u32 {
    word(s, POOL_LIST + 0x40 + 0x40 * k + off)
}

// ---- func_800517D8: a menu's moving figure ----

const ELMO: u32 = 0x456C_6D6F;

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    /// Any model for an element there, or for one beyond the last.
    #[test]
    fn func_800517D8(seed: u64, cursor in heap(), a in model(), k in 0u32..8, count in 0u32..9, how in prop_oneof![1 => Just(1u32), 1 => 0u32..4, 1 => any::<u32>()], x in -200.0f32..200.0) {
        let _rom = install_rom_doubles();
        let _count = hw::install_count(vec![seed as u32]);
        let mut s = state(seed, cursor);
        put_pools(&mut s, seed, &[(0x1234_5678, 3, 0x40), (ELMO, count, 0xC8)]);
        for (r, v) in [(A0, a), (A1, k), (A2, how), (A3, x.to_bits())] {
            s.ctx.gpr[r] = sext(v);
        }
        let after = run("func_800517D8", misc::func_800517D8, &s)?;
        let e = 0x8014_3000 + 0xC8 * k;
        let kept = word(&after, 0x8011_A9C8 + 4 * k);
        if k >= count {
            prop_assert_eq!(kept, word(&s, 0x8011_A9C8 + 4 * k));
            prop_assert_eq!(word(&after, CURSORS), cursor);
            return Ok(());
        }
        prop_assert_eq!(kept, e);
        scenes(&s, &after, &[(k, a)])?;
        prop_assert_eq!([0x30, 0x34, 8, 0xC].map(|off| word(&after, e + off)), [word(&after, SCENES + 4 * k), word(&after, 0x8011_A768 + 4 * k), how, k]);
        prop_assert_eq!(f32::from_bits(word(&after, e + 0xBC)), if how == 1 { 90.0 } else { x });
    }
}

// ---- func_80045588: a menu's view along a spline ----

proptest! {
    #![proptest_config(ProptestConfig::with_cases(192))]

    /// Any spline of the ROM, one beyond the last, or none.
    #[test]
    fn func_80045588(seed: u64, cursor in heap(), i in prop_oneof![8 => 0u32..blocks().splines.count as u32, 1 => 80u32..0x8000_0000, 1 => any::<u32>()]) {
        let _rom = install_rom_doubles();
        let mut s = state(seed, cursor);
        s.randomise_memory(seed ^ 0x5588, MENU, 0x100);
        s.randomise_memory(seed ^ 0x5589, SP_AT - 0x200, 0x200);
        wr(&mut s, 0x800A_4B0C, i);
        s.ctx.gpr[A0] = sext(MENU);
        let after = run("func_80045588", misc::func_80045588, &s)?;
        let there = i < blocks().splines.count as u32;
        prop_assert_eq!(word(&after, MENU + 0x50), u32::from(there));
        prop_assert_eq!(word(&after, MENU + 0xC4), if (i as i32) < 0 { word(&s, MENU + 0xC4) } else if there { cursor } else { 0 });
        if there {
            prop_assert_eq!((word(&after, MENU + 0x54), word(&after, MENU + 0x58)), (cursor, 1.0f32.to_bits()));
            // At the first point's place.
            let first = word(&after, cursor + 0xC);
            for k in 0..3 {
                let [at, want] = [MENU + 0xB4, first + 0x10].map(|a| f32::from_bits(word(&after, a + 4 * k)));
                prop_assert!((at - want).abs() <= 1.0e-3 * want.abs().max(1.0), "{} {}", at, want);
            }
        } else {
            prop_assert!((0x54..0xC4).step_by(4).all(|k| word(&after, MENU + k) == word(&s, MENU + k)));
        }
    }
}

// ---- func_8005EA70, func_80030EA0: what comes before a scene ----

const TRIG: u32 = 0x5472_6967;

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn func_8005EA70(seed: u64, cursor in heap(), scene in 0u32..10, there: bool, size in (2u32..32).prop_map(|k| 4 * k)) {
        let _rom = install_rom_doubles();
        let mut s = state(seed, cursor);
        put_pools(&mut s, seed, if there { &[(TRIG, 0, 0)] } else { &[] });
        if there {
            wr(&mut s, POOL_LIST + 0x40 + 0xC, size);
        }
        wr(&mut s, 0x800A_5B5C, 0);
        for (off, v) in [(0x1AC, scene), (0x1C0, seed as u32), (0x30, 0)] {
            wr(&mut s, MENU + off, v);
        }
        s.ctx.gpr[A0] = sext(MENU);
        let after = run("func_8005EA70", misc::func_8005EA70, &s)?;
        prop_assert_eq!(word(&after, 0x8011_AC90), if scene < 8 { 0x8011_C950 } else { 0 });
        prop_assert_eq!(word(&after, 0x800A_66D8), scene);
        if there {
            prop_assert_eq!((pool(&after, 0, 8), pool(&after, 0, 0x10)), (30, cursor));
            for k in 0..30 {
                prop_assert_eq!(half(&after, cursor + size * k + 6) & 0x100, 0x100);
            }
        }
    }

    /// A track, with its sky or without, or none.
    #[test]
    fn func_80030EA0(seed: u64, cursor in heap(), track in prop::option::weighted(0.6, model()), sky in prop::option::of(model()), sizes in prop::array::uniform3((2u32..32).prop_map(|k| 4 * k))) {
        let _rom = install_rom_doubles();
        let mut s = state(seed, cursor);
        put_pools(&mut s, seed, &[(0x634D_616E, 0, sizes[0]), (0x4A64_6765, 0, sizes[1]), (0x4861_6E67, 0, sizes[2])]);
        for (a, v) in [(0x800A_284C, track), (0x800A_2850, None), (0x800A_2854, sky)] {
            wr(&mut s, a, v.unwrap_or(u32::MAX));
        }
        let after = run("func_80030EA0", misc::func_80030EA0, &s)?;
        prop_assert_eq!([0, 1, 2].map(|k| pool(&after, k, 8)), if track.is_some() { [0; 3] } else { [6, 1, 1] });
        prop_assert_eq!(word(&after, 0x800D_697C), word(&s, 0x800D_697C) & !0x800 | 1);
        prop_assert_eq!(word(&after, 0x800A_6758), 1);
        prop_assert_eq!([0x8009_AD08, 0x8009_AD0C].map(|a| f32::from_bits(word(&after, a))), [50.0, 300.0]);
        prop_assert_eq!([0x800A_3D4C, 0x800A_3D50, 0x800A_3D44, 0x800A_3D46, 0x800A_3D48, 0x800A_3D4A].map(|a| half(&after, a)), [0x3E4, 0x3E8, 0xFF, 0xFF, 0xFF, 0xFF]);
        prop_assert_eq!([0, 2, 4].map(|k| half(&after, 0x8014_88B8 + k)), [0; 3]);
    }
}

// ---- func_800092EC: a voice says something ----

const TEST: u32 = 0x5465_7374;
const PLAYERS: u32 = 0x8011_B1BC;

proptest! {
    #![proptest_config(ProptestConfig::with_cases(384))]

    /// Any voice and any thing to say; speaking already; one said lately; with
    /// pods and no players; no room for its bank.
    #[test]
    fn func_800092EC(seed: u64, cursor in heap(), (kind, i) in prop_oneof![6 => (0u32..2, 0u32..23), 4 => (2u32..8, 0u32..23), 1 => (0u32..2, 23u32..30)], index in prop_oneof![8 => 1u32..0x20, 1 => 0u32..0x60, 1 => Just(u32::MAX)], busy in prop::bool::weighted(0.15), late in prop::option::weighted(0.25, 0u32..3), next in 0u16..3, pods in 0u32..3, players in 0u32..3, full in prop::bool::weighted(0.1)) {
        let _rom = install_rom_doubles();
        let mut s = state(seed, if full { HEAP_8MB.end - 0x40 } else { cursor });
        put_pools(&mut s, seed, &[(TEST, pods, 0x40)]);
        s.randomise_memory(seed ^ 0x92EC, 0x800D_2038, 0x100);
        s.randomise_memory(seed ^ 0x92ED, 0x8011_3680, 0x10);
        for k in 0..4 {
            wr(&mut s, PLAYERS + 4 * k, u32::from(k < players));
        }
        // No bank there yet, and no time running.
        for k in 0..31 {
            wr(&mut s, 0x8009_A32C + 4 * k, 0);
        }
        let i = if kind < 2 { i % 23 } else { i };
        for k in 0..23 {
            wf(&mut s, 0x8009_AD30 + 4 * k, if busy && kind < 2 && k == i { 1.5 } else { -0.25 });
        }
        for k in 2..8 {
            wf(&mut s, 0x8009_AD10 + 4 * k, if busy && k == kind { 0.5 } else { 0.0 });
        }
        let (kind, i, index) = (sext(kind), sext(i), sext(index));
        let mut w = s.clone();
        (w.ctx.gpr[A0], w.ctx.gpr[A1], w.ctx.gpr[A2], w.ctx.gpr[SP]) = (kind, i, index, sext(SP_AT - 0x200));
        w.run(game::imports::func_80008F6C);
        let h = w.ctx.gpr[V0];
        for k in 0..3 {
            s.rdram.mem().write_u16(misc::RECENT + 2 * k, if late == Some(k) { h as u16 } else { 0x7000 + k as u16 });
        }
        s.rdram.mem().write_u16(misc::RECENT_NEXT, next);
        (s.ctx.gpr[A0], s.ctx.gpr[A1], s.ctx.gpr[A2]) = (kind, i, index);
        let after = run("func_800092EC", misc::func_800092EC, &s)?;
        // (The list has halfwords, a handle is compared whole: only a negative
        // one can be there.)
        let there = late.is_some() && h == h as i16 as i64 as u64;
        let says = (pods == 0 || players > 0) && !busy && h != u64::MAX && !there;
        prop_assert_eq!(half(&after, misc::RECENT_NEXT), if says { (next as i16 + 1) % 3 } else { next as i16 });
        if says {
            prop_assert_eq!(half(&after, misc::RECENT + 2 * u32::from(next)), h as i16);
        }
        if pods > 0 && players == 0 {
            prop_assert_eq!(word(&after, CURSORS), word(&s, CURSORS));
        }
    }
}

// ---- func_80009704, func_800093B0, func_80009580: what is said next ----

/// What is said next: index, kind, voice.
const SAID_NEXT: u32 = 0x8009_ADE8;
const RANDOM: u32 = 0x8012_0C30;
const SEEDED: u32 = 0x800A_6770;
const FRAME: u32 = 0x8012_0BF0;
/// The voices' times: 8, then 23.
const TIMES: u32 = 0x8009_AD10;

fn time_of(kind: u32, i: u32) -> u32 {
    if kind < 2 { TIMES + 0x20 + 4 * i } else { TIMES + 4 * kind }
}

/// Voices with no bank yet, their times as given, the last things said others
/// than any handle; no pods.
fn quiet(seed: u64, cursor: u32, times: impl Fn(u32) -> f32) -> State {
    let mut s = state(seed, cursor);
    put_pools(&mut s, seed, &[(TEST, 0, 0x40)]);
    s.randomise_memory(seed ^ 0x9704, 0x800D_2038, 0x100);
    for k in 0..31 {
        wr(&mut s, 0x8009_A32C + 4 * k, 0);
        wf(&mut s, TIMES + 4 * k, times(k));
    }
    for k in 0..3 {
        s.rdram.mem().write_u16(misc::RECENT + 2 * k, 0x7000 + k as u16);
    }
    s.rdram.mem().write_u16(misc::RECENT_NEXT, 0);
    s
}

/// The handle of a sound, -1 if there is none.
fn handle(s: &State, (kind, i): (u32, u32), index: u32) -> u64 {
    let mut w = s.clone();
    (w.ctx.gpr[A0], w.ctx.gpr[A1], w.ctx.gpr[A2], w.ctx.gpr[SP]) = (sext(kind), sext(i), sext(index), sext(SP_AT - 0x200));
    w.run(game::imports::func_80008F6C);
    w.ctx.gpr[V0]
}

fn voice() -> BoxedStrategy<(u32, u32)> {
    prop_oneof![6 => (0u32..2, 0u32..23), 4 => (2u32..8, 0u32..23)].boxed()
}

fn index() -> BoxedStrategy<u32> {
    prop_oneof![8 => 1u32..0x20, 1 => 0u32..0x60, 2 => Just(u32::MAX)].boxed()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(384))]

    #[test]
    fn func_80009704(seed: u64, cursor in heap(), now in voice(), a in index(), next: (u32, u32, u32), busy in prop::bool::weighted(0.2)) {
        let _rom = install_rom_doubles();
        let mut s = quiet(seed, cursor, |k| if busy && TIMES + 4 * k == time_of(now.0, now.1) { 1.5 } else { -0.25 });
        for (r, v) in [(A0, now.0), (A1, now.1), (A2, a), (A3, next.0)] {
            s.ctx.gpr[r] = sext(v);
        }
        wr(&mut s, SP_AT + 0x10, next.1);
        wr(&mut s, SP_AT + 0x14, next.2);
        let after = run("func_80009704", misc::func_80009704, &s)?;
        prop_assert_eq!([4, 8, 0].map(|k| word(&after, SAID_NEXT + k)), [next.0, next.1, next.2]);
        let says = !busy && handle(&s, now, a) != u64::MAX;
        prop_assert_eq!(half(&after, misc::RECENT_NEXT), i16::from(says));
    }

    /// Any five things, some that there are no sounds for.
    #[test]
    fn func_800093B0(seed: u64, cursor in heap(), who in voice(), things in prop::array::uniform5(index()), random: u32) {
        let _rom = install_rom_doubles();
        let mut s = quiet(seed, cursor, |_| -0.25);
        wr(&mut s, RANDOM, random);
        wb(&mut s, SEEDED, 1);
        for (r, v) in [(A0, who.0), (A1, who.1), (A2, things[0]), (A3, things[1])] {
            s.ctx.gpr[r] = sext(v);
        }
        for k in 0..3 {
            wr(&mut s, SP_AT + 0x10 + 4 * k, things[k as usize + 2]);
        }
        let after = run("func_800093B0", misc::func_800093B0, &s)?;
        let there: Vec<u64> = things.iter().map(|&x| handle(&s, who, x)).filter(|&h| h != u64::MAX).collect();
        if there.is_empty() {
            prop_assert_eq!(word(&after, RANDOM), random);
            prop_assert_eq!(half(&after, misc::RECENT_NEXT), 0);
            return Ok(());
        }
        let mut w = s.clone();
        w.ctx.gpr[SP] = sext(SP_AT - 0x200);
        w.run(game::imports::func_80082BE0);
        prop_assert_eq!(word(&after, RANDOM), word(&w, RANDOM));
        let part = w.ctx.gpr[V0] as u32 as f32 / 2_147_483_648.0;
        let drawn = (part * (there.len() + 1) as f32) as usize % there.len();
        prop_assert_eq!(half(&after, misc::RECENT_NEXT), 1);
        prop_assert_eq!(half(&after, misc::RECENT), there[drawn] as i16);
    }

    /// Times over, at their end and running; something to say next or not.
    #[test]
    fn func_80009580(seed: u64, cursor in heap(), times in prop::collection::vec(prop_oneof![6 => Just(-0.25f32), 1 => Just(0.0f32), 1 => 0.0f32..0.06, 2 => 0.1f32..3.0], 31), frame in prop_oneof![4 => 0.01f64..0.05, 1 => Just(0.0f64)], who in voice(), next in index(), silent in prop_oneof![4 => Just(0.0f32), 1 => Just(-1.0f32), 1 => 0.01f32..9.0]) {
        let _rom = install_rom_doubles();
        let mut s = quiet(seed, cursor, |k| times[k as usize]);
        s.rdram.mem().write_u32(FRAME, (frame.to_bits() >> 32) as u32);
        s.rdram.mem().write_u32(FRAME + 4, frame.to_bits() as u32);
        wf(&mut s, 0x800D_7740, silent);
        for (k, v) in [(0, next), (4, who.0), (8, who.1)] {
            wr(&mut s, SAID_NEXT + k, v);
        }
        let after = run("func_80009580", misc::func_80009580, &s)?;
        let later = |x: f32| if x >= 0.0 { (f64::from(x) - frame) as f32 } else { x };
        let over = times.iter().any(|&x| x >= 0.0 && later(x) <= 0.0);
        let next = if silent > 0.0 { u32::MAX } else { next };
        prop_assert_eq!(word(&after, SAID_NEXT), if over { u32::MAX } else { next });
        let own = time_of(who.0, who.1);
        for k in 0..31 {
            if !over || next == u32::MAX || TIMES + 4 * k != own {
                prop_assert_eq!(f32::from_bits(word(&after, TIMES + 4 * k)), later(times[k as usize]), "{}", k);
            }
        }
        if !over || next == u32::MAX || handle(&s, who, next) == u64::MAX {
            prop_assert_eq!(half(&after, misc::RECENT_NEXT), 0);
        }
    }
}

// ---- func_8005DBAC: the pictures of a race's display ----

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    /// One to four players on every kind of track, the first two with any
    /// pilots or none.
    #[test]
    fn func_8005DBAC(seed: u64, cursor in heap(), kind in 0u32..8, weather in 0u32..4, players in 1u32..5, pilots in prop::array::uniform2(prop::option::weighted(0.8, 0u32..24)), count in 0u32..200) {
        let _rom = install_rom_doubles();
        let mut s = state(seed, cursor);
        s.randomise_memory(seed ^ 0xDBAC, SP_AT - 0x200, 0x200);
        wr(&mut s, 0x800A_52BC, players);
        wr(&mut s, 0x8009_B770, count);
        for k in 0..80 {
            wr(&mut s, 0x800D_6140 + 4 * k, 0x56 + k);
        }
        let image = |s: &State, k: u32| word(s, 0x800A_320C + 0x34 * k);
        for (k, p) in (0..).zip(pilots) {
            let record = MENU + 0x100 * k;
            wr(&mut s, PLAYERS + 4 * k, if p.is_some() { record } else { 0 });
            wr(&mut s, record + 0x18, record + 0x40);
            // (Number 23 is no pilot.)
            let own = p.filter(|&p| p < 23).map_or(0xFFFF, |p| image(&s, p));
            wr(&mut s, record + 0x40 + 0x2C, own);
        }
        (s.ctx.gpr[A0], s.ctx.gpr[A1]) = (sext(kind), sext(weather));
        let after = run("func_8005DBAC", misc::func_8005DBAC, &s)?;
        // One player's records, or those of more; `(record, sprite, flags)`.
        let own: &[(u32, usize, u32)] = if players < 2 {
            &[(0, 0x64, 0x8000), (1, 0x64, 0x8000), (2, 0x67, 0x8000), (3, 0x66, 0x8000), (4, 0x69, 0x8000), (7, 0x6B, 0x8000), (8, 0x6B, 0x8000), (9, 0x6C, 0x8000), (0xA, 0x66, 0x8004), (0xB, 0x6A, 0x8000), (0xC, 0x6A, 0x8000), (0xD, 0x4B, 0x8000), (0xE, 0x4A, 0), (0x11, 0x68, 0x8000)]
        } else {
            &[(0x11, 0xA6, 0x8000), (0x13, 0x63, 0), (0x14, 0x63, 0), (0x15, 0xA6, 0x8000), (0x16, 0x65, 0x8000), (0x23, 0x2E, 0), (0x24, 0x2F, 0), (0x25, 0x30, 0), (0x26, 0x2E, 4), (0x27, 0x2F, 4), (0x28, 0x30, 4), (0x29, 0x31, 0), (0x2A, 0x31, 0)]
        };
        let all = [(0xF, 0x63, 0), (0x10, 0x63, 0), (0x12, 0x65, 0x8000), (0x18, 0x65, 0x8000), (0x19, 0x4B, 0x8000), (0x1A, 0x4B, 0x9800), (0x1B, 0x2E, 0), (0x1C, 0x2F, 0), (0x1D, 0x30, 0), (0x1E, 0x2E, 4), (0x1F, 0x2F, 4), (0x20, 0x30, 4), (0x21, 0x31, 0), (0x22, 0x31, 0), (0xA6, 0x13, 0x9200), (0xA7, 0x14, 0x9200), (0xA8, 0x15, 0x9200), (0xA9, 0x5C, 0), (0xAA, 0x5D, 0), (0xAB, 0x5E, 0)];
        for &(id, image, flags) in own.iter().chain(&all) {
            picture(&after, id, image, 1 | flags)?;
        }
        for k in 0..23 {
            picture(&after, 0x2B + k, image(&s, k) as usize, 1)?;
        }
        for (id, p) in (0x42..).zip(pilots) {
            if let Some(p) = p.filter(|&p| p < 23) {
                // (Two pilots may share a picture: the last one's.)
                picture(&after, id, image(&s, p) as usize, 1)?;
            } else if count > id {
                prop_assert_eq!(word(&after, RECORDS + 0x20 * id + 0x1C), 0);
            }
        }
        prop_assert_eq!([0x800A_59FC, 0x800A_5A00].map(|a| word(&after, a)), [kind, weather]);
    }
}

// ---- func_8005E1A4: a track's flight and fog ----

const TRACK: u32 = 0x8014_4000;
const FILM: u32 = 0x8014_4400;
const FILMS: u32 = 0x8014_4500;
const NODE_AT: u32 = 0x8014_4480;
const ENTRY_LIST: u32 = 0x8014_5800;
const SKY: u32 = 0x8014_5F00;

/// The spline of each course of the eight planets.
fn flight(planet: u32, course: u32) -> Option<u32> {
    let all: &[u32] = match planet {
        0 => &[0x19, 0x2D],
        1 => &[0x11, 0x1E, 0x1F, 0x2E],
        2 => &[0x22, 0x52, 0x30],
        3 => &[0x24, 0x26, 0x28],
        4 => &[0x53, 0x58, 0x59, 0x2F],
        5 => &[0x38, 0x39, 0x54],
        6 => &[0x29, 0x2A, 0x2B],
        7 => &[0x23, 0x3B, 0x3E],
        _ => &[],
    };
    all.get(course as usize).copied()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// Every course, some with no flight; the flown node there or not, with
    /// animations of its own and others'; the sky there or not.
    #[test]
    fn func_8005E1A4(seed: u64, cursor in heap(), planet in prop_oneof![12 => 0u32..8, 1 => any::<u32>()], course in prop_oneof![12 => 0u32..4, 1 => any::<u32>()], nodes in prop::array::uniform3(prop::bool::weighted(0.9)), films in prop::option::weighted(0.9, prop::collection::vec((0u32..4, 1.0f32..500.0), 0..5)), sky: bool) {
        let _rom = install_rom_doubles();
        let mut s = state(seed, cursor);
        s.randomise_memory(seed ^ 0xE1A4, SP_AT - 0x400, 0x400);
        s.randomise_memory(seed ^ 0xE1A5, TRACK, 0x1D00);
        s.randomise_memory(seed ^ 0xE1A6, 0x800D_6960, 0x24);
        s.randomise_memory(seed ^ 0xE1A7, SKY, 0x20);
        s.randomise_memory(seed ^ 0xE1A8, 0x800A_52C8, 8);
        for (a, v) in [(TRACK + 0x1AC, planet), (TRACK + 0x1C0, course), (0x8009_B790, ENTRY_LIST), (0x8011_AC80, if sky { SKY } else { 0 }), (SKY, 0x3064)] {
            wr(&mut s, a, v);
        }
        for k in 0..3 {
            wr(&mut s, FILM + 0xC + 4 * k, if nodes[k as usize] { NODE_AT + 0x10 * k } else { 0 });
        }
        for (k, &(whose, long)) in (0..).zip(films.iter().flatten()) {
            let a = FILMS + 0x200 * k;
            wr(&mut s, FILM + 0x40 + 4 * k, a);
            wr(&mut s, a + 0x124, NODE_AT + 0x10 * whose);
            wf(&mut s, a + 0x108, long);
        }
        wr(&mut s, FILM + 0x40 + 4 * films.as_ref().map_or(0, Vec::len) as u32, 0);
        for (r, v) in [(A0, TRACK), (A1, if films.is_some() { FILM + 0x40 } else { 0 }), (A2, FILM)] {
            s.ctx.gpr[r] = sext(v);
        }
        let after = run("func_8005E1A4", misc::func_8005E1A4, &s)?;
        let spline = flight(planet, course);
        prop_assert_eq!(word(&after, TRACK + 0x1B8), spline.unwrap_or(u32::MAX));
        let which = if course == 3 { 0 } else { course };
        let flies = spline.is_some() && nodes[which as usize];
        prop_assert_eq!(word(&after, TRACK + 0x130), u32::from(flies));
        if spline.is_none() {
            prop_assert_eq!(word(&after, CURSORS), cursor);
            return Ok(());
        }
        prop_assert_eq!(word(&after, TRACK + 0x1A4), cursor);
        prop_assert_eq!(word(&after, 0x8011_B1E4), word(&s, 0x8011_B1E4).wrapping_add(word(&after, CURSORS) - cursor));
        if !flies {
            return Ok(());
        }
        let node = NODE_AT + 0x10 * which;
        let films = films.unwrap_or_default();
        for (k, &(whose, _)) in (0..).zip(&films) {
            let a = FILMS + 0x200 * k + 0x100;
            prop_assert_eq!(word(&after, a), if whose == which { word(&s, a) & !0x30 } else { word(&s, a) });
        }
        let last = films.iter().rposition(|f| f.0 == which);
        prop_assert_eq!(word(&after, TRACK + 0x1A8), last.map_or(0, |k| FILMS + 0x200 * k as u32));
        let points = word(&after, cursor + 4) as f32;
        prop_assert_eq!(f32::from_bits(word(&after, TRACK + 0x138)), last.map_or(1.0, |k| (points - 1.0) / films[k].1));
        // The camera on the walker, looking at the node.
        let entry = ENTRY_LIST + 5 * 0x7C;
        prop_assert_eq!((word(&after, entry + 4), word(&after, entry + 8)), (2 << 16, TRACK + 0x164));
        prop_assert_eq!((half(&after, entry + 0xC), word(&after, entry + 0x10)), (2, node));
        // The fog: none on some tracks (bit 6), else its colour and the
        // background's alike.
        let none = matches!((planet, course), (2, 0 | 2) | (4, 3) | (6 | 7, _));
        prop_assert_eq!(word(&after, 0x800D_697C) >> 6 & 1, u32::from(none));
        if !none {
            prop_assert_eq!([0, 2, 4].map(|k| half(&after, 0x800A_3D44 + k)), [0, 2, 4].map(|k| half(&after, 0x8014_88B8 + k)));
            prop_assert!((0x3DE..=0x3E4).contains(&half(&after, 0x800A_3D4C)));
        }
        if sky && planet == 4 && (course == 1 || course == 2) {
            prop_assert_eq!(word(&after, SKY + 4), word(&s, SKY + 4) & !3);
        }
    }
}
