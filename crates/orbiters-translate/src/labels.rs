//! The labels worlds write on their control panels ("Pens", "Colliders", "Respawn Pickups"), translated by hand. One or two
//! words with no sentence round them are what the built-in translator does worst ("Pens" came out "Pensée", "Colliders"
//! "Collision", "Twilight" unchanged), so its answers were refused and the label stayed as it was. The same few words are on
//! most worlds' panels: these are shown at once, with no model.

use std::collections::HashMap;
use std::sync::LazyLock;

/// The columns after the English, as primary language tags.
pub(crate) const LANGUAGES: [&str; 4] = ["fr", "es", "pt", "ja"];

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

/// The same labels from the Japanese, for a sign in Japanese: the first English label that has it.
static FROM_JAPANESE: LazyLock<HashMap<&'static str, (String, [&'static str; 4])>> = LazyLock::new(|| {
    let mut out = HashMap::new();
    for l in include_str!("../data/world-labels.tsv").lines().filter(|l| !l.starts_with('#')) {
        if let [english, fr, es, pt, ja] = l.split('\t').collect::<Vec<_>>()[..] {
            out.entry(ja).or_insert_with(|| (english.to_owned(), [fr, es, pt, ja]));
        }
    }
    out
});

/// `text`, a label of worlds or of the app's own, in the language of `target`; `None` when it is not known.
pub fn label(text: &str, target: &str) -> Option<&'static str> {
    listed(text, target).or_else(|| of_the_app(text, target)).or_else(|| from_japanese(text, target))
}

/// The app's own catalogs, translated by hand too: many of its short labels are other menus' as well ("Show more", "Reset").
fn of_the_app(text: &str, target: &str) -> Option<&'static str> {
    // The catalogs' labels are a set to measure the translator on, once they are not looked up.
    #[cfg(test)]
    if std::env::var_os("ORBITERS_NO_CATALOG").is_some() {
        return None;
    }
    let language = orbiters_i18n::normalize(target).filter(|l| *l != orbiters_i18n::Language::En)?;
    if text.len() > 40 || !text.is_ascii() || !text.contains(|c: char| c.is_ascii_alphabetic()) || text.split_whitespace().count() > 3 {
        return None;
    }
    let sentence = {
        let low = text.trim().to_ascii_lowercase();
        low[..1].to_ascii_uppercase() + &low[1..]
    };
    let found = [text.trim(), &sentence].into_iter().find_map(|t| orbiters_i18n::translated(language, t));
    found.filter(|t| !t.contains('{'))
}

fn from_japanese(text: &str, target: &str) -> Option<&'static str> {
    if text.is_ascii() {
        return None;
    }
    let (english, row) = FROM_JAPANESE.get(text.trim())?;
    let target = crate::language::primary(target);
    if target == "en" { Some(english) } else { LANGUAGES.iter().position(|l| *l == target && target != "ja").map(|i| row[i]) }
}

/// `text`, one of the listed English labels, in the language of `target`.
pub(crate) fn listed(text: &str, target: &str) -> Option<&'static str> {
    let target = crate::language::primary(target);
    let column = LANGUAGES.iter().position(|l| *l == target)?;
    if crate::language::guess(text).is_some_and(|l| l != "en") {
        return None;
    }
    LABELS.get(&text.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()).map(|row| row[column])
}

/// `text` with each word the reader got one thin letter wrong in put right: "Collders", "Chalrs" and "Plckups" of a far board are
/// "Colliders", "Chairs" and "Pickups". Only a word of six letters or more the lists do not have, that one "i" or "l" more, less
/// or taken for the other makes a word of theirs, and only one.
pub(crate) fn respelled(text: &str) -> String {
    text.split(' ').map(|w| thin_letter_right(w).unwrap_or_else(|| w.to_owned())).collect::<Vec<_>>().join(" ")
}

fn thin_letter_right(word: &str) -> Option<String> {
    if word.len() < 6 || !word.bytes().all(|b| b.is_ascii_alphabetic()) { return None; }
    let low = word.to_ascii_lowercase();
    let known = |w: &str| LABELS.contains_key(w) || crate::phrases::is_listed(w) || w.strip_suffix('s').is_some_and(|w| LABELS.contains_key(w) || crate::phrases::is_listed(w));
    if known(&low) { return None; }
    let mut found: Vec<String> = Vec::new();
    let mut offer = |w: String| if known(&w) && !found.contains(&w) { found.push(w) };
    for at in 0..=low.len() {
        for thin in ["i", "l"] {
            offer(format!("{}{thin}{}", &low[..at], &low[at..]));
            if at < low.len() && matches!(&low[at..=at], "i" | "l" | "j") {
                offer(format!("{}{thin}{}", &low[..at], &low[at + 1..]));
            }
        }
    }
    let [right] = &found[..] else { return None };
    let capitals = word.bytes().skip(1).all(|b| b.is_ascii_uppercase());
    Some(if capitals { right.to_uppercase() } else if word.starts_with(|c: char| c.is_ascii_uppercase()) { format!("{}{}", right[..1].to_uppercase(), &right[1..]) } else { right.clone() })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_thin_letter_misread_in_a_far_label_is_put_right() {
        for (read, meant) in [("Collders", "Colliders"), ("Coliders", "Colliders"), ("Chalrs", "Chairs"), ("Plckups", "Pickups"), ("Amblence", "Ambience"), ("Respawn Plckups", "Respawn Pickups")] {
            assert_eq!(respelled(read), meant);
        }
        for as_it_is in ["Colliders", "Zorblax", "Ran", "Coders", "Plokups", "Mirror On"] {
            assert_eq!(respelled(as_it_is), as_it_is);
        }
    }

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
