//! libultra's rumble packs and controller packs (game::libultra): the PIF's records
//! that read, write and switch them (func_8008B1B0..func_8008B424, func_80090880,
//! func_80091FD0..func_800928F0), a pack's identity and its table of pages
//! (func_80090C20..func_80091354), its files (func_80089E50..func_8008A150, func_80091B68,
//! func_80091E34, func_800926A0). Recompiled C vs Rust; the serial interface and the
//! message queues are the doubles of `difftest::hw` and `difftest::mq` in both, the
//! PIF's answers made up; a model of what the caller learns beside.

// Tests are named after the functions (func_80092050), capitals included.
#![allow(non_snake_case)]

use difftest::{compare, hw, mq, State};
use game::libultra;
use game::recomp::{reg::*, RecompFn};
use proptest::prelude::*;

fn run(name: &str, port: RecompFn, s: &State) -> Result<State, TestCaseError> {
    compare(name, port, s).map_err(|d| TestCaseError::fail(d.to_string()))
}

fn word(s: &State, a: u32) -> u32 {
    s.rdram.as_words()[((a - 0x8000_0000) / 4) as usize]
}

fn byte(s: &State, a: u32) -> u8 {
    (word(s, a & !3) >> (24 - 8 * (a & 3))) as u8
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

const SP_AT: u32 = 0x803F_0000;
const TAIL: u32 = 0x800A_7BB0;
const QUEUE: u32 = 0x8030_0000;
const ACCESS: u32 = 0x8014_C3B8;
const LAST: u32 = 0x8014_9CB0;
const LAST_CHANNEL: u32 = 0x800A_7EE0;
const PACK_RAM: u32 = 0x8014_D720;
const MOTOR_RAM: u32 = 0x8014_9DC0;
const DATA: u32 = 0x8030_2000;
const PACK: u32 = 0x8030_2100;
/// (A pack read whole, and again with each bank's tables, waits for some thousands.)
const MESSAGES: u32 = 0x8000;
const MESSAGE_LIST: u32 = 0x8038_0000;

/// The PIF's checksum of a pack's 32 bytes: a CRC with 0x85.
fn data_crc(bytes: &[u8]) -> u8 {
    let mut crc = 0u32;
    for &b in bytes.iter().chain(&[0]) {
        for bit in (0..8).rev() {
            crc = crc << 1 | u32::from(b >> bit & 1);
            if crc & 0x100 != 0 {
                crc ^= 0x185;
            }
        }
    }
    crc as u8
}

/// The PIF's answer: any bytes, of these the errors (byte 1 and 2 after the channel),
/// the status (5) and the checksum (0x26) made likely ones.
#[derive(Clone, Debug)]
struct Answer {
    bytes: [u8; 64],
    errors: [u8; 2],
    status: u8,
    /// The checksum: that of its own bytes, that of the caller's, or this.
    sum: Result<bool, u8>,
}

fn answer() -> BoxedStrategy<Answer> {
    let error = prop_oneof![5 => 0u8..0x40, 1 => any::<u8>()];
    (prop::array::uniform32(any::<[u8; 2]>()), [error.clone(), error], prop_oneof![5 => Just(1u8), 1 => 0u8..8, 1 => any::<u8>()], prop_oneof![2 => Just(Ok(true)), 2 => Just(Ok(false)), 2 => any::<u8>().prop_map(Err), 1 => Just(Err(0xEB)), 1 => Just(Err(0))])
        .prop_map(|(b, errors, status, sum)| Answer { bytes: b.as_flattened().try_into().unwrap(), errors, status, sum })
        .boxed()
}

#[derive(Clone, Debug)]
struct Case {
    seed: u64,
    channel: u32,
    answers: Vec<Answer>,
    /// What the interface's status says, one after the other: mostly not busy.
    busy: Vec<u32>,
    last: u8,
    same_channel: bool,
    made: bool,
}

fn case() -> BoxedStrategy<Case> {
    (any::<u64>(), prop_oneof![4 => 0u32..4, 1 => 4u32..8], prop::collection::vec(answer(), 1..6), prop_oneof![9 => Just(vec![0u32]), 1 => prop::collection::vec(0u32..4, 1..4)], prop_oneof![1 => 0u8..4, 1 => any::<u8>()], any::<bool>(), any::<bool>())
        .prop_map(|(seed, channel, answers, busy, last, same_channel, made)| Case { seed, channel, answers, busy, last, same_channel, made })
        .boxed()
}

/// The answers' bytes: `own` are the bytes a write sends.
fn answers(c: &Case, own: &[u8]) -> Vec<[u8; 64]> {
    let ch = c.channel as usize;
    c.answers
        .iter()
        .map(|a| {
            let mut b = a.bytes;
            (b[ch + 1], b[ch + 2], b[ch + 5]) = (a.errors[0], a.errors[1], a.status);
            let sum = match a.sum {
                Ok(true) => data_crc(&b[ch + 6..ch + 0x26]),
                Ok(false) => data_crc(own),
                Err(x) => x,
            };
            b[ch + 0x26] = sum;
            b
        })
        .collect()
}

fn put(c: &Case) -> State {
    let mut s = State::new();
    s.randomise_registers(c.seed);
    s.ctx.gpr[SP] = sext(SP_AT);
    s.ctx.status_reg = 0x2000_FF01;
    for (k, (at, bytes)) in [(SP_AT - 0x200, 0x240), (PACK_RAM, 0x40), (MOTOR_RAM, 0x200), (DATA, 0x200)].into_iter().enumerate() {
        s.randomise_memory(c.seed ^ 0xB424 ^ (k as u64) << 20, at, bytes);
    }
    wr(&mut s, TAIL, 0);
    for (q, buffer, of) in [(QUEUE, MESSAGE_LIST, MESSAGES), (ACCESS, 0x8014_C3B0, 1)] {
        for (off, v) in [(0, TAIL), (4, TAIL), (8, of), (0xC, 0), (0x10, of), (0x14, buffer)] {
            wr(&mut s, q + off, v);
        }
    }
    wr(&mut s, 0x800A_7EC0, u32::from(c.made));
    wb(&mut s, LAST, c.last);
    wr(&mut s, LAST_CHANNEL, if c.same_channel { c.channel } else { c.channel + 1 });
    s
}

/// The PIF as the functions see it: what it answered, the n-th time.
struct Pif {
    answers: Vec<[u8; 64]>,
    at: usize,
    channel: usize,
}

impl Pif {
    fn next(&mut self) -> [u8; 64] {
        self.at += 1;
        self.answers[(self.at - 1) % self.answers.len()]
    }

    /// The pack's status.
    fn status(&mut self) -> u32 {
        let b = self.next();
        // (With an error the status isn't written, it is what the stack held: see `plain`.)
        match b[self.channel + 5] {
            x if x & 3 == 3 => 2,
            x if x & 1 == 0 => 1,
            x if x & 4 != 0 => 4,
            _ => 0,
        }
    }

    /// Reads (`own` none) or writes a block: the result, and what was read.
    fn block(&mut self, own: Option<&[u8]>) -> (u32, Option<Vec<u8>>) {
        for _ in 0..4 {
            let b = self.next();
            let data = &b[self.channel + 6..self.channel + 0x26];
            if b[self.channel + 2] & 0xC0 != 0 {
                return (1, None);
            }
            if b[self.channel + 0x26] == data_crc(own.unwrap_or(data)) {
                return (0, own.is_none().then(|| data.to_vec()));
            }
            match self.status() {
                0 => {}
                x => return (x, None),
            }
        }
        (4, None)
    }

    /// The bank is chosen.
    fn bank(&mut self, bank: u8) -> u32 {
        self.block(Some(&[bank; 32])).0
    }
}

fn pif(c: &Case, own: &[u8]) -> Pif {
    Pif { answers: answers(c, own), at: 0, channel: c.channel as usize }
}

/// Whether the model has everything: a status answer without an error (its status isn't
/// known else), an interface that is never busy.
fn plain(c: &Case) -> bool {
    c.busy == [0] && c.answers.iter().all(|a| a.errors[0] & 0xC0 == 0)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2048))]

    #[test]
    fn func_80090880(c in case()) {
        let mut p = pif(&c, &[]);
        let _q = mq::install();
        let (_d, model) = hw::install_devices_answering(&[(hw::SI_STATUS, c.busy.clone())], &p.answers);
        let mut s = put(&c);
        (s.ctx.gpr[A0], s.ctx.gpr[A1]) = (sext(QUEUE), sext(c.channel));
        let after = run("func_80090880", libultra::func_80090880, &s)?;
        prop_assert_eq!([word(&after, QUEUE + 8), u32::from(byte(&after, 0x800A_7ED4))], [MESSAGES - 2, 0xFA]);
        if plain(&c) {
            prop_assert_eq!(after.ctx.gpr[V0], u64::from(p.status()));
            prop_assert_eq!(model.borrow().writes.len(), 4);
        }
    }

    #[test]
    fn func_80092050(c in case(), block in prop_oneof![0u32..0x800, any::<u32>()]) {
        let mut p = pif(&c, &[]);
        let _q = mq::install();
        let (_d, _) = hw::install_devices_answering(&[(hw::SI_STATUS, c.busy.clone())], &p.answers);
        let mut s = put(&c);
        for (r, v) in [(A0, QUEUE), (A1, c.channel), (A2, block), (A3, DATA)] {
            s.ctx.gpr[r] = sext(v);
        }
        let after = run("func_80092050", libultra::func_80092050, &s)?;
        prop_assert_eq!(word(&after, ACCESS + 8), 1);
        if plain(&c) {
            let (result, read) = p.block(None);
            prop_assert_eq!(after.ctx.gpr[V0], u64::from(result));
            let want = read.unwrap_or_else(|| (0..32).map(|k| byte(&s, DATA + k)).collect());
            prop_assert_eq!((0..32).map(|k| byte(&after, DATA + k)).collect::<Vec<_>>(), want);
        }
    }

    #[test]
    fn func_800928F0(c in case(), block in prop_oneof![1 => 0u32..9, 1 => 0u32..0x800, 1 => any::<u32>()], any_block in prop_oneof![1 => Just(0u32), 1 => Just(1u32), 1 => any::<u32>()]) {
        let mut s = put(&c);
        let own: Vec<u8> = (0..32).map(|k| byte(&s, DATA + k)).collect();
        let mut p = pif(&c, &own);
        let _q = mq::install();
        let (_d, model) = hw::install_devices_answering(&[(hw::SI_STATUS, c.busy.clone())], &p.answers);
        for (r, v) in [(A0, QUEUE), (A1, c.channel), (A2, block), (A3, DATA)] {
            s.ctx.gpr[r] = sext(v);
        }
        wr(&mut s, SP_AT + 0x10, any_block);
        let after = run("func_800928F0", libultra::func_800928F0, &s)?;
        prop_assert_eq!(word(&after, ACCESS + 8), 1);
        if any_block != 1 && (1..7).contains(&(block & 0xFFFF)) {
            prop_assert_eq!(after.ctx.gpr[V0], 0);
            prop_assert!(model.borrow().writes.is_empty());
        } else if plain(&c) {
            prop_assert_eq!(after.ctx.gpr[V0], u64::from(p.block(Some(&own)).0));
        }
    }

    #[test]
    fn func_80091FD0(c in case(), bank: u32) {
        let mut s = put(&c);
        let mut p = pif(&c, &[bank as u8; 32]);
        let _q = mq::install();
        let (_d, _) = hw::install_devices_answering(&[(hw::SI_STATUS, c.busy.clone())], &p.answers);
        (s.ctx.gpr[A0], s.ctx.gpr[A1]) = (sext(PACK), sext(bank));
        wr(&mut s, PACK + 4, QUEUE);
        wr(&mut s, PACK + 8, c.channel);
        let after = run("func_80091FD0", libultra::func_80091FD0, &s)?;
        if plain(&c) {
            let result = p.bank(bank as u8);
            prop_assert_eq!(after.ctx.gpr[V0], u64::from(result));
            prop_assert_eq!(byte(&after, PACK + 0x65), if result == 0 { bank as u8 } else { byte(&s, PACK + 0x65) });
        }
    }

    #[test]
    fn func_8008B318(c in case(), many in prop_oneof![4 => 0i32..12, 1 => -5i32..0], odd in 0u32..4) {
        let mut s = put(&c);
        let to = MOTOR_RAM + odd;
        (s.ctx.gpr[A0], s.ctx.gpr[A1]) = (sext(many as u32), sext(to));
        let after = run("func_8008B318", libultra::func_8008B318, &s)?;
        let at = to + many.max(0) as u32;
        prop_assert!((to..at).all(|a| byte(&after, a) == 0));
        // Block 0x600 has the checksum 0x1B.
        prop_assert_eq!([0, 1, 2, 3, 4, 5, 0x27].map(|k| byte(&after, at + k)), [0xFF, 0x23, 1, 3, 0xC0, 0x1B, 0xFE]);
        // (The rest is what the stack held.)
        prop_assert!((6..0x27).all(|k| byte(&after, at + k) == byte(&s, SP_AT - 0x50 + 0x24 + k)));
    }

    #[test]
    fn func_8008B1B0(c in case(), on in prop_oneof![1 => Just(0u32), 1 => Just(1u32), 1 => any::<u32>()], status in prop_oneof![3 => any::<u32>().prop_map(|x| x | 8), 1 => any::<u32>()]) {
        let c = Case { channel: c.channel % 4, ..c };
        let p = pif(&c, &[]);
        let _q = mq::install();
        let (_d, model) = hw::install_devices_answering(&[(hw::SI_STATUS, c.busy.clone())], &p.answers);
        let mut s = put(&c);
        for (off, v) in [(0, status), (4, QUEUE), (8, c.channel)] {
            wr(&mut s, PACK + off, v);
        }
        (s.ctx.gpr[A0], s.ctx.gpr[A1]) = (sext(PACK), sext(on));
        let after = run("func_8008B1B0", libultra::func_8008B1B0, &s)?;
        if status & 8 == 0 {
            prop_assert_eq!(after.ctx.gpr[V0], 5);
            prop_assert!(model.borrow().writes.is_empty());
            return Ok(());
        }
        prop_assert_eq!(byte(&after, LAST), 0xFE);
        if c.busy == [0] {
            let (b, ch) = (p.answers[0], c.channel as usize);
            let error = b[ch + 2] & 0xC0;
            let good = b[ch + 0x26] == if on != 0 { 0xEB } else { 0 };
            prop_assert_eq!(after.ctx.gpr[V0], if error != 0 { u64::from(error) } else if good { 0 } else { 4 });
            let ram = 0x0014_9DC0 + 0x40 * c.channel;
            let si = hw::SI_DRAM_ADDR;
            prop_assert_eq!(&model.borrow().writes, &vec![(si, ram), (si + 0x10, 0x1FC0_07C0), (si, ram), (si + 4, 0x1FC0_07C0)]);
        }
    }

    #[test]
    fn func_8008B424(c in case(), kinds in prop::collection::vec(prop_oneof![1 => Just(0xFEu8), 2 => Just(0x80u8), 1 => any::<u8>()], 5)) {
        let c = Case { channel: c.channel % 4, ..c };
        // The bank's bytes come back, the block's last byte tells the pack.
        let mut p = pif(&c, &[0xFE; 32]);
        for ((b, a), (k, kind)) in p.answers.iter_mut().zip(&c.answers).zip((0..).zip(kinds)) {
            let ch = c.channel as usize;
            b[ch + 0x25] = kind;
            b[ch + 0x26] = match a.sum {
                Ok(true) => data_crc(&b[ch + 6..ch + 0x26]),
                Ok(false) => data_crc(&[if k < 2 { 0xFE } else { 0x80 }; 32]),
                Err(x) => x,
            };
        }
        let _q = mq::install();
        let (_d, _) = hw::install_devices_answering(&[(hw::SI_STATUS, c.busy.clone())], &p.answers);
        let mut s = put(&c);
        for (r, v) in [(A0, QUEUE), (A1, PACK), (A2, c.channel)] {
            s.ctx.gpr[r] = sext(v);
        }
        let after = run("func_8008B424", libultra::func_8008B424, &s)?;
        prop_assert_eq!([word(&after, PACK + 4), word(&after, PACK + 8)], [QUEUE, c.channel]);
        let result = after.ctx.gpr[V0];
        prop_assert_eq!(word(&after, PACK), if result == 0 { 8 } else { 0 });
        if plain(&c) {
            prop_assert_eq!(result, u64::from(found(&mut p)));
        }
    }
}

/// What func_8008B424 answers.
fn found(p: &mut Pif) -> u32 {
    let four = |x: u32| if x == 2 { 4 } else { x };
    let mut x = p.bank(0xFE);
    if x == 2 {
        x = p.bank(0x80);
    }
    if x != 0 {
        return x;
    }
    for (bank, bad) in [(0u8, 0xFEu8), (0x80, 0x80)] {
        if bank != 0 {
            let x = four(p.bank(bank));
            if x != 0 {
                return x;
            }
        }
        let (x, read) = p.block(None);
        if x != 0 {
            return four(x);
        }
        let last = read.unwrap()[31];
        if (last == bad) == (bank == 0) {
            return 11;
        }
    }
    0
}

/// The pack that answers as a rumble pack does is found, and its motor's record made.
#[test]
fn func_8008B424_found() {
    let c = Case { seed: 5, channel: 2, answers: vec![], busy: vec![0], last: 7, same_channel: false, made: true };
    let block = |x: u8| {
        let mut b = [0u8; 64];
        b[8..40].fill(x);
        b[40] = data_crc(&[x; 32]);
        b
    };
    // Bank 0xFE is taken, its block has other bytes; bank 0x80 is, and its block 0x80s.
    let all = [block(0xFE), block(0), block(0x80), block(0x80)];
    let _q = mq::install();
    let (_d, _) = hw::install_devices_answering(&[(hw::SI_STATUS, vec![0])], &all);
    let mut s = put(&c);
    for (r, v) in [(A0, QUEUE), (A1, PACK), (A2, c.channel)] {
        s.ctx.gpr[r] = sext(v);
    }
    let after = run("func_8008B424", libultra::func_8008B424, &s).unwrap();
    assert_eq!((after.ctx.gpr[V0], word(&after, PACK), byte(&after, PACK + 0x65)), (0, 8, 0x80));
    assert_eq!((0..6).map(|k| byte(&after, MOTOR_RAM + 0x80 + k)).collect::<Vec<_>>(), [0, 0, 0xFF, 0x23, 1, 3]);
    // A controller pack keeps bank 0xFE: 11, no rumble pack.
    let (_d, _) = hw::install_devices_answering(&[(hw::SI_STATUS, vec![0])], &[block(0xFE)]);
    let after = run("func_8008B424", libultra::func_8008B424, &s).unwrap();
    assert_eq!((after.ctx.gpr[V0], word(&after, PACK)), (11, 0));
}

// ---- a whole pack ----

const NEW: u32 = DATA + 0x40;
const TABLE: u32 = 0x8030_3000;
const PAGES: u32 = 0x8014_C3D0;
const PAGES_OF: u32 = 0x800A_7ED0;
const PAGES_BANK: u32 = 0x800A_7ED4;
/// The blocks a pack's identity is in.
const IDENTITY: [usize; 4] = [1, 3, 4, 6];

#[derive(Clone, Debug)]
struct Whole {
    seed: u64,
    channel: u32,
    banks: usize,
    /// The bank that is chosen.
    active: u8,
    fault: Option<(usize, hw::Fault)>,
    /// Which of a few things are as they should be.
    good: u8,
}

fn whole() -> BoxedStrategy<Whole> {
    let fault = (prop_oneof![3 => 0usize..12, 1 => 0usize..60], prop::sample::select(vec![hw::Fault::Garbled, hw::Fault::Gone, hw::Fault::Changed]));
    (any::<u64>(), 0u32..4, 1usize..5, prop_oneof![1 => Just(0u8), 1 => 1u8..4], prop::option::weighted(0.4, fault), any::<u8>())
        .prop_map(|(seed, channel, banks, active, fault, good)| Whole { seed, channel, banks, active: active.min(banks as u8 - 1), fault, good })
        .boxed()
}

/// The sums of an identity's first 14 halfwords, as they are and the other way round.
fn sums(id: &[u8]) -> [u16; 2] {
    let halves = id[..0x1C].chunks(2).map(|h| u16::from_be_bytes([h[0], h[1]]));
    halves.fold([0, 0], |[a, b], h| [a.wrapping_add(h), b.wrapping_add(!h)])
}

/// The pack's record and the pack, whose four identities are right by the bits of `good`.
fn put_whole(c: &Whole) -> (State, hw::Pack) {
    let case = Case { seed: c.seed, channel: c.channel, answers: vec![], busy: vec![0], last: 0xFE, same_channel: false, made: true };
    let mut s = put(&case);
    s.randomise_memory(c.seed ^ 0x90C2, TABLE, 0x100);
    s.randomise_memory(c.seed ^ 0x90C3, PAGES, 0x100);
    for (off, v) in [(4, QUEUE), (8, c.channel), (0x54, 8), (0x58, 0x30), (0x60, 5 + 2 * c.banks as u32)] {
        wr(&mut s, PACK + off, v);
    }
    wb(&mut s, PACK + 0x65, c.active);
    let mut rng = difftest::Rng::new(c.seed ^ 0xBA11);
    let mut banks: Vec<Vec<u8>> = (0..c.banks).map(|_| (0..0x8000).map(|_| rng.next_u32() as u8).collect()).collect();
    for (k, block) in IDENTITY.into_iter().enumerate() {
        let id = &mut banks[0][0x20 * block..][..0x20];
        let [a, b] = sums(id).map(u16::to_be_bytes);
        id[0x1C..].copy_from_slice(&[a[0], a[1], b[0], b[1]]);
        if c.good >> k & 1 == 0 {
            id[0x1C + (c.seed >> 8) as usize % 4] ^= 0x10;
        }
    }
    let mut pack = hw::Pack::new(banks);
    pack.bank = usize::from(c.active);
    pack.fault = c.fault;
    s.ctx.gpr[A0] = sext(PACK);
    (s, pack)
}

/// What is said after a fault. (A bad checksum is never made good: func_80092050's QUIRK.)
fn said(fault: hw::Fault) -> u64 {
    match fault {
        hw::Fault::Gone => 1,
        hw::Fault::Changed => 2,
        hw::Fault::Garbled => 4,
    }
}

/// Whether a bad checksum may have been taken for good: what is fetched after it is the answer to another
/// request, and one in 256 of those has the right checksum by chance (func_80092050's QUIRK). Then what
/// was read is anything, and only that the port is as the C says something.
fn by_chance(c: &Whole, result: u64) -> bool {
    c.fault.is_some_and(|f| f.1 == hw::Fault::Garbled) && result != said(hw::Fault::Garbled)
}

fn bytes(s: &State, a: u32, many: u32) -> Vec<u8> {
    (0..many).map(|k| byte(s, a + k)).collect()
}

/// `name` with that pack: the state, the pack after, and whether a fault has shown: then what
/// is said is up to where it was.
fn with_pack(name: &str, port: RecompFn, s: &State, pack: &hw::Pack) -> Result<(State, hw::Pack, bool), TestCaseError> {
    let _q = mq::install();
    let _c = hw::install_count(vec![0x1234_5678 ^ pack.answers as u32]);
    let (_d, model) = hw::install_devices(&[(hw::SI_STATUS, vec![0])]);
    model.borrow_mut().has_pack(pack.clone());
    let after = run(name, port, s)?;
    let left = model.borrow().pack.clone().unwrap_or_else(|| pack.clone());
    let shown = pack.fault.is_some_and(|f| f.0 < left.answers);
    Ok((after, left, shown))
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1024))]

    #[test]
    fn func_80091280(c in whole(), same: bool) {
        let (mut s, pack) = put_whole(&c);
        for (k, &b) in (0..).zip(pack.block(1)) {
            wb(&mut s, PACK + 0xC + k, b);
        }
        if !same {
            let k = PACK + 0xC + c.seed as u32 % 32;
            let was = byte(&s, k);
            wb(&mut s, k, was ^ 1 << (c.seed >> 8 & 7));
        }
        let (after, left, shown) = with_pack("func_80091280", libultra::func_80091280, &s, &pack)?;
        let want = match c.fault {
            // (Changed, it is asked again.)
            Some((_, fault)) if shown && fault != hw::Fault::Changed => said(fault),
            _ => if same { 0 } else { 2 },
        };
        prop_assert!(after.ctx.gpr[V0] == want || shown && by_chance(&c, after.ctx.gpr[V0]));
        prop_assert_eq!(left.banks, pack.banks);
        prop_assert!(shown || byte(&after, PACK + 0x65) == 0);
    }

    #[test]
    fn func_80090F70(c in whole()) {
        let (mut s, pack) = put_whole(&c);
        s.ctx.gpr[A1] = sext(NEW);
        let (after, left, shown) = with_pack("func_80090F70", libultra::func_80090F70, &s, &pack)?;
        if shown {
            let result = after.ctx.gpr[V0];
            prop_assert!(result == said(c.fault.unwrap().1) || by_chance(&c, result), "{}", result);
            return Ok(());
        }
        match (1..4).find(|k| c.good >> k & 1 != 0) {
            None => {
                prop_assert_eq!(after.ctx.gpr[V0], 10);
                prop_assert_eq!(left.banks, pack.banks);
            }
            Some(k) => {
                let id = pack.block(IDENTITY[k]);
                prop_assert_eq!(after.ctx.gpr[V0], 0);
                prop_assert_eq!(bytes(&after, NEW, 32), id);
                prop_assert!(IDENTITY.iter().all(|&b| left.block(b) == id));
            }
        }
    }

    /// The banks are counted, and what is right of the identity goes into the new one.
    #[test]
    fn func_80090C20(c in whole()) {
        let (mut s, pack) = put_whole(&c);
        (s.ctx.gpr[A1], s.ctx.gpr[A2]) = (sext(DATA), sext(NEW));
        let (after, left, shown) = with_pack("func_80090C20", libultra::func_80090C20, &s, &pack)?;
        if shown {
            // (In the answer to a question for the status a bad checksum isn't seen.)
            let result = after.ctx.gpr[V0];
            prop_assert!(result == said(c.fault.unwrap().1) || result == 0, "{}", result);
            return Ok(());
        }
        prop_assert_eq!(after.ctx.gpr[V0], 0);
        let id = bytes(&after, NEW, 32);
        prop_assert_eq!([word(&after, NEW), word(&after, NEW + 4)], [u32::MAX, 0x1234_5678]);
        prop_assert_eq!(&id[8..0x18], &bytes(&s, DATA + 8, 0x10)[..]);
        // (There is a bank at least: always bit 0.)
        let kind = byte(&s, DATA + 0x19) | 1;
        prop_assert_eq!(&id[0x18..0x1C], &[byte(&s, DATA + 0x18), kind, c.banks as u8, byte(&s, DATA + 0x1B)]);
        prop_assert_eq!([0x1C, 0x1E].map(|k| u16::from_be_bytes([id[k], id[k + 1]])), sums(&id));
        prop_assert!(IDENTITY.iter().all(|&b| left.block(b) == id));
        // (Every bank's first block is written over.)
        prop_assert_eq!(left.bank, 0);
        prop_assert!((1..c.banks).all(|k| left.banks[k][0] == 0x80 | k as u8 && left.banks[k][0x20..] == pack.banks[k][0x20..]));
    }

    /// The table of pages: kept, read from either copy, or written to both.
    #[test]
    fn func_80091354(c in whole(), write in prop_oneof![3 => Just(0u32), 2 => Just(1u32), 1 => any::<u32>()], bank in 0u32..4, kept in prop_oneof![4 => Just([false; 2]), 1 => any::<[bool; 2]>()]) {
        let (mut s, mut pack) = put_whole(&c);
        let start = if bank == 0 { 5 + 2 * c.banks } else { 1 };
        let sum = |t: &[u8]| t[2 * start..].iter().fold(0u8, |a, &b| a.wrapping_add(b));
        let at = |table: usize| 0x20 * (table + 8 * bank as usize);
        for (k, table) in [8, 0x30].into_iter().enumerate() {
            let t = &mut pack.banks[0][at(table)..][..0x100];
            t[1] = sum(t).wrapping_add(c.good >> k & 1 ^ 1);
        }
        let copy = |p: &hw::Pack, table: usize| p.banks[0][at(table)..][..0x100].to_vec();
        for (r, v) in [(A1, TABLE), (A2, write), (A3, bank)] {
            s.ctx.gpr[r] = sext(v);
        }
        wr(&mut s, PAGES_OF, if kept[0] { c.channel } else { 9 });
        wb(&mut s, PAGES_BANK, if kept[1] { bank as u8 } else { 0xFE });
        let (after, left, shown) = with_pack("func_80091354", libultra::func_80091354, &s, &pack)?;
        let table = bytes(&after, TABLE, 0x100);
        let result = after.ctx.gpr[V0];
        let write = write & 0xFF;
        if write == 0 && kept == [true; 2] {
            prop_assert_eq!((result, table, left.answers), (0, bytes(&s, PAGES, 0x100), 0));
            return Ok(());
        }
        if shown {
            // (What goes wrong with the other copy isn't noticed there.)
            prop_assert!([0, 3, said(c.fault.unwrap().1)].contains(&result));
            return Ok(());
        }
        let [first, second] = [copy(&pack, 8), copy(&pack, 0x30)];
        let want = match write {
            0 if c.good & 1 != 0 => Some(&first),
            0 if c.good & 2 != 0 => Some(&second),
            0 => None,
            1 => {
                let mut own = bytes(&s, TABLE, 0x100);
                own[1] = sum(&own);
                prop_assert_eq!([&own; 2], [&table, &copy(&left, 0x30)]);
                Some(&table)
            }
            _ => Some(&first),
        };
        prop_assert_eq!(result, if want.is_some() { 0 } else { 3 });
        if let Some(want) = want {
            prop_assert_eq!(&table, want);
            prop_assert_eq!(&bytes(&after, PAGES, 0x100), want);
            prop_assert_eq!([word(&after, PAGES_OF), u32::from(byte(&after, PAGES_BANK))], [c.channel, bank]);
            prop_assert_eq!(&copy(&left, 8), want);
        }
    }

    /// How many controllers are asked from now on.
    #[test]
    fn func_80089800(c in case(), many in prop_oneof![2 => 0u32..8, 1 => any::<u32>()]) {
        let mut s = put(&c);
        s.ctx.gpr[A0] = sext(many);
        let _q = mq::install();
        let after = run("func_80089800", libultra::func_80089800, &s)?;
        prop_assert_eq!([after.ctx.gpr[V0], u64::from(byte(&after, LAST)), u64::from(byte(&after, LAST + 1))], [0, 0xFE, u64::from((many & 0xFF).min(4))]);
        prop_assert_eq!(word(&after, ACCESS + 8), 1);
    }
}

// ---- a pack's files ----

const OUT: u32 = 0x8030_4000;
const NAME: u32 = 0x8030_4100;
const EXTENSION: u32 = 0x8030_4200;
/// The first page for files, the directory's first block of the packs of [`put_files`].
fn places(banks: usize) -> (usize, usize) {
    (3 + 2 * banks, 8 + 16 * banks)
}

/// A table of pages with its sum, or not, in both places.
fn put_table(pack: &mut hw::Pack, bank: usize, next: &[u16; 128], right: [bool; 2]) {
    let banks = pack.banks.len();
    let start = if bank == 0 { places(banks).0 } else { 1 };
    let mut t: Vec<u8> = next.iter().flat_map(|x| x.to_be_bytes()).collect();
    t[1] = t[2 * start..].iter().fold(0u8, |a, &b| a.wrapping_add(b));
    for (first, right) in [8, 8 + 8 * banks].into_iter().zip(right) {
        let to = &mut pack.banks[0][0x20 * (first + 8 * bank)..][..0x100];
        to.copy_from_slice(&t);
        to[1] ^= u8::from(!right);
    }
}

/// That pack as it was found before (its identity the one kept, unless it is `another`), ready or not,
/// with 16 files, those of `gone` with no company or no game.
fn put_files(c: &Whole, status: u32, another: bool, gone: [u16; 2]) -> (State, hw::Pack) {
    let (mut s, mut pack) = put_whole(c);
    let (first, directory) = places(c.banks);
    for (off, v) in [(0, status), (0x50, 16), (0x54, 8), (0x58, 8 + 8 * c.banks as u32), (0x5C, directory as u32), (0x60, first as u32)] {
        wr(&mut s, PACK + off, v);
    }
    wb(&mut s, PACK + 0x64, c.banks as u8);
    wb(&mut s, PAGES_BANK, 0xFE);
    for (k, &b) in (0..).zip(pack.block(1)) {
        wb(&mut s, PACK + 0xC + k, b ^ u8::from(another && k == 7));
    }
    for k in 0..16 {
        let e = &mut pack.banks[0][0x20 * (directory + k)..][..0x20];
        (e[0], e[4]) = (e[0] | 1, e[4] | 1);
        if gone[0] >> k & 1 != 0 {
            e[..4].fill(0);
        }
        if gone[1] >> k & 1 != 0 {
            e[4..6].fill(0);
        }
    }
    s.randomise_memory(c.seed ^ 0x9E50, OUT, 0x300);
    (s, pack)
}

/// What an identity says of its banks is so; the four are right by the bits of `good`.
fn banks_said(pack: &mut hw::Pack, c: &Whole, good: u8) {
    for (k, block) in IDENTITY.into_iter().enumerate() {
        let id = &mut pack.banks[0][0x20 * block..][..0x20];
        (id[0x19], id[0x1A]) = (id[0x19] | 1, c.banks as u8);
        let [a, b] = sums(id).map(u16::to_be_bytes);
        id[0x1C..].copy_from_slice(&[a[0], a[1], b[0], b[1]]);
        if good >> k & 1 == 0 {
            id[0x1C + (c.seed >> 8) as usize % 4] ^= 0x10;
        }
    }
}

/// Whether the pack isn't asked at all, or not further: what is said then.
fn turned_away(c: &Whole, status: u32, another: bool, shown: bool, result: u64) -> Option<u64> {
    if status & 1 == 0 {
        return Some(5);
    }
    // (Changed while the identity is looked at, it is asked again: then the result is as without.)
    if shown && (result == said(c.fault.unwrap().1) || by_chance(c, result)) {
        return Some(result);
    }
    another.then_some(2)
}

fn status() -> BoxedStrategy<u32> {
    prop_oneof![9 => any::<u32>().prop_map(|x| x | 1), 1 => any::<u32>().prop_map(|x| x & !1)].boxed()
}

fn next_page(banks: usize) -> impl Fn(&mut difftest::Rng) -> u16 {
    move |rng| {
        let x = rng.next_u32();
        match x >> 28 {
            0 => x as u16,
            1..=3 => 3,
            4 => (x >> 8) as u16 % 8,
            _ => (x as u16 & 0x7F) | ((x >> 16) as u16 % banks as u16) << 8,
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(768))]

    #[test]
    fn func_80089E50(c in whole(), status in status(), another in prop::bool::weighted(0.1), gone: [u16; 2], many in prop_oneof![4 => Just(16u32), 1 => 0u32..16]) {
        let (mut s, pack) = put_files(&c, status, another, gone);
        wr(&mut s, PACK + 0x50, many);
        (s.ctx.gpr[A1], s.ctx.gpr[A2]) = (sext(OUT), sext(OUT + 4));
        let (after, _, shown) = with_pack("func_80089E50", libultra::func_80089E50, &s, &pack)?;
        let result = after.ctx.gpr[V0];
        if let Some(want) = turned_away(&c, status, another, shown, result) {
            prop_assert_eq!(result, want);
            prop_assert_eq!(bytes(&after, OUT, 8), bytes(&s, OUT, 8));
            return Ok(());
        }
        let used = (0..many).filter(|k| (gone[0] | gone[1]) >> k & 1 == 0).count() as u32;
        prop_assert_eq!((result, word(&after, OUT), word(&after, OUT + 4)), (0, many, used));
    }

    /// A file's pages through the banks, to its end or to something else.
    #[test]
    fn func_80089F70(c in whole(), status in status(), another in prop::bool::weighted(0.05), gone in prop_oneof![3 => Just([0u16; 2]), 1 => any::<[u16; 2]>()], file in prop_oneof![8 => 0i32..16, 1 => Just(16i32), 1 => -3i32..0], pages in 0usize..60, end in prop_oneof![5 => Just(1u16), 1 => 0u16..4], right in prop::array::uniform8(prop::bool::weighted(0.97))) {
        let (mut s, mut pack) = put_files(&c, status, another, gone);
        let first = places(c.banks).0;
        let mut rng = difftest::Rng::new(c.seed ^ 0x9F70);
        // Pages in any order, each one once.
        let mut all: Vec<u16> = (0..c.banks as u16).flat_map(|b| (if b == 0 { first as u16 } else { 1 }..128).map(move |p| b << 8 | p)).filter(|&x| x >= first as u16).collect();
        for k in 0..all.len() {
            let left = all.len() - k;
            all.swap(k, k + rng.next_u32() as usize % left);
        }
        all.truncate(pages);
        all.push(end);
        let mut tables = vec![[3u16; 128]; c.banks];
        for x in all.windows(2) {
            tables[usize::from(x[0] >> 8)][usize::from(x[0] & 0xFF)] = x[1];
        }
        for (b, t) in tables.iter().enumerate() {
            put_table(&mut pack, b, t, [right[2 * b], right[2 * b + 1]]);
        }
        let at = 0x20 * (places(c.banks).1 + (file.max(0) as usize & 15));
        pack.banks[0][at + 6..at + 8].copy_from_slice(&all[0].to_be_bytes());
        for (r, v) in [(A1, file as u32), (A2, OUT)] {
            s.ctx.gpr[r] = sext(v);
        }
        let (after, _, shown) = with_pack("func_80089F70", libultra::func_80089F70, &s, &pack)?;
        let result = after.ctx.gpr[V0];
        if !(0..16).contains(&file) {
            prop_assert_eq!(result, 5);
            return Ok(());
        }
        if let Some(want) = turned_away(&c, status, another, shown, result) {
            prop_assert_eq!(result, want);
            return Ok(());
        }
        let e = &pack.banks[0][at..at + 0x20];
        let lost = all[..pages.min(all.len() - 1)].iter().any(|x| [0, 1].iter().all(|k| !right[2 * usize::from(x >> 8) + k]));
        let want = if (gone[0] | gone[1]) >> file & 1 != 0 { 5 } else if lost || end != 1 { 3 } else { 0 };
        if want != 0 || shown {
            prop_assert!(result == want || shown && result == 3);
            return Ok(());
        }
        prop_assert_eq!(result, 0);
        prop_assert_eq!(word(&after, OUT) as usize, 0x100 * (all.len() - 1));
        prop_assert_eq!(&bytes(&after, OUT + 4, 6), &e[..6]);
        prop_assert_eq!(&bytes(&after, OUT + 0xA, 4), &e[0xC..0x10]);
        prop_assert_eq!(&bytes(&after, OUT + 0xE, 16), &e[0x10..]);
    }

    #[test]
    fn func_8008A150(c in whole(), status in status(), another in prop::bool::weighted(0.05), right in prop::array::uniform8(prop::bool::weighted(0.97)), start in prop::option::weighted(0.2, 120u32..131)) {
        let (mut s, mut pack) = put_files(&c, status, another, [0; 2]);
        let mut rng = difftest::Rng::new(c.seed ^ 0xA150);
        let next = next_page(c.banks);
        let tables: Vec<[u16; 128]> = (0..c.banks).map(|_| std::array::from_fn(|_| next(&mut rng))).collect();
        for (b, t) in tables.iter().enumerate() {
            put_table(&mut pack, b, t, [right[2 * b], right[2 * b + 1]]);
        }
        // (A first page near or beyond the end: then the first bank's sum isn't right.)
        let first = start.map_or(places(c.banks).0, |x| x as usize);
        wr(&mut s, PACK + 0x60, first as u32);
        s.ctx.gpr[A1] = sext(OUT);
        let (after, _, shown) = with_pack("func_8008A150", libultra::func_8008A150, &s, &pack)?;
        let result = after.ctx.gpr[V0];
        if let Some(want) = turned_away(&c, status, another, shown, result) {
            prop_assert_eq!(result, want);
            return Ok(());
        }
        if result == 3 {
            prop_assert!(shown || start.is_some() || (0..c.banks).any(|b| !right[2 * b] && !right[2 * b + 1]));
            return Ok(());
        }
        let free: usize = tables.iter().enumerate().map(|(b, t)| t.iter().skip(if b == 0 { first } else { 1 }).filter(|&&x| x == 3).count()).sum();
        prop_assert_eq!((result, word(&after, OUT) as usize), (0, 0x100 * free));
    }

    /// The pack's record from its identity, whichever of them is right, or a new one.
    #[test]
    fn func_800910D4(c in whole(), good in prop_oneof![1 => Just(0u8), 1 => Just(1u8), 2 => any::<u8>()], kind: bool) {
        let c = Whole { good, ..c };
        let (mut s, mut pack) = put_whole(&c);
        // (The kind is in the sums too.)
        for (k, block) in IDENTITY.into_iter().enumerate() {
            let id = &mut pack.banks[0][0x20 * block..][..0x20];
            id[0x19] = id[0x19] & !1 | u8::from(kind);
            let [a, b] = sums(id).map(u16::to_be_bytes);
            id[0x1C..].copy_from_slice(&[a[0], a[1], b[0], b[1]]);
            if good >> k & 1 == 0 {
                id[0x1C + (c.seed >> 8) as usize % 4] ^= 0x10;
            }
        }
        s.randomise_memory(c.seed ^ 0x10D4, PACK + 0xC, 0x58);
        let (after, left, shown) = with_pack("func_800910D4", libultra::func_800910D4, &s, &pack)?;
        let result = after.ctx.gpr[V0];
        if shown {
            prop_assert!(result == said(c.fault.unwrap().1) || by_chance(&c, result), "{}", result);
            return Ok(());
        }
        let from = (0..4).find(|k| good >> k & 1 != 0);
        let known = from.is_some() && kind;
        let id = bytes(&after, PACK + 0xC, 32);
        prop_assert_eq!(result, 0);
        if known {
            prop_assert_eq!(&id, pack.block(IDENTITY[from.unwrap()]));
        } else {
            prop_assert_eq!((&id[..], id[0x1A], id[0x19] & 1), (left.block(1), c.banks as u8, 1));
        }
        let n = u32::from(id[0x1A]);
        prop_assert_eq!([0x4C, 0x50, 0x54, 0x58, 0x5C, 0x60].map(|off| word(&after, PACK + off)), [id[0x1B].into(), 16, 8, 8 * n + 8, 16 * n + 8, 2 * n + 3]);
        prop_assert_eq!(u32::from(byte(&after, PACK + 0x64)), n);
        prop_assert_eq!(&bytes(&after, PACK + 0x2C, 32), pack.block(7));
    }

    /// Which banks' pages go on in which, then how many go on in one page.
    #[test]
    fn func_80091B68(c in whole(), right in prop::array::uniform8(prop::bool::weighted(0.8)), (ask, bank, page) in (0u8..4, 0usize..4, 0usize..128), held in prop_oneof![1 => Just(0xFFu8), 1 => 0u8..4]) {
        let (mut s, mut pack) = put_files(&c, 1, false, [0; 2]);
        let mut rng = difftest::Rng::new(c.seed ^ 0x1B68);
        let next = next_page(c.banks);
        let tables: Vec<[u16; 128]> = (0..c.banks).map(|_| std::array::from_fn(|_| next(&mut rng))).collect();
        for (b, t) in tables.iter().enumerate() {
            put_table(&mut pack, b, t, [right[2 * b], right[2 * b + 1]]);
        }
        let first = places(c.banks).0;
        let pages = |b: usize| (if b == 0 { first } else { 1 }..128).map(move |p| (b, p));
        // (A table's page may be past 127: then its group is past the map's end.)
        let mut map = [0u8; 320];
        for (b, p) in (0..c.banks).flat_map(pages) {
            let x = usize::from(tables[b][p]);
            if x >= first && x >> 8 != b {
                map[(x & 0xFF) / 4 + (x >> 8 & 7) * 32] |= 1 << b;
            }
        }
        s.ctx.gpr[A1] = sext(TABLE);
        let (mut after, left, shown) = with_pack("func_80091B68", libultra::func_80091B68, &s, &pack)?;
        let result = after.ctx.gpr[V0];
        if shown && result != 0 {
            prop_assert!(result == said(c.fault.unwrap().1) || by_chance(&c, result), "{}", result);
        } else if !shown {
            prop_assert_eq!((result, byte(&after, TABLE + 0x100)), (0, 0xFF));
            prop_assert_eq!(&bytes(&after, TABLE + 0x101, 256)[..], &map[..256]);
        }
        // One of the pages that are followed, or any other.
        let bank = bank % c.banks;
        let wanted = if ask == 0 { (bank << 8 | page) as u16 } else { tables[bank][page] };
        let held = usize::from(held);
        for (k, x) in (0..).zip(map) {
            wb(&mut after, TABLE + 0x101 + k, x);
        }
        if held < c.banks {
            // The table of a bank is there.
            wb(&mut after, TABLE + 0x100, held as u8);
            for (k, &x) in (1u32..).zip(&tables[held][1..]) {
                (wb(&mut after, TABLE + 2 * k, (x >> 8) as u8), wb(&mut after, TABLE + 2 * k + 1, x as u8));
            }
        } else {
            wb(&mut after, TABLE + 0x100, 0xFF);
        }
        for (r, v) in [(A0, PACK), (A1, u32::from(wanted) << 16 | c.seed as u32 & 0xFFFF), (A2, TABLE), (SP, SP_AT)] {
            after.ctx.gpr[r] = sext(v);
        }
        let mut rest = left;
        (rest.fault, rest.answers) = (None, 0);
        let (after, _, _) = with_pack("func_80091E34", libultra::func_80091E34, &after, &rest)?;
        let group = usize::from(wanted & 0xFF) / 4 + usize::from(wanted >> 8 & 7) * 32;
        let looked = |b: usize| usize::from(wanted >> 8) == b || map[group] >> b & 1 != 0;
        let many = (0..c.banks).filter(|&b| looked(b)).flat_map(pages).filter(|&(b, p)| tables[b][p] == wanted).count();
        prop_assert_eq!(after.ctx.gpr[V0] as usize, many.min(2));
    }

    /// A file by its company, game, name and extension, or the first two alone.
    #[test]
    fn func_800926A0(c in whole(), status in status(), another in prop::bool::weighted(0.05), gone in Just([0u16; 2]), file in 0usize..16, alike: [u16; 3], differs in prop::option::of((0usize..26, 1u8..=255)), by: [bool; 2], many in prop_oneof![4 => Just(16u32), 1 => 0u32..16], high: u16) {
        let (mut s, mut pack) = put_files(&c, status, another, gone);
        wr(&mut s, PACK + 0x50, many);
        let directory = 0x20 * places(c.banks).1;
        let own: Vec<u8> = pack.banks[0][directory + 0x20 * file..][..0x20].to_vec();
        // Others of the game, with its name, with its extension.
        for k in 0..16 {
            let e = &mut pack.banks[0][directory + 0x20 * k..][..0x20];
            for (alike, part) in alike.iter().zip([0..6, 0x10..0x20, 0xC..0x10]) {
                if alike >> k & 1 != 0 {
                    e[part.clone()].copy_from_slice(&own[part]);
                }
            }
        }
        let mut asked = own;
        if let Some((k, by)) = differs {
            asked[if k < 6 { k } else { k + 6 }] ^= by;
        }
        for (a, part) in [(NAME, &asked[0x10..0x20]), (EXTENSION, &asked[0xC..0x10])] {
            for (k, &b) in (0..).zip(part) {
                wb(&mut s, a + k, b);
            }
        }
        let [game, company] = [u32::from_be_bytes(asked[..4].try_into().unwrap()), u32::from(asked[4]) << 8 | u32::from(asked[5])];
        for (r, v) in [(A1, u32::from(high) << 16 | company), (A2, game), (A3, if by[0] { NAME } else { 0 })] {
            s.ctx.gpr[r] = sext(v);
        }
        (wr(&mut s, SP_AT + 0x10, if by[1] { EXTENSION } else { 0 }), wr(&mut s, SP_AT + 0x14, OUT));
        let (after, _, shown) = with_pack("func_800926A0", libultra::func_800926A0, &s, &pack)?;
        let result = after.ctx.gpr[V0];
        if let Some(want) = turned_away(&c, status, another, shown, result) {
            prop_assert_eq!(result, want);
            prop_assert!(word(&after, OUT) == word(&s, OUT) || shown && by_chance(&c, result));
            return Ok(());
        }
        let found = (0..many as usize).find(|&k| {
            let e = &pack.banks[0][directory + 0x20 * k..][..0x20];
            e[..6] == asked[..6] && (!by[0] || e[0x10..] == asked[0x10..]) && (!by[1] || e[0xC..0x10] == asked[0xC..0x10])
        });
        prop_assert_eq!((result, word(&after, OUT)), found.map_or((5, u32::MAX), |k| (0, k as u32)));
    }
}

/// Files' chains of pages: `many` of them through the banks, each page once; what is left is free. The first
/// pages (none: 0) and the tables.
fn chains(rng: &mut difftest::Rng, banks: usize, many: [usize; 16], onward: bool) -> ([u16; 16], Vec<[u16; 128]>) {
    let first = places(banks).0;
    let mut all: Vec<u16> = (0..banks as u16).flat_map(|b| (0..128u16).map(move |p| b << 8 | p)).filter(|&x| x >= first as u16 && x & 0x7F != 0).collect();
    for k in 0..all.len() {
        let left = all.len() - k;
        all.swap(k, k + rng.next_u32() as usize % left);
    }
    let mut tables = vec![[3u16; 128]; banks];
    let firsts = many.map(|n| {
        let n = n.min(all.len());
        let mut own = all.split_off(all.len() - n);
        if onward {
            own.sort_by_key(|x| x >> 8);
        }
        own.push(1);
        for x in own.windows(2) {
            tables[usize::from(x[0] >> 8)][usize::from(x[0] & 0xFF)] = x[1];
        }
        if n == 0 { 0 } else { own[0] }
    });
    (firsts, tables)
}

/// The pages of the chain from `x` on, up to one that is no page of a file, or one had already.
fn chain(tables: &[[u16; 128]], x: u16) -> (Vec<u16>, u16) {
    let (mut had, mut x) = (vec![], x);
    while x >= places(tables.len()).0 as u16 && usize::from(x >> 8) < tables.len() && (1..128).contains(&(x & 0xFF)) && !had.contains(&x) {
        had.push(x);
        x = tables[usize::from(x >> 8)][usize::from(x & 0xFF)];
    }
    (had, x)
}

/// Whether giving back the pages from `x` on never ends: a page given back leads to page 3 of the first bank,
/// that to itself (so does a damaged pack for the C). A page 0's word is the table's sum: taken as never ending.
fn goes_round(tables: &[[u16; 128]], x: u16) -> bool {
    let (mut had, mut x) = (vec![], x);
    while x != 1 && usize::from(x >> 8) < tables.len() && x & 0xFF < 128 {
        if had.contains(&x) || x & 0xFF == 0 {
            return true;
        }
        had.push(x);
        x = tables[usize::from(x >> 8)][usize::from(x & 0xFF)];
    }
    false
}

/// A bank's table as the pack has it.
fn table(pack: &hw::Pack, bank: usize, second: bool) -> [u16; 128] {
    let at = 0x20 * (8 + if second { 8 * pack.banks.len() } else { 0 } + 8 * bank);
    std::array::from_fn(|p| u16::from_be_bytes([pack.banks[0][at + 2 * p], pack.banks[0][at + 2 * p + 1]]))
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// The file is there no more, its pages are free, all the others as they were.
    #[test]
    fn func_8008A420(c in whole(), status in status(), another in prop::bool::weighted(0.05), file in 0usize..16, sizes in prop::array::uniform16(0usize..24), onward: bool, asks in prop_oneof![8 => Just(0u8), 1 => 1u8..4], right in prop::array::uniform8(prop::bool::weighted(0.97)), end in prop_oneof![6 => Just(1u16), 1 => any::<u16>()], high: u16) {
        let (mut s, mut pack) = put_files(&c, status, another, [0; 2]);
        let mut rng = difftest::Rng::new(c.seed ^ 0xA420);
        // (No more than there is room for: with a file of no pages the C goes from the table's own sum to
        // wherever that says, and over its frame.)
        let (firsts, mut tables) = chains(&mut rng, c.banks, sizes.map(|n| (n + 1).min(7 * c.banks)), onward);
        // Its last page may lead elsewhere (but not where giving back never ends, see `goes_round`).
        let own = chain(&tables, firsts[file]).0;
        let mut end = end;
        if let Some(&x) = own.last() {
            let mut put = |v| tables[usize::from(x >> 8)][usize::from(x & 0xFF)] = v;
            put(end);
            if goes_round(&tables, firsts[file]) {
                end = 1;
                tables[usize::from(x >> 8)][usize::from(x & 0xFF)] = end;
            }
        }
        for (b, t) in tables.iter().enumerate() {
            put_table(&mut pack, b, t, [right[2 * b], right[2 * b + 1]]);
        }
        let directory = 0x20 * places(c.banks).1;
        for (k, x) in firsts.iter().enumerate() {
            pack.banks[0][directory + 0x20 * k + 6..][..2].copy_from_slice(&x.to_be_bytes());
        }
        let e: Vec<u8> = pack.banks[0][directory + 0x20 * file..][..0x20].to_vec();
        for (a, part) in [(NAME, &e[0x10..0x20]), (EXTENSION, &e[0xC..0x10])] {
            for (k, &b) in (0..).zip(part) {
                wb(&mut s, a + k, b);
            }
        }
        let game = if asks & 1 != 0 { 0 } else { u32::from_be_bytes(e[..4].try_into().unwrap()) };
        let company = if asks & 2 != 0 { 0 } else { u32::from(e[4]) << 8 | u32::from(e[5]) };
        for (r, v) in [(A1, u32::from(high) << 16 | company), (A2, game), (A3, NAME)] {
            s.ctx.gpr[r] = sext(v);
        }
        wr(&mut s, SP_AT + 0x10, EXTENSION);
        let (after, left, shown) = with_pack("func_8008A420", libultra::func_8008A420, &s, &pack)?;
        let result = after.ctx.gpr[V0];
        if asks != 0 {
            prop_assert_eq!((result, left.answers), (5, 0));
            return Ok(());
        }
        if let Some(want) = turned_away(&c, status, another, shown, result) {
            prop_assert_eq!(result, want);
            return Ok(());
        }
        // (The chain of a file with the same name before it would be another's: there is none, the numbers are random.)
        let lost = own.iter().any(|x| [0, 1].iter().all(|k| !right[2 * usize::from(x >> 8) + k]));
        if lost || shown || end != 1 || firsts[file] == 0 {
            return Ok(());
        }
        prop_assert_eq!(result, 0);
        prop_assert!(left.banks[0][directory + 0x20 * file..][..0x20].iter().all(|&b| b == 0));
        for k in (0..16).filter(|&k| k != file) {
            prop_assert_eq!(&left.banks[0][directory + 0x20 * k..][..0x20], &pack.banks[0][directory + 0x20 * k..][..0x20]);
        }
        for &x in &own {
            tables[usize::from(x >> 8)][usize::from(x & 0xFF)] = 3;
        }
        for (b, t) in tables.iter().enumerate() {
            if own.iter().any(|x| usize::from(x >> 8) == b) {
                prop_assert_eq!([table(&left, b, false), table(&left, b, true)].map(|t| t[1..].to_vec()), [&t[1..]; 2].map(<[u16]>::to_vec));
            }
        }
    }

}

proptest! {
    // (Every page of every file looked for in every bank, block by block: slow.)
    #![proptest_config(ProptestConfig::with_cases(256))]

    /// Whole chains stay; of others only what leads to an end, each page in one file only.
    #[test]
    fn func_80091630(c in whole(), status: u32, another in prop::bool::weighted(0.1), gone in prop_oneof![1 => Just([0u16; 2]), 1 => any::<[u16; 2]>()], sizes in prop::array::uniform16(prop_oneof![3 => Just(0usize), 2 => 0usize..12]), wrong in prop::collection::vec((any::<u16>(), any::<u32>()), 0..4), empty: u16, right in prop::array::uniform8(prop::bool::weighted(0.95)),
                     (fine, mended) in (prop::bool::weighted(0.25), any::<bool>()), odd in prop::collection::vec((0usize..16, any::<bool>(), 0u16..6, any::<u16>()), 0..4)) {
        // (Nothing to be done: each a whole chain or none at all.)
        let gone = if fine { [empty & gone[0]; 2] } else { gone };
        let wrong = if fine { vec![] } else { wrong };
        let odd = if fine { vec![] } else { odd };
        let (mut s, mut pack) = put_files(&c, status, another, gone);
        let was = word(&s, PACK) & !2 | u32::from(mended) << 1;
        wr(&mut s, PACK, was);
        if another {
            // (It becomes the pack: its banks are what its identity says.)
            banks_said(&mut pack, &c, c.good);
        }
        let mut rng = difftest::Rng::new(c.seed ^ 0x1630);
        let sizes: [usize; 16] = std::array::from_fn(|k| if (gone[0] | gone[1]) >> k & 1 != 0 && empty >> k & 1 != 0 { 0 } else { sizes[k].max(usize::from(fine)) });
        let (mut firsts, mut tables) = chains(&mut rng, c.banks, sizes, true);
        let mut right = right;
        let next = next_page(c.banks);
        let first = places(c.banks).0;
        for (at, _) in &wrong {
            let (b, p) = (usize::from(at >> 8) % c.banks, usize::from(at & 0x7F));
            if p >= if b == 0 { first } else { 1 } {
                tables[b][p] = next(&mut rng);
            }
        }
        // A page that is none: of no bank, a bank's table itself, after a bank's last, before the first; the end.
        for &(k, begins, kind, x) in &odd {
            let bank = x >> 8 & 0xFF;
            let to = match kind {
                0 => (c.banks as u16 + bank % 4) << 8 | (x & 0x7F).max(1),
                1 => (1 + bank % 4) % c.banks as u16 * 0x100,
                2 => (bank % c.banks as u16) << 8 | 0x80 | if x & 0x80 != 0 { 0 } else { x & 0x7F },
                3 => x % first as u16,
                4 => 1,
                _ => x,
            };
            if begins || firsts[k] == 0 {
                firsts[k] = to;
            } else {
                let (at, _) = chain(&tables, firsts[k]);
                if let Some(&at) = at.last() {
                    tables[usize::from(at >> 8)][usize::from(at & 0xFF)] = to;
                }
            }
        }
        // (With a bank whose table is lost, pages that go round are never found to be another's too: no end.)
        if firsts.iter().any(|&x| { let (had, end) = chain(&tables, x); had.contains(&end) }) {
            right = [true; 8];
        }
        for (b, t) in tables.iter().enumerate() {
            put_table(&mut pack, b, t, [right[2 * b], right[2 * b + 1]]);
        }
        let directory = 0x20 * places(c.banks).1;
        let entry = |pack: &hw::Pack, k: usize| pack.banks[0][directory + 0x20 * k..][..0x20].to_vec();
        for (k, x) in firsts.iter().enumerate() {
            pack.banks[0][directory + 0x20 * k + 6..][..2].copy_from_slice(&x.to_be_bytes());
        }
        let (after, left, shown) = with_pack("func_80091630", libultra::func_80091630, &s, &pack)?;
        let result = after.ctx.gpr[V0];
        if shown && (result == said(c.fault.unwrap().1) || by_chance(&c, result)) {
            return Ok(());
        }
        let lost = (0..c.banks).any(|b| !right[2 * b] && !right[2 * b + 1]);
        if lost || shown {
            return Ok(());
        }
        prop_assert_eq!(result, 0);
        let there = |e: &[u8]| (e[..4] != [0; 4], e[4..6] != [0; 2]);
        let (mut had, mut lasting) = (vec![], true);
        let mut changed = false;
        for k in 0..16 {
            let (was, now) = (entry(&pack, k), entry(&left, k));
            if was != now {
                prop_assert!(now.iter().all(|&b| b == 0), "{} {:x?} {:x?} result {}", k, was, now, result);
                changed = true;
            }
            if there(&was) == (false, false) {
                prop_assert_eq!(was, now);
                continue;
            }
            // A whole chain, if it doesn't go back to an earlier bank, stays one.
            let (pages, end) = chain(&tables, firsts[k]);
            let others: Vec<u16> = (0..c.banks).flat_map(|b| tables[b].iter().copied().skip(if b == 0 { first } else { 1 }).collect::<Vec<_>>()).collect();
            let shared = pages.iter().any(|x| others.iter().filter(|y| *y == x).count() > usize::from(*x != firsts[k]));
            // (One that begins with the end, of no pages, stays too.)
            if there(&was) != (true, true) || end != 1 || shared {
                prop_assert!(now.iter().all(|&b| b == 0), "{} {:?} {}", k, pages, end);
                continue;
            }
            prop_assert_eq!(&was, &now);
            lasting &= pages.windows(2).all(|x| x[0] >> 8 <= x[1] >> 8);
            had.push(pages);
        }
        prop_assert_eq!(word(&after, PACK), word(&s, PACK) & !2 | if changed { 2 } else { 0 });
        if !lasting {
            return Ok(());
        }
        // (The tables: the files' pages as they were, all others free.)
        for b in 0..c.banks {
            let from = if b == 0 { first } else { 1 };
            let want: Vec<u16> = (from..128).map(|p| if had.iter().flatten().any(|&x| usize::from(x) == b << 8 | p) { tables[b][p] } else { 3 }).collect();
            prop_assert_eq!([table(&left, b, false), table(&left, b, true)].map(|t| t[from..].to_vec()), [want.clone(), want]);
        }
    }

    /// A pack put in and looked at for the first time.
    #[test]
    fn func_80089D90(c in whole(), good in prop_oneof![1 => Just(0u8), 3 => any::<u8>()], queue: bool, sizes in prop::array::uniform16(0usize..6)) {
        let c = Whole { good, ..c };
        let (mut s, mut pack) = put_files(&c, 0, false, [0; 2]);
        s.randomise_memory(c.seed ^ 0x9D90, PACK, 0x68);
        let mut rng = difftest::Rng::new(c.seed ^ 0x9D91);
        let (firsts, tables) = chains(&mut rng, c.banks, sizes.map(|n| n + 1), true);
        for (b, t) in tables.iter().enumerate() {
            put_table(&mut pack, b, t, [true; 2]);
        }
        let directory = 0x20 * places(c.banks).1;
        for (k, x) in firsts.iter().enumerate() {
            pack.banks[0][directory + 0x20 * k + 6..][..2].copy_from_slice(&x.to_be_bytes());
        }
        banks_said(&mut pack, &c, good);
        if queue {
            s.ctx.gpr[A1] = sext(PACK);
        }
        (s.ctx.gpr[A0], s.ctx.gpr[A1], s.ctx.gpr[A2]) = (sext(QUEUE), sext(PACK), sext(c.channel));
        let (after, left, shown) = with_pack("func_80089D90", libultra::func_80089D90, &s, &pack)?;
        let result = after.ctx.gpr[V0];
        if shown {
            return Ok(());
        }
        prop_assert_eq!(result, 0);
        prop_assert_eq!([4, 8].map(|off| word(&after, PACK + off)), [QUEUE, c.channel]);
        // (Bit 1: files were taken off.)
        let files = |p: &hw::Pack| p.banks[0][directory..][..0x200].to_vec();
        prop_assert_eq!(word(&after, PACK), if files(&left) == files(&pack) { 1 } else { 3 });
        prop_assert_eq!([word(&after, PACK + 0x5C) as usize, word(&after, PACK + 0x60) as usize], [places(c.banks).1, places(c.banks).0]);
        for (b, t) in tables.iter().enumerate() {
            prop_assert_eq!(table(&left, b, false)[1..].to_vec(), t[1..].to_vec());
        }
        prop_assert!((0..16).all(|k| left.banks[0][directory + 0x20 * k..][..6] == pack.banks[0][directory + 0x20 * k..][..6] || firsts[k] == 0));
    }
}
