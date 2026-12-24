//! What the game reads, made of a [`Recipe`]: the model, the race's path and the flight before the race.
//!
//! Across the way there is always the same row of places, from the left to the right: the foot of the bank, the top of the wall, the
//! edge of the road, the road, and the same again. Rows one behind the other make the faces. Around it lies the land, a net of
//! heights that keeps below the road everywhere, so that nothing has to be cut out of it.
//!
//! The road is cut into pieces no longer than a stretch: at the start of a race the game notes for each piece of ground which part of
//! the path runs over it, and finds a pod's place on the way by the piece below it (`func_8007F098`, `func_800807E0`).

use std::collections::HashMap;
use std::sync::Arc;

use assets::track::{Anim, Draw, Faces, Id, Item, Layout, Material, Mesh, Node, Seen, Shape, Surface, Texture, Track, Values, Vertex};
use assets::{Format, Spline, SplinePoint};

use crate::change::Look;
use crate::coats::{Coat, Coats, Role, ROLES};
use crate::game::Game;
use crate::maths::{add, cross, dot, length, sub, times, unit, V3};
use crate::recipe::{Outcome, Recipe, ABOVE, BENT};
use crate::scene::along;

/// Something that isn't right yet.
#[derive(Clone, Debug, PartialEq)]
pub struct Problem {
    /// The point it is about (the stretch from there on).
    pub at: Option<usize>,
    pub text: String,
    /// The game couldn't take it: no race with it.
    pub stops: bool,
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
    pub problems: Vec<Problem>,
    pub gauges: Vec<Gauge>,
    /// How long a lap is.
    pub lap: f32,
}

/// Nodes a path can have: with more the game doesn't measure it, and there are no laps (`func_800801B8`).
pub const MOST_STRETCHES: usize = 250;
/// Bytes for the model and its textures, as measured: what a race with 12 pods leaves free of the heap, and a tenth kept.
pub const ROOM: usize = 3_100_000;
/// A picture's list of commands has 10000 (`0x13880` bytes, `func_80087198`); the pods, their smoke and the display took up to 4000 of
/// them on the originals. A piece takes about [`COMMANDS`].
pub const LIST: usize = 6000;
const COMMANDS: usize = 14;
/// The files keep places as whole numbers up to 32767.
const FARTHEST: f32 = 32000.0;

/// From the top of a wall (or the edge of the road) out to the bank's foot.
const FOOT: f32 = 70.0;
/// A wall leans out by this part of its height.
const WALL_OUT: f32 = 0.15;
/// The land is at least this far below the road.
const BELOW: f32 = 34.0;
/// Land around the outermost roads.
const MARGIN: f32 = 1700.0;

/// A row of places across the way.
struct Row {
    at: V3,
    /// Across the road, as it leans; and level.
    right: V3,
    out: V3,
    ahead: V3,
    half: f32,
    walls: [f32; 2],
    /// So far from the start, along the way.
    far: f32,
    stretch: usize,
    /// It goes over another stretch: no bank there.
    bridge: bool,
}

impl Row {
    fn side(s: usize) -> f32 {
        [-1.0, 1.0][s]
    }

    fn edge(&self, s: usize) -> V3 {
        add(self.at, times(self.right, Row::side(s) * self.half))
    }

    fn top(&self, s: usize) -> V3 {
        let h = self.walls[s];
        add(add(self.edge(s), times(self.out, Row::side(s) * h * WALL_OUT)), [0.0, 0.0, h])
    }

    /// From the middle to the bank's foot, level.
    fn reach(&self) -> f32 {
        self.half + self.walls[0].max(self.walls[1]) * WALL_OUT + FOOT
    }

    fn lowest(&self) -> f32 {
        self.edge(0)[2].min(self.edge(1)[2])
    }
}

fn soft(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn flat(a: V3, b: V3) -> f32 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

/// The rows of the whole round, and how long it is.
fn rows(r: &Recipe, path: &Spline) -> (Vec<Row>, f32) {
    const STEP: f32 = 75.0;
    let n = r.points.len();
    let mut out: Vec<Row> = vec![];
    let mut far = 0.0;
    for k in 0..n {
        let next = (k + 1) % n;
        let at = |t: f32| sub(along(path, k, next, t), [0.0, 0.0, ABOVE]);
        let long: f32 = (0..16).map(|i| length(sub(at((i + 1) as f32 / 16.0), at(i as f32 / 16.0)))).sum();
        let steps = ((long / STEP).ceil() as usize).clamp(4, 40);
        let (a, b) = (&r.points[k], &r.points[next]);
        for i in 0..steps {
            let t = i as f32 / steps as f32;
            let ahead = unit(sub(at(t + 0.01), at(t - 0.01)));
            let level = unit(cross(ahead, [0.0, 0.0, 1.0]));
            let part = |x: f32, y: f32| x + (y - x) * soft(t);
            let lean = part(a.lean, b.lean).to_radians();
            let up = cross(level, ahead);
            let here = at(t);
            if let Some(last) = out.last() {
                far += length(sub(here, last.at));
            }
            out.push(Row {
                at: here,
                right: sub(times(level, lean.cos()), times(up, lean.sin())),
                out: level,
                ahead,
                half: part(a.width, b.width) / 2.0,
                walls: std::array::from_fn(|s| part(a.walls[s], b.walls[s]).max(0.0)),
                far,
                stretch: k,
                bridge: false,
            });
        }
    }
    let round = far + length(sub(out[0].at, out[out.len() - 1].at));
    (out, round)
}

/// Where stretches come over or into one another.
fn crossings(rows: &mut [Row], round: f32, problems: &mut Vec<Problem>) {
    let mut over = vec![false; rows.len()];
    let mut said: Vec<usize> = vec![];
    for i in 0..rows.len() {
        for j in 0..i {
            let (a, b) = (&rows[i], &rows[j]);
            let (between, wide) = (flat(a.at, b.at), a.half + b.half + 2.0 * 20.0);
            let apart = (a.far - b.far).min(round - (a.far - b.far));
            if between >= wide || apart < 2.0 * wide {
                continue;
            }
            let (high, k, low) = if a.at[2] > b.at[2] { (a, i, b) } else { (b, j, a) };
            let up = high.lowest() - low.at[2];
            if up > BELOW {
                over[k] = true;
            }
            if up < 90.0 && !said.contains(&high.stretch) {
                said.push(high.stretch);
                let text = if up > BELOW { format!("It goes over another stretch, but only {up:.0} above it: a pod needs 90.") } else { "It runs into another stretch.".into() };
                problems.push(Problem { at: Some(high.stretch), text, stops: false });
            }
        }
    }
    let n = rows.len();
    for (k, r) in rows.iter_mut().enumerate() {
        r.bridge = over[k] || over[(k + 1) % n] || over[(k + n - 1) % n];
    }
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
}

/// How much light falls on something that looks this way; 1 on level ground.
fn light(n: V3) -> f32 {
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
    /// The picture is the same again after so many dots, turned over or not.
    again: [f32; 2],
    /// A vertex's numbers for a dot.
    st: [f32; 2],
}

fn cloth<'a>(track: &mut Track, coat: &'a Coat, size: f32) -> Cloth<'a> {
    /// The bits of a material's first word for normals instead of colours, and for one side only (`change::texture`).
    const LIT: u32 = 1;
    const ONE_SIDE: u32 = 8;
    let l = &coat.look;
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
    let material = track.add(Item::Material(Material { words: [l.words & !LIT | ONE_SIDE, 0], texture: Some(texture), drawing }));
    let scale = [t.words[0] >> 16, t.words[0] & 0xFFFF].map(|s| s.max(1) as f32);
    let masks = t.tiles[0].map_or([6, 6], |w| [w[1] >> 24 & 0xF, w[1] >> 16 & 0xF]);
    Cloth { coat, material, dot: coat.dot * size.clamp(0.05, 50.0), again: masks.map(|m| 2.0 * (1u32 << m) as f32), st: scale.map(|s| 32.0 * 65536.0 / s) }
}

fn whole(p: V3) -> [i16; 3] {
    p.map(|c| c.round().clamp(-32768.0, 32767.0) as i16)
}

/// The model being made.
struct Work {
    track: Track,
    root: Vec<Option<Id>>,
    surfaces: HashMap<u32, Id>,
    faces: usize,
    meshes: usize,
}

impl Work {
    /// A piece that is seen and solid.
    fn mesh(&mut self, faces: &Faces4, cloth: &Cloth, ground: u32) -> Option<Id> {
        // (Of the picture's repeats the ones around 0, since the numbers of a vertex don't go far.)
        let shift: [f32; 2] = std::array::from_fn(|k| {
            let all = faces.0.iter().flatten().map(|c| c.dots[k]);
            let (low, high) = all.fold((f32::MAX, f32::MIN), |(l, h), d| (l.min(d), h.max(d)));
            ((low + high) / 2.0 / cloth.again[k]).round() * cloth.again[k]
        });
        let (mut points, mut corners): (Vec<[i16; 3]>, Vec<[Vertex; 3]>) = (vec![], vec![]);
        for f in &faces.0 {
            let v = f.map(|c| {
                let colour = cloth.coat.colour.map(|k| (k * c.light * 255.0).round().clamp(0.0, 255.0) as u8);
                Vertex {
                    place: whole(c.at),
                    flag: 0,
                    st: std::array::from_fn(|k| ((c.dots[k] - shift[k]) * cloth.st[k]).round().clamp(-32768.0, 32767.0) as i16),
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
        self.faces += corners.len();
        self.meshes += 1;
        let surface = (ground != 0).then(|| {
            *self.surfaces.entry(ground).or_insert_with(|| {
                let mut words = [0; 15];
                words[0x2C / 4] = ground;
                self.track.add(Item::Surface(Surface { words, trigger: None }))
            })
        });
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
        if meshes.is_empty() {
            return;
        }
        let boxes: Vec<[f32; 6]> = meshes.iter().map(|&m| self.track.mesh(m).unwrap().bounds).collect();
        let bounds = std::array::from_fn(|k| boxes.iter().map(|b| b[k]).reduce(if k < 3 { f32::min } else { f32::max }).unwrap());
        let node = Node { flags: [u32::MAX; 2], halves: [0; 2], word: 0, children: meshes.iter().map(|&m| Some(m)).collect(), shape: Shape::Group { bounds, lists: [0; 2] } };
        let id = self.track.add(Item::Node(node));
        self.root.push(Some(id));
    }
}

/// Vertices and a list for the chip, which has room for 32 at a time.
fn seen(corners: &[[Vertex; 3]]) -> Seen {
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
    fn part(from: &Track, id: Id, to: &mut Track, made: &mut HashMap<Id, Id>) -> Id {
        if let Some(&there) = made.get(&id) {
            return there;
        }
        let mut item = from.item(id).clone();
        let mut other = |id: Option<Id>| id.map(|id| part(from, id, to, made));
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
        made.insert(id, new);
        new
    }
    part(from, id, to, &mut HashMap::new())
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
    let mut words = [0; 75];
    for at in [0xF4, 0xF8, 0xFC, 0x108, 0x10C] {
        words[at / 4] = FLIGHT.to_bits();
    }
    (words[0x100 / 4], words[0x110 / 4], words[0x128 / 4]) = (0x1100_0039, 1.0f32.to_bits(), 1);
    let anim = Anim { words, times: vec![0.0, FLIGHT], values: Values::Numbers([from, to].concat()), target: Some(node.into()) };
    let anim = track.add(Item::Anim(anim));
    track.anims = Some(vec![anim]);
    node
}

/// A track, and one of its textures.
pub type Choice = (usize, Look);

/// Textures and skies that were looked for once.
#[derive(Default)]
pub struct Shelf {
    coats: HashMap<usize, Arc<Coats>>,
    skies: HashMap<usize, Arc<Track>>,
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
    let (mut rows, round) = rows(r, &path);
    crossings(&mut rows, round, &mut problems);
    let land = Land::new(&rows, r.hills.clamp(0.0, 2000.0));

    let mut w = Work { track: Track::default(), root: vec![], surfaces: HashMap::new(), faces: 0, meshes: 0 };
    let mut coats = vec![];
    for role in ROLES {
        let c = r.coats[role as usize];
        let coat = shelf.coats(game, c.track)?.get(c.texture).cloned();
        coats.push(coat.ok_or_else(|| format!("There is no texture {} for the {} in track {}.", c.texture, role.name(), c.track))?);
    }
    let mut cloths: Vec<Cloth> = vec![];
    for (c, named) in coats.iter().zip(&r.coats) {
        cloths.push(cloth(&mut w.track, c, named.size));
    }
    // Along the way each picture fits a whole number of times, so that there is no seam at the start.
    let along: Vec<f32> = cloths.iter().map(|c| round / ((round / (c.dot * c.again[1])).round().max(1.0) * c.again[1])).collect();
    // No piece longer than its vertices' numbers go.
    let longest = (cloths[..3].iter().zip(&along)).map(|(c, dot)| (60000.0 / c.st[1] - 2.0 * c.again[1]) * dot).fold(700.0, f32::min);

    let mut stretch = HashMap::new();
    let mut from = 0;
    while from < rows.len() {
        let k = rows[from].stretch;
        let mut to = from + 1;
        while to < rows.len() && rows[to].stretch == k && rows[to].far - rows[from].far < longest {
            to += 1;
        }
        let far = |i: usize| if i < rows.len() { rows[i].far } else { round };
        let part = |role: Role, spans: &dyn Fn(&Row) -> Vec<Across>| {
            let c = &cloths[role as usize];
            let corner = |i: usize, (at, light, across): (V3, f32, f32)| Corner { at, dots: [across / c.dot, far(i) / along[role as usize]], light };
            let mut faces = Faces4::default();
            for i in from..to {
                let (a, b) = (spans(&rows[i]), spans(&rows[(i + 1) % rows.len()]));
                for (a, b) in a.iter().zip(&b) {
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
        let road = part(Role::Road, &|row| {
            const PARTS: usize = 4;
            let at = |k: usize| add(row.at, times(row.right, (k as f32 / PARTS as f32 * 2.0 - 1.0) * row.half));
            // (A little darker at the foot of a wall.)
            let dark = |k: usize| if k == 0 && row.walls[0] > 5.0 || k == PARTS && row.walls[1] > 5.0 { 0.78 } else { 1.0 };
            (0..PARTS).map(|k| span(row, at(k), at(k + 1), (k as f32 / PARTS as f32 * 2.0 - 1.0) * row.half, [dark(k), dark(k + 1)])).collect()
        });
        // (Not from the picture's very edge: some have dots of another colour there.)
        let in_from = 2.0 * cloths[Role::Wall as usize].dot;
        let walls = part(Role::Wall, &|row| vec![span(row, row.top(0), row.edge(0), in_from, [1.1, 0.8]), span(row, row.edge(1), row.top(1), in_from, [0.8, 1.1])]);
        let banks = part(Role::Bank, &|row| {
            let foot = |s: usize| {
                let top = row.top(s);
                if row.bridge {
                    let p = add(top, times(row.out, Row::side(s) * 6.0));
                    return [p[0], p[1], row.edge(s)[2] - 22.0];
                }
                let p = add(top, times(row.out, Row::side(s) * FOOT));
                [p[0], p[1], (land.at(p) - 12.0).min(top[2] - 4.0)]
            };
            let (left, right) = (foot(0), foot(1));
            // (Under a bridge there is a face too; elsewhere it is nothing.)
            let below = if row.bridge { (right, left) } else { (right, right) };
            vec![span(row, left, row.top(0), 0.0, [0.85, 1.0]), span(row, row.top(1), right, 0.0, [1.0, 0.85]), span(row, below.0, below.1, 0.0, [0.7, 0.7])]
        });
        let made = [(road, Role::Road, r.points[k].ground), (walls, Role::Wall, 0), (banks, Role::Bank, 0)].map(|(f, role, ground)| w.mesh(&f, &cloths[role as usize], ground));
        let made: Vec<Id> = made.into_iter().flatten().collect();
        stretch.extend(made.iter().map(|&m| (m, k)));
        w.group(&made);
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
                        Corner { at, dots: [at[0] / c.dot, at[1] / c.dot], light: light(land.up(i, j)) }
                    }));
                }
            }
            let mesh = w.mesh(&faces, c, 0);
            w.group(mesh.as_slice());
        }
    }

    let (flight, looked) = flight(&rows[0], &land);
    let target = looked_at(&mut w.track, looked);
    w.root.insert(0, Some(target));
    let root = Node { flags: [u32::MAX; 2], halves: [0; 2], word: 0, children: std::mem::take(&mut w.root), shape: Shape::Plain };
    let root = w.track.add(Item::Node(root));
    let sky = shelf.sky(game, r.sky)?;
    let sky = sky.heads.get(2).copied().flatten().map(|id| graft(&sky, id, &mut w.track));
    // (The game takes the flight's node by the course: all are the same one here.)
    w.track.heads = vec![Some(root), Some(root), sky, Some(target), Some(target), Some(target)];

    let mut b = Baked { track: w.track, path, flight, stretch, problems, gauges: vec![], lap: round };
    look_over(&mut b, r, &rows, (w.meshes, w.faces));
    Ok(b)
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

/// Problems and gauges.
fn look_over(b: &mut Baked, r: &Recipe, rows: &[Row], (meshes, faces): (usize, usize)) {
    let mut say = |at: Option<usize>, stops: bool, text: String| b.problems.push(Problem { at, text, stops });
    let n = r.points.len();
    for k in 0..n {
        let here: Vec<usize> = (0..rows.len()).filter(|&i| rows[i].stretch == k).collect();
        let next = |i: usize| &rows[(i + 1) % rows.len()];
        let tight = here.iter().any(|&i| {
            let (a, b) = (&rows[i], next(i));
            let way = sub(b.at, a.at);
            (0..2).any(|s| dot(sub(b.top(s), a.top(s)), way) < 0.12 * dot(way, way))
        });
        if tight {
            say(Some(k), false, "The bend is too tight for a road this wide.".into());
        }
        let steep = here.iter().map(|&i| rows[i].ahead[2].abs() / rows[i].ahead[0].hypot(rows[i].ahead[1]).max(0.01)).fold(0.0, f32::max);
        if steep > 0.4 {
            say(Some(k), false, format!("It is very steep ({:.0} %): pods lose the ground or stand still.", steep * 100.0));
        }
        let p = &r.points[k];
        if p.width < 70.0 {
            say(Some(k), false, "The road is very narrow here: a pod is about 40 wide.".into());
        }
        let long = length(sub(r.points[(k + 1) % n].at, p.at));
        if long < 30.0 {
            say(Some(k), true, "This point and the next are in the same place.".into());
        } else if long > 3000.0 {
            say(Some(k), false, "It is a long way to the next point: put one between them.".into());
        }
    }
    // The grid: rows of four, 20 apart, from 100 to 190 behind the first point, straight back whatever the road does.
    let first = &rows[0];
    let off = [100.0, 130.0, 160.0, 190.0].iter().any(|&back| {
        let p = sub(first.at, times(first.ahead, back));
        let near = rows.iter().min_by(|a, b| flat(a.at, p).total_cmp(&flat(b.at, p))).unwrap();
        flat(near.at, p) + 45.0 > near.half || (near.at[2] - p[2]).abs() > 25.0
    });
    if off {
        say(Some(0), false, "The racers wait up to 190 behind the first point, four in a row: the road has to be straight, level and 100 wide there.".into());
    }
    // (`func_80070BBC`: a wrecked pod looks for ground without lava along the way, and never stops looking.)
    let safe = r.points.iter().filter(|p| p.ground & 1 << 13 == 0).count();
    if safe == 0 {
        say(None, true, "All of the road is lava: a wrecked pod has nowhere to start again.".into());
    }
    let far = rows.iter().flat_map(|r| r.at).map(f32::abs).fold(0.0, f32::max) + MARGIN;
    let bytes = weight(&b.track).unwrap_or(usize::MAX);
    b.gauges = vec![
        Gauge { name: "Points", used: n as f32, room: MOST_STRETCHES as f32, what: "that is how many the game counts laps with" },
        Gauge { name: "Memory", used: bytes as f32 / 1024.0, room: ROOM as f32 / 1024.0, what: "KB for the model and its textures" },
        Gauge { name: "Picture", used: (meshes * COMMANDS) as f32, room: LIST as f32, what: "commands to draw all of it at once; the pods need the rest of the 10000" },
        Gauge { name: "Distance", used: far, room: FARTHEST, what: "from the middle of the world to the farthest edge of the land" },
        Gauge { name: "Faces", used: faces as f32, room: 16000.0, what: "as many as the largest original has; more only makes the drawing slower" },
    ];
    for g in &b.gauges {
        if g.used > g.room && g.name != "Faces" {
            b.problems.push(Problem { at: None, text: format!("{}: {:.0} of {:.0} ({}).", g.name, g.used, g.room, g.what), stops: true });
        }
    }
    b.problems.sort_by_key(|p| !p.stops);
}
