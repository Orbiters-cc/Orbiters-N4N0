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
        println!("cargo:rerun-if-changed=src/mac");
    }
}
