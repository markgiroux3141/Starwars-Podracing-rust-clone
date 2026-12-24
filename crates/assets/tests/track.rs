//! Track models read and written (`assets::track`), on the 25 of the game. Skipped, loudly, without the folder `assets/`.

use std::path::{Path, PathBuf};

use assets::track::{Item, Layout, Track};

/// (Name, model, mask) of the 25 tracks.
fn tracks() -> Vec<(String, Vec<u8>, Vec<u8>)> {
    let dir: PathBuf = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let Ok(list) = std::fs::read_to_string(dir.join("tracks.json")) else {
        eprintln!("SKIPPED: no assets/ (run `cargo xtask extract`)");
        return vec![];
    };
    let list: serde_json::Value = serde_json::from_str(&list).unwrap();
    let read = |n: &serde_json::Value, kind: &str| std::fs::read(dir.join(format!("models/{:03}.{kind}", n.as_u64().unwrap()))).unwrap();
    let all: Vec<_> = list.as_array().unwrap().iter().map(|t| (t["name"].as_str().unwrap().to_string(), read(&t["model"], "bin"), read(&t["model"], "mask"))).collect();
    assert_eq!(all.len(), 25);
    all
}

#[test]
fn the_same_again() {
    for (name, data, mask) in tracks() {
        let t = Track::read(&data, &mask).unwrap_or_else(|e| panic!("{name}: {e}"));
        let (d, m) = t.write(Layout::AsRead).unwrap();
        let first = |a: &[u8], b: &[u8]| (0..a.len().max(b.len())).find(|&k| a.get(k) != b.get(k)).map(|k| format!("{k:#x}: {:02x?}, not {:02x?}", a.get(k), b.get(k)));
        assert_eq!(first(&d, &data), None, "{name}: the model");
        assert_eq!(first(&m, &mask), None, "{name}: the mask (a byte for 0x20 of the model)");
    }
}

/// Laid out anew, in two orders: read again it is the same track, whatever its places.
#[test]
fn in_another_order() {
    for (name, data, mask) in tracks() {
        let t = Track::read(&data, &mask).unwrap();
        let packed = t.write(Layout::Packed).unwrap();
        let mut order = t.reached();
        order.reverse();
        let turned = t.write(Layout::Order(&order)).unwrap();
        assert_ne!(packed.0, turned.0);
        for (d, m) in [&packed, &turned] {
            let again = Track::read(d, m).unwrap_or_else(|e| panic!("{name}: {e}"));
            assert!(again.write(Layout::Packed).unwrap() == packed, "{name}");
        }
    }
}

/// How much is understood: what is left over is little, and nothing in a race leads to it.
#[test]
fn little_is_left_over() {
    for (name, data, mask) in tracks() {
        let t = Track::read(&data, &mask).unwrap();
        let raw: Vec<usize> = t.items.iter().filter_map(|i| if let Item::Raw(r) = &**i { Some(r.bytes.len()) } else { None }).collect();
        let reached = t.reached().into_iter().filter(|&i| matches!(t.item(i), Item::Raw(_))).count();
        println!("{name}: {} items, {} left over with {} bytes, {reached} of them reached", t.items.len(), raw.len(), raw.iter().sum::<usize>());
        assert!(raw.iter().sum::<usize>() * 200 < data.len(), "{name}");
        assert!(reached <= 1, "{name}");
    }
}

/// Damaged models are refused or read, but nothing panics.
#[test]
fn damaged() {
    let Some((_, data, mask)) = tracks().into_iter().next() else { return };
    let mut seed = 1u32;
    for _ in 0..400 {
        let mut d = data.clone();
        for _ in 0..3 {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            let at = (seed >> 3) as usize % d.len();
            d[at] ^= (seed >> 24) as u8 | 1;
        }
        if let Ok(t) = Track::read(&d, &mask) {
            let _ = t.write(Layout::Packed);
        }
    }
    for n in [0, 3, 4, 40, 0x100, data.len() / 2] {
        assert!(Track::read(&data[..n], &mask).is_err(), "{n}");
    }
}
