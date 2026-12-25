//! The window's part for scenery.

use std::sync::Arc;
use std::time::{Duration, Instant};

use eframe::egui::{self, ComboBox, DragValue, RichText, Sense, Vec2};

use editor::bake;
use editor::maths::{add, times, V3};
use editor::recipe::{Recipe, Source, Thing};
use editor::scene::What;
use editor::model::METRE;
use editor::scenery::{self, Prop, LARGE};

use super::{App, WARN};

/// What there is to put beside the road: things of a track, or (None) models of one's own.
pub(super) struct Store {
    pub(super) track: Option<usize>,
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
        self.store = Some(Store { track: Some(own.doc.now.sky), large: false });
    }

    /// Everything there is, to click on.
    pub(super) fn own_store(&mut self, ctx: &egui::Context) {
        let Some(store) = &self.store else { return };
        if self.own.is_none() {
            self.store = None;
            return;
        }
        let (mut open, mut track, mut large, mut wanted) = (true, store.track, store.large, None);
        egui::Window::new("Put something beside the road").id("store".into()).open(&mut open).default_size([580.0, 520.0]).default_pos([260.0, 120.0]).show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.label("From");
                ComboBox::from_id_salt("store of").width(230.0).selected_text(track.map_or(MINE, |t| &self.game.places[t].first_name)).height(400.0).show_ui(ui, |ui| {
                    ui.selectable_value(&mut track, None, MINE);
                    for (k, p) in self.game.places.iter().enumerate() {
                        ui.selectable_value(&mut track, Some(k), &p.first_name);
                    }
                });
                if track.is_some() {
                    ui.checkbox(&mut large, "Parts of the landscape too").on_hover_text("Cliffs, hills, pieces of road: whatever is wider than a thing usually is.");
                } else if ui.button("Open the folder").on_hover_text("custom/scenery: put your .glb files there").clicked() {
                    self.open_folder();
                }
            });
            let Some(track) = track else {
                wanted = self.own_models(ui);
                return;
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
        self.store = open.then_some(Store { track, large });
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
        let thing = Thing { source: p.source.clone(), at: [at[0].round(), at[1].round()], up: p.up, turn: 0.0, size: 1.0, solid: p.solid(), bursts: false };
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
            });
        }
        self.place_fields(ui);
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
        let many = things.iter().filter(|&&k| now.things[k].solid).count();
        let mut on = many == things.len();
        let some = many != 0 && !on;
        if ui.add(egui::Checkbox::new(&mut on, "Pods run into it").indeterminate(some)).changed() {
            things.iter().for_each(|&k| now.things[k].solid = on);
            *name = "solid or not";
        }
        if bake::bursting(self.game.places[now.place].planet).is_some() {
            let many = things.iter().filter(|&&k| now.things[k].bursts).count();
            let mut on = many == things.len();
            let some = many != 0 && !on;
            if ui.add(egui::Checkbox::new(&mut on, "Bursts when a pod hits it").indeterminate(some)).on_hover_text("Once in a race, for pods that are fast enough. It slows them down. It has to stand on the road or at its edge.").changed() {
                things.iter().for_each(|&k| now.things[k].bursts = on);
                *name = "bursts or not";
            }
        }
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
