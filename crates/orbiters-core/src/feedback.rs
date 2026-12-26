//! What a member tells the Orbiters team from the app: an idea, a problem, a remark (contract `Docs/n4n0-feedback.md`). Where Orbiters has
//! `/n4n0/feedback` open it goes there; until then, or signed out, by the older routes: a problem by `/bugs`, the rest by `/n4n0/suggestions`,
//! where the team alone reads it.
//!
//! Only an idea is ever public, and only when its author's switch says so ([`New::public`]).

pub mod mine;

use crate::account::{self, Api, ApiError, Server};
use crate::diagnostics::prepared::Sealed;
use crate::diagnostics::send::Problem;
use orbiters_i18n::tr;
use std::time::Duration;

const TIMEOUT: Duration = Duration::from_secs(30);
/// The longest text, in characters.
pub const TEXT_MOST: usize = 2000;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Kind {
    #[default]
    Idea,
    Problem,
    Feedback,
}

impl Kind {
    pub const ALL: [Kind; 3] = [Kind::Idea, Kind::Problem, Kind::Feedback];

    pub fn key(self) -> &'static str {
        match self {
            Kind::Idea => "idea",
            Kind::Problem => "problem",
            Kind::Feedback => "feedback",
        }
    }
}

/// One of them, ready to go.
#[derive(Clone)]
pub struct New {
    pub kind: Kind,
    /// A problem's quick choice, by its name in the contract.
    pub choice: Option<&'static str>,
    pub text: String,
    /// The person's switch.
    pub switch: bool,
    /// An idea's or a remark's picture, a PNG; a problem's is in its report.
    pub picture: Option<std::sync::Arc<Vec<u8>>>,
    /// A problem's: the very bytes that were shown.
    pub report: Option<Sealed>,
    /// The same for the same content sent again.
    pub client_id: String,
}

impl New {
    /// Whether everybody may read it: an idea whose switch is on, never anything else, whatever the switch says.
    pub fn public(&self) -> bool {
        self.kind == Kind::Idea && self.switch
    }

    fn text(&self) -> String {
        self.text.trim().chars().take(TEXT_MOST).collect()
    }

    /// The body of `POST /n4n0/feedback`. The report's bytes are put in as they are.
    pub fn body(&self) -> Vec<u8> {
        use base64::Engine as _;
        let mut body = serde_json::json!({
            "kind": self.kind.key(),
            "text": self.text(),
            "source": "desktop",
            "voice": false,
            "app_version": crate::app_version(),
            "client_id": self.client_id,
        });
        if self.public() {
            body["public"] = true.into();
        }
        if self.kind == Kind::Problem {
            if let Some(choice) = self.choice {
                body["choice"] = choice.into();
            }
        } else if let Some(png) = &self.picture {
            body["picture"] = base64::engine::general_purpose::STANDARD.encode(png.as_slice()).into();
        }
        let mut bytes = serde_json::to_vec(&body).unwrap_or_default();
        if let (Kind::Problem, Some(report)) = (self.kind, &self.report) {
            bytes.pop();
            bytes.extend_from_slice(b",\"report\":");
            bytes.extend_from_slice(report.bytes());
            bytes.push(b'}');
        }
        bytes
    }
}

/// What became of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Went {
    /// Orbiters has it; whether its picture was kept, when it had one, and where everybody can read it, when it is public.
    Sent { picture: Option<bool>, url: Option<String> },
    /// Not taken, with Orbiters' words when it gave some.
    Refused(String),
    Unreached,
    /// Nobody is signed in any more, or somebody else is.
    SignedOut,
}

/// Orbiters and the sign-in of `member` ("production/42", as the pages know who is signed in), while it is still theirs.
fn sign_in(member: &str) -> Option<(Api, String)> {
    let server = Server::current();
    let account = account::read(server)?;
    let known = format!("{}/{}", server.cache_name(), account.user.as_deref()?);
    (known == member).then(|| (Api::at(server.api()), account.token))
}

/// Whether Orbiters takes feedback at `/n4n0/feedback` from `member`; none when it could not be asked.
pub fn is_open(member: &str) -> Option<bool> {
    let (api, token) = sign_in(member)?;
    ask_open(&api, &token)
}

fn ask_open(api: &Api, token: &str) -> Option<bool> {
    let request = api.agent().get(&api.url("n4n0/feedback/status")).config().timeout_global(Some(TIMEOUT)).http_status_as_error(false).build();
    let mut answer = request.header("Authorization", &format!("Bearer {token}")).call().ok()?;
    match answer.status().as_u16() {
        200 => Some(answer.body_mut().read_json::<serde_json::Value>().ok()?.get("open").and_then(serde_json::Value::as_bool) == Some(true)),
        404 => Some(false),
        _ => None,
    }
}

/// Sends it, as `member` or, for a problem, as nobody. Blocking.
pub fn send(new: &New, member: Option<&str>, open: bool) -> Went {
    if new.kind == Kind::Problem && (member.is_none() || !open) {
        let Some(report) = &new.report else { return Went::Refused(String::new()) };
        return match report.send() {
            Problem::Taken { picture } => Went::Sent { picture: report.has_picture().then_some(picture), url: None },
            Problem::Refused(_) => Went::Refused(String::new()),
            Problem::Unreached => Went::Unreached,
        };
    }
    let Some((api, token)) = member.and_then(sign_in) else { return Went::SignedOut };
    post(&api, &token, new, open)
}

fn post(api: &Api, token: &str, new: &New, open: bool) -> Went {
    let (path, body) = if open {
        ("n4n0/feedback", new.body())
    } else {
        // (`kind` tells a remark from an idea once Orbiters reads it; this route is the team's alone.)
        let body = serde_json::json!({ "text": new.text(), "source": "desktop", "app_version": crate::app_version(), "voice": false, "client_id": new.client_id, "kind": new.kind.key() });
        ("n4n0/suggestions", serde_json::to_vec(&body).unwrap_or_default())
    };
    let request = api.agent().post(&api.url(path)).config().timeout_global(Some(TIMEOUT)).http_status_as_error(false).build();
    let Ok(mut answer) = request.header("Authorization", &format!("Bearer {token}")).header("Content-Type", "application/json").send(&body[..]) else { return Went::Unreached };
    if answer.status().is_client_error() && !matches!(answer.status().as_u16(), 401 | 403) {
        // The N4N0 routes say why in `message`, not in `error` as the others do.
        let said = answer.body_mut().read_json::<serde_json::Value>().unwrap_or_default();
        return Went::Refused(said["message"].as_str().or(said["error"].as_str()).unwrap_or_default().to_string());
    }
    match Api::json::<serde_json::Value>(answer) {
        Ok(answer) => {
            let item = &answer["item"];
            let had = new.picture.is_some() || new.report.as_ref().is_some_and(Sealed::has_picture);
            Went::Sent { picture: (open && had).then(|| item["has_picture"] == true), url: item["public_url"].as_str().map(str::to_string) }
        }
        Err(e) => match e.downcast::<ApiError>() {
            Ok(e) if matches!(e.status, 401 | 403) => Went::SignedOut,
            Ok(_) => Went::Unreached,
            // Taken, and an answer nobody can read: said as sent, never sent twice by the person.
            Err(_) => Went::Sent { picture: None, url: None },
        },
    }
}

/// What the page says of who can read it, before it goes.
pub fn who_reads(kind: Kind, public: bool) -> &'static str {
    match (kind, public) {
        (Kind::Idea, true) => tr("Everybody can read it in the Idea Box, with your name. Switch this off if it holds anything private. What you and the team write to each other about it stays private."),
        _ => tr("Only you and the Orbiters team can read it."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diagnostics::prepared::Prepared;
    use std::io::{Read as _, Write as _};

    /// Takes one request, answers `status` and `answer`; the request's first line and its body.
    pub(super) fn orbiters(status: &'static str, answer: &'static str) -> (Api, std::thread::JoinHandle<(String, serde_json::Value)>) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let api = Api::at(&format!("http://{}/", listener.local_addr().unwrap()));
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let (mut got, mut part) = (Vec::new(), [0; 4096]);
            loop {
                let n = stream.read(&mut part).unwrap();
                got.extend_from_slice(&part[..n]);
                let Some(end) = got.windows(4).position(|w| w == b"\r\n\r\n") else { continue };
                let head = String::from_utf8_lossy(&got[..end]).into_owned();
                let length: usize = head.to_lowercase().lines().find_map(|l| l.strip_prefix("content-length:").map(|v| v.trim().parse().unwrap())).unwrap_or(0);
                if got.len() >= end + 4 + length {
                    stream.write_all(format!("HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}", answer.len()).as_bytes()).unwrap();
                    return (head.lines().next().unwrap().to_string(), serde_json::from_slice(&got[end + 4..]).unwrap_or_default());
                }
            }
        });
        (api, server)
    }

    fn new(kind: Kind) -> New {
        New { kind, choice: None, text: " A bigger clock ".into(), switch: true, picture: None, report: None, client_id: "0b9d5c1e000140008000000000000001".into() }
    }

    /// Whatever the switch says: a problem and a remark are never public, and an idea turned into one takes nothing along.
    #[test]
    fn only_an_idea_with_its_switch_on_is_public() {
        for kind in Kind::ALL {
            for switch in [true, false] {
                let body: serde_json::Value = serde_json::from_slice(&New { switch, ..new(kind) }.body()).unwrap();
                assert_eq!(body.get("public").is_some(), kind == Kind::Idea && switch, "{kind:?} {switch}");
            }
        }
    }

    #[test]
    fn a_problem_carries_the_very_bytes_that_were_shown() {
        let sealed = Prepared::sample("http://127.0.0.1:1/", &[("2026-12-24T14:29:01Z", "window: \"x\" l'été")]).seal("It stays", true, Some(b"png"));
        let body = New { choice: Some("menu_wrong"), report: Some(sealed.clone()), picture: Some(vec![1].into()), ..new(Kind::Problem) }.body();
        assert!(body.windows(sealed.bytes().len()).any(|w| w == sealed.bytes()));
        let read: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!((read["choice"].as_str(), read["report"]["picture"].as_str(), read.get("picture")), (Some("menu_wrong"), Some("cG5n"), None));
    }

    #[test]
    fn an_idea_goes_public_where_that_is_open_and_to_the_team_alone_where_not() {
        let (api, server) = orbiters("201 Created", r#"{"item":{"id":4,"public":true,"public_url":"https://orbiters.cc/proposals/31","has_picture":true}}"#);
        let idea = New { picture: Some(b"png".to_vec().into()), ..new(Kind::Idea) };
        assert_eq!(post(&api, "t", &idea, true), Went::Sent { picture: Some(true), url: Some("https://orbiters.cc/proposals/31".into()) });
        let (line, body) = server.join().unwrap();
        assert!(line.starts_with("POST /n4n0/feedback "), "{line}");
        assert_eq!((body["public"].as_bool(), body["text"].as_str(), body["picture"].as_str()), (Some(true), Some("A bigger clock"), Some("cG5n")));

        let (api, server) = orbiters("201 Created", "{}");
        assert_eq!(post(&api, "t", &idea, false), Went::Sent { picture: None, url: None });
        let (line, body) = server.join().unwrap();
        assert!(line.starts_with("POST /n4n0/suggestions "), "{line}");
        assert_eq!((body.get("public"), body.get("picture"), body["kind"].as_str()), (None, None, Some("idea")));
    }

    #[test]
    fn what_orbiters_answers_is_told_apart() {
        for (status, answer, went) in [
            ("401 Unauthorized", "{}", Went::SignedOut),
            ("429 Too Many Requests", r#"{"code":"rate_limited","message":"Wait a little."}"#, Went::Refused("Wait a little.".into())),
            ("503 Service Unavailable", "{}", Went::Unreached),
        ] {
            let (api, server) = orbiters(status, answer);
            assert_eq!(post(&api, "t", &new(Kind::Feedback), true), went, "{status}");
            server.join().unwrap();
        }
        for (status, answer, open) in [("200 OK", r#"{"open":true,"unread":0,"latest":null}"#, Some(true)), ("404 Not Found", r#"{"code":"not_found"}"#, Some(false)), ("500 Oops", "{}", None)] {
            let (api, server) = orbiters(status, answer);
            assert_eq!(ask_open(&api, "t"), open, "{status}");
            assert!(server.join().unwrap().0.starts_with("GET /n4n0/feedback/status "));
        }
        assert_eq!(send(&new(Kind::Idea), None, false), Went::SignedOut, "an idea needs a member");
    }
}
