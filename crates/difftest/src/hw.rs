//! Contract doubles for functions that touch hardware registers (NOTES.md,
//! "The OS boundary and message-queue doubles", plan item 3, and "Hardware
//! doubles"): the test supplies what the registers read, and both runs of a
//! difftest see the same values. The functions themselves are the ports in
//! [`game::os`], run with these values as the thread's machine
//! ([`oracle::machine`]); each that has generated C is checked against it
//! in `tests/hw_doubles.rs` (`oracle::probes`).
//!
//! `osGetCount` (`func_8008C550`) is `mfc0 v0, Count; jr ra`: N64Recomp
//! can't translate `mfc0 Count` (recomp.toml skips the function), so the
//! oracle only has a stub for it, and its whole effect is `v0`.

use std::cell::RefCell;
use std::rc::Rc;

use game::recomp::{call, reg::*, s32, RecompContext, RecompFn};
use n64mem::Mem;
use oracle::doubles::{self, Installed};
use oracle::machine::{self, Machine};

pub use game::os::{AI_DRAM_ADDR, AI_STATUS, MI_INTR_MASK, PI_STATUS, SI_DRAM_ADDR, SI_STATUS, SP_MEM_ADDR, SP_PC, SP_STATUS, VI_CONTROL};

/// The port of a function of [`game::os`].
pub fn port(name: &str) -> RecompFn {
    game::os::PORTED.iter().find(|p| p.name == name).unwrap_or_else(|| panic!("{name} is not in game::os::PORTED")).func
}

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
    struct Length(u32);
    impl Machine for Length {
        fn read(&self, a: u32) -> u32 {
            assert_eq!(a, AI_DRAM_ADDR + 4, "only AI_LEN is injected");
            self.0
        }
        fn write(&self, _m: &mut Mem, a: u32, v: u32) {
            panic!("{a:#x} <- {v:#x}: only AI_LEN is injected");
        }
    }
    doubles::install("func_800883E0", move |m: &mut Mem, ctx: &mut RecompContext| {
        let k = doubles::calls_in_run("func_800883E0") - 1;
        machine::with(Rc::new(Length(lengths[k % lengths.len()])), || call(port("func_800883E0"), m, ctx));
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

/// `osSetIntMask` ([`func_80090500`](game::os::func_80090500)), with the
/// MI mask register read and written through [`MiMask`]. The run's first
/// call starts the register at `initial` (six bits) with no writes; the
/// returned handle shows it after the last run. CP0 Status goes through the
/// same runtime hooks as the C (`oracle::runtime`).
pub fn install_int_mask(initial: u32) -> (Installed, Rc<RefCell<MiMask>>) {
    assert!(initial < 1 << 6, "MI_INTR_MASK reads six bits: {initial:#x}");
    struct Mask(Rc<RefCell<MiMask>>);
    impl Machine for Mask {
        fn read(&self, a: u32) -> u32 {
            assert_eq!(a, MI_INTR_MASK, "only MI_INTR_MASK is modelled");
            self.0.borrow().bits
        }
        fn write(&self, _m: &mut Mem, a: u32, v: u32) {
            assert_eq!(a, MI_INTR_MASK, "only MI_INTR_MASK is modelled");
            self.0.borrow_mut().write(v);
        }
    }
    let mi = Rc::new(RefCell::new(MiMask { bits: initial, writes: Vec::new() }));
    let state = Rc::clone(&mi);
    let installed = doubles::install("func_80090500", move |m: &mut Mem, ctx: &mut RecompContext| {
        if doubles::calls_in_run("func_80090500") == 1 {
            *state.borrow_mut() = MiMask { bits: initial, writes: Vec::new() };
        }
        machine::with(Rc::new(Mask(Rc::clone(&state))), || call(port("func_80090500"), m, ctx));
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
    /// injected words (round and round).
    fn read(&mut self, a: u32) -> u32 {
        let k = self.reads.iter().filter(|&&r| r == a).count();
        let (_, words) = self.values.iter().find(|(r, _)| *r == a).unwrap_or_else(|| panic!("device register {a:#010x} read, but no value was injected"));
        self.reads.push(a);
        words[k % words.len()]
    }

    fn write(&mut self, m: &mut Mem, a: u32, v: u32) {
        self.writes.push((a, v));
        const FROM_PIF: u32 = SI_DRAM_ADDR + 4;
        const TO_PIF: u32 = SI_DRAM_ADDR + 0x10;
        match a {
            SP_STATUS => self.rsp_answers(m),
            FROM_PIF => self.pif_answers(m),
            TO_PIF => self.pif_gets(m),
            _ => {}
        }
        if let (FROM_PIF | TO_PIF, Some((queue, message))) = (a, self.si_says) {
            put_message(m, queue, message);
        }
    }

    /// Where in RDRAM the PIF's 64 bytes go or come from.
    fn si_address(&self) -> u32 {
        self.writes.iter().rev().find(|w| w.0 == SI_DRAM_ADDR).expect("SI_DRAM_ADDR is written before a transfer starts").1 | 0x8000_0000
    }

    /// The PIF's 64 bytes come: the next of the answers, the EEPROM's, the pack's, or (none of them there) nothing.
    fn pif_answers(&mut self, m: &mut Mem) {
        let to = self.si_address();
        let bytes = if !self.answers.is_empty() {
            let k = self.writes.iter().filter(|w| w.0 == SI_DRAM_ADDR + 4).count() - 1;
            self.answers[k % self.answers.len()].to_vec()
        } else if let Some(eeprom) = self.eeprom.as_mut().filter(|e| e.asked()) {
            eeprom.answer()
        } else if let Some(pack) = &mut self.pack {
            pack.answer()
        } else {
            return;
        };
        for (i, b) in (0..).zip(bytes) {
            m.write_u8(to + i, b);
        }
    }

    /// 64 bytes go to the PIF.
    fn pif_gets(&mut self, m: &Mem) {
        let from = self.si_address();
        let sent = || (0..64).map(|i| m.read_u8(from + i)).collect::<Vec<u8>>();
        if let Some(pack) = &mut self.pack {
            pack.sent = sent();
        }
        if let Some(eeprom) = &mut self.eeprom {
            eeprom.sent = sent();
        }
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

/// What `osSpTaskStartGo` and `osSpTaskYield` write to [`SP_STATUS`].
pub const SP_STARTS: u32 = 0x125;
pub const SP_YIELDS: u32 = 0x400;

/// As [`install_devices`], and each transfer of the PIF's 64 bytes to RDRAM that a run starts
/// (`func_800907D0(0, address)`) brings the next of `answers` (round and round), at once: the
/// caller can only look once the message says the transfer is over.
pub fn install_devices_answering(values: &[(u32, Vec<u32>)], answers: &[[u8; 64]]) -> (Vec<Installed>, Rc<RefCell<Devices>>) {
    let (installed, devices) = install_devices(values);
    devices.borrow_mut().answers = answers.to_vec();
    (installed, devices)
}

/// The functions [`install_devices`] replaces.
const DEVICE_DOUBLES: [&str; 20] = [
    "func_80087CC0",
    "func_80088150",
    "func_800882B0",
    "func_80088AD0",
    "func_8008ADA0",
    "func_8008BF3C",
    "func_8008D12C",
    "func_8008D284",
    "func_8008D420",
    "func_8008D450",
    "func_800907D0",
    "func_80092560",
    "func_80093890",
    "func_800938F0",
    "func_80093900",
    "func_80093980",
    "func_80093990",
    "func_800939D0",
    "func_80093A60",
    "func_800941E0",
];

/// [`Devices`] as a thread's machine.
struct Bus(Rc<RefCell<Devices>>);

impl Machine for Bus {
    fn read(&self, a: u32) -> u32 {
        self.0.borrow_mut().read(a)
    }
    fn write(&self, m: &mut Mem, a: u32, v: u32) {
        self.0.borrow_mut().write(m, a, v);
    }
}

/// Installs the ports in [`game::os`] of libultra's functions on the SP's, AI's, SI's, PI's and VI's
/// registers and on the data cache ([`DEVICE_DOUBLES`]). `values` gives for each
/// register read (by its address) the words its reads get, one after the
/// other in each run; a read of a register without any is refused. Nothing
/// happens in the devices: a write is only recorded (the handle has the last
/// run's), and no transfer is made, so what a DMA would bring must be in
/// RDRAM, and its message in the queue, beforehand.
///
/// Two are no ports, as they need the runtime: `__osDispatchThread` (`func_8008D284`: takes the run queue's
/// first thread and goes on where that one was), of which the thread that asked only sees that it goes on
/// later, changes nothing; `__osProbeTLB` (`func_8008D450`: an address outside KSEG0 and KSEG1) is refused.
pub fn install_devices(values: &[(u32, Vec<u32>)]) -> (Vec<Installed>, Rc<RefCell<Devices>>) {
    let (mut installed, devices) = install_device_ports(values, &DEVICE_DOUBLES.map(|n| (n, None)).into_iter().filter(|(n, _)| !["func_8008D284", "func_8008D450"].contains(n)).collect::<Vec<_>>());
    installed.push(doubles::install("func_8008D284", |_, _| {}));
    installed.push(doubles::install("func_8008D450", |_, ctx| panic!("__osProbeTLB({:#x}): the TLB isn't modelled", ctx.gpr[A0])));
    (installed, devices)
}

/// As [`install_devices`], for other functions, each run by the code given or (None) its port.
pub fn install_device_ports(values: &[(u32, Vec<u32>)], functions: &[(&'static str, Option<RecompFn>)]) -> (Vec<Installed>, Rc<RefCell<Devices>>) {
    assert!(values.iter().all(|(_, w)| !w.is_empty()), "install_devices needs at least one word for each register");
    let devices = Rc::new(RefCell::new(Devices { values: values.to_vec(), ..Devices::default() }));
    let names: Rc<Vec<&'static str>> = Rc::new(functions.iter().map(|f| f.0).collect());
    let installed = functions
        .iter()
        .map(|&(name, f)| {
            let (state, names) = (Rc::clone(&devices), Rc::clone(&names));
            let f = f.unwrap_or_else(|| port(name));
            doubles::install(name, move |m: &mut Mem, ctx: &mut RecompContext| {
                if names.iter().map(|n| doubles::calls_in_run(n)).sum::<usize>() == 1 {
                    let mut d = state.borrow_mut();
                    d.reads.clear();
                    d.writes.clear();
                    d.pack = d.first_pack.clone();
                    d.eeprom = d.first_eeprom.clone();
                }
                machine::with(Rc::new(Bus(Rc::clone(&state))), || call(f, m, ctx));
            })
        })
        .collect();
    (installed, devices)
}
