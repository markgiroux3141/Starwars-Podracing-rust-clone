//! Scenery for tracks of one's own: things of the original tracks, and models of one's own. Only where such a thing stands there, or
//! the file's name, is kept with a track; what it looks like is read from the files each time.

use std::collections::HashMap;
use std::sync::Arc;

use assets::track::{Faces, Id, Item, Material, Mesh, Node, Seen, Shape, Surface, Track, Vertex};
use assets::Spline;

use crate::bake::{copied_part, group_node, light, material_of, seen};
use crate::change::{fit_mesh, reshape, Move, State};
use crate::draw::{self, Camera, Canvas, Layers};
use crate::game::Game;
use crate::maths::{add, bounds, cross, dot, length, placed, sub, times, undone, unit, within, Pose, HERE, V3};
use crate::model::{self, Dress, Model};
use crate::moving::{kept_from, moved_nodes, toppling, Chain};
use crate::native::Native;
use crate::recipe::{Outcome, Source, Thing, GROUNDS};
use crate::scene::{corners, footprint, Scene, What};

/// Something that can be put beside a road.
#[derive(Clone, Debug)]
pub struct Prop {
    pub source: Source,
    body: Body,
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
enum Body {
    /// Pieces of an original track.
    Original(Arc<Track>, Vec<Part>),
    File(Model),
    /// The game's own model of it, only to be shown here.
    Native(Arc<Track>),
}

#[derive(Clone, Debug)]
struct Part {
    mesh: Id,
    pose: Pose,
    /// The game shows it, and pods run into it.
    seen: bool,
    solid: bool,
    /// What moves it.
    chain: Option<Chain>,
}

/// What became of a thing in a new track.
#[derive(Default)]
pub struct Made {
    /// The nodes that have it all.
    pub nodes: Vec<Id>,
    /// Its pieces, each with the pose of the nodes above it at the start.
    pub pieces: Vec<(Id, Pose)>,
}

impl Made {
    /// All of it hangs in a node at this place now.
    fn is_kept_from(&mut self, place: V3) {
        let mut out = HERE;
        out[9..].copy_from_slice(&place);
        self.pieces.iter_mut().for_each(|p| p.1 = within(&out, &p.1));
    }
}

/// Wider than this is a part of the landscape.
pub const LARGE: f32 = 600.0;

/// Kinds of ground a thing keeps: those that need nothing else, and that no pod is put back on it.
fn kept(kinds: u32) -> u32 {
    kinds & GROUNDS.iter().fold(1 << 16, |all, bit| all | 1 << bit)
}

/// A thing where an original has it.
#[derive(Clone, Debug)]
pub struct There {
    /// Its shape: this one of the track's things ([`of_track`]), turned to the left by so many degrees.
    pub prop: Arc<Prop>,
    pub turn: f32,
    /// The middle of its foot, and how far that is above the ground.
    pub foot: V3,
    pub up: f32,
}

/// The things of an original track that can be seen, each shape once.
pub fn of_track(game: &Game, n: usize) -> Outcome<Vec<Arc<Prop>>> {
    Ok(all_of_track(game, n)?.0)
}

/// The same, and every one of them where it stands. (Not those that are the same shape in another order: their turn isn't known.)
pub fn all_of_track(game: &Game, n: usize) -> Outcome<(Vec<Arc<Prop>>, Vec<There>)> {
    let (track, path) = game.original(n)?;
    let state = State::new(track, path);
    let scene = Scene::new(&state.track, &state.spline, game.places[n].course, game);
    let track = Arc::new(state.track);
    let moved = moved_nodes(&track);
    let mut out: Vec<Prop> = vec![];
    let mut shapes: Vec<Vec<(Option<u32>, usize, usize)>> = vec![];
    let mut wide: Vec<f32> = vec![];
    // Of each shape its corners; which shape each thing has, how it is turned, its foot and how far that is up.
    let mut corners_of: Vec<Vec<V3>> = vec![];
    let mut there: Vec<(usize, f32, V3, f32)> = vec![];
    for ids in scene.things(&track) {
        let (mut parts, mut places, mut faces) = (vec![], vec![], 0);
        for &id in &ids {
            let (p, m) = (scene.piece(id).unwrap(), track.mesh(id).unwrap());
            let part = Part { mesh: id, pose: p.pose, seen: p.seen && m.seen.is_some(), solid: p.solid && m.points.is_some(), chain: Chain::of(&track, p, &moved) };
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
        let same = (0..out.len()).find(|&k| shapes[k] == shape && near(wide[k], reach) && near(out[k].high[2] - out[k].low[2], high[2] - low[2]));
        let but: Vec<What> = ids.iter().map(|&id| What::Piece(id)).collect();
        let below = scene.under([(low[0] + high[0]) / 2.0, (low[1] + high[1]) / 2.0, high[2]], &but);
        let tall = high[2] - low[2];
        let up = below.map_or(0.0, |(_, z)| low[2] - z).clamp(-0.7 * tall, 400.0).round();
        if let Some(k) = same {
            if let Some((turn, foot)) = turned(&corners_of[k], &places, out[k].foot()).filter(|_| scene.pieces.iter().any(|p| ids.contains(&p.mesh) && p.seen)) {
                there.push((k, turn, foot, up));
            }
            continue;
        }
        let source = Source::Original { track: n, middle: std::array::from_fn(|k| (low[k] + high[k]) / 2.0), size: sub(high, low) };
        let stands = foot_of(&places, low, high);
        out.push(Prop { source, body: Body::Original(track.clone(), parts), low, high, up, faces, stands });
        there.push((out.len() - 1, 0.0, out[out.len() - 1].foot(), up));
        shapes.push(shape);
        wide.push(reach);
        corners_of.push(places);
    }
    // (Bodies with many faces first, strips and single walls last.)
    let body = |p: &Prop| {
        let size = sub(p.high, p.low);
        p.faces as f32 * size.into_iter().fold(f32::MAX, f32::min) / size.into_iter().fold(1.0, f32::max)
    };
    let mut out: Vec<(usize, Arc<Prop>)> = out.into_iter().map(Arc::new).enumerate().collect();
    let there = there.into_iter().map(|(k, turn, foot, up)| There { prop: out[k].1.clone(), turn, foot, up }).collect();
    out.sort_by(|a, b| body(&b.1).total_cmp(&body(&a.1)));
    Ok((out.into_iter().map(|p| p.1).collect(), there))
}

/// How far to the left a shape is turned to be another, in degrees, and where a place of it is then. None if it isn't just that.
fn turned(from: &[V3], to: &[V3], place: V3) -> Option<(f32, V3)> {
    if from.len() != to.len() {
        return None;
    }
    let middle = |all: &[V3]| times(all.iter().fold([0.0; 3], |a, &b| add(a, b)), 1.0 / all.len() as f32);
    let (a, b) = (middle(from), middle(to));
    let (mut on, mut across) = (0.0, 0.0);
    for (&p, &q) in from.iter().zip(to) {
        let (p, q) = (sub(p, a), sub(q, b));
        on += p[0] * q[0] + p[1] * q[1];
        across += p[0] * q[1] - p[1] * q[0];
    }
    let turn = across.atan2(on);
    let (s, c) = turn.sin_cos();
    let moved = |p: V3| {
        let [x, y, z] = sub(p, a);
        add(b, [x * c - y * s, x * s + y * c, z])
    };
    let reach = from.iter().map(|&p| length(sub(p, a))).fold(0.0, f32::max);
    let fits = from.iter().zip(to).all(|(&p, &q)| length(sub(moved(p), q)) <= 0.05 * reach + 3.0);
    fits.then(|| (turn.to_degrees(), moved(place)))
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

pub(crate) fn triangles(s: &assets::track::Seen) -> usize {
    let mut n = 0;
    corners(&s.vertices, &s.list, |_| n += 1);
    n
}

/// The folder in `custom` for models of one's own.
pub const FOLDER: &str = "scenery";

/// The models there are, by their files' names.
pub fn files(game: &Game) -> Vec<String> {
    let all = std::fs::read_dir(game.custom.join(FOLDER)).into_iter().flatten().flatten();
    let mut out: Vec<String> = all.filter_map(|f| f.file_name().into_string().ok()).filter(|n| [".glb", ".gltf"].iter().any(|e| n.to_lowercase().ends_with(e))).collect();
    out.sort_by_key(|n| n.to_lowercase());
    out
}

/// A file's time and size: others when it has been written anew.
pub type Stamp = Option<(std::time::SystemTime, u64)>;

pub fn stamp(game: &Game, name: &str) -> Stamp {
    let m = std::fs::metadata(game.custom.join(FOLDER).join(name)).ok()?;
    Some((m.modified().ok()?, m.len()))
}

/// A model of one's own.
pub fn of_file(game: &Game, name: &str) -> Outcome<Arc<Prop>> {
    let file = game.custom.join(FOLDER).join(name);
    // (Only a file of that folder: a track may come from somebody else.)
    if std::path::Path::new(name).components().count() != 1 || !file.is_file() {
        return Err(format!("There is no file {name} in the folder custom/{FOLDER}."));
    }
    let model = model::read(&file, game).map_err(|e| format!("The file {name} can't be read: {e}."))?;
    let places: Vec<V3> = model.parts.iter().flat_map(|p| p.faces.iter().flatten().map(|c| c.at)).chain(model.solid.iter().flatten().copied()).collect();
    let (low, high) = bounds(places.iter().copied()).ok_or("there is nothing in it")?;
    let faces = model.parts.iter().map(|p| p.faces.len()).sum();
    // (The floor there is the ground here: what is below it goes into the ground.)
    Ok(Arc::new(Prop { source: Source::File(name.into()), stands: foot_of(&places, low, high), body: Body::File(model), low, high, up: low[2].round(), faces }))
}

/// One of the planet's own things, as it is on that planet.
pub fn of_planet(game: &Game, native: Native, planet: u8) -> Outcome<Arc<Prop>> {
    let (track, [low, high], faces) = native.model(game, planet)?;
    // (Fire comes from below.)
    let low = if native == Native::Fire { [low[0], low[1], low[2].max(0.0)] } else { low };
    let up = match native {
        Native::Balloon => 300.0,
        Native::Light => 60.0,
        _ => 0.0,
    };
    Ok(Arc::new(Prop { source: Source::Planet(native), body: Body::Native(track), low, high, up, faces, stands: vec![] }))
}

/// What shows a light: it, the box around it, how many faces it has.
pub(crate) fn star() -> Outcome<(Arc<Track>, [V3; 2], usize)> {
    const SIZE: f32 = 12.0;
    let (model, mut track) = (model::star(SIZE), Track::default());
    let meshes = put_model(&model, &mut track, &Move::about([0.0; 3]), false, &mut Shared::default())?;
    let whole = group_node(&mut track, &meshes);
    track.heads = vec![Some(whole)];
    Ok((Arc::new(track), [[-SIZE; 3], [SIZE; 3]], model.parts[0].faces.len()))
}

/// Faces in one piece at the most (the originals' largest have a few hundred).
const PIECE: usize = 300;

fn put_model(model: &Model, to: &mut Track, m: &Move, solid: bool, shared: &mut Shared) -> Outcome<Vec<Id>> {
    let mut out = vec![];
    let whole = |p: V3| -> Outcome<[i16; 3]> {
        let p = m.place(p).map(f32::round);
        if p.iter().all(|c| c.abs() < 32767.0) { Ok(p.map(|c| c as i16)) } else { Err("It is too large: the game can't keep places beyond 32767.".into()) }
    };
    let real = |t: &[[i16; 3]; 3]| {
        let [a, b, c] = t.map(|p| p.map(f32::from));
        length(cross(sub(b, a), sub(c, a))) > 0.5
    };
    let mesh = |to: &mut Track, material: Option<Id>, seen: Option<Seen>, points: Option<Vec<[i16; 3]>>| {
        let groups = points.as_ref().map_or(0, |p| p.len() as u16 / 3);
        let mut mesh = Mesh { material, surface: None, bounds: [0.0; 6], groups, faces: Faces::Triangles, lengths: None, other: None, points, seen, word: 0 };
        fit_mesh(&mut mesh);
        to.add(Item::Mesh(mesh))
    };
    let mut first = None;
    for part in &model.parts {
        let material = *shared.entry((std::ptr::from_ref(part).cast(), Id(0))).or_insert_with(|| match &part.look {
            Dress::Picture(look) => material_of(to, look),
            Dress::Plain { words, drawing } => {
                let drawing = Some(to.add(Item::Drawing(*drawing)));
                to.add(Item::Material(Material { words: [*words, 0], texture: None, drawing }))
            }
        });
        first.get_or_insert(material);
        // (A vertex's numbers for a dot; the picture again after so many, turned over or not.)
        let (st, again) = match &part.look {
            Dress::Picture(l) => ([l.texture.words[0] >> 16, l.texture.words[0] & 0xFFFF].map(|s| 32.0 * 65536.0 / s as f32), [l.texture.width, l.texture.height].map(|w| 2.0 * f32::from(w))),
            Dress::Plain { .. } => ([0.0; 2], [1.0; 2]),
        };
        for faces in part.faces.chunks(PIECE) {
            let mut corners = vec![];
            for f in faces {
                let shift: [f32; 2] = std::array::from_fn(|k| {
                    let (low, high) = f.iter().fold((f32::MAX, f32::MIN), |(l, h), c| (l.min(c.dots[k]), h.max(c.dots[k])));
                    ((low + high) / 2.0 / again[k]).round() * again[k]
                });
                let places = [whole(f[0].at)?, whole(f[1].at)?, whole(f[2].at)?];
                if !real(&places) {
                    continue;
                }
                corners.push(std::array::from_fn(|k| {
                    let c = &f[k];
                    let light = light(m.way(c.up));
                    let [r, g, b] = c.colour.map(|v| (v * light * 255.0).round().clamp(0.0, 255.0) as u8);
                    // (Of a picture held at its edge no numbers repeat.)
                    Vertex { place: places[k], flag: 0, st: std::array::from_fn(|k| ((c.dots[k] - if held(&part.look, k) { 0.0 } else { shift[k] }) * st[k]).round().clamp(-32768.0, 32767.0) as i16), colour: [r, g, b, 255] }
                }));
            }
            if corners.is_empty() {
                continue;
            }
            let points = (solid && model.solid.is_empty()).then(|| corners.iter().flatten().map(|v: &Vertex| v.place).collect());
            out.push(mesh(to, Some(material), Some(seen(&corners)), points));
        }
    }
    for faces in model.solid.chunks(PIECE).filter(|_| solid) {
        let mut points = vec![];
        for f in faces {
            let places = [whole(f[0])?, whole(f[1])?, whole(f[2])?];
            if real(&places) {
                points.extend(places);
            }
        }
        if !points.is_empty() {
            out.push(mesh(to, first, None, Some(points)));
        }
    }
    Ok(out)
}

/// The picture isn't repeated this way: across, down.
fn held(look: &Dress, k: usize) -> bool {
    let Dress::Picture(l) = look else { return false };
    l.texture.tiles[0].is_some_and(|t| t[0] >> (4 - 4 * k) & 2 != 0)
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
        match &self.body {
            Body::Original(_, parts) => parts.iter().any(|p| p.solid),
            Body::File(_) => true,
            Body::Native(_) => false,
        }
    }

    /// Something of it moves in the original it is from.
    pub fn moves(&self) -> bool {
        matches!(&self.body, Body::Original(_, parts) if parts.iter().any(|p| p.chain.is_some()))
    }

    /// The game's own model of it, if it has one.
    pub fn native(&self) -> Option<&Arc<Track>> {
        if let Body::Native(track) = &self.body { Some(track) } else { None }
    }

    /// The original it is from.
    pub fn track(&self) -> Option<&Arc<Track>> {
        if let Body::Original(track, _) = &self.body { Some(track) } else { None }
    }

    /// The thing put into a track as it is wanted there, its foot at a place.
    pub fn stand(&self, to: &mut Track, t: &Thing, foot: V3, shared: &mut Shared) -> Outcome<Made> {
        let m = self.moved_to(foot, t.turn, t.size);
        let Some(motion) = t.motion.as_ref().filter(|m| m.moves()) else { return self.put(to, &m, t.solid, t.still, shared) };
        let middle = m.place(times(add(self.low, self.high), 0.5));
        let mut made = self.put(to, &kept_from(&m, middle), t.solid, t.still, shared)?;
        let once = t.happens.and_then(|h| crate::moving::speed_of(h.what));
        made.nodes = vec![motion.put(to, middle, t.turn, once, made.nodes)];
        made.is_kept_from(middle);
        Ok(made)
    }

    /// The same for a thing that is to topple towards a side, by the longest way it can: `room` says how far something may be turned
    /// about a place, so and so high.
    pub fn topple(&self, to: &mut Track, t: &Thing, foot: V3, side: V3, room: impl Fn(V3, f32) -> f32, shared: &mut Shared) -> Outcome<Made> {
        let m = self.moved_to(foot, t.turn, t.size);
        // (About the edge of its foot.)
        let edge = self.stands.iter().map(|&p| dot(m.way(p), side) * t.size).fold(0.0, f32::max);
        let about = add(foot, times(side, edge));
        let high = (self.high[2] - self.low[2]) * t.size;
        let mut made = self.put(to, &kept_from(&m, about), t.solid, true, shared)?;
        made.nodes = vec![toppling(to, about, side, room(about, high), high, made.nodes)];
        made.is_kept_from(about);
        Ok(made)
    }

    /// Put into a track. If it is to be solid and wasn't, what is seen of it is. What moved there still moves, unless it is to stand
    /// still.
    pub fn put(&self, to: &mut Track, m: &Move, solid: bool, still: bool, shared: &mut Shared) -> Outcome<Made> {
        let mut made = Made::default();
        let mut hang = |to: &mut Track, chain: Option<(&Track, &Chain)>, meshes: Vec<Id>| {
            if meshes.is_empty() {
                return;
            }
            let group = group_node(to, &meshes);
            let (node, pose) = chain.map_or((group, HERE), |(from, c)| c.put(from, to, m, vec![group]));
            made.nodes.push(node);
            made.pieces.extend(meshes.into_iter().map(|id| (id, pose)));
        };
        let (track, parts) = match &self.body {
            Body::Original(track, parts) => (track, parts),
            Body::Native(_) => return Ok(made),
            Body::File(model) => {
                let meshes = put_model(model, to, m, solid, shared)?;
                hang(to, None, meshes);
                return Ok(made);
            }
        };
        let chain = |p: &Part| p.chain.as_ref().filter(|_| !still).map(|c| c.last());
        let mut movers: Vec<Option<Id>> = vec![None];
        for p in parts {
            if !movers.contains(&chain(p)) {
                movers.push(chain(p));
            }
        }
        for mover in movers {
            let with: Vec<&Part> = parts.iter().filter(|p| chain(p) == mover).collect();
            let chain = with.iter().find_map(|p| p.chain.as_ref()).filter(|_| mover.is_some());
            let meshes = self.meshes(track, &with, chain.is_some(), to, m, solid, shared)?;
            hang(to, chain.map(|c| (&**track, c)), meshes);
        }
        Ok(made)
    }

    /// These parts as pieces of another track, or of a node there that moves.
    #[allow(clippy::too_many_arguments)]
    fn meshes(&self, track: &Track, parts: &[&Part], hung: bool, to: &mut Track, m: &Move, solid: bool, shared: &mut Shared) -> Outcome<Vec<Id>> {
        let larger = Move { size: m.size, ..Move::about([0.0; 3]) };
        let mut out = vec![];
        let as_seen = solid && !self.solid();
        for p in parts {
            let (seen, hit) = (p.seen, p.solid && solid || p.seen && as_seen);
            if !(seen || hit) {
                continue;
            }
            let from = track.mesh(p.mesh).ok_or("a piece is missing")?;
            let material = from.material.map(|id| copied_part(track, id, to, shared));
            let kinds = from.surface.filter(|_| hit).and_then(|s| track.surface(s)).map_or(0, |s| kept(s.kinds()));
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
            // (In a node that moves only what it isn't told by that.)
            let (pose, m) = p.chain.as_ref().filter(|_| hung).map_or((&p.pose, m), |c| (&c.rest, &larger));
            let origin = placed(pose, [0.0; 3]);
            reshape(to, id, |q| m.place(placed(pose, q)), |n| m.way(sub(placed(pose, n), origin)))?;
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
        if let Body::Native(track) = &self.body {
            t = Track::clone(track);
        } else {
            let made = self.put(&mut t, &self.moved_to([0.0; 3], 0.0, size), false, true, &mut Shared::new()).unwrap_or_default();
            let children = made.nodes.into_iter().map(Some).collect();
            let whole = t.add(Item::Node(Node { flags: [u32::MAX; 2], halves: [0; 2], word: 0, children, shape: Shape::Plain }));
            t.heads = vec![Some(whole)];
        }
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
