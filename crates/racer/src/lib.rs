//! What the program `racer` is made of, for others to start the game too: the symbols the ports call each other by, the cartridge
//! made of the folders, the window ([`window`]) and the way to a track's start line ([`race`]).

pub mod race;
pub mod speaker;
pub mod window;

use std::ffi::{c_char, CStr};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use game::recomp::{RecompContext, RecompFn};
use runtime::{hooks, Code, Machine, Setup};

/// Which page of the menus is there (`func_800469B4`).
pub const PAGE: u32 = 0x8011_8EF8;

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
pub fn read_rom(file: &Path) -> Result<Vec<u8>, String> {
    let data = std::fs::read(file).map_err(|e| format!("{}: {e}", file.display()))?;
    racer_rom::verify(data).map(|r| r.data).map_err(|e| format!("{}: {e}", file.display()))
}

/// The cartridge made of the files in `folder`, which are taken out of the user's ROM first if they aren't there.
pub fn from_folder(folder: &Path, custom: &Path, given: Option<PathBuf>) -> Result<Vec<u8>, String> {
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

/// Has the machine draw; the painter is there to look at while the game stands still.
pub fn drawn(machine: &Arc<Machine>) -> Arc<Mutex<gfx::Painter>> {
    let painter = Arc::new(Mutex::new(gfx::Painter::default()));
    draw(machine, Some(&painter));
    painter
}

/// Has it draw with this painter from now on, or not at all: much faster, for pictures nobody looks at.
pub fn draw(machine: &Arc<Machine>, painter: Option<&Arc<Mutex<gfx::Painter>>>) {
    let own = painter.map(Arc::clone);
    machine.look(|_, d| {
        d.painter = own.map(|own| -> Box<dyn FnMut(&mut [u32], u32) + Send> {
            Box::new(move |words, list| {
                own.lock().unwrap().draw(words, list);
            })
        });
    });
}

/// Has the machine mix its sound (for a listener, [`runtime::Devices::listener`]). From the switch on: what a voice was at is kept
/// from one list to the next, so one that began before would go on from nothing.
pub fn mixed(machine: &Arc<Machine>) {
    let mut mixer = sound::mixer::Mixer::default();
    machine.look(|_, d| d.mixer = Some(Box::new(move |words, task| mixer.run(words, task))));
}

/// The console switched on with this cartridge. `eeprom`: what the player has saved; None: one fresh from the shop, all ones.
pub fn machine(cartridge: Arc<[u8]>, eeprom: Option<Vec<u8>>) -> Arc<Machine> {
    let eeprom = eeprom.filter(|e| e.len() == EEPROM).unwrap_or(vec![0xFF; EEPROM]);
    Machine::new(Setup { rom: cartridge, eeprom }, Code { function, around: Arc::new(|run| run()) })
}

const EEPROM: usize = 0x200;

/// What the screen shows, if anything. For a machine that is [`drawn`].
pub fn screen(machine: &Arc<Machine>, painter: &Mutex<gfx::Painter>) -> Option<gfx::vi::Picture> {
    let painter = painter.lock().unwrap();
    machine.look(|r, d| gfx::vi::picture(r.as_words(), painter.rdp.hidden(), &d.vi, gfx::vi::Look::Console))
}
