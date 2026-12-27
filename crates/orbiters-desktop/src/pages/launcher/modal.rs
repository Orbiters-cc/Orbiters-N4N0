//! A person's profile over the page: at the left the card that says who they are ([`super::person_card`]), at the right
//! what there is to do with them and to read about them, the one part that scrolls (batch 1239). It grows out of the row
//! that was pressed, its sections come in one after the other; Escape, a press outside or × close it, back into the row.
//! In a narrow window the card is the first of one column, which scrolls as a whole under its head.

use super::person_card::{self, Who};
use super::row::{boop_button, burst, emoji_icon, reach_pill};
use super::states::{self, Reach};
use super::{access_icon, access_name, cover_uv, region_tag, Cx, State};
use egui::{pos2, vec2, Align2, Color32, CursorIcon, Id, Key, LayerId, Order, Pos2, Rect, Sense, Ui, UiBuilder};
use orbiters_core::launcher::{Action, Friend, Platform, Presence, Profile, Whereabouts};
use orbiters_i18n::{tr, tr_ctx};
use orbiters_ui::anim::{self, Spring};
use orbiters_ui::icons;
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::{glass, paint, widgets};

/// The panel at its largest in a window of an ordinary height ([`size`]).
const SIZE: egui::Vec2 = vec2(1160.0, 840.0);
/// Of a higher window's height.
const TALL: f32 = 0.85;
/// For someone met, of whom little is known.
const MET_SIZE: egui::Vec2 = vec2(860.0, 560.0);
/// The panel's corner radius.
const RADIUS: f32 = 24.0;
/// Narrower than this, one column.
const TWO_COLUMNS: f32 = 740.0;
/// The panel's margins, and the gap between the card and what is beside it.
const GAP: f32 = 12.0;
const SIDE: f32 = 20.0;
/// The row at the top of the right side: Message, Boop, ×.
const HEAD_H: f32 = 44.0;
const PLACE_H: f32 = 104.0;

fn layer() -> LayerId {
    LayerId::new(Order::Foreground, Id::unique("launcher-profile"))
}

/// Whether the modal is up (rows under it do not light up).
pub(super) fn covers(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp::<bool>(Id::unique("launcher-profile-up")).unwrap_or(false))
}

/// The profile shown: the contract's, once it is this person's; their row's meanwhile.
fn profile(state: &State, id: &str) -> Option<Profile> {
    let read = state.data.profile.as_ref().filter(|p| p.friend.id == id);
    if let Some(name) = state.modal.as_ref().filter(|m| m.id == id).and_then(|m| m.met_name.as_ref()) {
        return Some(read.map(Profile::without_groups).unwrap_or_else(|| Profile { friend: Friend { id: id.into(), name: name.clone(), ..Default::default() }, stranger: !state.data.is_friend(id), ..Default::default() }));
    }
    match read {
        Some(p) => {
            let mut p = p.without_groups();
            // Where they are as the list says it now: the profile was read when the window opened, and Join and Select
            // must not name an instance they have left since (REQUEST23).
            if let Some(now) = state.data.friend(id) {
                p.friend.presence = now.presence;
                p.friend.whereabouts = now.whereabouts.clone();
            }
            Some(p)
        }
        // The account's own (its row at the top of the column) until its profile comes, as a friend's.
        _ => state.data.friend(id).or_else(|| state.data.me.as_ref().filter(|m| m.id == id)).map(|f| Profile { friend: f.clone(), loading: true, ..Default::default() }),
    }
}

/// Whether the profile shown is the account's own: no boop, invite or note of its own; its status and VRChat instead.
fn own(state: &State, friend: &Friend) -> bool {
    state.data.me.as_ref().is_some_and(|m| m.id == friend.id)
}

/// The panel's size in `room`: it grows higher with the window, as what is read in it goes on, and no wider.
fn size(little_known: bool, room: egui::Vec2) -> egui::Vec2 {
    let most = if little_known { MET_SIZE } else { vec2(SIZE.x, SIZE.y.max(room.y * TALL)) };
    most.min(room - vec2(40.0, 32.0))
}

/// Whether the profile modal shows the friend presence heatmap section:
/// ONLY for someone in the signed-in account's friends list (never the owner's own profile, never a non-friend).
pub(super) fn shows_heatmap(state: &State, friend: &Friend) -> bool {
    !own(state, friend) && state.data.is_friend(&friend.id)
}

pub(super) fn show(ui: &mut Ui, cx: &mut Cx, state: &mut State, page: Rect, clock: f64) {
    let ctx = ui.ctx().clone();
    let Some(modal) = state.modal.as_ref() else {
        ctx.data_mut(|d| d.insert_temp(Id::unique("launcher-profile-up"), false));
        // (What the window is drawn with is there before the first one opens.)
        if let Some(gpu) = cx.gpu {
            glass::ahead(&gpu.textures);
        }
        return;
    };
    let (id, from, opened, closing) = (modal.id.clone(), modal.from, modal.opened, modal.closing);
    super::person_groups::ask_more(cx, state, &id, clock);
    // (Enter and Escape of the question about a group are its own.)
    let asking = closing.is_none() && super::person_groups::keys(&ctx, cx, state, clock);
    let Some(modal) = state.modal.as_ref() else { return };
    let Some(profile) = profile(state, &id) else {
        state.modal = None;
        return;
    };
    let key = Id::unique(("launcher-profile-t", opened.to_bits()));
    let t = anim::spring_from(&ctx, key, [0.0], [if closing.is_some() { 0.0 } else { 1.0 }], Spring::EXPAND)[0];
    if closing.is_some() && t < 0.03 {
        state.modal = None;
        ctx.data_mut(|d| d.insert_temp(Id::unique("launcher-profile-up"), false));
        return;
    }
    ctx.data_mut(|d| d.insert_temp(Id::unique("launcher-profile-up"), closing.is_none()));
    // Over the whole window, its sides too, under the title bar.
    let screen = ctx.content_rect();
    let area = Rect::from_min_max(pos2(screen.left(), page.top() + cx.top), screen.max);
    let met = modal.met_name.is_some();
    let target = Rect::from_center_size(area.center(), size(met && !reads_people(state), area.size()));
    // From the row to the middle: the rect follows the spring, the content comes once it has room.
    let k = t.clamp(0.0, 1.2);
    let rect = Rect::from_min_max(from.min.lerp(target.min, k), from.max.lerp(target.max, k));
    let content = ((t - 0.35) / 0.65).clamp(0.0, 1.0);

    // The whole window dims (the sidebar too): one thing at a time.
    orbiters_ui::front::layer(&ctx, layer(), closing.is_none());
    let mut over = ui.new_child(UiBuilder::new().max_rect(screen).layer_id(layer()));
    over.set_clip_rect(screen);
    let scrim = over.interact(screen, Id::unique("launcher-profile-scrim"), Sense::click());
    let panel_resp = over.interact(rect, Id::unique("launcher-profile-panel"), Sense::click());
    let pane = glass::panel(over.painter(), Id::unique("launcher-profile-glass"), screen, rect, RADIUS, t);
    if let Some(modal) = state.modal.as_mut() {
        modal.pane = pane.clone();
    }

    let mut close = false;
    if closing.is_none() {
        let pointer = ctx.input(|i| i.pointer.interact_pos());
        if scrim.clicked() && pointer.is_some_and(|p| !rect.contains(p)) {
            close = true;
        }
        // (Escape is first of what was opened from it: a menu, the boop emojis, an alert, an automatic answer.)
        let above = asking || orbiters_ui::popup::any_open(&ctx) || crate::pages::boop_picker::is_open(&ctx) || crate::pages::friend_alerts::is_open(&ctx) || crate::pages::auto_accept::is_open(&ctx);
        if !state.mine.writing_bio() && !above && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape)) {
            close = true;
        }
    }
    let _ = panel_resp;
    if content > 0.0 {
        // Laid out in the final rect, moved with the panel's centre and clipped by it.
        let shift = rect.center() - target.center();
        let f = target.translate(shift);
        let mut inner = over.new_child(UiBuilder::new().max_rect(f).id_salt(("launcher-profile", &id)));
        inner.set_clip_rect(rect.shrink(1.0));
        inner.multiply_opacity(content);
        // (The words' colours are those that pass on what the window is made of.)
        if theme::in_tokens(&pane.tokens(), || body(&mut inner, cx, state, f, &profile, &pane, opened, clock)) {
            close = true;
        }
        pane.outline(over.painter(), rect, theme::squircle(RADIUS));
    }
    super::person_groups::dialogs(&ctx, cx, state, clock);
    // (Closed already by what was pressed in it: Message, Select, a world's page.)
    if close && state.modal.as_ref().is_some_and(|m| m.closing.is_none()) {
        if let Some(m) = state.modal.as_mut() {
            m.closing = Some(clock);
        }
        if met && !reads_people(state) {
            return;
        }
        state.act(cx, clock, Action::CloseProfile);
        if met {
            return;
        }
        cx.ctl.social(crate::controller::social::Command::ClosePresence {
            surface: crate::ipc::PresenceSurface::Desktop,
        });
    }
}

/// Whether the list on show is a VRChat session's, which reads what VRChat says of anyone ([`Action::OpenPerson`]).
pub(super) fn reads_people(state: &State) -> bool {
    matches!(&state.data.source, orbiters_core::launcher::Source::SignedIn { user_id, .. } if !user_id.is_empty())
}

/// Closes the window for another page (their conversation, their world's, Home, a group's).
fn leave(cx: &mut Cx, state: &mut State, clock: f64) {
    if let Some(m) = state.modal.as_mut() {
        m.closing = Some(clock);
    }
    state.act(cx, clock, Action::CloseProfile);
}

/// The sections come in one after the other, rising a little.
pub(super) struct Entrance {
    opened: f64,
    since: f32,
    n: usize,
}

impl Entrance {
    /// Draws the next one in `rect`.
    fn at(&mut self, ui: &mut Ui, rect: Rect, f: &mut dyn FnMut(&mut Ui, Rect)) {
        let ctx = ui.ctx().clone();
        let delay = 0.12 + self.n as f32 * 0.05;
        self.n += 1;
        let k = anim::spring_from(&ctx, Id::unique(("launcher-profile-section", self.opened.to_bits(), self.n)), [0.0], [if self.since > delay { 1.0 } else { 0.0 }], Spring::SOFT)[0];
        if self.since <= delay {
            super::super::frame_in(&ctx, (delay - self.since) as f64);
        }
        let r = rect.translate(vec2(0.0, 12.0 * (1.0 - k)));
        let mut c = ui.new_child(UiBuilder::new().max_rect(r).id_salt(("launcher-profile-part", self.n)));
        c.multiply_opacity(k.clamp(0.0, 1.0));
        f(&mut c, r);
    }

    /// The same, `height` high, under what is there already.
    pub(super) fn section(&mut self, ui: &mut Ui, height: f32, f: &mut dyn FnMut(&mut Ui, Rect)) {
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
        self.at(ui, rect, f);
    }
}

/// The modal's content in `f`; returns whether × was pressed.
#[allow(clippy::too_many_arguments)]
fn body(ui: &mut Ui, cx: &mut Cx, state: &mut State, f: Rect, profile: &Profile, pane: &glass::Pane, opened: f64, clock: f64) -> bool {
    let friend = &profile.friend;
    let who = if own(state, friend) {
        Who::Own
    } else if state.modal.as_ref().is_some_and(|m| m.met_name.is_some()) {
        if reads_people(state) { Who::Known } else { Who::Met }
    } else {
        Who::Friend
    };
    let mut entrance = Entrance { opened, since: (clock - opened) as f32, n: 0 };
    let two = f.width() >= TWO_COLUMNS;
    let side = if two {
        let card = Rect::from_min_max(f.min + vec2(GAP, GAP), pos2(f.left() + GAP + (f.width() * 0.3).clamp(272.0, 324.0), f.bottom() - GAP));
        entrance.at(ui, card, &mut |ui, r| person_card::show(ui, cx, state, r, profile, who, opened));
        Rect::from_min_max(pos2(card.right(), f.top()), f.max)
    } else {
        f
    };

    // What there is to do with them, always in reach: it stays while the rest scrolls.
    let head = Rect::from_min_max(pos2(side.left() + SIDE, side.top() + GAP), pos2(side.right() - SIDE, side.top() + GAP + HEAD_H));
    let x_rect = Rect::from_center_size(pos2(head.right() - 13.0, head.center().y), vec2(34.0, 34.0));
    let closed = widgets::activated(&widgets::IconButton::new(icons::X, orbiters_i18n::mark("Close")).size(34.0, 16.0).backdrop(theme::white(0.06)).id_salt("launcher-profile-close").show_at(ui, x_rect));
    let doing = Rect::from_min_max(head.min, pos2(x_rect.left() - 12.0, head.bottom()));
    match who {
        Who::Own => entrance.at(ui, doing, &mut |ui, r| own_row(ui, state, r, clock)),
        Who::Friend => entrance.at(ui, doing, &mut |ui, r| {
            let message = widgets::Button::new(tr_ctx("Orbiters message, short", "Message")).icon(icons::CHAT_TEARDROP_TEXT).variant(widgets::Variant::Secondary).size(widgets::Size::Md).id_salt("launcher-profile-message");
            let w = message.desired_width(ui);
            if message.show_at(ui, Rect::from_min_size(pos2(r.left(), r.center().y - 20.0), vec2(w, 40.0))).clicked() {
                cx.go = Some(super::super::Go::Conversation(friend.id.clone()));
                leave(cx, state, clock);
            }
            boop_row(ui, cx, state, Rect::from_min_max(pos2(r.left() + w + 14.0, r.top()), r.max), friend, clock);
        }),
        // Little is known of them: what there is starts beside the ×.
        Who::Met | Who::Known => entrance.at(ui, doing, &mut |ui, r| {
            widgets::text_truncated(ui.painter(), pos2(r.left(), r.center().y), Align2::LEFT_CENTER, &Txt::new(orbiters_ui::retro::caps(tr("Instances together")), 15.0).weight(weight::SEMIBOLD), r.width());
        }),
    }
    let mut top = head.bottom() + if who.stranger() { 0.0 } else { 10.0 };
    if two && who == Who::Friend {
        let place = Rect::from_min_size(pos2(head.left(), top), vec2(head.width(), PLACE_H));
        entrance.at(ui, place, &mut |ui, r| place_card(ui, cx, state, r, friend, clock));
        top = place.bottom() + 8.0;
    }

    let body = Rect::from_min_max(pos2(side.left(), top), side.max);
    let mut child = ui.new_child(UiBuilder::new().max_rect(body).id_salt("launcher-profile-body"));
    child.set_clip_rect(body.intersect(ui.clip_rect()));
    // Its bar stops above the panel's rounded corner (b1216/shell [8]).
    let bar = Rect::from_min_max(body.min, pos2(body.right(), body.bottom() - RADIUS));
    let scrolled = egui::ScrollArea::vertical().id_salt(("launcher-profile-scroll", &friend.id)).auto_shrink([false, false]).scroll_bar_rect(bar).show(&mut child, |ui| {
        egui::Frame::NONE.inner_margin(egui::Margin { left: SIDE as i8, right: SIDE as i8, top: 6, bottom: 28 }).show(ui, |ui| {
            ui.spacing_mut().item_spacing = vec2(0.0, 16.0);
            if !two {
                let h = person_card::height(ui, state, profile, who, ui.available_width());
                entrance.section(ui, h, &mut |ui, r| person_card::show(ui, cx, state, r, profile, who, opened));
                if who == Who::Friend {
                    entrance.section(ui, PLACE_H, &mut |ui, r| place_card(ui, cx, state, r, friend, clock));
                }
            }
            sections(ui, cx, state, profile, who, &mut entrance, clock);
        });
    });

    // What scrolls fades out at both ends instead of being cut: under what stays above it, and at the panel's foot in the
    // panel's own shape (owner, 2026-12-04: "the corners are still glitched": a rectangle here put square corners over the
    // panel's rounded ones). The band is cut from the panel's outline (b1216/shell [8]), and made of what the panel is.
    let p = ui.painter();
    let up = Rect::from_min_size(body.min, vec2(body.width() - 14.0, 12.0));
    let shown = (scrolled.state.clamped_offset().y / 12.0).clamp(0.0, 1.0);
    pane.fade(p, up, up.bottom(), up.top(), shown, &[up.left_top(), up.right_top(), up.right_bottom(), up.left_bottom()]);
    let left = if two { 0.0 } else { RADIUS };
    let outline = Rect::from_min_max(pos2(side.left(), f.top()), f.max);
    let fade = Rect::from_min_max(pos2(side.left(), body.bottom() - 28.0), f.max);
    pane.fade(p, fade, fade.top(), fade.top() + 27.0, 1.0, &paint::squircle_band_points(outline, [0.0, RADIUS, RADIUS, left].map(theme::squircle), fade.top(), fade.bottom()));
    closed
}

/// What there is to read about them, in the one part that scrolls.
#[allow(clippy::too_many_arguments)]
fn sections(ui: &mut Ui, cx: &mut Cx, state: &mut State, profile: &Profile, who: Who, entrance: &mut Entrance, clock: f64) {
    let friend = &profile.friend;
    if who == Who::Friend && cx.snap.social.play_intents.is_eligible(&friend.id) {
        entrance.section(ui, 40.0, &mut |ui, r| play_intent_row(ui, cx, state, r, friend, clock));
    }
    // (Of someone who is no friend, the instances shared come first, under the head's words: they are on this computer.)
    if who.stranger() {
        together(ui, cx, state, friend, who, entrance);
    }
    if profile.loading {
        entrance.section(ui, 58.0, &mut shimmer);
    }
    if who == Who::Own {
        // Owner, 2026-12-04: "make it so I can also change my bio from my own profile page modal".
        let h = super::mine::own_bio_height(ui, state, ui.available_width(), &profile.bio);
        entrance.section(ui, h, &mut |ui, r| super::mine::own_bio(ui, cx, state, r, &profile.bio, clock));
    } else if !profile.bio.trim().is_empty() {
        let txt = Txt::new(profile.bio.trim(), 13.5).color(theme::fg_2()).line_height(20.0);
        let galley = ui.painter().layout_job(txt.job(ui.available_width()));
        entrance.section(ui, galley.size().y + 22.0, &mut |ui, r| {
            widgets::text(ui.painter(), r.left_top() + vec2(0.0, 6.0), Align2::LEFT_CENTER, &Txt::caps(tr("Bio")));
            ui.painter().galley(r.left_top() + vec2(0.0, 18.0), galley.clone(), theme::fg_2());
        });
    }
    if !profile.links.is_empty() {
        entrance.section(ui, 34.0, &mut |ui, r| links(ui, r, &profile.links));
    }
    let facts = facts(state, profile);
    if !facts.is_empty() {
        let rows = facts.len().div_ceil(fact_columns(ui.available_width(), facts.len()));
        entrance.section(ui, rows as f32 * 50.0 - 6.0, &mut |ui, r| fact_grid(ui, r, &facts));
    }
    if who == Who::Friend {
        together(ui, cx, state, friend, who, entrance);
    }
    // Presence activity heatmap + common presence (batch 1211): friends only (never non-friends or self).
    if shows_heatmap(state, friend) {
        heatmap(ui, cx, state, friend, entrance);
    }
    super::person_groups::section(ui, cx, state, &friend.id, who, entrance, clock);
    if matches!(cx.go, Some(super::super::Go::Group { .. })) {
        leave(cx, state, clock);
    }
}

/// The instances shared with them (b1217 [D1]), friend or not.
fn together(ui: &mut Ui, cx: &mut Cx, state: &mut State, friend: &Friend, who: Who, entrance: &mut Entrance) {
    let (ctx, opened) = (ui.ctx().clone(), entrance.opened);
    let shown = state.shared_visits(&ctx);
    let titled = !who.stranger();
    let h = super::together::height(&ctx, &shown, &friend.id, opened, titled);
    entrance.section(ui, h, &mut |ui, r| super::together::show(ui, cx, state, r, &shown, &friend.id, opened, titled));
}

fn heatmap(ui: &mut Ui, cx: &mut Cx, state: &mut State, friend: &Friend, entrance: &mut Entrance) {
    let selected_period = state.modal.as_ref().map_or_else(Default::default, |m| m.heatmap_period);
    if state.stand_in_heatmap.is_none() {
        let want = (friend.id.clone(), selected_period);
        if state.modal.as_ref().is_some_and(|m| m.heatmap_asked.as_ref() != Some(&want)) {
            if let Some(m) = state.modal.as_mut() {
                m.heatmap_asked = Some(want);
                m.heatmap_asked_at = Some(std::time::Instant::now());
            }
            cx.ctl.social(crate::controller::social::Command::Presence {
                surface: crate::ipc::PresenceSurface::Desktop,
                person: friend.id.clone(),
                period: selected_period,
            });
        }
    }
    // Another period of the same friend stays on show for the few milliseconds the new one takes (never a loading frame
    // between two grids).
    let hm = state
        .stand_in_heatmap
        .as_ref()
        .or_else(|| cx.snap.social.heatmap(crate::ipc::PresenceSurface::Desktop))
        .filter(|h| h.person == friend.id && (h.period == selected_period || !h.loading))
        .cloned();
    if let Some(h) = hm.as_ref().filter(|h| h.period == selected_period && !h.loading) {
        if let Some(at) = state.modal.as_mut().and_then(|m| m.heatmap_asked_at.take()) {
            orbiters_core::log_info!(
                "presence: the window had the {period:?} heatmap {ms:.1} ms after asking ({n} sessions)", // i18n: not shown (the log)
                period = h.period,
                ms = at.elapsed().as_secs_f64() * 1000.0,
                n = h.session_count,
            );
        }
    }
    let hm_h = crate::presence_heatmap_ui::modal_card_height(hm.as_ref(), ui.available_width());
    let now_unix = state.now();
    let mut picked_period = None;
    entrance.section(ui, hm_h, &mut |ui, r| {
        if let Some(p) = crate::presence_heatmap_ui::show_modal_card(ui, r, hm.as_ref(), selected_period, now_unix) {
            picked_period = Some(p);
        }
    });
    if let Some(p) = picked_period {
        if let Some(m) = state.modal.as_mut() {
            m.heatmap_period = p;
            m.heatmap_asked = None;
        }
        if let Some(s) = state.stand_in_heatmap.as_mut() {
            *s = orbiters_core::presence_history::sample_heatmap(&friend.id, p, now_unix);
        }
    }
}

pub(super) fn platform(platform: Platform) -> Option<(&'static str, &'static str)> {
    match platform {
        Platform::Pc => Some((icons::DESKTOP, tr_ctx("platform", "PC"))),
        Platform::Android => Some((icons::VIRTUAL_REALITY, tr_ctx("platform", "Quest / Android"))),
        Platform::Ios => Some((icons::DEVICE_MOBILE, tr_ctx("platform", "iPhone / iPad"))),
        Platform::Web => Some((icons::GLOBE_HEMISPHERE_WEST, tr_ctx("platform", "Website"))),
        Platform::Unknown => None,
    }
}

/// Where they are, with the world's picture, and Request invite beside it.
fn place_card(ui: &mut Ui, cx: &mut Cx, state: &mut State, r: Rect, friend: &Friend, clock: f64) {
    let p = ui.painter().clone();
    widgets::frame(&p, r, 16.0, theme::surface_soft());
    let pic = Rect::from_min_size(r.min + vec2(12.0, 12.0), vec2((r.height() - 24.0) * 16.0 / 9.0, r.height() - 24.0));
    let (title, sub, world_pic, glyph) = match &friend.whereabouts {
        Whereabouts::World(place) => {
            let mut sub = access_name(place.access).to_string();
            if !place.region.is_empty() {
                sub = format!("{sub} · {}", region_tag(&place.region));
            }
            if let Some(n) = state.people_at(cx.snap, place) {
                sub = format!("{sub} · {}", orbiters_i18n::tr_n("{count} person", "{count} people", n as u64));
            }
            let name = if place.world_name.is_empty() { tr("A world").to_string() } else { place.world_name.clone() };
            (name, sub, state.picture(&place.world_picture), access_icon(place.access))
        }
        Whereabouts::Private => (tr("In a private instance").to_string(), tr("Ask them for an invite to join").to_string(), None, icons::LOCK_SIMPLE),
        Whereabouts::Traveling => (tr("Traveling…").to_string(), tr("Between two worlds").to_string(), None, icons::PAPER_PLANE_TILT),
        Whereabouts::Website => (tr("On the website").to_string(), tr("Not in the game right now").to_string(), None, icons::GLOBE_HEMISPHERE_WEST),
        // In the game, where is not known: never said to be offline.
        Whereabouts::Unknown if friend.presence == Presence::InGame => (tr_ctx("friends section", "In game").to_string(), String::new(), None, icons::GAME_CONTROLLER),
        Whereabouts::Offline | Whereabouts::Unknown => {
            let sub = match friend.last_seen {
                Some(at) => orbiters_i18n::tr!("Last seen {when}", when = super::super::ago(ui.ctx(), at.max(0) as u64, state.now().max(0) as u64)),
                None => String::new(),
            };
            (tr_ctx("vrchat status", "Offline").to_string(), sub, None, icons::MOON)
        }
    };
    match &world_pic {
        Some(t) => paint::squircle_texture(&p, pic, [10.0; 4], t.id(), cover_uv(t.size_vec2(), pic.size()), Color32::WHITE),
        None => {
            widgets::frame(&p, pic, 10.0, theme::white(0.05));
            widgets::icon(&p, pic.center(), glyph, 22.0, theme::fg_4());
        }
    }
    let x = pic.right() + 14.0;
    let now = state.now();
    let reach = states::request(&state.data, friend, state.requested.get(&friend.id).copied(), clock, now);
    // An instance that takes the account without asking: Select (into Where) in Request invite's place (REQUEST23).
    let select = matches!(reach, Reach::Ready | Reach::SignIn).then(|| super::previous::friend_selectable(state, friend)).flatten();
    let label = if select.is_some() { tr_ctx("choose an instance", "Select") } else { tr("Request invite") };
    let wide = |l: &str| widgets::text_size(ui, &Txt::new(l, 12.5).weight(weight::SEMIBOLD)).x + 46.0;
    let pill_w = match reach {
        // As wide as what it says: Select leaves the world's name its room beside Join.
        Reach::Ready | Reach::Waiting | Reach::SignIn => wide(label),
        Reach::Sent => wide(tr("Request invite")),
        Reach::Cooling(_) => 80.0,
        _ => 0.0,
    };
    // Join where the instance takes the account without asking (the rule Where and Select use, REQUEST23: public,
    // friends+, friends-only of a friend, a group's public one; a group's plus one no longer, its membership not known
    // here): the Play path with that instance (the running VRChat's own way when one runs). Private ones: ask.
    let me = state.places.desk.asker().account.as_deref().unwrap_or_default();
    // Where one VRChat runs at a time (a Mac), one that is not up yet starts on the profile chosen: not into another
    // account's place (the rule Where has).
    let idle = state.data.game == orbiters_core::launcher::Game::NotRunning;
    let starts = !orbiters_core::vrchat_launch::SEVERAL_HERE && idle;
    let join = match &friend.whereabouts {
        Whereabouts::World(place)
            // (Nor from a list last on show before its account is back.)
            if state.data.possible.play
                && !state.held()
                && !(starts && state.places.previous.signed_in_elsewhere)
                // (nor into a private one where whose the VRChat started is could not be told)
                && !(idle && state.places.previous.log.is_some() && !orbiters_core::vrchat_launch::is_public_instance(&place.instance_id))
                && !matches!(state.data.game, orbiters_core::launcher::Game::NotInstalled | orbiters_core::launcher::Game::NoEngine)
                && super::destinations::joinable_without_asking(&place.instance_id, me, &|id| state.has_friend(id)) =>
        {
            Some(place.clone())
        }
        _ => None,
    };
    let join_label = tr("Join");
    let join_w = if join.is_some() { widgets::text_size(ui, &Txt::new(orbiters_ui::retro::caps(join_label), 12.5).weight(weight::SEMIBOLD)).x + 46.0 } else { 0.0 };
    let room = r.right() - x - 14.0 - if pill_w > 0.0 { pill_w + 10.0 } else { 0.0 } - if join_w > 0.0 { join_w + 8.0 } else { 0.0 };
    widgets::text(&p, pos2(x, r.top() + 22.0), Align2::LEFT_CENTER, &Txt::new(tr("Where they are"), 12.5).weight(weight::MEDIUM).color(theme::fg_3()));
    let title = Txt::new(title, 16.0).weight(weight::SEMIBOLD);
    let title = if crate::shared_marks::friend_world(friend).is_some() { title.color(theme::accent()) } else { title };
    let location = widgets::text_truncated(&p, pos2(x, r.center().y + 1.0), Align2::LEFT_CENTER, &title, room);
    if super::world_link(ui, cx, friend, location, "profile") {
        leave(cx, state, clock);
    }
    // An invite asked of them within the hour (b1217 [D3]): a quiet line under Request invite, on the line of the place's
    // kind; Request invite stays as it is.
    // (Under the buttons, not beside them: it has the card's whole width.)
    let mut sub_room = r.right() - 14.0 - x;
    if let Some(at) = state.requested_at(cx, &friend.id) {
        let line = super::together::asked(ui.ctx(), at, now);
        let txt = Txt::new(line, 12.0).color(theme::fg_3());
        let w = widgets::text_size(ui, &txt).x;
        let right = r.right() - 14.0;
        let y = r.bottom() - 22.0;
        widgets::text(&p, pos2(right, y), Align2::RIGHT_CENTER, &txt);
        widgets::icon(&p, pos2(right - w - 9.0, y), icons::PAPER_PLANE_TILT, 12.0, theme::fg_4());
        sub_room = sub_room.min(right - w - 26.0 - x);
    }
    widgets::text_truncated(&p, pos2(x, r.bottom() - 22.0), Align2::LEFT_CENTER, &Txt::new(sub, 12.5).color(theme::fg_3()), sub_room);
    if pill_w > 0.0 {
        let pr = Rect::from_min_size(pos2(r.right() - 14.0 - pill_w, r.center().y - 18.0), vec2(pill_w, 36.0));
        if let Some(place) = &select {
            if reach_pill(ui, pr, ("launcher-modal-select", friend.id.as_str()), Reach::Ready, icons::CROSSHAIR, label, None, clock) {
                super::previous::select_friend(state, cx, &friend.id, &friend.name, place);
                // Back to Home, where Where shows it chosen.
                leave(cx, state, clock);
            }
        } else if super::row::reach_pill_why(ui, pr, ("launcher-modal-request", friend.id.as_str()), reach, icons::PAPER_PLANE_TILT, label, state.requested.get(&friend.id).copied(), clock, Some(super::row::copy_reason(friend))) {
            state.act(cx, clock, Action::RequestInvite { to: friend.id.clone() });
        }
    }
    if let Some(place) = join {
        let right = r.right() - 14.0 - if pill_w > 0.0 { pill_w + 8.0 } else { 0.0 };
        let jr = Rect::from_min_size(pos2(right - join_w, r.center().y - 18.0), vec2(join_w, 36.0));
        if reach_pill(ui, jr, ("launcher-modal-join", friend.id.as_str()), Reach::Ready, icons::PLAY, join_label, None, clock) {
            let action = if !idle {
                // Into the game that runs or starts: none is started for it if it is gone by then.
                Action::JoinRunning { mode: cx.snap.settings.launch.last_mode, destination: place }
            } else if !starts {
                Action::Play { mode: cx.snap.settings.launch.last_mode, destination: Some(place) }
            } else {
                let profile = states::next_here(&states::profiles(&state.data, state.added_profile), state.chosen_profile);
                Action::PlayAt { mode: orbiters_core::launcher::LaunchMode::Desktop, profile, destination: place }
            };
            // (A list that went stale in this very frame sends nothing of it, whatever its action is.)
            // Nor does one last on show before its account is back: where its people are is not known now.
            if !state.stale() && !state.held() {
                state.act(cx, clock, action);
            }
        }
    }
}

/// "Want to play with you" (batch 1211): only rendered when eligible; blooms when lit, fades over 30 days after 7 days.
fn play_intent_row(ui: &mut Ui, cx: &mut Cx, state: &mut State, r: Rect, friend: &Friend, clock: f64) {
    let pi = cx.snap.social.play_intents.clone();
    let now_ts = state.now();
    let brightness = pi.sent_to(&friend.id, now_ts).map_or(0.0, |(_, b)| b);
    let active = brightness > 0.0;
    let busy = pi.busy.as_deref() == Some(friend.id.as_str());
    let w = crate::play_intent_ui::desktop_button_width(ui, active).min(r.width());
    let btn_rect = Rect::from_min_size(pos2(r.left(), r.center().y - 18.0), vec2(w, 36.0));
    match crate::play_intent_ui::desktop_button(ui, btn_rect, ("modal", friend.id.as_str()), brightness, busy, clock, cx.snap.settings.reduce_motion) {
        crate::play_intent_ui::ButtonAction::SetOrRefresh => {
            cx.ctl.social(crate::controller::social::Command::PlayIntentSet { to: friend.id.clone(), epoch: cx.snap.n4n0.account_epoch });
        }
        crate::play_intent_ui::ButtonAction::Stop => {
            cx.ctl.social(crate::controller::social::Command::PlayIntentStop { to: friend.id.clone(), epoch: cx.snap.n4n0.account_epoch });
        }
        crate::play_intent_ui::ButtonAction::None => {}
    }
    if let Some(err) = pi.error.as_deref() {
        let room = r.right() - btn_rect.right() - 12.0;
        if room > 60.0 {
            widgets::text_truncated(
                ui.painter(),
                pos2(btn_rect.right() + 12.0, r.center().y),
                Align2::LEFT_CENTER,
                &Txt::new(err, 11.5).color(theme::WARN),
                room,
            );
        }
    }
}

/// Boop: the hand boops at once; the emojis beside it boop with that emoji. Without the sign-in, one line says so.
fn boop_row(ui: &mut Ui, cx: &mut Cx, state: &mut State, r: Rect, friend: &Friend, clock: f64) {
    let now = state.now();
    let booped = state.booped.get(&friend.id).cloned();
    let reach = states::boop(&state.data, friend, booped.as_ref().map(|b| b.0), clock, now);
    let p = ui.painter().clone();
    if matches!(reach, Reach::SignIn | Reach::Waiting) && cx.snap.vrchat_login.presence() != crate::controller::vrchat_login::Presence::SignedOut {
        // r21: the saved session is being restored: no sign-in offered meanwhile.
        widgets::icon(&p, pos2(r.left() + 10.0, r.center().y), icons::HOURGLASS_MEDIUM, 15.0, theme::fg_3());
        widgets::text_truncated(&p, pos2(r.left() + 26.0, r.center().y), Align2::LEFT_CENTER, &Txt::new(cx.snap.account.connecting(), 13.0).color(theme::fg_2()), r.width() - 30.0);
        return;
    }
    if reach == Reach::SignIn && states::connected(&state.data).is_some() {
        // Stream V: connected through VRCX / VRCNext, the column's one line offers the sign-in; here only what it is for.
        widgets::icon(&p, pos2(r.left() + 10.0, r.center().y), icons::INFO, 15.0, theme::fg_3());
        let t = tr("Boops and invite requests need your VRChat sign-in in N4N0.");
        widgets::text_truncated(&p, pos2(r.left() + 26.0, r.center().y), Align2::LEFT_CENTER, &Txt::new(t, 13.0).color(theme::fg_3()), r.width() - 30.0);
        return;
    }
    if reach == Reach::SignIn {
        widgets::icon(&p, pos2(r.left() + 10.0, r.center().y), icons::INFO, 15.0, theme::BLUE);
        let t = tr("Sign in to VRChat to boop and ask for invites.");
        widgets::text_truncated(&p, pos2(r.left() + 26.0, r.center().y), Align2::LEFT_CENTER, &Txt::new(t, 13.0).color(theme::fg_2()), r.width() - 180.0);
        let b = widgets::Button::new(tr("Sign in to VRChat")).variant(widgets::Variant::Primary).size(widgets::Size::Sm).id_salt("launcher-modal-sign-in");
        let w = b.desired_width(ui);
        if b.show_at(ui, Rect::from_min_size(pos2(r.right() - w, r.center().y - 16.0), vec2(w, 32.0))).clicked() {
            cx.go = Some(super::super::Go::VrchatAccount);
        }
        return;
    }
    // The hand, bigger here, and its word.
    let c = pos2(r.left() + 22.0, r.center().y);
    if boop_button(ui, c, 44.0, ("launcher-modal-boop", friend.id.as_str()), reach, booped.clone(), clock) {
        state.act(cx, clock, Action::Boop { to: friend.id.clone(), emoji: None });
    }
    let word = match reach {
        Reach::Sent => tr("Booped!").to_string(),
        Reach::Cooling(left) => orbiters_i18n::tr!("Boop again in {n} s", n = left),
        _ => tr("Boop").to_string(),
    };
    let color = if reach == Reach::Sent { theme::OK } else { theme::fg() };
    let wr = widgets::text(&p, pos2(c.x + 32.0, c.y), Align2::LEFT_CENTER, &Txt::new(orbiters_ui::retro::caps(&word), 14.0).weight(weight::SEMIBOLD).color(color));
    // The emojis: one press, the same boop with it.
    if reach.pressable() && !state.data.boop_emojis.is_empty() {
        let with = widgets::text(&p, pos2(wr.right() + 18.0, c.y), Align2::LEFT_CENTER, &Txt::new(tr("or with"), 12.0).color(theme::fg_3()));
        let mut x = with.right() + 10.0;
        let emojis = state.data.boop_emojis.clone();
        for e in emojis {
            // (Room for the choice of every one, after the last.)
            if x + 40.0 + 34.0 > r.right() {
                break;
            }
            let er = Rect::from_center_size(pos2(x + 17.0, c.y), vec2(34.0, 34.0));
            let id = Id::unique(("launcher-emoji", &friend.id, &e.id));
            let resp = ui.interact(er, id, Sense::click());
            let h = anim::toggle(ui.ctx(), id.with("hover"), resp.hovered(), Spring::BOUNCY);
            let er2 = Rect::from_center_size(er.center() - vec2(0.0, 3.0 * h), er.size() * (1.0 + 0.12 * h));
            p.circle_filled(er2.center(), er2.width() * 0.5, theme::white(0.06 + 0.06 * h));
            match state.picture(&e.picture) {
                Some(t) => paint::circle_texture(&p, er2.shrink(5.0), t.id(), Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), Color32::WHITE),
                None => widgets::icon_fill(&p, er2.center(), emoji_icon(if e.glyph.is_empty() { &e.id } else { &e.glyph }), 17.0, emoji_tint(&e.id)),
            }
            if widgets::activated(&resp.on_hover_cursor(CursorIcon::PointingHand)) {
                state.act(cx, clock, Action::Boop { to: friend.id.clone(), emoji: Some(e.id.clone()) });
            }
            x += 40.0;
        }
        // Every emoji the account can send (batch 1215): the choice, after the usual ones.
        let more = Rect::from_center_size(pos2(x + 17.0, c.y), vec2(34.0, 34.0));
        if widgets::activated(&widgets::IconButton::new(icons::PLUS, orbiters_i18n::mark("Boop…")).size(34.0, 15.0).backdrop(theme::white(0.06)).id_salt(("launcher-modal-boop-more", friend.id.as_str())).show_at(ui, more)) {
            crate::pages::boop_picker::open(ui.ctx(), friend, more.left_bottom());
        }
    } else if let Some((at, emoji)) = booped.filter(|b| clock - b.0 < states::BOOP_FOR) {
        burst(&p, c, ((clock - at) / states::BOOP_FOR) as f32, emoji.as_deref());
    }
}

/// The account's own profile: Edit status (the menu of its row in the column, opened here).
fn own_row(ui: &mut Ui, state: &mut State, r: Rect, clock: f64) {
    let edit = widgets::Button::new(tr("Edit status")).icon(icons::PENCIL_SIMPLE).variant(widgets::Variant::Secondary).size(widgets::Size::Sm).id_salt("launcher-own-edit-status");
    let ew = edit.desired_width(ui);
    let er = Rect::from_min_size(pos2(r.left(), r.center().y - 16.0), vec2(ew, 32.0));
    if edit.show_at(ui, er).clicked() {
        state.mine.open_status(er, clock);
    }
}

fn emoji_tint(id: &str) -> Color32 {
    let palette = [theme::WARN, theme::REC, theme::CYAN, theme::VIOLET, theme::accent()];
    orbiters_ui::retro::kind(palette[id.bytes().map(usize::from).sum::<usize>() % palette.len()])
}

fn shimmer(ui: &mut Ui, r: Rect) {
    let p = ui.painter();
    let t = ((anim::working(ui.ctx()) * 0.8) % 1.0) as f32;
    for (i, w) in [0.9f32, 0.75, 0.5].iter().enumerate() {
        let bar = Rect::from_min_size(r.left_top() + vec2(0.0, 6.0 + i as f32 * 18.0), vec2(r.width() * w, 10.0));
        let a = 0.05 + 0.04 * ((t * std::f32::consts::TAU + i as f32).sin() * 0.5 + 0.5);
        p.rect_filled(bar, theme::radius(5.0), theme::white(a));
    }
}

fn links(ui: &mut Ui, r: Rect, links: &[String]) {
    let mut x = r.left();
    for link in links.iter().take(4) {
        let host = link.split("://").nth(1).unwrap_or(link).split('/').next().unwrap_or(link).trim_start_matches("www.").to_string();
        let txt = Txt::new(&host, 12.5).weight(weight::MEDIUM).color(theme::fg());
        let w = widgets::text_size(ui, &txt).x + 38.0;
        if x + w > r.right() {
            break;
        }
        let chip = Rect::from_min_size(pos2(x, r.top() + 2.0), vec2(w, 30.0));
        let id = Id::unique(("launcher-link", link));
        let resp = ui.interact(chip, id, Sense::click());
        let h = anim::toggle(ui.ctx(), id.with("hover"), resp.hovered(), Spring::SNAPPY);
        let p = ui.painter();
        p.rect_filled(chip, theme::radius(15.0), theme::white(0.06 + 0.06 * h));
        widgets::icon(p, pos2(chip.left() + 15.0, chip.center().y), icons::LINK_SIMPLE, 13.0, theme::CYAN);
        widgets::text(p, pos2(chip.left() + 27.0, chip.center().y), Align2::LEFT_CENTER, &txt);
        if resp.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(link).clicked() {
            ui.ctx().open_url(egui::OpenUrl::new_tab(link));
        }
        x += w + 8.0;
    }
}

/// What the card does not say, in cells: when last seen, friends since, in common, the groups they are in.
fn facts(state: &State, profile: &Profile) -> Vec<(&'static str, &'static str, String)> {
    let mut out = Vec::new();
    let now = state.now().max(0) as u64;
    let f = &profile.friend;
    if let (Some(at), orbiters_core::launcher::Presence::Offline) = (f.last_seen, f.presence) {
        out.push((icons::CLOCK, tr("Last seen"), orbiters_ui::format::relative_time(at.max(0) as u64, now)));
    }
    if let Some(at) = profile.friends_since {
        out.push((icons::HEART, tr("Friends since"), orbiters_ui::format::relative_time(at.max(0) as u64, now)));
    }
    if let Some(n) = profile.mutual_friends {
        out.push((icons::USERS, tr("Friends in common"), n.to_string()));
    }
    if let Some(n) = profile.mutual_groups {
        out.push((icons::USERS_THREE, tr("Groups in common"), n.to_string()));
    }
    let groups = super::list::favourite_names(&state.data, f);
    if !groups.is_empty() {
        out.push((icons::STAR, tr("In your favourites"), groups.join(", ")));
    }
    out
}

/// `YYYY-MM-DD` as Unix seconds (that day's midnight, UTC).
pub(super) fn day_of(date: &str) -> Option<u64> {
    let mut parts = date.get(..10)?.split('-').map(|p| p.parse::<i64>().ok());
    let (y, m, d) = (parts.next()??, parts.next()??, parts.next()??);
    // Days from the civil date (Howard Hinnant's algorithm).
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    u64::try_from(days * 86_400).ok()
}

pub(super) fn language_name(code: &str) -> String {
    match code {
        "eng" => tr_ctx("language", "English").into(),
        "fra" => tr_ctx("language", "French").into(),
        "spa" => tr_ctx("language", "Spanish").into(),
        "por" => tr_ctx("language", "Portuguese").into(),
        "jpn" => tr_ctx("language", "Japanese").into(),
        "deu" => tr_ctx("language", "German").into(),
        "kor" => tr_ctx("language", "Korean").into(),
        "zho" => tr_ctx("language", "Chinese").into(),
        "rus" => tr_ctx("language", "Russian").into(),
        "ase" => tr_ctx("language", "American Sign Language").into(),
        other => other.to_uppercase(),
    }
}

/// How many of `count` facts go side by side in `width`: as many as there is room for, one less when that would leave a
/// single one on a row of its own.
fn fact_columns(width: f32, count: usize) -> usize {
    let most = (((width + 12.0) / 232.0).floor() as usize).clamp(2, 4).min(count.max(2));
    if most > 2 && count % most == 1 { most - 1 } else { most }
}

fn fact_grid(ui: &mut Ui, r: Rect, facts: &[(&'static str, &'static str, String)]) {
    let p = ui.painter().clone();
    let gap = 12.0;
    let columns = fact_columns(r.width(), facts.len());
    let w = (r.width() - gap * (columns - 1) as f32) / columns as f32;
    for (i, (glyph, label, value)) in facts.iter().enumerate() {
        let cell = Rect::from_min_size(r.min + vec2((i % columns) as f32 * (w + gap), (i / columns) as f32 * 50.0), vec2(w, 44.0));
        widgets::frame(&p, cell, 12.0, theme::white(glass::CELL));
        widgets::icon(&p, pos2(cell.left() + 18.0, cell.center().y), glyph, 15.0, theme::fg_3());
        widgets::text_truncated(&p, pos2(cell.left() + 36.0, cell.top() + 14.0), Align2::LEFT_CENTER, &Txt::new(*label, 11.0).color(theme::fg_3()), w - 44.0);
        let said = Txt::new(value, 13.0).weight(weight::MEDIUM);
        let at = widgets::text_truncated(&p, pos2(cell.left() + 36.0, cell.top() + 30.0), Align2::LEFT_CENTER, &said, w - 44.0);
        if widgets::text_size(ui, &said).x > w - 44.0 {
            ui.interact(at, Id::unique(("launcher-fact", i)), Sense::hover()).on_hover_text(value);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbiters_core::launcher::LauncherState;
    use std::sync::Arc;

    /// Higher with a high window, never wider; inside a small one; as it was where little is known.
    #[test]
    fn the_window_grows_with_a_high_one() {
        assert_eq!(size(false, vec2(1876.0, 1200.0)), vec2(1160.0, 1020.0));
        assert_eq!(size(false, vec2(1280.0, 900.0)), vec2(1160.0, 840.0));
        assert_eq!(size(false, vec2(1040.0, 660.0)), vec2(1000.0, 628.0));
        assert_eq!(size(true, vec2(1876.0, 1200.0)), MET_SIZE);
    }

    #[test]
    fn someone_met_can_open_local_history_only_for_this_account() {
        let ctx = egui::Context::default();
        let data = LauncherState { source: orbiters_core::launcher::Source::SignedIn { user_id: "usr_a".into(), name: String::new() }, ..Default::default() };
        let mut state = State { data: Arc::new(data), ..Default::default() };
        state.open_met_profile(&ctx, "usr_b", "River", Rect::NOTHING);
        let local = profile(&state, "usr_b").unwrap();
        assert_eq!(local.friend.name, "River");
        assert!(!local.loading && !shows_heatmap(&state, &local.friend));
        assert!(profile(&state, "usr_c").is_none());
        Arc::make_mut(&mut state.data).source = orbiters_core::launcher::Source::SignedIn { user_id: "usr_d".into(), name: String::new() };
        state.mask_if_stale();
        assert!(profile(&state, "usr_b").is_none());
    }

    /// Never a single fact on a row of its own where fewer columns avoid it.
    #[test]
    fn facts_share_their_rows() {
        assert_eq!([(784.0, 4), (784.0, 5), (784.0, 3), (648.0, 4), (1000.0, 4), (1000.0, 5), (784.0, 1)].map(|(w, n)| fact_columns(w, n)), [2, 3, 3, 2, 4, 3, 2]);
    }

    #[test]
    fn modal_heatmap_shows_only_for_friends_never_self_or_non_friends() {
        let me = Friend { id: "usr_11111111-1111-1111-1111-111111111111".into(), name: "Me".into(), ..Default::default() };
        let pal = Friend { id: "usr_22222222-2222-2222-2222-222222222222".into(), name: "Nova".into(), ..Default::default() };
        let stranger = Friend { id: "usr_33333333-3333-3333-3333-333333333333".into(), name: "Stranger".into(), ..Default::default() };

        let data = LauncherState {
            me: Some(me.clone()),
            friends: vec![pal.clone()],
            ..Default::default()
        };
        let state = State { data: Arc::new(data), ..Default::default() };

        assert!(!shows_heatmap(&state, &me), "owner's own profile never shows heatmap");
        assert!(shows_heatmap(&state, &pal), "friend in roster shows heatmap");
        assert!(!shows_heatmap(&state, &stranger), "non-friend profile never shows heatmap");
    }
}
