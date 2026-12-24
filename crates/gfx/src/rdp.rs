//! The chip that draws: from triangles and rectangles on the screen to pixels in RDRAM. Its own 4 KB of texture memory
//! (with the odd rows' halves the other way round), the tiles, the three-point filter, two rounds of the combiner, the
//! blender, depth with its slope, and how much of a pixel is covered (8 points of it).
//!
//! RDRAM has a ninth bit for each byte, which only this chip sees; [`Rdp`] keeps them (two for each halfword).


use crate::rsp::{Command, Corner, Triangle};

/// Fields of the low word of the other modes.
mod low {
    pub const DEPTH_FROM_PRIMITIVE: u32 = 4;
    pub const ANTIALIAS: u32 = 8;
    pub const DEPTH_COMPARE: u32 = 0x10;
    pub const DEPTH_UPDATE: u32 = 0x20;
    pub const READ: u32 = 0x40;
    pub const COLOUR_ON_COVERAGE: u32 = 0x80;
    pub const COVERAGE_TIMES_ALPHA: u32 = 0x1000;
    pub const ALPHA_IS_COVERAGE: u32 = 0x2000;
    pub const FORCE_BLEND: u32 = 0x4000;
}

/// And of the high one.
mod high {
    pub const LOD: u32 = 0x1_0000;
    pub const SHARPEN: u32 = 0x2_0000;
    pub const DETAIL: u32 = 0x4_0000;
    pub const PERSPECTIVE: u32 = 0x8_0000;
    pub const PALETTE: u32 = 0x8000;
    pub const PALETTE_IS_IA: u32 = 0x4000;
    pub const FILTER: u32 = 0x2000;
}

#[derive(Clone, Copy, Debug, Default)]
struct Tile {
    format: u32,
    size: u32,
    /// In 64-bit words.
    line: u32,
    at: u32,
    palette: u32,
    mask: [u32; 2],
    shift: [u32; 2],
    clamp: [bool; 2],
    mirror: [bool; 2],
    /// Quarters of a texel.
    from: [i32; 2],
    to: [i32; 2],
}

#[derive(Clone, Copy, Debug, Default)]
struct Image {
    size: u32,
    width: u32,
    at: u32,
}

/// What the combiner is told: for each round `(a - b) * c + d`, colour and alpha.
#[derive(Clone, Copy, Debug, Default)]
struct Combine {
    colour: [[u8; 4]; 2],
    alpha: [[u8; 4]; 2],
}

impl Combine {
    /// Whether the round takes the first texture's colour, the second's (the numbers 1 and 2; 8 and 9 their alphas).
    fn takes(&self, round: usize) -> [bool; 2] {
        let ([a, b, m, d], alpha) = (self.colour[round], self.alpha[round]);
        [1, 2].map(|k| [a, b, m, d].contains(&k) || m == k + 7 || alpha.contains(&k))
    }
}

type Colour = [i32; 4];

/// The chip's state. One of these for each worker; the ninth bits are the [`Rdp`]'s.
#[derive(Clone)]
struct State {
    texture: Vec<u8>,
    tiles: [Tile; 8],
    from: Image,
    to: Image,
    depth_at: u32,
    /// Quarters of a pixel: left, top, right, bottom.
    scissor: [i32; 4],
    high: u32,
    low: u32,
    combine: Combine,
    /// Which of the two textures the combiner takes, in one round and in two.
    takes: [[bool; 2]; 2],
    fill: u32,
    primitive: Colour,
    environment: Colour,
    fog: Colour,
    blend: Colour,
    key_centre: Colour,
    key_scale: Colour,
    convert: [i32; 2],
    least_level: i32,
    level_fraction: i32,
    primitive_depth: (i32, i32),
}

pub struct Rdp {
    state: State,
    /// Two bits for each halfword of RDRAM.
    hidden: Vec<u8>,
    /// How many workers share the lines of the picture.
    pub workers: usize,
}

impl Default for Rdp {
    fn default() -> Self {
        Self::new()
    }
}

/// RDRAM and its ninth bits, written by several workers, each its own lines.
#[derive(Clone, Copy)]
struct Shared {
    words: *mut u32,
    len: usize,
    hidden: *mut u8,
    hidden_len: usize,
}

// SAFETY: see `Shared::halfword` and `put_halfword`.
unsafe impl Send for Shared {}
// SAFETY: likewise.
unsafe impl Sync for Shared {}

impl Shared {
    fn word(&self, a: u32) -> u32 {
        let k = (a & 0xFF_FFFF) as usize / 4;
        // SAFETY: inside; a word is only written by the worker its line belongs to, and textures are only read from
        // where nothing is drawn in the same go (`Rdp::draw` splits the list there).
        if k < self.len { unsafe { self.words.add(k).read_volatile() } } else { 0 }
    }

    fn halfword(&self, a: u32) -> u32 {
        self.word(a) >> (16 - 8 * (a & 2)) & 0xFFFF
    }

    fn put_halfword(&self, a: u32, v: u32) {
        let (k, s) = ((a & 0xFF_FFFF) as usize / 4, 16 - 8 * (a & 2));
        if k < self.len {
            // SAFETY: as in `word`. (A line of an odd number of halfwords would share a word; the drawing puts those with one worker.)
            unsafe { self.words.add(k).write_volatile(self.words.add(k).read_volatile() & !(0xFFFF << s) | (v & 0xFFFF) << s) }
        }
    }

    fn put_word(&self, a: u32, v: u32) {
        let k = (a & 0xFF_FFFF) as usize / 4;
        if k < self.len {
            // SAFETY: as in `word`.
            unsafe { self.words.add(k).write_volatile(v) }
        }
    }

    fn hidden(&self, a: u32) -> u32 {
        let k = (a & 0xFF_FFFF) as usize / 2;
        // SAFETY: as in `word`.
        if k < self.hidden_len { unsafe { u32::from(self.hidden.add(k).read()) } } else { 0 }
    }

    fn put_hidden(&self, a: u32, v: u32) {
        let k = (a & 0xFF_FFFF) as usize / 2;
        if k < self.hidden_len {
            // SAFETY: as in `word`.
            unsafe { self.hidden.add(k).write(v as u8 & 3) }
        }
    }
}

impl Rdp {
    pub fn new() -> Self {
        let state = State {
            texture: vec![0; 4096],
            tiles: Default::default(),
            from: Image::default(),
            to: Image { size: 2, width: 320, ..Image::default() },
            depth_at: 0,
            scissor: [0, 0, 1280, 960],
            high: 0,
            low: 0,
            combine: Combine::default(),
            takes: [[false; 2]; 2],
            fill: 0,
            primitive: [0; 4],
            environment: [0; 4],
            fog: [0; 4],
            blend: [0; 4],
            key_centre: [0; 4],
            key_scale: [0; 4],
            convert: [0; 2],
            least_level: 0,
            level_fraction: 0,
            primitive_depth: (0, 0),
        };
        Rdp { state, hidden: vec![0; 0x40_0000], workers: std::thread::available_parallelism().map_or(1, |n| n.get()).min(12) }
    }

    /// Where in RDRAM the picture is that is drawn to, and how many pixels a line of it has.
    pub fn target(&self) -> (u32, u32) {
        (self.state.to.at, self.state.to.width)
    }

    /// Its own two bits for each halfword of RDRAM: the rest of how much is covered, for the screen ([`crate::vi`]).
    pub fn hidden(&self) -> &[u8] {
        &self.hidden
    }

    /// Draws all of it. The lines are shared out among the workers; each goes through all commands. The result doesn't
    /// depend on how many there are.
    pub fn draw(&mut self, words: &mut [u32], commands: &[Command]) {
        let mut rest = commands;
        while !rest.is_empty() {
            let n = self.together(rest);
            let (now, later) = rest.split_at(n);
            rest = later;
            let shared = Shared { words: words.as_mut_ptr(), len: words.len(), hidden: self.hidden.as_mut_ptr(), hidden_len: self.hidden.len() };
            let workers = if now.len() < 64 { 1 } else { self.workers.max(1) as i32 };
            let state = &self.state;
            let one = |k: i32| {
                let mut p = Pen { s: state.clone(), ram: shared, worker: k, workers };
                now.iter().for_each(|c| p.obey(c));
                p.s
            };
            let after = std::thread::scope(|scope| {
                let one = &one;
                let others: Vec<_> = (1..workers).map(|k| scope.spawn(move || one(k))).collect();
                let s = one(0);
                others.into_iter().for_each(|o| {
                    o.join().expect("a worker drawing");
                });
                s
            });
            self.state = after;
        }
    }

    /// How many of the commands can be shared out in one go: up to a texture taken from a picture drawn in this one, or
    /// another picture begun.
    fn together(&self, commands: &[Command]) -> usize {
        let (mut to, mut width) = (self.state.to.at, self.state.to.width << self.state.to.size >> 1);
        let mut pictures: Vec<(u32, u32)> = vec![(to, to + width * 480), (self.state.depth_at, self.state.depth_at + width * 480)];
        let mut drawn = false;
        for (k, c) in commands.iter().enumerate() {
            match *c {
                Command::Raw(a, b) => match a >> 24 {
                    0xFF => {
                        let b = b & 0xFF_FFFF;
                        if drawn && b != to {
                            return k;
                        }
                        (to, width) = (b, ((a & 0xFFF) + 1) << (a >> 19 & 3) >> 1);
                        pictures.push((to, to + width * 480));
                    }
                    0xFE => pictures.push((b & 0xFF_FFFF, (b & 0xFF_FFFF) + width * 480)),
                    0xFD if drawn && pictures.iter().any(|p| (p.0..p.1).contains(&(b & 0xFF_FFFF))) => return k,
                    0xF6 => drawn = true,
                    _ => {}
                },
                _ => drawn = true,
            }
        }
        commands.len()
    }
}

/// One worker.
struct Pen {
    s: State,
    ram: Shared,
    worker: i32,
    workers: i32,
}

/// What a pixel of a triangle or a rectangle has to work with.
struct Pixel {
    x: i32,
    y: i32,
    /// How many of its 8 points are inside, and whether the first of them is.
    covered: i32,
    centre: bool,
    shade: Colour,
    /// `s`, `t` here, a pixel to the right, a pixel below, in 32nds of a texel.
    at: [[f32; 2]; 3],
    depth: i32,
    slope: i32,
}

impl Pen {
    fn mine(&self, y: i32) -> bool {
        y.rem_euclid(self.workers) == self.worker
    }

    fn obey(&mut self, c: &Command) {
        match c {
            Command::Triangle(t) => self.triangle(t),
            Command::TextureRectangle(w) => self.texture_rectangle(w),
            &Command::Raw(a, b) => self.command(a, b),
        }
    }

    fn command(&mut self, a: u32, b: u32) {
        let colour = [24, 16, 8, 0].map(|s| (b >> s & 0xFF) as i32);
        let corners = || ([(a >> 12 & 0xFFF) as i32, (a & 0xFFF) as i32], [(b >> 12 & 0xFFF) as i32, (b & 0xFFF) as i32], (b >> 24 & 7) as usize);
        let s = &mut self.s;
        match a >> 24 {
            // Changes of some bits only.
            0xE2 | 0xE3 => {
                let n = (a & 0xFF) + 1;
                let shift = 32u32.saturating_sub((a >> 8 & 0xFF) + n);
                let mask = ((1u64 << n) - 1 << shift) as u32;
                let w = if a >> 24 == 0xE2 { &mut s.low } else { &mut s.high };
                *w = *w & !mask | b & mask;
            }
            0xEF => (s.high, s.low) = (a & 0xFF_FFFF, b),
            // (Everything is done in order: nothing to wait for.)
            0xE6..=0xE9 => {}
            0xEA => {
                for (k, (c, z)) in [(1, (24, 16)), (2, (8, 0))] {
                    (s.key_centre[k], s.key_scale[k]) = ((b >> c & 0xFF) as i32, (b >> z & 0xFF) as i32);
                }
            }
            0xEB => (s.key_centre[0], s.key_scale[0]) = ((b >> 8 & 0xFF) as i32, (b & 0xFF) as i32),
            0xEC => s.convert = [(b >> 9 & 0x1FF) as i32, (b & 0x1FF) as i32],
            0xED => s.scissor = [(a >> 12 & 0xFFF) as i32, (a & 0xFFF) as i32, (b >> 12 & 0xFFF) as i32, (b & 0xFFF) as i32],
            0xEE => s.primitive_depth = (((b >> 16 & 0x7FFF) << 3) as i32, (b & 0xFFFF) as i32),
            0xF0 => {
                let (from, to, tile) = corners();
                self.load_palette(from, to, tile);
            }
            0xF2 => {
                let (from, to, tile) = corners();
                (s.tiles[tile].from, s.tiles[tile].to) = (from, to);
            }
            0xF3 => {
                let (from, to, tile) = corners();
                self.load_block(from, to, tile);
            }
            0xF4 => {
                let (from, to, tile) = corners();
                self.load_tile(from, to, tile);
            }
            0xF5 => {
                let t = &mut s.tiles[(b >> 24 & 7) as usize];
                *t = Tile {
                    format: a >> 21 & 7,
                    size: a >> 19 & 3,
                    line: a >> 9 & 0x1FF,
                    at: a & 0x1FF,
                    palette: b >> 20 & 15,
                    mask: [b >> 4 & 15, b >> 14 & 15],
                    shift: [b & 15, b >> 10 & 15],
                    clamp: [b >> 9 & 1 != 0, b >> 19 & 1 != 0],
                    mirror: [b >> 8 & 1 != 0, b >> 18 & 1 != 0],
                    from: t.from,
                    to: t.to,
                };
            }
            // (Its corners are the other way round.)
            0xF6 => self.rectangle([(b >> 12 & 0xFFF) as i32, (b & 0xFFF) as i32, (a >> 12 & 0xFFF) as i32, (a & 0xFFF) as i32], None),
            0xF7 => s.fill = b,
            0xF8 => s.fog = colour,
            0xF9 => s.blend = colour,
            0xFA => {
                s.primitive = colour;
                (s.least_level, s.level_fraction) = ((a >> 8 & 0x1F) as i32, (a & 0xFF) as i32);
            }
            0xFB => s.environment = colour,
            0xFC => {
                let f = |w: u32, at: u32, bits: u32| (w >> at & ((1 << bits) - 1)) as u8;
                s.combine = Combine {
                    colour: [[f(a, 20, 4), f(b, 28, 4), f(a, 15, 5), f(b, 15, 3)], [f(a, 5, 4), f(b, 24, 4), f(a, 0, 5), f(b, 6, 3)]],
                    alpha: [[f(a, 12, 3), f(b, 12, 3), f(a, 9, 3), f(b, 9, 3)], [f(b, 21, 3), f(b, 3, 3), f(b, 18, 3), f(b, 0, 3)]],
                };
                // (The second round has them the other way round; a single one has the first in both places.)
                let (first, second) = (s.combine.takes(0), s.combine.takes(1));
                s.takes = [[second[0] || second[1], false], [first[0] || second[1], first[1] || second[0]]];
            }
            0xFD | 0xFF => {
                let i = Image { size: a >> 19 & 3, width: (a & 0xFFF) + 1, at: b & 0xFF_FFFF };
                *(if a >> 24 == 0xFD { &mut s.from } else { &mut s.to }) = i;
            }
            0xFE => s.depth_at = b & 0xFF_FFFF,
            _ => {}
        }
    }

    // Texture memory.

    fn put(&mut self, at: u32, v: u8) {
        self.s.texture[at as usize & 0xFFF] = v;
    }

    /// One row of `texels` from RDRAM, to the byte `at` of texture memory; `odd`: its words' halves change places.
    fn load_row(&mut self, from: u32, at: u32, texels: u32, size: u32, odd: bool) {
        let ram = self.ram;
        let byte = |a: u32| (ram.word(a) >> (24 - 8 * (a & 3))) as u8;
        let swap = if odd { 4 } else { 0 };
        if size == 3 {
            // Red and green in the lower half of the memory, blue and alpha in the upper.
            for k in 0..texels {
                let to = ((at + 2 * k) & 0x7FF) ^ swap;
                for (o, half) in [(0, 0), (1, 0), (2, 0x800), (3, 0x800)] {
                    self.put(to + half + (o & 1), byte(from + 4 * k + o));
                }
            }
        } else {
            // (Whole words of 8 bytes.)
            for k in 0..((texels << size >> 1) + 7) & !7 {
                self.put((at + k) ^ swap, byte(from + k));
            }
        }
    }

    fn load_tile(&mut self, from: [i32; 2], to: [i32; 2], tile: usize) {
        (self.s.tiles[tile].from, self.s.tiles[tile].to) = (from, to);
        let (t, i) = (self.s.tiles[tile], self.s.from);
        let (left, top) = ((from[0] >> 2) as u32, (from[1] >> 2) as u32);
        let (texels, rows) = (((to[0] >> 2) as u32 + 1).saturating_sub(left), ((to[1] >> 2) as u32 + 1).saturating_sub(top));
        for k in 0..rows.min(1024) {
            let at = i.at + ((i.width * (top + k) + left) << i.size >> 1);
            self.load_row(at, t.at * 8 + t.line * 8 * k, texels, i.size, k & 1 != 0);
        }
    }

    /// Texels in one piece; a counter that grows by `to[1]` 2048ths a word says which row it is, so whether to change halves.
    fn load_block(&mut self, from: [i32; 2], to: [i32; 2], tile: usize) {
        (self.s.tiles[tile].from, self.s.tiles[tile].to) = (from, to);
        let (t, i) = (self.s.tiles[tile], self.s.from);
        let (left, top, step) = (from[0] as u32, from[1] as u32, to[1] as u32);
        let texels = (to[0] as u32 + 1).saturating_sub(left).min(2048);
        let at = i.at + ((i.width * top + left) << i.size >> 1);
        // A word of 8 bytes of RDRAM has 2 texels of 32 bits, else 4 of 16, 8 of 8.
        let each = 16 >> i.size;
        let words = texels.div_ceil(each);
        for k in 0..words {
            let odd = (k * step) >> 11 & 1 != 0;
            let to = t.at * 8 + if i.size == 3 { 4 * k } else { 8 * k };
            self.load_row(at + 8 * k, to, each, i.size, odd);
        }
    }

    /// Each colour of a palette is there four times.
    fn load_palette(&mut self, from: [i32; 2], to: [i32; 2], tile: usize) {
        (self.s.tiles[tile].from, self.s.tiles[tile].to) = (from, to);
        let (t, i) = (self.s.tiles[tile], self.s.from);
        let (left, top) = ((from[0] >> 2) as u32, (from[1] >> 2) as u32);
        for k in 0..((to[0] >> 2) as u32 + 1).saturating_sub(left).min(256) {
            let v = self.ram.halfword(i.at + 2 * (i.width * top + left + k));
            for c in 0..4 {
                self.put(t.at * 8 + 8 * k + 2 * c, (v >> 8) as u8);
                self.put(t.at * 8 + 8 * k + 2 * c + 1, v as u8);
            }
        }
    }

    fn texel(&self, t: &Tile, s: i32, r: i32) -> Colour {
        let (s, r) = (s as u32, r as u32);
        let swap = if r & 1 != 0 { 4 } else { 0 };
        let row = t.at * 8 + t.line * 8 * r;
        let byte = |a: u32| u32::from(self.s.texture[a as usize & 0xFFF]);
        let pair = |a: u32| byte(a) << 8 | byte(a | 1);
        let palette = self.s.high & high::PALETTE != 0;
        let look_up = |i: u32| {
            let v = pair(0x800 + 8 * i);
            if self.s.high & high::PALETTE_IS_IA != 0 { grey(v >> 8, v & 0xFF) } else { five(v) }
        };
        match t.size {
            0 => {
                let v = byte((row + s / 2) ^ swap) >> (4 - 4 * (s & 1)) & 15;
                match t.format {
                    _ if palette => look_up(t.palette << 4 | v),
                    3 => {
                        let i = v >> 1;
                        grey(i << 5 | i << 2 | i >> 1, 255 * (v & 1))
                    }
                    _ => grey(v * 17, v * 17),
                }
            }
            1 => {
                let v = byte((row + s) ^ swap);
                match t.format {
                    _ if palette => look_up(v),
                    3 => grey((v >> 4) * 17, (v & 15) * 17),
                    _ => grey(v, v),
                }
            }
            2 => {
                let v = pair((row + 2 * s) ^ swap);
                match t.format {
                    _ if palette => look_up(v >> 8),
                    3 => grey(v >> 8, v & 0xFF),
                    _ => five(v),
                }
            }
            _ => {
                let a = ((row + 2 * s) & 0x7FF) ^ swap;
                let (rg, ba) = (pair(a), pair(a + 0x800));
                [rg >> 8, rg & 0xFF, ba >> 8, ba & 0xFF].map(|v| v as i32)
            }
        }
    }

    /// A tile's colour at `at` (32nds of a texel, before the tile's own shift).
    fn sample(&self, tile: usize, at: [f32; 2]) -> Colour {
        let t = &self.s.tiles[tile & 7];
        let filter = self.s.high & high::FILTER != 0;
        let (mut near, mut next, mut part) = ([0; 2], [0; 2], [0; 2]);
        for k in 0..2 {
            // (17 bits after the division, 16 further on.)
            let v = at[k].clamp(-65536.0, 65535.0).floor() as i32;
            let v = i32::from(if t.shift[k] > 10 { v << (16 - t.shift[k]) } else { v.clamp(-32768, 32767) >> t.shift[k] } as i16);
            let v = v - (t.from[k] << 3);
            let (mut whole, mut fraction) = (v >> 5, v & 31);
            let last = (t.to[k] >> 2) - (t.from[k] >> 2);
            let clamps = t.clamp[k] || t.mask[k] == 0;
            if clamps {
                if v < 0 {
                    (whole, fraction) = (0, 0);
                } else if v >> 3 >= t.to[k] - t.from[k] {
                    (whole, fraction) = (last, 0);
                }
            }
            let fold = |v: i32| {
                if t.mask[k] == 0 {
                    return v;
                }
                let bits = t.mask[k].min(10);
                let v = if t.mirror[k] && v >> bits & 1 != 0 { !v } else { v };
                v & ((1 << bits) - 1)
            };
            (near[k], next[k], part[k]) = (fold(whole), fold(whole + 1), fraction);
        }
        let base = self.texel(t, near[0], near[1]);
        if !filter || part == [0, 0] {
            return base;
        }
        // Of the four around it the three nearest.
        let (right, below) = (self.texel(t, next[0], near[1]), self.texel(t, near[0], next[1]));
        let [s, r] = part;
        if s + r < 32 {
            [0, 1, 2, 3].map(|c| base[c] + ((s * (right[c] - base[c]) + r * (below[c] - base[c]) + 16) >> 5))
        } else {
            let far = self.texel(t, next[0], next[1]);
            [0, 1, 2, 3].map(|c| far[c] + (((32 - s) * (below[c] - far[c]) + (32 - r) * (right[c] - far[c]) + 16) >> 5))
        }
    }

    /// The two texture colours of a pixel, and the part of the way to the next smaller picture.
    fn textures(&self, p: &Pixel, tile: usize, levels: i32) -> (Colour, Colour, i32) {
        let two = self.s.high >> 20 & 3 == 1;
        let (detail, sharpen) = (self.s.high & high::DETAIL != 0, self.s.high & high::SHARPEN != 0);
        let (mut one, mut other, mut part) = (tile, tile + 1, 0);
        // Without levels the two rounds have the tile and the one after it.
        if self.s.high & high::LOD != 0 {
            let far = |a: [f32; 2], b: [f32; 2]| (a[0] - b[0]).abs().max((a[1] - b[1]).abs());
            let least = self.s.least_level as f32 / 32.0;
            let texels = (far(p.at[1], p.at[0]).max(far(p.at[2], p.at[0])) / 32.0).max(least);
            let near = texels < 1.0;
            let level = if near { 0 } else { texels.log2().floor() as i32 };
            let distant = level >= levels;
            let level = level.min(levels);
            part = if near && !detail && !sharpen {
                0
            } else if distant && !near {
                255
            } else if near {
                (texels * 256.0) as i32 - if sharpen { 256 } else { 0 }
            } else {
                ((texels / (1 << level) as f32 - 1.0) * 256.0) as i32
            };
            let level = level as usize;
            (one, other) = if detail {
                (tile + level + usize::from(!near), tile + level + 1 + usize::from(!near && !distant))
            } else {
                (tile + level, tile + level + usize::from(!distant && (sharpen || !near)))
            };
        }
        let takes = self.s.takes[usize::from(two)];
        let a = if takes[0] { self.sample(one, p.at[0]) } else { [0; 4] };
        (a, if two && takes[1] { self.sample(other, p.at[0]) } else { a }, part.clamp(-256, 255))
    }

    // Shapes.

    fn cycle(&self) -> u32 {
        self.s.high >> 20 & 3
    }

    fn triangle(&mut self, t: &Triangle) {
        let c = &t.corners;
        let (dx1, dy1, dx2, dy2) = (c[1].x - c[0].x, c[1].y - c[0].y, c[2].x - c[0].x, c[2].y - c[0].y);
        let area = dx1 * dy2 - dy1 * dx2;
        // How something the corners have changes along x and y.
        let slope = |of: &dyn Fn(&Corner) -> f32| {
            let (a, b, o) = (of(&c[1]) - of(&c[0]), of(&c[2]) - of(&c[0]), of(&c[0]));
            let (x, y) = ((a * dy2 - b * dy1) / area, (b * dx1 - a * dx2) / area);
            Plane { o: o - x * c[0].x - y * c[0].y, x, y }
        };
        let shades = [0, 1, 2, 3].map(|k| slope(&|c: &Corner| c.rgba[k]));
        let depth = slope(&|c: &Corner| c.z);
        let divided = self.s.high & high::PERSPECTIVE != 0;
        // (The largest 1/w is made 1, as the microcode does it.)
        let most = c.iter().fold(0.0f32, |m, c| m.max(c.iw));
        let inverse = slope(&|c: &Corner| if divided { c.iw / most } else { 1.0 });
        let [s, r] = [slope(&|c: &Corner| if divided { c.s * c.iw / most } else { c.s }), slope(&|c: &Corner| if divided { c.t * c.iw / most } else { c.t })];
        let step = if self.s.low & low::DEPTH_FROM_PRIMITIVE != 0 { self.s.primitive_depth.1 } else { ((depth.x.abs() + depth.y.abs()).min(65535.0)) as i32 };
        let slope_bits = steepness(step);
        let mut by_y = *c;
        by_y.sort_by(|a, b| a.y.total_cmp(&b.y));
        let [top, middle, bottom] = by_y;
        let edge = |a: &Corner, b: &Corner, y: f32| a.x + (b.x - a.x) * (y - a.y) / (b.y - a.y);
        let sides = |y: f32| {
            if y < top.y || y >= bottom.y {
                return None;
            }
            let long = edge(&top, &bottom, y);
            let short = if y < middle.y { edge(&top, &middle, y) } else { edge(&middle, &bottom, y) };
            Some((long.min(short), long.max(short)))
        };
        let at = |x: f32, y: f32| {
            let w = inverse.at(x, y);
            let w = if w > 1e-9 { w } else { 1e-9 };
            [s.at(x, y) / w, r.at(x, y) / w]
        };
        let first = self.first_texture(t.textured);
        self.lines(top.y, bottom.y, sides, |pen, x, y, covered, centre| {
            let (fx, fy) = (x as f32, y as f32);
            // Outside of the triangle (its edge's pixels) what it carries goes on, up to what there can be.
            let shade = if t.shaded { [0, 1, 2, 3].map(|k| (shades[k].at(fx, fy) as i32).clamp(0, 255)) } else { [0; 4] };
            let p = Pixel { x, y, covered, centre, shade, at: if first { [at(fx, fy), at(fx + 1.0, fy), at(fx, fy + 1.0)] } else { [[0.0; 2]; 3] }, depth: (depth.at(fx, fy) as i32).clamp(0, 0x3FFFF), slope: slope_bits };
            pen.pixel(&p, t.tile as usize, i32::from(t.levels), t.depth);
        });
    }

    /// Whether the textures are asked for at all (by the combiner), so whether to work out where in them it is.
    fn first_texture(&self, on: bool) -> bool {
        // (The combiner may take them without the triangle having any: the last ones are still there, at 0.)
        on && self.cycle() < 2
    }

    /// Goes through the pixels between two sides, given for each quarter of a line, inside the scissor.
    fn lines(&mut self, top: f32, bottom: f32, sides: impl Fn(f32) -> Option<(f32, f32)>, mut each: impl FnMut(&Self, i32, i32, i32, bool)) {
        let [left, above, right, below] = self.s.scissor;
        let width = self.s.to.width as i32;
        let (first, last) = ((top.floor() as i32).max(above >> 2), (bottom.ceil() as i32).min((below + 3) >> 2));
        let (left, right) = (left as f32 / 4.0, (right as f32 / 4.0).min(width as f32));
        for y in first..last {
            if !self.mine(y) {
                continue;
            }
            let mut quarters = [None; 4];
            let (mut from, mut to) = (i32::MAX, i32::MIN);
            for (k, q) in quarters.iter_mut().enumerate() {
                let at = y as f32 + k as f32 / 4.0;
                if (at * 4.0) as i32 >= below || ((at * 4.0) as i32) < above {
                    continue;
                }
                if let Some((a, b)) = sides(at) {
                    let (a, b) = (a.max(left), b.min(right));
                    if a < b {
                        *q = Some((a, b));
                        from = from.min(a.floor() as i32);
                        to = to.max(b.ceil() as i32);
                    }
                }
            }
            for x in from.max(0)..to.min(width) {
                // Two points in each quarter of a line, those of every other one a quarter further on.
                let mut covered = 0;
                let mut centre = false;
                for (k, q) in quarters.iter().enumerate() {
                    if let Some((a, b)) = *q {
                        for p in 0..2 {
                            let at = x as f32 + (2 * p + (k as i32 & 1)) as f32 / 4.0;
                            if a <= at && at < b {
                                covered += 1;
                                centre |= k == 0 && p == 0;
                            }
                        }
                    }
                }
                if covered != 0 {
                    each(self, x, y, covered, centre);
                }
            }
        }
    }

    /// `[left, top, right, bottom]` in quarters of a pixel; with a texture: tile, `s`, `t`, their steps, changed places.
    fn rectangle(&mut self, at: [i32; 4], texture: Option<(usize, [f32; 2], [f32; 2], bool)>) {
        let cycle = self.cycle();
        let [left, top, mut right, mut bottom] = at;
        if cycle >= 2 {
            // Whole pixels, the last ones too.
            (right, bottom) = ((right | 3) + 1, (bottom | 3) + 1);
        }
        let place = |x: i32, y: i32| {
            let Some((_, from, step, turned)) = texture else { return [0.0; 2] };
            let (a, b) = ((x - (left >> 2)) as f32, (y - (top >> 2)) as f32);
            let (a, b) = if turned { (b, a) } else { (a, b) };
            [from[0] + a * step[0], from[1] + b * step[1]]
        };
        let tile = texture.map_or(0, |t| t.0);
        let (l, r) = (left as f32 / 4.0, right as f32 / 4.0);
        let (above, below) = (top as f32 / 4.0, bottom as f32 / 4.0);
        let sides = |y: f32| (y >= above && y < below).then_some((l, r));
        self.lines(above, below, sides, |pen, x, y, covered, centre| match cycle {
            3 => pen.fill(x, y),
            2 => {
                let s = pen.sample(tile, place(x, y));
                pen.copy(x, y, s);
            }
            _ => {
                let p = Pixel { x, y, covered, centre, shade: [0; 4], at: [place(x, y), place(x + 1, y), place(x, y + 1)], depth: 0, slope: 0 };
                pen.pixel(&p, tile, 0, pen.s.low & low::DEPTH_FROM_PRIMITIVE != 0);
            }
        });
    }

    fn texture_rectangle(&mut self, w: &[u32; 4]) {
        let half = |v: u32| f32::from(v as i16);
        // Steps are in 1024ths of a texel; in copy mode for four pixels at once.
        let mut step = [half(w[3] >> 16) / 32.0, half(w[3]) / 32.0];
        if self.cycle() == 2 {
            step[0] /= 4.0;
        }
        let at = [(w[1] >> 12 & 0xFFF) as i32, (w[1] & 0xFFF) as i32, (w[0] >> 12 & 0xFFF) as i32, (w[0] & 0xFFF) as i32];
        self.rectangle(at, Some(((w[1] >> 24 & 7) as usize, [half(w[2] >> 16), half(w[2])], step, w[0] >> 24 == 0xE5)));
    }

    // Pixels.

    fn fill(&self, x: i32, y: i32) {
        let i = &self.s.to;
        let at = i.at + (((y as u32) * i.width + x as u32) << i.size >> 1);
        match i.size {
            3 => {
                self.ram.put_word(at, self.s.fill);
                self.ram.put_hidden(at, 3 * (self.s.fill >> 16 & 1));
                self.ram.put_hidden(at + 2, 3 * (self.s.fill & 1));
            }
            2 => {
                let v = self.s.fill >> if x & 1 == 0 { 16 } else { 0 } & 0xFFFF;
                self.ram.put_halfword(at, v);
                self.ram.put_hidden(at, 3 * (v & 1));
            }
            _ => {
                let v = self.s.fill >> (24 - 8 * (x & 3)) & 0xFF;
                let was = self.ram.halfword(at & !1);
                self.ram.put_halfword(at & !1, if at & 1 == 0 { v << 8 | was & 0xFF } else { was & 0xFF00 | v });
            }
        }
    }

    fn copy(&self, x: i32, y: i32, c: Colour) {
        if self.s.low & 1 != 0 && c[3] < 128 {
            return;
        }
        self.write(x, y, c, if c[3] != 0 { 7 } else { 0 });
    }

    /// The picture's colour here, and how much of the pixel it covers (less 1).
    fn read(&self, x: i32, y: i32) -> (Colour, i32) {
        let i = &self.s.to;
        let at = i.at + (((y as u32) * i.width + x as u32) << i.size >> 1);
        let readable = self.s.low & low::READ != 0;
        match i.size {
            2 => {
                let v = self.ram.halfword(at);
                let covered = if readable { ((v & 1) << 2 | self.ram.hidden(at)) as i32 } else { 7 };
                // (Without the lowest bits filled up, as the blender gets them.)
                ([(v >> 8 & 0xF8) as i32, (v >> 3 & 0xF8) as i32, (v << 2 & 0xF8) as i32, covered << 5], covered)
            }
            3 => {
                let v = self.ram.word(at);
                let covered = if readable { (v >> 5 & 7) as i32 } else { 7 };
                ([(v >> 24) as i32, (v >> 16 & 0xFF) as i32, (v >> 8 & 0xFF) as i32, covered << 5], covered)
            }
            _ => {
                let v = self.ram.halfword(at & !1) >> (8 - 8 * (at & 1)) & 0xFF;
                ([v as i32, v as i32, v as i32, 0xE0], 7)
            }
        }
    }

    fn write(&self, x: i32, y: i32, c: Colour, covered: i32) {
        let i = &self.s.to;
        let at = i.at + (((y as u32) * i.width + x as u32) << i.size >> 1);
        let [r, g, b, _] = c.map(|v| v as u32);
        match i.size {
            2 => {
                self.ram.put_halfword(at, r >> 3 << 11 | g >> 3 << 6 | b >> 3 << 1 | covered as u32 >> 2);
                self.ram.put_hidden(at, covered as u32 & 3);
            }
            3 => self.ram.put_word(at, r << 24 | g << 16 | b << 8 | (covered as u32) << 5),
            _ => {
                let was = self.ram.halfword(at & !1);
                self.ram.put_halfword(at & !1, if at & 1 == 0 { r << 8 | was & 0xFF } else { was & 0xFF00 | r });
            }
        }
    }

    fn pixel(&self, p: &Pixel, tile: usize, levels: i32, with_depth: bool) {
        let s = &self.s;
        let two = self.cycle() == 1;
        // Depth first where the colours have no say in it: most of what is hidden ends here. (`wraps`: how much is covered
        // together with what is there; read again below.)
        let at = s.depth_at + 2 * ((p.y as u32) * s.to.width + p.x as u32);
        let (z, slope) = if s.low & low::DEPTH_FROM_PRIMITIVE != 0 { (s.primitive_depth.0, steepness(s.primitive_depth.1)) } else { (p.depth, p.slope) };
        let compares = with_depth && s.low & low::DEPTH_COMPARE != 0;
        let test = |wraps| depth_test(s.low >> 10 & 3, z, slope, self.ram.halfword(at), self.ram.hidden(at), wraps);
        if compares && !test(true).0 && !test(false).0 {
            return;
        }
        let (one, other, part) = self.textures(p, tile, levels);
        let noise = grain(p.x, p.y);
        // The combiner: one round is the second's settings.
        let mut c = [0; 4];
        if two {
            c = self.combine(0, c, one, other, p.shade, part, noise);
        }
        c = if two { self.combine(1, c, other, one, p.shade, part, noise) } else { self.combine(1, c, one, one, p.shade, part, noise) };
        let c = c.map(clipped);

        // How much of the pixel, and the alpha.
        let mut covered = p.covered;
        let full = c[3] + i32::from(c[3] == 255);
        let mut alpha = c[3];
        if s.low & low::COVERAGE_TIMES_ALPHA != 0 {
            let both = (full * covered + 4) >> 3;
            covered = both >> 5 & 15;
            if s.low & low::ALPHA_IS_COVERAGE != 0 {
                alpha = both.min(255);
            }
        } else if s.low & low::ALPHA_IS_COVERAGE != 0 {
            alpha = (covered << 5).min(255);
        }
        let antialias = s.low & low::ANTIALIAS != 0;
        if antialias && covered == 0 || !antialias && !p.centre {
            return;
        }
        if s.low & 1 != 0 && alpha < if s.low & 2 != 0 { noise & 0xFF } else { s.blend[3] } {
            return;
        }

        let (memory, there) = self.read(p.x, p.y);
        let wraps = (covered + there) & 8 != 0;
        // Depth.
        let (passes, farther) = if compares { test(wraps) } else { (true, true) };
        if !passes {
            return;
        }
        let blends = s.low & low::FORCE_BLEND != 0 || !wraps && antialias && farther;
        let mut out = [c[0], c[1], c[2], alpha];
        let pixel = out;
        if two {
            out = self.blend(0, out, pixel, memory, p.shade[3], true, true);
        }
        // (In one round the blender has the first's settings, unlike the combiner.)
        let last = u32::from(two);
        let before = out;
        out = self.blend(last, out, pixel, memory, p.shade[3], blends, s.low & low::FORCE_BLEND != 0);
        if s.low & low::COLOUR_ON_COVERAGE != 0 && !wraps {
            // Only how much is covered changes.
            out = self.input(s.low >> (22 - 2 * last) & 3, before, memory);
        }
        let out = self.dither(p.x, p.y, out);
        let covered = match s.low >> 8 & 3 {
            0 if blends => if wraps { 7 } else { covered + there },
            0 => covered - 1,
            1 => covered + there,
            2 => 7,
            _ => there,
        } & 7;
        self.write(p.x, p.y, out, covered);
        if with_depth && s.low & low::DEPTH_UPDATE != 0 {
            let (v, h) = pack_depth(z, slope);
            self.ram.put_halfword(at, v);
            self.ram.put_hidden(at, h);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn combine(&self, round: usize, last: Colour, one: Colour, other: Colour, shade: Colour, part: i32, noise: i32) -> Colour {
        let s = &self.s;
        let source = |k: u8, c: usize| match k {
            0 => last[c],
            1 => one[c],
            2 => other[c],
            3 => s.primitive[c],
            4 => shade[c],
            _ => s.environment[c],
        };
        let mut out = [0; 4];
        let [a, b, m, d] = s.combine.colour[round];
        for (c, out) in out[..3].iter_mut().enumerate() {
            let a = match a {
                0..=5 => source(a, c),
                6 => 256,
                7 => (noise & 7) << 5 | 0x10,
                _ => 0,
            };
            let b = match b {
                0..=5 => source(b, c),
                6 => s.key_centre[c],
                7 => s.convert[0],
                _ => 0,
            };
            let m = match m {
                0..=5 => source(m, c),
                6 => s.key_scale[c],
                7..=12 => source(m - 7, 3),
                13 => part,
                14 => s.level_fraction,
                15 => s.convert[1],
                _ => 0,
            };
            let d = match d {
                0..=5 => source(d, c),
                6 => 256,
                _ => 0,
            };
            *out = wrapped((wrapped(a) - wrapped(b)) * nine(m) + (wrapped(d) << 8) + 0x80 >> 8);
        }
        let [a, b, m, d] = s.combine.alpha[round];
        let plain = |k: u8| match k {
            0..=5 => source(k, 3),
            6 => 256,
            _ => 0,
        };
        let m = match m {
            0 => part,
            1..=5 => source(m, 3),
            6 => s.level_fraction,
            _ => 0,
        };
        out[3] = wrapped((wrapped(plain(a)) - wrapped(plain(b))) * nine(m) + (wrapped(plain(d)) << 8) + 0x80 >> 8);
        out
    }

    /// The blender's colours: the pixel's, the picture's, two registers.
    fn input(&self, k: u32, pixel: Colour, memory: Colour) -> Colour {
        match k {
            0 => pixel,
            1 => memory,
            2 => self.s.blend,
            _ => self.s.fog,
        }
    }

    /// One round of `(p * a + m * b) / (a + b)`. `now` is the colour so far, `first` the combiner's (its alpha).
    #[allow(clippy::too_many_arguments)]
    fn blend(&self, round: u32, now: Colour, first: Colour, memory: Colour, shade: i32, blends: bool, forced: bool) -> Colour {
        let f = |at: u32| self.s.low >> (at - 2 * round) & 3;
        let p = self.input(f(30), now, memory);
        if !blends {
            return p;
        }
        let m = self.input(f(22), now, memory);
        let a = match f(26) {
            0 => first[3],
            1 => self.s.fog[3],
            2 => shade,
            _ => 0,
        } >> 3;
        let b = match f(18) {
            0 => 31 - a,
            1 => memory[3] >> 3,
            2 => 31,
            _ => 0,
        };
        let mut out = now;
        for c in 0..3 {
            let sum = p[c] * a + m[c] * (b + 1);
            out[c] = (if forced { sum >> 5 } else { sum / (a + b + 1) }).clamp(0, 255);
        }
        out
    }

    /// Colours lose their lowest three bits; which way a pixel is rounded depends on where it is.
    fn dither(&self, x: i32, y: i32, c: Colour) -> Colour {
        const MAGIC: [i32; 16] = [0, 6, 1, 7, 4, 2, 5, 3, 3, 5, 2, 4, 7, 1, 6, 0];
        const BAYER: [i32; 16] = [0, 4, 1, 5, 4, 0, 5, 1, 3, 7, 2, 6, 7, 3, 6, 2];
        let k = ((y & 3) << 2 | x & 3) as usize;
        let edge = match self.s.high >> 6 & 3 {
            0 => MAGIC[k],
            1 => BAYER[k],
            2 => grain(y, x) & 7,
            _ => return c,
        };
        [0, 1, 2, 3].map(|n| if n < 3 && c[n] & 7 > edge { if c[n] > 247 { 255 } else { (c[n] & 0xF8) + 8 } } else { c[n] })
    }
}

/// A value over the screen: `o` at 0, 0, and what it grows by along `x` and `y`.
#[derive(Clone, Copy)]
struct Plane {
    o: f32,
    x: f32,
    y: f32,
}

impl Plane {
    fn at(&self, x: f32, y: f32) -> f32 {
        self.o + self.x * x + self.y * y
    }
}

fn grey(i: u32, a: u32) -> Colour {
    [i as i32, i as i32, i as i32, a as i32]
}

/// Five bits a colour, one of alpha.
fn five(v: u32) -> Colour {
    let up = |v: u32| (v << 3 | v >> 2) as i32;
    [up(v >> 11 & 31), up(v >> 6 & 31), up(v >> 1 & 31), if v & 1 != 0 { 255 } else { 0 }]
}

/// The combiner's numbers have nine bits; the topmost quarter of them stands for less than 0.
fn wrapped(v: i32) -> i32 {
    let v = v & 0x1FF;
    if v >= 0x180 { v - 0x200 } else { v }
}

/// The factor's ninth bit is its sign.
fn nine(v: i32) -> i32 {
    (v & 0x1FF) << 23 >> 23
}

fn clipped(v: i32) -> i32 {
    v.clamp(0, 255)
}

/// A number that looks random, the same each time for the same place.
fn grain(x: i32, y: i32) -> i32 {
    let mut h = (x as u32).wrapping_mul(0x9E37_79B1) ^ (y as u32).wrapping_mul(0x85EB_CA77);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    (h >> 16 & 0x1FF) as i32
}

/// Four bits for how steep something is: the power of two that is no less.
fn steepness(step: i32) -> i32 {
    match step & 0xFFFF {
        0 => 0,
        v => (32 - (v as u32).leading_zeros() as i32).min(15),
    }
}

/// Depth is kept with 14 bits, finer the further it is, and the steepness with 4: 16 in the halfword, 2 in the hidden bits.
fn pack_depth(z: i32, slope: i32) -> (u32, u32) {
    let z = z as u32 & 0x3FFFF;
    let e = (z << 14).leading_ones().min(7);
    let shift = 6 - e.min(6);
    ((e << 11 | z >> shift & 0x7FF) << 2 | slope as u32 >> 2, slope as u32 & 3)
}

fn unpack_depth(v: u32) -> i32 {
    let (e, m) = (v >> 13 & 7, v >> 2 & 0x7FF);
    ((0x3FFFF - (0x3FFFF >> e) & 0x3F800 | m << (6 - e.min(6))) & 0x3FFFF) as i32
}

/// Whether a pixel is to be drawn, and whether what is there is (about) nearer or the same.
fn depth_test(how: u32, z: i32, slope: i32, stored: u32, hidden: u32, wraps: bool) -> (bool, bool) {
    let old = unpack_depth(stored);
    let old_slope = ((stored & 3) << 2 | hidden) as i32;
    let empty = old == 0x3FFFF;
    // As much as the steeper of the two changes in a pixel, but no less than the stored one's own steps.
    let coarse = [5, 4, 3][..].get((stored >> 13 & 7) as usize).copied().unwrap_or(0);
    let much = 1i32 << slope.max(old_slope).max(coarse).min(16);
    let (farther, nearer, in_front) = (z + much >= old, z - much <= old, z < old);
    let passes = match how {
        0 | 1 => empty || if wraps { in_front } else { nearer },
        2 => empty || in_front,
        _ => farther && nearer && !empty,
    };
    (passes, empty || farther)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn depth_there_and_back() {
        for z in 0..0x40000 {
            let (v, _) = pack_depth(z, 0);
            let back = unpack_depth(v);
            let e = v >> 13;
            assert!(back <= z && z - back < 1 << (6 - e.min(6)), "{z:#x} {v:#x} {back:#x}");
        }
        assert_eq!(unpack_depth(0xFFFC), 0x3FFFF);
    }

    #[test]
    fn numbers_of_nine_bits() {
        assert_eq!([0, 255, 256, 0x17F, 0x180, 0x1FF].map(wrapped), [0, 255, 256, 0x17F, -128, -1]);
        assert_eq!([0, 255, 256].map(nine), [0, 255, -256]);
        assert_eq!([0, 1, 2, 3, 4, 0xFFFF].map(steepness), [0, 1, 2, 2, 3, 15]);
    }
}
