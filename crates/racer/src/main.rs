//! The game as a program of its own. In a window ([`window`]), or without one, as fast as it can, for so many pictures:
//!
//!     racer [ROM] [--assets assets] [--custom custom] [--save save/racer.eep]
//!     racer [ROM] [--assets assets] [--custom custom] --pictures N [--every N] [--watch ADDRESS,...] [--dump FILE] [--png DIRECTORY] [--press FROM-TO:BUTTONS[/EACH],...] [--reads FILE]
//!
//! Its data comes from the folder `assets`. If that isn't there, it is made first, of the user's ROM: the one named, or one that lies
//! in the working folder. From then on no ROM is needed. Files in the folder `custom` go before those of the same name in
//! `assets` (`assets::folder`). `--rom FILE` leaves both folders alone and plays from a ROM as it is.
//!
//! `--watch` shows words of RDRAM (hexadecimal addresses) after every so many pictures. `--dump` writes RDRAM (8 MB, as the console has it) at the end; it has data of the ROM in it, so it belongs in `dumps/`. `--png` draws, and
//! writes what the screen shows after every so many pictures (the game's pictures: also for `dumps/`). `--press` holds
//! buttons (hexadecimal, as the console sends them: 8000 is A, 1000 Start) from one picture to another, or with `/EACH` for four
//! pictures out of so many. `--reads` lists what was read of the cartridge: where and how many bytes, in order.

mod window;

use std::ffi::{c_char, CStr};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use game::recomp::{RecompContext, RecompFn};
use runtime::{hooks, Code, Machine, Pad, Setup};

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

/// The ROM in the file, checked and in the console's byte order.
fn read_rom(file: &Path) -> Result<Vec<u8>, String> {
    let data = std::fs::read(file).map_err(|e| format!("{}: {e}", file.display()))?;
    racer_rom::verify(data).map(|r| r.data).map_err(|e| format!("{}: {e}", file.display()))
}

/// The cartridge made of the files in `folder`, which are taken out of the user's ROM first if they aren't there.
fn from_folder(folder: &Path, custom: &Path, given: Option<PathBuf>) -> Result<Vec<u8>, String> {
    let text = |e: assets::Error| e.to_string();
    if !assets::folder::is_there(folder).map_err(text)? {
        let lies_here = || {
            let rom = |p: &PathBuf| p.extension().and_then(|e| e.to_str()).is_some_and(|e| ["z64", "v64", "n64"].contains(&e.to_ascii_lowercase().as_str()));
            let mut found: Vec<PathBuf> = std::fs::read_dir(".").into_iter().flatten().flatten().map(|e| e.path()).filter(rom).collect();
            found.sort();
            found.into_iter().next()
        };
        let file = given.or_else(lies_here).ok_or_else(|| {
            format!(
                "The game's data isn't here yet ({}). It is taken out of your own ROM of Star Wars Episode I: Racer (USA), once:\n\n    racer FILE.z64\n\nor put the ROM in this folder and start again.",
                folder.display()
            )
        })?;
        eprintln!("Taking the game's data out of {} into {} ...", file.display(), folder.display());
        assets::folder::extract(&read_rom(&file)?, folder).map_err(text)?;
        eprintln!("Done. The ROM isn't needed any more.");
    }
    assets::folder::cartridge(folder, custom.is_dir().then_some(custom)).map_err(text)
}

fn main() {
    let (mut rom, mut pictures, mut every, mut dump, mut png) = (None, None, 60u64, None, None);
    let (mut folder, mut custom, mut given) = (PathBuf::from("assets"), PathBuf::from("custom"), None);
    let mut reads: Option<String> = None;
    let mut presses: Vec<(u64, u64, u16, u64)> = vec![];
    let mut save = "save/racer.eep".to_string();
    let mut watch: Vec<u32> = vec![PAGE];
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        let mut value = || args.next().unwrap_or_else(|| panic!("{a} needs a value"));
        match a.as_str() {
            "--rom" => rom = Some(PathBuf::from(value())),
            "--assets" => folder = value().into(),
            "--custom" => custom = value().into(),
            "--save" => save = value(),
            "--pictures" => pictures = Some(value().parse::<u64>().expect("a number")),
            "--every" => every = value().parse().expect("a number"),
            "--watch" => watch.extend(value().split(',').map(|a| u32::from_str_radix(a.trim_start_matches("0x"), 16).expect("a hexadecimal address"))),
            "--dump" => dump = Some(value()),
            "--png" => png = Some(value()),
            "--reads" => reads = Some(value()),
            "--press" => presses.extend(value().split(',').map(|p| press(p).unwrap_or_else(|| panic!("--press {p}: not FROM-TO:BUTTONS[/EACH]")))),
            _ if a.starts_with('-') => panic!("unknown argument {a}"),
            _ => given = Some(PathBuf::from(&a)),
        }
    }
    let bytes = match rom {
        Some(f) => read_rom(&f),
        None => from_folder(&folder, &custom, given),
    };
    let bytes: Arc<[u8]> = bytes.unwrap_or_else(|e| {
        eprintln!("{e}");
        std::process::exit(1)
    }).into();
    let code = Code { function, around: Arc::new(|run| run()) };
    // (A cartridge fresh from the shop: its EEPROM is all ones.)
    let fresh = vec![0xFF; 0x200];
    let Some(pictures) = pictures else {
        let eeprom = std::fs::read(&save).ok().filter(|e| e.len() == fresh.len()).unwrap_or(fresh);
        window::run(Machine::new(Setup { rom: bytes, eeprom }, code), save.into())
    };
    let machine = Machine::new(Setup { rom: bytes, eeprom: fresh }, code);
    let painter = png.as_ref().map(|_| drawn(&machine));
    if reads.is_some() {
        machine.look(|_, d| d.cartridge_reads = Some(vec![]));
    }
    let mut done = 0;
    let started = std::time::Instant::now();
    let mut failed = None;
    while done < pictures && failed.is_none() {
        let n = every.min(pictures - done);
        if presses.is_empty() {
            failed = machine.run(n).err();
        } else {
            for k in done..done + n {
                let buttons = presses.iter().filter(|p| (p.0..p.1).contains(&k) && (k - p.0) % p.3 < 4).fold(0, |b, p| b | p.2);
                machine.look(|_, d| d.pif.pads[0] = Some(Pad { buttons, ..Pad::default() }));
                failed = machine.run(1).err();
                if failed.is_some() {
                    break;
                }
            }
        }
        done += n;
        machine.look(|r, d| {
            let words = r.as_words();
            let word = |a: u32| words[(a as usize - 0x8000_0000) / 4];
            let threads: Vec<String> = threads(&word).into_iter().map(|(id, state, queue)| format!("{id}:{state}@{queue:x}")).collect();
            if let (Some(dir), Some(p)) = (&png, painter.as_ref().and_then(|a| gfx::vi::picture(words, a.lock().unwrap().rdp.hidden(), &d.vi, gfx::vi::Look::Console))) {
                let file = format!("{dir}/{:06}.png", d.pictures);
                std::fs::write(&file, gfx::png::encode(p.width, p.height, &p.rgb)).unwrap_or_else(|e| panic!("{file}: {e}"));
            }
            println!("picture {:5}  {:6.2} s of the console's, {:5.2} s of ours  {:?}  {}  threads {}", d.pictures, d.now as f64 / runtime::SECOND as f64, started.elapsed().as_secs_f64(), d.tasks, watch.iter().map(|&a| format!("[{a:x}] {:x}", word(a))).collect::<Vec<_>>().join(" "), threads.join(" "));
        });
    }
    println!("memory {:016x}", machine.sum());
    if let Some(file) = reads {
        let all: String = machine.look(|_, d| d.cartridge_reads.iter().flatten().map(|(at, n)| format!("{at:#x} {n:#x}\n")).collect());
        std::fs::write(&file, all).unwrap_or_else(|e| panic!("{file}: {e}"));
    }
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

/// Has the machine draw; the painter is there to look at while the game stands still.
fn drawn(machine: &Arc<Machine>) -> Arc<Mutex<gfx::Painter>> {
    let painter = Arc::new(Mutex::new(gfx::Painter::default()));
    let own = Arc::clone(&painter);
    machine.look(|_, d| {
        d.painter = Some(Box::new(move |words, list| {
            own.lock().unwrap().draw(words, list);
        }));
    });
    painter
}

fn press(p: &str) -> Option<(u64, u64, u16, u64)> {
    let (when, what) = p.split_once(':')?;
    let (from, to) = when.split_once('-')?;
    let (buttons, each) = what.split_once('/').unwrap_or((what, "1"));
    Some((from.parse().ok()?, to.parse().ok()?, u16::from_str_radix(buttons, 16).ok()?, each.parse::<u64>().ok().filter(|e| *e != 0)?))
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
