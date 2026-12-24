//! The hardware doubles (difftest::hw) against N64Recomp's generated C of
//! the same functions (oracle::probes). The C reads and writes device
//! registers past RDRAM (`0xA4xxxxxx`), so it runs on a buffer that covers
//! them, the register's word placed where the C's `MEM_W` looks for it;
//! the double runs on an ordinary state, through the oracle's stub. Both
//! must leave the same registers, Status and RDRAM, and the double must
//! write the C's word to its register model.

// Tests are named after the functions (func_80090500), capitals included.
#![allow(non_snake_case)]

use std::sync::{Mutex, OnceLock};

use difftest::rom::baserom;
use difftest::{hw, State};
use game::imports;
use game::recomp::{reg::*, RecompContext, RecompFn};
use proptest::prelude::*;

const MI_INTR_MASK: u32 = 0xA430_000C;
const AI_LEN: u32 = 0xA450_0004;
const GLOBAL_MASK: u32 = 0x800A_7B50;
const IM_TABLE: u32 = 0x800A_DF90;

/// Bytes from RDRAM's base (KSEG0 `0x80000000`) to the end of the highest
/// register used; one buffer for every test (about 620 MB, mostly never
/// touched).
const BIG: usize = (hw::SI_STATUS - 0x8000_0000) as usize + 4;

fn big() -> &'static Mutex<Vec<u8>> {
    static B: OnceLock<Mutex<Vec<u8>>> = OnceLock::new();
    B.get_or_init(|| Mutex::new(vec![0u8; BIG]))
}

fn wr(s: &mut State, a: u32, v: u32) {
    s.rdram.mem().write_u32(a, v);
}

fn word(s: &State, a: u32) -> u32 {
    s.rdram.as_words()[((a - 0x8000_0000) / 4) as usize]
}

/// The halfwords of `__osRcpImTable` as the ROM has them.
fn rom_table() -> Vec<u16> {
    let rom = baserom();
    (0..64u32)
        .map(|k| {
            let o = (IM_TABLE + 2 * k - 0x8000_0400 + 0x1000) as usize;
            u16::from_be_bytes([rom[o], rom[o + 1]])
        })
        .collect()
}

/// Runs the generated C of `name` on the big buffer: RDRAM is `s`'s, the
/// register words are `regs` (address, value). Returns the context after
/// and each register word after.
fn run_c(name: &str, s: &State, regs: &[(u32, u32)]) -> (Box<RecompContext>, Vec<u32>, bool) {
    let (ctx, after, rdram) = run_c_all(name, s, regs);
    (ctx, after, rdram == s.rdram.as_words())
}

/// As [`run_c`], with RDRAM after.
fn run_c_all(name: &str, s: &State, regs: &[(u32, u32)]) -> (Box<RecompContext>, Vec<u32>, Vec<u32>) {
    let f: RecompFn = oracle::probes::by_name(name).unwrap_or_else(|| panic!("no probe for {name}"));
    let mut buf = big().lock().unwrap_or_else(|e| e.into_inner());
    let words = s.rdram.as_words();
    // SAFETY: the words' own bytes, as N64Recomp's MEM_ macros see them.
    let bytes = unsafe { std::slice::from_raw_parts(words.as_ptr().cast::<u8>(), 4 * words.len()) };
    buf[..bytes.len()].copy_from_slice(bytes);
    let reg_at = |a: u32| (a - 0x8000_0000) as usize;
    for &(a, v) in regs {
        buf[reg_at(a)..reg_at(a) + 4].copy_from_slice(&v.to_ne_bytes());
    }
    let mut ctx = s.ctx.clone();
    ctx.fix_f_odd();
    // SAFETY: the buffer covers RDRAM and every register the C touches; ctx
    // is exclusive.
    unsafe { f(buf.as_mut_ptr(), &mut *ctx) };
    let after: Vec<u32> = regs.iter().map(|&(a, _)| u32::from_ne_bytes(buf[reg_at(a)..reg_at(a) + 4].try_into().unwrap())).collect();
    let mut rdram = vec![0u32; words.len()];
    // SAFETY: `rdram` has as many bytes; a byte copy (in one piece: word by word it was nearly all of the test's time).
    unsafe { std::ptr::copy_nonoverlapping(buf.as_ptr(), rdram.as_mut_ptr().cast::<u8>(), 4 * words.len()) };
    (ctx, after, rdram)
}

fn same_ctx(c: &RecompContext, d: &RecompContext) -> Result<(), TestCaseError> {
    for r in 0..32 {
        prop_assert_eq!(c.gpr[r], d.gpr[r], "${}", difftest::GPR_NAMES[r]);
    }
    for r in 0..32 {
        prop_assert_eq!(c.fpr[r].u64, d.fpr[r].u64, "$f{}", r);
    }
    prop_assert_eq!((c.hi, c.lo), (d.hi, d.lo));
    prop_assert_eq!(c.status_reg, d.status_reg);
    Ok(())
}

/// A table entry the MI mask write accepts: each of the six pairs clear,
/// set or neither.
fn command() -> BoxedStrategy<u16> {
    prop::array::uniform6(0u16..3).prop_map(|p| p.iter().enumerate().map(|(k, &c)| c << (2 * k)).sum()).boxed()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// Random masks, Status, global mask and initial MI bits; the ROM's
    /// table, or table entries written (valid commands only).
    #[test]
    fn func_80090500(seed: u64, im: u32, status: u32, global in prop_oneof![Just(0x003F_FF01u32), any::<u32>()], mi in 0u32..64,
                     table in prop_oneof![Just(None), prop::collection::vec(command(), 64).prop_map(Some)], hi: u32) {
        let mut s = State::new();
        s.randomise_registers(seed);
        s.ctx.gpr[A0] = if hi & 1 == 0 { im as i32 as i64 as u64 } else { u64::from(hi) << 32 | u64::from(im) };
        s.ctx.status_reg = status;
        wr(&mut s, GLOBAL_MASK, global);
        let entries = table.unwrap_or_else(rom_table);
        for (k, e) in entries.iter().enumerate() {
            s.rdram.mem().write_u16(IM_TABLE + 2 * k as u32, *e);
        }
        let (c, regs, rdram_same) = run_c("func_80090500", &s, &[(MI_INTR_MASK, mi)]);
        prop_assert!(rdram_same, "the C wrote RDRAM");
        let (_d, model) = hw::install_int_mask(mi);
        let mut d = s.clone();
        d.run(imports::func_80090500);
        same_ctx(&c, &d.ctx)?;
        prop_assert!(d.rdram.as_words() == s.rdram.as_words(), "the double wrote RDRAM");
        prop_assert_eq!(&model.borrow().writes, &vec![regs[0]]);
    }

    #[test]
    fn func_800883E0(seed: u64, len in prop_oneof![Just(0u32), 0u32..1 << 18, Just((1 << 18) - 8)]) {
        let mut s = State::new();
        s.randomise_registers(seed);
        let (c, _, rdram_same) = run_c("func_800883E0", &s, &[(AI_LEN, len)]);
        prop_assert!(rdram_same);
        let _d = hw::install_ai_length(vec![len]);
        let mut d = s.clone();
        d.run(imports::func_800883E0);
        same_ctx(&c, &d.ctx)?;
    }
}

/// The ROM's table holds valid commands only (the double refuses others).
#[test]
fn rom_im_table_is_valid() {
    let mut m = hw::MiMask::default();
    for e in rom_table() {
        m.write(u32::from(e));
    }
}

/// The register model: clear/set pairs, and each run starts again from the
/// injected bits (with no writes).
#[test]
fn mi_mask_model() {
    // SP, AI, PI masked; then pairs (from bit 0): clear SP, set SI, nothing
    // for AI and VI, clear PI, set DP.
    let mut m = hw::MiMask { bits: 0b01_0101, writes: Vec::new() };
    m.write(0b10_01_00_00_10_01);
    assert_eq!(m.bits, 0b10_0110, "SI, AI and DP");
    let (_d, model) = hw::install_int_mask(0b11_0000);
    let mut s = State::new();
    s.ctx.status_reg = 0x2000_0000;
    wr(&mut s, GLOBAL_MASK, 0x003F_FF01);
    for e in 0..64u32 {
        s.rdram.mem().write_u16(IM_TABLE + 2 * e, 0x0555);
    }
    s.ctx.gpr[A0] = 0x003F_FF01;
    let mut first = s.clone();
    first.run(imports::func_80090500);
    assert_eq!(model.borrow().bits, 0, "0x555 clears all six");
    let mut second = s.clone();
    second.run(imports::func_80090500);
    assert_eq!(first.ctx.gpr[V0], second.ctx.gpr[V0], "a new run starts from the injected bits");
    assert_eq!(model.borrow().writes, vec![0x555]);
    assert_eq!(word(&first, GLOBAL_MASK), 0x003F_FF01);
}

/// A write with both bits of a pair set is refused.
#[test]
#[should_panic(expected = "clears and sets")]
fn mi_mask_refuses_both() {
    hw::MiMask::default().write(0b11 << 4);
}

// ---- the SP's, AI's and SI's registers (install_devices) ----

const RDRAM_AT: u32 = 0x8014_0000;
const BUFFER_ENDED: u32 = 0x800A_69A0;
/// What a register the C is expected to write holds before.
const UNTOUCHED: u32 = 0x5EED_1E55;

/// One call: the function, its arguments, the word of its status register, the byte
/// `0x800A69A0`.
#[derive(Clone, Debug)]
struct Device {
    name: &'static str,
    status: u32,
    args: [u32; 4],
    ended: u8,
}

fn device() -> BoxedStrategy<Device> {
    let names = ["func_800882B0", "func_8008ADA0", "func_8008D420", "func_800907D0", "func_800938F0", "func_80093980", "func_80093990", "func_800939D0", "func_80093A60"];
    let address = prop_oneof![3 => 0x8000_0000u32..0x8080_0000, 1 => 0x8000_0000u32..0xC000_0000, 1 => (0x4_0000u32..0x4_0400).prop_map(|k| k << 13)];
    (prop::sample::select(names.to_vec()), prop_oneof![2 => any::<u32>().prop_map(|x| x & !0x8000_001F), 1 => any::<u32>(), 1 => 0u32..32], (0u32..3, address, 0u32..0x4000, any::<u32>(), prop_oneof![1 => Just(0u8), 1 => any::<u8>()]))
        .prop_map(|(name, status, (way, address, bytes, x, ended))| {
            let args = match name {
                // (The buffer may go 0x2000 lower, still in KSEG0: `__osProbeTLB` isn't modelled.)
                "func_800882B0" => [address.max(0x8000_2000), if x & 1 == 0 { bytes } else { 0x2000u32.wrapping_sub(address) & 0x1FFF }, x, x],
                "func_800907D0" => [way, address, x, x],
                "func_800939D0" => [way, x, address, bytes],
                _ => [x; 4],
            };
            Device { name, status, args, ended }
        })
        .boxed()
}

/// Every register the functions write, and the three they read.
const WRITTEN: [u32; 10] = [
    hw::SP_MEM_ADDR,
    hw::SP_MEM_ADDR + 4,
    hw::SP_MEM_ADDR + 8,
    hw::SP_MEM_ADDR + 0xC,
    hw::SP_PC,
    hw::AI_DRAM_ADDR,
    hw::AI_DRAM_ADDR + 4,
    hw::SI_DRAM_ADDR,
    hw::SI_DRAM_ADDR + 4,
    hw::SI_DRAM_ADDR + 0x10,
];
const STATUS: [u32; 3] = [hw::SP_STATUS, hw::AI_STATUS, hw::SI_STATUS];

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1024))]

    /// Each function on a device's registers that has generated C, its callees the
    /// doubles (or the oracle's C) in both runs.
    #[test]
    fn device_registers(seed: u64, d in device()) {
        let mut s = State::new();
        s.randomise_registers(seed);
        s.ctx.gpr[SP] = RDRAM_AT as i32 as i64 as u64;
        for (r, v) in (A0..).zip(d.args) {
            s.ctx.gpr[r] = v as i32 as i64 as u64;
        }
        s.rdram.mem().write_u8(BUFFER_ENDED, d.ended);
        let (_d, model) = hw::install_devices(&STATUS.map(|a| (a, vec![d.status])));
        let regs: Vec<(u32, u32)> = WRITTEN.iter().map(|&a| (a, UNTOUCHED)).chain(STATUS.map(|a| (a, d.status))).collect();
        let (c, after, rdram) = run_c_all(d.name, &s, &regs);
        let port = by_name(d.name);
        let mut r = s.clone();
        r.run(port);
        same_ctx(&c, &r.ctx)?;
        prop_assert!(rdram == r.rdram.as_words(), "RDRAM");
        // The double's words are where the C put them, and nowhere else.
        let model = model.borrow();
        let mut want: Vec<(u32, u32)> = regs.clone();
        for &(a, v) in &model.writes {
            want.iter_mut().find(|(r, _)| *r == a).unwrap().1 = v;
        }
        prop_assert_eq!(after, want.iter().map(|w| w.1).collect::<Vec<_>>());
        prop_assert_eq!(model.reads.len(), usize::from(d.name != "func_80093980"));
    }
}

const OS_CLOCK: u32 = 0x800A_7B48;
const VI_CURR: u32 = 0x800A_7F50;
const VI_NEXT: u32 = 0x800A_7F54;
/// The next settings of the picture, its mode, the current ones.
const NEXT: u32 = 0x8030_0000;
const MODE: u32 = 0x8030_1000;
const CURRENT: u32 = 0x8030_2000;
const THREAD: u32 = 0x8030_3000;

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1024))]

    /// The AI's rate, the PI's domains, a word of the cartridge, the VI's settings.
    #[test]
    fn device_registers_more(seed: u64, name in prop::sample::select(vec!["func_80088150", "func_8008BF3C", "func_8008D12C", "func_80092560", "func_80093890", "func_800941E0"]), words in prop::array::uniform32(any::<u32>()), rate in prop_oneof![4 => 4000u32..50_000, 2 => any::<u32>(), 1 => 1u32..200], clock in prop_oneof![3 => Just(48_681_812u32), 1 => any::<u32>()], cart in 0u32..0x1000, scale in 0.0f32..2.0) {
        let mut s = State::new();
        s.randomise_registers(seed);
        s.randomise_memory(seed ^ 1, NEXT, 0x100);
        s.randomise_memory(seed ^ 2, MODE, 0x100);
        s.randomise_memory(seed ^ 3, CURRENT, 0x100);
        s.ctx.gpr[SP] = RDRAM_AT as i32 as i64 as u64;
        for (a, v) in [(0x8000_0308, 0), (OS_CLOCK, clock), (VI_NEXT, NEXT), (VI_CURR, CURRENT), (NEXT + 4, 0x8010_0000 | cart << 6), (NEXT + 8, MODE), (NEXT + 0x24, scale.to_bits()), (0x800A_7B7C, words[31] & 1)] {
            wr(&mut s, a, v);
        }
        // The running thread, one that could run, the end of the lists.
        s.randomise_memory(seed ^ 4, THREAD, 0x1B0);
        s.randomise_memory(seed ^ 5, THREAD + 0x1000, 0x20);
        for (a, v) in [(0x800A_7BC0, THREAD), (THREAD + 4, words[24] % 128), (THREAD + 0x18, words[25] & 1), (0x800A_7BB8, THREAD + 0x1000), (THREAD + 0x1000, 0x800A_7BB0), (THREAD + 0x1004, words[26] % 128), (0x800A_7BB0, 0), (0x800A_7BB4, u32::MAX), (GLOBAL_MASK, words[27]), (0x8000_0300, words[28] % 4)] {
            wr(&mut s, a, v);
        }
        if words[29] & 3 == 0 {
            s.ctx.status_reg &= !0xFF00;
        }
        let place = 0x0470_0000 + 4 * cart;
        s.ctx.gpr[A0] = if name == "func_80088150" { rate as i32 as i64 as u64 } else if name == "func_8008D12C" { if words[30] & 3 == 0 { 0 } else { 0x800A_7BB8u32 as i32 as i64 as u64 } } else { u64::from(place) };
        s.ctx.gpr[A1] = RDRAM_AT as i32 as i64 as u64 + 0x100;
        // (The PI is free: a word that says it isn't would be read for ever.)
        let regs: Vec<(u32, u32)> = (0..14).map(|k| (hw::VI_CONTROL + 4 * k, if name == "func_80092560" && k == 4 { words[4] % 11 } else { words[k as usize] }))
            .chain([(hw::AI_DRAM_ADDR + 8, UNTOUCHED), (hw::AI_DRAM_ADDR + 0x10, UNTOUCHED), (hw::AI_DRAM_ADDR + 0x14, UNTOUCHED), (hw::PI_STATUS, words[14] & !3), (0xA000_0000 | place, words[15])])
            .chain((0..8).map(|k| (hw::PI_STATUS + 4 + 4 * k, words[16 + k as usize])))
            .chain([(MI_INTR_MASK, if words[31] & 2 == 0 { 0 } else { words[23] & 0x3F })])
            .collect();
        let (_d, model) = hw::install_devices(&regs.iter().map(|&(a, v)| (a, vec![v])).collect::<Vec<_>>());
        let (c, after, rdram) = run_c_all(name, &s, &regs);
        let mut r = s.clone();
        r.run(by_name(name));

        same_ctx(&c, &r.ctx)?;
        prop_assert!(rdram == r.rdram.as_words(), "RDRAM");
        let model = model.borrow();
        let mut want = regs.clone();
        // (`func_80092560` calls `func_800941E0`, a double in the C's run too: its writes aren't the C's.)
        for &(a, v) in &model.writes[..if name == "func_80092560" { 1 } else { model.writes.len() }] {
            want.iter_mut().find(|(r, _)| *r == a).unwrap().1 = v;
        }
        prop_assert_eq!(after, want.iter().map(|w| w.1).collect::<Vec<_>>());
        match name {
            "func_80088150" => {
                let ticks = (f64::from(clock) / f64::from(rate) + 0.5) as u64;
                prop_assert_eq!(model.writes.is_empty(), (r.ctx.gpr[V0] as i64) == -1 && model.writes.is_empty());
                // (The clock is a signed word to it.)
                if ticks < 131 && clock < 1 << 31 {
                    prop_assert!(model.writes.is_empty());
                } else if ticks > 133 && ticks < 1 << 20 && clock < 1 << 31 {
                    let told = model.writes[0].1 + 1;
                    prop_assert!((i64::from(told) - ticks as i64).abs() <= 1);
                    prop_assert_eq!(&model.writes[1..], &[(hw::AI_DRAM_ADDR + 0x14, (told / 66 & 0xFF).min(16).wrapping_sub(1)), (hw::AI_DRAM_ADDR + 8, 1)][..]);
                    prop_assert_eq!(r.ctx.gpr[V0] as u32, clock / told);
                }
            }
            "func_8008BF3C" => {
                let mut bytes = |a: u32| [5, 8, 6, 7].map(|k| r.rdram.mem().read_u8(a + k));
                prop_assert_eq!((bytes(0x8014_B0F0), bytes(0x8014_B168)), ([16, 17, 18, 19].map(|k| words[k] as u8), [20, 21, 22, 23].map(|k| words[k] as u8)));
            }
            "func_8008D12C" => {
                // It waits after those of its priority or a higher one.
                let queued = words[30] & 3 != 0;
                let first = if queued && words[24] % 128 > words[26] % 128 { THREAD } else { THREAD + 0x1000 };
                prop_assert_eq!(word(&r, 0x800A_7BB8), first);
                prop_assert_eq!((word(&r, THREAD + 0x9C), word(&r, THREAD + 0xF4)), (s.ctx.gpr[S0] as u32, s.ctx.gpr[SP] as u32));
                prop_assert!(model.writes.is_empty());
            }
            "func_80092560" => {
                prop_assert_eq!((word(&r, VI_CURR), word(&r, VI_NEXT)), (0x800A_7F20, 0x800A_7EF0));
                prop_assert_eq!(word(&r, 0x800A_7F28), [0x800A_7FD0, 0x800A_8070, 0x800A_8020, 0x800A_8070][(words[28] % 4) as usize]);
                prop_assert_eq!((model.writes[0], model.writes.len()), ((hw::VI_CONTROL, 0), 14));
            }
            "func_80093890" => prop_assert_eq!((word(&r, RDRAM_AT + 0x100), r.ctx.gpr[V0]), (words[15], 0)),
            _ => {
                prop_assert_eq!((word(&r, VI_CURR), word(&r, VI_NEXT)), (NEXT, CURRENT));
                prop_assert!((0..12).all(|k| word(&r, NEXT + 4 * k) == word(&r, CURRENT + 4 * k)));
                prop_assert_eq!(model.writes.len(), 14 - 1);
            }
        }
    }
}

/// Doubled functions no port calls yet: the oracle's stubs.
mod stubs {
    use game::recomp::RecompContext;
    extern "C" {
        pub fn func_80087CC0(rdram: *mut u8, ctx: *mut RecompContext);
        pub fn func_8008D420(rdram: *mut u8, ctx: *mut RecompContext);
    }
}

fn by_name(name: &str) -> RecompFn {
    match name {
        "func_800882B0" => imports::func_800882B0,
        "func_80088150" => imports::func_80088150,
        "func_8008ADA0" => imports::func_8008ADA0,
        "func_8008BF3C" => imports::func_8008BF3C,
        "func_8008D12C" => imports::func_8008D12C,
        "func_80092560" => imports::func_80092560,
        "func_80093890" => imports::func_80093890,
        "func_800941E0" => imports::func_800941E0,
        "func_8008D420" => stubs::func_8008D420,
        "func_800907D0" => imports::func_800907D0,
        "func_800938F0" => imports::func_800938F0,
        "func_80093980" => imports::func_80093980,
        "func_80093990" => imports::func_80093990,
        "func_800939D0" => imports::func_800939D0,
        "func_80093A60" => imports::func_80093A60,
        _ => panic!("{name}"),
    }
}

/// The injected words come one after the other, again from the first in the
/// next run; the writes are the last run's.
#[test]
fn device_words_in_turn() {
    let (_d, model) = hw::install_devices(&[(hw::SP_STATUS, vec![1, 0x8000_0002])]);
    let mut s = State::new();
    s.ctx.gpr[A0] = 7;
    for _ in 0..2 {
        s.run(imports::func_80093980);
        s.run(imports::func_800938F0);
        assert_eq!(s.ctx.gpr[V0], 1);
        assert_eq!((model.borrow().reads.clone(), model.borrow().writes.clone()), (vec![hw::SP_STATUS], vec![]));
    }
}

/// The cache functions, which have no generated C, by a small interpreter of the
/// ROM's own instructions.
#[test]
fn cache_functions() {
    let rom = baserom();
    let (_d, _) = hw::install_devices(&[]);
    let at = |a: u32| {
        let o = (a - 0x8000_0400 + 0x1000) as usize;
        u32::from_be_bytes(rom[o..o + 4].try_into().unwrap())
    };
    let run = |entry: u32, g: &mut [u64; 32]| {
        let (mut pc, mut next) = (entry, entry + 4);
        for _ in 0..20_000 {
            let i = at(pc);
            let (rs, rt, rd) = ((i >> 21 & 31) as usize, (i >> 16 & 31) as usize, (i >> 11 & 31) as usize);
            let imm = i as u16 as i16 as i64 as u64;
            let mut after = next.wrapping_add(4);
            let low = |x: u64| x as i32 as i64 as u64;
            let mut branch = |on: bool| if on { after = pc.wrapping_add(4).wrapping_add((imm as u32) << 2) };
            match (i >> 26, i & 63) {
                (0, 0) if i == 0 => {}
                (0, 2) => g[rd] = low(u64::from(g[rt] as u32 >> (i >> 6 & 31))),
                // (COP0: EntryHi reads 0, nothing else is read; writes and tlbwi change nothing here.)
                (0x10, _) => {
                    if rs == 0 {
                        assert_eq!(rd, 10);
                        g[rt] = 0;
                    }
                }
                (0, 0x21) => g[rd] = low(g[rs].wrapping_add(g[rt])),
                (0, 0x23) => g[rd] = low(g[rs].wrapping_sub(g[rt])),
                (0, 0x25) => g[rd] = g[rs] | g[rt],
                (0, 0x2B) => g[rd] = u64::from(g[rs] < g[rt]),
                (0, 8) => after = g[rs] as u32,
                (4, _) => branch(g[rs] == g[rt]),
                (5, _) => branch(g[rs] != g[rt]),
                (6, _) => branch(g[rs] as i64 <= 0),
                (9, _) => g[rt] = low(g[rs].wrapping_add(imm)),
                (0xC, _) => g[rt] = g[rs] & u64::from(i as u16),
                (0xF, _) => g[rt] = low(u64::from(i << 16)),
                (0x2F, _) => {}
                _ => panic!("{pc:#x}: {i:#010x}"),
            }
            (pc, next) = (next, after);
            if pc == 0x1234_5678 {
                return;
            }
        }
        panic!("{entry:#x} doesn't return");
    };
    let mut runner = proptest::test_runner::TestRunner::new(ProptestConfig::with_cases(4096));
    let bytes = prop_oneof![3 => 0u32..0x80, 2 => 0u32..0x2100, 1 => 0x3F00u32..0x4100, 1 => any::<u32>()];
    runner
        .run(&(any::<u64>(), 0u32..5, any::<u32>(), bytes), |(seed, which, address, bytes)| {
            let (entry, f): (u32, RecompFn) = [(0x8008_7CC0, stubs::func_80087CC0 as RecompFn), (0x8009_3900, imports::func_80093900), (0x8008_8AD0, imports::func_80088AD0), (0x8009_3CD0, hw::port("func_80093CD0")), (0x8009_3D50, hw::port("func_80093D50"))][which as usize];
            let mut s = State::new();
            s.randomise_registers(seed);
            s.ctx.gpr[A0] = address as i32 as i64 as u64;
            s.ctx.gpr[A1] = bytes as i32 as i64 as u64;
            s.ctx.gpr[RA] = 0x1234_5678;
            let mut g = s.ctx.gpr;
            run(entry, &mut g);
            s.run(f);
            for r in 0..32 {
                prop_assert_eq!(s.ctx.gpr[r], g[r], "${}", difftest::GPR_NAMES[r]);
            }
            Ok(())
        })
        .unwrap();
}
