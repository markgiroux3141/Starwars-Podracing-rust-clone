//! RDRAM as the chips see it: addresses from 0, words in the computer's own order (as [`n64mem`] keeps them), smaller
//! things found in them as on the console.

/// Reading past the end gives 0, as the console has nothing there.
#[derive(Clone, Copy)]
pub struct Ram<'a>(&'a [u32]);

impl<'a> Ram<'a> {
    pub fn new(words: &'a [u32]) -> Self {
        Ram(words)
    }

    pub fn u32(&self, a: u32) -> u32 {
        self.0.get((a & 0xFF_FFFF) as usize / 4).copied().unwrap_or(0)
    }

    pub fn u16(&self, a: u32) -> u16 {
        (self.u32(a) >> (16 - 8 * (a & 2))) as u16
    }

    pub fn i16(&self, a: u32) -> i16 {
        self.u16(a) as i16
    }

    pub fn u8(&self, a: u32) -> u8 {
        (self.u32(a) >> (24 - 8 * (a & 3))) as u8
    }
}
