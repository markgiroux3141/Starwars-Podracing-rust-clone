//! A track of one's own that begins as the way of an original: where its path goes, and what the road below it is like, measured on
//! its ground. (Nothing of its model is taken over: the road is made anew, as of any other recipe.)

use std::collections::HashMap;

use assets::track::Track;
use assets::Spline;

use crate::bake::{bake, Fault, Shelf, BELOW};
use crate::game::Game;
use crate::maths::{add, bounds, cross, length, sub, times, unit, V3};
use crate::recipe::{bent, Air, Bed, Knot, Outcome, Recipe, Side, ABOVE, FAR, FEWEST, GROUNDS, MOST_LEAN, ROOF};
use crate::scene::{along, height, Scene, Triangle};

/// So far to a side it is looked for the road's edge: open ground gets a road twice as wide.
const WIDEST: f32 = 130.0;
const NARROWEST: f32 = 80.0;
/// The ground ends where it goes up or down more than so much on 10.
const STEP: f32 = 8.0;
/// Of two points nearer to each other only one is taken over.
const NEAR: f32 = 160.0;
/// The new way may be so far from the old one, half-way between two points.
const STRAYS: f32 = 60.0;
/// A side road's points are at least so far from the round's edge.
const APART: f32 = 60.0;
/// Farther above the ground the path is in the air: over a gap, or where one flies.
const IN_THE_AIR: f32 = 60.0;
/// And as far below it at most (some paths dip into a hill).
const UNDER_IT: f32 = 50.0;
/// What is higher over the road is no tunnel's roof: a hall's, or a dome's far above.
const HALL: f32 = 230.0;
/// Looked at so many places of each stretch.
const LOOKS: usize = 9;
/// A tube one flies in without weight is as wide.
const TUBE: f32 = 200.0;
/// As wide as the road has to be where the racers wait.
const GRID: f32 = 140.0;
/// Those of [`GROUNDS`] that only mean something where the original has them: shiny, lava, a fall, "a pod isn't put back here".
const NOT_TAKEN: [u32; 4] = [12, 13, 14, 16];

struct Follow<'a> {
    track: &'a Track,
    path: &'a Spline,
    scene: Scene,
    /// The triangles of the ground, and those that are seen, by the squares of the map they reach into.
    solid: Squares,
    seen: Squares,
}

type Squares = HashMap<[i32; 2], Vec<u32>>;

/// As long as a square's side.
const SQUARE: f32 = 250.0;

fn square(x: f32, y: f32) -> [i32; 2] {
    [x, y].map(|v| (v / SQUARE).floor() as i32)
}

fn squares<'a>(all: impl Iterator<Item = (usize, &'a Triangle)>) -> Squares {
    let mut out = Squares::new();
    for (k, t) in all {
        let Some((low, high)) = bounds(t.places) else { continue };
        let (from, to) = (square(low[0], low[1]), square(high[0], high[1]));
        for i in from[0]..=to[0] {
            for j in from[1]..=to[1] {
                out.entry([i, j]).or_default().push(k as u32);
            }
        }
    }
    out
}

/// The road at one place of the path.
struct Look {
    /// The middle of the road.
    at: V3,
    width: f32,
    lean: f32,
    kinds: u32,
    /// How high something is above it.
    over: Option<f32>,
}

impl Follow<'_> {
    /// The points from the first round to it again, always straight on; and the ways that leave it: from where, their points, where to.
    fn ways(&self) -> (Vec<usize>, Vec<(usize, Vec<usize>, usize)>) {
        let on = |k: usize| self.path.points[k].next.first().map(|&n| n as usize);
        let mut round = vec![0];
        while let Some(k) = on(*round.last().unwrap()).filter(|&k| k != 0 && round.len() < self.path.points.len()) {
            round.push(k);
        }
        let mut sides = vec![];
        for (from, &k) in round.iter().enumerate() {
            for &first in self.path.points[k].next.iter().skip(1) {
                let (mut way, mut at) = (vec![], Some(first as usize));
                while let Some(k) = at.filter(|k| !round.contains(k) && way.len() < self.path.points.len()) {
                    way.push(k);
                    at = on(k);
                }
                if let Some(to) = at.and_then(|k| round.iter().position(|&r| r == k)) {
                    sides.push((from, way, to));
                }
            }
        }
        (round, sides)
    }

    /// The heights of those triangles at a place.
    fn heights<'a>(&self, of: &'a [Triangle], by: &'a Squares, p: V3) -> impl Iterator<Item = (&'a Triangle, f32)> {
        by.get(&square(p[0], p[1])).into_iter().flatten().filter_map(move |&k| Some((&of[k as usize], height(&of[k as usize], p)?)))
    }

    /// A place on a way: 2.5 is half-way from its third point to its fourth.
    fn place(&self, way: &[usize], x: f32) -> V3 {
        let k = (x.max(0.0) as usize).min(way.len() - 2);
        along(self.path, way[k], way[k + 1], (x - k as f32).clamp(0.0, 1.0))
    }

    fn look(&self, way: &[usize], x: f32) -> Look {
        let p = self.place(way, x);
        let ahead = sub(self.place(way, x + 0.05), self.place(way, x - 0.05));
        let right = unit(cross(ahead, [0.0, 0.0, 1.0]));
        let ground = |x: f32| {
            let all = self.heights(&self.scene.solid, &self.solid, add(p, times(right, x)));
            all.filter(|g| (p[2] - IN_THE_AIR..p[2] + UNDER_IT).contains(&g.1)).max_by(|a, b| a.1.total_cmp(&b.1))
        };
        let over = |z: f32| self.heights(&self.scene.seen, &self.seen, p).map(|h| h.1).filter(|&h| h > p[2].max(z) + 20.0).min_by(f32::total_cmp).map(|o| o - z);
        let Some((on, z)) = ground(0.0) else {
            let z = p[2] - ABOVE;
            return Look { at: [p[0], p[1], z], width: 0.0, lean: 0.0, kinds: 0, over: over(z) };
        };
        let edge = |s: f32| {
            let (mut x, mut last) = (0.0, z);
            while let Some((_, next)) = ground(s * (x + 10.0)).filter(|g| x < WIDEST && (g.1 - last).abs() <= STEP) {
                (x, last) = (x + 10.0, next);
            }
            x
        };
        let (l, r) = (edge(-1.0), edge(1.0));
        let middle = (r - l) / 2.0;
        // (Across the inner half of it: what goes up at its edges is no lean.)
        let far = ((l + r) / 4.0).max(5.0);
        let [a, m, b] = [middle - far, middle, middle + far].map(|x| ground(x).map_or(z, |g| g.1));
        let kinds = self.track.mesh(self.scene.pieces[on.piece as usize].mesh).and_then(|m| m.surface).and_then(|s| self.track.surface(s)).map_or(0, |s| s.kinds());
        let at = add(p, times(right, middle));
        Look { at: [at[0], at[1], m], width: l + r, lean: ((a - b) / (2.0 * far)).atan().to_degrees(), kinds, over: over(z) }
    }

    /// The road at a place: of what is there and a little before and behind it, the middle one each time.
    fn knot(&self, way: &[usize], x: f32) -> Knot {
        // (The round goes on behind its end.)
        let before = if x < 0.15 && way[0] == way[way.len() - 1] { x - 0.15 + (way.len() - 1) as f32 } else { x - 0.15 };
        let looks = [before, x, x + 0.15].map(|x| self.look(way, x));
        let here = &looks[1];
        let middle = |what: fn(&Look) -> f32| {
            let mut all = looks.each_ref().map(what);
            all.sort_by(f32::total_cmp);
            all[1]
        };
        // (Over a gap there is nothing to measure.)
        let width = if here.width > 0.0 { middle(|l| l.width).clamp(NARROWEST, 2.0 * WIDEST) } else { 180.0 };
        Knot { at: here.at.map(f32::round), width: width.round(), lean: middle(|l| l.lean).clamp(-MOST_LEAN, MOST_LEAN).round(), walls: [36.0; 2], bed: Bed::default() }
    }

    /// What holds from one place to another.
    fn bed(&self, way: &[usize], from: f32, to: f32) -> Bed {
        let looks: Vec<Look> = (0..LOOKS).map(|i| self.look(way, from + (to - from) * (i as f32 + 0.5) / LOOKS as f32)).collect();
        let most = |n: usize| 2 * n > looks.len();
        let ground = GROUNDS.iter().filter(|b| !NOT_TAKEN.contains(b) && most(looks.iter().filter(|l| l.kinds >> **b & 1 != 0).count())).fold(0, |all, b| all | 1 << b);
        let mut over: Vec<f32> = looks.iter().filter_map(|l| l.over).filter(|&o| o < HALL).collect();
        over.sort_by(f32::total_cmp);
        let roof = if 5 * over.len() > 4 * looks.len() { over[over.len() / 2].max(ROOF[0]).round() } else { 0.0 };
        Bed { ground, roof, ..Bed::default() }
    }

    /// The places of a way that get a point: the first and the last of its own, and between them those far enough from the last one;
    /// and more where the way would go elsewhere without them.
    fn taken(&self, way: &[usize], needed: impl Fn(usize) -> bool) -> Vec<f32> {
        let far = |a: usize, b: usize| length(sub(self.path.points[way[a]].position, self.path.points[way[b]].position));
        let last = way.len() - 1;
        let mut out = vec![0];
        for i in 1..last {
            while needed(i) && out.len() > 1 && !needed(*out.last().unwrap()) && far(i, *out.last().unwrap()) < NEAR {
                out.pop();
            }
            if needed(i) || far(i, *out.last().unwrap()) >= NEAR && far(i, last) >= NEAR {
                out.push(i);
            }
        }
        out.push(last);
        let mut out: Vec<f32> = out.into_iter().map(|i| i as f32).collect();
        for _ in 0..3 {
            let at: Vec<V3> = out.iter().map(|&x| self.place(way, x)).collect();
            let round = way[0] == way[last];
            let near = |k: isize| match k {
                -1 if round => at[at.len() - 2],
                k if round && k as usize == at.len() => at[1],
                k => at[k.clamp(0, at.len() as isize - 1) as usize],
            };
            let handles: Vec<[V3; 2]> = (0..at.len() as isize).map(|k| bent(near(k - 1), near(k), near(k + 1))).collect();
            let strays = |k: usize| {
                let half = add(times(add(at[k], at[k + 1]), 0.125), times(add(handles[k][1], handles[k + 1][0]), 0.375));
                length(sub(at[k + 1], at[k])) > 2.0 * NEAR && length(sub(half, self.place(way, (out[k] + out[k + 1]) / 2.0))) > STRAYS
            };
            let more: Vec<f32> = (0..out.len() - 1).filter(|&k| strays(k)).map(|k| (out[k] + out[k + 1]) / 2.0).collect();
            if more.is_empty() {
                break;
            }
            out.extend(more);
            out.sort_by(f32::total_cmp);
        }
        out
    }

    /// Where one flies: from the ground that says so to that which ends it.
    fn flights(&self, way: &[usize]) -> Vec<[f32; 2]> {
        let mut out: Vec<[f32; 2]> = vec![];
        let mut on = None;
        for i in 0..(way.len() - 1) * LOOKS {
            let x = i as f32 / LOOKS as f32;
            match (on, self.look(way, x).kinds & 3) {
                (None, k) if k & 1 != 0 => on = Some(x),
                (Some(from), 2) => {
                    out.push([from, x]);
                    on = None;
                }
                _ => {}
            }
        }
        out
    }
}

impl Recipe {
    /// A track along the way of the original `like`, with its looks.
    pub fn along(game: &Game, shelf: &mut Shelf, like: usize, name: &str, place: usize) -> Outcome<Recipe> {
        let (track, path) = game.original(like)?;
        let scene = Scene::new(&track, &path, game.places[like].course, game);
        let of = |t: &Triangle| &scene.pieces[t.piece as usize];
        let solid = squares(scene.solid.iter().enumerate().filter(|(_, t)| of(t).solid));
        let seen = squares(scene.seen.iter().enumerate().filter(|(_, t)| of(t).seen && !of(t).backdrop));
        let f = Follow { track: &track, path: &path, solid, seen, scene };
        let mut r = Recipe::new(name, place, like, shelf.coats(game, like)?.usual());
        let (mut round, mut sides) = f.ways();
        round.push(0);
        // Those a track of one's own can have.
        let mut left: Vec<(usize, usize)> = vec![];
        sides.retain(|&(from, ref way, to)| {
            let fits = from > 0 && from < to && !way.is_empty() && left.iter().all(|o| o.0 != from) && left.iter().filter(|o| o.1 == to).count() < 2;
            if fits {
                left.push((from, to));
            }
            fits
        });
        let taken = f.taken(&round, |i| sides.iter().any(|s| s.0 == i || s.2 == i));
        let flights = f.flights(&round);
        r.points = (taken.windows(2))
            .map(|w| {
                let (p, bed) = (f.knot(&round, w[0]), f.bed(&round, w[0], w[1]));
                if flights.iter().any(|[from, to]| *from < w[1] && w[0] < *to) {
                    let at = add(f.place(&round, w[0]), [0.0, 0.0, -ABOVE]).map(f32::round);
                    return Knot { at, width: TUBE, lean: 0.0, bed: Bed { roof: TUBE, flies: true, ..Bed::default() }, ..p };
                }
                Knot { bed, ..p }
            })
            .collect();
        for k in [0, r.points.len() - 1] {
            r.points[k].width = r.points[k].width.max(GRID);
        }
        // The middle of the road on each stretch.
        let middles: Vec<Vec<V3>> = taken.windows(2).map(|w| (0..10).map(|i| f.place(&round, w[0] + (w[1] - w[0]) * i as f32 / 10.0)).collect()).collect();
        for (from, way, to) in sides {
            let way: Vec<usize> = [round[from]].into_iter().chain(way).chain([round[to]]).collect();
            let mut its = f.taken(&way, |_| false);
            // (Beside the round it is one road with it: the fork is where they part. A point just outside the round's edge would make a
            // wedge of it that pods stick in.) The stretch of the round that a place is beside:
            let beside = |x: f32| {
                let p = f.knot(&way, x);
                let far = |k: usize| middles[k].iter().filter(|m| (m[2] - p.at[2]).abs() < IN_THE_AIR).map(|m| (m[0] - p.at[0]).hypot(m[1] - p.at[1])).fold(f32::MAX, f32::min);
                let k = (0..middles.len()).min_by(|&a, &b| far(a).total_cmp(&far(b)))?;
                (far(k) < (p.width + r.points[k].width) / 2.0 + APART).then_some(k)
            };
            let number = |i: usize| taken.iter().position(|&x| x == i as f32).unwrap();
            let (mut from, mut to) = (number(from), number(to));
            while let Some(k) = its.get(1).filter(|_| its.len() > 2).and_then(|&x| beside(x)) {
                from = from.max(k);
                its.remove(0);
            }
            while let Some(k) = Some(its.len() - 2).filter(|&i| i > 0).and_then(|i| beside(its[i])) {
                to = to.min(k + 1);
                its.pop();
            }
            let points = its.windows(2).skip(1).map(|w| Knot { bed: f.bed(&way, w[0], w[1]), ..f.knot(&way, w[0]) }).collect::<Vec<_>>();
            r.sides.push(Side { from, to, bed: f.bed(&way, its[0], its[1]), points });
            // (Forks that have come to one place now.)
            if r.check().is_err() {
                r.sides.pop();
            }
        }
        r.settled(game, shelf)
    }

    /// What can't be made of it is left out or made narrower, lower or less far to be seen, until nothing more of the kind is left.
    fn settled(mut self, game: &Game, shelf: &mut Shelf) -> Outcome<Recipe> {
        const TIMES: usize = 40;
        /// Then side roads that still lie in something are given up.
        const PATIENCE: usize = 24;
        /// Smaller by so much each time.
        const LESS: f32 = 0.85;
        let (mut lined_up, mut patient) = (false, true);
        for time in 0..TIMES {
            let b = bake(&self, game, shelf)?;
            let ways = self.ways();
            let was = self.clone();
            let narrower = |r: &mut Recipe, k: usize| {
                for k in ways.iter().flatten().filter(|s| s.of == k).flat_map(|s| [s.from, s.to]) {
                    let least = if k == 0 || k + 1 == r.points.len() { GRID } else { NARROWEST };
                    let p = r.point_mut(k).unwrap();
                    p.width = (p.width * LESS).round().max(least);
                }
            };
            // (Not where the race starts.)
            let moved = |r: &mut Recipe, k: usize, by: V3| {
                let mut both: Vec<usize> = ways.iter().flatten().filter(|s| s.of == k).flat_map(|s| [s.from, s.to]).filter(|&k| k > 0 && k + 1 != r.points.len()).collect();
                both.dedup();
                for k in both {
                    let p = r.point_mut(k).unwrap();
                    p.at = add(p.at, by).map(f32::round);
                }
            };
            let (mut gone, mut far): (Vec<usize>, Vec<usize>) = (vec![], vec![]);
            for p in &b.problems {
                match (p.fault, p.at) {
                    (Fault::NoTunnel, Some(k)) => ways.iter().flatten().filter(|s| s.of == k).for_each(|s| self.bed_mut(s).roof = 0.0),
                    (Fault::NeverApart(side), _) => gone.push(side),
                    (Fault::TooTight, Some(k)) => narrower(&mut self, k),
                    (Fault::Over { low, up, need, aside }, Some(high)) => {
                        let roofed = ways.iter().flatten().filter(|s| s.of == low).map(|s| self.bed(s).roof).fold(0.0, f32::max);
                        let before = self.clone();
                        if roofed - (need - up) >= ROOF[0] {
                            ways.iter().flatten().filter(|s| s.of == low).for_each(|s| self.bed_mut(s).roof = (roofed - (need - up)).floor());
                        } else {
                            narrower(&mut self, high);
                            narrower(&mut self, low);
                        }
                        let side = [high, low].iter().filter_map(|&k| self.beside(k)).map(|(side, _)| side).max();
                        match side {
                            // (Of two the later one.)
                            Some(side) if self == before || !patient => gone.push(side),
                            None if self == before => {
                                // (Half each, and a little more.)
                                let by = if up > BELOW { [0.0, 0.0, (need - up) / 2.0 + 2.0] } else { [aside[0] * 0.55, aside[1] * 0.55, 0.0] };
                                moved(&mut self, high, by);
                                moved(&mut self, low, by.map(|b| -b));
                            }
                            _ => {}
                        }
                    }
                    (Fault::Long, Some(k)) => far.push(k),
                    (Fault::Grid, _) if !lined_up => {
                        lined_up = true;
                        self.line_up();
                        break;
                    }
                    _ => {}
                }
            }
            // (Room is left for what is added by hand.)
            if b.gauges.iter().any(|g| g.name == "Picture" && g.used > 0.85 * g.room) {
                let air = match &self.air {
                    Some(a) => a.clone(),
                    None => shelf.weather(game, self.sky)?.air,
                };
                self.air = Some(Air { far: (air.far * LESS).max(FAR[0]).round(), ..air });
            }
            far.sort();
            for k in far.into_iter().rev() {
                self.insert(k)?;
            }
            let mut k = 0;
            self.sides.retain(|_| {
                k += 1;
                !gone.contains(&(k - 1))
            });
            if self == was && !patient {
                break;
            }
            patient &= self != was && time < PATIENCE;
        }
        Ok(self)
    }
    /// The way comes straight and level to the start, as far back as the racers wait.
    fn line_up(&mut self) {
        const BACK: f32 = 230.0;
        let [_, on] = self.handles(0);
        let start = self.points[0].at;
        let back = times(unit([start[0] - on[0], start[1] - on[1], 0.0]), BACK);
        let needed = self.sides.iter().map(|s| s.to).max().unwrap_or(0).max(FEWEST - 1);
        while self.points.len() - 1 > needed && length(sub(self.points[self.points.len() - 1].at, start)) < 2.0 * BACK {
            self.points.pop();
        }
        let Some(like) = self.points.last().cloned() else { return };
        self.points[0].lean = 0.0;
        self.points[0].width = self.points[0].width.max(2.0 * GRID - 100.0);
        self.points.push(Knot { at: add(start, back).map(f32::round), width: self.points[0].width, lean: 0.0, bed: Bed { roof: 0.0, flies: false, strips: vec![], ..like.bed }, ..like });
    }
}
