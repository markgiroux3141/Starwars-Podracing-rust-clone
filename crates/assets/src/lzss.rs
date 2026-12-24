//! The "Comp"/"Wolf" LZSS format over byte slices, for reading assets
//! straight from the ROM (NOTES.md, "Asset compression").
//!
//! This is the algorithm of `func_80011940`, whose register-exact port is
//! `game::asset::func_80011940`. `crates/difftest/tests/func_80011940.rs`
//! checks this version against the recompiled C as well.

/// Ring buffer size and initial write position (`func_80011940`, NOTES.md).
pub const WINDOW: usize = 0x1000;
const START: usize = 1;

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    /// The stream ended before its terminator.
    Truncated { at: usize },
    /// A reference read a window byte nothing had written yet. On the N64
    /// that is whatever RDRAM held below the input. No real asset does it
    /// (NOTES.md), so this refuses rather than guess.
    UnwrittenWindow { at: usize },
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Truncated { at } => write!(f, "LZSS stream truncated at input byte {at:#x}"),
            Error::UnwrittenWindow { at } => {
                write!(f, "LZSS reference at input byte {at:#x} reads the uninitialised window")
            }
        }
    }
}

impl std::error::Error for Error {}

/// A decompressed stream and how many input bytes it used, terminator included.
#[derive(Debug)]
pub struct Decompressed {
    pub data: Vec<u8>,
    pub consumed: usize,
}

/// Decompress an LZSS stream (the bytes after the 12-byte "Comp" header).
pub fn decompress(input: &[u8]) -> Result<Decompressed, Error> {
    let mut window = [0u8; WINDOW];
    let mut written = [false; WINDOW];
    let mut pos = START;
    let mut out = Vec::new();
    let mut i = 0;
    let byte = |i: usize| input.get(i).copied().ok_or(Error::Truncated { at: i });
    loop {
        let flags = byte(i)?;
        i += 1;
        for bit in 0..8 {
            if flags >> bit & 1 != 0 {
                let b = byte(i)?;
                i += 1;
                out.push(b);
                window[pos] = b;
                written[pos] = true;
                pos = (pos + 1) % WINDOW;
            } else {
                let (b0, b1) = (byte(i)?, byte(i + 1)?);
                let at = i;
                i += 2;
                let offset = usize::from(b0 & 0xF) << 8 | usize::from(b1);
                if offset == 0 {
                    return Ok(Decompressed { data: out, consumed: i });
                }
                for k in 0..usize::from(b0 >> 4) + 2 {
                    let src = (offset + k) % WINDOW;
                    if !written[src] {
                        return Err(Error::UnwrittenWindow { at });
                    }
                    let b = window[src];
                    out.push(b);
                    window[pos] = b;
                    written[pos] = true;
                    pos = (pos + 1) % WINDOW;
                }
            }
        }
    }
}

/// The longest repeat there can be, and the shortest that is worth its two bytes.
const LONGEST: usize = 17;
const SHORTEST: usize = 2;

/// The strings of the window (each place's next [`LONGEST`] bytes) as a sorted binary tree, by which the original's
/// compressor found repeats. Which of several equally long ones is taken depends on the tree's shape, so it is kept as there: no
/// balancing, a string met again in full takes the old one's place, one removed is replaced by the next smaller.
/// Place 0 is never a string: it stands for "none".
///
/// QUIRK: "none" is told what it hangs from all the same, and is removed like any other when the window comes round to
/// it. That cuts whatever is the smaller one below that string then off the tree, and what was cut off still
/// changes the tree when it is removed itself.
struct Tree {
    up: Vec<usize>,
    /// The smaller, the larger ones below.
    down: Vec<[usize; 2]>,
    window: Vec<u8>,
}

/// Where the tree hangs, as the larger one below.
const ROOT: usize = WINDOW;

impl Tree {
    fn new() -> Self {
        Tree { up: vec![0; WINDOW + 1], down: vec![[0; 2]; WINDOW + 1], window: vec![0; WINDOW] }
    }

    /// Puts `new` where `old` hangs: on `side` if `old` is there, else on the other, whatever is there (see QUIRK).
    fn hang(&mut self, old: usize, new: usize, side: usize) {
        let up = self.up[old];
        let side = if self.down[up][side] == old { side } else { 1 - side };
        self.down[up][side] = new;
        self.up[new] = up;
    }

    /// `new` has everything `old` had.
    fn replace(&mut self, old: usize, new: usize) {
        self.hang(old, new, 0);
        self.down[new] = self.down[old];
        for below in self.down[new] {
            self.up[below] = new;
        }
        self.up[old] = 0;
    }

    fn remove(&mut self, p: usize) {
        if self.up[p] == 0 {
            return;
        }
        match self.down[p] {
            [below, 0] | [0, below] => {
                self.hang(p, below, 1);
                self.up[p] = 0;
            }
            [mut next, _] => {
                while self.down[next][1] != 0 {
                    next = self.down[next][1];
                }
                self.remove(next);
                self.replace(p, next);
            }
        }
    }

    /// Puts in the string at `p`; how long the best repeat of it is, and where.
    fn add(&mut self, p: usize) -> (usize, usize) {
        if p == 0 {
            return (0, 0);
        }
        self.down[p] = [0; 2];
        let mut best = (0, 0);
        let (mut at, mut side) = (ROOT, 1);
        loop {
            let below = self.down[at][side];
            if below == 0 {
                (self.down[at][side], self.up[p]) = (p, at);
                return best;
            }
            at = below;
            let byte = |k: usize| self.window[k % WINDOW];
            let same = (0..LONGEST).take_while(|&i| byte(p + i) == byte(at + i)).count();
            if same >= best.0 {
                best = (same, at);
                if same == LONGEST {
                    self.replace(at, p);
                    return best;
                }
            }
            side = usize::from(byte(p + same) >= byte(at + same));
        }
    }
}

/// The other way: a stream that [`decompress`] and the game turn into `data`. It is, byte for byte, what the original's
/// makers got (all 92 compressed models of the USA ROM, `tests/rom.rs`).
pub fn compress(data: &[u8]) -> Vec<u8> {
    let mut out = vec![];
    let (mut flags, mut bit) = (0, 8);
    let mut give = |literal: bool, bytes: &[u8]| {
        if bit == 8 {
            (flags, bit) = (out.len(), 0);
            out.push(0);
        }
        out[flags] |= u8::from(literal) << bit;
        bit += 1;
        out.extend_from_slice(bytes);
    };
    let mut tree = Tree::new();
    let mut ahead = data.len().min(LONGEST);
    tree.window[START..START + ahead].copy_from_slice(&data[..ahead]);
    (tree.down[ROOT][1], tree.up[START]) = (START, ROOT);
    let (mut at, mut read, mut best) = (START, ahead, (0, 0));
    while ahead > 0 {
        let (length, from) = (best.0.min(ahead), best.1);
        let step = if length < SHORTEST {
            give(true, &[tree.window[at]]);
            1
        } else {
            give(false, &[((length - SHORTEST) << 4 | from >> 8) as u8, from as u8]);
            length
        };
        for _ in 0..step {
            let next = (at + LONGEST) % WINDOW;
            tree.remove(next);
            match data.get(read) {
                Some(&b) => (tree.window[next], read) = (b, read + 1),
                None => ahead -= 1,
            }
            at = (at + 1) % WINDOW;
            if ahead > 0 {
                best = tree.add(at);
            }
        }
    }
    give(false, &[0, 0]);
    out
}

/// A "Comp" block: the 12-byte header and its stream.
#[derive(Debug, PartialEq, Eq)]
pub struct Comp<'a> {
    /// Bytes 4..8. "Wolf" in every block of the USA ROM.
    pub tag: [u8; 4],
    /// Declared decompressed size.
    pub size: u32,
    pub stream: &'a [u8],
}

/// Recognise a "Comp" block, as the model loader does (first word only).
pub fn parse_comp(block: &[u8]) -> Option<Comp<'_>> {
    if block.len() < 12 || &block[..4] != b"Comp" {
        return None;
    }
    Some(Comp {
        tag: block[4..8].try_into().unwrap(),
        size: u32::from_be_bytes(block[8..12].try_into().unwrap()),
        stream: &block[12..],
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn literals_references_and_terminator() {
        // flags 0b0000_0111: three literals, then a reference to offset 1
        // (the first literal) of length 5 that overlaps itself, then the end.
        let s = [0x07, b'a', b'b', b'c', 0x30, 0x01, 0x00, 0x00];
        let d = decompress(&s).unwrap();
        assert_eq!(d.data, b"abcabcab");
        assert_eq!(d.consumed, s.len());
    }

    #[test]
    fn there_and_back() {
        let mut x = 1u32;
        for (n, letters) in [(0, 1), (1, 1), (17, 1), (18, 1), (5000, 1), (20_000, 3), (20_000, 256), (9000, 20)] {
            let data: Vec<u8> = (0..n)
                .map(|_| {
                    x = x.wrapping_mul(1_103_515_245).wrapping_add(12345);
                    ((x >> 16) % letters) as u8
                })
                .collect();
            let packed = compress(&data);
            let d = decompress(&packed).unwrap();
            assert!(d.data == data && d.consumed == packed.len(), "{n} of {letters}");
        }
    }

    #[test]
    fn errors() {
        assert_eq!(decompress(&[0x01]).unwrap_err(), Error::Truncated { at: 1 });
        assert_eq!(decompress(&[0x00, 0x00, 0x05]).unwrap_err(), Error::UnwrittenWindow { at: 1 });
        assert!(parse_comp(b"Comp").is_none());
        let c = parse_comp(b"CompWolf\x00\x00\x01\x00xyz").unwrap();
        assert_eq!((c.tag, c.size, c.stream), (*b"Wolf", 0x100, &b"xyz"[..]));
    }
}
