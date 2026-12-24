//! `cargo xtask extract`: the game's data out of baserom.z64 into assets/ (gitignored: everything there is ROM-derived), as
//! the program does by itself when it is started without that folder (`assets::folder`).

use std::fs;
use std::path::Path;

use crate::Result;

pub fn run(root: &Path, rom: &Path) -> Result<()> {
    // Never write ROM-derived files anywhere git would pick them up.
    let ignore = fs::read_to_string(root.join(".gitignore"))?;
    if !ignore.lines().any(|l| l.trim() == "/assets/") {
        return Err("/assets/ is not in .gitignore; refusing to write ROM-derived files".into());
    }
    let to = root.join("assets");
    assets::folder::extract(&fs::read(rom)?, &to)?;
    println!("{}: complete, and gives the same data again", to.display());
    Ok(())
}
