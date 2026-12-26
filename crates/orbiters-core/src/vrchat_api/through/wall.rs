//! What leaves the signed-in computer for another one, decided there and by nothing the asking side says: which addresses are
//! pictures ([`Served::of`]), that what they gave is one ([`is_picture`]), and that no answer whatever carries a session
//! ([`carries_a_session`], asked for every answer in one place: [`super::desk::Desk::answer`]).

use crate::vrchat_api::{Client, Error, Result};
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
        for _ in 0..HOPS {
            self.bare = !served.signed;
            let answered = self.request("images", "GET", served.url, None, None);
            self.bare = false;
            let r = answered?;
            if (200..300).contains(&r.status) {
                return if r.body.len() <= PICTURE_MOST && is_picture(&r.body) { Ok(r.body) } else { Err(Error::InvalidResponse) };
            }
            served = r.location.as_deref().and_then(Served::of).ok_or(Error::UnsafeUrl)?;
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

/// Whether `body` holds a session: one of `values` (this computer's own, now), the shape of a VRChat cookie, or a field only
/// the sign-in's own answers have.
pub(super) fn carries_a_session(body: &[u8], values: &[String]) -> bool {
    values.iter().any(|v| holds(body, v.as_bytes()) || holds(body, crate::vrchat_api::encode(v).as_bytes()))
        || cookie_shape(body)
        || (!is_picture(body) && serde_json::from_slice::<Value>(body).is_ok_and(|v| signs_in(&v)))
}

/// Whether `body` holds `what`, ASCII letters of either case.
fn holds(body: &[u8], what: &[u8]) -> bool {
    let Some(first) = what.first() else { return false };
    body.len() >= what.len() && body[..=body.len() - what.len()].iter().enumerate().any(|(i, b)| b.eq_ignore_ascii_case(first) && body[i..i + what.len()].eq_ignore_ascii_case(what))
}

/// `authcookie_` and the beginning of its id: the two words alone may stand in somebody's bio.
fn cookie_shape(body: &[u8]) -> bool {
    const NAME: &[u8] = b"authcookie_";
    body.windows(NAME.len() + 9).any(|w| w[0].eq_ignore_ascii_case(&b'a') && w[..NAME.len()].eq_ignore_ascii_case(NAME) && w[NAME.len()..NAME.len() + 8].iter().all(u8::is_ascii_hexdigit) && w[NAME.len() + 8] == b'-')
}

fn signs_in(v: &Value) -> bool {
    const FIELDS: [&str; 8] = ["token", "authtoken", "authcookie", "cookie", "cookies", "setcookie", "twofactorauth", "requirestwofactorauth"];
    match v {
        Value::Object(o) => o.iter().any(|(name, v)| {
            let name: String = name.chars().filter(|c| c.is_ascii_alphanumeric()).map(|c| c.to_ascii_lowercase()).collect();
            FIELDS.contains(&name.as_str()) && !matches!(v, Value::Null | Value::Bool(_)) || signs_in(v)
        }),
        Value::Array(a) => a.iter().any(signs_in),
        _ => false,
    }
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

    #[test]
    fn a_session_is_known_in_whatever_it_stands() {
        let mine = ["0a1b2c3d-secret".to_string()];
        for yes in [
            &br#"{"displayName":"x 0a1b2c3d-secret"}"#[..], br#"{"ok":true,"token":"anything"}"#, br#"[{"a":{"Set-Cookie":["x"]}}]"#, br#"{"requiresTwoFactorAuth":["totp"]}"#,
            br#"{"bio":"authcookie_01234567-89ab"}"#, b"not json AUTHCOOKIE_01234567-89ab", b"\xff\xd8\xff 0a1b2c3d-SECRET",
        ] {
            assert!(carries_a_session(yes, &mine), "{}", String::from_utf8_lossy(yes));
        }
        for no in [&br#"{"displayName":"Moss","bio":"my token is a cookie, authcookie_ or not","twoFactorAuthEnabled":true,"token":null}"#[..], b"\x89PNG\r\n\x1a\n....", b"", b"[]"] {
            assert!(!carries_a_session(no, &mine), "{}", String::from_utf8_lossy(no));
        }
    }
}
