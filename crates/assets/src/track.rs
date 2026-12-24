//! A track's model (`"Trak"`) as Rust structs, and back into the bytes the game reads.
//!
//! What the parts are is in NOTES.md, "Track models". Words that aren't understood are kept as they are, and bytes that nothing
//! points at are kept as [`Item::Raw`], so a model that was read comes out the same, byte for byte ([`Layout::AsRead`]). Or it is laid
//! out anew ([`Layout::Packed`]): every item reached from the header, one behind the other, addresses and mask made again. That is how
//! an edited track is written.
//!
//! Everything is an [`Item`] in one list and is named by its place there ([`Id`]), since much of it is used more than once: a node by
//! two parents, a material by many meshes, a node by the header, a trigger and an animation. The items are behind [`Arc`]s, so a copy
//! of a whole track is cheap (undo keeps them).

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use crate::{be16, be32, err, Error, Result, TEXTURE_REF_TAG};

/// An item, by its place in [`Track::items`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Id(pub u32);

/// A place in a model: so many bytes into one part of an item (a mesh has five: itself, strip lengths, points, vertices, list).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Ref {
    pub item: Id,
    pub part: u8,
    pub at: u32,
}

impl From<Id> for Ref {
    fn from(item: Id) -> Self {
        Self { item, part: 0, at: 0 }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Item {
    Node(Node),
    Mesh(Mesh),
    Material(Material),
    Texture(Texture),
    Tile([u32; 4]),
    Drawing([u32; 13]),
    Surface(Surface),
    Trigger(Trigger),
    Anim(Anim),
    Raw(Raw),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    /// `+4`, `+8`: which parts of the track it belongs to; compared with the pod's zones.
    pub flags: [u32; 2],
    pub halves: [u16; 2],
    pub word: u32,
    /// Meshes under a [`Shape::Group`], nodes under all others.
    pub children: Vec<Option<Id>>,
    pub shape: Shape,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Shape {
    /// `0x3064`: meshes, with the box around them (least, greatest), and room for the addresses of the two display lists the game
    /// makes of them (`func_800374C4`): 0 in the files.
    Group { bounds: [f32; 6], lists: [u32; 2] },
    /// `0x5064`
    Plain,
    /// `0x5065`: one of its children, or all.
    Choice(u32),
    /// `0x5066`: a child by how far away it is.
    Distance([u32; 10]),
    /// `0xD064`: three rows of a turn, and a place.
    Placed([f32; 12]),
    /// `0xD065`: the same and a pivot.
    Pivoted([f32; 12], [f32; 3]),
    /// `0xD066`: goes with the camera.
    Follow([u32; 4]),
}

impl Shape {
    pub fn code(&self) -> u32 {
        match self {
            Shape::Group { .. } => 0x3064,
            Shape::Plain => 0x5064,
            Shape::Choice(_) => 0x5065,
            Shape::Distance(_) => 0x5066,
            Shape::Placed(_) => 0xD064,
            Shape::Pivoted(..) => 0xD065,
            Shape::Follow(_) => 0xD066,
        }
    }
}

/// How the points of a mesh's solid side make faces (and `Mesh::groups` counts them).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Faces {
    Triangles,
    Quads,
    Strips,
    Other(u16),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Mesh {
    pub material: Option<Id>,
    pub surface: Option<Id>,
    pub bounds: [f32; 6],
    pub groups: u16,
    pub faces: Faces,
    /// Points in each strip.
    pub lengths: Option<Vec<u32>>,
    /// `+0x28`: set in one mesh of the 25 tracks.
    pub other: Option<Ref>,
    /// The solid side.
    pub points: Option<Vec<[i16; 3]>>,
    /// The side that is seen.
    pub seen: Option<Seen>,
    pub word: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Seen {
    pub vertices: Vec<Vertex>,
    pub list: Vec<Draw>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Vertex {
    pub place: [i16; 3],
    pub flag: u16,
    pub st: [i16; 2],
    pub colour: [u8; 4],
}

/// The commands there are in a track's display lists. Corners are places in the chip's room of 32.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Draw {
    /// `count` vertices from `first` on, to the places `to..to + count`.
    Vertices { first: u32, count: u8, to: u8 },
    /// Nothing more if all of these are out of the picture.
    Cull { first: u16, last: u16 },
    One([u8; 3]),
    Two([u8; 3], [u8; 3]),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Material {
    pub words: [u32; 2],
    pub texture: Option<Id>,
    pub drawing: Option<Id>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Texture {
    pub flags: u32,
    /// Width and height times 4.
    pub size4: [u16; 2],
    pub word8: u32,
    /// As [`crate::Format::code`].
    pub format: u16,
    pub half_e: u16,
    pub width: u16,
    pub height: u16,
    pub words: [u32; 2],
    pub tiles: [Option<Id>; 6],
    pub word34: u32,
    /// Which of the game's textures.
    pub index: u32,
    pub word3c: u32,
}

/// What the ground does.
#[derive(Clone, Debug, PartialEq)]
pub struct Surface {
    /// All of it but the trigger at `+0x3C`.
    pub words: [u32; 15],
    pub trigger: Option<Id>,
}

impl Surface {
    pub fn bits(&self) -> u16 {
        (self.words[0] >> 16) as u16
    }

    /// The kinds of ground, by bit.
    pub fn kinds(&self) -> u32 {
        self.words[0x2C / 4]
    }

    /// The zones a pod on it loses and gets.
    pub fn zones(&self) -> (u32, u32) {
        (self.words[0x34 / 4], self.words[0x38 / 4])
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Trigger {
    pub place: [f32; 3],
    pub direction: [f32; 3],
    pub width: f32,
    pub height: f32,
    pub node: Option<Ref>,
    pub kind: u16,
    pub flags: u16,
    pub next: Option<Id>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Anim {
    /// The record without its three addresses and the number of keys, which are 0 here.
    pub words: [u32; 75],
    pub times: Vec<f32>,
    pub values: Values,
    /// The node or material it moves.
    pub target: Option<Ref>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Values {
    Numbers(Vec<f32>),
    Textures(Vec<Option<Id>>),
}

impl Anim {
    /// 1 vertices, 2 texture, 8 turn, 9 place, 10 size, 11 and 12 the texture's place (by its low 4 bits).
    pub fn kind(&self) -> u32 {
        self.words[0x100 / 4] & 0xF
    }
}

/// Bytes nothing is known of, and the addresses among them.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Raw {
    pub bytes: Vec<u8>,
    pub addresses: Vec<(u32, Ref)>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Track {
    /// The header's nodes: the track, the same again, the backdrop, one for each flight before a race.
    pub heads: Vec<Option<Id>>,
    pub data: Option<Vec<u32>>,
    pub anims: Option<Vec<Id>>,
    pub alt: Option<Vec<Id>>,
    pub items: Vec<Arc<Item>>,
    /// Where each part of an item was when the model was read, and how long the model was.
    places: Vec<(Id, u8, u32)>,
    length: u32,
}

pub enum Layout<'a> {
    /// Everything where it was. Only for a track as it was read: nothing may have got longer.
    AsRead,
    /// What the header leads to, one behind the other.
    Packed,
    /// The same in an order of one's own (it has to have all that is reached, once).
    Order(&'a [Id]),
}

fn f32s<const N: usize>(b: &[u8], at: usize) -> Result<[f32; N]> {
    Ok(words::<N>(b, at)?.map(f32::from_bits))
}

fn words<const N: usize>(b: &[u8], at: usize) -> Result<[u32; N]> {
    let mut out = [0; N];
    for (k, w) in out.iter_mut().enumerate() {
        *w = be32(b, at + 4 * k)?;
    }
    Ok(out)
}

fn half(b: &[u8], at: usize) -> Result<u16> {
    be16(b, at).ok_or_else(|| Error(format!("read past the end at {at:#x}")))
}

fn many<T>(b: &[u8], at: usize, count: usize, size: usize, one: impl Fn(usize) -> Result<T>) -> Result<Vec<T>> {
    if at.checked_add(count * size).is_none_or(|end| end > b.len()) {
        return err(format!("{count} things of {size} bytes at {at:#x} go past the end"));
    }
    (0..count).map(|k| one(at + size * k)).collect()
}

struct Reader<'a> {
    d: &'a [u8],
    items: Vec<Option<Arc<Item>>>,
    at: HashMap<u32, (Id, &'static str)>,
    /// Every part: from, to, whose.
    parts: BTreeMap<u32, (u32, Id, u8)>,
    depth: u32,
}

impl Reader<'_> {
    fn part(&mut self, id: Id, part: u8, from: u32, len: usize) -> Result<()> {
        let to = from as usize + len;
        if to > self.d.len() {
            return err(format!("something of {len} bytes at {from:#x} goes past the end"));
        }
        if len == 0 {
            return Ok(());
        }
        let before = self.parts.range(..to as u32).next_back();
        if let Some((&f, &(t, ..))) = before.filter(|(_, p)| p.0 > from) {
            return err(format!("{from:#x}..{to:#x} lies over {f:#x}..{t:#x}"));
        }
        self.parts.insert(from, (to as u32, id, part));
        Ok(())
    }

    /// The item at `at` (none at 0), read the first time it is met.
    fn item(&mut self, at: u32, what: &'static str, len: usize, read: impl FnOnce(&mut Self, Id, usize) -> Result<Item>) -> Result<Option<Id>> {
        if at == 0 {
            return Ok(None);
        }
        if let Some(&(id, was)) = self.at.get(&at) {
            return if was == what { Ok(Some(id)) } else { err(format!("{at:#x} is a {was} and a {what}")) };
        }
        let id = Id(self.items.len() as u32);
        self.items.push(None);
        self.at.insert(at, (id, what));
        self.part(id, 0, at, len)?;
        self.depth += 1;
        if self.depth > 200 {
            return err("too deep");
        }
        let item = read(self, id, at as usize)?;
        self.depth -= 1;
        self.items[id.0 as usize] = Some(Arc::new(item));
        Ok(Some(id))
    }

    fn node(&mut self, at: u32) -> Result<Option<Id>> {
        if at == 0 {
            return Ok(None);
        }
        let d = self.d;
        let code = be32(d, at as usize)?;
        let Some(len) = node_size(code) else { return err(format!("no such node: {code:#x} at {at:#x}")) };
        self.item(at, "node", len, |r, id, o| {
            let shape = match code {
                0x3064 => Shape::Group { bounds: f32s(d, o + 0x1C)?, lists: words(d, o + 0x34)? },
                0x5064 => Shape::Plain,
                0x5065 => Shape::Choice(be32(d, o + 0x1C)?),
                0x5066 => Shape::Distance(words(d, o + 0x1C)?),
                0xD064 => Shape::Placed(f32s(d, o + 0x1C)?),
                0xD065 => Shape::Pivoted(f32s(d, o + 0x1C)?, f32s(d, o + 0x4C)?),
                _ => Shape::Follow(words(d, o + 0x1C)?),
            };
            let (count, list) = (be32(d, o + 0x14)? as usize, be32(d, o + 0x18)?);
            if (count == 0) != (list == 0) {
                return err(format!("the node at {at:#x} has {count} children at {list:#x}"));
            }
            let offsets = many(d, list as usize, count, 4, |a| be32(d, a))?;
            r.part(id, 1, list, 4 * count)?;
            let children = offsets.into_iter().map(|c| if code == 0x3064 { r.mesh(c) } else { r.node(c) }).collect::<Result<_>>()?;
            Ok(Item::Node(Node { flags: words(d, o + 4)?, halves: [half(d, o + 0xC)?, half(d, o + 0xE)?], word: be32(d, o + 0x10)?, children, shape }))
        })
    }

    fn mesh(&mut self, at: u32) -> Result<Option<Id>> {
        let d = self.d;
        self.item(at, "mesh", 0x40, |r, id, o| {
            let groups = half(d, o + 0x20)?;
            let faces = match half(d, o + 0x22)? {
                3 => Faces::Triangles,
                4 => Faces::Quads,
                5 => Faces::Strips,
                n => Faces::Other(n),
            };
            let [lengths_at, other, points_at, list_at, vertices_at] = words(d, o + 0x24)?;
            let (points, vertices) = (half(d, o + 0x38)? as usize, half(d, o + 0x3A)? as usize);
            let lengths = (lengths_at != 0).then(|| many(d, lengths_at as usize, groups as usize, 4, |a| be32(d, a))).transpose()?;
            r.part(id, 1, lengths_at, lengths.as_ref().map_or(0, |l| 4 * l.len()))?;
            if (points_at == 0) != (points == 0) || (vertices_at == 0) != (vertices == 0) || (list_at == 0) != (vertices_at == 0) {
                return err(format!("the mesh at {at:#x} has {points} points at {points_at:#x}, {vertices} vertices at {vertices_at:#x}, its list at {list_at:#x}"));
            }
            let s16 = |a| half(d, a).map(|h| h as i16);
            r.part(id, 2, points_at, 6 * points)?;
            let points = (points != 0).then(|| many(d, points_at as usize, points, 6, |a| Ok([s16(a)?, s16(a + 2)?, s16(a + 4)?]))).transpose()?;
            r.part(id, 3, vertices_at, 16 * vertices)?;
            let seen = if vertices == 0 {
                None
            } else {
                let vertices = many(d, vertices_at as usize, vertices, 16, |a| {
                    Ok(Vertex { place: [s16(a)?, s16(a + 2)?, s16(a + 4)?], flag: half(d, a + 6)?, st: [s16(a + 8)?, s16(a + 10)?], colour: be32(d, a + 12)?.to_be_bytes() })
                })?;
                let list = display_list(d, list_at as usize, vertices_at, vertices.len())?;
                r.part(id, 4, list_at, 8 * (list.len() + 1))?;
                Some(Seen { vertices, list })
            };
            Ok(Item::Mesh(Mesh {
                material: r.material(be32(d, o)?)?,
                surface: r.surface(be32(d, o + 4)?)?,
                bounds: f32s(d, o + 8)?,
                groups,
                faces,
                lengths,
                other: r.somewhere(other),
                points,
                seen,
                word: be32(d, o + 0x3C)?,
            }))
        })
    }

    /// An address whose item is only found when everything has been read: until then with the offset for its `at`.
    fn somewhere(&self, at: u32) -> Option<Ref> {
        (at != 0).then_some(Ref { item: Id(u32::MAX), part: 0, at })
    }

    fn material(&mut self, at: u32) -> Result<Option<Id>> {
        let d = self.d;
        self.item(at, "material", 0x10, |r, _, o| {
            let drawing = r.item(be32(d, o + 0xC)?, "drawing", 0x34, |_, _, o| Ok(Item::Drawing(words(d, o)?)))?;
            Ok(Item::Material(Material { words: words(d, o)?, texture: r.texture(be32(d, o + 8)?)?, drawing }))
        })
    }

    fn texture(&mut self, at: u32) -> Result<Option<Id>> {
        let d = self.d;
        self.item(at, "texture", 0x40, |r, _, o| {
            let mut tiles = [None; 6];
            for (t, w) in tiles.iter_mut().zip(words::<6>(d, o + 0x1C)?) {
                *t = r.item(w, "tile", 0x10, |_, _, o| Ok(Item::Tile(words(d, o)?)))?;
            }
            let index = be32(d, o + 0x38)?;
            if (index >> 24) as u8 != TEXTURE_REF_TAG {
                return err(format!("the texture at {at:#x} names {index:#x}"));
            }
            Ok(Item::Texture(Texture {
                flags: be32(d, o)?,
                size4: [half(d, o + 4)?, half(d, o + 6)?],
                word8: be32(d, o + 8)?,
                format: half(d, o + 0xC)?,
                half_e: half(d, o + 0xE)?,
                width: half(d, o + 0x10)?,
                height: half(d, o + 0x12)?,
                words: words(d, o + 0x14)?,
                tiles,
                word34: be32(d, o + 0x34)?,
                index: index & 0xFF_FFFF,
                word3c: be32(d, o + 0x3C)?,
            }))
        })
    }

    fn surface(&mut self, at: u32) -> Result<Option<Id>> {
        let d = self.d;
        self.item(at, "surface", 0x40, |r, _, o| Ok(Item::Surface(Surface { words: words(d, o)?, trigger: r.trigger(be32(d, o + 0x3C)?)? })))
    }

    fn trigger(&mut self, at: u32) -> Result<Option<Id>> {
        let d = self.d;
        self.item(at, "trigger", 0x2C, |r, _, o| {
            Ok(Item::Trigger(Trigger {
                place: f32s(d, o)?,
                direction: f32s(d, o + 0xC)?,
                width: f32::from_bits(be32(d, o + 0x18)?),
                height: f32::from_bits(be32(d, o + 0x1C)?),
                node: r.somewhere(be32(d, o + 0x20)?),
                kind: half(d, o + 0x24)?,
                flags: half(d, o + 0x26)?,
                next: r.trigger(be32(d, o + 0x28)?)?,
            }))
        })
    }

    fn anim(&mut self, at: u32) -> Result<Option<Id>> {
        let d = self.d;
        self.item(at, "animation", 0x12C, |r, id, o| {
            let mut w: [u32; 75] = words(d, o)?;
            let [keys, times_at, values_at, target] = [0x104, 0x11C, 0x120, 0x124].map(|a| std::mem::take(&mut w[a / 4]));
            let keys = keys as usize;
            let number = |a| be32(d, a).map(f32::from_bits);
            let times = many(d, times_at as usize, keys, 4, number)?;
            r.part(id, 1, times_at, 4 * keys)?;
            let kind = w[0x100 / 4] & 0xF;
            let each = match kind {
                2 | 0xB | 0xC => 1,
                8 => 4,
                9 | 0xA => 3,
                _ => return err(format!("the animation at {at:#x} is of the kind {kind}")),
            };
            r.part(id, 2, values_at, 4 * each * keys)?;
            let values = if kind == 2 {
                Values::Textures(many(d, values_at as usize, keys, 4, |a| be32(d, a))?.into_iter().map(|t| r.texture(t)).collect::<Result<_>>()?)
            } else {
                Values::Numbers(many(d, values_at as usize, each * keys, 4, number)?)
            };
            Ok(Item::Anim(Anim { words: w, times, values, target: r.somewhere(target) }))
        })
    }

    /// What lies at the offset `at`.
    fn found(&self, at: u32) -> Result<Ref> {
        match self.parts.range(..=at).next_back() {
            Some((&from, &(to, item, part))) if at < to && item != HEADER => Ok(Ref { item, part, at: at - from }),
            _ => err(format!("nothing lies at {at:#x}")),
        }
    }
}

fn node_size(code: u32) -> Option<usize> {
    Some(match code {
        0x3064 => 0x3C,
        0x5064 => 0x1C,
        0x5065 => 0x20,
        0x5066 => 0x44,
        0xD064 => 0x4C,
        0xD065 => 0x58,
        0xD066 => 0x2C,
        _ => return None,
    })
}

fn display_list(d: &[u8], mut at: usize, vertices: u32, count: usize) -> Result<Vec<Draw>> {
    let mut out = vec![];
    loop {
        let [a, b] = words(d, at)?;
        let corners = |w: u32| [(w >> 16) as u8 / 2, (w >> 8) as u8 / 2, w as u8 / 2];
        let draw = match a >> 24 {
            0x01 => {
                let (n, end) = (a >> 12 & 0xFF, (a & 0xFF) / 2);
                let first = b.wrapping_sub(vertices) / 16;
                if end < n || first as usize + n as usize > count {
                    return err(format!("the list at {at:#x} takes vertices that aren't there"));
                }
                Draw::Vertices { first, count: n as u8, to: (end - n) as u8 }
            }
            0x03 => Draw::Cull { first: a as u16 / 2, last: b as u16 / 2 },
            0x05 => Draw::One(corners(a)),
            0x06 => Draw::Two(corners(a), corners(b)),
            0xDF if [a, b] == [0xDF00_0000, 0] => return Ok(out),
            _ => return err(format!("no such drawing command: {a:08x} {b:08x} at {at:#x}")),
        };
        // (Whatever isn't in the struct would be lost.)
        let (again, address) = encode(draw);
        if again != [a, b.wrapping_sub(if address { vertices } else { 0 })] {
            return err(format!("the drawing command {a:08x} {b:08x} at {at:#x} has more to it"));
        }
        out.push(draw);
        at += 8;
    }
}

/// The two words of a command, and whether the second is counted from the vertices' place.
fn encode(draw: Draw) -> ([u32; 2], bool) {
    let corners = |c: [u8; 3]| (c[0] as u32 * 2) << 16 | (c[1] as u32 * 2) << 8 | c[2] as u32 * 2;
    match draw {
        Draw::Vertices { first, count, to } => ([0x0100_0000 | (count as u32) << 12 | (to as u32 + count as u32) * 2, 16 * first], true),
        Draw::Cull { first, last } => ([0x0300_0000 | first as u32 * 2, last as u32 * 2], false),
        Draw::One(a) => ([0x0500_0000 | corners(a), 0], false),
        Draw::Two(a, b) => ([0x0600_0000 | corners(a), corners(b)], false),
    }
}

fn is_address(mask: &[u8], at: usize) -> bool {
    mask.get(at / 32).is_some_and(|b| b >> (7 - at / 4 % 8) & 1 != 0)
}

/// Words up to one that is `end`.
fn up_to(d: &[u8], at: &mut usize, end: u32) -> Result<Vec<u32>> {
    let mut out = vec![];
    loop {
        let w = be32(d, *at)?;
        *at += 4;
        if w == end {
            return Ok(out);
        }
        out.push(w);
    }
}

/// The first part of the header's place in the list of parts: it isn't an item.
const HEADER: Id = Id(u32::MAX);

impl Track {
    pub fn read(d: &[u8], mask: &[u8]) -> Result<Track> {
        if d.get(..4) != Some(b"Trak") {
            return err("not a track's model");
        }
        let mut at = 4;
        let heads = up_to(d, &mut at, u32::MAX)?;
        let (mut data, mut anims, mut alt) = (None, None, None);
        loop {
            let tag = be32(d, at)?.to_be_bytes();
            at += 4;
            match &tag {
                b"HEnd" => break,
                b"Data" if data.is_none() && anims.is_none() && alt.is_none() => {
                    let n = be32(d, at)? as usize;
                    data = Some(many(d, at + 4, n, 4, |a| be32(d, a))?);
                    at += 4 + 4 * n;
                }
                b"Anim" if anims.is_none() && alt.is_none() => anims = Some(up_to(d, &mut at, 0)?),
                b"AltN" if alt.is_none() => alt = Some(up_to(d, &mut at, 0)?),
                _ => return err(format!("the header has {tag:?} at {:#x}", at - 4)),
            }
        }
        let mut r = Reader { d, items: vec![], at: HashMap::new(), parts: BTreeMap::new(), depth: 0 };
        r.part(HEADER, 0, 0, at)?;
        let heads = heads.into_iter().map(|h| r.node(h)).collect::<Result<_>>()?;
        let there = |id: Option<Id>| id.ok_or_else(|| Error("an address of 0 in the header".into()));
        let alt = alt.map(|l| l.into_iter().map(|a| r.node(a).and_then(there)).collect::<Result<Vec<_>>>()).transpose()?;
        let anims = anims.map(|l| l.into_iter().map(|a| r.anim(a).and_then(there)).collect::<Result<Vec<_>>>()).transpose()?;

        // What is left over, apart from room that is 0.
        let mut ends: Vec<(u32, u32)> = r.parts.iter().map(|(&f, p)| (f, p.0)).collect();
        ends.push((d.len() as u32, 0));
        let gaps: Vec<(u32, u32)> = ends.windows(2).map(|w| (w[0].1, w[1].0)).filter(|&(f, t)| f < t).collect();
        let mut raws = vec![];
        for (from, to) in gaps {
            let bytes = &d[from as usize..to as usize];
            let addressed = (from.next_multiple_of(4)..to).step_by(4).any(|a| is_address(mask, a as usize));
            if bytes.iter().any(|&b| b != 0) || addressed {
                let id = Id(r.items.len() as u32);
                r.items.push(None);
                r.part(id, 0, from, bytes.len())?;
                raws.push((id, from, bytes));
            }
        }
        for (id, from, bytes) in raws {
            let mut addresses = vec![];
            for a in (from.next_multiple_of(4)..from + bytes.len() as u32).step_by(4).filter(|&a| is_address(mask, a as usize)) {
                addresses.push((a - from, r.found(be32(d, a as usize)?)?));
            }
            r.items[id.0 as usize] = Some(Arc::new(Item::Raw(Raw { bytes: bytes.to_vec(), addresses })));
        }
        let mut items: Vec<Arc<Item>> = r.items.iter().map(|i| i.clone().unwrap()).collect();
        for item in &mut items {
            let open = |f: &Option<Ref>| f.filter(|f| f.item == Id(u32::MAX)).is_some();
            let settle = |f: &mut Option<Ref>| -> Result<()> {
                if let Some(f) = f {
                    *f = r.found(f.at)?;
                }
                Ok(())
            };
            let wanted = match &**item {
                Item::Mesh(m) => open(&m.other),
                Item::Trigger(t) => open(&t.node),
                Item::Anim(a) => open(&a.target),
                _ => false,
            };
            if wanted {
                match Arc::make_mut(item) {
                    Item::Mesh(m) => settle(&mut m.other)?,
                    Item::Trigger(t) => settle(&mut t.node)?,
                    Item::Anim(a) => settle(&mut a.target)?,
                    _ => {}
                }
            }
        }
        let places = r.parts.iter().filter(|(_, p)| p.1 != HEADER).map(|(&f, p)| (p.1, p.2, f)).collect();
        Ok(Track { heads, data, anims, alt, items, places, length: d.len() as u32 })
    }

    /// Where an item was in the model that was read; None for one added since.
    pub fn place(&self, id: Id) -> Option<u32> {
        self.places.iter().find(|p| p.0 == id && p.1 == 0).map(|p| p.2)
    }

    pub fn item(&self, id: Id) -> &Item {
        &self.items[id.0 as usize]
    }

    pub fn item_mut(&mut self, id: Id) -> &mut Item {
        Arc::make_mut(&mut self.items[id.0 as usize])
    }

    pub fn add(&mut self, item: Item) -> Id {
        self.items.push(Arc::new(item));
        Id(self.items.len() as u32 - 1)
    }

    pub fn node(&self, id: Id) -> Option<&Node> {
        if let Item::Node(n) = self.item(id) { Some(n) } else { None }
    }

    pub fn mesh(&self, id: Id) -> Option<&Mesh> {
        if let Item::Mesh(m) = self.item(id) { Some(m) } else { None }
    }

    pub fn material(&self, id: Id) -> Option<&Material> {
        if let Item::Material(m) = self.item(id) { Some(m) } else { None }
    }

    pub fn texture(&self, id: Id) -> Option<&Texture> {
        if let Item::Texture(t) = self.item(id) { Some(t) } else { None }
    }

    pub fn surface(&self, id: Id) -> Option<&Surface> {
        if let Item::Surface(s) = self.item(id) { Some(s) } else { None }
    }

    pub fn trigger(&self, id: Id) -> Option<&Trigger> {
        if let Item::Trigger(t) = self.item(id) { Some(t) } else { None }
    }

    /// Everything the header leads to, in the order it is met.
    pub fn reached(&self) -> Vec<Id> {
        let mut seen = vec![false; self.items.len()];
        let mut out = vec![];
        let roots = self.heads.iter().copied().flatten().chain(self.alt.iter().flatten().copied()).chain(self.anims.iter().flatten().copied());
        let mut open: Vec<Id> = roots.collect();
        open.reverse();
        while let Some(id) = open.pop() {
            if std::mem::replace(&mut seen[id.0 as usize], true) {
                continue;
            }
            out.push(id);
            let mut next: Vec<Id> = self.parts(id).iter().flat_map(|p| p.addresses.iter()).filter_map(|a| if let Target::At(r) = a.1 { Some(r.item) } else { None }).collect();
            next.reverse();
            open.extend(next);
        }
        out
    }

    /// The model and its mask.
    pub fn write(&self, layout: Layout) -> Result<(Vec<u8>, Vec<u8>)> {
        let header = self.header();
        let mut at: HashMap<(Id, u8), u32> = HashMap::new();
        let mut parts: Vec<(u32, Part)> = vec![];
        let mut end = header.bytes.len() as u32;
        let mut put = |id: Id, n: u8, place: Option<u32>, part: Part| {
            let from = place.unwrap_or_else(|| end.next_multiple_of(part.align));
            end = end.max(from + part.bytes.len() as u32);
            at.insert((id, n), from);
            parts.push((from, part));
        };
        match layout {
            Layout::AsRead => {
                let mut all: HashMap<Id, Vec<Option<Part>>> = HashMap::new();
                for &(id, n, place) in &self.places {
                    let part = all.entry(id).or_insert_with(|| self.parts(id).into_iter().map(Some).collect())[n as usize].take();
                    put(id, n, Some(place), part.ok_or_else(|| Error("a part with two places".into()))?);
                }
                end = end.max(self.length);
            }
            Layout::Packed => self.reached().into_iter().for_each(|id| (0..).zip(self.parts(id)).for_each(|(n, p)| put(id, n, None, p))),
            Layout::Order(ids) => ids.iter().for_each(|&id| (0..).zip(self.parts(id)).for_each(|(n, p)| put(id, n, None, p))),
        }
        let mut out = vec![0; end.next_multiple_of(4) as usize];
        let mut mask = vec![0u8; (out.len() / 4).div_ceil(32) * 4];
        parts.push((0, header));
        for (from, part) in parts {
            let from = from as usize;
            out[from..from + part.bytes.len()].copy_from_slice(&part.bytes);
            for (a, target) in part.addresses {
                let a = from + a as usize;
                let value = match target {
                    Target::At(r) => at.get(&(r.item, r.part)).ok_or_else(|| Error(format!("{r:?} isn't in the model")))? + r.at,
                    Target::Nothing => 0,
                    Target::Texture(i) => (TEXTURE_REF_TAG as u32) << 24 | i,
                };
                out[a..a + 4].copy_from_slice(&value.to_be_bytes());
                mask[a / 32] |= 0x80 >> (a / 4 % 8);
            }
        }
        Ok((out, mask))
    }

    fn header(&self) -> Part {
        let mut p = Part::new(4);
        p.bytes.extend(b"Trak");
        self.heads.iter().for_each(|&h| p.marked(h.map(Ref::from)));
        p.word(u32::MAX);
        if let Some(d) = &self.data {
            p.bytes.extend(b"Data");
            p.word(d.len() as u32);
            p.words(d);
        }
        for (tag, list) in [(b"Anim", &self.anims), (b"AltN", &self.alt)] {
            if let Some(l) = list {
                p.bytes.extend(tag);
                l.iter().for_each(|&a| p.item(Some(a)));
                p.marked(None);
            }
        }
        p.bytes.extend(b"HEnd");
        p
    }

    /// The parts of an item as bytes; one that isn't there is empty.
    fn parts(&self, id: Id) -> Vec<Part> {
        let mut p = Part::new(4);
        match self.item(id) {
            Item::Node(n) => {
                p.word(n.shape.code());
                p.words(&n.flags);
                p.half(n.halves[0]);
                p.half(n.halves[1]);
                p.word(n.word);
                p.word(n.children.len() as u32);
                p.marked((!n.children.is_empty()).then_some(Ref { item: id, part: 1, at: 0 }));
                match &n.shape {
                    Shape::Group { bounds, lists } => {
                        p.floats(bounds);
                        p.words(lists);
                    }
                    Shape::Plain => {}
                    Shape::Choice(w) => p.word(*w),
                    Shape::Distance(w) => p.words(w),
                    Shape::Placed(m) => p.floats(m),
                    Shape::Pivoted(m, pivot) => {
                        p.floats(m);
                        p.floats(pivot);
                    }
                    Shape::Follow(w) => p.words(w),
                }
                let mut list = Part::new(4);
                n.children.iter().for_each(|&c| list.marked(c.map(Ref::from)));
                vec![p, list]
            }
            Item::Mesh(m) => {
                p.item(m.material);
                p.item(m.surface);
                p.floats(&m.bounds);
                p.half(m.groups);
                p.half(match m.faces {
                    Faces::Triangles => 3,
                    Faces::Quads => 4,
                    Faces::Strips => 5,
                    Faces::Other(n) => n,
                });
                p.part(id, 1, m.lengths.is_some());
                p.address(m.other);
                p.part(id, 2, m.points.is_some());
                p.part(id, 4, m.seen.is_some());
                p.part(id, 3, m.seen.is_some());
                p.half(m.points.as_ref().map_or(0, |v| v.len() as u16));
                p.half(m.seen.as_ref().map_or(0, |s| s.vertices.len() as u16));
                p.word(m.word);
                let (mut lengths, mut points, mut vertices, mut list) = (Part::new(4), Part::new(4), Part::new(8), Part::new(8));
                lengths.words(m.lengths.as_deref().unwrap_or(&[]));
                m.points.iter().flatten().flatten().for_each(|&c| points.half(c as u16));
                if let Some(s) = &m.seen {
                    for v in &s.vertices {
                        v.place.iter().for_each(|&c| vertices.half(c as u16));
                        vertices.half(v.flag);
                        v.st.iter().for_each(|&c| vertices.half(c as u16));
                        vertices.bytes.extend(v.colour);
                    }
                    for &draw in &s.list {
                        let ([a, b], address) = encode(draw);
                        list.word(a);
                        if address {
                            list.address(Some(Ref { item: id, part: 3, at: b }));
                        } else {
                            list.word(b);
                        }
                    }
                    list.words(&[0xDF00_0000, 0]);
                }
                vec![p, lengths, points, vertices, list]
            }
            Item::Material(m) => {
                p.words(&m.words);
                p.item(m.texture);
                p.item(m.drawing);
                vec![p]
            }
            Item::Texture(t) => {
                p.word(t.flags);
                t.size4.iter().for_each(|&h| p.half(h));
                p.word(t.word8);
                [t.format, t.half_e, t.width, t.height].into_iter().for_each(|h| p.half(h));
                p.words(&t.words);
                t.tiles.iter().for_each(|&t| p.item(t));
                p.word(t.word34);
                p.addresses.push((p.bytes.len() as u32, Target::Texture(t.index)));
                p.word(0);
                p.word(t.word3c);
                vec![p]
            }
            Item::Tile(w) => {
                p.words(w);
                vec![p]
            }
            Item::Drawing(w) => {
                p.words(w);
                vec![p]
            }
            Item::Surface(s) => {
                p.words(&s.words);
                p.marked(s.trigger.map(Ref::from));
                vec![p]
            }
            Item::Trigger(t) => {
                p.floats(&t.place);
                p.floats(&t.direction);
                p.floats(&[t.width, t.height]);
                p.marked(t.node);
                p.half(t.kind);
                p.half(t.flags);
                p.marked(t.next.map(Ref::from));
                vec![p]
            }
            Item::Anim(a) => {
                p.words(&a.words[..0x104 / 4]);
                p.word(a.times.len() as u32);
                p.words(&a.words[0x108 / 4..0x11C / 4]);
                p.part(id, 1, !a.times.is_empty());
                p.part(id, 2, !a.times.is_empty());
                p.address(a.target);
                p.word(a.words[0x128 / 4]);
                let (mut times, mut values) = (Part::new(4), Part::new(4));
                times.floats(&a.times);
                match &a.values {
                    Values::Numbers(v) => values.floats(v),
                    Values::Textures(v) => v.iter().for_each(|&t| values.item(t)),
                }
                vec![p, times, values]
            }
            Item::Raw(r) => {
                p.bytes = r.bytes.clone();
                p.addresses = r.addresses.iter().map(|&(a, t)| (a, Target::At(t))).collect();
                vec![p]
            }
        }
    }
}

enum Target {
    At(Ref),
    /// 0, but marked in the mask: some fields are whether there is anything or not. (The loader leaves a 0 alone.)
    Nothing,
    Texture(u32),
}

/// Bytes that stay together, with the addresses among them still open.
struct Part {
    align: u32,
    bytes: Vec<u8>,
    addresses: Vec<(u32, Target)>,
}

impl Part {
    fn new(align: u32) -> Self {
        Self { align, bytes: vec![], addresses: vec![] }
    }

    fn word(&mut self, w: u32) {
        self.bytes.extend(w.to_be_bytes());
    }

    fn half(&mut self, h: u16) {
        self.bytes.extend(h.to_be_bytes());
    }

    fn words(&mut self, w: &[u32]) {
        w.iter().for_each(|&w| self.word(w));
    }

    fn floats(&mut self, f: &[f32]) {
        f.iter().for_each(|f| self.word(f.to_bits()));
    }

    fn address(&mut self, to: Option<Ref>) {
        if let Some(r) = to {
            self.addresses.push((self.bytes.len() as u32, Target::At(r)));
        }
        self.word(0);
    }

    fn item(&mut self, id: Option<Id>) {
        self.address(id.map(Ref::from));
    }

    /// An address that the mask marks even if it is 0.
    fn marked(&mut self, to: Option<Ref>) {
        if to.is_none() {
            self.addresses.push((self.bytes.len() as u32, Target::Nothing));
        }
        self.address(to);
    }

    fn part(&mut self, item: Id, part: u8, there: bool) {
        self.address(there.then_some(Ref { item, part, at: 0 }));
    }
}
