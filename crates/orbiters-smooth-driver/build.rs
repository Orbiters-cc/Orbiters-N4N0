//! Its Windows version resource: the publisher, the product and the release's version every file of
//! Orbiters - N4N0 carries (`../build_resources.rs`).

#[path = "../build_resources.rs"]
mod resources;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=../build_resources.rs");
    #[cfg(windows)]
    resources::embed_or_stop(resources::Resources {
        file: "driver_orbiters_smooth.dll",
        description: "Orbiters - N4N0 SteamVR tracking smoothing driver", // i18n: not shown (the file properties the build writes into the program)
        icon: None,
        // A library: no manifest.
        manifest: None,
    });
}
