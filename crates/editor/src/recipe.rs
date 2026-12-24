//! A track of one's own as it is kept: a path of points and what goes with each, in `custom/tracks/<name>/track.json`. The files the
//! game reads are made of it ([`crate::bake`]) and can be made again at any time.

use std::fmt::Write;

use assets::{Spline, SplinePoint};
use serde_json::Value;

use crate::coats::ROLES;
use crate::ground;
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
    /// Kinds of ground, by bit ([`ground::KINDS`]).
    pub ground: u32,
}

/// A texture, by its number and a track that shows how it is used.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Named {
    pub track: usize,
    pub texture: u32,
    /// As many times as large as there.
    pub size: f32,
}

/// A side road: it leaves the round at one of its points and comes back at a later one. Never over the start.
#[derive(Clone, Debug, PartialEq)]
pub struct Side {
    pub from: usize,
    pub to: usize,
    /// Kinds of ground from the round to its first point.
    pub ground: u32,
    /// At least one.
    pub points: Vec<Knot>,
}

/// A part of a way: from a point to the next, by their numbers.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stretch {
    pub from: usize,
    pub to: usize,
    pub ground: u32,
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
}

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
    /// A round: the first follows the last. The race starts at the first.
    pub points: Vec<Knot>,
    /// Their points have the numbers after those of the round, one side road after the other.
    pub sides: Vec<Side>,
    pub things: Vec<Thing>,
}

/// The kinds of ground a stretch can have. (The others need more than ground: a flight, a fall, a place for the snow.)
pub const GROUNDS: [u32; 12] = [2, 3, 4, 5, 6, 7, 8, 9, 10, 13, 15, 17];

/// The race's path is this high above the road, as most of the originals'.
pub const ABOVE: f32 = 8.0;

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
        let points = ROUND.map(|(at, width, lean)| Knot { at, width, lean, walls: [36.0; 2], ground: 0 }).to_vec();
        Recipe { name: name.into(), place, sky, coats: usual.map(|texture| Named { track: sky, texture, size: 1.0 }), hills: 160.0, points, sides: vec![], things: vec![] }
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

    /// The point before and the one after, along its own way (of the round's points: along the round).
    fn beside_it(&self, k: usize) -> [usize; 2] {
        match self.beside(k) {
            None => [-1, 1].map(|d| self.step(k, d)),
            Some((s, i)) => {
                let side = &self.sides[s];
                [if i == 0 { side.from } else { k - 1 }, if i + 1 == side.points.len() { side.to } else { k + 1 }]
            }
        }
    }

    /// The round and the side roads, each as its stretches.
    pub fn ways(&self) -> Vec<Vec<Stretch>> {
        let n = self.points.len();
        let mut out = vec![(0..n).map(|k| Stretch { from: k, to: self.step(k, 1), ground: self.points[k].ground, of: k }).collect::<Vec<_>>()];
        for (s, side) in self.sides.iter().enumerate() {
            let first = self.first(s);
            let mut way = vec![Stretch { from: side.from, to: first, ground: side.ground, of: first }];
            way.extend(side.points.iter().enumerate().map(|(i, p)| Stretch { from: first + i, to: self.beside_it(first + i)[1], ground: p.ground, of: first + i }));
            out.push(way);
        }
        out
    }

    /// The two places that say how the way bends before and after a point: it goes through all points without a corner. (A side road
    /// leaves the round the way the round goes on there: a point has only one bend.)
    pub fn handles(&self, k: usize) -> [V3; 2] {
        let [before, after] = self.beside_it(k);
        let [before, at, after] = [before, k, after].map(|k| self.point(k).unwrap().at);
        let (a, b) = (sub(at, before), sub(after, at));
        let (long_a, long_b) = (length(a).max(1.0), length(b).max(1.0));
        // (The nearer neighbour counts more, or the way would swing out beside a far one.)
        let way = unit(add(times(a, long_b / long_a), times(b, long_a / long_b)));
        [sub(at, times(way, long_a / 3.0)), add(at, times(way, long_b / 3.0))]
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
        let at = std::array::from_fn(|j| (a.at[j] + 3.0 * out[j] + 3.0 * into[j] + b.at[j]) / 8.0);
        let new = Knot { at, width: half(a.width, b.width), lean: half(a.lean, b.lean), walls: std::array::from_fn(|s| half(a.walls[s], b.walls[s])), ground: a.ground };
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
        self.sides.push(Side { from: k, to, ground: 0, points });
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
        let grounds: Vec<u32> = self.points.iter().map(|p| p.ground).collect();
        let n = self.points.len();
        self.points[1..].reverse();
        for (k, p) in self.points.iter_mut().enumerate() {
            p.walls.reverse();
            p.lean = -p.lean;
            p.ground = grounds[n - 1 - k];
        }
        for s in &mut self.sides {
            (s.from, s.to) = (n - s.to, n - s.from);
            let grounds: Vec<u32> = std::iter::once(s.ground).chain(s.points.iter().map(|p| p.ground)).rev().collect();
            s.ground = grounds[0];
            s.points.reverse();
            for (p, ground) in s.points.iter_mut().zip(&grounds[1..]) {
                p.walls.reverse();
                (p.lean, p.ground) = (-p.lean, *ground);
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
            writeln!(t, "    \"{}\": {{\"track\": {}, \"texture\": {}, \"size\": {:?}}}{end}", role.name(), c.track, c.texture, c.size).unwrap();
        }
        let kinds = |bits: u32| ground::names(bits).iter().map(|k| k.name).collect::<Vec<_>>();
        let points = |t: &mut String, all: &[Knot], indent: &str| {
            for (k, p) in all.iter().enumerate() {
                let end = if k + 1 < all.len() { "," } else { "" };
                writeln!(t, "{indent}{{\"at\": {:?}, \"width\": {:?}, \"lean\": {:?}, \"walls\": {:?}, \"ground\": {:?}}}{end}", p.at, p.width, p.lean, p.walls, kinds(p.ground)).unwrap();
            }
        };
        t += "  },\n  \"points\": [\n";
        points(&mut t, &self.points, "    ");
        t += "  ]";
        if !self.sides.is_empty() {
            t += ",\n  \"side_roads\": [\n";
            for (k, s) in self.sides.iter().enumerate() {
                writeln!(t, "    {{\"from\": {}, \"to\": {}, \"ground\": {:?}, \"points\": [", s.from, s.to, kinds(s.ground)).unwrap();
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
                };
                writeln!(t, "    {{{source}, \"at\": {:?}, \"up\": {:?}, \"turn\": {:?}, \"size\": {:?}, \"solid\": {}}}{end}", s.at, s.up, s.turn, s.size, s.solid).unwrap();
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
        let number = |v: &Value, name: &str| v[name].as_f64().map(|n| n as f32).filter(|n| n.is_finite()).ok_or_else(|| format!("\"{name}\" isn't a number"));
        let whole = |v: &Value, name: &str| v[name].as_u64().ok_or_else(|| format!("\"{name}\" isn't a whole number"));
        fn row<const N: usize>(v: &Value, name: &str) -> Outcome<[f32; N]> {
            let all: Vec<f32> = v[name].as_array().into_iter().flatten().filter_map(Value::as_f64).map(|n| n as f32).filter(|n| n.is_finite()).collect();
            all.try_into().map_err(|_| format!("\"{name}\" isn't {N} numbers"))
        }
        let mut coats = [Named { track: 0, texture: 0, size: 1.0 }; 4];
        for role in ROLES {
            let c = &v["textures"][role.name()];
            coats[role as usize] = Named { track: whole(c, "track")? as usize, texture: whole(c, "texture")? as u32, size: number(c, "size")? };
        }
        let ground = |p: &Value| -> Outcome<u32> {
            let mut ground = 0;
            for name in p["ground"].as_array().into_iter().flatten() {
                let kind = ground::KINDS.iter().find(|k| name.as_str() == Some(k.name)).ok_or_else(|| format!("{name} is no kind of ground"))?;
                ground |= 1 << kind.bit;
            }
            Ok(ground)
        };
        let point = |p: &Value| {
            let ground = ground(p)?;
            Ok(Knot { at: row(p, "at")?, width: number(p, "width")?, lean: number(p, "lean")?, walls: row(p, "walls")?, ground })
        };
        let row_of = |v: &Value| v["points"].as_array().into_iter().flatten().enumerate().map(|(k, p)| point(p).map_err(|e: String| format!("point {k}: {e}"))).collect::<Outcome<Vec<_>>>();
        let points = row_of(&v)?;
        if points.len() < FEWEST {
            return Err(format!("it has fewer than {FEWEST} points"));
        }
        let name = v["name"].as_str().ok_or("it has no name")?.to_string();
        let side = |s: &Value| Ok(Side { from: whole(s, "from")? as usize, to: whole(s, "to")? as usize, ground: ground(s)?, points: row_of(s)? });
        let sides = v["side_roads"].as_array().into_iter().flatten().enumerate().map(|(k, s)| side(s).map_err(|e: String| format!("side road {k}: {e}"))).collect::<Outcome<Vec<_>>>()?;
        let thing = |s: &Value| {
            let source = match s["file"].as_str() {
                Some(name) => Source::File(name.into()),
                None => Source::Original { track: whole(s, "track")? as usize, middle: row(s, "there")?, size: row(s, "large")? },
            };
            let solid = s["solid"].as_bool().ok_or("\"solid\" is neither true nor false")?;
            Ok(Thing { source, at: row(s, "at")?, up: number(s, "up")?, turn: number(s, "turn")?, size: number(s, "size")?, solid })
        };
        let things = v["scenery"].as_array().into_iter().flatten().enumerate().map(|(k, s)| thing(s).map_err(|e: String| format!("scenery {k}: {e}"))).collect::<Outcome<Vec<_>>>()?;
        let r = Recipe { name, place: whole(&v, "place")? as usize, sky: whole(&v, "sky")? as usize, coats, hills: number(&v, "hills")?, points, sides, things };
        r.check()?;
        Ok(r)
    }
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
        r.points[2].ground = 1 << 2 | 1 << 5;
        r.points[3].at = [0.1, -1.0e-7, 12345.678];
        let rock = Thing { source: Source::Original { track: 3, middle: [1.5, 2.0, -3.0], size: [40.0, 50.0, 60.0] }, at: [100.0, -20.5], up: -4.0, turn: 90.0, size: 1.25, solid: true };
        r.things = vec![rock.clone(), Thing { source: Source::File("my \"rock\".glb".into()), solid: false, ..rock }];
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
        (r.sides[0].ground, r.sides[0].points[1].ground) = (4, 8);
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
