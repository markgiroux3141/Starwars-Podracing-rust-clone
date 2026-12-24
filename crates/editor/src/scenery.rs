//! Scenery for tracks of one's own: things of the original tracks. Only where such a thing stands there is kept with a track; what it
//! looks like is read from the original's files each time.

use std::collections::HashMap;
use std::sync::Arc;

use assets::track::{Faces, Id, Item, Mesh, Node, Shape, Surface, Track};
use assets::Spline;

use crate::bake::copied_part;
use crate::change::{reshape, Move, State};
use crate::draw::{self, Camera, Canvas, Layers};
use crate::game::Game;
use crate::maths::{add, bounds, length, placed, sub, times, undone, unit, Pose, V3};
use crate::recipe::{Outcome, Source, GROUNDS};
use crate::scene::{corners, footprint, Scene, What};

/// Something that can be put beside a road.
#[derive(Clone, Debug)]
pub struct Prop {
    pub source: Source,
    track: Arc<Track>,
    parts: Vec<Part>,
    /// The box around it, where it stands there.
    pub low: V3,
    pub high: V3,
    /// So far above the ground it stood there.
    pub up: f32,
    pub faces: usize,
    /// The outline of what it stands on, from the middle of its foot on.
    pub stands: Vec<V3>,
}

#[derive(Clone, Debug)]
struct Part {
    mesh: Id,
    pose: Pose,
    /// The game shows it, and pods run into it.
    seen: bool,
    solid: bool,
}

/// Wider than this is a part of the landscape.
pub const LARGE: f32 = 600.0;

/// Kinds of ground a thing keeps: those that need nothing else, and that no pod is put back on it.
fn kept(kinds: u32) -> u32 {
    kinds & GROUNDS.iter().fold(1 << 16, |all, bit| all | 1 << bit)
}

/// The things of an original track that can be seen, each shape once.
pub fn of_track(game: &Game, n: usize) -> Outcome<Vec<Arc<Prop>>> {
    let (track, path) = game.original(n)?;
    let state = State::new(track, path);
    let scene = Scene::new(&state.track, &state.spline, game.places[n].course, game);
    let track = Arc::new(state.track);
    let mut out: Vec<Prop> = vec![];
    let mut shapes: Vec<Vec<(Option<u32>, usize, usize)>> = vec![];
    let mut wide: Vec<f32> = vec![];
    for ids in scene.things(&track) {
        let (mut parts, mut places, mut faces) = (vec![], vec![], 0);
        for &id in &ids {
            let (p, m) = (scene.piece(id).unwrap(), track.mesh(id).unwrap());
            let part = Part { mesh: id, pose: p.pose, seen: p.seen && m.seen.is_some(), solid: p.solid && m.points.is_some() };
            if p.backdrop || !(part.seen || part.solid) || undone(&p.pose).is_none() {
                continue;
            }
            let here = (m.points.iter().flatten().copied().filter(|_| part.solid)).chain(m.seen.iter().filter(|_| part.seen).flat_map(|s| s.vertices.iter().map(|v| v.place)));
            places.extend(here.map(|q| placed(&p.pose, q.map(f32::from))));
            faces += m.seen.as_ref().map_or(0, |s| triangles(s)) * usize::from(part.seen);
            parts.push(part);
        }
        let Some((low, high)) = bounds(places.iter().copied()).filter(|_| parts.iter().any(|p| p.seen)) else { continue };
        // The same shape turned about is the same: its faces, how high it is, and how far it reaches from its middle.
        let mut shape: Vec<_> = (parts.iter())
            .map(|p| {
                let m = track.mesh(p.mesh).unwrap();
                let texture = m.material.and_then(|m| track.material(m)).and_then(|m| m.texture).and_then(|t| track.texture(t)).map(|t| t.index);
                (texture, m.seen.as_ref().map_or(0, |s| triangles(s)), m.points.as_ref().map_or(0, |p| p.len()))
            })
            .collect();
        shape.sort();
        let middle = times(places.iter().fold([0.0; 3], |a, &b| add(a, b)), 1.0 / places.len() as f32);
        let reach = places.iter().map(|c| (c[0] - middle[0]).hypot(c[1] - middle[1])).fold(0.0, f32::max);
        let near = |a: f32, b: f32| (a - b).abs() <= 0.04 * a.max(b) + 2.0;
        if (0..out.len()).any(|k| shapes[k] == shape && near(wide[k], reach) && near(out[k].high[2] - out[k].low[2], high[2] - low[2])) {
            continue;
        }
        let but: Vec<What> = ids.iter().map(|&id| What::Piece(id)).collect();
        let below = scene.under([(low[0] + high[0]) / 2.0, (low[1] + high[1]) / 2.0, high[2]], &but);
        let tall = high[2] - low[2];
        let up = below.map_or(0.0, |(_, z)| low[2] - z).clamp(-0.7 * tall, 400.0).round();
        let source = Source::Original { track: n, middle: std::array::from_fn(|k| (low[k] + high[k]) / 2.0), size: sub(high, low) };
        let stands = foot_of(&places, low, high);
        out.push(Prop { source, track: track.clone(), parts, low, high, up, faces, stands });
        shapes.push(shape);
        wide.push(reach);
    }
    // (Bodies with many faces first, strips and single walls last.)
    let body = |p: &Prop| {
        let size = sub(p.high, p.low);
        p.faces as f32 * size.into_iter().fold(f32::MAX, f32::min) / size.into_iter().fold(1.0, f32::max)
    };
    out.sort_by(|a, b| body(b).total_cmp(&body(a)));
    Ok(out.into_iter().map(Arc::new).collect())
}

/// The outline of a thing's lowest corners, from the middle of the box around it.
fn foot_of(places: &[V3], low: V3, high: V3) -> Vec<V3> {
    let lowest: Vec<V3> = places.iter().copied().filter(|c| c[2] <= low[2] + (0.04 * (high[2] - low[2])).max(3.0)).collect();
    let line = footprint(&lowest);
    let foot = [(low[0] + high[0]) / 2.0, (low[1] + high[1]) / 2.0, low[2]];
    // (Of corners one above the other the lowest.)
    let of = |c: [f32; 2]| lowest.iter().filter(|l| [l[0], l[1]] == c).map(|l| l[2]).reduce(f32::min).map(|z| sub([c[0], c[1], z], foot));
    if line.is_empty() { lowest.iter().map(|&c| sub(c, foot)).collect() } else { line.into_iter().filter_map(of).collect() }
}

fn triangles(s: &assets::track::Seen) -> usize {
    let mut n = 0;
    corners(&s.vertices, &s.list, |_| n += 1);
    n
}

/// The one of these that a track means. (Kept by where it stands, so it is found again even if things are told apart in another way.)
pub fn find(all: &[Arc<Prop>], middle: V3, size: V3) -> Option<Arc<Prop>> {
    let far = |p: &Prop| length(sub(times(add(p.low, p.high), 0.5), middle)) + length(sub(sub(p.high, p.low), size));
    all.iter().map(|p| (far(p), p)).min_by(|a, b| a.0.total_cmp(&b.0)).filter(|&(d, _)| d < 30.0 + 0.2 * length(size)).map(|(_, p)| p.clone())
}

/// What several things have in common, already in the new track.
pub type Shared = HashMap<(*const Track, Id), Id>;

impl Prop {
    /// The longer side, seen from above.
    pub fn wide(&self) -> f32 {
        (self.high[0] - self.low[0]).max(self.high[1] - self.low[1])
    }

    /// The middle of its foot: what it stands on and turns about.
    pub fn foot(&self) -> V3 {
        [(self.low[0] + self.high[0]) / 2.0, (self.low[1] + self.high[1]) / 2.0, self.low[2]]
    }

    /// How it gets from where it stands there to a place here.
    pub fn moved_to(&self, foot: V3, turn: f32, size: f32) -> Move {
        Move { shift: sub(foot, self.foot()), turn: turn.to_radians(), size, ..Move::about(self.foot()) }
    }

    /// Pods ran into it there.
    pub fn solid(&self) -> bool {
        self.parts.iter().any(|p| p.solid)
    }

    /// Its pieces, put into a track; they still need a group. If it is to be solid and wasn't, what is seen of it is.
    pub fn put(&self, to: &mut Track, m: &Move, solid: bool, shared: &mut Shared) -> Outcome<Vec<Id>> {
        let mut out = vec![];
        let as_seen = solid && !self.solid();
        for p in &self.parts {
            let (seen, hit) = (p.seen, p.solid && solid || p.seen && as_seen);
            if !(seen || hit) {
                continue;
            }
            let from = self.track.mesh(p.mesh).ok_or("a piece is missing")?;
            let material = from.material.map(|id| copied_part(&self.track, id, to, shared));
            let kinds = from.surface.filter(|_| hit).and_then(|s| self.track.surface(s)).map_or(0, |s| kept(s.kinds()));
            let surface = (kinds != 0).then(|| {
                let mut words = [0; 15];
                words[0x2C / 4] = kinds;
                to.add(Item::Surface(Surface { words, trigger: None }))
            });
            let mut mesh = Mesh { material, surface, other: None, ..from.clone() };
            if !seen {
                mesh.seen = None;
            }
            if let Some(s) = mesh.seen.as_ref().filter(|_| as_seen) {
                let mut points = vec![];
                corners(&s.vertices, &s.list, |t| points.extend(t.map(|v| v.place)));
                (mesh.groups, mesh.faces, mesh.lengths, mesh.points) = (points.len() as u16 / 3, Faces::Triangles, None, Some(points));
            }
            if !hit {
                (mesh.points, mesh.lengths, mesh.groups) = (None, None, 0);
            }
            let id = to.add(Item::Mesh(mesh));
            let origin = placed(&p.pose, [0.0; 3]);
            reshape(to, id, |q| m.place(placed(&p.pose, q)), |n| m.way(sub(placed(&p.pose, n), origin)))?;
            out.push(id);
        }
        Ok(out)
    }

    /// A picture of it alone, from the front and a little above.
    pub fn picture(&self, game: &Game, wide: usize) -> Canvas {
        let mut t = Track::default();
        // (Small things keep whole numbers, so this one is made larger.)
        let tall = self.high[2] - self.low[2];
        let size = (1500.0 / self.wide().max(tall).max(1.0)).min(20.0);
        let children = self.put(&mut t, &self.moved_to([0.0; 3], 0.0, size), false, &mut Shared::new()).unwrap_or_default().into_iter().map(Some).collect();
        let group = t.add(Item::Node(Node { flags: [u32::MAX; 2], halves: [0; 2], word: 0, children, shape: Shape::Group { bounds: [0.0; 6], lists: [0; 2] } }));
        t.heads = vec![Some(group)];
        let scene = Scene::new(&t, &Spline { unknown: 0, segments: 0, points: vec![] }, 0, game);
        let (low, high) = scene.bounds;
        let middle = times(add(low, high), 0.5);
        let far = length(sub(high, low)).max(1.0);
        let from = |x: f32, y: f32| {
            let camera = Camera { wide: 0.4, ..Camera::towards(add(middle, times(unit([x, y, 0.5]), 1.4 * far)), middle) };
            draw::scene(&scene, &camera, &Layers { path: false, ..Layers::default() }, &[], wide, wide)
        };
        // (A wall is often there from one side only.)
        let covered = |c: &Canvas| c.nothing().filter(|&n| !n).count();
        let mut best = from(-0.75, -1.0);
        for (x, y) in [(0.75, 1.0), (1.0, -0.75)] {
            let other = from(x, y);
            if covered(&other) > covered(&best) * 3 / 2 {
                best = other;
            }
        }
        best.behind([112, 124, 140]);
        best
    }
}
