//! Home's Wearing (batch 1252), the service's side: the avatars worn lately, the person's own private uploads with them, and
//! which one the account wears now. What VRChat says of an avatar (its name, its picture, whether it can still be worn) is asked
//! once, a few at a time, with the look-up Equip makes, and kept beside N4N0's own record
//! ([`orbiters_core::avatar_history::learn`]). Wearing one is Public Avatars' Equip (`public_avatars.rs`): there is no other way.
//!
//! Nothing is asked to know which avatar is worn: every answer VRChat gives about the account names it
//! ([`orbiters_core::vrchat_api::account_wears`]), the game says it over OSC, and before either did, it is the last one worn here.

use super::{Controller, Shared};
use crate::parts::public_avatars::{EquipState, Wears};
use orbiters_core::avatar_history::{self, Fact, WornAvatar};
use orbiters_core::locks::*;
use orbiters_core::vrchat_api::{Avatar, Error};
use orbiters_core::vrchat_source::Source;
use std::sync::Mutex;

/// The avatars asked about in one go at most (each a request, at the client's pace): Home's first page or two of cards.
const ASKED: usize = 12;
/// What was kept last: nothing is written while it is worn on.
static KEPT: Mutex<Option<Wears>> = Mutex::new(None);

/// The last one worn here by `user` (`last`, and when) says it until VRChat or the game did: where nothing is known, where what is
/// known is another account's, and where it was put on after what the app started with (`before`).
fn by_history(now: Option<&Wears>, before: Option<&(Wears, i64)>, user: Option<&str>, last: &str, at: i64) -> bool {
    let Some(now) = now else { return true };
    if user.is_some() && now.user.is_some() && now.user.as_deref() != user {
        return true;
    }
    now.avatar != last && before.is_some_and(|(b, since)| b == now && at > *since)
}

/// The avatars Wearing gets at most.
pub const LISTED: usize = 48;

/// What VRChat's answer says of an avatar, for the account `user`: somebody else's that is no longer public cannot be worn.
pub(super) fn fact(a: &Avatar, user: Option<&str>) -> Fact {
    let private = !a.public() && !a.release_status.is_empty();
    let theirs = user != Some(a.author_id.as_str());
    let picture = if a.thumbnail_image_url.is_empty() { &a.image_url } else { &a.thumbnail_image_url };
    Fact { name: a.name.trim().into(), author_id: a.author_id.clone(), picture: picture.clone(), private, gone: private && theirs }
}

/// The history with those that are not in it: the avatar worn `now` before all, and the pinned (`ids`, in their order, kept
/// whatever their age) after all.
fn listed(mut worn: Vec<WornAvatar>, now: Option<&str>, ids: &[String], hidden: impl Fn(&str) -> bool, fact_of: impl Fn(&str) -> Option<Fact>, user: Option<&str>) -> Vec<WornAvatar> {
    let mut n = 0;
    worn.retain(|a| {
        n += 1;
        n <= LISTED || ids.contains(&a.id)
    });
    let one = |id: &str| {
        let f = fact_of(id).unwrap_or_default();
        WornAvatar { id: id.into(), known: f.gone || !(f.name.is_empty() || f.picture.is_empty()), own: user.is_some_and(|u| u == f.author_id), gone: f.gone, name: f.name, picture: f.picture, at: 0 }
    };
    if let Some(id) = now.filter(|id| !worn.iter().any(|a| a.id == *id)) {
        worn.insert(0, one(id));
    }
    for id in ids {
        if !worn.iter().any(|a| a.id == *id) {
            worn.push(one(id));
        }
    }
    // One VRChat refused on another page (Public Avatars) is refused here too.
    for a in worn.iter_mut().filter(|a| !a.own && hidden(&a.id)) {
        (a.gone, a.known) = (true, true);
    }
    worn
}

/// Asks VRChat about those not known yet, the pinned first, then the newest; what it said, by id. Stops at a rate limit or a
/// session that ended: the rest is for the next time.
fn ask(worn: &[WornAvatar], ids: &[String], user: Option<&str>, mut avatar: impl FnMut(&str) -> anyhow::Result<Option<Avatar>>) -> Vec<(String, Fact)> {
    let mut wanted: Vec<&WornAvatar> = worn.iter().filter(|a| !a.known).collect();
    wanted.sort_by_key(|a| ids.iter().position(|id| *id == a.id).unwrap_or(usize::MAX));
    let mut said = Vec::new();
    for a in wanted.into_iter().take(ASKED) {
        match avatar(&a.id) {
            Ok(Some(answer)) => said.push((a.id.clone(), fact(&answer, user))),
            Ok(None) => said.push((a.id.clone(), Fact { gone: true, ..Fact::default() })),
            Err(e) if matches!(e.downcast_ref::<Error>(), Some(Error::RateLimited(_) | Error::Unauthorized | Error::Disabled | Error::Unavailable)) => break,
            Err(_) => {}
        }
    }
    said
}

/// What was said, on the list.
fn told(worn: &mut [WornAvatar], said: &[(String, Fact)], user: Option<&str>) {
    for (id, f) in said {
        let Some(a) = worn.iter_mut().find(|a| a.id == *id) else { continue };
        if !f.name.is_empty() {
            (a.name, a.picture, a.own) = (f.name.clone(), f.picture.clone(), user.is_some_and(|u| u == f.author_id));
        }
        (a.gone, a.known) = (f.gone, true);
    }
}

impl Controller {
    /// [`super::vrchat_data::Request::Wearing`]: the avatars worn on this computer, newest first, and the pinned `ids`; with `ask`,
    /// VRChat is asked about those it did not name yet. What came through another computer is not kept here (`keeps`).
    pub(super) fn wearing(self: &Shared, source: &Source, user: Option<&str>, ids: &[String], ask_vrchat: bool, keeps: bool) -> Vec<WornAvatar> {
        let hidden = |id: &str| super::public_avatars::searcher().locked_hidden(id);
        let snap = self.view();
        let now = crate::parts::public_avatars::worn_now(&snap).filter(|id| orbiters_core::contracts::avatar_gun::is_avatar_id(id));
        let mut worn = listed(avatar_history::worn_by(user), now, ids, hidden, avatar_history::fact_of, user);
        // Used through another computer, what VRChat said is kept with the rest that was read that way.
        let turn = self.kept_turn();
        let mut through = user.filter(|_| !keeps).map(|user| self.kept_through_wearing(user));
        if let Some(t) = &through {
            told(&mut worn, &t.facts, user);
        }
        if ask_vrchat && source.direct_available() {
            let said = ask(&worn, ids, user, |id| source.avatar_seen(id));
            if keeps && !said.is_empty() {
                avatar_history::learn(&avatar_history::record_path(), &said);
            }
            told(&mut worn, &said, user);
            if let Some(t) = through.as_mut() {
                t.facts.retain(|(id, _)| !said.iter().any(|(s, _)| s == id));
                t.facts.extend(said);
            }
        }
        if let Some(t) = through.as_mut() {
            t.facts.retain(|(id, _)| worn.iter().any(|a| a.id == *id));
            t.list = worn.clone();
            if user.is_some_and(|user| self.kept_through_wearing(user) != *t) {
                self.kept_through_wearing_save(turn, t);
            }
        }
        // Until VRChat or the game said it: the last one worn here.
        if let Some((last, at)) = worn.iter().filter(|a| a.at > 0).max_by_key(|a| a.at).map(|a| (a.id.clone(), a.at)) {
            self.wears_by_history(user, last, at);
        }
        worn
    }

    /// `last` is the newest of the avatars worn here by `user`, put on `at`: it is the one worn while neither VRChat nor the game said
    /// which is ([`by_history`]).
    pub(super) fn wears_by_history(&self, user: Option<&str>, last: String, at: i64) {
        self.update_if(|s| {
            let before = self.wears_before.locked().clone();
            let says = by_history(s.public_avatars.wears.as_ref(), before.as_ref(), user, &last, at);
            if says {
                s.public_avatars.wears = Some(Wears { user: None, avatar: last });
            }
            says
        });
        self.wears_kept();
    }

    /// VRChat or the game said which avatar is worn: what the app started with is no longer what is known, also where it is that very
    /// avatar again. (The record has only what the game put on: one chosen with the game closed is in none, and an older one put on in
    /// the game since the start took its place at each look at the list; each answer of VRChat's then showed the chosen one for a moment.)
    pub(super) fn wears_is_said(&self) {
        self.wears_before.locked().take();
    }

    /// At the start, before the window asks: the avatar worn when the app was last used, so that Home has it from its first picture.
    pub(super) fn wears_from_before(&self) {
        // (A test's app knows nothing of the person's.)
        if cfg!(test) {
            return;
        }
        let Some(l) = avatar_history::last(&avatar_history::record_path()) else { return };
        let wears = Wears { user: l.user, avatar: l.avatar };
        *self.wears_before.locked() = Some((wears.clone(), l.at as i64));
        self.update_if(|s| {
            let none = s.public_avatars.wears.is_none();
            if none {
                s.public_avatars.wears = Some(wears);
            }
            none
        });
    }

    /// What is worn now is kept for the next start.
    pub(super) fn wears_kept(&self) {
        if cfg!(test) {
            return;
        }
        let Some(wears) = self.view().public_avatars.wears.clone() else { return };
        let mut kept = KEPT.locked();
        if kept.as_ref() == Some(&wears) {
            return;
        }
        *kept = Some(wears.clone());
        let at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
        orbiters_core::threads::start("avatar-worn-last", move || {
            avatar_history::keep_last(&avatar_history::record_path(), avatar_history::Last { avatar: wears.avatar, user: wears.user, at });
        });
    }

    /// What the signed-in account wears, as VRChat last named it, onto the state (called where VRChat has just been read).
    pub(super) fn wears_said(&self) {
        self.update_if(|s| {
            let Some(user) = s.vrchat_login.user.as_ref().map(|u| u.id.clone()) else { return false };
            let Some(avatar) = orbiters_core::vrchat_api::account_wears(&user) else { return false };
            self.wears_is_said();
            // (With the game running, the account's avatar is not yet the one the game shows.)
            let late = !s.vrchat.running && super::not_worn::came_after_all(s, &avatar, EquipState::Chosen);
            let now = Some(Wears { user: Some(user), avatar });
            let changed = s.public_avatars.wears != now;
            if changed {
                s.public_avatars.wears = now;
            }
            changed || late
        });
        self.wears_kept();
    }

    /// The game that runs said over OSC (or its log) that `avatar` is worn: the account that plays wears it, also once the game closed.
    pub(super) fn wears_in_game(&self, avatar: &str) {
        if !orbiters_core::contracts::avatar_gun::is_avatar_id(avatar) {
            return;
        }
        self.update_if(|s| {
            let w = &s.vrchat.world;
            let user = w.local_player.as_ref().and_then(|me| w.players.iter().find(|(_, n)| *n == me).map(|(id, _)| id.clone()));
            if let Some(user) = &user {
                orbiters_core::vrchat_api::note_wears(user, avatar);
            }
            // Another account than the one signed in plays: this one's avatar is as it was.
            if matches!((&user, &s.vrchat_login.user), (Some(p), Some(u)) if *p != u.id) {
                return false;
            }
            self.wears_is_said();
            let late = super::not_worn::came_after_all(s, avatar, EquipState::Worn);
            let now = Some(Wears { user: user.or_else(|| s.vrchat_login.user.as_ref().map(|u| u.id.clone())), avatar: avatar.to_string() });
            let changed = s.public_avatars.wears != now;
            if changed {
                s.public_avatars.wears = now;
            }
            changed || late
        });
        self.wears_kept();
    }
}

/// The searcher's word on one avatar.
trait Hidden {
    fn locked_hidden(&self, id: &str) -> bool;
}
impl Hidden for std::sync::Mutex<orbiters_core::avatar_search::Searcher> {
    fn locked_hidden(&self, id: &str) -> bool {
        self.locked().hidden(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parts::public_avatars::worn_now;

    const ME: &str = "usr_00000000-0000-4000-8000-000000000001";
    fn id(n: u8) -> String {
        format!("avtr_00000000-0000-4000-8000-0000000000{n:02}")
    }
    fn worn(n: u8, known: bool) -> WornAvatar {
        WornAvatar { id: id(n), name: if known { format!("Avatar {n}") } else { String::new() }, at: 100 - n as i64, known, ..Default::default() }
    }
    fn answer(n: u8, author: &str, release: &str) -> Avatar {
        serde_json::from_value(serde_json::json!({"id": id(n), "name": format!("Named {n}"), "authorId": author, "releaseStatus": release, "thumbnailImageUrl": "https://api.vrchat.cloud/t"})).unwrap()
    }

    /// The pinned one that is not in the history is listed too; VRChat is asked about the pinned first, and what it says shows:
    /// the person's own private upload can be worn, somebody else's no longer, one it does not know neither.
    #[test]
    fn asks_about_the_unnamed_ones_and_says_what_can_no_longer_be_worn() {
        let ids = [id(9), id(3)];
        let mut list = listed(vec![worn(1, true), worn(2, false), worn(3, false), worn(4, false)], Some(&id(8)), &ids, |a| a == id(1), |_| None, Some(ME));
        assert_eq!(list.iter().map(|a| a.id.clone()).collect::<Vec<_>>(), [id(8), id(1), id(2), id(3), id(4), id(9)], "the one worn first, though the history does not have it");
        assert!(list[1].gone, "refused on Public Avatars");
        let mut order = Vec::new();
        let said = ask(&list, &ids, Some(ME), |a| {
            order.push(a.to_string());
            Ok(match a {
                a if a == id(9) => Some(answer(9, ME, "private")),
                a if a == id(3) => Some(answer(3, "usr_other", "private")),
                a if a == id(2) => Some(answer(2, "usr_other", "public")),
                _ => None,
            })
        });
        assert_eq!(order, [id(9), id(3), id(8), id(2), id(4)]);
        told(&mut list, &said, Some(ME));
        let say = |n: u8| list.iter().find(|a| a.id == id(n)).map(|a| (a.name.as_str(), a.own, a.gone, a.known)).unwrap();
        assert_eq!(say(9), ("Named 9", true, false, true));
        assert_eq!(say(3), ("Named 3", false, true, true));
        assert_eq!(say(2), ("Named 2", false, false, true));
        assert_eq!(say(4), ("", false, true, true));
        // A rate limit: what was said stays, the rest is asked another time.
        let mut n = 0;
        let said = ask(&[worn(5, false), worn(6, false), worn(7, false)], &[], Some(ME), |_| {
            n += 1;
            if n == 2 { Err(Error::RateLimited(std::time::Duration::from_secs(5)).into()) } else { Ok(Some(answer(5, ME, "public"))) }
        });
        assert_eq!((said.len(), n), (1, 2));
    }

    /// What the app started with gives way to what was put on since without it, and to another account's; VRChat's and the game's
    /// word does not.
    #[test]
    fn what_was_worn_before_the_start_gives_way_to_what_is_newer() {
        let wears = |n: u8, user: Option<&str>| Wears { user: user.map(str::to_string), avatar: id(n) };
        let before = (wears(1, Some(ME)), 100);
        let says = |now: Option<Wears>, user: Option<&str>, last: u8, at: i64| by_history(now.as_ref(), Some(&before), user, &id(last), at);
        assert!(says(None, None, 2, 1));
        assert!(!says(Some(before.0.clone()), Some(ME), 2, 99) && says(Some(before.0.clone()), Some(ME), 2, 101));
        assert!(!says(Some(before.0.clone()), Some(ME), 1, 101), "the same one");
        assert!(!says(Some(wears(3, Some(ME))), Some(ME), 2, 101), "VRChat's word");
        assert!(says(Some(before.0.clone()), Some("usr_00000000-0000-4000-8000-0000000w0009"), 2, 1), "another account's");
    }

    /// Which avatar is worn: the game's while it runs, else what VRChat said of the account signed in, else the last one worn here;
    /// never another account's.
    #[test]
    fn the_worn_avatar_with_and_without_vrchat_running() {
        let c = Controller::new(orbiters_core::settings::Settings::default());
        let now = |c: &Shared| worn_now(&c.view()).map(str::to_string);
        assert_eq!(now(&c), None);
        c.update(|s| s.public_avatars.wears = Some(Wears { user: None, avatar: id(1) }));
        assert_eq!(now(&c), Some(id(1)), "the last one worn on this computer, nobody signed in");
        // (An account is shown while it is the one of the member signed in to Orbiters.)
        let me = "usr_00000000-0000-4000-8000-0000000w0001";
        let _vrchat = c.test_vrchat_as(me, vec![]);
        orbiters_core::vrchat_api::note_wears(me, &id(2));
        c.wears_said();
        assert_eq!(now(&c), Some(id(2)), "what VRChat's account says");
        // The game: OSC says it, and it stays the account's once the game closed.
        c.update(|s| {
            s.vrchat.running = true;
            s.vrchat.world.local_player = Some("Tester".into());
            s.vrchat.world.players.insert(me.into(), "Tester".into());
            s.n4n0.avatar_id = Some(id(3));
        });
        c.wears_in_game(&id(3));
        assert_eq!(now(&c), Some(id(3)));
        c.wears_in_game("local:sdk_test");
        c.update(|s| {
            s.vrchat.running = false;
            s.n4n0.avatar_id = None;
        });
        assert_eq!(now(&c), Some(id(3)));
        c.wears_said();
        assert_eq!(now(&c), Some(id(3)), "the game's word is the account's");
        // Another account signs in: the other one's avatar is not theirs.
        c.update(|s| s.vrchat_login.user.as_mut().unwrap().id = "usr_00000000-0000-4000-8000-0000000w0002".into());
        assert_eq!(now(&c), None);
    }
}
