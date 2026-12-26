//! Compiles and compresses every `catalog/<area>/<language>.json` into:
//! - ONE deflate-compressed shared English keys blob (`keys.deflate`: `k0\0k1\0...`), and
//! - ONE deflate-compressed values blob per language (`values-<lang>.deflate`: `v0\0v1\0...`, aligned by key index).
//!
//! Deduplicating English keys across the languages avoids embedding the same ~10k English strings once a language
//! (~4.14 MB of raw JSON -> ~0.75 MB total embedded per binary). At runtime, each process inflates at most the shared
//! keys buffer once and the single active non-English language's values buffer once, slicing `&'static str` entries
//! directly from those two contiguous buffers (zero `serde_json::Value` tree, zero per-string `Box::leak`).

use flate2::write::DeflateEncoder;
use flate2::Compression;
use std::collections::{BTreeMap, BTreeSet};
use std::io::Write as _;
use std::path::Path;

const LANGUAGES: [&str; 10] = ["ja", "fr", "es", "pt-BR", "ko", "pl", "zh-Hans", "ru", "de", "en-x-furry"];

fn deflate(bytes: &[u8]) -> Vec<u8> {
    let mut encoder = DeflateEncoder::new(Vec::new(), Compression::best());
    encoder.write_all(bytes).unwrap();
    encoder.finish().unwrap()
}

fn main() {
    let root = Path::new(&std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("catalog");
    let out_dir = Path::new(&std::env::var("OUT_DIR").unwrap()).to_path_buf();
    println!("cargo:rerun-if-changed={}", root.display());

    let mut areas: Vec<_> = std::fs::read_dir(&root)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    areas.sort();

    for area in &areas {
        println!("cargo:rerun-if-changed={}", area.display());
    }

    let mut per_lang: Vec<(&str, BTreeMap<String, String>)> = Vec::with_capacity(LANGUAGES.len());
    let mut all_keys: BTreeSet<String> = BTreeSet::new();

    for language in LANGUAGES {
        let mut merged: BTreeMap<String, String> = BTreeMap::new();
        for area in &areas {
            let file = area.join(format!("{language}.json"));
            if !file.is_file() {
                continue;
            }
            println!("cargo:rerun-if-changed={}", file.display());
            let text = std::fs::read_to_string(&file).unwrap_or_else(|e| panic!("could not read {}: {e}", file.display()));
            let Ok(serde_json::Value::Object(entries)) = serde_json::from_str::<serde_json::Value>(&text) else {
                // Invalid JSON is caught by `tests/coverage.rs`; skip here rather than breaking the build.
                continue;
            };
            for (english, translated) in entries {
                if let serde_json::Value::String(translated) = translated {
                    if !translated.is_empty() {
                        assert!(!english.contains('\0'), "NUL in key in {}", file.display());
                        assert!(!translated.contains('\0'), "NUL in value in {}", file.display());
                        all_keys.insert(english.clone());
                        merged.insert(english, translated);
                    }
                }
            }
        }
        per_lang.push((language, merged));
    }

    let keys_ordered: Vec<&String> = all_keys.iter().collect();
    let mut raw_keys = Vec::new();
    for (i, k) in keys_ordered.iter().enumerate() {
        if i > 0 {
            raw_keys.push(0);
        }
        raw_keys.extend_from_slice(k.as_bytes());
    }
    let keys_path = out_dir.join("catalog-keys.deflate");
    std::fs::write(&keys_path, deflate(&raw_keys)).unwrap();

    let mut generated = format!(
        "pub const CATALOG_KEYS_BLOB: &[u8] = include_bytes!({:?});\npub const CATALOG_VALUES_BLOBS: &[(&str, &[u8])] = &[\n",
        keys_path.display().to_string()
    );
    for (language, merged) in per_lang {
        let mut raw_vals = Vec::new();
        for (i, k) in keys_ordered.iter().enumerate() {
            if i > 0 {
                raw_vals.push(0);
            }
            if let Some(v) = merged.get(*k) {
                raw_vals.extend_from_slice(v.as_bytes());
            }
        }
        let val_path = out_dir.join(format!("catalog-values-{language}.deflate"));
        std::fs::write(&val_path, deflate(&raw_vals)).unwrap();
        generated.push_str(&format!(
            "    ({language:?}, include_bytes!({:?}) as &[u8]),\n",
            val_path.display().to_string()
        ));
    }
    generated.push_str("];\n");
    std::fs::write(out_dir.join("catalogs.rs"), generated).unwrap();
}
