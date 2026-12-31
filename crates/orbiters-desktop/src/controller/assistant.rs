//! N4N0's assistant asking the app for its own features (REQUEST20 6, `orbiters_n4n0_core::intents`): each intent here is
//! the controller call the window, the overlay or Home already make for the same press (named beside each), never a
//! second way of doing it. What reaches VRChat from the account goes as Home sends it: bound to the VRChat account on
//! show, checked again before it goes. The gate (risk classes, the owner's yes) ran before any of this.

use super::{Controller, Shared};
use orbiters_core::launcher::{Action as Home, LaunchMode, Place, ProfileEdit, Source};
use orbiters_n4n0_core::context::{data, NAME_CHARS};
use orbiters_n4n0_core::intents::{Facts, Intent, Page, SettingKey};
use orbiters_i18n::tr;
use serde_json::{json, Value};
use std::sync::OnceLock;

/// Opens a page of the window (the service's `ShowPage`: the window comes up on it, started when it is closed), set by
/// the service when it starts. Tests have none.
type PageOpener = Box<dyn Fn(String) + Send + Sync>;
static PAGE_OPENER: OnceLock<PageOpener> = OnceLock::new();

/// The service's way of opening a page of the window, as its `ShowPage` does.
pub fn set_page_opener(open: PageOpener) {
    let _ = PAGE_OPENER.set(open);
}

/// Opens `page` of the window (its name as the window knows it: `page:Home`).
pub(super) fn show_page(page: &str) -> Result<(), String> {
    let open = PAGE_OPENER.get().ok_or("The Orbiters window cannot be opened from here.")?; // i18n: not shown
    open(page.to_string());
    Ok(())
}

/// The one friend of `friends` (id, name) the owner named, as their id and name: look-alike letters, symbols, a start or a
/// part of the name as said; several alike is a question for the owner, a close spelling a "did you mean"
/// (`orbiters_n4n0_core::names`, batch 1130 K).
fn pick<'a>(said: &str, friends: impl Iterator<Item = (&'a str, &'a str)>) -> Result<(String, String), String> {
    orbiters_n4n0_core::names::pick(said, friends, |n| orbiters_n4n0_core::context::quoted(n, NAME_CHARS))
}

/// Friends listed for the model at most (every friend is found by name with find_friend).
const FRIENDS_LISTED: usize = 40;
/// Joins of a session listed at most (the newest; the model's lists keep 12).
const SESSION_LISTED: usize = 12;

/// The last session (`orbiters_core::visited::History::last_session`) for the model, at `now` (Unix seconds): its joins
/// oldest first, each by its instance (its world when the instance is not known), batch 1130 K.
fn session_items(history: &orbiters_core::visited::History, running: bool, now: u64) -> Value {
    let Some(session) = history.last_session(running) else {
        return json!({ "items": [], "note": "No VRChat session in this computer's history yet." }); // i18n: not shown
    };
    let earlier = session.joins.len().saturating_sub(SESSION_LISTED);
    let items: Vec<Value> = session
        .joins
        .iter()
        .skip(earlier)
        .map(|(v, name)| {
            let known = !v.instance.is_empty();
            let row = orbiters_n4n0_core::menu::InstanceRow { location: v.location(), world: String::new(), at: v.at };
            json!({
                "ref": if known { v.location() } else { v.world_id.clone() },
                "world": data(name.as_deref().unwrap_or_default(), NAME_CHARS),
                "type": known.then(|| row.kind()),
                "joined_minutes_ago": now.saturating_sub(v.at) / 60,
            })
        })
        .collect();
    json!({
        "vrchat_running": running,
        "session": if running { "the one under way" } else { "the last one: VRChat is closed" }, // i18n: not shown
        "started_minutes_ago": now.saturating_sub(session.started) / 60,
        "earlier_joins_not_listed": earlier,
        "items": items,
    })
}

impl Controller {
    /// Wears `avatar` (a card of N4N0's answers: the person's own press) for the VRChat account `account` it was pressed for,
    /// while it is still the one on show: VRChat's API select with the person's sign-in, the way the demo avatar's switch
    /// (`camera_tools`) and the avatar gun change one. What came of it is said as a notice.
    pub fn wear_avatar(self: &Shared, account: String, avatar: String) {
        if !orbiters_core::vrchat_log::is_vrchat_id(&avatar, "avtr_") {
            return;
        }
        if self.vrchat_shown().as_deref() != Some(account.as_str()) {
            self.notify(super::NoticeKind::Warning, tr("Your VRChat account changed meanwhile: nothing was sent."));
            return;
        }
        let ctl = self.clone();
        let started = std::thread::Builder::new().name("wear-avatar".into()).spawn(move || {
            let same = || ctl.vrchat_shown().as_deref() == Some(account.as_str());
            match orbiters_core::vrchat_api::through::carry::pressed(|| ctl.vrchat_source().select_avatar_while(&avatar, same)) {
                Ok(()) => ctl.notify(super::NoticeKind::Success, tr("Avatar changed")),
                Err(e) => ctl.notify(super::NoticeKind::Error, orbiters_i18n::tr!("The avatar could not be changed: {error}", error = e)),
            }
        });
        if started.is_err() {
            self.notify(super::NoticeKind::Error, tr("The avatar could not be changed now: try again."));
        }
    }

    /// What the app can do now, for the intents' needs (N4N0 adds the prop's).
    pub(super) fn assistant_facts(&self) -> Facts {
        let s = self.view();
        Facts {
            vrchat: s.vrchat.running,
            signed_in: self.account_api().is_some(),
            vrchat_account: matches!(s.launcher.source, Source::SignedIn { .. }),
            calls: matches!(s.n4n0.calls.link, orbiters_n4n0::status::CallLink::Linked { .. }),
            n4n0_prop: false,
            can_drop: false,
            computer: true,
            clipboard: false,
            actions: self.assistant_actions(),
        }
    }

    /// The app's own state for the assistant's questions, keyed as `intents::About` (others' text cut short as data).
    pub(super) fn assistant_state(&self) -> Value {
        let s = self.view();
        // The counts Home's own sections give (batch 1201 A: one list for the window and the assistant).
        let (in_game, website) = {
            let sections = s.launcher.sections();
            (sections.in_game.len(), sections.website.len())
        };
        let recording = match s.capture.state {
            crate::state::CaptureState::Idle => "idle",
            crate::state::CaptureState::Starting => "starting",
            crate::state::CaptureState::Recording => "recording",
            crate::state::CaptureState::Paused => "paused",
            crate::state::CaptureState::Stopping => "stopping",
            crate::state::CaptureState::Importing => "importing",
        };
        json!({
            "explorer_points": s.explorer.points.as_ref().map(|e| json!({ "points": e.points, "title": e.title.as_ref().map(|t| t.name.clone()), "next": e.next.as_ref().map(|n| json!({ "title": n.name, "points_missing": n.remaining })) })),
            "friends": { "in_game": in_game, "on_website": website, "vrchat_account_connected": matches!(s.launcher.source, Source::SignedIn { .. }) },
            "recording": { "state": if s.capture.photo_3d && recording == "recording" { "3d_picture" } else { recording } },
            "translation_agreement": { "agreed": s.settings.translate.orbiters_agreed || s.settings.translate.orbiters_agreed_window },
            "vrchat": { "running": s.vrchat.running, "vr": s.steamvr.running && !s.n4n0.desktop_mode },
        })
    }

    /// The VRChat account on show.
    pub(super) fn vrchat_shown(&self) -> Option<String> {
        match &self.view().launcher.source {
            Source::SignedIn { user_id, .. } if !user_id.is_empty() => Some(user_id.clone()),
            _ => None,
        }
    }

    /// Home's action, bound to the VRChat account it was asked for (`target`), as Home binds its presses to the one on show
    /// (`pages::launcher::as_shown`); refused once another is on show.
    fn as_asked(&self, target: &Value, action: Home) -> Result<Home, String> {
        let asked = target.get("vrchat").and_then(Value::as_str);
        if asked != self.vrchat_shown().as_deref() {
            return Err(tr("Your VRChat account changed meanwhile: nothing was sent.").into());
        }
        Ok(match asked {
            Some(account) => Home::As { account: account.to_string(), action: Box::new(action) },
            None => action,
        })
    }

    /// Who one of these is for, as it stands now: the VRChat account on show, and the friend a name (or "back") means. Taken
    /// as the person is asked; [`Controller::assistant_intent`] does it for those.
    pub(super) fn assistant_target(&self, intent: &Intent, _item: Option<&Value>) -> Result<Value, String> {
        let friend = match intent {
            Intent::Boop { friend: Some(said) } | Intent::RequestInvite { friend: said } | Intent::FriendProfile { friend: said } => Some(self.friend_named(said)?),
            Intent::Boop { friend: None } => {
                let s = self.view();
                let b = s.launcher.boops.first().ok_or("Nobody booped the owner lately.")?; // i18n: not shown
                Some((b.from_id.clone(), b.from_name.clone()))
            }
            Intent::GoToInstance { .. }
            | Intent::GoToWorld { .. }
            | Intent::Play { .. }
            | Intent::AcceptInvite { .. }
            | Intent::SetStatus { .. }
            | Intent::SetStatusText { .. }
            | Intent::SetBio { .. } => None,
            _ => return Ok(Value::Null),
        };
        let mut target = json!({ "vrchat": self.vrchat_shown() });
        if let Some((id, name)) = friend {
            target["friend"] = json!(id);
            target["says"] = json!(name);
        }
        Ok(target)
    }

    /// Play with `place` of the previous instances: for the VRChat account it was asked for, on show, while it is the one signed
    /// in. With nobody signed in it goes as Play does, but on a computer with several profiles, where a private place goes for
    /// an account only (`vrchat_launch::way`).
    fn rejoin(&self, target: &Value, place: Place, mode: LaunchMode) -> Result<Home, String> {
        let play = Home::Play { mode, destination: Some(place) };
        let asked = self.as_asked(target, play.clone())?;
        let live = self.vrchat_session().is_some_and(|session| matches!(&self.view().launcher.source, Source::SignedIn { user_id, .. } if *user_id == session.by.user));
        Ok(if live || self.launcher_several(self.launcher_machine_now().as_ref(), None) { asked } else { play })
    }

    /// VR when SteamVR runs and VRChat is not in desktop mode, as Play's own choice reads it.
    fn launch_mode(&self) -> LaunchMode {
        let s = self.view();
        if s.steamvr.running && !s.n4n0.desktop_mode {
            LaunchMode::Vr
        } else {
            LaunchMode::Desktop
        }
    }

    /// A new Friends+ instance of `world` made for the signed-in VRChat account, then VRChat started (or sent) into it:
    /// Home's Where's `make_and_go` (REQUEST20 2), the region the person played in last.
    fn new_instance_and_play(self: &Shared, target: &Value, world: &str, name: &str, vr: bool) -> Result<Value, String> {
        use super::vrchat_data::{Request, Response, Scope};
        use orbiters_core::vrchat_api::{CreateAccess, InstanceRegion};
        let s = self.view();
        let Some(me) = target.get("vrchat").and_then(Value::as_str) else {
            return Err("A new Friends+ instance is made for the owner's VRChat account: none is connected (Settings).".into()); // i18n: not shown
        };
        // The account it was asked for, still on show (the reading below is bound to it).
        if s.vrchat_login.user.as_ref().map(|u| u.id.as_str()) != Some(me) || self.vrchat_shown().as_deref() != Some(me) {
            return Err(tr("Your VRChat account changed meanwhile: nothing was sent.").into());
        }
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
        let history = orbiters_core::visited::History::load(&orbiters_core::visited::history_file());
        let region = crate::overlay::worlds::panel::go::region_of(crate::pages::launcher::destinations::HistoryView::of(&history, now).region()).unwrap_or(InstanceRegion::Us);
        let made = match self.vrchat_data(Scope::of(&s), Request::CreateInstance { world: world.into(), access: CreateAccess::FriendsPlus, region }) {
            Ok(Response::CreatedInstance(made)) => made,
            Ok(Response::WorldError(e)) => return Err(format!("VRChat did not make the instance: {e:?}")), // i18n: not shown
            Ok(_) => return Err("VRChat answered something unexpected.".into()), // i18n: not shown
            Err(e) => return Err(format!("VRChat did not make the instance: {e}")), // i18n: not shown
        };
        let place = Place { world_id: made.world.clone(), world_name: name.into(), world_picture: String::new(), instance_id: made.id.clone(), access: made.access, region: made.region.clone() };
        let mode = if vr { LaunchMode::Vr } else { LaunchMode::Desktop };
        self.launcher_action(Home::As { account: me.to_string(), action: Box::new(Home::Play { mode, destination: Some(place) }) }, true);
        Ok(json!({ "done": true, "instance": "new Friends+" }))
    }

    /// The friend the owner named, among the VRChat account's friends.
    fn friend_named(&self, said: &str) -> Result<(String, String), String> {
        let s = self.view();
        pick(said, s.launcher.friends.iter().map(|f| (f.id.as_str(), f.name.as_str())))
    }

    /// Runs one of the app's intents, as its page would (the gate already ran). `item`: what an index named in the list
    /// this answered before (its `ref`). `target`: what it is for, as the person was asked ([`Controller::assistant_target`]).
    pub(super) fn assistant_intent(self: &Shared, intent: &Intent, item: Option<&Value>, target: &Value) -> Result<Value, String> {
        let done = || Ok(json!({ "done": true }));
        let friend = || target.get("friend").and_then(Value::as_str).map(str::to_string).ok_or_else(|| "No friend named.".to_string()); // i18n: not shown
        let reference = || item.and_then(|i| i.get("ref")).and_then(Value::as_str).map(str::to_string).ok_or_else(|| "No such item in the last list.".to_string()); // i18n: not shown
        match intent {
            // The overlay's walk boost slider (`ToService::WalkBoost`).
            Intent::WalkBoost { strength, step } => {
                let now = self.view().settings.walk_boost.strength;
                let to = strength.unwrap_or(now + 0.1 * *step as f32).clamp(0.0, 1.0);
                self.set_walk_boost(to, false);
                Ok(json!({ "done": true, "strength": to }))
            }
            // Stop beside the camera (`ToService::StopCapture`).
            Intent::StopRecording => {
                let s = self.view();
                if !matches!(s.capture.state, crate::state::CaptureState::Starting | crate::state::CaptureState::Recording | crate::state::CaptureState::Paused) {
                    return Err("Nothing is recording.".into()); // i18n: not shown
                }
                self.stop_capture(super::StopOf::Person).map_err(|e| e.to_string())?;
                done()
            }
            // The camera's QR code button (`ToService::CameraQr`).
            Intent::CameraQr { on } => {
                self.camera_qr(*on);
                done()
            }
            // The Videos page's list (the file the service keeps).
            Intent::VideoHistory => {
                let history = orbiters_core::video_history::History::load(&orbiters_core::video_history::history_file());
                let mut videos = history.videos.clone();
                videos.sort_by(|a, b| b.last.cmp(&a.last));
                let items: Vec<Value> = videos
                    .iter()
                    .take(12)
                    .map(|v| {
                        // A web link is the video's address; anything else (a file a player played) stays here.
                        let key = if orbiters_core::video_history::openable(&v.url) { "ref" } else { LOCAL };
                        json!({ (key): v.url, "title": v.title.as_deref().map(|t| data(t, NAME_CHARS)).unwrap_or_default(), "channel": v.channel.as_deref().map(|c| data(c, NAME_CHARS)), "plays": v.plays, "last_unix": v.last })
                    })
                    .collect();
                Ok(json!({ "items": items }))
            }
            // The 3D worlds sheet's search (the Map explorer's, `Api::find_worlds`).
            Intent::WorldSearch { query } => {
                let api = orbiters_core::account::Api::new(orbiters_core::account::Server::current());
                let found = api.find_worlds(&orbiters_core::maps::WorldList::Search(query.clone()), 0).map_err(|e| format!("Worlds could not be searched: {e}"))?; // i18n: not shown
                let items: Vec<Value> = found
                    .items
                    .iter()
                    .map(|f| json!({ "ref": f.world.world_id, "name": data(&f.world.name, NAME_CHARS), "author": f.world.author_name.as_deref().map(|a| data(a, NAME_CHARS)), "people_now": f.occupants, "has_3d_preview": f.preview }))
                    .collect();
                // VRC Search's themes where Orbiters has them (credited), by world id.
                let mut items = items;
                // As the member the turn is for: the assistant's tools run under its fence (`orbiters_n4n0::fence`).
                if let Some((api, token)) = self.n4n0.acting(self.identity_epoch()).and_then(|a| a.account()) {
                    let mut found = found.items.clone();
                    orbiters_core::vrc_search::enrich(&api, &token, &mut found);
                    for (item, f) in items.iter_mut().zip(&found) {
                        if let Some(v) = f.vrc_search.as_ref().filter(|v| !v.themes.is_empty()) {
                            item["themes_from_vrc_search"] = json!(data(&v.themes.join(", "), NAME_CHARS));
                        }
                    }
                }
                Ok(json!({ "items": items }))
            }
            // VRC Search's VibeDive through Orbiters (batch 1202 round 2): worlds like a world of the last list, or the one the
            // owner is in, leaning toward themes. Other people's text, as data.
            Intent::WorldsLike { index, themes } => {
                let world = match index {
                    Some(_) => Some(reference()?),
                    None => target.get("world").and_then(Value::as_str).map(str::to_string),
                };
                let themes: Vec<String> = themes.split([',', ';']).map(|t| t.trim().to_lowercase()).filter(|t| !t.is_empty()).take(5).collect();
                if world.is_none() && themes.is_empty() {
                    return Err("No world to start from: search one first, or give themes.".into()); // i18n: not shown
                }
                // As the member the turn is for (its fence).
                let (api, token) = self.n4n0.acting(self.identity_epoch()).and_then(|a| a.account()).ok_or("Sign in to Orbiters to find worlds like this one.")?; // i18n: not shown
                let like = orbiters_core::vrc_search::Like { worlds: world.into_iter().collect(), themes, mix: None };
                let found = api.vrc_search_like(&token, &like).map_err(|e| match orbiters_core::vrc_search::Why::of(&e) {
                    orbiters_core::vrc_search::Why::Off => "Orbiters' server doesn't offer VRC Search yet.".to_string(), // i18n: not shown
                    orbiters_core::vrc_search::Why::Busy(_) => "VRC Search is busy for everyone right now: try again in a minute.".to_string(), // i18n: not shown
                    other => format!("VRC Search could not be asked: {other:?}"), // i18n: not shown
                })?;
                let items: Vec<Value> = found
                    .iter()
                    .take(12)
                    .map(|f| {
                        json!({ "ref": f.world.world_id, "name": data(&f.world.name, NAME_CHARS), "author": f.world.author_name.as_deref().map(|a| data(a, NAME_CHARS)),
                            "shares": data(&f.data.shared_themes.join(", "), NAME_CHARS), "themes": data(&f.data.themes.join(", "), NAME_CHARS), "visits": f.data.visits })
                    })
                    .collect();
                Ok(json!({ "items": items, "data_from": "VRC Search (search.vrcwwt.com)" }))
            }
            // Previous instances (N4N0's menu's list, `invites::read_rows`).
            Intent::Instances => {
                let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
                let items: Vec<Value> = orbiters_n4n0_core::invites::read_rows()
                    .iter()
                    .map(|r| json!({ "ref": r.location, "world": data(&r.world, NAME_CHARS), "type": r.kind(), "region": r.region(), "minutes_ago": now.saturating_sub(r.at) / 60 }))
                    .collect();
                Ok(json!({ "items": items }))
            }
            // Play with a destination, as Home's place chips and the Instances sheet's Go do.
            Intent::GoToInstance { .. } => {
                let location = reference()?;
                let (world_id, instance_id) = location.split_once(':').ok_or("Not a VRChat location.")?; // i18n: not shown
                let (access, region) = orbiters_core::launcher_feed::access(instance_id);
                let place = Place { world_id: world_id.into(), world_name: String::new(), world_picture: String::new(), instance_id: instance_id.into(), access, region };
                self.launcher_action(self.rejoin(target, place, self.launch_mode())?, true);
                done()
            }
            // Home's Where: the places VRChat can start at, as its cards offer them (REQUEST20 2).
            Intent::Places => {
                let s = self.view();
                let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
                let mut items = vec![json!({ "ref": "home", "go": "home", "name": "VRChat's home world" })]; // i18n: not shown
                for i in s.launcher.invites.iter().filter(|i| i.kind == orbiters_core::launcher::InviteKind::Invite && i.place.is_some()).take(3) {
                    items.push(json!({ "ref": i.id, "go": "invite", "name": i.place.as_ref().map(|p| data(&p.world_name, NAME_CHARS)), "from": data(&i.from_name, NAME_CHARS) }));
                }
                for r in orbiters_n4n0_core::invites::read_rows().iter().take(3) {
                    items.push(json!({ "ref": r.location, "go": "instance", "name": data(&r.world, NAME_CHARS), "type": r.kind() }));
                }
                let history = orbiters_core::visited::History::load(&orbiters_core::visited::history_file());
                for f in crate::pages::launcher::destinations::frequent(&history, now).iter().take(3) {
                    items.push(json!({ "ref": f.world_id, "go": "new", "name": data(&f.name, NAME_CHARS), "visits_lately": f.visits, "instance": "a new Friends+ one" })); // i18n: not shown
                }
                Ok(json!({ "items": items }))
            }
            // Home's Play, with or without a place of Where.
            Intent::Play { vr, index } => {
                let mode = if *vr { LaunchMode::Vr } else { LaunchMode::Desktop };
                let go = item.and_then(|i| i.get("go")).and_then(Value::as_str).unwrap_or("home");
                match (index, go) {
                    (None, _) | (Some(_), "home") => self.launcher_action(Home::Play { mode, destination: None }, true),
                    (Some(_), "invite") => self.launcher_action(self.as_asked(target, Home::AcceptInvite { invite: reference()?, mode })?, true),
                    (Some(_), "instance") => {
                        let location = reference()?;
                        let (world_id, instance_id) = location.split_once(':').ok_or("Not a VRChat location.")?; // i18n: not shown
                        let (access, region) = orbiters_core::launcher_feed::access(instance_id);
                        let place = Place { world_id: world_id.into(), world_name: String::new(), world_picture: String::new(), instance_id: instance_id.into(), access, region };
                        self.launcher_action(self.rejoin(target, place, mode)?, true);
                    }
                    (Some(_), "new") => {
                        let name = item.and_then(|i| i.get("name")).and_then(Value::as_str).unwrap_or_default().to_string();
                        return self.new_instance_and_play(target, &reference()?, &name, *vr);
                    }
                    _ => return Err("Not a place of the last places list.".into()), // i18n: not shown
                }
                done()
            }
            // A searched world, as Where's new instance (REQUEST20 2).
            Intent::GoToWorld { .. } => {
                let name = item.and_then(|i| i.get("name")).and_then(Value::as_str).unwrap_or_default().to_string();
                let vr = self.launch_mode() == LaunchMode::Vr;
                self.new_instance_and_play(target, &reference()?, &name, vr)
            }
            // Home's friends list, by its sections (REQUEST20 3): in the game first, then on the website. Batch 1130 K: a
            // long list is cut (the model's tokens), and says so: anyone is found by name with find_friend.
            // Batch 1201 A: the very sections Home draws (`LauncherState::sections`), in their order, with how fresh the list is.
            Intent::FriendsOnline => {
                let s = self.view();
                let sections = s.launcher.sections();
                let online: Vec<&orbiters_core::launcher::Friend> = sections.in_game.iter().chain(&sections.website).copied().collect();
                let items: Vec<Value> = online.iter().take(FRIENDS_LISTED).map(|f| super::friend_watch::friend_json_for(f, &s)).collect();
                if items.is_empty() && !matches!(s.launcher.source, Source::SignedIn { .. } | Source::Database { .. }) {
                    return Err("No friends list here: the owner connects a VRChat account in Settings.".into()); // i18n: not shown
                }
                let more = online.len().saturating_sub(FRIENDS_LISTED);
                let note = (more > 0).then(|| format!("{more} more online are not listed: find_friend finds anyone by name.")); // i18n: not shown
                // Who to join, before who is only online (batch 1260).
                let to_join = super::friend_watch::to_join(&s);
                let now: Vec<Value> = to_join.iter().filter(|f| f["can_join"] == json!(true) && f["with_the_owner_now"].is_null()).take(6).map(|f| f["name"].clone()).collect();
                Ok(json!({
                    "joinable_now": now,
                    "_to_join": to_join,
                    "in_game_count": sections.in_game.len(),
                    "on_website_count": sections.website.len(),
                    "friends": items,
                    "more_online_not_listed": more,
                    "offline_count": sections.offline.len(),
                    "note": note,
                    "connection": super::friend_watch::connection_note(&s),
                    "list_freshness": super::friend_watch::freshness_note(&s),
                    // For N4N0's own answer (`_` fields never reach the model): the list may be behind, and why in the person's words.
                    "_behind": super::friend_watch::freshness_note(&s).is_some(),
                    "_signed_in": matches!(s.launcher.source, Source::SignedIn { .. }),
                }))
            }
            // One friend by name, among all of them (batch 1130 K).
            Intent::FindFriend { friend } => {
                use orbiters_n4n0_core::names::{find, Found};
                let s = self.view();
                if s.launcher.friends.is_empty() && !matches!(s.launcher.source, Source::SignedIn { .. } | Source::Database { .. }) {
                    return Err("No friends list here: the owner connects a VRChat account in Settings.".into()); // i18n: not shown
                }
                let one = |f: &orbiters_core::launcher::Friend| super::friend_watch::friend_json_for(f, &s);
                Ok(match find(friend, s.launcher.friends.iter().map(|f| (f, f.name.as_str()))) {
                    Found::One(f) => json!({ "friends": [one(f)] }),
                    Found::Several(many) => json!({ "friends": many.into_iter().map(one).collect::<Vec<_>>(), "note": "Several friends fit: ask the owner which one." }), // i18n: not shown
                    Found::Close(close) => json!({ "friends": close.into_iter().map(one).collect::<Vec<_>>(), "exact": false, "note": "Nobody by exactly that name: ask \"did you mean …?\" with these." }), // i18n: not shown
                    Found::Nobody => json!({ "friends": [], "friends_known": s.launcher.friends.len(), "note": format!("No friend called {} among the {} friends of the list.", orbiters_n4n0_core::context::quoted(friend, NAME_CHARS), s.launcher.friends.len()) }), // i18n: not shown
                })
            }
            // Friend alerts (batch 1130 K, controller/friend_watch.rs).
            Intent::WatchFriend { friend, when, every, contains } => self.friend_watch_add(friend, *when, *every, contains.clone()),
            Intent::Watches => Ok(self.friend_watch_list()),
            Intent::StopWatching { friend } => self.friend_watch_stop(friend.as_deref()),
            // Automations (batch 1215, controller/automations.rs): the Automation tab's own rules, set by the assistant.
            Intent::AutoAccept { .. } => self.automations_assistant_add(intent),
            Intent::Automations => Ok(self.automations_list()),
            Intent::StopAutomation { index } => self.automations_stop(*index),
            // The owner's own history on this computer (batch 1201 A3: "what's my favourite map?").
            Intent::MyHistory { ask, days, subject } => Ok(self.assistant_history(*ask, *days, subject.as_deref())),
            // The last VRChat run, start to close (batch 1130 K: "in which world was I this session?").
            Intent::LastSession => {
                let history = orbiters_core::visited::History::load(&orbiters_core::visited::history_file());
                Ok(session_items(&history, self.view().vrchat.running, orbiters_core::visited::now()))
            }
            // Home's Boop (back), Request invite, profile.
            Intent::Boop { .. } => {
                self.launcher_action(self.as_asked(target, Home::Boop { to: friend()?, emoji: None })?, true);
                done()
            }
            Intent::RequestInvite { .. } => {
                self.launcher_action(self.as_asked(target, Home::RequestInvite { to: friend()? })?, true);
                done()
            }
            Intent::FriendProfile { .. } => {
                self.launcher_action(self.as_asked(target, Home::OpenProfile { id: friend()? })?, true);
                show_page("page:Home")?;
                done()
            }
            Intent::Invites => {
                let s = self.view();
                let items: Vec<Value> = s
                    .launcher
                    .invites
                    .iter()
                    .take(12)
                    .map(|i| json!({ "ref": i.id, "from": data(&i.from_name, NAME_CHARS), "kind": format!("{:?}", i.kind), "world": i.place.as_ref().map(|p| data(&p.world_name, NAME_CHARS)), "message": data(&i.message, 120) }))
                    .collect();
                Ok(json!({ "items": items }))
            }
            Intent::AcceptInvite { .. } => {
                let invite = reference()?;
                self.launcher_action(self.as_asked(target, Home::AcceptInvite { invite, mode: self.launch_mode() })?, true);
                done()
            }
            // Home's own profile card (REQUEST15 7b).
            Intent::SetStatus { status } => {
                self.launcher_action(self.as_asked(target, Home::EditProfile(ProfileEdit::Status(status.launcher())))?, true);
                done()
            }
            Intent::SetStatusText { text } => {
                self.launcher_action(self.as_asked(target, Home::EditProfile(ProfileEdit::StatusText(text.chars().take(orbiters_core::launcher::STATUS_TEXT_MAX).collect())))?, true);
                done()
            }
            Intent::SetBio { text } => {
                self.launcher_action(self.as_asked(target, Home::EditProfile(ProfileEdit::Bio(text.chars().take(orbiters_core::launcher::BIO_MAX).collect())))?, true);
                done()
            }
            Intent::MyStatus => {
                let s = self.view();
                let me = s.launcher.me.as_ref();
                Ok(json!({
                    "status": me.map(|m| format!("{:?}", m.status)),
                    "status_text": me.map(|m| data(&m.status_text, NAME_CHARS)),
                    "bio": s.launcher.mine.as_ref().map(|m| data(&m.bio, 300)),
                }))
            }
            // The avatars the app knows (REQUEST batch 1129 I): uploaded from this computer's Unity projects (the tab's
            // last scan, read from its file), then the VRChat account's favourites, as the avatar gun's picker reads them.
            Intent::MyAvatars => {
                let scan = orbiters_projects::discovery::cached();
                let s = self.view();
                let mut favourites = Vec::new();
                use super::vrchat_data::{Request, Response, Scope};
                if self.vrchat_shown().is_some() {
                    if let Ok(Response::AvatarGroups(groups)) = self.vrchat_data(Scope::of(&s), Request::AvatarFavoriteGroups) {
                        for (tag, name) in groups.into_iter().take(4) {
                            if favourites.iter().map(|(_, l): &(String, Vec<_>)| l.len()).sum::<usize>() >= AVATARS_LISTED {
                                break;
                            }
                            if let Ok(Response::AvatarList(list)) = self.vrchat_data(Scope::of(&s), Request::AvatarFavorites { group: tag }) {
                                favourites.push((name, list));
                            }
                        }
                    }
                }
                Ok(json!({ "avatars": avatar_items(&scan.projects, &favourites), "favourites_read": self.vrchat_shown().is_some() }))
            }
            // Photos & captures' pictures (2D): the library's index as the window last read it (`screenshots.json`).
            Intent::Photos => {
                let shots = crate::shot_index::look(&orbiters_core::visited::shot_index_file()).shots();
                let in_library = shots.len();
                Ok(json!({ "photos": photo_items(shots), "pictures_in_library": in_library }))
            }
            // The Unity projects tab's list (its last scan).
            Intent::UnityProjects => Ok(json!({ "projects": project_items(&orbiters_projects::discovery::cached().projects) })),
            // Translation's sheet: On, and Into (`ToService::PatchSettings`, the same fields it patches).
            Intent::Translation { on } => {
                let s = self.view();
                let desktop = s.n4n0.desktop_mode;
                let t = &s.settings.translate;
                let agreed = if desktop { t.orbiters_agreed_window } else { t.orbiters_agreed };
                if *on && t.provider == orbiters_core::settings::TranslateProvider::Orbiters && !agreed {
                    return Err("Translation through Orbiters needs the owner's agreement first, on the Translation page (open_page translation): it is never given by voice.".into()); // i18n: not shown
                }
                let patch = if desktop { json!({ "translate": { "enabled": on, "window_on": on } }) } else { json!({ "translate": { "enabled": on } }) };
                self.patch_settings(&patch);
                done()
            }
            Intent::TranslateInto { language } => {
                self.patch_settings(&json!({ "translate": { "target": language } }));
                done()
            }
            // The menus' Settings sheet and the app's language picker.
            Intent::Setting { key, value } => {
                let patch = match key {
                    SettingKey::MenuTheme => json!({ "orbit": { "theme": value } }),
                    SettingKey::ReduceMotion => json!({ "reduce_motion": value == "on" }),
                    SettingKey::AppLanguage => crate::language::patch(orbiters_i18n::normalize(value)),
                };
                self.patch_settings(&patch);
                done()
            }
            // A page of the window, as the overlay's Open in app does (`ToService::ShowPage`).
            Intent::OpenPage { page } => {
                let name = page.window_name().ok_or("Not a page of the window.")?; // i18n: not shown
                show_page(&format!("page:{name}"))?;
                done()
            }
            other => Err(format!("Orbiters - N4N0 has no way to do {} here.", other.name())), // i18n: not shown
        }
    }
}

/// Avatars, pictures and projects listed for the model, at most.
const AVATARS_LISTED: usize = 12;
const LISTED: usize = 12;

/// The avatars the app knows, for the model: those uploaded from this computer's projects first, then `favourites` (each
/// group's name and avatars), each once; the picture's address for the window alone ([`orbiters_n4n0::cited::PICTURE`]).
fn avatar_items(projects: &[orbiters_projects::discovery::Project], favourites: &[(String, Vec<orbiters_core::vrchat_api::Avatar>)]) -> Vec<Value> {
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for p in projects.iter().filter(|p| !p.missing) {
        for a in p.avatars.iter().filter(|a| !a.is_world() && !a.id.is_empty()) {
            if out.len() < AVATARS_LISTED && seen.insert(a.id.clone()) {
                out.push(json!({ "ref": a.id, "name": data(&a.name, NAME_CHARS), "from": format!("uploaded from the project {}", data(&p.name, NAME_CHARS)) })); // i18n: not shown
            }
        }
    }
    for (group, avatars) in favourites {
        for a in avatars {
            if out.len() < AVATARS_LISTED && seen.insert(a.id.clone()) {
                let picture = if a.thumbnail_image_url.is_empty() { &a.image_url } else { &a.thumbnail_image_url };
                let mut item = json!({ "ref": a.id, "name": data(&a.name, NAME_CHARS), "from": format!("favourites: {}", data(group, NAME_CHARS)) }); // i18n: not shown
                if picture.starts_with("https://") {
                    item[orbiters_n4n0::cited::PICTURE] = json!(picture);
                }
                out.push(item);
            }
        }
    }
    out
}

/// The library's pictures (2D) for the model, newest first: when and where each was taken. Its file stays on this
/// computer ([`LOCAL`]: the window's card opens it); the model gets an opaque reference for it (the runtime's). The world's
/// name goes: it is what the owner asks about ("where was my last picture?") and what names the card in the answer.
fn photo_items(shots: Vec<orbiters_core::visited::Shot>) -> Vec<Value> {
    shots
        .into_iter()
        .take(LISTED)
        .map(|s| json!({ (LOCAL): s.path.to_string_lossy(), "world": s.info.world_name.as_deref().map(|n| data(n, NAME_CHARS)).unwrap_or_default(), "taken_unix": s.info.taken }))
        .collect()
}

/// A thing of this computer in an item ([`orbiters_n4n0::cited::LOCAL`]): never sent to Orbiters.
const LOCAL: &str = orbiters_n4n0::cited::LOCAL;

/// The Unity projects tab's projects for the model, the ones worked on last first.
fn project_items(projects: &[orbiters_projects::discovery::Project]) -> Vec<Value> {
    let mut listed: Vec<&orbiters_projects::discovery::Project> = projects.iter().filter(|p| !p.missing).collect();
    listed.sort_by(|a, b| b.modified.cmp(&a.modified));
    listed
        .into_iter()
        .take(LISTED)
        .map(|p| {
            let kind = orbiters_i18n::in_language(orbiters_i18n::Language::En, || p.kind.label().to_string());
            // Its folder stays here ([`LOCAL`]): the model has its name, Unity version and kind.
            json!({ (LOCAL): p.path.to_string_lossy(), "name": data(&p.name, NAME_CHARS), "unity": p.unity, "kind": kind })
        })
        .collect()
}

/// The Automation page, which a flow's notification opens (not one the assistant is told of).
pub const AUTOMATION: &str = "page:Automation"; // i18n: not shown (a page's name)

/// Whether `page` is one the window opens (for the service's hook).
pub fn window_page(page: &str) -> Option<&'static str> {
    if page == AUTOMATION {
        return Some("Automation"); // i18n: not shown (the window's own page name)
    }
    page.strip_prefix("page:").and_then(|name| Page::ALL.into_iter().filter_map(Page::window_name).find(|n| *n == name))
}

/// What the assistant sends never holds a path of this computer, through the real request path.
#[cfg(test)]
#[path = "assistant_paths_tests.rs"]
mod paths_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use orbiters_core::launcher::Presence;

    /// A yes is for the friend and the VRChat account it was asked about: the list changing since changes nobody, another VRChat account
    /// refuses.
    #[test]
    fn what_is_done_is_for_whom_it_was_asked() {
        let ctl = Controller::new(orbiters_core::settings::Settings::default());
        let friend = |id: &str, name: &str| orbiters_core::launcher::Friend { id: id.into(), name: name.into(), ..Default::default() };
        let account = |id: &str| Source::SignedIn { user_id: id.into(), name: String::new() };
        ctl.update(|s| {
            s.launcher.source = account("usr_me");
            s.launcher.friends = vec![friend("usr_sam", "Samuel")].into();
        });
        let boop = Intent::Boop { friend: Some("sam".into()) };
        let target = ctl.assistant_target(&boop, None).unwrap();
        assert_eq!((target["vrchat"].as_str(), target["friend"].as_str(), target["says"].as_str()), (Some("usr_me"), Some("usr_sam"), Some("Samuel")));
        ctl.update(|s| s.launcher.friends = vec![friend("usr_other", "Sam")].into());
        let action = ctl.as_asked(&target, Home::Boop { to: target["friend"].as_str().unwrap().into(), emoji: None }).unwrap();
        assert!(matches!(&action, Home::As { account, action } if account == "usr_me" && matches!(&**action, Home::Boop { to, .. } if to == "usr_sam")), "{action:?}");
        for now in [account("usr_else"), Source::default()] {
            ctl.update(|s| s.launcher.source = now.clone());
            let refused = ctl.assistant_intent(&boop, None, &target).unwrap_err();
            assert!(refused.contains("changed"), "{refused}");
            for intent in [Intent::SetBio { text: "x".into() }, Intent::AcceptInvite { index: 1 }, Intent::GoToWorld { index: 1 }] {
                let refused = ctl.assistant_intent(&intent, Some(&json!({ "ref": "wrld_1:2", "name": "W" })), &target).unwrap_err();
                assert!(refused.contains("changed"), "{intent:?}: {refused}");
            }
        }
    }

    /// Batch 1129 I, round 2: what the avatars', pictures' and projects' tools give the model, from the app's own lists
    /// (made up here: nothing of this computer is read), each with its id; a picture's address for the window alone.
    #[test]
    fn avatars_pictures_and_projects_are_listed_by_their_ids() {
        use orbiters_projects::avatars::Avatar as Uploaded;
        use orbiters_projects::discovery::{Kind, Project};
        let up = |id: &str, name: &str| Uploaded { id: id.into(), name: name.into(), ..Default::default() };
        let projects = vec![
            Project { path: "D:/Unity/Fox".into(), name: "Fox".into(), unity: "2022.3.22f1".into(), kind: Kind::Avatars, modified: 5, avatars: vec![up("avtr_1", "Fox Hoodie"), up("wrld_1", "A world, not an avatar")], ..Default::default() },
            Project { path: "D:/Unity/Gone".into(), name: "Gone".into(), missing: true, avatars: vec![up("avtr_9", "From a project that is gone")], ..Default::default() },
            Project { path: "D:/Unity/Bar".into(), name: "Rooftop Bar".into(), unity: "2022.3.22f1".into(), kind: Kind::Worlds, modified: 9, ..Default::default() },
        ];
        let fav = |id: &str, name: &str, url: &str| orbiters_core::vrchat_api::Avatar { id: id.into(), name: name.into(), thumbnail_image_url: url.into(), ..Default::default() };
        let favourites = vec![("Cute".to_string(), vec![fav("avtr_1", "Fox Hoodie", "https://x/1"), fav("avtr_2", "Moth", "https://x/2"), fav("avtr_3", "No picture", "")])];
        let avatars = avatar_items(&projects, &favourites);
        let ids: Vec<&str> = avatars.iter().map(|a| a["ref"].as_str().unwrap()).collect();
        assert_eq!(ids, ["avtr_1", "avtr_2", "avtr_3"], "uploads first, each once; worlds and missing projects left out");
        assert!(avatars[0]["from"].as_str().unwrap().contains("Fox"));
        assert_eq!(avatars[1][orbiters_n4n0::cited::PICTURE], "https://x/2");
        assert!(avatars[2].get(orbiters_n4n0::cited::PICTURE).is_none());
        let listed = project_items(&projects);
        assert_eq!(listed.iter().map(|p| p["name"].as_str().unwrap()).collect::<Vec<_>>(), ["Rooftop Bar", "Fox"], "the last worked on first, missing ones left out");
        assert_eq!((listed[1]["unity"].as_str(), listed[1]["kind"].as_str()), (Some("2022.3.22f1"), Some("Avatars")));
        // A project's folder stays on this computer: the model gets an opaque reference for it (the runtime's).
        assert_eq!((listed[1][LOCAL].as_str(), listed[1].get("ref")), (Some("D:/Unity/Fox"), None));
        let shot = |path: &str, world: &str, taken: u64| orbiters_core::visited::Shot {
            path: path.into(),
            size: 1,
            info: orbiters_core::visited::ShotInfo { world_id: Some("wrld_1".into()), world_name: Some(world.into()), taken, ..Default::default() },
            sha256: None,
            clean_sha256: None,
        };
        let photos = photo_items((0..20).map(|i| shot(&format!("C:/Pictures/VRChat_{i}.png"), "Rooftop Bar", i)).collect());
        assert_eq!(photos.len(), LISTED);
        assert_eq!((photos[0]["world"].as_str(), photos[0]["taken_unix"].as_u64()), (Some("Rooftop Bar"), Some(0)));
        assert_eq!((photos[0][LOCAL].as_str(), photos[0].get("ref")), (Some("C:/Pictures/VRChat_0.png"), None), "the file stays here");
    }

    fn friend_at(id: &str, name: &str, status: orbiters_core::launcher::Status, presence: Presence, whereabouts: orbiters_core::launcher::Whereabouts) -> orbiters_core::launcher::Friend {
        orbiters_core::launcher::Friend { id: id.into(), name: name.into(), status, presence, whereabouts, ..Default::default() }
    }

    /// Batch 1201 A, the owner's report: "who's online?" answered "Only 193 offline friends" while Home showed friends in the
    /// game. A recorded shape of that moment (made-up people): VRCNext's copy says all 195 are offline, its event log has two
    /// in the game with no place said since they came online. Home's list and the assistant read the same sections, and
    /// neither says "offline" of someone in the game.
    #[test]
    fn the_assistant_reads_the_friends_list_home_shows() {
        use orbiters_core::launcher::{DatabaseApp, Status, Whereabouts};
        use orbiters_core::launcher_seen::{apply, fold, Event};
        let id = |i: usize| format!("usr_{i:08x}-1201-4a00-8000-00000000000a");
        let now = 1_795_000_000;
        let mut state = orbiters_core::launcher::LauncherState {
            friends: (0..195).map(|i| friend_at(&id(i), &format!("Friend {i:03}"), Status::Offline, Presence::Offline, Whereabouts::Offline)).collect::<Vec<_>>().into(),
            ..Default::default()
        };
        let rows = vec![
            (id(7), now - 600, Event::Online { location: String::new(), world: String::new(), status: "active".into() }),
            (id(42), now - 300, Event::Online { location: "private".into(), world: String::new(), status: "join me".into() }),
            // A place from before coming online is the last session's: not where they are.
            (id(7), now - 4000, Event::Place { location: "wrld_00000000-1201-4a00-8000-00000000000b:123".into(), world: "Old Place".into(), picture: String::new() }),
        ];
        apply(&mut state, &fold(rows), now - 60, true, now);
        state.source = Source::Database { app: DatabaseApp::VrcNext, read_at: now - 60, following: true, account: "usr_me".into() };
        // Home: the sections it draws.
        let rows = crate::pages::launcher::list::rows(&state, "", &Default::default());
        let in_game: Vec<usize> = rows.iter().filter_map(|r| match r { crate::pages::launcher::list::Row::Person { group, friend, .. } if group == crate::pages::launcher::list::IN_GAME => Some(*friend), _ => None }).collect();
        assert_eq!(in_game.len(), 2, "Home shows two in the game");
        assert_eq!(crate::pages::launcher::list::counts(&state), (2, 0, 195));
        let ctl = Controller::new(orbiters_core::settings::Settings::default());
        ctl.update(|s| *s.launcher = state.clone());
        let online = ctl.assistant_intent(&Intent::FriendsOnline, None, &Value::Null).unwrap();
        let friends = online["friends"].as_array().unwrap();
        assert_eq!((friends.len(), online["in_game_count"].as_u64(), online["offline_count"].as_u64()), (2, Some(2), Some(193)), "{online}");
        for f in friends {
            assert_eq!(f["section"], "in the game", "{f}");
            assert_ne!(f["where"], "offline", "in the game is never said to be offline: {f}");
            assert!(!f["next"].as_str().unwrap_or_default().contains("come online"), "{f}");
        }
        let unknown = friends.iter().find(|f| f["ref"] == id(7).as_str()).unwrap();
        assert_eq!((unknown["where"].as_str(), unknown["_where"].as_str()), (Some("in the game, where is not known"), Some("unknown")));
        let private = friends.iter().find(|f| f["ref"] == id(42).as_str()).unwrap();
        assert_eq!(private["_where"], "private");
        assert!(online["list_freshness"].as_str().is_some_and(|n| n.contains("VRCX")), "a copy says what it is: {online}");
        // The state counts are Home's too.
        assert_eq!(ctl.assistant_state()["friends"]["in_game"], 2);
    }

    /// Batch 1130 K, the owner's third answer ("<friend> isn't on your list" of a friend who was online, in orange): the
    /// list the model had was the first 30 online friends, said as if it were everyone, and a name was found only when its
    /// letters folded to the same plain ones. Now every friend is found by name, whatever their place in a long list, their
    /// presence or the letters of their name, with a "did you mean" for a slip; the list says it is cut.
    #[test]
    fn every_friend_is_found_by_name_whatever_the_list_or_the_letters() {
        use orbiters_core::launcher::{Status, Whereabouts};
        let ctl = Controller::new(orbiters_core::settings::Settings::default());
        let mut friends: Vec<orbiters_core::launcher::Friend> =
            (0..44).map(|i| friend_at(&format!("usr_{i:02}"), &format!("Friend {i:02}"), Status::Active, Presence::InGame, Whereabouts::Traveling)).collect();
        // The one asked about: in orange, in a private instance, late in the list, in small capitals.
        friends.push(friend_at("usr_kira", "ᴋɪʀᴀ ♡", Status::AskMe, Presence::InGame, Whereabouts::Private));
        friends.push(friend_at("usr_web", "Moth", Status::JoinMe, Presence::Website, Whereabouts::Website));
        friends.push(friend_at("usr_off", "Juniper", Status::Offline, Presence::Offline, Whereabouts::Offline));
        ctl.update(|s| {
            s.launcher.source = Source::SignedIn { user_id: "usr_me".into(), name: String::new() };
            s.launcher.friends = friends.into();
        });
        let online = ctl.assistant_intent(&Intent::FriendsOnline, None, &Value::Null).unwrap();
        assert_eq!(online["friends"].as_array().unwrap().len(), FRIENDS_LISTED);
        assert_eq!(online["more_online_not_listed"], 6);
        assert!(online["note"].as_str().unwrap().contains("find_friend"), "the cut list says so: {online}");
        let found = |said: &str| ctl.assistant_intent(&Intent::FindFriend { friend: said.into() }, None, &Value::Null).unwrap();
        let kira = found("kira");
        assert_eq!(kira["friends"][0]["ref"], "usr_kira", "{kira}");
        assert_eq!(kira["friends"][0]["status"], "orange (ask me)");
        assert_eq!(kira["friends"][0]["where"], "a private instance");
        assert!(kira["friends"][0]["next"].as_str().unwrap().contains("request_invite"), "the help for a private instance: an invite request to them");
        assert!(kira["friends"][0]["next"].as_str().unwrap().contains("no one else"));
        assert_eq!(found("KIRA")["friends"][0]["ref"], "usr_kira");
        assert_eq!(found("moth")["friends"][0]["section"], "on the website");
        assert_eq!(found("juniper")["friends"][0]["section"], "offline", "offline friends are friends too");
        let slip = found("kria");
        assert_eq!((slip["friends"][0]["ref"].as_str(), slip["exact"].as_bool()), (Some("usr_kira"), Some(false)), "{slip}");
        assert!(found("nobody here")["friends"].as_array().unwrap().is_empty());
        // The same matching for what is done for a friend (a boop, an invite request).
        let target = ctl.assistant_target(&Intent::RequestInvite { friend: "Kira".into() }, None).unwrap();
        assert_eq!(target["friend"], "usr_kira");
        // Owner feedback on 0.3.13-dev.12: through VRCX / VRCNext (no session) the model is told what can be done: no
        // invite request; Join where the card offers it.
        ctl.update(|s| s.launcher.source = Source::Database { app: orbiters_core::launcher::DatabaseApp::VrcNext, read_at: 0, following: true, account: "usr_me".into() });
        let kira = found("kira");
        let next = kira["friends"][0]["next"].as_str().unwrap();
        assert!(next.contains("not on") && next.contains("do not offer a request"), "{next}");
        let online = ctl.assistant_intent(&Intent::FriendsOnline, None, &Value::Null).unwrap();
        assert!(online["connection"].as_str().unwrap().contains("cannot be sent from here"), "{online}");
    }

    /// Batch 1260: who to join is the friends in the game now: one asking to be joined first, then where most friends are,
    /// a private instance after those one can enter; each with whom they are; nobody offline or only on the website.
    #[test]
    fn who_to_join_is_who_is_here_with_whom_and_whether_one_can_enter() {
        use orbiters_core::launcher::{Status, Whereabouts};
        let at = |i: &str| Whereabouts::World(orbiters_core::launcher_feed::place(&format!("wrld_00000000-0000-4000-8000-0000000000aa:{i}~hidden(usr_x)~region(eu)"), "Sky Lounge").unwrap());
        let invite = Whereabouts::World(orbiters_core::launcher_feed::place("wrld_00000000-0000-4000-8000-0000000000aa:9~private(usr_x)~region(eu)", "Sky Lounge").unwrap());
        let ctl = Controller::new(orbiters_core::settings::Settings::default());
        ctl.update(|s| {
            s.launcher.source = Source::SignedIn { user_id: "usr_me".into(), name: String::new() };
            s.launcher.friends = vec![
                friend_at("usr_priv", "Juni", Status::AskMe, Presence::InGame, Whereabouts::Private),
                friend_at("usr_inv", "Olle", Status::Active, Presence::InGame, invite),
                friend_at("usr_alone", "Wren", Status::Active, Presence::InGame, at("1")),
                friend_at("usr_a", "Kira", Status::Active, Presence::InGame, at("2")),
                friend_at("usr_b", "Moth", Status::Active, Presence::InGame, at("2")),
                friend_at("usr_blue", "Lark", Status::JoinMe, Presence::InGame, at("3")),
                friend_at("usr_web", "Pebble", Status::Active, Presence::Website, Whereabouts::Website),
                friend_at("usr_off", "Nym", Status::Offline, Presence::Offline, Whereabouts::Offline),
            ]
            .into();
        });
        let v = ctl.assistant_intent(&Intent::FriendsOnline, None, &Value::Null).unwrap();
        assert_eq!(v["joinable_now"], json!(["Lark", "Kira", "Moth", "Wren"]), "{v}");
        let row = |name: &str| v["friends"].as_array().unwrap().iter().find(|f| f["name"] == name).cloned().unwrap();
        assert_eq!(row("Kira")["with"], json!(["Moth"]));
        assert_eq!((&row("Olle")["can_join"], &row("Juni")["can_join"]), (&json!(false), &Value::Null));
        assert_eq!(v["_to_join"].as_array().unwrap().len(), 6);
        // Asked who may come later, those here come with it.
        let soon = ctl.assistant_intent(&Intent::MyHistory { ask: orbiters_n4n0_core::intents::HistoryAsk::OnlineSoon, days: None, subject: None }, None, &Value::Null).unwrap();
        assert_eq!(soon["in_the_game_now"][0]["name"], "Lark", "{soon}");
    }

    /// Batch 1130 K, the owner's first answer: "in which world was I this session?" with VRChat closed is the run that just
    /// ended, its worlds in order, as instances the chat shows as cards.
    #[test]
    fn the_last_session_is_listed_oldest_first_by_its_instances() {
        let mut history = orbiters_core::visited::History::default();
        let a = "wrld_00000000-0000-4000-8000-00000000000a";
        let b = "wrld_00000000-0000-4000-8000-00000000000b";
        history.worlds.insert(a.into(), orbiters_core::visited::WorldVisits { name: Some("Rooftop Bar".into()), visits: vec![1000, 3000] });
        history.worlds.insert(b.into(), orbiters_core::visited::WorldVisits { name: Some("Moon Garden".into()), visits: vec![2000] });
        let join = |w: &str, i: &str, at| orbiters_core::visited::InstanceVisit { world_id: w.into(), instance: i.into(), at };
        history.runs.push(orbiters_core::visited::Run { log: "output_log_x.txt".into(), started: 900, joins: vec![join(a, "1~region(eu)", 1000), join(b, "2~private(usr_00000000-0000-4000-8000-000000000001)", 2000), join(a, "1~region(eu)", 3000)] });
        let out = session_items(&history, false, 3600);
        let worlds: Vec<&str> = out["items"].as_array().unwrap().iter().map(|i| i["world"].as_str().unwrap()).collect();
        assert_eq!(worlds, ["Rooftop Bar", "Moon Garden", "Rooftop Bar"]);
        assert_eq!(out["items"][1]["ref"], format!("{b}:2~private(usr_00000000-0000-4000-8000-000000000001)"));
        assert_eq!(out["items"][1]["type"], "Invite");
        assert_eq!((out["started_minutes_ago"].as_u64(), out["items"][0]["joined_minutes_ago"].as_u64()), (Some(45), Some(43)));
        assert!(out["session"].as_str().unwrap().contains("closed"));
        let cited = orbiters_n4n0::cited::of_list("instances", out["items"].as_array().unwrap());
        assert_eq!(cited.len(), 3, "each join a card: {cited:?}");
        assert!(session_items(&orbiters_core::visited::History::default(), false, 0)["note"].is_string());
    }

    #[test]
    fn a_friend_is_named_once_or_asked_about() {
        let friends = [("usr_1", "Sam"), ("usr_2", "Samuel"), ("usr_3", "Kira"), ("usr_4", "Kíra Two")];
        assert_eq!(pick("sam", friends.iter().copied()), Ok(("usr_1".into(), "Sam".into())), "the exact name first");
        assert!(pick("kira", friends.iter().copied()) == Ok(("usr_3".into(), "Kira".into())));
        assert!(pick("kir", friends.iter().copied()).unwrap_err().contains("Several"), "two alike: the owner is asked");
        assert!(pick("nobody", friends.iter().copied()).unwrap_err().contains("Nobody called"));
        assert!(pick("kria", friends.iter().copied()).unwrap_err().contains("did you mean"), "a slip: asked, never picked");
        assert!(pick("", friends.iter().copied()).is_err());
        assert_eq!(window_page("page:Home"), Some("Home"));
        assert_eq!(window_page("page:Nowhere"), None);
    }
}
