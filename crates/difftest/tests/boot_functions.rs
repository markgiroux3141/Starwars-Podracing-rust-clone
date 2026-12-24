//! The console's start up to the main loop (game::boot) and the managers' threads (game::os), C against
//! port: the bodies that don't return by `difftest::endless`.

// Tests are named after the functions (func_8002F750), capitals included.
#![allow(non_snake_case)]

use difftest::endless::compare_endless;
use difftest::rom::baserom;
use difftest::{hw, port_under_test, Rng, State};
use game::recomp::{reg::*, RecompContext, RecompFn};
use game::{boot, os};
use n64mem::Mem;
use proptest::prelude::*;

const SP_AT: u32 = 0x803F_0000;

fn sext(v: u32) -> u64 {
    v as i32 as i64 as u64
}

fn word(s: &State, a: u32) -> u32 {
    s.rdram.as_words()[((a - 0x8000_0000) / 4) as usize]
}

/// The data segment as the ROM has it, random registers and stack.
fn state(seed: u64) -> State {
    let mut s = State::new();
    s.randomise_registers(seed);
    s.randomise_memory(seed ^ 3, SP_AT - 0x400, 0x800);
    s.ctx.gpr[SP] = sext(SP_AT);
    s.ctx.status_reg = 0x2000_FF01;
    let rom = baserom();
    let mut m = s.rdram.mem();
    for va in (0x8009_8000u32..0x800A_E8B0).step_by(4) {
        let o = (va - 0x8000_0400 + 0x1000) as usize;
        m.write_u32(va, u32::from_be_bytes(rom[o..o + 4].try_into().unwrap()));
    }
    s
}

/// Now and then 1, else 0.
fn seldom(r: &mut Rng, of: u32) -> u64 {
    u64::from(r.next_u32() % of == 0)
}

fn main_loop(r: &mut Rng, _was: &[u64; 32], name: &str, m: &mut Mem, ctx: &mut RecompContext) {
    match name {
        // The reset button, and the pause.
        "func_8002FDBC" => ctx.gpr[V0] = seldom(r, 24),
        "func_8002F054" => ctx.gpr[V0] = seldom(r, 3),
        // The buttons, and the time of a round.
        "func_8000C530" => {
            m.write_u32(0x800D_7700, r.next_u32());
            m.write_u32(0x800D_76F0, r.next_u32());
        }
        "func_80081360" => {
            let dt = f64::from(r.next_u32() % 64) / 64.0;
            m.write_u32(0x8012_0BF0, (dt.to_bits() >> 32) as u32);
            m.write_u32(0x8012_0BF4, dt.to_bits() as u32);
        }
        _ => {}
    }
}

/// Half pictures, timers that run out, other messages.
fn vi_manager(r: &mut Rng, was: &[u64; 32], name: &str, m: &mut Mem, ctx: &mut RecompContext) {
    const CONTEXT: u32 = 0x8030_0000;
    match name {
        "func_80087E80" => {
            let message = 0x8030_1000;
            m.write_u16(message, [0xD, 0xD, 0xD, 0xE, 0xC, 0xF, 0][(r.next_u32() % 7) as usize]);
            m.write_u32(was[A1] as u32, message);
        }
        "func_800941D0" => {
            m.write_u16(CONTEXT + 2, (r.next_u32() % 4) as u16);
            m.write_u32(CONTEXT + 0x10, if r.next_u32() & 1 == 0 { 0 } else { 0x800D_9C10 });
            m.write_u32(CONTEXT + 0x14, r.next_u32());
            ctx.gpr[V0] = sext(CONTEXT);
        }
        _ => {}
    }
}

/// Requests of every kind, some by a handle, some of the disk drive's.
fn pi_manager(r: &mut Rng, was: &[u64; 32], name: &str, m: &mut Mem, ctx: &mut RecompContext) {
    let sp = ctx.gpr[SP] as u32;
    const REQUEST: u32 = 0x8030_2000;
    const HANDLE: u32 = 0x8030_3000;
    if name.starts_with("func_800944E0") || name.starts_with("func_800945C0") {
        ctx.gpr[V0] = if r.next_u32() % 3 == 0 { u64::MAX } else { 0 };
    }
    if name == "func_80097B80" {
        m.write_u32(sp + 0x24, r.next_u32());
    }
    // A new request; the other two queues bring tokens, and one that is being done stays as it is but for how far its
    // blocks are.
    if name == "func_80087E80" && was[A1] as u32 != sp + 0x44 {
        m.write_u32(was[A1] as u32, r.next_u32());
        if m.read_u32(m.read_u32(sp + 0x44) + 0x14) == HANDLE {
            m.write_u32(HANDLE + 0x2C, r.next_u32() % 2);
            m.write_u32(HANDLE + 0x2C + 0x24 * u32::from(m.read_u16(HANDLE + 0x1A)), if r.next_u32() % 2 == 0 { 0x1D } else { r.next_u32() % 2 });
        }
    } else if name == "func_80087E80" {
        m.write_u16(REQUEST, if r.next_u32() % 8 == 0 { r.next_u32() as u16 } else { 9 + (r.next_u32() % 9) as u16 });
        for off in [4, 8, 0xC, 0x10] {
            m.write_u32(REQUEST + off, r.next_u32());
        }
        m.write_u32(REQUEST + 0x14, if r.next_u32() % 3 == 0 { 0 } else { HANDLE });
        m.write_u8(HANDLE + 4, if r.next_u32() % 3 == 0 { r.next_u32() as u8 } else { 2 });
        m.write_u32(HANDLE + 0x14, [0, 0, 1, 2, 3][(r.next_u32() % 5) as usize]);
        m.write_u16(HANDLE + 0x18, (r.next_u32() % 4) as u16);
        m.write_u16(HANDLE + 0x1A, (r.next_u32() % 3) as u16);
        m.write_u32(HANDLE + 0x2C, r.next_u32() % 2);
        for k in 0..3 {
            let block = HANDLE + 0x2C + 0x24 * k;
            m.write_u32(block, if r.next_u32() % 2 == 0 { 0x1D } else { r.next_u32() % 2 });
        }
        m.write_u32(sp + 0x44, REQUEST);
    }
}

/// `osPiRawStartDma` looks until the PI is free. (The C's registers are plain memory in a test, so only the port can see
/// one change; the loop's form is the C's.)
#[test]
fn raw_transfer_waits() {
    for busy in 0..4u32 {
        let mut s = state(u64::from(busy));
        for (r, v) in (A0..).zip([0, 0x1000, 0x8010_0000, 0x100]) {
            s.ctx.gpr[r] = v;
        }
        s.ctx.gpr[A2] = sext(0x8010_0000);
        let words: Vec<u32> = (0..busy).map(|k| 1 + k).chain([0]).collect();
        let (_d, model) = hw::install_device_ports(&[(os::PI_STATUS, words)], &[("func_800944E0", None)]);
        s.run(symbol("func_800944E0"));
        assert_eq!(s.ctx.gpr[V0], 0);
        assert_eq!(model.borrow().writes.len(), 3, "{busy}");
        assert_eq!(model.borrow().reads, vec![os::PI_STATUS; busy as usize + 1]);
    }
}

/// Each port on device registers is a contract double of the tests, and has its C to be checked against if there is any.
#[test]
fn ports_on_registers_are_doubles() {
    const NO_C: [&str; 5] = ["func_80087CC0", "func_80088AD0", "func_80093900", "func_80093CD0", "func_80093D50"];
    for p in os::PORTED {
        assert_eq!(oracle::doubles::listed(p.name), Some(oracle::doubles::Kind::Contract), "{}", p.name);
        assert_eq!(oracle::probes::by_name(p.name).is_none(), NO_C.contains(&p.name), "{}", p.name);
        assert!(game::PORTED.iter().all(|q| q.name != p.name), "{} is in both lists", p.name);
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    /// The set-up, rounds of the loop, the reset button at any of its looks, the loop it ends in.
    #[test]
    fn func_8002F750(seed: u64, calls in 1usize..260) {
        let mut s = state(seed);
        s.randomise_memory(seed ^ 1, 0x800A_2830, 0x10);
        let r = compare_endless("func_8002F750", port_under_test("func_8002F750", boot::func_8002F750), &s, seed, calls, &[], main_loop, &[]).map_err(TestCaseError::fail)?;
        prop_assert!(!r.returned);
        prop_assert_eq!(r.calls.len(), calls);
        let set_up = ["func_8002FCD8", "func_8002FDBC", "func_8002E8E8", "func_80018448", "func_8002FDBC", "func_800865E8", "func_8002E4B4", "func_80008610", "func_8002FDBC", "func_80031324", "func_8002FDBC"];
        prop_assert!(r.calls.iter().zip(set_up).all(|(c, n)| c.name == n));
    }

    #[test]
    fn func_8008BC30(seed: u64, calls in 1usize..120) {
        let mut s = state(seed);
        s.ctx.gpr[A0] = sext(0x800A_7B60);
        s.rdram.mem().write_u32(0x800A_7B6C, 0x8014_B080);
        let names = &["func_80087E80", "func_800941E0", "func_8008C930", "func_8008C550"];
        let r = compare_endless("func_8008BC30", os::func_8008BC30, &s, seed, calls, names, vi_manager, &[]).map_err(TestCaseError::fail)?;
        prop_assert!(!r.returned);
        // Each half picture is counted (the last may be on its way).
        let half_pictures = r.calls.iter().filter(|c| c.name == "func_8008C550").count() as u32;
        prop_assert!([half_pictures, half_pictures.wrapping_sub(1)].contains(&word(&r.after, 0x8014_C51C).wrapping_sub(word(&s, 0x8014_C51C)))
            || calls == 1);
    }

    #[test]
    fn func_800947F0(seed: u64, calls in 1usize..120) {
        let mut s = state(seed);
        s.ctx.gpr[A0] = sext(0x800A_7B80);
        s.randomise_memory(seed ^ 1, 0x8030_2000, 0x1200);
        for (off, v) in [(8, 0x8014_B100), (0xC, 0x8014_B200), (0x10, 0x8014_B300), (0x14, 0x8009_44E0), (0x18, 0x8009_45C0)] {
            s.rdram.mem().write_u32(0x800A_7B80 + off, v);
        }
        let names = &["func_80087E80", "func_8008C930", "func_800944E0", "func_800945C0", "func_800979F0", "func_80097B80"];
        let r = compare_endless("func_800947F0", os::func_800947F0, &s, seed, calls, names, pi_manager, &[os::PI_STATUS]).map_err(TestCaseError::fail)?;
        prop_assert!(!r.returned);
    }

    /// Every call answered at random; the standard's mode goes to the VI. (The idle loop returns here.)
    #[test]
    fn func_8002F550(seed: u64, standard in 0u32..4, stays in prop::bool::weighted(0.2)) {
        let mut s = state(seed);
        s.randomise_memory(seed ^ 1, 0x8011_4400, 0x200);
        s.rdram.mem().write_u32(0x8000_0300, standard);
        s.rdram.mem().write_u16(0x800A_2830, u16::from(stays));
        let r = compare_endless("func_8002F550", port_under_test("func_8002F550", boot::func_8002F550), &s, seed, 100, &[], |_, _, _, _, _| {}, &[]).map_err(TestCaseError::fail)?;
        prop_assert!(r.returned);
        let from = [0x800A_6EC0, 0x800A_6A60, 0x800A_7320, 0x8011_44D8][standard as usize];
        for k in 0..20 {
            prop_assert_eq!([0x8011_44D8, 0x8011_4488].map(|a| word(&r.after, a + 4 * k)), [word(&s, from + 4 * k); 2]);
        }
        let names: Vec<&str> = r.calls.iter().map(|c| c.name.as_str()).collect();
        let started = if stays { &[][..] } else { &["func_8008B960"] };
        prop_assert_eq!(names, [&["func_8008BAB0", "func_8008A2F0", "func_8008A3B0", "func_8008BDC0", "func_8008B810"][..], started, &["func_8008BFB0"]].concat());
    }

    /// The entry point: a VI register, memory cleared, on to `func_8002F4D0`.
    #[test]
    fn func_80000450(seed: u64, whole: bool, high: bool) {
        let mut s = state(seed);
        s.randomise_memory(seed ^ 1, 0x800A_E8B0, 0x1000);
        s.randomise_memory(seed ^ 2, 0x803F_F000, 0x2000);
        // (On the console the stack is in what is cleared, so what it keeps there is lost.)
        if high {
            s.ctx.gpr[SP] = sext(0x8040_0800);
        }
        let (name, port): (&str, RecompFn) = if whole { ("recomp_entrypoint", boot::recomp_entrypoint) } else { ("func_80000450", boot::func_80000450) };
        // (From the entry point the next part is a call as any other, so it stops there.)
        let r = compare_endless(name, port, &s, seed, 100, &["func_80000450"], |_, _, _, _, _| {}, if whole { &[] } else { &[hw::VI_CONTROL + 0x24] }).map_err(TestCaseError::fail)?;
        prop_assert!(r.returned);
        prop_assert_eq!(r.calls.len(), 1);
        if !whole {
            prop_assert_eq!(&r.writes, &vec![(hw::VI_CONTROL + 0x24, 0)]);
            let words = r.after.rdram.as_words();
            prop_assert!(words[..0xA_E8B0 / 4] == s.rdram.as_words()[..0xA_E8B0 / 4]);
            prop_assert!(words[0x40_0000 / 4..] == s.rdram.as_words()[0x40_0000 / 4..] || s.ctx.gpr[SP] >= sext(0x8040_0000));
            prop_assert!(words[0xA_E8B0 / 4..0x3E_0000 / 4].iter().all(|&w| w == 0));
        }
    }

    /// `rom_read`, `rom_read_small`: the pieces asked for, the sound looked after between them.
    #[test]
    fn rom_reads(seed: u64, small: bool, from: u32, to: u32, bytes in prop_oneof![4 => 0i32..0x6000, 2 => (0i32..12, -1i32..3).prop_map(|(k, d)| (k << 11) + d), 1 => -5i32..5, 1 => Just(i32::MIN)]) {
        let mut s = state(seed);
        (s.ctx.gpr[A0], s.ctx.gpr[A1], s.ctx.gpr[A2]) = (sext(from), sext(to), sext(bytes as u32));
        let (name, port, piece): (&str, RecompFn, &str) = if small { ("func_80011D60", os::func_80011D60, "func_80011BDC") } else { ("func_80011CDC", os::func_80011CDC, "func_80011B18") };
        let r = compare_endless(name, port, &s, seed, 200, &[], |_, _, _, _, _| {}, &[]).map_err(TestCaseError::fail)?;
        prop_assert!(r.returned);
        let want: Vec<[u32; 3]> = (0..bytes.max(0) as u32).step_by(0x800).map(|k| [from.wrapping_add(k), to.wrapping_add(k), (bytes as u32 - k).min(0x800)]).collect();
        let got: Vec<[u32; 3]> = r.calls.iter().filter(|c| c.name == piece).map(|c| [A0, A1, A2].map(|a| c.gpr[a] as u32)).collect();
        prop_assert_eq!(got, want);
        prop_assert!(r.calls.iter().step_by(2).all(|c| c.name == "func_80008F28"));
    }

    /// The queues where a thread waits, or one that waited can go on: `__osEnqueueAndYield` and `osStartThread` are answered
    /// here, the former by a queue that has a message or room again, or (another was faster) still not.
    #[test]
    fn queues_that_wait(seed: u64, which in 0usize..3, count in 1u32..9, held in 0u32..10, first in 0u32..9, wait in 0u32..3, message: u32, others: [bool; 2], to in prop_oneof![1 => Just(0u32), 3 => Just(QUEUE + 0x200)]) {
        let mut s = state(seed);
        let held = held.min(count);
        let list = |on: bool| if on { QUEUE + 0x300 } else { 0x800A_7BB0 };
        for (off, v) in [(0, list(others[0])), (4, list(others[1])), (8, held), (0xC, first % count), (0x10, count), (0x14, QUEUE + 0x100), (0x300, 0x800A_7BB0)] {
            s.rdram.mem().write_u32(QUEUE + off, v);
        }
        s.rdram.mem().write_u32(0x800A_7BC0, QUEUE + 0x400);
        (s.ctx.gpr[A0], s.ctx.gpr[A1], s.ctx.gpr[A2]) = (sext(QUEUE), sext(if which == 0 { to } else { message }), u64::from(wait));
        let (name, port): (&str, RecompFn) = [("func_80087E80", os::func_80087E80 as RecompFn), ("func_8008C930", os::func_8008C930), ("func_8008C7B0", os::func_8008C7B0)][which];
        let r = compare_endless(name, port, &s, seed, 60, &["func_8008D12C"], queue_waits, &[]).map_err(TestCaseError::fail)?;
        prop_assert!(r.returned);
        let stuck = if which == 0 { held == 0 } else { held == count };
        let waits = stuck && if which == 0 { wait != 0 } else { wait == 1 };
        let done = !stuck || waits;
        prop_assert_eq!(r.after.ctx.gpr[V0], if done { 0 } else { u64::MAX });
        prop_assert_eq!(r.calls.iter().any(|c| c.name == "func_8008D12C"), waits);
        let place = QUEUE + 4 * u32::from(which != 0);
        prop_assert!(r.calls.iter().filter(|c| c.name == "func_8008D12C").all(|c| c.gpr[A0] as u32 == place));
        prop_assert_eq!(r.calls.iter().any(|c| c.name == "func_8008B960"), done && others[usize::from(which == 0)]);
        if waits {
            prop_assert_eq!(word(&r.after, QUEUE + 0x410) >> 16, 8);
        }
    }

    /// `osPiRawStartDma`, and the SI's words.
    #[test]
    fn raw_transfers(seed: u64, name in prop::sample::select(vec!["func_800944E0", "func_80097950", "func_80093C30", "func_80093C80"]), way in 0u32..4, place in 0u32..0x1000, busy in 0u32..8, bytes: u32, base in prop_oneof![Just(0u32), Just(0xB000_0000), any::<u32>()]) {
        const RAW: [u32; 6] = [0xA460_0000, 0xA460_0004, 0xA460_0008, 0xA460_000C, 0xA470_0000, 0xA480_0018];
        let mut s = state(seed);
        let regs = RAW.map(|a| if a == 0xA480_0018 { busy } else { a ^ seed as u32 });
        s.rdram.mem().write_u32(0x8000_0308, base);
        let args = match name {
            "func_800944E0" => [way, place << 4, 0x8010_0000 + 8 * place, bytes],
            "func_80093C30" => [0x0470_0000, SP_AT + 0x40, 0, 0],
            _ => [0x0470_0000, bytes, 0, 0],
        };
        for (r, v) in (A0..).zip(args) {
            s.ctx.gpr[r] = sext(v);
        }
        // (The bus is free: the function would look for ever.)
        let mut values: Vec<(u32, Vec<u32>)> = RAW.into_iter().zip(regs).map(|(a, v)| (a, vec![v])).collect();
        values.push((os::PI_STATUS, vec![bytes & !3]));
        let functions = ["func_800944E0", "func_80097950", "func_80093C30", "func_80093C80"].map(|n| (n, None));
        let (_d, model) = hw::install_device_ports(&values, &functions);
        // The C, on memory that has the registers.
        let mut c = s.clone();
        let mut words = regs;
        difftest::endless::on_registers(oracle::probes::by_name(name).unwrap(), &mut c, &[&RAW[..], &[os::PI_STATUS]].concat(), &[&regs[..], &[bytes & !3]].concat()).into_iter().zip(&mut words).for_each(|(v, w)| *w = v);
        let mut r = s.clone();
        r.run(symbol(name));
        r.calls.clear();
        let diffs = difftest::diff_states(&c, &r);
        prop_assert!(diffs.is_empty(), "{}: {:?}", name, &diffs[..diffs.len().min(8)]);
        let mut want = regs;
        for &(a, v) in &model.borrow().writes {
            want[RAW.iter().position(|&x| x == a).unwrap()] = v;
        }
        prop_assert_eq!(words, want);
        match name {
            "func_800944E0" => {
                prop_assert_eq!(r.ctx.gpr[V0], if way < 2 { 0 } else { u64::MAX });
                let length = if way == 0 { Some((0xA460_000C, bytes.wrapping_sub(1))) } else if way == 1 { Some((0xA460_0008, bytes.wrapping_sub(1))) } else { None };
                let told: Vec<(u32, u32)> = [(0xA460_0000, 0x10_0000 + 8 * place), (0xA460_0004, (base | place << 4) & 0x1FFF_FFFF)].into_iter().chain(length).collect();
                prop_assert_eq!(&model.borrow().writes, &told);
            }
            "func_80097950" => prop_assert_eq!(r.ctx.gpr[V0], u64::from(busy & 3 != 0)),
            "func_80093C30" if busy & 3 == 0 => prop_assert_eq!(word(&r, SP_AT + 0x40), regs[4]),
            "func_80093C80" if busy & 3 == 0 => prop_assert_eq!(&model.borrow().writes, &vec![(0xA470_0000, bytes)]),
            _ => prop_assert_eq!(r.ctx.gpr[V0], u64::MAX),
        }
    }

    /// `__osInitialize_common`: its calls answered here; the vectors, the clocks, the cold start's 64 bytes.
    #[test]
    fn func_8008B580(seed: u64, standard in 0u32..4, warm: bool, busy in 0u32..4, header in prop_oneof![Just(0x8037_1240u32), Just(0x0000_000F), any::<u32>()]) {
        let mut s = state(seed);
        // (The clocks: other values than those that go there.)
        s.randomise_memory(seed ^ 1, 0x800A_7B40, 0xC);
        let code = (0..4).map(|k| s.rdram.mem().read_u32(0x8008_CB00 + 4 * k)).collect::<Vec<_>>();
        for (off, v) in [(0x300, standard), (0x30C, u32::from(warm)), (0x31C, header), (0x320, busy)] {
            s.rdram.mem().write_u32(0x8000_0000 + off, v);
        }
        let names = &["func_80093C30", "func_80093C80", "func_80093900", "func_80093CD0", "func_80093D50", "func_80093890"];
        let r = compare_endless("func_8008B580", os::func_8008B580, &s, seed, 200, names, initialize, &[]).map_err(TestCaseError::fail)?;
        prop_assert!(r.returned);
        for vector in [0x8000_0000u32, 0x8000_0080, 0x8000_0100, 0x8000_0180] {
            prop_assert_eq!(&(0..4).map(|k| word(&r.after, vector + 4 * k)).collect::<Vec<_>>(), &code);
        }
        prop_assert_eq!(word(&r.after, 0x800A_7B48), [0x02F5_B2D2, 0x02E6_D354, 0x02E6_025C, 0x02E6_D354][standard as usize]);
        prop_assert_eq!(r.calls.iter().any(|c| c.name == "func_80092850"), !warm);
    }

    /// `func_800827C0`: its argument kept where the caller has room for it.
    #[test]
    fn func_800827C0(seed: u64, a: u32) {
        let mut s = state(seed);
        s.ctx.gpr[A0] = sext(a);
        let r = compare_endless("func_800827C0", os::func_800827C0, &s, seed, 1, &[], |_, _, _, _, _| {}, &[]).map_err(TestCaseError::fail)?;
        prop_assert_eq!(word(&r.after, SP_AT), a);
    }

    /// `__osSetFpcCsr`, as libultra uses it.
    #[test]
    fn func_80093C20(seed: u64, high in 0u32..1 << 22) {
        let mut s = state(seed);
        s.ctx.gpr[A0] = sext(high << 2);
        let r = compare_endless("func_80093C20", port_under_test("func_80093C20", game::libultra::func_80093C20), &s, seed, 1, &[], |_, _, _, _, _| {}, &[]).map_err(TestCaseError::fail)?;
        prop_assert_eq!(r.after.ctx.gpr[V0], 0);
    }
}

/// The symbol the game calls: the test's double.
fn symbol(name: &str) -> RecompFn {
    match name {
        "func_800944E0" => symbols::func_800944E0,
        "func_80097950" => symbols::func_80097950,
        "func_80093C30" => game::imports::func_80093C30,
        _ => game::imports::func_80093C80,
    }
}

mod symbols {
    use game::recomp::RecompContext;
    extern "C" {
        pub fn func_800944E0(rdram: *mut u8, ctx: *mut RecompContext);
        pub fn func_80097950(rdram: *mut u8, ctx: *mut RecompContext);
    }
}

const QUEUE: u32 = 0x8030_0000;

fn queue_waits(r: &mut Rng, was: &[u64; 32], name: &str, m: &mut Mem, _ctx: &mut RecompContext) {
    if name == "func_8008D12C" && r.next_u32() % 3 != 0 {
        // (Whoever sent, or took one: a queue that isn't empty and not full, or of one place.)
        let count = m.read_u32(QUEUE + 0x10);
        m.write_u32(QUEUE + 8, if was[A0] as u32 == QUEUE { 1 + r.next_u32() % count } else { r.next_u32() % count });
    }
}

fn initialize(r: &mut Rng, was: &[u64; 32], name: &str, m: &mut Mem, ctx: &mut RecompContext) {
    match name {
        "func_80093C30" | "func_80093C80" => {
            ctx.gpr[V0] = if r.next_u32() % 3 == 0 { u64::MAX } else { 0 };
            if name == "func_80093C30" {
                m.write_u32(was[A1] as u32, r.next_u32());
            }
        }
        "func_80093C20" => ctx.gpr[V0] = seldom(r, 2),
        "func_80093890" => {
            let header = m.read_u32(0x8000_031C);
            m.write_u32(was[A1] as u32, header);
        }
        _ => {}
    }
}
