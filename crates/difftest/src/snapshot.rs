//! RDRAM as the game has it, from Project64 save states in `snapshots/` (gitignored: they hold the game's code and
//! data, and stay on the computer they were made on; NOTES.md, "Snapshots"). A test without them has nothing to look at
//! and says so.
//!
//! A save (`<name>.pj.zip`, Project64 3.0.1) is a zip whose first member has, little-endian: at `0x4C` the PC, at `0x50`
//! the 32 GPRs (64 bits each, the upper halves not kept up), at `0x75C` the 8 MB of RDRAM as words, which is how
//! [`n64mem::Rdram`] has them.

use crate::hw::put_message;
use crate::State;
use std::io::Read;
use std::path::PathBuf;

/// The moments there are.
pub const NAMES: [&str; 7] = ["title", "menu_pod_select", "race_start", "race_mid", "race_crash", "race_boost", "race_finish"];

const MAGIC: [u8; 4] = 0x23D8_A6C8u32.to_le_bytes();
const REGISTERS: usize = 0x50;
const MEMORY: usize = 0x75C;

/// (`SNAPSHOT_DIR` for a copy of the sources, which has none: tools/mutswitch.py.)
fn path(name: &str) -> PathBuf {
    let dir = std::env::var_os("SNAPSHOT_DIR").map_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../snapshots"), PathBuf::from);
    dir.join(format!("{name}.pj.zip"))
}

/// libultra's `__osThreadTail`, the end of every list of threads; the head of the list of all threads and the one running.
const NO_THREAD: u32 = 0x800A_7BB0;
const ALL_THREADS: u32 = 0x800A_7BBC;
const RUNNING: u32 = 0x800A_7BC0;
/// The main thread (func_8002F550 makes it, func_8002F750 is what it does).
pub const MAIN_THREAD: u32 = 0x800D_7A00;

/// Where the RSP's (1) and RDP's (2) being done with a task is told, and whether the picture's task runs.
pub const RSP_QUEUE: u32 = 0x800D_7420;
const PICTURE_RUNS: u32 = 0x800A_2674;
/// Where the serial interface's transfers are told: the controllers', which the last frame asked for.
pub const PAD_QUEUE: u32 = 0x800D_9C28;

/// Where the video interface tells that a picture is through.
pub const PICTURE_QUEUE: u32 = 0x800D_9C10;

/// Leaves the main thread alone in the machine, running, and what the hardware was busy with done. (The other threads no
/// longer wait for messages: whoever sends one would have to start them, which [`crate::mq`] refuses.)
pub fn main_thread_alone(s: &mut State) {
    let mut m = s.rdram.mem();
    let mut t = m.read_u32(ALL_THREADS);
    while t != NO_THREAD && t != 0 {
        let (next, list, state) = (m.read_u32(t + 0xC), m.read_u32(t + 8), m.read_u16(t + 0x10));
        if state == 8 && list != 0 {
            m.write_u32(list, NO_THREAD);
        }
        t = if m.read_u32(t + 4) as i32 == -1 { NO_THREAD } else { next };
    }
    m.write_u32(RUNNING, MAIN_THREAD);
    if m.read_u32(PICTURE_RUNS) != 0 {
        (put_message(&mut m, RSP_QUEUE, 1), put_message(&mut m, RSP_QUEUE, 2));
    }
    if m.read_u32(PAD_QUEUE + 8) == 0 {
        put_message(&mut m, PAD_QUEUE, 0);
    }
}

/// The picture's interrupt: what is to be shown next is shown (libultra's `__osViCurr` and `__osViNext`, their contexts'
/// framebuffer).
pub fn picture_shown(s: &mut State) {
    let mut m = s.rdram.mem();
    let [shown, next] = [0x800A_7F50, 0x800A_7F54].map(|a| m.read_u32(a));
    let framebuffer = m.read_u32(next + 4);
    m.write_u32(shown + 4, framebuffer);
}

/// The machine at that moment: RDRAM and the GPRs (of whichever thread ran). `None`, and a line that says so, if the save
/// isn't there.
pub fn load(name: &str) -> Option<State> {
    let path = path(name);
    let Ok(zip) = std::fs::read(&path) else {
        eprintln!("SKIPPED: no {}", path.display());
        return None;
    };
    // The first member: its header, then deflated data that says itself where it ends.
    let half = |at: usize| usize::from(u16::from_le_bytes([zip[at], zip[at + 1]]));
    assert!(zip.starts_with(b"PK\x03\x04") && half(8) == 8, "{}: not a zip as Project64 makes them", path.display());
    let mut save = vec![];
    flate2::read::DeflateDecoder::new(&zip[30 + half(26) + half(28)..]).read_to_end(&mut save).unwrap();
    assert!(save.starts_with(&MAGIC) && save.len() > MEMORY + n64mem::RDRAM_SIZE, "{}: not a save of 8 MB", path.display());
    let word = |at: usize| u32::from_le_bytes(save[at..at + 4].try_into().unwrap());
    let mut s = State::new();
    for (k, w) in s.rdram.as_words_mut().iter_mut().enumerate() {
        *w = word(MEMORY + 4 * k);
    }
    s.rdram.freeze();
    for k in 1..32 {
        s.ctx.gpr[k] = word(REGISTERS + 8 * k) as i32 as i64 as u64;
    }
    Some(s)
}
