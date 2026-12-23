//! Depth 1, game::misc: an animation's step (func_80006848) and its blend to another
//! time (func_80006790), which call each other. Recompiled C vs Rust, each with
//! the other as C (and both as Rust with `--features translated`): registers and
//! whole RDRAM (`compare`), and a model of the clip beside. Then every animation's step
//! and what it moves (func_80006C00).

// Tests are named after the original functions (func_80006848), capitals and all.
#![allow(non_snake_case)]

use difftest::{compare, State};
use game::{imports, misc};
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

fn wr(s: &mut State, a: u32, v: u32) {
    s.rdram.mem().write_u32(a, v);
}

fn wf(s: &mut State, a: u32, v: f32) {
    wr(s, a, v.to_bits());
}

fn rf(s: &State, a: u32) -> f32 {
    f32::from_bits(word(s, a))
}

const SP_AT: u32 = 0x803F_0000;
const CLIP: u32 = 0x8030_0000;
const KEYS: u32 = 0x8030_1000;
const DT: u32 = 0x8012_0BF0;
/// The game's speed.
const GAME: u32 = 0x8009_A2A4;

const HELD: u32 = 1 << 24;
const COMES_ROUND: u32 = 1 << 25;
const COMES_ONCE: u32 = 1 << 26;
const BLENDS: u32 = 1 << 29;
const MOVED: u32 = 1 << 30;
const ROUND: u32 = 0x10;
const SOFT: u32 = 0x40;

#[derive(Clone, Debug)]
struct Clip {
    seed: u64,
    flags: u32,
    /// The keys' times.
    keys: Vec<f32>,
    /// The key it is at.
    at: u32,
    /// The range within the whole, as parts of it; the time, one of its place there
    /// or any.
    range: [f32; 2],
    whole: f32,
    time: f32,
    speed: f32,
    game: f32,
    dt: f64,
    /// The blend: its length to come, that now, how much of it is done.
    blend: [f32; 3],
    /// The bounds the frame's stack held.
    stack: [f32; 3],
}

fn clip() -> BoxedStrategy<Clip> {
    let bit = |b: u32, p: f64| prop::bool::weighted(p).prop_map(move |on| if on { b } else { 0 });
    let flags = (prop_oneof![9 => any::<u32>(), 1 => Just(0u32)], bit(HELD, 0.1), bit(COMES_ROUND, 0.25), bit(COMES_ONCE, 0.25), bit(BLENDS, 0.3), bit(ROUND, 0.6), bit(SOFT, 0.4))
        .prop_map(|(x, a, b, c, d, e, f)| x & !(HELD | COMES_ROUND | COMES_ONCE | BLENDS | ROUND | SOFT) | a | b | c | d | e | f);
    let near = |x: f32| prop_oneof![1 => Just(x), 1 => (x - 0.1)..(x + 0.1)];
    (
        (any::<u64>(), flags, prop::collection::vec(0.0f32..2.0, 1..12), any::<prop::sample::Index>()),
        (prop::array::uniform2(0.0f32..1.0), prop_oneof![4 => 0.0f32..1.0, 1 => near(0.0), 1 => near(1.0), 1 => prop_oneof![Just(-1.0f32), Just(2.0f32)], 2 => -1.0f32..2.0], prop_oneof![1 => Just(0.0f32), 4 => 0.0f32..4.0, 2 => -4.0f32..0.0], prop_oneof![1 => Just(1.0f32), 1 => 0.1f32..3.0]),
        (prop_oneof![1 => Just(0.0f64), 5 => 0.0f64..0.1], (0.05f32..2.0, 0.05f32..2.0, prop_oneof![3 => 0.0f32..1.0, 1 => 0.95f32..1.1]), (1.0f32..9.0, 0.0f32..5.0, 5.0f32..9.0)),
    )
        .prop_map(|((seed, flags, steps, at), (range, time, speed, game), (dt, blend, stack))| {
            let keys: Vec<f32> = steps.iter().scan(0.0, |t, x| {
                let now = *t;
                *t += x + 0.1;
                Some(now)
            }).chain([steps.iter().map(|x| x + 0.1).sum()]).collect();
            let whole = keys[keys.len() - 1];
            let (a, b) = (range[0].min(range[1]) * whole, range[0].max(range[1]) * whole + 0.05);
            Clip { seed, flags, at: at.index(keys.len() - 1) as u32, keys, range: [a, b], whole, time: a + time * (b - a), speed, game, dt, blend: blend.into(), stack: stack.into() }
        })
        .boxed()
}

fn put_clip(c: &Clip) -> State {
    let mut s = begun(c);
    put_at(&mut s, c, CLIP, KEYS);
    // (Also the frames of the steps further in: a length of next to nothing there would
    // never end.)
    for depth in 0..3 {
        for (k, x) in (0..).zip(c.stack) {
            wf(&mut s, SP_AT - 0x40 * depth - 0x28 + 0x1C + 4 * k, x);
        }
    }
    s.ctx.gpr[A0] = sext(CLIP);
    s
}

fn begun(c: &Clip) -> State {
    let mut s = State::new();
    s.randomise_registers(c.seed);
    s.ctx.gpr[SP] = sext(SP_AT);
    if c.seed & 1 != 0 {
        s.ctx.gpr[RA] ^= 0x5A5A_0000_0000_0000;
    }
    s.randomise_memory(c.seed ^ 0x6849, SP_AT - 0x100, 0x120);
    s.rdram.mem().write_f64(DT, c.dt);
    wf(&mut s, GAME, c.game);
    s
}

/// The clip at `clip`, its keys at `keys`.
fn put_at(s: &mut State, c: &Clip, clip: u32, keys: u32) {
    s.randomise_memory(c.seed ^ 0x6848, clip, 0x200);
    for (k, &t) in (0..).zip(&c.keys) {
        wf(s, keys + 4 * k, t);
    }
    // (Whoever reads past the keys finds a number.)
    wf(s, keys + 4 * c.keys.len() as u32, 1.0e6);
    for (off, x) in [(0xF0, c.range[0]), (0xF4, c.range[1]), (0xF8, c.range[1] - c.range[0]), (0xFC, c.whole), (0x110, c.speed), (0x114, c.time), (0xDC, c.blend[0]), (0xE0, c.blend[1]), (0xE4, c.blend[2])] {
        wf(s, clip + off, x);
    }
    for (off, v) in [(0x100, c.flags), (0x104, c.keys.len() as u32), (0x118, c.at), (0x11C, keys)] {
        wr(s, clip + off, v);
    }
}

/// The key a time falls in: the first and the last take what is outside.
fn key_of(c: &Clip, t: f32) -> u32 {
    (1..c.keys.len() - 1).filter(|&k| c.keys[k] < t).count() as u32
}

/// Whether the steps a step takes in turn come to an end soon: each blend over begins
/// where the last one went too far, further each time for a fast clip in a short range.
fn ends(c: &Clip) -> bool {
    whole_step(c).is_some()
}

/// The step and those taken within it: the flags, the time, and the time the last blend
/// over began from, if one did. None if it doesn't end soon.
fn whole_step(c: &Clip) -> Option<(u32, f32, Option<f32>)> {
    let (mut c, mut last) = (c.clone(), None);
    for _ in 0..3 {
        let (flags, t, blends) = step(&c);
        let Some([from, to]) = blends else { return Some((flags, t, last)) };
        let begun = ((f64::from((t - from).abs()) - c.dt) / f64::from(c.blend[0])) as f32;
        c = Clip { flags: flags | BLENDS, time: to, blend: [c.blend[0], c.blend[0], begun], ..c };
        last = Some(from);
    }
    None
}

/// What a step does: the flags, the time; the ends it blends over between, if it does.
fn step(c: &Clip) -> (u32, f32, Option<[f32; 2]>) {
    let (mut flags, mut t) = (c.flags & !MOVED, c.time);
    let mut done = c.blend[2];
    if flags & HELD != 0 {
        flags &= !HELD;
    } else if flags & BLENDS != 0 {
        flags |= MOVED;
        done = (f64::from(done) + c.dt / f64::from(c.blend[1])) as f32;
        if done >= 1.0 {
            flags &= !BLENDS;
            t += (done - 1.0) * c.blend[1] * c.speed * c.game;
        }
    } else {
        t = (f64::from(t) + c.dt * f64::from(c.speed) * f64::from(c.game)) as f32;
    }
    let [mut low, mut high] = c.range;
    let mut long = high - low;
    let mut left = flags & (COMES_ROUND | COMES_ONCE);
    if left != 0 {
        if low <= t && t <= high {
            flags = if flags & COMES_ROUND != 0 { flags & !COMES_ROUND | ROUND } else { flags & !COMES_ONCE & !ROUND };
            left = flags & COMES_ONCE;
            if left != 0 {
                [long, low, high] = c.stack;
            }
        } else {
            (low, high, long) = (0.0, c.whole, c.whole);
        }
    }
    if !(t < low || high < t) {
        return (flags, t, None);
    }
    if flags & ROUND == 0 {
        t = if high < t { high } else { low };
    } else if flags & SOFT != 0 {
        return (flags, t, Some(if high < t { [high, low] } else { [low, high] }));
    } else if high < t {
        while high < t {
            t -= long;
            flags |= MOVED;
        }
    } else {
        while t < low {
            t += long;
            flags |= MOVED;
        }
    }
    (flags, t, None)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(6144))]

    #[test]
    fn func_80006848(c in clip()) {
        prop_assume!(ends(&c));
        let s = put_clip(&c);
        let after = run("func_80006848", misc::func_80006848, &s)?;
        let (flags, t, from) = whole_step(&c).unwrap();
        let now = |off: u32| word(&after, CLIP + off);
        if let Some(from) = from {
            // Blended over.
            prop_assert_eq!(f32::from_bits(now(0xE0)), c.blend[0]);
            prop_assert_eq!(now(0xEC) as i32, from as i32);
        }
        prop_assert_eq!(now(0x100), flags);
        prop_assert!((f32::from_bits(now(0x114)) - t).abs() < 1.0e-5, "{} {}", f32::from_bits(now(0x114)), t);
        let keys = [key_of(&c, f32::from_bits(now(0x114)).next_down().next_down()), key_of(&c, f32::from_bits(now(0x114)))];
        prop_assert!(keys.contains(&now(0x118)), "{} {:?}", now(0x118), keys);
    }

    #[test]
    fn func_80006790(c in clip(), from in prop_oneof![1 => Just(None), 1 => (-1.0f32..9.0).prop_map(Some)], to in prop_oneof![1 => Just(None), 1 => (-1.0f32..9.0).prop_map(Some)]) {
        let mut s = put_clip(&c);
        let (from, to) = (from.unwrap_or(c.range[1]), to.unwrap_or(c.range[0]));
        (s.ctx.gpr[A1], s.ctx.gpr[A2]) = (sext(from.to_bits()), sext(to.to_bits()));
        for depth in 0..3 {
            for (k, x) in (0..).zip(c.stack) {
                wf(&mut s, SP_AT - 0x18 - 0x40 * depth - 0x28 + 0x1C + 4 * k, x);
            }
        }
        // The step it ends with is that of the clip there.
        let begun = ((f64::from((c.time - from).abs()) - c.dt) / f64::from(c.blend[0])) as f32;
        let then = Clip { flags: c.flags | BLENDS, time: to, blend: [c.blend[0], c.blend[0], begun], ..c.clone() };
        prop_assume!(ends(&then));
        let after = run("func_80006790", misc::func_80006790, &s)?;
        let (flags, t, last) = whole_step(&then).unwrap();
        let from = last.unwrap_or(from);
        let now = |off: u32| word(&after, CLIP + off);
        prop_assert_eq!(f32::from_bits(now(0xE0)), c.blend[0]);
        prop_assert_eq!([now(0xE8), now(0xEC)], [key_of(&c, from), from as i32 as u32]);
        prop_assert_eq!(now(0x100), flags);
        prop_assert!((f32::from_bits(now(0x114)) - t).abs() < 1.0e-5, "{} {} {}", f32::from_bits(now(0x114)), t, begun);
    }
}

// ---- func_80006C00: every animation ----

const MANY: u32 = 0x8009_A2A0;
const ALL: u32 = 0x800A_F4C0;
const PLAYS: u32 = 1 << 28;
const GONE: u32 = 1 << 31;

/// An animation: its clip, the kind of what it moves, that; the key and time it blends from.
#[derive(Clone, Debug)]
struct Moves {
    clip: Clip,
    there: bool,
    kind: u32,
    target: bool,
    from: (prop::sample::Index, i32),
    /// Its values: axes of length 1 and angles for kind 8.
    values: Vec<[f32; 4]>,
    transform: [f32; 12],
    limit: i16,
}

fn moves() -> BoxedStrategy<Moves> {
    let value = (prop::array::uniform3(0.1f32..1.0), prop_oneof![2 => 1.0f32..359.0, 2 => -359.0f32..-1.0, 1 => Just(0.0f32)]);
    (
        (clip(), prop::bool::weighted(0.85), prop_oneof![7 => prop::sample::select(vec![2u32, 8, 9, 10, 11, 12]), 1 => 0u32..16], prop::bool::weighted(0.85)),
        (prop::bool::weighted(0.1), prop::bool::weighted(0.85), any::<prop::sample::Index>(), -1i32..20),
        (prop::collection::vec(value, 14), prop::array::uniform12(0.1f32..5.0), 1i16..60),
    )
        .prop_map(|((mut clip, there, kind, target), (gone, plays, at, from), (values, transform, limit))| {
            clip.flags = clip.flags & !(GONE | PLAYS | 0xF) | kind | if gone { GONE } else { 0 } | if plays { PLAYS } else { 0 };
            if clip.flags & COMES_ROUND != 0 {
                // (Both read the stack: func_80006848's test.)
                clip.flags &= !COMES_ONCE;
            }
            let values = values.into_iter().map(|([x, y, z], angle)| {
                let long = (x * x + y * y + z * z).sqrt();
                [x / long, y / long, z / long, angle]
            }).collect();
            Moves { clip, there, kind, target, from: (at, from), values, transform, limit }
        })
        .boxed()
}

/// Where the animation `k` is, its keys, its values, what it moves.
fn places(k: u32) -> [u32; 4] {
    [0, 0x200, 0x300, 0x400].map(|off| CLIP + 0x800 * k + off)
}

fn put_all(all: &[Moves], many: u32) -> State {
    let mut s = begun(&all[0].clip);
    for (k, a) in (0u32..).zip(all) {
        let [clip, keys, values, node] = places(k);
        put_at(&mut s, &a.clip, clip, keys);
        wr(&mut s, clip + 0xE8, a.from.0.index(a.clip.keys.len() - 1) as u32);
        wr(&mut s, clip + 0xEC, a.from.1 as u32);
        wr(&mut s, clip + 0x120, values);
        wr(&mut s, clip + 0x124, if a.target { node } else { 0 });
        for (i, &x) in (0..).zip(a.values.as_flattened()) {
            // (A place in a picture: within a few of its sizes.)
            wf(&mut s, values + 4 * i, if a.kind == 11 || a.kind == 12 { x * 0.05 } else { x });
        }
        s.randomise_memory(a.clip.seed ^ 0x6C00, node, 0x100);
        if a.kind == 2 {
            // Two words to set, by a list.
            for (i, v) in [(0, node + 0x40), (1, node + 0x80), (2, 0)] {
                wr(&mut s, node + 4 * i, v);
            }
        } else {
            for (i, &x) in (0..).zip(&a.transform) {
                wf(&mut s, node + 0x1C + 4 * i, x);
            }
            wr(&mut s, node + 8, node + 0x80);
            wr(&mut s, node + 0x84, (a.limit as u32) << 16 | a.limit as u32);
        }
        wr(&mut s, ALL + 4 * k, if a.there { clip } else { 0 });
    }
    wr(&mut s, MANY, many);
    s
}

/// Whether the animation `k` can be blended: two turns nearly but not quite the same have
/// a sine of 0 by the game's table between them, and are blended by 0 / 0
/// (func_800827E0's domain).
fn turns(s: &State, a: &Moves, k: u32) -> bool {
    if a.kind != 8 || !a.there || a.clip.flags & (GONE | PLAYS) != PLAYS {
        return true;
    }
    let clip = places(k)[0];
    let mut w = s.clone();
    let mut call = |f: RecompFn, args: [u32; 4], x: f32| {
        w.ctx.gpr[SP] = sext(SP_AT - 0x400);
        for (r, v) in (A0..).zip(args) {
            w.ctx.gpr[r] = sext(v);
        }
        w.ctx.fpr[12].set_fl(x);
        w.run(f);
        w.clone()
    };
    let [turn, quaternion] = [SP_AT - 0x100, SP_AT - 0x80];
    let values = places(k)[2];
    let turned: Vec<[f32; 4]> = (0..a.clip.keys.len() as u32)
        .map(|key| {
            let after = call(imports::func_80082B38, [quaternion, values + 0x10 * key, 0, 0], 0.0);
            [0, 1, 2, 3].map(|i| rf(&after, quaternion + 4 * i))
        })
        .collect();
    if !turned.windows(2).all(|q| apart(s, q[0], q[1])) {
        return false;
    }
    let now = call(imports::func_80006848, [clip, 0, 0, 0], 0.0);
    let at = |off: u32| word(&now, clip + off);
    if at(0x100) & BLENDS == 0 {
        return true;
    }
    let q = [(at(0x114), at(0x118)), ((at(0xEC) as i32 as f32).to_bits(), at(0xE8))].map(|(time, key)| {
        call(imports::func_80005F54, [turn, clip, time, key], 0.0);
        let after = call(imports::func_80082B38, [quaternion, turn, 0, 0], 0.0);
        [0, 1, 2, 3].map(|i| rf(&after, quaternion + 4 * i))
    });
    apart(s, q[0], q[1])
}

/// Whether two turns (quaternions) are the same, or far enough apart to have a sine.
fn apart(s: &State, a: [f32; 4], b: [f32; 4]) -> bool {
    let c: f32 = a.iter().zip(&b).map(|(x, y)| x * y).sum();
    let mut w = s.clone();
    let mut call = |f: RecompFn, args: [u32; 4], x: f32| {
        w.ctx.gpr[SP] = sext(SP_AT - 0x400);
        for (r, v) in (A0..).zip(args) {
            w.ctx.gpr[r] = sext(v);
        }
        w.ctx.fpr[12].set_fl(x);
        w.run(f);
        (w.ctx.fpr[0].fl(), rf(&w, SP_AT - 0x100))
    };
    let least = f64::from_bits(u64::from(word(s, 0x800A_DCF0)) << 32 | u64::from(word(s, 0x800A_DCF4)));
    // (The sum's last bits may differ.)
    c.abs() < 0.999 || [c.abs() - 1.0e-6, c.abs(), c.abs() + 1.0e-6].into_iter().all(|c| {
        let h = call(imports::func_80014F2C, [0; 4], c.min(1.0)).0;
        let sine = call(imports::func_80014CC0, [0, SP_AT - 0x100, SP_AT - 0xFC, 0], h).1;
        f64::from(h) <= least || sine != 0.0
    })
}

proptest! {
    #![proptest_config(ProptestConfig { max_global_rejects: 8192, ..ProptestConfig::with_cases(2048) })]

    #[test]
    fn func_80006C00(all in prop::collection::vec(moves(), 1..5), many in prop_oneof![6 => Just(None), 1 => (-1i32..4).prop_map(Some)]) {
        let many = many.map_or(all.len() as i32, |n| n.min(all.len() as i32));
        // (The speed and the frame's length are the same for all.)
        let (dt, game) = (all[0].clip.dt, all[0].clip.game);
        let all: Vec<Moves> = all.into_iter().map(|a| Moves { clip: Clip { dt, game, ..a.clip }, ..a }).collect();
        prop_assume!(all.iter().all(|a| ends(&a.clip)));
        let s = put_all(&all, many as u32);
        prop_assume!((0..many.max(0) as u32).zip(&all).all(|(k, a)| turns(&s, a, k)));
        let after = run("func_80006C00", misc::func_80006C00, &s)?;
        for (k, a) in (0u32..).zip(&all) {
            let [clip, _, values, node] = places(k);
            let c = &a.clip;
            if (k as i32) >= many || !a.there || c.flags & (GONE | PLAYS) != PLAYS {
                prop_assert!((0..0x200).all(|i| word(&after, clip + 4 * i) == word(&s, clip + 4 * i)));
                continue;
            }
            let (flags, t, _) = whole_step(c).unwrap();
            let now = |off: u32| word(&after, clip + off);
            prop_assert_eq!(now(0x100), flags);
            prop_assert!((f32::from_bits(now(0x114)) - t).abs() < 1.0e-5);
            if a.kind == 2 && a.target {
                let (at, t) = (now(0x118), f32::from_bits(now(0x114)));
                let key = at + u32::from(c.keys[at as usize + 1] < t);
                prop_assert_eq!([word(&after, node + 0x48), word(&after, node + 0x88)], [word(&s, values + 4 * key); 2]);
            }
        }
    }
}
