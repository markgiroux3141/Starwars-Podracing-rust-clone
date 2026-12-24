//! The game's data as a folder of files, taken out of the user's ROM once ([`extract`]), and the cartridge made of that folder
//! again ([`cartridge`]), which is what the game reads from then on (NOTES.md, "Without the ROM").
//!
//! | file | what |
//! |---|---|
//! | `textures/0123.png` (`0123.1.png`, ... its smaller versions) | the texture block |
//! | `sprites/012.png`, `sprites/sprites.json` | the sprite block: pictures, and how each is cut in pages |
//! | `splines/01.json` | the spline block: the tracks' paths |
//! | `models/012.bin`, `.mask`, `models/models.json` | the model block, unpacked; which words are addresses; how each was packed |
//! | `sounds/BANK/012.wav`, `sounds/BANK/bank.json` | the sound banks |
//! | `tracks.json` | the 25 tracks: name, model, spline, planet |
//! | `data.bin` | the program's own data: tables, numbers, texts (what the files above have goes before it) |
//!
//! What isn't taken: the program (ours replaces it), the RSP's programs (`gfx` replaces the one for pictures), and the rest of the header.

use std::fmt::Write as _;
use std::ops::Range;
use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use crate::picture::Picture;
use crate::sound::{Bank, Sound, Wave};
use crate::{Blocks, Error, Fit, Format, Result, Spline, Sprite, be32, err, fit, lzss, MODEL_BLOCK, SPLINE_BLOCK, SPLINE_POINT_SIZE, SPRITE_BLOCK, TEXTURE_BLOCK};

/// Goes up when the files change in a way that older folders don't have.
const VERSION: u64 = 1;
const SIZE: usize = 0x0200_0000;
/// What is read of the header: how fast the bus may be, and the clock's rate, which `osInitialize` makes the timers' of.
const FIRST: Range<usize> = 0..8;
/// The program's data, and where the first of it (`0x8009A270`) is in RDRAM.
const DATA: Range<usize> = 0x9_AE70..0xA_EDD0;
/// The main sound bank and its samples, both named in the program. The others are behind them, named in tables in the data.
const MAIN_BANK: usize = 0xA_F4B0;
const MAIN_SAMPLES: usize = 0xB_8960;

/// Where the data segment has the address `vram`, in the cartridge.
const fn at(vram: usize) -> usize {
    vram - 0x8000_0400 + 0x1000
}

/// The three tables of banks: the folder's name, where the pairs (from, to) and the samples of its first are, how many. Two for the
/// 23 racers (**guess**: what each says), and six for all.
const BANKS: [(&str, usize, usize, usize); 3] =
    [("racer", at(0x8009_A3A8), at(0x8009_A460), 23), ("racer-more", at(0x8009_A4BC), at(0x8009_A574), 23), ("common", at(0x8009_A5E0), at(0x8009_A690), 6)];

/// The table of the tracks, 12 bytes each, and their names behind one another, each at a multiple of 4.
const TRACKS: usize = at(0x800A_21B8);
const TRACK_NAMES: usize = at(0x800A_98E4);
const TRACK_COUNT: usize = 25;

fn bank_name(table: &str, k: usize) -> String {
    format!("sounds/{table}-{k:02}")
}

fn io(path: &Path, e: std::io::Error) -> Error {
    Error(format!("{}: {e}", path.display()))
}

/// The ROM without what isn't taken: what [`cartridge`] makes of the folder.
pub fn without_program(rom: &[u8]) -> Vec<u8> {
    let mut out = vec![0; rom.len()];
    for part in [FIRST, DATA, MAIN_BANK..rom.len()] {
        out[part.clone()].copy_from_slice(&rom[part]);
    }
    out
}

/// Takes everything out of the ROM (the USA one, in the console's byte order) into the folder `to`, which must not be there yet, or
/// be one that was left unfinished. It counts as finished ([`is_there`]) when it has been seen to give the same cartridge again.
pub fn extract(rom: &[u8], to: &Path) -> Result<()> {
    if to.exists() && is_there(to)? {
        return err(format!("{} is there already", to.display()));
    }
    let out = Writer { dir: to.into() };
    let manifest = |finished: bool| -> Result<()> {
        let v = json!({ "game": "Star Wars Episode I: Racer (USA)", "version": VERSION, "finished": finished, "bus": be32(rom, 0)?, "clock": be32(rom, 4)? });
        out.text(MANIFEST, &format!("{v:#}\n"))
    };
    manifest(false)?;
    out.text("README.txt", README)?;
    let blocks = Blocks::read(rom)?;
    out.file("data.bin", &rom[DATA])?;
    tracks(rom, &out)?;
    textures(&blocks, &out)?;
    sprites(&blocks, &out)?;
    splines(&blocks, &out)?;
    models(&blocks, &out)?;
    sounds(rom, &out)?;
    let (made, want) = (cartridge(to, None)?, without_program(rom));
    if let Some(k) = (0..want.len()).find(|&k| made.get(k) != Some(&want[k])) {
        return err(format!("the files don't give the same again (from {k:#x} on)"));
    }
    manifest(true)
}

const MANIFEST: &str = "manifest.json";
const README: &str = "\
The data of Star Wars Episode I: Racer, taken out of your own ROM. It isn't ours to give away: don't share or publish it.

To change something, leave these files alone and put yours, under the same name, in the folder \"custom\" beside this one.
";

/// Whether `dir` is a folder that this version made, and finished.
pub fn is_there(dir: &Path) -> Result<bool> {
    let file = dir.join(MANIFEST);
    if !dir.exists() {
        return Ok(false);
    }
    let text = std::fs::read(&file).map_err(|e| io(&file, e))?;
    let v: Value = serde_json::from_slice(&text).unwrap_or_default();
    match v["version"].as_u64() {
        Some(VERSION) => Ok(v["finished"] == true),
        _ => err(format!("{} is from another version of this program: move or delete it, and it is made again from the ROM", dir.display())),
    }
}

struct Writer {
    dir: PathBuf,
}

impl Writer {
    fn file(&self, name: &str, data: &[u8]) -> Result<()> {
        let path = self.dir.join(name);
        let dir = path.parent().unwrap();
        std::fs::create_dir_all(dir).map_err(|e| io(dir, e))?;
        std::fs::write(&path, data).map_err(|e| io(&path, e))
    }

    fn text(&self, name: &str, text: &str) -> Result<()> {
        self.file(name, text.as_bytes())
    }

    /// A list, a line for each.
    fn list(&self, name: &str, lines: &[Value]) -> Result<()> {
        let lines: Vec<String> = lines.iter().map(|l| format!("  {l}")).collect();
        self.text(name, &format!("[\n{}\n]\n", lines.join(",\n")))
    }
}

/// The files, each from `own` if it is there and from `dir` otherwise.
struct Reader<'a> {
    dir: &'a Path,
    own: Option<&'a Path>,
}

impl Reader<'_> {
    /// The file, and whether it is the user's own.
    fn find(&self, name: &str) -> Result<Option<(Vec<u8>, bool)>> {
        for (dir, own) in [(self.own, true), (Some(self.dir), false)] {
            let Some(path) = dir.map(|d| d.join(name)) else { continue };
            match std::fs::read(&path) {
                Ok(f) => return Ok(Some((f, own))),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(io(&path, e)),
            }
        }
        Ok(None)
    }

    fn file(&self, name: &str) -> Result<Vec<u8>> {
        self.find(name)?.map(|f| f.0).ok_or_else(|| Error(format!("{} is missing", self.dir.join(name).display())))
    }

    fn json(&self, name: &str) -> Result<Value> {
        serde_json::from_slice(&self.file(name)?).map_err(|e| Error(format!("{name}: {e}")))
    }

    fn list(&self, name: &str) -> Result<Vec<Value>> {
        match self.json(name)? {
            Value::Array(l) => Ok(l),
            _ => err(format!("{name}: no list")),
        }
    }

    /// The picture `name`, as one like the original, whatever PNG the user's own is.
    fn picture(&self, name: &str) -> Result<Picture> {
        let (file, own) = self.find(name)?.ok_or_else(|| Error(format!("{} is missing", self.dir.join(name).display())))?;
        let named = |e: Error| Error(format!("{name}: {e}"));
        let original = |f: &[u8]| Picture::from_png(f).map_err(named)?.ok_or_else(|| Error(format!("{name}: not as it was taken out")));
        if !own {
            return original(&file);
        }
        let like = original(&Reader { dir: self.dir, own: None }.file(name)?)?;
        Picture::from_any_png(&file, &like, None).map_err(named)
    }
}

fn numbers<T: TryFrom<i64>>(v: &Value) -> Result<Vec<T>> {
    let one = |x: &Value| x.as_i64().and_then(|x| T::try_from(x).ok());
    v.as_array().and_then(|l| l.iter().map(one).collect()).ok_or_else(|| Error(format!("no list of numbers: {v}")))
}

/// A block: how many entries, the table of where their parts are (0 for one that isn't there), the parts.
///
/// Where the block's place is too small, the table stays and the parts go to the cartridge's end: the game only wants them one
/// behind the other.
fn put_block(rom: &mut Vec<u8>, base: usize, end: usize, count: usize, parts: &[Vec<u8>]) {
    let table = 4 + 4 * (parts.len() + 1);
    let total: usize = parts.iter().map(Vec::len).sum();
    let mut to = base + table;
    if to + total > end {
        to = rom.len().next_multiple_of(16);
    }
    rom[base..base + 4].copy_from_slice(&(count as u32).to_be_bytes());
    for (k, p) in parts.iter().map(Some).chain([None]).enumerate() {
        let offset = if p.is_some_and(Vec::is_empty) { 0 } else { (to - base) as u32 };
        rom[base + 4 + 4 * k..base + 8 + 4 * k].copy_from_slice(&offset.to_be_bytes());
        let p = p.map_or(&[][..], |p| p);
        rom.resize(rom.len().max(to + p.len()), 0);
        rom[to..to + p.len()].copy_from_slice(p);
        to += p.len();
    }
}

/// The cartridge the files of `dir` make, those of `own` in place of theirs.
pub fn cartridge(dir: &Path, own: Option<&Path>) -> Result<Vec<u8>> {
    let from = Reader { dir, own };
    let mut rom = vec![0; SIZE];
    let manifest = from.json(MANIFEST)?;
    for (k, name) in ["bus", "clock"].iter().enumerate() {
        let n = manifest[*name].as_u64().ok_or_else(|| Error(format!("{MANIFEST}: no {name}")))? as u32;
        rom[FIRST][4 * k..4 * k + 4].copy_from_slice(&n.to_be_bytes());
    }
    let data = from.file("data.bin")?;
    if data.len() != DATA.len() {
        return err(format!("data.bin: {} bytes, not {}", data.len(), DATA.len()));
    }
    rom[DATA].copy_from_slice(&data);
    put_tracks(&mut rom, &from)?;
    put_sounds(&mut rom, &from)?;
    let parts = read_textures(&from)?;
    put_block(&mut rom, TEXTURE_BLOCK, SPLINE_BLOCK, parts.len() / 2, &parts);
    let parts = read_splines(&from)?;
    put_block(&mut rom, SPLINE_BLOCK, SPRITE_BLOCK, parts.len(), &parts);
    let parts = read_sprites(&from)?;
    put_block(&mut rom, SPRITE_BLOCK, MODEL_BLOCK, parts.len(), &parts);
    let parts = read_models(&from)?;
    put_block(&mut rom, MODEL_BLOCK, SIZE, parts.len() / 2, &parts);
    Ok(rom)
}

/// The files `NAME.EXTENSION` with numbers for names, from 0 as far as they go.
fn numbered<T>(mut each: impl FnMut(usize) -> Result<Option<T>>) -> Result<Vec<T>> {
    let mut out = vec![];
    while let Some(x) = each(out.len())? {
        out.push(x);
    }
    Ok(out)
}

// Tracks.

const TRACK_LIST: &str = "tracks.json";

/// Where each name is, and how many bytes there are for it with the 0 at its end. They stay where they are: the program names each.
fn track_names(rom: &[u8]) -> Vec<Range<usize>> {
    let mut from = TRACK_NAMES;
    let mut next = || {
        let length = rom[from..].iter().position(|&b| b == 0).unwrap_or(0);
        let place = from..(from + length + 1).next_multiple_of(4);
        from = place.end;
        place
    };
    (0..TRACK_COUNT).map(|_| next()).collect()
}

fn tracks(rom: &[u8], out: &Writer) -> Result<()> {
    let line = |(i, name): (usize, Range<usize>)| {
        let t = TRACKS + 12 * i;
        let text = std::str::from_utf8(&rom[name]).map_err(|e| Error(format!("the name of track {i}: {e}")))?.trim_end_matches('\0');
        let [nth, planet, champion, _] = rom[t + 8..t + 12] else { unreachable!() };
        Ok(json!({ "name": text, "model": be32(rom, t)?, "spline": be32(rom, t + 4)?, "planet": planet, "of_planet": nth, "champion": champion }))
    };
    out.list(TRACK_LIST, &track_names(rom).into_iter().enumerate().map(line).collect::<Result<Vec<_>>>()?)
}

fn put_tracks(rom: &mut [u8], from: &Reader) -> Result<()> {
    let list = from.list(TRACK_LIST)?;
    if list.len() != TRACK_COUNT {
        return err(format!("{TRACK_LIST}: {} tracks, not {TRACK_COUNT}", list.len()));
    }
    for (i, (v, place)) in list.iter().zip(track_names(rom)).enumerate() {
        let named = |what: &str| Error(format!("{TRACK_LIST}, track {i}: {what}"));
        let number = |name: &str| v[name].as_u64().and_then(|n| u32::try_from(n).ok()).ok_or_else(|| named(name));
        let byte = |name: &str| number(name).and_then(|n| u8::try_from(n).map_err(|_| named(name)));
        let t = TRACKS + 12 * i;
        rom[t..t + 4].copy_from_slice(&number("model")?.to_be_bytes());
        rom[t + 4..t + 8].copy_from_slice(&number("spline")?.to_be_bytes());
        rom[t + 8..t + 11].copy_from_slice(&[byte("of_planet")?, byte("planet")?, byte("champion")?]);
        let name = v["name"].as_str().ok_or_else(|| named("name"))?;
        if !name.is_ascii() || name.len() >= place.len() {
            return Err(named(&format!("the name can have {} letters, without accents", place.len() - 1)));
        }
        let end = place.start + name.len();
        rom[place.start..end].copy_from_slice(name.as_bytes());
        rom[end..place.end].fill(0);
    }
    Ok(())
}

// Textures. Their format and size are in the models that use them.

fn textures(blocks: &Blocks, out: &Writer) -> Result<()> {
    let mut stated: Vec<Vec<(u16, u16, u16)>> = vec![vec![]; blocks.textures.count];
    let mut users: Vec<std::collections::BTreeSet<usize>> = vec![Default::default(); blocks.textures.count];
    for i in 0..blocks.models.count {
        for r in blocks.model(i)?.texture_refs() {
            if let Some(s) = stated.get_mut(r.index) {
                s.push((r.format, r.width, r.height));
                users[r.index].insert(i);
            }
        }
    }
    for (i, stated) in stated.iter().enumerate() {
        let t = blocks.texture(i);
        let suits = |&(f, w, h): &(u16, u16, u16)| {
            let (f, w, h) = (Format::from_code(f)?, usize::from(w), usize::from(h));
            match fit(f, w, h, t.pixels.len()) {
                Fit::Exact => Some((1, f, w, h)),
                Fit::Mipmaps { levels } => Some((levels, f, w, h)),
                Fit::Mismatch => None,
            }
        };
        let (levels, format, mut width, mut height) =
            stated.iter().filter_map(suits).min_by_key(|s| s.0).unwrap_or_else(|| looks_like(t.pixels, t.palette.map_or(0, <[u8]>::len)));
        let mut from = 0;
        for level in 0..levels {
            let size = format.level_size(width, height);
            let texels = t.pixels.get(from..from + size).unwrap_or(&[]).to_vec();
            let p = Picture { format, width, height, palette: t.palette.unwrap_or(&[]).to_vec(), texels };
            out.file(&level_name(i, level), &p.to_png().map_err(|e| Error(format!("texture {i}: {e}")))?)?;
            (from, width, height) = (from + size, (width / 2).max(1), (height / 2).max(1));
        }
    }
    // (To find one's way, nothing reads it.)
    let users: Vec<Value> = users.iter().enumerate().map(|(i, u)| json!({ "texture": i, "models": u })).collect();
    out.list("textures/used-by.json", &users)
}

fn level_name(i: usize, level: usize) -> String {
    if level == 0 { format!("textures/{i:04}.png") } else { format!("textures/{i:04}.{level}.png") }
}

/// A texture no model uses, so that nothing says what size it is: the width that makes its rows most alike.
fn looks_like(texels: &[u8], palette: usize) -> (usize, Format, usize, usize) {
    let format = match palette {
        32 => Format::Ci4,
        512 => Format::Ci8,
        _ => Format::I8,
    };
    let unlike = |stride: usize| -> usize { (stride..texels.len()).filter(|&k| texels[k] != texels[k - stride]).count() * 1000 / (texels.len() - stride).max(1) };
    // (No strips: a picture four times as long as wide at the most.)
    let suits = |stride: usize| {
        let (w, h) = (stride * 8 / format.bits(), texels.len() / stride);
        texels.len() % stride == 0 && w.max(h) <= 4 * w.min(h)
    };
    let stride = [8, 16, 32, 64, 128].into_iter().filter(|&s| suits(s)).min_by_key(|&s| unlike(s)).unwrap_or(8);
    (1, format, stride * 8 / format.bits(), texels.len() / stride)
}

/// As many textures the game has a place for (`NOTES.md`): behind the originals there is room for some of one's own.
pub const MOST_TEXTURES: usize = 1700;

/// The highest number of the user's own textures.
fn last_own(from: &Reader) -> Option<usize> {
    let all = std::fs::read_dir(from.own?.join("textures")).ok()?;
    all.flatten().filter_map(|f| f.file_name().to_str()?.strip_suffix(".png")?.parse().ok()).max()
}

/// (Texels, palette) of each: those that were taken out, then the user's own beyond them, which are in the form they are to have
/// ([`Picture::to_png`]). A number left out between these gets a texture that is next to nothing, as the game wants each to be there.
fn read_textures(from: &Reader) -> Result<Vec<Vec<u8>>> {
    let mut out = first_textures(from)?;
    let first = out.len() / 2;
    for i in first..last_own(from).map_or(first, |n| (n + 1).max(first)) {
        let name = level_name(i, 0);
        if i >= MOST_TEXTURES {
            return err(format!("{name}: the game has room for textures up to {}", MOST_TEXTURES - 1));
        }
        match from.find(&name)? {
            Some((file, _)) => {
                let p = Picture::from_png(&file).map_err(|e| Error(format!("{name}: {e}")))?.ok_or_else(|| Error(format!("{name}: a new texture has to be a picture with 16 or 256 colours")))?;
                out.extend([p.texels, p.palette]);
            }
            None => out.extend([vec![0; 8], vec![]]),
        }
    }
    Ok(out)
}

fn first_textures(from: &Reader) -> Result<Vec<Vec<u8>>> {
    let each = |i: usize| {
        let name = level_name(i, 0);
        let Some((file, own)) = from.find(&name)?.filter(|f| !f.1 || from.dir.join(&name).is_file()) else { return Ok(None) };
        let first = from.picture(&name)?;
        let mut texels = first.texels;
        for level in 1.. {
            let name = level_name(i, level);
            let Some((small, small_own)) = from.find(&name)? else { break };
            if own || small_own {
                // The smaller versions share the first one's colours; what the user hasn't made is made from the first.
                let like = Reader { dir: from.dir, own: None }.picture(&name)?;
                let source = if small_own { &small } else { &file };
                let colours = (!first.palette.is_empty()).then_some(&first.palette[..]);
                texels.extend(Picture::from_any_png(source, &like, colours).map_err(|e| Error(format!("{name}: {e}")))?.texels);
            } else {
                texels.extend(from.picture(&name)?.texels);
            }
        }
        Ok(Some([texels, first.palette]))
    };
    Ok(numbered(each)?.into_iter().flatten().collect())
}

// Sprites: a picture, cut in pages that the RDP's memory can hold.

const SPRITE_LIST: &str = "sprites/sprites.json";

fn sprites(blocks: &Blocks, out: &Writer) -> Result<()> {
    let mut list = vec![];
    for i in 0..blocks.sprites.count {
        let named = |e: Error| Error(format!("sprite {i}: {e}"));
        let s = blocks.sprite(i)?;
        let format = s.format().ok_or_else(|| Error(format!("sprite {i}: format {:#x}", s.format_code)))?;
        let places = s.layout()?;
        let columns: Vec<usize> = places.iter().zip(&s.pages).filter(|(p, _)| p.1 == 0).map(|(_, g)| g.width.into()).collect();
        let rows: Vec<usize> = places.iter().zip(&s.pages).filter(|(p, _)| p.0 == 0).map(|(_, g)| g.height.into()).collect();
        list.push(json!({ "size": [s.width, s.height], "format": format.name(), "columns": columns, "rows": rows }));
        if !s.pages.is_empty() {
            out.file(&sprite_name(i), &joined(&s, format, &columns, &rows).and_then(|p| p.to_png()).map_err(named)?)?;
        }
    }
    out.list(SPRITE_LIST, &list)
}

fn sprite_name(i: usize) -> String {
    format!("sprites/{i:03}.png")
}

/// How many half bytes `x` texels are.
fn halves(format: Format, x: usize) -> usize {
    x * format.bits() / 4
}

/// How many half bytes of a page's row are to be had from the picture's: with the last column also what is behind its texels.
fn row_of_page(format: Format, left: usize, width: usize, whole: usize) -> usize {
    let texels = halves(format, width);
    if left + width < whole { texels } else { (2 * format.stride(width)).min(2 * format.stride(whole) - halves(format, left)) }
}

fn half(bytes: &[u8], k: usize) -> u8 {
    if k % 2 == 0 { bytes[k / 2] >> 4 } else { bytes[k / 2] & 0xF }
}

fn joined(s: &Sprite, format: Format, columns: &[usize], rows: &[usize]) -> Result<Picture> {
    let (width, height) = (columns.iter().sum(), rows.iter().sum());
    let stride = format.stride(width);
    let mut texels = vec![0; stride * height];
    let (mut top, mut pages) = (0, s.pages.iter());
    for &h in rows {
        let mut left = 0;
        for &w in columns {
            let page = pages.next().unwrap();
            let own = format.stride(w);
            if (usize::from(page.width), usize::from(page.height), page.texels.len()) != (w, h, own * h) {
                return err("pages that make no rows and columns");
            }
            for y in 0..h {
                for k in 0..row_of_page(format, left, w, width) {
                    let to = halves(format, left) + k;
                    texels[(top + y) * stride + to / 2] |= half(&page.texels[y * own..], k) << (4 * (1 - to % 2));
                }
            }
            left += w;
        }
        top += h;
    }
    Ok(Picture { format, width, height, palette: s.palette.unwrap_or(&[]).to_vec(), texels })
}

fn read_sprites(from: &Reader) -> Result<Vec<Vec<u8>>> {
    let list = from.list(SPRITE_LIST)?;
    let one = |(i, v): (usize, &Value)| {
        let (size, columns, rows): (Vec<u16>, Vec<usize>, Vec<usize>) = (numbers(&v["size"])?, numbers(&v["columns"])?, numbers(&v["rows"])?);
        let format = Format::ALL.into_iter().find(|f| v["format"] == f.name());
        let (Some(format), &[width, height]) = (format, &size[..]) else { return err("format or size") };
        let count = columns.len() * rows.len();
        let picture = if count > 0 { Some(from.picture(&sprite_name(i))?) } else { None };
        if picture.as_ref().is_some_and(|p| (p.format, p.width, p.height) != (format, columns.iter().sum(), rows.iter().sum())) {
            return err(format!("the picture isn't {} of {columns:?} x {rows:?}", format.name()));
        }
        let palette = picture.as_ref().map_or(&[][..], |p| &p.palette);
        let head = 0x14 + 8 * count;
        let first = head + palette.len();
        let mut out = vec![];
        out.extend(width.to_be_bytes());
        out.extend(height.to_be_bytes());
        out.extend([(format.code() >> 8) as u8, format.code() as u8, 0, 0]);
        out.extend(if palette.is_empty() { 0 } else { head as u32 }.to_be_bytes());
        out.extend((count as u16).to_be_bytes());
        out.extend([0, 32, 0, 0, 0, 0x14]);
        let mut texels = vec![];
        let mut top = 0;
        for &h in &rows {
            let mut left = 0;
            for &w in &columns {
                out.extend((w as u16).to_be_bytes());
                out.extend((h as u16).to_be_bytes());
                out.extend(((first + texels.len()) as u32).to_be_bytes());
                let p = picture.as_ref().unwrap();
                let (stride, own) = (format.stride(p.width), format.stride(w));
                for y in 0..h {
                    let mut row = vec![0; own];
                    for k in 0..row_of_page(format, left, w, p.width) {
                        row[k / 2] |= half(&p.texels[(top + y) * stride..], halves(format, left) + k) << (4 * (1 - k % 2));
                    }
                    texels.extend(row);
                }
                left += w;
            }
            top += h;
        }
        out.extend(palette);
        out.extend(texels);
        Ok(out)
    };
    list.iter().enumerate().map(|e| one(e).map_err(|x| Error(format!("sprite {}: {x}", e.0)))).collect()
}

// Splines.

fn spline_name(i: usize) -> String {
    format!("splines/{i:02}.json")
}

fn splines(blocks: &Blocks, out: &Writer) -> Result<()> {
    for i in 0..blocks.splines.count {
        let s = blocks.spline(i)?;
        let raw = blocks.splines.entry(i)[0].unwrap();
        let mut left = raw[12..16].to_vec();
        for (k, p) in s.points.iter().enumerate() {
            let links = &raw[16 + SPLINE_POINT_SIZE * k + 4..][..12];
            left.extend(&links[2 * p.next.len()..4]);
            left.extend(&links[4 + 2 * p.prev.len()..]);
        }
        out.text(&spline_name(i), &spline_text(&s, &left))?;
    }
    Ok(())
}

/// A path as the text of its file. `left`: the original's bytes where nothing is used; none for one's own.
pub fn spline_text(s: &Spline, left: &[u8]) -> String {
    // (`{:?}` is the shortest number that is this f32.)
    let mut t = format!("{{\n  \"unknown\": {},\n  \"segments\": {},\n  \"points\": [\n", s.unknown, s.segments);
    for (k, p) in s.points.iter().enumerate() {
        let end = if k + 1 < s.points.len() { "," } else { "" };
        writeln!(
            t,
            "    {{\"next\": {:?}, \"prev\": {:?}, \"position\": {:?}, \"normal\": {:?}, \"handles\": {:?}, \"ids\": {:?}}}{end}",
            p.next, p.prev, p.position, p.normal, p.handles, p.ids
        )
        .unwrap();
    }
    let left: String = left.iter().map(|b| format!("{b:02x}")).collect();
    write!(t, "  ]{}\n}}\n", if left.is_empty() { String::new() } else { format!(",\n  \"leftovers\": \"{left}\"") }).unwrap();
    t
}

/// The path in the text of its file.
pub fn spline_of(text: &str) -> Result<Spline> {
    let v: Value = serde_json::from_str(text).map_err(|e| Error(e.to_string()))?;
    Spline::parse(&spline_bytes(&v)?)
}

/// (`leftovers`: what the original has where nothing is used, so that it can be made again as it was. Not needed.)
fn spline_bytes(v: &Value) -> Result<Vec<u8>> {
    let text = v["leftovers"].as_str().unwrap_or("");
    let mut left = (0..text.len() / 2).map(|k| text.get(2 * k..2 * k + 2).and_then(|t| u8::from_str_radix(t, 16).ok()).unwrap_or(0));
    let mut unused = |out: &mut Vec<u8>, n: usize| out.extend((0..n).map(|_| left.next().unwrap_or(0)));
    let whole = |v: &Value| v.as_u64().and_then(|n| u32::try_from(n).ok()).ok_or_else(|| Error(format!("no number: {v}")));
    let points = v["points"].as_array().ok_or_else(|| Error("no points".into()))?;
    let mut out = vec![];
    for n in [whole(&v["unknown"])?, points.len() as u32, whole(&v["segments"])?] {
        out.extend(n.to_be_bytes());
    }
    unused(&mut out, 4);
    for p in points {
        let (next, prev, ids): (Vec<u16>, Vec<u16>, Vec<i16>) = (numbers(&p["next"])?, numbers(&p["prev"])?, numbers(&p["ids"])?);
        if next.len() > 2 || prev.len() > 4 || ids.len() != 10 || next.iter().chain(&prev).any(|&k| usize::from(k) >= points.len()) {
            return err(format!("the links of a point: {next:?} {prev:?} {ids:?}"));
        }
        [next.len(), prev.len()].iter().for_each(|&n| out.extend((n as u16).to_be_bytes()));
        for (l, room) in [(&next, 2), (&prev, 4)] {
            l.iter().for_each(|n| out.extend(n.to_be_bytes()));
            unused(&mut out, 2 * (room - l.len()));
        }
        for three in [&p["position"], &p["normal"], &p["handles"][0], &p["handles"][1]] {
            for k in 0..3 {
                let n = three[k].as_f64().ok_or_else(|| Error(format!("no three numbers: {three}")))?;
                out.extend((n as f32).to_be_bytes());
            }
        }
        ids.iter().for_each(|n| out.extend(n.to_be_bytes()));
    }
    Ok(out)
}

fn read_splines(from: &Reader) -> Result<Vec<Vec<u8>>> {
    numbered(|i| {
        let name = spline_name(i);
        if from.find(&name)?.is_none() {
            return Ok(None);
        }
        spline_bytes(&from.json(&name)?).map(Some).map_err(|e| Error(format!("{name}: {e}")))
    })
}

// Models, as they are in memory before their addresses are made: an editable form is still to come.

const MODEL_LIST: &str = "models/models.json";

fn models(blocks: &Blocks, out: &Writer) -> Result<()> {
    let mut list = vec![];
    for i in 0..blocks.models.count {
        let m = blocks.model(i)?;
        let raw = blocks.models.entry(i)[1].unwrap();
        let packed = lzss::parse_comp(raw).map(|c| c.stream.len() - lzss::decompress(c.stream).unwrap().consumed);
        // (How many bytes there are behind the packed ones.)
        list.push(json!({ "kind": String::from_utf8_lossy(m.tag()), "packed": packed }));
        out.file(&format!("models/{i:03}.bin"), &m.data)?;
        out.file(&format!("models/{i:03}.mask"), m.mask)?;
    }
    out.list(MODEL_LIST, &list)
}

/// (Mask, model) of each. The user's own aren't packed: the game takes them either way.
fn read_models(from: &Reader) -> Result<Vec<Vec<u8>>> {
    let list = from.list(MODEL_LIST)?;
    let mut models = vec![];
    for (i, v) in list.iter().enumerate() {
        let name = format!("models/{i:03}.bin");
        let (data, own) = from.find(&name)?.ok_or_else(|| Error(format!("{name} is missing")))?;
        let mask = from.file(&format!("models/{i:03}.mask"))?;
        if data.len() % 4 != 0 || mask.len() != (data.len() / 4).div_ceil(32) * 4 {
            return err(format!("{name}: {} bytes with a mask of {}", data.len(), mask.len()));
        }
        models.push((mask, data, v["packed"].as_u64().filter(|_| !own)));
    }
    let next = std::sync::atomic::AtomicUsize::new(0);
    let pack = || {
        let mut done = vec![];
        while let Some((_, data, packed)) = models.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed)) {
            let Some(spare) = packed else { continue };
            let mut out = b"CompWolf".to_vec();
            out.extend((data.len() as u32).to_be_bytes());
            out.extend(lzss::compress(data));
            out.resize(out.len() + *spare as usize, 0);
            done.push((data.as_ptr(), out));
        }
        done.into_iter().map(|(p, out)| (p as usize, out)).collect::<Vec<_>>()
    };
    let packed: std::collections::HashMap<usize, Vec<u8>> =
        std::thread::scope(|s| (0..6).map(|_| s.spawn(pack)).collect::<Vec<_>>().into_iter().flat_map(|t| t.join().unwrap()).collect());
    Ok(models.iter().flat_map(|(mask, data, _)| [mask.clone(), packed.get(&(data.as_ptr() as usize)).unwrap_or(data).clone()]).collect())
}

// Sounds.

fn sounds(rom: &[u8], out: &Writer) -> Result<()> {
    let write = |name: &str, bank: usize, samples: usize| {
        let b = Bank::parse(&rom[bank..], &rom[samples..]).map_err(|e| Error(format!("{name}: {e}")))?;
        for (k, w) in b.waves.iter().enumerate() {
            out.file(&format!("{name}/{k:03}.wav"), &w.to_wav())?;
        }
        let list: Vec<Value> = b.sounds.iter().map(|s| json!({ "file": format!("{:03}.wav", s.wave), "fade": s.fade })).collect();
        out.list(&format!("{name}/bank.json"), &list)
    };
    write("sounds/main", MAIN_BANK, MAIN_SAMPLES)?;
    for (table, pairs, samples, count) in BANKS {
        for k in 0..count {
            write(&bank_name(table, k), be32(rom, pairs + 8 * k)? as usize, be32(rom, samples + 4 * k)? as usize)?;
        }
    }
    Ok(())
}

fn read_bank(from: &Reader, name: &str) -> Result<(Vec<u8>, Vec<u8>)> {
    let list = from.list(&format!("{name}/bank.json"))?;
    let mut files: Vec<String> = vec![];
    let mut b = Bank::default();
    for v in &list {
        let (Some(file), Some(fade)) = (v["file"].as_str(), v["fade"].as_i64().and_then(|f| i32::try_from(f).ok())) else {
            return err(format!("{name}/bank.json: {v}"));
        };
        let wave = files.iter().position(|f| f == file).unwrap_or(files.len());
        if wave == files.len() {
            files.push(file.into());
            let w = Wave::from_wav(&from.file(&format!("{name}/{file}"))?).map_err(|e| Error(format!("{name}/{file}: {e}")))?;
            b.waves.push(w.ok_or_else(|| Error(format!("{name}/{file}: a sound of one's own, which isn't possible yet")))?);
        }
        b.sounds.push(Sound { wave, fade });
    }
    b.build()
}

/// The main bank, its samples; then for each table all its banks, all their samples. Their addresses go in the tables.
fn put_sounds(rom: &mut [u8], from: &Reader) -> Result<()> {
    let (bank, samples) = read_bank(from, "sounds/main")?;
    if MAIN_BANK + bank.len() != MAIN_SAMPLES {
        return err("sounds/main: the main bank can't have more or fewer sounds");
    }
    let mut to = MAIN_BANK;
    let mut put = |rom: &mut [u8], part: &[u8]| -> Result<[u32; 2]> {
        let place = to..to + part.len();
        if place.end > TEXTURE_BLOCK {
            return err("more sounds than there is room for");
        }
        rom[place.clone()].copy_from_slice(part);
        to = place.end;
        Ok([place.start as u32, place.end as u32])
    };
    let set = |rom: &mut [u8], at: usize, v: u32| rom[at..at + 4].copy_from_slice(&v.to_be_bytes());
    put(rom, &bank)?;
    put(rom, &samples)?;
    for (table, pairs, places, count) in BANKS {
        let banks = (0..count).map(|k| read_bank(from, &bank_name(table, k))).collect::<Result<Vec<_>>>()?;
        for (k, b) in banks.iter().enumerate() {
            let [start, end] = put(rom, &b.0)?;
            set(rom, pairs + 8 * k, start);
            set(rom, pairs + 8 * k + 4, end);
        }
        for (k, b) in banks.iter().enumerate() {
            let [start, _] = put(rom, &b.1)?;
            set(rom, places + 4 * k, start);
        }
    }
    Ok(())
}
