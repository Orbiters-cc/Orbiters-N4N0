//! What became of what a member told the Orbiters team (contract `Docs/n4n0-feedback.md`): their own items, the conversation about each,
//! and what is new. Everything here blocks, and asks for `member` alone: somebody else signed in meanwhile is [`Fail::SignedOut`].

use super::{sign_in, Kind, TIMEOUT};
use crate::account::Api;
use orbiters_i18n::tr;
use serde::{Deserialize, Deserializer};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    #[default]
    New,
    Planned,
    Done,
    Declined,
}

/// Who a message is from: the member, the team (never which of them), or a change of status.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum From {
    You,
    #[default]
    Team,
    Status,
}

/// A word of a newer Orbiters reads as the default, never as an error.
fn word<'de, D: Deserializer<'de>, T: Default + serde::de::DeserializeOwned>(d: D) -> Result<T, D::Error> {
    Ok(serde_json::from_value(serde_json::Value::deserialize(d)?).unwrap_or_default())
}

fn kind<'de, D: Deserializer<'de>>(d: D) -> Result<Kind, D::Error> {
    let word = serde_json::Value::deserialize(d)?;
    Ok(Kind::ALL.into_iter().find(|kind| Some(kind.key()) == word.as_str()).unwrap_or(Kind::Feedback))
}

/// ISO 8601, in Unix seconds.
fn at<'de, D: Deserializer<'de>>(d: D) -> Result<u64, D::Error> {
    let text = String::deserialize(d)?;
    let at = time::OffsetDateTime::parse(&text, &time::format_description::well_known::Rfc3339).map_err(serde::de::Error::custom)?;
    Ok(at.unix_timestamp().max(0) as u64)
}

/// One thing sent.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Item {
    pub id: u64,
    #[serde(deserialize_with = "kind")]
    pub kind: Kind,
    /// A problem's quick choice, by its name in the contract.
    #[serde(default)]
    pub choice: Option<String>,
    #[serde(default)]
    pub text: String,
    #[serde(default, deserialize_with = "word")]
    pub status: Status,
    #[serde(default)]
    pub done_version: Option<String>,
    #[serde(default)]
    pub public: bool,
    #[serde(default)]
    pub public_url: Option<String>,
    /// The team took it out of the Idea Box: it stays private.
    #[serde(default)]
    pub withdrawn: bool,
    #[serde(default)]
    pub has_picture: bool,
    #[serde(default)]
    pub has_report: bool,
    #[serde(deserialize_with = "at")]
    pub created_at: u64,
    #[serde(deserialize_with = "at")]
    pub changed_at: u64,
    #[serde(default)]
    pub answered: bool,
    #[serde(default)]
    pub unread: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Message {
    pub id: u64,
    #[serde(default, deserialize_with = "word")]
    pub from: From,
    #[serde(default)]
    pub text: String,
    #[serde(default, deserialize_with = "word")]
    pub status: Status,
    #[serde(default)]
    pub done_version: Option<String>,
    #[serde(deserialize_with = "at")]
    pub created_at: u64,
}

/// `GET /n4n0/feedback`: newest first.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct Page {
    pub items: Vec<Item>,
    #[serde(default)]
    pub more: bool,
}

/// An item with its conversation, oldest first.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Talk {
    pub item: Item,
    pub messages: Vec<Message>,
}

/// The newest of the team's, in any item.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Latest {
    pub message: u64,
    pub item: u64,
    #[serde(default, deserialize_with = "word")]
    pub from: From,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct News {
    /// Items with something unread.
    #[serde(default)]
    pub unread: u32,
    #[serde(default)]
    pub latest: Option<Latest>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fail {
    Unreached,
    /// Nobody is signed in any more, or somebody else is.
    SignedOut,
    /// That item is not there any more, or Orbiters does not take these from this member.
    Gone,
    /// Not taken, with Orbiters' words when it gave some.
    Refused(String),
}

type Answer<T> = Result<T, Fail>;

/// How long a status takes at most: it is asked for on its own, in the background.
const STATUS_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(15);

fn answered(answer: Result<ureq::http::Response<ureq::Body>, ureq::Error>) -> Answer<ureq::http::Response<ureq::Body>> {
    let mut answer = answer.map_err(|_| Fail::Unreached)?;
    match answer.status().as_u16() {
        200..=299 => Ok(answer),
        401 | 403 => Err(Fail::SignedOut),
        404 => Err(Fail::Gone),
        400..=499 => {
            let said = answer.body_mut().read_json::<serde_json::Value>().unwrap_or_default();
            Err(Fail::Refused(said["message"].as_str().unwrap_or_default().to_string()))
        }
        _ => Err(Fail::Unreached),
    }
}

fn read_json<T: serde::de::DeserializeOwned>(answer: ureq::http::Response<ureq::Body>) -> Answer<T> {
    Api::json(answer).map_err(|_| Fail::Unreached)
}

struct Asker {
    api: Api,
    token: String,
}

impl Asker {
    fn of(member: &str) -> Answer<Self> {
        let (api, token) = sign_in(member).ok_or(Fail::SignedOut)?;
        Ok(Self { api, token })
    }

    fn get(&self, path: &str, timeout: std::time::Duration) -> Answer<ureq::http::Response<ureq::Body>> {
        let request = self.api.agent().get(&self.api.url(path)).config().timeout_global(Some(timeout)).http_status_as_error(false).build();
        answered(request.header("Authorization", &format!("Bearer {}", self.token)).call())
    }

    fn send(&self, method: &str, path: &str, body: &serde_json::Value) -> Answer<ureq::http::Response<ureq::Body>> {
        let url = self.api.url(path);
        let request = if method == "PATCH" { self.api.agent().patch(&url) } else { self.api.agent().post(&url) };
        let request = request.config().timeout_global(Some(TIMEOUT)).http_status_as_error(false).build();
        answered(request.header("Authorization", &format!("Bearer {}", self.token)).send_json(body))
    }

    fn list(&self, before: Option<u64>) -> Answer<Page> {
        let path = before.map_or_else(|| "n4n0/feedback".to_string(), |id| format!("n4n0/feedback?before={id}"));
        read_json(self.get(&path, TIMEOUT)?)
    }

    fn talk(&self, id: u64) -> Answer<Talk> {
        read_json(self.get(&format!("n4n0/feedback/{id}"), TIMEOUT)?)
    }

    fn picture(&self, id: u64) -> Answer<Vec<u8>> {
        let mut answer = self.get(&format!("n4n0/feedback/{id}/picture"), TIMEOUT)?;
        answer.body_mut().with_config().limit(4 * 1024 * 1024).read_to_vec().map_err(|_| Fail::Unreached)
    }

    fn say(&self, id: u64, text: &str, client_id: &str) -> Answer<Message> {
        #[derive(Deserialize)]
        struct Said {
            message: Message,
        }
        let text: String = text.trim().chars().take(super::TEXT_MOST).collect();
        read_json::<Said>(self.send("POST", &format!("n4n0/feedback/{id}/messages"), &serde_json::json!({ "text": text, "client_id": client_id }))?).map(|said| said.message)
    }

    fn read(&self, id: u64, up_to: u64) -> Answer<()> {
        self.send("POST", &format!("n4n0/feedback/{id}/read"), &serde_json::json!({ "up_to": up_to })).map(drop)
    }

    fn set_public(&self, id: u64, public: bool) -> Answer<Item> {
        #[derive(Deserialize)]
        struct Changed {
            item: Item,
        }
        read_json::<Changed>(self.send("PATCH", &format!("n4n0/feedback/{id}"), &serde_json::json!({ "public": public }))?).map(|changed| changed.item)
    }

    /// One already gone is deleted all the same.
    fn delete(&self, id: u64) -> Answer<()> {
        let request = self.api.agent().delete(&self.api.url(&format!("n4n0/feedback/{id}"))).config().timeout_global(Some(TIMEOUT)).http_status_as_error(false).build();
        match answered(request.header("Authorization", &format!("Bearer {}", self.token)).call()) {
            Ok(_) | Err(Fail::Gone) => Ok(()),
            Err(e) => Err(e),
        }
    }
}

/// The member's own, newest first; those before `before`. [`Fail::Gone`]: Orbiters does not take these from them.
pub fn list(member: &str, before: Option<u64>) -> Answer<Page> {
    Asker::of(member)?.list(before)
}

pub fn talk(member: &str, id: u64) -> Answer<Talk> {
    Asker::of(member)?.talk(id)
}

/// The picture that went with it (a PNG).
pub fn picture(member: &str, id: u64) -> Answer<Vec<u8>> {
    Asker::of(member)?.picture(id)
}

/// The member's next words. `client_id`: the same for the same words sent again.
pub fn say(member: &str, id: u64, text: &str, client_id: &str) -> Answer<Message> {
    Asker::of(member)?.say(id, text, client_id)
}

/// Read up to that message.
pub fn read(member: &str, id: u64, up_to: u64) -> Answer<()> {
    Asker::of(member)?.read(id, up_to)
}

pub fn set_public(member: &str, id: u64, public: bool) -> Answer<Item> {
    Asker::of(member)?.set_public(id, public)
}

pub fn delete(member: &str, id: u64) -> Answer<()> {
    Asker::of(member)?.delete(id)
}

/// What is new, with the credential the asker holds (`controller/feedback_news.rs`).
pub fn news(api: &Api, token: &str) -> Answer<News> {
    let asker = Asker { api: api.clone(), token: token.to_string() };
    read_json(asker.get("n4n0/feedback/status", STATUS_TIMEOUT)?)
}

/// What a status is called: a problem is fixed, the rest is made.
pub fn status_words(kind: Kind, status: Status, version: Option<&str>) -> String {
    let problem = kind == Kind::Problem;
    match (status, version.filter(|v| !v.is_empty())) {
        (Status::New, _) => tr("Received").to_string(),
        (Status::Planned, _) if problem => tr("Being fixed").to_string(),
        (Status::Planned, _) => tr("Planned").to_string(),
        (Status::Done, Some(version)) if problem => orbiters_i18n::tr!("Fixed in {version}", version = version),
        (Status::Done, Some(version)) => orbiters_i18n::tr!("Made in {version}", version = version),
        (Status::Done, None) if problem => tr("Fixed").to_string(),
        (Status::Done, None) => tr("Made").to_string(),
        (Status::Declined, _) => tr("Not planned").to_string(),
    }
}

/// Why something did not happen, for the person.
pub fn fail_words(fail: &Fail) -> String {
    match fail {
        Fail::Unreached => tr("Orbiters could not be reached.").to_string(),
        Fail::SignedOut => tr("Your sign-in ended. Sign in again.").to_string(),
        Fail::Gone => tr("This is not there any more.").to_string(),
        Fail::Refused(why) if !why.is_empty() => why.clone(),
        Fail::Refused(_) => tr("Orbiters did not take it.").to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::orbiters;
    use super::*;

    const ITEM: &str = r#"{"item":{"id":41,"kind":"problem","choice":"menu_wrong","text":"It stays after I close it.","status":"done","done_version":"0.3.18","public":false,"public_url":null,"withdrawn":false,"has_picture":true,"has_report":true,"created_at":"2026-12-24T12:00:05.000Z","changed_at":"2026-12-25T09:30:00.000Z","answered":false,"unread":true},"messages":[{"id":901,"from":"team","text":"Does it happen in desktop mode too?","status":null,"done_version":null,"created_at":"2026-12-24T13:00:00.000Z"},{"id":913,"from":"status","text":"","status":"done","done_version":"0.3.18","created_at":"2026-12-25T09:30:00.000Z"}]}"#;

    fn asking<T>(status: &'static str, answer: &'static str, ask: impl FnOnce(&Asker) -> Answer<T>) -> (Answer<T>, String, serde_json::Value) {
        let (api, server) = orbiters(status, answer);
        let went = ask(&Asker { api, token: "t".into() });
        let (line, body) = server.join().unwrap();
        (went, line, body)
    }

    #[test]
    fn the_contracts_examples_read() {
        let (talk, line, _) = asking("200 OK", ITEM, |a| a.talk(41));
        let talk = talk.unwrap();
        assert!(line.starts_with("GET /n4n0/feedback/41 "), "{line}");
        assert_eq!((talk.item.kind, talk.item.status, talk.item.created_at), (Kind::Problem, Status::Done, 1_798_113_605));
        assert_eq!(talk.messages.iter().map(|m| m.from).collect::<Vec<_>>(), [From::Team, From::Status]);
        let (news, line, _) = asking("200 OK", r#"{"open":true,"unread":1,"latest":{"message":913,"item":41,"from":"status","status":"done","done_version":"0.3.18"}}"#, |a| news(&a.api, &a.token));
        assert!(line.starts_with("GET /n4n0/feedback/status "), "{line}");
        assert_eq!(news.unwrap(), News { unread: 1, latest: Some(Latest { message: 913, item: 41, from: From::Status }) });
        let (page, line, _) = asking("200 OK", r#"{"items":[],"more":false}"#, |a| a.list(Some(17)));
        assert!(line.starts_with("GET /n4n0/feedback?before=17 "), "{line}");
        assert_eq!(page.unwrap(), Page::default());
    }

    /// Words a newer Orbiters may say.
    #[test]
    fn an_unknown_word_is_no_error() {
        let item: Item = serde_json::from_str(r#"{"id":1,"kind":"wish","status":"parked","created_at":"2026-12-24T12:00:05Z","changed_at":"2026-12-24T12:00:05Z"}"#).unwrap();
        assert_eq!((item.kind, item.status), (Kind::Feedback, Status::New));
    }

    #[test]
    fn what_is_asked_and_what_comes_back() {
        let (said, line, body) = asking("201 Created", r#"{"message":{"id":902,"from":"you","text":"Only in VR.","created_at":"2026-12-24T13:05:00.000Z"}}"#, |a| a.say(41, " Only in VR. ", "client-id-1"));
        assert_eq!((said.unwrap().id, body["text"].as_str(), body["client_id"].as_str()), (902, Some("Only in VR."), Some("client-id-1")));
        assert!(line.starts_with("POST /n4n0/feedback/41/messages "), "{line}");
        let (went, line, body) = asking("409 Conflict", r#"{"code":"withdrawn","message":"The team took it out."}"#, |a| a.set_public(41, true));
        assert_eq!((went, body["public"].as_bool()), (Err(Fail::Refused("The team took it out.".into())), Some(true)));
        assert!(line.starts_with("PATCH /n4n0/feedback/41 "), "{line}");
        let (went, line, _) = asking("404 Not Found", "{}", |a| a.delete(41));
        assert_eq!(went, Ok(()), "already gone");
        assert!(line.starts_with("DELETE /n4n0/feedback/41 "), "{line}");
        assert_eq!(asking("404 Not Found", "{}", |a| a.talk(41)).0, Err(Fail::Gone));
        assert_eq!(asking("401 Unauthorized", "{}", |a| a.read(41, 913)).0, Err(Fail::SignedOut));
        assert_eq!(asking("502 Bad Gateway", "", |a| a.list(None)).0, Err(Fail::Unreached));
    }

    #[test]
    fn a_problem_is_fixed_and_an_idea_is_made() {
        assert_eq!(status_words(Kind::Problem, Status::Done, Some("0.3.18")), "Fixed in 0.3.18");
        assert_eq!(status_words(Kind::Idea, Status::Done, Some("0.3.18")), "Made in 0.3.18");
        assert_eq!(status_words(Kind::Idea, Status::Done, Some("")), "Made");
        assert_eq!(status_words(Kind::Feedback, Status::Declined, None), "Not planned");
    }
}
