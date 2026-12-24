//! The renderer (crate `gfx`) on the game's own display lists, those in the snapshots (`boot.rs` has the start-up's). What the pictures look
//! like nobody checks here; that they can be drawn, that it doesn't matter by how many, and that nothing but pictures is written.

use difftest::snapshot;
use gfx::Painter;

/// Where pixels go: the depths, the three pictures (640 by 480, 16 bits).
const PICTURES: [(u32, u32); 4] = [(0x14_D800, 0x9_6000), (0x63_B800, 0x9_6000), (0x6D_2C00, 0x9_6000), (0x76_A000, 0x9_6000)];

fn only_pictures(before: &[u32], after: &[u32]) {
    for (k, (a, b)) in before.iter().zip(after).enumerate() {
        let at = 4 * k as u32;
        assert!(a == b || PICTURES.iter().any(|p| (p.0..p.0 + p.1).contains(&at)), "{at:#x}: {a:#x} became {b:#x}");
    }
}

#[test]
fn snapshots_can_be_drawn() {
    for name in snapshot::NAMES {
        let Some(s) = snapshot::load(name) else { return };
        let mut m = s.clone();
        let m = m.rdram.mem();
        let list = m.read_u32(m.read_u32(0x8014_88C0) + 0x30);
        let draw = |workers| {
            let mut s = s.clone();
            let mut p = Painter::default();
            p.rdp.workers = workers;
            let counts = p.draw(s.rdram.as_words_mut(), list);
            assert_eq!(counts.unknown, 0, "{name}");
            assert!(counts.triangles + counts.rectangles > 100, "{name}: {counts:?}");
            s
        };
        let (one, seven) = (draw(1), draw(7));
        assert!(one.rdram.as_words() == seven.rdram.as_words(), "{name}: not the same by one and by seven");
        only_pictures(s.rdram.as_words(), one.rdram.as_words());
    }
}
