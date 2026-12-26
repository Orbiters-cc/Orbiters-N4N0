//! Nothing listens beyond loopback unless the run allows it. On Windows, the first time a program binds a socket on a
//! network interface, its firewall asks the person in a window that takes the foreground, over a game in VR; a test
//! program is named by a hash of its build, so every new build asks again. Agents' test runs set
//! `ORBITERS_NO_NETWORK_LISTENING` (`orbiters_core::osc::no_network_listening`), and every place that would bind every
//! interface must check it first.
//!
//! This reads the workspace's sources: an address that means "every interface" (`0.0.0.0`, `[::]`, `UNSPECIFIED`, or a
//! constant holding one) must appear only in a function that asks `no_network_listening()` before it, on an earlier line
//! or earlier on the same one (`if others && !no_network_listening() { UNSPECIFIED }`), or on a line that
//! says why it is no socket (`// network: not a socket (...)`).

use std::path::{Path, PathBuf};

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let mut entries: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            if path.file_name().is_some_and(|n| n != "target") {
                rust_files(&path, out);
            }
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

/// Where a function starts: `fn`, with what may come before it.
fn starts_a_function(line: &str) -> bool {
    let words: Vec<&str> = line.split_whitespace().collect();
    let at = words.iter().position(|w| *w == "fn");
    at.is_some_and(|i| words[..i].iter().all(|w| w.starts_with("pub") || matches!(*w, "async" | "unsafe" | "const" | "extern" | "\"C\"")))
}

/// Where in `code` the first address that means every interface is, or the first constant that holds one.
fn first(code: &str, every: &[&str], names: &[String]) -> Option<usize> {
    let word = |c: char| c.is_alphanumeric() || c == '_';
    let named = names.iter().filter_map(|n| {
        code.match_indices(n.as_str()).map(|(at, _)| at).find(|at| !code[..*at].ends_with(word) && !code[at + n.len()..].starts_with(word))
    });
    every.iter().filter_map(|a| code.find(a)).chain(named).min()
}

#[test]
fn a_check_counts_only_before_the_address() {
    let every = ["UNSPECIFIED"];
    let names = ["ANY".to_string()];
    assert_eq!(first("bind(ANY_ADDR, MANY)", &every, &names), None);
    for (code, checked) in [("if !no_network_listening() { UNSPECIFIED }", true), ("bind(UNSPECIFIED); no_network_listening()", false), ("bind(ANY); no_network_listening()", false)] {
        let at = first(code, &every, &names).unwrap();
        assert_eq!(code[..at].contains("no_network_listening()"), checked, "{code}");
    }
}

#[test]
fn nothing_listens_beyond_loopback_unless_the_run_allows_it() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut files = Vec::new();
    rust_files(&crates, &mut files);
    assert!(files.len() > 100, "the workspace's sources are read: {}", files.len());
    // An address, not any four zeros (a pixel, a buffer): `SocketAddr::from(([0, 0, 0, 0], port))` is how one is written.
    let every = ["\"0.0.0.0", "(([0, 0, 0, 0]", "Ipv4Addr::new(0, 0, 0, 0)", "UNSPECIFIED", "\"[::]", "\"[::]:"];
    let mut wrong = Vec::new();
    for path in &files {
        if path.ends_with("listening.rs") {
            continue;
        }
        let source = std::fs::read_to_string(path).unwrap_or_default();
        let lines: Vec<&str> = source.lines().collect();
        // Constants that hold such an address count as it.
        let names: Vec<String> = lines
            .iter()
            .filter_map(|l| {
                let l = l.trim_start();
                let rest = l.strip_prefix("pub ").unwrap_or(l).strip_prefix("const ")?;
                let (name, value) = rest.split_once(':')?;
                every.iter().any(|a| value.contains(a)).then(|| name.trim().to_string())
            })
            .collect();
        for (i, line) in lines.iter().enumerate() {
            let code = line.split("//").next().unwrap_or_default();
            let is_const = names.iter().any(|n| code.contains(&format!("const {n}:")));
            let Some(hit) = first(code, &every, &names) else { continue };
            if is_const || line.contains("network: not a socket") || code[..hit].contains("no_network_listening()") {
                continue;
            }
            let start = (0..=i).rev().find(|&j| starts_a_function(lines[j])).unwrap_or(0);
            if !lines[start..i].iter().any(|l| l.split("//").next().unwrap_or_default().contains("no_network_listening()")) {
                wrong.push(format!("{}:{}: {}", path.display(), i + 1, line.trim()));
            }
        }
    }
    assert!(wrong.is_empty(), "every interface, with no check of ORBITERS_NO_NETWORK_LISTENING before it:\n{}", wrong.join("\n"));
}

// And no test or example reaches the network, or this computer's own mDNS, on its own: the person's Orbiters hears it there
// and connects to what the test made up. Discovery in one, or a socket on this computer's network address, must be in a
// function that asks `network_asked_for()` (or `no_network_listening()`) first, or on a line that says which option asks for
// it (`// network: asked for (...)`).

/// Which lines of `source` a test or an example runs: all of one in a `tests` or `examples` folder or a `*tests.rs`, else
/// what follows `#[test]` or `#[cfg(test)]` to the end of that item (its closing brace stands as far in as the attribute).
fn test_lines(path: &Path, lines: &[&str]) -> Vec<bool> {
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or_default();
    if name.ends_with("tests.rs") || path.components().any(|c| matches!(c.as_os_str().to_str(), Some("tests" | "examples"))) {
        return vec![true; lines.len()];
    }
    let mut test = vec![false; lines.len()];
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i].trim_start();
        if line.starts_with("#[test]") || line.starts_with("#[tokio::test") || line.starts_with("#[cfg(test)]") {
            let margin = &lines[i][..lines[i].len() - line.len()];
            let end = (i..lines.len())
                .find(|&j| {
                    let rest = lines[j].strip_prefix(margin).unwrap_or("");
                    j > i && (rest.starts_with('}') || (!rest.starts_with([' ', '#', '/', '\t']) && rest.ends_with([';', '}'])))
                })
                .unwrap_or(lines.len() - 1);
            test[i..=end].fill(true);
            i = end;
        }
        i += 1;
    }
    test
}

/// The lines of `source` where a test or an example reaches the network unasked.
fn unasked(path: &Path, source: &str) -> Vec<usize> {
    let lines: Vec<&str> = source.lines().collect();
    let test = test_lines(path, &lines);
    let reaches = ["ServiceDaemon::new", "this_address(None)", "join_multicast", "Bind::Network", "Command::new(\"dns-sd\")", "Command::new(\"avahi"];
    (0..lines.len())
        .filter(|&i| {
            let code = lines[i].split("//").next().unwrap_or_default();
            if !test[i] || !reaches.iter().any(|r| code.contains(r)) || lines[i].contains("network: asked for (") {
                return false;
            }
            let start = (0..=i).rev().find(|&j| starts_a_function(lines[j])).unwrap_or(0);
            !lines[start..i].iter().any(|l| {
                let l = l.split("//").next().unwrap_or_default();
                l.contains("network_asked_for()") || l.contains("no_network_listening()")
            })
        })
        .collect()
}

#[test]
fn no_test_or_example_reaches_the_network_unless_asked() {
    let mut files = Vec::new();
    rust_files(&Path::new(env!("CARGO_MANIFEST_DIR")).join(".."), &mut files);
    let mut wrong = Vec::new();
    for path in files.iter().filter(|p| !p.ends_with("listening.rs")) {
        // The path inside the workspace: a folder above it may be called anything.
        let inside = path.strip_prefix(Path::new(env!("CARGO_MANIFEST_DIR")).join("..")).unwrap_or(path);
        let source = std::fs::read_to_string(path).unwrap_or_default();
        wrong.extend(unasked(inside, &source).into_iter().map(|i| format!("{}:{}: {}", inside.display(), i + 1, source.lines().nth(i).unwrap_or_default().trim())));
    }
    assert!(wrong.is_empty(), "a test or example that reaches the network, with no check of network_asked_for() before it:\n{}", wrong.join("\n"));
}

#[test]
fn a_test_that_announces_is_refused() {
    let app = "fn listen() {\n    let d = ServiceDaemon::new();\n}\n";
    let bad = "#[cfg(test)]\nmod tests {\n    #[test]\n    fn a() {\n        let d = ServiceDaemon::new();\n    }\n}\n";
    let good = bad.replace("        let d", "        if !network_asked_for() { return; }\n        let d");
    let src = Path::new("orbiters-x/src/lib.rs");
    assert_eq!(unasked(src, app), [0usize; 0], "the app's own code asks elsewhere");
    assert_eq!(unasked(src, &format!("{bad}{app}")), [4]);
    assert_eq!(unasked(src, &format!("#[cfg(test)]\nmod tests;\n{app}")), [0usize; 0], "the attribute ends with its item");
    assert_eq!(unasked(src, &good), [0usize; 0]);
    assert_eq!(unasked(Path::new("orbiters-x/examples/a.rs"), app), [1]);
}
