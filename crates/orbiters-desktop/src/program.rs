//! The program `orbiters-desktop`: all of it is the library beside it (main.rs), as Cargo.toml says.

// No console window in release builds on Windows.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(all(windows, target_env = "msvc", not(test)))]
#[path = "../../windows_libraries.rs"]
mod windows_libraries;

#[cfg(not(test))]
fn main() -> anyhow::Result<()> {
    orbiters_desktop::main()
}

/// `cargo test --bin orbiters-desktop`, as the tests were once asked for: said and failed, whatever test was named. (`harness = false`: the
/// usual test program would find none and pass.)
#[cfg(test)]
fn main() {
    eprintln!("error: the app's tests are its library's: cargo test -p orbiters-desktop --lib"); // i18n: not shown (a developer's command line)
    std::process::exit(1);
}
