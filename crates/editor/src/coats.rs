//! What a track of one's own is dressed in: textures as the original tracks use them. Which ones a track has for its road, its walls
//! and its land is found by looking at it, so nothing of the originals has to be kept here.

use std::collections::HashMap;

use crate::change::Look;
use crate::game::Game;
use crate::maths::{add, cross, length, sub, times, unit, V3};
use crate::scene::{along, Scene};

/// The parts of a track of one's own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Role {
    Road,
    Wall,
    /// From the road's edge or the top of its wall down to the land.
    Bank,
    Land,
}

pub const ROLES: [Role; 4] = [Role::Road, Role::Wall, Role::Bank, Role::Land];

impl Role {
    /// As the recipe calls it, and as the window does.
    pub fn name(self) -> &'static str {
        ["road", "wall", "bank", "land"][self as usize]
    }
}

/// A texture as one track uses it.
#[derive(Clone, Debug)]
pub struct Coat {
    pub look: Look,
    /// How long one dot of the picture is there.
    pub dot: f32,
    /// What the light makes of it there, on average.
    pub colour: [f32; 3],
    /// How much of it there is, by where it lies ([`Role`]).
    area: [f32; 4],
}

/// The textures of a track that go on in both directions without an end. (Those that are [`see_through`] are for strips only.)
#[derive(Clone, Debug, Default)]
pub struct Coats(pub Vec<Coat>);

/// Something is seen through it: all of it a little (water, ice), or through its holes (a grate, snow that isn't everywhere).
pub fn see_through(l: &Look) -> bool {
    l.drawing.is_some_and(|d| d[7] & 0x4000 != 0)
}

/// The picture goes on and on, both ways.
fn endless(l: &Look) -> bool {
    let Some(tile) = l.texture.tiles[0] else { return false };
    // (As `scene::paint` reads it: no power of 2 to repeat after, or held at the edge.)
    let ([.., modes], [across, down, ..]) = (tile[0].to_be_bytes(), tile[1].to_be_bytes());
    across & 0xF != 0 && down & 0xF != 0 && (modes >> 4 | modes) & 2 == 0
}

impl Coats {
    pub fn of(game: &Game, track: usize) -> Result<Coats, String> {
        /// This far from the path is its road.
        const NEAR: f32 = 150.0;
        #[derive(Default)]
        struct Use {
            area: [f32; 4],
            dots: Vec<f32>,
            colour: [f32; 3],
            whole: f32,
        }
        let (t, spline) = game.original(track)?;
        let scene = Scene::new(&t, &spline, game.places[track].course, game);
        let way: Vec<V3> = (spline.points.iter().enumerate())
            .flat_map(|(k, p)| p.next.first().map(|&n| n as usize).into_iter().flat_map(move |n| (0..6).map(move |i| (k, n, i as f32 / 6.0))))
            .map(|(k, n, s)| along(&spline, k, n, s))
            .collect();
        let looks: Vec<Option<Look>> = scene.pieces.iter().map(|p| if p.backdrop { None } else { Look::of(&t, t.mesh(p.mesh)?.material?) }).collect();
        let mut all: HashMap<&Look, Use> = HashMap::new();
        for f in &scene.seen {
            let Some(look) = &looks[f.piece as usize] else { continue };
            let [a, b, c] = f.places;
            let n = cross(sub(b, a), sub(c, a));
            let area = length(n) / 2.0;
            if area < 1.0 {
                continue;
            }
            let middle = times(add(add(a, b), c), 1.0 / 3.0);
            let near = way.iter().any(|w| (w[0] - middle[0]).hypot(w[1] - middle[1]) < NEAR);
            let role = match (unit(n)[2].abs() > 0.6, near) {
                (true, true) => Role::Road,
                (false, true) => Role::Wall,
                (false, false) => Role::Bank,
                (true, false) => Role::Land,
            };
            let u = all.entry(look).or_default();
            u.area[role as usize] += area;
            let [s, p, q] = f.st;
            let dots = ((p[0] - s[0]) * (q[1] - s[1]) - (p[1] - s[1]) * (q[0] - s[0])).abs() / 2.0;
            if dots > 0.0 {
                u.dots.push((area / dots).sqrt());
            }
            for k in 0..3 {
                u.colour[k] += area * f.colours.iter().map(|c| c[k]).sum::<f32>() / 3.0;
            }
            u.whole += area;
        }
        let usable = |l: &Look| endless(l) && l.drawing.is_some() && game.picture_of(l).is_some();
        let mut out: Vec<Coat> = (all.into_iter())
            .filter(|(l, u)| usable(l) && !u.dots.is_empty())
            .map(|(l, mut u)| {
                u.dots.sort_by(f32::total_cmp);
                Coat { look: l.clone(), dot: u.dots[u.dots.len() / 2], colour: u.colour.map(|c| c / u.whole), area: u.area }
            })
            .collect();
        // (Always in the same order.)
        out.sort_by_key(|c| (c.look.texture.index, see_through(&c.look), std::cmp::Reverse(c.area.iter().sum::<f32>() as u64), c.look.texture.words, c.look.words));
        out.dedup_by_key(|c| c.look.texture.index);
        if out.iter().all(|c| see_through(&c.look)) {
            return Err(format!("{} has no texture for a track of one's own", game.places[track].name));
        }
        Ok(Coats(out))
    }

    pub fn get(&self, texture: u32) -> Option<&Coat> {
        self.0.iter().find(|c| c.look.texture.index == texture)
    }

    /// The textures this track has most of for each part; the bank and the land others than the road, so that one sees where it goes.
    pub fn usual(&self) -> [u32; 4] {
        let mut taken: Vec<u32> = vec![];
        let mut most = |r: Role| {
            let whole = || self.0.iter().filter(|c| !see_through(&c.look));
            let free = |c: &&Coat| !taken.contains(&c.look.texture.index);
            let best = whole().filter(free).max_by(|a, b| a.area[r as usize].total_cmp(&b.area[r as usize])).or(whole().next()).unwrap();
            taken.push(best.look.texture.index);
            best.look.texture.index
        };
        let road = most(Role::Road);
        let land = most(Role::Land);
        let wall = most(Role::Wall);
        [road, wall, most(Role::Bank), land]
    }
}
