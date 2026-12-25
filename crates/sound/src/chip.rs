//! The RSP, an instruction at a time: enough of it for the microcode of the sound (what that doesn't use stops the run).
//!
//! It is only here to compare with: the microcode is Nintendo's, comes out of the user's ROM and is nowhere in this program.

use crate::dma;

/// `OSTask`'s place in the data memory.
const TASK: usize = 0xFC0;

pub struct Chip {
    pub data: [u8; 0x1000],
    code: [u8; 0x1000],
    r: [u32; 32],
    v: [[u16; 8]; 32],
    /// The accumulators, of 48 bits, kept sign-extended.
    acc: [i64; 8],
    /// `VCO`: carry and "not equal"; `VCC`: compare and clip; `VCE`.
    carry: [bool; 8],
    unlike: [bool; 8],
    compare: [bool; 8],
    clip: [bool; 8],
    extension: [bool; 8],
    /// The DMA's two addresses.
    own: u32,
    ram: u32,
}

impl Default for Chip {
    fn default() -> Self {
        let no = [false; 8];
        Chip { data: [0; 0x1000], code: [0; 0x1000], r: [0; 32], v: [[0; 8]; 32], acc: [0; 8], carry: no, unlike: no, compare: no, clip: no, extension: no, own: 0, ram: 0 }
    }
}

fn wrap(a: i64) -> i64 {
    a << 16 >> 16
}

fn high(a: i64) -> u16 {
    (a >> 16).clamp(-0x8000, 0x7FFF) as u16
}

/// The low half, or an end of its range if the accumulator is beyond 32 bits.
fn low(a: i64) -> u16 {
    if a < i64::from(i32::MIN) {
        0
    } else if a > i64::from(i32::MAX) {
        0xFFFF
    } else {
        a as u16
    }
}

fn saturated(x: i32) -> u16 {
    x.clamp(-0x8000, 0x7FFF) as u16
}

/// Which lane the second operand of an instruction is taken from.
fn lane(e: usize, k: usize) -> usize {
    match e {
        0 | 1 => k,
        2 | 3 => k & !1 | e & 1,
        4..=7 => k & !3 | e & 3,
        _ => e & 7,
    }
}

impl Chip {
    /// A task, as `osSpTaskLoad` and `osSpTaskStartGo` give it to the chip: its record, and the boot code at the start of the code
    /// memory. How many instructions it took.
    pub fn run(&mut self, words: &mut [u32], task: &[u32; 16]) -> u64 {
        for (k, w) in task.iter().enumerate() {
            self.data[TASK + 4 * k..TASK + 4 * k + 4].copy_from_slice(&w.to_be_bytes());
        }
        dma(words, task[2], &mut self.code, 0, task[3], false);
        let (mut pc, mut next) = (0u32, 4u32);
        for n in 0..50_000_000 {
            let i = u32::from_be_bytes(self.code[pc as usize..pc as usize + 4].try_into().unwrap());
            let after = self.step(words, i, next);
            self.r[0] = 0;
            let Some(after) = after else { return n };
            (pc, next) = (next & 0xFFC, after & 0xFFC);
        }
        panic!("the chip doesn't come to an end");
    }

    fn byte(&mut self, a: u32) -> &mut u8 {
        &mut self.data[a as usize & 0xFFF]
    }

    fn read(&mut self, a: u32, n: u32) -> u32 {
        (0..n).fold(0, |w, k| w << 8 | u32::from(*self.byte(a.wrapping_add(k))))
    }

    fn write(&mut self, a: u32, n: u32, v: u32) {
        (0..n).for_each(|k| *self.byte(a.wrapping_add(k)) = (v >> (8 * (n - 1 - k))) as u8);
    }

    /// Carries out `i`; `next` is what comes after it. What comes after that, None: the end.
    fn step(&mut self, words: &mut [u32], i: u32, next: u32) -> Option<u32> {
        let (s, t, d) = ((i >> 21 & 31) as usize, (i >> 16 & 31) as usize, (i >> 11 & 31) as usize);
        let (a, b) = (self.r[s], self.r[t]);
        let (small, signed) = (i & 0xFFFF, i as i16 as i32 as u32);
        let on = next + 4;
        let branch = |taken: bool| Some(if taken { next.wrapping_add(signed << 2) } else { on });
        let address = a.wrapping_add(signed);
        match i >> 26 {
            0 => {
                let by = i >> 6 & 31;
                self.r[d] = match i & 63 {
                    0 => b << by,
                    2 => b >> by,
                    3 => (b as i32 >> by) as u32,
                    4 => b << (a & 31),
                    6 => b >> (a & 31),
                    7 => (b as i32 >> (a & 31)) as u32,
                    8 => return Some(a),
                    13 => return None,
                    0x20 | 0x21 => a.wrapping_add(b),
                    0x22 | 0x23 => a.wrapping_sub(b),
                    0x24 => a & b,
                    0x25 => a | b,
                    0x26 => a ^ b,
                    0x27 => !(a | b),
                    0x2A => u32::from((a as i32) < b as i32),
                    0x2B => u32::from(a < b),
                    f => panic!("the chip's instruction {i:08x} (special {f:#x})"),
                };
            }
            1 => match t {
                0 => return branch((a as i32) < 0),
                1 => return branch(a as i32 >= 0),
                _ => panic!("the chip's instruction {i:08x}"),
            },
            op @ (2 | 3) => {
                if op == 3 {
                    self.r[31] = on & 0xFFF;
                }
                return Some(i << 2);
            }
            4 => return branch(a == b),
            5 => return branch(a != b),
            6 => return branch(a as i32 <= 0),
            7 => return branch(a as i32 > 0),
            8 | 9 => self.r[t] = address,
            10 => self.r[t] = u32::from((a as i32) < signed as i32),
            11 => self.r[t] = u32::from(a < signed),
            12 => self.r[t] = a & small,
            13 => self.r[t] = a | small,
            14 => self.r[t] = a ^ small,
            15 => self.r[t] = small << 16,
            16 if s == 0 => {
                // (The transfers are over at once, nobody else has the semaphore; bit 7 of the status: asked to give way.)
                self.r[t] = 0;
            }
            16 => match d {
                0 => self.own = b,
                1 => self.ram = b,
                2 | 3 => {
                    assert!(b >> 12 == 0, "a transfer in rows");
                    let memory = if self.own & 0x1000 != 0 { &mut self.code } else { &mut self.data };
                    dma(words, self.ram, memory, self.own, b + 1, d == 3);
                }
                _ => {}
            },
            18 if s >= 16 => self.vector(i),
            18 => {
                let at = (i >> 7 & 15) as usize;
                assert!(at % 2 == 0 && matches!(s, 0 | 4), "the chip's instruction {i:08x}");
                if s == 0 {
                    self.r[t] = self.v[d][at / 2] as i16 as i32 as u32;
                } else {
                    self.v[d][at / 2] = b as u16;
                }
            }
            32 => self.r[t] = self.read(address, 1) as i8 as i32 as u32,
            33 => self.r[t] = self.read(address, 2) as i16 as i32 as u32,
            35 => self.r[t] = self.read(address, 4),
            36 => self.r[t] = self.read(address, 1),
            37 => self.r[t] = self.read(address, 2),
            40 => self.write(address, 1, b),
            41 => self.write(address, 2, b),
            43 => self.write(address, 4, b),
            op @ (50 | 58) => self.transfer(i, op == 50),
            _ => panic!("the chip's instruction {i:08x}"),
        }
        Some(on)
    }

    /// Between a vector and the data memory.
    fn transfer(&mut self, i: u32, load: bool) {
        let (t, first, offset) = ((i >> 16 & 31) as usize, i >> 7 & 15, (i & 0x7F) << 25);
        let base = self.r[(i >> 21 & 31) as usize];
        let away = |by: u32| base.wrapping_add((offset as i32 >> 25 << by) as u32);
        // From where, to which byte of the vector, how many. A load stops at the vector's end, a store goes on at its beginning.
        let (from, to, n) = match i >> 11 & 31 {
            by @ 0..=3 => (away(by), first, 1 << by),
            4 => (away(4), first, 16 - (away(4) & 15)),
            5 => {
                let a = away(4);
                (a & !15, 16 - (a & 15) + first, (a & 15).saturating_sub(first))
            }
            _ => panic!("the chip's instruction {i:08x}"),
        };
        for k in 0..n {
            let at = to + k;
            let (lane, by) = ((at as usize & 15) / 2, 8 - 8 * (at & 1));
            if load {
                if at < 16 {
                    let b = u16::from(*self.byte(from.wrapping_add(k)));
                    self.v[t][lane] = self.v[t][lane] & !(0xFF << by) | b << by;
                }
            } else {
                *self.byte(from.wrapping_add(k)) = (self.v[t][lane] >> by) as u8;
            }
        }
    }

    fn vector(&mut self, i: u32) {
        let (e, t, s, d) = ((i >> 21 & 15) as usize, (i >> 16 & 31) as usize, (i >> 11 & 31) as usize, (i >> 6 & 31) as usize);
        let (a, all) = (self.v[s], self.v[t]);
        let b: [u16; 8] = std::array::from_fn(|k| all[lane(e, k)]);
        let f = i & 63;
        let mut out = [0; 8];
        for k in 0..8 {
            let (ua, ub) = (i64::from(a[k]), i64::from(b[k]));
            let (sa, sb) = (i64::from(a[k] as i16), i64::from(b[k] as i16));
            let was = self.acc[k];
            let mut set = |x: i64| {
                self.acc[k] = wrap(x);
                self.acc[k]
            };
            // (Only the lowest 16 bits.)
            let bits = |x: u16| was & !0xFFFF | i64::from(x);
            out[k] = match f {
                0 => high(set(sa * sb * 2 + 0x8000)),
                4 => set(ua * ub >> 16) as u16,
                5 => (set(sa * ub) >> 16) as u16,
                6 => set(ua * sb) as u16,
                7 => high(set(sa * sb << 16)),
                8 => high(set(was + sa * sb * 2)),
                12 => low(set(was + (ua * ub >> 16))),
                13 => high(set(was + sa * ub)),
                14 => low(set(was + ua * sb)),
                15 => high(set(was + (sa * sb << 16))),
                16 | 17 => {
                    let c = i32::from(self.carry[k]);
                    let x = if f == 16 { sa as i32 + sb as i32 + c } else { sa as i32 - sb as i32 - c };
                    set(bits(x as u16));
                    (self.carry[k], self.unlike[k]) = (false, false);
                    saturated(x)
                }
                21 => {
                    let x = a[k].wrapping_sub(b[k]);
                    set(bits(x));
                    (self.carry[k], self.unlike[k]) = (a[k] < b[k], x != 0);
                    x
                }
                29 => match e {
                    8 => (was >> 32) as u16,
                    9 => (was >> 16) as u16,
                    10 => was as u16,
                    _ => 0,
                },
                35 => {
                    // (VGE.)
                    self.compare[k] = sa > sb || sa == sb && !(self.carry[k] && self.unlike[k]);
                    let x = if self.compare[k] { a[k] } else { b[k] };
                    set(bits(x));
                    (self.clip[k], self.carry[k], self.unlike[k], self.extension[k]) = (false, false, false, false);
                    x
                }
                36 => {
                    // (VCL: between -b and b, for the lower half of numbers whose upper VCH has looked at.)
                    let x = if self.carry[k] {
                        if !self.unlike[k] {
                            let sum = u32::from(a[k]) + u32::from(b[k]);
                            let (none, over) = (sum as u16 == 0, sum > 0xFFFF);
                            self.compare[k] = if self.extension[k] { none || !over } else { none && !over };
                        }
                        if self.compare[k] { b[k].wrapping_neg() } else { a[k] }
                    } else {
                        if !self.unlike[k] {
                            self.clip[k] = a[k] >= b[k];
                        }
                        if self.clip[k] { b[k] } else { a[k] }
                    };
                    set(bits(x));
                    (self.carry[k], self.unlike[k], self.extension[k]) = (false, false, false);
                    x
                }
                40 | 44 => {
                    let x = if f == 40 { a[k] & b[k] } else { a[k] ^ b[k] };
                    set(bits(x));
                    x
                }
                _ => panic!("the chip's vector instruction {i:08x} ({f})"),
            };
        }
        self.v[d] = out;
    }
}
