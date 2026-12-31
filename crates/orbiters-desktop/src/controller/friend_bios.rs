//! The friends' bios in the service (batch 1260, `orbiters_core::friend_bios`), for the friends list's search. VRChat's friends pages
//! carry none: they are read one friend after the other, at the friends' graph's pace, while an interface is up and the graph is not
//! (it asks at that same pace, and one of them at a time is enough). What VRCX or VRCNext keep on this computer comes first.
//!
//! They are kept in the account's own folder, which goes with a sign-out. Used through another of the person's devices, only this
//! computer's own copies are gone by. The log has how many, never who.
use super::*;
use orbiters_core::friend_bios::{Answer, Bios, Kept, Reader, Turn, BUDGET};
use orbiters_core::launcher::Source;
use orbiters_core::vrchat_store::{kind, Change, ONLY};

/// A request waits this long for the client at most.
const WAIT: Duration = Duration::from_secs(20);
/// While they are being read, those in so far go to the window this often.
const SHOWN_EVERY: i64 = 60;
/// The other tools' copies are looked at again this often.
const COPIES_EVERY: i64 = 600;
pub(super) const WHAT: &str = "friends' bios"; // i18n: not shown (the log)

#[derive(Default)]
pub(super) struct Watch {
    reader: Reader,
    /// When the copies were last looked at, and the bios last sent to the window.
    copies: i64,
    shown: i64,
    /// Some were read since.
    news: bool,
}

fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

/// The other tools' copies on this computer (none of the person's in tests).
fn copies(account: &str) -> Vec<(String, i64, String)> {
    if cfg!(test) { Vec::new() } else { orbiters_core::launcher_local::bios_of(account) }
}

impl Controller {
    pub(in crate::controller) fn start_friend_bios(self: &super::super::Shared) {
        if cfg!(test) {
            return;
        }
        let watched = |s: &crate::state::Snapshot| {
            let of = match &s.launcher.source {
                Source::SignedIn { user_id, .. } => user_id.clone(),
                Source::Database { account, .. } => account.clone(),
                Source::Nothing => String::new(),
            };
            (s.vrchat_login.presence(), of)
        };
        self.schedule_with(super::super::scheduler::Lane::Io, "friend-bios", watched, true, move |ctl| {
            if ctl.quitting.load(Ordering::Relaxed) {
                return super::super::scheduler::Step::Done;
            }
            super::super::scheduler::Step::Wait(ctl.friend_bios_step(now()).map(|s| Duration::from_secs(s.max(1) as u64)))
        });
    }

    fn show_bios(&self, source: &Source, bios: Bios) {
        self.update_if(|s| s.launcher.source == *source && s.friend_bios.set(bios));
    }

    /// One look: a request to VRChat at most. Seconds until the next; `None`: asleep until the account changes or a window opens.
    pub(super) fn friend_bios_step(&self, now: i64) -> Option<i64> {
        let view = self.view();
        let scope = Scope::of(&view);
        let source = view.launcher.source.clone();
        let live = view.vrchat_login.presence() == Presence::SignedIn && self.groups_live(&scope);
        let (account, whose, signed_in) = match &source {
            Source::SignedIn { user_id, .. } if live && scope.vrchat_user() == Some(user_id.as_str()) => (user_id.clone(), format!("{:?}", scope.lasting()), true), // i18n: not shown (a key)
            Source::Database { account, .. } => (account.clone(), format!("copy {account}"), false), // i18n: not shown (a key)
            _ => {
                // Nothing of an account stays once it is not the one on show.
                self.groups.locked().bios = Watch::default();
                self.update_if(|s| s.friend_bios.set(Bios::new()));
                return None;
            }
        };
        if !cfg!(test) && !self.shown() {
            return None;
        }
        let friends: Vec<String> = view.launcher.friends.iter().map(|f| f.id.clone()).collect();
        // The account's folder: only for what this computer reads itself.
        let keeps = scope.account().filter(|_| signed_in && scope.keeps());
        let (known, copies_at) = {
            let rt = self.groups.locked();
            (rt.bios.reader.is_of(&whose), rt.bios.copies)
        };
        if !known || now - copies_at >= COPIES_EVERY {
            // (Read before the lock is taken: the store and the databases have their own.)
            let kept = keeps.as_ref().filter(|_| !known).and_then(|a| {
                self.kept_with(a, |s| {
                    let all = s.all::<Kept>(kind::FRIEND_BIO).into_iter().map(|(id, r)| (id, r.at, r.value)).collect::<Vec<_>>();
                    (all, s.get::<i64>(kind::BIOS_WAIT, ONLY).map_or(0, |r| r.value))
                })
            });
            let told = copies(&account);
            let bios = {
                let mut rt = self.groups.locked();
                if !known {
                    let (kept, until) = kept.unwrap_or_default();
                    // (A clock put back does not make it wait for ever.)
                    rt.bios = Watch { reader: Reader::of(&whose, kept, until.min(now + 86_400)), ..Default::default() };
                }
                rt.bios.reader.told(told);
                (rt.bios.copies, rt.bios.shown, rt.bios.news) = (now, now, false);
                rt.bios.reader.bios(&friends)
            };
            self.show_bios(&source, bios);
        }
        let Some(folder) = keeps else { return Some(COPIES_EVERY) };
        let (turn, bios) = {
            let mut rt = self.groups.locked();
            if rt.friends.is_open() {
                return Some(15);
            }
            let turn = rt.bios.reader.turn(&friends, now);
            let due = rt.bios.news && (turn == Turn::Done || now - rt.bios.shown >= SHOWN_EVERY);
            if due {
                (rt.bios.shown, rt.bios.news) = (now, false);
            }
            let bios = due.then(|| rt.bios.reader.bios(&friends));
            (turn, bios)
        };
        if let Some(bios) = bios {
            self.show_bios(&source, bios);
        }
        let friend = match turn {
            Turn::Ask(friend) => friend,
            Turn::Wait(s) => return Some(s.min(COPIES_EVERY)),
            Turn::Done => return Some(COPIES_EVERY),
        };
        let turn = self.kept_turn();
        let answer = match self.groups_read_until(&scope, Instant::now() + WAIT, WHAT, |c| c.bio_of(&friend)) {
            Ok(bio) => Answer::Bio(bio),
            Err(Failure::Api(GroupFailure::Forbidden | GroupFailure::NotFound)) => Answer::Refused,
            Err(Failure::Api(GroupFailure::RateLimited(s))) => Answer::Stop(s as i64),
            Err(Failure::TimedOut) => Answer::Busy,
            Err(_) => Answer::Stop(0),
        };
        // Answered for someone who is not signed in any more: it is dropped.
        if !self.groups_live(&scope) {
            return Some(1);
        }
        let (kept, until) = {
            let mut rt = self.groups.locked();
            if !rt.bios.reader.is_of(&whose) {
                return Some(1);
            }
            let before = rt.bios.reader.until();
            let kept = rt.bios.reader.took(&friend, answer, now);
            rt.bios.news |= kept.is_some();
            (kept, Some(rt.bios.reader.until()).filter(|u| *u != before))
        };
        if self.kept_turn() == turn {
            let mut changes: Vec<Change> = kept.and_then(|k| Change::put(kind::FRIEND_BIO, &friend, now, WHAT, &k)).into_iter().collect();
            changes.extend(until.and_then(|u| Change::put(kind::BIOS_WAIT, ONLY, now, WHAT, &u)));
            if !changes.is_empty() {
                self.kept_with(&folder, |s| s.write(&changes));
            }
        }
        Some(BUDGET.every)
    }

    /// A bio that came with a friend's profile, opened by the account `user`: known without a request of its own.
    pub(in crate::controller) fn friend_bio_read(&self, user: &str, id: &str, bio: &str) {
        let view = self.view();
        let scope = Scope::of(&view);
        if scope.vrchat_user() != Some(user) || !self.groups_live(&scope) || view.launcher.friend(id).is_none() {
            return;
        }
        let whose = format!("{:?}", scope.lasting()); // i18n: not shown (a key)
        let bios = {
            let mut rt = self.groups.locked();
            if !rt.bios.reader.is_of(&whose) || !rt.bios.reader.read(id, bio, now()) {
                return;
            }
            rt.bios.reader.bios(view.launcher.friends.iter().map(|f| &f.id))
        };
        self.show_bios(&view.launcher.source, bios);
        if let Some(account) = scope.account().filter(|_| scope.keeps()) {
            if let Some(change) = Change::put(kind::FRIEND_BIO, id, now(), WHAT, &Kept { bio: bio.into(), refused: false }) {
                self.kept_with(&account, |s| s.write(&[change]));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::world::{scope, U, V};
    use super::*;
    use orbiters_core::settings::Settings;
    use orbiters_core::vrchat_api::Scripted;
    use serde_json::json;

    /// One friend a turn at the pace, what is read in the state, none once VRChat said to wait nor while the graph asks.
    #[test]
    fn they_are_read_slowly_and_searched_from_the_state() {
        let c = Controller::new(Settings::default());
        let sent = c.test_vrchat_scripted(vec![Scripted::Answer(200, json!({ "id": U, "bio": "I draw foxes" })), Scripted::Answer(429, json!({}))]);
        let user = scope_user(&scope(&c)).unwrap();
        let said = c.vrchat_now().unwrap().said(Some(&user));
        c.update(|s| {
            s.launcher.source = Source::SignedIn { user_id: user.clone(), name: String::new() };
            s.launcher.verified_for = Some(said);
            s.launcher.friends = [U, V].map(|id| orbiters_core::launcher::Friend { id: id.into(), ..Default::default() }).to_vec();
        });
        let count = || sent.locked().len();
        let link = 7;
        assert!(matches!(c.groups(link, scope(&c), Request::FriendGraph { open: true }), Reply::FriendGraph(_)));
        assert_eq!((c.friend_bios_step(1_000), count()), (Some(15), 0), "the graph asks: one of the two at a time");
        assert!(matches!(c.groups(link, scope(&c), Request::FriendGraph { open: false }), Reply::FriendGraph(_)));
        assert_eq!((c.friend_bios_step(1_000), count()), (Some(BUDGET.every), 1));
        assert_eq!((c.friend_bios_step(1_001), count()), (Some(BUDGET.every - 1), 1), "not in a burst");
        assert_eq!((c.friend_bios_step(1_000 + BUDGET.every), count()), (Some(BUDGET.every), 2));
        assert_eq!(c.friend_bios_step(1_070), Some(COPIES_EVERY), "VRChat said to wait: only the copies are looked at");
        assert_eq!((c.friend_bios_step(1_006 + BUDGET.after_refusal - 1), count()), (Some(1), 2));
        assert_eq!((c.view().friend_bios.get(U).map(String::as_str), count()), (Some("I draw foxes"), 2));
        // Their profile opened: known at once, with no request of its own.
        c.friend_bio_read(&user, V, "Bakes bread");
        assert_eq!(c.view().friend_bios.len(), 2);
        c.friend_bio_read("usr_another", V, "of another account");
        assert_eq!(c.view().friend_bios[V], "Bakes bread");
        // Signed out: nothing stays.
        c.update(|s| s.launcher.source = Source::Nothing);
        assert_eq!((c.friend_bios_step(2_000), c.view().friend_bios.len()), (None, 0));
    }
}
