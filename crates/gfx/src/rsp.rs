//! The microcode F3DEX2 (the game's is "F3DEX.NoN fifo 2.08"): walks a display list, keeps matrices, vertices and
//! lights, and gives out what the RDP is to do, triangles already on the screen.
//!
//! Numbers are `f32` where the microcode has fixed point: positions are brought to its quarters of a pixel at the end, so
//! the outlines are the console's to that; the rest is finer than its own.

use crate::ram::Ram;

/// The geometry mode's bits.
pub mod mode {
    pub const ZBUFFER: u32 = 1;
    pub const SHADE: u32 = 4;
    pub const CULL_FRONT: u32 = 0x200;
    pub const CULL_BACK: u32 = 0x400;
    pub const FOG: u32 = 0x1_0000;
    pub const LIGHTING: u32 = 0x2_0000;
    pub const TEXGEN: u32 = 0x4_0000;
    pub const TEXGEN_LINEAR: u32 = 0x8_0000;
    pub const SMOOTH: u32 = 0x20_0000;
}

/// A corner on the screen: `x`, `y` in pixels, `z` as the RDP has it (18 bits), `iw` 1/w, colours 0..255, `s`, `t` in
/// 32nds of a texel.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Corner {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub iw: f32,
    pub rgba: [f32; 4],
    pub s: f32,
    pub t: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Triangle {
    pub corners: [Corner; 3],
    pub shaded: bool,
    pub textured: bool,
    pub depth: bool,
    pub tile: u8,
    pub levels: u8,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    Triangle(Box<Triangle>),
    /// Two words of a command of the RDP's own.
    Raw(u32, u32),
    /// A texture rectangle: its two words, then `s`, `t` and their steps.
    TextureRectangle([u32; 4]),
}

/// What was in a list.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Counts {
    pub commands: u32,
    pub triangles: u32,
    pub rectangles: u32,
    /// Commands nobody here knows.
    pub unknown: u32,
}

pub struct Out {
    pub commands: Vec<Command>,
    pub counts: Counts,
}

type Matrix = [[f32; 4]; 4];

const IDENTITY: Matrix = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0]];

fn product(a: &Matrix, b: &Matrix) -> Matrix {
    let mut out = [[0.0; 4]; 4];
    for (o, row) in out.iter_mut().zip(a) {
        for (j, v) in o.iter_mut().enumerate() {
            *v = (0..4).map(|k| row[k] * b[k][j]).sum();
        }
    }
    out
}

/// A vertex after the matrices: where it is before the division, and what it carries.
#[derive(Clone, Copy, Debug, Default)]
struct Vertex {
    at: [f32; 4],
    rgba: [f32; 4],
    s: f32,
    t: f32,
    /// Put there on the screen by `G_MODIFYVTX`, x and y or z.
    placed: Option<(f32, f32)>,
    placed_z: Option<f32>,
}

#[derive(Clone, Copy, Default)]
struct Light {
    rgb: [f32; 3],
    towards: [f32; 3],
}

struct Rsp<'a> {
    ram: Ram<'a>,
    segments: [u32; 16],
    model: Vec<Matrix>,
    projection: Matrix,
    both: Matrix,
    vertices: [Vertex; 64],
    /// Two for the reflections' axes, then the lights, the last of them from everywhere.
    lights: [Light; 12],
    lit_by: usize,
    geometry: u32,
    fog: (f32, f32),
    scale: [f32; 3],
    centre: [f32; 3],
    texture: (f32, f32, u8, u8, bool),
    half: u32,
    out: Out,
}

/// Walks the list at `list` to its end.
pub fn run(ram: &Ram, list: u32) -> Out {
    let mut r = Rsp {
        ram: *ram,
        segments: [0; 16],
        model: vec![IDENTITY],
        projection: IDENTITY,
        both: IDENTITY,
        vertices: [Vertex::default(); 64],
        lights: [Light::default(); 12],
        lit_by: 0,
        geometry: 0,
        fog: (0.0, 0.0),
        scale: [160.0, 120.0, 511.0],
        centre: [160.0, 120.0, 511.0],
        texture: (0.0, 0.0, 0, 0, false),
        half: 0,
        out: Out { commands: vec![], counts: Counts::default() },
    };
    r.walk(list);
    r.out
}

impl Rsp<'_> {
    fn address(&self, a: u32) -> u32 {
        (self.segments[(a >> 24 & 15) as usize].wrapping_add(a & 0xFF_FFFF)) & 0xFF_FFFF
    }

    fn walk(&mut self, list: u32) {
        let (mut at, mut back) = (self.address(list), vec![]);
        // (No list of the game's comes near this many; one that goes in circles would never end.)
        while self.out.counts.commands < 1 << 20 {
            let (a, b) = (self.ram.u32(at), self.ram.u32(at + 4));
            at += 8;
            self.out.counts.commands += 1;
            match a >> 24 {
                0x00 | 0xE0 => {}
                0x01 => self.load_vertices(b, (a >> 12 & 0xFF) as usize, (a >> 1 & 0x7F) as usize),
                0x02 => self.modify(a >> 16 & 0xFF, (a >> 1 & 0x7F) as usize, b),
                0x03 => {
                    if self.out_of_sight((a >> 1 & 0x7F) as usize, (b >> 1 & 0x7F) as usize) {
                        match back.pop() {
                            Some(to) => at = to,
                            None => return,
                        }
                    }
                }
                0x04 => {
                    let v = &self.vertices[(a >> 1 & 0x3F) as usize];
                    if self.on_screen(v).z * 8192.0 <= b as i32 as f32 {
                        at = self.address(self.half);
                    }
                }
                0x05 => self.triangle(a),
                0x06 | 0x07 => {
                    self.triangle(a);
                    self.triangle(b);
                }
                0xD7 => self.texture = ((b >> 16) as f32 / 65536.0, (b & 0xFFFF) as f32 / 65536.0, (a >> 8 & 7) as u8, (a >> 11 & 7) as u8, a >> 1 & 0x7F != 0),
                0xD8 => {
                    let n = self.model.len().saturating_sub((b / 64) as usize).max(1);
                    self.model.truncate(n);
                    self.multiply();
                }
                0xD9 => self.geometry = self.geometry & a & 0xFF_FFFF | b,
                0xDA => self.load_matrix(self.address(b), a & 0xFF ^ 1),
                0xDB => self.move_word(a >> 16 & 0xFF, a & 0xFFFF, b),
                0xDC => self.move_memory(a & 0xFF, (a >> 8 & 0xFF) * 8, self.address(b)),
                0xDE => {
                    if a >> 16 & 1 == 0 {
                        back.push(at);
                    }
                    at = self.address(b);
                }
                0xDF => match back.pop() {
                    Some(to) => at = to,
                    None => return,
                },
                0xE1 => self.half = b,
                0xE4 | 0xE5 => {
                    // Its other two words are in the two commands behind it.
                    let (c, d) = (self.ram.u32(at + 4), self.ram.u32(at + 12));
                    at += 16;
                    self.out.counts.rectangles += 1;
                    self.out.commands.push(Command::TextureRectangle([a, b, c, d]));
                }
                0xF6 => {
                    self.out.counts.rectangles += 1;
                    self.out.commands.push(Command::Raw(a, b));
                }
                // The addresses the RDP is given are without segments.
                0xFD..=0xFF => self.out.commands.push(Command::Raw(a, self.address(b))),
                0xE2 | 0xE3 | 0xE6..=0xFC => self.out.commands.push(Command::Raw(a, b)),
                _ => self.out.counts.unknown += 1,
            }
        }
    }

    fn matrix(&self, a: u32) -> Matrix {
        let mut m = [[0.0; 4]; 4];
        for (i, row) in m.iter_mut().enumerate() {
            for (j, v) in row.iter_mut().enumerate() {
                let k = a + 2 * (4 * i + j) as u32;
                *v = (i32::from(self.ram.i16(k)) << 16 | i32::from(self.ram.u16(k + 32))) as f32 / 65536.0;
            }
        }
        m
    }

    /// `how`: 1 the one before is kept, 2 instead of being multiplied, 4 the projection.
    fn load_matrix(&mut self, a: u32, how: u32) {
        let m = self.matrix(a);
        if how & 4 != 0 {
            self.projection = if how & 2 != 0 { m } else { product(&m, &self.projection) };
        } else {
            let top = *self.model.last().unwrap();
            if how & 1 != 0 {
                self.model.push(top);
            }
            *self.model.last_mut().unwrap() = if how & 2 != 0 { m } else { product(&m, &top) };
        }
        self.multiply();
    }

    fn multiply(&mut self) {
        self.both = product(self.model.last().unwrap(), &self.projection);
    }

    fn move_word(&mut self, what: u32, at: u32, v: u32) {
        match what {
            2 => self.lit_by = (v / 24) as usize,
            6 => self.segments[(at / 4 & 15) as usize] = v & 0xFF_FFFF,
            8 => self.fog = (f32::from((v >> 16) as i16), f32::from(v as i16)),
            0xA => {
                // (Each colour is there twice.)
                if at % 24 == 0 {
                    if let Some(l) = self.lights.get_mut((at / 24 + 2) as usize) {
                        l.rgb = [24, 16, 8].map(|s| (v >> s & 0xFF) as f32);
                    }
                }
            }
            // The clip ratio, the matrix taken as it is (it was moved there before), the precision of w.
            4 | 0xC | 0xE => {}
            _ => self.out.counts.unknown += 1,
        }
    }

    fn move_memory(&mut self, what: u32, offset: u32, a: u32) {
        let v = |k: u32| f32::from(self.ram.i16(a + 2 * k));
        match what {
            // The viewport: quarters of a pixel, depth in 1024ths.
            8 => (self.scale, self.centre) = ([v(0) / 4.0, v(1) / 4.0, v(2)], [v(4) / 4.0, v(5) / 4.0, v(6)]),
            0xA => {
                let c = [0, 1, 2].map(|k| f32::from(self.ram.u8(a + k)));
                let d = [8, 9, 10].map(|k| f32::from(self.ram.u8(a + k) as i8));
                if let Some(l) = self.lights.get_mut((offset / 24) as usize) {
                    *l = Light { rgb: c, towards: d };
                }
            }
            // Both matrices' product, given ready made.
            0xE => self.both = self.matrix(a),
            _ => self.out.counts.unknown += 1,
        }
    }

    /// A direction given in the world's terms, in the model's (length 1).
    fn in_model(&self, d: [f32; 3]) -> [f32; 3] {
        let m = self.model.last().unwrap();
        let v = [0, 1, 2].map(|i| (0..3).map(|j| m[i][j] * d[j]).sum::<f32>());
        let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
        if l > 0.0 { v.map(|x| x / l) } else { v }
    }

    fn load_vertices(&mut self, a: u32, n: usize, end: usize) {
        let a = self.address(a);
        let first = end.saturating_sub(n);
        let lit = self.geometry & mode::LIGHTING != 0;
        let n_lights = self.lit_by.min(9);
        let towards: Vec<[f32; 3]> = if lit { (0..n_lights + 2).map(|k| self.in_model(self.lights[k].towards)).collect() } else { vec![] };
        for k in 0..n.min(64 - first.min(64)) {
            let p = a + 16 * k as u32;
            let [x, y, z] = [0, 2, 4].map(|o| f32::from(self.ram.i16(p + o)));
            let m = &self.both;
            let at = [0, 1, 2, 3].map(|j| x * m[0][j] + y * m[1][j] + z * m[2][j] + m[3][j]);
            let bytes = [12, 13, 14, 15].map(|o| self.ram.u8(p + o));
            let mut rgba = bytes.map(f32::from);
            let (mut s, mut t) = (f32::from(self.ram.i16(p + 8)) * self.texture.0, f32::from(self.ram.i16(p + 10)) * self.texture.1);
            if lit {
                let normal = [bytes[0], bytes[1], bytes[2]].map(|b| f32::from(b as i8) / 127.0);
                let along = |d: &[f32; 3]| normal[0] * d[0] + normal[1] * d[1] + normal[2] * d[2];
                let mut c = self.lights[n_lights + 2].rgb;
                for l in 0..n_lights {
                    let much = along(&towards[l + 2]).max(0.0);
                    for (c, of) in c.iter_mut().zip(self.lights[l + 2].rgb) {
                        *c += much * of;
                    }
                }
                for (v, c) in rgba.iter_mut().zip(c) {
                    *v = c.min(255.0);
                }
                if self.geometry & mode::TEXGEN != 0 {
                    let place = |d: f32| {
                        let d = d.clamp(-1.0, 1.0);
                        // A sphere's picture: 0..1 across it, or evenly by the angle.
                        if self.geometry & mode::TEXGEN_LINEAR != 0 { (-d).acos() / std::f32::consts::PI } else { d / 2.0 + 0.5 }
                    };
                    s = place(along(&towards[0])) * 32768.0 * self.texture.0;
                    t = place(along(&towards[1])) * 32768.0 * self.texture.1;
                }
            }
            if self.geometry & mode::FOG != 0 {
                // (Behind the eye it is as near as can be.)
                let far = if at[3] > 0.0 { at[2] / at[3] } else { -1.0 };
                rgba[3] = (far * self.fog.0 + self.fog.1).clamp(0.0, 255.0);
            }
            self.vertices[first + k] = Vertex { at, rgba, s, t, placed: None, placed_z: None };
        }
    }

    fn modify(&mut self, what: u32, which: usize, v: u32) {
        let Some(vertex) = self.vertices.get_mut(which) else { return };
        match what {
            0x10 => vertex.rgba = [24, 16, 8, 0].map(|s| (v >> s & 0xFF) as f32),
            0x14 => (vertex.s, vertex.t) = (f32::from((v >> 16) as i16), f32::from(v as i16)),
            0x18 => vertex.placed = Some((f32::from((v >> 16) as i16) / 4.0, f32::from(v as i16) / 4.0)),
            0x1C => vertex.placed_z = Some(v as f32 / 8192.0),
            _ => self.out.counts.unknown += 1,
        }
    }

    /// All of these vertices are on the wrong side of one edge of the screen.
    fn out_of_sight(&self, from: usize, to: usize) -> bool {
        (from..=to.min(63)).fold(0b11111, |all, k| all & outside(&self.vertices[k].at, 1.0)) != 0
    }

    fn on_screen(&self, v: &Vertex) -> Corner {
        let iw = 1.0 / v.at[3];
        let quarter = |x: f32| (x * 4.0).round_ties_even() / 4.0;
        let (mut x, mut y) = (quarter(v.at[0] * iw * self.scale[0] + self.centre[0]), quarter(self.centre[1] - v.at[1] * iw * self.scale[1]));
        let mut z = v.at[2] * iw * self.scale[2] + self.centre[2];
        if let Some(p) = v.placed {
            (x, y) = p;
        }
        if let Some(p) = v.placed_z {
            z = p;
        }
        Corner { x, y, z: (z * 256.0).clamp(0.0, 262143.0), iw, rgba: v.rgba, s: v.s, t: v.t }
    }

    fn triangle(&mut self, w: u32) {
        let mut v = [16, 8, 0].map(|s| self.vertices[(w >> s >> 1 & 0x3F) as usize]);
        if self.geometry & mode::SMOOTH == 0 {
            let first = v[0].rgba;
            for v in &mut v[1..] {
                // (The fog is still each corner's own.)
                v.rgba = [first[0], first[1], first[2], if self.geometry & mode::FOG != 0 { v.rgba[3] } else { first[3] }];
            }
        }
        let codes = v.map(|v| outside(&v.at, 2.0) | if v.at[3] <= NEAREST { 0x20 } else { 0 });
        if codes[0] & codes[1] & codes[2] != 0 {
            return;
        }
        if (codes[0] | codes[1] | codes[2]) & 0b10_1111 == 0 {
            let c = v.map(|v| self.on_screen(&v));
            self.give(c);
            return;
        }
        // Cut at the eye, and at twice the screen's width and height.
        let mut shape: Vec<Vertex> = v.to_vec();
        let planes: [fn(&[f32; 4]) -> f32; 5] = [|p| p[3] - NEAREST, |p| 2.0 * p[3] - p[0], |p| 2.0 * p[3] + p[0], |p| 2.0 * p[3] - p[1], |p| 2.0 * p[3] + p[1]];
        for inside in planes {
            let mut next = Vec::with_capacity(shape.len() + 1);
            for k in 0..shape.len() {
                let (p, q) = (&shape[k], &shape[(k + 1) % shape.len()]);
                let (a, b) = (inside(&p.at), inside(&q.at));
                if a >= 0.0 {
                    next.push(*p);
                }
                if (a >= 0.0) != (b >= 0.0) {
                    let f = a / (a - b);
                    let mix = |x: f32, y: f32| x + (y - x) * f;
                    let mut n = Vertex { s: mix(p.s, q.s), t: mix(p.t, q.t), ..Vertex::default() };
                    for k in 0..4 {
                        n.at[k] = mix(p.at[k], q.at[k]);
                        n.rgba[k] = mix(p.rgba[k], q.rgba[k]);
                    }
                    next.push(n);
                }
            }
            shape = next;
            if shape.len() < 3 {
                return;
            }
        }
        let c: Vec<Corner> = shape.iter().map(|v| self.on_screen(v)).collect();
        for k in 1..c.len() - 1 {
            self.give([c[0], c[k], c[k + 1]]);
        }
    }

    fn give(&mut self, c: [Corner; 3]) {
        // Twice its area; y goes down, so one that is seen from its front, its corners against the clock, has less than 0.
        let area = (c[1].x - c[0].x) * (c[2].y - c[0].y) - (c[1].y - c[0].y) * (c[2].x - c[0].x);
        if area == 0.0 || area > 0.0 && self.geometry & mode::CULL_BACK != 0 || area < 0.0 && self.geometry & mode::CULL_FRONT != 0 {
            return;
        }
        self.out.counts.triangles += 1;
        self.out.commands.push(Command::Triangle(Box::new(Triangle {
            corners: c,
            shaded: self.geometry & mode::SHADE != 0,
            textured: self.texture.4,
            depth: self.geometry & mode::ZBUFFER != 0,
            tile: self.texture.2,
            levels: self.texture.3,
        })));
    }
}

/// Nearer than this to the eye nothing can be divided by w.
const NEAREST: f32 = 1.0 / 1024.0;

/// On which sides a point is out: right, left, above, below, `ratio` times the screen; bit 4 beyond the far end. (NoN: what is too
/// near isn't cut.)
fn outside(p: &[f32; 4], ratio: f32) -> u32 {
    let w = p[3] * ratio;
    u32::from(p[0] > w) | u32::from(p[0] < -w) << 1 | u32::from(p[1] > w) << 2 | u32::from(p[1] < -w) << 3 | u32::from(p[2] > p[3]) << 4
}
