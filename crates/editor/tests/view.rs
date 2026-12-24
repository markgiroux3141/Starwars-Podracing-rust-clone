//! The view without its window. Skipped, loudly, without the folder `assets/`.

use std::path::{Path, PathBuf};

use editor::draw::{self, Camera, Layers};
use editor::game::Game;
use editor::scene::{Scene, What};
use editor::{describe, ground};

fn game() -> Option<Game> {
    let root: PathBuf = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    if !assets::folder::is_there(&root.join("assets")).unwrap_or(false) {
        eprintln!("SKIPPED: no assets/ (run `cargo xtask extract`)");
        return None;
    }
    Some(Game::open(&root.join("assets"), &root.join("no-custom")).unwrap())
}

/// Every track opens, is seen from its start, and what is under the grid is solid.
#[test]
fn all_tracks() {
    let Some(game) = game() else { return };
    assert_eq!(game.places.len(), 25);
    for (k, place) in game.places.iter().enumerate() {
        let (track, spline) = game.track(k).unwrap();
        let s = Scene::new(&track, &spline, place.course, &game);
        assert!(s.seen.len() > 500 && s.solid.len() > 200, "{}: {} seen, {} solid", place.name, s.seen.len(), s.solid.len());
        // Every texture named has its picture. (Many materials have none; a few name one that the game doesn't have either.)
        let named = track.items.iter().filter_map(|i| if let assets::track::Item::Texture(t) = &**i { Some(t) } else { None });
        for t in named.filter(|t| (t.index as usize) < game.textures()) {
            assert!(game.picture(t).is_some(), "{}: the texture {}, {} by {} of the form {:x}", place.name, t.index, t.width, t.height, t.format);
        }
        let (from, at) = s.start(&spline);
        let layers = Layers { path: false, ..Layers::default() };
        let c = draw::scene(&s, &Camera::towards(from, at), &layers, None, 320, 200);
        let there = (0..320 * 200).filter(|i| c.at(&s, i % 320, i / 320).is_some()).count();
        assert!(there > 320 * 200 / 3, "{}: only {there} dots of the track", place.name);

        // Straight down on the start: something solid within a pod's reach.
        let start = spline.points[0].position;
        let down = Camera { place: [start[0], start[1], start[2] + 60.0], turn: 0.0, tilt: -std::f32::consts::FRAC_PI_2, wide: 0.8 };
        let c = draw::scene(&s, &down, &Layers { seen: false, solid: true, path: false, backdrop: false, ..layers }, None, 65, 65);
        let far = c.far(32, 32).unwrap_or_else(|| panic!("{}: no ground at the start", place.name));
        assert!(far < 120.0, "{}: the ground is {far} below", place.name);
    }
}

/// Clicking finds what is there, and the panel has something to say about it.
#[test]
fn clicked() {
    let Some(game) = game() else { return };
    let (track, spline) = game.track(0).unwrap();
    let s = Scene::new(&track, &spline, 0, &game);
    let all = Layers { solid: true, triggers: true, ..Layers::default() };
    for k in [0, 7, 20] {
        let p = spline.points[k].position;
        let camera = Camera::towards([p[0] + 30.0, p[1], p[2] + 90.0], p);
        let c = draw::scene(&s, &camera, &all, None, 401, 301);
        let what = c.at(&s, 200, 150);
        // (The path can lie under the ground a little.)
        let near = (195..206).flat_map(|x| (145..156).map(move |y| (x, y))).any(|(x, y)| c.at(&s, x, y) == Some(What::Point(k)));
        assert!(near || matches!(what, Some(What::Piece(_))), "point {k}: {what:?}");
        let there = what.unwrap();
        assert!(!describe::facts(&track, &spline, &s, there).is_empty());
        // Chosen, it is marked.
        let marked = draw::scene(&s, &camera, &all, Some(there), 401, 301);
        assert!(marked.rgb != c.rgb);
    }
    for what in s.triggers.iter().filter_map(|l| l.what) {
        assert!(!describe::facts(&track, &spline, &s, what).is_empty());
    }
}

/// The layers do what they say.
#[test]
fn layers() {
    let Some(game) = game() else { return };
    let (track, spline) = game.track(6).unwrap();
    let s = Scene::new(&track, &spline, 0, &game);
    let (from, at) = s.start(&spline);
    let camera = Camera::towards(from, at);
    let none = Layers { seen: false, solid: false, path: false, triggers: false, zones: false, backdrop: false, hidden: false };
    let drawn = |l: Layers| draw::scene(&s, &camera, &l, None, 200, 150).rgb;
    let empty = drawn(none);
    for l in [Layers { seen: true, ..none }, Layers { solid: true, ..none }, Layers { path: true, ..none }, Layers { triggers: true, ..none }, Layers { zones: true, ..none }] {
        assert!(drawn(l) != empty, "{l:?}");
    }
    assert!(drawn(Layers { seen: true, ..none }) != drawn(Layers { seen: true, backdrop: true, ..none }));
}

#[test]
fn colours_of_ground() {
    assert_eq!(ground::colour(0), ground::PLAIN);
    // Every kind has its own.
    let all: std::collections::BTreeSet<[u8; 3]> = ground::KINDS.iter().map(|k| ground::colour(1 << k.bit)).collect();
    assert_eq!(all.len(), ground::KINDS.len());
}

/// What is solid by the bits is what has a solid side, nearly always: so they are read rightly.
#[test]
fn solid_bits() {
    let Some(game) = game() else { return };
    let (mut with, mut without) = ([0, 0], [0, 0]);
    for (k, place) in game.places.iter().enumerate() {
        let (track, _) = game.track(k).unwrap();
        for p in editor::scene::pieces(&track, place.course).iter().filter(|p| !p.backdrop && p.courses_solid & editor::scene::course_bit(place.course) != 0) {
            let sides = if track.mesh(p.mesh).unwrap().points.is_some() { &mut with } else { &mut without };
            sides[usize::from(p.solid)] += 1;
        }
    }
    println!("with a solid side: {with:?} (not solid, solid) by their bits; without: {without:?}");
    assert!(with[1] > 20 * with[0], "{with:?}");
    assert!(without[0] > without[1], "{without:?}");
}
