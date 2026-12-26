//! The worker finds its shared libraries beside itself on macOS: in the target folder and in the app's bundle alike.
//! The prebuilt libraries are named through `@rpath`, and nothing else gives the program one. (On Windows the system
//! looks beside the program by itself.) On Windows: its version resource and manifest (`../build_resources.rs`).

#[path = "../build_resources.rs"]
mod resources;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=../build_resources.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        println!("cargo:rustc-link-arg-bins=-Wl,-rpath,@loader_path");
    }
    #[cfg(windows)]
    resources::embed_or_stop(resources::Resources {
        file: "orbiters-voice.exe",
        description: "Orbiters - N4N0 voice worker", // i18n: not shown (the file properties the build writes into the program)
        icon: Some("../orbiters-desktop/assets/icon.ico"),
        manifest: Some(resources::MANIFEST),
    });
    #[cfg(target_os = "macos")]
    resources::list_functions();
}
