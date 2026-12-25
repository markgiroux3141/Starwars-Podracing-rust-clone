//! A track of one's own as it is kept: a path of points and what goes with each, in `custom/tracks/<name>/track.json`. The files the
//! game reads are made of it ([`crate::bake`]) and can be made again at any time.

use std::fmt::Write;

use assets::{Spline, SplinePoint};
use serde_json::Value;

use crate::coats::ROLES;
use crate::ground;
use crate::native::{self, Native};
use crate::maths::{add, length, sub, times, unit, V3};

pub type Outcome<T> = Result<T, String>;

/// A point of the way. What it says of the ground holds from here to the next; width, lean and walls go over into the next one's.
#[derive(Clone, Debug, PartialEq)]
pub struct Knot {
    /// The middle of the road.
    pub at: V3,
    pub width: f32,
    /// To the right, in degrees (below 0: to the left).
    pub lean: f32,
    /// How high the walls are, on the left and on the right; 0: none.
    pub walls: [f32; 2],
    pub bed: Bed,
}

/// What holds from a point to the next.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Bed {
    /// Kinds of ground, by bit ([`ground::KINDS`]).
    pub ground: u32,
    /// Parts of the road that are something else; a later one lies over an earlier.
    pub strips: Vec<Strip>,
    /// A tunnel, so high over the middle of the road; 0: none.
    pub roof: f32,
    /// The tunnel is a round tube there, as wide as the road, and pods fly in it without weight: it can go straight up and down.
    pub flies: bool,
    /// Light, fog and echo of its own; none: the track's.
    pub air: Option<Air>,
    /// Something falls ahead of the pods: a whistle, a bang and smoke.
    pub falls: bool,
    /// Its road, walls and banks look different ([`crate::coats::Role`]); none: as on the whole track.
    pub coats: [Option<Named>; 3],
    /// The light on it is of another colour, or brighter or darker: so many times its red, green and blue. None: as usual, and dark in
    /// a tunnel.
    pub tint: Option<[f32; 3]>,
}

/// A strip or a patch of the road.
#[derive(Clone, Debug, PartialEq)]
pub struct Strip {
    /// From where to where across the road: -1 is its left edge, 1 its right.
    pub across: [f32; 2],
    /// From where to where along it: 0 is this point, 1 the next.
    pub along: [f32; 2],
    /// Its kinds of ground (not those of the road around it).
    pub ground: u32,
    /// None: looks like the road.
    pub coat: Option<Named>,
    /// Under one that can be seen through is only the land. Else the road is there too, a little lower: what is shallow water then.
    pub bare: bool,
}

/// What the ground says of light and sight.
#[derive(Clone, Debug, PartialEq)]
pub struct Air {
    /// Far things take this colour.
    pub fog: Option<[u8; 3]>,
    /// Nothing is drawn beyond.
    pub far: f32,
    /// The light on the pods from one side, and from everywhere.
    pub light: [u8; 3],
    pub shade: [u8; 3],
    pub echo: bool,
}

/// How far one can see, at least and at most, as in the originals.
pub const FAR: [f32; 2] = [500.0, 5000.0];

/// A texture, by its number and a track that shows how it is used.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Named {
    pub track: usize,
    pub texture: u32,
    /// As many times as large as there.
    pub size: f32,
    /// It runs: so many pictures a second to the right and ahead.
    pub runs: [f32; 2],
    /// So many quarter turns: with 0 its left to right goes across the road (down the walls), and its top to bottom ahead.
    pub turns: u8,
}

impl Named {
    pub fn new(track: usize, texture: u32) -> Named {
        Named { track, texture, size: 1.0, runs: [0.0; 2], turns: 0 }
    }

    /// What goes across the road and ahead, as the picture's left to right and top to bottom.
    pub fn lies(&self, [across, ahead]: [f32; 2]) -> [f32; 2] {
        match self.turns % 4 {
            0 => [across, ahead],
            1 => [ahead, -across],
            2 => [-across, -ahead],
            _ => [-ahead, across],
        }
    }

    fn turned(self) -> Named {
        Named { runs: self.runs.map(|v| 0.0 - v), ..self }
    }
}

/// The fastest a texture can run: beyond, one sees it jump instead.
pub const FASTEST: f32 = 8.0;

/// As narrow and as short as a strip can be, in parts of the road.
pub const THINNEST: f32 = 0.02;
/// As dark and as bright as the light on a stretch can be.
pub const TINT: [f32; 2] = [0.1, 3.0];
/// As high and as low as a tunnel can be.
pub const ROOF: [f32; 2] = [50.0, 600.0];

impl Strip {
    /// In order, in the road, and not too thin.
    pub fn tidy(&mut self) {
        for ([a, b], [low, high]) in [(&mut self.across, [-1.0, 1.0]), (&mut self.along, [0.0, 1.0])] {
            if *a > *b {
                std::mem::swap(a, b);
            }
            *a = a.clamp(low, high - THINNEST);
            *b = b.clamp(*a + THINNEST, high);
        }
    }

    /// Seen from the other end.
    fn turned(&self) -> Strip {
        let [[l, r], [a, b]] = [self.across, self.along];
        Strip { across: [-r, -l], along: [1.0 - b, 1.0 - a], coat: self.coat.map(Named::turned), ..self.clone() }
    }
}

impl Bed {
    fn turned(&self) -> Bed {
        Bed { strips: self.strips.iter().map(Strip::turned).collect(), coats: self.coats.map(|c| c.map(Named::turned)), ..self.clone() }
    }

    /// The two halves, when a new point comes between.
    fn halves(&self) -> [Bed; 2] {
        [0.0, 1.0].map(|first| {
            let part = |s: &Strip| {
                let [a, b] = s.along.map(|t| (2.0 * t - first).clamp(0.0, 1.0));
                (b - a >= THINNEST).then(|| Strip { along: [a, b], ..s.clone() })
            };
            Bed { strips: self.strips.iter().filter_map(part).collect(), ..self.clone() }
        })
    }
}

/// A side road: it leaves the round at one of its points and comes back at a later one. Never over the start.
#[derive(Clone, Debug, PartialEq)]
pub struct Side {
    pub from: usize,
    pub to: usize,
    /// From the round to its first point.
    pub bed: Bed,
    /// At least one.
    pub points: Vec<Knot>,
}

/// A part of a way: from a point to the next, by their numbers.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stretch {
    pub from: usize,
    pub to: usize,
    /// The point it is chosen by: the one it comes from, or of a side road's beginning the first of its own.
    pub of: usize,
}

/// Where a piece of scenery comes from.
#[derive(Clone, Debug, PartialEq)]
pub enum Source {
    /// Something of an original track: the middle of the box around it there, and how large that is.
    Original { track: usize, middle: V3, size: V3 },
    /// A model of one's own, a file in `custom/scenery`.
    File(String),
    /// Something the game has of its own for a planet.
    Planet(Native),
}

/// What can happen to a thing in a race, once if nothing else is said.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    /// When a pod hits it.
    Bursts,
    /// Over on the road, before the player's pod is there; the ground shakes.
    Topples,
    /// Its movement: there, and it stays there. Before the player's pod is there; the ground shakes.
    SetsOff,
    /// The ground shakes, then it bursts, before the player's pod is there. Not in the first lap: the game has it so.
    BlowsUp,
    /// It is gone, all at once and without a sound, before the first pod is there.
    Vanishes,
    /// Its movement, which goes on and on, starts anew as the first pod comes: so that it is where it is wanted then.
    StartsOver,
    /// Its movement: there when a pod comes, back when the next one does, and so on; again after 3 seconds at the soonest.
    OpensAndShuts,
    /// A pod of a player that goes through it loses an engine, each time. (The others' don't.)
    CostsEngine,
}

impl Event {
    pub const ALL: [(Event, &str); 8] = [
        (Event::Bursts, "bursts"),
        (Event::Topples, "topples"),
        (Event::SetsOff, "sets off"),
        (Event::BlowsUp, "blows up"),
        (Event::Vanishes, "vanishes"),
        (Event::StartsOver, "starts over"),
        (Event::OpensAndShuts, "opens and shuts"),
        (Event::CostsEngine, "costs an engine"),
    ];

    /// It is the thing's movement that begins.
    pub fn moves(self) -> bool {
        matches!(self, Event::SetsOff | Event::OpensAndShuts)
    }

    /// It needs a movement.
    pub fn needs_one(self) -> bool {
        self.moves() || self == Event::StartsOver
    }

    /// When a pod is at the thing itself, not before it.
    pub fn at_hit(self) -> bool {
        matches!(self, Event::Bursts | Event::CostsEngine)
    }

    /// The first lap it can be in.
    pub fn first(self) -> u8 {
        if self == Event::BlowsUp { 2 } else { 1 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Happens {
    pub what: Event,
    /// Not before this lap: 1, 2 or 3.
    pub lap: u8,
}

impl Happens {
    pub fn new(what: Event) -> Happens {
        Happens { what, lap: what.first() }
    }
}

/// Something beside the road (or on it).
#[derive(Clone, Debug, PartialEq)]
pub struct Thing {
    pub source: Source,
    /// The middle of its foot, on the map. It stands on the ground that is there.
    pub at: [f32; 2],
    /// So far above the ground; below 0: in it.
    pub up: f32,
    /// To the left, in degrees.
    pub turn: f32,
    pub size: f32,
    /// Pods run into it.
    pub solid: bool,
    pub happens: Option<Happens>,
    /// It stands still, though it moves in the original it is from.
    pub still: bool,
    /// A movement of one's own.
    pub motion: Option<Motion>,
}

/// How a thing moves, again and again.
#[derive(Clone, Debug, PartialEq)]
pub struct Motion {
    /// Degrees a second, about the middle of it.
    pub turns: f32,
    pub about: About,
    /// So far to its right, ahead and up, and back again; and how long that takes.
    pub goes: V3,
    pub seconds: f32,
}

/// What a thing turns about, as it stands.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum About {
    /// Like a top.
    Upright,
    /// Like a wheel that comes nearer.
    Across,
    /// Like a propeller seen from the front.
    Ahead,
}

impl About {
    pub const ALL: [(About, &str); 3] = [(About::Upright, "upright"), (About::Across, "across"), (About::Ahead, "ahead")];
}

/// The fastest a thing may turn (degrees a second), and the shortest and longest way there and back (seconds).
pub const QUICKEST: f32 = 1440.0;
pub const TAKES: [f32; 2] = [0.5, 600.0];

#[derive(Clone, Debug, PartialEq)]
pub struct Recipe {
    pub name: String,
    /// The original whose place it takes in the game.
    pub place: usize,
    /// The original whose sky it has.
    pub sky: usize,
    /// By [`crate::coats::Role`].
    pub coats: [Named; 4],
    /// How high the hills are, away from the road.
    pub hills: f32,
    /// None: as in the original whose sky it has.
    pub air: Option<Air>,
    /// A round: the first follows the last. The race starts at the first.
    pub points: Vec<Knot>,
    /// Their points have the numbers after those of the round, one side road after the other.
    pub sides: Vec<Side>,
    pub things: Vec<Thing>,
}

/// The kinds of ground a stretch can have. (The others are for flying without weight: [`Bed::flies`].)
pub const GROUNDS: [u32; 17] = [2, 3, 4, 5, 6, 7, 8, 9, 10, 15, 17, 12, 13, 14, 16, 11, 29];

/// The race's path is this high above the road, as most of the originals'.
pub const ABOVE: f32 = 8.0;

/// The two places that say how a way bends at a point between two others.
pub fn bent(before: V3, at: V3, after: V3) -> [V3; 2] {
    let (a, b) = (sub(at, before), sub(after, at));
    let (long_a, long_b) = (length(a).max(1.0), length(b).max(1.0));
    // (The nearer neighbour counts more, or the way would swing out beside a far one.)
    let way = unit(add(times(a, long_b / long_a), times(b, long_a / long_b)));
    [sub(at, times(way, long_a / 3.0)), add(at, times(way, long_b / 3.0))]
}

/// As few points as a round can have.
pub const FEWEST: usize = 4;

impl Recipe {
    /// A simple round to begin with.
    pub fn new(name: &str, place: usize, sky: usize, usual: [u32; 4]) -> Recipe {
        const ROUND: [([f32; 3], f32, f32); 14] = [
            ([0.0, 0.0, 0.0], 240.0, 0.0),
            ([0.0, 700.0, 0.0], 220.0, 0.0),
            ([20.0, 1480.0, 20.0], 200.0, 4.0),
            ([330.0, 2230.0, 60.0], 200.0, 12.0),
            ([1020.0, 2620.0, 110.0], 200.0, 14.0),
            ([1790.0, 2480.0, 150.0], 200.0, 14.0),
            ([2240.0, 1880.0, 130.0], 200.0, 10.0),
            ([2300.0, 1120.0, 80.0], 200.0, 0.0),
            ([2080.0, 420.0, 30.0], 200.0, -4.0),
            ([2160.0, -330.0, 0.0], 200.0, 6.0),
            ([1980.0, -1060.0, 0.0], 200.0, 14.0),
            ([1330.0, -1500.0, 0.0], 200.0, 14.0),
            ([570.0, -1370.0, 0.0], 200.0, 12.0),
            ([70.0, -740.0, 0.0], 220.0, 4.0),
        ];
        let points = ROUND.map(|(at, width, lean)| Knot { at, width, lean, walls: [36.0; 2], bed: Bed::default() }).to_vec();
        Recipe { name: name.into(), place, sky, coats: usual.map(|texture| Named::new(sky, texture)), hills: 160.0, air: None, points, sides: vec![], things: vec![] }
    }

    fn step(&self, k: usize, by: isize) -> usize {
        (k as isize + by).rem_euclid(self.points.len() as isize) as usize
    }

    /// The points of the round and of the side roads.
    pub fn count(&self) -> usize {
        self.points.len() + self.sides.iter().map(|s| s.points.len()).sum::<usize>()
    }

    /// Where a point with a number beyond the round's is: which side road, and which of its points.
    pub fn beside(&self, k: usize) -> Option<(usize, usize)> {
        let mut left = k.checked_sub(self.points.len())?;
        for (s, side) in self.sides.iter().enumerate() {
            if left < side.points.len() {
                return Some((s, left));
            }
            left -= side.points.len();
        }
        None
    }

    /// The number of a side road's first point.
    pub fn first(&self, side: usize) -> usize {
        self.points.len() + self.sides[..side].iter().map(|s| s.points.len()).sum::<usize>()
    }

    pub fn point(&self, k: usize) -> Option<&Knot> {
        if k < self.points.len() {
            return self.points.get(k);
        }
        self.beside(k).map(|(s, i)| &self.sides[s].points[i])
    }

    pub fn point_mut(&mut self, k: usize) -> Option<&mut Knot> {
        if k < self.points.len() {
            return self.points.get_mut(k);
        }
        self.beside(k).map(|(s, i)| &mut self.sides[s].points[i])
    }

    pub fn all(&self) -> impl Iterator<Item = &Knot> {
        self.points.iter().chain(self.sides.iter().flat_map(|s| &s.points))
    }

    pub fn all_mut(&mut self) -> impl Iterator<Item = &mut Knot> {
        self.points.iter_mut().chain(self.sides.iter_mut().flat_map(|s| &mut s.points))
    }

    pub fn each_bed(&mut self, mut change: impl FnMut(&mut Bed)) {
        self.sides.iter_mut().for_each(|s| change(&mut s.bed));
        self.all_mut().for_each(|p| change(&mut p.bed));
    }

    /// The point before and the one after, along its own way (of the round's points: along the round).
    pub fn beside_it(&self, k: usize) -> [usize; 2] {
        match self.beside(k) {
            None => [-1, 1].map(|d| self.step(k, d)),
            Some((s, i)) => {
                let side = &self.sides[s];
                [if i == 0 { side.from } else { k - 1 }, if i + 1 == side.points.len() { side.to } else { k + 1 }]
            }
        }
    }

    /// What holds on a stretch.
    pub fn bed(&self, s: &Stretch) -> &Bed {
        match self.beside(s.of) {
            Some((side, _)) if s.from != s.of => &self.sides[side].bed,
            _ => &self.point(s.of).unwrap().bed,
        }
    }

    pub fn bed_mut(&mut self, s: &Stretch) -> &mut Bed {
        match self.beside(s.of) {
            Some((side, _)) if s.from != s.of => &mut self.sides[side].bed,
            _ => &mut self.point_mut(s.of).unwrap().bed,
        }
    }

    pub fn beds(&self) -> impl Iterator<Item = &Bed> {
        self.all().map(|p| &p.bed).chain(self.sides.iter().map(|s| &s.bed))
    }

    /// All textures it names but those of the things: the four of the whole track first.
    pub fn named(&self) -> impl Iterator<Item = &Named> {
        self.coats.iter().chain(self.beds().flat_map(|b| b.coats.iter().flatten().chain(b.strips.iter().filter_map(|s| s.coat.as_ref()))))
    }

    /// The round and the side roads, each as its stretches.
    pub fn ways(&self) -> Vec<Vec<Stretch>> {
        let n = self.points.len();
        let mut out = vec![(0..n).map(|k| Stretch { from: k, to: self.step(k, 1), of: k }).collect::<Vec<_>>()];
        for (s, side) in self.sides.iter().enumerate() {
            let first = self.first(s);
            let mut way = vec![Stretch { from: side.from, to: first, of: first }];
            way.extend((0..side.points.len()).map(|i| Stretch { from: first + i, to: self.beside_it(first + i)[1], of: first + i }));
            out.push(way);
        }
        out
    }

    /// The two places that say how the way bends before and after a point: it goes through all points without a corner. (A side road
    /// leaves the round the way the round goes on there: a point has only one bend.)
    pub fn handles(&self, k: usize) -> [V3; 2] {
        let [before, after] = self.beside_it(k);
        let [before, at, after] = [before, k, after].map(|k| self.point(k).unwrap().at);
        bent(before, at, after)
    }

    /// The race's path.
    pub fn path(&self) -> Spline {
        let (n, all) = (self.points.len(), self.count());
        let up = [0.0, 0.0, ABOVE];
        let (mut next, mut prev): (Vec<Vec<u16>>, Vec<Vec<u16>>) = (0..all).map(|k| self.beside_it(k)).map(|[b, a]| (vec![a as u16], vec![b as u16])).unzip();
        for (s, side) in self.sides.iter().enumerate() {
            let first = self.first(s);
            next[side.from].push(first as u16);
            prev[side.to].push((first + side.points.len() - 1) as u16);
        }
        // How many points come before each at most: the game measures the ways in this order, and points beside each other have the
        // same number. (As in all of the originals.)
        let mut order = vec![0; all];
        while {
            let mut more = false;
            for k in 0..all {
                for &to in &next[k] {
                    let to = to as usize;
                    if to != 0 && order[to] <= order[k] {
                        order[to] = order[k] + 1;
                        more = true;
                    }
                }
            }
            more
        } {}
        let point = |k: usize| {
            let mut ids = [-1; 10];
            (ids[0], ids[1], ids[9]) = (order[k], k as i16, 0);
            // (The stretch into a side road has a number of its own, behind all points'.)
            if let Some(s) = self.sides.iter().position(|s| s.from == k) {
                ids[2] = (all + s) as i16;
            }
            SplinePoint { next: next[k].clone(), prev: prev[k].clone(), position: add(self.point(k).unwrap().at, up), normal: [0.0, 0.0, 1.0], handles: self.handles(k).map(|h| add(h, up)), ids }
        };
        debug_assert!(n <= all);
        Spline { unknown: BENT, segments: (all + self.sides.len()) as u32, points: (0..all).map(point).collect() }
    }

    /// A new point in the middle of the way from `k` to the next; its number.
    pub fn insert(&mut self, k: usize) -> Outcome<usize> {
        let a = self.point(k).ok_or("there is no such point")?;
        let next = self.beside_it(k)[1];
        let b = self.point(next).unwrap();
        let half = |x: f32, y: f32| (x + y) / 2.0;
        let ([_, out], [into, _]) = (self.handles(k), self.handles(next));
        let [before, after] = a.bed.halves();
        let at = std::array::from_fn(|j| (a.at[j] + 3.0 * out[j] + 3.0 * into[j] + b.at[j]) / 8.0);
        let new = Knot { at, width: half(a.width, b.width), lean: half(a.lean, b.lean), walls: std::array::from_fn(|s| half(a.walls[s], b.walls[s])), bed: after };
        self.point_mut(k).unwrap().bed = before;
        match self.beside(k) {
            Some((s, i)) => self.sides[s].points.insert(i + 1, new),
            None => {
                self.points.insert(k + 1, new);
                for s in &mut self.sides {
                    s.from += usize::from(s.from > k);
                    s.to += usize::from(s.to > k);
                }
            }
        }
        Ok(k + 1)
    }

    /// (A side road without points is gone too.)
    pub fn remove(&mut self, what: &[usize]) -> Outcome<()> {
        let n = self.points.len();
        let left: Vec<usize> = (0..n).filter(|k| !what.contains(k)).collect();
        if left.len() < FEWEST {
            return Err(format!("A round needs {FEWEST} points at least."));
        }
        let mut k = n;
        for s in &mut self.sides {
            s.points.retain(|_| {
                k += 1;
                !what.contains(&(k - 1))
            });
        }
        self.sides.retain(|s| !s.points.is_empty());
        for s in &mut self.sides {
            // (Where it leaves goes back to the point before, where it comes back on to the next.)
            let from = left.iter().rposition(|&k| k <= s.from).filter(|&k| k > 0);
            let to = left.iter().position(|&k| k >= s.to);
            let (Some(from), Some(to)) = (from, to) else { return Err("A side road needs a point of the round before it and one after it, besides the start.".into()) };
            (s.from, s.to) = (from, to);
        }
        let mut k = 0;
        self.points.retain(|_| {
            k += 1;
            !what.contains(&(k - 1))
        });
        self.check()
    }

    /// Whether the side roads are such as the game can have them.
    pub fn check(&self) -> Outcome<()> {
        let n = self.points.len();
        for (k, s) in self.sides.iter().enumerate() {
            if s.from == 0 || s.from >= s.to || s.to >= n || s.points.is_empty() {
                return Err(format!("A side road has to leave after the start and come back before it (from {} to {}).", s.from, s.to));
            }
            if self.sides[..k].iter().any(|o| o.from == s.from) {
                return Err("Only one side road can leave at a point.".into());
            }
            if self.sides[..k].iter().filter(|o| o.to == s.to).count() > 1 {
                return Err("No more than two side roads can come back at a point.".into());
            }
        }
        Ok(())
    }

    /// A side road from this point of the round, back at the fourth after it if there are as many; the number of its first point.
    pub fn branch(&mut self, k: usize) -> Outcome<usize> {
        let n = self.points.len();
        if k == 0 || k + 1 >= n {
            return Err("A side road can't leave at the start or at the last point before it.".into());
        }
        let to = (k + 4).min(n - 1);
        // Beside the round, on the side where there is more room.
        let apart = |p: &Knot| p.width / 2.0 + 260.0;
        let between: Vec<Knot> = if to == k + 1 {
            let mut r = self.clone();
            r.insert(k)?;
            vec![r.points[k + 1].clone()]
        } else {
            self.points[k + 1..to].to_vec()
        };
        let way = |i: usize| unit(sub(between.get(i + 1).unwrap_or(&self.points[to]).at, if i == 0 { self.points[k].at } else { between[i - 1].at }));
        let beside = |s: f32| -> Vec<Knot> {
            let moved = |(i, p): (usize, &Knot)| {
                let w = way(i);
                let by = times(unit([w[1], -w[0], 0.0]), s * apart(p));
                Knot { at: add(p.at, by).map(f32::round), width: (p.width * 0.8).round(), lean: 0.0, ..p.clone() }
            };
            between.iter().enumerate().map(moved).collect()
        };
        let room = |points: &[Knot]| {
            let far = |p: &Knot| self.all().map(|q| (q.at[0] - p.at[0]).hypot(q.at[1] - p.at[1])).fold(f32::MAX, f32::min);
            points.iter().map(far).fold(f32::MAX, f32::min)
        };
        let (left, right) = (beside(-1.0), beside(1.0));
        let points = if room(&left) > room(&right) { left } else { right };
        self.sides.push(Side { from: k, to, bed: Bed::default(), points });
        self.check()?;
        Ok(self.first(self.sides.len() - 1))
    }

    /// The race starts at this point from now on.
    pub fn start_at(&mut self, k: usize) -> Outcome<()> {
        let n = self.points.len();
        if k >= n || self.sides.iter().any(|s| (s.from..=s.to).contains(&k)) {
            return Err("The start can't be beside a side road.".into());
        }
        self.points.rotate_left(k);
        for s in &mut self.sides {
            (s.from, s.to) = ((s.from + n - k) % n, (s.to + n - k) % n);
        }
        Ok(())
    }

    /// The same way, driven the other way round.
    pub fn turn_round(&mut self) {
        // (What holds from a point to the next belongs to the other of the two then.)
        let beds: Vec<Bed> = self.points.iter().map(|p| p.bed.turned()).collect();
        let n = self.points.len();
        self.points[1..].reverse();
        for (k, p) in self.points.iter_mut().enumerate() {
            p.walls.reverse();
            p.lean = -p.lean;
            p.bed = beds[n - 1 - k].clone();
        }
        for s in &mut self.sides {
            (s.from, s.to) = (n - s.to, n - s.from);
            let mut beds = s.points.iter().rev().map(|p| p.bed.turned()).chain([s.bed.turned()]).collect::<Vec<_>>().into_iter();
            s.bed = beds.next().unwrap();
            s.points.reverse();
            for (p, bed) in s.points.iter_mut().zip(beds) {
                p.walls.reverse();
                (p.lean, p.bed) = (-p.lean, bed);
            }
        }
    }

    /// Every point leans as its bend wants it: the sharper, the more.
    pub fn lean_into_bends(&mut self) {
        let lean: Vec<f32> = (0..self.count())
            .map(|k| {
                let [before, after] = self.beside_it(k);
                let [a, b, c] = [before, k, after].map(|k| self.point(k).unwrap().at);
                let (u, v) = (sub(b, a), sub(c, b));
                let turn = (u[0] * v[1] - u[1] * v[0]).atan2(u[0] * v[0] + u[1] * v[1]);
                // Half a radian on 700 units is a good bend.
                (-turn / ((length(u) + length(v)) / 2.0).max(1.0) * 700.0 * 28.0).clamp(-MOST_LEAN, MOST_LEAN).round()
            })
            .collect();
        self.all_mut().zip(lean).for_each(|(p, l)| p.lean = l);
    }

    pub fn text(&self) -> String {
        let mut t = format!(
            "{{\n  \"version\": 1,\n  \"name\": {},\n  \"place\": {},\n  \"sky\": {},\n  \"hills\": {:?},\n  \"textures\": {{\n",
            Value::from(self.name.as_str()),
            self.place,
            self.sky,
            self.hills
        );
        for (role, c) in ROLES.iter().zip(&self.coats) {
            let end = if *role as usize + 1 < ROLES.len() { "," } else { "" };
            writeln!(t, "    \"{}\": {}{end}", role.name(), coat_text(c)).unwrap();
        }
        let points = |t: &mut String, all: &[Knot], indent: &str| {
            for (k, p) in all.iter().enumerate() {
                let end = if k + 1 < all.len() { "," } else { "" };
                writeln!(t, "{indent}{{\"at\": {:?}, \"width\": {:?}, \"lean\": {:?}, \"walls\": {:?}, {}}}{end}", p.at, p.width, p.lean, p.walls, bed_text(&p.bed)).unwrap();
            }
        };
        t += "  },\n";
        if let Some(a) = &self.air {
            writeln!(t, "  \"air\": {},", air_text(a)).unwrap();
        }
        t += "  \"points\": [\n";
        points(&mut t, &self.points, "    ");
        t += "  ]";
        if !self.sides.is_empty() {
            t += ",\n  \"side_roads\": [\n";
            for (k, s) in self.sides.iter().enumerate() {
                writeln!(t, "    {{\"from\": {}, \"to\": {}, {}, \"points\": [", s.from, s.to, bed_text(&s.bed)).unwrap();
                points(&mut t, &s.points, "      ");
                t += if k + 1 < self.sides.len() { "    ]},\n" } else { "    ]}\n" };
            }
            t += "  ]";
        }
        if !self.things.is_empty() {
            t += ",\n  \"scenery\": [\n";
            for (k, s) in self.things.iter().enumerate() {
                let end = if k + 1 < self.things.len() { "," } else { "" };
                let source = match &s.source {
                    Source::Original { track, middle, size } => format!("\"track\": {track}, \"there\": {middle:?}, \"large\": {size:?}"),
                    Source::File(name) => format!("\"file\": {}", Value::from(name.as_str())),
                    Source::Planet(native) => format!("\"of_planet\": \"{}\"", native.info().key),
                };
                writeln!(t, "    {{{source}, \"at\": {:?}, \"up\": {:?}, \"turn\": {:?}, \"size\": {:?}, \"solid\": {}{}}}{end}", s.at, s.up, s.turn, s.size, s.solid, moves_text(s)).unwrap();
            }
            t += "  ]";
        }
        t + "\n}\n"
    }

    pub fn of(text: &str) -> Outcome<Recipe> {
        let v: Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
        if v["version"] != 1 {
            return Err("it isn't a track of version 1".into());
        }
        let mut coats = [Named::new(0, 0); 4];
        for role in ROLES {
            coats[role as usize] = coat_of(&v["textures"][role.name()])?;
        }
        let point = |p: &Value| {
            Ok(Knot { at: row(p, "at")?, width: number(p, "width")?, lean: number(p, "lean")?, walls: row(p, "walls")?, bed: bed_of(p)? })
        };
        let row_of = |v: &Value| v["points"].as_array().into_iter().flatten().enumerate().map(|(k, p)| point(p).map_err(|e: String| format!("point {k}: {e}"))).collect::<Outcome<Vec<_>>>();
        let points = row_of(&v)?;
        if points.len() < FEWEST {
            return Err(format!("it has fewer than {FEWEST} points"));
        }
        let name = v["name"].as_str().ok_or("it has no name")?.to_string();
        let side = |s: &Value| Ok(Side { from: whole(s, "from")? as usize, to: whole(s, "to")? as usize, bed: bed_of(s)?, points: row_of(s)? });
        let sides = v["side_roads"].as_array().into_iter().flatten().enumerate().map(|(k, s)| side(s).map_err(|e: String| format!("side road {k}: {e}"))).collect::<Outcome<Vec<_>>>()?;
        let thing = |s: &Value| {
            let source = match (s["file"].as_str(), s["of_planet"].as_str()) {
                (Some(name), _) => Source::File(name.into()),
                (_, Some(key)) => Source::Planet(native::ALL.iter().find(|i| i.key == key).ok_or_else(|| format!("no planet has a {key}"))?.what),
                _ => Source::Original { track: whole(s, "track")? as usize, middle: row(s, "there")?, size: row(s, "large")? },
            };
            let solid = s["solid"].as_bool().ok_or("\"solid\" is neither true nor false")?;
            let (happens, still) = (happens_of(s)?, said(s, "still")?);
            let motion = motion_of(&s["moves"])?;
            Ok(Thing { source, at: row(s, "at")?, up: number(s, "up")?, turn: number(s, "turn")?, size: number(s, "size")?, solid, happens, still, motion })
        };
        let things = v["scenery"].as_array().into_iter().flatten().enumerate().map(|(k, s)| thing(s).map_err(|e: String| format!("scenery {k}: {e}"))).collect::<Outcome<Vec<_>>>()?;
        let r = Recipe { name, place: whole(&v, "place")? as usize, sky: whole(&v, "sky")? as usize, coats, hills: number(&v, "hills")?, air: air_of(&v["air"])?, points, sides, things };
        r.check()?;
        Ok(r)
    }
}

fn number(v: &Value, name: &str) -> Outcome<f32> {
    v[name].as_f64().map(|n| n as f32).filter(|n| n.is_finite()).ok_or_else(|| format!("\"{name}\" isn't a number"))
}

fn whole(v: &Value, name: &str) -> Outcome<u64> {
    v[name].as_u64().ok_or_else(|| format!("\"{name}\" isn't a whole number"))
}

/// Yes or no; no if nothing is said.
fn said(v: &Value, name: &str) -> Outcome<bool> {
    if v[name].is_null() { Ok(false) } else { v[name].as_bool().ok_or_else(|| format!("\"{name}\" is neither true nor false")) }
}

fn row<const N: usize>(v: &Value, name: &str) -> Outcome<[f32; N]> {
    let all: Vec<f32> = v[name].as_array().into_iter().flatten().filter_map(Value::as_f64).map(|n| n as f32).filter(|n| n.is_finite()).collect();
    all.try_into().map_err(|_| format!("\"{name}\" isn't {N} numbers"))
}

fn colour(v: &Value, name: &str) -> Outcome<[u8; 3]> {
    let all: Vec<u8> = v[name].as_array().into_iter().flatten().filter_map(Value::as_u64).filter_map(|n| n.try_into().ok()).collect();
    all.try_into().map_err(|_| format!("\"{name}\" isn't three numbers from 0 to 255"))
}

/// (What isn't said is as in the tracks written before there was such a thing.)
fn coat_text(c: &Named) -> String {
    let runs = if c.runs == [0.0; 2] { String::new() } else { format!(", \"runs\": {:?}", c.runs) };
    let turns = if c.turns == 0 { String::new() } else { format!(", \"quarter_turns\": {}", c.turns) };
    format!("{{\"track\": {}, \"texture\": {}, \"size\": {:?}{runs}{turns}}}", c.track, c.texture, c.size)
}

fn coat_of(v: &Value) -> Outcome<Named> {
    let runs = if v["runs"].is_null() { [0.0; 2] } else { row(v, "runs")? };
    Ok(Named { track: whole(v, "track")? as usize, texture: whole(v, "texture")? as u32, size: number(v, "size")?, runs: runs.map(|r| r.clamp(-FASTEST, FASTEST)), turns: if v["quarter_turns"].is_null() { 0 } else { (whole(v, "quarter_turns")? % 4) as u8 } })
}

fn moves_text(t: &Thing) -> String {
    let mut out = String::new();
    if let Some(h) = &t.happens {
        write!(out, ", \"happens\": \"{}\", \"lap\": {}", Event::ALL.iter().find(|e| e.0 == h.what).unwrap().1, h.lap).unwrap();
    }
    if t.still {
        out += ", \"still\": true";
    }
    if let Some(m) = &t.motion {
        let about = About::ALL.iter().find(|a| a.0 == m.about).unwrap().1;
        write!(out, ", \"moves\": {{\"turns\": {:?}, \"about\": \"{about}\", \"goes\": {:?}, \"seconds\": {:?}}}", m.turns, m.goes, m.seconds).unwrap();
    }
    out
}

fn happens_of(v: &Value) -> Outcome<Option<Happens>> {
    if v["happens"].is_null() {
        return Ok(None);
    }
    let what = Event::ALL.iter().find(|e| v["happens"].as_str() == Some(e.1)).ok_or("\"happens\" is nothing that can happen")?.0;
    Ok(Some(Happens { what, lap: (whole(v, "lap")?.min(3) as u8).max(what.first()) }))
}

fn motion_of(v: &Value) -> Outcome<Option<Motion>> {
    if v.is_null() {
        return Ok(None);
    }
    let about = About::ALL.iter().find(|a| v["about"].as_str() == Some(a.1)).ok_or("\"about\" is neither upright, across nor ahead")?.0;
    Ok(Some(Motion { turns: number(v, "turns")?.clamp(-QUICKEST, QUICKEST), about, goes: row(v, "goes")?, seconds: number(v, "seconds")?.clamp(TAKES[0], TAKES[1]) }))
}

fn ground_text(bits: u32) -> String {
    format!("\"ground\": {:?}", ground::names(bits).iter().map(|k| k.name).collect::<Vec<_>>())
}

fn ground_of(v: &Value) -> Outcome<u32> {
    let mut ground = 0;
    for name in v["ground"].as_array().into_iter().flatten() {
        let kind = ground::KINDS.iter().find(|k| name.as_str() == Some(k.name)).ok_or_else(|| format!("{name} is no kind of ground"))?;
        ground |= 1 << kind.bit;
    }
    Ok(ground)
}

fn bed_text(b: &Bed) -> String {
    let mut t = ground_text(b.ground);
    if !b.strips.is_empty() {
        let strip = |s: &Strip| {
            let coat = s.coat.as_ref().map_or(String::new(), |c| format!(", \"texture\": {}", coat_text(c)));
            format!("{{\"across\": {:?}, \"along\": {:?}, {}{coat}{}}}", s.across, s.along, ground_text(s.ground), if s.bare { ", \"bare\": true" } else { "" })
        };
        write!(t, ", \"strips\": [{}]", b.strips.iter().map(strip).collect::<Vec<_>>().join(", ")).unwrap();
    }
    if b.roof > 0.0 {
        write!(t, ", \"roof\": {:?}", b.roof).unwrap();
    }
    if b.flies {
        t += ", \"flies\": true";
    }
    if let Some(a) = &b.air {
        write!(t, ", \"air\": {}", air_text(a)).unwrap();
    }
    if b.falls {
        t += ", \"falls\": true";
    }
    let coats: Vec<String> = ROLES.iter().zip(&b.coats).filter_map(|(role, c)| Some(format!("\"{}\": {}", role.name(), coat_text(c.as_ref()?)))).collect();
    if let Some(c) = b.tint {
        write!(t, ", \"tint\": {c:?}").unwrap();
    }
    if !coats.is_empty() {
        write!(t, ", \"textures\": {{{}}}", coats.join(", ")).unwrap();
    }
    t
}

fn bed_of(v: &Value) -> Outcome<Bed> {
    let strip = |s: &Value| {
        let coat = if s["texture"].is_null() { None } else { Some(coat_of(&s["texture"])?) };
        let mut strip = Strip { across: row(s, "across")?, along: row(s, "along")?, ground: ground_of(s)?, coat, bare: said(s, "bare")? };
        strip.tidy();
        Ok(strip)
    };
    let strips = v["strips"].as_array().into_iter().flatten().map(strip).collect::<Outcome<Vec<_>>>()?;
    let roof = if v["roof"].is_null() { 0.0 } else { number(v, "roof")?.clamp(ROOF[0], ROOF[1]) };
    let tint = if v["tint"].is_null() { None } else { Some(row::<3>(v, "tint")?.map(|c| c.clamp(0.0, TINT[1]))) };
    let mut coats = [None; 3];
    for (role, coat) in ROLES.iter().zip(&mut coats) {
        let c = &v["textures"][role.name()];
        *coat = if c.is_null() { None } else { Some(coat_of(c)?) };
    }
    Ok(Bed { ground: ground_of(v)?, strips, roof, flies: said(v, "flies")?, air: air_of(&v["air"])?, falls: said(v, "falls")?, coats, tint })
}

fn air_text(a: &Air) -> String {
    let fog = a.fog.map_or(String::new(), |c| format!("\"fog\": {c:?}, "));
    format!("{{{fog}\"far\": {:?}, \"light\": {:?}, \"shade\": {:?}, \"echo\": {}}}", a.far, a.light, a.shade, a.echo)
}

fn air_of(v: &Value) -> Outcome<Option<Air>> {
    if v.is_null() {
        return Ok(None);
    }
    let fog = if v["fog"].is_null() { None } else { Some(colour(v, "fog")?) };
    let echo = v["echo"].as_bool().ok_or("\"echo\" is neither true nor false")?;
    Ok(Some(Air { fog, far: number(v, "far")?.clamp(FAR[0], FAR[1]), light: colour(v, "light")?, shade: colour(v, "shade")?, echo }))
}

/// The first word of a path whose stretches are bent by handles (its upper half is 1; NOTES.md, "Splines").
pub const BENT: u32 = 0x1_0000;

pub const MOST_LEAN: f32 = 30.0;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kept_and_read_again() {
        let mut r = Recipe::new("A \"round\"", 0, 3, [1, 2, 3, 4]);
        r.points[2].bed.ground = 1 << 2 | 1 << 5;
        let lava = Strip { across: [-0.5, 0.25], along: [0.0, 0.75], ground: 1 << 13, coat: Some(Named { runs: [0.0, -1.5], ..Named::new(15, 7) }), bare: false };
        let air = Air { fog: Some([1, 2, 255]), far: 1500.0, light: [9, 8, 7], shade: [0; 3], echo: true };
        r.points[4].bed = Bed { ground: 0, strips: vec![lava.clone(), Strip { coat: None, bare: true, ..lava }], roof: 90.0, flies: true, air: Some(air.clone()), falls: true, coats: [Some(Named::new(7, 5)), None, Some(Named { size: 2.0, runs: [0.25, 1.0], turns: 3, ..Named::new(0, 9) })], tint: Some([1.0, 0.25, 0.0]) };
        r.air = Some(Air { fog: None, echo: false, ..air });
        r.coats[3].runs = [0.5, 0.0];
        r.points[3].at = [0.1, -1.0e-7, 12345.678];
        let rock = Thing { source: Source::Original { track: 3, middle: [1.5, 2.0, -3.0], size: [40.0, 50.0, 60.0] }, at: [100.0, -20.5], up: -4.0, turn: 90.0, size: 1.25, solid: true, happens: Some(Happens { what: Event::Topples, lap: 3 }), still: true, motion: Some(Motion { turns: -45.5, about: About::Across, goes: [0.0, 100.0, 2.5], seconds: 7.0 }) };
        r.things = vec![rock.clone(), Thing { source: Source::File("my \"rock\".glb".into()), solid: false, happens: None, still: false, motion: None, ..rock.clone() }, Thing { source: Source::Planet(Native::Balloon), ..rock }];
        assert_eq!(Recipe::of(&r.text()).unwrap(), r);
        assert!(Recipe::of(&r.text().replace("\"Fast\"", "\"Vast\"")).unwrap_err().contains("point 2"));
        assert!(Recipe::of("{}").is_err());
    }

    #[test]
    fn points_come_and_go() {
        let mut r = Recipe::new("round", 0, 0, [0; 4]);
        let path = r.path();
        let middle = crate::scene::along(&path, 3, 4, 0.5);
        assert_eq!(r.insert(3), Ok(4));
        assert!(length(sub(add(r.points[4].at, [0.0, 0.0, ABOVE]), middle)) < 0.01, "the new point isn't on the way");
        r.remove(&[4]).unwrap();
        assert_eq!(r.path(), path);
        let n = r.points.len();
        assert_eq!(r.insert(n - 1), Ok(n));
        assert!(r.remove(&(0..n - 2).collect::<Vec<_>>()).is_err());
        let mut twice = r.clone();
        twice.turn_round();
        assert_ne!(twice, r);
        assert_eq!(twice.points[0].at, r.points[0].at);
        twice.turn_round();
        assert_eq!(twice, r);
    }

    /// Strips stay where they are on the road when a point comes between, and when the track is turned round.
    #[test]
    fn strips() {
        let mut r = Recipe::new("round", 0, 0, [0; 4]);
        let strip = |a: f32, b: f32| Strip { across: [-1.0, 0.5], along: [a, b], ground: 4, coat: Some(Named { runs: [1.0, 0.0], ..Named::new(0, 1) }), bare: false };
        r.points[3].bed.strips = vec![strip(0.0, 1.0), strip(0.25, 0.5), strip(0.4, 0.75)];
        r.points[3].bed.roof = 80.0;
        r.points[3].bed.coats[1] = Some(Named { runs: [2.0, 0.0], ..Named::new(1, 6) });
        let was = r.clone();
        r.insert(3).unwrap();
        assert_eq!(r.points[4].bed.coats, was.points[3].bed.coats);
        let along = |r: &Recipe, k: usize| r.points[k].bed.strips.iter().map(|s| s.along).collect::<Vec<_>>();
        assert_eq!((along(&r, 3), along(&r, 4)), (vec![[0.0, 1.0], [0.5, 1.0], [0.8, 1.0]], vec![[0.0, 1.0], [0.0, 0.5]]));
        assert_eq!([3, 4].map(|k| r.points[k].bed.roof), [80.0; 2]);

        let mut r = was.clone();
        r.turn_round();
        let k = r.points.len() - 4;
        assert_eq!(along(&r, k), [[0.0, 1.0], [0.5, 0.75], [0.25, 0.6]]);
        assert_eq!((r.points[k].bed.strips[0].across, r.points[k].bed.strips[0].coat.unwrap().runs), ([-0.5, 1.0], [-1.0, 0.0]));
        assert_eq!(r.points[k].bed.coats[1].unwrap().runs, [-2.0, 0.0]);

        let mut odd = Strip { across: [3.0, 0.999], along: [0.5, 0.5], ..strip(0.0, 1.0) };
        odd.tidy();
        assert!(odd.across[0] >= -1.0 && odd.across[1] <= 1.0 && odd.across[1] - odd.across[0] > 0.01 && odd.along[1] - odd.along[0] > 0.01, "{odd:?}");
    }

    /// Side roads go along with whatever happens to the round.
    #[test]
    fn side_roads() {
        let mut r = Recipe::new("round", 0, 0, [0; 4]);
        let n = r.points.len();
        assert!(r.branch(0).is_err() && r.clone().branch(n - 1).is_err());
        assert_eq!(r.branch(2), Ok(n));
        assert!(r.clone().branch(2).is_err());
        assert_eq!(r.branch(n - 2), Ok(n + 3));
        assert_eq!((r.sides[0].from, r.sides[0].to, r.sides[1].from, r.sides[1].to, r.count()), (2, 6, n - 2, n - 1, n + 4));
        (r.sides[0].bed.ground, r.sides[0].points[1].bed.ground) = (4, 8);
        assert_eq!(Recipe::of(&r.text()).unwrap(), r);

        // The numbers in the path: as the originals have them.
        let p = r.path();
        assert_eq!((p.segments as usize, p.points.len()), (n + 6, n + 4));
        assert_eq!((p.points[2].next.clone(), p.points[6].prev.clone()), (vec![3, n as u16], vec![5, n as u16 + 2]));
        assert_eq!((p.points[2].ids[2], p.points[n - 2].ids[2], p.points[3].ids[2]), (n as i16 + 4, n as i16 + 5, -1));
        // (As many points beside as on it: the same numbers. One beside nothing: what comes after it goes up.)
        assert_eq!((3..6).chain(n..n + 3).map(|k| p.points[k].ids[0]).collect::<Vec<_>>(), [3, 4, 5, 3, 4, 5]);
        assert_eq!([n - 2, n + 3, n - 1].map(|k| p.points[k].ids[0] as usize), [n - 2, n - 1, n]);

        let mut twice = r.clone();
        twice.turn_round();
        assert_eq!((twice.sides[0].from, twice.sides[0].to), (n - 6, n - 2));
        twice.check().unwrap();
        twice.turn_round();
        assert_eq!(twice, r);

        // A point more before it, one in it.
        let at = r.points[6].at;
        assert_eq!(r.insert(1), Ok(2));
        assert_eq!((r.sides[0].from, r.sides[0].to, r.points[r.sides[0].to].at), (3, 7, at));
        assert_eq!(r.insert(n + 1), Ok(n + 2));
        assert_eq!((r.sides[0].points.len(), r.count()), (4, n + 6));
        assert!(r.clone().start_at(4).is_err() && r.clone().start_at(3).is_err() && r.clone().start_at(7).is_err());
        let mut later = r.clone();
        later.start_at(9).unwrap();
        assert_eq!(later.points[later.sides[0].to].at, at);

        // Where it leaves is deleted: from the point before then. Its own points deleted: gone.
        r.remove(&[3]).unwrap();
        assert_eq!((r.sides[0].from, r.sides[0].to), (2, 6));
        let first = r.first(0);
        r.remove(&(first..first + 4).collect::<Vec<_>>()).unwrap();
        assert_eq!(r.sides.len(), 1);
    }

    /// The path is what the originals' are: a closed row, every point with its own number.
    #[test]
    fn the_path() {
        let p = Recipe::new("round", 0, 0, [0; 4]).path();
        for (k, q) in p.points.iter().enumerate() {
            let next = &p.points[q.next[0] as usize];
            assert_eq!((next.prev[0], q.ids[0], q.ids[1], q.ids[2]), (k as u16, k as i16, k as i16, -1));
        }
        assert_eq!(assets::folder::spline_of(&assets::folder::spline_text(&p, &[])).unwrap(), p);
    }
}
