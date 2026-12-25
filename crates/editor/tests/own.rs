//! Tracks of one's own: the shape that is made of a recipe, and its files. Skipped, loudly, without the folder `assets/`. What they
//! write goes to `target/`.

mod moving;

use std::path::{Path, PathBuf};

use assets::track::{Id, Layout, Track};
use editor::bake::{bake, weight, Baked, Shelf, ROOM};
use editor::coats::see_through;
use editor::game::Game;
use editor::maths::{add, cross, dot, length, placed, sub, times, unit, V3, HERE};
use editor::moving::moved_nodes;
use editor::native::{self, Native};
use editor::own::{self, Own, Saved};
use editor::recipe::{About, Event, Happens, Air, Motion, Named, Recipe, Source, Stretch, Strip, Thing, ABOVE};
use editor::scene::{along, Scene};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The game with a folder of one's own, empty.
fn game(name: &str) -> Option<Game> {
    let assets = root().join("assets");
    if !assets::folder::is_there(&assets).unwrap_or(false) {
        eprintln!("SKIPPED: no assets/ (run `cargo xtask extract`)");
        return None;
    }
    let custom = root().join("target/test-editor").join(name);
    let _ = std::fs::remove_dir_all(&custom);
    std::fs::create_dir_all(&custom).unwrap();
    Some(Game::open(&assets, &custom).unwrap())
}

fn round(game: &Game, shelf: &mut Shelf, sky: usize) -> Recipe {
    Recipe::new("Round", 0, sky, shelf.coats(game, sky).unwrap().usual())
}

fn scene(game: &Game, b: &Baked) -> Scene {
    Scene::new(&b.track, &b.path, 0, game)
}

/// All faces of the solid side that go through a place, seen from above: height, and which way they look.
fn through(s: &Scene, p: V3) -> Vec<(f32, V3, u32)> {
    let mut out = vec![];
    for t in &s.solid {
        let [a, b, c] = t.places;
        let part = |a: V3, b: V3| (a[0] - p[0]) * (b[1] - p[1]) - (b[0] - p[0]) * (a[1] - p[1]);
        let (u, v, w) = (part(b, c), part(c, a), part(a, b));
        let whole = u + v + w;
        if whole.abs() > 1e-3 && (u >= 0.0 && v >= 0.0 && w >= 0.0 || u <= 0.0 && v <= 0.0 && w <= 0.0) {
            out.push(((u * a[2] + v * b[2] + w * c[2]) / whole, unit(cross(sub(b, a), sub(c, a))), t.piece));
        }
    }
    out
}

/// How high (as the path is, 8 above) the road of a way is at a place on it or up to 140 beside it; worked out from the points alone.
fn surface(r: &Recipe, b: &Baked, way: &[Stretch], p: V3) -> Option<f32> {
    let near = way.iter().flat_map(|w| (0..200).map(move |i| (w, i as f32 / 200.0)));
    let near = near.map(|(w, t)| (w, t, along(&b.path, w.from, w.to, t))).min_by(|a, b| {
        let far = |q: V3| (q[0] - p[0]).hypot(q[1] - p[1]);
        far(a.2).total_cmp(&far(b.2))
    });
    let (w, t, at) = near?;
    let across = unit(cross(sub(along(&b.path, w.from, w.to, t + 0.01), at), [0.0, 0.0, 1.0]));
    let (from, to) = (r.point(w.from).unwrap(), r.point(w.to).unwrap());
    let mix = |x: f32, y: f32| x + (y - x) * t * t * (3.0 - 2.0 * t);
    let lean = mix(from.lean, to.lean).to_radians();
    let half = mix(from.width, to.width) / 2.0 * lean.cos();
    let aside = (p[0] - at[0]) * across[0] + (p[1] - at[1]) * across[1];
    // (More to the right is lower with a lean above 0; beyond the edge as at the edge.)
    (aside.abs() < half + 140.0).then(|| at[2] - aside.clamp(-half, half) * lean.tan())
}

/// Under every place of the path there is the road, seen and solid, looking up, 8 below; and nothing of the land comes through it.
fn road_lies_under(r: &Recipe, b: &Baked, s: &Scene) {
    for way in r.ways().iter().flatten() {
        let (k, next) = (way.from, r.point(way.to).unwrap());
        let here = r.point(k).unwrap();
        // As much higher or lower at the side as the road leans, and no more. (3: whole numbers, and flat faces for a bent way.) Where a
        // side road comes to another road it is laid on that: there it is between its own height and the other's, not beyond either.
        let lean = here.lean.abs().max(next.lean.abs()).to_radians().tan();
        for i in 0..10 {
            let p = along(&b.path, k, way.to, (i as f32 + 0.37) / 10.0);
            for side in [-0.45f32, 0.0, 0.45] {
                let ahead = along(&b.path, k, way.to, (i as f32 + 0.47) / 10.0);
                let across = unit(cross(sub(ahead, p), [0.0, 0.0, 1.0]));
                let p: V3 = std::array::from_fn(|j| p[j] + across[j] * side * here.width.min(next.width));
                let all = through(s, p);
                let ours: Vec<_> = all.iter().filter(|f| b.stretch.contains_key(&s.pieces[f.2 as usize].mesh) && f.1[2] > 0.5).collect();
                let own = lean * side.abs() * here.width.min(next.width) + 3.0;
                let others: Vec<f32> = r.ways().iter().take_while(|w| w[0].of != way.of && !w.iter().any(|o| o.of == way.of)).filter_map(|w| surface(r, b, w, p)).collect();
                let low = others.iter().fold(p[2] - own, |l, h| l.min(h - 3.0 - 1.5 * others.len() as f32));
                let high = others.iter().fold(p[2] + own, |l, h| l.max(h + 3.0));
                let near = ours.iter().find(|f| (low..high).contains(&(f.0 + ABOVE)));
                let near = near.unwrap_or_else(|| panic!("no road at {k}.{i} {side}, {low:.1} to {high:.1}: {p:?}, others {others:?}, but {all:?}"));
                let land = all.iter().filter(|f| !b.stretch.contains_key(&s.pieces[f.2 as usize].mesh));
                assert!(land.clone().count() > 0 && land.clone().all(|f| f.0 < near.0 - 15.0), "land in the road at {k}.{i} {side}: {near:?}, {all:?}");
            }
        }
    }
}

#[test]
fn a_round_with_every_planets_textures() {
    let Some(game) = game("rounds") else { return };
    std::thread::scope(|t| {
        for sky in [0, 2, 6, 9, 12, 16, 19, 22] {
            let game = &game;
            t.spawn(move || {
                let mut shelf = Shelf::default();
                let r = round(game, &mut shelf, sky);
                let mut different = r.coats.map(|c| c.texture).to_vec();
                different.sort();
                different.dedup();
                assert_eq!(different.len(), 4, "{sky}");
                let b = bake(&r, game, &mut shelf).unwrap();
                assert!(b.problems.is_empty() && b.gauges.iter().all(|g| g.used < g.room), "{sky}: {:?} {:?}", b.problems, b.gauges);
                road_lies_under(&r, &b, &scene(game, &b));
                // The same again, and readable.
                let (model, mask) = b.track.write(Layout::Packed).unwrap();
                assert_eq!(Track::read(&model, &mask).unwrap().write(Layout::Packed).unwrap(), (model, mask), "{sky}");
                assert_eq!(bake(&r, game, &mut shelf).unwrap().track, b.track);
            });
        }
    });
}

/// Hills, leaning roads, walls of all heights, a road over itself.
#[test]
fn other_shapes() {
    let Some(game) = game("shapes") else { return };
    let mut shelf = Shelf::default();
    let mut r = round(&game, &mut shelf, 0);
    for (k, p) in r.points.iter_mut().enumerate() {
        p.at[2] = [0.0, 0.0, 60.0, 180.0, 300.0, 260.0, 160.0][k % 7];
        p.lean = [0.0, 0.0, 20.0, -20.0][k % 4];
        p.walls = [[0.0, 0.0], [0.0, 120.0], [30.0, 0.0]][k % 3];
        p.width = [240.0, 160.0, 320.0][k % 3];
    }
    r.hills = 900.0;
    let b = bake(&r, &game, &mut shelf).unwrap();
    assert!(b.problems.iter().all(|p| !p.stops), "{:?}", b.problems);
    road_lies_under(&r, &b, &scene(&game, &b));

    // An eight: the way comes back over itself.
    let mut eight = round(&game, &mut shelf, 0);
    let like = eight.points[1].clone();
    eight.points = (0..16)
        .map(|k| {
            let a = k as f32 / 16.0 * std::f32::consts::TAU;
            // (Through the middle at 4 and at 12, high at the second time.)
            let high = 220.0 * (1.0 - (a - 1.5 * std::f32::consts::PI).abs() / 1.2).clamp(0.0, 1.0);
            editor::recipe::Knot { at: [1500.0 * (2.0 * a).sin(), 2200.0 * a.cos(), high], ..like.clone() }
        })
        .collect();
    let b = bake(&eight, &game, &mut shelf).unwrap();
    assert!(!b.problems.iter().any(|p| p.text.contains("runs into") || p.text.contains("only")), "{:?}", b.problems);
    let s = scene(&game, &b);
    let middle = through(&s, [0.0, 0.0, 0.0]);
    let up: Vec<f32> = middle.iter().filter(|f| f.1[2] > 0.5).map(|f| f.0).collect();
    assert!(up.iter().any(|z| (z - 220.0).abs() < 6.0) && up.iter().any(|z| z.abs() < 3.0), "{middle:?}");
    // Between the two there is room for a pod all the way across.
    for x in -20..=20 {
        let all = through(&s, [0.0, x as f32 * 12.0, 0.0]);
        assert!(all.iter().all(|f| f.0 < 45.0 || f.0 > 120.0), "{x}: {all:?}");
    }
    // The same without the height: it is said.
    eight.points.iter_mut().for_each(|p| p.at[2] = 0.0);
    assert!(bake(&eight, &game, &mut shelf).unwrap().problems.iter().any(|p| p.text.contains("runs into")));
}

/// Each limit is noticed.
#[test]
fn what_cannot_be() {
    let Some(game) = game("limits") else { return };
    let mut shelf = Shelf::default();
    let good = round(&game, &mut shelf, 0);
    let mut said = |f: &dyn Fn(&mut Recipe)| {
        let mut r = good.clone();
        f(&mut r);
        bake(&r, &game, &mut shelf).unwrap().problems
    };
    let has = |p: &[editor::bake::Problem], text: &str, stops: bool| p.iter().any(|p| p.text.contains(text) && p.stops == stops);
    assert!(has(&said(&|r| r.points[4].at[0] = 40000.0), "Distance", true));
    assert!(has(&said(&|r| r.points.iter_mut().for_each(|p| p.bed.ground = 1 << 13)), "lava", true));
    assert!(has(&said(&|r| r.points[3].at = r.points[2].at), "same place", true));
    assert!(has(&said(&|r| r.points[4].width = 2500.0), "too tight", false));
    assert!(has(&said(&|r| r.points[4].at[2] = 900.0), "steep", false));
    // (In a bend, 22 aside after 190: that is too much for a road of 120, but not for one of 200.)
    assert!(!has(&said(&|r| r.start_at(4).unwrap()), "racers wait", false));
    let narrow = |r: &mut Recipe| {
        r.start_at(4).unwrap();
        r.points.iter_mut().for_each(|p| p.width = 120.0);
    };
    assert!(has(&said(&narrow), "racers wait", false));
    let many = said(&|r| {
        while r.points.len() <= 250 {
            (0..r.points.len()).rev().for_each(|k| drop(r.insert(k)));
        }
    });
    assert!(has(&many, "Points", true), "{many:?}");
}

/// Saved it is in the game under its name; the original comes back when it goes; another track or another place puts it out.
#[test]
fn into_the_game_and_out() {
    let Some(mut game) = game("places") else { return };
    let mut shelf = Shelf::default();
    let custom = game.custom.clone();
    let there = |name: &str| custom.join(name).is_file();
    let mut a = Own::new(&game, &mut shelf, 0, 0).unwrap();
    assert!(a.doc.unsaved());
    assert_eq!(a.save(&mut game, &mut shelf).unwrap(), Saved::InGame);
    assert!(!a.doc.unsaved() && there("tracks/My track/track.json") && there("models/115.bin") && there("splines/74.json") && there("splines/25.json"));
    assert_eq!((game.places[0].name.as_str(), game.places[0].first_name.as_str()), ("My track", "The Boonta Training Course"));
    // The game takes it all as it is.
    assets::folder::cartridge(&game.assets, Some(&custom)).unwrap();
    // It opens again as it was.
    let again = Own::open(&game, &mut shelf, "My track").unwrap();
    assert_eq!((again.doc.now, again.in_game), (a.doc.now.clone(), Some(0)));

    // A second one gets another name, and the place of the first.
    let mut b = Own::new(&game, &mut shelf, 0, 5).unwrap();
    b.doc.change("name", |r| Ok(r.name = "Ice/round".into())).unwrap();
    assert_eq!(b.save(&mut game, &mut shelf).unwrap(), Saved::InGame);
    let all: Vec<_> = own::list(&game).into_iter().map(|e| (e.folder, e.name, e.in_game)).collect();
    assert_eq!(all, [("Ice-round".into(), "Ice/round".into(), Some(0)), ("My track".to_string(), "My track".to_string(), None)]);

    // Another place: the first one is the original's again.
    b.doc.change("place", |r| Ok(r.place = 23)).unwrap();
    b.doc.change("name", |r| Ok(r.name = "A name much too long for the game's list é".into())).unwrap();
    b.save(&mut game, &mut shelf).unwrap();
    assert!(!there("models/115.bin") && !there("splines/25.json") && there("models/228.bin") && there("splines/59.json") && !there("tracks/Ice-round/track.json"));
    assert_eq!((game.places[0].name.as_str(), game.places[23].name.as_str()), ("The Boonta Training Course", "A name mu"));
    assets::folder::cartridge(&game.assets, Some(&custom)).unwrap();

    // One that can't be raced is kept, and what is in the game stays.
    let was = std::fs::read(custom.join("models/228.bin")).unwrap();
    b.doc.change("lava", |r| Ok(r.points.iter_mut().for_each(|p| p.bed.ground = 1 << 13))).unwrap();
    assert!(matches!(b.save(&mut game, &mut shelf).unwrap(), Saved::Kept(_)));
    assert_eq!(std::fs::read(custom.join("models/228.bin")).unwrap(), was);

    b.take_out(&mut game).unwrap();
    assert!(game.places.iter().all(|p| !p.own && p.name == p.first_name) && !there("tracks.json"));
    assert_eq!(own::list(&game).len(), 2);
}

/// The largest originals fit into the room there is said to be.
#[test]
fn its_weight() {
    let Some(game) = game("weight") else { return };
    for n in 0..game.places.len() {
        let (track, _) = game.original(n).unwrap();
        let bytes = weight(&track).unwrap();
        assert!(bytes < ROOM, "{n}: {bytes}");
    }
}

/// From the first place straight to the second at one height: whether a solid face that looks against the way is between them.
fn wall_between(s: &Scene, from: V3, to: V3) -> bool {
    let way = sub(to, from);
    s.solid.iter().any(|t| {
        let [a, b, c] = t.places;
        let n = cross(sub(b, a), sub(c, a));
        let down = dot(way, n);
        if down >= 0.0 {
            return false;
        }
        let k = dot(sub(a, from), n) / down;
        let at = add(from, times(way, k));
        let within = |a: V3, b: V3| dot(cross(sub(b, a), sub(at, a)), n) >= -1e-3 * dot(n, n);
        (0.0..=1.0).contains(&k) && within(a, b) && within(b, c) && within(c, a)
    })
}

/// Side roads: where the two are one there is no wall in the way, everywhere else both have theirs without a gap.
fn with_side_roads(name: &str, shape: &dyn Fn(&mut Recipe)) {
    let Some(game) = game(name) else { return };
    let mut shelf = Shelf::default();
    let mut r = round(&game, &mut shelf, 0);
    shape(&mut r);
    let b = bake(&r, &game, &mut shelf).unwrap();
    assert!(b.problems.is_empty(), "{:?}", b.problems);
    let s = scene(&game, &b);
    road_lies_under(&r, &b, &s);
    assert!(r.ways().iter().flatten().all(|w| b.stretch.values().any(|&k| k == w.of)), "a stretch without a piece");
    // A pod can't get out: from the middle of the road there is a wall to each side, whichever road's it is. Or there is road all the
    // way to the middle of another one: its own sides are looked at from there.
    let middles: Vec<(usize, V3)> = r.ways().iter().enumerate().flat_map(|(n, w)| w.iter().flat_map(move |w| (0..200).map(move |i| (n, w.clone(), i)))).map(|(n, w, i)| (n, along(&b.path, w.from, w.to, i as f32 / 200.0))).collect();
    for (mine, way) in r.ways().iter().enumerate().flat_map(|(n, w)| w.iter().map(move |w| (n, w))) {
        for i in 0..40 {
            let [p, ahead] = [0.0, 0.1].map(|d| along(&b.path, way.from, way.to, (i as f32 + 0.5 + d) / 40.0));
            let across = unit(cross(sub(ahead, p), [0.0, 0.0, 1.0]));
            for side in [-1.0, 1.0] {
                // (Along the road as it leans, 14 above it, and on over the other where they are one: that is no step.)
                let mut z = f32::NAN;
                let steps: Vec<V3> = (0..=150)
                    .map_while(|k| {
                        let q = add(p, times(across, side * k as f32 * 8.0));
                        let road = through(&s, q).into_iter().filter(|f| f.1[2] > 0.5 && b.stretch.contains_key(&s.pieces[f.2 as usize].mesh)).map(|f| f.0);
                        z = road.filter(|h| if z.is_nan() { (h - p[2]).abs() < 110.0 } else { (h - z).abs() < 8.0 }).reduce(f32::max)?;
                        Some([q[0], q[1], z + 14.0])
                    })
                    .collect();
                let end = add(*steps.last().unwrap(), times(across, side * 16.0));
                let held = steps.windows(2).any(|w| wall_between(&s, w[0], w[1])) || wall_between(&s, *steps.last().unwrap(), end);
                let held = held || steps.iter().any(|p| middles.iter().any(|(n, q)| *n != mine && (q[0] - p[0]).hypot(q[1] - p[1]) < 8.0));
                assert!(held, "no wall beside {way:?} at {i}/40, {side}: {p:?}, {steps:?}");
            }
            // And none on the way itself.
            assert!(!wall_between(&s, add(p, [0.0, 0.0, 6.0]), add(ahead, [0.0, 0.0, 6.0])), "a wall across {way:?} at {i}/40");
        }
    }
}

#[test]
fn side_road_inside() {
    with_side_roads("side_road_inside", &|r| assert_eq!(r.branch(3), Ok(14)));
}

/// To the outside of the bend, and level.
#[test]
fn side_road_outside() {
    with_side_roads("side_road_outside", &|r| {
        r.all_mut().for_each(|p| (p.at[2], p.lean) = (0.0, 0.0));
        let q = r.branch(3).unwrap();
        for (i, at) in [[800.0, 3200.0, 0.0], [2100.0, 3100.0, 0.0], [2900.0, 2200.0, 0.0]].into_iter().enumerate() {
            r.point_mut(q + i).unwrap().at = at;
        }
    });
}

/// Narrow, with a hill in it; and another one later.
#[test]
fn side_road_narrow() {
    with_side_roads("side_road_narrow", &|r| {
        let q = r.branch(2).unwrap();
        (q..q + 3).for_each(|k| r.point_mut(k).unwrap().width = 110.0);
        r.point_mut(q + 1).unwrap().at[2] += 60.0;
        r.branch(8).unwrap();
    });
}

/// Two that leave one after the other and come back together.
#[test]
fn side_roads_together() {
    with_side_roads("side_roads_together", &|r| {
        r.branch(2).unwrap();
        let q = r.branch(3).unwrap();
        r.sides[1].to = 6;
        r.sides[1].points = vec![editor::recipe::Knot { at: [2300.0, 3100.0, 150.0], ..r.points[4].clone() }];
        assert_eq!(q, r.first(1));
    });
}

/// The other way round.
#[test]
fn side_road_turned_round() {
    with_side_roads("side_road_turned_round", &|r| {
        r.branch(3).unwrap();
        r.turn_round();
    });
}

#[test]
fn a_side_road_that_never_leaves() {
    let Some(game) = game("never-leaves") else { return };
    let mut shelf = Shelf::default();
    let mut r = round(&game, &mut shelf, 0);
    let q = r.branch(3).unwrap();
    for i in 0..3 {
        r.point_mut(q + i).unwrap().at = r.points[4 + i].at;
    }
    assert!(bake(&r, &game, &mut shelf).unwrap().problems.iter().any(|p| p.at == Some(q)), "it never leaves the round, and nobody says so");
}

/// The first solid thing of a track that is about so wide (those come first that have a body), put here.
fn some(shelf: &mut Shelf, game: &Game, track: usize, wide: f32, at: [f32; 2]) -> Thing {
    let all = shelf.props(game, track).unwrap();
    let p = all.iter().find(|p| p.solid() && (p.wide() / wide - 1.0).abs() < 0.35).unwrap();
    Thing { source: p.source.clone(), at, up: 0.0, turn: 0.0, size: 1.0, solid: true, happens: None, still: false, motion: None }
}

/// Of all places of a thing's pieces the box around them.
fn around(b: &Baked, k: usize) -> (V3, V3) {
    let places = b.things.iter().filter(|t| *t.1 == k).flat_map(|t| {
        let m = b.track.mesh(*t.0).unwrap();
        // (What moves is kept in a node of its own.)
        let pose = b.poses.get(t.0).copied().unwrap_or(HERE);
        m.points.iter().flatten().copied().chain(m.seen.iter().flat_map(|s| s.vertices.iter().map(|v| v.place))).map(|p| placed(&pose, p.map(f32::from))).collect::<Vec<_>>()
    });
    editor::maths::bounds(places).unwrap()
}

/// Every thing of every track can be put down, and is as large as there; what is kept of it finds it again.
#[test]
fn all_there_is_to_put_down() {
    let Some(game) = game("things") else { return };
    let mut shelf = Shelf::default();
    let (mut n, mut faces) = (0, 0);
    for track in 0..game.places.len() {
        let all = shelf.props(&game, track).unwrap();
        assert!(all.iter().filter(|p| p.wide() <= editor::scenery::LARGE).count() > 20, "track {track}");
        for part in all.chunks(40) {
            let mut r = round(&game, &mut shelf, 0);
            r.things = part.iter().map(|p| Thing { source: p.source.clone(), at: [0.0, -4000.0], up: 0.0, turn: 0.0, size: 1.0, solid: true, happens: None, still: false, motion: None }).collect();
            let r = Recipe::of(&r.text()).unwrap();
            let b = bake(&r, &game, &mut shelf).unwrap();
            assert!(!b.problems.iter().any(|p| p.text.contains("nothing like that")), "track {track}: {:?}", b.problems);
            for (k, p) in part.iter().enumerate() {
                let (low, high) = around(&b, k);
                assert!((0..3).all(|j| (high[j] - low[j] - (p.high[j] - p.low[j])).abs() <= 1.0), "track {track}, {:?}: {low:?} {high:?}", p.source);
                assert!((low[2] - b.feet[k][2]).abs() <= 1.0);
            }
            n += part.len();
            faces += part.iter().map(|p| p.faces).sum::<usize>();
        }
    }
    println!("{n} things with {faces} faces");
    assert!(n > 3000);
}

/// No gap between the faces of the road, its walls and its banks: every edge but those at the foot has another face on its other side.
fn no_gaps(b: &Baked) {
    let open = gaps(b);
    assert!(open.is_empty(), "{} gaps, one {:?}", open.len(), open[0]);
}

fn gaps(b: &Baked) -> Vec<[[i16; 3]; 2]> {
    let mut edges: std::collections::HashMap<[[i16; 3]; 2], i32> = Default::default();
    for &m in b.stretch.keys() {
        // (The road under water is only seen, that under a tube's sill only solid.)
        let mesh = b.track.mesh(m).unwrap();
        let (Some(points), Some(_)) = (&mesh.points, &mesh.seen) else { continue };
        for t in points.chunks(3) {
            for k in 0..3 {
                let (from, to) = (t[k], t[(k + 1) % 3]);
                *edges.entry(if from < to { [from, to] } else { [to, from] }).or_default() += if from < to { 1 } else { -1 };
            }
        }
    }
    // (Of a bank's foot the land is on the other side: it goes along the road there, never across it.)
    edges.into_iter().filter(|e| e.1 != 0).map(|e| e.0).filter(|e| e.iter().all(|p| on_the_road(b, p.map(f32::from)))).collect()
}

/// Within 90 of the middle of a road that is at least 200 wide.
fn on_the_road(b: &Baked, p: V3) -> bool {
    let next = |k: usize| b.path.points[k].next.iter().map(move |&n| (k, n as usize));
    (0..b.path.points.len()).flat_map(next).any(|(k, n)| (0..60).any(|i| {
        let q = along(&b.path, k, n, i as f32 / 60.0);
        (q[0] - p[0]).hypot(q[1] - p[1]) < 88.0 && (q[2] - ABOVE - p[2]).abs() < 40.0
    }))
}

fn kinds_at(b: &Baked, s: &Scene, p: V3) -> Option<u32> {
    let all = through(s, p);
    let road = all.iter().filter(|f| f.1[2] > 0.5 && (f.0 + ABOVE - p[2]).abs() < 12.0 && b.stretch.contains_key(&s.pieces[f.2 as usize].mesh)).max_by(|a, b| a.0.total_cmp(&b.0))?;
    b.track.mesh(s.pieces[road.2 as usize].mesh).and_then(|m| b.track.surface(m.surface?)).map(|s| s.kinds())
}

/// Strips and patches: each is where it was wanted, what lies around it is as before, and there are no gaps.
#[test]
fn strips_and_patches() {
    let Some(game) = game("strips") else { return };
    let mut shelf = Shelf::default();
    let mut r = round(&game, &mut shelf, 0);
    let strip = |across: [f32; 2], along: [f32; 2], bit: u32| Strip { across, along, ground: 1 << bit, coat: None, bare: false };
    let other = shelf.coats(&game, 15).unwrap().usual()[0];
    r.points[2].bed.strips = vec![strip([-0.5, 0.1], [0.0, 1.0], 2), strip([0.33, 1.0], [0.3, 0.62], 13)];
    // (The next stretch is cut elsewhere, and there one lies over the other; it is turned and leans.)
    r.points[3].bed.ground = 1 << 9;
    r.points[3].bed.strips = vec![strip([-0.77, -0.13], [0.0, 0.5], 3), Strip { coat: Some(Named { runs: [0.0, 0.5], ..Named::new(15, other) }), ..strip([-0.3, 0.4], [0.2, 1.0], 13) }];
    r.points[13].bed.strips = vec![strip([-1.0, 0.0], [0.5, 1.0], 5)];
    let b = bake(&r, &game, &mut shelf).unwrap();
    assert!(b.problems.is_empty(), "{:?}", b.problems);
    let s = scene(&game, &b);
    road_lies_under(&r, &b, &s);
    no_gaps(&b);
    // (And would one be found? A strip taken out leaves some.)
    let mut holed = b.clone();
    let fast = *b.stretch.keys().find(|&&m| b.track.mesh(m).and_then(|m| b.track.surface(m.surface?)).is_some_and(|s| s.kinds() == 1 << 2)).unwrap();
    holed.stretch.remove(&fast);
    assert!(gaps(&holed).len() > 8);
    let mut seen = std::collections::HashSet::new();
    for way in r.ways().iter().flatten() {
        let (here, next) = (r.point(way.from).unwrap(), r.point(way.to).unwrap());
        for i in 0..50 {
            let t = (i as f32 + 0.5) / 50.0;
            let [p, ahead] = [t, t + 0.01].map(|t| along(&b.path, way.from, way.to, t));
            let right = unit(cross(sub(ahead, p), [0.0, 0.0, 1.0]));
            let soft = t * t * (3.0 - 2.0 * t);
            let half = (here.width + (next.width - here.width) * soft) / 2.0;
            let lean = (here.lean + (next.lean - here.lean) * soft).to_radians();
            for j in 0..24 {
                let x = (j as f32 + 0.5) / 12.0 - 1.0;
                let close = |v: f32, [a, b]: [f32; 2], by: f32| (v - a).abs() < by || (v - b).abs() < by;
                // (Not right at its edges: rows are straight from one to the next, the way isn't.)
                if r.bed(way).strips.iter().any(|s| close(x, s.across, 0.06) || close(t, s.along, 0.03)) {
                    continue;
                }
                let wanted = r.bed(way).strips.iter().rfind(|s| (s.across[0]..s.across[1]).contains(&x) && (s.along[0]..s.along[1]).contains(&t)).map_or(r.bed(way).ground, |s| s.ground);
                let q = add(p, add(times(right, x * half * lean.cos()), [0.0, 0.0, -x * half * lean.sin()]));
                assert_eq!(kinds_at(&b, &s, q), Some(wanted), "{way:?} {t} {x}");
                seen.insert(wanted);
            }
        }
    }
    assert_eq!(seen.len(), 6, "{seen:?}");
    // The texture that runs has what makes it run; the same one standing still is another.
    let running: Vec<_> = b.track.items.iter().filter_map(|i| if let assets::track::Item::Anim(a) = &**i { Some(a) } else { None }).filter(|a| a.kind() == 12).collect();
    assert_eq!((running.len(), &running[0].times[..]), (1, &[0.0, 2.0][..]));
    let (model, mask) = b.track.write(Layout::Packed).unwrap();
    assert_eq!(Track::read(&model, &mask).unwrap().write(Layout::Packed).unwrap(), (model, mask));

    // Side roads can have them too, also where they come out of the round.
    r.branch(6).unwrap();
    r.sides[0].bed.strips = vec![strip([-0.4, 0.45], [0.1, 0.9], 2)];
    r.points[6].bed.strips = vec![strip([-0.2, 0.7], [0.1, 0.9], 3)];
    let b = bake(&r, &game, &mut shelf).unwrap();
    road_lies_under(&r, &b, &scene(&game, &b));
}

/// What one sees through is ground as any other strip, has the road a little under it unless that is unwanted, and is drawn after
/// all that lies behind it. The whole road can't be so.
#[test]
fn seen_through() {
    let Some(game) = game("seen-through") else { return };
    let mut shelf = Shelf::default();
    let mut r = round(&game, &mut shelf, 0);
    let clear = |shelf: &mut Shelf, track: usize| shelf.of(&game, track).into_iter().map(|c| c.1).filter(see_through).collect::<Vec<_>>();
    let water = clear(&mut shelf, 13).iter().find(|l| l.texture.index == 1328).expect("the water of the Grabvine Gateway").clone();
    assert!((0..25).all(|k| shelf.coats(&game, k).unwrap().usual().iter().all(|&u| !see_through(&shelf.coats(&game, k).unwrap().get(u).unwrap().look))));
    let strip = |across: [f32; 2], bare: bool| Strip { across, along: [0.0, 1.0], ground: 1 << 8, coat: Some(Named::new(13, water.texture.index)), bare };
    r.points[2].bed.strips = vec![strip([-0.5, 0.5], false)];
    r.points[5].bed.strips = vec![strip([-0.5, 0.5], true)];
    r.things = vec![some(&mut shelf, &game, 0, 100.0, [r.points[2].at[0] + 900.0, r.points[2].at[1]])];
    let r = Recipe::of(&r.text()).unwrap();
    assert_eq!([2, 5].map(|k| r.points[k].bed.strips[0].bare), [false, true]);
    let b = bake(&r, &game, &mut shelf).unwrap();
    let s = scene(&game, &b);
    road_lies_under(&r, &b, &s);
    no_gaps(&b);
    // In the order the game draws them.
    let through = |p: &editor::scene::Piece| {
        let m = b.track.mesh(p.mesh).unwrap();
        m.seen.is_some() && m.material.and_then(|m| b.track.material(m)?.drawing).is_some_and(|d| matches!(b.track.item(d), assets::track::Item::Drawing(d) if d[7] & 0x4000 != 0))
    };
    let of_track: Vec<_> = s.pieces.iter().filter(|p| !p.backdrop && !b.things.contains_key(&p.mesh)).collect();
    let first = of_track.iter().position(|p| through(p)).expect("the water");
    assert!(of_track[first..].iter().all(|p| through(p)), "something is drawn after the water");
    let last_thing = s.pieces.iter().rposition(|p| b.things.contains_key(&p.mesh)).unwrap();
    assert!(last_thing < s.pieces.iter().position(through).unwrap());
    // Under the one there is the road, only seen; under the other there isn't.
    let seen_at = |p: V3| -> Vec<(f32, bool)> {
        let mut out = vec![];
        for f in s.seen.iter().filter(|f| of_track.iter().any(|q| q.mesh == s.pieces[f.piece as usize].mesh)) {
            let [a, q, c] = f.places;
            let part = |a: V3, b: V3| (a[0] - p[0]) * (b[1] - p[1]) - (b[0] - p[0]) * (a[1] - p[1]);
            let (u, v, w) = (part(q, c), part(c, a), part(a, q));
            let whole = u + v + w;
            if whole.abs() > 1e-3 && (u >= 0.0 && v >= 0.0 && w >= 0.0 || u <= 0.0 && v <= 0.0 && w <= 0.0) {
                out.push(((u * a[2] + v * q[2] + w * c[2]) / whole, through(&s.pieces[f.piece as usize])));
            }
        }
        out.sort_by(|a, b| b.0.total_cmp(&a.0));
        out
    };
    for (k, wet) in [(2, true), (5, false)] {
        let at = along(&b.path, k, k + 1, 0.4);
        let (seen, solid) = (seen_at(at), through_all(&s, at));
        assert!(seen[0].1 && (seen[0].0 - solid[0]).abs() < 1.5, "{seen:?} {solid:?}");
        assert_eq!(seen.get(1).is_some_and(|n| !n.1 && (1.0..4.0).contains(&(seen[0].0 - n.0))), wet, "{seen:?}");
        assert!(solid.get(1).is_none_or(|z| solid[0] - z > 4.0), "the road under the water is solid: {solid:?}");
    }
    // Not the whole road, nor walls and land.
    for role in 0..4 {
        let mut r = r.clone();
        r.coats[role] = Named::new(13, water.texture.index);
        assert!(bake(&r, &game, &mut shelf).is_err());
    }
    // Nor that of one stretch.
    for role in 0..3 {
        let mut r = r.clone();
        r.points[9].bed.coats[role] = Some(Named::new(13, water.texture.index));
        assert!(bake(&r, &game, &mut shelf).is_err());
    }
}

/// A stretch can look different from the rest of the track, and a picture be turned: each part of it has its texture there and only
/// there, with its left to right and its top to bottom going where they should, on both walls alike.
#[test]
fn a_stretch_that_looks_different() {
    let Some(game) = game("looks") else { return };
    let mut shelf = Shelf::default();
    let plain = round(&game, &mut shelf, 0);
    let others = shelf.coats(&game, 17).unwrap().usual();
    let texture = |b: &Baked, m: Id| b.track.mesh(m).and_then(|m| b.track.texture(b.track.material(m.material?)?.texture?)).map(|t| t.index);
    for turns in 0..4u8 {
        let mut r = plain.clone();
        r.points[4].bed.coats = [others[0], others[1], others[2]].map(|t| Some(Named { turns, ..Named::new(17, t) }));
        r.points[4].bed.coats[2].as_mut().unwrap().runs = [0.0, 1.0];
        // (A strip that looks like the road looks like the road here.)
        r.points[4].bed.strips = vec![Strip { across: [-0.4, 0.2], along: [0.0, 1.0], ground: 1 << 2, coat: None, bare: false }];
        let r = Recipe::of(&r.text()).unwrap();
        let b = bake(&r, &game, &mut shelf).unwrap();
        assert!(b.problems.is_empty(), "{:?}", b.problems);
        no_gaps(&b);
        let s = scene(&game, &b);
        road_lies_under(&r, &b, &s);
        for (&m, &k) in &b.stretch {
            let Some(t) = texture(&b, m).filter(|_| b.track.mesh(m).unwrap().seen.is_some()) else { continue };
            assert_eq!(others[..3].contains(&t), k == 4, "{t} on stretch {k}");
        }
        let mut looked = [0; 3];
        for f in &s.seen {
            let Some(t) = b.stretch.get(&s.pieces[f.piece as usize].mesh).filter(|k| **k == 4).and_then(|_| texture(&b, s.pieces[f.piece as usize].mesh)) else { continue };
            let [p, q, c] = f.places;
            let n = unit(cross(sub(q, p), sub(c, p)));
            let middle = times(add(add(p, q), c), 1.0 / 3.0);
            let near = (0..40).map(|i| i as f32 / 40.0).min_by(|&a, &c| length(sub(along(&b.path, 4, 5, a), middle)).total_cmp(&length(sub(along(&b.path, 4, 5, c), middle)))).unwrap();
            let ahead = unit(sub(along(&b.path, 4, 5, near + 0.02), along(&b.path, 4, 5, near)));
            // Which way in space the picture's left to right and top to bottom go on this face.
            let area = dot(cross(sub(q, p), sub(c, p)), n);
            let way = |k: usize| {
                let [a, b, d] = [f.st[0][k], f.st[1][k], f.st[2][k]];
                unit(times(add(add(times(cross(n, sub(c, q)), a), times(cross(n, sub(p, c)), b)), times(cross(n, sub(q, p)), d)), 1.0 / area))
            };
            let (right, down) = (way(0), way(1));
            let role = others.iter().position(|&o| o == t).unwrap();
            // (Of a bank only that it is there: it goes down to the land, which lies as it does.)
            if role < 2 {
                let across = if role == 0 { unit(cross(ahead, [0.0, 0.0, 1.0])) } else { [0.0, 0.0, -1.0] };
                let back = |v: V3| times(v, -1.0);
                let [r, d] = [[across, ahead], [ahead, back(across)], [back(across), back(ahead)], [back(ahead), across]][turns as usize];
                assert!(dot(right, r) > 0.85 && dot(down, d) > 0.85, "{turns} {role}: {right:?} {down:?}, not {r:?} {d:?}");
            }
            looked[role] += 1;
        }
        assert!(looked.iter().all(|&l| l > 4), "{looked:?}");
        // What makes the bank's run ahead: the picture's top to bottom, or its left to right when it is turned; or back.
        let anims: Vec<_> = b.track.items.iter().filter_map(|i| if let assets::track::Item::Anim(a) = &**i { Some(a) } else { None }).map(|a| a.kind()).filter(|k| [11, 12].contains(k)).collect();
        assert_eq!(anims, [if turns % 2 == 0 { 12 } else { 11 }], "{turns}");
    }
}

/// A stretch's light of its own: halfway along it all colours are so many times what they were, two stretches away none has changed, and
/// between it goes over bit by bit. A tunnel is as bright as is said, not dark.
#[test]
fn light_on_a_stretch() {
    let Some(game) = game("tint") else { return };
    let mut shelf = Shelf::default();
    let mut plain = round(&game, &mut shelf, 0);
    let tint = [1.0f32, 0.5, 0.1];
    // The colours of each stretch by how far along it they are, in tenths: added up, and how many. Those no farther from the path.
    let colours = |b: &Baked, near: f32| {
        let pieces = editor::scene::pieces(&b.track, 0);
        let mut all = std::collections::BTreeMap::<(usize, usize), ([f32; 3], usize)>::new();
        for f in &scene(&game, b).seen {
            let Some(&k) = b.stretch.get(&pieces[f.piece as usize].mesh) else { continue };
            for (p, c) in f.places.iter().zip(f.colours) {
                let far = |i: usize| length(sub(along(&b.path, k, (k + 1) % b.path.points.len(), i as f32 / 10.0), *p));
                let t = (0..=10).min_by(|&i, &j| far(i).total_cmp(&far(j))).unwrap();
                if far(t) > near {
                    continue;
                }
                let e = all.entry((k, t)).or_default();
                (e.0, e.1) = (add(e.0, [c[0], c[1], c[2]]), e.1 + 1);
            }
        }
        all
    };
    for roof in [0.0, 110.0] {
        plain.points[4].bed.roof = 0.0;
        let was = colours(&bake(&plain, &game, &mut shelf).unwrap(), f32::MAX);
        let mut r = plain.clone();
        (r.points[4].bed.roof, r.points[4].bed.tint) = (roof, Some(tint));
        let r = Recipe::of(&r.text()).unwrap();
        let b = bake(&r, &game, &mut shelf).unwrap();
        let now = colours(&b, f32::MAX);
        for k in [0, 1, 2, 6, 7, 8] {
            (0..=10).for_each(|t| assert_eq!(was.get(&(k, t)), now.get(&(k, t)), "{k} {t}"));
        }
        if roof == 0.0 {
            let part = |t: usize| {
                let ((a, n), (b, m)) = (was[&(4, t)], now[&(4, t)]);
                assert_eq!(n, m);
                [0, 1, 2].map(|k| b[k] / a[k])
            };
            assert!(part(5).iter().zip(tint).all(|(a, b)| (a - b).abs() < 0.08), "{:?}", part(5));
            assert!((1..5).all(|t| part(t)[2] > part(t + 1)[2]) && part(0)[2] < 0.7, "{:?}", part(0));
        } else {
            // (On the road: outside a tunnel is as bright as anything.)
            let bright = |b: &Baked| colours(b, 60.0)[&(4, 5)].0[0];
            let mut dark = r.clone();
            dark.points[4].bed.tint = None;
            let dark = bake(&dark, &game, &mut shelf).unwrap();
            assert!((bright(&b) / bright(&dark) - 2.0).abs() < 0.05, "{} {}", bright(&b), bright(&dark));
        }
    }
}

/// How high the solid faces are at a place, the highest first.
fn through_all(s: &Scene, p: V3) -> Vec<f32> {
    let mut all: Vec<f32> = through(s, p).iter().map(|f| f.0).collect();
    all.sort_by(|a, b| b.total_cmp(a));
    all.dedup_by(|a, b| (*a - *b).abs() < 0.5);
    all
}

/// A tunnel over three stretches, higher and lower: a roof over all of the road and none before and after it, seen from both sides,
/// and its mouths are open.
#[test]
fn a_tunnel() {
    let Some(game) = game("tunnel") else { return };
    let mut shelf = Shelf::default();
    let mut r = round(&game, &mut shelf, 0);
    let bare = bake(&r, &game, &mut shelf).unwrap();
    (r.points[2].bed.roof, r.points[3].bed.roof, r.points[4].bed.roof) = (90.0, 160.0, 90.0);
    r.points[3].walls = [0.0, 70.0];
    let b = bake(&r, &game, &mut shelf).unwrap();
    assert!(b.problems.is_empty(), "{:?}", b.problems);
    let s = scene(&game, &b);
    road_lies_under(&r, &b, &s);
    no_gaps(&b);
    for way in r.ways().iter().flatten() {
        let high = [way.from, way.to].map(|k| r.points[k].bed.roof);
        for i in 0..20 {
            let t = (i as f32 + 0.5) / 20.0;
            let [p, ahead] = [t, t + 0.05].map(|t| along(&b.path, way.from, way.to, t));
            let right = unit(cross(sub(ahead, p), [0.0, 0.0, 1.0]));
            for x in [-0.8, -0.4, 0.0, 0.4, 0.8] {
                // (Over the road as it leans there.)
                let soft = t * t * (3.0 - 2.0 * t);
                let lean = (r.points[way.from].lean + (r.points[way.to].lean - r.points[way.from].lean) * soft).to_radians();
                let aside = x * r.points[way.from].width.min(r.points[way.to].width) / 2.0;
                let q = add(p, add(times(right, aside * lean.cos()), [0.0, 0.0, -aside * lean.sin()]));
                let over: Vec<_> = through(&s, q).into_iter().filter(|f| f.0 > q[2] + 25.0).collect();
                if high[0] == 0.0 {
                    assert!(over.is_empty(), "a roof at {way:?} {t} {x}");
                    continue;
                }
                let [below, above] = [-0.2, 0.2].map(|n: f32| over.iter().filter(|f| f.1[2] * n.signum() > 0.0).map(|f| f.0 + ABOVE - p[2]).collect::<Vec<_>>());
                assert!(below.len() == 1 && above.len() == 1 && above[0] > below[0] + 3.0, "{way:?} {t} {x}: {over:?}");
                if x == 0.0 {
                    let next = if high[1] > 0.0 { high[1] } else { high[0] };
                    assert!((high[0].min(next) - 3.0..high[0].max(next) + 3.0).contains(&below[0]), "{way:?} {t}: {below:?} high");
                }
            }
            assert!(!wall_between(&s, add(p, [0.0, 0.0, 10.0]), add(ahead, [0.0, 0.0, 10.0])), "something across {way:?} at {t}");
        }
    }
    // It is dark in there.
    let light = |b: &Baked| {
        let s = scene(&game, b);
        let of = |t: &&editor::scene::Triangle| b.stretch.get(&s.pieces[t.piece as usize].mesh) == Some(&3) && t.places.iter().all(|p| (p[2] - r.points[3].at[2]).abs() < 40.0);
        let all: Vec<f32> = s.seen.iter().filter(of).flat_map(|t| t.colours.map(|c| c[1])).collect();
        all.iter().sum::<f32>() / all.len() as f32
    };
    assert!(light(&b) < 0.7 * light(&bare), "{} {}", light(&b), light(&bare));

    // Where the way parts there is none, and that is said.
    r.branch(3).unwrap();
    let b = bake(&r, &game, &mut shelf).unwrap();
    assert!(b.problems.iter().any(|p| p.text.contains("tunnel") && !p.stops), "{:?}", b.problems);
    road_lies_under(&r, &b, &scene(&game, &b));
}

/// What a line from `p` along `way` meets: how far away, how much the face looks back along it (-1: straight back, 1: away), and its piece.
fn along_line(s: &Scene, p: V3, way: V3) -> Vec<(f32, f32, u32)> {
    let meets = |t: &editor::scene::Triangle| {
        let [a, b, c] = t.places;
        let n = unit(cross(sub(b, a), sub(c, a)));
        let far = dot(sub(a, p), n) / dot(way, n);
        let at = add(p, way.map(|w| w * far));
        let within = |a: V3, b: V3| dot(cross(sub(b, a), sub(at, a)), n) >= -0.01;
        (far > 0.0 && far.is_finite() && within(a, b) && within(b, c) && within(c, a)).then_some((far, dot(way, n), t.piece))
    };
    let mut all: Vec<_> = s.solid.iter().filter_map(meets).collect();
    all.sort_by(|a, b| a.0.total_cmp(&b.0));
    all
}

/// A tube to fly in: closed all round, seen from inside and from outside, with nothing in it, its floor level again before its end;
/// flying without weight begins with it and ends before its end, and on the road behind it.
fn tube(name: &str, first: usize, last: usize, shape: &dyn Fn(&mut Recipe)) {
    let Some(game) = game(name) else { return };
    let mut shelf = Shelf::default();
    let mut r = round(&game, &mut shelf, 19);
    shape(&mut r);
    (first..=last).for_each(|k| (r.points[k].bed.roof, r.points[k].bed.flies) = (110.0, true));
    let b = bake(&r, &game, &mut shelf).unwrap();
    assert!(b.problems.is_empty(), "{:?}", b.problems);
    let s = scene(&game, &b);
    let kinds = |piece: u32| b.track.mesh(s.pieces[piece as usize].mesh).and_then(|m| b.track.surface(m.surface?)).map_or(0, |s| s.kinds());
    let of_road = |piece: u32| b.stretch.contains_key(&s.pieces[piece as usize].mesh);
    // All places of the path in it, and how far from its beginning each is.
    let mut places: Vec<V3> = (first..=last).flat_map(|k| (0..60).map(move |i| (k, i as f32 / 60.0))).map(|(k, t)| along(&b.path, k, k + 1, t)).collect();
    places.push(along(&b.path, last, last + 1, 1.0));
    let mut far = vec![0.0];
    places.windows(2).for_each(|w| far.push(far.last().unwrap() + length(sub(w[1], w[0]))));
    let long = *far.last().unwrap();
    let mut before = [0.0, 0.0, 1.0];
    for (k, w) in places.windows(2).enumerate() {
        // (The path goes through under the sill at its end. The pods don't: they go over it.)
        let sill = far[k] > long - 680.0;
        let over = if sill { [0.0, 0.0, 26.0] } else { [0.0; 3] };
        assert!(!wall_between(&s, add(w[0], over), add(w[1], over)), "something across it after {}", far[k]);
        if through(&s, w[0]).iter().any(|f| f.1[2] > 0.5 && (w[0][2] - 1.0..w[0][2] + 30.0).contains(&f.0)) {
            assert!(sill, "the path is under the floor after {} of {long}", far[k]);
            // Whoever looks for ground straight down from the path finds some that says it isn't to start on, never the land.
            let below = through(&s, w[0]).into_iter().filter(|f| f.1[2] > 0.0 && f.0 < w[0][2]).max_by(|a, b| a.0.total_cmp(&b.0)).unwrap();
            assert!(kinds(below.2) >> 16 & 1 == 1, "{below:?} under the path after {} of {long}", far[k]);
        }
        let ahead = unit(sub(w[1], w[0]));
        // (Any way across will do; the last one's keeps it from turning where it goes straight down.)
        let up = unit(sub(before, ahead.map(|a| a * dot(before, ahead))));
        before = up;
        let half = (0..2).map(|i| r.points[(first + k / 60 + i).min(last + 1)].width / 2.0).fold([f32::MAX, 0.0], |[l, h], w| [l.min(w), h.max(w)]);
        // (At its very mouths a line across the way, which rises or falls a little there, would go out by them.)
        if far[k] < 12.0 || far[k] > long - 12.0 {
            continue;
        }
        for i in 0..16 {
            let (sin, cos) = (i as f32 / 16.0 * std::f32::consts::TAU + 0.05).sin_cos();
            let way = add(up.map(|u| u * cos), cross(ahead, up).map(|u| u * sin));
            // (Just beside a row, or the line would run in the mouth's own face.)
            let all = along_line(&s, add(add(w[0], over), ahead.map(|a| a * 1.5)), way);
            let inside = all.first().unwrap_or_else(|| panic!("a hole after {} at {i}", far[k]));
            assert!(inside.1 < 0.0 && of_road(inside.2), "after {} at {i}: {all:?}", far[k]);
            if (260.0..=long - 680.0).contains(&far[k]) {
                assert!((half[0] * 0.9..half[1] * 1.05).contains(&inside.0), "not round after {} of {long} at {i}: {} of {half:?}", far[k], inside.0);
            }
            // (Under the sill there is a second floor between them.)
            let outside = all.iter().find(|f| f.1 > 0.0).unwrap_or_else(|| panic!("no outside after {} at {i}", far[k]));
            assert!(of_road(outside.2) && outside.0 > inside.0 + 3.0, "no outside after {} at {i}: {all:?}", far[k]);
            // (Its pieces go from row to row, up to 75: where 670 are left the one that is begun goes on.)
            let on = kinds(inside.2) & 3;
            assert!(if far[k] < long - 675.0 { on == 1 } else if far[k] > long - 590.0 { on == 2 } else { on == 1 || on == 2 }, "{on} after {} of {long}", far[k]);
        }
    }
    let floor = through(&s, places[places.len() - 2]).iter().filter(|f| f.1[2] > 0.9 && of_road(f.2)).map(|f| places[places.len() - 2][2] - f.0).fold(f32::MAX, |l, h| if h > 0.0 { l.min(h) } else { l });
    assert!((floor - ABOVE).abs() < 3.0, "the floor is {floor} below at its end");
    assert_eq!(kinds_at(&b, &s, along(&b.path, last + 1, last + 2, 0.5)).unwrap() & 3, 2, "behind it");
    assert_eq!(kinds_at(&b, &s, along(&b.path, first - 1, first, 0.5)).unwrap() & 3, 0, "before it");
    // No gaps but between its outside and the road where it begins and ends: that is below the road.
    let ends = [first, last + 1].map(|k| r.points[k].at);
    let open: Vec<_> = gaps(&b).into_iter().filter(|e| !ends.iter().any(|q| e.iter().all(|p| {
        let (p, way) = (p.map(f32::from), &r.ways()[0]);
        (p[0] - q[0]).hypot(p[1] - q[1]) < 160.0 && surface(&r, &b, way, p).is_some_and(|road| p[2] < road - ABOVE - 5.0)
    }))).collect();
    assert!(open.is_empty(), "{} gaps, one {:?}", open.len(), open[0]);
}

/// Down 900 and up again, in a bend.
#[test]
fn a_tube_that_dives() {
    tube("tube", 4, 8, &|r| {
        for (k, z) in [(5, 80.0), (6, -800.0), (7, -850.0), (8, 0.0), (9, 0.0), (10, 0.0)] {
            r.points[k].at[2] = z;
        }
    });
}

/// Straight down, a bend below, and wider and narrower.
#[test]
fn a_tube_straight_down() {
    tube("tube-down", 4, 9, &|r| {
        r.insert(6).unwrap();
        (r.points[6].at, r.points[7].at) = ([2240.0, 1880.0, -300.0], [2240.0, 1880.0, -900.0]);
        for (k, z) in [(5, 80.0), (8, -1300.0), (9, 0.0), (10, 0.0), (11, 0.0)] {
            r.points[k].at[2] = z;
        }
        r.points[8].at[1] = 1000.0;
        r.points[8].width = 260.0;
    });
}

/// Where there can't be a tube that is said, and there is a tunnel instead.
#[test]
fn no_tube_there() {
    let Some(game) = game("no-tube") else { return };
    let mut shelf = Shelf::default();
    let plain = round(&game, &mut shelf, 0);
    let bad = |r: &Recipe, shelf: &mut Shelf, text: &str| {
        let b = bake(r, &game, shelf).unwrap();
        assert!(b.problems.iter().any(|p| p.text.contains(text) && !p.stops), "{text}: {:?}", b.problems);
        assert!(b.track.items.iter().all(|i| !matches!(&**i, assets::track::Item::Surface(s) if s.kinds() & 3 != 0)), "{text}");
        road_lies_under(r, &b, &scene(&game, &b));
    };
    let flies = |r: &mut Recipe, k: usize| (r.points[k].bed.roof, r.points[k].bed.flies) = (110.0, true);
    let mut r = plain.clone();
    (0..2).for_each(|k| flies(&mut r, k));
    bad(&r, &mut shelf, "before and after the start");
    let mut r = plain.clone();
    flies(&mut r, 6);
    bad(&r, &mut shelf, "to fly without weight and land again");
    let mut r = plain.clone();
    (3..6).for_each(|k| flies(&mut r, k));
    r.branch(4).unwrap();
    bad(&r, &mut shelf, "side road");
}

/// Light, fog and echo: all of the road says them, the start at once; those of a stretch hold there only.
#[test]
fn light_and_fog() {
    let Some(game) = game("light") else { return };
    let mut shelf = Shelf::default();
    // Every original has some to begin with.
    for sky in 0..game.places.len() {
        let w = shelf.weather(&game, sky).unwrap();
        assert!(w.air.far >= 2000.0 && w.air.light != [0; 3] && !w.air.echo, "{sky}: {w:?}");
    }
    let mut r = round(&game, &mut shelf, 9);
    let own = Air { fog: Some([10, 200, 30]), far: 1200.0, light: [250, 1, 2], shade: [3, 4, 5], echo: true };
    r.points[5].bed.air = Some(own.clone());
    let b = bake(&r, &game, &mut shelf).unwrap();
    let s = scene(&game, &b);
    let bytes = |k: usize, t: f32| -> Vec<u8> {
        let p = along(&b.path, k, (k + 1) % r.points.len(), t);
        let f = through(&s, p).into_iter().filter(|f| f.1[2] > 0.5).max_by(|a, b| a.0.total_cmp(&b.0)).unwrap();
        let m = b.track.mesh(s.pieces[f.2 as usize].mesh).unwrap();
        b.track.surface(m.surface.unwrap()).unwrap().words.iter().flat_map(|w| w.to_be_bytes()).collect()
    };
    let there = bytes(5, 0.5);
    assert_eq!((&there[2..6], &there[6..10], &there[0xC..0x12], there[0x31]), (&[3, 10, 200, 30][..], &[3, 0xE4, 4, 0xB0][..], &[3, 4, 5, 250, 1, 2][..], 1));
    let usual = shelf.weather(&game, 9).unwrap().air;
    for k in (0..r.points.len()).filter(|&k| k != 5) {
        let w = bytes(k, 0.5);
        assert_eq!((w[0xC..0x12].to_vec(), w[0x31], w[0xB] & 0x10 != 0), ([usual.shade, usual.light].concat(), 0, k == 0 || k == 13), "{k}");
    }
    // One for the whole track.
    r.air = Some(Air { fog: None, ..own });
    let b = bake(&r, &game, &mut shelf).unwrap();
    let fogs: Vec<bool> = b.track.items.iter().filter_map(|i| if let assets::track::Item::Surface(s) = &**i { Some(s.words[1] & 0xFFFF != 0) } else { None }).collect();
    assert!(fogs.contains(&true) && fogs.contains(&false));
}

/// Things stand on the ground: on the land, on the road, across the road; turned, larger, higher; and when the road is changed.
#[test]
fn things_stand_on_the_ground() {
    let Some(game) = game("stand") else { return };
    let mut shelf = Shelf::default();
    let mut r = round(&game, &mut shelf, 0);
    let on_road = r.points[7].at;
    r.things = vec![
        some(&mut shelf, &game, 0, 150.0, [1000.0, 800.0]),
        some(&mut shelf, &game, 9, 60.0, [on_road[0], on_road[1]]),
        some(&mut shelf, &game, 5, 400.0, [on_road[0], on_road[1]]),
    ];
    r.things[0].turn = 30.0;
    r.things[0].size = 1.5;
    let b = bake(&r, &game, &mut shelf).unwrap();
    let ground = |r: &Recipe, at: [f32; 2]| {
        let b = bake(&Recipe { things: vec![], ..r.clone() }, &game, &mut Shelf::default()).unwrap();
        scene(&game, &b).under([at[0], at[1], 3000.0], &[]).unwrap().1
    };
    // On the land: no part of its foot hangs in the air, and somewhere it only just touches.
    let low = around(&b, 0).0[2];
    let bare = scene(&game, &bake(&Recipe { things: vec![], ..r.clone() }, &game, &mut shelf).unwrap());
    let foot: Vec<V3> = b.things.iter().filter(|t| *t.1 == 0).flat_map(|t| b.track.mesh(*t.0).unwrap().seen.iter().flat_map(|s| s.vertices.iter().map(|v| v.place.map(f32::from))).collect::<Vec<_>>()).filter(|p| p[2] < low + 6.0).collect();
    let deep: Vec<f32> = foot.iter().map(|p| bare.under([p[0], p[1], 3000.0], &[]).unwrap().1 - p[2]).collect();
    assert!(!deep.is_empty() && deep.iter().all(|&d| d > -1.6) && deep.iter().any(|&d| d < 1.6), "{deep:?}");
    assert!((around(&b, 1).0[2] - on_road[2]).abs() < 4.0, "the small one isn't on the road");
    let land = ground(&r, [around(&b, 2).0[0] + 40.0, on_road[1]]);
    assert!(around(&b, 2).0[2] < on_road[2] - 20.0 && (around(&b, 2).0[2] - land).abs() < 60.0, "the wide one hangs beside the road");
    assert!(b.problems.iter().any(|p| p.thing == Some(1)) && !b.problems.iter().any(|p| p.thing == Some(0) || p.stops), "{:?}", b.problems);

    // A thing that nothing ran into there is solid here if it is to be: where it is seen.
    let soft = shelf.props(&game, 5).unwrap().iter().find(|p| !p.solid() && p.faces > 10).unwrap().clone();
    let t = Thing { source: soft.source.clone(), solid: true, ..r.things[0].clone() };
    let made = bake(&Recipe { things: vec![t], ..r.clone() }, &game, &mut shelf).unwrap();
    let solid: usize = made.things.keys().map(|&m| editor::scene::solid_triangles(made.track.mesh(m).unwrap()).len()).sum();
    assert_eq!(solid, soft.faces);

    // The road goes up: what stands on it goes too. One so far up more.
    r.points[7].at[2] += 40.0;
    r.things[1].up = 25.0;
    let up = bake(&r, &game, &mut shelf).unwrap();
    assert!((up.feet[1][2] - b.feet[1][2] - 65.0).abs() < 1.0);

    // Not solid: seen all the same, and in nobody's way.
    r.things.iter_mut().for_each(|t| t.solid = false);
    let b = bake(&r, &game, &mut shelf).unwrap();
    assert!(b.problems.is_empty() && b.things.keys().all(|&m| b.track.mesh(m).is_some_and(|m| m.points.is_none() && m.seen.is_some())));

    // Of two the same the second needs no more textures, and what isn't there any more is said and left out.
    let one = bake(&Recipe { things: vec![r.things[0].clone()], ..r.clone() }, &game, &mut shelf).unwrap();
    let two = bake(&Recipe { things: vec![r.things[0].clone(); 2], ..r.clone() }, &game, &mut shelf).unwrap();
    let materials = |b: &Baked| b.track.items.iter().filter(|i| matches!(***i, assets::track::Item::Material(_))).count();
    assert_eq!(materials(&one), materials(&two));
    r.things[0].source = Source::Original { track: 0, middle: [9000.0; 3], size: [77.0; 3] };
    let b = bake(&r, &game, &mut shelf).unwrap();
    assert!(b.problems.iter().any(|p| p.thing == Some(0) && !p.stops) && !b.things.values().any(|&k| k == 0));
}

fn with_hut(name: &str) -> Option<Game> {
    let game = game(name)?;
    let to = game.custom.join("scenery");
    std::fs::create_dir_all(&to).unwrap();
    std::fs::copy(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/hut.glb"), to.join("hut.glb")).unwrap();
    Some(game)
}

fn hut(at: [f32; 2]) -> Thing {
    Thing { source: Source::File("hut.glb".into()), at, up: 0.0, turn: 0.0, size: 1.0, solid: true, happens: None, still: false, motion: None }
}

/// What Blender wrote (`tests/data/hut.py`): the hut stands upright, as large as there, with its pictures and colours; its solid
/// shape isn't seen; and the picture's hole can be looked through.
#[test]
fn a_model_from_blender() {
    let Some(game) = with_hut("hut") else { return };
    let mut shelf = Shelf::default();
    let p = shelf.file(&game, "hut.glb").unwrap();
    // (6 by 4 metres, the eaves a fifth more; the flag to 3.6 to the right; 5 high.)
    assert_eq!((p.low.map(f32::round), p.high.map(f32::round)), ([-36.0, -24.0, 0.0], [36.0, 24.0, 50.0]));
    let mut r = round(&game, &mut shelf, 0);
    r.things = vec![hut([1000.0, 800.0])];
    let r = Recipe::of(&r.text()).unwrap();
    let b = bake(&r, &game, &mut shelf).unwrap();
    assert!(b.problems.is_empty(), "{:?}", b.problems);
    let s = scene(&game, &b);
    let foot = b.feet[0];
    let of_hut = |t: &&editor::scene::Triangle| b.things.contains_key(&s.pieces[t.piece as usize].mesh);
    // Walls 8, roof 6, flag 2; the solid shape 10.
    assert_eq!((s.seen.iter().filter(of_hut).count(), s.solid.iter().filter(of_hut).count()), (16, 10));

    // Every seen face looks outwards: straight up from under the roof's top one sees none from below that is lit as from above.
    let [mut red, mut brick, mut flag] = [0; 3];
    for t in s.seen.iter().filter(of_hut) {
        let paint = &s.paints[t.paint as usize];
        let n = unit(cross(sub(t.places[1], t.places[0]), sub(t.places[2], t.places[0])));
        let middle = times(add(add(t.places[0], t.places[1]), t.places[2]), 1.0 / 3.0);
        match &paint.image {
            None => {
                let [r, g, b, _] = t.colours[0];
                assert!(r > 3.0 * g && r > 3.0 * b && !paint.both_sides);
                assert!(dot(n, sub(middle, add(foot, [0.0, 0.0, 32.0]))) > 0.0, "the roof is inside out");
                red += 1;
            }
            Some(i) if paint.both_sides => {
                assert_eq!((i.width, i.height, i.rgba.chunks(4).any(|c| c[3] == 0)), (64, 32, true));
                // (Upright, turned by a quarter: it goes from 3.6 to the right to the back; yellow above, blue below.)
                assert!(t.places.iter().all(|p| (p[0] - foot[0] - 36.0).abs() <= 1.0 && p[1] >= foot[1] - 1.0 && p[1] <= foot[1] + 21.0));
                for (p, st) in t.places.iter().zip(t.st) {
                    let above = p[2] - foot[2] > 35.0;
                    assert!((st[1].rem_euclid(64.0) - if above { 0.0 } else { 32.0 }).abs() < 0.1, "the flag is upside down: {p:?} {st:?}");
                }
                flag += 1;
            }
            Some(i) => {
                assert_eq!((i.width, i.height, i.rgba.chunks(4).all(|c| c[3] == 255)), (64, 64, true));
                assert!(dot(n, sub(middle, add(foot, [0.0, 0.0, 15.0]))) > 0.0 && n[2].abs() < 0.01, "the walls are inside out");
                // One picture for every two metres of the wall's height.
                let high = t.places.iter().map(|p| p[2]).fold(f32::MIN, f32::max) - foot[2];
                let dots = t.st.iter().map(|s| s[1]).fold(f32::MIN, f32::max) - t.st.iter().map(|s| s[1]).fold(f32::MAX, f32::min);
                assert!((high - 30.0).abs() <= 1.0 && (dots - 96.0).abs() < 0.1);
                brick += 1;
            }
        }
    }
    assert_eq!((red, brick, flag), (6, 8, 2));

    // Nothing but the folder is read, and what can't be is said.
    for (name, what) in [("nothing.glb", "no file"), ("../track.json", "no file"), ("bad.glb", "can't be read")] {
        std::fs::write(game.custom.join("scenery/bad.glb"), b"glTF, but not really").unwrap();
        let b = bake(&Recipe { things: vec![Thing { source: Source::File(name.into()), ..hut([0.0; 2]) }], ..r.clone() }, &game, &mut shelf).unwrap();
        assert!(b.problems.iter().any(|p| p.thing == Some(0) && p.text.contains(what)), "{name}: {:?}", b.problems);
    }
}

/// Its textures get numbers behind the originals', shared by tracks with the same, and go with the last that needs them.
#[test]
fn textures_of_ones_own() {
    let Some(mut game) = with_hut("hut-saved") else { return };
    let mut shelf = Shelf::default();
    let first = game.first_textures();
    let files = |g: &Game| {
        let mut all: Vec<String> = std::fs::read_dir(g.custom.join("textures")).into_iter().flatten().flatten().map(|f| f.file_name().into_string().unwrap()).collect();
        all.sort();
        all
    };
    let both = [0, 1].map(|k| format!("{:04}.png", first + k));
    let save = |game: &mut Game, shelf: &mut Shelf, place: usize, things: Vec<Thing>| {
        let mut own = Own::new(game, shelf, place, 0).unwrap();
        own.doc.now.things = things;
        assert_eq!(own.save(game, shelf).unwrap(), Saved::InGame);
        own
    };
    let mut one = save(&mut game, &mut shelf, 0, vec![hut([1000.0, 800.0]), hut([1000.0, 0.0])]);
    assert_eq!(files(&game), both);
    // As the game has it, it looks as it did here.
    let numbers = |g: &Game, place: usize| {
        let (t, _) = g.track(place).unwrap();
        let mut all: Vec<u32> = t.reached().into_iter().filter_map(|id| t.texture(id)).filter(|t| t.index as usize >= first).map(|t| t.index).collect();
        all.sort();
        all.dedup();
        for id in t.reached() {
            if let Some(x) = t.texture(id).filter(|x| x.index as usize >= first) {
                let seen = g.picture(x).expect("the game hasn't got the texture");
                assert!(shelf_has(g, &seen.rgba));
            }
        }
        all
    };
    fn shelf_has(g: &Game, rgba: &[u8]) -> bool {
        (0..2).any(|k| [(0x200, 64, 64), (0x201, 64, 32)].iter().any(|&(f, w, h)| g.dots(editor::game::OWN + k, f, w, h).is_some_and(|i| i.rgba == rgba)))
    }
    assert_eq!(numbers(&game, 0), [first as u32, first as u32 + 1]);

    let mut two = save(&mut game, &mut shelf, 3, vec![hut([500.0, 500.0])]);
    assert_eq!((files(&game), numbers(&game, 3)), (both.to_vec(), numbers(&game, 0)));
    one.take_out(&mut game).unwrap();
    assert_eq!(files(&game), both);
    two.take_out(&mut game).unwrap();
    assert!(files(&game).is_empty());
}

/// What bursts and what falls: every piece of road in a trigger's reach has it in its chain, on whichever of them a pod comes.
#[test]
fn bursting_and_falling() {
    let Some(game) = game("bursts") else { return };
    let mut shelf = Shelf::default();
    let mut r = Own::new(&game, &mut shelf, 0, 0).unwrap().doc.now;
    std::fs::create_dir_all(game.custom.join("scenery")).unwrap();
    std::fs::copy(root().join("crates/editor/tests/data/hut.glb"), game.custom.join("scenery/hut.glb")).unwrap();
    let hut = |at: V3, x: f32| Thing { source: Source::File("hut.glb".into()), at: [at[0] + x, at[1]], up: 0.0, turn: 20.0, size: 0.8, solid: true, happens: Some(Happens::new(Event::Bursts)), still: false, motion: None };
    let points: Vec<V3> = r.points.iter().map(|p| p.at).collect();
    // (On the points: where one piece of the road ends and the next begins.)
    r.things = vec![hut(points[2], 0.0), hut(points[2], 60.0), hut(points[5], 0.0), hut(points[8], -30.0)];
    r.points[8].bed.falls = true;
    let b = bake(&r, &game, &mut shelf).unwrap();
    assert!(b.problems.is_empty(), "{:?}", b.problems);
    let track = &b.track;
    let mesh = |id: Id| track.mesh(id).unwrap();
    let chain = |id: Id| {
        let first = mesh(id).surface.and_then(|s| track.surface(s)?.trigger);
        std::iter::successors(first.and_then(|t| track.trigger(t)), |t| track.trigger(t.next?)).collect::<Vec<_>>()
    };
    let roads: Vec<Id> = b.stretch.keys().copied().filter(|&id| mesh(id).points.is_some() && mesh(id).surface.is_some_and(|s| track.surface(s).unwrap().words != [0; 15])).collect();
    let mut all: Vec<(u16, V3, f32)> = roads.iter().flat_map(|&id| chain(id)).map(|t| (t.kind, t.place, t.width)).collect();
    all.sort_by(|a, b| a.partial_cmp(b).unwrap());
    all.dedup();
    assert_eq!((all.iter().filter(|t| t.0 == 202).count(), all.iter().filter(|t| t.0 == 203).count() >= 1), (4, true), "{all:?}");
    let mut on = 0;
    for &(kind, place, width) in &all {
        for &id in &roads {
            let near = (0..2).all(|k| place[k] + width > mesh(id).bounds[k] && place[k] - width < mesh(id).bounds[k + 3]);
            if near {
                on += 1;
                assert!(chain(id).iter().any(|t| t.kind == kind && t.place == place), "{kind} at {place:?} isn't on {id:?}");
            }
        }
    }
    assert!(on >= 2 * all.len(), "{on}: none of them lies over a seam");
    // Each hides its own thing and nothing else.
    for t in roads.iter().flat_map(|&id| chain(id)).filter(|t| t.kind == 202) {
        let group = b.track.node(b.track.node(t.node.unwrap().item).unwrap().children[0].unwrap()).unwrap();
        let whose: std::collections::HashSet<_> = group.children.iter().map(|m| b.things[&m.unwrap()]).collect();
        assert_eq!(whose.len(), 1);
        let at = r.things[*whose.iter().next().unwrap()].at;
        assert!((at[0] - t.place[0]).hypot(at[1] - t.place[1]) < 20.0);
    }

    // Too far from the road; a planet without fire; more than the game has room for.
    r.things = vec![hut([points[2][0] - 600.0, points[2][1], 0.0], 0.0)];
    r.points[8].bed.falls = false;
    let said = |r: &Recipe, shelf: &mut Shelf| bake(r, &game, shelf).unwrap().problems;
    let far = said(&r, &mut shelf);
    assert!(far.len() == 1 && far[0].thing == Some(0) && !far[0].stops, "{far:?}");
    r.things = vec![hut(points[2], 0.0)];
    r.place = 6;
    assert!(said(&r, &mut shelf).iter().any(|p| p.thing == Some(0) && !p.stops));
    r.place = 0;
    r.things = (0..31).map(|k| hut(points[k % 14], 6.0 * (k / 14) as f32)).collect();
    assert!(said(&r, &mut shelf).iter().any(|p| p.stops));
}

/// Every place of a piece's, seen or solid.
fn places(track: &Track, id: Id) -> Vec<V3> {
    let m = track.mesh(id).unwrap();
    let mut all: Vec<[i16; 3]> = m.points.iter().flatten().copied().chain(m.seen.iter().flat_map(|s| s.vertices.iter().map(|v| v.place))).collect();
    all.sort();
    all.dedup();
    all.into_iter().map(|p| p.map(f32::from)).collect()
}

/// Seconds at which things that move are looked at.
const MOMENTS: [f32; 6] = [0.0, 0.7, 2.9, 7.3, 19.1, 100.3];

/// Everything of these tracks that moves there, put down turned and of another size: each corner of it is at all times where a corner
/// of it is there at that time, moved as the whole thing is. Told to stand still, nothing of it moves.
fn moves_as_there(name: &str, tracks: &[usize]) {
    let Some(game) = game(name) else { return };
    let mut shelf = Shelf::default();
    let (mut many, mut corners) = (0, 0);
    for &n in tracks {
        let props: Vec<_> = shelf.props(&game, n).unwrap().iter().filter(|p| p.moves()).cloned().collect();
        let (from, path) = game.original(n).unwrap();
        let there = Scene::new(&from, &path, game.places[n].course, &game);
        let moved = moved_nodes(&from);
        // The corners of all pieces, and where they are at each moment.
        let pieces: Vec<([f32; 6], Vec<[V3; 6]>)> = there.pieces.iter().filter(|p| !p.backdrop).map(|p| {
            let poses = MOMENTS.map(|t| moving::at(&from, &p.way, &moved, t));
            let all: Vec<[V3; 6]> = places(&from, p.mesh).into_iter().map(|q| poses.map(|pose| placed(&pose, q))).collect();
            let (low, high) = editor::maths::bounds(all.iter().map(|q| q[0])).unwrap_or(([0.0; 3], [0.0; 3]));
            ([low[0], low[1], low[2], high[0], high[1], high[2]], all)
        }).collect();
        for part in props.chunks(12) {
            let mut r = round(&game, &mut shelf, 0);
            r.things = part.iter().enumerate().map(|(k, p)| Thing { source: p.source.clone(), at: [-300.0, -4000.0], up: 0.0, turn: 25.0 * k as f32 - 100.0, size: [1.0, 0.7, 1.4][k % 3], solid: true, happens: None, still: false, motion: None }).collect();
            let b = bake(&r, &game, &mut shelf).unwrap();
            let here = scene(&game, &b);
            let ours = moved_nodes(&b.track);
            for (k, p) in part.iter().enumerate() {
                let t = &r.things[k];
                let by = p.moved_to(b.feet[k], t.turn, t.size);
                let Source::Original { middle, size, .. } = &p.source else { unreachable!() };
                let near: Vec<&(_, Vec<[V3; 6]>)> = pieces.iter().filter(|(b, _)| (0..3).all(|j| b[j] <= middle[j] + size[j] / 2.0 + 2.0 && b[j + 3] >= middle[j] - size[j] / 2.0 - 2.0)).collect();
                let want: Vec<[V3; 6]> = near.iter().flat_map(|n| &n.1).map(|q| q.map(|q| by.place(q))).collect();
                let mut most = 0.0f32;
                for piece in here.pieces.iter().filter(|q| b.things.get(&q.mesh) == Some(&k)) {
                    let poses = MOMENTS.map(|t| moving::at(&b.track, &piece.way, &ours, t));
                    assert!(b.poses.get(&piece.mesh).is_none_or(|p| moving::apart(p, &piece.pose, 100.0) < 0.01));
                    for q in places(&b.track, piece.mesh) {
                        let got = poses.map(|pose| placed(&pose, q));
                        most = got.iter().map(|&g| length(sub(g, got[0]))).fold(most, f32::max);
                        let off = |w: &[V3; 6]| (0..6).map(|j| length(sub(w[j], got[j]))).fold(0.0, f32::max);
                        let best = want.iter().filter(|w| (0..3).all(|j| (w[0][j] - got[0][j]).abs() < 2.0)).map(off).fold(f32::MAX, f32::min);
                        assert!(best < 2.0, "track {n}, {:?}: {got:?} is off by {best}", p.source);
                        corners += 1;
                    }
                }
                assert!(most > 0.5, "track {n}, {:?} doesn't move", p.source);
                many += 1;
            }
            r.things.iter_mut().for_each(|t| t.still = true);
            let b = bake(&r, &game, &mut shelf).unwrap();
            // (The one that is left moves what the flight before the race looks at.)
            assert!(moved_nodes(&b.track).len() == 1 && b.poses.is_empty());
        }
    }
    println!("{many} things with {corners} corners");
    assert!(many > 20 && corners > 1000);
}

#[test]
fn moves_as_there_1() {
    moves_as_there("moves-1", &[0, 1, 4, 6, 7, 8]);
}

#[test]
fn moves_as_there_2() {
    moves_as_there("moves-2", &[9, 10, 11, 12, 13]);
}

#[test]
fn moves_as_there_3() {
    moves_as_there("moves-3", &[14, 17, 18, 19]);
}

#[test]
fn moves_as_there_4() {
    moves_as_there("moves-4", &[20, 21, 22, 23, 24]);
}

/// Movement of one's own: turning on the spot about each axis, and there and back; by the thing's own right, ahead and up, about its
/// middle, at the speed that was asked for. What moves over the road is said to be in the way though it begins beside it.
#[test]
fn movement_of_ones_own() {
    let Some(game) = with_hut("motion") else { return };
    let mut shelf = Shelf::default();
    let mut r = round(&game, &mut shelf, 0);
    let moves = |turns: f32, about: About, goes: V3, seconds: f32| Some(Motion { turns, about, goes, seconds });
    let wanted = [
        moves(90.0, About::Upright, [0.0; 3], 4.0),
        moves(-45.0, About::Across, [0.0; 3], 4.0),
        moves(200.0, About::Ahead, [0.0; 3], 4.0),
        moves(0.0, About::Upright, [40.0, 100.0, 30.0], 5.0),
        moves(30.0, About::Upright, [0.0, 0.0, 60.0], 3.0),
    ];
    r.things = wanted.iter().enumerate().map(|(k, m)| Thing { turn: 40.0, size: 1.5, motion: m.clone(), ..hut([300.0 * k as f32, -4000.0]) }).collect();
    let r = Recipe::of(&r.text()).unwrap();
    let b = bake(&r, &game, &mut shelf).unwrap();
    assert!(b.problems.is_empty(), "{:?}", b.problems);
    let still = bake(&Recipe { things: r.things.iter().map(|t| Thing { motion: None, ..t.clone() }).collect(), ..r.clone() }, &game, &mut shelf).unwrap();
    let (s, moved, plain) = (scene(&game, &b), moved_nodes(&b.track), scene(&game, &still));
    let (sin, cos) = 40f32.to_radians().sin_cos();
    let (right, ahead, up) = ([cos, sin, 0.0], [-sin, cos, 0.0], [0.0, 0.0, 1.0]);
    for (k, m) in wanted.iter().flatten().enumerate() {
        let (low, high) = around(&still, k);
        assert!(editor::maths::bounds([around(&b, k).0, around(&b, k).1, low, high]).is_some_and(|(l, h)| length(sub(l, low)) < 3.0 && length(sub(h, high)) < 3.0), "at the start it isn't where it stands");
        // (The middle of the hut as it was made, upright: that of its box when it isn't turned.)
        let prop = shelf.prop(&game, &r.things[k].source, 0).unwrap();
        let middle = prop.moved_to(b.feet[k], 40.0, 1.5).place(times(add(prop.low, prop.high), 0.5));
        let axis = match m.about { About::Upright => up, About::Across => right, About::Ahead => ahead };
        let corners: Vec<V3> = plain.pieces.iter().filter(|p| still.things.get(&p.mesh) == Some(&k)).flat_map(|p| places(&still.track, p.mesh)).collect();
        for t in [0.0, 0.31, 1.0, 1.77, 2.5, 3.9, 11.3] {
            let (sin, cos) = (m.turns * t).to_radians().sin_cos();
            let turned = |p: V3| {
                let q = sub(p, middle);
                add(add(times(q, cos), times(cross(axis, q), sin)), times(axis, dot(axis, q) * (1.0 - cos)))
            };
            let gone = (1.0 - (t / m.seconds * std::f32::consts::TAU).cos()) / 2.0;
            let way = add(add(times(right, m.goes[0]), times(ahead, m.goes[1])), times(up, m.goes[2]));
            // (Between two of the 16 places it goes straight.)
            let slack = 2.0 + length(way) * 0.011;
            let want: Vec<V3> = corners.iter().map(|&p| add(add(middle, turned(p)), times(way, gone))).collect();
            for p in s.pieces.iter().filter(|p| b.things.get(&p.mesh) == Some(&k)) {
                let pose = moving::at(&b.track, &p.way, &moved, t);
                for q in places(&b.track, p.mesh) {
                    let got = placed(&pose, q);
                    let off = want.iter().map(|&w| length(sub(w, got))).fold(f32::MAX, f32::min);
                    assert!(off < slack, "{m:?} after {t} s: {got:?} is off by {off}");
                }
            }
        }
    }

    // Beside the road (which lies 57 higher there), but its way goes up and over it; high above it, nobody is in its way.
    let (one, next) = (r.points[7].at, r.points[8].at);
    let ahead = unit(sub(next, one));
    let beside = add(one, times([ahead[1], -ahead[0], 0.0], 330.0));
    let to = sub(one, beside);
    let mut r = Recipe { things: vec![Thing { motion: moves(0.0, About::Upright, [to[0], to[1], 60.0], 4.0), ..hut([beside[0], beside[1]]) }], ..r };
    let said = |r: &Recipe, shelf: &mut Shelf| bake(r, &game, shelf).unwrap().problems;
    let way = said(&r, &mut shelf);
    assert!(way.len() == 1 && way[0].thing == Some(0) && !way[0].stops, "{way:?}");
    r.things[0].up = 300.0;
    assert!(said(&r, &mut shelf).is_empty());
    (r.things[0].up, r.things[0].motion) = (0.0, None);
    assert!(said(&r, &mut shelf).is_empty());
}

/// Water that runs on something of an original runs on in a new track, as fast; on one that is there twice too.
#[test]
fn what_runs_there_runs_here() {
    let Some(game) = game("runs") else { return };
    let mut shelf = Shelf::default();
    let running = |t: &Track| -> std::collections::HashMap<Id, ([u32; 75], Vec<f32>)> {
        t.anims.iter().flatten().filter_map(|&a| {
            let assets::track::Item::Anim(a) = t.item(a) else { return None };
            let to = a.target?.item;
            t.material(to)?;
            let assets::track::Values::Numbers(v) = &a.values else { return None };
            Some((to, (a.words, v.clone())))
        }).collect()
    };
    let (mut many, mut pieces, r) = (0, 0, round(&game, &mut shelf, 0));
    for n in 0..game.places.len() {
        let (from, path) = game.original(n).unwrap();
        let there = Scene::new(&from, &path, game.places[n].course, &game);
        let runs = running(&from);
        if runs.is_empty() {
            continue;
        }
        for p in shelf.props(&game, n).unwrap().iter().filter(|p| p.wide() <= editor::scenery::LARGE) {
            let t = Thing { source: p.source.clone(), at: [0.0, -4000.0], up: 0.0, turn: 10.0, size: 1.0, solid: false, happens: None, still: true, motion: None };
            // (A quick look first whether anything of that kind is near.)
            let Source::Original { middle, size, .. } = p.source else { unreachable!() };
            let near = |id: Id| there.bounds_of(&from, id).is_some_and(|(l, h)| (0..3).all(|j| l[j] >= middle[j] - size[j] / 2.0 - 1.0 && h[j] <= middle[j] + size[j] / 2.0 + 1.0));
            let near: Vec<_> = there.pieces.iter().filter(|q| !q.backdrop && q.seen && near(q.mesh) && from.mesh(q.mesh).unwrap().material.is_some_and(|m| runs.contains_key(&m))).collect();
            if near.is_empty() {
                continue;
            }
            let b = bake(&Recipe { things: vec![t.clone(), Thing { at: [500.0, -4000.0], ..t }], ..r.clone() }, &game, &mut shelf).unwrap();
            let ours = running(&b.track);
            for k in 0..2 {
                let by = p.moved_to(b.feet[k], 10.0, 1.0);
                let made: Vec<(Vec<V3>, Option<Id>)> = b.things.iter().filter(|t| *t.1 == k).map(|t| (places(&b.track, *t.0), b.track.mesh(*t.0).unwrap().material)).collect();
                for q in &near {
                    let want: Vec<V3> = places(&from, q.mesh).into_iter().map(|c| by.place(placed(&q.pose, c))).collect();
                    // (The box can have pieces of a neighbour in it, which aren't there now.)
                    let same = |m: &&(Vec<V3>, Option<Id>)| want.iter().all(|&w| m.0.iter().any(|&g| length(sub(w, g)) < 1.5));
                    let made: Vec<Id> = made.iter().filter(same).filter_map(|m| m.1).collect();
                    if !made.is_empty() {
                        assert!(made.iter().any(|m| ours.get(m) == Some(&runs[&from.mesh(q.mesh).unwrap().material.unwrap()])), "track {n}, {:?}: {:?}", p.source, q.mesh);
                        pieces += 1;
                    }
                }
            }
            many += 1;
        }
    }
    println!("{pieces} running pieces of {many} things");
    assert!(many > 5 && pieces > 20);
}

/// The triggers of a track, each once: they hang on the pieces of ground.
fn triggers(t: &Track) -> Vec<assets::track::Trigger> {
    let mut all: Vec<_> = (0..t.items.len()).filter_map(|k| t.trigger(Id(k as u32)).cloned()).collect();
    all.sort_by(|a, b| (a.kind, a.place).partial_cmp(&(b.kind, b.place)).unwrap());
    all.dedup_by(|a, b| (a.kind, a.place) == (b.kind, b.place));
    all
}

/// What happens to scenery: each kind on each planet that can do it, from each lap on, before the pod is there; what topples stands
/// as it was put until then and lies on the ground after it.
#[test]
fn what_happens_to_things() {
    let Some(game) = with_hut("happens") else { return };
    let mut shelf = Shelf::default();
    let whole = round(&game, &mut shelf, 0);
    let (one, next) = (whole.points[7].at, whole.points[8].at);
    let ahead = unit(sub([next[0], next[1], 0.0], [one[0], one[1], 0.0]));
    let side = [ahead[1], -ahead[0], 0.0];
    let up = Some(Motion { turns: 0.0, about: About::Upright, goes: [0.0, 0.0, 80.0], seconds: 2.0 });
    let mut seen = std::collections::HashSet::new();
    for (place, p) in game.places.iter().enumerate() {
        if !seen.insert(p.planet) {
            continue;
        }
        for (what, _) in Event::ALL {
            for lap in what.first()..=3 {
                let at = add(one, times(side, whole.points[7].width / 2.0 - 30.0));
                let thing = Thing { happens: Some(Happens { what, lap }), motion: up.clone(), size: 2.0, ..hut([at[0], at[1]]) };
                let r = Recipe::of(&Recipe { place, things: vec![thing], ..whole.clone() }.text()).unwrap();
                assert_eq!(r.things[0].happens, Some(Happens { what, lap }));
                let b = bake(&r, &game, &mut shelf).unwrap();
                let all = triggers(&b.track);
                let Some(kind) = what.kind(p.planet) else {
                    assert!(all.is_empty() && b.problems.iter().any(|p| p.thing == Some(0) && !p.stops), "{what:?} on {}: {:?}", p.planet, b.problems);
                    continue;
                };
                assert_eq!((all.len(), all[0].kind, all[0].flags), (1, kind, [0, 4, 12][usize::from(lap) - 1]), "{what:?} on {}", p.planet);
                // Its node holds all of the thing and nothing else.
                let s = scene(&game, &b);
                let node = all[0].node.unwrap().item;
                let under: std::collections::HashSet<_> = s.pieces.iter().filter(|q| q.way.iter().any(|w| w.0 == node)).map(|q| q.mesh).collect();
                assert_eq!(under, b.things.keys().copied().collect(), "{what:?}");
                if !what.at_hit() {
                    let far = dot(sub(b.feet[0], all[0].place), ahead);
                    assert!(far > 400.0 && far < 1100.0, "{what:?}: {far} before it");
                }
            }
        }
    }

    // Beside the road and on it: which way it falls, that it does it once, and that nothing sticks in the ground.
    for (off, to) in [(-0.5, side), (0.5, times(side, -1.0)), (0.0, ahead)] {
        let at = add(one, times(side, off * (whole.points[7].width - 90.0)));
        let turn = (-ahead[0]).atan2(ahead[1]).to_degrees();
        let of = |happens| bake(&Recipe { things: vec![Thing { happens, turn, size: 2.0, ..hut([at[0], at[1]]) }], ..whole.clone() }, &game, &mut Shelf::default()).unwrap();
        let (still, b) = (of(None), of(Some(Happens::new(Event::Topples))));
        let corners = |b: &Baked, t: f32| -> Vec<V3> {
            let (s, moved) = (scene(&game, b), moved_nodes(&b.track));
            s.pieces.iter().filter(|p| b.things.contains_key(&p.mesh)).flat_map(|p| {
                let pose = moving::at(&b.track, &p.way, &moved, t);
                places(&b.track, p.mesh).into_iter().map(move |q| placed(&pose, q))
            }).collect()
        };
        let (stood, first) = (corners(&still, 0.0), corners(&b, 0.0));
        assert!(first.iter().all(|&p| stood.iter().any(|&q| length(sub(p, q)) < 2.5)), "it doesn't stand as it was put");
        // (The game starts what moves a node under the trigger's.)
        let way: Vec<Id> = scene(&game, &b).pieces.iter().find(|p| b.things.contains_key(&p.mesh)).unwrap().way.iter().map(|w| w.0).collect();
        let node = triggers(&b.track)[0].node.unwrap().item;
        let under = &way[way.iter().position(|&n| n == node).expect("the thing hangs under the trigger's node")..];
        let anim = b.track.anims.iter().flatten().find_map(|&id| match b.track.item(id) {
            assets::track::Item::Anim(a) if a.target.is_some_and(|t| under.contains(&t.item)) => Some(a.clone()),
            _ => None,
        }).expect("what moves it");
        let lies = corners(&b, anim.times.last().unwrap() - 1e-3);
        let most = |all: &[V3], way: V3| all.iter().map(|&p| dot(sub(p, one), way)).fold(f32::MIN, f32::max);
        assert!(most(&lies, to) > most(&stood, to) + 60.0, "{off}: from {} to {}", most(&stood, to), most(&lies, to));
        // (On a slope it comes to lie sooner or later than on its side.)
        let assets::track::Values::Numbers(v) = &anim.values else { panic!("{anim:?}") };
        assert!((60.0..=110.0).contains(v.last().unwrap()), "{off}: {v:?}");
        let (s, mut least) = (scene(&game, &b), f32::MAX);
        for p in &lies {
            let ground = through(&s, *p).iter().filter(|g| !b.things.contains_key(&s.pieces[g.2 as usize].mesh)).map(|g| g.0).fold(f32::MIN, f32::max);
            assert!(p[2] > ground - 25.0, "{off}: {p:?} is under the ground at {ground}");
            least = least.min(p[2] - ground);
        }
        assert!(least < 5.0, "{off}: it hangs {least} above the ground");
    }

    // What moves as it did in its original: the trigger's node is one that an animation moves.
    let p = shelf.props(&game, 13).unwrap().iter().find(|p| p.moves()).unwrap().clone();
    let thing = Thing { source: p.source.clone(), happens: Some(Happens::new(Event::StartsOver)), ..hut([one[0], one[1]]) };
    let b = bake(&Recipe { things: vec![thing.clone()], ..whole.clone() }, &game, &mut shelf).unwrap();
    let (all, moved) = (triggers(&b.track), moved_nodes(&b.track));
    assert!(!all.is_empty() && all.iter().all(|t| t.kind == 304 && moved.contains_key(&t.node.unwrap().item)), "{all:?}");
    let still = bake(&Recipe { things: vec![Thing { still: true, ..thing }], ..whole.clone() }, &game, &mut shelf).unwrap();
    assert!(triggers(&still.track).is_empty() && still.problems.iter().any(|p| p.thing == Some(0) && p.text.contains("no movement")), "{:?}", still.problems);

    // Behind a wall it can't; without a movement there is nothing to begin; there is room for 30.
    let said = |r: &Recipe, shelf: &mut Shelf| bake(r, &game, shelf).unwrap().problems;
    let at = add(one, times(side, whole.points[7].width / 2.0 + 70.0));
    let r = Recipe { things: vec![Thing { happens: Some(Happens::new(Event::SetsOff)), ..hut([at[0], at[1]]) }], ..whole.clone() };
    assert!(said(&r, &mut shelf).iter().any(|p| p.thing == Some(0) && !p.stops));
    let many = |n: usize| Recipe { things: (0..n).map(|k| Thing { happens: Some(Happens::new(Event::SetsOff)), motion: up.clone(), size: 0.3, ..hut([at[0], at[1] + 5.0 * k as f32]) }).collect(), ..whole.clone() };
    assert!(!said(&many(30), &mut shelf).iter().any(|p| p.stops) && said(&many(31), &mut shelf).iter().any(|p| p.stops));
}

/// The planets' own things: a trigger of the right kind on some ground and a node to stand at; the track the game gets has none of
/// their pieces, the one that is looked at has. On another planet it says that they aren't there.
#[test]
fn the_planets_own_things() {
    let Some(game) = with_hut("natives") else { return };
    let mut shelf = Shelf::default();
    let whole = round(&game, &mut shelf, 0);
    let near = whole.points[7].at;
    let thing = |n: Native, k: usize| Thing { source: Source::Planet(n), at: [near[0] + 20.0 * k as f32, near[1]], up: 10.0, solid: false, turn: 30.0, ..hut([0.0; 2]) };
    let place_on = |planet: u8| game.places.iter().position(|p| p.planet == planet).unwrap();
    for info in &native::ALL {
        for planet in 0..8 {
            let far = Motion { turns: 0.0, about: About::Upright, goes: [100.0, 0.0, 0.0], seconds: 4.0 };
            let things = vec![thing(info.what, 0), hut([near[0], near[1] - 900.0]), Thing { motion: info.goes.then_some(far), ..thing(info.what, 3) }];
            let r = Recipe::of(&Recipe { place: place_on(planet), things: things.clone(), ..whole.clone() }.text()).unwrap();
            assert_eq!(r.things, things);
            let b = bake(&r, &game, &mut shelf).unwrap();
            let all = triggers(&b.track);
            let Some(kind) = info.what.kind(planet) else {
                assert!(all.is_empty() && b.shown.is_none(), "{} on {planet}", info.name);
                assert_eq!(b.problems.iter().filter(|p| p.text.starts_with("Only ")).map(|p| p.thing).collect::<Vec<_>>(), [Some(0), Some(2)]);
                continue;
            };
            if info.what == Native::Light {
                // No trigger, a list of places; and where it snows the game shows none.
                let data = b.track.data.as_ref().unwrap();
                assert!(all.is_empty() && data.len() == 8 && data[0] == 0x4C53_7472);
                let off = sub([1, 2, 3].map(|k| f32::from_bits(data[k])), b.feet[0]);
                assert!(off[0].abs() < 0.01 && off[1].abs() < 0.01 && (off[2] - 12.0).abs() < 0.01, "{off:?}");
                assert_eq!(b.problems.iter().filter(|p| p.text.contains("snows")).count(), if native::SNOWS.contains(&r.place) { 2 } else { 0 });
            } else {
                assert!(all.iter().all(|t| t.kind == kind) && !all.is_empty() && b.track.data.is_none(), "{} on {planet}: {all:?}", info.name);
            }
            assert_eq!(moved_nodes(&b.track).len(), moved_nodes(&bake(&whole, &game, &mut shelf).unwrap().track).len() + usize::from(info.goes));
            let of = |t: &Track, k: usize| b.things.iter().filter(|&(&id, &of)| of == k && (id.0 as usize) < t.items.len()).count();
            assert_eq!((of(&b.track, 0), of(&b.track, 2)), (0, 0));
            assert!(of(&b.track, 1) > 0 && of(b.to_look_at(), 0) > 0 && of(b.to_look_at(), 0) == of(b.to_look_at(), 2), "{}", info.name);
            // What is looked at stands where it was put.
            let s = Scene::new(b.to_look_at(), &b.path, 0, &game);
            let boxes = s.pieces.iter().filter(|p| b.things.get(&p.mesh) == Some(&0)).filter_map(|p| s.bounds_of(b.to_look_at(), p.mesh)).flat_map(|(l, h)| [l, h]);
            let (low, high) = editor::maths::bounds(boxes).unwrap();
            let off = sub(times(add(low, high), 0.5), b.feet[0]);
            assert!(off[0].hypot(off[1]) < 0.25 * (high[0] - low[0]).max(high[1] - low[1]) + 2.0, "{} on {planet}: {off:?}, {low:?} {high:?}", info.name);
        }
    }
    let stops = |n: Native, planet: u8, many: usize, shelf: &mut Shelf| {
        let r = Recipe { place: place_on(planet), things: (0..many).map(|k| thing(n, k)).collect(), ..whole.clone() };
        bake(&r, &game, shelf).unwrap().problems.iter().any(|p| p.stops)
    };
    let lights = |many: usize, shelf: &mut Shelf| bake(&Recipe { things: (0..many).map(|k| thing(Native::Light, k)).collect(), ..whole.clone() }, &game, shelf).unwrap().problems.len();
    assert_eq!((lights(40, &mut shelf), lights(41, &mut shelf)), (0, 1));
    assert!(!stops(Native::Flame, 4, 50, &mut shelf) && stops(Native::Flame, 4, 51, &mut shelf));
    assert!(!stops(Native::Sign, 1, 30, &mut shelf) && stops(Native::Sign, 1, 31, &mut shelf));
}

/// A new track along each original: it goes where that one's path goes and is as long, the game can take it, the racers have a place
/// to wait, no two of its roads lie in one another (but where Grabvine Gateway's own do), and one flies where one flies there.
#[test]
fn along_the_originals() {
    let Some(game) = game("own-along") else { return };
    // Stretches with a roof, those of them with an echo, and the same without a roof.
    let roofs: [std::sync::atomic::AtomicUsize; 4] = Default::default();
    let one = |n: usize| {
        let mut shelf = Shelf::default();
        let r = Recipe::along(&game, &mut shelf, n, "Along", 0).unwrap();
        assert_eq!(Recipe::of(&r.text()).unwrap(), r, "{n}");
        let b = bake(&r, &game, &mut shelf).unwrap();
        let bad: Vec<_> = b.problems.iter().filter(|p| p.stops || p.text.contains("racers") || n != 13 && p.text.contains("another stretch")).collect();
        assert!(bad.is_empty(), "{n}: {bad:?}");
        assert_eq!(r.sky, n);
        assert_eq!(r.beds().any(|b| b.flies), [19, 20, 21].contains(&n), "{n}");

        // The road doesn't get narrow all at once: pods run into the walls there. (But next to the start or a tube.)
        let tubes: Vec<usize> = r.ways().iter().flatten().filter(|s| r.bed(s).flies).flat_map(|s| [s.from, s.to]).collect();
        for s in r.ways().iter().flatten().filter(|s| ![s.from, s.to].iter().any(|k| tubes.contains(k) || *k == 0 || *k + 1 == r.points.len())) {
            let [a, b] = [s.from, s.to].map(|k| r.point(k).unwrap());
            let long = length(sub(b.at, a.at));
            assert!((a.width - b.width).abs() <= 0.3 * long + 2.0, "{n}, {}: {} to {} on {long}", s.of, a.width, b.width);
        }

        let new: Vec<V3> = r.ways()[0].iter().flat_map(|s| (0..20).map(|i| along(&b.path, s.from, s.to, i as f32 / 20.0)).collect::<Vec<_>>()).collect();
        let (_, path) = game.original(n).unwrap();
        let (mut old, mut k) = (vec![], 0);
        loop {
            let next = path.points[k].next[0] as usize;
            old.extend((0..20).map(|i| along(&path, k, next, i as f32 / 20.0)));
            k = next;
            if k == 0 {
                break;
            }
        }
        let long = |way: &[V3]| (0..way.len()).map(|i| length(sub(way[(i + 1) % way.len()], way[i]))).sum::<f32>();
        // What it looks like: most of the original's road has the texture that is there.
        assert!(r.beds().any(|b| b.coats.iter().any(Option::is_some)) && r.named().all(|c| c.track == n), "{n}");
        // Light and fog: with a tunnel's of its own in most tunnels, and echo there.
        let echoes = |b: &editor::recipe::Bed| b.air.as_ref().or(r.air.as_ref()).is_some_and(|a| a.echo);
        roofs[0].fetch_add(r.beds().filter(|b| b.roof > 0.0).count(), std::sync::atomic::Ordering::Relaxed);
        roofs[1].fetch_add(r.beds().filter(|b| b.roof > 0.0 && echoes(b)).count(), std::sync::atomic::Ordering::Relaxed);
        roofs[2].fetch_add(r.beds().filter(|b| b.roof == 0.0).count(), std::sync::atomic::Ordering::Relaxed);
        roofs[3].fetch_add(r.beds().filter(|b| b.roof == 0.0 && echoes(b)).count(), std::sync::atomic::Ordering::Relaxed);
        // (None where the original's road is of single plates, as on Ord Ibanna, or one flies: there is nothing to compare it with.)
        let tints: Vec<[f32; 3]> = r.beds().filter_map(|b| b.tint).collect();
        assert!(2 * tints.len() > r.beds().count() && tints.iter().flatten().all(|v| (0.1..=3.0).contains(v)), "{n}: {}", tints.len());
        // With its things: none has a problem, the road is the same, and there is room left.
        let with = r.clone().with_scenery(&game, &mut shelf, n).unwrap();
        // (One may see less far.)
        let [a, b] = [&with, &r].map(|r| {
            let mut r = Recipe { things: vec![], air: None, ..r.clone() };
            r.each_bed(|b| b.air = None);
            r
        });
        assert_eq!(a, b);
        let c = bake(&with, &game, &mut shelf).unwrap();
        assert!(!with.things.is_empty() && !c.problems.iter().any(|p| p.stops || p.thing.is_some()), "{n}: {:?}", c.problems);
        assert!(c.gauges.iter().all(|g| g.used <= 0.9 * g.room), "{n}: {:?}", c.gauges);

        assert!((long(&new) / long(&old) - 1.0).abs() < 0.02, "{n}: {} instead of {}", long(&new), long(&old));
        let mut off: Vec<f32> = old.iter().map(|p| new.iter().map(|q| length(sub(*p, *q))).fold(f32::MAX, f32::min)).collect();
        off.sort_by(f32::total_cmp);
        // (To the middle of the road, where the path keeps to one side.)
        assert!(off[off.len() / 2] < 40.0 && off[off.len() * 9 / 10] < 120.0, "{n}: {} {}", off[off.len() / 2], off[off.len() * 9 / 10]);
        r.sides.len()
    };
    let one = &one;
    let sides: usize = std::thread::scope(|s| (0..5).map(|p| s.spawn(move || (p..25).step_by(5).map(one).sum::<usize>())).collect::<Vec<_>>().into_iter().map(|t| t.join().unwrap()).sum());
    println!("{sides} side roads in all");
    assert!(sides > 40);
    // There is an echo in tunnels above all.
    let [roofed, echo, open, echo_too] = roofs.map(|r| r.into_inner() as f32);
    assert!(roofed > 500.0 && echo / roofed > 3.0 * echo_too / open, "{echo} of {roofed} and {echo_too} of {open}");
}

/// Across the road of a track along an original's way the ground is of the kinds it is of there: what makes a pod faster or slower is
/// more often at the same places with the strips than without.
#[test]
fn along_the_originals_across_the_road() {
    let Some(game) = game("own-across") else { return };
    // Fast, slow, slower, slippery, water, rough, swamp, soft.
    const FELT: u32 = 1 << 2 | 1 << 3 | 1 << 4 | 1 << 5 | 1 << 8 | 1 << 9 | 1 << 10 | 1 << 15;
    let one = |n: usize| {
        let mut shelf = Shelf::default();
        let with = Recipe::along(&game, &mut shelf, n, "Across", 0).unwrap();
        let mut without = with.clone();
        without.each_bed(|b| b.strips.clear());
        let (track, path) = game.original(n).unwrap();
        let there = Scene::new(&track, &path, game.places[n].course, &game);
        let kinds = |t: &Track, s: &Scene, p: V3| {
            let near = through(s, p).into_iter().filter(|h| (h.0 - p[2]).abs() < 30.0).max_by(|a, b| a.0.total_cmp(&b.0))?;
            Some(t.mesh(s.pieces[near.2 as usize].mesh)?.surface.and_then(|r| t.surface(r)).map_or(0, |r| r.kinds()) & FELT)
        };
        let [a, b] = [&with, &without].map(|r| {
            let b = bake(r, &game, &mut shelf).unwrap();
            let here = scene(&game, &b);
            let (mut same, mut all) = (0, 0);
            for w in &r.ways()[0] {
                let wide = r.point(w.from).unwrap().width.min(r.point(w.to).unwrap().width);
                for t in [0.2, 0.4, 0.6, 0.8] {
                    let at = along(&b.path, w.from, w.to, t);
                    let right = unit(cross(sub(along(&b.path, w.from, w.to, t + 0.01), at), [0.0, 0.0, 1.0]));
                    for x in [-0.43, -0.25, 0.0, 0.25, 0.43] {
                        let p = add(at, times(right, x * wide));
                        let (Some(new), Some(old)) = (kinds(&b.track, &here, p), kinds(&track, &there, p)) else { continue };
                        (same, all) = (same + (new == old) as usize, all + 1);
                    }
                }
            }
            assert!(all > 200, "{n}: {all}");
            same as f32 / all as f32
        });
        println!("{n}: {:.1} % with strips, {:.1} % without", a * 100.0, b * 100.0);
        (n, a, b)
    };
    let one = &one;
    let all: Vec<_> = std::thread::scope(|s| (0..5).map(|p| s.spawn(move || (p..25).step_by(5).map(one).collect::<Vec<_>>())).collect::<Vec<_>>().into_iter().flat_map(|t| t.join().unwrap()).collect());
    for (n, with, without) in &all {
        assert!(with >= without, "{n}: {with} {without}");
    }
    // (Those with the most of it.)
    for n in [0, 1, 21] {
        let (_, with, without) = all.iter().find(|a| a.0 == n).unwrap();
        assert!(with - without > 0.03, "{n}: {with} {without}");
    }
}

/// The editor says where a road gets narrow all at once: not where it does so little by little, nor where it gets wide.
#[test]
fn narrow_all_at_once() {
    let Some(game) = game("own-funnel") else { return };
    let mut shelf = Shelf::default();
    for (widths, said) in [([240.0, 80.0, 240.0], true), ([240.0, 200.0, 240.0], false), ([80.0, 240.0, 240.0], false)] {
        let mut r = round(&game, &mut shelf, 0);
        // (Two points 300 apart on the long straight.)
        r.points[1].at = [0.0, 1180.0, 0.0];
        (0..3).for_each(|i| r.points[i].width = if i == 0 { 240.0 } else { widths[i - 1] });
        r.points[3].width = widths[2];
        let b = bake(&r, &game, &mut shelf).unwrap();
        let at: Vec<_> = b.problems.iter().filter(|p| p.text.contains("narrow all at once")).map(|p| p.at).collect();
        assert_eq!(at, if said { vec![Some(1)] } else { vec![] }, "{widths:?}");
    }
}

/// Some things of the originals have a material without a picture (the number 0xFFFFFF for its texture): they are no textures of one's
/// own, and a track with them can be saved.
#[test]
fn things_without_a_picture() {
    let Some(mut game) = game("no-picture") else { return };
    let mut shelf = Shelf::default();
    let r = Recipe::along(&game, &mut shelf, 7, "None", 0).unwrap().with_scenery(&game, &mut shelf, 7).unwrap();
    let mut own = Own::new(&game, &mut shelf, 0, 0).unwrap();
    own.doc.now = r;
    own.again(&game, &mut shelf).unwrap();
    let none = |t: &Track| t.reached().into_iter().filter_map(|id| t.texture(id)).filter(|t| t.index == editor::game::NO_TEXTURE).count();
    assert!(none(&own.baked.track) > 0, "none of these things is one of those");
    assert_eq!(own.save(&mut game, &mut shelf).unwrap(), Saved::InGame);
    assert!(!game.custom.join("textures").exists());
}

/// A side road that goes down and runs right under the round is a road of its own there: ground at both heights, all along.
#[test]
fn a_side_road_under_the_round() {
    let Some(game) = game("own-under") else { return };
    let mut shelf = Shelf::default();
    let mut r = round(&game, &mut shelf, 0);
    let first = r.branch(6).unwrap();
    let to = r.sides[0].to;
    let points: Vec<_> = (7..to).map(|k| r.points[k].clone()).collect();
    assert_eq!(points.len(), r.sides[0].points.len());
    for (p, q) in r.sides[0].points.iter_mut().zip(points) {
        *p = q;
        p.at[2] -= 130.0;
        p.width *= 0.7;
    }
    let b = bake(&r, &game, &mut shelf).unwrap();
    let s = scene(&game, &b);
    let way = &r.ways()[1];
    let mut looked = 0;
    // (Not the ways down and up, which go through the round's road.)
    for part in &way[1..way.len() - 1] {
        for i in 0..20 {
            let p = along(&b.path, part.from, part.to, i as f32 / 20.0);
            let ground: Vec<f32> = through(&s, p).into_iter().map(|h| h.0 - (p[2] - ABOVE)).collect();
            assert!(ground.iter().any(|h| h.abs() < 3.0) && ground.iter().any(|h| (h - 130.0).abs() < 25.0), "{part:?} {i}: {ground:?}");
            looked += 1;
        }
    }
    assert!(looked >= 40 && first == r.points.len());
}
