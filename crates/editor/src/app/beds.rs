//! The window's part for what holds on a stretch of one's own track: kinds of ground, strips and patches, tunnels, light and fog.

use eframe::egui::{self, DragValue};

use editor::coats::{see_through, Role};
use editor::ground;
use editor::recipe::{Air, Bed, Named, Recipe, Strip, FAR, FASTEST, GROUNDS, ROOF, TINT};

use super::App;

/// Whose stretch it is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Of {
    /// From this point to the next.
    Point(usize),
    /// From the round to a side road's first point.
    Side(usize),
}

impl Of {
    fn bed(self, r: &Recipe) -> Option<&Bed> {
        match self {
            Of::Point(k) => r.point(k).map(|p| &p.bed),
            Of::Side(s) => r.sides.get(s).map(|s| &s.bed),
        }
    }

    fn bed_mut(self, r: &mut Recipe) -> Option<&mut Bed> {
        match self {
            Of::Point(k) => r.point_mut(k).map(|p| &mut p.bed),
            Of::Side(s) => r.sides.get_mut(s).map(|s| &mut s.bed),
        }
    }
}

/// What a texture is being chosen for.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Dress {
    Whole(Role),
    /// This part of all of these.
    Stretch(Vec<Of>, Role),
    /// A strip of all of these.
    Strip(Vec<Of>, usize),
}

impl Dress {
    pub(super) fn name(&self) -> String {
        match self {
            Dress::Whole(role) => format!("the {}", role.name()),
            Dress::Stretch(_, role) => format!("the {} here", role.name()),
            Dress::Strip(..) => "the strip".into(),
        }
    }

    /// What it has now; None if it isn't there any more. (What looks like the track or the road: theirs.)
    pub(super) fn of(&self, r: &Recipe) -> Option<Named> {
        match self {
            Dress::Whole(role) => Some(r.coats[*role as usize]),
            Dress::Stretch(of, role) => of.iter().find_map(|of| of.bed(r)).map(|b| b.coats[*role as usize].unwrap_or(r.coats[*role as usize])),
            Dress::Strip(of, s) => of.iter().find_map(|of| of.bed(r)?.strips.get(*s)).map(|s| s.coat.unwrap_or(r.coats[Role::Road as usize])),
        }
    }

    pub(super) fn put(&self, r: &mut Recipe, c: Named) {
        match self {
            Dress::Whole(role) => r.coats[*role as usize] = c,
            Dress::Stretch(of, role) => {
                for of in of {
                    if let Some(b) = of.bed_mut(r) {
                        b.coats[*role as usize] = Some(c);
                    }
                }
            }
            Dress::Strip(of, s) => {
                for of in of {
                    if let Some(strip) = of.bed_mut(r).and_then(|b| b.strips.get_mut(*s)) {
                        strip.coat = Some(c);
                    }
                }
            }
        }
    }
}

fn percent(v: &mut f32) -> DragValue<'_> {
    DragValue::new(v).speed(0.5).max_decimals(0).suffix(" %")
}

/// How a texture lies there: how large, which way, and how it runs.
pub(super) fn laid(ui: &mut egui::Ui, c: &mut Named, name: &mut &'static str) {
    ui.horizontal(|ui| {
        let mut size = c.size * 100.0;
        if ui.add(percent(&mut size).range(10.0..=1000.0).prefix("size ")).on_hover_text("As many times as large as in the original").changed() {
            c.size = size / 100.0;
            *name = "texture's size";
        }
        if ui.button(format!("turned {}°", 90 * u32::from(c.turns))).on_hover_text("Click to turn the picture by a quarter: rails across the road go along it then").clicked() {
            c.turns = (c.turns + 1) % 4;
            *name = "turn a texture";
        }
    });
    ui.horizontal(|ui| {
        for (v, (text, hint)) in c.runs.iter_mut().zip([("ahead ", "It runs along the road, like a river: so many pictures a second. Below 0: towards the pods."), ("right ", "It runs across the road: so many pictures a second. Below 0: to the left.")].into_iter().rev()) {
            if ui.add(DragValue::new(v).speed(0.02).max_decimals(2).range(-FASTEST..=FASTEST).prefix(format!("runs {text}"))).on_hover_text(hint).changed() {
                // (So slow that it stands still for minutes: it stands still.)
                *v = if v.abs() < 0.02 { 0.0 } else { *v };
                *name = "running texture";
            }
        }
    });
}

/// The light on the road and all beside it: its colour and how bright it is.
fn lit(ui: &mut egui::Ui, tint: &mut Option<[f32; 3]>) {
    ui.horizontal(|ui| {
        let mut own = tint.is_some();
        if ui.checkbox(&mut own, "Light on it").on_hover_text("On the road, its walls and banks from here to the next point: like the glow of a lamp, or dark as in a cave. It goes over into the next stretch's. (Pods have theirs under \"Light and fog\".)").changed() {
            *tint = own.then_some([1.0; 3]);
        }
        let Some(t) = tint else { return };
        let bright = t.iter().copied().fold(TINT[0], f32::max);
        let mut colour = t.map(|c| (c / bright * 255.0).round() as u8);
        let mut much = bright * 100.0;
        let changed = ui.color_edit_button_srgb(&mut colour).changed() | ui.add(percent(&mut much).range(100.0 * TINT[0]..=100.0 * TINT[1])).on_hover_text("How bright").changed();
        if changed {
            // (Of black nothing would be left to make brighter.)
            let most = f32::from(colour.into_iter().max().unwrap().max(1));
            *t = colour.map(|c| f32::from(c.max(1)) / most * much / 100.0);
        }
    });
}

/// Light and fog, if there are any of its own; `else_`: what holds without.
pub(super) fn air(ui: &mut egui::Ui, title: &str, hint: &str, a: &mut Option<Air>, else_: &Air, name: &mut &'static str) {
    const NAME: &str = "light and fog";
    let mut own = a.is_some();
    if ui.checkbox(&mut own, title).on_hover_text(hint).changed() {
        *a = own.then(|| else_.clone());
        *name = NAME;
    }
    let Some(a) = a else { return };
    ui.indent(title, |ui| {
        let was = a.clone();
        ui.horizontal(|ui| {
            let mut fog = a.fog.is_some();
            ui.checkbox(&mut fog, "Fog").on_hover_text("Things far away take this colour. It looks best when it is the sky's at the horizon.");
            a.fog = fog.then(|| a.fog.unwrap_or(else_.fog.unwrap_or([200; 3])));
            if let Some(c) = &mut a.fog {
                ui.color_edit_button_srgb(c);
            }
        });
        ui.horizontal(|ui| {
            ui.label("One sees as far as").on_hover_text("Nothing is drawn beyond. The originals: 1000 in a tunnel, 2000 to 5000 outside. Less is less work for the game.");
            ui.add(DragValue::new(&mut a.far).speed(10.0).max_decimals(0).range(FAR[0]..=FAR[1]));
        });
        ui.horizontal(|ui| {
            ui.label("Light").on_hover_text("On the pods, from one side (the track itself has its light in its colours)");
            ui.color_edit_button_srgb(&mut a.light);
            ui.label("Shade").on_hover_text("On the pods, from everywhere");
            ui.color_edit_button_srgb(&mut a.shade);
        });
        ui.checkbox(&mut a.echo, "Echo");
        if *a != was {
            *name = NAME;
        }
    });
}

/// Light and fog for a tunnel, made of those outside: darker, and one sees less far.
fn tunnel(outside: &Air) -> Air {
    let less = |c: [u8; 3], k: f32| c.map(|c| (f32::from(c) * k) as u8);
    Air { fog: outside.fog.map(|c| less(c, 0.35)), far: outside.far.min(2000.0), light: less(outside.light, 0.4), shade: less(outside.shade, 0.8), echo: true }
}

/// The kinds of a piece of ground in words.
fn said(ground: u32) -> String {
    match &ground::names(ground)[..] {
        [] => "ordinary".into(),
        all => all.iter().map(|k| k.what).collect::<Vec<_>>().join("; "),
    }
}

fn kinds(ui: &mut egui::Ui, all: &mut [&mut u32]) -> bool {
    let mut changed = false;
    for bit in GROUNDS {
        let kind = ground::KINDS.iter().find(|k| k.bit == bit).unwrap();
        let many = all.iter().filter(|g| (***g) >> bit & 1 != 0).count();
        let mut on = many == all.len();
        let some = many != 0 && !on;
        if ui.add(egui::Checkbox::new(&mut on, kind.what).indeterminate(some)).changed() {
            all.iter_mut().for_each(|g| **g = **g & !(1 << bit) | u32::from(on) << bit);
            changed = true;
        }
    }
    changed
}

impl App {
    /// What holds on these stretches. What is changed is changed on all of them; shown is the first's.
    pub(super) fn own_beds(&mut self, ui: &mut egui::Ui, of: &[Of], now: &mut Recipe, name: &mut &'static str) {
        let Some(first) = of.first().and_then(|o| o.bed(now)).cloned() else { return };
        egui::CollapsingHeader::new(format!("Ground up to the next point: {}", said(first.ground))).id_salt("ground").show(ui, |ui| {
            let mut grounds: Vec<u32> = of.iter().filter_map(|o| Some(o.bed(now)?.ground)).collect();
            if kinds(ui, &mut grounds.iter_mut().collect::<Vec<_>>()) {
                of.iter().zip(grounds).for_each(|(o, g)| if let Some(b) = o.bed_mut(now) { b.ground = g });
                *name = "kind of ground";
            }
        });

        egui::CollapsingHeader::new(format!("Strips and patches ({})", first.strips.len())).id_salt("strips").show(ui, |ui| {
            for (s, strip) in first.strips.iter().enumerate() {
                self.own_strip(ui, of, s, strip, now, name);
                ui.separator();
            }
            if ui.button("+ Strip").on_hover_text("A part of the road that is something else: a fast lane, a river of lava, a pool, a hole").clicked() {
                // (Seen at once: it looks like the walls.)
                let strip = Strip { across: [0.2, 0.7], along: [0.0, 1.0], ground: 0, coat: Some(now.coats[Role::Wall as usize]), bare: false };
                for o in of {
                    if let Some(b) = o.bed_mut(now) {
                        b.strips.push(strip.clone());
                    }
                }
                *name = "new strip";
            }
        });

        let many = first.coats.iter().flatten().count() + usize::from(first.tint.is_some());
        egui::CollapsingHeader::new(if many == 0 { "Looks like the whole track".into() } else { format!("Looks of its own ({many})") }).id_salt("looks").show(ui, |ui| {
            for role in [Role::Road, Role::Wall, Role::Bank] {
                self.own_look(ui, of, role, first.coats[role as usize], now, name);
            }
            let mut tint = first.tint;
            lit(ui, &mut tint);
            if tint != first.tint {
                of.iter().for_each(|o| if let Some(b) = o.bed_mut(now) { b.tint = tint });
                *name = "colour of the light";
            }
        });

        let outside = now.air.clone().or_else(|| self.shelf.weather(&self.game, now.sky).ok().map(|w| w.air));
        let Some(outside) = outside else { return };
        let mut bed = first.clone();
        ui.horizontal(|ui| {
            let mut on = bed.roof > 0.0;
            if ui.checkbox(&mut on, "A tunnel").on_hover_text("With a roof from wall to wall. It is dark in there, with an echo, and no snow falls.").changed() {
                bed.roof = if on { 110.0 } else { 0.0 };
                *name = "tunnel";
            }
            if on && bed.roof > 0.0 && ui.add(DragValue::new(&mut bed.roof).speed(0.5).max_decimals(0).range(ROOF[0]..=ROOF[1]).suffix(" high")).changed() {
                *name = "tunnel";
            }
            let mut flies = bed.flies;
            if on && ui.checkbox(&mut flies, "round, to fly in").on_hover_text("Pods fly in it without weight, along the path: it can go steeply up or down, even straight. Put the points of the way in it as high or low as you like, and level again at its end. It needs 1400 of way at least; stretches one after the other make one tube, as wide as the road.").changed() {
                bed.flies = flies;
                *name = "tube to fly in";
            }
        });
        if bed.flies != first.flies {
            of.iter().for_each(|o| if let Some(b) = o.bed_mut(now) { b.flies = bed.flies });
        }
        if (bed.roof > 0.0) != (first.roof > 0.0) {
            const NO_SNOW: u32 = 1 << 11;
            let inside = tunnel(&outside);
            for o in of {
                let Some(b) = o.bed_mut(now) else { continue };
                b.roof = bed.roof;
                b.flies &= bed.roof > 0.0;
                if bed.roof > 0.0 {
                    b.air.get_or_insert_with(|| inside.clone());
                    b.ground |= NO_SNOW;
                } else {
                    // (Light of one's own stays.)
                    b.air = b.air.take().filter(|a| *a != inside);
                    b.ground &= !NO_SNOW;
                }
            }
        } else if bed.roof != first.roof {
            of.iter().for_each(|o| if let Some(b) = o.bed_mut(now) { b.roof = bed.roof });
        }
        if ui.checkbox(&mut bed.falls, "Something falls ahead of the pods").on_hover_text("A whistle, then a bang and smoke, again and again, as over The Gauntlet. It harms nobody.").changed() {
            of.iter().for_each(|o| if let Some(b) = o.bed_mut(now) { b.falls = bed.falls });
            *name = "something falls";
        }
        air(ui, "Light and fog of its own here", "They hold from here to the next point.", &mut bed.air, &outside, name);
        if bed.air != first.air {
            of.iter().for_each(|o| if let Some(b) = o.bed_mut(now) { b.air = bed.air.clone() });
        }
    }

    /// The texture one part of these stretches has.
    fn own_look(&mut self, ui: &mut egui::Ui, of: &[Of], role: Role, was: Option<Named>, now: &mut Recipe, name: &mut &'static str) {
        let shown = was.unwrap_or(now.coats[role as usize]);
        let mut to = was;
        ui.push_id(role.name(), |ui| ui.horizontal(|ui| {
            let look = self.shelf.coats(&self.game, shown.track).ok().and_then(|all| all.get(shown.texture).map(|c| c.look.clone()));
            if let Some(look) = look {
                if self.picture(ui, &look, 40.0).on_hover_text("Click to choose another for here").clicked() {
                    self.role = Some(Dress::Stretch(of.to_vec(), role));
                    self.gallery = None;
                }
            }
            ui.vertical(|ui| {
                ui.label(["Road here", "Walls here", "Banks here"][role as usize]);
                let Some(c) = &mut to else { return };
                laid(ui, c, name);
                if ui.button("As the whole track").clicked() {
                    to = None;
                    *name = "texture";
                }
            });
        }));
        if to != was {
            of.iter().for_each(|o| if let Some(b) = o.bed_mut(now) { b.coats[role as usize] = to });
        }
    }

    fn own_strip(&mut self, ui: &mut egui::Ui, of: &[Of], s: usize, was: &Strip, now: &mut Recipe, name: &mut &'static str) {
        let mut strip = was.clone();
        let mut change: Option<&'static str> = None;
        ui.push_id(s, |ui| {
            ui.horizontal(|ui| {
                let shown = strip.coat.or(of.first().and_then(|o| o.bed(now)?.coats[Role::Road as usize])).unwrap_or(now.coats[Role::Road as usize]);
                let look = self.shelf.coats(&self.game, shown.track).ok().and_then(|all| all.get(shown.texture).map(|c| c.look.clone()));
                if let Some(look) = look {
                    if self.picture(ui, &look, 40.0).on_hover_text("Click to choose another").clicked() {
                        self.role = Some(Dress::Strip(of.to_vec(), s));
                    }
                }
                ui.vertical(|ui| {
                    egui::Grid::new("where").num_columns(3).show(ui, |ui| {
                        for (text, hint, v, [low, high]) in [
                            ("Across", "From where to where: 0 is the road's left edge, 100 its right", &mut strip.across, [-1.0, 1.0]),
                            ("Along", "From where to where: 0 is this point, 100 the next", &mut strip.along, [0.0f32, 1.0]),
                        ] {
                            ui.label(text).on_hover_text(hint);
                            for v in v {
                                let mut p = (*v - low) / (high - low) * 100.0;
                                if ui.add(percent(&mut p).range(0.0..=100.0)).changed() {
                                    *v = low + p / 100.0 * (high - low);
                                    change = Some("strip's place");
                                }
                            }
                            ui.end_row();
                        }
                    });
                });
            });
            if let Some(c) = &mut strip.coat {
                let mut said = "";
                laid(ui, c, &mut said);
                if !said.is_empty() {
                    change = Some(said);
                }
            }
            let clear = strip.coat.is_some_and(|c| self.shelf.coats(&self.game, c.track).ok().and_then(|all| all.get(c.texture).map(|c| see_through(&c.look))) == Some(true));
            if clear {
                let mut under = !strip.bare;
                if ui.checkbox(&mut under, "The road lies under it").on_hover_text("As under shallow water. Without it one sees the land through it, or under a bridge what is below that.").changed() {
                    strip.bare = !under;
                    change = Some("what lies under a strip");
                }
            }
            egui::CollapsingHeader::new(format!("Its ground: {}", said(strip.ground))).id_salt("its ground").show(ui, |ui| {
                if kinds(ui, &mut [&mut strip.ground]) {
                    change = Some("kind of ground");
                }
            });
            ui.horizontal(|ui| {
                if strip.coat.is_some() && ui.button("Looks like the road").clicked() {
                    strip.coat = None;
                    change = Some("strip's texture");
                }
                if ui.button("Delete the strip").clicked() {
                    of.iter().for_each(|o| if let Some(b) = o.bed_mut(now).filter(|b| s < b.strips.len()) {
                        b.strips.remove(s);
                    });
                    *name = "delete a strip";
                    self.role = None;
                }
            });
        });
        let Some(what) = change else { return };
        strip.tidy();
        *name = what;
        for o in of {
            if let Some(b) = o.bed_mut(now).and_then(|b| b.strips.get_mut(s)) {
                *b = strip.clone();
            }
        }
    }
}
