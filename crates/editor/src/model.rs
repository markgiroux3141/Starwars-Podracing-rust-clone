//! Models of one's own: glTF files, as Blender and others write them, made into what the game can draw.
//!
//! One metre there is [`METRE`] here, and the floor there is the ground here. A thing with `solid` in its name isn't seen: it is the
//! shape that pods run into. Without one they run into what is seen.

use std::path::Path;

use assets::picture::Picture;
use assets::{decode, Format, Texture};
use gltf::image::Format as Dots;
use gltf::material::AlphaMode;
use gltf::texture::WrappingMode;

use crate::change::{self, Look};
use crate::game::Game;
use crate::maths::{cross, length, sub, unit, V3};
use crate::recipe::Outcome;

/// A pod's engines are about 6 metres long, and 60 here.
pub const METRE: f32 = 10.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Corner {
    pub at: V3,
    /// Which way the surface looks there.
    pub up: V3,
    /// Dots of the picture.
    pub dots: [f32; 2],
    pub colour: [f32; 3],
}

/// What has one look.
#[derive(Clone, Debug)]
pub struct Part {
    pub look: Dress,
    pub faces: Vec<[Corner; 3]>,
}

/// With a picture or, where there is none, in the colours of its corners.
#[derive(Clone, Debug, PartialEq)]
pub enum Dress {
    Picture(Look),
    Plain { words: u32, drawing: [u32; 13] },
}

#[derive(Clone, Debug, Default)]
pub struct Model {
    pub parts: Vec<Part>,
    /// What pods run into, if that is something else.
    pub solid: Vec<[V3; 3]>,
}

/// The words the originals have most often for a material: seen from one side, or (without [`ONE_SIDE`]) from both.
const MATERIAL: u32 = 0xE;
const ONE_SIDE: u32 = 8;
/// How the chip is to draw: a picture; one with holes; colours only. As the originals have it most often.
const PICTURE: [u32; 13] = [0, 0x2011F, 0x41F_0707, 0x704_1F1F, 0x1F00_0707, 0x700_0000, 0xC800_0000, 0x11_2038, 0, 0, 0, 0, 0];
const HOLES: [u32; 13] = [8, 0x2011F, 0x41F_0707, 0x701_1F1F, 0x1F00_0707, 0x700_0000, 0xC800_0000, 0x10_4979, 0, 0, 0, 0, 0];
const COLOURS: [u32; 13] = [0, 0x2_1F1F, 0x1F04_0707, 0x704_1F1F, 0x1F04_0707, 0x704_0000, 0xC800_0000, 0x11_2038, 0, 0, 0, 0, 0];

/// A bright star, to show where a light is: one of four points in each plane.
pub fn star(size: f32) -> Model {
    let mut faces = vec![];
    for k in 0..3 {
        let corner = |i: usize| {
            let (s, c) = (i as f32 * std::f32::consts::FRAC_PI_4).sin_cos();
            let far = if i % 2 == 0 { size } else { 0.2 * size };
            let mut at = [0.0; 3];
            (at[k], at[(k + 1) % 3]) = (c * far, s * far);
            Corner { at, up: [0.0, 0.0, 1.0], dots: [0.0; 2], colour: if i % 2 == 0 { [1.0, 0.8, 0.3] } else { [1.0; 3] } }
        };
        faces.extend((0..8).map(|i| [Corner { at: [0.0; 3], colour: [1.0; 3], ..corner(1) }, corner(i), corner(i + 1)]));
    }
    Model { parts: vec![Part { look: Dress::Plain { words: MATERIAL, drawing: COLOURS }, faces }], solid: vec![] }
}

/// A picture as light as it can be, for the eye; the file has light as it is measured.
fn seen(c: f32) -> f32 {
    let c = c.clamp(0.0, 1.0);
    if c <= 0.003_130_8 { c * 12.92 } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 }
}

fn placed(m: &[[f32; 4]; 4], p: V3, w: f32) -> V3 {
    std::array::from_fn(|k| m[0][k] * p[0] + m[1][k] * p[1] + m[2][k] * p[2] + m[3][k] * w)
}

fn within(a: &[[f32; 4]; 4], b: &[[f32; 4]; 4]) -> [[f32; 4]; 4] {
    std::array::from_fn(|c| std::array::from_fn(|r| (0..4).map(|k| a[k][r] * b[c][k]).sum()))
}

/// There up is y and ahead -z; here up is z.
fn turned(p: V3) -> V3 {
    [p[0], -p[2], p[1]]
}

pub fn read(file: &Path, game: &Game) -> Outcome<Model> {
    let (document, buffers, images) = gltf::import(file).map_err(|e| e.to_string())?;
    let mut out = Model::default();
    let mut looks: Vec<(Option<usize>, Look)> = vec![];
    let scene = document.default_scene().or_else(|| document.scenes().next()).ok_or("there is no scene in it")?;
    let mut left: Vec<(gltf::Node, [[f32; 4]; 4])> = scene.nodes().map(|n| (n, [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0]])).collect();
    while let Some((node, above)) = left.pop() {
        let pose = within(&above, &node.transform().matrix());
        left.extend(node.children().map(|c| (c, pose)));
        let Some(mesh) = node.mesh() else { continue };
        let solid = [node.name(), mesh.name()].into_iter().flatten().any(|n| n.to_lowercase().contains("solid"));
        // (Mirrored: what was the front is the back.)
        let [x, y, z] = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]].map(|a| placed(&pose, a, 0.0));
        let mirrored = crate::maths::dot(cross(x, y), z) < 0.0;
        for p in mesh.primitives() {
            let reader = p.reader(|b| buffers.get(b.index()).map(|b| &b.0[..]));
            let Some(places) = reader.read_positions() else { continue };
            let places: Vec<V3> = places.map(|q| crate::maths::times(turned(placed(&pose, q, 1.0)), METRE)).collect();
            if places.iter().flatten().any(|c| !c.is_finite()) {
                return Err("a place in it isn't a number".into());
            }
            let numbers: Vec<usize> = reader.read_indices().map_or_else(|| (0..places.len()).collect(), |i| i.into_u32().map(|i| i as usize).collect());
            let mut faces: Vec<[usize; 3]> = match p.mode() {
                gltf::mesh::Mode::Triangles => numbers.chunks_exact(3).map(|c| [c[0], c[1], c[2]]).collect(),
                gltf::mesh::Mode::TriangleStrip => numbers.windows(3).enumerate().map(|(k, c)| if k % 2 == 0 { [c[0], c[1], c[2]] } else { [c[1], c[0], c[2]] }).collect(),
                gltf::mesh::Mode::TriangleFan => (2..numbers.len()).map(|k| [numbers[0], numbers[k - 1], numbers[k]]).collect(),
                // (Points and lines.)
                _ => continue,
            };
            if faces.iter().flatten().any(|&k| k >= places.len()) {
                return Err("a face in it has a corner that isn't there".into());
            }
            if mirrored {
                faces.iter_mut().for_each(|f| f.swap(1, 2));
            }
            if solid {
                out.solid.extend(faces.iter().map(|f| f.map(|k| places[k])));
                continue;
            }
            let normals: Vec<V3> = reader.read_normals().map_or(vec![], |n| n.map(|n| unit(turned(placed(&pose, n, 0.0)))).collect());
            let material = p.material();
            let plain = material.pbr_metallic_roughness();
            let base = plain.base_color_factor();
            let colours: Vec<[f32; 4]> = reader.read_colors(0).map_or(vec![], |c| c.into_rgba_f32().collect());
            let picture = plain.base_color_texture();
            let (look, uvs, large) = match &picture {
                Some(info) => {
                    // (Two materials with one picture: it is made once.)
                    let at = match looks.iter().position(|l| l.0 == material.index()) {
                        Some(k) => k,
                        None => {
                            let image = images.get(info.texture().source().index()).ok_or("a picture is missing")?;
                            looks.push((material.index(), dressed(image, info.texture().sampler(), material.alpha_mode(), game)?));
                            looks.len() - 1
                        }
                    };
                    let t = info.texture_transform();
                    let set = t.as_ref().and_then(|t| t.tex_coord()).unwrap_or(info.tex_coord());
                    let uvs: Vec<[f32; 2]> = reader.read_tex_coords(set).map_or(vec![], |u| u.into_f32().collect());
                    let uvs = match t {
                        Some(t) => {
                            let ([ox, oy], [sx, sy], (s, c)) = (t.offset(), t.scale(), t.rotation().sin_cos());
                            uvs.into_iter().map(|[u, v]| [u * sx * c + v * sy * s + ox, v * sy * c - u * sx * s + oy]).collect()
                        }
                        None => uvs,
                    };
                    let look = looks[at].1.clone();
                    let large = [look.texture.width, look.texture.height].map(f32::from);
                    (Dress::Picture(look), uvs, large)
                }
                None => (Dress::Plain { words: MATERIAL, drawing: COLOURS }, vec![], [0.0; 2]),
            };
            let look = if material.double_sided() {
                match look {
                    Dress::Picture(l) => Dress::Picture(Look { words: l.words & !ONE_SIDE, ..l }),
                    Dress::Plain { words, drawing } => Dress::Plain { words: words & !ONE_SIDE, drawing },
                }
            } else {
                look
            };
            let part = match out.parts.iter().position(|p| p.look == look) {
                Some(k) => &mut out.parts[k],
                None => {
                    out.parts.push(Part { look, faces: vec![] });
                    out.parts.last_mut().unwrap()
                }
            };
            for f in faces {
                let flat = cross(sub(places[f[1]], places[f[0]]), sub(places[f[2]], places[f[0]]));
                if length(flat) < 1e-3 {
                    continue;
                }
                part.faces.push(f.map(|k| Corner {
                    at: places[k],
                    up: normals.get(k).copied().unwrap_or(unit(flat)),
                    dots: uvs.get(k).map_or([0.0; 2], |uv| [uv[0] * large[0], uv[1] * large[1]]),
                    colour: std::array::from_fn(|c| seen(base[c] * colours.get(k).map_or(1.0, |v| v[c]))),
                }));
            }
        }
    }
    out.parts.retain(|p| !p.faces.is_empty());
    if out.parts.is_empty() {
        return Err("there is nothing to see in it".into());
    }
    Ok(out)
}

/// The picture in one of the forms that the originals' have (the chip has room for 4096 bytes, the colours among them).
fn dressed(image: &gltf::image::Data, sampler: gltf::texture::Sampler, alpha: AlphaMode, game: &Game) -> Outcome<Look> {
    let (w, h) = (image.width as usize, image.height as usize);
    // (How many bytes a dot has, how many a channel, and how many channels.)
    let (dot, channel) = match image.format {
        Dots::R8 => (1, 1),
        Dots::R8G8 => (2, 1),
        Dots::R8G8B8 => (3, 1),
        Dots::R8G8B8A8 => (4, 1),
        Dots::R16 => (2, 2),
        Dots::R16G16 => (4, 2),
        Dots::R16G16B16 => (6, 2),
        Dots::R16G16B16A16 => (8, 2),
        _ => return Err("a picture in it has numbers of a kind that isn't known here".into()),
    };
    let holes = alpha != AlphaMode::Opaque;
    let pixel = |d: &[u8]| {
        // (Of 16 bits the upper 8, which come second.)
        let c = |k: usize| d[k * channel + channel - 1];
        match dot / channel {
            1 => [c(0), c(0), c(0), 255],
            2 => [c(0), c(0), c(0), if holes { c(1) } else { 255 }],
            3 => [c(0), c(1), c(2), 255],
            _ => [c(0), c(1), c(2), if holes { c(3) } else { 255 }],
        }
    };
    let pixels: Vec<[u8; 4]> = image.pixels.chunks_exact(dot).map(pixel).collect();
    let made = |format: Format, width: usize, height: usize| Picture::from_pixels(&pixels, w, h, (format, width, height), None).map_err(|e| e.to_string());
    let picture = if 2 * w >= 3 * h {
        made(Format::Ci8, 64, 32)?
    } else if 2 * h >= 3 * w {
        made(Format::Ci8, 32, 64)?
    } else {
        // Few colours and fine, or many and coarse: whichever is more like it.
        let whole = made(Format::Rgba32, 64, 64)?;
        let unlike = |p: &Picture| -> u64 {
            let seen = decode(p.format, p.width, p.height, Texture { pixels: &p.texels, palette: Some(&p.palette) }).unwrap_or_default();
            (0..64 * 64).map(|k| {
                let there = 4 * (k / 64 * p.height / 64 * p.width + k % 64 * p.width / 64);
                (0..4).map(|c| u64::from(seen.get(there + c).copied().unwrap_or(0).abs_diff(whole.texels[4 * k + c])).pow(2)).sum::<u64>()
            }).sum()
        };
        let (fine, many) = (made(Format::Ci4, 64, 64)?, made(Format::Ci8, 64, 32)?);
        if unlike(&fine) <= unlike(&many) { fine } else { many }
    };
    let (width, height) = (picture.width as u32, picture.height as u32);
    // (Dots in 8 bytes; `lines` of these go into the chip at once.)
    let line = width * picture.format.bits() as u32 / 64;
    let mode = |m: WrappingMode| match m {
        WrappingMode::ClampToEdge => 2,
        WrappingMode::MirroredRepeat => 1,
        WrappingMode::Repeat => 0,
    };
    let modes = mode(sampler.wrap_s()) << 4 | mode(sampler.wrap_t());
    let tile = [line << 8 | modes, width.trailing_zeros() << 24 | height.trailing_zeros() << 16, 0, (width - 1) * 4 << 16 | (height - 1) * 4];
    let texture = change::Picture {
        flags: 1,
        size4: [width as u16 * 4, height as u16 * 4],
        word8: 0,
        format: picture.format.code(),
        half_e: 0,
        width: width as u16,
        height: height as u16,
        words: [width * 0x200 << 16 | height * 0x200, 0x800 / line << 16 | (line * height * 4 - 1)],
        tiles: [Some(tile), None, None, None, None, None],
        word34: 0,
        index: game.own_texture(picture),
        word3c: 0,
    };
    Ok(Look { texture, words: MATERIAL, drawing: Some(if holes { HOLES } else { PICTURE }) })
}
