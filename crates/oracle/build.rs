//! Builds the oracle: N64Recomp's generated C for the functions listed in
//! `functions.txt`, a stub for every other recompiled function, a minimal
//! stub runtime, and the layout shims.

use std::collections::BTreeSet;
use std::env;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

fn main() {
    let manifest = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let root = manifest.join("../..");
    let out = PathBuf::from(env::var("OUT_DIR").unwrap());

    let recomp_dir = env::var_os("RACER_N64RECOMP_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("third_party/N64Recomp"));
    let include = recomp_dir.join("include");
    if !include.join("recomp.h").exists() {
        panic!(
            "recomp.h not found under {}. Clone N64Recomp into third_party/ or set RACER_N64RECOMP_DIR.",
            include.display()
        );
    }

    let generated = env::var_os("RACER_GENERATED_DIR").map(PathBuf::from).unwrap_or_else(|| root.join("generated"));
    if !generated.join("funcs.h").exists() {
        panic!(
            "\n\nNo recompiled C found in {}.\n\
             The oracle compiles N64Recomp's output, which is ROM-derived and not committed.\n\
             Generate it with `cargo xtask recomp` (needs baserom.z64, see `cargo xtask verify-rom`,\n\
             and the N64Recomp build in third_party/), or set RACER_GENERATED_DIR.\n\n",
            generated.display()
        );
    }

    let list_path = manifest.join("functions.txt");
    let selected = read_list(&list_path);

    // Every function N64Recomp generated, from funcs.h.
    let funcs_h = fs::read_to_string(generated.join("funcs.h")).unwrap();
    let mut all: BTreeSet<String> = funcs_h
        .lines()
        .filter_map(|l| l.strip_prefix("void ")?.strip_suffix("(uint8_t* rdram, recomp_context* ctx);"))
        .map(str::to_string)
        .collect();
    assert!(all.len() > 1000, "funcs.h: expected the full function list, found {}", all.len());

    // The functions recomp.toml has N64Recomp ignore (privileged
    // instructions) have no C and aren't in funcs.h, but generated callers
    // still call them. They get stubs like every other function, so a test
    // can install a double for one (doubles.txt) and anything else traps.
    // None can be selected: there is no C to compile.
    let toml_path = root.join("recomp.toml");
    println!("cargo:rerun-if-changed={}", toml_path.display());
    let toml = fs::read_to_string(&toml_path).unwrap();
    let (_, rest) = toml.split_once("ignored = [").expect("recomp.toml: no `ignored = [` list");
    let (list, _) = rest.split_once(']').expect("recomp.toml: unterminated `ignored` list");
    for name in list.lines().filter_map(|l| l.trim().strip_prefix('"')?.split_once('"').map(|(n, _)| n.to_string())) {
        all.insert(name);
    }

    let mut sources = Vec::new();
    let wrappers = out.join("oracle_c");
    fs::create_dir_all(&wrappers).unwrap();
    for name in &selected {
        let path = generated.join(format!("{name}.c"));
        if !path.exists() || !all.contains(name) {
            panic!(
                "{} is missing or not in funcs.h. Is {name} in symbols/racer.syms.toml and not ignored in \
                 recomp.toml? Re-run `cargo xtask recomp` if the symbol file changed.",
                path.display()
            )
        }
        println!("cargo:rerun-if-changed={}", path.display());
        // The C under the name `c_func_X`: `func_X` is an entry of ours that leads there, unless the thread has a
        // hook (`oracle::entries`).
        sources.push(renamed(&wrappers, &path, name, "c"));
    }

    // Every other recompiled function gets a stub, so any symbol that a
    // selected function or a Rust port (game::imports) calls is defined. The
    // stub runs the test double the current thread installed for it
    // (oracle::doubles), or traps loudly if there is none.
    let selected_set: BTreeSet<&str> = selected.iter().map(String::as_str).collect();
    let mut stubs = String::from(
        "#include \"recomp.h\"\nvoid oracle_callee(const char* name, uint8_t* rdram, recomp_context* ctx);\n",
    );
    for c in all.iter().filter(|c| !selected_set.contains(c.as_str())) {
        writeln!(stubs, "RECOMP_FUNC void {c}(uint8_t* rdram, recomp_context* ctx) {{ oracle_callee(\"{c}\", rdram, ctx); }}")
            .unwrap();
    }
    // Every function by its start address, for the stub runtime's
    // get_function (LOOKUP_FUNC): it resolves to the compiled-in C or the
    // stub above, exactly as a direct call would.
    let mut table: Vec<(u32, &str)> = all
        .iter()
        .filter_map(|c| {
            let vram = match c.strip_prefix("func_") {
                Some(h) => u32::from_str_radix(h, 16).ok()?,
                None if c == "recomp_entrypoint" => 0x8000_0400,
                None => return None,
            };
            Some((vram, c.as_str()))
        })
        .collect();
    table.sort_unstable();
    // The entries of the functions with C: that C, or the thread's hook.
    stubs.push_str(
        "#ifdef _MSC_VER\n#define PER_THREAD __declspec(thread)\n#else\n#define PER_THREAD _Thread_local\n#endif\n\
         typedef void (*oracle_hook)(uint32_t which, uint8_t* rdram, recomp_context* ctx);\n\
         static PER_THREAD oracle_hook hook;\n\
         void oracle_set_hook(oracle_hook h) { hook = h; }\n",
    );
    for (k, c) in selected.iter().enumerate() {
        writeln!(stubs, "RECOMP_FUNC void c_{c}(uint8_t* rdram, recomp_context* ctx);").unwrap();
        writeln!(stubs, "RECOMP_FUNC void {c}(uint8_t* rdram, recomp_context* ctx) {{ if (hook) hook({k}, rdram, ctx); else c_{c}(rdram, ctx); }}").unwrap();
    }
    writeln!(stubs, "const struct oracle_function {{ uint32_t vram; recomp_func_t* func; }} oracle_functions[] = {{").unwrap();
    for (vram, c) in &table {
        writeln!(stubs, "    {{ 0x{vram:08X}u, {c} }},").unwrap();
    }
    writeln!(stubs, "}};\nconst size_t oracle_function_count = {};", table.len()).unwrap();
    let stubs_path = out.join("oracle_callee_stubs.c");
    fs::write(&stubs_path, stubs).unwrap();

    // Functions tests may replace with doubles, and how far each double goes
    // (doubles.txt; also read by `cargo xtask next-function`).
    let doubles_path = manifest.join("doubles.txt");
    let doubles = read_doubles(&doubles_path);
    let mut rs_doubles = String::from("/// Every function listed in doubles.txt, with its kind.
pub const LISTED: &[(&str, Kind)] = &[
");
    for (name, kind) in &doubles {
        if selected_set.contains(name.as_str()) {
            panic!("{}: {name} is compiled into the oracle (functions.txt), so a double for it would never run", doubles_path.display());
        }
        if !all.contains(name) {
            panic!("{}: {name} is not a recompiled function (not in funcs.h nor ignored in recomp.toml)", doubles_path.display());
        }
        writeln!(rs_doubles, "    (\"{name}\", Kind::{kind}),").unwrap();
    }
    rs_doubles.push_str("];
");
    fs::write(out.join("oracle_doubles.rs"), rs_doubles).unwrap();

    // Contract doubles that have generated C get that C compiled a second
    // time as `probe_func_X` (a define renames the symbol in its own
    // translation unit), so a test can check the double against N64Recomp's
    // code: on a buffer that covers the device registers the C touches
    // (they lie past RDRAM), not in a difftest. Its calls still go to the
    // stubs above.
    let probes: Vec<&String> = doubles
        .iter()
        .filter(|(name, kind)| *kind == "Contract" && generated.join(format!("{name}.c")).exists())
        .map(|(name, _)| name)
        .collect();
    let mut rs_probes = String::from("extern \"C\" {\n");
    for name in &probes {
        writeln!(rs_probes, "    fn probe_{name}(rdram: *mut u8, ctx: *mut game::recomp::RecompContext);").unwrap();
    }
    rs_probes.push_str("}\n\n/// The generated C of every contract double that has some, by name.\npub const PROBES: &[(&str, game::recomp::RecompFn)] = &[\n");
    for name in &probes {
        writeln!(rs_probes, "    (\"{name}\", probe_{name}),").unwrap();
    }
    rs_probes.push_str("];\n");
    fs::write(out.join("oracle_probes.rs"), rs_probes).unwrap();
    let mut probe_sources = Vec::new();
    for name in &probes {
        let path = generated.join(format!("{name}.c"));
        println!("cargo:rerun-if-changed={}", path.display());
        probe_sources.push(renamed(&wrappers, &path, name, "probe"));
    }
    if !probe_sources.is_empty() {
        base_build(&include).warnings(false).files(&probe_sources).compile("oracle_probes");
    }

    // Rust declarations for the selected functions.
    let mut rs = String::from("extern \"C\" {\n");
    for name in &selected {
        writeln!(rs, "    pub fn {name}(rdram: *mut u8, ctx: *mut game::recomp::RecompContext);").unwrap();
        writeln!(rs, "    fn c_{name}(rdram: *mut u8, ctx: *mut game::recomp::RecompContext);").unwrap();
    }
    rs.push_str("}\n\n/// Every function compiled into the oracle, by name.\npub const FUNCTIONS: &[(&str, game::recomp::RecompFn)] = &[\n");
    for name in &selected {
        writeln!(rs, "    (\"{name}\", {name}),").unwrap();
    }
    rs.push_str("];\n\n/// Their C itself, past the hook, in the same order.\npub const ORIGINALS: &[game::recomp::RecompFn] = &[\n");
    for name in &selected {
        writeln!(rs, "    c_{name},").unwrap();
    }
    rs.push_str("];\n");
    fs::write(out.join("oracle_funcs.rs"), rs).unwrap();

    // Shims and stub runtime: our code, warnings on.
    let mut shims = base_build(&include);
    shims.files(["c/layout_shim.c", "c/ctx_shim.c", "c/stub_runtime.c", "c/fpu_probe.c", "c/unaligned_probe.c"]).file(&stubs_path);
    shims.compile("oracle_shims");

    // Generated code: warnings off (unused locals in every function).
    if !sources.is_empty() {
        let mut gen = base_build(&include);
        gen.warnings(false).files(&sources);
        gen.compile("oracle_recomp");
    }

    println!("cargo:rerun-if-changed=c");
    println!("cargo:rerun-if-changed={}", list_path.display());
    println!("cargo:rerun-if-changed={}", doubles_path.display());
    println!("cargo:rerun-if-changed={}", generated.join("funcs.h").display());
    println!("cargo:rerun-if-changed={}", include.join("recomp.h").display());
    println!("cargo:rerun-if-env-changed=RACER_N64RECOMP_DIR");
    println!("cargo:rerun-if-env-changed=RACER_GENERATED_DIR");
}

/// A C file that has the generated one of `name` with its function called `{prefix}_{name}`.
fn renamed(dir: &Path, generated: &Path, name: &str, prefix: &str) -> PathBuf {
    let file = dir.join(if prefix == "c" { format!("{name}.c") } else { format!("{prefix}_{name}.c") });
    let from = generated.canonicalize().unwrap().display().to_string().trim_start_matches(r"\\?\").replace('\\', "/");
    let text = format!("#define {name} {prefix}_{name}\n#include \"{from}\"\n");
    if fs::read_to_string(&file).ok().as_deref() != Some(&text) {
        fs::write(&file, text).unwrap();
    }
    file
}

fn base_build(include: &Path) -> cc::Build {
    let mut b = cc::Build::new();
    b.include(include).std("c11");
    // Honour the rounding-mode switches recomp.h makes with fesetround (the
    // game's FCR31 idiom, NOTES.md) instead of letting the compiler assume
    // round-to-nearest.
    if b.get_compiler().is_like_msvc() {
        b.flag("/fp:strict");
    } else {
        b.flag("-frounding-math");
    }
    b
}

fn read_list(path: &Path) -> Vec<String> {
    let text = fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let mut names = Vec::new();
    for line in text.lines() {
        let line = line.split('#').next().unwrap().trim();
        if line.is_empty() {
            continue;
        }
        assert!(
            line.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'),
            "{}: bad function name {line:?}",
            path.display()
        );
        if !names.iter().any(|n| n == line) {
            names.push(line.to_string());
        }
    }
    names
}

/// `name kind # comment` lines of doubles.txt; kind is `contract` or
/// `stand-in`. Returns the name and the `Kind` variant.
fn read_doubles(path: &Path) -> Vec<(String, &'static str)> {
    let text = fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let mut out: Vec<(String, &'static str)> = Vec::new();
    for line in text.lines() {
        let line = line.split('#').next().unwrap().trim();
        if line.is_empty() {
            continue;
        }
        let f: Vec<&str> = line.split_whitespace().collect();
        let kind = match f.as_slice() {
            [_, "contract"] => "Contract",
            [_, "stand-in"] => "StandIn",
            _ => panic!("{}: expected `name contract|stand-in`, got {line:?}", path.display()),
        };
        assert!(
            f[0].bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'),
            "{}: bad function name {:?}",
            path.display(),
            f[0]
        );
        assert!(!out.iter().any(|(n, _)| n == f[0]), "{}: {} listed twice", path.display(), f[0]);
        out.push((f[0].to_string(), kind));
    }
    out
}
