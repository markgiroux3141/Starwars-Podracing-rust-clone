//! The window.

use std::process::{Child, Command};
use std::time::Duration;

use assets::track::Track;
use assets::Spline;
use eframe::egui::{self, Color32, Key, PointerButton, RichText, Sense, TextureHandle, TextureOptions, Vec2};

use editor::describe;
use editor::draw::{self, Camera, Canvas, Layers};
use editor::game::{Game, PLANETS};
use editor::ground;
use editor::maths::{add, times};
use editor::scene::{Scene, What};

struct Open {
    place: usize,
    track: Track,
    spline: Spline,
    scene: Scene,
}

pub struct App {
    game: Game,
    open: Open,
    camera: Camera,
    layers: Layers,
    chosen: Option<What>,
    /// The view as it was drawn last, and what of.
    canvas: Option<(Canvas, Camera, Layers, Option<What>)>,
    shown: Option<TextureHandle>,
    race: Option<Child>,
    /// Said at the foot; whether it is bad news.
    note: (String, bool),
    /// Units a second.
    speed: f32,
}

pub fn run(game: Game, place: usize) -> Result<(), String> {
    let open = open(&game, place)?;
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
            let mut app = App {
                game,
                open,
                camera: Camera { place: [0.0; 3], turn: 0.0, tilt: 0.0, wide: 0.8 },
                layers: Layers::default(),
                chosen: None,
                canvas: None,
                shown: None,
                race: None,
                note: (HOW.into(), false),
                speed: 900.0,
            };
            app.to_start();
            Ok(Box::new(app))
        }),
    )
    .map_err(|e| format!("the window: {e}"))
}

const HOW: &str = "Hold the right mouse button to look around. W A S D fly, E and Q up and down, Shift faster. The wheel goes ahead and back. Click to choose.";

fn open(game: &Game, place: usize) -> Result<Open, String> {
    let (track, spline) = game.track(place)?;
    let scene = Scene::new(&track, &spline, game.places[place].course, game);
    Ok(Open { place, track, spline, scene })
}

impl App {
    fn to_start(&mut self) {
        let (from, at) = self.open.scene.start(&self.open.spline);
        self.camera = Camera::towards(from, at);
    }

    fn change_track(&mut self, place: usize) {
        match open(&self.game, place) {
            Ok(o) => {
                self.open = o;
                self.chosen = None;
                self.canvas = None;
                self.note = (HOW.into(), false);
                self.to_start();
            }
            Err(e) => self.note = (e, true),
        }
    }

    fn play(&mut self) {
        let started = std::env::current_exe().and_then(|me| {
            Command::new(me).arg("--assets").arg(&self.game.assets).arg("--custom").arg(&self.game.custom).arg("--race").arg(self.open.place.to_string()).spawn()
        });
        match started {
            Ok(c) => {
                self.race = Some(c);
                self.note = ("The race opens in a window of its own in a few seconds. Arrows steer, X goes, C brakes, Escape ends it.".into(), false);
            }
            Err(e) => self.note = (format!("The race didn't start: {e}"), true),
        }
    }

    fn bar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            let racing = self.race.is_some();
            if ui.add_enabled(!racing, egui::Button::new(RichText::new("▶ Play").strong()).fill(Color32::from_rgb(30, 110, 60))).on_hover_text("Race on this track").clicked() {
                self.play();
            }
            ui.separator();
            if ui.button("Go to the start").clicked() {
                self.to_start();
            }
            if ui.button("From above").clicked() {
                self.camera = Camera::above(self.open.scene.bounds);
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
            let mut planet = u8::MAX;
            for (k, p) in self.game.places.iter().enumerate() {
                if p.planet != planet {
                    planet = p.planet;
                    ui.add_space(6.0);
                    ui.label(RichText::new(PLANETS.get(planet as usize).copied().unwrap_or("?")).weak());
                }
                let name = if p.own { format!("{} (changed)", p.name) } else { p.name.clone() };
                if ui.selectable_label(k == self.open.place, name).clicked() && k != self.open.place {
                    wanted = Some(k);
                }
            }
        });
        if let Some(k) = wanted {
            self.change_track(k);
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
            ui.heading("Chosen");
            let Some(what) = self.chosen else {
                ui.label("Nothing. Click on something in the view.");
                return;
            };
            ui.label(RichText::new(describe::title(&self.open.track, what)).strong());
            egui::Grid::new("facts").num_columns(2).striped(true).show(ui, |ui| {
                for (name, value) in describe::facts(&self.open.track, &self.open.spline, &self.open.scene, what) {
                    ui.label(RichText::new(name).weak());
                    ui.add(egui::Label::new(value).wrap());
                    ui.end_row();
                }
            });
        });
    }

    fn view(&mut self, ui: &mut egui::Ui) {
        let room = ui.available_size();
        let (rect, r) = ui.allocate_exact_size(room, Sense::click_and_drag());
        self.fly(ui, &r);
        // (In dots of the screen, but no more than can be drawn in a moment.)
        let dots = ui.ctx().pixels_per_point();
        let less = (1600.0 / (room.x * dots)).min(1.0);
        let (w, h) = (((room.x * dots * less) as usize).max(16), ((room.y * dots * less) as usize).max(16));
        let same = self.canvas.as_ref().is_some_and(|(c, camera, layers, chosen)| (c.width, c.height, *camera, *layers, *chosen) == (w, h, self.camera, self.layers, self.chosen));
        if !same {
            let canvas = draw::scene(&self.open.scene, &self.camera, &self.layers, self.chosen, w, h);
            let image = egui::ColorImage::from_rgb([w, h], canvas.rgb.as_flattened());
            match &mut self.shown {
                Some(t) => t.set(image, TextureOptions::LINEAR),
                None => self.shown = Some(ui.ctx().load_texture("view", image, TextureOptions::LINEAR)),
            }
            self.canvas = Some((canvas, self.camera, self.layers, self.chosen));
        }
        if let Some(t) = &self.shown {
            ui.painter().image(t.id(), rect, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), Color32::WHITE);
        }
        if r.clicked() {
            if let (Some(p), Some((c, ..))) = (r.interact_pointer_pos(), &self.canvas) {
                let at = (p - rect.min) / rect.size();
                self.chosen = c.at(&self.open.scene, (at.x * w as f32) as usize, (at.y * h as f32) as usize);
            }
        }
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
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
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
        egui::Panel::top("bar").show_inside(ui, |ui| {
            ui.add_space(4.0);
            self.bar(ui);
            ui.add_space(4.0);
        });
        egui::Panel::bottom("note").show_inside(ui, |ui| {
            let (text, bad) = &self.note;
            ui.label(RichText::new(text).color(if *bad { Color32::from_rgb(255, 120, 100) } else { ui.visuals().text_color() }));
        });
        egui::Panel::left("tracks").default_size(230.0).show_inside(ui, |ui| self.tracks(ui));
        egui::Panel::right("side").default_size(300.0).show_inside(ui, |ui| self.side(ui));
        egui::CentralPanel::default().frame(egui::Frame::NONE).show_inside(ui, |ui| self.view(ui));
    }
}
