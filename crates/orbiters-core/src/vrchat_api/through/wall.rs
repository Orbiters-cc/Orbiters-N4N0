//! What leaves the signed-in computer for another one, decided there and by nothing the asking side says: which addresses are
//! pictures ([`Served::of`]), that what they gave is one ([`is_picture`]), and that no answer whatever carries a session
//! ([`carries_a_session`], asked for every answer in one place: [`super::desk::Desk::answer`]).

use crate::vrchat_api::{Client, Error, Result};
use base64::engine::general_purpose::{STANDARD_NO_PAD, URL_SAFE_NO_PAD};
use base64::Engine as _;
use serde_json::Value;

/// A picture larger than this is not passed on.
pub(super) const PICTURE_MOST: usize = 10 * 1024 * 1024;
/// VRChat sends a picture's address on to where it is stored, once; a few more are followed.
const HOPS: usize = 4;

/// An address pictures are served at, made anew of its checked parts: never the text that was asked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Served {
    pub(super) url: String,
    /// VRChat's own API gives a picture to a signed-in account alone; the stores' addresses carry what they need.
    signed: bool,
}

impl Served {
    pub(super) fn of(url: &str) -> Option<Served> {
        if url.len() > 2048 || !url.bytes().all(|b| b.is_ascii_graphic()) || url.contains(['#', '\\']) {
            return None;
        }
        let (host, rest) = url.strip_prefix("https://")?.split_once('/')?;
        let (path, query) = rest.split_once('?').map_or((rest, None), |(path, query)| (path, Some(query)));
        let steps: Vec<&str> = path.split('/').collect();
        match host {
            "api.vrchat.cloud" => {
                let number = |s: &str| !s.is_empty() && s.len() <= 6 && s.bytes().all(|b| b.is_ascii_digit());
                let file = |s: &str| s.len() <= 64 && s.strip_prefix("file_").is_some_and(|id| !id.is_empty() && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'));
                let path = match steps[..] {
                    ["api", "1", "image", id, version, size] if file(id) && number(version) && number(size) => format!("image/{id}/{version}/{size}"),
                    ["api", "1", "file", id, version, "file" | ""] | ["api", "1", "file", id, version] | ["api", "1", "file", id, version, "file", ""] if file(id) && number(version) => format!("file/{id}/{version}/file"),
                    _ => return None,
                };
                query.is_none().then(|| Served { url: format!("{}/{path}", crate::vrchat_api::BASE), signed: true })
            }
            "files.vrchat.cloud" | "assets.vrchat.com" => {
                if !steps.iter().all(|s| super::one_id(s)) {
                    return None;
                }
                let query = query.map(|q| format!("?{q}")).unwrap_or_default();
                Some(Served { url: format!("https://{host}/{}{query}", steps.join("/")), signed: false })
            }
            _ => None,
        }
    }
}

/// Whether `bytes` are a picture of a kind this app shows, by what they begin with.
pub(super) fn is_picture(bytes: &[u8]) -> bool {
    bytes.starts_with(b"\x89PNG\r\n\x1a\n")
        || bytes.starts_with(b"\xff\xd8\xff")
        || bytes.starts_with(b"GIF87a")
        || bytes.starts_with(b"GIF89a")
        || (bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP"))
}

impl Client {
    /// The picture at `served`: each address it is sent on to is checked as the first was, and what comes must be a picture.
    pub(super) fn picture_for(&mut self, mut served: Served) -> Result<Vec<u8>> {
        self.authenticated()?;
        // Whether VRChat's API gave this address, just now.
        let mut given = false;
        for _ in 0..HOPS {
            self.bare = !served.signed;
            self.sent_on = given && !served.signed;
            given = served.signed;
            let answered = self.request("images", "GET", served.url, None, None);
            self.bare = false;
            let r = answered?;
            if (200..300).contains(&r.status) {
                return if r.body.len() <= PICTURE_MOST && is_picture(&r.body) { Ok(r.body) } else { Err(Error::InvalidResponse) };
            }
            let to = r.location.ok_or(Error::UnsafeUrl)?;
            served = Served::of(&to).ok_or_else(|| {
                crate::vrchat_api::elsewhere(&to);
                Error::UnsafeUrl
            })?;
        }
        Err(Error::InvalidResponse)
    }

    /// The session's own values as they are now: what no answer may hold. Never logged, wiped once looked for.
    pub(super) fn session_values(&self) -> zeroize::Zeroizing<Vec<String>> {
        let mut values = Vec::new();
        for value in [&self.cookies.auth, &self.cookies.two_factor_auth] {
            values.push(value.clone());
            // The part that is the secret, whatever stands before it.
            if let Some((_, id)) = value.split_once('_') {
                values.push(id.to_string());
            }
        }
        values.retain(|v| v.len() >= 8);
        zeroize::Zeroizing::new(values)
    }
}

/// Whether `body` holds a session: one of `values` (this computer's own, now), as it is or written another way (percent, base64,
/// JSON's escapes); the shape of a VRChat cookie; or a field only the sign-in's own answers have.
///
/// The last two are looked for outside what people write themselves ([`people_write`]) alone: somebody's bio may say anything, and
/// must not keep an answer from anyone. The values are looked for everywhere.
pub(super) fn carries_a_session(body: &[u8], values: &[String]) -> bool {
    let words = zeroize::Zeroizing::new(values.iter().flat_map(|v| [v.clone(), crate::vrchat_api::encode(v), STANDARD_NO_PAD.encode(v), URL_SAFE_NO_PAD.encode(v)]).collect::<Vec<String>>());
    let known = |bytes: &[u8]| words.iter().any(|w| holds(bytes, w.as_bytes()));
    if known(body) {
        return true;
    }
    if is_picture(body) {
        return cookie_shape(body);
    }
    match serde_json::from_slice::<Value>(body) {
        Ok(v) => within(&v, false, &known),
        Err(_) => text_carries(body, false, &known),
    }
}

fn within(v: &Value, free: bool, known: &impl Fn(&[u8]) -> bool) -> bool {
    match v {
        Value::Object(o) => o.iter().any(|(name, v)| {
            let free = free || people_write(name);
            (!free && signs_in(name, v)) || text_carries(name.as_bytes(), free, known) || within(v, free, known)
        }),
        Value::Array(a) => a.iter().any(|v| within(v, free, known)),
        // An event's content is JSON in a string.
        Value::String(s) => text_carries(s.as_bytes(), free, known) || inner(s).is_some_and(|v| within(&v, free, known)),
        _ => false,
    }
}

/// `text`, decoded already, as it is, without its percent signs, and as the base64 it may be.
fn text_carries(text: &[u8], free: bool, known: &impl Fn(&[u8]) -> bool) -> bool {
    let says = |bytes: &[u8]| known(bytes) || (!free && cookie_shape(bytes));
    let unpadded = text.trim_ascii().split(|b| *b == b'=').next().unwrap_or_default();
    says(text) || (text.contains(&b'%') && says(&without_percent(text))) || [&STANDARD_NO_PAD, &URL_SAFE_NO_PAD].iter().any(|base64| base64.decode(unpadded).is_ok_and(|bytes| says(&bytes)))
}

fn without_percent(text: &[u8]) -> Vec<u8> {
    let digit = |i: usize| text.get(i).and_then(|b| (*b as char).to_digit(16));
    let (mut out, mut i) = (Vec::with_capacity(text.len()), 0);
    while i < text.len() {
        match (text[i], digit(i + 1), digit(i + 2)) {
            (b'%', Some(high), Some(low)) => {
                out.push((high * 16 + low) as u8);
                i += 3;
            }
            (byte, ..) => {
                out.push(byte);
                i += 1;
            }
        }
    }
    out
}

/// The JSON a string holds, if it is an object or a list.
pub(super) fn inner(s: &str) -> Option<Value> {
    s.trim_start().starts_with(['{', '[']).then(|| serde_json::from_str(s).ok()).flatten()
}

/// Whether what stands under `name` is words of people's own: a name, a bio, a status, a description, a message.
fn people_write(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    ["name", "bio", "biolinks", "links", "description", "message", "title", "text", "note", "pronouns", "rules", "tags", "statushistory"].iter().any(|end| name.ends_with(end))
}

/// Whether `body` holds `what`, ASCII letters of either case.
fn holds(body: &[u8], what: &[u8]) -> bool {
    let Some(first) = what.first() else { return false };
    body.len() >= what.len() && body[..=body.len() - what.len()].iter().enumerate().any(|(i, b)| b.eq_ignore_ascii_case(first) && body[i..i + what.len()].eq_ignore_ascii_case(what))
}

/// `authcookie_` and the beginning of its id.
fn cookie_shape(body: &[u8]) -> bool {
    const NAME: &[u8] = b"authcookie_";
    body.windows(NAME.len() + 9).any(|w| w[0].eq_ignore_ascii_case(&b'a') && w[..NAME.len()].eq_ignore_ascii_case(NAME) && w[NAME.len()..NAME.len() + 8].iter().all(u8::is_ascii_hexdigit) && w[NAME.len() + 8] == b'-')
}

fn signs_in(name: &str, v: &Value) -> bool {
    const FIELDS: [&str; 8] = ["token", "authtoken", "authcookie", "cookie", "cookies", "setcookie", "twofactorauth", "requirestwofactorauth"];
    let name: String = name.chars().filter(|c| c.is_ascii_alphanumeric()).map(|c| c.to_ascii_lowercase()).collect();
    FIELDS.contains(&name.as_str()) && !matches!(v, Value::Null | Value::Bool(_))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_addresses_pictures_are_served_at() {
        for (asked, made) in [
            ("https://api.vrchat.cloud/api/1/image/file_ab-1/2/256", "https://api.vrchat.cloud/api/1/image/file_ab-1/2/256"),
            ("https://api.vrchat.cloud/api/1/file/file_ab-1/2/", "https://api.vrchat.cloud/api/1/file/file_ab-1/2/file"),
            ("https://files.vrchat.cloud/A%20b(1).png?Expires=1&Signature=x~_", "https://files.vrchat.cloud/A%20b(1).png?Expires=1&Signature=x~_"),
            ("https://assets.vrchat.com/www/a.png", "https://assets.vrchat.com/www/a.png"),
        ] {
            assert_eq!(Served::of(asked).unwrap().url, made);
        }
        for no in [
            "https://api.vrchat.cloud/api/1/auth", "https://api.vrchat.cloud/api/1/auth/user", "https://api.vrchat.cloud/api/1/visits", "https://api.vrchat.cloud/api/1/file/file_a",
            "https://api.vrchat.cloud/api/1/image/../auth", "https://api.vrchat.cloud/api/1/image/%2e%2e/auth", "https://api.vrchat.cloud/api/1/image/file_a/1/../../../auth",
            "https://api.vrchat.cloud/api/1/image/file_a/1/256?x=1", "https://api.vrchat.cloud/api/1/image/file_a/1/256#/", "https://api.vrchat.cloud/api/1//image/file_a/1/256",
            "https://api.vrchat.cloud/api/1/image/file_a/1\\..\\auth", "https://api.vrchat.cloud/api/1/file/file_a/1/qfile", "https://api.vrchat.cloud/api/1/files",
            "http://api.vrchat.cloud/api/1/image/file_a/1/256", "https://api.vrchat.cloud:443/api/1/image/file_a/1/256", "https://x@api.vrchat.cloud/api/1/image/file_a/1/256",
            "https://API.vrchat.cloud/api/1/image/file_a/1/256", "https://files.vrchat.cloud/../a.png", "https://files.vrchat.cloud/%2e%2e/a.png", "https://files.vrchat.cloud.example/a.png",
            "https://vrchat.com/api/1/image/file_a/1/256", "https://api.vrchat.cloud", "",
        ] {
            assert_eq!(Served::of(no), None, "{no}");
        }
    }

    /// For another computer as for this one: a picture takes one turn, and none of it goes while VRChat's pause lasts.
    #[test]
    fn a_picture_for_another_computer_takes_one_turn() {
        use crate::locks::*;
        const API: &str = "https://api.vrchat.cloud/api/1/image/file_a/1/256";
        for pause in [false, true] {
            let (mut c, turns) = crate::vrchat_api::tests::storing("https://files.vrchat.cloud/a.png", None, pause);
            let got = c.picture_for(Served::of(API).unwrap());
            let turns = turns.locked();
            if pause {
                assert!(matches!(got, Err(Error::RateLimited(_))) && turns.len() == 1);
            } else {
                assert!(turns.len() == 2 && turns[0].1.is_some() && turns[0].1 == turns[1].1);
            }
        }
    }

    /// Only what the API itself gave goes without a turn: a store that sends a picture on to another is no way around the pace,
    /// for this computer's own pictures and for another's.
    #[test]
    fn a_store_that_sends_a_picture_on_takes_a_turn() {
        use crate::locks::*;
        const API: &str = "https://api.vrchat.cloud/api/1/image/file_a/1/256";
        let asks: [fn(&mut Client); 2] = [|c| drop(c.image(API)), |c| drop(c.picture_for(Served::of(API).unwrap()))];
        for ask in asks {
            let (mut c, turns) = crate::vrchat_api::tests::storing("https://files.vrchat.cloud/a.png", Some("https://assets.vrchat.com/a.png"), false);
            ask(&mut c);
            let turns = turns.locked();
            assert_eq!(turns.len(), 3);
            assert!(turns[0].1 == turns[1].1 && turns[2].1 > turns[1].1);
        }
    }

    #[test]
    fn a_session_is_known_in_whatever_it_stands() {
        let mine = ["0a1b2c3d-secret".to_string()];
        for yes in [
            &br#"{"displayName":"x 0a1b2c3d-secret"}"#[..], br#"{"ok":true,"token":"anything"}"#, br#"[{"a":{"Set-Cookie":["x"]}}]"#, br#"{"requiresTwoFactorAuth":["totp"]}"#,
            br#"{"location":"authcookie_01234567-89ab"}"#, b"not json AUTHCOOKIE_01234567-89ab", b"\xff\xd8\xff 0a1b2c3d-SECRET",
            // Written another way, in whatever a person may write too: escaped, with percent signs, as base64, as JSON in JSON.
            br#"{"bio":"0a1b2c3d\u002dsecret"}"#, br#"{"bio":"x 0a1b2c3d%2Dsecret"}"#, br#"{"bio":"YXV0aD0wYTFiMmMzZC1zZWNyZXQ="}"#, br#"{"note":"x MGExYjJjM2Qtc2VjcmV0"}"#,
            br#"{"type":"x","content":"{\"a\":\"0a1b2c3d\\u002dsecret\"}"}"#, br#"{"content":"{\"token\":\"anything\"}"}"#, br#"{"0a1b2c3d\u002dsecret":1}"#,
        ] {
            assert!(carries_a_session(yes, &mine), "{}", String::from_utf8_lossy(yes));
        }
        for no in [&br#"{"displayName":"Moss","bio":"my token is a cookie, authcookie_ or not","twoFactorAuthEnabled":true,"token":null}"#[..],
            // Whoever writes a cookie's shape into their own words keeps nobody from an answer.
            br#"[{"bio":"authcookie_01234567-89ab","bioLinks":["https://a.example/?authcookie_01234567-89ab"],"statusDescription":"{\"token\":\"x\"}"}]"#, b"\x89PNG\r\n\x1a\n....", b"", b"[]"] {
            assert!(!carries_a_session(no, &mine), "{}", String::from_utf8_lossy(no));
        }
    }
}
