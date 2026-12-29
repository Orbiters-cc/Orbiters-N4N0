//! The fireworks the app shows on New Year's Day: the ones chosen, a file each in `shown/`. To choose another, put its file there and its
//! line here. Menus take the closings in turn, in this order; over the window's background there is one show, an evening of many parts.
use crate::{Kind, Variant};
use std::sync::LazyLock;

macro_rules! files {
    ($folder:literal, $($id:literal),+ $(,)?) => { &[$(($id, include_str!(concat!("../shown/", $folder, "/", $id, ".wgsl")))),+] };
}

const CLOSINGS: &[(&str, &str)] = files!("closing", "fireworks-in-bubbles", "paper-planes", "peony", "crackle-eggs");
/// The thanks message: the owner's mix, and the text alone for whoever asked for less motion.
const THANKS: &[(&str, &str)] = files!("thanks", "thanks", "thanks-calm");
const BACKGROUNDS: &[(&str, &str)] = files!("background", "new-year-evening");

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

/// The thanks message of the New Year; `calm`: without fireworks. (None only if its file could not be read: a test reads both.)
pub fn thanks(calm: bool) -> Option<&'static Variant> {
    static ALL: LazyLock<Vec<Variant>> = LazyLock::new(|| read(Kind::Thanks, THANKS));
    ALL.iter().find(|v| (v.id == "thanks-calm") == calm)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_one_of_them_can_be_read() {
        assert_eq!((closings().len(), backgrounds().len()), (CLOSINGS.len(), BACKGROUNDS.len()));
        assert!(closings().iter().all(|v| v.secs <= crate::LONGEST));
        for (kind, files) in [(Kind::Closing, CLOSINGS), (Kind::Background, BACKGROUNDS), (Kind::Thanks, THANKS)] {
            for (id, text) in files {
                if let Err(e) = Variant::read(id, "", kind, text) {
                    panic!("{e}");
                }
            }
        }
    }

    /// The owner's choice of 29 December 2026, in its order.
    #[test]
    fn the_chosen_ones_in_their_order() {
        assert_eq!(closings().iter().map(|v| v.id.as_str()).collect::<Vec<_>>(), ["fireworks-in-bubbles", "paper-planes", "peony", "crackle-eggs"]);
        assert_eq!(backgrounds().iter().map(|v| v.id.as_str()).collect::<Vec<_>>(), ["new-year-evening"]);
    }

    /// Both can be read long enough; the calm one has no shell that could rise and no spark beside its letters.
    #[test]
    fn the_message_can_be_read_with_and_without_fireworks() {
        let [whole, calm] = [false, true].map(|c| thanks(c).expect("a message"));
        assert!(whole.id != calm.id && whole.extra > 0 && (calm.extra, calm.trail, calm.puffs) == (0, 0, 0));
        for v in [whole, calm] {
            assert!(v.word[1] - v.word[0] >= 1.4 && v.lines[1] - v.lines[0] >= 8.0, "{}", v.id);
        }
    }
}
