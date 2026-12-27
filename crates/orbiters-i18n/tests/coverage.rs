//! Fails on text a person sees that is not translated: in the files a catalog area says it covers (`catalog/<area>/files.txt`), every string that
//! reads as words, errors included, must be wrapped (or on the area's `allow.txt`, or its line marked `// i18n: not shown`), and every wrapped text must have a translation in
//! all four languages, with the same `{names}` as the English.

#[path = "scan/mod.rs"]
mod scan;

use orbiters_i18n::{placeholders, Language};
use scan::*;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

fn catalog_root() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("catalog")
}

fn areas() -> Vec<std::path::PathBuf> {
    let mut areas: Vec<_> = std::fs::read_dir(catalog_root()).unwrap().flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
    areas.sort();
    areas
}

/// Every language with catalogs: the furry English too, which may leave texts in English but whose texts are held to the same rules.
fn with_catalogs() -> impl Iterator<Item = Language> {
    Language::TRANSLATED.into_iter().chain([Language::EnFurry])
}

/// Each language's texts as `(area, English, translation)`.
fn entries(language: Language) -> Vec<(String, String, String)> {
    let mut out = Vec::new();
    let tag = language.tag();
    for area_dir in areas() {
        let area = area_dir.file_name().unwrap().to_string_lossy().to_string();
        let file = area_dir.join(format!("{tag}.json"));
        if !file.is_file() {
            continue;
        }
        let json = std::fs::read_to_string(&file).unwrap_or_else(|e| panic!("could not read {area}/{tag}.json: {e}"));
        let value: serde_json::Value = serde_json::from_str(&json).unwrap_or_else(|e| panic!("{area}/{tag}.json is not JSON: {e}"));
        let serde_json::Value::Object(map) = value else { panic!("{area}/{tag}.json is not an object") };
        for (english, translated) in map {
            let serde_json::Value::String(translated) = translated else { panic!("{area}/{tag}.json: {english:?} is not a string") };
            out.push((area.clone(), english, translated));
        }
    }
    out
}

#[test]
fn every_area_has_every_language_and_says_what_it_covers() {
    for area in areas() {
        for language in Language::TRANSLATED {
            assert!(area.join(format!("{}.json", language.tag())).is_file(), "{} has no {}", area.display(), language.tag());
        }
        assert!(area.join("files.txt").is_file(), "{} has no files.txt", area.display());
    }
}

#[test]
fn no_file_belongs_to_two_areas() {
    let mut seen: BTreeMap<String, String> = BTreeMap::new();
    for area in areas() {
        let name = area.file_name().unwrap().to_string_lossy().to_string();
        for file in lines_of(&area.join("files.txt")) {
            assert!(root().join(&file).is_file(), "{name} covers {file}, which does not exist");
            if let Some(other) = seen.insert(file.clone(), name.clone()) {
                panic!("{file} is in both {other} and {name}");
            }
        }
    }
}

/// `{name}` must survive translation: a translation that loses or adds one would show a hole, or a brace, at run time.
#[test]
fn every_translation_keeps_the_placeholders_of_its_english() {
    let mut wrong = Vec::new();
    for language in with_catalogs() {
        for (area, english, translated) in entries(language) {
            let key = english.rsplit('\u{4}').next().unwrap_or(&english);
            if placeholders(key) != placeholders(&translated) {
                wrong.push(format!("{area}/{}: {english:?} -> {translated:?}", language.tag()));
            }
            if translated.trim().is_empty() {
                wrong.push(format!("{area}/{}: {english:?} is empty", language.tag()));
            }
        }
    }
    assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
}

/// A translation that is the English again was forgotten. Short ones may well be the same (a name, "Social" in French): of three words
/// and more only names are and what German says alike, and of the shorter ones those of the app's cards never.
#[test]
fn no_translation_is_the_english_again() {
    const ALIKE: [&str; 4] = ["Hide Avatars Beyond", "Maximum Shown Avatars", "Orbiters - N4N0 · Setup", "Orbiters - N4N0 · Update"];
    const SHORT: [&str; 14] = [
        "Switching avatar…", "Public Avatars", "Found", "Your favorites", "You wore", "By {author}", "Equip", "Wearing", "Show", "Not now", "Talk with N4N0?", "Talk",
        "Take a 3D picture", "+1 Explorer point",
    ];
    let word = |w: &str| !w.contains('{') && w.chars().filter(|c| c.is_alphabetic()).count() > 1;
    let (mut same, mut short) = (Vec::new(), BTreeSet::<&str>::new());
    for language in Language::TRANSLATED {
        for (area, english, translated) in entries(language) {
            let text = english.rsplit('\u{4}').next().unwrap_or(&english);
            let listed = SHORT.iter().find(|s| **s == text);
            short.extend(listed);
            if translated == text && (listed.is_some() || text.split_whitespace().filter(|w| word(w)).count() > 2) && !ALIKE.contains(&text) {
                same.push(format!("{area}/{}: {text:?}", language.tag()));
            }
        }
    }
    assert!(same.is_empty(), "\n{}", same.join("\n"));
    assert_eq!(short.len(), SHORT.len(), "the app says no more than these of them: {short:?}");
}

/// Two areas giving one English text two translations: the glossary decides, or `tr_ctx` tells them apart. Which one showed would depend on the order of folders.
#[test]
fn one_english_text_has_one_translation() {
    let mut wrong = Vec::new();
    for language in with_catalogs() {
        let mut seen: BTreeMap<String, (String, String)> = BTreeMap::new();
        for (area, english, translated) in entries(language) {
            match seen.get(&english) {
                Some((other, was)) if *was != translated => wrong.push(format!("{}: {english:?} is {was:?} in {other} and {translated:?} in {area}", language.tag())),
                _ => {
                    seen.insert(english, (area, translated));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
}

/// A key of the furry English that is no text of the app would never show, and nobody would know: a typo, or a text reworded since.
#[test]
fn the_furry_english_translates_texts_the_app_has() {
    let known: BTreeSet<String> = entries(Language::Fr).into_iter().map(|e| e.1).collect();
    let unknown: Vec<String> = entries(Language::EnFurry).into_iter().filter(|(_, english, _)| !known.contains(english)).map(|(area, english, _)| format!("{area}: {english:?}")).collect();
    assert!(unknown.is_empty(), "\n{}", unknown.join("\n"));
}

/// The test the batches are held to.
#[test]
fn what_an_area_covers_is_wrapped_and_translated() {
    let mut known: BTreeMap<Language, BTreeSet<String>> = BTreeMap::new();
    for language in Language::TRANSLATED {
        known.insert(language, entries(language).into_iter().map(|e| e.1).collect());
    }
    let mut problems = Vec::new();
    for area in areas() {
        let name = area.file_name().unwrap().to_string_lossy().to_string();
        let allowed: BTreeSet<String> = lines_of(&area.join("allow.txt")).into_iter().collect();
        for file in lines_of(&area.join("files.txt")) {
            let scanned = scan_file(&root().join(&file));
            for literal in scanned.bare.iter().chain(&scanned.errors) {
                if !allowed.contains(literal.text.as_str()) {
                    problems.push(format!("{file}:{}: not wrapped: {:?}", literal.line, literal.text));
                }
            }
            for literal in scanned.keys.iter().filter(|l| !l.context) {
                for language in Language::TRANSLATED {
                    if !known[&language].contains(&literal.text) {
                        problems.push(format!("{file}:{}: no {} for {:?} (add it to catalog/{name}/{}.json)", literal.line, language.tag(), literal.text, language.tag()));
                    }
                }
            }
            // A text with a context: under its context, or the text alone, which `tr_ctx` falls back on.
            for literal in &scanned.keys {
                let Some(context) = &literal.in_context else { continue };
                let keyed = format!("{context}\u{4}{}", literal.text);
                for language in Language::TRANSLATED {
                    if !known[&language].contains(&keyed) && !known[&language].contains(&literal.text) {
                        problems.push(format!("{file}:{}: no {} for {:?} in the context {context:?} (add it to catalog/{name}/{}.json)", literal.line, language.tag(), literal.text, language.tag()));
                    }
                }
            }
        }
    }
    assert!(problems.is_empty(), "{} problems:\n{}", problems.len(), problems.join("\n"));
}

/// Every file of the app, with text a person reads, is covered by an area: a new file with text cannot slip past the rest of this.
/// Wrapped text counts too (batch 1214 review): a file whose texts are all in `tr` but that no area lists was never checked for
/// translations, and a translation lost from a catalog showed in English with no failure.
#[test]
fn every_file_with_text_is_covered() {
    let covered: BTreeSet<String> = areas().iter().flat_map(|a| lines_of(&a.join("files.txt"))).collect();
    let mut files = Vec::new();
    rust_files(&root().join("crates"), &mut files);
    let left: Vec<String> = files
        .iter()
        .filter_map(|path| {
            let scanned = scan_file(path);
            let count = scanned.bare.len() + scanned.errors.len() + scanned.keys.len();
            (count > 0 && !covered.contains(&scanned.file) && !not_shown(&scanned.file)).then(|| format!("{}: {count}", scanned.file))
        })
        .collect();
    assert!(left.is_empty(), "{} files left:\n{}", left.len(), left.join("\n"));
}

/// `mark` and `tr` take literals only: a key the scan cannot read could not be checked.
#[test]
fn the_reader_tells_text_from_code() {
    for text in ["Settings", "Worlds in 3D", "Press {key} to start", "Hide tiles", "Can't reach Orbiters.", "Loading…", "Sound in VR", "3D picture of people", "Try again", "THE WEEKND FROM SOMEWHERE ELSE", "Saving...", "{} avatars", "conflicts with {}", "{n} pictures", " friends", "{a} in {b}"] {
        assert!(looks_like_text(text), "{text:?} is text");
    }
    for text in ["", "{}", "{} {}", "foo_bar", "maxWidth", "file.png", "a/b/c", "https://orbiters.cc/x", "n4n0/calls", "wrld_123", "VRCX", "orbit-wheel", "--hidden", "VRChat", "N4N0", "\u{E000}", "-1", "x", "en-US", "application/json", "{a}/{b}.json", "C:\\Users", "{} ms", "{key}.small-hide", "{w}x{h}"] {
        assert!(!looks_like_text(text), "{text:?} is not text");
    }
    let source = r##"
        // "A comment"
        /// "A doc comment"
        #[serde(rename = "An attribute")]
        fn f() {
            println!("A log line");
            let a = "Shown text";
            let b = tr("Wrapped text");
            let c = tr!("Wrapped {x} text", x = 1);
            let d = mark("Marked text");
            let e = std::env::var("AN_ENV_VAR");
            let f = r#"Raw text shown"#;
            let g = tr_ctx("A context", "With a context");
            write!(f, "A display says it");
            write!(out, "To a file");
            let h = "Line marked"; // i18n: not shown
            let i = Id::new("An id");
            let j = 'x';
            let k: &'static str = "Static text";
            let l = format!("Formatted {} text", 1);
            let m = foo("Argument text", bar("Nested text"));
            widgets::field(ui, "A label", Some("About it"), 1.0, |ui| {});
            feedback::error(ui, "A widget called error");
            error!("A log called error");
            bail!("An error");
            let n = thing().context("Another error")?;
            let o = Thing { field: tr("A wrapped field"), other: tr!("A wrapped {x} field", x = 1), id: Id::new("A field's id"), said: "A bare field" };
            let p = "A line that \
                     goes on";
        }
        #[cfg(test)]
        mod tests { fn t() { let x = "Test text"; } }
        fn after() { let z = "After tests"; }
    "##;
    let found = literals(source);
    let shown: Vec<&str> = found.iter().filter(|l| !l.key).map(|l| l.text.as_str()).collect();
    assert_eq!(shown, ["Shown text", "Raw text shown", "A display says it", "Static text", "Formatted {} text", "Argument text", "Nested text", "A label", "About it", "A widget called error", "An error", "Another error", "A bare field", "A line that goes on", "After tests"]);
    let errors: Vec<&str> = found.iter().filter(|l| l.error).map(|l| l.text.as_str()).collect();
    assert_eq!(errors, ["A display says it", "An error", "Another error"], "counted apart");
    let contexts: Vec<(&str, &str)> = found.iter().filter_map(|l| l.in_context.as_deref().map(|c| (c, l.text.as_str()))).collect();
    assert_eq!(contexts, [("A context", "With a context")], "a text is checked under its context");
    let keys: Vec<&str> = found.iter().filter(|l| l.key && !l.context).map(|l| l.text.as_str()).collect();
    assert_eq!(keys, ["Wrapped text", "Wrapped {x} text", "Marked text", "A wrapped field", "A wrapped {x} field"], "a context is not a key on its own");
    // The same source checked out with CRLF reads the same: a key with a continued line is one key, as rustc reads it.
    let crlf: Vec<String> = literals(&source.replace('\n', "\r\n")).into_iter().map(|l| l.text).collect();
    assert_eq!(crlf, found.iter().map(|l| l.text.clone()).collect::<Vec<_>>());
}
