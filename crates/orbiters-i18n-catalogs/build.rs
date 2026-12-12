//! Embeds every `../orbiters-i18n/catalog/<area>/<language>.json`: an area is added by adding its folder, so areas
//! translated side by side never edit the same file, this one included. Keeping this build script in a zero-dependency
//! leaf crate means editing a translation JSON recompiles only this crate and the final binaries, not the shared
//! libraries above `orbiters-i18n`.

use std::path::Path;

fn main() {
    let manifest = std::env::var("CARGO_MANIFEST_DIR").unwrap();
    let root = Path::new(&manifest).join("..").join("orbiters-i18n").join("catalog");
    // Emit relative rerun-if-changed paths so Cargo and worktree-sharing caches can track catalog files portably.
    let rel_root = Path::new("..").join("orbiters-i18n").join("catalog");
    println!("cargo:rerun-if-changed={}", rel_root.display());
    let mut areas: Vec<_> = std::fs::read_dir(&root).unwrap().flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
    areas.sort();
    let mut out = String::from("&[\n");
    for area in areas {
        let name = area.file_name().unwrap().to_string_lossy();
        let rel_area = rel_root.join(name.as_ref());
        println!("cargo:rerun-if-changed={}", rel_area.display());
        for language in ["ja", "fr", "es", "pt-BR"] {
            let file = area.join(format!("{language}.json"));
            if file.is_file() {
                let rel_file = rel_area.join(format!("{language}.json"));
                println!("cargo:rerun-if-changed={}", rel_file.display());
                out.push_str(&format!("    ({name:?}, {language:?}, include_str!({:?})),\n", file.display().to_string()));
            }
        }
    }
    out.push_str("]\n");
    let to = Path::new(&std::env::var("OUT_DIR").unwrap()).join("catalogs.rs");
    std::fs::write(to, out).unwrap();
}
