//! What controllers the computer has and what they send, for so many seconds (default 5): for the tables in `window.rs`.

fn main() {
    let seconds = std::env::args().nth(1).map_or(5.0, |a| a.parse::<f64>().expect("seconds"));
    let mut pads = gilrs::Gilrs::new().expect("controllers");
    let started = std::time::Instant::now();
    let list = |pads: &gilrs::Gilrs| {
        for (id, p) in pads.gamepads() {
            let down: Vec<u32> = p.state().buttons().filter(|b| b.1.is_pressed()).map(|b| b.0.into_u32()).collect();
            let axes: Vec<(u32, f32)> = p.state().axes().map(|a| (a.0.into_u32(), a.1.value())).collect();
            println!("{id}: {:?} ({:?}, {:?}) names by {:?}: down {down:x?}, axes {axes:x?}", p.name(), p.vendor_id(), p.product_id(), p.mapping_source());
        }
    };
    list(&pads);
    while started.elapsed().as_secs_f64() < seconds {
        while let Some(e) = pads.next_event() {
            println!("{:6.2} {} {:?}", started.elapsed().as_secs_f64(), e.id, e.event);
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    list(&pads);
}
