//! The labels worlds write on their control panels ("Pens", "Colliders", "Respawn Pickups"), translated by hand. One or two
//! words with no sentence round them are what the built-in translator does worst ("Pens" came out "Pensée", "Colliders"
//! "Collision", "Twilight" unchanged), so its answers were refused and the label stayed as it was. The same few words are on
//! most worlds' panels: these are shown at once, with no model.

use std::collections::HashMap;
use std::sync::LazyLock;

/// The columns after the English, as primary language tags.
const LANGUAGES: [&str; 4] = ["fr", "es", "pt", "ja"];

static LABELS: LazyLock<HashMap<String, [&'static str; 4]>> = LazyLock::new(|| {
    include_str!("../data/world-labels.tsv")
        .lines()
        .filter(|l| !l.starts_with('#'))
        .filter_map(|l| {
            let mut columns = l.split('\t');
            let english = columns.next()?.to_lowercase();
            let mut next = || columns.next();
            Some((english, [next()?, next()?, next()?, next()?]))
        })
        .collect()
});

/// `text`, an English panel label, in the language of `target`; `None` when it is not one of them.
pub fn label(text: &str, target: &str) -> Option<&'static str> {
    let target = crate::language::primary(target);
    let column = LANGUAGES.iter().position(|l| *l == target)?;
    if crate::language::guess(text).is_some_and(|l| l != "en") {
        return None;
    }
    LABELS.get(&text.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()).map(|row| row[column])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_label_has_its_four_languages() {
        let rows: Vec<_> = include_str!("../data/world-labels.tsv").lines().filter(|l| !l.starts_with('#')).collect();
        assert!(rows.len() > 100);
        for row in &rows {
            let columns: Vec<_> = row.split('\t').collect();
            assert!(columns.len() == 5 && columns.iter().all(|c| !c.is_empty() && c.trim() == *c), "{row:?}");
        }
        assert_eq!(LABELS.len(), rows.len(), "a label is there once");
    }

    #[test]
    fn a_control_panel_s_labels_are_known_whatever_their_case() {
        assert_eq!(label("Pens", "fr"), Some("Stylos"));
        assert_eq!(label("RESPAWN  PICKUPS", "fr-FR"), Some("Replacer les objets"));
        assert_eq!(label("Twilight", "pt-BR"), Some("Crepúsculo"));
        assert_eq!(label("Colliders", "ja"), Some("当たり判定"));
        assert_eq!(label("Pens", "de"), None);
        assert_eq!(label("Pens", "en"), None);
        assert_eq!(label("Pens and paper", "fr"), None);
    }
}
