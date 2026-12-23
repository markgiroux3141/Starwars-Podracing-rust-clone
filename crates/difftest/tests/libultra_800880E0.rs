//! libultra's osCreateMesgQueue (func_800880E0, game::libultra), the first
//! step of the message-queue plan (NOTES.md, "The OS boundary and
//! message-queue doubles"). Recompiled C vs Rust; the model writes the
//! queue by the statement and whole RDRAM is compared.

// Tests are named after the functions (func_800880E0), capitals included.
#![allow(non_snake_case)]

use difftest::{compare, State};
use game::libultra;
use game::recomp::{reg::*, RecompFn};
use proptest::prelude::*;

fn run(name: &str, port: RecompFn, s: &State) -> Result<State, TestCaseError> {
    compare(name, port, s).map_err(|d| TestCaseError::fail(d.to_string()))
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

fn sext(v: u32) -> u64 {
    v as i32 as i64 as u64
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    /// Any word-aligned queue in RDRAM, any message array pointer and
    /// count (registers with any high half: only the low words are
    /// stored).
    #[test]
    fn func_800880E0(seed: u64, mq in (0x8000_0400u32..0x807F_FFE0).prop_map(|a| a & !3), msg: u64, count: u64) {
        let mut s = State::new();
        s.randomise_registers(seed);
        s.randomise_memory(seed, mq, 0x18);
        (s.ctx.gpr[A0], s.ctx.gpr[A1], s.ctx.gpr[A2]) = (sext(mq), msg, count);
        let mut w = s.clone();
        let mut m = w.rdram.mem();
        for (off, v) in [(0, 0x800A_7BB0u32), (4, 0x800A_7BB0), (8, 0), (0xC, 0), (0x10, count as u32), (0x14, msg as u32)] {
            m.write_u32(mq + off, v);
        }
        drop(m);
        let after = run("func_800880E0", libultra::func_800880E0, &s)?;
        same_memory(&after, &w)?;
        prop_assert_eq!(after.ctx.gpr[T6], sext(0x800A_7BB0));
    }
}
