//! A short world label must survive a trip back to the source language. All model calls run on the translator thread.
use crate::provider::{Batch, Failure, Item, Translator};
use std::borrow::Cow;
use std::collections::BTreeMap;
use unicode_segmentation::UnicodeSegmentation;

pub(crate) fn short(text: &str) -> bool {
    matches!(text.unicode_words().take(3).count(), 1 | 2)
}

/// Older forward results can seed a check, but only decisions in this namespace can paint a short world row.
pub(crate) fn cache_target<'a>(target: &'a str, text: &str, world: bool) -> Cow<'a, str> {
    if world && short(text) {
        format!("world-roundtrip-v1/{target}").into()
    } else {
        target.into()
    }
}

pub(crate) fn translate(
    model: &mut dyn Translator,
    batch: &Batch,
    world: bool,
    cached: &[Option<String>],
    each: &mut dyn FnMut(usize, String),
) -> Result<(), Failure> {
    if !world || !batch.lines.iter().any(|line| short(&line.text)) {
        return crate::addresses::translate_each(model, batch, each);
    }
    let mut unasked = Batch { target: batch.target.clone(), lines: Vec::new() };
    let mut indices = Vec::new();
    let mut reverse = BTreeMap::<String, Vec<(usize, String)>>::new();
    let mut forward = |i: usize, answer: String| {
        let line = &batch.lines[i];
        if !short(&line.text) || crate::core::same_text(&line.text, &answer) {
            each(i, answer);
        } else {
            // The local model uses English for an undetermined Latin source. If that is
            // also the target, a translation back into it cannot establish a different source.
            let source = line.source.as_deref().unwrap_or("en");
            if crate::language::primary(source) == crate::language::primary(&batch.target) || answer.trim().is_empty() {
                each(i, line.text.clone());
            } else {
                reverse.entry(source.to_owned()).or_default().push((i, answer));
            }
        }
    };
    for (i, line) in batch.lines.iter().enumerate() {
        if let Some(answer) = cached.get(i).and_then(Option::as_ref) {
            forward(i, answer.clone());
        } else {
            indices.push(i);
            unasked.lines.push(line.clone());
        }
    }
    if !indices.is_empty() {
        crate::addresses::translate_each(model, &unasked, &mut |i, text| {
            if let Some(&j) = indices.get(i) {
                forward(j, text);
            }
        })?;
    }
    for (source, rows) in reverse {
        let back =
            Batch { target: source.clone(), lines: rows.iter().map(|(_, text)| Item { text: text.clone(), source: Some(batch.target.clone()) }).collect() };
        crate::addresses::translate_each(model, &back, &mut |k, text| {
            if let Some((i, answer)) = rows.get(k) {
                let original = &batch.lines[*i].text;
                each(*i, if agrees(original, &text, &source) { answer } else { original }.clone());
            }
        })?;
    }
    Ok(())
}

/// [`agrees_as_read`], or with the reader's one look-alike put right: a full-width slash "／" between two words is read as the
/// katakana "ノ", which is drawn the same (batch 1209, Enzo's board: "プロデューサー／ディレクター" read "プロデューサーノディレクター",
/// its translation then never shown in a headset). Where the translation back writes a slash, a "ノ" read is taken as one.
fn agrees(original: &str, returned: &str, language: &str) -> bool {
    agrees_as_read(original, returned, language)
        || returned.contains(['/', '／']) && original.contains('ノ') && agrees_as_read(&original.replace('ノ', "/"), returned, language)
}

/// Keep the same words in the same order. No edit distance: a similar spelling can
/// describe an entirely different concept. Only English has an inflection rule here.
fn agrees_as_read(original: &str, returned: &str, language: &str) -> bool {
    fn words(s: &str) -> Vec<String> {
        s.unicode_words().map(|w| w.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()).collect()
    }
    let english = crate::language::primary(language) == "en";
    let same = |left: Vec<String>, right: Vec<String>| {
        let start = |s: &[String]| usize::from(english && s.len() > 1 && s[0] == "the");
        let (left, right) = (&left[start(&left)..], &right[start(&right)..]);
        !left.is_empty() && left.len() == right.len() && left.iter().zip(right).all(|(a, b)| a == b || english && (regular_form(a, b) || regular_form(b, a)))
    };
    if same(words(original), words(returned)) {
        return true;
    }
    // A hyphen or apostrophe sometimes divides a token in one reading only.
    let unpunctuated = |s: &str| {
        s.split_whitespace()
            .map(|w| w.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect::<String>())
            .filter(|w| !w.is_empty())
            .collect()
    };
    same(unpunctuated(original), unpunctuated(returned))
}

/// Regular English grammatical endings. Require the complete base; fuzzy
/// prefixes would allow a new noun such as "collision" to confirm "colliders".
fn regular_form(base: &str, form: &str) -> bool {
    if regular_plural(base, form) {
        return true;
    }
    if base.len() < 3 || !base.bytes().all(|c| c.is_ascii_lowercase()) {
        return false;
    }
    if let Some(stem) = base.strip_suffix('e') {
        return form.strip_suffix('d') == Some(base) || form.strip_suffix("ing") == Some(stem) || form.strip_suffix("ing") == Some(base);
    }
    if let Some(stem) = base.strip_suffix('y') {
        if stem.ends_with(|c: char| !"aeiou".contains(c)) {
            return form.strip_suffix("ied") == Some(stem) || form.strip_suffix("ing") == Some(base);
        }
    }
    let letters = base.as_bytes();
    let last = letters[letters.len() - 1];
    let penultimate = letters[letters.len() - 2];
    let stem = form.strip_suffix("ed").or_else(|| form.strip_suffix("ing"));
    let vowels = b"aeiou";
    if vowels.contains(&penultimate) && !b"aeiouwxy".contains(&last) && !vowels.contains(&letters[letters.len() - 3]) {
        if stem.and_then(|s| s.strip_suffix(char::from(last))) == Some(base) {
            return true;
        }
        if letters.iter().filter(|c| vowels.contains(c)).count() == 1 {
            return false;
        }
    }
    stem == Some(base)
}

/// Singular and regular plural, including consonant-y and sibilant endings.
/// Keep numbers and very short forms literal.
fn regular_plural(singular: &str, plural: &str) -> bool {
    if singular.len() < 3 || !singular.bytes().all(|c| c.is_ascii_lowercase()) {
        return false;
    }
    if let Some(base) = singular.strip_suffix('y') {
        if base.ends_with(|c: char| !"aeiou".contains(c)) {
            return plural.strip_suffix("ies") == Some(base);
        }
    }
    if singular.ends_with(['s', 'x', 'z']) || singular.ends_with("ch") || singular.ends_with("sh") {
        return plural.strip_suffix("es") == Some(singular);
    }
    plural.strip_suffix('s') == Some(singular)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Batch 1209: a slash read as "ノ" still agrees with a translation back that writes the slash; nothing else is let through by it.
    #[test]
    fn a_slash_read_as_no_agrees_with_its_translation_back() {
        assert!(agrees("プロデューサーノディレクター", "プロデューサー / ディレクター", "ja"));
        assert!(agrees("3Dモデラーノデザイナー", "3Dモデラー／デザイナー", "ja"));
        assert!(!agrees("プロデューサーノディレクター", "プロデューサー", "ja"));
        assert!(!agrees("プロデューサーノディレクター", "プロデューサー / デザイナー", "ja"));
        assert!(agrees("ノート", "ノート", "ja"));
        // A real "ノ" in a word is not a slash: with one back, nothing more agrees than before.
        assert!(!agrees("ノートノメモ", "ノート / メモ", "ja"));
    }
    /// Re-evaluate the measured provider answers with the exact production classifier.
    #[test]
    #[ignore = "requires a JSON recording of source, language, forward and reverse answers"]
    fn measured_short_source_decisions() {
        let path = std::env::var("ORBITERS_ROUNDTRIP_CASES").unwrap();
        let rows: Vec<[String; 4]> = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        for [source, lang, forward, back] in rows {
            let outcome = if crate::addresses::only(&source) {
                "address/code"
            } else if !short(&source) {
                "outside guard"
            } else if crate::core::same_text(&source, &forward) {
                "identical"
            } else if lang != "fr" && agrees(&source, &back, &lang) {
                "keep"
            } else {
                "reject"
            };
            println!("MEASURED {}", serde_json::to_string(&[source, lang, forward, back, outcome.to_owned()]).unwrap());
        }
    }

    #[test]
    fn short_sources_require_the_same_meaningful_words() {
        for (src, back) in [
            ("Chairs", "chair"),
            ("Rain", "The rain!"),
            ("Pickups", "Pickup"),
            ("Cities", "city"),
            ("Boxes", "box"),
            ("Live Now", "Live now"),
            ("Board", "Boarding"),
            ("Close", "Closed"),
            ("carry", "carried"),
            ("Stop", "Stopping"),
            ("Pick-ups", "Pickups"),
        ] {
            assert!(agrees(src, back, "en"));
        }
        for (src, back) in [
            ("Iwilignt", "He is"),
            ("Pens", "thought"),
            ("Ambience", "Ambition"),
            ("fo", "Fury"),
            ("Rain", "No rain"),
            ("Colliders", "Collision"),
            ("Respawn Pickups", "The Pickups"),
            ("Open", "Open later"),
            ("04", "4"),
            ("hop", "hoping"),
        ] {
            assert!(!agrees(src, back, "en"));
        }
        assert!(!agrees("les", "le", "fr"));
        assert!(!short("This is three") && !short("这是完整的一句话"));
    }

    #[test]
    fn historic_answers_need_one_reverse_read_and_rejections_are_cacheable() {
        struct Model(Vec<Batch>);
        impl Translator for Model {
            fn translate(&mut self, b: &Batch) -> Result<Vec<String>, Failure> {
                self.0.push(b.clone());
                Ok(b.lines
                    .iter()
                    .map(|l| {
                        match (b.target.as_str(), l.text.as_str()) {
                            ("fr", "Chairs") => "Chaise",
                            ("en", "Chaise") => "chair",
                            ("en", "Il est") => "He is",
                            ("fr", "See the board") => "Voir le tableau",
                            any => panic!("unexpected request {any:?}"),
                        }
                        .to_owned()
                    })
                    .collect())
            }
        }
        let mut model = Model(Vec::new());
        let keys = ["Iwilignt", "Chairs", "Twilight", "See the board"];
        let batch = Batch { target: "fr".into(), lines: keys.iter().map(|s| Item { text: (*s).into(), source: Some("en".into()) }).collect() };
        let mut out = vec![String::new(); 4];
        translate(&mut model, &batch, true, &[Some("Il est".into()), None, Some("Twilight".into()), None], &mut |i, text| out[i] = text).unwrap();
        assert_eq!(out, ["Iwilignt", "Chaise", "Twilight", "Voir le tableau"]);
        assert_eq!(model.0.len(), 2);
        let mut cache = crate::provider::Cache::default();
        for (i, key) in keys.iter().enumerate() {
            cache.put(&cache_target("fr", key, true), key, out[i].clone());
        }
        for (i, key) in keys.iter().enumerate() {
            assert_eq!(cache.get(&cache_target("fr", key, true), key), Some(&out[i]));
        }
    }
}
