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

/// System libraries the executable imports that a start does not call: UI Automation (screen readers), Media Foundation
/// (video), OpenGL and Direct3D 11 (other backends, captures), device setup, performance counters, sound devices,
/// property stores, certificates, power settings and MIDI devices.
const DELAY_LOADED: &[&str] = &[
    "uiautomationcore.dll", "mfplat.dll", "mfreadwrite.dll", "opengl32.dll", "d3d11.dll", "setupapi.dll", "pdh.dll",
    "mmdevapi.dll", "propsys.dll", "crypt32.dll", "avrt.dll", "powrprof.dll", "secur32.dll", "winmm.dll",
    // (these four a start does call: here so that they are Windows' own, ../windows_libraries.rs)
    "dxgi.dll", "dwmapi.dll", "uxtheme.dll", "version.dll",
];

/// Windows' newer heap (Windows 10 2004 and later; an earlier one ignores this and keeps the older). Every process of the app, the graphics
/// driver in it included, allocates from the process heap: the older one kept what a start, a video or a page had used once and let go. Signed
/// in and left alone, window and service together: 88 to 83 MB, and 96 to 85 after a video background had played (batch 1237).
/// With the batch's other savings in, it still is 63 instead of 69 to 75 MB. What it costs: a page being scrolled takes 0.58 instead of 0.51 ms a
/// frame (the shapes of each frame are new memory), the start nothing (269 and 270 ms to the first picture).
const SEGMENT_HEAP: &str = r#"  <application xmlns="urn:schemas-microsoft-com:asm.v3">
    <windowsSettings>
      <heapType xmlns="http://schemas.microsoft.com/SMI/2020/WindowsSettings">SegmentHeap</heapType>
    </windowsSettings>
  </application>
</assembly>"#;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=../build_resources.rs");
    // The program and its unit tests (which read it back from their own header). macOS and Linux give 8 MB already.
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        println!("cargo:rustc-link-arg=/STACK:{MAIN_STACK}");
        // Loaded at their first call, not when the process starts (batch 1230 round 2): every process of the app (the
        // service and its window, both on the way to the window's first frame) mapped these system libraries before
        // `main`, and their own dependencies with them, though a start calls none of them.
        for dll in DELAY_LOADED {
            println!("cargo:rustc-link-arg=/DELAYLOAD:{dll}");
        }
        println!("cargo:rustc-link-arg=delayimp.lib");
    }
    #[cfg(windows)]
    let manifest = resources::MANIFEST.replace("</assembly>", SEGMENT_HEAP);
    #[cfg(windows)]
    resources::embed_or_stop(resources::Resources {
        file: "orbiters-desktop.exe",
        description: "Orbiters - N4N0",
        icon: Some("assets/icon.ico"),
        manifest: Some(&manifest),
    });
    #[cfg(target_os = "macos")]
    resources::list_functions();
}
