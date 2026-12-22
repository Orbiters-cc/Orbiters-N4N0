//! Two-word labels put together from words whose translation is known ("Lock Cabin", "Red Lantern", "Sauna Volume"). The
//! built-in translator takes such a label for a sentence, or for a name, and is wrong about half the time; the words
//! themselves are known. Only how they go together is left open (which article, which gender, "de" or "du"): every way is
//! written down here, and the translator says which reads best ([`crate::provider::Translator::weigh`]).

use std::collections::HashMap;
use std::sync::LazyLock;

/// What a word of a label is in the target language.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Word {
    Translated(String),
    /// A name, a code or a number: it stays as written.
    Name(String),
}

struct Verb {
    always: bool,
    in_language: [&'static str; 4],
}

struct Adjective {
    in_language: [&'static str; 4],
}

static VERBS: LazyLock<HashMap<String, Verb>> = LazyLock::new(|| {
    rows().filter(|(kind, ..)| *kind != "adj").map(|(kind, english, in_language)| (english, Verb { always: kind == "verb", in_language })).collect()
});
static ADJECTIVES: LazyLock<HashMap<String, Adjective>> =
    LazyLock::new(|| rows().filter(|(kind, ..)| *kind == "adj").map(|(_, english, in_language)| (english, Adjective { in_language })).collect());

fn rows() -> impl Iterator<Item = (&'static str, String, [&'static str; 4])> {
    include_str!("../data/label-words.tsv").lines().filter(|l| !l.starts_with('#')).filter_map(|l| {
        let mut columns = l.split('\t');
        let (kind, english) = (columns.next()?, columns.next()?.to_lowercase());
        let mut next = || columns.next();
        Some((kind, english, [next()?, next()?, next()?, next()?]))
    })
}

/// What an order can also be the first half of a thing with: "Start Button", "Play Area", "Search Bar".
const THINGS: &[&str] = &[
    "button", "buttons", "time", "times", "area", "room", "bar", "zone", "point", "points", "mode", "menu", "list", "speed", "size", "key", "screen", "page",
    "booth", "station", "settings", "options", "volume", "height", "distance", "range", "limit", "count", "line", "lines", "history", "log", "queue", "light",
    "lights", "machine", "board", "table", "switch", "game", "date", "position", "location", "effect", "effects", "sound", "door", "sign", "here", "stand", "party", "pad", "spot",
];
/// Orders that take the thing after them even when it is one of [`THINGS`], but for a button, a time or an area.
const NOT_AFTER_ORDERS: &[&str] = &["button", "buttons", "time", "times", "area", "zone", "key", "here"];

const FR: usize = 0;
const ES: usize = 1;
const PT: usize = 2;
const JA: usize = 3;

pub(crate) fn column(target: &str) -> Option<usize> {
    let target = crate::language::primary(target);
    crate::labels::LANGUAGES.iter().position(|l| *l == target)
}

/// The word in lower case without the punctuation round it.
pub(crate) fn bare(word: &str) -> String {
    word.trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase().replace('’', "'")
}

/// "Miroir" as in the middle of a phrase; "WC" and "VIP" as they are.
fn lowered(word: &str) -> String {
    // "SteamVR" keeps its capitals.
    if word.split(' ').any(|w| w.chars().any(char::is_lowercase) && w.chars().skip(1).any(char::is_uppercase)) { return word.to_owned(); }
    let mut letters = word.chars();
    match (letters.next(), letters.next()) {
        (Some(first), Some(second)) if second.is_lowercase() || second == '\'' || second == ' ' || second == '-' => {
            first.to_lowercase().chain(word.chars().skip(1)).collect()
        }
        _ => word.to_owned(),
    }
}

fn is_plural_english(word: &str) -> bool {
    matches!(word, "men" | "women" | "feet" | "people" | "teeth" | "mice" | "children" | "leaves")
        || !matches!(word, "christmas" | "xmas" | "lens" | "news" | "physics" | "graphics" | "gas" | "maths" | "darts" | "billiards" | "always")
            && word.len() > 3 && word.ends_with('s') && !word.ends_with("ss") && !word.ends_with("us") && !word.ends_with("is")
}

/// The English singulars a plural may come from, the likeliest first.
fn singulars(word: &str) -> Vec<String> {
    let mut out = Vec::new();
    if word.len() < 4 || !is_plural_english(word) {
        return out;
    }
    if let Some(s) = word.strip_suffix("ies") {
        out.push(format!("{s}y"));
    }
    if let Some(s) = word.strip_suffix("ves") {
        out.push(format!("{s}f"));
        out.push(format!("{s}fe"));
    }
    if let Some(s) = word.strip_suffix('s') {
        out.push(s.to_owned());
    }
    if let Some(s) = word.strip_suffix("es") {
        out.push(s.to_owned());
    }
    out
}

/// `word` (one word, singular) in the plural.
fn plural(word: &str, l: usize) -> String {
    let with = |cut: usize, end: &str| format!("{}{end}", &word[..word.len() - cut]);
    let ends = |s: &str| word.ends_with(s);
    match l {
        FR if ends("s") || ends("x") || ends("z") => word.into(),
        FR if ends("al") && !matches!(word, "bal" | "festival" | "carnaval") => with(1, "ux"),
        FR if ends("eau") || ends("eu") && word != "bleu" => with(0, "x"),
        FR => with(0, "s"),
        ES if ends("s") => word.into(),
        ES if ends("z") => with(1, "ces"),
        ES if ends("ón") => with("ón".len(), "ones"),
        ES if ends("és") => with("és".len(), "eses"),
        ES if word.ends_with(|c: char| "aeiouáéó".contains(c)) => with(0, "s"),
        ES => with(0, "es"),
        PT if ends("s") || ends("x") => word.into(),
        PT if ends("ção") || ends("são") || ends("ão") => with("ão".len(), "ões"),
        PT if ends("m") => with(1, "ns"),
        PT if ends("ável") || ends("ível") || ends("el") => with(2, "eis"),
        PT if ends("al") || ends("ol") || ends("ul") => with(1, "is"),
        PT if ends("il") => with(2, "eis"),
        PT if ends("r") || ends("z") => with(0, "es"),
        PT => with(0, "s"),
        _ => word.into(),
    }
}

/// A thing's name in the plural: the first word takes it, and what follows it does when it is no "de …".
fn plural_name(name: &str, l: usize) -> Option<String> {
    match name.split(' ').collect::<Vec<_>>()[..] {
        [one] => Some(plural(one, l)),
        _ if l == JA => Some(name.to_owned()),
        _ => None,
    }
}

/// Listed words that name no thing: "Never Room" is not put together as "the room of never".
const NO_THINGS: &str = " on off enabled disabled unlocked hello goodbye thanks please sorry welcome yes no maybe true false wrong correct always never \
sometimes again forever now later soon today tomorrow yesterday tonight up down above below near far faster slower forward backward offline here there inside outside upstairs downstairs together alone anyone \
someone something nothing everything somewhere everywhere yearly nightly cloudy boring crazy lucky poor equal early late used sent received \
playing paused starting started stopped saving saved searching processing installing installed downloading uploading updating updated synced \
created deleted removed invited joined reserved required trending upcoming four five six seven eight nine ten hundred zero half back auto \
automatic ready waiting \
busy unavailable occupied vacant visible all none any both more less others everyone everybody nobody done finished complete allowed connected \
disconnected fixed failed loading seated standing inactive angry calm better recommended one two three \
basic male female dual flat haptic personal inner outer constant alternate relative absolute positive negative neutral balanced hired frozen burning \
boiling melting growing falling spinning vegan vegetarian spicy sour bitter salty delicious lost found hiding escaped alive dead injured defeated destroyed captured \
collected discovered equipped recruiting well scroll drag tap swipe pinch invert inverted reverse flip mirrored ask built-in missing raw expand collapse expanded minimize \
maximize deselect discard revert restore rename duplicate merge split replace insert attach detach pin unpin pinned archived publish published unpublish \
pending approved approve reject rejected refuse accepted declined cancelled canceled completed expired expires unread verified verify check outdated supported \
unsupported compatible incompatible unknown unnamed untitled invalid valid critical running idle standby charging charged discharging listening speaking \
talking watching wearing typing checking preparing scanning exporting importing sending receiving reconnecting reconnect disconnect pairing paired \
muted unmuted deafen silent away bind unbound assign wireless wired encrypted secure suspicious subscribe subscribed unsubscribe purchased owned \
withdraw earn earned spend newest oldest latest recent recently where when who what why how which whose another each every few many several enough almost only \
exactly quickly slowly often rarely usually already before after during until between around behind nearby wherever anywhere nowhere anytime anything \
yourself myself cooperative competitive casual chill slippery flammable toxic radioactive hazardous forbidden prohibited nice awesome amazing excellent \
impossible possible important simple complex extreme insane legendary epic rare common uncommon seasonal exclusive premium official unofficial \
international national regional discover recycle reply crop trim resize automatically manually fill mix pour shake knock clap breathe stretch bend \
lean prone crouching sitting ascending descending alphabetical whole main primary secondary additional alternative detailed particular horizontal vertical \
diagonal parallel hover glide hydrate hungry thirsty tired asleep awake bored excited nervous lonely proud surprised confused friendly brave lazy \
smart shy rude noisy crowded non-alcoholic uninstalled remaining celebrate wrap troubleshoot repair manage configure customize optimized experimental english french spanish portuguese japanese chinese korean german russian italian okay you me us and or \
live read write go about general sold attention warning beware like sleeping left right top bottom front tall innocent "; // i18n: not shown (words looked up)
/// Listed as a quality, and a thing as well.
const THINGS_TOO: &[&str] = &["orange", "secret"];

/// A label's word as a thing, from the lists. Words that are an order or a quality there are none, unless they are a thing too.
fn thing(word: &str, l: usize) -> Option<String> {
    let target = crate::labels::LANGUAGES[l];
    if ADJECTIVES.contains_key(word) && !THINGS_TOO.contains(&word) || NO_THINGS.split(' ').any(|w| w == word) {
        return None;
    }
    let at = |w: &str| {
        // "Dormir", "Manger": what one does, not a thing ("Bar" and "Mer" are).
        let [french, spanish] = ["fr", "es"].map(|t| crate::labels::listed(w, t).unwrap_or_default());
        let does = |t: &str, ends: &[&str]| t.len() > 3 && ends.iter().any(|e| t.ends_with(e));
        if does(french, &["er", "ir", "re"]) && does(spanish, &["ar", "er", "ir", "se"]) { None } else { crate::labels::listed(w, target).map(str::to_owned) }
    };
    if let Some(verb) = VERBS.get(word) {
        // "Show" is in the list as the order; "Light" and "Record" as the thing.
        let known = at(word)?;
        return (!known.eq_ignore_ascii_case(verb.in_language[l]) && !verb.always).then_some(known);
    }
    if let Some(known) = at(word) {
        return Some(known);
    }
    singulars(word).iter().find_map(|s| thing(s, l)).and_then(|s| plural_name(&s, l))
}

/// A single word known in the plural or the singular only.
pub(crate) fn inflected(text: &str, target: &str) -> Option<String> {
    let l = column(target)?;
    let word = bare(text);
    if word.contains(char::is_whitespace) || word.is_empty() {
        return None;
    }
    thing(&word, l)
}

fn is_code(word: &str) -> bool {
    word.chars().any(|c| c.is_ascii_digit()) || word.chars().count() <= 3 && word.chars().all(|c| c.is_uppercase())
}

fn starts_soft(word: &str) -> bool {
    word.to_lowercase().starts_with(|c: char| "aâàeéèêëiîïoôuûhœ".contains(c))
}

/// `name` with each article it could take.
fn with_article(name: &str, many: bool, l: usize) -> Vec<String> {
    let all = |articles: &[&str]| articles.iter().map(|a| format!("{a} {name}")).collect::<Vec<_>>();
    match (l, many) {
        (FR, true) => all(&["les"]),
        (FR, false) if starts_soft(name) => vec![format!("l'{name}")],
        (FR, false) => all(&["le", "la"]),
        (ES, true) => all(&["los", "las"]),
        (ES, false) => all(&["el", "la"]),
        (PT, true) => all(&["os", "as"]),
        (PT, false) => all(&["o", "a"]),
        _ => vec![name.to_owned()],
    }
}

/// "de" before a name with its article, as it is written.
fn joined(preposition: &str, name: &str, l: usize) -> String {
    let pairs: &[(&str, &str, &str)] = match l {
        FR => &[("de", "le ", "du "), ("de", "les ", "des "), ("à", "le ", "au "), ("à", "les ", "aux ")],
        ES => &[("de", "el ", "del "), ("a", "el ", "al ")],
        PT => &[
            ("de", "o ", "do "), ("de", "a ", "da "), ("de", "os ", "dos "), ("de", "as ", "das "),
            ("em", "o ", "no "), ("em", "a ", "na "), ("em", "os ", "nos "), ("em", "as ", "nas "),
        ],
        _ => &[],
    };
    for (p, article, together) in pairs {
        if *p == preposition {
            if let Some(rest) = name.strip_prefix(article) {
                return format!("{together}{rest}");
            }
        }
    }
    if l == FR && preposition == "de" && starts_soft(name) && !name.starts_with("l'") {
        return format!("d'{name}");
    }
    format!("{preposition} {name}")
}

/// An order and what it is about.
fn ordered(verb: &str, object: &Word, many: bool, l: usize) -> Vec<String> {
    let (name, named) = match object {
        Word::Translated(t) => (lowered(t), false),
        Word::Name(n) => (n.clone(), true),
    };
    if l == JA {
        return vec![format!("{name}{verb}")];
    }
    let (order, preposition) = match verb.rsplit_once(' ') {
        Some((v, p)) if matches!(p, "de" | "a" | "à" | "em" | "en" | "dans" | "sur") => (v, Some(p)),
        _ => (verb, None),
    };
    // Brazilian labels leave the article out ("Trancar porta"), and French "changer de" does.
    let objects = if named || l == PT && preposition.is_none() || l == FR && order == "Changer" { vec![name] } else { with_article(&name, many, l) };
    objects.iter().map(|o| match preposition {
        Some(p) => format!("{order} {}", joined(p, o, l)),
        None => format!("{order} {o}"),
    }).collect()
}

/// A quality and the thing that has it.
fn qualified(quality: &str, name: &str, many: bool, l: usize) -> Vec<String> {
    if l == JA {
        return vec![format!("{quality}{name}")];
    }
    let (before, forms) = quality.strip_prefix('<').map_or((false, quality), |q| (true, q));
    let Some((masculine, feminine)) = forms.split_once('/') else { return Vec::new() };
    // "Poussin noir", but "sortie de secours verte": the quality follows the whole name.
    let mut out: Vec<String> = Vec::new();
    for (i, form) in [masculine, feminine].into_iter().enumerate() {
        let fixed = form.contains(' ') || matches!(form, "marron" | "orange" | "online" | "extra" | "padrão" | "laranja" | "rosa" | "grátis" | "gratis" | "cool" | "nord" | "sud" | "est" | "ouest" | "norte" | "sur" | "sul" | "leste" | "este" | "oeste") && !(l == FR && form == "rosa");
        let mut form = if many && !fixed {
            if form == "nouveau" || form == "beau" { format!("{form}x") } else { plural(form, l) }
        } else {
            form.to_owned()
        };
        if before && i == 0 && !many {
            form = match (l, form.as_str()) {
                (FR, "nouveau") if starts_soft(name) => "nouvel".into(),
                (FR, "beau") if starts_soft(name) => "bel".into(),
                (ES, "primero") => "primer".into(),
                (ES, "tercero") => "tercer".into(),
                _ => form,
            };
        }
        let phrase = if before { format!("{form} {}", lowered(name)) } else { format!("{} {form}", lowered(name)) };
        if !out.contains(&phrase) {
            out.push(phrase);
        }
    }
    out
}

/// "Sauna Volume": the second is the thing, the first says which.
fn compound(which: &Word, name: &Word, many: bool, l: usize) -> Vec<String> {
    let text = |w: &Word| match w { Word::Translated(t) => lowered(t), Word::Name(n) => n.clone() };
    let (first, second) = (text(which), text(name));
    if matches!(which, Word::Name(_)) || matches!(name, Word::Name(_)) {
        // "Room 12" and "Nova Room": the name follows the thing; Japanese keeps the order of the label.
        return match (name, l) {
            (Word::Name(_), JA) => vec![format!("{first} {second}")],
            (_, JA) => vec![format!("{first}{second}")],
            (Word::Name(_), _) => vec![format!("{first} {second}")],
            _ => vec![format!("{second} {first}")],
        };
    }
    if l == JA {
        return vec![format!("{first}{second}"), format!("{first}の{second}")];
    }
    let mut out = vec![format!("{second} {}", joined("de", &first, l))];
    out.extend(with_article(&first, many, l).iter().map(|a| format!("{second} {}", joined("de", a, l))));
    out
}

/// Small words before a thing: what they are for one and for several, masculine and feminine.
fn determined(small: &str, name: &str, many: bool, l: usize) -> Option<Vec<String>> {
    let forms: &[&str] = match (small, l, many) {
        ("no", FR, _) => if starts_soft(name) { &["pas d'"] } else { &["pas de "] },
        ("no", ES, _) => &["sin "],
        ("no", PT, _) => &["sem "],
        ("my", FR, true) => &["mes "],
        ("my", FR, false) => &["mon ", "ma "],
        ("my", ES, true) => &["mis "],
        ("my", ES, false) => &["mi "],
        ("my", PT, true) => &["meus ", "minhas "],
        ("my", PT, false) => &["meu ", "minha "],
        ("your", FR, true) => &["vos "],
        ("your", FR, false) => &["votre "],
        ("your", ES, true) => &["tus "],
        ("your", ES, false) => &["tu "],
        ("your", PT, true) => &["seus ", "suas "],
        ("your", PT, false) => &["seu ", "sua "],
        ("our", FR, true) => &["nos "],
        ("our", FR, false) => &["notre "],
        ("our", ES, true) => &["nuestros ", "nuestras "],
        ("our", ES, false) => &["nuestro ", "nuestra "],
        ("our", PT, true) => &["nossos ", "nossas "],
        ("our", PT, false) => &["nosso ", "nossa "],
        ("all", FR, true) => &["tous les ", "toutes les "],
        ("all", ES, true) => &["todos los ", "todas las "],
        ("all", PT, true) => &["todos os ", "todas as "],
        ("more", FR, true) => if starts_soft(name) { &["plus d'"] } else { &["plus de "] },
        ("more", ES, true) => &["más "],
        ("more", PT, true) => &["mais "],
        ("the", FR | ES | PT, _) => &[""],
        ("every" | "each", FR, false) => &["chaque "],
        ("every" | "each", ES | PT, false) => &["cada "],
        ("any", FR, false) => &["tout ", "toute "],
        ("any", ES, _) => &["cualquier "],
        ("any", PT, _) => &["qualquer "],
        ("another", FR, false) => &["un autre ", "une autre "],
        ("another", ES, false) => &["otro ", "otra "],
        ("another", PT, false) => &["outro ", "outra "],
        ("this", FR, false) => if starts_soft(name) { &["cet ", "cette "] } else { &["ce ", "cette "] },
        ("this", ES, false) => &["este ", "esta "],
        ("this", PT, false) => &["este ", "esta "],
        ("these", FR, true) => &["ces "],
        ("these", ES, true) => &["estos ", "estas "],
        ("these", PT, true) => &["estes ", "estas "],
        ("which" | "what", FR, true) => &["quels ", "quelles "],
        ("which" | "what", FR, false) => &["quel ", "quelle "],
        ("which" | "what", ES, _) => &["qué "],
        ("which" | "what", PT, true) => &["quais "],
        ("which" | "what", PT, false) => &["qual "],
        ("only", ES, _) => &["solo "],
        ("only", PT, _) => &["somente "],
        _ => &[],
    };
    if l == JA {
        return Some(vec![match small {
            "no" => format!("{name}なし"),
            "my" => format!("自分の{name}"),
            "your" => format!("あなたの{name}"),
            "our" => format!("私たちの{name}"),
            "all" => format!("すべての{name}"),
            "more" => format!("その他の{name}"),
            "the" => name.to_owned(),
            "any" => format!("どの{name}でも"),
            "every" | "each" => format!("各{name}"),
            "another" => format!("別の{name}"),
            "this" | "these" => format!("この{name}"),
            "which" | "what" => format!("どの{name}"),
            _ => return None,
        }]);
    }
    (!forms.is_empty()).then(|| forms.iter().map(|f| format!("{f}{}", lowered(name))).collect())
}

/// "Fog On", "Snow Off".
fn switched(name: &str, on: bool, many: bool, l: usize) -> Vec<String> {
    let forms: [&str; 2] = match (l, on) {
        (FR, true) => ["activé", "activée"],
        (FR, false) => ["désactivé", "désactivée"],
        (ES, true) => ["activado", "activada"],
        (ES, false) => ["desactivado", "desactivada"],
        (PT, true) => ["ligado", "ligada"],
        (PT, false) => ["desligado", "desligada"],
        (_, on) => return vec![format!("{name} {}", if on { "オン" } else { "オフ" })],
    };
    forms.iter().map(|f| format!("{} {f}{}", lowered(name), if many { "s" } else { "" })).collect()
}

/// Whether the lists have `word`, whatever it is.
fn is_listed(word: &str) -> bool {
    VERBS.contains_key(word) || ADJECTIVES.contains_key(word) || crate::labels::listed(word, "fr").is_some()
}

/// What a label's word is as a thing. `Err`: it has to be asked, or (`None`) it is known and no thing.
fn word(w: &str, l: usize, asked: &HashMap<String, Word>) -> Result<Word, Option<String>> {
    let shown = w.trim_matches(|c: char| !c.is_alphanumeric());
    if is_code(shown) {
        return Ok(crate::labels::listed(shown, crate::labels::LANGUAGES[l]).map_or_else(|| Word::Name(shown.to_owned()), |t| Word::Translated(t.to_owned())));
    }
    let bare = bare(w);
    thing(&bare, l).map(Word::Translated).or_else(|| asked.get(&bare).cloned()).ok_or_else(|| (!is_listed(&bare)).then_some(bare))
}

/// Every way `text`, a two-word English label, can be written in `target` from its words. `Err` names a word to ask the
/// translator first; an empty list is a label this does not cover. `asked` holds the words already asked.
pub(crate) fn ways(text: &str, target: &str, asked: &HashMap<String, Word>) -> Result<Vec<String>, String> {
    put_together(text, target, asked).or_else(|word| word.map_or(Ok(Vec::new()), Err))
}

fn put_together(text: &str, target: &str, asked: &HashMap<String, Word>) -> Result<Vec<String>, Option<String>> {
    let Some(l) = column(target) else { return Ok(Vec::new()) };
    let words: Vec<&str> = text.split_whitespace().filter(|w| w.chars().any(char::is_alphanumeric)).collect();
    let [first, second] = words[..] else { return Ok(Vec::new()) };
    let (a, b) = (bare(first), bare(second));
    let many = is_plural_english(&b);
    let as_thing = |w: Word| match w { Word::Translated(t) => t, Word::Name(n) => n };
    if a == "by" {
        // Who made it: a name, whatever words it is made of.
        let who = second.trim_matches(|c: char| !c.is_alphanumeric());
        return Ok(vec![match l {
            FR => format!("par {who}"),
            JA => format!("作：{who}"),
            _ => format!("por {who}"),
        }]);
    }
    if a.chars().all(|c| c.is_ascii_digit()) {
        // "14 Online", "3 Players".
        let Some(what) = crate::labels::listed(&b, target).map(str::to_owned).or_else(|| thing(&b, l)) else { return Ok(Vec::new()) };
        return Ok(vec![format!("{a} {}", lowered(&what))]);
    }
    const UNDER_WAY: &[&str] = &["loading", "downloading", "uploading", "updating", "saving", "searching", "installing", "processing"];
    if UNDER_WAY.contains(&a.as_str()) {
        let doing = crate::labels::listed(&a, target).ok_or(None)?;
        let name = lowered(&as_thing(word(second, l, asked)?));
        return Ok(match l {
            FR if a == "uploading" => vec![format!("envoi {}", joined("de", &name, l))],
            FR => std::iter::once(name.clone()).chain(with_article(&name, many, l)).map(|n| format!("{doing} {}", joined("de", &n, l))).collect(),
            JA => vec![format!("{name}を{doing}")],
            _ => vec![format!("{doing} {name}")],
        });
    }
    // "Unblock All". Spanish and French orders with a preposition ("Unirse a") have no such form.
    if let (true, Some(verb)) = (b == "all", VERBS.get(&a)) {
        let order = verb.in_language[l];
        return Ok(match l {
            _ if l != JA && order.contains(' ') => Vec::new(),
            FR => vec![format!("tout {}", order.to_lowercase())],
            ES => vec![format!("{order} todo")],
            PT => vec![format!("{order} tudo")],
            _ => vec![format!("すべて{order}")],
        });
    }
    if matches!(b.as_str(), "on" | "off") {
        return Ok(switched(&as_thing(word(first, l, asked)?), b == "on", is_plural_english(&a), l));
    }
    if b == "only" {
        let name = as_thing(word(first, l, asked)?);
        return Ok(match l {
            FR => vec![format!("{name} uniquement")],
            JA => vec![format!("{name}のみ")],
            _ => determined("only", &name, many, l).unwrap_or_default(),
        });
    }
    // "This World", "Which Door", with a thing of the lists only: "What Happened" is a sentence.
    let pointing = matches!(a.as_str(), "this" | "these" | "which" | "what") && thing(&b, l).is_some();
    // Little words with no thing in them ("Sit here", "To go", "Look at") are left to the translator.
    const LITTLE: &[&str] = &["here", "there", "up", "down", "in", "out", "me", "us", "you", "it", "to", "at", "by", "of", "with", "for", "and", "or", "is", "are", "now", "again", "all", "this", "that", "yourself", "together", "away", "back", "over", "yet", "anyway", "them", "him", "her", "one", "two", "why", "how", "what", "when", "where", "who", "get", "let", "keep"];
    if b.len() > 4 && b.ends_with("ly") || LITTLE.contains(&b.as_str()) || LITTLE.contains(&a.as_str()) && a != "all" && !pointing {
        return Ok(Vec::new());
    }
    if a == "not" {
        // Only what the lists have: "Not Ready", "Not Allowed".
        let state = crate::labels::listed(&b, target).filter(|_| thing(&b, l).is_none()).ok_or(None)?;
        return Ok(match l {
            FR => vec![format!("pas {}", lowered(state))],
            ES => vec![format!("no {}", lowered(state))],
            PT => vec![format!("não {}", lowered(state))],
            _ => Vec::new(),
        });
    }
    if matches!(a.as_str(), "no" | "my" | "your" | "our" | "all" | "more" | "the" | "every" | "each" | "any" | "another") || pointing {
        let name = as_thing(word(second, l, asked)?);
        return Ok(determined(&a, &name, many, l).unwrap_or_default());
    }
    // "Door Locked", "Folder Missing": what the thing is.
    if let (true, Some(state), Some(name)) = (b.ends_with("ed") || b == "missing", ADJECTIVES.get(&b), thing(&a, l)) {
        return Ok(qualified(state.in_language[l], &name, is_plural_english(&a), l));
    }
    // "Servers Working", "Name Copied": what happens to a thing, not a thing of that name.
    if b.len() > 4 && (b.ends_with("ing") || b.ends_with("ed")) && thing(&b, l).is_none() {
        return Ok(Vec::new());
    }
    if let Some(verb) = VERBS.get(&a) {
        let excluded = if verb.always { NOT_AFTER_ORDERS } else { THINGS };
        if !excluded.contains(&b.as_str()) {
            return Ok(ordered(verb.in_language[l], &word(second, l, asked)?, many, l));
        }
    }
    if let Some(quality) = ADJECTIVES.get(&a) {
        return Ok(match word(second, l, asked)? {
            Word::Translated(name) => qualified(quality.in_language[l], &name, many, l),
            // "New Nova" is a new one; "Blue Nova" is a name.
            Word::Name(name) if matches!(a.as_str(), "new" | "old" | "next" | "previous" | "other") => qualified(quality.in_language[l], &name, many, l),
            Word::Name(_) => Vec::new(),
        });
    }
    if let Some(owner) = a.strip_suffix("'s").filter(|o| !o.is_empty()) {
        // "Mia's Avatars": whose it is, a name unless the lists have it.
        let owner_as_written: String = first.trim_start_matches(|c: char| !c.is_alphanumeric()).chars().take(owner.chars().count()).collect();
        let name = lowered(&as_thing(word(second, l, asked)?));
        return Ok(match thing(owner, l) {
            Some(who) => compound(&Word::Translated(who), &Word::Translated(name), is_plural_english(owner), l),
            None if l == JA => vec![format!("{owner_as_written}の{name}")],
            None => vec![format!("{name} {}", joined("de", &owner_as_written, l))],
        });
    }
    let (which, name) = (word(first, l, asked)?, word(second, l, asked)?);
    // Only a word of the lists says which thing for sure: one the translator was asked may be no thing at all.
    let guessed = matches!(which, Word::Translated(_)) && asked.contains_key(&a);
    if guessed || matches!((&which, &name), (Word::Name(_), Word::Name(_))) {
        return Ok(Vec::new());
    }
    Ok(compound(&which, &name, is_plural_english(&a), l))
}

/// Written in Japanese, Chinese or Korean: a letter there is a syllable or a word.
pub(crate) fn is_wide(text: &str) -> bool {
    text.chars().any(|c| c >= '\u{2e80}')
}

/// Without the article a translation of "the …" starts with.
pub(crate) fn without_article(text: &str, target: &str) -> String {
    let articles: &[&str] = match column(target) {
        Some(FR) => &["le ", "la ", "les ", "l'", "l’", "un ", "une ", "des "],
        Some(ES) => &["el ", "la ", "los ", "las ", "un ", "una "],
        Some(PT) => &["o ", "a ", "os ", "as ", "um ", "uma "],
        _ => &[],
    };
    let low = text.to_lowercase();
    match articles.iter().find(|a| low.starts_with(**a)) {
        Some(a) if low.len() == text.len() && text.is_char_boundary(a.len()) && text.len() > a.len() + 1 => text[a.len()..].to_owned(),
        _ => text.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_word_has_its_languages_and_its_two_genders() {
        for l in include_str!("../data/label-words.tsv").lines().filter(|l| !l.starts_with('#')) {
            let c: Vec<_> = l.split('\t').collect();
            assert!(c.len() == 6 && c.iter().all(|c| !c.is_empty() && c.trim() == *c), "{l}");
            assert!(matches!(c[0], "verb" | "act" | "adj"), "{l}");
            if c[0] == "adj" {
                assert!(c[2..5].iter().all(|f| f.split('/').count() == 2), "{l}");
            }
        }
    }

    #[test]
    fn a_label_of_known_words_is_put_together_in_every_way_it_can_be_written() {
        let none = HashMap::new();
        let ways = |t: &str, l: &str| ways(t, l, &none).unwrap();
        assert_eq!(ways("Hide Lanterns", "fr"), ["Masquer les lanternes"]);
        assert_eq!(ways("Open Cabin", "fr"), ["Ouvrir le cabane", "Ouvrir la cabane"]);
        assert_eq!(ways("Open Cabin", "ja"), ["小屋を開く"]);
        assert!(ways("Leave Castle", "es").contains(&"Salir del castillo".to_owned()));
        assert!(ways("Leave Castle", "pt-BR").contains(&"Sair do castelo".to_owned()));
        assert!(ways("Red Lanterns", "fr").contains(&"lanternes rouges".to_owned()));
        assert!(ways("Sauna Volume", "fr").contains(&"volume du sauna".to_owned()));
        assert!(ways("Fog Off", "es").contains(&"niebla desactivada".to_owned()));
        assert_eq!(ways("Room 12", "fr"), ["pièce 12"]);
        assert_eq!(ways("14 Online", "es"), ["14 en línea"]);
        assert_eq!(ways("Zorbla's Cabin", "fr"), ["cabane de Zorbla"]);
        assert_eq!(ways("By: Zorbla", "ja"), ["作：Zorbla"]);
        assert_eq!(ways("Loading Animations", "fr")[1], "Chargement des animations");
        assert_eq!(ways("Unblock All", "fr"), ["tout débloquer"]);
        assert_eq!(ways("Restart SteamVR", "pt-BR"), ["Reiniciar SteamVR"]);
        assert_eq!(ways("Doors Locked", "fr"), ["portes verrouillés", "portes verrouillées"]);
        assert_eq!(ways("Folder Missing", "es"), ["carpeta que falta"]);
        assert_eq!(ways("This World", "fr"), ["ce monde", "cette monde"]);
        assert_eq!(ways("What Happened", "fr"), Vec::<String>::new());
        assert!(ways("Start Button", "fr").iter().all(|w| w.starts_with("bouton")), "a thing, not an order");
        assert_eq!(ways("Sit Here", "fr"), Vec::<String>::new());
    }

    #[test]
    fn a_word_not_known_is_asked_and_a_name_stays_a_name() {
        let mut asked = HashMap::new();
        assert_eq!(ways("Open Zorblax", "fr", &asked), Err("zorblax".into()));
        asked.insert("zorblax".into(), Word::Name("Zorblax".into()));
        assert_eq!(ways("Open Zorblax", "fr", &asked).unwrap(), ["Ouvrir Zorblax"]);
        assert_eq!(ways("Zorblax Room", "es", &asked).unwrap(), ["habitación Zorblax"]);
        assert_eq!(ways("Blue Zorblax", "fr", &asked).unwrap(), Vec::<String>::new());
    }

    #[test]
    fn a_plural_is_known_from_its_singular() {
        assert_eq!(inflected("Lighthouses", "fr").as_deref(), Some("Phares"));
        assert_eq!(inflected("Castles", "fr").as_deref(), Some("Châteaux"));
        assert_eq!(inflected("Animations", "es").as_deref(), Some("Animaciones"));
        assert_eq!(inflected("Animations", "pt").as_deref(), Some("Animações"));
        assert_eq!(inflected("Lighthouses", "ja").as_deref(), Some("灯台"));
        assert_eq!(inflected("Zorblaxes", "fr"), None);
    }
}
