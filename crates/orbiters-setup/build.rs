//! The setup's icon, version resource and manifest (`../build_resources.rs`: what every file of Orbiters - N4N0 says of
//! itself). One program for both: the uninstaller left in the install folder (`orbiters-setup.exe`), and, with the
//! programs it installs appended after it as Windows installers carry them (`cargo xtask dist`, `payload.rs`), the setup
//! people download.

#[path = "../build_resources.rs"]
mod resources;

/// Runs as the person who started it: Windows would otherwise ask for administrator rights for a program whose name
/// says "setup" (its installer detection), and a per-user install needs none. Per-monitor DPI, Windows 10 and 11.
#[cfg(windows)]
const MANIFEST: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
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
  <application xmlns="urn:schemas-microsoft-com:asm.v3">
    <windowsSettings>
      <dpiAware xmlns="http://schemas.microsoft.com/SMI/2005/WindowsSettings">true/pm</dpiAware>
      <dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2</dpiAwareness>
    </windowsSettings>
  </application>
  <dependency>
    <dependentAssembly>
      <assemblyIdentity type="win32" name="Microsoft.Windows.Common-Controls" version="6.0.0.0" processorArchitecture="*" publicKeyToken="6595b64144ccf1df" language="*"/>
    </dependentAssembly>
  </dependency>
</assembly>
"#;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=../build_resources.rs");
    // Windows' libraries come from Windows' folder alone: one of the same name beside this program (a game's `dxgi.dll` in the downloads) would be
    // loaded in its place, before a line of ours runs. What is loaded later: `system::windows_libraries_first`.
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        println!("cargo:rustc-link-arg-bins=/DEPENDENTLOADFLAG:0x800");
    }
    // A release without its manifest would ask for administrator rights: not one to ship.
    #[cfg(windows)]
    resources::embed_or_stop(resources::Resources {
        file: "orbiters-setup.exe",
        description: "Orbiters - N4N0 setup", // i18n: not shown (the file properties the build writes into the program)
        icon: Some("../orbiters-desktop/assets/icon.ico"),
        manifest: Some(MANIFEST),
    });
}
