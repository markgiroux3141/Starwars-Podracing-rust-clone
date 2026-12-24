//! The game from the console's start, on the runtime (NOTES.md, "The runtime"): once with the recompiled C, once with the
//! ports, all of RDRAM compared at the start of every picture.
//!
//! What is the same code in both runs: the runtime itself, and the functions on device registers (`game::os`), whose C can't run
//! here, as the registers lie beyond RDRAM; `hw_doubles.rs` and `boot_functions.rs` check those.

use std::collections::{BTreeSet, HashMap};
use std::rc::Rc;
use std::sync::{Arc, Mutex, OnceLock};

use difftest::rom::baserom;
use difftest::{Rng, GPR_NAMES};
use game::recomp::{RecompContext, RecompFn};
use n64mem::Mem;
use oracle::{entries, machine};
use runtime::{hooks, Code, Machine, Pad, Setup, Tasks};

/// These have C that keeps to RDRAM, compiled as probes since tests put doubles in their place.
const PROBES: [&str; 7] = ["func_80011CDC", "func_80011D60", "func_80087E80", "func_8008B580", "func_8008BC30", "func_8008C7B0", "func_8008C930"];

/// The functions that aren't compiled into the oracle, by name: C if there is some that can run, or ports.
fn others(ports: bool) -> &'static HashMap<&'static str, RecompFn> {
    static BOTH: [OnceLock<HashMap<&'static str, RecompFn>>; 2] = [OnceLock::new(), OnceLock::new()];
    BOTH[usize::from(ports)].get_or_init(|| {
        let mut all: HashMap<&'static str, RecompFn> = game::os::PORTED.iter().map(|p| (p.name, p.func)).collect();
        if !ports {
            for name in PROBES {
                all.insert(name, oracle::probes::by_name(name).unwrap());
            }
        }
        all.insert("func_8008C550", hooks::count);
        all.insert("func_80097980", hooks::set_compare);
        all.insert("func_8008D284", hooks::dispatch);
        all
    })
}

/// The functions the ports' runs called, for `BOOT_LIST=file`.
static RAN: Mutex<BTreeSet<&'static str>> = Mutex::new(BTreeSet::new());

/// Whether the list is wanted (it takes time).
fn listed() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("BOOT_LIST").is_some())
}

fn ran(name: &'static str) {
    RAN.lock().unwrap().insert(name);
}

/// The runtime behind the oracle's symbols.
struct OnRuntime {
    ports: bool,
    others: &'static HashMap<&'static str, RecompFn>,
}

impl machine::Machine for OnRuntime {
    fn read(&self, a: u32) -> u32 {
        hooks::io_read(a)
    }
    fn write(&self, _m: &mut Mem, a: u32, v: u32) {
        hooks::io_write(a, v);
    }
    fn status_written(&self, ctx: *mut RecompContext) {
        // SAFETY: the running function's context.
        unsafe { hooks::status_written(ctx) };
    }
    fn pause(&self, _rdram: *mut u8) {
        hooks::pause()
    }
    fn function(&self, name: &str) -> Option<RecompFn> {
        let (name, f) = self.others.get_key_value(name)?;
        if self.ports && listed() {
            ran(name);
        }
        Some(*f)
    }
}

/// The game's function at an address, as a call to its symbol finds it.
fn function(vram: u32) -> Option<RecompFn> {
    let name = if vram == 0x8000_0400 { "recomp_entrypoint".to_string() } else { format!("func_{vram:08X}") };
    if vram == 0x8000_0400 {
        // (It isn't compiled in, and has no import to go by.)
        return Some(game::boot::recomp_entrypoint);
    }
    // SAFETY: the oracle's table has every function; the pointer is one of its entries or stubs.
    let f = unsafe { oracle::runtime::get_function(vram as i32) };
    assert!(!f.is_null(), "{name}");
    // SAFETY: as above.
    Some(unsafe { std::mem::transmute::<*const u8, RecompFn>(f) })
}

/// The ports in the order of the oracle's functions.
fn ports() -> &'static [RecompFn] {
    static ALL: OnceLock<Vec<RecompFn>> = OnceLock::new();
    ALL.get_or_init(|| {
        let by_name: HashMap<&str, RecompFn> = game::PORTED.iter().map(|p| (p.name, p.func)).collect();
        oracle::recomp::FUNCTIONS.iter().map(|(n, _)| by_name[n]).collect()
    })
}

fn console(with_ports: bool) -> Arc<Machine> {
    let around = move |run: &mut dyn FnMut()| {
        machine::with(Rc::new(OnRuntime { ports: with_ports, others: others(with_ports) }), || {
            if with_ports {
                let hook = |which: usize, rdram, ctx| {
                    if listed() {
                        ran(oracle::recomp::FUNCTIONS[which].0);
                    }
                    // SAFETY: the arguments of the call.
                    unsafe { ports()[which](rdram, ctx) }
                };
                entries::with_hook(hook, run);
            } else {
                run();
            }
        });
    };
    static ROM: OnceLock<Arc<[u8]>> = OnceLock::new();
    let rom = Arc::clone(ROM.get_or_init(|| baserom().into()));
    Machine::new(Setup { rom, eeprom: vec![0xFF; 0x200] }, Code { function, around: Arc::new(around) })
}

/// Which thread's record, stack or register an address is, for a report.
fn place(words: &[u32], a: u32) -> String {
    let word = |a: u32| words[(a as usize - 0x8000_0000) / 4];
    let mut t = word(0x800A_7BBC);
    while (0x8000_0000..0x8080_0000).contains(&t) && t != 0x800A_7BB0 {
        if (t..t + 0x1B0).contains(&a) {
            let r = (a - t) / 8;
            let register = match r {
                4..=16 => GPR_NAMES[r as usize - 3],
                _ => "",
            };
            return format!("thread {} +{:#x} {register}", word(t + 0x14), a - t);
        }
        t = word(t + 0xC);
    }
    String::new()
}

/// Runs both for `pictures`, the buttons pressed at each picture as `pads` says, and compares after each.
fn compare_from_the_start(pictures: u64, pads: fn(u64) -> Pad, page: impl Fn(u32, u64)) -> [Tasks; 2] {
    let both = [console(false), console(true)];
    for k in 0..pictures {
        std::thread::scope(|s| {
            let runs = both.each_ref().map(|c| {
                s.spawn(move || {
                    c.look(|_, d| d.pif.pads[0] = Some(pads(k)));
                    c.run(1)
                })
            });
            let [c, r] = runs.map(|r| r.join().unwrap());
            assert_eq!((&c, &r), (&Ok(()), &Ok(())), "picture {k}");
        });
        both[0].look(|c, cd| {
            both[1].look(|r, rd| {
                let (cw, rw) = (c.as_words(), r.as_words());
                if cw != rw {
                    let differ: Vec<usize> = (0..cw.len()).filter(|&i| cw[i] != rw[i]).collect();
                    let lines: Vec<String> = differ
                        .iter()
                        .take(40)
                        .map(|&i| {
                            let a = 0x8000_0000 + 4 * i as u32;
                            format!("[{a:#010x}] C {:#010x} Rust {:#010x} {}", cw[i], rw[i], place(cw, a))
                        })
                        .collect();
                    panic!("picture {k}: {} words differ\n{}", differ.len(), lines.join("\n"));
                }
                assert_eq!((cd.now, cd.tasks), (rd.now, rd.tasks), "picture {k}: the time, what was drawn and played");
                page(cw[(PAGE as usize - 0x8000_0000) / 4], k);
            })
        });
    }
    eprintln!("{pictures} pictures, memory {:016x}", both[1].sum());
    if let Some(file) = std::env::var_os("BOOT_LIST") {
        std::fs::write(file, RAN.lock().unwrap().iter().fold(String::new(), |s, n| s + n + "\n")).unwrap();
    }
    both.map(|m| m.look(|_, d| d.tasks))
}

/// How many pictures: more by `BOOT_PICTURES=n`.
fn pictures(usual: u64) -> u64 {
    std::env::var("BOOT_PICTURES").map_or(usual, |n| n.parse().expect("BOOT_PICTURES is a number"))
}

/// The page of the menus there is (`func_800469B4`): 0xE the introduction, 1 the title.
const PAGE: u32 = 0x8011_8EF8;

/// Nobody touches the controller: the first pages, the introduction, the title.
#[test]
fn to_the_title() {
    let [tasks, _] = compare_from_the_start(pictures(1900), |_| Pad::default(), |page, k| assert!(k < 1880 || page == 1, "page {page:#x} at picture {k}"));
    assert!(tasks.drawings > 700 && tasks.sounds > 500, "{tasks:?}");
}

/// One button after another, half of them A, each for four pictures of twelve: past the introduction, through the menus.
#[test]
fn with_buttons() {
    fn pads(k: u64) -> Pad {
        const BUTTONS: [u16; 8] = [0x8000, 0x1000, 0x8000, 0x0400, 0x8000, 0x0100, 0x8000, 0x0800];
        let mut r = Rng::new(k / 12);
        let button = BUTTONS[(r.next_u32() % 8) as usize];
        Pad { buttons: if k > 300 && k % 12 < 4 { button } else { 0 }, across: 0, up: 0 }
    }
    let pages = std::cell::RefCell::new(std::collections::BTreeSet::new());
    compare_from_the_start(pictures(1900), pads, |page, _| {
        pages.borrow_mut().insert(page);
    });
    eprintln!("pages {:x?}", pages.borrow());
    assert!(pages.borrow().len() > 3, "pages {:x?}", pages.borrow());
}

/// The start-up up to the introduction, drawn and not: the game doesn't notice.
#[test]
fn the_game_goes_on_as_before() {
    let run = |drawn: bool| {
        let machine = console(true);
        if drawn {
            let mut p = gfx::Painter::default();
            machine.look(|_, d| {
                d.painter = Some(Box::new(move |words, list| {
                    p.draw(words, list);
                }))
            });
        }
        machine.run(900).unwrap();
        machine.look(|r, _| r.as_words().to_vec())
    };
    let (without, with) = (run(false), run(true));
    assert!(without != with, "nothing was drawn");
    // The depths, and the three pictures (640 by 480, 16 bits).
    const PICTURES: [u32; 4] = [0x14_D800, 0x63_B800, 0x6D_2C00, 0x76_A000];
    for (k, (a, b)) in without.iter().zip(&with).enumerate() {
        let at = 4 * k as u32;
        assert!(a == b || PICTURES.iter().any(|p| (*p..p + 0x9_6000).contains(&at)), "{at:#x}: {a:#x}, and drawn {b:#x}");
    }
}
