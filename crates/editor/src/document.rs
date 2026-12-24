//! A track being changed: how it is now, the steps back and forward again, and its files.

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use assets::track::Layout;

use crate::change::{Outcome, State};
use crate::game::{model_name, spline_name, Game};

/// Steps that can be undone. (Each keeps only what it changed, but the list of a track's parts too: 0.1 MB.)
const STEPS: usize = 300;

struct Step {
    name: String,
    state: State,
    number: u64,
}

pub struct Document {
    pub place: usize,
    pub now: State,
    /// Every state has a number of its own, so that one is known again.
    number: u64,
    last: u64,
    saved: u64,
    before: Vec<Step>,
    after: Vec<Step>,
    /// The step that is still going on (a thing being dragged).
    going_on: Option<String>,
}

/// What saving did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Saved {
    /// The track's files are in `custom`.
    Changed,
    /// The track is as the game came with it: there are no files of one's own any more.
    Original,
}

fn told<E: std::fmt::Display>(file: &Path) -> impl Fn(E) -> String + '_ {
    move |e| format!("{}: {e}", file.display())
}

impl Document {
    pub fn open(game: &Game, place: usize) -> Outcome<Document> {
        let (track, spline) = game.track(place)?;
        Ok(Document { place, now: State::new(track, spline), number: 0, last: 0, saved: 0, before: vec![], after: vec![], going_on: None })
    }

    /// There is something that isn't saved.
    pub fn unsaved(&self) -> bool {
        self.number != self.saved
    }

    /// One step. If it can't be done, nothing has happened.
    pub fn change<T>(&mut self, name: &str, f: impl FnOnce(&mut State) -> Outcome<T>) -> Outcome<T> {
        self.settle();
        let mut state = self.now.clone();
        let done = f(&mut state)?;
        self.step(name, state);
        Ok(done)
    }

    /// The new state of a step that goes on until [`Self::settle`]: all of it is one step to undo.
    pub fn go_on(&mut self, name: &str, state: State) {
        if self.going_on.as_deref() == Some(name) {
            self.last += 1;
            (self.now, self.number) = (state, self.last);
        } else {
            self.step(name, state);
            self.going_on = Some(name.into());
        }
    }

    pub fn settle(&mut self) {
        self.going_on = None;
    }

    fn step(&mut self, name: &str, state: State) {
        self.going_on = None;
        self.after.clear();
        if self.before.len() == STEPS {
            self.before.remove(0);
        }
        self.last += 1;
        self.before.push(Step { name: name.into(), state: std::mem::replace(&mut self.now, state), number: std::mem::replace(&mut self.number, self.last) });
    }

    /// What would be undone and done again.
    pub fn undoable(&self) -> Option<&str> {
        self.before.last().map(|s| s.name.as_str())
    }

    pub fn redoable(&self) -> Option<&str> {
        self.after.last().map(|s| s.name.as_str())
    }

    pub fn undo(&mut self) -> bool {
        self.settle();
        let Some(step) = self.before.pop() else { return false };
        let undone = self.put(step);
        self.after.push(undone);
        true
    }

    pub fn redo(&mut self) -> bool {
        self.settle();
        let Some(step) = self.after.pop() else { return false };
        let done = self.put(step);
        self.before.push(done);
        true
    }

    /// The step's state is the one now; back comes the same step with the one there was.
    fn put(&mut self, step: Step) -> Step {
        Step { name: step.name, state: std::mem::replace(&mut self.now, step.state), number: std::mem::replace(&mut self.number, step.number) }
    }

    /// The track as the game came with it: a step like others, so it can be undone.
    pub fn to_original(&mut self, game: &Game) -> Outcome<()> {
        let (track, spline) = game.original(self.place)?;
        self.change("back to the original", |s| {
            *s = State::new(track, spline);
            Ok(())
        })
    }

    /// Writes the track's files into `custom`. What is as the original has no file there; a file that goes or that this window
    /// writes over is kept in `custom/before` (the first and the last twenty times).
    pub fn save(&mut self, game: &mut Game) -> Outcome<Saved> {
        self.settle();
        let place = game.places[self.place].clone();
        let (track, spline) = game.original(self.place)?;
        let packed = |t: &assets::track::Track| t.write(Layout::Packed).map_err(|e| format!("The track can't be written: {e}"));
        let (model, mask) = packed(&self.now.model())?;
        let (own_model, own_path) = (packed(&track)? != (model.clone(), mask.clone()), spline != self.now.spline);
        let path = assets::folder::spline_text(&self.now.spline, &[]).into_bytes();
        // (What is written has to be readable: better to know now than in the game.)
        let again = assets::track::Track::read(&model, &mask).map_err(|e| format!("The track can't be written: {e}"))?;
        if packed(&again)? != (model.clone(), mask.clone()) {
            return Err("The track can't be written: it isn't the same when it is read again.".into());
        }
        let files = [(model_name(place.model, "bin"), model, own_model), (model_name(place.model, "mask"), mask, own_model), (spline_name(place.spline), path, own_path)];
        let old = OldFiles::new(&game.custom);
        for (name, data, own) in &files {
            let file = game.custom.join(name);
            let there = match std::fs::read(&file) {
                Ok(d) => Some(d),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
                Err(e) => return Err(told(&file)(e)),
            };
            if there.as_ref() == Some(data) && *own {
                continue;
            }
            if there.is_some() {
                old.keep(&file, name)?;
            }
            if *own {
                write(&file, data)?;
            } else if there.is_some() {
                std::fs::remove_file(&file).map_err(told(&file))?;
            }
        }
        self.saved = self.number;
        game.look_again();
        Ok(if own_model || own_path { Saved::Changed } else { Saved::Original })
    }
}

/// All of a file or, if something goes wrong, the one there was.
fn write(file: &Path, data: &[u8]) -> Outcome<()> {
    let dir = file.parent().expect("a file in a folder");
    std::fs::create_dir_all(dir).map_err(told(dir))?;
    let new = file.with_extension("new");
    std::fs::write(&new, data).map_err(told(&new))?;
    std::fs::rename(&new, file).map_err(told(file))
}

/// Copies of files that go, in a folder for each time.
struct OldFiles(PathBuf);

impl OldFiles {
    fn new(custom: &Path) -> OldFiles {
        let time = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |t| t.as_secs());
        OldFiles(custom.join("before").join(time.to_string()))
    }

    /// The first and the last twenty stay.
    fn tidy(&self) {
        let all = self.0.parent().and_then(|d| std::fs::read_dir(d).ok()).into_iter().flatten().flatten().map(|e| e.path());
        let mut times: Vec<(u64, PathBuf)> = all.filter_map(|p| Some((p.file_name()?.to_str()?.parse().ok()?, p))).collect();
        times.sort();
        let many = times.len().saturating_sub(21);
        times.iter().skip(1).take(many).for_each(|(_, p)| drop(std::fs::remove_dir_all(p)));
    }

    fn keep(&self, file: &Path, name: &str) -> Outcome<()> {
        let to = self.0.join(name);
        // (Two savings in one second: the older one is what counts.)
        if to.exists() {
            return Ok(());
        }
        let dir = to.parent().expect("a file in a folder");
        std::fs::create_dir_all(dir).map_err(told(dir))?;
        std::fs::copy(file, &to).map_err(told(&to))?;
        self.tidy();
        Ok(())
    }
}
