//! A person's profile over the page. It grows out of the row that was pressed, its banner and picture settle, its
//! sections come in one after the other; Escape, a press outside or × close it, back into the row.

use super::row::{boop_button, burst, emoji_icon, reach_pill};
use super::states::{self, Reach};
use super::{access_icon, access_name, cover_uv, person_picture, rank_color, rank_name, region_tag, status_color, status_name, Cx, State};
use egui::{pos2, vec2, Align2, Color32, CursorIcon, Id, Key, LayerId, Order, Pos2, Rect, Sense, Ui, UiBuilder};
use orbiters_core::launcher::{Action, Friend, Platform, Profile, Whereabouts};
use orbiters_i18n::{tr, tr_ctx};
use orbiters_ui::anim::{self, Spring};
use orbiters_ui::icons;
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::{paint, widgets};

const W: f32 = 580.0;
const H: f32 = 700.0;
const BANNER_H: f32 = 156.0;
const PICTURE: f32 = 104.0;
/// The banner's corners: the panel's at the top (its frame is the theme's squircle of this radius), none at its foot.
const BANNER_CORNERS: [f32; 4] = [RADIUS, RADIUS, 0.0, 0.0];
/// The panel's corner radius.
const RADIUS: f32 = 24.0;

fn layer() -> LayerId {
    LayerId::new(Order::Foreground, Id::unique("launcher-profile"))
}

/// Whether the modal is up (rows under it do not light up).
pub(super) fn covers(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp::<bool>(Id::unique("launcher-profile-up")).unwrap_or(false))
}

/// The profile shown: the contract's, once it is this person's; their row's meanwhile.
fn profile(state: &State, id: &str) -> Option<Profile> {
    if let Some(name) = state.modal.as_ref().filter(|m| m.id == id).and_then(|m| m.met_name.as_ref()) {
        return Some(Profile { friend: Friend { id: id.into(), name: name.clone(), ..Default::default() }, ..Default::default() });
    }
    match &state.data.profile {
        Some(p) if p.friend.id == id => {
            let mut p = p.clone();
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

/// Whether the profile modal shows the friend presence heatmap section:
/// ONLY for someone in the signed-in account's friends list (never the owner's own profile, never a non-friend).
pub(super) fn shows_heatmap(state: &State, friend: &Friend) -> bool {
    !own(state, friend) && state.data.friend(&friend.id).is_some()
}

pub(super) fn show(ui: &mut Ui, cx: &mut Cx, state: &mut State, page: Rect, clock: f64) {
    let ctx = ui.ctx().clone();
    let Some(modal) = state.modal.as_ref() else {
        ctx.data_mut(|d| d.insert_temp(Id::unique("launcher-profile-up"), false));
        return;
    };
    let (id, from, opened, closing) = (modal.id.clone(), modal.from, modal.opened, modal.closing);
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
    let area = Rect::from_min_max(pos2(page.left(), page.top() + cx.top), page.max);
    let w = W.min(area.width() - 40.0);
    let h = H.min(area.height() - 40.0);
    let target = Rect::from_center_size(area.center(), vec2(w, h));
    // From the row to the middle: the rect follows the spring, the content comes once it has room.
    let k = t.clamp(0.0, 1.2);
    let rect = Rect::from_min_max(from.min.lerp(target.min, k), from.max.lerp(target.max, k));
    let content = ((t - 0.35) / 0.65).clamp(0.0, 1.0);

    // The whole window dims (the sidebar too): one thing at a time.
    let screen = ctx.content_rect();
    orbiters_ui::front::layer(&ctx, layer(), closing.is_none());
    let mut over = ui.new_child(UiBuilder::new().max_rect(screen).layer_id(layer()));
    over.set_clip_rect(screen);
    let scrim = over.interact(screen, Id::unique("launcher-profile-scrim"), Sense::click());
    over.painter().rect_filled(screen, 0.0, theme::black(0.55 * t.clamp(0.0, 1.0)));
    let panel_resp = over.interact(rect, Id::unique("launcher-profile-panel"), Sense::click());
    paint::shadow(over.painter(), rect, 24.0, vec2(0.0, 24.0), 60.0, -10.0, theme::black(0.55 * t.clamp(0.0, 1.0)));
    widgets::frame(over.painter(), rect, 24.0, theme::surface_strong());
    paint::stroke_squircle(over.painter(), rect, theme::squircle(24.0), theme::hairline());

    let mut close = false;
    if closing.is_none() {
        let pointer = ctx.input(|i| i.pointer.interact_pos());
        if scrim.clicked() && pointer.is_some_and(|p| !rect.contains(p)) {
            close = true;
        }
        // (Escape is first of what was opened from it: the boop emojis.)
        if !state.mine.writing_bio() && !crate::pages::boop_picker::is_open(&ctx) && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape)) {
            close = true;
        }
    }
    let _ = panel_resp;
    if content > 0.0 {
        // Laid out in the final rect, moved with the panel's centre and clipped by it.
        let shift = rect.center() - target.center();
        let f = target.translate(shift);
        let mut inner = over.new_child(UiBuilder::new().max_rect(f).id_salt(("launcher-profile", &id)));
        inner.set_clip_rect(rect.shrink(1.0).intersect(page));
        inner.multiply_opacity(content);
        if body(&mut inner, cx, state, f, &profile, opened, clock) {
            close = true;
        }
        paint::stroke_squircle(over.painter(), rect, theme::squircle(RADIUS), theme::hairline());
    }
    if close {
        if let Some(m) = state.modal.as_mut() {
            m.closing = Some(clock);
        }
        if state.modal.as_ref().is_some_and(|m| m.met_name.is_some()) {
            return;
        }
        state.act(cx, clock, Action::CloseProfile);
        cx.ctl.social(crate::controller::social::Command::ClosePresence {
            surface: crate::ipc::PresenceSurface::Desktop,
        });
    }
}

/// The modal's content in `f`; returns whether × was pressed.
#[allow(clippy::too_many_arguments)]
fn body(ui: &mut Ui, cx: &mut Cx, state: &mut State, f: Rect, profile: &Profile, opened: f64, clock: f64) -> bool {
    let ctx = ui.ctx().clone();
    let friend = &profile.friend;
    let met = state.modal.as_ref().is_some_and(|m| m.met_name.is_some());
    let since = (clock - opened) as f32;
    let p = ui.painter().clone();

    // The banner settles from a little larger, the picture rises into place.
    let settle = anim::spring_from(&ctx, Id::unique(("launcher-profile-settle", opened.to_bits())), [0.0], [1.0], Spring::SOFT)[0];
    let band = Rect::from_min_size(f.min, vec2(f.width(), BANNER_H));
    match state.picture(&friend.look.banner) {
        Some(texture) => {
            let zoom = 1.0 + 0.06 * (1.0 - settle);
            let uv = cover_uv(texture.size_vec2(), band.size());
            let uv = Rect::from_center_size(uv.center(), uv.size() / zoom);
            paint::squircle_texture(&p, band, BANNER_CORNERS.map(theme::squircle), texture.id(), uv, Color32::WHITE);
        }
        None => {
            // Their banner's colour, else their own colour, as a soft wash.
            let c = friend.look.banner_colour.map_or_else(|| widgets::name_color(&friend.name), |[r, g, b]| Color32::from_rgb(r, g, b));
            paint::fill_convex(&p, &paint::squircle_points_corners(band, BANNER_CORNERS.map(theme::squircle)), |at| {
                let x = (at.x - band.left()) / band.width();
                let y = (at.y - band.top()) / band.height();
                theme::mix(theme::alpha(c, 0.55), theme::alpha(theme::mix(c, theme::VIOLET, 0.5), 0.25), (x * 0.7 + y * 0.3).clamp(0.0, 1.0))
            });
        }
    }
    // The banner melts into the panel at its foot.
    let foot = Rect::from_min_max(pos2(band.left(), band.bottom() - 60.0), band.max);
    paint::fill_convex(&p, &[foot.left_top(), foot.right_top(), foot.right_bottom(), foot.left_bottom()], |at| {
        theme::alpha(theme::surface_strong(), ((at.y - foot.top()) / foot.height()).clamp(0.0, 1.0))
    });
    let x_rect = Rect::from_center_size(pos2(f.right() - 28.0, f.top() + 28.0), vec2(34.0, 34.0));
    let closed = widgets::activated(&widgets::IconButton::new(icons::X, orbiters_i18n::mark("Close")).size(34.0, 16.0).backdrop(theme::black(0.45)).id_salt("launcher-profile-close").show_at(ui, x_rect));
    // Their link, name and ID (batch 1205), beside ×.
    let copy_rect = Rect::from_center_size(pos2(x_rect.center().x - 42.0, x_rect.center().y), vec2(34.0, 34.0));
    crate::pages::copy_menu::button(ui, "launcher-profile-copy", copy_rect, &crate::pages::copy_menu::Target::user(&friend.id, &friend.name));

    let rise = 14.0 * (1.0 - settle);
    let pic = Rect::from_min_size(pos2(f.left() + 28.0, band.bottom() - PICTURE * 0.62 + rise), vec2(PICTURE, PICTURE));
    p.circle_filled(pic.center(), PICTURE * 0.5 + 5.0, theme::surface_strong());
    if met {
        widgets::avatar(&p, pic, None, &friend.name);
    } else {
        let picture = state.picture(&friend.look.icon).or_else(|| state.picture(&profile.picture)).or_else(|| state.kept_face(&friend.id));
        let frame = state.picture(&friend.look.icon_frame);
        person_picture(&p, pic, picture.as_ref(), frame.as_ref(), friend, theme::surface_strong());
    }

    // Name, pronouns, VRC+, rank and platform.
    let x = pic.right() + 18.0;
    let name_y = band.bottom() + 10.0;
    let n = widgets::text_truncated(&p, pos2(x, name_y), Align2::LEFT_CENTER, &Txt::new(&friend.name, 24.0).weight(weight::SEMIBOLD).tracking(-0.02).color(rank_color(friend.look.rank)), f.right() - x - 120.0);
    let mut cx_ = n.right() + 10.0;
    if !profile.pronouns.is_empty() {
        cx_ = chip(&p, ui, pos2(cx_, name_y), &profile.pronouns, theme::fg_2(), theme::white(0.07)) + 6.0;
    }
    if friend.look.supporter {
        chip(&p, ui, pos2(cx_, name_y), "VRC+", theme::WARN, theme::alpha(theme::WARN, 0.14));
    }
    let line_y = name_y + 26.0;
    let mut lx = x;
    if met {
        chip(&p, ui, pos2(lx, line_y), tr("Not in your friends list"), theme::fg_2(), theme::white(0.07));
    } else {
        lx = chip(&p, ui, pos2(lx, line_y), rank_name(friend.look.rank), rank_color(friend.look.rank), theme::alpha(rank_color(friend.look.rank), 0.14)) + 8.0;
    }
    if let Some((glyph, name)) = platform(friend.platform) {
        widgets::icon(&p, pos2(lx + 7.0, line_y), glyph, 13.0, theme::fg_3());
        widgets::text(&p, pos2(lx + 18.0, line_y), Align2::LEFT_CENTER, &Txt::new(name, 12.0).color(theme::fg_3()));
    }
    // Their status.
    let status_y = pic.bottom() + 22.0;
    if !met {
        let dot = pos2(f.left() + 34.0, status_y);
        p.circle_filled(dot, 5.0, status_color(friend.status));
        let s = widgets::text(&p, pos2(dot.x + 12.0, status_y), Align2::LEFT_CENTER, &Txt::new(status_name(friend.status), 13.5).weight(weight::SEMIBOLD));
        if !friend.status_text.is_empty() {
            widgets::text_truncated(&p, pos2(s.right() + 8.0, status_y), Align2::LEFT_CENTER, &Txt::new(format!("· {}", friend.status_text), 13.5).color(theme::fg_2()), f.right() - s.right() - 36.0);
        }
    }

    // What follows scrolls, its sections coming in one after the other.
    let body = Rect::from_min_max(pos2(f.left(), status_y + 20.0), f.max);
    let mut child = ui.new_child(UiBuilder::new().max_rect(body).id_salt("launcher-profile-body"));
    child.set_clip_rect(body.intersect(ui.clip_rect()));
    // Its bar stops above the panel's rounded corner (b1216/shell [8]).
    let bar = Rect::from_min_max(body.min, pos2(body.right(), body.bottom() - RADIUS));
    egui::ScrollArea::vertical().id_salt(("launcher-profile-scroll", &friend.id)).auto_shrink([false, false]).scroll_bar_rect(bar).show(&mut child, |ui| {
        egui::Frame::NONE.inner_margin(egui::Margin { left: 24, right: 24, top: 8, bottom: 24 }).show(ui, |ui| {
            ui.spacing_mut().item_spacing = vec2(0.0, 14.0);
            let mut n = 0;
            let mut section = |ui: &mut Ui, height: f32, f: &mut dyn FnMut(&mut Ui, Rect)| {
                let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
                let delay = 0.12 + n as f32 * 0.06;
                n += 1;
                let k = anim::spring_from(&ctx, Id::unique(("launcher-profile-section", opened.to_bits(), n)), [0.0], [if since > delay { 1.0 } else { 0.0 }], Spring::SOFT)[0];
                if since <= delay {
                    super::super::frame_in(&ctx, (delay - since) as f64);
                }
                let r = rect.translate(vec2(0.0, 12.0 * (1.0 - k)));
                let mut c = ui.new_child(UiBuilder::new().max_rect(r));
                c.multiply_opacity(k.clamp(0.0, 1.0));
                f(&mut c, r);
            };
            if own(state, friend) {
                // One's own profile (owner, 2026-12-03): no place card to ask oneself to, no boop; the status and VRChat.
                section(ui, 44.0, &mut |ui, r| own_row(ui, state, r, friend, clock));
            } else {
                if !met {
                    section(ui, 104.0, &mut |ui, r| place_card(ui, cx, state, r, friend, clock));
                    section(ui, 44.0, &mut |ui, r| boop_row(ui, cx, state, r, friend, clock));
                    if cx.snap.social.play_intents.is_eligible(&friend.id) {
                        section(ui, 40.0, &mut |ui, r| play_intent_row(ui, cx, state, r, friend, clock));
                    }
                }
                // The instances shared with them (b1217 [D1]), friend or not: early, where it is seen without looking.
                let shown = state.shared_visits(&ctx);
                let together_h = super::together::height(&ctx, &shown, &friend.id, opened);
                section(ui, together_h, &mut |ui, r| super::together::show(ui, cx, state, r, &shown, &friend.id, opened));
                // Presence activity heatmap + common presence (batch 1211): friends only (never non-friends or self).
                if shows_heatmap(state, friend) {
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
                    // Another period of the same friend stays on show for the few milliseconds the new one takes (never
                    // a loading frame between two grids).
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
                    section(ui, hm_h, &mut |ui, r| {
                        if let Some(p) = crate::presence_heatmap_ui::show_modal_card(ui, r, hm.as_ref(), selected_period, now_unix) {
                            picked_period = Some(p);
                        }
                    });
                    if let Some(p) = picked_period {
                        if let Some(m) = state.modal.as_mut() {
                            m.heatmap_period = p;
                            m.heatmap_asked = None;
                        }
                        let now = state.now();
                        if let Some(s) = state.stand_in_heatmap.as_mut() {
                            *s = orbiters_core::presence_history::sample_heatmap(&friend.id, p, now);
                        }
                    }
                }
            }
            if profile.loading {
                section(ui, 58.0, &mut shimmer);
            }
            if own(state, friend) {
                // Owner, 2026-12-04: "make it so I can also change my bio from my own profile page modal".
                let h = super::mine::own_bio_height(ui, state, ui.available_width(), &profile.bio);
                section(ui, h, &mut |ui, r| super::mine::own_bio(ui, cx, state, r, &profile.bio, clock));
            } else if !profile.bio.trim().is_empty() {
                let txt = Txt::new(profile.bio.trim(), 13.5).color(theme::fg_2()).line_height(20.0);
                let galley = ui.painter().layout_job(txt.job(ui.available_width()));
                let h = galley.size().y + 24.0;
                section(ui, h, &mut |ui, r| {
                    widgets::text(ui.painter(), r.left_top() + vec2(0.0, 6.0), Align2::LEFT_CENTER, &Txt::caps(tr("Bio")));
                    ui.painter().galley(r.left_top() + vec2(0.0, 18.0), galley.clone(), theme::fg_2());
                });
            }
            if !profile.links.is_empty() {
                section(ui, 34.0, &mut |ui, r| links(ui, r, &profile.links));
            }
            let facts = facts(state, profile);
            if !facts.is_empty() {
                let rows = facts.len().div_ceil(2);
                section(ui, rows as f32 * 50.0 + 4.0, &mut |ui, r| fact_grid(ui, r, &facts));
            }
            if !profile.badges.is_empty() {
                section(ui, 58.0, &mut |ui, r| badges(ui, state, r, profile));
            }
            if !friend.note.trim().is_empty() && !own(state, friend) {
                section(ui, 52.0, &mut |ui, r| {
                    let p = ui.painter();
                    widgets::frame(p, r, 12.0, theme::alpha(theme::WARN, 0.08));
                    widgets::icon(p, pos2(r.left() + 20.0, r.center().y), icons::NOTE, 15.0, theme::WARN);
                    widgets::text(p, pos2(r.left() + 38.0, r.top() + 15.0), Align2::LEFT_CENTER, &Txt::caps(tr("Your note")));
                    widgets::text_truncated(p, pos2(r.left() + 38.0, r.top() + 34.0), Align2::LEFT_CENTER, &Txt::new(friend.note.trim(), 13.0).color(theme::fg()), r.width() - 52.0);
                });
            }
        });
    });
    // What scrolls on fades out at the panel's foot instead of being cut: in the panel's own foot shape (owner, 2026-12-04:
    // "the corners are still glitched": a rectangle here put square corners over the panel's rounded ones). The band is
    // cut from the panel's outline (b1216/shell [8]): rounded on its own, its 28 points limited its corners to 14 against
    // the panel's 48, and it still painted past them (the owner's picture of the activity card's corners).
    let fade = Rect::from_min_max(pos2(f.left(), body.bottom() - 28.0), f.max);
    paint::fill_convex(&p, &paint::squircle_band_points(f, [RADIUS; 4].map(theme::squircle), fade.top(), fade.bottom()), |at| {
        theme::alpha(theme::surface_strong(), ((at.y - fade.top()) / 27.0).clamp(0.0, 1.0))
    });
    closed
}

/// A small rounded tag at `left_center`; returns its right edge.
fn chip(p: &egui::Painter, ui: &Ui, left_center: Pos2, text: &str, fg: Color32, bg: Color32) -> f32 {
    let txt = Txt::new(text, 11.5).weight(weight::SEMIBOLD).color(fg);
    let w = widgets::text_size(ui, &txt).x + 16.0;
    let r = Rect::from_min_size(pos2(left_center.x, left_center.y - 10.0), vec2(w, 20.0));
    p.rect_filled(r, theme::radius(10.0), bg);
    widgets::text(p, r.center(), Align2::CENTER_CENTER, &txt);
    r.right()
}

fn platform(platform: Platform) -> Option<(&'static str, &'static str)> {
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
    let join_w = if join.is_some() { widgets::text_size(ui, &Txt::new(join_label, 12.5).weight(weight::SEMIBOLD)).x + 46.0 } else { 0.0 };
    let room = r.right() - x - 14.0 - if pill_w > 0.0 { pill_w + 10.0 } else { 0.0 } - if join_w > 0.0 { join_w + 8.0 } else { 0.0 };
    widgets::text(&p, pos2(x, r.top() + 22.0), Align2::LEFT_CENTER, &Txt::new(tr("Where they are"), 12.5).weight(weight::MEDIUM).color(theme::fg_3()));
    let title = Txt::new(title, 16.0).weight(weight::SEMIBOLD);
    let title = if crate::shared_marks::friend_world(friend).is_some() { title.color(theme::accent()) } else { title };
    let location = widgets::text_truncated(&p, pos2(x, r.center().y + 1.0), Align2::LEFT_CENTER, &title, room);
    if super::world_link(ui, cx, friend, location, "profile") {
        if let Some(m) = state.modal.as_mut() {
            m.closing = Some(clock);
        }
        state.act(cx, clock, Action::CloseProfile);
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
                if let Some(m) = state.modal.as_mut() {
                    m.closing = Some(clock);
                }
                state.act(cx, clock, Action::CloseProfile);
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
    let wr = widgets::text(&p, pos2(c.x + 32.0, c.y), Align2::LEFT_CENTER, &Txt::new(word, 14.0).weight(weight::SEMIBOLD).color(color));
    // The emojis: one press, the same boop with it.
    if reach.pressable() && !state.data.boop_emojis.is_empty() {
        let mut x = wr.right().max(c.x + 110.0) + 12.0;
        widgets::text(&p, pos2(x, c.y), Align2::LEFT_CENTER, &Txt::new(tr("or with"), 12.0).color(theme::fg_4()));
        x += 52.0;
        let emojis = state.data.boop_emojis.clone();
        // Every emoji the account can send (batch 1215): the choice, at the row's end.
        let more = Rect::from_center_size(pos2(r.right() - 17.0, c.y), vec2(34.0, 34.0));
        if widgets::activated(&widgets::IconButton::new(icons::DOTS_THREE, orbiters_i18n::mark("Boop…")).size(34.0, 16.0).backdrop(theme::white(0.06)).id_salt(("launcher-modal-boop-more", friend.id.as_str())).show_at(ui, more)) {
            crate::pages::boop_picker::open(ui.ctx(), friend, more.left_bottom());
        }
        for e in emojis {
            if x + 36.0 > more.left() - 4.0 {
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
    } else if let Some((at, emoji)) = booped.filter(|b| clock - b.0 < states::BOOP_FOR) {
        burst(&p, c, ((clock - at) / states::BOOP_FOR) as f32, emoji.as_deref());
    }
}

/// The account's own profile: Edit status (the menu of its row in the column, opened here) and Open on VRChat.
fn own_row(ui: &mut Ui, state: &mut State, r: Rect, friend: &Friend, clock: f64) {
    let edit = widgets::Button::new(tr("Edit status")).icon(icons::PENCIL_SIMPLE).variant(widgets::Variant::Secondary).size(widgets::Size::Sm).id_salt("launcher-own-edit-status");
    let ew = edit.desired_width(ui);
    let er = Rect::from_min_size(pos2(r.left(), r.center().y - 16.0), vec2(ew, 32.0));
    if edit.show_at(ui, er).clicked() {
        state.mine.open_status(er, clock);
    }
    let open = widgets::Button::new(tr("Open on VRChat")).icon(icons::ARROW_SQUARE_OUT).variant(widgets::Variant::Ghost).size(widgets::Size::Sm).id_salt("launcher-own-open-vrchat");
    let ow = open.desired_width(ui);
    if open.show_at(ui, Rect::from_min_size(pos2(er.right() + 8.0, r.center().y - 16.0), vec2(ow, 32.0))).clicked() && orbiters_core::vrchat_accounts::is_user_id(&friend.id) {
        ui.ctx().open_url(egui::OpenUrl::new_tab(format!("https://vrchat.com/home/user/{}", friend.id)));
    }
}

fn emoji_tint(id: &str) -> Color32 {
    let palette = [theme::WARN, theme::REC, theme::CYAN, theme::VIOLET, theme::accent()];
    palette[id.bytes().map(usize::from).sum::<usize>() % palette.len()]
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

/// The facts in two columns: when last seen, joined, friends since, in common, languages, the groups they are in.
fn facts(state: &State, profile: &Profile) -> Vec<(&'static str, &'static str, String)> {
    let mut out = Vec::new();
    let now = state.now().max(0) as u64;
    let f = &profile.friend;
    if let (Some(at), orbiters_core::launcher::Presence::Offline) = (f.last_seen, f.presence) {
        out.push((icons::CLOCK, tr("Last seen"), orbiters_ui::format::relative_time(at.max(0) as u64, now)));
    }
    if !profile.date_joined.is_empty() {
        if let Some(day) = day_of(&profile.date_joined) {
            out.push((icons::CALENDAR_BLANK, tr("Joined VRChat"), orbiters_ui::format::relative_time(day, now)));
        }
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
    if !profile.languages.is_empty() {
        out.push((icons::TRANSLATE, tr("Speaks"), profile.languages.iter().map(|l| language_name(l)).collect::<Vec<_>>().join(", ")));
    }
    let groups = super::list::favourite_names(&state.data, f);
    if !groups.is_empty() {
        out.push((icons::STAR, tr("In your favourites"), groups.join(", ")));
    }
    out
}

/// `YYYY-MM-DD` as Unix seconds (that day's midnight, UTC).
fn day_of(date: &str) -> Option<u64> {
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

fn language_name(code: &str) -> String {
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

fn fact_grid(ui: &mut Ui, r: Rect, facts: &[(&'static str, &'static str, String)]) {
    let p = ui.painter();
    let gap = 12.0;
    let w = (r.width() - gap) * 0.5;
    for (i, (glyph, label, value)) in facts.iter().enumerate() {
        let cell = Rect::from_min_size(r.min + vec2((i % 2) as f32 * (w + gap), (i / 2) as f32 * 50.0), vec2(w, 44.0));
        widgets::frame(p, cell, 12.0, theme::white(0.035));
        widgets::icon(p, pos2(cell.left() + 18.0, cell.center().y), glyph, 15.0, theme::fg_3());
        widgets::text_truncated(p, pos2(cell.left() + 36.0, cell.top() + 14.0), Align2::LEFT_CENTER, &Txt::new(*label, 11.0).color(theme::fg_4()), w - 44.0);
        widgets::text_truncated(p, pos2(cell.left() + 36.0, cell.top() + 30.0), Align2::LEFT_CENTER, &Txt::new(value, 13.0).weight(weight::MEDIUM), w - 44.0);
    }
}

fn badges(ui: &mut Ui, state: &mut State, r: Rect, profile: &Profile) {
    widgets::text(ui.painter(), pos2(r.left(), r.top() + 6.0), Align2::LEFT_CENTER, &Txt::caps(tr("Badges")));
    let mut x = r.left();
    for b in &profile.badges {
        let picture = state.picture(&b.picture);
        let p = ui.painter();
        let txt = Txt::new(&b.name, 12.0).weight(weight::MEDIUM);
        let w = widgets::text_size(ui, &txt).x + 40.0;
        if x + w > r.right() {
            break;
        }
        let chip = Rect::from_min_size(pos2(x, r.top() + 22.0), vec2(w, 30.0));
        p.rect_filled(chip, theme::radius(15.0), theme::white(0.06));
        let c = pos2(chip.left() + 16.0, chip.center().y);
        match picture {
            Some(t) => paint::circle_texture(p, Rect::from_center_size(c, vec2(20.0, 20.0)), t.id(), Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), Color32::WHITE),
            None => widgets::icon_fill(p, c, icons::SEAL_CHECK, 15.0, theme::CYAN),
        }
        widgets::text(p, pos2(chip.left() + 30.0, chip.center().y), Align2::LEFT_CENTER, &txt);
        ui.interact(chip, Id::unique(("launcher-badge", &b.id)), Sense::hover()).on_hover_text(&b.description);
        x += w + 8.0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbiters_core::launcher::LauncherState;
    use std::sync::Arc;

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
