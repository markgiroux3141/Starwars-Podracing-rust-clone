//! Changed tracks in races: what is changed is seen, and a pod runs into it. Skipped, loudly, without the folder `assets/`. What they
//! write goes to `target/` and, to look at, to `dumps/editor/`. Best with `--release`.

mod moving;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use assets::track::{Id, Item};
use editor::change::{self, Move, State};
use editor::document::{Document, Saved};
use editor::bake::Shelf;
use editor::game::Game;
use editor::native::Native;
use editor::maths::{add, cross, dot, length, placed, sub, times, unit, V3};
use editor::recipe::{About, Event, Happens, Air, Knot, Motion, Named, Recipe, Source, Strip, Thing};
use editor::own::{Own, Saved as Kept};
use editor::scene::{solid_triangles, Scene, What};
use runtime::{Machine, Pad};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The track in this place, changed and saved to a folder of its own.
fn saved(name: &str, place: usize, change: impl FnOnce(&Game, &Scene, &mut State)) -> Option<PathBuf> {
    let assets = root().join("assets");
    if !assets::folder::is_there(&assets).unwrap_or(false) {
        eprintln!("SKIPPED: no assets/ (run `cargo xtask extract`)");
        return None;
    }
    let custom = root().join("target/test-editor").join(name);
    let _ = std::fs::remove_dir_all(&custom);
    std::fs::create_dir_all(&custom).unwrap();
    let mut game = Game::open(&assets, &custom).unwrap();
    let mut d = Document::open(&game, place).unwrap();
    let scene = Scene::new(&d.now.track, &d.now.spline, game.places[place].course, &game);
    d.change("change", |s| {
        change(&game, &scene, s);
        Ok(())
    })
    .unwrap();
    d.save(&mut game).unwrap();
    Some(custom)
}

/// What became of the player's pod, looked at every tenth of a second.
struct Drive {
    places: Vec<V3>,
    ground: Vec<u32>,
    picture: Vec<u8>,
}

/// From the line on, straight ahead with all there is, for so many seconds of the console's.
fn drive(custom: &Path, place: usize, name: &str, seconds: u32) -> Drive {
    drive_in_lap(custom, place, name, seconds, 1)
}

/// The same as if it were this lap (that only the game's count says).
fn drive_in_lap(custom: &Path, place: usize, name: &str, seconds: u32, lap: u32) -> Drive {
    let machine: Arc<Machine> = racer::machine(assets::folder::cartridge(&root().join("assets"), Some(custom)).unwrap().into(), None);
    racer::race::to_the_line(&machine, place).unwrap();
    machine.look(|_, d| d.pif.pads[0] = Some(Pad { buttons: 0x8000, across: 0, up: 0 }));
    let painter = Arc::new(Mutex::new(gfx::Painter::default()));
    racer::draw(&machine, Some(&painter));
    machine.run(8).unwrap();
    let picture = racer::screen(&machine, &painter).expect("a picture");
    let file = root().join("dumps/editor").join(format!("{name}.png"));
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(file, gfx::png::encode(picture.width, picture.height, &picture.rgb)).unwrap();
    racer::draw(&machine, None);
    machine.look(|r, _| {
        let mut m = r.mem();
        let first = m.read_u32(0x800A_1FF0);
        let pod = (0..12).map(|k| first + 0x1EE8 * k).find(|&p| m.read_u32(p + 0x60) & 0x20 != 0).expect("the player's pod");
        let seat = m.read_u32(pod + 0x1E70);
        assert_eq!(m.read_u32(seat + 0x78), 0);
        m.write_u32(seat + 0x78, lap - 1);
    });
    let mut out = Drive { places: vec![], ground: vec![], picture: picture.rgb };
    for _ in 0..seconds * 10 {
        machine.run(6).unwrap();
        machine.look(|r, _| {
            let m = r.mem();
            let first = m.read_u32(0x800A_1FF0);
            // (The pod with the bit that says a player steers it.)
            let pod = (0..12).map(|k| first + 0x1EE8 * k).find(|&p| m.read_u32(p + 0x60) & 0x20 != 0).expect("the player's pod");
            out.places.push([0x50, 0x54, 0x58].map(|at| m.read_f32(pod + at)));
            out.ground.push(m.read_u32(pod + 0x64));
        });
    }
    out
}

/// How far from `p` along `way` a line meets the front of a face.
fn meets(p: V3, way: V3, [a, b, c]: &[V3; 3]) -> Option<f32> {
    let n = cross(sub(*b, *a), sub(*c, *a));
    let t = dot(sub(*a, p), n) / dot(way, n);
    let at = add(p, times(way, t));
    let within = |a: &V3, b: &V3| dot(cross(sub(*b, *a), sub(at, *a)), n) >= 0.0;
    (dot(way, n) < 0.0 && t > 0.0 && within(a, b) && within(b, c) && within(c, a)).then_some(t)
}

/// A copy of a thing, put across the way the pod took on the unchanged track: it is there in the picture, and the pod runs into it: it
/// slides along its front, but is never behind that.
#[test]
fn a_rock_in_the_way() {
    let Some(custom) = saved("plain", 0, |_, _, _| {}) else { return };
    let plain = drive(&custom, 0, "plain", 8);
    let start = plain.places[0];
    let gone = |p: V3| length(sub(p, start));
    // (Before it comes to the first bend.)
    const FAR: f32 = 300.0;
    let to = *plain.places.iter().find(|&&p| gone(p) > FAR).expect("the pod drives");
    let way = unit(sub(to, start));
    let farthest = |d: &Drive| d.places.iter().map(|&p| dot(sub(p, start), way)).fold(f32::MIN, f32::max);

    let side = [-way[1], way[0], 0.0];
    let mut thing: Vec<[V3; 3]> = vec![];
    let custom = saved("rock", 0, |_, scene, s| {
        // A thing that is seen and solid, 160 wide, its foot in the ground there: the first that has no gap where the pod comes, so
        // that lines beside each other and at different heights all meet a face of it that looks at them. (Many pieces are only
        // sheets, or stand on legs.)
        let (_, z) = scene.under([to[0], to[1], to[2] + 50.0], &[]).expect("ground on the straight");
        let put = |id: Id| {
            let (low, high) = scene.bounds_of(&s.track, id)?;
            let (foot, size) = ([(low[0] + high[0]) / 2.0, (low[1] + high[1]) / 2.0, low[2]], 160.0 / (high[0] - low[0]).min(high[1] - low[1]));
            let by = Move { about: foot, shift: sub([to[0], to[1], z - 5.0], foot), turn: 0.0, size };
            let pose = scene.piece(id)?.pose;
            let faces: Vec<[V3; 3]> = solid_triangles(s.track.mesh(id)?).iter().map(|f| f.map(|p| by.place(placed(&pose, p)))).collect();
            let closed = [-15.0, -8.0, 0.0, 8.0, 15.0].iter().all(|&a| [2.0, 6.0, 12.0, 20.0].iter().all(|&up| {
                let from = add([start[0], start[1], z + up], times(side, a));
                faces.iter().any(|f| meets(from, way, f).is_some())
            }));
            (closed && (high[2] - low[2]) * size > 60.0 && size.is_finite()).then_some(by)
        };
        let both = |p: &&editor::scene::Piece| p.solid && !p.backdrop && s.track.mesh(p.mesh).is_some_and(|m| m.points.is_some() && m.seen.is_some());
        let (rock, by) = scene.pieces.iter().filter(both).find_map(|p| Some((p.mesh, put(p.mesh)?))).expect("a thing without gaps");
        let new = change::copied(s, &[What::Piece(rock)]).unwrap();
        change::moved(s, &new, &by).unwrap();
        change::belongs(s, &new, scene.zones_at(&s.track, add(to, [0.0, 0.0, 10.0]), &[]).unwrap()).unwrap();
        let What::Piece(id) = new[0] else { unreachable!() };
        thing = solid_triangles(s.track.mesh(id).unwrap());
        println!("the thing: {rock:?}, {} times as large, at {to:?}", by.size);
    })
    .unwrap();
    let rock = drive(&custom, 0, "rock", 8);
    let differ = rock.picture.iter().zip(&plain.picture).filter(|(a, b)| a != b).count();
    println!("with the thing the pod comes {:.0} far, without {:.0}; {differ} of {} bytes of the picture differ", farthest(&rock), farthest(&plain), plain.picture.len());
    assert!(differ > plain.picture.len() / 50, "{differ}");
    // How far the pod still has to the front of the thing at each moment (less than 0: behind it); None beside it.
    let left = |d: &Drive| -> Vec<f32> {
        let one = |&p: &V3| {
            let gone = dot(sub(p, start), way);
            let front = thing.iter().filter_map(|f| meets(sub(p, times(way, gone)), way, f)).reduce(f32::min)?;
            Some(front - gone)
        };
        d.places.iter().filter_map(one).collect()
    };
    let least = |d: &Drive| left(d).into_iter().fold(f32::MAX, f32::min);
    println!("the least from its front: {:.1}, on the unchanged track {:.1}", least(&rock), least(&plain));
    assert!((0.0..15.0).contains(&least(&rock)), "{:?}", left(&rock));
    assert!(least(&plain) < -100.0, "without it the pod doesn't come there");
    assert!(farthest(&rock) < farthest(&plain) - 200.0);
}

/// Ground made into lava, and back to the original: the pod notices the first and not the second.
#[test]
fn lava() {
    const LAVA: u32 = 1 << 18;
    let Some(custom) = saved("lava", 0, |_, scene, s| {
        let near: Vec<What> = (scene.pieces.iter().filter(|p| p.solid && !p.backdrop && s.track.mesh(p.mesh).is_some_and(|m| m.points.is_some())))
            .map(|p| What::Piece(p.mesh))
            .collect();
        change::ground(s, &near, 13, true).unwrap();
    }) else { return };
    let burns = drive(&custom, 0, "lava", 6);
    assert!(burns.ground.iter().filter(|g| *g & LAVA != 0).count() > 20, "{:x?}", burns.ground);

    let mut game = Game::open(&root().join("assets"), &custom).unwrap();
    let mut d = Document::open(&game, 0).unwrap();
    d.to_original(&game).unwrap();
    assert_eq!(d.save(&mut game).unwrap(), Saved::Original);
    let (own, none) = (assets::folder::cartridge(&game.assets, Some(&custom)).unwrap(), assets::folder::cartridge(&game.assets, None).unwrap());
    assert!(own == none, "the game gets something else than the original");
    let cold = drive(&custom, 0, "back", 6);
    assert!(cold.ground.iter().all(|g| g & LAVA == 0));
}

/// All sorts of changes at once: the game goes on, and all twelve pods race.
fn all_sorts(place: usize) {
    let name = format!("sorts{place}");
    let Some(custom) = saved(&name, place, |game, scene, s| {
        // (Every tenth of the pieces each, none of them twice.)
        let part = |k: usize| scene.pieces.iter().filter(|p| !p.backdrop).skip(k).step_by(10).map(|p| What::Piece(p.mesh)).collect::<Vec<_>>();
        let looks = game.looks(&[(place + 3) % 25]);
        for (k, w) in part(0).chunks(4).enumerate() {
            // (Pieces that are only solid have none.)
            let _ = change::texture(s, w, &looks[k % looks.len()]);
        }
        let new = change::copied(s, &part(1)).unwrap();
        change::moved(s, &new, &Move { size: 0.8, turn: 1.0, ..Move::by([10.0, 20.0, 5.0]) }).unwrap();
        let small: Vec<What> = part(2).into_iter().filter(|w| matches!(w, What::Piece(id) if s.track.mesh(*id).unwrap().points.is_none())).collect();
        change::deleted(s, &small).unwrap();
        for w in part(3) {
            let What::Piece(id) = w else { unreachable!() };
            let at = scene.bounds_of(&s.track, id).unwrap().1;
            change::belongs(s, &[w], scene.zones_at(&s.track, at, &[]).unwrap_or([!0xFF; 2])).unwrap();
        }
        let _ = change::ground(s, &part(4), 5, true);
        for (t, _) in change::triggers(&s.track).into_iter().take(5) {
            if let Ok(new) = change::copied(s, &[What::Trigger(t)]) {
                change::moved(s, &new, &Move::by([0.0, 0.0, 10.0])).unwrap();
            }
        }
        let far = s.spline.points.len() / 2;
        change::moved(s, &[What::Point(far)], &Move::by([15.0, 0.0, 0.0])).unwrap();
    }) else { return };
    let d = drive(&custom, place, &name, 25);
    let gone = d.places.iter().map(|&p| length(sub(p, d.places[0]))).fold(0.0, f32::max);
    println!("{name}: the pod came {gone:.0} away from its place");
    assert!(gone > 200.0);
}

#[test]
fn all_sorts_boonta() {
    all_sorts(0);
}

#[test]
fn all_sorts_aquilaris() {
    all_sorts(6);
}

#[test]
fn all_sorts_mines() {
    all_sorts(17);
}

/// A new track, as "+ New track" makes it, saved and raced: all twelve pods go round it once (the player's steered by the computer
/// too), and the game draws and holds no more than the editor says it has room for.
#[test]
fn an_own_track() {
    goes_round("own-raced", |_| {});
}

/// The same with two side roads: there and beside them on the round some pods come by.
#[test]
fn a_track_with_side_roads() {
    goes_round("own-forks", |r| {
        r.branch(3).unwrap();
        r.branch(8).unwrap();
    });
}

/// The same with scenery of six planets and a model from Blender beside the road: solid, and the pods still get round.
#[test]
fn a_track_with_scenery() {
    let mut shelf = Shelf::default();
    let assets = root().join("assets");
    if !assets::folder::is_there(&assets).unwrap_or(false) {
        eprintln!("SKIPPED: no assets/ (run `cargo xtask extract`)");
        return;
    }
    let game = Game::open(&assets, &root().join("target/no-changes")).unwrap();
    let tracks = [0, 5, 9, 13, 17, 22];
    let all = tracks.map(|t| shelf.props(&game, t).unwrap());
    goes_round("own-things", |r| {
        for k in 0..30 {
            let p = &all[k % 6].iter().filter(|p| (60.0..=300.0).contains(&p.wide()) && p.faces > 10).nth(k / 6).unwrap();
            let q = &r.points[k % r.points.len()];
            let next = &r.points[(k + 1) % r.points.len()];
            // (Beside the road on both sides, clear of its bank.)
            let way = unit(sub(next.at, q.at));
            let off = q.width / 2.0 + 60.0 + p.wide() * 0.75;
            let side = if k % 2 == 0 { off } else { -off };
            let half = times(add(q.at, next.at), 0.5);
            let at = [half[0] + way[1] * side, half[1] - way[0] * side];
            r.things.push(Thing { source: p.source.clone(), at, up: p.up.min(0.0), turn: 40.0 * k as f32, size: 1.0, solid: true, happens: None, still: false, motion: None });
        }
        // A model of one's own with pictures of its own: beside the start, and one on the road's edge that pods come close to.
        let own = |at: [f32; 2], size: f32| Thing { source: Source::File("hut.glb".into()), at, up: 0.0, turn: 120.0, size, solid: true, happens: None, still: false, motion: None };
        r.things.extend([own([260.0, 330.0], 3.0), own([-80.0, 480.0], 1.0)]);
    });
}

/// All kinds of ground in strips and patches, a tunnel, light and fog by stretch, a river that runs.
#[test]
fn a_track_with_strips_and_tunnels() {
    goes_round("own-strips", |r| {
        let strip = |across: [f32; 2], along: [f32; 2], bit: u32| Strip { across, along, ground: 1 << bit, coat: Some(Named { runs: [0.0, 0.7], ..r.coats[1] }), bare: false };
        r.points[1].bed.strips = vec![strip([-0.3, 0.3], [0.2, 0.8], 2), strip([-1.0, -0.7], [0.0, 1.0], 13)];
        r.points[2].bed.strips = vec![strip([0.5, 1.0], [0.0, 1.0], 3), strip([-1.0, -0.6], [0.3, 0.9], 5)];
        r.points[3].bed.strips = vec![strip([-0.9, 0.0], [0.25, 0.75], 12), strip([0.6, 1.0], [0.0, 0.5], 14)];
        let dark = Air { fog: Some([20, 15, 10]), far: 1200.0, light: [90, 80, 70], shade: [40; 3], echo: true };
        for (k, roof) in [(6, 90.0), (7, 140.0), (8, 100.0)] {
            r.points[k].bed.roof = roof;
            r.points[k].bed.air = Some(dark.clone());
        }
        r.points[11].bed.ground = 1 << 8 | 1 << 16 | 1 << 29;
        // Shallow water, and a grate.
        r.points[5].bed.strips = vec![Strip { coat: Some(Named::new(13, 1328)), ..strip([-1.0, 0.4], [0.0, 1.0], 12) }];
        r.points[12].bed.strips = vec![Strip { coat: Some(Named::new(10, 991)), bare: true, ..strip([-0.5, 0.5], [0.0, 1.0], 16) }];
        // Something falls there, and something that bursts stands on the seam of two pieces of the road.
        (9..12).for_each(|k| r.points[k].bed.falls = true);
        for (k, x) in [(4, 0.0), (9, 30.0), (10, -40.0)] {
            let at = r.points[k].at;
            r.things.push(Thing { source: Source::File("hut.glb".into()), at: [at[0] + x, at[1]], up: 0.0, turn: 30.0, size: 0.7, solid: true, happens: Some(Happens::new(Event::Bursts)), still: false, motion: None });
        }
    });
}

/// Bit 25 of a pod's `+0x60`: it flies without weight.
const FLIES: u32 = 1 << 25;

/// Every pod flies in a tube, is down at its bottom, and drives behind it.
fn through_a_tube(name: &str, shape: impl Fn(&mut Recipe), deep: f32) {
    let (mut flew, mut low, mut landed) = ([false; 12], [f32::MAX; 12], [false; 12]);
    round_and_seen(name, shape, |pods| {
        for (k, (bits, at, _)) in pods.iter().enumerate() {
            let flies = bits & FLIES != 0;
            landed[k] |= flew[k] && !flies && bits & 0x5000 == 0;
            flew[k] |= flies;
            low[k] = low[k].min(at[2]);
        }
    });
    println!("{flew:?} {landed:?} {low:.0?}");
    if low != [f32::MAX; 12] {
        assert!(flew.iter().chain(&landed).all(|&f| f) && low.iter().all(|&z| z < deep), "flew {flew:?}, landed {landed:?}, down to {low:?}");
    }
}

fn flying(r: &mut Recipe, points: std::ops::RangeInclusive<usize>) {
    points.for_each(|k| (r.points[k].bed.roof, r.points[k].bed.flies) = (110.0, true));
}

#[test]
fn a_tube_that_dives() {
    through_a_tube("own-tube", |r| {
        [(5, 80.0), (6, -800.0), (7, -850.0), (8, 0.0), (9, 0.0), (10, 0.0)].iter().for_each(|&(k, z)| r.points[k].at[2] = z);
        flying(r, 4..=8);
    }, -700.0);
}

#[test]
fn a_tube_straight_down() {
    through_a_tube("own-tube-down", |r| {
        r.insert(6).unwrap();
        (r.points[6].at, r.points[7].at) = ([2240.0, 1880.0, -300.0], [2240.0, 1880.0, -900.0]);
        [(5, 80.0), (8, -1300.0), (9, 0.0), (10, 0.0), (11, 0.0)].iter().for_each(|&(k, z)| r.points[k].at[2] = z);
        r.points[8].at[1] = 1000.0;
        flying(r, 4..=9);
    }, -1150.0);
}

/// The player's pod in a straight tube: it flies there, the stick brings it higher and lower, and it drives on the road again behind
/// it. (Landing with the stick pulled it would glide on and on over a level floor: there is a sill.)
fn the_player_flies(name: &str, stick: i8) {
    let shape = |r: &mut Recipe| {
        let way = [(0.0, 700.0), (0.0, 1480.0), (0.0, 2300.0), (0.0, 3100.0), (0.0, 3900.0), (0.0, 4700.0), (700.0, 5300.0), (1700.0, 5000.0), (2300.0, 3800.0), (2300.0, 2200.0), (2200.0, 600.0)];
        for (p, at) in r.points[1..].iter_mut().zip(way) {
            (p.at, p.width, p.lean) = ([at.0, at.1, 0.0], 220.0, 0.0);
        }
        flying(r, 1..=3);
    };
    let Some((custom, _)) = own_track(name, 0, shape) else { return };
    let machine: Arc<Machine> = racer::machine(assets::folder::cartridge(&root().join("assets"), Some(&custom)).unwrap().into(), None);
    racer::race::to_the_line(&machine, 0).unwrap();
    racer::draw(&machine, None);
    /// Bit 26: it glides, from where its weight is back until it is down.
    const GLIDES: u32 = 1 << 26;
    let mut seen: Vec<(u32, V3, V3)> = vec![];
    for _ in 0..200 {
        machine.look(|r, d| {
            let m = r.mem();
            let first = m.read_u32(0x800A_1FF0);
            let pod = (0..12).map(|k| first + 0x1EE8 * k).find(|&p| m.read_u32(p + 0x60) & 0x20 != 0).expect("the player's pod");
            let three = |at: u32| [0, 4, 8].map(|i| m.read_f32(pod + at + i));
            let bits = m.read_u32(pod + 0x60);
            seen.push((bits, three(0x50), three(0x40)));
            d.pif.pads[0] = Some(Pad { buttons: 0x8000, across: 0, up: if bits & FLIES != 0 { stick } else { 0 } });
        });
        machine.run(6).unwrap();
    }
    let first = seen.iter().position(|s| s.0 & FLIES != 0).expect("it flies");
    let last = seen.iter().rposition(|s| s.0 & FLIES != 0).unwrap();
    assert!(seen[first..last].iter().all(|s| s.0 & FLIES != 0), "it lands in between");
    assert!((650.0..900.0).contains(&seen[first].1[1]) && (2400.0..2560.0).contains(&seen[last].1[1]), "it flies from {:?} to {:?}", seen[first].1, seen[last].1);
    let high = seen[(first + last) / 2].1[2];
    assert!(match stick { 0 => (0.0..16.0).contains(&high), 1.. => high < -8.0, _ => high > 25.0 }, "{high} high with the stick at {stick}");
    let glides = seen.iter().rposition(|s| s.0 & GLIDES != 0).unwrap_or(last);
    println!("{high} high, flies up to {:.0?}, glides up to {:.0?}", seen[last].1, seen[glides].1);
    // (The tube ends at 3100.)
    assert!(seen[glides].1[1] < 3200.0, "it still glides at {:?}", seen[glides].1);
    let after: Vec<_> = seen.iter().filter(|s| (3500.0..4600.0).contains(&s.1[1])).collect();
    assert!(after.len() > 5 && after.iter().all(|s| (0.0..14.0).contains(&s.1[2]) && s.2[2] > 0.97), "it isn't on the road: {after:?}");
}

#[test]
fn the_player_flies_ahead() {
    the_player_flies("player-tube", 0);
}

#[test]
fn the_player_flies_low() {
    the_player_flies("player-tube-low", 80);
}

#[test]
fn the_player_flies_high() {
    the_player_flies("player-tube-high", -80);
}

/// The player's pod drives over a patch of lava on a track of one's own: it notices it there and nowhere else.
#[test]
fn a_patch_of_lava() {
    const LAVA: u32 = 1 << 18;
    let assets = root().join("assets");
    if !assets::folder::is_there(&assets).unwrap_or(false) {
        eprintln!("SKIPPED: no assets/ (run `cargo xtask extract`)");
        return;
    }
    let custom = root().join("target/test-editor/own-lava");
    let _ = std::fs::remove_dir_all(&custom);
    std::fs::create_dir_all(&custom).unwrap();
    let (mut game, mut shelf) = (Game::open(&assets, &custom).unwrap(), Shelf::default());
    let mut own = Own::new(&game, &mut shelf, 0, 0).unwrap();
    let coat = own.doc.now.coats[1];
    own.doc.now.points[0].bed.strips = vec![Strip { across: [-1.0, 1.0], along: [0.5, 0.8], ground: 1 << 13, coat: Some(coat), bare: false }];
    assert!(matches!(own.save(&mut game, &mut shelf).unwrap(), Kept::InGame));
    let d = drive(&custom, 0, "own-lava", 6);
    // (The first stretch is straight: 700 ahead. On what ground a pod is it notices a moment later, some 60 at its fastest.)
    let (on, off): (Vec<_>, Vec<_>) = d.places.iter().zip(&d.ground).filter(|p| p.0[1] > -200.0).partition(|p| *p.1 & LAVA != 0);
    println!("lava from {:?} to {:?}", on.first(), on.last());
    assert!(on.len() >= 4 && on.iter().all(|p| (340.0..640.0).contains(&p.0[1])), "{on:?}");
    assert!(off.iter().all(|p| !(420.0..550.0).contains(&p.0[1])), "{off:?}");
}

/// The hut from Blender across the road, on a planet of each kind of trigger: a pod that is fast enough goes through it, and it is gone
/// after that; one that doesn't burst holds the pod.
fn hut_in_the_way(place: usize) {
    let assets = root().join("assets");
    if !assets::folder::is_there(&assets).unwrap_or(false) {
        eprintln!("SKIPPED: no assets/ (run `cargo xtask extract`)");
        return;
    }
    let [through, held] = [true, false].map(|bursts| {
        let name = format!("own-bursts-{place}-{bursts}");
        let custom = root().join("target/test-editor").join(&name);
        let _ = std::fs::remove_dir_all(&custom);
        std::fs::create_dir_all(custom.join("scenery")).unwrap();
        std::fs::copy(root().join("crates/editor/tests/data/hut.glb"), custom.join("scenery/hut.glb")).unwrap();
        let (mut game, mut shelf) = (Game::open(&assets, &custom).unwrap(), Shelf::default());
        let mut own = Own::new(&game, &mut shelf, place, place).unwrap();
        // (Nearly as wide as the road: no way round it. Any wider, it would stand on the walls and pods go under it.)
        own.doc.now.things.push(Thing { source: Source::File("hut.glb".into()), at: [0.0, 520.0], up: 0.0, turn: 0.0, size: 3.0, solid: true, happens: bursts.then(|| Happens::new(Event::Bursts)), still: false, motion: None });
        own.again(&game, &mut shelf).unwrap();
        assert_eq!(own.baked.problems.len(), usize::from(!bursts), "{:?}", own.baked.problems);
        own.save(&mut game, &mut shelf).unwrap();
        let d = drive(&custom, place, &name, 9);
        let far = d.places.iter().map(|p| p[1]).fold(f32::MIN, f32::max);
        println!("{name}: {far:.0} far: {:.0?}", d.places.iter().step_by(4).map(|p| (p[0], p[1])).collect::<Vec<_>>());
        far
    });
    assert!(held < 520.0 && through > 800.0, "{held} {through}");
}

#[test]
fn a_thing_that_bursts_on_tatooine() {
    hut_in_the_way(0);
}

#[test]
fn a_thing_that_bursts_on_ando_prime() {
    hut_in_the_way(2);
}

#[test]
fn a_thing_that_bursts_on_baroonda() {
    hut_in_the_way(12);
}

#[test]
fn a_thing_that_bursts_on_oovo() {
    hut_in_the_way(20);
}

/// As long as the largest originals: a road along the way of the Spice Mine Run (68000 round; read from assets/).
#[test]
fn a_long_track() {
    let assets = root().join("assets");
    if !assets::folder::is_there(&assets).unwrap_or(false) {
        eprintln!("SKIPPED: no assets/ (run `cargo xtask extract`)");
        return;
    }
    let (_, path) = Game::open(&assets, &root().join("target/no-changes")).unwrap().original(17).unwrap();
    goes_round("own-long", |r| {
        let mut way = vec![0usize];
        while let Some(&next) = path.points[*way.last().unwrap()].next.first().filter(|&&n| n != 0) {
            way.push(next.into());
        }
        let usual = r.points[1].clone();
        r.points = way.iter().map(|&k| Knot { at: path.points[k].position, width: 200.0, ..usual.clone() }).collect();
        r.lean_into_bends();
    });
}

/// New tracks along the ways of originals: one flown in part, one of tunnels and side roads, one that comes back beside itself.
fn along_an_original(like: usize) {
    let assets = root().join("assets");
    if !assets::folder::is_there(&assets).unwrap_or(false) {
        eprintln!("SKIPPED: no assets/ (run `cargo xtask extract`)");
        return;
    }
    let game = Game::open(&assets, &root().join("target/no-changes")).unwrap();
    let mut shelf = Shelf::default();
    let made = Recipe::along(&game, &mut shelf, like, "Along", 0).unwrap().with_scenery(&game, &mut shelf, like).unwrap();
    assert!(made.things.len() > 10, "{}", made.things.len());
    goes_round(&format!("own-along-{like}"), |r| *r = made);
}

#[test]
fn along_vengeance() {
    along_an_original(19);
}

#[test]
fn along_sunken_city() {
    along_an_original(7);
}

#[test]
fn along_baroo_coast() {
    along_an_original(12);
}

fn goes_round(name: &str, change: impl FnOnce(&mut Recipe)) {
    round_and_seen(name, change, |_| {});
}

/// The same; `see` gets what the twelve pods are doing in each picture: the bits `+0x60`, where each is, and its own up.
fn round_and_seen(name: &str, change: impl FnOnce(&mut Recipe), mut see: impl FnMut(&[(u32, V3, V3); 12])) {
    let assets = root().join("assets");
    if !assets::folder::is_there(&assets).unwrap_or(false) {
        eprintln!("SKIPPED: no assets/ (run `cargo xtask extract`)");
        return;
    }
    let custom = root().join("target/test-editor").join(name);
    let _ = std::fs::remove_dir_all(&custom);
    std::fs::create_dir_all(&custom).unwrap();
    std::fs::create_dir(custom.join("scenery")).unwrap();
    std::fs::copy(root().join("crates/editor/tests/data/hut.glb"), custom.join("scenery/hut.glb")).unwrap();
    let mut game = Game::open(&assets, &custom).unwrap();
    let mut shelf = Shelf::default();
    let mut own = Own::new(&game, &mut shelf, 0, 0).unwrap();
    change(&mut own.doc.now);
    own.again(&game, &mut shelf).unwrap();
    // (Some originals go down steeply, and a track along one does too.)
    let known = |text: &str| name.starts_with("own-along") && text.starts_with("It is very steep");
    let wrong: Vec<_> = own.baked.problems.iter().filter(|p| p.stops || !known(&p.text)).collect();
    assert!(wrong.is_empty(), "{wrong:?}");
    assert!(matches!(own.save(&mut game, &mut shelf).unwrap(), Kept::InGame));
    let gauge = |name: &str| own.baked.gauges.iter().find(|g| g.name == name).unwrap_or_else(|| panic!("no {name}"));

    let machine: Arc<Machine> = racer::machine(assets::folder::cartridge(&assets, Some(&custom)).unwrap().into(), None);
    racer::race::to_the_line(&machine, 0).unwrap();
    racer::draw(&machine, None);
    let free = machine.look(|r, _| {
        let mut m = r.mem();
        let first = m.read_u32(0x800A_1FF0);
        for p in (0..12).map(|k| first + 0x1EE8 * k) {
            // (A pod with the bit 0x20 is steered by a player, one with 0x80 by the computer.)
            let bits = m.read_u32(p + 0x60);
            if bits & 0x20 != 0 {
                m.write_u32(p + 0x60, bits & !0x20 | 0x80);
            }
        }
        let level = m.read_u32(0x800A_2868);
        i64::from(m.read_u32(0x800D_9DBC)) - i64::from(m.read_u32(0x800D_9DD8 + 4 * level))
    });
    assert!(free > 0x40000, "only {free} bytes are left");

    // How many laps each has, and how far round it is.
    let round = || {
        machine.look(|r, _| {
            let m = r.mem();
            let seats = m.read_u32(0x8011_B1B8);
            (0..12).map(|k| seats + 0x88 * k).map(|s| (m.read_u32(s + 0x78), m.read_f32(m.read_u32(s + 0x84) + 0xE0))).collect::<Vec<_>>()
        })
    };
    let (mut most, mut pictures) = (0, 0);
    let longest = 60 + (own.baked.lap / 350.0) as usize;
    let mut passed = vec![false; own.doc.now.count()];
    while round().iter().any(|r| r.0 == 0) {
        assert!(pictures < longest * 60, "not all are round after {longest} seconds: {:?}", round());
        machine.run(1).unwrap();
        pictures += 1;
        machine.look(|r, _| {
            let m = r.mem();
            let seats = m.read_u32(0x8011_B1B8);
            // (The point each pod is on its way to.)
            (0..12).for_each(|k| passed[m.read_u32(m.read_u32(seats + 0x88 * k + 0x84) + 0xBC) as usize] = true);
            let first = m.read_u32(0x800A_1FF0);
            see(&std::array::from_fn(|k| {
                let p = first + 0x1EE8 * k as u32;
                let three = |at: u32| [0, 4, 8].map(|i| m.read_f32(p + at + i));
                (m.read_u32(p + 0x60), three(0x50), three(0x40))
            }));
        });
        most = most.max(machine.look(|r, _| (r.mem().read_u32(0x8012_17B0) - r.mem().read_u32(0x8012_17B4)) / 8));
    }
    assert!(passed.iter().all(|&p| p), "no pod came to some points: {passed:?}");
    println!("all round after {} s; {free} bytes free; at most {most} commands in a picture", pictures / 60);
    // What the editor counts for the track, and what it keeps for the pods and all else.
    let picture = gauge("Picture");
    println!("{} of them reckoned for the track", picture.used);
    assert!(most as f32 - picture.used <= 10_000.0 - picture.room, "{most} commands");
}

/// What the game makes of things that move: those of the originals, turned and resized, and some that move in a way of one's own.
/// Each node is at every moment where the test's own reckoning has it for the time the game has reached.
#[test]
fn things_that_move() {
    let assets = root().join("assets");
    if !assets::folder::is_there(&assets).unwrap_or(false) {
        eprintln!("SKIPPED: no assets/ (run `cargo xtask extract`)");
        return;
    }
    let custom = root().join("target/test-editor/own-moving");
    let _ = std::fs::remove_dir_all(&custom);
    std::fs::create_dir_all(custom.join("scenery")).unwrap();
    std::fs::copy(root().join("crates/editor/tests/data/hut.glb"), custom.join("scenery/hut.glb")).unwrap();
    let (mut game, mut shelf) = (Game::open(&assets, &custom).unwrap(), Shelf::default());
    let mut own = Own::new(&game, &mut shelf, 0, 0).unwrap();
    // (Two from each planet's track, off the road.)
    for (k, n) in [1, 4, 7, 9, 11, 13, 17, 20, 23].into_iter().enumerate() {
        let all = shelf.props(&game, n).unwrap();
        for (j, p) in all.iter().filter(|p| p.moves() && p.wide() < 500.0).take(2).enumerate() {
            let at = [-900.0 + 450.0 * j as f32, 300.0 * k as f32 - 900.0];
            own.doc.now.things.push(Thing { source: p.source.clone(), at, up: 0.0, turn: 50.0 * k as f32, size: 0.8, solid: true, happens: None, still: false, motion: None });
        }
    }
    let moves = [(90.0, About::Across, [0.0; 3]), (-300.0, About::Upright, [0.0; 3]), (20.0, About::Ahead, [0.0, 90.0, 40.0])];
    for (k, (turns, about, goes)) in moves.into_iter().enumerate() {
        let motion = Some(Motion { turns, about, goes, seconds: 3.0 });
        own.doc.now.things.push(Thing { source: Source::File("hut.glb".into()), at: [-1500.0, 300.0 * k as f32], up: 0.0, turn: 30.0, size: 1.0, solid: true, happens: None, still: false, motion });
    }
    own.again(&game, &mut shelf).unwrap();
    assert!(!own.baked.problems.iter().any(|p| p.stops), "{:?}", own.baked.problems);
    assert!(matches!(own.save(&mut game, &mut shelf).unwrap(), Kept::InGame));
    // As it was written, with its animations in the order the game starts them.
    let (track, _) = game.track(0).unwrap();
    let anims: Vec<_> = track.anims.iter().flatten().filter_map(|&a| if let Item::Anim(a) = track.item(a) { Some(a.clone()) } else { None }).collect();
    let machine: Arc<Machine> = racer::machine(assets::folder::cartridge(&assets, Some(&custom)).unwrap().into(), None);
    racer::race::to_the_line(&machine, 0).unwrap();
    racer::draw(&machine, None);
    // The game's list of all that is animated, and in it those of the track: their numbers of keys and the times are the same.
    let ours: Vec<u32> = machine.look(|r, _| {
        let m = r.mem();
        let all: Vec<u32> = (0..m.read_u32(0x8009_A2A0)).map(|k| m.read_u32(0x800A_F4C0 + 4 * k)).collect();
        let same = |o: u32, a: &assets::track::Anim| m.read_u32(o + 0x104) == a.times.len() as u32 && a.times.iter().enumerate().all(|(k, t)| m.read_f32(m.read_u32(o + 0x11C) + 4 * k as u32) == *t);
        let first = all.windows(anims.len()).position(|w| w.iter().zip(&anims).all(|(&o, a)| same(o, a))).expect("the track's animations run");
        all[first..first + anims.len()].to_vec()
    });
    let limits = machine.look(|r, _| [0x800A_8810, 0x800A_DCF8].map(|at| r.mem().read_f32(at)));
    assert_eq!(limits, [moving::UPRIGHT, moving::TURNED]);
    let nodes: Vec<(Id, Vec<usize>)> = editor::moving::moved_nodes(&track).into_keys().map(|n| (n, (0..anims.len()).filter(|&k| anims[k].target.is_some_and(|t| t.item == n)).collect())).collect();
    let (mut looked, mut most, mut began) = (0, vec![0.0f32; nodes.len()], vec![None; nodes.len()]);
    for _ in 0..120 {
        machine.run(5).unwrap();
        machine.look(|r, _| {
            let m = r.mem();
            for (k, (node, its)) in nodes.iter().enumerate() {
                let assets::track::Shape::Pivoted(rest, _) = &track.node(*node).unwrap().shape else { panic!("{node:?}") };
                let now: Vec<Vec<f32>> = its.iter().map(|&a| moving::values(&anims[a], m.read_f32(ours[a] + 0x114))).collect();
                let want = moving::posed(*rest, &now);
                let there = m.read_u32(ours[its[0]] + 0x124);
                let got = std::array::from_fn(|j| m.read_f32(there + 0x1C + 4 * j as u32));
                let off = moving::apart(&want, &got, 100.0);
                assert!(off < 0.6, "{node:?}, {its:?}: {got:?} is off by {off} from {want:?}");
                most[k] = moving::apart(&got, began[k].get_or_insert(got), 100.0).max(most[k]);
                looked += 1;
            }
        });
    }
    // (One moves only the place the flight before the race looks at, and that is over.)
    let still = most.iter().filter(|&&m| m < 0.5).count();
    println!("{} nodes looked at {looked} times; {still} stood still", nodes.len());
    assert!(nodes.len() > 20 && still <= 3, "{most:?}");
}

/// A hut as wide as the road that goes up out of the way and down again: a pod held by it gets through when it is up, and it
/// is held where the hut is, not where it began.
#[test]
fn a_moving_thing_in_the_way() {
    let assets = root().join("assets");
    if !assets::folder::is_there(&assets).unwrap_or(false) {
        eprintln!("SKIPPED: no assets/ (run `cargo xtask extract`)");
        return;
    }
    let far = |name: &str, x: f32, goes: Option<V3>| {
        let custom = root().join("target/test-editor").join(name);
        let _ = std::fs::remove_dir_all(&custom);
        std::fs::create_dir_all(custom.join("scenery")).unwrap();
        std::fs::copy(root().join("crates/editor/tests/data/hut.glb"), custom.join("scenery/hut.glb")).unwrap();
        let (mut game, mut shelf) = (Game::open(&assets, &custom).unwrap(), Shelf::default());
        let mut own = Own::new(&game, &mut shelf, 0, 0).unwrap();
        let motion = goes.map(|goes| Motion { turns: 0.0, about: About::Upright, goes, seconds: 6.0 });
        own.doc.now.things.push(Thing { source: Source::File("hut.glb".into()), at: [x, 520.0], up: 0.0, turn: 0.0, size: 3.0, solid: true, happens: None, still: false, motion });
        own.save(&mut game, &mut shelf).unwrap();
        let d = drive(&custom, 0, name, 14);
        println!("{name}: {:.0?}", d.places.iter().step_by(5).map(|p| p[1]).collect::<Vec<_>>());
        d.places.iter().map(|p| p[1]).fold(f32::MIN, f32::max)
    };
    let (stands, goes_up) = (far("own-door-shut", 0.0, None), far("own-door", 0.0, Some([0.0, 0.0, 200.0])));
    assert!(stands < 520.0 && goes_up > 800.0, "{stands} {goes_up}");
}

/// Scenery that moves in the originals beside the road, and some that moves in a way of one's own over it: all twelve get round.
#[test]
fn a_track_with_things_that_move() {
    let mut shelf = Shelf::default();
    let assets = root().join("assets");
    if !assets::folder::is_there(&assets).unwrap_or(false) {
        eprintln!("SKIPPED: no assets/ (run `cargo xtask extract`)");
        return;
    }
    let game = Game::open(&assets, &root().join("target/no-changes")).unwrap();
    let all: Vec<_> = [6, 7, 13, 17, 22].iter().flat_map(|&t| shelf.props(&game, t).unwrap().iter().filter(|p| p.moves() && p.wide() < 300.0).take(3).cloned().collect::<Vec<_>>()).collect();
    goes_round("own-all-move", |r| {
        for (k, p) in all.iter().enumerate() {
            let (q, next) = (&r.points[k % r.points.len()], &r.points[(k + 1) % r.points.len()]);
            let way = unit(sub(next.at, q.at));
            let off = q.width / 2.0 + 120.0 + p.wide();
            let half = times(add(q.at, next.at), 0.5);
            let at = [half[0] + way[1] * off, half[1] - way[0] * off];
            r.things.push(Thing { source: p.source.clone(), at, up: 0.0, turn: 40.0 * k as f32, size: 1.0, solid: true, happens: None, still: false, motion: None });
        }
        // Some things of the planet's own, and some to which something happens.
        for k in 0..12 {
            let (q, next) = (r.points[k].at, r.points[k + 1].at);
            r.things.push(Thing { source: Source::Planet(Native::Balloon), at: [(q[0] + next[0]) / 2.0, (q[1] + next[1]) / 2.0], up: 250.0, turn: 0.0, size: 1.0, solid: false, happens: None, still: false, motion: None });
        }
        for (k, what) in [(2, Event::Topples), (5, Event::BlowsUp), (9, Event::SetsOff)] {
            let (q, next) = (&r.points[k], r.points[k + 1].at);
            let way = unit(sub(next, q.at));
            let motion = Some(Motion { turns: 0.0, about: About::Upright, goes: [0.0, 0.0, 50.0], seconds: 3.0 });
            // (What is to topple stands on the edge of the road: behind the wall it couldn't.)
            let beside = q.width / 2.0 + if what == Event::Topples { -35.0 } else { 90.0 };
            r.things.push(Thing { happens: Some(Happens::new(what)), motion, ..hut([q.at[0] + way[1] * beside, q.at[1] - way[0] * beside], 1.0) });
        }
        for k in [3, 8] {
            let at = r.points[k].at;
            let motion = Some(Motion { turns: 60.0, about: About::Upright, goes: [0.0, 0.0, 80.0], seconds: 7.0 });
            r.things.push(Thing { source: Source::File("hut.glb".into()), at: [at[0], at[1]], up: 110.0, turn: 0.0, size: 1.0, solid: true, happens: None, still: false, motion });
        }
    });
}

/// A folder of one's own with the hut from Blender, a new track in this place, and what `change` makes of it; saved. None (and said)
/// without `assets/`.
fn own_track(name: &str, place: usize, change: impl FnOnce(&mut Recipe)) -> Option<(PathBuf, Own)> {
    let assets = root().join("assets");
    if !assets::folder::is_there(&assets).unwrap_or(false) {
        eprintln!("SKIPPED: no assets/ (run `cargo xtask extract`)");
        return None;
    }
    let custom = root().join("target/test-editor").join(name);
    let _ = std::fs::remove_dir_all(&custom);
    std::fs::create_dir_all(custom.join("scenery")).unwrap();
    std::fs::copy(root().join("crates/editor/tests/data/hut.glb"), custom.join("scenery/hut.glb")).unwrap();
    let (mut game, mut shelf) = (Game::open(&assets, &custom).unwrap(), Shelf::default());
    let mut own = Own::new(&game, &mut shelf, place, place).unwrap();
    change(&mut own.doc.now);
    assert!(matches!(own.save(&mut game, &mut shelf).unwrap(), Kept::InGame), "{:?}", own.baked.problems);
    Some((custom, own))
}

fn hut(at: [f32; 2], size: f32) -> Thing {
    Thing { source: Source::File("hut.glb".into()), at, up: 0.0, turn: 0.0, size, solid: true, happens: None, still: false, motion: None }
}

fn farthest(d: &Drive) -> f32 {
    d.places.iter().map(|p| p[1]).fold(f32::MIN, f32::max)
}

/// A hut as wide as the road that is gone in the third lap: then the pod gets through, in the first it is held.
fn is_gone(what: Event, name: &str, place: usize) {
    let name = format!("own-{name}-{place}");
    let Some((custom, own)) = own_track(&name, place, |r| r.things.push(Thing { happens: Some(Happens { what, lap: 3 }), ..hut([0.0, 700.0], 5.0) })) else { return };
    // (It says that it stands in the way.)
    assert_eq!(own.baked.problems.len(), 1, "{:?}", own.baked.problems);
    let [first, third] = std::thread::scope(|s| {
        let (custom, name) = (&custom, &name);
        [1, 3].map(|lap| s.spawn(move || farthest(&drive_in_lap(custom, place, &format!("{name}-{lap}"), 11, lap)))).map(|t| t.join().unwrap())
    });
    println!("{place}: {first:.0} in the first lap, {third:.0} in the third");
    assert!(first < 700.0 && third > 900.0, "{first} {third}");
}

#[test]
fn a_wall_blows_up_on_tatooine() {
    is_gone(Event::BlowsUp, "blows-up", 0);
}

#[test]
fn a_wall_blows_up_on_ando_prime() {
    is_gone(Event::BlowsUp, "blows-up", 2);
}

#[test]
fn a_wall_blows_up_on_aquilaris() {
    is_gone(Event::BlowsUp, "blows-up", 6);
}

#[test]
fn a_wall_blows_up_on_baroonda() {
    is_gone(Event::BlowsUp, "blows-up", 12);
}

#[test]
fn a_wall_goes_away() {
    is_gone(Event::Vanishes, "goes-away", 0);
}

/// What goes there and back again and again starts anew as the first pod comes near, and then goes on. (It waits at its beginning from
/// where the pod comes on the piece of the road that has the trigger.)
#[test]
fn a_movement_starts_over() {
    let begins = |happens| {
        let motion = Some(Motion { turns: 0.0, about: About::Upright, goes: [0.0, 0.0, 200.0], seconds: 30.0 });
        let (custom, own) = own_track(&format!("own-starts-over-{}", happens as u8), 0, |r| {
            r.things.push(Thing { happens: Some(Happens::new(Event::StartsOver)).filter(|_| happens), motion, up: 60.0, ..hut([0.0, 1400.0], 1.0) });
        })?;
        assert!(own.baked.problems.is_empty(), "{:?}", own.baked.problems);
        let machine: Arc<Machine> = racer::machine(assets::folder::cartridge(&root().join("assets"), Some(&custom)).unwrap().into(), None);
        racer::race::to_the_line(&machine, 0).unwrap();
        racer::draw(&machine, None);
        // How far its time has come, and how far the first pod, five times a second.
        let seen: Vec<(f32, f32)> = (0..70).map(|_| {
            machine.run(12).unwrap();
            machine.look(|r, _| {
                let m = r.mem();
                let mut anims = (0..m.read_u32(0x8009_A2A0)).map(|k| m.read_u32(0x800A_F4C0 + 4 * k)).filter(|&a| a != 0);
                let ours = anims.find(|&a| m.read_u32(a + 0x100) & 0xF == 9 && m.read_f32(a + 0xFC) == 30.0).expect("its movement");
                let first = m.read_u32(0x800A_1FF0);
                (m.read_f32(ours + 0x114), (0..12).map(|k| m.read_f32(first + 0x1EE8 * k + 0x54)).fold(f32::MIN, f32::max))
            })
        }).collect();
        Some(seen)
    };
    let (Some(plain), Some(anew)) = (begins(false), begins(true)) else { return };
    let goes_on = |all: &[(f32, f32)]| all.windows(2).all(|w| (0.15..0.3).contains(&(w[1].0 - w[0].0)));
    assert!(goes_on(&plain), "{plain:?}");
    let stops = anew.iter().position(|s| s.0 == 0.0).expect("it is at its beginning");
    let goes = anew.iter().rposition(|s| s.0 == 0.0).unwrap();
    assert!(goes_on(&anew[..stops]) && anew[stops..=goes].iter().all(|s| s.0 == 0.0) && goes_on(&anew[goes + 1..]), "{anew:?}");
    // (900 before it, or a little later: the row there.)
    assert!((350.0..600.0).contains(&anew[goes].1) && anew.len() > goes + 30, "it goes again with the first pod at {}", anew[goes].1);
}

/// Huts one on the other beside the road topple over it before the pod comes: it is held where they lie. The gate goes up before it,
/// and stays there.
#[test]
fn a_tower_topples_and_a_gate_opens() {
    let far = |name: &str, thing: Thing| Some(farthest(&drive(&own_track(name, 0, |r| r.things.push(thing))?.0, 0, name, 11)));
    // (Its foot is beside the pod's way, within the wall there; it is high enough to reach over the middle of the road, and low enough not to lean on the wall across it.)
    let tower = |happens| Thing { happens, ..hut([-190.0, 700.0], 3.6) };
    let gate = |happens| Thing { happens, motion: Some(Motion { turns: 0.0, about: About::Upright, goes: [0.0, 0.0, 150.0], seconds: 2.0 }), ..hut([0.0, 640.0], 3.0) };
    let Some(stands) = far("own-tower-stands", tower(None)) else { return };
    let falls = far("own-tower-falls", tower(Some(Happens::new(Event::Topples)))).unwrap();
    let opens = far("own-gate", gate(Some(Happens::new(Event::SetsOff)))).unwrap();
    let later = far("own-gate-later", gate(Some(Happens { what: Event::SetsOff, lap: 2 }))).unwrap();
    println!("past the tower {stands:.0}, where it fell {falls:.0}; through the gate {opens:.0}, when it opens a lap later {later:.0}");
    assert!(stands > 900.0 && falls < 640.0 && opens > 900.0 && later < 640.0, "{stands} {falls} {opens} {later}");
}

/// The planet's own things stand in the game where the editor shows them; what is to go goes; fire comes where it is wanted when the
/// pod has come near.
#[test]
fn what_a_planet_has_of_its_own() {
    let things = |all: &[(Native, V3)]| -> Vec<Thing> {
        let one = |&(n, at): &(Native, V3)| Thing { source: Source::Planet(n), at: [at[0], at[1]], up: at[2], turn: 70.0, size: 1.0, solid: false, happens: None, still: false, motion: None };
        all.iter().map(one).collect()
    };
    let far = Motion { turns: 0.0, about: About::Upright, goes: [200.0, 0.0, 0.0], seconds: 4.0 };
    let mut there: Vec<(usize, Vec<Thing>)> = vec![
        (0, things(&[(Native::Balloon, [0.0, 500.0, 200.0]), (Native::Balloon, [300.0, 900.0, 250.0])])),
        (2, things(&[(Native::Sign, [-60.0, 300.0, 0.0]), (Native::Sign, [60.0, 300.0, 0.0])])),
        (6, things(&[(Native::Swimmer, [400.0, 500.0, 20.0]), (Native::Swimmer, [-600.0, 500.0, 20.0])])),
        (12, things(&[(Native::Flame, [-100.0, 300.0, 0.0]), (Native::Fire, [0.0, 700.0, 0.0])])),
        (17, things(&[(Native::Flame, [-100.0, 300.0, 0.0]), (Native::Digger, [400.0, 500.0, 0.0])])),
        (22, things(&[(Native::Fire, [30.0, 700.0, 0.0])])),
    ];
    (there[0].1[1].motion, there[2].1[1].motion) = (Some(far.clone()), Some(far));
    std::thread::scope(|s| {
        for (place, things) in &there {
            s.spawn(move || {
                let Some((custom, own)) = own_track(&format!("own-natives-{place}"), *place, |r| r.things.clone_from(things)) else { return };
                assert!(own.baked.problems.is_empty(), "{:?}", own.baked.problems);
                let machine: Arc<Machine> = racer::machine(assets::folder::cartridge(&root().join("assets"), Some(&custom)).unwrap().into(), None);
                racer::race::to_the_line(&machine, *place).unwrap();
                racer::draw(&machine, None);
                machine.look(|_, d| d.pif.pads[0] = Some(Pad { buttons: 0x8000, across: 0, up: 0 }));
                let game = Game::open(&root().join("assets"), &custom).unwrap();
                // (The game's list of whose places it keeps, those, and the nodes of the planet's models.)
                let look = || {
                    machine.look(|r, _| {
                        let m = r.mem();
                        let place = |n: u32| [0x40, 0x44, 0x48].map(|at| m.read_f32(n + at));
                        let kept: Vec<V3> = (0..50).filter(|k| m.read_u32(0x8011_CA58 + 4 * k) != 0).map(|k| place(0x8011_CB20 + 0x58 * k)).collect();
                        let models: Vec<V3> = [0, 5].iter().map(|k| m.read_u32(0x8011_C910 + 4 * k)).filter(|&n| n != 0).map(place).collect();
                        (kept, models)
                    })
                };
                let mut all = vec![look()];
                for _ in 0..70 {
                    machine.run(8).unwrap();
                    all.push(look());
                }
                for (k, t) in things.iter().enumerate() {
                    let Source::Planet(native) = t.source else { unreachable!() };
                    // (The middle of its model stands there: the node is where the model's zero is.)
                    let (_, [low, high], _) = native.model(&game, game.places[*place].planet).unwrap();
                    let (s, c) = t.turn.to_radians().sin_cos();
                    let [x, y] = [(low[0] + high[0]) / 2.0, (low[1] + high[1]) / 2.0];
                    let foot = sub(own.baked.feet[k], [x * c - y * s, x * s + y * c, 0.0]);
                    let near = |v: &[V3]| v.iter().map(|&p| (p[0] - foot[0]).hypot(p[1] - foot[1])).fold(f32::MAX, f32::min);
                    let (first, last) = (&all[0], &all[70]);
                    if native == Native::Fire {
                        println!("{place} {native:?}: {:.0} from it at first, {:.0} in the end", near(&first.1), near(&last.1));
                        assert!(near(&first.1) > 100.0 && near(&last.1) < 1.0, "{place}: {:?}", last.1);
                        continue;
                    }
                    let most = all.iter().map(|a| near(&a.0)).fold(0.0, f32::max);
                    let least = all.iter().map(|a| near(&a.0)).fold(f32::MAX, f32::min);
                    println!("{place} {native:?}: from {least:.1} to {most:.1} from where it stands");
                    // (The sign is 8 beside its place in the game.)
                    assert!(least < 10.0, "{:?} but {foot:?}", first.0);
                    assert_eq!(most > 150.0, t.motion.is_some());
                    if native != Native::Sign {
                        // Where the editor shows it: the middle of the model there.
                        let high = first.0.iter().filter(|p| (p[0] - foot[0]).hypot(p[1] - foot[1]) < 200.0).map(|p| p[2]).fold(f32::MIN, f32::max);
                        let low = own.baked.things.iter().filter(|t| *t.1 == k).count();
                        assert!(low > 0 && high >= foot[2] - 1.0, "{high} {foot:?}");
                    }
                }
            });
        }
    });
}

/// A light shines in the game on every planet; one behind the wall doesn't, and none does where it snows (the editor says so).
#[test]
fn lights_shine() {
    // The picture's dots, three bytes each, and where the game has the first light in it.
    let picture = |place: usize, name: &str, things: Vec<Thing>| {
        let (custom, own) = own_track(&format!("own-light-{place}-{name}"), place, |r| r.things = things)?;
        assert_eq!(own.baked.problems.is_empty(), place != 2 || name == "dark", "{:?}", own.baked.problems);
        let machine: Arc<Machine> = racer::machine(assets::folder::cartridge(&root().join("assets"), Some(&custom)).unwrap().into(), None);
        racer::race::to_the_line(&machine, place).unwrap();
        let painter = Arc::new(Mutex::new(gfx::Painter::default()));
        racer::draw(&machine, Some(&painter));
        // (What is before a light it takes from the picture before.)
        machine.run(40).unwrap();
        let at = machine.look(|r, _| {
            let m = r.mem();
            [m.read_u32(0x800D_5E40) as i32, m.read_u32(0x800D_5EE0) as i32]
        });
        let p = racer::screen(&machine, &painter).expect("a picture");
        let screen = machine.look(|r, _| [0, 2].map(|k| i32::from(r.mem().read_u16(0x8011_4470 + k))));
        let (w, h) = p_size(&p);
        Some((p, [at[0] * w / screen[0], at[1] * h / screen[1]]))
    };
    fn p_size(p: &gfx::vi::Picture) -> (i32, i32) {
        (p.width as i32, p.height as i32)
    }
    std::thread::scope(|s| {
        for place in [0, 2, 5, 6, 9, 12, 17, 19, 22] {
            s.spawn(move || {
                let light = |x: f32, up: f32| vec![Thing { source: Source::Planet(Native::Light), up, solid: false, ..hut([x, 400.0], 1.0) }];
                let Some((dark, _)) = picture(place, "dark", vec![]) else { return };
                let [(free, at), (hidden, _)] = [("free", light(40.0, 60.0)), ("hidden", light(400.0, 0.0))].map(|(name, l)| picture(place, name, l).unwrap());
                // How many dots around there are much lighter.
                let lighter = |p: &gfx::vi::Picture| {
                    let (w, h) = p_size(p);
                    (0..w * h).filter(|k| {
                        let near = (k % w - at[0]).abs() < w / 16 && (k / w - at[1]).abs() < h / 16;
                        let sum = |p: &gfx::vi::Picture| p.rgb[3 * *k as usize..][..3].iter().map(|&b| i32::from(b)).sum::<i32>();
                        near && sum(p) > sum(&dark) + 90
                    }).count()
                };
                println!("{place}: at {at:?} {} dots lighter, {} with one behind the wall", lighter(&free), lighter(&hidden));
                assert!((lighter(&free) >= 8) == (place != 2) && lighter(&hidden) == 0, "{place}");
            });
        }
    });
}

/// A door goes up when the first pod comes and down again for a later one; a trap takes one of the player's engines, and nobody else's.
#[test]
fn a_door_and_a_trap() {
    let up = Some(Motion { turns: 0.0, about: About::Upright, goes: [0.0, 0.0, 150.0], seconds: 2.0 });
    let door = |happens| Thing { happens, motion: up.clone(), ..hut([0.0, 700.0], 5.0) };
    // (A trap to go through: nothing of it is solid.)
    let trap = Thing { solid: false, happens: Some(Happens::new(Event::CostsEngine)), ..hut([0.0, 700.0], 3.0) };
    std::thread::scope(|s| {
        s.spawn(|| {
            let Some((custom, own)) = own_track("own-door", 0, |r| r.things.push(door(Some(Happens::new(Event::OpensAndShuts))))) else { return };
            // (It says that it is in the way: it is, when it is shut.)
            assert_eq!(own.baked.problems.len(), 1, "{:?}", own.baked.problems);
            let machine: Arc<Machine> = racer::machine(assets::folder::cartridge(&root().join("assets"), Some(&custom)).unwrap().into(), None);
            racer::race::to_the_line(&machine, 0).unwrap();
            racer::draw(&machine, None);
            machine.look(|_, d| d.pif.pads[0] = Some(Pad { buttons: 0x8000, across: 0, up: 0 }));
            let mut high = vec![];
            for _ in 0..140 {
                machine.run(30).unwrap();
                machine.look(|r, _| {
                    let m = r.mem();
                    let mut anims = (0..m.read_u32(0x8009_A2A0)).map(|k| m.read_u32(0x800A_F4C0 + 4 * k)).filter(|&a| a != 0);
                    // (The only one that moves something and stops at its end.)
                    let door = anims.find(|&a| m.read_u32(a + 0x100) & 0x1F == 9).expect("the door's movement");
                    high.push(m.read_f32(door + 0x114));
                });
            }
            // When it has begun to go up or down, in half seconds: up first, then down, and never within 3 seconds.
            let begins: Vec<(usize, bool)> = (1..high.len()).filter(|&k| high[k] != high[k - 1] && (k == 1 || high[k - 1] == high[k - 2])).map(|k| (k, high[k] > high[k - 1])).collect();
            println!("{begins:?}");
            assert!(begins.len() >= 4 && begins.iter().enumerate().all(|(k, b)| b.1 == (k % 2 == 0)), "{high:?}");
            assert!(begins.windows(2).all(|w| w[1].0 - w[0].0 >= 6), "{begins:?}");
            assert!(high.iter().all(|h| (0.0..=1.0).contains(h)) && high.contains(&1.0));
        });
        s.spawn(|| {
            let Some((custom, own)) = own_track("own-trap", 0, |r| r.things.push(trap)) else { return };
            assert!(own.baked.problems.is_empty(), "{:?}", own.baked.problems);
            let machine: Arc<Machine> = racer::machine(assets::folder::cartridge(&root().join("assets"), Some(&custom)).unwrap().into(), None);
            racer::race::to_the_line(&machine, 0).unwrap();
            racer::draw(&machine, None);
            machine.look(|_, d| d.pif.pads[0] = Some(Pad { buttons: 0x8000, across: 0, up: 0 }));
            let mut lost = 0;
            for _ in 0..90 {
                machine.run(8).unwrap();
                machine.look(|r, _| {
                    let m = r.mem();
                    let first = m.read_u32(0x800A_1FF0);
                    for p in (0..12).map(|k| first + 0x1EE8 * k) {
                        let (mine, far) = (m.read_u32(p + 0x60) & 0x20 != 0, m.read_f32(p + 0x54));
                        if m.read_u32(p + 0x64) >> 15 & 3 != 0 {
                            assert!(mine && far > 670.0, "a pod at {far} has lost an engine, the player's: {mine}");
                            lost += 1;
                        }
                    }
                });
            }
            assert!(lost > 5, "nobody has lost an engine");
        });
    });
}
