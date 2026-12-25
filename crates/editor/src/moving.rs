//! Things that move: as they did in the original they are from, or in a way of one's own.
//!
//! What moves hangs in a node with a place and a turn (`0xD065`), and an animation has the node's places or turns at some times; the
//! game goes from one to the next and begins again at the end. A turn is kept as an axis and degrees and taken over by quaternions
//! (`func_80005F54`).

use std::collections::HashMap;

use assets::track::{Anim, Id, Item, Node, Shape, Track, Values};

use crate::change::Move;
use crate::maths::{add, sub, times, within, Pose, HERE, V3};
use crate::recipe::{About, Event, Motion};
use crate::scene::Piece;

/// The words of an animation that repeats for ever, `long` seconds each time. (As all but a few of the originals'.)
pub(crate) fn repeating(kind: u32, long: f32) -> [u32; 75] {
    let mut words = [0; 75];
    for at in [0xF4, 0xF8, 0xFC, 0x108, 0x10C] {
        words[at / 4] = long.to_bits();
    }
    (words[0x100 / 4], words[0x110 / 4], words[0x128 / 4]) = (kind, 1.0f32.to_bits(), 1);
    words
}

pub(crate) const TURNS: u32 = 0x1100_0038;
pub(crate) const GOES: u32 = 0x1100_0039;

fn kind(a: &Anim) -> u32 {
    a.words[0x100 / 4] & 0xF
}

/// A node on the way down to a piece, with a place and a turn of its own.
#[derive(Clone, Debug)]
struct Link {
    node: Id,
    pose: Pose,
    anims: Vec<Id>,
}

/// The nodes that move a piece in an original, from the first with a place to the last that moves, and where the piece is in that.
#[derive(Clone, Debug)]
pub struct Chain {
    links: Vec<Link>,
    pub rest: Pose,
}

/// A track's animations of nodes, by the node.
pub fn moved_nodes(track: &Track) -> HashMap<Id, Vec<Id>> {
    let mut out: HashMap<Id, Vec<Id>> = HashMap::new();
    for &id in track.anims.iter().flatten() {
        let Item::Anim(a) = track.item(id) else { continue };
        if let (8..=9, Some(t), Values::Numbers(_)) = (kind(a), a.target, &a.values) {
            out.entry(t.item).or_default().push(id);
        }
    }
    out
}

impl Chain {
    /// None if nothing moves the piece, or in a way that can't be taken along (nodes that go with the camera, points to turn about).
    pub fn of(track: &Track, piece: &Piece, moved: &HashMap<Id, Vec<Id>>) -> Option<Chain> {
        let mut links = vec![];
        for (id, _) in &piece.way {
            let n = track.node(*id)?;
            let pose = match &n.shape {
                Shape::Placed(m) => m,
                Shape::Pivoted(m, _) if n.halves[0] & 0x10 == 0 => m,
                Shape::Pivoted(..) | Shape::Follow(_) => return None,
                _ => continue,
            };
            links.push(Link { node: *id, pose: *pose, anims: moved.get(id).cloned().unwrap_or_default() });
        }
        let many = links.iter().rposition(|l| !l.anims.is_empty())? + 1;
        let rest = links[many..].iter().fold(HERE, |p, l| within(&p, &l.pose));
        links.truncate(many);
        Some(Chain { links, rest })
    }

    /// The node all pieces that move together have.
    pub fn last(&self) -> Id {
        self.links.last().unwrap().node
    }

    /// The nodes in another track, with these children in the last; the first, and the pose of what is in the last.
    pub fn put(&self, from: &Track, to: &mut Track, m: &Move, children: Vec<Id>) -> (Id, Pose) {
        // One more above them takes it all to where it is wanted, turned as it is to stand. (Not as part of the turns below it: the game
        // takes an axis for upright from 3 degrees on, `func_800175E0`, and that would be another axis.) In the others only the ways are
        // longer.
        let first = self.links[0].pose;
        let from_here = [first[9], first[10], first[11]];
        let (mut under, mut whole) = (children, HERE);
        for (k, l) in self.links.iter().enumerate().rev() {
            let place = |p: V3| times(if k == 0 { sub(p, from_here) } else { p }, m.size);
            let mut pose = l.pose;
            pose[9..].copy_from_slice(&place([l.pose[9], l.pose[10], l.pose[11]]));
            whole = within(&pose, &whole);
            let node = to.add(Item::Node(hanging(pose, under)));
            for &a in &l.anims {
                let Item::Anim(a) = from.item(a) else { continue };
                let Values::Numbers(v) = &a.values else { continue };
                let v = if kind(a) == 9 { v.chunks_exact(3).flat_map(|p| place([p[0], p[1], p[2]])).collect() } else { v.clone() };
                let anim = to.add(Item::Anim(Anim { values: Values::Numbers(v), target: Some(node.into()), ..a.clone() }));
                to.anims.get_or_insert_default().push(anim);
            }
            under = vec![node];
        }
        let mut pose = HERE;
        for (row, way) in [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]].into_iter().enumerate() {
            pose[3 * row..3 * row + 3].copy_from_slice(&m.way(way));
        }
        pose[9..].copy_from_slice(&m.place(from_here));
        (to.add(Item::Node(hanging(pose, under))), within(&pose, &whole))
    }
}

/// A node with a place and a turn, there from everywhere. (The 3: its place and turn were changed.)
fn hanging(pose: Pose, children: Vec<Id>) -> Node {
    Node { flags: [u32::MAX; 2], halves: [3, 0], word: 0, children: children.into_iter().map(Some).collect(), shape: Shape::Pivoted(pose, [0.0; 3]) }
}

impl Motion {
    pub fn moves(&self) -> bool {
        self.turns != 0.0 || self.goes != [0.0; 3]
    }

    /// As far as this from where it stands, at `t` (0 to 1) of its way there and back: softly at both ends.
    pub fn gone(&self, t: f32, turn: f32) -> V3 {
        let m = Move { turn: turn.to_radians(), ..Move::about([0.0; 3]) };
        times(m.way(self.goes), (1.0 - (t * std::f32::consts::TAU).cos()) / 2.0)
    }

    /// `once`: only there (half of the way round), at this speed of the game's.
    fn goes_on(&self, to: &mut Track, node: Id, from: V3, turn: f32, once: Option<f32>) {
        /// Places there are on the way there and back.
        const GONE: usize = 16;
        let (many, long) = once.map_or((GONE, self.seconds), |speed| (GONE / 2, self.seconds / 2.0 * speed));
        let values = (0..=many).flat_map(|k| add(from, self.gone(k as f32 / GONE as f32, turn))).collect();
        animate(to, node, GOES, long, many, values);
    }

    /// The node that moves these, which are kept from `middle` on; `turn`: as the thing stands, in degrees.
    pub fn put(&self, to: &mut Track, middle: V3, turn: f32, once: Option<f32>, children: Vec<Id>) -> Id {
        /// Turns there are on the way round.
        const TURNED: usize = 8;
        let node = to.add(Item::Node(hanging(at(middle), children)));
        if self.turns != 0.0 {
            let m = Move { turn: turn.to_radians(), ..Move::about([0.0; 3]) };
            let axis = m.way(match self.about {
                About::Upright => [0.0, 0.0, 1.0],
                About::Across => [1.0, 0.0, 0.0],
                About::Ahead => [0.0, 1.0, 0.0],
            });
            // (Once: as many degrees as in the time it goes.)
            let whole = if once.is_some() { self.turns * self.seconds / 2.0 } else { 360.0 * self.turns.signum() };
            let many = ((whole.abs() / 360.0 * TURNED as f32).ceil() as usize).max(1);
            let long = once.map_or(360.0 / self.turns.abs(), |speed| self.seconds / 2.0 * speed);
            let values = (0..=many).flat_map(|k| [axis[0], axis[1], axis[2], whole * k as f32 / many as f32]).collect();
            animate(to, node, TURNS, long, many, values);
        }
        if self.goes != [0.0; 3] {
            self.goes_on(to, node, middle, turn, once);
        }
        node
    }
}

/// How fast the game goes with what happens once, which then stays so (`func_8007CD50`).
const AT_ONCE: f32 = 0.6;

/// How fast it is with the movement that an event begins; None if that begins none.
pub fn speed_of(what: Event) -> Option<f32> {
    match what {
        Event::SetsOff => Some(AT_ONCE),
        Event::OpensAndShuts => Some(1.0),
        _ => None,
    }
}

fn at(place: V3) -> Pose {
    let mut pose = HERE;
    pose[9..].copy_from_slice(&place);
    pose
}

fn animate(to: &mut Track, node: Id, kind: u32, long: f32, many: usize, values: Vec<f32>) {
    let times = (0..=many).map(|k| long * k as f32 / many as f32).collect();
    let anim = to.add(Item::Anim(Anim { words: repeating(kind, long), times, values: Values::Numbers(values), target: Some(node.into()) }));
    to.anims.get_or_insert_default().push(anim);
}

/// The node of something that topples: about a place, towards `to_side`, until it has turned by so many degrees. What stands on it is
/// kept from that place on; it is so high.
pub fn toppling(to: &mut Track, about: V3, to_side: V3, degrees: f32, high: f32, children: Vec<Id>) -> Id {
    const STEPS: usize = 8;
    let node = to.add(Item::Node(hanging(at(about), children)));
    // (A higher one falls more slowly. It falls faster and faster.)
    let long = (1.5 * (high / 150.0).sqrt()).clamp(0.8, 3.0);
    let axis = [-to_side[1], to_side[0], 0.0];
    let turn = |k: usize| degrees * (k as f32 / STEPS as f32).powi(2);
    animate(to, node, TURNS, long * AT_ONCE, STEPS, (0..=STEPS).flat_map(|k| [axis[0], axis[1], axis[2], turn(k)]).collect());
    node
}

/// The node where one of the planet's own things is, and what moves it.
pub fn native(to: &mut Track, place: V3, turn: f32, motion: Option<&Motion>) -> (Id, Pose) {
    let mut pose = at(place);
    let m = Move { turn: turn.to_radians(), ..Move::about([0.0; 3]) };
    for (row, way) in [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0]].into_iter().enumerate() {
        pose[3 * row..3 * row + 3].copy_from_slice(&m.way(way));
    }
    let node = to.add(Item::Node(hanging(pose, vec![])));
    if let Some(motion) = motion.filter(|m| m.goes != [0.0; 3]) {
        motion.goes_on(to, node, place, turn, None);
    }
    (node, pose)
}

/// The move that puts things where `m` does, but kept from `middle` on.
pub fn kept_from(m: &Move, middle: V3) -> Move {
    Move { shift: sub(m.shift, middle), ..*m }
}
