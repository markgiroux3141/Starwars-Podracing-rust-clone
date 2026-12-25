//! Things the game has of its own for a planet: with every track there it loads their models (`func_8007E0EC`), and a trigger says
//! where one is. So a track only has the place, and a planet only its own.

use std::collections::HashMap;
use std::sync::Arc;

use assets::track::{Draw, Id, Item, Node, Seen, Shape, Track, Values};
use assets::Spline;

use crate::game::Game;
use crate::maths::{add, cross, dot, placed, times, undone, unit, Pose, V3};
use crate::recipe::Outcome;
use crate::scene::Scene;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Native {
    /// Tatooine's; floats along a way.
    Balloon,
    /// Ando Prime's yellow arrows: a pod knocks one over.
    Sign,
    /// Aquilaris': swims along a way.
    Swimmer,
    /// Mon Gazza's.
    Digger,
    /// A torch's, Baroonda's and Mon Gazza's.
    Flame,
    /// Out of the ground when pods come, again and again: Baroonda's and Malastare's.
    Fire,
    /// What shines: a lamp's light, on every planet. It is no model and has no trigger: the track has a list of the places.
    Light,
}

pub struct Info {
    pub what: Native,
    /// In the files of tracks.
    pub key: &'static str,
    pub name: &'static str,
    pub hint: &'static str,
    /// The planets that have it: the kind of trigger, the model (0 and 0 for the light), how much larger than that it is there.
    planets: &'static [(u8, u16, usize, f32)],
    /// It can go along a way of its own.
    pub goes: bool,
}

/// The places where snow falls: the game has the pictures for that or those for lights (`func_8005D324`).
pub const SNOWS: std::ops::RangeInclusive<usize> = 2..=4;
/// So many lights the game can have in a track (`func_8000FF54`).
pub const MOST_LIGHTS: usize = 40;

pub const ALL: [Info; 7] = [
    Info { what: Native::Balloon, key: "balloon", name: "Balloon", hint: "Hangs in the air, or floats there and back. Pods go through it.", planets: &[(0, 208, 292, 1.0)], goes: true },
    Info { what: Native::Sign, key: "sign", name: "Arrow sign", hint: "A pod knocks it over.", planets: &[(1, 108, 191, 1.0)], goes: false },
    Info { what: Native::Swimmer, key: "swimmer", name: "Sea monster", hint: "Swims on the spot, or there and back.", planets: &[(2, 308, 151, 1.0)], goes: true },
    Info { what: Native::Digger, key: "digger", name: "Digging machine", hint: "Its arm works on and on; pods go through it.", planets: &[(5, 310, 296, 1.0)], goes: false },
    Info { what: Native::Flame, key: "flame", name: "Flame", hint: "As on a torch. It burns on and on; pods go through it.", planets: &[(4, 211, 301, 1.0), (5, 211, 301, 2.4)], goes: false },
    Info { what: Native::Fire, key: "fire", name: "Fire out of the ground", hint: "Shoots up when a pod comes near, again and again.", planets: &[(4, 501, 295, 1.0), (7, 314, 293, 1.0)], goes: false },
    Info { what: Native::Light, key: "light", name: "Light", hint: "Shines like a lamp, from up to 1500 away and if nothing is before it; not on the three tracks where it snows. Put it on or beside something. (You see a star here.)", planets: &[(0, 0, 0, 1.0), (1, 0, 0, 1.0), (2, 0, 0, 1.0), (3, 0, 0, 1.0), (4, 0, 0, 1.0), (5, 0, 0, 1.0), (6, 0, 0, 1.0), (7, 0, 0, 1.0)], goes: false },
];

/// A node's pose where its animation begins: 8 turns it, 9 moves it, 10 gives it a size.
fn begin(pose: &mut Pose, kind: u32, v: &[f32]) {
    match (kind, v) {
        (8, &[x, y, z, degrees, ..]) => {
            let (axis, (s, c)) = (unit([x, y, z]), degrees.to_radians().sin_cos());
            for (row, p) in [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]].into_iter().enumerate() {
                let turned = add(add(times(p, c), times(cross(axis, p), s)), times(axis, dot(axis, p) * (1.0 - c)));
                pose[3 * row..3 * row + 3].copy_from_slice(&turned);
            }
        }
        (9, &[x, y, z, ..]) => pose[9..].copy_from_slice(&[x, y, z]),
        (10, &[x, y, z, ..]) => {
            for (row, size) in [x, y, z].into_iter().enumerate() {
                let way = times(unit([pose[3 * row], pose[3 * row + 1], pose[3 * row + 2]]), size);
                pose[3 * row..3 * row + 3].copy_from_slice(&way);
            }
        }
        _ => {}
    }
}

/// Skin over a joint: the first corners of such a mesh belong to another node and go with that (the game puts them in place with its
/// matrix, and they aren't in the mesh's own list). Here they are put where they are at the beginning.
fn joined(t: &mut Track, game: &Game) {
    let scene = Scene::new(t, &Spline { unknown: 0, segments: 0, points: vec![] }, 0, game);
    let of: HashMap<Id, Pose> = scene.pieces.iter().filter_map(|p| Some((p.way.last()?.0, p.pose))).collect();
    for p in &scene.pieces {
        let Some(mut m) = t.mesh(p.mesh).cloned() else { continue };
        let (Some(other), Some(back)) = (m.other.take().and_then(|o| of.get(&o.item)), undone(&p.pose)) else { continue };
        let Some(Seen { vertices, list }) = &mut m.seen else { continue };
        let Some(Draw::Vertices { first, count, to }) = list.first_mut() else { continue };
        if *first != u32::from(*to) {
            continue;
        }
        for v in &mut vertices[..*first as usize] {
            v.place = placed(&back, placed(other, v.place.map(f32::from))).map(|c| c.round() as i16);
        }
        (*first, *count, *to) = (0, *count + *to, 0);
        *t.item_mut(p.mesh) = Item::Mesh(m);
    }
}

impl Native {
    pub fn info(self) -> &'static Info {
        ALL.iter().find(|i| i.what == self).unwrap()
    }

    /// The kind of trigger that puts it on a planet; None where the game doesn't have it.
    pub fn kind(self, planet: u8) -> Option<u16> {
        self.on(planet).map(|p| p.1)
    }

    fn on(self, planet: u8) -> Option<&'static (u8, u16, usize, f32)> {
        self.info().planets.iter().find(|p| p.0 == planet)
    }

    pub fn planets(self) -> impl Iterator<Item = u8> {
        self.info().planets.iter().map(|p| p.0)
    }

    /// What it looks like on a planet (or on the first that has it), the box around it at rest, and how many faces it has.
    pub fn model(self, game: &Game, planet: u8) -> Outcome<(Arc<Track>, [V3; 2], usize)> {
        if self == Native::Light {
            return crate::scenery::star();
        }
        let &(_, _, number, size) = self.on(planet).unwrap_or(&self.info().planets[0]);
        let read = |end: &str| {
            let file = game.assets.join(crate::game::model_name(number, end));
            std::fs::read(&file).map_err(|e| format!("{}: {e}", file.display()))
        };
        let (mut model, mut mask) = (read("bin")?, read("mask")?);
        // It is laid out as a track's model is but for its name. The mask also has words that are 0 and so no places: the reader takes
        // them for some in what it doesn't know.
        model[..4].copy_from_slice(b"Trak");
        for (k, _) in model.chunks_exact(4).enumerate().filter(|(_, w)| **w == [0; 4]) {
            if let Some(m) = mask.get_mut(k / 8) {
                *m &= !(0x80 >> (k % 8));
            }
        }
        let mut t = Track::read(&model, &mask).map_err(|e| format!("the model {number}: {e}"))?;
        let whole = t.heads.first().copied().flatten().ok_or("there is nothing in it")?;
        // (The game shows it when it is wanted.)
        for k in 0..t.items.len() {
            if let Item::Node(n) = t.item(Id(k as u32)) {
                let n = Node { flags: [u32::MAX; 2], ..n.clone() };
                *t.item_mut(Id(k as u32)) = Item::Node(n);
            }
        }
        // (Its parts are put together by its animations: as they are at the beginning.)
        for id in t.anims.clone().into_iter().flatten() {
            let Item::Anim(a) = t.item(id).clone() else { continue };
            let (Some(to), Values::Numbers(v)) = (a.target, &a.values) else { continue };
            if let Item::Node(Node { shape: Shape::Pivoted(pose, _), .. }) = t.item_mut(to.item) {
                begin(pose, a.words[0x100 / 4] & 0xF, v);
            }
        }
        let pose = [size, 0.0, 0.0, 0.0, size, 0.0, 0.0, 0.0, size, 0.0, 0.0, 0.0];
        let whole = t.add(Item::Node(Node { flags: [u32::MAX; 2], halves: [0; 2], word: 0, children: vec![Some(whole)], shape: Shape::Placed(pose) }));
        t.heads = vec![Some(whole)];
        joined(&mut t, game);
        let scene = Scene::new(&t, &Spline { unknown: 0, segments: 0, points: vec![] }, 0, game);
        let faces = scene.pieces.iter().filter_map(|p| t.mesh(p.mesh)?.seen.as_ref()).map(crate::scenery::triangles).sum();
        Ok((Arc::new(t), [scene.bounds.0, scene.bounds.1], faces))
    }
}
