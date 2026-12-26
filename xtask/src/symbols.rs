//! What turns a crash report's `orbiters-desktop.exe+0x77214C1` into a function: the list of every function's place that the linker
//! writes as it makes a program (`/MAP`, asked for by `dist`), the private ones too, which the debug database beside a program leaves
//! out. The program is the same with it and without. `dist` keeps each program's, compressed, in
//! `~/.orbiters-release/symbols/<version>/<commit>`, and `cargo xtask symbolize <version> <program> <offset>…` reads it. No lines: those
//! change the program (docs/releasing.md). A Mac's linker writes such a list too (`-map`), kept and read the same way: its programs are told
//! from Windows' by having no `.exe`.
//!
//! They are private. Nothing uploads them, and they lie outside every repository and outside the folder `publish` and `github` take
//! their files from.

use anyhow::Context as _;
use orbiters_update::channels::is_stable_version;
use std::collections::BTreeMap;
use std::io::BufRead;
use std::path::{Path, PathBuf};

/// Asks each shipped program's build script (`crates/build_resources.rs`) for the linker's list.
pub const ASKED: &str = "ORBITERS_LINK_MAP";
/// The versions kept: the newest nightly ones, and the newest stable ones, which people run for longer.
const NIGHTLY_KEPT: usize = 20;
const STABLE_KEPT: usize = 8;
/// zstd's level: past it a list takes seconds more for a few percent.
const LEVEL: i32 = 12;
/// What stands for the name of a function the linker's list does not have: an address in it is said to be there, not in the function before.
const UNNAMED: &str = "-";

/// Where the lists are kept.
fn home() -> PathBuf {
    crate::release_home().join("symbols")
}

/// The list the linker wrote for `program` (`release/orbiters-desktop.exe`): under the crate's name, where cargo has it made.
fn beside(program: &Path) -> PathBuf {
    let name = format!("{}.map", program.file_stem().unwrap_or_default().to_string_lossy().replace('-', "_"));
    program.with_file_name("deps").join(name)
}

/// Keeps the functions of `programs`, as built from `commit` (as [`crate::commit::Source::built`] names it) as `version`, and takes out
/// those of versions of long ago. Returns the bytes kept.
pub fn keep(version: &str, commit: &str, programs: &[PathBuf]) -> anyhow::Result<u64> {
    keep_in(&home(), version, commit, programs)
}

fn keep_in(home: &Path, version: &str, commit: &str, programs: &[PathBuf]) -> anyhow::Result<u64> {
    let folder = home.join(version).join(commit);
    std::fs::create_dir_all(&folder)?;
    let mut kept = 0;
    for program in programs {
        let map = beside(program);
        let bytes = std::fs::read(program).with_context(|| format!("{} cannot be read", program.display()))?;
        let read = Program::read(&bytes).or_else(|| Program::read_mac(&bytes));
        let pe = read.with_context(|| format!("{} is no program of Windows or of a Mac", program.display()))?;
        let name = program.file_name().context("a program has a name")?.to_string_lossy().into_owned();
        let to = folder.join(format!("{name}.functions.zst"));
        // The same program again, not linked anew: what was kept of it is its own.
        if !map.exists() && kept_of(&to).is_some_and(|stamp| stamp == pe.stamp) {
            kept += std::fs::metadata(&to)?.len();
            continue;
        }
        let file = std::fs::File::open(&map).with_context(|| format!("{} cannot be read", map.display()))?;
        let lines = std::io::BufReader::new(file);
        let list = if pe.mac.is_some() { mac_functions(lines, &pe) } else { functions(lines, &pe, &bytes) }.with_context(|| format!("{} and {}", map.display(), program.display()))?;
        let packed = zstd::bulk::compress(written(pe.stamp, &list).as_bytes(), LEVEL)?;
        std::fs::write(&to, &packed)?;
        kept += packed.len() as u64;
        // The window's is some 340 MB, and each link writes it anew.
        let _ = std::fs::remove_file(&map);
    }
    let versions: Vec<String> = std::fs::read_dir(home)?.flatten().filter(|e| e.path().is_dir()).map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    for old in past(&versions, version) {
        std::fs::remove_dir_all(home.join(&old)).with_context(|| format!("the symbols of {old} cannot be removed"))?;
    }
    Ok(kept)
}

/// The versions among `kept` that are past keeping: names that are no version are nobody's here, and `now` always stays.
fn past(kept: &[String], now: &str) -> Vec<String> {
    let mut versions: Vec<(semver::Version, &String)> = kept.iter().filter_map(|name| Some((semver::Version::parse(name).ok()?, name))).collect();
    versions.sort_by(|a, b| b.0.cmp(&a.0));
    let (stable, nightly): (Vec<_>, Vec<_>) = versions.into_iter().map(|(_, name)| name).partition(|name| is_stable_version(name));
    stable.into_iter().skip(STABLE_KEPT).chain(nightly.into_iter().skip(NIGHTLY_KEPT)).filter(|name| *name != now).cloned().collect()
}

/// The program a kept list is of, by when it was linked.
fn kept_of(list: &Path) -> Option<u32> {
    let mut first = String::new();
    std::io::BufReader::new(zstd::stream::read::Decoder::new(std::fs::File::open(list).ok()?).ok()?).read_line(&mut first).ok()?;
    u32::from_str_radix(first.trim().strip_prefix('#')?, 16).ok()
}

/// Each function of a program (`pe`, read from `program`) by the address it starts at, from the list `map` the linker wrote with it. An
/// error when the list is another build's.
fn functions(map: impl BufRead, pe: &Program, program: &[u8]) -> anyhow::Result<BTreeMap<u32, String>> {
    let hex = |text: &str| u64::from_str_radix(text, 16).ok();
    let (mut stamp, mut base) = (None, None);
    let mut list = BTreeMap::new();
    for line in map.split(b'\n') {
        let line = line?;
        // ` 0001:00000010       _RNv…       0000000140001010 f i orbiters_desktop.o`
        let start = line.iter().position(|b| *b != b' ').unwrap_or_default();
        let is_place = line.get(start + 4) == Some(&b':');
        let text = String::from_utf8_lossy(&line);
        let mut words = text.split_whitespace();
        if !is_place {
            let after = |mark: &str| text.trim().strip_prefix(mark)?.split_whitespace().next().and_then(hex);
            stamp = stamp.or_else(|| after("Timestamp is "));
            base = base.or_else(|| after("Preferred load address is "));
            continue;
        }
        let (Some(_), Some(name), Some(address)) = (words.next(), words.next(), words.next()) else { continue };
        let Some(address) = hex(address).filter(|_| address.len() == 16).and_then(|a| u32::try_from(a.checked_sub(base?)?).ok()) else { continue };
        if pe.is_code(address) {
            // Functions of the same code are one in the program, with every name in the list: the first is taken.
            list.entry(address).or_insert_with(|| name.to_owned());
        }
    }
    let stamp = stamp.context("the linker's list says no time")?;
    anyhow::ensure!(stamp == u64::from(pe.stamp), "the list is of another build ({stamp:08x}, the program is {:08x})", pe.stamp);
    anyhow::ensure!(!list.is_empty(), "the list names no function");
    for start in pe.starts(program) {
        list.entry(start).or_insert_with(|| UNNAMED.into());
    }
    Ok(list)
}

/// `functions` for a Mac's program. Its linker's list names no build: it is of this one when every section it tells is where the program
/// has it, as large.
fn mac_functions(map: impl BufRead, program: &Program) -> anyhow::Result<BTreeMap<u32, String>> {
    let mac = program.mac.as_ref().context("not a Mac's program")?;
    let hex = |text: &str| u64::from_str_radix(text.strip_prefix("0x")?, 16).ok();
    let (mut part, mut sections, mut list) = (String::new(), Vec::new(), BTreeMap::new());
    for line in map.split(b'\n') {
        let line = line?;
        let text = String::from_utf8_lossy(&line);
        if let Some(title) = text.strip_prefix("# ") {
            if title.ends_with(':') {
                part = title.to_owned();
            }
            continue;
        }
        // `0x100000924 0x00000050 [  2] __RNv…`, apart by tabs; under "Sections" the segment and the section follow.
        let mut words = text.splitn(3, '\t');
        let (Some(address), Some(size), Some(rest)) = (words.next().and_then(hex), words.next().and_then(hex), words.next()) else { continue };
        match part.as_str() {
            "Sections:" => sections.push((address, size)),
            "Symbols:" => {
                let Some((_, name)) = rest.split_once("] ") else { continue };
                let Some(at) = address.checked_sub(mac.base).and_then(|a| u32::try_from(a).ok()) else { continue };
                if size > 0 && program.is_code(at) {
                    // Every name has a `_` before it on a Mac.
                    list.entry(at).or_insert_with(|| name.strip_prefix('_').unwrap_or(name).to_owned());
                }
            }
            _ => {}
        }
    }
    sections.sort_unstable();
    anyhow::ensure!(sections == mac.sections, "the list is of another build (its sections are not the program's)");
    anyhow::ensure!(!list.is_empty(), "the list names no function");
    Ok(list)
}

/// What a Mac's program has that a Windows one has not.
struct Mac {
    /// Where the program says it is loaded: a report's addresses count from there.
    base: u64,
    /// Every section: where it is, its size.
    sections: Vec<(u64, u64)>,
}

/// What is read of a program.
struct Program {
    /// When it was linked; of a Mac's, the first bytes of its own identifier (`LC_UUID`), which is made from what is in it.
    stamp: u32,
    mac: Option<Mac>,
    /// The sections that are code: from, to.
    code: Vec<(u32, u32)>,
    /// The table of functions (`.pdata`): where it is in the file, its bytes.
    table: Option<(usize, usize)>,
}

impl Program {
    fn read(d: &[u8]) -> Option<Self> {
        let u32_at = |o: usize| Some(u32::from_le_bytes(d.get(o..o.checked_add(4)?)?.try_into().ok()?));
        let pe = u32_at(0x3c)? as usize;
        if d.get(pe..pe + 4)? != b"PE\0\0" {
            return None;
        }
        let sections = (u32_at(pe + 6)? & 0xffff) as usize;
        let optional = pe + 24;
        let headers = optional + (u32_at(pe + 20)? & 0xffff) as usize;
        let mut code = Vec::new();
        let mut table = None;
        let exceptions = (u32_at(optional + 112 + 3 * 8)?, u32_at(optional + 112 + 3 * 8 + 4)? as usize);
        for s in (0..sections).map(|i| headers + i * 40) {
            let (size, from, raw_size, raw) = (u32_at(s + 8)?, u32_at(s + 12)?, u32_at(s + 16)?, u32_at(s + 20)?);
            // IMAGE_SCN_CNT_CODE
            if u32_at(s + 36)? & 0x20 != 0 {
                code.push((from, from + size));
            }
            if exceptions.1 > 0 && (from..from + raw_size).contains(&exceptions.0) {
                table = Some(((exceptions.0 - from + raw) as usize, exceptions.1));
            }
        }
        Some(Self { stamp: u32_at(pe + 8)?, mac: None, code, table })
    }

    /// A Mac's program of one kind of processor (Mach-O, 64 bits), as every one built here is.
    fn read_mac(d: &[u8]) -> Option<Self> {
        let u32_at = |o: usize| Some(u32::from_le_bytes(d.get(o..o.checked_add(4)?)?.try_into().ok()?));
        let u64_at = |o: usize| Some(u64::from_le_bytes(d.get(o..o.checked_add(8)?)?.try_into().ok()?));
        if u32_at(0)? != 0xfeed_facf {
            return None;
        }
        let (mut base, mut stamp, mut sections, mut code) = (None, None, Vec::new(), Vec::new());
        let mut at = 32;
        for _ in 0..u32_at(16)? {
            match u32_at(at)? {
                // LC_SEGMENT_64, its sections of 80 bytes behind it
                0x19 => {
                    if d.get(at + 8..at + 24)?.starts_with(b"__TEXT\0") {
                        base = u64_at(at + 24);
                    }
                    for s in (0..u32_at(at + 64)? as usize).map(|i| at + 72 + i * 80) {
                        let (from, size) = (u64_at(s + 32)?, u64_at(s + 40)?);
                        sections.push((from, size));
                        // S_ATTR_PURE_INSTRUCTIONS
                        if u32_at(s + 64)? & 0x8000_0000 != 0 {
                            code.push((from, from + size));
                        }
                    }
                }
                // LC_UUID
                0x1b => stamp = d.get(at + 8..at + 12).and_then(|b| Some(u32::from_be_bytes(b.try_into().ok()?))),
                _ => {}
            }
            at = at.checked_add(u32_at(at + 4)? as usize)?;
        }
        let base = base?;
        let code = code.into_iter().filter_map(|(from, to)| Some((u32::try_from(from.checked_sub(base)?).ok()?, u32::try_from(to.checked_sub(base)?).ok()?))).collect();
        sections.sort_unstable();
        Some(Self { stamp: stamp?, mac: Some(Mac { base, sections }), code, table: None })
    }

    fn is_code(&self, address: u32) -> bool {
        self.code.iter().any(|(from, to)| (*from..*to).contains(&address))
    }

    /// Where the program's own table says functions start (the ones that call others or keep something on the stack).
    fn starts(&self, d: &[u8]) -> Vec<u32> {
        let table = self.table.and_then(|(at, size)| d.get(at..at + size)).unwrap_or_default();
        table.chunks_exact(12).map(|entry| u32::from_le_bytes([entry[0], entry[1], entry[2], entry[3]])).filter(|start| self.is_code(*start)).collect()
    }
}

/// The list as it is kept: which program it is of, then a function a line, the bytes since the one before (which pack smaller than
/// addresses) and its name.
fn written(stamp: u32, list: &BTreeMap<u32, String>) -> String {
    let mut before = 0;
    let lines = list.iter().map(|(at, name)| {
        let line = format!("{:x} {name}\n", at - before);
        before = *at;
        line
    });
    std::iter::once(format!("#{stamp:08x}\n")).chain(lines).collect()
}

fn read(text: &str) -> anyhow::Result<BTreeMap<u32, String>> {
    let mut at = 0;
    text.lines()
        .filter(|line| !line.starts_with('#'))
        .map(|line| {
            let (since, name) = line.split_once(' ').context("not a list of functions")?;
            at += u32::from_str_radix(since, 16)?;
            Ok((at, name.to_owned()))
        })
        .collect()
}

/// `desktop`, `orbiters-desktop` and `orbiters-desktop.exe` alike: the program as it is kept.
fn program_named(name: &str) -> String {
    let name = name.to_ascii_lowercase();
    let bare = name.trim_end_matches(".exe").trim_end_matches(".dll");
    match bare {
        "setup" | "orbiters-setup" | "uninstall" => orbiters_update::SETUP_EXE.into(),
        "driver" | "smooth-driver" | "driver_orbiters_smooth" => crate::dist::DRIVER.into(),
        bare if bare.starts_with("orbiters-") => format!("{bare}.exe"),
        bare => format!("orbiters-{bare}.exe"),
    }
}

/// Which kept program a report's `word` is, and its list: a Mac's report names a program without `.exe`, as a person may Windows'.
fn kept_as(folder: &Path, word: &str) -> (String, PathBuf) {
    let windows = program_named(word);
    let list = |name: &str| folder.join(format!("{name}.functions.zst"));
    let mac = windows.trim_end_matches(".exe").to_owned();
    if !word.to_ascii_lowercase().ends_with(".exe") && list(&mac).exists() {
        let list = list(&mac);
        return (mac, list);
    }
    let list = list(&windows);
    (windows, list)
}

/// An offset as reports write it: hexadecimal, `0x` and a `+` before it or not.
fn offset(text: &str) -> anyhow::Result<u32> {
    let digits = text.trim_start_matches('+');
    let digits = digits.strip_prefix("0x").or_else(|| digits.strip_prefix("0X")).unwrap_or(digits);
    u32::from_str_radix(digits, 16).with_context(|| format!("{text} is no offset (hexadecimal, as in 0x77214C1)"))
}

/// The build of `version` to read: the one `asked` for, else the released one (its tag's commit), else the only one there is.
fn build(folder: &Path, asked: Option<&str>, tagged: Option<&str>) -> anyhow::Result<PathBuf> {
    let mut builds: Vec<String> = std::fs::read_dir(folder)
        .with_context(|| format!("no symbols are kept of that version ({})", folder.display()))?
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    builds.sort();
    let found = match (asked, tagged) {
        (Some(asked), _) => builds.iter().find(|b| b.starts_with(asked)),
        (None, Some(tagged)) => builds.iter().find(|b| *b == tagged),
        (None, None) => builds.first().filter(|_| builds.len() == 1),
    };
    found.map(|b| folder.join(b)).with_context(|| format!("name the build with --commit: kept are {}", builds.join(", ")))
}

/// `cargo xtask symbolize <version> <program> <offset>… [--commit <sha>]`
pub fn symbolize(args: &[String]) -> anyhow::Result<()> {
    let mut commit = None;
    let mut words = Vec::new();
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--commit" => commit = Some(args.next().context("--commit <sha>")?.clone()),
            word => words.push(word),
        }
    }
    let [version, program, offsets @ ..] = words.as_slice() else { anyhow::bail!(USAGE) };
    anyhow::ensure!(!offsets.is_empty(), USAGE);
    let offsets = offsets.iter().map(|o| offset(o)).collect::<anyhow::Result<Vec<_>>>()?;
    let version = version.trim_start_matches("desktop-v");
    semver::Version::parse(version).with_context(|| format!("{version} is no version"))?;
    let tag = format!("desktop-v{version}^{{commit}}");
    let tagged = crate::output(std::process::Command::new("git").current_dir(crate::root()).args(["rev-parse", "--verify", "--quiet", &tag])).ok();
    let folder = build(&home().join(version), commit.as_deref(), tagged.as_deref().map(str::trim))?;
    let (program, packed) = kept_as(&folder, program);
    let list = zstd::stream::decode_all(std::fs::File::open(&packed).with_context(|| format!("{} is not kept", packed.display()))?)?;
    let list = read(&String::from_utf8(list)?)?;
    println!("{program} {version}, commit {}", folder.file_name().unwrap_or_default().to_string_lossy());
    for offset in offsets {
        println!("+0x{offset:X}  {}", at(&list, offset));
    }
    Ok(())
}

const USAGE: &str = "cargo xtask symbolize <version> <program> <offset>… [--commit <sha>], as in: symbolize 0.3.18-nightly.8 desktop 0x77214C1";

/// What is at `address`: the function that starts last before it, and how far into it.
fn at(list: &BTreeMap<u32, String>, address: u32) -> String {
    match list.range(..=address).next_back() {
        None => "no function is there".into(),
        Some((start, name)) if name == UNNAMED => format!("a function the linker did not name, from 0x{start:X}, +0x{:X}", address - start),
        Some((start, name)) => format!("{} +0x{:X}", told(name), address - start),
    }
}

/// A function's name as the source has it. What a function does while a panic passes through it is a piece of code of its own, which the
/// linker names after it: `?dtor$48@?0?<the function>@4HA`, `?catch$…` where it stops the panic.
fn told(name: &str) -> String {
    let piece = name.strip_prefix('?').and_then(|n| n.split_once("@?0?")).and_then(|(piece, of)| Some((piece.split_once('$')?.0, of.split("@4HA").next()?)));
    match piece {
        Some((piece, of)) => format!("{:#}, {}", rustc_demangle::demangle(of), if piece == "dtor" { "cleaning up as a panic passes" } else { "catching a panic" }),
        None => format!("{:#}", rustc_demangle::demangle(name)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("orbiters-symbols-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }

    #[test]
    fn the_newest_versions_are_kept_and_the_stable_ones_apart() {
        let mut all: Vec<String> = (1..=25).map(|n| format!("0.3.18-nightly.{n}")).collect();
        all.extend((1..=10).map(|n| format!("0.3.{n}")));
        all.push("notes".into());
        let mut gone = past(&all, "0.3.18-nightly.25");
        gone.sort();
        assert_eq!(gone, ["0.3.1", "0.3.18-nightly.1", "0.3.18-nightly.2", "0.3.18-nightly.3", "0.3.18-nightly.4", "0.3.18-nightly.5", "0.3.2"]);
        assert!(!past(&all, "0.3.18-nightly.1").contains(&"0.3.18-nightly.1".to_string()), "the one just built stays");
    }

    #[test]
    fn a_report_s_words_are_taken_as_they_are() {
        for name in ["desktop", "orbiters-desktop", "Orbiters-Desktop.exe"] {
            assert_eq!(program_named(name), "orbiters-desktop.exe");
        }
        assert_eq!(program_named("setup"), orbiters_update::SETUP_EXE);
        assert_eq!(program_named("driver"), crate::dist::DRIVER);
        assert_eq!([offset("0x77214C1").unwrap(), offset("+0x77214c1").unwrap(), offset("77214C1").unwrap()], [0x77214C1; 3]);
        assert!(offset("main").is_err());
    }

    #[test]
    fn a_function_s_clean_up_is_said_to_be_its_own() {
        assert_eq!(told("_RNvCs7Y8v2PQBXmg_1t11private_one"), "t::private_one");
        assert_eq!(told("?dtor$4@?0?_RNvCs7Y8v2PQBXmg_1t11private_one@4HA"), "t::private_one, cleaning up as a panic passes");
        assert_eq!(told("?catch$27@?0?_RNvCs7Y8v2PQBXmg_1t11private_one@4HA"), "t::private_one, catching a panic");
        assert_eq!(told("?Release@Thing@@UEAAKXZ"), "?Release@Thing@@UEAAKXZ");
    }

    #[test]
    fn the_released_build_of_a_version_is_the_one_read() {
        let home = folder("builds");
        for commit in ["aaaa1111", "bbbb2222", "bbbb2222+changes"] {
            std::fs::create_dir_all(home.join(commit)).unwrap();
        }
        assert!(build(&home, None, Some("bbbb2222")).unwrap().ends_with("bbbb2222"));
        assert!(build(&home, Some("aaaa"), Some("bbbb2222")).unwrap().ends_with("aaaa1111"));
        assert!(build(&home, None, None).unwrap_err().to_string().contains("aaaa1111, bbbb2222"), "which one is not guessed");
        assert!(build(&home, None, Some("cccc3333")).is_err(), "another build is not taken for the released one");
        std::fs::remove_dir_all(&home).unwrap();
    }

    /// A real program made here by the linker the releases use: a public function and a private one are found, a function the list does
    /// not have is not given another's name, and a list of another build is not kept.
    #[cfg(any(windows, target_os = "macos"))]
    #[test]
    fn the_functions_of_a_program_are_kept_and_found() {
        const FILE: &str = if cfg!(windows) { "orbiters-capture.exe" } else { "orbiters-capture" };
        let folder = folder("program");
        std::fs::create_dir_all(folder.join("release/deps")).unwrap();
        let source = folder.join("orbiters_capture.rs");
        std::fs::write(
            &source,
            "#[inline(never)] fn private_one(n: usize) -> usize { println!(\"{n}\"); std::hint::black_box(n) + 1 }\n\
             #[inline(never)] pub fn public_one(n: usize) -> usize { private_one(n) * 3 }\n\
             fn main() { println!(\"{} {:p} {:p}\", public_one(1), private_one as fn(usize) -> usize, public_one as fn(usize) -> usize); }",
        )
        .unwrap();
        let program = folder.join("release").join(FILE);
        let linked = |listed: bool| {
            let mut rustc = std::process::Command::new(std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into()));
            rustc.args(["-O", "--edition=2021", "-C", "strip=symbols"]);
            if listed {
                let asked = if cfg!(windows) { "/MAP:" } else { "-Wl,-map," };
                rustc.arg("-C").arg(format!("link-arg={asked}{}", beside(&program).display()));
            }
            crate::output(rustc.arg("-o").arg(&program).arg(&source)).unwrap();
        };
        let build = || linked(true);
        if cfg!(target_os = "macos") {
            linked(false);
        }
        let without = std::fs::read(&program).unwrap_or_default();
        build();
        // (Windows' linker writes the time into a program: two are never the same there.)
        assert!(cfg!(windows) || std::fs::read(&program).unwrap() == without, "the list changes nothing in the program");
        let home = folder.join("symbols");
        let kept = keep_in(&home, "0.3.18-nightly.8", "aaaa1111", std::slice::from_ref(&program)).unwrap();
        let (named, packed) = kept_as(&home.join("0.3.18-nightly.8/aaaa1111"), "capture");
        assert_eq!(named, FILE);
        assert_eq!(kept, std::fs::metadata(&packed).unwrap().len());
        assert!(!beside(&program).exists(), "the linker's own list is not left lying");
        assert_eq!(keep_in(&home, "0.3.18-nightly.8", "aaaa1111", std::slice::from_ref(&program)).unwrap(), kept, "the same program again");
        assert!(keep_in(&home, "0.3.18-nightly.8", "bbbb2222", std::slice::from_ref(&program)).is_err(), "nothing is known of it there");
        let mut list = read(&String::from_utf8(zstd::stream::decode_all(std::fs::File::open(&packed).unwrap()).unwrap()).unwrap()).unwrap();
        for name in ["private_one", "public_one"] {
            let (start, _) = list.iter().find(|(_, mangled)| mangled.contains(name)).unwrap_or_else(|| panic!("{name} is not in the list"));
            assert_eq!(at(&list, start + 5), format!("orbiters_capture::{name} +0x5"));
        }
        // One whose name the list lacks.
        let start = *list.iter().find(|(_, mangled)| mangled.contains("private_one")).unwrap().0;
        list.insert(start, UNNAMED.into());
        assert!(at(&read(&written(1, &list)).unwrap(), start + 5).starts_with("a function the linker did not name"));
        // Another build's list beside the program.
        build();
        let map = String::from_utf8_lossy(&std::fs::read(beside(&program)).unwrap()).into_owned();
        let bytes = std::fs::read(&program).unwrap();
        let of_another = match Program::read_mac(&bytes) {
            // One section a little larger.
            Some(mac) => {
                let (at, size) = mac.mac.unwrap().sections[0];
                map.replacen(&format!("0x{at:09X}\t0x{size:08X}"), &format!("0x{at:09X}\t0x{:08X}", size + 4), 1)
            }
            None => map.replace(&format!("{:08x}", Program::read(&bytes).unwrap().stamp), "00000001"),
        };
        assert_ne!(of_another, map);
        std::fs::write(beside(&program), of_another).unwrap();
        let said = format!("{:#}", keep_in(&home, "0.3.18-nightly.8", "aaaa1111", std::slice::from_ref(&program)).unwrap_err());
        assert!(said.contains("another build"), "{said}");
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
