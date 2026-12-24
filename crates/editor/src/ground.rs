//! What the bits of a surface mean to a pod (NOTES.md, "Track models": `func_80066A80`, the names from the game's own debug line).

pub struct Kind {
    pub bit: u32,
    /// The game's own name for it.
    pub name: &'static str,
    /// In plain words. What only has a name, says so.
    pub what: &'static str,
    pub colour: [u8; 3],
}

const fn kind(bit: u32, name: &'static str, what: &'static str, colour: [u8; 3]) -> Kind {
    Kind { bit, name, what, colour }
}

pub const KINDS: [Kind; 19] = [
    kind(0, "ZOn", "flying without weight begins", [150, 110, 255]),
    kind(1, "ZOff", "flying without weight ends", [110, 80, 190]),
    kind(2, "Fast", "makes a pod faster", [60, 230, 90]),
    kind(3, "Slow", "slows a pod down", [230, 150, 50]),
    kind(4, "Swst", "slows a pod down a lot", [190, 100, 30]),
    kind(5, "Slip", "slippery", [120, 220, 255]),
    kind(6, "Dust", "dust behind a pod", [215, 190, 130]),
    kind(7, "Snow", "snow behind a pod", [235, 240, 250]),
    kind(8, "Wet", "water behind a pod", [70, 130, 230]),
    kind(9, "Ruff", "rough: a pod shakes", [160, 120, 90]),
    kind(10, "Swmp", "swamp", [110, 130, 60]),
    kind(11, "NSnw", "no snow falls here", [170, 180, 200]),
    kind(12, "Mirr", "shiny: things are mirrored", [200, 200, 255]),
    kind(13, "Lava", "lava: burns a pod", [255, 70, 20]),
    kind(14, "Fall", "a pod falls and is lost", [255, 30, 120]),
    kind(15, "Soft", "soft", [200, 170, 200]),
    kind(16, "NRSp", "a pod isn't put back here", [250, 220, 60]),
    kind(17, "Flat", "a pod stays level", [90, 200, 190]),
    kind(29, "Side", "side (only the game's name is known)", [140, 160, 120]),
];

/// Ordinary ground.
pub const PLAIN: [u8; 3] = [150, 160, 170];

/// The colour of ground with these kinds: what is most of a danger or a help goes first.
pub fn colour(kinds: u32) -> [u8; 3] {
    const FIRST: [u32; 19] = [14, 13, 2, 4, 3, 5, 0, 1, 10, 8, 7, 9, 12, 16, 17, 6, 15, 11, 29];
    FIRST.iter().find(|&&b| kinds >> b & 1 != 0).map_or(PLAIN, |b| KINDS.iter().find(|k| k.bit == *b).unwrap().colour)
}

pub fn names(kinds: u32) -> Vec<&'static Kind> {
    KINDS.iter().filter(|k| kinds >> k.bit & 1 != 0).collect()
}
