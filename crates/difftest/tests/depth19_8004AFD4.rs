//! Depths 18 to 20, game::misc: the functions that load a race's or a menu's
//! models and pictures from the ROM. Recompiled C vs Rust with the callees as
//! C, the reads from baserom.z64 (read at test time; nothing ROM-derived is
//! stored in the repository): registers and whole RDRAM (`compare`), and facts
//! asserted beside, among them that a record's picture is the ROM's.

// Tests are named after the functions (func_8004AFD4), capitals included.
#![allow(non_snake_case)]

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

// ---- func_80030274: a spline loaded ----

proptest! {
    #![proptest_config(ProptestConfig::with_cases(192))]

    /// Any spline of the ROM, or none: its address, the header's as the ROM
    /// has it.
    #[test]
    fn func_80030274(seed: u64, cursor in heap(), i in prop_oneof![5 => 0u32..80, 1 => any::<u32>()]) {
        let _rom = install_rom_doubles();
        let mut s = state(seed, cursor);
        s.ctx.gpr[A0] = sext(i);
        let after = run("func_80030274", misc::func_80030274, &s)?;
        let there = (i as usize) < blocks().splines.count;
        prop_assert_eq!(after.ctx.gpr[V0], if there { sext(cursor) } else { 0 });
        prop_assert_eq!(word(&after, CURSORS) > cursor, there);
    }
}

// ---- func_8004AFD4 .. func_8004B868: the records' pictures ----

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

/// Runs one of the four displays' functions; each record and its picture.
fn display(name: &str, port: RecompFn, seed: u64, cursor: u32, want: &[(core::ops::RangeInclusive<u32>, usize, u32)]) -> Result<(), TestCaseError> {
    let _rom = install_rom_doubles();
    let s = state(seed, cursor);
    let after = run(name, port, &s)?;
    let mut seen = [false; 200];
    for (ids, image, flags) in want {
        for id in ids.clone() {
            picture(&after, id, *image, 1 | flags)?;
            seen[id as usize] = true;
        }
    }
    // Nothing else is touched.
    for id in (0..200).filter(|&id| !seen[id as usize]) {
        for k in 0..8 {
            let a = RECORDS + 0x20 * id + 4 * k;
            prop_assert_eq!(word(&after, a), word(&s, a), "{:#X}", id);
        }
    }
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(12))]

    #[test]
    fn func_8004AFD4(seed: u64, cursor in heap()) {
        let s = state(seed, cursor);
        let want: Vec<_> = (0..69).map(|k| (k..=k, word(&s, 0x800A_3208 + 0x34 * (k % 23)) as usize, 0)).collect();
        display("func_8004AFD4", misc::func_8004AFD4, seed, cursor, &want)?;
    }

    #[test]
    fn func_8004B3FC(seed: u64, cursor in heap()) {
        let want = [
            (0x7F..=0x8C, 0x1A, 0),
            (0x8D..=0x9E, 0x1A, 0x2000),
            (0x54..=0x54, 0x91, 0x8000),
            (0x55..=0x5B, 0x93, 0x8000),
            (0x5C..=0x5C, 0x94, 0x8000),
            (0x5D..=0x5D, 0x8A, 0x8000),
            (0x5E..=0x5E, 0x92, 0x8000),
        ];
        display("func_8004B3FC", misc::func_8004B3FC, seed, cursor, &want)?;
    }

    #[test]
    fn func_8004B568(seed: u64, cursor in heap()) {
        let want = [
            (0x8D..=0x9E, 0x1A, 0x2000),
            (0x5F..=0x65, 0x8F, 0xA000),
            (0x66..=0x66, 0x8B, 0xA000),
            (0x67..=0x6D, 0x90, 0xA000),
            (0x6E..=0x6E, 0x8D, 0xA000),
            (0x6F..=0x6F, 0x8E, 0xA000),
            (0x70..=0x70, 0x8C, 0xA000),
        ];
        display("func_8004B568", misc::func_8004B568, seed, cursor, &want)?;
    }

    #[test]
    fn func_8004B6E8(seed: u64, cursor in heap()) {
        let mut want = vec![(0x71..=0x72, 0x95, 0xA000), (0x73..=0x74, 0x96, 0xA000), (0x7D..=0x7E, 0x9F, 0xA000)];
        want.extend((0..8).map(|k| (0x75 + k..=0x75 + k, 0x97 + k as usize, 0xA000)));
        display("func_8004B6E8", misc::func_8004B6E8, seed, cursor, &want)?;
    }

    #[test]
    fn func_8004B868(seed: u64, cursor in heap()) {
        let one = |id: u32, image: usize, flags: u32| (id..=id, image, flags);
        let mut want: Vec<_> = [(0x9F, 0x4A), (0xA0, 0x4C), (0xA1, 0x51), (0xA2, 0xAC), (0xA3, 0x50), (0xA4, 0x4D), (0xA5, 0x4E), (0xA6, 0x4F)].map(|(id, image)| one(id, image, 0)).into();
        for (k, image) in [(0, 0x53), (1, 0x55), (2, 0x52)] {
            want.extend([one(0xA7 + k, image, 0x8000), one(0xAA + k, image, 0x8004)]);
        }
        for (k, image) in [(0, 0x59), (1, 0x5B), (2, 0x58)] {
            want.extend([one(0xAE + k, image, 0x8000), one(0xB1 + k, image, 0x8008)]);
        }
        want.extend([one(0xAD, 0x54, 0x8000), one(0xB4, 0x5A, 0x8000)]);
        display("func_8004B868", misc::func_8004B868, seed, cursor, &want)?;
    }
}

// ---- the models ----

/// The model at `p`'s first node is one of the loaded ones, its type kept.
fn kind(s: &State, n: u32) -> u32 {
    word(s, n)
}

fn bits(s: &State, n: u32) -> u32 {
    word(s, n + 4) & 3
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(24))]

    #[test]
    fn func_80045C88(seed: u64, cursor in heap()) {
        const O: u32 = 0x8014_0000;
        let _rom = install_rom_doubles();
        let mut s = state(seed, cursor);
        s.randomise_memory(seed ^ 1, O, 0x1080);
        s.ctx.gpr[A0] = sext(O);
        let after = run("func_80045C88", misc::func_80045C88, &s)?;
        let group = word(&after, O + 0xBC0);
        prop_assert_eq!((kind(&after, group), word(&after, group + 0x14)), (0x5064, 6));
        let mut shapes = vec![];
        for i in 0..6 {
            // group -> outer -> inner -> the model.
            let outer = word(&after, word(&after, group + 0x18) + 4 * i);
            let inner = word(&after, word(&after, outer + 0x18));
            shapes.push(word(&after, word(&after, inner + 0x18)));
            prop_assert_eq!([outer, inner].map(|n| (kind(&after, n), word(&after, n + 0x14))), [(0xD065, 1); 2]);
        }
        prop_assert!(shapes.iter().all(|&n| n == shapes[0] && n > cursor));
    }

    #[test]
    fn func_8005EA0C(seed: u64, cursor in heap()) {
        let _rom = install_rom_doubles();
        let after = run("func_8005EA0C", misc::func_8005EA0C, &state(seed, cursor))?;
        let [first, second] = [0x8011_B1B0, 0x8011_B1B4].map(|a| word(&after, a));
        prop_assert!(cursor < first && first < second && second < word(&after, CURSORS));
    }

    #[test]
    fn func_8005ED70(seed: u64, cursor in heap()) {
        let _rom = install_rom_doubles();
        let after = run("func_8005ED70", misc::func_8005ED70, &state(seed, cursor))?;
        let node = word(&after, 0x8011_ACAC);
        prop_assert_eq!(node, word(&after, 0x8011_C7A0));
        prop_assert!(node > cursor && word(&after, 0x8011_C7A4) > cursor);
        prop_assert_eq!(bits(&after, node), 0);
    }
}

const POOL_LIST: u32 = 0x8014_0000;
const TOSS: u32 = 0x546F_7373;
const SMOKE: u32 = 0x536D_6F6B;

/// Pools with the ids `ids`, their elements of `size` bytes yet to be placed.
fn put_pools(s: &mut State, seed: u64, ids: &[u32], size: u32) {
    s.randomise_memory(seed ^ 0x9001, POOL_LIST, 0x200);
    wr(s, POOLS, POOL_LIST);
    for (k, &id) in ids.iter().enumerate() {
        let d = POOL_LIST + 0x40 + 0x40 * k as u32;
        wr(s, POOL_LIST + 4 * k as u32, d);
        for (off, v) in [(0, id), (8, 0), (0xC, size), (0x10, 0), (0x24, 0)] {
            wr(s, d + off, v);
        }
    }
    wr(s, POOL_LIST + 4 * ids.len() as u32, 0);
}

/// The effect's group and its hidden nodes, each with the same model's own copy.
fn effect(name: &str, port: RecompFn, seed: u64, cursor: u32, ids: &[u32], size: u32, kept: u32, count: u32, told: u32) -> Result<(), TestCaseError> {
    let _rom = install_rom_doubles();
    let mut s = state(seed, cursor);
    put_pools(&mut s, seed, ids, size);
    let after = run(name, port, &s)?;
    let group = word(&after, kept);
    let list = word(&after, group + 0x18);
    prop_assert_eq!((kind(&after, group), word(&after, group + 0x14), word(&after, told)), (0x5064, count, list));
    let mut last = cursor;
    for i in 0..count {
        let n = word(&after, list + 4 * i);
        prop_assert_eq!((kind(&after, n), bits(&after, n), word(&after, n + 0x14)), (0xD065, 0, 1));
        let shape = word(&after, word(&after, n + 0x18));
        prop_assert!(shape > last);
        last = shape;
    }
    Ok(())
}

fn pool_ids(id: u32) -> BoxedStrategy<Vec<u32>> {
    prop_oneof![3 => Just(vec![id]), 1 => Just(vec![]), 2 => Just(vec![0x1234_5678, id, id])].boxed()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(12))]

    #[test]
    fn func_8005EAC0(seed: u64, cursor in heap(), ids in pool_ids(TOSS), size in (2u32..32).prop_map(|k| 4 * k)) {
        effect("func_8005EAC0", misc::func_8005EAC0, seed, cursor, &ids, size, 0x8011_AC98, 16, 0x8011_C8E0)?;
    }

    #[test]
    fn func_8005EC18(seed: u64, cursor in heap(), ids in pool_ids(SMOKE), size in (2u32..32).prop_map(|k| 4 * k)) {
        effect("func_8005EC18", misc::func_8005EC18, seed, cursor, &ids, size, 0x8011_AC9C, 40, 0x8011_C840)?;
    }
}

fn model() -> BoxedStrategy<u32> {
    prop_oneof![1 => Just(0u32), 9 => 0..blocks().models.count as u32].boxed()
}

/// The model by the C, on `w`.
fn load(w: &mut State, model: u32) -> u32 {
    (w.ctx.gpr[A0], w.ctx.gpr[SP]) = (sext(model), sext(SP_AT - 0x200));
    w.run(game::imports::func_800305E8);
    w.ctx.gpr[V0] as u32
}

/// `b` if its parts can go into `a`'s, else `a`: func_80030A7C goes on past a
/// shorter list's end and takes tags and the like for nodes (the game merges
/// models made for each other).
fn parts_for(s: &State, a: u32, b: u32) -> u32 {
    if b as i32 <= -1 {
        return b;
    }
    let mut w = s.clone();
    let counts = [a, b].map(|model| {
        let mut p = load(&mut w, model);
        let nodes = p;
        while word(&w, p) != u32::MAX {
            p += 4;
        }
        let nodes = (p - nodes) / 4;
        p += 4;
        if model == a && word(&w, p) == 0x4461_7461 {
            p += 8 + 4 * word(&w, p + 4);
        }
        if model == a && word(&w, p) == 0x416E_696D {
            while word(&w, p) != 0 {
                p += 4;
            }
            p += 4;
        }
        let others = p;
        while word(&w, others) == 0x416C_744E && word(&w, p) != 0 {
            p += 4;
        }
        (nodes, (p - others) / 4)
    });
    // Without a list of others in `b` nothing is stored.
    let [p, q] = counts;
    if q.0 >= p.0 && (q.1 == 0 || q.1 >= p.1) { b } else { a }
}

/// None, or a model merged in.
fn more() -> BoxedStrategy<u32> {
    prop_oneof![2 => Just(u32::MAX), 1 => any::<u32>().prop_map(|x| x | 0x8000_0000), 3 => model()].boxed()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(96))]

    /// Any model, or none; any merged into it.
    #[test]
    fn func_80046670(seed: u64, cursor in heap(), a in model(), none in prop::bool::weighted(0.15), b in more(), k in 0u32..151, start: bool) {
        let _rom = install_rom_doubles();
        let mut s = state(seed, cursor);
        let (a, b) = if none { (u32::MAX, u32::MAX) } else { (a, parts_for(&s, a, b)) };
        for (r, v) in [(A0, a), (A1, b), (A2, k), (A3, u32::from(start))] {
            s.ctx.gpr[r] = sext(v);
        }
        let after = run("func_80046670", misc::func_80046670, &s)?;
        let [kept, node, list] = [0x8011_A508, 0x8011_A2A8, 0x8011_A768].map(|t| word(&after, t + 4 * k));
        prop_assert_eq!(word(&after, 0x800A_21AC), 5);
        for j in 0..4 {
            prop_assert_eq!(word(&after, 0x8012_0DF0 + 0x170 * j + 0x168), 0x8011_A288);
        }
        if none {
            prop_assert_eq!([kept, node, list], [0; 3]);
        } else {
            prop_assert!(kept > cursor);
            prop_assert_eq!(node, word(&after, kept));
            prop_assert!(start || list == 0);
        }
    }

    /// Any model for the track, any for the sky or none.
    #[test]
    fn func_80030C98(seed: u64, cursor in heap(), track in model(), b in more(), sky in more()) {
        let _rom = install_rom_doubles();
        let mut s = state(seed, cursor);
        let b = parts_for(&s, track, b);
        for (a, v) in [(0x800A_284C, track), (0x800A_2850, b), (0x800A_2854, sky)] {
            wr(&mut s, a, v);
        }
        let after = run("func_80030C98", misc::func_80030C98, &s)?;
        let drawn = word(&after, 0x8012_0DF0 + 0x168);
        // The models' first nodes (0 for the ROM's model 0).
        let first = load(&mut s, track);
        load(&mut s, b);
        let heads = [first, load(&mut s, sky)];
        if sky as i32 >= 0 {
            prop_assert_eq!(drawn, 0x8011_AC60);
            prop_assert_eq!((kind(&after, drawn), word(&after, drawn + 0x14)), (0x5064, 2));
            let nodes = [0, 4].map(|k| word(&after, word(&after, drawn + 0x18) + k));
            prop_assert_eq!(nodes, heads.map(|h| word(&after, h)));
        } else {
            prop_assert_eq!(drawn, word(&after, heads[0]));
        }
    }
}

// ---- func_80007D44: a bank of sounds ----

const VOICES: u32 = 0x8009_A32C;
const COMMON: u32 = 0x8009_A388;

/// The bytes of the ROM, the address of its samples, its slot.
fn bank(s: &State, k: u32, i: u32) -> (core::ops::Range<usize>, u32, u32) {
    let (pairs, samples, slot, i) = match k {
        0 => (0x8009_A3A8, 0x8009_A460, VOICES, i),
        1 => (0x8009_A4BC, 0x8009_A574, VOICES, i),
        _ => (0x8009_A5D0, 0x8009_A688, COMMON, k),
    };
    (word(s, pairs + 8 * i) as usize..word(s, pairs + 8 * i + 4) as usize, word(s, samples + 4 * i), slot + 4 * i)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(192))]

    /// Every bank of the ROM; there already, or with no room for it.
    #[test]
    fn func_80007D44(seed: u64, cursor in heap(), (k, i) in prop_oneof![(0u32..2, 0u32..23), (2u32..8, any::<u32>())], kept in prop_oneof![4 => Just(0u32), 1 => 1u32..u32::MAX], full in prop::bool::weighted(0.1)) {
        let _rom = install_rom_doubles();
        let mut s = state(seed, if full { HEAP_8MB.end - 0x40 } else { cursor });
        let (bytes, samples, slot) = bank(&s, k, i);
        wr(&mut s, slot, kept);
        (s.ctx.gpr[A0], s.ctx.gpr[A1]) = (sext(k), sext(i));
        let after = run("func_80007D44", misc::func_80007D44, &s)?;
        if kept != 0 || full {
            prop_assert_eq!((word(&after, slot), word(&after, CURSORS)), (kept, word(&s, CURSORS)));
            return Ok(());
        }
        let block = (word(&s, CURSORS) + 15) & !15;
        prop_assert_eq!(word(&after, CURSORS), word(&s, CURSORS) + bytes.len() as u32 + 16);
        // The file's first bank, its offset made an address; one of its waves
        // starts where the samples do.
        let rom = u32::from_be_bytes(baserom()[bytes.start + 4..][..4].try_into().unwrap());
        prop_assert_eq!((word(&after, block) >> 16, word(&after, slot)), (0x4231, block + rom));
        prop_assert!((block..block + bytes.len() as u32).step_by(4).any(|a| word(&after, a) == samples));
    }
}

// ---- func_80045694: the six pods of a menu's screen ----

const SCREEN: u32 = 0x8014_6000;
const CHANGES: u32 = 0x8014_7D00;
const OLD: u32 = 0x8014_9000;
const OTHER: u32 = 0x8014_9100;
/// The menu's nodes that take the models' as children: three for each pod,
/// 0x30 bytes and four children.
const PARENTS: u32 = 0x8014_8000;

fn parent(i: u32, k: u32) -> u32 {
    PARENTS + 0x40 * (3 * i + k)
}

/// The models of each state (the first gets the second's parts).
const PODS: [(u32, u32, u32); 8] = [(0, 2, 0), (1, 4, 3), (2, 6, 5), (3, 8, 7), (4, 9, 0xA), (5, 0xC, 0xB), (0xA, 0x16, 0x15), (0xB, 0x18, 0x17)];

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    /// Any states, some with their top bits set; for each of the three nodes a
    /// parent, or none, with some of its children the word to be replaced.
    #[test]
    fn func_80045694(seed: u64, states in prop::array::uniform6((prop_oneof![8 => prop::sample::select(&PODS[..]).prop_map(|x| x.0), 1 => Just(u32::MAX), 2 => 0u32..0x70, 1 => any::<u32>()], prop_oneof![3 => Just(0u32), 1 => 0u32..15])),
        changes in prop::array::uniform6((prop::array::uniform3(0u32..6), prop::array::uniform3(0u32..16), any::<bool>()))) {
        let _rom = install_rom_doubles();
        let mut s = state(seed, HEAP_8MB.cursor);
        s.randomise_memory(seed ^ 0x5694, SCREEN, 0x1C00);
        s.randomise_memory(seed ^ 0x5695, CHANGES, 0x180);
        s.randomise_memory(seed ^ 0x5696, SP_AT - 0x120, 0x120);
        let mut w = s.clone();
        let mut loaded = vec![];
        for (i, &(state, top)) in states.iter().enumerate() {
            let i = i as u32;
            let whole = if state == u32::MAX { state } else { state & 0xFFF_FFFF | top << 28 };
            wr(&mut s, SCREEN + 0xD4 + 4 * i, whole);
            let known = (whole != u32::MAX).then_some(whole & 0xFFF_FFFF).and_then(|x| PODS.iter().find(|p| p.0 == x));
            let list = CHANGES + 0x40 * i;
            wr(&mut s, SCREEN + 0xEC + 4 * i, list);
            let first = known.map(|&(_, a, b)| {
                let a = load(&mut w, a);
                load(&mut w, b);
                a
            });
            loaded.push((whole, first));
            let (count, old, shown) = changes[i as usize];
            wr(&mut s, list + 0x30, if shown { seed as u32 | 1 } else { 0 });
            for k in 0..3 {
                let (n, node) = (count[k as usize], parent(i, k));
                wr(&mut s, node, 0x5064);
                wr(&mut s, node + 0x14, n.min(4));
                wr(&mut s, node + 0x18, node + 0x30);
                for j in 0..4 {
                    wr(&mut s, node + 0x30 + 4 * j, if old[k as usize] >> j & 1 != 0 { OLD } else { OTHER });
                }
                wr(&mut s, list + 0x10 * k, if n == 5 { 0 } else { node });
                wr(&mut s, list + 0x10 * k + 4, OLD);
            }
        }
        s.ctx.gpr[A0] = sext(SCREEN);
        let after = run("func_80045694", misc::func_80045694, &s)?;
        for (i, &(whole, first)) in loaded.iter().enumerate() {
            let i = i as u32;
            let Some(first) = first else {
                prop_assert_eq!(word(&after, SCREEN + 0xD4 + 4 * i), u32::MAX);
                prop_assert_eq!(word(&after, SCREEN + 0xEC + 4 * i), if whole == u32::MAX { 0 } else { CHANGES + 0x40 * i });
                continue;
            };
            prop_assert_eq!(word(&after, SCREEN + 0xD4 + 4 * i), whole & 0xFFF_FFFF);
            for (record, part) in [(0x10A8 + 0x108 * i, 0xFC), (0x1100 + 0x108 * i, 0xF8), (0x1158 + 0x108 * i, 0x100), (0x1724 + 0xB0 * i, 0x28), (0x177C + 0xB0 * i, 0x2C)] {
                prop_assert_eq!(word(&after, SCREEN + record), 1);
                prop_assert_eq!(word(&after, SCREEN + record + 4), first + part);
            }
            // The model's nodes are in the menu's tree.
            let (count, old, shown) = changes[i as usize];
            for (k, off) in [8, 4, 0x14].into_iter().enumerate() {
                for j in 0..4 {
                    let was = old[k] >> j & 1 != 0;
                    let want = if was && j < count[k] && count[k] < 5 { word(&after, first + off) } else if was { OLD } else { OTHER };
                    prop_assert_eq!(word(&after, parent(i, k as u32) + 0x30 + 4 * j), want);
                }
            }
            for (off, on) in [(0xF8, true), (0xFC, true), (0x100, true), (0xEC, shown)] {
                let node = word(&after, first + off);
                if node != 0 {
                    prop_assert_eq!(bits(&after, node), if on { 3 } else { 0 });
                }
            }
            let size = |off: u32, k: u32| f32::from_bits(word(&after, word(&after, first + off) + 0x1C + 16 * k));
            prop_assert_eq!([0, 1, 2].map(|k| size(4, k)), [250.0, -250.0, -250.0]);
            prop_assert_eq!([0, 1, 2].map(|k| size(8, k)), [250.0; 3]);
            prop_assert_eq!([0, 1, 2].map(|k| size(0x14, k)), [250.0; 3]);
        }
    }
}

// ---- func_8005D324: a track's sun and what falls ----

const PLAYERS: u32 = 0x800A_52BC;
/// The records of what falls.
const FALLING: u32 = 0x800D_6140;

proptest! {
    #![proptest_config(ProptestConfig::with_cases(192))]

    /// Every kind of track and weather, for any number of players.
    #[test]
    fn func_8005D324(seed: u64, cursor in heap(), kind in prop_oneof![8 => 0u32..9, 4 => prop::sample::select(vec![0u32, 1, 4]), 1 => any::<u32>()], weather in prop_oneof![8 => 0u32..5, 1 => any::<u32>()], players in prop_oneof![8 => 0u32..2, 1 => 2u32..5, 1 => any::<u32>()]) {
        let _rom = install_rom_doubles();
        let mut s = state(seed, cursor);
        s.randomise_memory(seed ^ 0xD324, SP_AT - 0x200, 0x200);
        wr(&mut s, PLAYERS, players);
        // The records turned off, if nothing falls: what fell before.
        for k in 0..80 {
            wr(&mut s, FALLING + 4 * k, 0x56 + (7 * k + seed as u32 % 80) % 80);
        }
        // Whether something fell, and how large.
        wr(&mut s, 0x8009_B870, (seed as u32 & 1) << 24);
        wr(&mut s, 0x8009_B880, seed as u32);
        (s.ctx.gpr[A0], s.ctx.gpr[A1]) = (sext(kind), sext(weather));
        let after = run("func_8005D324", misc::func_8005D324, &s)?;
        if players as i32 >= 2 {
            prop_assert_eq!(word(&after, 0x8009_B810), 0);
            for a in (RECORDS..RECORDS + 0x20 * 200).step_by(4) {
                prop_assert_eq!(word(&after, a), word(&s, a));
            }
            return Ok(());
        }
        if kind != 5 && kind != 7 {
            picture(&after, 0x44, 0x56, 0x1E00)?;
            picture(&after, 0x46, 0x1C, 0x1E00)?;
            for id in 0x47..0x4E {
                picture(&after, id, 0x6D, 0x1E00)?;
            }
            if kind == 0 {
                picture(&after, 0x45, 0x56, 0x1E00)?;
                picture(&after, 0x4E, 0x1C, 0x1E00)?;
                for id in 0x4F..0x56 {
                    picture(&after, id, 0x6D, 0x1E00)?;
                }
            }
        }
        let falls = matches!(kind, 1 | 4) && weather != 3;
        prop_assert_eq!(word(&after, 0x8009_B870) >> 24, u32::from(falls));
        if falls {
            for id in 0x56..if kind == 1 { 0xA6 } else { 0x92 } {
                picture(&after, id, 0x6D, 0x1E00)?;
            }
        }
        if kind != 1 || weather == 3 {
            for k in 0..10 {
                picture(&after, 0x92 + k, 0x80, 0x1F00)?;
                picture(&after, 0x9C + k, 0x7F, 0x1F00)?;
                prop_assert_eq!([0x800D_5F80, 0x800D_5FA8].map(|a| word(&after, a + 4 * k)), [0x92 + k, 0x9C + k]);
            }
        }
    }
}

// ---- func_8007E0EC: a scene's moving things ----

const TRACK: u32 = 0x8014_0000;
const ANIMATIONS: u32 = 0x8011_C8F0;
const THINGS: u32 = 0x8011_C910;
const STILL: u32 = 0x8011_C930;
const ROOT: u32 = 0x8011_C950;

proptest! {
    #![proptest_config(ProptestConfig::with_cases(96))]

    /// Every scene, with a track's node or none, with the grid or without.
    #[test]
    fn func_8007E0EC(seed: u64, cursor in heap(), scene in prop_oneof![12 => 0u32..8, 1 => 8u32..10, 1 => any::<u32>()], track: bool, mode in 0u32..3) {
        let _rom = install_rom_doubles();
        let mut s = state(seed, cursor);
        s.randomise_memory(seed ^ 0xE0EC, SP_AT - 0x200, 0x200);
        s.randomise_memory(seed ^ 0xE0ED, ANIMATIONS, 0x300);
        wr(&mut s, 0x800A_5B5C, mode);
        s.randomise_memory(seed ^ 0xE0EE, 0x800A_66D0, 12);
        // A group of a mesh without triangles, a hole and an empty group.
        let nodes = [TRACK, TRACK + 0x100, TRACK + 0x200];
        for (n, kind, count) in [(nodes[0], 0x5064, 3), (nodes[1], 0x3064, 0), (nodes[2], 0x5064, 0)] {
            for k in 0..0x20 {
                wr(&mut s, n + 4 * k, (k as f32).to_bits());
            }
            for (off, v) in [(0, kind), (0x14, count), (0x18, n + 0x80)] {
                wr(&mut s, n + off, v);
            }
        }
        for (k, n) in [nodes[1], 0, nodes[2]].into_iter().enumerate() {
            wr(&mut s, nodes[0] + 0x80 + 4 * k as u32, n);
        }
        for (r, v) in [(A0, scene), (A1, seed as u32), (A2, if track { TRACK } else { 0 })] {
            s.ctx.gpr[r] = sext(v);
        }
        let after = run("func_8007E0EC", misc::func_8007E0EC, &s)?;
        prop_assert_eq!([0x800A_66D0, 0x800A_66D4, 0x800A_66D8].map(|a| word(&after, a)), [0, 0, scene]);
        prop_assert!((0..50).all(|k| word(&after, 0x8011_CA58 + 4 * k) == 0));
        let there = scene < 8;
        prop_assert_eq!(after.ctx.gpr[V0], if there { sext(ROOT) } else { 0 });
        // The places taken; those moving, in the root in this order.
        let (still, moving): (&[u32], &[u32]) = match scene {
            0 => (&[2], &[0, 1]),
            1 => (&[3, 4], &[0, 1, 2]),
            2 => (&[0], &[1]),
            4 => (&[2], &[0, 1, 3, 5]),
            5 => (&[0, 2], &[]),
            6 | 7 => (&[], &[0]),
            _ => (&[], &[]),
        };
        let thing = |k: u32| word(&after, THINGS + 4 * k);
        for k in 0..8 {
            let is = still.contains(&k);
            prop_assert_eq!(word(&after, STILL + 4 * k), if is { thing(k) } else { word(&s, STILL + 4 * k) });
            if is || moving.contains(&k) {
                prop_assert!(thing(k) > cursor);
            } else {
                prop_assert_eq!(thing(k), word(&s, THINGS + 4 * k));
            }
        }
        if there {
            prop_assert_eq!(word(&after, ROOT + 0x14), moving.len() as u32);
            for (j, &k) in moving.iter().enumerate() {
                prop_assert_eq!(word(&after, ROOT + 0x20 + 4 * j as u32), thing(k));
                prop_assert_eq!(bits(&after, thing(k)), 0);
            }
        }
        if scene == 5 {
            let size = f32::from_bits(word(&s, 0x800A_DC30));
            prop_assert_eq!([0, 0x10, 0x20].map(|k| f32::from_bits(word(&after, thing(2) + 0x1C + k))), [size; 3]);
        }
    }
}

// ---- func_8004611C: a race's closing scene ----

/// The scene's words: whether the pods are shown, the sky, the place, the
/// view's spline.
const SCENE: u32 = 0x800A_4B00;

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    /// The game's two scenes; those without the pods, the sky or the view;
    /// and other animated places, skies and splines.
    #[test]
    fn func_8004611C(seed: u64, (place, view, shown) in prop_oneof![6 => prop::sample::select(vec![(0x114u32, 0x17u32), (0x115, 0x4E)]).prop_flat_map(|(a, b)| (Just(a), Just(b), prop::bool::weighted(0.8))), 2 => (prop::sample::select(vec![0x92u32, 0x114, 0x115]), 0u32..80, Just(false))], sky in prop_oneof![3 => Just(1u32), 1 => Just(u32::MAX), 1 => model()], seen in prop::bool::weighted(0.8)) {
        let _rom = install_rom_doubles();
        let mut s = state(seed, HEAP_8MB.cursor);
        s.randomise_memory(seed ^ 0x611C, SCREEN, 0x1C00);
        s.randomise_memory(seed ^ 0x611D, SP_AT - 0x400, 0x400);
        let view = if seen { view } else { u32::MAX };
        if !seen {
            // No walker from before: its spline would be read.
            wr(&mut s, SCREEN + 0x50, 0);
        }
        for (k, v) in [u32::from(shown), sky, place, view].into_iter().enumerate() {
            wr(&mut s, SCENE + 4 * k as u32, v);
        }
        s.ctx.gpr[A0] = sext(SCREEN);
        let mut w = s.clone();
        let sky = (sky != u32::MAX).then(|| load(&mut w, sky));
        if shown {
            load(&mut w, 0x92);
        }
        let place = load(&mut w, place);
        let after = run("func_8004611C", misc::func_8004611C, &s)?;
        let group = SCREEN + 0xB94;
        prop_assert_eq!([0, 0x14, 0x18].map(|k| word(&after, group + k)), [0x5064, 6, group + 0x1C]);
        prop_assert_eq!(word(&after, 0x8012_0DF0 + 0x168), group);
        let node = |k: u32| word(&after, group + 0x1C + 4 * k);
        prop_assert_eq!([node(0), node(1)], sky.map_or([0, 0], |p| [word(&after, p + 8), word(&after, p)]));
        prop_assert_eq!([node(3), word(&after, SCREEN + 0xC8)], [word(&after, place); 2]);
        prop_assert_eq!([node(2) != 0, node(4) != 0, node(5) != 0], [shown; 3]);
        prop_assert_eq!([0xCC, 0xD0, 0xB24, 0xB6C].map(|k| word(&after, SCREEN + k)), [4, 8, 0xC, 0x10].map(|k| word(&after, place + k)));
        prop_assert_eq!(word(&after, SCREEN + 0x50), u32::from(seen));
        for i in 0..6 {
            let pod = word(&after, SCREEN + 0xEC + 4 * i);
            if shown {
                let state = word(&after, place + 0x158 + 4 * i);
                prop_assert!(pod == place + 0x14 + 0x34 * i || pod == 0 && state == u32::MAX, "{} {:#X} {:#X}", i, pod, state);
            } else {
                prop_assert_eq!(pod, word(&s, SCREEN + 0xEC + 4 * i));
            }
        }
    }
}

// ---- func_800464E8, func_80045314: a scene before the race ----

#[derive(Clone, Debug)]
struct Before {
    seed: u64,
    random: u32,
    low: u32,
    told: bool,
    height: f32,
}

fn before() -> BoxedStrategy<Before> {
    (any::<u64>(), any::<u32>(), 0u32..4, any::<bool>(), -500.0f32..500.0).prop_map(|(seed, random, low, told, height)| Before { seed, random, low, told, height }).boxed()
}

/// The heap at its level 2 from its end now on; nothing to wait for and no sound.
fn put_before(c: &Before) -> State {
    let cursor = HEAP_8MB.cursor;
    let mut s = state(c.seed, cursor);
    s.randomise_memory(c.seed ^ 0x64E8, SCREEN, 0x1C00);
    s.randomise_memory(c.seed ^ 0x64E9, SP_AT - 0x500, 0x500);
    for (a, v) in [(0x8012_0C30, c.random), (0x800A_68A0, 1), (0x8009_A2B8, 0), (0x800A_285C, u32::from(c.told)), (game::heap::LEVEL, 1 + c.low % 3), (game::heap::CURSORS + 4, cursor), (SCREEN + 0x50, c.seed as u32 | 1)] {
        wr(&mut s, a, v);
    }
    s.rdram.mem().write_u8(0x800A_6770, 1);
    for k in 0..31 {
        wr(&mut s, 0x8009_A32C + 4 * k, 0);
    }
    wr(&mut s, SCREEN + 0xB68, c.height.to_bits());
    s.ctx.gpr[A0] = sext(SCREEN);
    s
}

/// One of the two scenes is there, by a random number.
fn before_check(s: &State, after: &State) -> Result<(), TestCaseError> {
    let mut w = s.clone();
    w.ctx.gpr[SP] = sext(SP_AT - 0x600);
    w.run(game::imports::func_80082BE0);
    let below = (w.ctx.gpr[V0] as i32) < 0x4000_0000 - 0x20;
    let (figure, what) = if below { (0x114, 0x17) } else { (0x115, 0x4E) };
    prop_assert_eq!((0..4).map(|k| word(after, SCENE + 4 * k)).collect::<Vec<_>>(), [1, 1, figure, what]);
    prop_assert_eq!(word(after, game::heap::LEVEL), 2);
    prop_assert_eq!(word(after, SCREEN + 0x50), 1);
    prop_assert_eq!(word(after, SCREEN + 0x10) >> 24, 0);
    // (The place's first node, a child of the scene's.)
    let place = word(after, SCREEN + 0xC8);
    prop_assert!(place > 0x8000_0000);
    prop_assert_eq!([word(after, SCREEN + 0xBBC), word(after, 0x8012_0DF0 + 0x168)], [place, SCREEN + 0xB94]);
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    #[test]
    fn func_800464E8(c in before()) {
        let _rom = install_rom_doubles();
        let s = put_before(&c);
        let after = run("func_800464E8", misc::func_800464E8, &s)?;
        before_check(&s, &after)?;
    }

    /// The scene itself is the pool's one element.
    #[test]
    fn func_80045314(c in before(), what in prop_oneof![1 => Just(*b"Begn"), 2 => Just(*b"Load"), 1 => Just(*b"RSet"), 2 => Just(*b"Slep"), 2 => Just(*b"Wake"), 1 => any::<[u8; 4]>()]) {
        let _rom = install_rom_doubles();
        let mut s = put_before(&c);
        let (message, list) = (0x8014_9400, POOL_LIST);
        let scenes = u32::from_be_bytes(*b"Scen");
        for (a, v) in [(message, u32::from_be_bytes(what)), (message + 4, c.seed as u32), (0x800A_40F4, 7), (0x800A_40F0, 0), (POOLS, list), (list, list + 0x40), (list + 4, 0), (list + 0x40, scenes), (list + 0x48, 1), (list + 0x4C, 0x1C00), (list + 0x50, SCREEN), (list + 0x64, 0x8004_5314), (0x800A_6758, 0)] {
            wr(&mut s, a, v);
        }
        // (An element that is there.)
        let state = word(&s, SCREEN + 4) & !0x100;
        (wr(&mut s, SCREEN, scenes), wr(&mut s, SCREEN + 4, state));
        s.ctx.gpr[A1] = sext(message);
        let after = run("func_80045314", misc::func_80045314, &s)?;
        prop_assert_eq!(after.ctx.gpr[V0], u64::from([b"Begn", b"Load", b"RSet", b"Slep", b"Wake"].contains(&&what)));
        prop_assert_eq!(word(&after, SCREEN + 4), match &what {
            b"Load" | b"RSet" | b"Slep" => state | 0x1000,
            b"Wake" => state & !0x1000,
            _ => state,
        });
        match &what {
            b"Begn" => {
                before_check(&s, &after)?;
                prop_assert_eq!(word(&after, 0x800A_6758), 1);
            }
            b"Load" => {
                prop_assert_eq!([8, 0xC, 0x50, 0xC4].map(|off| word(&after, SCREEN + off)), [0; 4]);
                for m in [0x84, 0xB28] {
                    let still = (0..16).all(|k| word(&after, SCREEN + m + 4 * k) == if k % 5 == 0 { 0x3F80_0000 } else { 0 });
                    prop_assert!(still);
                }
            }
            b"Wake" => prop_assert_eq!(word(&after, 0x800A_40F0), 1),
            _ => prop_assert!((2..0x700).all(|k| word(&after, SCREEN + 4 * k) == word(&s, SCREEN + 4 * k))),
        }
    }
}
