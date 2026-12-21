fn main() {
    #[cfg(target_os = "macos")]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        cc::Build::new()
            .flag("-fobjc-arc")
            .flag("-fblocks")
            .flag("-Wno-deprecated-declarations")
            .files(["src/mac/writer.m", "src/mac/window.m", "src/mac/stream.m"])
            .compile("orbiters_video_mac");
        for framework in ["AVFoundation", "Accelerate", "CoreMedia", "CoreVideo", "CoreGraphics", "Foundation", "ScreenCaptureKit", "VideoToolbox"] {
            println!("cargo:rustc-link-lib=framework={framework}");
        }
        // `@available` in the Objective-C files calls `__isPlatformVersionAtLeast`, which lives in clang's runtime and not in
        // libSystem: a build for an older macOS than the builder's (the release's deployment target) keeps the call, and
        // rustc links no compiler runtime of clang's by itself.
        if let Ok(out) = std::process::Command::new("clang").arg("--print-file-name=libclang_rt.osx.a").output() {
            let file = std::path::PathBuf::from(String::from_utf8_lossy(&out.stdout).trim());
            if let (true, Some(dir)) = (file.is_file(), file.parent()) {
                println!("cargo:rustc-link-search=native={}", dir.display());
                println!("cargo:rustc-link-lib=static=clang_rt.osx");
            }
        }
        println!("cargo:rerun-if-changed=src/mac");
    }
}
