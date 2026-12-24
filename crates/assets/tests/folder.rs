//! Everything taken out of the ROM and put together again (`assets::folder`), and files of one's own among it.
//!
//! Like `rom.rs`: skipped, loudly, without baserom.z64. The files go to `target/`, which git ignores.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use assets::{folder, Blocks};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The ROM, and the folder made of it.
fn taken() -> Option<&'static (Vec<u8>, PathBuf)> {
    static TAKEN: OnceLock<Option<(Vec<u8>, PathBuf)>> = OnceLock::new();
    TAKEN
        .get_or_init(|| {
            let Ok(rom) = std::fs::read(root().join("baserom.z64")) else {
                eprintln!("SKIPPED: no baserom.z64 (run `cargo xtask verify-rom`)");
                return None;
            };
            let to = root().join("target/test-assets");
            if to.exists() {
                std::fs::remove_dir_all(&to).unwrap();
            }
            folder::extract(&rom, &to).unwrap();
            Some((rom, to))
        })
        .as_ref()
}

/// (`extract` looks itself. This is so that a fault in how it looks would show.)
#[test]
fn the_same_again() {
    let Some((rom, dir)) = taken() else { return };
    let made = folder::cartridge(dir, None).unwrap();
    assert_eq!(made.len(), rom.len());
    let differ: Vec<usize> = (0..rom.len()).filter(|&k| made[k] != rom[k]).collect();
    // The header, the program and the RSP's; the RSP's data.
    assert!(differ.iter().all(|&k| (8..0x9_AE70).contains(&k) || (0xA_EDD0..0xA_F4B0).contains(&k)), "{:#x?}", differ.iter().find(|&&k| k >= 0x9_AE70));
    assert!(made[8..0x9_AE70].iter().all(|&b| b == 0));
    assert!(folder::is_there(dir).unwrap());
    assert!(folder::extract(rom, dir).is_err(), "over one that is there");
}

fn word(rom: &[u8], at: usize) -> usize {
    u32::from_be_bytes(rom[at..at + 4].try_into().unwrap()) as usize
}

/// Files of one's own: they are what the cartridge has, and everything else is as it was.
#[test]
fn own_files() {
    let Some((rom, dir)) = taken() else { return };
    let own = root().join("target/test-custom");
    if own.exists() {
        std::fs::remove_dir_all(&own).unwrap();
    }
    let b = Blocks::read(rom).unwrap();
    let write = |name: &str, data: &[u8]| {
        let p = own.join(name);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, data).unwrap();
    };
    // An ordinary picture, red with a blue half, larger than the texture; one with smaller versions is chosen.
    let small = |i: usize| dir.join(format!("textures/{i:04}.1.png")).exists();
    let texture = (0..b.textures.count).find(|&i| small(i) && b.texture(i).palette.is_some()).unwrap();
    let mut file = vec![];
    let mut e = png::Encoder::new(&mut file, 128, 256);
    e.set_color(png::ColorType::Rgb);
    let data: Vec<u8> = (0..128 * 256).flat_map(|k| if k % 128 < 64 { [255, 0, 0] } else { [0, 0, 255] }).collect();
    e.write_header().unwrap().write_image_data(&data).unwrap();
    write(&format!("textures/{texture:04}.png"), &file);
    // A path with a point more: more than there is room for between its neighbours.
    let mut spline: serde_json::Value = serde_json::from_slice(&std::fs::read(dir.join("splines/01.json")).unwrap()).unwrap();
    let points = spline["points"].as_array_mut().unwrap();
    points.push(points[0].clone());
    write("splines/01.json", spline.to_string().as_bytes());
    // A model that was packed, with one word changed.
    let model = (0..b.models.count).find(|&i| b.model(i).unwrap().compressed).unwrap();
    let mut data = b.model(model).unwrap().data.into_owned();
    *data.last_mut().unwrap() ^= 1;
    write(&format!("models/{model:03}.bin"), &data);

    // The first track with the second's course under another name.
    let mut tracks: serde_json::Value = serde_json::from_slice(&std::fs::read(dir.join("tracks.json")).unwrap()).unwrap();
    let second = tracks[1].clone();
    (tracks[0]["model"], tracks[0]["spline"], tracks[0]["name"]) = (second["model"].clone(), second["spline"].clone(), "~~Mine".into());
    write("tracks.json", tracks.to_string().as_bytes());

    let made = folder::cartridge(dir, Some(&own)).unwrap();
    let table = 0xA_2DB8;
    assert_eq!(made[table..table + 8], rom[table + 12..table + 20]);
    assert_eq!(made[table + 8..table + 12 * 25], rom[table + 8..table + 12 * 25]);
    // (32 bytes for "~~The Boonta Training Course", then the second's name.)
    let mut name = [0; 34];
    (name[..6].copy_from_slice(b"~~Mine"), name[32..].copy_from_slice(b"~~"));
    assert_eq!(made[0xA_A4E4..][..34], name);
    tracks[0]["name"] = "~~A name that is far too long for the room".into();
    write("tracks.json", tracks.to_string().as_bytes());
    assert!(folder::cartridge(dir, Some(&own)).is_err());
    let m = Blocks::read(&made).unwrap();
    for i in 0..b.textures.count {
        let (old, new) = (b.texture(i), m.texture(i));
        assert_eq!((old.pixels.len(), old.palette.map(<[u8]>::len)), (new.pixels.len(), new.palette.map(<[u8]>::len)), "texture {i}");
        assert!(i == texture || old.pixels == new.pixels && old.palette == new.palette, "texture {i}");
    }
    let new = m.texture(texture);
    let colours: Vec<&[u8]> = new.palette.unwrap().chunks_exact(2).take(2).collect();
    assert!(colours.contains(&&[0xF8, 0x01][..]) && colours.contains(&&[0x00, 0x3F][..]), "{colours:x?}");
    // Every row of every size is one half one colour, one half the other.
    assert!(new.pixels.chunks_exact(8).all(|r| r.iter().all(|&b| [0x00, 0x11, 0x01, 0x10].contains(&b))));

    assert_eq!(word(&made, m.splines.base), b.splines.count);
    for i in 0..b.splines.count {
        assert!(i == 1 || m.splines.entry(i) == b.splines.entry(i), "spline {i}");
    }
    assert_eq!(m.spline(1).unwrap().points.len(), b.spline(1).unwrap().points.len() + 1);
    assert!(m.splines.end() > rom.len(), "at the cartridge's end");
    for i in 0..b.models.count {
        assert!(if i == model { *m.model(i).unwrap().data == *data } else { m.models.entry(i) == b.models.entry(i) }, "model {i}");
    }
    assert!((0..b.sprites.count).all(|i| m.sprites.entry(i) == b.sprites.entry(i)));
    std::fs::remove_dir_all(&own).unwrap();
}

/// Textures behind the last original one: they are there, a number left out is too, and there can't be more than the game has room for.
#[test]
fn new_textures() {
    let Some((rom, dir)) = taken() else { return };
    let own = root().join("target/test-new-textures");
    if own.exists() {
        std::fs::remove_dir_all(&own).unwrap();
    }
    std::fs::create_dir_all(own.join("textures")).unwrap();
    let first = Blocks::read(rom).unwrap().textures.count;
    let picture = assets::picture::Picture { format: assets::Format::Ci4, width: 16, height: 2, palette: (0..32).map(|k| k * 2).collect(), texels: (0..16).collect() };
    let name = |n: usize| own.join(format!("textures/{n:04}.png"));
    std::fs::write(name(first + 1), picture.to_png().unwrap()).unwrap();
    let made = folder::cartridge(dir, Some(&own)).unwrap();
    let b = Blocks::read(&made).unwrap();
    assert_eq!(b.textures.count, first + 2);
    assert_eq!((b.texture(first + 1).pixels, b.texture(first + 1).palette), (&picture.texels[..], Some(&picture.palette[..])));
    assert_eq!((b.texture(first).pixels.len(), b.texture(first).palette), (8, None));
    let old = Blocks::read(rom).unwrap();
    assert!((0..first).all(|i| b.texture(i).pixels == old.texture(i).pixels && b.texture(i).palette == old.texture(i).palette));

    std::fs::copy(name(first + 1), name(folder::MOST_TEXTURES - 1)).unwrap();
    assert_eq!(Blocks::read(&folder::cartridge(dir, Some(&own)).unwrap()).unwrap().textures.count, 1700);
    std::fs::copy(name(first + 1), name(folder::MOST_TEXTURES)).unwrap();
    assert!(folder::cartridge(dir, Some(&own)).unwrap_err().to_string().contains("room"));
}
