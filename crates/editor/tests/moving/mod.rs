//! Where the nodes that move are at a time, worked out here apart from the editor: as the game does it (`func_80005CD4` to
//! `func_80005F54`), the way from one key to the next is even, for turns by the shorter way round.

use std::collections::HashMap;

use assets::track::{Anim, Id, Item, Shape, Track, Values};
use editor::maths::{add, placed, sub, times, unit, within, Pose, HERE, V3};

/// Where an animation is at a time of its own.
pub fn values(a: &Anim, t: f32) -> Vec<f32> {
    let Values::Numbers(v) = &a.values else { panic!("no numbers") };
    let each = v.len() / a.times.len();
    let i = a.times.iter().rposition(|&k| k <= t).unwrap_or(0).min(a.times.len() - 2);
    let part = ((t - a.times[i]) / (a.times[i + 1] - a.times[i])).clamp(0.0, 1.0);
    let (one, two) = (&v[each * i..each * (i + 1)], &v[each * (i + 1)..each * (i + 2)]);
    if each == 3 {
        return (0..3).map(|k| one[k] + (two[k] - one[k]) * part).collect();
    }
    let quaternion = |v: &[f32]| {
        let (s, c) = (v[3].to_radians() / 2.0).sin_cos();
        let n = unit([v[0], v[1], v[2]]);
        [n[0] * s, n[1] * s, n[2] * s, c]
    };
    let (mut a, b) = (quaternion(one), quaternion(two));
    let mut both: f32 = (0..4).map(|k| a[k] * b[k]).sum();
    if both < 0.0 {
        (a, both) = (a.map(|x| -x), -both);
    }
    let h = both.min(1.0).acos();
    let (k0, k1) = if h < 1e-3 { (1.0 - part, part) } else { (((1.0 - part) * h).sin() / h.sin(), (part * h).sin() / h.sin()) };
    (0..4).map(|k| k0 * a[k] + k1 * b[k]).collect()
}

/// An axis as upright as this counts as upright (`func_800175E0`, the float at `0x800A8810`).
pub const UPRIGHT: f32 = 0.999;

/// A turn as little as this is none (`func_800829F4`, the float at `0x800ADCF8`; half the angle's sine, squared).
pub const TURNED: f32 = 1e-5;

/// A node's place and turn from what its animations have come to.
pub fn posed(mut pose: Pose, now: &[Vec<f32>]) -> Pose {
    for v in now {
        if let [mut x, mut y, mut z, w] = v[..] {
            let long = (x * x + y * y + z * z).sqrt();
            if long * long < TURNED {
                (x, y, z) = (0.0, 0.0, 0.0);
            } else if z.abs() >= UPRIGHT * long {
                (x, y, z) = (0.0, 0.0, long.copysign(z));
            }
            // Where each axis goes, one to a row.
            let rows = [
                [1.0 - 2.0 * (y * y + z * z), 2.0 * (x * y + z * w), 2.0 * (x * z - y * w)],
                [2.0 * (x * y - z * w), 1.0 - 2.0 * (x * x + z * z), 2.0 * (y * z + x * w)],
                [2.0 * (x * z + y * w), 2.0 * (y * z - x * w), 1.0 - 2.0 * (x * x + y * y)],
            ];
            pose[..9].copy_from_slice(&rows.concat());
        } else {
            pose[9..].copy_from_slice(v);
        }
    }
    pose
}

/// What the nodes on the way down to a piece do with it after so many seconds.
#[allow(dead_code)] // (Not in every test file.)
pub fn at(track: &Track, way: &[(Id, usize)], moved: &HashMap<Id, Vec<Id>>, seconds: f32) -> Pose {
    way.iter().fold(HERE, |outer, (id, _)| {
        let pose = match &track.node(*id).unwrap().shape {
            Shape::Placed(m) => m,
            Shape::Pivoted(m, p) if *p == [0.0; 3] || track.node(*id).unwrap().halves[0] & 0x10 == 0 => m,
            _ => return outer,
        };
        let now: Vec<Vec<f32>> = moved.get(id).into_iter().flatten().map(|&a| {
            let Item::Anim(a) = track.item(a) else { unreachable!() };
            values(a, seconds % a.times.last().unwrap())
        }).collect();
        within(&outer, &posed(*pose, &now))
    })
}

/// How far a pose is from another, for what is up to `far` from its middle.
pub fn apart(a: &Pose, b: &Pose, far: f32) -> f32 {
    let places: [V3; 4] = [[0.0; 3], [far, 0.0, 0.0], [0.0, far, 0.0], [0.0, 0.0, far]];
    let one = |p: V3| editor::maths::length(sub(placed(a, p), placed(b, p)));
    places.into_iter().map(one).fold(0.0, f32::max).max(one(add([0.0; 3], times([1.0; 3], far / 2.0))))
}
