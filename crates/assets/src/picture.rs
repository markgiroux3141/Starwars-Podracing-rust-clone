//! Textures and sprites as PNG files and back. A PNG of ours keeps the texels as they are: a palette picture stays one, with the
//! same numbers and colours, so nothing is lost either way. Any other PNG is made into what the game expects.

use crate::{err, rgba5551, Error, Format, Result};

/// One picture as the game has it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picture {
    /// CI4, CI8, I4, I8 or RGBA32: what the game's textures and sprites are.
    pub format: Format,
    pub width: usize,
    pub height: usize,
    /// 16 or 256 colours (RGBA5551, big-endian) for CI4, CI8.
    pub palette: Vec<u8>,
    /// Rows padded to 8 bytes ([`Format::stride`]).
    pub texels: Vec<u8>,
}

fn colours(format: Format) -> usize {
    match format {
        Format::Ci4 => 16,
        Format::Ci8 => 256,
        _ => 0,
    }
}

fn png_error(e: impl std::fmt::Display) -> Error {
    Error(format!("PNG: {e}"))
}

/// The bytes of a row that have texels in them.
fn row_bytes(format: Format, width: usize) -> usize {
    (width * format.bits()).div_ceil(8)
}

/// Under this name a PNG has what its rows have behind their texels, where the original has something there (nobody sees it).
const ENDS: &str = "row ends";

impl Picture {
    pub fn to_png(&self) -> Result<Vec<u8>> {
        let (row, stride) = (row_bytes(self.format, self.width), self.format.stride(self.width));
        if self.texels.len() != stride * self.height || self.palette.len() != 2 * colours(self.format) {
            return err(format!("{} {}x{}: {} bytes, {} of palette", self.format.name(), self.width, self.height, self.texels.len(), self.palette.len()));
        }
        let mut data = Vec::with_capacity(row * self.height);
        let mut ends = vec![];
        for r in self.texels.chunks_exact(stride) {
            data.extend_from_slice(&r[..row]);
            if self.width * self.format.bits() % 8 != 0 {
                ends.push(r[row - 1] & 0xF);
                *data.last_mut().unwrap() &= 0xF0;
            }
            ends.extend(&r[row..]);
        }
        let mut out = vec![];
        let mut e = png::Encoder::new(&mut out, self.width as u32, self.height as u32);
        let (colour, depth) = match self.format {
            Format::Ci4 => (png::ColorType::Indexed, png::BitDepth::Four),
            Format::Ci8 => (png::ColorType::Indexed, png::BitDepth::Eight),
            Format::I4 => (png::ColorType::Grayscale, png::BitDepth::Four),
            Format::I8 => (png::ColorType::Grayscale, png::BitDepth::Eight),
            Format::Rgba32 => (png::ColorType::Rgba, png::BitDepth::Eight),
            f => return err(format!("{} as a PNG", f.name())),
        };
        e.set_color(colour);
        e.set_depth(depth);
        if colour == png::ColorType::Indexed {
            let p: Vec<[u8; 4]> = self.palette.chunks_exact(2).map(|c| rgba5551(u16::from_be_bytes([c[0], c[1]]))).collect();
            e.set_palette(p.iter().flat_map(|c| [c[0], c[1], c[2]]).collect::<Vec<u8>>());
            e.set_trns(p.iter().map(|c| c[3]).collect::<Vec<u8>>());
        }
        if ends.iter().any(|&b| b != 0) {
            e.add_text_chunk(ENDS.into(), ends.iter().map(|b| format!("{b:02x}")).collect()).map_err(png_error)?;
        }
        e.write_header().and_then(|mut w| w.write_image_data(&data)).map_err(png_error)?;
        Ok(out)
    }

    /// A PNG that is one of ours (or made like one): the kind of its colours says the format. None for others.
    pub fn from_png(file: &[u8]) -> Result<Option<Picture>> {
        let mut r = png::Decoder::new(std::io::Cursor::new(file)).read_info().map_err(png_error)?;
        let i = r.info();
        let format = match (i.color_type, i.bit_depth) {
            (png::ColorType::Indexed, png::BitDepth::Four) => Format::Ci4,
            (png::ColorType::Indexed, png::BitDepth::Eight) => Format::Ci8,
            (png::ColorType::Grayscale, png::BitDepth::Four) => Format::I4,
            (png::ColorType::Grayscale, png::BitDepth::Eight) => Format::I8,
            (png::ColorType::Rgba, png::BitDepth::Eight) => Format::Rgba32,
            _ => return Ok(None),
        };
        let (width, height) = (i.width as usize, i.height as usize);
        let mut palette = vec![];
        if colours(format) > 0 {
            let clear = i.trns.as_deref().unwrap_or(&[]);
            for (k, c) in i.palette.as_deref().unwrap_or(&[]).chunks_exact(3).enumerate() {
                let c = [c[0], c[1], c[2], clear.get(k).copied().unwrap_or(255)];
                if rgba5551(to_5551(c)) != c {
                    return Ok(None);
                }
                palette.extend(to_5551(c).to_be_bytes());
            }
            palette.resize(2 * colours(format), 0);
        }
        let (row, stride) = (row_bytes(format, width), format.stride(width));
        let mut data = vec![0; row * height];
        r.next_frame(&mut data).map_err(png_error)?;
        let ends = r.info().uncompressed_latin1_text.iter().find(|t| t.keyword == ENDS).map_or("", |t| &t.text);
        let mut ends = (0..ends.len() / 2).map(|k| ends.get(2 * k..2 * k + 2).and_then(|t| u8::from_str_radix(t, 16).ok()).unwrap_or(0));
        let mut texels = vec![0; stride * height];
        for (to, from) in texels.chunks_exact_mut(stride).zip(data.chunks_exact(row)) {
            to[..row].copy_from_slice(from);
            if width * format.bits() % 8 != 0 {
                to[row - 1] = to[row - 1] & 0xF0 | ends.next().unwrap_or(0) & 0xF;
            }
            to[row..].iter_mut().for_each(|b| *b = ends.next().unwrap_or(0));
        }
        Ok(Some(Picture { format, width, height, palette, texels }))
    }

    /// Any PNG as a picture of the kind and size of `like`, with the colours `palette` if they are given (the smaller versions of a
    /// texture share those of the first).
    pub fn from_any_png(file: &[u8], like: &Picture, palette: Option<&[u8]>) -> Result<Picture> {
        if let Some(p) = Picture::from_png(file)? {
            if (p.format, p.width, p.height) == (like.format, like.width, like.height) && palette.is_none_or(|q| q == p.palette) {
                return Ok(p);
            }
        }
        let (w, h, pixels) = rgba(file)?;
        Picture::from_pixels(&pixels, w, h, (like.format, like.width, like.height), palette)
    }

    /// Any picture (`w` by `h`) made one of this kind and size.
    pub fn from_pixels(pixels: &[[u8; 4]], w: usize, h: usize, (format, width, height): (Format, usize, usize), palette: Option<&[u8]>) -> Result<Picture> {
        if pixels.len() != w * h || w * h == 0 {
            return err(format!("a picture of {w} by {h} with {} dots", pixels.len()));
        }
        let pixels = resized(pixels, w, h, width, height);
        let palette = match (palette, colours(format)) {
            (_, 0) => vec![],
            (Some(p), _) => p.to_vec(),
            (None, n) => best_colours(&pixels, n),
        };
        let table: Vec<[u8; 4]> = palette.chunks_exact(2).map(|c| rgba5551(u16::from_be_bytes([c[0], c[1]]))).collect();
        let stride = format.stride(width);
        let mut texels = vec![0; stride * height];
        for (k, &c) in pixels.iter().enumerate() {
            let (x, row) = (k % width, k / width * stride);
            // (An intensity is colour and opacity in one.)
            let grey = || ((u32::from(c[0]) * 299 + u32::from(c[1]) * 587 + u32::from(c[2]) * 114) * u32::from(c[3]) / 255_000) as u8;
            let mut four = |v: u8| texels[row + x / 2] |= if x % 2 == 0 { v << 4 } else { v };
            match format {
                Format::Ci4 => four(nearest(&table, c) as u8),
                Format::I4 => four(((u32::from(grey()) * 15 + 127) / 255) as u8),
                Format::Ci8 => texels[row + x] = nearest(&table, c) as u8,
                Format::I8 => texels[row + x] = grey(),
                Format::Rgba32 => texels[row + 4 * x..row + 4 * x + 4].copy_from_slice(&c),
                f => return err(format!("{} from a PNG", f.name())),
            }
        }
        Ok(Picture { format, width, height, palette, texels })
    }
}

fn to_5551(c: [u8; 4]) -> u16 {
    let five = |v: u8| u16::from(v >> 3);
    five(c[0]) << 11 | five(c[1]) << 6 | five(c[2]) << 1 | u16::from(c[3] >= 128)
}

/// Whatever is in a PNG, as 8-bit RGBA.
fn rgba(file: &[u8]) -> Result<(usize, usize, Vec<[u8; 4]>)> {
    let mut d = png::Decoder::new(std::io::Cursor::new(file));
    d.set_transformations(png::Transformations::normalize_to_color8() | png::Transformations::ALPHA);
    let mut r = d.read_info().map_err(png_error)?;
    let mut data = vec![0; r.output_buffer_size().ok_or_else(|| Error("PNG: too large".into()))?];
    let i = r.next_frame(&mut data).map_err(png_error)?;
    let data = &data[..i.buffer_size()];
    let pixels = match i.color_type {
        png::ColorType::Rgba => data.chunks_exact(4).map(|c| [c[0], c[1], c[2], c[3]]).collect(),
        png::ColorType::GrayscaleAlpha => data.chunks_exact(2).map(|c| [c[0], c[0], c[0], c[1]]).collect(),
        png::ColorType::Rgb => data.chunks_exact(3).map(|c| [c[0], c[1], c[2], 255]).collect(),
        c => return err(format!("PNG: colours as {c:?}")),
    };
    Ok((i.width as usize, i.height as usize, pixels))
}

/// Each new pixel the average of the old ones it covers (of at least one), by how opaque they are.
fn resized(from: &[[u8; 4]], w: usize, h: usize, width: usize, height: usize) -> Vec<[u8; 4]> {
    if (w, h) == (width, height) {
        return from.to_vec();
    }
    let span = |k: usize, old: usize, new: usize| {
        let a = k * old / new;
        a..((k + 1) * old / new).max(a + 1)
    };
    let mut out = Vec::with_capacity(width * height);
    for y in 0..height {
        for x in 0..width {
            let (mut sum, mut opaque, mut n) = ([0u64; 3], 0u64, 0u64);
            for v in span(y, h, height) {
                for u in span(x, w, width) {
                    let c = from[v * w + u];
                    (0..3).for_each(|k| sum[k] += u64::from(c[k]) * u64::from(c[3]));
                    (opaque, n) = (opaque + u64::from(c[3]), n + 1);
                }
            }
            let c = sum.map(|s| (s / opaque.max(1)) as u8);
            out.push([c[0], c[1], c[2], (opaque / n) as u8]);
        }
    }
    out
}

fn nearest(table: &[[u8; 4]], c: [u8; 4]) -> usize {
    let d = |a: [u8; 4]| -> i32 {
        let see = |v: [u8; 4], k: usize| i32::from(v[k]) * i32::from(v[3]) / 255;
        (0..3).map(|k| (see(a, k) - see(c, k)).pow(2)).sum::<i32>() + 3 * (i32::from(a[3]) - i32::from(c[3])).pow(2)
    };
    (0..table.len()).min_by_key(|&k| d(table[k])).unwrap_or(0)
}

/// The `n` colours (RGBA5551) that suit the pixels: the box of colours that is widest is halved until there are enough. The first
/// is the clear one, if there is anything clear.
fn best_colours(pixels: &[[u8; 4]], n: usize) -> Vec<u8> {
    let opaque: Vec<[u8; 3]> = pixels.iter().filter(|c| c[3] >= 128).map(|c| [c[0], c[1], c[2]]).collect();
    let clear = opaque.len() < pixels.len();
    let width = |b: &[[u8; 3]]| -> (u8, usize) {
        let along = |k: usize| b.iter().map(|c| c[k]).max().unwrap_or(0) - b.iter().map(|c| c[k]).min().unwrap_or(0);
        (0..3).map(|k| (along(k), k)).max().unwrap()
    };
    let mut boxes = if opaque.is_empty() { vec![] } else { vec![opaque] };
    while boxes.len() < n - usize::from(clear) {
        let Some((at, (_, axis))) = boxes.iter().map(|b| width(b)).enumerate().filter(|(_, w)| w.0 > 0).max_by_key(|&(k, w)| (u64::from(w.0) * (boxes[k].len() as f64).sqrt() as u64, k))
        else {
            break;
        };
        let mut b = boxes.swap_remove(at);
        b.sort_unstable_by_key(|c| c[axis]);
        // (Halved between two different colours.)
        let middle = b[b.len() / 2][axis];
        let first = b.partition_point(|c| c[axis] < middle);
        let cut = if first == 0 { b.partition_point(|c| c[axis] <= middle) } else { first };
        let rest = b.split_off(cut);
        boxes.extend([b, rest]);
    }
    let mut out: Vec<u8> = if clear { vec![0, 0] } else { vec![] };
    for b in &boxes {
        let mean = |k: usize| (b.iter().map(|c| u64::from(c[k])).sum::<u64>() / b.len() as u64) as u8;
        out.extend(to_5551([mean(0), mean(1), mean(2), 255]).to_be_bytes());
    }
    out.resize(2 * n, 0);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn numbers(n: usize) -> Vec<u8> {
        (0..n).scan(7u32, |x, _| { *x = x.wrapping_mul(1_103_515_245).wrapping_add(12345); Some((*x >> 16) as u8) }).collect()
    }

    #[test]
    fn there_and_back() {
        for (format, width) in [(Format::Ci4, 13), (Format::Ci4, 32), (Format::Ci8, 21), (Format::I4, 5), (Format::I8, 8), (Format::Rgba32, 3)] {
            let (height, stride, row) = (4, format.stride(width), row_bytes(format, width));
            let mut p = Picture { format, width, height, palette: numbers(2 * colours(format)), texels: numbers(stride * height) };
            // With something behind the rows' texels, and without.
            for _ in 0..2 {
                let file = p.to_png().unwrap();
                assert_eq!(Picture::from_png(&file).unwrap().as_ref(), Some(&p));
                assert_eq!(Picture::from_any_png(&file, &p, None).unwrap(), p);
                for r in p.texels.chunks_exact_mut(stride) {
                    r[row..].fill(0);
                    if width * format.bits() % 8 != 0 {
                        r[row - 1] &= 0xF0;
                    }
                }
            }
        }
    }

    /// An ordinary PNG, larger, in few enough colours: they all come out, in the size asked for.
    #[test]
    fn any_png() {
        let colour = |x: usize, y: usize| [[248u8, 0, 0, 255], [0, 248, 0, 255], [0, 0, 248, 255], [0, 0, 0, 0]][(x / 4 + y / 4) % 4];
        let mut file = vec![];
        let mut e = png::Encoder::new(&mut file, 32, 32);
        e.set_color(png::ColorType::Rgba);
        let data: Vec<u8> = (0..32 * 32).flat_map(|k| colour(k % 32, k / 32)).collect();
        e.write_header().unwrap().write_image_data(&data).unwrap();
        for format in [Format::Ci4, Format::Ci8, Format::Rgba32] {
            let like = Picture { format, width: 16, height: 16, palette: vec![], texels: vec![] };
            let p = Picture::from_any_png(&file, &like, None).unwrap();
            let palette = (!p.palette.is_empty()).then_some(&p.palette[..]);
            let seen = crate::decode(format, 16, 16, crate::Texture { pixels: &p.texels, palette }).unwrap();
            for (k, c) in seen.chunks_exact(4).enumerate() {
                let want = colour(k % 16 * 2, k / 16 * 2);
                assert!(c[3] == want[3] && (c[3] == 0 || (0..3).all(|i| c[i].abs_diff(want[i]) < 8)), "{} {k}: {c:?} {want:?}", format.name());
            }
        }
    }
}
