//! The console's drawing chips, in software. Nothing in here is the game's: it is what the hardware (and Nintendo's
//! microcode F3DEX2 on it) does with a display list.
//!
//! * [`rsp`] walks a display list: matrices, vertices, lights, clipping. Out come the RDP's commands and triangles on
//!   the screen.
//! * [`rdp`] draws those: textures, combiner, blender, depth, coverage. It writes to RDRAM, as the chip does.
//! * [`vi`] makes the picture on the screen of a piece of RDRAM.
//!
//! Written from what is documented of the hardware, not from another renderer's code.

pub mod png;
pub mod ram;
pub mod rdp;
pub mod rsp;
pub mod vi;

use ram::Ram;

/// Draws the display list of a task.
pub struct Painter {
    pub rdp: rdp::Rdp,
}

impl Default for Painter {
    fn default() -> Self {
        Painter { rdp: rdp::Rdp::new() }
    }
}

impl Painter {
    /// `words`: RDRAM. `list`: the address of the display list (`OSTask`'s `data_ptr`).
    pub fn draw(&mut self, words: &mut [u32], list: u32) -> rsp::Counts {
        let out = rsp::run(&Ram::new(words), list);
        self.rdp.draw(words, &out.commands);
        out.counts
    }
}
