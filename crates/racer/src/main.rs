//! The game as a program of its own. In a window ([`window`]), or without one, as fast as it can, for so many pictures:
//!
//!     racer [ROM] [--assets assets] [--custom custom] [--save save/racer.eep]
//!     racer [ROM] [--assets assets] [--custom custom] --pictures N [--every N] [--watch ADDRESS,...] [--dump FILE] [--png DIRECTORY] [--press FROM-TO:BUTTONS[/EACH],...] [--reads FILE] [--wav FILE]
//!
//! With `--race TRACK` (its number from 0 on in `assets/tracks.json`, or a part of its name) it goes through the menus unseen, and the
//! window opens at the start line. Any track, also one that isn't open in the player's game, which isn't touched. With `--pictures`
//! those are counted from the line on.
//!
//! Its data comes from the folder `assets`. If that isn't there, it is made first, of the user's ROM: the one named, or one that lies
//! in the working folder. From then on no ROM is needed. Files in the folder `custom` go before those of the same name in
//! `assets` (`assets::folder`). `--rom FILE` leaves both folders alone and plays from a ROM as it is.
//!
//! `--watch` shows words of RDRAM (hexadecimal addresses) after every so many pictures. `--dump` writes RDRAM (8 MB, as the console has it) at the end; it has data of the ROM in it, so it belongs in `dumps/`. `--png` draws, and
//! writes what the screen shows after every so many pictures (the game's pictures: also for `dumps/`). `--press` holds
//! buttons (hexadecimal, as the console sends them: 8000 is A, 1000 Start) from one picture to another, or with `/EACH` for four
//! pictures out of so many. `--wav` keeps what is to be heard (the game's sounds: for `dumps/`). `--reads` lists what was read of the cartridge: where and how many bytes, in order.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use racer::{drawn, from_folder, machine, race, read_rom, window, PAGE};
use runtime::Pad;

fn main() {
    let (mut rom, mut pictures, mut every, mut dump, mut png) = (None, None, 60u64, None, None);
    let (mut folder, mut custom, mut given) = (PathBuf::from("assets"), PathBuf::from("custom"), None);
    let (mut reads, mut wav, mut track): (Option<String>, Option<String>, _) = (None, None, None);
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
            "--race" => {
                let name = value();
                track = Some(race::track(&folder, &custom, &name).unwrap_or_else(|e| {
                    eprintln!("{e}");
                    std::process::exit(1)
                }));
            }
            "--wav" => wav = Some(value()),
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
    let stop = |e: String| -> ! {
        eprintln!("{e}");
        std::process::exit(1)
    };
    let Some(pictures) = pictures else {
        match track {
            Some(track) => match window::race(bytes, track) {
                Err(e) => stop(e),
            },
            None => window::run(bytes, save.into()),
        }
    };
    let machine = machine(bytes, None);
    if wav.is_some() {
        racer::mixed(&machine);
    }
    if let Some(track) = track {
        race::to_the_line(&machine, track).unwrap_or_else(|e| stop(e));
    }
    let heard: Arc<Mutex<(Vec<u32>, f64)>> = Default::default();
    if wav.is_some() {
        let to = Arc::clone(&heard);
        machine.look(|_, d| {
            d.listener = Some(Box::new(move |samples, rate| {
                let mut to = to.lock().unwrap();
                to.0.extend(samples);
                to.1 = rate;
            }))
        });
    }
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
    if let Some(file) = wav {
        let heard = heard.lock().unwrap();
        std::fs::write(&file, assets::sound::stereo_wav(&heard.0, heard.1.round() as u32)).unwrap_or_else(|e| panic!("{file}: {e}"));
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
