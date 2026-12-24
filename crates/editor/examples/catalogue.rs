//! What the 25 original tracks have in them, counted: which track uses what. The yardstick for what the editor should be able to make
//! (NOTES.md, "What the tracks contain"). Numbers only.
//!
//!     cargo run --release -p editor --example catalogue

use std::collections::BTreeMap;

use assets::track::{Item, Values};
use editor::change;
use editor::game::{Game, PLANETS};
use editor::ground::{names, KINDS};
use editor::maths::{length, sub};
use editor::scene::{along, solid_triangles, Scene};

/// What was counted: by its name, how often in which track.
type Counts = BTreeMap<String, BTreeMap<usize, usize>>;

fn count(all: &mut Counts, name: impl Into<String>, track: usize, n: usize) {
    if n > 0 {
        *all.entry(name.into()).or_default().entry(track).or_default() += n;
    }
}

fn main() {
    // (An empty folder for changes: the originals are what is counted.)
    let game = Game::open("assets".as_ref(), "target/no-changes".as_ref()).expect("the folder assets/ (cargo xtask extract)");
    println!("| | track | lap | points | forks | up and down | seen / solid faces | textures | solid pieces by kind of ground |\n|---|---|---|---|---|---|---|---|---|");
    let [mut kinds, mut triggers, mut moving, mut nodes, mut other] = [(); 5].map(|_| Counts::new());
    for (n, place) in game.places.iter().enumerate() {
        let (track, path) = game.original(n).unwrap();
        let scene = Scene::new(&track, &path, place.course, &game);
        let points = &path.points;

        // The main way: always the first that goes on.
        let (mut at, mut lap, mut steps) = (0, 0.0, 0);
        loop {
            let Some(&next) = points[at].next.first() else { break };
            let places: Vec<_> = (0..=16).map(|k| along(&path, at, next.into(), k as f32 / 16.0)).collect();
            lap += places.windows(2).map(|w| length(sub(w[1], w[0]))).sum::<f32>();
            (at, steps) = (next.into(), steps + 1);
            if at == 0 || steps > points.len() {
                break;
            }
        }
        let forks = points.iter().filter(|p| p.next.len() > 1).count();
        count(&mut other, "forks of the path", n, forks);
        count(&mut other, "a path with an end (from a start to a finish elsewhere)", n, usize::from(at != 0));
        let heights = || points.iter().map(|p| p.position[2]);
        let high = heights().fold(f32::MIN, f32::max) - heights().fold(f32::MAX, f32::min);

        let mut here: BTreeMap<&str, usize> = BTreeMap::new();
        for p in scene.pieces.iter().filter(|p| p.solid && !p.backdrop) {
            let mesh = track.mesh(p.mesh).unwrap();
            if solid_triangles(mesh).is_empty() {
                continue;
            }
            let Some(s) = mesh.surface.and_then(|s| track.surface(s)) else { continue };
            for k in names(s.kinds()) {
                *here.entry(k.name).or_default() += 1;
                count(&mut kinds, k.name, n, 1);
            }
            let known: u32 = KINDS.iter().map(|k| 1 << k.bit).sum();
            count(&mut kinds, format!("bits not known {:x}", s.kinds() & !known), n, usize::from(s.kinds() & !known != 0));
            count(&mut other, "ground that switches zones", n, usize::from(s.zones() != (0, 0)));
            count(&mut other, "ground with light or fog of its own", n, usize::from(s.words[1..11].iter().any(|&w| w != 0)));
            count(&mut other, "ground with an echo", n, usize::from(s.words[0x30 / 4] >> 16 & 1 != 0));
        }
        for (t, _) in change::triggers(&track) {
            count(&mut triggers, format!("{:3}", track.trigger(t).unwrap().kind), n, 1);
        }
        for id in track.reached() {
            match track.item(id) {
                Item::Anim(a) => {
                    let what = ["", "vertices", "texture, a row of pictures", "", "", "", "", "", "turn", "place", "size", "texture runs, across", "texture runs, along", "", "", ""][a.kind() as usize];
                    let what = if matches!(a.values, Values::Textures(_)) { "texture, a row of pictures" } else { what };
                    count(&mut moving, format!("{what} ({})", a.kind()), n, 1);
                }
                Item::Node(node) => count(&mut nodes, format!("{:04X}", node.shape.code()), n, 1),
                _ => {}
            }
        }
        count(&mut other, "light streaks (words of \"Data\")", n, track.data.as_ref().map_or(0, Vec::len));
        count(&mut other, "nodes under \"AltN\"", n, track.alt.as_ref().map_or(0, Vec::len));
        let hidden = scene.pieces.iter().filter(|p| !p.seen && !p.solid).count();
        count(&mut other, "pieces neither seen nor solid at first", n, hidden);
        let kinds: Vec<String> = here.iter().map(|(k, n)| format!("{k} {n}")).collect();
        println!(
            "| {n} | {}, {} | {lap:.0} | {} | {forks} | {high:.0} | {} / {} | {} | {} |",
            place.first_name,
            PLANETS[place.planet as usize],
            points.len(),
            scene.seen.len(),
            scene.solid.len(),
            game.looks(&[n]).len(),
            kinds.join(", ")
        );
    }
    for (title, all) in [("Kinds of ground", kinds), ("Triggers by kind", triggers), ("Things that move", moving), ("Nodes", nodes), ("Other", other)] {
        println!("\n{title} (track: how many)");
        for (name, tracks) in all {
            let list: Vec<String> = tracks.iter().map(|(t, n)| format!("{t}: {n}")).collect();
            println!("- {name} — in {}: {}", tracks.len(), list.join(", "));
        }
    }
}
