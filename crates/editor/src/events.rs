//! What happens in a race when a pod comes to a place: triggers. The game asks the piece of ground a pod is on for them.

use std::collections::HashSet;

use assets::track::{Id, Item, Surface, Track, Trigger};

use crate::bake::{Fault, flat, Problem, Row};
use crate::maths::{add, sub, times, unit, V3};
use crate::native::Native;
use crate::recipe::{Event, Happens};

/// The game's room for triggers under way or over (the pool "Trig", `func_8005EA70`), and for places of the planets' own things
/// (`func_8007BB28`).
pub const MOST_TRIGGERS: usize = 30;
pub const MOST_PLACES: usize = 50;

/// A trigger to be put into a track.
pub(crate) struct Meant {
    pub trigger: Trigger,
    pub thing: Option<usize>,
    /// The game only has to find it; no pod has to come there.
    pub anywhere: bool,
}

impl Meant {
    pub fn new(trigger: Trigger, thing: Option<usize>) -> Meant {
        Meant { trigger, thing, anywhere: false }
    }

    /// It takes one of the [`MOST_TRIGGERS`], one of the [`MOST_PLACES`].
    fn takes(&self) -> [bool; 2] {
        [![211, 310].contains(&self.trigger.kind), [108, 208, 211, 308, 310].contains(&self.trigger.kind)]
    }
}

impl Event {
    /// The kind of trigger for it on this planet; None where the game has no model for it (`func_8007E0EC`) or none of the originals
    /// does it.
    pub fn kind(self, planet: u8) -> Option<u16> {
        match (self, planet) {
            (Event::Bursts, 0 | 1 | 4) => Some(202),
            (Event::Bursts, 6) => Some(GATE),
            (Event::Topples | Event::SetsOff, _) => Some(105),
            (Event::BlowsUp, 0..=2) => Some(306),
            (Event::BlowsUp, 4) => Some(213),
            (Event::Vanishes, _) => Some(103),
            (Event::StartsOver, _) => Some(304),
            (Event::OpensAndShuts, _) => Some(307),
            (Event::CostsEngine, _) => Some(LINE),
            _ => None,
        }
    }
}

impl Happens {
    /// The trigger's bits: not in the first lap, not in the second.
    fn bits(&self) -> u16 {
        [0, 4, 0xC][usize::from(self.lap.clamp(1, 3)) - 1]
    }
}

/// These two are lines: they go off as a pod comes through.
const GATE: u16 = 102;
const LINE: u16 = 104;

/// So far before a thing the pod is when it happens: that takes a moment.
const BEFORE: f32 = 900.0;
/// The fire is seen from farther than it takes to come up.
const BEFORE_FIRE: f32 = 700.0;

/// The trigger around a node's thing, a little larger than it, looking along the road there.
pub(crate) fn hit((low, high): (V3, V3), node: Id, kind: u16, happens: &Happens, rows: &[Row]) -> Trigger {
    let b = [low, high].concat();
    let mut place: V3 = std::array::from_fn(|k| (b[k] + b[k + 3]) / 2.0);
    let near = &rows[nearest(rows, place)];
    let direction = unit([near.ahead[0], near.ahead[1], 0.0]);
    let size = |x: f32, y: f32| (b[3] - b[0]) * x.abs() + (b[4] - b[1]) * y.abs();
    let (deep, wide) = (size(direction[0], direction[1]), size(direction[1], direction[0]));
    // A pod is stopped some 5 before a wall. A gate goes off as a pod comes through its line: that is a little before the thing. The
    // others go off half their width from any place of their line, so a whole width beside their middle (`func_800665A4`).
    let width = if matches!(kind, GATE | LINE) {
        // (Through a trap one goes: its line is in the middle.)
        if kind == GATE {
            place = sub(place, times(direction, deep / 2.0 + 15.0));
        }
        wide + 30.0
    } else {
        (deep + 30.0).max(wide / 2.0 + 15.0)
    };
    Trigger { place, direction, width, height: b[5] - b[2] + 60.0, node: Some(node.into()), kind, flags: happens.bits(), next: None }
}

pub(crate) fn nearest(rows: &[Row], place: V3) -> usize {
    (0..rows.len()).min_by(|&a, &b| flat(rows[a].at, place).total_cmp(&flat(rows[b].at, place))).unwrap()
}

/// Over the whole width of the road at a row.
fn across(row: &Row, kind: u16, node: Option<Id>, flags: u16) -> Trigger {
    let direction = unit([row.ahead[0], row.ahead[1], 0.0]);
    Trigger { place: add(row.at, [0.0, 0.0, 50.0]), direction, width: 2.0 * row.half, height: 300.0, node: node.map(Id::into), kind, flags, next: None }
}

/// The row so far before a place, on the way that is nearest to it: at the start of a side road at the least; on the round (`lap`
/// long) before the line too, if the place is close behind that. (The race starts at the line: what lies before it no pod comes by in
/// the first lap.)
fn before(rows: &[Row], place: V3, by: f32, lap: f32) -> &Row {
    let here = &rows[nearest(rows, place)];
    /// The least there is between the line and a place for something to happen in the first lap.
    const CLOSE: f32 = 300.0;
    /// Not at the line: the pods that wait there would be in its reach.
    const FIRST: f32 = 150.0;
    let far = match here.far - by {
        far if here.way != 0 || far >= FIRST => far,
        _ if here.far > CLOSE => FIRST,
        far => (far + lap).min(lap - FIRST),
    };
    rows.iter().filter(|r| r.way == here.way).min_by(|a, b| (a.far - far).abs().total_cmp(&(b.far - far).abs())).unwrap()
}

/// What makes something happen to a thing before a pod is there.
pub(crate) fn coming(place: V3, node: Id, kind: u16, happens: &Happens, rows: &[Row], lap: f32) -> Trigger {
    across(before(rows, place, BEFORE, lap), kind, Some(node), happens.bits())
}

/// What puts one of the planet's own things at a place: `foot` on the ground, `place` where its model's middle is, which is the node's.
pub(crate) fn of_planet(native: Native, kind: u16, foot: V3, place: V3, node: Id, rows: &[Row], lap: f32) -> Trigger {
    let at = |place: V3, size: [f32; 2], node: Option<Id>| {
        let ahead = rows[nearest(rows, foot)].ahead;
        Trigger { place, direction: unit([ahead[0], ahead[1], 0.0]), width: size[0], height: size[1], node: node.map(Id::into), kind, flags: 0, next: None }
    };
    match native {
        Native::Fire => fire(place, node, kind, rows, lap),
        // (Where the game puts them from there: `func_8007D3CC`. As large as the originals' are.)
        Native::Sign => at(add(place, [-8.0, 0.0, 24.0]), [15.0, 51.0], None),
        Native::Flame => at(add(place, [0.0, 0.0, 57.5]), [36.0, 115.0], None),
        Native::Balloon | Native::Swimmer | Native::Digger => at(place, [6.0, 7.0], Some(node)),
        Native::Light => unreachable!("the track has a list of its lights"),
    }
}

/// What makes the fire come out of the ground at a node's place.
fn fire(place: V3, node: Id, kind: u16, rows: &[Row], lap: f32) -> Trigger {
    across(before(rows, place, BEFORE_FIRE, lap), kind, Some(node), 0)
}

/// Where something falls: a trigger over the road's whole width, again every so far.
pub(crate) fn falling<'a>(rows: &'a [Row], falls: &'a impl Fn(&Row) -> bool) -> impl Iterator<Item = Meant> + 'a {
    /// For the player's pod only, every 3 seconds at most (`func_8007CD50`).
    const FALLS: u16 = 203;
    const EVERY: f32 = 600.0;
    let mut last: Option<(usize, usize, f32)> = None;
    rows.iter().filter(|r| falls(r)).filter_map(move |row| {
        if last.is_some_and(|(way, part, far)| (way, part) == (row.way, row.part) && row.far - far < EVERY) {
            return None;
        }
        last = Some((row.way, row.part, row.far));
        Some(Meant::new(across(row, FALLS, None, 0), None))
    })
}

/// Gives the triggers to the pieces of road where they are: the game only looks at those of the ground a pod is on. A trigger can lie
/// on several pieces and a piece can have several triggers, which form a chain; so pieces that share one all get the same chain.
pub(crate) fn put_triggers(track: &mut Track, events: Vec<Meant>, paved: &HashSet<Id>) -> Vec<Problem> {
    let mut problems = vec![];
    let mut say = |thing: Option<usize>, stops: bool, text: &str| problems.push(Problem { at: None, thing, text: text.into(), stops, fault: Fault::Other });
    let mut roads: Vec<Id> = paved.iter().copied().collect();
    roads.sort_unstable_by_key(|id| id.0);
    // Chains, each with the pieces it is for.
    let mut chains: Vec<(Vec<Trigger>, Vec<Id>)> = vec![];
    let mut many = [0; 2];
    for e in events {
        let takes = e.takes();
        let t = e.trigger;
        let (half, high) = (t.width, t.height / 2.0 + 60.0);
        let touches = |b: &[f32; 6]| (0..3).all(|k| { let d = if k < 2 { half } else { high }; t.place[k] + d >= b[k] && t.place[k] - d <= b[k + 3] });
        let mut on: Vec<Id> = roads.iter().copied().filter(|&id| track.mesh(id).is_some_and(|m| touches(&m.bounds))).collect();
        if on.is_empty() && e.anywhere {
            on.extend(roads.first());
        }
        if on.is_empty() {
            say(e.thing, false, "It is too far from the road: it can't burst there.");
            continue;
        }
        (0..2).for_each(|k| many[k] += usize::from(takes[k]));
        let mut whole = (vec![t], on);
        chains.retain_mut(|c| {
            let apart = !c.1.iter().any(|id| whole.1.contains(id));
            if !apart {
                whole.0.splice(0..0, std::mem::take(&mut c.0));
                whole.1.append(&mut c.1);
            }
            apart
        });
        whole.1.sort_unstable_by_key(|id| id.0);
        whole.1.dedup();
        chains.push(whole);
    }
    if many[0] > MOST_TRIGGERS {
        say(None, true, &format!("Things happen in {} places: the game has room for {MOST_TRIGGERS}.", many[0]));
    }
    if many[1] > MOST_PLACES {
        say(None, true, &format!("There are {} of the planet's own things: the game has room for {MOST_PLACES}.", many[1]));
    }
    for (triggers, on) in chains {
        let first = triggers.into_iter().rev().fold(None, |next, t| Some(track.add(Item::Trigger(Trigger { next, ..t }))));
        for id in on {
            let words = track.mesh(id).and_then(|m| m.surface).and_then(|s| track.surface(s)).map_or([0; 15], |s| s.words);
            let surface = track.add(Item::Surface(Surface { words, trigger: first }));
            let Item::Mesh(m) = track.item_mut(id) else { unreachable!() };
            m.surface = Some(surface);
        }
    }
    problems
}
