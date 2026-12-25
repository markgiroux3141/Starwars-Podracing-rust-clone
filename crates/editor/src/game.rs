//! The game's data as the game itself gets it: a cartridge made of the folder `assets`, with the files of `custom` over it.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use assets::picture::Picture;
use assets::track::Track;
use assets::{Blocks, Format, Spline};
use serde_json::Value;

use crate::change::Look;

/// A picture, four bytes a dot.
pub struct Image {
    pub width: usize,
    pub height: usize,
    pub rgba: Vec<u8>,
}

/// One of the game's 25 places for a track.
#[derive(Clone, Debug)]
pub struct Place {
    pub name: String,
    /// The original's name.
    pub first_name: String,
    pub model: usize,
    pub spline: usize,
    pub planet: u8,
    pub course: u8,
    /// There is a model or a path of one's own in `custom` for it.
    pub own: bool,
}

pub const TRACK_LIST: &str = "tracks.json";

pub const PLANETS: [&str; 8] = ["Tatooine", "Ando Prime", "Aquilaris", "Ord Ibanna", "Baroonda", "Mon Gazza", "Oovo IV", "Malastare"];

type Pictures = Mutex<HashMap<(u32, u16, u16, u16), Option<Arc<Image>>>>;

pub struct Game {
    pub assets: PathBuf,
    pub custom: PathBuf,
    pub places: Vec<Place>,
    cartridge: Vec<u8>,
    pictures: Pictures,
    /// Textures of one's own models, numbered from [`OWN`] on until a track with them is saved.
    own: Mutex<Vec<Picture>>,
}

/// No texture in the files has such a number.
pub const OWN: u32 = 10_000;
/// What some materials of the originals have for a texture: none (the game then has no picture for it, `func_800304AC`).
pub const NO_TEXTURE: u32 = 0xFF_FFFF;

type Outcome<T> = Result<T, String>;

fn text(e: impl std::fmt::Display) -> String {
    e.to_string()
}

impl Game {
    pub fn open(assets: &Path, custom: &Path) -> Outcome<Game> {
        if !assets::folder::is_there(assets).map_err(text)? {
            return Err(format!("The game's data isn't in {} yet. Start racer once with your own ROM: it makes the folder.", assets.display()));
        }
        let cartridge = assets::folder::cartridge(assets, custom.is_dir().then_some(custom)).map_err(text)?;
        let mut game = Game { assets: assets.into(), custom: custom.into(), places: vec![], cartridge, pictures: Pictures::default(), own: Mutex::default() };
        game.places = game.read_places()?;
        Ok(game)
    }

    fn read_places(&self) -> Outcome<Vec<Place>> {
        let file = [&self.custom, &self.assets].map(|d| d.join(TRACK_LIST)).into_iter().find(|f| f.is_file()).ok_or("there is no tracks.json")?;
        let read = |file: &Path| -> Outcome<Value> { std::fs::read_to_string(file).map_err(text).and_then(|t| serde_json::from_str(&t).map_err(text)).map_err(|e| format!("{}: {e}", file.display())) };
        let (list, first) = (read(&file)?, read(&self.assets.join(TRACK_LIST))?);
        let name = |t: &Value| t["name"].as_str().unwrap_or("?").trim_start_matches('~').to_string();
        let number = |v: &Value, name: &str| v[name].as_u64().ok_or_else(|| format!("{}: a track without \"{name}\"", file.display()));
        list.as_array()
            .into_iter()
            .flatten()
            .enumerate()
            .map(|(k, t)| {
                let (model, spline) = (number(t, "model")? as usize, number(t, "spline")? as usize);
                Ok(Place {
                    name: name(t),
                    first_name: name(&first[k]),
                    model,
                    spline,
                    planet: number(t, "planet")? as u8,
                    course: number(t, "of_planet")? as u8,
                    own: self.custom.join(model_name(model, "bin")).is_file() || self.custom.join(spline_name(spline)).is_file(),
                })
            })
            .collect()
    }

    fn blocks(&self) -> Outcome<Blocks<'_>> {
        Blocks::read(&self.cartridge).map_err(text)
    }

    /// The model and the race's path of the track in the place `n`, as changed so far.
    pub fn track(&self, n: usize) -> Outcome<(Track, Spline)> {
        self.read_track(n, &[&self.custom, &self.assets])
    }

    /// The same as the game came with them.
    pub fn original(&self, n: usize) -> Outcome<(Track, Spline)> {
        self.read_track(n, &[&self.assets])
    }

    fn read_track(&self, n: usize, from: &[&PathBuf]) -> Outcome<(Track, Spline)> {
        let place = self.places.get(n).ok_or_else(|| format!("there is no track {n}"))?;
        let read = |name: &str| {
            let file = from.iter().map(|d| d.join(name)).find(|f| f.is_file()).ok_or_else(|| format!("{name} is missing"))?;
            std::fs::read(&file).map_err(|e| format!("{}: {e}", file.display()))
        };
        let (model, mask, path) = (read(&model_name(place.model, "bin"))?, read(&model_name(place.model, "mask"))?, read(&spline_name(place.spline))?);
        let track = Track::read(&model, &mask).map_err(|e| format!("the model of {}: {e}", place.name))?;
        let path = assets::folder::spline_of(&String::from_utf8_lossy(&path)).map_err(|e| format!("the path of {}: {e}", place.name))?;
        Ok((track, path))
    }

    /// Looks again which tracks have files of one's own, and what they are called.
    pub fn look_again(&mut self) {
        if let Ok(places) = self.read_places() {
            self.places = places;
        }
    }

    /// The number for a texture of one's own; the same for the same one.
    pub fn own_texture(&self, p: Picture) -> u32 {
        let mut all = self.own.lock().unwrap();
        let at = all.iter().position(|q| *q == p).unwrap_or_else(|| {
            all.push(p);
            all.len() - 1
        });
        OWN + at as u32
    }

    pub(crate) fn own_picture(&self, index: u32) -> Option<Picture> {
        self.own.lock().unwrap().get(index.checked_sub(OWN)? as usize).cloned()
    }

    /// How many textures the game came with.
    pub fn first_textures(&self) -> usize {
        let all = std::fs::read_dir(self.assets.join("textures")).into_iter().flatten().flatten();
        all.filter_map(|f| f.file_name().to_str()?.strip_suffix(".png")?.parse::<usize>().ok()).max().map_or(0, |n| n + 1)
    }

    /// The files of `custom` are others now, textures too.
    pub(crate) fn read_again(&mut self) -> Outcome<()> {
        self.cartridge = assets::folder::cartridge(&self.assets, self.custom.is_dir().then_some(&*self.custom)).map_err(text)?;
        self.pictures.lock().unwrap().clear();
        Ok(())
    }

    /// One use of each texture in the game's tracks (or in one of them), by number.
    pub fn looks(&self, tracks: &[usize]) -> Vec<Look> {
        let mut all: BTreeMap<u32, HashMap<Look, usize>> = BTreeMap::new();
        for &n in tracks {
            let Ok((track, _)) = self.track(n) else { continue };
            for id in track.reached() {
                if let Some(look) = Look::of(&track, id).filter(|l| self.dots(l.texture.index, l.texture.format, l.texture.width, l.texture.height).is_some()) {
                    *all.entry(look.texture.index).or_default().entry(look).or_default() += 1;
                }
            }
        }
        // (The most usual one; of two as usual, always the same.)
        all.into_values().filter_map(|uses| uses.into_iter().max_by_key(|(l, n)| (*n, std::cmp::Reverse((l.texture.words, l.words, l.drawing)))).map(|u| u.0)).collect()
    }

    pub fn textures(&self) -> usize {
        self.blocks().map_or(0, |b| b.textures.count)
    }

    /// The picture a texture of a model names, as large and in the form the model says.
    pub fn picture(&self, t: &assets::track::Texture) -> Option<Arc<Image>> {
        self.dots(t.index, t.format, t.width, t.height)
    }

    pub fn picture_of(&self, look: &Look) -> Option<Arc<Image>> {
        let t = &look.texture;
        self.dots(t.index, t.format, t.width, t.height)
    }

    pub fn dots(&self, index: u32, format: u16, width: u16, height: u16) -> Option<Arc<Image>> {
        let key = (index, format, width, height);
        if let Some(there) = self.pictures.lock().unwrap().get(&key) {
            return there.clone();
        }
        let made = || {
            if let Some(p) = self.own_picture(index) {
                let palette = (!p.palette.is_empty()).then_some(&p.palette[..]);
                let rgba = assets::decode(p.format, p.width, p.height, assets::Texture { pixels: &p.texels, palette }).ok()?;
                return Some(Arc::new(Image { width: p.width, height: p.height, rgba }));
            }
            let b = self.blocks().ok()?;
            let format = Format::from_code(format)?;
            let (width, height) = (width as usize, height as usize);
            if index as usize >= b.textures.count || width == 0 || height == 0 {
                return None;
            }
            let rgba = assets::decode(format, width, height, b.texture(index as usize)).ok()?;
            Some(Arc::new(Image { width, height, rgba }))
        };
        let made = made();
        self.pictures.lock().unwrap().insert(key, made.clone());
        made
    }
}

pub fn model_name(i: usize, kind: &str) -> String {
    format!("models/{i:03}.{kind}")
}

pub fn spline_name(i: usize) -> String {
    format!("splines/{i:02}.json")
}
