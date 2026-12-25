//! The console's devices as far as the game can tell: their registers, what they do to RDRAM, how long they take
//! and when they interrupt. Time is a count of the CPU's counter ([`Devices::now`]), and only what calls
//! [`Devices::pass`] makes it go on.

use n64mem::Mem;

use crate::pif::Pif;

/// The counter's ticks in a second (half the CPU's 93.75 MHz).
pub const SECOND: u64 = 46_875_000;

/// The RCP's interrupts, as `MI_INTR` has them.
pub const SP: u32 = 1;
pub const SI: u32 = 2;
pub const AI: u32 = 4;
pub const VI: u32 = 8;
pub const PI: u32 = 0x10;
pub const DP: u32 = 0x20;

const SP_HALT: u32 = 1;
const SP_BROKE: u32 = 2;
const SP_INTERRUPTS: u32 = 0x40;
/// Its signals: it gave way (after signal 0, 0x80, asked it to), it is done.
const SP_YIELDED: u32 = 0x100;
const SP_DONE: u32 = 0x200;

/// How long things take, in ticks: estimates. A register or a system call:
pub const STEP: u64 = 100;
/// A picture's task on the RSP, and on the RDP after that; a sound's; giving way. The game doesn't wait for the screen: a round of
/// its loop lasts as long as these, and its steps are as long as its rounds. So they set its frame rate, about the console's 30.
const DRAW_SP: u64 = SECOND / 45;
const DRAW_DP: u64 = SECOND / 100;
const SOUND: u64 = SECOND / 1000;
/// How long after a sound's task has started it is mixed. The game asks the cartridge for samples while it makes the list, and its
/// making takes no time here: up to 1.5 ms after the start some are still on their way. (On the console they come while it is made.)
/// For the game the task is done after [`SOUND`] all the same, so it goes the same way with a mixer and without.
const MIXED: u64 = SECOND / 250;
const YIELD: u64 = SECOND / 20_000;
/// The PIF's 64 bytes.
const SERIAL: u64 = SECOND / 2000;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Event {
    Picture,
    Timer,
    /// The RSP stops with these signals; the RDP is done.
    Rsp(u32),
    Rdp,
    /// The transfer that is on.
    Cartridge,
    Serial,
    Sound,
    /// Nothing for the game: the sound's list can be mixed now.
    Mix,
}

#[derive(Clone, Copy, Debug)]
struct Transfer {
    ram: u32,
    other: u32,
    bytes: u32,
    to_ram: bool,
}

/// What the RSP was given, for a look from outside.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Tasks {
    pub drawings: u64,
    pub sounds: u64,
}

/// Who draws: gets RDRAM and the address of a display list, when the RSP is started on one.
pub type Painter = Box<dyn FnMut(&mut [u32], u32) + Send>;

/// Who mixes: gets RDRAM and the task's record (`OSTask`, 16 words), a little after the RSP was started on a list of the sound's.
pub type Mixer = Box<dyn FnMut(&mut [u32], &[u32; 16]) + Send>;

/// Who hears: gets each buffer the game has played, a word for left (above) and right, and how many of them make a second.
pub type Listener = Box<dyn FnMut(&[u32], f64) + Send>;

pub struct Devices {
    /// None: display lists are taken and said to be done, nothing is drawn.
    pub painter: Option<Painter>,
    /// None: the same for the sound's lists.
    pub mixer: Option<Mixer>,
    pub listener: Option<Listener>,
    /// The record of the sound's task that is still to be mixed, and the buffers the game has given to play since (where, how many
    /// words, how many a second).
    to_mix: Option<[u32; 16]>,
    to_hear: Vec<(usize, usize, f64)>,
    pub now: u64,
    rom: std::sync::Arc<[u8]>,
    events: Vec<(u64, Event)>,
    /// `MI_INTR`, `MI_INTR_MASK`.
    pub interrupts: u32,
    pub mask: u32,
    /// The counter's own interrupt is on.
    pub timer: bool,
    compare: u32,
    /// How many pictures there were.
    pub pictures: u64,
    picture_started: u64,
    /// Ticks from a picture to the next, lines in one.
    period: u64,
    /// The video interface's registers, `VI_CONTROL` first.
    pub vi: [u32; 14],
    sp: [u32; 4],
    sp_status: u32,
    sp_pc: u32,
    /// The RSP's own 8 KB.
    sp_memory: Vec<u32>,
    drawing: bool,
    /// What a drawing that gave way still needs.
    left: u64,
    pub tasks: Tasks,
    /// The transfers from the cartridge (where, how many bytes), if somebody wants them.
    pub cartridge_reads: Option<Vec<(u32, u32)>>,
    ai: [u32; 6],
    /// The buffers that play: until when, how long, how many bytes.
    playing: Vec<(u64, u64, u32)>,
    pi: [u32; 13],
    pi_transfer: Option<Transfer>,
    si_address: u32,
    si_transfer: Option<Transfer>,
    si_interrupt: bool,
    pub pif: Pif,
}

impl Devices {
    pub fn new(rom: std::sync::Arc<[u8]>, pal: bool, pif: Pif) -> Self {
        // NTSC's 59.94 pictures a second, PAL's 50.
        let period = if pal { SECOND / 50 } else { SECOND * 1001 / 60_000 };
        let mut pi = [0; 13];
        // The bus's timing for the cartridge, from its header's first word (0x80371240); that of the save memory as the
        // console leaves it.
        (pi[5], pi[6], pi[7], pi[8]) = (0x40, 0x12, 7, 3);
        let mut d = Devices {
            painter: None,
            mixer: None,
            listener: None,
            to_mix: None,
            to_hear: vec![],
            now: 0,
            rom,
            events: vec![(period, Event::Picture)],
            interrupts: 0,
            mask: 0,
            timer: false,
            compare: 0,
            pictures: 0,
            picture_started: 0,
            period,
            vi: [0; 14],
            sp: [0; 4],
            sp_status: SP_HALT,
            sp_pc: 0,
            sp_memory: vec![0; 0x800],
            drawing: false,
            left: 0,
            tasks: Tasks::default(),
            cartridge_reads: None,
            ai: [0; 6],
            playing: vec![],
            pi,
            pi_transfer: None,
            si_address: 0,
            si_transfer: None,
            si_interrupt: false,
            pif,
        };
        d.set_compare(0);
        d
    }

    fn at(&mut self, after: u64, e: Event) {
        self.events.push((self.now + after, e));
    }

    fn cancel(&mut self, which: impl Fn(Event) -> bool) -> Option<u64> {
        let k = self.events.iter().position(|e| which(e.1))?;
        Some(self.events.swap_remove(k).0.saturating_sub(self.now))
    }

    /// Time goes on by `ticks`, and what was due happens.
    pub fn pass(&mut self, m: &mut Mem, ticks: u64) {
        let until = self.now + ticks;
        while self.next_event() <= until {
            self.jump(m);
        }
        self.now = until;
    }

    fn next_event(&self) -> u64 {
        self.events.iter().map(|e| e.0).min().unwrap_or(u64::MAX)
    }

    /// On to the next event (the picture's always comes).
    pub fn jump(&mut self, m: &mut Mem) {
        let t = self.next_event();
        // (Of two at the same time the one that was asked for first.)
        let k = self.events.iter().position(|e| e.0 == t).expect("an event");
        let (_, e) = self.events.remove(k);
        self.now = self.now.max(t);
        self.happens(m, e);
    }

    fn happens(&mut self, m: &mut Mem, e: Event) {
        match e {
            Event::Picture => {
                self.pictures += 1;
                self.picture_started = self.now;
                // (Without lines, before the VI is set, there is no interrupt.)
                if self.vi[6] != 0 {
                    self.interrupts |= VI;
                }
                self.at(self.period, Event::Picture);
            }
            Event::Timer => {
                self.timer = true;
                self.at(1 << 32, Event::Timer);
            }
            Event::Rsp(signals) => {
                self.sp_status |= SP_HALT | SP_BROKE | signals;
                if self.sp_status & SP_INTERRUPTS != 0 {
                    self.interrupts |= SP;
                }
                if self.drawing && signals & SP_YIELDED == 0 {
                    self.at(DRAW_DP, Event::Rdp);
                }
                self.drawing = false;
            }
            Event::Rdp => self.interrupts |= DP,
            Event::Mix => self.mix(m),
            Event::Cartridge => {
                let t = self.pi_transfer.take().expect("a transfer is on");
                if t.to_ram {
                    if let Some(all) = &mut self.cartridge_reads {
                        all.push((t.other.wrapping_sub(0x1000_0000), t.bytes));
                    }
                    for k in 0..t.bytes {
                        m.write_u8(0x8000_0000 | t.ram.wrapping_add(k), self.rom_byte(t.other.wrapping_add(k)));
                    }
                }
                self.interrupts |= PI;
            }
            Event::Serial => {
                let t = self.si_transfer.take().expect("a transfer is on");
                let ram = 0x8000_0000 | t.ram;
                if t.to_ram {
                    self.pif.answer();
                    m.write_bytes(ram, &self.pif.ram);
                } else {
                    m.read_bytes(ram, &mut self.pif.ram);
                }
                self.si_interrupt = true;
                self.interrupts |= SI;
            }
            Event::Sound => {
                self.playing.remove(0);
                if let Some(&(until, ..)) = self.playing.first() {
                    self.interrupts |= AI;
                    self.events.push((until, Event::Sound));
                }
            }
        }
    }

    /// The counter's word.
    pub fn count(&self) -> u32 {
        self.now as u32
    }

    /// `mtc0 v, Compare`: the timer's interrupt is off until the counter gets there.
    pub fn set_compare(&mut self, v: u32) {
        (self.compare, self.timer) = (v, false);
        self.cancel(|e| e == Event::Timer);
        let ahead = u64::from(v.wrapping_sub(self.now as u32));
        self.at(if ahead == 0 { 1 << 32 } else { ahead }, Event::Timer);
    }

    /// The interrupt was seen to: `Compare` written with what it held.
    pub fn timer_seen(&mut self) {
        self.timer = false;
    }

    fn rom_byte(&self, a: u32) -> u8 {
        // (0x10000000: the cartridge; nothing else is on the bus.)
        a.checked_sub(0x1000_0000).and_then(|o| self.rom.get(o as usize)).copied().unwrap_or(0)
    }

    fn line(&self) -> u32 {
        // Half lines; the lowest bit is which half picture, always the first here.
        let lines = u64::from(self.vi[6].max(1));
        ((self.now - self.picture_started) * lines / self.period) as u32 & !1
    }

    pub fn read(&mut self, m: &mut Mem, a: u32) -> u32 {
        self.pass(m, STEP);
        let word = (a >> 2) as usize;
        match a {
            0xA400_0000..=0xA400_1FFF => self.sp_memory[word & 0x7FF],
            0xA404_0000..=0xA404_000F => self.sp[word & 3],
            0xA404_0010 => self.sp_status,
            0xA404_0014 | 0xA404_0018 => 0,
            0xA408_0000 => self.sp_pc,
            0xA430_0008 => self.interrupts,
            0xA430_000C => self.mask,
            0xA440_0010 => self.line(),
            0xA440_0000..=0xA440_0037 => self.vi[word & 15],
            0xA450_0004 => self.playing.first().map_or(0, |&(until, ticks, bytes)| (u64::from(bytes) * (until - self.now) / ticks) as u32 & !7),
            0xA450_000C => (u32::from(self.playing.len() > 1) << 31) | (u32::from(!self.playing.is_empty()) << 30),
            0xA460_0010 => u32::from(self.pi_transfer.is_some()) | (self.interrupts & PI) >> 1,
            0xA460_0000..=0xA460_0033 => self.pi[word & 15],
            0xA480_0018 => u32::from(self.si_transfer.is_some()) | u32::from(self.si_interrupt) << 12,
            0xB000_0000..=0xBFBF_FFFF => u32::from_be_bytes([0, 1, 2, 3].map(|k| self.rom_byte((a & 0x1FFF_FFFC) + k))),
            0xBFC0_07C0..=0xBFC0_07FF => self.pif.word(a as usize & 0x3C),
            _ => panic!("the device register {a:#010x} is read: not modelled"),
        }
    }

    pub fn write(&mut self, m: &mut Mem, a: u32, v: u32) {
        self.pass(m, STEP);
        let word = (a >> 2) as usize;
        match a {
            0xA400_0000..=0xA400_1FFF => self.sp_memory[word & 0x7FF] = v,
            0xA404_0000 | 0xA404_0004 => self.sp[word & 3] = v,
            0xA404_0008 | 0xA404_000C => self.sp_transfer(m, v, a == 0xA404_0008),
            0xA404_0010 => self.sp_command(m, v),
            0xA408_0000 => self.sp_pc = v,
            0xA430_0000 => {
                if v & 0x800 != 0 {
                    self.interrupts &= !DP;
                }
            }
            0xA430_000C => {
                for k in 0..6 {
                    match v >> (2 * k) & 3 {
                        1 => self.mask &= !(1 << k),
                        2 => self.mask |= 1 << k,
                        _ => {}
                    }
                }
            }
            0xA440_0010 => self.interrupts &= !VI,
            0xA440_0000..=0xA440_0037 => self.vi[word & 15] = v,
            0xA450_0004 => self.play(m, v),
            0xA450_000C => self.interrupts &= !AI,
            0xA450_0000..=0xA450_0017 => self.ai[word & 7] = v,
            0xA460_0008 | 0xA460_000C => self.cartridge(v, a == 0xA460_000C),
            0xA460_0010 => {
                if v & 2 != 0 {
                    self.interrupts &= !PI;
                }
                if v & 1 != 0 {
                    self.cancel(|e| e == Event::Cartridge);
                    self.pi_transfer = None;
                }
            }
            0xA460_0000..=0xA460_0033 => self.pi[word & 15] = v,
            0xA480_0000 => self.si_address = v,
            0xA480_0004 | 0xA480_0010 => {
                assert!(self.si_transfer.is_none(), "the serial interface is given a transfer while one is on");
                self.si_transfer = Some(Transfer { ram: self.si_address & 0xFF_FFFF, other: v, bytes: 64, to_ram: a == 0xA480_0004 });
                self.at(SERIAL, Event::Serial);
            }
            0xA480_0018 => {
                self.si_interrupt = false;
                self.interrupts &= !SI;
            }
            0xBFC0_07C0..=0xBFC0_07FF => self.pif.set_word(a as usize & 0x3C, v),
            _ => panic!("the device register {a:#010x} is written ({v:#x}): not modelled"),
        }
    }

    /// Between RDRAM and the RSP's memory, at once.
    fn sp_transfer(&mut self, m: &mut Mem, v: u32, to_sp: bool) {
        let (bytes, rows, skip) = ((v & 0xFFF | 7) + 1, (v >> 12 & 0xFF) + 1, v >> 20);
        let (half, mut own, mut ram) = (self.sp[0] >> 2 & 0x400, self.sp[0] & 0xFF8, 0x8000_0000 | self.sp[1] & 0xFF_FFF8);
        for _ in 0..rows {
            for _ in 0..bytes / 4 {
                let k = (half | own >> 2 & 0x3FF) as usize;
                if to_sp {
                    self.sp_memory[k] = m.read_u32(ram);
                } else {
                    m.write_u32(ram, self.sp_memory[k]);
                }
                (own, ram) = (own + 4, ram + 4);
            }
            ram += skip;
        }
    }

    /// `SP_STATUS` written: pairs of bits that clear or set.
    fn sp_command(&mut self, m: &mut Mem, v: u32) {
        let was = self.sp_status;
        let mut pair = |clear: u32, set: u32, bit: u32| {
            if v & clear != 0 {
                self.sp_status &= !bit;
            }
            if v & set != 0 {
                self.sp_status |= bit;
            }
        };
        pair(1, 2, SP_HALT);
        pair(4, 0, SP_BROKE);
        pair(0x20, 0x40, 0x20);
        for k in 0..9 {
            // Its interrupt, and the eight signals.
            pair(0x80 << (2 * k), 0x100 << (2 * k), SP_INTERRUPTS << k);
        }
        if v & 8 != 0 {
            self.interrupts &= !SP;
        }
        if v & 0x10 != 0 {
            self.interrupts |= SP;
        }
        if was & SP_HALT != 0 && self.sp_status & SP_HALT == 0 {
            self.start_task(m);
        }
        if v & 0x400 != 0 && self.drawing {
            // Asked to give way: a drawing does, unless it is about to end.
            if let Some(left) = self.cancel(|e| matches!(e, Event::Rsp(_))) {
                if left > YIELD {
                    self.left = left - YIELD;
                    self.at(YIELD, Event::Rsp(SP_YIELDED | SP_DONE));
                } else {
                    self.at(left, Event::Rsp(SP_DONE));
                }
            }
        }
    }

    /// The RSP runs: the task's record is at the end of its data memory (`+0` its type, `+4` its flags).
    fn start_task(&mut self, m: &mut Mem) {
        let [kind, flags] = [0x3F0, 0x3F1].map(|k| self.sp_memory[k]);
        match kind {
            1 => {
                self.drawing = true;
                // (Bit 0: it goes on where it gave way.)
                let resumed = flags & 1 != 0 && self.left != 0;
                let ticks = if resumed { self.left } else { DRAW_SP };
                self.tasks.drawings += u64::from(!resumed);
                // (All at once and before the RSP says so, as nobody may look at the picture until then.)
                if let (false, Some(paint)) = (resumed, &mut self.painter) {
                    paint(m.words_mut(), self.sp_memory[0x3FC]);
                }
                self.left = 0;
                self.at(ticks, Event::Rsp(SP_DONE));
            }
            2 => {
                self.tasks.sounds += 1;
                if self.cancel(|e| e == Event::Mix).is_some() {
                    self.mix(m);
                }
                if self.mixer.is_some() {
                    self.to_mix = Some(std::array::from_fn(|k| self.sp_memory[0x3F0 + k]));
                    self.at(MIXED, Event::Mix);
                }
                self.at(SOUND, Event::Rsp(SP_DONE));
            }
            _ => panic!("the RSP is started with a task of the kind {kind:#x}"),
        }
    }

    fn mix(&mut self, m: &mut Mem) {
        if let (Some(task), Some(mix)) = (self.to_mix.take(), &mut self.mixer) {
            mix(m.words_mut(), &task);
        }
        self.hear(m);
    }

    fn hear(&mut self, m: &mut Mem) {
        for (from, n, rate) in self.to_hear.drain(..) {
            if let Some(hear) = &mut self.listener {
                hear(m.words_mut().get(from..from + n).unwrap_or(&[]), rate);
            }
        }
    }

    /// A buffer to play, behind the one that plays.
    fn play(&mut self, m: &mut Mem, bytes: u32) {
        let bytes = bytes & 0x3_FFF8;
        if bytes == 0 {
            return;
        }
        assert!(self.playing.len() < 2, "a third buffer of sound");
        // A sample (4 bytes) takes AI_DACRATE + 1 ticks of the picture's clock, 48.681812 MHz.
        let clocks = (self.ai[4] & 0x3FFF) + 1;
        let ticks = (u64::from(bytes / 4) * u64::from(clocks) * SECOND / 48_681_812).max(1);
        // (All at once: the game leaves it alone until it has been played.)
        let from = (self.ai[0] & 0xFF_FFF8) as usize / 4;
        self.to_hear.push((from, bytes as usize / 4, 48_681_812.0 / f64::from(clocks)));
        if self.to_mix.is_none() {
            self.hear(m);
        }
        let from = self.playing.last().map_or(self.now, |p| p.0);
        self.playing.push((from + ticks, ticks, bytes));
        if self.playing.len() == 1 {
            self.interrupts |= AI;
            self.at(ticks, Event::Sound);
        }
    }

    fn cartridge(&mut self, length: u32, to_ram: bool) {
        assert!(self.pi_transfer.is_none(), "the cartridge's bus is given a transfer while one is on");
        let bytes = (length & 0xFF_FFFF) + 1;
        self.pi_transfer = Some(Transfer { ram: self.pi[0] & 0xFF_FFFF, other: self.pi[1], bytes, to_ram });
        // Two bytes each PWD + RLS + 2 of the RCP's 62.5 MHz ticks, and LAT + 1 more a page.
        let (latency, width, page, release) = (u64::from(self.pi[5]), u64::from(self.pi[6]), self.pi[7], u64::from(self.pi[8]));
        let halves = u64::from(bytes.div_ceil(2));
        let ticks = halves * (width + release + 2) + halves.div_ceil(2 << page) * (latency + 1);
        self.at(ticks * 3 / 4, Event::Cartridge);
    }
}
