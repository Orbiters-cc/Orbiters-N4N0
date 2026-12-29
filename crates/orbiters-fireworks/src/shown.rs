//! The fireworks the app shows on New Year's Day: the ones chosen, a file each in `shown/`. To choose another, put its file there and its
//! line here.
use crate::{Kind, Variant};
use std::sync::LazyLock;

macro_rules! files {
    ($folder:literal, $($id:literal),+ $(,)?) => { &[$(($id, include_str!(concat!("../shown/", $folder, "/", $id, ".wgsl")))),+] };
}

const CLOSINGS: &[(&str, &str)] = files!("closing", "menu-in-sparks", "peony", "cat-that-winks", "midnight-strikes", "dandelions", "paw-parade");
const BACKGROUNDS: &[(&str, &str)] = files!("background", "colour-turns", "golden-rain", "great-slow-one", "long-exposure", "the-year", "orbital-saturn");

fn read(kind: Kind, files: &[(&str, &str)]) -> Vec<Variant> {
    // (One that cannot be read is left out: a test reads them all.)
    files.iter().filter_map(|(id, text)| Variant::read(id, "", kind, text).ok()).collect()
}

/// What a menu in the headset closes with.
pub fn closings() -> &'static [Variant] {
    static ALL: LazyLock<Vec<Variant>> = LazyLock::new(|| read(Kind::Closing, CLOSINGS));
    &ALL
}

/// What rises over the window's background.
pub fn backgrounds() -> &'static [Variant] {
    static ALL: LazyLock<Vec<Variant>> = LazyLock::new(|| read(Kind::Background, BACKGROUNDS));
    &ALL
}

/// One of `of`, by chance, and another than `last`.
pub fn another(last: Option<usize>, of: usize, chance: u32) -> usize {
    let of = of.max(1);
    match last {
        Some(last) if of > 1 => (last + 1 + chance as usize % (of - 1)) % of,
        _ => chance as usize % of,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_one_of_them_can_be_read() {
        assert_eq!((closings().len(), backgrounds().len()), (CLOSINGS.len(), BACKGROUNDS.len()));
        assert!(closings().iter().all(|v| v.secs <= crate::LONGEST));
        for (kind, files) in [(Kind::Closing, CLOSINGS), (Kind::Background, BACKGROUNDS)] {
            for (id, text) in files {
                if let Err(e) = Variant::read(id, "", kind, text) {
                    panic!("{e}");
                }
            }
        }
    }

    #[test]
    fn none_comes_twice_in_a_row() {
        for of in 2..9 {
            for last in 0..of {
                let seen: std::collections::HashSet<_> = (0..100).map(|c| another(Some(last), of, c)).collect();
                assert!(!seen.contains(&last) && seen.len() == of - 1, "{last} of {of}: {seen:?}");
            }
        }
        assert_eq!((another(Some(0), 1, 7), another(None, 0, 7)), (0, 0));
    }
}
