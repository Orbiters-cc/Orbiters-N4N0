//! Its Windows version resource and manifest: the publisher, the product and the release's version every file of
//! Orbiters - N4N0 carries (`../build_resources.rs`).

#[path = "../build_resources.rs"]
mod resources;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=../build_resources.rs");
    #[cfg(windows)]
    resources::windows_own(&["dxgi.dll", "opengl32.dll", "pdh.dll", "powrprof.dll"]);
    #[cfg(windows)]
    resources::embed_or_stop(resources::Resources {
        file: "orbiters-reconstruct.exe",
        description: "Orbiters - N4N0 reconstruction worker", // i18n: not shown (the file properties the build writes into the program)
        icon: Some("../orbiters-desktop/assets/icon.ico"),
        manifest: Some(resources::MANIFEST),
    });
    #[cfg(target_os = "macos")]
    resources::list_functions();
}
