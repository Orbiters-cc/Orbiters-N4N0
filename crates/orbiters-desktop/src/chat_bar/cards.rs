//! What an answer of N4N0's names, as cards under it (batch 1129 I: "N4N0's answers show real things, not just their
//! names"). The answer's line carries them ([`orbiters_n4n0::cited`]): the worlds, instances, friends, 3D captures and
//! videos the app's own tools gave the model with an id, and that the answer names exactly. A name nothing gave with an id
//! stays text in the answer; nothing is looked up by name.
//!
//! A card is the thing as the app shows it elsewhere: a world's picture from its page on the Map explorer (the Visited
//! worlds page's [`crate::worlds::Infos`]), an instance's kind and region as Where writes them, a friend's round picture
//! with their status dot and where they are as Home's list says, a capture's thumbnail. Its main action goes by the path
//! the app already has for that thing, and nothing starts by itself: a world or an instance becomes Where's choice on
//! Home (a new instance of the world, or the instance once VRChat says it is open: the previous instances' path), and
//! Play stays the person's; a friend's profile opens over Home, with what their row offers; a capture opens in the app's
//! viewer or its Share to …; a video in the browser, as the Videos page opens it. The rest (copy a link or an id, show a
//! folder) is in the card's "…" menu. Names on a card are other people's words: drawn, never read.

use super::ChatBar;
use crate::backend::Ctl;
use crate::ipc::N4n0Command;
use crate::pages::launcher::{access_icon, access_name, cover_uv, person_picture, region_tag, status_name, where_line};
use crate::state::Snapshot;
use crate::worlds::{Info, Picture};
use egui::{pos2, vec2, Align2, Color32, Id, Rect, Sense, Ui};
use orbiters_core::launcher::{Action, Presence, Source};
use orbiters_i18n::{mark, tr};
use orbiters_n4n0::cited::Cited;
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::widgets::{self, Button, Size, Variant};
use orbiters_ui::{anim, icons, popup};
use std::path::PathBuf;

/// A world's instances listed under its card, at most, and a row's height.
const INSTANCE_ROWS: usize = 6;
const INSTANCE_ROW_H: f32 = 44.0;

/// A card's height, and the space between two (and above the first, under the answer's words).
pub const CARD_H: f32 = 64.0;
pub const GAP: f32 = 8.0;
/// A world's picture on its card (VRChat's thumbnails are 4:3; cropped to cover).
const PIC_W: f32 = 76.0;
const RADIUS: f32 = 14.0;

/// What a card asks of the window, which alone shows Home or a library page: done after the chat's frame
/// ([`crate::app::App`]), the chat put away first so the person sees where it went.
#[derive(Clone, Debug, PartialEq)]
pub enum Handoff {
    /// Where's destination on Home: a new instance of the world (`new`), or this very instance, by the previous instances'
    /// path. Nothing starts: Play is the person's.
    Place { world_id: String, instance: String, name: String, new: bool },
    /// Home, where the friend's profile opens (its `OpenProfile` was sent to the service).
    Profile,
    /// A 3D capture: in the app's viewer, or its Share to … (`share`).
    Capture { dir: PathBuf, share: bool },
    /// A picture of Photos & captures: its window, its Share to …, or Copy, as from its own card.
    Picture { path: PathBuf, ask: crate::pages::gallery::PictureAsk },
    /// A project of the Unity projects tab: its pane, and Open in Unity as the pane's own button (`unity`).
    Project { path: PathBuf, unity: bool },
    /// A visited world's page (History, its world page).
    WorldPage { id: String },
    /// A short confirmation (a link copied).
    Told(String),
}

/// The VRChat account on show, as Home binds its presses to it.
fn account(snap: &Snapshot) -> Option<String> {
    match &snap.launcher.source {
        Source::SignedIn { user_id, .. } if !user_id.is_empty() => Some(user_id.clone()),
        _ => None,
    }
}

/// Why Where cannot take a place now (`None`: it can): it shows while VRChat does not run here.
fn place_blocked(snap: &Snapshot) -> Option<&'static str> {
    snap.vrchat.running.then(|| tr("VRChat is running: close it, and Home's Play starts it there."))
}

/// Whether `world` is in this computer's visit history (History has a page for it): the history read once.
fn visited(world: &str) -> bool {
    static VISITED: std::sync::OnceLock<std::collections::HashSet<String>> = std::sync::OnceLock::new();
    let ids = VISITED.get_or_init(|| {
        if cfg!(test) {
            return Default::default();
        }
        let history = orbiters_core::visited::History::load(&orbiters_core::visited::history_file());
        history.worlds.keys().cloned().collect()
    });
    ids.contains(world)
}

/// A world's public instances as VRChat lists them (read once a card asks), and what was asked of each.
#[derive(Default)]
pub struct Instances {
    asked: Option<std::sync::mpsc::Receiver<Result<Vec<orbiters_core::vrchat_api::WorldInstance>, String>>>,
    pub list: Option<Result<Vec<orbiters_core::vrchat_api::WorldInstance>, String>>,
    /// Join or Invite me pressed on an instance: its answer coming, then what it said (and whether it went).
    going: Option<std::sync::mpsc::Receiver<(String, Result<String, String>, bool)>>,
    /// The instances whose last press certainly sent nothing, and which it was (Join or not): Try again is offered there
    /// (A04); never where it may have gone (A03).
    again: std::collections::HashMap<String, bool>,
    /// Which instance, and whether Join (else Invite me), the answer coming is for: its button turns busy (batch 1201 A).
    pressed: Option<(String, bool)>,
    said: std::collections::HashMap<String, Result<String, String>>,
}

/// One action of a card: its words and icon, what it does, and why it cannot be done now.
struct Act {
    label: &'static str,
    glyph: &'static str,
    does: Does,
    blocked: Option<&'static str>,
}

#[derive(Clone, Debug)]
enum Does {
    Hand(Handoff),
    Profile(String),
    Copy(String),
    Browse(String),
    Reveal(PathBuf),
    /// Wear this avatar ([`crate::backend::Backend::wear_avatar`]).
    Wear(String),
    /// Ask this friend for an invite, as Home's row asks (batch 1130 K: a friend in a private instance).
    RequestInvite(String),
    /// The world's public instances under its card, or put away.
    Instances(String),
}

/// Request invite on a friend's card, when they are in the game in a private instance (only an invite gets anyone in), as
/// Home's row would send it: why not now, or nothing (batch 1130 K).
fn request_invite(id: &str, snap: &Snapshot, requested: &std::collections::HashSet<String>) -> Option<Act> {
    let friend = snap.launcher.friends.iter().find(|f| f.id == id)?;
    if friend.presence != Presence::InGame || friend.whereabouts != orbiters_core::launcher::Whereabouts::Private {
        return None;
    }
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
    let blocked = if account(snap).is_none() {
        Some(tr("Sign in to VRChat in Settings to ask for invites from here."))
    } else if snap.launcher.elsewhere {
        Some(snap.launcher.elsewhere_why())
    } else if requested.contains(id) || friend.request_ready_at.is_some_and(|at| at > now) {
        Some(tr("You asked them for an invite a moment ago."))
    } else {
        None
    };
    Some(Act { label: tr("Request invite"), glyph: icons::PAPER_PLANE_TILT, does: Does::RequestInvite(id.to_string()), blocked })
}

/// Join on a friend's card, where VRChat's own link takes the account in without asking (public, Friends+, Friends-only of
/// a friend or its own, a group's public one: the rule Where and Select use), by the path Where takes a place (owner feedback
/// on 0.3.13-dev.12: connected through VRCX / VRCNext the cards offered no Join while the answer said "Join one").
fn join_friend(id: &str, snap: &Snapshot) -> Option<Act> {
    let friend = snap.launcher.friends.iter().find(|f| f.id == id)?;
    let orbiters_core::launcher::Whereabouts::World(place) = &friend.whereabouts else { return None };
    if friend.presence != Presence::InGame {
        return None;
    }
    let me = account(snap).or_else(|| match &snap.launcher.source {
        Source::Database { following: true, account, .. } => Some(account.clone()),
        _ => None,
    })?;
    let has = |who: &str| snap.launcher.is_friend(who);
    crate::pages::launcher::destinations::joinable_without_asking(&place.instance_id, &me, &has).then(|| Act {
        label: tr("Join"),
        glyph: icons::SIGN_IN,
        does: Does::Hand(Handoff::Place { world_id: place.world_id.clone(), instance: place.instance_id.clone(), name: place.world_name.clone(), new: false }),
        blocked: place_blocked(snap),
    })
}

/// Profile on a person's card: the profile over Home with a VRChat session, or from VRCX's / VRCNext's copy for one of its
/// friends; anyone else's page on VRChat's website (owner feedback on 0.3.13-dev.12: a greyed Profile was a dead end).
fn profile_act(id: &str, snap: &Snapshot) -> Act {
    let in_copy = matches!(&snap.launcher.source, Source::Database { .. }) && snap.launcher.friends.iter().any(|f| f.id == id);
    if account(snap).is_some() || in_copy {
        Act { label: tr("Profile"), glyph: icons::USER, does: Does::Profile(id.to_string()), blocked: None }
    } else {
        Act { label: tr("Profile"), glyph: icons::ARROW_SQUARE_OUT, does: Does::Browse(format!("https://vrchat.com/home/user/{id}")), blocked: None }
    }
}

#[cfg(test)]
thread_local! {
    /// Tests: the web addresses a card's press would have opened in the browser, on this thread.
    pub static BROWSED: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// What a card offers: its main action first, then its menu's.
fn acts(cited: &Cited, snap: &Snapshot, requested: &std::collections::HashSet<String>) -> Vec<Act> {
    let copy = |label: &'static str, text: String| Act { label, glyph: icons::COPY, does: Does::Copy(text), blocked: None };
    match cited {
        Cited::World { id, name, .. } => vec![
            Act {
                label: tr("Go there"),
                glyph: icons::PLAY,
                does: Does::Hand(Handoff::Place { world_id: id.clone(), instance: String::new(), name: name.clone(), new: true }),
                blocked: place_blocked(snap),
            },
            // Without a VRChat session the instances cannot be asked for here: the world's page on VRChat's website instead
            // (owner feedback on 0.3.13-dev.12: never a dead button).
            match account(snap) {
                Some(_) => Act { label: tr("Instances"), glyph: icons::USERS_THREE, does: Does::Instances(id.clone()), blocked: None },
                None => Act { label: tr("On VRChat's website"), glyph: icons::ARROW_SQUARE_OUT, does: Does::Browse(format!("https://vrchat.com/home/world/{id}")), blocked: None },
            },
            Act { label: tr("Open in History"), glyph: icons::ARROW_SQUARE_OUT, does: Does::Hand(Handoff::WorldPage { id: id.clone() }), blocked: (!visited(id)).then(|| tr("Only the worlds you visited have a page here.")) },
            copy(tr("Copy link"), format!("https://vrchat.com/home/world/{id}")),
            copy(tr("Copy world ID"), id.clone()),
        ],
        Cited::Instance { location, world } => {
            let (world_id, instance) = location.split_once(':').unwrap_or_default();
            vec![
                Act {
                    label: tr("Join"),
                    glyph: icons::SIGN_IN,
                    does: Does::Hand(Handoff::Place { world_id: world_id.into(), instance: instance.into(), name: world.clone(), new: false }),
                    blocked: place_blocked(snap),
                },
                copy(tr("Copy link"), format!("https://vrchat.com/home/launch?worldId={world_id}&instanceId={instance}")),
                copy(tr("Copy world ID"), world_id.into()),
            ]
        }
        Cited::User { id, .. } => join_friend(id, snap)
            .into_iter()
            .chain(request_invite(id, snap, requested))
            .chain([
                profile_act(id, snap),
                copy(tr("Copy link"), format!("https://vrchat.com/home/user/{id}")),
                copy(tr("Copy user ID"), id.clone()),
            ])
            .collect(),
        Cited::Capture { key, .. } => {
            let dir = PathBuf::from(key);
            // Only a capture of this computer's own library, still there.
            let here = dir.starts_with(&snap.settings.sessions_dir) && dir.is_dir();
            let gone = (!here).then(|| tr("This capture is no longer on this computer."));
            vec![
                Act { label: tr("Open"), glyph: icons::CUBE, does: Does::Hand(Handoff::Capture { dir: dir.clone(), share: false }), blocked: gone },
                Act { label: tr("Share to …"), glyph: icons::USERS, does: Does::Hand(Handoff::Capture { dir: dir.clone(), share: true }), blocked: gone },
                Act { label: tr("Show in folder"), glyph: icons::FOLDER_OPEN, does: Does::Reveal(dir), blocked: gone },
            ]
        }
        Cited::Avatar { id, .. } => vec![
            // Wearing it needs a VRChat session: without one, its page on VRChat's website.
            match account(snap) {
                Some(_) => Act { label: tr("Wear"), glyph: icons::PERSON, does: Does::Wear(id.clone()), blocked: snap.launcher.elsewhere.then(|| snap.launcher.elsewhere_why()) },
                None => Act { label: tr("On VRChat's website"), glyph: icons::ARROW_SQUARE_OUT, does: Does::Browse(format!("https://vrchat.com/home/avatar/{id}")), blocked: None },
            },
            copy(tr("Copy avatar ID"), id.clone()),
            copy(tr("Copy link"), format!("https://vrchat.com/home/avatar/{id}")),
        ],
        Cited::Picture { path, .. } => {
            use crate::pages::gallery::PictureAsk;
            let file = PathBuf::from(path);
            let gone = (!file.is_file()).then(|| tr("This picture is no longer on this computer."));
            let hand = |ask| Does::Hand(Handoff::Picture { path: file.clone(), ask });
            vec![
                Act { label: tr("Open"), glyph: icons::IMAGE, does: hand(PictureAsk::Open), blocked: gone },
                Act { label: tr("Share to …"), glyph: icons::USERS, does: hand(PictureAsk::Share), blocked: gone },
                Act { label: tr("Copy"), glyph: icons::COPY, does: hand(PictureAsk::Copy), blocked: gone },
                Act { label: tr("Show in folder"), glyph: icons::FOLDER_OPEN, does: Does::Reveal(file.clone()), blocked: gone },
            ]
        }
        Cited::Project { path, .. } => {
            let dir = PathBuf::from(path);
            let gone = (!dir.is_dir()).then(|| tr("This project's folder is no longer on this computer."));
            vec![
                Act { label: tr("Open"), glyph: icons::CUBE, does: Does::Hand(Handoff::Project { path: dir.clone(), unity: false }), blocked: gone },
                Act { label: tr("Open in Unity"), glyph: icons::PLAY, does: Does::Hand(Handoff::Project { path: dir.clone(), unity: true }), blocked: gone },
                Act { label: tr("Show in folder"), glyph: icons::FOLDER_OPEN, does: Does::Reveal(dir), blocked: gone },
            ]
        }
        Cited::Video { url, .. } => vec![
            Act {
                label: tr("Open"),
                glyph: icons::ARROW_SQUARE_OUT,
                does: Does::Browse(url.clone()),
                blocked: (!orbiters_core::video_history::openable(url)).then(|| tr("Not a web page.")),
            },
            copy(tr("Copy link"), url.clone()),
        ],
    }
}

impl ChatBar {
    /// Shows `texture` as the picture of what `id` names (a world's, a friend's, a capture's key) instead of reading it:
    /// screenshots, which reach no network.
    pub fn stage_picture(&mut self, id: &str, texture: egui::TextureHandle) {
        self.staged.insert(id.to_string(), texture);
    }

    /// The cards of `refs`, one under the other, the column's width, from the cursor of `ui`.
    pub(super) fn cards(&mut self, ui: &mut Ui, ctl: &Ctl, snap: &Snapshot, refs: &[Cited], line: u64) {
        let width = ui.available_width();
        self.scope = Some(crate::controller::vrchat_data::Scope::of(snap));
        self.follow_instances(ui.ctx());
        self.drawing_line = line;
        // The account's world favourites, read once for the stars of world cards (the service reads at most once a minute);
        // what a star's press did, said once it is known.
        if refs.iter().any(|c| matches!(c, Cited::World { .. })) && !self.favorites_read {
            self.favorites_read = true;
            ctl.world_favorites_read();
        }
        if let (Some(before), Some(said)) = (self.favorite_pressed, snap.world_favorites.said.as_ref()) {
            if said.id > before {
                self.favorite_pressed = None;
                self.handoff = Some(Handoff::Told(said.words.clone()));
            }
        }
        for (i, cited) in refs.iter().enumerate() {
            ui.allocate_exact_size(vec2(width, GAP), Sense::hover());
            let (rect, _) = ui.allocate_exact_size(vec2(width, CARD_H), Sense::hover());
            self.card(ui, ctl, snap, cited, rect, (line, i));
            // A world's instances, under its card while they are open.
            if let Cited::World { id, .. } = cited {
                if self.expanded.as_ref().is_some_and(|(l, w)| *l == line && w == id) {
                    self.instance_rows(ui, ctl, snap, id, width, line);
                }
            }
        }
    }

    /// Asks VRChat for `world`'s public instances once (the Go there panel's read, [`Request::WorldInstances`]), for the
    /// account on show.
    ///
    /// [`Request::WorldInstances`]: crate::controller::vrchat_data::Request::WorldInstances
    fn ask_instances(&mut self, ctl: &Ctl, snap: &Snapshot, world: &str) {
        let entry = self.instances.entry(world.to_string()).or_default();
        if entry.asked.is_some() || entry.list.as_ref().is_some_and(Result::is_ok) || account(snap).is_none() {
            return;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        entry.asked = Some(rx);
        entry.list = None;
        let (ctl, scope, world) = (ctl.clone(), crate::controller::vrchat_data::Scope::of(snap), world.to_string());
        let _ = std::thread::Builder::new().name("chat-instances".into()).spawn(move || {
            use crate::controller::vrchat_data::{Request, Response};
            let answer = match ctl.vrchat_data(scope, Request::WorldInstances { world }) {
                Ok(Response::WorldInstances(found)) => {
                    let mut items = found.items;
                    items.sort_by(|a, b| b.occupants.cmp(&a.occupants));
                    Ok(items)
                }
                Ok(Response::WorldError(e)) => Err(e.words()),
                Ok(_) => Err(tr("VRChat answered something unexpected.").to_string()),
                Err(e) => Err(e),
            };
            let _ = tx.send(answer);
        });
    }

    /// What came of the instances asked and of a Join or an Invite me.
    fn follow_instances(&mut self, ctx: &egui::Context) {
        let mut waiting = false;
        for view in self.instances.values_mut() {
            if let Some(rx) = &view.asked {
                match rx.try_recv() {
                    Ok(list) => {
                        view.list = Some(list);
                        view.asked = None;
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty) => waiting = true,
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                        view.list = Some(Err(tr("VRChat did not answer: try again.").to_string()));
                        view.asked = None;
                    }
                }
            }
            if let Some(rx) = &view.going {
                match rx.try_recv() {
                    Ok((instance, said, safe)) => {
                        match view.pressed.take() {
                            Some((_, join)) if safe && said.is_err() => {
                                view.again.insert(instance.clone(), join);
                            }
                            _ => {
                                view.again.remove(&instance);
                            }
                        }
                        view.said.insert(instance, said);
                        view.going = None;
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty) => waiting = true,
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                        view.going = None;
                        if let Some((instance, _)) = view.pressed.take() {
                            view.said.insert(instance, Err(tr("Orbiters - N4N0 lost the answer: it may have been sent. Look at your VRChat notifications before pressing again.").to_string()));
                        }
                    }
                }
            }
        }
        if waiting {
            ctx.request_repaint_after(std::time::Duration::from_millis(150));
        }
    }

    /// Join (`join`: the overlay's Go there, straight into it) or Invite me (an invite to oneself) to one listed instance: the
    /// person's press, for the account on show, through the same requests as the Go there panel.
    fn go(&mut self, ctl: &Ctl, snap: &Snapshot, world: &str, instance: &str, join: bool) {
        let Some(view) = self.instances.get_mut(world) else { return };
        if view.going.is_some() || account(snap).is_none() {
            return;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        view.going = Some(rx);
        view.pressed = Some((instance.to_string(), join));
        view.said.remove(instance);
        view.again.remove(instance);
        let (ctl, scope, world, instance) = (ctl.clone(), crate::controller::vrchat_data::Scope::of(snap), world.to_string(), instance.to_string());
        let _ = std::thread::Builder::new().name("chat-go".into()).spawn(move || {
            use crate::controller::travel::Went;
            use crate::controller::vrchat_data::{Request, Response};
            let request = if join { Request::GoThere { world, instance: instance.clone() } } else { Request::InviteSelf { world, instance: instance.clone() } };
            // Whether a failure certainly sent nothing (VRChat refused, or nothing left): only then is Try again offered (A03).
            let mut safe = true;
            let said = match ctl.vrchat_data(scope, request) {
                // A running VRChat travels, or opens the world's page and waits for its Join (owner's rule 2).
                Ok(Response::Went(Went::Direct)) => Ok(tr("Sent to your VRChat: it goes there, or shows the world: press Join").to_string()),
                Ok(Response::Went(Went::Started)) => Ok(tr("Starting VRChat").to_string()),
                Ok(Response::Went(Went::Invited(_))) | Ok(Response::Invited) => Ok(tr("Invite sent: look at your VRChat notifications").to_string()),
                // What went wrong and what to do (batch 1201 A).
                Ok(Response::WorldError(e)) => {
                    safe = crate::invite_me::not_sent(&e);
                    Err(if join { e.words() } else { crate::invite_me::failure_words(&e) })
                }
                Ok(_) => {
                    safe = false;
                    Err(tr("VRChat answered something unexpected.").to_string())
                }
                Err(e) => {
                    safe = false;
                    Err(e)
                }
            };
            let _ = tx.send((instance, said, safe));
        });
    }

    /// Screenshots (no VRChat): Invite me (or Join) pressed on `instance` of `world`, its answer coming (`said` none: busy for
    /// ever) or come.
    pub fn stage_instance_press(&mut self, world: &str, instance: &str, join: bool, said: Option<Result<String, String>>) {
        let Some(view) = self.instances.get_mut(world) else { return };
        match said {
            Some(said) => {
                // A refusal (nothing sent): Try again beside it.
                if said.is_err() {
                    view.again.insert(instance.to_string(), join);
                }
                view.said.insert(instance.to_string(), said);
            }
            None => {
                let (tx, rx) = std::sync::mpsc::channel();
                // Never answered: the picture is of the wait.
                std::mem::forget(tx);
                view.going = Some(rx);
                view.pressed = Some((instance.to_string(), join));
            }
        }
    }

    /// Shows `list` as `world`'s instances, open under its card of the answer said at `line` (screenshots: no VRChat).
    pub fn stage_instances(&mut self, line: u64, world: &str, list: Vec<orbiters_core::vrchat_api::WorldInstance>) {
        self.instances.insert(world.to_string(), Instances { list: Some(Ok(list)), ..Default::default() });
        self.expanded = Some((line, world.to_string()));
    }

    /// Opens `world`'s instances under its card of the answer said at `line` (tests: a menu's rows are not noted).
    #[cfg(test)]
    pub(super) fn expand_for_test(&mut self, line: u64, world: &str) {
        self.expanded = Some((line, world.to_string()));
    }

    /// `world`'s public instances under its card: kind, region, people, Join and Invite me.
    fn instance_rows(&mut self, ui: &mut Ui, ctl: &Ctl, snap: &Snapshot, world: &str, width: f32, line: u64) {
        self.ask_instances(ctl, snap, world);
        let rows: Result<Vec<orbiters_core::vrchat_api::WorldInstance>, Option<String>> = match self.instances.get(world).and_then(|v| v.list.clone()) {
            Some(Ok(list)) => Ok(list.into_iter().take(INSTANCE_ROWS).collect()),
            Some(Err(e)) => Err(Some(e)),
            None => Err(None),
        };
        let p = ui.painter().clone();
        let list = match rows {
            Ok(list) if !list.is_empty() => list,
            other => {
                let (r, _) = ui.allocate_exact_size(vec2(width, 40.0), Sense::hover());
                let words = match other {
                    Err(None) => tr("Asking VRChat…").to_string(),
                    Err(Some(e)) => e,
                    Ok(_) => tr("No public instance of it right now.").to_string(),
                };
                widgets::text_truncated(&p, pos2(r.left() + 20.0, r.center().y), Align2::LEFT_CENTER, &Txt::new(words, 12.0).color(theme::fg_3()), width - 40.0);
                return;
            }
        };
        let going = self.instances.get(world).is_some_and(|v| v.going.is_some());
        for (i, inst) in list.iter().enumerate() {
            let (r, _) = ui.allocate_exact_size(vec2(width, INSTANCE_ROW_H), Sense::hover());
            let row = Rect::from_min_max(pos2(r.left() + 16.0, r.top() + 4.0), pos2(r.right(), r.bottom()));
            p.rect_filled(row, theme::radius(10.0), theme::white(0.03));
            widgets::icon(&p, pos2(row.left() + 18.0, row.center().y), access_icon(inst.access), 14.0, theme::fg_2());
            let kind = access_name(inst.access);
            let place = if inst.region.is_empty() { kind.to_string() } else { format!("{kind} · {}", region_tag(&inst.region)) };
            widgets::text(&p, pos2(row.left() + 34.0, row.center().y), Align2::LEFT_CENTER, &Txt::new(place, 12.5).weight(weight::MEDIUM));
            let people = match inst.capacity {
                Some(c) => format!("{} / {c}", inst.occupants),
                None => inst.occupants.to_string(),
            };
            widgets::icon(&p, pos2(row.left() + 160.0, row.center().y), icons::USERS, 12.0, theme::fg_3());
            widgets::text(&p, pos2(row.left() + 172.0, row.center().y), Align2::LEFT_CENTER, &Txt::new(people, 12.0).color(theme::fg_3()));
            let said = self.instances.get(world).and_then(|v| v.said.get(&inst.id).cloned());
            let mut right = row.right() - 10.0;
            if let Some(said) = said {
                let (ok, words) = match said {
                    Ok(w) => (true, w),
                    Err(e) => (false, e),
                };
                // Nothing went for certain: the same press again, beside why (A04).
                let again = self.instances.get(world).and_then(|v| v.again.get(&inst.id).copied()).filter(|_| !ok && inst.can_join && !inst.full && !inst.closed && !going);
                if let Some(join) = again {
                    let b = Button::new(tr("Try again")).icon(icons::ARROW_CLOCKWISE).variant(Variant::Ghost).size(Size::Sm).id_salt(Id::unique(("chat-instance-again", line, world, i)));
                    let w = b.desired_width(ui);
                    let at = Rect::from_min_size(pos2(right - w, row.center().y - 16.0), vec2(w, 32.0));
                    right = at.left() - 8.0;
                    if widgets::activated_fresh(&b.show_at(ui, at)) {
                        self.go(ctl, snap, world, &inst.id, join);
                    }
                }
                let room = Rect::from_min_max(pos2(row.left() + 230.0, row.top()), pos2(right, row.bottom()));
                let shown = crate::invite_me::said(&p, room, ok, &words, 11.5);
                // Cut to two lines: all of it on hover.
                ui.interact(shown, Id::unique(("chat-instance-said", line, world, i)), Sense::hover()).on_hover_text(words);
                continue;
            }
            // The pressed button turns busy until VRChat answers (batch 1201 A).
            if let Some((_, join)) = self.instances.get(world).and_then(|v| v.pressed.as_ref()).filter(|(at, _)| *at == inst.id).filter(|_| going) {
                let words = crate::invite_me::sending_words(*join);
                let w = crate::invite_me::busy_width(ui, words, 12.0, 32.0);
                crate::invite_me::busy(&p, Rect::from_min_size(pos2(right - w, row.center().y - 16.0), vec2(w, 32.0)), words, 12.0);
                ui.ctx().request_repaint();
                continue;
            }
            let id = Id::unique(("chat-instance", line, world, i));
            let open = inst.can_join && !inst.full && !inst.closed;
            let why = (!open).then(|| if inst.full { tr("That instance is full now.") } else { tr("You cannot join that instance.") });
            for (label, glyph, join) in [(tr("Join"), icons::SIGN_IN, true), (tr("Invite me"), icons::PAPER_PLANE_TILT, false)] {
                let b = Button::new(label).icon(glyph).variant(if join { Variant::Secondary } else { Variant::Ghost }).size(Size::Sm).enabled(open && !going).id_salt(id.with(label));
                let b = match why {
                    Some(w) => b.hint(w),
                    None => b,
                };
                let w = b.desired_width(ui);
                let at = Rect::from_min_size(pos2(right - w, row.center().y - 16.0), vec2(w, 32.0));
                right = at.left() - 6.0;
                if widgets::activated_fresh(&b.show_at(ui, at)) {
                    self.go(ctl, snap, world, &inst.id, join);
                }
            }
        }
    }

    fn card(&mut self, ui: &mut Ui, ctl: &Ctl, snap: &Snapshot, cited: &Cited, rect: Rect, key: (u64, usize)) {
        let id = Id::unique(("chat-card", key));
        let resp = ui.interact(rect, id, Sense::hover());
        let hover = anim::toggle(ui.ctx(), id.with("hover"), resp.hovered(), anim::Spring::SNAPPY);
        let p = ui.painter().clone();
        widgets::frame(&p, rect, RADIUS, theme::mix(theme::white(0.04), theme::white(0.07), hover));
        let acts = acts(cited, snap, &self.requested);
        // The main action, then the "…" of the others, at the card's right.
        let main = &acts[0];
        let b = Button::new(main.label).icon(main.glyph).variant(Variant::Secondary).size(Size::Sm).enabled(main.blocked.is_none()).id_salt(id.with("main"));
        let b = match main.blocked {
            Some(why) => b.hint(why),
            None => b,
        };
        let bw = b.desired_width(ui);
        let more = Rect::from_center_size(pos2(rect.right() - 12.0 - 16.0, rect.center().y), vec2(32.0, 32.0));
        let main_rect = Rect::from_min_size(pos2(more.left() - 6.0 - bw, rect.center().y - 16.0), vec2(bw, 32.0));
        // A world's star (stream D's, as on Previous instances): in the account's favourites or not, and a press to change it.
        let mut text_right = main_rect.left();
        if let Cited::World { id: world, .. } = cited {
            let at = pos2(main_rect.left() - 6.0 - 15.0, rect.center().y);
            text_right = at.x - 15.0;
            let favorites = crate::pages::launcher::previous::Favorites::of(snap);
            if let Some(starred) = crate::pages::launcher::previous::star(ui, &favorites, at, world) {
                ctl.world_favorite(&starred.account, &starred.world, starred.group.as_deref(), starred.on);
                self.favorite_pressed = snap.world_favorites.said.as_ref().map_or(Some(0), |s| Some(s.id));
            }
        }
        let mut picked = None;
        if widgets::activated_fresh(&b.show_at(ui, main_rect)) {
            picked = Some(0);
        }
        let items: Vec<popup::Item<'_>> = acts[1..]
            .iter()
            .map(|a| {
                let item = popup::Item::new(a.label).icon(a.glyph);
                match a.blocked {
                    Some(why) => item.detail(why).disabled(),
                    None => item,
                }
            })
            .collect();
        // Its list holds the foreground while it is up, the frame it closes in included: the chat says it is its own
        // (`ChatBar::before_page`).
        let menu = ui.scope_id().with(("menu", id.with("more")));
        self.own_menu |= popup::is_open(ui.ctx(), menu);
        if let Some(i) = popup::menu_button(ui, id.with("more"), more, icons::DOTS_THREE, mark("More"), &items) {
            picked = Some(i + 1);
        }
        self.own_menu |= popup::is_open(ui.ctx(), menu);
        // An instance's people: from its world's public list, read once for the account on show.
        if let Some((world, _)) = cited.instance() {
            self.ask_instances(ctl, snap, world);
        }
        // What it is: its picture, its name, a line of what is known of it.
        let pic = self.visual(ui, snap, cited, rect);
        let text_left = pic.right() + 12.0;
        let text_w = (text_right - 12.0 - text_left).max(40.0);
        let name = Txt::new(cited.name(), 13.5).weight(weight::SEMIBOLD).color(theme::fg());
        widgets::text_truncated(&p, pos2(text_left, rect.center().y - 9.0), Align2::LEFT_CENTER, &name, text_w);
        let (glyph, line) = self.line_of(snap, cited);
        let mut x = text_left;
        if let Some(glyph) = glyph {
            widgets::icon(&p, pos2(x + 6.0, rect.center().y + 10.0), glyph, 12.0, theme::fg_3());
            x += 18.0;
        }
        widgets::text_truncated(&p, pos2(x, rect.center().y + 10.0), Align2::LEFT_CENTER, &Txt::new(line, 11.5).color(theme::fg_3()), (text_w - (x - text_left)).max(20.0));
        if let Some(i) = picked {
            self.act(ui, ctl, snap, &acts[i]);
        }
    }

    /// The card's picture at its left; the rect it took.
    fn visual(&mut self, ui: &Ui, snap: &Snapshot, cited: &Cited, card: Rect) -> Rect {
        let p = ui.painter();
        match cited {
            Cited::User { id, name } => {
                let r = Rect::from_center_size(pos2(card.left() + 14.0 + 20.0, card.center().y), vec2(40.0, 40.0));
                match snap.launcher.friends.iter().find(|f| f.id == *id) {
                    Some(friend) => {
                        let picture = self.staged.get(id).cloned().or_else(|| self.picture_of_person(ui.ctx(), snap, &friend.look.icon, id));
                        person_picture(p, r, picture.as_ref(), None, friend, theme::ink_900());
                    }
                    None => widgets::avatar(p, r, None, name),
                }
                Rect::from_min_max(pos2(card.left(), r.top()), r.max)
            }
            _ => {
                let r = Rect::from_min_size(pos2(card.left() + 8.0, card.top() + 8.0), vec2(PIC_W, CARD_H - 16.0));
                let texture = self.picture_of(ui.ctx(), cited);
                match texture {
                    Some(t) => {
                        let uv = cover_uv(t.size_vec2(), r.size());
                        p.add(egui::Shape::Rect(egui::epaint::RectShape::filled(r, theme::radius(10.0), Color32::WHITE).with_texture(t.id(), uv)));
                    }
                    None => {
                        p.rect_filled(r, theme::radius(10.0), theme::white(0.06));
                        let glyph = match cited {
                            Cited::Capture { .. } | Cited::Project { .. } => icons::CUBE,
                            Cited::Video { .. } => icons::FILM_STRIP,
                            Cited::Avatar { .. } => icons::PERSON,
                            Cited::Picture { .. } => icons::IMAGE,
                            _ => icons::GLOBE_HEMISPHERE_WEST,
                        };
                        widgets::icon(p, r.center(), glyph, 20.0, theme::fg_4());
                    }
                }
                r
            }
        }
    }

    /// A world's (an instance's world's) picture from its page on the Map explorer, a capture's thumbnail: once loaded.
    fn picture_of(&mut self, ctx: &egui::Context, cited: &Cited) -> Option<egui::TextureHandle> {
        let id = match cited {
            Cited::Instance { .. } => cited.instance().map_or("", |(w, _)| w),
            _ => cited.key().1,
        };
        if let Some(t) = self.staged.get(id) {
            return Some(t.clone());
        }
        let picture = match cited {
            Cited::World { id, .. } => self.world_picture(ctx, id)?,
            Cited::Instance { .. } => self.world_picture(ctx, cited.instance()?.0)?,
            Cited::Capture { key, .. } => Picture::Session(PathBuf::from(key)),
            Cited::Avatar { id, picture: Some(url), .. } => Picture::Avatar { scope: self.scope.clone()?, avatar_id: id.clone(), url: url.clone() },
            Cited::Picture { path, .. } => {
                let path = PathBuf::from(path);
                // Its size names its thumbnail kept on this computer; read once.
                let size = *self.sizes.entry(path.clone()).or_insert_with(|| std::fs::metadata(&path).map_or(0, |m| m.len()));
                if size == 0 {
                    return None;
                }
                Picture::Shot { path, size, width: 240 }
            }
            _ => return None,
        };
        self.pictures(ctx).get(ctx, &picture)
    }

    fn world_picture(&mut self, ctx: &egui::Context, world_id: &str) -> Option<Picture> {
        let infos = self.infos.get_or_insert_with(|| crate::worlds::Infos::showing_old(ctx));
        match infos.get(world_id)? {
            Info::Listed(page) => {
                let url = page.world.thumbnail_url.clone().or_else(|| page.world.image_url.clone())?;
                Some(Picture::Remote { world_id: world_id.to_string(), url, large: false })
            }
            _ => None,
        }
    }

    fn picture_of_person(&mut self, ctx: &egui::Context, snap: &Snapshot, url: &str, user: &str) -> Option<egui::TextureHandle> {
        let scope = crate::controller::vrchat_data::Scope::of(snap);
        let live = url.starts_with("https://").then(|| Picture::Profile { scope: scope.clone(), url: url.to_string(), user: Some(user.to_string()) }).and_then(|picture| self.pictures(ctx).get(ctx, &picture));
        // Meanwhile, or when nothing can be had at that address: the person's picture kept here, as the friends list shows it.
        live.or_else(|| {
            if let Some(kept) = self.kept_faces.get(user) {
                return kept.clone();
            }
            let copy = match &snap.launcher.source {
                Source::Database { account, .. } => Some(account.as_str()),
                _ => None,
            };
            let kept = crate::worlds::profile_pictures::kept_of(scope.account(), copy, user).map(|image| ctx.load_texture(format!("kept-face:{user}"), image, egui::TextureOptions::LINEAR));
            self.kept_faces.insert(user.to_string(), kept.clone());
            kept
        })
    }

    /// The window is not seen: the cards' pictures go, and are read again where they are drawn next. Whether there were any.
    pub fn let_go_of_pictures(&mut self) -> bool {
        let kept = !std::mem::take(&mut self.kept_faces).is_empty();
        self.pictures.take().is_some() || kept
    }

    #[cfg(test)]
    pub(crate) fn has_pictures(&self) -> bool {
        self.pictures.is_some() || !self.kept_faces.is_empty()
    }

    #[cfg(test)]
    pub(crate) fn keep_face_for_test(&mut self, face: egui::TextureHandle) {
        self.kept_faces.insert(face.name(), Some(face));
    }

    fn pictures(&mut self, ctx: &egui::Context) -> &mut crate::worlds::Pictures {
        let backend = self.backend.clone();
        self.pictures.get_or_insert_with(|| crate::worlds::Pictures::with_backend(ctx, backend))
    }

    /// The line under the name: what the app knows of it now, else what the tool said then.
    fn line_of(&mut self, snap: &Snapshot, cited: &Cited) -> (Option<&'static str>, String) {
        match cited {
            Cited::World { id, author, people, .. } => {
                let author = author.clone().or_else(|| match self.infos.as_ref().and_then(|i| i.known(id)) {
                    Some(Info::Listed(page)) => page.world.author_name.clone(),
                    _ => None,
                });
                let mut parts = Vec::new();
                if let Some(a) = author {
                    parts.push(orbiters_i18n::tr!("by {author}", author = a));
                }
                if let Some(n) = people {
                    parts.push(orbiters_i18n::tr_n("{count} person in it when N4N0 looked", "{count} people in it when N4N0 looked", *n as u64));
                }
                if parts.is_empty() {
                    parts.push(tr("World").to_string());
                }
                (Some(icons::GLOBE_HEMISPHERE_WEST), parts.join(" · "))
            }
            Cited::Instance { location, .. } => {
                let instance = location.split_once(':').map_or("", |(_, i)| i);
                let (access, region) = orbiters_core::launcher_feed::access(instance);
                let kind = access_name(access);
                let mut line = match (kind.is_empty(), region.is_empty()) {
                    (false, false) => format!("{kind} · {}", region_tag(&region)),
                    (false, true) => kind.to_string(),
                    (true, false) => region_tag(&region),
                    (true, true) => tr("Instance").to_string(),
                };
                // How many are in it, when VRChat lists it among its world's public instances.
                let listed = cited.instance().and_then(|(w, i)| self.instances.get(w)?.list.as_ref()?.as_ref().ok()?.iter().find(|x| x.id == i).cloned());
                if let Some(x) = listed {
                    line.push_str(" · ");
                    line.push_str(&match x.capacity {
                        Some(c) => orbiters_i18n::tr!("{count} / {capacity} people", count = x.occupants, capacity = c),
                        None => orbiters_i18n::tr_n("{count} person", "{count} people", x.occupants as u64),
                    });
                }
                (Some(access_icon(access)), line)
            }
            Cited::User { id, .. } => match snap.launcher.friends.iter().find(|f| f.id == *id) {
                Some(f) if f.presence == Presence::Offline => (None, status_name(orbiters_core::launcher::Status::Offline).to_string()),
                Some(f) => match where_line(f) {
                    Some((glyph, place)) => (Some(glyph), format!("{} · {place}", status_name(f.status))),
                    None => (None, status_name(f.status).to_string()),
                },
                None => (Some(icons::USER), tr("VRChat friend").to_string()),
            },
            Cited::Capture { taken, .. } => {
                let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
                (Some(icons::CUBE), format!("{} · {}", tr("3D picture"), orbiters_ui::format::relative_time(*taken, now)))
            }
            Cited::Video { channel, .. } => (Some(icons::FILM_STRIP), channel.clone().unwrap_or_else(|| tr("Video").to_string())),
            Cited::Avatar { .. } => (Some(icons::PERSON), tr("Avatar").to_string()),
            Cited::Picture { taken, .. } => {
                let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
                (Some(icons::IMAGE), format!("{} · {}", tr("Picture"), orbiters_ui::format::relative_time(*taken, now)))
            }
            Cited::Project { unity, category, .. } => {
                // The kind the tool gave in English, as the Unity projects tab names it here.
                let kind = match category.as_str() {
                    "Avatars" => tr("Avatars"), // i18n: not shown (the tool's English key)
                    "Worlds" => tr("Worlds"), // i18n: not shown (the tool's English key)
                    "VRChat" => "VRChat",
                    _ => "Unity",
                };
                let line = if unity.is_empty() { kind.to_string() } else { format!("Unity {unity} · {kind}") }; // i18n: not shown (a product's name and version)
                (Some(icons::CUBE), line)
            }
        }
    }

    /// Does what was pressed on a card: the person's own press, by the path the app has for it.
    fn act(&mut self, ui: &Ui, ctl: &Ctl, snap: &Snapshot, act: &Act) {
        if act.blocked.is_some() {
            return;
        }
        match &act.does {
            Does::Hand(handoff) => {
                self.handoff = Some(handoff.clone());
                if !matches!(handoff, Handoff::Told(_)) {
                    self.close(ui.ctx());
                }
            }
            Does::Profile(id) => {
                // Bound to the VRChat account on show, as Home's rows send it (`launcher::State::act`); VRCX's / VRCNext's
                // copy's is no account's, as its rows send it.
                let action = match account(snap) {
                    Some(me) => Action::As { account: me, action: Box::new(Action::OpenProfile { id: id.clone() }) },
                    None => Action::OpenProfile { id: id.clone() },
                };
                if ctl.launcher(action) {
                    self.handoff = Some(Handoff::Profile);
                    self.close(ui.ctx());
                }
            }
            Does::Copy(text) => {
                // The same clipboard as the Videos page's and the menus' copies.
                ctl.n4n0(N4n0Command::CopyText { text: text.clone() });
                self.handoff = Some(Handoff::Told(tr("Copied").to_string()));
                self.focus = true;
            }
            Does::Browse(url) => {
                // (Tests note the address instead of opening a browser.)
                #[cfg(test)]
                BROWSED.with(|b| b.borrow_mut().push(url.clone()));
                #[cfg(not(test))]
                if let Err(e) = crate::controller::open_url(url) {
                    self.handoff = Some(Handoff::Told(e.to_string()));
                }
            }
            Does::Instances(world) => {
                let open = self.expanded.as_ref().is_some_and(|(_, w)| w == world);
                self.expanded = if open { None } else { Some((self.drawing_line, world.clone())) };
                if !open {
                    self.ask_instances(ctl, snap, world);
                }
            }
            Does::RequestInvite(id) => {
                // Sent only on this press, bound to the VRChat account on show, as Home's rows send it.
                let Some(me) = account(snap) else { return };
                if ctl.launcher(Action::As { account: me, action: Box::new(Action::RequestInvite { to: id.clone() }) }) {
                    self.requested.insert(id.clone());
                    self.handoff = Some(Handoff::Told(tr("Invite requested").to_string()));
                    self.focus = true;
                }
            }
            Does::Wear(id) => {
                // Bound to the VRChat account on show, as Home's presses are.
                let Some(me) = account(snap) else { return };
                ctl.wear_avatar(me, id.clone());
                self.handoff = Some(Handoff::Told(tr("Changing your avatar…").to_string()));
            }
            Does::Reveal(dir) => {
                if let Err(e) = crate::pages::editor::files::reveal(dir) {
                    self.handoff = Some(Handoff::Told(e.to_string()));
                }
            }
        }
    }
}

#[cfg(test)]
mod request_invite_tests {
    use super::*;
    use orbiters_core::launcher::{Friend, Whereabouts};

    /// Batch 1130 K: a friend in the game in a private instance (only an invite gets anyone in) has Request invite first on
    /// their card, sent only by its press; said why not when nobody is signed in to VRChat or it was just asked; a friend
    /// in a world others can see keeps Profile first.
    #[test]
    fn a_friend_in_a_private_instance_has_request_invite_on_their_card() {
        let mut snap = Snapshot::new(Default::default());
        snap.launcher.source = Source::SignedIn { user_id: "usr_me".into(), name: String::new() };
        let kira = |whereabouts| Friend { id: "usr_kira".into(), name: "Kira".into(), presence: Presence::InGame, whereabouts, ..Default::default() };
        snap.launcher.friends = vec![kira(Whereabouts::Private)].into();
        let cited = Cited::User { id: "usr_kira".into(), name: "Kira".into() };
        let none = std::collections::HashSet::new();
        let first = &acts(&cited, &snap, &none)[0];
        assert!(matches!(&first.does, Does::RequestInvite(id) if id == "usr_kira") && first.blocked.is_none());
        assert_eq!(first.label, tr("Request invite"));
        let asked: std::collections::HashSet<String> = ["usr_kira".to_string()].into();
        assert!(acts(&cited, &snap, &asked)[0].blocked.is_some(), "asked a moment ago");
        let mut out = snap.clone();
        out.launcher.source = Source::Nothing;
        assert!(acts(&cited, &out, &none)[0].blocked.is_some(), "no VRChat sign-in");
        snap.launcher.friends = vec![kira(Whereabouts::Traveling)].into();
        assert!(matches!(&acts(&cited, &snap, &none)[0].does, Does::Profile(_)), "not in a private instance: Profile first");
    }

    /// Owner feedback on 0.3.13-dev.12: connected through VRCX / VRCNext (no VRChat session), a friend's card was a greyed
    /// Profile and no Join. Now: Join where VRChat's link takes the account in, Profile from the copy for its friends, the
    /// website for anyone else, the world's and avatar's pages instead of greyed Instances and Wear; nothing blocked
    /// but what truly cannot be (an invite request), with its reason.
    #[test]
    fn without_a_session_no_card_has_a_dead_button() {
        let mut snap = Snapshot::new(Default::default());
        snap.launcher.source = Source::Database { app: orbiters_core::launcher::DatabaseApp::Vrcx, read_at: 0, following: true, account: "usr_me".into() };
        let place = orbiters_core::launcher_feed::place("wrld_00000000-0000-4000-8000-0000000000aa:5~hidden(usr_x)~region(eu)", "Sky").unwrap();
        let invite_only = orbiters_core::launcher_feed::place("wrld_00000000-0000-4000-8000-0000000000aa:6~private(usr_x)~region(eu)", "Sky").unwrap();
        let at = |id: &str, w| Friend { id: id.into(), name: id.into(), presence: Presence::InGame, whereabouts: w, ..Default::default() };
        snap.launcher.friends = vec![at("usr_kira", Whereabouts::World(place)), at("usr_moth", Whereabouts::World(invite_only)), at("usr_juni", Whereabouts::Private)].into();
        let none = std::collections::HashSet::new();
        let user = |id: &str| acts(&Cited::User { id: id.into(), name: id.into() }, &snap, &none);
        let kira = user("usr_kira");
        assert_eq!(kira[0].label, tr("Join"));
        assert!(matches!(&kira[0].does, Does::Hand(Handoff::Place { new: false, .. })) && kira[0].blocked.is_none());
        assert!(kira.iter().any(|a| matches!(&a.does, Does::Profile(id) if id == "usr_kira") && a.blocked.is_none()), "the copy's own profile");
        let moth = user("usr_moth");
        assert!(!moth.iter().any(|a| a.label == tr("Join")), "an invite-only instance: no Join");
        let juni = user("usr_juni");
        assert!(matches!(&juni[0].does, Does::RequestInvite(_)) && juni[0].blocked.is_some(), "an invite request is the one thing that cannot be, said why");
        let stranger = user("usr_stranger");
        assert!(stranger.iter().any(|a| matches!(&a.does, Does::Browse(u) if u == "https://vrchat.com/home/user/usr_stranger") && a.label == tr("Profile")));
        let world = acts(&Cited::World { id: "wrld_x".into(), name: "X".into(), author: None, people: None }, &snap, &none);
        assert!(world.iter().any(|a| matches!(&a.does, Does::Browse(u) if u == "https://vrchat.com/home/world/wrld_x")));
        let avatar = acts(&Cited::Avatar { id: "avtr_x".into(), name: "X".into(), picture: None, from: None }, &snap, &none);
        assert!(matches!(&avatar[0].does, Does::Browse(u) if u == "https://vrchat.com/home/avatar/avtr_x"));
        // (Open in History stays greyed for a world never visited here: its own reason, not the session.)
        for a in kira.iter().chain(&avatar).chain(&stranger).chain(world.iter().filter(|a| a.label != tr("Open in History"))) {
            assert!(a.blocked.is_none(), "{} is not dead", a.label);
        }
    }
}
