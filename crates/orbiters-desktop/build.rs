//! The executable's icon (Explorer, taskbar pins), its version resource and manifest: the publisher, the product and the
//! release's version every file of Orbiters - N4N0 carries (`../build_resources.rs`). The version is the release's
//! (`.cargo/config.toml` [env], from `cargo xtask bump`), not the crate's: `dist` checks it.

#[path = "../build_resources.rs"]
mod resources;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=../build_resources.rs");
    #[cfg(windows)]
    resources::embed_or_stop(resources::Resources {
        file: "orbiters-desktop.exe",
        description: "Orbiters - N4N0",
        icon: Some("assets/icon.ico"),
        manifest: Some(resources::MANIFEST),
    });
}
