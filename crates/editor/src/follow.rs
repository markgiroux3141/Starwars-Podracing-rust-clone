//! A track of one's own that begins as the way of an original: where its path goes, and what the road below it is like, measured on
//! its ground. (Nothing of its model is taken over: the road is made anew, as of any other recipe.)

use std::collections::HashMap;

use assets::track::{Id, Track};
use assets::Spline;

use crate::bake::{bake, Fault, Shelf, Weather, BELOW};
use crate::coats::{see_through, Role};
use crate::game::Game;
use crate::maths::{add, bounds, cross, dot, length, sub, times, unit, V3};
use crate::recipe::{bent, Air, Bed, Knot, Named, Outcome, Recipe, Side, Stretch, Strip, Thing, ABOVE, FAR, FEWEST, GROUNDS, MOST_LEAN, ROOF, TINT};
use crate::scenery::{all_of_track, LARGE};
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
/// One sees as far at least but in a tunnel.
const OPEN: f32 = 2000.0;
/// Those of [`GROUNDS`] that only mean something where the original has them: shiny, lava, a fall, "a pod isn't put back here".
const NOT_TAKEN: [u32; 4] = [12, 13, 14, 16];

struct Follow<'a> {
    like: usize,
    track: &'a Track,
    path: &'a Spline,
    scene: Scene,
    /// The triangles of the ground, and those that are seen, by the squares of the map they reach into.
    solid: Squares,
    seen: Squares,
    /// The texture of each piece, if a road or a wall can have it.
    paints: Vec<Option<u32>>,
    /// The light on each of them there, on average.
    colours: HashMap<u32, V3>,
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
    /// The record of the ground.
    says: Option<Id>,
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
            return Look { at: [p[0], p[1], z], width: 0.0, lean: 0.0, kinds: 0, says: None, over: over(z) };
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
        let says = self.track.mesh(self.scene.pieces[on.piece as usize].mesh).and_then(|m| m.surface);
        let kinds = says.and_then(|s| self.track.surface(s)).map_or(0, |s| s.kinds());
        let at = add(p, times(right, middle));
        Look { at: [at[0], at[1], m], width: l + r, lean: ((a - b) / (2.0 * far)).atan().to_degrees(), kinds, says, over: over(z) }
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
        let (coats, tint) = self.paint(way, from, to);
        let [road, wall] = coats.map(|t| t.map(|(t, turns)| Named { turns, ..Named::new(self.like, t) }));
        Bed { ground, roof, coats: [road, wall, None], tint, ..Bed::default() }
    }

    /// The textures the road and its walls have from one place to another, and by how many quarters they are turned: those most of it
    /// has. And the light on them, compared with that on the same textures elsewhere.
    fn paint(&self, way: &[usize], from: f32, to: f32) -> ([Option<(u32, u8)>; 2], Option<V3>) {
        /// Walls are looked for so far from the middle, and so high above the road.
        const FAR: f32 = 400.0;
        const HIGH: [f32; 3] = [15.0, 35.0, 60.0];
        let (mut roads, mut walls) = (vec![], vec![]);
        let mut lights: [Vec<V3>; 2] = Default::default();
        let light = |t: &Triangle| {
            let elsewhere = self.colours[&self.paints[t.piece as usize]?];
            Some(std::array::from_fn(|k| t.colours.iter().map(|c| c[k]).sum::<f32>() / 3.0 / elsewhere[k].max(0.02)))
        };
        for i in 0..LOOKS {
            let x = from + (to - from) * (i as f32 + 0.5) / LOOKS as f32;
            let look = self.look(way, x);
            if look.width == 0.0 {
                continue;
            }
            let ahead = unit(sub(self.place(way, x + 0.05), self.place(way, x - 0.05)));
            let right = unit(cross(ahead, [0.0, 0.0, 1.0]));
            let it = |t: &Triangle, across: V3, more: [f32; 2]| Some((self.paints[t.piece as usize]?, turns(t, [across, ahead], more)));
            // (What is seen where the ground is: that is often another piece.)
            for s in [-0.3, 0.0, 0.3] {
                let p = add(look.at, times(right, s * look.width));
                let there = self.heights(&self.scene.seen, &self.seen, p).filter(|h| (h.1 - p[2]).abs() < 12.0);
                let top = there.filter(|t| self.paints[t.0.piece as usize].is_some()).max_by(|a, b| a.1.total_cmp(&b.1)).map(|t| t.0);
                roads.extend(top.and_then(|t| it(t, right, [0.5, 1.0])));
                lights[0].extend(top.and_then(light));
            }
            for way in [right, times(right, -1.0)] {
                for high in HIGH {
                    let from = add(look.at, [0.0, 0.0, high]);
                    let mut near: Vec<u32> = (0..=(FAR / SQUARE).ceil() as i32 * 2).flat_map(|k| self.seen.get(&square(from[0] + way[0] * k as f32 * SQUARE / 2.0, from[1] + way[1] * k as f32 * SQUARE / 2.0)).into_iter().flatten().copied()).collect();
                    near.sort_unstable();
                    near.dedup();
                    let met = near.iter().map(|&k| &self.scene.seen[k as usize]).filter_map(|t| Some((meets(t, from, way).filter(|&far| far < FAR)?, t)));
                    // (Where there is nothing endless first, there is no wall.)
                    let first = met.min_by(|a, b| a.0.total_cmp(&b.0)).map(|t| t.1);
                    walls.extend(first.and_then(|t| it(t, [0.0, 0.0, -1.0], [1.0, 0.5])));
                    lights[1].extend(first.and_then(light));
                }
            }
        }
        let lights: Vec<V3> = lights.iter().filter(|l| !l.is_empty()).map(|l| times(l.iter().fold([0.0; 3], |a, &b| add(a, b)), 1.0 / l.len() as f32)).collect();
        // (In steps of a twentieth.)
        let tint = lights.iter().fold([0.0; 3], |a, &b| add(a, b)).map(|v| ((20.0 * v / lights.len() as f32).round() / 20.0).clamp(TINT[0], TINT[1]));
        ([roads, walls].map(most), (!lights.is_empty()).then_some(tint))
    }

    /// What is something else than most of the road on one stretch of the new one, whose path `new` is: other ground or another texture
    /// that the original has there. First what goes on along the whole stretch, then patches of other ground.
    fn strips(&self, r: &Recipe, new: &Spline, s: &Stretch) -> Vec<Strip> {
        /// Looked at so many lanes and rows.
        const LANES: usize = 10;
        const ROWS: usize = 12;
        /// Less than so many lanes beside each other that only look different aren't taken over.
        const PLAIN: usize = 2;
        /// So many patches at most, and each puts so many places right at least.
        const PATCHES: usize = 2;
        const WORTH: usize = 6;
        /// The original's ground is so much higher or lower at most.
        const NEAR: f32 = 25.0;
        let (Some(a), Some(b), bed) = (r.point(s.from), r.point(s.to), r.bed(s)) else { return vec![] };
        if bed.flies {
            return vec![];
        }
        let road = bed.coats[Role::Road as usize].unwrap_or(r.coats[Role::Road as usize]);
        // The ground and the texture at each place.
        let mut there: [[Option<(u32, Named)>; ROWS]; LANES] = [[None; ROWS]; LANES];
        for i in 0..ROWS {
            let t = (i as f32 + 0.5) / ROWS as f32;
            let mix = |x: f32, y: f32| x + (y - x) * t * t * (3.0 - 2.0 * t);
            let (width, lean) = (mix(a.width, b.width), mix(a.lean, b.lean).to_radians());
            let [before, at, after] = [t - 0.02, t, t + 0.02].map(|t| along(new, s.from, s.to, t));
            let ahead = unit(sub(after, before));
            let right = unit(cross(ahead, [0.0, 0.0, 1.0]));
            for (j, lane) in there.iter_mut().enumerate() {
                let off = ((j as f32 + 0.5) / LANES as f32 - 0.5) * width;
                let p = add(at, add(times(right, off * lean.cos()), [0.0, 0.0, -ABOVE - off * lean.sin()]));
                let Some((on, z)) = self.heights(&self.scene.solid, &self.solid, p).filter(|h| (h.1 - p[2]).abs() < NEAR).max_by(|a, b| a.1.total_cmp(&b.1)) else { continue };
                let kinds = self.track.mesh(self.scene.pieces[on.piece as usize].mesh).and_then(|m| self.track.surface(m.surface?)).map_or(0, |s| s.kinds());
                let seen = self.heights(&self.scene.seen, &self.seen, p).filter(|h| (h.1 - z).abs() < 6.0 && self.paints[h.0.piece as usize].is_some()).max_by(|a, b| a.1.total_cmp(&b.1));
                let coat = seen.map_or(road, |(t, _)| Named { turns: turns(t, [right, ahead], [0.5, 1.0]), ..Named::new(self.like, self.paints[t.piece as usize].unwrap()) });
                // (Lava only where it looks like some.)
                let taken = |b: &u32| !NOT_TAKEN.contains(b) || *b == 13 && coat != road;
                lane[i] = Some((GROUNDS.iter().filter(|b| kinds >> **b & 1 != 0 && taken(b)).fold(0, |all, b| all | 1 << b), coat));
            }
        }
        // What more than half of a lane has; else it is as the road.
        let lane = |l: &[Option<(u32, Named)>; ROWS]| {
            let all: Vec<(u32, (u32, u8))> = l.iter().flatten().map(|(k, c)| (*k, (c.texture, c.turns))).collect();
            let kinds = most(all.iter().map(|l| l.0).collect()).filter(|k| 2 * all.iter().filter(|l| l.0 == *k).count() > all.len());
            let coat = most(all.iter().map(|l| l.1).collect()).filter(|c| 2 * all.iter().filter(|l| l.1 == *c).count() > all.len());
            let coat = coat.and_then(|c| l.iter().flatten().map(|l| l.1).find(|l| (l.texture, l.turns) == c));
            (2 * all.len() > ROWS).then(|| (kinds.unwrap_or(bed.ground), coat.unwrap_or(road)))
        };
        let strip = |lanes: [usize; 2], rows: [usize; 2], ground: u32, coat: Named| {
            let mut s = Strip { across: lanes.map(|k| k as f32 / LANES as f32 * 2.0 - 1.0), along: rows.map(|k| k as f32 / ROWS as f32), ground, coat: (coat != road).then_some(coat), bare: false };
            s.tidy();
            s
        };
        let lanes = there.each_ref().map(lane);
        let (mut out, mut here) = (vec![], [[(bed.ground, road); ROWS]; LANES]);
        let mut j = 0;
        while j < LANES {
            let first = j;
            while j < LANES && lanes[j] == lanes[first] {
                j += 1;
            }
            let Some((ground, coat)) = lanes[first] else { continue };
            if ground != bed.ground || coat != road && j - first >= PLAIN {
                out.push(strip([first, j], [0, ROWS], ground, coat));
                here[first..j].fill([(ground, coat); ROWS]);
            }
        }
        // The patch that puts most places right, and then the next.
        for _ in 0..PATCHES {
            let mut best = (WORTH - 1, [0; 2], [0; 2], 0);
            for (l, i) in (0..LANES).flat_map(|l| (0..ROWS).map(move |i| (l, i))) {
                let Some((ground, _)) = there[l][i] else { continue };
                let mut rows = ROWS;
                for k in l..LANES {
                    // (As far as all lanes from the first to this one have it.)
                    rows = (i..rows).find(|&i| there[k][i].is_none_or(|t| t.0 != ground)).unwrap_or(rows);
                    if rows <= i {
                        break;
                    }
                    let now = (l..=k).map(|k| (i..rows).filter(|&i| here[k][i].0 != ground).count()).sum::<usize>();
                    if now > best.0 {
                        best = (now, [l, k + 1], [i, rows], ground);
                    }
                }
            }
            let (right, across, rows, ground) = best;
            if right < WORTH {
                break;
            }
            let cells = || (across[0]..across[1]).flat_map(|l| (rows[0]..rows[1]).map(move |i| (l, i)));
            let coats: Vec<Named> = cells().filter_map(|(l, i)| there[l][i]).map(|t| t.1).collect();
            let coat = most(coats.iter().map(|c| (c.texture, c.turns)).collect()).and_then(|c| coats.iter().find(|l| (l.texture, l.turns) == c)).copied().unwrap_or(road);
            out.push(strip(across, rows, ground, coat));
            cells().for_each(|(l, i)| here[l][i] = (ground, coat));
        }
        out
    }

    /// Light, fog and echo on each stretch between these places, as the game has them who comes with `air`: those halfway. And with what
    /// one leaves.
    fn airs(&self, way: &[usize], places: &[f32], mut air: Air) -> (Vec<Air>, Air) {
        let mut out = vec![];
        for w in places.windows(2) {
            // (No less often than the pieces of the original are long.)
            let many = LOOKS * ((w[1] - w[0]).ceil() as usize).max(1);
            for i in 0..many {
                if let Some(s) = self.look(way, w[0] + (w[1] - w[0]) * (i as f32 + 0.5) / many as f32).says.and_then(|s| self.track.surface(s)) {
                    air = Weather::after(&air, s);
                }
                if i == many / 2 {
                    out.push(air.clone());
                }
            }
        }
        (out, air)
    }

    /// The textures of what lies beside the road at a place.
    fn beside(&self, way: &[usize], x: f32) -> Vec<u32> {
        let look = self.look(way, x);
        let right = unit(cross(sub(self.place(way, x + 0.05), self.place(way, x - 0.05)), [0.0, 0.0, 1.0]));
        let ground = |off: f32| {
            let there = self.heights(&self.scene.seen, &self.seen, add(look.at, times(right, off))).filter(|h| (h.1 - look.at[2]).abs() < 300.0);
            there.max_by(|a, b| a.1.total_cmp(&b.1)).and_then(|(t, _)| self.paints[t.piece as usize])
        };
        [60.0, 120.0, 200.0, 300.0, 450.0].into_iter().flat_map(|off| [-1.0, 1.0].map(|s| s * (look.width / 2.0 + off))).filter_map(ground).collect()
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

/// The one there is most of.
fn most<T: Copy + Ord>(all: Vec<T>) -> Option<T> {
    let many = |x: T| all.iter().filter(|&&y| y == x).count();
    all.iter().copied().max_by_key(|&x| (many(x), x))
}

/// By how many quarters a picture is turned ([`Named::turns`]), seen across the road and ahead; `more`: how much each of them counts
/// (a picture turned over can be right in only one of them).
fn turns(t: &Triangle, ways: [V3; 2], more: [f32; 2]) -> u8 {
    let ([a, b, c], [p, q, r]) = (t.places, t.st);
    let (u, v) = (sub(b, a), sub(c, a));
    let (uu, uv, vv) = (dot(u, u), dot(u, v), dot(v, v));
    // How the picture goes on that way, for as much of one side and of the other as the way is.
    let goes = ways.map(|way| {
        let (wu, wv) = (dot(way, u), dot(way, v));
        let [x, y] = [wu * vv - wv * uv, wv * uu - wu * uv];
        let st = [0, 1].map(|k| x * (q[k] - p[k]) + y * (r[k] - p[k]));
        st.map(|v| v / st[0].hypot(st[1]).max(1.0e-6))
    });
    let right = |turns: u8| {
        let named = Named { turns, ..Named::new(0, 0) };
        let [across, ahead] = [named.lies([1.0, 0.0]), named.lies([0.0, 1.0])];
        (0..2).map(|k| more[0] * goes[0][k] * across[k] + more[1] * goes[1][k] * ahead[k]).sum::<f32>()
    };
    (0..4).max_by(|&a, &b| right(a).total_cmp(&right(b))).unwrap()
}

/// How far ahead a line meets a triangle that stands more than it lies.
fn meets(t: &Triangle, from: V3, way: V3) -> Option<f32> {
    let [a, b, c] = t.places;
    let n = unit(cross(sub(b, a), sub(c, a)));
    let far = dot(sub(a, from), n) / dot(way, n);
    let at = add(from, times(way, far));
    let within = |a: V3, b: V3| dot(cross(sub(b, a), sub(at, a)), n) >= -0.01;
    (n[2].abs() < 0.7 && far > 0.0 && far.is_finite() && within(a, b) && within(b, c) && within(c, a)).then_some(far)
}

impl Recipe {
    /// A track along the way of the original `like`, with its looks.
    pub fn along(game: &Game, shelf: &mut Shelf, like: usize, name: &str, place: usize) -> Outcome<Recipe> {
        let (track, path) = game.original(like)?;
        let scene = Scene::new(&track, &path, game.places[like].course, game);
        let of = |t: &Triangle| &scene.pieces[t.piece as usize];
        let solid = squares(scene.solid.iter().enumerate().filter(|(_, t)| of(t).solid));
        let seen = squares(scene.seen.iter().enumerate().filter(|(_, t)| of(t).seen && !of(t).backdrop));
        let coats = shelf.coats(game, like)?;
        let whole = |index: &u32| coats.get(*index).is_some_and(|c| !see_through(&c.look));
        let paints = scene.pieces.iter().map(|p| track.texture(track.mesh(p.mesh)?.material.and_then(|m| track.material(m))?.texture?).map(|t| t.index).filter(whole)).collect();
        let f = Follow { like, track: &track, path: &path, solid, seen, scene, paints, colours: coats.0.iter().map(|c| (c.look.texture.index, c.colour)).collect() };
        let mut r = Recipe::new(name, place, like, coats.usual());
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
                    return Knot { at, width: TUBE, lean: 0.0, bed: Bed { roof: TUBE, flies: true, coats: bed.coats, tint: bed.tint, ..Bed::default() }, ..p };
                }
                Knot { bed, ..p }
            })
            .collect();
        for k in [0, r.points.len() - 1] {
            r.points[k].width = r.points[k].width.max(GRID);
        }
        let weather = shelf.weather(game, like)?.air;
        let (airs, _) = f.airs(&round, &taken, weather.clone());
        r.points.iter_mut().zip(&airs).for_each(|(p, a)| p.bed.air = Some(a.clone()));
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
            let mut side = Side { from, to, bed: f.bed(&way, its[0], its[1]), points };
            let (its_airs, _) = f.airs(&way, &its, airs[from - 1].clone());
            [&mut side.bed].into_iter().chain(side.points.iter_mut().map(|p| &mut p.bed)).zip(its_airs).for_each(|(b, a)| b.air = Some(a));
            r.sides.push(side);
            // (Forks that have come to one place now.)
            if r.check().is_err() {
                r.sides.pop();
            }
        }
        // What most stretches have the whole track has.
        for role in [Role::Road as usize, Role::Wall as usize] {
            if let Some((t, turns)) = most(r.beds().filter_map(|b| b.coats[role]).map(|c| (c.texture, c.turns)).collect()) {
                r.coats[role] = Named { turns, ..Named::new(like, t) };
            }
        }
        // (The land another than the road, so that one sees where it goes.)
        let beside: Vec<u32> = (0..2 * (round.len() - 1)).flat_map(|i| f.beside(&round, i as f32 / 2.0)).filter(|&t| t != r.coats[Role::Road as usize].texture).collect();
        if let Some(t) = most(beside) {
            r.coats[Role::Land as usize] = Named::new(like, t);
        }
        // (In a gorge the original shows little of what is far. The new land is open there: one would see where it ends.)
        r.each_bed(|b| if let Some(a) = b.air.as_mut().filter(|_| b.roof == 0.0) {
            a.far = a.far.max(OPEN.min(weather.far));
        });
        let whole = r.coats;
        let many = |a: &Air| r.beds().filter(|b| b.air.as_ref() == Some(a)).count();
        let air = r.beds().filter_map(|b| b.air.as_ref()).max_by_key(|a| many(a)).cloned().unwrap();
        r.each_bed(|b| {
            b.coats.iter_mut().zip(whole).for_each(|(c, w)| *c = c.filter(|c| *c != w));
            b.air = b.air.take().filter(|a| *a != air);
        });
        r.air = (air != weather).then_some(air);
        r.no_narrow_places();
        let mut r = r.settled(game, shelf)?;
        r.funnels();
        // Where the new road lies now one sees what is under it there.
        let new = bake(&r, game, shelf)?.path;
        for s in r.ways().iter().flatten() {
            r.bed_mut(s).strips = f.strips(&r, &new, s);
        }
        r.settled(game, shelf)
    }

    /// A point much narrower than the one before it and the one after it is nearly as wide as they are: what was measured there is a rock
    /// or a step in the road more often than a gate, and pods run into its walls.
    fn no_narrow_places(&mut self) {
        const NEARLY: f32 = 0.8;
        for w in self.ways() {
            let wide: Vec<f32> = w.iter().map(|s| self.point(s.from).unwrap().width).collect();
            for (k, s) in w.iter().enumerate().skip(1).take(w.len().saturating_sub(2)) {
                let least = (NEARLY * wide[k - 1].min(wide[k + 1])).round();
                let p = self.point_mut(s.from).unwrap();
                p.width = p.width.max(least);
            }
        }
    }

    /// The road gets narrow little by little: on so much of the way each side comes in by 1 at most. (Not where
    /// the race starts, nor a tube one flies in.)
    fn funnels(&mut self) {
        const EACH: f32 = 7.0;
        let (ways, last) = (self.ways(), self.points.len() - 1);
        let all: Vec<(usize, usize)> = ways.iter().flatten().flat_map(|s| [(s.from, s.to), (s.to, s.from)]).collect();
        let tubes: Vec<usize> = ways.iter().flatten().filter(|s| self.bed(s).flies).flat_map(|s| [s.from, s.to]).collect();
        // (Until nothing changes: what was made narrower can make the next one so.)
        loop {
            let mut changed = false;
            for &(a, b) in all.iter().filter(|(_, b)| !tubes.contains(b)) {
                let (narrow, wide) = (self.point(a).unwrap(), self.point(b).unwrap());
                let most = (narrow.width + 2.0 * length(sub(wide.at, narrow.at)) / EACH).round().max(if b == 0 || b == last { GRID } else { NARROWEST });
                if wide.width > most {
                    self.point_mut(b).unwrap().width = most;
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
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
            let mut kink = None;
            for p in &b.problems {
                match (p.fault, p.at) {
                    (Fault::NoTunnel, Some(k)) => ways.iter().flatten().filter(|s| s.of == k).for_each(|s| self.bed_mut(s).roof = 0.0),
                    (Fault::NeverApart(side), _) => gone.push(side),
                    (Fault::TooTight, Some(k)) if self.beside(k).is_none() => narrower(&mut self, k),
                    // (Not the round where the side road leaves it: pods would run into the walls of the narrow place.)
                    (Fault::TooTight, Some(k)) => {
                        let ends: Vec<usize> = ways.iter().flatten().filter(|s| s.of == k).flat_map(|s| [s.from, s.to]).filter(|&k| self.beside(k).is_some()).collect();
                        for &k in &ends {
                            let p = self.point_mut(k).unwrap();
                            p.width = (p.width * LESS).round().max(NARROWEST);
                        }
                        // The one where the way bends more.
                        let bend = |k: &usize| {
                            let [before, after] = self.beside_it(*k).map(|k| self.point(k).unwrap().at);
                            let at = self.point(*k).unwrap().at;
                            dot(unit(sub(at, before)), unit(sub(after, at)))
                        };
                        kink = ends.into_iter().min_by(|a, b| bend(a).total_cmp(&bend(b))).or(kink);
                    }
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
                self.see_less(LESS, &shelf.weather(game, self.sky)?.air);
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
            // Where a side road is as narrow as can be and still bends too much, it does without the point.
            if let Some(k) = kink.filter(|&k| self == was && self.beside(k).is_some_and(|(side, _)| self.sides[side].points.len() > 1)) {
                self.remove(&[k])?;
            }
            if self == was && !patient {
                break;
            }
            patient &= self != was && time < PATIENCE;
        }
        Ok(self)
    }
    /// The original's things too, where they stand there: those that stand on their own beside the road, the large and near ones first,
    /// as many as the game has room for.
    pub fn with_scenery(mut self, game: &Game, shelf: &mut Shelf, like: usize) -> Outcome<Recipe> {
        /// So far from the road at most, and as much of the room as they get.
        const BESIDE: f32 = 1500.0;
        const FULL: f32 = 0.9;
        /// One sees less far rather than that some are left out, but no less than so much of what it was.
        const NEARER: f32 = 0.7;
        /// Flat pieces and thin sheets are of the ground or of the walls there.
        const LOWEST: f32 = 14.0;
        const THINNEST: f32 = 0.08;
        /// Standing on the ground, more or less.
        const STANDS: f32 = 25.0;
        let b = bake(&self, game, shelf)?;
        let middles: Vec<(V3, f32)> = (self.ways().iter().flatten())
            .flat_map(|s| (0..10).map(|i| i as f32 / 10.0).map(|t| (along(&b.path, s.from, s.to, t), t)).map(|(at, t)| (at, self.point(s.from).unwrap().width * (1.0 - t) / 2.0 + self.point(s.to).unwrap().width * t / 2.0)).collect::<Vec<_>>())
            .collect();
        let mut all: Vec<(f32, Thing)> = vec![];
        for t in all_of_track(game, like)?.1 {
            let size = sub(t.prop.high, t.prop.low);
            let [small, large] = [size.into_iter().fold(f32::MAX, f32::min), size.into_iter().fold(0.0, f32::max)];
            if t.prop.wide() > LARGE || size[2] < LOWEST || small < THINNEST * large || t.prop.faces < 6 || t.up.abs() > STANDS && !t.prop.moves() {
                continue;
            }
            // How far it is from the road's edge. (What is as wide as the road and over its middle is a gate.)
            let (far, off, half) = middles.iter().map(|&(m, half)| (m, (m[0] - t.foot[0]).hypot(m[1] - t.foot[1]), half)).map(|(_, off, half)| (off - half, off, half)).min_by(|a, b| a.0.total_cmp(&b.0)).unwrap();
            let gate = off < 0.3 * half && t.prop.wide() > 2.0 * half + 20.0;
            if far > BESIDE || !gate && far < 0.5 * size[0].hypot(size[1]) + 12.0 {
                continue;
            }
            let thing = Thing { source: t.prop.source.clone(), at: [t.foot[0].round(), t.foot[1].round()], up: t.up.round(), turn: t.turn.round(), size: 1.0, solid: t.prop.solid(), happens: None, still: false, motion: None };
            all.push((large / (300.0 + far.max(0.0)), thing));
        }
        all.sort_by(|a, b| b.0.total_cmp(&a.0));
        let mut all: Vec<Thing> = all.into_iter().map(|t| t.1).collect();
        // What stands in the way after all is left out; then as many as there is room for.
        self.things = all.clone();
        let b = bake(&self, game, shelf)?;
        let mut k = 0;
        all.retain(|_| {
            k += 1;
            !b.problems.iter().any(|p| p.thing == Some(k - 1))
        });
        self.things = all;
        let weather = shelf.weather(game, self.sky)?.air;
        let mut nearer = 1.0;
        loop {
            let b = bake(&self, game, shelf)?;
            let over = |name: &str| b.gauges.iter().any(|g| g.name == name && g.used > FULL * g.room);
            // Of those in view at the fullest place, or of all, the last eighth goes.
            let (at, far) = b.fullest;
            let picture = over("Picture");
            let which: Vec<usize> = (0..self.things.len()).filter(|&k| !picture || (self.things[k].at[0] - at[0]).hypot(self.things[k].at[1] - at[1]) < far + LARGE).collect();
            if which.is_empty() || !picture && !over("Memory") && !over("Distance") {
                break;
            }
            if picture && nearer > NEARER {
                nearer *= 0.93;
                self.see_less(0.93, &weather);
                continue;
            }
            for &k in which.iter().rev().take(which.len().div_ceil(8)) {
                self.things.remove(k);
            }
        }
        Ok(self)
    }

    /// One sees less far, everywhere where it was farthest: so much of that.
    fn see_less(&mut self, part: f32, weather: &Air) {
        let mut whole = self.air.clone().unwrap_or_else(|| weather.clone());
        let farthest = self.beds().filter_map(|b| Some(b.air.as_ref()?.far)).fold(whole.far, f32::max);
        let most = (part * farthest).max(FAR[0]).round();
        whole.far = whole.far.min(most);
        self.each_bed(|b| {
            if let Some(a) = &mut b.air {
                a.far = a.far.min(most);
            }
            b.air = b.air.take().filter(|a| *a != whole);
        });
        self.air = Some(whole);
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
