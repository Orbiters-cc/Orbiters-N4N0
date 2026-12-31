//! The column's parts: the account's head, the line about the sign-in, what was received, the list's rows (only those
//! in view), and the rail of pictures a narrow window has instead.

use super::list::{self, Row, Section, Tie};
use super::states::{self, Reach};
use super::{column_fill, flying, rank_color, status_name, where_line, Cx, State};
use egui::{pos2, vec2, Align2, Color32, CursorIcon, Id, Rect, Sense, Ui, UiBuilder};
use orbiters_core::launcher::{Action, Friend, InviteKind, Presence, Whereabouts};
use orbiters_i18n::{tr, tr_ctx};
use orbiters_ui::anim::{self, Spring};
use orbiters_ui::icons;
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::shared::{self, Ground, Taking};
use orbiters_ui::{paint, widgets};

/// The account itself at the top: picture, name, status; Read again (and Close over the page).
pub(super) fn me(ui: &mut Ui, cx: &mut Cx, state: &mut State, rect: Rect, drawer: bool, clock: f64) {
    let data = state.data.clone();
    let me = &data.me;
    let mut taking = match me {
        Some(me) => {
            let p = ui.painter();
            let mut taking = shared::source(p, Id::unique(("launcher-me", drawer)), Some(flying::who(&me.id)), rect);
            taking.ground(p, Ground { rect, radius: 14.0, fill: Color32::TRANSPARENT, round: false }, |_| {});
            flying::backdrop(&mut taking, p, rect, 14.0, state, &me.look, 0.15, 0.85);
            taking
        }
        None => Taking::straight(),
    };
    let pic = Rect::from_min_size(pos2(rect.left() + 6.0, rect.center().y - 21.0), vec2(42.0, 42.0));
    let text_x = pic.right() + 12.0;
    // Room on the right for the drawer's close, Read again and the Notifications bell (batch 1201 C round 3).
    let right_room = if drawer { 112.0 } else { 78.0 };
    let max_w = rect.right() - text_x - right_room;
    let p = ui.painter().clone();
    match me {
        Some(me) => {
            let ctx = ui.ctx().clone();
            // The account the status menu changes is the one on show (Home's card may not be drawn: Social).
            super::mine::sync_account(state);
            // Owner, 2026-12-03: "if I click on the rest of the element, it opens a modal with my profile, like for all the
            // other users in the list". The row, but its status and its buttons.
            let whole = Rect::from_min_max(rect.min, pos2(rect.right() - right_room, rect.bottom()));
            let row_id = Id::unique("launcher-me-row");
            let row_resp = ui.interact(whole, row_id, Sense::click()).on_hover_cursor(CursorIcon::PointingHand).on_hover_text(tr("Your profile"));
            let row_hover = anim::toggle(&ctx, row_id.with("hover"), row_resp.hovered(), Spring::SNAPPY);
            if row_hover > 0.01 {
                p.rect_filled(whole.shrink(2.0), theme::radius(12.0), theme::white(0.05 * row_hover));
            }
            let picture = state.picture(&me.look.icon);
            let frame = state.picture(&me.look.icon_frame);
            // What is on its way to VRChat shows at once.
            let mut shown = me.clone();
            shown.status = super::mine::shown_status(state, me);
            shown.status_text = super::mine::shown_text(state, me);
            flying::person(&mut taking, &p, pic, picture.as_ref(), frame.as_ref(), &shown, state.column.ring(column_fill()));
            taking.text(flying::NAME, &p, pos2(text_x, rect.center().y - 9.0), Align2::LEFT_CENTER, &Txt::new(&me.name, 15.0).weight(weight::SEMIBOLD), max_w);
            // Owner, same day: "Make it so I can change my status directly from there": the status line is its menu.
            let line = if shown.status_text.is_empty() { status_name(shown.status).to_string() } else { shown.status_text.clone() };
            let lt = Txt::new(line, 12.0).color(theme::fg_2());
            let lw = widgets::text_size(ui, &lt).x.min((max_w - 34.0).max(40.0));
            let pill = Rect::from_min_size(pos2(text_x - 6.0, rect.center().y + 1.0), vec2(lw + 36.0, 20.0));
            let status_id = Id::unique("launcher-me-status");
            let status_resp = ui.interact(pill, status_id, Sense::click()).on_hover_cursor(CursorIcon::PointingHand).on_hover_text(tr("Change your status"));
            let lit = anim::toggle(&ctx, status_id.with("hover"), status_resp.hovered() || state.mine.status_open(), Spring::SNAPPY);
            p.rect_filled(pill, theme::radius(10.0), theme::white(0.04 + 0.08 * lit));
            p.circle_filled(pos2(pill.left() + 11.0, pill.center().y), 4.0, super::status_color(shown.status));
            widgets::text_truncated(&p, pos2(pill.left() + 21.0, pill.center().y), Align2::LEFT_CENTER, &lt, lw);
            widgets::icon(&p, pos2(pill.right() - 9.0, pill.center().y + 0.5), icons::CARET_DOWN, 10.0, theme::mix(theme::fg_4(), theme::fg_2(), lit));
            widgets::note_control(&ctx, tr("Change your status"), pill, true);
            taking.done(&p);
            if widgets::activated(&status_resp) {
                state.mine.open_status(pill, clock);
            } else if widgets::activated(&row_resp) {
                state.open_profile(&ctx, &me.id, rect);
                state.act(cx, clock, Action::OpenProfile { id: me.id.clone() });
            }
        }
        None => {
            taking.done(&p);
            p.circle_filled(pic.center(), 21.0, theme::control());
            widgets::icon(&p, pic.center(), icons::USER, 19.0, theme::fg_3());
            widgets::text(&p, pos2(text_x, rect.center().y - 9.0), Align2::LEFT_CENTER, &Txt::new(orbiters_ui::retro::caps(tr("Friends")), 15.0).weight(weight::SEMIBOLD));
            let line = if state.data.loading { tr("Reading your friends…").to_string() } else { through_line(ui.ctx(), state).unwrap_or_else(|| "VRChat".into()) };
            widgets::text_truncated(&p, pos2(text_x, rect.center().y + 11.0), Align2::LEFT_CENTER, &Txt::new(line, 12.0).color(theme::fg_3()), max_w);
        }
    }
    let mut x = rect.right() - 20.0;
    if drawer {
        let close = Rect::from_center_size(pos2(x, rect.center().y), vec2(32.0, 32.0));
        if widgets::activated(&widgets::IconButton::new(icons::X, orbiters_i18n::mark("Close")).size(32.0, 15.0).id_salt("launcher-drawer-close").show_at(ui, close)) {
            state.drawer = None;
        }
        x -= 36.0;
    }
    if matches!(states::live(&state.data), states::Live::SignedIn) {
        let refresh = Rect::from_center_size(pos2(x, rect.center().y), vec2(32.0, 32.0));
        if widgets::activated(&widgets::IconButton::new(icons::ARROW_CLOCKWISE, orbiters_i18n::mark("Read again")).size(32.0, 15.0).id_salt("launcher-refresh").show_at(ui, refresh)) {
            state.act(cx, clock, Action::Refresh);
            // The own profile and its lists are read again too.
            state.mine.read_again();
            state.mine_listed.clear();
        }
        x -= 36.0;
    }
    // Notifications: every friend alert, the assistant's and the friend menu's, to switch off or delete; how many are on.
    let bell = Rect::from_center_size(pos2(x, rect.center().y), vec2(32.0, 32.0));
    crate::pages::friend_alerts::bell(ui, cx, bell);
    crate::pages::friend_alerts::show(ui, cx, state);
    super::mine::status_popover(ui, cx, state);
}

/// The Friends header's line while the list is VRCX's or VRCNext's copy (stream V): "Through VRCX", and how old it is only
/// when that app stopped writing.
pub(super) fn through_line(ctx: &egui::Context, state: &State) -> Option<String> {
    let orbiters_core::launcher::Source::Database { app, read_at, following, .. } = state.data.source else { return None };
    let app = states::app_name(app);
    Some(if following {
        orbiters_i18n::tr!("Through {app}", app = app)
    } else {
        orbiters_i18n::tr!("Through {app} · as of {when}", app = app, when = super::super::ago(ctx, read_at.max(0) as u64, state.now().max(0) as u64))
    })
}

/// Connected through VRCX or VRCNext: no card, one quiet line of what signing in to VRChat in N4N0 would add, and a small
/// way to do it. Returns where the next part starts.
/// What the friends card says before there are friends: where VRChat runs as on Windows, VRCX, VRCX-0 and VRCNext beside it
/// give their copy; a Mac has none of them (batch 1221 UI pass).
fn no_friends_yet() -> &'static str {
    if orbiters_core::here::HERE.vrchat_runs {
        tr("Sign in to VRChat in N4N0, or keep VRCX, VRCX-0 or VRCNext on this computer: N4N0 reads their copy.")
    } else {
        tr("Sign in to VRChat in Orbiters to see your friends here.")
    }
}

fn connected_line(ui: &mut Ui, cx: &mut Cx, inner: Rect, y: f32, ended: bool) -> f32 {
    let p = ui.painter().clone();
    let b = widgets::Button::new(tr_ctx("sign in to VRChat, short", "Sign in")).variant(widgets::Variant::Ghost).size(widgets::Size::Sm).id_salt("launcher-connected-sign-in");
    let bw = b.desired_width(ui);
    let text = if ended {
        tr("Your VRChat session in N4N0 ended: sign in again to send invites, requests and boops from here.")
    } else {
        tr("Signing in to VRChat in N4N0 adds invites, requests and boops from here.")
    };
    // Whole, on as many lines as the column needs (a narrow column never cuts it).
    let left = inner.left() + 2.0;
    let room = inner.width() - 4.0 - 22.0 - bw - 6.0;
    let galley = p.layout_job(Txt::new(text, 12.0).color(theme::fg_3()).line_height(16.0).job(room));
    let row = Rect::from_min_size(pos2(left, y), vec2(inner.width() - 4.0, (galley.size().y + 12.0).max(30.0)));
    widgets::icon(&p, pos2(row.left() + 10.0, row.top() + 6.0 + 8.0), icons::INFO, 13.0, theme::fg_3());
    p.galley(pos2(row.left() + 22.0, row.center().y - galley.size().y * 0.5), galley, theme::fg_3());
    if b.show_at(ui, Rect::from_min_size(pos2(row.right() - bw, row.center().y - 14.0), vec2(bw, 28.0))).clicked() {
        cx.go = Some(super::super::Go::VrchatAccount);
    }
    y + row.height() + 6.0
}

/// What needs the VRChat sign-in, said once at the head of the list, with the way to sign in. Returns where the next
/// part starts.
pub(super) fn sign_in_note(ui: &mut Ui, cx: &mut Cx, state: &mut State, inner: Rect, y: f32) -> f32 {
    // r21: a saved session being restored, or signed in with its list on the way: said quietly, no sign-in offered.
    let vrchat = cx.snap.vrchat_login.presence();
    if vrchat != crate::controller::vrchat_login::Presence::SignedOut && states::live(&state.data) != states::Live::SignedIn {
        let name = cx.snap.vrchat_login.shown_user().map(|u| u.display_name.clone()).filter(|n| !n.trim().is_empty());
        let text = match (vrchat, name) {
            (crate::controller::vrchat_login::Presence::SignedIn, _) => tr("Reading your friends from VRChat…").to_string(),
            _ if cx.snap.account.unreadable => cx.snap.account.connecting().to_string(),
            // Sync 1130 S: another of the member's devices gives its sign-in.
            _ if cx.snap.vrchat_login.connecting_from().is_some() => cx.snap.vrchat_login.connecting_from().unwrap_or_default(),
            (_, Some(name)) => orbiters_i18n::tr!("Connecting to VRChat as {name}…", name = name),
            (_, None) => tr("Connecting to VRChat…").to_string(),
        };
        let row = Rect::from_min_size(pos2(inner.left() + 2.0, y), vec2(inner.width() - 4.0, 36.0));
        let p = ui.painter().clone();
        widgets::frame(&p, row, 12.0, theme::white(0.04));
        orbiters_ui::feedback::spinner(&p, pos2(row.left() + 18.0, row.center().y), 6.0, 2.0, theme::fg_3());
        widgets::text_truncated(&p, pos2(row.left() + 34.0, row.center().y), Align2::LEFT_CENTER, &Txt::new(&text, 12.5).color(theme::fg_2()), row.width() - 44.0);
        return y + row.height() + 10.0;
    }
    // VRChat ended the session (it expired, or was signed out elsewhere): said as that, with whose it was (batch 1129 B).
    let login = &cx.snap.vrchat_login;
    let ended = (vrchat == crate::controller::vrchat_login::Presence::SignedOut && login.known.is_some() && login.recovery == crate::controller::vrchat_login::Recovery::None)
        .then(|| login.error.clone())
        .flatten();
    if states::live(&state.data) == states::Live::SignedIn {
        return match &login.through {
            Some(through) if through.live => {
                let line = orbiters_i18n::tr!("Through {device}", device = through.name);
                widgets::text_truncated(&ui.painter().clone(), pos2(inner.left() + 2.0, y + 7.0), Align2::LEFT_CENTER, &Txt::new(&line, 12.0).color(theme::fg_3()), inner.width() - 4.0);
                y + 20.0
            }
            _ => y,
        };
    }
    // Stream V: VRCX or VRCNext follows VRChat here: the list is live as their files; one quiet line instead of the card.
    if states::connected(&state.data).is_some() {
        return connected_line(ui, cx, inner, y, ended.is_some());
    }
    let text = match (states::live(&state.data), &state.data.source) {
        (states::Live::SignedIn, _) => return y,
        (_, _) if ended.is_some() => (tr("Your VRChat session ended").to_string(), ended.unwrap_or_default()),
        (states::Live::Copy, orbiters_core::launcher::Source::Database { app, read_at, .. }) => {
            let app = states::app_name(*app);
            let when = super::super::ago(ui.ctx(), (*read_at).max(0) as u64, state.now().max(0) as u64);
            (
                orbiters_i18n::tr!("From {app}'s copy, {when}", app = app, when = when),
                tr("Live status, invites and boops need your VRChat sign-in.").to_string(),
            )
        }
        _ => (tr("Your friends will show here").to_string(), no_friends_yet().to_string()),
    };
    let w = inner.width() - 4.0;
    let body = Txt::new(&text.1, 12.0).color(theme::fg_2()).line_height(16.0);
    let galley = ui.painter().layout_job(body.job(w - 28.0));
    let h = 14.0 + 18.0 + galley.size().y + 12.0 + 32.0 + 12.0;
    let card = Rect::from_min_size(pos2(inner.left() + 2.0, y), vec2(w, h));
    let p = ui.painter().clone();
    widgets::frame(&p, card, 14.0, theme::alpha(theme::BLUE, 0.1));
    paint::stroke_squircle(&p, card, theme::squircle(14.0), egui::Stroke::new(1.0, theme::alpha(theme::BLUE, 0.22)));
    widgets::icon(&p, pos2(card.left() + 22.0, card.top() + 23.0), icons::INFO, 15.0, theme::BLUE);
    widgets::text_truncated(&p, pos2(card.left() + 36.0, card.top() + 23.0), Align2::LEFT_CENTER, &Txt::new(&text.0, 13.0).weight(weight::SEMIBOLD), w - 48.0);
    p.galley(pos2(card.left() + 14.0, card.top() + 14.0 + 18.0 + 4.0), galley, theme::fg_2());
    let button = Rect::from_min_size(pos2(card.left() + 14.0, card.bottom() - 12.0 - 32.0), vec2(0.0, 32.0));
    let b = widgets::Button::new(tr("Sign in to VRChat")).icon(icons::SIGN_IN).variant(widgets::Variant::Primary).size(widgets::Size::Sm).id_salt("launcher-sign-in");
    let bw = b.desired_width(ui);
    if b.show_at(ui, Rect::from_min_size(button.min, vec2(bw, 32.0))).clicked() {
        cx.go = Some(super::super::Go::VrchatAccount);
    }
    y + h + 10.0
}

/// What was received, as its row draws it.
enum Got {
    Boop { id: String, from: String, name: String, icon: String, at: i64, emoji: Option<String> },
    Request { id: String, name: String, icon: String, at: i64 },
}

/// The boop or invite request `id` received.
fn got(state: &State, id: &str) -> Option<Got> {
    if let Some(b) = state.data.boops.iter().find(|b| b.id == id) {
        return Some(Got::Boop { id: b.id.clone(), from: b.from_id.clone(), name: b.from_name.clone(), icon: b.from_icon.clone(), at: b.received_at, emoji: b.emoji.clone() });
    }
    state.data.invites.iter().find(|i| i.id == id && i.kind == InviteKind::Request).map(|i| Got::Request { id: i.id.clone(), name: i.from_name.clone(), icon: i.from_icon.clone(), at: i.received_at })
}

/// How long ago a boop came, short enough to stand whole under its sender's name (batch 1203): "now", "2 min", "3 h", "yesterday",
/// "4 d", then its date ("12 Oct") beyond a week.
pub(super) fn boop_age(at: i64, now: i64) -> String {
    let seconds = (now - at).max(0);
    match seconds {
        0..60 => tr("now").into(),
        60..3600 => orbiters_i18n::tr!("{minutes} min", minutes = seconds / 60),
        3600..86_400 => orbiters_i18n::tr!("{hours} h", hours = seconds / 3600),
        86_400..172_800 => tr("yesterday").into(),
        172_800..604_800 => orbiters_i18n::tr!("{days} d", days = seconds / 86_400),
        _ => {
            let date = time::OffsetDateTime::from_unix_timestamp(at).unwrap_or(time::OffsetDateTime::UNIX_EPOCH);
            const MONTHS: [&str; 12] = [
                orbiters_i18n::mark("Jan"), orbiters_i18n::mark("Feb"), orbiters_i18n::mark("Mar"), orbiters_i18n::mark("Apr"), orbiters_i18n::mark("May"), orbiters_i18n::mark("Jun"),
                orbiters_i18n::mark("Jul"), orbiters_i18n::mark("Aug"), orbiters_i18n::mark("Sep"), orbiters_i18n::mark("Oct"), orbiters_i18n::mark("Nov"), orbiters_i18n::mark("Dec"),
            ];
            orbiters_i18n::tr!("{day} {month}", day = date.day(), month = tr(MONTHS[date.month() as usize - 1]))
        }
    }
}

/// Over two or more received rows, as a section's header says its name and count: what they are, how many; and at its right end
/// (batch 1203, Enzo: "add a small 'dismiss all' button here") "Dismiss all" when they are all boops, "Dismiss boops" when invite
/// requests are among them (theirs is hidden at VRChat, which Undo could not take back: each keeps its own cross).
fn got_head(ui: &mut Ui, cx: &mut Cx, state: &mut State, rect: Rect, count: usize, boops: usize, clock: f64) {
    if boops > 0 {
        let label = if boops == count { tr("Dismiss all") } else { tr("Dismiss boops") };
        let w = widgets::text_size(ui, &Txt::new(label, 11.5).weight(weight::SEMIBOLD)).x + 22.0;
        let at = Rect::from_min_size(pos2(rect.right() - 6.0 - w, rect.center().y - 12.0), vec2(w, 24.0));
        let pressed = widgets::Button::new(label).variant(widgets::Variant::Ghost).size(widgets::Size::Sm).width(w).id_salt("launcher-dismiss-all").show_at(ui, at);
        if widgets::activated(&pressed) {
            let ids = state.listed_boops();
            if !ids.is_empty() {
                state.act(cx, clock, Action::DismissBoops { ids });
            }
        }
    }
    let reserve = if boops > 0 { widgets::text_size(ui, &Txt::new(if boops == count { tr("Dismiss all") } else { tr("Dismiss boops") }, 11.5).weight(weight::SEMIBOLD)).x + 30.0 } else { 0.0 };
    got_title(ui, rect, count, boops, reserve);
}

/// "Dismiss all" just put `count` boops away: said where they were, with Undo for a few seconds (batch 1203: undone rather than asked
/// first, since it can be).
fn undone(ui: &mut Ui, cx: &mut Cx, state: &mut State, rect: Rect, count: usize, clock: f64) {
    let p = ui.painter().clone();
    let cy = rect.center().y + 1.0;
    widgets::icon(&p, pos2(rect.left() + 16.0, cy), icons::CHECK, 13.0, theme::fg_3());
    let words = orbiters_i18n::tr_n("{count} boop dismissed", "{count} boops dismissed", count as u64);
    let label = tr("Undo");
    let w = widgets::text_size(ui, &Txt::new(label, 11.5).weight(weight::SEMIBOLD)).x + 22.0;
    widgets::text_truncated(&p, pos2(rect.left() + 29.0, cy), Align2::LEFT_CENTER, &Txt::new(words, 12.5).weight(weight::SEMIBOLD).color(theme::fg_2()), rect.width() - 50.0 - w);
    let at = Rect::from_min_size(pos2(rect.right() - 6.0 - w, rect.center().y - 12.0), vec2(w, 24.0));
    let pressed = widgets::Button::new(label).variant(widgets::Variant::Secondary).size(widgets::Size::Sm).width(w).id_salt("launcher-undo-dismiss").show_at(ui, at);
    if widgets::activated(&pressed) {
        let ids = state.undo_ids();
        if !ids.is_empty() {
            state.act(cx, clock, Action::UndoDismiss { ids });
        }
    }
}

/// The heading's words: what they are, how many.
fn got_title(ui: &Ui, rect: Rect, count: usize, boops: usize, reserve: f32) {
    let title = match boops {
        b if b == count => tr("Boops"),
        0 => tr("Invite requests"),
        _ => tr("Boops and invite requests"),
    };
    let p = ui.painter();
    let cy = rect.center().y + 1.0;
    widgets::icon(p, pos2(rect.left() + 16.0, cy), icons::HAND_WAVING, 13.0, theme::accent());
    let t = widgets::text_truncated(p, pos2(rect.left() + 29.0, cy), Align2::LEFT_CENTER, &Txt::new(title, 12.5).weight(weight::SEMIBOLD), rect.width() - 80.0 - reserve);
    widgets::text(p, pos2(t.right() + 7.0, cy), Align2::LEFT_CENTER, &Txt::new(count.to_string(), 11.5).weight(weight::MEDIUM).color(theme::fg_3()));
}

/// One received row at `rect`: who, what and when; Boop back on a boop; its put-away cross.
fn got_row(ui: &mut Ui, cx: &mut Cx, state: &mut State, rect: Rect, g: &Got, clock: f64, now: i64) {
    let p = ui.painter().clone();
    let accent = matches!(g, Got::Boop { .. });
    widgets::frame(&p, rect, 14.0, if accent { theme::alpha(theme::accent(), 0.09) } else { theme::surface_soft() });
    let (name, icon, at, id) = match g {
        Got::Boop { name, icon, at, id, .. } | Got::Request { name, icon, at, id } => (name.clone(), icon.clone(), *at, id.clone()),
    };
    let pic = Rect::from_center_size(pos2(rect.left() + 24.0, rect.center().y), vec2(30.0, 30.0));
    let texture = state.picture(&icon);
    widgets::avatar(&p, pic, texture.as_ref(), &name);
    if accent {
        // A little hand on the picture's corner says what this is at a glance.
        let c = pic.right_bottom() - vec2(3.0, 3.0);
        p.circle_filled(c, 9.0, theme::ink_900());
        widgets::icon(&p, c, icons::HAND_WAVING, 11.0, theme::accent());
    }
    // A boop says how long ago it came, whole (batch 1203, Enzo: "We don't need to have 'Booped you' here and it hides how old the
    // boop is": the heading and the hand say it is a boop); a request still says what it asks.
    let what = tr("asks for an invite");
    let x = pic.right() + 10.0;
    // Boop back as wide as its words in the language.
    let back_w = pill_width(ui, tr("Boop back")).max(92.0);
    let room = rect.right() - x - if accent { back_w + 46.0 } else { 40.0 };
    widgets::text_truncated(&p, pos2(x, rect.center().y - 8.0), Align2::LEFT_CENTER, &Txt::new(&name, 13.0).weight(weight::SEMIBOLD), room);
    if let Got::Boop { emoji, .. } = g {
        if let Some(wait) = orbiters_ui::format::relative_time_changes_in(at.max(0) as u64, now.max(0) as u64) {
            ui.ctx().request_repaint_after(super::super::after_seconds(wait));
        }
        let mut left = x;
        if let Some(e) = emoji {
            widgets::icon(&p, pos2(left + 6.0, rect.center().y + 9.0), emoji_icon(e), 12.0, theme::accent());
            left += 17.0;
        }
        widgets::text(&p, pos2(left, rect.center().y + 9.0), Align2::LEFT_CENTER, &Txt::new(boop_age(at, now), 11.5).weight(weight::MEDIUM).color(theme::fg_3()));
    } else {
        let when = super::super::ago(ui.ctx(), at.max(0) as u64, now.max(0) as u64);
        widgets::text_truncated(&p, pos2(x, rect.center().y + 9.0), Align2::LEFT_CENTER, &Txt::new(format!("{what} · {when}"), 11.5).color(theme::fg_3()), room);
    }
    let close = Rect::from_center_size(pos2(rect.right() - 20.0, rect.center().y), vec2(28.0, 28.0));
    if widgets::activated(&widgets::IconButton::new(icons::X, orbiters_i18n::mark("Dismiss")).size(28.0, 13.0).id_salt(("launcher-got-x", &id)).show_at(ui, close)) {
        state.act(cx, clock, Action::Dismiss { id: id.clone() });
    }
    if let Got::Boop { from, .. } = g {
        let friend = state.data.friend(from).cloned();
        let reach = match &friend {
            Some(f) => states::boop(&state.data, f, state.booped.get(from).map(|b| b.0), clock, now),
            None if state.data.possible.boop => Reach::Ready,
            None if state.data.kept.is_some() => Reach::Waiting,
            None if state.data.elsewhere => Reach::Elsewhere(state.data.elsewhere_why()),
            None => Reach::SignIn,
        };
        let at = Rect::from_min_size(pos2(close.left() - 4.0 - back_w, rect.center().y - 15.0), vec2(back_w, 30.0));
        if reach_pill(ui, at, ("launcher-boop-back", from.as_str()), reach, icons::HAND_WAVING, tr("Boop back"), state.booped.get(from).map(|b| b.0), clock) {
            state.act(cx, clock, Action::Boop { to: from.clone(), emoji: None });
            state.act(cx, clock, Action::Dismiss { id: id.clone() });
        }
    }
}

/// A pill for something that reaches a person: its label while it can be pressed, "Sent" a moment after, the
/// seconds left while it cools down; nothing for what is not possible now. Returns whether it was pressed.
#[allow(clippy::too_many_arguments)]
pub(super) fn reach_pill(ui: &mut Ui, rect: Rect, salt: (&str, &str), reach: Reach, glyph: &str, label: &str, sent_at: Option<f64>, clock: f64) -> bool {
    reach_pill_why(ui, rect, salt, reach, glyph, label, sent_at, clock, (None, false))
}

/// Why a friend cannot be joined or asked from VRCX's / VRCNext's copy (stream V round 2): their instance takes only
/// people invited (or a group's members), or the place is not known; asking needs the sign-in.
pub(super) fn copy_reason(friend: &Friend) -> &'static str {
    use orbiters_core::launcher::InstanceAccess;
    match &friend.whereabouts {
        Whereabouts::World(p) if matches!(p.access, InstanceAccess::Invite | InstanceAccess::InvitePlus) => {
            tr("Their instance takes only invited people: asking them for an invite needs your VRChat sign-in in N4N0.")
        }
        Whereabouts::World(p) if matches!(p.access, InstanceAccess::Group | InstanceAccess::GroupPlus) => {
            tr("Their group instance takes its members (or their friends) as VRChat checks: asking for an invite needs your VRChat sign-in in N4N0.")
        }
        Whereabouts::World(p) if p.access == InstanceAccess::Friends => tr("Their instance takes only the owner's friends: asking for an invite needs your VRChat sign-in in N4N0."),
        Whereabouts::Private => tr("They are in a private instance: asking them for an invite needs your VRChat sign-in in N4N0."),
        _ => tr("Needs your VRChat sign-in in N4N0 (Settings, VRChat account)."),
    }
}

/// [`reach_pill`], with what a greyed pill says on hover when it needs the sign-in, and whether it is the quiet one: beside the one
/// that is meant first.
#[allow(clippy::too_many_arguments)]
pub(super) fn reach_pill_why(ui: &mut Ui, rect: Rect, salt: (&str, &str), reach: Reach, glyph: &str, label: &str, sent_at: Option<f64>, clock: f64, (why, quiet): (Option<&str>, bool)) -> bool {
    let id = Id::unique(salt);
    match reach {
        Reach::NotNow => false,
        // A copy (VRCX / VRCNext): there, greyed, and why on hover (stream V: never a dead button).
        Reach::SignIn | Reach::Elsewhere(_) => {
            let why = if let Reach::Elsewhere(why) = reach { Some(why) } else { why };
            let p = ui.painter();
            p.rect_filled(rect, theme::radius(rect.height() * 0.5), theme::white(0.05));
            pill_content(p, rect, glyph, label, theme::fg_4());
            ui.interact(rect, id.with("sign-in"), Sense::hover()).on_hover_text(why.unwrap_or(tr("Needs your VRChat sign-in in N4N0 (Settings, VRChat account).")));
            false
        }
        Reach::Waiting => {
            let p = ui.painter();
            p.rect_filled(rect, theme::radius(rect.height() * 0.5), theme::white(0.07));
            pill_content(p, rect, glyph, label, theme::fg_3());
            false
        }
        Reach::Ready => {
            let resp = ui.interact(rect, id, Sense::click());
            let pressed = widgets::pressed_fresh(&resp);
            widgets::note_control(ui.ctx(), label, rect, true);
            let hover = anim::toggle(ui.ctx(), id.with("hover"), resp.hovered(), Spring::SNAPPY);
            let down = anim::toggle(ui.ctx(), id.with("down"), resp.is_pointer_button_down_on(), Spring::SNAPPY);
            let r = Rect::from_center_size(rect.center(), rect.size() * (1.0 - 0.05 * down));
            let p = ui.painter();
            let (fill, ink) = if quiet { (theme::white(0.08 + 0.06 * hover), theme::fg()) } else { (theme::mix(theme::accent(), theme::accent_hover(), hover), theme::on_accent()) };
            p.rect_filled(r, theme::radius(r.height() * 0.5), fill);
            pill_content(p, r, glyph, label, ink);
            resp.on_hover_cursor(CursorIcon::PointingHand);
            pressed
        }
        Reach::Sent => {
            // The press lands: the pill fills with a light green and its check pops in.
            let t = sent_at.map_or(1.0, |at| ((clock - at) / 0.35).clamp(0.0, 1.0) as f32);
            let p = ui.painter();
            p.rect_filled(rect, theme::radius(rect.height() * 0.5), theme::alpha(theme::accent(), 0.16));
            let pop = 1.0 + 0.25 * (1.0 - t) * (t * std::f32::consts::PI).sin();
            let r = Rect::from_center_size(rect.center(), rect.size() * pop.min(1.08));
            pill_content(p, r, icons::CHECK, tr_ctx("sent", "Sent"), theme::OK);
            if t < 1.0 {
                ui.ctx().request_repaint();
            }
            super::super::frame_in(ui.ctx(), sent_at.map_or(0.0, |at| states::SENT_FOR - (clock - at)));
            false
        }
        Reach::Cooling(left) => {
            let p = ui.painter();
            p.rect_filled(rect, theme::radius(rect.height() * 0.5), theme::white(0.05));
            pill_content(p, rect, icons::HOURGLASS_MEDIUM, &orbiters_i18n::tr!("{n} s", n = left), theme::fg_3());
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(1000));
            let resp = ui.interact(rect, id.with("cool"), Sense::hover());
            resp.on_hover_text(orbiters_i18n::tr!("Again in {n} s", n = left));
            false
        }
    }
}

fn pill_content(p: &egui::Painter, r: Rect, glyph: &str, label: &str, color: Color32) {
    let txt = Txt::new(orbiters_ui::retro::caps(label), 12.5).weight(weight::SEMIBOLD).color(color);
    let w = p.layout_job(txt.job(f32::INFINITY)).size().x + 20.0;
    let x = r.center().x - w * 0.5;
    widgets::icon(p, pos2(x + 7.0, r.center().y), glyph, 14.0, color);
    widgets::text(p, pos2(x + 20.0, r.center().y), Align2::LEFT_CENTER, &txt);
}

/// How wide a pill with this label is.
pub(super) fn pill_width(ui: &Ui, label: &str) -> f32 {
    widgets::text_size(ui, &Txt::new(orbiters_ui::retro::caps(label), 12.5).weight(weight::SEMIBOLD)).x + 20.0 + 26.0
}

/// The round boop button: one press boops; its hand waves and little hearts burst from it.
pub(super) fn boop_button(ui: &mut Ui, center: egui::Pos2, size: f32, salt: (&str, &str), reach: Reach, booped: Option<(f64, Option<String>)>, clock: f64) -> bool {
    let id = Id::unique(salt);
    let rect = Rect::from_center_size(center, vec2(size, size));
    let ctx = ui.ctx().clone();
    let mut pressed = false;
    let (fill, fg) = match reach {
        Reach::Ready => {
            let resp = ui.interact(rect, id, Sense::click());
            pressed = widgets::pressed_fresh(&resp);
            widgets::note_control(&ctx, orbiters_i18n::mark("Boop"), rect, true);
            let hover = anim::toggle(&ctx, id.with("hover"), resp.hovered(), Spring::SNAPPY);
            resp.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(tr("Boop"));
            (theme::mix(theme::white(0.1), theme::alpha(theme::accent(), 0.3), hover), theme::mix(theme::fg(), theme::accent(), hover))
        }
        Reach::Sent => (theme::alpha(theme::OK, 0.2), theme::OK),
        Reach::Cooling(left) => {
            let resp = ui.interact(rect, id.with("cool"), Sense::hover());
            resp.on_hover_text(orbiters_i18n::tr!("Boop again in {n} s", n = left));
            ctx.request_repaint_after(std::time::Duration::from_millis(1000));
            (theme::white(0.05), theme::fg_4())
        }
        Reach::Waiting => (theme::white(0.05), theme::fg_4()),
        Reach::SignIn | Reach::Elsewhere(_) => {
            let why = if let Reach::Elsewhere(why) = reach { why } else { tr("Boops need your VRChat sign-in in N4N0 (Settings, VRChat account).") };
            ui.interact(rect, id.with("sign-in"), Sense::hover()).on_hover_text(why);
            (theme::white(0.04), theme::fg_4())
        }
        Reach::NotNow => return false,
    };
    let p = ui.painter().clone();
    let since = booped.as_ref().map(|b| clock - b.0).filter(|t| *t < states::BOOP_FOR);
    let squash = since.map_or(0.0, |t| (1.0 - (t / 0.3).min(1.0)) as f32);
    p.circle_filled(center, size * 0.5 * (1.0 - 0.12 * squash), fill);
    let wave = since.map_or(0.0, |t| ((t * 28.0).sin() * (1.0 - t / states::BOOP_FOR)) as f32);
    widgets::icon(&p, center + vec2(2.5 * wave, -1.0 * wave.abs()), icons::HAND_WAVING, size * 0.5, fg);
    if let (Some(t), Some((_, emoji))) = (since, booped.as_ref()) {
        burst(&p, center, (t / states::BOOP_FOR) as f32, emoji.as_deref());
        ctx.request_repaint();
    }
    pressed
}

/// Little hearts (or the emoji sent) rising from a boop and fading.
pub(super) fn burst(p: &egui::Painter, center: egui::Pos2, t: f32, emoji: Option<&str>) {
    let glyph = emoji.map_or(icons::HEART, emoji_icon);
    let e = anim::ease::out_cubic(t);
    for k in 0..7 {
        let a = -std::f32::consts::FRAC_PI_2 + (k as f32 - 3.0) * 0.42;
        let reach = 18.0 + 22.0 * e + (k % 2) as f32 * 6.0 * e;
        let at = center + egui::Vec2::angled(a) * reach - vec2(0.0, 6.0 * e);
        let fade = (1.0 - t).powf(1.4);
        let color = if k % 3 == 0 { theme::alpha(theme::REC, fade) } else { theme::alpha(theme::accent(), fade) };
        let mut q = p.clone();
        q.set_opacity(fade);
        orbiters_ui::widgets::icon_fill(&q, at, glyph, 9.0 + 3.0 * (k % 3) as f32 * (1.0 - t), color);
    }
}

/// An icon for a boop's emoji when it has no picture: the sample's glyphs and VRChat's usual ones, a sparkle for the rest.
pub(super) fn emoji_icon(id_or_glyph: &str) -> &'static str {
    match id_or_glyph {
        // VRChat's default emoji ids (`launcher_feed::boop_emojis`) and the sample's.
        "👋" | "sample_0" | "wave" | "default_hand_wave" => icons::HAND_WAVING,
        "💖" | "❤️" | "sample_1" | "heart" | "love" | "default_heart" => icons::HEART,
        "😊" | "default_smile" => icons::SMILEY,
        "😺" | "🐱" | "😂" | "sample_2" | "cat" | "default_laugh" => icons::SMILEY_WINK,
        "🎉" | "sample_3" | "confetti" | "party" | "default_confetti" => icons::CONFETTI,
        "🎵" | "default_music_note" => icons::MUSIC_NOTES,
        _ => icons::SPARKLE,
    }
}

/// The list's sections and people, only the rows in view drawn.
pub(super) fn list(ui: &mut Ui, cx: &mut Cx, state: &mut State, rect: Rect, clock: f64) {
    state.undo_shown = state.undo_count(clock);
    if state.undo_shown.is_some() {
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(250));
    }
    // Someone about to press a row finds it where it is: what changes meanwhile is shown once the pointer leaves or rests.
    let (over, moved) = ui.ctx().input(|i| {
        let over = i.pointer.hover_pos().is_some_and(|p| rect.contains(p));
        (over, i.pointer.delta() != egui::Vec2::ZERO || i.smooth_scroll_delta != egui::Vec2::ZERO || i.pointer.any_down())
    });
    let hold = state.point(over && !super::modal::covers(ui.ctx()), moved, clock);
    let jump = state.refresh_rows(&cx.snap.social.play_intents.received, hold);
    if let Some(since) = state.pointing.filter(|_| state.waiting) {
        super::super::frame_in(ui.ctx(), (since + super::STILL - clock).max(0.0) + 0.02);
    }
    let mut child = ui.new_child(UiBuilder::new().max_rect(rect).id_salt("launcher-list"));
    child.set_clip_rect(rect.intersect(ui.clip_rect()));
    if state.rows.is_empty() {
        empty(&mut child, state, rect);
        return;
    }
    let mut area = egui::ScrollArea::vertical().id_salt("launcher-list-scroll").auto_shrink([false, false]);
    if let Some(y) = jump {
        // (Where the row under the pointer is kept, what went from above the list is counted too.)
        area = area.vertical_scroll_offset((y + state.pointed.map_or(0.0, |top| rect.top() - top)).max(0.0));
    }
    let output = area.show_viewport(&mut child, |ui, viewport| {
        let total = *state.tops.last().unwrap_or(&0.0) + 8.0;
        let width = ui.available_width();
        ui.set_min_size(vec2(width, total));
        let origin = ui.max_rect().min;
        let range = list::visible(&state.tops, viewport.min.y, viewport.max.y);
        // The ground under each group of friends who are in one instance, whole behind its rows.
        let mut i = range.start;
        while i < range.end {
            let Some((from, to)) = tied(&state.rows, i) else {
                i += 1;
                continue;
            };
            let ground = Rect::from_min_max(origin + vec2(4.0, state.tops[from] + 2.0), origin + vec2(width - 4.0, state.tops[to] - 3.0));
            ui.painter().rect_filled(ground, theme::radius(16.0), theme::white(0.045));
            i = to;
        }
        let shown: Vec<(usize, Row)> = range.map(|i| (i, state.rows[i].clone())).collect();
        for (i, row) in shown {
            let r = Rect::from_min_size(origin + vec2(0.0, state.tops[i]), vec2(width, row.height()));
            match row {
                Row::Header { group, section, name, count, folded } => header(ui, state, r, &group, section, &name, count, folded),
                Row::Person { group, friend, tie } => {
                    // Under the line that names it, where they are is said already (unless they have left it since).
                    let said = tie != Tie::None && tied(&state.rows, i).is_some_and(|(from, _)| match (&state.rows[from], state.data.friends.get(friend)) {
                        (Row::Together { place, .. }, Some(f)) => list::is_at(f, place),
                        _ => false,
                    });
                    person(ui, cx, state, Rect::from_min_size(r.min, vec2(r.width(), list::PERSON_H)), &group, friend, (tie != Tie::None, said), clock);
                }
                Row::Together { group, place, count, elsewhere } => together(ui, cx, state, r, &group, &place, count, &elsewhere),
                Row::GotHead { count, boops } => got_head(ui, cx, state, r, count, boops, clock),
                Row::Undone { count } => undone(ui, cx, state, r, count, clock),
                Row::PlayIntentHead { count } => play_intent_head(ui, r, count),
                Row::PlayIntentRow { row: row_idx, items } => play_intent_row(ui, cx, state, r, row_idx, &items, clock),
                // As wide as a person's card, the gap under it.
                Row::Got { id } => {
                    if let Some(g) = got(state, &id) {
                        let now = state.now();
                        got_row(ui, cx, state, Rect::from_min_size(r.min + vec2(4.0, 2.0), vec2(r.width() - 8.0, list::GOT_H - 6.0)), &g, clock, now);
                    }
                }
            }
        }
    });
    let offset = output.state.clamped_offset().y;
    state.listed = Some((rect, offset));
    let follows = state.coming || state.waiting;
    let pointer = ui.ctx().input(|i| i.pointer.hover_pos()).filter(|p| follows && rect.contains(*p));
    state.anchor = if follows { list::anchor_while_coming(&state.keys, &state.tops, offset, pointer.map(|p| p.y - rect.top())) } else { list::anchor_at(&state.keys, &state.tops, offset) };
    state.pointed = pointer.map(|_| rect.top());
}

/// Of the group of friends in one instance that row `i` is part of: its line, and the row after its last.
fn tied(rows: &[Row], i: usize) -> Option<(usize, usize)> {
    let is_tied = |r: &Row| matches!(r, Row::Person { tie: Tie::With | Tie::Last, .. });
    let from = match rows.get(i)? {
        Row::Together { .. } => i,
        r if is_tied(r) => (0..i).rev().take_while(|k| is_tied(&rows[k + 1])).find(|k| matches!(rows[*k], Row::Together { .. }))?,
        _ => return None,
    };
    let to = from + 1 + rows[from + 1..].iter().take_while(|r| is_tied(r)).count();
    Some((from, to))
}

/// The line over friends who are in the same instance: which one it is (a press opens its world), and how many of them are there;
/// the faces of those who stand in another section, and whether the account is there too.
#[allow(clippy::too_many_arguments)]
fn together(ui: &mut Ui, cx: &mut Cx, state: &mut State, rect: Rect, group: &str, place: &orbiters_core::launcher::Place, count: usize, elsewhere: &[usize]) {
    const FACE: f32 = 18.0;
    let id = Id::unique(("launcher-together", group, &place.world_id, &place.instance_id));
    let r = rect.shrink2(vec2(12.0, 0.0)).translate(vec2(0.0, 1.0));
    let y = r.center().y + 1.0;
    let mut right = r.right() - 4.0;
    let p = ui.painter().clone();
    let people: Vec<Friend> = elsewhere.iter().filter_map(|i| state.data.friends.get(*i)).cloned().collect();

    // Those of another section, from the right.
    if !people.is_empty() {
        let shown = people.len().min(3);
        let w = FACE + (shown as f32 - 1.0) * (FACE - 5.0);
        let faces = Rect::from_min_size(pos2(right - w, y - FACE * 0.5), vec2(w, FACE));
        for (n, f) in people.iter().take(shown).enumerate().rev() {
            let at = Rect::from_min_size(pos2(faces.left() + n as f32 * (FACE - 5.0), faces.top()), vec2(FACE, FACE));
            p.circle_filled(at.center(), FACE * 0.5 + 1.5, state.column.ring(column_fill()));
            let face = state.face(&f.look.icon, &f.id);
            widgets::avatar(&p, at, face.as_ref(), &f.name);
        }
        let names = orbiters_i18n::tr!("Also here: {names}", names = people.iter().map(|f| f.name.as_str()).collect::<Vec<_>>().join(", "));
        ui.interact(faces.expand(3.0), id.with("others"), Sense::hover()).on_hover_text(names);
        right = faces.left() - 8.0;
    }
    let here = crate::controller::social::own_instance(cx.snap).is_some_and(|own| own == format!("{}:{}", place.world_id, place.instance_id));
    let tail = if here { orbiters_i18n::tr!("{n} with you", n = count) } else { orbiters_i18n::tr_n("{count} friend", "{count} friends", count as u64) };
    let mut tail = Txt::new(tail, 11.5).weight(weight::SEMIBOLD).color(if here { theme::accent() } else { theme::fg_2() });

    let mut x = r.left() + 6.0;
    widgets::icon_fill(&p, pos2(x + 6.0, y), icons::USERS_THREE, 13.5, theme::accent());
    x += 20.0;
    // The instance's kind and region end the name, always whole.
    let region = (!place.region.is_empty()).then(|| Txt::new(super::region_tag(&place.region), 9.5).weight(weight::BOLD).tracking(0.04).color(theme::fg_2()));
    let region_w = region.as_ref().map_or(0.0, |t| p.layout_job(t.job(f32::INFINITY)).size().x + 8.0);
    let ends = 20.0 + if region_w > 0.0 { region_w + 6.0 } else { 0.0 };
    let name = if place.world_name.is_empty() { tr("A world").to_string() } else { place.world_name.clone() };
    // Where the world's name would be cut, the number alone says how many they are.
    let name_w = widgets::text_size(ui, &Txt::new(name.clone(), 12.5).weight(weight::SEMIBOLD)).x;
    let mut tail_w = widgets::text_size(ui, &tail).x;
    if !here && x + name_w + ends > right - tail_w - 10.0 {
        tail = Txt::new(count.to_string(), 11.5).weight(weight::SEMIBOLD).color(theme::fg_2());
        tail_w = widgets::text_size(ui, &tail).x;
    }
    widgets::text(&p, pos2(right, y), Align2::RIGHT_CENTER, &tail);
    right -= tail_w + 10.0;
    let link = !place.world_id.is_empty();
    let resp = ui.interact(Rect::from_min_max(pos2(x - 22.0, r.top()), pos2(right, r.bottom())), id, if link { Sense::click() } else { Sense::hover() });
    let ink = if resp.hovered() && link { theme::accent() } else { theme::fg() };

    let named = widgets::text_truncated(&p, pos2(x, y), Align2::LEFT_CENTER, &Txt::new(name, 12.5).weight(weight::SEMIBOLD).color(ink), (right - x - ends).max(30.0));
    let mut x = named.right() + 8.0;
    widgets::icon(&p, pos2(x + 5.0, y), super::access_icon(place.access), 11.5, theme::fg_3());
    x += 16.0;
    if let Some(tag) = region {
        let chip = Rect::from_min_size(pos2(x, y - 7.5), vec2(region_w, 15.0));
        p.rect_filled(chip, theme::radius(4.0), theme::white(0.08));
        widgets::text(&p, chip.center(), Align2::CENTER_CENTER, &tag);
    }
    if link && widgets::activated(&resp.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(tr("Open world details"))) {
        cx.go = Some(super::super::Go::FriendWorld { id: place.world_id.clone(), name: place.world_name.clone() });
    }
}

/// Header above the "Want to play with you" profile-picture grid (batch 1211).
fn play_intent_head(ui: &mut Ui, rect: Rect, count: usize) {
    let p = ui.painter();
    let y = rect.center().y + 2.0;
    let x = rect.left() + 12.0;
    widgets::icon_fill(p, pos2(x + 5.0, y), icons::GAME_CONTROLLER, 12.5, theme::accent());
    let title = Txt::new(tr(crate::play_intent_ui::SECTION_TITLE), 12.5).weight(weight::SEMIBOLD).color(theme::fg_2());
    let t = widgets::text_truncated(p, pos2(x + 17.0, y), Align2::LEFT_CENTER, &title, rect.width() - 60.0);
    widgets::text(p, pos2(t.right() + 7.0, y), Align2::LEFT_CENTER, &Txt::new(count.to_string(), 11.5).weight(weight::MEDIUM).color(theme::fg_3()));
}

/// One row of up to 4 profile pictures in the "Want to play with you" section above the friend list.
fn play_intent_row(ui: &mut Ui, cx: &mut Cx, state: &mut State, rect: Rect, row_idx: usize, items: &[(String, i64)], clock: f64) {
    let ctx = ui.ctx().clone();
    let now = state.now();
    let reduce_motion = cx.snap.settings.reduce_motion;
    let phase = crate::play_intent_ui::phase_from_clock(clock, reduce_motion);
    let pad_x = 8.0;
    let gap = 6.0;
    let cols = list::PLAY_COLS as f32;
    let cell_w = ((rect.width() - 2.0 * pad_x - (cols - 1.0) * gap) / cols).max(52.0);
    let avatar_d = 46.0_f32.min(cell_w - 8.0);
    let avatar_r = avatar_d * 0.5;
    let mut any_animating = false;

    for (col, (id, set_at)) in items.iter().enumerate() {
        let Some(friend) = cx.snap.social.play_intents.received.iter().find(|p| p.vrchat_id == *id).map(|p| list::play_person(&state.data, p)) else { continue };
        let listed = state.data.friend(id).is_some();
        let brightness = orbiters_core::social::play_intent_brightness(*set_at, now);
        if brightness <= 0.0 {
            continue;
        }
        any_animating = true;
        let x = rect.left() + pad_x + col as f32 * (cell_w + gap);
        let cell = Rect::from_min_size(pos2(x, rect.top() + 2.0), vec2(cell_w, rect.height() - 4.0));
        let avatar_c = pos2(cell.center().x, cell.top() + avatar_r + 8.0);
        let avatar_rect = Rect::from_center_size(avatar_c, vec2(avatar_d, avatar_d));
        let x_rect = crate::play_intent_ui::dismiss_cross_rect(avatar_c, avatar_r);

        let forced_hover = state.play_hover.as_deref() == Some(id.as_str());
        let pointer_in_cell = ui.rect_contains_pointer(cell);
        let pointer_in_x = ui.rect_contains_pointer(x_rect);
        let tile_hovered = forced_hover || pointer_in_cell;

        // Interact with the top-right dismiss `×` first when hovered so clicking it never triggers the tile underneath.
        let mut dismissed_clicked = false;
        let mut x_hovered = forced_hover;
        let mut x_pressed = false;
        if tile_hovered {
            let x_resp = ui
                .interact(x_rect, Id::unique(("launcher-play-x", row_idx, id.as_str())), Sense::click())
                .on_hover_cursor(CursorIcon::PointingHand)
                .on_hover_text(tr(crate::play_intent_ui::DISMISS_TOOLTIP));
            x_hovered = x_resp.hovered() || forced_hover;
            x_pressed = x_resp.is_pointer_button_down_on();
            if widgets::activated(&x_resp) {
                dismissed_clicked = true;
                cx.ctl.social(crate::controller::social::Command::PlayIntentDismiss {
                    from: id.clone(),
                    epoch: cx.snap.n4n0.account_epoch,
                });
            }
        }

        let tile_resp = ui
            .interact(cell, Id::unique(("launcher-play-tile", row_idx, id.as_str())), Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand);
        let hovered = tile_hovered || tile_resp.hovered();

        let p = ui.painter().clone();
        let mut taking = if state.picking { Taking::straight() } else { shared::source(&p, Id::unique(("launcher-play", id.as_str())), Some(flying::who(id)), cell) };
        let lit = if hovered { theme::white(0.05) } else { Color32::TRANSPARENT };
        taking.ground(&p, Ground { rect: cell, radius: 12.0, fill: lit, round: true }, |p| {
            p.rect_filled(cell, theme::radius(12.0), lit);
        });
        // Blooming/glowing aura scaled by the 7d full + 30d fade curve.
        crate::play_intent_ui::paint_avatar_bloom(&p, avatar_c, avatar_r, brightness, phase, hovered);

        // Circular avatar faded smoothly with `brightness`.
        let tint = crate::play_intent_ui::avatar_tint(brightness);
        if let Some(tex) = state.face(&friend.look.icon, &friend.id) {
            let uv = super::cover_uv(tex.size_vec2(), avatar_rect.size());
            p.circle_filled(avatar_c, avatar_r, theme::control());
            // (Its tint is how much of it shows.)
            let mut faded = p.clone();
            faded.multiply_opacity(f32::from(tint.a()) / 255.0);
            taking.part(flying::FACE, &faded, |p| {
                paint::circle_texture(p, avatar_rect, tex.id(), uv, Color32::WHITE);
                avatar_rect
            });
        } else {
            let col_bg = widgets::name_color(&friend.name);
            let a = (0.25 + 0.75 * brightness).clamp(0.0, 1.0);
            p.circle_filled(avatar_c, avatar_r, theme::alpha(col_bg, a));
            let initial: String = friend.name.chars().find(|c| c.is_alphanumeric()).map(|c| c.to_uppercase().collect()).unwrap_or_default();
            widgets::text(&p, avatar_c, Align2::CENTER_CENTER, &Txt::new(initial, avatar_r * 0.92).weight(weight::BOLD).color(theme::alpha(Color32::WHITE, a)));
        }

        // Status dot at bottom-right of avatar (none for whom the list does not have yet: where they are is not known).
        let dot_r = 4.5;
        let dot_c = pos2(avatar_c.x + avatar_r * 0.68, avatar_c.y + avatar_r * 0.68);
        let ring = state.column.ring(column_fill());
        if listed {
            taking.part(flying::DOT, &p, |p| {
                p.circle_filled(dot_c, dot_r + 1.8, ring);
                match friend.presence {
                    Presence::InGame => {
                        p.circle_filled(dot_c, dot_r, super::status_color(friend.status));
                    }
                    Presence::Website => {
                        p.circle_stroke(dot_c, dot_r - 1.0, egui::Stroke::new(1.8, super::status_color(friend.status)));
                    }
                    Presence::Offline => {
                        p.circle_stroke(dot_c, dot_r - 1.0, egui::Stroke::new(1.6, theme::fg_4()));
                    }
                }
                Rect::from_center_size(dot_c, egui::Vec2::splat(2.0 * (dot_r + 1.8)))
            });
        }

        // Friend name beneath avatar.
        let name_alpha = (0.42 + 0.58 * brightness).clamp(0.0, 1.0);
        let name_col = theme::alpha(if hovered { theme::fg() } else { theme::fg_2() }, name_alpha);
        taking.text(
            flying::NAME,
            &p,
            pos2(cell.center().x, avatar_rect.bottom() + 12.0),
            Align2::CENTER_CENTER,
            &Txt::new(&friend.name, 11.0).weight(weight::MEDIUM).color(name_col),
            cell.width() - 6.0,
        );

        // Top-right dismiss `×` on hover (mouse) or screenshot stand-in.
        if hovered {
            crate::play_intent_ui::paint_dismiss_cross(&p, x_rect, x_hovered, x_pressed);
            if forced_hover {
                let tip_txt = Txt::new(tr(crate::play_intent_ui::DISMISS_TOOLTIP), 11.0).weight(weight::MEDIUM).color(theme::fg());
                let tw = (widgets::text_size(ui, &tip_txt).x + 16.0).min(rect.width() - 12.0);
                let tx = (x_rect.right() - tw).clamp(rect.left() + 6.0, rect.right() - tw - 6.0);
                let tip_rect = Rect::from_min_size(pos2(tx, x_rect.bottom() + 4.0), vec2(tw, 22.0));
                let over_p = orbiters_ui::front::painter(ui.ctx(), egui::LayerId::new(egui::Order::Tooltip, Id::unique("play-grid-tip")));
                over_p.rect_filled(tip_rect, theme::radius(7.0), theme::ink_950());
                over_p.rect_stroke(tip_rect, theme::radius(7.0), egui::Stroke::new(1.0, theme::white(0.18)), egui::StrokeKind::Inside);
                widgets::text_truncated(&over_p, tip_rect.center(), Align2::CENTER_CENTER, &tip_txt, tw - 12.0);
            }
        }

        taking.done(&p);

        // Clicking anywhere on the tile except the `×` acts identically to clicking the friend's row.
        if !dismissed_clicked && !pointer_in_x && widgets::activated(&tile_resp) {
            if state.picking {
                state.picked = Some(friend.id.clone());
            } else {
                // (Not in the list yet: their window says what is known of them, not nothing.)
                state.open_person(&ctx, cx, &friend.id, &friend.name, cell);
            }
        }
    }

    if any_animating && !reduce_motion && ui.is_rect_visible(rect) {
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(66));
    }
}

fn empty(ui: &mut Ui, state: &State, rect: Rect) {
    let p = ui.painter();
    let c = pos2(rect.center().x, rect.top() + 64.0);
    let (glyph, line) = if state.data.loading {
        (icons::CIRCLE_NOTCH, tr("Reading your friends…").to_string())
    } else if !state.query.trim().is_empty() {
        (icons::MAGNIFYING_GLASS, orbiters_i18n::tr!("Nobody matches “{text}”", text = state.query.trim()))
    } else if state.data.friends.is_empty() && !state.coming && !matches!(state.data.source, orbiters_core::launcher::Source::Nothing) {
        (icons::USERS, tr("No friends yet").to_string())
    } else {
        return;
    };
    widgets::icon(p, c, glyph, 22.0, theme::fg_4());
    widgets::text_truncated(p, pos2(c.x, c.y + 28.0), Align2::CENTER_CENTER, &Txt::new(line, 12.5).color(theme::fg_3()), rect.width() - 32.0);
}

/// A section's header: what it is (the mark the counts line gives it), its name and count; a press folds or opens it
/// (remembered). A favourite group's, inside the favourites, sits indented with its own name.
fn header(ui: &mut Ui, state: &mut State, rect: Rect, group: &str, section: Section, name: &str, count: usize, folded: bool) {
    let id = Id::unique(("launcher-header", group));
    let nested = section.nested();
    let rect = if nested { Rect::from_min_max(pos2(rect.left() + 14.0, rect.top()), rect.max) } else { rect };
    let resp = ui.interact(rect.shrink2(vec2(4.0, 2.0)), id, Sense::click());
    let hover = anim::toggle(ui.ctx(), id.with("hover"), resp.hovered(), Spring::SNAPPY);
    let open = anim::toggle(ui.ctx(), id.with("open"), !folded, Spring::SNAPPY);
    let p = ui.painter();
    if hover > 0.01 {
        p.rect_filled(rect.shrink2(vec2(4.0, 3.0)), theme::radius(10.0), theme::white(0.035 * hover));
    }
    let y = rect.center().y + 2.0;
    let x = rect.left() + 12.0;
    // The same marks as the counts line over the list: filled in the game, a ring on the website.
    let mark = pos2(x + 5.0, y);
    match section {
        Section::Favourites | Section::FavouriteGroup | Section::OtherFavourites => {
            widgets::icon_fill(p, mark, icons::STAR, if nested { 10.0 } else { 11.0 }, theme::alpha(theme::WARN, if nested { 0.75 } else { 1.0 }))
        }
        Section::InGame => {
            p.circle_filled(mark, 4.0, theme::OK);
        }
        Section::Website => {
            p.circle_stroke(mark, 3.3, egui::Stroke::new(1.6, theme::OK));
        }
        Section::Offline => {
            p.circle_filled(mark, 4.0, theme::fg_4());
        }
        // Accounts of organisations and bots: no presence mark, they are never "online" here.
        Section::Service => {
            p.circle_stroke(mark, 3.3, egui::Stroke::new(1.4, theme::fg_4()));
        }
    }
    let x = x + 16.0;
    let title = match section {
        Section::Favourites => Txt::caps(tr_ctx("friends section", "Favourites")).color(theme::fg_2()),
        Section::FavouriteGroup => Txt::new(name, 12.5).weight(weight::SEMIBOLD).color(theme::fg()),
        Section::OtherFavourites => Txt::new(tr_ctx("favourite group", "Other"), 12.5).weight(weight::SEMIBOLD).color(theme::fg()),
        Section::InGame => Txt::caps(tr_ctx("friends section", "In game")).color(theme::fg_2()),
        Section::Website => Txt::caps(tr_ctx("friends section", "On the website")).color(theme::fg_2()),
        Section::Offline => Txt::caps(tr_ctx("friends section", "Offline")).color(theme::fg_2()),
        Section::Service => Txt::caps(tr_ctx("friends section", "Service accounts")).color(theme::fg_2()),
    };
    let t = widgets::text_truncated(p, pos2(x, y), Align2::LEFT_CENTER, &title, rect.width() - 90.0);
    // (Friends still coming in: how many is not known.)
    if !state.coming {
        widgets::text(p, pos2(t.right() + 7.0, y), Align2::LEFT_CENTER, &Txt::new(count.to_string(), 11.5).weight(weight::MEDIUM).color(theme::fg_3()));
    }
    // The caret turns as the section folds.
    let c = pos2(rect.right() - 20.0, y);
    let glyph = if open > 0.5 { icons::CARET_DOWN } else { icons::CARET_RIGHT };
    widgets::icon(p, c, glyph, 12.0, theme::mix(theme::fg_4(), theme::fg_2(), hover));
    if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
        state.fold(group);
    }
}

/// A person's row: picture and status, name in their rank's colour, where they are or their status line, their
/// profile's banner behind; on hover, Boop and Request invite at its end, and the account's note about them on their picture. A press
/// opens their profile. `tied`: under the line of the instance they share with others, and whether it says where they are.
#[allow(clippy::too_many_arguments)]
fn person(ui: &mut Ui, cx: &mut Cx, state: &mut State, rect: Rect, group: &str, index: usize, (tied, said): (bool, bool), clock: f64) {
    let data = state.data.clone();
    let Some(friend) = data.friends.get(index) else { return };
    let ctx = ui.ctx().clone();
    let p = ui.painter().clone();
    let card = rect.shrink2(vec2(if tied { 8.0 } else { 4.0 }, 2.0));
    let id = Id::unique(("launcher-person", group, &friend.id));
    let resp = ui.interact(card, id, Sense::click());
    // A right press: the friend row's menu, the same on every list of friends (batch 1201 C).
    crate::pages::friend_menu::attach(ui, cx.ctl, cx.snap, &resp, friend);
    let inside = ui.rect_contains_pointer(card) && !super::modal::covers(&ctx);
    let opened = state.modal.as_ref().filter(|m| !state.picking && m.id == friend.id && m.closing.is_none()).map(|m| m.opened);
    let open = opened.is_some() || state.picking && state.selected.as_deref() == Some(friend.id.as_str());
    // Pressed, it goes into the window as it was under the pointer.
    let stays = id.with("inside");
    let pointed = if opened.is_some_and(|at| clock - at < 0.6) {
        ctx.data(|d| d.get_temp(stays)).unwrap_or(inside)
    } else {
        if inside || ctx.data(|d| d.get_temp(stays)) == Some(true) {
            ctx.data_mut(|d| d.insert_temp(stays, inside));
        }
        inside
    };
    let hover = anim::toggle(&ctx, id.with("hover"), pointed, Spring::SNAPPY);
    let lit = anim::toggle(&ctx, id.with("lit"), pointed || open, Spring::SNAPPY);
    let fill = state.column.row(lit);
    // It is the profile window that opens from it (`flying`).
    let mut taking = if state.picking { Taking::straight() } else { shared::source(&p, id, Some(flying::who(&friend.id)), card) };
    taking.ground(&p, Ground { rect: card, radius: 14.0, fill, round: false }, |p| widgets::frame(p, card, 14.0, fill));
    flying::backdrop(&mut taking, &p, card, 14.0, state, &friend.look, 0.32, 0.9);
    let ring = state.column.ring(fill);
    let offline = friend.presence == Presence::Offline;
    let pic = Rect::from_center_size(pos2(card.left() + 26.0, card.center().y), vec2(40.0, 40.0));
    let picture = state.face(&friend.look.icon, &friend.id);
    let mut faded = p.clone();
    if offline {
        faded.multiply_opacity(0.55);
    }
    let frame = state.picture(&friend.look.icon_frame);
    // (Out in the friends' graph, it is drawn there: `graph::flights`.)
    let shown = || super::graph::Shown { rect: pic, clip: faded.clip_rect(), alpha: faded.opacity(), ring, picture: picture.clone(), frame: frame.clone() };
    if !state.graph.takes(&friend.id, id, shown) {
        flying::person(&mut taking, &faded, pic, picture.as_ref(), frame.as_ref(), friend, ring);
    }
    // A friend with alerts: a small bell on their picture (batch 1201 C round 3).
    if crate::controller::friend_watch::watched(cx.snap, &friend.id) > 0 {
        crate::pages::friend_alerts::row_mark(&p, pic, ring);
    }

    // The account's note about them, on hover: a small note at the picture's bottom left; what it says when pointed at, and a press
    // writes it.
    let noted = !friend.note.trim().is_empty();
    if noted && hover > 0.01 {
        let c = pos2(pic.left() + 5.0, pic.bottom() - 5.0);
        let mut q = p.clone();
        q.multiply_opacity(hover);
        q.circle_filled(c, 9.0, ring);
        q.circle_filled(c, 7.5, theme::mix(theme::ink_800(), orbiters_ui::retro::kind(theme::WARN), 0.24));
        widgets::icon_fill(&q, c, icons::NOTE, 10.0, orbiters_ui::retro::kind(theme::WARN));
        let writes = state.writes_notes();
        let mark = ui.interact(Rect::from_center_size(c, vec2(20.0, 20.0)), Id::unique(("launcher-row-note", group, &friend.id)), if writes { Sense::click() } else { Sense::hover() });
        if inside && mark.clicked() {
            crate::pages::friend_note::open(&ctx, &friend.id, &friend.name, &friend.note, mark.rect.left_bottom());
        }
        let mark = if writes { mark.on_hover_cursor(CursorIcon::PointingHand) } else { mark };
        mark.on_hover_text(friend.note.trim());
    }

    // The buttons at the end, on hover: their room comes off the text's.
    let now = state.now();
    let request = states::request(&state.data, friend, state.requested.get(&friend.id).copied(), clock, now);
    let booped = state.booped.get(&friend.id).cloned();
    let boop = states::boop(&state.data, friend, booped.as_ref().map(|b| b.0), clock, now);
    // An instance that takes the account without asking: Select (into Where) in Request's place (REQUEST23); both words
    // get the wider one's room, so a row never jumps between them.
    // (A copy's row too, stream V round 2: Select needs no session, VRChat's link goes there.)
    let select = matches!(request, Reach::Ready | Reach::SignIn | Reach::Elsewhere(_)).then(|| super::previous::friend_selectable(state, friend)).flatten();
    let request_w = match request {
        Reach::Ready | Reach::Waiting | Reach::SignIn | Reach::Elsewhere(_) => pill_width(ui, tr_ctx("request invite, short", "Request")).max(pill_width(ui, tr_ctx("choose an instance", "Select"))),
        Reach::Sent => pill_width(ui, tr_ctx("sent", "Sent")),
        Reach::Cooling(_) => 74.0,
        _ => 0.0,
    };
    // Without any sign-in and no copy, nothing to say on a row; a copy's rows show the boop greyed with its reason.
    let boop_shows = !matches!(boop, Reach::SignIn) || states::live(&state.data) == states::Live::Copy;
    let busy = booped.as_ref().is_some_and(|b| clock - b.0 < states::SENT_FOR) || state.requested.get(&friend.id).is_some_and(|at| clock - at < states::SENT_FOR);
    let reveal = hover.max(if busy { 1.0 } else { 0.0 });
    let actions_w = if boop_shows { 36.0 } else { 0.0 } + if request_w > 0.0 { request_w + 6.0 } else { 0.0 };
    let x = pic.right() + 12.0;
    let room = card.right() - x - 10.0 - actions_w * reveal;

    let name_color = if offline { theme::mix(rank_color(friend.look.rank), theme::fg_3(), 0.45) } else { rank_color(friend.look.rank) };
    // An invite asked of them within the hour (b1217 [D3]): a small plane after the name, its age on hover.
    let asked = state.requested_at(cx, &friend.id);
    let name_rect = taking.text(flying::NAME, &p, pos2(x, card.center().y - 9.0), Align2::LEFT_CENTER, &Txt::new(&friend.name, 13.5).weight(weight::SEMIBOLD).color(name_color), room - if asked.is_some() { 18.0 } else { 0.0 });
    if let Some(at) = asked {
        let mark = Rect::from_center_size(pos2(name_rect.right() + 10.0, name_rect.center().y), vec2(16.0, 16.0));
        widgets::icon(&p, mark.center(), icons::PAPER_PLANE_TILT, 11.0, theme::fg_4());
        let line = super::together::asked(&ctx, at, now);
        ui.interact(mark, Id::unique(("launcher-asked", group, &friend.id)), Sense::hover()).on_hover_text(line);
    }
    let seen = friend.last_seen.filter(|_| friend.presence == Presence::Offline).map(|at| super::super::ago(&ctx, at.max(0) as u64, now.max(0) as u64));
    let people = match &friend.whereabouts {
        Whereabouts::World(place) => state.people_at(cx.snap, place),
        _ => None,
    };
    let just_booped = booped.as_ref().is_some_and(|b| clock - b.0 < states::SENT_FOR);
    let second = pos2(x, card.center().y + 10.0);
    // Found by a note or a bio, which no row shows: the words that were found.
    match list::found_in(friend, state.bios.get(&friend.id), &list::plain(&state.query)).filter(|_| !just_booped) {
        Some(found) => found_line(&p, &found, second, room),
        None => {
            second_line(&p, &mut taking, friend, second, room, just_booped, seen, people, said);
        }
    }

    if reveal > 0.01 {
        let mut right = card.right() - 10.0 + 8.0 * (1.0 - reveal);
        let mut q = ui.new_child(UiBuilder::new().max_rect(card).id_salt(("launcher-row-actions", group, &friend.id)));
        // A person is in a favourite group and in their section: one button each, told apart by the section.
        let salt = format!("{group}/{}", friend.id);
        q.multiply_opacity(reveal);
        if let (true, Some(place)) = (request_w > 0.0, select.as_ref()) {
            let r = Rect::from_min_max(pos2(right - request_w, card.center().y - 15.0), pos2(right, card.center().y + 15.0));
            let label = tr_ctx("choose an instance", "Select");
            let hint = orbiters_i18n::tr!("Choose {name}'s instance in Where: Play starts VRChat there", name = friend.name);
            if reach_pill(&mut q, r, ("launcher-select", salt.as_str()), Reach::Ready, icons::CROSSHAIR, label, None, clock) {
                super::previous::select_friend(state, cx, &friend.id, &friend.name, place);
            }
            q.interact(r, Id::unique(("launcher-select-hint", salt.as_str())), Sense::hover()).on_hover_text(hint);
            right = r.left() - 6.0;
        } else if request_w > 0.0 {
            let r = Rect::from_min_max(pos2(right - request_w, card.center().y - 15.0), pos2(right, card.center().y + 15.0));
            // Short on the row, so the name keeps its room; the whole words in its tooltip and the profile.
            let label = tr_ctx("request invite, short", "Request");
            let hint = orbiters_i18n::tr!("Request an invite from {name}", name = friend.name);
            let pressed = reach_pill_why(&mut q, r, ("launcher-request", salt.as_str()), request, icons::PAPER_PLANE_TILT, label, state.requested.get(&friend.id).copied(), clock, (Some(copy_reason(friend)), false));
            if request == Reach::Ready {
                q.interact(r, Id::unique(("launcher-request-hint", salt.as_str())), Sense::hover()).on_hover_text(hint);
            }
            if pressed {
                state.act(cx, clock, Action::RequestInvite { to: friend.id.clone() });
            }
            right = r.left() - 6.0;
        }
        if boop_shows && boop_button(&mut q, pos2(right - 16.0, card.center().y), 32.0, ("launcher-boop", salt.as_str()), boop, booped, clock) {
            state.act(cx, clock, Action::Boop { to: friend.id.clone(), emoji: None });
        }
    }
    taking.done(&p);
    widgets::note_control(&ctx, &friend.name, card, true);
    if resp.clicked() && state.picking {
        // Social: the conversation with them.
        state.picked = Some(friend.id.clone());
    } else if resp.clicked() {
        state.open_profile(&ctx, &friend.id, card);
        state.act(cx, clock, Action::OpenProfile { id: friend.id.clone() });
    }
    resp.on_hover_cursor(CursorIcon::PointingHand);
}

/// The row's second line: where they are (the world, its instance, its region and how many are in it when known) or their status line; "Booped!" a
/// moment after a boop. `said`: where they are stands over them already, so it is what they say of themselves.
#[allow(clippy::too_many_arguments)]
fn second_line(p: &egui::Painter, taking: &mut Taking, friend: &Friend, at: egui::Pos2, room: f32, booped: bool, seen: Option<String>, people: Option<u32>, said: bool) -> Option<Rect> {
    if booped {
        widgets::icon(p, pos2(at.x + 6.0, at.y), icons::HAND_WAVING, 12.0, theme::accent());
        widgets::text_truncated(p, pos2(at.x + 17.0, at.y), Align2::LEFT_CENTER, &Txt::new(tr("Booped!"), 12.0).weight(weight::SEMIBOLD).color(theme::accent()), room - 17.0);
        return None;
    }
    let small = |t: &str| Txt::new(t, 12.0).color(theme::fg_3());
    if said {
        let line = if friend.status_text.trim().is_empty() { status_name(friend.status) } else { friend.status_text.trim() };
        widgets::text_truncated(p, at, Align2::LEFT_CENTER, &small(line), room);
        return None;
    }
    let in_world = matches!(friend.whereabouts, Whereabouts::World(_) | Whereabouts::Private | Whereabouts::Traveling);
    if !in_world && !friend.status_text.is_empty() {
        widgets::text_truncated(p, at, Align2::LEFT_CENTER, &small(&friend.status_text), room);
        return None;
    }
    let mut x = at.x;
    if let Whereabouts::World(place) = &friend.whereabouts {
        widgets::icon(p, pos2(x + 6.0, at.y), super::access_icon(place.access), 12.0, theme::fg_3());
        x += 16.0;
        if !place.region.is_empty() {
            let tag = Txt::new(super::region_tag(&place.region), 9.5).weight(weight::BOLD).tracking(0.04).color(theme::fg_2());
            let w = p.layout_job(tag.job(f32::INFINITY)).size().x + 8.0;
            let chip = Rect::from_min_size(pos2(x, at.y - 7.5), vec2(w, 15.0));
            p.rect_filled(chip, theme::radius(4.0), theme::white(0.08));
            widgets::text(p, chip.center(), Align2::CENTER_CENTER, &tag);
            x += w + 6.0;
        }
        // How many are there comes last, always whole: the world's name gives way to it.
        let count = people.map(|n| Txt::new(n.to_string(), 11.5).color(theme::fg_3()));
        let count_w = count.as_ref().map_or(0.0, |t| p.layout_job(t.job(f32::INFINITY)).size().x + 22.0);
        let world = if place.world_name.is_empty() { tr("A world").to_string() } else { place.world_name.clone() };
        let named = taking.text(flying::WHERE, p, pos2(x, at.y), Align2::LEFT_CENTER, &small(&world).color(theme::fg_2()), room - (x - at.x) - count_w);
        if let Some(count) = count {
            widgets::icon(p, pos2(named.right() + 14.5, at.y), icons::USERS, 11.0, theme::fg_3());
            widgets::text(p, pos2(named.right() + 22.0, at.y), Align2::LEFT_CENTER, &count);
        }
        return None;
    }
    match where_line(friend) {
        Some((glyph, line)) => {
            widgets::icon(p, pos2(x + 6.0, at.y), glyph, 12.0, theme::fg_4());
            taking.text(flying::WHERE, p, pos2(x + 16.0, at.y), Align2::LEFT_CENTER, &small(&line), room - 16.0);
        }
        None => {
            // Their status line; else when they were last seen; else their status.
            let line = match (friend.status_text.is_empty(), seen) {
                (false, _) => friend.status_text.clone(),
                (true, Some(when)) => orbiters_i18n::tr!("Last seen {when}", when = when),
                (true, None) => status_name(friend.status).to_string(),
            };
            widgets::text_truncated(p, at, Align2::LEFT_CENTER, &small(&line).color(theme::fg_3()), room);
        }
    }
    None
}

/// The words of a note or a bio the search found, in place of the row's second line.
fn found_line(p: &egui::Painter, found: &list::Found, at: egui::Pos2, room: f32) {
    let (glyph, words, ink) = match found {
        list::Found::Note(words) => (icons::NOTE, words, orbiters_ui::retro::kind(theme::WARN)),
        list::Found::Bio(words) => (icons::QUOTES, words, theme::fg_3()),
    };
    widgets::icon(p, pos2(at.x + 6.0, at.y), glyph, 12.0, ink);
    widgets::text_truncated(p, pos2(at.x + 17.0, at.y), Align2::LEFT_CENTER, &Txt::new(words, 12.0).color(theme::fg_2()), room - 17.0);
}

/// A narrow window's rail: a button with how many are online that opens the list over the page, then their pictures
/// (a press opens a profile).
pub(super) fn rail(ui: &mut Ui, cx: &mut Cx, state: &mut State, rect: Rect) {
    let clock = anim::time(ui.ctx());
    let p = ui.painter().clone();
    state.column = orbiters_ui::surface::pane(&p, rect, theme::CARD_RADIUS, column_fill());
    state.column.outline(&p, rect, theme::squircle(theme::CARD_RADIUS));
    let _words = theme::wear(&state.column.tokens());
    let top = Rect::from_center_size(pos2(rect.center().x, rect.top() + 34.0), vec2(44.0, 44.0));
    open_button(ui, state, top);
    p.hline(rect.shrink(14.0).x_range(), top.bottom() + 12.0, egui::Stroke::new(1.0, theme::white(0.06)));
    let first = top.bottom() + 24.0 + 20.0;
    faces(ui, cx, state, rect.bottom() - 16.0 - first, clock, |n| pos2(rect.center().x, first + n as f32 * FACE_STEP));
}

/// The friends as a panel among others (Home somebody arranged): the rail's button and pictures, side by side in one row.
pub(super) fn strip(ui: &mut Ui, cx: &mut Cx, state: &mut State) {
    let clock = anim::time(ui.ctx());
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 72.0), Sense::hover());
    let p = ui.painter().clone();
    state.column = orbiters_ui::surface::pane(&p, rect, theme::CARD_RADIUS, column_fill());
    state.column.outline(&p, rect, theme::squircle(theme::CARD_RADIUS));
    let _words = theme::wear(&state.column.tokens());
    let open = Rect::from_center_size(pos2(rect.left() + 38.0, rect.center().y), vec2(44.0, 44.0));
    open_button(ui, state, open);
    p.vline(open.right() + 12.0, rect.shrink(16.0).y_range(), egui::Stroke::new(1.0, theme::white(0.06)));
    let first = open.right() + 24.0 + 20.0;
    faces(ui, cx, state, rect.right() - 36.0 - first, clock, |n| pos2(first + n as f32 * FACE_STEP, rect.center().y));
}

/// From one picture's middle to the next one's.
const FACE_STEP: f32 = 50.0;

/// The button with how many are online: the list opens over the page.
fn open_button(ui: &mut Ui, state: &mut State, top: Rect) {
    let ctx = ui.ctx().clone();
    let p = ui.painter().clone();
    let online = state.numbers().map_or(0, |(in_game, web, _)| in_game + web);
    let id = Id::unique("launcher-rail-open");
    let resp = ui.interact(top, id, Sense::click());
    let hover = anim::toggle(&ctx, id.with("hover"), resp.hovered(), Spring::SNAPPY);
    p.circle_filled(top.center(), 22.0, theme::mix(theme::white(0.07), theme::white(0.14), hover));
    widgets::icon(&p, top.center(), icons::USERS, 20.0, theme::fg());
    if online > 0 {
        widgets::count_badge(&p, top.right_top() + vec2(-4.0, 6.0), online);
    }
    // Something received (a boop, an invite request): a little green hand on the button's foot.
    let got = state.data.boops.iter().any(|b| !state.dismissed.contains(&b.id))
        || state.data.invites.iter().any(|i| i.kind == InviteKind::Request && !state.dismissed.contains(&i.id));
    if got {
        let c = top.left_bottom() + vec2(6.0, -6.0);
        p.circle_filled(c, 10.0, state.column.ring(column_fill()));
        p.circle_filled(c, 8.0, theme::accent());
        widgets::icon(&p, c, icons::HAND_WAVING, 10.0, theme::on_accent());
    }
    widgets::note_control(&ctx, orbiters_i18n::mark("Friends"), top, true);
    if widgets::activated(&resp.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(tr("Friends"))) {
        state.open_drawer(&ctx);
    }
}

/// Who is online, by their place in the list: in the game first, then on the website.
pub(super) fn online(state: &State) -> Vec<usize> {
    // Service accounts (batch 1205) are never "online".
    let person = |i: usize| !orbiters_core::service_accounts::is_service(&state.data.friends[i].id);
    let mut order: Vec<usize> = (0..state.data.friends.len()).filter(|&i| state.data.friends[i].presence == Presence::InGame && person(i)).collect();
    order.extend((0..state.data.friends.len()).filter(|&i| state.data.friends[i].presence == Presence::Website && person(i)));
    order
}

/// The pictures of who is online, the middle of the `n`th at `at(n)`: as many as `room` takes past the first, and how many more there are.
fn faces(ui: &mut Ui, cx: &mut Cx, state: &mut State, room: f32, clock: f64, at: impl Fn(usize) -> egui::Pos2) {
    let ctx = ui.ctx().clone();
    let p = ui.painter().clone();
    let order = online(state);
    let fits = ((room / FACE_STEP).floor().max(0.0) as usize + 1).min(order.len());
    let more = order.len() - fits;
    let shown = if more > 0 { fits.saturating_sub(1) } else { fits };
    for (n, &i) in order.iter().take(shown).enumerate() {
        let friend = state.data.friends[i].clone();
        let c = at(n);
        let r = Rect::from_center_size(c, vec2(40.0, 40.0));
        let rid = Id::unique(("launcher-rail", &friend.id));
        let resp = ui.interact(r, rid, Sense::click());
        crate::pages::friend_menu::attach(ui, cx.ctl, cx.snap, &resp, &friend);
        let h = anim::toggle(&ctx, rid.with("hover"), resp.hovered(), Spring::SNAPPY);
        let place = r;
        let r = Rect::from_center_size(c, vec2(40.0, 40.0) * (1.0 + 0.08 * h));
        let picture = state.face(&friend.look.icon, &friend.id);
        let frame = state.picture(&friend.look.icon_frame);
        let mut taking = if state.picking { Taking::straight() } else { shared::source(&p, rid, Some(flying::who(&friend.id)), place) };
        taking.ground(&p, Ground { rect: place, radius: 20.0, fill: Color32::TRANSPARENT, round: true }, |_| {});
        flying::person(&mut taking, &p, r, picture.as_ref(), frame.as_ref(), &friend, state.column.ring(column_fill()));
        taking.done(&p);
        if resp.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(&friend.name).clicked() {
            if state.picking {
                state.picked = Some(friend.id.clone());
            } else {
                state.open_profile(&ctx, &friend.id, place);
                state.act(cx, clock, Action::OpenProfile { id: friend.id.clone() });
            }
        }
    }
    if more > 0 {
        let c = at(shown);
        let r = Rect::from_center_size(c, vec2(40.0, 40.0));
        let resp = ui.interact(r, Id::unique("launcher-rail-more"), Sense::click());
        p.circle_filled(c, 20.0, theme::white(if resp.hovered() { 0.12 } else { 0.06 }));
        if state.coming {
            widgets::icon(&p, c, icons::DOTS_THREE, 18.0, theme::fg_2());
        } else {
            widgets::text(&p, c, Align2::CENTER_CENTER, &Txt::new(format!("+{more}"), 12.0).weight(weight::SEMIBOLD).color(theme::fg_2()));
        }
        if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
            state.open_drawer(&ctx);
        }
    }
}

/// In place of a list whose VRChat account is no longer signed in, until the service's next look replaces it: what
/// happened, and nothing of the old list (REQUEST15 third pass, blocker 2).
pub(super) fn put_away(ui: &mut Ui, state: &State, rect: Rect, side: super::Side) {
    let p = ui.painter().clone();
    let pane = orbiters_ui::surface::pane(&p, rect, theme::CARD_RADIUS, column_fill());
    pane.outline(&p, rect, theme::squircle(theme::CARD_RADIUS));
    let _words = theme::wear(&pane.tokens());
    let signed_out = matches!(&state.login, Some(None));
    let (glyph, title, body) = if signed_out {
        (icons::SIGN_OUT, tr("Signed out of VRChat"), tr("The friends list was that account's: it is put away. Sign in again to see yours."))
    } else {
        (icons::USERS, tr("Another VRChat account"), tr("The friends list was the previous account's: it is put away until this account's is read."))
    };
    let c = pos2(rect.center().x, rect.top() + 64.0);
    p.circle_filled(c, 24.0, theme::white(0.06));
    widgets::icon(&p, c, glyph, 22.0, theme::fg_3());
    if matches!(side, super::Side::Rail) {
        // The rail: the sign alone, its words on hover.
        ui.interact(Rect::from_center_size(c, vec2(48.0, 48.0)), Id::unique("launcher-put-away"), Sense::hover()).on_hover_text(format!("{title}\n{body}"));
        return;
    }
    widgets::text(&p, pos2(rect.center().x, c.y + 44.0), Align2::CENTER_CENTER, &Txt::new(title, 15.0).weight(weight::SEMIBOLD));
    let w = rect.width() - 48.0;
    let mut job = Txt::new(body, 12.5).color(theme::fg_3()).line_height(17.0).job(w);
    // Each line centred under the title.
    job.halign = egui::Align::Center;
    let galley = p.layout_job(job);
    p.galley(pos2(rect.center().x, c.y + 64.0), galley, theme::fg_3());
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::{Backend, Ctl};
    use crate::state::Snapshot;
    use orbiters_core::launcher::Boop;
    use orbiters_core::settings::Settings;
    use std::path::PathBuf;
    use std::sync::Arc;

    /// Batch 1203 (Enzo: "We don't need to have 'Booped you' here and it hides how old the boop is"): a boop's age, short, in every
    /// language: now, minutes, hours, yesterday, days, then its date; never longer than a few characters' room under the name.
    #[test]
    fn a_boop_says_its_age_short_in_every_language() {
        let now = 1_765_000_000;
        let ages = |lang| orbiters_i18n::in_language(lang, || [0, 120, 3 * 3600, 30 * 3600, 4 * 86_400, 20 * 86_400].map(|s| boop_age(now - s, now)));
        let en = ages(orbiters_i18n::Language::En);
        assert_eq!(en[..5], ["now".to_string(), "2 min".into(), "3 h".into(), "yesterday".into(), "4 d".into()]);
        assert!(en[5].chars().any(|c| c.is_ascii_digit()) && en[5].len() <= 8, "a date: {}", en[5]);
        for lang in orbiters_i18n::Language::TRANSLATED {
            for age in ages(lang) {
                assert!(age.chars().count() <= 12, "{lang:?}: {age}");
            }
        }
    }

    /// Nothing is sent from these pictures of the list.
    struct Still;
    impl Backend for Still {
        fn n4n0(&self, _command: crate::ipc::N4n0Command) {}
        fn view(&self) -> Arc<Snapshot> {
            Arc::new(Snapshot::new(Settings::default()))
        }
        fn take_notices(&self) -> Vec<crate::controller::Notice> {
            Vec::new()
        }
        fn library_version(&self) -> u64 {
            0
        }
        fn attach(&self, _ctx: &egui::Context) {}
        fn start_capture(&self) {}
        fn stop_capture(&self) {}
        fn pause_capture(&self, _paused: bool) {}
        fn start_test_capture(&self) {}
        fn import_raw_capture(&self, _dir: PathBuf) {}
        fn patch_settings(&self, _patch: serde_json::Value) {}
        fn trash_session(&self, _dir: PathBuf) {}
        fn clean_up(&self, _trim: Vec<PathBuf>, _delete: Vec<PathBuf>) {}
        fn reconstruct(&self, _dir: PathBuf) {}
        fn stop_reconstruction(&self) {}
        fn unqueue_reconstruction(&self, _dir: PathBuf) {}
        fn send_to_mixer(&self, _dir: PathBuf, _title: String) {}
        fn sign_in(&self) {}
        fn reopen_sign_in(&self) {}
        fn cancel_sign_in(&self) {}
        fn sign_out(&self) {}
        fn request_worker_log(&self) {}
        fn worker_log(&self) -> Option<Vec<String>> {
            None
        }
        fn upload_pictures(&self, _world_id: String, _world_name: String, _paths: Vec<PathBuf>) {}
        fn upload_preview(&self, _world_id: String, _world_name: String, _session: PathBuf) {}
        fn request_maps(&self) {}
        fn maps(&self) -> Option<crate::state::MapsMine> {
            None
        }
        fn frames(&self, _chunk: crate::state::FrameChunk) {}
        fn headset(&self, _in_use: bool) {}
        fn walk_boost(&self, _strength: f32) {}
        fn osc_reconnect(&self) {}
        fn updates(&self, _action: crate::ipc::UpdateAction) {}
        fn quit(&self) {}
    }

    /// r21: the friends column drawn from a launch with a session saved here: while it is connecting (and once signed
    /// in, its list not read yet) no "Sign in to VRChat" is painted, the account's name is; signed out for certain, it is.
    #[test]
    fn the_friends_column_offers_the_sign_in_only_when_signed_out_for_certain() {
        fn texts(shape: &egui::Shape, out: &mut Vec<String>) {
            match shape {
                egui::Shape::Text(t) => out.push(t.galley.text().to_string()),
                egui::Shape::Vec(v) => v.iter().for_each(|s| texts(s, out)),
                _ => {}
            }
        }
        let painted = |login: crate::controller::vrchat_login::Status| {
            let mut data = orbiters_core::launcher::sample();
            data.source = orbiters_core::launcher::Source::Database { app: orbiters_core::launcher::DatabaseApp::VrcNext, read_at: 0, following: false, account: String::new() };
            let mut state = State { data: Arc::new(data), ..Default::default() };
            let ctx = egui::Context::default();
            orbiters_ui::install(&ctx);
            let ctl: Ctl = Arc::new(Still);
            let mut snap = Snapshot::new(Settings::default());
            snap.vrchat_login = login;
            let mut toasts = orbiters_ui::toast::Toasts::default();
            let column = Rect::from_min_size(pos2(0.0, 0.0), vec2(380.0, 780.0));
            let mut out = Vec::new();
            // Two seconds of frames: the column fades in, and nothing is painted while it is transparent.
            for _ in 0..120 {
                let input = egui::RawInput { screen_rect: Some(column), time: Some(ctx.input(|x| x.time) + 1.0 / 60.0), ..Default::default() };
                let mut output = ctx.run_ui(input, |ui| {
                    let mut cx = Cx { ctl: &ctl, snap: &snap, toasts: &mut toasts, entered: 0.0, visit: 1, windowed: true, gpu: None, top: 0.0, go: None };
                    super::super::side_panel(ui, &mut cx, &mut state, column, super::super::Side::Column(column.width()));
                });
                // Nothing paints these frames.
                output.textures_delta.clear();
                out.clear();
                output.shapes.iter().for_each(|c| texts(&c.shape, &mut out));
            }
            out.join(" | ")
        };
        let tester = || serde_json::from_value::<orbiters_core::vrchat_api::User>(serde_json::json!({"id": "usr_test", "displayName": "Tester"})).unwrap();
        let connecting = crate::controller::vrchat_login::Status { restoring: true, known: Some(tester()), ..Default::default() };
        let drawn = painted(connecting);
        assert!(drawn.contains("Search names"), "the column is painted: {drawn}");
        assert!(!drawn.contains("Sign in to VRChat"), "{drawn}");
        assert!(drawn.contains("Connecting to VRChat as Tester"), "{drawn}");
        let waiting = crate::controller::vrchat_login::Status { waiting: true, restoring: true, known: Some(tester()), ..Default::default() };
        assert!(!painted(waiting).contains("Sign in to VRChat"));
        let signed_in = crate::controller::vrchat_login::Status { allowed: true, user: Some(tester()), ..Default::default() };
        let drawn = painted(signed_in);
        assert!(!drawn.contains("Sign in to VRChat") && drawn.contains("Reading your friends from VRChat"), "{drawn}");
        let drawn = painted(crate::controller::vrchat_login::Status::default());
        assert!(drawn.contains("Sign in to VRChat"), "signed out for certain: {drawn}");
    }

    /// REQUEST18 1, Enzo: "the whole thing is scrollable … intricated scrollable frames are terrible experience". Thirty
    /// boops (made up, from the sample's made-up people) in the friends column of a 780 high window: the column has one
    /// scroll area, its list; the newest boops' rows are its first rows, and one turn of the wheel over the list takes them
    /// out of view with the rest of it, the friends following.
    #[test]
    fn boops_are_rows_of_the_one_scrolling_list() {
        let mut data = orbiters_core::launcher::sample();
        data.possible.boop = true;
        let from = data.friends[3].clone();
        data.boops = (0..30)
            .map(|i| Boop { id: format!("not_boop_{i:02}"), from_id: format!("usr_sample_boop_{i:02}"), from_name: from.name.clone(), from_icon: String::new(), emoji: None, received_at: 1_000 - i as i64 })
            .collect();
        // More people in the game, so that the friends under the boops fill more than the view (Offline starts folded).
        for n in 0..12 {
            let mut f = from.clone();
            f.id = format!("usr_sample_more_{n:02}");
            data.groups.iter_mut().find(|g| g.id == list::IN_GAME).unwrap().members.push(f.id.clone());
            data.friends.push(f);
        }
        let mut state = State { data: Arc::new(data), ..Default::default() };
        let ctx = egui::Context::default();
        orbiters_ui::install(&ctx);
        let ctl: Ctl = Arc::new(Still);
        let snap = Snapshot::new(Settings::default());
        let mut toasts = orbiters_ui::toast::Toasts::default();
        let column = Rect::from_min_size(pos2(0.0, 0.0), vec2(380.0, 780.0));
        let mut frame = |state: &mut State, n: u32, events: Vec<egui::Event>| {
            for i in 0..n {
                let input = egui::RawInput {
                    screen_rect: Some(column),
                    time: Some(ctx.input(|x| x.time) + 1.0 / 60.0),
                    events: if i == 0 { events.clone() } else { Vec::new() },
                    ..Default::default()
                };
                let mut output = ctx.run_ui(input, |ui| {
                    let mut cx = Cx { ctl: &ctl, snap: &snap, toasts: &mut toasts, entered: 0.0, visit: 1, windowed: true, gpu: None, top: 0.0, go: None };
                    super::super::side_panel(ui, &mut cx, state, column, super::super::Side::Column(column.width()));
                });
                // Nothing paints these frames.
                output.textures_delta.clear();
            }
        };
        let drawn = |state: &State, i: usize| ctx.read_response(Id::unique(("launcher-boop-back", state.data.boops[i].from_id.as_str()))).is_some();
        frame(&mut state, 30, Vec::new());
        assert_eq!(ctx.data(|d| d.count::<egui::scroll_area::State>()), 1, "one scroll area in the column: the list");
        assert!(drawn(&state, 0) && drawn(&state, 1), "the newest boops are the list's first rows, each with its Boop back");
        assert!(!drawn(&state, 29), "the oldest further down the same list, out of view");
        assert_eq!(state.rows[0], Row::GotHead { count: 31, boops: 30 }, "every boop, and the sample's invite request");
        let list_at = pos2(190.0, 500.0);
        let wheel = egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: vec2(0.0, -(list::GOT_HEAD_H + 31.0 * list::GOT_H)), phase: egui::TouchPhase::Move, modifiers: egui::Modifiers::NONE, source: egui::MouseWheelSource::Wheel };
        frame(&mut state, 90, vec![egui::Event::PointerMoved(list_at), wheel]);
        assert!((0..30).all(|i| !drawn(&state, i)), "scrolled past the boops: none left in view");
        assert_eq!(ctx.data(|d| d.count::<egui::scroll_area::State>()), 1, "still one scroll area");
    }

    /// REQUEST20: the pictures of the rows on screen are the ones asked (then asked first by the fetcher, which serves what
    /// a page asked in the last two seconds before the background), top row first, in the sectioned list's order; none of a
    /// folded section or of the rows below the view. The background then walks the people in that same order.
    #[test]
    fn the_rows_on_screen_ask_for_their_pictures_in_the_sectioned_lists_order() {
        let mut data = orbiters_core::launcher::sample();
        data.boops.clear();
        data.invites.clear();
        let in_game = data.friends.iter().find(|f| f.presence == Presence::InGame && f.favourite_groups.is_empty()).unwrap().clone();
        for n in 0..30 {
            let mut f = in_game.clone();
            f.id = format!("usr_sample_more_{n:02}");
            data.groups.iter_mut().find(|g| g.id == list::IN_GAME).unwrap().members.push(f.id.clone());
            data.friends.push(f);
        }
        for (i, f) in data.friends.iter_mut().enumerate() {
            f.look.icon = format!("https://api.vrchat.cloud/api/1/file/file_00000000-0000-4000-8000-{i:012}/1/file");
        }
        let folded: std::collections::HashSet<String> = [list::OFFLINE.to_string()].into();
        let order: Vec<String> = list::rows(&data, "", &folded)
            .into_iter()
            .filter_map(|r| match r {
                Row::Person { friend, .. } => Some(data.friends[friend].look.icon.clone()),
                _ => None,
            })
            .collect();
        let icons: Vec<String> = data.friends.iter().map(|f| f.look.icon.clone()).collect();
        let offline: Vec<String> = data.friends.iter().filter(|f| f.presence == Presence::Offline).map(|f| f.look.icon.clone()).collect();
        assert!(!offline.is_empty());
        let mut state = State { data: Arc::new(data), ..Default::default() };
        (state.folded, state.folded_read) = (folded, true);
        let ctx = egui::Context::default();
        orbiters_ui::install(&ctx);
        let ctl: Ctl = Arc::new(Still);
        let snap = Snapshot::new(Settings::default());
        let mut toasts = orbiters_ui::toast::Toasts::default();
        let column = Rect::from_min_size(pos2(0.0, 0.0), vec2(380.0, 780.0));
        for _ in 0..30 {
            let input = egui::RawInput { screen_rect: Some(column), time: Some(ctx.input(|x| x.time) + 1.0 / 60.0), ..Default::default() };
            let mut output = ctx.run_ui(input, |ui| {
                let mut cx = Cx { ctl: &ctl, snap: &snap, toasts: &mut toasts, entered: 0.0, visit: 1, windowed: true, gpu: None, top: 0.0, go: None };
                super::super::side_panel(ui, &mut cx, &mut state, column, super::super::Side::Column(column.width()));
            });
            output.textures_delta.clear();
        }
        // The people's pictures asked (the list also asks its decorations; none here).
        let asked: Vec<String> = state.wanted.iter().filter(|w| icons.contains(w)).cloned().collect();
        assert!(asked.len() >= 4, "the rows on screen asked for theirs: {}", asked.len());
        assert_eq!(asked, order[..asked.len()], "top row first, in the list's order (favourites in the game, then in the game)");
        assert!(asked.len() < order.len(), "the rows below the view are not asked yet");
        assert!(asked.iter().all(|a| !offline.contains(a)), "nothing of the folded Offline section");
        // The background walks everyone in the order the list shows them (every section open), after the rows on screen.
        let background: Vec<String> = State::people_pictures(&state.data).into_iter().map(|(url, _)| url).collect();
        assert_eq!(background[..order.len()], order[..], "the open sections first, in their order");
        assert!(offline.iter().all(|o| background.contains(o)), "then Offline's (folded is not forgotten)");
        assert_eq!(background.len(), icons.len(), "each person once");
    }

    /// Batch 1233: how many people are where a friend is, when VRChat said it or it is your own instance; nothing when unknown
    /// or none.
    #[test]
    fn people_where_a_friend_is_only_when_known() {
        let place = |instance: &str| orbiters_core::launcher::Place { world_id: "wrld_4cf554b4-430c-4f8f-b53e-1f294eed230b".into(), instance_id: instance.into(), world_name: String::new(), world_picture: String::new(), region: String::new(), access: orbiters_core::launcher::InstanceAccess::Public };
        let at = |p: &orbiters_core::launcher::Place| format!("{}:{}", p.world_id, p.instance_id);
        let (known, unknown, empty, mine) = (place("1~region(eu)"), place("2~region(eu)"), place("3~region(eu)"), place("4~region(eu)"));
        let mut state = State::default();
        state.set_data(std::sync::Arc::new(orbiters_core::launcher::LauncherState { people: [(at(&known), 12), (at(&empty), 0), (at(&mine), 40)].into(), ..Default::default() }));
        let mut snap = crate::state::Snapshot::new(Default::default());
        assert_eq!([&known, &unknown, &empty].map(|p| state.people_at(&snap, p)), [Some(12), None, None]);
        snap.vrchat.running = true;
        snap.vrchat.world.in_world = true;
        snap.vrchat.world.world_id = Some(mine.world_id.clone());
        snap.vrchat.world.instance = Some(mine.instance_id.clone());
        snap.vrchat.world.players = (0..7).map(|n| (format!("usr_{n}"), format!("P{n}"))).collect();
        assert_eq!(state.people_at(&snap, &mine), Some(7), "your own instance: who VRChat's log has in it now");
        assert_eq!(state.people_at(&snap, &known), Some(12));
    }

    /// Batch 1233: a VRChat profile shows its account's picture: yours, a linked account's or a friend's; without one, its icon.
    #[test]
    fn a_vrchat_profile_has_its_accounts_picture() {
        let ctx = egui::Context::default();
        let friend = |id: &str, name: &str, icon: &str| Friend { id: id.into(), name: name.into(), look: orbiters_core::launcher::Look { icon: icon.into(), ..Default::default() }, ..Default::default() };
        let mut state = State::default();
        for url in ["sample://me", "sample://friend", "sample://linked"] {
            state.provide_picture(url, ctx.load_texture(url, egui::ColorImage::example(), Default::default()));
        }
        state.set_data(std::sync::Arc::new(orbiters_core::launcher::LauncherState { me: Some(friend("usr_me", "Me", "sample://me")), friends: vec![friend("usr_f", "Second", "sample://friend")], ..Default::default() }));
        let mut snap = crate::state::Snapshot::new(Default::default());
        snap.vrchat_link.accounts = vec![orbiters_core::vrchat_links::Linked { vrchat_id: "usr_l".into(), display_name: "Linked".into(), image_url: "sample://linked".into(), ..Default::default() }];
        let mut of = |account: &str| {
            let p = orbiters_core::launcher::GameProfile { account: (!account.is_empty()).then(|| account.into()), ..Default::default() };
            state.profile_face(&snap, &p).map(|t| t.name())
        };
        assert_eq!(["Me", "Second", "Linked", "Nobody known", ""].map(|a| of(a).unwrap_or_default()), ["sample://me", "sample://friend", "sample://linked", "", ""]);
    }

    /// Play while VRChat is used through another computer: VRChat makes no instance for this one, so a public one is named
    /// here, as with nobody signed in; and what reaches a person is not offered as if it went.
    #[test]
    fn through_another_computer_play_starts_a_public_instance_and_nothing_is_sent() {
        use crate::controller::vrchat_login::{Acts, Status, Through};
        let data = orbiters_core::launcher::sample();
        let orbiters_core::launcher::Source::SignedIn { user_id, name } = data.source.clone() else { panic!("a signed-in list") };
        let user = orbiters_core::vrchat_api::User { id: user_id, display_name: name, ..Default::default() };
        let mut snap = Snapshot::new(Settings::default());
        let ctl: Ctl = Arc::new(Still);
        let mut toasts = orbiters_ui::toast::Toasts::default();
        let mut state = State { data: Arc::new(data), ..Default::default() };
        let mut can_create = |state: &State, through: Option<Through>| {
            snap.vrchat_login = Status { allowed: true, user: Some(user.clone()), through, ..Default::default() };
            let who = super::super::destinations::who(state, &Cx { ctl: &ctl, snap: &snap, toasts: &mut toasts, entered: 0.0, visit: 1, windowed: true, gpu: None, top: 0.0, go: None }, None);
            assert!(who.me.is_some());
            who.can_create
        };
        assert!(can_create(&state, None), "signed in here");
        assert!(!can_create(&state, Some(Through { live: true, acts: Acts::Reads, ..Default::default() })));
        let data = Arc::make_mut(&mut state.data);
        (data.possible.invites, data.possible.request_invite, data.possible.boop) = (false, false, false);
        data.elsewhere = true;
        let friend = data.friends.iter().find(|f| f.presence == Presence::InGame && matches!(f.whereabouts, Whereabouts::World(_))).unwrap().clone();
        assert_eq!([states::boop(&state.data, &friend, None, 0.0, 0), states::request(&state.data, &friend, None, 0.0, 0)], [Reach::Elsewhere(state.data.elsewhere_why()); 2]);
    }
}
