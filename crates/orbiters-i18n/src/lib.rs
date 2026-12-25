//! What Orbiters - N4N0 says, in the languages of the Orbiters website (`backend/src/i18n/locales.js`). The English text is the key: `tr("Save")`
//! looks it up in the language now, and anything without a translation stays English. Text with values in it names them:
//! `tr!("Starting in {seconds}", seconds = n)`; a translation has the same `{names}` and may put them anywhere.
//!
//! The translations are `catalog/<area>/<language>.json`, each a flat `{ "English": "translation" }`, embedded when this crate is built. An
//! area is one folder, so areas translated side by side touch separate files. `tests/coverage.rs` fails on text a person sees that is
//! not translated, in the files an area says it covers. See `reports/i18n/BATCH-BRIEF.md`.
//!
//! The language is set from outside (`orbiters-desktop`'s `language` module follows the account and this computer). It is read for every text
//! drawn, so nothing needs a restart to change language: what is drawn next is in the new one.

use std::cell::Cell;
use std::collections::HashMap;
use std::fmt::Display;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::OnceLock;

/// A language of this app: the website's eight, Russian, German and the furry English. Its tag is the one the website stores and sends.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u8)]
pub enum Language {
    En,
    Ja,
    Fr,
    Es,
    PtBr,
    Ko,
    Pl,
    ZhHans,
    Ru,
    De,
    /// English as furries say it: a voice of its own, not a language. A text it has no words for is the English one, and only a person picks it
    /// ([`Language::of_computer`]). Outside this app it is English ([`Language::plain`]).
    EnFurry,
}

impl Language {
    pub const ALL: [Language; 11] = [
        Language::En,
        Language::Ja,
        Language::Fr,
        Language::Es,
        Language::PtBr,
        Language::Ko,
        Language::Pl,
        Language::ZhHans,
        Language::Ru,
        Language::De,
        Language::EnFurry,
    ];
    /// Those with every text translated: English is the text itself, and the furry one may leave texts in English.
    pub const TRANSLATED: [Language; 9] =
        [Language::Ja, Language::Fr, Language::Es, Language::PtBr, Language::Ko, Language::Pl, Language::ZhHans, Language::Ru, Language::De];

    /// Its tag, as the website has it (`pt-BR`).
    pub const fn tag(self) -> &'static str {
        match self {
            Language::En => "en",
            Language::Ja => "ja",
            Language::Fr => "fr",
            Language::Es => "es",
            Language::PtBr => "pt-BR",
            Language::Ko => "ko",
            Language::Pl => "pl",
            Language::ZhHans => "zh-Hans",
            Language::Ru => "ru",
            Language::De => "de",
            Language::EnFurry => "en-x-furry",
        }
    }

    /// Its name in itself, whatever the language now: who cannot read the menu can still find their own.
    pub const fn native_name(self) -> &'static str {
        match self {
            Language::En => "English",
            Language::Ja => "日本語",
            Language::Fr => "Français",
            Language::Es => "Español",
            Language::PtBr => "Português (Brasil)",
            Language::Ko => "한국어",
            Language::Pl => "Polski",
            Language::ZhHans => "简体中文",
            Language::Ru => "Русский",
            Language::De => "Deutsch",
            Language::EnFurry => "English (furry)",
        }
    }

    /// The language others know it by: English for the furry one. For what leaves the app (the account, what a translation is made into, statistics) and
    /// for texts that are not in these catalogs.
    pub const fn plain(self) -> Language {
        match self {
            Language::EnFurry => Language::En,
            language => language,
        }
    }

    /// The language of a computer whose system says `tag`: as [`normalize`], but never the furry one, which only a person picks.
    pub fn of_computer(tag: &str) -> Option<Language> {
        normalize(tag).map(Language::plain)
    }

    /// Whether the avatar's own screen can draw it: a 256-glyph atlas of Latin and Cyrillic letters (`contracts/Docs/n4n0.md`, Glyphs), where Japanese, Korean
    /// and Chinese would come out as `?`. Polish loses the accents the atlas lacks there (`n4n0::fold`) and stays readable; Russian and German have all their letters.
    pub const fn on_avatar_screen(self) -> bool {
        !matches!(self, Language::Ja | Language::Ko | Language::ZhHans)
    }

    fn from_index(i: u8) -> Language {
        Language::ALL.get(i as usize).copied().unwrap_or(Language::En)
    }
}

/// The supported language for a tag in any common spelling (`ja-JP`, `pt_BR`, `es-419`), as the website normalizes it: a regional
/// variant shares its language's translation, and European Portuguese readers get the Brazilian one, readers of Traditional Chinese the Simplified. The furry English only by its own tag. `None` when it is not supported.
pub fn normalize(tag: &str) -> Option<Language> {
    let tag = tag.trim().replace('_', "-").to_ascii_lowercase();
    let tag = tag.split(['.', '@']).next().unwrap_or_default();
    let shaped = !tag.is_empty() && tag.len() <= 35 && {
        let mut parts = tag.split('-');
        let first = parts.next().unwrap_or_default();
        (2..=3).contains(&first.len()) && first.bytes().all(|b| b.is_ascii_lowercase()) && parts.all(|p| (1..=8).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_alphanumeric()))
    };
    if !shaped {
        return None;
    }
    match tag.split('-').next().unwrap_or_default() {
        "en" if tag == Language::EnFurry.tag() => Some(Language::EnFurry),
        "en" => Some(Language::En),
        "ja" => Some(Language::Ja),
        "fr" => Some(Language::Fr),
        "es" => Some(Language::Es),
        "pt" => Some(Language::PtBr),
        "ko" => Some(Language::Ko),
        "pl" => Some(Language::Pl),
        "zh" => Some(Language::ZhHans),
        "ru" => Some(Language::Ru),
        "de" => Some(Language::De),
        _ => None,
    }
}

static NOW: AtomicU8 = AtomicU8::new(Language::En as u8);
/// A language that stays whatever is chosen: a render in that language.
static PINNED: AtomicU8 = AtomicU8::new(NOT_PINNED);
const NOT_PINNED: u8 = u8::MAX;

thread_local! {
    static HERE: Cell<Option<Language>> = const { Cell::new(None) };
}

/// The language things are in now.
pub fn language() -> Language {
    if let Some(here) = HERE.with(Cell::get) {
        return here;
    }
    Language::from_index(NOW.load(Ordering::Relaxed))
}

/// Takes `language` from now on, on every thread. Whether that is a change.
pub fn set_language(language: Language) -> bool {
    let want = match PINNED.load(Ordering::Relaxed) {
        NOT_PINNED => language as u8,
        pinned => pinned,
    };
    NOW.swap(want, Ordering::Relaxed) != want
}

/// [`set_language`] for this thread alone, from now on: what a test's interface follows from its settings, so that tests run
/// side by side in one process do not change each other's language halfway through what they draw (green-main, batch 1214:
/// the overlay's tests at rest drew again, and pixel comparisons differed, whenever another test followed French settings).
/// Whether that is a change for this thread.
pub fn set_language_here(language: Language) -> bool {
    let want = match PINNED.load(Ordering::Relaxed) {
        NOT_PINNED => language,
        pinned => Language::from_index(pinned),
    };
    let was = self::language();
    HERE.with(|h| h.set(Some(want)));
    was != want
}

/// Stays in `language` whatever is set later (`--screenshot --language fr`).
pub fn pin_language(language: Language) {
    PINNED.store(language as u8, Ordering::Relaxed);
    NOW.store(language as u8, Ordering::Relaxed);
}

/// Runs `f` in `language`, on this thread alone: tests running side by side do not see each other's.
pub fn in_language<R>(language: Language, f: impl FnOnce() -> R) -> R {
    let was = HERE.with(|h| h.replace(Some(language)));
    let out = f();
    HERE.with(|h| h.set(was));
    out
}

// The compressed catalogs built in: one shared English keys blob and an aligned value blob for each language.
include!(concat!(env!("OUT_DIR"), "/catalogs.rs"));

/// Total embedded catalog size in bytes across the shared keys and all non-English languages.
pub fn embedded_bytes() -> usize {
    CATALOG_KEYS_BLOB.len() + CATALOG_VALUES_BLOBS.iter().map(|(_, bytes)| bytes.len()).sum::<usize>()
}

/// A program's own catalogs, beside those built in here: (language tag, its JSON).
pub type Own = &'static [(&'static str, &'static str)];

static OWN: OnceLock<Own> = OnceLock::new();

/// What this program says that is in no catalog here, translated (a program that is not of this repository): given once, before
/// anything is said.
pub fn add(own: Own) {
    let _ = OWN.set(own);
}

static KEYS: OnceLock<&'static str> = OnceLock::new();
static TABLES: [OnceLock<HashMap<&'static str, &'static str>>; Language::ALL.len()] = [const { OnceLock::new() }; Language::ALL.len()];

fn inflate_blob(compressed: &[u8], what: &str) -> String {
    use std::io::Read as _;
    let mut raw = String::new();
    let mut decoder = flate2::read::DeflateDecoder::new(compressed);
    if let Err(e) = decoder.read_to_string(&mut raw) {
        eprintln!("translations for {what} could not be inflated: {e}");
        raw.clear();
    }
    raw
}

fn shared_keys() -> &'static str {
    KEYS.get_or_init(|| Box::leak(inflate_blob(CATALOG_KEYS_BLOB, "keys").into_boxed_str()))
}

/// Whether `language`'s catalogue was read in this process: inflated once into a single leaked buffer. For the tests of what must not read one.
#[doc(hidden)]
pub fn is_read(language: Language) -> bool {
    TABLES[language as usize].get().is_some()
}

/// One language's texts, from every area: inflates the shared keys buffer once and the active language's values
/// buffer once, slicing `&'static str` keys and values directly from those contiguous buffers (zero `serde_json::Value`
/// tree for built-in catalogs, zero per-string `Box::leak`).
fn table(language: Language) -> Option<&'static HashMap<&'static str, &'static str>> {
    if language == Language::En {
        return None;
    }
    Some(TABLES[language as usize].get_or_init(|| {
        let keys = shared_keys();
        let vals_raw = CATALOG_VALUES_BLOBS
            .iter()
            .find(|(tag, _)| *tag == language.tag())
            .map(|(_, compressed)| inflate_blob(compressed, language.tag()))
            .unwrap_or_default();
        let vals: &'static str = Box::leak(vals_raw.into_boxed_str());
        let count = if keys.is_empty() { 0 } else { keys.bytes().filter(|&b| b == 0).count() + 1 };
        let mut table = HashMap::with_capacity(count);
        if !keys.is_empty() && !vals.is_empty() {
            for (english, translated) in keys.split('\0').zip(vals.split('\0')) {
                if !english.is_empty() && !translated.is_empty() {
                    table.insert(english, translated);
                }
            }
        }
        // Optional external program catalogs (JSON), packed into one single leaked buffer if present.
        let own = OWN.get().copied().unwrap_or_default();
        if !own.is_empty() {
            let mut own_raw = String::new();
            for (tag, json) in own.iter().copied().filter(|c| c.0 == language.tag()) {
                let Ok(serde_json::Value::Object(entries)) = serde_json::from_str::<serde_json::Value>(json) else {
                    eprintln!("translations for {tag} could not be read");
                    continue;
                };
                for (english, translated) in entries {
                    if let serde_json::Value::String(translated) = translated {
                        if !translated.is_empty() && !english.contains('\0') && !translated.contains('\0') {
                            own_raw.push_str(&english);
                            own_raw.push('\0');
                            own_raw.push_str(&translated);
                            own_raw.push('\0');
                        }
                    }
                }
            }
            if !own_raw.is_empty() {
                let leaked: &'static str = Box::leak(own_raw.into_boxed_str());
                let mut parts = leaked.split('\0');
                while let (Some(english), Some(translated)) = (parts.next(), parts.next()) {
                    if !english.is_empty() && !translated.is_empty() {
                        table.insert(english, translated);
                    }
                }
            }
        }
        table.shrink_to_fit();
        table
    }))
}

/// `english` in the language now, or itself where there is no translation. The answer lives as long as what it was given: a `&'static str`
/// stays one, so tables of labels can hold it.
pub fn tr<'a>(english: &'a str) -> &'a str {
    match table(language()) {
        Some(table) => table.get(english).copied().unwrap_or(english),
        None => english,
    }
}

/// The translation of `english` in `language`, `None` where the catalog has none.
pub fn translated(language: Language, english: &str) -> Option<&'static str> {
    table(language)?.get(english).copied()
}

/// The same for what reaches the avatar's own panel or live Screen text, in VRChat: a 256-glyph atlas with the accents of French, Spanish and Portuguese and no Japanese,
/// Korean or Chinese ([`Language::on_avatar_screen`]), so those would come out there as nothing or `?`. English for them, for that place alone.
pub fn tr_latin<'a>(english: &'a str) -> &'a str {
    if language().on_avatar_screen() {
        tr(english)
    } else {
        english
    }
}

/// The separator between a context and the text in a catalog's key (gettext's).
const CONTEXT: char = '\u{4}';

/// The same where one English word needs two translations: a key of `context` and `english` together, written `"context\u0004english"` in a
/// catalog. English needs nothing for it. Falls back on the text with no context, then English.
pub fn tr_ctx<'a>(context: &str, english: &'a str) -> &'a str {
    if let Some(table) = table(language()) {
        if let Some(found) = table.get(format!("{context}{CONTEXT}{english}").as_str()) {
            return found;
        }
    }
    tr(english)
}

/// The English keys a language's translations came from, each translation with all the keys that have it, plain keys first and in order, context left out.
fn english_of_table(language: Language) -> Option<&'static HashMap<&'static str, Vec<&'static str>>> {
    static TABLES: [OnceLock<HashMap<&'static str, Vec<&'static str>>>; Language::ALL.len()] = [const { OnceLock::new() }; Language::ALL.len()];
    let table = table(language)?;
    Some(TABLES[language as usize].get_or_init(|| {
        let mut sorted: Vec<(&&'static str, &&'static str)> = table.iter().collect();
        sorted.sort_by_key(|(english, _)| (english.contains(CONTEXT), **english));
        let mut back: HashMap<&'static str, Vec<&'static str>> = HashMap::new();
        for (english, translated) in sorted {
            let plain = english.rsplit(CONTEXT).next().unwrap_or(english);
            let keys = back.entry(*translated).or_default();
            if !keys.contains(&plain) {
                keys.push(plain);
            }
        }
        back
    }))
}

/// The English of a text already translated, for what must not change with the language: a widget's id (a button's label is what it is told apart by, and a
/// `Button::new(tr("Save"))` no longer has its English to give). What has no translation is itself. Two English texts with one translation give the first, so it is
/// not for comparing with a particular English text: see [`english_names_of`].
pub fn english_of(shown: &str) -> &str {
    english_of_table(language()).and_then(|back| back.get(shown)).and_then(|keys| keys.first().copied()).unwrap_or(shown)
}

/// Every English text with this translation, for an automated run that looks for a control by its English name in any language. Empty where there is no translation.
pub fn english_names_of(shown: &str) -> &'static [&'static str] {
    english_of_table(language()).and_then(|back| back.get(shown)).map_or(&[], |keys| keys.as_slice())
}

/// The English key of a text shown in the language now, only when it is a text of the catalogs: the name a control is counted by in the beta's
/// usage statistics, the same in every language. Anything else (a world's or a person's name, a number, a text with values in it) is `None`,
/// so that nothing but the app's own words can be counted.
pub fn control_name(shown: &str) -> Option<&'static str> {
    if language() == Language::En {
        // English is the text itself: a key is one French has (every text shown is translated).
        let (key, _) = table(Language::Fr)?.get_key_value(shown)?;
        return Some(key);
    }
    let named = english_names_of(shown).first().copied();
    if named.is_none() && language() == Language::EnFurry {
        // A text it leaves in English.
        return in_language(Language::En, || control_name(shown));
    }
    named
}

/// A catalog's texts with values in them, ready to be matched: the words around each `{name}`, the names in order, the translation.
struct Written {
    words: Vec<&'static str>,
    names: Vec<&'static str>,
    translated: &'static str,
}

/// The whole of a language's texts with values, the most words first: the most exact is tried first. Words too few to mean anything (`{a} in {b}`) are left out, as they would match any sentence.
fn written_table(language: Language) -> Option<&'static Vec<Written>> {
    static TABLES: [OnceLock<Vec<Written>>; Language::ALL.len()] = [const { OnceLock::new() }; Language::ALL.len()];
    let table = table(language)?;
    Some(TABLES[language as usize].get_or_init(|| {
        let mut all = Vec::new();
        for (english, translated) in table.iter() {
            if english.contains(CONTEXT) || !english.contains('{') {
                continue;
            }
            let (mut words, mut names, mut rest): (Vec<&'static str>, Vec<&'static str>, &'static str) = (Vec::new(), Vec::new(), english);
            while let Some(open) = rest.find('{') {
                let Some(close) = rest[open..].find('}') else { break };
                words.push(&rest[..open]);
                names.push(&rest[open + 1..open + close]);
                rest = &rest[open + close + 1..];
            }
            words.push(rest);
            if words.iter().map(|w| w.len()).sum::<usize>() >= 6 {
                all.push(Written { words, names, translated });
            }
        }
        all.sort_by_key(|w: &Written| (std::cmp::Reverse(w.words.iter().map(|x| x.len()).sum::<usize>()), w.translated));
        all
    }))
}

/// The values `english` has in the places of `written`'s names, when it is that text.
fn values_of<'a>(written: &Written, english: &'a str) -> Option<Vec<&'a str>> {
    let mut rest = english.strip_prefix(written.words[0])?;
    let mut values = Vec::with_capacity(written.names.len());
    for (i, word) in written.words[1..].iter().enumerate() {
        let last = i + 2 == written.words.len();
        let end = if last {
            if word.is_empty() { rest.len() } else { rest.len().checked_sub(word.len()).filter(|end| rest.is_char_boundary(*end) && &rest[*end..] == *word)? }
        } else {
            rest.find(*word)?
        };
        values.push(&rest[..end]);
        rest = &rest[end + word.len()..];
    }
    Some(values)
}

/// `english` said in the language now, when it was written out with its values in it earlier and kept: a failure kept in a file, read again after the language changed. It is
/// found again by its words, each value said in turn as it may be a text too (`it took too long (reading the meshes)`). What is no text of the catalogs stays as it is, so
/// something kept in another language, or from a server, shows as it came.
pub fn tr_written(english: &str) -> String {
    let Some(written) = written_table(language()) else { return english.to_string() };
    let plain = tr(english);
    if plain != english {
        return plain.to_string();
    }
    for text in written {
        if let Some(values) = values_of(text, english) {
            let said: Vec<String> = values.iter().map(|v| tr_written(v)).collect();
            let pairs: Vec<(&str, &dyn Display)> = text.names.iter().zip(&said).map(|(n, s)| (*n, s as &dyn Display)).collect();
            return fill(text.translated, &pairs);
        }
    }
    // A reason given with its cause.
    if let Some((before, after)) = english.split_once(": ") {
        let colon = match language() {
            Language::Ja | Language::ZhHans => "：",
            Language::Fr => "\u{a0}: ",
            _ => ": ",
        };
        return format!("{}{colon}{}", tr_written(before), tr_written(after));
    }
    english.to_string()
}

/// `text` with each `{name}` replaced by its value. A name that is not in `values` stays as written, so a mistake shows and breaks nothing;
/// a value is put in as it is, never read for names itself.
pub fn fill(text: &str, values: &[(&str, &dyn Display)]) -> String {
    let mut out = String::with_capacity(text.len() + values.len() * 8);
    let mut rest = text;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        match after.find('}').map(|close| (close, &after[..close])) {
            Some((close, name)) if values.iter().any(|(n, _)| *n == name) => {
                let (_, value) = values.iter().find(|(n, _)| *n == name).expect("just looked");
                out.push_str(&value.to_string());
                rest = &after[close + 1..];
            }
            _ => {
                out.push('{');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// English text with values in it, in the language now: `tr!("Starting in {seconds}", seconds = n)`. Text without any is simply [`tr()`].
#[macro_export]
macro_rules! tr {
    ($text:literal $(, $name:ident = $value:expr)* $(,)?) => {
        $crate::fill($crate::tr($text), &[$((stringify!($name), &$value as &dyn ::std::fmt::Display)),*])
    };
}

/// Marks a text for translation where it is written, for a [`tr()`] of it where it is drawn: tables and constants. It does nothing at run time;
/// `tests/coverage.rs` reads it as a key.
pub const fn mark(english: &'static str) -> &'static str {
    english
}

/// A count of something: `tr_n("{count} picture", "{count} pictures", n)`. Both English forms are keys. Japanese, Korean and Chinese have one form (the second's), and
/// French and Brazilian Portuguese take the singular for 0 too, as the website's own plural rules do. Polish and Russian have a third form for 2 to 4 (not 12 to 14), kept in their catalogs as the second under the context `few`.
/// Russian takes the singular for 21, 31 and so on as well (not 11): where the first form writes no number ("One friend"), those have a form of their own, the
/// second under the context `one`.
pub fn tr_n(one: &str, other: &str, count: u64) -> String {
    fill(plural(one, other, count), &[("count", &count)])
}

/// [`tr_n()`] with the count's thousands grouped ([`grouped()`]): "5,191 visits".
pub fn tr_n_grouped(one: &str, other: &str, count: u64) -> String {
    fill(plural(one, other, count), &[("count", &grouped(count))])
}

fn plural<'a>(one: &'a str, other: &'a str, count: u64) -> &'a str {
    let language = language();
    let singular = match language {
        Language::Ja | Language::Ko | Language::ZhHans => false,
        Language::Fr | Language::PtBr => count <= 1,
        Language::En | Language::EnFurry | Language::Es | Language::De | Language::Pl | Language::Ru => count == 1,
    };
    if singular {
        tr(one)
    } else if language == Language::Ru && count % 10 == 1 && count % 100 != 11 {
        if one.contains('{') { tr(one) } else { tr_ctx("one", other) }
    } else if matches!(language, Language::Pl | Language::Ru) && (2..=4).contains(&(count % 10)) && !(12..=14).contains(&(count % 100)) {
        tr_ctx("few", other)
    } else {
        tr(other)
    }
}

/// A whole number with its thousands grouped as the language writes them: 171,010 (English, Japanese, Korean, Chinese), 171 010 (French, Polish, Russian,
/// a narrow no-break space), 171.010 (Spanish, Brazilian Portuguese, German).
pub fn grouped(n: u64) -> String {
    let mark = match language() {
        Language::En | Language::EnFurry | Language::Ja | Language::Ko | Language::ZhHans => ",",
        Language::Fr | Language::Pl | Language::Ru => "\u{202f}",
        Language::Es | Language::PtBr | Language::De => ".",
    };
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3 * mark.len());
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push_str(mark);
        }
        out.push(c);
    }
    out
}

/// What names are put in alphabetical order by, for a list a person reads: the case left out, and a letter with an accent beside the letter it is made of, as German
/// (Ä with A, ß as ss), French and the others order them, and Russian its Ё with Е. By their codes alone, Änne came after Zoe and Ёлка before Анна.
pub fn sort_key(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for c in name.chars().flat_map(char::to_lowercase) {
        out.push_str(match c {
            'à'..='å' | 'ā' | 'ă' | 'ą' => "a",
            'æ' => "ae",
            'ç' | 'ć' | 'č' => "c",
            'ď' => "d",
            'è'..='ë' | 'ē' | 'ė' | 'ę' | 'ě' => "e",
            'ì'..='ï' | 'ī' | 'į' => "i",
            'ł' => "l",
            'ñ' | 'ń' | 'ň' => "n",
            'ò'..='ö' | 'ø' | 'ō' | 'ő' => "o",
            'œ' => "oe",
            'ř' => "r",
            'ś' | 'š' | 'ş' => "s",
            'ß' => "ss",
            'ť' => "t",
            'ù'..='ü' | 'ū' | 'ů' | 'ű' => "u",
            'ý' | 'ÿ' => "y",
            'ź' | 'ż' | 'ž' => "z",
            'ё' => "е",
            _ => {
                out.push(c);
                continue;
            }
        });
    }
    out
}

/// The `{names}` in a text, sorted: what a translation must keep.
pub fn placeholders(text: &str) -> Vec<&str> {
    let mut names = Vec::new();
    let mut rest = text;
    while let Some(open) = rest.find('{') {
        let after = &rest[open + 1..];
        let Some(close) = after.find('}') else { break };
        let name = &after[..close];
        if !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
            names.push(name);
        }
        rest = &after[close + 1..];
    }
    names.sort_unstable();
    names
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_count_is_grouped_as_its_language_writes_it() {
        assert_eq!(in_language(Language::En, || grouped(171_010)), "171,010");
        assert_eq!(in_language(Language::Ja, || grouped(1_234_567)), "1,234,567");
        assert_eq!(in_language(Language::Fr, || grouped(171_010)), "171\u{202f}010");
        assert_eq!(in_language(Language::Es, || grouped(5_000)), "5.000");
        assert_eq!(in_language(Language::De, || grouped(171_010)), "171.010");
        assert_eq!(in_language(Language::Ru, || grouped(171_010)), "171\u{202f}010");
        assert_eq!(in_language(Language::EnFurry, || grouped(171_010)), "171,010");
        assert_eq!(in_language(Language::PtBr, || grouped(999)), "999");
        assert_eq!(grouped(0), "0");
    }

    #[test]
    fn what_was_written_out_in_english_is_said_in_the_language_now() {
        // English, and what no catalog has, stay as they are.
        assert_eq!(tr_written("it took too long (reading the meshes)"), "it took too long (reading the meshes)");
        in_language(Language::Fr, || {
            assert_eq!(tr_written("nothing any catalog has"), "nothing any catalog has");
            assert_eq!(tr_written("Settings"), tr("Settings"));
            let said = tr_written("it took too long (reading the meshes)");
            assert!(said.contains(tr("reading the meshes")) && said != "it took too long (reading the meshes)", "{said}");
        });
        in_language(Language::Ja, || assert!(!tr_written("it took too long (reading the meshes)").contains("too long")));
    }

    #[test]
    fn controls_are_named_by_their_english_in_every_language() {
        in_language(Language::En, || {
            assert_eq!(control_name("Beta usage statistics"), Some("Beta usage statistics"));
            assert_eq!(control_name("Café de Nuit (a world)"), None, "not a text of the app: never counted");
        });
        for language in Language::TRANSLATED {
            in_language(language, || assert_eq!(control_name(tr("Beta usage statistics")), Some("Beta usage statistics"), "{language:?}"));
        }
        // Two English texts with one translation (Settings and Preferences are both 設定) are counted under the first of them in that language.
        in_language(Language::Ja, || assert!(matches!(control_name(tr("Settings")), Some("Preferences" | "Settings"))));
    }

    #[test]
    fn tags_normalize_as_the_website_does() {
        for (tag, language) in [("en", Language::En), ("ja-JP", Language::Ja), ("JA", Language::Ja), ("fr_CA", Language::Fr), ("es-419", Language::Es), ("pt", Language::PtBr), ("pt-PT", Language::PtBr), ("pt_BR", Language::PtBr), ("pt-br", Language::PtBr), ("fr_FR.UTF-8", Language::Fr), ("en-US@rg=frzzzz", Language::En), ("ko-KR", Language::Ko), ("pl_PL", Language::Pl), ("zh", Language::ZhHans), ("zh-CN", Language::ZhHans), ("zh-Hans-SG", Language::ZhHans), ("zh-TW", Language::ZhHans), ("ru-RU", Language::Ru), ("de_AT.UTF-8", Language::De), ("en-X-Furry", Language::EnFurry), ("en-x-other", Language::En)] {
            assert_eq!(normalize(tag), Some(language), "{tag}");
        }
        for tag in ["", "it", "klingon", "x", "e n", "C", "123"] {
            assert_eq!(normalize(tag), None, "{tag}");
        }
        for language in Language::ALL {
            assert_eq!(normalize(language.tag()), Some(language));
        }
    }

    /// The furry English is one a person picks: no computer's language is it, and to everyone outside it is English. What it has no words for is in English,
    /// under its English name still.
    #[test]
    fn the_furry_english_is_only_ever_picked_and_falls_back_on_english() {
        assert_eq!(Language::of_computer("en-x-furry"), Some(Language::En));
        assert_eq!(Language::of_computer("de-CH"), Some(Language::De));
        assert_eq!(Language::EnFurry.plain().tag(), "en");
        assert!(!Language::TRANSLATED.contains(&Language::EnFurry));
        in_language(Language::EnFurry, || {
            assert_eq!(tr("A text nothing translates"), "A text nothing translates");
            assert_eq!(tr_n("{count} thing nothing has", "{count} things nothing has", 21), "21 things nothing has");
            for key in ["Settings", "Beta usage statistics", "Language"] {
                assert_eq!(control_name(tr(key)), Some(key));
            }
        });
    }

    #[test]
    fn names_are_in_the_alphabets_order() {
        let mut names = ["Zoe", "Änne", "anton", "Óscar", "olga", "Straße", "Strasse 2", "Ёлка", "Анна", "Жук", "елена"];
        names.sort_by_key(|n| sort_key(n));
        assert_eq!(names, ["Änne", "anton", "olga", "Óscar", "Straße", "Strasse 2", "Zoe", "Анна", "елена", "Ёлка", "Жук"]);
    }

    #[test]
    fn what_has_no_translation_stays_english() {
        for language in Language::ALL {
            in_language(language, || assert_eq!(tr("A text nothing translates \u{1f47e}"), "A text nothing translates \u{1f47e}"));
        }
    }

    #[test]
    fn a_catalog_text_is_found_in_its_language_and_english_in_english() {
        in_language(Language::En, || assert_eq!(tr("Language"), "Language"));
        in_language(Language::Fr, || assert_eq!(tr("Language"), "Langue"));
        in_language(Language::Ja, || assert_eq!(tr("Language"), "言語"));
        in_language(Language::Es, || assert_eq!(tr("Language"), "Idioma"));
        in_language(Language::PtBr, || assert_eq!(tr("Language"), "Idioma"));
    }

    #[test]
    fn a_static_text_stays_static() {
        fn keep(label: &'static str) -> &'static str {
            tr(label)
        }
        assert_eq!(in_language(Language::Fr, || keep("Language")), "Langue");
    }

    /// `{name}` survives: filled wherever the translation puts it, in any number and order, and a value holding braces is not read again.
    #[test]
    fn values_land_where_a_translation_puts_them() {
        assert_eq!(fill("{b} and {a}", &[("a", &1), ("b", &"two")]), "two and 1");
        assert_eq!(fill("{a}{a}", &[("a", &"x")]), "xx");
        assert_eq!(fill("{a}", &[("a", &"{b}"), ("b", &"no")]), "{b}");
        assert_eq!(fill("{unknown} stays", &[("a", &1)]), "{unknown} stays");
        assert_eq!(fill("a { b", &[("b", &1)]), "a { b");
        assert_eq!(fill("ちま {name} 部屋", &[("name", &"é")]), "ちま é 部屋");
        assert_eq!(placeholders("{b} x {a_1} {} {not a name}"), vec!["a_1", "b"]);
        let n = 3;
        in_language(Language::Fr, || assert_eq!(tr!("Saved {count} of {total}", count = n, total = 5), "Saved 3 of 5"));
    }

    #[test]
    fn counts_take_each_languages_plural() {
        let form = |language, n| in_language(language, || tr_n("{count} thing", "{count} things", n));
        assert_eq!((form(Language::En, 0), form(Language::En, 1), form(Language::En, 2)), ("0 things".into(), "1 thing".into(), "2 things".into()));
        // No translation here: which English form it asked for shows the rule.
        assert_eq!((form(Language::Fr, 0), form(Language::Fr, 2)), ("0 thing".into(), "2 things".into()));
        assert_eq!((form(Language::PtBr, 0), form(Language::Es, 0)), ("0 thing".into(), "0 things".into()));
        for one_form in [Language::Ja, Language::Ko, Language::ZhHans] {
            assert_eq!(form(one_form, 1), "1 things");
        }
        assert_eq!((form(Language::Pl, 0), form(Language::Pl, 1), form(Language::Pl, 2)), ("0 things".into(), "1 thing".into(), "2 things".into()));
        // Polish's third form, for 2 to 4 and what ends in them but 12 to 14.
        let pictures = |n| in_language(Language::Pl, || tr_n("{count} picture", "{count} pictures", n));
        let words = |n| pictures(n).split_once(' ').map(|w| w.1.to_string());
        assert_eq!((words(2), words(0)), (words(24), words(12)));
        assert_ne!(words(2), words(5));
        assert_ne!(words(1), words(5));
        // Russian's: 1, 21 and 101 like one another, but not 11.
        let russian = |n| in_language(Language::Ru, || tr_n("{count} picture", "{count} pictures", n)).split_once(' ').map(|w| w.1.to_string());
        assert_eq!((russian(1), russian(2), russian(5)), (russian(21), russian(34), russian(11)));
        assert_eq!((russian(101), russian(13), russian(0)), (russian(1), russian(5), russian(5)));
        assert!(russian(1) != russian(2) && russian(2) != russian(5) && russian(1) != russian(5));
        assert_eq!((form(Language::De, 0), form(Language::De, 1), form(Language::De, 21)), ("0 things".into(), "1 thing".into(), "21 things".into()));
    }

    #[test]
    fn what_reaches_the_avatars_atlas_is_in_letters_it_has() {
        for unseen in [Language::Ja, Language::Ko, Language::ZhHans] {
            in_language(unseen, || assert_eq!(tr_latin("Language"), "Language"));
        }
        for seen in [Language::Pl, Language::Ru, Language::De] {
            in_language(seen, || assert_ne!(tr_latin("Language"), "Language"));
        }
        in_language(Language::Fr, || assert_eq!(tr_latin("Language"), "Langue"));
    }

    #[test]
    fn a_context_tells_two_translations_apart_and_falls_back() {
        in_language(Language::Fr, || assert_eq!(tr_ctx("nothing has this context", "Language"), "Langue"));
        in_language(Language::En, || assert_eq!(tr_ctx("nothing has this context", "Language"), "Language"));
    }

    #[test]
    fn a_language_set_on_one_thread_does_not_cross_in_language() {
        in_language(Language::Ja, || {
            assert_eq!(language(), Language::Ja);
            in_language(Language::Fr, || assert_eq!(language(), Language::Fr));
            assert_eq!(language(), Language::Ja);
        });
    }

    #[test]
    fn embedded_catalogs_are_compressed_under_budget() {
        let total = embedded_bytes();
        println!("orbiters-i18n embedded bytes: {total} (keys={} + vals={:?})", CATALOG_KEYS_BLOB.len(), CATALOG_VALUES_BLOBS.iter().map(|(t, b)| (*t, b.len())).collect::<Vec<_>>());
        // 200 kB for the English and for each language, as it was with four of them.
        assert!(total > 100_000 && total < 200_000 * Language::ALL.len(), "unexpected compressed catalog size: {total} bytes");
        for lang in Language::TRANSLATED {
            let t = table(lang).expect("translated language has a table");
            assert!(t.len() > 1000, "{lang:?} table too small: {}", t.len());
        }
    }
}
