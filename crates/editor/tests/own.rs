//! Tracks of one's own: the shape that is made of a recipe, and its files. Skipped, loudly, without the folder `assets/`. What they
//! write goes to `target/`.

use std::path::{Path, PathBuf};

use assets::track::{Layout, Track};
use editor::bake::{bake, weight, Baked, Shelf, ROOM};
use editor::game::Game;
use editor::maths::{add, cross, dot, sub, times, unit, V3};
use editor::own::{self, Own, Saved};
use editor::recipe::{Recipe, Stretch, ABOVE};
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
    assert!(has(&said(&|r| r.points.iter_mut().for_each(|p| p.ground = 1 << 13)), "lava", true));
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
    b.doc.change("lava", |r| Ok(r.points.iter_mut().for_each(|p| p.ground = 1 << 13))).unwrap();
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
