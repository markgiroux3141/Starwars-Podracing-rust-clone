//! The saved game in the cartridge's EEPROM: read, written, looked at, mended, loaded and saved (func_80039340,
//! func_800393DC, func_8003964C, func_800396E0, func_80039768, func_80039828, func_80039890, func_800398B8,
//! func_800399F0), what is saved after a race and by a hidden name (func_80027D24, func_800280D8), and the controllers at the
//! start (func_8000C540, func_8002FCD8): game::misc. Recompiled C vs Rust; the EEPROM behind the serial interface,
//! the message queues, Count and Compare are the doubles of `difftest::hw` and `difftest::mq`; models of
//! what the EEPROM and the memory hold afterwards beside.

// Tests are named after the functions (func_80039340), capitals included.
#![allow(non_snake_case)]

use difftest::rom::baserom;
use difftest::{compare, hw, mq, State};
use game::misc;
use game::recomp::{reg::*, RecompFn};
use proptest::prelude::*;

fn word(s: &State, a: u32) -> u32 {
    s.rdram.as_words()[((a - 0x8000_0000) / 4) as usize]
}

fn byte(s: &State, a: u32) -> u8 {
    (word(s, a & !3) >> (24 - 8 * (a & 3))) as u8
}

fn bytes(s: &State, a: u32, n: u32) -> Vec<u8> {
    (0..n).map(|k| byte(s, a + k)).collect()
}

fn sext(v: u32) -> u64 {
    v as i32 as i64 as u64
}

fn wr(s: &mut State, a: u32, v: u32) {
    s.rdram.mem().write_u32(a, v);
}

fn wb(s: &mut State, a: u32, v: u8) {
    s.rdram.mem().write_u8(a, v);
}

fn put_bytes(s: &mut State, a: u32, b: &[u8]) {
    for (k, &x) in (0..).zip(b) {
        wb(s, a + k, x);
    }
}

const SP_AT: u32 = 0x8037_0000;
/// The empty list of threads that wait.
const TAIL: u32 = 0x800A_7BB0;
/// The controllers' messages: enough for all that is asked for.
const PAD_QUEUE: u32 = 0x800D_9C28;
const MESSAGES: u32 = 0x8000;
const MESSAGE_LIST: u32 = 0x8031_0000;
/// Whether the last read's answer was taken already.
const PADS_READ: u32 = 0x800A_26B8;
/// The block that is saved, the copy of what is known to be in the EEPROM, the profiles.
const SAVED: u32 = 0x8011_3680;
const KNOWN: u32 = 0x8011_3A70;
const BYTES: u32 = 0x3F0;
const PROFILE: u32 = 0x8011_3E60;
const DATA: u32 = 0x8030_2000;
const HEAD: u32 = 0x8030_1000;

/// The data segment as the ROM has it.
fn load_data(s: &mut State) {
    let rom = baserom();
    let mut m = s.rdram.mem();
    for va in (0x8009_8000u32..0x800A_E8B0).step_by(4) {
        let o = (va - 0x8000_0400 + 0x1000) as usize;
        m.write_u32(va, u32::from_be_bytes(rom[o..o + 4].try_into().unwrap()));
    }
}

fn put_queue(s: &mut State, q: u32, buffer: u32, of: u32, held: u32) {
    for (off, v) in [(0, TAIL), (4, TAIL), (8, held), (0xC, 0), (0x10, of), (0x14, buffer)] {
        wr(s, q + off, v);
    }
}

/// CRC-32, the highest bit first (0x04C11DB7), all ones before and after.
fn crc32(bytes: &[u8]) -> u32 {
    !bytes.iter().fold(u32::MAX, |c, &b| (0..8).fold(c ^ u32::from(b) << 24, |c, _| if c >> 31 != 0 { c << 1 ^ 0x04C1_1DB7 } else { c << 1 }))
}

/// A copy in the EEPROM: good, of another version, or with one byte that isn't right.
#[derive(Clone, Copy, Debug)]
enum Copy {
    Good,
    Version(u8),
    Wrong(u32, u8),
}

/// The EEPROM and the block in memory.
#[derive(Clone, Debug)]
struct Save {
    seed: u64,
    big: bool,
    busy: usize,
    fault: Option<(usize, u8)>,
    copies: [Copy; 2],
    /// Where the block isn't what is known to be there.
    differs: Vec<(u32, u8)>,
    read: bool,
    count: u32,
    step: u32,
    /// The profile's place among the saved ones, if it is one of them.
    own: Option<u8>,
}

fn save() -> BoxedStrategy<Save> {
    let copy = || prop_oneof![2 => Just(Copy::Good), 1 => prop_oneof![1 => Just(0u8), 1 => 2u8..=255].prop_map(Copy::Version), 1 => (0..BYTES, 1u8..=255).prop_map(|(a, x)| Copy::Wrong(a, x))];
    (
        (any::<u64>(), prop::bool::weighted(0.85), 0usize..3, prop_oneof![7 => Just(None), 1 => (0usize..600, prop::sample::select(vec![0x40u8, 0x80])).prop_map(Some)]),
        (copy(), copy(), prop_oneof![1 => Just(vec![]), 5 => prop::collection::vec((0..BYTES, 1u8..=255), 1..12)]),
        (any::<bool>(), any::<u32>(), 2_000_000u32..4_000_000, prop::option::weighted(0.6, 0u8..4)),
    )
        .prop_map(|((seed, big, busy, fault), (one, two, differs), (read, count, step, own))| Save { seed, big, busy, fault, copies: [one, two], differs, read, count, step, own })
        .boxed()
}

fn some_bytes(seed: u64, n: u32) -> Vec<u8> {
    let mut rng = difftest::Rng::new(seed);
    (0..n).map(|_| rng.next_u64() as u8).collect()
}

/// A block as it is saved.
fn block(seed: u64) -> Vec<u8> {
    let mut b = some_bytes(seed, BYTES);
    b[4] = 1;
    signed(b)
}

fn signed(mut b: Vec<u8>) -> Vec<u8> {
    let sum = crc32(&b[4..]);
    b[..4].copy_from_slice(&sum.to_be_bytes());
    b
}

impl Save {
    fn eeprom(&self) -> hw::Eeprom {
        let mut b = some_bytes(self.seed ^ 0xEE, 0x800);
        for (k, c) in self.copies.iter().enumerate() {
            let mut x = block(self.seed ^ 0x77 << k);
            match *c {
                Copy::Good => {}
                Copy::Version(v) => {
                    x[4] = v;
                    x = signed(x);
                }
                Copy::Wrong(a, by) => x[a as usize] ^= by,
            }
            b[0x400 * k..][..x.len()].copy_from_slice(&x);
        }
        b.truncate(if self.big { 0x800 } else { 0x200 });
        let mut e = hw::Eeprom::new(b);
        (e.busy, e.fault) = (self.busy, self.fault);
        e
    }

    /// Whether the copy is good; the EEPROM has it whole.
    fn good(&self, k: usize) -> bool {
        self.big && matches!(self.copies[k], Copy::Good)
    }

    fn state(&self) -> State {
        let mut s = State::new();
        s.randomise_registers(self.seed);
        s.ctx.gpr[SP] = sext(SP_AT);
        // (What is put by and taken back is 32 bits.)
        s.ctx.gpr[RA] ^= if self.seed & 1 != 0 { 0x5A5A_0000_0000_0000 } else { 0 };
        s.ctx.status_reg = 0x2000_FF01;
        load_data(&mut s);
        let places = [(SP_AT - 0x400, 0x480), (0x8014_9C70, 0x90), (0x8014_C510, 0x60), (DATA, 0x1000), (0x8014_D720, 0x40), (0x800D_74A0, 0x40), (0x800D_6960, 0x30)];
        for (k, (at, n)) in places.into_iter().enumerate() {
            s.randomise_memory(self.seed ^ 0x9340 ^ (k as u64) << 20, at, n);
        }
        // (The table for the sums is made when its second word is 0.)
        (wr(&mut s, TAIL, 0), wr(&mut s, 0x8011_4074, 0));
        put_queue(&mut s, PAD_QUEUE, MESSAGE_LIST, MESSAGES, MESSAGES);
        put_queue(&mut s, 0x8014_C3B8, 0x8014_C3B0, 1, 1);
        put_queue(&mut s, 0x8014_9CD8, 0x8014_9CF0, 1, 0);
        wr(&mut s, 0x800A_7EC0, 1);
        // The controllers: as they were asked last.
        (wb(&mut s, 0x8014_9CB0, self.seed as u8 & 1), wb(&mut s, 0x8014_9CB1, 1 + (self.seed >> 8) as u8 % 4));
        for (a, v) in [(0x800A_7FC0, HEAD), (HEAD, HEAD), (HEAD + 4, HEAD), (PADS_READ, u32::from(self.read)), (0x8009_A2B8, 0), (0x800A_675C, 0), (0x800A_6760, self.count)] {
            wr(&mut s, a, v);
        }
        // The block, and what is known.
        let b = block(self.seed ^ 0xB1);
        put_bytes(&mut s, KNOWN, &b);
        put_bytes(&mut s, SAVED, &b);
        for &(a, by) in &self.differs {
            let x = byte(&s, SAVED + a);
            wb(&mut s, SAVED + a, x ^ by);
        }
        s.randomise_memory(self.seed ^ 0x3E60, PROFILE, 0x2C * 12);
        (wb(&mut s, PROFILE + 4, u8::from(self.own.is_some())), wb(&mut s, PROFILE + 5, self.own.unwrap_or(7)));
        (wr(&mut s, 0x8012_0C30, (self.seed >> 13) as u32), wb(&mut s, 0x800A_6770, 1));
        s
    }

    /// The state after, and the EEPROM as it was left.
    fn run(&self, name: &str, port: RecompFn, s: &State) -> Result<(State, hw::Eeprom), TestCaseError> {
        let _q = mq::install();
        let _c = hw::install_count((0..40).map(|k| self.count.wrapping_add(k * self.step)).collect());
        let (_f, _) = hw::install_compare(true);
        let (_d, model) = hw::install_devices(&[(hw::SI_STATUS, vec![0])]);
        model.borrow_mut().has_eeprom(self.eeprom());
        let after = compare(name, port, s).map_err(|d| TestCaseError::fail(d.to_string()))?;
        let left = model.borrow().eeprom.clone().unwrap_or_else(|| self.eeprom());
        Ok((after, left))
    }
}

fn put_args(s: &mut State, args: &[u32]) {
    for (r, &v) in [A0, A1, A2, A3].into_iter().zip(args) {
        s.ctx.gpr[r] = sext(v);
    }
}

/// The bytes of the EEPROM after `was` had each of the pieces of 16 that `from` has other than `known`.
fn mended(was: &[u8], from: &[u8], known: &[u8], at: usize) -> Vec<u8> {
    let mut b = was.to_vec();
    for k in (0..BYTES as usize).step_by(16) {
        if from[k..k + 16] != known[k..k + 16] {
            b[at + k..][..16].copy_from_slice(&from[k..k + 16]);
        }
    }
    b
}

/// A new game's block, as the C's func_80039478 makes it.
fn new_block(s: &State) -> Vec<u8> {
    let mut w = s.clone();
    w.ctx.gpr[SP] = sext(SP_AT - 0x100);
    w.ctx.gpr[A0] = sext(SAVED);
    w.run(game::imports::func_80039478);
    bytes(&w, SAVED, BYTES)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    #[test]
    fn func_80039340(c in save(), at in 0u32..0x800, many in prop_oneof![1 => 0u32..0x10, 2 => 0u32..0x100], less in prop::bool::weighted(0.1)) {
        let bytes_wanted = (8 * many).min(0x800 - at) & !7;
        let mut s = c.state();
        // (Less than none is none, if there is as much before.)
        put_args(&mut s, &[DATA, at, if less { (8 * many).min(at & !7).wrapping_neg() } else { bytes_wanted }]);
        let bytes_wanted = if less { 0 } else { bytes_wanted };
        let (after, left) = c.run("func_80039340", misc::func_80039340, &s)?;
        let e = c.eeprom();
        prop_assert_eq!(&left.bytes, &e.bytes);
        prop_assert_eq!(word(&after, PADS_READ), 0);
        if c.fault.is_none() {
            let at = (at & !7) as usize;
            let all = at + bytes_wanted as usize <= e.bytes.len() || bytes_wanted == 0;
            prop_assert_eq!(after.ctx.gpr[V0], if all { 0 } else { u64::MAX });
            let there = if at < e.bytes.len() { (bytes_wanted as usize).min(e.bytes.len() - at) } else { 0 };
            prop_assert_eq!(&bytes(&after, DATA, there as u32)[..], &e.bytes[at.min(e.bytes.len())..][..there]);
            prop_assert_eq!(bytes(&after, DATA + there as u32, 0x20), bytes(&s, DATA + there as u32, 0x20));
        }
    }

    #[test]
    fn func_800393DC(c in save(), at in 0u32..0x800, many in prop_oneof![1 => 0u32..0x10, 2 => 0u32..0x100]) {
        let bytes_wanted = (8 * many).min(0x800 - at) & !7;
        let mut s = c.state();
        put_args(&mut s, &[DATA, at, bytes_wanted]);
        let (after, left) = c.run("func_800393DC", misc::func_800393DC, &s)?;
        prop_assert_eq!(word(&after, PADS_READ), 0);
        if c.fault.is_none() {
            let (at, mut want) = ((at & !7) as usize, c.eeprom().bytes);
            let there = if at < want.len() { (bytes_wanted as usize).min(want.len() - at) } else { 0 };
            if there > 0 {
                want[at..at + there].copy_from_slice(&bytes(&s, DATA, there as u32));
            }
            prop_assert_eq!(after.ctx.gpr[V0], if there == bytes_wanted as usize { 0 } else { u64::MAX });
            prop_assert_eq!(left.bytes, want);
        }
    }

    #[test]
    fn func_800396E0(c in save(), second: bool) {
        let mut s = c.state();
        put_args(&mut s, &[0x400 * u32::from(second)]);
        let (after, left) = c.run("func_800396E0", misc::func_800396E0, &s)?;
        prop_assert_eq!(left.written.len(), 0);
        if c.fault.is_none() {
            prop_assert_eq!(after.ctx.gpr[V0], u64::from(c.good(usize::from(second))));
            if c.big {
                prop_assert_eq!(&bytes(&after, SAVED, BYTES)[..], &c.eeprom().bytes[0x400 * usize::from(second)..][..BYTES as usize]);
            }
        }
    }

    #[test]
    fn func_80039768(c in save(), second: bool) {
        let mut s = c.state();
        put_args(&mut s, &[0x400 * u32::from(second)]);
        let (_, left) = c.run("func_80039768", misc::func_80039768, &s)?;
        if c.fault.is_none() && c.big {
            let want = mended(&c.eeprom().bytes, &bytes(&s, SAVED, BYTES), &bytes(&s, KNOWN, BYTES), 0x400 * usize::from(second));
            prop_assert_eq!(left.bytes, want);
        }
    }

    #[test]
    fn func_80039890(c in save()) {
        let s = c.state();
        let (_, left) = c.run("func_80039890", misc::func_80039890, &s)?;
        if c.fault.is_none() && c.big {
            let [from, known] = [SAVED, KNOWN].map(|a| bytes(&s, a, BYTES));
            let want = mended(&mended(&c.eeprom().bytes, &from, &known, 0), &from, &known, 0x400);
            prop_assert_eq!(left.bytes, want);
        }
    }

    /// Saved if it changed, unless the packs are being looked at; the checksum in any case.
    #[test]
    fn func_800398B8(c in save()) {
        let s = c.state();
        let (after, left) = c.run("func_800398B8", misc::func_800398B8, &s)?;
        saved_check(&c, &s, &after, &left)?;
    }

    /// The profile goes to its place first, if it has one.
    #[test]
    fn func_800399F0(c in save(), odd in prop::option::weighted(0.15, (prop_oneof![1 => any::<u8>(), 2 => Just(1u8)], any::<u8>()))) {
        let mut s = c.state();
        // (No place, or one that isn't there: wherever that is.)
        if let Some((has, place)) = odd {
            (wb(&mut s, PROFILE + 4, has), wb(&mut s, PROFILE + 5, place));
            c.run("func_800399F0", misc::func_800399F0, &s)?;
            return Ok(());
        }
        let (after, left) = c.run("func_800399F0", misc::func_800399F0, &s)?;
        if let Some(k) = c.own {
            let own = bytes(&s, PROFILE, 0x2C);
            put_bytes(&mut s, SAVED + 0x14 + 0x2C * u32::from(k), &own);
        }
        saved_check(&c, &s, &after, &left)?;
    }
}

/// What func_800398B8 has done with the block as it is in `s`.
fn saved_check(c: &Save, s: &State, after: &State, left: &hw::Eeprom) -> Result<(), TestCaseError> {
    let (now, known) = (bytes(s, SAVED, BYTES), bytes(s, KNOWN, BYTES));
    if c.read {
        prop_assert_eq!([bytes(after, SAVED, BYTES), bytes(after, KNOWN, BYTES)], [now, known]);
        prop_assert_eq!(left.written.len(), 0);
        return Ok(());
    }
    let want = signed(now);
    prop_assert_eq!(&bytes(after, SAVED, BYTES), &want);
    prop_assert_eq!(&bytes(after, KNOWN, BYTES), &want);
    if c.fault.is_none() && c.big {
        let e = mended(&mended(&c.eeprom().bytes, &want, &known, 0), &want, &known, 0x400);
        prop_assert_eq!(&left.bytes, &e);
    }
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    /// A new game, in both places.
    #[test]
    fn func_8003964C(c in save()) {
        let s = c.state();
        let (after, left) = c.run("func_8003964C", misc::func_8003964C, &s)?;
        match c.fault {
            Some((0, _)) => prop_assert_eq!([SAVED, KNOWN].map(|a| bytes(&after, a, BYTES)), [SAVED, KNOWN].map(|a| bytes(&s, a, BYTES))),
            Some(_) => {}
            None => new_game(&c, &s, &after, &left)?,
        }
    }

    /// What is loaded: the first copy that is good, or a new game.
    #[test]
    fn func_80039828(c in save()) {
        let s = c.state();
        let (after, left) = c.run("func_80039828", misc::func_80039828, &s)?;
        if c.fault.is_some() {
            return Ok(());
        }
        let was = c.eeprom().bytes;
        let copy = |k: usize| was[0x400 * k..][..BYTES as usize].to_vec();
        if c.good(0) || c.good(1) {
            let k = usize::from(!c.good(0));
            prop_assert_eq!([SAVED, KNOWN].map(|a| bytes(&after, a, BYTES)), [copy(k), copy(k)]);
            let want = if k == 0 { was.clone() } else { mended(&was, &copy(1), &bytes(&s, KNOWN, BYTES), 0) };
            prop_assert_eq!(left.bytes, want);
        } else {
            new_game(&c, &s, &after, &left)?;
        }
    }
}

fn new_game(c: &Save, s: &State, after: &State, left: &hw::Eeprom) -> Result<(), TestCaseError> {
    let want = new_block(s);
    prop_assert_eq!(&bytes(after, SAVED, BYTES), &want);
    prop_assert_eq!(&bytes(after, KNOWN, BYTES), &want);
    let mut e = c.eeprom().bytes;
    for at in [0, 0x400usize] {
        // (As much of it as there is room for, 8 bytes at a time.)
        let n = (BYTES as usize).min(e.len().saturating_sub(at));
        if n > 0 {
            e[at..at + n].copy_from_slice(&want[..n]);
        }
    }
    prop_assert_eq!(&left.bytes, &e);
    Ok(())
}

// ---- what is saved, and when ----

/// The droids' work after a race, on a copy: which parts are worn, what the droids mend. `None` if it goes on for
/// ever (all is whole, and the droids aren't done).
fn worn(s: &State) -> Option<Vec<u8>> {
    let mut x = word(s, 0x8012_0C30);
    let mut random = |below: f32| {
        x = x.wrapping_mul(0x41C6_4E6D).wrapping_add(0x3039);
        let r = if x == 0x8000_0000 { 0 } else { (x as i32).abs() };
        (r as f32 / 2_147_483_648.0 * below) as i32
    };
    let mut own = bytes(s, PROFILE, 0x2C);
    let part = 0x1D;
    let health = 0x24;
    if own[part..part + 7].iter().all(|&x| x == 0) {
        return Some(own);
    }
    let portion = |random: &mut dyn FnMut(f32) -> i32| random(52.0) + 25;
    let mut damage = ((f32::from_bits(word(s, 0x8011_9010)) * 255.0) as i32).min(0x5FA);
    loop {
        let by = portion(&mut random);
        if damage < by {
            break;
        }
        // (The number can be 7: the first part's health is then what is worn, if it isn't 0.)
        let k = random(7.0) as usize;
        if own[part + k] != 0 {
            own[health + k] = (i32::from(own[health + k]) - by).max(0) as u8;
        }
        damage -= by;
    }
    for k in 0..7 {
        if own[part + k] == 0 {
            own[health + k] = 0xFF;
        }
    }
    let missing: i32 = own[health..health + 7].iter().map(|&h| 255 - i32::from(h)).sum();
    let mut work = 255 * i32::from(own[0x1C]);
    if work >= missing {
        own[health..health + 7].fill(0xFF);
        return Some(own);
    }
    let mut tries = 0;
    loop {
        let by = portion(&mut random);
        if work < by {
            return Some(own);
        }
        let k = random(7.0) as usize;
        let h = i32::from(own[health + k]);
        if h < 255 {
            if 255 - h >= by {
                own[health + k] = (h + by) as u8;
                work -= by;
            } else {
                own[health + k] = 0xFF;
                work -= (by + h - 255) & 0xFF;
            }
        }
        tries += 1;
        if tries > 3000 {
            return None;
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1024))]

    /// (6.005 of damage is one more than is taken at most.)
    #[test]
    fn func_80027D24(c in save(), damage in prop_oneof![1 => Just(0.0f32), 5 => 0.0f32..7.0, 1 => -1.0f32..0.0, 1 => 5.0f32..100.0, 3 => Just(6.005f32)], levels in prop::array::uniform7(prop_oneof![1 => Just(0u8), 3 => 1u8..6]), health in prop::array::uniform7(prop_oneof![2 => Just(0xFFu8), 2 => any::<u8>()]), droids in prop_oneof![6 => 0u8..5, 1 => any::<u8>()], all_new in prop::bool::weighted(0.1)) {
        let mut s = c.state();
        put_bytes(&mut s, PROFILE + 0x1D, &if all_new { [0; 7] } else { levels });
        put_bytes(&mut s, PROFILE + 0x24, &health);
        wb(&mut s, PROFILE + 0x1C, droids);
        wr(&mut s, 0x8011_9010, damage.to_bits());
        let Some(want) = worn(&s) else { return Ok(()) };
        let (after, _) = c.run("func_80027D24", misc::func_80027D24, &s)?;
        prop_assert_eq!(bytes(&after, PROFILE, 0x2C), want);
    }

    /// All there is, once.
    #[test]
    fn func_800280D8(c in save(), done in prop_oneof![3 => Just(0u32), 1 => any::<u32>()], free in prop::array::uniform4(any::<bool>()), settings: u32) {
        let mut s = c.state();
        wr(&mut s, 0x800A_25F4, done);
        wr(&mut s, SAVED + 8, settings);
        for (k, f) in (0..).zip(free) {
            wb(&mut s, SAVED + 0x1B + 0x2C * k, if f { 0xFF } else { c.seed as u8 % 23 });
        }
        let (after, left) = c.run("func_800280D8", misc::func_800280D8, &s)?;
        prop_assert_eq!(f32::from_bits(word(&after, 0x800A_4A90)), 3.0);
        if done != 0 {
            prop_assert_eq!(bytes(&after, SAVED, BYTES), bytes(&s, SAVED, BYTES));
            prop_assert_eq!(left.written.len(), 0);
            return Ok(());
        }
        let mut want = s.clone();
        put_bytes(&mut want, SAVED + 0xC, &[0xFF, 0xFF, 0xFF, 0xF, 0xF, 0xFF, 0xFF, 0xFF]);
        put_bytes(&mut want, PROFILE + 8, &[0xFF, 0xFF, 0xFF, 0xF]);
        wr(&mut want, PROFILE + 0x14, 0x0FFF_FFFF);
        wr(&mut want, SAVED + 8, settings | 0x20);
        if let Some(k) = (0..4).rev().find(|&k| free[k as usize]) {
            let r = SAVED + 0x14 + 0x2C * k;
            put_bytes(&mut want, r, b"DBG");
            for (off, v) in [(4, 1), (7, 0), (8, 0x7F), (9, 0x7F), (0xA, 0x7F), (0xB, 0xF)] {
                wb(&mut want, r + off, v);
            }
            (wr(&mut want, r + 0x14, 0x0FFF_FFFF), wr(&mut want, r + 0x18, 40000));
        }
        if let Some(k) = c.own {
            let own = bytes(&want, PROFILE, 0x2C);
            put_bytes(&mut want, SAVED + 0x14 + 0x2C * u32::from(k), &own);
        }
        prop_assert_eq!(bytes(&after, PROFILE, 0x2C), bytes(&want, PROFILE, 0x2C));
        prop_assert_eq!(&bytes(&after, SAVED + 4, BYTES - 4), &bytes(&want, SAVED + 4, BYTES - 4));
    }
}

// ---- the start ----

/// The controllers' answers at the start: 8 bytes each.
fn pads() -> BoxedStrategy<[u8; 64]> {
    (prop::array::uniform32(any::<[u8; 2]>()), prop::array::uniform4(prop_oneof![3 => 0u8..0x40, 1 => any::<u8>()]))
        .prop_map(|(b, wrong)| {
            let mut b: [u8; 64] = b.as_flattened().try_into().unwrap();
            for k in 0..4 {
                b[8 * k + 2] = wrong[k];
            }
            b
        })
        .boxed()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    #[test]
    fn func_8000C540(c in save(), b in pads(), more in pads(), before in prop::bool::weighted(0.2), status: u32) {
        let _q = mq::install();
        let _c = hw::install_count(vec![c.count, c.count.wrapping_add(0x40)]);
        let (_f, _) = hw::install_compare(true);
        let (_d, _) = hw::install_devices_answering(&[(hw::SI_STATUS, vec![0])], &[b, more]);
        let mut s = c.state();
        (wr(&mut s, 0x800A_69B0, u32::from(before)), wr(&mut s, 0x800D_697C, status));
        put_args(&mut s, &[PAD_QUEUE, c.seed as u32]);
        let after = compare("func_8000C540", misc::func_8000C540, &s).map_err(|d| TestCaseError::fail(d.to_string()))?;
        let there = byte(&after, 0x800A_26D0) & 1 != 0;
        let pack = byte(&after, 0x800D_74B2) & 1 != 0;
        if !before {
            prop_assert_eq!(there, b[2] & 0xC0 == 0);
            if there {
                prop_assert_eq!(pack, b[6] & 1 != 0);
            }
        }
        prop_assert_eq!(after.ctx.gpr[V0], if pack { 2 } else { 0 });
        prop_assert_eq!(word(&after, 0x800D_697C), if there { status } else { status | 0x1000 });
    }

    /// The queues, the controllers, the picture. The serial interface says when it is done and the video interface when a
    /// picture is at its end, on the queues made here.
    #[test]
    fn func_8002FCD8(c in save(), b in pads(), more in pads(), before in prop::bool::weighted(0.2), television in 0u32..3, large: bool, was in 0u32..16) {
        let _q = mq::install_waking(0x800D_9C10, 3);
        let _c = hw::install_count(vec![c.count, c.count.wrapping_add(0x40)]);
        let (_f, _) = hw::install_compare(true);
        let (_i, _) = hw::install_int_mask(0x3F);
        let (_d, model) = hw::install_devices_answering(&[(hw::SI_STATUS, vec![0])], &[b, more]);
        model.borrow_mut().si_says(PAD_QUEUE, 7);
        let mut s = c.state();
        wr(&mut s, 0x800A_69B0, u32::from(before));
        s.randomise_memory(c.seed ^ 0xFCD8, 0x800D_9BE0, 0x200);
        s.randomise_memory(c.seed ^ 0xFCD9, 0x8011_4470, 0xC0);
        s.rdram.mem().write_u16(0x8011_4484, (c.seed >> 32) as u16 % 14);
        for (a, v) in [(0x8000_0300, television), (0x8000_0318, if large { 0x80_0000 } else { 0x40_0000 }), (0x800A_40F0, 7), (0x800A_40F4, was), (game::pools::POOLS, 0x8030_0000), (0x8030_0000, 0)] {
            wr(&mut s, a, v);
        }
        let after = compare("func_8002FCD8", misc::func_8002FCD8, &s).map_err(|d| TestCaseError::fail(d.to_string()))?;
        for (q, buffer, of) in [(0x800D_9BF8u32, 0x800D_9C88u32, 0x32), (0x800D_9C10, 0x800D_9D50, 1), (0x800D_9C70, 0x800D_9D54, 1), (PAD_QUEUE, 0x800D_9D58, 0x10)] {
            prop_assert_eq!([word(&after, q + 0x10), word(&after, q + 0x14)], [of, buffer]);
        }
        prop_assert_eq!([word(&after, 0x800A_40F0), word(&after, 0x800A_40F4)], [0; 2]);
        prop_assert_eq!(word(&after, PAD_QUEUE + 8), 0);
    }
}

// ---- func_8004EA08: what the menus start from ----

const MENU: u32 = 0x8014_5000;
const PLANETS: u32 = 0x800D_6DD8;
const MOONS: u32 = 0x8011_9670;

fn rf(s: &State, a: u32) -> f32 {
    f32::from_bits(word(s, a))
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    /// In half of the cases one of the random numbers is an eighth or five of them of 2^31: a turn of just 45 or 225 degrees, if it is
    /// a turn's.
    #[test]
    fn func_8004EA08(c in save(), tracks in prop_oneof![1 => Just(None), 2 => prop::array::uniform8(0u32..4).prop_map(Some)], ends: bool, just in prop::option::of((1u32..60, any::<bool>()))) {
        let mut s = c.state();
        wr(&mut s, 0x800A_4BE8, c.seed as u32);
        if let Some((n, more)) = just {
            // (The generator, n steps back.)
            let x = (0..n).fold(if more { 5u32 << 28 } else { 1 << 28 }, |x, _| x.wrapping_sub(0x3039).wrapping_mul(0xEEB9_EB65));
            wr(&mut s, 0x8012_0C30, x);
        }
        for (k, (a, n)) in (0..).zip([(MENU, 0x100), (0x8011_8F90, 0x88 * 13), (PLANETS, 0x5C * 8), (MOONS, 0x18 * 26), (0x8011_A200, 0xA40)]) {
            s.randomise_memory(c.seed ^ 0xEA08 << k, a, n);
        }
        if let Some(mut tracks) = tracks {
            // (The last with none: what is left in the registers is another's.)
            tracks[7] = if ends { 0 } else { tracks[7] };
            for (k, n) in (0..).zip(tracks) {
                wr(&mut s, 0x800A_5228 + 4 * k, n);
            }
        }
        s.ctx.gpr[A0] = sext(MENU);
        let (after, _) = c.run("func_8004EA08", misc::func_8004EA08, &s)?;
        let mut next = 0;
        for k in 0..8 {
            let (planet, n) = (PLANETS + 0x5C * k, word(&s, 0x800A_5228 + 4 * k));
            let want = if n == 0 { [u32::MAX, u32::MAX - 1] } else { [next, next + n - 1] };
            prop_assert_eq!([word(&after, planet), word(&after, planet + 4)], want);
            let turn = rf(&after, planet + 8);
            prop_assert!((0.0..=450.0).contains(&turn) && (k == 6 || !(45.0 < turn && turn < 135.0 || 225.0 < turn && turn < 315.0)));
            for j in next..next + n {
                let far = 65.0 + 40.0 * (j - next) as f32;
                let moon = MOONS + 0x18 * j;
                // (A sign can be 3.)
                prop_assert!([0, 4].iter().all(|off| (far..=3.0 * (far + 10.0)).contains(&rf(&after, moon + off).abs())));
            }
            next += n;
        }
        prop_assert_eq!([word(&after, 0x800A_4BE8), word(&after, MENU + 0x68), word(&after, MENU + 0x10)], [0, u32::MAX, u32::MAX]);
        prop_assert_eq!(bytes(&after, MENU + 0xCC, 3), vec![0, 1, 2]);
        prop_assert!((0..12).all(|k| word(&after, 0x8011_8F90 + 0x88 * k) == u32::MAX && word(&after, 0x8011_8F90 + 0x88 * k + 0x74) == 0));
    }
}
