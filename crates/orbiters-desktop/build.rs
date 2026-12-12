//! The executable's icon (Explorer, taskbar pins), its version resource and manifest: the publisher, the product and the
//! release's version every file of Orbiters - N4N0 carries (`../build_resources.rs`). The version is the release's
//! (`.cargo/config.toml` [env], from `cargo xtask bump`), not the crate's: `dist` checks it.

#[path = "../build_resources.rs"]
mod resources;

/// The main thread's stack every process of the app gets on Windows, reserved (not committed: memory is used as it grows).
/// Each process (the service, the window, the SteamVR overlay) runs its loop on its main thread, whose stack Windows takes
/// from the executable's header: 1 MB unless the linker is told. A debug build's overlay outgrew that a few seconds after
/// SteamVR connected (2026-12-12, the VR sandbox: "thread 'main' has overflowed its stack", exit 0xC00000FD, no panel ever
/// shown): unoptimized, `overlay::session` alone reserves 684 KB, `OrbitVr::new` 195 KB and the page painter's closure
/// 245 KB. Optimized frames are a few KB (the largest of a release build, 69 KB). Checked by `main_stack_is_reserved`.
const MAIN_STACK: u32 = 8 << 20;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=../build_resources.rs");
    // The program and its unit tests (which read it back from their own header). macOS and Linux give 8 MB already.
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        println!("cargo:rustc-link-arg=/STACK:{MAIN_STACK}");
    }
    #[cfg(windows)]
    resources::embed_or_stop(resources::Resources {
        file: "orbiters-desktop.exe",
        description: "Orbiters - N4N0",
        icon: Some("assets/icon.ico"),
        manifest: Some(resources::MANIFEST),
    });
}
