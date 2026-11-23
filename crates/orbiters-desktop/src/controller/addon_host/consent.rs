//! The person's word for what of the add-on's reaches outside: what they allowed once and for all (Settings, off until they
//! switch it on, kept for that member alone), what was asked of them and answered, and what was done with it.
//!
//! The add-on reads none of this and answers none of it: it asks, and is refused, told that the person was asked, or let go
//! on once. What the person allowed is that one request, under that identity and from that session, for a short while.

use crate::addon::shown::{Class, Consent, Request, Use};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// How long a request waits for an answer, and an answer for the same request to be made again.
pub(super) const WAITS: Duration = Duration::from_secs(10 * 60);
/// Requests waiting at once, at most: more are refused until some are answered.
const REQUESTS: usize = 20;
/// Uses kept.
const USES: usize = 200;
/// Uses Settings shows.
pub(super) const SHOWN: usize = 20;

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Kept {
    /// By member: what they allowed, and what was done with it (newest last).
    members: BTreeMap<String, Member>,
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Member {
    allowed: Vec<Class>,
    uses: Vec<Use>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Answer {
    Waiting,
    Allowed,
    Refused,
}

/// A request, for one session under one identity.
struct Asked {
    shown: Request,
    session: u64,
    epoch: u64,
    /// What makes it the same request again.
    key: String,
    answer: Answer,
    at: Instant,
}

/// What came of asking.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Said {
    Yes,
    /// Off in Settings.
    Off,
    /// The person was asked; `true`: just now.
    Asked(bool),
    No,
}

pub(super) struct Book {
    kept: Kept,
    file: Option<PathBuf>,
    asked: Vec<Asked>,
    numbers: u64,
}

impl Book {
    /// What was kept in `file` (`None`: nowhere, tests). A file that cannot be read allows nothing.
    pub(super) fn at(file: Option<PathBuf>) -> Self {
        let kept = file.as_ref().and_then(|f| std::fs::read(f).ok()).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        Self { kept, file, asked: Vec::new(), numbers: 0 }
    }

    fn save(&self) -> Result<(), String> {
        let Some(file) = &self.file else { return Ok(()) };
        let bytes = serde_json::to_vec(&self.kept).map_err(|e| e.to_string())?;
        orbiters_core::write_atomic(file, &bytes).map_err(|e| e.to_string())
    }

    fn allowed(&self, member: &str, class: Class) -> bool {
        class.standing() && self.kept.members.get(member).is_some_and(|m| m.allowed.contains(&class))
    }

    /// Whether `class` may be done now, for `about`: the same `key` again is the same request. A yes counts as used.
    pub(super) fn ask(&mut self, member: &str, session: u64, epoch: u64, class: Class, key: &str, about: &str) -> Said {
        self.drop_old();
        if self.allowed(member, class) {
            // What was done is written before it is done: what cannot be shown to the person is not.
            return if self.used(member, class, about) { Said::Yes } else { Said::No };
        }
        if !class.asked() {
            return Said::Off;
        }
        if let Some(at) = self.asked.iter().position(|a| a.session == session && a.epoch == epoch && a.shown.class == class && a.key == key) {
            return match self.asked[at].answer {
                Answer::Waiting => Said::Asked(false),
                Answer::Refused => Said::No,
                Answer::Allowed => {
                    self.asked.remove(at);
                    if self.used(member, class, about) { Said::Yes } else { Said::No }
                }
            };
        }
        if self.asked.iter().filter(|a| a.answer == Answer::Waiting).count() >= REQUESTS {
            return Said::Asked(false);
        }
        self.numbers += 1;
        let shown = Request { id: self.numbers, class, about: about.chars().take(300).collect(), at: orbiters_core::visited::now() };
        self.asked.push(Asked { shown, session, epoch, key: key.to_string(), answer: Answer::Waiting, at: Instant::now() });
        Said::Asked(true)
    }

    fn used(&mut self, member: &str, class: Class, about: &str) -> bool {
        let m = self.kept.members.entry(member.to_string()).or_default();
        m.uses.push(Use { at: orbiters_core::visited::now(), class, about: about.chars().take(300).collect() });
        let old = m.uses.len().saturating_sub(USES);
        m.uses.drain(..old);
        match self.save() {
            Ok(()) => true,
            Err(e) => {
                eprintln!("what the add-on did could not be kept: {e}"); // i18n: not shown (diagnostics)
                false
            }
        }
    }

    /// The person's answer: for the identity it was asked under, and only while it waits.
    pub(super) fn answer(&mut self, epoch: u64, request: u64, allow: bool) {
        self.drop_old();
        if let Some(a) = self.asked.iter_mut().find(|a| a.shown.id == request && a.epoch == epoch && a.answer == Answer::Waiting) {
            a.answer = if allow { Answer::Allowed } else { Answer::Refused };
            a.at = Instant::now();
        }
    }

    /// The person allows a kind of thing once and for all, or no more.
    pub(super) fn permit(&mut self, member: &str, class: Class, on: bool) {
        if !class.standing() {
            return;
        }
        let m = self.kept.members.entry(member.to_string()).or_default();
        m.allowed.retain(|c| *c != class);
        if on {
            m.allowed.push(class);
            m.allowed.sort();
        }
        if let Err(e) = self.save() {
            eprintln!("what the add-on may do could not be kept: {e}"); // i18n: not shown (diagnostics)
            // What is not kept is not allowed; taken away, it is taken away now whatever the file says.
            if on {
                self.kept.members.entry(member.to_string()).or_default().allowed.retain(|c| *c != class);
            }
        }
    }

    fn drop_old(&mut self) {
        self.asked.retain(|a| a.at.elapsed() < WAITS);
    }

    /// A session ended, or the identity changed: what it asked is asked no more, and what was answered is not to be used.
    pub(super) fn forget(&mut self, keep: impl Fn(u64, u64) -> bool) {
        self.asked.retain(|a| keep(a.session, a.epoch));
    }

    /// What Settings shows `member` (nobody: nothing).
    pub(super) fn shown(&mut self, member: Option<&str>) -> Consent {
        self.drop_old();
        let Some(member) = member else { return Consent::default() };
        let m = self.kept.members.get(member).cloned().unwrap_or_default();
        Consent {
            allowed: m.allowed.into_iter().filter(|c| c.standing()).collect(),
            requests: self.asked.iter().filter(|a| a.answer == Answer::Waiting).map(|a| a.shown.clone()).collect(),
            uses: m.uses.into_iter().rev().take(SHOWN).collect(),
            held: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file() -> PathBuf {
        std::env::temp_dir().join(format!("orbiters-consent-{}.json", uuid::Uuid::new_v4().simple()))
    }

    #[test]
    fn nothing_is_allowed_until_the_person_says_so_and_only_for_the_member_who_did() {
        let mut book = Book::at(None);
        assert_eq!(book.ask("a", 1, 1, Class::Instances, "w", "a world"), Said::Off);
        assert_eq!(book.ask("a", 1, 1, Class::Labels, "w", "a label"), Said::Off);
        book.permit("a", Class::Instances, true);
        assert_eq!(book.ask("a", 1, 1, Class::Instances, "w", "a world"), Said::Yes);
        assert_eq!(book.ask("b", 1, 2, Class::Instances, "w", "a world"), Said::Off, "another member");
        assert_eq!(book.ask("a", 1, 1, Class::Labels, "w", "a label"), Said::Off, "another kind of thing");
        assert_eq!(book.shown(Some("a")).uses.len(), 1);
        assert!(book.shown(Some("b")).allowed.is_empty() && book.shown(None) == Consent::default());
        book.permit("a", Class::Instances, false);
        assert_eq!(book.ask("a", 1, 1, Class::Instances, "w", "a world"), Said::Off, "taken back");
        // Never once and for all.
        book.permit("a", Class::Environment, true);
        assert_eq!(book.ask("a", 1, 1, Class::Environment, "dev", "to development"), Said::Asked(true));
    }

    #[test]
    fn an_answer_is_for_one_request_of_one_session_under_one_identity_and_once() {
        let mut book = Book::at(None);
        assert_eq!(book.ask("a", 1, 1, Class::Publish, "p1", "picture 1"), Said::Asked(true));
        assert_eq!(book.ask("a", 1, 1, Class::Publish, "p1", "picture 1"), Said::Asked(false), "asked once");
        let id = book.shown(Some("a")).requests[0].id;
        book.answer(2, id, true);
        assert_eq!(book.ask("a", 1, 1, Class::Publish, "p1", "picture 1"), Said::Asked(false), "an answer under another identity is none");
        book.answer(1, id, true);
        assert_eq!(book.ask("a", 1, 1, Class::Publish, "p2", "picture 2"), Said::Asked(true), "another picture");
        assert_eq!(book.ask("a", 2, 1, Class::Publish, "p1", "picture 1"), Said::Asked(true), "another session");
        assert_eq!(book.ask("a", 1, 2, Class::Publish, "p1", "picture 1"), Said::Asked(true), "another identity");
        assert_eq!(book.ask("a", 1, 1, Class::Delete, "p1", "picture 1"), Said::Asked(true), "another thing done to it");
        assert_eq!(book.ask("a", 1, 1, Class::Publish, "p1", "picture 1"), Said::Yes);
        assert_eq!(book.ask("a", 1, 1, Class::Publish, "p1", "picture 1"), Said::Asked(true), "once");
        let id = book.shown(Some("a")).requests.last().unwrap().id;
        book.answer(1, id, false);
        assert_eq!(book.ask("a", 1, 1, Class::Publish, "p1", "picture 1"), Said::No);
        book.forget(|session, _| session != 1);
        assert!(book.asked.iter().all(|a| a.session == 2), "a session's end takes what it asked with it");
    }

    #[test]
    fn what_was_allowed_is_kept_and_a_file_that_cannot_be_read_or_written_allows_nothing() {
        let file = file();
        let mut book = Book::at(Some(file.clone()));
        book.permit("a", Class::Delete, true);
        assert_eq!(book.ask("a", 1, 1, Class::Delete, "p", "a picture"), Said::Yes);
        let mut again = Book::at(Some(file.clone()));
        assert_eq!((again.shown(Some("a")).allowed, again.shown(Some("a")).uses.len()), (vec![Class::Delete], 1));
        std::fs::write(&file, b"{ not json").unwrap();
        assert_eq!(Book::at(Some(file.clone())).ask("a", 1, 1, Class::Instances, "p", "x"), Said::Off);
        let _ = std::fs::remove_file(&file);
        // Nowhere to write: not allowed, and nothing is done that could not be shown.
        std::fs::create_dir_all(&file).unwrap();
        let mut book = Book::at(Some(file.clone()));
        book.permit("a", Class::Delete, true);
        assert!(book.shown(Some("a")).allowed.is_empty());
        assert_eq!(book.ask("a", 1, 1, Class::Delete, "p", "a picture"), Said::Asked(true));
        let id = book.shown(Some("a")).requests[0].id;
        book.answer(1, id, true);
        assert_eq!(book.ask("a", 1, 1, Class::Delete, "p", "a picture"), Said::No);
        let _ = std::fs::remove_dir_all(&file);
    }

    #[test]
    fn a_flood_of_requests_stops_at_a_bound() {
        let mut book = Book::at(None);
        for i in 0..200 {
            book.ask("a", 1, 1, Class::Publish, &format!("p{i}"), "x");
        }
        assert_eq!(book.shown(Some("a")).requests.len(), REQUESTS);
    }
}
