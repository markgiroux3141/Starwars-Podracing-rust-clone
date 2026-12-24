//! Pieces taken apart into the things in them. The game's meshes go by material: three rock towers that look alike are often one mesh.
//! In the editor each is a piece of its own; when a track is saved, the parts nobody has changed are one mesh again, so an unchanged
//! track stays what it was.

use std::collections::HashMap;

use assets::track::{Draw, Faces, Id, Item, Mesh, Seen, Shape, Surface, Track, Vertex};

use crate::change::fit_mesh;
use crate::maths::{bounds, V3};

/// What a part has of its mesh: triangles of the side that is seen, faces of the solid one, by their numbers.
#[derive(Clone, Debug, Default, PartialEq)]
struct Cut {
    triangles: Vec<usize>,
    faces: Vec<usize>,
}

/// The meshes that were taken apart, each with its parts and what they have of it.
#[derive(Clone, Debug, Default)]
pub struct Apart(Vec<(Id, Vec<(Id, Cut)>)>);

/// Corners of the triangles of a display list, by their numbers in the mesh.
fn triangles(seen: &Seen) -> Vec<[u32; 3]> {
    let mut room = [None; 32];
    let mut out = vec![];
    let mut one = |room: &[Option<u32>; 32], c: [u8; 3]| {
        if let [Some(a), Some(b), Some(c)] = c.map(|k| room.get(k as usize).copied().flatten()) {
            out.push([a, b, c]);
        }
    };
    for &d in &seen.list {
        match d {
            Draw::Vertices { first, count, to } => (0..u32::from(count)).for_each(|k| {
                if let Some(r) = room.get_mut(usize::from(to) + k as usize) {
                    *r = Some(first + k);
                }
            }),
            Draw::Cull { .. } => {}
            Draw::One(a) => one(&room, a),
            Draw::Two(a, b) => {
                one(&room, a);
                one(&room, b);
            }
        }
    }
    out
}

/// A display list for some of the triangles, in the form the originals have: up to 32 corners at a time; if that is all, nothing is
/// drawn when they are out of the picture.
fn seen_part(seen: &Seen, all: &[[u32; 3]], wanted: &[usize]) -> Seen {
    let mut out = Seen { vertices: vec![], list: vec![] };
    let mut batch: Vec<u32> = vec![];
    let mut faces: Vec<[u8; 3]> = vec![];
    let mut loads = vec![];
    for &t in wanted {
        let new = |batch: &[u32]| (0..3).filter(|&k| !batch.contains(&all[t][k]) && !all[t][..k].contains(&all[t][k])).count();
        if batch.len() + new(&batch) > 32 {
            loads.push((std::mem::take(&mut batch), std::mem::take(&mut faces)));
        }
        faces.push(all[t].map(|v| {
            let at = batch.iter().position(|&b| b == v).unwrap_or_else(|| {
                batch.push(v);
                batch.len() - 1
            });
            at as u8
        }));
    }
    loads.push((batch, faces));
    let single = loads.len() == 1;
    for (batch, faces) in loads {
        out.list.push(Draw::Vertices { first: out.vertices.len() as u32, count: batch.len() as u8, to: 0 });
        if single {
            out.list.push(Draw::Cull { first: 0, last: batch.len() as u16 - 1 });
        }
        out.vertices.extend(batch.iter().map(|&v| seen.vertices[v as usize]));
        out.list.extend(faces.chunks(2).map(|f| if let [a, b] = *f { Draw::Two(a, b) } else { Draw::One(f[0]) }));
    }
    out
}

/// Where the points of each solid face (a triangle, a quad, a strip) are; None if they don't add up.
fn solid_faces(m: &Mesh) -> Option<Vec<std::ops::Range<usize>>> {
    let Some(points) = &m.points else { return Some(vec![]) };
    let mut at = 0;
    let mut out = vec![];
    for g in 0..usize::from(m.groups) {
        let n = match m.faces {
            Faces::Triangles => 3,
            Faces::Quads => 4,
            Faces::Strips => *m.lengths.as_ref()?.get(g)? as usize,
            Faces::Other(_) => return None,
        };
        out.push(at..at + n);
        at += n;
    }
    (at == points.len()).then_some(out)
}

/// The mesh with only this of it.
fn part(m: &Mesh, cut: &Cut) -> Mesh {
    let mut out = Mesh { seen: None, points: None, ..m.clone() };
    if let Some(seen) = m.seen.as_ref().filter(|_| !cut.triangles.is_empty()) {
        out.seen = Some(seen_part(seen, &triangles(seen), &cut.triangles));
    }
    // (One that is only seen keeps the numbers of faces: the originals that are only seen have them too.)
    if let (Some(points), Some(faces)) = (&m.points, solid_faces(m)) {
        if !cut.faces.is_empty() {
            out.points = Some(cut.faces.iter().flat_map(|&f| points[faces[f].clone()].iter().copied()).collect());
            out.groups = cut.faces.len() as u16;
            out.lengths = m.lengths.as_ref().map(|l| cut.faces.iter().map(|&f| l[f]).collect());
        }
    }
    fit_mesh(&mut out);
    out
}

/// Which of so many things hang together.
pub struct Sets(Vec<usize>);

impl Sets {
    pub fn new(count: usize) -> Sets {
        Sets((0..count).collect())
    }

    /// The number of the first one of the set.
    pub fn of(&mut self, mut k: usize) -> usize {
        while self.0[k] != k {
            self.0[k] = self.0[self.0[k]];
            k = self.0[k];
        }
        k
    }

    pub fn join(&mut self, a: usize, b: usize) {
        let (a, b) = (self.of(a), self.of(b));
        self.0[a.max(b)] = a.min(b);
    }
}

/// The things in a mesh: what hangs together by common corners. What is seen of a thing and what is solid of it stay together.
fn cuts(m: &Mesh) -> Vec<Cut> {
    let Some(faces) = solid_faces(m) else { return vec![] };
    let seen = m.seen.as_ref().map_or(vec![], triangles);
    let corner = |v: u32| m.seen.as_ref().map(|s| &s.vertices[v as usize]).map_or([0; 3], |v: &Vertex| v.place);
    let points = m.points.as_deref().unwrap_or(&[]);
    // (The triangles, then the faces.)
    let mut sets = Sets::new(seen.len() + faces.len());
    let mut at: HashMap<[i16; 3], usize> = HashMap::new();
    let mut meet = |sets: &mut Sets, k: usize, p: [i16; 3]| {
        let first = *at.entry(p).or_insert(k);
        sets.join(first, k);
    };
    seen.iter().enumerate().for_each(|(k, t)| t.iter().for_each(|&v| meet(&mut sets, k, corner(v))));
    faces.iter().enumerate().for_each(|(k, f)| points[f.clone()].iter().for_each(|&p| meet(&mut sets, seen.len() + k, p)));
    let mut found: Vec<(usize, Cut)> = vec![];
    for k in 0..seen.len() + faces.len() {
        let set = sets.of(k);
        let i = found.iter().position(|f| f.0 == set).unwrap_or_else(|| {
            found.push((set, Cut::default()));
            found.len() - 1
        });
        if k < seen.len() { found[i].1.triangles.push(k) } else { found[i].1.faces.push(k - seen.len()) }
    }
    // A solid shape that has no corner in common with what is seen goes to what stands in the same place.
    let around = |c: &Cut| {
        let a = c.triangles.iter().flat_map(|&t| seen[t]).map(corner);
        let b = c.faces.iter().flat_map(|&f| points[faces[f].clone()].iter().copied());
        bounds(a.chain(b).map(|p| p.map(f32::from))).unwrap_or_default()
    };
    let (mut out, mut alone): (Vec<Cut>, Vec<Cut>) = found.into_iter().map(|f| f.1).partition(|c| !c.triangles.is_empty());
    let boxes: Vec<_> = out.iter().map(around).collect();
    alone.retain(|c| {
        let own = around(c);
        let best = (0..boxes.len()).map(|k| (k, same(own, boxes[k]))).max_by(|a, b| a.1.total_cmp(&b.1)).filter(|b| b.1 > 0.3);
        if let Some((k, _)) = best {
            out[k].faces.extend(&c.faces);
        }
        best.is_none()
    });
    out.extend(alone);
    out.iter_mut().for_each(|c| c.faces.sort());
    out
}

/// How much two boxes are the same one: 1 if they are, 0 if they have nothing in common. (Each a little larger, or a flat one had no
/// room.)
pub fn same(a: (V3, V3), b: (V3, V3)) -> f32 {
    let room = |low: V3, high: V3| (0..3).map(|k| (high[k] - low[k] + 4.0).max(0.0)).product::<f32>();
    let both = room(std::array::from_fn(|k| a.0[k].max(b.0[k])), std::array::from_fn(|k| a.1[k].min(b.1[k])));
    both / (room(a.0, a.1) + room(b.0, b.1) - both)
}

/// Every mesh with more than one thing in it becomes as many meshes, in the same group.
pub fn take_apart(track: &mut Track) -> Apart {
    let mut out = Apart::default();
    let groups: Vec<Id> = track.reached().into_iter().filter(|&id| track.node(id).is_some_and(|n| matches!(n.shape, Shape::Group { .. }))).collect();
    for group in groups {
        let children = track.node(group).unwrap().children.clone();
        let mut now = vec![];
        for child in children.iter().copied() {
            let Some((id, m)) = child.and_then(|id| Some((id, track.mesh(id)?.clone()))) else {
                now.push(child);
                continue;
            };
            let ground = m.surface.and_then(|s| track.surface(s)).cloned();
            // Not what sets off triggers: they would work on one of the parts only. Nor what isn't fully understood.
            let whole = m.other.is_some() || ground.as_ref().is_some_and(|s| s.trigger.is_some()) || {
                let mut fitted = m.clone();
                fit_mesh(&mut fitted);
                (0..6).any(|k| (fitted.bounds[k] - m.bounds[k]).abs() > 1.5)
            };
            let cuts = if whole { vec![] } else { cuts(&m) };
            if cuts.len() < 2 {
                now.push(child);
                continue;
            }
            let mut parts = vec![];
            for cut in cuts {
                let mut p = part(&m, &cut);
                p.surface = ground.clone().map(|g| track.add(Item::Surface(g)));
                parts.push((track.add(Item::Mesh(p)), cut));
            }
            now.extend(parts.iter().map(|p| Some(p.0)));
            out.0.push((id, parts));
        }
        if now != children {
            if let Item::Node(n) = track.item_mut(group) {
                n.children = now;
            }
        }
    }
    out
}

/// The track with the parts that are as they were made one mesh again, for the files.
pub fn put_together(track: &Track, apart: &Apart) -> Track {
    let mut out = track.clone();
    let mut home: HashMap<Id, Id> = HashMap::new();
    for group in track.reached() {
        if let Some(n) = track.node(group).filter(|n| matches!(n.shape, Shape::Group { .. })) {
            home.extend(n.children.iter().flatten().map(|&m| (m, group)));
        }
    }
    for (id, parts) in &apart.0 {
        let Some(m) = track.mesh(*id) else { continue };
        let ground = |s: Option<Id>| -> Option<&Surface> { s.and_then(|s| track.surface(s)) };
        let untouched = |(p, cut): &(Id, Cut)| track.mesh(*p).is_some_and(|now| Mesh { surface: now.surface, ..part(m, cut) } == *now && ground(now.surface) == ground(m.surface));
        // (Of those in one group: the one that has the first of them.)
        let there: Vec<&(Id, Cut)> = parts.iter().filter(|p| home.contains_key(&p.0) && untouched(p)).collect();
        let Some(group) = there.first().map(|p| home[&p.0]) else { continue };
        let there: Vec<&(Id, Cut)> = there.into_iter().filter(|p| home[&p.0] == group).collect();
        if there.len() < 2 {
            continue;
        }
        let new = if there.len() == parts.len() {
            *id
        } else {
            let mut cut = Cut::default();
            there.iter().for_each(|p| {
                cut.triangles.extend(&p.1.triangles);
                cut.faces.extend(&p.1.faces);
            });
            cut.triangles.sort();
            cut.faces.sort();
            out.add(Item::Mesh(part(m, &cut)))
        };
        if let Item::Node(n) = out.item_mut(group) {
            let first = there[0].0;
            n.children.retain(|c| *c == Some(first) || !there.iter().any(|p| *c == Some(p.0)));
            n.children.iter_mut().filter(|c| **c == Some(first)).for_each(|c| *c = Some(new));
        }
    }
    out
}
