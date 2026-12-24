//! The game as it is, from snapshots of RDRAM ([`difftest::snapshot`]): the main loop's frames go on from there.
//!
//! - In C, and some of the calls made on the way, each with the memory and registers it really gets, are run again by C and
//!   port side by side (`calls_*`).
//! - Once in C and once with every ported function a port, together (`frames_*`): after each of the loop's steps memory and
//!   registers are the same.
//!
//! `SNAPSHOT_FRAMES` says how many frames, if not as few as here.

use difftest::{compare, diff_states, hw, mq, rom, snapshot, State};
use game::recomp::{reg::*, RecompContext};
use oracle::doubles::{calls_in_run, Installed};
use oracle::entries;
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::mpsc::sync_channel;
use std::sync::{Arc, Mutex};

/// The main thread's stack pointer inside its loop (func_8002F750; its stack begins at 0x800D9BB0).
const LOOP_SP: u32 = 0x800D_9BB0 - 0x38;
/// libultra's `osClockRate` a second, and what a look at the counter takes here.
const COUNTS: u32 = 46_875_000;
const LOOK: u32 = 0x400;

fn word(s: &State, a: u32) -> u32 {
    s.rdram.as_words()[((a - 0x8000_0000) / 4) as usize]
}

/// Whatever is no memory: the devices idle, the RSP done with each task at once, a controller, the counter (as a run
/// begins).
struct Machine {
    count: Rc<Cell<u32>>,
    devices: Rc<RefCell<hw::Devices>>,
    _doubles: Vec<Installed>,
}

/// The counter now, in a run at whose beginning it was `begins`.
fn looked(begins: u32) -> u32 {
    begins.wrapping_add(LOOK * calls_in_run("func_8008C550") as u32)
}

/// How often the last run looked at it.
fn looks(s: &State) -> u32 {
    s.calls.iter().filter(|c| c.name == "func_8008C550").count() as u32
}

/// What tells one machine from another.
#[derive(Clone, Copy)]
struct Now {
    count: u32,
    pad: [u8; 4],
}

impl Machine {
    fn new() -> Self {
        let (mut doubles, devices) = hw::install_devices(&[
            (hw::SP_STATUS, vec![1]),
            (hw::AI_STATUS, vec![0]),
            (hw::SI_STATUS, vec![0]),
            (hw::PI_STATUS, vec![0]),
        ]);
        devices.borrow_mut().rsp_says(snapshot::RSP_QUEUE, vec![vec![1, 2]]);
        devices.borrow_mut().si_says(snapshot::PAD_QUEUE, 0);
        // The picture ends when it is waited for (func_80039EC0, a new video mode).
        doubles.extend(mq::install_waking(snapshot::PICTURE_QUEUE, 3));
        doubles.extend(rom::install_rom_doubles());
        doubles.push(hw::install_ai_length(vec![0]));
        doubles.push(hw::install_int_mask(0x3F).0);
        let count = Rc::new(Cell::new(0u32));
        let begins = Rc::clone(&count);
        doubles.push(oracle::doubles::install("func_8008C550", move |_, ctx| ctx.gpr[V0] = looked(begins.get()) as i32 as i64 as u64));
        Self { count, devices, _doubles: doubles }
    }

    fn set(&self, now: Now) {
        self.count.set(now.count);
        self.devices.borrow_mut().pad_says(now.pad);
    }
}

/// A state for another thread, and the machine's then.
struct Sent(State, Now);
// SAFETY: the context's one pointer is into itself; [`Sent::here`] sets it again.
unsafe impl Send for Sent {}

impl Sent {
    fn here(self) -> (State, Now) {
        let mut s = self.0;
        s.ctx.fix_f_odd();
        (s, self.1)
    }
}

/// The controller in the k-th frame from that save. In a race held forward with the button that goes, the others and the
/// stick now and then, but no Start: the pause has its own frame, and none ends it here. In the menus one button after
/// another, half of them A, for four frames of twelve, so that the pages go by.
/// `SNAPSHOT_SEED` for another run than the usual one; from 100 on the race's buttons are tapped as well.
fn pad(name: &str, k: u32) -> [u8; 4] {
    let seed = std::env::var("SNAPSHOT_SEED").map_or(0u64, |n| n.parse().unwrap());
    if name.starts_with("race") && name != "race_finish" && seed < 100 {
        let mut rng = difftest::Rng::new(u64::from(k / 6) ^ 0x9AD ^ seed << 32);
        let x = rng.next_u32();
        let some = |bit: u32, mask: u8| if x >> bit & 3 == 0 { mask } else { 0 };
        // (A; B, Z, the cross; the C buttons, L and R.)
        let high = 0x80 | some(0, 0x40) | some(2, 0x20) | some(4, 1 << (x >> 6 & 3));
        let low = some(8, 1 << (x >> 10 & 3)) | some(12, 0x20) | some(14, 0x10);
        [high, low, ((x >> 16) as u8 as i8 / 2) as u8, 70]
    } else if k % 12 < 4 {
        let mut rng = difftest::Rng::new(u64::from(k / 12) ^ 0x7A9 ^ seed << 32);
        let x = rng.next_u32();
        let across = [0i8, 0, 70, -70][(x >> 16 & 3) as usize] as u8;
        let up = [0i8, 0, 70, -70][(x >> 18 & 3) as usize] as u8;
        match x & 15 {
            0..8 => [0x80, 0, 0, 0],
            8 => [0x40, 0, 0, 0],
            9 => [0x10, 0, 0, 0],
            10 => [0x20, 0, across, up],
            11 | 12 => [1 << (x >> 4 & 3), 0, 0, 0],
            13 => [0, 1 << (x >> 4 & 3), 0, 0],
            _ => [0, 0, across, up],
        }
    } else {
        [0; 4]
    }
}

/// Runs the loop's frames (func_8002F750 from 0x8002F808): `step` runs a function by its name with that argument and
/// gives its result.
fn play(frames: u32, mut step: impl FnMut(u32, &'static str, u64) -> u64, mut between: impl FnMut(u32, &'static str)) {
    for k in 0..frames {
        for f in ["func_80008548", "func_80008F28", "func_80018440", "func_8002ECA0", "func_8000C530", "func_80081360", "func_80008F28", "func_80009580", "func_80009820", "func_8002F024"] {
            step(k, f, 0);
        }
        let rest: &[_] = if step(k, "func_8002F054", 0) == 0 {
            &["func_80006C00", "func_8003F388", "func_80008F28", "func_8003F474", "func_8003F560", "func_80008F28", "func_8003F64C"]
        } else {
            &["func_8002F2D0"]
        };
        for f in rest.iter().chain(&["func_8000BC10", "func_80008F28", "func_80087198"]) {
            step(k, f, 0);
        }
        between(k, "the picture is shown");
        for f in ["func_80085D44", "func_80008F28", "func_8002FDBC"] {
            step(k, f, 0);
        }
    }
}

/// The states' own part of a frame: the time that goes by, the picture's interrupt.
fn goes_on(s: &mut State) {
    snapshot::picture_shown(s);
}

fn frames(few: u32) -> u32 {
    std::env::var("SNAPSHOT_FRAMES").map_or(few, |n| n.parse().unwrap())
}

fn began(name: &str) -> Option<(State, u32)> {
    let mut s = snapshot::load(name)?;
    snapshot::main_thread_alone(&mut s);
    let count = word(&s, 0x800A_6760);
    Some((s, count))
}

/// How the calls of one function went.
#[derive(Default)]
struct Told {
    calls: usize,
    compared: usize,
    wrong: Option<String>,
}

/// `SNAPSHOT_LIST`: a directory for the names of the functions that ran.
fn listed(name: &str, functions: &[&str]) {
    if let Ok(list) = std::env::var("SNAPSHOT_LIST") {
        std::fs::write(format!("{list}/{name}.txt"), functions.iter().map(|n| format!("{n}\n")).collect::<String>()).unwrap();
    }
}

/// Of each ported function's calls the first three, every 2^k-th and one in a thousand of the rest are compared.
fn calls(name: &str) {
    let Some((mut s, count)) = began(name) else { return };
    let ports: Vec<_> = oracle::recomp::FUNCTIONS.iter().map(|(name, _)| game::PORTED.iter().find(|p| p.name == *name && difftest::can_be_tested(name))).collect();
    let told: Arc<Mutex<BTreeMap<&'static str, Told>>> = Arc::default();
    let (send, get) = sync_channel::<(usize, Sent)>(16);
    let get = Mutex::new(get);
    std::thread::scope(|scope| {
        for k in 0..3 {
            let (told, get, ports) = (Arc::clone(&told), &get, &ports);
            let compares = move || {
                let machine = Machine::new();
                loop {
                    let Ok((which, sent)) = get.lock().unwrap().recv() else { return };
                    let (s, now) = sent.here();
                    let p = ports[which].unwrap();
                    machine.set(now);
                    // (A thread that ends would let the others wait for ever.)
                    let compared = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| compare(p.name, p.func, &s)));
                    let wrong = compared.map_or(Some(format!("{}: a panic, see above", p.name)), |r| r.err().map(|d| d.to_string()));
                    let mut told = told.lock().unwrap();
                    let t = told.entry(p.name).or_default();
                    t.compared += 1;
                    t.wrong = t.wrong.take().or(wrong);
                }
            };
            std::thread::Builder::new().name(format!("{name} {k}")).stack_size(16 << 20).spawn_scoped(scope, compares).unwrap();
        }
        let calls = Rc::new(RefCell::new(vec![0usize; ports.len()]));
        let all = Rc::new(Cell::new(0usize));
        let there: Rc<Vec<bool>> = Rc::new(ports.iter().map(Option::is_some).collect());
        let machine = Machine::new();
        machine.count.set(count);
        let like = Rc::new(s.clone());
        let now = Rc::new(Cell::new([0; 4]));
        let s = RefCell::new(&mut s);
        play(
            frames(3),
            |k, step, arg| {
                let mut s = s.borrow_mut();
                now.set(pad(name, k));
                machine.devices.borrow_mut().pad_says(pad(name, k));
                (s.ctx.gpr[SP], s.ctx.gpr[A0]) = (LOOP_SP as i32 as i64 as u64, arg);
                let (calls, all, send, there, like) = (Rc::clone(&calls), Rc::clone(&all), send.clone(), Rc::clone(&there), Rc::clone(&like));
                let (count, now) = (Rc::clone(&machine.count), Rc::clone(&now));
                let hook = move |which: usize, rdram: *mut u8, ctx: *mut RecompContext| {
                    calls.borrow_mut()[which] += 1;
                    let n = calls.borrow()[which];
                    all.set(all.get() + 1);
                    if there[which] && (n <= 3 || n.is_power_of_two() || all.get() % 1009 == 0) {
                        // SAFETY: what the run was given, not used by it during this.
                        let state = unsafe { State::copied(&like, rdram, &*ctx) };
                        send.send((which, Sent(state, Now { count: looked(count.get()), pad: now.get() }))).unwrap();
                    }
                    // SAFETY: the call as it was.
                    unsafe { entries::original(which)(rdram, ctx) };
                };
                let f = oracle::recomp::by_name(step).unwrap();
                entries::with_hook(hook, || s.run(f));
                machine.count.set(machine.count.get().wrapping_add(LOOK * looks(&s)));
                s.ctx.gpr[V0]
            },
            |_, _| {
                machine.count.set(machine.count.get().wrapping_add(COUNTS / 60));
                goes_on(&mut s.borrow_mut());
            },
        );
        drop(send);
        for (k, &n) in calls.borrow().iter().enumerate().filter(|(_, n)| **n > 0) {
            told.lock().unwrap().entry(oracle::recomp::FUNCTIONS[k].0).or_default().calls = n;
        }
    });
    let told = Arc::into_inner(told).unwrap().into_inner().unwrap();
    let ports: Vec<_> = told.iter().filter(|(_, t)| t.compared > 0).collect();
    let wrong: Vec<_> = ports.iter().filter_map(|(n, t)| Some((n, t.wrong.as_ref()?))).collect();
    println!(
        "{name}: {} functions called, {} calls; {} ports compared on {} of them; {} wrong",
        told.len(),
        told.values().map(|t| t.calls).sum::<usize>(),
        ports.len(),
        ports.iter().map(|(_, t)| t.compared).sum::<usize>(),
        wrong.len()
    );
    listed(name, &told.keys().copied().collect::<Vec<_>>());
    for (_, d) in &wrong {
        println!("{d}");
    }
    assert!(wrong.is_empty());
}

/// The menu goes to that page (`func_800469B4(menu, page)`, as its pages do), with the byte at `+0x6C` as given: whether it is
/// a circuit's race, for money.
#[derive(Clone, Copy)]
struct Goes {
    page: u32,
    cup: u8,
}

/// The same frames in C and by all ports together, step by step.
fn together(name: &str, goes: Option<Goes>) {
    let Some((s, count)) = began(name) else { return };
    let ports: Rc<Vec<_>> = Rc::new(oracle::recomp::FUNCTIONS.iter().map(|(name, _)| game::PORTED.iter().find(|p| p.name == *name).map(|p| p.func)).collect());
    let machine = Machine::new();
    machine.count.set(count);
    let states = RefCell::new((s.clone(), s));
    let ran = Rc::new(Cell::new([0usize; 2]));
    let which_ran = Rc::new(RefCell::new(vec![false; ports.len()]));
    // (From the menus far enough to begin a race: func_8005CBD8 has a register that only shows there.)
    let many = frames(match goes {
        Some(_) => 160,
        None if name.starts_with("race") && name != "race_finish" => 20,
        None => 400,
    });
    // (The menu itself: what func_8004A880 is given.)
    let menu = Rc::new(Cell::new(0u64));
    let frame_of_menu = oracle::recomp::FUNCTIONS.iter().position(|f| f.0 == "func_8004A880").unwrap();
    play(
        many,
        |k, step, arg| {
            let (c, rust) = &mut *states.borrow_mut();
            if let Some(Goes { page, cup }) = goes.filter(|_| k == 10 && step == "func_80008548") {
                assert_ne!(menu.get(), 0, "{name}: no menu");
                for (s, f) in [(&mut *c, oracle::recomp::by_name("func_800469B4").unwrap()), (&mut *rust, game::PORTED.iter().find(|p| p.name == "func_800469B4").unwrap().func)] {
                    s.rdram.mem().write_u8(menu.get() as u32 + 0x6C, cup);
                    (s.ctx.gpr[SP], s.ctx.gpr[A0], s.ctx.gpr[A1]) = (LOOP_SP as i32 as i64 as u64, menu.get(), u64::from(page));
                    s.run(f);
                }
                let diffs = diff_states(c, rust);
                assert!(diffs.is_empty(), "{name}, to page {page}: {}", diffs.iter().take(12).map(|d| format!("\n  {d}")).collect::<String>());
            }
            machine.devices.borrow_mut().pad_says(pad(name, k));
            for s in [&mut *c, &mut *rust] {
                (s.ctx.gpr[SP], s.ctx.gpr[A0]) = (LOOP_SP as i32 as i64 as u64, arg);
            }
            let f = oracle::recomp::by_name(step).unwrap();
            c.run(f);
            let (ports, ran, which_ran, menu) = (Rc::clone(&ports), Rc::clone(&ran), Rc::clone(&which_ran), Rc::clone(&menu));
            let hook = move |which: usize, rdram: *mut u8, ctx: *mut RecompContext| {
                which_ran.borrow_mut()[which] = true;
                if which == frame_of_menu {
                    // SAFETY: the call's own context.
                    menu.set(unsafe { (*ctx).gpr[A0] });
                }
                let [port, original] = ran.get();
                ran.set(if ports[which].is_some() { [port + 1, original] } else { [port, original + 1] });
                // SAFETY: the call as it was.
                unsafe { ports[which].unwrap_or(entries::original(which))(rdram, ctx) };
            };
            entries::with_hook(hook, || rust.run(f));
            let diffs = diff_states(c, rust);
            assert!(diffs.is_empty(), "{name}, frame {k}, {step}: {}", diffs.iter().take(12).map(|d| format!("\n  {d}")).collect::<String>());
            machine.count.set(machine.count.get().wrapping_add(LOOK * looks(c)));
            c.ctx.gpr[V0]
        },
        |_, _| {
            machine.count.set(machine.count.get().wrapping_add(COUNTS / 60));
            let (c, rust) = &mut *states.borrow_mut();
            (goes_on(c), goes_on(rust));
        },
    );
    let [port, original] = ran.get();
    let which: Vec<_> = oracle::recomp::FUNCTIONS.iter().zip(&*which_ran.borrow()).filter(|(_, ran)| **ran).map(|(f, _)| f.0).collect();
    println!("{name}{}: {many} frames the same; {port} calls of {} ports, {original} of C", goes.map_or(String::new(), |g| format!(", page {} ({})", g.page, g.cup)), which.len());
    listed(&goes.map_or(format!("{name}.together"), |g| format!("{name}.page{}.{}.together", g.page, g.cup)), &which);
}

macro_rules! moments {
    ($($name:ident $calls:ident $frames:ident),*) => {$(
        #[test]
        fn $calls() {
            calls(stringify!($name));
        }

        #[test]
        fn $frames() {
            together(stringify!($name), None);
        }
    )*};
}

moments!(
    title calls_title frames_title,
    menu_pod_select calls_menu_pod_select frames_menu_pod_select,
    race_start calls_race_start frames_race_start,
    race_mid calls_race_mid frames_race_mid,
    race_crash calls_race_crash frames_race_crash,
    race_boost calls_race_boost frames_race_boost,
    race_finish calls_race_finish frames_race_finish
);

/// From the choice of a pod to each page of the menus in turn. `SNAPSHOT_PAGE` for one of them alone.
fn pages(these: std::ops::Range<u32>) {
    let only = std::env::var("SNAPSHOT_PAGE").ok().map(|n| n.parse::<u32>().unwrap());
    for page in these.filter(|&p| only.is_none_or(|n| n == p)) {
        for cup in [0, 1] {
            together("menu_pod_select", Some(Goes { page, cup }));
        }
    }
}

#[test]
fn frames_pages_0() {
    pages(0..5);
}

#[test]
fn frames_pages_5() {
    pages(5..10);
}

#[test]
fn frames_pages_10() {
    pages(10..15);
}

#[test]
fn frames_pages_15() {
    pages(15..20);
}
