// The C compiler, archiver and linker of a Linux build made on another system: `zig cc`, which brings its own glibc, told
// which system it is for and rid of what only GCC's driver takes. Compiled once by cross.sh under three names (`cc`, `cxx`,
// `ar`); $N4N0_ZIG is zig, $N4N0_ZIG_TARGET what it builds for.
use std::{env, fs, path::Path, process::{exit, Command}};

/// One argument as zig takes it, or none. (cc names Rust's triple, which zig does not know; Rust unwinds with GCC's library, zig with LLVM's.)
fn arg(a: &str) -> Option<String> {
    match a {
        "-lgcc_s" => Some("-lunwind".into()),
        "-lgcc" | "-lgcc_eh" | "-Wl,--fix-cortex-a53-843419" | "-Wl,--no-undefined-version" => None,
        _ if a.starts_with("--target=") => None,
        _ => Some(a.into()),
    }
}

/// A file of arguments (a long command line on Windows), rewritten beside itself.
fn file(path: &str) -> std::io::Result<String> {
    let text: Vec<String> = fs::read_to_string(path)?.lines().filter(|l| arg(l.trim().trim_matches('"')).is_some()).map(|l| if l.trim().trim_matches('"') == "-lgcc_s" { "-lunwind".into() } else { l.into() }).collect();
    let to = format!("{path}.zig");
    fs::write(&to, text.join("\n"))?;
    Ok(format!("@{to}"))
}

fn main() {
    let name = env::args().next().map(|a| Path::new(&a).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()).unwrap_or_default();
    let mut cmd = Command::new(env::var("N4N0_ZIG").expect("N4N0_ZIG"));
    if name == "ar" {
        cmd.arg("ar").args(env::args().skip(1));
    } else {
        cmd.args([if name == "cxx" { "c++" } else { "cc" }, "-target", &env::var("N4N0_ZIG_TARGET").expect("N4N0_ZIG_TARGET")]);
        for a in env::args().skip(1) {
            match a.strip_prefix('@') {
                Some(f) => { cmd.arg(file(f).expect("the file of arguments")); }
                None => { cmd.args(arg(&a)); }
            }
        }
    }
    exit(cmd.status().expect("zig").code().unwrap_or(1));
}
