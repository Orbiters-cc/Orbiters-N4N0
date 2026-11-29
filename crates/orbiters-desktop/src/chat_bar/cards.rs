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
}

/// What a card offers: its main action first, then its menu's.
fn acts(cited: &Cited, snap: &Snapshot) -> Vec<Act> {
    let copy = |label: &'static str, text: String| Act { label, glyph: icons::COPY, does: Does::Copy(text), blocked: None };
    match cited {
        Cited::World { id, name, .. } => vec![
            Act {
                label: tr("Go there"),
                glyph: icons::PLAY,
                does: Does::Hand(Handoff::Place { world_id: id.clone(), instance: String::new(), name: name.clone(), new: true }),
                blocked: place_blocked(snap),
            },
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
        Cited::User { id, .. } => vec![
            Act {
                label: tr("Profile"),
                glyph: icons::USER,
                does: Does::Profile(id.clone()),
                blocked: account(snap).is_none().then(|| tr("Sign in to VRChat in Settings to see profiles here.")),
            },
            copy(tr("Copy link"), format!("https://vrchat.com/home/user/{id}")),
            copy(tr("Copy user ID"), id.clone()),
        ],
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
        for (i, cited) in refs.iter().enumerate() {
            ui.allocate_exact_size(vec2(width, GAP), Sense::hover());
            let (rect, _) = ui.allocate_exact_size(vec2(width, CARD_H), Sense::hover());
            self.card(ui, ctl, snap, cited, rect, (line, i));
        }
    }

    fn card(&mut self, ui: &mut Ui, ctl: &Ctl, snap: &Snapshot, cited: &Cited, rect: Rect, key: (u64, usize)) {
        let id = Id::unique(("chat-card", key));
        let resp = ui.interact(rect, id, Sense::hover());
        let hover = anim::toggle(ui.ctx(), id.with("hover"), resp.hovered(), anim::Spring::SNAPPY);
        let p = ui.painter().clone();
        widgets::frame(&p, rect, RADIUS, theme::mix(theme::white(0.04), theme::white(0.07), hover));
        let acts = acts(cited, snap);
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
        // What it is: its picture, its name, a line of what is known of it.
        let pic = self.visual(ui, snap, cited, rect);
        let text_left = pic.right() + 12.0;
        let text_w = (main_rect.left() - 12.0 - text_left).max(40.0);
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
                            Cited::Capture { .. } => icons::CUBE,
                            Cited::Video { .. } => icons::FILM_STRIP,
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
            _ => return None,
        };
        self.pictures(ctx).get(ctx, &picture)
    }

    fn world_picture(&mut self, ctx: &egui::Context, world_id: &str) -> Option<Picture> {
        let infos = self.infos.get_or_insert_with(|| crate::worlds::Infos::new(ctx));
        match infos.get(world_id)? {
            Info::Listed(page) => {
                let url = page.world.thumbnail_url.clone().or_else(|| page.world.image_url.clone())?;
                Some(Picture::Remote { world_id: world_id.to_string(), url, large: false })
            }
            _ => None,
        }
    }

    fn picture_of_person(&mut self, ctx: &egui::Context, snap: &Snapshot, url: &str, user: &str) -> Option<egui::TextureHandle> {
        if !url.starts_with("https://") {
            return None;
        }
        let scope = crate::controller::vrchat_data::Scope::of(snap);
        let picture = Picture::Profile { scope, url: url.to_string(), user: Some(user.to_string()) };
        self.pictures(ctx).get(ctx, &picture)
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
                let line = match (kind.is_empty(), region.is_empty()) {
                    (false, false) => format!("{kind} · {}", region_tag(&region)),
                    (false, true) => kind.to_string(),
                    (true, false) => region_tag(&region),
                    (true, true) => tr("Instance").to_string(),
                };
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
                // Bound to the VRChat account on show, as Home's rows send it (`launcher::State::act`).
                let Some(me) = account(snap) else { return };
                if ctl.launcher(Action::As { account: me, action: Box::new(Action::OpenProfile { id: id.clone() }) }) {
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
                if let Err(e) = crate::controller::open_url(url) {
                    self.handoff = Some(Handoff::Told(e.to_string()));
                }
            }
            Does::Reveal(dir) => {
                if let Err(e) = crate::pages::editor::files::reveal(dir) {
                    self.handoff = Some(Handoff::Told(e.to_string()));
                }
            }
        }
    }
}
