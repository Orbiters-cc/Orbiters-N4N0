//! The worn avatar out on the desktop (`orbiters-desktop --buddy --service <port> <token>`, batch 1284): a small process of its own that
//! the service keeps (`service::buddy`) while the switch under the avatar on Home is on. What the avatar does there is `orbiters_buddy`'s;
//! here is what of the app it needs: which avatar, when it is to come out, rest and go home, its menu, and what the person chose.
//!
//! It takes no keyboard, presses nothing, and nothing of it stays: closed, crashed or ended, the avatar is on Home again.

mod makes_way;
mod menu;
mod popup;

use crate::backend::Ctl;
use crate::controller::buddy::{rests, wanted};
use crate::ipc::{Client, Endpoint, Role};
use crate::overlay_bell::BELL;
use crate::state::{BuddyDoor, BuddyHeld, BuddyStage, BuddyWord, Snapshot};
use anyhow::Context as _;
use orbiters_buddy::windows::places::Means;
use orbiters_buddy::windows::{asker, icons, Ask, Door, Held, How, Says, Set};
use orbiters_buddy::world::p;
use orbiters_core::app_log::{OrLog as _, Word};
use orbiters_core::{log_info, log_warn};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// No avatar is known to be worn for so long: it goes home.
const NOBODY: Duration = Duration::from_secs(3);

pub fn run(args: &[String]) -> anyhow::Result<()> {
    let began = Instant::now();
    // (Windows takes its time to begin a program where the disk or the processor is busy: that is known apart from what is done here.)
    let before = orbiters_core::start_trace::age().unwrap_or_default();
    let endpoint = Endpoint::from_args(args).context("--buddy needs --service <port> <token>")?;
    crate::gpu::for_the_buddy();
    let client = Client::connect(&endpoint, Role::Buddy)?;
    let ctl: Ctl = Arc::new(crate::backend::Remote(client.clone()));
    let snap = client.snapshot();
    crate::language::follow(&snap.settings);
    let (asker, asked) = asker();
    let mut hears = Hears::new(&snap);
    if hears.rests {
        rests_said(true, &snap);
    }
    let how = How {
        set: hears.set,
        rests: hears.rests,
        game: hears.game,
        ahead: hears.ahead,
        // (The desktop's own icons only for the person's own app: whatever is tried out moves none of theirs.)
        means: means(),
        there: crate::children::is_trial(),
        load: {
            let ctl = ctl.clone();
            Arc::new(move |stop| {
                let snap = ctl.view();
                let avatar = wanted(&snap).context("no avatar is worn")?.to_string(); // i18n: not shown (the log)
                crate::home_character::for_vr(&snap, &avatar, false)(stop)
            })
        },
        door: {
            let ctl = ctl.clone();
            Box::new(move || ctl.view().buddy.door.map(place))
        },
        says: {
            let (ctl, asker) = (ctl.clone(), asker.clone());
            Box::new(move |s| match s {
                Says::Ready { read, made } => {
                    // (It has a device of its own now, the same one.)
                    eframe::wgpu::hal::dx12::let_go_early_device();
                    log_info!("the avatar can go out on the desktop after {ms} ms: begun in {before}, read in {read}, made in {made}", before = before.as_millis(), ms = (before + began.elapsed()).as_millis(), read = read.as_millis(), made = made.as_millis()); // i18n: not shown (the log)
                    ctl.buddy(BuddyWord::Ready);
                }
                Says::Held(held) => {
                    match held {
                        Some(Held::Full) => log_info!("the avatar does not go out on the desktop yet: something fills the display"), // i18n: not shown (the log)
                        Some(Held::Dark) => log_info!("the avatar does not go out on the desktop yet: the computer is locked or its displays are off"), // i18n: not shown (the log)
                        None => log_info!("nothing keeps the avatar from the desktop any more"), // i18n: not shown (the log)
                    }
                    ctl.buddy(BuddyWord::Held { by: held.map(|h| if h == Held::Full { BuddyHeld::Full } else { BuddyHeld::Dark }) });
                }
                Says::Out => {
                    log_info!("the avatar is out on the desktop"); // i18n: not shown (the log)
                    ctl.buddy(BuddyWord::Out);
                }
                Says::Slow(on) => {
                    if on {
                        log_info!("the avatar's pictures come too seldom to look smooth: this computer has much to do"); // i18n: not shown (the log)
                    }
                    ctl.buddy(BuddyWord::Slow { on });
                }
                Says::Landed => ctl.buddy(BuddyWord::Landed),
                Says::Home => ctl.buddy(BuddyWord::Home),
                // Nothing here needs taking down one by one: what it moved is back, its window is hidden.
                Says::Over => {
                    #[cfg(not(test))]
                    crate::ipc::leave_now();
                }
                Says::Failed(e) => fell(&ctl, e),
                Says::Rests { at } => makes_way::say(at, ctl.clone()),
                Says::Menu { at, stays, moved, waits } => menu::open(at, menu::Now { stays, moved, waits }, ctl.clone(), asker.clone()),
            })
        },
    };
    let hearing = client.clone();
    std::thread::Builder::new().name("buddy-hears".into()).spawn(move || {
        loop {
            if hearing.should_close() {
                return asker.ask(Ask::Leave);
            }
            let snap = hearing.snapshot();
            crate::language::follow(&snap.settings);
            let rested = hears.rests;
            let news = hears.news(&snap, Instant::now());
            if hears.rests != rested {
                rests_said(hears.rests, &snap);
            }
            news.into_iter().for_each(|a| asker.ask(a));
            BELL.wait_until(Instant::now() + if hears.nobody.is_some() { NOBODY } else { Duration::from_secs(3600) });
        }
    })?;
    if let Err(e) = orbiters_buddy::windows::run(how, asked, None) {
        fell(&ctl, e);
    }
    // (It did not even begin.)
    #[cfg(not(test))]
    crate::ipc::leave_now();
    #[cfg(test)]
    Ok(())
}

/// Where the desktop's icons are had from, and what it put elsewhere is written down.
pub(crate) fn means() -> Means {
    Means { icons: (!crate::children::sandboxed()).then(|| Arc::new(icons::desktop) as icons::View), file: Some(orbiters_core::paths::local_data_root().join("desktop-places")) } // i18n: not shown (a file)
}

/// Whether it rests, and why, in the log.
fn rests_said(rests: bool, snap: &Snapshot) {
    match (rests, snap.steamvr.running) {
        (true, true) => log_info!("the avatar on the desktop rests: SteamVR runs"), // i18n: not shown (the log)
        (true, false) => log_info!("the avatar on the desktop makes way: the computer is under heavy load"), // i18n: not shown (the log)
        (false, _) => log_info!("the avatar on the desktop is wanted again"), // i18n: not shown (the log)
    }
}

/// It cannot go on: why, in the log, and Home has the avatar back.
fn fell(ctl: &Ctl, e: anyhow::Error) {
    match e.downcast_ref::<&'static str>().copied() {
        Some(why) => log_warn!("the avatar on the desktop cannot go on: {why}", why = Word(why)),
        None => log_warn!("the avatar on the desktop cannot go on: {e}", e = e),
    }
    ctl.buddy(BuddyWord::Failed);
}

fn place(d: BuddyDoor) -> Door {
    Door { at: p(d.at[0], d.at[1]), tall: d.tall, process: d.process }
}

/// What the state means for it.
struct Hears {
    avatar: Option<String>,
    set: Set,
    rests: bool,
    game: bool,
    /// Made ready before anybody sent it out.
    ahead: bool,
    /// Told where to come out, or to come out by itself.
    out: bool,
    home: bool,
    /// Home has it again, or it is to go out once more: its window goes.
    taken: bool,
    nobody: Option<Instant>,
}

fn set(s: &Snapshot) -> Set {
    let h = &s.settings.home;
    Set { size: h.desktop_size, pushes: h.desktop_pushes, jumps: h.desktop_jumps, teases: h.desktop_annoys }
}

impl Hears {
    fn new(s: &Snapshot) -> Self {
        Self { avatar: wanted(s).map(str::to_string), set: set(s), rests: rests(s), game: s.buddy.game, ahead: !s.settings.home.on_desktop, out: false, home: false, taken: false, nobody: None }
    }

    fn news(&mut self, s: &Snapshot, now: Instant) -> Vec<Ask> {
        let mut asks = vec![];
        if self.home {
            if !self.taken && s.buddy.stage == BuddyStage::Landed && (s.buddy.taken || s.settings.home.on_desktop) {
                self.taken = true;
                asks.push(Ask::Taken);
            }
            return asks;
        }
        let worn = wanted(s);
        if worn.is_some() {
            self.nobody = None;
        }
        // (Between two avatars there may be none for a moment.)
        let on = s.settings.home.on_desktop;
        if !(on || self.ahead && s.buddy.ahead) || worn.is_none() && now.saturating_duration_since(*self.nobody.get_or_insert(now)) >= NOBODY {
            self.home = true;
            return vec![Ask::Home];
        }
        let differs = |new: bool, a: Ask| new.then_some(a);
        // (Before anything else it is told: from here on it looks at nothing of others.)
        asks.extend(differs(std::mem::replace(&mut self.game, s.buddy.game) != self.game, Ask::Game(self.game)));
        asks.extend(differs(on && std::mem::take(&mut self.ahead), Ask::Called));
        asks.extend(differs(std::mem::replace(&mut self.rests, rests(s)) != self.rests, Ask::Rest(self.rests)));
        asks.extend(differs(std::mem::replace(&mut self.set, set(s)) != self.set, Ask::Set(self.set)));
        if let Some(worn) = worn.filter(|w| self.avatar.as_deref() != Some(*w)) {
            self.avatar = Some(worn.to_string());
            asks.push(Ask::Another);
        }
        // Out of Home's place once it left there; where Home is not to be seen, from above.
        let b = s.buddy;
        if on && !self.out && b.stage == BuddyStage::Ready && (b.left || b.door.is_none()) {
            self.out = true;
            asks.push(Ask::Out { from: b.door.map(place), waited: b.waited });
        }
        asks
    }
}

/// A thread of its own for `work`, or none.
fn aside(name: &str, work: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new().name(name.into()).spawn(work).map(drop).or_log("the avatar's menu could not open"); // i18n: not shown (the log)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn worn() -> Snapshot {
        let mut settings = orbiters_core::settings::Settings::default();
        settings.home.on_desktop = true;
        let mut s = Snapshot::new(settings);
        s.public_avatars.wears = Some(serde_json::from_value(serde_json::json!({ "avatar": "avtr_00000000-0000-0000-0000-000000000001" })).expect("wears"));
        s
    }

    /// A game runs, VRChat among them: it does not go away, it is told; before all else, and also while it is only made ready.
    #[test]
    fn it_is_told_of_a_game() {
        let now = Instant::now();
        let mut s = worn();
        s.buddy.stage = BuddyStage::Out;
        let mut h = Hears::new(&s);
        h.out = true;
        s.vrchat.running = true;
        assert_eq!(h.news(&s, now), vec![], "the service says what a game is");
        (s.buddy.game, s.settings.home.desktop_size) = (true, 3);
        assert_eq!(h.news(&s, now), vec![Ask::Game(true), Ask::Set(Set { size: 3, pushes: false, jumps: true, teases: false })]);
        assert!(Hears::new(&s).game, "started beside one, it knows from its first moment");
        s.buddy.game = false;
        assert_eq!(h.news(&s, now), vec![Ask::Game(false)]);
        s.steamvr.running = true;
        assert_eq!(h.news(&s, now), vec![Ask::Rest(true)]);
    }

    /// The computer has enough to do: it makes way, and is there again once that is over, or the person asks to see it all the same.
    #[test]
    fn it_makes_way_for_a_heavy_load() {
        let now = Instant::now();
        let mut s = worn();
        s.buddy.stage = BuddyStage::Out;
        let mut h = Hears::new(&s);
        h.out = true;
        s.buddy.heavy = true;
        assert_eq!(h.news(&s, now), vec![Ask::Rest(true)]);
        assert_eq!(h.news(&s, now), vec![]);
        assert!(Hears::new(&s).rests, "started meanwhile, it waits");
        s.settings.home.force_show = true;
        assert_eq!(h.news(&s, now), vec![Ask::Rest(false)]);
        s.settings.home.force_show = false;
        s.buddy.heavy = false;
        assert_eq!(h.news(&s, now), vec![]);
        (s.buddy.heavy, s.settings.home.force_show, s.steamvr.running) = (true, true, true);
        assert_eq!(h.news(&s, now), vec![Ask::Rest(true)], "in the headset nobody sees the desktop, whatever they asked for");
    }

    /// It comes out where Home says, rests while SteamVR runs, follows what is worn and chosen, and goes home once.
    #[test]
    fn it_does_what_the_state_says() {
        let now = Instant::now();
        let mut s = worn();
        let mut h = Hears::new(&s);
        assert_eq!(h.news(&s, now), vec![]);
        let door = BuddyDoor { at: [700.0, 900.0], tall: 620.0, process: 7 };
        // Everything of it is there, and Home has yet to let it go.
        (s.buddy.stage, s.buddy.door) = (BuddyStage::Ready, Some(door));
        assert_eq!(h.news(&s, now), vec![]);
        (s.buddy.left, s.buddy.waited) = (true, Some(0.7));
        assert_eq!(h.news(&s, now), vec![Ask::Out { from: Some(place(door)), waited: Some(0.7) }]);
        assert_eq!(h.news(&s, now), vec![]);
        s.buddy.stage = BuddyStage::Out;
        s.steamvr.running = true;
        assert_eq!(h.news(&s, now), vec![Ask::Rest(true)]);
        s.steamvr.running = false;
        s.settings.home.desktop_size = 3;
        assert_eq!(h.news(&s, now), vec![Ask::Rest(false), Ask::Set(Set { size: 3, pushes: false, jumps: true, teases: false })]);
        s.settings.home.on_desktop = false;
        assert_eq!(h.news(&s, now), vec![Ask::Home]);
        assert_eq!(h.news(&s, now), vec![]);
        // It stands in Home's place, until Home shows it.
        s.buddy.stage = BuddyStage::Landed;
        assert_eq!(h.news(&s, now), vec![]);
        s.buddy.taken = true;
        assert_eq!(h.news(&s, now), vec![Ask::Taken]);
        assert_eq!(h.news(&s, now), vec![]);
    }

    /// Made ready before it is sent out, it stays where it is until then; and goes again where nobody does.
    #[test]
    fn made_ready_ahead_it_waits_to_be_called() {
        let now = Instant::now();
        let mut s = worn();
        (s.settings.home.on_desktop, s.buddy.ahead) = (false, true);
        let mut h = Hears::new(&s);
        assert!(h.ahead);
        assert_eq!(h.news(&s, now), vec![]);
        // (Home is not to be seen: not even then.)
        s.buddy.stage = BuddyStage::Ready;
        assert_eq!(h.news(&s, now), vec![]);
        let mut left = Hears::new(&s);
        assert_eq!(left.news(&s, now), vec![]);
        s.settings.home.on_desktop = true;
        assert_eq!(h.news(&s, now), vec![Ask::Called, Ask::Out { from: None, waited: None }]);
        // Called home at once: what it was before does not keep it.
        s.settings.home.on_desktop = false;
        assert_eq!(h.news(&s, now), vec![Ask::Home]);
        s.buddy.ahead = false;
        assert_eq!(left.news(&s, now), vec![Ask::Home]);
    }

    /// Where Home is not to be seen it comes from above; with nothing worn it goes home after a moment.
    #[test]
    fn without_a_home_to_be_seen_and_with_nothing_worn() {
        let now = Instant::now();
        let mut s = worn();
        let mut h = Hears::new(&s);
        s.buddy.stage = BuddyStage::Ready;
        assert_eq!(h.news(&s, now), vec![Ask::Out { from: None, waited: None }]);
        s.public_avatars.wears = None;
        assert_eq!(h.news(&s, now), vec![]);
        assert_eq!(h.news(&s, now + NOBODY), vec![Ask::Home]);
    }
}
