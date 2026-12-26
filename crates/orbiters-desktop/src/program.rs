//! The program `orbiters-desktop`: all of it is the library beside it (main.rs), as Cargo.toml says.

// No console window in release builds on Windows.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(test)]
compile_error!("the app's tests are its library's: cargo test -p orbiters-desktop --lib"); // i18n: not shown (a compiler's message)

fn main() -> anyhow::Result<()> {
    orbiters_desktop::main()
}
