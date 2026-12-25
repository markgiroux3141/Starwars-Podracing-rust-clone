//! The game in a window: its pictures at the pace of the clock on the wall, the keyboard and controllers of the computer as the
//! console's, its sound on the loudspeaker, the cartridge's EEPROM in a file.
//!
//! Keys: the arrows are the stick, X is A, C is B, Z is Z, Return is Start, A and S are L and R, I J K L the yellow
//! buttons, T F G H the cross, F9 the sound off and on, F10 the picture as
//! the console shows it or its bare pixels, F11 the whole screen, Escape ends.

use std::collections::HashSet;
use std::num::NonZeroU32;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use gfx::vi::Look;
use gilrs::{Axis, Button, Gilrs};
use runtime::Pad;
use runtime::Machine;
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{ElementState, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{Fullscreen, Window, WindowId};

use crate::speaker::Speaker;

/// NTSC: a picture each 1001/60000 of a second.
const PICTURE: Duration = Duration::from_nanos(16_683_333);

/// The buttons as the console sends them.
mod buttons {
    pub const A: u16 = 0x8000;
    pub const B: u16 = 0x4000;
    pub const Z: u16 = 0x2000;
    pub const START: u16 = 0x1000;
    pub const UP: u16 = 0x800;
    pub const DOWN: u16 = 0x400;
    pub const LEFT: u16 = 0x200;
    pub const RIGHT: u16 = 0x100;
    pub const L: u16 = 0x20;
    pub const R: u16 = 0x10;
    pub const C_UP: u16 = 8;
    pub const C_DOWN: u16 = 4;
    pub const C_LEFT: u16 = 2;
    pub const C_RIGHT: u16 = 1;
}
use buttons::*;

const KEYS: [(KeyCode, u16); 14] = [
    (KeyCode::KeyX, A),
    (KeyCode::KeyC, B),
    (KeyCode::KeyZ, Z),
    (KeyCode::Enter, START),
    (KeyCode::KeyT, UP),
    (KeyCode::KeyG, DOWN),
    (KeyCode::KeyF, LEFT),
    (KeyCode::KeyH, RIGHT),
    (KeyCode::KeyA, L),
    (KeyCode::KeyS, R),
    (KeyCode::KeyI, C_UP),
    (KeyCode::KeyK, C_DOWN),
    (KeyCode::KeyJ, C_LEFT),
    (KeyCode::KeyL, C_RIGHT),
];

/// A controller of today's.
const PAD: [(Button, u16); 13] = [
    (Button::South, A),
    (Button::West, B),
    (Button::East, B),
    (Button::LeftTrigger2, Z),
    (Button::RightTrigger2, Z),
    (Button::Start, START),
    (Button::LeftTrigger, L),
    (Button::RightTrigger, R),
    (Button::DPadUp, UP),
    (Button::DPadDown, DOWN),
    (Button::DPadLeft, LEFT),
    (Button::DPadRight, RIGHT),
    (Button::North, C_UP),
];

/// The console's own controller on a USB adapter: its buttons by number.
const ADAPTER: [(u32, u16); 10] = [(2, A), (1, B), (6, Z), (12, START), (4, L), (5, R), (9, C_UP), (3, C_DOWN), (0, C_LEFT), (8, C_RIGHT)];

/// How far the console's stick goes, of the 127 there could be.
const REACH: f32 = 80.0;

struct Game {
    machine: Arc<Machine>,
    /// Where the EEPROM is kept; None: it isn't.
    save: Option<PathBuf>,
    saved: Vec<u8>,
    window: Option<(Rc<Window>, softbuffer::Surface<Rc<Window>, Rc<Window>>)>,
    pads: Option<Gilrs>,
    held: HashSet<KeyCode>,
    next: Instant,
    painter: Arc<Mutex<gfx::Painter>>,
    speaker: Speaker,
    look: Look,
    shown: Option<gfx::vi::Picture>,
    /// Pictures run and the game's own drawn, since when: for the title.
    count: (u32, u64, Instant),
}

/// A race on the track of this number, from the start line on. (Not the player's saved game: everything here is made up for the one
/// race, and forgotten.)
pub fn race(cartridge: Arc<[u8]>, track: usize) -> Result<std::convert::Infallible, String> {
    let machine = crate::machine(cartridge, None);
    crate::mixed(&machine);
    crate::race::to_the_line(&machine, track)?;
    show(machine, None)
}

/// The game from the switch on. `save`: the file with what the player has saved.
pub fn run(cartridge: Arc<[u8]>, save: PathBuf) -> ! {
    let machine = crate::machine(cartridge, std::fs::read(&save).ok());
    crate::mixed(&machine);
    show(machine, Some(save))
}

/// Runs until the window is closed.
fn show(machine: Arc<Machine>, save: Option<PathBuf>) -> ! {
    let painter = crate::drawn(&machine);
    let speaker = Speaker::new(&machine);
    let saved = machine.look(|_, d| d.pif.eeprom.clone());
    let pads = Gilrs::new().map_err(|e| eprintln!("no controllers: {e}")).ok();
    let now = Instant::now();
    let mut game = Game { machine, save, saved, window: None, pads, held: HashSet::new(), next: now, painter, speaker, look: Look::Console, shown: None, count: (0, 0, now) };
    let events = EventLoop::new().expect("a window system");
    events.run_app(&mut game).expect("the window's events");
    game.keep();
    // (The game's threads wait for ever.)
    std::process::exit(0)
}

impl Game {
    /// The EEPROM to its file, if the game has written to it.
    fn keep(&mut self) {
        let Some(save) = &self.save else { return };
        let now = self.machine.look(|_, d| d.pif.eeprom.clone());
        if now != self.saved {
            let written = save.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|()| std::fs::write(save, &now));
            match written {
                Ok(()) => self.saved = now,
                Err(e) => eprintln!("{}: {e}", save.display()),
            }
        }
    }

    fn pad(&mut self) -> Pad {
        let held = |k| self.held.contains(&k);
        let mut pressed = KEYS.iter().filter(|(k, _)| held(*k)).fold(0, |b, k| b | k.1);
        let way = |more, less| f32::from(i8::from(held(more)) - i8::from(held(less)));
        let mut stick = (way(KeyCode::ArrowRight, KeyCode::ArrowLeft), way(KeyCode::ArrowUp, KeyCode::ArrowDown));
        if let Some(pads) = &mut self.pads {
            while pads.next_event().is_some() {}
            for (_, pad) in pads.gamepads() {
                // (An adapter for the console's own has names for its buttons that mean nothing: there the numbers count.)
                let name = pad.name().to_lowercase();
                let own = name.contains("n64") || name.contains("adapter") || pad.mapping_source() == gilrs::MappingSource::None;
                if own {
                    for (code, _) in pad.state().buttons().filter(|b| b.1.is_pressed()) {
                        pressed |= ADAPTER.iter().filter(|a| a.0 == code.into_u32() & 0xFFFF).fold(0, |b, a| b | a.1);
                    }
                    for (b, bit) in &PAD[8..12] {
                        pressed |= if pad.is_pressed(*b) { *bit } else { 0 };
                    }
                } else {
                    pressed |= PAD.iter().filter(|(b, _)| pad.is_pressed(*b)).fold(0, |b, k| b | k.1);
                    let (x, y) = (pad.value(Axis::RightStickX), pad.value(Axis::RightStickY));
                    for (on, b) in [(y > 0.5, C_UP), (y < -0.5, C_DOWN), (x < -0.5, C_LEFT), (x > 0.5, C_RIGHT)] {
                        pressed |= if on { b } else { 0 };
                    }
                }
                let (x, y) = (pad.value(Axis::LeftStickX), pad.value(Axis::LeftStickY));
                if x.hypot(y) > 0.15 {
                    stick = (x, y);
                }
            }
        }
        let long = stick.0.hypot(stick.1).max(1.0);
        Pad { buttons: pressed, across: (stick.0 / long * REACH) as i8, up: (stick.1 / long * REACH) as i8 }
    }

    /// The next picture, and what the screen shows then.
    fn step(&mut self) -> Result<(), String> {
        let pad = self.pad();
        self.machine.look(|_, d| d.pif.pads[0] = Some(pad));
        self.machine.run(1)?;
        let (painter, look) = (self.painter.lock().unwrap(), self.look);
        let (shown, drawn) = self.machine.look(|r, d| (gfx::vi::picture(r.as_words(), painter.rdp.hidden(), &d.vi, look), d.tasks.drawings));
        drop(painter);
        self.shown = shown;
        self.count.0 += 1;
        let since = self.count.2.elapsed();
        if since >= Duration::from_secs(1) {
            let each = |n: f64| n / since.as_secs_f64();
            if let Some((w, _)) = &self.window {
                w.set_title(&format!("racer-rs: {:.0} pictures a second, {:.0} drawn", each(self.count.0.into()), each((drawn - self.count.1) as f64)));
            }
            self.count = (0, drawn, Instant::now());
            self.keep();
            self.speaker.look_after();
        }
        Ok(())
    }

    fn show(&mut self) {
        let Some((window, surface)) = &mut self.window else { return };
        let size = window.inner_size();
        let (Some(w), Some(h)) = (NonZeroU32::new(size.width), NonZeroU32::new(size.height)) else { return };
        if surface.resize(w, h).is_err() {
            return;
        }
        let Ok(mut to) = surface.buffer_mut() else { return };
        to.fill(0);
        if let Some(p) = &self.shown {
            // As a television: four to three, whatever its lines.
            let (w, h) = (size.width as usize, size.height as usize);
            let (across, down) = if w * 3 > h * 4 { (h * 4 / 3, h) } else { (w, w * 3 / 4) };
            let (left, top) = ((w - across) / 2, (h - down) / 2);
            p.scaled(across, down, self.look == Look::Console, &mut to[top * w + left..], w);
        }
        window.pre_present_notify();
        if let Err(e) = to.present() {
            eprintln!("the window: {e}");
        }
    }
}

impl ApplicationHandler for Game {
    fn resumed(&mut self, events: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let how = Window::default_attributes().with_title("racer-rs").with_inner_size(LogicalSize::new(960.0, 720.0));
        let window = Rc::new(events.create_window(how).expect("a window"));
        let context = softbuffer::Context::new(Rc::clone(&window)).expect("something to draw on");
        let surface = softbuffer::Surface::new(&context, Rc::clone(&window)).expect("something to draw on");
        self.window = Some((window, surface));
        self.next = Instant::now();
    }

    fn window_event(&mut self, events: &ActiveEventLoop, _: WindowId, e: WindowEvent) {
        match e {
            WindowEvent::CloseRequested => events.exit(),
            WindowEvent::RedrawRequested => self.show(),
            WindowEvent::Focused(false) => self.held.clear(),
            WindowEvent::KeyboardInput { event, .. } => {
                let PhysicalKey::Code(k) = event.physical_key else { return };
                match (k, event.state) {
                    (KeyCode::Escape, ElementState::Pressed) => events.exit(),
                    (KeyCode::F9, ElementState::Pressed) if !event.repeat => {
                        self.speaker.switch();
                    }
                    (KeyCode::F10, ElementState::Pressed) if !event.repeat => self.look = if self.look == Look::Raw { Look::Console } else { Look::Raw },
                    (KeyCode::F11, ElementState::Pressed) if !event.repeat => {
                        if let Some((w, _)) = &self.window {
                            w.set_fullscreen(if w.fullscreen().is_none() { Some(Fullscreen::Borderless(None)) } else { None });
                        }
                    }
                    (k, ElementState::Pressed) => {
                        self.held.insert(k);
                    }
                    (k, ElementState::Released) => {
                        self.held.remove(&k);
                    }
                }
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, events: &ActiveEventLoop) {
        let now = Instant::now();
        if now >= self.next {
            if let Err(why) = self.step() {
                eprintln!("stopped: {why}");
                events.exit();
                return;
            }
            // (Late by a few pictures: made up for. By more, as after the computer slept: forgotten.)
            self.next += PICTURE;
            if self.next + 8 * PICTURE < now {
                self.next = now;
            }
            if let Some((w, _)) = &self.window {
                w.request_redraw();
            }
        }
        events.set_control_flow(ControlFlow::WaitUntil(self.next));
    }
}
