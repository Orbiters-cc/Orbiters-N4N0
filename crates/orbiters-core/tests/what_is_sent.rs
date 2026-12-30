//! Every request to Orbiters is on the list beside the README (`docs/what-is-sent.txt`), with the row of the README's table that says what it
//! sends, when, and how long it is kept. A user found one that nothing mentioned (batch 1296, 2026-12-30): this fails at the next one.
//!
//! It reads the workspace's sources, without their tests:
//! - a path written at the call, `api.url("captures/requests")` or `api.url(&format!("captures/{id}"))`;
//! - a text that begins as one of Orbiters' paths (`n4n0/…`, with a first part the list knows), wherever it is written;
//! - a call whose path is made elsewhere, `api.url(path)`: the list names the file and what stands in the brackets.
//!
//! - in a file with such a call, every text that looks like a path, whatever it begins with: a new kind of request is made there first.
//!
//! What it cannot see: a path under a first part no request had before, written in one file and handed to a call of the third kind in
//! another; and the private VRChat bridge add-on, which is not in this repository.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

const LIST: &str = "docs/what-is-sent.txt";

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().nth(2).unwrap().to_path_buf()
}

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for path in entries.flatten().map(|e| e.path()) {
        let name = path.file_name().unwrap_or_default().to_string_lossy().to_string();
        if path.is_dir() {
            if !["target", "catalog", "tests", "examples", "benches", "fixtures", "screenshot"].contains(&name.as_str()) {
                rust_files(&path, out);
            }
        } else if name.ends_with(".rs") && !name.contains("test") && name != "screenshot.rs" && name != "build.rs" {
            out.push(path);
        }
    }
}

/// The code of a file: up to its tests at the end, without the lines that are comments.
fn code(text: &str) -> String {
    let mut out = String::new();
    let lines: Vec<&str> = text.lines().collect();
    for (i, line) in lines.iter().enumerate() {
        let t = line.trim();
        if t.starts_with("#[cfg(")
            && t.contains("test")
            && !line.starts_with(' ')
            && lines[i + 1..].iter().find(|l| !l.trim().starts_with("#[")).is_some_and(|l| l.contains("mod ") && l.trim_end().ends_with('{'))
        {
            break;
        }
        if !t.starts_with("//") {
            out.push_str(line);
            out.push('\n');
        }
    }
    out
}

/// The text in quotes at the start of `s`, after `&` and `format!(`, when it starts so.
fn quoted(s: &str) -> Option<&str> {
    let s = s.trim_start().trim_start_matches('&').trim_start();
    let s = s.strip_prefix("format!(").map_or(s, str::trim_start);
    let s = s.strip_prefix('"')?;
    Some(&s[..s.find('"')?])
}

/// Whether `first`/`rest` reads as a path of Orbiters' API: small letters, figures and hyphens, and no file's or media type's name.
fn like_a_path(first: &str, rest: &str) -> bool {
    first.starts_with(|c: char| c.is_ascii_lowercase())
        && first.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        && !["application", "image", "text", "audio", "video"].contains(&first)
        && rest.chars().all(|c| c.is_ascii_alphanumeric() || "{}_-/?=&.:".contains(c))
}

/// What stands in the brackets that open before `s`.
fn inside(s: &str) -> String {
    let mut deep = 0;
    let end = s.find(|c| {
        deep += i32::from(c == '(') - i32::from(c == ')');
        deep < 0
    });
    s[..end.unwrap_or(s.len())].split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Every request the sources make: each path, and each `file: what stands in the brackets`, with where it is.
fn requests(firsts: &BTreeSet<String>) -> BTreeMap<String, BTreeSet<String>> {
    let root = root();
    let mut files = Vec::new();
    rust_files(&root.join("crates"), &mut files);
    assert!(files.len() > 300, "the sources were not found");
    let mut found: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for file in files {
        let Ok(text) = std::fs::read_to_string(&file) else { continue };
        let text = code(&text);
        let name = file.strip_prefix(root.join("crates")).unwrap().to_string_lossy().replace('\\', "/");
        let mut made_elsewhere = false;
        for (at, _) in text.match_indices(".url(") {
            let rest = &text[at + 5..];
            match quoted(rest) {
                // The server's own address, to tell two servers apart.
                Some("") => {}
                Some(path) => _ = found.entry(path.to_string()).or_default().insert(name.clone()),
                None => {
                    let what = inside(rest);
                    // `git2`'s and `vrc-get`'s `url()` take nothing.
                    if !what.is_empty() {
                        made_elsewhere = true;
                        found.entry(format!("{name}: {what}")).or_default().insert(name.clone());
                    }
                }
            }
        }
        for piece in text.split('"').skip(1) {
            let Some((first, rest)) = piece.split_once(['/', '?']) else { continue };
            if (firsts.contains(first) || made_elsewhere && like_a_path(first, rest)) && !rest.is_empty() && !piece.contains(char::is_whitespace) {
                found.entry(piece.to_string()).or_default().insert(name.clone());
            }
        }
    }
    found
}

/// The list: each request and its row in the README.
fn list() -> BTreeMap<String, String> {
    let text = std::fs::read_to_string(root().join(LIST)).unwrap();
    let mut out = BTreeMap::new();
    for line in text.lines().filter(|l| !l.trim().is_empty() && !l.starts_with('#')) {
        let (request, row) = line.rsplit_once(" | ").unwrap_or_else(|| panic!("{LIST}: no row in {line:?}"));
        assert!(out.insert(request.trim().to_string(), row.trim().to_string()).is_none(), "{LIST}: {request:?} twice");
    }
    out
}

#[test]
fn every_request_to_orbiters_is_on_the_list_beside_the_readme() {
    let list = list();
    let firsts: BTreeSet<String> = list
        .keys()
        .filter(|r| !r.contains(".rs: "))
        .filter_map(|r| r.split(['/', '?']).next())
        .filter(|f| !f.is_empty() && !f.starts_with('{'))
        .map(Into::into)
        .collect();
    let found = requests(&firsts);
    let missing: Vec<String> = found
        .iter()
        .filter(|(r, _)| !list.contains_key(*r))
        .map(|(r, files)| format!("{r} | ?      ({})", files.iter().cloned().collect::<Vec<_>>().join(", ")))
        .collect();
    assert!(
        missing.is_empty(),
        "requests to Orbiters that are not in {LIST}. Say in the README's table (Privacy and network use) what each sends, when, how it is turned off and how long it is kept, and add it to the list with the name of its row:\n{}",
        missing.join("\n")
    );
    let gone: Vec<&String> = list.keys().filter(|r| !found.contains_key(*r)).collect();
    assert!(gone.is_empty(), "in {LIST}, but the app does not ask it any more: take it out, and out of the README when it was the row's last: {gone:#?}");
}

#[test]
fn every_row_of_the_list_is_in_the_readme() {
    let readme = std::fs::read_to_string(root().join("README.md")).unwrap();
    let start = readme.find("Everything that leaves this computer, and when").unwrap();
    let table = &readme[start..start + readme[start..].find("</details>").unwrap()];
    let rows: BTreeSet<&str> = table.lines().filter_map(|l| l.strip_prefix("| **")?.split_once("** |")).map(|(row, _)| row).collect();
    let named: BTreeSet<String> = list().into_values().filter(|r| r != "not a request").collect();
    let unknown: Vec<&String> = named.iter().filter(|r| !rows.contains(r.as_str())).collect();
    assert!(unknown.is_empty(), "{LIST} names rows the README does not have: {unknown:?}\nIt has {rows:#?}");
    // The updates are read from a signed feed, not from the API.
    let idle: Vec<&&str> = rows.iter().filter(|r| !named.contains(**r) && **r != "Updates").collect();
    assert!(idle.is_empty(), "rows no request names: {idle:?}");
}
