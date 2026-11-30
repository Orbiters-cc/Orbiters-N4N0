//! Friend alerts (batch 1130 K: "can you send me a notif when <friend> gets in blue?"): "tell me / notify me / ping me
//! when <friend> …" kept as a watch on something the app already sees of its friends (the list Home keeps current from
//! VRChat's pipeline and its own refreshes: nothing more is asked of VRChat for it). A watch is armed while its condition
//! does not hold; it fires the moment it holds while armed, once (then it is gone) or every time (armed again once the
//! condition stops holding). Armed is kept with it, so a condition that came true while the app was closed fires when the
//! list comes back.

use orbiters_core::launcher::{Friend, Presence, Status, Whereabouts};
use orbiters_i18n::{tr, tr_ctx};
use serde::{Deserialize, Serialize};

/// What a watch waits for, as VRChat players say it ("in blue", "on orange").
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum When {
    /// Blue: Join me.
    JoinMe,
    /// Green: Online (VRChat's "active").
    Active,
    /// Orange: Ask me.
    AskMe,
    /// Red: Do not disturb.
    Busy,
    /// Comes online, in the game.
    Online,
    /// Goes offline.
    Offline,
    /// In a world VRChat shows (not a private instance): one that can be joined or asked about.
    InWorld,
    /// In a public instance.
    Public,
    /// In the owner's own instance.
    WithMe,
}

impl When {
    pub const ALL: [When; 9] = [When::JoinMe, When::Active, When::AskMe, When::Busy, When::Online, When::Offline, When::InWorld, When::Public, When::WithMe];

    pub fn key(self) -> &'static str {
        match self {
            When::JoinMe => "join_me",
            When::Active => "active",
            When::AskMe => "ask_me",
            When::Busy => "busy",
            When::Online => "online",
            When::Offline => "offline",
            When::InWorld => "in_world",
            When::Public => "public",
            When::WithMe => "with_me",
        }
    }

    /// Its key, or the colour words the model may pass for it.
    pub fn of_key(key: &str) -> Option<When> {
        let k = key.trim().to_ascii_lowercase().replace([' ', '-'], "_");
        Some(match k.as_str() {
            "blue" | "join_me" => When::JoinMe,
            "green" | "active" => When::Active,
            "orange" | "yellow" | "ask_me" => When::AskMe,
            "red" | "busy" | "do_not_disturb" | "dnd" => When::Busy,
            "online" | "in_game" | "comes_online" => When::Online,
            "offline" => When::Offline,
            "in_world" | "joinable" | "in_a_world" => When::InWorld,
            "public" => When::Public,
            "with_me" | "my_instance" => When::WithMe,
            _ => return None,
        })
    }

    /// Whether it holds for `friend`, the owner being at `mine` (their instance's location, `wrld_…:…`) when known.
    pub fn holds(self, friend: &Friend, mine: Option<&str>) -> bool {
        let on = friend.presence != Presence::Offline;
        let place = match &friend.whereabouts {
            Whereabouts::World(p) if friend.presence == Presence::InGame => Some(p),
            _ => None,
        };
        match self {
            When::JoinMe => on && friend.status == Status::JoinMe,
            When::Active => on && friend.status == Status::Active,
            When::AskMe => on && friend.status == Status::AskMe,
            When::Busy => on && friend.status == Status::Busy,
            When::Online => friend.presence == Presence::InGame,
            When::Offline => friend.presence == Presence::Offline,
            When::InWorld => place.is_some(),
            When::Public => place.is_some_and(|p| p.access == orbiters_core::launcher::InstanceAccess::Public),
            When::WithMe => place.zip(mine).is_some_and(|(p, m)| format!("{}:{}", p.world_id, p.instance_id) == m),
        }
    }

    /// What it waits for, in the person's language, of `name` ("Kira is in blue (Join me)"): the alert's words and the
    /// list's line.
    pub fn says(self, name: &str) -> String {
        match self {
            When::JoinMe => tr!("{name} is in blue ({status})", name = name, status = tr_ctx("vrchat status", "Join me")),
            When::Active => tr!("{name} is in green ({status})", name = name, status = tr_ctx("vrchat status", "Online")),
            When::AskMe => tr!("{name} is in orange ({status})", name = name, status = tr_ctx("vrchat status", "Ask me")),
            When::Busy => tr!("{name} is in red ({status})", name = name, status = tr_ctx("vrchat status", "Busy")),
            When::Online => tr!("{name} is in the game", name = name),
            When::Offline => tr!("{name} went offline", name = name),
            When::InWorld => tr!("{name} is in a world you can join or ask about", name = name),
            When::Public => tr!("{name} is in a public instance", name = name),
            When::WithMe => tr!("{name} is in your instance", name = name),
        }
    }

    /// What the watch waits for, for its line on the list ("When in blue (Join me)").
    pub fn waits(self) -> String {
        match self {
            When::JoinMe => tr!("When in blue ({status})", status = tr_ctx("vrchat status", "Join me")),
            When::Active => tr!("When in green ({status})", status = tr_ctx("vrchat status", "Online")),
            When::AskMe => tr!("When in orange ({status})", status = tr_ctx("vrchat status", "Ask me")),
            When::Busy => tr!("When in red ({status})", status = tr_ctx("vrchat status", "Busy")),
            When::Online => tr("When in the game").into(),
            When::Offline => tr("When offline").into(),
            When::InWorld => tr("When in a world you can join").into(),
            When::Public => tr("When in a public instance").into(),
            When::WithMe => tr("When in your instance").into(),
        }
    }
}

/// One friend alert.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Watch {
    pub id: u64,
    /// The VRChat account whose friend it is (`usr_…`): watched only while that account's list is on show.
    pub account: String,
    pub friend: String,
    /// Their name when it was asked (the list's name is shown when it is there).
    pub name: String,
    pub when: When,
    /// Every time it holds again; else once.
    pub every: bool,
    /// Unix seconds.
    pub made_at: u64,
    /// It fires the next time its condition holds.
    pub armed: bool,
    /// Times it fired.
    #[serde(default)]
    pub fired: u32,
}

/// A watch that fired: the friend's name now, and what holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fired {
    pub watch: u64,
    pub friend: String,
    pub name: String,
    pub when: When,
}

/// Looks at `watches` against the friends list of `account` on show (`friends`), the owner at `mine`: those whose
/// condition holds while armed fire (once: gone; every time: disarmed), those whose condition stopped holding are armed
/// again. Whether anything changed, and what fired.
pub fn observe(watches: &mut Vec<Watch>, account: &str, friends: &[Friend], mine: Option<&str>) -> (bool, Vec<Fired>) {
    let mut fired = Vec::new();
    let mut changed = false;
    watches.retain_mut(|w| {
        if w.account != account {
            return true;
        }
        // Not on the list (no longer a friend, or the list is only part-read): nothing is said of them.
        let Some(f) = friends.iter().find(|f| f.id == w.friend) else { return true };
        let holds = w.when.holds(f, mine);
        if !holds {
            changed |= !w.armed;
            w.armed = true;
            return true;
        }
        if !w.armed {
            return true;
        }
        fired.push(Fired { watch: w.id, friend: w.friend.clone(), name: f.name.clone(), when: w.when });
        changed = true;
        w.fired += 1;
        w.armed = false;
        w.every
    });
    (changed, fired)
}

/// Watches kept at most (a list nobody keeps cleaning stays small).
pub const MOST: usize = 40;

#[cfg(test)]
mod tests {
    use super::*;
    use orbiters_core::launcher::{InstanceAccess as Access, Place};

    fn friend(status: Status, presence: Presence, whereabouts: Whereabouts) -> Friend {
        Friend { id: "usr_kira".into(), name: "Kira".into(), status, presence, whereabouts, ..Default::default() }
    }

    fn watch(when: When, every: bool) -> Watch {
        Watch { id: 1, account: "usr_me".into(), friend: "usr_kira".into(), name: "Kira".into(), when, every, made_at: 0, armed: true, fired: 0 }
    }

    #[test]
    fn a_watch_fires_once_when_its_condition_comes_true() {
        let orange = friend(Status::AskMe, Presence::InGame, Whereabouts::Private);
        let blue = friend(Status::JoinMe, Presence::InGame, Whereabouts::Private);
        let mut watches = vec![watch(When::JoinMe, false)];
        assert_eq!(observe(&mut watches, "usr_me", std::slice::from_ref(&orange), None), (false, vec![]));
        let (changed, fired) = observe(&mut watches, "usr_me", std::slice::from_ref(&blue), None);
        assert!(changed);
        assert_eq!(fired, vec![Fired { watch: 1, friend: "usr_kira".into(), name: "Kira".into(), when: When::JoinMe }]);
        assert!(watches.is_empty(), "once: gone");
        // Another account's list says nothing of it.
        let mut watches = vec![watch(When::JoinMe, false)];
        assert!(observe(&mut watches, "usr_other", &[blue], None).1.is_empty());
    }

    #[test]
    fn every_time_fires_again_only_after_the_condition_stopped_holding() {
        let blue = friend(Status::JoinMe, Presence::InGame, Whereabouts::Private);
        let orange = friend(Status::AskMe, Presence::InGame, Whereabouts::Private);
        let mut watches = vec![watch(When::JoinMe, true)];
        assert_eq!(observe(&mut watches, "usr_me", std::slice::from_ref(&blue), None).1.len(), 1);
        assert!(observe(&mut watches, "usr_me", std::slice::from_ref(&blue), None).1.is_empty(), "still blue: not again");
        assert!(observe(&mut watches, "usr_me", std::slice::from_ref(&orange), None).1.is_empty());
        assert_eq!(observe(&mut watches, "usr_me", &[blue], None).1.len(), 1, "blue again");
        assert_eq!(watches[0].fired, 2);
    }

    #[test]
    fn the_conditions_read_the_friend_as_home_shows_them() {
        let place = |access, instance: &str| Whereabouts::World(Place { world_id: "wrld_a".into(), world_name: String::new(), world_picture: String::new(), instance_id: instance.into(), access, region: String::new() });
        let public = friend(Status::Active, Presence::InGame, place(Access::Public, "1~region(eu)"));
        assert!(When::Active.holds(&public, None) && When::Online.holds(&public, None) && When::InWorld.holds(&public, None) && When::Public.holds(&public, None));
        assert!(When::WithMe.holds(&public, Some("wrld_a:1~region(eu)")) && !When::WithMe.holds(&public, Some("wrld_a:2")) && !When::WithMe.holds(&public, None));
        let private = friend(Status::AskMe, Presence::InGame, Whereabouts::Private);
        assert!(When::AskMe.holds(&private, None) && !When::InWorld.holds(&private, None));
        let website = friend(Status::JoinMe, Presence::Website, Whereabouts::Website);
        assert!(When::JoinMe.holds(&website, None) && !When::Online.holds(&website, None));
        let offline = friend(Status::Offline, Presence::Offline, Whereabouts::Offline);
        assert!(When::Offline.holds(&offline, None) && !When::JoinMe.holds(&offline, None));
        for (words, when) in [("blue", When::JoinMe), ("Join me", When::JoinMe), ("orange", When::AskMe), ("red", When::Busy), ("green", When::Active), ("with-me", When::WithMe)] {
            assert_eq!(When::of_key(words), Some(when), "{words}");
        }
        for language in orbiters_i18n::Language::TRANSLATED {
            for when in When::ALL {
                let (said, english) = (orbiters_i18n::in_language(language, || when.says("Kira")), when.says("Kira"));
                assert!(said.contains("Kira") && said != english, "{language:?} {when:?}: {said}");
                assert_ne!(orbiters_i18n::in_language(language, || when.waits()), when.waits(), "{language:?} {when:?}");
            }
        }
    }
}
