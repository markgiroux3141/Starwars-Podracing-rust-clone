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
        Recipe { name: name.into(), place, sky, coats: usual.map(|texture| Named { track: sky, texture, size: 1.0 }), hills: 160.0, points }
    }

    fn step(&self, k: usize, by: isize) -> usize {
        (k as isize + by).rem_euclid(self.points.len() as isize) as usize
    }

    /// The two places that say how the way bends before and after a point: it goes through all points without a corner.
    pub fn handles(&self, k: usize) -> [V3; 2] {
        let [before, at, after] = [-1, 0, 1].map(|d| self.points[self.step(k, d)].at);
        let (a, b) = (sub(at, before), sub(after, at));
        let (long_a, long_b) = (length(a).max(1.0), length(b).max(1.0));
        // (The nearer neighbour counts more, or the way would swing out beside a far one.)
        let way = unit(add(times(a, long_b / long_a), times(b, long_a / long_b)));
        [sub(at, times(way, long_a / 3.0)), add(at, times(way, long_b / 3.0))]
    }

    /// The race's path.
    pub fn path(&self) -> Spline {
        let n = self.points.len();
        let up = [0.0, 0.0, ABOVE];
        let point = |k: usize| {
            let mut ids = [-1; 10];
            (ids[0], ids[1], ids[9]) = (k as i16, k as i16, 0);
            SplinePoint {
                next: vec![self.step(k, 1) as u16],
                prev: vec![self.step(k, -1) as u16],
                position: add(self.points[k].at, up),
                normal: [0.0, 0.0, 1.0],
                handles: self.handles(k).map(|h| add(h, up)),
                ids,
            }
        };
        Spline { unknown: BENT, segments: n as u32, points: (0..n).map(point).collect() }
    }

    /// A new point in the middle of the way from `k` to the next; its number.
    pub fn insert(&mut self, k: usize) -> Outcome<usize> {
        let (a, b) = (self.points.get(k).ok_or("there is no such point")?, &self.points[self.step(k, 1)]);
        let half = |x: f32, y: f32| (x + y) / 2.0;
        let ([_, out], [into, _]) = (self.handles(k), self.handles(self.step(k, 1)));
        let at = std::array::from_fn(|j| (a.at[j] + 3.0 * out[j] + 3.0 * into[j] + b.at[j]) / 8.0);
        let new = Knot { at, width: half(a.width, b.width), lean: half(a.lean, b.lean), walls: std::array::from_fn(|s| half(a.walls[s], b.walls[s])), ground: a.ground };
        self.points.insert(k + 1, new);
        Ok(k + 1)
    }

    pub fn remove(&mut self, what: &[usize]) -> Outcome<()> {
        if self.points.len() < what.len() + FEWEST {
            return Err(format!("A round needs {FEWEST} points at least."));
        }
        let mut k = 0;
        self.points.retain(|_| {
            k += 1;
            !what.contains(&(k - 1))
        });
        Ok(())
    }

    /// The race starts at this point from now on.
    pub fn start_at(&mut self, k: usize) {
        self.points.rotate_left(k);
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
    }

    /// Every point leans as its bend wants it: the sharper, the more.
    pub fn lean_into_bends(&mut self) {
        let lean: Vec<f32> = (0..self.points.len())
            .map(|k| {
                let [a, b, c] = [-1, 0, 1].map(|d| self.points[self.step(k, d)].at);
                let (u, v) = (sub(b, a), sub(c, b));
                let turn = (u[0] * v[1] - u[1] * v[0]).atan2(u[0] * v[0] + u[1] * v[1]);
                // Half a radian on 700 units is a good bend.
                (-turn / ((length(u) + length(v)) / 2.0).max(1.0) * 700.0 * 28.0).clamp(-MOST_LEAN, MOST_LEAN).round()
            })
            .collect();
        self.points.iter_mut().zip(lean).for_each(|(p, l)| p.lean = l);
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
        t += "  },\n  \"points\": [\n";
        for (k, p) in self.points.iter().enumerate() {
            let end = if k + 1 < self.points.len() { "," } else { "" };
            let kinds: Vec<&str> = ground::names(p.ground).iter().map(|k| k.name).collect();
            writeln!(t, "    {{\"at\": {:?}, \"width\": {:?}, \"lean\": {:?}, \"walls\": {:?}, \"ground\": {kinds:?}}}{end}", p.at, p.width, p.lean, p.walls).unwrap();
        }
        t + "  ]\n}\n"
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
        let point = |p: &Value| {
            let mut ground = 0;
            for name in p["ground"].as_array().into_iter().flatten() {
                let kind = ground::KINDS.iter().find(|k| name.as_str() == Some(k.name)).ok_or_else(|| format!("{name} is no kind of ground"))?;
                ground |= 1 << kind.bit;
            }
            Ok(Knot { at: row(p, "at")?, width: number(p, "width")?, lean: number(p, "lean")?, walls: row(p, "walls")?, ground })
        };
        let points = v["points"].as_array().into_iter().flatten().enumerate().map(|(k, p)| point(p).map_err(|e: String| format!("point {k}: {e}"))).collect::<Outcome<Vec<_>>>()?;
        if points.len() < FEWEST {
            return Err(format!("it has fewer than {FEWEST} points"));
        }
        let name = v["name"].as_str().ok_or("it has no name")?.to_string();
        Ok(Recipe { name, place: whole(&v, "place")? as usize, sky: whole(&v, "sky")? as usize, coats, hills: number(&v, "hills")?, points })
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
