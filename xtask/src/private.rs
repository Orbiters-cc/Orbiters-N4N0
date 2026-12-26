//! What a shipped program says of the computer it was built on: nothing. A compiler writes a source's path into the program for its
//! panics and assertions: a dependency's is under cargo's folder, in the home of whoever builds, whose name was in every
//! program that way (about 5,000 times in the window's). [`flags`] has the compilers of a release name those folders otherwise;
//! [`refuse`] reads each file that is packed and stops the release if one still holds such a path.
//!
//! Release builds alone take the flags (`dist`): they are part of what cargo names a compiled dependency by, and every other build
//! would compile all of its dependencies once more for them.
//!
//! Windows' releases are built this way since 0.3.18. A Mac's are too, UNTRIED: written on Windows, where the flags' text, the refusal
//! and the type-check are all that could be tried (`cargo xtask dist` on a Mac says the rest).

use anyhow::Context as _;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// The folders of this computer a program can name.
#[derive(Clone, Debug)]
pub struct Places {
    /// The person's own.
    home: PathBuf,
    /// Cargo's, with every dependency's source in it.
    cargo: PathBuf,
    /// The build's, where build scripts write sources.
    target: PathBuf,
    /// This repository's. Our own sources are compiled by their path inside it, so no flag is needed for it (and one would be
    /// another in every checkout, which then share no compiled dependency).
    checkout: PathBuf,
}

impl Places {
    /// This computer's, for a build into `target`.
    pub fn here(target: &Path) -> anyhow::Result<Self> {
        let home = dirs::home_dir().context("no home folder: what the programs must not name is not known")?;
        let cargo = std::env::var_os("CARGO_HOME").filter(|v| !v.is_empty()).map(PathBuf::from).unwrap_or_else(|| home.join(".cargo"));
        Ok(Self { cargo: plain(&cargo), target: plain(&std::path::absolute(target)?), checkout: plain(&crate::root()), home: plain(&home) })
    }

    /// Each folder and what stands for it in a program. The later one is taken where two hold a path, so the home comes first.
    fn named(&self) -> [(&Path, &'static str); 3] {
        [(&self.home, "/build"), (&self.cargo, "/cargo"), (&self.target, "/target")]
    }
}

/// One spelling for a folder, whoever named it: the flags made of it are part of a compiled dependency's name.
fn plain(path: &Path) -> PathBuf {
    if cfg!(windows) {
        PathBuf::from(path.to_string_lossy().replace('/', "\\").trim_end_matches('\\'))
    } else {
        path.components().collect()
    }
}

/// What rustc takes, one argument each. `/registry/src/<index>/<crate>` stays in a dependency's path: a report's stack is read by it
/// (`orbiters_core::diagnostics`).
fn rust(places: &Places) -> Vec<String> {
    places.named().iter().map(|(folder, name)| format!("--remap-path-prefix={}={name}", folder.display())).collect()
}

/// What clang takes, for a dependency's C, C++ and Objective-C: `__FILE__` and every other path it writes. (UNTRIED on a Mac. The clang of
/// Xcode takes the last that fits, and older ones the longest: the order of [`Places::named`] is right for both.)
fn clang(places: &Places) -> String {
    let flags = places.named().map(|(folder, name)| (folder.to_string_lossy().into_owned(), name));
    // Split at spaces, as Visual C++'s below.
    flags
        .into_iter()
        .filter(|(folder, _)| !folder.contains(char::is_whitespace))
        .map(|(folder, name)| format!("-ffile-prefix-map={folder}={name}"))
        .collect::<Vec<_>>()
        .join(" ")
}

/// What Visual C++ takes, for a dependency's C and C++: `__FILE__` loses the folder. It compares letter by letter, so each is given
/// with both slashes; the longest that fits is taken. Without a last slash: a backslash at the end would take CMake's quote with it.
fn c(places: &Places) -> String {
    let mut flags = Vec::new();
    for (folder, _) in places.named().iter().rev() {
        let folder = folder.to_string_lossy();
        // The compilers' own variable is split at spaces: a folder with one is not said here, and [`refuse`] stops what came of it.
        if !folder.contains(char::is_whitespace) {
            flags.extend([format!("-d1trimfile:{folder}"), format!("-d1trimfile:{}", folder.replace('\\', "/"))]);
        }
    }
    flags.join(" ")
}

/// The environment of a cargo that builds what is shipped: `more` are the other flags its Rust code is compiled with. On top of what the
/// environment already asks of the C compilers; of rustc, `RUSTFLAGS` is taken over by the caller if it wants it.
pub fn flags(places: &Places, more: &[String]) -> Vec<(&'static str, OsString)> {
    let rust: Vec<String> = more.iter().cloned().chain(rust(places)).collect();
    let mut all = vec![("CARGO_ENCODED_RUSTFLAGS", OsString::from(rust.join("\u{1f}")))];
    if cfg!(any(windows, target_os = "macos")) {
        let c = if cfg!(windows) { c(places) } else { clang(places) };
        for name in ["CFLAGS", "CXXFLAGS"] {
            let own = std::env::var(name).unwrap_or_default();
            all.push((name, format!("{own} {c}").trim().into()));
        }
    }
    all
}

/// A path of this computer in a file.
#[derive(Debug, PartialEq, Eq)]
struct Found {
    at: usize,
    /// Which folder it is in, as a word: the folder itself is not written into a release's log.
    folder: &'static str,
    /// What follows it.
    rest: String,
}

/// Refuses `file` when it holds a path of this computer.
pub fn refuse(file: &Path, places: &Places) -> anyhow::Result<()> {
    let bytes = std::fs::read(file).with_context(|| format!("{} cannot be read", file.display()))?;
    let found = paths_in(&bytes, places);
    let Some(first) = found.first() else { return Ok(()) };
    anyhow::bail!(
        "{} names {} path(s) of this computer; the first, at byte {}: <{}>{}",
        file.file_name().unwrap_or_default().to_string_lossy(),
        found.len(),
        first.at,
        first.folder,
        first.rest
    )
}

/// What [`refuse`] says of every file in `folder` and the folders in it.
pub fn refused_in(folder: &Path, places: &Places) -> anyhow::Result<Vec<String>> {
    let mut said = Vec::new();
    for entry in std::fs::read_dir(folder).with_context(|| format!("{} cannot be read", folder.display()))? {
        let entry = entry?;
        // (A link is what it leads to, which is read where it is.)
        match entry.file_type()? {
            kind if kind.is_dir() => said.extend(refused_in(&entry.path(), places)?),
            kind if kind.is_file() => said.extend(refuse(&entry.path(), places).err().map(|e| format!("{e:#}"))),
            _ => {}
        }
    }
    Ok(said)
}

/// The paths of this computer in `bytes`, as text of one byte a letter or of two (Windows' own), with either slash and in any case.
fn paths_in(bytes: &[u8], places: &Places) -> Vec<Found> {
    let looked: Vec<(Vec<u8>, &'static str)> = [(&places.target, "target"), (&places.cargo, "cargo"), (&places.checkout, "checkout"), (&places.home, "home")]
        .into_iter()
        .filter_map(|(folder, name)| Some((looked_for(folder)?, name)))
        .collect();
    let mut found = Vec::new();
    let mut at = 0;
    // Every one of them starts with a slash: the rest is compared only there (a release build reads some 300 MB this way).
    while let Some(next) = bytes[at..].iter().position(|b| *b == b'\\' || *b == b'/') {
        at += next;
        let hit = looked
            .iter()
            .find_map(|(wanted, folder)| [1, 2].into_iter().find(|wide| holds(bytes, at, wanted, *wide)).map(|wide| (wanted.len(), *folder, wide)));
        match hit {
            Some((length, folder, wide)) => {
                let end = at + length * wide;
                let rest: String = bytes[end..].iter().step_by(wide).map(|b| char::from(*b)).take_while(|c| c.is_ascii_graphic()).take(100).collect();
                found.push(Found { at, folder, rest });
                at = end;
            }
            None => at += 1,
        }
    }
    found
}

/// `folder` as it is looked for: from its first slash (`C:` and `/c` alike), small letters, `/`. A folder at the top of a drive is one word
/// that other texts hold too: it is not looked for.
fn looked_for(folder: &Path) -> Option<Vec<u8>> {
    let text = folder.to_string_lossy().replace('\\', "/").to_ascii_lowercase();
    let from = &text[text.find('/')?..];
    (from.matches('/').count() >= 2).then(|| from.as_bytes().to_vec())
}

/// Whether `wanted` stands at `at`, each letter `wide` bytes. (Letters beyond ASCII are compared as UTF-8, so in a text of two bytes a
/// letter such a folder is not seen; every one of them is also in the texts of one byte, where Rust's are.)
fn holds(bytes: &[u8], at: usize, wanted: &[u8], wide: usize) -> bool {
    let Some(there) = bytes.get(at..at + wanted.len() * wide) else { return false };
    wanted.iter().enumerate().all(|(i, w)| {
        let b = there[i * wide];
        (b.eq_ignore_ascii_case(w) || (*w == b'/' && b == b'\\')) && (wide == 1 || there[i * wide + 1] == 0)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn places() -> Places {
        Places {
            home: r"C:\Users\Jane".into(),
            cargo: r"C:\Users\Jane\.cargo".into(),
            target: r"D:\builds\target".into(),
            checkout: r"D:\src\Orbiters-N4N0".into(),
        }
    }

    fn wide(text: &str) -> Vec<u8> {
        text.encode_utf16().flat_map(u16::to_le_bytes).collect()
    }

    /// A program of `texts` packed as a compiler packs them, among other bytes.
    fn program(texts: &[Vec<u8>]) -> Vec<u8> {
        let mut bytes = b"MZ\x90\0/\\//Users/nobody/ C:\\Users\\Public\\x ".to_vec();
        for text in texts {
            bytes.extend_from_slice(text);
            bytes.extend_from_slice(b"\0\x7f/");
        }
        bytes
    }

    #[test]
    fn a_file_with_a_path_of_this_computer_is_refused_and_one_without_is_not() {
        let folder = std::env::temp_dir().join(format!("orbiters-private-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let file = folder.join("orbiters-desktop.exe");
        let clean = [
            br"/cargo\registry\src\index.crates.io-1949cf8c6b5b557f\ring-0.17.14\src\rsa.rs".to_vec(),
            br"crates\orbiters-desktop\src\window.rs/rustc/90b35a6239c3/library\std\src\rt.rs".to_vec(),
            wide(r"\registry\src\index.crates.io-1949cf8c6b5b557f\aws-lc-sys-0.47.0\crypto\mem.c"),
        ];
        std::fs::write(&file, program(&clean)).unwrap();
        refuse(&file, &places()).unwrap();
        for (tainted, folder) in [
            (br"C:\Users\Jane\.cargo\registry\src\x\ring-0.17.14\src\rsa.rs".to_vec(), "<cargo>"),
            (b"c:/users/jane/CARGO~1/registry/src/x.c".to_vec(), "<home>"),
            (wide(r"C:\Users\Jane\.cargo\registry\src\x\aws-lc-sys-0.47.0\crypto\mem.c"), "<cargo>"),
            (wide("/c/Users/Jane/AppData/Local"), "<home>"),
            (br"D:/builds/target\release\build\gl-1\out/bindings.rs".to_vec(), "<target>"),
            (br"D:\src\Orbiters-N4N0\crates\orbiters-desktop".to_vec(), "<checkout>"),
        ] {
            let shown = String::from_utf8_lossy(&tainted).into_owned();
            std::fs::write(&file, program(&[clean[0].clone(), tainted, clean[1].clone()])).unwrap();
            let said = refuse(&file, &places()).expect_err(&shown).to_string();
            assert!(said.contains(" 1 path(s)") && said.contains(folder), "{shown}: {said}");
            assert!(!said.to_lowercase().contains("jane"), "whose computer it is stays out of the log: {said}");
        }
        std::fs::remove_dir_all(&folder).unwrap();
    }

    /// The flags name every folder, the innermost last, and a dependency's path keeps the part a report is read by.
    #[test]
    fn the_flags_name_each_folder() {
        assert_eq!(
            rust(&places()),
            [r"--remap-path-prefix=C:\Users\Jane=/build", r"--remap-path-prefix=C:\Users\Jane\.cargo=/cargo", r"--remap-path-prefix=D:\builds\target=/target"]
        );
        let c = c(&places());
        assert!(c.contains(r"-d1trimfile:C:\Users\Jane\.cargo -d1trimfile:C:/Users/Jane/.cargo") && !c.ends_with('\\'), "{c}");
        let spaced = Places { home: r"C:\Users\Jane Doe".into(), cargo: r"C:\Users\Jane Doe\.cargo".into(), ..places() };
        assert!(!super::c(&spaced).contains("Doe"), "a flag cut at its space would be a file to compile");
    }

    /// A Mac's folders: what clang is told of each, and an application (`Contents/MacOS` and the rest) refused for one file of it.
    #[test]
    fn a_mac_application_is_refused_for_any_file_of_it() {
        let mac = Places {
            home: "/Users/jane".into(),
            cargo: "/Users/jane/.cargo".into(),
            target: "/Volumes/builds/target".into(),
            checkout: "/Users/jane/src/Orbiters-N4N0".into(),
        };
        assert_eq!(
            clang(&mac),
            "-ffile-prefix-map=/Users/jane=/build -ffile-prefix-map=/Users/jane/.cargo=/cargo -ffile-prefix-map=/Volumes/builds/target=/target"
        );
        let spaced = Places { target: "/Volumes/My builds/target".into(), ..mac.clone() };
        assert!(!clang(&spaced).contains("builds"), "a flag cut at its space would be a file to compile");

        let app = std::env::temp_dir().join(format!("orbiters-private-app-{}", std::process::id()));
        let (macos, resources) = (app.join("Contents").join("MacOS"), app.join("Contents").join("Resources"));
        std::fs::create_dir_all(&macos).unwrap();
        std::fs::create_dir_all(&resources).unwrap();
        std::fs::write(
            macos.join("orbiters-desktop"),
            program(&[b"/cargo/registry/src/index/ring-0.17.14/src/rsa.rs".to_vec(), b"/Applications/VRChat.app".to_vec()]),
        )
        .unwrap();
        std::fs::write(resources.join("LICENSE.md"), "Free to use").unwrap();
        assert_eq!(refused_in(&app, &mac).unwrap(), [""; 0]);
        std::fs::write(macos.join("orbiters-voice"), program(&[b"/Users/jane/.cargo/registry/src/index/x/lib.c".to_vec()])).unwrap();
        std::fs::write(macos.join("libonnxruntime.dylib"), program(&[b"@rpath/x\0/Volumes/builds/target/release".to_vec()])).unwrap();
        std::fs::write(resources.join("notes.md"), "from /Users/jane/src/Orbiters-N4N0/docs").unwrap();
        let mut said = refused_in(&app, &mac).unwrap();
        said.sort();
        assert_eq!(said.len(), 3, "{said:?}");
        for (line, (file, folder)) in said.iter().zip([("libonnxruntime.dylib", "<target>"), ("notes.md", "<checkout>"), ("orbiters-voice", "<cargo>")]) {
            assert!(line.starts_with(file) && line.contains(folder) && !line.to_lowercase().contains("jane"), "{line}");
        }
        std::fs::remove_dir_all(&app).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn a_folder_is_spelt_one_way() {
        assert_eq!(plain(Path::new("C:/builds/target/")), PathBuf::from(r"C:\builds\target"));
        assert_eq!(plain(Path::new("C:/builds/target/")).as_os_str(), plain(Path::new(r"C:\builds\target")).as_os_str());
    }

    /// The compilers' own answer, on this computer: a panic place and `__FILE__` under the home come out without it.
    #[test]
    fn rustc_writes_the_other_name() {
        let folder = std::env::temp_dir().join(format!("orbiters-private-rustc-{}", std::process::id()));
        let source = folder.join("cargo").join("registry").join("src").join("index").join("dep-1.0.0");
        std::fs::create_dir_all(&source).unwrap();
        std::fs::write(
            source.join("lib.rs"),
            "#[inline(never)] pub fn at(n: &[u8]) -> u8 { n[3] }\npub const HERE: &str = file!();\n#[no_mangle] pub static KEPT: &&str = &HERE;",
        )
        .unwrap();
        let places = Places { home: folder.clone(), cargo: folder.join("cargo"), target: folder.join("target"), checkout: folder.join("checkout") };
        let build = |flags: &[String], out: &str| {
            let out = folder.join(out);
            let mut rustc = std::process::Command::new(std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into()));
            rustc.args(["--crate-type=lib", "--emit=obj", "-O", "--edition=2021"]).args(flags).arg("-o").arg(&out).arg(source.join("lib.rs"));
            crate::output(&mut rustc).unwrap();
            std::fs::read(out).unwrap()
        };
        assert!(!paths_in(&build(&[], "as-is.o"), &places).is_empty(), "without the flags it is there");
        let named = build(&rust(&places), "named.o");
        assert_eq!(paths_in(&named, &places), []);
        assert!(
            String::from_utf8_lossy(&named).replace('\\', "/").contains("/cargo/registry/src/index/dep-1.0.0/lib.rs"),
            "the path a report is read by stays"
        );
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
