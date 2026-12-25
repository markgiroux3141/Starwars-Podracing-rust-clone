//! The console's sound chip, in software. Nothing in here is the game's: the game makes a list of commands for each twentieth of a
//! second (libaudio, ported in `game::libultra`), and this is what the RSP does with it.
//!
//! * [`mixer`] goes through a list: samples unpacked, brought to their pitch, their loudness and side, and added up. Out comes a buffer
//!   of samples in RDRAM, as the chip leaves it.
//! * [`stream`] brings those buffers to the pace of a loudspeaker of today's.
//! * [`chip`] is the RSP itself, an instruction at a time. The game doesn't use it: the tests run the console's own microcode on it, out of
//!   the user's ROM, and the mixer has to do the same to the bit.
//!
//! Written from what is documented of the hardware and from the microcode's instructions, not from another emulator's code.

pub mod chip;
pub mod mixer;
pub mod stream;

/// Between RDRAM (words in the computer's own order) and the RSP's memory (bytes in the console's): both ends a multiple of 8, and
/// so is the length, made larger if it isn't.
fn dma(words: &mut [u32], ram: u32, own: &mut [u8; 0x1000], at: u32, bytes: u32, to_ram: bool) {
    let (ram, at) = ((ram & 0xFF_FFF8) as usize / 4, at & 0xFF8);
    for k in 0..((bytes.max(1) - 1 | 7) + 1) as usize / 4 {
        let o = (at as usize + 4 * k) & 0xFFC;
        if to_ram {
            if let Some(w) = words.get_mut(ram + k) {
                *w = u32::from_be_bytes(own[o..o + 4].try_into().unwrap());
            }
        } else {
            own[o..o + 4].copy_from_slice(&words.get(ram + k).copied().unwrap_or(0).to_be_bytes());
        }
    }
}
