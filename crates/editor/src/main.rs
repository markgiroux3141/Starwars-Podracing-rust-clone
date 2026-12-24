//! The track editor:
//!
//!     editor [--assets assets] [--custom custom] [--track N]
//!     editor --png FILE [--track N] [--view start|above|X,Y,Z,TURN,TILT] [--layers seen,solid,path,triggers,zones,backdrop,hidden] [--size 1280x800]
//!     editor --race N         a race on the track N, as `racer --race N`
//!
//! `--png` draws the view into a file without a window (the game's pictures: only into `dumps/`).

mod app;

use std::path::PathBuf;

use editor::draw::{self, Camera, Layers};
use editor::game::Game;
use editor::scene::Scene;

struct Wanted {
    assets: PathBuf,
    custom: PathBuf,
    track: usize,
    png: Option<PathBuf>,
    view: String,
    layers: Option<String>,
    size: (usize, usize),
}

fn main() {
    if let Err(e) = run() {
        eprintln!("{e}");
        std::process::exit(1)
    }
}

fn run() -> Result<(), String> {
    let mut w = Wanted { assets: "assets".into(), custom: "custom".into(), track: 0, png: None, view: "start".into(), layers: None, size: (1280, 800) };
    let mut race = None;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        let mut value = || args.next().ok_or(format!("{a} needs a value"));
        match a.as_str() {
            "--assets" => w.assets = value()?.into(),
            "--custom" => w.custom = value()?.into(),
            "--track" => w.track = value()?.parse().map_err(|_| "--track needs a number")?,
            "--race" => race = Some(value()?),
            "--png" => w.png = Some(value()?.into()),
            "--view" => w.view = value()?,
            "--layers" => w.layers = Some(value()?),
            "--size" => w.size = value()?.split_once('x').and_then(|(a, b)| Some((a.parse().ok()?, b.parse().ok()?))).filter(|s| s.0 > 0 && s.1 > 0).ok_or("--size needs something like 1280x800")?,
            _ => return Err(format!("unknown argument {a}")),
        }
    }
    if let Some(track) = race {
        let n = racer::race::track(&w.assets, &w.custom, &track)?;
        let machine = racer::machine(racer::from_folder(&w.assets, &w.custom, None)?.into(), None);
        racer::race::to_the_line(&machine, n)?;
        racer::window::run(machine, None)
    }
    let game = Game::open(&w.assets, &w.custom)?;
    if w.track >= game.places.len() {
        return Err(format!("there are {} tracks, 0 to {}", game.places.len(), game.places.len() - 1));
    }
    match &w.png {
        Some(file) => picture(&game, &w, file),
        None => app::run(game, w.track),
    }
}

fn picture(game: &Game, w: &Wanted, file: &std::path::Path) -> Result<(), String> {
    let (track, spline) = game.track(w.track)?;
    let started = std::time::Instant::now();
    let scene = Scene::new(&track, &spline, game.places[w.track].course, game);
    let layers = w.layers.as_ref().map_or(Ok(Layers::default()), |l| layers(l))?;
    let camera = match w.view.as_str() {
        "start" => {
            let (from, at) = scene.start(&spline);
            Camera::towards(from, at)
        }
        "above" => Camera::above(scene.bounds),
        v => {
            let n: Vec<f32> = v.split(',').filter_map(|n| n.parse().ok()).collect();
            let [x, y, z, turn, tilt] = n[..] else { return Err(format!("--view {v}: not start, above or five numbers")) };
            Camera { place: [x, y, z], turn: turn.to_radians(), tilt: tilt.to_radians(), wide: 0.8 }
        }
    };
    let made = started.elapsed();
    let canvas = draw::scene(&scene, &camera, &layers, None, w.size.0, w.size.1);
    println!(
        "{}: {} pieces, {} triangles seen, {} solid; made in {:.0} ms, drawn in {:.0} ms ({} of them in view)",
        game.places[w.track].name,
        scene.pieces.len(),
        scene.seen.len(),
        scene.solid.len(),
        made.as_secs_f64() * 1e3,
        (started.elapsed() - made).as_secs_f64() * 1e3,
        canvas.drawn
    );
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    std::fs::write(file, gfx::png::encode(canvas.width, canvas.height, canvas.rgb.as_flattened())).map_err(|e| format!("{}: {e}", file.display()))
}

fn layers(names: &str) -> Result<Layers, String> {
    let mut l = Layers { seen: false, solid: false, path: false, triggers: false, zones: false, backdrop: false, hidden: false };
    for n in names.split(',') {
        *match n {
            "seen" => &mut l.seen,
            "solid" => &mut l.solid,
            "path" => &mut l.path,
            "triggers" => &mut l.triggers,
            "zones" => &mut l.zones,
            "backdrop" => &mut l.backdrop,
            "hidden" => &mut l.hidden,
            _ => return Err(format!("no such layer: {n}")),
        } = true;
    }
    Ok(l)
}
