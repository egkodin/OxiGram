//! Exposes typed constants from the same sorted catalog used by string lookup.

#[path = "src/catalog.rs"]
mod catalog;

use std::io::{BufWriter, Write as _};
use std::path::PathBuf;

fn main() -> std::io::Result<()> {
    println!("cargo:rerun-if-changed=data/english.txt");
    println!("cargo:rerun-if-changed=data/english.idx");
    println!("cargo:rerun-if-changed=src/catalog.rs");
    let out = PathBuf::from(std::env::var_os("OUT_DIR").expect("Cargo provides OUT_DIR"));
    let mut keys = BufWriter::new(std::fs::File::create(out.join("keys.rs"))?);
    writeln!(
        keys,
        "/// String keys named as in tdesktop's lang.strings.\n\
         #[allow(non_upper_case_globals, reason = \"tdesktop's key names\")]\n\
         pub mod key {{\n    use crate::Key;"
    )?;
    for (index, row) in catalog::ENTRIES.iter().enumerate() {
        let name = catalog::name(row);
        writeln!(keys, "    pub const {name}: Key = Key({index});")?;
    }
    writeln!(keys, "}}")?;
    keys.flush()
}
