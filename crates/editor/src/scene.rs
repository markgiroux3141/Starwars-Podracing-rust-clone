//! A track taken apart for looking at: every mesh where it stands, as triangles with their pictures; its solid side; the race's path and
//! the triggers as lines.

use std::collections::HashMap;
use std::sync::Arc;

use assets::track::{Draw, Faces, Id, Item, Material, Mesh, Shape, Track, Vertex};
use assets::Spline;

use crate::game::{Game, Image};
use crate::apart::{same, Sets};
use crate::ground;
use crate::maths::{add, distance, bounds, cross, placed, sub, times, unit, within, Pose, HERE, V3};

/// Something that can be clicked on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum What {
    /// A mesh where it stands (no mesh of the game's tracks stands in two places).
    Piece(Id),
    /// A point of the race's path.
    Point(usize),
    /// A trigger.
    Trigger(Id),
    /// Scenery of a track of one's own, by its number there.
    Thing(usize),
}

/// A mesh at one of the places it has in the track.
#[derive(Clone, Debug)]
pub struct Piece {
    pub mesh: Id,
    /// The nodes down to the one that has it, each with the number of the child that is next.
    pub way: Vec<(Id, usize)>,
    pub pose: Pose,
    /// The game shows it; a pod can hit it (by the bits of all nodes above it).
    pub seen: bool,
    pub solid: bool,
    /// Part of what is far away and goes with the camera.
    pub backdrop: bool,
    /// The bits above the low 8 of all the nodes above: the zones it is there in, to look at and to hit.
    pub zones: u32,
    pub zones_solid: u32,
    /// The bits of the courses it is there for ([`course_bit`]), to look at and to hit.
    pub courses: u32,
    pub courses_solid: u32,
}

/// How a triangle's picture is laid on.
#[derive(Clone)]
pub struct Paint {
    pub image: Option<Arc<Image>>,
    pub across: Wrap,
    pub down: Wrap,
    /// Mixed with what is behind it.
    pub clear: bool,
    pub both_sides: bool,
    pub backdrop: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Wrap {
    pub mirror: bool,
    pub clamp: bool,
    /// The picture again after so many dots (0: never).
    pub period: u32,
    pub last: f32,
}

#[derive(Clone, Copy)]
pub struct Triangle {
    pub places: [V3; 3],
    /// In dots of the picture.
    pub st: [[f32; 2]; 3],
    /// Red, green, blue and how solid it is, up to 1.
    pub colours: [[f32; 4]; 3],
    pub paint: u32,
    pub piece: u32,
}

/// A line of an overlay.
#[derive(Clone, Copy)]
pub struct Line {
    pub places: [V3; 2],
    pub colour: [u8; 3],
    pub what: Option<What>,
}

pub struct Scene {
    pub pieces: Vec<Piece>,
    pub paints: Vec<Paint>,
    pub seen: Vec<Triangle>,
    pub solid: Vec<Triangle>,
    pub path: Vec<Line>,
    pub points: Vec<V3>,
    pub triggers: Vec<Line>,
    pub bounds: (V3, V3),
    numbers: HashMap<Id, usize>,
}

/// Up to four courses share a planet's models: which bit a part of this one has (`func_8005EF08`).
pub fn course_bit(course: u8) -> u32 {
    match course {
        1 => 0x20,
        2 => 0x40,
        _ => 0x10,
    }
}

/// What a camera of a race with one player wants of a node's first word, besides the course's bit: all of these (`func_80038388`) ...
pub const SEEN: u32 = 6;
/// ... and what a pod wants of the second (`func_80003E4C`; the mask read in a race's memory). One faster than 150 wants 4 as well
/// (`masks_of`).
pub const SOLID: u32 = 2;

impl Scene {
    pub fn new(track: &Track, spline: &Spline, course: u8, game: &Game) -> Scene {
        let pieces = pieces(track, course);
        let mut s = Scene { pieces, paints: vec![], seen: vec![], solid: vec![], path: vec![], points: vec![], triggers: vec![], bounds: ([0.0; 3], [0.0; 3]), numbers: HashMap::new() };
        s.numbers = s.pieces.iter().enumerate().map(|(k, p)| (p.mesh, k)).collect();
        let mut paints: HashMap<(Option<Id>, bool), u32> = HashMap::new();
        for (k, piece) in s.pieces.iter().enumerate() {
            let Some(mesh) = track.mesh(piece.mesh) else { continue };
            let paint = *paints.entry((mesh.material, piece.backdrop)).or_insert_with(|| {
                s.paints.push(paint(track, mesh.material, piece.backdrop, game));
                s.paints.len() as u32 - 1
            });
            seen_triangles(track, mesh, |places, st, colours| {
                s.seen.push(Triangle { places: places.map(|p| placed(&piece.pose, p)), st, colours, paint, piece: k as u32 });
            });
            let kinds = mesh.surface.and_then(|s| track.surface(s)).map_or(0, |s| s.kinds());
            let colour = ground::colour(kinds).map(|c| c as f32 / 255.0);
            for places in solid_triangles(mesh) {
                let places = places.map(|p| placed(&piece.pose, p));
                // (Lit from above, or a hill would be one flat patch.)
                let n = unit(cross(sub(places[1], places[0]), sub(places[2], places[0])));
                let light = 0.45 + 0.4 * n[2].abs() + 0.15 * n[0].abs();
                let c = [colour[0] * light, colour[1] * light, colour[2] * light, 1.0];
                s.solid.push(Triangle { places, st: [[0.0; 2]; 3], colours: [c; 3], paint: u32::MAX, piece: k as u32 });
            }
        }
        s.path = path(spline);
        s.points = spline.points.iter().map(|p| p.position).collect();
        s.triggers = triggers(track);
        let of_track = |t: &&Triangle| !s.pieces[t.piece as usize].backdrop;
        s.bounds = bounds(s.solid.iter().chain(&s.seen).filter(of_track).flat_map(|t| t.places)).unwrap_or_default();
        s
    }

    /// The number of a mesh in [`Scene::pieces`].
    pub fn number(&self, mesh: Id) -> Option<usize> {
        self.numbers.get(&mesh).copied()
    }

    pub fn piece(&self, mesh: Id) -> Option<&Piece> {
        self.number(mesh).map(|k| &self.pieces[k])
    }

    /// The box around a piece where it stands.
    pub fn bounds_of(&self, track: &Track, mesh: Id) -> Option<(V3, V3)> {
        let (piece, m) = (self.piece(mesh)?, track.mesh(mesh)?);
        let places = m.points.iter().flatten().copied().chain(m.seen.iter().flat_map(|s| s.vertices.iter().map(|v| v.place)));
        bounds(places.map(|p| placed(&piece.pose, p.map(f32::from))))
    }

    /// The other pieces that seem to be of the same thing: most of the smaller one's box is in the other's, and they are about as
    /// large. What is seen and what is solid of a rock are often two pieces.
    pub fn same_thing(&self, track: &Track, mesh: Id) -> Vec<Id> {
        let grown = |(low, high): (V3, V3)| (sub(low, [4.0; 3]), add(high, [4.0; 3]));
        let room = |(low, high): (V3, V3)| (0..3).map(|k| (high[k] - low[k]).max(0.0)).product::<f32>();
        let Some(own) = self.bounds_of(track, mesh).map(grown) else { return vec![] };
        let of = |p: &&Piece| {
            let Some(other) = self.bounds_of(track, p.mesh).map(grown) else { return false };
            let both = (std::array::from_fn(|k| own.0[k].max(other.0[k])), std::array::from_fn(|k| own.1[k].min(other.1[k])));
            let near = (0..3).all(|k| (0.25..=4.0).contains(&((own.1[k] - own.0[k]) / (other.1[k] - other.0[k]))));
            p.mesh != mesh && !p.backdrop && near && room(both) > 0.6 * room(own).min(room(other))
        };
        self.pieces.iter().filter(of).map(|p| p.mesh).collect()
    }

    /// The pieces, by the things they make: a tower with its roof, its windows and the solid shape around it is one, the tower beside
    /// it another. By their shapes: pieces belong together if one lies on the other, or stands on its foot, or they have a seam in
    /// common, or are what is seen and what is solid of the same.
    pub fn things(&self, track: &Track) -> Vec<Vec<Id>> {
        /// Larger than this to a side is landscape (or a fence along it), which nothing goes along with.
        const LAND: f32 = 600.0;
        /// Pieces no farther apart touch.
        const TOUCH: f32 = 4.0;
        struct Part {
            mesh: Id,
            around: (V3, V3),
            faces: Vec<[V3; 3]>,
            corners: Vec<V3>,
            seen: bool,
        }
        let wide = |(low, high): (V3, V3)| (high[0] - low[0]).max(high[1] - low[1]);
        let mut faces: Vec<Vec<[V3; 3]>> = vec![vec![]; self.pieces.len()];
        self.seen.iter().chain(&self.solid).for_each(|t| faces[t.piece as usize].push(t.places));
        let (mut out, mut parts) = (vec![], vec![]);
        for (p, faces) in self.pieces.iter().zip(faces) {
            let around = bounds(faces.iter().flatten().copied()).unwrap_or_default();
            if p.backdrop || faces.is_empty() || wide(around) > LAND {
                out.push(vec![p.mesh]);
                continue;
            }
            let mut corners: Vec<V3> = faces.iter().flatten().copied().collect();
            corners.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
            corners.dedup();
            parts.push(Part { mesh: p.mesh, around, faces, corners, seen: track.mesh(p.mesh).is_some_and(|m| m.seen.is_some()) });
        }
        // Which two could have to do with each other at all.
        let by = |a: &Part, b: &Part| (0..3).all(|k| a.around.0[k] - TOUCH <= b.around.1[k] && b.around.0[k] - TOUCH <= a.around.1[k]);
        let on = |p: V3, a: &Part| a.faces.iter().any(|f| distance(p, f) <= TOUCH);
        let belongs = |a: &Part, b: &Part| {
            // (The smaller one to the larger.)
            let near = b.corners.iter().filter(|&&c| on(c, a)).count();
            if 10 * near >= 7 * b.corners.len() {
                return true;
            }
            // (On a foot of its own, not along a cliff.)
            let foot = footprint(&a.corners);
            let inside = b.corners.iter().filter(|c| within_foot(&foot, **c, TOUCH)).count();
            wide(a.around) <= LAND / 2.0 && 10 * inside >= 8 * b.corners.len() && (near > 0 || a.corners.iter().any(|&c| on(c, b)))
        };
        let room = |(low, high): (V3, V3)| (0..3).map(|k| high[k] - low[k] + TOUCH).product::<f32>();
        let (mut sets, mut seams) = (Sets::new(parts.len()), Sets::new(parts.len()));
        for k in 0..parts.len() {
            for j in 0..k {
                let (a, b) = if room(parts[k].around) >= room(parts[j].around) { (&parts[k], &parts[j]) } else { (&parts[j], &parts[k]) };
                if !by(a, b) {
                    continue;
                }
                if a.seen != b.seen && same(a.around, b.around) > 0.5 || belongs(a, b) {
                    sets.join(k, j);
                } else if b.corners.iter().filter(|c| a.corners.contains(c)).count() >= 3 {
                    seams.join(k, j);
                }
            }
        }
        // Seams go on and on along a barrier: they only count where all that hangs together by them is still a thing.
        let mut large: HashMap<usize, (V3, V3)> = HashMap::new();
        for (k, p) in parts.iter().enumerate() {
            let b = large.entry(seams.of(k)).or_insert(p.around);
            *b = bounds([b.0, b.1, p.around.0, p.around.1]).unwrap();
        }
        for k in 0..parts.len() {
            let first = seams.of(k);
            if wide(large[&first]) <= LAND {
                sets.join(first, k);
            }
        }
        let mut found: HashMap<usize, Vec<Id>> = HashMap::new();
        for (k, p) in parts.iter().enumerate() {
            found.entry(sets.of(k)).or_default().push(p.mesh);
        }
        out.extend(found.into_values());
        out.sort();
        out
    }

    /// All pieces of the thing that a piece belongs to, itself first.
    pub fn thing(&self, track: &Track, mesh: Id) -> Vec<Id> {
        let mut all = self.things(track).into_iter().find(|t| t.contains(&mesh)).unwrap_or(vec![mesh]);
        all.sort_by_key(|&id| (id != mesh, id));
        all
    }

    /// The solid ground straight below a place (or a little above it), and its height.
    pub fn under(&self, p: V3, but: &[What]) -> Option<(Id, f32)> {
        let mut best: Option<(Id, f32)> = None;
        for t in &self.solid {
            let Some(z) = height(t, p) else { continue };
            let piece = &self.pieces[t.piece as usize];
            if z <= p[2] + 20.0 && piece.solid && best.is_none_or(|b| z > b.1) && !but.contains(&What::Piece(piece.mesh)) {
                best = Some((piece.mesh, z));
            }
        }
        best
    }

    /// The zones that a place is in, for what is seen and what is solid there: those of the ground below it, and for the eye also
    /// those of what is seen around it.
    pub fn zones_at(&self, track: &Track, p: V3, but: &[What]) -> Option<[u32; 2]> {
        let (ground, _) = self.under(p, but)?;
        let solid = self.piece(ground)?.zones_solid;
        let around = |q: &&Piece| {
            let inside = self.bounds_of(track, q.mesh).is_some_and(|(low, high)| (0..3).all(|k| low[k] - 20.0 <= p[k] && p[k] <= high[k] + 20.0));
            q.seen && !q.backdrop && track.mesh(q.mesh).is_some_and(|m| m.seen.is_some()) && !but.contains(&What::Piece(q.mesh)) && inside
        };
        Some([self.pieces.iter().filter(around).fold(solid, |z, q| z | q.zones), solid])
    }

    /// Where a camera stands behind the start, and what it looks at.
    pub fn start(&self, spline: &Spline) -> (V3, V3) {
        let at = |k: usize| spline.points.get(k).map_or([0.0; 3], |p| p.position);
        let next = spline.points.first().and_then(|p| p.next.first()).map_or(0, |&n| n as usize);
        let ahead = unit(sub(at(next), at(0)));
        (add(sub(at(0), times(ahead, 260.0)), [0.0, 0.0, 70.0]), add(at(0), [0.0, 0.0, 20.0]))
    }
}

/// The outline of something from above: the corners of the shape a string around it would have, one after the other to the left.
pub(crate) fn footprint(corners: &[V3]) -> Vec<[f32; 2]> {
    let mut p: Vec<[f32; 2]> = corners.iter().map(|c| [c[0], c[1]]).collect();
    p.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    p.dedup();
    let half = |points: &mut dyn Iterator<Item = [f32; 2]>| {
        let mut out: Vec<[f32; 2]> = vec![];
        for c in points {
            while let [.., a, b] = out[..] {
                if (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]) > 0.0 {
                    break;
                }
                out.pop();
            }
            out.push(c);
        }
        out.pop();
        out
    };
    let mut out = half(&mut p.iter().copied());
    out.extend(half(&mut p.iter().rev().copied()));
    out
}

/// How high a triangle is at a place on the map, if it is there.
pub fn height(t: &Triangle, p: V3) -> Option<f32> {
    let [a, b, c] = t.places;
    let part = |a: V3, b: V3| (a[0] - p[0]) * (b[1] - p[1]) - (b[0] - p[0]) * (a[1] - p[1]);
    let (u, v, w) = (part(b, c), part(c, a), part(a, b));
    let whole = u + v + w;
    if whole.abs() < 1e-3 || !(u >= 0.0 && v >= 0.0 && w >= 0.0 || u <= 0.0 && v <= 0.0 && w <= 0.0) {
        return None;
    }
    Some((u * a[2] + v * b[2] + w * c[2]) / whole)
}

/// Whether a place is in an outline, or no more than `by` outside.
fn within_foot(foot: &[[f32; 2]], p: V3, by: f32) -> bool {
    foot.len() > 2
        && (0..foot.len()).all(|k| {
            let (a, b) = (foot[k], foot[(k + 1) % foot.len()]);
            let (x, y) = (b[0] - a[0], b[1] - a[1]);
            x * (p[1] - a[1]) - y * (p[0] - a[0]) >= -by * x.hypot(y)
        })
}

/// Every mesh the header leads to: the track, and the backdrop.
pub fn pieces(track: &Track, course: u8) -> Vec<Piece> {
    let bit = course_bit(course);
    let mut out = vec![];
    let mut way = vec![];
    for (k, backdrop) in [(0, false), (2, true)] {
        if let Some(&Some(head)) = track.heads.get(k) {
            down(track, head, HERE, [u32::MAX; 2], backdrop, &mut way, &mut out);
        }
    }
    for p in &mut out {
        (p.seen, p.solid) = (p.seen && p.courses & bit != 0, p.solid && p.courses_solid & bit != 0);
    }
    out
}

fn down(track: &Track, id: Id, pose: Pose, flags: [u32; 2], backdrop: bool, way: &mut Vec<(Id, usize)>, out: &mut Vec<Piece>) {
    let Some(node) = track.node(id) else { return };
    let flags = [flags[0] & node.flags[0], flags[1] & node.flags[1]];
    let pose = match &node.shape {
        Shape::Placed(m) => within(&pose, m),
        // (Turned about a point of its own.)
        Shape::Pivoted(m, pivot) if node.halves[0] & 0x10 != 0 => {
            let mut m = *m;
            let turned = placed(&m, times(*pivot, -1.0));
            for k in 0..3 {
                m[9 + k] = turned[k] + pivot[k];
            }
            within(&pose, &m)
        }
        Shape::Pivoted(m, _) => within(&pose, m),
        _ => pose,
    };
    let group = matches!(node.shape, Shape::Group { .. });
    for (k, child) in node.children.iter().enumerate() {
        let Some(child) = *child else { continue };
        way.push((id, k));
        if group {
            out.push(Piece { mesh: child, way: way.clone(), pose, seen: flags[0] & SEEN == SEEN, solid: flags[1] & SOLID == SOLID, backdrop, zones: flags[0] & 0xFFFF_FF00, zones_solid: flags[1] & 0xFFFF_FF00, courses: flags[0] & 0x70, courses_solid: flags[1] & 0x70 });
        } else {
            down(track, child, pose, flags, backdrop, way, out);
        }
        way.pop();
    }
}

fn paint(track: &Track, material: Option<Id>, backdrop: bool, game: &Game) -> Paint {
    let material = material.and_then(|m| track.material(m));
    let texture = material.and_then(|m| m.texture).and_then(|t| track.texture(t));
    let tile = texture.and_then(|t| t.tiles[0]).and_then(|t| if let Item::Tile(w) = track.item(t) { Some(*w) } else { None });
    // As `func_80036314` makes the tile's commands: mirror and clamp, the power of 2 it repeats after, the last dot.
    let [across, down] = [0, 1].map(|k| {
        let Some(w) = tile else { return Wrap { mirror: false, clamp: false, period: 0, last: 0.0 } };
        let byte = |n: usize| w[n / 4].to_be_bytes()[n % 4];
        let mode = if k == 0 { byte(3) >> 4 } else { byte(3) } & 3;
        let mask = byte(4 + k) & 0xF;
        let last = (w[3] >> (16 - 16 * k) & 0xFFFF) as f32 / 4.0;
        Wrap { mirror: mode & 1 != 0, clamp: mode & 2 != 0 || mask == 0, period: if mask == 0 { 0 } else { 1 << mask }, last }
    });
    let drawing = material.and_then(|m| m.drawing).and_then(|d| if let Item::Drawing(w) = track.item(d) { Some(*w) } else { None });
    let flags = material.map_or(0, |m| m.words[0]);
    Paint {
        image: texture.and_then(|t| game.picture(t)),
        across,
        down,
        // (The render mode's bit that always mixes.)
        clear: drawing.is_some_and(|d| d[7] & 0x4000 != 0),
        both_sides: flags & 8 == 0,
        backdrop,
    }
}

/// How the numbers at a vertex become dots of the picture.
fn scale(track: &Track, material: Option<&Material>) -> [f32; 2] {
    let texture = material.and_then(|m| m.texture).and_then(|t| track.texture(t));
    let by = texture.map_or(0, |t| t.words[0]);
    [(by >> 16) as f32, (by & 0xFFFF) as f32].map(|s| s / 65536.0 / 32.0)
}

/// The triangles of a mesh's seen side, in its own space.
pub fn seen_triangles(track: &Track, mesh: &Mesh, mut each: impl FnMut([V3; 3], [[f32; 2]; 3], [[f32; 4]; 3])) {
    let Some(seen) = &mesh.seen else { return };
    let material = mesh.material.and_then(|m| track.material(m));
    let scale = scale(track, material);
    let lit = material.is_some_and(|m| m.words[0] & 1 != 0);
    corners(&seen.vertices, &seen.list, |t| {
        each(
            t.map(|v| v.place.map(f32::from)),
            t.map(|v| [v.st[0] as f32 * scale[0], v.st[1] as f32 * scale[1]]),
            t.map(|v| {
                let [r, g, b, a] = v.colour;
                if lit {
                    // (Where a lit mesh has its normals. The light is made up.)
                    let n = unit([r as i8 as f32, g as i8 as f32, b as i8 as f32]);
                    let light = 0.6 + 0.4 * (0.3 * n[0] + 0.2 * n[1] + 0.9 * n[2]).max(-0.5);
                    [light, light, light, a as f32 / 255.0]
                } else {
                    [r, g, b, a].map(|c| c as f32 / 255.0)
                }
            }),
        );
    });
}

/// The triangles of a display list.
pub fn corners(vertices: &[Vertex], list: &[Draw], mut each: impl FnMut([Vertex; 3])) {
    let mut room = [None; 32];
    let mut one = |room: &[Option<Vertex>; 32], c: [u8; 3]| {
        if let [Some(a), Some(b), Some(c)] = c.map(|k| room.get(k as usize).copied().flatten()) {
            each([a, b, c]);
        }
    };
    for &d in list {
        match d {
            Draw::Vertices { first, count, to } => {
                for k in 0..count as usize {
                    if let (Some(r), Some(v)) = (room.get_mut(to as usize + k), vertices.get(first as usize + k)) {
                        *r = Some(*v);
                    }
                }
            }
            Draw::Cull { .. } => {}
            Draw::One(a) => one(&room, a),
            Draw::Two(a, b) => {
                one(&room, a);
                one(&room, b);
            }
        }
    }
}

/// The triangles of a mesh's solid side, in its own space.
pub fn solid_triangles(mesh: &Mesh) -> Vec<[V3; 3]> {
    let mut out = vec![];
    let Some(points) = &mesh.points else { return out };
    let mut at = 0;
    for g in 0..mesh.groups as usize {
        let n = match mesh.faces {
            Faces::Triangles => 3,
            Faces::Quads => 4,
            _ => mesh.lengths.as_ref().and_then(|l| l.get(g)).map_or(0, |&n| n as usize),
        };
        let Some(p) = points.get(at..at + n) else { break };
        at += n;
        let p: Vec<V3> = p.iter().map(|p| p.map(f32::from)).collect();
        match mesh.faces {
            Faces::Triangles => out.push([p[0], p[1], p[2]]),
            Faces::Quads => out.extend([[p[0], p[1], p[2]], [p[0], p[2], p[3]]]),
            // (Every other one of a strip is the other way round.)
            _ => out.extend((0..n.saturating_sub(2)).map(|k| if k % 2 == 0 { [p[k], p[k + 1], p[k + 2]] } else { [p[k + 1], p[k], p[k + 2]] })),
        }
    }
    out
}

/// A place on the way from a point of the path to a next one, `t` from 0 to 1.
pub fn along(spline: &Spline, from: usize, to: usize, t: f32) -> V3 {
    let (a, b) = (&spline.points[from], &spline.points[to]);
    let (p, u) = ([a.position, a.handles[1], b.handles[0], b.position], 1.0 - t);
    let k = [u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t];
    std::array::from_fn(|j| (0..4).map(|n| k[n] * p[n][j]).sum())
}

fn path(spline: &Spline) -> Vec<Line> {
    let mut out = vec![];
    for (k, p) in spline.points.iter().enumerate() {
        for (branch, &n) in p.next.iter().enumerate() {
            const STEPS: usize = 8;
            let colour = if branch == 0 { [255, 215, 60] } else { [255, 140, 40] };
            for s in 0..STEPS {
                let at = |s: usize| along(spline, k, n as usize, s as f32 / STEPS as f32);
                out.push(Line { places: [at(s), at(s + 1)], colour, what: None });
            }
        }
    }
    out
}

/// All triggers that a mesh's surface has, as the gates they are.
fn triggers(track: &Track) -> Vec<Line> {
    let mut out = vec![];
    for id in track.reached() {
        let Some(t) = track.trigger(id) else { continue };
        let across = unit(cross(t.direction, [0.0, 0.0, 1.0]));
        let (side, up) = (times(across, t.width / 2.0), [0.0, 0.0, t.height / 2.0]);
        let corner = |a: f32, b: f32| add(add(t.place, times(side, a)), times(up, b));
        let c = [corner(-1.0, -1.0), corner(1.0, -1.0), corner(1.0, 1.0), corner(-1.0, 1.0)];
        let ahead = add(t.place, times(unit(t.direction), t.width.max(20.0) / 4.0));
        for places in [[c[0], c[1]], [c[1], c[2]], [c[2], c[3]], [c[3], c[0]], [t.place, ahead]] {
            out.push(Line { places, colour: [255, 90, 220], what: Some(What::Trigger(id)) });
        }
    }
    out
}
