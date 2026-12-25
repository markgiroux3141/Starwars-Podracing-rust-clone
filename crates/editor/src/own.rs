//! Tracks of one's own: each a folder `custom/tracks/<name>/` with its [`Recipe`]. One that is in the game has its files in the place of
//! an original there, made anew each time it is saved.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use assets::folder::{spline_text, MOST_TEXTURES};
use assets::track::{Item, Layout, Track};
use serde_json::Value;

use crate::bake::{bake, Baked, Shelf};
use crate::document::{told, write, Document, OldFiles};
use crate::game::{model_name, spline_name, Game, NO_TEXTURE, OWN, TRACK_LIST};
use crate::recipe::{Outcome, Recipe, Source};
use crate::scenery;

const FOLDER: &str = "tracks";
const FILE: &str = "track.json";
/// Beside it: the number of the place the track has in the game now.
const IN_GAME: &str = "in-game.txt";

/// The path of the flight before a race, by planet and course (`FLIGHTS`, `func_8005E1A4`).
fn flight_of(planet: u8, course: u8) -> Option<usize> {
    const ALL: [&[usize]; 8] = [&[25, 45], &[17, 30, 31, 46], &[34, 82, 48], &[36, 38, 40], &[83, 88, 89, 47], &[56, 57, 84], &[41, 42, 43], &[35, 59, 62]];
    ALL.get(planet as usize)?.get(course as usize).copied()
}

/// One of the tracks there are.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    /// Its folder in `custom/tracks`.
    pub folder: String,
    pub name: String,
    /// The place it has in the game now.
    pub in_game: Option<usize>,
    /// Why it can't be opened.
    pub fault: Option<String>,
}

fn folder(game: &Game, name: &str) -> PathBuf {
    game.custom.join(FOLDER).join(name)
}

/// All tracks of one's own, by their folders' names.
pub fn list(game: &Game) -> Vec<Entry> {
    let all = std::fs::read_dir(game.custom.join(FOLDER)).into_iter().flatten().flatten();
    let mut out: Vec<Entry> = all
        .filter(|d| d.path().join(FILE).is_file())
        .map(|d| {
            let folder = d.file_name().to_string_lossy().into_owned();
            let recipe = read(game, &folder);
            Entry { name: recipe.as_ref().map_or(folder.clone(), |r| r.name.clone()), in_game: in_game(game, &folder), fault: recipe.err(), folder }
        })
        .collect();
    out.sort_by_key(|e| e.folder.to_lowercase());
    out
}

fn read(game: &Game, name: &str) -> Outcome<Recipe> {
    let file = folder(game, name).join(FILE);
    let recipe = std::fs::read_to_string(&file).map_err(told(&file)).and_then(|t| Recipe::of(&t).map_err(told(&file)))?;
    let known = [recipe.place, recipe.sky].iter().chain(recipe.named().map(|c| &c.track)).chain(recipe.things.iter().filter_map(|t| if let Source::Original { track, .. } = &t.source { Some(track) } else { None })).all(|&t| t < game.places.len());
    if known { Ok(recipe) } else { Err(format!("{}: there are only {} tracks", file.display(), game.places.len())) }
}

fn in_game(game: &Game, name: &str) -> Option<usize> {
    let place: usize = std::fs::read_to_string(folder(game, name).join(IN_GAME)).ok()?.trim().parse().ok()?;
    // (Somebody may have cleared the files away meanwhile.)
    game.places.get(place).filter(|p| p.own).map(|_| place)
}

/// The track that has this place in the game.
pub fn who_has(game: &Game, place: usize) -> Option<Entry> {
    list(game).into_iter().find(|e| e.in_game == Some(place))
}

/// Letters the game's names can have, as many as fit where the original's was.
pub fn game_name(name: &str, first: &str) -> String {
    // (Room to the next multiple of 4, with a 0 at the end; two marks go before each name.)
    let room = (first.len() + 1).next_multiple_of(4) - 1;
    let marks = first.len() - first.trim_start_matches('~').len();
    let plain: String = name.chars().filter(|c| c.is_ascii_graphic() && *c != '~' || *c == ' ').collect();
    let short: String = plain.trim().chars().take(room - marks).collect();
    let short = if short.trim().is_empty() { "My track" } else { short.trim_end() };
    format!("{}{short}", "~".repeat(marks))
}

/// A name that no track has yet.
fn free_name(game: &Game) -> String {
    let names: Vec<String> = list(game).into_iter().map(|e| e.name.to_lowercase()).collect();
    (1..).map(|k| if k == 1 { "My track".to_string() } else { format!("My track {k}") }).find(|n| !names.contains(&n.to_lowercase())).unwrap()
}

/// A track of one's own that is open.
pub struct Own {
    pub doc: Document<Recipe>,
    /// As it was when it was made last; stays while the recipe can't be made.
    pub baked: Baked,
    /// None until it is saved for the first time.
    pub folder: Option<String>,
    pub in_game: Option<usize>,
}

/// What saving did.
#[derive(Clone, Debug, PartialEq)]
pub enum Saved {
    InGame,
    /// Only the recipe is kept: the game couldn't take the track, for this reason.
    Kept(String),
}

impl Own {
    /// A simple round, not saved yet.
    pub fn new(game: &Game, shelf: &mut Shelf, place: usize, sky: usize) -> Outcome<Own> {
        let recipe = Recipe::new(&free_name(game), place, sky, shelf.coats(game, sky)?.usual());
        Own::unsaved(game, shelf, recipe)
    }

    /// One along the way of an original, with its scenery if wished, not saved yet.
    pub fn along(game: &Game, shelf: &mut Shelf, place: usize, like: usize, scenery: bool) -> Outcome<Own> {
        let mut recipe = Recipe::along(game, shelf, like, &free_name(game), place)?;
        if scenery {
            recipe = recipe.with_scenery(game, shelf, like)?;
        }
        Own::unsaved(game, shelf, recipe)
    }

    fn unsaved(game: &Game, shelf: &mut Shelf, recipe: Recipe) -> Outcome<Own> {
        let baked = bake(&recipe, game, shelf)?;
        let mut doc = Document::new(recipe.place, recipe);
        doc.is_new();
        Ok(Own { doc, baked, folder: None, in_game: None })
    }

    pub fn open(game: &Game, shelf: &mut Shelf, name: &str) -> Outcome<Own> {
        let recipe = read(game, name)?;
        let baked = bake(&recipe, game, shelf)?;
        // (A model may have been changed since the track went into the game.)
        let saved = std::fs::metadata(folder(game, name).join(IN_GAME)).and_then(|m| m.modified()).ok();
        let newer = recipe.things.iter().any(|t| if let Source::File(f) = &t.source { scenery::stamp(game, f).is_some_and(|s| saved.is_none_or(|t| s.0 > t)) } else { false });
        let mut doc = Document::new(recipe.place, recipe);
        if newer {
            doc.outside();
        }
        Ok(Own { doc, baked, folder: Some(name.into()), in_game: in_game(game, name) })
    }

    /// The recipe has changed.
    pub fn again(&mut self, game: &Game, shelf: &mut Shelf) -> Outcome<()> {
        self.doc.place = self.doc.now.place;
        self.baked = bake(&self.doc.now, game, shelf)?;
        Ok(())
    }

    /// The first reason why it can't go into the game.
    pub fn stopped(&self) -> Option<&str> {
        self.baked.problems.iter().find(|p| p.stops).map(|p| p.text.as_str())
    }

    /// Keeps the recipe, and puts the track into its place in the game (and out of the one it had).
    pub fn save(&mut self, game: &mut Game, shelf: &mut Shelf) -> Outcome<Saved> {
        self.doc.settle();
        let folder = self.folder_for(game)?;
        write(&folder.join(FILE), self.doc.now.text().as_bytes())?;
        self.doc.is_saved();
        self.again(game, shelf)?;
        if let Some(why) = self.stopped() {
            return Ok(Saved::Kept(why.into()));
        }
        let old = OldFiles::new(&game.custom);
        let to = self.doc.now.place;
        let mut track = self.baked.track.clone();
        let made = match number_textures(game, &mut track, to)? {
            Ok(made) => made,
            Err(why) => return Ok(Saved::Kept(why)),
        };
        let (model, mask) = track.write(Layout::Packed).map_err(|e| format!("The track can't be written: {e}"))?;
        // (What is written has to be readable: better to know now than in the game.)
        Track::read(&model, &mask).map_err(|e| format!("The track can't be written: {e}"))?;
        if self.in_game.is_some_and(|p| p != to) {
            self.take_out(game)?;
        }
        if let Some(other) = who_has(game, to).filter(|e| Some(&e.folder) != self.folder.as_ref()) {
            let mark = self::folder(game, &other.folder).join(IN_GAME);
            std::fs::remove_file(&mark).map_err(told(&mark))?;
        }
        let place = game.places[to].clone();
        let flight = flight_of(place.planet, place.course).ok_or("this place has no flight before the race")?;
        // (First what the model needs: a race may be started at any moment.)
        for (n, file) in &made {
            old.put(&game.custom, &texture_name(*n), Some(file))?;
        }
        old.put(&game.custom, &model_name(place.model, "bin"), Some(&model))?;
        old.put(&game.custom, &model_name(place.model, "mask"), Some(&mask))?;
        old.put(&game.custom, &spline_name(place.spline), Some(&spline_text(&self.baked.path, &[]).into_bytes()))?;
        old.put(&game.custom, &spline_name(flight), Some(&spline_text(&self.baked.flight, &[]).into_bytes()))?;
        name_place(game, &old, to, Some(&self.doc.now.name))?;
        write(&folder.join(IN_GAME), format!("{to}\n").as_bytes())?;
        self.in_game = Some(to);
        if tidy_textures(game, &old)? || !made.is_empty() {
            game.read_again()?;
        }
        game.look_again();
        Ok(Saved::InGame)
    }

    /// The original gets its place back. The recipe stays.
    pub fn take_out(&mut self, game: &mut Game) -> Outcome<()> {
        let Some(place) = self.in_game else { return Ok(()) };
        give_back(game, place)?;
        self.in_game = None;
        Ok(())
    }

    /// The track's folder, which goes along with its name.
    fn folder_for(&mut self, game: &Game) -> Outcome<PathBuf> {
        let wanted: String = self.doc.now.name.chars().map(|c| if c.is_alphanumeric() || " -_".contains(c) { c } else { '-' }).collect();
        let wanted = match wanted.trim() {
            "" => "track",
            w => w,
        };
        // (Not one of another track; on Windows large and small letters are the same.)
        let others: Vec<String> = list(game).into_iter().filter(|e| Some(&e.folder) != self.folder.as_ref()).map(|e| e.folder.to_lowercase()).collect();
        let free = |n: &String| !others.contains(&n.to_lowercase()) && (self.folder.as_ref().is_some_and(|f| f.to_lowercase() == n.to_lowercase()) || !folder(game, n).exists());
        let name = std::iter::once(wanted.to_string()).chain((2..).map(|k| format!("{wanted} {k}"))).find(free).unwrap();
        let to = folder(game, &name);
        match &self.folder {
            Some(was) if *was != name => std::fs::rename(folder(game, was), &to).map_err(told(&to))?,
            Some(_) => {}
            None => std::fs::create_dir_all(&to).map_err(told(&to))?,
        }
        self.folder = Some(name);
        Ok(to)
    }
}

/// The files of a place are the original's again, and the track of one's own that had it knows.
pub fn give_back(game: &mut Game, place: usize) -> Outcome<()> {
    if let Some(e) = who_has(game, place) {
        let mark = folder(game, &e.folder).join(IN_GAME);
        std::fs::remove_file(&mark).map_err(told(&mark))?;
    }
    let p = game.places[place].clone();
    let old = OldFiles::new(&game.custom);
    let names = [model_name(p.model, "bin"), model_name(p.model, "mask"), spline_name(p.spline)];
    for name in names.into_iter().chain(flight_of(p.planet, p.course).map(spline_name)) {
        old.put(&game.custom, &name, None)?;
    }
    name_place(game, &old, place, None)?;
    if tidy_textures(game, &old)? {
        game.read_again()?;
    }
    game.look_again();
    Ok(())
}

fn texture_name(n: usize) -> String {
    format!("textures/{n:04}.png")
}

/// The numbers of textures that models in `custom` use, but for this one's.
fn textures_used(game: &Game, but: Option<usize>) -> Outcome<HashSet<usize>> {
    let mut used = HashSet::new();
    for f in std::fs::read_dir(game.custom.join("models")).into_iter().flatten().flatten() {
        let name = f.file_name().to_string_lossy().into_owned();
        let Some(n) = name.strip_suffix(".bin").and_then(|n| n.parse::<usize>().ok()).filter(|&n| Some(n) != but) else { continue };
        let read = |kind: &str| {
            let name = model_name(n, kind);
            let file = [&game.custom, &game.assets].map(|d| d.join(&name)).into_iter().find(|f| f.is_file()).ok_or(format!("{name} is missing"))?;
            std::fs::read(&file).map_err(told(&file))
        };
        // (Only tracks are read here. Another model of the user's own may use any: none is taken away then.)
        let (model, mask) = (read("bin")?, read("mask")?);
        match Track::read(&model, &mask) {
            Ok(t) => used.extend(t.reached().into_iter().filter_map(|id| t.texture(id)).map(|t| t.index as usize)),
            Err(_) => used.extend(0..MOST_TEXTURES),
        }
    }
    Ok(used)
}

/// The numbered files of textures of one's own there are.
fn own_textures(game: &Game) -> Vec<usize> {
    let first = game.first_textures();
    let all = std::fs::read_dir(game.custom.join("textures")).into_iter().flatten().flatten();
    all.filter_map(|f| f.file_name().to_str()?.strip_suffix(".png")?.parse().ok()).filter(|&n| n >= first).collect()
}

/// Textures of one's own get numbers behind the originals', and what their files are to be. A file that is there already and the same
/// is used again. Or why they can't.
fn number_textures(game: &Game, track: &mut Track, place: usize) -> Outcome<Result<Vec<(usize, Vec<u8>)>, String>> {
    let mut wanted: Vec<u32> = track.reached().into_iter().filter_map(|id| track.texture(id)).map(|t| t.index).filter(|&n| n >= OWN && n != NO_TEXTURE).collect();
    wanted.sort();
    wanted.dedup();
    if wanted.is_empty() {
        return Ok(Ok(vec![]));
    }
    let used = textures_used(game, Some(game.places[place].model))?;
    let mut there: Vec<(usize, Vec<u8>)> = own_textures(game).into_iter().filter_map(|n| Some((n, std::fs::read(game.custom.join(texture_name(n))).ok()?))).collect();
    there.sort();
    let mut made: Vec<(usize, Vec<u8>)> = vec![];
    let mut numbers: HashMap<u32, u32> = HashMap::new();
    let files = wanted.iter().map(|&n| game.own_picture(n).ok_or("a texture is missing".to_string())?.to_png().map_err(|e| e.to_string())).collect::<Outcome<Vec<_>>>()?;
    // (First all that are there already, so that no new one takes their numbers.)
    for (&n, file) in wanted.iter().zip(&files) {
        if let Some((at, _)) = there.iter().find(|t| t.1 == *file) {
            numbers.insert(n, *at as u32);
        }
    }
    let first = game.first_textures();
    for (n, file) in wanted.iter().zip(files) {
        if numbers.contains_key(n) {
            continue;
        }
        let free = (first..MOST_TEXTURES).find(|&k| !used.contains(&k) && !numbers.values().any(|&v| v as usize == k));
        let Some(free) = free else {
            return Ok(Err(format!("The game has room for {} textures of your own models, those of all your tracks together.", MOST_TEXTURES - first)));
        };
        numbers.insert(*n, free as u32);
        made.push((free, file));
    }
    for id in track.reached() {
        if let Some(&new) = track.texture(id).and_then(|t| numbers.get(&t.index)) {
            if let Item::Texture(t) = track.item_mut(id) {
                t.index = new;
            }
        }
    }
    Ok(Ok(made))
}

/// Textures of one's own that no model uses any more go (into `custom/before`). Whether there were any.
fn tidy_textures(game: &Game, old: &OldFiles) -> Outcome<bool> {
    let there = own_textures(game);
    if there.is_empty() {
        return Ok(false);
    }
    let used = textures_used(game, None)?;
    let gone: Vec<usize> = there.into_iter().filter(|n| !used.contains(n)).collect();
    for &n in &gone {
        old.put(&game.custom, &texture_name(n), None)?;
    }
    Ok(!gone.is_empty())
}

/// The name in the game's list of tracks: this one, or the original's.
fn name_place(game: &Game, old: &OldFiles, place: usize, name: Option<&str>) -> Outcome<()> {
    let read = |file: PathBuf| -> Outcome<Value> { serde_json::from_str(&std::fs::read_to_string(&file).map_err(told(&file))?).map_err(told(&file)) };
    let first = read(game.assets.join(TRACK_LIST))?;
    let own = game.custom.join(TRACK_LIST);
    let mut list = if own.is_file() { read(own)? } else { first.clone() };
    let original = first[place]["name"].as_str().ok_or("a track without a name")?;
    list[place]["name"] = match name {
        Some(n) => game_name(n, original).into(),
        None => original.into(),
    };
    let text = serde_json::to_string_pretty(&list).map_err(|e| e.to_string())? + "\n";
    old.put(&game.custom, TRACK_LIST, (list != first).then(|| text.into_bytes()).as_ref())
}
