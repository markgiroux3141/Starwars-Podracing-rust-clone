//! The last picture's display list of each snapshot, drawn: `cargo run --release -p difftest --example draw_snapshots DIR [NAME ...]`.
//! What comes out is the game's, so DIR belongs in `dumps/`.

use difftest::snapshot;

fn main() {
    let mut args = std::env::args().skip(1);
    let dir = args.next().expect("where to");
    let mut names: Vec<String> = args.collect();
    if names.is_empty() {
        names = snapshot::NAMES.map(String::from).to_vec();
    }
    for name in names {
        let Some(mut s) = snapshot::load(&name) else { panic!("no snapshot {name}") };
        let m = s.rdram.mem();
        let list = m.read_u32(m.read_u32(0x8014_88C0) + 0x30);
        let mut painter = gfx::Painter::default();
        // (Twenty times: the first is slower.)
        let mut times = vec![];
        let mut counts = Default::default();
        for _ in 0..20 {
            let started = std::time::Instant::now();
            counts = painter.draw(s.rdram.as_words_mut(), list);
            times.push(started.elapsed());
        }
        times.sort();
        let (at, _) = painter.rdp.target();
        // The screen's settings (libultra's record of the picture that is shown, its mode's first half picture).
        let m = s.rdram.mem();
        let shown = m.read_u32(0x800A_7F50);
        let mode = m.read_u32(shown + 8);
        let word = |k: u32| m.read_u32(mode + 4 * k);
        let mut vi = [0; 14];
        (vi[0], vi[1], vi[2], vi[9], vi[10], vi[12], vi[13]) = (m.read_u32(shown + 0xC), at + word(10), word(2), word(7), word(12), word(8), word(11));
        let sum = s.rdram.as_words().iter().fold(0xCBF2_9CE4_8422_2325u64, |h, &w| (h ^ u64::from(w)).wrapping_mul(0x100_0000_01B3));
        println!("{name}: {counts:?}, memory {sum:016x}, {:.1} ms", times[times.len() / 2].as_secs_f64() * 1e3);
        if let Some(p) = gfx::vi::picture(s.rdram.as_words(), painter.rdp.hidden(), &vi, gfx::vi::Look::Console) {
            std::fs::write(format!("{dir}/{name}.png"), gfx::png::encode(p.width, p.height, &p.rgb)).expect("write");
        }
    }
}
