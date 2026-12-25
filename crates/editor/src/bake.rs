//! What the game reads, made of a [`Recipe`]: the model, the race's path and the flight before the race.
//!
//! Across the way there is always the same row of places, from the left to the right: the foot of the bank, the top of the wall, the
//! edge of the road, the road, and the same again. Rows one behind the other make the faces. Around it lies the land, a net of
//! heights that keeps below the road everywhere, so that nothing has to be cut out of it.
//!
//! A side road is made as the round is. Near a fork the two lie in one another: there the side road takes the round's height, what of
//! it lies wholly in the round is left out, and neither has a wall or a bank where the other's road is.
//!
//! Strips and patches are cut out of the road: across at their edges, along by a row where they begin and end. A tunnel is an arch
//! from the top of one wall to that of the other, with a second one over it that is seen from outside.
//!
//! The road is cut into pieces no longer than a stretch: at the start of a race the game notes for each piece of ground which part of
//! the path runs over it, and finds a pod's place on the way by the piece below it (`func_8007F098`, `func_800807E0`).

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use assets::track::{Anim, Draw, Faces, Id, Item, Layout, Material, Mesh, Node, Seen, Shape, Surface, Texture, Track, Values, Vertex};
use assets::{Format, Spline, SplinePoint};

use crate::change::Look;
use crate::coats::{see_through, Coat, Coats, Role, ROLES};
use crate::events::{coming, falling, hit, nearest, of_planet, put_triggers, Meant};
use crate::game::{Game, PLANETS};
use crate::maths::{add, bounds, cross, dot, length, placed, sub, times, unit, Pose, HERE, V3};
use crate::moving::{repeating, GOES};
use crate::native::{Native, MOST_LIGHTS, SNOWS};
use crate::recipe::{Air, Bed, Event, Knot, Motion, Named, Outcome, Recipe, Source, Stretch, Thing, ABOVE, BENT, FAR};
use crate::scene::{along, solid_triangles};
use crate::scenery::{self, Prop, Shared, Stamp};

/// Something that isn't right yet.
#[derive(Clone, Debug, PartialEq)]
pub struct Problem {
    /// The point it is about (the stretch from there on).
    pub at: Option<usize>,
    /// Or the piece of scenery.
    pub thing: Option<usize>,
    pub text: String,
    /// The game couldn't take it: no race with it.
    pub stops: bool,
    pub fault: Fault,
}

/// What kind of thing isn't right, for those that [`crate::follow`] can do something about.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Fault {
    #[default]
    Other,
    /// No room for a tunnel at a fork.
    NoTunnel,
    /// This side road lies in the round all along.
    NeverApart(usize),
    /// It lies in or too close over the stretch of the point `low`: `up` above it, where it has to be `need`. Or it could be as far
    /// aside as `aside`.
    Over { low: usize, up: f32, need: f32, aside: [f32; 2] },
    TooTight,
    /// The next point is too far.
    Long,
    /// The road is no place for the racers to wait on.
    Grid,
}

/// How much of what the game has room for is taken.
#[derive(Clone, Debug, PartialEq)]
pub struct Gauge {
    pub name: &'static str,
    pub used: f32,
    pub room: f32,
    pub what: &'static str,
}

#[derive(Clone, Debug)]
pub struct Baked {
    pub track: Track,
    pub path: Spline,
    pub flight: Spline,
    /// The stretch each piece of the road, its walls and banks belongs to.
    pub stretch: HashMap<Id, usize>,
    /// The scenery each of its pieces belongs to, and where each stands: the middle of its foot.
    pub things: HashMap<Id, usize>,
    pub feet: Vec<V3>,
    /// Where the pieces are at the start that hang in something that moves.
    pub poses: HashMap<Id, Pose>,
    /// The track with the planet's own things in it, which the game has elsewhere: only to be looked at. Their pieces are among
    /// `things` too.
    pub shown: Option<Track>,
    pub problems: Vec<Problem>,
    pub gauges: Vec<Gauge>,
    /// Where the most is in view at once, and how far one sees there.
    pub fullest: (V3, f32),
    /// How long a lap is.
    pub lap: f32,
}

impl Baked {
    pub fn to_look_at(&self) -> &Track {
        self.shown.as_ref().unwrap_or(&self.track)
    }

    fn with_natives(&mut self, natives: Vec<(usize, Arc<Prop>, Pose)>) {
        if natives.is_empty() {
            return;
        }
        let mut t = self.track.clone();
        let mut made = vec![];
        for (k, prop, pose) in natives {
            let Some((model, whole)) = prop.native().and_then(|m| Some((m, m.heads[0]?))) else { continue };
            let first = t.items.len();
            let node = graft(model, whole, &mut t);
            self.things.extend((first..t.items.len()).map(|i| Id(i as u32)).filter(|&i| t.mesh(i).is_some()).map(|i| (i, k)));
            made.push(Some(t.add(Item::Node(Node { flags: [u32::MAX; 2], halves: [0; 2], word: 0, children: vec![Some(node)], shape: Shape::Placed(pose) }))));
        }
        if let Some(root) = t.heads[0] {
            if let Item::Node(n) = t.item_mut(root) {
                n.children.extend(made);
            }
        }
        self.shown = Some(t);
    }
}

/// Nodes a path can have: with more the game doesn't measure it, and there are no laps (`func_800801B8`).
pub const MOST_STRETCHES: usize = 250;
/// Bytes for the model and its textures, as measured: what a race with 12 pods leaves free of the heap, and a tenth kept.
pub const ROOM: usize = 3_100_000;
/// A picture's list of commands has 10000 (`0x13880` bytes, `func_80087198`), and nothing stops the game from writing more. The pods,
/// their smoke and the display took up to 5464 of them in the first half minute on the originals. A piece takes up to [`COMMANDS`].
pub const LIST: usize = 4000;
const COMMANDS: usize = 17;
/// The files keep places as whole numbers up to 32767.
const FARTHEST: f32 = 32000.0;

/// From the top of a wall (or the edge of the road) out to the bank's foot.
const FOOT: f32 = 70.0;
/// A wall leans out by this part of its height.
const WALL_OUT: f32 = 0.15;
/// The land is at least this far below the road.
pub const BELOW: f32 = 34.0;
/// Land around the outermost roads.
const MARGIN: f32 = 1700.0;

/// A tunnel's outside is this far over its inside.
const SHELL: f32 = 16.0;
/// The arch's faces side by side.
const ARCH: usize = 6;

/// The road's faces side by side.
const PARTS: usize = 4;
/// The faces round a tube: the road's, a wall, the arch's, the other wall.
const RING: usize = PARTS + ARCH + 2;
/// Over so much of its way a tube turns from a tunnel into a round one, and before its end back, so that it ends on a level floor.
const ROUNDS: f32 = 250.0;
const LEVELS: f32 = 350.0;
const FLOOR: f32 = 330.0;
/// The floor goes up to a low sill and gently down again behind it. A pod that lands with the stick pulled goes on gliding about 25 over the path until
/// it comes lower than 12 over the ground (`func_8006C0D4`): on a level road for a whole lap, steering itself. (On Vengeance it was 15
/// seconds until a bump.)
const SILL: f32 = 24.0;
const DOWN: f32 = 250.0;
/// "A pod isn't put back here": the race's path is below the sill there.
const NOT_BACK: u32 = 1 << 16;
/// Pods have their weight again over the last of it.
const LANDS: f32 = LEVELS + FLOOR;
/// The shortest one.
const SHORTEST: f32 = 1400.0;
/// Flying without weight begins, and ends (`func_80066A80`).
const FLY: u32 = 1 << 0;
const LAND: u32 = 1 << 1;
/// A side road lies this much below the other where they are in one another.
const SINK: f32 = 1.5;
/// Two roads no farther apart in height meet; farther, one goes over the other.
const LEVEL: f32 = 45.0;
/// But near a fork they are one road that parts, and in a leaning bend the edge of one is soon much higher than the other's middle.
const LEVEL_JOINED: f32 = 160.0;
/// The middle of a side road is so far over or under the round (besides what the round's lean makes of it): here it begins to have a
/// height of its own, and here they are two roads, one over the other.
const PARTS_FROM: f32 = 20.0;
const PARTED: f32 = 60.0;

/// A row of places across the way.
#[derive(Clone)]
pub(crate) struct Row {
    pub at: V3,
    /// Across the road, level.
    pub out: V3,
    pub ahead: V3,
    pub half: f32,
    pub walls: [f32; 2],
    /// From the left to the right.
    pub road: [V3; PARTS + 1],
    /// Which of these are inside another road.
    pub inside: [bool; PARTS + 1],
    /// The edge is on another road: no wall and no bank there.
    pub open: [bool; 2],
    /// From the top of the wall out to the bank's foot.
    pub foot: [f32; 2],
    /// So far from the start, along its way.
    pub far: f32,
    pub way: usize,
    /// The point its stretch is chosen by.
    pub stretch: usize,
    /// Which of its way's stretches it is on, and how far along (0 to 1).
    pub part: usize,
    pub t: f32,
    /// Of a side road: still beside where it leaves the round, or already beside where it comes back.
    pub joined: bool,
    /// It goes over another stretch: no bank there.
    pub bridge: bool,
    /// In a tube: the places round it, from the road's left edge to its right, up that wall, over the arch and to the top of the left wall.
    pub ring: Option<[V3; RING]>,
    /// From here to the next: flying without weight begins or ends, or neither; and [`NOT_BACK`].
    pub flight: u32,
    /// The road as it is without a tube's sill.
    pub under: [V3; PARTS + 1],
}

impl Row {
    /// The row on a stretch at `t`.
    fn on(r: &Recipe, path: &Spline, way: usize, part: usize, s: &Stretch, t: f32) -> Row {
        let at = |t: f32| sub(along(path, s.from, s.to, t), [0.0, 0.0, ABOVE]);
        let (a, b): (&Knot, &Knot) = (r.point(s.from).unwrap(), r.point(s.to).unwrap());
        let ahead = unit(sub(at(t + 0.01), at(t - 0.01)));
        let level = unit(cross(ahead, [0.0, 0.0, 1.0]));
        let between = |x: f32, y: f32| x + (y - x) * soft(t);
        let lean = between(a.lean, b.lean).to_radians();
        let up = cross(level, ahead);
        let right = sub(times(level, lean.cos()), times(up, lean.sin()));
        let (at, half) = (at(t), between(a.width, b.width) / 2.0);
        let road = std::array::from_fn(|k| add(at, times(right, (k as f32 / PARTS as f32 * 2.0 - 1.0) * half)));
        Row {
            at,
            out: level,
            ahead,
            half,
            walls: std::array::from_fn(|s| between(a.walls[s], b.walls[s]).max(0.0)),
            road,
            under: road,
            inside: [false; PARTS + 1],
            open: [false; 2],
            foot: [FOOT; 2],
            far: 0.0,
            way,
            stretch: s.of,
            part,
            t,
            joined: false,
            bridge: false,
            ring: None,
            flight: 0,
        }
    }

    fn side(s: usize) -> f32 {
        [-1.0, 1.0][s]
    }

    /// A place on the road, from its left edge (0) to its right (1).
    fn across(&self, u: f32) -> V3 {
        let (k, f) = span_of(u);
        if f == 0.0 { self.road[k] } else { add(self.road[k], times(sub(self.road[k + 1], self.road[k]), f)) }
    }

    /// The arch of a tunnel that is so high over the middle, from the top of the left wall to that of the right; and so far over it.
    fn arch(&self, roof: f32, over: f32) -> [V3; ARCH + 1] {
        if let Some(ring) = &self.ring {
            return std::array::from_fn(|k| ring[RING - 1 - k]);
        }
        let tops = [self.top(0), self.top(1)];
        let up = (self.road[PARTS / 2][2] + roof - (tops[0][2] + tops[1][2]) / 2.0).max(12.0);
        std::array::from_fn(|k| {
            let u = k as f32 / ARCH as f32;
            let p = add(tops[0], times(sub(tops[1], tops[0]), u));
            // (The outside begins where the walls end: no gap there.)
            let bow = (u * std::f32::consts::PI).sin().max(0.0);
            [p[0], p[1], p[2] + up * bow.powf(0.7) + if k == 0 || k == ARCH { 0.0 } else { over }]
        })
    }

    fn edge(&self, s: usize) -> V3 {
        self.road[s * PARTS]
    }

    fn top(&self, s: usize) -> V3 {
        if let Some(ring) = &self.ring {
            return ring[[RING - 1, PARTS + 1][s]];
        }
        let h = self.walls[s];
        add(add(self.edge(s), times(self.out, Row::side(s) * h * WALL_OUT)), [0.0, 0.0, h])
    }

    /// From the middle to the bank's foot, level.
    fn reach(&self) -> f32 {
        self.half + self.walls[0].max(self.walls[1]) * WALL_OUT + FOOT
    }

    fn lowest(&self) -> f32 {
        if let Some(ring) = &self.ring {
            return ring.iter().fold(f32::MAX, |l, p| l.min(p[2])) - SHELL;
        }
        self.edge(0)[2].min(self.edge(1)[2])
    }

    /// The places round it, as of a tube, with a tunnel's shape.
    fn round(&self, roof: f32) -> [V3; RING] {
        self.ring.unwrap_or_else(|| {
            let arch = self.arch(roof, 0.0);
            std::array::from_fn(|k| if k <= PARTS { self.road[k] } else { arch[RING - 1 - k] })
        })
    }

    /// A tube's outside, all round it.
    fn shell(&self, roof: f32) -> [V3; RING] {
        let ring = self.round(roof);
        let middle = times(ring.iter().fold([0.0; 3], |a, &p| add(a, p)), 1.0 / RING as f32);
        ring.map(|p| add(p, times(unit(sub(p, middle)), SHELL)))
    }
}

/// Of a place across the road (0 to 1): the face it is on, and how far across that.
fn span_of(u: f32) -> (usize, f32) {
    let x = u * PARTS as f32;
    let k = (x as usize).min(PARTS - 1);
    // (An edge is one: no rounding there.)
    if (x - x.round()).abs() < 1e-4 && x.round() as usize <= k { (k, 0.0) } else { (k, x - k as f32) }
}

fn soft(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

pub(crate) fn flat(a: V3, b: V3) -> f32 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

/// The rows of all ways, one way after the other: the round, whose last row the first follows, and the side roads, whose last rows lie
/// on the round again.
struct Roads {
    rows: Vec<Row>,
    ways: Vec<std::ops::Range<usize>>,
    /// How long the round is.
    round: f32,
}

/// Where a place is beside a road: so far outside its edge (below 0: on it), and the road's height there.
#[derive(Clone, Copy)]
struct Beside {
    out: f32,
    height: f32,
    /// See [`Roads::level`].
    level: f32,
}

impl Roads {
    fn new(r: &Recipe, path: &Spline) -> Roads {
        const STEP: f32 = 75.0;
        let ways = r.ways();
        let steps = |s: &Stretch| {
            let at = |i: usize| along(path, s.from, s.to, i as f32 / 16.0);
            let long: f32 = (0..16).map(|i| length(sub(at(i + 1), at(i)))).sum();
            ((long / STEP).ceil() as usize).clamp(4, 40)
        };
        // (And a row where a strip begins or ends.)
        let rows = |s: &Stretch| {
            let mut all: Vec<f32> = (0..steps(s)).map(|i| i as f32 / steps(s) as f32).collect();
            for t in r.bed(s).strips.iter().flat_map(|s| s.along) {
                if t < 0.995 && all.iter().all(|a| (a - t).abs() > 0.005) {
                    all.push(t);
                }
            }
            all.sort_by(f32::total_cmp);
            all
        };
        let mut at: Vec<Vec<Vec<f32>>> = ways.iter().map(|w| w.iter().map(rows).collect()).collect();
        let mut out = Roads::with(r, path, &ways, &at);
        if ways.len() == 1 {
            return out;
        }
        // Which edges are on another road; and a row more just where one comes out of it: there both walls begin. (Said once and kept:
        // an edge that only just touches must not be on the road here and beside it there.)
        let key = |a: &Row, t: f32| (a.way, a.part, t.to_bits());
        let near: Vec<Vec<usize>> = (0..out.rows.len()).map(|i| out.near(i)).collect();
        let on = |near: &[usize], row: &Row, side: usize| out.beside(near, row, row.edge(side)).is_some_and(|b| b.out < -0.5);
        let mut open: Vec<[bool; 2]> = out.rows.iter().zip(&near).map(|(row, near)| [0, 1].map(|s| on(near, row, s))).collect();
        let first = open.clone();
        let mut more = vec![];
        for i in 0..out.rows.len() {
            let Some(next) = out.next(i) else { continue };
            let a = &out.rows[i];
            let end = if out.rows[next].part == a.part && out.rows[next].t > a.t { out.rows[next].t } else { 1.0 };
            for side in 0..2 {
                if first[i][side] == first[next][side] {
                    continue;
                }
                let row = |t: f32| Row { joined: a.joined, ..Row::on(r, path, a.way, a.part, &ways[a.way][a.part], t) };
                let (mut x, mut y) = (a.t, end);
                for _ in 0..12 {
                    let half = (x + y) / 2.0;
                    if on(&near[i], &row(half), side) == first[i][side] { x = half } else { y = half }
                }
                // (On the side where the wall is. As good as at one of the rows there are: that one has the wall.)
                let t = if first[i][side] { y } else { x };
                if t - a.t < 0.003 {
                    open[i][side] = false;
                } else if end - t < 0.003 {
                    open[next][side] = false;
                } else {
                    let row = row(t);
                    more.push((a.way, a.part, t, [0, 1].map(|s| s != side && on(&near[i], &row, s))));
                }
            }
        }
        let mut open: HashMap<(usize, usize, u32), [bool; 2]> = out.rows.iter().zip(open).map(|(a, o)| (key(a, a.t), o)).collect();
        for (way, part, t, o) in more {
            at[way][part].push(t);
            open.insert((way, part, t.to_bits()), o);
        }
        for t in at.iter_mut().flatten() {
            t.sort_by(f32::total_cmp);
            t.dedup();
        }
        out = Roads::with(r, path, &ways, &at);
        for row in &mut out.rows {
            row.open = open[&key(row, row.t)];
        }
        out.meet();
        out
    }

    fn with(r: &Recipe, path: &Spline, ways: &[Vec<Stretch>], at: &[Vec<Vec<f32>>]) -> Roads {
        let mut out = Roads { rows: vec![], ways: vec![], round: 0.0 };
        for (w, way) in ways.iter().enumerate() {
            let first = out.rows.len();
            for (part, s) in way.iter().enumerate() {
                out.rows.extend(at[w][part].iter().map(|&t| Row::on(r, path, w, part, s, t)));
            }
            if w > 0 {
                out.rows.push(Row::on(r, path, w, way.len() - 1, way.last().unwrap(), 1.0));
            }
            for i in first + 1..out.rows.len() {
                out.rows[i].far = out.rows[i - 1].far + length(sub(out.rows[i].at, out.rows[i - 1].at));
            }
            out.ways.push(first..out.rows.len());
        }
        let last = &out.rows[out.ways[0].end - 1];
        out.round = last.far + length(sub(out.rows[0].at, last.at));
        out.join();
        out
    }

    /// How far a row's middle is over or under the nearest of these rows' road, without what that one's lean makes of it.
    fn parted(&self, i: usize, of: &[usize]) -> f32 {
        let a = &self.rows[i];
        let Some(b) = of.iter().map(|&j| &self.rows[j]).min_by(|x, y| flat(x.at, a.at).total_cmp(&flat(y.at, a.at))) else { return 0.0 };
        let by = sub(a.at, b.at);
        let on = b.at[2] + (by[0] * b.ahead[0] + by[1] * b.ahead[1]) * b.ahead[2];
        ((a.at[2] - on).abs() - (b.edge(0)[2] - b.edge(1)[2]).abs() / 2.0).max(0.0)
    }

    /// Where side roads are beside the round: until the two are apart for the first time, and from the last time on.
    fn join(&mut self) {
        for w in 1..self.ways.len() {
            let way = self.ways[w].clone();
            let apart = |i: usize| {
                let a = &self.rows[i];
                let round: Vec<usize> = self.near(i).into_iter().filter(|&j| self.rows[j].way == 0).collect();
                round.iter().all(|&j| flat(a.at, self.rows[j].at) > a.half + self.rows[j].half + 2.0 * FOOT) || self.parted(i, &round) > PARTED
            };
            let from = way.clone().find(|&i| apart(i)).unwrap_or(way.end);
            let to = way.clone().rev().find(|&i| apart(i)).unwrap_or(way.start);
            for i in way {
                self.rows[i].joined = i < from || i > to;
            }
        }
    }

    /// The row after this one on its way.
    fn next(&self, i: usize) -> Option<usize> {
        let way = &self.ways[self.rows[i].way];
        if i + 1 < way.end { Some(i + 1) } else { (self.rows[i].way == 0).then_some(way.start) }
    }

    /// Rows of other ways that this one could have to do with.
    fn near(&self, i: usize) -> Vec<usize> {
        let a = &self.rows[i];
        (0..self.rows.len()).filter(|&j| self.rows[j].way != a.way && flat(a.at, self.rows[j].at) < a.half + self.rows[j].half + 420.0).collect()
    }

    /// Two that are farther apart in height go over one another.
    fn level(a: &Row, b: &Row) -> f32 {
        if (a.way == 0 || a.joined) && (b.way == 0 || b.joined) { LEVEL_JOINED } else { LEVEL }
    }

    /// Where a place of a row is beside the road that these rows begin parts of: the nearest one at about the same height.
    fn beside(&self, near: &[usize], row: &Row, p: V3) -> Option<Beside> {
        let level = |a: V3, b: V3| a[0] * b[0] + a[1] * b[1];
        let mut best: Option<Beside> = None;
        for &i in near {
            let Some(j) = self.next(i) else { continue };
            let (a, b) = (&self.rows[i], &self.rows[j]);
            let (from, to) = (level(sub(p, a.at), a.ahead), level(sub(b.at, p), b.ahead));
            if from < -0.01 || to < -0.01 || from + to <= 0.0 {
                continue;
            }
            let t = (from / (from + to)).clamp(0.0, 1.0);
            let mix = |x: f32, y: f32| x + (y - x) * t;
            let at: V3 = std::array::from_fn(|k| mix(a.at[k], b.at[k]));
            // (A road that leans is narrower from above.)
            let wide = |r: &Row| flat(r.edge(0), r.edge(1)) / 2.0;
            let (out, half) = (unit(std::array::from_fn(|k| mix(a.out[k], b.out[k]))), mix(wide(a), wide(b)));
            let aside = level(sub(p, at), out);
            // (Beyond the edge it is as high as at the edge.)
            let edges: [f32; 2] = std::array::from_fn(|s| mix(a.edge(s)[2], b.edge(s)[2]));
            let found = Beside { out: aside.abs() - half, height: edges[0] + (edges[1] - edges[0]) * ((aside / half.max(1.0)).clamp(-1.0, 1.0) + 1.0) / 2.0, level: Roads::level(row, a) };
            if (found.height - p[2]).abs() < Roads::level(row, a) && best.is_none_or(|b| found.out < b.out) {
                best = Some(found);
            }
        }
        best
    }

    /// Side roads and the roads they meet are made to fit.
    fn meet(&mut self) {
        /// The side road comes up to the round's height within so much of its edge.
        const EASE: f32 = 140.0;
        let near: Vec<Vec<usize>> = (0..self.rows.len()).map(|i| self.near(i)).collect();
        // Heights: each to the roads before it, which have theirs already.
        for i in self.ways[0].end..self.rows.len() {
            let w = self.rows[i].way;
            let before: Vec<usize> = near[i].iter().copied().filter(|&j| self.rows[j].way < w).collect();
            let one = 1.0 - soft((self.parted(i, &before) - PARTS_FROM) / (PARTED - PARTS_FROM));
            for k in 0..=PARTS {
                let p = self.rows[i].road[k];
                let Some(b) = self.beside(&before, &self.rows[i], p) else { continue };
                let to = b.height - SINK * w as f32;
                let much = (1.0 - soft(b.out / EASE)) * (1.0 - soft(((b.height - p[2]).abs() / b.level - 0.55) / 0.45)) * one;
                let row = &mut self.rows[i];
                row.road[k][2] += (to - p[2]) * much;
                // (Under the other it is still there where the two are no longer one.)
                row.inside[k] = b.out < -1.0 && one > 0.99;
            }
        }
        // Walls and banks.
        for i in 0..self.rows.len() {
            for s in 0..2 {
                let (edge, top, out) = (self.rows[i].edge(s), self.rows[i].top(s), times(self.rows[i].out, Row::side(s)));
                // The other road's bank gets half of the room between them.
                let gap = (0..=28).map(|k| k as f32 * 5.0).find(|&d| {
                    let p = add(top, times(out, d));
                    self.beside(&near[i], &self.rows[i], [p[0], p[1], edge[2]]).is_some_and(|b| b.out < 0.0)
                });
                let row = &mut self.rows[i];
                row.foot[s] = gap.map_or(FOOT, |g| (g / 2.0).min(FOOT));
            }
        }
        // Where the wall of one begins that of the other does: in the very same place, or there would be a crack between them.
        let begins = |i: usize, s: usize| {
            let before = (i > self.ways[self.rows[i].way].start).then(|| i - 1);
            !self.rows[i].open[s] && before.into_iter().chain(self.next(i)).any(|j| self.rows[j].open[s])
        };
        let all: Vec<(usize, usize)> = (0..self.rows.len()).flat_map(|i| [(i, 0), (i, 1)]).filter(|&(i, s)| begins(i, s)).collect();
        for &(i, s) in &all {
            let here = self.rows[i].edge(s);
            let same = all.iter().filter(|o| self.rows[o.0].way < self.rows[i].way).map(|&(j, t)| self.rows[j].edge(t)).filter(|&p| flat(p, here) < 30.0 && (p[2] - here[2]).abs() < LEVEL);
            if let Some(p) = same.min_by(|a, b| flat(*a, here).total_cmp(&flat(*b, here))) {
                self.rows[i].road[s * PARTS] = p;
            }
        }
    }

    /// The tubes one flies in without weight. What can't be one is said, and taken out of the recipe; what is one has no strips, and
    /// the road behind it gives a pod its weight back too, that was wrecked in there and goes on behind it.
    fn tubes(&mut self, r: &mut Recipe, problems: &mut Vec<Problem>) {
        let ways = r.ways();
        for (w, way) in ways.iter().enumerate() {
            let mut from = 0;
            while from < way.len() {
                let last = (from..way.len()).take_while(|&p| r.bed(&way[p]).flies).last();
                let Some(last) = last else {
                    from += 1;
                    continue;
                };
                let parts = from..last + 1;
                from = last + 1;
                let rows: Vec<usize> = self.ways[w].clone().filter(|&i| parts.contains(&self.rows[i].part) && self.rows[i].t < 1.0).collect();
                // (With the first row behind it, which is still the road's.)
                let all: Vec<usize> = rows.iter().copied().chain(self.next(*rows.last().unwrap())).collect();
                let far = |k: usize| all[..=k].windows(2).map(|i| length(sub(self.rows[i[1]].at, self.rows[i[0]].at))).sum::<f32>();
                let far: Vec<f32> = (0..all.len()).map(far).collect();
                let long = far[all.len() - 1];
                let wrong = if w == 0 && (parts.start == 0 || parts.end == way.len()) {
                    Some("Pods can't fly without weight on the stretches before and after the start.".into())
                } else if all.iter().any(|&i| self.rows[i].open.contains(&true) || self.rows[i].joined) {
                    Some("Where a side road leaves or comes back pods can't fly without weight.".into())
                } else if long < SHORTEST {
                    Some(format!("It is only {long:.0} long: to fly without weight and land again takes {SHORTEST:.0}."))
                } else {
                    None
                };
                if let Some(text) = wrong {
                    problems.push(Problem { at: Some(way[parts.start].of), thing: None, text, stops: false, fault: Fault::Other });
                    parts.for_each(|p| r.bed_mut(&way[p]).flies = false);
                    continue;
                }

                // Which way is up all along it: turned as little as can be from one row to the next, and what is wrong at the end then
                // is spread over the round part.
                let up_at = |row: &Row| unit(cross(unit(cross(row.ahead, [0.0, 0.0, 1.0])), row.ahead));
                let mut ups = vec![up_at(&self.rows[all[0]])];
                for &i in &all[1..] {
                    let (ahead, was) = (self.rows[i].ahead, *ups.last().unwrap());
                    ups.push(unit(sub(was, times(ahead, dot(was, ahead)))));
                }
                let end = &self.rows[*all.last().unwrap()];
                let (is, wants) = (*ups.last().unwrap(), up_at(end));
                let turn = dot(cross(is, wants), end.ahead).atan2(dot(is, wants));
                let next = ways[w].get(parts.end).or(ways[w].first().filter(|_| w == 0));
                let after = next.map_or(0.0, |s| r.bed(s).roof);
                let mut rings = vec![];
                for (k, &i) in rows.iter().enumerate() {
                    let row = &self.rows[i];
                    let (here, then) = (r.bed(&way[row.part]).roof, if row.part + 1 < parts.end { r.bed(&way[row.part + 1]).roof } else { after });
                    let as_tunnel = row.round(roof_between(here, then, row.t));
                    let left = long - far[k];
                    let much = soft(far[k] / ROUNDS) * soft((left - FLOOR) / LEVELS);
                    let (s, c) = (turn * soft((far[k] - ROUNDS) / (long - ROUNDS - LANDS))).sin_cos();
                    let up = add(times(ups[k], c), times(cross(row.ahead, ups[k]), s));
                    let (right, middle) = (cross(row.ahead, up), add(row.at, [0.0, 0.0, ABOVE]));
                    let ring: [V3; RING] = std::array::from_fn(|j| {
                        let (s, c) = ((j as f32 - (PARTS / 2) as f32) / RING as f32 * std::f32::consts::TAU).sin_cos();
                        let on = add(middle, add(times(right, s * row.half), times(up, -c * row.half)));
                        add(as_tunnel[j], times(sub(on, as_tunnel[j]), much))
                    });
                    let sill = SILL * soft((LANDS - left) / LEVELS) * soft(left / DOWN);
                    rings.push((ring, sill, if left > LANDS { FLY } else { LAND | NOT_BACK }));
                }
                for (&i, (mut ring, sill, flight)) in rows.iter().zip(rings) {
                    let row = &mut self.rows[i];
                    row.under = std::array::from_fn(|k| ring[k]);
                    ring[..=PARTS].iter_mut().for_each(|p| p[2] += sill);
                    row.road = std::array::from_fn(|k| ring[k]);
                    (row.ring, row.flight) = (Some(ring), flight);
                }
                parts.clone().for_each(|p| r.bed_mut(&way[p]).strips.clear());
                for s in ways.iter().flatten().filter(|s| s.from == way[parts.end - 1].to) {
                    let bed = r.bed_mut(s);
                    bed.ground |= LAND;
                    bed.strips.iter_mut().for_each(|s| s.ground |= LAND);
                }
            }
        }
    }

    /// Where stretches come over or into one another.
    fn crossings(&mut self, r: &Recipe, problems: &mut Vec<Problem>) {
        let ways = r.ways();
        let roof = |row: &Row| r.bed(&ways[row.way][row.part]).roof;
        let mut over = vec![false; self.rows.len()];
        let mut said: Vec<usize> = vec![];
        for i in 0..self.rows.len() {
            for j in 0..i {
                let (a, b) = (&self.rows[i], &self.rows[j]);
                let (between, wide) = (flat(a.at, b.at), a.half + b.half + 2.0 * 20.0);
                if between >= wide {
                    continue;
                }
                let of_one = if a.way == b.way {
                    let apart = (a.far - b.far).abs();
                    let apart = if a.way == 0 { apart.min(self.round - apart) } else { apart };
                    apart < 2.0 * wide
                } else {
                    // (`a` is on the later way, so on a side road. They are one where it leaves and where it comes back.)
                    a.joined && (b.way == 0 || b.joined) && (a.at[2] - b.at[2]).abs() < LEVEL_JOINED
                };
                if of_one {
                    continue;
                }
                let (high, k, low) = if a.at[2] > b.at[2] { (a, i, b) } else { (b, j, a) };
                let up = high.lowest() - low.at[2];
                if up > BELOW {
                    over[k] = true;
                }
                // (Over a tunnel: over its outside.)
                let need = match &low.ring {
                    Some(ring) => ring.iter().fold(f32::MIN, |h, p| h.max(p[2])) - low.at[2] + SHELL + 24.0,
                    None if roof(low) > 0.0 => roof(low) + SHELL + 24.0,
                    None => 90.0,
                };
                if up < need && !said.contains(&high.stretch) {
                    let aside = times(unit([high.at[0] - low.at[0], high.at[1] - low.at[1], 0.0]), wide - between);
                    let aside = [aside[0], aside[1]];
                    said.push(high.stretch);
                    let text = if up > BELOW { format!("It goes over another stretch, but only {up:.0} above it: it has to be {need:.0}.") } else { "It runs into another stretch.".into() };
                    problems.push(Problem { at: Some(high.stretch), thing: None, text, stops: false, fault: Fault::Over { low: low.stretch, up, need, aside } });
                }
            }
        }
        for way in self.ways.clone() {
            for i in way.clone() {
                let before = if i > way.start { i - 1 } else if self.rows[i].way == 0 { way.end - 1 } else { i };
                // (A tube has no banks either: it is a pipe.)
                let free = |i: usize| over[i] || self.rows[i].ring.is_some();
                self.rows[i].bridge = free(i) || free(before) || self.next(i).is_some_and(free);
            }
        }
        for w in 1..self.ways.len() {
            let mut rows = self.ways[w].clone();
            if rows.all(|i| self.rows[i].joined) {
                problems.push(Problem { at: Some(self.rows[self.ways[w].start].stretch), thing: None, text: "This side road never gets away from the round: pull its points farther out.".into(), stops: false, fault: Fault::NeverApart(w - 1) });
            }
        }
    }
}

/// How high a tunnel is between two points, if the next stretch has one too it goes over into the height of that.
fn roof_between(here: f32, next: f32, t: f32) -> f32 {
    if next > 0.0 { here + (next - here) * soft(t) } else { here }
}

/// The land: heights at the corners of square fields.
struct Land {
    low: [f32; 2],
    field: f32,
    many: [usize; 2],
    heights: Vec<f32>,
}

/// Smooth numbers from 0 to 1, always the same for the same place.
fn hilly(x: f32, y: f32) -> f32 {
    let corner = |i: i32, j: i32| {
        let h = (i.wrapping_mul(0x1F1F_1F1F) ^ j.wrapping_mul(0x5F35_6495)) as u32;
        let h = (h ^ h >> 15).wrapping_mul(0x2C1B_3C6D);
        ((h ^ h >> 13) & 0xFFFF) as f32 / 65535.0
    };
    let one = |x: f32, y: f32| {
        let (i, j) = (x.floor(), y.floor());
        let (u, v) = (soft(x - i), soft(y - j));
        let c = |a: i32, b: i32| corner(i as i32 + a, j as i32 + b);
        (c(0, 0) * (1.0 - u) + c(1, 0) * u) * (1.0 - v) + (c(0, 1) * (1.0 - u) + c(1, 1) * u) * v
    };
    0.7 * one(x / 900.0, y / 900.0) + 0.3 * one(x / 380.0 + 7.3, y / 380.0 - 3.1)
}

impl Land {
    fn new(rows: &[Row], hills: f32) -> Land {
        let far = |k: usize, top: bool| rows.iter().map(|r| if top { r.at[k] } else { -r.at[k] }).fold(f32::MIN, f32::max) + MARGIN;
        let low = [-far(0, false), -far(1, false)].map(f32::floor);
        let wide = [far(0, true) - low[0], far(1, true) - low[1]];
        // (Large tracks get larger fields: the game has to draw them.)
        let field = (wide[0] * wide[1] / 2400.0).sqrt().max(200.0).ceil();
        let many = wide.map(|w| (w / field).ceil() as usize);
        let mut heights = vec![];
        for j in 0..=many[1] {
            for i in 0..=many[0] {
                let p = [low[0] + i as f32 * field, low[1] + j as f32 * field, 0.0];
                let (mut sum, mut all, mut most, mut near) = (0.0, 0.0, f32::MAX, f32::MAX);
                for r in rows {
                    let d = flat(p, r.at);
                    let w = (d * d + 150.0 * 150.0).powi(-2);
                    (sum, all) = (sum + w * r.lowest(), all + w);
                    near = near.min(d - r.reach());
                    // (So all corners of a field that the road touches are below it.)
                    if d < r.reach() + 1.5 * field {
                        most = most.min(r.lowest() - BELOW);
                    }
                }
                let away = soft((near - field) / 1300.0);
                let z = sum / all - BELOW + away * hills * (0.3 + 1.4 * hilly(p[0], p[1]));
                heights.push(z.min(most).round());
            }
        }
        Land { low, field, many, heights }
    }

    fn height(&self, i: usize, j: usize) -> f32 {
        self.heights[j * (self.many[0] + 1) + i]
    }

    fn corner(&self, i: usize, j: usize) -> V3 {
        [self.low[0] + i as f32 * self.field, self.low[1] + j as f32 * self.field, self.height(i, j)]
    }

    fn at(&self, p: V3) -> f32 {
        let part = |k: usize| ((p[k] - self.low[k]) / self.field).clamp(0.0, self.many[k] as f32 - 0.001);
        let (x, y) = (part(0), part(1));
        let (i, j) = (x as usize, y as usize);
        let (u, v) = (x - i as f32, y - j as f32);
        let h = |a: usize, b: usize| self.height(i + a, j + b);
        // (Each field is two triangles.)
        if u > v { h(0, 0) + u * (h(1, 0) - h(0, 0)) + v * (h(1, 1) - h(1, 0)) } else { h(0, 0) + v * (h(0, 1) - h(0, 0)) + u * (h(1, 1) - h(0, 1)) }
    }

    /// Which way the land looks at a corner.
    fn up(&self, i: usize, j: usize) -> V3 {
        let (a, b) = (self.height(i.saturating_sub(1), j), self.height((i + 1).min(self.many[0]), j));
        let (c, d) = (self.height(i, j.saturating_sub(1)), self.height(i, (j + 1).min(self.many[1])));
        unit([a - b, c - d, 2.0 * self.field])
    }
}

/// A corner of a face: where it is, which dot of the picture, how light.
#[derive(Clone, Copy)]
struct Corner {
    at: V3,
    dots: [f32; 2],
    light: f32,
    /// So many times the red, green and blue the texture has elsewhere.
    tint: V3,
}

/// How much light falls on something that looks this way; 1 on level ground.
pub(crate) fn light(n: V3) -> f32 {
    let sun = unit([0.45, -0.35, 0.82]);
    (0.5 + 0.61 * dot(n, sun).max(0.0)).min(1.12)
}

/// The faces of one mesh.
#[derive(Default)]
struct Faces4(Vec<[Corner; 4]>);

/// A texture ready for use.
struct Cloth<'a> {
    coat: &'a Coat,
    material: Id,
    /// How large a dot is here.
    dot: f32,
    /// The picture is the same again after so many dots across and along the road, turned over or not.
    again: [f32; 2],
    /// A vertex's numbers for a dot, across and along.
    st: [f32; 2],
    named: Named,
}

/// A texture that runs: each step is one picture, so it must be the same again after one, not turned over.
fn running(look: &Look, runs: [f32; 2]) -> Look {
    let mut l = look.clone();
    for k in (0..2).filter(|&k| runs[k] != 0.0) {
        for t in l.texture.tiles.iter_mut().flatten() {
            t[0] &= !(1 << (4 - 4 * k));
        }
    }
    l
}

/// What makes a texture run, as in the originals: from 0 to 1 or back in the time one picture takes, again and again.
fn runs(track: &mut Track, material: Id, runs: [f32; 2]) -> Vec<Id> {
    let run = |(k, &v): (usize, &f32)| {
        let long = 1.0 / v.abs();
        let words = repeating(0x1100_001B + k as u32, long);
        let values = Values::Numbers(if v > 0.0 { vec![0.0, 1.0] } else { vec![1.0, 0.0] });
        track.add(Item::Anim(Anim { words, times: vec![0.0, long], values, target: Some(material.into()) }))
    };
    runs.iter().enumerate().filter(|r| *r.1 != 0.0).map(run).collect()
}

fn cloth<'a>(track: &mut Track, coat: &'a Coat, named: &Named) -> Cloth<'a> {
    /// The bits of a material's first word for normals instead of colours, and for one side only (`change::texture`).
    const LIT: u32 = 1;
    const ONE_SIDE: u32 = 8;
    let l = &running(&coat.look, named.lies(named.runs));
    let lies = |[s, t]: [f32; 2]| if named.turns % 2 == 1 { [t, s] } else { [s, t] };
    let t = &l.texture;
    let material = material_of(track, &Look { words: l.words & !LIT | ONE_SIDE, ..l.clone() });
    let scale = [t.words[0] >> 16, t.words[0] & 0xFFFF].map(|s| s.max(1) as f32);
    let masks = t.tiles[0].map_or([6, 6], |w| [w[1] >> 24 & 0xF, w[1] >> 16 & 0xF]);
    Cloth { coat, material, dot: coat.dot * named.size.clamp(0.05, 50.0), again: lies(masks.map(|m| 2.0 * (1u32 << m) as f32)), st: lies(scale.map(|s| 32.0 * 65536.0 / s)), named: *named }
}

/// A material with this look.
pub(crate) fn material_of(track: &mut Track, l: &Look) -> Id {
    let t = &l.texture;
    let tiles = t.tiles.map(|w| w.map(|w| track.add(Item::Tile(w))));
    let texture = track.add(Item::Texture(Texture {
        flags: t.flags,
        size4: t.size4,
        word8: t.word8,
        format: t.format,
        half_e: t.half_e,
        width: t.width,
        height: t.height,
        words: t.words,
        tiles,
        word34: t.word34,
        index: t.index,
        word3c: t.word3c,
    }));
    let drawing = l.drawing.map(|d| track.add(Item::Drawing(d)));
    track.add(Item::Material(Material { words: [l.words, 0], texture: Some(texture), drawing }))
}

fn whole(p: V3) -> [i16; 3] {
    p.map(|c| c.round().clamp(-32768.0, 32767.0) as i16)
}

/// The model being made.
struct Work {
    track: Track,
    root: Vec<Option<Id>>,
    surfaces: HashMap<[u32; 15], Id>,
}

impl Work {
    /// The same, but only seen.
    fn seen(&mut self, faces: &Faces4, cloth: &Cloth) -> Option<Id> {
        let id = self.mesh(faces, cloth, PLAIN)?;
        let Item::Mesh(m) = self.track.item_mut(id) else { unreachable!() };
        (m.points, m.groups) = (None, 0);
        Some(id)
    }

    /// The same, but only solid.
    fn felt(&mut self, faces: &Faces4, cloth: &Cloth, ground: [u32; 15]) -> Option<Id> {
        let id = self.mesh(faces, cloth, ground)?;
        let Item::Mesh(m) = self.track.item_mut(id) else { unreachable!() };
        m.seen = None;
        Some(id)
    }

    /// A piece that is seen and solid.
    fn mesh(&mut self, faces: &Faces4, cloth: &Cloth, ground: [u32; 15]) -> Option<Id> {
        // (Of the picture's repeats the ones around 0, since the numbers of a vertex don't go far.)
        let shift: [f32; 2] = std::array::from_fn(|k| {
            let all = faces.0.iter().flatten().map(|c| c.dots[k]);
            let (low, high) = all.fold((f32::MAX, f32::MIN), |(l, h), d| (l.min(d), h.max(d)));
            ((low + high) / 2.0 / cloth.again[k]).round() * cloth.again[k]
        });
        let (mut points, mut corners): (Vec<[i16; 3]>, Vec<[Vertex; 3]>) = (vec![], vec![]);
        for f in &faces.0 {
            let v = f.map(|c| {
                let colour = std::array::from_fn::<_, 3, _>(|k| (cloth.coat.colour[k] * c.tint[k] * c.light * 255.0).round().clamp(0.0, 255.0) as u8);
                let st = cloth.named.lies(std::array::from_fn(|k| (c.dots[k] - shift[k]) * cloth.st[k]));
                Vertex {
                    place: whole(c.at),
                    flag: 0,
                    st: st.map(|v| v.round().clamp(-32768.0, 32767.0) as i16),
                    colour: [colour[0], colour[1], colour[2], 255],
                }
            });
            for t in [[v[0], v[1], v[2]], [v[0], v[2], v[3]]] {
                let [a, b, c] = t.map(|v| v.place.map(f32::from));
                if length(cross(sub(b, a), sub(c, a))) > 0.5 {
                    points.extend(t.map(|v| v.place));
                    corners.push(t);
                }
            }
        }
        if corners.is_empty() {
            return None;
        }
        let surface = (ground != PLAIN).then(|| *self.surfaces.entry(ground).or_insert_with(|| self.track.add(Item::Surface(Surface { words: ground, trigger: None }))));
        let mut mesh = Mesh {
            material: Some(cloth.material),
            surface,
            bounds: [0.0; 6],
            groups: corners.len() as u16,
            faces: Faces::Triangles,
            lengths: None,
            other: None,
            points: Some(points),
            seen: Some(seen(&corners)),
            word: 0,
        };
        crate::change::fit_mesh(&mut mesh);
        Some(self.track.add(Item::Mesh(mesh)))
    }

    /// These pieces in a group of their own, there in all zones and courses.
    fn group(&mut self, meshes: &[Id]) {
        if !meshes.is_empty() {
            let id = group_node(&mut self.track, meshes);
            self.root.push(Some(id));
        }
    }
}

pub(crate) fn group_node(track: &mut Track, meshes: &[Id]) -> Id {
    let boxes: Vec<[f32; 6]> = meshes.iter().map(|&m| track.mesh(m).unwrap().bounds).collect();
    let bounds = std::array::from_fn(|k| boxes.iter().map(|b| b[k]).reduce(if k < 3 { f32::min } else { f32::max }).unwrap());
    let node = Node { flags: [u32::MAX; 2], halves: [0; 2], word: 0, children: meshes.iter().map(|&m| Some(m)).collect(), shape: Shape::Group { bounds, lists: [0; 2] } };
    track.add(Item::Node(node))
}

/// Vertices and a list for the chip, which has room for 32 at a time.
pub(crate) fn seen(corners: &[[Vertex; 3]]) -> Seen {
    let mut out = Seen { vertices: vec![], list: vec![] };
    let (mut room, mut faces): (Vec<Vertex>, Vec<[u8; 3]>) = (vec![], vec![]);
    let mut full = |room: &mut Vec<Vertex>, faces: &mut Vec<[u8; 3]>| {
        out.list.push(Draw::Vertices { first: out.vertices.len() as u32, count: room.len() as u8, to: 0 });
        out.vertices.append(room);
        out.list.extend(faces.chunks(2).map(|f| if let [a, b] = *f { Draw::Two(a, b) } else { Draw::One(f[0]) }));
        faces.clear();
    };
    for t in corners {
        if room.len() + t.iter().filter(|v| !room.contains(v)).count() > 32 {
            full(&mut room, &mut faces);
        }
        faces.push(t.map(|v| {
            room.iter().position(|r| *r == v).unwrap_or_else(|| {
                room.push(v);
                room.len() - 1
            }) as u8
        }));
    }
    full(&mut room, &mut faces);
    out
}

/// A part of another track, with all it needs, put into this one.
pub fn graft(from: &Track, id: Id, to: &mut Track) -> Id {
    copied_part(from, id, to, &mut Shared::new())
}

/// The same for several parts that may have something in common: that is put in once.
pub(crate) fn copied_part(from: &Track, id: Id, to: &mut Track, made: &mut Shared) -> Id {
    if let Some(&there) = made.get(&(std::ptr::from_ref(from), id)) {
        return there;
    }
    let mut item = from.item(id).clone();
    let mut other = |id: Option<Id>| id.map(|id| copied_part(from, id, to, made));
    match &mut item {
        Item::Node(n) => n.children.iter_mut().for_each(|c| *c = other(*c)),
        Item::Mesh(m) => {
            (m.material, m.surface) = (other(m.material), other(m.surface));
            m.other = None;
        }
        Item::Material(m) => (m.texture, m.drawing) = (other(m.texture), other(m.drawing)),
        Item::Texture(t) => t.tiles = t.tiles.map(other),
        // (What a trigger moves stays behind.)
        Item::Surface(s) => s.trigger = None,
        Item::Tile(_) | Item::Drawing(_) | Item::Trigger(_) | Item::Anim(_) | Item::Raw(_) => {}
    }
    let new = to.add(item);
    made.insert((std::ptr::from_ref(from), id), new);
    new
}

/// How the view comes down to the start before a race: ten places, as the originals have, seen from the first point ahead and to the
/// right; and the way of what it looks at. As on the training course.
fn flight(first: &Row, land: &Land) -> (Spline, [V3; 2]) {
    let place = |ahead: f32, right: f32, up: f32| {
        let p = add(first.at, add(times(unit([first.ahead[0], first.ahead[1], 0.0]), ahead), times(first.out, right)));
        [p[0], p[1], (first.at[2] + up).max(land.at(p) + 90.0)]
    };
    const PLACES: [(f32, f32, f32); 10] =
        [(1040.0, 320.0, 680.0), (1020.0, 230.0, 620.0), (965.0, 100.0, 555.0), (860.0, 0.0, 485.0), (710.0, -95.0, 415.0), (565.0, -165.0, 355.0), (450.0, -200.0, 320.0), (375.0, -220.0, 310.0), (310.0, -235.0, 310.0), (285.0, -240.0, 310.0)];
    let at = PLACES.map(|(a, r, u)| place(a, r, u));
    let points = (0..10).map(|k: usize| {
        let (before, after) = (at[k.saturating_sub(1)], at[(k + 1).min(9)]);
        // (At its ends a handle is where the point is.)
        let way = times(sub(after, before), 1.0 / 6.0);
        let mut ids = [-1; 10];
        (ids[0], ids[1], ids[9]) = (k as i16, k as i16, 0);
        SplinePoint {
            next: (k < 9).then_some(k as u16 + 1).into_iter().collect(),
            prev: k.checked_sub(1).map(|p| p as u16).into_iter().collect(),
            position: at[k],
            normal: [0.0, 0.0, 1.0],
            handles: [if k == 0 { at[k] } else { sub(at[k], way) }, if k == 9 { at[k] } else { add(at[k], way) }],
            ids,
        }
    });
    let looked = [(40.0, 130.0), (10.0, 0.0)].map(|(a, r)| add(first.at, add(add(times(first.ahead, a), times(first.out, r)), [0.0, 0.0, 30.0])));
    (Spline { unknown: BENT, segments: 10, points: points.collect() }, looked)
}

/// Seconds the flight takes.
const FLIGHT: f32 = 10.0;

/// The node the flight looks at, and what moves it.
fn looked_at(track: &mut Track, [from, to]: [V3; 2]) -> Id {
    let pose = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, from[0], from[1], from[2]];
    let node = track.add(Item::Node(Node { flags: [0xF, 9], halves: [11, 0], word: 0, children: vec![], shape: Shape::Pivoted(pose, [0.0; 3]) }));
    let anim = Anim { words: repeating(GOES, FLIGHT), times: vec![0.0, FLIGHT], values: Values::Numbers([from, to].concat()), target: Some(node.into()) };
    let anim = track.add(Item::Anim(anim));
    track.anims.get_or_insert_default().push(anim);
    node
}

/// A track, and one of its textures.
pub type Choice = (usize, Look);

/// Ground that does nothing.
const PLAIN: [u32; 15] = [0; 15];

/// Light and fog as an original begins with them.
#[derive(Clone, Debug, PartialEq)]
pub struct Weather {
    pub air: Air,
    /// Where the light comes from, twice, as its ground says it.
    sun: [u32; 6],
    /// The bits that say how to read that.
    bits: u32,
}

impl Weather {
    fn of(game: &Game, track: usize) -> Outcome<Weather> {
        let (t, path) = game.original(track)?;
        let start = path.points.first().ok_or("it has no path")?.position;
        let half = |w: u32| (w as u16 as i16) as f32;
        let bytes = |s: &Surface, at: usize| [0, 1, 2].map(|k| (s.words[(at + k) / 4] >> (24 - 8 * ((at + k) % 4))) as u8);
        let all: Vec<(&Mesh, &Surface)> = t.reached().into_iter().filter_map(|id| t.mesh(id)).filter(|m| m.points.is_some()).filter_map(|m| Some((m, t.surface(m.surface?)?))).collect();
        // The ground of the start has the bit for "at once"; of several the nearest.
        let far = |m: &Mesh| (0..2).map(|k| (m.bounds[k] - start[k]).max(start[k] - m.bounds[k + 3]).max(0.0)).fold(0.0, f32::max);
        let of = |bits: u32| all.iter().filter(|(_, s)| s.words[2] & bits != 0 && s.words[0] & 0x300 == 0x300).min_by(|a, b| far(a.0).total_cmp(&far(b.0)));
        let Some((_, s)) = of(0x10).or(of(0xF)) else { return Err(format!("{} has no light of its own", game.places[track].first_name)) };
        let farthest = all.iter().filter(|(_, s)| s.words[0] & 0x200 != 0).map(|(_, s)| half(s.words[2] >> 16)).fold(FAR[0], f32::max).min(FAR[1]);
        let fog = (half(s.words[1]) > 0.0).then(|| bytes(s, 3));
        let air = Air { fog, far: farthest, light: bytes(s, 0xF), shade: bytes(s, 0xC), echo: false };
        Ok(Weather { air, sun: std::array::from_fn(|k| s.words[5 + k]), bits: s.words[2] & 0xF })
    }

    /// Light, fog and echo after ground that says this: what it doesn't speak of stays as it was (`func_80040CE8`, `func_80066A80`).
    pub fn after(air: &Air, s: &Surface) -> Air {
        let half = |w: u32| (w as u16 as i16) as f32;
        let bytes = |at: usize| [0, 1, 2].map(|k| (s.words[(at + k) / 4] >> (24 - 8 * ((at + k) % 4))) as u8);
        let mut a = air.clone();
        if s.words[0] & 0x100 != 0 {
            a.fog = (half(s.words[1]) > 0.0).then(|| bytes(3));
        }
        if s.words[0] & 0x200 != 0 {
            a.far = half(s.words[2] >> 16).clamp(FAR[0], FAR[1]);
        }
        if s.words[2] & 0xF != 0 {
            (a.shade, a.light) = (bytes(0xC), bytes(0xF));
        }
        a.echo = s.words[0x30 / 4] >> 16 & 1 != 0;
        a
    }

    /// What ground says that has these kinds and this air; at the start all of it holds at once.
    fn ground(&self, kinds: u32, air: &Air, start: bool) -> [u32; 15] {
        /// Where the fog begins, of 1000 (`func_80040CE8`).
        const FOG: u32 = 996;
        let word = |b: [u8; 4]| u32::from_be_bytes(b);
        let ([r, g, b], [s, t, u], [x, y, z]) = (air.fog.unwrap_or_default(), air.shade, air.light);
        let mut w = [0; 15];
        w[0] = word([0, 0, 3, r]);
        w[1] = word([g, b, 0, 0]) | if air.fog.is_some() { FOG } else { 0 };
        w[2] = (air.far as u32) << 16 | self.bits | if start { 0x10 } else { 0 };
        w[3] = word([s, t, u, x]);
        w[4] = word([y, z, 0, 0]);
        w[5..11].copy_from_slice(&self.sun);
        w[0x2C / 4] = kinds;
        w[0x30 / 4] = u32::from(air.echo) << 16;
        w
    }
}

/// Textures and skies that were looked for once.
#[derive(Default)]
pub struct Shelf {
    weather: HashMap<usize, Weather>,
    coats: HashMap<usize, Arc<Coats>>,
    skies: HashMap<usize, Arc<Track>>,
    props: HashMap<usize, Arc<Vec<Arc<Prop>>>>,
    files: HashMap<String, (Stamp, Outcome<Arc<Prop>>)>,
    natives: HashMap<(Native, u8), Arc<Prop>>,
}

impl Shelf {
    pub fn coats(&mut self, game: &Game, track: usize) -> Outcome<Arc<Coats>> {
        if let Some(c) = self.coats.get(&track) {
            return Ok(c.clone());
        }
        let c = Arc::new(Coats::of(game, track)?);
        self.coats.insert(track, c.clone());
        Ok(c)
    }

    /// What there is to choose from: a track, and a texture as it uses it.
    pub fn of(&mut self, game: &Game, track: usize) -> Vec<Choice> {
        self.coats(game, track).map_or(vec![], |c| c.0.iter().map(|c| (track, c.look.clone())).collect())
    }

    /// The same of all tracks, each texture once.
    pub fn all(&mut self, game: &Game) -> Vec<Choice> {
        let missing: Vec<usize> = (0..game.places.len()).filter(|n| !self.coats.contains_key(n)).collect();
        let found: Vec<(usize, Outcome<Coats>)> = std::thread::scope(|s| {
            let all: Vec<_> = missing.iter().map(|&n| s.spawn(move || (n, Coats::of(game, n)))).collect();
            all.into_iter().filter_map(|t| t.join().ok()).collect()
        });
        self.coats.extend(found.into_iter().map(|(n, c)| (n, Arc::new(c.unwrap_or_default()))));
        let mut out: Vec<Choice> = (0..game.places.len()).flat_map(|n| self.of(game, n)).collect();
        out.sort_by_key(|c| (c.1.texture.index, c.0));
        out.dedup_by_key(|c| c.1.texture.index);
        out
    }

    /// The things of an original track.
    pub fn props(&mut self, game: &Game, track: usize) -> Outcome<Arc<Vec<Arc<Prop>>>> {
        if let Some(p) = self.props.get(&track) {
            return Ok(p.clone());
        }
        let p = Arc::new(scenery::of_track(game, track)?);
        self.props.insert(track, p.clone());
        Ok(p)
    }

    /// What a track of one's own means by it.
    /// (Things of a planet can look different on another: `planet` is where they are wanted.)
    pub fn prop(&mut self, game: &Game, source: &Source, planet: u8) -> Outcome<Arc<Prop>> {
        match source {
            Source::Original { track, middle, size } => scenery::find(&self.props(game, *track)?, *middle, *size).ok_or_else(|| format!("In {} there is nothing like that.", game.places[*track].first_name)),
            Source::File(name) => self.file(game, name),
            Source::Planet(native) => self.native(game, *native, planet),
        }
    }

    pub fn native(&mut self, game: &Game, native: Native, planet: u8) -> Outcome<Arc<Prop>> {
        if let Some(p) = self.natives.get(&(native, planet)) {
            return Ok(p.clone());
        }
        let p = scenery::of_planet(game, native, planet)?;
        self.natives.insert((native, planet), p.clone());
        Ok(p)
    }

    /// A model of one's own, read again if its file has changed.
    pub fn file(&mut self, game: &Game, name: &str) -> Outcome<Arc<Prop>> {
        let stamp = scenery::stamp(game, name);
        if let Some((_, p)) = self.files.get(name).filter(|f| f.0 == stamp) {
            return p.clone();
        }
        let p = scenery::of_file(game, name);
        self.files.insert(name.into(), (stamp, p.clone()));
        p
    }

    /// Whether the file of one of these has changed since it was read.
    pub fn outdated(&self, game: &Game, things: &[Thing]) -> bool {
        let names: HashSet<&String> = things.iter().filter_map(|t| if let Source::File(name) = &t.source { Some(name) } else { None }).collect();
        names.into_iter().any(|n| self.files.get(n).is_some_and(|f| f.0 != scenery::stamp(game, n)))
    }

    pub fn weather(&mut self, game: &Game, track: usize) -> Outcome<Weather> {
        if let Some(w) = self.weather.get(&track) {
            return Ok(w.clone());
        }
        let w = Weather::of(game, track)?;
        self.weather.insert(track, w.clone());
        Ok(w)
    }

    fn sky(&mut self, game: &Game, track: usize) -> Outcome<Arc<Track>> {
        if let Some(t) = self.skies.get(&track) {
            return Ok(t.clone());
        }
        let t = Arc::new(game.original(track)?.0);
        self.skies.insert(track, t.clone());
        Ok(t)
    }
}

/// A span of the row across: a texture, and for each row its two places with how light they are and how far across they lie.
type Across = [(V3, f32, f32); 2];

pub fn bake(r: &Recipe, game: &Game, shelf: &mut Shelf) -> Outcome<Baked> {
    let path = r.path();
    let mut problems = vec![];
    r.check()?;
    let mut roads = Roads::new(r, &path);
    let mut fitting = r.clone();
    roads.tubes(&mut fitting, &mut problems);
    let r = &fitting;
    roads.crossings(r, &mut problems);
    let (rows, round) = (&roads.rows, roads.round);
    let land = Land::new(rows, r.hills.clamp(0.0, 2000.0));
    let ways = r.ways();
    let bed = |row: &Row| -> &Bed { r.bed(&ways[row.way][row.part]) };
    let weather = shelf.weather(game, r.sky)?;
    let air = r.air.as_ref().unwrap_or(&weather.air);

    let mut w = Work { track: Track::default(), root: vec![], surfaces: HashMap::new() };
    // The four of the whole track, and what stretches and strips have besides.
    let mut named: Vec<Named> = r.coats.to_vec();
    for c in r.named().skip(ROLES.len()) {
        if !named[ROLES.len()..].contains(c) {
            named.push(*c);
        }
    }
    let mut coats = vec![];
    for (k, c) in named.iter().enumerate() {
        let coat = shelf.coats(game, c.track)?.get(c.texture).cloned().filter(|coat| (k >= ROLES.len() && !r.beds().any(|b| b.coats.contains(&Some(*c)))) || !see_through(&coat.look));
        coats.push(coat.ok_or_else(|| format!("There is no texture {} for the {} in track {}.", c.texture, ROLES.get(k).map_or("strip or the stretch", |r| r.name()), c.track))?);
    }
    let (mut cloths, mut anims): (Vec<Cloth>, Vec<Id>) = (vec![], vec![]);
    for (c, named) in coats.iter().zip(&named) {
        let c = cloth(&mut w.track, c, named);
        anims.extend(runs(&mut w.track, c.material, named.lies(named.runs)));
        cloths.push(c);
    }
    // Along the way each picture fits a whole number of times, so that there is no seam at the start.
    let along: Vec<f32> = cloths.iter().map(|c| round / ((round / (c.dot * c.again[1])).round().max(1.0) * c.again[1])).collect();
    // No piece longer than its vertices' numbers go.
    let long: Vec<f32> = cloths.iter().zip(&along).map(|(c, dot)| (60000.0 / c.st[1] - 2.0 * c.again[1]) * dot).collect();
    let besides = |c: &Named| named.iter().skip(ROLES.len()).position(|n| n == c).unwrap() + ROLES.len();
    let worn = |b: &Bed, role: Role| b.coats[role as usize].as_ref().map_or(role as usize, besides);

    // Tunnels: each row's stretch has one from it to the next row (not where two roads are one).
    let mut without: Vec<usize> = vec![];
    let roofed: Vec<bool> = (0..rows.len())
        .map(|i| {
            let Some(next) = roads.next(i) else { return false };
            let free = !rows[i].open.iter().chain(&rows[next].open).any(|&o| o);
            let wanted = bed(&rows[i]).roof > 0.0;
            if wanted && !free && !without.contains(&rows[i].stretch) {
                without.push(rows[i].stretch);
            }
            wanted && free
        })
        .collect();
    problems.extend(without.into_iter().map(|k| Problem { at: Some(k), thing: None, text: "Where a side road leaves or comes back there can't be a tunnel: it is left out there.".into(), stops: false, fault: Fault::NoTunnel }));
    let before: Vec<Option<usize>> = (0..rows.len()).map(|i| if i > roads.ways[rows[i].way].start { Some(i - 1) } else { (rows[i].way == 0).then(|| roads.ways[0].end - 1) }).collect();
    // It is dark in there, unless its light is said.
    let dim: Vec<f32> = (0..rows.len()).map(|i| match (roofed[i], before[i].is_some_and(|b| roofed[b])) {
        _ if bed(&rows[i]).tint.is_some() => 1.0,
        (true, true) => 0.5,
        (false, false) => 1.0,
        _ => 0.8,
    }).collect();
    // The light of a stretch is its own halfway, and goes over into the next one's.
    let tint: Vec<V3> = rows.iter().map(|row| {
        let (way, many) = (&ways[row.way], ways[row.way].len());
        let of = |k: usize| r.bed(&way[k]).tint.unwrap_or([1.0; 3]);
        let beside = match (row.t < 0.5, row.way) {
            (true, 0) => (row.part + many - 1) % many,
            (false, 0) => (row.part + 1) % many,
            (true, _) => row.part.saturating_sub(1),
            (false, _) => (row.part + 1).min(many - 1),
        };
        let much = (row.t - 0.5).abs();
        add(times(of(row.part), 1.0 - much), times(of(beside), much))
    }).collect();
    // Where a row is cut across: at the strips' edges of the stretches before and after it.
    let cuts = |row: &Row| {
        let mut all: Vec<f32> = (0..=PARTS).map(|k| k as f32 / PARTS as f32).collect();
        for u in bed(row).strips.iter().flat_map(|s| s.across).map(|x| (x + 1.0) / 2.0) {
            if all.iter().all(|a| (a - u).abs() > 0.008) {
                all.push(u);
            }
        }
        all.sort_by(f32::total_cmp);
        all
    };
    let of_row: Vec<Vec<f32>> = (0..rows.len())
        .map(|i| {
            let mut all = cuts(&rows[i]);
            all.extend(before[i].iter().flat_map(|&b| cuts(&rows[b])));
            all.sort_by(f32::total_cmp);
            all.dedup();
            all
        })
        .collect();

    let (mut stretch, mut paved) = (HashMap::new(), HashSet::new());
    // What is seen through is drawn after all that is behind it.
    let mut last_of_all: Vec<Vec<Id>> = vec![];
    let mut from = 0;
    while from < rows.len() {
        let (k, way) = (rows[from].stretch, rows[from].way);
        let end = roads.ways[way].end;
        let here = bed(&rows[from]);
        let [paves, walls_in, banks_in] = [Role::Road, Role::Wall, Role::Bank].map(|role| worn(here, role));
        let longest = [paves, walls_in, banks_in].into_iter().chain(here.strips.iter().filter_map(|s| s.coat.as_ref()).map(besides)).map(|c| long[c]).fold(700.0, f32::min);
        let mut to = from + 1;
        while to < end && rows[to].part == rows[from].part && rows[to].flight == rows[from].flight && rows[to].far - rows[from].far < longest {
            to += 1;
        }
        // (Nothing begins at a side road's last row.)
        let last = if way > 0 { to.min(end - 1) } else { to };
        let far = |i: usize| if i < end { rows[i].far } else { round };
        // What is in another road isn't made.
        let there = |role: Role, n: usize, a: &Row, b: &Row| match role {
            Role::Road => !(a.inside[n] && a.inside[n + 1] && b.inside[n] && b.inside[n + 1]),
            // (The third span of a bank is the face below a bridge.)
            _ => n > 1 || !(a.open[n] || b.open[n]),
        };
        let corner = |c: usize, i: usize, (at, light, across): (V3, f32, f32)| Corner { at, dots: [across / cloths[c].dot, far(i) / along[c]], light, tint: tint[if i < end { i } else { roads.ways[way].start }] };
        let part = |role: Role, spans: &dyn Fn(&Row) -> Vec<Across>| {
            let cloth = if role == Role::Wall { walls_in } else { banks_in };
            let corner = |i: usize, (at, light, across): (V3, f32, f32)| corner(cloth, i, (at, light * if role == Role::Wall { dim[if i < end { i } else { 0 }] } else { 1.0 }, across));
            let mut faces = Faces4::default();
            for i in from..last {
                let next = &rows[roads.next(i).unwrap()];
                let (a, b) = (spans(&rows[i]), spans(next));
                for (n, (a, b)) in a.iter().zip(&b).enumerate() {
                    if !there(role, n, &rows[i], next) {
                        continue;
                    }
                    faces.0.push([corner(i, a[0]), corner(i, a[1]), corner(i + 1, b[1]), corner(i + 1, b[0])]);
                }
            }
            faces
        };
        // Light by which way the span looks there.
        let span = |row: &Row, a: V3, b: V3, across: f32, dark: [f32; 2]| -> Across {
            let l = light(unit(cross(sub(b, a), row.ahead)));
            [(a, l * dark[0], across), (b, l * dark[1], across + length(sub(b, a)))]
        };
        // A place across the road, for the face whose part `k` of the road it is on.
        let on_road = |row: &Row, k: usize, u: f32| -> (V3, f32, f32) {
            // (A little darker at the foot of a wall.)
            let dark = |k: usize| if k == 0 && row.walls[0] > 5.0 && !row.open[0] || k == PARTS && row.walls[1] > 5.0 && !row.open[1] { 0.78 } else { 1.0 };
            let [(_, a, left), (_, b, right)] = span(row, row.road[k], row.road[k + 1], (k as f32 / PARTS as f32 * 2.0 - 1.0) * row.half, [dark(k), dark(k + 1)]);
            let f = u * PARTS as f32 - k as f32;
            (row.across(u), a + (b - a) * f, left + (right - left) * f)
        };
        // The road first, then the strips that show.
        let mut road: Vec<Faces4> = std::iter::repeat_with(Faces4::default).take(1 + here.strips.len()).collect();
        // (The road under what is seen through.)
        let mut below = Faces4::default();
        let cut = cuts(&rows[from]);
        let of_strip = |s: Option<usize>| s.and_then(|s| here.strips[s].coat.as_ref()).map_or(paves, besides);
        for i in from..last {
            let n = roads.next(i).unwrap();
            let next = &rows[n];
            let end = if next.way == way && next.part == rows[i].part && next.t > rows[i].t { next.t } else { 1.0 };
            let t = (rows[i].t + end) / 2.0;
            for u in cut.windows(2) {
                let middle = (u[0] + u[1]) / 2.0;
                let k = ((middle * PARTS as f32) as usize).min(PARTS - 1);
                if !there(Role::Road, k, &rows[i], next) {
                    continue;
                }
                let strip = here.strips.iter().rposition(|s| (s.across[0]..s.across[1]).contains(&(middle * 2.0 - 1.0)) && (s.along[0]..s.along[1]).contains(&t));
                let c = of_strip(strip);
                // Both rows may be cut more often than this stretch wants it: for the stretches before and after it.
                let row = |i: usize| of_row[i].iter().copied().filter(|x| (u[0]..=u[1]).contains(x)).collect::<Vec<_>>();
                let (a, b) = (row(i), row(n));
                let near = |c: usize, x: usize| { let (at, light, across) = on_road(&rows[i], k, a[x]); corner(c, i, (at, light * dim[i], across)) };
                let away = |c: usize, x: usize| { let (at, light, across) = on_road(next, k, b[x]); corner(c, i + 1, (at, light * dim[n], across)) };
                let wet = strip.is_some_and(|s| !here.strips[s].bare) && see_through(&cloths[c].coat.look);
                let (mut x, mut y) = (0, 0);
                while x + 1 < a.len() || y + 1 < b.len() {
                    let ahead = [a.get(x + 1), b.get(y + 1)].map(|v| v.copied().unwrap_or(f32::MAX));
                    let (x1, y1) = (x + usize::from(ahead[0] <= ahead[1]), y + usize::from(ahead[1] <= ahead[0]));
                    road[strip.map_or(0, |s| s + 1)].0.push([near(c, x), near(c, x1), away(c, y1), away(c, y)]);
                    if wet {
                        const LOWER: f32 = 2.0;
                        let c = paves;
                        below.0.push([near(c, x), near(c, x1), away(c, y1), away(c, y)].map(|c| Corner { at: sub(c.at, [0.0, 0.0, LOWER]), ..c }));
                    }
                    (x, y) = (x1, y1);
                }
            }
        }
        // (So a pod put back by the path, which is below the sill, finds this ground there, and that it can't be here.)
        let mut under = Faces4::default();
        for i in (from..last).filter(|&i| rows[i].flight & NOT_BACK != 0) {
            let (a, b) = (&rows[i], &rows[roads.next(i).unwrap()]);
            let c = |at: V3| corner(paves, i, (at, 1.0, 0.0));
            under.0.extend((0..PARTS).map(|k| [c(a.under[k]), c(a.under[k + 1]), c(b.under[k + 1]), c(b.under[k])]));
        }
        // (From the top down on both sides; not from the picture's very edge: some have dots of another colour there.)
        let in_from = 2.0 * cloths[walls_in].dot;
        let walls = part(Role::Wall, &|row| {
            let [foot, top] = span(row, row.edge(1), row.top(1), 0.0, [0.8, 1.1]);
            vec![span(row, row.top(0), row.edge(0), in_from, [1.1, 0.8]), [(foot.0, foot.1, in_from + top.2), (top.0, top.1, in_from)]]
        });
        let tube = rows[from].flight != 0;
        let banks = if tube { Faces4::default() } else { part(Role::Bank, &|row| {
            let foot = |s: usize| {
                let top = row.top(s);
                if row.bridge {
                    let p = add(top, times(row.out, Row::side(s) * 6.0));
                    return [p[0], p[1], row.edge(s)[2] - 22.0];
                }
                let p = add(top, times(row.out, Row::side(s) * row.foot[s]));
                [p[0], p[1], (land.at(p) - 12.0).min(top[2] - 4.0)]
            };
            let (left, right) = (foot(0), foot(1));
            // (Under a bridge there is a face too; elsewhere it is nothing.)
            let below = if row.bridge { (right, left) } else { (right, right) };
            vec![span(row, left, row.top(0), 0.0, [0.85, 1.0]), span(row, row.top(1), right, 0.0, [1.0, 0.85]), span(row, below.0, below.1, 0.0, [0.7, 0.7])]
        }) };
        // The tunnel: inside, outside, and the face around each of its mouths.
        let (mut inside, mut outside) = (Faces4::default(), Faces4::default());
        // (It goes over into the height of the next stretch's.)
        let after = ways[way].get(rows[from].part + 1).or(ways[way].first().filter(|_| way == 0)).map_or(0.0, |s| r.bed(s).roof);
        let roof = |t: f32| roof_between(here.roof, after, t);
        for i in (from..last).filter(|&i| roofed[i]) {
            let n = roads.next(i).unwrap();
            let end = if n > i && rows[n].part == rows[i].part { rows[n].t } else { 1.0 };
            let ends = [(i, i, rows[i].t), (n, i + 1, end)];
            let long = |i: usize, over: f32| {
                let (row, _, t) = ends[i];
                let mut across = -rows[row].half;
                let arch = rows[row].arch(roof(t), over);
                std::array::from_fn::<_, { ARCH + 1 }, _>(|k| {
                    across += if k > 0 { length(sub(arch[k], arch[k - 1])) } else { 0.0 };
                    (arch[k], across)
                })
            };
            let [a, b] = [0, 1].map(|i| long(i, 0.0));
            let [over_a, over_b] = [0, 1].map(|i| long(i, SHELL));
            let (wall, bank) = (walls_in, banks_in);
            let shown = |(at, across): (V3, f32), e: usize, light: f32| corner(wall, ends[e].1, (at, light * dim[ends[e].0], across));
            // A face at a mouth, between the inside and the outside: from there one looks at it.
            let mut mouth = |e: usize, low: [V3; 2], high: [V3; 2]| {
                let f = [low[0], low[1], high[1], high[0]].map(|at| Corner { at, dots: [dot(at, rows[i].out) / cloths[bank].dot, at[2] / cloths[bank].dot], light: 0.8, tint: tint[i] });
                outside.0.push(if e == 0 { f } else { [f[1], f[0], f[3], f[2]] });
            };
            if tube {
                let ring = ends.map(|(row, _, t)| rows[row].round(roof(t)));
                let shell = ends.map(|(row, _, t)| rows[row].shell(roof(t)));
                let begins = [before[i].is_none_or(|b| rows[b].flight == 0), rows[n].flight == 0];
                for k in 0..RING {
                    let j = (k + 1) % RING;
                    for e in 0..2 {
                        // (Its floor lies on the road's there.)
                        if begins[e] && k >= PARTS {
                            mouth(e, [ring[e][j], ring[e][k]], [shell[e][j], shell[e][k]]);
                        }
                    }
                }
                let mut across = 0.0;
                for k in 0..RING {
                    let j = (k + 1) % RING;
                    let wide = length(sub(shell[0][j], shell[0][k]));
                    let l = light(unit(cross(sub(shell[0][k], shell[0][j]), rows[i].ahead)));
                    let c = |e: usize, k: usize, across: f32| corner(bank, ends[e].1, (shell[e][k], l, across));
                    outside.0.push([c(0, j, across + wide), c(0, k, across), c(1, k, across), c(1, j, across + wide)]);
                    across += wide;
                }
                for k in 0..ARCH {
                    inside.0.push([shown(a[k + 1], 0, 0.85), shown(a[k], 0, 0.85), shown(b[k], 1, 0.85), shown(b[k + 1], 1, 0.85)]);
                }
                continue;
            }
            for k in 0..ARCH {
                inside.0.push([shown(a[k + 1], 0, 0.85), shown(a[k], 0, 0.85), shown(b[k], 1, 0.85), shown(b[k + 1], 1, 0.85)]);
                let l = light(unit(cross(sub(over_a[k + 1].0, over_a[k].0), rows[i].ahead)));
                let c = |(at, across): (V3, f32), e: usize| corner(bank, ends[e].1, (at, l, across));
                outside.0.push([c(over_a[k], 0), c(over_a[k + 1], 0), c(over_b[k + 1], 1), c(over_b[k], 1)]);
                for (e, open) in [!before[i].is_some_and(|b| roofed[b]), !roofed[n]].into_iter().enumerate().filter(|m| m.1) {
                    let (low, high) = if e == 0 { (a, over_a) } else { (b, over_b) };
                    debug_assert!(open);
                    let face = |(at, across): (V3, f32)| Corner { at, dots: [across / cloths[bank].dot, at[2] / cloths[bank].dot], light: 0.8, tint: tint[i] };
                    let f = [low[k], low[k + 1], high[k + 1], high[k]].map(face);
                    outside.0.push(if e == 0 { f } else { [f[1], f[0], f[3], f[2]] });
                }
            }
        }
        let air = here.air.as_ref().unwrap_or(air);
        // (The pods wait on the last stretch of the round.)
        let start = way == 0 && (rows[from].part == 0 || rows[from].part + 1 == ways[0].len());
        let ground = |kinds: u32| weather.ground(kinds, air, start);
        let (mut made, mut clear): (Vec<Id>, Vec<Id>) = (vec![], vec![]);
        for (s, faces) in road.iter().enumerate() {
            let strip = s.checked_sub(1);
            let cloth = &cloths[of_strip(strip)];
            let to = if see_through(&cloth.coat.look) { &mut clear } else { &mut made };
            to.extend(w.mesh(faces, cloth, ground(strip.map_or(here.ground, |s| here.strips[s].ground) | rows[from].flight)));
        }
        paved.extend(made.iter().chain(&clear).copied());
        made.extend(w.seen(&below, &cloths[paves]));
        made.extend(w.felt(&under, &cloths[paves], ground(here.ground | rows[from].flight)));
        for (faces, role) in [(walls, Role::Wall), (banks, Role::Bank), (inside, Role::Wall), (outside, Role::Bank)] {
            // (All round a tube is what a pod can have below it.)
            let kinds = if tube && role == Role::Wall { ground(here.ground | rows[from].flight) } else { PLAIN };
            made.extend(w.mesh(&faces, &cloths[if role == Role::Wall { walls_in } else { banks_in }], kinds));
        }
        stretch.extend(made.iter().chain(&clear).map(|&m| (m, k)));
        w.group(&made);
        last_of_all.push(clear);
        from = to;
    }

    let c = &cloths[Role::Land as usize];
    let block = ((1000.0f32).min((60000.0 / c.st[0].max(c.st[1]) - 2.0 * c.again[0].max(c.again[1])) * c.dot) / land.field).floor().max(1.0) as usize;
    for j0 in (0..land.many[1]).step_by(block) {
        for i0 in (0..land.many[0]).step_by(block) {
            let mut faces = Faces4::default();
            for j in j0..(j0 + block).min(land.many[1]) {
                for i in i0..(i0 + block).min(land.many[0]) {
                    faces.0.push([(i, j), (i + 1, j), (i + 1, j + 1), (i, j + 1)].map(|(i, j)| {
                        let at = land.corner(i, j);
                        Corner { at, dots: [at[0] / c.dot, at[1] / c.dot], light: light(land.up(i, j)), tint: [1.0; 3] }
                    }));
                }
            }
            let mesh = w.mesh(&faces, c, PLAIN);
            w.group(mesh.as_slice());
        }
    }

    let falls = |row: &Row| bed(row).falls;
    let mut events: Vec<Meant> = falling(rows, &falls).collect();
    let (mut things, mut feet, mut poses, mut natives, mut lights) = (HashMap::new(), vec![], HashMap::new(), vec![], vec![]);
    let planet = game.places[r.place].planet;
    if !r.things.is_empty() {
        let ground = Ground::of(&w.track, &paved);
        let mut shared = Shared::new();
        for (k, t) in r.things.iter().enumerate() {
            let prop = shelf.prop(game, &t.source, planet);
            let high = ground.below(t, prop.as_deref().ok());
            feet.push([t.at[0], t.at[1], high + t.up]);
            let mut say = |text: String| problems.push(Problem { at: None, thing: Some(k), text, stops: false, fault: Fault::Other });
            let prop = match prop {
                Ok(p) => p,
                Err(e) => {
                    say(e);
                    continue;
                }
            };
            if let Source::Planet(native) = t.source {
                match native.kind(planet) {
                    Some(kind) => {
                        // (Its model's middle is where the game puts it.)
                        let place = prop.moved_to(feet[k], t.turn, 1.0).place([0.0; 3]);
                        if native == Native::Light {
                            if SNOWS.contains(&r.place) {
                                say("The game shows no lights where it snows: choose another track whose place this one takes.".into());
                            }
                            lights.push(place);
                            natives.push((k, prop, [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, place[0], place[1], place[2]]));
                            continue;
                        }
                        let (node, pose) = crate::moving::native(&mut w.track, place, t.turn, t.motion.as_ref().filter(|_| native.info().goes));
                        w.root.push(Some(node));
                        events.push(Meant { trigger: of_planet(native, kind, feet[k], place, node, rows, round), thing: Some(k), anywhere: native != Native::Fire });
                        natives.push((k, prop, pose));
                    }
                    None => say(format!("Only {} has that: it isn't there in the game.", native.planets().map(|p| PLANETS[usize::from(p)]).collect::<Vec<_>>().join(" and "))),
                }
                continue;
            }
            let happens = t.happens.map(|h| (h, h.what.kind(planet)));
            let near = &rows[nearest(rows, feet[k])];
            let moving = w.track.anims.as_ref().map_or(0, Vec::len);
            let made = if t.happens.is_some_and(|h| h.what == Event::Topples) {
                // (On the road it falls ahead.)
                let to = sub(near.at, feet[k]);
                let side = if to[0].hypot(to[1]) > near.half * 0.2 { unit([to[0], to[1], 0.0]) } else { unit([near.ahead[0], near.ahead[1], 0.0]) };
                let far = Cell::new(0.0);
                let made = prop.topple(&mut w.track, t, feet[k], side, |about, high| { far.set(ground.lies(about, side, high)); far.get() }, &mut shared)?;
                if far.get() < 30.0 {
                    say("The ground beside it holds it up: it can hardly topple there. Put it nearer to the road, or make it higher.".into());
                }
                made
            } else {
                prop.stand(&mut w.track, t, feet[k], &mut shared)?
            };
            let goes = t.motion.as_ref().filter(|m| m.goes != [0.0; 3] && t.happens.is_none_or(|h| h.what != Event::Topples));
            if t.happens.is_none_or(|h| h.what != Event::Bursts) {
                // (Of something that goes there and back some places of its way.)
                let ways = goes.map_or(vec![[0.0; 3]], |m| (0..=8).map(|k| m.gone(k as f32 / 16.0, t.turn)).collect());
                if ways.iter().any(|&by| in_the_way(&w.track, &made.pieces, by, &roads)) {
                    let text = if goes.is_some() { "It comes in the way: the racers will run into it." } else { "It stands in the way: the racers will run into it." };
                    say(text.into());
                }
            }
            let mut nodes = made.nodes;
            if let Some((h, kind)) = happens {
                // What moves of it, each once: a node can turn and go.
                let mut movers: Vec<Id> = vec![];
                for &a in w.track.anims.iter().flatten().skip(moving) {
                    if let Item::Anim(Anim { target: Some(t), .. }) = w.track.item(a) {
                        if !movers.contains(&t.item) {
                            movers.push(t.item);
                        }
                    }
                }
                let nothing = h.what.needs_one() && if h.what.moves() { !t.motion.as_ref().is_some_and(Motion::moves) } else { movers.is_empty() };
                let boxes = made.pieces.iter().filter_map(|(id, p)| Some(corners_of(&w.track.mesh(*id)?.bounds).map(|c| placed(p, c)))).flatten();
                let around = bounds(boxes);
                match (kind, around) {
                    (None, _) => say("The game can't do that on this planet: it has no fire for it there.".into()),
                    _ if nothing => say("It has no movement that could begin: choose one.".into()),
                    // (The game starts what moves the trigger's own node, not what is below it.)
                    (Some(kind), Some(_)) if h.what == Event::StartsOver => {
                        events.extend(movers.into_iter().map(|node| Meant::new(coming(feet[k], node, kind, &h, rows, round), Some(k))));
                    }
                    (Some(kind), Some(around)) => {
                        // (All of it under one node: what the trigger moves or hides.)
                        let node = Node { flags: [u32::MAX; 2], halves: [0; 2], word: 0, children: nodes.into_iter().map(Some).collect(), shape: Shape::Plain };
                        let node = w.track.add(Item::Node(node));
                        nodes = vec![node];
                        let trigger = if h.what.at_hit() { hit(around, node, kind, &h, rows) } else { coming(feet[k], node, kind, &h, rows, round) };
                        events.push(Meant::new(trigger, Some(k)));
                        if goes.is_some() && h.what.at_hit() {
                            say("It only does that where it is at the start of its way.".into());
                        }
                    }
                    (_, None) => {}
                }
            }
            w.root.extend(nodes.into_iter().map(Some));
            poses.extend(made.pieces.iter().copied().filter(|p| p.1 != HERE));
            let made = made.pieces.into_iter().map(|p| p.0);
            things.extend(made.map(|m| (m, k)));
        }
        anims.extend(kept_running(&r.things, game, shelf, &shared, &mut w.track));
    }

    problems.extend(put_triggers(&mut w.track, events, &paved));
    if lights.len() > MOST_LIGHTS {
        problems.push(Problem { at: None, thing: None, text: format!("There are {} lights: the game shows the first {MOST_LIGHTS}.", lights.len()), stops: false, fault: Fault::Other });
    }
    if !lights.is_empty() {
        const LIGHT: u32 = u32::from_be_bytes(*b"LStr");
        w.track.data = Some(lights.iter().flat_map(|p| [LIGHT, p[0].to_bits(), p[1].to_bits(), p[2].to_bits()]).collect());
    }

    let (flight, looked) = flight(&rows[0], &land);
    let target = looked_at(&mut w.track, looked);
    w.track.anims.get_or_insert_default().extend(anims);
    w.root.insert(0, Some(target));
    last_of_all.iter().for_each(|pieces| w.group(pieces));
    let root = Node { flags: [u32::MAX; 2], halves: [0; 2], word: 0, children: std::mem::take(&mut w.root), shape: Shape::Plain };
    let root = w.track.add(Item::Node(root));
    let sky = shelf.sky(game, r.sky)?;
    let sky = sky.heads.get(2).copied().flatten().map(|id| graft(&sky, id, &mut w.track));
    // (The game takes the flight's node by the course: all are the same one here.)
    w.track.heads = vec![Some(root), Some(root), sky, Some(target), Some(target), Some(target)];

    let mut b = Baked { track: w.track, path, flight, stretch, things, feet, poses, shown: None, problems, gauges: vec![], fullest: ([0.0; 3], 0.0), lap: round };
    look_over(&mut b, r, &roads, air);
    b.with_natives(natives);
    Ok(b)
}

/// The materials taken along from originals still run as they did there (water, lava).
fn kept_running(things: &[Thing], game: &Game, shelf: &mut Shelf, shared: &Shared, to: &mut Track) -> Vec<Id> {
    let mut tracks: Vec<Arc<Track>> = vec![];
    for t in things {
        let prop = shelf.prop(game, &t.source, 0).ok();
        if let Some(track) = prop.as_ref().and_then(|p| p.track()).filter(|t| !tracks.iter().any(|a| Arc::ptr_eq(a, t))) {
            tracks.push(track.clone());
        }
    }
    let mut out = vec![];
    for from in &tracks {
        for &a in from.anims.iter().flatten() {
            let Item::Anim(anim) = from.item(a) else { continue };
            let Some(&new) = anim.target.filter(|t| from.material(t.item).is_some()).and_then(|t| shared.get(&(Arc::as_ptr(from), t.item))) else { continue };
            if matches!(anim.values, Values::Numbers(_)) {
                out.push(to.add(Item::Anim(Anim { target: Some(new.into()), ..anim.clone() })));
            }
        }
    }
    out
}

fn corners_of(b: &[f32; 6]) -> [V3; 8] {
    std::array::from_fn(|k| [b[3 * (k & 1)], b[1 + 3 * (k >> 1 & 1)], b[2 + 3 * (k >> 2)]])
}

/// The solid ground that was made, for things to stand on.
struct Ground {
    /// Each piece's box from above, its faces, and whether it is a road.
    pieces: Vec<([f32; 6], Vec<[V3; 3]>, bool)>,
}

impl Ground {
    fn of(track: &Track, paved: &HashSet<Id>) -> Ground {
        let mesh = |(k, item): (usize, &Arc<Item>)| {
            let Item::Mesh(m) = &**item else { return None };
            let faces: Vec<[V3; 3]> = solid_triangles(m).into_iter().filter(|&[a, b, c]| cross(sub(b, a), sub(c, a))[2] > 0.0).collect();
            Some((m.bounds, faces, paved.contains(&Id(k as u32))))
        };
        Ground { pieces: track.items.iter().enumerate().filter_map(mesh).collect() }
    }

    /// The highest ground at a place, and whether it is a road.
    fn at(&self, p: [f32; 2]) -> Option<(f32, bool)> {
        let mut best: Option<(f32, bool)> = None;
        for (b, faces, road) in &self.pieces {
            if (0..2).any(|k| p[k] < b[k] || p[k] > b[k + 3]) {
                continue;
            }
            for [a, b, c] in faces {
                let part = |a: V3, b: V3| (a[0] - p[0]) * (b[1] - p[1]) - (b[0] - p[0]) * (a[1] - p[1]);
                let (u, v, w) = (part(*b, *c), part(*c, *a), part(*a, *b));
                if u < 0.0 || v < 0.0 || w < 0.0 || u + v + w < 1e-3 {
                    continue;
                }
                let z = (u * a[2] + v * b[2] + w * c[2]) / (u + v + w);
                if best.is_none_or(|b| z > b.0) {
                    best = Some((z, *road));
                }
            }
        }
        best
    }

    /// How far something so high can topple about a place towards a side until it lies on the ground, in degrees.
    fn lies(&self, about: V3, side: V3, high: f32) -> f32 {
        let free = |degrees: f32| {
            let (s, c) = degrees.to_radians().sin_cos();
            (1..=6).all(|k| {
                let far = high * k as f32 / 6.0;
                let p = add(about, add(times(side, far * s), [0.0, 0.0, far * c]));
                self.at([p[0], p[1]]).is_none_or(|(z, _)| p[2] >= z - 1.0)
            })
        };
        (10..=110).step_by(5).map(|d| d as f32).take_while(|&d| free(d)).last().unwrap_or(10.0)
    }

    /// How high the ground is that a thing stands on: the lowest under its foot, so that none of it hangs in the air. What is on the
    /// road with half of its foot stands on that.
    fn below(&self, t: &Thing, prop: Option<&Prop>) -> f32 {
        let (s, c) = t.turn.to_radians().sin_cos();
        let foot = prop.map_or(&[][..], |p| &p.stands).iter().map(|&p| times(p, t.size));
        let mut all: Vec<(f32, bool)> = foot.filter_map(|[x, y, z]| self.at([t.at[0] + x * c - y * s, t.at[1] + x * s + y * c]).map(|(h, road)| (h - z, road))).collect();
        if all.is_empty() {
            all.extend(self.at(t.at));
        }
        let on = 2 * all.iter().filter(|h| h.1).count() >= all.len();
        all.iter().filter(|h| !on || h.1).map(|h| h.0).reduce(f32::min).unwrap_or(0.0)
    }
}

/// Whether a pod in the middle of a road would run into one of these pieces, `by` from where they are.
fn in_the_way(track: &Track, pieces: &[(Id, Pose)], by: V3, roads: &Roads) -> bool {
    let of = |(m, pose): &(Id, Pose)| track.mesh(*m).map(|m| solid_triangles(m).into_iter().map(|f| f.map(|p| add(placed(pose, p), by))).collect::<Vec<_>>());
    let faces: Vec<[V3; 3]> = pieces.iter().filter_map(of).flatten().collect();
    let Some((low, high)) = crate::maths::bounds(faces.iter().flatten().copied()) else { return false };
    (0..roads.rows.len()).any(|i| {
        let Some(next) = roads.next(i) else { return false };
        [5.0, 12.0, 20.0].iter().any(|&up| {
            let [a, b] = [&roads.rows[i], &roads.rows[next]].map(|r| add(if r.ring.is_some() { r.at } else { r.road[PARTS / 2] }, [0.0, 0.0, up]));
            (0..3).all(|k| a[k].min(b[k]) <= high[k] && a[k].max(b[k]) >= low[k]) && faces.iter().any(|f| through(a, b, f))
        })
    })
}

/// Whether the way from one place straight to another goes through a face.
fn through(from: V3, to: V3, &[a, b, c]: &[V3; 3]) -> bool {
    let (way, n) = (sub(to, from), cross(sub(b, a), sub(c, a)));
    let down = dot(way, n);
    let k = dot(sub(a, from), n) / down;
    let at = add(from, times(way, k));
    let inside = |a: V3, b: V3| dot(cross(sub(b, a), sub(at, a)), n) >= 0.0;
    (0.0..=1.0).contains(&k) && inside(a, b) && inside(b, c) && inside(c, a)
}

/// How many bytes the game loads for the model: itself, and each texture once.
pub fn weight(track: &Track) -> Outcome<usize> {
    let (model, _) = track.write(Layout::Packed).map_err(|e| format!("The track can't be written: {e}"))?;
    let mut textures: Vec<(u32, usize)> = (track.reached().into_iter())
        .filter_map(|id| track.texture(id))
        .map(|t| {
            let dots = t.width as usize * t.height as usize;
            // (Each at a multiple of 64, its colours too.)
            let bytes = match Format::from_code(t.format) {
                Some(Format::Ci4 | Format::I4) => dots / 2 + 64 + 128,
                Some(Format::Ci8 | Format::I8) => dots + 512 + 128,
                _ => dots * 4 + 128,
            };
            (t.index, bytes)
        })
        .collect();
    textures.sort();
    textures.dedup_by_key(|t| t.0);
    Ok(model.len() + textures.iter().map(|t| t.1).sum::<usize>())
}

/// The most pieces in view at once, the stretch where that is, the place, and how far one sees there. The game leaves out what is beside, behind or farther away than
/// one sees there, by the pieces' boxes (`func_80036A1C`); the widest a player's camera sees is 120 degrees (`func_80052A08`).
fn busiest(b: &Baked, r: &Recipe, roads: &Roads, air: &Air) -> (usize, Option<usize>, (V3, f32)) {
    /// Directions to look in, and how many of them side by side are in view.
    const ROUND: usize = 24;
    const VIEW: usize = ROUND / 3;
    /// A camera every so far, and as far behind its pod or beside the road at most.
    const EVERY: f32 = 250.0;
    let boxes: Vec<[f32; 6]> = b.track.reached().into_iter().filter_map(|id| {
        let own = b.track.mesh(id).filter(|m| m.seen.is_some())?.bounds;
        let (low, high) = bounds(corners_of(&own).map(|c| b.poses.get(&id).map_or(c, |p| placed(p, c))))?;
        Some([low[0], low[1], low[2], high[0], high[1], high[2]])
    }).collect();
    let far = |row: &Row| r.point(row.stretch).and_then(|p| p.bed.air.as_ref()).unwrap_or(air).far;
    let mut places: Vec<(V3, f32, Option<usize>)> = b.flight.points.iter().map(|p| (p.position, air.far, None)).collect();
    for way in &roads.ways {
        let mut last = f32::MIN;
        for i in way.clone() {
            let row = &roads.rows[i];
            if row.far - last >= EVERY {
                // (Just before a tunnel one still sees as far as outside.)
                let near = roads.rows[way.clone()].iter().filter(|q| (q.far - row.far).abs() < EVERY).map(far).fold(0.0, f32::max);
                places.push((row.at, near, Some(row.stretch)));
                last = row.far;
            }
        }
    }
    let one = |&(at, far, stretch): &(V3, f32, Option<usize>)| {
        let mut round = [0usize; ROUND];
        for b in &boxes {
            let [x, y] = [0, 1].map(|k| ((b[k] + b[k + 3]) / 2.0 - at[k], (b[k + 3] - b[k]) / 2.0)).map(|(d, half)| (d, half + 0.4 * EVERY));
            let (away, half) = (x.0.hypot(y.0), x.1.hypot(y.1));
            if (x.0.abs() - x.1).max(0.0).hypot((y.0.abs() - y.1).max(0.0)) > far {
                continue;
            }
            // From where to where it is on the round, and all views it is in with a part of it.
            let wide = if half < away { (half / away).asin() } else { std::f32::consts::PI };
            let step = std::f32::consts::TAU / ROUND as f32;
            let mid = y.0.atan2(x.0);
            let (low, high) = (((mid - wide) / step).floor() as i32, ((mid + wide) / step).floor() as i32);
            let first = low - VIEW as i32;
            (0..((high - first + 1) as usize).min(ROUND)).for_each(|k| round[(first + k as i32).rem_euclid(ROUND as i32) as usize] += 1);
        }
        (round.into_iter().max().unwrap_or(0), stretch, (at, far))
    };
    places.iter().map(one).max_by_key(|p| p.0).unwrap_or((0, None, ([0.0; 3], 0.0)))
}

/// Problems and gauges.
fn look_over(b: &mut Baked, r: &Recipe, roads: &Roads, air: &Air) {
    let rows = &roads.rows;
    let mut say = |at: Option<usize>, stops: bool, fault: Fault, text: String| b.problems.push(Problem { at, thing: None, text, stops, fault });
    let n = r.count();
    let ways = r.ways();
    for k in 0..n {
        let here: Vec<usize> = (0..rows.len()).filter(|&i| rows[i].stretch == k).collect();
        let tight = here.iter().any(|&i| {
            let (a, b) = (&rows[i], &rows[roads.next(i).unwrap_or(i)]);
            let way = sub(b.at, a.at);
            // (Between two rows close together, whole numbers and heights would count too much.)
            let on = |a: V3, b: V3| dot(sub(b, a), way) < 0.12 * dot(way, way);
            if let (Some(a), Some(b)) = (&a.ring, &b.ring) {
                return length(way) > 10.0 && a.iter().zip(b).any(|(&a, &b)| on(a, b));
            }
            length(way) > 10.0 && (0..2).any(|s| !a.open[s] && on(a.top(s), b.top(s)))
        });
        if tight {
            say(Some(k), false, Fault::TooTight, "The bend is too tight for a road this wide.".into());
        }
        // (Seen in races: from 230 to 80 on 330 five of seven races had pods stuck at the walls there.)
        if let Some(way) = ways.iter().flatten().find(|w| w.of == k && !r.bed(w).flies) {
            let (a, b) = (r.point(way.from).unwrap(), r.point(way.to).unwrap());
            if b.width < 0.6 * a.width && a.width - b.width > 0.4 * length(sub(b.at, a.at)) {
                say(Some(k), false, Fault::Other, "The road gets narrow all at once: pods run into its walls. Let it get narrow little by little.".into());
            }
        }
        // (One flies up and down a tube, but its ends are for driving.)
        let level = |i: usize| rows[i].flight == 0 || i.checked_sub(1).is_none_or(|b| rows[b].flight == 0) || rows[i].flight & LAND != 0;
        let steep = here.iter().filter(|&&i| level(i)).map(|&i| rows[i].ahead[2].abs() / rows[i].ahead[0].hypot(rows[i].ahead[1]).max(0.01)).fold(0.0, f32::max);
        if steep > 0.4 {
            say(Some(k), false, Fault::Other, format!("It is very steep ({:.0} %): pods lose the ground or stand still.", steep * 100.0));
        }
        let p = r.point(k).unwrap();
        if here.iter().any(|&i| rows[i].flight != 0) && p.width < 140.0 {
            say(Some(k), false, Fault::Other, "The tube is narrow for flying: make it 140 wide or more.".into());
        } else if p.width < 70.0 {
            say(Some(k), false, Fault::Other, "The road is very narrow here: a pod is about 40 wide.".into());
        }
        let to = ways.iter().flatten().find(|s| s.from == k).unwrap().to;
        let long = length(sub(r.point(to).unwrap().at, p.at));
        if long < 30.0 {
            say(Some(k), true, Fault::Other, "This point and the next are in the same place.".into());
        } else if long > 3000.0 {
            say(Some(k), false, Fault::Long, "It is a long way to the next point: put one between them.".into());
        }
    }
    // The grid: rows of four, 20 apart, from 100 to 190 behind the first point, straight back whatever the road does.
    let first = &rows[0];
    let off = [100.0, 130.0, 160.0, 190.0].iter().any(|&back| {
        let p = sub(first.at, times(first.ahead, back));
        let near = rows[roads.ways[0].clone()].iter().min_by(|a, b| flat(a.at, p).total_cmp(&flat(b.at, p))).unwrap();
        flat(near.at, p) + 45.0 > near.half || (near.at[2] - p[2]).abs() > 25.0
    });
    if off {
        say(Some(0), false, Fault::Grid, "The racers wait up to 190 behind the first point, four in a row: the road has to be straight, level and 100 wide there.".into());
    }
    // (`func_80070BBC`: a wrecked pod looks along the way, a tenth of a stretch at a time, for ground without these, with nobody near,
    // and never stops looking.)
    const LOST: u32 = 1 << 13 | 1 << 14 | 1 << 16;
    let safe = |b: &Bed| (0..10).any(|i| {
        let t = i as f32 / 10.0 + 0.01;
        let strip = b.strips.iter().rfind(|s| (s.across[0]..s.across[1]).contains(&0.0) && (s.along[0]..s.along[1]).contains(&t));
        strip.map_or(b.ground, |s| s.ground) & LOST == 0
    });
    let many = ways[0].iter().filter(|s| safe(r.bed(s))).count();
    if many < 3.min(ways[0].len()) {
        say(None, true, Fault::Other, "Nearly all of the road is lava, a fall or \"a pod isn't put back here\": a wrecked pod has nowhere to start again.".into());
    }
    let (meshes, crowded, fullest) = busiest(b, r, roads, air);
    b.fullest = fullest;
    let far = rows.iter().flat_map(|r| r.at).map(f32::abs).fold(0.0, f32::max) + MARGIN;
    let bytes = weight(&b.track).unwrap_or(usize::MAX);
    b.gauges = vec![
        Gauge { name: "Points", used: (n + r.sides.len()) as f32, room: MOST_STRETCHES as f32, what: "that is how many the game counts laps with; a side road counts one more" },
        Gauge { name: "Memory", used: bytes as f32 / 1024.0, room: ROOM as f32 / 1024.0, what: "KB for the model and its textures" },
        Gauge { name: "Picture", used: (meshes * COMMANDS) as f32, room: LIST as f32, what: "commands to draw what is in view at the fullest place; the pods need the rest of the 10000. Seeing less far there helps (light and fog)" },
        Gauge { name: "Distance", used: far, room: FARTHEST, what: "from the middle of the world to the farthest edge of the land" },
    ];
    for g in &b.gauges {
        if g.used > g.room {
            b.problems.push(Problem { at: crowded.filter(|_| g.name == "Picture"), thing: None, text: format!("{}: {:.0} of {:.0} ({}).", g.name, g.used, g.room, g.what), stops: true, fault: Fault::Other });
        }
    }
    b.problems.sort_by_key(|p| !p.stops);
}
