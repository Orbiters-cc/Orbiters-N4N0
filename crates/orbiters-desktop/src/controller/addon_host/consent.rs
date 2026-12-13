//! The person's word for what of the add-on's reaches outside: what they allowed once and for all (Settings, off until they
//! switch it on, kept for that member alone), what was asked of them and answered, and what came of it.
//!
//! The add-on reads none of this and answers none of it: it asks, and is refused, told that the person was asked, or let go
//! on. What the person allowed is that one request, under that identity and from that session, for a short while.
//!
//! Asking gives an [`Approval`], which allows nothing by itself: every step of what it is for asks [`Book::holds`] again, and
//! it holds only while what it stands on is still there (the permission still on; the answer not taken back since).

use crate::addon::shown::{Class, Consent, Item, Outcome, Request, Use};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// How long a request waits for an answer, and an answer for the same request to be made again.
pub(super) const WAITS: Duration = Duration::from_secs(10 * 60);
/// Requests waiting at once, of one session and in all: more are refused until some are answered.
const REQUESTS_EACH: usize = 3;
const REQUESTS: usize = 12;
/// What is kept of requests answered, whatever became of them.
const ANSWERED: usize = 64;
/// Uses kept.
const USES: usize = 200;
/// Uses Settings shows.
pub(super) const SHOWN: usize = 20;
/// The longest text of a request, and the longest name of somebody else's in one.
const ABOUT: usize = 300;
const NAME: usize = 60;

#[derive(Clone, Default, Serialize, Deserialize)]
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
    /// What was allowed is being done.
    Used,
    /// Allowed, and not made again in time.
    Lapsed,
}

/// A request, for one session under one identity.
struct Asked {
    shown: Request,
    member: String,
    session: u64,
    epoch: u64,
    /// What makes it the same request again.
    key: String,
    answer: Answer,
    at: Instant,
}

/// What a request stands on: the permission that was on, or the person's answer to it. Worth nothing without
/// [`Book::holds`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Approval {
    pub class: Class,
    /// What it was asked for, exactly.
    pub key: String,
    member: String,
    session: u64,
    epoch: u64,
    /// The answer's request (`None`: the permission).
    once: Option<u64>,
    /// Its line in what the person is shown.
    used: u64,
}

/// What came of asking.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) enum Said {
    Yes(Approval),
    /// Off in Settings.
    Off,
    /// The person was asked; `true`: just now.
    Asked(bool),
    No,
    /// They said yes, and it was not asked again in time: asked once more, they are asked again.
    Lapsed,
    /// Too many requests wait already: they were not asked.
    Full,
    /// Being done already, on that answer.
    Doing,
    /// What is done could not be written down: it is not done.
    Unkept,
}

/// A name somebody else chose (a world's, a file's), as a request shows it: on one line, nothing that reorders or hides text,
/// and never long enough to push out what is asked.
pub(super) fn told(name: &str) -> String {
    let flat = flat(name);
    match flat.char_indices().nth(NAME) {
        Some((at, _)) => format!("{}…", flat[..at].trim_end()),
        None => flat,
    }
}

/// Any text somebody else chose, on one line, with nothing in it that reorders or hides text.
pub(super) fn flat(text: &str) -> String {
    let hides = |c: char| c.is_control() || matches!(c, '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}' | '\u{61c}' | '\u{ad}');
    let flat: String = text.chars().map(|c| if hides(c) { ' ' } else { c }).collect();
    flat.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub(super) struct Book {
    kept: Kept,
    file: Option<PathBuf>,
    asked: Vec<Asked>,
    numbers: u64,
}

impl Book {
    /// What was kept in `file` (`None`: nowhere, tests). A file that cannot be read, or made out, allows nothing, and is kept
    /// as it is beside the one that is written next (`orbiters_core::write_atomic` does that for one that was not read).
    pub(super) fn at(file: Option<PathBuf>) -> Self {
        let text = file.as_ref().and_then(|f| orbiters_core::read_text(f).ok()).flatten();
        let kept = text.and_then(|text| {
            let kept = serde_json::from_str(&text);
            if let (Err(_), Some(file)) = (&kept, &file) {
                orbiters_core::keep_aside(file);
            }
            kept.ok()
        });
        let kept = kept.unwrap_or_default();
        Self { kept, file, asked: Vec::new(), numbers: 0 }
    }

    /// Keeps `next` in place of what there was, or leaves everything as it was.
    fn keep(&mut self, next: Kept) -> Result<(), String> {
        if let Some(file) = &self.file {
            let bytes = serde_json::to_vec(&next).map_err(|e| e.to_string())?;
            orbiters_core::write_atomic(file, &bytes).map_err(|e| e.to_string())?;
        }
        self.kept = next;
        Ok(())
    }

    fn number(&mut self) -> u64 {
        self.numbers += 1;
        self.numbers
    }

    fn allowed(&self, member: &str, class: Class) -> bool {
        class.standing() && self.kept.members.get(member).is_some_and(|m| m.allowed.contains(&class))
    }

    /// Whether `class` may be done, for `about`: the same `key` again is the same request. A yes is written down as begun.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn ask(&mut self, member: &str, session: u64, epoch: u64, class: Class, key: &str, about: &str, items: &[Item]) -> Said {
        self.drop_old();
        if self.allowed(member, class) {
            return self.begin(member, session, epoch, class, key, about, None);
        }
        if !class.asked() {
            return Said::Off;
        }
        if let Some(at) = self.asked.iter().position(|a| a.session == session && a.epoch == epoch && a.shown.class == class && a.key == key) {
            return match self.asked[at].answer {
                Answer::Waiting => Said::Asked(false),
                Answer::Refused => Said::No,
                Answer::Used => Said::Doing,
                Answer::Lapsed => {
                    self.asked.remove(at);
                    Said::Lapsed
                }
                Answer::Allowed => {
                    let id = self.asked[at].shown.id;
                    let said = self.begin(member, session, epoch, class, key, about, Some(id));
                    if matches!(said, Said::Yes(_)) {
                        self.asked[at].answer = Answer::Used;
                        self.asked[at].at = Instant::now();
                    }
                    said
                }
            };
        }
        let waiting = |of: Option<u64>| self.asked.iter().filter(|a| a.answer == Answer::Waiting && of.is_none_or(|s| s == a.session)).count();
        if waiting(Some(session)) >= REQUESTS_EACH || waiting(None) >= REQUESTS {
            return Said::Full;
        }
        let id = self.number();
        let shown = Request { id, class, about: about.chars().take(ABOUT).collect(), items: items.to_vec(), at: orbiters_core::visited::now() };
        self.asked.push(Asked { shown, member: member.into(), session, epoch, key: key.into(), answer: Answer::Waiting, at: Instant::now() });
        Said::Asked(true)
    }

    /// What is begun is written before it is: what cannot be shown to the person is not done.
    #[allow(clippy::too_many_arguments)]
    fn begin(&mut self, member: &str, session: u64, epoch: u64, class: Class, key: &str, about: &str, once: Option<u64>) -> Said {
        let id = self.number();
        let mut next = self.kept.clone();
        let m = next.members.entry(member.to_string()).or_default();
        let at = orbiters_core::visited::now();
        // A number of this run of the app's, told from earlier runs' by its time.
        let used = (at << 20) | (id & 0xf_ffff);
        m.uses.push(Use { at, class, about: about.chars().take(ABOUT).collect(), outcome: Outcome::Begun, id: used });
        let old = m.uses.len().saturating_sub(USES);
        m.uses.drain(..old);
        match self.keep(next) {
            Ok(()) => Said::Yes(Approval { class, key: key.into(), member: member.into(), session, epoch, once, used }),
            Err(e) => {
                log_warn!("what the add-on does could not be kept: {e}", e = e); // i18n: not shown (diagnostics)
                Said::Unkept
            }
        }
    }

    /// Whether `approval` still stands for `class`, for that member, session and identity: the permission is still on; or the
    /// answer has not been taken back, and is for exactly `key`.
    pub(super) fn holds(&self, approval: &Approval, member: &str, session: u64, epoch: u64, class: Class, key: &str) -> bool {
        let a = approval;
        let same = a.class == class && a.member == member && a.session == session && a.epoch == epoch;
        same && match a.once {
            None => self.allowed(member, class),
            // For those very things, as they were when the person was asked.
            Some(id) => a.key == key && self.asked.iter().any(|q| q.shown.id == id && q.answer == Answer::Used && q.member == member && q.session == session && q.epoch == epoch && q.shown.class == class && q.key == key),
        }
    }

    /// What `approval` was for is over, as `outcome` says: it allows nothing more.
    pub(super) fn over(&mut self, approval: &Approval, outcome: Outcome) {
        if let Some(id) = approval.once {
            self.asked.retain(|q| q.shown.id != id);
        }
        let mut next = self.kept.clone();
        let line = next.members.get_mut(&approval.member).and_then(|m| m.uses.iter_mut().rev().find(|u| u.id == approval.used));
        let Some(line) = line.filter(|u| u.outcome == Outcome::Begun) else { return };
        line.outcome = outcome;
        if let Err(e) = self.keep(next) {
            log_warn!("what came of the add-on's work could not be kept: {e}", e = e); // i18n: not shown (diagnostics)
        }
    }

    /// [`Book::over`], when it stood on anything.
    pub(super) fn over_if(&mut self, approval: Option<&Approval>, outcome: Outcome) {
        if let Some(approval) = approval {
            self.over(approval, outcome);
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

    /// The person allows a kind of thing once and for all, or no more. An error: it could not be kept (allowed: it is not;
    /// taken back: it is, until the app starts again).
    pub(super) fn permit(&mut self, member: &str, class: Class, on: bool) -> Result<(), String> {
        if !class.standing() {
            return Ok(());
        }
        let mut next = self.kept.clone();
        let m = next.members.entry(member.to_string()).or_default();
        m.allowed.retain(|c| *c != class);
        if on {
            m.allowed.push(class);
            m.allowed.sort();
        }
        let forgotten = next.clone();
        self.keep(next).inspect_err(|e| {
            log_warn!("what the add-on may do could not be kept: {e}", e = e); // i18n: not shown (diagnostics)
            // Taken away, it is taken away now whatever the file says.
            if !on {
                self.kept = forgotten;
            }
        })
    }

    fn drop_old(&mut self) {
        for a in &mut self.asked {
            if a.answer == Answer::Allowed && a.at.elapsed() >= WAITS {
                a.answer = Answer::Lapsed;
                a.at = Instant::now();
            }
        }
        self.asked.retain(|a| a.answer == Answer::Used || a.at.elapsed() < WAITS);
        let answered = self.asked.iter().filter(|a| matches!(a.answer, Answer::Refused | Answer::Lapsed)).count();
        for _ in ANSWERED..answered {
            if let Some(at) = self.asked.iter().position(|a| matches!(a.answer, Answer::Refused | Answer::Lapsed)) {
                self.asked.remove(at);
            }
        }
    }

    /// What was asked or answered for a session that ended or an identity that changed (`keep` of it: no), or before the person
    /// turned it all off (`keep` of none), is asked no more and stands for nothing.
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
            requests: self.asked.iter().filter(|a| a.answer == Answer::Waiting && a.member == member).map(|a| a.shown.clone()).collect(),
            uses: m.uses.into_iter().rev().take(SHOWN).collect(),
            held: false,
        }
    }

    /// What was asked longer ago than it may wait.
    #[cfg(test)]
    pub(super) fn long_ago(&mut self) {
        for a in &mut self.asked {
            a.at -= WAITS;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file() -> PathBuf {
        std::env::temp_dir().join(format!("orbiters-consent-{}.json", uuid::Uuid::new_v4().simple()))
    }

    fn yes(said: Said) -> Approval {
        match said {
            Said::Yes(approval) => approval,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn nothing_is_allowed_until_the_person_says_so_and_only_for_the_member_who_did() {
        let mut book = Book::at(None);
        assert_eq!(book.ask("a", 1, 1, Class::Instances, "w", "a world", &[]), Said::Off);
        assert_eq!(book.ask("a", 1, 1, Class::Labels, "w", "a label", &[]), Said::Off);
        book.permit("a", Class::Instances, true).unwrap();
        let approval = yes(book.ask("a", 1, 1, Class::Instances, "w", "a world", &[]));
        assert_eq!(book.ask("b", 1, 2, Class::Instances, "w", "a world", &[]), Said::Off, "another member");
        assert_eq!(book.ask("a", 1, 1, Class::Labels, "w", "a label", &[]), Said::Off, "another kind of thing");
        assert_eq!(book.shown(Some("a")).uses.len(), 1);
        assert!(book.shown(Some("b")).allowed.is_empty() && book.shown(None) == Consent::default());
        assert!(book.holds(&approval, "a", 1, 1, Class::Instances, "w"));
        for (member, session, epoch, class) in [("b", 1, 1, Class::Instances), ("a", 2, 1, Class::Instances), ("a", 1, 2, Class::Instances), ("a", 1, 1, Class::Labels)] {
            assert!(!book.holds(&approval, member, session, epoch, class, "w"), "{member} {session} {epoch} {class:?}");
        }
        book.permit("a", Class::Instances, false).unwrap();
        assert!(!book.holds(&approval, "a", 1, 1, Class::Instances, "w"), "taken back, under way or not");
        assert_eq!(book.ask("a", 1, 1, Class::Instances, "w", "a world", &[]), Said::Off, "taken back");
        // Never once and for all.
        for class in [Class::Environment, Class::Pictures] {
            book.permit("a", class, true).unwrap();
            assert_eq!(book.ask("a", 1, 1, class, "dev", "x", &[]), Said::Asked(true));
        }
    }

    #[test]
    fn an_answer_is_for_one_request_of_one_session_under_one_identity_and_once() {
        let mut book = Book::at(None);
        assert_eq!(book.ask("a", 1, 1, Class::Publish, "p1", "picture 1", &[]), Said::Asked(true));
        assert_eq!(book.ask("a", 1, 1, Class::Publish, "p1", "picture 1", &[]), Said::Asked(false), "asked once");
        let id = book.shown(Some("a")).requests[0].id;
        book.answer(2, id, true);
        assert_eq!(book.ask("a", 1, 1, Class::Publish, "p1", "picture 1", &[]), Said::Asked(false), "an answer under another identity is none");
        book.answer(1, id, true);
        assert_eq!(book.ask("a", 1, 1, Class::Publish, "p2", "picture 2", &[]), Said::Asked(true), "another picture");
        assert_eq!(book.ask("a", 2, 1, Class::Publish, "p1", "picture 1", &[]), Said::Asked(true), "another session");
        assert_eq!(book.ask("a", 1, 2, Class::Publish, "p1", "picture 1", &[]), Said::Asked(true), "another identity");
        assert_eq!(book.ask("a", 1, 1, Class::Delete, "p1", "picture 1", &[]), Said::Asked(true), "another thing done to it");
        let approval = yes(book.ask("a", 1, 1, Class::Publish, "p1", "picture 1", &[]));
        assert!(book.holds(&approval, "a", 1, 1, Class::Publish, "p1") && !book.holds(&approval, "a", 1, 1, Class::Publish, "p1 changed"));
        assert_eq!(book.ask("a", 1, 1, Class::Publish, "p1", "picture 1", &[]), Said::Doing, "being done on that answer");
        book.over(&approval, Outcome::Done);
        assert!(!book.holds(&approval, "a", 1, 1, Class::Publish, "p1"), "over");
        assert_eq!(book.shown(Some("a")).uses[0].outcome, Outcome::Done);
        book.forget(|session, epoch| session != 1 || epoch == 1);
        assert_eq!(book.ask("a", 1, 1, Class::Publish, "p1", "picture 1", &[]), Said::Asked(true), "once");
        let id = book.shown(Some("a")).requests.last().unwrap().id;
        book.answer(1, id, false);
        assert_eq!(book.ask("a", 1, 1, Class::Publish, "p1", "picture 1", &[]), Said::No);
        book.forget(|session, _| session != 1);
        assert!(book.asked.iter().all(|a| a.session == 2), "a session's end takes what it asked with it");
    }

    /// verify2-r24 M4, minor 2: turned off, what was allowed before stands for nothing, under way or not; an answer too old is
    /// told from a new request.
    #[test]
    fn what_was_answered_before_it_was_all_turned_off_or_too_long_ago_allows_nothing() {
        let mut book = Book::at(None);
        for key in ["p1", "p2"] {
            assert_eq!(book.ask("a", 1, 1, Class::Publish, key, key, &[]), Said::Asked(true));
            let id = book.shown(Some("a")).requests.last().unwrap().id;
            book.answer(1, id, true);
        }
        let doing = yes(book.ask("a", 1, 1, Class::Publish, "p1", "p1", &[]));
        book.forget(|_, _| false);
        assert!(!book.holds(&doing, "a", 1, 1, Class::Publish, "p1"));
        assert_eq!(book.ask("a", 1, 1, Class::Publish, "p2", "p2", &[]), Said::Asked(true), "asked anew");
        let id = book.shown(Some("a")).requests[0].id;
        book.answer(1, id, true);
        book.long_ago();
        assert_eq!(book.ask("a", 1, 1, Class::Publish, "p2", "p2", &[]), Said::Lapsed);
        assert_eq!(book.ask("a", 1, 1, Class::Publish, "p2", "p2", &[]), Said::Asked(true), "and then asked anew");
    }

    #[test]
    fn what_was_allowed_is_kept_and_a_file_that_cannot_be_read_or_written_allows_nothing() {
        let file = file();
        let mut book = Book::at(Some(file.clone()));
        book.permit("a", Class::Delete, true).unwrap();
        yes(book.ask("a", 1, 1, Class::Delete, "p", "a picture", &[]));
        let mut again = Book::at(Some(file.clone()));
        assert_eq!((again.shown(Some("a")).allowed, again.shown(Some("a")).uses.len()), (vec![Class::Delete], 1));
        std::fs::write(&file, b"{ not json").unwrap();
        assert_eq!(Book::at(Some(file.clone())).ask("a", 1, 1, Class::Instances, "p", "x", &[]), Said::Off);
        // Nowhere to write: not allowed, and nothing is done that could not be shown.
        let mut book = Book::at(Some(file.join("permissions.json")));
        assert!(book.permit("a", Class::Delete, true).is_err() && book.shown(Some("a")).allowed.is_empty());
        assert_eq!(book.ask("a", 1, 1, Class::Delete, "p", "a picture", &[]), Said::Asked(true));
        let id = book.shown(Some("a")).requests[0].id;
        book.answer(1, id, true);
        assert_eq!(book.ask("a", 1, 1, Class::Delete, "p", "a picture", &[]), Said::Unkept);
        assert!(book.shown(Some("a")).uses.is_empty(), "what was not kept is not shown as done");
        // Taken away, it is, and said when the file still has it.
        book.kept.members.entry("a".into()).or_default().allowed.push(Class::Labels);
        assert!(book.permit("a", Class::Labels, false).is_err() && book.shown(Some("a")).allowed.is_empty());
        // It, and what was kept aside of it.
        let name = file.file_name().unwrap().to_string_lossy().into_owned();
        for entry in std::fs::read_dir(file.parent().unwrap()).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().starts_with(&name)) {
            let _ = std::fs::remove_file(entry.path());
        }
    }

    #[test]
    fn a_flood_of_requests_stops_at_a_bound_and_says_so() {
        let mut book = Book::at(None);
        let said: Vec<Said> = (0..200).map(|i| book.ask("a", 1, 1, Class::Publish, &format!("p{i}"), "x", &[])).collect();
        assert_eq!(said.iter().filter(|s| **s == Said::Asked(true)).count(), REQUESTS_EACH);
        assert!(said[REQUESTS_EACH..].iter().all(|s| *s == Said::Full), "never told that it was asked when it was not");
        for session in 2..50 {
            for i in 0..10 {
                book.ask("a", session, 1, Class::Publish, &format!("p{i}"), "x", &[]);
            }
        }
        assert_eq!(book.shown(Some("a")).requests.len(), REQUESTS);
    }

    #[test]
    fn a_name_somebody_else_chose_takes_no_more_room_than_it_may_and_hides_nothing() {
        assert_eq!(told("A World"), "A World");
        assert_eq!(told("A\u{202e}b\nc\u{200b}d"), "A b c d");
        let long = told(&"W".repeat(500));
        assert!(long.chars().count() == NAME + 1 && long.ends_with('…'));
    }
}
