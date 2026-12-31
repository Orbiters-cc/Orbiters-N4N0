//! What the live widgets of an arranged All tools show (batch 1314; `panels::all_tools`): friends, worlds, automations, avatars, the clock. Worked out only while that page
//! shows, twice a second and as another page or list of friends comes, and only for the widgets it has: closed, or as it comes, All tools costs what it did.

use super::panels::all_tools::{self, AvatarTile, FlowTile, Person, WidgetFacts, WorldTile};
use super::panels::{share_sheet, social_sheet, Sheet, SocialKey, PAST};
use super::Panels;
use crate::backend::Ctl;
use crate::controller::vrchat_data::{Request, Response, Scope};
use crate::state::Snapshot;
use crate::worlds::Picture;
use egui::TextureId;
use orbiters_core::avatar_history::WornAvatar;
use orbiters_core::launcher::{Friend, LauncherState, Presence};
use orbiters_core::widget_grid::KeptPage;
use orbiters_i18n::tr;
use std::collections::{HashMap, HashSet};
use std::sync::{mpsc, Arc, Weak};
use std::time::{Duration, Instant};

const AGAIN: Duration = Duration::from_millis(500);
/// The most people a list has, and the avatars.
const FEW: usize = 12;
/// The worlds offered to add.
const WORLDS: usize = 30;

/// What they were made from.
struct From {
    arranging: bool,
    page: KeptPage,
    launcher: Weak<LauncherState>,
    language: orbiters_i18n::Language,
}

impl PartialEq for From {
    fn eq(&self, o: &Self) -> bool {
        self.arranging == o.arranging && self.page == o.page && self.launcher.ptr_eq(&o.launcher) && self.language == o.language
    }
}

#[derive(Default)]
pub(super) struct Widgets {
    made: Option<(From, Instant, Arc<WidgetFacts>)>,
    avatars: Avatars,
    /// The headset's rate and the game's, as told by the panels in a headset ([`Panels::frames_for_widgets`]), and when.
    frames: Option<(Instant, Option<u32>, u32)>,
    past: Vec<u32>,
    counted: Option<Instant>,
}

/// The avatars worn lately: read by the service on a thread, once a visit and as the account changes.
#[derive(Default)]
struct Avatars {
    of: Option<Scope>,
    coming: Option<mpsc::Receiver<Vec<(WornAvatar, Option<Picture>)>>>,
    list: Vec<(WornAvatar, Option<Picture>)>,
}

impl Avatars {
    fn follow(&mut self, snap: &Snapshot, backend: &Ctl) {
        let scope = Scope::of(snap);
        if self.of.as_ref() != Some(&scope) {
            self.list.clear();
            let pins: Vec<String> = snap.settings.home.pinned(scope.vrchat_user().unwrap_or_default()).iter().map(|p| p.id.clone()).collect();
            let (tx, rx) = mpsc::channel();
            (self.of, self.coming) = (Some(scope.clone()), Some(rx));
            let backend = backend.clone();
            let _ = std::thread::Builder::new().name("orbit-worn-lately".into()).spawn(move || {
                // What is known here at once, then with what VRChat says of the rest.
                for ask in [false, true] {
                    if ask && !scope.signed_in() {
                        break;
                    }
                    let Ok(Response::Wearing(mut list)) = backend.vrchat_data(scope.clone(), Request::Wearing { ids: pins.clone(), ask }) else { break };
                    list.retain(|a| !a.gone);
                    // (The pinned first, as on Home.)
                    list.sort_by_key(|a| pins.iter().position(|p| *p == a.id).unwrap_or(usize::MAX));
                    list.truncate(FEW);
                    let whole = ask || list.iter().all(|a| a.known);
                    let list = list.into_iter().map(|a| {
                        let picture = if !a.picture.is_empty() {
                            Some(Picture::Avatar { scope: scope.clone(), avatar_id: a.id.clone(), url: a.picture.clone() })
                        } else {
                            orbiters_projects::avatars::local_thumbnail(&a.id).and_then(|path| path.metadata().ok().map(|m| Picture::Shot { size: m.len(), path, width: 256 }))
                        };
                        (a, picture)
                    }).collect();
                    if tx.send(list).is_err() || whole {
                        break;
                    }
                }
            });
        }
        while let Some(list) = self.coming.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.list = list;
        }
    }
}

fn person(f: &Friend) -> Person {
    Person {
        id: f.id.clone(),
        key: SocialKey::Person(share_sheet::person_key(&f.id)),
        name: f.name.clone(),
        line: social_sheet::where_words(f),
        dot: social_sheet::status_dot(f),
        face: (f.look.icon.clone(), f.id.clone()),
        world: social_sheet::world_key(f),
    }
}

/// The pictures of its worlds and avatars that are here, by id; `get` asks for those that are not.
pub(super) fn pictures(facts: Option<&WidgetFacts>, mut get: impl FnMut(&Picture) -> Option<TextureId>) -> Vec<(String, TextureId)> {
    let Some(w) = facts else { return Vec::new() };
    let all = w.worlds.iter().map(|t| (&t.id, &t.picture)).chain(w.avatars.iter().map(|a| (&a.id, &a.picture)));
    all.filter_map(|(id, picture)| Some((id.clone(), get(picture.as_ref()?)?))).collect()
}

impl Panels {
    /// The game's time for a frame and the headset's (seconds), each turn in a headset: a reading already made for the menus' own way. One figure a second is kept, and
    /// only while a clock is on the page that shows.
    pub fn frames_for_widgets(&mut self, game: Option<f32>, headset: f32) {
        let clock = matches!(self.facts.sheet, Some(Sheet::All | Sheet::Arrange)) && self.facts.widgets.as_ref().is_some_and(|w| w.page.iter().any(|w| w.kind == "clock"));
        if !clock {
            self.widgets.past.clear();
            return;
        }
        let now = Instant::now();
        if self.widgets.counted.is_some_and(|at| now.saturating_duration_since(at) < Duration::from_secs(1)) {
            return;
        }
        self.widgets.counted = Some(now);
        let rate = |s: f32| (1.0 / s.max(0.001)).round() as u32;
        let fps = game.filter(|s| *s > 0.0).map(rate);
        self.widgets.frames = Some((now, fps, rate(headset)));
        if let Some(fps) = fps {
            let past = &mut self.widgets.past;
            if past.len() >= PAST {
                past.remove(0);
            }
            past.push(fps);
        }
        self.widgets.made = self.widgets.made.take().map(|(from, at, facts)| (from, at.checked_sub(AGAIN).unwrap_or(at), facts));
    }

    /// What the widgets show now; none while All tools does not, or is as it comes.
    pub(super) fn widgets_now(&mut self, snap: &Snapshot, now: u64) -> Option<Arc<WidgetFacts>> {
        let arranging = self.facts.sheet == Some(Sheet::Arrange);
        let kept = &snap.settings.home.tools;
        if self.open.is_none() || !(arranging || self.facts.sheet == Some(Sheet::All) && !kept.is_usual()) {
            if self.widgets.made.take().is_some() {
                self.widgets.avatars = Avatars::default();
            }
            return None;
        }
        let from = From { arranging, page: kept.clone(), launcher: Arc::downgrade(&snap.launcher.arc()), language: orbiters_i18n::language() };
        if let Some((was, at, facts)) = &self.widgets.made {
            if at.elapsed() < AGAIN && was.arranging == from.arranging && was.page == from.page && was.launcher.ptr_eq(&from.launcher) && was.language == from.language {
                return Some(facts.clone());
            }
        }
        let new = self.widget_facts(snap, now, arranging);
        // (Nothing changed: the very same, which nothing has to compare field by field.)
        let new = match self.widgets.made.take() {
            Some((_, _, was)) if *was == new => was,
            _ => Arc::new(new),
        };
        self.widgets.made = Some((from, Instant::now(), new.clone()));
        Some(new)
    }

    fn widget_facts(&mut self, snap: &Snapshot, now: u64, arranging: bool) -> WidgetFacts {
        let can_record = snap.video_recording();
        let page: Vec<_> = all_tools::arranged(&snap.settings.home.tools).into_iter().filter(|w| all_tools::there(w.kind, &self.facts, can_record)).collect();
        let has = |kind: &str| arranging || page.iter().any(|w| w.kind == kind);
        let of = |kind: &str| page.iter().filter(|w| w.kind == kind).map(|w| w.of.as_str()).collect::<HashSet<&str>>();
        let mut w = WidgetFacts { signed_in: social_sheet::signed_in(snap).is_some(), can_record, ..Default::default() };
        let friends = &snap.launcher.friends;
        let real = |f: &&Friend| !orbiters_core::service_accounts::is_service(&f.id);
        let online = |f: &&Friend| f.presence == Presence::InGame && real(f);
        if has("friends") {
            let known: HashMap<&str, &Friend> = friends.iter().map(|f| (f.id.as_str(), f)).collect();
            w.online = friends.iter().filter(online).count();
            w.friends = social_sheet::people(snap).iter().filter_map(|id| known.get(id.as_str()).copied()).filter(online).take(FEW).map(person).collect();
        }
        if has("friend") {
            let wanted = of("friend");
            w.people = friends.iter().filter(real).filter(|f| arranging || wanted.contains(f.id.as_str())).map(person).collect();
        }
        if has("here") {
            w.in_world = snap.vrchat.running && snap.vrchat.world.in_world;
            w.here = social_sheet::room(snap).into_iter().take(80).map(|(id, name)| match friends.iter().find(|f| f.id == id) {
                Some(f) => person(f),
                None => Person { key: SocialKey::Person(share_sheet::person_key(&id)), name, line: String::new(), dot: None, face: (String::new(), id.clone()), world: None, id },
            }).collect();
        }
        if has("world") {
            let mut worlds: Vec<(String, String)> = page.iter().filter(|w| w.kind == "world").map(|w| (w.of.clone(), w.name.clone())).collect();
            if arranging {
                worlds.extend(snap.settings.home.worlds.iter().map(|p| (p.id.clone(), p.name.clone())));
                worlds.extend(self.facts.worlds_visited.iter().map(|v| (v.world_id.clone(), v.name.clone())));
            }
            let mut there: HashMap<&str, usize> = HashMap::new();
            for place in friends.iter().filter(real).filter_map(crate::shared_marks::friend_world) {
                *there.entry(place.world_id.as_str()).or_default() += 1;
            }
            let mut seen = HashSet::new();
            worlds.retain(|(id, name)| !id.is_empty() && !name.is_empty() && seen.insert(id.clone()));
            worlds.truncate(WORLDS.max(of("world").len()));
            w.worlds = worlds.into_iter().map(|(id, name)| {
                let picture = self.stage.worlds.as_mut().and_then(|w| w.world_thumbnail_source(&id));
                WorldTile { friends: there.get(id.as_str()).copied().unwrap_or(0), id, name, picture }
            }).collect();
        }
        if has("automation") {
            let wanted = of("automation");
            let all = &snap.automations;
            w.flows = all.flows.iter().filter(|f| arranging || wanted.contains(f.id.to_string().as_str())).map(|f| {
                let name = if f.name.trim().is_empty() { orbiters_n4n0_core::flows::plain(&f.sentence()) } else { f.name.trim().to_string() };
                let line = if all.running.iter().any(|r| r.flow == f.id) {
                    tr("Running now").to_string()
                } else {
                    match all.ran.iter().find(|r| r.flow == f.id) {
                        Some(ran) => tr!("Ran {when}", when = orbiters_ui::format::relative_time(ran.at.max(0) as u64, now)),
                        None => tr("Not run yet").to_string(),
                    }
                };
                FlowTile { id: f.id, name, line }
            }).collect();
        }
        if has("states") {
            w.states = self.stage.host.menu.states.iter().take(FEW).map(|s| (s.id.clone(), s.name.clone(), s.default)).collect();
        }
        if has("avatars") {
            self.widgets.avatars.follow(snap, &self.backend);
            let worn = crate::parts::public_avatars::drawn(snap);
            w.avatars = self.widgets.avatars.list.iter().map(|(a, picture)| AvatarTile { id: a.id.clone(), name: a.name.clone(), worn: worn == Some(a.id.as_str()), picture: picture.clone() }).collect();
        }
        if has("clock") {
            (w.time, w.date) = (crate::words::local_clock(now), super::day_short(now));
            if let Some((_, fps, hz)) = self.widgets.frames.filter(|f| f.0.elapsed() < Duration::from_secs(3)) {
                (w.fps, w.hz, w.past) = (fps, Some(hz), self.widgets.past.clone());
            }
        }
        w.page = page;
        w
    }

    /// A press on one of what the widgets list.
    pub(super) fn act_on_widget(&mut self, action: super::Action, snap: &Snapshot) {
        use super::Action;
        let facts: Option<Arc<WidgetFacts>> = self.action_facts().widgets.clone();
        let Some(w) = facts else { return };
        match action {
            Action::WidgetWorld(n) => {
                if let Some(t) = w.worlds.get(n as usize).filter(|_| self.worlds_here) {
                    self.open_world_sheet(&t.id, &t.name, false, snap);
                }
            }
            Action::WidgetRun(id) => self.backend.automations(crate::automations_view::Command::RunFlow { id }),
            Action::WidgetAvatar(n) => {
                let Some(a) = w.avatars.get(n as usize).filter(|a| !a.worn) else { return };
                self.backend.public_avatars(crate::controller::public_avatars::Command::Equip { id: a.id.clone(), name: a.name.clone() });
            }
            Action::WidgetState(n) => {
                if let Some((id, name, _)) = w.states.get(n as usize) {
                    self.stage.host.effects(vec![orbiters_n4n0_core::menu::Effect::ApplyState { id: id.clone(), name: name.clone() }], snap, &self.backend);
                }
            }
            _ => {}
        }
    }
}

/// Whose faces the widgets need.
pub(super) fn faces(facts: Option<&WidgetFacts>, all: bool) -> Vec<(SocialKey, social_sheet::Face)> {
    // (Of everyone there is to add, only those looked at: the page asks for them itself.)
    facts.filter(|_| !all).map(|w| all_tools::faces_of(w).map(|(k, f)| (k, f.clone())).collect()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbiters_core::launcher::Whereabouts;

    /// A friend in a private world is that and nothing more: no name of the world, no way there.
    #[test]
    fn a_private_friend_stays_private() {
        let mira = Friend { id: "usr_1".into(), name: "Mira".into(), presence: Presence::InGame, whereabouts: Whereabouts::Private, ..Default::default() };
        let shown = person(&mira);
        assert_eq!((shown.line.as_str(), shown.world), (tr("In a private instance"), None));
    }
}
