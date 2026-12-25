//! Five new tracks, made with what the editor has: each is a recipe as the window makes it, so it can be opened and changed there.
//! Of the originals there are only numbers here: which texture, which thing of which track.
//!
//!     cargo run --release -p editor --example new_tracks [-- FOLDER [NAME]]
//!
//! They go into `custom/` (or FOLDER) and into the game, each in the place of an original. One that is there already is left alone.

use std::collections::HashMap;
use std::path::Path;

use editor::bake::Shelf;
use editor::game::Game;
use editor::maths::{add, cross, length, sub, unit, V3};
use editor::native::Native;
use editor::own::{self, Own, Saved};
use editor::recipe::{About, Air, Bed, Event, Happens, Knot, Motion, Named, Recipe, Side, Source, Strip, Thing};
use editor::scene::{along, Scene};

type Outcome<T> = Result<T, String>;

const FAST: u32 = 1 << 2;
const SLOW: u32 = 1 << 3;
const SLIP: u32 = 1 << 5;
const DUST: u32 = 1 << 6;
const SNOW: u32 = 1 << 7;
const ROUGH: u32 = 1 << 9;
const NO_SNOW: u32 = 1 << 11;
const MIRROR: u32 = 1 << 12;
const LAVA: u32 = 1 << 13;

/// A way drawn as one walks it: straight on so far, a bend by so many degrees. What is set holds from there on.
struct Pen {
    points: Vec<Knot>,
    at: V3,
    /// Degrees to the right of the y axis.
    heading: f32,
    width: f32,
    walls: [f32; 2],
    bed: Bed,
    /// The height at the end of the next step.
    to: f32,
    /// The two straights that are as long as the round needs to close.
    open: [f32; 2],
    marks: HashMap<&'static str, usize>,
}

impl Pen {
    fn new(z: f32, width: f32, walls: f32, open: [f32; 2]) -> Pen {
        let first = Knot { at: [0.0, 0.0, z], width, lean: 0.0, walls: [walls; 2], bed: Bed::default() };
        Pen { points: vec![first], at: [0.0, 0.0, z], heading: 0.0, width, walls: [walls; 2], bed: Bed::default(), to: z, open, marks: HashMap::new() }
    }

    fn mark(&mut self, name: &'static str) {
        self.marks.insert(name, self.points.len() - 1);
    }

    fn put(&mut self, x: f32, y: f32, z: f32) {
        self.at = [x, y, z];
        self.points.push(Knot { at: self.at, width: self.width, lean: 0.0, walls: self.walls, bed: self.bed.clone() });
    }

    fn straight(&mut self, long: f32) {
        self.points.last_mut().unwrap().bed = self.bed.clone();
        let ([x, y, z], (s, c)) = (self.at, self.heading.to_radians().sin_cos());
        let steps = (long / 1000.0).ceil().max(1.0) as usize;
        for k in 1..=steps {
            let t = k as f32 / steps as f32;
            self.put(x + s * long * t, y + c * long * t, z + (self.to - z) * t);
        }
    }

    /// To the right by so many degrees (below 0: to the left).
    fn bend(&mut self, degrees: f32, radius: f32) {
        self.points.last_mut().unwrap().bed = self.bed.clone();
        let ([x, y, z], from, side) = (self.at, self.heading, degrees.signum());
        let steps = (degrees.abs() / 36.0).max(degrees.abs().to_radians() * radius / 1000.0).ceil() as usize;
        for k in 1..=steps {
            let t = k as f32 / steps as f32;
            let (a, b) = (from.to_radians(), (from + degrees * t).to_radians());
            self.put(x + side * radius * (a.cos() - b.cos()), y + side * radius * (b.sin() - a.sin()), z + (self.to - z) * t);
        }
        self.heading += degrees;
    }

    /// The straight whose length closes the round: the first or the second.
    fn open(&mut self, which: usize) {
        self.straight(self.open[which]);
    }
}

/// The round that `draw` makes, with its two open straights as long as they have to be.
fn closed(draw: impl Fn([f32; 2]) -> Pen) -> Outcome<Pen> {
    let end = |open: [f32; 2]| draw(open).at;
    let (o, a, b) = (end([1000.0; 2]), end([2000.0, 1000.0]), end([1000.0, 2000.0]));
    let (a, b) = ([(a[0] - o[0]) / 1000.0, (a[1] - o[1]) / 1000.0], [(b[0] - o[0]) / 1000.0, (b[1] - o[1]) / 1000.0]);
    let whole = a[0] * b[1] - a[1] * b[0];
    let open = [1000.0 + (-o[0] * b[1] + o[1] * b[0]) / whole, 1000.0 + (-a[0] * o[1] + a[1] * o[0]) / whole];
    println!("  the open straights: {:.0} and {:.0}", open[0], open[1]);
    if whole.abs() < 0.01 || open.iter().any(|&l| l < 200.0) {
        return Err(format!("the round doesn't close: {open:?}"));
    }
    let mut pen = draw(open);
    if (pen.heading / 360.0).fract().abs() > 0.001 || (pen.at[2] - pen.points[0].at[2]).abs() > 1.0 {
        return Err(format!("the end isn't like the beginning: {} degrees, {:.0} high", pen.heading, pen.at[2]));
    }
    pen.points.pop();
    pen.points.iter_mut().for_each(|p| p.at = p.at.map(f32::round));
    Ok(pen)
}

/// A place on the round.
#[derive(Clone, Copy)]
struct Spot {
    at: V3,
    ahead: V3,
    half: f32,
    /// From the start on.
    far: f32,
}

/// A track that is being dressed.
struct Draft<'a> {
    game: &'a Game,
    shelf: &'a mut Shelf,
    r: Recipe,
    marks: HashMap<&'static str, usize>,
    round: Vec<Spot>,
    /// The round and the side roads: where nothing may stand.
    roads: Vec<Spot>,
    chance: u32,
}

impl<'a> Draft<'a> {
    fn new(game: &'a Game, shelf: &'a mut Shelf, name: &str, place: usize, sky: usize, coats: [Named; 4], pen: Pen) -> Draft<'a> {
        let mut r = Recipe::new(name, place, sky, [0; 4]);
        (r.coats, r.points) = (coats, pen.points);
        r.lean_into_bends();
        Draft { game, shelf, r, marks: pen.marks, round: vec![], roads: vec![], chance: 7 }
    }

    /// The sky's own light, with this fog and so far to see.
    fn air(&mut self, fog: [u8; 3], far: f32) -> Outcome<()> {
        let air = self.shelf.weather(self.game, self.r.sky)?.air;
        self.r.air = Some(Air { fog: Some(fog), far, ..air });
        Ok(())
    }

    /// All points lie still from here on.
    fn settled(&mut self) {
        let path = self.r.path();
        let of = |r: &Recipe, w: usize| -> Vec<Spot> {
            let mut out: Vec<Spot> = vec![];
            for s in &r.ways()[w] {
                for k in 0..24 {
                    let t = k as f32 / 24.0;
                    let (at, then) = (along(&path, s.from, s.to, t), along(&path, s.from, s.to, t + 0.01));
                    let half = (r.point(s.from).unwrap().width * (1.0 - t) + r.point(s.to).unwrap().width * t) / 2.0;
                    let far = out.last().map_or(0.0, |l| l.far + length(sub(at, l.at)));
                    out.push(Spot { at, ahead: unit(sub(then, at)), half, far });
                }
            }
            out
        };
        self.round = of(&self.r, 0);
        self.roads = (0..=self.r.sides.len()).flat_map(|w| of(&self.r, w)).collect();
    }

    fn k(&self, mark: &str) -> usize {
        *self.marks.get(mark).unwrap_or_else(|| panic!("no mark {mark}"))
    }

    /// The points from one mark up to another, so their stretches lie between the two.
    fn from_to(&self, a: &str, b: &str) -> std::ops::Range<usize> {
        self.k(a)..self.k(b)
    }

    fn beds(&mut self, a: &str, b: &str, mut change: impl FnMut(&mut Bed)) {
        self.from_to(a, b).for_each(|k| change(&mut self.r.points[k].bed));
    }

    fn strip(&mut self, k: usize, across: [f32; 2], along: [f32; 2], ground: u32, coat: Option<Named>) {
        self.r.points[k].bed.strips.push(Strip { across, along, ground, coat, bare: false });
    }

    /// So far behind a mark (below 0: before it).
    fn spot(&self, mark: &str, on: f32) -> Spot {
        let long = self.round.last().unwrap().far;
        let far = (self.round[self.k(mark) * 24].far + on).rem_euclid(long);
        *self.round.iter().min_by(|a, b| (a.far - far).abs().total_cmp(&(b.far - far).abs())).unwrap()
    }

    fn source(&mut self, track: usize, n: usize) -> Source {
        self.shelf.props(self.game, track).unwrap()[n].source.clone()
    }

    fn wide(&mut self, track: usize, n: usize) -> f32 {
        self.shelf.props(self.game, track).unwrap()[n].wide()
    }

    /// A thing at a place of the road, `aside` to its right from the middle. `turn`: to the left, against the way the road goes.
    fn put(&mut self, spot: Spot, aside: f32, (track, n): (usize, usize), turn: f32, size: f32) -> &mut Thing {
        let source = self.source(track, n);
        let foot = self.shelf.props(self.game, track).unwrap()[n].up.min(0.0);
        self.put_as(spot, aside, source, foot * size, turn, size)
    }

    fn put_as(&mut self, spot: Spot, aside: f32, source: Source, up: f32, turn: f32, size: f32) -> &mut Thing {
        let w = unit([spot.ahead[0], spot.ahead[1], 0.0]);
        let at = [(spot.at[0] + w[1] * aside).round(), (spot.at[1] - w[0] * aside).round()];
        // (A thing with turn 0 stands as in the original: ahead is up the map.)
        let turn = (turn - w[0].atan2(w[1]).to_degrees()).round();
        self.r.things.push(Thing { source, at, up, turn, size, solid: true, happens: None, still: false, motion: None });
        self.r.things.last_mut().unwrap()
    }

    /// A thing that is seen from one side only, beside the road or over it, its face to the pods that come (`on`: looking so many
    /// degrees away from them, to the right).
    fn board(&mut self, spot: Spot, aside: f32, (track, n): (usize, usize), on: f32, size: f32, up: f32) -> &mut Thing {
        let front = self.front(track, n);
        let source = self.source(track, n);
        self.put_as(spot, aside, source, up, front + 180.0 - on, size)
    }

    /// Which way most of a thing looks where it stands in its track, in degrees to the right of the y axis.
    fn front(&mut self, track: usize, n: usize) -> f32 {
        let Source::Original { middle, size, .. } = self.source(track, n) else { return 0.0 };
        let (t, path) = self.game.original(track).unwrap();
        let scene = Scene::new(&t, &path, self.game.places[track].course, self.game);
        let in_it = |p: V3| (0..3).all(|k| (p[k] - middle[k]).abs() <= size[k] / 2.0 + 1.0);
        let all = scene.seen.iter().filter(|f| f.places.iter().all(|&p| in_it(p)));
        let way = all.map(|f| cross(sub(f.places[1], f.places[0]), sub(f.places[2], f.places[0]))).fold([0.0; 3], add);
        way[0].atan2(way[1]).to_degrees()
    }

    fn planet(&mut self, spot: Spot, aside: f32, native: Native, up: f32) -> &mut Thing {
        self.put_as(spot, aside, Source::Planet(native), up, 0.0, 1.0)
    }

    fn some(&mut self, low: f32, high: f32) -> f32 {
        // (Always the same: the numbers of a simple generator.)
        self.chance = self.chance.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        low + (high - low) * ((self.chance >> 16) & 0x7FFF) as f32 / 32768.0
    }

    /// Things on both sides between two marks: each every so far, so far from the road's edge, clear of all roads and of one another.
    fn scatter(&mut self, (a, b): (&str, &str), every: f32, away: [f32; 2], size: [f32; 2], what: &[(usize, usize)]) {
        let (from, to) = (self.round[self.k(a) * 24].far, self.round[self.k(b) * 24].far);
        let mut far = from + every / 2.0;
        let mut side = 1.0;
        while far < to {
            for _ in 0..4 {
                let (n, size, off, on) = (self.some(0.0, what.len() as f32) as usize, self.some(size[0], size[1]), self.some(away[0], away[1]), self.some(-0.3, 0.3) * every);
                let (track, n) = what[n];
                let reach = self.wide(track, n) * size * 0.6;
                let spot = self.spot(a, far + on - from);
                let w = unit([spot.ahead[0], spot.ahead[1], 0.0]);
                let aside = side * (spot.half + off + reach);
                let at = [spot.at[0] + w[1] * aside, spot.at[1] - w[0] * aside];
                let clear = self.roads.iter().all(|s| (s.at[0] - at[0]).hypot(s.at[1] - at[1]) > s.half + reach + away[0].min(40.0));
                let alone = self.r.things.iter().all(|t| (t.at[0] - at[0]).hypot(t.at[1] - at[1]) > reach + 60.0);
                if clear && alone {
                    let turn = self.some(0.0, 360.0);
                    self.put(spot, aside, (track, n), turn, (size * 100.0).round() / 100.0);
                    break;
                }
            }
            side = -side;
            far += every;
        }
    }

    /// A side road from one point to another through these places: so far along between the two, so far to the right of the round.
    fn side(&mut self, from: usize, to: usize, width: f32, walls: f32, bed: Bed, through: &[(f32, f32, f32)]) {
        let path = self.r.path();
        let points = (through.iter())
            .map(|&(t, aside, up)| {
                let on = from as f32 + t * (to - from) as f32;
                let (k, t) = (on.floor() as usize, on.fract());
                let (at, then) = (along(&path, k, k + 1, t), along(&path, k, k + 1, t + 0.01));
                let w = unit([then[0] - at[0], then[1] - at[1], 0.0]);
                let at = add(at, [w[1] * aside, -w[0] * aside, up]).map(f32::round);
                Knot { at, width, lean: 0.0, walls: [walls; 2], bed: bed.clone() }
            })
            .collect();
        self.r.sides.push(Side { from, to, bed, points });
    }
}

fn coat(track: usize, texture: u32) -> Named {
    Named::new(track, texture)
}

fn runs(c: Named, across: f32, ahead: f32) -> Named {
    Named { runs: [across, ahead], ..c }
}

fn large(c: Named, size: f32) -> Named {
    Named { size, ..c }
}

fn turned(c: Named, turns: u8) -> Named {
    Named { turns, ..c }
}

/// Tatooine: an eight. The road crosses its own canyon on a bridge.
fn krayt_canyon(game: &Game, shelf: &mut Shelf) -> Outcome<Recipe> {
    let pen = closed(|open| {
        let mut p = Pen::new(0.0, 280.0, 30.0, open);
        p.bed.ground = DUST;
        p.straight(1800.0);
        p.mark("dunes");
        (p.to, p.walls) = (220.0, [0.0; 2]);
        p.bend(60.0, 2300.0);
        p.straight(1500.0);
        p.mark("mesa");
        (p.to, p.walls, p.width) = (60.0, [40.0, 90.0], 250.0);
        p.bend(120.0, 1800.0);
        p.mark("canyon");
        (p.to, p.walls, p.width) = (-330.0, [260.0; 2], 220.0);
        p.straight(3000.0);
        p.mark("narrows");
        p.bend(-40.0, 1700.0);
        p.bend(130.0, 1500.0);
        p.mark("under");
        (p.walls, p.width) = ([130.0, 170.0], 250.0);
        p.straight(2100.0);
        p.walls = [170.0, 110.0];
        p.straight(2100.0);
        p.walls = [230.0; 2];
        [30.0, -60.0, 30.0].iter().for_each(|&by| p.bend(by, 1700.0));
        p.open(0);
        p.mark("cave");
        (p.bed.roof, p.walls, p.to) = (170.0, [60.0; 2], -380.0);
        p.bend(-90.0, 1800.0);
        p.mark("caved");
        (p.bed.roof, p.to, p.walls, p.width) = (0.0, -300.0, [120.0; 2], 240.0);
        p.open(1);
        p.mark("flats");
        (p.walls, p.width, p.to) = ([0.0; 2], 330.0, -200.0);
        p.bend(-90.0, 2000.0);
        p.mark("arches");
        p.to = -110.0;
        p.straight(1500.0);
        (p.to, p.width) = (0.0, 280.0);
        p.bend(-90.0, 2000.0);
        p.mark("home");
        p.walls = [40.0; 2];
        p.straight(400.0);
        [25.0, -50.0, 25.0].iter().for_each(|&by| p.bend(by, 1500.0));
        p.mark("bridge");
        p.walls = [45.0; 2];
        p.straight(1300.0);
        p.mark("line");
        p.straight(2200.0);
        p
    })?;
    let sand = coat(1, 52);
    let mut d = Draft::new(game, shelf, "Krayt Canyon", 0, 0, [coat(1, 98), coat(1, 59), coat(1, 70), sand], pen);
    d.r.hills = 260.0;
    d.air([208, 160, 120], 4200.0)?;
    // The short way: from the dunes straight through the rocks to the canyon, narrow and rough.
    let (from, to) = (d.k("mesa") - 1, d.k("canyon"));
    let cut = Bed { ground: ROUGH | DUST, coats: [Some(coat(1, 58)), Some(coat(1, 62)), None], ..Bed::default() };
    d.side(from, to, 130.0, 170.0, cut, &[(0.3, 330.0, -20.0), (0.5, 520.0, -40.0), (0.72, 420.0, -30.0)]);
    d.settled();
    d.beds("canyon", "cave", |b| {
        b.coats = [Some(coat(1, 58)), Some(large(coat(1, 1628), 1.6)), None];
        b.tint = Some([0.8, 0.72, 0.68]);
    });
    let dark = Air { fog: Some([28, 20, 16]), far: 1500.0, light: [120, 100, 80], shade: [50, 44, 40], echo: true };
    d.beds("cave", "caved", |b| {
        b.coats = [Some(coat(1, 57)), Some(coat(1, 53)), None];
        b.air = Some(dark.clone());
    });
    // Loose sand at the edges where there are no walls: whoever cuts the bend is slowed down.
    for k in d.from_to("dunes", "mesa").chain(d.from_to("flats", "home")) {
        for across in [[-1.0, -0.72], [0.72, 1.0]] {
            d.strip(k, across, [0.0, 1.0], SLOW | DUST, Some(sand));
        }
    }
    let cracked = coat(1, 93);
    d.beds("flats", "home", |b| b.coats[0] = Some(cracked));
    // Hard ground that carries fast, always beside the shortest line.
    let boost = turned(coat(20, 1009), 3);
    for (mark, on, across) in [("arches", 0, [-0.15, 0.2]), ("home", 1, [-0.2, 0.2]), ("canyon", 1, [0.1, 0.55])] {
        let k = d.k(mark) + on;
        d.strip(k, across, [0.1, 0.4], FAST, Some(boost));
    }
    for k in d.from_to("narrows", "under") {
        d.r.points[k].bed.falls = true;
    }

    // Mos Espa by the start.
    for (on, aside, n, turn, size) in [(300.0, 420.0, 48, 90.0, 1.3), (700.0, -430.0, 22, 60.0, 1.2), (1150.0, 400.0, 25, 0.0, 2.6), (-420.0, -520.0, 45, -90.0, 0.9), (-800.0, 380.0, 27, 80.0, 2.2), (1500.0, -330.0, 25, 0.0, 1.7), (-1150.0, -330.0, 60, 0.0, 3.0), (60.0, -300.0, 60, 0.0, 2.4)] {
        let spot = d.spot("line", 2200.0 + on);
        d.put(spot, aside, (1, n), turn, size);
    }
    for (on, aside) in [(-300.0, 260.0), (520.0, -270.0)] {
        let spot = d.spot("line", 2200.0 + on);
        d.put(spot, aside, (1, 41), 0.0, 0.7);
    }
    // Jawas, on their way beside the dunes.
    let spot = d.spot("dunes", 1100.0);
    let t = d.put(spot, -420.0, (1, 12), 90.0, 1.7);
    t.motion = Some(Motion { turns: 0.0, about: About::Upright, goes: [0.0, 700.0, 0.0], seconds: 60.0 });
    let spot = d.spot("dunes", 2500.0);
    let t = d.planet(spot, 330.0, Native::Balloon, 190.0);
    t.motion = Some(Motion { turns: 0.0, about: About::Upright, goes: [0.0, 500.0, 60.0], seconds: 34.0 });
    // Arches over the road.
    for (mark, on, n, size) in [("mesa", 150.0, 17, 4.0), ("canyon", 1700.0, 11, 3.0), ("under", 1100.0, 17, 3.2), ("under", 3000.0, 15, 3.4), ("arches", 200.0, 11, 4.0), ("arches", 1300.0, 17, 4.4), ("home", 200.0, 11, 4.0)] {
        let spot = d.spot(mark, on);
        d.put(spot, 0.0, (1, n), 0.0, size);
    }
    // Two old pillars that don't stand for ever.
    for (mark, on, side, lap) in [("flats", 1500.0, 1.0, 1), ("flats", 2500.0, 1.0, 2)] {
        let spot = d.spot(mark, on);
        d.put(spot, side * (spot.half - 15.0), (0, 24), 0.0, 1.7).happens = Some(Happens { what: Event::Topples, lap });
    }
    let rocks = [(0, 21), (0, 22), (0, 23), (0, 25), (0, 28), (0, 36), (0, 40), (0, 24), (0, 31)];
    d.scatter(("dunes", "canyon"), 420.0, [60.0, 400.0], [1.2, 2.4], &rocks);
    d.scatter(("caved", "home"), 420.0, [60.0, 500.0], [1.2, 2.6], &rocks);
    d.scatter(("home", "bridge"), 380.0, [60.0, 380.0], [1.0, 2.0], &rocks);
    // Something to look up at, over the canyon's edge.
    d.scatter(("canyon", "cave"), 520.0, [40.0, 160.0], [1.6, 3.0], &rocks);
    d.scatter(("mesa", "canyon"), 900.0, [300.0, 700.0], [0.5, 0.8], &[(0, 1), (0, 11), (0, 16), (0, 19)]);
    d.scatter(("flats", "home"), 1300.0, [350.0, 900.0], [0.6, 1.0], &[(0, 1), (0, 11), (0, 16), (0, 29)]);
    Ok(d.r)
}

/// Ando Prime: down through a ravine to a frozen lake, through the ice and up again.
fn icefall_plunge(game: &Game, shelf: &mut Shelf) -> Outcome<Recipe> {
    let pen = closed(|open| {
        let mut p = Pen::new(1100.0, 270.0, 40.0, open);
        p.bed.ground = SNOW;
        p.straight(1500.0);
        p.mark("village");
        p.bend(-30.0, 2300.0);
        p.to = 1000.0;
        p.bend(90.0, 1900.0);
        p.mark("ridge");
        (p.walls, p.to) = ([50.0, 0.0], 950.0);
        p.straight(1400.0);
        p.bend(75.0, 1900.0);
        p.mark("plunge");
        (p.walls, p.width, p.to) = ([230.0; 2], 230.0, 200.0);
        p.straight(4200.0);
        p.mark("ravine");
        p.to = 60.0;
        p.bend(-80.0, 1900.0);
        p.to = 0.0;
        p.straight(900.0);
        p.mark("shore");
        (p.walls, p.width) = ([0.0; 2], 460.0);
        p.bend(60.0, 2400.0);
        p.straight(2700.0);
        p.mark("over");
        (p.walls, p.width) = ([60.0; 2], 260.0);
        p.bend(100.0, 1900.0);
        p.mark("cave");
        (p.bed.roof, p.to, p.width) = (180.0, -60.0, 240.0);
        p.straight(2200.0);
        p.bend(45.0, 1600.0);
        p.bend(-60.0, 1600.0);
        p.mark("caved");
        (p.bed.roof, p.to, p.walls) = (0.0, 120.0, [90.0; 2]);
        p.bend(100.0, 1600.0);
        p.mark("climb");
        p.to = 300.0;
        p.straight(700.0);
        for (up, by) in [(480.0, -70.0), (640.0, 60.0), (800.0, 40.0), (950.0, -40.0)] {
            p.to = up;
            p.bend(by, 1500.0);
        }
        p.open(0);
        p.mark("gate");
        (p.to, p.walls) = (1100.0, [60.0; 2]);
        p.bend(70.0, 1500.0);
        p.mark("home");
        p.open(1);
        p
    })?;
    let mut d = Draft::new(game, shelf, "Icefall Plunge", 4, 2, [coat(2, 898), coat(2, 903), coat(2, 903), coat(2, 900)], pen);
    d.r.hills = 420.0;
    d.air([150, 170, 200], 3000.0)?;
    let ice = coat(4, 925);
    // The short way: an icy gully inside the last bend before the plunge.
    let (from, to) = (d.k("ridge") + 1, d.k("plunge"));
    let short = Bed { ground: SLIP | SNOW, coats: [Some(ice), Some(coat(4, 902)), None], ..Bed::default() };
    d.side(from, to, 120.0, 110.0, short, &[(0.3, 330.0, -20.0), (0.62, 430.0, -40.0)]);
    d.settled();
    d.beds("plunge", "shore", |b| {
        b.coats = [Some(coat(4, 896)), Some(large(coat(4, 902), 1.5)), Some(coat(4, 903))];
    });
    // The lake: ice one sees through, slippery, and firm snow in the middle of it.
    let clear = coat(4, 936);
    for k in d.from_to("shore", "over") {
        d.strip(k, [-1.0, 1.0], [0.0, 1.0], SLIP | MIRROR, Some(clear));
        d.strip(k, [-0.32, 0.32], [0.0, 1.0], SNOW, None);
    }
    for (mark, on, across) in [("shore", 1, [-0.75, -0.45]), ("shore", 3, [0.4, 0.75]), ("plunge", 1, [-0.3, 0.3]), ("home", 0, [-0.25, 0.25])] {
        let k = d.k(mark) + on;
        d.strip(k, across, [0.2, 0.55], FAST, Some(turned(coat(20, 1009), 3)));
    }
    let blue = Air { fog: Some([16, 40, 80]), far: 1700.0, light: [120, 160, 220], shade: [60, 80, 120], echo: true };
    d.beds("cave", "caved", |b| {
        b.ground = NO_SNOW;
        b.coats = [Some(coat(4, 925)), Some(coat(4, 908)), None];
        b.air = Some(blue.clone());
        b.tint = Some([0.7, 0.95, 1.4]);
        // (Bare ice along both walls.)
        for across in [[-1.0, -0.6], [0.6, 1.0]] {
            b.strips.push(Strip { across, along: [0.0, 1.0], ground: SLIP | NO_SNOW, coat: Some(coat(4, 897)), bare: false });
        }
    });
    for k in d.from_to("ravine", "shore") {
        d.r.points[k].bed.falls = k % 2 == 0;
    }

    // The village: tents, statues, a gate over the road.
    for (on, aside, (track, n), turn, size) in [(250.0, 260.0, (2, 38), 0.0, 1.0), (430.0, 330.0, (2, 39), 40.0, 1.1), (620.0, 250.0, (2, 38), 90.0, 0.9), (330.0, -270.0, (2, 39), 0.0, 1.1), (560.0, -330.0, (2, 38), 200.0, 1.0), (-260.0, 260.0, (2, 11), 0.0, 1.5), (-480.0, -280.0, (2, 11), 0.0, 1.6), (820.0, 300.0, (2, 39), 120.0, 1.0)] {
        let spot = d.spot("village", -1500.0 + on);
        d.put(spot, aside, (track, n), turn, size);
    }
    for (mark, on, aside) in [("village", -700.0, 210.0), ("village", -700.0, -210.0), ("gate", 100.0, 220.0), ("gate", 100.0, -220.0), ("shore", 60.0, 330.0), ("shore", 60.0, -330.0)] {
        let spot = d.spot(mark, on);
        d.put(spot, aside, (2, 0), 0.0, 1.0);
    }
    for (mark, on) in [("home", 500.0), ("ridge", 300.0)] {
        let spot = d.spot(mark, on);
        d.put(spot, 0.0, (2, 7), 0.0, 3.0);
    }
    // Pillars of ice that come down behind the first pods.
    for (mark, on, side, lap) in [("shore", 700.0, -1.0, 1), ("shore", 2700.0, 1.0, 2), ("shore", 4300.0, -1.0, 3)] {
        let spot = d.spot(mark, on);
        d.put(spot, side * (spot.half - 15.0), (2, 36), 0.0, 1.1).happens = Some(Happens { what: Event::Topples, lap });
    }
    for (mark, on, aside) in [("village", 100.0, 118.0), ("village", 900.0, -118.0), ("ravine", 200.0, 98.0), ("over", 300.0, -112.0), ("caved", 300.0, -102.0), ("climb", 1700.0, 102.0)] {
        let spot = d.spot(mark, on);
        d.planet(spot, aside, Native::Sign, 0.0);
    }
    let crags = [(2, 24), (2, 32), (2, 33), (2, 34), (2, 36), (2, 49), (2, 23), (2, 3), (2, 55)];
    d.scatter(("village", "plunge"), 520.0, [70.0, 420.0], [0.9, 1.8], &crags);
    d.scatter(("climb", "gate"), 460.0, [70.0, 420.0], [0.9, 1.9], &crags);
    d.scatter(("shore", "over"), 480.0, [80.0, 700.0], [0.8, 1.9], &[(2, 63), (2, 53), (2, 9), (2, 23), (2, 42)]);
    d.scatter(("caved", "climb"), 420.0, [70.0, 300.0], [0.8, 1.4], &crags);
    Ok(d.r)
}

/// Baroonda: short, dark and narrow, with lava beside the road.
fn furnace(game: &Game, shelf: &mut Shelf) -> Outcome<Recipe> {
    let pen = closed(|open| {
        let mut p = Pen::new(0.0, 250.0, 30.0, open);
        p.bed.ground = DUST;
        p.straight(1500.0);
        p.mark("first");
        (p.width, p.to) = (230.0, 80.0);
        p.bend(-90.0, 1500.0);
        p.straight(1500.0);
        p.mark("ess");
        (p.width, p.walls) = (210.0, [70.0; 2]);
        p.bend(110.0, 1250.0);
        p.to = 160.0;
        p.bend(-130.0, 1350.0);
        p.mark("causeway");
        (p.width, p.walls) = (300.0, [0.0; 2]);
        p.straight(3100.0);
        p.mark("throat");
        (p.width, p.walls, p.to) = (210.0, [180.0; 2], 60.0);
        p.bend(-80.0, 1500.0);
        p.to = -20.0;
        p.bend(50.0, 1300.0);
        p.mark("snake");
        p.bend(-100.0, 1300.0);
        p.mark("snaked");
        p.to = -60.0;
        p.bend(50.0, 1300.0);
        p.open(0);
        p.mark("turn");
        p.width = 240.0;
        p.bend(-120.0, 1450.0);
        p.mark("mouth");
        (p.bed.roof, p.width, p.walls, p.to) = (150.0, 220.0, [50.0; 2], -140.0);
        p.straight(900.0);
        p.bend(50.0, 1500.0);
        p.mark("mouthed");
        (p.bed.roof, p.walls, p.to) = (0.0, [60.0; 2], -60.0);
        p.bend(-50.0, 1500.0);
        p.mark("field");
        (p.width, p.walls, p.to) = (300.0, [0.0; 2], 0.0);
        p.open(1);
        p.bend(40.0, 1500.0);
        p.mark("last");
        (p.width, p.walls) = (250.0, [40.0; 2]);
        p.bend(-90.0, 1600.0);
        p.straight(900.0);
        p
    })?;
    let lava = coat(15, 1137);
    let mut d = Draft::new(game, shelf, "Furnace", 15, 15, [coat(15, 1143), coat(15, 1140), coat(15, 1136), coat(15, 1136)], pen);
    d.r.hills = 240.0;
    d.air([44, 8, 4], 1900.0)?;
    // The short way: straight through the snake.
    let (from, to) = (d.k("snake"), d.k("snaked"));
    let hot = Bed { ground: ROUGH, coats: [Some(coat(15, 1147)), Some(coat(15, 1141)), None], ..Bed::default() };
    d.side(from, to, 115.0, 120.0, hot, &[(0.33, -300.0, 0.0), (0.67, -300.0, 0.0)]);
    d.settled();
    // Lava along both sides of the causeway and of the last field, and a stream of it down the middle of the throat's road.
    let flows = runs(lava, 0.0, 0.25);
    for k in d.from_to("causeway", "throat").chain(d.from_to("field", "last")) {
        for across in [[-1.0, -0.62], [0.62, 1.0]] {
            d.strip(k, across, [0.0, 1.0], LAVA, Some(flows));
        }
    }
    d.beds("throat", "turn", |b| {
        b.tint = Some([1.35, 0.8, 0.7]);
    });
    // Here it comes down the walls.
    for k in [d.k("throat") + 1, d.k("snaked"), d.k("turn") - 1] {
        d.r.points[k].bed.coats[1] = Some(runs(lava, -0.35, 0.0));
    }
    let glow = Air { fog: Some([50, 10, 4]), far: 1500.0, light: [255, 130, 70], shade: [90, 40, 30], echo: true };
    d.beds("mouth", "mouthed", |b| {
        b.coats = [Some(coat(15, 1147)), Some(runs(lava, 0.12, 0.0)), None];
        b.air = Some(glow.clone());
        b.tint = Some([1.5, 0.9, 0.7]);
    });
    // A pool in the way: left or right of it.
    let k = d.k("mouth");
    d.strip(k, [-0.2, 0.2], [0.35, 0.65], LAVA, Some(flows));
    for (mark, on, across) in [("causeway", 0, [-0.2, 0.2]), ("field", 0, [-0.25, 0.25]), ("first", 2, [-0.2, 0.2])] {
        let k = d.k(mark) + on;
        d.strip(k, across, [0.35, 0.7], FAST, Some(turned(coat(20, 1009), 3)));
    }
    for (mark, on, aside) in [("causeway", 500.0, 118.0), ("causeway", 1100.0, -118.0), ("causeway", 1700.0, 118.0), ("field", 500.0, -118.0), ("field", 1000.0, 118.0), ("field", 1500.0, -118.0)] {
        let spot = d.spot(mark, on);
        d.planet(spot, aside, Native::Fire, 0.0);
    }
    for (on, aside) in [(-300.0, 170.0), (-300.0, -170.0), (150.0, 170.0), (150.0, -170.0), (600.0, 170.0), (600.0, -170.0)] {
        let spot = d.spot("first", -1500.0 + on);
        d.put(spot, aside, (15, 59), 0.0, 0.6);
        d.planet(spot, aside, Native::Flame, 138.0);
        d.planet(spot, aside, Native::Light, 160.0);
    }
    for (mark, on, n, size) in [("causeway", 60.0, 10, 2.4), ("throat", -60.0, 10, 2.4)] {
        let spot = d.spot(mark, on);
        d.put(spot, 0.0, (15, n), 90.0, size);
    }
    for (mark, on, side, lap) in [("causeway", 1300.0, -1.0, 1), ("causeway", 2100.0, -1.0, 2)] {
        let spot = d.spot(mark, on);
        d.put(spot, side * (spot.half - 10.0), (15, 59), 0.0, 0.9).happens = Some(Happens { what: Event::Topples, lap });
    }
    let teeth = [(15, 34), (15, 39), (15, 43), (15, 59), (15, 47), (15, 19), (15, 23), (15, 28), (15, 30), (15, 32)];
    d.scatter(("first", "causeway"), 480.0, [60.0, 320.0], [0.9, 1.9], &teeth);
    d.scatter(("throat", "turn"), 700.0, [60.0, 260.0], [1.0, 2.0], &teeth);
    d.scatter(("turn", "mouth"), 450.0, [60.0, 320.0], [0.9, 1.9], &teeth);
    d.scatter(("field", "last"), 480.0, [70.0, 420.0], [1.0, 2.0], &teeth);
    Ok(d.r)
}

/// Oovo IV: round and round the reactor's core, down a shaft without weight, and up again.
fn reactor_run(game: &Game, shelf: &mut Shelf) -> Outcome<Recipe> {
    let pen = closed(|open| {
        let mut p = Pen::new(900.0, 260.0, 45.0, open);
        p.straight(1300.0);
        p.mark("spiral");
        (p.to, p.width) = (150.0, 240.0);
        p.bend(450.0, 1600.0);
        p.mark("foot");
        p.straight(2000.0);
        p.mark("works");
        (p.bed.roof, p.to) = (170.0, 100.0);
        p.bend(-90.0, 1500.0);
        p.straight(900.0);
        p.mark("worked");
        (p.bed.roof, p.walls) = (0.0, [80.0; 2]);
        p.bend(90.0, 1500.0);
        p.straight(1500.0);
        p.mark("chamber");
        p.bend(90.0, 1500.0);
        p.mark("dive");
        (p.bed.roof, p.bed.flies, p.width, p.to) = (120.0, true, 230.0, 0.0);
        p.straight(900.0);
        p.to = -700.0;
        p.straight(1000.0);
        p.to = -800.0;
        p.straight(700.0);
        p.straight(900.0);
        p.mark("dived");
        (p.bed.flies, p.bed.roof, p.width) = (false, 0.0, 260.0);
        p.straight(700.0);
        p.mark("deep");
        p.bend(35.0, 1700.0);
        p.bend(-35.0, 1700.0);
        p.open(0);
        p.bend(90.0, 1700.0);
        p.mark("launch");
        (p.bed.roof, p.bed.flies, p.width) = (120.0, true, 230.0);
        p.straight(900.0);
        p.to = 800.0;
        p.straight(2400.0);
        p.to = 900.0;
        p.straight(500.0);
        p.straight(800.0);
        p.mark("launched");
        (p.bed.flies, p.bed.roof, p.width) = (false, 0.0, 260.0);
        p.open(1);
        p.mark("last");
        p.bend(90.0, 1700.0);
        p.straight(1200.0);
        p
    })?;
    let mut d = Draft::new(game, shelf, "Reactor Run", 20, 20, [coat(20, 1040), coat(20, 1044), coat(20, 1050), coat(20, 1048)], pen);
    d.r.hills = 60.0;
    d.air([4, 16, 24], 2800.0)?;
    d.settled();
    let plate = coat(20, 1063);
    d.beds("spiral", "foot", |b| b.coats = [Some(plate), Some(coat(20, 1058)), None]);
    let inside = Air { fog: Some([4, 14, 20]), far: 1800.0, light: [150, 190, 210], shade: [60, 80, 90], echo: true };
    d.beds("works", "worked", |b| {
        b.coats = [Some(coat(20, 1040)), Some(coat(20, 1065)), None];
        b.air = Some(inside.clone());
        b.tint = Some([0.9, 1.1, 1.3]);
    });
    for (a, b) in [("dive", "dived"), ("launch", "launched")] {
        d.beds(a, b, |b| {
            b.coats = [Some(coat(20, 1064)), Some(coat(20, 1064)), None];
            b.air = Some(Air { fog: Some([6, 6, 24]), far: 2500.0, light: [140, 200, 255], shade: [70, 90, 130], echo: true });
            b.tint = Some([1.2, 1.4, 1.8]);
        });
    }
    d.beds("dived", "launch", |b| {
        b.coats = [None, Some(coat(20, 1056)), None];
        b.tint = Some([0.75, 0.95, 1.0]);
    });
    let boost = turned(coat(20, 1009), 3);
    for (mark, on, across) in [("spiral", 3, [0.1, 0.6]), ("spiral", 8, [0.1, 0.6]), ("chamber", 1, [-0.3, 0.3]), ("dived", 0, [-0.3, 0.3]), ("launched", 0, [-0.3, 0.3])] {
        let k = d.k(mark) + on;
        d.strip(k, across, [0.2, 0.6], FAST, Some(boost));
    }

    // The core, in the middle of the spiral, and what feeds it.
    let spot = d.spot("spiral", 0.0);
    d.put(spot, 1600.0, (20, 17), 0.0, 2.6).solid = false;
    for on in [400.0, 3300.0, 6000.0, 8700.0] {
        let spot = d.spot("spiral", on);
        d.put(spot, 760.0, (20, 40), 0.0, 0.8).solid = false;
    }
    // Lamps on the walls, all along the spiral and down in the deep.
    for k in 0..18 {
        let spot = d.spot("spiral", 300.0 + 680.0 * k as f32);
        d.planet(spot, if k % 2 == 0 { -spot.half - 8.0 } else { spot.half + 8.0 }, Native::Light, 58.0);
    }
    for k in 0..10 {
        let spot = d.spot("deep", 300.0 + 560.0 * k as f32);
        d.planet(spot, if k % 2 == 0 { -spot.half - 8.0 } else { spot.half + 8.0 }, Native::Light, 96.0);
    }
    // Pistons beside the way to the dive, up and down.
    for (on, aside, seconds) in [(300.0, 250.0, 5.0), (300.0, -250.0, 7.0), (1100.0, 250.0, 4.0), (1100.0, -250.0, 6.0)] {
        let spot = d.spot("chamber", -1500.0 + on);
        let t = d.put(spot, aside, (20, 67), 0.0, 0.6);
        (t.up, t.motion) = (-120.0, Some(Motion { turns: 0.0, about: About::Upright, goes: [0.0, 0.0, 190.0], seconds }));
    }
    // Loose current on the short line of the bend down there: it costs an engine.
    let spot = d.spot("deep", 1050.0);
    let t = d.put(spot, 75.0, (20, 19), 0.0, 0.16);
    (t.up, t.solid, t.happens) = (4.0, false, Some(Happens::new(Event::CostsEngine)));
    d.scatter(("dived", "launch"), 800.0, [40.0, 200.0], [0.35, 0.6], &[(20, 42), (20, 43), (20, 51)]);
    d.scatter(("last", "spiral"), 900.0, [60.0, 300.0], [0.3, 0.5], &[(20, 42), (20, 43)]);
    Ok(d.r)
}

/// Mon Gazza: a short, fast speedway in the town at night.
fn gazza_nights(game: &Game, shelf: &mut Shelf) -> Outcome<Recipe> {
    let mut pen = closed(|open| {
        let mut p = Pen::new(0.0, 320.0, 45.0, open);
        p.straight(1500.0);
        p.mark("one");
        p.bend(-110.0, 1700.0);
        p.mark("back");
        p.straight(900.0);
        p.mark("rise");
        p.to = 170.0;
        p.straight(900.0);
        p.mark("fall");
        p.to = 0.0;
        p.straight(1000.0);
        p.mark("two");
        p.bend(-130.0, 1600.0);
        p.mark("alley");
        (p.bed.roof, p.width) = (190.0, 300.0);
        p.open(0);
        p.mark("alleyed");
        (p.bed.roof, p.width) = (0.0, 320.0);
        p.bend(50.0, 1900.0);
        p.mark("three");
        p.bend(-170.0, 1700.0);
        p.mark("home");
        p.open(1);
        p
    })?;
    pen.marks.insert("line", 0);
    let mut d = Draft::new(game, shelf, "Gazza Nights", 16, 16, [coat(17, 1406), coat(16, 1351), coat(16, 1344), coat(16, 1356)], pen);
    d.r.hills = 40.0;
    d.air([24, 8, 30], 3200.0)?;
    d.settled();
    let neon = Air { fog: Some([20, 6, 24]), far: 2200.0, light: [255, 170, 220], shade: [110, 70, 120], echo: true };
    d.beds("alley", "alleyed", |b| {
        b.coats = [None, Some(coat(16, 1352)), None];
        b.air = Some(neon.clone());
        b.tint = Some([1.5, 1.2, 1.5]);
    });
    let boost = turned(coat(17, 1009), 3);
    for (mark, on, across) in [("home", 0, [-0.2, 0.2]), ("back", 0, [-0.6, -0.2]), ("alley", 0, [0.1, 0.5]), ("fall", 0, [0.2, 0.6])] {
        let k = d.k(mark) + on;
        d.strip(k, across, [0.1, 0.6], FAST, Some(boost));
    }
    // Signs on the walls, another one on every stretch.
    let signs = [coat(16, 1348), coat(16, 1351), coat(16, 1350), coat(16, 1349), coat(16, 1351), coat(16, 1352)];
    for k in 0..d.r.points.len() {
        let bed = &mut d.r.points[k].bed;
        if bed.roof == 0.0 {
            bed.coats[1] = Some(signs[k % signs.len()]);
        }
    }
    // Larger ones over them, in the bends.
    let boards = [27, 28, 13, 15, 62, 68, 16, 44];
    for (k, (mark, on)) in [("one", 500.0), ("one", 1400.0), ("one", 2300.0), ("two", 400.0), ("two", 1400.0), ("two", 2500.0), ("three", 700.0), ("three", 1700.0), ("three", 2700.0), ("three", 3700.0), ("home", 1200.0), ("home", 2900.0)].into_iter().enumerate() {
        let spot = d.spot(mark, on);
        d.board(spot, spot.half + 170.0, (16, boards[k % boards.len()]), 50.0, 0.9, 40.0);
    }
    // The town: towers with a light on top, and what flies there.
    for (mark, on, aside, n, size) in [("one", 200.0, 420.0, 8, 0.7), ("one", 1700.0, 520.0, 13, 0.6), ("back", 500.0, 430.0, 4, 0.9), ("rise", 500.0, -430.0, 8, 0.6), ("two", 300.0, 500.0, 13, 0.55), ("two", 1900.0, 480.0, 8, 0.7), ("alleyed", 300.0, -470.0, 4, 0.9), ("three", 1100.0, 520.0, 13, 0.6), ("three", 3100.0, 520.0, 8, 0.7), ("home", 700.0, -430.0, 11, 0.5), ("home", 2300.0, 430.0, 8, 0.6), ("home", 3300.0, -450.0, 4, 0.9)] {
        let spot = d.spot(mark, on);
        d.put(spot, aside, (17, n), 0.0, size);
    }
    for (mark, on, aside) in [("fall", 300.0, 0.0), ("home", 2000.0, 0.0), ("alleyed", 700.0, 0.0)] {
        let spot = d.spot(mark, on);
        let t = d.put(spot, aside, (17, 5), 0.0, 1.0);
        (t.up, t.solid) = (170.0, false);
    }
    let spot = d.spot("two", 900.0);
    d.planet(spot, -420.0, Native::Digger, 0.0);
    for k in 0..16 {
        let spot = d.spot("home", 200.0 + 240.0 * k as f32);
        d.planet(spot, if k % 2 == 0 { -spot.half - 6.0 } else { spot.half + 6.0 }, Native::Light, 56.0);
    }
    for (mark, on) in [("line", 0.0), ("one", 0.0), ("two", 0.0), ("three", 0.0)] {
        for aside in [-1.0, 1.0] {
            let spot = d.spot(mark, on);
            d.planet(spot, aside * (spot.half + 14.0), Native::Flame, 45.0);
        }
    }
    Ok(d.r)
}

type Maker = fn(&Game, &mut Shelf) -> Outcome<Recipe>;

fn main() -> Outcome<()> {
    let folder = std::env::args().nth(1).unwrap_or("custom".into());
    let only = std::env::args().nth(2);
    std::fs::create_dir_all(&folder).map_err(|e| format!("{folder}: {e}"))?;
    let mut game = Game::open("assets".as_ref(), Path::new(&folder))?;
    let mut shelf = Shelf::default();
    let all: [(&str, Maker); 5] = [("Krayt Canyon", krayt_canyon), ("Icefall Plunge", icefall_plunge), ("Furnace", furnace), ("Reactor Run", reactor_run), ("Gazza Nights", gazza_nights)];
    for (name, make) in all {
        if only.as_ref().is_some_and(|o| !name.to_lowercase().starts_with(&o.to_lowercase())) {
            continue;
        }
        println!("{name}");
        if own::list(&game).iter().any(|e| e.name == name) {
            println!("  is there already: left alone");
            continue;
        }
        let r = match make(&game, &mut shelf) {
            Ok(r) => r,
            Err(e) => {
                println!("  {e}");
                continue;
            }
        };
        let mut own = Own::new(&game, &mut shelf, r.place, r.sky)?;
        own.doc.now = r;
        own.again(&game, &mut shelf)?;
        println!("  a lap of {:.0}, {} points, {} things", own.baked.lap, own.doc.now.count(), own.doc.now.things.len());
        for g in &own.baked.gauges {
            println!("  {}: {:.0} of {:.0}", g.name, g.used, g.room);
        }
        for p in &own.baked.problems {
            let what = p.thing.map(|t| format!("thing {t} at {:?}: ", own.doc.now.things[t].at)).unwrap_or_default();
            println!("  {} at {:?}: {what}{}", if p.stops { "STOPS" } else { "says" }, p.at, p.text);
        }
        match own.save(&mut game, &mut shelf)? {
            Saved::InGame => println!("  in the game, in the place of {}", game.places[own.doc.now.place].first_name),
            Saved::Kept(why) => println!("  kept, but not in the game: {why}"),
        }
    }
    Ok(())
}
