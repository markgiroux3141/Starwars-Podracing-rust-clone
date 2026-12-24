//! Writes the symbols the ports call each other by (`game::imports`): one function for each, that leads to the port, to
//! the runtime, or (nobody has it) to an end with a message. Reads our own sources only.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::PathBuf;
use std::{env, fs};

/// What the runtime has in place of code that needs the machine.
const RUNTIME: [(&str, &str); 3] = [("func_8008C550", "count"), ("func_80097980", "set_compare"), ("func_8008D284", "dispatch")];

fn main() {
    let game = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap()).join("../game/src");
    let read = |f: &str| {
        let p = game.join(f);
        println!("cargo:rerun-if-changed={}", p.display());
        fs::read_to_string(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))
    };
    println!("cargo:rerun-if-changed=build.rs");

    // `Ported { vram: ..., name: "func_X", func: module::func_X },` in both lists.
    let mut functions: BTreeMap<String, String> = BTreeMap::new();
    for (file, module) in [("lib.rs", ""), ("os.rs", "os::")] {
        for part in read(file).split("name: \"").skip(1) {
            let (name, rest) = part.split_once('"').unwrap();
            let path = rest.strip_prefix(", func: ").and_then(|r| r.split_once(' ')).unwrap_or_else(|| panic!("{file}: the entry of {name}")).0;
            let path = if path.contains("::") { path.to_string() } else { format!("{module}{path}") };
            functions.insert(name.to_string(), format!("game::{path}"));
        }
    }
    assert!(functions.len() > 1300, "found {} ports", functions.len());
    for (name, f) in RUNTIME {
        assert!(functions.insert(name.to_string(), format!("runtime::hooks::{f}")).is_none(), "{name} is a port");
    }

    let imports = read("imports.rs");
    let imported: BTreeSet<&str> = imports.lines().filter_map(|l| l.strip_prefix("    func_")?.split_once(',').map(|_| &l[4..17])).collect();
    let mut out = String::new();
    for (name, path) in &functions {
        writeln!(out, "#[no_mangle]\nunsafe extern \"C\" fn {name}(rdram: *mut u8, ctx: *mut RecompContext) {{ {path}(rdram, ctx) }}").unwrap();
    }
    for name in imported.iter().filter(|n| !functions.contains_key(**n)) {
        writeln!(out, "#[no_mangle]\nunsafe extern \"C\" fn {name}(_: *mut u8, _: *mut RecompContext) {{ runtime::hooks::fail(\"{name} is called, which has no port\".into()) }}").unwrap();
        println!("cargo:warning={name} is imported by a port, but has no port itself");
    }
    writeln!(out, "/// Every function by its address, in order.\npub const FUNCTIONS: &[(u32, RecompFn)] = &[").unwrap();
    for name in functions.keys() {
        let vram = name.strip_prefix("func_").map_or(0x8000_0400, |h| u32::from_str_radix(h, 16).unwrap());
        writeln!(out, "    ({vram:#x}, {name}),").unwrap();
    }
    out.push_str("];\n");
    fs::write(PathBuf::from(env::var("OUT_DIR").unwrap()).join("symbols.rs"), out).unwrap();
}
