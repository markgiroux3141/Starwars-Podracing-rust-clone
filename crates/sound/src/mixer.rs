//! The microcode of the sound (the audio library's first command set, "ABI 1"): goes through a list of commands and leaves a buffer
//! of samples in RDRAM.
//!
//! Every command works on the RSP's 4 KB of data memory ([`Mixer::data`]); what has to last until the next list (where in a sample a
//! voice is, how loud it is just now) the game keeps in RDRAM, 32 or 80 bytes a voice. All numbers are the microcode's, with its
//! rounding and its order of reading and writing; the tests compare with the microcode itself, run on [`crate::chip`].

use std::sync::OnceLock;

use crate::dma;

/// Where buffers begin: the commands' addresses count from here.
const BUFFERS: u16 = 0x5C0;
/// Words by which addresses are counted, 16 of them.
const SEGMENTS: usize = 0x320;
/// What `SETBUFF` and `SETVOL` say: [`at`].
const SET: usize = 0x360;
/// The factors of a sample's predictors, 32 bytes each.
const BOOK: usize = 0x4C0;
/// A voice's state while its command runs.
const STATE: usize = 0xF90;

/// Places in what is set.
mod at {
    pub const IN: usize = 0;
    pub const OUT: usize = 2;
    pub const COUNT: usize = 4;
    pub const LEFT: usize = 6;
    pub const RIGHT: usize = 8;
    pub const OUT_RIGHT: usize = 0xA;
    pub const ECHO_LEFT: usize = 0xC;
    pub const ECHO_RIGHT: usize = 0xE;
    /// A sample's loop (a word), or how loud it is to become left and right and how fast: a target and a word for the rate. Then
    /// how much of it is heard and how much goes into the echo.
    pub const LOOP: usize = 0x10;
    pub const TARGET_LEFT: usize = 0x10;
    pub const RATE_LEFT: usize = 0x12;
    pub const TARGET_RIGHT: usize = 0x16;
    pub const RATE_RIGHT: usize = 0x18;
    pub const DRY: usize = 0x1C;
    pub const WET: usize = 0x1E;
}

/// The commands' flags.
const INIT: u32 = 1;
const LOOP: u32 = 2;
const LEFT: u32 = 2;
const VOLUME: u32 = 4;
const AUX: u32 = 8;

/// `OSTask`'s words: the list and its bytes.
const LIST: usize = 12;
const LENGTH: usize = 13;

type Row = [i16; 8];

pub struct Mixer {
    /// The RSP's data memory, in the console's byte order.
    pub data: Box<[u8; 0x1000]>,
}

impl Default for Mixer {
    fn default() -> Self {
        Mixer { data: Box::new([0; 0x1000]) }
    }
}

fn s16(x: i32) -> i16 {
    x.clamp(-0x8000, 0x7FFF) as i16
}

/// A product of two fractions, rounded.
fn part(a: i16, b: i16) -> i16 {
    s16((2 * i64::from(a) * i64::from(b) + 0x8000 >> 16) as i32)
}

/// What is there already, and `b` as loud as `gain`.
fn add(a: i16, b: i16, gain: i16) -> i16 {
    s16((2 * (i64::from(a) * 0x7FFF + i64::from(b) * i64::from(gain)) + 0x8000 >> 16) as i32)
}

/// The four factors for each 64th of the way from one sample to the next: a low pass at 192/255 of what the samples can hold, in a
/// Kaiser window of 256 points (its number: 7). Worked out here; the numbers are those of the microcode's table.
fn filter() -> &'static [[i16; 4]; 64] {
    static FILTER: OnceLock<[[i16; 4]; 64]> = OnceLock::new();
    FILTER.get_or_init(|| {
        let bessel = |x: f64| (1..40).fold((1.0, 1.0), |(sum, t), k| (sum + t * (x / 2.0 / f64::from(k)).powi(2), t * (x / 2.0 / f64::from(k)).powi(2))).0;
        let at = |t: f64| {
            let x = std::f64::consts::PI * t * 192.0 / 255.0;
            let edge = t * 64.0 / 127.5;
            (26287.41 * x.sin() / x * bessel(7.0 * (1.0 - edge * edge).max(0.0).sqrt()) / bessel(7.0)).round() as i16
        };
        std::array::from_fn(|k| {
            let t = (k as f64 + 0.5) / 64.0;
            [at(1.0 + t), at(t), at(1.0 - t), at(2.0 - t)]
        })
    })
}

/// How loud a voice is, for each of eight samples: 16.16, going towards a target by a factor for eight samples.
struct Ramp {
    now: [i32; 8],
    target: i16,
    rate: i32,
}

impl Ramp {
    /// From `volume`: an eighth of the way more each time.
    fn begin(volume: i16, target: i16, rate: i32) -> Ramp {
        // (`volume * rate` less `volume`: the halves held within their range one by one, as the vector unit does.)
        let to = i64::from(volume) * i64::from(rate);
        let (low, high) = halves(to);
        let change = i64::from(s16(i32::from(high) - i32::from(volume)));
        let now = std::array::from_fn(|k| {
            let by = if k == 7 { 0xFFFF } else { 0x2000 * (k as i64 + 1) };
            let x = (by * i64::from(low) >> 16) + by * change + (i64::from(volume) << 16);
            whole(x)
        });
        Ramp { now, target, rate }.held()
    }

    fn step(&mut self) {
        let (high, low) = (self.rate >> 16, i64::from(self.rate as u16));
        for v in &mut self.now {
            let (h, l) = (i64::from(*v >> 16), i64::from(*v as u16));
            *v = whole((l * low >> 16) + h * low + l * i64::from(high) + (h * i64::from(high) << 16));
        }
        self.hold();
    }

    /// Not beyond the target. (Upwards both count without a sign. The lower half stays as it is.)
    fn hold(&mut self) {
        for v in &mut self.now {
            let high = (*v >> 16) as i16;
            let held = if self.rate >> 16 > 0 { (high as u16).min(self.target as u16) as i16 } else { high.max(self.target) };
            *v = i32::from(held) << 16 | *v & 0xFFFF;
        }
    }

    fn held(mut self) -> Ramp {
        self.hold();
        self
    }

    fn volume(&self) -> Row {
        self.now.map(|v| (v >> 16) as i16)
    }

    fn low(&self) -> Row {
        self.now.map(|v| v as i16)
    }

    fn load(high: Row, low: Row, target: i16, rate: i32) -> Ramp {
        Ramp { now: std::array::from_fn(|k| i32::from(high[k]) << 16 | i32::from(low[k] as u16)), target, rate }
    }
}

/// The two halves of a number of up to 48 bits, each at the end of its range if it is beyond 32.
fn halves(x: i64) -> (u16, i16) {
    let low = match x {
        _ if x < i64::from(i32::MIN) => 0,
        _ if x > i64::from(i32::MAX) => 0xFFFF,
        _ => x as u16,
    };
    (low, (x >> 16).clamp(-0x8000, 0x7FFF) as i16)
}

fn whole(x: i64) -> i32 {
    let (low, high) = halves(x);
    i32::from(high) << 16 | i32::from(low)
}

impl Mixer {
    /// A task of the sound's: `task` is its record (`OSTask`).
    pub fn run(&mut self, words: &mut [u32], task: &[u32; 16]) {
        // (The microcode's own data go there, and some of the ROM behind them: a list doesn't look at what it hasn't put there.)
        self.data[..0x800].fill(0);
        let from = (task[LIST] & 0xFF_FFFF) as usize / 4;
        for k in 0..task[LENGTH] as usize / 8 {
            let Some(&[a, b]) = words.get(from + 2 * k..from + 2 * k + 2).and_then(|c| <&[u32; 2]>::try_from(c).ok()) else { return };
            self.command(words, a, b);
        }
    }

    pub fn command(&mut self, words: &mut [u32], a: u32, b: u32) {
        let flags = a >> 16 & 0xFF;
        let place = |x: u32| (x as u16).wrapping_add(BUFFERS);
        match a >> 24 {
            1 => self.unpack(words, flags, b),
            2 => {
                for k in 0..(b & 0xFFFF).div_ceil(16) * 16 {
                    self.data[(a as usize + usize::from(BUFFERS) + k as usize) & 0xFFF] = 0;
                }
            }
            3 => self.envelope(words, flags, b),
            4 | 6 => {
                let count = self.set(at::COUNT) as u16;
                if count != 0 {
                    let (ram, own) = (self.address(b), self.place(if a >> 24 == 4 { at::IN } else { at::OUT }));
                    dma(words, ram, &mut self.data, own as u32, count.into(), a >> 24 == 6);
                }
            }
            5 => self.resample(words, flags, a as u16, b),
            7 => self.put_word(SEGMENTS + (b >> 24) as usize * 4, b & 0xFF_FFFF),
            8 => {
                let places = if flags & AUX == 0 { [at::IN, at::OUT, at::COUNT] } else { [at::OUT_RIGHT, at::ECHO_LEFT, at::ECHO_RIGHT] };
                let last = if flags & AUX == 0 { b as u16 } else { place(b) };
                for (p, v) in places.into_iter().zip([place(a), place(b >> 16), last]) {
                    self.put(SET + p, v as i16);
                }
            }
            9 => {
                let side = flags & LEFT != 0;
                if flags & AUX != 0 {
                    self.put(SET + at::DRY, a as i16);
                    self.put(SET + at::WET, b as i16);
                } else if flags & VOLUME != 0 {
                    self.put(SET + if side { at::LEFT } else { at::RIGHT }, a as i16);
                } else {
                    self.put(SET + if side { at::TARGET_LEFT } else { at::TARGET_RIGHT }, a as i16);
                    let rate = if side { at::RATE_LEFT } else { at::RATE_RIGHT };
                    self.put(SET + rate, (b >> 16) as i16);
                    self.put(SET + rate + 2, b as i16);
                }
            }
            10 => {
                let (from, to) = (usize::from(place(a)), usize::from(place(b >> 16)));
                for k in 0..(b & 0xFFFF).div_ceil(16) as usize {
                    let (one, two) = (self.row(from + 16 * k), to + 16 * k);
                    self.put_row(two, one);
                }
            }
            11 => {
                let ram = self.address(b);
                dma(words, ram, &mut self.data, BOOK as u32, a & 0xFFFF, false);
            }
            12 => self.mix(a as i16, usize::from(place(b >> 16)), usize::from(place(b))),
            13 => self.interleave(usize::from(place(b >> 16)), usize::from(place(b))),
            14 => self.one_pole(words, flags, a as i16, b),
            15 => {
                let ram = self.address(b);
                self.put_word(SET + at::LOOP, ram);
            }
            // (0: nothing; there are no more.)
            _ => {}
        }
    }

    fn get(&self, a: usize) -> i16 {
        i16::from_be_bytes([self.data[a & 0xFFF], self.data[(a + 1) & 0xFFF]])
    }

    fn put(&mut self, a: usize, v: i16) {
        let [x, y] = v.to_be_bytes();
        (self.data[a & 0xFFF], self.data[(a + 1) & 0xFFF]) = (x, y);
    }

    fn word(&self, a: usize) -> u32 {
        u32::from(self.get(a) as u16) << 16 | u32::from(self.get(a + 2) as u16)
    }

    fn put_word(&mut self, a: usize, v: u32) {
        self.put(a, (v >> 16) as i16);
        self.put(a + 2, v as i16);
    }

    fn row(&self, a: usize) -> Row {
        std::array::from_fn(|k| self.get(a + 2 * k))
    }

    fn put_row(&mut self, a: usize, r: Row) {
        for (k, v) in r.into_iter().enumerate() {
            self.put(a + 2 * k, v);
        }
    }

    fn set(&self, what: usize) -> i16 {
        self.get(SET + what)
    }

    fn place(&self, what: usize) -> usize {
        usize::from(self.set(what) as u16)
    }

    /// A command's address: its top byte says from which segment on.
    fn address(&self, b: u32) -> u32 {
        (b & 0xFF_FFFF).wrapping_add(self.word(SEGMENTS + (b >> 24) as usize * 4))
    }

    /// `A_ADPCM`: frames of 9 bytes to 16 samples each. The last 16 are kept, and lie before the new ones.
    fn unpack(&mut self, words: &mut [u32], flags: u32, b: u32) {
        let state = self.address(b);
        let (mut from, mut to, count) = (self.place(at::IN), self.place(at::OUT), self.place(at::COUNT));
        self.data_fill(to, 32);
        if flags & INIT == 0 {
            let before = if flags & LOOP != 0 { self.word(SET + at::LOOP) } else { state };
            dma(words, before, &mut self.data, to as u32, 32, false);
        }
        let mut last = self.row(to + 16);
        to += 32;
        // (A frame is read before the one before it is written.)
        let read = |m: &Mixer, at: usize| -> [u8; 9] { std::array::from_fn(|k| m.data[(at + k) & 0xFFF]) };
        let mut frame = read(self, from);
        for _ in 0..count.div_ceil(32) {
            let (scale, book) = (u32::from(frame[0] >> 4).min(12), BOOK + 32 * usize::from(frame[0] & 0xF));
            let factors = [self.row(book), self.row(book + 16)].map(|r| r.map(i32::from));
            let mut out = [[0; 8]; 2];
            for (half, out) in out.iter_mut().enumerate() {
                let step: [i32; 8] = std::array::from_fn(|k| {
                    let two = frame[1 + 4 * half + k / 2];
                    let four = if k % 2 == 0 { two & 0xF0 } else { two << 4 };
                    i32::from(four as i8 >> 4) << scale
                });
                *out = std::array::from_fn(|k| {
                    let mut sum = factors[0][k].wrapping_mul(last[6].into()).wrapping_add(factors[1][k].wrapping_mul(last[7].into())).wrapping_add(step[k] << 11);
                    for j in 0..k {
                        sum = sum.wrapping_add(factors[1][k - 1 - j].wrapping_mul(step[j]));
                    }
                    s16(sum >> 11)
                });
                last = *out;
            }
            from += 9;
            frame = read(self, from);
            self.put_row(to, out[0]);
            self.put_row(to + 16, out[1]);
            to += 32;
        }
        dma(words, state, &mut self.data, to as u32 - 32, 32, true);
    }

    fn data_fill(&mut self, a: usize, n: usize) {
        (0..n).for_each(|k| self.data[(a + k) & 0xFFF] = 0);
    }

    /// `A_RESAMPLE`: samples at another pitch (`pitch`: 0x8000 as they are), each of four with the factors of [`filter`]. Kept: the
    /// four at which it goes on, how far it is between two, and as many before a multiple of 16 bytes as there are to read again.
    fn resample(&mut self, words: &mut [u32], flags: u32, pitch: u16, b: u32) {
        let state = self.address(b);
        let (begin, mut to, count) = (self.set(at::IN), self.place(at::OUT), self.set(at::COUNT));
        let mut from = begin as usize & 0xFFFF;
        if flags & INIT == 0 {
            dma(words, state, &mut self.data, STATE as u32, 32, false);
        } else {
            self.data_fill(STATE, 10);
        }
        if flags & LOOP != 0 {
            let again = self.row(STATE + 16);
            self.put_row(from.wrapping_sub(16), again);
            from = from.wrapping_sub(self.get(STATE + 10) as usize);
        }
        from = from.wrapping_sub(8) & 0xFFFF;
        for k in 0..4 {
            self.put(from + 2 * k, self.get(STATE + 2 * k));
        }
        let table = filter();
        let mut at = u32::from(self.get(STATE + 8) as u16);
        // (At least once, also with nothing to do.)
        for _ in 0..(count.max(1) as usize).div_ceil(16) {
            let out = std::array::from_fn(|k| {
                let here = at.wrapping_add(2 * k as u32 * u32::from(pitch));
                let (first, factors) = (from.wrapping_add(2 * (here as i32 >> 16) as usize), &table[(here >> 10 & 63) as usize]);
                let p: [i32; 4] = std::array::from_fn(|j| part(self.get(first.wrapping_add(2 * j)), factors[j]).into());
                s16(i32::from(s16(p[0] + p[1])) + i32::from(s16(p[2] + p[3])))
            });
            self.put_row(to, out);
            to += 16;
            at = at.wrapping_add(16 * u32::from(pitch));
        }
        let mut next = from.wrapping_add(2 * (at >> 16) as usize);
        self.put(STATE + 8, at as i16);
        for k in 0..4 {
            self.put(STATE + 2 * k, self.get(next.wrapping_add(2 * k)));
        }
        next = next.wrapping_add(8);
        let over = next.wrapping_sub(begin as usize) & 15;
        next = next.wrapping_sub(over);
        self.put(STATE + 10, if over == 0 { 0 } else { 16 - over as i16 });
        let again = self.row(next);
        self.put_row(STATE + 16, again);
        dma(words, state, &mut self.data, STATE as u32, 32, true);
    }

    /// `A_ENVMIXER`: a voice into the four sums (heard left and right, echo left and right), as loud as its ramps say.
    fn envelope(&mut self, words: &mut [u32], flags: u32, b: u32) {
        let state = self.address(b);
        let (mut from, mut left, mut right) = (self.place(at::IN), self.place(at::OUT), self.place(at::OUT_RIGHT));
        let mut echo = [self.place(at::ECHO_LEFT), self.place(at::ECHO_RIGHT)];
        let mut step = 16;
        if flags & AUX == 0 {
            // (Without an echo it goes where nobody looks.)
            (echo, step) = ([STATE + 0x50; 2], 0);
        }
        let mut count = i32::from(self.set(at::COUNT));
        if flags & INIT == 0 {
            dma(words, state, &mut self.data, STATE as u32, 80, false);
        } else {
            let set = self.row(SET + at::LOOP);
            self.put_row(STATE + 0x40, set);
        }
        let set = self.row(STATE + 0x40);
        let rate = |k: usize| i32::from(set[k]) << 16 | i32::from(set[k + 1] as u16);
        let gains = [set[6], set[7]];
        let mut ramps = if flags & INIT != 0 {
            [Ramp::begin(self.set(at::LEFT), set[0], rate(1)), Ramp::begin(self.set(at::RIGHT), set[3], rate(4))]
        } else {
            let mut r = [(0, 0, 1), (0x20, 3, 4)].map(|(k, target, by)| Ramp::load(self.row(STATE + k), self.row(STATE + k + 16), set[target], rate(by)));
            r.iter_mut().for_each(Ramp::step);
            r
        };
        // (A new voice does its first eight samples before the count is looked at.)
        let mut first = flags & INIT != 0;
        loop {
            let (voice, volumes) = (self.row(from), [ramps[0].volume(), ramps[1].volume()]);
            for (side, dry) in [left, right].into_iter().enumerate() {
                let volume = volumes[side];
                let sums = [self.row(dry), self.row(echo[side])];
                for ((sum, to), gain) in sums.into_iter().zip([dry, echo[side]]).zip(gains) {
                    self.put_row(to, std::array::from_fn(|k| add(sum[k], voice[k], part(volume[k], gain))));
                }
            }
            count -= 16;
            (from, left, right) = (from + 16, left + 16, right + 16);
            echo = echo.map(|e| e + step);
            if count <= 0 && !first {
                break;
            }
            first = false;
            ramps.iter_mut().for_each(Ramp::step);
        }
        for (k, r) in ramps.iter().enumerate() {
            self.put_row(STATE + 0x20 * k, r.volume());
            self.put_row(STATE + 0x20 * k + 16, r.low());
        }
        dma(words, state, &mut self.data, STATE as u32, 80, true);
    }

    /// `A_MIXER`: one buffer into another.
    fn mix(&mut self, gain: i16, mut from: usize, mut to: usize) {
        for _ in 0..self.place(at::COUNT).div_ceil(32) * 2 {
            let (sum, new) = (self.row(to), self.row(from));
            self.put_row(to, std::array::from_fn(|k| add(sum[k], new[k], gain)));
            (from, to) = (from + 16, to + 16);
        }
    }

    /// `A_INTERLEAVE`: left and right by turns.
    fn interleave(&mut self, mut left: usize, mut right: usize) {
        let mut to = self.place(at::OUT);
        for _ in 0..self.place(at::COUNT).div_ceil(16) {
            let (l, r) = (self.row(left), self.row(right));
            for half in 0..2 {
                self.put_row(to + 16 * half, std::array::from_fn(|k| if k % 2 == 0 { l[4 * half + k / 2] } else { r[4 * half + k / 2] }));
            }
            (left, right, to) = (left + 16, right + 16, to + 32);
        }
    }

    /// `A_POLEF`: a filter with two factors for what came out before (the echo's low pass).
    fn one_pole(&mut self, words: &mut [u32], flags: u32, gain: i16, b: u32) {
        let count = self.place(at::COUNT);
        if count == 0 {
            return;
        }
        let state = self.address(b);
        let (mut from, mut to) = (self.place(at::IN), self.place(at::OUT));
        // QUIRK: of the eight bytes it goes on from only the first four are cleared; it uses the others.
        self.data_fill(STATE, 4);
        if flags & INIT == 0 {
            dma(words, state, &mut self.data, STATE as u32, 8, false);
        }
        let (one, two) = (self.row(BOOK), self.row(BOOK + 16));
        let scaled: Row = two.map(|f| (i32::from(f).wrapping_mul(i32::from((gain << 2) as u16)) >> 16) as i16);
        self.put_row(BOOK + 16, scaled);
        let mut last = [self.get(STATE + 4), self.get(STATE + 6)];
        for _ in 0..count.div_ceil(16) {
            let new = self.row(from);
            let out: Row = std::array::from_fn(|k| {
                let product = |a: i16, b: i16| i32::from(a) * i32::from(b);
                let mut sum = product(one[k], last[0]).wrapping_add(product(two[k], last[1])).wrapping_add(product(new[k], gain));
                for j in 0..k {
                    sum = sum.wrapping_add(product(scaled[k - 1 - j], new[j]));
                }
                s16(sum >> 14)
            });
            self.put_row(to, out);
            last = [out[6], out[7]];
            (from, to) = (from + 16, to + 16);
        }
        dma(words, state, &mut self.data, to as u32 - 8, 8, true);
    }
}
