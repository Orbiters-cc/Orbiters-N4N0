//! The links in the text VRChat's camera sees (the camera's Links button, beside its QR code): the lines the text reader
//! read (live translation's reader), and the web addresses in them as people write them on posters and signs.
//!
//! Written links rarely look like a QR code's: no scheme ("discord.gg/abc", "orbiters.cc"), cut across two lines
//! ("discord.gg/" over "abc"), glued to a label ("Discord:discord.gg/abc", "サイト：orbiters.cc"), in full-width letters, or
//! closing a sentence ("orbiters.cc."). These are read here. What is not there is never guessed: a missing dot, a comma read
//! for a dot, "l" for "1" make no link, and every link found is shown as it was read before the person opens one.
//! What opens is what a QR code's link opens through: [`crate::qr::web_link`] decides, the same for both.

use crate::qr::web_link;
use serde::{Deserialize, Serialize};

/// The most links offered from one picture (a poster with a few, read in the order they are written).
pub const MOST_LINKS: usize = 4;

/// A link read in the camera's picture.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReadLink {
    /// What opens, as a QR code's link would ([`web_link`]): `https://` put before an address written without one.
    pub url: String,
    /// The text as it was read (full-width letters as plain ones, the two halves of a cut link joined), shown with it.
    pub read: String,
}

impl ReadLink {
    /// What the person is shown: the address as written, its `https://` left out where it was not written.
    pub fn shown(&self) -> &str {
        &self.read
    }

    /// The host the link goes to, for its row's second line.
    pub fn host(&self) -> &str {
        let rest = self.url.split_once("://").map_or(self.url.as_str(), |(_, rest)| rest);
        rest.split(['/', '?', '#']).next().unwrap_or(rest)
    }
}

/// Endings longer than two letters that are web addresses' (two-letter ones are countries', all taken but a few file types).
/// Any other ending makes no link written without `http`: "Hello.txt", "image.png" and "notes.zip" are files on a sign more
/// often than sites.
const NAMED_ENDINGS: &[&str] = &[
    "com", "net", "org", "edu", "gov", "int", "info", "biz", "name", "mobi", "asia", "app", "dev", "xyz", "top", "vip", "pro", "one",
    "inc", "ltd", "llc", "moe", "club", "online", "site", "store", "shop", "tech", "live", "link", "world", "group", "social", "art",
    "studio", "games", "game", "page", "blog", "space", "fun", "wiki", "chat", "stream", "video", "music", "pics", "photo", "photos",
    "design", "cloud", "host", "network", "news", "media", "zone", "life", "love", "cafe", "bar", "party", "events", "land", "city",
    "town", "place", "center", "community", "team", "house", "works", "codes", "run", "tokyo", "fans", "fan", "lol", "gallery", "today",
    "email", "help", "guide", "support", "academy", "school", "event", "show", "tv", "website", "web", "cool", "gay", "rocks", "ninja",
    "tools", "software", "systems", "digital", "agency", "company", "global", "plus", "red", "blue", "pink", "black", "gold", "best",
];

/// Two-letter endings that are file types far more often than sites on a sign ("readme.md", "run.sh", "main.py").
const FILE_ENDINGS: &[&str] = &["md", "py", "sh"];

/// Characters a written link is made of (RFC 3986's, plus `%`); anything else ends it.
fn in_link(c: char) -> bool {
    c.is_ascii_alphanumeric() || "-._~:/?#[]@!$&'()*+,;=%".contains(c)
}

/// Full-width letters, digits and signs (Japanese and Chinese text) as the plain ones they stand for; the ideographic space as one.
fn plain(c: char) -> char {
    match c as u32 {
        0xFF01..=0xFF5E => char::from_u32(c as u32 - 0xFEE0).unwrap_or(c),
        0x3000 => ' ',
        _ => c,
    }
}

/// The runs of link characters in a line, in order.
fn runs(line: &str) -> Vec<String> {
    let line: String = line.chars().map(plain).collect();
    line.split(|c: char| !in_link(c)).filter(|r| !r.is_empty()).map(str::to_string).collect()
}

/// A run without what surrounds a link in a sentence: opening signs before it, the sentence's punctuation after it, a closing
/// bracket that opened nowhere in it.
fn trimmed(run: &str) -> &str {
    let mut s = run.trim_start_matches(|c: char| "([{'\"!?,;:.*<".contains(c));
    loop {
        let before = s;
        s = s.trim_end_matches(|c: char| ".,;:!?'\"*".contains(c));
        for (open, close) in [('(', ')'), ('[', ']')] {
            if s.ends_with(close) && s.matches(open).count() < s.matches(close).count() {
                s = &s[..s.len() - 1];
            }
        }
        if s == before {
            return s;
        }
    }
}

/// The link in a run with a label glued before it ("Discord:discord.gg/x", "web:https://a.com"): what follows the label's
/// colon. A colon of a scheme (`://`) or of a port (digits) is the link's own.
fn after_label(s: &str) -> &str {
    let mut from = 0;
    for (i, _) in s.match_indices(':') {
        let rest = &s[i + 1..];
        if rest.starts_with("//") {
            break;
        }
        let digits = rest.split(['/', '?', '#']).next().unwrap_or("");
        if !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        from = i + 1;
    }
    &s[from..]
}

/// Whether `host` is a web address's name written as people write one: two parts or more of letters, digits and dashes, and a
/// known ending ([`NAMED_ENDINGS`], or two letters but a few file types). Numbers ("12.30", "v1.2", "192.168.1.1") and
/// names without a dot ("localhost") are not.
fn written_host(host: &str) -> bool {
    let labels: Vec<&str> = host.split('.').collect();
    if labels.len() < 2 {
        return false;
    }
    let label = |l: &&str| !l.is_empty() && l.len() <= 63 && !l.starts_with('-') && !l.ends_with('-') && l.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
    if !labels.iter().all(label) {
        return false;
    }
    let ending = labels[labels.len() - 1].to_ascii_lowercase();
    if !ending.bytes().all(|b| b.is_ascii_alphabetic()) {
        return false;
    }
    match ending.len() {
        0 | 1 => false,
        2 => !FILE_ENDINGS.contains(&ending.as_str()),
        _ => NAMED_ENDINGS.contains(&ending.as_str()),
    }
}

/// The link a piece of text is, if it is one: with a scheme, only `http` and `https`, as a QR code's; without, a written
/// address ([`written_host`], no user name, no e-mail address), opened as `https`. Either way [`web_link`] has the last word.
fn link_of(text: &str) -> Option<ReadLink> {
    let text = after_label(trimmed(text));
    if text.is_empty() {
        return None;
    }
    if let Some((scheme, _)) = text.split_once("://") {
        if !scheme.eq_ignore_ascii_case("http") && !scheme.eq_ignore_ascii_case("https") {
            return None;
        }
        return web_link(text).ok().map(|url| ReadLink { url, read: text.to_string() });
    }
    let authority = text.split(['/', '?', '#']).next().unwrap_or("");
    if authority.contains('@') {
        return None;
    }
    let host = match authority.rsplit_once(':') {
        Some((host, port)) if !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit()) => host,
        Some(_) => return None,
        None => authority,
    };
    if !written_host(host) {
        return None;
    }
    web_link(&format!("https://{text}")).ok().map(|url| ReadLink { url, read: text.to_string() })
}

/// Whether a run cut at a line's end may go on on the next line: it ends where a link cannot (a slash, a dash, a dot, a query's
/// sign), or is a scheme alone.
fn cut(run: &str) -> bool {
    run.ends_with(['/', '-', '_', '.', '?', '=', '&', '#', ':'])
}

/// The links in lines of text read from one picture, in reading order (top to bottom, as given), each once, [`MOST_LINKS`] at
/// most. A link cut at a line's end is joined with the next line's first word when together they make one.
pub fn links_in<S: AsRef<str>>(lines: &[S]) -> Vec<ReadLink> {
    let lines: Vec<Vec<String>> = lines.iter().map(|l| runs(l.as_ref())).collect();
    let mut found: Vec<ReadLink> = Vec::new();
    let push = |link: ReadLink, found: &mut Vec<ReadLink>| {
        let key = |l: &ReadLink| l.url.trim_end_matches('/').to_ascii_lowercase();
        if !found.iter().any(|f| key(f) == key(&link)) {
            found.push(link);
        }
    };
    // The first run of a line already taken by the line before (the second half of a cut link).
    let mut taken_first = false;
    for (i, runs) in lines.iter().enumerate() {
        let skip_first = std::mem::take(&mut taken_first);
        for (k, run) in runs.iter().enumerate() {
            if k == 0 && skip_first {
                continue;
            }
            let last = k + 1 == runs.len();
            let next = lines.get(i + 1).and_then(|n| n.first());
            if let Some(next) = next.filter(|n| last && (cut(run) || n.starts_with(['/', '?', '#']))) {
                let lead = trimmed_start(run);
                if let Some(link) = link_of(&format!("{lead}{next}")).filter(|joined| link_of(run).is_none_or(|alone| joined.url.len() > alone.url.len() && !cut_sentence(run, next))) {
                    push(link, &mut found);
                    taken_first = true;
                    continue;
                }
            }
            if let Some(link) = link_of(run) {
                push(link, &mut found);
            }
        }
    }
    found.truncate(MOST_LINKS);
    found
}

/// A run without the opening signs before it (its end kept as it is, to be joined).
fn trimmed_start(run: &str) -> &str {
    run.trim_start_matches(|c: char| "([{'\"!?,;:*<".contains(c))
}

/// A whole link ending a sentence ("orbiters.cc.") with a new sentence on the next line ("Welcome"): not one link cut in two.
/// Only a dot, a dash or an underscore can end either; a dot before a capitalised word is a sentence's end.
fn cut_sentence(run: &str, next: &str) -> bool {
    let mut letters = next.chars();
    let sentence = letters.next().is_some_and(char::is_uppercase) && letters.next().is_some_and(char::is_lowercase);
    run.ends_with('.') && sentence
}

#[cfg(test)]
mod tests {
    use super::*;

    fn urls(lines: &[&str]) -> Vec<String> {
        links_in(lines).into_iter().map(|l| l.url).collect()
    }

    fn one(line: &str) -> Option<String> {
        let found = urls(&[line]);
        assert!(found.len() <= 1, "{line}: {found:?}");
        found.into_iter().next()
    }

    #[test]
    fn links_as_posters_write_them() {
        for (line, url) in [
            ("discord.gg/abc123", "https://discord.gg/abc123"),
            ("Join us: discord.gg/abc123", "https://discord.gg/abc123"),
            ("orbiters.cc", "https://orbiters.cc"),
            ("ORBITERS.CC", "https://ORBITERS.CC"),
            ("vrc.group/ORBT.1234", "https://vrc.group/ORBT.1234"),
            ("https://orbiters.cc/w/silent-dawn?from=qr", "https://orbiters.cc/w/silent-dawn?from=qr"),
            ("HTTPS://Orbiters.cc/A", "https://Orbiters.cc/A"),
            ("http://example.com", "http://example.com"),
            ("www.youtube.com/@orbiters", "https://www.youtube.com/@orbiters"),
            ("youtube.com/watch?v=dQw4w9WgXcQ&t=10", "https://youtube.com/watch?v=dQw4w9WgXcQ&t=10"),
            ("youtu.be/dQw4w9WgXcQ", "https://youtu.be/dQw4w9WgXcQ"),
            ("x.com/orbiters", "https://x.com/orbiters"),
            ("t.me/orbiters", "https://t.me/orbiters"),
            ("bit.ly/3abcDEF", "https://bit.ly/3abcDEF"),
            ("booth.pm/ja/items/123456", "https://booth.pm/ja/items/123456"),
            ("ko-fi.com/orbiters", "https://ko-fi.com/orbiters"),
            ("twitch.tv/orbiters", "https://twitch.tv/orbiters"),
            ("linktr.ee/orbiters", "https://linktr.ee/orbiters"),
            ("patreon.com/orbiters", "https://patreon.com/orbiters"),
            ("vrchat.com/home/world/wrld_4cf554b4-430c-4f8f-b53e-1f294eed230b", "https://vrchat.com/home/world/wrld_4cf554b4-430c-4f8f-b53e-1f294eed230b"),
            ("Discord:discord.gg/abc", "https://discord.gg/abc"),
            ("web:https://orbiters.cc", "https://orbiters.cc"),
            ("(discord.gg/abc)", "https://discord.gg/abc"),
            ("[orbiters.cc]", "https://orbiters.cc"),
            ("orbiters.cc/w/a_(b)", "https://orbiters.cc/w/a_(b)"),
            ("Visit orbiters.cc.", "https://orbiters.cc"),
            ("orbiters.cc:8443/x", "https://orbiters.cc:8443/x"),
            ("Shop: my-shop.booth.pm", "https://my-shop.booth.pm"),
        ] {
            assert_eq!(one(line).as_deref(), Some(url), "{line}");
        }
    }

    /// The five languages' punctuation around a link: Spanish's opening signs, French's spaced signs and guillemets, Japanese's
    /// full-width letters and signs glued to the link, Brazilian Portuguese's colon and full stop.
    #[test]
    fn the_five_languages_punctuation_is_left_out() {
        for (line, url) in [
            ("Join us at orbiters.cc!", "https://orbiters.cc"),
            ("¡Únete en discord.gg/abc!", "https://discord.gg/abc"),
            ("¿Ya viste orbiters.cc/es?", "https://orbiters.cc/es"),
            ("Rejoignez-nous : discord.gg/abc !", "https://discord.gg/abc"),
            ("Le site « orbiters.cc » est ouvert.", "https://orbiters.cc"),
            ("Plus d’infos sur orbiters.cc/fr…", "https://orbiters.cc/fr"),
            ("詳細はorbiters.ccへ", "https://orbiters.cc"),
            ("サイト：orbiters.cc。", "https://orbiters.cc"),
            ("「discord.gg/abc」に参加してね！", "https://discord.gg/abc"),
            ("ｄｉｓｃｏｒｄ．ｇｇ／ａｂｃ", "https://discord.gg/abc"),
            ("（orbiters.cc）", "https://orbiters.cc"),
            ("Acesse: orbiters.cc/pt.", "https://orbiters.cc/pt"),
            ("Entre no “discord.gg/abc”, galera!", "https://discord.gg/abc"),
        ] {
            assert_eq!(one(line).as_deref(), Some(url), "{line}");
        }
    }

    #[test]
    fn numbers_versions_files_and_abbreviations_are_no_links() {
        for line in [
            "v1.2", "Version 2.0.1", "12.30", "Open 12.30 - 18.00", "3.14", "10:30", "12/25", "1/2", "Room 3.5", "e.g.", "i.e.", "U.S.A.",
            "a.m.", "No.1", "Fig.3", "Ver.2", "St.Patrick", "Mr.Smith", "readme.md", "run.sh", "main.py", "image.png", "notes.txt",
            "archive.zip", "movie.mov", "test@example.com", "Contact: hello@orbiters.cc", "@orbiters", "localhost:3000", "192.168.1.10",
            "10.0.0.1/admin", "www.example", "orbiters,cc", "orbiters cc", "orbiterscc", "javascript:alert(1)", "steam://run/438100",
            "file:///C:/Windows/System32/calc.exe", "ftp://example.com/x", "ms-settings:privacy", "WIFI:S:home;T:WPA;P:secret;;",
            "3D", "A.I.", "...", "--", "https//orbiters.cc", "https://", "https://bank.com@evil.example/login", "Hello world",
            "出口はこちらです", "Добро пожаловать",
        ] {
            assert_eq!(one(line), None, "{line}");
        }
    }

    #[test]
    fn a_link_cut_across_two_lines_is_joined() {
        assert_eq!(urls(&["Discord: discord.gg/", "orbiters"]), ["https://discord.gg/orbiters"]);
        assert_eq!(urls(&["vrc.group/ORBT.", "1234"]), ["https://vrc.group/ORBT.1234"]);
        assert_eq!(urls(&["https://", "orbiters.cc/w/silent-dawn"]), ["https://orbiters.cc/w/silent-dawn"]);
        assert_eq!(urls(&["orbiters.", "cc/discord"]), ["https://orbiters.cc/discord"]);
        assert_eq!(urls(&["orbiters.cc", "/w/silent-dawn"]), ["https://orbiters.cc/w/silent-dawn"]);
        assert_eq!(urls(&["youtube.com/watch?v=", "dQw4w9WgXcQ"]), ["https://youtube.com/watch?v=dQw4w9WgXcQ"]);
        assert_eq!(urls(&["my-cool-", "world.com"]), ["https://my-cool-world.com"]);
        // What is joined is shown joined, as the person will open it.
        assert_eq!(links_in(&["discord.gg/", "orbiters"])[0].read, "discord.gg/orbiters");
    }

    #[test]
    fn a_link_ending_a_sentence_is_not_joined_with_the_next() {
        assert_eq!(urls(&["Visit orbiters.cc.", "Welcome to the club"]), ["https://orbiters.cc"]);
        assert_eq!(urls(&["See orbiters.cc.", "Discord"]), ["https://orbiters.cc"]);
        assert_eq!(urls(&["Read orbiters.cc/news.", "Welcome to the club"]), ["https://orbiters.cc/news"]);
        // Nothing to join: each line's link alone.
        assert_eq!(urls(&["orbiters.cc", "discord.gg/abc"]), ["https://orbiters.cc", "https://discord.gg/abc"]);
    }

    #[test]
    fn several_links_in_reading_order_each_once_and_four_at_most() {
        let poster = ["Website: orbiters.cc", "Discord discord.gg/abc · Twitter x.com/orbiters", "Orbiters.cc again", "booth.pm/x", "ko-fi.com/y"];
        assert_eq!(urls(&poster), ["https://orbiters.cc", "https://discord.gg/abc", "https://x.com/orbiters", "https://booth.pm/x"]);
        assert_eq!(MOST_LINKS, 4);
        assert!(urls(&[] as &[&str]).is_empty());
        assert!(urls(&["Welcome to the club", "出口はこちらです"]).is_empty());
    }

    /// What opens is what a QR code's link would open: the same check ([`web_link`]) has the last word, scheme put on
    /// lower case; the text shown is the text read.
    #[test]
    fn what_opens_passes_the_qr_code_s_check() {
        for link in links_in(&["discord.gg/abc", "HTTPS://Orbiters.cc/A", "ｏｒｂｉｔｅｒｓ．ｃｃ", "vrc.group/ORBT.1234"]) {
            assert_eq!(web_link(&link.url).as_deref(), Ok(link.url.as_str()), "{link:?}");
        }
        let link = &links_in(&["Discord: discord.gg/abc!"])[0];
        assert_eq!((link.shown(), link.host()), ("discord.gg/abc", "discord.gg"));
        let long = format!("orbiters.cc/{}", "x".repeat(crate::qr::MAX_LINK));
        assert!(links_in(&[long]).is_empty(), "too long for a QR code's link: too long here");
    }
}
