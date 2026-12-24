//! Contract doubles for functions that touch hardware registers (NOTES.md,
//! "The OS boundary and message-queue doubles", plan item 3, and "Hardware
//! doubles"): the test supplies what the registers read, and both runs of a
//! difftest see the same values. Each double that has generated C is
//! checked against it in `tests/hw_doubles.rs` (`oracle::probes`).
//!
//! `osGetCount` (`func_8008C550`) is `mfc0 v0, Count; jr ra`: N64Recomp
//! can't translate `mfc0 Count` (recomp.toml skips the function), so the
//! oracle only has a stub for it, and its whole effect is `v0`.

use std::cell::RefCell;
use std::rc::Rc;

use game::recomp::{addu, div, divu, fpu, lhu, li, lw, reg::*, s32, sb, sd, sh, sll, slt, sltu, srl, subu, sw, RecompContext};
use n64mem::Mem;
use oracle::doubles::{self, Installed};

/// `osGetCount`: `v0` = the next of `counts`, sign-extended (`mfc0` of a
/// 32-bit register). The k-th call of a run gets `counts[k % counts.len()]`
/// (the count restarts with each run, [`doubles::calls_in_run`]), so the C
/// and the Rust run of [`crate::compare`] read the same sequence. Nothing
/// else changes.
pub fn install_count(counts: Vec<u32>) -> Installed {
    assert!(!counts.is_empty(), "install_count needs at least one Count value");
    doubles::install("func_8008C550", move |_m: &mut Mem, ctx: &mut RecompContext| {
        let k = doubles::calls_in_run("func_8008C550") - 1;
        ctx.gpr[V0] = s32(counts[k % counts.len()]);
    })
}

/// `__osSetCompare` (`func_80097980`): `mtc0 a0, Compare; jr ra`, which N64Recomp can't
/// translate either: no register or memory changes. The handle has the words the last run
/// wrote. With `fires` the timer interrupt that write asks for has come and gone before the
/// caller looks again, for the first timer of the list only (`[0x800A7FC0]`, `__osTimerList`): it
/// leaves the list and its message is in its queue, if that has room (as `__osTimerInterrupt`,
/// `func_80093E3C`, does; a timer that starts again is refused).
pub fn install_compare(fires: bool) -> (Installed, Rc<RefCell<Vec<u32>>>) {
    let words = Rc::new(RefCell::new(vec![]));
    let state = Rc::clone(&words);
    let installed = doubles::install("func_80097980", move |m: &mut Mem, ctx: &mut RecompContext| {
        let mut words = state.borrow_mut();
        if doubles::calls_in_run("func_80097980") == 1 {
            words.clear();
        }
        words.push(ctx.gpr[A0] as u32);
        let list = m.read_u32(TIMERS);
        let t = if fires { m.read_u32(list) } else { list };
        if t == list {
            return;
        }
        let [next, last, again, after, _, _, queue, message] = [0, 4, 8, 0xC, 0x10, 0x14, 0x18, 0x1C].map(|off| m.read_u32(t + off));
        assert!(again | after == 0, "the timer {t:#x} starts again: not modelled");
        (m.write_u32(last, next), m.write_u32(next + 4, last), m.write_u32(t, 0), m.write_u32(t + 4, 0));
        put_message(m, queue, message);
    });
    (installed, words)
}

/// `__osTimerList`: the address of the timers' list's head.
const TIMERS: u32 = 0x800A_7FC0;

/// A message on the queue, if there is one and it has room; nothing for the registers.
pub(crate) fn put_message(m: &mut Mem, queue: u32, message: u32) {
    if queue == 0 {
        return;
    }
    let [held, first, of, buffer] = [8, 0xC, 0x10, 0x14].map(|off| m.read_u32(queue + off));
    if held < of {
        m.write_u32(buffer + 4 * ((first + held) % of), message);
        m.write_u32(queue + 8, held + 1);
    }
}

/// `osAiGetLength` (`func_800883E0`): `t6 = 0xA4500000` (sign-extended, as
/// `lui` leaves it) and `v0` = the next of `lengths` sign-extended, the
/// AI_LEN register (`0xA4500004`) the k-th call of a run reads (as
/// [`install_count`]). Nothing else changes. AI_LEN holds 18 bits, so a
/// larger injected value is refused.
pub fn install_ai_length(lengths: Vec<u32>) -> Installed {
    assert!(!lengths.is_empty(), "install_ai_length needs at least one AI_LEN value");
    assert!(lengths.iter().all(|&l| l < 1 << 18), "AI_LEN is an 18-bit register: {lengths:x?}");
    doubles::install("func_800883E0", move |_m: &mut Mem, ctx: &mut RecompContext| {
        let k = doubles::calls_in_run("func_800883E0") - 1;
        ctx.gpr[T6] = li(0xA450_0000);
        ctx.gpr[V0] = s32(lengths[k % lengths.len()]);
    })
}

/// The MI interrupt mask register (`MI_INTR_MASK`, `0xA430000C`) as
/// [`install_int_mask`] models it: six mask bits (SP, SI, AI, VI, PI, DP in
/// bits 0..5) per run.
#[derive(Debug, Default)]
pub struct MiMask {
    /// The mask bits.
    pub bits: u32,
    /// The words the current run wrote to the register, in order.
    pub writes: Vec<u32>,
}

impl MiMask {
    /// A write: for each interrupt `k`, bit `2k` clears its mask bit and bit
    /// `2k + 1` sets it. Both bits of one pair at once, or any bit above 11,
    /// is refused (the hardware's answer isn't modelled).
    pub fn write(&mut self, v: u32) {
        assert!(v < 1 << 12, "MI_INTR_MASK <- {v:#x}: bits above 11 aren't modelled");
        for k in 0..6 {
            match (v >> (2 * k)) & 3 {
                0 => {}
                1 => self.bits &= !(1 << k),
                2 => self.bits |= 1 << k,
                _ => panic!("MI_INTR_MASK <- {v:#x}: clears and sets mask bit {k} at once"),
            }
        }
        self.writes.push(v);
    }
}

/// `osSetIntMask` (`func_80090500`): its generated C, step by step, with the
/// MI mask register read and written through [`MiMask`]. The run's first
/// call starts the register at `initial` (six bits) with no writes; the
/// returned handle shows it after the last run. CP0 Status goes through the
/// same runtime hooks as the C (`oracle::runtime`: read sign-extended,
/// write the low word, a change of FR traps); the two RDRAM words it reads,
/// `__OSGlobalIntMask` (`0x800A7B50`) and `__osRcpImTable` (halfwords at
/// `0x800ADF90`), come from RDRAM. Every register the C writes (`t0`..`t4`,
/// `at`, `v0`) is left as it leaves it.
pub fn install_int_mask(initial: u32) -> (Installed, Rc<RefCell<MiMask>>) {
    assert!(initial < 1 << 6, "MI_INTR_MASK reads six bits: {initial:#x}");
    let mi = Rc::new(RefCell::new(MiMask { bits: initial, writes: Vec::new() }));
    let state = Rc::clone(&mi);
    let installed = doubles::install("func_80090500", move |m: &mut Mem, ctx: &mut RecompContext| {
        let mut mi = state.borrow_mut();
        if doubles::calls_in_run("func_80090500") == 1 {
            *mi = MiMask { bits: initial, writes: Vec::new() };
        }
        // SAFETY: the oracle's runtime hook, on this thread's context.
        let status = unsafe { oracle::runtime::cop0_status_read(ctx) };
        let g = &mut ctx.gpr;
        g[T4] = status;
        g[V0] = g[T4] & 0xFF01;
        g[T0] = li(0x800A_0000);
        g[T0] = addu(g[T0], 0x7B50);
        g[T3] = lw(m, g[T0], 0);
        g[AT] = s32(-1i32 as u32);
        g[T0] = g[T3] ^ g[AT];
        g[T0] &= 0xFF00;
        g[V0] |= g[T0];
        // lw t2, 0xC(0xA4300000): the mask register.
        g[T2] = s32(mi.bits);
        g[T1] = srl(g[T3], 16);
        if g[T2] != 0 {
            g[AT] = s32(-1i32 as u32);
            g[T1] ^= g[AT];
            g[T1] &= 0x3F;
            g[T2] |= g[T1];
        }
        g[T2] = sll(g[T2], 16);
        g[V0] |= g[T2];
        g[AT] = li(0x003F_0000);
        g[T0] = g[A0] & g[AT];
        g[T0] &= g[T3];
        g[T0] = srl(g[T0], 15);
        g[T2] = li(0x800B_0000);
        g[T2] = addu(g[T2], g[T0]);
        g[T2] = lhu(m, g[T2], -0x2070);
        g[AT] = li(0xA430_0000);
        // sw t2, 0xC(at): the mask register.
        mi.write(g[T2] as u32);
        g[T0] = g[A0] & 0xFF01;
        g[T1] = g[T3] & 0xFF00;
        g[T0] &= g[T1];
        g[AT] = li(0xFFFF_0000) | 0xFF;
        g[T4] &= g[AT];
        g[T4] |= g[T0];
        let t4 = g[T4];
        // SAFETY: as above.
        unsafe { oracle::runtime::cop0_status_write(ctx, t4) };
    });
    (installed, mi)
}

/// The device registers [`install_devices`] models: what each reads, and
/// what a run wrote.
#[derive(Debug, Default)]
pub struct Devices {
    values: Vec<(u32, Vec<u32>)>,
    answers: Vec<[u8; 64]>,
    says: Option<(u32, Vec<Vec<u32>>)>,
    si_says: Option<(u32, u32)>,
    /// The pack each run starts with, and as the last run left it.
    first_pack: Option<Pack>,
    pub pack: Option<Pack>,
    /// The same of the cartridge's EEPROM.
    first_eeprom: Option<Eeprom>,
    pub eeprom: Option<Eeprom>,
    /// The registers the current run read, in order.
    pub reads: Vec<u32>,
    /// The registers and words the current run wrote, in order.
    pub writes: Vec<(u32, u32)>,
}

impl Devices {
    /// The k-th read of the register at `a` in a run gives the k-th of its
    /// injected words (round and round), sign-extended as `lw` does.
    fn read(&mut self, a: u32) -> u64 {
        let k = self.reads.iter().filter(|&&r| r == a).count();
        let (_, words) = self.values.iter().find(|(r, _)| *r == a).unwrap_or_else(|| panic!("device register {a:#010x} read, but no value was injected"));
        self.reads.push(a);
        s32(words[k % words.len()])
    }

    fn write(&mut self, a: u32, v: u64) {
        self.writes.push((a, v as u32));
    }

    /// Each transfer from the PIF brings a controller's buttons and stick (two bytes, across, up) on the first channel, and
    /// that there is none on the others: as the answer to `osContStartReadData`, whatever was asked.
    pub fn pad_says(&mut self, [high, low, across, up]: [u8; 4]) {
        let mut answer = [0; 64];
        answer[..8].copy_from_slice(&[0xFF, 1, 4, 1, high, low, across, up]);
        for channel in answer[8..32].chunks_mut(8) {
            channel.copy_from_slice(&[0xFF, 1, 0x84, 1, 0xFF, 0xFF, 0xFF, 0xFF]);
        }
        answer[32] = 0xFE;
        self.answers = vec![answer];
    }

    /// The PIF has this pack: see [`Pack`].
    pub fn has_pack(&mut self, pack: Pack) {
        self.first_pack = Some(pack);
    }

    /// The PIF has this EEPROM (its commands come after four channels without a record).
    pub fn has_eeprom(&mut self, eeprom: Eeprom) {
        self.first_eeprom = Some(eeprom);
    }

    /// Each time a run starts the RSP or asks it to give way ([`SP_STARTS`] or [`SP_YIELDS`]
    /// written to its status), the next of `messages` (round and round) come on the queue at
    /// `queue` at once, those there is room for: what the interrupt and its handler would
    /// bring sooner or later. No register changes, as over an interrupt.
    pub fn rsp_says(&mut self, queue: u32, messages: Vec<Vec<u32>>) {
        assert!(!messages.is_empty(), "rsp_says needs at least one answer");
        self.says = Some((queue, messages));
    }

    /// Each transfer of the PIF's 64 bytes that a run starts puts `message` on the queue at `queue` at once, if
    /// there is room: what the serial interface's interrupt would bring, for a caller that makes that queue itself.
    pub fn si_says(&mut self, queue: u32, message: u32) {
        self.si_says = Some((queue, message));
    }

    fn rsp_answers(&mut self, m: &mut Mem) {
        let Some((queue, messages)) = &self.says else { return };
        let told = |w: &&(u32, u32)| w.0 == SP_STATUS && [SP_STARTS, SP_YIELDS].contains(&w.1);
        if !self.writes.last().iter().any(told) {
            return;
        }
        let k = self.writes.iter().filter(told).count() - 1;
        for &x in &messages[k % messages.len()] {
            put_message(m, *queue, x);
        }
    }
}

/// A controller pack behind the PIF, in place of made-up answers: what a run sends is done
/// and answered. 32 KB a bank, 32 bytes a block; the block 0x400 written chooses the bank, if there
/// is such a one.
#[derive(Clone, Debug, Default)]
pub struct Pack {
    pub banks: Vec<Vec<u8>>,
    pub bank: usize,
    /// The k-th answer of a run goes wrong.
    pub fault: Option<(usize, Fault)>,
    /// How many answers there were.
    pub answers: usize,
    sent: Vec<u8>,
}

/// How an answer of a [`Pack`] goes wrong: a bad checksum, nobody there, or a bad checksum
/// and the status after it that it was changed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Fault {
    Garbled,
    Gone,
    Changed,
}

impl Pack {
    pub fn new(banks: Vec<Vec<u8>>) -> Self {
        assert!(!banks.is_empty() && banks.iter().all(|b| b.len() == 0x8000), "a bank has 32 KB");
        Pack { banks, ..Pack::default() }
    }

    /// The block `k` of the first bank.
    pub fn block(&self, k: usize) -> &[u8] {
        &self.banks[0][0x20 * k..0x20 * k + 0x20]
    }

    /// The PIF's checksum of 32 bytes: a CRC with 0x85.
    fn sum(bytes: &[u8]) -> u8 {
        bytes.iter().chain(&[0]).fold(0u32, |crc, &b| {
            (0..8).rev().fold(crc, |crc, bit| {
                let crc = crc << 1 | u32::from(b >> bit & 1);
                if crc & 0x100 != 0 { crc ^ 0x185 } else { crc }
            })
        }) as u8
    }

    /// The answer to the 64 bytes sent last: those, with the pack's in them.
    fn answer(&mut self) -> Vec<u8> {
        let mut b = self.sent.clone();
        let ch = b.iter().position(|&x| x != 0).expect("a record was sent");
        let (command, block) = (b[ch + 3], (usize::from(b[ch + 4]) << 8 | usize::from(b[ch + 5])) >> 5);
        let data = ch + 6..ch + 0x26;
        b[ch + 2] &= 0x3F;
        let n = self.answers;
        self.answers += 1;
        let fault = self.fault.filter(|f| f.0 == n || f.0 + 1 == n && f.1 == Fault::Changed);
        match command {
            2 => {
                let bank = &self.banks[self.bank];
                let from = 0x20 * block;
                b[data.clone()].copy_from_slice(&bank.get(from..from + 0x20).map_or([0; 0x20].to_vec(), <[u8]>::to_vec));
                b[ch + 0x26] = Self::sum(&b[data]);
            }
            3 => {
                let sent = b[data].to_vec();
                if fault.is_none() {
                    if block == 0x400 {
                        if usize::from(sent[0]) < self.banks.len() {
                            self.bank = usize::from(sent[0]);
                        }
                    } else if block < 0x400 {
                        self.banks[self.bank][0x20 * block..][..0x20].copy_from_slice(&sent);
                    }
                }
                b[ch + 0x26] = Self::sum(&sent);
            }
            // Its status: there, and changed or not.
            _ => {
                b[ch + 5] = if fault.is_some() { 3 } else { 1 };
                return b;
            }
        }
        match fault {
            Some((_, Fault::Gone)) => b[ch + 2] |= 0x80,
            Some(_) => b[ch + 0x26] ^= 0x55,
            None => {}
        }
        b
    }
}

/// The cartridge's EEPROM behind the PIF: what a run sends is done and answered. 8 bytes a
/// block, 64 blocks (4 Kbit) or 256 (16 Kbit).
#[derive(Clone, Debug, Default)]
pub struct Eeprom {
    pub bytes: Vec<u8>,
    /// How many times its status says "still writing" after a block was written, and how many
    /// times it still will.
    pub busy: usize,
    pub still: usize,
    /// The k-th answer of a run has these error bits (`0x80`: nobody there, `0x40`: a frame error) and nothing else.
    pub fault: Option<(usize, u8)>,
    /// How many answers there were, and the blocks written, in order.
    pub answers: usize,
    pub written: Vec<u8>,
    sent: Vec<u8>,
}

impl Eeprom {
    pub fn new(bytes: Vec<u8>) -> Self {
        assert!([0x200, 0x800].contains(&bytes.len()), "4 or 16 Kbit");
        Eeprom { bytes, ..Eeprom::default() }
    }

    /// Whether what was sent last is for it.
    fn asked(&self) -> bool {
        self.sent.iter().position(|&x| x != 0) == Some(4)
    }

    /// The answer to the 64 bytes sent last: those, with its own in them.
    fn answer(&mut self) -> Vec<u8> {
        let mut b = self.sent.clone();
        // (A status record starts with a byte 0xFF that does nothing.)
        let at = if b[4] == 0xFF { 5 } else { 4 };
        let (command, block) = (b[at + 2], usize::from(b[7]));
        let n = self.answers;
        self.answers += 1;
        if let Some((_, error)) = self.fault.filter(|f| f.0 == n) {
            b[at + 1] |= error;
            return b;
        }
        let here = 8 * block % self.bytes.len();
        match command {
            0 => {
                let writing = self.still > 0;
                self.still -= usize::from(writing);
                b[8..11].copy_from_slice(&[0, if self.bytes.len() == 0x200 { 0x80 } else { 0xC0 }, if writing { 0x80 } else { 0 }]);
            }
            4 => b[8..16].copy_from_slice(&self.bytes[here..here + 8]),
            5 => {
                self.bytes[here..here + 8].copy_from_slice(&b[8..16]);
                self.written.push(block as u8);
                self.still = self.busy;
                b[16] = 0;
            }
            _ => panic!("the EEPROM doesn't know the command {command:#x}: {b:x?}"),
        }
        b
    }
}

/// `SP_MEM_ADDR`; `SP_DRAM_ADDR`, `SP_RD_LEN`, `SP_WR_LEN`, `SP_STATUS` follow.
pub const SP_MEM_ADDR: u32 = 0xA404_0000;
pub const SP_STATUS: u32 = 0xA404_0010;
/// What `osSpTaskStartGo` and `osSpTaskYield` write to [`SP_STATUS`].
pub const SP_STARTS: u32 = 0x125;
pub const SP_YIELDS: u32 = 0x400;
pub const SP_PC: u32 = 0xA408_0000;
/// `AI_DRAM_ADDR`; `AI_LEN` follows.
pub const AI_DRAM_ADDR: u32 = 0xA450_0000;
pub const AI_STATUS: u32 = 0xA450_000C;
/// `SI_DRAM_ADDR`; `SI_PIF_ADDR_RD64B` is at `+4`, `SI_PIF_ADDR_WR64B` at `+0x10`.
pub const SI_DRAM_ADDR: u32 = 0xA480_0000;
pub const SI_STATUS: u32 = 0xA480_0018;
/// `VI_STATUS` (the control word); the thirteen others follow, `VI_CURRENT` (the line) at `+0x10`.
pub const VI_CONTROL: u32 = 0xA440_0000;
/// `PI_STATUS`; `PI_BSD_DOM1_LAT` and the seven after it from `+4` on.
pub const PI_STATUS: u32 = 0xA460_0010;

fn c(name: &str) -> game::recomp::RecompFn {
    oracle::recomp::by_name(name).unwrap_or_else(|| panic!("{name} is not compiled into the oracle"))
}

type DeviceBody = fn(&RefCell<Devices>, &mut Mem, &mut RecompContext);

/// As [`install_devices`], and each transfer of the PIF's 64 bytes to RDRAM that a run starts
/// (`func_800907D0(0, address)`) brings the next of `answers` (round and round), at once: the
/// caller can only look once the message says the transfer is over.
pub fn install_devices_answering(values: &[(u32, Vec<u32>)], answers: &[[u8; 64]]) -> (Vec<Installed>, Rc<RefCell<Devices>>) {
    let (installed, devices) = install_devices(values);
    devices.borrow_mut().answers = answers.to_vec();
    (installed, devices)
}

/// The functions [`install_devices`] replaces.
const DEVICE_DOUBLES: [(&str, DeviceBody); 20] = [
    ("func_80087CC0", inval_dcache),
    ("func_80088150", ai_set_frequency),
    ("func_800882B0", ai_set_next_buffer),
    ("func_80088AD0", writeback_dcache_all),
    ("func_8008ADA0", ai_get_status),
    ("func_8008BF3C", pi_domains),
    ("func_8008D12C", enqueue_and_yield),
    ("func_8008D284", dispatch),
    ("func_8008D420", ai_device_busy),
    ("func_8008D450", probe_tlb),
    ("func_800907D0", si_raw_start_dma),
    ("func_80092560", vi_init),
    ("func_80093890", pi_raw_read_io),
    ("func_800938F0", sp_get_status),
    ("func_80093900", writeback_dcache),
    ("func_80093980", sp_set_status),
    ("func_80093990", sp_set_pc),
    ("func_800939D0", sp_raw_start_dma),
    ("func_80093A60", sp_device_busy),
    ("func_800941E0", vi_swap_context),
];

/// Installs doubles for libultra's functions on the SP's, AI's, SI's, PI's and VI's
/// registers and on the data cache ([`DEVICE_DOUBLES`]), each its code step
/// by step, every register it leaves included. `values` gives for each
/// register read (by its address) the words its reads get, one after the
/// other in each run; a read of a register without any is refused. Nothing
/// happens in the devices: a write is only recorded (the handle has the last
/// run's), and no transfer is made, so what a DMA would bring must be in
/// RDRAM, and its message in the queue, beforehand.
///
/// The cache functions and `__osProbeTLB` have no generated C. RDRAM is
/// all there is here, so the former only leave their registers;
/// the latter (an address outside KSEG0 and KSEG1) is refused.
pub fn install_devices(values: &[(u32, Vec<u32>)]) -> (Vec<Installed>, Rc<RefCell<Devices>>) {
    assert!(values.iter().all(|(_, w)| !w.is_empty()), "install_devices needs at least one word for each register");
    let devices = Rc::new(RefCell::new(Devices { values: values.to_vec(), ..Devices::default() }));
    let installed = DEVICE_DOUBLES
        .iter()
        .map(|&(name, body)| {
            let state = Rc::clone(&devices);
            doubles::install(name, move |m: &mut Mem, ctx: &mut RecompContext| {
                if DEVICE_DOUBLES.iter().map(|(n, _)| doubles::calls_in_run(n)).sum::<usize>() == 1 {
                    let mut d = state.borrow_mut();
                    d.reads.clear();
                    d.writes.clear();
                    d.pack = d.first_pack.clone();
                    d.eeprom = d.first_eeprom.clone();
                }
                body(&state, m, ctx);
            })
        })
        .collect();
    (installed, devices)
}

/// `func_800938F0()`: `v0 = SP_STATUS`.
fn sp_get_status(d: &RefCell<Devices>, _m: &mut Mem, ctx: &mut RecompContext) {
    ctx.gpr[T6] = li(SP_MEM_ADDR);
    ctx.gpr[V0] = d.borrow_mut().read(SP_STATUS);
}

/// `func_80093980(v)`: `SP_STATUS = v`.
fn sp_set_status(d: &RefCell<Devices>, m: &mut Mem, ctx: &mut RecompContext) {
    ctx.gpr[T6] = li(SP_MEM_ADDR);
    let mut d = d.borrow_mut();
    d.write(SP_STATUS, ctx.gpr[A0]);
    d.rsp_answers(m);
}

/// `func_80093990(pc)`: if the SP is halted (bit 0 of `SP_STATUS`) `SP_PC =
/// pc` and `v0 = 0`, else `v0 = -1`.
fn sp_set_pc(d: &RefCell<Devices>, _m: &mut Mem, ctx: &mut RecompContext) {
    let g = &mut ctx.gpr;
    let mut d = d.borrow_mut();
    g[T6] = li(SP_MEM_ADDR);
    g[A1] = d.read(SP_STATUS);
    g[SP] = addu(g[SP], (-8i64) as u64);
    g[T7] = g[A1] & 1;
    if g[T7] == 0 {
        g[V0] = u64::MAX;
    } else {
        g[T8] = li(SP_PC);
        d.write(SP_PC, g[A0]);
        g[V0] = 0;
    }
    g[SP] = addu(g[SP], 8);
}

/// `func_80093A60()`: 1 if `SP_STATUS` has one of the bits `0x1C` (a DMA or
/// I/O under way), else 0.
fn sp_device_busy(d: &RefCell<Devices>, _m: &mut Mem, ctx: &mut RecompContext) {
    let g = &mut ctx.gpr;
    g[T6] = li(SP_MEM_ADDR);
    g[A0] = d.borrow_mut().read(SP_STATUS);
    g[SP] = addu(g[SP], (-8i64) as u64);
    g[T7] = g[A0] & 0x1C;
    g[V0] = u64::from(g[T7] != 0);
    g[SP] = addu(g[SP], 8);
}

/// `func_800939D0(direction, sp_address, address, bytes)`: -1 if the SP is
/// busy, else the two addresses and `bytes - 1` go to its registers
/// (`SP_WR_LEN` for direction 0, else `SP_RD_LEN`), and 0.
fn sp_raw_start_dma(d: &RefCell<Devices>, m: &mut Mem, ctx: &mut RecompContext) {
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x18i64) as u64);
    sw(m, g[SP], 0x14, g[RA]);
    sw(m, g[SP], 0x18, g[A0]);
    sw(m, g[SP], 0x1C, g[A1]);
    sw(m, g[SP], 0x20, g[A2]);
    sw(m, g[SP], 0x24, g[A3]);
    sp_device_busy(d, m, ctx);
    let g = &mut ctx.gpr;
    if g[V0] != 0 {
        g[V0] = u64::MAX;
    } else {
        g[T6] = lw(m, g[SP], 0x1C);
        g[T7] = li(SP_MEM_ADDR);
        d.borrow_mut().write(SP_MEM_ADDR, g[T6]);
        g[A0] = lw(m, g[SP], 0x20);
        game::recomp::call(c("func_80088360"), m, ctx);
        let g = &mut ctx.gpr;
        g[T8] = li(SP_MEM_ADDR);
        d.borrow_mut().write(SP_MEM_ADDR + 4, g[V0]);
        g[T9] = lw(m, g[SP], 0x18);
        let (bytes, less, at, off) = if g[T9] == 0 { (T0, T1, T2, 0xC) } else { (T3, T4, T5, 8) };
        g[bytes] = lw(m, g[SP], 0x24);
        g[at] = li(SP_MEM_ADDR);
        g[less] = addu(g[bytes], u64::MAX);
        d.borrow_mut().write(SP_MEM_ADDR + off, g[less]);
        g[V0] = 0;
    }
    let g = &mut ctx.gpr;
    g[RA] = lw(m, g[SP], 0x14);
    g[SP] = addu(g[SP], 0x18);
}

/// `func_8008ADA0()`: `v0 = AI_STATUS`.
fn ai_get_status(d: &RefCell<Devices>, _m: &mut Mem, ctx: &mut RecompContext) {
    ctx.gpr[T6] = li(AI_DRAM_ADDR);
    ctx.gpr[V0] = d.borrow_mut().read(AI_STATUS);
}

/// `func_8008D420()`: 1 if `AI_STATUS` has its top bit (full), else 0.
fn ai_device_busy(d: &RefCell<Devices>, _m: &mut Mem, ctx: &mut RecompContext) {
    let g = &mut ctx.gpr;
    g[T6] = li(AI_DRAM_ADDR);
    g[A0] = d.borrow_mut().read(AI_STATUS);
    g[AT] = li(0x8000_0000);
    g[SP] = addu(g[SP], (-8i64) as u64);
    g[T7] = g[A0] & g[AT];
    g[V0] = u64::from(g[T7] != 0);
    g[SP] = addu(g[SP], 8);
}

/// `func_800882B0(buffer, bytes)`: -1 if the AI is full, else the buffer
/// (`0x2000` earlier if the last one ended on a multiple of that, the byte
/// `0x800A69A0`) and its size go to the AI, and 0.
fn ai_set_next_buffer(d: &RefCell<Devices>, m: &mut Mem, ctx: &mut RecompContext) {
    let ended = li(0x800A_69A0);
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x20i64) as u64);
    g[T7] = game::recomp::lbu(m, ended, 0);
    sw(m, g[SP], 0x20, g[A0]);
    g[T6] = lw(m, g[SP], 0x20);
    sw(m, g[SP], 0x14, g[RA]);
    sw(m, g[SP], 0x24, g[A1]);
    sw(m, g[SP], 0x1C, g[T6]);
    if g[T7] != 0 {
        g[T8] = addu(g[T6], (-0x2000i64) as u64);
        sw(m, g[SP], 0x1C, g[T8]);
    }
    g[T9] = lw(m, g[SP], 0x20);
    g[T0] = lw(m, g[SP], 0x24);
    g[T1] = addu(g[T9], g[T0]);
    g[T2] = g[T1] & 0x1FFF;
    if g[T2] == 0 {
        g[T3] = 1;
        game::recomp::sb(m, ended, 0, 1);
    } else {
        game::recomp::sb(m, ended, 0, 0);
    }
    ai_device_busy(d, m, ctx);
    let g = &mut ctx.gpr;
    if g[V0] != 0 {
        g[V0] = u64::MAX;
    } else {
        g[A0] = lw(m, g[SP], 0x1C);
        game::recomp::call(c("func_80088360"), m, ctx);
        let g = &mut ctx.gpr;
        let mut d = d.borrow_mut();
        g[T4] = li(AI_DRAM_ADDR);
        d.write(AI_DRAM_ADDR, g[V0]);
        g[T5] = lw(m, g[SP], 0x24);
        g[T7] = li(AI_DRAM_ADDR);
        g[V0] = 0;
        d.write(AI_DRAM_ADDR + 4, g[T5]);
    }
    let g = &mut ctx.gpr;
    g[RA] = lw(m, g[SP], 0x14);
    g[SP] = addu(g[SP], 0x20);
}

/// `func_800907D0(direction, address)`: -1 if the SI is busy (the lowest two
/// bits of `SI_STATUS`), else a transfer of the PIF's 64 bytes from (0) or to
/// `address` is started, and 0. The transfer isn't made, but for the bytes of
/// [`install_devices_answering`].
fn si_raw_start_dma(d: &RefCell<Devices>, m: &mut Mem, ctx: &mut RecompContext) {
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x18i64) as u64);
    sw(m, g[SP], 0x14, g[RA]);
    sw(m, g[SP], 0x1C, g[A1]);
    g[T6] = li(SI_DRAM_ADDR);
    g[T7] = d.borrow_mut().read(SI_STATUS);
    g[A2] = g[A0];
    g[AT] = 1;
    g[T8] = g[T7] & 3;
    if g[T8] != 0 {
        g[V0] = u64::MAX;
    } else {
        g[A0] = lw(m, g[SP], 0x1C);
        if g[A2] == g[AT] {
            g[A1] = 0x40;
            sw(m, g[SP], 0x18, g[A2]);
            writeback_dcache(d, m, ctx);
            ctx.gpr[A2] = lw(m, ctx.gpr[SP], 0x18);
        }
        let g = &mut ctx.gpr;
        g[A0] = lw(m, g[SP], 0x1C);
        sw(m, g[SP], 0x18, g[A2]);
        game::recomp::call(c("func_80088360"), m, ctx);
        let g = &mut ctx.gpr;
        g[A2] = lw(m, g[SP], 0x18);
        g[T9] = li(SI_DRAM_ADDR);
        d.borrow_mut().write(SI_DRAM_ADDR, g[V0]);
        let pif = 0x1FC0_07C0;
        g[T2] = li(0x1FC0_0000);
        if g[A2] == 0 {
            (g[T0], g[T1]) = (pif, li(SI_DRAM_ADDR));
            let mut d = d.borrow_mut();
            d.write(SI_DRAM_ADDR + 4, pif);
            if !d.answers.is_empty() {
                let k = d.writes.iter().filter(|w| w.0 == SI_DRAM_ADDR + 4).count() - 1;
                let to = lw(m, g[SP], 0x1C) as u32;
                for (i, &b) in (0..).zip(&d.answers[k % d.answers.len()]) {
                    m.write_u8(to + i, b);
                }
            } else if let Some(eeprom) = d.eeprom.as_mut().filter(|e| e.asked()) {
                let to = lw(m, g[SP], 0x1C) as u32;
                for (i, b) in (0..).zip(eeprom.answer()) {
                    m.write_u8(to + i, b);
                }
            } else if let Some(pack) = &mut d.pack {
                let to = lw(m, g[SP], 0x1C) as u32;
                for (i, b) in (0..).zip(pack.answer()) {
                    m.write_u8(to + i, b);
                }
            }
        } else {
            (g[T2], g[T3]) = (pif, li(SI_DRAM_ADDR));
            let mut d = d.borrow_mut();
            d.write(SI_DRAM_ADDR + 0x10, pif);
            let from = lw(m, g[SP], 0x1C) as u32;
            let sent = || (0..64).map(|i| m.read_u8(from + i)).collect::<Vec<u8>>();
            if let Some(pack) = &mut d.pack {
                pack.sent = sent();
            }
            if let Some(eeprom) = &mut d.eeprom {
                eeprom.sent = sent();
            }
        }
        if let Some((queue, message)) = d.borrow().si_says {
            put_message(m, queue, message);
        }
        g[A0] = lw(m, g[SP], 0x1C);
        if g[A2] == 0 {
            g[A1] = 0x40;
            inval_dcache(d, m, ctx);
        }
        ctx.gpr[V0] = 0;
    }
    let g = &mut ctx.gpr;
    g[RA] = lw(m, g[SP], 0x14);
    g[SP] = addu(g[SP], 0x18);
}

/// `func_8008D450(address)`: what the TLB maps an address to. Refused.
fn probe_tlb(_d: &RefCell<Devices>, _m: &mut Mem, ctx: &mut RecompContext) {
    panic!("__osProbeTLB({:#x}): the TLB isn't modelled", ctx.gpr[A0]);
}

/// A word of RDRAM, or of a device's register or the cartridge (from KSEG1's `0xA4000000` on).
fn any_lw(d: &RefCell<Devices>, m: &mut Mem, base: u64, off: i64) -> u64 {
    let a = addu(base, off as u64) as u32;
    if a >= 0xA400_0000 { d.borrow_mut().read(a) } else { lw(m, base, off as _) }
}

fn any_sw(d: &RefCell<Devices>, m: &mut Mem, base: u64, off: i64, v: u64) {
    let a = addu(base, off as u64) as u32;
    if a >= 0xA400_0000 { d.borrow_mut().write(a, v) } else { sw(m, base, off as _, v) }
}

/// `func_8008D12C(queue)` (libultra's `__osEnqueueAndYield`, by shape): the running thread's saved
/// registers, the interrupts it has (`MI_INTR_MASK` read) and Status go to its record, it goes on
/// `queue` (unless 0) and the next one runs (`func_8008D284`). Here no other thread is there to
/// run: it goes on at once ([`dispatch`]).
fn enqueue_and_yield(d: &RefCell<Devices>, m: &mut Mem, ctx: &mut RecompContext) {
    let g = &mut ctx.gpr;
    let fcr31 = fpu::NEAREST;
    g[A1] = li(0x800A_0000);
    g[A1] = any_lw(d, m, g[A1], 0x7BC0);
    ctx.gpr[T0] = unsafe { oracle::runtime::cop0_status_read(ctx) };
    let g = &mut ctx.gpr;
    g[K1] = any_lw(d, m, g[A1], 0x18);
    g[T0] = g[T0] | 2;
    any_sw(d, m, g[A1], 0x118, g[T0]);
    sd(m, g[A1], 0x98, g[S0]);
    sd(m, g[A1], 0xA0, g[S1]);
    sd(m, g[A1], 0xA8, g[S2]);
    sd(m, g[A1], 0xB0, g[S3]);
    sd(m, g[A1], 0xB8, g[S4]);
    sd(m, g[A1], 0xC0, g[S5]);
    sd(m, g[A1], 0xC8, g[S6]);
    sd(m, g[A1], 0xD0, g[S7]);
    sd(m, g[A1], 0xE8, g[GP]);
    sd(m, g[A1], 0xF0, g[SP]);
    sd(m, g[A1], 0xF8, g[FP]);
    sd(m, g[A1], 0x100, g[RA]);
    any_sw(d, m, g[A1], 0x11C, g[RA]);
    if g[K1] != 0 {
        g[K1] = u64::from(fcr31);
        sd(m, g[A1], 0x180, ctx.fpr[20].u64);
        sd(m, g[A1], 0x188, ctx.fpr[22].u64);
        sd(m, g[A1], 0x190, ctx.fpr[24].u64);
        sd(m, g[A1], 0x198, ctx.fpr[26].u64);
        sd(m, g[A1], 0x1A0, ctx.fpr[28].u64);
        sd(m, g[A1], 0x1A8, ctx.fpr[30].u64);
        any_sw(d, m, g[A1], 0x12C, g[K1]);
    }
    g[K1] = any_lw(d, m, g[A1], 0x118);
    g[T1] = g[K1] & 0xFF00;
    if g[T1] != 0 {
        g[T0] = li(0x800A_7B50);
        g[T0] = any_lw(d, m, g[T0], 0);
        g[AT] = u64::MAX;
        g[T0] = g[T0] ^ g[AT];
        g[AT] = li(0xFFFF_0000);
        g[T0] = g[T0] & 0xFF00;
        g[AT] = g[AT] | 0xFF;
        g[T1] = g[T1] | g[T0];
        g[K1] = g[K1] & g[AT];
        g[K1] = g[K1] | g[T1];
        any_sw(d, m, g[A1], 0x118, g[K1]);
    }
    g[K1] = li(0xA430_0000);
    g[K1] = any_lw(d, m, g[K1], 0xC);
    if g[K1] != 0 {
        g[K0] = li(0x800A_7B50);
        g[K0] = any_lw(d, m, g[K0], 0);
        g[T0] = any_lw(d, m, g[A1], 0x128);
        g[AT] = u64::MAX;
        g[K0] = srl(g[K0], 16);
        g[K0] = g[K0] ^ g[AT];
        g[K0] = g[K0] & 0x3F;
        g[K0] = g[K0] & g[T0];
        g[K1] = g[K1] | g[K0];
    }
    any_sw(d, m, g[A1], 0x128, g[K1]);
    if g[A0] != 0 {
        game::recomp::call(c("func_8008D22C"), m, ctx);
    }
    dispatch(d, m, ctx);
}

/// `func_8008D284()` (libultra's `__osDispatchThread`): takes the run queue's first thread and goes
/// on where that one was. It has no generated C (a runtime's job); to the thread that asked, all that
/// shows is that it goes on later. The double changes nothing.
fn dispatch(_d: &RefCell<Devices>, _m: &mut Mem, _ctx: &mut RecompContext) {}

/// `func_80092560()` (libultra's `__osViInit`, by shape): the two records of the VI's settings
/// (`0x800A7EF0`) cleared, the next one's mode that of the picture's standard (`[0x80000300]`), the VI
/// waited for (`VI_CURRENT` below 11), stopped, and the settings given ([`vi_swap_context`]).
fn vi_init(d: &RefCell<Devices>, m: &mut Mem, ctx: &mut RecompContext) {
    let g = &mut ctx.gpr;
    g[SP] = addu(g[SP], (-0x18i64) as u64);
    sw(m, g[SP], 0x14, g[RA]);
    g[A0] = li(0x800A_7EF0);
    g[A1] = 0x60;
    game::recomp::call(c("func_80092850"), m, ctx);
    let g = &mut ctx.gpr;
    g[T6] = li(0x800A_7EF0);
    g[AT] = li(0x800A_0000);
    any_sw(d, m, g[AT], 0x7F50, g[T6]);
    g[AT] = li(0x800A_0000);
    g[T7] = addu(g[T6], 0x30);
    any_sw(d, m, g[AT], 0x7F54, g[T7]);
    g[T8] = 1;
    sh(m, g[T6], 0x32, g[T8]);
    g[T0] = li(0x800A_0000);
    g[T0] = any_lw(d, m, g[T0], 0x7F50);
    g[T9] = 1;
    g[T2] = li(0x800A_0000);
    sh(m, g[T0], 2, g[T9]);
    g[T2] = any_lw(d, m, g[T2], 0x7F54);
    g[T1] = li(0x8000_0000);
    g[T4] = li(0x800A_0000);
    any_sw(d, m, g[T2], 4, g[T1]);
    g[T4] = any_lw(d, m, g[T4], 0x7F50);
    g[T3] = li(0x8000_0000);
    g[T5] = li(0x8000_0000);
    any_sw(d, m, g[T4], 4, g[T3]);
    g[T5] = any_lw(d, m, g[T5], 0x300);
    if g[T5] != 0 {
        g[T6] = li(0x8000_0000);
        g[T6] = any_lw(d, m, g[T6], 0x300);
        g[AT] = 2;
        if g[T6] != g[AT] {
            g[T2] = li(0x800A_0000);
            g[T2] = any_lw(d, m, g[T2], 0x7F54);
            g[T1] = li(0x800A_8070);
            any_sw(d, m, g[T2], 8, g[T1]);
        } else {
            g[T0] = li(0x800A_0000);
            g[T0] = any_lw(d, m, g[T0], 0x7F54);
            g[T9] = li(0x800A_8020);
            any_sw(d, m, g[T0], 8, g[T9]);
        }
    } else {
        g[T8] = li(0x800A_0000);
        g[T8] = any_lw(d, m, g[T8], 0x7F54);
        g[T7] = li(0x800A_7FD0);
        any_sw(d, m, g[T8], 8, g[T7]);
    }
    g[T4] = li(0x800A_0000);
    g[T4] = any_lw(d, m, g[T4], 0x7F54);
    g[T3] = 0x20;
    g[T5] = li(0x800A_0000);
    sh(m, g[T4], 0, g[T3]);
    g[T5] = any_lw(d, m, g[T5], 0x7F54);
    g[T6] = li(0xA440_0000);
    g[T7] = any_lw(d, m, g[T5], 8);
    g[T8] = any_lw(d, m, g[T7], 4);
    any_sw(d, m, g[T5], 0xC, g[T8]);
    g[T9] = any_lw(d, m, g[T6], 0x10);
    g[AT] = sltu(g[T9], 0xB);
    if g[AT] == 0 {
        loop {
            g[T0] = li(0xA440_0000);
            g[T1] = any_lw(d, m, g[T0], 0x10);
            g[AT] = sltu(g[T1], 0xB);
            if g[AT] != 0 {
                break;
            }
        }
    }
    g[T2] = li(0xA440_0000);
    any_sw(d, m, g[T2], 0, 0);
    vi_swap_context(d, m, ctx);
    let g = &mut ctx.gpr;
    g[RA] = lw(m, g[SP], 0x14);
    g[SP] = addu(g[SP], 0x18);
}

/// `func_80088150(rate)` (by shape: `osAiSetFrequency`): how many ticks of the picture's clock
/// (`[0x800A7B48]`) a sample takes, rounded, goes to the AI (`AI_DACRATE` that less 1, `AI_BITRATE`
/// a 66th of it, at most 16, less 1, `AI_CONTROL` 1), and what rate that is; -1 if fewer than 132.
fn ai_set_frequency(d: &RefCell<Devices>, m: &mut Mem, ctx: &mut RecompContext) {
    let g = &mut ctx.gpr;
    let mut fcr31 = fpu::NEAREST;
    g[T6] = li(0x800A_0000);
    g[T6] = any_lw(d, m, g[T6], 0x7B48);
    ctx.fpr[8].set_u32l(g[A0] as u32);
    g[SP] = addu(g[SP], (-0x10i64) as u64);
    ctx.fpr[4].set_u32l(g[T6] as u32);
    ctx.fpr[10].set_fl(fpu::cvt_s_w(ctx.fpr[8].u32l(), fcr31));
    ctx.fpr[6].set_fl(fpu::cvt_s_w(ctx.fpr[4].u32l(), fcr31));
    if (g[A0] as i64) < 0 {
        g[AT] = li(0x4F80_0000);
        ctx.fpr[16].set_u32l(g[AT] as u32);
        ctx.fpr[10].set_fl(ctx.fpr[10].fl() + ctx.fpr[16].fl());
    }
    'b_80088214: {
        ctx.fpr[18].set_fl(ctx.fpr[6].fl() / ctx.fpr[10].fl());
        g[AT] = li(0x3F00_0000);
        ctx.fpr[4].set_u32l(g[AT] as u32);
        g[A1] = 1;
        ctx.fpr[12].set_fl(ctx.fpr[18].fl() + ctx.fpr[4].fl());
        g[T7] = u64::from(fcr31);
        fcr31 = (g[A1] as u32) & 3;
        ctx.fpr[8].set_u32l(fpu::cvt_w_s(ctx.fpr[12].fl(), fcr31));
        g[A1] = u64::from(fcr31);
        g[AT] = g[A1] & 4;
        g[A1] = g[A1] & 0x78;
        g[AT] = li(0x4F00_0000);
        if g[A1] == 0 {
            g[A1] = s32(ctx.fpr[8].u32l());
            if (g[A1] as i64) >= 0 {
                break 'b_80088214;
            }
        } else {
            ctx.fpr[8].set_u32l(g[AT] as u32);
            g[A1] = 1;
            ctx.fpr[8].set_fl(ctx.fpr[12].fl() - ctx.fpr[8].fl());
            fcr31 = (g[A1] as u32) & 3;
            ctx.fpr[8].set_u32l(fpu::cvt_w_s(ctx.fpr[8].fl(), fcr31));
            g[A1] = u64::from(fcr31);
            g[AT] = g[A1] & 4;
            g[A1] = g[A1] & 0x78;
            if g[A1] == 0 {
                g[A1] = s32(ctx.fpr[8].u32l());
                g[AT] = li(0x8000_0000);
                g[A1] = g[A1] | g[AT];
                break 'b_80088214;
            }
        }
        g[A1] = u64::MAX;
    }
    g[AT] = sltu(g[A1], 0x84);
    if g[AT] == 0 {
        g[AT] = 0x42;
        g[A2] = divu(g[A1], g[AT]).0;
        g[T8] = g[A2] & 0xFF;
        g[A2] = g[T8];
        g[AT] = slt(g[A2], 0x11);
        if g[AT] == 0 {
            g[A2] = 0x10;
        }
        g[T9] = addu(g[A1], u64::MAX);
        g[T0] = li(0xA450_0000);
        any_sw(d, m, g[T0], 0x10, g[T9]);
        g[T1] = addu(g[A2], u64::MAX);
        g[T2] = li(0xA450_0000);
        any_sw(d, m, g[T2], 0x14, g[T1]);
        g[T3] = 1;
        g[T4] = li(0xA450_0000);
        any_sw(d, m, g[T4], 8, g[T3]);
        g[T5] = li(0x800A_0000);
        g[T5] = any_lw(d, m, g[T5], 0x7B48);
        g[V0] = div(g[T5], g[A1]).0;
        if g[A1] == 0 {
            panic!("break at {:#x}", 0x8008_828Cu32);
        }
        g[AT] = u64::MAX;
        let c0 = g[A1] == g[AT];
        g[AT] = li(0x8000_0000);
        if c0 && g[T5] == g[AT] {
            panic!("break at {:#x}", 0x8008_82A4u32);
        }
    } else {
        g[V0] = u64::MAX;
    }
    g[SP] = addu(g[SP], 0x10);
}

/// `func_8008BF3C()` (by shape: the PI manager's start): how the PI's two domains are set (latency, page,
/// release, pulse width: `PI_BSD_DOM1_LAT` and the seven after it) goes to the two records at 0x8014B0F0
/// and 0x8014B168, whose bytes `+9` are 0 and 1.
fn pi_domains(d: &RefCell<Devices>, m: &mut Mem, ctx: &mut RecompContext) {
    let g = &mut ctx.gpr;
    g[T6] = li(0xA460_0000);
    g[T7] = any_lw(d, m, g[T6], 0x14);
    g[V0] = li(0x8014_B0F0);
    g[T8] = li(0xA460_0000);
    sb(m, g[V0], 5, g[T7]);
    g[T9] = any_lw(d, m, g[T8], 0x18);
    g[T0] = li(0xA460_0000);
    g[T2] = li(0xA460_0000);
    sb(m, g[V0], 8, g[T9]);
    g[T1] = any_lw(d, m, g[T0], 0x1C);
    g[T4] = li(0xA460_0000);
    g[V1] = li(0x8015_0000);
    sb(m, g[V0], 6, g[T1]);
    g[T3] = any_lw(d, m, g[T2], 0x20);
    sb(m, g[V0], 9, 0);
    g[V1] = addu(g[V1], (-0x4E98i64) as u64);
    sb(m, g[V0], 7, g[T3]);
    g[T5] = any_lw(d, m, g[T4], 0x24);
    g[T2] = 1;
    sb(m, g[V1], 5, g[T5]);
    g[T7] = any_lw(d, m, g[T6], 0x28);
    sb(m, g[V1], 8, g[T7]);
    g[T9] = any_lw(d, m, g[T8], 0x2C);
    sb(m, g[V1], 6, g[T9]);
    g[T1] = any_lw(d, m, g[T0], 0x30);
    sb(m, g[V1], 9, g[T2]);
    sb(m, g[V1], 7, g[T1]);
}

/// `func_80093890(address, out)` (by shape: `osPiRawReadIo`): once the PI is free (the lowest two bits of
/// `PI_STATUS`) the cartridge's word at `address` goes to `[out]`; 0.
fn pi_raw_read_io(d: &RefCell<Devices>, m: &mut Mem, ctx: &mut RecompContext) {
    let g = &mut ctx.gpr;
    g[T6] = li(0xA460_0000);
    g[A2] = any_lw(d, m, g[T6], 0x10);
    g[SP] = addu(g[SP], (-8i64) as u64);
    g[T7] = g[A2] & 3;
    if g[T7] != 0 {
        loop {
            g[T8] = li(0xA460_0000);
            g[A2] = any_lw(d, m, g[T8], 0x10);
            g[T9] = g[A2] & 3;
            if g[T9] == 0 {
                break;
            }
        }
    }
    g[T0] = li(0x8000_0000);
    g[T0] = any_lw(d, m, g[T0], 0x308);
    g[AT] = li(0xA000_0000);
    g[V0] = 0;
    g[T1] = g[T0] | g[A0];
    g[T2] = g[T1] | g[AT];
    g[T3] = any_lw(d, m, g[T2], 0);
    g[SP] = addu(g[SP], 8);
    any_sw(d, m, g[A1], 0, g[T3]);
}

/// `func_800941E0()` (by shape: `__osViSwapContext`): the picture's next settings (`[0x800A7F54]`) go to the
/// VI's registers, for the half picture that comes, and become the current ones (`[0x800A7F50]`), the
/// others the next, a copy of them.
fn vi_swap_context(d: &RefCell<Devices>, m: &mut Mem, ctx: &mut RecompContext) {
    let g = &mut ctx.gpr;
    let mut fcr31 = fpu::NEAREST;
    g[SP] = addu(g[SP], (-0x48i64) as u64);
    any_sw(d, m, g[SP], 0x18, g[S0]);
    any_sw(d, m, g[SP], 0x1C, g[RA]);
    g[S0] = li(0x800A_0000);
    g[T6] = li(0xA440_0000);
    g[S0] = any_lw(d, m, g[S0], 0x7F54);
    g[T7] = any_lw(d, m, g[T6], 0x10);
    g[A1] = any_lw(d, m, g[S0], 8);
    g[T8] = g[T7] & 1;
    any_sw(d, m, g[SP], 0x2C, g[T8]);
    g[A0] = any_lw(d, m, g[S0], 4);
    any_sw(d, m, g[SP], 0x44, g[A1]);
    game::recomp::call(c("func_80088360"), m, ctx);
    let g = &mut ctx.gpr;
    g[T9] = any_lw(d, m, g[SP], 0x2C);
    g[A1] = any_lw(d, m, g[SP], 0x44);
    g[T2] = lhu(m, g[S0], 0);
    g[T0] = sll(g[T9], 2);
    g[T0] = addu(g[T0], g[T9]);
    g[T0] = sll(g[T0], 2);
    g[A2] = addu(g[A1], g[T0]);
    g[T1] = any_lw(d, m, g[A2], 0x28);
    g[T3] = g[T2] & 2;
    g[A0] = addu(g[T1], g[V0]);
    if g[T3] == 0 {
        g[T8] = any_lw(d, m, g[A1], 0x20);
        any_sw(d, m, g[S0], 0x20, g[T8]);
    } else {
        g[T5] = any_lw(d, m, g[A1], 0x20);
        g[T4] = any_lw(d, m, g[S0], 0x20);
        g[AT] = (-0x1000i64) as u64;
        g[T6] = g[T5] & g[AT];
        g[T7] = g[T4] | g[T6];
        any_sw(d, m, g[S0], 0x20, g[T7]);
    }
    g[T9] = lhu(m, g[S0], 0);
    g[T0] = g[T9] & 4;
    if g[T0] == 0 {
        g[T6] = any_lw(d, m, g[A2], 0x2C);
        any_sw(d, m, g[S0], 0x2C, g[T6]);
    } else {
        g[V1] = any_lw(d, m, g[A2], 0x2C);
        ctx.fpr[4].set_u32l(any_lw(d, m, g[S0], 0x24) as u32);
        g[AT] = li(0x4F80_0000);
        g[T1] = g[V1] & 0xFFF;
        ctx.fpr[6].set_u32l(g[T1] as u32);
        ctx.fpr[8].set_fl(fpu::cvt_s_w(ctx.fpr[6].u32l(), fcr31));
        if (g[T1] as i64) < 0 {
            ctx.fpr[10].set_u32l(g[AT] as u32);
            ctx.fpr[8].set_fl(ctx.fpr[8].fl() + ctx.fpr[10].fl());
        }
        'b_80094320: {
            ctx.fpr[16].set_fl(ctx.fpr[4].fl() * ctx.fpr[8].fl());
            g[V0] = 1;
            g[AT] = li(0x4F00_0000);
            g[T2] = u64::from(fcr31);
            fcr31 = (g[V0] as u32) & 3;
            ctx.fpr[18].set_u32l(fpu::cvt_w_s(ctx.fpr[16].fl(), fcr31));
            g[V0] = u64::from(fcr31);
            g[V0] = g[V0] & 0x78;
            if g[V0] == 0 {
                g[V0] = s32(ctx.fpr[18].u32l());
                if (g[V0] as i64) >= 0 {
                    break 'b_80094320;
                }
            } else {
                ctx.fpr[18].set_u32l(g[AT] as u32);
                g[V0] = 1;
                ctx.fpr[18].set_fl(ctx.fpr[16].fl() - ctx.fpr[18].fl());
                fcr31 = (g[V0] as u32) & 3;
                ctx.fpr[18].set_u32l(fpu::cvt_w_s(ctx.fpr[18].fl(), fcr31));
                g[V0] = u64::from(fcr31);
                g[V0] = g[V0] & 0x78;
                if g[V0] == 0 {
                    g[V0] = s32(ctx.fpr[18].u32l());
                    g[AT] = li(0x8000_0000);
                    g[V0] = g[V0] | g[AT];
                    break 'b_80094320;
                }
            }
            g[V0] = u64::MAX;
        }
        any_sw(d, m, g[S0], 0x2C, g[V0]);
        g[T3] = any_lw(d, m, g[A2], 0x2C);
        g[AT] = (-0x1000i64) as u64;
        g[T5] = g[T3] & g[AT];
        g[T4] = g[V0] | g[T5];
        any_sw(d, m, g[S0], 0x2C, g[T4]);
    }
    g[V0] = li(0x800A_0000);
    g[V0] = any_lw(d, m, g[V0], 0x7B7C);
    g[T7] = any_lw(d, m, g[A2], 0x30);
    g[T8] = sll(g[V0], 16);
    g[T9] = subu(g[T7], g[T8]);
    g[T0] = addu(g[T9], g[V0]);
    any_sw(d, m, g[SP], 0x34, g[T0]);
    g[V1] = lhu(m, g[S0], 0);
    g[A3] = any_lw(d, m, g[A1], 0x1C);
    g[T1] = g[V1] & 0x20;
    g[T2] = g[V1] & 0x40;
    if g[T1] != 0 {
        g[A3] = 0;
    }
    if g[T2] == 0 {
        g[T3] = g[V1] & 0x80;
    } else {
        any_sw(d, m, g[S0], 0x2C, 0);
        g[A0] = any_lw(d, m, g[S0], 4);
        any_sw(d, m, g[SP], 0x38, g[A3]);
        any_sw(d, m, g[SP], 0x24, g[A2]);
        any_sw(d, m, g[SP], 0x44, g[A1]);
        game::recomp::call(c("func_80088360"), m, ctx);
        let g = &mut ctx.gpr;
        g[A1] = any_lw(d, m, g[SP], 0x44);
        g[A2] = any_lw(d, m, g[SP], 0x24);
        g[A3] = any_lw(d, m, g[SP], 0x38);
        g[A0] = g[V0];
        g[V1] = lhu(m, g[S0], 0);
        g[T3] = g[V1] & 0x80;
    }
    let g = &mut ctx.gpr;
    if g[T3] == 0 {
        g[T7] = li(0xA440_0000);
    } else {
        g[T5] = lhu(m, g[S0], 0x28);
        g[AT] = li(0x3FF_0000);
        g[A0] = any_lw(d, m, g[S0], 4);
        g[T4] = sll(g[T5], 16);
        g[T6] = g[T4] & g[AT];
        any_sw(d, m, g[S0], 0x2C, g[T6]);
        any_sw(d, m, g[SP], 0x38, g[A3]);
        any_sw(d, m, g[SP], 0x24, g[A2]);
        any_sw(d, m, g[SP], 0x44, g[A1]);
        game::recomp::call(c("func_80088360"), m, ctx);
        let g = &mut ctx.gpr;
        g[A1] = any_lw(d, m, g[SP], 0x44);
        g[A2] = any_lw(d, m, g[SP], 0x24);
        g[A3] = any_lw(d, m, g[SP], 0x38);
        g[A0] = g[V0];
        g[T7] = li(0xA440_0000);
    }
    let g = &mut ctx.gpr;
    any_sw(d, m, g[T7], 4, g[A0]);
    g[T8] = any_lw(d, m, g[A1], 8);
    g[T9] = li(0xA440_0000);
    g[T1] = li(0xA440_0000);
    any_sw(d, m, g[T9], 8, g[T8]);
    g[T0] = any_lw(d, m, g[A1], 0xC);
    g[T3] = li(0xA440_0000);
    g[T4] = li(0xA440_0000);
    any_sw(d, m, g[T1], 0x14, g[T0]);
    g[T2] = any_lw(d, m, g[A1], 0x10);
    g[T8] = li(0xA440_0000);
    g[T0] = li(0xA440_0000);
    any_sw(d, m, g[T3], 0x18, g[T2]);
    g[T5] = any_lw(d, m, g[A1], 0x14);
    g[T2] = li(0xA440_0000);
    g[V0] = li(0x800A_0000);
    any_sw(d, m, g[T4], 0x1C, g[T5]);
    g[T6] = any_lw(d, m, g[A1], 0x18);
    g[T5] = li(0xA440_0000);
    g[V0] = addu(g[V0], 0x7F50);
    any_sw(d, m, g[T7], 0x20, g[T6]);
    any_sw(d, m, g[T8], 0x24, g[A3]);
    g[T9] = any_lw(d, m, g[SP], 0x34);
    g[T6] = li(0xA440_0000);
    g[V1] = li(0x800A_0000);
    any_sw(d, m, g[T0], 0x28, g[T9]);
    g[T1] = any_lw(d, m, g[A2], 0x34);
    g[V1] = addu(g[V1], 0x7F54);
    any_sw(d, m, g[T2], 0x2C, g[T1]);
    g[T3] = any_lw(d, m, g[A2], 0x38);
    any_sw(d, m, g[T5], 0xC, g[T3]);
    g[T4] = any_lw(d, m, g[S0], 0x20);
    g[T3] = g[S0];
    any_sw(d, m, g[T6], 0x30, g[T4]);
    g[T7] = any_lw(d, m, g[S0], 0x2C);
    g[T4] = addu(g[S0], 0x30);
    any_sw(d, m, g[T8], 0x34, g[T7]);
    g[T9] = any_lw(d, m, g[S0], 0xC);
    any_sw(d, m, g[T0], 0, g[T9]);
    g[T2] = any_lw(d, m, g[V0], 0);
    any_sw(d, m, g[V0], 0, g[S0]);
    any_sw(d, m, g[V1], 0, g[T2]);
    loop {
        g[AT] = any_lw(d, m, g[T3], 0);
        g[T3] = addu(g[T3], 0xC);
        g[T2] = addu(g[T2], 0xC);
        any_sw(d, m, g[T2], -0xC, g[AT]);
        g[AT] = any_lw(d, m, g[T3], -8);
        any_sw(d, m, g[T2], -8, g[AT]);
        g[AT] = any_lw(d, m, g[T3], -4);
        any_sw(d, m, g[T2], -4, g[AT]);
        if g[T3] == g[T4] {
            break;
        }
    }
    g[RA] = any_lw(d, m, g[SP], 0x1C);
    g[S0] = any_lw(d, m, g[SP], 0x18);
    g[SP] = addu(g[SP], 0x48);
}

/// The registers a loop over the cache's lines leaves: from `t0`, 16 bytes
/// at a time, the last step the one that starts at or after `t1`.
fn lines(g: &mut [u64; 32]) {
    loop {
        g[AT] = u64::from(g[T0] < g[T1]);
        let more = g[AT] != 0;
        g[T0] = addu(g[T0], 16);
        if !more {
            break;
        }
    }
}

/// The whole data cache, line by line: `t0`, `t1` are addresses of KSEG0
/// used as line numbers; `size` holds its bytes.
fn every_line(g: &mut [u64; 32], size: usize) {
    g[T0] = li(0x8000_0000);
    g[T1] = addu(g[T0], g[size]);
    g[T1] = addu(g[T1], (-16i64) as u64);
    lines(g);
}

/// `func_80088AD0()`: the whole data cache is written back.
fn writeback_dcache_all(_d: &RefCell<Devices>, _m: &mut Mem, ctx: &mut RecompContext) {
    ctx.gpr[T2] = 0x2000;
    every_line(&mut ctx.gpr, T2);
}

/// The start `osWritebackDCache` and `osInvalDCache` share: false if there
/// is nothing left to do (no bytes, a range that wraps, or the whole cache
/// done because there are 8 KB or more).
fn range(g: &mut [u64; 32]) -> bool {
    if g[A1] as i64 <= 0 {
        return false;
    }
    g[T3] = 0x2000;
    g[AT] = u64::from(g[A1] < g[T3]);
    if g[AT] == 0 {
        every_line(g, T3);
        return false;
    }
    g[T0] = g[A0];
    g[T1] = addu(g[A0], g[A1]);
    g[AT] = u64::from(g[T0] < g[T1]);
    if g[AT] == 0 {
        return false;
    }
    g[T2] = g[T0] & 0xF;
    g[T1] = addu(g[T1], (-16i64) as u64);
    true
}

/// `func_80093900(address, bytes)`: the lines of a range are written back.
fn writeback_dcache(_d: &RefCell<Devices>, _m: &mut Mem, ctx: &mut RecompContext) {
    let g = &mut ctx.gpr;
    if range(g) {
        g[T0] = game::recomp::subu(g[T0], g[T2]);
        lines(g);
    }
}

/// `func_80087CC0(address, bytes)`: the lines of a range are dropped, the
/// first and the last written back too if the range only has a part of them.
fn inval_dcache(_d: &RefCell<Devices>, _m: &mut Mem, ctx: &mut RecompContext) {
    let g = &mut ctx.gpr;
    if !range(g) {
        return;
    }
    if g[T2] != 0 {
        g[T0] = game::recomp::subu(g[T0], g[T2]);
        g[AT] = u64::from(g[T0] < g[T1]);
        if g[AT] == 0 {
            return;
        }
        g[T0] = addu(g[T0], 16);
    }
    g[T2] = g[T1] & 0xF;
    if g[T2] != 0 {
        g[T1] = game::recomp::subu(g[T1], g[T2]);
        g[AT] = u64::from(g[T1] < g[T0]);
        if g[AT] != 0 {
            return;
        }
    }
    lines(g);
}
