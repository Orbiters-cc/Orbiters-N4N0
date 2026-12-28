//! The offline path: the most common short commands (a switch on or off, the music and its volume, a page, a 3D picture
//! with its timer, undo) understood from the person's own sentence alone, in the five languages, with no model and no
//! network: they work at once, signed in or not. A sentence is matched whole (after the words that never change its
//! meaning are dropped: [`phrases::FILLERS`]); one that is not exactly a known command, or that joins one with anything
//! else, goes to the model as it is. Only harmless, reversible actions are taken at once; the VRChat status (an account
//! action, r23) is asked about first, as the model's would be.

use super::phrases::{self, Feature, Media};
use super::{Intent, Page};
use crate::menu::{MediaCommand, PhotoMode};
use crate::tools::Action;
use std::collections::HashMap;
use std::sync::OnceLock;

/// What a known sentence (or one part of it) says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Said {
    Switch(Feature, bool),
    /// A feature's name alone, after "and": it takes the switch before it ("turn on fast walk and translation").
    Bare(Feature),
    Media(Media),
    Undo,
    StopRecording,
    Picture(PhotoMode),
    Open(Page),
    /// The VRChat status: an account action, which still waits for the owner's yes (r23).
    Status(super::StatusKind),
}

/// `text` lower case, accents and punctuation gone, as words.
fn words(text: &str) -> Vec<String> {
    let folded: String = text
        .chars()
        .map(|c| match orbiters_contracts::n4n0::unaccented(c) {
            Some(base) => base.to_lowercase().to_string(),
            None => c.to_lowercase().collect(),
        })
        .collect();
    folded.split(|c: char| !(c.is_alphanumeric())).filter(|w| !w.is_empty()).map(str::to_string).collect()
}

/// A sentence (or a pattern) as it is matched: its words without the fillers.
fn key(text: &str) -> String {
    words(text).into_iter().filter(|w| !phrases::FILLERS.contains(&w.as_str())).collect::<Vec<_>>().join(" ")
}

/// Japanese is matched without spaces, punctuation, the companion's name or a polite ending.
fn key_ja(text: &str) -> String {
    let mut t: String = text.chars().filter(|c| c.is_alphanumeric() || matches!(c, 'ー')).flat_map(char::to_lowercase).collect();
    for name in ["n4n0", "ナノ"] {
        if let Some(rest) = t.strip_prefix(name) {
            t = rest.to_string();
        }
    }
    for polite in phrases::JA_POLITE {
        if let Some(rest) = t.strip_suffix(polite) {
            t = rest.to_string();
        }
    }
    t
}

fn japanese(text: &str) -> bool {
    text.chars().any(|c| matches!(c, '\u{3040}'..='\u{30ff}' | '\u{4e00}'..='\u{9fff}'))
}

const FEATURES: [Feature; 7] = [Feature::FastWalk, Feature::Translation, Feature::Light, Feature::N4n0, Feature::Smoothing, Feature::Assistant, Feature::CameraQr];
const MEDIA: [Media; 8] = [Media::Pause, Media::Play, Media::Next, Media::Previous, Media::Louder, Media::Quieter, Media::Mute, Media::Unmute];

/// Every known sentence, by its key (Japanese ones by theirs).
fn table() -> &'static HashMap<String, Said> {
    static TABLE: OnceLock<HashMap<String, Said>> = OnceLock::new();
    TABLE.get_or_init(|| {
        let mut out: HashMap<String, Said> = HashMap::new();
        let mut add = |lang: usize, pattern: String, said: Said| {
            let k = if lang == 4 { key_ja(&pattern) } else { key(&pattern) };
            if !k.is_empty() {
                // The first meaning given wins: a later language's same words never replace it.
                out.entry(k).or_insert(said);
            }
        };
        for lang in 0..5 {
            for feature in FEATURES {
                let (on, off) = if feature == Feature::N4n0 { (phrases::SHOW[lang], phrases::HIDE[lang]) } else { (phrases::ON[lang], phrases::OFF[lang]) };
                for name in phrases::names(feature)[lang] {
                    if feature != Feature::Assistant {
                        for p in on {
                            add(lang, p.replace("{x}", name), Said::Switch(feature, true));
                        }
                    }
                    for p in off {
                        add(lang, p.replace("{x}", name), Said::Switch(feature, false));
                    }
                }
            }
            for kind in MEDIA {
                for p in phrases::media(kind)[lang] {
                    add(lang, p.to_string(), Said::Media(kind));
                }
            }
            for p in phrases::UNDO[lang] {
                add(lang, p.to_string(), Said::Undo);
            }
            for p in phrases::STOP_RECORDING[lang] {
                add(lang, p.to_string(), Said::StopRecording);
            }
            for p in phrases::PICTURE_WORLD[lang] {
                add(lang, p.to_string(), Said::Picture(PhotoMode::World));
            }
            for p in phrases::PICTURE[lang] {
                add(lang, p.to_string(), Said::Picture(PhotoMode::People));
            }
            for status in [super::StatusKind::JoinMe, super::StatusKind::Online, super::StatusKind::AskMe, super::StatusKind::Busy] {
                for name in phrases::status_names(status) {
                    for p in phrases::STATUS[lang] {
                        add(lang, p.replace("{c}", name), Said::Status(status));
                    }
                }
            }
            for page in Page::ALL {
                for name in phrases::page_names(page)[lang] {
                    for p in phrases::OPEN[lang] {
                        add(lang, p.replace("{p}", name), Said::Open(page));
                    }
                }
            }
        }
        // A feature's name alone, for what follows "and" (never a sentence on its own: see [`understand`]).
        for lang in 0..4 {
            for feature in FEATURES {
                for name in phrases::names(feature)[lang] {
                    let k = format!("\u{1}{}", key(name));
                    out.entry(k).or_insert(Said::Bare(feature));
                }
            }
        }
        out
    })
}

/// The seconds a timer says ("in ten seconds", "dans 5 s", "en 3 segundos", "10秒後に"), and the sentence without them.
fn timer(text: &str) -> (Option<u32>, String) {
    if japanese(text) {
        // "10秒後に…" or "…10秒後": the digits just before 秒 (not the 3 of 3D).
        let chars: Vec<char> = text.chars().collect();
        let at = chars.iter().position(|c| *c == '秒');
        let digits: String = at.map(|at| {
            let start = (0..at).rev().take_while(|i| chars[*i].is_ascii_digit()).last().unwrap_or(at);
            chars[start..at].iter().collect()
        }).unwrap_or_default();
        if let Ok(n) = digits.parse::<u32>() {
            let cut = text.replacen(&format!("{digits}秒後に"), "", 1).replacen(&format!("{digits}秒後"), "", 1).replacen(&format!("{digits}秒で"), "", 1);
            return (Some(n.min(30)), cut);
        }
        return (None, text.to_string());
    }
    let w = words(text);
    for lang in 0..4 {
        for i in 0..w.len() {
            if !phrases::IN[lang].contains(&w[i].as_str()) || i + 1 >= w.len() {
                continue;
            }
            let n = w[i + 1].parse::<u32>().ok().or_else(|| phrases::NUMBERS.iter().find(|(word, _)| *word == w[i + 1]).map(|(_, n)| *n));
            let unit = w.get(i + 2).is_some_and(|u| phrases::SECONDS[lang].contains(&u.as_str()));
            if let (Some(n), true) = (n, unit) {
                let rest: Vec<String> = w[..i].iter().chain(&w[i + 3..]).cloned().collect();
                return (Some(n.min(30)), rest.join(" "));
            }
        }
    }
    (None, text.to_string())
}

/// The parts of a sentence joined by "and" ("et", "y", "e", "then"…).
fn parts(text: &str) -> Vec<String> {
    let mut out = vec![String::new()];
    for w in words(text) {
        if phrases::AND.contains(&w.as_str()) {
            out.push(String::new());
        } else {
            let last = out.last_mut().unwrap();
            if !last.is_empty() {
                last.push(' ');
            }
            last.push_str(&w);
        }
    }
    out.into_iter().filter(|p| !p.is_empty()).collect()
}

/// What the offline path makes of the person's sentence: the actions, in order, when the whole of it is known; `None`
/// otherwise (the model is asked).
pub fn understand(sentence: &str) -> Option<Vec<Action>> {
    let sentence = sentence.trim();
    if sentence.is_empty() || sentence.chars().count() > 120 {
        return None;
    }
    let (seconds, rest) = timer(sentence);
    let table = table();
    let mut said = Vec::new();
    if japanese(&rest) {
        let pieces: Vec<&str> = rest.split(['、', '，', ',']).filter(|p| !p.trim().is_empty()).collect();
        for piece in pieces.into_iter().map(key_ja).filter(|k| !k.is_empty()) {
            said.push(*table.get(&piece)?);
        }
    } else {
        let mut before: Option<bool> = None;
        for (i, part) in parts(&rest).into_iter().enumerate() {
            let k = key(&part);
            let found = match table.get(&k) {
                Some(s) => *s,
                // A bare name only after a switch.
                None if i > 0 => match (table.get(&format!("\u{1}{k}")), before) {
                    (Some(Said::Bare(f)), Some(on)) => Said::Switch(*f, on),
                    _ => return None,
                },
                None => return None,
            };
            if let Said::Switch(_, on) = found {
                before = Some(on);
            }
            said.push(found);
        }
    }
    if said.is_empty() || said.len() > 4 {
        return None;
    }
    // A timer only with a 3D picture.
    if seconds.is_some() && !said.iter().any(|s| matches!(s, Said::Picture(_))) {
        return None;
    }
    Some(said.into_iter().filter_map(|s| action(s, seconds.unwrap_or(0))).collect()).filter(|a: &Vec<Action>| !a.is_empty())
}

fn action(said: Said, seconds: u32) -> Option<Action> {
    Some(match said {
        Said::Switch(Feature::FastWalk, on) => Action::App(Intent::FastWalk { on }),
        Said::Switch(Feature::Translation, on) => Action::App(Intent::Translation { on }),
        Said::Switch(Feature::Light, on) => Action::Light { on: Some(on), color: None, level: None },
        Said::Switch(Feature::N4n0, on) => Action::App(Intent::ShowN4n0 { on }),
        Said::Switch(Feature::Smoothing, on) => Action::App(Intent::Smoothing { on: Some(on), strength: None }),
        Said::Switch(Feature::Assistant, false) => Action::App(Intent::AssistantOff),
        Said::Switch(Feature::Assistant, true) => return None,
        Said::Switch(Feature::CameraQr, on) => Action::App(Intent::CameraQr { on }),
        Said::Bare(_) => return None,
        Said::Media(m) => {
            let (command, volume_change) = match m {
                Media::Pause => (Some(MediaCommand::Pause), None),
                Media::Play => (Some(MediaCommand::Play), None),
                Media::Next => (Some(MediaCommand::Next), None),
                Media::Previous => (Some(MediaCommand::Previous), None),
                Media::Louder => (None, Some(10)),
                Media::Quieter => (None, Some(-10)),
                Media::Mute => (Some(MediaCommand::Mute(true)), None),
                Media::Unmute => (Some(MediaCommand::Mute(false)), None),
            };
            Action::Media { command, volume_change }
        }
        Said::Undo => Action::App(Intent::Undo),
        Said::StopRecording => Action::App(Intent::StopRecording),
        Said::Picture(of) => Action::App(Intent::Picture3d { of: Some(of), seconds }),
        Said::Open(page) => Action::App(Intent::OpenPage { page }),
        Said::Status(status) => Action::App(Intent::SetStatus { status }),
    })
}

/// A question the app answers from what it knows, with no model and no network (batch 1201 A: "who's online" took dozens of
/// seconds through the model, and the model misread the list). Only these, said whole, in the five languages: anything
/// more ("who is online in Midnight Rooftop", "and invite Kira") goes to the model as it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Question {
    /// Who is online: Home's friends list, by its sections.
    WhoIsOnline,
    /// Where the owner is: the world VRChat's log names, and how many are there.
    WhereAmI,
    /// "What's my favourite map?": the world of the most time over the last months, and the favourites lists (batch 1201 A3).
    FavoriteWorld,
    /// "How long did I play this week?": the last seven days.
    PlayedThisWeek,
    /// "Who do I spend the most time with?"
    TopPeople,
    /// "Who might come online soon?": a chance per friend from their past presence (batch 1214 step 4).
    OnlineSoon,
    /// "Who should I join?": the friends in the game now, where and with whom, those one can join first (batch 1260).
    WhoToJoin,
}

/// The sentences of each question, per language (en, fr, es, pt, ja), before their fillers are dropped.
const WHO_IS_ONLINE: [&[&str]; 5] = [
    &[
        "who is online", "who's online", "who online", "who is on", "who's on", "whos online", "who is connected", "who is in game", "who is in the game",
        "who's in game", "who is playing", "which friends are online", "what friends are online", "which of my friends are online", "are any friends online",
        "are my friends online", "is anyone online", "anyone online", "friends online", "online friends", "show online friends", "show me who is online",
        "tell me who is online", "list online friends", "who is online right now", "who's online right now",
    ],
    &[
        "qui est en ligne", "qui est connecté", "qui est co", "qui est connecte", "quels amis sont en ligne", "y a qui en ligne", "il y a qui en ligne",
        "qui est en jeu", "qui est dans le jeu", "qui joue", "amis en ligne", "mes amis en ligne", "est ce que des amis sont en ligne", "y a des amis en ligne",
        "il y a des amis en ligne", "qui est en ligne en ce moment", "dis moi qui est en ligne", "montre moi qui est en ligne",
    ],
    &[
        "quién está en línea", "quien esta en linea", "quién está conectado", "quién está online", "qué amigos están en línea", "amigos en línea",
        "hay alguien en línea", "hay amigos en línea", "quién está jugando", "quién está en el juego", "dime quién está en línea",
    ],
    &[
        "quem está online", "quem esta online", "quem está on", "quem está conectado", "quais amigos estão online", "amigos online", "tem alguém online",
        "tem amigos online", "quem está jogando", "quem está no jogo", "me diz quem está online",
    ],
    &["誰がオンライン", "誰がオンラインですか", "誰がオンライン？", "オンラインの友達", "オンラインのフレンド", "誰がインしてる", "誰がインしてますか", "オンラインなのは誰"],
];

const WHERE_AM_I: [&[&str]; 5] = [
    &[
        "where am i", "where are we", "what world am i in", "which world am i in", "what world is this", "which world is this", "what's this world",
        "what is this world", "what is this world called", "what's this world called", "name of this world", "what world are we in", "where am i now",
    ],
    &[
        "où suis je", "ou suis je", "je suis où", "je suis ou", "on est où", "on est ou", "dans quel monde je suis", "dans quel monde suis je", "quel est ce monde",
        "c'est quoi ce monde", "c'est quel monde", "comment s'appelle ce monde", "on est dans quel monde",
    ],
    &["dónde estoy", "donde estoy", "en qué mundo estoy", "qué mundo es este", "cómo se llama este mundo", "dónde estamos"],
    &["onde estou", "onde eu estou", "em que mundo estou", "que mundo é esse", "que mundo é este", "como se chama esse mundo", "onde estamos"],
    &["ここはどこ", "ここどこ", "今どこ", "どのワールド", "このワールドは何", "このワールドの名前は", "ここは何のワールド"],
];

const FAVORITE_WORLD: [&[&str]; 5] = [
    &[
        "what's my favorite map", "what is my favorite map", "what's my favourite map", "what is my favourite map", "my favorite map", "my favourite map",
        "what's my favorite world", "what is my favorite world", "what's my favourite world", "what is my favourite world", "my favorite world", "my favourite world",
        "which world do i play the most", "which map do i play the most", "where do i spend the most time", "what world do i spend the most time in",
        "what's my most played world", "what is my most played world", "my most played world", "my most visited world", "what's my most visited world",
    ],
    &[
        "c'est quoi ma map préférée", "quelle est ma map préférée", "ma map préférée", "quel est mon monde préféré", "mon monde préféré", "c'est quoi mon monde préféré",
        "quelle map je joue le plus", "quel monde je joue le plus", "où je passe le plus de temps", "dans quel monde je passe le plus de temps", "ma map la plus jouée",
    ],
    &["cuál es mi mapa favorito", "mi mapa favorito", "cuál es mi mundo favorito", "mi mundo favorito", "qué mundo juego más", "dónde paso más tiempo", "mi mundo más jugado"],
    &["qual é o meu mapa favorito", "meu mapa favorito", "qual é o meu mundo favorito", "meu mundo favorito", "qual mundo eu mais jogo", "onde passo mais tempo", "meu mundo mais jogado"],
    &["お気に入りのマップは", "お気に入りのワールドは", "一番遊んでるワールドは", "一番いるワールドは", "よく行くワールドは"],
];

const PLAYED_THIS_WEEK: [&[&str]; 5] = [
    &["how long did i play this week", "how much did i play this week", "how many hours did i play this week", "how long have i played this week", "my play time this week", "playtime this week", "how much time did i spend in vrchat this week"],
    &["combien de temps j'ai joué cette semaine", "combien j'ai joué cette semaine", "combien d'heures j'ai joué cette semaine", "mon temps de jeu cette semaine", "j'ai joué combien de temps cette semaine"],
    &["cuánto tiempo jugué esta semana", "cuánto jugué esta semana", "cuántas horas jugué esta semana", "mi tiempo de juego esta semana"],
    &["quanto tempo eu joguei esta semana", "quanto eu joguei esta semana", "quantas horas eu joguei esta semana", "meu tempo de jogo esta semana"],
    &["今週どれくらい遊んだ", "今週のプレイ時間", "今週何時間遊んだ"],
];

const TOP_PEOPLE: [&[&str]; 5] = [
    &["who do i spend the most time with", "who do i play with the most", "who do i hang out with the most", "who are my most played with friends", "who did i spend the most time with"],
    &["avec qui je passe le plus de temps", "avec qui je joue le plus", "avec qui j'ai passé le plus de temps", "c'est qui avec qui je joue le plus"],
    &["con quién paso más tiempo", "con quién juego más", "con quién pasé más tiempo"],
    &["com quem eu passo mais tempo", "com quem eu jogo mais", "com quem passei mais tempo"],
    &["誰と一番遊んでる", "誰と一番一緒にいる", "一番一緒に遊んでる人は"],
];

const WHO_TO_JOIN: [&[&str]; 5] = [
    &[
        "who should i join", "who can i join", "who could i join", "who do i join", "whom should i join", "who to join", "who should i play with", "who can i play with",
        "who could i play with", "which friend should i join", "which friends can i join", "what friends can i join", "which friend can i join", "who should i hang out with",
        "who can i hang out with", "tell me who i should join", "tell me who to join", "who should i go see", "who should i join right now", "who can i join right now", "who should i play with right now", "who can i play with right now", "who should i join tonight",
        "is there anyone i can join", "can i join anyone", "can i join someone", "find someone to join", "find me someone to join", "suggest someone to join",
    ],
    &[
        "qui je peux rejoindre", "qui puis je rejoindre", "qui est ce que je peux rejoindre", "qui je devrais rejoindre", "qui devrais je rejoindre", "qui rejoindre",
        "je rejoins qui", "je peux rejoindre qui", "je devrais rejoindre qui", "quel ami rejoindre", "quels amis je peux rejoindre", "avec qui je peux jouer",
        "avec qui je pourrais jouer", "avec qui jouer", "dis moi qui rejoindre", "dis moi qui je peux rejoindre", "dis moi qui je devrais rejoindre",
    ],
    &[
        "a quién me uno", "con quién me uno", "a quién puedo unirme", "a quién debería unirme", "a quién me puedo unir", "con quién puedo jugar", "con quién podría jugar",
        "con quién debería jugar", "a qué amigo me uno", "dime a quién unirme",
    ],
    &[
        "com quem eu posso jogar", "com quem posso jogar", "com quem eu devo jogar", "com quem eu jogo", "em quem eu entro", "quem eu posso acompanhar", "a quem eu me junto",
        "a quem posso me juntar", "em qual amigo eu entro", "me diz com quem jogar",
    ],
    &["誰にジョインすればいい", "誰にジョインできる", "誰にジョインしたらいい", "誰にjoinすればいい", "誰にjoinできる", "誰のところに行けばいい", "誰と遊べばいい", "誰と遊べる", "誰と遊ぼう"],
];

const ONLINE_SOON: [&[&str]; 5] = [
    &[
        "who might come online soon", "who will come online soon", "who's coming online soon", "who is coming online soon", "who might be online soon",
        "who will be online soon", "which friends might come online soon", "which friends will come online soon", "who is likely to come online",
        "who's likely to come online", "who could come online soon", "who usually comes online now", "who comes online soon",
    ],
    &[
        "qui pourrait se connecter bientôt", "qui va se connecter bientôt", "qui va bientôt se connecter", "qui sera en ligne bientôt", "qui va bientôt être en ligne",
        "quels amis vont se connecter bientôt", "qui risque de se connecter", "qui devrait se connecter bientôt", "qui se connecte bientôt",
    ],
    &["quién podría conectarse pronto", "quién se va a conectar pronto", "quién estará en línea pronto", "qué amigos se conectarán pronto", "quién se conecta pronto"],
    &["quem pode ficar online logo", "quem vai ficar online logo", "quem vai entrar em breve", "quem estará online em breve", "quais amigos vão ficar online em breve", "quem entra em breve"],
    &["もうすぐオンラインになりそうな人は", "誰がもうすぐインする", "もうすぐ来そうな友達", "もうすぐインしそうな人は", "そろそろインしそうなのは誰"],
];

fn questions() -> &'static HashMap<String, Question> {
    static TABLE: OnceLock<HashMap<String, Question>> = OnceLock::new();
    TABLE.get_or_init(|| {
        let mut out = HashMap::new();
        for (sentences, question) in [
            (WHO_IS_ONLINE, Question::WhoIsOnline),
            (WHERE_AM_I, Question::WhereAmI),
            (FAVORITE_WORLD, Question::FavoriteWorld),
            (PLAYED_THIS_WEEK, Question::PlayedThisWeek),
            (TOP_PEOPLE, Question::TopPeople),
            (ONLINE_SOON, Question::OnlineSoon),
            (WHO_TO_JOIN, Question::WhoToJoin),
        ] {
            for (lang, list) in sentences.iter().enumerate() {
                for s in list.iter() {
                    let k = if lang == 4 { key_ja(s) } else { key(s) };
                    if !k.is_empty() {
                        out.entry(k).or_insert(question);
                    }
                }
            }
        }
        out
    })
}

/// The question `sentence` is, when it is one of those the app answers by itself, said whole.
pub fn question(sentence: &str) -> Option<Question> {
    let sentence = sentence.trim();
    if sentence.is_empty() || sentence.chars().count() > 80 {
        return None;
    }
    let k = if japanese(sentence) { key_ja(sentence) } else { key(sentence) };
    questions().get(&k).copied()
}

#[cfg(test)]
mod question_tests {
    use super::*;

    #[test]
    fn who_is_online_and_where_am_i_are_known_in_every_language_and_nothing_more() {
        for said in ["who's online ?", "Who is online?", "N4N0, who's online", "qui est en ligne ?", "Qui est connecté", "¿Quién está en línea?", "quem está online?", "誰がオンライン？"] {
            assert_eq!(question(said), Some(Question::WhoIsOnline), "{said}");
        }
        for said in ["where am I?", "Où suis-je ?", "on est où", "¿Dónde estoy?", "onde estou", "ここはどこ"] {
            assert_eq!(question(said), Some(Question::WhereAmI), "{said}");
        }
        // Batch 1201 A3: the owner's own history, in every language.
        for said in ["what's my favorite map ?", "What is my favourite world?", "quelle est ma map préférée ?", "¿Cuál es mi mapa favorito?", "qual é o meu mapa favorito?", "お気に入りのマップは？"] {
            assert_eq!(question(said), Some(Question::FavoriteWorld), "{said}");
        }
        for said in ["how long did I play this week?", "combien de temps j'ai joué cette semaine ?", "¿Cuánto tiempo jugué esta semana?", "quanto tempo eu joguei esta semana?", "今週どれくらい遊んだ？"] {
            assert_eq!(question(said), Some(Question::PlayedThisWeek), "{said}");
        }
        for said in ["who do I spend the most time with?", "avec qui je passe le plus de temps ?", "¿Con quién paso más tiempo?", "com quem eu passo mais tempo?", "誰と一番遊んでる？"] {
            assert_eq!(question(said), Some(Question::TopPeople), "{said}");
        }
        // Batch 1214 step 4.
        for said in ["who might come online soon?", "Who will be online soon", "qui va se connecter bientôt ?", "¿Quién podría conectarse pronto?", "quem vai ficar online logo?", "もうすぐオンラインになりそうな人は？"] {
            assert_eq!(question(said), Some(Question::OnlineSoon), "{said}");
        }
        // Batch 1260: who is here to join, never who might come later.
        for said in ["Who should I join?", "N4N0, who can I join right now?", "tell me who I should join", "qui je peux rejoindre ?", "Je rejoins qui ?", "¿A quién me uno?", "com quem posso jogar?", "誰にジョインすればいい？"] {
            assert_eq!(question(said), Some(Question::WhoToJoin), "{said}");
        }
        assert_eq!(question("should I join Kira"), None, "a friend named: the model");
        assert_eq!(question("will Kira come online soon"), None, "a friend named: the model");
        assert_eq!(question("what's my favorite map in Japan"), None, "more than the question: the model");
        // More than the question: the model.
        for said in ["who is online in Midnight Rooftop", "who's online and invite Kira", "turn on fast walk", "is Kira online", "where am I going tonight"] {
            assert_eq!(question(said), None, "{said}");
        }
    }
}
