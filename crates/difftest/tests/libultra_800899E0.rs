//! Pure libultra at 0x800899E0..0x8008CAC0 (game::libultra): the
//! controller PIF RAM helpers (`__osContGetInitData`, `__osPackRequestData`,
//! `__osPackReadData`, by shape), the Controller Pak's page release
//! (`__osPfsReleasePages`, by shape), an epilogue on its own, `memcpy`,
//! `strlen`, `strchr` and `__osDequeueThread`. Recompiled C vs Rust; the
//! models follow each function's loads and stores in order on a copy of the
//! state (so aliasing placements come out right), and whole RDRAM is
//! compared.

// Tests are named after the functions (func_800899E0), capitals included.
#![allow(non_snake_case)]

use difftest::{compare, State};
use game::libultra;
use game::recomp::{reg::*, RecompFn};
use proptest::prelude::*;

fn run(name: &str, port: RecompFn, s: &State) -> Result<State, TestCaseError> {
    compare(name, port, s).map_err(|d| TestCaseError::fail(d.to_string()))
}

fn word(s: &State, a: u32) -> u32 {
    s.rdram.as_words()[((a - 0x8000_0000) / 4) as usize]
}

fn sext(v: u32) -> u64 {
    v as i32 as i64 as u64
}

const SP_AT: u32 = 0x803F_0000;

fn state(seed: u64) -> State {
    let mut s = State::new();
    s.randomise_registers(seed);
    s.ctx.gpr[SP] = sext(SP_AT);
    s
}

fn same_memory(after: &State, want: &State) -> Result<(), TestCaseError> {
    let (a, w) = (after.rdram.as_words(), want.rdram.as_words());
    if a == w {
        return Ok(());
    }
    if let Some(i) = (0..a.len()).find(|&i| a[i] != w[i]) {
        return Err(TestCaseError::fail(format!("word {:#010X}: {:#010X}, model {:#010X}", 0x8000_0000 + 4 * i as u32, a[i], w[i])));
    }
    Ok(())
}

// ---- the PIF RAM helpers ----

/// `__osContPifRam` (15 words of records, then the status word) and
/// `__osMaxControllers` (a byte), the addresses the code uses.
const PIF: u32 = 0x8014_9C70;
const STATUS: u32 = 0x8014_9CAC;
const COUNT: u32 = 0x8014_9CB1;

/// Counts: the usual 0..4, past the 15 words (8 and beyond run over the
/// status word and the count byte), any byte.
fn count() -> BoxedStrategy<u8> {
    prop_oneof![3 => 0u8..=4, 2 => 5u8..=10, 1 => any::<u8>()].boxed()
}

/// The PIF RAM area (and 2 KB past it, records up to a count of 255)
/// random, the count written, and the `rxsize` bytes of the first 16
/// records from `rx`.
fn put_pif(s: &mut State, seed: u64, n: u8, rx: &[u8]) {
    s.randomise_memory(seed ^ 0x51F, PIF, 0x800);
    let mut m = s.rdram.mem();
    for (i, &r) in rx.iter().enumerate() {
        m.write_u8(PIF + 8 * i as u32 + 2, r);
    }
    m.write_u8(COUNT, n);
}

fn rx() -> BoxedStrategy<Vec<u8>> {
    prop::collection::vec(
        prop_oneof![
            (0u8..0x40, prop_oneof![Just(0u8), Just(0x40), Just(0x80), Just(0xC0)]).prop_map(|(lo, hi)| lo | hi),
            any::<u8>()
        ],
        16,
    )
    .boxed()
}

/// `func_800899E0`'s loads and stores in order, on a copy.
fn get_init_model(s: &State, pattern: u32, data: u32) -> State {
    let mut w = s.clone();
    let sp = SP_AT - 0x18;
    let mut m = w.rdram.mem();
    let n0 = m.read_u8(COUNT);
    m.write_u8(sp + 7, 0);
    m.write_u32(sp + 0x14, PIF);
    m.write_u32(sp + 8, 0);
    if n0 > 0 {
        let (mut i, mut ptr, mut d) = (0u32, PIF, data);
        loop {
            let (w0, w1) = (m.read_u32(ptr), m.read_u32(ptr + 4));
            m.write_u32(sp + 0xC, w0);
            m.write_u32(sp + 0x10, w1);
            let errno = (m.read_u8(sp + 0xE) & 0xC0) >> 4;
            m.write_u8(d + 3, errno);
            if m.read_u8(d + 3) == 0 {
                let ty = u16::from(m.read_u8(sp + 0x11)) << 8 | u16::from(m.read_u8(sp + 0x10));
                m.write_u16(d, ty);
                let st = m.read_u8(sp + 0x12);
                m.write_u8(d + 2, st);
                let bits = m.read_u8(sp + 7) | (1u32 << (i & 31)) as u8;
                m.write_u8(sp + 7, bits);
            }
            i += 1;
            let n = m.read_u8(COUNT);
            m.write_u32(sp + 0x14, ptr + 8);
            m.write_u32(sp + 8, i);
            ptr += 8;
            d += 4;
            if (i as i32) >= i32::from(n) {
                break;
            }
        }
    }
    let bits = m.read_u8(sp + 7);
    m.write_u8(pattern, bits);
    drop(m);
    w
}

/// Where `data` goes: apart; over the records still to be read (the copy
/// sees the stores); with its errno byte on the count byte.
fn data_at() -> BoxedStrategy<u32> {
    prop_oneof![
        2 => (0u32..8).prop_map(|k| 0x8030_0000 + 2 * k),
        1 => (0u32..24).prop_map(|k| PIF + 2 * k),
        1 => Just(COUNT - 3),
    ]
    .boxed()
}

/// `func_80089AB0` / `func_80089CC0`: clear, status 1, then the record
/// (read from the frame where the function built it) per controller, the
/// count re-read after each, and 0xFE after the last. Returns the records
/// written and the end pointer.
fn pack_model(w: &mut State, rec_at: u32) -> (u32, u32) {
    let mut m = w.rdram.mem();
    let n0 = m.read_u8(COUNT);
    for i in 0..15 {
        m.write_u32(PIF + 4 * i, 0);
    }
    m.write_u32(STATUS, 1);
    let (r0, r1) = (m.read_u32(rec_at), m.read_u32(rec_at + 4));
    let mut ptr = PIF;
    let mut i = 0i32;
    if n0 > 0 {
        loop {
            m.write_u32(ptr, r0);
            m.write_u32(ptr + 4, r1);
            ptr += 8;
            i += 1;
            if i >= i32::from(m.read_u8(COUNT)) {
                break;
            }
        }
    }
    m.write_u8(ptr, 0xFE);
    (i as u32, ptr)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    #[test]
    fn func_800899E0(seed: u64, n in count(), r in rx(), data in data_at(), pat in 0u32..16) {
        let mut s = state(seed);
        put_pif(&mut s, seed, n, &r);
        s.randomise_memory(seed ^ 0xDA7A, 0x8030_0000, 0x1000);
        let pattern = 0x8031_0000 + pat;
        (s.ctx.gpr[A0], s.ctx.gpr[A1]) = (sext(pattern), sext(data));
        let want = get_init_model(&s, pattern, data);
        let after = run("func_800899E0", libultra::func_800899E0, &s)?;
        same_memory(&after, &want)?;
    }

    /// `cmd` with any high bits (`andi`), counts past the status word.
    #[test]
    fn func_80089AB0(seed: u64, n in count(), cmd: u64) {
        let mut s = state(seed);
        put_pif(&mut s, seed, n, &[]);
        s.ctx.gpr[A0] = cmd;
        let mut w = s.clone();
        let sp = SP_AT - 0x10;
        {
            let mut m = w.rdram.mem();
            for (k, b) in [0xFF, 1, 3, cmd as u8, 0xFF, 0xFF, 0xFF, 0xFF].into_iter().enumerate() {
                m.write_u8(sp + 4 + k as u32, b);
            }
        }
        let (k, ptr) = pack_model(&mut w, sp + 4);
        // The frame's index (15 after the clearing loop, then reset) and
        // pointer as the copy loop leaves them.
        let mut m = w.rdram.mem();
        m.write_u32(sp, k);
        m.write_u32(sp + 0xC, ptr);
        drop(m);
        let after = run("func_80089AB0", libultra::func_80089AB0, &s)?;
        same_memory(&after, &w)?;
    }

    #[test]
    fn func_80089CC0(seed: u64, n in count()) {
        let mut s = state(seed);
        put_pif(&mut s, seed, n, &[]);
        let mut w = s.clone();
        let sp = SP_AT - 0x18;
        {
            let mut m = w.rdram.mem();
            for (k, b) in [0xFF, 1, 4, 1, 0xFF, 0xFF, 0xFF, 0xFF].into_iter().enumerate() {
                m.write_u8(sp + 0xC + k as u32, b);
            }
        }
        pack_model(&mut w, sp + 0xC);
        let after = run("func_80089CC0", libultra::func_80089CC0, &s)?;
        same_memory(&after, &w)?;
    }
}

// ---- func_8008A5F8: releasing a Controller Pak page chain ----

const INODE: u32 = 0x8032_1000;
const FINAL: u32 = 0x8032_2000;

/// The walk in order on `w`, at most `limit` steps; `None` if it does not
/// end by then (outside the domain).
fn release_model(w: &mut State, pfs: u32, inode: u32, a2: u64, a3: u64, limit: usize) -> Option<()> {
    let sp = SP_AT - 0x10;
    let mut m = w.rdram.mem();
    let bank = (a3 & 0xFF) as u8;
    m.write_u32(sp + 0x18, a2 as u32);
    m.write_u32(sp + 0x1C, a3 as u32);
    m.write_u16(sp + 0xC, (u16::from(bank) << 8) + (a2 & 0xFF) as u16);
    let mut steps = 0;
    loop {
        let next = m.read_u16(sp + 0xC);
        m.write_u16(sp + 8, next);
        let p = u32::from(m.read_u8(sp + 0xD));
        let v = m.read_u16(inode + 2 * p);
        m.write_u16(sp + 0xC, v);
        let pp = u32::from(m.read_u8(sp + 9));
        m.write_u16(inode + 2 * pp, 3);
        let start = m.read_u32(pfs + 0x60) as i32;
        let (nx, nb) = (m.read_u16(sp + 0xC), m.read_u8(sp + 0xC));
        if i32::from(nx) < start || nb != bank {
            break;
        }
        steps += 1;
        if steps > limit {
            return None;
        }
    }
    let fin = m.read_u32(sp + 0x20);
    let v = m.read_u16(sp + 0xC);
    m.write_u16(fin, v);
    Some(())
}

#[derive(Clone, Debug)]
struct Pages {
    /// Each entry's bank byte: the walk's bank (`true`), or the other byte.
    banks: Vec<(bool, u8)>,
    pages: Vec<u8>,
}

fn pages() -> BoxedStrategy<Pages> {
    (
        prop::collection::vec((prop::bool::weighted(0.8), any::<u8>()), 256),
        prop::collection::vec(prop_oneof![3 => 0u8..16, 1 => any::<u8>()], 256),
    )
        .prop_map(|(banks, pages)| Pages { banks, pages })
        .boxed()
}

/// How `inode_start_page` is chosen: small, any, past 0xFFFF, negative, or
/// (modes 1, 2) equal to the first unit read or one above it (the `<`
/// boundary).
fn start_mode() -> BoxedStrategy<(u8, i32)> {
    prop_oneof![
        3 => (Just(0u8), 0i32..12),
        1 => (Just(0u8), any::<i32>()),
        1 => (Just(0u8), Just(0x1_0000)),
        1 => (Just(0u8), i32::MIN..0),
        2 => (Just(1u8), Just(0)),
        2 => (Just(2u8), Just(0)),
    ]
    .boxed()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// Banks 0 (pages compared alone) and others; `pfs + 0x60` apart or
    /// inside the inode table (a released page can change it); `page` and
    /// `bank` with any high bits.
    #[test]
    fn func_8008A5F8(seed: u64, pg in pages(), (mode, st) in start_mode(), bank in prop_oneof![Just(0u8), 1u8..3, any::<u8>()],
                     page in prop_oneof![0u8..16, any::<u8>()], hi2: u64, hi3: u64, inside in prop::option::weighted(0.2, (0u32..128).prop_map(|k| 2 * k)), fin in 0u32..8) {
        let mut s = state(seed);
        let pfs = match inside {
            Some(j) => INODE + 2 * j - 0x60,
            None => 0x8032_0000,
        };
        {
            let mut m = s.rdram.mem();
            for k in 0..256u32 {
                let (same, other) = pg.banks[k as usize];
                let b = if same { bank } else { other };
                m.write_u16(INODE + 2 * k, u16::from(b) << 8 | u16::from(pg.pages[k as usize]));
            }
            let first = i32::from(m.read_u16(INODE + 2 * u32::from(page)));
            let start = match mode {
                1 => first,
                2 => first + 1,
                _ => st,
            };
            if inside.is_none() || mode != 0 {
                m.write_u32(pfs + 0x60, start as u32);
            }
            m.write_u32(SP_AT + 0x10, FINAL + 2 * fin);
        }
        let a2 = hi2 & !0xFF | u64::from(page);
        let a3 = hi3 & !0xFF | u64::from(bank);
        (s.ctx.gpr[A0], s.ctx.gpr[A1], s.ctx.gpr[A2], s.ctx.gpr[A3]) = (sext(pfs), sext(INODE), a2, a3);
        let mut w = s.clone();
        prop_assume!(release_model(&mut w, pfs, INODE, a2, a3, 4096).is_some());
        let after = run("func_8008A5F8", libultra::func_8008A5F8, &s)?;
        same_memory(&after, &w)?;
        prop_assert_eq!(after.ctx.gpr[V0], 0);
    }
}

// ---- func_8008BD90: the epilogue ----

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    #[test]
    fn func_8008BD90(seed: u64, at in 0u32..64) {
        let mut s = state(seed);
        let sp = 0x8034_0000 + 8 * at;
        s.randomise_memory(seed ^ 0xF4A3, 0x8034_0000, 0x400);
        s.ctx.gpr[SP] = sext(sp);
        let after = run("func_8008BD90", libultra::func_8008BD90, &s)?;
        same_memory(&after, &s)?;
        prop_assert_eq!(after.ctx.gpr[RA], sext(word(&s, sp + 0x34)));
        for (k, r) in [S0, S1, S2, S3, S4, S5, S6, S7].into_iter().enumerate() {
            prop_assert_eq!(after.ctx.gpr[r], sext(word(&s, sp + 0x14 + 4 * k as u32)));
        }
        prop_assert_eq!(after.ctx.gpr[SP], sext(sp + 0x50));
    }
}

// ---- memcpy, strlen, strchr ----

const BUF: u32 = 0x8035_0000;

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// Overlaps either way (a destination above the source repeats a
    /// pattern), lengths 0 to 0x100.
    #[test]
    fn func_8008C2F0(seed: u64, d in 0u32..0x100, sr in 0u32..0x100, n in prop_oneof![Just(0u32), 1u32..8, 0u32..0x100]) {
        let mut s = state(seed);
        s.randomise_memory(seed ^ 0xC0B1, BUF, 0x400);
        let (dst, src) = (BUF + d, BUF + sr);
        (s.ctx.gpr[A0], s.ctx.gpr[A1], s.ctx.gpr[A2]) = (sext(dst), sext(src), u64::from(n));
        let mut w = s.clone();
        {
            let mut m = w.rdram.mem();
            for k in 0..n {
                let b = m.read_u8(src + k);
                m.write_u8(dst + k, b);
            }
        }
        let after = run("func_8008C2F0", libultra::func_8008C2F0, &s)?;
        same_memory(&after, &w)?;
        prop_assert_eq!(after.ctx.gpr[V0], sext(dst));
    }

    /// Empty strings, short ones, long ones.
    #[test]
    fn func_8008C31C(seed: u64, off in 0u32..8, bytes in prop_oneof![Just(vec![]), prop::collection::vec(1u8..=255, 1..4), prop::collection::vec(1u8..=255, 0..300)]) {
        let mut s = state(seed);
        {
            let mut m = s.rdram.mem();
            m.write_bytes(BUF + off, &bytes);
            m.write_u8(BUF + off + bytes.len() as u32, 0);
        }
        s.ctx.gpr[A0] = sext(BUF + off);
        let after = run("func_8008C31C", libultra::func_8008C31C, &s)?;
        same_memory(&after, &s)?;
        prop_assert_eq!(after.ctx.gpr[V0], bytes.len() as u64);
    }

    /// Small alphabets so `c` is often there (first byte too), `c = 0`
    /// (the terminator), `a1` with any high bits.
    #[test]
    fn func_8008C344(seed: u64, off in 0u32..8, bytes in prop::collection::vec(prop_oneof![3 => 1u8..4, 1 => 1u8..=255], 0..40),
                     c in prop_oneof![1u8..4, Just(0u8), any::<u8>()], hi: u64) {
        let mut s = state(seed);
        let at = BUF + off;
        {
            let mut m = s.rdram.mem();
            m.write_bytes(at, &bytes);
            m.write_u8(at + bytes.len() as u32, 0);
        }
        (s.ctx.gpr[A0], s.ctx.gpr[A1]) = (sext(at), hi & !0xFF | u64::from(c));
        let want = if c == 0 {
            sext(at + bytes.len() as u32)
        } else {
            bytes.iter().position(|&b| b == c).map_or(0, |k| sext(at + k as u32))
        };
        let after = run("func_8008C344", libultra::func_8008C344, &s)?;
        same_memory(&after, &s)?;
        prop_assert_eq!(after.ctx.gpr[V0], want);
    }
}

// ---- __osDequeueThread ----

const QUEUE: u32 = 0x8036_0000;
const THREADS: u32 = 0x8036_1000;

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// Lists of up to eight threads in any order; `t` on the list (first,
    /// middle, last), off it, 0, or a node address with a non-canonical
    /// high half (a whole-register compare never matches).
    #[test]
    fn func_8008CAC0(seed: u64, order in Just((0u32..8).collect::<Vec<u32>>()).prop_shuffle(), len in 0usize..=8,
                     pick in 0u32..8, kind in 0u8..4, hi in 1u32..) {
        let mut s = state(seed);
        let list: Vec<u32> = order[..len].iter().map(|&k| THREADS + 0x40 * k).collect();
        {
            let mut m = s.rdram.mem();
            m.write_u32(QUEUE, list.first().copied().unwrap_or(0));
            for (i, &n) in list.iter().enumerate() {
                m.write_u32(n, list.get(i + 1).copied().unwrap_or(0));
            }
        }
        let node = THREADS + 0x40 * pick;
        let t = match kind {
            0 | 1 => sext(node),
            2 => 0,
            _ => u64::from(hi) << 32 | u64::from(node),
        };
        (s.ctx.gpr[A0], s.ctx.gpr[A1]) = (sext(QUEUE), t);
        let mut w = s.clone();
        {
            let mut m = w.rdram.mem();
            let mut pred = QUEUE;
            let mut succ = m.read_u32(pred);
            while succ != 0 {
                if sext(succ) == t {
                    let v = m.read_u32(succ);
                    m.write_u32(pred, v);
                    break;
                }
                pred = succ;
                succ = m.read_u32(pred);
            }
        }
        let after = run("func_8008CAC0", libultra::func_8008CAC0, &s)?;
        same_memory(&after, &w)?;
    }
}
