//! What the Orbiters team said of what the member sent it (contract `Docs/n4n0-feedback.md`): asked every [`EVERY`] while signed in,
//! and at once when the calls' event stream says so (`feedback_changed`) or a window read something. The window shows [`Status`] (a
//! dot, the conversation read anew); something newer than the last known **for this account**, kept in a file so that an answer that
//! came while the app was closed is said too, is a notification that opens its conversation. It never says what was written.

use super::rest::Part;
use super::{NoticeKind, Shared};
use crate::desktop_notify::{DesktopNotice, NotifyKind};
use orbiters_core::feedback::mine::{self, Fail, From, News};
use orbiters_core::locks::*;
use orbiters_i18n::tr;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

const EVERY: Duration = Duration::from_secs(5 * 60);
/// Orbiters does not take these from this member, or was not reached many times: asked again this much later at most.
const REST: Duration = Duration::from_secs(60 * 60);

/// What every window shows of it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Status {
    /// Items with something the member has not read.
    pub unread: u32,
    /// The newest of the team's (0: none).
    pub latest: u64,
}

/// The loop's own state, for the member it asks for.
#[derive(Default)]
pub(super) struct State {
    member: Option<String>,
    asked_at: Option<Instant>,
    closed: bool,
    failures: u32,
    now: bool,
    /// What was said for this member: taken back when another one signs in.
    said: Vec<String>,
}

impl State {
    fn due(&self, now: Instant) -> Duration {
        let pause = match (self.closed, self.failures) {
            _ if self.now => Duration::ZERO,
            (true, _) => REST,
            (_, failures) => EVERY.saturating_mul(1 << failures.min(8)).min(REST),
        };
        self.asked_at.map_or(Duration::ZERO, |at| pause.saturating_sub(now.saturating_duration_since(at)))
    }

    fn landed(&mut self, answer: &Result<News, Fail>, now: Instant) {
        self.asked_at = Some(now);
        self.closed = matches!(answer, Err(Fail::Gone));
        self.failures = if matches!(answer, Err(Fail::Unreached | Fail::Refused(_) | Fail::SignedOut)) { self.failures + 1 } else { 0 };
    }
}

/// What to say of it, and in which conversation: something not read, newer than the last known.
fn to_say(known: u64, news: &News) -> Option<(u64, From)> {
    let latest = news.latest.as_ref().filter(|latest| news.unread > 0 && latest.message > known)?;
    Some((latest.item, latest.from))
}

/// The last known by member, on this computer.
fn file() -> std::path::PathBuf {
    orbiters_core::paths::config_dir().join("feedback-known.json")
}

/// Takes `latest` as known for `member`: what was known before.
fn know(file: &std::path::Path, member: &str, latest: u64) -> u64 {
    let mut all: BTreeMap<String, u64> = orbiters_core::read_text(file).ok().flatten().and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default();
    let known = all.get(member).copied().unwrap_or(0);
    if latest > known {
        all.insert(member.to_string(), latest);
        let written = file.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|()| orbiters_core::write_atomic(file, serde_json::to_string(&all)?.as_bytes()));
        if let Err(e) = written {
            orbiters_core::log_warn!("feedback: what is known of the team's answers was not saved ({e})", e = e); // i18n: not shown (the log)
        }
    }
    known
}

/// The window's route to a conversation.
pub fn route(item: u64) -> String {
    format!("feedback:{item}") // i18n: not shown (route id)
}

pub(super) fn spawn(ctl: Shared) {
    ctl.schedule(super::scheduler::Lane::Io, "feedback-news", |s| (Part::of(&s.account), s.settings.development), |ctl| {
        if ctl.quitting.load(std::sync::atomic::Ordering::Relaxed) {
            return super::scheduler::Step::Done;
        }
        super::scheduler::Step::Wait(ctl.feedback_tick())
    });
}

type Signed = (orbiters_core::account::Api, String);

impl super::Controller {
    /// Whom it asks for now: the server and the account's id there (without one, nobody).
    fn feedback_member(&self) -> Option<(String, Signed)> {
        let (signed, stamp) = self.account_api_for();
        Some((format!("{}#{}", stamp.server, stamp.account?), signed?))
    }

    /// Nothing of the member before stays, shown or said.
    pub(super) fn feedback_prune(&self) {
        let member = self.feedback_member().map(|(member, _)| member);
        let said = {
            let mut state = self.feedback_news.locked();
            if state.member == member {
                return;
            }
            std::mem::replace(&mut *state, State { member, ..State::default() }).said
        };
        self.update_if(|s| std::mem::take(&mut s.feedback) != Status::default());
        self.retract_notices(said);
    }

    /// One turn: how long until the next (never while signed out: the account's change wakes it).
    fn feedback_tick(&self) -> Option<Duration> {
        let epoch = self.identity_epoch();
        self.feedback_prune();
        let (member, (api, token)) = self.feedback_member()?;
        {
            let mut state = self.feedback_news.locked();
            let wait = state.due(Instant::now());
            if !wait.is_zero() {
                return Some(wait);
            }
            state.now = false;
        }
        let answer = mine::news(&api, &token);
        if answer == Err(Fail::SignedOut) {
            self.credential_refused(&token, Instant::now());
        }
        Some(self.feedback_landed(epoch, &member, answer, &file()))
    }

    /// Shown and said only while the member it was asked for is the one signed in.
    fn feedback_landed(&self, epoch: u64, member: &str, answer: Result<News, Fail>, file: &std::path::Path) -> Duration {
        let Some(_theirs) = self.n4n0.acting(epoch) else { return Duration::ZERO };
        if self.feedback_member().is_none_or(|(now, _)| now != member) {
            return Duration::ZERO;
        }
        let wait = {
            let mut state = self.feedback_news.locked();
            if state.member.as_deref() != Some(member) {
                return Duration::ZERO;
            }
            state.landed(&answer, Instant::now());
            state.due(Instant::now())
        };
        let news = match answer {
            Ok(news) => news,
            Err(Fail::Gone) => News::default(),
            Err(_) => return wait,
        };
        let status = Status { unread: news.unread, latest: news.latest.as_ref().map_or(0, |l| l.message) };
        self.update_if(|s| std::mem::replace(&mut s.feedback, status) != status);
        let known = know(file, member, status.latest);
        if let Some((item, from)) = to_say(known, &news) {
            let (line, whole) = if from == From::Status {
                (tr("There's news about what you sent."), tr("The Orbiters team has news about what you sent. Read it on Home, under Suggest."))
            } else {
                (tr("Answered what you sent."), tr("The Orbiters team answered you. Read it on Home, under Suggest."))
            };
            let card = DesktopNotice::new(super::notify_sounds::Cue::Message, NotifyKind::Message, tr("Orbiters team"), line, route(item));
            // Kept quiet as messages are: the window still says it.
            if !self.notify_sound_with(super::notify_sounds::Cue::Message, None, card) {
                self.feedback_news.locked().said.push(whole.to_string());
                self.notify(NoticeKind::Info, whole);
            }
        }
        wait
    }

    /// Asked again at once: the stream said something changed, or a window read or deleted something.
    pub fn feedback_ask(&self) {
        self.feedback_news.locked().now = true;
        self.rests.wake("feedback-news"); // i18n: not shown (a loop's name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbiters_core::feedback::mine::Latest;

    fn news(unread: u32, message: u64) -> News {
        News { unread, latest: Some(Latest { message, item: 41, from: From::Team }) }
    }

    fn kept_in(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("orbiters-tests-feedback-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir.join("known.json")
    }

    #[test]
    fn only_something_newer_and_not_read_is_said_and_each_member_has_their_own() {
        assert_eq!(to_say(0, &news(1, 901)), Some((41, From::Team)));
        assert_eq!(to_say(901, &news(1, 901)), None, "said once");
        assert_eq!(to_say(0, &news(0, 901)), None, "read elsewhere already");
        assert_eq!(to_say(0, &News::default()), None);
        let file = kept_in("apart");
        assert_eq!(know(&file, "one", 901), 0);
        assert_eq!(know(&file, "one", 913), 901, "kept over a restart");
        assert_eq!(know(&file, "two", 5), 0, "somebody else's first");
        assert_eq!(know(&file, "one", 0), 913, "deleted there: what was known stays");
        assert_eq!(know(&file, "one", 913), 913);
        let _ = std::fs::remove_dir_all(file.parent().unwrap());
    }

    /// An answer is said once, opens its conversation and never says what was written; one that lands for a member who is not the
    /// one signed in any more is neither shown nor said, and what showed of the one before goes.
    #[test]
    fn an_answer_reaches_only_the_member_it_is_for() {
        let ctl = super::super::Controller::new(orbiters_core::settings::Settings::default());
        let file = kept_in("members");
        ctl.sign_in_for_test("a");
        ctl.feedback_prune();
        let (epoch, a) = (ctl.identity_epoch(), ctl.feedback_member().expect("signed in").0);
        ctl.take_notices();
        crate::desktop_notify::take_captured();
        ctl.feedback_landed(epoch, &a, Ok(news(1, 901)), &file);
        assert_eq!(ctl.view().feedback, Status { unread: 1, latest: 901 });
        let ours = |cards: Vec<DesktopNotice>| cards.into_iter().filter(|c| c.route == "feedback:41").count();
        let toasts = |notices: Vec<super::super::Notice>| notices.into_iter().filter(|n| matches!(n, super::super::Notice::Toast { message, .. } if message.contains("Orbiters team"))).count();
        assert_eq!(ours(crate::desktop_notify::take_captured()) + toasts(ctl.take_notices()), 1, "a card, or a word in the window where cards are kept quiet");
        ctl.feedback_landed(epoch, &a, Ok(news(1, 901)), &file);
        assert_eq!(ours(crate::desktop_notify::take_captured()) + toasts(ctl.take_notices()), 0, "said once");
        ctl.sign_in_for_test("b");
        ctl.feedback_prune();
        assert_eq!(ctl.view().feedback, Status::default(), "nothing of the one before");
        ctl.feedback_landed(epoch, &a, Ok(news(1, 950)), &file);
        assert_eq!(ctl.view().feedback, Status::default());
        assert_eq!(ours(crate::desktop_notify::take_captured()) + toasts(ctl.take_notices()), 0);
        let _ = std::fs::remove_dir_all(file.parent().unwrap());
    }

    #[test]
    fn it_asks_every_five_minutes_and_rarely_where_it_is_closed() {
        let t = Instant::now();
        let mut state = State::default();
        assert_eq!(state.due(t), Duration::ZERO);
        state.landed(&Ok(news(0, 1)), t);
        assert_eq!(state.due(t), EVERY);
        state.landed(&Err(Fail::Gone), t);
        assert_eq!(state.due(t), REST);
        state.landed(&Err(Fail::Unreached), t);
        assert_eq!(state.due(t), EVERY * 2);
        for _ in 0..20 {
            state.landed(&Err(Fail::Unreached), t);
        }
        assert_eq!(state.due(t), REST);
        state.now = true;
        assert_eq!(state.due(t), Duration::ZERO);
    }
}
