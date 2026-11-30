//! People's names as the owner says them (batch 1130 K: "<friend> isn't on your list", of a friend who was online). A
//! VRChat display name is often not plain letters: small capitals (ᴋɪʀᴀ), full-width letters (Ｋｉｒａ), letters of other
//! scripts that look Latin (Cyrillic а, е, о), mathematical or circled letters, accents, symbols between the letters. Said
//! aloud or typed, it is plain "kira". Both are folded here to the same plain words ([`fold`]) and compared whole, by
//! their start, inside, or (for a slip of speech or typing) a letter or two apart; what is not sure is a "did you mean",
//! never a pick ([`find`]).

/// A letter that looks like a Latin one, as that letter (lower case); `None`: none known.
fn look_alike(c: char) -> Option<char> {
    let u = c as u32;
    // Full-width ASCII.
    if (0xFF01..=0xFF5E).contains(&u) {
        return char::from_u32(u - 0xFEE0).map(|c| c.to_ascii_lowercase());
    }
    // Circled letters and digits.
    if (0x24B6..=0x24CF).contains(&u) {
        return char::from_u32('a' as u32 + u - 0x24B6);
    }
    if (0x24D0..=0x24E9).contains(&u) {
        return char::from_u32('a' as u32 + u - 0x24D0);
    }
    // Mathematical letters (bold, italic, script, fraktur, double-struck, sans-serif, monospace): 52 a style, A-Z then a-z.
    if (0x1D400..=0x1D6A3).contains(&u) {
        let i = (u - 0x1D400) % 52;
        return char::from_u32('a' as u32 + i % 26);
    }
    // Mathematical digits.
    if (0x1D7CE..=0x1D7FF).contains(&u) {
        return char::from_u32('0' as u32 + (u - 0x1D7CE) % 10);
    }
    Some(match c {
        // Small capitals.
        'ᴀ' => 'a', 'ʙ' => 'b', 'ᴄ' => 'c', 'ᴅ' => 'd', 'ᴇ' => 'e', 'ꜰ' => 'f', 'ɢ' => 'g', 'ʜ' => 'h', 'ɪ' => 'i', 'ᴊ' => 'j', 'ᴋ' => 'k',
        'ʟ' => 'l', 'ᴍ' => 'm', 'ɴ' => 'n', 'ᴏ' => 'o', 'ᴘ' => 'p', 'ǫ' => 'q', 'ʀ' => 'r', 'ꜱ' => 's', 'ᴛ' => 't', 'ᴜ' => 'u', 'ᴠ' => 'v',
        'ᴡ' => 'w', 'ʏ' => 'y', 'ᴢ' => 'z',
        // Cyrillic that reads Latin.
        'а' | 'А' => 'a', 'в' | 'В' => 'b', 'с' | 'С' => 'c', 'е' | 'Е' | 'ё' | 'Ё' => 'e', 'н' | 'Н' => 'h', 'і' | 'І' => 'i', 'ј' | 'Ј' => 'j',
        'к' | 'К' => 'k', 'м' | 'М' => 'm', 'о' | 'О' => 'o', 'р' | 'Р' => 'p', 'ѕ' | 'Ѕ' => 's', 'т' | 'Т' => 't', 'у' | 'У' => 'y',
        'х' | 'Х' => 'x',
        // Greek that reads Latin.
        'α' | 'Α' => 'a', 'β' | 'Β' => 'b', 'ε' | 'Ε' => 'e', 'η' | 'Η' => 'h', 'ι' | 'Ι' => 'i', 'κ' | 'Κ' => 'k', 'μ' | 'Μ' => 'm',
        'ν' | 'Ν' => 'n', 'ο' | 'Ο' => 'o', 'ρ' | 'Ρ' => 'p', 'τ' | 'Τ' => 't', 'υ' | 'Υ' => 'u', 'χ' | 'Χ' => 'x', 'ζ' | 'Ζ' => 'z',
        // Latin letters the folding of accents leaves.
        'ø' | 'Ø' => 'o', 'ł' | 'Ł' => 'l', 'đ' | 'Đ' => 'd', 'ß' => 's', 'æ' | 'Æ' => 'a', 'œ' | 'Œ' => 'o', 'ı' => 'i',
        _ => return None,
    })
}

/// `name`'s words, plain: look-alike letters as the Latin ones, accents off, lower case; everything that is not a letter or
/// a digit (symbols, punctuation, emoji, spaces) separates words.
pub fn words(name: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut word = String::new();
    for c in name.chars() {
        let plain: Vec<char> = match look_alike(c) {
            Some(l) => vec![l],
            None => match orbiters_contracts::n4n0::unaccented(c) {
                Some(base) => base.to_lowercase().chars().collect(),
                None => c.to_lowercase().collect(),
            },
        };
        for p in plain {
            if p.is_alphanumeric() {
                word.push(p);
            } else if !word.is_empty() {
                out.push(std::mem::take(&mut word));
            }
        }
    }
    if !word.is_empty() {
        out.push(word);
    }
    out
}

/// `name` folded into one plain run of letters and digits ([`words`] joined).
pub fn fold(name: &str) -> String {
    words(name).concat()
}

/// How sure a name is the one said.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Fit {
    /// A letter or two apart: only ever a "did you mean".
    Close,
    /// Said inside it.
    Inside,
    /// Its start, or one of its words whole.
    Start,
    /// The same name.
    Whole,
}

/// Letters between `a` and `b` (insertions, removals, changes, two letters swapped), up to `most`; more is `most + 1`.
fn apart(a: &[char], b: &[char], most: usize) -> usize {
    if a.len().abs_diff(b.len()) > most {
        return most + 1;
    }
    let mut prev2: Vec<usize> = Vec::new();
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for i in 1..=a.len() {
        let mut row = vec![i; b.len() + 1];
        for j in 1..=b.len() {
            let cost = usize::from(a[i - 1] != b[j - 1]);
            row[j] = (prev[j] + 1).min(row[j - 1] + 1).min(prev[j - 1] + cost);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                row[j] = row[j].min(prev2[j - 2] + 1);
            }
        }
        prev2 = std::mem::replace(&mut prev, row);
    }
    prev[b.len()].min(most + 1)
}

/// How well `name` fits what was `said` (both as written), or not at all. Under three letters said, only a whole name.
pub fn fit(said: &str, name: &str) -> Option<Fit> {
    let (said_words, name_words) = (words(said), words(name));
    let (s, n) = (said_words.concat(), name_words.concat());
    if s.is_empty() || n.is_empty() {
        return None;
    }
    if s == n {
        return Some(Fit::Whole);
    }
    let long = s.chars().count() >= 3;
    if long && (n.starts_with(&s) || name_words.iter().any(|w| *w == s || w.starts_with(&s))) {
        return Some(Fit::Start);
    }
    if long && n.contains(&s) {
        return Some(Fit::Inside);
    }
    let sc: Vec<char> = s.chars().collect();
    let most = match sc.len() {
        0..=3 => return None,
        4..=6 => 1,
        _ => 2,
    };
    let whole = apart(&sc, &n.chars().collect::<Vec<_>>(), most) <= most;
    let a_word = name_words.iter().any(|w| w.chars().count() >= 4 && apart(&sc, &w.chars().collect::<Vec<_>>(), most) <= most);
    // A slip at the start of a longer name ("kria" for "Kira_VR").
    let start = n.chars().count() > sc.len() && apart(&sc, &n.chars().take(sc.len()).collect::<Vec<_>>(), most.min(1)) <= most.min(1);
    (whole || a_word || start).then_some(Fit::Close)
}

/// Who of `people` (id, name) was meant by `said`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Found<T> {
    /// The one.
    One(T),
    /// Several fit as well: the owner says which.
    Several(Vec<T>),
    /// Nobody fits for sure; these are close ("did you mean …?").
    Close(Vec<T>),
    Nobody,
}

/// The one of `people` that `said` names (its name as written), the best fit first: a whole name before a start, before a
/// part; several fitting as well are a question; close ones only a "did you mean" (at most five).
pub fn find<T: Clone>(said: &str, people: impl IntoIterator<Item = (T, impl AsRef<str>)>) -> Found<T> {
    let fits: Vec<(Fit, T)> = people.into_iter().filter_map(|(p, name)| fit(said, name.as_ref()).map(|f| (f, p))).collect();
    let Some(best) = fits.iter().map(|(f, _)| *f).max() else { return Found::Nobody };
    let top: Vec<T> = fits.into_iter().filter(|(f, _)| *f == best).map(|(_, p)| p).take(5).collect();
    match (best, top.len()) {
        (Fit::Close, _) => Found::Close(top),
        (_, 1) => Found::One(top.into_iter().next().unwrap()),
        _ => Found::Several(top),
    }
}

/// [`find`] for the assistant's model: the one's (id, name), or what to ask the owner (English, for the model).
pub fn pick<'a>(said: &str, people: impl IntoIterator<Item = (&'a str, &'a str)>, quoted: impl Fn(&str) -> String) -> Result<(String, String), String> {
    if fold(said).is_empty() {
        return Err("No name given: ask the owner who.".into()); // i18n: not shown
    }
    match find(said, people.into_iter().map(|(id, name)| ((id, name), name))) {
        Found::One((id, name)) => Ok((id.to_string(), name.to_string())),
        Found::Several(many) => {
            let names: Vec<String> = many.iter().map(|(_, n)| quoted(n)).collect();
            Err(format!("Several friends match {}: {}. Ask the owner which one.", quoted(said), names.join(", "))) // i18n: not shown
        }
        Found::Close(close) => {
            let names: Vec<String> = close.iter().map(|(_, n)| quoted(n)).collect();
            Err(format!("Nobody called exactly {}. Close: {}. Ask the owner \"did you mean …?\" with these names.", quoted(said), names.join(", "))) // i18n: not shown
        }
        Found::Nobody => Err(format!("Nobody called {} among the owner's friends here: ask who they meant.", quoted(said))), // i18n: not shown
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_written_in_other_letters_read_as_said() {
        for written in ["Kira", "KIRA", "ᴋɪʀᴀ", "Ｋｉｒａ", "Кіrа", "𝐊𝐢𝐫𝐚", "ⓚⓘⓡⓐ", "Kíra", "~*Kira*~", "k i r a"] {
            assert_eq!(fold(written), "kira", "{written}");
            assert_eq!(fit("kira", written), Some(Fit::Whole), "{written}");
        }
        assert_eq!(words("Moth ☾ Night"), ["moth", "night"]);
        assert_eq!(fold("ナノちゃん"), "ナノちゃん", "Japanese names stay as they are");
    }

    #[test]
    fn a_name_is_found_whole_by_its_start_inside_or_close_but_never_guessed() {
        let people = [("usr_1", "Kira"), ("usr_2", "Kirarin"), ("usr_3", "Sam Fox"), ("usr_4", "xXShadowWolfXx"), ("usr_5", "Nova_VR")];
        let find = |said: &str| find(said, people.iter().map(|(id, n)| (*id, *n)));
        assert_eq!(find("kira"), Found::One("usr_1"), "the whole name before a longer one that starts so");
        assert_eq!(find("fox"), Found::One("usr_3"), "a word of the name");
        assert_eq!(find("shadow wolf"), Found::One("usr_4"), "said inside");
        assert_eq!(find("nova"), Found::One("usr_5"));
        assert_eq!(find("kria"), Found::Close(vec!["usr_1", "usr_2"]), "a slip: did you mean");
        assert_eq!(find("Novaa"), Found::Close(vec!["usr_5"]));
        assert_eq!(find("kir"), Found::Several(vec!["usr_1", "usr_2"]), "two start so: asked");
        assert_eq!(find("bob"), Found::Nobody);
        assert_eq!(find("ki"), Found::Nobody, "two letters fit nothing but a whole name");
        let quoted = |s: &str| format!("\"{s}\"");
        assert!(pick("kria", people.iter().copied(), quoted).unwrap_err().contains("did you mean"));
        assert_eq!(pick("ᴋɪʀᴀ", people.iter().copied(), quoted), Ok(("usr_1".into(), "Kira".into())));
    }
}
