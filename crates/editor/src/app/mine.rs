//! The window's part for tracks of one's own.

use eframe::egui::{self, Color32, ComboBox, DragValue, RichText, Sense, Slider, TextEdit, Vec2};

use editor::bake::{Choice, Gauge};
use editor::change::{Look, State};
use editor::coats::{see_through, ROLES};
use editor::document::Document;
use editor::draw::Camera;
use editor::maths::{add, bounds, V3};
use editor::own::{self, Own, Saved};
use editor::recipe::{Knot, Named, Outcome, Recipe, MOST_LEAN};
use editor::scene::What;

use super::beds::{Dress, Of};
use super::{App, WARN};

pub(super) const BAD: Color32 = Color32::from_rgb(255, 120, 100);

pub(super) const HOW: &str = "Click on a white point or on the road, then drag it. Shift+drag: up and down. On the right: width, walls and ground from there on. Right mouse button: look around; W A S D: fly.";

impl App {
    /// The numbers of the points chosen.
    fn points(&self) -> Vec<usize> {
        self.chosen.iter().filter_map(|w| if let What::Point(k) = *w { Some(k) } else { None }).collect()
    }

    /// Of a track of one's own the road stands for its points, and the land for nothing.
    pub(super) fn meant(&self, w: What) -> Option<What> {
        match (&self.own, w) {
            (Some(own), What::Piece(id)) => own.baked.stretch.get(&id).map(|&k| What::Point(k)).or(own.baked.things.get(&id).map(|&k| What::Thing(k))),
            _ => Some(w),
        }
    }

    /// What is shown as chosen: with a point the stretch that begins there.
    pub(super) fn marked(&self) -> Vec<What> {
        let mut all = self.chosen.clone();
        if let Some(own) = &self.own {
            all.extend(own.baked.stretch.iter().filter(|s| self.chosen.contains(&What::Point(*s.1))).map(|s| What::Piece(*s.0)));
            all.extend(own.baked.things.iter().filter(|s| self.chosen.contains(&What::Thing(*s.1))).map(|s| What::Piece(*s.0)));
        }
        all
    }

    pub(super) fn new_track(&mut self, like: Option<usize>) {
        // (The place it takes, and a simple one's look: those of the training course, which every player has.)
        let made = match like {
            Some(k) => Own::along(&self.game, &mut self.shelf, 0, k, !self.bare),
            None => Own::new(&self.game, &mut self.shelf, 0, 0),
        };
        match made {
            Ok(o) => {
                self.put_up(o);
                match like {
                    Some(k) => self.say(format!("A new track that goes where {} goes. Drag its points, or press Play at once.", self.game.places[k].first_name)),
                    None => self.say("A new track. Drag its points, or press Play at once."),
                }
            }
            Err(e) => self.note = (e, true),
        }
    }

    pub(super) fn open_own(&mut self, folder: &str) {
        match Own::open(&self.game, &mut self.shelf, folder) {
            Ok(o) => {
                self.put_up(o);
                self.say("");
            }
            Err(e) => self.note = (e, true),
        }
    }

    fn put_up(&mut self, o: Own) {
        self.own = Some(o);
        self.gallery = None;
        self.store = None;
        self.chosen.clear();
        self.show_own();
        self.from_above();
    }

    /// The view gets what was made last.
    pub(super) fn show_own(&mut self) {
        if let Some(o) = &self.own {
            self.doc = Document::new(o.doc.place, State::made(o.baked.to_look_at().clone(), o.baked.path.clone()));
            self.changed();
        }
    }

    /// All of the track from high above, a little aslant.
    pub(super) fn from_above(&mut self) {
        let around = match &self.own {
            Some(o) => bounds(o.doc.now.all().map(|p| p.at)).map(|(low, high)| (add(low, [-500.0; 3]), add(high, [500.0; 3]))),
            None => None,
        };
        self.camera = Camera::above(around.unwrap_or(self.scene.bounds));
    }

    /// One step; what went wrong is said at the foot.
    pub(super) fn own_step<T>(&mut self, name: &str, f: impl FnOnce(&mut Recipe, &[usize]) -> Outcome<T>) -> Option<T> {
        let points = self.points();
        let own = self.own.as_mut()?;
        let done = own.doc.change(name, |r| f(r, &points));
        let made = done.and_then(|t| own.again(&self.game, &mut self.shelf).map(|()| t));
        self.after(made)
    }

    /// Part of a step that goes on: a number being dragged.
    pub(super) fn own_goes_on(&mut self, name: &str, r: Recipe) {
        let Some(own) = self.own.as_mut() else { return };
        own.doc.go_on(name, r);
        let made = own.again(&self.game, &mut self.shelf);
        self.after(made);
    }

    fn after<T>(&mut self, made: Outcome<T>) -> Option<T> {
        match made {
            Ok(t) => {
                self.show_own();
                self.say("");
                Some(t)
            }
            Err(e) => {
                self.note = (e, true);
                None
            }
        }
    }

    pub(super) fn own_undo(&mut self, back: bool) {
        let Some(own) = self.own.as_mut() else { return };
        if if back { own.doc.undo() } else { own.doc.redo() } {
            let made = own.again(&self.game, &mut self.shelf);
            self.after(made);
        }
    }

    /// Somebody's changes to the original lie where this track wants to go.
    fn in_the_way(&self) -> bool {
        self.own.as_ref().is_some_and(|o| o.in_game != Some(o.doc.now.place) && self.game.places[o.doc.now.place].own && own::who_has(&self.game, o.doc.now.place).is_none())
    }

    /// Whether the track is in the game now. (If something is to be asked first, it isn't: the answer goes on with it.)
    pub(super) fn own_save(&mut self, then_play: bool) -> bool {
        if self.in_the_way() && !self.sure {
            self.asked = Some(then_play);
            return false;
        }
        self.sure = false;
        let Some(own) = self.own.as_mut() else { return false };
        let place = own.doc.now.place;
        let saved = own.save(&mut self.game, &mut self.shelf);
        self.mine = own::list(&self.game);
        match saved {
            Ok(Saved::InGame) => {
                self.say(format!("Saved. In the game it is where {} was.", self.game.places[place].first_name));
                true
            }
            Ok(Saved::Kept(why)) => {
                self.note = (format!("It is kept, but it can't be raced yet. {why}"), true);
                false
            }
            Err(e) => {
                self.note = (e, true);
                false
            }
        }
    }

    pub(super) fn own_ask(&mut self, ctx: &egui::Context) {
        let Some(play) = self.asked else { return };
        let Some(place) = self.own.as_ref().map(|o| o.doc.now.place) else { return };
        let mut answer = None;
        egui::Modal::new("in the way".into()).show(ctx, |ui| {
            ui.set_width(420.0);
            ui.heading(&self.game.places[place].first_name);
            ui.label("You have changed that original yourself. Your own track would take its place; the changes would be put away in the folder custom/before.");
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui.button("Put my track there").clicked() {
                    answer = Some(true);
                }
                if ui.button("Leave it").on_hover_text("You can choose another place on the right, under \"Takes the place of\".").clicked() {
                    answer = Some(false);
                }
            });
        });
        if let Some(yes) = answer {
            self.asked = None;
            self.sure = yes;
            if yes && play {
                self.play();
            } else if yes {
                self.save();
            }
        }
    }

    pub(super) fn own_take_out(&mut self) {
        let Some(own) = self.own.as_mut() else { return };
        match own.take_out(&mut self.game) {
            Ok(()) => self.say("The original has its place in the game again. Your track is kept: Save or Play puts it back."),
            Err(e) => self.note = (e, true),
        }
        self.mine = own::list(&self.game);
    }

    /// Tracks of one's own, in the list on the left; the one clicked on.
    pub(super) fn own_list(&mut self, ui: &mut egui::Ui) -> Option<super::Leaving> {
        let mut wanted = None;
        ui.label(RichText::new("My tracks").weak());
        for e in &self.mine {
            let open = self.own.as_ref().is_some_and(|o| o.folder.as_ref() == Some(&e.folder));
            let mark = if open && self.unsaved() { " *" } else { "" };
            let label = ui.selectable_label(open, format!("{}{mark}", e.name));
            let label = match (&e.fault, e.in_game) {
                (Some(f), _) => label.on_hover_text(format!("It can't be read. {f}")),
                (None, Some(p)) => label.on_hover_text(format!("In the game, where {} was", self.game.places[p].first_name)),
                (None, None) => label.on_hover_text("Not in the game now"),
            };
            if label.clicked() && !open {
                wanted = Some(super::Leaving::Own(e.folder.clone()));
            }
        }
        if let Some(o) = self.own.as_ref().filter(|o| o.folder.is_none()) {
            let _ = ui.selectable_label(true, format!("{} *", o.doc.now.name));
        }
        if ui.button("+ New track").clicked() {
            wanted = Some(super::Leaving::New);
        }
        let mut scenery = !self.bare;
        // (It stays open when the box is ticked.)
        let stays = egui::containers::menu::MenuConfig::new().close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
        let along = egui::containers::menu::MenuButton::new("+ New track along ...").config(stays).ui(ui, |ui| {
            ui.checkbox(&mut scenery, "with its scenery").on_hover_text("Buildings, rocks and so on that stand on their own beside the road there, as many as there is room for");
            ui.separator();
            egui::ScrollArea::vertical().max_height(480.0).show(ui, |ui| {
                for (k, p) in self.game.places.iter().enumerate() {
                    if ui.button(&p.first_name).clicked() {
                        wanted = Some(super::Leaving::Along(k));
                        ui.close();
                    }
                }
            });
        });
        along.0.on_hover_text("One that goes where an original goes, with its turns, hills, tunnels and side roads, to change as you like");
        self.bare = !scenery;
        wanted
    }

    pub(super) fn own_side(&mut self, ui: &mut egui::Ui) {
        let Some(own) = &self.own else { return };
        let was = own.doc.now.clone();
        let mut now = was.clone();
        let mut name = "track";
        self.own_problems(ui);
        let (points, things) = (self.points(), self.chosen_things());
        if !things.is_empty() {
            self.own_things(ui, &things, &mut now, &mut name);
        } else if !points.is_empty() {
            self.own_points(ui, &points, &mut now, &mut name);
        } else {
            ui.label("Click on a point, on the road or on scenery to change it.");
        }
        ui.separator();
        if ui.button("+ Scenery ...").on_hover_text("Rocks, buildings, signs and more from the 25 original tracks").clicked() {
            self.open_store();
        }
        ui.separator();
        ui.heading("The whole track");
        self.own_whole(ui, &mut now, &mut name);
        // (A button may have made a step of its own already.)
        if now != was && self.own.as_ref().is_some_and(|o| o.doc.now != now) {
            self.own_goes_on(name, now);
        }
        ui.separator();
        self.own_tools(ui);
        ui.separator();
        self.own_gauges(ui);
    }

    fn own_problems(&mut self, ui: &mut egui::Ui) {
        let Some(own) = &self.own else { return };
        let mut wanted = None;
        for p in own.baked.problems.iter().take(8) {
            let what = p.at.map(What::Point).or(p.thing.map(What::Thing));
            let from = match what {
                Some(What::Point(k)) => format!("Point {k}: "),
                Some(_) => "Scenery: ".into(),
                None => String::new(),
            };
            let text = RichText::new(format!("{from}{}", p.text)).color(if p.stops { BAD } else { WARN });
            if ui.add(egui::Label::new(text).wrap().sense(Sense::click())).on_hover_text(if what.is_some() { "Click to choose it" } else { "" }).clicked() {
                wanted = what;
            }
        }
        let more = own.baked.problems.len().saturating_sub(8);
        if more > 0 {
            ui.label(RichText::new(format!("and {more} more")).weak());
        }
        if !own.baked.problems.is_empty() {
            ui.separator();
        }
        if let Some(w) = wanted {
            self.choose(vec![w]);
        }
    }

    fn own_points(&mut self, ui: &mut egui::Ui, points: &[usize], now: &mut Recipe, name: &mut &'static str) {
        let n = now.count();
        ui.heading(match points {
            [0] => "Point 0: the start".into(),
            [k] if *k >= now.points.len() => format!("Point {k}, on a side road"),
            [k] => format!("Point {k}, and the road to the next"),
            all => format!("{} points", all.len()),
        });
        self.place_fields(ui);
        let first = now.point(points[0]).unwrap().clone();
        let mut set = |f: &dyn Fn(&mut Knot)| points.iter().filter_map(|&k| now.point_mut(k).map(&f)).for_each(drop);
        egui::Grid::new("point").num_columns(2).show(ui, |ui| {
            let mut v = first.width;
            ui.label("Width").on_hover_text("A pod is about 40 wide; most of the original roads are 120 to 250.");
            if ui.add(DragValue::new(&mut v).speed(1.0).max_decimals(0).range(40.0..=3000.0)).changed() {
                set(&|p| p.width = v);
                *name = "width";
            }
            ui.end_row();
            let mut v = first.lean;
            ui.label("Leans to the right").on_hover_text("Below 0: to the left. In a bend the road should lean inwards.");
            if ui.add(DragValue::new(&mut v).speed(0.2).max_decimals(0).suffix("°").range(-MOST_LEAN..=MOST_LEAN)).changed() {
                set(&|p| p.lean = v);
                *name = "lean";
            }
            ui.end_row();
            for (s, text) in ["Wall on the left", "Wall on the right"].into_iter().enumerate() {
                let mut v = first.walls[s];
                ui.label(text).on_hover_text("How high. 0: none, and pods can leave the road there.");
                if ui.add(DragValue::new(&mut v).speed(0.5).max_decimals(0).range(0.0..=600.0)).changed() {
                    set(&|p| p.walls[s] = v);
                    *name = "wall";
                }
                ui.end_row();
            }
        });
        self.own_beds(ui, &points.iter().map(|&k| Of::Point(k)).collect::<Vec<_>>(), now, name);
        let mut wanted = None;
        ui.horizontal_wrapped(|ui| {
            if points.len() == 1 {
                if ui.button("+ Point after it").on_hover_text("In the middle of the way to the next (Ctrl+D)").clicked() {
                    wanted = Some(0);
                }
                if points[0] != 0 && points[0] < now.points.len() {
                    if ui.button("+ Side road from here").on_hover_text("The way parts here, and the two come together again some points later. Drag its points where you want them.").clicked() {
                        wanted = Some(3);
                    }
                    if ui.button("Start here").on_hover_text("The race starts at this point").clicked() {
                        wanted = Some(2);
                    }
                }
            }
            if ui.add_enabled(n > points.len(), egui::Button::new("Delete")).on_hover_text("Delete").clicked() {
                wanted = Some(1);
            }
        });
        match wanted {
            Some(0) => self.own_insert(),
            Some(1) => self.own_delete(),
            Some(3) => self.own_branch(points[0]),
            Some(_) => {
                let k = points[0];
                if self.own_step("start here", |r, _| r.start_at(k)).is_some() {
                    self.choose(vec![What::Point(0)]);
                }
            }
            None => return self.own_side_road(ui, points, now, name),
        }
        // (The points are others now; nothing else can have been changed in the same picture.)
        if let Some(own) = &self.own {
            *now = own.doc.now.clone();
        }
    }

    /// For points that are all on one side road: what is said of that.
    fn own_side_road(&mut self, ui: &mut egui::Ui, points: &[usize], now: &mut Recipe, name: &mut &'static str) {
        let Some((s, _)) = now.beside(points[0]) else { return };
        if points.iter().any(|&k| now.beside(k).is_none_or(|b| b.0 != s)) {
            return;
        }
        ui.separator();
        ui.heading("This side road");
        egui::Grid::new("side road").num_columns(2).show(ui, |ui| {
            for (text, leaves) in [("Leaves at", true), ("Comes back at", false)] {
                ui.label(text).on_hover_text("A point of the round. Never the start: a side road can't go past the finish line.");
                let at = |r: &Recipe| if leaves { r.sides[s].from } else { r.sides[s].to };
                let mut to = None;
                ComboBox::from_id_salt(text).selected_text(format!("Point {}", at(now))).show_ui(ui, |ui| {
                    for k in 1..now.points.len() {
                        let mut r = now.clone();
                        *(if leaves { &mut r.sides[s].from } else { &mut r.sides[s].to }) = k;
                        if r.check().is_ok() && ui.selectable_label(k == at(now), format!("Point {k}")).clicked() {
                            to = Some(r);
                        }
                    }
                });
                if let Some(r) = to {
                    *now = r;
                    *name = "where the side road goes";
                }
                ui.end_row();
            }
        });
        egui::CollapsingHeader::new("From the round to its first point").show(ui, |ui| self.own_beds(ui, &[Of::Side(s)], now, name));
        let all: Vec<usize> = (now.first(s)..).take(now.sides[s].points.len()).collect();
        ui.horizontal_wrapped(|ui| {
            if ui.button("Choose all its points").clicked() {
                self.choose(all.iter().map(|&k| What::Point(k)).collect());
            }
            if ui.button("Delete the side road").clicked() && self.own_step("delete the side road", |r, _| r.remove(&all)).is_some() {
                self.choose(vec![]);
                *now = self.own.as_ref().unwrap().doc.now.clone();
            }
        });
    }

    pub(super) fn own_branch(&mut self, k: usize) {
        if let Some(new) = self.own_step("side road", |r, _| r.branch(k)) {
            self.choose(vec![What::Point(new)]);
            self.say("The side road is there. Drag its points; on the right you can say where it leaves and where it comes back.");
        }
    }

    pub(super) fn own_insert(&mut self) {
        let [k] = self.points()[..] else { return };
        if let Some(new) = self.own_step("new point", |r, _| r.insert(k)) {
            self.choose(vec![What::Point(new)]);
        }
    }

    pub(super) fn own_delete(&mut self) {
        let things = self.chosen_things();
        let delete = |r: &mut Recipe, points: &[usize]| {
            let mut k = 0;
            r.things.retain(|_| {
                k += 1;
                !things.contains(&(k - 1))
            });
            if points.is_empty() { Ok(()) } else { r.remove(points) }
        };
        if !self.chosen.is_empty() && self.own_step("delete", delete).is_some() {
            self.choose(vec![]);
        }
    }

    fn own_whole(&mut self, ui: &mut egui::Ui, now: &mut Recipe, name: &mut &'static str) {
        egui::Grid::new("whole").num_columns(2).show(ui, |ui| {
            ui.label("Name");
            if ui.add(TextEdit::singleline(&mut now.name).char_limit(40).desired_width(170.0)).changed() {
                *name = "name";
            }
            ui.end_row();
            ui.label("In the game as");
            ui.label(own::game_name(&now.name, &format!("~~{}", self.game.places[now.place].first_name)).trim_start_matches('~')).on_hover_text("The game has only as much room for the name as the original's took.");
            ui.end_row();
            let tracks = |ui: &mut egui::Ui, id: &str, at: &mut usize| {
                let was = *at;
                ComboBox::from_id_salt(id).width(170.0).selected_text(&self.game.places[*at].first_name).height(400.0).show_ui(ui, |ui| {
                    for (k, p) in self.game.places.iter().enumerate() {
                        ui.selectable_value(at, k, &p.first_name);
                    }
                });
                was != *at
            };
            ui.label("Takes the place of").on_hover_text("In the game's menu it stands where this track was. Its music, weather and other racers are that track's.");
            if tracks(ui, "place", &mut now.place) {
                *name = "place in the game";
            }
            ui.end_row();
            ui.label("Sky of");
            if tracks(ui, "sky", &mut now.sky) {
                *name = "sky";
            }
            ui.end_row();
            ui.label("Dressed like").on_hover_text("Takes the textures and the sky of an original track.");
            let mut like = now.coats[0].track;
            if tracks(ui, "like", &mut like) {
                if let Ok(c) = self.shelf.coats(&self.game, like) {
                    now.coats = c.usual().map(|texture| Named::new(like, texture));
                    now.sky = like;
                    *name = "dress";
                }
            }
            ui.end_row();
            ui.label("Hills").on_hover_text("How high the land goes up away from the road");
            if ui.add(Slider::new(&mut now.hills, 0.0..=1200.0).max_decimals(0)).changed() {
                *name = "hills";
            }
            ui.end_row();
        });
        if let Ok(w) = self.shelf.weather(&self.game, now.sky) {
            super::beds::air(ui, "Light and fog of its own", "Else they are as at the start of the track whose sky it has.", &mut now.air, &w.air, name);
        }
        if let Some(who) = own::who_has(&self.game, now.place).filter(|w| self.own.as_ref().is_some_and(|o| o.folder.as_ref() != Some(&w.folder))) {
            ui.label(RichText::new(format!("{} has this place now; it would go out of the game (but is kept).", who.name)).weak());
        }
        for role in ROLES {
            let c = &mut now.coats[role as usize];
            ui.horizontal(|ui| {
                let look = self.shelf.coats(&self.game, c.track).ok().and_then(|all| all.get(c.texture).map(|c| c.look.clone()));
                if let Some(look) = look {
                    if self.picture(ui, &look, 40.0).on_hover_text("Click to choose another").clicked() {
                        self.role = Some(Dress::Whole(role));
                        self.gallery = None;
                    }
                }
                ui.vertical(|ui| {
                    ui.label(["Road", "Walls", "Banks", "Land"][role as usize]);
                    super::beds::laid(ui, c, name);
                });
            });
        }
    }

    fn own_tools(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            if ui.button("Lean into the bends").on_hover_text("Every point leans as its bend wants it").clicked() {
                self.own_step("lean into the bends", |r, _| Ok(r.lean_into_bends()));
            }
            if ui.button("The other way round").on_hover_text("The same track, driven in the other direction").clicked() {
                self.own_step("the other way round", |r, _| Ok(r.turn_round()));
                self.choose(vec![]);
            }
            if ui.button("Choose all points").clicked() {
                let n = self.own.as_ref().map_or(0, |o| o.doc.now.count());
                self.choose((0..n).map(What::Point).collect());
            }
        });
    }

    fn own_gauges(&self, ui: &mut egui::Ui) {
        let Some(own) = &self.own else { return };
        ui.heading("What the game has room for");
        ui.label(format!("One lap is {:.0} long: about {:.0} seconds.", own.baked.lap, own.baked.lap / 400.0)).on_hover_text("The shortest original lap is 12200 long, the longest 93300.");
        for Gauge { name, used, room, what } in &own.baked.gauges {
            let part = used / room;
            let colour = if part > 1.0 { BAD } else if part > 0.8 { WARN } else { Color32::from_rgb(60, 130, 90) };
            ui.add(egui::ProgressBar::new(part.min(1.0)).fill(colour).text(format!("{name}: {used:.0} of {room:.0}"))).on_hover_text(*what);
        }
    }

    /// Textures for a part of the track.
    pub(super) fn own_gallery(&mut self, ctx: &egui::Context) {
        let Some(role) = self.role.clone() else { return };
        let Some(own) = &self.own else { return };
        let Some(now) = role.of(&own.doc.now) else { return self.role = None };
        let track = now.track;
        let (mut open, mut wanted, mut all) = (true, None, self.all_coats);
        let title = format!("Texture for {}", role.name());
        egui::Window::new(title).id("coats".into()).open(&mut open).default_size([560.0, 480.0]).default_pos([260.0, 120.0]).show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.selectable_value(&mut all, false, format!("Of {}", self.game.places[track].first_name));
                ui.selectable_value(&mut all, true, "Of all tracks");
            });
            let coats: Vec<Choice> = if all { self.shelf.all(&self.game) } else { self.shelf.of(&self.game, track) };
            egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                let mut row = |ui: &mut egui::Ui, clear: bool| {
                    ui.horizontal_wrapped(|ui| {
                        for (track, look) in coats.iter().filter(|c| see_through(&c.1) == clear) {
                            let t = &look.texture;
                            if self.picture(ui, look, 72.0).on_hover_text(format!("number {}, {} by {}", t.index, t.width, t.height)).clicked() {
                                wanted = Some(Named { runs: now.runs, ..Named::new(*track, t.index) });
                            }
                        }
                    });
                };
                row(ui, false);
                // (The whole road would be an abyss.)
                if matches!(role, Dress::Strip(..)) && coats.iter().any(|c| see_through(&c.1)) {
                    ui.separator();
                    ui.label("To be seen through: water, ice, grates");
                    row(ui, true);
                }
            });
        });
        self.all_coats = all;
        if let Some(c) = wanted {
            self.own_step("texture", |r, _| Ok(role.put(r, c)));
        }
        if !open {
            self.role = None;
        }
    }

    /// A small picture of a texture.
    pub(super) fn picture(&mut self, ui: &mut egui::Ui, look: &Look, wide: f32) -> egui::Response {
        let t = &look.texture;
        let (rect, r) = ui.allocate_exact_size(Vec2::splat(wide), Sense::click());
        if !ui.is_rect_visible(rect) {
            return r;
        }
        let key = (t.index, t.format, t.width, t.height);
        if !self.small.contains_key(&key) {
            let Some(i) = self.game.picture_of(look) else { return r };
            let image = egui::ColorImage::from_rgba_unmultiplied([i.width, i.height], &i.rgba);
            self.small.insert(key, ui.ctx().load_texture("small", image, egui::TextureOptions::LINEAR));
        }
        ui.painter().image(self.small[&key].id(), rect, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), Color32::WHITE);
        if r.hovered() {
            ui.painter().rect_stroke(rect, 2.0, egui::Stroke::new(2.0, WARN), egui::StrokeKind::Inside);
        }
        r
    }

    /// The places of points as the recipe has them.
    pub(super) fn own_place(&self, k: usize) -> Option<V3> {
        Some(self.own.as_ref()?.doc.now.point(k)?.at)
    }
}
