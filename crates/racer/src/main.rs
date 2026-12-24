//! The game as a program of its own, without a window yet: starts from the ROM, runs so many pictures, says how far
//! it came.
//!
//!     racer [--rom baserom.z64] [--pictures N] [--every N] [--watch ADDRESS,...] [--dump FILE]
//!
//! `--watch` shows words of RDRAM (hexadecimal addresses) after every so many pictures. `--dump` writes RDRAM (8 MB, as the console has it) at the end; it has data of the ROM in it, so it belongs in `dumps/`.

use std::ffi::{c_char, CStr};
use std::sync::Arc;

use game::recomp::{RecompContext, RecompFn};
use runtime::{hooks, Code, Machine, Setup};

/// Which page of the menus is there (`func_800469B4`).
const PAGE: u32 = 0x8011_8EF8;

/// The symbols the ports call each other by.
#[allow(non_snake_case)]
mod symbols {
    use super::{RecompContext, RecompFn};
    include!(concat!(env!("OUT_DIR"), "/symbols.rs"));
}

fn function(vram: u32) -> Option<RecompFn> {
    symbols::FUNCTIONS.iter().find(|f| f.0 == vram).map(|f| f.1)
}

// The hooks of `game::imports::runtime`.

#[no_mangle]
unsafe extern "C" fn pause_self(_rdram: *mut u8) {
    hooks::pause()
}

#[no_mangle]
unsafe extern "C" fn switch_error(func: *const c_char, vram: u32, jtbl: u32) {
    hooks::fail(format!("{}: the jump at {vram:#x} by the table at {jtbl:#x} has no such case", CStr::from_ptr(func).to_string_lossy()))
}

#[no_mangle]
unsafe extern "C" fn do_break(vram: u32) {
    hooks::fail(format!("break at {vram:#x} (a division by 0)"))
}

#[no_mangle]
unsafe extern "C" fn get_function(vram: i32) -> Option<RecompFn> {
    let f = function(vram as u32);
    if f.is_none() {
        hooks::fail(format!("a call to {vram:#x}, where there is no function"));
    }
    f
}

#[no_mangle]
unsafe extern "C" fn cop0_status_read(ctx: *mut RecompContext) -> u64 {
    (*ctx).status_reg as i32 as i64 as u64
}

#[no_mangle]
unsafe extern "C" fn cop0_status_write(ctx: *mut RecompContext, value: u64) {
    (*ctx).status_reg = value as u32;
    hooks::status_written(ctx);
}

#[no_mangle]
unsafe extern "C" fn io_read(vaddr: u32) -> u32 {
    hooks::io_read(vaddr)
}

#[no_mangle]
unsafe extern "C" fn io_write(_rdram: *mut u8, vaddr: u32, value: u32) {
    hooks::io_write(vaddr, value)
}

fn main() {
    let (mut rom, mut pictures, mut every, mut dump) = ("baserom.z64".to_string(), 600u64, 60u64, None);
    let mut watch: Vec<u32> = vec![PAGE];
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        let mut value = || args.next().unwrap_or_else(|| panic!("{a} needs a value"));
        match a.as_str() {
            "--rom" => rom = value(),
            "--pictures" => pictures = value().parse().expect("a number"),
            "--every" => every = value().parse().expect("a number"),
            "--watch" => watch.extend(value().split(',').map(|a| u32::from_str_radix(a.trim_start_matches("0x"), 16).expect("a hexadecimal address"))),
            "--dump" => dump = Some(value()),
            _ => panic!("unknown argument {a}"),
        }
    }
    let bytes: Arc<[u8]> = std::fs::read(&rom).unwrap_or_else(|e| panic!("{rom}: {e}")).into();
    assert_eq!(bytes.get(..4), Some(&[0x80, 0x37, 0x12, 0x40][..]), "{rom} is no ROM in the order the console reads it (z64)");
    let code = Code { function, around: Arc::new(|run| run()) };
    // (A cartridge fresh from the shop: its EEPROM is all ones.)
    let machine = Machine::new(Setup { rom: bytes, eeprom: vec![0xFF; 0x200] }, code);
    let mut done = 0;
    let started = std::time::Instant::now();
    let mut failed = None;
    while done < pictures && failed.is_none() {
        let n = every.min(pictures - done);
        failed = machine.run(n).err();
        done += n;
        machine.look(|r, d| {
            let words = r.as_words();
            let word = |a: u32| words[(a as usize - 0x8000_0000) / 4];
            let threads: Vec<String> = threads(&word).into_iter().map(|(id, state, queue)| format!("{id}:{state}@{queue:x}")).collect();
            println!("picture {:5}  {:6.2} s of the console's, {:5.2} s of ours  {:?}  {}  threads {}", d.pictures, d.now as f64 / runtime::SECOND as f64, started.elapsed().as_secs_f64(), d.tasks, watch.iter().map(|&a| format!("[{a:x}] {:x}", word(a))).collect::<Vec<_>>().join(" "), threads.join(" "));
        });
    }
    println!("memory {:016x}", machine.sum());
    if let Some(file) = dump {
        machine.look(|r, _| {
            let bytes: Vec<u8> = r.as_words().iter().flat_map(|w| w.to_be_bytes()).collect();
            std::fs::write(&file, bytes).unwrap_or_else(|e| panic!("{file}: {e}"));
        });
    }
    if let Some(why) = failed {
        eprintln!("stopped: {why}");
        std::process::exit(1);
    }
    // (The game's threads wait for ever.)
    std::process::exit(0);
}

/// The threads there are: number, state, the queue each waits in.
fn threads(word: &dyn Fn(u32) -> u32) -> Vec<(u32, u32, u32)> {
    let mut out = vec![];
    let mut t = word(0x800A_7BBC);
    while (0x8000_0000..0x8080_0000).contains(&t) && t != 0x800A_7BB0 && out.len() < 16 {
        out.push((word(t + 0x14), word(t + 0x10) >> 16, word(t + 8)));
        t = word(t + 0xC);
    }
    out
}
