//! Changing a track, without the window. Skipped, loudly, without the folder `assets/`. What it writes goes to `target/`.

use std::path::{Path, PathBuf};

use assets::track::{Id, Item, Shape, Track};
use editor::change::{self, Move, State};
use editor::document::{Document, Saved};
use editor::draw::{self, Camera, Layers};
use editor::game::{model_name, spline_name, Game};
use editor::scene::{Scene, What};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The game with an empty folder of its own for what is changed.
fn game(name: &str) -> Option<Game> {
    if !assets::folder::is_there(&root().join("assets")).unwrap_or(false) {
        eprintln!("SKIPPED: no assets/ (run `cargo xtask extract`)");
        return None;
    }
    let custom = root().join("target/test-editor").join(name);
    let _ = std::fs::remove_dir_all(&custom);
    std::fs::create_dir_all(&custom).unwrap();
    Some(Game::open(&root().join("assets"), &custom).unwrap())
}

fn scene(game: &Game, place: usize, s: &State) -> Scene {
    Scene::new(&s.track, &s.spline, game.places[place].course, game)
}

fn packed(t: &assets::track::Track) -> (Vec<u8>, Vec<u8>) {
    t.write(assets::track::Layout::Packed).unwrap()
}

/// All triangles, seen (with how they look) and solid, in an order of their own.
fn everything(s: &Scene) -> [Vec<Vec<u32>>; 2] {
    let flat = |t: &editor::scene::Triangle| t.places.iter().flatten().chain(t.st.iter().flatten()).chain(t.colours.iter().flatten()).map(|f| (f + 0.0).to_bits()).collect::<Vec<_>>();
    [&s.seen, &s.solid].map(|side| {
        let mut all: Vec<_> = side.iter().map(flat).collect();
        all.sort();
        all
    })
}

/// Every place of a mesh as the scene has it: its solid and its seen triangles' corners.
fn corners(s: &Scene, mesh: Id) -> Vec<[f32; 3]> {
    let k = s.number(mesh).unwrap() as u32;
    s.solid.iter().chain(&s.seen).filter(|t| t.piece == k).flat_map(|t| t.places).collect()
}

fn near(a: [f32; 3], b: [f32; 3], by: f32) -> bool {
    (0..3).all(|k| (a[k] - b[k]).abs() <= by)
}

/// The boxes are what the game looks at first: around everything, as in the originals. (But for one mesh of the 11885 there, whose box
/// is empty in the game's own file: a mesh that is as it was may have the box it had.)
fn boxes_fit(s: &State, was: &State) {
    for id in s.track.reached() {
        let Some(n) = s.track.node(id) else { continue };
        let Shape::Group { bounds, .. } = n.shape else { continue };
        let boxes: Vec<_> = n.children.iter().flatten().map(|&m| s.track.mesh(m).unwrap()).collect();
        let untouched = |m: &assets::track::Mesh| was.track.items.iter().any(|i| matches!(&**i, assets::track::Item::Mesh(o) if o == m));
        for m in &boxes {
            if m.bounds == [0.0; 6] && untouched(m) {
                continue;
            }
            let all = m.points.iter().flatten().copied().chain(m.seen.iter().flat_map(|s| s.vertices.iter().map(|v| v.place)));
            for p in all {
                assert!((0..3).all(|k| f32::from(p[k]) >= m.bounds[k] - 1.0 && f32::from(p[k]) <= m.bounds[k + 3] + 1.0), "{id:?}: {p:?} isn't in {:?}", m.bounds);
            }
            assert!((0..3).all(|k| m.bounds[k] >= bounds[k] - 1.0 && m.bounds[k + 3] <= bounds[k + 3] + 1.0));
        }
    }
}

/// In every track some pieces of each sort are moved, turned and made larger: they are where they should be, and nothing else moves.
#[test]
fn pieces_move() {
    let Some(game) = game("move") else { return };
    for place in 0..game.places.len() {
        let mut d = Document::open(&game, place).unwrap();
        let first = d.now.clone();
        let was = scene(&game, place, &d.now);
        let some: Vec<Id> = was.pieces.iter().filter(|p| !p.backdrop).step_by(37).map(|p| p.mesh).collect();
        let what: Vec<What> = some.iter().map(|&id| What::Piece(id)).collect();
        let (low, high) = was.bounds;
        let m = Move { about: [(low[0] + high[0]) / 2.0, (low[1] + high[1]) / 2.0, 0.0], shift: [30.0, -50.0, 12.0], turn: 0.7, size: 1.25 };
        d.change("move", |s| change::moved(s, &what, &m)).unwrap();
        boxes_fit(&d.now, &first);
        let now = scene(&game, place, &d.now);
        assert_eq!(now.pieces.len(), was.pieces.len());
        for p in &was.pieces {
            let (a, b) = (corners(&was, p.mesh), corners(&now, p.mesh));
            assert_eq!(a.len(), b.len());
            let at = |q| if some.contains(&p.mesh) { m.place(q) } else { q };
            // (Whole numbers in the files; nodes that make things larger make the rounding larger too.)
            let large = p.pose[..9].iter().fold(1.0f32, |l, v| l.max(v.abs()));
            for (a, b) in a.iter().zip(&b) {
                assert!(near(at(*a), *b, 1.8 * large), "{} {:?}: {a:?} came to {b:?}, not {:?}", game.places[place].name, p.mesh, at(*a));
            }
        }
        d.undo();
        assert!(d.now.track == first.track);
        assert!(packed(&d.now.model()) == packed(&game.original(place).unwrap().0));
    }
}

/// Copies are apart from the old piece; deleting them gives the track there was.
#[test]
fn copies() {
    let Some(game) = game("copy") else { return };
    let mut d = Document::open(&game, 0).unwrap();
    let first = d.now.clone();
    let was = scene(&game, 0, &d.now);
    let solid = was.pieces.iter().find(|p| p.solid && p.seen && !p.backdrop && d.now.track.mesh(p.mesh).is_some_and(|m| m.points.is_some() && m.seen.is_some() && m.surface.is_some())).unwrap().mesh;
    let new = d.change("copy", |s| change::copied(s, &[What::Piece(solid)])).unwrap();
    let [What::Piece(copy)] = new[..] else { panic!("{new:?}") };
    d.change("move", |s| change::moved(s, &new, &Move::by([200.0, 0.0, 0.0]))).unwrap();
    d.change("ground", |s| change::ground(s, &new, 13, true)).unwrap();
    let now = scene(&game, 0, &d.now);
    assert_eq!(now.pieces.len(), was.pieces.len() + 1);
    assert_eq!(corners(&now, solid), corners(&was, solid));
    assert!(corners(&now, copy).iter().zip(corners(&was, solid)).all(|(a, b)| near(*a, [b[0] + 200.0, b[1], b[2]], 0.01)));
    let kinds = |id: Id| d.now.track.surface(d.now.track.mesh(id).unwrap().surface.unwrap()).unwrap().kinds();
    assert_eq!(kinds(copy), kinds(solid) | 1 << 13);
    boxes_fit(&d.now, &first);
    d.change("delete", |s| change::deleted(s, &new)).unwrap();
    // (Unchanged from the original, so nothing is there to save.)
    assert_eq!(d.save_into(&game), Saved::Original);
}

/// Ground where there was none; no ground on what pods go through; a kind taken away again.
#[test]
fn grounds() {
    let Some(game) = game("ground") else { return };
    let mut d = Document::open(&game, 0).unwrap();
    let find = |solid: bool| {
        let t = &d.now.track;
        t.reached().into_iter().find(|&id| t.mesh(id).is_some_and(|m| m.points.is_some() == solid && m.surface.is_none())).map(What::Piece).unwrap()
    };
    let (plain, air) = (find(true), find(false));
    let What::Piece(id) = plain else { unreachable!() };
    for (on, kinds) in [(true, 1 << 5), (false, 0)] {
        d.change("ground", |s| change::ground(s, &[plain], 5, on)).unwrap();
        assert_eq!(d.now.track.surface(d.now.track.mesh(id).unwrap().surface.unwrap()).unwrap().kinds(), kinds);
    }
    let steps = d.undoable().map(str::to_string);
    assert!(d.change("nothing", |s| change::ground(s, &[air], 5, true)).is_err());
    assert_eq!(d.undoable().map(str::to_string), steps);
}

/// A texture from this track and one from another, on pieces with one and on some without.
#[test]
fn textures() {
    let Some(game) = game("texture") else { return };
    let mut d = Document::open(&game, 0).unwrap();
    let own = game.looks(&[0]);
    let all = game.looks(&(0..25).collect::<Vec<_>>());
    println!("textures: {} in track 0, {} in all", own.len(), all.len());
    assert!(own.len() > 20 && all.len() > own.len());
    let foreign = all.iter().find(|l| own.iter().all(|o| o.texture.index != l.texture.index)).unwrap();
    let t = &d.now.track;
    let seen: Vec<Id> = t.reached().into_iter().filter(|&id| t.mesh(id).is_some_and(|m| m.seen.is_some())).collect();
    let has = |id: Id| t.mesh(id).unwrap().material.and_then(|m| t.material(m)).is_some_and(|m| m.texture.is_some());
    let (with, without) = (seen.iter().copied().find(|&m| has(m)).unwrap(), seen.iter().copied().find(|&m| !has(m)).unwrap());
    for look in [&own[3], foreign] {
        d.change("texture", |s| change::texture(s, &[What::Piece(with), What::Piece(without)], look)).unwrap();
        let s = scene(&game, 0, &d.now);
        for id in [with, without] {
            let m = d.now.track.mesh(id).unwrap();
            assert_eq!(d.now.track.texture(d.now.track.material(m.material.unwrap()).unwrap().texture.unwrap()).unwrap().index, look.texture.index);
            let k = s.number(id).unwrap() as u32;
            let t = s.seen.iter().find(|t| t.piece == k).unwrap();
            assert!(s.paints[t.paint as usize].image.is_some());
        }
        // The one without coordinates has some now.
        let v = &d.now.track.mesh(without).unwrap().seen.as_ref().unwrap().vertices;
        assert!(v.iter().any(|a| a.st != v[0].st));
    }
    assert_eq!(d.save_into(&game), Saved::Changed);
}

/// A piece whose texture runs keeps running with another one, at the same pace, and nothing else begins to.
#[test]
fn a_texture_that_runs() {
    let Some(game) = game("runs") else { return };
    let mut tried = 0;
    for n in 0..25 {
        let mut d = Document::open(&game, n).unwrap();
        let runs = |t: &Track| -> Vec<(Id, u32, Vec<f32>)> {
            let of = |&id: &Id| if let Item::Anim(a) = t.item(id) { Some((a.target?.item, a.words[0x100 / 4] & 0xF, a.times.clone())) } else { None };
            t.anims.iter().flatten().filter_map(of).filter(|a| [11, 12].contains(&a.1)).collect()
        };
        let before = runs(&d.now.track);
        let t = &d.now.track;
        let material = |t: &Track, id: Id| t.mesh(id).unwrap().material;
        let seen: Vec<Id> = t.reached().into_iter().filter(|&id| t.mesh(id).is_some_and(|m| m.seen.is_some())).collect();
        let Some(one) = seen.iter().copied().find(|&id| before.iter().any(|r| Some(r.0) == material(t, id))) else { continue };
        let still = seen.iter().copied().find(|&id| material(t, id).is_some_and(|m| before.iter().all(|r| r.0 != m))).unwrap();
        tried += 1;
        let was: Vec<_> = before.iter().filter(|r| Some(r.0) == material(t, one)).map(|r| (r.1, r.2.clone())).collect();
        // (What ran the old texture goes if no other piece has it.)
        let left = seen.iter().filter(|&&id| material(t, id) == material(t, one)).count() > 1;
        // One that nothing makes run, and turned over every other time if there is such a one.
        let all = game.looks(&[n]);
        let turned = |l: &&change::Look| l.texture.tiles.iter().flatten().any(|t| t[0] & 0x11 != 0);
        let look = all.iter().filter(turned).chain(&all).find(|l| t.reached().into_iter().chain(before.iter().map(|r| r.0)).all(|m| change::Look::of(t, m).as_ref() != Some(l))).or(all.iter().find(turned)).unwrap_or(&all[0]);
        d.change("texture", |s| change::texture(s, &[What::Piece(one), What::Piece(still)], look)).unwrap();
        let now = runs(&d.now.track);
        let of = |id: Id| now.iter().filter(|r| Some(r.0) == material(&d.now.track, id)).map(|r| (r.1, r.2.clone())).collect::<Vec<_>>();
        assert_eq!(of(one), was, "{n}");
        assert_ne!(material(&d.now.track, one), material(&d.now.track, still), "{n}");
        assert_eq!(now.len(), before.len() + if left { was.len() } else { 0 }, "{n}");
        // Not turned over the way it runs.
        let kept = change::Look::of(&d.now.track, material(&d.now.track, one).unwrap()).unwrap();
        for (kind, _) in &was {
            assert!(kept.texture.tiles.iter().flatten().all(|t| t[0] & (if *kind == 11 { 0x10 } else { 1 }) == 0), "{n}");
        }
        // The same again: nothing new is needed.
        d.change("texture", |s| change::texture(s, &[What::Piece(one)], look)).unwrap();
        assert_eq!(runs(&d.now.track).len(), now.len(), "{n}");
        // And it is so in the file.
        let (bytes, mask) = packed(&d.now.model());
        let again = Track::read(&bytes, &mask).unwrap_or_else(|e| panic!("{n}: {e}"));
        assert_eq!(runs(&again).iter().map(|r| (r.1, r.2.clone())).collect::<Vec<_>>(), now.iter().map(|r| (r.1, r.2.clone())).collect::<Vec<_>>(), "{n}");
    }
    println!("tried on {tried} tracks");
    assert!(tried > 5);
}

/// All pieces with a texture that runs deleted, or all with another texture: the track can still be written and read.
#[test]
fn the_last_with_a_texture_that_runs() {
    let Some(game) = game("last-running") else { return };
    let one = |n: usize| {
        let whole = Document::open(&game, n).unwrap();
        let t = &whole.now.track;
        let look = &game.looks(&[n])[0];
        let mut run: Vec<Id> = t.anims.iter().flatten().filter_map(|&a| if let Item::Anim(a) = t.item(a) { Some(a.target?.item) } else { None }).filter(|&m| t.material(m).is_some()).collect();
        run.sort();
        run.dedup();
        for &m in &run {
            let its: Vec<What> = t.reached().into_iter().filter(|&id| t.mesh(id).is_some_and(|x| x.material == Some(m))).map(What::Piece).collect();
            assert!(!its.is_empty(), "{n}, {m:?}: nothing has it");
            // (Some are only for hitting, and still have a material.)
            let seen = its.iter().any(|w| matches!(w, What::Piece(id) if t.mesh(*id).unwrap().seen.is_some()));
            for delete in [true, false].into_iter().filter(|&d| d || seen) {
                let mut d = Document::open(&game, n).unwrap();
                d.change("away", |s| if delete { change::deleted(s, &its) } else { change::texture(s, &its, look) }).unwrap();
                let (bytes, mask) = packed(&d.now.model());
                let again = Track::read(&bytes, &mask).unwrap_or_else(|e| panic!("{n}, {m:?}, deleted: {delete}: {e}"));
                assert!(packed(&again) == (bytes, mask), "{n}");
            }
        }
        run.len()
    };
    let all: usize = (0..25).map(one).sum();
    println!("{all} textures that run");
    assert!(all > 20);
}

/// Triggers: moved, copied, put on other ground, deleted, and no more than the game has room for.
#[test]
fn triggers() {
    let Some(game) = game("trigger") else { return };
    let mut d = Document::open(&game, 0).unwrap();
    let all = change::triggers(&d.now.track);
    let (one, home) = all[0];
    let place = d.now.track.trigger(one).unwrap().place;
    d.change("move", |s| change::moved(s, &[What::Trigger(one)], &Move::by([5.0, 6.0, 7.0]))).unwrap();
    assert!(near(d.now.track.trigger(one).unwrap().place, [place[0] + 5.0, place[1] + 6.0, place[2] + 7.0], 0.01));
    let new = d.change("copy", |s| change::copied(s, &[What::Trigger(one)])).unwrap();
    let [What::Trigger(copy)] = new[..] else { panic!("{new:?}") };
    assert!(change::triggers(&d.now.track).contains(&(copy, home)));
    let other = scene(&game, 0, &d.now).pieces.iter().find(|p| p.mesh != home && d.now.track.mesh(p.mesh).unwrap().points.is_some()).unwrap().mesh;
    d.change("ground of it", |s| change::trigger_to(s, one, other)).unwrap();
    let now = change::triggers(&d.now.track);
    assert!(now.contains(&(one, other)) && now.contains(&(copy, home)) && now.len() == all.len() + 1);
    for w in [copy, one] {
        d.change("delete", |s| change::deleted(s, &[What::Trigger(w)])).unwrap();
    }
    let mut left: Vec<Id> = change::triggers(&d.now.track).into_iter().map(|t| t.0).collect();
    let mut wanted: Vec<Id> = all[1..].iter().map(|t| t.0).collect();
    left.sort();
    wanted.sort();
    assert_eq!(left, wanted);
    let last = left[0];
    let copies = (0..100).take_while(|_| d.change("copy", |s| change::copied(s, &[What::Trigger(last)])).is_ok()).count();
    assert_eq!(copies + left.len(), change::TRIGGERS);
}

/// A piece that comes to belong to another part of the track stays where it is, whatever nodes it hung in, and is there to look at and
/// to hit.
#[test]
fn belongs() {
    let Some(game) = game("belong") else { return };
    let mut n = 0;
    for place in [0, 6, 16] {
        let mut d = Document::open(&game, place).unwrap();
        let first = d.now.clone();
        let was = scene(&game, place, &d.now);
        let ground = was.pieces.iter().find(|p| p.solid && !p.backdrop).unwrap();
        for p in was.pieces.iter().filter(|p| !p.backdrop).step_by(41) {
            d.change("belong", |s| change::belongs(s, &[What::Piece(p.mesh)], [ground.zones, ground.zones_solid])).unwrap();
            let now = scene(&game, place, &d.now);
            assert_eq!(now.pieces.len(), was.pieces.len());
            let new = now.piece(p.mesh).unwrap();
            assert!(new.seen && new.solid && (new.zones, new.zones_solid) == (ground.zones, ground.zones_solid));
            assert!(corners(&now, p.mesh).iter().zip(corners(&was, p.mesh)).all(|(a, b)| near(*a, b, 1.0)));
            n += usize::from(p.pose != editor::maths::HERE);
        }
        boxes_fit(&d.now, &first);
    }
    assert!(n > 0, "none of them hangs in other nodes");
}

/// The path's points take their handles along; steps back and forward; dragging is one step.
#[test]
fn steps() {
    let Some(mut game) = game("steps") else { return };
    let mut d = Document::open(&game, 0).unwrap();
    assert!(!d.unsaved());
    let first = d.now.clone();
    for k in 1..=5 {
        let mut s = first.clone();
        change::moved(&mut s, &[What::Point(3)], &Move::by([k as f32 * 10.0, 0.0, 0.0])).unwrap();
        d.go_on("move", s);
    }
    d.settle();
    let (a, b) = (&first.spline.points[3], &d.now.spline.points[3]);
    assert_eq!(b.position[0], a.position[0] + 50.0);
    assert_eq!([b.handles[0][0], b.handles[1][0]], [a.handles[0][0] + 50.0, a.handles[1][0] + 50.0]);
    d.change("another", |s| change::moved(s, &[What::Point(4)], &Move::by([0.0, 9.0, 0.0]))).unwrap();
    let last = d.now.spline.clone();
    assert!(d.unsaved() && d.undo() && d.undo() && !d.undo());
    assert_eq!(d.now.spline, first.spline);
    assert!(!d.unsaved());
    assert!(d.redo() && d.redo() && !d.redo());
    assert_eq!(d.now.spline, last);

    // Only the path has changed: only it has a file, and it is there when the track is opened again.
    assert_eq!(d.save(&mut game).unwrap(), Saved::Changed);
    assert!(!d.unsaved() && game.places[0].own);
    let (model, path) = (game.custom.join(model_name(game.places[0].model, "bin")), game.custom.join(spline_name(game.places[0].spline)));
    assert!(!model.exists() && path.is_file());
    assert_eq!(Document::open(&game, 0).unwrap().now.spline, last);
    d.undo();
    assert!(d.unsaved());

    // Back: a step like others. Saved, the file is gone from where the game looks, but kept.
    d.to_original(&game).unwrap();
    assert_eq!(d.save(&mut game).unwrap(), Saved::Original);
    assert!(!path.exists() && !game.places[0].own);
    let kept: Vec<_> = std::fs::read_dir(game.custom.join("before")).unwrap().collect();
    assert_eq!(kept.len(), 1);
    assert!(d.undo());
    d.redo();
}

/// A model saved, opened and put together for the game again is the changed one, in every track.
#[test]
fn files() {
    let Some(mut game) = game("files") else { return };
    for place in 0..game.places.len() {
        let mut d = Document::open(&game, place).unwrap();
        let s = scene(&game, place, &d.now);
        let what: Vec<What> = s.pieces.iter().filter(|p| !p.backdrop).step_by(29).map(|p| What::Piece(p.mesh)).collect();
        d.change("copy", |s| change::copied(s, &what)).unwrap();
        d.change("move", |s| change::moved(s, &what, &Move::by([0.0, 0.0, 15.0]))).unwrap();
        assert_eq!(d.save(&mut game).unwrap(), Saved::Changed);
        let again = Document::open(&game, place).unwrap();
        let (a, b) = (scene(&game, place, &d.now), scene(&game, place, &again.now));
        // (What wasn't changed is put together again: the same triangles, not in the same order.)
        assert!(everything(&a) == everything(&b), "{}", game.places[place].name);
    }
    // The game's cartridge takes all of them.
    assets::folder::cartridge(&game.assets, Some(&game.custom)).unwrap();
}

/// Taken apart, a track has the same triangles as before, and as many pieces more as there were things in one. Put together again
/// without a change, it is the original; with one thing moved, only that is apart.
#[test]
fn things_apart() {
    let Some(game) = game("apart") else { return };
    for (place, p) in game.places.iter().enumerate() {
        let (track, spline) = game.original(place).unwrap();
        let mut d = Document::open(&game, place).unwrap();
        let (whole, apart) = (Scene::new(&track, &spline, p.course, &game), scene(&game, place, &d.now));
        assert!(everything(&whole) == everything(&apart), "{}", p.name);
        assert!(apart.pieces.len() > whole.pieces.len());
        assert!(packed(&d.now.model()) == packed(&track), "{}", p.name);
        boxes_fit(&d.now, &d.now.clone());

        // One of the new pieces, and what is left of the one it was in.
        let new = apart.pieces.iter().find(|p| !p.backdrop && whole.number(p.mesh).is_none()).unwrap().mesh;
        d.change("move", |s| change::moved(s, &[What::Piece(new)], &Move::by([0.0, 0.0, 9.0]))).unwrap();
        let model = d.now.model();
        let after = Scene::new(&model, &spline, p.course, &game);
        assert_eq!(after.pieces.len(), whole.pieces.len() + 1, "{}", p.name);
        assert!(everything(&after) == everything(&scene(&game, place, &d.now)), "{}", p.name);
    }
}

/// The three towers that are one mesh in the game's file (Id 193 of the Training Course) are three things.
#[test]
fn towers() {
    let Some(game) = game("towers") else { return };
    let d = Document::open(&game, 0).unwrap();
    let (track, spline) = game.original(0).unwrap();
    let whole = Scene::new(&track, &spline, 0, &game);
    let (low, high) = whole.bounds_of(&track, Id(193)).unwrap();
    let s = scene(&game, 0, &d.now);
    let t = &d.now.track;
    let inside = |id: Id| s.bounds_of(t, id).is_some_and(|(l, h)| (0..3).all(|k| l[k] >= low[k] && h[k] <= high[k]));
    let material = track.mesh(Id(193)).unwrap().material;
    let towers: Vec<Id> = s.pieces.iter().map(|p| p.mesh).filter(|&id| inside(id) && t.mesh(id).unwrap().material == material && t.mesh(id).unwrap().seen.is_some()).collect();
    assert_eq!(towers.len(), 3);
    for &a in &towers {
        let thing = s.thing(t, a);
        assert_eq!(thing[0], a);
        assert!(towers.iter().all(|&b| b == a || !thing.contains(&b)), "{a:?} takes another tower along: {thing:?}");
    }
}

/// Every piece is in one thing. And in the view from the start of the Training Course: a domed building is one with its walls, a mast
/// with its foot and its roof, and the buildings, the bridge between them, the mast, the fence and the ground are different things.
#[test]
fn things() {
    let Some(game) = game("things") else { return };
    let d = Document::open(&game, 0).unwrap();
    let s = scene(&game, 0, &d.now);
    let t = &d.now.track;
    assert_eq!(s.things(t).iter().map(Vec::len).sum::<usize>(), s.pieces.len());
    let (from, at) = s.start(&d.now.spline);
    let layers = Layers { path: false, ..Layers::default() };
    let c = draw::scene(&s, &Camera::towards(from, at), &layers, &[], 960, 600);
    let thing = |x: usize, y: usize| {
        let Some(What::Piece(id)) = c.at(&s, x, y) else { panic!("nothing at {x}, {y}") };
        let mut all = s.thing(t, id);
        assert_eq!(all[0], id);
        all.sort();
        all
    };
    let building = thing(740, 250);
    let mast = thing(880, 300);
    assert_eq!(thing(740, 208), building, "the dome");
    assert_eq!(thing(858, 540), mast, "the mast's foot");
    assert_eq!(thing(903, 115), mast, "the mast's roof");
    let others = [building, mast, thing(430, 240), thing(620, 238), thing(200, 334), thing(500, 420)];
    for (k, a) in others.iter().enumerate() {
        assert!(others[..k].iter().all(|b| a != b), "{others:?}");
    }
}

/// (Saving needs the game to look at the files again: a second one for that.)
trait SaveInto {
    fn save_into(&mut self, game: &Game) -> Saved;
}

impl SaveInto for Document {
    fn save_into(&mut self, game: &Game) -> Saved {
        self.save(&mut Game::open(&game.assets, &game.custom).unwrap()).unwrap()
    }
}
