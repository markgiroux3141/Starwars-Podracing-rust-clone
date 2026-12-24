//! Small display lists whose pixels can be worked out by hand.

use gfx::Painter;

const LIST: u32 = 0x1000;
const DATA: u32 = 0x4000;
const PICTURE: u32 = 0x1_0000;
const DEPTH: u32 = 0x2_0000;
const WIDTH: u32 = 32;

/// RDRAM with a list in it, and room behind it for its data.
struct Scene {
    words: Vec<u32>,
    at: u32,
}

impl Scene {
    fn new() -> Self {
        let mut s = Scene { words: vec![0; 0x4_0000 / 4], at: LIST };
        s.add(0xFF10_0000 | (WIDTH - 1), PICTURE);
        s.add(0xFE00_0000, DEPTH);
        s.add(0xED00_0000, WIDTH * 4 << 12 | 32 * 4);
        s
    }

    fn add(&mut self, a: u32, b: u32) {
        self.words[self.at as usize / 4] = a;
        self.words[self.at as usize / 4 + 1] = b;
        self.at += 8;
    }

    fn halfwords(&mut self, at: u32, v: &[u16]) {
        for (k, v) in v.iter().enumerate() {
            let (w, s) = ((at as usize + 2 * k) / 4, 16 * (1 - (k as u32 & 1)));
            self.words[w] = self.words[w] & !(0xFFFF << s) | u32::from(*v) << s;
        }
    }

    /// The whole picture in one colour (its 16 bits).
    fn clear(&mut self, picture: u16) {
        self.add(0xEF30_0000, 0);
        self.add(0xF700_0000, u32::from(picture) * 0x1_0001);
        self.add(0xF600_0000 | (31 * 4) << 12 | 31 * 4, 0);
    }

    /// Everything the screen's size in pixels: a matrix that leaves pixels as they are, `x`, `y` from the middle.
    fn flat(&mut self) {
        // Viewport 32 x 32, depth 0..1023.
        self.halfwords(DATA, &[64, 64, 511, 0, 64, 64, 511, 0]);
        self.add(0xDC08_0008, DATA);
        // x / 16, y / 16, z / 16.
        let mut m = [0u16; 32];
        (m[16], m[21], m[26], m[15]) = (0x1000, 0x1000, 0x1000, 1);
        self.halfwords(DATA + 0x40, &m);
        self.add(0xDA38_0007, DATA + 0x40);
    }

    /// Three corners (`x`, `y`, `z`, colour) and their triangle.
    fn triangle(&mut self, at: u32, corners: [([i16; 3], u32); 3]) {
        for (k, (p, c)) in corners.into_iter().enumerate() {
            let [x, y, z] = p.map(|v| v as u16);
            self.halfwords(at + 16 * k as u32, &[x, y, z, 0, 0, 0, (c >> 16) as u16, c as u16]);
        }
        self.add(0x0100_3006, at);
        self.add(0x0500_0204, 0);
    }

    fn draw(&mut self, workers: usize) -> gfx::rsp::Counts {
        self.add(0xDF00_0000, 0);
        let mut p = Painter::default();
        p.rdp.workers = workers;
        p.draw(&mut self.words, LIST)
    }

    fn pixel(&self, x: u32, y: u32) -> u16 {
        let k = PICTURE + 2 * (y * WIDTH + x);
        (self.words[k as usize / 4] >> (16 - 8 * (k & 2))) as u16
    }
}

/// One round, the combiner's result as it is; `low` for the rest.
fn plain(s: &mut Scene, low: u32) {
    s.add(0xEF00_00C0, low);
}

/// The combiner gives one of its inputs (as the last of the four), colour and alpha.
fn only(s: &mut Scene, k: u32) {
    let (c, a) = (0xF << 20 | 0x1F << 15 | 7 << 12 | 7 << 9 | 0xF << 5 | 0x1F, 0xF << 28 | 0xF << 24 | 7 << 21 | 7 << 18 | k << 15 | 7 << 12 | k << 9 | k << 6 | 7 << 3 | k);
    s.add(0xFC00_0000 | c, a);
}

const RED: u16 = 0xF801;
const GREEN: u16 = 0x07C1;

#[test]
fn a_rectangle_of_one_colour() {
    let mut s = Scene::new();
    s.clear(GREEN);
    // From 4, 5 to 7, 6, the last ones too.
    s.add(0xF700_0000, u32::from(RED) * 0x1_0001);
    s.add(0xF600_0000 | (7 * 4) << 12 | 6 * 4, (4 * 4) << 12 | 5 * 4);
    s.draw(1);
    for y in 0..32 {
        for x in 0..32 {
            assert_eq!(s.pixel(x, y), if (4..=7).contains(&x) && (5..=6).contains(&y) { RED } else { GREEN }, "{x} {y}");
        }
    }
}

/// Half a square: the pixels its side goes through belong to it as far as the top left points of them do.
#[test]
fn a_triangle_from_its_corners() {
    let mut s = Scene::new();
    s.clear(0);
    s.flat();
    plain(&mut s, 0);
    only(&mut s, 4);
    s.add(0xD900_0000, 0x20_0004);
    s.triangle(DATA + 0x80, [([-16, 16, 0], 0xFF00_00FF), ([-16, -16, 0], 0xFF00_00FF), ([16, 16, 0], 0xFF00_00FF)]);
    let c = s.draw(1);
    assert_eq!((c.triangles, c.unknown), (1, 0));
    for y in 0..32 {
        for x in 0..32 {
            assert_eq!(s.pixel(x, y) & 0xFFFE, if x + y < 32 { RED & 0xFFFE } else { 0 }, "{x} {y}");
        }
    }
}

#[test]
fn colours_go_evenly_across() {
    let mut s = Scene::new();
    s.clear(0);
    s.flat();
    plain(&mut s, 0);
    only(&mut s, 4);
    s.add(0xD900_0000, 0x20_0004);
    s.triangle(DATA + 0x80, [([-16, 16, 0], 0), ([-16, -16, 0], 0), ([16, 16, 0], 0xFF00_00FF)]);
    s.draw(1);
    for x in 0..32 {
        let red = (255 * x / 32) as u16 >> 3;
        assert!((s.pixel(x, 0) >> 11).abs_diff(red) <= 1, "{x}: {:#x}", s.pixel(x, 0));
    }
}

/// The nearer one stays, whichever comes first; without comparing, the last one.
#[test]
fn what_is_nearer_hides_the_rest() {
    let near = [([-16, 16, -8], 0xFF00_00FFu32), ([-16, -16, -8], 0xFF00_00FF), ([16, 16, -8], 0xFF00_00FF)];
    let far = near.map(|(p, _)| ([p[0], p[1], 8], 0x00FF_00FF));
    for (first, second, compare, want) in [(near, far, true, RED), (far, near, true, RED), (near, far, false, GREEN)] {
        let mut s = Scene::new();
        s.clear(0);
        // (Depth as far as there is.)
        s.words[DEPTH as usize / 4..][..512].fill(0xFFFC_FFFC);
        s.flat();
        plain(&mut s, if compare { 0x30 } else { 0x20 });
        only(&mut s, 4);
        s.add(0xD900_0000, 0x20_0005);
        s.triangle(DATA + 0x80, first);
        s.triangle(DATA + 0xC0, second);
        s.draw(1);
        assert_eq!(s.pixel(3, 3) & 0xFFFE, want & 0xFFFE);
    }
}

/// Half of white over black: `(a * 31 / 255 ...)` in fives of a bit, as the blender has it.
#[test]
fn half_through() {
    let mut s = Scene::new();
    s.clear(1);
    // One round, colour by alpha over the picture, forced.
    plain(&mut s, 0x0050_4040);
    only(&mut s, 3);
    s.add(0xFA00_0000, 0xFFFF_FF80);
    s.add(0xF600_0000 | (8 * 4) << 12 | 8 * 4, 0);
    s.draw(1);
    // 255 * 16 / 32 = 127: 15 of 31. Beside it nothing changes.
    assert_eq!(s.pixel(2, 2) & 0xFFFE, 15 << 11 | 15 << 6 | 15 << 1);
    assert_eq!(s.pixel(8, 2), 1);
}

/// Four by four texels of 16 bits, loaded as one piece (its odd rows' halves change places on the way), drawn once as they are.
#[test]
fn a_texture_comes_out_as_it_went_in() {
    for cycle in [0u32, 0x20_0000] {
        let mut s = Scene::new();
        s.clear(0);
        let texels: Vec<u16> = (0..16).map(|k| (k * 0x0843 + 1) as u16 | 1).collect();
        s.halfwords(DATA, &texels);
        s.add(0xEF00_00C0 | cycle, 0);
        only(&mut s, 1);
        s.add(0xFD10_0000, DATA);
        // Tile 7 to load by: 16 texels, 2048 a word of 4 (a row).
        s.add(0xF510_0000, 0x0700_0000);
        s.add(0xF300_0000, 0x0700_0000 | 15 << 12 | 0x800);
        s.add(0xF510_0200, 0);
        s.add(0xF200_0000, (3 * 4) << 12 | 3 * 4);
        // In copy mode its end belongs to it, and the step is for four pixels.
        let (end, step) = if cycle == 0 { (14 * 4, 0x400) } else { (13 * 4, 0x1000) };
        s.add(0xE400_0000 | end << 12 | end, (10 * 4) << 12 | 10 * 4);
        s.add(0xE100_0000, 0);
        s.add(0xF100_0000, step << 16 | 0x400);
        assert_eq!(s.draw(1).rectangles, 2);
        for (k, t) in texels.iter().enumerate() {
            let (x, y) = (10 + k as u32 % 4, 10 + k as u32 / 4);
            assert_eq!(s.pixel(x, y) & 0xFFFE, t & 0xFFFE, "{cycle:#x}: {x} {y}");
        }
        assert_eq!((s.pixel(14, 10), s.pixel(10, 14), s.pixel(9, 10)), (0, 0, 0));
    }
}

/// Between two texels the way from one to the other.
#[test]
fn the_filter_mixes_neighbours() {
    let mut s = Scene::new();
    s.clear(0);
    s.halfwords(DATA, &[0x0001, 0xFFFF, 0x0001, 0xFFFF]);
    s.add(0xEF00_20C0, 0);
    only(&mut s, 1);
    s.add(0xFD10_0000, DATA);
    s.add(0xF510_0000, 0x0700_0000);
    s.add(0xF300_0000, 0x0700_0000 | 3 << 12);
    s.add(0xF510_0200, 0);
    s.add(0xF200_0000, (3 * 4) << 12);
    // A quarter of a texel a pixel.
    s.add(0xE400_0000 | (4 * 4) << 12 | 4, 0);
    s.add(0xE100_0000, 0);
    s.add(0xF100_0000, 0x100 << 16);
    s.draw(1);
    let got: Vec<u16> = (0..4).map(|x| s.pixel(x, 0) >> 11).collect();
    assert_eq!(got, [0, 64 >> 3, 128 >> 3, 191 >> 3]);
}

/// Cut at the eye: a floor that goes on behind it is still drawn in front.
#[test]
fn a_floor_under_the_eye() {
    let mut s = Scene::new();
    s.clear(0);
    s.halfwords(DATA, &[64, 64, 511, 0, 64, 64, 511, 0]);
    s.add(0xDC08_0008, DATA);
    // w = -z, x and y as they are.
    let mut m = [0u16; 32];
    (m[0], m[5], m[10], m[11]) = (1, 1, 0xFFFF, 0xFFFF);
    s.halfwords(DATA + 0x40, &m);
    s.add(0xDA38_0007, DATA + 0x40);
    plain(&mut s, 0);
    only(&mut s, 4);
    s.add(0xD900_0000, 0x20_0004);
    s.triangle(DATA + 0x80, [([-1000, -10, 100], 0xFF00_00FF), ([1000, -10, 100], 0xFF00_00FF), ([0, -10, -1000], 0xFF00_00FF)]);
    s.draw(1);
    assert_eq!(s.pixel(16, 28) & 0xFFFE, RED & 0xFFFE);
    assert_eq!(s.pixel(16, 10), 0);
}

/// However many draw it.
#[test]
fn the_same_with_any_number_of_workers() {
    let run = |workers| {
        let mut s = Scene::new();
        s.clear(GREEN);
        s.flat();
        s.add(0xD900_0000, 0x20_0005);
        only(&mut s, 4);
        let mut x = 12345u32;
        for k in 0..60 {
            let mut r = || {
                x = x.wrapping_mul(1_103_515_245).wrapping_add(12345);
                x >> 16
            };
            plain(&mut s, [0x0050_4078, 0x0044_2078, 0x30, 0x0050_4340][r() as usize % 4]);
            let at = [0; 3].map(|_| ([0; 3].map(|_| (r() % 40) as i16 - 20), r() << 16 | r()));
            s.triangle(DATA + 0x100 + 0x40 * k, at);
        }
        s.draw(workers);
        s.words
    };
    let one = run(1);
    assert!([2, 3, 12].into_iter().all(|n| run(n) == one));
}
