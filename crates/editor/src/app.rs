//! The window.

mod beds;
mod mine;
mod things;

use std::collections::HashMap;
use std::process::{Child, Command};
use std::time::{Duration, Instant};

use assets::track::Id;
use eframe::egui::{self, Color32, DragValue, Key, Modifiers, PointerButton, RichText, Sense, TextureHandle, TextureOptions, Vec2};

use editor::bake::Shelf;
use editor::change::{self, Look, Move, State};
use editor::describe;
use editor::document::{Document, Saved};
use editor::draw::{self, Camera, Canvas, Layers};
use editor::game::{Game, PLANETS};
use editor::ground;
use editor::maths::{add, bounds, dot, sub, times, V3};
use editor::own::{self, Own};
use editor::recipe::Recipe;
use editor::scene::{Scene, What};

/// The chosen things on their way: always counted from how they were when they were chosen, so that nothing is lost to rounding.
struct Moving {
    base: State,
    /// Of a track of one's own; and where its scenery stands.
    recipe: Option<Recipe>,
    feet: Vec<V3>,
    by: Move,
}

/// A thing held with the mouse.
struct Grip {
    /// The place that was taken hold of, and how far the things had come by then.
    at: V3,
    shift: V3,
    upright: bool,
}

#[derive(Clone, PartialEq)]
enum Leaving {
    To(usize),
    /// A track of one's own, by its folder; or a new one.
    Own(String),
    New,
    /// A new one along the way of this original.
    Along(usize),
    Close,
}

/// The textures to choose from: those of this track, or all.
struct Gallery {
    all: bool,
    here: Vec<Look>,
    everywhere: Vec<Look>,
}

pub struct App {
    game: Game,
    /// The track that is shown. With one of one's own it is only what was made of it: that is changed in `own`.
    doc: Document,
    own: Option<Own>,
    shelf: Shelf,
    mine: Vec<own::Entry>,
    /// The part of the track that a texture is being chosen for, and whether from all tracks.
    role: Option<beds::Dress>,
    all_coats: bool,
    /// A new track along an original is to be without its scenery.
    bare: bool,
    /// Scenery to choose from, and the little pictures of it.
    store: Option<things::Store>,
    small_things: HashMap<String, TextureHandle>,
    /// When the files of models were looked at last.
    looked: Instant,
    /// Asked whether a track may take the place of a changed original (and then be raced); the answer was yes.
    asked: Option<bool>,
    sure: bool,
    scene: Scene,
    camera: Camera,
    layers: Layers,
    chosen: Vec<What>,
    /// What was clicked last: one piece of the things chosen.
    clicked: Option<What>,
    /// How much is chosen, in words.
    much: String,
    moving: Option<Moving>,
    grip: Option<Grip>,
    /// The view as it was drawn last; None if anything has changed since.
    canvas: Option<(Canvas, Camera, Layers)>,
    /// Where in the window the view is.
    seen: Option<egui::Rect>,
    shown: Option<TextureHandle>,
    gallery: Option<Gallery>,
    small: HashMap<(u32, u16, u16, u16), TextureHandle>,
    race: Option<Child>,
    /// Said at the foot; whether it is bad news.
    note: (String, bool),
    /// Units a second.
    speed: f32,
    /// Asked whether to save first.
    leaving: Option<Leaving>,
    leave: bool,
    /// Pictures still to be drawn without a reason.
    young: u32,
}

pub fn run(game: Game, place: usize) -> Result<(), String> {
    let doc = Document::open(&game, place)?;
    let options = eframe::NativeOptions { viewport: egui::ViewportBuilder::default().with_inner_size([1500.0, 900.0]).with_title("racer-rs track editor"), ..Default::default() };
    eframe::run_native(
        "racer-rs track editor",
        options,
        Box::new(|c| {
            c.egui_ctx.set_theme(egui::Theme::Dark);
            c.egui_ctx.all_styles_mut(|s| {
                s.text_styles.values_mut().for_each(|f| f.size *= 1.1);
                s.spacing.item_spacing = Vec2::new(8.0, 6.0);
            });
            let mut app = App::new(game, doc);
            // (Where a track of one's own is, that one is opened.)
            if let Some(e) = own::who_has(&app.game, place) {
                app.open_own(&e.folder);
            }
            Ok(Box::new(app))
        }),
    )
    .map_err(|e| format!("the window: {e}"))
}

const HOW: &str = "Hold the right mouse button to look around. W A S D fly, E and Q up and down, Shift faster. Click to choose, Ctrl+click for more. Drag what is chosen to move it, with Shift up and down.";

fn scene(game: &Game, doc: &Document) -> Scene {
    Scene::new(&doc.now.track, &doc.now.spline, game.places[doc.place].course, game)
}

/// Names of steps, as "Undo" says them.
const MOVE: &str = "move";

impl App {
    fn new(game: Game, doc: Document) -> App {
        let mut app = App {
            scene: scene(&game, &doc),
            mine: own::list(&game),
            game,
            doc,
            own: None,
            shelf: Shelf::default(),
            role: None,
            all_coats: false,
            bare: false,
            store: None,
            small_things: HashMap::new(),
            looked: Instant::now(),
            asked: None,
            sure: false,
            camera: Camera { place: [0.0; 3], turn: 0.0, tilt: 0.0, wide: 0.8 },
            layers: Layers::default(),
            chosen: vec![],
            clicked: None,
            much: String::new(),
            moving: None,
            grip: None,
            canvas: None,
            seen: None,
            shown: None,
            gallery: None,
            small: HashMap::new(),
            race: None,
            note: (HOW.into(), false),
            speed: 900.0,
            leaving: None,
            leave: false,
            young: 60,
        };
        app.to_start();
        app
    }

    fn to_start(&mut self) {
        let (from, at) = self.scene.start(&self.doc.now.spline);
        self.camera = Camera::towards(from, at);
    }

    fn say(&mut self, text: impl Into<String>) {
        self.note = (text.into(), false);
    }

    fn open(&mut self, place: usize) {
        match Document::open(&self.game, place) {
            Ok(d) => {
                self.doc = d;
                self.own = None;
                self.role = None;
                self.store = None;
                self.chosen.clear();
                self.gallery = None;
                self.changed();
                self.say(HOW);
                self.to_start();
            }
            Err(e) => self.note = (e, true),
        }
    }

    /// There is something that isn't saved.
    fn unsaved(&self) -> bool {
        self.own.as_ref().map_or(self.doc.unsaved(), |o| o.doc.unsaved())
    }

    /// The track's name, as the list has it.
    fn name(&self) -> &str {
        self.own.as_ref().map_or(&self.game.places[self.doc.place].first_name, |o| &o.doc.now.name)
    }

    fn settle(&mut self) {
        self.doc.settle();
        if let Some(o) = &mut self.own {
            o.doc.settle();
        }
    }

    /// The track has become another one: everything made of it is made again.
    fn changed(&mut self) {
        self.scene = scene(&self.game, &self.doc);
        self.canvas = None;
        self.moving = None;
        self.grip = None;
        let triggers = change::triggers(&self.doc.now.track);
        let (scene, points) = (&self.scene, self.doc.now.spline.points.len());
        self.chosen.retain(|w| match *w {
            What::Piece(id) => scene.number(id).is_some(),
            What::Point(k) => k < points,
            What::Trigger(id) => triggers.iter().any(|t| t.0 == id),
            What::Thing(k) => self.own.as_ref().is_some_and(|o| k < o.doc.now.things.len()),
        });
        self.much = self.count();
    }

    fn choose(&mut self, what: Vec<What>) {
        self.chosen = what;
        self.much = self.count();
        self.canvas = None;
        self.moving = None;
        self.grip = None;
        self.settle();
    }

    /// One step; what went wrong is said at the foot.
    fn step<T>(&mut self, name: &str, f: impl FnOnce(&mut State, &[What]) -> change::Outcome<T>) -> Option<T> {
        let chosen = self.chosen.clone();
        match self.doc.change(name, |s| f(s, &chosen)) {
            Ok(t) => {
                self.changed();
                self.say("");
                Some(t)
            }
            Err(e) => {
                self.note = (e, true);
                None
            }
        }
    }

    /// The box around all that is chosen.
    fn around(&self) -> Option<(V3, V3)> {
        let track = &self.doc.now.track;
        bounds(self.chosen.iter().flat_map(|w| match *w {
            What::Piece(id) => self.scene.bounds_of(track, id).map_or(vec![], |b| vec![b.0, b.1]),
            What::Point(k) => self.own_place(k).or(self.doc.now.spline.points.get(k).map(|p| p.position)).into_iter().collect(),
            What::Trigger(id) => track.trigger(id).map(|t| t.place).into_iter().collect(),
            What::Thing(k) => self.own.as_ref().and_then(|o| o.baked.feet.get(k).copied()).into_iter().collect(),
        }))
    }

    /// How the chosen things have been moved since they were chosen. The middle of their foot is what they turn about.
    fn moving(&mut self) -> Option<Move> {
        if self.moving.is_none() {
            let (low, high) = self.around()?;
            let about = [(low[0] + high[0]) / 2.0, (low[1] + high[1]) / 2.0, low[2]];
            self.moving = Some(Moving { base: self.doc.now.clone(), recipe: self.own.as_ref().map(|o| o.doc.now.clone()), feet: self.own.as_ref().map_or(vec![], |o| o.baked.feet.clone()), by: Move::about(about) });
        }
        self.moving.as_ref().map(|m| m.by)
    }

    fn move_to(&mut self, by: Move) {
        let Some(moving) = &mut self.moving else { return };
        if moving.by == by {
            return;
        }
        if let Some(mut recipe) = moving.recipe.clone() {
            for w in &self.chosen {
                match *w {
                    What::Point(k) => {
                        if let Some(p) = recipe.point_mut(k) {
                            p.at = by.place(p.at);
                        }
                    }
                    What::Thing(k) => {
                        if let (Some(t), Some(&foot)) = (recipe.things.get_mut(k), moving.feet.get(k)) {
                            let to = by.place(foot);
                            // (Moved level it stays on the ground, whatever that does.)
                            (t.at, t.up) = ([to[0], to[1]], t.up + to[2] - foot[2]);
                            (t.turn, t.size) = ((t.turn + by.turn.to_degrees()).rem_euclid(360.0), t.size * by.size);
                        }
                    }
                    _ => {}
                }
            }
            moving.by = by;
            // (What was chosen stays, and so does how it was at first.)
            let (moving, grip) = (self.moving.take(), self.grip.take());
            self.own_goes_on(MOVE, recipe);
            (self.moving, self.grip) = (moving, grip);
            return;
        }
        let mut state = moving.base.clone();
        match change::moved(&mut state, &self.chosen, &by) {
            Ok(()) => {
                moving.by = by;
                self.doc.go_on(MOVE, state);
                self.scene = scene(&self.game, &self.doc);
                self.canvas = None;
            }
            Err(e) => self.note = (e, true),
        }
    }

    fn copy(&mut self) {
        if self.own.is_some() {
            return if self.chosen_things().is_empty() { self.own_insert() } else { self.own_copy() };
        }
        // To the side, as seen from here, so that both are seen.
        let [right, ..] = self.camera.axes();
        let Some((low, high)) = self.around() else { return };
        let wide = (0..2).map(|k| (high[k] - low[k]) * right[k].abs()).sum::<f32>().clamp(20.0, 400.0);
        let by = Move::by(times(right, wide));
        let new = self.step("copy", |s, what| {
            let new = change::copied(s, what)?;
            change::moved(s, &new, &by)?;
            Ok(new)
        });
        if let Some(new) = new {
            self.choose(new);
            self.say("The copy is chosen: drag it to where you want it.");
        }
    }

    fn delete(&mut self) {
        if self.own.is_some() {
            return self.own_delete();
        }
        if !self.chosen.is_empty() {
            self.step("delete", change::deleted);
        }
    }

    fn undo(&mut self, back: bool) {
        if self.own.is_some() {
            return self.own_undo(back);
        }
        if if back { self.doc.undo() } else { self.doc.redo() } {
            self.changed();
        }
    }

    fn save(&mut self) -> bool {
        if self.own.is_some() {
            return self.own_save(false);
        }
        match self.doc.save(&mut self.game) {
            Ok(s) => {
                self.say(match s {
                    Saved::Changed => "Saved. The game has the changed track from now on.",
                    Saved::Original => "Saved. The track is as the game came with it.",
                });
                true
            }
            Err(e) => {
                self.note = (e, true);
                false
            }
        }
    }

    fn play(&mut self) {
        // (A track of one's own may be out of the game though it is saved.)
        let ready = match &self.own {
            Some(o) => !o.doc.unsaved() && o.in_game == Some(o.doc.now.place) || self.own_save(true),
            None => !self.doc.unsaved() || self.save(),
        };
        if !ready {
            return;
        }
        let started = std::env::current_exe().and_then(|me| {
            Command::new(me).arg("--assets").arg(&self.game.assets).arg("--custom").arg(&self.game.custom).arg("--race").arg(self.doc.place.to_string()).spawn()
        });
        match started {
            Ok(c) => {
                self.race = Some(c);
                self.say("The race opens in a window of its own in a few seconds. Arrows steer, X goes, C brakes, Escape ends it.");
            }
            Err(e) => self.note = (format!("The race didn't start: {e}"), true),
        }
    }

    fn bar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            let ready = self.race.is_none() && self.own.as_ref().is_none_or(|o| o.stopped().is_none());
            if ui.add_enabled(ready, egui::Button::new(RichText::new("▶ Play").strong()).fill(Color32::from_rgb(30, 110, 60))).on_hover_text("Saves, and races on this track").clicked() {
                self.play();
            }
            ui.separator();
            if ui.add_enabled(self.unsaved(), egui::Button::new("Save")).on_hover_text("Ctrl+S").clicked() {
                self.save();
            }
            let (undoable, redoable) = self.own.as_ref().map_or((self.doc.undoable(), self.doc.redoable()), |o| (o.doc.undoable(), o.doc.redoable()));
            for (back, name, keys, step) in [(true, "Undo", "Ctrl+Z", undoable), (false, "Redo", "Ctrl+Y", redoable)].map(|(b, n, k, s)| (b, n, k, s.map(str::to_string))) {
                let hint = step.as_ref().map_or(keys.to_string(), |s| format!("{s} ({keys})"));
                if ui.add_enabled(step.is_some(), egui::Button::new(name)).on_hover_text(hint).clicked() {
                    self.undo(back);
                }
            }
            let other = self.game.places[self.doc.place].own || self.doc.unsaved();
            if let Some(o) = &self.own {
                let there = o.in_game.map(|p| self.game.places[p].first_name.clone());
                let hint = there.as_ref().map_or("It isn't in the game now".to_string(), |n| format!("{n} gets its place back. Your track is kept."));
                if ui.add_enabled(there.is_some(), egui::Button::new("Take it out of the game")).on_hover_text(hint).clicked() {
                    self.own_take_out();
                }
            } else if ui.add_enabled(other, egui::Button::new("Back to the original")).on_hover_text("The track as the game came with it. It can be undone.").clicked() {
                match self.doc.to_original(&self.game) {
                    Ok(()) => {
                        self.chosen.clear();
                        self.changed();
                        self.say("This is the original again. Save (or Play) to keep it so, or Undo.");
                    }
                    Err(e) => self.note = (e, true),
                }
            }
            ui.separator();
            if ui.button("Go to the start").clicked() {
                self.to_start();
            }
            if ui.button("From above").clicked() {
                self.from_above();
            }
            ui.separator();
            ui.label("Speed");
            ui.add(egui::Slider::new(&mut self.speed, 100.0..=5000.0).logarithmic(true).show_value(false));
        });
    }

    fn tracks(&mut self, ui: &mut egui::Ui) {
        ui.heading("Tracks");
        let mut wanted = None;
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            wanted = self.own_list(ui);
            let mut planet = u8::MAX;
            for (k, p) in self.game.places.iter().enumerate() {
                if p.planet != planet {
                    planet = p.planet;
                    ui.add_space(6.0);
                    ui.label(RichText::new(PLANETS.get(planet as usize).copied().unwrap_or("?")).weak());
                }
                let open = k == self.doc.place && self.own.is_none();
                let mark = if open && self.doc.unsaved() { " *" } else { "" };
                let taken = self.mine.iter().find(|e| e.in_game == Some(k));
                let name = match taken {
                    Some(e) => format!("{}: {}", p.first_name, e.name),
                    None if p.own => format!("{} (changed){mark}", p.first_name),
                    None => format!("{}{mark}", p.first_name),
                };
                if ui.selectable_label(open, name).clicked() && !open {
                    wanted = Some(taken.map_or(Leaving::To(k), |e| Leaving::Own(e.folder.clone())));
                }
            }
        });
        let there = |w: &Leaving| matches!(w, Leaving::Own(f) if self.own.as_ref().is_some_and(|o| o.folder.as_ref() == Some(f)));
        if let Some(to) = wanted.filter(|w| !there(w)) {
            if self.unsaved() {
                self.leaving = Some(to);
            } else {
                self.leave_for(to);
            }
        }
    }

    fn leave_for(&mut self, to: Leaving) {
        match to {
            Leaving::To(k) => self.open(k),
            Leaving::Own(folder) => self.open_own(&folder),
            Leaving::New => self.new_track(None),
            Leaving::Along(k) => self.new_track(Some(k)),
            Leaving::Close => {}
        }
    }

    fn side(&mut self, ui: &mut egui::Ui) {
        ui.heading("Show");
        let l = &mut self.layers;
        ui.checkbox(&mut l.seen, "The track as it looks");
        ui.checkbox(&mut l.solid, "Solid ground, by its kind");
        ui.checkbox(&mut l.path, "The race's path");
        ui.checkbox(&mut l.triggers, "Triggers");
        ui.checkbox(&mut l.zones, "Zones").on_hover_text("Pieces that only exist in a part of the race have a colour of their own; grey ones are always there.");
        ui.checkbox(&mut l.backdrop, "Sky");
        ui.checkbox(&mut l.hidden, "Hidden pieces too");
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            if self.layers.solid {
                ui.collapsing("Colours of the ground", |ui| {
                    let line = |ui: &mut egui::Ui, c: [u8; 3], text: &str| {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("■").color(Color32::from_rgb(c[0], c[1], c[2])));
                            ui.label(text);
                        });
                    };
                    line(ui, ground::PLAIN, "ordinary");
                    ground::KINDS.iter().for_each(|k| line(ui, k.colour, k.what));
                });
            }
            ui.separator();
            if self.own.is_some() {
                self.own_side(ui);
                return;
            }
            ui.heading("Chosen");
            match self.chosen[..] {
                [] => {
                    ui.label("Nothing. Click on something in the view.");
                    return;
                }
                [one] => drop(ui.label(RichText::new(describe::title(&self.doc.now.track, one)).strong())),
                _ => drop(ui.label(RichText::new(&self.much).strong())),
            }
            self.place_fields(ui);
            self.buttons(ui);
            if let [What::Trigger(id)] = self.chosen[..] {
                self.trigger_fields(ui, id);
            }
            self.ground_fields(ui);
            if let [one] = self.chosen[..] {
                ui.separator();
                egui::Grid::new("facts").num_columns(2).striped(true).show(ui, |ui| {
                    for (name, value) in describe::facts(&self.doc.now.track, &self.doc.now.spline, &self.scene, one) {
                        ui.label(RichText::new(name).weak());
                        ui.add(egui::Label::new(value).wrap());
                        ui.end_row();
                    }
                });
            }
        });
    }

    /// How much is chosen, when it is more than one piece.
    fn count(&self) -> String {
        if self.chosen.len() < 2 {
            return String::new();
        }
        let pieces = self.chosen.iter().filter(|w| matches!(w, What::Piece(_))).count();
        let things = self.scene.things(&self.doc.now.track).iter().filter(|t| t.iter().any(|&id| self.chosen.contains(&What::Piece(id)))).count() + self.chosen.len() - pieces;
        if things == 1 { format!("One thing, of {pieces} pieces") } else { format!("{things} things") }
    }

    fn place_fields(&mut self, ui: &mut egui::Ui) {
        let Some(was) = self.moving() else { return };
        let mut by = was;
        egui::Grid::new("place").num_columns(2).show(ui, |ui| {
            ui.label("Place").on_hover_text("The middle of its foot: two numbers on the map, and the height. Drag a number or click it and type.");
            ui.horizontal(|ui| {
                for k in 0..3 {
                    let mut v = by.about[k] + by.shift[k];
                    if ui.add(DragValue::new(&mut v).speed(1.0).max_decimals(1)).changed() {
                        by.shift[k] = v - by.about[k];
                    }
                }
            });
            ui.end_row();
            ui.label("Turned by");
            let mut degrees = by.turn.to_degrees();
            if ui.add(DragValue::new(&mut degrees).speed(0.5).max_decimals(1).suffix("°")).changed() {
                by.turn = degrees.to_radians();
            }
            ui.end_row();
            ui.label("Size");
            let mut size = by.size * 100.0;
            if ui.add(DragValue::new(&mut size).speed(0.5).max_decimals(1).range(5.0..=2000.0).suffix(" %")).changed() {
                by.size = size / 100.0;
            }
            ui.end_row();
        });
        self.move_to(by);
    }

    fn buttons(&mut self, ui: &mut egui::Ui) {
        let points = self.chosen.iter().any(|w| matches!(w, What::Point(_)));
        let pieces: Vec<Id> = self.chosen.iter().filter_map(|w| if let What::Piece(id) = *w { Some(id) } else { None }).collect();
        ui.horizontal_wrapped(|ui| {
            if ui.add_enabled(!points, egui::Button::new("Copy")).on_hover_text("Ctrl+D").clicked() {
                self.copy();
            }
            if ui.add_enabled(!points, egui::Button::new("Delete")).on_hover_text("Delete").clicked() {
                self.delete();
            }
            if ui.button("Put on the ground").on_hover_text("Straight down (or up a little) to the solid ground").clicked() {
                self.put_down();
            }
            if !pieces.is_empty() && ui.button("Texture ...").clicked() {
                self.open_gallery();
            }
        });
        if pieces.is_empty() {
            return;
        }
        ui.horizontal_wrapped(|ui| {
            if let Some(one) = self.clicked.filter(|w| self.chosen.len() > 1 && self.chosen.contains(w)) {
                if ui.button("Only the piece clicked").on_hover_text("A thing is often made of several pieces: the roof, the walls, the solid shape that pods hit. This leaves the others out.").clicked() {
                    self.choose(vec![one]);
                }
            }
            if ui.button("+ in the same place").on_hover_text("Chooses also the pieces that lie in the same place. Of the ground, what is seen and what is solid are often two pieces.").clicked() {
                let track = &self.doc.now.track;
                let more: Vec<What> = pieces.iter().flat_map(|&id| self.scene.same_thing(track, id)).map(What::Piece).collect();
                self.also(more);
            }
            if ui.button("+ its group").on_hover_text("Chooses also the pieces that the game keeps in one group with it. That can be a large part of the track.").clicked() {
                let group = |id: Id| self.scene.piece(id).and_then(|p| p.way.last()).map(|w| w.0);
                let groups: Vec<_> = pieces.iter().filter_map(|&id| group(id)).collect();
                let more = self.scene.pieces.iter().filter(|p| p.way.last().is_some_and(|w| groups.contains(&w.0))).map(|p| What::Piece(p.mesh)).collect();
                self.also(more);
            }
        });
        // A piece in the zones of another part of the track isn't there when a pod comes by.
        let track = &self.doc.now.track;
        let zones = self.foot().and_then(|f| self.scene.zones_at(track, add(f, [0.0, 0.0, 10.0]), &self.chosen));
        let lost = |z: &[u32; 2]| {
            pieces.iter().filter_map(|&id| Some((self.scene.piece(id)?, track.mesh(id)?))).any(|(p, m)| {
                !p.backdrop && (m.seen.is_some() && (!p.seen || p.zones & z[1] == 0) || m.points.is_some() && (!p.solid || p.zones_solid & z[1] == 0))
            })
        };
        if let Some(zones) = zones.filter(lost) {
            ui.label(RichText::new("It belongs to another part of the track than the ground here, so it won't be there when a pod comes by.").color(WARN));
            if ui.button("Make it belong here").clicked() {
                self.step("make it belong here", |s, what| change::belongs(s, what, zones));
            }
        }
    }

    /// Chooses these too.
    fn also(&mut self, more: Vec<What>) {
        let mut all = self.chosen.clone();
        all.extend(more.into_iter().filter(|w| !self.chosen.contains(w)));
        let n = all.len() - self.chosen.len();
        self.choose(all);
        self.say(if n == 0 { "There is nothing more of it.".into() } else { format!("{n} more.") });
    }

    fn foot(&self) -> Option<V3> {
        self.around().map(|(low, high)| [(low[0] + high[0]) / 2.0, (low[1] + high[1]) / 2.0, low[2]])
    }

    fn ground_below(&self) -> Option<Id> {
        let foot = self.foot()?;
        self.scene.under(add(foot, [0.0, 0.0, 30.0]), &self.chosen).map(|u| u.0)
    }

    fn put_down(&mut self) {
        let Some(foot) = self.foot() else { return };
        // (What is a little under the ground comes up.)
        let Some((_, z)) = self.scene.under(add(foot, [0.0, 0.0, 100.0]), &self.chosen) else {
            self.note = ("There is no solid ground below it.".into(), true);
            return;
        };
        if let Some(mut by) = self.moving() {
            by.shift[2] += z - foot[2];
            self.move_to(by);
        }
    }

    fn trigger_fields(&mut self, ui: &mut egui::Ui, id: Id) {
        let Some(was) = self.doc.now.track.trigger(id).cloned() else { return };
        let all = change::triggers(&self.doc.now.track);
        let mut now = was.clone();
        ui.separator();
        egui::Grid::new("trigger").num_columns(2).show(ui, |ui| {
            ui.label("Width");
            ui.add(DragValue::new(&mut now.width).range(1.0..=10000.0));
            ui.end_row();
            ui.label("Height");
            ui.add(DragValue::new(&mut now.height).range(1.0..=10000.0));
            ui.end_row();
            ui.label("Kind").on_hover_text("Only the kinds this track has: others need things of other planets.");
            let mut kinds: Vec<u16> = all.iter().filter_map(|t| self.doc.now.track.trigger(t.0)).map(|t| t.kind).collect();
            kinds.sort();
            kinds.dedup();
            egui::ComboBox::from_id_salt("kind").selected_text(format!("{}: {}", now.kind, describe::trigger_kind(now.kind))).show_ui(ui, |ui| {
                for k in kinds {
                    ui.selectable_value(&mut now.kind, k, format!("{k}: {}", describe::trigger_kind(k)));
                }
            });
            ui.end_row();
        });
        for (bit, text) in [(1, "switched off"), (2, "only for a pod faster than 150"), (0x20, "only for the player")] {
            let mut on = now.flags & bit != 0;
            if ui.checkbox(&mut on, text).changed() {
                now.flags ^= bit;
            }
        }
        if now != was {
            let mut state = self.doc.now.clone();
            if let Ok(t) = change::trigger_mut(&mut state.track, id) {
                *t = now;
            }
            self.doc.go_on("trigger", state);
            self.changed();
        }
        let home = all.iter().find(|t| t.0 == id).map(|t| t.1);
        ui.horizontal(|ui| {
            ui.label("Works while a pod is on");
            if let Some(home) = home {
                if ui.button(describe::title(&self.doc.now.track, What::Piece(home))).on_hover_text("Chooses that piece").clicked() {
                    self.choose(vec![What::Piece(home)]);
                }
            }
        });
        // (The originals' often stand a little before or behind the ground they work on.)
        let left = home.and_then(|h| self.scene.bounds_of(&self.doc.now.track, h)).is_none_or(|(low, high)| (0..2).any(|k| was.place[k] < low[k] - 50.0 || was.place[k] > high[k] + 50.0));
        if let Some(ground) = self.ground_below().filter(|&g| left && Some(g) != home) {
            ui.label(RichText::new("It has left that piece, so no pod will set it off.").color(WARN));
            if ui.button("Work on the ground below").clicked() {
                self.step("trigger to the ground below", |s, _| change::trigger_to(s, id, ground));
            }
        }
    }

    fn ground_fields(&mut self, ui: &mut egui::Ui) {
        let track = &self.doc.now.track;
        let solid: Vec<u32> = (self.chosen.iter())
            .filter_map(|w| if let What::Piece(id) = *w { track.mesh(id) } else { None })
            .filter(|m| m.points.is_some())
            .map(|m| m.surface.and_then(|s| track.surface(s)).map_or(0, |s| s.kinds()))
            .collect();
        if solid.is_empty() {
            return;
        }
        let mut wanted = None;
        egui::CollapsingHeader::new("Kind of ground").default_open(true).show(ui, |ui| {
            if solid.len() < self.chosen.len() {
                ui.label(RichText::new(format!("({} of them are solid)", solid.len())).weak());
            }
            for k in &ground::KINDS {
                let n = solid.iter().filter(|s| *s >> k.bit & 1 != 0).count();
                let mut on = n == solid.len();
                let mixed = n != 0 && !on;
                if ui.add(egui::Checkbox::new(&mut on, k.what).indeterminate(mixed)).changed() {
                    wanted = Some((k.bit, on));
                }
            }
        });
        if let Some((bit, on)) = wanted {
            self.step("kind of ground", |s, what| change::ground(s, what, bit, on));
        }
    }

    fn open_gallery(&mut self) {
        if self.gallery.is_none() {
            self.gallery = Some(Gallery { all: false, here: self.game.looks(&[self.doc.place]), everywhere: vec![] });
        }
    }

    fn gallery(&mut self, ctx: &egui::Context) {
        let Some(mut g) = self.gallery.take() else { return };
        let (mut open, mut wanted) = (true, None);
        egui::Window::new("Texture").open(&mut open).default_size([560.0, 480.0]).default_pos([260.0, 120.0]).show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.selectable_value(&mut g.all, false, "Of this track");
                ui.selectable_value(&mut g.all, true, "Of all tracks");
            });
            if g.all && g.everywhere.is_empty() {
                g.everywhere = self.game.looks(&(0..self.game.places.len()).collect::<Vec<_>>());
            }
            let looks = if g.all { &g.everywhere } else { &g.here };
            egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    for look in looks {
                        let t = &look.texture;
                        if self.picture(ui, look, 72.0).on_hover_text(format!("number {}, {} by {}", t.index, t.width, t.height)).clicked() {
                            wanted = Some(look.clone());
                        }
                    }
                });
            });
        });
        if let Some(look) = wanted {
            self.step("texture", |s, what| change::texture(s, what, &look));
        }
        if open {
            self.gallery = Some(g);
        }
    }

    fn view(&mut self, ui: &mut egui::Ui) {
        let room = ui.available_size();
        let (rect, r) = ui.allocate_exact_size(room, Sense::click_and_drag());
        self.seen = Some(rect);
        self.fly(ui, &r);
        self.drag(ui, &r, rect);
        // (In dots of the screen, but no more than can be drawn in a moment.)
        let dots = ui.ctx().pixels_per_point();
        let less = (1600.0 / (room.x * dots)).min(1.0);
        let (w, h) = (((room.x * dots * less) as usize).max(16), ((room.y * dots * less) as usize).max(16));
        let same = self.canvas.as_ref().is_some_and(|(c, camera, layers)| (c.width, c.height, *camera, *layers) == (w, h, self.camera, self.layers));
        if !same {
            let canvas = draw::scene(&self.scene, &self.camera, &self.layers, &self.marked(), w, h);
            let image = egui::ColorImage::from_rgb([w, h], canvas.rgb.as_flattened());
            match &mut self.shown {
                Some(t) => t.set(image, TextureOptions::LINEAR),
                None => self.shown = Some(ui.ctx().load_texture("view", image, TextureOptions::LINEAR)),
            }
            self.canvas = Some((canvas, self.camera, self.layers));
        }
        if let Some(t) = &self.shown {
            ui.painter().image(t.id(), rect, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), Color32::WHITE);
        }
        if r.clicked() {
            let what = r.interact_pointer_pos().and_then(|p| self.at(p, rect)).and_then(|a| self.meant(a.0));
            let more = ui.input(|i| i.modifiers.ctrl || i.modifiers.command || i.modifiers.shift);
            let mut chosen = if more { self.chosen.clone() } else { vec![] };
            // The whole of it: a tower with its roof and its solid shape.
            let thing = match what {
                Some(What::Piece(id)) => self.scene.thing(&self.doc.now.track, id).into_iter().map(What::Piece).collect(),
                w => w.into_iter().collect::<Vec<_>>(),
            };
            if what.is_some_and(|w| chosen.contains(&w)) {
                chosen.retain(|c| !thing.contains(c));
            } else {
                chosen.retain(|c| !thing.contains(c));
                chosen.extend(thing);
            }
            self.clicked = what;
            self.choose(chosen);
        }
    }

    /// What is at a place of the window, and where that is in the track.
    fn at(&self, p: egui::Pos2, rect: egui::Rect) -> Option<(What, V3)> {
        let (c, ..) = self.canvas.as_ref()?;
        let at = (p - rect.min) / rect.size();
        let (x, y) = ((at.x * c.width as f32) as usize, (at.y * c.height as f32) as usize);
        let what = c.at(&self.scene, x, y)?;
        let place = match what {
            What::Point(k) => self.scene.points[k],
            What::Trigger(id) => self.doc.now.track.trigger(id)?.place,
            What::Piece(_) | What::Thing(_) => {
                let way = self.way(p, rect);
                add(self.camera.place, times(way, c.far(x, y)? / dot(way, self.camera.axes()[2])))
            }
        };
        Some((what, place))
    }

    /// From the camera through a place of the window.
    fn way(&self, p: egui::Pos2, rect: egui::Rect) -> V3 {
        let at = (p - rect.min) / rect.size();
        self.camera.through(at.x, at.y, rect.width() / rect.height())
    }

    /// What is chosen goes with the mouse: level, or up and down with Shift.
    fn drag(&mut self, ui: &egui::Ui, r: &egui::Response, rect: egui::Rect) {
        if r.drag_started_by(PointerButton::Primary) {
            let from = ui.input(|i| i.pointer.press_origin());
            let held = from.and_then(|p| self.at(p, rect)).filter(|(w, _)| self.meant(*w).is_some_and(|w| self.chosen.contains(&w)));
            if let (Some((_, at)), Some(by)) = (held, self.moving()) {
                self.grip = Some(Grip { at, shift: by.shift, upright: false });
            } else {
                self.say("Click on a thing first: then it can be dragged.");
            }
        }
        if !r.dragged_by(PointerButton::Primary) {
            self.grip = None;
            return;
        }
        let (Some(p), Some(by)) = (r.interact_pointer_pos(), self.moving.as_ref().map(|m| m.by)) else { return };
        let (way, ahead, from) = (self.way(p, rect), self.camera.axes()[2], self.camera.place);
        let Some(g) = &mut self.grip else { return };
        let upright = ui.input(|i| i.modifiers.shift);
        // Where the mouse is on the plane through the place held: the level one, or the upright one that faces the camera.
        let on = |at: V3, upright: bool| {
            let n = if upright { [ahead[0], ahead[1], 0.0] } else { [0.0, 0.0, 1.0] };
            let t = dot(sub(at, from), n) / dot(way, n);
            (t.is_finite() && t > 0.0 && t < 30000.0).then(|| add(from, times(way, t)))
        };
        if g.upright != upright {
            // From here on the other way.
            let Some(at) = on(add(g.at, sub(by.shift, g.shift)), upright) else { return };
            *g = Grip { at, shift: by.shift, upright };
        }
        let Some(now) = on(g.at, upright) else { return };
        let gone = sub(now, g.at);
        let gone = if upright { [0.0, 0.0, gone[2]] } else { [gone[0], gone[1], 0.0] };
        let shift = add(g.shift, gone);
        self.move_to(Move { shift, ..by });
    }

    fn fly(&mut self, ui: &egui::Ui, r: &egui::Response) {
        let c = &mut self.camera;
        if r.dragged_by(PointerButton::Secondary) {
            let d = r.drag_delta();
            c.turn -= d.x * 0.0035;
            c.tilt = (c.tilt - d.y * 0.0035).clamp(-1.57, 1.57);
        }
        if ui.ctx().egui_wants_keyboard_input() {
            return;
        }
        let [right, up, ahead] = c.axes();
        if r.dragged_by(PointerButton::Middle) {
            let d = r.drag_delta() * self.speed / 900.0;
            c.place = add(c.place, add(times(right, -d.x), times(up, d.y)));
        }
        let (way, wheel, time) = ui.input(|i| {
            let on = |k: Key| f32::from(u8::from(i.key_down(k)));
            let still = i.modifiers.ctrl || i.modifiers.command;
            let fast = if still { 0.0 } else if i.modifiers.shift { 4.0 } else { 1.0 };
            let way = [on(Key::D) - on(Key::A), on(Key::E) - on(Key::Q), on(Key::W) - on(Key::S)].map(|v| v * fast);
            (way, i.smooth_scroll_delta().y, i.stable_dt.min(0.1))
        });
        let wheel = if r.hovered() { wheel * self.speed / 400.0 } else { 0.0 };
        if way != [0.0; 3] || wheel != 0.0 {
            let k = self.speed * time;
            let step = add(add(times(right, way[0] * k), [0.0, 0.0, way[1] * k]), times(ahead, way[2] * k + wheel));
            c.place = add(c.place, step);
            ui.ctx().request_repaint();
        }
    }

    fn keys(&mut self, ctx: &egui::Context) {
        if ctx.egui_wants_keyboard_input() || self.leaving.is_some() || self.asked.is_some() {
            return;
        }
        let pressed = |m: Modifiers, k: Key| ctx.input_mut(|i| i.consume_key(m, k));
        if pressed(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z) || pressed(Modifiers::COMMAND, Key::Y) {
            self.undo(false);
        } else if pressed(Modifiers::COMMAND, Key::Z) {
            self.undo(true);
        } else if pressed(Modifiers::COMMAND, Key::S) {
            self.save();
        } else if pressed(Modifiers::COMMAND, Key::D) {
            if !self.chosen.is_empty() {
                self.copy();
            }
        } else if pressed(Modifiers::NONE, Key::Delete) {
            self.delete();
        } else if pressed(Modifiers::NONE, Key::Escape) {
            self.choose(vec![]);
        }
    }

    /// What isn't saved: keep it?
    fn ask(&mut self, ctx: &egui::Context) {
        if ctx.input(|i| i.viewport().close_requested()) && self.unsaved() && !self.leave {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.leaving = Some(Leaving::Close);
        }
        let Some(to) = self.leaving.clone() else { return };
        let mut go = false;
        egui::Modal::new("leaving".into()).show(ctx, |ui| {
            ui.set_width(380.0);
            ui.heading(self.name());
            ui.label("There are changes that aren't saved.");
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui.button("Save them").clicked() {
                    go = self.save();
                    self.leaving = None;
                }
                if ui.button("Throw them away").clicked() {
                    go = true;
                }
                if ui.button("Go on here").clicked() {
                    self.leaving = None;
                }
            });
        });
        if go {
            self.leaving = None;
            if to == Leaving::Close {
                self.leave = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            } else {
                self.leave_for(to);
            }
        }
    }
}

const WARN: Color32 = Color32::from_rgb(255, 190, 90);

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        self.whole(ui);
    }
}

impl App {
    fn whole(&mut self, ui: &mut egui::Ui) {
        if let Some(race) = &mut self.race {
            match race.try_wait() {
                Ok(None) => ui.ctx().request_repaint_after(Duration::from_millis(300)),
                Ok(Some(s)) => {
                    self.note = if s.success() { (HOW.into(), false) } else { ("The race ended with a fault: the game couldn't go on with this track.".into(), true) };
                    self.race = None;
                }
                Err(e) => {
                    self.note = (format!("The race: {e}"), true);
                    self.race = None;
                }
            }
        }
        let ctx = ui.ctx().clone();
        // (A window just opened may still get its size.)
        if self.young > 0 {
            self.young -= 1;
            ctx.request_repaint();
        }
        self.keys(&ctx);
        self.ask(&ctx);
        self.own_ask(&ctx);
        self.own_files(&ctx);
        egui::Panel::top("bar").show_inside(ui, |ui| {
            ui.add_space(4.0);
            self.bar(ui);
            ui.add_space(4.0);
        });
        egui::Panel::bottom("note").show_inside(ui, |ui| {
            let (text, bad) = &self.note;
            let text = if !text.is_empty() { text } else if self.own.is_some() { mine::HOW } else { HOW };
            ui.label(RichText::new(text).color(if *bad { Color32::from_rgb(255, 120, 100) } else { ui.visuals().text_color() }));
        });
        egui::Panel::left("tracks").default_size(230.0).show_inside(ui, |ui| self.tracks(ui));
        egui::Panel::right("side").default_size(320.0).show_inside(ui, |ui| self.side(ui));
        egui::CentralPanel::default().frame(egui::Frame::NONE).show_inside(ui, |ui| self.view(ui));
        self.gallery(&ctx);
        self.own_gallery(&ctx);
        self.own_store(&ctx);
        // A thing let go, a number typed to its end: one step is over.
        if !ctx.input(|i| i.pointer.any_down()) && !ctx.egui_wants_keyboard_input() {
            self.settle();
        }
    }
}

/// The window without a window: made-up mouse and keys. Skipped, loudly, without the folder `assets/`.
#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{vec2, Event, Pos2, RawInput, Rect};
    use editor::maths::length;
    use editor::{ground, recipe::{About, Bed}};
    use std::path::Path;

    struct Desk {
        app: App,
        ctx: egui::Context,
        time: f64,
        held: Modifiers,
        size: Vec2,
        /// The words of the last picture and where they stand.
        words: Vec<(String, Rect)>,
    }

    fn words(shape: &egui::Shape, seen: Rect, all: &mut Vec<(String, Rect)>) {
        match shape {
            egui::Shape::Vec(v) => v.iter().for_each(|s| words(s, seen, all)),
            egui::Shape::Text(t) if seen.contains_rect(t.visual_bounding_rect()) => all.push((t.galley.text().to_string(), t.visual_bounding_rect())),
            _ => {}
        }
    }

    impl Desk {
        fn new(name: &str) -> Option<Desk> {
            let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
            if !assets::folder::is_there(&root.join("assets")).unwrap_or(false) {
                eprintln!("SKIPPED: no assets/ (run `cargo xtask extract`)");
                return None;
            }
            let custom = root.join("target/test-editor").join(name);
            let _ = std::fs::remove_dir_all(&custom);
            std::fs::create_dir_all(&custom).unwrap();
            let game = Game::open(&root.join("assets"), &custom).unwrap();
            let doc = Document::open(&game, 0).unwrap();
            let mut desk = Desk { app: App::new(game, doc), ctx: egui::Context::default(), time: 0.0, held: Modifiers::NONE, size: vec2(1500.0, 900.0), words: vec![] };
            (0..3).for_each(|_| desk.picture(vec![]));
            Some(desk)
        }

        fn picture(&mut self, events: Vec<Event>) {
            self.time += 1.0 / 60.0;
            let input = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)), time: Some(self.time), modifiers: self.held, events, ..Default::default() };
            let app = &mut self.app;
            let out = self.ctx.run_ui(input, |ui| app.whole(ui));
            self.words.clear();
            out.shapes.iter().for_each(|s| words(&s.shape, s.clip_rect, &mut self.words));
        }

        fn button(&mut self, at: Pos2, pressed: bool) {
            let modifiers = self.held;
            self.picture(vec![Event::PointerMoved(at), Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers }]);
        }

        fn click(&mut self, at: Pos2) {
            self.button(at, true);
            self.button(at, false);
            self.picture(vec![]);
            // (Or the next click would be a double one.)
            self.time += 1.0;
        }

        /// Clicks on the first of these words in the window.
        fn press(&mut self, text: &str) {
            (0..3).for_each(|_| self.picture(vec![]));
            let at = self.words.iter().find(|(t, _)| t == text).unwrap_or_else(|| panic!("no '{text}' in the window: {:?}", self.words.iter().map(|w| &w.0).collect::<Vec<_>>())).1.center();
            self.click(at);
        }

        fn drag(&mut self, from: Pos2, by: Vec2) {
            self.button(from, true);
            for k in 1..=10 {
                self.picture(vec![Event::PointerMoved(from + by * (k as f32 / 10.0))]);
            }
            self.button(from + by, false);
            self.time += 1.0;
        }

        fn key(&mut self, key: Key, modifiers: Modifiers) {
            for pressed in [true, false] {
                self.held = modifiers;
                self.picture(vec![Event::Key { key, physical_key: None, pressed, repeat: false, modifiers }]);
            }
            self.held = Modifiers::NONE;
            self.picture(vec![]);
        }

        /// A place of the window where this thing is seen.
        fn find(&self, wanted: impl Fn(What) -> bool) -> (Pos2, What) {
            let rect = self.view();
            for y in (10..rect.height() as usize - 10).step_by(3) {
                for x in (10..rect.width() as usize - 10).step_by(3) {
                    let p = rect.min + vec2(x as f32, y as f32);
                    let there = |d: Vec2| self.app.at(p + d, rect).map(|a| a.0);
                    if let Some(w) = there(Vec2::ZERO).filter(|&w| wanted(w)) {
                        if [vec2(4.0, 0.0), vec2(-4.0, 0.0), vec2(0.0, 4.0), vec2(0.0, -4.0)].iter().all(|&d| there(d) == Some(w)) {
                            return (p, w);
                        }
                    }
                }
            }
            panic!("nothing like that is in view");
        }

        fn view(&self) -> Rect {
            self.app.seen.expect("the view")
        }
    }

    #[test]
    fn by_hand() {
        let Some(mut desk) = Desk::new("window") else { return };
        // Something small, that stands on the ground.
        let small = {
            let (s, t) = (&desk.app.scene, &desk.app.doc.now.track);
            let ids: Vec<Id> = s.pieces.iter().filter(|p| !p.backdrop && s.bounds_of(t, p.mesh).is_some_and(|(l, h)| h[0] - l[0] < 300.0 && h[1] - l[1] < 300.0)).map(|p| p.mesh).collect();
            ids
        };
        let (at, what) = desk.find(|w| matches!(w, What::Piece(id) if small.contains(&id)));
        let view = desk.view();
        desk.click(at);
        assert_eq!(desk.app.chosen[0], what);
        let many = desk.app.chosen.len();
        assert_eq!(desk.view(), view, "the view jumps when something is chosen");
        let first = desk.app.around().unwrap().0;

        // Dragged level: it goes along the ground, and stays under the mouse.
        desk.drag(at, vec2(60.0, 0.0));
        let moved = sub(desk.app.around().unwrap().0, first);
        assert!(moved[0].hypot(moved[1]) > 3.0 && moved[2].abs() < 0.01, "{moved:?}");
        // (To a whole unit, as the files have it: that is five dots here.)
        let close = |p: Pos2| (-7..=7).any(|x| (-7..=7).any(|y| desk.app.at(p + vec2(x as f32, y as f32), desk.view()).map(|a| a.0) == Some(what)));
        assert!(close(at + vec2(60.0, 0.0)) && !close(at - vec2(20.0, 0.0)));
        assert_eq!(desk.app.doc.undoable(), Some(MOVE));

        // With Shift: up.
        let (at, _) = desk.find(|w| w == what);
        desk.held = Modifiers::SHIFT;
        desk.drag(at, vec2(0.0, -50.0));
        desk.held = Modifiers::NONE;
        let up = sub(sub(desk.app.around().unwrap().0, first), moved);
        assert!(up[2] > 3.0 && up[0].hypot(up[1]) < 1.01, "{up:?}");

        // Each drag was one step.
        desk.key(Key::Z, Modifiers::COMMAND);
        let now = sub(desk.app.around().unwrap().0, first);
        assert!((0..3).all(|k| (now[k] - moved[k]).abs() < 0.01), "{now:?}");
        desk.key(Key::Z, Modifiers::COMMAND);
        assert_eq!(desk.app.around().unwrap().0, first);
        assert!(!desk.app.doc.unsaved());
        desk.key(Key::Y, Modifiers::COMMAND);
        assert!(desk.app.doc.unsaved());

        // A copy is what is chosen then; gone again.
        let pieces = desk.app.scene.pieces.len();
        desk.key(Key::D, Modifiers::COMMAND);
        assert_eq!(desk.app.scene.pieces.len(), pieces + many);
        assert!(desk.app.chosen.len() == many && !desk.app.chosen.contains(&what));
        desk.key(Key::Delete, Modifiers::NONE);
        assert_eq!((desk.app.scene.pieces.len(), desk.app.chosen.len()), (pieces, 0));

        // Another track isn't opened over it without asking; saved, it is.
        desk.key(Key::S, Modifiers::COMMAND);
        assert!(!desk.app.doc.unsaved() && desk.app.game.places[0].own, "{:?}", desk.app.note);

        // More than one thing, by Ctrl.
        let (a, one) = desk.find(|w| matches!(w, What::Piece(_)));
        desk.click(a);
        let first = desk.app.chosen.clone();
        assert_eq!(first[0], one);
        let (b, two) = desk.find(|w| matches!(w, What::Piece(_)) && !first.contains(&w));
        let ctrl = Modifiers::COMMAND | Modifiers::CTRL;
        desk.held = ctrl;
        desk.click(b);
        assert!(desk.app.chosen.contains(&two) && desk.app.chosen.starts_with(&first));
        desk.held = ctrl;
        desk.click(b);
        desk.held = Modifiers::NONE;
        assert_eq!(desk.app.chosen, first);
        desk.key(Key::Escape, Modifiers::NONE);
        assert!(desk.app.chosen.is_empty());
    }

    /// Everything the panel shows can be shown, for each sort of thing, and a track with changes asks before it goes.
    #[test]
    fn panels() {
        let Some(mut desk) = Desk::new("panels") else { return };
        desk.app.layers = Layers { solid: true, triggers: true, zones: true, hidden: true, ..Layers::default() };
        let track = &desk.app.doc.now.track;
        let trigger = What::Trigger(change::triggers(track)[0].0);
        let solid = desk.app.scene.pieces.iter().filter(|p| track.mesh(p.mesh).unwrap().points.is_some()).map(|p| What::Piece(p.mesh)).take(3).collect::<Vec<_>>();
        for what in [vec![trigger], vec![What::Point(0)], solid.clone(), vec![solid[0], trigger, What::Point(1)]] {
            desk.app.choose(what);
            desk.app.open_gallery();
            (0..3).for_each(|_| desk.picture(vec![]));
        }
        assert!(!desk.app.doc.unsaved(), "only looking has changed {:?}", desk.app.doc.undoable());
        desk.app.choose(solid);
        desk.app.gallery.as_mut().unwrap().all = true;
        desk.picture(vec![]);
        assert!(desk.app.gallery.as_ref().unwrap().everywhere.len() > 300);
        desk.app.delete();
        desk.app.leaving = Some(Leaving::To(3));
        desk.picture(vec![]);
        assert!(desk.app.doc.place == 0 && desk.app.leaving.is_some() && desk.app.doc.unsaved());
    }

    /// Scenery: chosen from what there is, dragged, set, copied, deleted; each one step to undo.
    #[test]
    fn scenery_by_hand() {
        let Some(mut desk) = Desk::new("window-things") else { return };
        desk.app.new_track(None);
        let own = |d: &Desk| d.app.own.as_ref().unwrap().doc.now.clone();
        let first = own(&desk);
        desk.app.open_store();
        (0..3).for_each(|_| desk.picture(vec![]));
        assert!(desk.app.small_things.len() > 10, "nothing to choose from is shown");
        // (The first of the little pictures: a click on it.)
        let window = desk.ctx.memory(|m| m.area_rect(egui::Id::new("store"))).unwrap();
        let mut y = 60.0;
        while own(&desk).things.is_empty() && y < 200.0 {
            desk.click(window.min + vec2(50.0, y));
            y += 20.0;
        }
        assert_eq!((own(&desk).things.len(), &desk.app.chosen[..]), (1, &[What::Thing(0)][..]));
        desk.app.store = None;
        (0..3).for_each(|_| desk.picture(vec![]));
        assert_eq!(desk.app.own.as_ref().unwrap().doc.undoable(), Some("new scenery"));

        // (One that is large enough to be hit with the mouse from up here.)
        let elsewhere = |d: &mut Desk, at: V3| {
            d.app.camera = Camera::above((sub(at, [500.0; 3]), add(at, [500.0; 3])));
            d.app.canvas = None;
            d.picture(vec![]);
        };
        let foot = desk.app.around().unwrap().0;
        elsewhere(&mut desk, add(foot, [0.0, 700.0, 0.0]));
        let p = desk.app.shelf.props(&desk.app.game, 0).unwrap().iter().find(|p| (300.0..600.0).contains(&p.wide())).unwrap().clone();
        desk.app.own_put(&p);
        desk.picture(vec![]);
        let before = own(&desk);
        assert_eq!(before.things.len(), 2);
        desk.app.choose(vec![]);
        desk.picture(vec![]);
        let (at, piece) = desk.find(|w| desk.app.meant(w) == Some(What::Thing(1)));
        desk.click(at);
        assert_eq!((&desk.app.chosen[..], desk.app.meant(piece)), (&[What::Thing(1)][..], Some(What::Thing(1))));
        desk.drag(at, vec2(-60.0, 20.0));
        let now = own(&desk);
        let gone = [now.things[1].at[0] - before.things[1].at[0], now.things[1].at[1] - before.things[1].at[1]];
        assert!(gone[0].hypot(gone[1]) > 50.0 && now.things[1].up == before.things[1].up && now.things[0] == before.things[0], "{gone:?}");
        assert_eq!(now.points, first.points);

        desk.key(Key::D, Modifiers::COMMAND);
        assert_eq!((own(&desk).things.len(), &desk.app.chosen[..]), (3, &[What::Thing(2)][..]));
        desk.key(Key::Delete, Modifiers::NONE);
        assert_eq!(own(&desk), now);
        for _ in 0..5 {
            desk.key(Key::Z, Modifiers::COMMAND);
        }
        assert_eq!(own(&desk), first);
        assert!(!desk.app.unsaved() || desk.app.own.as_ref().unwrap().doc.undoable().is_none());
    }

    /// A model of one's own: put down, and when its file changes the track does.
    #[test]
    fn model_by_hand() {
        let Some(mut desk) = Desk::new("window-model") else { return };
        let to = desk.app.game.custom.join("scenery");
        std::fs::create_dir_all(&to).unwrap();
        let hut = std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/hut.glb")).unwrap();
        std::fs::write(to.join("hut.glb"), &hut).unwrap();
        desk.app.new_track(None);
        desk.app.open_store();
        desk.app.store.as_mut().unwrap().from = things::From::Mine;
        (0..3).for_each(|_| desk.picture(vec![]));
        assert_eq!(desk.app.small_things.len(), 1, "the model isn't shown");
        let p = desk.app.shelf.file(&desk.app.game, "hut.glb").unwrap();
        desk.app.own_put(&p);
        assert!(desk.app.own_save(false), "{:?}", desk.app.note);
        assert!(!desk.app.unsaved());

        let later = |d: &mut Desk| {
            d.app.looked -= Duration::from_secs(1);
            d.picture(vec![]);
        };
        later(&mut desk);
        assert!(!desk.app.unsaved(), "nothing has changed");
        let problems = |d: &Desk| d.app.own.as_ref().unwrap().baked.problems.len();
        std::fs::write(to.join("hut.glb"), &hut[..500]).unwrap();
        later(&mut desk);
        assert_eq!((problems(&desk), desk.app.unsaved()), (1, true));
        std::fs::write(to.join("hut.glb"), &hut).unwrap();
        later(&mut desk);
        // (Its walls, roof, flag and solid shape.)
        assert_eq!((problems(&desk), desk.app.own.as_ref().unwrap().baked.things.len()), (0, 4));
    }

    /// Movement, set in the panel: something from an original that moves there told to stand still, turning and going there and back.
    #[test]
    fn movement_by_hand() {
        let Some(mut desk) = Desk::new("window-motion") else { return };
        desk.size = vec2(1500.0, 1400.0);
        desk.app.new_track(None);
        let thing = |d: &Desk| d.app.own.as_ref().unwrap().doc.now.things[0].clone();
        let anims = |d: &Desk| editor::moving::moved_nodes(&d.app.own.as_ref().unwrap().baked.track).len();
        let p = desk.app.shelf.props(&desk.app.game, 13).unwrap().iter().find(|p| p.moves()).unwrap().clone();
        let none = anims(&desk);
        desk.app.own_put(&p);
        let plain = thing(&desk);
        assert!(!plain.still && plain.motion.is_none() && anims(&desk) > none);
        desk.press("Moves as it does there");
        assert!(thing(&desk).still && anims(&desk) == none);
        desk.press("Turns");
        let turns = thing(&desk).motion.unwrap();
        assert!(turns.turns != 0.0 && turns.goes == [0.0; 3] && turns.about == About::Upright && anims(&desk) == none + 1);
        desk.press("like a top");
        desk.press("like a wheel");
        assert_eq!(thing(&desk).motion.unwrap().about, About::Across);
        desk.press("Goes there and back");
        let both = thing(&desk).motion.unwrap();
        assert!(both.goes != [0.0; 3] && both.turns == turns.turns);
        // (A number dragged is one step.)
        (0..3).for_each(|_| desk.picture(vec![]));
        let up = desk.words.iter().find(|w| w.0.starts_with("up")).expect("how far up").1.center();
        desk.drag(up, vec2(40.0, 0.0));
        assert!(thing(&desk).motion.unwrap().goes[2] > both.goes[2] + 10.0);
        desk.key(Key::Z, Modifiers::COMMAND);
        assert_eq!(thing(&desk).motion.as_ref(), Some(&both));
        desk.press("Turns");
        desk.press("Goes there and back");
        assert_eq!(thing(&desk).motion, None);
        (0..6).for_each(|_| desk.key(Key::Z, Modifiers::COMMAND));
        assert_eq!(thing(&desk), plain);
        // One that stands still in the originals hasn't the first of these.
        let p = desk.app.shelf.props(&desk.app.game, 0).unwrap().iter().find(|p| !p.moves()).unwrap().clone();
        desk.app.own_put(&p);
        (0..3).for_each(|_| desk.picture(vec![]));
        assert!(!desk.words.iter().any(|w| w.0 == "Moves as it does there") && desk.words.iter().any(|w| w.0 == "Turns"));
    }

    /// A new track along an original's way, from the list on the left.
    #[test]
    fn along_an_original_by_hand() {
        let Some(mut desk) = Desk::new("window-along") else { return };
        desk.size = vec2(1500.0, 1400.0);
        (0..3).for_each(|_| desk.picture(vec![]));
        desk.press("+ New track along ...");
        // (The name is in the list behind as well: the button is what came last.)
        (0..3).for_each(|_| desk.picture(vec![]));
        let at = desk.words.iter().rfind(|w| w.0 == "Scrapper's Run").unwrap().1.center();
        desk.click(at);
        let own = desk.app.own.as_ref().expect("the new track");
        assert_eq!((own.doc.now.sky, own.doc.now.place, own.folder.is_none()), (9, 0, true));
        assert!(own.doc.now.points.len() > 30 && own.doc.now.things.len() > 20 && desk.app.unsaved());

        // The same without its scenery.
        desk.press("+ New track along ...");
        desk.press("with its scenery");
        (0..3).for_each(|_| desk.picture(vec![]));
        let at = desk.words.iter().rfind(|w| w.0 == "Scrapper's Run").unwrap().1.center();
        desk.click(at);
        desk.press("Throw them away");
        let bare = &desk.app.own.as_ref().unwrap().doc.now;
        assert!(bare.things.is_empty() && bare.points.len() > 30);
    }

    /// The planet's own things from the store, and what happens to a thing, chosen in the panel.
    #[test]
    fn events_by_hand() {
        use editor::recipe::Event;
        let Some(mut desk) = Desk::new("window-events") else { return };
        desk.size = vec2(1500.0, 1400.0);
        desk.app.new_track(None);
        let thing = |d: &Desk, k: usize| d.app.own.as_ref().unwrap().doc.now.things[k].clone();
        desk.app.open_store();
        desk.app.store.as_mut().unwrap().from = things::From::Planet;
        (0..3).for_each(|_| desk.picture(vec![]));
        assert_eq!(desk.app.small_things.len(), 2, "Tatooine's balloon and the light aren't shown");
        let p = desk.app.shelf.native(&desk.app.game, editor::native::Native::Balloon, 0).unwrap();
        desk.app.store = None;
        desk.app.own_put(&p);
        (0..3).for_each(|_| desk.picture(vec![]));
        assert!(desk.words.iter().any(|w| w.0 == "Goes there and back") && !desk.words.iter().any(|w| w.0 == "Turns" || w.0 == "Nothing happens to it"));
        desk.press("Goes there and back");
        assert!(thing(&desk, 0).motion.is_some_and(|m| m.goes != [0.0; 3]));

        let p = desk.app.shelf.props(&desk.app.game, 0).unwrap().iter().find(|p| !p.moves()).unwrap().clone();
        desk.app.own_put(&p);
        let plain = thing(&desk, 1);
        for (was, text, what) in [
            ("Nothing happens to it", "It bursts when a pod hits it", Event::Bursts),
            ("It bursts when a pod hits it", "It topples over", Event::Topples),
            ("It topples over", "It blows up", Event::BlowsUp),
            ("It blows up", "It costs an engine", Event::CostsEngine),
            ("It costs an engine", "It opens and shuts", Event::OpensAndShuts),
            ("It opens and shuts", "It goes away", Event::Vanishes),
            ("It goes away", "It starts over", Event::StartsOver),
            ("It starts over", "It begins to move", Event::SetsOff),
        ] {
            desk.press(was);
            desk.press(text);
            let now = thing(&desk, 1);
            assert_eq!(now.happens.map(|h| (h.what, h.lap)), Some((what, what.first())));
            // (What was made to move once goes on having its movement.)
            assert!(now.motion.is_some() || !what.needs_one());
        }
        (0..3).for_each(|_| desk.picture(vec![]));
        let lap = desk.words.iter().find(|w| w.0 == "From lap").expect("the lap").1;
        desk.drag(lap.right_center() + vec2(20.0, 0.0), vec2(60.0, 0.0));
        assert!(thing(&desk, 1).happens.is_some_and(|h| h.lap > 1 && h.what == Event::SetsOff));
        (0..9).for_each(|_| desk.key(Key::Z, Modifiers::COMMAND));
        assert_eq!(thing(&desk, 1), plain);
    }

    /// A side road: made, one of its points dragged, a point more in it, and gone again.
    #[test]
    fn side_road_by_hand() {
        let Some(mut desk) = Desk::new("window-side") else { return };
        desk.app.new_track(None);
        let own = |d: &Desk| d.app.own.as_ref().unwrap().doc.now.clone();
        let first = own(&desk);
        let n = first.points.len();
        desk.app.own_branch(3);
        (0..3).for_each(|_| desk.picture(vec![]));
        assert_eq!((&desk.app.chosen[..], own(&desk).count()), (&[What::Point(n)][..], n + 3));
        assert!(desk.app.marked().len() > 1, "its stretch isn't marked");

        let made = own(&desk);
        let (at, w) = desk.find(|w| matches!(w, What::Point(k) if k >= n));
        let What::Point(k) = w else { unreachable!() };
        desk.click(at);
        assert_eq!(desk.app.chosen, [w]);
        desk.drag(at, vec2(30.0, 10.0));
        let now = own(&desk);
        assert!(length(sub(now.point(k).unwrap().at, made.point(k).unwrap().at)) > 20.0);
        assert_eq!(now.points, first.points);

        desk.key(Key::D, Modifiers::COMMAND);
        assert_eq!((&desk.app.chosen[..], own(&desk).sides[0].points.len()), (&[What::Point(k + 1)][..], 4));
        // (Points of the round and of the side road at once, all shown.)
        desk.app.choose((0..n + 4).map(What::Point).collect());
        desk.picture(vec![]);
        desk.app.choose((n..n + 4).map(What::Point).collect());
        (0..3).for_each(|_| desk.picture(vec![]));
        desk.key(Key::Delete, Modifiers::NONE);
        assert_eq!(own(&desk), first);
        desk.app.own_branch(0);
        assert!(desk.app.note.1 && own(&desk) == first, "a side road from the start");
    }

    /// What holds on a stretch, set in the panel: a strip and its looks, a kind of ground, a tunnel; and each taken back.
    #[test]
    fn stretch_by_hand() {
        let Some(mut desk) = Desk::new("window-stretch") else { return };
        // (Tall enough for the whole panel.)
        desk.size = vec2(1500.0, 2400.0);
        desk.app.new_track(None);
        let bed = |d: &Desk| d.app.own.as_ref().unwrap().doc.now.points[3].bed.clone();
        desk.app.choose(vec![What::Point(3)]);
        let plain = bed(&desk);

        desk.press("Strips and patches (0)");
        desk.press("+ Strip");
        let strip = bed(&desk).strips[0].clone();
        assert_eq!((bed(&desk).strips.len(), strip.ground, strip.coat.is_some()), (1, 0, true));
        assert!(desk.app.own.as_ref().unwrap().doc.now.points.iter().enumerate().all(|(k, p)| k == 3 || p.bed == plain), "other stretches got it too");
        desk.press("Looks like the road");
        assert!(bed(&desk).strips[0].coat.is_none());
        desk.key(Key::Z, Modifiers::COMMAND);
        assert_eq!(bed(&desk).strips, [strip.clone()]);

        // (The stretch's own kinds are folded up; if they were not, the strip's would stand below them.)
        desk.press("Its ground: ordinary");
        let lava = ground::KINDS.iter().find(|k| k.bit == 14).unwrap().what;
        (0..3).for_each(|_| desk.picture(vec![]));
        let of_strip = desk.words.iter().filter(|w| w.0 == lava).map(|w| w.1.center()).max_by(|a, b| a.y.total_cmp(&b.y)).expect("the kinds of ground");
        desk.click(of_strip);
        assert_eq!((bed(&desk).strips[0].ground, bed(&desk).ground), (1 << 14, plain.ground));

        desk.app.role = Some(beds::Dress::Strip(vec![beds::Of::Point(3)], 0));
        (0..5).for_each(|_| desk.picture(vec![]));
        assert!(desk.words.iter().any(|w| w.0 == "Texture for the strip"), "the gallery");
        desk.app.role = None;
        // (Grabvine's water: the road lies under it unless one says so.)
        (0..3).for_each(|_| desk.picture(vec![]));
        assert!(!desk.words.iter().any(|w| w.0 == "The road lies under it"));
        let role = beds::Dress::Strip(vec![beds::Of::Point(3)], 0);
        desk.app.own_step("texture", |r, _| Ok(role.put(r, editor::recipe::Named::new(13, 1328))));
        desk.press("The road lies under it");
        assert!(bed(&desk).strips[0].bare);
        (0..2).for_each(|_| desk.key(Key::Z, Modifiers::COMMAND));

        // Looks of its own: a texture chosen for the road here, turned, and taken back.
        desk.press("Looks like the whole track");
        (0..2).for_each(|_| desk.picture(vec![]));
        assert!(desk.words.iter().any(|w| w.0 == "Road here") && !desk.words.iter().any(|w| w.0 == "As the whole track"));
        let role = beds::Dress::Stretch(vec![beds::Of::Point(3)], editor::coats::Role::Road);
        desk.app.role = Some(role.clone());
        (0..5).for_each(|_| desk.picture(vec![]));
        assert!(desk.words.iter().any(|w| w.0 == "Texture for the road here"), "the gallery");
        desk.app.role = None;
        let there = desk.app.shelf.coats(&desk.app.game, 17).unwrap().usual()[1];
        desk.app.own_step("texture", |r, _| Ok(role.put(r, editor::recipe::Named::new(17, there))));
        assert_eq!(bed(&desk).coats.map(|c| c.map(|c| c.texture)), [Some(there), None, None]);
        (0..3).for_each(|_| desk.picture(vec![]));
        // (The whole track's own can be turned too.)
        let here = desk.words.iter().find(|w| w.0 == "Road here").unwrap().1.center();
        let turn = desk.words.iter().filter(|w| w.0 == "turned 0°").map(|w| w.1.center()).min_by(|a, b| a.distance(here).total_cmp(&b.distance(here))).unwrap();
        desk.click(turn);
        assert_eq!(bed(&desk).coats[0].unwrap().turns, 1);
        desk.press("As the whole track");
        assert_eq!(bed(&desk).coats, [None; 3]);
        desk.press("Light on it");
        assert_eq!(bed(&desk).tint, Some([1.0; 3]));
        (0..4).for_each(|_| desk.key(Key::Z, Modifiers::COMMAND));

        let before = bed(&desk);
        desk.press("A tunnel");
        let now = bed(&desk);
        assert!(now.roof > 0.0 && now.air.as_ref().is_some_and(|a| a.echo) && now.ground >> 11 & 1 == 1, "{now:?}");
        assert!(desk.app.own.as_ref().unwrap().baked.problems.is_empty(), "{:?}", desk.app.own.as_ref().unwrap().baked.problems);
        // (Alone it is too short to fly in, and that is said.)
        desk.press("round, to fly in");
        assert!(bed(&desk).flies && desk.app.own.as_ref().unwrap().baked.problems.iter().any(|p| p.text.contains("without weight")));
        desk.press("round, to fly in");
        assert_eq!(bed(&desk), now);
        desk.press("round, to fly in");
        desk.press("A tunnel");
        assert_eq!(bed(&desk), before);
        desk.press("Delete the strip");
        assert_eq!(bed(&desk), plain);
        // (Lava, tunnel, round, not round, round, no tunnel, no strip: seven steps after the strip came.)
        (0..7).for_each(|_| desk.key(Key::Z, Modifiers::COMMAND));
        assert_eq!(bed(&desk), Bed { strips: vec![strip], ..plain.clone() });
        desk.key(Key::Z, Modifiers::COMMAND);
        assert_eq!(bed(&desk), plain);
    }

    /// A track of one's own: made, a point dragged, taken back, a point more, saved, another opened, and out of the game again.
    #[test]
    fn own_track_by_hand() {
        let Some(mut desk) = Desk::new("window-own") else { return };
        desk.app.new_track(None);
        (0..3).for_each(|_| desk.picture(vec![]));
        let own = |d: &Desk| d.app.own.as_ref().unwrap().doc.now.clone();
        let first = own(&desk);

        // The road stands for its points: a click on it chooses the one it comes from.
        let (at, piece) = desk.find(|w| matches!(w, What::Piece(id) if desk.app.own.as_ref().unwrap().baked.stretch.contains_key(&id)));
        desk.click(at);
        assert_eq!(desk.app.chosen, [desk.app.meant(piece).unwrap()]);
        assert!(matches!(desk.app.chosen[0], What::Point(_)));

        let (at, what) = desk.find(|w| matches!(w, What::Point(k) if k > 1));
        let What::Point(k) = what else { unreachable!() };
        desk.click(at);
        assert_eq!(desk.app.chosen, [what]);
        desk.drag(at, vec2(40.0, 0.0));
        let moved = sub(own(&desk).points[k].at, first.points[k].at);
        assert!(moved[0].hypot(moved[1]) > 3.0 && moved[2].abs() < 0.01, "{moved:?}");
        assert!((0..first.points.len()).all(|n| n == k || own(&desk).points[n] == first.points[n]), "other points moved too");
        // (What is shown is made of the new points.)
        assert_eq!(desk.app.doc.now.spline.points.len(), first.points.len());
        assert!(length(sub(desk.app.doc.now.spline.points[k].position, own(&desk).points[k].at)) < 20.0);
        desk.key(Key::Z, Modifiers::COMMAND);
        assert_eq!(own(&desk), first);
        desk.key(Key::Y, Modifiers::COMMAND);
        assert_ne!(own(&desk), first);

        desk.key(Key::D, Modifiers::COMMAND);
        assert_eq!((own(&desk).points.len(), &desk.app.chosen[..]), (first.points.len() + 1, &[What::Point(k + 1)][..]));
        desk.key(Key::Delete, Modifiers::NONE);
        assert_eq!((own(&desk).points.len(), desk.app.chosen.len()), (first.points.len(), 0));

        // Saved: in the list, in the game, and the same when it is opened again.
        assert!(desk.app.unsaved());
        desk.key(Key::S, Modifiers::COMMAND);
        assert!(!desk.app.unsaved() && desk.app.game.places[0].own, "{:?}", desk.app.note);
        assert_eq!((desk.app.mine.len(), desk.app.mine[0].in_game), (1, Some(0)));
        let (kept, folder) = (own(&desk), desk.app.mine[0].folder.clone());
        desk.app.open(1);
        desk.picture(vec![]);
        assert!(desk.app.own.is_none());
        desk.app.open_own(&folder);
        desk.picture(vec![]);
        assert_eq!(own(&desk), kept);

        desk.app.own_take_out();
        assert!(!desk.app.game.places[0].own && desk.app.mine.len() == 1 && desk.app.mine[0].in_game.is_none(), "{:?}", desk.app.note);
    }

    /// One's own changes to an original aren't put away without asking.
    #[test]
    fn own_track_asks_first() {
        let Some(mut desk) = Desk::new("window-asks") else { return };
        desk.app.doc.change("move", |s| change::moved(s, &[What::Point(3)], &Move::by([5.0, 0.0, 0.0]))).unwrap();
        assert!(desk.app.save());
        desk.app.new_track(None);
        desk.picture(vec![]);
        assert!(!desk.app.save() && desk.app.asked == Some(false));
        desk.picture(vec![]);
        assert!(desk.app.mine.is_empty(), "it was saved unasked");
        desk.app.asked = None;
        desk.app.sure = true;
        assert!(desk.app.save(), "{:?}", desk.app.note);
        assert_eq!(desk.app.mine[0].in_game, Some(0));
    }
}
