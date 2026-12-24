//! Races from the switch on, without a window. Skipped, loudly, without the folder `assets/`. What they write goes to `target/`.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use assets::track::{Id, Item, Layout, Track};
use racer::race::{self, State};
use runtime::{Machine, Pad};
use serde_json::Value;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn assets_there() -> Option<PathBuf> {
    let dir = root().join("assets");
    if !assets::folder::is_there(&dir).unwrap_or(false) {
        eprintln!("SKIPPED: no assets/ (run `cargo xtask extract`)");
        return None;
    }
    Some(dir)
}

/// The number of the model of the track `n`.
fn model(assets: &Path, n: usize) -> u64 {
    let list: Value = serde_json::from_str(&std::fs::read_to_string(assets.join("tracks.json")).unwrap()).unwrap();
    list[n]["model"].as_u64().unwrap()
}

/// A folder for files of one's own, empty.
fn own(name: &str) -> PathBuf {
    let dir = root().join("target/test-race").join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("models")).unwrap();
    dir
}

fn at_the_line(assets: &Path, custom: Option<&Path>, track: usize) -> Arc<Machine> {
    let machine = racer::machine(assets::folder::cartridge(assets, custom).unwrap().into(), None);
    race::to_the_line(&machine, track).unwrap();
    machine
}

/// The start and 14 seconds of driving, buttons and stick by a plan: what the screen shows every half a second. (Only the last pictures
/// before each are drawn. The game has three in turn, so four are enough.)
fn screens(machine: &Arc<Machine>) -> Vec<Vec<u8>> {
    let painter = Arc::new(Mutex::new(gfx::Painter::default()));
    let mut out = vec![];
    for k in 0..28i32 {
        let across = [0, 40, 0, -40][(k / 6 % 4) as usize];
        machine.look(|_, d| d.pif.pads[0] = Some(Pad { buttons: 0x8000, across, up: 0 }));
        racer::draw(machine, None);
        machine.run(22).unwrap();
        racer::draw(machine, Some(&painter));
        machine.run(8).unwrap();
        out.push(racer::screen(machine, &painter).expect("a picture").rgb);
    }
    assert!(matches!(race::state(machine), State::Racing(_)), "{:?}", race::state(machine));
    out
}

/// The track's model written with everything in another place, back to front: the race looks the same, to the byte.
///
/// The game measures its steps by the clock, so a race is only the same if loading took exactly as long. Three things about the files
/// would change that without the track being another one, and are kept equal here:
/// - the one to compare with comes from a file of one's own too: those aren't packed, as many of the original's are;
/// - both are as long as each other;
/// - the textures, turned round with the rest, are among themselves in the order they had: the loader reads them from the cartridge in
///   the order the model names them. (With that order turned too, the first step of track 6 measures two ticks more, the races of
///   tracks 0 and 6 slowly part, and that of track 20 doesn't.)
fn in_another_order(track: usize) {
    let Some(assets) = assets_there() else { return };
    let number = model(&assets, track);
    let read = |kind: &str| std::fs::read(assets.join(format!("models/{number:03}.{kind}"))).unwrap();
    let t = Track::read(&read("bin"), &read("mask")).unwrap();
    let mut order = t.reached();
    order.reverse();
    let is_texture = |id: &Id| matches!(t.item(*id), Item::Texture(_));
    let mut textures: Vec<Id> = order.iter().copied().filter(is_texture).collect();
    textures.sort_by_key(|&id| t.place(id));
    let mut next = textures.into_iter();
    for id in order.iter_mut().filter(|id| is_texture(id)) {
        *id = next.next().unwrap();
    }
    let (mut was, mut turned) = (t.write(Layout::AsRead).unwrap(), t.write(Layout::Order(&order)).unwrap());
    assert!(was.0 == read("bin") && was.0 != turned.0);
    // As long as each other: a longer one takes longer to load, and the game measures its steps by the clock.
    let length = was.0.len().max(turned.0.len());
    for (data, mask) in [&mut was, &mut turned] {
        data.resize(length, 0);
        mask.resize((length / 4).div_ceil(32) * 4, 0);
    }
    let race = |name: &str, (data, mask): (Vec<u8>, Vec<u8>)| {
        let custom = own(&format!("{name}{track}"));
        std::fs::write(custom.join(format!("models/{number:03}.bin")), data).unwrap();
        std::fs::write(custom.join(format!("models/{number:03}.mask")), mask).unwrap();
        screens(&at_the_line(&assets, Some(&custom), track))
    };
    let (before, after) = std::thread::scope(|s| {
        let a = s.spawn(|| race("was", was));
        let b = s.spawn(|| race("turned", turned));
        (a.join().unwrap(), b.join().unwrap())
    });
    let differ: Vec<(usize, usize)> = (0..before.len()).map(|k| (k, before[k].iter().zip(&after[k]).filter(|(a, b)| a != b).count())).filter(|d| d.1 != 0).collect();
    assert!(differ.is_empty(), "track {track}: (picture, bytes that differ) {differ:?} of {}", before.len());
    // (That they can differ at all.)
    assert!(before.windows(2).filter(|w| w[0] != w[1]).count() > 20);
}

#[test]
fn another_order_boonta() {
    in_another_order(0);
}

#[test]
fn another_order_aquilaris() {
    in_another_order(6);
}

#[test]
fn another_order_executioner() {
    in_another_order(20);
}

/// The machine is at the countdown of the track wanted, twelve pods, nothing kept.
fn the_line(tracks: impl Iterator<Item = usize>) {
    let Some(assets) = assets_there() else { return };
    let cartridge: Arc<[u8]> = assets::folder::cartridge(&assets, None).unwrap().into();
    for track in tracks {
        let machine = racer::machine(Arc::clone(&cartridge), None);
        race::to_the_line(&machine, track).unwrap();
        assert!(matches!(race::state(&machine), State::Before(t) if t > 2.0), "track {track}: {:?}", race::state(&machine));
        let judge = |at: u32| machine.look(|r, _| { let m = r.mem(); m.read_u32(m.read_u32(0x800A_2090) + at) });
        assert_eq!(judge(0x1BC), 12, "track {track}: pods");
        let list: Value = serde_json::from_str(&std::fs::read_to_string(assets.join("tracks.json")).unwrap()).unwrap();
        assert_eq!((judge(0x1AC) as u64, judge(0x1C0) as u64), (list[track]["planet"].as_u64().unwrap(), list[track]["of_planet"].as_u64().unwrap()), "track {track}");
    }
}

#[test]
fn the_line_of_0_to_6() {
    the_line(0..7);
}

#[test]
fn the_line_of_7_to_12() {
    the_line(7..13);
}

#[test]
fn the_line_of_13_to_18() {
    the_line(13..19);
}

#[test]
fn the_line_of_19_to_24() {
    the_line(19..25);
}
