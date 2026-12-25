# racer-rs — Notes

Running log of discoveries and decisions. Newest session at the bottom.

## Facts established

### ROM (verified 2026-09-28, `cargo xtask verify-rom`)
- The user's dump is `rom/Star Wars Episode I - Racer (USA).n64` but is actually **v64 (byte-swapped)**, not n64. Extensions lie; detect from the first word.
- Header matches SPEC §2: `STAR WARS EP1 RACER`, `NEPE`, version 0, entry `0x80000400`, CRCs `72F70398 6556A98B`.
- Boot checksum recomputed from data matches under **CIC-6102**, so the dump is intact.
- SHA-1 of the z64 image is recorded locally in `rom/EXPECTED.sha1` (gitignored).
- Header libultra field `0x00001449` → built against **libultra 2.0I**.
- Build tag string at ROM `0x1110`: `v07Apr99.1553`.

### Graphics microcode (SPEC §10 Q4)
- ROM `0xAEF08`: `RSP Gfx ucode F3DEX.NoN   fifo 2.08  Yoshitaka Yasumoto 1999 Nintendo.`
- **F3DEX2 family (2.08, NoN, FIFO)**. The name says "F3DEX", but F3DEX 1.x stopped at 1.23. Static display lists in the uncompressed data segment (`0x99000–0x100000`) confirm it: 11 `gSPEndDisplayList` with the F3DEX2 opcode `0xDF` and none with the F3DEX opcode `0xB8`; `G_VTX` `0x01` beats `0x04`. Confirm with RT64's ucode detection when the scaffold runs.

### Expansion Pak
- Supported: the ROM has "Expansion Pak enhanced/supported/not detected" strings, and code reads `osMemSize` (`0x80000318`) in about 25 places. Hi-res 640×480i mode. Model RDRAM as 8 MB.

### Strings
- Main code (ROM `0x1000–0x99000`) contains essentially no strings: no source filenames or asserts.
- About 250 UI strings sit in the block at ROM `0x0A0000` (just after code), e.g. `INSERT A CONTROLLER INTO`. These are the main string anchors for Phase 2 matching against SW_RACER_RE.
- Everything past about `0x100000` looks compressed or binary (assets).

### FPU control register (SPEC §10 Q5; settled session 6)
- **Initial FCR31 is `0x01000800`**: FS (flush subnormals to zero) | EV (trap on invalid operation), round to nearest. Written once by `func_8008B580` (libultra's `__osInitialize_common`, which also sets Status.CU1) through `func_80093C20` (`__osSetFpcCsr`: `cfc1 v0; ctc1 a0`). The only other FCR31 write is the exception handler's context restore (`0x8008D370`).
- **Every game-side `cfc1` (35 functions) is IDO's float→unsigned idiom**, not a plain rounding switch: save FCR31; write 1 (round toward zero, *all enables off*, FS off); `cvt.w.s`; `cfc1` and test the V/Z/O/U flags (`andi 0x78`). No flags: result = the word, and a negative word becomes `0xFFFFFFFF`. Flags: subtract 2^31 (`0x4F000000`), convert again, OR `0x80000000` (or `0xFFFFFFFF` if that overflows too); restore FCR31. It works on hardware only because the `ctc1 1` turns EV off for the conversion. The compiler interleaves unrelated instructions, so the regions look irregular.
- 35 flag-testing functions: `8000DA78 8000EEE0 8000FA2C 80010080 800105DC 80010B34 80011F38 80019BB4 8001A408 8001C404 8001D05C 8001E6C0 80021F84 80022798 800228C0 80028E78 800290A4 8002B574 8002BBA4 8002C780 8002CC28 8002D048 800444B0 80046DC4 80047A78 80047DB0 80055D38 80056464 80056844 80058058 80059E54 8005B3F0 8005C36C 80060DE4 8007C074`. `cargo xtask next-function` flags them ("tests FCR31 flags").
- **The oracle differs from hardware there**: `get_cop1_cs()` returns the rounding bits only, so the flag test always sees 0 and the second path never runs. Inputs in [2^31, 2^32) come out `0xFFFFFFFF` in the C and correct on hardware. Ports follow the C (the path stays in the code, dead, as it is in the C); a lift-phase decision.
- 557 `trunc.w.s`, 72 `trunc.w.d`, 192 `cvt.w.s`, 24 `cvt.w.d`; no `round`/`ceil`/`floor` anywhere.
- **Ports use `fpu::to_unsigned_s(g, f, &mut fcr31, save, tmp, dst, src)`** (session 10, first in `func_80011F38`): the whole idiom as the C runs it (cfc1 save, ctc1 tmp, cvt, the dead flag path, `at = 0x4F000000` from the delay slot, the result in `g[tmp]`), restoring FCR31 at its end. That equals the C only if no conversion or arithmetic sits between the idiom and its restoring `ctc1` in the caller, and `g[save]` isn't rewritten there; check that per call site. The dead path's `sub.s` would run in round-toward-zero in the C, which Rust can't: a `debug_assert` marks it. Translator drafts keep the idiom expanded; replace it by hand. Session 11 used it in `func_800290A4`, `8002C780`, `8002CC28` and `80047A78` (seven idioms, each restored in place).
- **The double form, `fpu::to_unsigned_d`** (session 12, `func_80056464`, `80056844`: three `cvt.w.d` idioms each for colour bytes `u(n * 0.5)`). IDO's `beql` shape: `at = 0x41E00000` (2^31's high word) is set by the caller before the idiom, `mfc1 tmp, dst` sits in the branch-likely delay slot, and the dead path writes `at` to the odd register `dst + 1` (`f_odd`) before `sub.d`. The single idiom in these functions has the same `beql` shape with `at = 0x4F000000` set before; `to_unsigned_s` fits it (it sets `at` again, to the same value).

### Floats in ports (decision, session 6; `game::recomp::fpu`)
How N64Recomp's C does floats, measured on this host (`oracle/c/fpu_probe.c`, `difftest/tests/fpu.rs`):
- **Arithmetic** is host IEEE single/double, round to nearest, **with subnormals** (the hardware flushes them: FS). `MUL_S` etc. are plain `*`, never fused. Rust `f32` ops compile to the same SSE instructions, so ports use them directly. For non-NaN operands, one `+ - * / sqrt` computed in f64 and narrowed equals the f32 op, so that mistake is invisible; `mul_add` is not, and a mutant test must catch it (it takes ordinary-range values, see below).
- **`NAN_CHECK` is an active `assert`** in the oracle (no `NDEBUG`). It guards every arithmetic operand, `neg`, `sqrt`, `cvt.d.s` and `cvt.s.d`, but **not** compares, moves or float→int conversions. A NaN operand stops the C (exit `0xC0000409`, no dialog; `difftest/tests/nan_domain.rs`). **So NaN operands of guarded ops are outside every port's domain**; the hardware would trap too (EV). NaN *results* (`inf - inf`, `0 * inf`) are computed and compared bit for bit (x86 default NaN `0xFFC00000`, not MIPS `0x7FBFFFFF`: another C-vs-hardware difference ports follow). NaN payloads are tested where the C doesn't look at them.
- **Conversions honour the host rounding mode** (`set_cop1_cs` = `fesetround`). Rust can't set it, so **ports keep FCR31's rounding bits in a local `fcr31`** (0 at entry: boot sets round-to-nearest and the idiom restores) and pass it to `fpu::cvt_w_s/cvt_w_d/cvt_s_w/cvt_s_d`. `get_cop1_cs` gives `fcr31`, `set_cop1_cs(v)` sets `fcr31 = v & 3`. Arithmetic only ever runs round-to-nearest; the translator adds a `debug_assert` in functions that write FCR31.
- **Out-of-range and NaN conversions are host-specific**, reproduced exactly by the helpers: `CVT_W_S` (MSVC `lrintf`) gives **0** for NaN and |x| > 2^31, but `0x80000000` for 2^31 itself; `CVT_W_D` (`lrint`) gives 0 whenever the rounded value is outside `i32`; `TRUNC_W_*` (C cast = `cvttss2si`) gives `0x80000000`. glibc would differ (64-bit `long`), and so does the hardware.
- Odd FPRs are only reached through `f_odd` (`mtc1`/`mfc1` of a double's high half), never with an odd `CHECK_FR`.
- **Test strategies for floats** need signed zeros, subnormals, halfway cases, infinities *and* ordinary values with full mantissas in the game's range (e.g. ±1e4). Edge values alone missed both fused-multiply-add mutants: random bit patterns give terms of wildly different size, and half-integers square exactly.

### 64-bit instructions
- `ld`/`sd`/`dsll32`/`dsra32`/`ddiv`/`ddivu`/`dmultu` are confined to about `0x8008a000–0x8008d000`, probably libultra `__ll_*` 64-bit helpers and `_Printf`. Game code appears to be 32-bit. `cvt.l.s`/`cvt.s.l` at `0x8008c648`/`0x8008c700` (libultra `__f_to_ll` family?).
- **libultra's `ll.c` is `0x8008AAE0..0x8008ADA0`** (session 7, confirmed by shape and ported): `__ull_rshift`, `__ull_rem`, `__ull_div`, `__ll_lshift`, `__ll_rem`, `__ll_div`, `__ll_mul`, `__ull_divremi`, `__ll_mod`, `__ll_rshift`, in source order. 64-bit values travel as register pairs (`a0:a1`, `a2:a3`, result `v0:v1`, high word first), spilled and re-read with `ld`. `__ll_rem` is unsigned (its source's `unsigned long long % long long`); `__ull_divremi` loads its u16 divisor with `lh` (QUIRK). N64Recomp's `DDIV` computes `INT64_MIN / -1` without faulting, so `__ll_div`/`__ll_mod` reach IDO's `break 6` and the runtime's `do_break` traps (the only reachable `break` so far).

### Code segment and function boundaries (2026-09-28, `tools/find_functions.py`)
- Boot: `0x80000400` sets `$sp = 0x800A2830` and does `jr $t2` to `0x80000450`. That routine copies ROM `0x1120–0xAF4B0` to `0x80000520` (a copy onto itself, since IPL3 already loaded it), clears from `0x800AE8B0` up to `0x80400000` (BSS), then calls `func_8002F4D0`. **The loaded image is ROM `0x1000–0xAF4B0`, VRAM `0x80000400–0x800AE8B0`.**
- **CPU .text is ROM `0x1000–0x98BF0`, VRAM `0x80000400–0x80097FF0` (size `0x97BF0`).** RSP code follows: rspboot (`0xD0` bytes, `0x80097FF0–0x800980C0`, referenced by lui/addiu at `0x80007148`/`0x80084C40` and from data at `0x8009A2D8`), then F3DEX2 text from `0x800980C0` (the first COP2 word). Parts of it decode as CPU code and must not be treated as functions.
- Data inside .text: the build tag string `v07Apr99.1553` at `0x80000510–0x8000051F` (referenced from code at `0x8002F2F4`).
- **1374 functions**: 932 found through `jal`, 23 through lui/addiu pointers, and 418 only in gaps between functions (only reachable through pointer tables), plus the entry. The cross-check figure of ~878 named + ~500 statics is consistent. Every function start follows a `jr`/`j`/`b` plus delay slot or padding. 64 jump tables, all `sltiu`-bounded but one. All agree with N64Recomp's own table-size rule.
- One fallthrough: `0x8008D400` (`jal 0x80095990` with `a0 = 0`, i.e. destroy-self, never returns) runs into `0x8008D410`, so its extent covers it (size `0x18`, not `0x10`). One overlap: `0x8008D044` (returns via `jr $s2`) sits inside the exception handler `0x8008CB10`'s extent, which branches around it. We don't reproduce the cross-check's "143 split-function fallthroughs". Our control-flow traversal needs no splitting, so that figure likely reflects their method, not the ROM.
- The OS/libultra range starts **before** `0x8008C000`: cache ops appear at `0x80087CC0` and `0x80088AD0`.
- 12 functions can't be translated by N64Recomp: cache/TLB/eret/non-Status COP0, and `trunc.l.d`/`trunc.l.s` in `0x8008C560`/`0x8008C57C` (`__d_to_ll`/`__f_to_ll`-like). They are `ignored` in `recomp.toml` and must come from the runtime.

### N64Recomp behaviour that matters (pinned `ffb39cd`)
- Symbol file (`Context::from_symbol_file`, `src/config.cpp`): `[[section]]` needs `rom`, `vram`, `size`, `name` (optional `got_address`, `relocs`). Each `functions` entry needs `name`, `vram`, `size`. Without `relocs` the section is non-relocatable and addresses are emitted as literals. `entrypoint` renames the function at that vram with ROM `0x1000` to `recomp_entrypoint`.
- A function's C is its word range, and nothing more. **A function that falls off its end simply returns**, so fallthrough functions must cover their continuation. Branches out of a function are only legal to another function's start (tail call); otherwise it warns and emits a `goto` to a missing label. A `jal` to an unknown in-section address creates a `static_*` function. `cargo xtask recomp` fails on either.
- Jump-table size = consecutive entries that fall inside the function's own range (stopping at the next table), so function extents must include every case label.
- `get_cop1_cs()` returns **only the rounding-mode bits** of FCR31. Flags and cause bits read back as 0. Code that tests them after a conversion, e.g. `0x8008C598` (`andi 0x78` after `cvt.l.d`), therefore behaves differently under the recomp than on hardware. **The oracle is not hardware-exact there**; such functions will need an emulator snapshot or a different reference.
- In 32-bit FPU mode, odd FPRs are written through `ctx->f_odd[(n-1)*2]`, i.e. the high word of `f(n-1)`. `f_odd` must point at `&ctx->f0.u32h`.

### ROM asset loading path (2026-09-28, session 3; `tools/xref.py`)
- libultra PI: `func_80087D70` = `osPiStartDma(mb, pri, dir, devAddr, dramAddr, size, mq)` (writes OSIoMesg type 0xB/0xC, fields +2/+4/+8/+0xC/+0x10, piHandle 0; `osJamMesg`/`osSendMesg` on `osPiGetCmdQueue()` = `func_8008C900`). `__osPiDevMgr` at `0x800A7B80`, created by `func_8008BDC0` (`osCreatePiManager`), which stores `func_800944E0` (`__osPiRawStartDma`) and `func_800945C0` (`__osEPiRawStartDma`, reads `__osCurrentHandle[]` at `0x800A7BA0`). Other names inferred from the same function: `func_800880E0` osCreateMesgQueue, `func_8008B810` osCreateThread, `func_8008B960` osStartThread, `func_80087E80` osRecvMesg, `func_80087CC0` osInvalDCache **(med confidence; by call shape)**.
- Only three game functions call `osPiStartDma`: `func_80006F60` (blocking read, queue `0x800D9BF8`), `func_80007594` (audio DMA callback with 0x400-byte buffer cache; reached only indirectly) and **`func_80011B18(devAddr, dram, size)`**, the game's ROM read (one-time init `func_8002E034`, then polls `osRecvMesg` non-blocking, calling `func_80008F28` while waiting).
- `func_80011CDC(rom, dram, size)` splits into 0x800-byte `func_80011B18` reads; `func_80011D60` is the same over `func_80011BDC` (small/unaligned reads for headers). Every asset loader goes through these.
- **Asset blocks** (same four blocks as the PC `out_*block.bin` files; they tile ROM `0x0102ABB0`–`0x01FF30F0` exactly, apart from alignment padding). Each block starts with `u32 count`, then an offset table relative to the block start; the entry after the last gives the end.

  | Block | ROM base | Count | Table | Loader |
  |---|---|---|---|---|
  | texture | `0x0102ABB0` | 1648 | (pixels, palette) pairs, palette 0 if none (138 entries) | `func_800304AC(idx, &p0, &p1)` via cache `0x800D9E00`; `func_80030328` reads both parts 0x40-aligned. `func_8003043C` reads the count into `0x800DB890` and **hangs (`b .`) if count > 1700**. |
  | spline | `0x012C7F30` | 91 | single offsets | `func_80030174`; 0x10-byte header, pointer at +0xC relocated to +0x10 |
  | sprite | `0x013307F0` | 173 | single offsets | `func_8002FF38`; reads a 0x14-byte header, tests byte +4 == 2 |
  | model | `0x0141E200` | 307 | (mask, model) pairs | `func_800305E8(idx)` |
- Model load (`func_800305E8`): the mask (`mask..model`) goes into the buffer at `[0x80114528]`. The model goes at the heap cursor `func_8002FAFC()`, aligned to 8. If its first word is `"Comp"`, the compressed payload is DMA'd to `(heap_end [0x800D9DBC] - (csize-12)) & ~7`, i.e. the top of the heap, and `func_80011940(src, dst)` decompresses it to the cursor. Out of space sets `0x800A2864 = 1` and returns 0. Then every model word whose mask bit is set (bit 31-(i&31) of mask word i>>5, MSB first) is relocated: top byte `0x0A` means a texture reference (`func_800304AC(word & 0xFFFFFF, &word, &word+4)` writes the pixel and palette pointers), otherwise nonzero words get `+ model base`. It then checks the tag (`Modl` `Trak` `Podd` `Part` `Scen` `MAlt` `Pupp`), returning model+4, or calls `func_800827C0` (error). 92 of the 307 models are compressed.
- **Texture descriptors live in the models, not the texture block.** On N64 they sit relative to the relocated `0x0A00_iiii` reference word R: **format u16 at R−0x2C, width u16 at R−0x28, height u16 at R−0x26**, and width×4 / height×4 u16s at R−0x34/−0x32 (these agree everywhere). This is the PC MaterialTexture layout (blender-swe1r facts: format +0x0C, width +0x10, height +0x12, reference +0x3C) with the reference 4 bytes earlier. **The PC offsets read as format 0 on N64.** The loader writes the pixel pointer at R and the palette pointer at R+4.
- Format codes are `(G_IM_FMT << 8) | G_IM_SIZ`. Only five occur: 0x200 CI4 (1378 textures), 0x201 CI8 (90), 0x3 RGBA32 (45), 0x400 I4 (70), 0x401 I8 (20). Palettes are exactly 32 bytes for CI4 and 512 for CI8 (16/256 RGBA5551 BE entries), and absent otherwise.
- **Texture data is linear rows padded to 8 bytes** (one TMEM line; e.g. 74×47 CI4 has 40-byte rows). Level 0 is first; 35 textures are followed by a mipmap chain (each level halves, rows padded again; e.g. 32×64 CI4 = 1024+256+128+64+32). With that rule, all 1603 textures referenced by the 4095 in-range references have a fitting descriptor (1568 exact, 35 mipmapped). 2 textures have two different descriptors, one of which fits. 45 textures are referenced by no model (maybe by code or sprites). 31 references have index ≥ 1648; `texture_get` gives them null pointers.
- Not verified from N64 code: where the game turns the descriptor into `G_SETTIMG`/`G_SETTILE`, the TLUT type (RGBA16 assumed), and how I/IA texels are combined. Decoded PNGs look right (skies, pod parts, flags with alpha).
- ROM `0x100000`–`0x0102ABB0` is not these blocks; it looks like VADPCM audio (not examined yet).

### Asset heap (session 4; `game::heap`)
A bump allocator with a stack of levels.
- `heap_init` (`func_80030FF8`, called once from `func_80031324`): start `[0x800D9DB8] = 0x8014D7E0` (a constant). End `[0x800D9DBC] = [0x80114538] − 2·(reserve & ~0x3F)`, where reserve = 0 if `osMemSize` < 8 MB and 4 × 640 = 0xA00 otherwise, so the end is `[0x80114538] − 0x1400` with the Expansion Pak. `cursors[0] = start` and slots 1..9 = 0. **Nothing found writes `0x80114538`** through lui/addiu (probably a struct base), so its value is unknown.
- **Cursors:** 10 words at `0x800D9DD8`, one per level, zero after the last in use; they end exactly where the texture cache (`0x800D9E00`) begins. The level is at `0x800A2868`. `heap_set_level` (`func_8002FA00`) sets the level to `a0`, copies `cursors[a0−1]` into `cursors[a0]` and zeroes the slots above.
- **heap_set_level in full** (session 5, from the disassembly; not ported): if `level < a0` is false and `[0x800A68A0] == 0` it first calls `func_8002E034` and sets `[0x800A68A0] = 1` (so only the first call does). Then `level = a0`, `cursors[a0] = cursors[a0−1]`, `texture_cache_trim(cursors[a0−1])` (`func_80030574`: zeroes every cache word above that cursor, so textures in the freed area are forgotten), `func_80007E80(1)`, zeroes the slots above `a0` (while `level < 9`), and clears `0x800A2864`.
  - `func_80007E80` (only caller: heap_set_level) walks two slot tables, 23 words at `0x8009A32C` and 8 at `0x8009A388`. For each nonzero slot it calls `func_80007A80` and `func_80007A44` and zeroes the slot. If any slot was set it zeroes `[0x800B05B0]` and calls `func_80008F28` until **another thread** raises that word to 5. `func_80007CE4` (a handle lookup) indexes the same tables. Probably stop-all-sounds and wait a few ticks (**guess**).
  - `func_8002E034`: `func_8002DFB0(0x3F, 0)`; while `[0x800A2690]`: `func_8002E2FC`, `func_8002E124` (osRecvMesg and more); `[0x800A2698] = 0`; `func_8002DFB0(0x40, 0)`; `[0x800A2690] = 1`. Also called by rom_read_dma and `func_80011BDC`. A handshake with another thread; effects unknown.
  - **Why it isn't ported:** neither callee can be doubled honestly. A double for `func_80007E80` could only cover "all 31 slots empty", where it does nothing (a stand-in, not a contract). `func_8002E034` can be avoided with the precondition `[0x800A68A0] != 0`, but its first-call effects are unknown. `func_80008F28` (under both) is the blocker, as it is under the ROM reads.
- `heap_cursor` (`func_8002FAFC`) = `cursors[level]`. `heap_set_cursor(p)` (`func_8002FAC4`) stores `p` there, then calls `heap_check` (`func_8002FC80`), a **stripped assert**. It finds the last nonzero slot by walking from slot 1 to the first zero and compares it (`sltu`) with `[0x80114538]`, but both outcomes just return. QUIRK: the walk is unbounded and runs into the texture cache if slots 1..9 are all nonzero. `heap_free` (`func_8002FC58`) = `[0x800D9DBC] − heap_cursor()`, 32-bit, can go negative.
- **Mask buffer:** `[0x80114528]` is set once, by `func_80030B90` at init: the cursor rounded up to 64, after which the cursor moves up by 640×15×32 (8 MB) or 320×15×32 bytes, +0x40. So it is a 0x4B000-byte buffer (0x25800 with 4 MB) near the heap start. Six other functions read it; the model loader uses it for relocation masks.
- **The top, `0x80114538`, is the third framebuffer.** `framebuffers_init` (`func_80039A30`) writes three framebuffer addresses at `0x80114530..38`: `fb[k] = (osMemSize | 0x80000000) − (k+1)·(w·240·bpp + x) + x`. With 8 MB: w = 640, 4 bytes/pixel, x = 2·4·640 = 0x1400, giving fb = 0x8076A000, 0x806D2C00, **0x8063B800**. With 4 MB: w = 320, 2 bytes/pixel, x = 0, and the third is 0x8038F800. So the heap end is **0x8063A400** with the Expansion Pak and **0x8038F800** without, and after `func_80030B90` the level-0 cursor is 0x80198820 (8 MB) or 0x80173020 (4 MB). These are derived from code. The one guess is how much other boot code allocates before the first model load (the loader tests start from those cursors).

### Texture and model loaders (session 4; `game::loader`, all ported)
- `texture_get(idx, &pix, &pal)` (`func_800304AC`): out of range → both 0. On a miss it reads the 3 table words (pix, pal, next pix) with `rom_read_small` and calls `texture_read`, then sets **`cache[idx] = &pix`, the caller's word**. A hit copies `cache[idx][0]` and `[1]`. So the cache points into the model that first referenced the texture. QUIRK: if that first load ran out of heap, every later reference gets the null pair; for palette-less textures, the "palette" copied is whatever that model had at `+4`.
- `texture_read(hdr, &pix, &pal, _)` (`func_80030328`): needs `heap_free() ≥ size + 0x80` (signed; size = next − pix), otherwise it stores 0 to `*pal` then `*pix` and sets `0x800A2864`. Pixels go to align64(cursor), the palette to the next 64-byte boundary, and the cursor ends after the last part. **With no palette, `*pal` is not written at all.**
- `model_load(idx)` (`func_800305E8`), beyond the earlier facts:
  - The index is compared as a 64-bit register, but it sits in `s0`, which the first `rom_read_small` saves with `sw` and restores with `lw`. **In effect it is the sign-extended low word**: `0x1_0000_0005` loads model 5.
  - QUIRK: the mask and the 12-byte header are read (to the mask buffer, and to align8(cursor)) **before any space check**, so near a full heap the header write lands past the heap end.
  - QUIRK: **the space checks ignore the decompressor's window.** The Comp payload goes at `(end − payload) & ~7`, and the only requirement is that it lies above the output. With less than 0x1000 bytes between them the 4 KB window below the payload overlaps the output, and the model comes out corrupt: 56 of 98 sampled tight layouts did, 3 with a bad tag (which reaches `func_800827C0`). The `& ~7` can push the window 4 bytes into the output even at exactly 0x1000 of slack.
  - It sets `[0x800A2848] = 1` and zeroes stats at entry. At the end, `0x800D9DC0` = cursor before the model, `DC4` = after it, `DC8` = model bytes, `DCC` = texture bytes (`DD0` stays 0). An unknown tag calls `func_800827C0` (not understood) and, if that returns, returns the model base instead of base+4.
- Checked against an independent statement of the format (`crates/difftest/tests/loader.rs`, `expect`): all 307 models from a fresh 8 MB heap give exactly the predicted relocated words, texture placement, bytes, cursor and stats. So the relocation and texture facts above hold for every model.
- `texture_block_init` (`func_8003043C`, ported session 5): reads the count into `0x800DB890`, then zeroes **all 1700 cache words whatever the count** (`0x800D9E00` up to the count word itself). The count test is `slti 0x6A5`, signed: 1701 or more hangs, negative counts don't. N64Recomp emits the `b .` as a single `pause_self(rdram)` call; in its C, a `pause_self` that returned would fall through into the clearing loop.
- `texture_cache_trim` (`func_80030574`, ported session 5): zeroes each cache word `w` with `a0 < sext(w)`, a full 64-bit `sltu`, so a zero-extended `a0` clears every KSEG0 entry. Called only by heap_set_level.

### Sprites (session 4; `assets::Sprite`, `cargo xtask extract`)
**From the loader** (`sprite_load(idx)`, `func_8002FF38`, ported session 5; all 173 sprites checked against `assets::Sprite` in `crates/difftest/tests/sprite.rs`), the sprite block is `u32 count` then single offsets. It is reached through `func_80030154` (a thunk with a frame, ~100 call sites); `func_80030130` (`sprite_load(a1)`) is referenced by nothing in code or data. Beyond the points below: the index is in effect the sign-extended low word (like model_load, `s0` passes through rom_read_small's `sw`/`lw`). **There is no space check at all.** With a palette but a page count ≤ 0, the palette size comes from "page 0's offset" at header + 0x18, a word that was never loaded (QUIRK). A negative count still adds `8 * count` to the cursor, moving it back into the header (QUIRK). The page count is re-read from the header after every page.
- It reads the 0x14-byte header to the **unaligned heap cursor**, then `count = (s16) +0xC` 8-byte page entries right after it (at `+0x14`; the loader ignores `+0x10`). It stores a pointer to them in `+0x10`.
- If the palette offset `+8` ≠ 0, the palette (from `+8` up to page 0's offset) goes to the next 16-byte boundary and `+8` becomes its pointer. Then each page's texels (from its offset up to the next page's, the last up to the sprite's end) go 16-byte aligned, and the entry's `+4` becomes the pointer. The cursor ends after the last page; it returns the header.
- **The `+4 == 2` test:** if the format is CI and `+8` is 0 it returns at once with the cursor set back to the header. So the header isn't reserved, and the next allocation overwrites it (QUIRK). No sprite in the USA ROM takes this path: every CI sprite has a palette.
- There's a pointless loop that counts `s1` up to the page count and then zeroes it.
- QUIRK: all reads use `rom_read_small` (word `sw`s), so an unaligned cursor would fault; model/texture ends keep it word-aligned in practice.

**From the data** (all 173 checked in `crates/assets/tests/rom.rs`):
- Header: `+0` u16 width, `+2` u16 height, `+4` u8 `G_IM_FMT`, `+5` u8 `G_IM_SIZ`. The format code is the same `(fmt << 8) | siz` as texture descriptors: RGBA32 ×18, CI4 ×40, CI8 ×48, I4 ×66, I8 ×1. `+6` u16 is always 0. `+0xE` u16 is always 32 (maybe the maximum page height; **guess**). `+0x10` u32 is always 0x14, the page table offset.
- Page entry: u16 width, u16 height, u32 offset. **Pages tile the image row-major** in rows of page[0]'s height: `rows = ceil(h / page_h)`, `cols = pages / rows`. The last row and column are smaller (e.g. 640×240 CI8 = 10×8 pages of 64×32, the last row 64×16). Every page is exactly `stride(width) × height` bytes, with rows padded to 8 bytes like textures. The data follows the page table with no gap, palette first. Palettes are exactly 32 (CI4) or 512 (CI8) bytes.
- Oddities: sprite 110 is 1×1 I4 with **no pages** (20 bytes, header only). Sprite 145 declares 193×84 but its pages are 3 columns of 64 = 192 wide (one pixel column uncovered).
- **Still guessed:** the palette is RGBA5551 and I4/I8 map to grey plus alpha (as for textures; the TLUT/combine state isn't located). The row-major order is confirmed visually (HUD gauges and panels join seamlessly across page seams) and by the short last rows. Sprite 160 (640×240) is a collage of horizontal scenes; how it's drawn (e.g. strip by strip) is unknown. Nothing here has been checked against the drawing code, which isn't located.

### Depth-0 leaves ported in session 5 (`game::util`, `game::misc`)
Subsystems unknown unless stated; `game::misc` holds them by address until they are. What they show about the data:
- `0x80000520`/`52C`/`538`: setter of `[0x8009A270]`, clear and getter of `[0x8009A280]`. `0x80005B1C`/`B44`: set/get `[0x8009A290]` (selector 3) and `[0x8009A28C]` (selector 5), others ignored or −1, selector compared as a 64-bit register. `0x80005AFC`: decrement `[0x8009A29C]` if positive.
- **Object table** at `0x800AF4C0`: 300 words, count in use at `[0x8009A2A0]`, both cleared by `func_80005B80`. `func_80006D5C(id, kind)` finds an object `o` with `[o+0x100]` (flags) bit 31 clear, `flags & 0xF == kind` and `[o+0x124] == id`. `func_80006E50`/`E60` set/clear flag bits. The count isn't bounded by 300 (QUIRK).
- **Slot tables** `0x8009A32C` (23 words) and `0x8009A388` (8): `func_80007CE4(handle)` looks up `A[byte 2]` for byte 3 ∈ {0, 1}, else `B[byte 3]`, if bit 15 is set, and returns `[0x800AFA54]` otherwise. Unbounded indices (QUIRK). func_80007E80 walks the same tables (Asset heap, above). `func_80007A44` zeroes `+0x18` of eight 0x20-byte records at `0x800D2038` if `[0x8009A2B8]`.
- `func_80007710` = **audio_dma_new** (med): `*a0 = 0x800AFAC0`, returns the audio DMA callback `0x80007594`, the shape of libultra's `ALDMANew`.
- Twelve are empty (`jr ra`), most spilling their arguments to the caller's slots, presumably compiled-out debug hooks. They're still ported, since callers reach them.
- N64Recomp's `sra` shifts the full 64-bit register, then truncates: for a non-canonical input, upper-half bits reach the low word (undefined on hardware). Ports follow the C.

### Depth-0 leaves ported in session 6 (`game::misc`, `game::math`)
Mostly by address, drafted with the translator. Beyond `functions.csv`'s notes:
- **Records at `0x800D2190`** (32 bytes, id = the low halfword of `a0`, signed): flags `+0x14` (bit `0x20` "on"), halfwords `+4`/`+6`, four bytes `+0x18`, a pointer `+0x1C`. Ids -201/-103/-104 name globals at `0x8009B778..83` instead. `func_8000A920` (on/off) and `func_8000AB24` (four bytes) have 172 and 149 call sites; the -103/-104 "on" is the fourth byte. **Entries behind `[0x8009B790]`** (0x7C bytes) with a selected index at `0x8009B798`.
- `func_8000C5F0`/`8000C658`: push/pop of a current id with a saved word per id. **`SAVED_WORDS` (`0x8009B7F4`) has room for 3 ids**; id 3 is `CURRENT_ID` itself.
- `func_8001004C`: a 16-bit handle decode through 8 (shift, base) pairs at `0x8009B888`.
- `func_80014C98` appends `gDPPipeSync` to the display list pointer at `0x801217B0`.
- QUIRKs worth knowing: `func_80012B5C` copies two **uninitialised stack words** to its outputs when its lookup misses. `func_8000FFF8`/`80010014` compare the index as 64 bits but address with its low word. The "three recently seen" list (`func_80009278`/`800092B0`) doesn't bound its slot.
- The flag at `0x8009A2B8` gates `func_80007A44`, `func_8000787C` (`[0x8009A328] = trunc(x * 32000)`) and `func_80008F28`: probably "audio running" (**guess**).
- `game::math`: vec2 add/scale/length/dist_sq (`0x8001514C..`), the first float ports.

### Depth-0 leaves ported in session 7 (`game::misc`)
By address, drafted with the translator, one test file per group. What they show:
- **Handles** (`func_80008F6C`): `(kind << 24) | (a1 << 16) | table[kind][i] | 0x8000` with eight s16 tables back to back from `0x8009A6F0` (lengths 0x33, 0x26, 0x39, 5, 0x68, 0xA9, 0x69, 0xA8; entry 0 never read); probably what `func_80007CE4` decodes (**guess**).
- **`track_name`** (`func_8002D598`): 25 `"~~Name"` strings from `0x800A98E4`, back to back and 4-aligned (checked against the ROM image in the test).
- **Spline walker** (`func_8003ABA0` step, `func_8003B250` start, `func_8003A568`, `func_8003A4E8`, `func_8003A50C`): a walker struct `w` with `+0` the spline, `+0x10..+0x1C` point indices (current first), `+0x20`/`+0x24` forward/backward end flags, `+0x28` a fork choice (`% count`), `+0x2C` path bits, `+8` a float (1.0 at the forward end, 0.0 at the backward end). The spline header's `+0` halfword (F) changes how indices shift. QUIRKs: backward with F != 0 sets the bits to `(bits << 1) & 1` = 0; with an end flag already set `a1` is an uninitialised stack word; `func_8003A568` indexes the point's halfwords with the whole shifted bit field.
- **Animation object** at `[0x800A2DD4]` (`func_80031FA4` step, `func_80031F80`/`F94` destination): a timer `+0x14` minus the double at `0x80120BF0`, a period `+0x10`, `n` phases (`+0x20`, bytes) advanced mod `+0xC`, `dest[map[i]] = src[phase[i]]` (halfwords); palette cycling (**guess**).
- **Render state**: modes at `0x800A3DA0`/`A4` switched by "ZBZB"/"AAEN"/"Full" (`func_800356BC`; four mode pairs, 0x0C084000/0x03024000 with neither). Display-list writers: `gSPMatrix(proj)` + `gSPForceMatrix(mvp)` to `[0x80112C90]` (from `0x801134D0`/`D4` or a camera's `+0x34`/`+0x38`), and a prologue to `[0x801217B0]` (`func_8003D370`: gSPTexture, combine `0xFCFFFFFF/0xFFFE793C`, othermodes by the flags `[0x800A4960]`). **Lights**: `Lights1` at `0x800A3DB0`, twelve `Lights2` slots of 0x28 at `0x800A3DC8`, a count word per slot at `0x800A3FA8`; QUIRK in `func_80038FE8`: the second light's red byte lands on `+0x19`, where green overwrites it.
- **Save data** (**guess** at the meaning): a 0x3F0-byte block at `0x80113680` (copied whole to `0x80113A70` by `func_8003960C`), 0x2C-byte records from `0x80113694` copied to and from `0x80113E60` (`func_80039914`/`80039984`); `crc32_table_init` (`func_800390C0`) builds the MSB-first CRC-32 table (poly `0x04C11DB7`) at `0x80114070`, probably for its checksum. The settings word `[0x800D697C]` (bit 6 by `func_80038DBC`) and flags at `0x800A4744`/`0x800A3D60` adjust an input mask (`func_800358A0`: bits 16/17 cleared, bits 9/10 cleared or swapped).
- **Heap and loader**: `heap_level_of(p)` (`func_8002FB4C`) scans the level cursors down; `model_load_stats` (`func_80030B68`) returns the model/texture byte counts. Debug fills: `0xDDEEDDEE` over `[0x800AE8B0, 0x80149C60)` (BSS start) and `0xBBCCBBCC` from the heap start to the end of RDRAM (re-reading `osMemSize` per word).
- **Pool registry** at `[0x800A2170]` (`func_8003F300`..`func_8003FB78`, `func_8003F99C`, `func_8003FA24`): a 0-terminated list of descriptors, `+0` id, `+4` tag, `+8` count, `+0xC` element size, `+0x10` elements, `+0x24` a callback. Elements: `+0` id, halfword `+4` index, halfword `+6` flags (bit 8 = skip). Functions init elements (every pool with the id; QUIRK: s16 index), find by tag, get/set count, iterate (`0x800A4AA4`/`0x80118D10`), call one element's callback, and broadcast to pools with an id or `"All!"` (a callback returning 2 stops it).
- **Racers and tracks**: `func_800281F0` builds the 23-entry racer list at `0x800D6CD8` (`{id, 0xFF, 0}`, then `{-1, 0xFF, 0}`) from the profile's unlock mask `[0x80113E74 + 0x2C * p]` ORed with `0x22E01` (six always available), count at `0x8011A26C`. `func_80024704` sets the track selection at `0x8011A240` (circuits 3, or 2 if a save flag byte is clear; unlocked tracks = the bits below `[0x800A21B4 + c]` of a per-circuit save byte; selection clamped; left/right flags). For circuit 3 the saved-data bits byte (`0x80113680 + 0xC + 3`) *is* the flag byte `+0xF` (found by a wrong test layout; see the session log).
- **RSP task** (`func_80084C30`): the `OSTask` at `[0x801488C0]`: rspboot `0x80097FF0` (0xD0 bytes), output buffer from `0x800DB894`/`98`, data from `[0x801217B4]`, and for type 5 the F3DEX2 text `0x800980C0` and data `0x800AE1D0`.
- `strcmp` (`func_800815FC`, -1/0/1), `memset` (`func_800313D8`), a byte compare (`func_80081530`).
- **`model_error` (`func_800827C0`) only spills `a0`.** It stays unported: loader.rs checks calls to it through its stand-in double, and a compiled-in function can't have one.
- Also: `framebuffers_init` confirmed against the NOTES formula; four 28-byte records at `0x800DB8A0` (channels, **guess**) whose setters call themselves for "all four" on -1; ring allocators of 256 × 32 bytes (`0x800E0C50`) and 3072 × 64 bytes (`0x800E2C50`) that hand out entry 1 first; a 190-entry (x, y, byte) list at `0x80118958`/`0x80118C50`; a header-list merge (`func_80030A7C`: node list, "Data"/"Anim" skipped, "AltN" pointers).

### Depth-0 leaves ported in session 8 (`game::math`, `matrix`, `anim`, `misc`)
Mostly float leaves by address, drafted with the translator. What they show:
- **Maths library** (`game::math`, 0x80015190..0x80017918 and 0x800160BC..0x80016DD8): vec2/vec3/vec4 set, copy, negate, IEEE compare, add, sub, dot, length, distances, cross, scale, multiply-adds; 4x4 row-major matrices: identity, scale, translation, row scaling, row set/get, copy, `out = a * b` (both copied to a frame first, so aliasing is safe), `m = n * m` in place (`n` read in place), vec3/vec4 times matrix (row vectors), the inverse of a scaled rotation plus translation (transpose over squared row lengths). Every sum is in a fixed order the ports keep, e.g. dot = `b.z*a.z + (a.x*b.x + a.y*b.y)`. Plus a ray/plane intersection (`func_80001D34`) with a double-precision parallel band.
- **The game's asin and atan2 in degrees** (`func_80014D4C`, `func_80014F54`): odd series with coefficients in the data segment (asin: 1/6, 3/40, 15/336, 0.047446; atan: 1/3, 1/5, 1/7, 0.063235: the last terms tuned), reductions (asin through `sqrt(1-x^2)` outside ±0.7071; atan2 by octant swap), `r * 180` in f32 then `/ pi` in double, quadrant fixups at ±1e-4. Worst error against `std` 0.0037° (asin) and 0.094° (atan2).
- **Matrix stack** (`game::matrix`): 33 matrices at `0x800AEC80`, depth `[0x8009A29C]` (bound 32, signed); push = `M * top`. A second stack of **3x4 matrices** (48 bytes) at `0x80112EA0`, depth `[0x800A3FF0]`, flag `[0x800A3FF4]` (push `func_80033EEC`, pop `func_800344C8`, top as 3x4/4x4 `func_8003423C`/`80034374`). Both "get" functions re-read the depth per word (QUIRK).
- **Animation objects** (`game::anim`, **guess**): the object table at `0x800AF4C0`; objects have float keys at `[+0x11C]` (count `+0x104`), time `+0x114`, rate `+0x110`, range `+0xF0..+0xF8` (setting `b < a` hangs in `pause_self`), `+0x124` a target node whose halfword `+0xC` bit 3 is cleared for kind 8.
- **Nodes** (misc, **guess**: model nodes): flags halfword `+0xC` (`|= 3` on change), 3x4 transform `+0x1C..+0x48`; `func_80018324` initialises a header, type `0xD065` getting an identity transform.
- **Pod stats** (**guess**): `func_800321F0(p, stat, level, x)` updates seven fields by level 1..5 (`+= c*x`, or `*= b + a*(1-x)` for stats 2 and 4) and clamps them (hi first); `func_800320E0` normalises them for display. The port is table-driven (`STATS`). The ROM repeats values at addresses the code distinguishes (level-1 vs later bounds), so the test perturbs the constants.
- **Text width** (`func_800129E4`): glyph advances (`+2` of 16-byte glyphs) up to NUL or `~n`; `~~` literal, other `~X` skipped; lowercase folded for fonts whose last char is below `a`; chars from 0x97 remapped through `0x800A1C86`/`0x800A1CD8`. QUIRKs: first char 0 lets the main table override extended glyphs; a `~` before the NUL runs past the string.
- **Eased values** (`func_80033328`, `func_800334F4`): steps scaled by the frame time, a double at `0x80120BF0` (`misc::FRAME_TIME`), computed in double and rounded to f32.
- Records at `0x800D2190` and entries at `[0x8009B790]` gained float setters; the 0x800D5xxx blocks reset by `func_8000FE1C/FE78/FEF0` gained their setters (vec3 slots, -1000 markers, colour bytes from stack arguments).

### Mutant tooling for floats (session 8)
- `tools/fmagen.py FILE FUNC...` writes a fused-multiply-add mutant for every add/sub fed by a product in straight-line ports, naming the factors by a register or unmodified memory that still holds them (symbolic tracking of loads, stores, moves, `sp`). `tools/genmut.py` turns `{fn, line, nth, new}` specs into `mutants.py` patterns anchored at the function (unique by construction).
- **A fused term can be tiny next to the sum** (asin's `y^7*P3`, `y^9*P4`, atan's `t^9*Q4`): fusing changes the result only a few times per million inputs, so random tests miss it. A search over the series found separating inputs, pinned in `trig_deg.rs`. Not equivalent, just rare.
- **Double multiply-adds rounded to f32** differ from their fused form only when the two f64 results straddle an f32 rounding tie. `ease.rs` builds such inputs: it fixes the other operands and searches the frame time (a RAM double the test sets) near a tie.
- Store-only functions are checked by simulating the stores on a copy of the input and comparing all of RDRAM (slower: shrinking takes long for failing mutants).
- **Session 9 additions.** `tools/fmapair.py FILE FUNC...` handles control flow: for every product it finds the adds reading it later in the same block (or one nested in it), following it through memory (an `sw` and a later `lw` of the same `g[R] + off`, `g[R]` not rewritten), and captures the factors at the product (`let fma = (p, q);`) so loops that reload them still work; `genmut.py` entries take `"also": [...]` for such two-line mutants. `mutants.py` sets `PROPTEST_MAX_SHRINK_ITERS=0` (a mutant is caught by the first failure; shrinking whole-RDRAM checks took minutes per mutant) and retries file writes (a Windows lock once made it die with a mutant left in `math.rs`).
- **Separators by construction** (session 9). Products that feed only corners or bins whose registers are overwritten later show only when they flip a comparison or a truncation, which random inputs essentially never do. `leaves_8002EA28.rs` builds, for each culling product, a matrix with one other product in the partial sum and the compared coordinate set to exactly the unfused sum; `leaves_8003B324.rs` scans consecutive floats of `cs` until a coordinate's `fl(S * k)` rounds to `-4.5` while the exact product lies just above (only below zero at a power of two can the float spacing past the integer be finer, which a fused `+ 0.5` needs to truncate differently); `leaves_80085AB4.rs` searches bin counts. Multiplications by 1, 2, 4, 8 and 0.5 are exact, so their fused forms are equivalent (found four times).
- **Ties at signed zero.** Several `<` vs `<=` mutants against a clamp are equivalent except at `-0` vs `+0`; strategies need `-0.0` explicitly, with the other operands arranged to meet it (pinned cases where that takes several conditions).

### Depth-0 leaves ported in session 9 (`game::math`, `render`, `input`, `pools`, `anim`, `spline`, `misc`, `libultra`)
The last depth-0 float leaves, by address, drafted with the translator. What they show:
- **LU pair** (`game::math`): `func_80016260` is Numerical Recipes' `ludcmp` shape for n = 3 on 4x4-stride rows (Crout, implicit pivoting, no parity), `func_800167E4` its `lubksb`; the only caller, `func_80016A20`, inverts a 3x3 through them. QUIRKs: the machine code updates `vv[i] = 1/t` whenever the row maximum grows, and its singular test sits inside that update, where it can't fire, so an all-zero row leaves `vv[i]` as a stale stack word; `imax` is a frame word carried between columns, stale at column 0 (kept when every `dum` is NaN). With n = 3 IDO's unrolled-by-four loops and the remainder loop's repeat above the diagonal never run; the ports leave them out with `debug_assert`s.
- **Controller pads** (`game::input`, new): `func_8002EA28` turns the four `OSContPad`s at `0x800D74C0` into 0x18-byte records at `0x800D74D8` (stick clamped to ±100, one byte per button bit, the button word); presence words at `0x800D7498`; QUIRK: one shared halfword `0x800D74A8` gets every present pad's buttons.
- **Culling** (`render::func_80036A1C`): an AABB's 8 corners times the matrix at `0x80112E60` (row vectors, products precomputed into a frame table), classified per axis: x/y against `|w|`, z as behind (`w <= 0`) or beyond (`w < Z`); returns 0 culled, 1 visible, 2 all inside (with a flag).
- **Screen quad** (`render::func_8003B324`): 14 F3DEX2 commands (vertex load from `0x800A4920`, `G_MODIFYVTX` Z/XY/ST, `G_TRI2`) for a rectangle rotated about its centre, corrected for the screen's aspect when `|(H/240)/(W/320) - 1| > 0.05`.
- **Pools**: `func_8003FDCC` is a nearest-elements query (sorted insertion by squared distance, capped, skipping one element and flagged ones; `"All!"` matches every pool). The descriptor's `+4` is a flag word (bit 0 enabled), not a tag.
- **Grid**: `func_8007DA20` sets up thresholds at `0x8011C858` (`misc::GRID`) that `func_8006B304` reads to build a 3 x 8 cell mask; QUIRK: modes other than 1 and 2 read four stale frame words.
- **Spline walker**: `func_8007EE98` places a walker from a segment number (`v / 10`, the remainder as the fraction); fork segments are found among the points' extra ids; QUIRK: the search stops by setting its indices to 99999, so a point count above 100000 would carry on.
- **Rect queue** (`render::func_80087814`/`func_800879B8`): up to 31 screen rectangles queued as halfword quads at `0x80148B60` (count `0x800A6978`), drawn as `G_FILLRECT`s plus a four-rectangle border from `0x80120E10`. `func_80086178` builds a viewport; `func_80085AB4` histograms the framebuffer's red and blue channels and returns a weighted sum over red bins 2..15.
- `func_80087CB0` is `sqrtf` (`game::libultra`).
- Plus maths helpers at `0x800811C0..0x8008241C` (plane value and height, projection, closest point on a segment, point times matrix, a signed power), animation "any done" walks (`anim::func_800736AC`, `func_8007B7BC`), and small setters and clamps in `misc`.
- **Large integer ones** (session 9): render-state setters (`render::func_8003594C`: material flags and a rewrite of combiner selector bytes 1/2/8/9 to 4 or 6; `func_8003609C`: two-bit mode fields to `SetOtherMode_H` commands on `[0x80112C90]`; `func_8003D110`: a fixed render-state reset list), an unrotated screen quad with one corner moved (`func_8003B860`), the depth-buffer probes (`render::func_8000F5A0`: 8 x 8 window counts at two points, `x < -500` gives 50; depth samples for three point lists, -1000 for none; QUIRK: unbounded reads), the texture load commands (`render::func_800125E4`, by format 0..3) and the profile-record reset (`save::func_80029A3C`: working copy at `0x80113E60`, saved at `0x80113694`, 44 bytes; the default unlock mask 0x22E01).
- **`func_800827C8`** stores the word 1 unaligned at address 1: a deliberate crash (address error on hardware; the host faults in the C, the port's bounds check panics). Tested in child processes.

### Depth 1, session 10 (`collide`, `math`, `anim`, `misc`, `save`, `render`)
48 ports in six address-ordered groups (`depth1_800005B4.rs` .. `depth1_800141EC.rs`). What they show:
- **Collision query** (`collide`, **guess**): `func_80004000` sets up a sphere (centre `0x800AE908`, radius `0x800AE8E0`, `r*r` at `0x800AE8DC`) and a plane pair (normal `0x800AE948`/`960`, offsets `0x800AE954`/`58`, world copies at `96C`/`970`), mode `[0x800AE934] = 3`, callbacks `0x80003348`/`0x80002FFC`, `[TRACKED] = r*r*K`, and resets the matrix stack. `func_800038E8`/`80004704` move the query (and 28-byte point+direction records) into the space of the matrix stack's top (translation only with flags bit 1 clear, else through `func_800160BC`'s inverse); `func_80003B44` moves the result back. `func_80000B00` offers the nearest of a triangle's three edge points to the record step; `math::func_800005B4` is an edge-cross point-in-triangle test.
- **Sound request** (`misc::func_80008760`, **guess**): 8 slots of 0x20 at `0x800D2038` (`+0` -1 free / -2 pending, `+4` id, `+8` keep, `+0xC` frame `[0x80120BE8]`, `+0x10` priority, `+0x14` pitch*2, `+0x18` volume, `+0x1C` pan). A kept id refreshes its slot unless the old one is louder and from this frame; else the first free slot or the lowest priority below the request. Volume scaled by the settings bytes `0x80113685`/`86`; QUIRK: the pan (forced to 0x40 without stereo) is written into the caller's argument slot.
- **Debug menu** (`misc::func_8000CC1C`, `func_8000D5EC`, **guess**): tuning values of the selected "Test" pool element (16 clamp-adds through `func_8000C6C8`, copied to `[e + 0x1E70]`), stepping the selected tag (QUIRK: stepping down past a gap wraps to the top of the run above), settings toggles gated by `[0x8009B7D8]`. The id stack (`SAVED_WORDS`, `CURRENT_ID`...) is reset by `func_8000D9A8` from a "Jdge" pool element (QUIRK: not tested for null).
- **Text**: `render::func_80011F38` draws a glyph rectangle and grows the text box `0x800D6914`; `render::func_800141EC` sets a glyph up (colour, combine, the font's texture prologue by format 0/2, metrics to `0x800D691C..34`, `func_800125E4`).
- Other QUIRKs: `func_8000B98C` gives the identity when only the second record is selected; `func_800181BC` passes only flag `0x10` to its children (the walk stops one level down) and doesn't preserve `v0` across its calls; `func_8000B254` tests a node's type twice (the second branch unreachable); `func_80006EC0` stores `trunc(old time)` as an integer.
- Recursive functions (`func_8000E8C4`, `8000EA4C`, `800181BC`) call themselves through the C symbol, so the difftest checks the top level only, like any callee.

### Testing depth 1 (session 10)
- **The test RDRAM background is random, not the ROM image** (`difftest::background`). Constants a function or its callees read from the data segment (pi, 180, asin coefficients, thresholds) are random unless the test writes them: two `func_80014CC0` mutants survived that way. `depth1_800141EC.rs::load_data` copies the ROM's data segment (`0x80098000..0x800AE8B0`) in; earlier groups wrote the constants they use explicitly.
- **Models replay callees' C.** For thunks and loops over callees the model runs the callee's C on a copy of the state (`State::run(imports::func_X)`) with the thunk's frame and arguments, then compares the whole state (`difftest::diff_states`) or RDRAM. Callees save `s` registers in their frames, so the replay must set the `s` registers the port holds at each call (two model bugs, `func_80016A20`, `func_800141EC`).
- A callee's stack spills land in the caller's frame (`func_8000C6C8` spills `lo` to `[sp + 0xC]`, `func_8003F714` saves `s0` just below): model them to compare all of RDRAM.
- **Mutants in git worktrees** (`git worktree add --detach <scratch>/wt <commit>`, the group's files copied in, `baserom.z64` copied to its root, `RACER_GENERATED_DIR`/`RACER_N64RECOMP_DIR` pointing at the main tree, a separate `CARGO_TARGET_DIR`) keep the main tree editable while mutants run; two ran in parallel. **Sync with `cp`, not PowerShell `Copy-Item`**: `Copy-Item` keeps the source's timestamps, cargo saw nothing newer than its last build and compiled the test against the old `game`, and a whole run reported "caught" for build failures. **Check the unmutated baseline line of every run**: a crashing baseline (a NaN reaching the C) makes every "caught" meaningless.
- `tools/tidy_draft.py` turns a draft into port style; `tools/stage_ports.py` stages one group's lines of `lib.rs`/`functions.txt`/`imports.rs` when later groups are already in the tree (a module holding several groups is staged from a saved copy with `git hash-object -w` + `git update-index --cacheinfo`).
- `hi`/`lo` are locals in N64Recomp's C: ports write `let (lo, _) = multu(..)`, and docs don't list them as leftovers.

### Depth 1, session 11 (`misc`, `input`, `heap`, `anim`, `pools`, `channels`, `render`, `save`, `spline`)
50 ports in five address-ordered groups (`depth1_800290A4.rs` .. `depth1_800454A8.rs`), `0x800290A4..0x8004F254`. Left for later (large): `func_80012BF0` (0x11D0 bytes), `func_80014568` (0x730), `func_8003BAB0` (0x1660, float). What they show:
- **FCR31 idiom** in four more functions (`func_800290A4`, `8002C780`, `8002CC28`, `80047A78`), all through `fpu::to_unsigned_s`: each restore follows its idiom directly. In `func_800290A4` the save (`cfc1 t9`) sits in both arms of an `if`, and both arms reach the `ctc1` with the same FCR31, so one call covers them.
- **Fade and HUD** (`misc`, **guess**): `func_800290A4` lowers colour -103's alpha from 255 (`[0x800A2604]` by `850 * dt`), then turns it off; `func_8002C780`/`8002CC28` move two levels each (`0x800A2654..60`, `±s * dt`, clamped to `[0, 254]`) and lay out records through the setters `func_8000A920`/`AA04`/`AAC0`/`AB24`; `func_80047A78` is a two-record gauge from the counter `[0x800A4BB8]`.
- **Button words** (`input::func_8002ECA0`, `BUTTON_WORDS` `0x800D76F0`): per pad, held `+0`, pressed `+0x10`, released `+0x20`, stick x/y floats `+0x30`/`+0x40`. Bits 0..13 are record bytes, bits 14..23 stick tests against the doubles `0.3, -0.3, -0.2, 0.2` at `0x800A9FA8..90` (bands between 0.2 and 0.3 are bits 20..23). `misc::func_8004E0A0` feeds them through `func_8004E488` into the menu state `[0x800A4B94 + 4i]` and directions `0x800A5208`/`5218`.
- **Pool messages** (`pools`): one-word or struct messages sent through `func_8003F99C`/`8003FA24`: `"Paws"` (`misc::func_8002F0EC`), `"Qery"` with an answer word (`func_8003FB34`), `"Aloc"` to the first element whose `+6` bit 8 is set (clearing it, `func_8003FBD4`), `"Free"` to each element with the bit clear (setting it, `func_8003FC94`/`FD7C`), `"NAsn"` to `"cMan"` elements (`misc::func_8004F254`). So bit 8 of `+6` reads as "free".
- **Channels** (`channels`): `CURRENT` `0x800A290C` (the entry each channel plays), `ENTRIES` `0x800A2870` (13 entries of 12 bytes). QUIRKs: `k >= 13` hangs in `func_800319F4`/`80031AB0` (tested in a child process); `func_80031BBC(-1)` stores before `CURRENT`.
- **3x4 matrix stack** (`misc::MTX43_STACK` `0x80112EA0`, four rows of three floats, which the ports' docs call 4x3; depth `MTX43_DEPTH` `0x800A3FF0`): reset (`func_8003483C`), to ring `Mtx` entries (`func_80034948`), and `func_80034E20`: `gSPMatrix` of the matrix below the depth, then `gSPForceMatrix` of its product with the 4x4 at `0x80112E20` (QUIRK: a camera offset `[0x800A3FDC]` is subtracted and added back, and the round trip rounds). `render::DL2_HEAD` `0x80112C90` is the list these and the material functions append to.
- **Materials** (`render::func_80035BF0`, `80036314`): othermode, combiner (16 bytes at `+6`, in `gDPSetCombineLERP` order), prim/env/fog/blend colours, each only if it differs from a cached copy at `0x80112DE4..` (which these functions read but never update), then the texture load (`gSPTexture`, `LoadBlock`, `LoadTLUT`, seven tiles).
- **Others**: `save::func_80039178` is **crc32** (MSB first, poly `0x04C11DB7`, init and xorout -1; checked against a bitwise CRC); `spline::func_8003A5D0` evaluates a segment (weights `(t^3, t^2, t, 1) × B` for six bases at `0x800A4750..`, type 0 with four points, other types a point and its handles); the scene root `0x8011A288` has a 151-entry child list at `0x8011A2A8` (`func_80046974`, cleared by `80046764`, pruned by `80046870`); `func_8004BAC8` builds the track-select grid (QUIRK: a medal re-initialises the record and loses its colour).

### Testing depth 1 (session 11)
- **Callees save callee-saved FPRs too.** `func_800344F4`/`80034650` save `f20`/`f22` in their frames; at those calls `func_80034E20` holds matrix entries there, so the model has to set them before replaying (as with `s` registers). The first model mismatch was that, not the port.
- **Ties need constructed values**, again: stick thresholds as the f32-rounded doubles (a stick of 20 or 30 meets them exactly; the ROM's doubles never are), levels of exactly -0.0 (`s = ±0`, `dt` of the other sign), `d.y == ±lim` with integers. Each was a surviving mutant first.
- **An answer nobody writes**: `func_8003FB34` returns a word only its callback could set, and the verified callback doesn't. A constructed case places the element in the caller's frame so the callback's `+0x14` increment lands on the answer word.
- `append(&mut w, [..reads of w..])` doesn't compile (two-phase borrows don't cover it): hoist the words. Nested unboxed strategies (`uniform4` of tuples holding `uniform16`) overflow the test thread's stack: box them.
- `mutants.py` marks mutants that crash the test binary `caught/abort`; with a passing baseline those are real catches (the port reads a wild pointer).
- Equivalent mutants this session: a no-op `& 0xFFFFFF` (`func_80035BF0`), `min(h, 0x7FF)` against `slt 0x800` (`func_80036314`), and stores `func_80018324` already makes (`func_80045DA0`/`45E80`).

### Depth 1, session 12 (`misc`)
36 ports in five address-ordered groups (`depth1_8005058C.rs`, `depth1_8005C210.rs`, `depth1_800689A0.rs`, `depth1_8007B06C.rs`, `depth1_800672D4.rs`), `0x8005058C..0x8007EE4C`. What they show:
- **Camera transition** (**guess**): six 4x4 matrices at `0x80118D60`, `DA0`, `DE0`, `E20`, `E60`, `EA0`, translation rows at `+0x30` (so the vec3 at `0x80118E10` is `t(DE0)`). `func_8005058C` saves `E60 = E20` and `DA0 = D60` (unless its fifth argument is set), sets the targets `t(DE0)` and `t(EA0)` and the mode halfword `[0x800A4BC0]`; `func_8005065C` moves `t(E20)` from `t(E60)` toward `t(EA0)` and `t(D60)` from `t(DA0)` toward `t(DE0)` by `s = t / T` (state at `0x8011AC24`: two deltas, `t`, `T`; `T` is 0.5, or the ROM's 0.3 when `|dx|, |dy| < 500` and `[o + 0x38] == 1`), then saves again and toggles `[0x800A4BC4]`.
- **HUD records**: `func_80056844` lays out records 0..13 and 25 (two layouts by `flags & 1`, a slide `90 h` by `flags & 2`/`4`), `func_80056464` record 26, `func_80057ED4` record 23 plus a screen rectangle, `func_80057F48` hides 27..34, or 35..42 with two players when `k` isn't the second. Positions are computed at run time from float constants, some through frame round trips (`sw` of an `i16`, `lh` of the low half back).
- **Racers and steering** (**guess**): racer records of `0x88` bytes from `[0x8011B1B8]`, the players' at `[0x8011B1BC]`/`[0x8011B1C0]` (`func_8005C210` sets their markers through `func_8000FEAC`, `-h` for the players when `[0x800A52BC] >= 2`). `func_80063EF4` turns the heading `[o + 0x68]` toward `atan2(-d.x, d.y)` at 90 degrees per second outside a ±5 degree band; `func_8006D7F0` steers `[o + 0x1F0]` away from the nearest `"Test"` pool element (`func_8003FDCC`, skipping `o` itself); `func_8006B9C8` is the closest approach of two points moving in 2D (`t` clamped to `[0, 1]`, -1 when parallel).
- **Pod physics** (**guess**): `dt` is the double at `0x80120BF0`, narrowed where it is used in f32 (the float at `0x80120BF8`, read by `func_8005065C` and `80063EF4`, is probably its f32 copy). `func_800689A0` a boost charge `[o + 0x1A8]`; `func_800672D4` the engine step (thrust `[o + 0x1B4]`, force `[o + 0x1B0]`, a `"Hitt"`/`"Botm"` message to the pod's own pool element); `func_80068410` the speed limit (a saturating curve of the rate `[o + 0x1A4]`, two constant sets by bit 3 of `[[o + 0x1E70] + 8]`); `func_80066144` four ground-contact points (offsets from `0x800A5CA0 + 0x6C k`, rotated by `o + 0x20..0x40`, projected on a plane, one matrix each at `o + 0x1290 + 0x40 i`); `func_80079714` a rate-limited value (`func_80073C58`); `func_80075A3C` pushes a point out of a slab of two planes.
- **Node trees** (recursive through the C, like the session-10 self-calls; type `0x3064` a material node, bit 14 a group, `0xD065` a transform): `func_8007531C` collects up to 10 distinct materials (by `[mat + 8]`) into `0x8011C8B0` (count `0x8011C8D8`); `func_80075490` hands them out round robin (index `[0x800A66C4]`, count `0x8011C8DC` below 5; its `div` needs a nonzero count); `func_8007B430` finds the first material with a texture `[mat + 0xC]`; `func_8007B544` sets the animations (`func_80006D5C` kinds 8 and 9) of transform nodes; `func_8007BB28` gives a node a transform from a pool of 50 (`0x8011CA58`, nodes `0x8011CB20 + 0x58 i`).
- **Other**: `func_80055AEC` sets a texture's RGBA5551 alpha bits by `R - B < trunc(-242 + 492 level)` over 256 pixels (unrolled by four; the copies' registers as a table, `ALPHA_COPIES`); `func_80053220` the buttons pressed by the pad that controls the menu (`0x800D7700` = `BUTTON_WORDS + 0x10`); `func_8005B2D0` an activity test with a coordinate box; `func_8005EE18` reads a level's `"Data"`/`"LStr"` light points.
- QUIRKs: `func_8007BB28` with a full table uses `T[50]`, node 0's first word; `func_8005D10C` sets light-rig entry 4 twice (entry 7 never); `func_8005EE18`'s scan for the -1 word is unbounded.

### Testing depth 1 (session 12)
- **Callees read data-segment constants too**: atan2 (`func_80014F54`) reads its series from `0x800A87C0..`; on the random background a NaN reached a guarded op in about one run in five and aborted the whole binary (only the translated run showed it, since proptest seeds each run). `func_80081700` reads `0x800ADCB0`. Load the data segment (`load_data`) whenever a callee might read constants.
- **The background pattern is the same in every case**: the HUD record table's flags were identical in all 256 cases, so turning off record 14 instead of 13 went unnoticed. Randomise the regions a function writes into (`randomise_memory(seed, RECORDS, ..)`).
- **NaN inside recursive C calls**: a model guards the top level only; children run the C. A NaN `s` in `func_8007B544` reached a negation two levels down (and a node reached twice sees the NaN rate the first visit wrote): keep NaN inputs to cases that stay in the domain (here, no animation objects). The same for a callee's own divisions (`func_80081700`'s `0 / 0` at `a = dt = 0`): check them before replaying.
- **Sign-only sums need separators by cancellation**: in `func_8006D7F0` the sums only choose a branch. For each product, a case where the unfused sum is exactly 0 (the other term is `-fl(product)`, arranged through the geometry) and the fused one is the product's rounding error, its sign searched to the side that flips the branch. Five were needed.
- **Fused `a * b + c` with a truncation or a binade**: fused and unfused agree when the product is exact or `c` is a multiple of the product's ulp; `6 (1 - t) + 0.5` differs only where the product rounds to a coarser ulp than the sum (`|6 (1 - t)|` in `[4, 4.5)`, `t = 1.67`). `trunc(-242 + 492 level)` separators are levels putting the sum just across a multiple of 8. All found by exact searches.
- **More constructed ties**: `-0.0` results (`a == c` gives `t = -0`), a threshold written equal to the computed value (`K = n`), `e == F` through `r = 1` so a step leaves the value unchanged, identical planes (`A = B`), `s = 0` pushes, `h` stepped by ulps until `a - h` is exactly the boundary, marker 23722, whose position triple covers the racer base word.
- **A "caught" is only meaningful if the filtered tests pass unmutated**: a new pinned test that failed on its own made mutants look caught. Rerun the baseline after every test change.
- Shell: `cd X && (A) & (B) & wait` backgrounds the `cd` with `A`, so `B` runs in the old directory; start each worktree's run as its own command.
- Equivalent mutants this session include: `<` vs `<=` where the tied values store the same bits (clamps to the compared value, `1 < t` storing 1.0, `K < x` storing `K`), products by 0.5 and by ±1 fused, a first store overwritten by a second, reloads that equal the register (callees that leave it), and a sign test only reached for `|e| > 5`.

### Depth 1, session 13 (`misc`, `math`, `render`, `libultra`)
All 18 regular ready depth-1 functions in two groups (`depth1_8008035C.rs`, `depth1_80083D80.rs`), the large `func_80014568` (`depth1_80014568.rs`), and, once OS work made them ready, `func_80006FE4` and `func_800811DC`. What they show:
- **Node trees** (more of session 12's walks; types `0x5064` group, `0xD064`/`0xD065` transforms, `0x5066` weighted, `0x3064` material): `func_80082C80` a node's world matrix (local 4x4 of the 3x4 at `n + 0x1C`, with bit 4 of `[n + 0xC]` a pivot at `q + 0x4C`), `func_80082FA4` the bit-15 nodes on the path to a node (with `max` and a `found` word), `func_80083190` the product along such a path, `func_800833B4` sets weights `[n + 0x1C + 4k]` (first 0.0, terminated by -1.0) and `func_800844C8` reads them back (the last key below 20). `func_80083D80` finds the first `0x3064` box and transforms it by a global 4x4 at `0x80120D40`.
- QUIRKs: `func_80082C80`'s `0xD064` pivot pointer is the uninitialised frame word `[sp + 0xD4]` (below a transform node it is entry `[2][3]` of the callee's copy of the parent's `L`, i.e. 0, so a `0xD064` child with bit 4 reads near address 0: outside the domain, tests keep bit 4 for the top node only); `func_80083190`'s first pivot comes from `[sp + 0xDC]`, also uninitialised; `func_80083D80`'s global matrix keeps the transforms of subtrees searched without success.
- **Camera records** (**guess**): four of `0x170` bytes at `0x80120DF0` (`func_80086730` sets `+0x134..0x144` where positive, then `func_80085F78` recomputes `+0x154` from `45 / [p + 0x134]`, a field of view; `func_80087754`/`800877AC` set a field of all four). **Lights**: `func_80086A20`/`80086B8C`/`80086CA0` fill light slots from float colours (truncated to halfwords) and a direction scaled to length 120, or `(0, 0, -1)` below a ROM threshold.
- **Text**: `func_80014568` draws the current glyph (`0x800D691C..34`, through `func_80011F38`) at `(x - w / 2, y + h / 2)` with black copies first: eight neighbours for `'o'`, `(+1, +1)` for `'s'`, four sides for `'f'`; `[0x800D6938]` is the "colour sent" flag that `func_80011F04` clears. `func_80012BF0` (the text parser itself, 0x11D0 bytes, two jump tables, frame halfwords as glyph state, uninitialised frame reads) is drafted but not ported.
- **Maths** (`math`): `func_80081814` splits a 4x4 into translation, unit rows and row lengths; `func_80081948` composes one; `func_80081BE8` is a side test of three cross products on the dominant axis (0 when `n1 x n2` is zero).
- `func_800811DC` is the game's 64-bit tick count: `osGetCount`, a high word `[0x800A675C]` bumped when Count is below the last value `[0x800A6760]`, and `__ll_lshift`.

### Testing depth 1 (session 13)
- **Separators found at test time.** `func_80080408` truncates `fl(10 x) - c`; fusing shows only where the two roundings straddle an integer. With the ROM's positive `c` they exist too (double rounding into a coarser binade: about 1 in 2000 near `-n / 10`); the test searches for them near `(c - n) / 10` for the ROM's constant (read from baserom.z64) and two written ones. A first claim that none existed for positive `c` was wrong, and a brute-force check showed it.
- **Exact ties by construction** again: thresholds written equal to a computed magnitude (`func_80081BE8`'s `K < |c|`, `|d| < K2`), zero vectors on the dominant axis (`p1 = p0`, `p2 = p0`) with a non-positive threshold, a direction's length equal to the light threshold.
- **Aliasing that only one placement reaches**: `func_80081814`'s `r[i][3] = 0` before the load of `m[i][2]` shows only with `r = m - 4`; `func_80088050`'s re-read of `to->next` only with `to = ln + 4`.
- **Recursive walks under bounded floats**: models check NaN at the top level only, and the C children run unchecked, so matrix entries stay small enough that every product chain is finite (`unit()` in `depth1_80083D80.rs`, whose global matrix multiplies every transform visited).
- **Line-number mutants**: `func_80014568` repeats the same line text in every mode block, so its mutants are given by line number (a scratch `linemut.py` computes genmut's `nth`).
- Equivalent mutants left out: `func_8008035C`'s `<` vs `<=` against the 1.0 cap (the capped value is 1.0 either way), the abs helper's `<` vs `<=` at `-0`/`+0`, `func_80082FA4`'s found test before the children (always 0 there), `func_80088500`'s result register (equal on both paths), `func_800811DC`'s carry (the shift by 32 leaves the low word 0).

### OS work, session 13
- **CP0 Status** (decision above): `__osDisableInt`/`__osRestoreInt` ported over the runtime hooks; the oracle keeps Status in `status_reg`; the translator handles `cop0_status_read/write` (and splits the address comment N64Recomp leaves on the `cop0_status_write` line).
- **OS group 1** (`libultra_80087FC0.rs`): 13 pure libultra functions, by shape `alHeapDBAlloc` (80087FC0), `alUnlink` (80088020), `alLink` (80088050), `alHeapInit` (80088110), the audio parameter free list (push 800884E8, pop 80088500, head `[[0x800A6990] + 0x2C]`), microseconds to samples (800883F8), a `0x14`-byte record initialiser (80095AA0), an s16 setter (80088B00) and four empty functions.
- **osGetCount** (plan item 3, the first hardware double): `difftest::hw::install_count`, a contract (doubles.txt). The k-th call of a run gets the k-th injected value, the same in the C and Rust runs (`oracle::doubles::calls_in_run`). The oracle build now also stubs the functions recomp.toml ignores (no C, not in funcs.h), so they can have doubles.
- Not done: `osSetIntMask` (`func_80090500`) and `osAiGetLength` (`func_800883E0`) read or write device registers (`0xA430000C`, `0xA4500004`) outside RDRAM, so their C can't run in the oracle: hardware doubles, like osGetCount. At the end of session 13, 98 OS-range functions with generated C are ready (all callees verified), most of them small and pure.

### Depth 2, session 14 (`math`, `collide`, `anim`, `misc`, `heap`, `pools`, `channels`, `render`, `save`)
39 depth-2 functions in seven address-ordered groups (`depth2_80000D80.rs`, `depth2_80004160.rs`, `depth2_8000EEE0.rs`, `depth2_80016F0C.rs`, `depth2_80029494.rs`, `depth2_8003398C.rs`; `80004160` alone), `0x80000D80..0x8003F974`. What they show:
- **Collision query** (`collide`): `func_80001E80` tests the query's ray against a triangle (face sign `e = n . v` picks the front or back flag word `[0x8009A274]`/`[0x8009A278]`, then ray_plane, the tracked time, point-in-triangle) and records the hit in `TRACKED` (with `-n` for a back face); `func_80004160` applies the tracked hit to a sphere: `p` pushed out along `N`, a short path when `(D x s) x s` is shorter than 0.01, else two circle points `B`, `E` and the sign of `(B x D) . (E x D)` pick a projection onto the hit plane or a back-off along `D`. `math::func_80000D80`: a line through two points meets a plane.
- **Animation tracks** (`anim`): `func_80006120`/`80006200` drive a node's translation and scale from a vec3 track, blended by bit 29 of `[o + 0x100]` with a second sample at `f32([o + 0xEC])` by `w = [o + 0xE4]`; `func_8000651C` drives a node halfword wrapped into `[0, L]`. QUIRK: its blend uses the vec3 sampler, whose 12-byte result overwrites the float sample with its `y`. `func_8003398C` starts a list of objects (range, flags by mode, time or blended time).
- **HUD and markers** (`misc`): `func_8000EEE0` places a record scaled about the screen centre with alpha `u(t * 130)`; `func_800105DC` (40 flagged points, two record lists of ten) and `func_80010B34` (the tracked points) project points (`func_8000EBE8`), test them against the screen, compare `j = trunc((h[o + 0x1C] + zw h[o + 0x14]) * 256)` with a decoded handle, and place records sized by `100 / w` capped at 2. `func_80010B34`'s `d < 400` test is dead (both sides store the same word). `func_80031134` sets up the HUD entries, entries 7..31 from the `"cMan"` pool's elements in tag order.
- **Rotations** (`math`): `func_80016F0C` splits a 4x4 into translation and three acos angles (double thresholds 0.001), `func_8001723C`/`8001734C` build a rotation from three angles (4x4 rows or a packed 3x3), `func_800175E0` a rotation about a unit axis (`z` past +-0.999 as a plain z rotation), `func_800179EC`/`80017AC0` planes (a triangle's; a normal through a point). `func_800349C4` (`misc`) is the model-view matrix: the 4x3 stack top (camera-relative while used) times the view at `0x80112E20`, into `0x80112E60`.
- **Camera** (`misc::func_8002B3C8`): a target by a jump table (node pairs, or a racer's table row `0x800A3200 + 52i` through a double multiply-add), then a transition (`func_8005058C`) by the mode `h[0x800A4BC0]` or the eye moved with its offset.
- **Heap, pools, channels**: `heap::func_8002FEE4` is heap_alloc (unaligned; unsigned test against the bytes left, so a negative free count lets anything through), `func_80030C08` carves a 64-aligned buffer sized by the RDRAM size `[0x80000318]`; `pools::func_80030298` places a pool on the heap and sends `"Load"`; `channels::func_80031924`/`80031B70` stop or start an element's channel entry by bit 26.
- Sound helpers (`misc`): `func_80008B14`/`80008B68` (request if audible / at least volume 1.0), `func_800091B0` (a sound's timing by kind); `func_8000D90C` the debug page's edit dispatch; `render::func_80038C3C` the render-state reset; `save::func_8003931C` a save block's crc32.

### Testing depth 2 (session 14)
- **A wrong model, caught by the C**: `func_80004160`'s first model read `r` and `h` from their home slots in the input state, which only the function's own spill fills; the model must take register arguments from the registers. A model that steers the C down another path than its own can also feed the C a NaN (here `sqrt` of a negative `T`) and abort the binary.
- **Coincidences that hide a flipped branch**: the `dd` separators of `func_80004160` first used `h - u = 2 sqrt(T)`, which makes both branches scale `N` by -1.0; a flipped branch then changes nothing. Check that the two sides of a separated test really differ for the case.
- **Sign tests with no separators**: `fg = F . G` in `func_80004160`: `Y = (D x s) x s` lies in the plane of `s` and `D`, so do `B` and `E`, and `F = B x D`, `G = E x D` are both parallel to `s x D`. The products `F_i G_i` share a sign unless `G` (or `F`) is rounding noise; a brute force over about two million `u` around 197 zeros of `fg` found no fused sum of another sign (47 exact unfused zeros, none flipping). Argued equivalent, not proven.
- **Double multiply-add rounded to f32** (`func_8002B3C8`'s `f64(T) * D1 + D2`): constructed by cancellation: with `p = fl(t D1)` and `D2 = m - p` for an f32 midpoint `m` in a lower binade than `p`, the unfused sum is exactly the tie (rounds to even), the fused one is `m` plus the product's error, more than half an ulp of `m`; searched until that side is the odd neighbour. A midpoint in `p`'s own binade doesn't work (the error is below half an ulp of `m`).
- **Truncated fused sums** again (`func_8000EEE0`'s `hw + dx * k`, the markers' `j`): separators searched at test time; for `j` the scene is affine (`w = 1`, `zw = p.z` exactly) so the search can place `zw`, and the decoded handle is set to the larger of the two `j`s.
- **Int-to-float rounding**: a second time `f32([o + 0xEC])` only rounds past 2^24, so the track strategy got keys and times there (16777219 rounds to 16777220 to nearest, 16777218 toward zero).
- **Callee-saved FPRs at deep callees**: `func_800349C4` holds view entries in `f20`..`f30` at its call; the callee's callees save them, so the model sets them before replaying.
- **Ties in double thresholds**: `func_80016F0C`'s 0.001 doubles can't tie an f32 length; the test writes them as 0.5 (or the doubles next to it) with `l = 0.5`.
- Equivalent mutants this session: `func_8000651C`'s limit re-read in the first loop (the limit can only change through its own store, i.e. `t = n`, and then the loop isn't entered), `func_8000D90C`'s `a1` high half for page 1 (`func_8000CC1C` overwrites `a1` after moving its low word), the markers' size thresholds (both sides cap at 2.0), products by the zero `z` of `V` and `W` in `func_80016F0C`, its `1 < q` at `q = 1` (`acos(1)` is exactly 0.0, the other side's value), the three fused `fg` products above, and `hw.rs`'s first `at` (masked away).

### Depth 1, session 15 (`misc`, `render`)
- **The text drawer** `func_80012BF0(s, font, page)` (`depth1_80012BF0.rs`): the parser of the strings `func_800129E4` measures. It loads texture page `p` (`page`'s low half, `func_800125E4`), walks `s` from the cursor `0x800A1CD0` (s16 `x`, `y`; `x0` the line start) and draws through `func_80011F38` only the glyphs whose record page byte (`+0`) is `p`; at the end `E7000000 0` (pipe sync) and the end position at `0x800A1CD4`. Glyph records (16 bytes): `+0` page, `+1` tile (font format `[font] == 0` only), `+2` advance, `+4` `oy`, `+6` `ox`, `+8` `s` (-1: none), `+0xA` `t`, `+0xC` `w`, `+0xE` `h`. Font: `+0` format, `+4` page count, `+8` page images, `+0x4C` line height, `+0x5A`/`+0x5B` first/last character, `+0x5C` glyphs, `+0x60` extended (accent) glyphs.
  - Escapes (letters through the table at `0x800A86E0`, digits `0x800A8754`): `~0`..`~9` a colour from `0x800A1CA8` (`func_80011F04`, then `FA000000` and the colour appended); `~b` counts segments (`K = [0x800A1CA4]`, ROM 0: `K < 0` draws nothing, the walk stops past segment `K`, with `[0x800D6910]` only segment `K` is drawn); `~k`, `~o`, `~s` toggle a four-side outline, an eight-side outline and a shadow (outline, then shadow, then four sides: `func_80014568`'s `'f'`, `'o'`, `'s'` shapes); `~p` all off; `~c`/`~r` centre or right-align the rest of the line by the width in the *selected* font `[0x800A1D8C]`; `~n` newline; `~t` a literal `~`; `~~` nothing; any other `~e` draws `e` (the width function skips it).
  - Accents: `c >= 0x97` maps through `[0x800A1C86 + c]` to the pair `(g, d)` at `0x800A1CD8` (ROM pairs `(accent, base letter)` or `(n, 0xFF)`); the accent's effect is drawn at once (no page test), then `d`, then the accent at the same place.
  - QUIRKs: `fp`/`s7` (the glyph's `ox` and tile) are loaded from the uninitialised `[sp + 0xF6]`/`[sp + 0xEA]`, and the glyph slots `+0xEC..+0xF4` are uninitialised until a glyph is found; a missing glyph keeps the previous one current and its page reads -2 (so `p == -2` draws the stale glyph); the accent's page slot defaults to -5 and is compared at every character (`p == -5` redraws stale or uninitialised accent slots); a `~` before the NUL runs past the string.
- **A textured screen rectangle** `render::func_8003BAB0(gfx, tex, img, x0, y0, x1, y1, px, py, s, t, dsdx, dtdy, flip_s, flip_t, sn, cs, flags)` (agentB, `depth1_8003BAB0.rs`; 0x1660 bytes of mostly integer display-list packing): the width rounded up to the size's texel group; nothing outside the clip box (words at `0x80114540`); with flag bit 22 a corner point clamped to the box; corners to quarter pixels, clipped (a clipped `x0` advances `s`, a clipped `y0` decreases `t`); a `gDPLoadTextureBlock`-style load by size (`lrs` capped at 0x7FF), skipped when the image is the last loaded `[0x800A48D0]`; then a TEXRECT, or a quad through `func_8003B324` (rotated) or `func_8003B860` (a corner moved). QUIRKs: for sizes above 3 the width mask is the uninitialised frame word `[sp + 0x160]`; a clamped corner is scaled by 4 twice; without bit 22 the corner-point frame words are uninitialised and written back unchanged; the clipped `t` is decreased where `s` is increased. Nine equivalent mutants (rounding constants and cap tests hidden by the width rounding) checked by brute force over 59.5 million width/height pairs.
- `func_80007FC8(handle)`: a handle's bank (`func_80007CE4`), its first `ALInstrument` (`+0xC`; sound count s16 `+0xE`, sounds `+0x10`), `alSndpAllocate` (`func_800894D0`) on the player `[0x8009A2BC]` for sound `j = handle & 0x7FFF` if `j` is below the count (signed), else -1.

### Depth 2, session 15 (`render`, `spline`, `misc`, `math`, `anim`, `heap`)
Fourteen groups, `0x80030B90..0x800834F0`, by test file (agentI's merged at the start of session 16). What they show:
- `depth2_800366DC.rs`: `render::func_800366DC` the reflection-mapping LookAt (axes from the camera-relative stack-top translation, fixed axes by ROM floats `0x800AAAE0..E8`, bytes `trunc(min(128 k, 127))`, two `G_MOVEMEM`s); `render::func_80038950` `func_80038C3C`'s reset into a caller's list `[dl]` plus fog (`gSPFogPosition` shape from `0x800A3D4C`/`50`, colour `0x800A3D44`) unless bit 6 of `[0x800D697C]`, lights unless bit 5 (re-read after the fog); `spline::func_8003AE64` advances a spline walker: `d = f32(f64(speed) * frame time)` if the direction's end flag is clear, whole steps forward while `1 <= t` / back while `t < 0` (`func_8003ABA0`), clamp to `[0, 1]`, evaluate (`func_8003A5D0` flags `0xB`), `+0xC` = the tangent's length.
- `depth2_800408D0.rs` (agentB): `misc::func_800408D0` a light slot from a record (two 13-word slots at `o + 0x330`/`+0x364`, colour bytes through IDO's unsigned conversion, flag bits 2..4), then `[o + 0x2E4]` flags and `[o + 0x398] = f32(dt / 0.5 + 1)`; `misc::func_80042BB8` a pulsing marker (phase `0x800A4AF0` advanced by double multiply-adds of the frame time, wrapping to -1 past 1; a node's colour and a flattened, scaled frame); `misc::func_80044A7C`/`80044CD8` links and bars between pairs of node-path translations (six entries, `func_80083190`; `K` at `0x800AAD08`/`0C`); `render::func_80046330` fog and the default light by mode (9..0x12, 0x13); `render::func_800479A4` lights 0 and 1; `anim::func_800467F8` clear the object table, then the animations of each of the 151 block pointers at `0x8011A508` into `0x8011A768`.
- `depth2_80048F74.rs` (agentD): `misc::func_80048F74(n)` a group's draw order (**guess**): objects split by a facing test `0 < s cos(a)`, ids and keys into frame arrays, two "sort" passes that swap ids but never move the keys (QUIRK), then matching slots of `0x8011A2A8` replaced in order; frame QUIRKs: keys past the five ROM defaults are the frame's other words (spills, the cosine/sine outputs, one uninitialised), `I[5]` is `n`'s home slot (overwritten before its re-read for `count >= 4`); domain `count <= 12`. `func_8004A780`/`8004A7F8` clear/set node flag bits 0-1 (all objects of `0x8011A508`; `o`'s two nodes, camera mode 5 reset); `func_8004E034(t, d) = d sin^2(90 t / d)`; `func_8004E4F4` the selection screen layout (carousel radius 256, presets, a two-column grid; QUIRK, **guess** a slip: B records get A's copied position); `func_800503E8` a camera transition to preset `k` (`0x800A4C00 + 32k`).
- `depth2_80050C00.rs` (agentE, `misc`): `func_80050C00` moves a point toward a target (top speed `K T dt` with `K = [0x800AB354]`, acceleration `+2000 T dt`, both scaled by kind constants `0x800AB358..60`; braking within `min(6m, |t - r| / 2)` as `sqrt(L / a) a`; arrival at `L <= 1` or on overshoot returns 1); `func_800513E0` the camera point `0x801195F0` (fixed points, or `A + 60 (c + 3n)` from the preset entry, z by `[o + 0x38]`); `func_800519C0` racer stats with and without one part changed (an upgrade preview; QUIRK: `slot` unchecked, 8..12 write conditions into levels); `func_80051C80` a one-time reset (object table, channels, five pools freed); `func_80052060` the first player's spline value or -1; `func_80053300` a menu option cycled on button 0x40; `func_8005B764` the menu buttons unless the `"Jdge"` element's flags say no (jump table; domain: the element exists).
- `depth2_80052208.rs` (agentG, `misc`): `func_80052208(o)` race positions and gaps: ranks the `[o + 0x1BC]` racer records at `[0x8011B1B8]` (0x88 bytes) by their figures (`func_800521C0`; finished racers re-figured by `func_80052134`), writes the rank halfword `+0x5C` and in each pod the gaps to the leader `+0x128`, a reference racer `+0x12C`, the players `+0x130`/`+0x134` (-100.0 without P1), keeps the three nearest each player and sets pod bits 15/16 by `f32([o + 0x1C8]) - K`. QUIRKs: the players' figures and indices are frame words read before written (a player absent from the records uses them uninitialised); the bit tests read figures already zeroed (`0.0 < f32(laps) - K`); the figure array is unbounded (domain `n <= 12`).
- `depth2_80030B90.rs` (agentD): `heap::mask_buffer_init` (`func_80030B90`) the twin of `func_80030C08` (`[0x80114528]` = the 64-aligned cursor, cursor `+= 480 w + 0x40`, `w` 320 or 640 by the RDRAM size); `misc::func_80080A1C` a lap progress step (**guess**: spline value into `+0xE0`, a frame-time timer, wrap and backward-crossing tests against ROM floats `0x800ADC70..7C`, 1 when a lap completes); `func_80083134` a path search with `[path] = 0` when not found; `func_80084BDC` a point and a direction through a path's matrix (inherits `func_80083190`'s pivot QUIRK: here the word `sp - 0x64` at entry); `func_80086EB4` camera record `i`'s viewport, scissor (rectangle scaled by the screen size halfwords over doubles, `trunc(f32(trunc(x s)) * 4) & 0xFFF`) and `G_MW_PERSPNORM`, then the projection.
- `depth2_800834F0.rs` (agentH, `render`): `func_800834F0` a tapered tube under a node tree (**guess**: a flame or beam): a 64-entry sine table at `0x80120C40` built once (flag `[0x800A6890]`); bit-14 nodes recurse through the C; a `0x3064` node gets `t = 1 - (y/z)^2` (0 if `z <= y`): below `[0x800ADD10]` six template vertices and five template commands, else 27 vertices whose rings 1..7 are shaped from the sine table and `r t`, a G_VTX of 27, 24 G_TRI2, G_ENDDL. IDO's unrolled copy loops keep the C's registers; their untakeable branches are folded.
- `depth2_80060030.rs`: `render::func_80060030` the default light; `misc::func_80060C6C` show/hide the node `[0x8011AC80]` by flag bit 2 (`func_800181BC`'s `+4 |= 3` / `&= -4`) with bit 1 of `[0x800D6980]`; `misc::func_80062C80` an object's nodes hidden/shown by state `+8` and kind `+0x14` (a pending count `+0xB4` added to `+0x68`); `misc::func_80062E14` an element's messages (Aloc/Free/Modl 1, Load/RSet free); `misc::func_80063B60` turn toward a target (move along `d` by `130 * [0x80120BF8]` until the cosine at `[0x80118D90]` between `[0x80118E50]` and `p` reaches 0.5, at most 40 moves, then `func_80033878`); `misc::func_80064E90` hide an object's nodes, clear its pointed word, free it.
- `depth2_80065690.rs` (agentB): `misc::func_80065690` a five-node element's messages (nodes from the table `[0x8011C840]` by the halfword `+4`); `func_80065810` a `"Smok"` puff (scale matrix, position, kind-dependent velocity and ROM constants `0x800AD468..`); `func_80065CD0` two angles in degrees (`acos(a . c) - 90` and a signed `acos` from `b x (c x a)`); `func_80068D04` steers a pod's velocity (remove the into-surface part, blend toward `n x` by a weight `(1 - q^2) K`, `[o + 0x24C]` toward a limit by `2t`).
- `depth2_800695D4.rs` (agentI, `misc`; **guess**: a pod against a wall, all three take the pod `o`): `func_800695D4` (scrape) and `func_80069A64` (turn) take `n`, `out`, `v` on the caller's stack (`sp + 0x10..0x18`); with `h = [o + 0x194..]` and `d = n . h` outside the ROM doubles `+-0.995` (`0x800AD540/48`, `0x800AD568/70`) they zero `out` and copy `0.9 [o + 0x1C4..]` to `v`; otherwise `out = n x (n x h)`, `e = out . h` (`= -|n x h|` exactly, so `asin(e) <= 0`), `w` pushed along `-out` by `k (2 dt)` capped at `k` (800695D4: `k = 400 ((1 - a/50) e)^2`; 80069A64: `-100 asin(e) / 90` re-scaled in speed bands 200/250/300/350 by 0.75 and ROM `0x800AD578..80`), and a turn into `[o + 0x1F8]` from `out`'s xy direction against `[o + 0x30..]`; 800695D4 stores `asin(e)` at `0x8011C854`. `func_80069EC0(o, v, n)` (hit): bounce `p = (0.7 - d/|v|)/0.7`, `v -= n d` in place, `F = p s^2` along the remaining direction; `K4 < F` a hard hit (bit 4 of `[o + 0x60]` cleared, `[o + 0x264] = 0.1`); `[o + 0x1D0..] += t (1.5 F speed)`, `[o + 0x1F4]` a side push; above speed 100.0 (double) `[o + 0x1A4] *= func_80081700(50, dt)` and `("Hitt", kind, f32(f64(l) / dt))` through `func_8003F99C`, `kind` `KPow` (hard), `LtFt`/`RtFt` (`|side| < |s|`) or `LtSd`/`RtSd`. No QUIRKs; the never-taken negations of `|L|`, `|k|`, `|k/L|` are kept.
- `depth2_80073470.rs` (agentH; two in `anim`): a pod's node table `[o + 0x344]` (`func_80073470` shows all 75 then fixes a few; `func_80074B08` hides one of two five-part sets); `func_800738D4` a part stretched between two points (`t = G - f32(h) c` squared, hidden below the ROM double `0x800AD938`); `func_80073714`/`80075940` a marker node; `func_80075FC4` a beam matrix between two pods' points (pod records `0x800A5CA0 + 0x6C k`; ROM records 26, 27 hold NaNs); `func_800755FC` materials collected and handed out; `anim::func_800735BC`/`80073640` restart/stop an object list.
- `depth2_8007AFE8.rs`: the `"Toss"` pool (`func_8007AFE8` time step or hide and free, `func_8007B25C` messages, `func_8007B34C` start one; QUIRK: `v0` untouched for an alpha below 0x10), `func_8007BDF4` sends `("Shak", 0, 0)` to `"cMan"` past a force of 4; `anim::func_8007B6CC`/`8007B744` set/clear bit 28 on the object list `[0x8011C8F0 + 4i]` and restart them.
- `depth2_8007C3C4.rs` (agentG): the `"Trig"` pool (`func_8007C3C4` messages; `func_8007C4C8` the element of an object, found or allocated, with its kind-8/9 animations reset and its node's world position via `func_80082C80`; QUIRK: an id outside the tree leaves the position as uninitialised frame words; the inherited pivot "QUIRK" of `func_80082C80` reads, here, the element `func_8003FBD4` stored in its frame, so the pivot is `e + 0x4C`); `func_8007D310` a transform node with one child appended to `0x8011C970`; `func_8007DBA4` a box node's 3 x 8 GRID cell mask into `[n + 8]` (compares only).
- `depth2_80082440.rs` (`math`): `func_80082440` a look-at matrix (up replaced by z past `+-0.95`, ROM `0x800ADCD0/D4`); `func_800827E0` quaternion slerp in degrees (negative dot: recursion through the C with `-a`; weights `1 - t`, `t` when `f64(h) <= 1e-5` (ROM double)); `func_800829F4`/`80082B38` quaternion to/from axis and angle; **`func_80082BE0` the game's random number generator**: state `[0x80120C30]`, seeded once (byte `[0x800A6770]`) from the tick count's low word (`func_800811DC`, i.e. osGetCount), `x = x * 0x41C64E6D + 0x3039`, result `|x|` (0 for `0x80000000`).

### Testing depth 2 (session 15)
- **Domains of random structures**: a walker's fork choice `+0x28` must be nonnegative, or `func_8003ABA0` indexes before the successor list and the C reads far outside RDRAM (the test binary dies with an access violation, not a divergence); likewise `osRecvMesg`'s destination pointer.
- **Wrong models, caught by the C**: `0x43020000` read as 65.0 (it is 130.0); agentB's cross-product operand order; agentG's `s1` after a four-side effect when the shadow had priority; agentC's `pfs` placement (unaligned `+0x60`).
- **Thresholds that are ROM data constants make ties and separators easy**: the test writes the data-segment word (a perturbed constant) equal to a value it computes: the unfused dot product or length for a `<`/`<=` tie, or the larger (for `<`; the smaller for `<=` against a lower bound) of the unfused and one fused variant when they differ, which splits them. `func_80082440_separators_exist` checks such inputs are common. Used for the look-at, slerp, axis-angle, `func_800738D4` (agentH, doubles at `f64(t)` and its neighbours).
- **Exact landings in loops**: whole positions (`t = -3..4` on a ring, no advance) for the walker's `1 <= t` / `t < 0` exits; a move landing `p` exactly on the 0.5 cosine (a factor searched so `130 * factor` is exactly 0.25); a case taking all 40 moves.
- **Signed zeros** reachable only by construction (agentB: `d = +0` with `V.x = -0`, a limit `-0` reached from both sides, `r = 2` with a negative weight; agentH: `t = -0` from `G = -0`, `h = 0`, the only way `0 < t` vs `<=` shows).
- **Double rounding**: `t + f32(s * dt)` vs the fused and unrounded forms, separators found at random; `f32(f64(t) - dt)` vs a narrowed `dt`; `func_80042BB8`'s double multiply-adds narrowed to f32 by cancellation, walking midpoints until one works (the products `dt * 3` lie on a lattice, so typed midpoints found none for some rates).
- **Aliasing placements** (agents B, C, D): a record over the slot it fills, a mode word placed where another mode writes, `p + 0x34` on an argument's home slot, `inode_start_page` inside the inode table, the event over the free item, the checksum halfwords inside the summed data.
- **Repeated nodes hide skipped entries** (agentH): a 75-entry table drawn from four nodes let "first entry skipped" survive; draw from many nodes.
- **A constant read wrong twice** (agentE: `0x44FA0000` is 2000.0, not 1000.0; mine: `0x43020000` is 130.0): when a model and the C disagree by a simple factor, re-read the immediates.
- **Separators needing a search over a lattice** (agentD: `x / 320.0` vs `x * (1 / 320.0)` before a truncation differs only on a few `(h, x)` pairs; a mutant caught in one run and missed in the next means its separator is rare: pin searched cases).
- **Frame-as-memory models** (agentD): a model working on the frame in RDRAM in the C's store order gets the overlaps of arrays with spills and home slots without special cases.
- **A length tie that scales by exactly 1** (agentI): `|b| = |L|` with `out = (-1, 0, 0)`, `w = 0`, `dt = 0.5` (`L = sqrt(fl(100^2)) = 100`) leaves memory alone and shows the mutant only in `a2`; it caught 227 mutants that random cases left. A `0 = 0` cap (`k = L = 0`) catches `<` as `<=` reliably by aborting on `0 / 0`. A mutant reported caught in 1.4 s was missed when rerun alone (probably a file lock): rerun suspiciously fast catches. One dead branch (`87 < asin(e)` with `e = -|n x h|`) was argued equivalent by brute force (20 million near-parallel inputs, largest `e` 3.7e-15), not proven.
- Equivalent mutants (all argued in the group notes): F2's backward-loop end-flag check (the callee sets `+0x24` only at an end, where it writes `t = 0`); `func_80060030`'s `-1` as `0xFFFFFFFF` (re-read sign-extended by the callee); `func_80062C80`'s state re-read; `func_80064E90`'s `slt`/`sltu` on a positive count; `anim_list_step`'s object re-read (a pointer with bit 28 set leaves RDRAM); `func_800829F4`'s `-L < K` (always true when `L < K`); the RNG's `x < 0` vs `<= 0` (`-0 = 0`); agentB: a mode `slt` bound, swapped temporaries, copy cursors, a dead `+2^32` add, `|v|` at `+-0`, a phase re-store, column 3 of a frame never read, `1 < r` (weight times 1.0); agentD: fused products by 256 and by `i % 2` (exact); agentG: two `lh`/`lhu` of halves used only low, a byte stored as 0 just before, a redundant advance zero, a reload of `t`; agentH: a node re-read (unaligned otherwise), two caps at 1.0, two `v1` reloads.

### Depth 3, session 16 (`math`, `misc`, `render`, `spline`, `anim`)
Every ready depth-3 game function, `0x80000E94..0x80085FB0`, plus the depth-2 ones left over (`func_80013DC0`, `8003D4F4`, `80084CC4`), by test file. Purposes marked **guess** come from shape only; the doc comments have the details.
- `depth3_80000E94.rs`: `func_80000E94` a point against a triangle clipped to the collision query's slab (plane pair at `0x800AE948`; a jump table on the corners' class sum picks the clip); `func_800020D8`/`func_800026BC` a mesh face (indexed or inline s16 corners) rejected against the query box, else its plane against the query ray.
- `depth3_8001745C.rs`: rotations from three angles (`func_8001745C`, `800174B8`), an axis rotation times a matrix on either side (`80017824`, `800178C4`), a node's packed 3x3 from angles (`80017B34`) and its world matrix back to angles (`80017F64`; latent QUIRK: unequal thresholds leave the third angle a stale frame word); `8002D4C4` a menu sound; `8002D6EC` fits the selected part record, trading in the old one.
- `depth3_8000F0DC.rs`: a HUD target ring (**guess**), falling particles as streaks (**guess**: rain; QUIRK: a failed projection leaves `w` stale), and `func_80013DC0`, a whole string over every page of the selected font.
- `depth3_8002DD7C.rs`: five random distinct tracks (QUIRKs: a random number within 64 of 2^31 rounds up to it and gives circuit 5), the graphics queue `0x800D7420` and its SP/DP events, pause sound, queue poll `0x800D9C70`, channel switches, render feature words (QUIRK: unchecked light slot).
- `depth3_80036F98.rs`: `render::func_80036F98` a model's parts into the display list at `[0x800A3D30]` (material state, reflection slot, texture, part list); `spline::func_8003B02C` a walker's frame matrix; `render::func_8003D4F4` a tiled sprite (QUIRKs: the primitive colour overwrites its own pipe sync through the global head; uninitialised `t`, `Y0`, `Y1` for one tile shape).
- `depth3_8003E59C.rs`: listed marks, the timer at `0x800A4AD4` with its warning sound at 6.0, a light blended toward `func_800408D0`'s slot, a view's field of view, fog and colour eased.
- `depth3_80005F54.rs`: `anim::func_80005F54` a rotation track's value (axis-angle key, or a slerp of two); audio DMA buffers aged out (`__clearAudioDMA` by shape), a looping sound's request, a sound at a point (gain and pan), the music and ambience step, ambient sounds along a track (QUIRK: uninitialised list pointer for `b == 3`).
- `depth3_80045004.rs`: a pod's start-up sounds, its 54 part paths, the race's racer slots at `0x80118F90`, a random line-up, a random sign.
- `depth3_8005B810.rs`: the start lights (**guess**), a pool element's motion state reset, a pulse through the cosine ease, an object's countdown and fades.
- `depth3_80065E54.rs`: a pod eased toward the ground, an engine flame matrix, orientation by three angles (renormalised every ninth call), a push by the nearest `"Smok"` element, random meter charges (all **guess**).
- `depth3_8006DB1C.rs`: a pod's engine pitch by gear, a flash node, smoke and flame slots that set damage bits on near pods (**guess**; QUIRK: a random 1.0 gives part index 3).
- `depth3_80077C94.rs`: a pod's exhaust puff from the `"Toss"` pool (QUIRKs: the uninitialised frame word `[sp + 0x30]`, `d` stored over the caller's argument slot), an element ended by its kind, list `i` started at a node tree's first box centre, a list restarted.
- `depth3_8003E2B0.rs`: `func_8003E2B0` a timed message line that slides out at the bottom; `func_8003E870`/`8003E920` two queued string lists (64 slots) drawn and emptied; `func_80084CC4` the framebuffer to `osViSwapBuffer`, a 0..2 counter and a toggle, a pending save request.
- `depth3_80081FB0.rs`: `math::func_80081FB0` the closest point on a triangle (returns the squared distance, or -1 past a squared radius); `misc::func_80085FB0` a camera's `glFrustum` at `p + 0xF0`, the angle fixed at 3 degrees under the ROM aspect limit `0x800ADD64`.
- `depth3_80009FA0.rs`: a sprite record drawn through `func_8003D4F4` with its flags remapped.
- `depth3_8007D3CC.rs`: a track's trigger list set up by kind (**guess**; QUIRK: a missing Trig element is written through, near address 0).

### Testing depth 3 (session 16)
- **`tools/mutswitch.py WORKDIR SPEC.json`**: every mutant of a port compiled into one test binary, picked per process by an environment variable. 461 mutants of `func_80081FB0` took 81 s to build and 90 s to run, against a rebuild per mutant before. It mutates a copy outside the repo, so an interruption can't leave a mutant in a module file (session 15's hazard).
- **`tools/run_tests.py`**: builds the test binaries once and runs several side by side (`target/test_times.json` puts the slowest first).
- **Test time is memory bandwidth**: each case makes and compares about four copies of the 8 MB RDRAM, so more processes stop helping early, and pooling the buffers gained only about 20% (not done). `same_memory` now returns at once for equal slices.
- **Read the display list with the functions' own variables under it** (`depth3_8003E2B0.rs`): the global head pointing at words the function also reads shows the order of loads and stores.
- **`out` over an input**: `func_80081FB0`'s tie between two edges can only happen that way. Without it a foot has one nearest point, and `<` as `<=` survives. With `out` over `p`, `func_800819A4` stores before it reads `p` again, so the foot is 0 for any `p`.
- **Row and column arithmetic needs values outside the screen**: `y + 5` in the message line's prompt was only caught once `y` was negative and wrapping.
- **Equivalent mutants seen again and again**: `ra` reloads (a call doesn't change it in the generated C), `lbu`/`lb` before a test against zero, `slt`/`sltu` on 0..255, argument registers the previous callee leaves alone, the order of a subtraction that is only squared and then overwritten.
- **A `cherry-pick` conflict resolved by a script duplicated a function** and was committed, because the commit wasn't chained on the check. Rebuild the file from main plus the branch's exact new blocks, and compare the line delta with the branch's.

### Depth 4, session 16 (`collide`, `misc`, `render`, `spline`)
Every ready depth-4 game function and `func_8007C074`, `0x80001864..0x80086930`: 52 functions in 27 test files `depth4_*.rs`. Purposes marked **guess** come from shape only; the doc comments have the details.
- **Cameras and views** (`depth4_80040CE8`, `80041258`, `800419EC`, `80041D14`, `80041F40`): a view's settings and timer, the camera swinging round its pod, the closing steps, the cockpit, and `func_80041F40`, the camera behind its pod (reach and height eased, looser while the pod is loose, rolled with it).
- **Pods** (all **guess**): `func_80067AB4` the lean, `80068AAC` an engine's heat, `8006A3EC` a hit, `8006FA08` the pitch, `800745AC`/`800747E4` air brakes and spinning parts, `80076180` the fire of the two engines, `800784F8` the engines placed and lit (energy ties, burners, dust, cables), `80079824` the flaps and spinning parts of each of the 23 kinds (now a table, `FLAPS`).
- **Splines**: `func_8007F24C` a walker moved to a point, `80080498` a pod's walker moved to the pod with the time since the line, `800808E0` the way from the line, `80080DB4` the places near a point.
- **Triggers**: `func_8007B9E4`, `8007BE68` ended by kind, `8007C074` a time step, `8007DED8` set up from a node tree.
- **Drawing and the rest**: `render::func_800374C4` a model's parts, `func_8000A330` a class of sprite records, `8000FA2C` the HUD's target markers, `80048A50` the hangar's lamps, `80049C14` a track's hologram, `80065074` a stream of puffs.
- **Uninitialised words used** (QUIRK): `func_8000A330`, `8002AFFC`, `800419EC`, `8007DED8`.
- **Other quirks**: `func_800374C4` assigns the second texture offset instead of comparing it. `func_80040CE8` tests bit 21 for nothing. The "random sign" of `8002AFFC` and `800511B0` is 3.0 for the highest random numbers. `80041258` mixes headings as plain numbers. `8000630C` converts its old time from an integer. `80065074`'s fade jumps at a phase edge. `80049C14`'s box for an empty node tree is inside out. `80076180` puts both glows' matrices at `p + 0xA50`. `80079824` works out the flaps' sides from the player's sticks and then overwrites them with the turn.
- **Domains**: `func_80080DB4` takes point 1 to have one way whenever a track kind is set. The C checks `func_80079824`'s unused sticks for NaN, so they are in its domain.

### Testing depth 4 (session 16)
- **A register written on one path only is the usual first divergence**: `v1` after the last of four cables, a double's high word left by a comparison. `compare` names it in one run, so ports can be written compactly and corrected from there.
- **Try ports in a copy of the workspace** when mutant batches are queued: `mutswitch.py` copies the repo's sources at each batch's start, so they must compile at that moment.
- **Fused multiply-adds before a truncation do have separators**: `trunc(60 r + 170)` differs for some random numbers near an integer; the test finds them and runs the generator backwards for its state (`func_80049C14_fused`).
- **Constants that are equal in the ROM hide each other** (`func_80048A50`'s two frame rates): tests that write their own values must make them differ.
- `mutswitch.py` takes tuple parameters, return values and nested list types now. `stage_ports.py` doesn't stage the callees that only a port's helper functions name: add those by hand.
- **A callee that finds nothing to do hides its arguments**: the dust of `func_800784F8` left no trace until the test had a pool with free "Toss" elements (bit 8 of the halfword `+6` set means free, and the pool needs a callback).
- **Check that a spline's walk ends before calling the C on it**: a walker that moves by itself (speed times frame time) as much as a step a frame never gets there.

### Depth 5 and up, session 16 (`misc`)
Game functions from depth 5 on, in address order inside each group; most purposes are **guesses** from shape (the doc comments have the details).
- **Cameras**: `func_8000BC10` moves the four cameras each frame, `80043598`/`80043CD0` a view's camera and the messages it gets, `80045588` a menu's view along a spline.
- **A pod**: `func_80018480` shown whole from its parts, `80074CDC` its engines and cockpit swinging, `80073CD0`/`80074474` heard, `80070764` lost, `80077054` its parts placed, `8006D150`/`8006E1CC` steered by the computer, `80080BEC` where it is on the track.
- **Loading**: a track's models, triggers, flight and fog (`80030C98`, `8005EA70`, `8005E1A4`), a menu's figures, backdrops and pictures (`8004B084`, `8004B18C`, `8004BDFC`), the sprites of the race's displays (`8004B3FC` to `8004B868`, `8005DBAC`).
- **Voices**: `func_800092EC` says something, `80009580` goes on with what was kept for later, `800093B0` one of five things at random.
- **Quirks** worth knowing: many loaders never check that a model was found and then use the words at address 0; `func_800093B0`'s pick of `n` things draws from `n + 1`, so the first comes up twice as often; in `80064034` what switches the first flame off switches the second off too. Each is marked at its function.

### The three loops, the menus, the race and the rest (session 16; `misc`, `libultra`)
All that was left of the game but its boot and its main loop. Purposes are **guesses** from shape unless a libultra name is given; the doc comments have the details.
- **The three circular groups**, each ported as one unit, every member tested with the others as C: an animation's step (`80006790`/`80006848`), the sound's frames and the RSP's tasks (`800073A4` to `80008F28`, `8002DFBC` to `8002F1EC`, `80039B70` to `8003A478`, `800316A8`), a scene drawn (`80037C8C`/`80037E9C`/`80038388`).
- **The menus**: a frame of them `8004A880`, all they start from `8004EA08`; the pages: title and modes `8001A408`, player and vehicle `8001ADD4`, initials `8001D05C`, a player deleted `8001CCC4`, the lines before a race `8001DD48`, settings `8001E6C0`, results `800228C0`; the shop, the junkyard, the hangar and the credits beside them.
- **The race**: loaded `80060880`, once a frame `8005337C`, its end `80052E44`, the judge's messages `8005CBD8`, racers and their pods `8005F4D8`/`800600A0`, the track's spline `8005F9CC`/`800801B8`, what is over the picture `80054048` to `8005C36C`.
- **A pod**: its step `8006B568` and `8006C0D4`, moved `8006907C`, over the ground `8006A49C`, off it `8006A9D4`, kept out of walls `800678A8`, wrecked and started again `8007134C`/`80070E98` at the place `80070BBC` finds, its messages `800718DC`.
- **The ground asked**: a ray or a point against the track's meshes, `800035BC` to `80005240`; who asks is `80033010`, `80033140`, `800670CC`, `800703A0`.
- **Everything there is**, each frame, pool by pool: `8003F388`, `8003F474`, `8003F560` (three steps) and `8003F64C` (drawn).
- **Saving**: two copies of the game's data in the cartridge's EEPROM (`80039340` to `800399F0`), over libultra's `osEepromLongRead`/`Write` (`8008C100`/`8008C190`).
- **libaudio's synthesizer** whole: the filters' pulls and parameters (`8008DD80` to `8008FA94`, `800963CC`), the voices (`8008FF98` to `80090450`), the sound player's events (`80088BFC`).
- **Quirks** worth knowing: `80027D24`, a part made whole costs what was left of the portion, not what it took; `800228C0`, negative times become 3599.99; `80070BBC` never ends if no place on the way is good; `8003F388` and its like never end with more than 0x7FFF things in a pool; `8008A420` never ends on a damaged pack whose chain of pages leads to one already given back; `80093E3C`, what went by beyond a timer's end isn't taken off the next one.
- **The translated drafts don't cover** `8008C598`, `8008C638` and `8008C6D4` (`cvt.l` shapes the translator refuses); those three tests fail under `--features translated` with that reason.
- **What stays out** (as of session 16; since session 17 all but 13 are ported, see "The runtime"), 53 functions, 13 of them without generated C. Nearly all are the hardware's and the threads' business, which a runtime replaces: device registers, caches, message queues and thread switches (most have contract doubles, checked against the C where there is some), the bodies of libultra's two threads (`8008BC30`, `800947F0`), start-up, exception code, raw transfers, and the 64DD's `800952A0` and `80095820`. Of the game's own only the boot (`80000400`, `80000450`, `8002F550`), the main loop (`8002F750`), the two loaders the ROM doubles stand for (`80011CDC`, `80011D60`) and `model_error` (`800827C0`, empty but for storing its argument; the tests' stand-in for any function behind a pointer) are not ported. The main loop never returns and starts everything: it wants the snapshots, not a random state.

### Testing depth 5 and up (session 16)
- **A test must see the caller's temporaries.** The doubles record every register at each call. Texts and pictures leave the caller's `t` registers alone when their list is full, so a value the C put into `t0` before such a call can end up in the final state: only cases with full lists show it. `func_8000BC10` left three such registers wrong and passed every random case; the mutant run's baseline (another seed) caught it.
- **Read the polarity of a branch in the draft, not in the disassembly from memory**; a load in a delay slot also happens when the branch is taken; a switch's default may be the state's own value.
- **`cases` that pass by not reaching anything**: a menu state needs its clips, lists and pools, or the function returns early in every case. Assert in the test that something was shown.
- **A cloned `State` copies 8 MB**: one clone per case, not one per check.
- **A pool without a callback** (`[desc + 0x24]` = 0) never gives an element. Use the game's own callback for empty pools, 0x8005F31C.
- **The byte `0x800A6770`** says whether the random numbers were seeded; unset, the first draw reads the tick count.
- `osVirtualToPhysical` (`func_80088360`) only takes addresses from 0x80000000 on without asking the TLB: test states must not have small pointers there.
- `mutswitch.py` tries more rounds before it gives up on mutants that don't compile, and says which they are. Helper functions that are safe can't be in a batch's list (their variants are `unsafe`).
- **Stack words left by earlier frames** are read as numbers by a few functions (`func_80037E9C` in the mode of its node's halfword `+0x1E` that is not 1, 2 or 3): state builders must fill the stack below `sp` with small floats there, or the C stops at a NaN, which N64Recomp's C treats as an error.
- **The upper half of a float register** survives a `lwc1`: `set_d` before `set_fl` leaves other bits than `set_fl` alone, and the doubles' record of a call doesn't show it, only the end state does.
- **A test that hangs or dies says nothing.** What helped: a thread that watches the time since the last comparison and prints the test thread's stack (suspend it, set its instruction pointer to a function that prints a backtrace), and handlers for access violations and `abort` that do the same. They stay out of the repo; the frames name the C function and line that got the bad pointer.
- **A double that counts must count in one step.** `doubles::calls_in_run` went through the whole record of calls each time; with the controller pack's thousands of transfers a case took minutes and looked like an endless loop in the game.
- **The 8 MB of RDRAM were the whole cost of a test case** (44 ms, all copying, comparing and page faults). `n64mem::Rdram` now sits on `buffer.rs`: on Windows the buffer is allocated with a write watch, so the system knows which pages were written, and a copy or a comparison of two buffers from the same background only looks at those. `Rdram::freeze()` marks a background. The comparison is still exact (`RDRAM_CHECK=1` compares every byte as well and aborts if the two answers differ; run it after any change to `buffer.rs`). Tests take about a tenth of the time.
- Pages of the menus: `[0x800A2198]`-like "next page" words must stay on pages that load nothing, or the test loads a scene without its pools.

### Module layout (session 8)
`game::misc` was split by subsystem (pure moves; `functions.csv` notes name each function's module): `pools` (the registry at `[0x800A2170]`), `render` (display-list writers, render modes, lights, `framebuffers_init`, the RSP task), `save` (save block copies, crc32 table, racer list, track selection), `spline` (walker and point helpers), `channels` (`0x800DB8A0`); `heap_level_of` went to `heap`, `model_load_stats` to `loader`. `misc` keeps what is still unknown, by address. New ports go in the subsystem's module (`register_ports.py MODULE`). Session 9 added `input` (controller pads). Session 10 added `collide` (the collision query at `0x800AE8B0..0x800AE974`, a **guess** at the subsystem; `misc::TRACKED` and `func_8000097C` stay in `misc`). The 3x4 matrix stack (`0x80112EA0`) is still in `misc`, beside its session-7 push/pop. Sessions 11 and 12 added no module; session 11's constants: `input::BUTTON_WORDS`, `channels::CURRENT`/`ENTRIES` (not `misc::ENTRIES`, a different array), `misc::MTX43_STACK`/`MTX43_DEPTH`, `render::DL2_HEAD`.

### Splines (session 6; `assets::Spline`, `spline_load` = `func_80030174`)
- Block: `u32 count` (91), then single offsets. Entry: a 16-byte header, then `count` points of **0x54 bytes**, exactly filling the entry (all 91).
- Header: `+0` unknown, `+4` point count, `+8` **segment count = points + one per extra successor at a fork** (all 91), `+0xC` stale. **The loader overwrites `+0xC` with the first point's address** (cursor + 0x10); it doesn't relocate the old value.
- Point: `+0` successor count (0-2), `+2` predecessor count (0-3); successor indices from `+4`, predecessors from `+8` (one point has three, so the list runs into `+0xC`). **Unused slots hold stale bytes that read as ASCII text** (authoring-tool leftovers): always honour the counts. Links are mutual (5076 points). Then four f32 triples: position `+0x10`, an often-(0,0,1) vector `+0x1C`, two handle-like points `+0x28`/`+0x34` (**guess**: Bézier handles). Then ten i16 at `+0x40`: usually the point's own index twice, `next_count - 1` extra segment ids (all in `count..segments`), -1 padding.
- 41 splines are open (one start, one end), 50 closed.
- `spline_load(index, &out)`: index = sign-extended low word (stack round trip, like the other loaders). **No space check, no alignment.** A pointless loop counts to `+4` (its `v1` is overwritten by `heap_check` afterwards).

### Translator (session 6; `crates/translate`, `cargo xtask translate`)
- Parses N64Recomp's C (a small C expression parser). Each statement must match one instruction's shape (about 40 integer shapes, plus float, `c1cs` and FCR31 shapes), or the function is refused with a reason. It never guesses.
- CFG: a conditional branch's delay slot gets its own block on the taken edge. It is hoisted above the branch when the fall-through starts with the same instructions (non-likely), with `let cN = cond;` if it overwrites a register the condition reads. Branch-likely delay slots stay on the taken edge. Jump threading, chain merging, `lui`+`addiu`/`ori` folding.
- Structuring: Ramsey's "Beyond Relooper" (dominator tree; `break 'b` to merge nodes, `continue 'l` for back edges), then passes that remove fall-through jumps, splice unused blocks, merge `if a { if b {..} }` into `&&`, hoist loop exits and fix saved-condition polarity. Irreducible graphs would get a `match pc` state machine; none exist in the game's code.
- Output style matches the ports: `g[REG]`, `m`, `ctx.fpr[n]`, `call(imports::func_X, m, ctx)` with `let g = &mut ctx.gpr;` re-borrowed after calls, and `hi`/`lo`/`c1cs`/`fcr31` locals as N64Recomp has them.
- **Validation:** `cargo test -p difftest --features translated` swaps a draft of every `PORTED` function in for the port (`game`'s build.rs, `difftest::port_under_test`). All 131 translate and pass all difftests. Translator mutants (dropped saved condition, wrong tail strip, missing negation, `sra`→`srl`) are caught.
- **Coverage** (`--survey`, end of session 7): **1101 of 1103 game-side functions translate**; the two left use `lwl`/`lwr`/`swl`/`swr`. No irreducible graphs. In the OS range (`>= 0x80087CC0`, 258 functions) the first refusals left are unaligned accesses (16), `cop0_status_read/write` (6) and a few float shapes (`cvt.l`-family, `f.u64` in odd places).
- **64-bit shapes** (session 7): `LD`/`SD` of GPRs, `x << (N + 32)`, `SIGNED(x) >> (N + 32)`, `x >> (N + 32)` and the constant `dsll`/`dsrl`/`dsra`, the variable forms `(rs & 63)`, `a + b` without `ADD32` (`daddu`/`daddiu`), `DMULT`/`DMULTU`/`DDIV`/`DDIVU(a, b, &lo, &hi)` (the parser takes unary `&`), `dmtc1`/`dmfc1` (`f.u64`). Helpers `dmult`/`dmultu`/`ddiv`/`ddivu` in `game::recomp` follow recomp.h.
- **`LOOKUP_FUNC`** (session 7): `LOOKUP_FUNC(v)(rdram, ctx)` becomes `call(imports::runtime::get_function(v as i32).expect(..), m, ctx)`, with `g` re-borrowed after like a direct call (without it the draft doesn't compile). The oracle's `get_function` searches a table build.rs generates from funcs.h (every function start: the compiled-in C, or the stub that runs a double or traps), so an indirect call resolves exactly like a direct call to the same function; any other address traps.
- **Jump tables** (session 7). N64Recomp's shape (`recompilation.cpp`, `cgenerator.cpp`): at the table's `addu` it declares `gpr jr_addend_JR = rIndex;` (the index register *before* the `addu`, already `<< 2`); the table's `lw` becomes an **`addiu`**, so the register holds the entry's *address*, and nothing is read; the `jr`'s delay slot runs before `switch (jr_addend >> 2) { case k: goto L; ... default: switch_error(__func__, jr, table); }`; after the switch comes the dead copy of the delay slot, which **the default reaches if `switch_error` returns**. The translator makes a `Term::Switch` and an `S::Match` (cases with one target share an arm; the default a block calling `imports::runtime::switch_error` then falling through). All 63 tables in the generated C have an `sltiu` within 40 lines before (on the same register, checked for the five depth-0 functions), and no default is reachable in any ported function; unit tests cover the default's fallthrough, and translator mutants (swapped case targets, addend from the wrong register) are caught by the difftests.
- **`break`** (session 7): `do_break(vram)` becomes `imports::runtime::do_break`. In the game it is IDO's divide check: `div; bnez divisor; break 7` and `li at,-1; bne divisor,at; lui at,0x8000; bne dividend,at; break 6`. **The C's `div` comes first and faults on the host for a zero divisor** (`idiv`), so `break 7` is never reached in the oracle; `game::recomp::div` asserts likewise. `break 6` can't happen in the host C either (64-bit division). Neither depth-0 function with `break` can reach it in its domain; `crates/difftest/tests/breaks.rs` tests the hook in a child process.
- **Loop-exit hoisting bug, fixed in session 8**: a loop body ending in `if c { continue } else { X }` had `X` moved after the loop even when `X` could fall through (a trailing `continue` already stripped), so two loops sharing a header lost the outer iteration (`func_80034650`'s draft converted one row). Now only non-falling-through exits are hoisted; 4 of 1068 drafts changed, none ported. Drafts of unported functions are not validated until they are ported, so a draft's control flow still needs reading.
- **Label collision, fixed in session 9**: a block that begins with its branch (a C label right before an `if`) never got its own address (cfg.rs set block addresses at the first plain statement, and a branch's statements sit inside the `if`), so it kept the previous instruction's and its structured label collided with another's. A `break` meant for the outer block then bound to the inner one and was dropped as a fall-through, which re-ran IDO's copied delay-slot instruction (a likely branch filled from its target, branching past it): harmless for the idempotent `slt`s in the four ported drafts it touched (`func_800129E4`, `func_800321F0`, `func_800344F4`, `func_80034650`), wrong in general. Blocks now take the branch's address, and label names get the block number if two reachable blocks ever share an address; 46 of 1330 drafts changed beyond label names, 18 had had a duplicated label. Unit test: `label_before_a_branch_gets_its_own_name` (fails without the fix).
- **Unaligned accesses** (session 9): `do_lwl`/`do_lwr`/`do_swl`/`do_swr` become `lwl`/`lwr`/`swl`/`swr` in `game::recomp`, which mirror recomp.h exactly (checked against it through `oracle::unaligned_probe`, `c/unaligned_probe.c`, in `unaligned.rs`). All 1103 game-side functions translate now.
- A draft is not a port. The per-function loop still applies, and the part that takes the time is the statement, the doc comment (domain, leftovers, QUIRKs), the independent check and the mutants.
- **CP0 Status** (session 13): `rd = cop0_status_read(ctx)` and `cop0_status_write(ctx, v)` become `Op::Cop0StatusRead/Write`, emitted as calls to `imports::runtime` with `g` re-borrowed after (they take the whole context). N64Recomp prints `cop0_status_write(...)` without a newline, so the next instruction's `// 0x...` comment ends that line; cfg.rs splits it off (the four such lines in the generated C are all of this kind).

### Asset compression: "Comp"/"Wolf" LZSS (`func_80011940`)
Header (12 bytes, read by the loader): `"Comp"`, `"Wolf"` (all 92), `u32` decompressed size (BE). The stream follows at +12; `func_80011940(src = stream, dst)` returns the end of the output in `v0`. It does not know the output size and stops only at the terminator.
- Ring buffer: 4096 bytes at **`src - 0x1000`**, the memory just below the compressed input, **never initialised** (QUIRK). The write position starts at 1. Every output byte is also stored at the write position, which then advances mod 0x1000.
- Loop: read a flag byte and consume its bits **LSB first**. Bit 1 = literal: copy one input byte. Bit 0 = reference: two bytes `b0 b1`, `offset = ((b0 & 0xF) << 8) | b1`, `length = (b0 >> 4) + 2` (2..17). **Offset 0 ends the stream at once**, even in the middle of a flag byte. Otherwise copy `length` bytes from window `(offset + k) & 0xFFF`, each read before the write of the same step, so overlapping references repeat.
- Per byte the order is: read the window, write `dst`, write the window. So if output, window and input overlap in RDRAM, the game's result depends on that order. The heap placement can make them overlap when heap space is tight; a port must keep the order.
- Checked on all 92 compressed models (session 3): each decompresses to exactly the declared size and begins with a valid tag, **no reference ever reads an unwritten window byte** (so the uninitialised window doesn't matter for real data), and 0–17 bytes of padding follow the terminator.
- Register leftovers matter for the difftest: `a2 = 1`, `a3` = the flag bit that held the terminator, `t0` = the last flag byte, `$at` keeps its input value if the terminator is the first token, and `s0`–`s2` are restored sign-extended from their low words.

### How ports call other functions (decision, session 4)
**Ports call callees through N64Recomp's C symbols** (`func_XXXXXXXX`, recomp signature), declared once in `game::imports` and called with `game::recomp::call(imports::func_X, &mut mem, ctx)`. Ports never call another Rust port directly. The linker decides what each symbol is:
- **In the tests**, the oracle defines *every* recompiled function: the generated C if it is listed in `crates/oracle/functions.txt`, otherwise a generated stub (`oracle_callee`) that runs the test double installed on the current thread (`oracle::doubles::install`) or traps. The recompiled caller and its Rust port call the same symbol, so they always reach the same callee: C for verified callees, a double for unverifiable ones.
- **In the game build (later)**, each symbol is either the recompiled C or a Rust port exported under that name (opt-in `#[no_mangle]`, with that function's C left out). Recompiled callers and Rust callers then agree automatically, the same way N64Recomp's own patch overrides work.

Why this and not a runtime function table: one resolution mechanism for C and Rust callers, so they can't disagree. It needs no global mutable state, and the stubs build.rs already generated serve both sides. The costs:
- Anything that links `game` must define the imported symbols. `game`'s own unit tests get aborting definitions (`cfg(test)` in `recomp_imports!`). **Tools must not depend on `game`**: `lzss` moved to `assets::lzss` for that reason, and `assets`/`xtask` no longer link `game`.
- In the difftest binary a callee is always the C (or a double), never the callee's Rust port, so each port is verified against C callees only. Running all ports together needed a separate "swap" binary in this plan; since session 16 the oracle's hook does it (Facts: "Snapshots of the real game").
- A double can only replace a function that isn't compiled in (`install` refuses otherwise).

Rules for writing a port with calls:
- `jal` doesn't write `$ra` in N64Recomp. `sw $ra` saves the caller's incoming value, and `lw $ra` gives it back sign-extended.
- At every call, the whole register file in `ctx` must match the C's, since the callee sees all of it. Values kept in Rust locals are written back before the call and reloaded after.
- Each call through a stub is recorded with its GPRs at entry, and `difftest::compare` requires the C and Rust runs to make the same calls with the same registers.

### Test doubles for the ROM reads (session 4)
`difftest::rom` has doubles for `rom_read` (`func_80011CDC`) and `rom_read_small` (`func_80011D60`) that copy from baserom.z64, read at test time. They replace the unverifiable PI/`osRecvMesg`/`func_80008F28` chain below them.
- **Reproduced:** exactly `size` bytes, or nothing if `size <= 0`. `s0`–`s3`, `ra` and `sp` come back as sign-extended low words (their `sw`/`lw` pairs). All other caller-saved state (`at v0 v1 a0–a3 t0–t9 hi lo f0–f19`) gets deterministic pseudo-random values, so a port that relies on something surviving a call diverges.
- **Not reproduced:** stack contents below `sp` (the real chain writes frames there), PI/message-queue state, and the side effects of `func_80008F28` between 0x800-byte chunks.
- **Refused (the test aborts):** non-canonical arguments; ROM reads past the end; for `rom_read`, anything that isn't a clean PI DMA (RDRAM 8-aligned, ROM 2-aligned, even length); for `rom_read_small`, unaligned words (it does `lw` from the PI bus and `sw` to RDRAM). Every asset-block entry in the USA ROM starts 4-aligned and is a multiple of 4 long, so the loaders never hit these. PI DMA's behaviour for odd or unaligned transfers is not modelled.
- **Patched ROMs** (session 5): `difftest::rom::Image` is baserom.z64 with byte ranges replaced, without copying the 32 MB image. Both doubles take one; `install_rom_image` installs both.

### Which functions have doubles (decision, session 5)
`crates/oracle/doubles.txt` lists every function a test may replace, as `contract` or `stand-in`. The oracle's build.rs checks it against funcs.h and functions.txt, `oracle::doubles::install` refuses unlisted names, and `cargo xtask next-function` reads the same file.
- **contract:** reproduces the function's observable effects as far as NOTES documents them (rom_read, rom_read_small; since session 13 osGetCount, `difftest::hw`). next-function counts it as a satisfied callee, flags targets "via doubles", and `--toward` stops searching below it.
- **stand-in:** gets a test past a call with no behavioural claim (model_error). Doesn't count for readiness.

### Runtime hooks (session 5)
Ports that must do what generated code does with the runtime call the same hook: `game::imports::runtime` declares them (`pause_self`; since session 7 `switch_error(func, jr, table)`, `do_break(vram)` and `get_function(vram)`, the last returning the function an indirect call goes to; since session 13 `cop0_status_read/write`), and whoever links `game` defines them. That's the oracle's stub runtime in tests, where every hook traps except the CP0 Status pair, which keeps Status in the context (see "CP0 Status"). Tests of code that reaches a trap run in a child process (`crates/difftest/tests/texture_block_init.rs`, like `crates/oracle/tests/traps.rs`).

### The OS boundary and message-queue doubles (design, session 6; the queue doubles built in session 15)
**What blocks game code** (`symbols/callgraph.csv`; OS range = `>= 0x80087CC0`). 363 unverified game functions reach the OS range through 65 OS functions they call directly. By what each of those reaches:

| Family | Boundary fns | Game fns reaching one | Examples |
|---|---|---|---|
| pure (computation only) | 26 | 316 | `__ll_lshift`/`__ull_div`/`__ll_mul` (8008AB84/AB48/AC48), `sinf`/`cosf` (8008A8C0/A750), `osContGetReadData`, `alBnkfNew`, `osCreateThread` |
| hw (device registers, CP0; no queues) | 22 | 258 | `osGetCount` (8008C550), `osAiGetLength` (8008ADA0), `osInvalDCache`, `osStartThread` (CP0 via `__osDisableInt`) |
| msg (message queues / threads) | 14 | 187 | `osRecvMesg` 179, `osPfs*` 165, `osContStartReadData` 162, `8008A710` 109, `osPiStartDma` 58 |
| indirect (function pointers) | 3 | 206 | `alAudioFrame` (80088538) 161, `sprintf` (8008A6B4, `_Printf`'s output callback) 88, `alInit` 4 |

If a family's boundary functions were satisfied, how many of the 363 would have nothing else in the OS range: pure 66; pure + hw 135; + msg 157; **+ indirect 363**. So message queues alone unblock little: **indirect calls (audio and sprintf) gate more game code than message queues do**.

**`func_80008F28` is not a message wait.** It is `if ([0x8009A2B8]) func_8002E124()`. The flag is also tested by `func_80007A44` and `func_8000787C`, and looks like "audio running" (**guess**). `func_8002E124` services audio: `osAiGetLength`, the 64-bit helpers, then `func_800073A4` toward `alAudioFrame`. So under the ROM reads, `heap_set_level`'s `func_80007E80` wait and `func_8002E034`'s handshake is the audio frame, reaching all four families. No double of the message layer alone makes it honest.

**Plan, in order of payoff** (status at the end of session 7: 1 started, 2 done; session 13: 1 continued with OS group 1, 3 started with osGetCount, and the CP0 Status helpers ported; session 14: 3 continued with osSetIntMask and osAiGetLength ("Hardware doubles"), 1 with OS group 2; session 15: 1 continued with OS groups 3 to 6, 4 started: `osCreateMesgQueue` ported, contract doubles for `osRecvMesg`, `osSendMesg`, `osJamMesg` ("Message-queue doubles"), no event sources yet):
1. **Pure OS functions: port them, don't double them.** Done so far: `sinf`, `cosf` and the ten `ll.c` helpers (`game::libultra`). They are recompiled C like game code and the translator handles most (the 64-bit helpers need `ld`/`sd`/`dsllv`/`ddivu`/`dmultu` shapes). `sinf`/`cosf` must be ported (the rule on the game's own maths routines). Replacing libultra wholesale (SPEC Phases 6-7) means these ports are the replacement.
2. **Indirect calls: support `LOOKUP_FUNC`.** (Done in session 7; see "Translator".) The oracle's stub `get_function(vram)` should resolve to the compiled-in C, a double, or a trap, like direct callees. Ports then call `recomp::call(get_function(target))` through a runtime hook, and the translator emits that instead of refusing. That covers `sprintf`'s callback and `alAudioFrame`'s handlers, and the ~50 functions whose only blocker is an indirect call.
3. **hw doubles take injected values.** `osGetCount`, `osAiGetLength`, `osAiGetStatus` and friends return what the test supplies. That is a contract: the function's effect *is* returning the register, and both sides of a difftest see the same value.
4. **Message-queue contract doubles** over the real RDRAM layout, for a single-threaded test world:
   - `osCreateMesgQueue(mq, msg, count)`: port it (pure). Layout (`func_800880E0`): `+0 mtqueue`, `+4 fullqueue` (both `&__osThreadTail` = `0x800A7BB0` when empty), `+8 validCount`, `+0xC first`, `+0x10 msgCount`, `+0x14 msg` (array of words).
   - `osSendMesg(mq, m, flag)` (8008C930): full (`validCount >= msgCount`): NOBLOCK returns -1; **BLOCK is refused** (it waits for another thread). Otherwise `msg[(first + validCount) % msgCount] = m`, `validCount++`, return 0. `osJamMesg` (8008C7B0): the same but `first = (first + msgCount - 1) % msgCount` and the message goes at the new `first`.
   - `osRecvMesg(mq, &m, flag)` (80087E80): with a message, `*m = msg[first]` if `m != 0`, `first = (first + 1) % msgCount`, `validCount--`, return 0. **Empty + NOBLOCK returns -1; empty + BLOCK is refused**, like the ROM doubles refuse bad transfers, unless the test installed a scripted *event source* for that queue (e.g. "PI DMA done", "audio thread replied"). The source posts the message, and the double records it in the call trace.
   - Waking a waiting thread (`mtqueue`/`fullqueue` not `__osThreadTail`) is refused: no other threads exist. `osStartThread` of a thread that would preempt is refused for the same reason. `osCreateThread` is pure and gets ported.
   - Register leftovers: like the ROM doubles, restore callee-saved registers sign-extended and scramble caller-saved ones. Stack below `sp` isn't reproduced.
   - Device drivers on top (`osPiStartDma`, `osContStartReadData`, `osPfs*`, `osAiSetNextBuffer`) get their own contracts: DMA from the ROM image or a test input script, then a completion message on the caller's queue through the msg doubles.
5. `func_8002E124` (audio service) and with it `func_80008F28`, the ROM-read chain and `heap_set_level` become portable once 1-4 cover `alAudioFrame`'s tree. Until then the ROM doubles stay the contract for the chain.

### CP0 Status: `__osDisableInt`/`__osRestoreInt` (decision, session 13)
- **What they are.** `__osDisableInt` (8008CA80): `t0 = Status; Status = t0 & ~1; v0 = t0 & 1` (clear IE, return the old IE). `__osRestoreInt` (8008CAA0): `Status |= a0`. Each is a leaf; the only non-pure step is `mfc0`/`mtc0 Status`, which N64Recomp emits as calls to the runtime hooks `cop0_status_read(ctx)` / `cop0_status_write(ctx, value)` (recomp.h). 14 OS functions call them (osRecvMesg, osSendMesg, osJamMesg, osStartThread's helpers ...), so they gate those 14 and everything above.
- **Family: neither a hw double nor a pure port, but a port over a runtime hook**, like `pause_self` or `do_break`. They have generated C, and the device they touch is the runtime's, not RDRAM or a register block a double would fake. A double would also hide the very thing a game build must get right (the IE bit's round trip). So they get **ported**, calling `imports::runtime::cop0_status_read/write` exactly where the C does, and the translator learns both shapes.
- **Where Status lives: `recomp_context::status_reg`**, the u32 field N64Recomp's recomp.h puts in the context for the runtime's use. The oracle's stub runtime stops trapping: a read returns `status_reg` sign-extended (`mfc0` of a 32-bit register), a write stores the low word. A write that changes the FR bit (26) still traps: that switches the FPU register mode (`mips3_float_mode`, `f_odd`), which nothing in the game does after boot and the oracle doesn't model. Because the field is in the context, each side of a difftest runs on its own copy and `difftest::diff_states` already compares it (`Diff::StatusReg`); tests set `s.ctx.status_reg`. The game build's runtime (ours, later; N64ModernRuntime is GPL and not linked) must honour the same contract, and is where real interrupt masking would happen.
- What this doesn't cover: `osGetCount` (8008C550, `mfc0 Count`) has no generated C at all (recomp.toml skips it), so it stays plan item 3, a contract double returning test-injected values. Other CP0 users (`mtc0 Compare` 80097980, the exception handler, TLB, cache ops) are skipped by recomp.toml and are the runtime's job.

### Hardware doubles (decision, session 14; `difftest::hw`, `oracle::probes`)
**Since session 17** the code of these doubles, of those in the next two sections and of the message queues is in `game::os`, as ports that reach the registers by the hooks `io_read`/`io_write`. `difftest::hw` and `mq` only install them, hold the words a test injects and refuse what a test can't make; the probes and tests are the same. Two stay doubles only, the counter (`8008C550`) and `__osDispatchThread`; the runtime has its own of both.

- **Which functions.** Device-register readers and writers whose C can't run in a difftest (their `MEM_W` of `0xA4xxxxxx` lands far past the 8 MB RDRAM buffer) and functions without C become `contract` doubles in `difftest::hw`, listed in `crates/oracle/doubles.txt`. Pure OS functions are ported instead. Session 14 added `osSetIntMask` (`func_80090500`) and `osAiGetLength` (`func_800883E0`) next to session 13's `osGetCount`.
- **What a double reproduces: everything the C does, step by step,** with only the device register replaced by a model the test injects. `osAiGetLength`: `t6 = 0xA4500000` (sign-extended, as `lui` leaves it), `v0` = the k-th injected AI_LEN of the run, sign-extended; AI_LEN holds 18 bits, so larger values are refused. `osSetIntMask(im)`: every register the C writes (`t0`..`t4`, `at`, `v0`), CP0 Status through the same runtime hooks as the C (`oracle::runtime::cop0_status_read/write`: read sign-extended, write the low word, an FR change traps), and RDRAM reads as in the C (`__OSGlobalIntMask` at `0x800A7B50`, `__osRcpImTable` halfwords at `0x800ADF90`, both from the data segment). The C reads and writes the MI interrupt mask (`MI_INTR_MASK`, `0xA430000C`); the double keeps it as six mask bits per run (`hw::MiMask`): the run's first call starts from the injected bits, a read gives them, a write applies MI's clear/set pairs (bit `2k` clears mask `k`, bit `2k + 1` sets it). Both bits of a pair, or bits above 11, are refused (not modelled; the ROM's table has no such entry, `rom_im_table_is_valid`). The handle lists the run's writes. So `osSetIntMask(1)` ... `osSetIntMask(old)` in one run sees the first call's write, as hardware would.
- **Probes: each double is checked against N64Recomp's C.** The oracle's build compiles the generated C of every contract double that has some a second time, renamed `probe_func_X` by a define in its own translation unit (`oracle::probes::by_name`). `tests/hw_doubles.rs` runs it on a buffer that reaches the registers (about 580 MB from KSEG0, allocated once and mostly untouched), with RDRAM copied from a state and the register words placed where `MEM_W` looks, and requires the double, run through the oracle's stub on the same state, to leave the same GPRs, FPRs, `hi`/`lo`, Status and RDRAM, and to write the C's word to its model. 15 mutants of `hw.rs`, 14 caught; the miss (`at`'s first `-1` zero-extended) is equivalent: that `at` only feeds `t0 = t3 ^ at`, masked to `0xFF00` at once.
- **What it unblocks:** four libaudio functions (ported, `libultra_80088B70.rs`): `alEvtqFlushType` (`8008FB20`), `alEvtqFlush` (`8008FBCC`), `alSynAddPlayer` (`8008FE60`), and `func_80088B70`, a static helper that IDO's interprocedural register allocation (-O3) gave arguments in callee-saved registers (`s2` = queue, `s3` = key) and leave to clobber `s0`, `s1`, `s4`; its caller `func_80088BFC` sets them before the `jal`. It ports like any function: the C and the port share the registers. Two more callers of `osSetIntMask` (`8008FC3C`, `8008FD60`) also need `func_80096710`. `osAiGetLength`'s only caller is `func_80007488` (depth 7).

### Device registers (session 16; `difftest::hw`)
- **Thirteen more doubles**, installed together by `install_devices(values)`: libultra's functions on the SP (`800938F0` status read, `80093980` status write, `80093990` pc, `80093A60` busy, `800939D0` DMA), the AI (`8008ADA0` status, `8008D420` busy, `800882B0` next buffer), the SI (`800907D0` the PIF's DMA), the data cache (`80088AD0` all written back, `80093900` a range written back, `80087CC0` a range dropped) and `8008D450` (`__osProbeTLB`). Each is its generated C step by step, every register it leaves included; only the device register is the test's: `values` gives per register the words its reads get, one after the other, from the first again in every run. A read of a register without words is refused; writes are only recorded (`Devices`, the last run's).
- **No transfer is made.** What a DMA would bring must be in RDRAM, and its message in the queue, beforehand. Two exceptions for the PIF's 64 bytes: `install_devices_answering(values, answers)` puts the next of `answers` at the address when the transfer starts (the caller can only look once the message says it is over), and a **simulated controller pack** (`hw::Pack`): banks of 32 KB, blocks of 32 bytes, block `0x400` choosing the bank, the PIF's commands read from what the run wrote and answered with their checksums. A `Fault` spoils one answer (bad checksum, nobody there, or a bad checksum and then the status "changed").
- **The cache functions and `__osProbeTLB` have no generated C**, so no probe. RDRAM is all there is here, so the cache functions only leave their registers; `tests/hw_doubles.rs` checks these against a small interpreter of the ROM's own instructions (read from baserom.z64 at test time). `__osProbeTLB` is refused: no address of the game's is mapped by the TLB, and `func_80088360` (the address translation above it) only gets there outside KSEG0 and KSEG1.
- The others are checked by probes, as the older ones; the big buffer reaches the SI's registers (about 620 MB, mostly never touched).
- **Seven more** (same installer, same probes): `osAiSetFrequency` (`80088150`), the PI domains' settings read (`8008BF3C`), `osPiRawReadIo` (`80093890`; the cartridge's word is injected at `0xA0000000 | address`), `__osViSwapContext` (`800941E0`), `__osViInit` (`80092560`), `__osEnqueueAndYield` (`8008D12C`, it reads `MI_INTR_MASK`) and `__osDispatchThread` (`8008D284`). The last has no generated C: a thread switch is a runtime's job. Its double does nothing, so the thread that asked goes on at once, all others standing still; that is enough to test what `osStartThread`, `osSetThreadPri`, `osDestroyThread` and `osYieldThread` do to the queues (`tests/threads_8008B960.rs`), and nothing is claimed about when a thread goes on. `__osInitialize_common` (`8008B580`) is only a `stand-in`.
- **The cartridge bus's thread simulated** (`mq::install_with_bus(rom, late)`): `osPiStartDma` only puts a message on the PI manager's queue (`[0x800A7B88]`), and the manager's thread does the transfer. The message-queue doubles take the thread's part: before a receive that would wait, and before every `late + 1`th that only looks, the transfers asked so far are done from the ROM's bytes and their messages sent. So the functions that load from the cartridge are tested against baserom.z64's own bytes, read at test time.

### Message-queue doubles (decision, session 15; `difftest::mq`, `oracle::probes`)
- **Which functions.** `osRecvMesg` (`func_80087E80`), `osSendMesg` (`func_8008C930`), `osJamMesg` (`func_8008C7B0`): `contract` doubles in `crates/oracle/doubles.txt`. Their C runs in the oracle on every path but two: blocking calls `__osEnqueueAndYield` (`func_8008D12C`: saves the context into the running thread, reads `MI_INTR_MASK` and dispatches another thread, a context switch a single-threaded test can't make), and waking a waiting thread calls `osStartThread` (`func_8008B960`, not verified, the scheduler again). So they are doubles, not ports: the rule "pure OS functions get ported" doesn't fit a function whose other paths switch threads. `osCreateMesgQueue` (`func_800880E0`) is pure and ported (`game::libultra`).
- **What each double reproduces: its generated C step by step** (libultra is compiled without optimisation: the three arguments spilled to their slots and re-read, `ra` and `s0`/`s1` saved, `s2` too for `osSendMesg`), with `__osDisableInt`/`__osRestoreInt` run as their C (so CP0 Status goes through the runtime hooks), every load and store of the queue in the C's order, the registers the C leaves (`s1` restored from the frame, so `osSendMesg`'s index only lives in `hi`, a C local), and IDO's divide checks (`break 6` for `INT_MIN % -1` reaches the oracle's `do_break`; a zero `msgCount` is outside the domain, the host's divide faults first, as in the C):
  - `osRecvMesg(mq, msg, flag)`: a message present (`validCount != 0`): `*msg = mq->msg[first]` if `msg` is nonzero, `first = (first + 1) % msgCount` (signed), `validCount -= 1`, `v0 = 0`. Empty with `flag == 0`: `v0 = -1`.
  - `osSendMesg(mq, msg, flag)`: room (`validCount < msgCount`, signed): `mq->msg[(first + validCount) % msgCount] = msg`, `validCount += 1`, `v0 = 0`. Full with `flag != 1`: `v0 = -1`.
  - `osJamMesg(mq, msg, flag)`: as `osSendMesg`, but `first = (first + msgCount - 1) % msgCount` first and the message goes at the new `first`.
- **Refused (the test aborts with a message)**, exactly where the C would call one of the two: a receive from an empty queue with `flag != 0`, a send or jam to a full queue with `flag == 1` (`OS_MESG_BLOCK`; the C would first store 8, waiting, at `[[0x800A7BC0] + 0x10]`), and a thread waiting on the other side after the operation (`[[mq + 4]]` after a receive, `[[mq]]` after a send or jam, nonzero; `__osThreadTail` at `0x800A7BB0` has `next = 0`). No scripted event sources yet (plan item 4): a test that needs a message to arrive while the game waits must put it in the queue first.
- **Probes.** Like the hardware doubles, their generated C is compiled a second time as `probe_func_X`; on the non-refused paths it runs on an ordinary state, so `tests/mq_doubles.rs` runs probe and double on the same state and requires the same GPRs, FPRs, `hi`/`lo`, Status and RDRAM (512 cases each: empty, partial and full queues, `first` anywhere, null and real destinations, flags around the blocking values, odd counts), a send/jam/receive round trip by the statement, and each refusal (and `break 6`, in the C and the double) in a child process.
- **What it unblocks:** callers of the three (the PI/SI/Pak drivers, the ROM-read chain's polled receives) now count them as satisfied callees (`next-function` flags them "via doubles"); the drivers below them (`osPiStartDma`, `osContStartReadData`, ...) still need their own device-register contracts.

### OS work, session 14
- Hardware doubles and probes (above); the four event-queue ports they unblock (`libultra_80088B70.rs`).
- **OS group 2** (`libultra_80089280.rs`): libaudio's bank patching (`func_80089290`: a bank's sound offsets made pointers once, each sound's three words, its wave's by type: 0 the book `+0x10` and loop `+0xC`, 1 the loop; the wave's first word by the table base), an offset table's patching (`func_80089488`), the sound player's 48-byte records (`func_800894D0` allocate, by shape `alSndpAllocate`: the first record with no sound, volume `(v * 0x7FFF) / 0x7F`; `func_80089570` the current record's `+0x28`; `func_80089590` free, `alSndpDeallocate`; `func_800895E0` a halfword `+0x20 = v & 0xFF`), and three empty functions (`80089280`, `80089288`, `8008937C`). All integer; no device registers.

### OS work, session 15 (`libultra`)
- **OS group 3** (agentC, `libultra_800899E0.rs`): `__osContGetInitData` (`func_800899E0`), `__osPackRequestData` / `__osPackReadData` (`80089AB0`/`80089CC0`; QUIRK: more than 7 controllers run the records over the status word and the count byte, which ends the loop at 9), `__osPfsReleasePages` (`8008A5F8`), an epilogue on its own (`8008BD90`, **guess**: the tail of the thread loop `8008BC30`), `memcpy`/`strlen`/`strchr` (`8008C2F0`/`31C`/`344`), `__osDequeueThread` (`8008CAC0`). `__osContPifRam` at `0x80149C70`.
- **The event queue** (`libultra_80096710.rs`): `alCopy` (`func_80096710`), `alEvtqPostEvent` (`8008FC3C`, delta-ordered insert inside `osSetIntMask(1)`..`(old)`, `AL_EVTQ_END` last with delta 0), `alEvtqNextEvent` (`8008FD60`; empty: type -1 and 0).
- **OS group 4** (agentC, `libultra_8008D22C.rs`): `__osEnqueueThread`/`__osPopThread` (`8008D22C`/`274`), `8008D410` (`[p] = 0`, **guess** `alSynDelete`), the bus parameter setters `8008DD50`/`8008F950` (identical code; `alAuxBusParam`/`alMainBusParam`, which is which a **guess**), `8008FA60` (**guess** `alSaveParam`), `__osPfsRequestOneChannel`/`__osPfsGetOneChannelData` (`8009094C`/`80090A0C`, `__osPfsPifRam` `0x8014D720`; QUIRK: for channel 1..3 a delay slot leaves `v1 = channel + 4`), `__osSumcalc`/`__osIdCheckSum` (`80090AB0`/`80090B24`).
- **OS group 5** (agentC, `libultra_80092250.rs`): `bcopy` (`80092250`, `memmove` semantics), `bzero` (`80092850`), `__osContAddressCrc`/`__osContDataCrc` (`80093A90`/`80093B60`), `__osSetSR`/`__osGetSR` (`80093C00`/`80093C10`, through the runtime hooks), `__osTimerServicesInit` (`80093DB0`), `osGetThreadPri` (`800941B0`), `800941D0` (**guess** `__osViGetCurrentContext`), an epilogue (`80094C70`), `__osPackEepReadData`/`__osPackEepWriteData` (`80094E44`/`80095048`; QUIRK: the read request's 8 data bytes are whatever was on the stack), `800963B4` (**guess**: a filter's `setParam` for `AL_FILTER_SET_SOURCE` only).
- **OS group 6** (agentC, depth 1, `libultra_80088450.rs`, 21 functions): `_freePVoice`/`_collectPVoices`/`_allocPVoice` (`80088450`/`80088488`/`8008FEB0`); `alBnkfNew` (`80089384`; QUIRK as in libultra: a zero bank or instrument offset becomes `file` itself); `osViSetMode`, `osViSwapBuffer`, `osViBlack`, `osViSetEvent`, `osViSetSpecialFeatures`, `osViGetCurrentFramebuffer` (`8008A2F0`/`A360`/`A3B0`, `8008C090`/`C390`/`C770`; `__osViNext` `[0x800A7F54]`, `__osViCurr` `[0x800A7F50]`); `osSetEventMesg` (`8008AE30`), `osCreateThread` (`8008B810`), `__osInsertTimer` (`80094028`); `__osResetGlobalIntMask`/`__osSetGlobalIntMask` (`80097990`/`80097D20`); `alSaveNew`, `alMainBusNew`, `alAuxBusNew`, `alEnvmixerNew` (`8008D510`/`554`/`5A8`/`72C`), `alEvtqNew` (`8008FDEC`); `lldiv` (`80097E60`). The constructors settle group 4's guesses: `8008DD50` is `alMainBusParam`, `8008F950` `alAuxBusParam`, `8008FA60` `alSaveParam`. (Names in functions.csv not yet updated.)
- `osCreateMesgQueue` (`func_800880E0`) ported; the message-queue doubles (above).

### Parallel group workers (process, session 15)
- Most groups were done by general-purpose subagents, each given a written brief (the session's rules, the per-function loop, the testing rules), its own worktree on its own branch with its own `CARGO_TARGET_DIR`, and a test-file name; each committed one group on its branch with a notes file (facts, testing, mutants, skipped). The lead reviewed each commit (the diff only adds lines apart from csv rows and `use` lists; no typed ROM data; no stray proptest-regressions; the attribution line) and cherry-picked it into main. Up to seven ran at once on this 16-thread machine (CPU 50-85%); a group of 4-9 functions took one to two hours.
- Cherry-pick conflicts were only ever in `imports.rs` and, once, a module where two groups inserted at the same place: take main's file and re-add the branch's imports (`add_imports.py`) or re-insert the port (`insert_ports.py`) rather than editing conflict markers.
- Hazards seen: `insert_ports.py` silently dropped helper functions written after a port (fixed); a proptest-regressions file from a buggy model run slipped into a group commit (removed while merging); an interrupted mutant run can leave a mutant in a module file (check `git diff` before committing after any interruption).

### Snapshots of the real game (session 16; `difftest::snapshot`, `tests/snapshots.rs`)
- Seven Project64 3.0.1 save states, made by the user on 2026-12-23, in `snapshots/` (**gitignored, never commit them**: they hold the game's code and data): `title`, `menu_pod_select`, `race_start` (on the grid, the first Tatooine track), `race_mid` (lap 2 of 3, 4th of 12), `race_crash` (the pod breaking apart), `race_boost`, `race_finish` (the results; the race's pools are already empty). A test without them prints `SKIPPED` and passes.
- **Layout** of `<name>.pj.zip`'s first member, little-endian: magic `0x23D8A6C8`; the PC, a **u32 at `0x4C`**; the 32 GPRs, 64 bits each, from **`0x50`** (not `0x54`; checked: `sp` lies in the running thread's stack and `ra` in code), whose upper halves aren't kept up; 8 MB of RDRAM from `0x75C`, as words, which is how `n64mem::Rdram` has them. The ROM's `0x1000..0x99000` is what RAM has at `0x80000400`.
- They were taken at any moment of a frame (the PC in `func_800073A4` or `func_8008B14C`). `main_thread_alone` makes that the beginning of a frame of the main loop: no other thread waits on a queue, the main thread runs, the RSP's and the controllers' pending answers are there.
- **`calls_*`**: some frames of the main loop (`func_8002F750` from `0x8002F808`) run as C, and calls picked on the way (each function's first 3, then the powers of two, then every 1009th) run again as C and as port from that very state, nested calls included; the whole memory and the registers must agree. Three frames: 552 different functions, 14,795 calls compared, none different.
- **`frames_*`**: the loop as C against the loop with **all ports at once** (they call each other, no ported C runs), the whole memory compared after each step of the loop. `SNAPSHOT_FRAMES=n` for longer runs (by default 20 in a race and 400 in the menus; 3600 take two to three minutes for each save), `SNAPSHOT_SEED=n` for other buttons, `SNAPSHOT_LIST=dir` writes which functions ran.
- **Result: 3600 frames (a minute of play) from each of the seven, identical**, and 17 walks of 5000 frames and 8 of 1800 with other buttons (about 1.2 billion calls of ports) as well. `frames_pages_*` send the menu from the choice of a pod to each of its pages 0 to 19 in turn, by the game's own `func_800469B4(menu, page)`, with and without a circuit (`+0x6C`), and tap on from there: 120 such runs of 2000 frames, identical. Altogether 950 of the 1321 ports ran. The others are mostly the start-up, the controller pack and the EEPROM, what only two players have, other tracks and planets, empty functions. In a race the made-up controller holds forward and the button that goes, with other buttons now and then, but not Start; in the menus (and in a race with a seed from 100 on) it taps one button after another, so that pages go by, a race is chosen, loaded and begun, the pause comes and goes.
- **What it found**: `func_8005CBD8`, the message that begins a race, left two values out of `$at` (`-0x21`, `-0x41`: the masks of the bits it clears). No memory was wrong. Its own test couldn't see it, because on made-up states its callees overwrite `$at` before the first double records the registers.
- The machine around it: devices idle, the RSP and RDP done at once, the picture shown once a frame, a controller, no pack and no EEPROM, `osGetCount` going on by a fixed step at each look, a frame of 1/60 s. So timing, sound heard and pictures drawn are not what is compared: memory is, display lists and sound command lists included.
- **The hook that makes it possible** (`oracle::entries`): build.rs compiles each function's C as `c_func_X`, and `func_X` is an entry of the oracle's that calls it, or whatever the thread's hook says (`entries::with_hook`, `entries::original`). It replaces the separate "swap" binary planned in session 4.
- Seen in the race's saves (**guess**): the pool `Test` has its 12 elements at `0x8024748C`, `0x1EE8` each, the racers; bit `0x20` of `+0x60` is the player's, `0x800000` the boost's; `+0x1A0` is the speed (546 with boost, 231 in the middle of the race, 0 on the grid and crashed).
- RDRAM buffers have 64 KB of address space without memory before and after them (`n64mem::buffer`): a read outside RDRAM always faults. Before, it could read the neighbouring test state and pass or fail by chance (`heap.rs` did). `difftest` prints the test's name and the stack when generated C aborts.

### The runtime: how the game runs by itself (design, session 17; crates `runtime` and `racer`)
**The idea.** Everything of the game and of libultra that has code runs as it is, on its own records in RDRAM. The runtime only plays the parts that aren't code: the machine's devices, the interrupts, and the switch from one thread to another. So thread lists, message queues and timers are the original's own, and memory can be compared with the original's.
- **Linking.** `game` calls everything by its C symbol. In the tests the oracle defines the symbols; in the program the crate `racer` does (its build.rs writes one `func_X` for each port). `runtime` defines none, so it links with either: with the oracle for the comparison of C and ports, with `racer` for the program.
- **Functions on device registers** (`game::os`). They were step-by-step doubles in `difftest::hw` and `mq`, each checked against its C. They move to `game::os` as ports that read and write registers through two new hooks, `runtime::io_read`/`io_write`. In the tests the hooks lead to the words a test injects (the same doubles as before), in the runtime to its devices. One copy of the code, checked against the C by the same tests.
- **Threads.** Each thread of the game gets a thread of the computer's (for its own stack), and only the one holding the baton runs. `__osDispatchThread` (`8008D284`, no C) is the only place it changes hands: it takes the first thread of the run queue in RDRAM as the original does, loads its registers from its record, and hands over. A thread that never ran starts at its record's PC. Nothing runs at the same time as anything else, so a run can be repeated exactly.
- **Interrupts** come only at known points: when Status is written with interrupts allowed (every libultra call ends in `__osRestoreInt`), when the counter is read, and in the idle loop. Then `__osException` (`8008CB10`, no C; written from its disassembly) does what the original does: registers saved in the thread's record, the events' messages sent by the table at `0x80149D00`, a higher thread switched to.
- **Time** is counted, not measured: every such point and every register access takes a fixed number of the counter's ticks, and the idle loop jumps to the next event. So the same start gives the same run. (A program with a window will tie it to the clock on the wall later.)
- **Devices.** VI: an interrupt per picture (59.94 a second; PAL 50), the line from the time. PI: cartridge reads done after the time the bus takes, then its interrupt. SI: the PIF's 64 bytes with their commands: controllers, a 4 Kbit EEPROM, no controller pack. SP and DP: a task is taken and said to be done after a fixed time (a picture's by both, a sound's by the SP). AI: two buffers that play for as long as they are at the rate set.
- **Start.** What the cartridge's start-up leaves: 1 MB of the ROM from `0x1000` at `0x80000400`, the words at `0x80000300` as the snapshots have them (NTSC, ROM at `0xB0000000`, 8 MB), the rest 0; then `func_80000400`.
- **What a run is compared on:** the C and the ports, on this same runtime, all of RDRAM after every picture.

**Which of the 53 are reached** (by calls and by pointers in the tables, from `80000400`, the four threads and the exception handler):

| | |
|---|---|
| Ports (their C can be compared) | the boot `80000400` `80000450` `8002F550` `8002F750`; the ROM readers `80011CDC` `80011D60`; the queues `80087E80` `8008C7B0` `8008C930`; the managers `8008BC30` `800947F0`; `8008B580` with `80093C20` `80093C30` `80093C80` `80097950`; `800944E0` (the PI manager's, by pointer); the 20 on devices and caches of "Device registers" and "Hardware doubles" |
| The runtime's own (no C) | `8008C550` count, `80097980` compare, `8008CB10` exceptions, `8008D284` dispatch, `80093CD0` instruction cache, `80093D50` TLB |
| Not reached: refused with a message (`800827C0` and `8008C7B0` have ports all the same) | `8008C560` `8008C57C` `8008D400` have no caller; `8008D450` only for addresses outside KSEG0/1; `800945C0` `800952A0` `80095820` `800979F0` `80097B80` belong to the 64DD or to `osEPiStartDma`, which the game doesn't use; `800827C0` (model_error) only on a damaged model |

**As built** (session 17). It boots: `cargo run --release -p racer` starts from `baserom.z64`, with no snapshot and no C linked in, and is at the title screen after about 1750 pictures (29 s of the console's time, 1.5 s of ours). The page of the menus, `[0x80118EF8]`, goes 0 (start-up), 0xE (the introduction), 1 (the title).
- **The program:** `racer [--rom FILE] [--pictures N] [--every N] [--watch ADDRESS,...] [--dump FILE]`. It prints how far it came and one number for all of RDRAM (`Machine::sum`). A dump has the ROM's data in it: only ever into `dumps/`.
- **The check:** `crates/difftest/tests/boot.rs` runs the same start with the C and with the ports, both on this runtime, and compares all of RDRAM after each of 1900 pictures: once with nothing pressed (to the title), once with buttons pressed by a fixed plan (pages 0, 1, 2, 3, 9, 0xC, 0xD, 0xE, 0x12). No difference. `BOOT_PICTURES=n` changes how far, `BOOT_LIST=file` lists the functions called. The program ends with the same number for its memory as the test's ports do. With one line of `func_8002F750` broken on purpose the test fails.
- **What this check can't see:** what both runs share. That is the runtime itself (devices, interrupts, thread switch, time), `recomp_entrypoint`, and the functions of `game::os` that touch registers, whose C can't run on the runtime; those are checked one by one against their C (probes) or the ROM's instructions. For the runtime there is only the rough check: against the `title` snapshot, at a similar moment, the code is the same, the data segment and `0x80200000..0x80400000` to 99.8 %; the rest differs by timing and random numbers.
- **`func_8002F750` never returns,** so it is tested by `difftest::endless`: both sides run until a chosen call of a callee and are compared there (`tests/boot_functions.rs`).
- **The game doesn't wait for the picture.** It has three pictures and starts the next as soon as one is free, so how long the graphics chips take sets the frame rate, and with it the length of a step of the game. Our times are estimates (`DRAW_SP` 1/45 s, `DRAW_DP` 1/100 s, about 30 a second), not measured. The snapshots, from an emulator, have steps of 9 to 17 ms. Whoever adds graphics has to decide this.
- **Small differences from the console:** a waiting thread's saved return address and FCR31 are constants; only the rounding of FCR31 counts; the PIF has no controller pack; the EEPROM's content is not kept in a file yet.

**Of the 53, 42 ran** in the test or the program: 40 by name in the list of `BOOT_LIST`, the entry `80000400` and the exception handler `8008CB10`. Not one was called: `800827C0` `8008C560` `8008C57C` `8008C7B0` `8008D400` `8008D450` `800945C0` `800952A0` `80095820` `800979F0` `80097B80`. So the table above, made by reading, was right. In all, 999 functions ran.

### The picture (session 18; crates `gfx` and `racer`)
**Decision:** our own renderer, in software, drawing into RDRAM as the console's chip does. RT64 (MIT) would have been the other way, but it is C++ that wants clang-cl, and it would not tell us when a display list is wrong. This one has no dependencies, gives the same picture on every run, can be looked at without a window (PNGs), and can later be what a renderer on the graphics card is checked against, as in the user's Perfect Dark project (its `n64::rdp`; ideas only, no code taken).
- **`gfx::rsp`** walks an F3DEX2 list (matrices, vertices, lights, texture coordinates from normals, fog, clipping) and gives out screen triangles and the RDP's own commands. **`gfx::rdp`** draws them: 4 KB of texture memory with the odd rows' halves exchanged, tiles, three-point filter, levels of detail, both rounds of combiner and blender, depth with its slope packed in 16 + 2 bits, coverage from 8 points a pixel, dither. **`gfx::vi`** makes the screen's picture from the VI's registers.
- **In one-round mode the combiner takes its second settings, the blender its first.** With the blender's second the text was solid blocks.
- **What the game uses** (seven snapshots): 31 other modes, 22 combiner settings, no point lights, no command that isn't known. Its matrices' product comes ready made (`G_MOVEMEM` 0xE and `G_MW_FORCEMTX`).
- **Two sizes:** 320 by 240 in the introduction, the title and the demo; **320 by 480 interlaced** in the menus and races of the snapshots (stride 640, every other line a half picture; `vi::picture` gives all lines at once). The depths are at `0x8014D800`.
- **The runtime's hook:** `Devices::painter`, called when the RSP is started on a display list, before it says it is done. Drawing takes no counted time, so a run is the same with and without; only the depths and the three pictures differ (`boot.rs`, `the_game_goes_on_as_before`).
- **Speed:** 10 to 18 ms for a race's picture of 480 lines (12 workers, each its own lines); there are 33 ms. `profile.dev.package.gfx` is optimised, or the tests would take minutes.
- **The program:** `cargo run --release -p racer` opens a window (`--rom`, `--save`); with `--pictures N` it has none, as before, and `--png DIR` writes pictures. Keys: arrows, X = A, C = B, Z = Z, Return = Start, A/S = L/R, I J K L the yellow buttons, T F G H the cross, F11, Escape. Controllers by their usual layout, the USB N64 adapter by its button numbers (from the Perfect Dark project; not tried here yet). The EEPROM is in `save/racer.eep` (gitignored). `cargo run -p racer --example pads` lists controllers and what they send.
- **Looking at the snapshots:** `cargo run --release -p difftest --example draw_snapshots dumps/pictures`. The pictures are the game's: only into `dumps/`.
- **Checked by:** scenes worked out by hand (`gfx/tests/scenes.rs`); the snapshots drawn by one and by seven workers (`tests/pictures.rs`). **Not checked against a console or another renderer:** the pictures were only looked at.
- **The VI's smoothing** (`vi::Look::Console`): edges mixed with their neighbours by coverage, the dither's dots taken out, "divot", gamma, then stretched smoothly to the window. F10 shows the bare pixels instead. From the published description of the chip; looked at, not compared with a console.
- **Not there:** noise as the chip makes it (ours is fixed to the pixel), positions in the microcode's own fixed point.

### Without the ROM (session 18; `assets::folder`, `picture`, `sound`)
The user's aim: nothing of the original in the program or the repository. Somebody supplies a ROM, an automatic step takes everything out into a gitignored folder, the game runs from there; then tracks, vehicles and so on of one's own.
- **What the game needs of the ROM is data only.** With the program (ROM `0x1000..0x98BF0`), the RSP's programs and their data and most of the header blanked, a run into a race (4400 pictures) has the same pictures and the same RDRAM, except where that code lay. Of the header the bus's speed (`+0`) and **the clock's rate (`+4`)** count: `osInitialize` makes the timers' rate of it (without: 46.9 instead of 45.6 MHz).
- **`racer` makes the folder `assets/` itself** if it isn't there, from the ROM named or one lying in the working folder (5 s, 3900 files, 100 MB), and never reads the ROM again; a start takes 0.8 s. `cargo xtask extract` does the same. `manifest.json` says when the folder is finished: an interrupted one is made again. (Renaming a folder just written fails on Windows now and then: "Access is denied".)
- **A cartridge is put together from the files at each start** (`folder::cartridge`), so the ported code and its addresses stay as they are. It is byte for byte the ROM's where anything is read, checked at the end of every extraction and by `assets/tests/folder.rs`.
- **Files in `custom/` go before those of the same name in `assets/`.** Seen in a race: textures repainted as ordinary PNGs of twice the size.

| Files | Form | One's own |
|---|---|---|
| `textures/`, `sprites/` | PNG with the original's numbers and palette (the PNG's kind is the format) | any PNG: brought to the original's size and number of colours; the smaller versions made from it |
| `splines/` | JSON | any number of points |
| `models/` | unpacked, as in memory, and a mask of which words are addresses | as such; **no editable form yet** |
| `sounds/` (53 banks, 1159 samples) | WAV, with the VADPCM in a chunk of its own | **not yet**: needs an encoder |
| `tracks.json` | name, model, spline, planet, champion of the 25 tracks | names no longer than the original's room |
| `data.bin` | the rest of the data segment: pods' numbers, texts, tables | as such; to be split up as it is understood |

- **The compressor is the original's**, a classic LZSS with a binary tree, down to a fault of it (QUIRK in `lzss.rs`: "none" is place 0 and gets removed from the tree like a string). All 92 packed models come out the same.
- **The sound area** `0xAF4B0..0x102ABB0`: the main bank (bank `0xAF4B0`, samples `0xB8960`, both in the code), then by tables at `0x8009A3A8`/`A460` and `0x8009A4BC`/`A574` two of 23 banks (the racers'), and at `0x8009A5E0`/`A690` six more. No sequences: the music is samples. Every bank has one instrument, all books are 2 by 4. Played at 22050 Hz.
- **Where a block's own files don't fit in its place**, its table stays and its parts go behind the cartridge's end: the game only wants them one behind the other. Tried with a longer spline: the race is the same.
- **Textures of one's own** go behind the originals': `custom/textures/1648.png` to `1699.png` (the game's table has room for 1700, 1648 are the original's). Numbers left out between them get a tiny one.
- **Not possible yet:** more models or tracks than the original has; more than 52 new textures; a main bank with another number of sounds.

### Track models (probed after session 18; `tools/track_tree.py`)
Read with a throwaway reader over the 25 tracks: 93 to 99.9% of each file's bytes explained (median 98.8%), no triangle that doesn't decode, every mesh's collision counts add up; drawn from above, ground, collision and spline lie on one another. **Facts** unless marked guess. **`assets::track` reads and writes them** (session 19): all 25 come out byte for byte the same.
- **Header:** `"Trak"`, node offsets up to -1, then optional `"Data"` (count, words: `"LStr"` and three floats each, places of lights), `"Anim"` (offsets up to 0), `"AltN"`, `"HEnd"`. Tracks have 6 node words: `[0]` the track, `[1]` the same node again, `[2]` a `0xD065` node with one child, a `0xD066` (**guess**: the backdrop that goes with the camera), `[3]`..`[5]` empty `0xD065` nodes, one per course that uses the model: what the flight before the race moves (`func_8005E1A4` takes words `+0xC`..`+0x14`). Every offset in a file is from its start and has its bit in the mask.
- **Node:** type `+0`, flag words `+4`, `+8`, halfwords `+0xC`, `+0xE`, word `+0x10`, count `+0x14`, children `+0x18`; sizes `0x3064` 0x3C (box of 6 floats at `+0x1C`; `+0x34`, `+0x38` are 0 in the file: the game keeps the addresses of two display lists there, `func_800374C4`, so whatever is put behind a shorter one is overwritten), `0x5064` 0x1C, `0x5065` 0x20, `0x5066` 0x44, `0xD064` 0x4C (3x4 at `+0x1C`), `0xD065` 0x58 (and a pivot), `0xD066` 0x2C. The children of `0x3064` are meshes. A node or a list can be used more than once. Names and shapes agree with what SW_RACER_RE says of the PC version.
- **Mesh** (0x40): material `+0`, surface `+4`, box `+8`, groups `+0x20` (u16), their kind `+0x22` (3 triangles, 4 quads, 5 strips), strip lengths (u32 each) `+0x24`, collision points (s16 x 3) `+0x2C` and how many `+0x38`, display list `+0x30`, vertices (16 bytes, the N64's) `+0x34` and how many `+0x3A`. **A mesh can be seen, solid or both.** Lists only use `G_VTX`, `G_CULLDL`, `G_TRI1`, `G_TRI2`, `G_ENDDL`. All points are s16 in world units: the solid ones of the 25 tracks lie within 17000 of the middle.
- **Material** (0x10): flags, texture part `+8` (0x40; formats, sizes, the reference at `+0x38`), drawing part `+0xC` (0x34: combiner, blender, colours).
- **Surface** (0x40): what the ground does. Halfword `+0` bits (`func_80066A80`, `ground_kinds`), kinds `+0x2C` by bit (0 ZOn, 1 ZOff, 2 Fast, 3 Slow, 4 Swst, 5 Slip, 10 Swmp, 13 Lava, 14 Fall, 15 Soft, 17 Flat; all names at `0x800AABA0`, `func_800438BC`), light and fog from `+4` (`func_800408D0`, `func_80040CE8`), echo bit 0 of `h[+0x30]`, **zones** `+0x34`/`+0x38`, triggers `+0x3C`.
- **Zones:** the pod's word `+0x26C` loses the bits of the ground's `+0x34` and gets those of `+0x38` (never the low 8). The track's groups carry such bits in their flag words above the low 8, so driving over a piece of ground decides which parts of the track exist for it (**guess**: drawn and solid). A new track can have all bits set everywhere.
- **Trigger** (0x2C): place, direction, width `+0x18`, height `+0x1C`, node `+0x20`, kind `h[+0x24]`, flags `h[+0x26]`, next `+0x28` (`func_800665A4`, `func_8007D3CC`). The kinds go with the planet: 1xx, 2xx, 3xx, 5xx.
- **Which parts are there** (session 19). A node's first word `+4` is for looking, the second `+8` for hitting. A camera of a race wants all of 6 and the course's bit, and any of its zone bits (`+0x158`, `+0x15C` of the camera); a pod wants 2 (above a speed of 150 also 4) and the course's bit, and any of its zone bits. **The course's bit:** 0x20 for course 1, 0x40 for 2, 0x10 for 0 and 3 (`func_8005EF08`): up to three courses of a planet share pieces in one model. By this rule all 5123 pieces with a solid side are solid and none of the 6294 without.
- **Boxes count:** the game looks at the box of a group and of a mesh before their faces (`func_80003BF8`); whatever moves needs new ones.
- **Animations** 0x12C bytes: kind in the low 4 bits of `+0x100` (2 texture, 8 turn, 9 place, 10 size, 11 and 12 the texture's place), keys `+0x104`, times `+0x11C`, values `+0x120`, target `+0x124`.
- **Texture part** (0x40): scale of the coordinates `+0x14`, `+0x16` (as `gSPTexture`), up to six tiles of 0x10 at `+0x1C` (mirror, clamp, period, size: `func_80036314`), the reference `+0x38`.
- **The mask** also marks some empty addresses: triggers' and surfaces', child lists and the children in them, the header's nodes and the ends of its lists.
- **No track uses** the nodes `0x5065` and `0x5066`.
- **The start line** is the race's path's point 0: the grid stands 100 behind the path's start, 30 a row, 20 between two pods, rows of 4 and 3 (`func_8005F33C`).
- **The order textures have in a model** is the order they are loaded in, and that changes how long loading takes by a few ticks. The game measures its steps by the clock, so such a race slowly parts from the other one. With all else turned round and the textures in their old order the pictures are the same to the byte (`racer/tests/race.rs`).
- **By the track's number, not in its model:** the flight's spline (`FLIGHTS`), the moving things of the planet (`SCENE_MODELS`), snow or rain, a few boxes in the code (`[race + 0x1AC]` planet, `[race + 0x1C0]` course). The Boonta Training Course (planet 0, course 0, model 115, spline 74, flight 0x19) is the smallest set and open from the start.
- **Room:** 3.3 MB of the heap are free in a race on that track (its model is 0.2 MB, the biggest 0.77 MB). 1648 textures of at most 1700. The menus to a race, unseen: under 4 s.

### A race without the menus (session 19; `racer::race`, `racer --race TRACK`)
`racer` is a library too. `race::to_the_line` taps A through the menus (6 pictures of 16) and writes the track's number into the menu's record while the game stands still: `[[0x800A2068] + 0x5D]`, which `func_8004F358` hands to the race; also no tournament, 12 racers, 3 laps. So locked tracks work too. The race's judge is at `[0x800A2090]`: state `+8 & 0xF` (4, 5 the views before, 0 the countdown, 1 the race, 2 over), time `+0xC`. The countdown is there after some 1130 pictures, 2 s of ours if nothing is drawn. The EEPROM is a fresh one and is never written. All 25 tracks: `cargo test --release -p racer --test race` (unoptimised it takes minutes).

### The sound (crate `sound`, session 20)
- **The way:** every 49 ms the game (libaudio, ported) makes a list of commands for the RSP, 1088 samples at 22,048 a second, 200 to 300 commands in a race. `sound::mixer` does what the microcode does with it, `racer::speaker` plays the buffers the game gives the AI (crate `cpal`, Apache-2.0). `racer::mixed` puts the mixer into the machine, best right after the switch on: a voice's state is kept from list to list.
- **The microcode** (ROM `0x9A050`, data `0xAF1F0`, boot `0x98BF0`) is the audio library's first command set: 1 unpack, 2 clear, 3 envelope, 4 load, 5 resample, 6 save, 7 segment, 8 buffers, 9 volumes, 10 move, 11 factors, 12 mix, 13 interleave, 14 one pole, 15 loop. All appear in races but the one pole (14). `assets/` hasn't got it, and nothing of it is in the repository.
- **Its table for changing pitch** (64 times 4 factors) follows a formula: a low pass at 192/255 in a Kaiser window of 256 points with 7, times 26287.41, rounded. All 256 numbers come out.
- **Checked against the microcode itself:** `sound::chip` is the RSP, an instruction at a time, only for tests. The same RDRAM to the bit for 30,000 random sets of lists (1500 in the test) and for all lists of six races (5700). Both tests need `baserom.z64` and say so if it isn't there.
- **When it is mixed:** 4 ms after the task's start (`MIXED` in `devices.rs`). The game asks the cartridge for samples while it makes the list, which takes no time here; in two lists of three some arrive after the start, at most 1.5 ms. Mixed at once, voices began with rubbish. For the game the task takes as long as before, so a race is the same with and without sound.
- **Two clocks:** `sound::stream` keeps some 80 ms waiting, playing at most half a percent faster or slower for it.
- `racer --pictures N --wav FILE` writes what is to be heard (for `dumps/`). F9 in the window: sound off and on.

### The track editor (design; stages 1 to 6 built)
**As built:** crate `editor`. `scene.rs` takes a track apart, `draw.rs` draws it on the processor (so the window and `editor --png FILE --track N --view start|above --layers seen,solid,path,...` show the same), `describe.rs` says what a thing is, `app.rs` is the window (eframe 0.34, the last for Rust 1.92). It reads through `folder::cartridge`, as the game does, so `custom/` counts. "Play" starts the program itself with `--race N`.

**Changing an original (stage 4):** `change.rs` has the changes (move, turn, size, copy, delete, texture, kind of ground, triggers, points of the path), each a function on the model's and the path's structs; `document.rs` the steps back and forward (whole states, cheap by the model's `Arc`s) and the files: only what differs from the original is written into `custom/models`, `custom/splines`; what is as the original loses its file there; a file that goes or is written over is kept in `custom/before/<time>/` (the first and the last twenty times). Facts it stands on, found over the 25 tracks:
- No node, mesh or surface is used in two places, no model or path by two tracks: things can be changed where they are. Points are kept in the space of the nodes above (`Placed`, `Pivoted`), in whole units: a move is always counted from how things were when they were chosen, or rounding adds up.
- A group's box is the box around its meshes' (4909 of 4909), a mesh's the one around its points and vertices (all but one of 11885, whose box is empty in the file).
- **A mesh is not a thing:** meshes go by material, so three towers that look alike are one mesh, and a tower with its roof is three (22 to 183 meshes of a track have several things in them, up to 64). `apart.rs` takes the meshes apart when a track is opened, by common corners (but not those whose ground has triggers: 186), and puts the parts nobody changed together again for the files, so an unchanged track still comes out as the original. `Scene::things` finds which pieces make one thing, by their shapes: one lies on the other, stands on its foot, has a seam with it, or they are what is seen and what is solid of the same; nothing larger than 600 to a side (landscape) goes along. A click chooses a thing.
- **What is seen and what is solid are mostly different pieces in different groups** (for looking `..FF`, for hitting `..F9` in the low bytes of the first kind, `..FB`/`..FF` of the second). A thing moved into another part of the track needs that part's zones for both: it gets a group of its own under the first node, with all low bits and the zones of the place (`change::belongs`). Put into the ground's own group it is solid and can't be seen.
- **Many pieces are sheets**, with nothing behind them, seen and solid from the front only.
- **A surface of zeros is like none** (`func_80040CE8`, `func_80066A80`, the light's flags `h[+0xA]`): 2380 solid meshes have none, and get such a one when a kind of ground is wanted.
- **A trigger only works while a pod is on the ground whose surface has it** (`func_800665A4` gets `[surface + 0x3C]`); the game has room for 30 at once (the pool `"Trig"`; up to 33 are in a track, made as they are needed).
- Walls: the pod is a ball kept out of the whole track's solid faces (`func_800678A8`, the tree `[pod + 0x13C]` is the first node), and its way of each step mustn't go through one.

**A track of one's own (stage 5):** `recipe.rs` is what is kept (`custom/tracks/<name>/track.json`: points with width, lean, two walls and the kinds of ground up to the next point; four textures by the original track they are from; sky, hills, the place it takes). `bake.rs` makes the model, the race's path and the flight of it in some 10 ms, so it is made again at every movement of the mouse. `own.rs` puts it into the game and out again; `in-game.txt` beside the recipe says where it is; the name in the menu gets as much room as the original's took. `coats.rs` finds the textures of a track that can be repeated and what each is used for. `app/mine.rs` is the window's part. Facts it stands on:
- **The path's numbers.** `ids[1]` a point's own number, by which tables are looked up (`func_8003A568`, `func_8007EE98`); `ids[2]` the number of the second way at a fork; `ids[0]` the own number, or the one that points beside each other at a fork share (`func_8007FDC0` measures the ways by it). A plain loop: `[k, k, -1 x 7, 0]`. The spline's first word `0x10000`: bent by the handles. **At most 250 stretches** (`func_800801B8`), or there are no laps. A first point that nothing leads to: a track from one place to another.
- **The road must be one piece for each stretch.** When a track is loaded the game notes for ten places of each stretch the mesh below the path (`0x8011DCF8`, mesh `+0x3C`); a pod is found on the path again by the ground below it (`func_800807E0`). A mesh below two parts of the path far from each other gets a bit that makes it count for neither.
- **Start and grid:** point 0 is the line; the posts and the sign are put there by the code (`func_8005FA38`); the grid is 100 behind it (`func_8005F33C`), so the road before point 0 should be straight and wide for some 250.
- **A lost pod** is put back on ground without the bits `0x16000` (lava, fall, not here), with nobody within 900 (`func_80070BBC`). If there is none it looks for ever: the editor doesn't let a track be only of such ground.
- **How much a picture can have:** two lists of `0x13880` bytes, 10,000 commands each, and nothing checks it. The pods, their smoke and the display take up to 5464 of them (first half minute of all 25 originals, all pods in view), the originals' pieces 214 to 1046. A piece costs up to 17. **The game leaves out what isn't in view**: by a group's box and then each piece's, beside, behind, or farther than one sees there (`func_80036A1C`). So a track's length doesn't count, only its fullest place: the editor looks round from a camera every 250 (`bake.rs`, `busiest`) and leaves the pods 6000.
- **Length:** a road along the Spice Mine Run's way, 68000 round, is raced by all twelve in 208 s, with 2.7 MB free. Roads along all 25 originals' ways fit, up to 92,700 round; baking takes 70 ms at most.
- **Memory:** 2.67 to 3.48 MB are free in a race on the originals; the first loop leaves 3.4.
- **The flight before the race** moves the header's node 3, 4 or 5 (by course): that node needs one animation of its place, and the path is a spline of its own by the track's number (10 points, open).
- **What goes by the track's number and so can't be chosen yet:** the flight's spline, fog (`fog_of`), how good the other racers are (`0x800A5A2C`), which way they take at some forks (`fork_known`, planets 1, 3, 4), sounds along the way, music, snow, the zones' grid of tracks 2 and 11 (`0x800A5B5C`), moving things (`SCENE_MODELS`; they stay hidden). None of it disturbs a plain loop: it was raced in all 25 places, each with its own textures and sky.
- **What goes for a fork** is under "Side roads" below.
- **Measured on the originals:** the path 6 to 10 above the ground, the road 120 to 240 wide, points some 600 apart, hardly any slope above a quarter.

**Side roads (stage 6):** `Recipe.sides`: each leaves at a point, comes back at a later one and has points of its own. `bake.rs` makes both roads whole and takes out what lies on the other (`join`, `level`). Facts it stands on:
- **Numbers at a fork.** `ids[0]` is in all 25 originals the longest way from the start counted in points, so points beside each other share it; `ids[1]` stays the point's own number; `ids[2]` is the number of the extra stretch. In the originals no fork is at the start and no way comes back at point 0; the editor keeps to that.
- **Which way the other racers take:** drawn at random at each fork (`fork_drawn`); `fork_known` forces a way only in certain stretches of the places with `[0x800A5B6C]` 1 to 6.
- **The seam:** two roads count as one ground where their heights differ by less than 45, near a fork by less than 160: in a leaning bend the outer edge lies that much above the side road, and with 45 there was a hole in the wall.
- **Raced:** twelve pods for 60 s over tracks with forks: all come round, most use the side roads, at most 6136 of 10,000 commands. Pods are wrecked in pairs, by each other: 5 without a fork, 9, 2 and 0 with one.

**Scenery (stage 6):** `scenery.rs`. A recipe names a thing by its track, its middle and its size (never a copy), or by its file in `custom/scenery`; place, height, turn, size, and whether pods run into it. Facts:
- **8777 different shapes** in the 25 tracks, found in some 0.05 s a track. Wider than 600 counts as landscape.
- A thing stands on the ground by the outline of its foot, so that one corner just touches and none hangs.
- Where the original has nothing solid for a thing, the solid shape is made of the faces that are seen.
- **Raced:** 30 things of six planets and two huts from Blender: all round after 57 s, at most 4885 commands, 3.2 MB free.

**Models from Blender (stage 6):** `model.rs` reads `.glb` with the crate `gltf` (MIT/Apache). One metre is 10 of the game's units. Objects with "solid" in their name are what pods run into and aren't seen; without any, the seen faces are solid.
- **Pictures** become 64 by 64 with 16 colours, or 64 by 32 (32 by 64) with 256, whichever is more like the original; the numbers in the texture's description are as the originals have them. No smaller versions, so far away they flicker a little (**guess**, not compared).
- **Limits:** the largest mesh of an original has 1080 seen faces and 393 solid ones; the editor makes pieces of 300. Every solid mesh of the originals has a material, also the 2601 that can't be seen: so ours do too.
- `own.rs` gives the textures numbers when the track is saved, the same picture the same number in all tracks; ones that no track needs go to `custom/before`.
- The tests' model, `crates/editor/tests/data/hut.glb`, is our own: `hut.py` beside it makes it in Blender.

**Strips, tunnels, light, running textures (after stage 6).** Each stretch has a `Bed` in the recipe: ground, strips (from where to where across and along, ground and texture of their own), a roof, light and fog. The road's rows are cut where strips begin and end, and the rows beside them too, so nothing gapes (tests in `own.rs`). Facts they stand on:
- **The ground's record** (`func_80040CE8`, `func_800408D0`, `func_80066A80`): byte `+2` bit 0 fog, bit 1 a far distance of its own; bytes `+3..5` the fog's colour; `h[+6]` where fog begins, of 1000 (996 as a rule); `h[+8]` how far one sees (1000 in a tunnel, up to 5000); `h[+0xA]` how the light is meant (1, 2: the first and second light; 4, 8: their vectors are places, not directions; 0x10: all at once, on the start line of nearly every original); bytes `+0xC..E` shade, `+0xF..0x11` light; floats `+0x14..`, `+0x20..` the two vectors; `h[+0x30]` bit 0 echo. **It all lasts until other ground says something else**; a piece without a record changes nothing. Light goes over slowly unless 0x10. The first halfword's bits 0x10 and 0x20 go to `[pod + 0x64]` bits 7 and 10; what for isn't known.
- **A stretch's own road, walls and banks** (`Bed::coats`), and any texture turned by quarters (`Named::turns`): with 0 its left to right goes across the road or down the wall, its top to bottom ahead. Both walls hang from their top. **`Bed::tint`**: the light on a stretch, so many times red, green and blue; it goes over halfway from one stretch to the next, and a tunnel that has one isn't dark besides.
- **How long a piece can be** depends on its textures' numbers (`st` goes to 32767): counted by stretch, or one fine texture cuts up the whole track and there is far more to draw.
- **Running textures:** an animation of kind 11 (across) or 12 (along) with the material as its target, from 0 to 1 or back in the time one picture takes (`func_8000651C`: the texture's halfwords `+4`, `+6`). One run is one picture, so the mirror bit of that direction must be off. Measured in a race: 0 to 1 runs to the right, or ahead.
- **A lost pod** looks a tenth of a stretch at a time for ground without kinds 13, 14, 16, with nobody within 900 (`func_80070BBC`).
- **Clear dots:** only a material whose drawing word 7 has 0x4000 leaves them out; the others paint them in their colour. (The "light dots" and "holes" in walls were only a fault of the editor's own view.)
- **Side roads and tunnels:** no roof where two roads are one; the editor says so. A road over a tunnel must be higher.
- **Raced:** twelve pods over strips, two tunnels and a pool of lava: all go round.

**Things that burst and fall (triggers).** Facts:
- **When a trigger goes off** (`func_800665A4`): only the ground a pod is on is asked. Most kinds go off within half their width of the nearest place of their line (so a whole width beside its middle) and half their height; 102 and 104 are gates: the pod has to come through the line. Flag bit 2: not below a speed of 150; 0x20: the player only.
- **A thing that bursts** is a group under a node of its own (`0x5064`), which the trigger hides, seen and solid; pieces and a bang come from the planet's list of models (`SCENE_MODELS`). Kind 202 on Tatooine, Ando Prime and Baroonda, 102 on Oovo IV (there the gate must stand before the thing); the other planets have no such model or no original does it. Each seen in a race: a pod goes through a hut that bursts and stops at one that doesn't. The flying pieces go along with the pod that hit it.
- **203 and 106**: a whistle, a bang and smoke ahead of the pod (`func_8007E988`, `func_8007EB7C`), up to eight at a time, on any planet; no harm done. 203 is for the player's pod only.
- **Chains:** a surface has one trigger, a trigger one next. So pieces of road that share a trigger all get the same chain (`bake.rs`, `put_triggers`). Room for 30 in a race.

The design:

A program of its own, `cargo run --release -p editor`: opens the 25 tracks and makes new ones. It writes what the game reads already (a `Trak` model, splines, `tracks.json`, textures) into `custom/`, so **the ported code isn't touched**.
- **`assets::track`**, no window: `Trak` bytes <-> a tree of Rust structs, words not understood kept as they are. Two proofs: the 25 originals come out byte for byte; laid out anew (other order and places), a race on one gives the same pictures.
- **Two kinds of document.** An *original opened* keeps its meshes: things are moved, copied, deleted, given another texture, surface or trigger. A *track of one's own* is a recipe, `custom/tracks/<name>/track.json`: a path with width, bank and a cross-section for each point, a set of textures, scenery; "bake" makes the model, the race's spline and the flight's of it. The recipe is what is kept; the baked files can be made again at any time.
- **Road from a path**: the shape is swept along the curve, giving the seen meshes (pieces of at most 32 vertices for the chip, with boxes), the solid ones (strips), and the surface kind by stretch. Scenery: pieces taken out of the originals (a reference to them, never a copy in the repository) and glTF files made in Blender.
- **A track takes the place of one of the 25** at first, the Training Course by default, and has the planet's sky, music and moving things from it. More than 25, and one's own entry in the menu, later.
- **Play**: saves, bakes, starts `racer --race <track>`, which goes through the menus unseen and shows the window at the start line.
- **Program**: eframe/egui (MIT/Apache) with its own simple 3D view; the crate `gfx` for a picture as the game draws it. Checks without a window: every command on the document is a function with a test; `editor --png FILE --track N` draws the view into `dumps/`.
- **Order**: (1) reader and writer, (2) `racer --race`, (3) viewer, (4) changing an original, (5) new tracks from a path, (6) scenery, glTF, surfaces and triggers of one's own.
- **Licences:** blender-swe1r is GPL, SW_RACER_RE AGPL: facts only.

**Things that move** (`moving.rs`). Facts:
- An animation (75 words, times, values, a node or material) is of a kind, `[+0x100] & 0xF`: 8 turns a `0xD065` node (an axis and degrees at each time, taken over as quaternions by the shorter way round, `func_80005F54`), 9 moves it (three floats), 11 and 12 run a texture. The originals have 266 turns, 292 moves, 72 that run, and none that makes a node larger. For ever round: kinds `0x11000038`/`39`, the time at `+0xF4`, `+0xF8`, `+0xFC`, `+0x108`, `+0x10C`, 1.0 at `+0x110`, 1 at `+0x128`. The game keeps the time an animation has got to at `+0x114`, and the list of all of them at `0x800AF4C0` (how many: `0x8009A2A0`).
- **An axis within 3 degrees of upright counts as upright** (0.999, `func_800175E0`), and a turn of less than 0.36 degrees is none (`func_800829F4`). So a copied turn must be left as it is, and what it hangs in turned: the two put into one have another axis.
- What a node moves is solid where it is at the moment: a pod gets under a hut that has gone up. The game starts all animations of a track with the track, before the countdown.
- **Checked:** all 287 things of the originals that move, put down turned and of another size, are at six moments within 2 of where they would be there; and the nodes in a race are where the test reckons them for the time the game has reached (27 nodes, 120 times).
- What an original's piece hangs in is taken along unless a node goes with the camera or turns about a pivot (`[+0xC] & 0x10`): such a piece stands still.

### What the tracks contain (the yardstick for the editor)
The aim: a new track can have everything an original has. Counted by `cargo run --release -p editor --example catalogue` (it also says which track has what how often). The lap is along the first way at each fork. Kinds by the game's names (`ground.rs` says what they do).

| | track | lap | points | forks | up and down | seen / solid faces | textures | solid pieces by kind of ground |
|---|---|---|---|---|---|---|---|---|
| 0 | The Boonta Training Course, Tatooine | 28632 | 31 | 0 | 633 | 4132 / 1759 | 26 | Dust 23, Flat 9, Ruff 14, Side 1, Slow 33 |
| 1 | The Boonta Classic, Tatooine | 88789 | 180 | 7 | 1122 | 15868 / 8069 | 56 | Dust 34, Fall 8, Flat 9, NRSp 40, Ruff 19, Side 1, Slow 49, Swmp 15 |
| 2 | Beedo's Wild Ride, Ando Prime | 49723 | 135 | 4 | 1550 | 8649 / 4358 | 54 | Fall 8, Fast 5, Mirr 9, NRSp 3, NSnw 22, Ruff 11, Slip 8, Slow 11, Snow 11, Swmp 11 |
| 3 | Howler Gorge, Ando Prime | 62595 | 121 | 2 | 3074 | 9982 / 5430 | 60 | Fall 5, Fast 5, Mirr 7, NRSp 1, NSnw 42, Ruff 9, Slip 6, Slow 9, Snow 9, Swmp 9 |
| 4 | Andobi Mountain Run, Ando Prime | 72935 | 173 | 6 | 3147 | 11691 / 7073 | 62 | Fall 1, Fast 5, Mirr 9, NRSp 1, NSnw 43, Ruff 9, Slip 8, Slow 9, Snow 9, Swmp 9 |
| 5 | Ando Prime Centrum, Ando Prime | 49619 | 171 | 8 | 1436 | 13281 / 3854 | 62 | Dust 27, NRSp 1, NSnw 63, Slow 4, Snow 4, Soft 31, Swmp 4 |
| 6 | Aquilaris Classic, Aquilaris | 46937 | 83 | 8 | 723 | 9582 / 3891 | 89 | Dust 5, Flat 11, Mirr 1, NRSp 10, Wet 1 |
| 7 | Sunken City, Aquilaris | 78099 | 124 | 12 | 1039 | 11304 / 5106 | 93 | Dust 5, Flat 11, Mirr 2, NRSp 10, Wet 2 |
| 8 | Bumpy's Breakers, Aquilaris | 87398 | 108 | 5 | 1023 | 14625 / 5461 | 83 | Dust 2, Fall 6, Flat 5, Mirr 3, NRSp 19, Wet 3 |
| 9 | Scrapper's Run, Ord Ibanna | 33314 | 38 | 0 | 366 | 7442 / 2319 | 65 | Fall 6, Fast 4, Flat 1, NRSp 3, Side 4 |
| 10 | Dethro's Revenge, Ord Ibanna | 39118 | 72 | 1 | 317 | 11264 / 4759 | 67 | Fall 11, Fast 2, Flat 1, NRSp 3, Side 3 |
| 11 | Abyss, Ord Ibanna | 50359 | 107 | 3 | 580 | 12920 / 4645 | 66 | Fall 7, Flat 1, NRSp 3, Side 7 |
| 12 | Baroo Coast, Baroonda | 67098 | 113 | 3 | 1278 | 11096 / 3774 | 67 | Dust 3, Fall 1, NRSp 3, NSnw 8, Slow 2, Soft 3, Swst 2, Wet 4 |
| 13 | Grabvine Gateway, Baroonda | 69463 | 129 | 4 | 1407 | 14872 / 3499 | 74 | Dust 14, Fall 1, Mirr 11, NRSp 3, NSnw 8, Ruff 3, Slow 3, Soft 14, Wet 14 |
| 14 | Fire Mountain Rally, Baroonda | 84652 | 171 | 5 | 1630 | 14117 / 5546 | 73 | Dust 14, Fall 2, Lava 5, NRSp 6, NSnw 77, Ruff 3, Slow 8, Soft 4, Swmp 1, Wet 3 |
| 15 | Inferno, Baroonda | 42647 | 140 | 6 | 1215 | 8417 / 4898 | 32 | Fall 2, Lava 25, NRSp 3, Slow 30, Soft 5, Swmp 8 |
| 16 | Mon Gazza Speedway, Mon Gazza | 12159 | 16 | 2 | 60 | 2054 / 567 | 32 |  |
| 17 | Spice Mine Run, Mon Gazza | 68316 | 97 | 7 | 1429 | 8834 / 3462 | 81 | Dust 19, Fast 10 |
| 18 | Zugga Challenge, Mon Gazza | 78152 | 110 | 10 | 1695 | 10009 / 4591 | 76 | Dust 22, Fall 2, NRSp 3, Ruff 2, Slow 2 |
| 19 | Vengeance, Oovo IV | 55796 | 97 | 0 | 2769 | 8616 / 4496 | 60 | Dust 1, Fast 12, Flat 2, Slow 3, ZOff 12, ZOn 2 |
| 20 | Executioner, Oovo IV | 69865 | 137 | 4 | 3184 | 11523 / 6180 | 63 | Dust 8, Fast 19, Flat 2, Ruff 4, Slow 9, ZOff 26, ZOn 14 |
| 21 | The Gauntlet, Oovo IV | 93342 | 146 | 2 | 1702 | 10279 / 5820 | 57 | Dust 37, Fall 3, Fast 4, Flat 2, Ruff 15, Slow 16, ZOff 17, ZOn 1 |
| 22 | Malastare 100, Malastare | 31166 | 38 | 3 | 459 | 3785 / 1415 | 35 | Fall 2, Fast 4, Mirr 1, Ruff 2, Wet 1 |
| 23 | Dug Derby, Malastare | 29058 | 32 | 1 | 309 | 3287 / 1300 | 30 | Ruff 2 |
| 24 | Sebulba's Legacy, Malastare | 33064 | 54 | 3 | 465 | 3628 / 1872 | 31 | Mirr 1, Ruff 1, Wet 1 |

**What there is, where, and whether a new track can have it:**

| Feature | In the originals | New track |
|---|---|---|
| A closed way with bends, slopes, banks, walls, any width | all | yes |
| Fast, slow, slippery, rough, dust, snow behind the pod, water, swamp, lava, falling, soft, not put back here | Fast 10 tracks, Slow 14, Slip 3, Ruff 13, Dust 14, Snow 4, Wet 8, Swmp 7, Lava 2, Fall 15, Soft 5, NRSp 16 | yes, for a whole stretch, or in strips and patches with a texture of their own |
| Very slow (Swst), level (Flat) | 1 track, 11 | yes |
| A bridge over the way itself | many (**guess**) | yes, by crossing it |
| Textures and sky of any track | all | yes; colours of the vertices only from light and height |
| Forks and short cuts | 22 tracks, 1 to 12 each; none in 0, 9, 19 | yes; not at the start, and a side road has none of its own |
| Scenery: rocks, buildings, stands, arches | all | yes: any thing of the 25 tracks, parts of the landscape too, and models from Blender |
| Tunnels and roofs | not counted | yes: a stretch from wall to wall, with light, fog and echo of its own |
| No weight (ZOn, ZOff) | 19, 20, 21 | yes, in a tube (below, "Without weight") |
| Snow or rain not falling in a place (NSnw), mirrors (Mirr), Side | 7, 9, 5 tracks | yes (below, "Mirrors") |
| Light and fog of a place's own, echo | all; echo 16 | yes, for the whole track and by stretch |
| Zones: parts of a track that are only there from some places | all | not needed: all of a new track is always there, and it can be as long as the longest original |
| Textures that run (water, lava) | 20 tracks | yes, on the road, strips, walls, banks and land; scenery keeps what runs on it |
| Things that move and turn | all move something, 23 turn something | yes: 287 things of the originals keep their movement; and anything can turn, or go there and back |
| Things that happen when a pod comes | 21 (all but 9, 10, 11, 16) | yes: things burst (four planets), topple over, begin to move, blow up (four planets), from the 1st, 2nd or 3rd lap on; doors open and shut; a trap costs an engine; things fall on the road; things go away; a movement starts over. Not: 101 (a door is the same, but slower) |
| A planet's own things (balloon, arrow sign, sea monster, digging machine, flame, fire out of the ground) | 17 | yes, on the planet that has them |
| Water, ice and grates one sees through | most | yes, as strips: with the road a little under them, or with nothing |
| Lights that shine (`"Data"`) | 12 | yes, but where it snows |
| Pieces shown by a trigger | 6, 7, 8, 17, 18 | these are the planets' own things (308, 310, 211) |

**Along an original's way** (`follow.rs`, "+ New track along ..."): the path of an original gives the points, its ground (measured beside the path) width, lean and kinds of ground, what is less than 230 over it a tunnel, ZOn to ZOff a tube. A point goes in where the new curve would stray more than 60. Then the recipe is baked again and again and what the baker complains of is put right (`Fault`): narrower, lower, farther apart, less far to see, and side roads that never get clear of the round are given up. Facts:
- **Half of the way is within 10 to 31 of the original's, nine tenths within 58**, and it is as long to 2%. 41 of the originals' side roads are kept.
- **Raced, all 25, twice round:** 599 of 600 pod-laps. One pod got wedged at a wall where a side road leaves (Beedo's Wild Ride; seen again in one of three later races): it was pushed over the low tip of the wall between the two roads while its walker was on the other road, and steers there through the wall for ever. At most 21 wrecks in the two laps; the originals, raced the same way by twelve computer pods, have up to 18 in one.
- **Side roads that run beside the round** before they part (up to 2700 long) are one road with it there: the fork is moved to where they part. A side road's point just outside the round's edge makes a wedge that pods stick in.
- **A side road right under the round was left out as if it were one with it:** the baker only asked whether two roads part on the map. Now also whether one is 60 over the other (`PARTED`), in any track. Test `a_side_road_under_the_round`.
- **What it looks like** is measured too: the texture under the path and beside it (level lines to both sides, 15, 35 and 60 above the road) that most of a stretch has, and by how many quarters the picture is turned. What most stretches have the whole track has. The land gets what lies beside the road, not what the original has most of (Baroo Coast: the sea).
- **Its scenery** ("with its scenery", `Recipe::with_scenery`): what stands on its own, on the ground or moving, up to 1500 beside the road and not on it, 5 to 94 things a track. One sees up to 30% less far, and then those in view at the fullest place go one by one, until all is at most 90% of the room. Raced, all 25: as many wrecks as without.
- **Light, fog and echo** as the game would have them there: what each piece of ground says, which lasts until another says something else (`Weather::after`). Outside tunnels one sees 2000 far at least: the original's gorges hide where its land ends, the new land doesn't. **The light on the ground** (`Bed::tint`): the colours of the original's corners there, compared with those of the same textures elsewhere in it.
- **Across the road** (`Follow::strips`, once the new road lies fast): in ten lanes and twelve rows of each stretch the ground and texture the original has at that very place. What most of a lane has becomes a strip, then come two patches at most of other ground. What pods feel of the ground is then the same at 92.6% of the places on the Training Course (74.7 without), 97.6 on the Classic (89.3) and 99 and more elsewhere; of Dethro's boost two thirds are there, of Inferno's lava too. Costs hardly any view. Test `along_the_originals_across_the_road`.
- **Pods crashed at narrow places my own mending made.** What was too tight in a side road's bend was cured by narrowing both its ends, so also the round where the side road leaves: 260 became 80 on 200 of the way, and pods hung at the walls there. Now a side road's bends are mended on the side road alone (narrower, then without the point that bends most: `Follow`'s `kink`), a single narrow place that was measured counts for little (`no_narrow_places`), and the road narrows by 1 on each side on 7 of the way at most (`funnels`). The editor warns of "narrow all at once" on any track.
- **Most wrecks come in twos:** a fast pod runs into the back of a slow one in the middle of the road. All twelve keep to the path to within 5 to 20, in the originals too, and a pod damaged in a crash stays slow.
- **Wrecks in a first lap, seven races from other starts each** (a race is the same each time; the twelve go over to the computer 7 to 49 pictures later), before / after / the original: Beedo 57/6/4, Andobi 36/32/36, Abyss 63/59/45, Inferno 26/22/7, Spice Mine 89/57/22, Zugga 37/30/68, Vengeance 2/3/12, Executioner 26/21/34. All 25, two races or more each: 2.6 a race, the originals 3.9. One race alone says nothing: 2 or 23 on the same track.
- **A texture's number `0xFFFFFF`** (tracks 6, 7, 8, 19, 20, 21, one each) is no texture: the game draws without a picture.
- `seats + 0x88 k` and the pods' array `[0x800A1FF0] + 0x1EE8 k` are in different orders: a racer's pod is `[seat + 0x84]`.

**Triggers by kind** (from `func_8007D3CC`, `func_8007CD50` and what these call; those marked * were also seen in a race on a new track, in `raced.rs`):
- **Flags `h[+0x26]`** (`trigger_waits`): 1 never; 2 not for a pod slower than 150; 4, 8, 0x10 not in the first, second, third lap (`[[pod+0x1E70]+0x78]` is the lap); 0x20 the player's pod only.
- *A thing that bursts when a pod runs into it, and slows it down:* 100 (tracks 2 to 5), 102* (19, 20, 21), 202* (0 to 4, 15), 212 (12, 13).
- *Shakes for 4 s and starts once, at 0.6 of its speed, what moves under the trigger's node; the player only:* 105* (4), 312 (23). In the originals pillars topple: a node with its pivot in the middle of the foot, two keys 1.6 s apart.
- *Shakes for 1.5 s, then the node's thing blows up and is hidden; the player only, not in the first lap:* 213* (13, 14: explosion 3), 306* (8: explosion 1, and by chance, one in two, not in the second lap either). It opens a new way. Explosion 1 is also there on Tatooine and Ando Prime*, where no original uses it so.
- *Whistles, bangs and smokes ahead of the pod:* 106 (21), 203* (1).
- *Doors:* 307* (6, 7, 8): before the race the loop of what moves under the node is taken off and it stands at its beginning; each pod that comes sends it the other way, to its end or its beginning, after 3 s at the soonest. *Starts a movement over:* 304* (6, 7: a ship that flies by): it is one that goes on all the time; as the first pod comes on a piece of road with the trigger it stops at its beginning (as for every kind: `func_8007C4C8` sets the node's own movements to 0 when the game first looks at a trigger), and goes on from the trigger's line, once in a race.
- *Turns something at 20 times its speed, to its end, and back for a pod 3 s later:* 101 (19, 20: small wheels). *Hides something, at once and for good:* 103* (2, 3, 4: a little thing far from the trigger); what is hidden isn't solid any more. *A pod of a player loses an engine, by chance the left or the right, and is wrecked some 2.5 s later:* 104* (19), a line as 102 is. *Nothing found that they do:* 107 (20), 301 (22), 503 (15): no code has a case for them, and they have no node.
- *One of the planet's own things*, whose models the game loads with every track there (`func_8007E0EC`): 208* Tatooine's balloon (model 292), 308* the sea monster of Aquilaris (151) and 310* Mon Gazza's digging machine (296) go where the trigger's node is, and with it if that moves. 108* Ando Prime's arrow sign (191; 192 as it falls) stands 8 to the right of the trigger and 24 below it, always looking the same way. 211* a flame (301, ten pictures; Baroonda and Mon Gazza, 2.4 times as large there), half the trigger's height below it. 501* (295, Baroonda) and 314* (293, Malastare, green, the player only) shoot fire out of the ground at the node's place. Pods go through all but the sign.
- **Room:** 30 triggers under way or over (the pool "Trig", `func_8005EA70`; 211 and 310 take none), 50 places of the planets' own things (`func_8007BB28`).
- **These models** are laid out as tracks are, but for the name ("Part", "Modl", "Pupp"); their masks also mark words that are 0. In a skin over joints a mesh's first corners belong to another node (`other`) and go with that one's matrix.

**Lights** (`"LStr"` in `"Data"`, `func_8005EE18`, `func_800105DC`): places, 40 at most, where the game draws a lamp's shine: from less than 1500 away (`0x8009B8C8`), ten in a picture, and only if nothing was before it in the picture before (it reads the depth there, `func_8000F5A0`). The pictures for them (`0x7F`, `0x80`) are loaded by `func_8005D324` with every track but the three where snow falls (2, 3, 4), whatever the track's own file has. In the originals most are on walls and buildings, not on lamps that stand alone.

**Mirrors** (Mirr): on such ground the game shows a second model of the player's pod, its height times -1 (`[pod+0x1994]`, a node of the group `0x8011AD10`, which is drawn before the track: `func_80073714`). It sits `2 [pod+0x188] - 3` below the pod, so from behind the pod itself hides nearly all of it (a few dozen dots of the picture change), and it takes ground one can see through. The other pods have none.

**Ground one sees through** has a material drawn with `0x1049D8` (all of it a little: water, ice; it writes no depth, so it must be drawn after what lies behind it) or `0x104978`/`79` (holes: grates, snow in patches).

**Without weight.** A pod whose ground (straight below it by its own up, `[pod + 0xEC]`) has the kind ZOn gets bit 25 of `+0x60`, and flies until some has ZOff: so a tube has ZOn on all of its faces, and ZOff on all of them where it ends.
- In flight `func_8006AF48` steers everyone's pod along the race's path in all three directions, the player's too: the stick only shifts it (pitch `[+0x220]`, about 22 to 30 up or down). So a tube can go straight down (track 19 has 1500 of that) and nobody needs to be good at it. The path of the originals is about 60 over a tube's floor.
- ZOff sets bit 26: the pod glides on, steered as before, until it is lower than 12 over the ground (`func_8006C0D4`). The pitch is held as it is meanwhile. QUIRK: whoever lands with the stick pulled glides on and on, steering itself: 15 s on track 19, up to the first bump that is high enough.
- A new track's tube is round, about the path, as wide as the road; its ends go over into a tunnel's shape. ZOff begins 680 before its end; the floor has a sill of 24 there, so that a glider comes down. The path is under that sill, so it and a second floor below it, only solid, have NRSp: `func_80070BBC` would else put a wrecked pod on the land under the tube. The road behind it has ZOff as well (it does nothing to a pod that drives), for one put back beyond the end.

**What is left:** nothing that was found in the originals and can be seen or felt.

## Upstream projects (checked 2026-09-28)

| Project | Licence | State / how we use it |
|---|---|---|
| sp00nznet/racer | **none** (all rights reserved) | Last commit 2026-05-31. Boots to main loop, DLs reach RT64, **no visible frames, no audio, not playable**. Needs *unpublished* local patches to N64ModernRuntime. Generated C isn't committed. MSVC-only, hardcodes `C:/vcpkg`. **Reference only: don't copy code.** |
| N64Recomp | MIT | Pinned locally at `ffb39cd` (2026-05-27) in `third_party/`. Accepts `symbols_file_path` + `rom_file_path` (no ELF needed); its README is stale on this. |
| N64ModernRuntime | GPL-3.0 | CI builds with clang-cl + Ninja. Linking it makes the combined binary GPL-3.0. |
| RT64 | MIT | |
| SW_RACER_RE (PC) | AGPL-3.0 | 71% analysed. Use names and facts only, not code. Asset formats: louriccia/blender-swe1r (GPL-3.0). |
| decompals/ultralib | none | Reading/identification only. |
| OpenSWE1R | GPL-2.0 | Dormant since 2020. |

Findings from sp00nznet/racer we can use as facts (addresses, not code):
- One code section: ROM `0x1000`, VRAM `0x80000400`, size `0x98000`. **No overlays** (§10 Q7).
- About 880 functions, including 143 split-function fallthroughs that N64Recomp needed help with. libultra/OS lives at about `0x8008C000+`.
- Runtime needs: PI handle at `0x800A7BC0`/`0x800A7FC0`; VI state at `0x800A7F00`; `osMemSize` at `0x80000318`.

### N64Recomp memory model (SPEC §5.3; from `include/recomp.h` @ ffb39cd)
- `rdram` is indexed by `vaddr - 0xFFFFFFFF80000000` (addresses are sign-extended 64-bit `gpr`s).
- Stored as **host-endian 32-bit words**. Word access is direct; halfwords XOR the address with 2; bytes XOR with 3. `LD`/`SD` are two `MEM_W`s, high word first.
- Signature: `void f(uint8_t* rdram, recomp_context* ctx)`. `ctx` holds `gpr r0..r31` (u64), `fpr f0..f31` (union of double / {fl,fh} / {u32l,u32h} / u64), `hi`, `lo`, `f_odd`, `status_reg`, `mips3_float_mode`.

## Environment (this machine)
- Windows 10, Rust 1.92 stable-msvc, CMake 4.1.
- MSVC: VS 2022 Community (14.42) and VS 2026 Community (14.51). Ninja ships with both.
- **clang-cl is not installed** (VS "C++ Clang tools" component). May be needed for N64ModernRuntime/RT64.
- clippy is not installed for the toolchain (`rustup component add clippy`).
- Python 3.12; project venv at `.venv/` with rabbitizer 1.16.2, spimdisasm 1.42.4, splat64, and Pillow (session 3; only for looking at extracted PNGs, not used by any committed tool).
- An unquoted heredoc (`<<EOF`) runs backticks in its body as command substitutions: a doc comment with `` `code` `` in it hung a command (session 9). Quote the delimiter or write a file.
- Claude Code's Bash tool fails to parse a heredoc whose body has an odd number of `'` (a Rust lifetime or label, `'found`), even with `<<'EOF'`. Write the text to a scratch file and `cat` it instead (session 5).
- Working-tree files may have CRLF endings (git converts on commit). Scripted multi-line replacements must match the file's endings. A mutant runner must insist each pattern is **unique** in the file: a replacement that lands in another function looks like a missed mutant, or like a caught one if it breaks the build (session 6).

### Disk space (2026-12-24)
The builds filled drive D: that day (`target/debug` 224 GB, 190 of them in one evening): some 240 test programs with debug information and the compiler's caches, and cargo never deletes the ones of earlier builds. Since then the dev profile has `debug = 0` and `incremental = false`, and `tools/run_tests.py` doesn't start with less than 30 GB free and deletes programs no run uses any more. `target/debug` can be deleted at any time.

## Session log

### 2026-09-28 — Session 1
**Done**
- Phase 0 complete:
  - git repo, Cargo workspace, `.gitignore` (ROM, `rom/`, `third_party/`, `generated/`, dumps, build output).
  - `crates/rom` + `cargo xtask verify-rom`: detects byte order, converts to z64, checks header name/code/entry/CRCs, **recomputes the CIC checksum from data**, and records/checks SHA-1. ROM verified.
  - N64Recomp cloned at `ffb39cd` into `third_party/N64Recomp` and built with MSVC (VS 2022): `third_party/N64Recomp/build/Release/N64Recomp.exe`.
- Phase 1 started:
  - `crates/n64mem`: 8 MB RDRAM plus typed accessors that mirror `recomp.h`.
  - `crates/oracle`: builds a C shim against the real `recomp.h` via `cc`. The §5.3 layout test passes both directions (C→Rust, Rust→C, all byte lanes, doublewords, the Expansion Pak range).
- Upstream licence check done (table above). ROM survey answered §10 Q4 (F3DEX2), Q5 (local rounding-mode idiom only) and Q7 (no overlays).

**Surprises**
- The ROM file was v64 despite its `.n64` extension.
- sp00nznet/racer has **no licence**, renders no frames yet, and depends on unpublished runtime patches. So Phase 4 will be **option B (emulator snapshots)** for now.

**Decision (user, 2026-09-28): build our own symbol file.**
- Function boundaries come from our own analysis (spimdisasm/rabbitizer over ROM `0x1000–0x99000`).
- sp00nznet/racer's published addresses serve only as a cross-check. None of its files are copied into the repo or used as build input.
- The oracle gets its own minimal stub runtime. N64ModernRuntime (GPL-3.0) is not linked into tests.

**Suggested next step**
- Write `tools/find_functions.py` to generate `symbols/racer.syms.toml` from our own analysis, run N64Recomp into `generated/`, compile one leaf function into `oracle` with a minimal stub runtime, and port it to Rust. That completes Phase 1.

### 2026-09-28 — Session 2

**First port target: `func_80000554`** (written before coding)
- Zeroes `a1` consecutive 32-bit words starting at `a0` and does nothing if `a1 <= 0`; `a1` is compared as a signed 64-bit register. It is a compiler-unrolled loop: first `a1 & 3` single stores, then four stores per iteration.
- It is a leaf with no floats, calls or stack. Callee-clobbered registers are left as the loop leaves them (`v0` = `a1 & 3`, or 0 if `a1` is a multiple of 4; `v1`, `a2`, `a3`, `t6`, `t7`, `t8`), and the port has to reproduce them exactly.

**Done**
- `tools/find_functions.py`: our own boundary analysis (rabbitizer). Recursive descent from the entrypoint through `jal`s, tail calls and jump tables (the same lui/addiu/addu/lw pattern N64Recomp recognises), then lui/addiu pointers, then gap code, then data words. Extents are iterated to a fixed point. It writes `symbols/racer.syms.toml` and `symbols/functions.csv`, keeping hand-edited rows, and reports ambiguities. It is deterministic. `cargo xtask find-functions` runs it.
- `recomp.toml` + `cargo xtask recomp`: checks `baserom.z64` against `rom/EXPECTED.sha1`, wipes `generated/`, runs N64Recomp, and fails if it creates statics or warns. The result is 1362 C files, byte-identical across runs, with no hand edits. Every generated file spans exactly its symbol's `[vram, vram+size)`.
- `crates/game`: `recomp::RecompContext` (`#[repr(C)]` mirror of `recomp_context`) plus `s32`/`addu`/`sll` helpers matching `S32`/`ADD32`, and the first port, `util::func_80000554`. Ports are not `#[no_mangle]`, so they don't clash with the C symbols in tests.
- `crates/oracle`: `build.rs` compiles `generated/<name>.c` for each name in `functions.txt`. Unselected callees get generated trapping stubs. It builds with `/fp:strict` (or `-frounding-math`). It adds `c/stub_runtime.c` (every runtime hook traps via Rust `oracle_trap` → abort, with no MSVC dialog) and `c/ctx_shim.c`. Tests: context size/offsets/union halves/`f_odd` against the C compiler, and each stub aborts loudly (child-process test).
- `crates/difftest`: `State` (8 MB RDRAM pre-filled with a fixed pseudo-random pattern, so zero stores are visible, plus a boxed context) and `compare()`, which runs C and Rust on clones and diffs every GPR, `hi`/`lo`, FPR bits, status/mode, `f_odd` and all of RDRAM. `tests/func_80000554.rs` has 2×512 proptest cases plus edge cases: counts 0, negative, `i32::MIN`, 1–9, the end of 8 MB, a whole MB, 64-bit `blez`, and non-canonical upper halves. It also checks memory against an independent statement of the behaviour.
- **Phase 1 done**: `cargo test` runs a C-vs-Rust differential test on `func_80000554`. It passed first time, and deliberately broken ports (a dropped store; a wrong `v0`) are caught with readable diffs.

**Surprises**
- The loaded image runs to ROM `0xAF4B0`, and .text ends at `0x98BF0`, not `0x99000`. The last `0x410` bytes before `0x99000` are RSP code, part of which decodes as plausible CPU code.
- N64Recomp can't translate `trunc.l.*`. It also drops FCR31 flag bits (see Facts), so the oracle is not a hardware reference for FCR31-flag code.
- The ported function's "return value" in `v0` is a dead loop counter (0 when `a1` is a multiple of 4). Ports must keep such leftovers because the difftest compares whole register files.
- A plain `abort()` from C risks an MSVC error dialog in a non-interactive run. Traps go through Rust `process::abort` instead.

**In progress / not done**
- `cargo xtask next-function` (SPEC §7) doesn't exist yet. `depth` in functions.csv is filled from direct calls and tail calls, and is empty for functions with indirect calls or on cycles.
- No names yet (all `func_XXXXXXXX`). The 12 non-recompilable OS functions will need names, which N64Recomp matches against its built-in lists, before a runtime can supply them.

**Suggested next step**
- Phase 2: `tools/callgraph.py` (or extend find_functions' call data) with depth, flagging indirect calls. Identify libultra by signature (the range starts ≤ `0x80087CC0`). Then port more depth-0 integer leaves (332 leaves have no floats; see functions.csv) using the same difftest pattern, and add `cargo xtask next-function`.

### 2026-09-28 — Session 3

**Done**
- **Call graph:** `find_functions.py` writes `symbols/callgraph.csv`, one row per call site: `call`, `tail`, `fallthrough`, plus `jalr`/`jr` for indirect sites with unknown targets. Depth is computed over the SCC condensation of the direct edges, so every function has one (324 were empty; max 27). Mutually recursive functions share a depth, and indirect edges don't count.
- **`cargo xtask next-function`** (`xtask/src/next_function.rs`): a function is ready when it is `recomp`, not ignored, has no indirect sites, and all its callees are `rust_verified`/`lifted`. Ranking: `--subsystem`, depth, outside the OS range, integer before float, then FCR31. It flags float, `get_cop1_cs` (FCR31 read: the oracle has rounding bits only) and the OS range. `--toward func_X` limits it to what X reaches and lists what's blocked below it.
- **`tools/xref.py`**: `dis`, `callers [-r N]`, `callees`, `refs ADDR [ADDR2]`, `pi`. Used to trace the asset path (Facts above).
- **Asset path found** (Facts: "ROM asset loading path"). From PI registers → `osPiStartDma` → the game's ROM read (`func_80011B18`/`CDC`/`D60`) → the four block loaders. The blocks are the PC version's texture/spline/sprite/model blocks, same table format, tiling ROM 0x0102ABB0–0x01FF30F0.
- **Decompressor ported: `func_80011940` (`comp_decompress`)**, a depth-0 integer leaf, now `rust_verified`. Its format was written in NOTES before porting ("Asset compression"). `game::asset::func_80011940` is register- and access-order-exact; `game::asset::lzss` is the slice version. `crates/difftest/tests/func_80011940.rs` covers proptest token streams (256), random-byte streams (24), terminators on every flag bit and with any length nibble, register leftovers, aliasing layouts, and **all 92 compressed models from baserom.z64**: C, port and slice version agree byte for byte, in both a roomy and a tight (overlapping) heap layout. A batched-read mutant and a wrong-`t3` mutant are both caught.
- **`crates/assets` + `cargo xtask extract`**: raw blocks, decompressed models and masks, and **1603 textures as PNG** in `extracted/` (gitignored; the command refuses to run otherwise), plus `extracted/textures.csv`. `crates/assets/tests/rom.rs` pins the invariants (counts, tiling, descriptor fits, palette sizes).
- functions.csv: 10 asset functions named (`ours`, med) and 5 PI functions (`libultra`, high). 2/1374 verified. Tests: 43.

**Surprises**
- The ring buffer is the 4 KB *below the compressed input*, uninitialised. It's harmless for real data (no stream reads an unwritten byte), but the game's heap placement (input at the top of the heap, output at the cursor) can make output, window and input overlap when memory is tight. So the port keeps the per-byte read→dst→window order.
- `a0`/`a1` are dereferenced raw, so a zero-extended `0x0000_0000_8xxx_xxxx` pointer is *non-canonical* and crashes the C (an address error on hardware). Unlike `func_80000554`, upper halves of pointer arguments are outside the domain here.
- Two "mutants" I first tried were equivalent: swapping two stores of the same byte, and `t1 == 16`, which is impossible at exit because `t1` then holds the terminator's nibble. Pick mutants that can actually fire.
- The texture descriptor is the PC layout shifted by 4 bytes, not identical. The PC offsets gave format 0 everywhere.
- `texture_block_init` spins forever (`b .`) if the texture count exceeds 1700 (QUIRK, in the notes column).
- A `*.proptest-regressions` file with three seeds for minimal synthetic cases (no ROM data) is committed, as proptest recommends.

**In progress / not done**
- Sprites (0x14-byte header, byte +4 == 2) and splines are dumped raw, not decoded. Audio (ROM 0x100000–0x0102ABB0, VADPCM-looking) not examined.
- The code that consumes texture descriptors (display-list building) isn't located, so the TLUT type and I/IA combine are assumptions.
- Loader functions (`model_load` etc.) aren't portable yet: they call the PI/OS wrappers (osInvalDCache is not recompilable) and heap functions `func_8002FAFC`/`func_8002FAC4`/`func_8002FC58`.

**Suggested next step**
- Port the heap helpers `func_8002FAFC` (cursor), `func_8002FAC4` (set cursor) and `func_8002FC58` (free space), probably tiny leaves, via `cargo xtask next-function --toward func_800305E8`. `--toward` currently reports that model_load reaches 116 functions (49 ready now), blocked below only by `func_80088538` (3 indirect calls), probably via the wait-loop helper `func_80008F28`. Then difftest `model_load`'s relocation logic with the ROM read stubbed: feed the DMA from baserom.z64 in an oracle stub, which needs a small "ROM read" hook in the stub runtime. After that, decode sprites (find their loader's use of the 0x14-byte header) for a second visual.

### 2026-09-28 — Session 4

**Done**
- **How ports call callees: decided and built** (Facts: "How ports call other functions"). Ports call the N64Recomp C symbols (`game::imports`, `recomp::call`), and the linker picks the implementation. The oracle now defines every recompiled function, as either the generated C or a stub that runs a per-thread test double (`oracle::doubles`) or traps. Calls through stubs are traced with their registers, and `difftest::compare` requires identical traces. `lzss` moved to `assets::lzss`, so `assets`/`xtask` no longer link `game`.
- **ROM-read doubles** (`difftest::rom`; Facts: "Test doubles for the ROM reads"). `rom_read`/`rom_read_small` copy from baserom.z64 at test time, restore saved registers the way the originals' `sw`/`lw` do, scramble caller-saved state, and refuse transfers the originals couldn't do cleanly.
- **7 ports, all `rust_verified`, 9/1374 in total:** the heap helpers `heap_cursor`, `heap_check`, `heap_set_cursor`, `heap_free` (Facts: "Asset heap"), then `texture_read`, `texture_get`, `model_load` (Facts: "Texture and model loaders").
  - Heap state is derived from `heap_init`, `mask_buffer_init` and `framebuffers_init` for both memory sizes; the only guess is other boot allocations before the first load.
  - The tests load all 307 models from a fresh heap and check each against an independent statement of the format. They also cover sequential loads (texture cache hits, running out of heap in 8 MB and 4 MB layouts), proptest heap limits, tight Comp layouts, out-of-range and non-canonical indices, texture out-of-heap, the unknown-tag error path (a returning double for `func_800827C0`), and every texture through `texture_get`/`texture_read`.
  - Five reachable mutants are caught, and double panics/traps now print past the harness's output capture.
- **Sprites decoded** (Facts: "Sprites"): `assets::Sprite`, `decode_sprite`, and `cargo xtask extract` writes 172 sprite PNGs and `sprites.csv`.
- Tests: 67 (was 43).

**Surprises**
- `model_load`'s index check is 64-bit, but the index's upper half is already gone: the first callee spills `s0` with `sw`/`lw`. A faithful double's register behaviour matters, not just its data.
- **The Comp space checks ignore the decompression window.** With less than 4 KB between the output and the payload, the model comes out corrupt: 56 of 98 sampled tight layouts did, and 3 reached the error path. `& ~7` makes it happen even at exactly 0x1000 bytes of slack.
- The Comp header (and the mask) are read before any space check.
- The texture cache stores the address of the *first referencing model's* pointer pair, not the texture. If that first load ran out of heap, later references get nulls.
- `heap_check` is an assert with nothing left in either branch.
- Three of my own expected values were wrong at first (a count off by one, the index truncation, the `& ~7` window edge). Each time C and Rust agreed and the cause was in the code, and the test's statement was corrected to match the understood behaviour, not the output.

**In progress / not done**
- `func_800827C0` (model_error) isn't understood; the tests that reach it use a double that just returns.
- The PI/`osRecvMesg`/`func_80008F28` chain under the ROM reads is still unverifiable (indirect calls below `func_80088538`).
- `sprite_load`, `texture_block_init`, `heap_set_level` and `heap_init` aren't ported. `next-function` still reports the loaders' neighbours as blocked, because it doesn't know that rom_read/rom_read_small have doubles.
- No "swap" build yet that runs Rust ports as each other's callees.

**Suggested next step**
- Teach `cargo xtask next-function` about doubled functions (e.g. a `doubled` column or a list in the oracle), so ports above rom_read become "ready with doubles". Then port `sprite_load` (`func_8002FF38`) against the sprite facts, plus `texture_block_init` (`func_8003043C`, its `b .` hang is a QUIRK that needs a child-process test) and `heap_set_level` (`func_8002FA00`; its callees `func_8002E034`, `func_80030574` and `func_80007E80` need checking first).
- After that, the depth-0 leaves (510 ready; mostly tiny getters/setters at `0x8000052x` and `0x80005Axx`) are cheap, bulk-verifiable progress.

### 2026-09-28 — Session 5

**Done**
- **next-function knows about test doubles** (Facts: "Which functions have doubles"). `crates/oracle/doubles.txt` lists them as `contract` or `stand-in`. The oracle build checks the list and `install` refuses unlisted names, so it can't drift from the tests. `next-function` counts contract doubles as satisfied, flags "via doubles", and `--toward` stops below them. The ranking is unchanged.
- **30 ports, all `rust_verified`, 39/1374 in total:**
  - `sprite_load` (`func_8002FF38`) plus its thunk `func_80030154` and `func_80030130` (Facts: "Sprites"). All 173 sprites checked against `assets::Sprite` (patched pointers, 16-byte alignment, cursor, nothing written above it), sequential loads, proptest cursors, alignment mod 16, out-of-range and non-canonical indices, sprite 110, no space check, and three in-memory ROM patches for the quirks.
  - `texture_block_init` (`func_8003043C`) with its hang. `pause_self` is a runtime hook the port calls too (Facts: "Runtime hooks"). The hang is tested in child processes for C and Rust.
  - `texture_cache_trim` (`func_80030574`), heap_set_level's leaf callee.
  - 25 depth-0 leaves in three groups (Facts: "Depth-0 leaves"), one difftest file per group (`leaves_80000520.rs`, `leaves_80005AFC.rs`, `leaves_80006D5C.rs`).
- `difftest::world` (the loaders' boot-derived heap, shared) and `difftest::rom::Image` (patched ROMs without a 32 MB copy). `recomp::lh`/`lbu`.
- Every port's tests catch 3–5 reachable mutants (21 tried in total). Proptest seed files written by mutant runs were deleted.
- Tests: 110 (was 67).

**Surprises**
- **sprite_load has no space check at all**, unlike the texture and model loaders. It also has two more quirks than NOTES had: a palette with no pages takes its size from an unloaded word, and a negative page count moves the cursor back.
- N64Recomp turns `b .` into one `pause_self()` call, not a loop. Its C would carry on into the following code if that ever returned, so the port mirrors that.
- texture_block_init clears 1700 cache words whatever the count. The count only decides whether it hangs.
- `func_80030130` has no references anywhere: not in code, not as a data word.
- All ports passed their difftests first time. The mutants are what showed the tests have teeth.

**In progress / not done**
- **heap_set_level not ported** (Facts: "Asset heap"): `func_80007E80` and `func_8002E034` can't be doubled honestly. Both bottom out in `func_80008F28` and other threads.
  - **Decision (after the session, user deferred to Claude):** no `rust_draft` with stand-ins. It is one function, and a port tested only where its callees do nothing would look more verified than it is. It waits for honest contract doubles of the libultra thread/message layer (see the next step), which also unblock the ROM-read chain and about 360 other game functions.
- spline_load (`func_80030174`) is ready via doubles and not ported. About 490 depth-0 leaves remain ready.
- Still no "swap" build that runs ports as each other's callees.

**Suggested next step**
- Port `spline_load` (`func_80030174`, ready via rom_read_small) and decode splines in `assets` (0x10-byte header, pointer at +0xC relocated to +0x10).
- Keep batching depth-0 leaves: `cargo xtask next-function -n 60` lists them; `0x80008530..0x8000AC60` is next, with groups by address and one test file each. `tools/register_ports.py MODULE ADDR:comment ...` adds ports to `PORTED` and `functions.txt` in address order.

### 2026-09-28 — Session 6

**Done**
- **`cargo xtask translate`** (new crate `translate`, no dependency on `game`; Facts: "Translator"). It drafts register-exact ports from the generated C, integer and float. **Validated**: every existing port's draft passes every existing difftest (`--features translated`; 39 at first, all 131 at the end), and four translator mutants are caught. `--survey`: 1046 of 1103 game-side functions translate.
- **92 ports, 131/1374 verified** (was 39), all drafted with the translator: 86 depth-0 leaves in 7 address-ordered batches, one test file per group (`leaves_8000803C.rs` .. `leaves_80018114.rs`), plus 5 float leaves and `spline_load`. 82 reachable port mutants, all caught in the end. Four missed in the first round: two fused multiply-adds and a range edge, which led to better strategies, and one that landed in another function. Plus 4 helper and 4 translator mutants.
- **Pace:** batches of 11-23 took 2.3 to 6.5 minutes each from first draft to csv update, mutants included (about 12-30 s per function; smaller functions are faster). Session 5 recorded no timings; it verified 30 functions in the whole session.
- **Floats: designed and started** (Facts: "FPU control register", "Floats in ports"). `game::recomp::fpu` gives conversions keyed on a local `fcr31`, checked against recomp.h's own macros on this host (`oracle/c/fpu_probe.c`, `difftest/tests/fpu.rs`). The translator does floats. 5 float leaves ported (vec2 ops in the new `game::math`, a `trunc.w.s` store). `nan_domain.rs` pins that a NaN operand stops the C.
- **FCR31 settled:** boot sets `0x01000800` (FS|EV). All 35 game-side `cfc1` sites are IDO's float→unsigned idiom, which tests FCR31 flags the oracle can't see. `next-function` flags them.
- **Message-queue doubles scoped** (Facts: "The OS boundary and message-queue doubles"): the families of the 65 OS functions under 363 game functions, what each would unblock, the queue doubles' contract (blocking with no message or no room is refused, unless a scripted event source feeds the queue), and the order of work. 22 libultra functions named in functions.csv.
- **Splines decoded** (`assets::Spline`, all 91 checked; Facts: "Splines") and `spline_load` ported.
- `tools/mark_verified.py`; `game::recomp` gained `lb lhu sh sb sra srl sllv srav srlv slt sltu mult multu div divu ld sd` and `fpu`.
- Tests: 209 (was 110).

**Surprises**
- **The OS range isn't mainly message queues.** Indirect calls (`alAudioFrame`'s handlers, `sprintf`'s output callback) gate 206 of the 363 blocked game functions. `func_80008F28`, the "wait" under the ROM reads and heap_set_level, is `if ([0x8009A2B8]) func_8002E124()`: the audio service, which reaches every OS family.
- **Every game FCR31 read is a flag test** (unsigned conversion), not a rounding switch, and it is invisible to the oracle.
- MSVC's `lrintf` gives **0** for out-of-range values, but `0x80000000` for exactly 2^31. The C cast gives `0x80000000`. These results are host-specific.
- `NAN_CHECK` is live in the oracle, so NaN operands of arithmetic are outside every float port's domain. Compares, moves and conversions to int aren't guarded.
- Float tests with only edge values missed fused-multiply-add mutants. Ordinary-range values caught them.
- `spline_load` overwrites the header's `+0xC` rather than relocating it, and unused spline link slots hold stale ASCII.
- Five of my own statements were wrong, with C and Rust agreeing each time. The causes, all found in the code or layout: the three-id `SAVED_WORDS`; the 64-bit compare vs low-word address; spline_load's low-word index; `heap_check` overwriting `v1`; and an assumption placed after the run in a float test. A sixth miss was a mutant that landed in another function (the runner now requires unique patterns).

**In progress / not done**
- The partial float design sections rode along in commit d1db849; this entry completes them.
- Not translated yet: jump tables (39 functions, e.g. `func_80008F6C`), `break` (8), `LOOKUP_FUNC` (8), unaligned accesses (2). Large depth-0 functions skipped by the batches: `func_8000F5A0`, `func_800125E4`, `func_800129E4`.
- The message-queue, hw and indirect-call doubles are designed, not built. heap_set_level still waits for them.
- `game::misc` is about 2600 lines, ordered by address; it wants splitting as subsystems become clear.
- Still no swap build that runs ports as each other's callees (the translated-draft swap is test-only and swaps one function at a time).

**Suggested next step**
- Keep batching depth-0 leaves with the translator (`cargo xtask next-function -n 60`; `0x8002D968..0x8002FE94` is next). 278 depth-0 game functions remain (121 of 399 are verified), 268 of them translatable.
- Add jump tables to the translator: `switch` into Rust `match`, validated like the rest. That unblocks 39 functions.
- Then the OS boundary in the Facts' order: port the pure OS functions (64-bit helpers, `sinf`/`cosf`), add `LOOKUP_FUNC` support (the oracle's `get_function` resolving to C or doubles), then the hw and message-queue doubles.

### 2026-09-28 — Session 7

**Done**
- **133 ports, 264/1374 verified** (was 131). Depth 0: 242 of the 400 game-side functions (was 121 of 399), plus 12 in libultra. By group, one difftest file each: 4 jump-table functions (`jump_tables.rs`), 2 `break` functions (`breaks.rs`), 10 leaf batches `0x8002D968..0x80086CC8` (`leaves_8002D968.rs` .. `leaves_800811CC.rs`), two of the large skipped ones (`selection.rs`: track selection and racer list), the two indirect-call functions (`indirect.rs`), `sinf`/`cosf` (`trig.rs`) and the ten `ll.c` helpers (`ll.rs`). About 330 port mutants, all caught except the equivalents, each argued or searched (see Surprises).
- **Translator: jump tables, `break`, 64-bit shapes, `LOOKUP_FUNC`.** 1101 of 1103 game-side functions translate (was 1046); the two left use unaligned accesses. Every addition was validated on the ports that needed it (`--features translated`: all 271 difftests pass on the drafts) and by translator mutants (swapped case targets, addend register, `dsra` logical, `dsllv` mask, `ddivu`/`ddiv`, indirect target). Facts: "Translator".
- **Runtime hooks** `switch_error`, `do_break`, `get_function`. **The oracle resolves `LOOKUP_FUNC`** through a generated table of every function start, the same C or stub a direct call reaches, and traps otherwise.
- **`game::libultra`**: `sinf`/`cosf` (names confirmed against `std` through an independent model, the constants loaded from the ROM image in the test) and `ll.c`. OS plan items 1 (started) and 2 (done).
- **`tools/mutants.py`** (committed): unique-pattern check, CRLF-aware, restores the file and proptest-regressions files, per-mutant test filter, timeouts for endless mutants, `--show`, run subsets by index. `register_ports.py` and `mark_verified.py` now read and write UTF-8.
- Tests: 326 (was 209).
- **Pace:** leaf batches of 5-19 took 3.7 to 9 minutes each, first draft to commit, mutants included (about 20-40 s per function; batch 9's 19 took 5 minutes). Similar to session 6, with more non-trivial functions. Mutant runs without a test filter took 20 s per mutant instead of 2-5; always filter.

**Surprises**
- **N64Recomp turns a jump table's `lw` into an `addiu`**, so after the `jr` the register holds the entry's address, not the case address the hardware loads. Ports follow the C and say so. All 63 tables are `sltiu`-bounded, so no `switch_error` default is reachable anywhere ported.
- **`do_break` is unreachable in game code under the oracle.** IDO checks the divisor after the `div`, and the host's divide faults first. The one reachable `break` is `break 6` in `__ll_div`/`__ll_mod`: recomp.h's `DDIV` returns `INT64_MIN / -1` without faulting.
- **`sinf`/`cosf` take NaN** (their branch does no arithmetic, so `NAN_CHECK` never runs), and they have genuinely equivalent mutants. A fused multiply-add inside the small branch's polynomial changes no result: an exhaustive search over all 2^27 inputs of that branch found none. `n * pihi` is exact by construction (Cody-Waite), so fusing it changes nothing either. The fused final step and a fused `n * pilo` are caught.
- Game QUIRKs found: `func_80038FE8` writes the second light's red byte to `+0x19`, where green overwrites it. The spline walker's backward bits are always 0 (`(bits << 1) & 1`). There are uninitialised frame reads (`func_8006E008`, the walker's `a1`), a 50-entry lookup that reads one past into the records (`func_8007BA9C`), an index fill with an unbounded count (`func_8004F6E8`), an s16 loop index that never ends above 32767 (`func_8003F300`), and a sign-extended u16 divisor (`__ull_divremi`).
- One wrong statement of mine, C and Rust agreeing: in `func_80024704`'s test, for circuit 3 the circuit's bits byte is the save flag byte itself, so writing one overwrote the other. Found in the layout; the model now reads both back. Four more failures were my test models overflowing in debug arithmetic (`2 * k as u32` and the like), not statements; the regression files they left were deleted.
- `model_error` is just a spill of `a0`, but porting it would break loader.rs's call tracing (a compiled-in function can't have a double), so it stays a stand-in.
- Environment: scratch files must go to the session scratchpad by its full path. `$TMPDIR/..` is `AppData\Local`, where four were written by mistake (moved). A mutant that makes a loop endless needs a timeout (`mutants.py` now kills the test binary).

**In progress / not done**
- Large depth-0 integer functions still skipped: `func_8000F5A0`, `func_800125E4`, `func_800129E4` (text width with `~` escapes and a font table), `func_80029A3C`, `func_8003594C`/`8003609C` (unrolled byte rewriters), `func_8003B860`, `func_8003D110`, and `func_800321F0`, the 900-instruction float jump table: seven fields by `a1`, five levels `a2`, `field += coefficient * a3`, clamped; pod upgrades by category, level and health (**guess**). Also `func_800827C8` (unaligned `swl`) and `model_error`.
- The depth-0 float leaves (about 150, from `func_8000097C`) are untouched this session; `next-function` lists them after the integer ones.
- OS plan items 3 and 4 (hw doubles with injected values, message-queue contract doubles) are not started.
- `game::misc` is about 6000 lines. Subsystems are now clear enough to split it: pools, render state and lights, save/profile, spline walker, channels.

**Suggested next step**
- Batch the depth-0 float leaves with the translator (`cargo xtask next-function -n 60`), using the float strategy from `jump_tables.rs`/`leaves_8001514C.rs` (ordinary full-mantissa values, not only edges).
- Split `game::misc` into subsystem modules before it grows further (`register_ports.py` takes the module name).
- Then the large integer ones (`func_800129E4` first, then `func_800321F0` with a table-driven port), and OS item 3: hw doubles for `osGetCount`, `osAiGetLength` and friends.

### 2026-09-28 — Session 8

**Done**
- **`game::misc` split** (one pure-move commit): `pools`, `render`, `save`, `spline`, `channels`, plus `heap_level_of` to `heap` and `model_load_stats` to `loader`; later `matrix` and `anim` (with their integer siblings moved in). Facts: "Module layout", "Depth-0 leaves ported in session 8".
- **101 ports, 365/1374 verified** (was 264). Depth 0: **343 of 400 game-side functions** (was 242). 99 were float leaves in 13 address-ordered batches, one difftest file each (`leaves_8000097C.rs` .. `leaves_80037BF8.rs`, `trig_deg.rs`, `ease.rs`, `mtx_fixed.rs`). The other two are the large ones from the brief: `func_800129E4` (text width, `text_width.rs`) and `func_800321F0` (the 900-instruction stat update, table-driven, `stats.rs`).
- **About 470 port mutants, all caught** except the equivalents argued below, including **about 250 fused multiply-adds** (every multiply feeding an add or subtract, f32 and f64).
- **Tools**: `tools/fmagen.py` (fused-mutant generator for straight-line ports) and `tools/genmut.py` (function-anchored mutant patterns). Facts: "Mutant tooling for floats".
- **Translator bug fixed** (loop-exit hoisting with shared loop headers; unit test; 4 of 1068 drafts change, none ported). Facts: "Translator".
- Tests: **406** (was 326), all passing; `--features translated`: all **350** difftests pass on the drafts (was 271), every ported function translating.

**Pace**
- Leaf batches of 4-19 took 8-15 minutes each from install to commit, drafting overlapped with test waits (about 30-70 s per function), similar to session 7 per function, with more floats and more mutants per function. The trig pair took 13 minutes, `func_800129E4` 7, `func_800321F0` 17.
- **Mutant runtime dominates the float batches**: about 9 s per mutant, so the 183 of the matrix batch took 27 minutes. Whole-RDRAM simulate checks make failing mutants slow to shrink (up to 140 s).

**Surprises**
- **Fused mutants of tiny terms are real but rare**: the last terms of the asin/atan series change a result a few times per million inputs; a search found separators (pinned in `trig_deg.rs`). **Double multiply-adds** feeding an f32 result only show at f32 rounding ties; `ease.rs` builds inputs by searching the frame time (a RAM double). The first search aimed at one tie and failed; aiming at several nearby ties works.
- **The ROM repeats constants at addresses the code tells apart** (`func_800321F0`'s level-1 vs later bounds): the test perturbs the constant block to catch address mix-ups.
- Equivalent mutants, argued: clamps `<` → `<=` against a nonzero bound (equal floats with a nonzero bound have the same bits: `func_800321F0`'s hi, `func_800320E0`'s bounds); integer ties in `func_8000C724` (stores the value already there); `func_800078B4`'s clamp at 0 (stores 0 over 0); `func_80014F54`'s `K3 <= t` (t is never negative).
- My own test mistakes, not port bugs: out-of-RDRAM indices from over-wide strategies (twice; now bounded and stated in the domain), a stack overflow from unboxed 16-element strategies, a wrong text-width expectation (the font had lowercase), and three strategies too narrow for a mutant (a boundary char, a signed index, a tie). Each regression file was deleted.
- `func_80034650`'s draft was wrong (the translator bug); the difftest would have caught it, but reading the draft did first.

**In progress / not done**
- Depth 0 left: 47 float leaves (`next-function` lists them from `func_80016260`, a Gauss-Jordan inverse with pivoting, and `func_800167E4`, its back-substitution), 8 large integer functions (`func_8000F5A0`, `func_800125E4`, `func_80029A3C`, `func_8003594C`, `func_8003609C`, `func_8003B860`, `func_8003D110`), `func_800827C8` (unaligned `swl`) and `model_error` (stand-in, on purpose).
- OS plan item 3 (hw doubles with injected values) and the pure OS ports (`osCreateMesgQueue` ...) were not started.
- `func_80015724`/`80015C30` (the 4x4 products) are straight-line ports in the C's order, not loops: their register rotation isn't regular enough for a table.

**Suggested next step**
- Finish the depth-0 float leaves (47), then the 8 large integer ones; that completes Phase 3's done-when (all depth-0 non-libultra functions verified, `model_error` excepted by decision).
- Run mutants in the background while drafting the next batch through a separate target dir (`CARGO_TARGET_DIR` in the scratchpad), as this session did for `translate`.
- Then OS item 3 and the pure OS functions.

### 2026-09-28 — Session 9

**Done**
- **54 ports, 419/1374 verified** (was 365). Depth 0: **397 of 400 game-side functions** (was 343); left are the entry `func_80000400`, `func_80011F38` and `model_error`. All 47 remaining float leaves but `func_80011F38`, in address-ordered groups with one difftest file each (`lu.rs`, `leaves_8002EA28.rs`, `leaves_8003B324.rs`, `leaves_80052134.rs`, `leaves_8006B304.rs`, `leaves_80071820.rs`, `leaves_800811C0.rs`, `leaves_80085AB4.rs`, `leaves_80029A3C.rs`), all seven large integer ones (`large_int.rs`, `leaves_80029A3C.rs`) and `func_800827C8` (`unaligned.rs`). New module `game::input`. Facts: "Depth-0 leaves ported in session 9".
- **About 380 mutants** (each port's reachable ones, fused multiply-adds for every product feeding an add, in loops and through memory too), all caught except 11 argued equivalent (below). Several needed constructed separators (Facts: "Mutant tooling", session 9 additions).
- **Translator**: the label-collision bug fixed (Facts: "Translator"; 46 drafts changed, four ported ones harmlessly), and unaligned `lwl`/`lwr`/`swl`/`swr` supported through new `game::recomp` helpers checked against recomp.h itself. **All 1103 game-side functions translate.** Decision on `func_800827C8`: teach the translator (17 OS functions need the same shapes), not a hand port.
- **Tools**: `tools/fmapair.py` (fused mutants with control flow and memory), `genmut.py` `"also"` edits, `mutants.py` no-shrink (caught mutants went from ~45 s to ~2 s) and write retries.
- Tests: 472 (was 406), all passing; `--features translated`: all **415** difftests pass on the drafts (was 350), every ported function translating.

**Pace**
- Groups of 5-10 functions took about 20-40 minutes each from draft to mutants done, with drafting, docs and tests overlapped with mutant runs. The first (the LU pair) took about an hour including building `fmapair`. Mutant rounds of 50-150 ran 10-30 minutes once shrinking was off.

**Surprises**
- **The translator's label collision** (Facts): IDO fills a likely branch's delay slot with its target's first instruction and branches past it; with the collision, the draft re-ran that instruction. Found by reading `func_8003FDCC`'s draft, which had two nested blocks with the same label.
- **Separators by construction**: min-corner products of the culling (only a flipped side shows them), the quad's `* ws + 0.5` before truncation (a window that exists only below zero at a power of two, and not at all with `ws = 1.25`, too few mantissa bits), histogram terms far below the sum's ulp. Signed-zero ties needed `-0.0` in strategies, and one pinned case.
- Equivalent mutants, argued: pad y clamped at exactly 100 (`<=` vs `<` moves the same bits through the same registers); fused `* 0.5`, `* 2`, `* 4`, `* 1` products (exact: the quad's centre, the grid's `2s`/`4s`, the histogram's weights 1, 2, 4 and 8); `t0 < 0` vs `< -1` with `t0 = w << 6` (a multiple of 64). `func_8007EE98`'s fused `f32(k) * 10` is exact in the domain (points in RDRAM or an s16 match bound `k`), so not run.
- **Dead code in the LU pair**: with n = 3 IDO's unrolled loops never run, nor does one remainder loop's repeat; a missed mutant in the latter showed it. The ports leave them out with `debug_assert`s.
- **Two of the ROM's constant pairs repeat** (`func_8006C828`'s steps 0.33, `func_8006D9DC`'s rates 3.2): the tests perturb them.
- My own mistakes, not port bugs: the quad's command count (17 in my statement, 14 in the code; C and Rust agreed; found by recounting the pointer steps); a separator search with too few mantissa bits; a mutant filter naming a function instead of a test (five mutants "missed" in 1.5 s because no test ran: a miss that fast means a wrong filter); a proptest block closed in the wrong place. The one regression file from a wrong model was deleted.
- `mutants.py` died once while restoring a file (a transient Windows lock) and left a mutant in `math.rs`; every pattern's uniqueness check found and undid it. Now it retries.
- **Porting a function can break a test that uses it as a fixture**: `indirect.rs`'s `bad_callbacks_trap` used `func_8003B860` as "a function with no C in the oracle", and porting it made the callback run instead of trap. Only a `--no-fail-fast` full run showed it (plain `cargo test` stops at the first failing binary). The fixture is now the depth-27 `func_8004AF60`, and the test asserts it is still unported. Fixtures of that kind should be deep functions.
- Environment: an unquoted heredoc containing backticks runs them as command substitutions (a doc comment hung a command). Use a quoted `<<'EOF'` or a file.

**In progress / not done**
- Depth 0 left (game side): `func_80011F38` (a 0x6AC-byte float function around the FCR31-flag idiom; drafted, 460 lines, not ported), `model_error` (stand-in, by decision) and the entry `func_80000400` (indirect `jr`).
- OS plan item 3 (hw doubles with injected values) and the pure OS ports were not started.

**Suggested next step**
- Port `func_80011F38` (its dead flag path as the C has it, NOTES "FPU control register"); then Phase 3 is done except the entry and `model_error`.
- Then OS item 3 and the pure OS functions (`osCreateMesgQueue` ...), now that unaligned accesses translate.

### 2026-09-29 — Session 10

**Done**
- **Goal 1: `func_80011F38`** (glyph rectangle, `render`), the last depth-0 float function: Phase 3 is done except the entry `func_80000400` and `model_error` (by decision). First port of IDO's float-to-unsigned idiom, through the new shared `fpu::to_unsigned_s` (Facts: "FPU control register"). 44 of 45 mutants; the miss is equivalent (masking a value at most 1024).
- **Goal 2: depth 1 started: 48 ports in six address-ordered groups**, `0x800005B4..0x80028070` (Facts: "Depth 1, session 10"). New module `collide`. **468/1374 verified** (was 419); depth 1 is 50 of 219.
- **445 mutants** over the six groups (45 fused multiply-adds), all caught except four argued equivalent: `func_8000BB78`'s null test on a record `func_80017F28` never returns null for `k < 4`; `func_8000D9A8`'s `-2` branch, whose effects are all overwritten; and two fusions of a product by 0.5 in `func_8000EBE8` (exact). Several needed constructed cases: each triangle edge winning in turn, an exact sound-volume tie, stepping the menu selection onto an element with flag bits other than 8, flag words of exactly 1, `K == w` and a point exactly on the screen margin.
- Tools: `tools/tidy_draft.py`, `tools/stage_ports.py` (Facts: "Testing depth 1").
- Tests: **524** (was 472), all passing with `--no-fail-fast`; `--features translated`: all **467** difftests pass on the drafts (was 415), every ported function translating.

**Surprises**
- **The test RDRAM background is random, not the ROM.** Callees that read constants from the data segment ran on random ones; two mutants survived until the test loaded the ROM's data segment (Facts).
- **Four of my models were wrong, none of the ports.** `func_800181BC`'s `v0` isn't preserved across its calls (my statement said it returns the word's address; it only does without the recursion flag); two replayed callees saved `s` registers my replay hadn't set; a projection model let a NaN `w` reach the C's guarded conversion (the process aborted: a crashing baseline). The regression file they left was deleted.
- **A whole mutant run was void**: syncing the worktree with PowerShell `Copy-Item` kept old timestamps, cargo compiled the test against the previous `game`, and every mutant "caught" a build failure. Worktrees are synced with `cp` now and each run's unmutated baseline is checked first.
- **A latent flake in `loader.rs::heap_limits`** (session 4): random heap ends can make the decompressor's window corrupt a model's tag, which calls `model_error` (`func_800827C0`), and that test had no stand-in installed, so the oracle trapped and aborted the binary (seen once, in the translated full run). It now installs the stand-in, as `tight_comp_layouts` does.
- Porting in address order means most depth-1 functions are thunks or small wrappers around callees; replaying the callees' C in the model (Facts) was the productive pattern.

**In progress / not done**
- Group 7 (`func_800290A4`, `8002C780`, `8002CC28`: three more FCR31-idiom functions, fades and HUD positions calling the record setters; `8002DA0C`..`8002FB18`: track-unlock and save helpers; `8002ECA0` on the pad update) is drafted (scratch, not kept) but not ported. The idiom functions need the expanded idiom replaced by `fpu::to_unsigned_s` by hand; in `func_800290A4` the save (`cfc1 t9`) sits in both arms of an earlier `if`.
- Stretch goals (OS hardware doubles, pure OS ports) not started.

**Suggested next step**
- Continue depth 1 in address order from `func_800290A4` (`cargo xtask next-function -n 400`, depth-1 rows sorted by address), one test file per group, mutants in a worktree while the next group is drafted.
- For every group: load the ROM data segment into the test state where constants matter, replay callees' C in the models with the registers the port holds, and check each mutant run's baseline.

### 2026-09-29 — Session 11

**Done**
- Start checks: `verify-rom`, `recomp`; `cargo test --no-fail-fast` 524 passed, `--features translated` 467 passed (every ported function translating).
- **Goal 1: depth 1 continued in address order, five groups of ten**, `0x800290A4..0x8004F254` (Facts: "Depth 1, session 11"; test files `depth1_800290A4.rs`, `depth1_8002FDF8.rs`, `depth1_80033878.rs`, `depth1_80039178.rs`, `depth1_800454A8.rs`). **518/1374 verified** (was 468); depth 1 is 100 of 219. Seven more FCR31 idioms through `fpu::to_unsigned_s`, including `func_800290A4`'s save in both arms of an `if`.
- **542 mutants** over the five groups (103 fused multiply-adds, mostly from `fmapair.py` on the two matrix and spline products), all caught except six argued equivalent (Facts: "Testing depth 1 (session 11)"). Constructed cases were needed for: stick-threshold ties, levels of exactly -0.0, `d.y == ±lim`, a query answer only a callback could write, an object pointer aliasing the list it prunes, and a fused add before a truncation (separators from an exact search).
- Tests: **580** (was 524), all passing with `--no-fail-fast`; `--features translated`: all **523** difftests pass on the drafts (was 467).

**Surprises**
- **Callee-saved FPRs.** A model mismatch in `func_80034E20` was the callees saving `f20`/`f22` in their frames: at the calls the port holds matrix entries there, so models set FPRs the way they already set `s` registers.
- **Session 10 left three large depth-1 functions** behind the group boundary (`func_80012BF0`, `func_80014568`), and this session added `func_8003BAB0` (0x1660 bytes of float code) to them; all three are still unported.
- **The same name twice**: `channels::ENTRIES` (13 channel entries at `0x800A2870`) and `misc::ENTRIES` (a pointer to 0x7C-byte entries) are different things in different modules.
- Heredocs with an odd number of apostrophes failed again when writing doc files; docs went through a Python file instead. A nested unboxed strategy overflowed a test thread's stack (boxed now).

**In progress / not done**
- Stretch goals (OS hardware doubles, pure OS functions) not started.
- `func_80012BF0`, `func_80014568`, `func_8003BAB0`.

**Suggested next step**
- Continue depth 1 in address order from `func_8005058C` (`8005058C`, `8005065C`, `800521C0`, `80053220`, `80055AEC`, `80056464` and `80056844` with FCR31 idioms, `80057ED4`, `80057F48`, ...), one test file per group, mutants in two worktrees.
- For every group: set the `s` registers **and callee-saved FPRs** the port holds before replaying callees; construct ties for every `<`/`<=` a random input can't reach; check each mutant run's baseline.

### 2026-09-30 — Session 12

**Done**
- Start checks: `verify-rom`, `recomp`; `cargo test --no-fail-fast` 580 passed, `--features translated` 523 passed (every ported function translating).
- **Goal 1: depth 1 continued in address order, five groups**, `0x8005058C..0x8007EE4C` (Facts: "Depth 1, session 12"; test files `depth1_8005058C.rs`, `depth1_8005C210.rs`, `depth1_800689A0.rs`, `depth1_8007B06C.rs`, `depth1_800672D4.rs`). **554/1374 verified** (was 518); depth 1 is 136 of 219. Group 12 includes the large `func_80056844` (0xBA4, a HUD layout of 70 setter calls); group 16 is the two pod-engine functions `func_800672D4` and `func_80068410`.
- **The FCR31 idiom in double**: new `fpu::to_unsigned_d` (Facts: "FPU control register"), used by `func_80056464` and `80056844`.
- **Mutants: 741** over the five groups (237 + 155 + 156 + 80 + 113), 720 caught, 21 argued equivalent (Facts: "Testing depth 1 (session 12)"). Constructed cases were needed for sign-only sums (five cancellation separators), fused sums across a binade or a multiple of 8, `-0.0` results, thresholds written equal to computed values, and ties reached only through a step that leaves a value unchanged.
- Tests: **628** (was 580), all passing with `--no-fail-fast`; `--features translated`: all **571** difftests pass on the drafts (was 523).

**Surprises**
- **Callees read data-segment constants**: atan2's series on the random background produced a NaN in about one run in five, aborting the binary; only the translated full run showed it. `load_data` is now in every test whose callees might read constants.
- **The fixed background pattern** hid a whole class of mutants (record flags the same in every case); record-setting tests randomise the record table now.
- **NaN reaching guarded ops inside recursive C calls**, where the model can't check it, and inside a callee (`func_80081700`'s `0 / 0`): models reject those inputs before replaying.
- Three of my models or statements were wrong, none of the ports: `func_80057F48`'s player test inverted, `func_8005C210`'s alias case leaving the domain, and `func_8006B9C8`'s `0 / 0` reaching a callee. The regression files they left were deleted.
- A pinned test that failed on its own made its mutants look caught; the baseline is rerun after every test change now.

**In progress / not done**
- `func_80012BF0`, `func_80014568`, `func_8003BAB0` (the three large depth-1 functions) are still unported.
- Stretch goals (OS hardware doubles, pure OS functions) not started.

**Suggested next step**
- Continue depth 1 in address order from `func_8007EE4C`'s successor (`cargo xtask next-function -n 400`, depth-1 rows sorted by address: `8008035C`, `80080408`, `80081814`, `80081948`, `80081BE8`, ...), one test file per group, mutants in two worktrees (each run started as its own command).
- For float functions whose sums only pick a branch, plan the cancellation separators with the port; load the data segment from the start.

### 2026-10-01 — Session 13

**Done**
- Start checks: `verify-rom`, `recomp`; `cargo test --no-fail-fast` 628 passed, `--features translated` 571 passed (every ported function translating).
- **Goal 1 done: all 18 regular ready depth-1 functions**, in two groups (`depth1_8008035C.rs`: 9 functions, 122 mutants; `depth1_80083D80.rs`: 9 functions, 86 mutants), all caught (Facts: "Depth 1, session 13").
- **Goal 2, one of three large functions**: `func_80014568` (the glyph outline and shadow, 41 mutants). `func_80012BF0` and `func_8003BAB0` are drafted, not ported.
- **Goal 3**: the decision on `__osDisableInt`/`__osRestoreInt` (Facts: "CP0 Status"; ported over the runtime hooks, Status in `status_reg`, the translator taught both shapes, 11 mutants); OS group 1 (13 pure libultra functions, 53 mutants); the osGetCount contract double and the stubs for ignored functions (Facts: "OS work, session 13"); `func_80006FE4` and `func_800811DC`, the two game functions that became ready (9 and 13 mutants).
- **590/1374 verified** (was 554). Tests: **667** (was 628), all passing with `--no-fail-fast`; `--features translated`: all **609** difftests pass on the drafts (was 571), every ported function translating. No function that existed before the session changed (checked per module against 7101c06).

**Surprises**
- **A wrong claim, caught by brute force**: I first wrote that a positive constant can't separate the fused `10 x - c` from the unfused one after truncation; a check of 1.5 million inputs found 838 separators. The test now searches for them at test time, and the doc says so.
- **N64Recomp's `cop0_status_write` line** has the next instruction's address comment on it (no newline), which the translator's parser rejected.
- **recomp.toml's ignored functions had no stubs**: nothing compiled into the oracle had called one until `func_800811DC`'s C was selected.
- The 18 regular functions passed their difftests at once; every miss in the mutant runs was in the tests (aliasing placements, exact ties, zero vectors on the dominant axis).

**In progress / not done**
- `func_80012BF0` (the text parser: two jump tables, frame halfwords as state, uninitialised frame reads) and `func_8003BAB0` (0x1660 bytes of float code): drafted only.
- Hardware doubles for `osSetIntMask` (`func_80090500`, blocks six game functions) and `osAiGetLength` (`func_800883E0`).

**Suggested next step**
- **Depth 2 is open**: 103 game functions at depth 2 are ready (all callees verified; 90 were already at the start of this session), from `func_80000D80` up, many of them float. Depth 1 has only `func_80012BF0` and `func_8003BAB0` left among game functions. Continue in address order, groups of 6-10 as before.
- More OS work, which gates the rest of depth 1: the 98 ready OS-range functions (`cargo xtask next-function -n 400`, rows flagged "OS range?"), small pure ones first in address order as OS groups; hardware doubles for the device-register readers (osSetIntMask, osAiGetLength) next to `difftest::hw::install_count`; then the message-queue doubles (plan item 4).
- `func_80012BF0` needs a model of the text parser (control codes `~` + letter, colours `~0`..`~9`, the font's glyph tables); start from `func_800129E4`'s doc, which parses the same strings.

### 2026-10-01 — Session 14

**Done**
- Start checks: `verify-rom`, `recomp`; `cargo test --no-fail-fast` 667 passed, `--features translated` 609 passed (every ported function translating).
- **Goal 1: depth 2 opened, 39 functions in seven groups**, `0x80000D80..0x8003F974` (Facts: "Depth 2, session 14"; test files `depth2_80000D80.rs`, `depth2_80004160.rs`, `depth2_8000EEE0.rs`, `depth2_80016F0C.rs`, `depth2_80029494.rs`, `depth2_8003398C.rs`).
- **Goal 2, hardware doubles**: `osSetIntMask` and `osAiGetLength` as contract doubles, each checked against N64Recomp's own C through a new probe mechanism in the oracle (Facts: "Hardware doubles"); the four libaudio event-queue functions they unblock. **OS group 2**: nine small pure libultra functions (Facts: "OS work, session 14").
- **638/1374 verified** (was 590). Mutants: 629 over the session (114 + 65 + 87 + 125 + 72 + 88 for depth 2; 15 for the doubles, 28 and 35 for the OS ports), 617 caught, 12 argued equivalent (Facts: "Testing depth 2 (session 14)").
- Tests: **731** (was 667), all passing with `--no-fail-fast`; `--features translated`: all **673** difftests pass on the drafts (was 609), every ported function translating. No function that existed before the session changed (checked per module against 7cd8b6d).

**Surprises**
- **F and G are always parallel** in `func_80004160`, so the fused products of `fg = F . G` have no separators in practice; a brute force over about two million inputs near the zeros found none.
- **A coincidence hid a branch**: the first `dd` separators had both branches scale by -1.0 (`h - u = 2 sqrt(T)`).
- **My model read register arguments from their home slots** in the input state (`func_80004160`); the C disagreed at once.
- **IDO -O3's interprocedural registers**: `func_80088B70` takes its arguments in `s2`/`s3`; it ports like any function.
- A ROM data constant (the 0.1 size threshold) slipped into a test as a typed bit pattern; caught in the end-of-session check and replaced by a read of baserom.z64.

**In progress / not done**
- Group F2 (`func_800366DC`, `80038950`, `8003AE64`) is drafted, not ported: `8003AE64` steps a spline walker across segments with a compare flag carried across labelled blocks; read the draft's control flow carefully.
- `func_80012BF0` and `func_8003BAB0` (the large depth-1 functions) untouched.
- `func_8008FC3C`/`8008FD60` (more `osSetIntMask` callers) need `func_80096710`.

**Suggested next step**
- Depth 2 from `func_800366DC` in address order (`cargo xtask next-function -n 500`, depth-2 rows without "OS range?"): F2, then `800408D0`, `80042BB8`, `80044A7C`, `80044CD8`, ... Many float; plan separators for sign-only sums and truncated or double multiply-adds with each group.
- OS group 3 from the ready OS-range list (`800899E0`, `80089AB0`, `80089CC0`, `8008BD90`, ...), checking drafts for KSEG1 addresses; the message-queue doubles (plan item 4) next.

### 2026-10-01/02 — Session 15

**Done**
- Start checks: `verify-rom`, `recomp`; `cargo test --no-fail-fast` 731 passed, `--features translated` 673 passed.
- **Most of the work was done by parallel group workers** (Facts: "Parallel group workers"), reviewed and cherry-picked into main by the lead: 26 commits on main (this entry included), from 638 to **762/1374 verified**.
- **Goal 1, depth 2**: 13 groups, `0x80030B90..0x80086EB4` (Facts: "Depth 2, session 15"), including the two large ones (`func_80052208` race positions, `func_800834F0` a tapered tube) and the game's random number generator (`func_80082BE0`).
- **Goal 2, OS**: OS groups 3 to 6 (54 libultra/libaudio functions), `alCopy` and the event queue's post/next, `osCreateMesgQueue`, and contract doubles for `osRecvMesg`/`osSendMesg`/`osJamMesg` (Facts: "Message-queue doubles", "OS work, session 15").
- **Goal 3, depth 1**: `func_80007FC8`, the text drawer `func_80012BF0`, and `func_8003BAB0` (a textured screen rectangle): no ready depth-1 game function is left.
- Checks on what was merged: no function that existed at 4e46cdd changed (every fn body and doc in game/difftest/oracle src compared); no proptest-regressions file added; a scan of the new tests for literals equal to data-segment floats found one typed ROM table (agentE's stat bounds), fixed to read baserom.z64. A plain full run on main as of `22771e5` passed (846); **the final full runs on the current main were not done**.

**Surprises**
- Workers reading the C's immediates wrong (130.0 read as 65, 2000 as 1000), always caught by the C at once.
- An interrupted mutant run (the session hit a usage limit mid-run) left mutants in two workers' module files; both found them by diffing their ports before committing.
- A test-built walker with a negative fork choice made the C read outside RDRAM (access violation instead of a divergence).
- `insert_ports.py` (a session helper) silently dropped helper functions after a port; a proptest-regressions file from a buggy model slipped into a commit (removed while merging).

**In progress / not done**
- `func_800695D4`, `80069A64`, `80069EC0` (agentI): **finished on its branch** (the 51 misses resolved: 429 mutants, 399 caught, 30 argued equivalent), only the csv marks and commit message held back; saved as a WIP commit on branch `s15-wtI` and merged at the start of session 16.
- `func_8007C074` (tests FCR31 flags: needs a decision on how the oracle models them).
- Names: the libultra names identified this session are in the csv notes, not yet in the name column.

**Suggested next step**
- Final checks on main (both full runs), then ask before pushing.
- Finish `s15-wtI`'s group; depth 3 (about 24 ready game functions); the callers of the queue functions that are now ready via the doubles (`next-function` shows them "via doubles").

### 2026-10-27/28 and 2026-12-22/23 — Session 16

**Done**
- `verify-rom` passed. The game's **depth 3** is done, `0x80000E94..0x80085FB0` (Facts: "Depth 3, session 16"), in 15 commits with the leftover depth-2 functions: from 762 to **829/1374 verified**. No ready game function of depth 3 or less is left.
- **Depth 4** is done too, `0x80001864..0x80086930`, with `func_8007C074` (Facts: "Depth 4, session 16"), in 3 commits: from 829 to **881/1374**.
- **Depth 5 and up** (Facts: "Depth 5 and up, session 16"): 91 functions, 972/1374.
- **Everything else that can be ported and tested alone**: 349 functions (Facts: "The three loops, the menus, the race and the rest"): **1321/1374**. No function is left that has generated C, isn't a hardware's or a runtime's, and could be tested on a made-up state; Facts lists the 53 that stay out.
- **Doubles**: twenty device functions, a cartridge bus, a controller pack and an EEPROM that answer, timers (Facts: "Device registers").
- **The harness is about ten times faster** (Facts: "Testing depth 5 and up").
- Six workers at once did 109 of the 349, each in its own copy of the repo; merged by top-level items (each function, helper or constant that a worker added or changed), after `git merge-file --union` had mixed the lines of two functions into one.
- Session 15's leftovers: `s15-wtI` merged at the start; its missing final runs are covered by the ones below.
- The last two worker branches, `s16-wtK` and `s16-wtL`, are cherry-picked into main (6a6bc2b, f835972).
- **Tools**: `run_tests.py` and `mutswitch.py` (Facts: "Testing depth 3").
- **Mutants**: 36415 over the session, 34575 caught, 1825 argued equivalent (per group in the commit messages), 15 not reached. Twelve of those are comparisons at a boundary no input hit exactly (batches of depth 5); the other three: `func_80080498`'s time cleared again at an open spline's end needs a turn within one step, and two read a segment id of `func_8007F430`/`800807E0` unsigned (negative ids are outside the domain).
- **Mutants of the last 349 functions** (not in the totals above; one build with every mutant in it, more kinds of changes than before): 56131 run, 50112 caught at first and about 180 more since by wider tests. The rest, about a tenth, was sorted by kind and the kinds that can hide a fault (a store or a call gone, a condition the other way round) read one by one: registers that a callee writes again, signed or unsigned where the value is never negative, comparisons at a boundary no input hits, stores written over at once, empty log calls, branches the real data never takes. Not every one of the others was read. No fault in a port was found this way.
- **Snapshots of the real game**: loader, comparisons and the hook that runs all ports together (Facts: "Snapshots of the real game"). No difference in game memory anywhere; one leftover register fixed.
- **Tests**, the last full runs (2026-12-23, on d3d6d6c): plain 233 binaries, 1722 passed, 0 failed, 378 s; the difftests against the translated drafts 221 binaries, 1660 passed, 3 failed, 364 s: the three functions the translator refuses (`func_8008C598`, `8008C638`, `8008C6D4`, as before). The snapshots passed in both. Before that: plain, with all 1321 functions: 232 binaries, 1677 passed, 3 failed and 2 crashed; all five were the tests' (two named an "unported" function that is ported now, a list of heap cursors without its end, a cup with too few racers, a bad checksum that is right by chance in one of 256), fixed and run again: passed. Before, both full runs passed with depth 4 and the first ten of depth 5: plain 1186 passed, 0 failed (181 binaries, 2073 s); the difftests against the translated drafts 1128 passed, 0 failed (169 binaries, 2013 s). Before, on 14531d1: plain 1053 passed, 0 failed (152 binaries, 1627 s); the difftests against the translated drafts 995 passed, 0 failed (140 binaries, 1500 s).

**Surprises**
- Three commits recorded no mutant results (654964b, bdae412, 6a6bc2b); they were run this time. They showed two real gaps in the tests, both closed, and no fault in the ports: the part-fitting swap landing on the selection word it re-reads, and an unseeded random draw leaving the tick count's high word in `a1`.
- `func_80081FB0` with `out` over `p` always finds the foot 0: `func_800819A4` stores its result before it reads `p` again.
- `func_8007D3CC` re-reads each object's kind after every match, so memory a callee writes can make it another kind. The flags halfword next to it is where a wrong offset hides: only flags equal to a later kind showed those mutants.
- A test loop skipped cases it found no input for (`else { continue }`), so some kinds were never tried. The generator's first call seeds itself from the tick count, which gives any state directly.
- `func_80020030` (the hangar) left the wrong model in `$t4` when there are no droids: found by running the tests again and again with new seeds, fixed (0e0e1c3).
- `func_80021294` (a pod from near) divides by 0 when its point is below the floor (-147) and the camera exactly level, or at no distance: no number in the original, an abort in the checked C, about once in 160 runs of its test. The test leaves those zeros out (800 runs pass); the port has it as a QUIRK. `func_8002AFFC` with a view outside 0x14..0x1E did the same more often, by what was on the stack.
- What a test's memory holds before matters as much as the inputs: seven stores could be removed unseen because the value was there already (`0x800A2198`, `219C`, `4BBC`, `4BC0`, `52B4`, the hangar's engines, the picture that is black). The tests put something else there now.
- A function whose tests are in several files (`func_8007CD50` in three, `func_8006FB00` and `func_800469B4` in two) looks untested to a mutant run that knows only one of them.
- Tests can be wrong by chance: a checksum that is right in one of 256, a list read past its end into the neighbouring buffer, a page number exactly at a limit. Repeating the whole suite with new seeds showed six of these after everything had passed once.
- The first draft of `func_80009FA0` merged branches that leave different `t`/`f` registers; dropped for the C's exact sequence.

- `func_8007C074` was held back since session 15 for "a decision on FCR31 flags" that had been made in session 10: it is the plain unsigned-conversion idiom, and ten functions already port it with `fpu::to_unsigned_s`/`_d` (Facts: "FPU control register").

**In progress / not done**
- main is ahead of origin/main; push only when the user says so.
- Branches `s16-wtK`, `s16-wtL`, `s16-wtM` and their worktree entries removed (contents compared with main first).

**What is left, and the suggested order**
1. (Done in session 17.) **The boot and the main loop** (`8002F550`, `8002F750`), as part of the platform layer: threads, message queues, display lists and sound tasks handed to a runtime. That is where the 53 functions left out get their replacements.
2. **More of the game on the snapshots** (cheap): other tracks, two players, a controller pack, a saved game. 950 of the 1321 ports are reached now; a save from each of those places would reach most of the rest.

### 2026-12-23 — Session 17

**Done**
- `verify-rom` passed. **The game starts by itself:** from the ROM to the title screen, without a snapshot or recompiled C (Facts: "The runtime", design first, then as built).
- **Ported:** the first thread `func_8002F550`, the main loop `func_8002F750`, the entry point and `func_80000450` (`game::boot`), `__osSetFpcCsr` (`libultra`), and 35 functions on device registers, caches, queues and the managers' threads (`game::os`; most were test doubles before). **1361/1374**. The other 13 have no C or are never called; four of them (`8008C550`, `80097980`, `8008CB10`, `8008D284`) are the runtime's.
- **New crates:** `runtime` (devices, interrupts, threads, time) and `racer` (the program). `game` links without the oracle.
- **The boot compared**, C against ports, all of memory after each of 1900 pictures, without and with buttons: no difference.
- **Tools:** the oracle's build compiles side by side (over 2 minutes before, 32 s now); `run_tests.py --cpus N`, to run the plain and the translated suite at once.
- **Tests**, the last full runs (2026-12-23, both at once, each on half of the machine): plain 237 binaries, 1736 passed, 0 failed, 770 s; the difftests against the translated drafts 223 binaries, 1674 passed, 3 failed, 646 s: `func_8008C598`, `8008C638`, `8008C6D4`, which the translator refuses, as before. After those runs only `tests/boot_functions.rs` was changed (wider, one more test) and run again by itself: 13 passed, 7 times.
- **Mutants** of the new ports that have a test of their own in `boot_functions.rs` (not the ones that only moved from the doubles): 1820 run (boot 415, os 1405), 1767 caught. The 53 left were read one by one: branches for a negative size that is a constant, the data segment copied onto itself, values already there or overwritten before they are read, the return address reloaded (no callee changes it), counts of queues taken as unsigned (never negative). The first run showed gaps in the tests, not in the ports: a stack inside the memory that is cleared, memory that was 0 already, a halfword like its neighbour, sizes one over a piece, a PI that was never busy. Closed.

**Surprises**
- The game isn't tied to the screen's rate: how long the graphics chips are said to take sets how many pictures it makes a second.
- The registers' C, which could never run in a normal test, and its double became one port behind two hooks, with no loss of checks.
- Three tests used `func_8002F750` and `func_800827C0` as "a function that isn't ported"; they name others now.

**In progress / not done**
- No picture, no sound: display lists and sound tasks are taken and said to be done. No save file, no controllers from outside the program.
- main is ahead of origin/main; push only when the user says so.

**Suggested next step**
1. **A window with the picture:** the display lists are in memory, right to the byte. It needs a renderer for F3DEX2 lists (SPEC phase 6; check licences first), and the clock on the wall instead of the counted one.
2. Then controllers, sound, and the EEPROM in a file.
3. Cheap in between: let the boot test go on into a race, by a longer plan of buttons.

### 2026-12-24 — Session 18

**Done**
- **The game has a picture and a window** (Facts: "The picture"): crate `gfx`, the window in `racer`, keyboard and controllers, the EEPROM in a file, real time.
- **A race from the switch on** (`racer --press 1900-3400:8000/90,3400-6000:8000 --png dumps/run`): cantina, initials, track, main menu, countdown, driving (into the wall: nobody steers). A run up to the middle of it takes 46 s for 83 s of the console's, with other work on the computer.
- **Tests** (2026-12-24, both at once): plain 240 binaries, 1750 passed, 0 failed; the difftests against the translated drafts 224 binaries, 1677 passed, 3 failed (`func_8008C598`, `8008C638`, `8008C6D4`, as before).

**Surprises**
- The renderer drew recognisable pictures of the snapshots the first time; the one real fault was the blender's settings in one-round mode.
- Races and menus are drawn 480 lines high, interlaced.

**In progress / not done**
- No sound. A race hasn't been driven to its finish yet.
- main is ahead of origin/main; push only when the user says so.

**Suggested next step**
1. **A race driven by the user**, to hear what is wrong; then **the sound**: the sound tasks are in memory as the display lists were, they need their mixer (the audio microcode's commands), and a device.
2. The frame rate: with the fixed estimates the game draws 30 a second; more is possible now, but it changes the length of a step.
3. "Without the ROM", step 1: the folder in place of the ROM.

### 2026-12-24 — Session 18, second part

**Done**
- **A race driven by the user:** "pretty flawless".
- **The VI's smoothing**, F10 to see without.
- **The ROM is needed once** (Facts: "Without the ROM"): `racer` takes everything out into `assets/`, makes its cartridge of that, and lays `custom/` over it. The 25 tracks have a list of their own.
- **Builds stay small** (Facts: "Disk space").
- **Tests** (both at once): plain 241 binaries, 1762 passed, 0 failed; translated 224 binaries, 1677 passed, 3 failed (`func_8008C598`, `8008C638`, `8008C6D4`, as before). `target/debug` was about 12 GB with both.

**Surprises**
- The original's compressor could be had to the byte, with its fault. The header's clock rate matters. Drive D: was full.

**In progress / not done**
- No sound. No editable form of the models. Own sounds can't be put in yet.
- main was pushed at the end; push only when the user says so.

**Suggested next step**
1. **The track editor** (Facts: "Track models", "The track editor"): first `assets::track`, the reader and writer of the models.
2. The sound: the mixer of the audio microcode, a device; then an encoder for WAVs of one's own.
3. `data.bin` split up: the pods' numbers, the texts.

### 2026-12-24 — Session 19

**Done** (the track editor, all six stages)
- **`assets::track`**: the tracks' models as structs and back; the 25 byte for byte, and laid out in another order they give the same pictures in a race.
- **`racer --race TRACK`**: through the menus unseen, all 25.
- **The crate `editor`**: the viewer, then changing an original (Facts: "The track editor"), with undo, saving into `custom/` and back to the original. `cargo run --release -p editor`.
- **After the user's first try** ("it will sometimes select multiple things at once like they're linked"): each thing is separate.
- **New tracks from a path** (Facts: "A track of one's own" under "The track editor"): points, width, lean, walls, ground, textures, hills, limits; the first loop is raced a full lap by all twelve, and in all 25 places.
- **The catalogue** of what the 25 tracks contain (Facts: "What the tracks contain"), the yardstick for the user's aim: a new track can have any feature of an original.
- **Side roads, scenery of the originals, models from Blender** (Facts: under "The track editor").
- **Then down the list** of "What the tracks contain": ground in strips and patches, tunnels, light and fog by stretch, running textures; tracks as long as the longest originals; scenery that bursts, things that fall; things that move, as in the originals or in a way of one's own; things that topple, begin to move or blow up, from a lap on; doors and traps; the planets' own things; lights; water, ice and grates one sees through; tubes to fly in without weight; things that go away, or start over. That table has no "no" left.
- **A new track along any of the 25 ways**, with the original's looks and scenery at the same places if wished (Facts: "Along an original's way"). Each stretch can have its own road, walls and banks, and gets the original's strips of other ground.
- **A changed texture runs if the old one did** (`change::texture`). And what ran a material that no piece has any more goes with it: the reader takes such a material for raw bytes, and the track couldn't be saved. Seen on seven tracks (1, 7, 8, 12, 13, 19, 22) when the last piece with a running texture was deleted, on four of them (12, 13, 19, 22) also when it got another one.
- **Tests**: `editor` 108 (the window with made-up mouse and keys among them; races on changed tracks: a pod runs into a copied pillar and comes no nearer than 5 to its front, lava under it is noticed, three tracks with all sorts of changes race on for 25 s), `racer` 7, `assets` 24; all pass. The ported code wasn't touched, so the rest wasn't run.

**Surprises**
- Seen and solid pieces are apart, even for one and the same rock: the editor has a button that chooses both.
- A race that loads for a few ticks longer slowly becomes another race.
- Marks along the walls of the first loop weren't holes: a light dot in the corner of the original's wall texture.
- What happens within 900 after the line has to be set off after the line: a trigger on it goes off in the countdown, one before it never in the first lap.
- A thing behind the wall of a road can't topple onto it: the wall holds it up. The editor says so.
- A hole in the wall where a side road leaves a leaning bend was real: seen in a picture first, then made into a test. A thin crack at the tips of the walls there is only checked by eye.

**In progress / not done**
- The user tries stage 6.
- Points of an original's path can be moved, not added.
- What some kinds of triggers do is read from the code, not seen (those without a * under "Triggers by kind").
- main is ahead of origin/main; push only when the user says so.

**Checking**: `cargo clippy` stops at two remarks in the ported crate `game` before it comes to the editor; `--no-deps` looks at the editor alone (only matters of style there).

**Suggested next step**
1. What the user finds in stage 6 and in the list since then.
2. What goes by the track's number and so is still the replaced original's (Facts, "A track of one's own"): music, how good the other racers are, the flight's length. That needs the ported code's tables, so ask first.
3. Tracks beside the 25 instead of in their place.

### 2026-12-25 — Session 19, second part

**Done**
- **Five new tracks**, asked for by the user ("make some new tracks yourself using the toolkit"). `cargo run --release -p editor --example new_tracks [-- FOLDER [NAME]]` makes them, as recipes like the window's, and puts them into `custom/`; one that is there already is left alone (so to have one made anew, take it out of the game and delete its folder first). In the example there are only numbers: which texture, which thing of which track.

| Track | In the place of | Lap | Best and middle lap of the computer's pods | In it |
|---|---|---|---|---|
| Krayt Canyon | 0 Boonta Training Course | 43,486 | 122 s, 128 s | a figure of eight with a bridge over its own canyon, tunnel, dunes, short cut, falling rocks, sandcrawler |
| Icefall Plunge | 4 Andobi Mountain Run | 46,716 | 96 s, 111 s | 1100 down a ravine, a lake of ice, ice tunnel, short cut |
| Furnace | 15 Inferno | 35,478 | 77 s, 85 s | dark and narrow, lava beside the road, a pool in the lava tunnel, short cut |
| Reactor Run | 20 Executioner | 44,819 | 96 s, 111 s | 450 degrees down round a reactor, two tubes without weight, pistons, a harmful current |
| Gazza Nights | 16 Mon Gazza Speedway | 21,178 | 64 s, 75 s | short, wide, leaning bends |

- **Raced** by all twelve pods, from `custom/`: every point of every track is come by, short cuts too; at most some 5900 of 10,000 commands a picture. Three-lap races end as on the originals.
- **Tests:** `editor` 108, `racer` 7, `assets` 24, all pass, with the five in `custom/`. The library wasn't changed.

**Surprises**
- **Pods wreck each other in bunches, by chance:** the same track from another start has none or 4 to 16. Krayt Canyon: none in 10 of 12 starts, 6 and 8 in the others. So one race says little about a track; take several starts.
- **The place decides how well the others drive:** Icefall Plunge in place 2 had 15 to 29 wrecks a lap whatever was taken away (boosts, ice, snow, side road, things), in place 4 mostly none to 6.
- A pillar that is to topple onto the road must stand on its edge (half the width less some 15), not down the bank.
- A race ends when the player's pod has its three laps; the others needn't have.
- A round of straights and bends closes if two of the straights are left open and worked out (`closed` in the example); the two mustn't be parallel, and the drawing must leave room for them.

**In progress / not done**
- Nobody has driven the five yet: they are only tried with the computer's pods. How they feel (too narrow, too fast, too dark) is for the user to say.
- main is ahead of origin/main; push only when the user says so.

**Suggested next step**
1. What the user finds when driving them, and in the editor.
2. As before: what goes by the track's number (music, the others' skill, the flight's length; ask first), and tracks beside the 25.

### 2026-12-25 — Session 20

**Done**
- **The game has its sound** (Facts: "The sound"): music, engines, voices, echo; in `racer` and in the editor's Play.
- **Tests:** new `sound` 4, `racer` 8; `assets` 24, `editor` 108, `boot` 3; all pass. Half a minute in real time with drawing: no gap; the longest picture 43 ms.

**Surprises**
- The table of the microcode is a plain Kaiser window, so it needn't be taken out of the ROM.
- The mixer was right at once; what was wrong in races was the time it ran at.

**In progress / not done**
- Nobody has listened yet: what is checked is that the samples are the console's, that nothing is missing between buffers and that none come too late.
- No loudness of its own in the window (the game's options have one for music and one for effects).
- Own sounds can't be put in yet: the encoder for WAVs is missing.
- main is ahead of origin/main; push only when the user says so.

**Suggested next step**
1. What the user hears, and what they find on the five tracks.
2. The encoder: one's own WAVs as the game's samples.
