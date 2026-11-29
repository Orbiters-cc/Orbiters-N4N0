//! A world of Previous instances put in the person's VRChat world favourites, or taken out (batch 1129, stream D): the star
//! on each row, in the window and in the menus around VRChat. What the account holds is read when Previous instances shows
//! (at most once a minute: nothing is polled), with the signed-in account's own session; a change is only ever the person's
//! own press, and what it did is read back from VRChat's answer. Every surface draws [`Status`] and asks through
//! [`Controller::world_favorites_read`] and [`Controller::world_favorite`].

use super::{Controller, Shared};
use orbiters_core::app_log::OrLog as _;
use orbiters_core::locks::*;
use orbiters_core::vrchat_api::{Error, WorldFavorite, WORLD_GROUP_MOST};
use orbiters_i18n::{fill, mark, tr};
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};

/// What was read is read again after this long, when Previous instances shows again.
const KEEP: Duration = Duration::from_secs(60);

pub const ADDED: &str = mark("Added to {group}");
pub const REMOVED: &str = mark("Removed from {group}");
pub const GONE: &str = mark("Not in your favorites any more");
pub const FULL: &str = mark("Your world favorite lists are full: make room in one in VRChat first.");
pub const NO_GROUP: &str = mark("VRChat shows no world favorite list for your account.");
pub const SIGN_IN: &str = mark("Sign in to VRChat in Settings to keep worlds in your favorites.");
pub const NOT_ADDED: &str = mark("Not added to your favorites: {error}");
pub const NOT_REMOVED: &str = mark("Not removed from your favorites: {error}");

/// The person's VRChat world favourites as the surfaces show them.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Status {
    /// The VRChat account they are of: another account signed in shows nothing of them.
    pub user: Option<String>,
    /// Its world favourite groups (tag, name), in VRChat's order.
    pub groups: Vec<(String, String)>,
    pub worlds: Vec<WorldFavorite>,
    /// They were read for `user`.
    pub read: bool,
    /// The last read for `user` failed, and why (read again when Previous instances shows again).
    pub failed: Option<String>,
    /// The world being put in or taken out now.
    pub busy: Option<String>,
    /// What the last press did.
    pub said: Option<Said>,
}

/// What a press did: for which world, in words, whether it failed; its number tells a new one from the last.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Said {
    pub id: u64,
    pub world: String,
    pub words: String,
    pub failed: bool,
}

/// A world's star, as the account signed in has it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Star {
    /// Not known: no VRChat account here, or not read yet. Pressed, it says why or reads first.
    Unknown,
    /// Not a favourite.
    Off,
    /// In the group of this tag and name.
    On { group: String, name: String },
    /// Being put in or taken out.
    Busy,
}

impl Status {
    /// `world`'s star for the account `user` signed in.
    pub fn star(&self, user: Option<&str>, world: &str) -> Star {
        if user.is_none() || self.user.as_deref() != user {
            return Star::Unknown;
        }
        if self.busy.as_deref() == Some(world) {
            return Star::Busy;
        }
        if !self.read {
            return Star::Unknown;
        }
        match self.worlds.iter().find(|f| f.world == world) {
            Some(f) => Star::On { group: f.group.clone(), name: self.group_name(&f.group).to_string() },
            None => Star::Off,
        }
    }

    /// The name the account gave the group `tag` (its tag when VRChat gave none).
    pub fn group_name<'a>(&'a self, tag: &'a str) -> &'a str {
        self.groups.iter().find(|(t, _)| t == tag).map_or(tag, |(_, n)| n.as_str())
    }

    /// How many worlds the group `tag` holds.
    pub fn held(&self, tag: &str) -> usize {
        self.worlds.iter().filter(|f| f.group == tag).count()
    }

    /// The first group, in VRChat's order, with room for one more: where a press with no group chosen puts a world.
    pub fn first_with_room(&self) -> Option<&str> {
        self.groups.iter().map(|(t, _)| t.as_str()).find(|t| self.held(t) < WORLD_GROUP_MOST)
    }
}

/// What the module keeps.
#[derive(Default)]
pub(super) struct Runtime {
    /// When they were last read, and for whom; a read under way.
    read_at: Option<(Instant, String)>,
    reading: bool,
    said: u64,
}

/// A world's id from a VRChat location (`wrld_…:<instance>`), when it names one.
pub fn world_of(location: &str) -> Option<&str> {
    let world = location.split_once(':').map_or(location, |(w, _)| w);
    orbiters_core::vrchat_log::is_world_id(world).then_some(world)
}

impl Controller {
    /// The signed-in VRChat account's id, when its session may be used here.
    fn favorites_user(&self) -> Option<String> {
        let view = self.view();
        view.vrchat_login.allowed.then(|| view.vrchat_login.user.as_ref().map(|u| u.id.clone())).flatten()
    }

    /// Previous instances shows: the account's world favourites are read, unless they were within [`KEEP`] (or are being
    /// read). Nothing without the account's own session.
    pub fn world_favorites_read(self: &Shared) {
        let Some(user) = self.favorites_user() else { return };
        {
            let mut rt = self.world_favorites.locked();
            if rt.reading || rt.read_at.as_ref().is_some_and(|(at, who)| *who == user && at.elapsed() < KEEP) {
                return;
            }
            rt.reading = true;
        }
        let ctl = self.clone();
        std::thread::Builder::new()
            .name("world-favorites".into())
            .spawn(move || {
                let read = ctl.world_favorites_fetch(&user);
                let mut rt = ctl.world_favorites.locked();
                rt.reading = false;
                if read.is_ok() {
                    rt.read_at = Some((Instant::now(), user));
                }
            })
            .or_log("a thread could not be started");
    }

    /// Reads the groups and the worlds in them for `user`, and shows them if `user` is still the one signed in.
    fn world_favorites_fetch(&self, user: &str) -> anyhow::Result<()> {
        let source = self.vrchat_source();
        let read = source.favorite_world_groups().and_then(|groups| Ok((groups, source.world_favorites()?)));
        let (groups, worlds) = match read {
            Ok(r) => r,
            Err(e) => {
                log_warn!("world favorites: not read: {e:#}", e = e); // i18n: not shown (a log's line)
                if self.favorites_user().as_deref() == Some(user) {
                    let why = said_of(&e);
                    self.update(|s| {
                        let f = &mut s.world_favorites;
                        if f.user.as_deref() != Some(user) {
                            *f = Status { user: Some(user.to_string()), ..Default::default() };
                        }
                        f.failed = Some(why);
                    });
                }
                return Err(e);
            }
        };
        if self.favorites_user().as_deref() != Some(user) {
            anyhow::bail!("the account changed"); // i18n: not shown (a log's line)
        }
        self.update(|s| {
            let f = &mut s.world_favorites;
            if f.user.as_deref() != Some(user) {
                *f = Status { user: Some(user.to_string()), ..Default::default() };
            }
            (f.groups, f.worlds, f.read, f.failed) = (groups, worlds, true, None);
        });
        Ok(())
    }

    /// The person's press on `world`'s star: `on` puts it in the group `group` (none chosen: the first with room), off takes
    /// it out of the group it is in. What VRChat answered is shown, and said.
    pub fn world_favorite(self: &Shared, world: String, group: Option<String>, on: bool) {
        if !orbiters_core::vrchat_log::is_world_id(&world) {
            return;
        }
        let Some(user) = self.favorites_user() else {
            return self.world_favorite_said(&world, tr(SIGN_IN).to_string(), true);
        };
        let mut start = false;
        self.update(|s| {
            let f = &mut s.world_favorites;
            // Not read for this account yet (or read for another): theirs from now on, what VRChat holds read first below.
            if f.user.as_deref() != Some(user.as_str()) {
                *f = Status { user: Some(user.clone()), ..Default::default() };
            }
            if f.busy.is_none() {
                f.busy = Some(world.clone());
                start = true;
            }
        });
        if !start {
            return;
        }
        let ctl = self.clone();
        std::thread::Builder::new()
            .name("world-favorite".into())
            .spawn(move || {
                let words = ctl.world_favorite_change(&user, &world, group, on);
                let still = ctl.favorites_user().as_deref() == Some(user.as_str());
                ctl.update(|s| s.world_favorites.busy = None);
                if still {
                    let (words, failed) = match words {
                        Ok(words) => (words, false),
                        Err(words) => (words, true),
                    };
                    ctl.world_favorite_said(&world, words, failed);
                }
            })
            .or_log("a thread could not be started");
    }

    /// The change itself, on its own thread: what it did, or why not, in words.
    fn world_favorite_change(&self, user: &str, world: &str, group: Option<String>, on: bool) -> Result<String, String> {
        // What VRChat holds now, first: a list read a minute ago may be out of date.
        if let Err(e) = self.world_favorites_fetch(user) {
            return Err(fill(tr(if on { NOT_ADDED } else { NOT_REMOVED }), &[("error", &said_of(&e))]));
        }
        let status = self.view().world_favorites.clone();
        let source = self.vrchat_source();
        let here = status.worlds.iter().find(|f| f.world == world).cloned();
        let result = if on {
            if let Some(f) = here {
                // Already in (from elsewhere, VRChat's own menu): said as done.
                return Ok(fill(tr(ADDED), &[("group", &status.group_name(&f.group))]));
            }
            let tag = match group.filter(|g| status.groups.iter().any(|(t, _)| t == g)) {
                Some(tag) if status.held(&tag) < WORLD_GROUP_MOST => tag,
                Some(_) => return Err(tr(FULL).to_string()),
                None if status.groups.is_empty() => return Err(tr(NO_GROUP).to_string()),
                None => match status.first_with_room() {
                    Some(tag) => tag.to_string(),
                    None => return Err(tr(FULL).to_string()),
                },
            };
            log_info!("world favorites: {world} put in {tag}", world = world, tag = tag); // i18n: not shown (a log's line)
            source.add_world_favorite(world, &tag).map(|_| fill(tr(ADDED), &[("group", &status.group_name(&tag))]))
        } else {
            // Taken out meanwhile (VRChat's own menu): said as done.
            let Some(f) = here else { return Ok(tr(GONE).to_string()) };
            log_info!("world favorites: {world} taken out of {tag}", world = world, tag = f.group); // i18n: not shown (a log's line)
            source.remove_favorite(&f.id).map(|_| fill(tr(REMOVED), &[("group", &status.group_name(&f.group))]))
        };
        // What VRChat holds after it, whatever it answered (an answer lost on the way, a "you already have that favorited").
        self.world_favorites.locked().read_at = None;
        let after = self.world_favorites_fetch(user).is_ok().then(|| self.view().world_favorites.worlds.iter().any(|f| f.world == world));
        match (result, after) {
            (Ok(words), _) => Ok(words),
            // It is as asked after all.
            (Err(_), Some(now)) if now == on => {
                let group = self.view().world_favorites.worlds.iter().find(|f| f.world == world).map(|f| f.group.clone()).unwrap_or_default();
                let name = self.view().world_favorites.group_name(&group).to_string();
                Ok(fill(tr(if on { ADDED } else { REMOVED }), &[("group", &name)]))
            }
            (Err(e), _) => Err(fill(tr(if on { NOT_ADDED } else { NOT_REMOVED }), &[("error", &said_of(&e))])),
        }
    }

    fn world_favorite_said(&self, world: &str, words: String, failed: bool) {
        let id = {
            let mut rt = self.world_favorites.locked();
            rt.said += 1;
            rt.said
        };
        self.update(|s| s.world_favorites.said = Some(Said { id, world: world.to_string(), words, failed }));
    }
}

/// Why, in VRChat's words or ours: a session that ended says to sign in again.
fn said_of(e: &anyhow::Error) -> String {
    match e.downcast_ref::<Error>() {
        Some(Error::Unauthorized | Error::Disabled) => tr(SIGN_IN).to_string(),
        Some(e) => e.to_string(),
        None => e.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbiters_core::vrchat_api::{Routed, Sent};
    use std::sync::{Arc, Mutex};

    const WORLD: &str = "wrld_4cf554b4-430c-4f8f-b53e-1f294eed230b";
    const OTHER: &str = "wrld_00000000-0000-4000-8000-000000000002";

    /// VRChat as these tests have it: its groups and what is in them, changed by what is sent (nothing reaches it).
    struct Fake {
        held: Mutex<Vec<(String, String, String)>>,
        refuse_add: bool,
    }
    impl Fake {
        fn answer(&self, sent: &Sent) -> Routed {
            let url = sent.url.as_str();
            let mut held = self.held.lock().unwrap();
            if url.contains("/favorite/groups") {
                return Routed::Answer(200, serde_json::json!([
                    {"name": "worlds1", "displayName": "Chill", "type": "world"},
                    {"name": "worlds2", "displayName": "Games", "type": "world"},
                    {"name": "avatars1", "displayName": "Mine", "type": "avatar"}
                ]));
            }
            if url.contains("/favorites?type=world") {
                let offset: usize = url.rsplit_once("offset=").unwrap().1.parse().unwrap();
                let page: Vec<serde_json::Value> =
                    held.iter().skip(offset).take(100).map(|(id, w, g)| serde_json::json!({"id": id, "type": "world", "favoriteId": w, "tags": [g]})).collect();
                return Routed::Answer(200, serde_json::Value::Array(page));
            }
            match sent.method.as_str() {
                "POST" if self.refuse_add => Routed::Answer(400, serde_json::json!({"error": {"message": "You already have that favorited", "status_code": 400}})),
                "POST" => {
                    let body: serde_json::Value = serde_json::from_str(sent.body.as_deref().unwrap()).unwrap();
                    let id = format!("fvrt_{}", held.len() + 1);
                    let (w, g) = (body["favoriteId"].as_str().unwrap().to_string(), body["tags"][0].as_str().unwrap().to_string());
                    held.push((id.clone(), w.clone(), g.clone()));
                    Routed::Answer(200, serde_json::json!({"id": id, "type": "world", "favoriteId": w, "tags": [g]}))
                }
                "DELETE" => {
                    let id = url.rsplit('/').next().unwrap().to_string();
                    held.retain(|(i, ..)| *i != id);
                    Routed::Answer(200, serde_json::json!({"success": {"message": "ok"}}))
                }
                _ => Routed::Answer(200, serde_json::json!({"id": "usr_test", "displayName": "Me"})),
            }
        }
    }

    fn signed_in(fake: Fake) -> (Shared, Arc<Fake>, Arc<Mutex<Vec<Sent>>>) {
        let ctl = Controller::new(orbiters_core::settings::Settings::default());
        let fake = Arc::new(fake);
        let f = fake.clone();
        let sent = ctl.test_vrchat_routed(Arc::new(move |sent| f.answer(sent)));
        (ctl, fake, sent)
    }

    fn until(what: impl Fn() -> bool) -> bool {
        let began = Instant::now();
        while began.elapsed() < Duration::from_secs(20) {
            if what() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        false
    }

    fn star(ctl: &Shared, world: &str) -> Star {
        let view = ctl.view();
        view.world_favorites.star(view.vrchat_login.user.as_ref().map(|u| u.id.as_str()), world)
    }

    fn writes(sent: &Arc<Mutex<Vec<Sent>>>) -> Vec<String> {
        sent.lock().unwrap().iter().filter(|s| s.method != "GET").map(|s| format!("{} {}", s.method, s.url.rsplit("/api/1").next().unwrap())).collect()
    }

    /// Previous instances shows: the account's world favourites are read once, the star of a world in one shows it filled with
    /// its group's name, another's empty; shown again within the minute, nothing is asked again.
    #[test]
    fn showing_previous_instances_reads_the_favourites_once() {
        let (ctl, _, sent) = signed_in(Fake { held: Mutex::new(vec![("fvrt_1".into(), WORLD.into(), "worlds2".into())]), refuse_add: false });
        assert_eq!(star(&ctl, WORLD), Star::Unknown, "not read yet");
        ctl.world_favorites_read();
        assert!(until(|| star(&ctl, WORLD) != Star::Unknown));
        assert_eq!(star(&ctl, WORLD), Star::On { group: "worlds2".into(), name: "Games".into() });
        assert_eq!(star(&ctl, OTHER), Star::Off);
        assert!(until(|| !ctl.world_favorites.lock().unwrap().reading));
        let asked = sent.lock().unwrap().len();
        ctl.world_favorites_read();
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(sent.lock().unwrap().len(), asked, "read a moment ago: nothing asked");
        assert!(writes(&sent).is_empty(), "showing it changes nothing");
    }

    /// The star pressed: the world goes in the group chosen (else the first with room) and shows filled with its name; pressed
    /// again it comes out. Each says what it did.
    #[test]
    fn a_press_puts_the_world_in_a_group_and_another_takes_it_out() {
        let (ctl, fake, sent) = signed_in(Fake { held: Mutex::new(Vec::new()), refuse_add: false });
        ctl.world_favorites_read();
        assert!(until(|| star(&ctl, WORLD) == Star::Off));
        ctl.world_favorite(WORLD.into(), Some("worlds2".into()), true);
        assert!(until(|| matches!(star(&ctl, WORLD), Star::On { .. })));
        assert_eq!(star(&ctl, WORLD), Star::On { group: "worlds2".into(), name: "Games".into() });
        assert!(until(|| ctl.view().world_favorites.said.as_ref().is_some_and(|s| !s.failed && s.words.contains("Games"))));
        ctl.world_favorite(WORLD.into(), None, false);
        assert!(until(|| star(&ctl, WORLD) == Star::Off));
        assert!(until(|| ctl.view().world_favorites.said.as_ref().is_some_and(|s| s.id == 2 && !s.failed)));
        // With no group chosen (the menus around VRChat): the first, in VRChat's order.
        ctl.world_favorite(OTHER.into(), None, true);
        assert!(until(|| matches!(star(&ctl, OTHER), Star::On { .. })));
        assert_eq!(star(&ctl, OTHER), Star::On { group: "worlds1".into(), name: "Chill".into() });
        assert_eq!(writes(&sent), ["POST /favorites", "DELETE /favorites/fvrt_1", "POST /favorites"]);
        assert_eq!(fake.held.lock().unwrap().len(), 1);
    }

    /// A full group is never sent to: the next with room takes it, and with none the press says so and sends nothing.
    #[test]
    fn full_lists_are_said_and_nothing_is_sent() {
        fn full(g: &str, from: usize) -> Vec<(String, String, String)> {
            (0..WORLD_GROUP_MOST).map(|n| (format!("fvrt_{g}{}", n + from), format!("wrld_00000000-0000-4000-8000-{:012}", n + from + 10), g.to_string())).collect()
        }
        let held = full("worlds1", 0);
        let (ctl, _, sent) = signed_in(Fake { held: Mutex::new(held), refuse_add: false });
        ctl.world_favorite(WORLD.into(), None, true);
        assert!(until(|| matches!(star(&ctl, WORLD), Star::On { .. })));
        assert_eq!(star(&ctl, WORLD), Star::On { group: "worlds2".into(), name: "Games".into() }, "the first with room");
        let held: Vec<_> = full("worlds1", 0).into_iter().chain(full("worlds2", 1000)).collect();
        let (ctl, _, sent2) = signed_in(Fake { held: Mutex::new(held), refuse_add: false });
        ctl.world_favorite(WORLD.into(), None, true);
        assert!(until(|| ctl.view().world_favorites.said.is_some()));
        let said = ctl.view().world_favorites.said.clone().unwrap();
        assert!(said.failed && said.words == tr(FULL), "{said:?}");
        assert!(writes(&sent2).is_empty());
        assert_eq!(writes(&sent).len(), 1);
    }

    /// VRChat refuses ("you already have that favorited": put in from its own menu meanwhile): what it holds after is read,
    /// and the world shows as a favourite, said as done.
    #[test]
    fn a_refusal_is_checked_against_what_vrchat_holds_after() {
        let (ctl, fake, _) = signed_in(Fake { held: Mutex::new(Vec::new()), refuse_add: true });
        ctl.world_favorites_read();
        assert!(until(|| star(&ctl, WORLD) == Star::Off));
        ctl.world_favorite(WORLD.into(), Some("worlds1".into()), true);
        assert!(until(|| ctl.view().world_favorites.said.is_some()));
        let said = ctl.view().world_favorites.said.clone().unwrap();
        assert!(said.failed && said.words.contains("already"), "{said:?}");
        // Now VRChat holds it (its own menu did it): the same refusal reads as done.
        fake.held.lock().unwrap().push(("fvrt_9".into(), WORLD.into(), "worlds1".into()));
        ctl.world_favorite(WORLD.into(), Some("worlds1".into()), true);
        assert!(until(|| ctl.view().world_favorites.said.as_ref().is_some_and(|s| s.id == 2)));
        assert!(!ctl.view().world_favorites.said.clone().unwrap().failed);
        assert!(matches!(star(&ctl, WORLD), Star::On { .. }));
    }

    /// Without a VRChat sign-in a press says to sign in, and nothing is asked of anyone.
    #[test]
    fn signed_out_a_press_says_to_sign_in() {
        let ctl = Controller::new(orbiters_core::settings::Settings::default());
        ctl.world_favorites_read();
        ctl.world_favorite(WORLD.into(), None, true);
        let said = ctl.view().world_favorites.said.clone().unwrap();
        assert!(said.failed && said.words == tr(SIGN_IN));
        assert_eq!(star(&ctl, WORLD), Star::Unknown);
    }

    #[test]
    fn a_location_names_its_world() {
        assert_eq!(world_of(&format!("{WORLD}:12345~private(usr_x)")), Some(WORLD));
        assert_eq!(world_of(WORLD), Some(WORLD));
        assert_eq!(world_of("offline"), None);
    }

    #[test]
    fn its_words_are_in_every_language() {
        for language in orbiters_i18n::Language::TRANSLATED {
            for words in [ADDED, REMOVED, GONE, FULL, NO_GROUP, SIGN_IN, NOT_ADDED, NOT_REMOVED] {
                let said = orbiters_i18n::in_language(language, || tr(words).to_string());
                assert!(said != words, "{language:?}: {words}");
            }
        }
    }
}
