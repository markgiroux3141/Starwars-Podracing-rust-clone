//! The sound of races: the mixer against the console's own microcode, on the lists the game makes. Skipped, loudly, without
//! `baserom.z64`, which has the microcode (`assets/` hasn't).

use std::path::Path;
use std::sync::{Arc, Mutex};

use racer::race;
use runtime::Pad;
use sound::{chip::Chip, mixer::Mixer};

/// What came of it: lists, commands by kind, samples heard, the first difference.
#[derive(Default)]
struct Seen {
    lists: u32,
    commands: [u32; 16],
    heard: Vec<u32>,
    unlike: Option<String>,
}

/// Which of the list's commands is the first whose outcome differs, in RDRAM or in the chip's own memory.
fn first(words: &[u32], task: &[u32; 16], before: &([u8; 0x1000], Box<[u8; 0x1000]>)) -> String {
    let from = (task[12] & 0xFF_FFFF) as usize / 4;
    let same = |n: u32| {
        let (mut a, mut b) = (words.to_vec(), words.to_vec());
        let (mut chip, mut mixer) = (Chip::default(), Mixer::default());
        (chip.data, mixer.data) = (before.0, before.1.clone());
        let mut task = *task;
        task[13] = 8 * n;
        chip.run(&mut a, &task);
        mixer.run(&mut b, &task);
        a == b && chip.data[0x800..0xF90] == mixer.data[0x800..0xF90]
    };
    let n = (1..=task[13] / 8).find(|&n| !same(n)).unwrap_or(0) as usize;
    format!("commands up to the one: {:08x?}", words[from + 2 * n.saturating_sub(24)..from + 2 * n].chunks(2).collect::<Vec<_>>())
}

/// A race on `track` for `pictures`, from the switch on. The game goes on with what the microcode left.
fn race_with_both(cartridge: Arc<[u8]>, track: usize, pictures: u64) -> Seen {
    let machine = racer::machine(cartridge, None);
    let seen: Arc<Mutex<Seen>> = Default::default();
    let (to, also) = (Arc::clone(&seen), Arc::clone(&seen));
    let (mut chip, mut mixer) = (Chip::default(), Mixer::default());
    machine.look(|_, d| {
        d.mixer = Some(Box::new(move |words, task| {
            let mut ours = words.to_vec();
            let before = (chip.data, mixer.data.clone());
            mixer.run(&mut ours, task);
            let was = to.lock().unwrap().unlike.is_none().then(|| words.to_vec());
            chip.run(words, task);
            let mut s = to.lock().unwrap();
            let from = (task[12] & 0xFF_FFFF) as usize / 4;
            (0..task[13] as usize / 8).for_each(|k| s.commands[(words[from + 2 * k] >> 24) as usize & 15] += 1);
            s.lists += 1;
            if s.unlike.is_none() {
                let n = s.lists;
                let differs = |a: &[u32], b: &[u32]| (0..a.len()).find(|&k| a[k] != b[k]).map(|k| format!("at {:#x} the chip has {:08x}, the mixer {:08x}", 4 * k, a[k], b[k]));
                s.unlike = differs(words, &ours).map(|e| format!("list {n}: {e}; {}", first(&was.unwrap(), task, &before)));
            }
        }));
        d.listener = Some(Box::new(move |samples, _| also.lock().unwrap().heard.extend(samples)));
    });
    race::to_the_line(&machine, track).unwrap();
    for k in 0..pictures {
        let across = [0, 40, 0, -40][(k / 180 % 4) as usize];
        machine.look(|_, d| d.pif.pads[0] = Some(Pad { buttons: 0x8000, across, up: 0 }));
        machine.run(1).unwrap();
    }
    machine.look(|_, d| (d.mixer, d.listener) = (None, None));
    let mut seen = seen.lock().unwrap();
    std::mem::take(&mut *seen)
}

#[test]
fn as_the_microcode_in_races() {
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../baserom.z64");
    if !file.is_file() {
        eprintln!("SKIPPED: no baserom.z64");
        return;
    }
    let cartridge: Arc<[u8]> = racer::read_rom(&file).unwrap().into();
    // (Each from another planet: other sounds, tunnels, echoes.)
    let races: Vec<_> = [0, 2, 5, 9, 13, 21].map(|t| (t, Arc::clone(&cartridge))).into_iter().map(|(t, c)| std::thread::spawn(move || (t, race_with_both(c, t, 1800)))).collect();
    for (track, s) in races.into_iter().map(|r| r.join().unwrap()) {
        let loud = s.heard.iter().map(|&w| ((w >> 16) as i16).unsigned_abs().max((w as i16).unsigned_abs())).max().unwrap();
        println!("track {track}: {} lists, commands {:?}, {} samples, the loudest {loud}", s.lists, s.commands, s.heard.len());
        assert_eq!(s.unlike, None, "track {track}");
        assert!(s.lists > 400 && loud > 2000, "track {track}: {} lists, the loudest sample {loud}", s.lists);
    }
}
