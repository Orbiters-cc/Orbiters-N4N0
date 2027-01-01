//! What every Windows program and library of Orbiters - N4N0 says about itself (batch 1203, "trust"): one version resource
//! for all of them (publisher, product, a description, copyright, its file name and the release's version, the same for
//! every file of a release) and, for programs, a manifest that asks for no administrator rights. Antivirus engines and
//! Windows' own file properties read these; a program without them, or with a version that is not the release's, looks
//! like nothing anyone published. Included by each crate's `build.rs` (`#[path = "../build_resources.rs"] mod
//! resources;`), and by `xtask`, whose `dist` refuses a release where a shipped file lacks any of it.
#![allow(dead_code)]

/// The publisher every file names.
pub const COMPANY: &str = "Orbiters";
/// The product every file belongs to.
pub const PRODUCT: &str = "Orbiters - N4N0";
/// Its copyright line, as the licence has it.
pub const COPYRIGHT: &str = "Copyright (c) 2026 Enzo DUTRA / blackorbit";

/// A program's manifest: runs as the person who started it (no administrator rights asked), on Windows 10 and 11.
pub const MANIFEST: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <trustInfo xmlns="urn:schemas-microsoft-com:asm.v3">
    <security>
      <requestedPrivileges>
        <requestedExecutionLevel level="asInvoker" uiAccess="false"/>
      </requestedPrivileges>
    </security>
  </trustInfo>
  <compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1">
    <application>
      <supportedOS Id="{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}"/>
    </application>
  </compatibility>
</assembly>
"#;

/// The four numbers of a release's version for the resource's fixed part: `0.3.13-dev.65` is 0.3.13.65, `0.3.13` is 0.3.13.0.
pub fn numbers(version: &str) -> [u16; 4] {
    let (release, pre) = version.split_once('-').unwrap_or((version, ""));
    let mut n = [0u16; 4];
    for (i, part) in release.split('.').take(3).enumerate() {
        n[i] = part.parse().unwrap_or(0);
    }
    n[3] = pre.rsplit('.').next().and_then(|p| p.parse().ok()).unwrap_or(0);
    n
}

/// The version as Windows' resource packs it (four 16-bit numbers, the first highest).
pub fn packed(version: &str) -> u64 {
    let n = numbers(version);
    (n[0] as u64) << 48 | (n[1] as u64) << 32 | (n[2] as u64) << 16 | n[3] as u64
}

/// The text fields of a file's version resource: `file` its name as shipped, `description` what it is.
pub fn fields(file: &str, description: &str, version: &str) -> Vec<(&'static str, String)> {
    vec![
        ("CompanyName", COMPANY.to_string()),
        ("ProductName", PRODUCT.to_string()),
        ("FileDescription", description.to_string()),
        ("LegalCopyright", COPYRIGHT.to_string()),
        ("OriginalFilename", file.to_string()),
        ("InternalName", file.rsplit_once('.').map_or(file, |(stem, _)| stem).to_string()),
        ("ProductVersion", version.to_string()),
        ("FileVersion", version.to_string()),
    ]
}

/// What a build script embeds.
#[allow(dead_code)]
pub struct Resources<'a> {
    /// The file's name as shipped (`orbiters-capture.exe`).
    pub file: &'a str,
    pub description: &'a str,
    /// An `.ico` next to the build script.
    pub icon: Option<&'a str>,
    /// A program's manifest; a library has none.
    pub manifest: Option<&'a str>,
}

/// Embeds `r` into the file this build script's crate makes, for a Windows target (nothing for another: a Mac's and
/// Linux's programs carry none of this). The version is the release's (`ORBITERS_VERSION`, `.cargo/config.toml`).
#[cfg(windows)]
#[allow(dead_code)]
pub fn embed(r: Resources<'_>) -> Result<(), String> {
    println!("cargo:rerun-if-env-changed=ORBITERS_VERSION");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return Ok(());
    }
    let version = std::env::var("ORBITERS_VERSION").map_err(|_| "ORBITERS_VERSION is not set (.cargo/config.toml)".to_string())?;
    let mut res = winresource::WindowsResource::new();
    for (key, value) in fields(r.file, r.description, &version) {
        res.set(key, &value);
    }
    res.set_version_info(winresource::VersionInfo::PRODUCTVERSION, packed(&version));
    res.set_version_info(winresource::VersionInfo::FILEVERSION, packed(&version));
    if let Some(icon) = r.icon {
        res.set_icon(icon);
    }
    if let Some(manifest) = r.manifest {
        res.set_manifest(manifest);
    }
    res.compile().map_err(|e| e.to_string())
}

/// These libraries of Windows are loaded at their first use, and then from Windows' own folder: the program includes `windows_libraries.rs`.
#[cfg(windows)]
#[allow(dead_code)]
pub fn windows_own(libraries: &[&str]) {
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        for library in libraries {
            println!("cargo:rustc-link-arg-bins=/DELAYLOAD:{library}");
        }
        println!("cargo:rustc-link-arg-bins=delayimp.lib");
    }
}

/// Has the linker write where each function of the file is (`<crate>.map`, beside it), when a release's build asks: what a crash
/// report's address is read with (`xtask`'s symbols.rs). The file itself is the same with it and without.
#[cfg(windows)]
#[allow(dead_code)]
fn list_functions(program: bool) {
    println!("cargo:rerun-if-env-changed=ORBITERS_LINK_MAP");
    if std::env::var("ORBITERS_LINK_MAP").as_deref() == Ok("1") && std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        println!("cargo:rustc-link-arg-{}=/MAP", if program { "bins" } else { "cdylib" });
    }
}

/// `list_functions` for a Mac's program: the same place, the same use. (Its linker writes the list only where it is told to.)
#[cfg(target_os = "macos")]
pub fn list_functions() {
    println!("cargo:rerun-if-env-changed=ORBITERS_LINK_MAP");
    if std::env::var("ORBITERS_LINK_MAP").as_deref() != Ok("1") || std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("macos") {
        return;
    }
    // `release/build/<crate>-<hash>/out`, the lists in `release/deps`.
    let Some(out) = std::env::var_os("OUT_DIR") else { return };
    if let (Some(release), Ok(name)) = (std::path::Path::new(&out).ancestors().nth(3), std::env::var("CARGO_PKG_NAME")) {
        println!("cargo:rustc-link-arg-bins=-Wl,-map,{}", release.join("deps").join(format!("{}.map", name.replace('-', "_"))).display());
    }
}

/// `embed`, where a release must not go without it: a failure stops a release build and is a warning in any other.
#[cfg(windows)]
#[allow(dead_code)]
pub fn embed_or_stop(r: Resources<'_>) {
    list_functions(r.manifest.is_some());
    if let Err(e) = embed(r) {
        if std::env::var("PROFILE").as_deref() == Ok("release") {
            panic!("could not embed the version resource: {e}");
        }
        println!("cargo:warning=could not embed the version resource: {e}");
    }
}
