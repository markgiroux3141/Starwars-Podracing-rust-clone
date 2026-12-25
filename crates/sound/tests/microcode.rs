//! The mixer against the console's own microcode, taken out of the user's ROM (`baserom.z64`; without it nothing is compared, and the
//! tests say so) and run on the chip's instructions.

use proptest::prelude::*;
use sound::{chip::Chip, mixer::Mixer};

/// RDRAM's words here; the microcode at the end.
const WORDS: usize = 0x4_0000;
const BOOT: u32 = 0xF_0000;
const TEXT: u32 = 0xF_1000;
const DATA: u32 = 0xF_2000;
const LIST: u32 = 0xE_0000;

/// Where the ROM has the boot code, the microcode and its data, and how many bytes of each count.
const PARTS: [(usize, usize, u32); 3] = [(0x9_8BF0, 0xD0, BOOT), (0x9_A050, 0x1000, TEXT), (0xA_F1F0, 0x2C0, DATA)];

fn rom() -> Option<Vec<u8>> {
    let file = concat!(env!("CARGO_MANIFEST_DIR"), "/../../baserom.z64");
    let rom = std::fs::read(file).ok();
    if rom.is_none() {
        println!("SKIPPED: there is no baserom.z64");
    }
    rom
}

fn with_microcode(words: &mut [u32], rom: &[u8]) {
    words[BOOT as usize / 4..].fill(0);
    for (from, n, to) in PARTS {
        for k in 0..n / 4 {
            words[to as usize / 4 + k] = u32::from_be_bytes(rom[from + 4 * k..from + 4 * k + 4].try_into().unwrap());
        }
    }
}

fn task(bytes: u32) -> [u32; 16] {
    [2, 0, BOOT, 0xD0, TEXT, 0x1000, DATA, 0x800, 0, 0, 0, 0, LIST, bytes, 0, 0]
}

/// The list on both, one after the other from the same RDRAM; the first word that differs.
fn compare(rom: &[u8], mut words: Vec<u32>, lists: &[Vec<[u32; 2]>]) -> Result<(), String> {
    with_microcode(&mut words, rom);
    let mut ours = words.clone();
    let (mut chip, mut mixer) = (Chip::default(), Mixer::default());
    for (n, list) in lists.iter().enumerate() {
        for w in [&mut words, &mut ours] {
            for (k, c) in list.iter().enumerate() {
                w[LIST as usize / 4 + 2 * k..][..2].copy_from_slice(c);
            }
        }
        chip.run(&mut words, &task(list.len() as u32 * 8));
        mixer.run(&mut ours, &task(list.len() as u32 * 8));
        if let Some(k) = (0..WORDS).find(|&k| words[k] != ours[k]) {
            return Err(format!("list {n}: at {:#x} the chip has {:08x}, the mixer {:08x}", 4 * k, words[k], ours[k]));
        }
        if let Some(k) = (0x5C0..0xF90).find(|&k| chip.data[k] != mixer.data[k]) {
            return Err(format!("list {n}: in its own memory at {k:#x} (buffer {:#x}) the chip has {:02x}, the mixer {:02x}", k - 0x5C0, chip.data[k], mixer.data[k]));
        }
    }
    Ok(())
}

/// Numbers with the ends of their range more often than chance has them.
fn half() -> impl Strategy<Value = u16> {
    prop_oneof![4 => any::<u16>(), 1 => prop::sample::select(vec![0, 1, 0x7FFF, 0x8000, 0x8001, 0xFFFF, 0x4000, 0xC000]), 2 => 0u16..0x800]
}

fn memory() -> impl Strategy<Value = Vec<u32>> {
    // (Loud, quiet, and at the ends: by pieces of 64 words, repeated all over.)
    let piece = prop_oneof![
        prop::collection::vec(any::<u32>(), 64),
        prop::collection::vec((half(), half()).prop_map(|(a, b)| u32::from(a) << 16 | u32::from(b)), 64),
        prop::collection::vec((-600i16..600, -600i16..600).prop_map(|(a, b)| (a as u16 as u32) << 16 | b as u16 as u32), 64),
    ];
    prop::collection::vec(piece, 7).prop_map(|p| {
        let all = p.concat();
        let mut words: Vec<u32> = (0..WORDS).map(|k| all[(k + k / all.len() * 5) % all.len()]).collect();
        // (How many bytes a voice reads again: below 16, as the microcode leaves it.)
        (0..PLACES).for_each(|k| words[(PITCHES + 0x20 * k) as usize / 4 + 2] &= 0xFFFF_000E);
        words
    })
}

/// A buffer's place of 16 bytes' steps, below `to`.
fn row(to: u32) -> impl Strategy<Value = u32> {
    (0..to / 16).prop_map(|k| 16 * k)
}

/// Somewhere in RDRAM where samples or states are, 16 bytes a place.
fn ram() -> impl Strategy<Value = u32> {
    (0u32..0x400).prop_map(|k| 0x1000 + 0x60 * k & !7)
}

/// The states of voices that change their pitch, which nothing else writes to.
const PITCHES: u32 = 0x3_0000;
const PLACES: u32 = 0x40;

fn pitch_state() -> impl Strategy<Value = u32> {
    (0..PLACES).prop_map(|k| PITCHES + 0x20 * k)
}

/// A few commands that belong together, with buffers that don't lie over each other where the order of reading would count.
fn commands() -> impl Strategy<Value = Vec<[u32; 2]>> {
    let set = |flags: u32, a: u32, b: u32, c: u32| [0x0800_0000 | flags << 16 | a, b << 16 | c];
    let side = prop_oneof![Just((0x4000u32, 0x4000u32)), (half(), half()).prop_map(|(a, b)| (a.into(), b.into()))];
    prop_oneof![
        // Into a buffer, between two, out of one.
        (row(0x700), 1u32..0x150, ram()).prop_map(move |(at, n, ram)| vec![set(0, at, at, n), [0x0400_0000, ram]]),
        (row(0x700), 1u32..0x150, ram()).prop_map(move |(at, n, ram)| vec![set(0, at, at, n), [0x0600_0000, ram]]),
        (row(0x700), 0u32..0x150).prop_map(|(at, n)| vec![[0x0200_0000 | at, n]]),
        (row(0x300), row(0x300), 0u32..0x150).prop_map(|(a, b, n)| vec![[0x0A00_0000 | a, 0x400 + b << 16 | n]]),
        (1u32..16, any::<u32>(), row(0x700), 1u32..0x150, ram())
            .prop_map(move |(k, v, at, n, ram)| vec![[0x0700_0000, k << 24 | v & 0x7F8], set(0, at, at, n), [0x0400_0000, k << 24 | ram]]),
        // Samples unpacked.
        (ram(), 0u32..0x80, 0u32..0x141, 0u32..4, ram(), ram())
            .prop_map(move |(book, from, n, flags, state, again)| vec![[0x0B00_0080, book], set(0, from, 0x140, n), [0x0F00_0000, again], [0x0100_0000 | flags << 16, state]]),
        // Another pitch. (Not begun and gone on with at once: it would read again as many bytes as some other command left there.)
        (0x10u32..0x90, 0u32..0x141, 0u32..3, half(), pitch_state()).prop_map(move |(from, n, flags, pitch, state)| {
            vec![set(0, from & !1, 0x580, n), [0x0500_0000 | flags << 16 | u32::from(pitch), state]]
        }),
        // Into the sums, with or without an echo.
        ((half(), half()), (half(), half(), half()), (half(), half(), half()), side, (any::<bool>(), any::<bool>()), row(0x100), 0u32..0x141, ram()).prop_map(
            move |(from, left, right, gains, (init, echo), at, n, state)| {
                let rate = |r: (u16, u16, u16), far: bool| u32::from(if far { r.1 } else { r.1 % 3 }) << 16 | u32::from(r.2);
                let (flags, far) = (u32::from(init) | u32::from(echo) << 3, from.0 % 4 == 0);
                vec![
                    set(0, at, 0x240, n),
                    set(8, 0x380, 0x4C0, 0x600),
                    [0x0906_0000 | u32::from(from.0), 0],
                    [0x0904_0000 | u32::from(from.1), 0],
                    [0x0902_0000 | u32::from(left.0), rate(left, far)],
                    [0x0900_0000 | u32::from(right.0), rate(right, far)],
                    [0x0908_0000 | gains.0, gains.1],
                    [0x0300_0000 | flags << 16, state],
                ]
            }
        ),
        (half(), row(0x200), row(0x200), 0u32..0x141).prop_map(move |(gain, a, b, n)| vec![set(0, 0, 0, n), [0x0C00_0000 | u32::from(gain), a << 16 | 0x400 + b]]),
        (row(0x100), row(0x100), 0u32..0x141).prop_map(move |(a, b, n)| vec![set(0, 0, 0x480, n), [0x0D00_0000, a << 16 | 0x200 + b]]),
        // The echo's low pass.
        (ram(), half(), any::<bool>(), 0u32..0x141, ram())
            .prop_map(move |(book, gain, init, n, state)| vec![[0x0B00_0020, book], set(0, 0x100, 0x300, n), [0x0E00_0000 | u32::from(init) << 16 | u32::from(gain), state]]),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 1500, failure_persistence: None, ..ProptestConfig::default() })]

    #[test]
    fn as_the_microcode(words in memory(), lists in prop::collection::vec(prop::collection::vec(commands(), 1..8), 1..4)) {
        static ROM: std::sync::OnceLock<Option<Vec<u8>>> = std::sync::OnceLock::new();
        if let Some(rom) = ROM.get_or_init(rom) {
            let lists: Vec<_> = lists.into_iter().map(|l| l.concat()).collect();
            if let Err(e) = compare(rom, words, &lists) {
                prop_assert!(false, "{e}; {:08x?}", lists);
            }
        }
    }
}
