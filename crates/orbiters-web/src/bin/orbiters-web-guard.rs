#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(not(windows))]
fn main() {}

#[cfg(windows)]
fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let rest = if args.first().map(String::as_str) == Some(orbiters_web::GUARD_ARG) {
        &args[1..]
    } else {
        &args[..]
    };
    orbiters_web::run_guard(rest)
}
