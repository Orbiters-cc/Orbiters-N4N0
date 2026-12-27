//! Friend alerts (batch 1130 K: "can you send me a notif when <friend> gets in blue?"): "tell me / notify me / ping me
//! when <friend> …" kept as a watch on something the app already sees of its friends (the list Home keeps current from
//! VRChat's pipeline and its own refreshes: nothing more is asked of VRChat for it). A watch is armed while its condition
//! does not hold; it fires the moment it holds while armed, once (then it is gone) or every time (armed again once the
//! condition stops holding). Armed is kept with it, so a condition that came true while the app was closed fires when the
//! list comes back.
//!
//! Batch 1201 C round 3 (Enzo: "do 'Notify when ..' and then let the user choose a status type and / or for the status text to
//! 'contains ..' a certain string"): a watch waits for a state ([`When`], or [`When::Any`] for none), and/or for the friend's
//! status text to contain the owner's words (case-insensitive, trimmed); both set, both must hold. A watch can be switched off
//! without being deleted. The friend's status text is other people's words: it is only compared, never said or given to the
//! assistant from here.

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
    /// No state asked for: only the status text's words ([`Watch::contains`]) are.
    Any,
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
            When::Any => "any",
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
            "any" | "any_state" | "none" => When::Any,
            _ => return None,
        })
    }

    /// Whether it holds for `friend`, the owner being at `mine` (their instance's location, `wrld_…:…`) when known.
    pub fn holds(self, friend: &Friend, mine: Option<&str>) -> bool {
        self.holds_at(friend.presence, friend.status, &friend.whereabouts, mine)
    }

    /// [`Self::holds`] from what it reads of a friend (what the flows keep of each between two looks).
    pub fn holds_at(self, presence: Presence, status: Status, whereabouts: &Whereabouts, mine: Option<&str>) -> bool {
        let on = presence != Presence::Offline;
        let place = match whereabouts {
            Whereabouts::World(p) if presence == Presence::InGame => Some(p),
            _ => None,
        };
        match self {
            When::JoinMe => on && status == Status::JoinMe,
            When::Active => on && status == Status::Active,
            When::AskMe => on && status == Status::AskMe,
            When::Busy => on && status == Status::Busy,
            When::Online => presence == Presence::InGame,
            When::Offline => presence == Presence::Offline,
            When::InWorld => place.is_some(),
            When::Public => place.is_some_and(|p| p.access == orbiters_core::launcher::InstanceAccess::Public),
            When::WithMe => place.zip(mine).is_some_and(|(p, m)| format!("{}:{}", p.world_id, p.instance_id) == m),
            When::Any => true,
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
            When::Any => tr!("{name}'s status changed", name = name),
        }
    }

    /// [`Self::says`] of several people at once (`names`: "Kira and Moss", "Kira and 3 others").
    pub fn says_of_several(self, names: &str) -> String {
        match self {
            When::JoinMe => tr!("{names} are in blue ({status})", names = names, status = tr_ctx("vrchat status", "Join me")),
            When::Active => tr!("{names} are in green ({status})", names = names, status = tr_ctx("vrchat status", "Online")),
            When::AskMe => tr!("{names} are in orange ({status})", names = names, status = tr_ctx("vrchat status", "Ask me")),
            When::Busy => tr!("{names} are in red ({status})", names = names, status = tr_ctx("vrchat status", "Busy")),
            When::Online => tr!("{names} are in the game", names = names),
            When::Offline => tr!("{names} went offline", names = names),
            When::InWorld => tr!("{names} are in a world you can join or ask about", names = names),
            When::Public => tr!("{names} are in a public instance", names = names),
            When::WithMe => tr!("{names} are in your instance", names = names),
            When::Any => tr!("{names} changed their status", names = names),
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
            When::Any => tr("When the status changes").into(),
        }
    }
}

/// The owner's words a status text is to contain: trimmed, inner spaces made one, at most [`CONTAINS_MOST`] characters; none
/// when empty.
pub fn cleaned_contains(text: &str) -> Option<String> {
    let words: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let words: String = words.chars().filter(|c| !c.is_control()).take(CONTAINS_MOST).collect();
    (!words.is_empty()).then_some(words)
}

/// The most a status text's words to wait for may hold (VRChat's status texts hold 32).
pub const CONTAINS_MOST: usize = 64;

/// Whether the status text `status` (the friend's own, other people's words: only compared here) contains `words`, ignoring case
/// and the spaces around.
pub fn status_contains(status: &str, words: &str) -> bool {
    let words = words.trim().to_lowercase();
    !words.is_empty() && status.to_lowercase().contains(&words)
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
    /// Words the friend's status text must contain too (none: any status text).
    #[serde(default)]
    pub contains: Option<String>,
    /// Switched on: it fires. Off, it waits on the list, kept, until switched on again.
    #[serde(default = "on")]
    pub on: bool,
    /// Who made it: the person (a friend's menu, the Automation tab) or the assistant (batch 1215).
    #[serde(default)]
    pub by: crate::automations::SetBy,
}

fn on() -> bool {
    true
}

impl Watch {
    /// Whether what it waits for holds for `friend`: its state, and its status text's words when it has some.
    pub fn holds(&self, friend: &Friend, mine: Option<&str>) -> bool {
        self.when.holds(friend, mine) && self.contains.as_deref().is_none_or(|words| status_contains(&friend.status_text, words))
    }

    /// Whether it asks for anything at all (a state, or words): a watch of [`When::Any`] with no words is never kept.
    pub fn asks_something(&self) -> bool {
        self.when != When::Any || self.contains.is_some()
    }

    /// The alert's words, of `name`.
    pub fn says(&self, name: &str) -> String {
        says(self.when, self.contains.as_deref(), name)
    }

    /// Its line on the list ("When in blue (Join me) and the status says “gaming”").
    pub fn waits(&self) -> String {
        match (self.when, self.contains.as_deref()) {
            (When::Any, Some(words)) => tr!("When the status says “{words}”", words = words),
            (when, Some(words)) => tr!("{state} and the status says “{words}”", state = when.waits(), words = words),
            (when, None) => when.waits(),
        }
    }
}

/// An alert's words: of `name`, for `when` and the status text's words `contains`.
pub fn says(when: When, contains: Option<&str>, name: &str) -> String {
    match (when, contains) {
        (When::Any, Some(words)) => tr!("{name}'s status says “{words}”", name = name, words = words),
        (when, Some(words)) => tr!("{alert} · the status says “{words}”", alert = when.says(name), words = words),
        (when, None) => when.says(name),
    }
}

/// A watch that fired: the friend's name now, and what holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fired {
    pub watch: u64,
    pub friend: String,
    pub name: String,
    pub when: When,
    pub contains: Option<String>,
}

impl Fired {
    /// What the alert says.
    pub fn says(&self) -> String {
        says(self.when, self.contains.as_deref(), &self.name)
    }
}

/// Looks at `watches` against the friends list of `account` on show (`friends`), the owner at `mine`: those whose
/// condition holds while armed fire (once: gone; every time: disarmed), those whose condition stopped holding are armed
/// again. Whether anything changed, and what fired.
pub fn observe(watches: &mut Vec<Watch>, account: &str, friends: &[Friend], mine: Option<&str>) -> (bool, Vec<Fired>) {
    let mut fired = Vec::new();
    let mut changed = false;
    watches.retain_mut(|w| {
        // Switched off: kept as it is, and nothing fires.
        if w.account != account || !w.on {
            return true;
        }
        // Not on the list (no longer a friend, or the list is only part-read): nothing is said of them. A service account
        // (Orbiters', Furality's: batch 1205) raises no alert: kept, and it fires again only once it is a friend again.
        let Some(f) = friends.iter().find(|f| f.id == w.friend) else { return true };
        if orbiters_core::service_accounts::is_service(&f.id) {
            return true;
        }
        // What is known of them is from before: nothing is said of it, and nothing is taken for having stopped.
        if f.only_listed {
            return true;
        }
        let holds = w.holds(f, mine);
        if !holds {
            changed |= !w.armed;
            w.armed = true;
            return true;
        }
        if !w.armed {
            return true;
        }
        fired.push(Fired { watch: w.id, friend: w.friend.clone(), name: f.name.clone(), when: w.when, contains: w.contains.clone() });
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
        Watch { by: Default::default(), id: 1, account: "usr_me".into(), friend: "usr_kira".into(), name: "Kira".into(), when, every, made_at: 0, armed: true, fired: 0, contains: None, on: true }
    }

    #[test]
    fn a_watch_fires_once_when_its_condition_comes_true() {
        let orange = friend(Status::AskMe, Presence::InGame, Whereabouts::Private);
        let blue = friend(Status::JoinMe, Presence::InGame, Whereabouts::Private);
        let mut watches = vec![watch(When::JoinMe, false)];
        assert_eq!(observe(&mut watches, "usr_me", std::slice::from_ref(&orange), None), (false, vec![]));
        let (changed, fired) = observe(&mut watches, "usr_me", std::slice::from_ref(&blue), None);
        assert!(changed);
        assert_eq!(fired, vec![Fired { watch: 1, friend: "usr_kira".into(), name: "Kira".into(), when: When::JoinMe, contains: None }]);
        assert!(watches.is_empty(), "once: gone");
        // Another account's list says nothing of it.
        let mut watches = vec![watch(When::JoinMe, false)];
        assert!(observe(&mut watches, "usr_other", &[blue], None).1.is_empty());
    }

    /// A friend no page of the list gave: an alert that rang for them does not ring again when their page is back.
    #[test]
    fn a_friend_known_only_to_be_one_neither_rings_nor_arms() {
        let here = friend(Status::JoinMe, Presence::InGame, Whereabouts::World(Place { world_id: "wrld_a".into(), world_name: String::new(), world_picture: String::new(), instance_id: "1".into(), access: Access::Public, region: String::new() }));
        let mut watches = vec![watch(When::Public, true)];
        assert_eq!(observe(&mut watches, "usr_me", std::slice::from_ref(&here), None).1.len(), 1);
        let listed = Friend { whereabouts: Whereabouts::Unknown, only_listed: true, ..here.clone() };
        assert_eq!(observe(&mut watches, "usr_me", std::slice::from_ref(&listed), None), (false, vec![]));
        assert_eq!(observe(&mut watches, "usr_me", std::slice::from_ref(&here), None), (false, vec![]), "they never left");
    }

    /// Batch 1205: an alert on a service account (Orbiters' own, built in) never fires and is kept as it was.
    #[test]
    fn a_service_account_raises_no_alert() {
        let orbiters = orbiters_core::service_accounts::BUILT_IN[0].0;
        let bot = Friend { id: orbiters.into(), ..friend(Status::JoinMe, Presence::InGame, Whereabouts::Private) };
        let mut watches = vec![Watch { friend: orbiters.into(), ..watch(When::JoinMe, false) }];
        assert_eq!(observe(&mut watches, "usr_me", std::slice::from_ref(&bot), None), (false, vec![]));
        assert_eq!((watches.len(), watches[0].armed, watches[0].fired), (1, true, 0));
    }

    /// Round 3: the status text's words, alone or with a state (both must hold), ignoring case and spaces; a watch switched off
    /// fires nothing and stays; a file of before (no words, no switch) reads as on with no words.
    #[test]
    fn status_words_and_states_together_and_a_switch() {
        let with_text = |status: Status, text: &str| Friend { status_text: text.into(), ..friend(status, Presence::InGame, Whereabouts::Private) };
        let mut words = Watch { contains: cleaned_contains("  Gaming  "), ..watch(When::Any, true) };
        assert_eq!(words.contains.as_deref(), Some("Gaming"));
        assert!(!words.holds(&with_text(Status::Active, "chilling"), None));
        assert!(words.holds(&with_text(Status::Active, "late night GAMING session"), None));
        let both = Watch { contains: Some("gaming".into()), ..watch(When::JoinMe, true) };
        assert!(!both.holds(&with_text(Status::AskMe, "gaming"), None), "the state too");
        assert!(both.holds(&with_text(Status::JoinMe, "Gaming!"), None));
        // Off: nothing fires, kept; on again, it fires.
        words.on = false;
        let mut list = vec![words.clone()];
        let gaming = with_text(Status::Active, "gaming");
        assert_eq!(observe(&mut list, "usr_me", std::slice::from_ref(&gaming), None), (false, vec![]));
        assert_eq!(list.len(), 1);
        list[0].on = true;
        let fired = observe(&mut list, "usr_me", &[gaming], None).1;
        assert_eq!(fired.len(), 1);
        assert!(fired[0].says().contains("Gaming") && fired[0].says().contains("Kira"), "{}", fired[0].says());
        assert!(!Watch { contains: None, ..watch(When::Any, false) }.asks_something());
        assert_eq!(cleaned_contains("   "), None);
        // Before round 3: no words, no switch.
        let old: Watch = serde_json::from_str(r#"{"id":1,"account":"usr_me","friend":"usr_kira","name":"Kira","when":"join_me","every":false,"made_at":0,"armed":true}"#).unwrap();
        assert!(old.on && old.contains.is_none());
        for language in orbiters_i18n::Language::TRANSLATED {
            let line = orbiters_i18n::in_language(language, || both.waits());
            assert!(line.contains("gaming") && line != both.waits(), "{language:?}: {line}");
        }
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
