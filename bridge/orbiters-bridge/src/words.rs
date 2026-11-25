//! What the person reads of the bridge's (Settings' log of it, its problems), in the languages of the app's: `catalog/<language>.json`.
//! What agents read is English, and is in none of them.

/// `orbiters_i18n::add`'s.
pub const CATALOGS: orbiters_i18n::Own = &[
    ("ja", include_str!("../catalog/ja.json")),
    ("fr", include_str!("../catalog/fr.json")),
    ("es", include_str!("../catalog/es.json")),
    ("pt-BR", include_str!("../catalog/pt-BR.json")),
];

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{BTreeMap, BTreeSet};

    /// Every text wrapped in the sources is in each catalog, with the same `{names}`, and nothing else is.
    #[test]
    fn every_text_is_in_every_language() {
        let mut said = BTreeSet::new();
        let wrapped = regex::Regex::new(r#"\btr!?\(\s*"((?:[^"\\]|\\.)*)""#).unwrap();
        for file in std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/src")).unwrap().flatten().filter(|f| f.path().extension().is_some_and(|e| e == "rs") && f.file_name() != "words.rs") {
            let text = std::fs::read_to_string(file.path()).unwrap();
            said.extend(wrapped.captures_iter(&text).map(|c| c[1].to_string()));
        }
        assert!(said.len() > 10, "{said:?}");
        for (tag, json) in CATALOGS {
            let there: BTreeMap<String, String> = serde_json::from_str(json).unwrap();
            assert_eq!(there.keys().cloned().collect::<BTreeSet<_>>(), said, "{tag}");
            for (english, translated) in there {
                assert_eq!(orbiters_i18n::placeholders(&english), orbiters_i18n::placeholders(&translated), "{tag}: {english}");
                assert!(!translated.trim().is_empty(), "{tag}: {english}");
            }
        }
    }

    #[test]
    fn the_bridge_s_texts_are_in_the_app_s_language() {
        orbiters_i18n::add(CATALOGS);
        orbiters_i18n::in_language(orbiters_i18n::Language::Fr, || assert_ne!(orbiters_i18n::tr("Paused by the hotkey."), "Paused by the hotkey."));
    }
}
