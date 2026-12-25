//! The window's part for scenery.

use std::sync::Arc;
use std::time::{Duration, Instant};

use eframe::egui::{self, ComboBox, DragValue, RichText, Sense, Vec2};

use editor::game::PLANETS;
use editor::maths::{add, times, V3};
use editor::native;
use editor::recipe::{About, Event, Happens, Motion, Recipe, Source, Thing, QUICKEST, TAKES};
use editor::scene::What;
use editor::model::METRE;
use editor::scenery::{self, Prop, LARGE};

use super::{App, WARN};

/// Where the things to put beside the road are from.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum From {
    Track(usize),
    /// Models of one's own.
    Mine,
    /// What the planet has where the track is raced.
    Planet,
}

pub(super) struct Store {
    pub(super) from: From,
    /// Also parts of the landscape.
    large: bool,
}

const MINE: &str = "My own models (Blender)";
/// So often the files are looked at.
const EACH: Duration = Duration::from_millis(700);
/// A little picture's width.
const SMALL: usize = 96;

impl App {
    /// The numbers of the pieces of scenery chosen.
    pub(super) fn chosen_things(&self) -> Vec<usize> {
        self.chosen.iter().filter_map(|w| if let What::Thing(k) = *w { Some(k) } else { None }).collect()
    }

    pub(super) fn open_store(&mut self) {
        let Some(own) = &self.own else { return };
        self.role = None;
        self.store = Some(Store { from: From::Track(own.doc.now.sky), large: false });
    }

    /// Everything there is, to click on.
    pub(super) fn own_store(&mut self, ctx: &egui::Context) {
        let Some(store) = &self.store else { return };
        let Some(own) = &self.own else {
            self.store = None;
            return;
        };
        let planet = self.game.places[own.doc.now.place].planet;
        let of_planet = format!("The game's own for {}", PLANETS[usize::from(planet)]);
        let (mut open, mut from, mut large, mut wanted) = (true, store.from, store.large, None);
        egui::Window::new("Put something beside the road").id("store".into()).open(&mut open).default_size([580.0, 520.0]).default_pos([260.0, 120.0]).show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.label("From");
                ComboBox::from_id_salt("store of").width(230.0).selected_text(match from {
                    From::Track(t) => &self.game.places[t].first_name,
                    From::Mine => MINE,
                    From::Planet => &of_planet,
                }).height(400.0).show_ui(ui, |ui| {
                    ui.selectable_value(&mut from, From::Mine, MINE);
                    ui.selectable_value(&mut from, From::Planet, &of_planet).on_hover_text("Things the game has of its own there: they move, burn, shine or fall over.");
                    for (k, p) in self.game.places.iter().enumerate() {
                        ui.selectable_value(&mut from, From::Track(k), &p.first_name);
                    }
                });
                if let From::Track(_) = from {
                    ui.checkbox(&mut large, "Parts of the landscape too").on_hover_text("Cliffs, hills, pieces of road: whatever is wider than a thing usually is.");
                } else if from == From::Mine && ui.button("Open the folder").on_hover_text("custom/scenery: put your .glb files there").clicked() {
                    self.open_folder();
                }
            });
            let track = match from {
                From::Track(t) => t,
                From::Mine => return wanted = self.own_models(ui),
                From::Planet => return wanted = self.of_planet(ui, planet),
            };
            ui.label(RichText::new("Click on something: it is put on the ground in the middle of the view. Then drag it where you want it.").weak());
            let props = match self.shelf.props(&self.game, track) {
                Ok(p) => p,
                Err(e) => return drop(ui.label(e)),
            };
            egui::ScrollArea::vertical().id_salt(track).auto_shrink(false).show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    for (k, p) in props.iter().enumerate().filter(|(_, p)| large || p.wide() <= LARGE) {
                        let size: V3 = std::array::from_fn(|k| p.high[k] - p.low[k]);
                        let hint = format!("{:.0} by {:.0}, {:.0} high; {} faces. A pod is about 40 wide.", size[0], size[1], size[2], p.faces);
                        if self.small_thing(ui, format!("{track} {k}"), p).on_hover_text(hint).clicked() {
                            wanted = Some(p.clone());
                        }
                    }
                });
            });
        });
        self.store = open.then_some(Store { from, large });
        if let Some(p) = wanted {
            self.own_put(&p);
        }
    }

    fn small_thing(&mut self, ui: &mut egui::Ui, key: String, p: &Prop) -> egui::Response {
        let (rect, r) = ui.allocate_exact_size(Vec2::splat(SMALL as f32), Sense::click());
        if !ui.is_rect_visible(rect) {
            return r;
        }
        if !self.small_things.contains_key(&key) {
            let c = p.picture(&self.game, SMALL);
            let image = egui::ColorImage::from_rgb([c.width, c.height], c.rgb.as_flattened());
            self.small_things.insert(key.clone(), ui.ctx().load_texture("thing", image, egui::TextureOptions::LINEAR));
        }
        let whole = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
        ui.painter().image(self.small_things[&key].id(), rect, whole, egui::Color32::WHITE);
        if r.hovered() {
            ui.painter().rect_stroke(rect, 2.0, egui::Stroke::new(2.0, WARN), egui::StrokeKind::Inside);
        }
        r
    }

    /// The models in `custom/scenery`; the one clicked on.
    fn own_models(&mut self, ui: &mut egui::Ui) -> Option<Arc<Prop>> {
        let files = scenery::files(&self.game);
        ui.label(RichText::new(if files.is_empty() { "There is none yet." } else { "Click on one: it is put on the ground in the middle of the view." }).weak());
        let mut wanted = None;
        egui::ScrollArea::vertical().id_salt("mine").auto_shrink(false).show(ui, |ui| {
            for name in files {
                ui.horizontal(|ui| match self.shelf.file(&self.game, &name) {
                    Ok(p) => {
                        let key = format!("{name} {:?}", scenery::stamp(&self.game, &name));
                        if self.small_thing(ui, key, &p).clicked() {
                            wanted = Some(p.clone());
                        }
                        let size: V3 = std::array::from_fn(|k| p.high[k] - p.low[k]);
                        ui.label(format!("{name}\n{:.0} by {:.0}, {:.0} high; {} faces", size[0], size[1], size[2], p.faces));
                    }
                    Err(e) => drop(ui.label(RichText::new(e).color(WARN))),
                });
            }
            ui.collapsing("From Blender", |ui| {
                ui.label("File, Export, glTF 2.0 (.glb), into the folder custom/scenery. Blender's floor is the ground here: what is below it goes into the ground.");
                ui.label(format!("One metre in Blender is {METRE:.0} here; a pod is about 4 metres wide."));
                ui.label("Colours and one picture for each material (Base Color) come along; pictures are made 64 by 64 or 64 by 32 dots, as the game has them.");
                ui.label("Pods run into what is seen. For something simpler, put another object around it with \"solid\" in its name: that one isn't seen.");
                ui.label("Exported again, it changes here by itself.");
            });
        });
        wanted
    }

    /// What the planet has of its own; the one clicked on.
    fn of_planet(&mut self, ui: &mut egui::Ui, planet: u8) -> Option<Arc<Prop>> {
        let there: Vec<_> = native::ALL.iter().filter(|i| i.what.kind(planet).is_some()).collect();
        let name = PLANETS[usize::from(planet)];
        ui.label(RichText::new(format!("Click on one: it is put in the middle of the view. All but the light are there for tracks on {name} only: which planet it is depends on the track whose place this one takes.")).weak());
        let mut wanted = None;
        for i in there {
            ui.horizontal(|ui| match self.shelf.native(&self.game, i.what, planet) {
                Ok(p) => {
                    if self.small_thing(ui, format!("{} {planet}", i.key), &p).clicked() {
                        wanted = Some(p.clone());
                    }
                    ui.label(format!("{}\n{}", i.name, i.hint));
                }
                Err(e) => drop(ui.label(RichText::new(e).color(WARN))),
            });
        }
        wanted
    }

    fn open_folder(&mut self) {
        let folder = self.game.custom.join(scenery::FOLDER);
        let done = std::fs::create_dir_all(&folder).and_then(|()| folder.canonicalize());
        // (Windows' own programs don't know the long form of a path.)
        let done = done.and_then(|f| std::process::Command::new(if cfg!(windows) { "explorer" } else { "xdg-open" }).arg(f.to_string_lossy().trim_start_matches(r"\\?\")).spawn());
        if let Err(e) = done {
            self.note = (format!("{}: {e}", folder.display()), true);
        }
    }

    /// A model that has been written anew is shown as it is now.
    pub(super) fn own_files(&mut self, ctx: &egui::Context) {
        let Some(own) = self.own.as_mut().filter(|o| o.doc.now.things.iter().any(|t| matches!(t.source, Source::File(_)))) else { return };
        ctx.request_repaint_after(EACH);
        if self.looked.elapsed() < EACH || self.grip.is_some() {
            return;
        }
        self.looked = Instant::now();
        if self.shelf.outdated(&self.game, &own.doc.now.things) {
            match own.again(&self.game, &mut self.shelf) {
                Ok(()) => {
                    own.doc.outside();
                    self.show_own();
                    self.say("A model has changed.");
                }
                Err(e) => self.note = (e, true),
            }
        }
    }

    /// Puts something on the ground in the middle of the view.
    pub(super) fn own_put(&mut self, p: &Prop) {
        let ahead = self.camera.axes()[2];
        // (Where there is no ground: some way off.)
        let at = self.seen.and_then(|r| self.at(r.center(), r)).map_or_else(|| add(self.camera.place, times(ahead, 800.0)), |a| a.1);
        let thing = Thing { source: p.source.clone(), at: [at[0].round(), at[1].round()], up: p.up, turn: 0.0, size: 1.0, solid: p.solid(), happens: None, still: false, motion: None };
        let new = self.own_step("new scenery", |r, _| {
            r.things.push(thing);
            Ok(r.things.len() - 1)
        });
        if let Some(k) = new {
            self.choose(vec![What::Thing(k)]);
            self.say("It is chosen: drag it to where you want it. Ctrl+D makes another one.");
        }
    }

    pub(super) fn own_things(&mut self, ui: &mut egui::Ui, things: &[usize], now: &mut Recipe, name: &mut &'static str) {
        let first = now.things[things[0]].clone();
        ui.heading(if things.len() == 1 { "Scenery".into() } else { format!("{} pieces of scenery", things.len()) });
        if let ([_], from) = (things, &first.source) {
            ui.label(match from {
                Source::Original { track, .. } => format!("From {}", self.game.places[*track].first_name),
                Source::File(name) => format!("From the file {name}"),
                Source::Planet(n) => format!("{}. {}", n.info().name, n.info().hint),
            });
        }
        self.place_fields(ui);
        let native = things.iter().any(|&k| matches!(now.things[k].source, Source::Planet(_)));
        egui::Grid::new("thing").num_columns(2).show(ui, |ui| {
            let mut v = now.things[things[0]].up;
            ui.label("Above the ground").on_hover_text("It stands on the ground below it, also when that is changed. Below 0: it is sunk into it.");
            if ui.add(DragValue::new(&mut v).speed(0.5).max_decimals(0).range(-5000.0..=5000.0)).changed() {
                let by = v - now.things[things[0]].up;
                things.iter().for_each(|&k| now.things[k].up += by);
                *name = "above the ground";
            }
            ui.end_row();
        });
        if native {
            self.own_native(ui, things, now, name);
            return self.own_buttons(ui, now);
        }
        let many = things.iter().filter(|&&k| now.things[k].solid).count();
        let mut on = many == things.len();
        let some = many != 0 && !on;
        if ui.add(egui::Checkbox::new(&mut on, "Pods run into it").indeterminate(some)).changed() {
            things.iter().for_each(|&k| now.things[k].solid = on);
            *name = "solid or not";
        }
        self.own_event(ui, things, now, name);
        self.own_motion(ui, things, now, name);
        self.own_buttons(ui, now);
    }

    fn own_buttons(&mut self, ui: &mut egui::Ui, now: &mut Recipe) {
        let mut wanted = None;
        ui.horizontal(|ui| {
            for (text, keys) in [("Copy", "Ctrl+D"), ("Delete", "Delete")] {
                if ui.button(text).on_hover_text(keys).clicked() {
                    wanted = Some(text);
                }
            }
        });
        match wanted {
            Some("Copy") => self.copy(),
            Some(_) => self.delete(),
            None => return,
        }
        if let Some(own) = &self.own {
            *now = own.doc.now.clone();
        }
    }

    /// What happens to the things in a race. Shown is the first's.
    fn own_event(&mut self, ui: &mut egui::Ui, things: &[usize], now: &mut Recipe, name: &mut &'static str) {
        const TEXTS: [(Event, &str, &str); 8] = [
            (Event::Bursts, "It bursts when a pod hits it", "For pods that are fast enough. It slows them down. It has to stand on the road or at its edge."),
            (Event::Topples, "It topples over", "Towards the road, or ahead if it stands on it. The ground shakes, and pods run into it where it lies."),
            (Event::SetsOff, "It begins to move", "It goes where you say below, and stays there: a gate that opens, a bridge that comes down."),
            (Event::BlowsUp, "It blows up", "The ground shakes, then it is gone: a wall that opens a new way. The game does it from the second lap on."),
            (Event::Vanishes, "It goes away", "All at once and without a sound, before the first pod is there: a wall across a way that is open from the second lap on."),
            (Event::StartsOver, "It starts over", "What moves on and on begins again as the first pod comes, so that a ship flies by just then. It waits at its beginning for a second or two before."),
            (Event::OpensAndShuts, "It opens and shuts", "A door: it goes where you say below when a pod comes, and back when the next one does (after 3 seconds at the soonest)."),
            (Event::CostsEngine, "It costs an engine", "A trap: your pod loses an engine when it goes through, and is wrecked a moment later. Something that isn't solid, or an arch, with a way round it."),
        ];
        let planet = self.game.places[now.place].planet;
        let was = now.things[things[0]].happens;
        let mut what = was.map(|h| h.what);
        let text = |e: Option<Event>| TEXTS.iter().find(|t| Some(t.0) == e).map_or("Nothing happens to it", |t| t.1);
        ComboBox::from_id_salt("happens").width(230.0).selected_text(text(what)).show_ui(ui, |ui| {
            ui.selectable_value(&mut what, None, text(None));
            for (e, text, hint) in TEXTS.iter().filter(|t| t.0.kind(planet).is_some()) {
                ui.selectable_value(&mut what, Some(*e), *text).on_hover_text(*hint);
            }
        });
        let mut now_so = if what == was.map(|h| h.what) { was } else { what.map(Happens::new) };
        if let Some(h) = &mut now_so {
            ui.indent("happens", |ui| {
                ui.horizontal(|ui| {
                    ui.label("From lap");
                    ui.add(DragValue::new(&mut h.lap).speed(0.05).range(h.what.first()..=3));
                    ui.label(if matches!(h.what, Event::OpensAndShuts | Event::CostsEngine) { "on" } else { "on, once in a race" });
                });
                match h.what {
                    Event::Bursts => {}
                    Event::OpensAndShuts => drop(ui.label(RichText::new("Every pod that comes by does it, not only yours.").weak())),
                    Event::CostsEngine => drop(ui.label(RichText::new("The others go through it unharmed.").weak())),
                    Event::Vanishes | Event::StartsOver => drop(ui.label(RichText::new("When the first pod comes by, yours or another.").weak())),
                    _ => drop(ui.label(RichText::new("When you come by; the others don't set it off.").weak())),
                }
            });
        }
        if now_so != was {
            for &k in things {
                now.things[k].happens = now_so;
                // (It needs a movement to begin.)
                let mut has = |h: Happens, t: &Thing| t.motion.is_some() || h.what == Event::StartsOver && !t.still && self.shelf.prop(&self.game, &t.source, 0).is_ok_and(|p| p.moves());
                if now_so.is_some_and(|h| h.what.needs_one() && !has(h, &now.things[k])) {
                    now.things[k].motion = Some(Motion { goes: [0.0, 0.0, 100.0], ..STILL });
                }
            }
            *name = "what happens to it";
        }
    }

    /// Of the planet's own things only where they go can be said.
    fn own_native(&mut self, ui: &mut egui::Ui, things: &[usize], now: &mut Recipe, name: &mut &'static str) {
        let first = &now.things[things[0]];
        if !matches!(first.source, Source::Planet(n) if n.info().goes) {
            return;
        }
        let was = first.motion.clone().unwrap_or(STILL);
        let mut m = was.clone();
        goes_fields(ui, &mut m, "Goes there and back");
        if m != was {
            things.iter().for_each(|&k| now.things[k].motion = Some(m.clone()).filter(Motion::moves));
            *name = "movement";
        }
    }

    /// How the things move. What is changed is changed on all of them; shown is the first's.
    fn own_motion(&mut self, ui: &mut egui::Ui, things: &[usize], now: &mut Recipe, name: &mut &'static str) {
        const NAME: &str = "movement";
        let first = now.things[things[0]].clone();
        if self.shelf.prop(&self.game, &first.source, 0).is_ok_and(|p| p.moves()) {
            let mut on = !first.still;
            if ui.checkbox(&mut on, "Moves as it does there").on_hover_text("In the original it is from. Seen in the game; here it stands where it begins.").changed() {
                things.iter().for_each(|&k| now.things[k].still = !on);
                *name = NAME;
            }
        }
        let once = first.happens.is_some_and(|h| h.what.moves());
        let was = first.motion.unwrap_or(STILL);
        let mut m = was.clone();
        let mut on = m.turns != 0.0;
        if ui.checkbox(&mut on, "Turns").on_hover_text("On and on. Seen in the game; here it stands where it begins.").changed() {
            m.turns = if on { 45.0 } else { 0.0 };
        }
        if on && m.turns != 0.0 {
            ui.indent("turns", |ui| {
                ui.horizontal(|ui| {
                    let mut v = m.turns;
                    if ui.add(DragValue::new(&mut v).speed(1.0).max_decimals(0).range(-QUICKEST..=QUICKEST).suffix("° a second")).on_hover_text("Below 0: the other way").changed() {
                        // (0 would take this line away under the mouse.)
                        m.turns = if v.abs() < 1.0 { v.signum() } else { v };
                    }
                    const HOW: [(About, &str); 3] = [(About::Upright, "like a top"), (About::Across, "like a wheel"), (About::Ahead, "like a propeller")];
                    ComboBox::from_id_salt("about").selected_text(HOW.iter().find(|h| h.0 == m.about).unwrap().1).show_ui(ui, |ui| {
                        HOW.iter().for_each(|&(a, text)| drop(ui.selectable_value(&mut m.about, a, text)));
                    });
                });
            });
        }
        goes_fields(ui, &mut m, if once { "Goes there" } else { "Goes there and back" });
        if m != was {
            things.iter().for_each(|&k| now.things[k].motion = Some(m.clone()).filter(Motion::moves));
            *name = NAME;
        }
    }

    /// Copies of the scenery chosen, beside it as seen from here.
    pub(super) fn own_copy(&mut self) {
        let things = self.chosen_things();
        let [right, ..] = self.camera.axes();
        let Some(own) = &self.own else { return };
        let wide = own.baked.things.iter().filter(|t| things.contains(t.1)).filter_map(|t| own.baked.track.mesh(*t.0)).map(|m| (m.bounds[3] - m.bounds[0]).max(m.bounds[4] - m.bounds[1])).fold(20.0, f32::max);
        let new = self.own_step("copy", |r, _| {
            let first = r.things.len();
            for &k in &things {
                let mut t = r.things[k].clone();
                (0..2).for_each(|j| t.at[j] = (t.at[j] + right[j] * wide * 1.1).round());
                r.things.push(t);
            }
            Ok(first..r.things.len())
        });
        if let Some(new) = new {
            self.choose(new.map(What::Thing).collect());
        }
    }
}

const STILL: Motion = Motion { turns: 0.0, about: About::Upright, goes: [0.0; 3], seconds: 6.0 };

/// Where something goes, and how long that takes.
fn goes_fields(ui: &mut egui::Ui, m: &mut Motion, text: &str) {
    let mut on = m.goes != [0.0; 3];
    if ui.checkbox(&mut on, text).on_hover_text("Seen in the game; here it stands where it begins.").changed() {
        m.goes = if on { [0.0, 0.0, 60.0] } else { [0.0; 3] };
    }
    if on && m.goes != [0.0; 3] {
        ui.indent("goes", |ui| {
            ui.horizontal(|ui| {
                for (v, (text, hint)) in m.goes.iter_mut().zip([("right ", "So far to its right (as it is turned)"), ("ahead ", "So far ahead"), ("up ", "So far up")]) {
                    ui.add(DragValue::new(v).speed(1.0).max_decimals(0).range(-5000.0..=5000.0).prefix(text)).on_hover_text(hint);
                }
            });
            ui.add(DragValue::new(&mut m.seconds).speed(0.1).max_decimals(1).range(TAKES[0]..=TAKES[1]).prefix("there and back in ").suffix(" s"));
        });
    }
}
