//! What can be changed in a track. Each is a function on a [`State`]; on an error the state isn't to be used any more
//! ([`crate::document::Document`] keeps the one before).

use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use assets::track::{Anim, Id, Item, Material, Mesh, Node, Shape, Surface, Texture, Track, Trigger};
use assets::Spline;

use crate::apart::{put_together, take_apart, Apart};
use crate::maths::{add, cross, dot, placed, sub, times, undone, unit, HERE, V3};
use crate::scene::{self, Piece, What};

/// A track as it is at one moment. (A copy is cheap: the model's parts are shared until they are changed.)
#[derive(Clone, Debug)]
pub struct State {
    /// With each thing a piece of its own ([`crate::apart`]).
    pub track: Track,
    pub spline: Spline,
    apart: Arc<Apart>,
}

impl State {
    /// Of a track as it is in the files.
    pub fn new(mut track: Track, spline: Spline) -> State {
        let apart = Arc::new(take_apart(&mut track));
        State { track, spline, apart }
    }

    /// Of a track just made: its pieces stay as they are.
    pub fn made(track: Track, spline: Spline) -> State {
        State { track, spline, apart: Arc::default() }
    }

    /// The model for the files.
    pub fn model(&self) -> Track {
        put_together(&self.track, &self.apart)
    }
}

pub type Outcome<T> = Result<T, String>;

const OF_OWN: &str = "Only a track of one's own has that.";

/// Triggers the game can keep going at once (its pool `"Trig"`).
pub const TRIGGERS: usize = 30;

/// Larger or smaller and turned about a place, then moved.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Move {
    pub about: V3,
    pub shift: V3,
    /// To the left, about the upright. In radians.
    pub turn: f32,
    pub size: f32,
}

impl Move {
    pub fn about(about: V3) -> Move {
        Move { about, shift: [0.0; 3], turn: 0.0, size: 1.0 }
    }

    pub fn by(shift: V3) -> Move {
        Move { shift, ..Move::about([0.0; 3]) }
    }

    /// A direction, turned.
    pub fn way(&self, d: V3) -> V3 {
        let (s, c) = self.turn.sin_cos();
        [d[0] * c - d[1] * s, d[0] * s + d[1] * c, d[2]]
    }

    pub fn place(&self, p: V3) -> V3 {
        add(add(self.about, self.shift), times(self.way(sub(p, self.about)), self.size))
    }
}

/// Every mesh with the group that has it. (Whatever the course: only the way down to it counts here.)
fn standing(track: &Track) -> HashMap<Id, Piece> {
    scene::pieces(track, 0).into_iter().map(|p| (p.mesh, p)).collect()
}

fn group_of(p: &Piece) -> (Id, usize) {
    *p.way.last().expect("a mesh is in a group")
}

fn mesh_mut(track: &mut Track, id: Id) -> Outcome<&mut Mesh> {
    if let Item::Mesh(m) = track.item_mut(id) { Ok(m) } else { Err("that isn't a piece".into()) }
}

fn node_mut(track: &mut Track, id: Id) -> Outcome<&mut Node> {
    if let Item::Node(n) = track.item_mut(id) { Ok(n) } else { Err("that isn't a group".into()) }
}

pub fn trigger_mut(track: &mut Track, id: Id) -> Outcome<&mut Trigger> {
    if let Item::Trigger(t) = track.item_mut(id) { Ok(t) } else { Err("that isn't a trigger".into()) }
}

fn surface_mut(track: &mut Track, id: Id) -> Outcome<&mut Surface> {
    if let Item::Surface(s) = track.item_mut(id) { Ok(s) } else { Err("that isn't ground".into()) }
}

/// The box around a mesh's points: the game looks at it before the faces.
pub(crate) fn fit_mesh(m: &mut Mesh) {
    let places = m.points.iter().flatten().copied().chain(m.seen.iter().flat_map(|s| s.vertices.iter().map(|v| v.place)));
    if let Some((low, high)) = crate::maths::bounds(places.map(|p| p.map(f32::from))) {
        m.bounds = [low[0], low[1], low[2], high[0], high[1], high[2]];
    }
}

/// The boxes of groups: around those of their meshes.
fn fit_groups(track: &mut Track, groups: impl IntoIterator<Item = Id>) -> Outcome<()> {
    for id in groups.into_iter().collect::<BTreeSet<_>>() {
        let boxes: Vec<[f32; 6]> = track.node(id).into_iter().flat_map(|n| n.children.iter().flatten()).filter_map(|&m| track.mesh(m)).map(|m| m.bounds).collect();
        if boxes.is_empty() {
            continue;
        }
        let whole = std::array::from_fn(|k| boxes.iter().map(|b| b[k]).reduce(if k < 3 { f32::min } else { f32::max }).unwrap());
        if let Shape::Group { bounds, .. } = &mut node_mut(track, id)?.shape {
            *bounds = whole;
        }
    }
    Ok(())
}

/// A place as the files have it: whole numbers of 16 bits.
fn whole(p: V3) -> Outcome<[i16; 3]> {
    let p = p.map(f32::round);
    if p.iter().all(|c| (-32768.0..=32767.0).contains(c)) { Ok(p.map(|c| c as i16)) } else { Err("That is too far away: the game can't keep places beyond 32767.".into()) }
}

/// The mesh's points and vertices put elsewhere; `turned` does the same with directions.
pub(crate) fn reshape(track: &mut Track, id: Id, place: impl Fn(V3) -> V3, turned: impl Fn(V3) -> V3) -> Outcome<()> {
    let lit = track.mesh(id).and_then(|m| m.material).and_then(|m| track.material(m)).is_some_and(|m| m.words[0] & 1 != 0);
    let mesh = mesh_mut(track, id)?;
    for p in mesh.points.iter_mut().flatten() {
        *p = whole(place(p.map(f32::from)))?;
    }
    for v in mesh.seen.iter_mut().flat_map(|s| &mut s.vertices) {
        v.place = whole(place(v.place.map(f32::from)))?;
        if lit {
            // (There the colour is the normal.)
            let was = [v.colour[0], v.colour[1], v.colour[2]].map(|c| f32::from(c as i8));
            let long = dot(was, was).sqrt();
            let n = times(unit(turned(was)), long);
            for k in 0..3 {
                v.colour[k] = n[k].round().clamp(-128.0, 127.0) as i8 as u8;
            }
        }
    }
    fit_mesh(mesh);
    Ok(())
}

/// Pieces, triggers and points of the path, moved, turned and made larger together.
pub fn moved(s: &mut State, what: &[What], m: &Move) -> Outcome<()> {
    let there = standing(&s.track);
    let mut groups = vec![];
    for &w in what {
        match w {
            What::Piece(id) => {
                let p = there.get(&id).ok_or("the piece isn't in the track")?;
                // Its points are kept in the space of the nodes it hangs in.
                let back = undone(&p.pose).ok_or("the piece is in something flat")?;
                let origin = [0.0; 3];
                let direction = |n: V3| {
                    let out = sub(placed(&p.pose, n), placed(&p.pose, origin));
                    sub(placed(&back, m.way(out)), placed(&back, origin))
                };
                reshape(&mut s.track, id, |q| placed(&back, m.place(placed(&p.pose, q))), direction)?;
                groups.push(group_of(p).0);
            }
            What::Trigger(id) => {
                let t = trigger_mut(&mut s.track, id)?;
                (t.place, t.direction) = (m.place(t.place), m.way(t.direction));
                (t.width, t.height) = (t.width * m.size, t.height * m.size);
            }
            What::Point(k) => {
                let p = s.spline.points.get_mut(k).ok_or("there is no such point")?;
                p.position = m.place(p.position);
                p.handles = p.handles.map(|h| m.place(h));
                p.normal = m.way(p.normal);
            }
            What::Thing(_) => return Err(OF_OWN.into()),
        }
    }
    fit_groups(&mut s.track, groups)
}

/// All surfaces' triggers of the track, each with the mesh whose ground has it.
pub fn triggers(track: &Track) -> Vec<(Id, Id)> {
    let mut out = vec![];
    for id in track.reached() {
        let mut next = track.mesh(id).and_then(|m| m.surface).and_then(|s| track.surface(s)).and_then(|s| s.trigger);
        while let Some(t) = next.filter(|_| out.len() < 10_000) {
            out.push((t, id));
            next = track.trigger(t).and_then(|t| t.next);
        }
    }
    out
}

/// Copies of pieces and triggers, where the old ones are; the new ones, in the same order.
pub fn copied(s: &mut State, what: &[What]) -> Outcome<Vec<What>> {
    let there = standing(&s.track);
    let mut out = vec![];
    for &w in what {
        match w {
            What::Piece(id) => {
                let mut mesh = s.track.mesh(id).ok_or("that isn't a piece")?.clone();
                // Ground of its own, so that it can be changed alone; the triggers stay with the old one.
                if let Some(ground) = mesh.surface.and_then(|g| s.track.surface(g)).cloned() {
                    mesh.surface = Some(s.track.add(Item::Surface(Surface { trigger: None, ..ground })));
                }
                let new = s.track.add(Item::Mesh(mesh));
                let (group, _) = group_of(there.get(&id).ok_or("the piece isn't in the track")?);
                let children = &mut node_mut(&mut s.track, group)?.children;
                let at = children.iter().position(|c| *c == Some(id)).map_or(children.len(), |k| k + 1);
                children.insert(at, Some(new));
                out.push(What::Piece(new));
            }
            What::Trigger(id) => {
                let n = triggers(&s.track).len();
                if n >= TRIGGERS {
                    return Err(format!("There are {n} triggers already, and the game has room for {TRIGGERS}."));
                }
                let copy = s.track.trigger(id).ok_or("that isn't a trigger")?.clone();
                let new = s.track.add(Item::Trigger(copy));
                trigger_mut(&mut s.track, id)?.next = Some(new);
                out.push(What::Trigger(new));
            }
            What::Point(_) => return Err("Points of the path can only be moved.".into()),
            What::Thing(_) => return Err(OF_OWN.into()),
        }
    }
    Ok(out)
}

pub fn deleted(s: &mut State, what: &[What]) -> Outcome<()> {
    let there = standing(&s.track);
    let mut groups = vec![];
    for &w in what {
        match w {
            What::Piece(id) => {
                let (group, _) = group_of(there.get(&id).ok_or("the piece isn't in the track")?);
                node_mut(&mut s.track, group)?.children.retain(|c| *c != Some(id));
                groups.push(group);
            }
            What::Trigger(id) => {
                unlink(&mut s.track, id)?;
            }
            What::Point(_) => return Err("Points of the path can only be moved.".into()),
            What::Thing(_) => return Err(OF_OWN.into()),
        }
    }
    stop_unused(&mut s.track);
    fit_groups(&mut s.track, groups)
}

/// Takes a trigger out of the row it is in.
fn unlink(track: &mut Track, id: Id) -> Outcome<()> {
    let next = track.trigger(id).ok_or("that isn't a trigger")?.next;
    let (_, mesh) = *triggers(track).iter().find(|t| t.0 == id).ok_or("no ground has that trigger")?;
    let ground = track.mesh(mesh).and_then(|m| m.surface).ok_or("no ground has that trigger")?;
    if track.surface(ground).and_then(|g| g.trigger) == Some(id) {
        surface_mut(track, ground)?.trigger = next;
        return Ok(());
    }
    let before = triggers(track).into_iter().map(|t| t.0).find(|&t| track.trigger(t).and_then(|t| t.next) == Some(id));
    trigger_mut(track, before.ok_or("no ground has that trigger")?)?.next = next;
    Ok(())
}

/// The trigger works while a pod is on this piece from now on.
pub fn trigger_to(s: &mut State, id: Id, mesh: Id) -> Outcome<()> {
    unlink(&mut s.track, id)?;
    let ground = ground_mut(&mut s.track, mesh)?;
    let first = ground.trigger.replace(id);
    trigger_mut(&mut s.track, id)?.next = first;
    Ok(())
}

/// The ground of a solid piece, made if it has none: one that says nothing is like none (`func_80040CE8`, `func_80066A80`).
fn ground_mut(track: &mut Track, mesh: Id) -> Outcome<&mut Surface> {
    let m = track.mesh(mesh).ok_or("that isn't a piece")?;
    if m.points.is_none() {
        return Err("Pods go through that piece: it is no ground.".into());
    }
    let id = match m.surface {
        Some(id) => id,
        None => {
            let id = track.add(Item::Surface(Surface { words: [0; 15], trigger: None }));
            mesh_mut(track, mesh)?.surface = Some(id);
            id
        }
    };
    surface_mut(track, id)
}

/// Gives the solid ones of these pieces a kind of ground, or takes it away.
pub fn ground(s: &mut State, what: &[What], bit: u32, on: bool) -> Outcome<()> {
    let mut any = false;
    for w in what {
        let What::Piece(id) = *w else { continue };
        if s.track.mesh(id).is_none_or(|m| m.points.is_none()) {
            continue;
        }
        any = true;
        let kinds = &mut ground_mut(&mut s.track, id)?.words[0x2C / 4];
        *kinds = if on { *kinds | 1 << bit } else { *kinds & !(1 << bit) };
    }
    if any { Ok(()) } else { Err("None of these pieces is solid.".into()) }
}

/// The pieces are there in these zones from now on, to look at and to hit ([`Scene::zones_at`](crate::scene::Scene::zones_at)): they go
/// into a group of their own right under the track's first node. (The originals keep what is seen and what is solid in different
/// groups, so theirs won't do for a piece that is both.)
pub fn belongs(s: &mut State, what: &[What], zones: [u32; 2]) -> Outcome<()> {
    let there = standing(&s.track);
    let top = s.track.heads.first().copied().flatten().ok_or("the track has no first node")?;
    let flags = zones.map(|z| z | 0xFF);
    let node = s.track.node(top).filter(|n| matches!(n.shape, Shape::Plain)).ok_or("the track's first node isn't a plain one")?;
    let fits = |id: &Id| s.track.node(*id).is_some_and(|n| n.flags == flags && matches!(n.shape, Shape::Group { .. }));
    let to = match node.children.iter().copied().flatten().find(fits) {
        Some(id) => id,
        None => {
            let group = Node { flags, halves: [0; 2], word: 0, children: vec![], shape: Shape::Group { bounds: [0.0; 6], lists: [0; 2] } };
            let id = s.track.add(Item::Node(group));
            node_mut(&mut s.track, top)?.children.push(Some(id));
            id
        }
    };
    let mut groups = vec![to];
    for w in what {
        let What::Piece(id) = *w else { continue };
        let p = there.get(&id).ok_or("the piece isn't in the track")?;
        let (from, _) = group_of(p);
        if from == to {
            continue;
        }
        if p.pose != HERE {
            let direction = |n: V3| sub(placed(&p.pose, n), placed(&p.pose, [0.0; 3]));
            reshape(&mut s.track, id, |q| placed(&p.pose, q), direction)?;
        }
        node_mut(&mut s.track, from)?.children.retain(|c| *c != Some(id));
        node_mut(&mut s.track, to)?.children.push(Some(id));
        groups.push(from);
    }
    fit_groups(&mut s.track, groups)
}

/// One way a texture is used: all a piece needs to have it too.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Look {
    pub texture: Picture,
    pub words: u32,
    pub drawing: Option<[u32; 13]>,
}

/// A [`Texture`] with its tiles, not their numbers in a track.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Picture {
    pub flags: u32,
    pub size4: [u16; 2],
    pub word8: u32,
    pub format: u16,
    pub half_e: u16,
    pub width: u16,
    pub height: u16,
    pub words: [u32; 2],
    pub tiles: [Option<[u32; 4]>; 6],
    pub word34: u32,
    pub index: u32,
    pub word3c: u32,
}

impl Look {
    /// The one that a material has.
    pub fn of(track: &Track, material: Id) -> Option<Look> {
        let m = track.material(material)?;
        let t = track.texture(m.texture?)?;
        let tiles = t.tiles.map(|id| if let Item::Tile(w) = track.item(id?) { Some(*w) } else { None });
        let drawing = m.drawing.and_then(|d| if let Item::Drawing(w) = track.item(d) { Some(*w) } else { None });
        let &Texture { flags, size4, word8, format, half_e, width, height, words, word34, index, word3c, .. } = t;
        Some(Look { texture: Picture { flags, size4, word8, format, half_e, width, height, words, tiles, word34, index, word3c }, words: m.words[0], drawing })
    }
}

/// An item that is the same as one there already isn't put in twice.
fn once(track: &mut Track, item: Item) -> Id {
    match track.items.iter().position(|i| **i == item) {
        Some(k) => Id(k as u32),
        None => track.add(item),
    }
}

/// Bits of a material's first word: its vertices have normals, not colours; not seen from behind (**guess**).
const LIT: u32 = 1;
const ONE_SIDE: u32 = 8;

/// What moves a material that no piece has any more goes: alone it can't be written so that it is read again.
fn stop_unused(track: &mut Track) {
    let used: HashSet<Id> = track.reached().into_iter().filter_map(|id| track.mesh(id)?.material).collect();
    if let Some(mut anims) = track.anims.take() {
        let alone = |id: Id| matches!(track.item(id), Item::Anim(a) if a.target.is_some_and(|t| track.material(t.item).is_some() && !used.contains(&t.item)));
        anims.retain(|&id| !alone(id));
        track.anims = Some(anims);
    }
}

/// The kinds of an animation that makes a texture run: across and along.
const RUNS: [u32; 2] = [11, 12];

/// What makes a material's texture run, each as if it ran nothing yet; and which of [`RUNS`].
fn running(track: &Track, material: Id) -> Vec<(usize, Anim)> {
    let its = |&id: &Id| if let Item::Anim(a) = track.item(id) { Some(a).filter(|a| a.target.is_some_and(|t| t.item == material)) } else { None };
    let run = |a: &Anim| Some((RUNS.iter().position(|&k| k == a.words[0x100 / 4] & 0xF)?, Anim { target: None, ..a.clone() }));
    track.anims.iter().flatten().filter_map(its).filter_map(run).collect()
}

/// Gives pieces another texture. It lies as the old one did, as many times across, and runs if that one did.
pub fn texture(s: &mut State, what: &[What], look: &Look) -> Outcome<()> {
    let mut made: HashMap<Option<Id>, Id> = HashMap::new();
    let mut any = false;
    for w in what {
        let What::Piece(id) = *w else { continue };
        let Some(mesh) = s.track.mesh(id).filter(|m| m.seen.is_some()) else { continue };
        any = true;
        let old = mesh.material;
        let before = old.and_then(|m| Look::of(&s.track, m));
        let runs = old.map_or(vec![], |m| running(&s.track, m));
        let new = *made.entry(old).or_insert_with(|| {
            let t = &look.texture;
            let mut words = t.words;
            if let Some(b) = &before {
                let part = |shift: u32, now: u16, was: u16| ((b.texture.words[0] >> shift & 0xFFFF) * now as u32 / (was as u32).max(1)).clamp(1, 0xFFFF);
                words[0] = part(16, t.width, b.texture.width) << 16 | part(0, t.height, b.texture.height);
            }
            // (One run is one picture: what runs can't be turned over every other time.)
            let turned = runs.iter().fold(0, |all, (k, _)| all | 1u32 << (4 - 4 * k));
            let tiles = t.tiles.map(|w| w.map(|mut w| {
                w[0] &= !turned;
                once(&mut s.track, Item::Tile(w))
            }));
            let texture = Texture {
                flags: t.flags,
                size4: t.size4,
                word8: t.word8,
                format: t.format,
                half_e: t.half_e,
                width: t.width,
                height: t.height,
                words,
                tiles,
                word34: t.word34,
                index: t.index,
                word3c: t.word3c,
            };
            let texture = once(&mut s.track, Item::Texture(texture));
            let was = old.and_then(|m| s.track.material(m)).map_or(ONE_SIDE, |m| m.words[0]);
            let own = LIT | ONE_SIDE;
            let drawing = look.drawing.map(|d| once(&mut s.track, Item::Drawing(d)));
            let material = Material { words: [look.words & !own | was & own, 0], texture: Some(texture), drawing };
            // (The same may be there and run, or not.)
            let (material, all) = (Item::Material(material), 0..s.track.items.len());
            if let Some(same) = all.map(|k| Id(k as u32)).find(|&id| *s.track.item(id) == material && running(&s.track, id) == runs) {
                return same;
            }
            let id = s.track.add(material);
            for (_, a) in &runs {
                let anim = s.track.add(Item::Anim(Anim { target: Some(id.into()), ..a.clone() }));
                s.track.anims.get_or_insert_default().push(anim);
            }
            id
        });
        let mesh = mesh_mut(&mut s.track, id)?;
        mesh.material = Some(new);
        if before.is_none() {
            lay(mesh, look);
        }
    }
    if !any {
        return Err("None of these pieces is seen: they can't have a texture.".into());
    }
    stop_unused(&mut s.track);
    Ok(())
}

/// Texture coordinates for a mesh that had none: laid on from the side it shows most of, a dot for each unit.
fn lay(mesh: &mut Mesh, look: &Look) {
    let Some(seen) = &mut mesh.seen else { return };
    let mut most = [0.0; 3];
    scene::corners(&seen.vertices, &seen.list, |t| {
        let [a, b, c] = t.map(|v| v.place.map(f32::from));
        let n = cross(sub(b, a), sub(c, a));
        most = std::array::from_fn(|k| most[k] + n[k].abs());
    });
    let side = (0..3).max_by(|&a, &b| most[a].total_cmp(&most[b])).unwrap_or(2);
    let [across, down] = [[1, 2], [0, 2], [0, 1]][side];
    let scale = [look.texture.words[0] >> 16, look.texture.words[0] & 0xFFFF].map(|s| s.max(1) as f32 / 65536.0 / 32.0);
    let middle: V3 = std::array::from_fn(|k| (mesh.bounds[k] + mesh.bounds[k + 3]) / 2.0);
    for v in &mut seen.vertices {
        let st = |axis: usize, k: usize| ((f32::from(v.place[axis]) - middle[axis]) / scale[k]).clamp(-32768.0, 32767.0) as i16;
        v.st = [st(across, 0), st(down, 1)];
    }
}
