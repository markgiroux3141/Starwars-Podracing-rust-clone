//! What the panel says of the thing chosen, in plain words.

use assets::track::Track;
use assets::Spline;

use crate::ground;
use crate::maths::{bounds, length, sub};
use crate::scene::{seen_triangles, solid_triangles, Scene, What};
use crate::maths::placed;

pub type Facts = Vec<(&'static str, String)>;

fn place(p: [f32; 3]) -> String {
    format!("{:.0}, {:.0}, {:.0}", p[0], p[1], p[2])
}

/// What a kind of trigger is known to do (`func_8007D3CC`, `func_8007CD50`): not much yet.
pub fn trigger_kind(kind: u16) -> &'static str {
    match kind {
        101 => "turns a thing round",
        103 => "makes a thing vanish",
        104 => "chooses one of two by chance",
        105 | 312 => "breaks a thing; the picture shakes",
        213 | 306 => "makes the picture shake",
        304 => "sets a thing going",
        307 => "shows a thing every three seconds",
        _ => "not known yet",
    }
}

pub fn title(track: &Track, what: What) -> String {
    match what {
        What::Piece(id) => format!("Piece {}", id.0),
        What::Point(k) => format!("Path point {k}"),
        What::Thing(k) => format!("Scenery {k}"),
        What::Trigger(id) => track.trigger(id).map_or("Trigger".into(), |t| format!("Trigger, kind {}", t.kind)),
    }
}

pub fn facts(track: &Track, spline: &Spline, scene: &Scene, what: What) -> Facts {
    let mut f: Facts = vec![];
    match what {
        What::Piece(id) => {
            let Some((piece, mesh)) = scene.piece(id).and_then(|p| Some((p, track.mesh(id)?))) else { return f };
            let (mut corners, mut triangles) = (vec![], 0);
            seen_triangles(track, mesh, |p, _, _| {
                corners.extend(p.map(|p| placed(&piece.pose, p)));
                triangles += 1;
            });
            let solid = solid_triangles(mesh);
            corners.extend(solid.iter().flatten().map(|&p| placed(&piece.pose, p)));
            if let Some((low, high)) = bounds(corners) {
                f.push(("Size", place(sub(high, low))));
            }
            f.push(("Is", match (mesh.seen.is_some(), mesh.points.is_some()) {
                (true, true) => "seen and solid",
                (true, false) => "seen only (pods go through)",
                (false, true) => "solid only (not seen)",
                (false, false) => "nothing",
            }.into()));
            f.push(("Triangles", format!("{triangles} seen, {} solid", solid.len())));
            if let Some(t) = mesh.material.and_then(|m| track.material(m)).and_then(|m| m.texture).and_then(|t| track.texture(t)) {
                f.push(("Texture", format!("number {}, {} by {}", t.index, t.width, t.height)));
            }
            if let Some(s) = mesh.surface.and_then(|s| track.surface(s)) {
                let kinds = ground::names(s.kinds());
                f.push(("Ground", if kinds.is_empty() { "ordinary".into() } else { kinds.iter().map(|k| k.what).collect::<Vec<_>>().join("; ") }));
                let (off, on) = s.zones();
                if off != 0 || on != 0 {
                    f.push(("Zones", format!("driving here leaves {off:08X}, enters {on:08X}")));
                }
                let (mut next, mut n) = (s.trigger, 0);
                while let Some(t) = next.and_then(|t| track.trigger(t)).filter(|_| n < 100) {
                    (next, n) = (t.next, n + 1);
                }
                if n != 0 {
                    f.push(("Triggers", n.to_string()));
                }
            }
            if piece.zones != 0xFFFF_FF00 {
                f.push(("Only in zones", format!("{:08X}", piece.zones)));
            }
            if !piece.seen {
                f.push(("On this course", "hidden: it belongs to another one of this planet, or shows only at some moment".into()));
            }
            if piece.way.iter().any(|w| track.node(w.0).is_some_and(|n| matches!(n.shape, assets::track::Shape::Placed(_) | assets::track::Shape::Pivoted(..)))) {
                f.push(("Moves", "may be moved by the game (it stands in a group with a place of its own)".into()));
            }
        }
        What::Point(k) => {
            let Some(p) = spline.points.get(k) else { return f };
            if k == 0 {
                f.push(("Is", "the start line; the grid stands behind it and moves with it".into()));
            }
            for &n in &p.next {
                let to = spline.points[n as usize].position;
                f.push(("Leads to", format!("point {n}, {:.0} away", length(sub(to, p.position)))));
            }
            if p.next.len() > 1 {
                f.push(("Fork", "the way parts here".into()));
            }
        }
        What::Thing(_) => {}
        What::Trigger(id) => {
            let Some(t) = track.trigger(id) else { return f };
            f.push(("Does", trigger_kind(t.kind).into()));
            f.push(("Works on", if t.node.is_some() { "a part of the track".into() } else { "nothing in the track".into() }));
        }
    }
    f
}
