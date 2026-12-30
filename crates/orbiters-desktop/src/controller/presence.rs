//! Where the person is in VRChat, told to Orbiters while they are signed in, so that the private captures they may see appear inside
//! VRChat (contracts `Docs/capture-sharing.md`). The world, the instance and the account go as hashes, never as they read, and no name
//! goes at all (`shares::Place`; Enzo, 2026-12-30). On until turned off, never before the notice about it was on screen (`Settings::world_sharing_on`,
//! `pages/consent.rs`), and only while a private capture
//! could show (`private_captures`).
//!
//! It is said at each change and every five minutes. When the person leaves (VRChat closed, no world for a minute, signed out, the
//! switch turned off, the app quitting) Orbiters is asked to forget it at once; what it is not asked to forget, it deletes itself 24
//! hours after the last time. Screenshots do not start the controller, so they never send any of it.

use super::rest::{sooner, until, Part};
use super::scheduler::{Lane, Step};
use super::{Controller, Shared};
use orbiters_core::account::{Api, ApiError};
use orbiters_core::app_log::OrLog as _;
use orbiters_core::locks::*;
use orbiters_core::shares::Place;
use std::time::{Duration, Instant};

/// Said again after this long in the same place: Orbiters shows nothing of it 30 minutes after the last time.
const EVERY: Duration = Duration::from_secs(300);
/// A call that failed is tried again after this long.
const AGAIN: Duration = Duration::from_secs(60);
/// VRChat runs but the person is in no world: a change of world takes less than this.
const LEFT: Duration = Duration::from_secs(60);
/// The longest a quit waits for Orbiters to hear that the place is to be forgotten.
const QUIT_WAIT: Duration = Duration::from_secs(3);

/// Whose place it is: the API's address and the credential. In memory only.
type Who = (String, String);

/// What Orbiters was told, and what it still has to hear.
#[derive(Default)]
pub(super) struct Presence {
    /// The switch, as the last turn saw it.
    on: Option<bool>,
    said: Option<(Who, Place, Instant)>,
    /// Whose place Orbiters may know: from when it is first said, whatever became of the call (one that timed out may have arrived).
    known: Option<Who>,
    /// What could not be said, and when that was tried.
    failed: Option<(Who, Place, Instant)>,
    /// Since when VRChat runs with the person in no world.
    away: Option<Instant>,
    /// Whose place has to be forgotten, and when that was last asked in vain.
    owed: Option<(Who, Option<Instant>)>,
}

#[derive(Clone, PartialEq, Eq)]
enum Act {
    Say(Who, Place),
    Forget(Who),
}

fn passed(now: Instant, since: Instant, long: Duration) -> bool {
    now.saturating_duration_since(since) >= long
}

impl Presence {
    /// What to do now. `place`: where the person is, while VRChat runs (`running`) with them in a world. `who`: the account signed in.
    fn turn(&mut self, now: Instant, on: bool, running: bool, place: Option<Place>, who: Option<Who>) -> Option<Act> {
        let turned_off = self.on.replace(on) == Some(true) && !on;
        // Another account, or none: what was said for the one before goes.
        if self.known.is_some() && self.known != who {
            self.leave();
        }
        if !on {
            self.leave();
            // Also what an earlier run of the app said and never took back.
            if turned_off && self.owed.is_none() {
                self.owed = who.map(|w| (w, None));
            }
        } else if let (Some(place), Some(who)) = (place, who) {
            self.away = None;
            let same = |said: &Option<(Who, Place, Instant)>, long| said.as_ref().is_some_and(|(w, p, at)| *w == who && *p == place && !passed(now, *at, long));
            if !same(&self.said, EVERY) && !same(&self.failed, AGAIN) {
                // What it says next takes the place of what was to be forgotten.
                self.owed = self.owed.take().filter(|(w, _)| *w != who);
                self.known = Some(who.clone());
                return Some(Act::Say(who, place));
            }
        } else if self.known.is_some() {
            let since = *self.away.get_or_insert(now);
            if !running || passed(now, since, LEFT) {
                self.leave();
            }
        }
        let (who, asked) = self.owed.as_ref()?;
        asked.is_none_or(|at| passed(now, at, AGAIN)).then(|| Act::Forget(who.clone()))
    }

    /// The person is not there any more: what was said has to be forgotten.
    fn leave(&mut self) {
        self.away = None;
        self.said = None;
        self.failed = None;
        if let Some(who) = self.known.take() {
            self.owed = Some((who, None));
        }
    }

    fn answered(&mut self, act: Act, done: bool, now: Instant) {
        match act {
            Act::Say(who, place) if done => {
                self.failed = None;
                // Known again if they left while it was on its way: it is forgotten at the next turn.
                self.known = Some(who.clone());
                self.said = Some((who, place, now));
            }
            Act::Say(who, place) => self.failed = Some((who, place, now)),
            // Another one may have come meanwhile: that one stays.
            Act::Forget(who) => {
                if self.owed.as_ref().is_some_and(|(w, _)| *w == who) {
                    self.owed = (!done).then_some((who, Some(now)));
                }
            }
        }
    }

    /// How long until something is due without a change.
    fn rests(&self) -> Option<Duration> {
        let again = |at: &Option<(Who, Place, Instant)>, long| at.as_ref().map(|(.., at)| until(Some(*at), long));
        let said = self.away.map_or_else(|| again(&self.said, EVERY), |since| Some(until(Some(since), LEFT)));
        let owed = self.owed.as_ref().map(|(_, asked)| until(*asked, AGAIN));
        sooner(sooner(said, again(&self.failed, AGAIN)), owed).map(|wait| wait.max(Duration::from_secs(1)))
    }

    /// Whom to ask Orbiters to forget now, as nothing comes after: the app quits, or (`only`) that account leaves.
    fn last_word(&mut self, only: Option<&Who>) -> Option<Who> {
        // Another account's place stays as it is.
        if only.is_none_or(|w| self.known.as_ref() == Some(w)) {
            self.leave();
        }
        self.owed.take_if(|(who, _)| only.is_none_or(|w| w == who)).map(|(who, _)| who)
    }
}

pub(super) fn spawn(ctl: Shared) {
    ctl.schedule(
        Lane::Io,
        "presence",
        |s| {
            (
                s.vrchat.running,
                s.vrchat.remote,
                Part::of(&s.vrchat.world),
                s.vrchat.runs.clone(),
                Part::of(&s.account),
                s.settings.development,
                s.settings.world_sharing_on() && s.private_captures,
            )
        },
        |ctl| {
            if ctl.quitting.load(std::sync::atomic::Ordering::Relaxed) {
                // Said while the app was already quitting (`Controller::presence_stop` went before): forgotten all the same.
                ctl.presence_stop();
                return Step::Done;
            }
            ctl.presence_tick();
            let rests = ctl.presence.locked().rests();
            Step::Wait(rests)
        },
    );
}

/// The place forgotten with short waits: the app quits, or the account is about to leave.
fn forget_briefly((base, token): &Who) {
    let agent = orbiters_core::http_agent(Some(Duration::from_secs(3)), Some(Duration::from_secs(5)));
    let url = Api::at(base).url("captures/vrchat/presence");
    super::streak::or_log_unless_passing(agent.delete(&url).header("Authorization", &format!("Bearer {token}")).call(), "Orbiters could not be told"); // i18n: not shown (a log's line)
}

impl Controller {
    fn presence_tick(&self) {
        self.presence_turn(self.account_api().map(|(api, token)| (api.url(""), token)));
    }

    /// One turn for `who`, the account signed in.
    fn presence_turn(&self, who: Option<Who>) {
        let snapshot = self.view();
        let world = &snapshot.vrchat.world;
        let place = world.world_id.as_ref().zip(world.instance.as_ref()).filter(|_| snapshot.vrchat.running && world.in_world).map(|(world, instance)| {
            // The account played, only when it is certain: never a guess.
            let account = super::vrchat_link::playing(&snapshot).map(|p| p.vrchat_id);
            Place::of(world, instance, account.as_deref())
        });
        let act = self.presence.locked().turn(Instant::now(), snapshot.settings.world_sharing_on() && snapshot.private_captures, snapshot.vrchat.running, place, who);
        let Some(act) = act else { return };
        let done = match &act {
            Act::Say((base, token), place) => Api::at(base).capture_presence(token, place).is_ok(),
            // Refused (the credential is gone, an Orbiters that does not know the question): asking again changes nothing.
            Act::Forget((base, token)) => match Api::at(base).forget_presence(token) {
                Ok(()) => true,
                Err(e) => e.downcast_ref::<ApiError>().is_some_and(|e| (400..500).contains(&e.status) && !matches!(e.status, 408 | 429)),
            },
        };
        self.presence.locked().answered(act, done, Instant::now());
    }

    /// The app quits: Orbiters is asked to forget the place. Quitting never waits long on the network ([`QUIT_WAIT`]).
    pub(super) fn presence_stop(&self) {
        let Some(who) = self.presence.locked().last_word(None) else { return };
        let (done, wait) = std::sync::mpsc::channel();
        std::thread::Builder::new().name("presence-stop".into()).spawn(move || {
            forget_briefly(&who);
            let _ = done.send(());
        }).or_log("a thread could not be started");
        let _ = wait.recv_timeout(QUIT_WAIT);
    }

    /// The account `who` leaves (`Controller::leave_unless_same`): its place is forgotten with its own credential, still good now.
    pub(super) fn presence_leave(&self, who: &(String, String)) {
        let Some(who) = self.presence.locked().last_word(Some(who)) else { return };
        std::thread::Builder::new().name("presence-leave".into()).spawn(move || forget_briefly(&who)).or_log("a thread could not be started");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn who(name: &str) -> Option<Who> {
        Some(("https://api.example.invalid/".into(), name.into()))
    }
    fn place(n: u32) -> Option<Place> {
        Some(Place::of("wrld_4432ea9b-729c-46e3-8eaf-846aa0a37fdd", &n.to_string(), None))
    }
    fn said(p: Option<Place>, w: &str) -> bool {
        p.is_some() && who(w).is_some()
    }
    /// A turn whose call works.
    fn goes(p: &mut Presence, now: Instant, on: bool, running: bool, at: Option<Place>, w: Option<Who>) -> Option<Act> {
        let act = p.turn(now, on, running, at, w);
        if let Some(act) = act.clone() {
            p.answered(act, true, now);
        }
        act
    }
    const S: fn(u64) -> Duration = Duration::from_secs;

    #[test]
    fn a_place_is_said_at_a_change_and_every_five_minutes() {
        let (mut p, t) = (Presence::default(), Instant::now());
        assert!(said(place(1), "a"));
        assert!(goes(&mut p, t, true, true, place(1), who("a")) == Some(Act::Say(who("a").unwrap(), place(1).unwrap())));
        assert!(goes(&mut p, t + S(299), true, true, place(1), who("a")).is_none(), "nothing new");
        assert!(matches!(goes(&mut p, t + S(299), true, true, place(2), who("a")), Some(Act::Say(..))), "another instance");
        assert!(matches!(goes(&mut p, t + S(600), true, true, place(2), who("a")), Some(Act::Say(..))), "five minutes later");
        assert!(goes(&mut Presence::default(), t, true, true, place(1), None).is_none(), "nobody signed in");
        assert!(goes(&mut Presence::default(), t, true, true, None, who("a")).is_none(), "in no world");
    }

    #[test]
    fn turned_off_nothing_is_said_and_what_was_said_is_forgotten_at_once() {
        let (mut p, t) = (Presence::default(), Instant::now());
        goes(&mut p, t, true, true, place(1), who("a"));
        assert!(goes(&mut p, t + S(1), false, true, place(1), who("a")) == Some(Act::Forget(who("a").unwrap())));
        assert!(goes(&mut p, t + S(900), false, true, place(2), who("a")).is_none(), "off: silent");
        assert!(p.rests().is_none());
        // What an earlier run said, never taken back: forgotten too, as the switch is turned off.
        let mut p = Presence::default();
        assert!(goes(&mut p, t, true, false, None, who("a")).is_none());
        assert!(goes(&mut p, t, false, false, None, who("a")) == Some(Act::Forget(who("a").unwrap())));
        // Off from the start: not a word.
        let mut p = Presence::default();
        assert!(goes(&mut p, t, false, true, place(1), who("a")).is_none());
        assert!(matches!(goes(&mut p, t, true, true, place(1), who("a")), Some(Act::Say(..))), "on again");
    }

    #[test]
    fn leaving_is_said_but_a_change_of_world_is_not_leaving() {
        let (mut p, t) = (Presence::default(), Instant::now());
        goes(&mut p, t, true, true, place(1), who("a"));
        assert!(goes(&mut p, t + S(10), true, true, None, who("a")).is_none(), "between two worlds");
        assert!(matches!(goes(&mut p, t + S(40), true, true, place(2), who("a")), Some(Act::Say(..))));
        assert!(goes(&mut p, t + S(50), true, true, None, who("a")).is_none());
        assert!(matches!(goes(&mut p, t + S(110), true, true, None, who("a")), Some(Act::Forget(_))), "a minute in no world");
        goes(&mut p, t + S(120), true, true, place(3), who("a"));
        assert!(matches!(goes(&mut p, t + S(121), true, false, None, who("a")), Some(Act::Forget(_))), "VRChat closed: at once");
        assert!(goes(&mut p, t + S(400), true, false, None, who("a")).is_none(), "once");
    }

    #[test]
    fn the_account_that_leaves_is_forgotten_with_its_own_credential() {
        let (mut p, t) = (Presence::default(), Instant::now());
        goes(&mut p, t, true, true, place(1), who("a"));
        // Another one signed in: theirs is said, the one before forgotten, both.
        assert!(goes(&mut p, t + S(1), true, true, place(1), who("b")) == Some(Act::Say(who("b").unwrap(), place(1).unwrap())));
        assert!(goes(&mut p, t + S(2), true, true, place(1), who("b")) == Some(Act::Forget(who("a").unwrap())));
        assert!(p.last_word(who("a").as_ref()).is_none(), "gone already");
        assert_eq!(p.last_word(who("b").as_ref()), who("b"));
        assert!(goes(&mut p, t + S(3), true, true, None, None).is_none(), "said by the last word");
    }

    #[test]
    fn a_call_that_failed_is_tried_again_after_a_minute() {
        let (mut p, t) = (Presence::default(), Instant::now());
        let act = p.turn(t, true, true, place(1), who("a")).unwrap();
        p.answered(act, false, t);
        assert!(p.turn(t + S(59), true, true, place(1), who("a")).is_none());
        let act = p.turn(t + S(60), true, true, place(1), who("a")).unwrap();
        p.answered(act, true, t + S(60));
        let act = p.turn(t + S(61), false, true, None, who("a")).unwrap();
        p.answered(act, false, t + S(61));
        assert!(p.turn(t + S(100), false, true, None, who("a")).is_none());
        assert!(p.turn(t + S(121), false, true, None, who("a")) == Some(Act::Forget(who("a").unwrap())), "until Orbiters heard it");
        // Said again before it was heard: there is nothing to forget any more.
        assert!(matches!(goes(&mut p, t + S(122), true, true, place(1), who("a")), Some(Act::Say(..))));
        assert!(goes(&mut p, t + S(300), true, true, place(1), who("a")).is_none());
    }

    /// The whole way against a stand-in Orbiters on this computer: what goes is codes, and each way out asks to forget them at once.
    #[test]
    fn orbiters_hears_codes_and_is_asked_to_forget_them_at_every_way_out() {
        let (api, seen) = crate::controller::shares::tests::stand_in(Vec::new());
        let me: Who = (api.url(""), "orbit-test".into());
        let (world, instance) = ("wrld_4432ea9b-729c-46e3-8eaf-846aa0a37fdd", "12345~private(usr_00000000-0000-4000-8000-000000000002)~region(eu)");
        let ctl = Controller::new(orbiters_core::settings::Settings::default());
        let enter = |ctl: &Shared| {
            ctl.update(|s| {
                (s.settings.world_sharing, s.settings.consent.world_told) = (true, true);
                s.private_captures = true;
                s.vrchat.running = true;
                s.vrchat.world.in_world = true;
                s.vrchat.world.world_id = Some(world.into());
                s.vrchat.world.world_name = Some("The Black Cat".into());
                s.vrchat.world.instance = Some(instance.into());
                s.vrchat.world.local_player = Some("Nova".into());
            });
            ctl.presence_turn(Some(me.clone()));
        };
        // What it was asked since the last look, once `n` came.
        let asked = |n: usize| {
            let until = Instant::now() + Duration::from_secs(10);
            while seen.lock().unwrap().len() < n && Instant::now() < until {
                std::thread::sleep(Duration::from_millis(10));
            }
            std::mem::take(&mut *seen.lock().unwrap())
        };
        const SAID: &str = "POST /captures/vrchat/presence";
        const FORGET: &str = "DELETE /captures/vrchat/presence";
        let only = |requests: Vec<(String, Vec<u8>)>, what: &str| assert_eq!(requests.into_iter().map(|(r, _)| r).collect::<Vec<_>>(), [what]);

        // In the world, with a private capture there: silent before the notice was seen.
        enter(&ctl);
        only(asked(1), SAID);
        ctl.presence_leave(&me);
        only(asked(1), FORGET);
        ctl.update(|s| s.settings.consent.world_told = false);
        ctl.presence.lock().unwrap().on = None;
        ctl.presence_turn(Some(me.clone()));
        assert!(asked(0).is_empty(), "before the notice: silent");

        enter(&ctl);
        let requests = asked(1);
        let body = String::from_utf8(requests[0].1.clone()).unwrap();
        assert_eq!(serde_json::from_str::<serde_json::Value>(&body).unwrap(), serde_json::json!({ "place": Place::of(world, instance, None) }));
        assert!(!["wrld_", "usr_", "12345", "region", "Nova", "Black Cat"].iter().any(|readable| body.contains(readable)), "{body}");
        only(requests, SAID);

        // The switch turned off while in the world.
        ctl.update(|s| s.settings.world_sharing = false);
        ctl.presence_turn(Some(me.clone()));
        only(asked(1), FORGET);
        ctl.presence_turn(Some(me.clone()));
        assert!(asked(0).is_empty(), "off: silent");

        // The last private capture taken back.
        enter(&ctl);
        only(asked(1), SAID);
        ctl.update(|s| s.private_captures = false);
        ctl.presence_turn(Some(me.clone()));
        only(asked(1), FORGET);

        // VRChat closed.
        enter(&ctl);
        only(asked(1), SAID);
        ctl.update(|s| s.vrchat.running = false);
        ctl.presence_turn(Some(me.clone()));
        only(asked(1), FORGET);

        // Signed out.
        enter(&ctl);
        only(asked(1), SAID);
        ctl.presence_leave(&me);
        only(asked(1), FORGET);

        // The app quits: Orbiters heard it before the quit goes on.
        enter(&ctl);
        only(asked(1), SAID);
        ctl.presence_stop();
        only(asked(0), FORGET);
    }

    /// A call that got no answer may have arrived: leaving asks to forget it as well.
    #[test]
    fn what_may_have_arrived_is_forgotten_too() {
        let (mut p, t) = (Presence::default(), Instant::now());
        let act = p.turn(t, true, true, place(1), who("a")).unwrap();
        p.answered(act, false, t);
        assert!(p.turn(t + S(1), true, false, None, who("a")) == Some(Act::Forget(who("a").unwrap())));
        // Signed out, or quit, while it was on its way: asked now, and once more when it turns out to have arrived.
        let mut p = Presence::default();
        let act = p.turn(t, true, true, place(1), who("a")).unwrap();
        assert_eq!(p.last_word(None), who("a"));
        p.answered(act, true, t);
        assert_eq!(p.last_word(None), who("a"));
    }
}
