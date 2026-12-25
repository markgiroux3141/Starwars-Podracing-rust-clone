//! The view: triangles and lines into a picture, by the processor alone, so the window and a file show the same. Each dot also knows
//! what is there, for clicking.

use crate::maths::{cross, dot, sub, unit, V3};
use crate::scene::{Line, Paint, Piece, Scene, Triangle, What, Wrap};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    pub place: V3,
    /// Turned to the left about the upright, from the x axis on; up. In radians.
    pub turn: f32,
    pub tilt: f32,
    /// How far one sees to the side at a distance of 1.
    pub wide: f32,
}

impl Camera {
    pub fn towards(place: V3, at: V3) -> Camera {
        let d = unit(sub(at, place));
        Camera { place, turn: d[1].atan2(d[0]), tilt: d[2].clamp(-1.0, 1.0).asin(), wide: 0.8 }
    }

    pub fn above(bounds: (V3, V3)) -> Camera {
        let (low, high) = bounds;
        let [x, y] = [0, 1].map(|k| (low[k] + high[k]) / 2.0);
        // (`wide` to the side, about three quarters of it up and down.)
        let far = ((high[0] - low[0]) / 1.5).max((high[1] - low[1]) / 1.1) * 1.05;
        Camera { place: [x, y, high[2] + far.max(100.0)], turn: std::f32::consts::FRAC_PI_2, tilt: -std::f32::consts::FRAC_PI_2, wide: 0.8 }
    }

    /// To the right, up, ahead.
    pub fn axes(&self) -> [V3; 3] {
        let ((s, c), (up, level)) = (self.turn.sin_cos(), self.tilt.sin_cos());
        let ahead = [c * level, s * level, up];
        let right = [s, -c, 0.0];
        [right, cross(right, ahead), ahead]
    }

    /// The way from the camera through a dot (0 to 1 from the left and from the top).
    pub fn through(&self, x: f32, y: f32, shape: f32) -> V3 {
        let [r, u, a] = self.axes();
        let (x, y) = ((2.0 * x - 1.0) * self.wide, (1.0 - 2.0 * y) * self.wide / shape);
        unit(std::array::from_fn(|k| a[k] + r[k] * x + u[k] * y))
    }
}

/// What is shown.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layers {
    pub seen: bool,
    pub solid: bool,
    pub path: bool,
    pub triggers: bool,
    /// Pieces in a colour for the zones they are there in.
    pub zones: bool,
    pub backdrop: bool,
    /// Also what the game wouldn't show at the start.
    pub hidden: bool,
}

impl Default for Layers {
    fn default() -> Self {
        Self { seen: true, solid: false, path: true, triggers: false, zones: false, backdrop: true, hidden: false }
    }
}

pub struct Canvas {
    pub width: usize,
    pub height: usize,
    /// Red, green, blue, each dot.
    pub rgb: Vec<[u8; 3]>,
    /// One over how far away; 0: nothing there.
    near: Vec<f32>,
    what: Vec<u32>,
    pub drawn: usize,
}

const NEAR: f32 = 2.0;
const NOTHING: u32 = u32::MAX;
/// In `what`, points of the path and triggers are numbered from here on (a trigger by its line).
const POINTS: u32 = 1 << 30;
const TRIGGERS: u32 = 1 << 31;

#[derive(Clone, Copy)]
struct Corner {
    /// To the right, up, ahead of the camera.
    at: V3,
    st: [f32; 2],
    colour: [f32; 4],
}

impl Corner {
    fn between(a: &Corner, b: &Corner, t: f32) -> Corner {
        let f = |a: f32, b: f32| a + (b - a) * t;
        Corner { at: std::array::from_fn(|k| f(a.at[k], b.at[k])), st: std::array::from_fn(|k| f(a.st[k], b.st[k])), colour: std::array::from_fn(|k| f(a.colour[k], b.colour[k])) }
    }
}

/// On the picture: x, y, 1 / z and the rest over z.
struct Flat<'a> {
    x: [f32; 3],
    y: [f32; 3],
    w: [f32; 3],
    st: [[f32; 2]; 3],
    colour: [[f32; 4]; 3],
    paint: Option<&'a Paint>,
    what: u32,
    marked: bool,
    tint: Option<[f32; 3]>,
    mix: Option<f32>,
    /// Drawn behind everything.
    far: bool,
}

pub fn zone_colour(zones: u32) -> [f32; 3] {
    // (Any way to have different colours for different bits.)
    let h = zones.wrapping_mul(0x9E37_79B1) >> 8;
    if zones == 0xFFFF_FF00 { [0.55; 3] } else { [h & 0xFF, h >> 8 & 0xFF, h >> 16 & 0xFF].map(|c| 0.25 + c as f32 / 340.0) }
}

/// Draws the scene as `camera` sees it.
pub fn scene(s: &Scene, camera: &Camera, layers: &Layers, chosen: &[What], width: usize, height: usize) -> Canvas {
    let [right, up, ahead] = camera.axes();
    let focus = width as f32 / 2.0 / camera.wide;
    let look = |p: V3, far: bool| {
        let d = if far { p } else { sub(p, camera.place) };
        [dot(d, right), dot(d, up), dot(d, ahead)]
    };
    let mut marked = vec![false; s.pieces.len()];
    chosen.iter().filter_map(|w| if let What::Piece(id) = w { s.number(*id) } else { None }).for_each(|k| marked[k] = true);
    let shown = |p: &Piece| layers.hidden || p.seen;
    let mut order: Vec<Flat> = vec![];
    let mut clear: Vec<(f32, Flat)> = vec![];
    let mut add = |t: &Triangle, solid: bool| {
        let piece = &s.pieces[t.piece as usize];
        let paint = s.paints.get(t.paint as usize).filter(|_| !solid);
        let corners: [Corner; 3] = std::array::from_fn(|k| Corner { at: look(t.places[k], piece.backdrop), st: t.st[k], colour: t.colours[k] });
        let near = if piece.backdrop { 0.01 } else { NEAR };
        // What is nearer than that is cut off.
        let mut cut: Vec<Corner> = Vec::with_capacity(4);
        for k in 0..3 {
            let (a, b) = (&corners[k], &corners[(k + 1) % 3]);
            if a.at[2] >= near {
                cut.push(*a);
            }
            if (a.at[2] >= near) != (b.at[2] >= near) {
                cut.push(Corner::between(a, b, (near - a.at[2]) / (b.at[2] - a.at[2])));
            }
        }
        for k in 1..cut.len().saturating_sub(1) {
            let c = [cut[0], cut[k], cut[k + 1]];
            let x = c.map(|c| width as f32 / 2.0 + c.at[0] / c.at[2] * focus);
            let y = c.map(|c| height as f32 / 2.0 - c.at[1] / c.at[2] * focus);
            let area = (x[1] - x[0]) * (y[2] - y[0]) - (x[2] - x[0]) * (y[1] - y[0]);
            // (Seen from behind: y goes down here, so the front is the other way round.)
            if area == 0.0 || !area.is_finite() || area > 0.0 && !solid && !paint.is_none_or(|p| p.both_sides) {
                continue;
            }
            let outside = |v: [f32; 3], end: f32| v.iter().all(|&v| v < 0.0) || v.iter().all(|&v| v > end);
            if outside(x, width as f32) || outside(y, height as f32) {
                continue;
            }
            let w = c.map(|c| 1.0 / c.at[2]);
            let flat = Flat {
                x,
                y,
                w,
                st: std::array::from_fn(|k| c[k].st.map(|v| v * w[k])),
                colour: std::array::from_fn(|k| c[k].colour.map(|v| v * w[k])),
                paint,
                what: t.piece,
                marked: marked[t.piece as usize],
                tint: (layers.zones && !solid && !piece.backdrop).then(|| zone_colour(piece.zones)),
                mix: (solid && layers.seen).then_some(0.55),
                far: piece.backdrop,
            };
            if paint.is_some_and(|p| p.clear) {
                clear.push((w.iter().sum(), flat));
            } else {
                order.push(flat);
            }
        }
    };
    if layers.seen || layers.zones {
        // (The backdrop first, in the order it has: it is all behind.)
        if layers.backdrop {
            s.seen.iter().filter(|t| s.pieces[t.piece as usize].backdrop).for_each(|t| add(t, false));
        }
        s.seen.iter().filter(|t| !s.pieces[t.piece as usize].backdrop && shown(&s.pieces[t.piece as usize])).for_each(|t| add(t, false));
    }
    if layers.solid {
        s.solid.iter().filter(|t| layers.hidden || s.pieces[t.piece as usize].solid).for_each(|t| add(t, true));
    }
    // From the back to the front.
    clear.sort_by(|a, b| (b.1.far, a.0).partial_cmp(&(a.1.far, b.0)).unwrap_or(std::cmp::Ordering::Equal));
    order.extend(clear.into_iter().map(|c| c.1));

    let mut c = Canvas { width, height, rgb: vec![[0; 3]; width * height], near: vec![0.0; width * height], what: vec![NOTHING; width * height], drawn: order.len() };
    let bands = std::thread::available_parallelism().map_or(4, |n| n.get()).clamp(1, 12);
    let rows = height.div_ceil(bands).max(1);
    std::thread::scope(|t| {
        let parts = c.rgb.chunks_mut(rows * width).zip(c.near.chunks_mut(rows * width)).zip(c.what.chunks_mut(rows * width));
        for (band, ((rgb, near), what)) in parts.enumerate() {
            let order = &order;
            t.spawn(move || {
                let top = band * rows;
                for (row, line) in rgb.chunks_mut(width).enumerate() {
                    let k = (top + row) as f32 / height as f32;
                    line.fill([(34.0 + 22.0 * k) as u8, (38.0 + 24.0 * k) as u8, (48.0 + 28.0 * k) as u8]);
                }
                order.iter().for_each(|f| fill(f, rgb, near, what, width, top));
            });
        }
    });

    let mut lines: Vec<(&Line, u32)> = vec![];
    if layers.path {
        lines.extend(s.path.iter().map(|l| (l, NOTHING)));
    }
    if layers.triggers {
        lines.extend(s.triggers.iter().zip(TRIGGERS..));
    }
    for (l, what) in lines {
        let marked = l.what.is_some_and(|w| chosen.contains(&w));
        c.line(l.places.map(|p| look(p, false)), focus, if marked { MARK } else { l.colour }, if marked { 3 } else { 2 }, what);
    }
    if layers.path {
        for (k, &p) in s.points.iter().enumerate() {
            let marked = chosen.contains(&What::Point(k));
            let colour = if marked { MARK } else if k == 0 { [255, 60, 60] } else { [255, 245, 200] };
            c.dot(look(p, false), focus, colour, if marked { 7 } else if k == 0 { 6 } else { 4 }, POINTS + k as u32);
        }
    }
    c
}

const MARK: [u8; 3] = [255, 130, 20];

fn wrapped(v: f32, w: &Wrap, size: usize) -> usize {
    let mut v = if w.clamp { v.clamp(0.0, w.last.max(0.0)) } else { v }.floor() as i64;
    if w.period != 0 {
        let period = w.period as i64;
        let turn = v.div_euclid(period);
        v = v.rem_euclid(period);
        if w.mirror && turn & 1 != 0 {
            v = period - 1 - v;
        }
    }
    v.clamp(0, size as i64 - 1) as usize
}

fn fill(f: &Flat, rgb: &mut [[u8; 3]], near: &mut [f32], what: &mut [u32], width: usize, top: usize) {
    let rows = rgb.len() / width;
    let least = |v: &[f32; 3]| v.iter().copied().fold(f32::INFINITY, f32::min);
    let most = |v: &[f32; 3]| v.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    let (x0, x1) = (least(&f.x).floor().max(0.0) as usize, (most(&f.x).ceil().max(0.0) as usize).min(width));
    let (y0, y1) = ((least(&f.y).floor().max(0.0) as usize).max(top), (most(&f.y).ceil().max(0.0) as usize).min(top + rows));
    let whole = 1.0 / ((f.x[1] - f.x[0]) * (f.y[2] - f.y[0]) - (f.x[2] - f.x[0]) * (f.y[1] - f.y[0]));
    for y in y0..y1 {
        let py = y as f32 + 0.5;
        // How much of each corner there is, going along the row.
        let part = |px: f32, a: usize, b: usize| ((f.x[a] - px) * (f.y[b] - py) - (f.x[b] - px) * (f.y[a] - py)) * whole;
        for x in x0..x1 {
            let px = x as f32 + 0.5;
            let (a, b) = (part(px, 1, 2), part(px, 2, 0));
            let c = 1.0 - a - b;
            if a < 0.0 || b < 0.0 || c < 0.0 {
                continue;
            }
            let mixed = |v: [f32; 3]| v[0] * a + v[1] * b + v[2] * c;
            let w = mixed(f.w);
            let at = (y - top) * width + x;
            // (The solid side usually lies just where the seen one does: it wins.)
            let nearer = if f.mix.is_some() { w * 1.005 >= near[at] } else { w > near[at] };
            if !nearer && !f.far || f.far && near[at] != 0.0 {
                continue;
            }
            let z = 1.0 / w;
            let mut colour: [f32; 4] = std::array::from_fn(|k| mixed([f.colour[0][k], f.colour[1][k], f.colour[2][k]]) * z);
            if let Some((paint, image)) = f.paint.and_then(|p| p.image.as_ref().map(|i| (p, i))) {
                let [s, t] = [0, 1].map(|k| mixed([f.st[0][k], f.st[1][k], f.st[2][k]]) * z);
                let dot = 4 * (wrapped(t, &paint.down, image.height) * image.width + wrapped(s, &paint.across, image.width));
                for k in 0..4 {
                    colour[k] *= image.rgba[dot + k] as f32 / 255.0;
                }
                // (Otherwise the game paints dots that would be clear in their colour.)
                if paint.clear && colour[3] < 0.02 {
                    continue;
                }
            }
            if let Some(t) = f.tint {
                for k in 0..3 {
                    colour[k] = colour[k] * 0.45 + t[k] * 0.55;
                }
            }
            if f.marked {
                // (Stripes, so that it is seen on any colour.)
                let stripe = if (x + y) / 6 % 2 == 0 { 0.65 } else { 0.25 };
                for k in 0..3 {
                    colour[k] = colour[k] * (1.0 - stripe) + MARK[k] as f32 / 255.0 * stripe;
                }
            }
            let clear = f.paint.is_some_and(|p| p.clear);
            let over = if let Some(m) = f.mix { m } else if clear { colour[3].clamp(0.0, 1.0) } else { 1.0 };
            for k in 0..3 {
                rgb[at][k] = (colour[k].clamp(0.0, 1.0) * 255.0 * over + rgb[at][k] as f32 * (1.0 - over)) as u8;
            }
            if !f.far {
                if !clear || over > 0.5 {
                    near[at] = w.max(near[at]);
                }
                what[at] = f.what;
            }
        }
    }
}

impl Canvas {
    /// For each dot, whether nothing is there.
    pub fn nothing(&self) -> impl Iterator<Item = bool> + '_ {
        self.near.iter().map(|&n| n == 0.0)
    }

    /// Another colour where nothing is.
    pub fn behind(&mut self, colour: [u8; 3]) {
        self.rgb.iter_mut().zip(&self.near).filter(|d| *d.1 == 0.0).for_each(|d| *d.0 = colour);
    }

    /// What is at a dot.
    pub fn at(&self, s: &Scene, x: usize, y: usize) -> Option<What> {
        match *self.what.get(y * self.width + x).filter(|_| x < self.width)? {
            NOTHING => None,
            n if n >= TRIGGERS => s.triggers.get((n - TRIGGERS) as usize).and_then(|l| l.what),
            n if n >= POINTS => Some(What::Point((n - POINTS) as usize)),
            n => s.pieces.get(n as usize).map(|p| What::Piece(p.mesh)),
        }
    }

    /// How far away what is at a dot is (along the way the camera looks).
    pub fn far(&self, x: usize, y: usize) -> Option<f32> {
        self.near.get(y * self.width + x).filter(|&&n| x < self.width && n > 0.0).map(|n| 1.0 / n)
    }

    /// Fully if nothing is before it, else only a little.
    fn put(&mut self, x: i64, y: i64, w: f32, colour: [u8; 3], what: u32) {
        if x < 0 || y < 0 || x >= self.width as i64 || y >= self.height as i64 {
            return;
        }
        let at = y as usize * self.width + x as usize;
        let open = w * 1.01 >= self.near[at];
        let k = if open { 1.0 } else { 0.3 };
        for j in 0..3 {
            self.rgb[at][j] = (colour[j] as f32 * k + self.rgb[at][j] as f32 * (1.0 - k)) as u8;
        }
        if what != NOTHING && open {
            self.what[at] = what;
        }
    }

    fn flat(&self, p: V3, focus: f32) -> (f32, f32, f32) {
        (self.width as f32 / 2.0 + p[0] / p[2] * focus, self.height as f32 / 2.0 - p[1] / p[2] * focus, 1.0 / p[2])
    }

    fn line(&mut self, [mut a, mut b]: [V3; 2], focus: f32, colour: [u8; 3], thick: i64, what: u32) {
        if a[2] < NEAR && b[2] < NEAR {
            return;
        }
        let cut = |p: V3, q: V3| -> V3 {
            let t = if p[2] < NEAR { (NEAR - p[2]) / (q[2] - p[2]) } else { 0.0 };
            std::array::from_fn(|k| p[k] + (q[k] - p[k]) * t)
        };
        (a, b) = (cut(a, b), cut(b, a));
        let ((x0, y0, w0), (x1, y1, w1)) = (self.flat(a, focus), self.flat(b, focus));
        // The part of it that is on the picture.
        let (mut from, mut to) = (0.0f32, 1.0f32);
        for (v, d, end) in [(x0, x1 - x0, self.width as f32), (y0, y1 - y0, self.height as f32)] {
            if d == 0.0 {
                if v < 0.0 || v > end {
                    return;
                }
                continue;
            }
            let (p, q) = (-v / d, (end - v) / d);
            (from, to) = (from.max(p.min(q)), to.min(p.max(q)));
        }
        if from >= to {
            return;
        }
        let steps = (((x1 - x0).abs()).max((y1 - y0).abs()) * (to - from)).ceil().max(1.0);
        for k in 0..=steps as usize {
            let t = from + (to - from) * k as f32 / steps;
            let (x, y, w) = (x0 + (x1 - x0) * t, y0 + (y1 - y0) * t, w0 + (w1 - w0) * t);
            for dy in 0..thick {
                for dx in 0..thick {
                    self.put(x as i64 + dx, y as i64 + dy, w, colour, what);
                }
            }
        }
    }

    fn dot(&mut self, p: V3, focus: f32, colour: [u8; 3], size: i64, what: u32) {
        if p[2] < NEAR {
            return;
        }
        let (x, y, w) = self.flat(p, focus);
        if x < -20.0 || y < -20.0 || x > self.width as f32 + 20.0 || y > self.height as f32 + 20.0 {
            return;
        }
        for dy in -size..=size {
            for dx in -size..=size {
                if dx * dx + dy * dy <= size * size {
                    let edge = dx * dx + dy * dy > (size - 1) * (size - 1);
                    self.put(x as i64 + dx, y as i64 + dy, w, if edge { [30, 30, 30] } else { colour }, what);
                }
            }
        }
    }
}
