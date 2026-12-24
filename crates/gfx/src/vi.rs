//! The screen: which piece of RDRAM the video interface shows, and how. The chip doesn't show the pixels as they are:
//!
//! * **Edges.** The drawing chip leaves how much of a pixel its shape covers. Such a pixel gets as much of what is around it as it is
//!   not covered: smooth outlines.
//! * **Dots.** Colours lost their lowest bits by a pattern of dots; from the eight pixels around the lost bits are guessed back.
//! * **Specks.** Next to an edge, the middle one of three neighbours counts (the "divot" filter).
//! * Between pixels, and up to a television's 640 columns, colours go evenly: [`Picture::scaled`].

use crate::ram::Ram;

pub struct Picture {
    pub width: usize,
    pub height: usize,
    /// 3 bytes a pixel.
    pub rgb: Vec<u8>,
}

/// How to show it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Look {
    /// As the chip does (as far as the registers ask for it).
    Console,
    /// The pixels as they were drawn.
    Raw,
}

/// A pixel: its colour (8 bits each) and how much of it is covered (7: all).
type Pixel = ([i32; 3], i32);

struct Source<'a> {
    ram: Ram<'a>,
    /// Two bits for each halfword that only the chips see ([`crate::rdp::Rdp::hidden`]).
    hidden: &'a [u8],
    origin: u32,
    /// Pixels from a line to the one the chip takes for its neighbour, and to the next one of the picture.
    line: u32,
    next: u32,
    deep: bool,
    dots: bool,
}

impl Source<'_> {
    /// `x`, `y` in the picture, `down` lines of the chip's further on.
    fn pixel(&self, x: i32, y: i32, down: i32) -> Pixel {
        let k = (y * self.next as i32 + down * self.line as i32 + x) as u32;
        if self.deep {
            let v = self.ram.u32(self.origin.wrapping_add(k.wrapping_mul(4)));
            ([24, 16, 8].map(|s| (v >> s & 0xFF) as i32), (v >> 5 & 7) as i32)
        } else {
            let at = self.origin.wrapping_add(k.wrapping_mul(2)) & 0xFF_FFFF;
            let v = u32::from(self.ram.u16(at));
            let covered = (v & 1) << 2 | u32::from(self.hidden.get(at as usize / 2).copied().unwrap_or(3));
            ([11, 6, 1].map(|s| ((v >> s & 31) << 3) as i32), covered as i32)
        }
    }

    /// The pixel after edges and dots.
    fn smoothed(&self, x: i32, y: i32) -> Pixel {
        let (here, covered) = self.pixel(x, y, 0);
        if covered == 7 {
            if !self.dots || self.deep {
                return (here, covered);
            }
            let mut out = here;
            for (dx, dy) in [(-1, -1), (0, -1), (1, -1), (-1, 0), (1, 0), (-1, 1), (0, 1), (1, 1)] {
                let (there, _) = self.pixel(x + dx, y, dy);
                for c in 0..3 {
                    out[c] += (there[c] - here[c]).signum();
                }
            }
            return (out.map(|v| v.clamp(0, 255)), covered);
        }
        // Around it, of those that are covered in full, the lowest but one and the highest but one: what lies behind.
        let around = [(-1, -1), (1, -1), (-2, 0), (2, 0), (-1, 1), (1, 1)].map(|(dx, dy)| self.pixel(x + dx, y, dy));
        let mut out = here;
        for c in 0..3 {
            let mut all = [here[c]; 7];
            for (a, p) in all.iter_mut().zip(&around) {
                if p.1 == 7 {
                    *a = p.0[c];
                }
            }
            all.sort_unstable();
            out[c] = (here[c] + ((all[1] + all[5] - 2 * here[c]) * (7 - covered) + 4 >> 3)).clamp(0, 255);
        }
        (out, covered)
    }
}

/// The picture the registers (`VI_CONTROL` first) say; None: black, nothing is shown. `hidden`: the drawing chip's own
/// bits, or nothing.
pub fn picture(words: &[u32], hidden: &[u8], vi: &[u32; 14], look: Look) -> Option<Picture> {
    let (control, mut origin, stride) = (vi[0], vi[1] & 0xFF_FFFF, vi[2] & 0xFFF);
    let span = |v: u32| (v & 0x3FF).saturating_sub(v >> 16 & 0x3FF);
    // Its 640 columns and 480 half lines take steps of 1024ths of a pixel.
    let (across, down) = (vi[12] & 0xFFF, vi[13] & 0xFFF);
    let (width, mut height) = ((span(vi[9]) * across >> 10) as usize, (span(vi[10]) / 2 * down >> 10) as usize);
    // (Bit 6: every other line of one picture, the rest in the next. Both are in RDRAM: all lines are given at once. The
    // half that starts a line lower on the screen also starts a line further on in RDRAM.)
    let mut next = stride;
    if control & 0x40 != 0 && stride as usize >= 2 * width {
        (next, height) = (stride / 2, 2 * height);
        origin = origin.wrapping_sub((((vi[10] >> 16 & 0x3FF).saturating_sub(0x23)) / 2 * next) << (control & 3) >> 1);
    }
    if control & 3 < 2 || origin == 0 || width == 0 || height == 0 || width > 1024 || height > 1024 {
        return None;
    }
    let deep = control & 3 == 3;
    let filters = look == Look::Console && control >> 8 & 3 < 2;
    let from = Source { ram: Ram::new(words), hidden, origin, line: stride, next, deep, dots: control & 0x1_0000 != 0 };
    let middles = filters && control & 0x10 != 0;
    // (Bit 3: colours are lifted, by their square roots.)
    let lift: Vec<u8> = (0..256).map(|v| if control & 8 != 0 { ((v * 255) as f32).sqrt().round() as u8 } else { v as u8 }).collect();
    let mut rgb = vec![0; width * height * 3];
    let line = |y: usize, to: &mut [u8]| {
        // Whole colours for the five bits there are.
        let full = |c: i32| if deep { c } else { c | c >> 5 };
        let row: Vec<Pixel> = if filters { (-1..=width as i32).map(|x| from.smoothed(x, y as i32)).collect() } else { (-1..=width as i32).map(|x| from.pixel(x, y as i32, 0)).collect() };
        for (x, to) in to.chunks_exact_mut(3).enumerate() {
            let near = &row[x..x + 3];
            for c in 0..3 {
                let mut v = near[1].0[c];
                if middles && near.iter().any(|p| p.1 != 7) {
                    let [a, b, d] = [near[0].0[c], v, near[2].0[c]];
                    v = a.max(b).min(a.min(b).max(d));
                }
                to[c] = lift[full(v).clamp(0, 255) as usize];
            }
        }
    };
    let each = height.div_ceil(if filters { 6 } else { 1 });
    std::thread::scope(|s| {
        for (k, part) in rgb.chunks_mut(each * width * 3).enumerate() {
            let line = &line;
            let mut work = move || part.chunks_exact_mut(width * 3).enumerate().for_each(|(y, to)| line(k * each + y, to));
            if filters {
                s.spawn(work);
            } else {
                work();
            }
        }
    });
    Some(Picture { width, height, rgb })
}

impl Picture {
    /// In another size, `0x00RRGGBB` a pixel, given to `to` in lines of `line` from its start on. `even`: colours go evenly from
    /// one pixel to the next, else each stays a block.
    pub fn scaled(&self, width: usize, height: usize, even: bool, to: &mut [u32], line: usize) {
        if width == 0 || height == 0 {
            return;
        }
        // For each column (and line) the two of ours it lies between, and how far (256ths).
        let places = |n: usize, of: usize| -> Vec<(usize, usize, u32)> {
            (0..n)
                .map(|k| {
                    let at = ((2 * k + 1) * of * 128 / n) as i64 - 128;
                    let first = (at >> 8).max(0) as usize;
                    if even { (first, (first + 1).min(of - 1), if at < 0 { 0 } else { (at & 255) as u32 }) } else { (k * of / n, k * of / n, 0) }
                })
                .collect()
        };
        let (columns, lines) = (places(width, self.width), places(height, self.height));
        let each = height.div_ceil(6);
        std::thread::scope(|s| {
            for (part, lines) in to.chunks_mut(each * line).zip(lines.chunks(each)) {
                let columns = &columns;
                s.spawn(move || {
                    let mut mixed = vec![0u32; self.width * 3];
                    for (to, &(a, b, f)) in part.chunks_mut(line).zip(lines) {
                        let row = |y: usize| &self.rgb[y * self.width * 3..][..self.width * 3];
                        for ((m, &p), &q) in mixed.iter_mut().zip(row(a)).zip(row(b)) {
                            *m = u32::from(p) * (256 - f) + u32::from(q) * f;
                        }
                        for (to, &(a, b, f)) in to.iter_mut().zip(columns) {
                            let c = |k: usize| (mixed[3 * a + k] * (256 - f) + mixed[3 * b + k] * f + 0x8000) >> 16;
                            *to = c(0) << 16 | c(1) << 8 | c(2);
                        }
                    }
                });
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 8 by 8 pixels of 16 bits at 0x1000, all filters asked for.
    fn screen(pixels: &dyn Fn(usize, usize) -> (u16, u8)) -> (Vec<u32>, Vec<u8>, [u32; 14]) {
        let (mut words, mut hidden) = (vec![0u32; 0x1000], vec![3; 0x2000]);
        for y in 0..8 {
            for x in 0..8 {
                let k = 0x800 + y * 8 + x;
                let (v, covered) = pixels(x, y);
                words[k / 2] |= u32::from(v & 0xFFFE | u16::from(covered >> 2)) << (16 * (1 - k % 2));
                hidden[k] = covered & 3;
            }
        }
        let mut vi = [0; 14];
        (vi[0], vi[1], vi[2], vi[9], vi[10], vi[12], vi[13]) = (0x1_0112, 0x1000, 8, 16, 16, 0x200, 0x400);
        (words, hidden, vi)
    }

    fn red(p: &Picture, x: usize, y: usize) -> u8 {
        p.rgb[(y * p.width + x) * 3]
    }

    #[test]
    fn an_edge_takes_what_is_behind_it() {
        // Red 31 at the left, 0 at the right; the fourth column's pixels are red, half covered.
        let (w, h, vi) = screen(&|x, _| (if x < 4 { 31 << 11 } else { 0 }, if x == 3 { 3 } else { 7 }));
        let p = picture(&w, &h, &vi, Look::Console).unwrap();
        assert_eq!((p.width, p.height), (8, 8));
        // Of six neighbours three are 0: the lowest but one is 0, the highest but one 248. 248 + (0 + 248 - 496) * 4 / 8 = 124.
        // (Beside the first column the chip sees the end of the line before.)
        assert_eq!([1, 2, 3, 6].map(|x| red(&p, x, 4)), [255, 255, 124 | 124 >> 5, 0]);
        let raw = picture(&w, &h, &vi, Look::Raw).unwrap();
        assert_eq!([2, 3, 4].map(|x| red(&raw, x, 4)), [255, 255, 0]);
    }

    #[test]
    fn dots_become_even() {
        // Every other pixel one step brighter: both sorts come out nearly the same.
        let (w, h, vi) = screen(&|x, y| ((10 + ((x + y) & 1) as u16) << 11, 7));
        let p = picture(&w, &h, &vi, Look::Console).unwrap();
        // 80 + 4 of the eight brighter; 88 - 4.
        let seen: Vec<u8> = (2..6).map(|x| red(&p, x, 4)).collect();
        assert_eq!(seen, [84 | 84 >> 5; 4]);
    }

    #[test]
    fn scaling_is_even_or_in_blocks() {
        let p = Picture { width: 2, height: 1, rgb: vec![0, 0, 0, 200, 100, 0] };
        let run = |even| {
            let mut to = vec![0; 8];
            p.scaled(4, 2, even, &mut to, 4);
            assert_eq!(to[..4], to[4..]);
            to[..4].to_vec()
        };
        assert_eq!(run(false), [0, 0, 0xC8_6400, 0xC8_6400]);
        assert_eq!(run(true), [0, 0x32_1900, 0x96_4B00, 0xC8_6400]);
    }
}
