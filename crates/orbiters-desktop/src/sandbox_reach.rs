//! Nothing a sandbox runs reaches the person's own account (incident 2026-12-04: a sandboxed service ran the person's
//! ready update, a real setup, which re-pointed the person's installed-apps entry and shortcuts).
//!
//! A `--sandbox` process (`harness::enter_account_sandbox`), and a test of the setup programs, stand in for the whole
//! account through three doors, and these tests keep every per-user location behind one of them:
//! - the folders: only `orbiters-home` asks the system where the account's folders are (`dirs`, the known-folder calls),
//!   and it answers with the sandbox's stand-ins;
//! - the environment: every folder variable the workspace reads by name is pointed at a stand-in;
//! - the registry: `HKEY_CURRENT_USER` is a private hive (`orbiters_update::enter_registry_sandbox`); the computer's
//!   (`HKEY_LOCAL_MACHINE`) is only ever read.
//!
//! What the sandboxed service also never does (its own gates, `children::sandboxed_service`): update itself
//! (controller/update.rs), start with SteamVR or Windows, the FPS booster, keyboard hooks, listening on the network; and its
//! single instance is named after its sandbox (single.rs).

use std::path::{Path, PathBuf};

/// Every Rust source and manifest of the workspace's crates (xtask, a developer's tool that never ships, aside).
fn workspace_files() -> Vec<(String, String)> {
    fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            let path = e.path();
            if path.is_dir() {
                if !matches!(path.file_name().and_then(|n| n.to_str()), Some("target" | "node_modules" | ".git")) {
                    walk(&path, out);
                }
            } else if path.extension().is_some_and(|x| x == "rs") || path.file_name().is_some_and(|n| n == "Cargo.toml") {
                out.push(path);
            }
        }
    }
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().to_path_buf();
    let mut paths = Vec::new();
    walk(&crates, &mut paths);
    let mut files: Vec<(String, String)> = paths
        .into_iter()
        .map(|p| (p.strip_prefix(&crates).unwrap().to_string_lossy().replace('\\', "/"), std::fs::read_to_string(&p).unwrap_or_default()))
        .collect();
    // (This file names what it looks for.)
    files.retain(|(name, _)| name != "orbiters-desktop/src/sandbox_reach.rs");
    files.sort();
    assert!(files.len() > 300, "the workspace's sources are read: {}", files.len());
    files
}

/// Whether `line` holds `word` as a path's first segment (`dirs::x`, not `orbiters_home::x`'s inner name).
fn names(line: &str, word: &str) -> bool {
    line.match_indices(word).any(|(i, _)| i == 0 || !line[..i].ends_with(|c: char| c.is_alphanumeric() || c == '_'))
}

#[test]
fn only_orbiters_home_asks_where_the_accounts_folders_are() {
    let mut wrong = Vec::new();
    for (name, text) in workspace_files() {
        if name.starts_with("orbiters-home/") {
            continue;
        }
        for (n, line) in text.lines().enumerate() {
            let code = line.split("//").next().unwrap_or("");
            let manifest = name.ends_with("Cargo.toml");
            if (manifest && code.trim_start().starts_with("dirs")) || (!manifest && names(code, "dirs::")) {
                wrong.push(format!("{name}:{}: {}", n + 1, line.trim()));
            }
            // The known-folder calls: only LocalLow's and the setup's Start menu and desktop, each asking for the sandbox's
            // stand-in first (below).
            const KNOWN_FOLDERS: [&str; 2] = ["orbiters-core/src/paths.rs", "orbiters-setup/src/system.rs"];
            if !manifest && (code.contains("SHGetKnownFolderPath") || code.contains("SHGetFolderPath")) && !KNOWN_FOLDERS.contains(&name.as_str()) {
                wrong.push(format!("{name}:{}: {}", n + 1, line.trim()));
            }
        }
    }
    assert!(wrong.is_empty(), "an account folder asked for without orbiters_home (a sandbox would not reach it):\n{}", wrong.join("\n"));
    let paths = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../orbiters-core/src/paths.rs")).unwrap();
    let local_low = &paths[paths.find("fn local_low()").unwrap()..];
    assert!(local_low[..local_low.find("SHGetKnownFolderPath").unwrap()].contains("orbiters_home::local_low_stand_in()"), "LocalLow asks for the sandbox's stand-in before Windows");
    let system = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../orbiters-setup/src/system.rs")).unwrap();
    let lines: Vec<&str> = system.lines().collect();
    let mut calls = 0;
    for (n, line) in lines.iter().enumerate() {
        if line.contains("known_folder(&") && !line.contains("fn known_folder") {
            calls += 1;
            assert!(lines[n.saturating_sub(4)..n].iter().any(|l| l.contains("setup_sandbox()")), "orbiters-setup/src/system.rs:{}: the sandbox's stand-in is asked for first", n + 1);
        }
    }
    assert!(calls >= 2, "the setup's Start menu and desktop are read: {calls}");
}

#[test]
fn every_folder_variable_read_by_name_has_a_stand_in() {
    // The environment's folder variables of Windows, the Mac and Linux.
    const FOLDERS: &[&str] = &[
        "USERPROFILE", "HOME", "HOMEDRIVE", "HOMEPATH", "APPDATA", "LOCALAPPDATA", "TEMP", "TMP", "TMPDIR", "PUBLIC", "ALLUSERSPROFILE",
        "OneDrive", "XDG_CONFIG_HOME", "XDG_DATA_HOME", "XDG_CACHE_HOME", "XDG_STATE_HOME", "XDG_RUNTIME_DIR", "XDG_PICTURES_DIR", "XDG_DOCUMENTS_DIR",
    ];
    let stand_ins: Vec<&str> = orbiters_home::environment_stand_ins(Path::new("S")).into_iter().map(|(name, _)| name).collect();
    // Read by name, but never to place anything of the person's: (variable, file, why).
    const NOT_A_PLACE: &[(&str, &str, &str)] = &[
        ("XDG_RUNTIME_DIR", "", "Linux's per-session sockets (PipeWire, the display): the session's, nothing is kept there"),
        ("TMPDIR", "", "the Mac's temporary folder: scratch files only, as Windows' TEMP"),
        ("OneDrive", "orbiters-core/src/paths.rs", "whether a folder is one OneDrive keeps: a check, nothing is placed there"),
    ];
    let mut wrong = Vec::new();
    for (name, text) in workspace_files() {
        if name.starts_with("orbiters-home/") || name.ends_with("Cargo.toml") {
            continue;
        }
        for (n, line) in text.lines().enumerate() {
            let code = line.split("//").next().unwrap_or("");
            for var in FOLDERS {
                if code.contains(&format!("\"{var}\"")) && !stand_ins.contains(var) && !NOT_A_PLACE.iter().any(|(v, f, _)| v == var && (f.is_empty() || *f == name)) {
                    wrong.push(format!("{name}:{}: {var}", n + 1));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "a folder variable read by name that a sandbox does not point elsewhere (orbiters_home::environment_stand_ins):\n{}", wrong.join("\n"));
}

#[test]
fn the_computers_registry_is_only_read() {
    const WRITES: &[&str] = &["RegSetValue", "RegCreateKey", "RegDeleteKey", "RegDeleteValue", "RegDeleteTree", "create_subkey", "set_value", "delete_subkey", "delete_value", "KEY_WRITE", "KEY_SET_VALUE", "KEY_ALL_ACCESS"];
    let mut wrong = Vec::new();
    for (name, text) in workspace_files() {
        if name.ends_with("Cargo.toml") || !text.contains("HKEY_LOCAL_MACHINE") {
            continue;
        }
        for (n, line) in text.lines().enumerate() {
            let code = line.split("//").next().unwrap_or("");
            if WRITES.iter().any(|w| code.contains(w)) {
                wrong.push(format!("{name}:{}: {}", n + 1, line.trim()));
            }
        }
    }
    assert!(wrong.is_empty(), "a file that opens HKEY_LOCAL_MACHINE also writes the registry (a sandbox only replaces HKEY_CURRENT_USER):\n{}", wrong.join("\n"));
}

#[test]
fn a_sandbox_enters_the_whole_account_before_anything_runs() {
    let harness = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("src/harness.rs")).unwrap();
    let at = harness.find("if let Some(at) = args.iter().position(|a| a == \"--sandbox\")").unwrap();
    let body = &harness[at..at + harness[at..].find("return Ok(None);").unwrap()];
    let entered = body.find("enter_account_sandbox(").expect("--sandbox enters the account sandbox");
    assert!(entered < body.find("link_smoke::sandbox(").unwrap(), "the account first, then the app's own folders");
    let setup = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../orbiters-setup/src/main.rs")).unwrap();
    let main = &setup[setup.find("fn main()").unwrap()..];
    assert!(main.find("system::enter_sandbox()").unwrap() < main.find("Args::parse").unwrap_or(usize::MAX), "the setup enters its sandbox first");
}

/// The real thing, in this very process's children: a program started with the account sandbox finds every folder and
/// the registry inside it. (The environment and orbiters_home, not the hive: a test process cannot give its own registry
/// back.)
#[test]
fn a_sandboxed_child_sees_only_stand_ins() {
    let root = std::env::temp_dir().join(format!("orbiters-sandbox-reach-{}", std::process::id()));
    let account = root.join("account");
    let mut command = std::process::Command::new(if cfg!(windows) { "cmd" } else { "sh" });
    if cfg!(windows) {
        command.args(["/C", "echo %USERPROFILE%^|%APPDATA%^|%LOCALAPPDATA%^|%TEMP%"]);
    } else {
        command.args(["-c", "echo $HOME\\|$XDG_CONFIG_HOME\\|$XDG_CACHE_HOME\\|$TMPDIR"]);
    }
    command.env(orbiters_home::SANDBOX_VARIABLE, &account);
    for (name, folder) in orbiters_home::environment_stand_ins(&account) {
        command.env(name, folder);
    }
    let out = String::from_utf8(command.output().unwrap().stdout).unwrap();
    let seen: Vec<&str> = out.trim().split('|').filter(|s| !s.is_empty()).collect();
    assert!(seen.len() >= 3, "{out}");
    for folder in seen {
        assert!(Path::new(folder.trim()).starts_with(&account), "{folder} is outside the sandbox {}", account.display());
    }
    let _ = std::fs::remove_dir_all(&root);
}
